use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use plurimail::locale::{Language, Preference};

const LANGUAGE_FILE: &str = "language";
const LEGACY_LANGUAGE_FILE: &str = "dil";
const PROFILE_FILE: &str = "active-profile";
const LEGACY_PROFILE_FILE: &str = "etkin-profil";

struct RecordPair {
    current: &'static str,
    legacy: &'static str,
    pending: &'static str,
}

const LANGUAGE_RECORDS: RecordPair = RecordPair {
    current: LANGUAGE_FILE,
    legacy: LEGACY_LANGUAGE_FILE,
    pending: "language.pending",
};
const PROFILE_RECORDS: RecordPair = RecordPair {
    current: PROFILE_FILE,
    legacy: LEGACY_PROFILE_FILE,
    pending: "active-profile.pending",
};

#[derive(serde::Serialize, serde::Deserialize)]
struct PendingRecord {
    previous_legacy: Option<Vec<u8>>,
    #[serde(default)]
    previous_legacy_modified: Option<SystemTime>,
    next: String,
}

pub struct Profile {
    pub root: PathBuf,
    pub language: Language,
    _lock: File,
    writes: Mutex<()>,
}

impl Profile {
    #[cfg(debug_assertions)]
    pub fn instance_key(root: &Path, language: Language) -> Result<String, String> {
        use sha2::{Digest, Sha256};

        private_directory(root, language)?;
        let canonical = root
            .canonicalize()
            .map_err(|_| language.ui("desktop-debug-profile-path"))?;
        let digest = Sha256::digest(canonical.as_os_str().as_encoded_bytes());
        Ok(digest[..16]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect())
    }

    pub fn preference(root: &Path) -> Preference {
        read_preference(root, LANGUAGE_FILE)
            .or_else(|| match read_pending(root, &LANGUAGE_RECORDS) {
                Ok(Some(pending)) => pending.previous_legacy.as_deref().and_then(parse_preference),
                _ => read_preference(root, LEGACY_LANGUAGE_FILE),
            })
            .unwrap_or_default()
    }

    pub fn lock(root: PathBuf, language: Language) -> Result<Self, String> {
        private_directory(&root, language)?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(root.join("plurimail.lock"))
            .map_err(|_| language.ui("desktop-lock-open"))?;
        file.try_lock().map_err(|error| match error {
            std::fs::TryLockError::WouldBlock => language.ui("desktop-lock-in-use"),
            std::fs::TryLockError::Error(_) => language.ui("desktop-lock-failed"),
        })?;
        let profile = Self {
            root,
            language,
            _lock: file,
            writes: Mutex::new(()),
        };
        profile.recover_pair(&LANGUAGE_RECORDS)
            .map_err(|_| language.ui("desktop-language-save-error"))?;
        profile.recover_pair(&PROFILE_RECORDS)
            .map_err(|_| language.ui("desktop-profile-record-write"))?;
        profile.migrate_records()?;
        Ok(profile)
    }

    pub fn save_preference(&self, preference: Preference) -> Result<(), String> {
        let _write = self.writes.lock().expect("desktop profile record write");
        self.write_pair(&LANGUAGE_RECORDS, format!("{}\n", preference.code()))
            .map_err(|_| self.language.ui("desktop-language-save-error").into())
    }

    fn migrate_records(&self) -> Result<(), String> {
        if read_preference(&self.root, LANGUAGE_FILE).is_none()
            && let Some(preference) = read_preference(&self.root, LEGACY_LANGUAGE_FILE)
        {
            self.write_record(LANGUAGE_FILE, format!("{}\n", preference.code()), "desktop-language-save-error")?;
        }
        self.migrate_profile_record()
    }

