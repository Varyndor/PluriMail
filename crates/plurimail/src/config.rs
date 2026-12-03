// Bu dosyaya uygulanan AGPL-3.0 ek koşulları depo kökündeki NOTICE.md dosyasındadır.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};

use serde::Deserialize;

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

const LIMIT_KEYS: [&str; 7] = [
    "ek_siniri",
    "dolum_hesap",
    "parca_genisligi",
    "baglanma_suresi",
    "komut_suresi",
    "gonderim_suresi",
    "oauth_suresi",
];

static RUNNING_LIMITS: OnceLock<RwLock<(PathBuf, Limits)>> = OnceLock::new();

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
    if let Some(state) = RUNNING_LIMITS.get().and_then(|running| running.read().ok()) && state.0 == path {
        return Ok(state.1.clone());
    }
    read_limits(path)
}

pub fn read_limits(path: &Path) -> Result<Limits, String> {
    let text = fs::read_to_string(path).map_err(|_| "ayar dosyası okunamadı".to_string())?;
    let value: toml::Value = toml::from_str(&text).map_err(|_| "ayar dosyası okunamadı".to_string())?;
    let table = value.as_table().ok_or_else(|| "ayar dosyası okunamadı".to_string())?;
    let mut numbers = [0u64; 7];
    for (index, key) in LIMIT_KEYS.iter().enumerate() {
        numbers[index] = match table.get(*key) {
            Some(toml::Value::Integer(value)) if *value > 0 => *value as u64,
            _ => return Err(format!("ayar eksik: {key}")),
        };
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

pub fn write_limits(path: &Path, next: &Limits) -> Result<(), String> {
    static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _writer = WRITING.lock().map_err(|_| "ayar yazılamadı".to_string())?;
    let text = fs::read_to_string(path).map_err(|_| "ayar dosyası okunamadı".to_string())?;
    let value: toml::Value = toml::from_str(&text).map_err(|_| "ayar dosyası okunamadı".to_string())?;
    let mut table = value.as_table().cloned().ok_or_else(|| "ayar dosyası okunamadı".to_string())?;
    let numbers = [
        next.attach_bytes,
        next.pull_accounts,
        next.piece_width,
        next.connect_secs,
        next.command_secs,
        next.send_secs,
        next.oauth_secs,
    ];
    for (key, number) in LIMIT_KEYS.iter().zip(numbers) {
        let value = i64::try_from(number)
            .ok()
            .filter(|value| *value > 0)
            .ok_or_else(|| format!("ayar değeri geçersiz: {key}"))?;
        table.insert((*key).to_string(), toml::Value::Integer(value));
    }
    let text = toml::to_string(&table).map_err(|_| "ayar yazılamadı".to_string())?;
    let nonce = getrandom::u64().map_err(|_| "geçici ayar adı üretilemedi".to_string())?;
    let temp = path.with_extension(format!("{nonce:016x}.partial"));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mode = fs::metadata(path).map_err(|_| "ayar izni okunamadı".to_string())?.permissions().mode();
        options.mode(mode & 0o777);
    }
    let mut file = options.open(&temp).map_err(|_| "geçici ayar açılamadı".to_string())?;
    let saved = file.write_all(text.as_bytes()).and_then(|_| file.sync_all());
    drop(file);
    if saved.and_then(|_| fs::rename(&temp, path)).is_err() {
        fs::remove_file(&temp).ok();
        return Err("ayar yazılamadı".into());
    }
    if let Some(mut state) = RUNNING_LIMITS.get().and_then(|running| running.write().ok()) && state.0 == path {
        state.1 = next.clone();
    }
    Ok(())
}

pub fn load(path: &Path) -> Result<Config, String> {
    let config = read(path)?;
    let local = config.listen.starts_with("127.0.0.1:");
    let bridge = config.listen.starts_with("172.18.0.1:");
    if !local && !bridge {
        return Err("port dışarı açık".to_string());
    }
    Ok(config)
}

fn read(path: &Path) -> Result<Config, String> {
    let text = fs::read_to_string(path).map_err(|_| "ayar dosyası okunamadı".to_string())?;
    let value: toml::Value =
        toml::from_str(&text).map_err(|_| "ayar dosyası okunamadı".to_string())?;
    let table = value
        .as_table()
        .ok_or_else(|| "ayar dosyası okunamadı".to_string())?;

    for key in ["data_dir", "listen", "database_url"] {
        match table.get(key) {
            Some(toml::Value::String(value)) if !value.is_empty() => {}
            _ => return Err(format!("ayar eksik: {key}")),
        }
    }

    value.try_into().map_err(|_| "ayar dosyası okunamadı".to_string())
}
