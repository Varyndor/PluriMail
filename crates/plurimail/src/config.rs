// Bu dosyaya uygulanan AGPL-3.0 ek koşulları depo kökündeki NOTICE.md dosyasındadır.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};

use serde::Deserialize;
use crate::locale::{Language, operator_language};

#[derive(Debug, Deserialize)]
pub struct Config {
    pub data_dir: String,
    pub listen: String,
    pub database_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    pub attach_bytes: u64,
    pub pull_accounts: u64,
    pub piece_width: u64,
    pub connect_secs: u64,
    pub command_secs: u64,
    pub send_secs: u64,
    pub oauth_secs: u64,
}

/// The canonical key comes first; the legacy key remains accepted during the transition.
const LIMIT_KEYS: [(&str, &str); 7] = [
    ("attachment_limit_bytes", "ek_siniri"),
    ("sync_accounts", "dolum_hesap"),
    ("sync_batch", "parca_genisligi"),
    ("connect_timeout", "baglanma_suresi"),
    ("idle_timeout", "komut_suresi"),
    ("smtp_timeout", "gonderim_suresi"),
    ("oauth_timeout", "oauth_suresi"),
];

const LIMIT_BASELINE: &str = "plurimail_limit_baseline";
static RUNNING_LIMITS: OnceLock<RwLock<(PathBuf, Limits)>> = OnceLock::new();
static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn set_running_limits(path: &Path, limits: Limits) {
    let next = (path.to_path_buf(), limits);
    let running = RUNNING_LIMITS.get_or_init(|| RwLock::new(next.clone()));
    *running.write().expect("etkin ayarlar") = next;
}

pub(crate) fn running_limits() -> Option<Limits> {
    RUNNING_LIMITS.get().and_then(|running| running.read().ok().map(|state| state.1.clone()))
}

pub(crate) fn configured_limits() -> Result<Limits, String> {
    if let Some(limits) = running_limits() { return Ok(limits); }
    let path = std::env::var_os("PLURIMAIL_CONFIG").map(PathBuf::from).unwrap_or_else(|| "plurimail.toml".into());
    limits(&path)
}

pub fn limits(path: &Path) -> Result<Limits, String> {
    limits_in(path, operator_language())
}

pub fn limits_in(path: &Path, language: Language) -> Result<Limits, String> {
    if let Some(state) = RUNNING_LIMITS.get().and_then(|running| running.read().ok()) && state.0 == path {
        return Ok(state.1.clone());
    }
    read_limits_in(path, language)
}

pub fn read_limits(path: &Path) -> Result<Limits, String> {
    read_limits_in(path, operator_language())
}

pub fn read_limits_in(path: &Path, language: Language) -> Result<Limits, String> {
    decode_limits(&read_table(path, language)?, language)
}

pub fn prepare_limits_in(path: &Path, language: Language) -> Result<Limits, String> {
    let _writer = WRITING.lock().map_err(|_| language.ui("ui-settings-save-failed"))?;
    let mut table = read_value(path, language)?.try_into::<toml::Table>()
        .map_err(|_| language.ui("operator-config-invalid"))?;
    if table.contains_key(LIMIT_BASELINE) {
        return decode_limits(&table, language);
    }
    let baseline_path = limit_baseline_path(path);
    let previous_baseline = read_limit_baseline(&baseline_path);
    let mut baseline = previous_baseline.clone().unwrap_or_default();
    if let Some(previous) = &previous_baseline {
        table.insert(LIMIT_BASELINE.to_owned(), toml::Value::Table(previous.clone()));
    }
    let limits = decode_limits(&table, language)?;
    for (canonical, legacy) in LIMIT_KEYS {
        if let Some(value) = table.get(canonical)
            && Some(value) == table.get(legacy)
        {
            baseline.insert(canonical.to_owned(), value.clone());
        }
    }
    if !baseline.is_empty() && previous_baseline.as_ref() != Some(&baseline)
        && let Err(error) = save_limit_baseline(&baseline_path, &baseline)
    {
        tracing::warn!(kind = ?error.kind(), "could not record the settings values for version rollback");
    }
    Ok(limits)
}