    fn migrate_profile_record(&self) -> Result<(), String> {
        let current = self.root.join(PROFILE_FILE);
        let legacy = self.root.join(LEGACY_PROFILE_FILE);
        let current_record = match fs::read_to_string(&current) {
            Ok(record) => Some(record),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            // The profile screen can still offer recovery for an unreadable active record.
            Err(_) => return Ok(()),
        };
        let record = match fs::read_to_string(&legacy) {
            Ok(record) if !record.trim().is_empty() => record,
            Ok(_) => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound || current_record.is_some() => return Ok(()),
            Err(_) => return Err(self.language.ui("desktop-profile-record-read").into()),
        };
        if let Some(current_record) = current_record {
            if current_record == record {
                return Ok(());
            }
            let mut lines = record.lines();
            let (Some(active), Some(previous)) = (lines.next(), lines.next()) else { return Ok(()); };
            if active == previous || lines.next().is_some() || !profile_name(previous) || self.directory(active).is_err() {
                return Ok(());
            }
            // A legacy release changes only its own record. On a coarse clock, a direct switch
            // from the canonical profile still identifies the legacy record as the successor.
            let newer = record_modified(&legacy).zip(record_modified(&current))
                .is_some_and(|(legacy, current)| legacy > current
                    || (legacy == current && current_record.lines().next() == Some(previous)));
            if !newer {
                return Ok(());
            }
        }
        self.write_record(PROFILE_FILE, record, "desktop-profile-record-write")
    }

    fn write_record(&self, name: &str, text: String, error_key: &'static str) -> Result<(), String> {
        self.stage_record(text.as_bytes())
            .and_then(|staged| staged.persist(self.root.join(name)).map(drop).map_err(|error| error.error))
            .map_err(|_| self.language.ui(error_key).into())
    }

    fn stage_record(&self, contents: &[u8]) -> io::Result<tempfile::NamedTempFile> {
        let mut staged = tempfile::NamedTempFile::new_in(&self.root)?;
        staged.write_all(contents)?;
        staged.as_file().sync_all()?;
        Ok(staged)
    }

    fn write_pair(&self, names: &RecordPair, next: String) -> io::Result<()> {
        self.recover_pair(names)?;
        let legacy_path = self.root.join(names.legacy);
        let change = PendingRecord {
            previous_legacy: read_optional(&legacy_path)?,
            previous_legacy_modified: record_modified(&legacy_path),
            next,
        };
        let legacy = self.stage_record(change.next.as_bytes())?;
        let current = self.stage_record(change.next.as_bytes())?;
        let pending = self.stage_record(&serde_json::to_vec(&change)?)?;
        pending
            .persist_noclobber(self.root.join(names.pending))
            .map_err(|error| error.error)?;

        // The canonical rename commits the change. Until then, the compatibility record can be rolled back.
        if let Err(error) = legacy.persist(&legacy_path) {
            self.clear_pending(names);
            return Err(error.error);
        }
        if let Err(error) = current.persist(self.root.join(names.current)) {
            if self.restore_legacy(&legacy_path, change.previous_legacy.as_deref(), change.previous_legacy_modified).is_ok() {
                self.clear_pending(names);
            }
            return Err(error.error);
        }
        self.clear_pending(names);
        Ok(())
    }

    fn recover_pair(&self, names: &RecordPair) -> io::Result<()> {
        let Some(change) = read_pending(&self.root, names)? else {
            return Ok(());
        };
        let current = read_optional(&self.root.join(names.current))?;
        let (expected, modified) = if current.as_deref() == Some(change.next.as_bytes()) {
            (Some(change.next.as_bytes()), record_modified(&self.root.join(names.current)))
        } else {
            (change.previous_legacy.as_deref(), change.previous_legacy_modified)
        };
        self.restore_legacy(&self.root.join(names.legacy), expected, modified)?;
        self.clear_pending(names);
        Ok(())
    }

    fn restore_legacy(&self, path: &Path, expected: Option<&[u8]>, modified: Option<SystemTime>) -> io::Result<()> {
        if read_optional(path)?.as_deref() != expected {
            match expected {
                Some(contents) => {
                    let staged = self.stage_record(contents)?;
                    if let Some(modified) = modified {
                        staged.as_file().set_modified(modified)?;
                    }
                    staged.persist(path).map_err(|error| error.error)?;
                }
                None => fs::remove_file(path)?,
            }
        }
        Ok(())
    }

    fn clear_pending(&self, names: &RecordPair) {
        if let Err(error) = fs::remove_file(self.root.join(names.pending)) {
            tracing::warn!(kind = ?error.kind(), "could not remove the completed desktop record update");
        }
    }

