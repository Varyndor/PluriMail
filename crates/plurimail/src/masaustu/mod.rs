mod ayar;
mod dosya;
mod postgres;
mod profil;
mod yedek;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use plurimail::{calisma, http, setup::Setup};
use tauri::ipc::CapabilityBuilder;
use tauri::webview::{Cookie, DownloadEvent, NewWindowResponse, PageLoadEvent, cookie::SameSite};
use tauri::{Manager, RunEvent, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use tokio::sync::oneshot;
use url::{Origin, Url};

use postgres::StartupError;
use profil::Profil;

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

pub fn run() -> Result<(), String> {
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
        if let Some(root) = development_profile()? {
            let key = Profil::instance_key(&root)?;
            context
                .config_mut()
                .identifier
                .push_str(&format!(".deneme.p{key}"));
        }
        context
    };
    let application = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(window) = app.get_webview_window("ana") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .invoke_handler(tauri::generate_handler![
            dosya::masaustu_indir,
            dosya::masaustu_baglanti_ac
        ])
        .setup(move |app| {
            if let Err(error) = open_window(app, signal, window_control) {
                eprintln!("PluriMail penceresi açılamadı. {error}");
                #[cfg(windows)]
                rfd::MessageDialog::new()
                    .set_title("PluriMail açılamadı")
                    .set_description(error.to_string())
                    .set_level(rfd::MessageLevel::Error)
                    .show();
                app.handle().exit(1);
            }
            Ok(())
        })
        .build(context)
        .map_err(|error| format!("PluriMail penceresi açılamadı. {error}"))?;

    application.run(move |app, event| match event {
        RunEvent::WindowEvent {
            label,
            event: WindowEvent::CloseRequested { api, .. },
            ..
        } if label == "ana" => {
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
    signal: oneshot::Receiver<()>,
    control: Arc<WindowControl>,
) -> Result<(), Box<dyn std::error::Error>> {
    let root = profile_path(app.handle())?;
    let bin = postgres_path(app.handle())?;
    let profile = Profil::lock(root)?;
    let origin = Arc::new(RwLock::new(None::<Origin>));
    let access = Arc::clone(&origin);
    let failure = Arc::new(Mutex::new(None::<StartupFailure>));
    let retry_failure = Arc::clone(&failure);
    let load_failure = Arc::clone(&failure);
    let (menu, on_request, mut backup) = yedek::menu(app)?;
    let preference = ayar::menu(app, &menu, &profile.root, control)?;
    app.manage(Arc::clone(&origin));
    let window = WebviewWindowBuilder::new(app, "ana", WebviewUrl::App("index.html".into()))
        .title("PluriMail")
        .inner_size(1100.0, 720.0)
        .menu(menu)
        .on_menu_event(move |_, event| {
            if !preference(event.id().as_ref()) {
                on_request(event);
            }
        })
        .data_directory(profile.root.join("webview"))
        .initialization_script(include_str!("baglantilar.js"))
        .on_navigation(move |url| {
            if is_splash(url) {
                if url.path() == "/yeniden-dene" {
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
                show_startup(&window, failure.as_ref());
            }
        })
        .build()?;

    tauri::async_runtime::spawn(async move {
        let mut signal = signal;
        let restart = loop {
            let error =
                match serve(&window, &profile, &bin, &origin, &mut backup, &mut signal).await {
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
                show_startup(&window, failure.as_ref());
            }
            match backup
                .wait_for_recovery(&window, &profile, &bin, &mut signal, request, maintenance)
                .await
            {
                yedek::Recovery::Close => break false,
                yedek::Recovery::Restart => break true,
                yedek::Recovery::Retry => show_startup(&window, None),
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
    profile: &Profil,
    bin: &Path,
    origin: &RwLock<Option<Origin>>,
    backup: &mut yedek::Actions,
    signal: &mut oneshot::Receiver<()>,
) -> Result<bool, StartupError> {
    if signal.try_recv().is_ok() {
        return Ok(false);
    }
    let (config, limits) = profile.config()?;
    let active = profile.active_directory()?;
    let (mut database, url, data) = postgres::open(&profile.root, &active, bin).await?;
    let setup = Arc::new(Setup::managed(&url, &data));
    let result = async {
        if signal.try_recv().is_ok() {
            return Ok(false);
        }
        let running = calisma::baslat(Arc::clone(&setup), &config, limits).await?;
        let result = match http::serve_desktop(Arc::clone(&setup), &config).await {
            Ok(http) => {
                let result = match show_mail(window, &http, origin) {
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
) -> Result<(), String> {
    window
        .add_capability(
            CapabilityBuilder::new("masaustu-posta")
                .local(false)
                .webview("ana")
                .remote(format!("{}/*", http.url.origin().ascii_serialization()))
                .permission("masaustu-posta-islemleri"),
        )
        .map_err(|_| "Masaüstü dosya işlemleri hazırlanamadı.")?;
    let cookie = Cookie::build((http::ACCESS_COOKIE, http.access.clone()))
        .domain("127.0.0.1")
        .path("/")
        .http_only(true)
        .same_site(SameSite::Lax)
        .build();
    window
        .set_cookie(cookie)
        .map_err(|_| "Yerel pencere erişimi hazırlanamadı.")?;
    if let Some(session) = &http.session {
        let cookie = Cookie::build((http::SESSION_COOKIE, session.clone()))
            .domain("127.0.0.1")
            .path("/")
            .http_only(true)
            .same_site(SameSite::Strict)
            .build();
        window
            .set_cookie(cookie)
            .map_err(|_| "Masaüstü oturumu açılamadı.")?;
    }
    *origin.write().expect("yerel köken") = Some(http.url.origin());
    if window.navigate(http.url.clone()).is_err() {
        *origin.write().expect("yerel köken") = None;
        return Err("Yerel posta ekranı açılamadı.".into());
    }
    Ok(())
}

fn profile_path(app: &tauri::AppHandle) -> Result<PathBuf, Box<dyn std::error::Error>> {
    #[cfg(debug_assertions)]
    if let Some(path) = development_profile()? {
        return Ok(path);
    }
    #[cfg(windows)]
    {
        let local = app.path().local_data_dir()?;
        let legacy = local.join("PluriMail");
        if has_desktop_profile(&legacy)? {
            return Ok(legacy);
        }
        return Ok(local.join("PluriMail Desktop"));
    }
    #[cfg(unix)]
    {
        let parent = app.path().data_dir()?;
        std::fs::create_dir_all(&parent)?;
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
        "etkin-profil",
        "profil",
        "ayar.toml",
        "webview",
        "bakim-yedekleri",
        "arka-planda-calis",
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
fn development_profile() -> Result<Option<PathBuf>, String> {
    let path = std::env::var_os("PLURIMAIL_MASAUSTU_PROFIL").map(PathBuf::from);
    if path.as_ref().is_some_and(|path| !path.is_absolute()) {
        return Err("Deneme profili mutlak bir yol olmalı.".into());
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

fn show_startup(window: &WebviewWindow, failure: Option<&StartupFailure>) {
    let message = failure.map_or("Yerel posta kutusu hazırlanıyor…", |state| {
        &state.message
    });
    let hide_retry = failure.is_none();
    if let Ok(text) = serde_json::to_string(message) {
        let _ = window.eval(format!(
            "(() => {{ const durum = document.getElementById('durum'); const tekrar = document.getElementById('acilis-tekrar'); if (durum && tekrar) {{ durum.textContent = {text}; tekrar.hidden = {hide_retry}; }} }})()"
        ));
    }
}