fn decode_limits(table: &toml::Table, language: Language) -> Result<Limits, String> {
    let mut numbers = [0u64; 7];
    for (index, (canonical, legacy)) in LIMIT_KEYS.iter().enumerate() {
        numbers[index] = limit_value(table, canonical, legacy, language)?
            .and_then(|value| u64::try_from(value).ok()).filter(|&value| value > 0)
            .ok_or_else(|| language.ui_with("operator-config-key", &[("key", canonical)]))?;
    }
    Ok(Limits {
        attach_bytes: numbers[0],
        pull_accounts: numbers[1],
        piece_width: numbers[2],
        connect_secs: numbers[3],
        command_secs: numbers[4],
        send_secs: numbers[5],
        oauth_secs: numbers[6],
    })
}

fn limit_value(table: &toml::Table, canonical: &str, legacy: &str, language: Language) -> Result<Option<i64>, String> {
    let missing = || language.ui_with("operator-config-key", &[("key", canonical)]);
    let read = |key| table.get(key).map(|value| value.as_integer().ok_or_else(missing)).transpose();
    let canonical_value = read(canonical)?;
    let legacy_value = read(legacy)?;
    if let (Some(current), Some(old)) = (canonical_value, legacy_value)
        && current != old
    {
        // Older releases keep the last shared values in the TOML and write only the legacy keys.
        let baseline = table.get(LIMIT_BASELINE).and_then(toml::Value::as_table)
            .and_then(|values| values.get(canonical))
            .and_then(toml::Value::as_integer).filter(|&value| value > 0);
        if baseline == Some(current) {
            return Ok(Some(old));
        }
        if baseline != Some(old) {
            return Err(language.ui_with("operator-config-key-conflict", &[("key", canonical), ("legacy", legacy)]));
        }
    }
    Ok(canonical_value.or(legacy_value))
}

pub fn write_limits(path: &Path, next: &Limits) -> Result<(), String> {
    write_limits_in(path, next, operator_language())
}

pub fn write_limits_in(path: &Path, next: &Limits, language: Language) -> Result<(), String> {
    let _writer = WRITING.lock().map_err(|_| language.ui("ui-settings-save-failed"))?;
    let mut table = read_table(path, language)?;
    for (canonical, legacy) in LIMIT_KEYS {
        limit_value(&table, canonical, legacy, language)?;
    }
    let numbers = [
        next.attach_bytes,
        next.pull_accounts,
        next.piece_width,
        next.connect_secs,
        next.command_secs,
        next.send_secs,
        next.oauth_secs,
    ];
    let mut baseline = toml::Table::new();
    for ((canonical, legacy), number) in LIMIT_KEYS.into_iter().zip(numbers) {
        let value = i64::try_from(number)
            .ok()
            .filter(|value| *value > 0)
            .ok_or_else(|| language.ui_with("operator-config-key", &[("key", canonical)]))?;
        table.insert(canonical.to_owned(), toml::Value::Integer(value));
        table.insert(legacy.to_owned(), toml::Value::Integer(value));
        baseline.insert(canonical.to_owned(), toml::Value::Integer(value));
    }
    table.insert(LIMIT_BASELINE.to_owned(), toml::Value::Table(baseline));
    persist_table(path, &table).map_err(|_| language.ui("ui-settings-save-failed"))?;
    if let Some(mut state) = RUNNING_LIMITS.get().and_then(|running| running.write().ok()) && state.0 == path {
        state.1 = next.clone();
    }
    Ok(())
}

fn persist_table(path: &Path, table: &toml::Table) -> std::io::Result<()> {
    let text = toml::to_string(table).map_err(std::io::Error::other)?;
    let nonce = getrandom::u64().map_err(|error| std::io::Error::other(error.to_string()))?;
    let temp = path.with_extension(format!("{nonce:016x}.partial"));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mode = fs::metadata(path)?.permissions().mode();
        options.mode(mode & 0o777);
    }
    let mut file = options.open(&temp)?;
    let saved = file.write_all(text.as_bytes()).and_then(|_| file.sync_all());
    drop(file);
    let result = saved.and_then(|_| fs::rename(&temp, path));
    if result.is_err() {
        fs::remove_file(&temp).ok();
    }
    result
}