    pub fn active_directory(&self) -> Result<PathBuf, String> {
        match self.record()? {
            Some(record) => self.directory(
                record
                    .lines()
                    .next()
                    .ok_or(self.language.ui("desktop-profile-record-invalid"))?,
            ),
            None => Ok(self.root.join("profil")),
        }
    }

    pub fn previous_directory(&self) -> Result<Option<PathBuf>, String> {
        let Some(record) = self.record()? else {
            return Ok(None);
        };
        let mut lines = record.lines();
        let active = lines.next().ok_or(self.language.ui("desktop-profile-record-invalid"))?;
        lines
            .next()
            .filter(|name| *name != active)
            .map(|name| self.directory(name))
            .transpose()
    }

    fn record(&self) -> Result<Option<String>, String> {
        for name in [PROFILE_FILE, LEGACY_PROFILE_FILE] {
            match fs::read_to_string(self.root.join(name)) {
                Ok(record) => return Ok(Some(record)),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => return Err(self.language.ui("desktop-profile-record-read").into()),
            }
        }
        Ok(None)
    }

    fn directory(&self, name: &str) -> Result<PathBuf, String> {
        if !profile_name(name) {
            return Err(self.language.ui("desktop-profile-name").into());
        }
        let path = self.root.join(name);
        let metadata = path
            .symlink_metadata()
            .map_err(|_| self.language.ui("desktop-profile-missing"))?;
        if !metadata.is_dir() {
            return Err(self.language.ui("desktop-profile-invalid").into());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
            if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return Err(self.language.ui("desktop-profile-invalid").into());
            }
        }
        Ok(path)
    }

    pub fn activate(&self, mut candidate: tempfile::TempDir) -> Result<(), String> {
        let _write = self.writes.lock().expect("desktop profile record write");
        let path = candidate.path().to_path_buf();
        let (name, record) = self.selection_record(&path)?;
        candidate.disable_cleanup(true);
        let result = self.write_pair(&PROFILE_RECORDS, record);
        if result.is_err() && !self.profile_may_be_referenced(name) {
            candidate.disable_cleanup(false);
        }
        result.map_err(|_| self.language.ui("desktop-profile-activate").into())
    }

    fn profile_may_be_referenced(&self, name: &str) -> bool {
        [PROFILE_FILE, LEGACY_PROFILE_FILE].into_iter().any(|file| {
            match fs::read_to_string(self.root.join(file)) {
                Ok(record) => record.lines().any(|line| line == name),
                Err(error) => error.kind() != io::ErrorKind::NotFound,
            }
        })
    }

    pub fn select(&self, candidate: &Path) -> Result<(), String> {
        let _write = self.writes.lock().expect("desktop profile record write");
        let (_, record) = self.selection_record(candidate)?;
        self.write_pair(&PROFILE_RECORDS, record)
            .map_err(|_| self.language.ui("desktop-profile-activate").into())
    }

    fn selection_record<'a>(&self, candidate: &'a Path) -> Result<(&'a str, String), String> {
        let name = candidate
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or(self.language.ui("desktop-profile-new-name"))?;
        if self.directory(name)? != candidate {
            return Err(self.language.ui("desktop-profile-select").into());
        }
        let record = match self.active_directory() {
            Ok(current) if current == candidate => {
                return Err(self.language.ui("desktop-profile-select").into());
            }
            Ok(current) => {
                let previous = current.file_name().and_then(|name| name.to_str())
                    .ok_or(self.language.ui("desktop-profile-previous-name"))?;
                if self.directory(previous).is_ok() {
                    format!("{name}\n{previous}\n")
                } else {
                    format!("{name}\n")
                }
            }
            // The recovery menu has validated the explicitly recorded previous profile.
            Err(_) if self.previous_directory()?.as_deref() == Some(candidate) => format!("{name}\n"),
            Err(error) => return Err(error),
        };
        Ok((name, record))
    }

    pub fn maintenance_backups(&self) -> Result<PathBuf, String> {
        let path = self.root.join("bakim-yedekleri");
        private_directory(&path, self.language)?;
        Ok(path)
    }

    pub fn config(&self) -> Result<(PathBuf, plurimail::config::Limits), String> {
        let path = self.root.join("ayar.toml");
        if !path.exists() {
            let mut template = tempfile::NamedTempFile::new_in(&self.root)
                .map_err(|_| self.language.ui("desktop-profile-config-prepare"))?;
            let mut defaults: toml::Table =
                toml::from_str(include_str!("../../../../plurimail.example.toml"))
                    .map_err(|_| self.language.ui("desktop-profile-config-example"))?;
            for name in ["data_dir", "listen", "database_url"] {
                defaults.remove(name);
            }
            let defaults =
                toml::to_string(&defaults).map_err(|_| self.language.ui("desktop-profile-config-defaults"))?;
            template
                .write_all(defaults.as_bytes())
                .and_then(|_| template.as_file().sync_all())
                .map_err(|_| self.language.ui("desktop-profile-config-write"))?;
            template
                .persist_noclobber(&path)
                .map_err(|_| self.language.ui("desktop-profile-config-save"))?;
        }
        let limits = plurimail::config::prepare_limits_in(&path, self.language)?;
        Ok((path, limits))
    }
}

