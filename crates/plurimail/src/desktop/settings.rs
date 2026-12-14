use std::fs;
use std::io;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use plurimail::locale::{Language, Preference};
use rfd::{MessageButtons, MessageLevel};
use tauri::menu::{CheckMenuItem, Menu, MenuItem, Submenu};
use tauri::{App, AppHandle, Manager, Wry};

use super::{WindowControl, profile::Profile, recovery};

const BACKGROUND: &str = "background";
const BACKGROUND_MARKER: &str = "arka-planda-calis";
const AUTOSTART: &str = "autostart";
const EXIT: &str = "quit";
const LANGUAGE: &str = "desktop-language-";

enum AutostartError {
    Io(io::Error),
    InvalidExecutablePath,
}

impl From<io::Error> for AutostartError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

pub(super) fn menu(
    app: &App,
    menu: &Menu<Wry>,
    profile: &Arc<Profile>,
    preference: Preference,
    control: Arc<WindowControl>,
) -> tauri::Result<impl Fn(&str) -> bool + use<>> {
    let language = profile.language;
    let marker = profile.root.join(BACKGROUND_MARKER);
    let running = marker.is_file();
    control.background.store(running, Ordering::Relaxed);
    let auto = autostart::enabled(app.handle());
    let auto_enabled = auto.as_ref().is_ok_and(|enabled| *enabled);
    let background = CheckMenuItem::with_id(
        app,
        BACKGROUND,
        language.ui("desktop-background"),
        true,
        running,
        None::<&str>,
    )?;
    let startup = CheckMenuItem::with_id(
        app,
        AUTOSTART,
        language.ui("desktop-autostart"),
        auto.is_ok(),
        auto_enabled,
        None::<&str>,
    )?;
    let exit = MenuItem::with_id(app, EXIT, language.ui("desktop-quit"), true, None::<&str>)?;
    let languages = Submenu::new(app, language.ui("desktop-language"), true)?;
    let mut choices = Vec::new();
    for (choice, label) in std::iter::once((Preference::Automatic, language.ui("desktop-auto")))
        .chain(Language::all().map(|entry| (Preference::Manual(entry), entry.name())))
    {
        let item = CheckMenuItem::with_id(app, format!("{LANGUAGE}{}", choice.code()),
            label, true, preference == choice, None::<&str>)?;
        languages.append(&item)?;
        choices.push((choice, item));
    }
    let preferences = Submenu::with_items(app, language.ui("desktop-menu"), true, &[&languages, &background, &startup, &exit])?;
    menu.append(&preferences)?;

    let app = app.handle().clone();
    let profile = Arc::downgrade(profile);
    let selected = Mutex::new(preference);
    let auto_state = Mutex::new(auto_enabled);
    Ok(move |id: &str| {
        if let Some(choice) = id.strip_prefix(LANGUAGE).and_then(Preference::from_form) {
            let Some(profile) = profile.upgrade() else { return true; };
            let mut selected = selected.lock().expect("desktop language preference");
            let notice = if *selected == choice {
                None
            } else {
                match profile.save_preference(choice) {
                    Ok(()) => {
                        *selected = choice;
                        Some((MessageLevel::Info, if control.background.load(Ordering::Relaxed) {
                            "desktop-language-restart-background"
                        } else {
                            "desktop-language-restart"
                        }))
                    }
                    Err(_) => Some((MessageLevel::Error, "desktop-language-save-error")),
                }
            };
            for (entry, item) in &choices {
                let _ = item.set_checked(entry == &*selected);
            }
            if let Some((level, detail)) = notice
                && let Some(window) = app.get_webview_window("main")
            {
                tauri::async_runtime::spawn(async move {
                    recovery::message(&window, language.ui("desktop-language"), language.ui(detail).into(),
                        level, MessageButtons::Ok).await;
                });
            }
            return true;
        }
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
                (&background, enabled, result.map_err(|error| {
                    tracing::warn!(kind = ?error.kind(), code = ?error.raw_os_error(), "could not save the background setting");
                    "desktop-background-save-error"
                }))
            }
            AUTOSTART => {
                let mut state = auto_state.lock().expect("desktop autostart setting");
                let enabled = !*state;
                let result = autostart::set(&app, enabled);
                if result.is_ok() {
                    *state = enabled;
                }
                (&startup, enabled, result.map_err(|error| match error {
                    AutostartError::Io(error) => {
                        tracing::warn!(kind = ?error.kind(), code = ?error.raw_os_error(), "could not save the autostart setting");
                        "desktop-autostart-save-error"
                    }
                    AutostartError::InvalidExecutablePath => "desktop-autostart-path-error",
                }))
            }
            EXIT => {
                control.stop();
                return true;
            }
            _ => return false,
        };
        let _ = item.set_checked(if outcome.is_ok() { enabled } else { !enabled });
        if let Err(message) = outcome
            && let Some(window) = app.get_webview_window("main")
        {
            tauri::async_runtime::spawn(async move {
                recovery::message(
                    &window,
                    language.ui("desktop-settings-save-error"),
                    language.ui(message).into(),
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

    pub(super) fn set(app: &AppHandle, enabled: bool) -> Result<(), AutostartError> {
        let name = name(app);
        if !enabled {
            return match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, KEY, name.as_ptr()) } {
                ERROR_SUCCESS | ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(()),
                error => Err(io::Error::from_raw_os_error(error as i32).into()),
            };
        }

        let exe = std::env::current_exe()?;
        let command: Vec<u16> = [b'"' as u16]
            .into_iter()
            .chain(dunce::simplified(&exe).as_os_str().encode_wide())
            .chain([b'"' as u16, 0])
            .collect();
        if command.len() > 261 {
            return Err(AutostartError::InvalidExecutablePath);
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
            Err(io::Error::from_raw_os_error(status as i32).into())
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

    pub(super) fn set(app: &AppHandle, enabled: bool) -> Result<(), AutostartError> {
        let entry = entry(app)?;
        if !enabled {
            return remove(&entry).map_err(Into::into);
        }
        let exe = std::env::current_exe()?;
        let exe = exe
            .to_str()
            .filter(|path| !path.contains(['\n', '\r']))
            .ok_or(AutostartError::InvalidExecutablePath)?;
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
        let dir = entry.parent().expect("desktop autostart directory");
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
