mod files;
mod postgres;
mod profile;
mod recovery;
mod settings;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use plurimail::{runtime, locale::{Context as LanguageContext, Language, Preference}, http, setup::Setup};
use tauri::ipc::CapabilityBuilder;
use tauri::webview::{Cookie, DownloadEvent, NewWindowResponse, PageLoadEvent, cookie::SameSite};
use tauri::{Manager, RunEvent, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use tokio::sync::oneshot;
use url::{Origin, Url};

use postgres::StartupError;
use profile::Profile;

struct StartupFailure {
    message: String,
    retry: oneshot::Sender<()>,
}

struct WindowControl {
    background: AtomicBool,
    stop: Mutex<Option<oneshot::Sender<()>>>,
}

impl WindowControl {
    fn stop(&self) {
        if let Some(stop) = self.stop.lock().expect("kapanış durumu").take() {
            let _ = stop.send(());
        }
    }

    fn can_hide(&self) -> bool {
        self.background.load(Ordering::Relaxed)
            && self.stop.lock().expect("kapanış durumu").is_some()
    }
}

pub fn show_error(language: Language, error: &str) {
    let title = language.ui("desktop-open-error");
    eprintln!("{title}. {error}");
    #[cfg(windows)]
    rfd::MessageDialog::new()
        .set_title(title)
        .set_description(error)
        .set_level(rfd::MessageLevel::Error)
        .show();
}

pub fn run(device: LanguageContext) -> Result<(), (Language, String)> {
    let startup_language = device.desktop(Preference::default()).language();
    let (stop, signal) = oneshot::channel();
    let control = Arc::new(WindowControl {
        background: AtomicBool::new(false),
        stop: Mutex::new(Some(stop)),
    });
    let window_control = Arc::clone(&control);
    let context = tauri::generate_context!();
    #[cfg(debug_assertions)]
    let context = {
        let mut context = context;
        if let Some(root) = development_profile(startup_language).map_err(|error| (startup_language, error))? {
            let language = device.desktop(Profile::preference(&root)).language();
            let key = Profile::instance_key(&root, language).map_err(|error| (language, error))?;
            context
                .config_mut()
                .identifier
                .push_str(&format!(".deneme.p{key}"));
        }
        context
    };
    let application = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .invoke_handler(tauri::generate_handler![
            files::desktop_save_attachment,
            files::desktop_open_link
        ])
        .setup(move |app| {
            let mut language = startup_language;
            let result = profile_path(app.handle(), startup_language).and_then(|root| {
                let preference = Profile::preference(&root);
                let context = device.desktop(preference);
                language = context.language();
                open_window(app, root, preference, context, signal, window_control)
            });
            if let Err(error) = result {
                show_error(language, &error);
                app.handle().exit(1);
            }
            Ok(())
        })
        .build(context)
        .map_err(|_| (startup_language, startup_language.ui("desktop-window-error").to_owned()))?;

    application.run(move |app, event| match event {
        RunEvent::WindowEvent {
            label,
            event: WindowEvent::CloseRequested { api, .. },
            ..
        } if label == "main" => {
            api.prevent_close();
            if control.can_hide()
                && app.get_webview_window(&label).is_some_and(|window| window.hide().is_ok())
            {
                return;
            }
            control.stop();
        }
        RunEvent::ExitRequested {
            code: None, api, ..
        } => {
            api.prevent_exit();
            control.stop();
        }
        _ => {}
    });
    Ok(())
}

fn open_window(
    app: &mut tauri::App,
    root: PathBuf,
    preference: Preference,
    context: LanguageContext,
    signal: oneshot::Receiver<()>,
    control: Arc<WindowControl>,
) -> Result<(), String> {
    let language = context.language();
    let bin = postgres_path(app.handle()).map_err(|_| language.ui("desktop-postgres-path"))?;
    #[cfg(unix)]
    if let Some(parent) = root.parent() {
        std::fs::create_dir_all(parent).map_err(|_| language.ui("desktop-profile-create"))?;
    }
    let profile = Arc::new(Profile::lock(root, language)?);
    let origin = Arc::new(RwLock::new(None::<Origin>));
    let access = Arc::clone(&origin);
    let failure = Arc::new(Mutex::new(None::<StartupFailure>));
    let retry_failure = Arc::clone(&failure);
    let load_failure = Arc::clone(&failure);
    let (menu, on_request, mut backup) = recovery::menu(app, language)
        .map_err(|_| language.ui("desktop-menu-error"))?;
    let on_preference = settings::menu(app, &menu, &profile, preference, control)
        .map_err(|_| language.ui("desktop-menu-error"))?;
    app.manage(Arc::clone(&origin));
    app.manage(language);
    let texts = serde_json::json!({
        "close": language.ui("desktop-close"),
        "unavailable": language.ui("desktop-file-unavailable"),
        "failed": language.ui("desktop-file-failed"),
        "saved": language.ui("desktop-file-saved"),
    });
    let window = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("PluriMail")
        .inner_size(1100.0, 720.0)
        .menu(menu)
        .on_menu_event(move |_, event| {
            if !on_preference(event.id().as_ref()) {
                on_request(event);
            }
        })
        .data_directory(profile.root.join("webview"))
        .initialization_script(format!("({})({texts});", include_str!("links.js")))
        .on_navigation(move |url| {
            if is_splash(url) {
                if url.path() == "/retry" {
                    if let Some(failure) = retry_failure.lock().expect("açılış durumu").take() {
                        let _ = failure.retry.send(());
                    }
                    return false;
                }
                return matches!(url.path(), "/" | "/index.html");
            }
            access.read().expect("yerel köken").as_ref() == Some(&url.origin())
        })
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .on_download(|_, event| !matches!(event, DownloadEvent::Requested { .. }))
        .on_page_load(move |window, page| {
            if page.event() == PageLoadEvent::Finished && is_splash(page.url()) {
                let failure = load_failure.lock().expect("açılış durumu");
                show_startup(&window, language, failure.as_ref());
            }
        })
        .build().map_err(|_| language.ui("desktop-window-error"))?;

    tauri::async_runtime::spawn(async move {
        let mut signal = signal;
        let restart = loop {
            let error =
                match serve(&window, &profile, &bin, &origin, &mut backup, &mut signal, context).await {
                    Ok(restart) => break restart,
                    Err(error) => error,
                };
            let (message, maintenance) = match error {
                StartupError::Maintenance(message) => (message, true),
                StartupError::Failed(message) => (message, false),
            };
            let (retry, request) = oneshot::channel();
            {
                let mut failure = failure.lock().expect("açılış durumu");
                *failure = Some(StartupFailure { message, retry });
                show_startup(&window, language, failure.as_ref());
            }
            match backup
                .wait_for_recovery(&window, &profile, &bin, &mut signal, request, maintenance)
                .await
            {
                recovery::Recovery::Close => break false,
                recovery::Recovery::Restart => break true,
                recovery::Recovery::Retry => show_startup(&window, language, None),
            }
        };
        drop(profile);
        let _ = window.hide();
        if restart {
            window.app_handle().request_restart();
        } else {
            window.app_handle().exit(0);
        }
    });
    Ok(())
}

async fn serve(
    window: &WebviewWindow,
    profile: &Profile,
    bin: &Path,
    origin: &RwLock<Option<Origin>>,
    backup: &mut recovery::Actions,
    signal: &mut oneshot::Receiver<()>,
    context: LanguageContext,
) -> Result<bool, StartupError> {
    if signal.try_recv().is_ok() {
        return Ok(false);
    }
    let (config, limits) = profile.config()?;
    let active = profile.active_directory()?;
    let language = profile.language;
    let (mut database, url, data) = postgres::open(&profile.root, &active, bin, language).await?;
    let setup = Arc::new(Setup::managed(&url, &data));
    let result = async {
        if signal.try_recv().is_ok() {
            return Ok(false);
        }
        let running = runtime::start_in(Arc::clone(&setup), &config, limits, language).await?;
        let result = match http::serve_desktop(Arc::clone(&setup), &config, context).await {
            Ok(http) => {
                let result = match show_mail(window, &http, origin, language) {
                    Ok(()) => Ok(backup
                        .wait_for_exit(window, &http, &setup, profile, bin, signal)
                        .await),
                    Err(error) => Err(error.into()),
                };
                http.shutdown().await;
                result
            }
            Err(error) => Err(error.into()),
        };
        running.shutdown().await;
        result
    }
    .await;
    setup.close_pool().await;
    if let Err(error) = database.shutdown().await {
        tracing::warn!("{error}");
    }
    result
}

fn show_mail(
    window: &WebviewWindow,
    http: &http::DesktopHttp,
    origin: &RwLock<Option<Origin>>,
    language: Language,
) -> Result<(), String> {
    window
        .add_capability(
            CapabilityBuilder::new("desktop-mail")
                .local(false)
                .webview("main")
                .remote(format!("{}/*", http.url.origin().ascii_serialization()))
                .permission("desktop-mail-actions"),
        )
        .map_err(|_| language.ui("desktop-web-files"))?;
    let cookie = Cookie::build((http::ACCESS_COOKIE, http.access.clone()))
        .domain("127.0.0.1")
        .path("/")
        .http_only(true)
        .same_site(SameSite::Lax)
        .build();
    window
        .set_cookie(cookie)
        .map_err(|_| language.ui("desktop-web-access"))?;
    if let Some(session) = &http.session {
        let cookie = Cookie::build((http::SESSION_COOKIE, session.clone()))
            .domain("127.0.0.1")
            .path("/")
            .http_only(true)
            .same_site(SameSite::Strict)
            .build();
        window
            .set_cookie(cookie)
            .map_err(|_| language.ui("desktop-web-session"))?;
    }
    *origin.write().expect("yerel köken") = Some(http.url.origin());
    if window.navigate(http.url.clone()).is_err() {
        *origin.write().expect("yerel köken") = None;
        return Err(language.ui("desktop-web-open").into());
    }
    Ok(())
}

fn profile_path(app: &tauri::AppHandle, language: Language) -> Result<PathBuf, String> {
    #[cfg(debug_assertions)]
    if let Some(path) = development_profile(language)? {
        return Ok(path);
    }
    #[cfg(windows)]
    {
        let local = app.path().local_data_dir().map_err(|_| language.ui("desktop-profile-path"))?;
        let legacy = local.join("PluriMail");
        if has_desktop_profile(&legacy).map_err(|_| language.ui("desktop-profile-path"))? {
            return Ok(legacy);
        }
        return Ok(local.join("PluriMail Desktop"));
    }
    #[cfg(unix)]
    {
        let parent = app.path().data_dir().map_err(|_| language.ui("desktop-profile-path"))?;
        Ok(parent.join("plurimail"))
    }
}

#[cfg(windows)]
fn has_desktop_profile(path: &Path) -> Result<bool, std::io::Error> {
    if !path.is_dir() {
        return Ok(false);
    }
    for marker in [
        "plurimail.lock",
        "active-profile",
        "etkin-profil",
        "profil",
        "ayar.toml",
        "webview",
        "bakim-yedekleri",
        "arka-planda-calis",
        "language",
        "dil",
    ] {
        if path.join(marker).try_exists()? {
            return Ok(true);
        }
    }
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        if entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with("profil-"))
            && entry.file_type()?.is_dir()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(debug_assertions)]
