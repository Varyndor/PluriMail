// Bu dosyaya uygulanan AGPL-3.0 ek koşulları depo kökündeki NOTICE.md dosyasındadır.

use tracing_subscriber::EnvFilter;
use crate::locale::{Language, operator_language};

pub fn line(account: &str, work: &str, result: &str, millis: u64) -> String {
    let forbidden = ["parola", "token", "anahtar", "çerez", "gövde", "konu", "kimden", "kime"];
    let account = account.split('@').next().unwrap_or(account);
    let mut text = format!("{account} {work} {result} {millis}");
    for word in forbidden {
        if text.to_ascii_lowercase().contains(word) {
            text = text.replace(word, "");
        }
    }
    text
}

pub fn count(states: &[(&str, &str)], used: u64, total: u64) -> Result<String, String> {
    count_in(states, used, total, operator_language())
}

pub fn count_in(states: &[(&str, &str)], used: u64, total: u64, language: Language) -> Result<String, String> {
    let mut bagli = 0;
    let mut kopuk = 0;
    let mut hatali = 0;
    let mut doluyor = 0;
    for (address, status) in states {
        if address.contains('@') { return Err(language.ui("operator-pulse-private").into()); }
        match *status {
            "bagli" => bagli += 1,
            "kopuk" => kopuk += 1,
            "hatali" => hatali += 1,
            "doluyor" => doluyor += 1,
            _ => {}
        }
    }
    if total == 0 { return Err(language.ui("operator-pulse-disk").into()); }
    let line = format!("event=mail_pulse bağlı={bagli} kopuk={kopuk} hatalı={hatali} doluyor={doluyor} disk={used}/{total}");
    let lower = line.to_ascii_lowercase();
    for word in ["@", "password", "parola", "çerez", "gövde"] {
        if lower.contains(word) { return Err(language.ui("operator-pulse-private").into()); }
    }
    Ok(format!("{line} {}", language.ui("operator-pulse")))
}

pub async fn pulse(url: &str, root: &std::path::Path) -> Result<String, String> {
    pulse_with(&crate::setup::Setup::open(url, root)).await
}

pub async fn pulse_with(setup: &crate::setup::Setup) -> Result<String, String> {
    pulse_with_in(setup, operator_language()).await
}

pub(crate) async fn pulse_with_in(setup: &crate::setup::Setup, language: Language) -> Result<String, String> {
    let book = setup.book().await.map_err(|_| language.ui("operator-pulse-status"))?;
    let rows = book.states().await.map_err(|_| language.ui("operator-pulse-status"))?;
    let states = rows.iter().map(|(_address, status)| ("hesap", status.as_str())).collect::<Vec<_>>();
    let root = setup.root().to_path_buf();
    let (used, total) = tokio::task::spawn_blocking(move || disk(&root)).await
        .ok().and_then(Result::ok).ok_or(language.ui("operator-pulse-disk"))?;
    count_in(&states, used, total, language)
}

pub fn disk(root: &std::path::Path) -> Result<(u64, u64), String> {
    let (free, total) = capacity(root)?;
    Ok((total.saturating_sub(free), total))
}

#[cfg(unix)]
fn capacity(root: &std::path::Path) -> Result<(u64, u64), String> {
    let stats = rustix::fs::statvfs(root).map_err(|_| "disk okunamadı".to_string())?;
    Ok((stats.f_bfree.saturating_mul(stats.f_frsize), stats.f_blocks.saturating_mul(stats.f_frsize)))
}

#[cfg(windows)]
fn capacity(root: &std::path::Path) -> Result<(u64, u64), String> {
    use std::os::windows::ffi::OsStrExt;
    let path: Vec<u16> = root.as_os_str().encode_wide().chain([0]).collect();
    let mut total = 0;
    let mut free = 0;
    // GetDiskFreeSpaceExW writes to the two output variables for a terminated directory path.
    let ok = unsafe { windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(path.as_ptr(), std::ptr::null_mut(), &mut total, &mut free) };
    if ok == 0 { return Err("disk okunamadı".into()); }
    Ok((free, total))
}

pub fn init() {
    // The IMAP wire trace includes credentials and message bodies.
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"))
        .add_directive("async_imap::imap_stream=debug".parse().expect("IMAP log filtresi"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .with_ansi(false)
        .with_writer(std::io::stderr)
        .init();
}
