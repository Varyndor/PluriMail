use std::fs;
use std::io;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use rfd::{MessageButtons, MessageLevel};
use tauri::menu::{CheckMenuItem, Menu, MenuItem, Submenu};
use tauri::{App, AppHandle, Manager, Wry};

use super::{WindowControl, yedek};

const BACKGROUND: &str = "arka-planda-calis";
const AUTOSTART: &str = "oturumla-baslat";
const EXIT: &str = "uygulamadan-cik";

pub(super) fn menu(
    app: &App,
    menu: &Menu<Wry>,
    profile: &Path,
    control: Arc<WindowControl>,
) -> tauri::Result<impl Fn(&str) -> bool + use<>> {
    let marker = profile.join(BACKGROUND);
    let running = marker.is_file();
    control.background.store(running, Ordering::Relaxed);
    let auto = autostart::enabled(app.handle());
    let auto_enabled = auto.as_ref().is_ok_and(|enabled| *enabled);
    let background = CheckMenuItem::with_id(
        app,
        BACKGROUND,
        "Arka planda çalış",
        true,
        running,
        None::<&str>,
    )?;
    let startup = CheckMenuItem::with_id(
        app,
        AUTOSTART,
        "Masaüstü açılınca PluriMail’i de aç",
        auto.is_ok(),
        auto_enabled,
        None::<&str>,
    )?;
    let exit = MenuItem::with_id(app, EXIT, "PluriMail’i kapat", true, None::<&str>)?;
    let preferences = Submenu::with_items(app, "&Masaüstü", true, &[&background, &startup, &exit])?;
    menu.append(&preferences)?;

    let app = app.handle().clone();
    let auto_state = Mutex::new(auto_enabled);
    Ok(move |id: &str| {
        let (item, enabled, outcome) = match id {
            BACKGROUND => {
                let enabled = !control.background.load(Ordering::Relaxed);
                let result = if enabled {
                    fs::OpenOptions::new()
                        .write(true)
                        .create(true)
                        .truncate(false)
                        .open(&marker)
                        .map(drop)
                } else {
                    remove(&marker)
                };
                if result.is_ok() {
                    control.background.store(enabled, Ordering::Relaxed);
                }
                (&background, enabled, result)
            }
            AUTOSTART => {
                let mut state = auto_state.lock().expect("oturum açılışı ayarı");
                let enabled = !*state;
                let result = autostart::set(&app, enabled);
                if result.is_ok() {
                    *state = enabled;
                }
                (&startup, enabled, result)
            }
            EXIT => {
                control.stop();
                return true;
            }
            _ => return false,
        };
        let _ = item.set_checked(if outcome.is_ok() { enabled } else { !enabled });
        if let Err(error) = outcome
            && let Some(window) = app.get_webview_window("ana")
        {
            tauri::async_runtime::spawn(async move {
                yedek::message(
                    &window,
                    "Masaüstü ayarı kaydedilemedi",
                    error.to_string(),
                    MessageLevel::Error,
                    MessageButtons::Ok,
                )
                .await;
            });
        }
        true
    })
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

#[cfg(windows)]
mod autostart {
    use super::*;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{
        ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS,
    };
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
    };

    const KEY: *const u16 = windows_sys::w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

    fn name(app: &AppHandle) -> Vec<u16> {
        app.config().identifier.encode_utf16().chain([0]).collect()
    }

    pub fn enabled(app: &AppHandle) -> io::Result<bool> {
        let mut size = 0;
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                KEY,
                name(app).as_ptr(),
                RRF_RT_REG_SZ,
                null_mut(),
                null_mut(),
                &mut size,
            )
        };
        match status {
            ERROR_SUCCESS => Ok(size > size_of::<u16>() as u32),
            ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(false),
            error => Err(io::Error::from_raw_os_error(error as i32)),
        }
    }

    pub fn set(app: &AppHandle, enabled: bool) -> io::Result<()> {
        let name = name(app);
        if !enabled {
            return match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, KEY, name.as_ptr()) } {
                ERROR_SUCCESS | ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(()),
                error => Err(io::Error::from_raw_os_error(error as i32)),
            };
        }

        let exe = std::env::current_exe()?;
        let command: Vec<u16> = [b'"' as u16]
            .into_iter()
            .chain(dunce::simplified(&exe).as_os_str().encode_wide())
            .chain([b'"' as u16, 0])
            .collect();
        if command.len() > 261 {
            return Err(io::Error::other(
                "PluriMail yolu Windows oturum açılışı için çok uzun.",
            ));
        }
        let status = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                KEY,
                name.as_ptr(),
                REG_SZ,
                command.as_ptr().cast(),
                (command.len() * size_of::<u16>()) as u32,
            )
        };
        if status == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(status as i32))
        }
    }
}

#[cfg(target_os = "linux")]
mod autostart {
    use super::*;
    use std::io::Write;
    use std::path::PathBuf;

    fn entry(app: &AppHandle) -> io::Result<PathBuf> {
        let config = app.path().config_dir().map_err(io::Error::other)?;
        Ok(config
            .join("autostart")
            .join(format!("{}.desktop", app.config().identifier)))
    }

    pub fn enabled(app: &AppHandle) -> io::Result<bool> {
        entry(app)?.try_exists()
    }

    pub fn set(app: &AppHandle, enabled: bool) -> io::Result<()> {
        let entry = entry(app)?;
        if !enabled {
            return remove(&entry);
        }
        let exe = std::env::current_exe()?;
        let exe = exe
            .to_str()
            .filter(|path| !path.contains(['\n', '\r']))
            .ok_or_else(|| io::Error::other("PluriMail yolu oturum açılışı için geçersiz."))?;
        let mut argument = String::new();
        for character in exe.chars() {
            match character {
                '\\' | '"' | '$' | '\x60' => argument.push('\\'),
                '%' => argument.push('%'),
                _ => {}
            }
            argument.push(character);
        }
        let argument = argument.replace('\\', "\\\\").replace('\t', "\\t");
        let executable = exe.replace('\\', "\\\\").replace('\t', "\\t");
        let dir = entry.parent().expect("oturum açılışı klasörü");
        fs::create_dir_all(dir)?;
        let mut staged = tempfile::NamedTempFile::new_in(dir)?;
        writeln!(
            staged,
            "[Desktop Entry]\nType=Application\nName=PluriMail\nExec=\"{argument}\"\nTryExec={executable}\nTerminal=false"
        )?;
        staged.persist(entry).map_err(|error| error.error)?;
        Ok(())
    }
}