pub fn load(path: &Path) -> Result<Config, String> {
    load_in(path, operator_language())
}

pub fn load_in(path: &Path, language: Language) -> Result<Config, String> {
    let config = read(path, language)?;
    let local = config.listen.starts_with("127.0.0.1:");
    let bridge = config.listen.starts_with("172.18.0.1:");
    if !local && !bridge {
        return Err(language.ui("operator-config-listen").into());
    }
    Ok(config)
}

fn read_value(path: &Path, language: Language) -> Result<toml::Value, String> {
    let error = language.ui("operator-config-invalid");
    let text = fs::read_to_string(path).map_err(|_| error)?;
    toml::from_str(&text).map_err(|_| error.into())
}

fn read_table(path: &Path, language: Language) -> Result<toml::Table, String> {
    let mut table = read_value(path, language)?.try_into::<toml::Table>()
        .map_err(|_| language.ui("operator-config-invalid"))?;
    if !table.contains_key(LIMIT_BASELINE)
        && let Some(baseline) = read_limit_baseline(&limit_baseline_path(path))
    {
        table.insert(LIMIT_BASELINE.to_owned(), toml::Value::Table(baseline));
    }
    Ok(table)
}

fn limit_baseline_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".limit-baseline");
    name.into()
}

fn read_limit_baseline(path: &Path) -> Option<toml::Table> {
    toml::from_str(&fs::read_to_string(path).ok()?).ok()
}