fn read_preference(root: &Path, name: &str) -> Option<Preference> {
    fs::read(root.join(name)).ok().as_deref().and_then(parse_preference)
}

fn parse_preference(bytes: &[u8]) -> Option<Preference> {
    Preference::from_form(std::str::from_utf8(bytes).ok()?.trim())
}

fn read_optional(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn record_modified(path: &Path) -> Option<SystemTime> {
    path.metadata().and_then(|metadata| metadata.modified()).ok()
}

fn read_pending(root: &Path, names: &RecordPair) -> io::Result<Option<PendingRecord>> {
    read_optional(&root.join(names.pending))?
        .map(|bytes| serde_json::from_slice(&bytes).map_err(io::Error::other))
        .transpose()
}

fn profile_name(name: &str) -> bool {
    name == "profil"
        || name.strip_prefix("profil-").is_some_and(|suffix| {
            suffix.len() == 6 && suffix.bytes().all(|byte| byte.is_ascii_alphanumeric())
        })
}

#[cfg(unix)]
fn private_directory(path: &Path, language: Language) -> Result<(), String> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    match std::fs::DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(_) => return Err(language.ui("desktop-profile-create").into()),
    }
    let metadata = path
        .symlink_metadata()
        .map_err(|_| language.ui("desktop-profile-read"))?;
    if !metadata.is_dir()
        || metadata.mode() & 0o777 != 0o700
        || metadata.uid() != rustix::process::geteuid().as_raw()
    {
        return Err(language.ui("desktop-profile-permissions").into());
    }
    Ok(())
}