fn development_profile(language: Language) -> Result<Option<PathBuf>, String> {
    let path = std::env::var_os("PLURIMAIL_MASAUSTU_PROFIL").map(PathBuf::from);
    if path.as_ref().is_some_and(|path| !path.is_absolute()) {
        return Err(language.ui("desktop-debug-profile-absolute").into());
    }
    Ok(path)
}

fn postgres_path(app: &tauri::AppHandle) -> Result<PathBuf, Box<dyn std::error::Error>> {
    #[cfg(debug_assertions)]
    if let Some(path) = std::env::var_os("PLURIMAIL_PG_BIN") {
        return Ok(PathBuf::from(path));
    }
    Ok(app.path().resource_dir()?.join("postgresql").join("bin"))
}

fn is_splash(url: &Url) -> bool {
    url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(
            (url.scheme(), url.host_str()),
            ("tauri", Some("localhost")) | ("http", Some("tauri.localhost"))
        )
}

fn show_startup(window: &WebviewWindow, language: Language, failure: Option<&StartupFailure>) {
    let message = failure.map_or(language.ui("desktop-starting"), |state| {
        &state.message
    });
    let state = serde_json::json!({
        "lang": language.code(), "dir": language.direction(), "message": message,
        "retry": language.ui("desktop-retry"), "hideRetry": failure.is_none()
    });
    let _ = window.eval(format!(r#"((state) => {{
        const status = document.getElementById('status');
        const retry = document.getElementById('startup-retry');
        if (!status || !retry) return;
        document.documentElement.lang = state.lang;
        document.documentElement.dir = state.dir;
        status.textContent = state.message;
        status.hidden = false;
        retry.textContent = state.retry;
        retry.hidden = state.hideRetry;
    }})({state})"#));
}