fn save_limit_baseline(path: &Path, table: &toml::Table) -> std::io::Result<()> {
    // Keep the original configuration and its access permissions intact at launch.
    let directory = path.parent().filter(|path| !path.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    let contents = toml::to_string(table).map_err(std::io::Error::other)?;
    file.write_all(contents.as_bytes())?;
    file.as_file().sync_all()?;
    file.persist(path).map(drop).map_err(|error| error.error)
}

fn read(path: &Path, language: Language) -> Result<Config, String> {
    let value = read_value(path, language)?;
    let table = value.as_table().ok_or(language.ui("operator-config-invalid"))?;

    for key in ["data_dir", "listen", "database_url"] {
        match table.get(key) {
            Some(toml::Value::String(value)) if !value.is_empty() => {}
            _ => return Err(language.ui_with("operator-config-key", &[("key", key)])),
        }
    }

    value.try_into().map_err(|_| language.ui("operator-config-invalid").into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn language() -> Language {
        Language::from_code("en").expect("English language")
    }

    fn limits() -> Limits {
        Limits {
            attach_bytes: 25_000_000,
            pull_accounts: 4,
            piece_width: 50,
            connect_secs: 10,
            command_secs: 1_500,
            send_secs: 30,
            oauth_secs: 30,
        }
    }

    fn config(keys: &str) -> String {
        format!("data_dir = \"x\"\nlisten = \"127.0.0.1:1\"\ndatabase_url = \"postgres://simul\"\n{keys}")
    }

    fn path() -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().expect("temporary directory");
        let path = dir.path().join("plurimail.toml");
        (dir, path)
    }

    #[test]
    fn legacy_limit_keys_are_read() {
        let (_dir, path) = path();
        fs::write(&path, config(concat!(
            "ek_siniri = 25000000\ndolum_hesap = 4\nparca_genisligi = 50\n",
            "baglanma_suresi = 10\nkomut_suresi = 1500\ngonderim_suresi = 30\noauth_suresi = 30\n",
        ))).expect("legacy configuration");
        assert_eq!(read_limits_in(&path, language()).unwrap(), limits());
    }

    #[test]
    fn canonical_limit_keys_are_read() {
        let (_dir, path) = path();
        fs::write(&path, config(concat!(
            "attachment_limit_bytes = 25000000\nsync_accounts = 4\nsync_batch = 50\n",
            "connect_timeout = 10\nidle_timeout = 1500\nsmtp_timeout = 30\noauth_timeout = 30\n",
        ))).expect("canonical configuration");
        assert_eq!(read_limits_in(&path, language()).unwrap(), limits());
    }

    #[test]
    fn matching_legacy_and_canonical_keys_are_accepted() {
        let (_dir, path) = path();
        fs::write(&path, config(concat!(
            "attachment_limit_bytes = 25000000\nek_siniri = 25000000\n",
            "sync_accounts = 4\ndolum_hesap = 4\nsync_batch = 50\nparca_genisligi = 50\n",
            "connect_timeout = 10\nbaglanma_suresi = 10\nidle_timeout = 1500\nkomut_suresi = 1500\n",
            "smtp_timeout = 30\ngonderim_suresi = 30\noauth_timeout = 30\noauth_suresi = 30\n",
        ))).expect("matching aliases");
        assert_eq!(read_limits_in(&path, language()).unwrap(), limits());
    }

    #[test]
    fn conflicting_limit_keys_are_rejected() {
        let (_dir, path) = path();
        fs::write(&path, config(concat!(
            "attachment_limit_bytes = 25000000\nek_siniri = 24999999\n",
            "sync_accounts = 4\nsync_batch = 50\nconnect_timeout = 10\n",
            "idle_timeout = 1500\nsmtp_timeout = 30\noauth_timeout = 30\n",
        ))).expect("conflicting configuration");
        let error = read_limits_in(&path, language()).unwrap_err();
        assert!(error.contains("attachment_limit_bytes"), "{error}");
        assert!(error.contains("ek_siniri"), "{error}");
    }

    #[test]
    fn writing_does_not_resolve_a_conflict() {
        let (_dir, path) = path();
        let before = config(concat!(
            "attachment_limit_bytes = 25000000\nek_siniri = 24999999\n",
            "sync_accounts = 4\nsync_batch = 50\nconnect_timeout = 10\n",
            "idle_timeout = 1500\nsmtp_timeout = 30\noauth_timeout = 30\n",
        ));
        fs::write(&path, &before).expect("conflicting configuration");
        assert!(write_limits_in(&path, &limits(), language()).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
    }

    #[test]
    fn successful_write_keeps_both_names_for_rollback() {
        let (_dir, path) = path();
        fs::write(&path, config(concat!(
            "ek_siniri = 1\ndolum_hesap = 4\nparca_genisligi = 50\n",
            "baglanma_suresi = 10\nkomut_suresi = 20\ngonderim_suresi = 30\noauth_suresi = 40\n",
        ))).expect("legacy configuration");
        write_limits_in(&path, &limits(), language()).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("attachment_limit_bytes = 25000000"), "{text}");
        assert!(text.contains("ek_siniri = 25000000"), "{text}");
        assert!(text.contains("sync_accounts = 4"), "{text}");
        assert!(text.contains("dolum_hesap = 4"), "{text}");
        assert_eq!(read_limits_in(&path, language()).unwrap(), limits());
    }

    #[test]
    fn startup_prepares_existing_aliases_and_keeps_old_release_edits() {
        let (_dir, path) = path();
        fs::write(&path, config(concat!(
            "attachment_limit_bytes = 25000000\nek_siniri = 25000000\n",
            "sync_accounts = 4\nsync_batch = 50\n",
            "connect_timeout = 10\nidle_timeout = 1500\nsmtp_timeout = 30\noauth_timeout = 30\n",
        ))).unwrap();

        assert_eq!(prepare_limits_in(&path, language()).unwrap(), limits());
        let previous_release = fs::read_to_string(&path).unwrap().replace("ek_siniri = 25000000", "ek_siniri = 12000000");
        fs::write(&path, &previous_release).unwrap();
        let updated = prepare_limits_in(&path, language()).unwrap();
        assert_eq!(updated.attach_bytes, 12_000_000);
        assert_eq!(fs::read_to_string(&path).unwrap(), previous_release);

        write_limits_in(&path, &updated, language()).unwrap();
        let reconciled = fs::read_to_string(&path).unwrap();
        assert!(reconciled.contains("attachment_limit_bytes = 12000000"));
        assert!(reconciled.contains("ek_siniri = 12000000"));
        let different_edits = reconciled.replace("ek_siniri = 12000000", "ek_siniri = 15000000")
            .replacen("attachment_limit_bytes = 12000000", "attachment_limit_bytes = 17000000", 1);
        fs::write(&path, &different_edits).unwrap();
        assert!(prepare_limits_in(&path, language()).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), different_edits);
    }
}