#[cfg(windows)]
fn private_directory(path: &Path, language: Language) -> Result<(), String> {
    plurimail::setup::private_windows_directory(path, true)
        .map_err(|_| language.ui("desktop-profile-permissions").into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn language() -> Language {
        Language::from_code("en").expect("English language")
    }

    fn private_root() -> (tempfile::TempDir, PathBuf) {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().join("desktop");
        private_directory(&root, language()).unwrap();
        (parent, root)
    }

    fn new_candidate(root: &Path) -> tempfile::TempDir {
        tempfile::Builder::new().prefix("profil-").rand_bytes(6).tempdir_in(root).unwrap()
    }

    fn simulate_interruption(root: &Path, names: &RecordPair, next: &str, committed: bool) {
        let legacy = root.join(names.legacy);
        let pending = PendingRecord {
            previous_legacy: read_optional(&legacy).unwrap(),
            previous_legacy_modified: record_modified(&legacy),
            next: next.to_owned(),
        };
        fs::write(root.join(names.pending), serde_json::to_vec(&pending).unwrap()).unwrap();
        fs::write(legacy, next).unwrap();
        if committed {
            fs::write(root.join(names.current), next).unwrap();
        }
    }

    #[test]
    fn preference_prefers_canonical_and_falls_back_to_legacy() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(LEGACY_LANGUAGE_FILE), "tr\n").unwrap();
        assert_eq!(Profile::preference(dir.path()).code(), "tr");
        fs::write(dir.path().join(LANGUAGE_FILE), "en\n").unwrap();
        assert_eq!(Profile::preference(dir.path()).code(), "en");
        fs::write(dir.path().join(LANGUAGE_FILE), "invalid\n").unwrap();
        assert_eq!(Profile::preference(dir.path()).code(), "tr");
    }

    #[test]
    fn lock_migrates_legacy_records_and_saves_both_names() {
        let (_parent, root) = private_root();
        fs::write(root.join(LEGACY_LANGUAGE_FILE), "tr\n").unwrap();
        fs::write(root.join(LEGACY_PROFILE_FILE), "profil-abc123\nprofil\n").unwrap();
        {
            let profile = Profile::lock(root.clone(), language()).unwrap();
            assert_eq!(fs::read_to_string(root.join(LANGUAGE_FILE)).unwrap(), "tr\n");
            assert_eq!(fs::read_to_string(root.join(PROFILE_FILE)).unwrap(), "profil-abc123\nprofil\n");
            profile.save_preference(Preference::Manual(Language::from_code("en").unwrap())).unwrap();
            assert_eq!(fs::read_to_string(root.join(LANGUAGE_FILE)).unwrap(), "en\n");
            assert_eq!(fs::read_to_string(root.join(LEGACY_LANGUAGE_FILE)).unwrap(), "en\n");
        }
        let _profile = Profile::lock(root.clone(), language()).unwrap();
        assert_eq!(Profile::preference(&root).code(), "en");
    }

    #[test]
    fn failed_language_write_restores_legacy_and_preserves_preference() {
        let (_parent, root) = private_root();
        let profile = Profile::lock(root.clone(), language()).unwrap();
        let current = root.join(LANGUAGE_FILE);
        let legacy = root.join(LEGACY_LANGUAGE_FILE);
        let turkish = Preference::from_form("tr").unwrap();

        fs::create_dir(&legacy).unwrap();
        assert!(profile.save_preference(turkish).is_err());
        assert!(!current.exists());
        fs::remove_dir(&legacy).unwrap();

        fs::create_dir(&current).unwrap();
        fs::write(&legacy, "en\n").unwrap();
        assert!(profile.save_preference(turkish).is_err());
        assert_eq!(fs::read_to_string(&legacy).unwrap(), "en\n");
        assert_eq!(Profile::preference(&root).code(), "en");
        assert!(!root.join(LANGUAGE_RECORDS.pending).exists());
        fs::remove_dir(&current).unwrap();

        drop(profile);
        let _profile = Profile::lock(root.clone(), language()).unwrap();
        assert_eq!(Profile::preference(&root).code(), "en");
    }

    #[test]
    fn startup_recovers_uncommitted_and_committed_language_writes() {
        for committed in [false, true] {
            let (_parent, root) = private_root();
            simulate_interruption(&root, &LANGUAGE_RECORDS, "tr\n", committed);
            let expected = if committed { "tr" } else { "en" };
            assert_eq!(Profile::preference(&root).code(), expected);
            let _profile = Profile::lock(root.clone(), language()).unwrap();
            assert_eq!(Profile::preference(&root).code(), expected);
            assert_eq!(read_preference(&root, LEGACY_LANGUAGE_FILE).map(Preference::code), committed.then_some("tr"));
            assert!(!root.join(LANGUAGE_RECORDS.pending).exists());
        }
    }

    #[test]
    fn startup_recovers_profile_update_and_can_return_to_previous() {
        for committed in [false, true] {
            let (_parent, root) = private_root();
            let original = root.join("profil");
            fs::create_dir(&original).unwrap();
            let candidate = new_candidate(&root).keep();
            let next = format!("{}\nprofil\n", candidate.file_name().unwrap().to_str().unwrap());
            simulate_interruption(&root, &PROFILE_RECORDS, &next, committed);

            let profile = Profile::lock(root.clone(), language()).unwrap();
            let expected = if committed { &candidate } else { &original };
            assert_eq!(&profile.active_directory().unwrap(), expected);
            assert!(candidate.is_dir());
            assert!(!root.join(PROFILE_RECORDS.pending).exists());
            if committed {
                assert_eq!(profile.previous_directory().unwrap().as_ref(), Some(&original));
                profile.select(&original).unwrap();
                assert_eq!(profile.previous_directory().unwrap(), Some(candidate));
                assert_eq!(fs::read(root.join(PROFILE_FILE)).unwrap(), fs::read(root.join(LEGACY_PROFILE_FILE)).unwrap());
            } else {
                assert!(!root.join(LEGACY_PROFILE_FILE).exists());
                assert_eq!(profile.previous_directory().unwrap(), None);
            }
            assert_eq!(profile.active_directory().unwrap(), original);
        }
    }

    #[test]
    fn previous_profile_can_replace_a_record_that_points_to_a_missing_candidate() {
        let (_parent, root) = private_root();
        let original = root.join("profil");
        fs::create_dir(&original).unwrap();
        fs::write(root.join(PROFILE_FILE), "profil-abc123\nprofil\n").unwrap();
        fs::write(root.join(LEGACY_PROFILE_FILE), "profil\n").unwrap();
        let profile = Profile::lock(root.clone(), language()).unwrap();
        assert!(profile.active_directory().is_err());
        assert_eq!(profile.previous_directory().unwrap().as_ref(), Some(&original));

        profile.select(&original).unwrap();
        assert_eq!(profile.active_directory().unwrap(), original);
        assert_eq!(profile.previous_directory().unwrap(), None);
        for name in [PROFILE_FILE, LEGACY_PROFILE_FILE] {
            assert_eq!(fs::read_to_string(root.join(name)).unwrap(), "profil\n");
        }
    }

    #[test]
    fn startup_imports_a_newer_profile_selection_written_by_the_old_release() {
        let (_parent, root) = private_root();
        let original = root.join("profil");
        fs::create_dir(&original).unwrap();
        let older_record = new_candidate(&root).keep();
        let restored = new_candidate(&root).keep();
        let canonical = root.join(PROFILE_FILE);
        let legacy = root.join(LEGACY_PROFILE_FILE);
        let previous = older_record.file_name().unwrap().to_str().unwrap();
        let restored_name = restored.file_name().unwrap().to_str().unwrap();
        fs::write(&canonical, format!("{previous}\nprofil\n")).unwrap();
        OpenOptions::new().write(true).open(&canonical).unwrap()
            .set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(20)).unwrap();
        let selected = format!("{restored_name}\n{previous}\n");
        fs::write(&legacy, &selected).unwrap();

        let profile = Profile::lock(root.clone(), language()).unwrap();
        assert_eq!(profile.active_directory().unwrap(), restored);
        assert_eq!(profile.previous_directory().unwrap(), Some(older_record));
        assert_eq!(fs::read_to_string(canonical).unwrap(), selected);
        assert_eq!(fs::read_to_string(legacy).unwrap(), selected);
    }

    #[cfg(windows)]
    #[test]
    fn blocked_record_replacement_keeps_the_previous_profile() {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};

        let (_parent, root) = private_root();
        let original = root.join("profil");
        fs::create_dir(&original).unwrap();
        for name in [PROFILE_FILE, LEGACY_PROFILE_FILE] {
            fs::write(root.join(name), "profil\n").unwrap();
        }
        let profile = Profile::lock(root.clone(), language()).unwrap();
        for blocked in [LEGACY_PROFILE_FILE, PROFILE_FILE] {
            let _blocker = OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                .open(root.join(blocked))
                .unwrap();
            let candidate = new_candidate(&root);
            let candidate_path = candidate.path().to_path_buf();
            assert!(profile.activate(candidate).is_err());
            assert!(!candidate_path.exists());
            assert_eq!(profile.active_directory().unwrap(), original);
            assert_eq!(fs::read_to_string(root.join(LEGACY_PROFILE_FILE)).unwrap(), "profil\n");
            assert!(!root.join(PROFILE_RECORDS.pending).exists());
        }

        let candidate = new_candidate(&root);
        let candidate_path = candidate.path().to_path_buf();
        profile.activate(candidate).unwrap();
        assert_eq!(profile.active_directory().unwrap(), candidate_path);
        assert_eq!(profile.previous_directory().unwrap(), Some(original));
    }
}
