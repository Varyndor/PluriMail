use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

pub struct Profil {
    pub root: PathBuf,
    _lock: File,
}

impl Profil {
    #[cfg(debug_assertions)]
    pub fn instance_key(root: &Path) -> Result<String, String> {
        use sha2::{Digest, Sha256};

        private_directory(root)?;
        let canonical = root
            .canonicalize()
            .map_err(|_| "Deneme profili çözümlenemedi.")?;
        let digest = Sha256::digest(canonical.as_os_str().as_encoded_bytes());
        Ok(digest[..16]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect())
    }

    pub fn lock(root: PathBuf) -> Result<Self, String> {
        private_directory(&root)?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(root.join("plurimail.lock"))
            .map_err(|_| "Profil kilidi açılamadı.")?;
        file.try_lock().map_err(|error| match error {
            std::fs::TryLockError::WouldBlock => "Bu profil PluriMail'de zaten açık.",
            std::fs::TryLockError::Error(_) => "Profil kilidi alınamadı.",
        })?;
        Ok(Self { root, _lock: file })
    }

    pub fn active_directory(&self) -> Result<PathBuf, String> {
        match self.record()? {
            Some(record) => self.directory(
                record
                    .lines()
                    .next()
                    .ok_or("Etkin profil kaydı geçersiz.")?,
            ),
            None => Ok(self.root.join("profil")),
        }
    }

    pub fn previous_directory(&self) -> Result<Option<PathBuf>, String> {
        let Some(record) = self.record()? else {
            return Ok(None);
        };
        let mut lines = record.lines();
        let active = lines.next().ok_or("Etkin profil kaydı geçersiz.")?;
        lines
            .next()
            .filter(|name| *name != active)
            .map(|name| self.directory(name))
            .transpose()
    }

    fn record(&self) -> Result<Option<String>, String> {
        match fs::read_to_string(self.root.join("etkin-profil")) {
            Ok(record) => Ok(Some(record)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(_) => Err("Etkin profil kaydı okunamadı.".into()),
        }
    }

    fn directory(&self, name: &str) -> Result<PathBuf, String> {
        if !profile_name(name) {
            return Err("Profil adı geçersiz.".into());
        }
        let path = self.root.join(name);
        let metadata = path
            .symlink_metadata()
            .map_err(|_| "Profil dizini bulunamadı.")?;
        if !metadata.is_dir() {
            return Err("Profil dizini geçersiz.".into());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
            if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return Err("Profil dizini geçersiz.".into());
            }
        }
        Ok(path)
    }

    pub fn activate(&self, candidate: tempfile::TempDir) -> Result<(), String> {
        self.select(candidate.path())?;
        let _ = candidate.keep();
        Ok(())
    }

    pub fn select(&self, candidate: &Path) -> Result<(), String> {
        let current = self.active_directory()?;
        let previous = current
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or("Önceki profil adı okunamadı.")?;
        let name = candidate
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or("Yeni profil adı geçersiz.")?;
        if self.directory(name)? != candidate || current == candidate {
            return Err("Seçilen profil etkinleştirilemedi.".into());
        }
        let mut record = tempfile::NamedTempFile::new_in(&self.root)
            .map_err(|_| "Etkin profil kaydı hazırlanamadı.")?;
        writeln!(record, "{name}\n{previous}")
            .and_then(|_| record.as_file().sync_all())
            .map_err(|_| "Etkin profil kaydı yazılamadı.")?;
        record
            .persist(self.root.join("etkin-profil"))
            .map_err(|_| "Yeni profil etkinleştirilemedi.")?;
        Ok(())
    }

    pub fn maintenance_backups(&self) -> Result<PathBuf, String> {
        let path = self.root.join("bakim-yedekleri");
        private_directory(&path)?;
        Ok(path)
    }

    pub fn config(&self) -> Result<(PathBuf, plurimail::config::Limits), String> {
        let path = self.root.join("ayar.toml");
        if !path.exists() {
            let mut template = tempfile::NamedTempFile::new_in(&self.root)
                .map_err(|_| "Ayar dosyası hazırlanamadı.")?;
            let mut defaults: toml::Table =
                toml::from_str(include_str!("../../../../plurimail.example.toml"))
                    .map_err(|_| "Örnek ayarlar okunamadı.")?;
            for name in ["data_dir", "listen", "database_url"] {
                defaults.remove(name);
            }
            let defaults =
                toml::to_string(&defaults).map_err(|_| "Profil ayarları hazırlanamadı.")?;
            template
                .write_all(defaults.as_bytes())
                .and_then(|_| template.as_file().sync_all())
                .map_err(|_| "Ayar dosyası yazılamadı.")?;
            template
                .persist_noclobber(&path)
                .map_err(|_| "Ayar dosyası kaydedilemedi.")?;
        }
        let limits = plurimail::config::read_limits(&path)?;
        Ok((path, limits))
    }
}

fn profile_name(name: &str) -> bool {
    name == "profil"
        || name.strip_prefix("profil-").is_some_and(|suffix| {
            suffix.len() == 6 && suffix.bytes().all(|byte| byte.is_ascii_alphanumeric())
        })
}

#[cfg(unix)]
fn private_directory(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    match std::fs::DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(_) => return Err("Profil dizini oluşturulamadı.".into()),
    }
    let metadata = path
        .symlink_metadata()
        .map_err(|_| "Profil dizini okunamadı.")?;
    if !metadata.is_dir()
        || metadata.mode() & 0o777 != 0o700
        || metadata.uid() != rustix::process::geteuid().as_raw()
    {
        return Err("Profil dizininin kullanıcı izinleri geçersiz.".into());
    }
    Ok(())
}

#[cfg(windows)]
fn private_directory(path: &Path) -> Result<(), String> {
    plurimail::setup::private_windows_directory(path, true)
}
