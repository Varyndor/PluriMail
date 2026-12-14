// Bu dosyaya uygulanan AGPL-3.0 ek koşulları depo kökündeki NOTICE.md dosyasındadır.

use std::collections::{HashMap, VecDeque};
use std::net::IpAddr;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use std::sync::Arc;

use axum::extract::rejection::RawFormRejection;
use axum::extract::{Form, Query, RawForm, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::net::TcpListener;
use tokio::sync::{Mutex, broadcast, oneshot};

use crate::accounts::{AccountBook, FolderError, FolderSelectionError, OAuthApp, Provider};
use crate::locale::{Context as LanguageContext, Language, Preference};
use crate::engine::PartError;
use crate::mailbox::{BodyState, LetterHead};
use crate::session::{Login, Security};
use crate::setup::SetupError;

#[cfg(feature = "desktop")]
mod desktop_oauth;
mod templates;

#[derive(Clone)]
struct Gate {
    marks: broadcast::Sender<Mark>,
    setup: Option<Arc<crate::setup::Setup>>,
    config: Option<Arc<std::path::PathBuf>>,
    sessions: Arc<Mutex<VecDeque<(String, Instant)>>>,
    fails: Arc<Mutex<HashMap<String, (u32, Instant)>>>,
    trusted_proxy: Option<IpAddr>,
    account_writes: Arc<Mutex<()>>,
    oauth_requests: Arc<Mutex<HashMap<String, OAuthRequest>>>,
    #[cfg(feature = "desktop")]
    desktop_language: Option<LanguageContext>,
    #[cfg(feature = "desktop")]
    desktop_callback: Option<desktop_oauth::CallbackStatus>,
}

impl Gate {
    fn is_desktop(&self) -> bool {
        #[cfg(feature = "desktop")]
        { self.desktop_callback.is_some() }
        #[cfg(not(feature = "desktop"))]
        { false }
    }

    fn oauth_app(&self, provider: Provider) -> Result<OAuthApp, String> {
        self.setup.as_ref().ok_or("Kurulum yok.")?.oauth.app_for(provider, self.is_desktop())
    }
}

#[derive(Clone, Serialize)]
struct Mark {
    account: String,
    folder: String,
    uid: u32,
}

static GATE: OnceLock<Gate> = OnceLock::new();
const SESSION_AGE: Duration = Duration::from_secs(12 * 60 * 60);
const OAUTH_AGE: Duration = Duration::from_secs(600);
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const SESSION_COOKIE: &str = "oturum";
const LANGUAGE_COOKIE: &str = "plurimail_language";
const LEGACY_LANGUAGE_COOKIE: &str = "plurimail_dil";
const LANGUAGE_COOKIE_AGE: u64 = 365 * 24 * 60 * 60;
const PRIVATE_NO_STORE: HeaderValue = HeaderValue::from_static("private, no-store");

pub async fn serve_config(
    url: &str,
    root: &std::path::Path,
    config: &std::path::Path,
) -> Result<(String, oneshot::Sender<()>), String> {
    let setup = Arc::new(crate::setup::Setup::open(url, root));
    let (marks, _) = broadcast::channel(32);
    let gate = Gate {
        marks,
        setup: Some(setup),
        config: Some(Arc::new(config.to_path_buf())),
        sessions: Arc::new(Mutex::new(VecDeque::new())),
        fails: Arc::new(Mutex::new(HashMap::new())),
        trusted_proxy: None,
        account_writes: Arc::default(),
        oauth_requests: Arc::default(),
        #[cfg(feature = "desktop")]
        desktop_language: None,
        #[cfg(feature = "desktop")]
        desktop_callback: None,
    };
    bind("127.0.0.1:0", gate).await
}

pub async fn serve_setup(
    url: &str,
    root: &std::path::Path,
) -> Result<(String, oneshot::Sender<()>), String> {
    let setup = Arc::new(crate::setup::Setup::open(url, root));
    let (marks, _) = broadcast::channel(32);
    let gate = Gate {
        marks,
        setup: Some(setup),
        config: None,
        sessions: Arc::new(Mutex::new(VecDeque::new())),
        fails: Arc::new(Mutex::new(HashMap::new())),
        trusted_proxy: None,
        account_writes: Arc::default(),
        oauth_requests: Arc::default(),
        #[cfg(feature = "desktop")]
        desktop_language: None,
        #[cfg(feature = "desktop")]
        desktop_callback: None,
    };
    bind("127.0.0.1:0", gate).await
}

pub async fn listen(address: &str, url: &str, root: &std::path::Path, config: &std::path::Path) -> Result<(), String> {
    let setup = Arc::new(crate::setup::Setup::open(url, root));
    listen_with(address, setup, config).await
}

pub async fn listen_with(address: &str, setup: Arc<crate::setup::Setup>, config: &std::path::Path) -> Result<(), String> {
    let language = crate::locale::operator_language();
    let trusted_proxy = std::env::var_os("PLURIMAIL_TRUSTED_PROXY_IP").map(|value| {
        value.to_str().and_then(|ip| ip.parse().ok()).ok_or(language.ui("operator-invalid-proxy"))
    }).transpose()?;
    let gate = configured_gate(setup, config, trusted_proxy);
    let app = router(gate).into_make_service_with_connect_info::<std::net::SocketAddr>();
    let listener = TcpListener::bind(address)
        .await
        .map_err(|_| language.ui("operator-http-bind"))?;
    let bound = listener.local_addr().map_err(|_| language.ui("operator-http-address"))?;
    tracing::info!("event=http_listening addr={bound} {}", language.ui("operator-http-listening"));
    axum::serve(listener, app)
        .await
        .map_err(|_| language.ui("operator-http-stopped").into())
}

fn configured_gate(setup: Arc<crate::setup::Setup>, config: &std::path::Path, trusted_proxy: Option<IpAddr>) -> Gate {
    let (marks, _) = broadcast::channel(32);
    Gate {
        marks,
        setup: Some(setup),
        config: Some(Arc::new(config.to_path_buf())),
        sessions: Arc::new(Mutex::new(VecDeque::new())),
        fails: Arc::new(Mutex::new(HashMap::new())),
        trusted_proxy,
        account_writes: Arc::default(),
        oauth_requests: Arc::default(),
        #[cfg(feature = "desktop")]
        desktop_language: None,
        #[cfg(feature = "desktop")]
        desktop_callback: None,
    }
}

#[cfg(feature = "desktop")]
pub use desktop::{ACCESS_COOKIE, DesktopHttp, serve_desktop};

#[cfg(feature = "desktop")]
mod desktop {
    use super::*;
    use axum::http::{Method, header};
    use axum::middleware::{self, Next};
    use std::io::{self, Write};
    use std::path::Path;
    use subtle::ConstantTimeEq;

    pub const ACCESS_COOKIE: &str = "plurimail_masaustu";
    const SESSION_PROOF: &str = "PluriMail masaüstü oturumu";

    pub struct DesktopHttp {
        pub url: url::Url,
        pub access: String,
        pub session: Option<String>,
        gate: Gate,
        stop: Option<oneshot::Sender<()>>,
        task: tokio::task::JoinHandle<()>,
    }

    impl DesktopHttp {
        pub async fn signed_in(&self, token: &str) -> bool {
            session_valid(&self.gate, token).await
        }

        pub async fn shutdown(mut self) {
            if let Some(stop) = self.stop.take() {
                let _ = stop.send(());
            }
            if tokio::time::timeout(Duration::from_secs(5), &mut self.task).await.is_err() {
                self.task.abort();
                let _ = (&mut self.task).await;
            }
        }
    }

    impl Drop for DesktopHttp {
        fn drop(&mut self) { self.task.abort(); }
    }

    pub(super) fn remember(gate: &Gate, language: Language) -> Result<(), &'static str> {
        let error = language.ui("desktop-session-save-failed");
        let setup = gate.setup.as_ref().ok_or(error)?;
        let config = gate.config.as_ref().ok_or(error)?;
        let path = config.with_file_name("masaustu-oturum");
        let key = crate::setup::Setup::key(setup.root()).map_err(|_| error)?;
        let vault = crate::vault::Vault::new(&key);
        let proof = vault.seal(SESSION_PROOF).map_err(|_| error)?;
        let mut staged = tempfile::NamedTempFile::new_in(path.parent().ok_or(error)?)
            .map_err(|_| error)?;
        staged.write_all(proof.as_bytes()).and_then(|_| staged.as_file().sync_all())
            .map_err(|_| error)?;
        staged.persist(path).map_err(|_| error)?;
        Ok(())
    }

    pub(super) fn forget(gate: &Gate, language: Language) -> Result<(), &'static str> {
        let error = language.ui("desktop-session-remove-failed");
        let config = gate.config.as_ref().ok_or(error)?;
        match std::fs::remove_file(config.with_file_name("masaustu-oturum")) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(error),
        }
    }

    async fn resume(setup: &crate::setup::Setup, config: &Path) -> Result<Option<String>, String> {
        let proof = match std::fs::read_to_string(config.with_file_name("masaustu-oturum")) {
            Ok(proof) => proof,
            Err(error) if matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::InvalidData) => return Ok(None),
            Err(_) => return Err("Masaüstü oturum kaydı okunamadı.".into()),
        };
        if !setup.ready().await? { return Ok(None); }
        let vault = crate::vault::Vault::new(&crate::setup::Setup::key(setup.root())?);
        // A restored profile with a different vault must establish its own session.
        if !vault.open(&proof).is_ok_and(|value| value == SESSION_PROOF) { return Ok(None); }
        new_session_token().map(Some)
    }

    pub async fn serve_desktop(setup: Arc<crate::setup::Setup>, config: &std::path::Path, context: LanguageContext) -> Result<DesktopHttp, String> {
        let language = context.language();
        let listener = TcpListener::bind("127.0.0.1:0").await.map_err(|_| language.ui("operator-http-bind"))?;
        let address = listener.local_addr().map_err(|_| language.ui("operator-http-address"))?;
        let host = address.to_string();
        let origin = format!("http://{host}");
        let url = url::Url::parse(&origin).map_err(|_| language.ui("operator-http-address"))?;
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).map_err(|_| language.ui("desktop-web-access"))?;
        let access = bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
        let expected = access.clone();
        let session = resume(&setup, config).await.map_err(|_| language.ui("desktop-web-session"))?;
        let mut gate = configured_gate(setup, config, None);
        gate.desktop_language = Some(context);
        if let Some(token) = &session {
            gate.sessions.lock().await.push_back((token.clone(), Instant::now()));
        }
        let receiver = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, crate::accounts::DESKTOP_OAUTH_PORT)).await;
        gate.desktop_callback = Some(if receiver.is_ok() {
            desktop_oauth::CallbackStatus::Ready
        } else {
            desktop_oauth::CallbackStatus::Unavailable
        });
        let app = router(gate.clone()).layer(middleware::from_fn(
            move |request: axum::extract::Request, next: Next| {
                let headers = request.headers();
                let same_host = headers.get(header::HOST).is_some_and(|value| value == host.as_str());
                let same_origin = headers.get(header::ORIGIN).is_some_and(|value| value == origin.as_str());
                let needs_origin = !matches!(*request.method(), Method::GET | Method::HEAD)
                    || headers.contains_key(header::UPGRADE);
                let allowed = same_host && (!needs_origin || same_origin)
                    && cookie(headers, ACCESS_COOKIE).is_some_and(|token| {
                        bool::from(token.as_bytes().ct_eq(expected.as_bytes()))
                    });
                async move {
                    if !allowed { return StatusCode::FORBIDDEN.into_response(); }
                    let mut response = next.run(request).await;
                    response.headers_mut().append(header::CONTENT_SECURITY_POLICY, axum::http::HeaderValue::from_static(
                        "default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self' http://ipc.localhost ipc:; frame-ancestors 'none'; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'self'"
                    ));
                    response
                }
            },
        )).into_make_service_with_connect_info::<std::net::SocketAddr>();
        let (stop, signal) = oneshot::channel();
        let callback_gate = gate.clone();
        let task = tokio::spawn(async move {
            if let Ok(receiver) = receiver {
                let (close_callback, callback_signal) = oneshot::channel();
                let serve = axum::serve(listener, app).with_graceful_shutdown(async {
                    let _ = signal.await;
                    let _ = close_callback.send(());
                });
                let _ = tokio::join!(serve, desktop_oauth::listen(receiver, callback_gate, callback_signal));
            } else {
                let _ = axum::serve(listener, app).with_graceful_shutdown(async { let _ = signal.await; }).await;
            }
        });
        Ok(DesktopHttp { url, access, session, gate, stop: Some(stop), task })
    }
}

pub async fn listen_bare(address: &str) -> Result<(), String> {
    let app = router(gate()).into_make_service_with_connect_info::<std::net::SocketAddr>();
    let listener = TcpListener::bind(address)
        .await
        .map_err(|_| "kapı açılamadı".to_string())?;
    axum::serve(listener, app)
        .await
        .map_err(|_| "kapı kapandı".to_string())
}

pub async fn serve() -> Result<(String, oneshot::Sender<()>), String> {
    bind("127.0.0.1:0", gate()).await
}

async fn bind(address: &str, gate: Gate) -> Result<(String, oneshot::Sender<()>), String> {
    let app = router(gate).into_make_service_with_connect_info::<std::net::SocketAddr>();
    let listener = TcpListener::bind(address)
        .await
        .map_err(|_| "kapı açılamadı".to_string())?;
    let bound = listener
        .local_addr()
        .map_err(|_| "kapı açılamadı".to_string())?;
    let (shutdown, signal) = oneshot::channel();
    tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async {
                signal.await.ok();
            })
            .await
            .ok();
    });
    Ok((format!("http://{bound}"), shutdown))
}

pub fn changed(account: &str, folder: &str, uid: u32) {
    let _ = gate().marks.send(Mark {
        account: account.to_string(),
        folder: folder.to_string(),
        uid,
    });
}

async fn list(State(gate): State<Gate>, headers: axum::http::HeaderMap) -> impl IntoResponse {
    if !known(&gate, &headers).await {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    Json(Vec::<Mark>::new()).into_response()
}

async fn socket(
    State(gate): State<Gate>,
    Query(query): Query<SessionQuery>,
    upgrade: WebSocketUpgrade,
) -> impl IntoResponse {
    if query.oturum.as_deref() != Some("var") {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    upgrade.on_upgrade(move |socket| push(socket, gate)).into_response()
}

async fn push(mut socket: WebSocket, gate: Gate) {
    let mut marks = gate.marks.subscribe();
    while let Ok(mark) = marks.recv().await {
        let text = serde_json::to_string(&mark).unwrap_or_default();
        if socket.send(Message::text(text)).await.is_err() {
            return;
        }
    }
}

fn form_from<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, ()> {
    serde_html_form::from_bytes(bytes).map_err(|_| ())
}

async fn settings_page(State(gate): State<Gate>, headers: axum::http::HeaderMap) -> impl IntoResponse {
    let context = gate_language(&gate, &headers);
    let language = context.language();
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let Some(path) = gate.config.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
    let Ok(limits) = crate::config::limits(path) else {
        return axum::response::Html(settings_form(gate.is_desktop(), None, language.ui("ui-settings-read-failed"), true, None, context)).into_response();
    };
    axum::response::Html(settings_form(gate.is_desktop(), Some(&limits), "", false, None, context)).into_response()
}

async fn save_settings(State(gate): State<Gate>, headers: axum::http::HeaderMap, body: axum::body::Body) -> impl IntoResponse {
    let context = gate_language(&gate, &headers);
    let language = context.language();
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let Some(path) = gate.config.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
    let Ok(bytes) = axum::body::to_bytes(body, 64 * 1024).await else { return StatusCode::BAD_REQUEST.into_response(); };
    let Ok(form) = form_from::<LimitsForm>(&bytes) else { return StatusCode::BAD_REQUEST.into_response(); };
    let kb = match (form.attachment_limit_kb.as_deref(), form.ek_siniri_kb.as_deref()) {
        (Some(canonical), Some(legacy)) if canonical != legacy => return StatusCode::BAD_REQUEST.into_response(),
        (Some(value), Some(_)) | (Some(value), None) => Some(value),
        (None, Some(value)) => Some(value),
        (None, None) => None,
    };
    let bytes_field = match (form.attachment_limit_bytes, form.ek_siniri) {
        (Some(canonical), Some(legacy)) if canonical != legacy => return StatusCode::BAD_REQUEST.into_response(),
        (Some(value), Some(_)) | (Some(value), None) => Some(value),
        (None, Some(value)) => Some(value),
        (None, None) => None,
    };
    let attach_bytes = if let Some(kb) = kb {
        let Some(bytes) = kilobytes_to_bytes(kb, context.format.decimal_input()) else {
            let limits = crate::config::limits(path).ok();
            let notice = format!("{} {}", language.ui("ui-settings-save-failed"), language.ui("web-setting-invalid-size"));
            return Html(settings_form(gate.is_desktop(), limits.as_ref(), &notice, true, Some(kb), context)).into_response();
        };
        if bytes_field.is_some_and(|value| value != bytes) {
            return StatusCode::BAD_REQUEST.into_response();
        }
        bytes
    } else if let Some(bytes) = bytes_field {
        bytes
    } else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Ok(pull_accounts) = form_limit(form.dolum_hesap, form.sync_accounts) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Ok(piece_width) = form_limit(form.parca_genisligi, form.sync_batch) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Ok(connect_secs) = form_limit(form.baglanma_suresi, form.connect_timeout) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Ok(command_secs) = form_limit(form.komut_suresi, form.idle_timeout) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Ok(send_secs) = form_limit(form.gonderim_suresi, form.smtp_timeout) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Ok(oauth_secs) = form_limit(form.oauth_suresi, form.oauth_timeout) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let next = crate::config::Limits {
        attach_bytes,
        pull_accounts,
        piece_width,
        connect_secs,
        command_secs,
        send_secs,
        oauth_secs,
    };
    if crate::config::write_limits_in(path, &next, language).is_err() {
        let notice = language.ui("ui-settings-save-failed");
        return axum::response::Html(settings_form(gate.is_desktop(), Some(&next), notice, true, kb, context)).into_response();
    }
    axum::response::Html(settings_form(gate.is_desktop(), Some(&next), language.ui("ui-settings-saved"), false, None, context)).into_response()
}

fn form_limit(legacy: Option<u64>, canonical: Option<u64>) -> Result<u64, StatusCode> {
    match (legacy, canonical) {
        (Some(legacy), Some(canonical)) if legacy != canonical => Err(StatusCode::BAD_REQUEST),
        (Some(value), Some(_)) | (Some(value), None) => Ok(value),
        (None, Some(value)) => Ok(value),
        (None, None) => Err(StatusCode::BAD_REQUEST),
    }
}

fn kilobytes_to_bytes(value: &str, input: &crate::locale::DecimalInput) -> Option<u64> {
    let ascii_digits = |value: &str| -> Option<String> {
        value.chars().map(|character| {
            if character.is_ascii_digit() {
                Some(character)
            } else {
                input.digits.iter().position(|digit| *digit == character).map(|digit| char::from(b'0' + digit as u8))
            }
        }).collect()
    };
    let value = value.trim();
    let boundary = value.find(['.', ',', input.separator]);
    let whole = ascii_digits(&value[..boundary.unwrap_or(value.len())])?;
    let whole_bytes = whole.parse::<u64>().ok()?.checked_mul(1000)?;
    let mut bytes = whole_bytes;
    if let Some(boundary) = boundary {
        let separator = value[boundary..].chars().next()?;
        let fraction = ascii_digits(&value[boundary + separator.len_utf8()..])?;
        if !(1..=3).contains(&fraction.len())
            || (separator != input.separator && fraction.len() == 3 && whole.len() <= 3 && !whole.starts_with('0'))
        {
            return None;
        }
        bytes = bytes.checked_add(fraction.parse::<u64>().ok()? * 10_u64.pow(3 - fraction.len() as u32))?;
    }
    (1..=i64::MAX as u64).contains(&bytes).then_some(bytes)
}

fn settings_form(desktop: bool, limits: Option<&crate::config::Limits>, notice: &str, error: bool, kb: Option<&str>, context: LanguageContext) -> String {
    settings_document(context, desktop, limits, notice, error, kb, SettingsView::General)
}

#[derive(Clone, Copy)]
enum SettingsView<'a> {
    General,
    Accounts(&'a str),
    Folders(&'a str),
    Senders(&'a str),
    Providers(&'a str),
}

fn settings_notice(notice: &str, error: bool) -> String {
    if notice.is_empty() { String::new() } else {
        let (class, role) = if error { ("form-note error", "alert") } else { ("form-note", "status") };
        format!("<p class=\"{class}\" role=\"{role}\">{}</p>", escape(notice))
    }
}

fn settings_document(context: LanguageContext, desktop: bool, limits: Option<&crate::config::Limits>, notice: &str, error: bool, kb: Option<&str>, view: SettingsView<'_>) -> String {
    let language = context.language();
    let (target, title, content) = match view {
        SettingsView::General => ("general", "ui-settings", ""),
        SettingsView::Accounts(content) => ("accounts", "ui-accounts", content),
        SettingsView::Folders(content) => ("folders", "ui-folders", content),
        SettingsView::Senders(content) => ("sending-addresses", "ui-sending-addresses", content),
        SettingsView::Providers(content) => ("providers", "ui-providers", content),
    };
    let fields = limits.map(|limits| [
        limits.pull_accounts.to_string(), limits.piece_width.to_string(),
        limits.connect_secs.to_string(), limits.command_secs.to_string(),
        limits.send_secs.to_string(), limits.oauth_secs.to_string(),
    ]).unwrap_or_default();
    let input = context.format.decimal_input();
    let input_digits: String = input.digits.iter().collect();
    let kb = kb.map(escape_attr).or_else(|| limits.map(|limits| {
        let bytes = limits.attach_bytes;
        let value = format!("{}.{:03}", bytes / 1000, bytes % 1000);
        let value = value.trim_end_matches('0').trim_end_matches('.');
        let localized: String = value.bytes().map(|byte| {
            if byte == b'.' { input.separator } else { input.digits[(byte - b'0') as usize] }
        }).collect();
        escape_attr(&localized)
    }));
    let current = |section| if target == section { " aria-current=\"page\"" } else { "" };
    let language_card = if matches!(view, SettingsView::General) {
        settings_language_card(context, desktop)
    } else {
        String::new()
    };
    templates::document(include_str!("settings.html"), context, &[
        ("version-label", &escape(&language.version(APP_VERSION))),
        ("version", APP_VERSION),
        ("notice", &settings_notice(notice, error)),
        ("hidden", if limits.is_none() { " hidden" } else { "" }),
        ("sync-accounts", &fields[0]), ("sync-batch", &fields[1]),
        ("connect-timeout", &fields[2]), ("idle-timeout", &fields[3]),
        ("smtp-timeout", &fields[4]), ("oauth-timeout", &fields[5]),
        ("attachment-limit-kb", kb.as_deref().unwrap_or_default()), ("number-format", context.format.code()),
        ("size-digits", &escape_attr(&input_digits)), ("size-decimal", &escape_attr(&input.separator.to_string())),
        ("size-max-bytes", &i64::MAX.to_string()),
        ("settings-heading", &escape(language.ui(title))),
        ("general-active", current("general")), ("account-active", current("accounts")),
        ("folder-active", current("folders")), ("sender-active", current("sending-addresses")),
        ("provider-active", current("providers")), ("attachment-settings", content),
        ("settings-saved", if !error && !notice.is_empty() { " data-settings-save" } else { "" }),
        ("settings-error", if error { " data-settings-error" } else { "" }),
        ("language-choice", &language_card),
        ("official-site", &format!("https://plurimail.com/?dil={}", language.code())),
    ])
}

#[derive(Deserialize)]
struct ProviderSettingsQuery {
    saglayici: Option<Provider>,
    sonuc: Option<String>,
}

#[derive(Deserialize)]
struct ProviderSettingsForm {
    saglayici: Provider,
    istemci: String,
    sir: String,
    donus: String,
    dogrulama: String,
}

fn provider_settings_proof(session: &str) -> String {
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    use sha2::{Digest, Sha256};
    URL_SAFE_NO_PAD.encode(Sha256::digest(format!("plurimail/oauth/settings/{session}").as_bytes()))
}

async fn provider_settings_page(
    State(gate): State<Gate>, headers: axum::http::HeaderMap, Query(query): Query<ProviderSettingsQuery>,
) -> Result<axum::response::Response, StatusCode> {
    let context = gate_language(&gate, &headers);
    let language = context.language();
    if !known(&gate, &headers).await { return Err(StatusCode::UNAUTHORIZED); }
    let session = session_token(&headers).ok_or(StatusCode::UNAUTHORIZED)?;
    let setup = gate.setup.as_ref().ok_or(StatusCode::NOT_FOUND)?;
    let notice = if query.sonuc.as_deref() == Some("kaydedildi") { language.ui("ui-provider-settings-saved") } else { "" };
    Ok(render_provider_settings(context, setup, session, query.saglayici.unwrap_or(Provider::Microsoft), notice, None, gate.is_desktop()))
}

async fn save_provider_settings(
    State(gate): State<Gate>, headers: axum::http::HeaderMap, Form(form): Form<ProviderSettingsForm>,
) -> Result<axum::response::Response, StatusCode> {
    let context = gate_language(&gate, &headers);
    let language = context.language();
    if !known(&gate, &headers).await { return Err(StatusCode::UNAUTHORIZED); }
    let session = session_token(&headers).ok_or(StatusCode::UNAUTHORIZED)?;
    if form.dogrulama != provider_settings_proof(session) { return Err(StatusCode::FORBIDDEN); }
    let setup = gate.setup.as_ref().ok_or(StatusCode::NOT_FOUND)?;
    let _write = gate.account_writes.lock().await;
    if !known(&gate, &headers).await { return Err(StatusCode::UNAUTHORIZED); }
    let key = form.saglayici;
    let desktop = gate.is_desktop();
    let result: Result<(), String> = async {
        let mut tx = setup.pool().await?.begin().await.map_err(|_| language.ui("ui-provider-settings-failed"))?;
        crate::backup::protect_files(&mut tx).await?;
        setup.oauth.save_app(key, OAuthApp {
            client_id: form.istemci.trim().into(),
            client_secret: (!form.sir.trim().is_empty()).then(|| form.sir.trim().into()),
            redirect_uri: form.donus.trim().into(),
        }, desktop)?;
        tx.commit().await.map_err(|_| language.ui("ui-provider-settings-failed").into())
    }.await;
    Ok(match result {
        Ok(()) => axum::response::Redirect::to(&format!("/ayar/saglayicilar?saglayici={}&sonuc=kaydedildi", key.key())).into_response(),
        Err(_) => render_provider_settings(context, setup, session, key, language.ui("ui-provider-settings-failed"), Some(&form), desktop),
    })
}

fn render_provider_settings(
    context: LanguageContext, setup: &crate::setup::Setup, session: &str, selected: Provider,
    notice: &str, posted: Option<&ProviderSettingsForm>, desktop: bool,
) -> axum::response::Response {
    let language = context.language();
    let proof = provider_settings_proof(session);
    let mut content = if desktop {
        templates::fragment(r#"<section class="settings-group" aria-labelledby="oauth-setup-heading">
        <h2 id="oauth-setup-heading">{{ui-desktop-authorization}}</h2>
        <p>{{ui-provider-desktop-help}}</p>
        </section>"#, language)
    } else {
        templates::fragment(r#"<section class="settings-group" aria-labelledby="oauth-setup-heading">
      <h2 id="oauth-setup-heading">{{ui-browser-mail-access}}</h2>
      <p>{{ui-provider-web-help}}</p>
      <div class="oauth-callback-area">
        <label for="oauth-callback-suggestion">{{ui-site-callback}}</label>
        <input id="oauth-callback-suggestion" type="url" readonly aria-describedby="oauth-callback-note">
        <button id="oauth-callback-copy" class="button" type="button">{{ui-copy}}</button>
        <p id="oauth-callback-note" role="status">{{ui-use-site-callback}}</p>
      </div>
    </section>"#, language)
    }.to_owned();
    for provider in Provider::ALL {
        let app = setup.oauth.app_for(provider, desktop).ok();
        let ready = app.is_some();
        let secret_saved = app.as_ref().is_some_and(|app| app.client_secret.is_some());
        let steps = match (provider, desktop) {
            (Provider::Microsoft, true) => language.ui("ui-microsoft-desktop-steps"),
            (Provider::Microsoft, false) => language.ui("ui-microsoft-web-steps"),
            (Provider::Google, true) => language.ui("ui-google-desktop-steps"),
            (Provider::Google, false) => language.ui("ui-google-web-steps"),
            (Provider::Yandex, _) => language.ui("ui-yandex-steps"),
        };
        let submitted = posted.filter(|form| form.saglayici == provider);
        let redirect = if desktop {
            app.as_ref().map(|app| app.redirect_uri.clone()).unwrap_or_else(|| provider.desktop_redirect())
        } else {
            submitted.map(|form| form.donus.clone())
                .or_else(|| app.as_ref().map(|app| app.redirect_uri.clone())).unwrap_or_default()
        };
        let client_id = submitted.map(|form| form.istemci.as_str())
            .or_else(|| app.as_ref().map(|app| app.client_id.as_str())).unwrap_or_default();
        let needs_secret = if desktop { provider == Provider::Yandex } else { provider.secret_required() };
        let secret_note = if secret_saved { language.ui("ui-secret-saved-help") }
            else if needs_secret { language.ui("ui-provider-secret-help") }
            else if desktop && provider == Provider::Google { language.ui("ui-google-secret-help") }
            else { language.ui("ui-web-secret-help") };
        content.push_str(&format!(r#"<details class="settings-group oauth-provider"{open}>
          <summary>{name} <span class="oauth-status" data-ready="{ready}">{state}</span></summary>
          <p>{steps} <a href="{registration}" target="_blank" rel="noopener noreferrer">{msg_ui_app_registration}</a></p>
          <form method="post" action="/ayar/saglayicilar" class="oauth-settings-form"{form_error}>
            <input type="hidden" name="saglayici" value="{key}">
            <input type="hidden" name="dogrulama" value="{proof}">
            <label>{msg_ui_client_id}<input name="istemci" value="{client_id}" autocomplete="off" maxlength="1024" required></label>
            <label>{msg_ui_client_secret}<input name="sir" type="password" maxlength="4096" autocomplete="new-password"{secret_required}></label>
            <p>{secret_note}</p>
            <label>{msg_ui_callback_url}<input name="donus"{redirect_attr} type="url" value="{redirect}" maxlength="2048" required></label>
            {copy}
            <button class="button primary" type="submit">{msg_ui_save}</button>
          </form>
        </details>"#,
            open = if provider == selected { " open" } else { "" }, name = provider.name(), key = provider.key(),
            form_error = if submitted.is_some() { " data-settings-form-error" } else { "" },
            state = if ready { language.ui("ui-ready") } else { language.ui("ui-setup-required") }, registration = provider.registration(),
            client_id = escape_attr(client_id),
            redirect = escape_attr(&redirect),
            redirect_attr = if desktop { " readonly" } else { " data-oauth-return" },
            copy = if desktop { templates::fragment(r#"<button class="button" type="button" data-oauth-desktop-copy>{{ui-copy}}</button><p data-oauth-copy-status role="status"></p>"#, language) } else { String::new() },
            secret_required = if needs_secret && !secret_saved { " required" } else { "" },
         msg_ui_app_registration = escape_attr(language.ui("ui-app-registration")),
         msg_ui_client_id = escape_attr(language.ui("ui-client-id")),
         msg_ui_client_secret = escape_attr(language.ui("ui-client-secret")),
         msg_ui_callback_url = escape_attr(language.ui("ui-callback-url")),
         msg_ui_save = escape_attr(language.ui("ui-save")),));
    }
    content.push_str(&templates::fragment("<p class=\"oauth-settings-note\">{{ui-provider-id-change-help}}</p>", language));
    let html = settings_document(context, desktop, None, notice, posted.is_some(), None, SettingsView::Providers(&content));
    ([("cache-control", "private, no-store")], axum::response::Html(html)).into_response()
}

#[derive(Deserialize)]
struct AccountSettingsQuery {
    hesap: Option<String>,
    sonuc: Option<String>,
}

fn account_settings_url(address: &str) -> String {
    format!("/ayar/hesaplar?hesap={}", query_value(address))
}

async fn account_settings_page(
    State(gate): State<Gate>, headers: axum::http::HeaderMap, Query(query): Query<AccountSettingsQuery>,
) -> Result<axum::response::Html<String>, StatusCode> {
    let context = gate_language(&gate, &headers);
    let language = context.language();
    if !known(&gate, &headers).await { return Err(StatusCode::UNAUTHORIZED); }
    let setup = gate.setup.as_ref().ok_or(StatusCode::NOT_FOUND)?;
    let book = setup.book().await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let notice = match query.sonuc.as_deref() {
        Some("kaydedildi") => language.ui("ui-account-settings-saved"),
        Some("baglandi") => language.ui("ui-account-reconnected"),
        _ => "",
    };
    render_account_settings(context, gate.is_desktop(), setup, &book, query.hesap.as_deref(), None, notice, false).await
}

async fn render_account_settings(
    context: LanguageContext, desktop: bool, setup: &crate::setup::Setup, book: &crate::accounts::AccountBook, requested: Option<&str>,
    posted: Option<&AccountForm>, notice: &str, error: bool,
) -> Result<axum::response::Html<String>, StatusCode> {
    let language = context.language();
    let accounts = book.displayed_states().await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let Some(address) = requested.or_else(|| accounts.first().map(|row| row.0.as_str())) else {
        let content = templates::fragment("<p><a href=\"/hesap-ekle\">{{ui-add-account-for-connection}}</a></p>", language);
        return Ok(axum::response::Html(settings_document(context, desktop, None, if error { "" } else { notice }, false, None, SettingsView::Accounts(&content))));
    };
    let (_, status, _, _) = accounts.iter().find(|row| row.0 == address).ok_or(StatusCode::NOT_FOUND)?;
    let options = accounts.iter().map(|(name, _, _, _)| format!("<option value=\"{}\"{}>{}</option>",
        escape_attr(name), if name == address { " selected" } else { "" }, escape(name))).collect::<String>();
    let issue = setup.imap_issues.get(address).map(|issue| format!(
        "<p class=\"form-note error\"><strong>{}</strong> · {}</p>", escape(language.ui("ui-last-imap-issue")), escape(issue.message(language))
    )).unwrap_or_default();
    let feedback = settings_notice(if error { notice } else { "" }, error);
    let mut content = format!(r#"<section class="settings-group account-summary" aria-label="{msg_ui_mailbox_connection}">
        <div class="account-summary-top">
          <form class="account-selector" action="/ayar/hesaplar" method="get">
            <label for="connection-account">{msg_ui_mailbox_label}</label><select id="connection-account" name="hesap">{options}</select>
          </form>
          <div class="account-summary-actions">
            <div class="account-connection-status" data-status="{state}">
              <span>{msg_ui_connection_status}</span><strong>{status_text}</strong>
            </div>
            <form method="post" action="/ayar/hesaplar/yeniden-baglan">
              <input type="hidden" name="adres" value="{address}"><button class="button" type="submit">{msg_ui_reconnect}</button>
            </form>
          </div>
        </div>
        <div class="account-summary-notes">{feedback}{issue}</div>
      </section>"#,
        address = escape_attr(address), state = escape_attr(status), status_text = account_status(language, status), msg_ui_mailbox_connection = escape_attr(language.ui("ui-mailbox-connection")), msg_ui_mailbox_label = escape_attr(language.ui("ui-mailbox-label")), msg_ui_connection_status = escape_attr(language.ui("ui-connection-status")),
        msg_ui_reconnect = escape_attr(language.ui("ui-reconnect")),);
    match book.connection_settings(address).await {
        Ok(Some(saved)) if saved.oauth_provider.is_some() => {
            let provider = Provider::read(saved.oauth_provider.as_deref().unwrap_or_default()).map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
            content.push_str(&format!("<section class=\"settings-group\"><h2>{}</h2><p>IMAP · {}:{}</p>{}</section>",
                escape(&language.ui_with("ui-provider-connection", &[("provider", provider.name())])), escape(&saved.imap_host), saved.imap_port,
                if saved.smtp_enabled { format!("<p>SMTP · {}:{}</p>", escape(&saved.smtp_host), saved.smtp_port) }
                else { templates::fragment("<p>{{web-receive-only}}</p>", language).into() }));
        }
        Ok(Some(saved)) => {
            let initial;
            let form = if let Some(posted) = posted { posted } else {
                initial = account_connection_form(address, saved);
                &initial
            };
            content.push_str(&account_connection_html(language, address, form));
        }
        Ok(None) => return Err(StatusCode::NOT_FOUND),
        Err(_) => content.push_str(&templates::fragment("<p class=\"form-note error\" role=\"alert\">{{ui-connection-settings-failed}}</p>", language)),
    }
    Ok(axum::response::Html(settings_document(context, desktop, None, if error { "" } else { notice }, error, None, SettingsView::Accounts(&content))))
}

fn account_connection_form(address: &str, saved: crate::accounts::ConnectionSettings) -> AccountForm {
    let imap_port = u16::try_from(saved.imap_port).unwrap_or_default();
    let smtp_port = u16::try_from(saved.smtp_port).ok().filter(|port| *port != 0).unwrap_or(587);
    AccountForm {
        adres: address.to_owned(), kullanici: saved.user_name, imap: saved.imap_host, imap_port,
        smtp: saved.smtp_host, smtp_port: Some(smtp_port), parola: String::new(),
        imap_guvenlik: Security::read(saved.imap_security.as_deref(), Security::imap(imap_port)).ok(),
        smtp_guvenlik: Security::read(saved.smtp_security.as_deref(), Security::smtp(smtp_port)).ok(),
        smtp_kullanici: saved.smtp_user, smtp_parola: None,
        smtp_ayri_parola: saved.smtp_separate_password.then(|| "1".to_owned()),
        salt_alim: (!saved.smtp_enabled).then(|| "1".to_owned()),
    }
}

fn account_connection_html(language: Language, address: &str, form: &AccountForm) -> String {
    let imap_security = security_options(language, form.imap_guvenlik.unwrap_or_else(|| Security::imap(form.imap_port)));
    let smtp_security = security_options(language, form.smtp_guvenlik.unwrap_or_else(|| Security::smtp(form.smtp_port.unwrap_or(587))));
    let smtp_port = form.smtp_port.map(|port| port.to_string()).unwrap_or_default();
    let receive_only = form.salt_alim.as_deref() == Some("1");
    let separate = form.smtp_ayri_parola.as_deref() == Some("1");
    format!(r#"<form id="account-settings-form" method="post" action="/ayar/hesaplar">
      <input type="hidden" name="adres" value="{address}">
      <section class="settings-group" aria-labelledby="account-imap-heading">
        <h2 id="account-imap-heading">{msg_ui_incoming_mail_imap}</h2>
        <div class="account-connection-fields">
          <div class="account-server">
            <label class="account-field"><span>{msg_ui_server}</span><input name="imap" value="{imap}" required></label>
            <label class="account-field"><span>{msg_ui_port}</span><input name="imap_port" type="number" min="1" max="65535" value="{imap_port}" required></label>
          </div>
          <label class="account-field"><span>{msg_ui_connection_security}</span><select name="imap_guvenlik">{imap_security}</select></label>
          <label class="account-field"><span>{msg_web_username}</span><input name="kullanici" value="{imap_user}" autocomplete="off" required></label>
          <div class="account-field">
            <label for="hesap-imap-parola">{msg_web_mail_password}</label>
            <input id="account-imap-password" name="parola" type="password" autocomplete="new-password" aria-describedby="imap-password-note">
            <p class="help" id="imap-password-note">{msg_ui_use_saved_mail_password}</p>
          </div>
        </div>
      </section>
      <section class="settings-group" aria-labelledby="account-smtp-heading">
        <div class="account-connection-top">
          <h2 id="account-smtp-heading">{msg_ui_outgoing_mail_smtp}</h2>
          <label class="account-selection"><input name="salt_alim" type="checkbox" value="1" aria-controls="account-settings-smtp"{receive_checked}>{msg_web_receive_only}</label>
        </div>
        <fieldset class="account-connection-fields" id="account-settings-smtp" aria-labelledby="account-smtp-heading"{smtp_hidden}>
          <div class="account-server">
            <label class="account-field"><span>{msg_ui_server}</span><input name="smtp" value="{smtp}" required></label>
            <label class="account-field"><span>{msg_ui_port}</span><input name="smtp_port" type="number" min="1" max="65535" value="{smtp_port}" required></label>
          </div>
          <label class="account-field"><span>{msg_ui_connection_security}</span><select name="smtp_guvenlik">{smtp_security}</select></label>
          <label class="account-field"><span>{msg_web_username}</span><input name="smtp_kullanici" value="{smtp_user}" autocomplete="off" placeholder="{msg_ui_default_imap_user}"></label>
          <div class="account-field">
            <label class="account-selection"><input name="smtp_ayri_parola" type="checkbox" value="1"{separate_checked}>{msg_ui_separate_smtp_password}</label>
            <div class="account-field" id="account-smtp-password"{password_hidden}>
              <label for="account-smtp-password-input">{msg_ui_smtp_password}</label>
              <input id="account-smtp-password-input" name="smtp_parola" type="password" autocomplete="new-password" aria-describedby="smtp-password-note">
              <p class="help" id="smtp-password-note">{msg_ui_use_saved_smtp_password}</p>
            </div>
          </div>
        </fieldset>
      </section>
      <footer class="account-signup"><button class="button primary" type="submit">{msg_ui_verify_save_settings}</button></footer>
    </form>"#,
        address = escape_attr(address), imap = escape_attr(&form.imap), imap_port = form.imap_port,
        imap_user = escape_attr(&form.kullanici), smtp = escape_attr(&form.smtp),
        smtp_user = escape_attr(form.smtp_kullanici.as_deref().unwrap_or_default()),
        receive_checked = if receive_only { " checked" } else { "" },
        smtp_hidden = if receive_only { " hidden disabled" } else { "" },
        separate_checked = if separate { " checked" } else { "" },
        password_hidden = if separate { "" } else { " hidden" },
     msg_ui_incoming_mail_imap = escape_attr(language.ui("ui-incoming-mail-imap")),
     msg_web_mail_password = escape_attr(language.ui("web-mail-password")),
     msg_ui_use_saved_mail_password = escape_attr(language.ui("ui-use-saved-mail-password")),
     msg_ui_outgoing_mail_smtp = escape_attr(language.ui("ui-outgoing-mail-smtp")),
     msg_web_receive_only = escape_attr(language.ui("web-receive-only")),
     msg_ui_server = escape_attr(language.ui("ui-server")),
     msg_ui_port = escape_attr(language.ui("ui-port")),
     msg_ui_connection_security = escape_attr(language.ui("ui-connection-security")),
     msg_web_username = escape_attr(language.ui("web-username")),
     msg_ui_default_imap_user = escape_attr(language.ui("ui-default-imap-user")),
     msg_ui_separate_smtp_password = escape_attr(language.ui("ui-separate-smtp-password")),
     msg_ui_smtp_password = escape_attr(language.ui("ui-smtp-password")),
     msg_ui_use_saved_smtp_password = escape_attr(language.ui("ui-use-saved-smtp-password")),
     msg_ui_verify_save_settings = escape_attr(language.ui("ui-verify-save-settings")),)
}

async fn save_account_settings(
    State(gate): State<Gate>, headers: axum::http::HeaderMap, Form(mut form): Form<AccountForm>,
) -> Result<axum::response::Response, StatusCode> {
    let context = gate_language(&gate, &headers);
    let language = context.language();
    if !known(&gate, &headers).await { return Err(StatusCode::UNAUTHORIZED); }
    let setup = gate.setup.as_ref().ok_or(StatusCode::NOT_FOUND)?;
    let _write = gate.account_writes.lock().await;
    let book = setup.book().await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let address = form.adres.clone();
    let saved = match book.connection_settings(&address).await {
        Ok(Some(saved)) => saved,
        Ok(None) => return Err(StatusCode::NOT_FOUND),
        Err(_) => return Ok(render_account_settings(context, gate.is_desktop(), setup, &book, Some(&address), Some(&form), language.ui("ui-connection-settings-failed"), true).await?.into_response()),
    };
    if saved.oauth_provider.is_some() {
        return Ok(render_account_settings(context, gate.is_desktop(), setup, &book, Some(&address), None,
            language.ui("ui-reconnect-oauth"), true).await?.into_response());
    }
    let result: Result<(), String> = async {
        if form.parola.is_empty() {
            form.parola = book.imap_login(&address).await.ok().flatten()
                .ok_or(language.ui("ui-enter-imap-password"))?.password;
        }
        if form.salt_alim.as_deref() != Some("1") && form.smtp_ayri_parola.as_deref() == Some("1") {
            if form.smtp_parola.as_deref().unwrap_or_default().is_empty() {
                if !saved.smtp_separate_password { return Err(language.ui("ui-enter-separate-smtp-password").into()); }
                form.smtp_parola = Some(book.smtp_login(&address).await.ok().flatten()
                    .ok_or(language.ui("ui-enter-smtp-password"))?.password);
            }
        } else {
            form.smtp_parola = None;
        }
        let (imap, smtp) = form.logins(language)?;
        book.update_configured(saved.id, &address, &imap, smtp.as_ref()).await
            .map_err(|error| templates::connection_message(language, error))
    }.await;
    if let Err(error) = result {
        return Ok(render_account_settings(context, gate.is_desktop(), setup, &book, Some(&address), Some(&form), &error, true).await?.into_response());
    }
    restart_saved_account(setup, &book, &address).await;
    Ok(axum::response::Redirect::to(&format!("{}&sonuc=kaydedildi", account_settings_url(&address))).into_response())
}

async fn reconnect_account(
    State(gate): State<Gate>, headers: axum::http::HeaderMap, Form(form): Form<FindForm>,
) -> Result<axum::response::Response, StatusCode> {
    let context = gate_language(&gate, &headers);
    let language = context.language();
    if !known(&gate, &headers).await { return Err(StatusCode::UNAUTHORIZED); }
    let setup = gate.setup.as_ref().ok_or(StatusCode::NOT_FOUND)?;
    let _write = gate.account_writes.lock().await;
    let book = setup.book().await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let address = form.adres.as_str();
    if let Some(saved) = book.connection_settings(address).await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
        && let Some(provider) = saved.oauth_provider {
        let provider = Provider::read(&provider).map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        let session = session_token(&headers).ok_or(StatusCode::UNAUTHORIZED)?;
        return match begin_oauth(&gate, session, address, provider, !saved.smtp_enabled, context).await {
            Ok(response) => Ok(response),
            Err(error) => Ok(render_account_settings(context, gate.is_desktop(), setup, &book, Some(address), None, &error, true).await?.into_response()),
        };
    }
    let result: Result<(), String> = match book.imap_login(address).await {
        Ok(Some(login)) => crate::accounts::AccountBook::check_imap(&login).await
            .map_err(|error| templates::connection_message(language, error)),
        Ok(None) => return Err(StatusCode::NOT_FOUND),
        Err(_) => Err(language.ui("ui-imap-settings-failed").into()),
    };
    if let Err(error) = result {
        return Ok(render_account_settings(context, gate.is_desktop(), setup, &book, Some(address), None, &error, true).await?.into_response());
    }
    restart_saved_account(setup, &book, address).await;
    Ok(axum::response::Redirect::to(&format!("{}&sonuc=baglandi", account_settings_url(address))).into_response())
}

async fn restart_saved_account(setup: &Arc<crate::setup::Setup>, book: &crate::accounts::AccountBook, address: &str) {
    crate::schedule::stop_account(address).await;
    let _ = book.mark(address, "doluyor").await;
    let setup = Arc::clone(setup);
    let address = address.to_owned();
    tokio::spawn(async move { crate::schedule::start_saved(&setup, &address).await; });
}

#[derive(Default, Deserialize)]
struct FolderSettingsQuery {
    hesap: Option<String>,
    sonuc: Option<String>,
    ilk: Option<String>,
}

async fn folder_settings_page(State(gate): State<Gate>, headers: axum::http::HeaderMap, Query(query): Query<FolderSettingsQuery>) -> impl IntoResponse {
    let language = gate_language(&gate, &headers).language();
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let notice = match query.sonuc.as_deref() {
        Some("baglandi") => language.ui("ui-folder-mappings-saved"),
        Some("kaldirildi") => language.ui("ui-folder-unmapped"),
        Some("yerel") => language.ui("ui-local-folder-created"),
        Some("yerel-silindi") => language.ui("ui-local-folder-removed"),
        Some("yenilendi") => language.ui("ui-folder-list-refreshed"),
        _ if query.ilk.is_some() => language.ui("ui-account-added-onboarding"),
        _ => "",
    };
    render_folder_settings(&gate, gate_language(&gate, &headers), query.hesap.as_deref(), notice, false, query.ilk.is_some(), &[]).await.into_response()
}

fn folder_settings_url(account: &str) -> String {
    if account.is_empty() { "/ayar/klasorler".to_string() }
    else { format!("/ayar/klasorler?hesap={}", query_value(account)) }
}

async fn render_folder_settings(
    gate: &Gate, context: LanguageContext, account: Option<&str>, notice: &str, error: bool, onboarding: bool,
    drafts: &[crate::accounts::FolderSelection],
) -> Result<axum::response::Html<String>, StatusCode> {
    use std::fmt::Write as _;
    let language = context.language();
    let setup = gate.setup.as_ref().ok_or(StatusCode::NOT_FOUND)?;
    let book = setup.book().await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let accounts = book.addresses().await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let Some(address) = account.or_else(|| accounts.first().map(String::as_str)) else {
        return Ok(axum::response::Html(settings_document(context, gate.is_desktop(), None, notice, error, None,
            SettingsView::Folders(&templates::fragment("<p><a href=\"/hesap-ekle\">{{ui-add-account-for-folders}}</a></p>", language)))));
    };
    if !accounts.iter().any(|item| item == address) { return Err(StatusCode::NOT_FOUND); }
    let (local, remote) = tokio::join!(book.folder_settings(address), book.folder_choices(address));
    let local = local.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let remote = remote.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let account_fields = format!("<input type=\"hidden\" name=\"hesap\" value=\"{}\"><input type=\"hidden\" name=\"ayar\" value=\"1\">", escape_attr(address));
    let account_options = accounts.iter().map(|item| format!("<option value=\"{}\"{}>{}</option>",
        escape_attr(item), if item == address { " selected" } else { "" }, escape(item))).collect::<String>();
    let skip = if onboarding { format!("<a class=\"button\" href=\"/?hesap={}\">{msg_ui_skip_for_now}</a>", query_value(address), msg_ui_skip_for_now = escape_attr(language.ui("ui-skip-for-now")),) } else { String::new() };
    let deletable = local.iter().filter(|folder| !folder.sabit && folder.role.is_none()).map(|folder| {
        format!("<option value=\"{}\">{}</option>", folder.id, escape(&folder.ad))
    }).collect::<String>();
    let delete_button = if deletable.is_empty() { String::new() } else { templates::fragment("<button class=\"button\" id=\"folder-delete-open\" type=\"button\" data-dialog=\"folder-delete-dialog\" aria-haspopup=\"dialog\">{{ui-delete-folder}}</button>", language) };
    let mut html = format!("<section class=\"settings-group folder-tools\">
        <form class=\"folder-account\" method=\"get\" action=\"/ayar/klasorler\"><label for=\"folder-account\">{msg_ui_account}</label>
          <select id=\"folder-account\" name=\"hesap\" aria-describedby=\"folder-account-hint\">{account_options}</select>
          <span id=\"folder-account-hint\" hidden>{msg_ui_choose_folder_account}</span></form>
        <div class=\"folder-actions\"><form method=\"post\" action=\"/klasor-yenile\">{account_fields}
          <button class=\"button\" aria-label=\"{msg_ui_refresh_server_folders}\">{msg_ui_refresh}</button></form>
          {delete_button}{skip}</div></section>", msg_ui_account = escape_attr(language.ui("ui-account")), msg_ui_choose_folder_account = escape_attr(language.ui("ui-choose-folder-account")), msg_ui_refresh_server_folders = escape_attr(language.ui("ui-refresh-server-folders")), msg_ui_refresh = escape_attr(language.ui("ui-refresh")),);
    html.push_str(&templates::fragment("<section class=\"settings-group mapping-card\" aria-label=\"{{ui-folder-mappings}}\">", language));
    if remote.is_empty() {
        html.push_str(&templates::fragment("<p>{{ui-server-folders-empty}}</p>", language));
    } else {
        let onboarding_field = if onboarding { "<input type=\"hidden\" name=\"ilk\" value=\"1\">" } else { "" };
        let drafts: std::collections::HashMap<_, _> = drafts.iter().map(|row| (row.path.as_str(), row)).collect();
        let _ = write!(html, "<form id=\"folder-mapping\" method=\"post\" action=\"/klasorleri-bagla\">{account_fields}{onboarding_field}
            <div class=\"mapping-list\"><div class=\"mapping-head\" aria-hidden=\"true\"><span>{msg_ui_server_folder}</span><span>{msg_ui_local_folder}</span></div>", msg_ui_server_folder = escape_attr(language.ui("ui-server-folder")), msg_ui_local_folder = escape_attr(language.ui("ui-local-folder")),);
        for (index, remote) in remote.iter().enumerate() {
            let path = escape(&remote.path);
            if !remote.selectable {
                let _ = write!(html, "<div class=\"mapping-row\"><span>{path}</span><span class=\"mapping-disabled\">{msg_ui_folder_unavailable}</span></div>", msg_ui_folder_unavailable = escape_attr(language.ui("ui-folder-unavailable")),);
                continue;
            }
            let current = local.iter().find(|folder| folder.path.as_deref() == Some(remote.path.as_str())).map_or(0, |folder| folder.id);
            let draft = drafts.get(remote.path.as_str());
            let target = draft.map_or(current, |draft| draft.target);
            let new_name = draft.map_or("", |draft| draft.new_name.as_str());
            let _ = write!(html, "<div class=\"mapping-row\">
                <label for=\"local-{index}\">{path}</label><div class=\"mapping-target\">
                <input type=\"hidden\" name=\"sunucu\" value=\"{}\">
                <input type=\"hidden\" name=\"onceki\" value=\"{current}\">
                <select id=\"local-{index}\" name=\"yerel\">
                <option value=\"0\">{msg_ui_no_mapping}</option>", escape_attr(&remote.path), msg_ui_no_mapping = escape_attr(language.ui("ui-no-mapping")),);
            for folder in &local {
                let selected = if target == folder.id { " selected" } else { "" };
                let label = folder_display(language, folder);
                let _ = write!(html, "<option value=\"{}\"{selected}>{}</option>", folder.id, escape(&label));
            }
            let selected = if target == -1 { " selected" } else { "" };
            let _ = write!(html, "<option value=\"-1\"{selected}>{msg_ui_new_local_folder}</option></select>
                <label class=\"mapping-new\">{msg_ui_local_folder_name}
                <input name=\"yeni\" value=\"{}\"></label></div></div>", escape_attr(new_name), msg_ui_new_local_folder = escape_attr(language.ui("ui-new-local-folder")), msg_ui_local_folder_name = escape_attr(language.ui("ui-local-folder-name")),);
        }
        html.push_str("</div>");
        if remote.iter().any(|folder| folder.selectable) {
            html.push_str(&templates::fragment("<div class=\"mapping-footer\"><button class=\"button primary\" type=\"submit\">{{ui-map-folders}}</button></div>", language));
        }
        html.push_str("</form>");
    }
    html.push_str("</section>");
    if !deletable.is_empty() {
        let _ = write!(html, "<dialog id=\"folder-delete-dialog\" aria-labelledby=\"folder-delete-heading\">
            <form method=\"post\" action=\"/klasor-sil\">{account_fields}
                <h2 id=\"folder-delete-heading\">{msg_ui_delete_folder}</h2>
                <label for=\"folder-to-delete\">{msg_ui_plurimail_folder}</label>
                <select id=\"folder-to-delete\" name=\"klasor\" required autofocus>
                    <option value=\"\" selected disabled>{msg_web_select_folder}</option>{deletable}</select>
                <p>{msg_ui_folder_remove_confirm}</p>
                <div class=\"dialog-actions\"><button class=\"button\" id=\"folder-delete-cancel\" data-dialog-close type=\"button\">{msg_web_cancel}</button>
                    <button class=\"button danger\" type=\"submit\">{msg_web_delete}</button></div>
            </form></dialog>", msg_ui_delete_folder = escape_attr(language.ui("ui-delete-folder")), msg_ui_plurimail_folder = escape_attr(language.ui("ui-plurimail-folder")), msg_web_select_folder = escape_attr(language.ui("web-select-folder")), msg_ui_folder_remove_confirm = escape_attr(language.ui("ui-folder-remove-confirm")), msg_web_cancel = escape_attr(language.ui("web-cancel")), msg_web_delete = escape_attr(language.ui("web-delete")),);
    }
    Ok(axum::response::Html(settings_document(context, gate.is_desktop(), None, notice, error, None, SettingsView::Folders(&html))))
}

#[derive(Deserialize)]
struct SenderSettingsQuery {
    hesap: Option<String>,
    adres: Option<String>,
    kayit: Option<String>,
}

#[derive(Deserialize)]
struct SenderSettingsForm {
    hesap: String,
    islem: String,
    adres: Option<String>,
    secili_adres: Option<String>,
    baslik: Option<String>,
    smtp_modu: Option<String>,
    smtp: Option<String>,
    smtp_port: Option<u16>,
    smtp_guvenlik: Option<Security>,
    smtp_kullanici: Option<String>,
    smtp_parola: Option<String>,
}

const RECIPIENT_HEADERS: [(&str, &str); 3] = [
    ("x-original-to", "X-Original-To"),
    ("delivered-to", "Delivered-To"),
    ("x-envelope-to", "X-Envelope-To"),
];

const SENDER_SETTINGS_HELP: &str = r#"
    <details class="sending-help" id="sending-help">
      <summary>{{ui-delivery-help}}</summary>
      <dl>
        <dt><code>X-Original-To</code></dt>
        <dd>{{ui-original-to-help}}</dd>
        <dt><code>Delivered-To</code></dt>
        <dd>{{ui-delivered-to-help}}</dd>
        <dt><code>X-Envelope-To</code></dt>
        <dd>{{ui-envelope-to-help}}</dd>
      </dl>
      <p>{{delivery-example}}</p>
      <p>{{ui-sending-address-help}}</p>
    </details>
"#;

fn sender_settings_url(account: &str) -> String {
    format!("/ayar/gonderim-adresleri?hesap={}", query_value(account))
}

async fn current_sender_address<'a>(book: &AccountBook, account: &str, address: Option<&'a str>) -> Option<&'a str> {
    let address = address.filter(|address| *address != account)?;
    let senders = book.senders(Some(account)).await.ok()?;
    senders.iter().any(|sender| sender.adres == address).then_some(address)
}

async fn sender_settings_page(
    State(gate): State<Gate>, headers: axum::http::HeaderMap, Query(query): Query<SenderSettingsQuery>,
) -> impl IntoResponse {
    let context = gate_language(&gate, &headers);
    let language = context.language();
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let notice = match query.kayit.as_deref() {
        Some("kaydedildi") => language.ui("ui-sender-saved"),
        Some("kaldirildi") => language.ui("ui-sender-removed"),
        Some("baslik") => language.ui("ui-header-saved"),
        _ => "",
    };
    render_sender_settings(&gate, context, query.hesap.as_deref(), query.adres.as_deref(), None, notice, false).await.into_response()
}

async fn render_sender_settings(
    gate: &Gate, context: LanguageContext, account: Option<&str>, editing: Option<&str>, posted: Option<&SenderSettingsForm>, notice: &str, error: bool,
) -> Result<axum::response::Html<String>, StatusCode> {
    use std::fmt::Write as _;
    let language = context.language();
    let example = language.ui_with("ui-delivery-example", &[("branch", "info@sube.example"), ("mailbox", "info@merkez.example")]);
    let sender_help = templates::document(SENDER_SETTINGS_HELP, context, &[("delivery-example", &escape(&example))]);
    let setup = gate.setup.as_ref().ok_or(StatusCode::NOT_FOUND)?;
    let book = setup.book().await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let accounts = book.addresses().await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let Some(account) = account.or_else(|| accounts.first().map(String::as_str)) else {
        return Ok(axum::response::Html(settings_document(context, gate.is_desktop(), None, notice, error, None,
            SettingsView::Senders(&templates::fragment("<p><a href=\"/hesap-ekle\">{{ui-add-account-for-senders}}</a></p>", language)))));
    };
    let senders = book.senders(Some(account)).await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let primary = senders.iter().find(|sender| sender.adres == account).ok_or(StatusCode::NOT_FOUND)?;
    let existing = editing.and_then(|address| senders.iter().find(|sender| sender.adres == address && address != account));
    let selected_address = escape_attr(existing.map_or("", |sender| sender.adres.as_str()));
    let header_post = posted.filter(|form| form.islem == "baslik");
    let sender_post = posted.filter(|form| form.islem == "ekle");
    let header = header_post.and_then(|form| form.baslik.as_deref()).unwrap_or(&primary.recipient_header);
    let failed_header = if header_post.is_some() { " data-settings-form-error" } else { "" };
    let failed_sender = if sender_post.is_some() { " data-settings-form-error" } else { "" };
    let base = sender_settings_url(account);
    let account_fields = format!(
        "<input type=\"hidden\" name=\"hesap\" value=\"{}\"><input type=\"hidden\" name=\"secili_adres\" value=\"{selected_address}\">",
        escape_attr(account),
    );
    let accounts = accounts.iter().map(|address| format!("<option value=\"{}\"{}>{}</option>", escape_attr(address),
        if address == account { " selected" } else { "" }, escape(address))).collect::<String>();
    let headers = [("", language.ui("ui-select-from-manually"))];
    let header_options = headers.iter().chain(RECIPIENT_HEADERS.iter()).map(|(key, label)| format!("<option value=\"{key}\"{}>{label}</option>",
        if *key == header { " selected" } else { "" })).collect::<String>();
    let mut html = format!("<form class=\"folder-account\" action=\"/ayar/gonderim-adresleri\" method=\"get\">
        <label for=\"sending-account\">{msg_ui_mailbox_label}</label><select id=\"sending-account\" name=\"hesap\">{accounts}</select>
        </form><section class=\"settings-group sending-section\"><h2>{msg_ui_find_original_recipient}</h2>
        <form method=\"post\" action=\"/ayar/gonderim-adresleri\"{failed_header}>{account_fields}<input type=\"hidden\" name=\"islem\" value=\"baslik\">
        <label class=\"field\"><span>{msg_ui_trusted_delivery_header}</span><select name=\"baslik\" aria-describedby=\"sending-header-note\">{header_options}</select></label>
        <p class=\"help\" id=\"sending-header-note\">{msg_ui_trusted_delivery_header_help}</p>
        <button class=\"button\" type=\"submit\">{msg_ui_save_header}</button></form>{sender_help}</section>
        <section class=\"settings-group sending-section\"><h2>{msg_ui_mailbox_senders}</h2><ul class=\"sending-list\">", msg_ui_mailbox_label = escape_attr(language.ui("ui-mailbox-label")), msg_ui_find_original_recipient = escape_attr(language.ui("ui-find-original-recipient")), msg_ui_trusted_delivery_header = escape_attr(language.ui("ui-trusted-delivery-header")), msg_ui_trusted_delivery_header_help = escape_attr(language.ui("ui-trusted-delivery-header-help")), msg_ui_save_header = escape_attr(language.ui("ui-save-header")), msg_ui_mailbox_senders = escape_attr(language.ui("ui-mailbox-senders")),);
    for sender in &senders {
        let method = if !sender.gonderebilir { language.ui("ui-sending-disabled") } else if sender.ayri_smtp { language.ui("ui-separate-smtp") } else { language.ui("ui-mailbox-smtp") };
        let address = escape(&sender.adres);
        let actions = if sender.adres == account { String::new() } else {
            format!("<div class=\"folder-actions\"><a class=\"button\" href=\"{}\">{msg_ui_edit}</a>
            <form action=\"/ayar/gonderim-adresleri\" method=\"post\">{account_fields}
            <input type=\"hidden\" name=\"adres\" value=\"{}\"><button class=\"button danger\" type=\"submit\" name=\"islem\" value=\"kaldir\" aria-label=\"{}\">{msg_web_remove}</button></form></div>",
                escape_attr(&format!("{base}&adres={}", query_value(&sender.adres))), escape_attr(&sender.adres), escape_attr(&language.ui_with("ui-remove-sender", &[("address", &sender.adres)])), msg_ui_edit = escape_attr(language.ui("ui-edit")), msg_web_remove = escape_attr(language.ui("web-remove")),)
        };
        let _ = write!(html, "<li><div><strong>{address}</strong><span class=\"help\">{method}</span></div>{actions}</li>");
    }
    html.push_str("</ul></section>");
    let saved = if sender_post.is_none() && let Some(sender) = existing.filter(|sender| sender.ayri_smtp) {
        book.sender_smtp(account, &sender.adres).await.ok().flatten()
    } else { None };
    let address = sender_post.and_then(|form| form.adres.as_deref()).or_else(|| existing.map(|choice| choice.adres.as_str())).unwrap_or("");
    let host = sender_post.and_then(|form| form.smtp.as_deref()).or_else(|| saved.as_ref().map(|login| login.host.as_str())).unwrap_or("");
    let user = sender_post.and_then(|form| form.smtp_kullanici.as_deref()).or_else(|| saved.as_ref().map(|login| login.user.as_str())).unwrap_or("");
    let port = sender_post.and_then(|form| form.smtp_port).or_else(|| saved.as_ref().map(|login| login.port)).unwrap_or(587);
    let security = sender_post.and_then(|form| form.smtp_guvenlik).or_else(|| saved.as_ref().map(|login| login.security)).unwrap_or(Security::StartTls);
    let separate = sender_post.and_then(|form| form.smtp_modu.as_deref()).map_or(saved.is_some(), |mode| mode == "ayri");
    let _ = write!(html, "<section class=\"settings-group sending-section\"><h2>{}</h2>
        <form action=\"/ayar/gonderim-adresleri\" method=\"post\" id=\"sending-address-form\"{failed_sender}>
        {account_fields}<input type=\"hidden\" name=\"islem\" value=\"ekle\">
        <label class=\"field\"><span>{msg_ui_sender_address}</span><input name=\"adres\" type=\"email\" autocomplete=\"off\" value=\"{}\" required{}></label>
        <label class=\"field\"><span>{msg_ui_smtp_connection}</span><select name=\"smtp_modu\">
        <option value=\"kutu\"{}>{msg_ui_use_mailbox_smtp}</option><option value=\"ayri\"{}>{msg_ui_use_separate_smtp}</option></select></label>
        <fieldset class=\"sending-smtp\"{}><legend>{msg_ui_separate_smtp_connection}</legend>
        <label class=\"field\"><span>{msg_web_smtp_server}</span><input name=\"smtp\" value=\"{}\" required></label>
        <label class=\"field\"><span>{msg_web_smtp_port}</span><input name=\"smtp_port\" type=\"number\" min=\"1\" max=\"65535\" value=\"{port}\" required></label>
        <label class=\"field\"><span>{msg_ui_connection_security}</span><select name=\"smtp_guvenlik\">{}</select></label>
        <label class=\"field\"><span>{msg_ui_smtp_username}</span><input name=\"smtp_kullanici\" autocomplete=\"username\" value=\"{}\" required></label>
        <label class=\"field\"><span>{msg_ui_smtp_password}</span><input name=\"smtp_parola\" type=\"password\" autocomplete=\"new-password\" required></label></fieldset>
        <button class=\"button primary\" type=\"submit\">{msg_ui_save_address}</button></form></section>",
        if existing.is_some() { language.ui("ui-edit-sender") } else { language.ui("ui-add-sender") }, escape_attr(address),
        if existing.is_some() { " readonly" } else { "" }, if separate { "" } else { " selected" },
        if separate { " selected" } else { "" }, if separate { "" } else { " hidden disabled" },
        escape_attr(host), security_options(language, security), escape_attr(user), msg_ui_sender_address = escape_attr(language.ui("ui-sender-address")), msg_ui_smtp_connection = escape_attr(language.ui("ui-smtp-connection")), msg_ui_use_mailbox_smtp = escape_attr(language.ui("ui-use-mailbox-smtp")), msg_ui_use_separate_smtp = escape_attr(language.ui("ui-use-separate-smtp")), msg_ui_separate_smtp_connection = escape_attr(language.ui("ui-separate-smtp-connection")), msg_web_smtp_server = escape_attr(language.ui("web-smtp-server")), msg_web_smtp_port = escape_attr(language.ui("web-smtp-port")), msg_ui_connection_security = escape_attr(language.ui("ui-connection-security")), msg_ui_smtp_username = escape_attr(language.ui("ui-smtp-username")), msg_ui_smtp_password = escape_attr(language.ui("ui-smtp-password")),
        msg_ui_save_address = escape_attr(language.ui("ui-save-address")),);
    Ok(axum::response::Html(settings_document(context, gate.is_desktop(), None, notice, error, None, SettingsView::Senders(&html))))
}

async fn save_sender_settings(
    State(gate): State<Gate>, headers: axum::http::HeaderMap, Form(form): Form<SenderSettingsForm>,
) -> impl IntoResponse {
    let context = gate_language(&gate, &headers);
    let language = context.language();
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let Some(setup) = gate.setup.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
    let Ok(book) = setup.book().await else { return StatusCode::SERVICE_UNAVAILABLE.into_response(); };
    let result = match form.islem.as_str() {
        "baslik" => match form.baslik.as_deref().filter(|name| name.is_empty() || RECIPIENT_HEADERS.iter().any(|(key, _)| key == name)) {
            Some(header) => book.save_recipient_header(&form.hesap, header).await
                .map(|_| "baslik").map_err(|_| language.ui("ui-header-save-failed").into()),
            None => return StatusCode::BAD_REQUEST.into_response(),
        },
        "kaldir" => match form.adres.as_deref() {
            Some(address) => book.remove_sender(&form.hesap, address).await
                .map(|_| "kaldirildi").map_err(|_| language.ui("ui-sender-remove-failed").into()),
            None => return StatusCode::BAD_REQUEST.into_response(),
        },
        "ekle" => match form.sender_login(language) {
            Ok((address, smtp)) => book.save_sender(&form.hesap, &address, smtp.as_ref()).await.map(|_| "kaydedildi").map_err(|_| language.ui("ui-sender-save-failed").into()),
            Err(error) => Err(error),
        },
        _ => return StatusCode::BAD_REQUEST.into_response(),
    };
    let editing = form.secili_adres.as_deref().filter(|address| !address.is_empty());
    match result {
        Ok(saved) => {
            let mut location = format!("{}&kayit={saved}", sender_settings_url(&form.hesap));
            if let Some(address) = current_sender_address(&book, &form.hesap, editing).await {
                location.push_str("&adres=");
                location.push_str(&query_value(address));
            }
            (StatusCode::SEE_OTHER, [(header::LOCATION, location)]).into_response()
        }
        Err(error) => {
            let editing = editing.or(form.adres.as_deref().filter(|_| form.islem == "ekle"));
            render_sender_settings(&gate, context, Some(&form.hesap), editing, Some(&form), &error, true).await
                .map(|page| (StatusCode::UNPROCESSABLE_ENTITY, page)).into_response()
        }
    }
}

impl SenderSettingsForm {
    fn sender_login(&self, language: Language) -> Result<(String, Option<Login>), String> {
        let address = self.adres.as_deref().unwrap_or("").trim();
        if address.len() > 254 || address.contains(['\r', '\n', '\0']) {
            return Err(language.ui("ui-invalid-sender").into());
        }
        let address = address.parse::<lettre::Address>().map_err(|_| language.ui("ui-invalid-sender"))?.to_string().to_lowercase();
        match self.smtp_modu.as_deref() {
            Some("kutu") => Ok((address, None)),
            Some("ayri") => {
                let host = self.smtp.as_deref().unwrap_or("").trim();
                let user = self.smtp_kullanici.as_deref().unwrap_or("").trim();
                let password = self.smtp_parola.as_deref().unwrap_or("");
                let port = self.smtp_port.unwrap_or(0);
                if host.is_empty() || user.is_empty() || password.is_empty() || port == 0 {
                    return Err(language.ui("ui-incomplete-smtp").into());
                }
                Ok((address, Some(Login { host: host.into(), port, security: self.smtp_guvenlik.unwrap_or_else(|| Security::smtp(port)),
                    user: user.into(), password: password.into(), oauth: None })))
            }
            _ => Err(language.ui("ui-choose-smtp").into()),
        }
    }
}

fn folder_display(language: Language, folder: &crate::accounts::LocalFolder) -> String {
    let label = language.folder_label(folder.role.as_deref(), &folder.ad);
    if folder.role.is_some() && folder.ad.contains(" (System") {
        language.folder_system_label(label)
    } else {
        label.to_owned()
    }
}

fn folder_error_json(language: Language, error: FolderError) -> Response {
    let mut body = serde_json::json!({
        "hata": templates::folder_message(language, &error),
        "hata_kodu": error.code,
        "error_code": error.code,
    });
    if let Some(name) = error.name {
        body["hata_parametreleri"] = serde_json::json!({"ad": name});
    }
    (StatusCode::CONFLICT, Json(body)).into_response()
}

async fn folder_result(gate: &Gate, headers: &axum::http::HeaderMap, settings: bool, address: &str, result: Result<&str, FolderError>) -> axum::response::Response {
    let context = gate_language(gate, headers);
    let language = context.language();
    match result {
        Ok(status) if settings => (StatusCode::SEE_OTHER, [(axum::http::header::LOCATION,
            format!("{}&sonuc={status}", folder_settings_url(address)))]).into_response(),
        Ok(status) if wants_json(headers) => Json(serde_json::json!({"sonuc": status})).into_response(),
        Ok(_) => StatusCode::OK.into_response(),
        Err(error) if settings => match render_folder_settings(gate, context, Some(address), &templates::folder_message(language, &error), true, false, &[]).await {
            Ok(page) => (StatusCode::CONFLICT, page).into_response(),
            Err(status) => status.into_response(),
        },
        Err(error) if wants_json(headers) => folder_error_json(language, error),
        Err(error) => localized(language, (StatusCode::CONFLICT, templates::folder_message(language, &error))),
    }
}

async fn attachment(State(gate): State<Gate>, headers: axum::http::HeaderMap, Query(form): Query<PartQuery>) -> impl IntoResponse {
    use axum::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS};
    use tokio::io::AsyncReadExt;

    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let Some(setup) = gate.setup.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
    let Some(config) = gate.config.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
    let Ok(limits) = crate::config::limits(config) else { return StatusCode::SERVICE_UNAVAILABLE.into_response(); };
    let language = gate_language(&gate, &headers).language();
    let too_large = || localized(language, (StatusCode::PAYLOAD_TOO_LARGE, language.ui("ui-attachment-too-large")));
    if form.boyut.is_some_and(|size| size as u64 > limits.attach_bytes) {
        return localized(language, Html(format!("<p>{}</p>", escape(language.ui("ui-attachment-too-large")))));
    }
    let Ok(mail) = setup.mailbox().await else { return StatusCode::SERVICE_UNAVAILABLE.into_response(); };
    let Ok(Some(letter)) = mail.open_letter(&form.hesap, &form.klasor, form.mektup).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if form.gecerlilik.is_some_and(|validity| letter.validity != validity) {
        return StatusCode::CONFLICT.into_response();
    }

    let (name, kind, size, body, inline) = if let Some(index) = form.paket {
        if form.gecerlilik != Some(letter.validity) { return StatusCode::CONFLICT.into_response(); }
        let Some((name, kind, encoded)) = crate::mime::packed_attachments(&letter.body).nth(index) else {
            return StatusCode::NOT_FOUND.into_response();
        };
        let Ok((kind, bytes)) = crate::mime::unpack_attachment(kind, encoded, limits.attach_bytes) else {
            return too_large();
        };
        (name, kind, bytes.len() as u64, axum::body::Body::from(bytes), false)
    } else if let Some(name) = form.ad {
        let (kind, bytes) = match crate::mime::attachment_limited(&letter.body, &name, limits.attach_bytes) {
            Ok(Some(part)) => part,
            Ok(None) => return StatusCode::NOT_FOUND.into_response(),
            Err(()) => return too_large(),
        };
        (name, kind, bytes.len() as u64, axum::body::Body::from(bytes), false)
    } else {
        if letter.validity <= 0 || form.gecerlilik != Some(letter.validity) {
            return StatusCode::CONFLICT.into_response();
        }
        let Some(part) = mime_parts(letter.parts.as_deref()).into_iter().find(|part| part.section == form.parca) else {
            return StatusCode::NOT_FOUND.into_response();
        };
        let Ok(book) = setup.book().await else { return StatusCode::SERVICE_UNAVAILABLE.into_response(); };
        let login = match book.imap_login(&form.hesap).await {
            Ok(Some(login)) => login,
            Ok(None) => return StatusCode::NOT_FOUND.into_response(),
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
        let (file, size) = match crate::engine::download_part(
            &login, &form.klasor, letter.validity, form.mektup, &part, limits.attach_bytes,
        ).await {
            Ok(data) => data,
            Err(PartError::TooLarge) => return too_large(),
            Err(PartError::ValidityChanged) => return StatusCode::CONFLICT.into_response(),
            Err(_) => return StatusCode::BAD_GATEWAY.into_response(),
        };
        let inline = form.iceride && part.cid.is_some() && crate::mime::media_is_image(&part.kind);
        let stream = futures_util::stream::try_unfold(file, |mut file| async {
            let mut chunk = vec![0; 65536];
            let size = file.read(&mut chunk).await?;
            chunk.truncate(size);
            Ok::<_, std::io::Error>((size != 0).then_some((chunk, file)))
        });
        (part.name.unwrap_or_default(), part.kind, size, axum::body::Body::from_stream(stream), inline)
    };
    let disposition = if inline { "inline" } else { "attachment" };
    let filename = percent_encoding::utf8_percent_encode(attachment_filename(&name), percent_encoding::NON_ALPHANUMERIC);
    let mut response = (
        [
            (CONTENT_TYPE, crate::mime::safe_media(&kind).to_owned()),
            (CONTENT_LENGTH, size.to_string()),
            (CONTENT_DISPOSITION, format!("{disposition}; filename*=UTF-8''{filename}")),
            (X_CONTENT_TYPE_OPTIONS, "nosniff".into()),
            (CACHE_CONTROL, "private, no-store".into()),
        ],
        body,
    ).into_response();
    response.headers_mut().insert("content-security-policy", axum::http::HeaderValue::from_static("sandbox"));
    response
}

fn attachment_filename(name: &str) -> &str {
    if name.is_empty() { "attachment" } else { name }
}

fn mime_parts(parts: Option<&str>) -> Vec<crate::mime::RemotePart> {
    parts.and_then(|json| serde_json::from_str(json).ok()).unwrap_or_default()
}

fn attachment_url(account: &str, folder: &str, uid: u32, validity: i64, part: &str) -> String {
    format!("/ek?hesap={}&klasor={}&mektup={uid}&gecerlilik={validity}&parca={}", query_value(account), query_value(folder), query_value(part))
}

#[derive(Default)]
struct ReadingParts {
    body: String,
    files: Vec<ReadingFile>,
}

#[derive(serde::Serialize)]
struct ReadingFile {
    id: String,
    ad: String,
    url: String,
    #[serde(skip)]
    unnamed: bool,
}

impl ReadingFile {
    fn new(id: String, name: String, url: String, language: Language) -> Self {
        let unnamed = name.is_empty();
        let ad = if unnamed { language.ui("web-unnamed-attachment").into() } else { name };
        Self { id, ad, url, unnamed }
    }

    fn filename(&self) -> &str {
        attachment_filename(if self.unnamed { "" } else { &self.ad })
    }
}

impl ReadingParts {
    fn attachments_html(&self, context: LanguageContext) -> String {
        let language = context.language();
        if self.files.is_empty() { return String::new(); }
        let links = self.files.iter().map(|file| format!(
            "<li><a href=\"{}\" download=\"{}\" data-attachment-id=\"{}\"><bdi>{}</bdi><span class=\"attachment-download\">{msg_web_download}</span></a></li>",
            escape_attr(&file.url), escape_attr(file.filename()), escape_attr(&file.id), escape(&file.ad),
         msg_web_download = escape_attr(language.ui("web-download")),)).collect::<String>();
        format!("<section class=\"attachments\" aria-label=\"{msg_web_attachments}\"><span>{}</span><ul>{links}</ul></section>", escape(&context.ui_count("web-attachment-count", self.files.len() as i64)), msg_web_attachments = escape_attr(language.ui("web-attachments")),)
    }
}

fn display_parts(content: &str, parts: Option<&str>, account: &str, folder: &str, uid: u32, validity: i64, load_images: bool, language: Language) -> ReadingParts {
    let (packed, text) = crate::html::split_attachments(content);
    let mut body = text.to_owned();
    let mut files = Vec::new();
    if validity > 0 {
        for part in mime_parts(parts) {
            let href = attachment_url(account, folder, uid, validity, &part.section);
            if !part.attached && let Some(cid) = &part.cid && crate::mime::media_is_image(&part.kind)
                && let Some(src) = crate::mime::cid_in(&body, cid)
            {
                body = body.replace(&src, &format!("{href}&iceride=true"));
                continue;
            }
            files.push(ReadingFile::new(format!("p:{}", part.section), part.name.unwrap_or_default(), href, language));
        }
    }
    for (index, (ad, _, _)) in crate::mime::packed_attachments(packed).enumerate() {
        let url = format!("/ek?hesap={}&klasor={}&mektup={uid}&gecerlilik={validity}&paket={index}", query_value(account), query_value(folder));
        files.push(ReadingFile::new(format!("e:{index}"), ad, url, language));
    }
    ReadingParts { body: crate::html::show(&body, load_images), files }
}

fn body_warning(language: Language, state: Option<BodyState>) -> Option<&'static str> {
    let messages = language.body_messages();
    match state {
        Some(BodyState::TooLarge) => Some(messages.too_large),
        Some(BodyState::Unreadable) => Some(messages.unreadable),
        _ => None,
    }
}

fn reading_parts(letter: &LetterHead, language: Language, account: &str, folder: &str, uid: u32) -> ReadingParts {
    let mut display = display_parts(&letter.body, letter.parts.as_deref(), account, folder, uid, letter.validity, letter.load_images, language);
    if let Some(warning) = body_warning(language, letter.body_state()) {
        display.body = format!("<p lang=\"{}\">{}</p>", language.code(), escape(warning));
    }
    display
}

async fn known(gate: &Gate, headers: &axum::http::HeaderMap) -> bool {
    let Some(token) = session_token(headers) else { return false; };
    session_valid(gate, token).await
}

async fn session_valid(gate: &Gate, token: &str) -> bool {
    gate.sessions.lock().await.iter().any(|(item, started)| {
        item == token && (gate.is_desktop() || started.elapsed() < SESSION_AGE)
    })
}

fn session_token(headers: &axum::http::HeaderMap) -> Option<&str> {
    cookie(headers, SESSION_COOKIE)
}

fn cookie<'a>(headers: &'a axum::http::HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get(axum::http::header::COOKIE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| {
            value.split(';').find_map(|part| {
                let part = part.trim();
                let (key, value) = part.split_once('=')?;
                (key == name).then_some(value)
            })
        })
}

fn gate_language(_gate: &Gate, headers: &HeaderMap) -> LanguageContext {
    #[cfg(feature = "desktop")]
    if let Some(context) = _gate.desktop_language {
        return context;
    }
    LanguageContext::resolve(
        language_cookie(headers),
        headers.get_all(header::ACCEPT_LANGUAGE).iter().map(HeaderValue::as_bytes),
    )
}

fn language_cookie(headers: &HeaderMap) -> Option<&str> {
    cookie(headers, LANGUAGE_COOKIE)
        .filter(|value| Preference::from_form(value).is_some())
        .or_else(|| cookie(headers, LEGACY_LANGUAGE_COOKIE)
            .filter(|value| Preference::from_form(value).is_some()))
}

fn localized(language: Language, body: impl IntoResponse) -> Response {
    let mut response = body.into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_LANGUAGE, HeaderValue::from_static(language.code()));
    headers.insert(header::CACHE_CONTROL, PRIVATE_NO_STORE);
    response
}

fn valid_form_encoding(input: &[u8]) -> bool {
    input.split(|&byte| byte == b'%').skip(1).all(|after| {
        after.get(..2).is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit))
    }) && percent_encoding::percent_decode(input).decode_utf8().is_ok()
}

fn decode_gate_form<T: DeserializeOwned>(body: &[u8]) -> Option<T> {
    if !valid_form_encoding(body) {
        return None;
    }
    serde_html_form::from_bytes(body).ok()
}

fn password_form<T: DeserializeOwned>(form: Result<RawForm, RawFormRejection>) -> Result<T, StatusCode> {
    let RawForm(body) = form.map_err(|error| error.status())?;
    decode_gate_form(&body).ok_or(StatusCode::UNPROCESSABLE_ENTITY)
}

async fn change_language(
    State(gate): State<Gate>,
    headers: HeaderMap,
    form: Result<RawForm, RawFormRejection>,
) -> Response {
    let language = gate_language(&gate, &headers).language();
    let messages = language.gate_messages();
    let body = match form {
        Ok(RawForm(body)) => body,
        Err(error) => return localized(language, (error.status(), messages.invalid_language_form)),
    };
    let Some(form) = decode_gate_form::<LanguageForm>(&body) else {
        return localized(language, (StatusCode::BAD_REQUEST, messages.invalid_language_form));
    };
    let Some(selection) = language_selection(&form) else {
        return localized(language, (StatusCode::BAD_REQUEST, messages.invalid_language_form));
    };
    let Some(preference) = Preference::from_form(selection) else {
        return localized(language, (StatusCode::BAD_REQUEST, messages.invalid_language));
    };
    let location = if let Some(target) = form.hedef {
        if known(&gate, &headers).await {
            settings_language_location(&gate, target, &form).await
        } else {
            "/".to_owned()
        }
    } else {
        "/".to_owned()
    };
    let mut response = redirect_with_cookie(language_cookie_value(LANGUAGE_COOKIE, preference));
    if let Ok(legacy) = HeaderValue::from_str(&language_cookie_value(LEGACY_LANGUAGE_COOKIE, preference)) {
        response.headers_mut().append(header::SET_COOKIE, legacy);
    }
    if let Ok(location) = HeaderValue::from_str(&location) {
        response.headers_mut().insert(header::LOCATION, location);
    }
    response.headers_mut().insert(header::CACHE_CONTROL, PRIVATE_NO_STORE);
    response
}

fn language_cookie_value(name: &str, preference: Preference) -> String {
    format!("{name}={}; Path=/; HttpOnly; Secure; SameSite=Lax; Max-Age={LANGUAGE_COOKIE_AGE}", preference.code())
}

#[derive(Deserialize)]
struct SidebarOrder {
    onceki: Vec<String>,
    hesaplar: Vec<String>,
}

async fn save_sidebar_order(
    State(gate): State<Gate>, headers: axum::http::HeaderMap, Json(order): Json<SidebarOrder>,
) -> Result<StatusCode, StatusCode> {
    if !known(&gate, &headers).await { return Err(StatusCode::UNAUTHORIZED); }
    let setup = gate.setup.as_ref().ok_or(StatusCode::NOT_FOUND)?;
    let _write = gate.account_writes.lock().await;
    let book = setup.book().await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let (rows, _) = book.sidebar_states().await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let current: Vec<_> = rows.into_iter().map(|(address, _)| address).collect();
    if current == order.hesaplar { return Ok(StatusCode::NO_CONTENT); }
    if current != order.onceki { return Err(StatusCode::CONFLICT); }

    let mut expected: Vec<_> = current.iter().collect();
    let mut submitted: Vec<_> = order.hesaplar.iter().collect();
    expected.sort_unstable();
    submitted.sort_unstable();
    if expected != submitted { return Err(StatusCode::BAD_REQUEST); }
    book.set_sidebar_order(&order.hesaplar).await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn logo() -> impl IntoResponse {
    (
        [(axum::http::header::CONTENT_TYPE, "image/png")],
        include_bytes!("../../../web/logo.png").as_slice(),
    )
}

async fn favicon() -> impl IntoResponse {
    (
        [(axum::http::header::CONTENT_TYPE, "image/x-icon")],
        include_bytes!("../../../web/icons/favicon.ico").as_slice(),
    )
}

async fn favicon_png() -> impl IntoResponse {
    (
        [(axum::http::header::CONTENT_TYPE, "image/png")],
        include_bytes!("../../../web/icons/favicon-32x32.png").as_slice(),
    )
}

async fn box_json(State(gate): State<Gate>, headers: axum::http::HeaderMap, Query(query): Query<AccountQuery>) -> impl IntoResponse {
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let context = gate_language(&gate, &headers);
    let language = context.language();
    let page = match page_context(&gate, query.hesap.as_deref(), context).await {
        Ok(page) => page,
        Err(status) => return status.into_response(),
    };
    let scope = match query.scope(&page).await {
        Ok(scope) => scope,
        Err(status) => return status.into_response(),
    };
    let source = query.selected(&page, &scope);
    let options = ListOptions::new(&query);
    let (folders, result, opened, total_unread) = match (&page.book, &page.mail) {
        (Some(book), Some(mail)) if !page.rows.is_empty() => {
            let folders = async {
                match scope.account.or_else(|| source.map(|letter| letter.account)) {
                    Some(account) if !account.is_empty() => book.folder_settings(account).await,
                    _ => Ok(Vec::new()),
                }
            };
            let rows = options.load(mail, &scope);
            let letter = async {
                match source {
                    Some(source) => source.open(mail, book).await,
                    None => Ok(None),
                }
            };
            let total = async {
                if page.rows.len() > 1 || scope.account.is_none() { mail.unread_inboxes().await } else { Ok(0) }
            };
            let (Ok(folders), Ok(rows), Ok(letter), Ok(total)) = tokio::join!(folders, rows, letter, total) else {
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            };
            (folders, rows, letter, total)
        }
        _ => (Vec::new(), crate::mailbox::ListedPage { rows: Vec::new(), page: 1, pages: 0 }, None, 0),
    };
    let letters = result.rows.into_iter().map(|row| serde_json::json!({
        "hesap": row.account, "klasor": row.folder, "uid": row.uid.to_string(), "gecerlilik": row.validity.to_string(),
        "kimden": row.sender, "konu": row.subject, "tarih": row.sent,
        "tarih_iso": row.sent_iso, "tarih_gosterim": context.format.mail_date(&row.sent, row.sent_iso.as_deref()),
        "yildiz": row.flags.split(',').any(|flag| flag == "flagged"), "okundu": row.flags.split(',').any(|flag| flag == "seen")
    })).collect::<Vec<_>>();
    let navigation = if scope.account.is_some() { folders.iter().map(|folder| serde_json::json!({
        "id": folder.id.to_string(), "ad": folder.ad, "rol": folder.role, "bagli": folder.path.is_some(),
        "etiket": folder_display(language, folder),
    })).collect::<Vec<_>>() } else { Vec::new() };
    let trash = folders.iter().find(|folder| folder.role.as_deref() == Some("trash")).and_then(|folder| folder.path.as_deref());
    let drafts = folders.iter().find(|folder| folder.role.as_deref() == Some("drafts")).and_then(|folder| folder.path.as_deref());
    let destinations = folders.iter().filter(|folder| folder.path.as_ref().is_some_and(|path|
        opened.as_ref().is_none_or(|(current, _)| current != path))).collect::<Vec<_>>();
    let destination_options = destinations.iter().map(|folder| serde_json::json!({
        "id": folder.id.to_string(), "ad": folder.ad, "etiket": folder_display(language, folder),
    })).collect::<Vec<_>>();
    let selected = opened.as_ref().zip(source).map(|((path, letter), source)| serde_json::json!({
        "hesap": source.account, "klasor": path, "uid": source.uid.to_string(), "gecerlilik": letter.validity.to_string(), "cop": trash,
        "kimden": letter.sender, "konu": letter.subject, "tarih": letter.sent, "taslak": drafts == Some(path.as_str()),
        "tarih_iso": letter.sent_iso, "tarih_gosterim": context.format.mail_date(&letter.sent, letter.sent_iso.as_deref()),
        "yildiz": letter.flags.split(',').any(|flag| flag == "flagged"), "okundu": letter.flags.split(',').any(|flag| flag == "seen")
    }));
    let (state, body, display) = match (&opened, source) {
        (Some((path, letter)), Some(source)) => {
            let state = letter.body_state();
            let display = reading_parts(letter, language, source.account, path, source.uid);
            let body = if state.is_some_and(BodyState::is_warning) { display.body.clone() }
                else { crate::html::split_attachments(&letter.body).1.to_owned() };
            (state, body, display)
        }
        _ => (None, String::new(), ReadingParts::default()),
    };
    let selected_folder = scope.folder.as_ref();
    let selected_name = selected_folder.map(|folder| folder.ad.as_str()).unwrap_or_default();
    let selected_id = scope.folder_id().map(|id| id.to_string());
    localized(language, Json(serde_json::json!({"hesaplar": page.rows.iter().map(|(address, status)| serde_json::json!({"adres": address, "durum": status})).collect::<Vec<_>>(),
        "klasorler": navigation, "tasi_hedefleri": destinations.iter().map(|folder| &folder.ad).collect::<Vec<_>>(),
        "tasi_hedef_secenekleri": destination_options, "mektuplar": letters,
        "govde": body, "govde_html": display.body, "ekler": display.files, "govde_durumu": state,
        "govde_tekrar": language.body_messages().retry, "govde_yukleme_hatasi": language.body_messages().unavailable,
        "gorunum": if scope.account.is_none() { "tum-gelen" } else { "hesap" }, "secili_hesap": scope.account.unwrap_or_default(),
        "secili_klasor": selected_name, "secili_klasor_id": selected_id,
        "secili_klasor_etiket": scope.label(&folders, language),
        "tum_gelen_etiket": language.all_inboxes(), "tum_gelen_okunmamis": total_unread,
        "mektup_erisilemiyor": query.mektup.is_some() && opened.is_none(),
        "sayfa": result.page, "sayfa_sayisi": result.pages, "secili_mektup": selected})))
}

async fn box_body(State(gate): State<Gate>, headers: axum::http::HeaderMap, Query(query): Query<AccountQuery>) -> impl IntoResponse {
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let context = gate_language(&gate, &headers);
    let language = context.language();
    let Ok(page) = page_context(&gate, query.hesap.as_deref(), context).await else { return StatusCode::SERVICE_UNAVAILABLE.into_response(); };
    let scope = match query.scope(&page).await {
        Ok(scope) => scope,
        Err(status) => return status.into_response(),
    };
    let source = query.selected(&page, &scope);
    let (Some(mail), Some(source)) = (&page.mail, source) else { return StatusCode::NOT_FOUND.into_response(); };
    let Some(book) = page.book.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
    let Ok(Some((path, mut letter))) = source.open(mail, book).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if letter.validity > 0 && (letter.body.is_empty()
        || query.tekrar.is_some() && letter.body_state().is_some_and(BodyState::is_warning))
    {
        match fetch_letter(mail, source.account, &path, letter.validity, source.uid).await {
            Some(loaded) => letter = loaded,
            None if letter.body.is_empty() => return StatusCode::BAD_GATEWAY.into_response(),
            None => {}
        }
    }
    let display = reading_parts(&letter, language, source.account, &path, source.uid);
    localized(language, Json(serde_json::json!({
        "govde_html": display.body, "ekler": display.files, "govde_durumu": letter.body_state(),
    })))
}

async fn app_page(State(gate): State<Gate>, headers: axum::http::HeaderMap) -> impl IntoResponse {
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let context = gate_language(&gate, &headers);
    localized(context.language(), Html(templates::document(include_str!("../../../web/dist/index.html"), context, &[])))
}

async fn language_probe(State(gate): State<Gate>, headers: HeaderMap) -> Response {
    localized(gate_language(&gate, &headers).language(), StatusCode::NO_CONTENT)
}

async fn app_asset(State(gate): State<Gate>, headers: axum::http::HeaderMap, axum::extract::Path(name): axum::extract::Path<String>) -> impl IntoResponse {
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    if name != "index.js" { return StatusCode::NOT_FOUND.into_response(); }
    ([(axum::http::header::CONTENT_TYPE, "text/javascript")], include_str!("../../../web/dist/assets/index.js")).into_response()
}

async fn home(
    State(gate): State<Gate>,
    headers: HeaderMap,
    uri: axum::http::Uri,
) -> Response {
    let raw_query = uri.query().unwrap_or_default();
    let parts: PagePartQuery = serde_html_form::from_str(raw_query).unwrap_or_default();
    let authenticated = known(&gate, &headers).await;
    let part = if parts.parca.is_empty() {
        None
    } else {
        if !authenticated { return StatusCode::UNAUTHORIZED.into_response(); }
        let selected = match parts.parca.as_slice() {
            [name] => match name.as_str() {
                "liste" => Some(PagePart::List),
                "govde" => Some(PagePart::Letter),
                "klasor" => Some(PagePart::Folders),
                _ => None,
            },
            _ => None,
        };
        let Some(selected) = selected else {
            return (StatusCode::BAD_REQUEST, "parca yok").into_response();
        };
        Some(selected)
    };
    let context = gate_language(&gate, &headers);
    let query_error = |status| {
        let language = context.language();
        localized(language, (status, language.gate_messages().invalid_query))
    };
    if part.is_none() && !valid_form_encoding(raw_query.as_bytes()) {
        return query_error(StatusCode::BAD_REQUEST);
    }
    let Query(query) = match Query::<AccountQuery>::try_from_uri(&uri) {
        Ok(query) => query,
        Err(error) if part.is_none() => return query_error(error.status()),
        Err(error) => return error.into_response(),
    };
    if let Some(part) = part {
        return page_part(&gate, &query, part, context).await.into_response();
    }
    if authenticated {
        let language = context.language();
        let notice = query.sonuc.as_deref().and_then(|code| {
            templates::send_message_key(code).or(match code {
                "hesap-eklendi" => Some("web-account-added"),
                "klasorler-baglandi" => Some("ui-folder-mappings-saved"),
                "tasindi" => Some("ui-letter-moved"),
                "silindi" => Some("ui-letter-deleted"),
                "geri" => Some("web-restored"),
                _ => None,
            })
        }).map(|key| language.ui(key)).unwrap_or_default();
        let kind = match query.sonuc.as_deref() {
            Some("kopyasiz" | "kopya_inceleme" | "belirsiz" | "izin_gerekli") => NoticeKind::Warning,
            Some("bos" | "kaldi" | "ek_buyuk" | "gonderen_yetkisiz" | "kaynak_yok" | "kaynak_govde_yok" | "kaynak_ek_yok" | "taslak_hedef_yok") => NoticeKind::Error,
            _ => NoticeKind::Info,
        };
        return accounts_page(&gate, AccountNotice::banner(notice, kind), &Filled::default(), &query, context)
            .await
            .into_response();
    }
    let language = context.language();
    let messages = language.gate_messages();
    match gate.setup.as_ref() {
        Some(setup) => match setup.ready().await {
            Ok(true) if setup.runtime_ready() => login_page(&gate, context, false),
            Ok(true) => localized(language, (StatusCode::SERVICE_UNAVAILABLE, messages.starting)),
            Ok(false) => install_page(&gate, context, InstallView::Form),
            Err(error) => {
                tracing::warn!(%error, "PluriMail hazır olma denetimi başarısız");
                localized(language, (StatusCode::SERVICE_UNAVAILABLE, messages.not_ready))
            }
        },
        None => install_page(&gate, context, InstallView::Form),
    }
}

async fn readiness(State(gate): State<Gate>) -> StatusCode {
    match gate.setup.as_ref() {
        Some(setup) if setup.runtime_ready() && matches!(setup.ready().await, Ok(true)) => StatusCode::NO_CONTENT,
        _ => StatusCode::SERVICE_UNAVAILABLE,
    }
}

#[derive(Default, Deserialize)]
struct PagePartQuery {
    #[serde(default)]
    parca: Vec<String>,
}

enum PagePart {
    List,
    Letter,
    Folders,
}

async fn enter(
    State(gate): State<Gate>,
    connect: axum::extract::ConnectInfo<std::net::SocketAddr>,
    headers: HeaderMap,
    form: Result<RawForm, RawFormRejection>,
) -> Response {
    let context = gate_language(&gate, &headers);
    let language = context.language();
    let messages = language.gate_messages();
    let form: LoginForm = match password_form(form) {
        Ok(form) => form,
        Err(status) => return localized(language, (status, messages.invalid_login_form)),
    };
    let Some(setup) = gate.setup.as_ref() else {
        return localized(language, (StatusCode::NOT_FOUND, messages.login_unavailable));
    };
    if !setup.runtime_ready() {
        return localized(language, (StatusCode::SERVICE_UNAVAILABLE, messages.starting));
    }
    let addr = client_ip(connect.0.ip(), gate.trusted_proxy, &headers).to_string();
    let locked = gate.fails.lock().await.get(&addr).is_some_and(|(count, at)| {
        *count >= 5 && at.elapsed() < Duration::from_secs(15 * 60)
    });
    if locked {
        return login_page(&gate, context, true);
    }
    if let Err(error) = setup.unlock_checked(&form.parola).await {
        match error {
            SetupError::Busy => return localized(language, (StatusCode::TOO_MANY_REQUESTS, messages.password_busy)),
            SetupError::Internal(error) => tracing::warn!(%error, "PluriMail parola denetimi tamamlanamadı"),
            _ => {}
        }
        let mut fails = gate.fails.lock().await;
        let entry = fails.entry(addr).or_insert((0, Instant::now()));
        if entry.1.elapsed() >= Duration::from_secs(15 * 60) {
            *entry = (1, Instant::now());
        } else {
            entry.0 += 1;
            if entry.0 >= 5 {
                entry.1 = Instant::now();
            }
        }
        return login_page(&gate, context, true);
    }
    gate.fails.lock().await.remove(&addr);
    start_session(&gate, language).await
}

fn new_session_token() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| "Oturum oluşturulamadı.".to_string())?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

async fn start_session(gate: &Gate, language: Language) -> Response {
    let token = match new_session_token() {
        Ok(token) => token,
        Err(_) => return localized(language, (StatusCode::INTERNAL_SERVER_ERROR, language.gate_messages().session_failed)),
    };
    let desktop = gate.is_desktop();
    let mut sessions = gate.sessions.lock().await;
    if desktop {
        #[cfg(feature = "desktop")]
        if let Err(error) = desktop::remember(gate, language) {
            return localized(language, (StatusCode::INTERNAL_SERVER_ERROR, error));
        }
        sessions.clear();
    } else {
        sessions.retain(|(_, started)| started.elapsed() < SESSION_AGE);
        if sessions.len() == 4 { sessions.pop_front(); }
    }
    sessions.push_back((token.clone(), Instant::now()));
    redirect_with_cookie(session_cookie(gate, &token, (!desktop).then_some(SESSION_AGE.as_secs())))
}

fn redirect_with_cookie(cookie: String) -> Response {
    (
        StatusCode::SEE_OTHER,
        [(axum::http::header::SET_COOKIE, cookie), (axum::http::header::LOCATION, "/".to_string())],
    )
        .into_response()
}

fn session_cookie(gate: &Gate, token: &str, max_age: Option<u64>) -> String {
    // The desktop WebView uses HTTP on loopback and has a separate access cookie.
    let secure = if gate.is_desktop() { "" } else { " Secure;" };
    let mut cookie = format!("{SESSION_COOKIE}={token}; HttpOnly;{secure} SameSite=Strict; Path=/");
    if let Some(max_age) = max_age {
        cookie.push_str(&format!("; Max-Age={max_age}"));
    }
    cookie
}

fn client_ip(peer: IpAddr, trusted_proxy: Option<IpAddr>, headers: &axum::http::HeaderMap) -> IpAddr {
    if trusted_proxy == Some(peer) {
        return headers.get("x-real-ip").and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse().ok()).unwrap_or(peer);
    }
    peer
}

#[cfg(test)]
mod gate_tests {
    use super::*;
    use axum::http::HeaderMap;

    #[test]
    fn client_ip_only_uses_headers_from_the_configured_proxy() {
        let peer: IpAddr = "127.0.0.1".parse().unwrap();
        let original: IpAddr = "192.0.2.4".parse().unwrap();
        let mut headers = HeaderMap::new();
        headers.insert("x-real-ip", "192.0.2.4".parse().unwrap());
        assert_eq!(client_ip(peer, None, &headers), peer);
        assert_eq!(client_ip(peer, Some(original), &headers), peer);
        assert_eq!(client_ip(peer, Some(peer), &headers), original);
        headers.insert("x-real-ip", "192.0.2.4, 192.0.2.5".parse().unwrap());
        assert_eq!(client_ip(peer, Some(peer), &headers), peer);
    }

    #[tokio::test]
    async fn browser_token_is_rejected_after_server_expiry() {
        let mut gate = gate();
        gate.sessions = Arc::new(Mutex::new(VecDeque::from([
            ("fresh".into(), Instant::now()),
            ("expired".into(), Instant::now() - SESSION_AGE),
        ])));
        let mut headers = HeaderMap::new();
        headers.insert("cookie", "oturum=fresh".parse().unwrap());
        assert!(known(&gate, &headers).await);
        headers.insert("cookie", "oturum=expired".parse().unwrap());
        assert!(!known(&gate, &headers).await);
    }

    #[test]
    fn id_field_accepts_aliases_and_rejects_conflicts() {
        assert_eq!(id_field(Some(7), None), Ok(Some(7)));
        assert_eq!(id_field(None, Some(8)), Ok(Some(8)));
        assert_eq!(id_field(Some(9), Some(9)), Ok(Some(9)));
        assert_eq!(id_field(Some(10), Some(11)), Err(StatusCode::BAD_REQUEST));
        assert_eq!(id_field(None, None), Ok(None));
    }

    #[test]
    fn form_limit_accepts_aliases_and_rejects_conflicts() {
        assert_eq!(form_limit(Some(4), None), Ok(4));
        assert_eq!(form_limit(None, Some(5)), Ok(5));
        assert_eq!(form_limit(Some(6), Some(6)), Ok(6));
        assert_eq!(form_limit(Some(7), Some(8)), Err(StatusCode::BAD_REQUEST));
        assert_eq!(form_limit(None, None), Err(StatusCode::BAD_REQUEST));
    }
}

async fn leave(State(gate): State<Gate>, headers: axum::http::HeaderMap) -> impl IntoResponse {
    let token = session_token(&headers);
    let desktop = gate.is_desktop();
    if desktop || token.is_some() {
        let _write = if desktop { Some(gate.account_writes.lock().await) } else { None };
        let mut sessions = gate.sessions.lock().await;
        #[cfg(feature = "desktop")]
        if desktop {
            let language = gate_language(&gate, &headers).language();
            if let Err(error) = desktop::forget(&gate, language) {
                return localized(language, (StatusCode::INTERNAL_SERVER_ERROR, error));
            }
        }
        sessions.retain(|(item, _)| !desktop && Some(item.as_str()) != token);
        drop(sessions);
        gate.oauth_requests.lock().await.retain(|_, request| !desktop && Some(request.session.as_str()) != token);
    }
    redirect_with_cookie(session_cookie(&gate, "", Some(0)))
}

async fn install(
    State(gate): State<Gate>,
    headers: HeaderMap,
    form: Result<RawForm, RawFormRejection>,
) -> Response {
    let context = gate_language(&gate, &headers);
    let language = context.language();
    let messages = language.gate_messages();
    let form: InstallForm = match password_form(form) {
        Ok(form) => form,
        Err(status) => return localized(language, (status, messages.invalid_install_form)),
    };
    let Some(setup) = gate.setup.as_ref() else {
        return localized(language, (StatusCode::NOT_FOUND, messages.setup_unavailable));
    };
    match setup.create_checked(&form.bir, &form.iki).await {
        Ok(()) if gate.is_desktop() => start_session(&gate, language).await,
        Ok(()) => install_page(&gate, context, InstallView::Finished),
        Err(SetupError::PasswordMismatch) => install_page(&gate, context, InstallView::Mismatch),
        Err(SetupError::AlreadyInstalled) => localized(language, (StatusCode::CONFLICT, messages.already_installed)),
        Err(SetupError::Busy) => localized(language, (StatusCode::TOO_MANY_REQUESTS, messages.password_busy)),
        Err(_) => localized(language, (StatusCode::SERVICE_UNAVAILABLE, messages.setup_failed)),
    }
}

fn login_page(gate: &Gate, context: LanguageContext, error: bool) -> Response {
    let messages = context.language().gate_messages();
    let mut page = include_str!("sign-in.html")
        .replace("{{sign-in}}", &escape(messages.sign_in))
        .replace("{{password}}", &escape(messages.password));
    page = password_notice(page, error.then_some(("sign-in-error", messages.invalid_sign_in)));
    gate_page(gate, context, page)
}

enum InstallView {
    Form,
    Mismatch,
    Finished,
}

fn install_page(gate: &Gate, context: LanguageContext, view: InstallView) -> Response {
    let messages = context.language().gate_messages();
    let finished = matches!(view, InstallView::Finished);
    let title = if finished { messages.setup_complete } else { messages.setup_title };
    let page = include_str!("setup.html")
        .replace("{{heading}}", &escape(title))
        .replace("{{setup-instructions}}", &escape(messages.setup_instructions))
        .replace("{{password}}", &escape(messages.password))
        .replace("{{password-confirmation}}", &escape(messages.password_confirmation))
        .replace("{{finish-setup}}", &escape(messages.finish_setup))
        .replace("{{setup-complete-instructions}}", &escape(messages.setup_complete_instructions))
        .replace("{{back-to-sign-in}}", &escape(messages.back_to_sign_in))
        .replace("{{form-hidden}}", if finished { " hidden" } else { "" })
        .replace("{{result-hidden}}", if finished { "" } else { " hidden" });
    let error = matches!(view, InstallView::Mismatch).then_some(("setup-error", messages.password_mismatch));
    gate_page(gate, context, password_notice(page, error))
}

fn password_notice(page: String, error: Option<(&str, &str)>) -> String {
    let (notice, attributes) = match error {
        Some((id, message)) => {
            let id = escape_attr(id);
            let message = escape(message);
            (
                format!(r#"<p class="form-note error" id="{id}" role="alert">{message}</p>"#),
                format!(r#" aria-invalid="true" aria-describedby="{id}""#),
            )
        }
        None => (String::new(), String::new()),
    };
    page.replace("{{notice}}", &notice).replace("{{status-attributes}}", &attributes)
}

fn gate_page(gate: &Gate, context: LanguageContext, page: String) -> Response {
    let language = context.language();
    let messages = language.gate_messages();
    let selector = if gate.is_desktop() { String::new() } else { language_selector(context) };
    let page = page
        .replace("{{lang}}", &escape_attr(language.code()))
        .replace("{{dir}}", &escape_attr(language.direction()))
        .replace("{{language-choice}}", &selector)
        .replace("{{version-label}}", &escape(&language.version(APP_VERSION)))
        .replace("{{official-site}}", &escape(messages.official_site));
    localized(language, Html(page))
}

fn language_selector(context: LanguageContext) -> String {
    let messages = context.language().gate_messages();
    format!(
        concat!(
            r#"<form class="language-select" method="post" action="/language">"#,
            r#"<label>{}<select name="language">{}</select></label>"#,
            r#"<button type="submit">{}</button></form>"#,
        ),
        escape(messages.language), language_options(context), escape(messages.apply),
    )
}

fn settings_language_card(context: LanguageContext, desktop: bool) -> String {
    let language = context.language();
    let control = if desktop {
        format!("<p>{}</p>", escape(language.ui("ui-use-desktop-language")))
    } else {
        format!(
            concat!(
                r#"<form class="language-select" method="post" action="/language">"#,
                r#"<input type="hidden" name="hedef" value="general">"#,
                r#"<select name="language" aria-labelledby="interface-language-heading">{}</select>"#,
                r#"<button class="button primary" type="submit">{}</button></form>"#,
            ),
            language_options(context), escape(language.gate_messages().apply),
        )
    };
    format!(
        concat!(
            r#"<section class="settings-group language-settings" aria-labelledby="interface-language-heading">"#,
            r#"<h2 id="interface-language-heading">{}</h2>{control}</section>"#,
        ),
        escape(language.ui("ui-interface-language")),
        control = control,
    )
}

fn language_options(context: LanguageContext) -> String {
    use std::fmt::Write as _;

    let messages = context.language().gate_messages();
    let selected = |preference| if context.preference == preference { " selected" } else { "" };
    let mut options = format!(
        r#"<option value="auto"{}>{}</option>"#,
        selected(Preference::Automatic),
        escape(messages.automatic),
    );
    for language in Language::all() {
        let code = escape_attr(language.code());
        let direction = escape_attr(language.direction());
        let name = escape(language.name());
        let active = selected(Preference::Manual(language));
        write!(options, r#"<option value="{code}" lang="{code}" dir="{direction}"{active}>{name}</option>"#).unwrap();
    }
    options
}

#[derive(Deserialize)]
struct AddQuery {
    adres: Option<String>,
}

async fn add_page(State(gate): State<Gate>, headers: axum::http::HeaderMap, Query(query): Query<AddQuery>) -> impl IntoResponse {
    if !known(&gate, &headers).await {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let context = gate_language(&gate, &headers);
    if let Some(address) = query.adres.as_deref().map(str::trim).filter(|address| account_domain(address).is_some()) {
        return discover_account(&gate, address, context).await;
    }
    accounts_page(&gate, AccountNotice::default(), &Filled { open: true, ..Filled::default() }, &AccountQuery::default(), context)
        .await
        .into_response()
}

async fn find_servers(
    State(gate): State<Gate>,
    headers: axum::http::HeaderMap,
    body: axum::body::Body,
) -> impl IntoResponse {
    if !known(&gate, &headers).await {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let Ok(bytes) = axum::body::to_bytes(body, 64 * 1024).await else { return StatusCode::BAD_REQUEST.into_response(); };
    let Ok(form) = form_from::<FindForm>(&bytes) else { return StatusCode::BAD_REQUEST.into_response(); };
    let address = form.adres.trim();
    let context = gate_language(&gate, &headers);
    let language = context.language();
    if account_domain(address).is_none() {
        return accounts_page(&gate, AccountNotice::form(language.ui("ui-email-invalid"), NoticeKind::Error), &Filled::default(), &AccountQuery::default(), context).await.into_response();
    }
    discover_account(&gate, address, context).await
}

async fn discover_account(gate: &Gate, address: &str, context: LanguageContext) -> axum::response::Response {
    let language = context.language();
    let Some(domain) = account_domain(address) else { return StatusCode::BAD_REQUEST.into_response(); };
    let profile = crate::accounts::profile(domain);
    let found = crate::accounts::lookup(domain).await;
    let notice = match (&found, &profile) {
        (_, Some(profile)) if profile.oauth == Some(Provider::Microsoft) =>
            language.ui("ui-microsoft-discovery").to_owned(),
        (_, Some(profile)) if profile.name == "Yandex" =>
            language.ui("ui-yandex-discovery").into(),
        (_, Some(profile)) if profile.application_password =>
            language.ui_with("ui-provider-discovery", &[("provider", profile.name)]),
        (Ok(found), _) if found.imap.is_some() && found.smtp.is_some() =>
            language.ui("ui-discovery-found").into(),
        (Ok(found), _) if found.imap.is_some() || found.smtp.is_some() =>
            language.ui("ui-discovery-partial").into(),
        _ => language.ui("ui-discovery-missing").into(),
    };
    let filled = Filled::discovered(address, profile.as_ref(), found.ok());
    accounts_page(gate, AccountNotice::form(&notice, NoticeKind::Info), &filled, &AccountQuery::default(), context).await.into_response()
}

fn account_domain(address: &str) -> Option<&str> {
    if address.len() > 254 || address.contains(['\r', '\n', '\0']) || address.parse::<lettre::Address>().is_err() { return None; }
    address.rsplit_once('@').map(|(_, domain)| domain)
}

struct OAuthRequest {
    session: String,
    address: String,
    provider: Provider,
    app: OAuthApp,
    verifier: String,
    started: Instant,
    receive_only: bool,
    #[cfg(feature = "desktop")]
    returned: Option<OAuthReturn>,
    #[cfg(feature = "desktop")]
    language: LanguageContext,
}

#[derive(Deserialize)]
struct OAuthStart {
    adres: String,
    saglayici: Provider,
    salt_alim: Option<String>,
}

async fn oauth_start(State(gate): State<Gate>, headers: axum::http::HeaderMap, Form(form): Form<OAuthStart>) -> axum::response::Response {
    let Some(session) = session_token(&headers) else { return StatusCode::UNAUTHORIZED.into_response(); };
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let address = form.adres.trim();
    let context = gate_language(&gate, &headers);
    let language = context.language();
    if account_domain(address).is_none() { return localized(language, (StatusCode::BAD_REQUEST, language.ui("ui-email-invalid"))).into_response(); }
    match begin_oauth(&gate, session, address, form.saglayici, form.salt_alim.as_deref() == Some("1"), context).await {
        Ok(response) => response,
        Err(error) => oauth_account_notice(&gate, address, form.saglayici, &error, context).await,
    }
}

async fn begin_oauth(gate: &Gate, session: &str, address: &str, provider: Provider, receive_only: bool, context: LanguageContext) -> Result<axum::response::Response, String> {
    let language = context.language();
    let generic = || language.ui("ui-oauth-start-failed");
    let app = gate.oauth_app(provider).map_err(|_| generic())?;
    #[cfg(feature = "desktop")]
    if matches!(gate.desktop_callback, Some(desktop_oauth::CallbackStatus::Unavailable)) {
        return Err(language.ui_with("ui-oauth-port-busy", &[("port", &crate::accounts::DESKTOP_OAUTH_PORT.to_string())]));
    }
    let state = crate::accounts::oauth_nonce().map_err(|_| generic())?;
    let verifier = crate::accounts::oauth_nonce().map_err(|_| generic())?;
    let location = app.authorization(provider, address, &state, &verifier, receive_only);
    let mut requests = gate.oauth_requests.lock().await;
    requests.retain(|_, request| request.started.elapsed() < OAUTH_AGE
        && (request.session != session || request.address != address));
    if requests.len() >= 32 { return Err(language.ui("ui-oauth-too-many").into()); }
    #[cfg(feature = "desktop")]
    let desktop = gate.is_desktop().then(|| desktop_oauth::waiting_page(address, provider, &state, &location, context));
    requests.insert(state, OAuthRequest {
        session: session.into(), address: address.into(), provider, app, verifier, started: Instant::now(), receive_only,
        #[cfg(feature = "desktop")]
        returned: None,
        #[cfg(feature = "desktop")]
        language: context,
    });
    #[cfg(feature = "desktop")]
    if let Some(response) = desktop { return Ok(response); }
    Ok(axum::response::Redirect::to(&location).into_response())
}

#[derive(Deserialize)]
struct OAuthReturn {
    state: String,
    code: Option<String>,
    error: Option<String>,
}

async fn oauth_return(State(gate): State<Gate>, headers: HeaderMap, uri: Uri, Query(form): Query<OAuthReturn>) -> axum::response::Response {
    let language = gate_language(&gate, &headers).language();
    if form.state.len() != 43 || form.code.as_ref().is_some_and(|code| code.len() > 8192) { return StatusCode::BAD_REQUEST.into_response(); }
    let error = match form.error.as_deref() { Some("access_denied") => "access_denied", Some(_) => "provider_error", None => "" };
    let callback_path = uri.path();
    let html = format!(r#"<!doctype html><html lang="{lang}" dir="{dir}"><meta charset="utf-8"><title>{msg_ui_oauth_title}</title>
        <form method="post" action="{callback_path}"><input type="hidden" name="state" value="{}">
        <input type="hidden" name="code" value="{}"><input type="hidden" name="error" value="{error}">
        <button type="submit">{msg_ui_oauth_return}</button></form>
        <script>history.replaceState(null, "", "{callback_path}"); document.forms[0].submit();</script></html>"#,
        escape_attr(&form.state), escape_attr(form.code.as_deref().unwrap_or_default()), lang = language.code(), dir = language.direction(),
        callback_path = escape_attr(callback_path),
        msg_ui_oauth_title = escape_attr(language.ui("ui-oauth-title")),
        msg_ui_oauth_return = escape_attr(language.ui("ui-oauth-return")),);
    ([("cache-control", "no-store"), ("referrer-policy", "no-referrer")], axum::response::Html(html)).into_response()
}

async fn oauth_finish(State(gate): State<Gate>, headers: axum::http::HeaderMap, Form(form): Form<OAuthReturn>) -> axum::response::Response {
    let context = gate_language(&gate, &headers);
    let language = context.language();
    let Some(session) = session_token(&headers) else { return StatusCode::UNAUTHORIZED.into_response(); };
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let request = {
        let mut requests = gate.oauth_requests.lock().await;
        requests.retain(|_, request| request.started.elapsed() < OAUTH_AGE);
        if requests.get(&form.state).is_some_and(|request| request.session == session) { requests.remove(&form.state) } else { None }
    };
    let Some(request) = request else {
        return localized(language, (StatusCode::BAD_REQUEST, language.ui("ui-oauth-invalid-or-expired")));
    };
    complete_oauth(&gate, request, form, context).await
}

async fn complete_oauth(gate: &Gate, request: OAuthRequest, form: OAuthReturn, context: LanguageContext) -> axum::response::Response {
    let language = context.language();
    let failed = || language.ui("ui-oauth-provider-error");
    let outcome: Result<String, String> = async {
        match form.error.as_deref() {
            Some("access_denied") => return Err(language.ui("ui-oauth-denied").into()),
            Some(error) if !error.is_empty() => return Err(language.ui("ui-oauth-provider-error").into()),
            _ => {}
        }
        let code = form.code.as_deref().filter(|code| !code.is_empty() && code.len() <= 8192).ok_or(language.ui("ui-oauth-no-code"))?;
        let tokens = request.app.exchange(request.provider, &request.address, code, &request.verifier).await.map_err(|_| failed())?;
        let setup = gate.setup.as_ref().ok_or(language.gate_messages().setup_unavailable)?;
        let _write = gate.account_writes.lock().await;
        if !session_valid(gate, &request.session).await { return Err(language.ui("web-oauth-expired-session").into()); }
        if gate.is_desktop() && gate.oauth_app(request.provider).ok().as_ref() != Some(&request.app) {
            return Err(language.ui("ui-oauth-settings-changed").into());
        }
        let book = setup.book().await.map_err(|_| failed())?;
        let address = &request.address;
        let first = book.connection(address).await.map_err(|_| failed())?.is_none();
        let desktop_client = gate.is_desktop().then_some(request.app.client_id.as_str());
        book.add_oauth(address, request.provider, tokens, request.receive_only, desktop_client).await
            .map_err(|error| templates::connection_message(language, error))?;
        let folders_bound = refresh_added_account(setup, &book, address, first).await;
        Ok(if !first { format!("{}&sonuc=baglandi", account_settings_url(address)) }
            else if folders_bound { format!("/?hesap={}&sonuc=hesap-eklendi", query_value(address)) }
            else { format!("{}&ilk=1", folder_settings_url(address)) })
    }.await;
    match outcome {
        Ok(location) => axum::response::Redirect::to(&location).into_response(),
        Err(error) => oauth_account_notice(gate, &request.address, request.provider, &error, context).await,
    }
}

async fn oauth_account_notice(gate: &Gate, address: &str, provider: Provider, error: &str, context: LanguageContext) -> axum::response::Response {
    let profile = provider.profile(address);
    let filled = Filled { oauth: Some(provider),
        ..Filled::discovered(address, Some(&profile), Some(profile.servers())) };
    accounts_page(gate, AccountNotice::form(error, NoticeKind::Error), &filled, &AccountQuery::default(), context).await.into_response()
}

fn send_result(headers: &axum::http::HeaderMap, address: &str, durum: &str, id: Option<&str>) -> axum::response::Response {
    if wants_json(headers) {
        let status = match durum {
            "sirada" | "izin_gerekli" => StatusCode::ACCEPTED,
            "gonderen_yetkisiz" => StatusCode::CONFLICT,
            _ => StatusCode::OK,
        };
        return (status, Json(serde_json::json!({"sonuc": durum, "id": id}))).into_response();
    }
    let address = query_value(address);
    (StatusCode::SEE_OTHER, [(axum::http::header::LOCATION, format!("/?hesap={address}&sonuc={durum}"))]).into_response()
}

fn wants_json(headers: &axum::http::HeaderMap) -> bool {
    headers.get(axum::http::header::ACCEPT).is_some_and(|value| value.as_bytes().starts_with(b"application/json"))
}

fn send_status(status: &str) -> &'static str {
    match status {
        "accepted" | "kabul" => "gitti",
        "no_copy" | "kopya_yok" => "kopyasiz",
        "copy_review" | "kopya_inceleme" => "kopya_inceleme",
        "consent_required" | "izin_gerekli" => "izin_gerekli",
        "uncertain" | "belirsiz" => "belirsiz",
        "failed" | "hata" => "kaldi",
        _ => "sirada",
    }
}

async fn send_progress(
    State(gate): State<Gate>, headers: axum::http::HeaderMap, axum::extract::Path(id): axum::extract::Path<String>,
) -> impl IntoResponse {
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    if id.len() != 32 || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) { return StatusCode::NOT_FOUND.into_response(); }
    let Some(setup) = gate.setup.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
    let Ok(pool) = setup.pool().await else { return StatusCode::SERVICE_UNAVAILABLE.into_response(); };
    let Ok(queue) = crate::outbound::Queue::from_pool(pool.clone(), &setup.root().join("outbox")) else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let Ok(status) = queue.status(&id).await else { return StatusCode::NOT_FOUND.into_response(); };
    Json(serde_json::json!({"sonuc": send_status(&status)})).into_response()
}

async fn compose_source(
    State(gate): State<Gate>, headers: axum::http::HeaderMap, Query(source): Query<ComposeSource>,
) -> Result<impl IntoResponse, StatusCode> {
    if !known(&gate, &headers).await { return Err(StatusCode::UNAUTHORIZED); }
    let language = gate_language(&gate, &headers).language();
    let private_json = |value| localized(language, Json(value));
    let setup = gate.setup.as_ref().ok_or(StatusCode::NOT_FOUND)?;
    let mail = setup.mailbox().await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let book = setup.book().await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let mut letter = source.open(&mail).await?;
    let draft_uid = if source.is_draft() {
        source.check_draft(&book).await?;
        let uid = u32::try_from(source.mektup).map_err(|_| StatusCode::BAD_REQUEST)?;
        if letter.body.is_empty() || source.tekrar.is_some() && letter.body_state().is_some_and(BodyState::is_warning) {
            if let Some(loaded) = fetch_letter(&mail, &source.hesap, &source.klasor, source.gecerlilik, uid).await {
                letter = loaded;
            } else if letter.body.is_empty() {
                return Err(StatusCode::BAD_GATEWAY);
            }
        }
        Some(uid)
    } else {
        None
    };
    let state = letter.body_state();
    let (remote_headers, senders) = tokio::join!(source.headers(&book), book.senders(Some(&source.hesap)));
    let remote_headers = match remote_headers {
        Err(StatusCode::BAD_GATEWAY) if draft_uid.is_some() && state.is_some_and(BodyState::is_warning) => String::new(),
        result => result?,
    };
    let senders = senders.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let header = |name| crate::mime::header_value(&remote_headers, name);
    if let Some(uid) = draft_uid {
        let display = display_parts(&letter.body, letter.parts.as_deref(), &source.hesap, &source.klasor, uid, source.gecerlilik, false, language);
        let format = match header("x-plurimail-format").as_str() {
            "html" => "html",
            "duz" => "duz",
            _ if crate::mime::display_is_plain(&letter.body) => "duz",
            _ => "html",
        };
        let from = crate::outbound::mail_addresses(&letter.sender);
        let sender = senders.iter().find(|choice| from.iter().any(|address| choice.adres.eq_ignore_ascii_case(address)));
        return Ok(private_json(serde_json::json!({
            "kime": letter.recipients, "kopya": letter.copies, "gizli": header("bcc"), "konu": letter.subject,
            "govde_html": if state == Some(BodyState::Content) { display.body } else { String::new() },
            "govde_durumu": state, "govde_uyari": body_warning(language, state),
            "govde_tekrar": language.body_messages().draft_retry, "govde_vazgec": language.body_messages().cancel,
            "ekler": display.files, "bildirim": !header("disposition-notification-to").is_empty(),
            "bicim": format, "gonderenler": senders, "gonderen": sender.map(|choice| &choice.adres),
        })));
    }
    let reply_to = crate::outbound::mail_addresses(&header("reply-to"));
    let mut to = if reply_to.is_empty() { crate::outbound::mail_addresses(&letter.sender) } else { reply_to };
    let mut cc = Vec::new();
    if source.islem.as_deref() == Some("tum") {
        to.extend(crate::outbound::mail_addresses(&letter.recipients));
        cc = crate::outbound::mail_addresses(&letter.copies);
    }
    let mut seen = std::collections::HashSet::new();
    if source.islem.as_deref() == Some("tum") {
        seen.extend(senders.iter().map(|choice| choice.adres.to_ascii_lowercase()));
    }
    to.retain(|address| seen.insert(address.to_ascii_lowercase()));
    cc.retain(|address| seen.insert(address.to_ascii_lowercase()));
    let (sender, suggested) = reply_sender(&source.hesap, &senders, &remote_headers, &letter);
    Ok(private_json(serde_json::json!({
        "kime": to.join(", "), "kopya": cc.join(", "), "gonderenler": senders, "gonderen": sender, "gonderen_adaylari": suggested,
        "govde_durumu": state,
    })))
}

fn reply_sender<'a>(
    account: &'a str, senders: &'a [crate::accounts::SenderChoice], headers: &str, letter: &crate::mailbox::LetterHead,
) -> (Option<&'a str>, Vec<&'a str>) {
    if !senders.iter().any(|choice| choice.gonderebilir && choice.adres != account) {
        return (Some(account), Vec::new());
    }
    if let Some(header) = senders.first().map(|choice| choice.recipient_header.as_str()).filter(|header| !header.is_empty()) {
        let count = headers.lines().filter(|line| !line.starts_with([' ', '\t']))
            .filter(|line| line.split_once(':').is_some_and(|(name, _)| name.trim().eq_ignore_ascii_case(header))).take(2).count();
        if count == 1 {
            if let Ok(original) = crate::mime::header_value(headers, header).parse::<lettre::message::Mailbox>()
                && let Some(sender) = senders.iter().find(|choice| choice.gonderebilir && choice.adres.eq_ignore_ascii_case(original.email.as_ref()))
            {
                return (Some(&sender.adres), Vec::new());
            }
        }
    }
    let mut visible = crate::outbound::mail_addresses(&letter.recipients);
    visible.extend(crate::outbound::mail_addresses(&letter.copies));
    let suggested = senders.iter().filter(|choice| choice.gonderebilir
        && visible.iter().any(|address| choice.adres.eq_ignore_ascii_case(address)))
        .map(|choice| choice.adres.as_str()).collect();
    (None, suggested)
}

#[derive(Deserialize)]
struct ComposeSource {
    hesap: String,
    klasor: String,
    mektup: i64,
    gecerlilik: i64,
    islem: Option<String>,
    tekrar: Option<String>,
}

impl ComposeSource {
    fn is_draft(&self) -> bool { self.islem.as_deref() == Some("taslak") }
    fn is_reply(&self) -> bool { matches!(self.islem.as_deref(), Some("yanit" | "tum")) }

    async fn open(&self, mail: &crate::mailbox::Box) -> Result<crate::mailbox::LetterHead, StatusCode> {
        if !imap_number(self.mektup) || !self.gecerlilik.checked_abs().is_some_and(imap_number) {
            return Err(StatusCode::BAD_REQUEST);
        }
        mail.open_letter_at(&self.hesap, &self.klasor, self.mektup, Some(self.gecerlilik)).await
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?.ok_or(StatusCode::NOT_FOUND)
    }

    async fn check_draft(&self, book: &crate::accounts::AccountBook) -> Result<(), StatusCode> {
        let folder = book.draft_folder(&self.hesap).await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        if self.gecerlilik <= 0 || folder.as_deref() != Some(self.klasor.as_str()) {
            return Err(StatusCode::CONFLICT);
        }
        Ok(())
    }

    async fn headers(&self, book: &crate::accounts::AccountBook) -> Result<String, StatusCode> {
        if self.gecerlilik < 0 { return Ok(String::new()); }
        let login = book.imap_login(&self.hesap).await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        let Some(login) = login else { return Err(StatusCode::NOT_FOUND); };
        crate::engine::compose_headers(&login, &self.klasor, self.gecerlilik, self.mektup).await.map_err(|error| {
            if matches!(error, PartError::ValidityChanged) { StatusCode::CONFLICT } else { StatusCode::BAD_GATEWAY }
        })
    }
}

async fn send_mail(State(gate): State<Gate>, headers: axum::http::HeaderMap, body: axum::body::Body) -> impl IntoResponse {
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let Some(config) = gate.config.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
    let Ok(limits) = crate::config::limits(config) else { return StatusCode::SERVICE_UNAVAILABLE.into_response(); };
    let mut form = match compose_form(&headers, body, limits.attach_bytes).await {
        Ok(form) => form,
        Err(ComposeError::Large) => {
            return if wants_json(&headers) {
                (StatusCode::PAYLOAD_TOO_LARGE, Json(serde_json::json!({"sonuc": "ek_buyuk"}))).into_response()
            } else {
                let language = gate_language(&gate, &headers).language();
                localized(language, Html(format!("<p>{}</p>", escape(language.ui("web-send-large")))))
            };
        }
        Err(ComposeError::Invalid) => return StatusCode::BAD_REQUEST.into_response(),
    };
    if [&form.kime, &form.kopya, &form.gizli, &form.konu, &form.hesap, &form.kimden].iter().any(|value| value.contains(['\r', '\n', '\0'])) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    if form.hesap.trim().is_empty() {
        let language = gate_language(&gate, &headers).language();
        return localized(language, Html(format!("<p>{}</p>", escape(language.ui("web-select-sender")))));
    }
    let Some(setup) = gate.setup.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
    let Ok(book) = setup.book().await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response(); };
    let owner = form.hesap.trim();
    let chosen = if form.kimden.trim().is_empty() { owner } else { form.kimden.trim() };
    let reply = form.yanit.is_some() || form.kaynak.as_ref().is_some_and(ComposeSource::is_reply);
    let scoped = reply || form.kaynak.as_ref().is_some_and(ComposeSource::is_draft);
    if scoped && form.kaynak.as_ref().is_some_and(|source| source.hesap != owner) {
        return send_result(&headers, owner, "gonderen_yetkisiz", None);
    }
    let mut address = owner.to_owned();
    let sender = match book.sender(owner, chosen).await {
        Ok(Some(sender)) => sender,
        Ok(None) if !scoped && form.kaynak.is_none() && !form.kimden.is_empty() => match book.sender(chosen, chosen).await {
            Ok(Some(sender)) => { address = sender.0.clone(); sender }
            Ok(None) => return send_result(&headers, owner, "gonderen_yetkisiz", None),
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        },
        Ok(None) => return send_result(&headers, owner, "gonderen_yetkisiz", None),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let (sender, can_send) = sender;
    let draft_folder = if form.taslak.is_some() {
        match book.draft_folder(&address).await {
            Ok(Some(folder)) => Some(folder),
            Ok(None) => return send_result(&headers, &address, "taslak_hedef_yok", None),
            Err(_) => return send_result(&headers, &address, "kaldi", None),
        }
    } else {
        if !can_send { return send_result(&headers, &address, "salt_alim", None); }
        None
    };
    let edited_draft = form.kaynak.as_ref().filter(|source| source.is_draft());
    let mut thread = (String::new(), String::new());
    if let Some(source) = edited_draft {
        if source.check_draft(&book).await.is_err() {
            return send_result(&headers, &address, "kaynak_yok", None);
        }
        let Ok(mail) = setup.mailbox().await else { return StatusCode::SERVICE_UNAVAILABLE.into_response(); };
        let Ok(letter) = source.open(&mail).await else { return send_result(&headers, &address, "kaynak_yok", None); };
        if letter.body_state() != Some(BodyState::Content) {
            return send_result(&headers, &address, "kaynak_govde_yok", None);
        }
        let Ok(saved) = source.headers(&book).await else {
            return send_result(&headers, &address, "kaynak_yok", None);
        };
        thread = (crate::mime::header_value(&saved, "in-reply-to"), crate::mime::header_value(&saved, "references"));
    } else if reply {
        let Ok(mail) = setup.mailbox().await else { return StatusCode::SERVICE_UNAVAILABLE.into_response(); };
        let (folder, validity, uid) = form.kaynak.as_ref().map_or(
            (form.yanit_klasor.as_deref().unwrap_or("INBOX"), form.yanit_gecerlilik, form.yanit.unwrap_or_default()),
            |source| (source.klasor.as_str(), Some(source.gecerlilik), source.mektup),
        );
        let Ok((id, mut references)) = mail.reply_thread(&address, folder, validity, uid).await else {
            return send_result(&headers, &address, "kaynak_yok", None);
        };
        if !id.is_empty() && !references.split_whitespace().any(|value| value == id) {
            if !references.is_empty() { references.push(' '); }
            references.push_str(&id);
        }
        thread = (id, references);
    }
    if !form.kaynak_ek.is_empty() {
        if let Err(error) = source_uploads(setup, &book, &mut form).await {
            return send_result(&headers, &address, if matches!(error, PartError::TooLarge) { "ek_buyuk" } else { "kaynak_ek_yok" }, None);
        }
    }
    let copy = form.kopya.trim();
    let hidden = form.gizli.trim();
    if draft_folder.is_none() && ((form.govde.trim().is_empty() && form.ekler.is_empty())
        || crate::outbound::recipients(&format!("To: {}\r\nCc: {copy}\r\nBcc: {hidden}\r\n\r\n", form.kime.trim())).is_empty()) {
        return send_result(&headers, &address, "bos", None);
    }
    let subject = form.konu.trim();
    let mut header = format!("From: {sender}\r\nTo: {}\r\nCc: {copy}\r\nBcc: {hidden}\r\nSubject: {subject}\r\nMIME-Version: 1.0\r\n", form.kime.trim());
    for (name, value) in [("In-Reply-To", &thread.0), ("References", &thread.1)] {
        let ids = value.split_whitespace().filter(|id| id.starts_with('<') && id.ends_with('>') && !id.contains('\0'))
            .collect::<Vec<_>>();
        if !ids.is_empty() { header.push_str(&format!("{name}: {}\r\n", ids.join("\r\n "))); }
    }
    if form.bildirim { header.push_str(&format!("Disposition-Notification-To: {sender}\r\n")); }
    if draft_folder.is_some() {
        let mode = if form.govde_html.is_some() { "html" } else { "duz" };
        header.push_str(&format!("X-PluriMail-Format: {mode}\r\n"));
    }
    let SendForm { govde, govde_html, ekler, kaynak, .. } = form;
    let raw = match tokio::task::spawn_blocking(move || build_message(header, &govde, govde_html.as_deref(), ekler)).await {
        Ok(Ok(raw)) => raw,
        _ => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    let edited_draft = kaynak.as_ref().filter(|source| source.is_draft());
    if let Some(folder) = draft_folder {
        let Ok(Some(imap)) = book.imap_login(&address).await else { return send_result(&headers, &address, "kaldi", None); };
        if crate::session::append_draft(&imap, &folder, &raw).await.is_err() {
            return send_result(&headers, &address, "kaldi", None);
        }
        retire_draft(setup, edited_draft).await;
        crate::schedule::request_sync(&address);
        return send_result(&headers, &address, "taslak", None);
    }
    let root = std::path::PathBuf::from(setup.root()).join("outbox");
    let Ok(pool) = setup.pool().await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response(); };
    let Ok(queue) = crate::outbound::Queue::from_pool(pool.clone(), &root) else { return StatusCode::INTERNAL_SERVER_ERROR.into_response(); };
    let identity = (sender != address).then_some(sender.as_str());
    let Ok(id) = queue.enqueue_from(&address, identity, &raw).await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response(); };
    let sent_setup = Arc::clone(setup);
    let sent_queue = queue.clone();
    let sent_id = id.clone();
    let job = tokio::spawn(async move {
        if let Err(error) = sent_queue.process(&sent_id, &sent_setup).await {
            tracing::debug!("gönderim işi: {error}");
        }
    });
    let wait = Duration::from_secs(limits.send_secs).saturating_add(crate::engine::wait()).min(Duration::from_secs(120));
    let _ = tokio::time::timeout(wait, job).await;
    let status = queue.status(&id).await;
    let result = status.as_deref().map_or("sirada", send_status);
    if matches!(result, "gitti" | "kopyasiz" | "kopya_inceleme") { retire_draft(setup, edited_draft).await; }
    send_result(&headers, &address, result, Some(&id))
}

async fn retire_draft(setup: &crate::setup::Setup, source: Option<&ComposeSource>) {
    let Some(source) = source else { return; };
    let Ok(mail) = setup.mailbox().await else { return; };
    if mail.drop_locally(&source.hesap, &source.klasor, source.gecerlilik, &[source.mektup], Some(false), None).await.is_ok() {
        crate::schedule::request_sync(&source.hesap);
    }
}

async fn show_images(State(gate): State<Gate>, headers: axum::http::HeaderMap, body: axum::body::Body) -> impl IntoResponse {
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let Ok(bytes) = axum::body::to_bytes(body, 64 * 1024).await else { return StatusCode::BAD_REQUEST.into_response(); };
    let Ok(form) = form_from::<ImageForm>(&bytes) else { return StatusCode::BAD_REQUEST.into_response(); };
    let Some(setup) = gate.setup.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
    let Ok(mail) = setup.mailbox().await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response(); };
    let folder = form.klasor.as_deref().unwrap_or("INBOX");
    if mail.allow_images_in(&form.hesap, folder, form.gecerlilik, form.mektup).await.is_err() {
        return StatusCode::NOT_FOUND.into_response();
    }
    let account_scope = (form.gorunum.as_deref() != Some("tum-gelen")).then_some(form.hesap.as_str());
    let Ok(view_folder_id) = id_field(form.gorunum_klasor_id, form.view_folder_id) else { return StatusCode::BAD_REQUEST.into_response(); };
    let selected_folder = match account_scope {
        Some(account) => {
            let Ok(book) = setup.book().await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response(); };
            match book.select_local_folder(account, view_folder_id, form.gorunum_klasor.as_deref().map(str::trim).filter(|value| !value.is_empty())).await {
                Ok(folder) => Some(folder),
                Err(FolderSelectionError::Database) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
                Err(FolderSelectionError::Missing) => return StatusCode::NOT_FOUND.into_response(),
                Err(FolderSelectionError::Conflict) => return StatusCode::BAD_REQUEST.into_response(),
            }
        }
        None => None,
    };
    let scope = ListScope { account: account_scope, folder: selected_folder };
    let query = AccountQuery { ara: form.ara, sirala: form.sirala, sayfa: form.sayfa, suz: form.suz, ..AccountQuery::default() };
    let options = ListOptions::new(&query);
    let Ok(uid) = u32::try_from(form.mektup) else { return StatusCode::BAD_REQUEST.into_response(); };
    let validity = match form.gecerlilik {
        Some(validity) => Some(validity),
        None => mail.validity_of(&form.hesap, folder, form.mektup).await.ok(),
    };
    let location = LetterSource { account: &form.hesap, folder, local_id: None, uid, validity, remote: true }.address(&scope, options, options.page);
    (StatusCode::SEE_OTHER, [(axum::http::header::LOCATION, location)]).into_response()
}

async fn mark_letter(State(gate): State<Gate>, headers: axum::http::HeaderMap, body: axum::body::Body) -> impl IntoResponse {
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let Ok(bytes) = axum::body::to_bytes(body, 64 * 1024).await else { return StatusCode::BAD_REQUEST.into_response(); };
    let Ok(form) = form_from::<FlagForm>(&bytes) else { return StatusCode::BAD_REQUEST.into_response(); };
    let Some(setup) = gate.setup.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
    let (flag, add) = match form.bayrak.as_str() {
        "okundu" => ("seen", true),
        "okunmadi" => ("seen", false),
        "yildiz" => ("flagged", true),
        "yildiz-kaldir" => ("flagged", false),
        _ => return StatusCode::BAD_REQUEST.into_response(),
    };
    let account = form.hesap.trim();
    let folder = form.klasor.as_str();
    if let Err(status) = letter_source(account, folder, form.gecerlilik) { return status.into_response(); }
    if !imap_number(form.mektup) { return StatusCode::BAD_REQUEST.into_response(); }
    let Ok(mail) = setup.mailbox().await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response(); };
    let flags = match mail.flag_locally(account, folder, form.gecerlilik, form.mektup, flag, add).await {
        Ok(flags) => flags,
        Err(error) => return edit_status(error).into_response(),
    };
    crate::schedule::poke(account);
    Json(edited_letter(form.mektup, flags, folder)).into_response()
}

async fn mark_selection(State(gate): State<Gate>, headers: axum::http::HeaderMap, Json(mut form): Json<SelectionReadForm>) -> impl IntoResponse {
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    if form.iletiler.is_empty() || form.iletiler.len() > 50 { return StatusCode::BAD_REQUEST.into_response(); }
    for letter in &form.iletiler {
        if let Err(status) = letter_source(&letter.account, &letter.folder, letter.validity) { return status.into_response(); }
        if !imap_number(letter.uid) { return StatusCode::BAD_REQUEST.into_response(); }
    }
    form.iletiler.sort_unstable();
    form.iletiler.dedup();
    change_read(&gate, crate::mailbox::ReadScope::Selected(&form.iletiler), form.okundu, None, form.acik.as_ref()).await
}

async fn mark_folder(State(gate): State<Gate>, headers: axum::http::HeaderMap, Json(form): Json<FolderReadForm>) -> impl IntoResponse {
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let account = form.hesap.as_deref().map(str::trim).filter(|value| !value.is_empty());
    let name = form.klasor.as_deref().map(str::trim).filter(|value| !value.is_empty() && !value.contains(['\r', '\n', '\0']));
    let Ok(folder_id) = id_field(form.klasor_id, form.folder_id) else { return StatusCode::BAD_REQUEST.into_response(); };
    let scope = match (account, form.gorunum.as_deref()) {
        (None, Some("tum-gelen")) if name.is_none() && folder_id.is_none() => crate::mailbox::ReadScope::Inboxes,
        (Some(account), None) => {
            let Some(setup) = gate.setup.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
            let Ok(book) = setup.book().await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response(); };
            match book.select_local_folder(account, folder_id, name).await {
                Ok(folder) => crate::mailbox::ReadScope::Folder { account, local_id: folder.id },
                Err(FolderSelectionError::Database) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
                Err(FolderSelectionError::Missing) => return StatusCode::NOT_FOUND.into_response(),
                Err(FolderSelectionError::Conflict) => return StatusCode::BAD_REQUEST.into_response(),
            }
        }
        _ => return StatusCode::BAD_REQUEST.into_response(),
    };
    change_read(&gate, scope, form.okundu, form.onay.as_deref(), form.acik.as_ref()).await
}

async fn change_read(
    gate: &Gate, scope: crate::mailbox::ReadScope<'_>, read: bool, confirmed: Option<&str>, open: Option<&crate::mailbox::ReadLetter>,
) -> axum::response::Response {
    let Some(setup) = gate.setup.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
    let Ok(mail) = setup.mailbox().await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response(); };
    match mail.read_locally(scope, read, confirmed, open).await {
        Ok(result) => {
            for account in result.accounts { crate::schedule::poke(&account); }
            Json(serde_json::json!({"sayi": result.count, "onay": result.snapshot, "acik_dahil": result.includes_open})).into_response()
        }
        Err(error) => edit_status(error).into_response(),
    }
}

fn imap_number(value: i64) -> bool {
    (1..=i64::from(u32::MAX)).contains(&value)
}

fn letter_source(account: &str, folder: &str, validity: i64) -> Result<(), StatusCode> {
    if validity < 0 { return Err(StatusCode::CONFLICT); }
    if account.is_empty() || folder.is_empty() || folder.contains(['\r', '\n', '\0']) || !imap_number(validity) {
        return Err(StatusCode::BAD_REQUEST);
    }
    Ok(())
}

fn edited_letter(uid: i64, flags: String, folder: &str) -> serde_json::Value {
    serde_json::json!({"uid": uid.to_string(), "bayrak": flags, "klasor": folder})
}

fn edit_status(error: crate::mailbox::LocalEditError) -> StatusCode {
    use crate::mailbox::LocalEditError;
    match error {
        LocalEditError::Missing => StatusCode::NOT_FOUND,
        LocalEditError::Conflict => StatusCode::CONFLICT,
        LocalEditError::Database => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

async fn move_letter(State(gate): State<Gate>, headers: axum::http::HeaderMap, body: axum::body::Body) -> impl IntoResponse {
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let Ok(bytes) = axum::body::to_bytes(body, 64 * 1024).await else { return StatusCode::BAD_REQUEST.into_response(); };
    let Ok(form) = form_from::<MoveForm>(&bytes) else { return StatusCode::BAD_REQUEST.into_response(); };
    let account = form.hesap.trim();
    let folder = form.klasor.as_str();
    let target = form.hedef.as_deref().unwrap_or("").trim();
    let Ok(target_id) = id_field(form.hedef_id, form.target_id) else { return StatusCode::BAD_REQUEST.into_response(); };
    if let Err(status) = letter_source(account, folder, form.gecerlilik) { return status.into_response(); }
    if !imap_number(form.mektup) || target.contains(['\r', '\n', '\0']) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    if target_id.is_some() && (!target.is_empty() || !matches!(form.hedef_turu.as_deref(), None | Some("yerel"))) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    if target_id.is_none() && target.is_empty() { return StatusCode::BAD_REQUEST.into_response(); }
    let Some(setup) = gate.setup.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
    let Ok(book) = setup.book().await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response(); };
    let resolved = match form.hedef_turu.as_deref() {
        Some(role @ ("arsiv" | "gereksiz")) => {
            let role = if role == "arsiv" { "archive" } else { "spam" };
            book.role_path(account, role).await
                .map(|path| path.filter(|mapped| mapped == target))
        }
        Some("yerel") => match target_id {
            Some(folder_id) => book.local_path_id(account, folder_id).await,
            None => book.local_path(account, target).await,
        },
        None => match target_id {
            Some(folder_id) => book.local_path_id(account, folder_id).await,
            None => match book.local_path(account, target).await {
                Ok(Some(path)) => Ok(Some(path)),
                Ok(None) => book.server_available(account, target).await.map(|available| available.then(|| target.to_string())),
                Err(error) => Err(error),
            },
        },
        _ => return StatusCode::BAD_REQUEST.into_response(),
    };
    let resolved = match resolved {
        Ok(Some(path)) => path,
        Ok(None) => {
            let language = gate_language(&gate, &headers).language();
            return localized(language, (StatusCode::CONFLICT, language.ui("ui-map-move-target")));
        }
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    let target = resolved.as_str();
    if target == folder || (folder.eq_ignore_ascii_case("INBOX") && target.eq_ignore_ascii_case("INBOX")) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let Ok(mail) = setup.mailbox().await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response(); };
    let moves = if form.onay.is_some() { crate::schedule::watch_moves(account) } else { None };
    let flags = match mail.relocate_locally(account, folder, form.gecerlilik, &[form.mektup], Some(target)).await {
        Ok(flags) => flags.into_iter().next().unwrap_or_default(),
        Err(error) => return edit_status(error).into_response(),
    };
    crate::schedule::poke(account);
    let status = if let Some(moves) = moves {
        match crate::schedule::wait_for_move(moves, folder, form.gecerlilik, form.mektup, target).await {
            Some(true) => StatusCode::OK,
            Some(false) => StatusCode::BAD_GATEWAY,
            None => StatusCode::ACCEPTED,
        }
    } else if form.onay.is_some() {
        StatusCode::ACCEPTED
    } else {
        StatusCode::OK
    };
    (status, Json(edited_letter(form.mektup, flags, target))).into_response()
}

async fn add_local_folder(State(gate): State<Gate>, headers: axum::http::HeaderMap, body: axum::body::Body) -> impl IntoResponse {
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let Ok(bytes) = axum::body::to_bytes(body, 64 * 1024).await else { return StatusCode::BAD_REQUEST.into_response(); };
    let Ok(form) = form_from::<FolderForm>(&bytes) else { return StatusCode::BAD_REQUEST.into_response(); };
    let ad = form.ad.trim();
    if form.hesap.trim().is_empty() || ad.is_empty() || ad.contains(['\r', '\n', '\0']) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let Some(setup) = gate.setup.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
    let Ok(book) = setup.book().await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response(); };
    let address = form.hesap.trim();
    let result = book.create_local_folder(address, ad).await.map(|_| "yerel");
    folder_result(&gate, &headers, form.ayar.is_some(), address, result).await
}

async fn delete_local_folder(State(gate): State<Gate>, headers: axum::http::HeaderMap, Form(form): Form<DeleteLocalFolderForm>) -> impl IntoResponse {
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let address = form.hesap.trim();
    if address.is_empty() || form.klasor <= 0 { return StatusCode::BAD_REQUEST.into_response(); }
    let Some(setup) = gate.setup.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
    let Ok(book) = setup.book().await else { return StatusCode::SERVICE_UNAVAILABLE.into_response(); };
    let result = book.delete_local_folder(address, form.klasor).await.map(|_| "yerel-silindi");
    folder_result(&gate, &headers, form.ayar.is_some(), address, result).await
}

async fn map_folder(State(gate): State<Gate>, headers: axum::http::HeaderMap, body: axum::body::Body) -> impl IntoResponse {
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let Ok(bytes) = axum::body::to_bytes(body, 64 * 1024).await else { return StatusCode::BAD_REQUEST.into_response(); };
    let Ok(form) = form_from::<FolderMapForm>(&bytes) else { return StatusCode::BAD_REQUEST.into_response(); };
    if form.hesap.trim().is_empty() || form.sunucu.trim().is_empty() || form.yerel.trim().is_empty()
        || form.sunucu.contains(['\r', '\n', '\0']) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let Some(setup) = gate.setup.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
    let Ok(book) = setup.book().await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response(); };
    let address = form.hesap.trim();
    let expected = if form.ayar.is_some() { Some(form.onceki.as_deref().unwrap_or_default()) } else { form.onceki.as_deref() };
    let result = book.change_folder(address, &form.sunucu, form.yerel.trim(), expected).await.map(|_| "baglandi");
    if result.is_ok() { crate::schedule::request_sync(address); }
    folder_result(&gate, &headers, form.ayar.is_some(), address, result).await
}

async fn save_folder_links(State(gate): State<Gate>, headers: axum::http::HeaderMap, body: axum::body::Body) -> impl IntoResponse {
    let context = gate_language(&gate, &headers);
    let language = context.language();
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let Ok(bytes) = axum::body::to_bytes(body, 1024 * 1024).await else { return StatusCode::PAYLOAD_TOO_LARGE.into_response(); };
    let Ok(form) = form_from::<FolderBatchForm>(&bytes) else { return StatusCode::BAD_REQUEST.into_response(); };
    let address = form.hesap.trim();
    let count = form.sunucu.len();
    if address.is_empty() || form.onceki.len() != count || form.yerel.len() != count || form.yeni.len() != count {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let selections = form.sunucu.into_iter().zip(form.onceki).zip(form.yerel).zip(form.yeni)
        .map(|(((path, previous), target), new_name)| crate::accounts::FolderSelection { path, previous, target, new_name })
        .collect::<Vec<_>>();
    let Some(setup) = gate.setup.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
    let Ok(book) = setup.book().await else { return StatusCode::SERVICE_UNAVAILABLE.into_response(); };
    match book.save_folder_links(address, &selections).await {
        Ok(changed) => {
            if changed { crate::schedule::request_sync(address); }
            if wants_json(&headers) { return Json(serde_json::json!({"sonuc": "baglandi"})).into_response(); }
            let location = if form.ilk.is_some() {
                format!("/?hesap={}&sonuc=klasorler-baglandi", query_value(address))
            } else {
                format!("{}&sonuc=baglandi", folder_settings_url(address))
            };
            (StatusCode::SEE_OTHER, [(axum::http::header::LOCATION, location)]).into_response()
        }
        Err(error) if wants_json(&headers) => folder_error_json(language, error),
        Err(error) => match render_folder_settings(&gate, context, Some(address), &templates::folder_message(language, &error), true, form.ilk.is_some(), &selections).await {
            Ok(page) => (StatusCode::CONFLICT, page).into_response(),
            Err(status) => status.into_response(),
        },
    }
}

async fn unmap_folder(State(gate): State<Gate>, headers: axum::http::HeaderMap, body: axum::body::Body) -> impl IntoResponse {
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let Ok(bytes) = axum::body::to_bytes(body, 64 * 1024).await else { return StatusCode::BAD_REQUEST.into_response(); };
    let Ok(form) = form_from::<FolderUnmapForm>(&bytes) else { return StatusCode::BAD_REQUEST.into_response(); };
    if form.hesap.trim().is_empty() || form.sunucu.trim().is_empty() {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let Some(setup) = gate.setup.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
    let Ok(book) = setup.book().await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response(); };
    let address = form.hesap.trim();
    let result = book.remove_folder_link(address, &form.sunucu, form.yerel.as_deref()).await.map(|_| "kaldirildi");
    folder_result(&gate, &headers, form.ayar.is_some(), address, result).await
}

async fn refresh_folders(State(gate): State<Gate>, headers: axum::http::HeaderMap, Form(form): Form<FolderRefreshForm>) -> impl IntoResponse {
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let Some(setup) = gate.setup.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
    let Ok(book) = setup.book().await else { return StatusCode::SERVICE_UNAVAILABLE.into_response(); };
    let address = form.hesap.trim();
    let result = book.refresh_folders(address).await.map(|_| "yenilendi");
    if result.is_ok() { crate::schedule::request_sync(address); }
    folder_result(&gate, &headers, form.ayar.is_some(), address, result).await
}

async fn export_letter(State(gate): State<Gate>, headers: axum::http::HeaderMap, Query(form): Query<ExportQuery>) -> impl IntoResponse {
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let Some(setup) = gate.setup.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
    let Ok(mail) = setup.mailbox().await else { return StatusCode::NOT_FOUND.into_response(); };
    let stored = if let Some(validity) = form.gecerlilik {
        mail.open_letter_at(&form.hesap, &form.klasor, form.mektup, Some(validity)).await.ok().flatten()
            .and_then(|letter| (letter.body_state() == Some(BodyState::Content)).then_some(letter.body))
    } else {
        mail.visible_body(&form.hesap, &form.klasor, form.mektup).await.ok().flatten()
            .and_then(|(body, state)| (BodyState::resolve(state, &body) == Some(BodyState::Content)).then_some(body))
    };
    let Some(text) = stored.filter(|text| !text.is_empty()) else { return StatusCode::NOT_FOUND.into_response(); };
    let kind = if text.contains("Content-Type:") { "message/rfc822" } else { "text/html" };
    ([(axum::http::header::CONTENT_TYPE, kind.to_string()), (axum::http::header::CONTENT_DISPOSITION, format!("attachment; filename=\"{}.html\"", form.mektup))], text).into_response()
}

async fn drop_letter(State(gate): State<Gate>, headers: axum::http::HeaderMap, body: axum::body::Body) -> impl IntoResponse {
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let Ok(bytes) = axum::body::to_bytes(body, 64 * 1024).await else { return StatusCode::BAD_REQUEST.into_response(); };
    let Ok(form) = form_from::<LetterDrop>(&bytes) else { return StatusCode::BAD_REQUEST.into_response(); };
    let account = form.hesap.trim();
    let folder = form.klasor.as_str();
    if let Err(status) = letter_source(account, folder, form.gecerlilik) { return status.into_response(); }
    let mut seen = std::collections::HashSet::new();
    let mut uids = if form.uidler.is_empty() { form.mektup } else { form.uidler };
    uids.retain(|uid| seen.insert(*uid));
    if uids.is_empty() || uids.iter().any(|uid| !imap_number(*uid)) { return StatusCode::BAD_REQUEST.into_response(); }
    let Some(setup) = gate.setup.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
    let permanent = match form.kalici.as_deref() {
        None => None,
        Some("0") => Some(false),
        Some("1") => Some(true),
        _ => return StatusCode::BAD_REQUEST.into_response(),
    };
    let Ok(mail) = setup.mailbox().await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response(); };
    let (trash, flags) = match mail.drop_locally(account, folder, form.gecerlilik, &uids, permanent, form.cop.as_deref()).await {
        Ok(result) => result,
        Err(error) => return edit_status(error).into_response(),
    };
    crate::schedule::poke(account);
    let mut edits = uids.into_iter().zip(flags)
        .map(|(uid, flags)| edited_letter(uid, flags, &trash)).collect::<Vec<_>>();
    let json = if edits.len() == 1 { edits.remove(0) } else { serde_json::Value::Array(edits) };
    Json(json).into_response()
}

async fn trash_folder_letters(State(gate): State<Gate>, headers: axum::http::HeaderMap, Form(form): Form<FolderTrashForm>) -> impl IntoResponse {
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let account = form.hesap.trim();
    let name = form.klasor.as_deref().map(str::trim).filter(|value| !value.is_empty() && !value.contains(['\r', '\n', '\0']));
    let Ok(folder_id) = id_field(form.klasor_id, form.folder_id) else { return StatusCode::BAD_REQUEST.into_response(); };
    if account.is_empty() { return StatusCode::BAD_REQUEST.into_response(); }
    let Some(setup) = gate.setup.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
    let Ok(book) = setup.book().await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response(); };
    let folder = match book.select_local_folder(account, folder_id, name).await {
        Ok(folder) => folder,
        Err(FolderSelectionError::Database) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        Err(FolderSelectionError::Missing) => return StatusCode::NOT_FOUND.into_response(),
        Err(FolderSelectionError::Conflict) => return StatusCode::BAD_REQUEST.into_response(),
    };
    let Ok(mail) = setup.mailbox().await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response(); };
    match mail.trash_folder_locally(account, folder.id, form.onay.as_deref()).await {
        Ok((count, snapshot)) => {
            if form.onay.is_some() && count > 0 { crate::schedule::poke(account); }
            Json(serde_json::json!({"sayi": count, "onay": snapshot})).into_response()
        }
        Err(error) => edit_status(error).into_response(),
    }
}

async fn restore_letter(State(gate): State<Gate>, headers: axum::http::HeaderMap, body: axum::body::Body) -> impl IntoResponse {
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let Ok(bytes) = axum::body::to_bytes(body, 64 * 1024).await else { return StatusCode::BAD_REQUEST.into_response(); };
    let Ok(form) = form_from::<RestoreForm>(&bytes) else { return StatusCode::BAD_REQUEST.into_response(); };
    let address = form.hesap.trim();
    let source = if form.kaynak.is_empty() { form.klasor.as_str() } else { form.kaynak.as_str() };
    if let Err(status) = letter_source(address, source, form.gecerlilik) { return status.into_response(); }
    if !imap_number(form.mektup) { return StatusCode::BAD_REQUEST.into_response(); }
    let Some(setup) = gate.setup.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
    let Ok(mail) = setup.mailbox().await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response(); };
    let Ok(book) = setup.book().await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response(); };
    let Ok(Some(trash_record)) = book.folder_by_role(address, "trash").await else { return StatusCode::CONFLICT.into_response(); };
    let Some(trash) = trash_record.path.clone() else { return StatusCode::CONFLICT.into_response(); };
    if trash != source { return StatusCode::CONFLICT.into_response(); }
    let Ok(origin) = mail.restore_origin(address, source, form.gecerlilik, form.mektup).await else { return StatusCode::SERVICE_UNAVAILABLE.into_response(); };
    let Some(origin) = origin else { return StatusCode::NOT_FOUND.into_response(); };
    let target = if origin.is_empty() {
        let Ok(Some(inbox)) = book.role_path(address, "inbox").await else {
            let language = gate_language(&gate, &headers).language();
            return localized(language, (StatusCode::CONFLICT, language.ui("ui-map-inbox")));
        };
        inbox
    } else { origin };
    if target == source || !matches!(book.server_available(address, &target).await, Ok(true)) {
        let language = gate_language(&gate, &headers).language();
        return localized(language, (StatusCode::CONFLICT, language.ui("ui-restore-target-missing")));
    }
    let login = match book.imap_login(address).await {
        Ok(Some(login)) => login,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let moved = crate::engine::move_with_login(&login, &mail, address, source, form.gecerlilik, form.mektup, &target).await.is_ok();
    let word = if moved { "geri" } else { "kaldi" };
    (StatusCode::SEE_OTHER, [(axum::http::header::LOCATION, format!("/?hesap={}&folder_id={}&sonuc={word}", query_value(address), trash_record.id))]).into_response()
}

async fn empty_trash(State(gate): State<Gate>, headers: axum::http::HeaderMap, body: axum::body::Body) -> impl IntoResponse {
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let Ok(bytes) = axum::body::to_bytes(body, 64 * 1024).await else { return StatusCode::BAD_REQUEST.into_response(); };
    let Ok(form) = form_from::<EmptyTrashForm>(&bytes) else { return StatusCode::BAD_REQUEST.into_response(); };
    let Some(setup) = gate.setup.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
    let Ok(book) = setup.book().await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response(); };
    let Ok(Some(trash_record)) = book.folder_by_role(&form.adres, "trash").await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response(); };
    let Some(cop) = trash_record.path.clone() else { return StatusCode::NOT_FOUND.into_response(); };
    if cop != form.cop { return StatusCode::CONFLICT.into_response(); }
    let Ok(mail) = setup.mailbox().await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response(); };
    let word = if let Ok(Some(login)) = book.imap_login(&form.adres).await
        && crate::engine::empty_folder(&login, &mail, &form.adres, &cop).await.is_ok() { "silindi" } else { "kaldi" };
    (StatusCode::SEE_OTHER, [(axum::http::header::LOCATION, format!("/?hesap={}&folder_id={}&sonuc={word}", query_value(&form.adres), trash_record.id))]).into_response()
}

async fn drop_account(
State(gate): State<Gate>,
headers: axum::http::HeaderMap,
Form(form): Form<FindForm>,
) -> impl IntoResponse {
    let context = gate_language(&gate, &headers);
    let language = context.language();
if !known(&gate, &headers).await {
return StatusCode::UNAUTHORIZED.into_response();
}
let Some(setup) = gate.setup.as_ref() else {
return StatusCode::NOT_FOUND.into_response();
};
let address = form.adres.trim();
let _write = gate.account_writes.lock().await;
if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
let notice = match setup.book().await {
    Ok(book) => {
        crate::schedule::stop_account(address).await;
        match book.remove(address, &setup.root().join("outbox")).await {
            Ok(()) => {
                setup.forget_folder_counts(address);
                setup.imap_issues.clear(address);
                AccountNotice::banner(language.ui("ui-account-removed"), NoticeKind::Info)
            }
            Err(_) => AccountNotice::banner(language.ui("ui-account-remove-failed"), NoticeKind::Error),
        }
    }
    Err(_) => AccountNotice::form(language.ui("ui-account-store-failed"), NoticeKind::Error),
};
accounts_page(&gate, notice, &Filled::default(), &AccountQuery::default(), gate_language(&gate, &headers))
.await
.into_response()
}

async fn add_account(
    State(gate): State<Gate>,
    headers: axum::http::HeaderMap,
    body: axum::body::Body,
) -> impl IntoResponse {
    if !known(&gate, &headers).await {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let Ok(bytes) = axum::body::to_bytes(body, 64 * 1024).await else { return StatusCode::BAD_REQUEST.into_response(); };
    let Ok(form) = form_from::<AccountForm>(&bytes) else { return StatusCode::BAD_REQUEST.into_response(); };
    let address = form.adres.trim();
    let context = gate_language(&gate, &headers);
    let language = context.language();
    let Some(domain) = account_domain(address) else {
        let error = language.ui("ui-email-invalid");
        if wants_json(&headers) {
            return (StatusCode::UNPROCESSABLE_ENTITY, Json(serde_json::json!({"hata": error}))).into_response();
        }
        return accounts_page(&gate, AccountNotice::form(error, NoticeKind::Error), &Filled::default(), &AccountQuery::default(), context).await.into_response();
    };
    if let Some(profile) = crate::accounts::profile(domain) && profile.oauth == Some(Provider::Microsoft) {
        let error = language.ui("ui-microsoft-sign-in-required");
        if wants_json(&headers) { return (StatusCode::UNPROCESSABLE_ENTITY, Json(serde_json::json!({"hata": error}))).into_response(); }
        return oauth_account_notice(&gate, address, Provider::Microsoft, error, context).await;
    }
    let filled = Filled {
        adres: address.to_string(),
        kullanici: form.kullanici.clone(),
        imap: form.imap.clone(),
        imap_port: form.imap_port.to_string(),
        smtp: form.smtp.clone(),
        smtp_port: form.smtp_port.map(|port| port.to_string()).unwrap_or_default(),
        imap_security: form.imap_guvenlik,
        smtp_security: form.smtp_guvenlik,
        smtp_user: form.smtp_kullanici.clone().unwrap_or_default(),
        receive_only: form.salt_alim.as_deref() == Some("1"),
        oauth: crate::accounts::profile(domain).and_then(|profile| profile.oauth),
        open: true,
        ..Filled::default()
    };
    let Some(setup) = gate.setup.as_ref() else {
        return accounts_page(&gate, AccountNotice::form(language.gate_messages().setup_unavailable, NoticeKind::Error), &Filled::default(), &AccountQuery::default(), context).await.into_response();
    };
    let _write = gate.account_writes.lock().await;
    let book = match setup.book().await {
        Ok(book) => book,
        Err(_) => return accounts_page(&gate, AccountNotice::form(language.ui("ui-account-store-failed"), NoticeKind::Error), &Filled::default(), &AccountQuery::default(), context).await.into_response(),
    };
    let first_connection = matches!(book.connection(address).await, Ok(None));
    let configured = form.imap_guvenlik.is_some() || form.smtp_guvenlik.is_some() || form.salt_alim.is_some()
        || form.smtp_kullanici.is_some() || form.smtp_parola.is_some();
    let result = if configured {
        match form.logins(language) {
            Ok((imap, smtp)) => book.add_configured(address, &imap, smtp.as_ref()).await
                .map_err(|error| templates::connection_message(language, error)),
            Err(error) => Err(error),
        }
    } else {
        let Some(port) = form.smtp_port else { return StatusCode::BAD_REQUEST.into_response(); };
        book.add(address, &form.imap, i32::from(form.imap_port), &form.smtp,
            i32::from(port), &form.kullanici, &form.parola).await
            .map_err(|_| language.ui("ui-connect-failed").to_string())
    };
    if let Err(error) = result {
        if configured && wants_json(&headers) {
            return (StatusCode::UNPROCESSABLE_ENTITY, Json(serde_json::json!({"hata": error}))).into_response();
        }
        return accounts_page(&gate, AccountNotice::form(&error, NoticeKind::Error), &filled, &AccountQuery::default(), context).await.into_response();
    }
    let folders_bound = refresh_added_account(setup, &book, address, first_connection).await;
    let folders = (first_connection && !folders_bound).then(|| format!("{}&ilk=1", folder_settings_url(address)));
    if wants_json(&headers) { return Json(serde_json::json!({"sonuc": "hesap eklendi", "ayar": folders})).into_response(); }
    let location = folders.unwrap_or_else(|| format!("/?hesap={}&sonuc=hesap-eklendi", query_value(address)));
    (StatusCode::SEE_OTHER, [(axum::http::header::LOCATION, format!("{location}#"))], "hesap eklendi").into_response()
}

async fn refresh_added_account(setup: &Arc<crate::setup::Setup>, book: &AccountBook, address: &str, first: bool) -> bool {
    let refreshed = tokio::time::timeout(crate::engine::wait(), book.refresh_folders(address)).await;
    let folders_bound = first && matches!(refreshed, Ok(Ok(_))) && book.standard_folders_bound(address).await.unwrap_or(false);
    let setup = Arc::clone(setup);
    crate::schedule::stop_account(address).await;
    let address = address.to_owned();
    tokio::spawn(async move { crate::schedule::start_saved(&setup, &address).await; });
    folders_bound
}

#[derive(Default)]
struct Filled {
    adres: String,
    kullanici: String,
    imap: String,
    imap_port: String,
    smtp: String,
    smtp_port: String,
    imap_security: Option<Security>,
    smtp_security: Option<Security>,
    smtp_user: String,
    receive_only: bool,
    oauth: Option<Provider>,
    open: bool,
}

#[derive(Clone, Copy, Default)]
enum NoticeKind {
    #[default]
    Info,
    Warning,
    Error,
}

impl NoticeKind {
    fn code(self) -> &'static str {
        match self {
            Self::Info => "bilgi",
            Self::Warning => "uyari",
            Self::Error => "hata",
        }
    }
}

#[derive(Default)]
struct AccountNotice<'a> {
    text: &'a str,
    in_form: bool,
    kind: NoticeKind,
}

impl<'a> AccountNotice<'a> {
    fn banner(text: &'a str, kind: NoticeKind) -> Self { Self { text, in_form: false, kind } }
    fn form(text: &'a str, kind: NoticeKind) -> Self { Self { text, in_form: true, kind } }
}

impl Filled {
    fn discovered(address: &str, profile: Option<&crate::accounts::Profile>, servers: Option<crate::accounts::FoundServers>) -> Self {
        let user = profile.map_or(address, |profile| profile.imap_user(address));
        let mut filled = Self {
            adres: address.into(), kullanici: user.into(),
            smtp_user: if user == address { String::new() } else { address.into() },
            oauth: profile.and_then(|profile| profile.oauth), open: true, ..Self::default()
        };
        if let Some(servers) = servers {
            if let Some(imap) = servers.imap {
                filled.imap = imap.host;
                filled.imap_port = imap.port.to_string();
                filled.imap_security = Some(servers.imap_security);
            }
            if let Some(smtp) = servers.smtp {
                filled.smtp = smtp.host;
                filled.smtp_port = smtp.port.to_string();
                filled.smtp_security = Some(servers.smtp_security);
            }
        }
        filled
    }
}

fn security_options(language: Language, selected: Security) -> String {
    [(Security::Tls, "TLS"), (Security::StartTls, "STARTTLS"), (Security::Plain, language.ui("web-no-encryption"))]
        .into_iter().map(|(security, name)| {
            let current = if security == selected { " selected" } else { "" };
            format!("<option value=\"{}\"{current}>{name}</option>", security.name())
        }).collect()
}

struct PageContext {
    book: Option<crate::accounts::AccountBook>,
    mail: Option<crate::mailbox::Box>,
    rows: Vec<(String, String)>,
    current: String,
    default_account: String,
    language: LanguageContext,
}

#[derive(Clone)]
struct ListScope<'a> {
    account: Option<&'a str>,
    folder: Option<crate::accounts::LocalFolder>,
}

impl ListScope<'_> {
    fn folder_id(&self) -> Option<i64> {
        self.folder.as_ref().map(|folder| folder.id)
    }

    fn label(&self, folders: &[crate::accounts::LocalFolder], language: Language) -> String {
        if self.account.is_none() {
            return language.all_inboxes().to_owned();
        }
        let Some(selected) = self.folder.as_ref() else { return language.all_inboxes().to_owned(); };
        let selected = folders.iter().find(|folder| folder.id == selected.id).unwrap_or(selected);
        folder_display(language, selected)
    }
}

#[derive(Clone, Copy)]
struct LetterSource<'a> {
    account: &'a str,
    folder: &'a str,
    local_id: Option<i64>,
    uid: u32,
    validity: Option<i64>,
    remote: bool,
}

impl<'a> LetterSource<'a> {
    fn from_row(row: &'a crate::mailbox::ListedLetter) -> Option<Self> {
        Some(Self { account: &row.account, folder: &row.folder, local_id: None, uid: u32::try_from(row.uid).ok()?, validity: Some(row.validity), remote: true })
    }

    async fn open(self, mail: &crate::mailbox::Box, book: &crate::accounts::AccountBook) -> Result<Option<(String, crate::mailbox::LetterHead)>, String> {
        let path = if self.remote {
            self.folder.to_string()
        } else if let Some(local_id) = self.local_id {
            let Some(path) = book.local_path_id(self.account, local_id).await? else { return Ok(None); };
            path
        } else {
            let Some(path) = book.local_path(self.account, self.folder).await? else { return Ok(None); };
            path
        };
        Ok(mail.open_letter_at(self.account, &path, i64::from(self.uid), self.validity).await?.map(|letter| (path, letter)))
    }

    fn address(self, scope: &ListScope<'_>, options: ListOptions<'_>, page: usize) -> String {
        let mut address = format!("{}&mektup_hesap={}&mektup={}&gecerlilik={}",
            options.address(scope, page),
            query_value(self.account), self.uid, self.validity.unwrap_or_default());
        if self.remote {
            address.push_str(&format!("&mektup_klasor={}", query_value(self.folder)));
        }
        address
    }
}

async fn page_context(gate: &Gate, chosen: Option<&str>, language: LanguageContext) -> Result<PageContext, StatusCode> {
    let (book, mail, rows, default_account) = match gate.setup.as_ref() {
        Some(setup) => {
            let book = setup.book().await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
            let (rows, default_account) = book.sidebar_states().await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
            (Some(book), Some(setup.mailbox().await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?), rows, default_account)
        }
        None => (None, None, Vec::new(), String::new()),
    };
    let current = chosen.filter(|address| rows.iter().any(|row| row.0 == *address))
        .unwrap_or(&default_account).to_string();
    Ok(PageContext { book, mail, rows, current, default_account, language })
}

async fn page_part(gate: &Gate, query: &AccountQuery, part: PagePart, context: LanguageContext) -> Result<axum::response::Html<String>, StatusCode> {
    let language = context.language();
    let page = page_context(gate, query.hesap.as_deref(), context).await?;
    let scope = query.scope(&page).await?;
    let options = ListOptions::new(query);
    match part {
        PagePart::List => part_list(&page, &scope, options, query.selected(&page, &scope)).await,
        PagePart::Letter => {
            let source = query.selected(&page, &scope);
            let reading = render_reading(&page, source, query.mektup.is_some(), true, query.tekrar.is_some(), &scope, options).await?;
            Ok(axum::response::Html(format!("<article data-message-content aria-label=\"{}\">{reading}</article>", escape_attr(language.ui("web-reading")))))
        }
        PagePart::Folders => {
            let FolderNavigation { html: folders, .. } = render_folders(&page, &scope).await?;
            Ok(axum::response::Html(format!("<div class=\"folders\">{folders}</div>")))
        }
    }
}

async fn part_list(page: &PageContext, scope: &ListScope<'_>, options: ListOptions<'_>, source: Option<LetterSource<'_>>) -> Result<axum::response::Html<String>, StatusCode> {
    let rows = if page.rows.is_empty() {
        crate::mailbox::ListedPage { rows: Vec::new(), page: 1, pages: 0 }
    } else {
        let mail = page.mail.as_ref().ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;
        options.load(mail, &scope).await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
    };
    Ok(axum::response::Html(render_list(&rows, page, scope, options, source).await))
}

async fn render_reading(page: &PageContext, source: Option<LetterSource<'_>>, requested: bool, wait: bool, retry: bool, scope: &ListScope<'_>, options: ListOptions<'_>) -> Result<String, StatusCode> {
    let language = page.language.language();
    let (Some(book), Some(mail), Some(source)) = (&page.book, &page.mail, source) else {
        return Ok(if requested { templates::fragment("<p class=\"empty\">{{web-inaccessible-message}}</p>", language) } else { templates::fragment("<p class=\"empty\">{{web-no-selection}}</p>", language) }.into());
    };
    Ok(letter_text(mail, source, book, wait, retry, scope, options, page.language).await)
}

struct FolderNavigation {
    html: String,
    trash: bool,
    label: String,
}

async fn render_folders(page: &PageContext, scope: &ListScope<'_>) -> Result<FolderNavigation, StatusCode> {
    let language = page.language.language();
    let default_label = scope.label(&[], language);
    let (Some(book), Some(mail)) = (&page.book, &page.mail) else {
        return Ok(FolderNavigation { html: String::new(), trash: false, label: default_label });
    };
    let inboxes = async {
        if page.rows.is_empty() || (scope.account.is_some() && page.rows.len() < 2) { return Ok::<_, StatusCode>(String::new()); }
        let count = mail.unread_inboxes().await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        let current = if scope.account.is_none() { " aria-current=\"true\"" } else { "" };
        let badge = unread_badge(count, page.language);
        let label = language.all_inboxes();
        Ok(format!("<ul class=\"all-inboxes\" aria-label=\"{msg_ui_shared_inbox}\"><li><a href=\"/?gorunum=tum-gelen\" data-role=\"inbox\" data-view=\"tum-gelen\"{current} title=\"{}\"><span class=\"folder-name\" dir=\"auto\">{}</span>{badge}</a></li></ul>",
            escape_attr(label), escape(label),
            msg_ui_shared_inbox = escape_attr(language.ui("ui-shared-inbox")),))
    };
    let account = async {
        let Some(account) = scope.account.filter(|account| !account.is_empty()) else {
            return Ok::<_, StatusCode>(FolderNavigation { html: String::new(), trash: false, label: default_label });
        };
        let (local, counts) = tokio::join!(
            book.folder_settings(account), mail.unread_all(account)
        );
        let local = local.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        let counts = counts.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        let selected_id = scope.folder_id();
        let trash = local.iter().any(|folder| Some(folder.id) == selected_id
            && folder.role.as_deref() == Some("trash") && folder.path.is_some());
        let folders = saved_folders(account, &local, selected_id, &counts, page.language);
        let html = format!("<div class=\"folder-group\"><h2 class=\"nav-heading\" id=\"folders-heading\">{msg_web_folders}</h2><ul class=\"folder-list\" aria-labelledby=\"folders-heading\">{folders}</ul></div>", msg_web_folders = escape_attr(language.ui("web-folders")),);
        Ok(FolderNavigation { html, trash, label: scope.label(&local, language) })
    };
    let (mut html, account) = tokio::try_join!(inboxes, account)?;
    html.push_str(&account.html);
    Ok(FolderNavigation { html, ..account })
}

async fn empty_list(letters: String, page: &PageContext, scope: &ListScope<'_>, options: ListOptions<'_>) -> String {
    let language = page.language.language();
    if !letters.is_empty() { return letters; }
    if page.rows.is_empty() {
        return templates::fragment("<li class=\"empty\"><p>{{ui-empty-accounts}}</p><button class=\"button primary\" type=\"button\" data-add-account>{{ui-add-account}}</button></li>", language).into();
    }
    let message = if options.search.is_some() {
        language.ui("ui-no-search-results")
    } else if !options.filter.is_empty() {
        language.ui("ui-no-filter-results")
    } else if scope.account.is_none() {
        language.ui("ui-empty-inboxes")
    } else {
        if let (Some(book), Some(account), Some(folder_id)) = (&page.book, scope.account, scope.folder_id())
            && matches!(book.local_path_id(account, folder_id).await, Ok(None))
        {
            return templates::fragment("<li class=\"empty\">{{ui-unmapped-folder}}</li>", language).into();
        }
        language.ui("ui-empty-folder")
    };
    format!("<li class=\"empty\">{message}</li>")
}

async fn accounts_page(gate: &Gate, notice: AccountNotice<'_>, filled: &Filled, query: &AccountQuery, context: LanguageContext) -> Result<axum::response::Html<String>, StatusCode> {
    let language = context.language();
    let page = page_context(gate, query.hesap.as_deref(), context).await?;
    let scope = query.scope(&page).await?;
    let options = ListOptions::new(query);
    let chosen = scope.account.unwrap_or_default();
    let accounts = page.rows
        .iter()
        .map(|(address, status)| {
            let mark = if address == chosen { "true" } else { "false" };
            format!(
                "<li><a href=\"/?hesap={}\" aria-current=\"{mark}\" title=\"{}\"><i class=\"dot\" data-status=\"{}\" aria-hidden=\"true\"></i><span><strong><bdi>{}</bdi></strong><small>{}</small></span></a></li>",
                query_value(address), escape_attr(address), escape_attr(status), escape(address), account_status(language, status)
            )
        })
        .collect::<String>();
    let list = async {
        match page.mail.as_ref().filter(|_| !page.rows.is_empty()) {
            Some(mail) => options.load(mail, &scope).await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE),
            None => Ok(crate::mailbox::ListedPage { rows: Vec::new(), page: 1, pages: 0 }),
        }
    };
    let senders = async {
        match &page.book {
            Some(book) if !page.rows.is_empty() => book.senders(None).await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE),
            _ => Ok(Vec::new()),
        }
    };
    let (listed, FolderNavigation { html: folders, trash, label }, senders) = tokio::try_join!(list, render_folders(&page, &scope), senders)?;
    let sender_options = senders.iter().map(|sender| format!(
        "<option data-account=\"{}\" data-address=\"{}\" data-can-send=\"{}\"></option>",
        escape_attr(&sender.hesap), escape_attr(&sender.adres), sender.gonderebilir,
    )).collect::<String>();
    let source = if query.mektup.is_some() {
        query.selected(&page, &scope)
    } else {
        listed.rows.first().filter(|_| options.search.is_none()).and_then(LetterSource::from_row)
    };
    let letters = render_list(&listed, &page, &scope, options, source).await;
    let reading = render_reading(&page, source, query.mektup.is_some(), false, false, &scope, options).await?;
    let account_notice = if notice.in_form { notice.text } else { "" };
    let account_error = notice.in_form && matches!(notice.kind, NoticeKind::Error);
    let password_help = match filled.oauth {
        Some(Provider::Google) => templates::fragment(r#"<p>{{ui-google-app-password-help}} <a href="https://myaccount.google.com/apppasswords" target="_blank" rel="noopener noreferrer">{{ui-google-app-password}}</a></p>"#, language),
        Some(Provider::Yandex) => templates::fragment(r#"<p>{{ui-yandex-app-password-help}} <a href="https://www.yandex.com/support/yandex-360/customers/mail/en/mail-clients/others" target="_blank" rel="noopener noreferrer">{{ui-yandex-imap-help}}</a> · <a href="https://id.yandex.com/security/app-passwords" target="_blank" rel="noopener noreferrer">{{ui-create-mail-app-password}}</a></p>"#, language),
        _ => String::new(),
    };
    let setup_help = filled.oauth
        .filter(|provider| gate.oauth_app(*provider).is_err())
        .map(|provider| {
            let text = language.ui("ui-provider-settings-link");
            format!(r#"<p><a href="/ayar/saglayicilar?saglayici={}">{text}</a></p>"#, provider.key())
        })
        .unwrap_or_default();
    let help = if password_help.is_empty() && setup_help.is_empty() { String::new() }
        else { format!(r#"<div id="account-help">{setup_help}{password_help}</div>"#) };
    let oauth = filled.oauth.map(|provider| format!(r#"<form class="account-form" method="post" action="/oauth/baslat" id="oauth-hesap">
        <input type="hidden" name="adres" value="{}"><input type="hidden" name="saglayici" value="{}">
        <label class="receive-only"><input type="checkbox" name="salt_alim" value="1">{msg_web_receive_only}</label>
        <div class="dialog-tools"><button class="button primary" type="submit">{}</button>
        <button class="button" type="button" data-close>{msg_web_cancel}</button></div></form>"#,
        escape_attr(&filled.adres), provider.key(), escape(&language.ui_with("ui-oauth-connect", &[("provider", provider.name())])), msg_web_receive_only = escape_attr(language.ui("web-receive-only")), msg_web_cancel = escape_attr(language.ui("web-cancel")),)).unwrap_or_default();
    let show_servers = account_error || !filled.adres.trim().is_empty() && (filled.imap.is_empty() || filled.smtp.is_empty() && !filled.receive_only);
    let imap_security = filled.imap_security.unwrap_or(if filled.imap_port == "143" { Security::StartTls } else { Security::Tls });
    let smtp_security = filled.smtp_security.unwrap_or(if filled.smtp_port == "465" { Security::Tls } else { Security::StartTls });
    let heading = if options.search.is_some() { language.ui("web-search-results") } else { label.as_str() };
    let pack = serde_json::json!({"hesaplar": page.rows.iter().map(|(address, status)| serde_json::json!({"adres": address, "durum": status})).collect::<Vec<_>>(), "acik": source.map(|source| source.uid.to_string()).unwrap_or_default()});
    let template = include_str!("account.html")
        .replace("value=\"kimden\"", &format!("value=\"kimden\"{}", if options.order == "kimden" { " selected" } else { "" }))
        .replace("value=\"konu\"", &format!("value=\"konu\"{}", if options.order == "konu" { " selected" } else { "" }));
    let html = templates::document(&template, context, &[
        ("mailbox-json", &pack.to_string().replace('<', "\\u003c")),
        ("account-delete-warning", &escape(&language.ui_with("web-remove-account-confirm", &[("account", chosen)]))),
        ("notice-priority", notice.kind.code()),
        ("accounts", &accounts),
        ("sign-out", if gate.is_desktop() { language.ui("ui-desktop-sign-out") } else { language.ui("ui-sign-out") }),
        ("account-order-hidden", if page.rows.len() > 1 { "" } else { " hidden" }),
        ("default-account", &escape_attr(&page.default_account)),
        ("sending-addresses", &sender_options),
        ("folders", &folders),
        ("messages", &letters),
        ("reading", &reading),
        ("notice", &escape(if notice.in_form { "" } else { notice.text })),
        ("account-note", &escape(account_notice)),
        ("account-note-class", if account_error { "error" } else { "" }),
        ("account-help", &help),
        ("account-open", if filled.open || account_error { " data-open" } else { "" }),
        ("oauth-account", &oauth),
        ("password-form-hidden", if filled.oauth == Some(Provider::Microsoft) { " hidden" } else { "" }),
        ("server-open", if show_servers { " open" } else { "" }),
        ("address", &escape_attr(&filled.adres)),
        ("imap-user", &escape_attr(&filled.kullanici)),
        ("imap-server", &escape_attr(&filled.imap)),
        ("imap-port", if filled.imap_port.is_empty() { "993" } else { &filled.imap_port }),
        ("imap-security", &security_options(language, imap_security)),
        ("smtp-server", &escape_attr(&filled.smtp)),
        ("smtp-port", if filled.smtp_port.is_empty() { "587" } else { &filled.smtp_port }),
        ("smtp-security", &security_options(language, smtp_security)),
        ("smtp-user", &escape_attr(&filled.smtp_user)),
        ("receive-only-checked", if filled.receive_only { " checked" } else { "" }),
        ("smtp-attrs", if filled.receive_only { " disabled hidden" } else { "" }),
        ("selected", &escape(chosen)),
        ("selected-folder-id", &scope.folder_id().map(|id| id.to_string()).unwrap_or_default()),
        ("folder-id-disabled", if scope.account.is_none() { " disabled" } else { "" }),
        ("mailbox-heading", &escape(heading)),
        ("trash-hidden", if trash { "" } else { " hidden" }),
        ("search", &escape(options.search.unwrap_or(""))),
        ("filter-all", if matches!(options.filter, "okunmamis" | "yildiz") { "" } else { " checked" }),
        ("filter-unread", if options.filter == "okunmamis" { " checked" } else { "" }),
        ("filter-starred", if options.filter == "yildiz" { " checked" } else { "" }),
    ]);
    Ok(axum::response::Html(html))
}

fn account_status<'a>(language: Language, status: &'a str) -> &'a str {
    match status {
        "bagli" => language.ui("ui-account-connected"),
        "salt_alim" => language.ui("ui-account-receive-only"),
        "kopuk" => language.ui("ui-account-disconnected"),
        "hatali" => language.ui("ui-account-connection-problem"),
        "doluyor" => language.ui("ui-account-syncing"),
        _ => status,
    }
}

fn query_value(value: &str) -> String {
    let mut encoded = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"@-_.~".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            use std::fmt::Write;
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

async fn letter_text(
    mail: &crate::mailbox::Box,
    source: LetterSource<'_>,
    book: &crate::accounts::AccountBook,
    wait_for_body: bool,
    retry: bool,
    scope: &ListScope<'_>,
    options: ListOptions<'_>,
    context: LanguageContext,
) -> String {
    let language = context.language();
    let messages = language.body_messages();
    let chosen = source.account;
    let uid = source.uid;
    let Ok(Some((path, mut letter))) = source.open(mail, book).await else {
        return if source.validity.is_some() { templates::fragment("<p class=\"empty\">{{web-inaccessible-message}}</p>", language).into() }
            else { format!("<p class=\"empty\" lang=\"{}\">{}</p>", language.code(), escape(messages.unavailable)) };
    };
    let should_fetch = (wait_for_body && letter.body.is_empty())
        || (retry && letter.body_state().is_some_and(BodyState::is_warning));
    if should_fetch && letter.validity > 0
        && let Some(new) = fetch_letter(mail, chosen, &path, letter.validity, uid).await
    {
        letter = new;
    }
    let load_images = letter.load_images;
    let validity = letter.validity;
    let text = (!letter.body.is_empty()).then_some(letter.body.as_str());
    let warning = letter.body_state().is_some_and(BodyState::is_warning);
    let display = reading_parts(&letter, language, chosen, &path, uid);
    let images_hidden = !load_images && display.body.contains("src=\"\"");
    let banner = if images_hidden {
        let view = options.image_fields(scope);
        format!("<div class=\"image-strip\"><p>{msg_ui_remote_images_hidden}</p><form method=\"post\" action=\"/resim\"><input type=\"hidden\" name=\"hesap\" value=\"{}\"><input type=\"hidden\" name=\"klasor\" value=\"{}\"><input type=\"hidden\" name=\"gecerlilik\" value=\"{}\"><input type=\"hidden\" name=\"mektup\" value=\"{uid}\">{view}<button class=\"button\">{msg_ui_load_images}</button></form></div>", escape_attr(chosen), escape_attr(&path), letter.validity, msg_ui_remote_images_hidden = escape_attr(language.ui("ui-remote-images-hidden")), msg_ui_load_images = escape_attr(language.ui("ui-load-images")),)
    } else {
        String::new()
    };
    let mut details = [(language.ui("ui-from"), letter.sender.as_str()), (language.ui("ui-to"), letter.recipients.as_str()), (language.ui("ui-cc-short"), letter.copies.as_str())]
        .iter().filter(|(_, value)| !value.is_empty()).map(|(label, value)| {
            format!("<div><dt>{label}</dt><dd><bdi>{}</bdi></dd></div>", escape(value))
        }).collect::<String>();
    let date_iso = letter.sent_iso.as_deref();
    let date = context.format.mail_date(&letter.sent, date_iso);
    if let (Some(iso), Some(date)) = (date_iso, date.as_deref()) {
        details.push_str(&format!("<div><dt>{msg_ui_date}</dt><dd>{}</dd></div>", date_element(iso, date), msg_ui_date = escape_attr(language.ui("ui-date")),));
    }
    let title = if letter.subject.trim().is_empty() { language.ui("web-no-subject") } else { &letter.subject };
    let attachments = display.attachments_html(context);
    let (trash, junk, archive, drafts) = tokio::join!(
        book.trash_folder(chosen), book.junk_folder(chosen), book.archive_folder(chosen), book.draft_folder(chosen),
    );
    let draft_action = if validity > 0 && drafts.ok().flatten().as_deref() == Some(path.as_str()) {
        templates::fragment("<button class=\"button draft-edit\" type=\"button\" data-open-draft>{{web-edit-draft}}</button>", language)
    } else { String::new() };
    let export = if text.is_some() && !warning {
        let address = format!("/disa?hesap={}&klasor={}&mektup={uid}&gecerlilik={validity}", query_value(chosen), query_value(&path));
        format!("<a class=\"button\" href=\"{}\" download=\"{uid}.html\">{msg_web_export}</a>", escape_attr(&address), msg_web_export = escape_attr(language.ui("web-export")),)
    } else { String::new() };
    let heading = format!("<header class=\"mail-subject\"><h1 tabindex=\"-1\" dir=\"auto\">{}</h1><dl class=\"message-meta\">{details}</dl>{attachments}{draft_action}{export}</header>", escape(title));
    let seen = if letter.flags.split(',').any(|flag| flag == "seen") { "1" } else { "0" };
    let starred = if letter.flags.split(',').any(|flag| flag == "flagged") { "1" } else { "0" };
    let controls = format!(
        "<template class=\"header-actions\" data-account=\"{}\" data-uid=\"{uid}\" data-read=\"{seen}\" data-starred=\"{starred}\" data-folder=\"{}\" data-validity=\"{}\" data-trash=\"{}\" data-spam=\"{}\" data-archive=\"{}\"><button class=\"reply\" type=\"button\" onclick=\"reply()\">{msg_web_reply}</button><button class=\"forward\" type=\"button\" onclick=\"forward()\">{msg_web_forward}</button><button type=\"button\" data-action=\"okundu\">{msg_web_read}</button><button type=\"button\" data-action=\"yildiz\">{msg_web_star_label}</button><button type=\"button\" data-action=\"sil\">{msg_web_delete}</button><button type=\"button\" data-action=\"gereksiz\">{msg_ui_spam}</button><button type=\"button\" data-action=\"arsiv\">{msg_ui_archive}</button></template>",
        escape_attr(chosen), escape_attr(&path), letter.validity,
        escape_attr(&trash.ok().flatten().unwrap_or_default()),
        escape_attr(&junk.ok().flatten().unwrap_or_default()),
        escape_attr(&archive.ok().flatten().unwrap_or_default()),
     msg_web_reply = escape_attr(language.ui("web-reply")),
     msg_web_forward = escape_attr(language.ui("web-forward")),
     msg_web_read = escape_attr(language.ui("web-read")),
     msg_web_star_label = escape_attr(language.ui("web-star-label")),
     msg_web_delete = escape_attr(language.ui("web-delete")),
     msg_ui_spam = escape_attr(language.ui("ui-spam")),
     msg_ui_archive = escape_attr(language.ui("ui-archive")),);
    let original = format!("<template id=\"original\" data-from=\"{}\" data-subject=\"{}\" data-to=\"{}\" data-copy=\"{}\" data-date=\"{}\" data-date-iso=\"{}\" data-date-display=\"{}\"></template>",
        escape_attr(&letter.sender), escape_attr(&letter.subject), escape_attr(&letter.recipients), escape_attr(&letter.copies),
        escape_attr(&letter.sent), escape_attr(date_iso.unwrap_or_default()), escape_attr(date.as_deref().unwrap_or_default()));
    let retry_button = || format!("<button class=\"button\" type=\"button\" data-body-retry lang=\"{}\">{}</button>",
        language.code(), escape(messages.retry));
    let body = if let Some(text) = text {
        let plain = !warning && crate::mime::display_is_plain(text);
        let action = if warning && validity > 0 { retry_button() } else { String::new() };
        format!("<div class=\"message{}\" dir=\"auto\"{}>{}{action}</div>", if plain { " plain-message" } else { "" },
            if warning { " data-body-missing" } else { "" }, display.body)
    } else if !wait_for_body && validity > 0 {
        templates::fragment("<div class=\"empty\" data-load-body><p>{{ui-loading-message}}</p></div>", language).into()
    } else {
        format!("<div class=\"empty\" lang=\"{}\"><p>{}</p>{}</div>",
            language.code(), escape(messages.unavailable), if validity > 0 { retry_button() } else { String::new() })
    };
    format!("{heading}{banner}{controls}{original}{body}")
}

async fn fetch_letter(
    mail: &crate::mailbox::Box,
    account: &str,
    folder: &str,
    validity: i64,
    uid: u32,
) -> Option<crate::mailbox::LetterHead> {
    let deadline = crate::engine::wait().saturating_mul(3);
    let request = crate::schedule::ask_body_at(account, folder, uid, Some(validity));
    tokio::time::timeout(deadline, request).await.ok()?.ok()?.ok()?;
    // While waiting, the same UID may be reused with another UIDVALIDITY.
    mail.open_letter_at(account, folder, i64::from(uid), Some(validity)).await.ok()?
        .filter(|letter| !letter.body.is_empty())
}

fn date_element(iso: &str, display: &str) -> String {
    // HTML datetime accepts up to three fractional digits.
    let datetime = iso.get(..23).map_or_else(|| iso.to_owned(), |millis| format!("{millis}Z"));
    format!("<time datetime=\"{}\">{}</time>", escape_attr(&datetime), escape(display))
}

fn letter_row(row: &crate::mailbox::ListedLetter, scope: &ListScope<'_>, options: ListOptions<'_>, page: usize, open: Option<LetterSource<'_>>, context: LanguageContext) -> String {
    let format = context.format;
    let language = context.language();
    let crate::mailbox::ListedLetter { account, uid, sender, subject, sent, sent_iso, flags, validity, folder, preview } = row;
    let current = open.is_some_and(|source| source.account == account && source.folder == folder
        && i64::from(source.uid) == *uid && source.validity.is_none_or(|value| value == *validity));
    let seen = flags.split(',').any(|flag| flag == "seen");
    let starred = flags.split(',').any(|flag| flag == "flagged");
    let unread = if seen { "" } else { " style=\"font-weight:700\"" };
    let state = [(seen, "web-unread-state"), (!starred, "web-starred-state")].into_iter()
        .filter(|(hide, _)| !hide).map(|(_, key)| language.ui(key)).collect::<Vec<_>>().join(" ");
    let subject = if subject.trim().is_empty() { language.ui("web-no-subject") } else { subject };
    let select = if options.search.is_some() {
        "<span aria-hidden=\"true\"></span>".to_string()
    } else {
        format!("<input type=\"checkbox\" data-uid=\"{uid}\" data-validity=\"{validity}\" aria-label=\"{}\"{}>",
            escape_attr(&language.ui_with("ui-select-message", &[("subject", subject)])), if *validity <= 0 { " disabled" } else { "" })
    };
    let preview = crate::html::text_preview(preview);
    let preview = if preview.is_empty() { String::new() } else { format!("<span class=\"preview\">{}</span>", escape(&html_unescape(&preview))) };
    let pending = if *validity < 0 { templates::fragment("<span class=\"row-status\">{{ui-move-confirmation-pending}}</span>", language) } else { String::new() };
    let address = escape_attr(&LetterSource::from_row(row).map_or_else(|| options.address(scope, page), |source| source.address(scope, options, page)));
    let account_label = if scope.account.is_none() {
        format!("<span class=\"row-account\" title=\"{}\">{}</span>", escape_attr(account), escape(account))
    } else {
        String::new()
    };
    let sent = sent_iso.as_deref().and_then(|iso| format.mail_date(sent, Some(iso)).map(|date| date_element(iso, &date))).unwrap_or_default();
    format!(
        "<li class=\"mail-row\">{select}<a href=\"{address}\"{unread}{selected} data-order=\"0\" data-account=\"{account}\" data-folder=\"{folder}\" data-message-id=\"{uid}\" data-validity=\"{validity}\" data-read=\"{seen}\" data-starred=\"{starred}\"><span class=\"row-marker\"><span class=\"sr-only flag-info\">{state}</span></span><span class=\"subject\" dir=\"auto\" title=\"{subject_title}\">{subject}</span><span class=\"from\" dir=\"auto\" title=\"{sender_title}\">{sender}</span><span class=\"when\">{sent}</span>{account_label}{preview}{pending}</a></li>",
        selected = if current { " aria-current=\"true\"" } else { "" },
        seen = u8::from(seen), starred = u8::from(starred),
        sender = escape(sender), sender_title = escape_attr(sender),
        subject = escape(subject), subject_title = escape_attr(subject),
        account = escape_attr(account), folder = escape_attr(folder),
    )
}

fn unread_badge(count: i64, context: LanguageContext) -> String {
    if count <= 0 {
        return String::new();
    }
    let number = context.format.integer(count);
    let label = context.language().unread_label(count, &number);
    format!("<b data-count=\"{count}\" aria-label=\"{}\">{}</b>", escape_attr(&label), escape(&number))
}

fn saved_folders(chosen: &str, local: &[crate::accounts::LocalFolder], open: Option<i64>, counts: &[(String, i64)], context: LanguageContext) -> String {
    let language = context.language();
    local.iter().map(|folder| {
        let ad = &folder.ad;
        let count = counts.iter().find(|(name, _)| name == ad).map(|(_, count)| *count).unwrap_or(0);
        let badge = unread_badge(count, context);
        let path = folder.path.as_deref().unwrap_or_default();
        let label = folder_display(language, folder);
        format!("<li><a href=\"/?hesap={}&folder_id={}\" data-role=\"{}\"{} data-folder=\"{}\" data-id=\"{}\" data-server=\"{}\" title=\"{}\"><span class=\"folder-name\" dir=\"auto\">{}</span>{badge}</a></li>",
            query_value(chosen), folder.id, folder.role.as_deref().unwrap_or("other"),
            if Some(folder.id) == open { " aria-current=\"true\"" } else { "" },
            escape_attr(ad), folder.id, escape_attr(path), escape_attr(&label), escape(&label))
    }).collect()
}

#[derive(Clone, Copy)]
struct ListOptions<'a> {
    order: &'a str,
    page: usize,
    filter: &'a str,
    search: Option<&'a str>,
}

impl<'a> ListOptions<'a> {
    fn new(query: &'a AccountQuery) -> Self {
        Self {
            order: query.sirala.as_deref().unwrap_or("tarih"), page: query.sayfa.unwrap_or(1),
            filter: query.suz.as_deref().unwrap_or_default(), search: query.ara.as_deref().filter(|word| !word.is_empty()),
        }
    }

    async fn load(self, mail: &crate::mailbox::Box, scope: &ListScope<'_>) -> Result<crate::mailbox::ListedPage, String> {
        let page = i64::try_from(self.page).unwrap_or(i64::MAX).max(1);
        match (scope.account, scope.folder_id()) {
            (Some(account), Some(folder_id)) => mail.list_folder(account, folder_id, self.search, self.order, self.filter, page, 50).await,
            (None, _) => mail.list_inboxes(self.search, self.order, self.filter, page, 50).await,
            (Some(_), None) => Ok(crate::mailbox::ListedPage { rows: Vec::new(), page: 1, pages: 0 }),
        }
    }

    fn address(self, scope: &ListScope<'_>, page: usize) -> String {
        let mut address = match (scope.account, scope.folder_id()) {
            (Some(account), Some(folder_id)) => format!("/?hesap={}&folder_id={}", query_value(account), folder_id),
            _ => "/?gorunum=tum-gelen".to_owned(),
        };
        for (key, value) in self.fields() {
            if !value.is_empty() { address.push_str(&format!("&{key}={}", query_value(value))); }
        }
        if page > 1 { address.push_str(&format!("&sayfa={page}")); }
        address
    }

    fn fields(self) -> [(&'static str, &'a str); 3] {
        [("ara", self.search.unwrap_or_default()), ("suz", self.filter), ("sirala", self.order)]
    }

    fn image_fields(self, scope: &ListScope<'_>) -> String {
        let folder = scope.folder_id().map(|id| id.to_string()).unwrap_or_default();
        let mut fields = format!("<input type=\"hidden\" name=\"view_folder_id\" value=\"{}\"><input type=\"hidden\" name=\"sayfa\" value=\"{}\">",
            escape_attr(&folder), self.page);
        if scope.account.is_none() { fields.push_str("<input type=\"hidden\" name=\"gorunum\" value=\"tum-gelen\">"); }
        for (key, value) in self.fields() {
            fields.push_str(&format!("<input type=\"hidden\" name=\"{key}\" value=\"{}\">", escape_attr(value)));
        }
        fields
    }
}

async fn render_list(
    result: &crate::mailbox::ListedPage, context: &PageContext, scope: &ListScope<'_>, options: ListOptions<'_>, source: Option<LetterSource<'_>>,
) -> String {
    let language = context.language.language();
    let (page, pages) = (result.page as usize, result.pages as usize);
    let letters = result.rows.iter().map(|row| letter_row(row, scope, options, page, source, context.language)).collect::<String>();
    let letters = empty_list(letters, context, scope, options).await;
    let pagination = if pages > 1 {
        let previous = if page > 1 {
            let mut address = options.address(scope, page - 1);
            if page == 2 { address.push_str("&sayfa=1"); }
            format!("<a class=\"button\" href=\"{}\">{msg_web_previous}</a>", escape_attr(&address), msg_web_previous = escape_attr(language.ui("web-previous")),)
        } else {
            templates::fragment("<span>{{web-previous}}</span>", language).to_string()
        };
        let next = if page < pages {
            format!("<a class=\"button\" href=\"{}\">{msg_web_next}</a>", escape_attr(&options.address(scope, page + 1)), msg_web_next = escape_attr(language.ui("web-next")),)
        } else {
            templates::fragment("<span>{{web-next}}</span>", language).to_string()
        };
        let current = context.language.format.integer(page as i64);
        let total = context.language.format.integer(pages as i64);
        format!("<nav class=\"pagination\" aria-label=\"{}\">{previous}<span aria-current=\"page\">{current} / {total}</span>{next}</nav>",
            escape_attr(language.ui("web-list-pages")))
    } else { String::new() };
    let list_label = escape_attr(language.ui("web-message-list"));
    format!("<div class=\"list-data\" data-page=\"{page}\"><ul data-message-list aria-label=\"{list_label}\">{letters}</ul>{pagination}</div>")
}

fn html_unescape(text: &str) -> String {
    text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&")
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn escape_attr(text: &str) -> String {
    escape(text).replace('"', "&quot;")
}

fn router(gate: Gate) -> Router {
    let app = Router::new()
        .route("/", get(home))
        .route("/hazir", get(readiness))
        .route("/ready", get(readiness))
        .route("/uygulama", get(app_page))
        .route("/kutu", get(box_json))
        .route("/kutu/govde", get(box_body))
        .route("/assets/{name}", get(app_asset))
        .route("/logo.png", get(logo))
        .route("/favicon.ico", get(favicon))
        .route("/favicon-32x32.png", get(favicon_png))
        .route("/kur", post(install))
        .route("/giris", post(enter))
        .route("/login", post(enter))
.route("/cikis", post(leave))
        .route("/bul", post(find_servers))
        .route("/hesap-ekle", get(add_page))
        .route("/hesap", post(add_account))
        .route("/hesap-sirala", post(save_sidebar_order))
        .route("/oauth/baslat", post(oauth_start))
.route("/hesap-sil", post(drop_account))
        .route("/mektup-sil", post(drop_letter))
        .route("/klasoru-cope-tasi", post(trash_folder_letters))
        .route("/cop-bosalt", post(empty_trash))
        .route("/geri", post(restore_letter))
        .route("/tasi", post(move_letter))
        .route("/klasor-ekle", post(add_local_folder))
        .route("/klasor-sil", post(delete_local_folder))
        .route("/klasor-bagla", post(map_folder))
        .route("/klasorleri-bagla", post(save_folder_links))
        .route("/klasor-bagla-kaldir", post(unmap_folder))
        .route("/klasor-yenile", post(refresh_folders))
        .route("/disa", get(export_letter))
        .route("/bayrak", post(mark_letter))
        .route("/okunma/secim", post(mark_selection))
        .route("/okunma/klasor", post(mark_folder))
        .route("/resim", post(show_images))
        .route("/gonder", post(send_mail))
        .route("/gonder/{id}", get(send_progress))
        .route("/yazi-kaynak", get(compose_source))
        .route("/ek", get(attachment))
        .route("/ayar", get(settings_page).post(save_settings))
        .route("/ayar/saglayicilar", get(provider_settings_page).post(save_provider_settings))
        .route("/ayar/hesaplar", get(account_settings_page).post(save_account_settings))
        .route("/ayar/hesaplar/yeniden-baglan", post(reconnect_account))
        .route("/ayar/klasorler", get(folder_settings_page))
        .route("/ayar/gonderim-adresleri", get(sender_settings_page).post(save_sender_settings))
        .route("/liste", get(list));
    let app = if gate.setup.is_none() { app.route("/isaret", get(socket)) } else { app };
    let app = if gate.is_desktop() {
        app.route("/dil", get(language_probe))
            .route("/language", get(language_probe))
    } else {
        app.route("/dil", get(language_probe).post(change_language))
            .route("/language", get(language_probe).post(change_language))
            .route("/oauth/donus", get(oauth_return).post(oauth_finish))
            .route("/oauth/callback", get(oauth_return).post(oauth_finish))
    };
    #[cfg(feature = "desktop")]
    let app = if gate.is_desktop() { desktop_oauth::routes(app) } else { app };
    app.fallback(templates::missing)
        .layer(axum::middleware::from_fn_with_state(gate.clone(), templates::language_response))
        .with_state(gate)
}

fn gate() -> Gate {
    GATE.get_or_init(|| {
        let (marks, _) = broadcast::channel(32);
        Gate {
            marks,
            setup: None,
            config: None,
            sessions: Arc::new(Mutex::new(VecDeque::new())),
            fails: Arc::new(Mutex::new(HashMap::new())),
            trusted_proxy: None,
            account_writes: Arc::default(),
            oauth_requests: Arc::default(),
            #[cfg(feature = "desktop")]
            desktop_language: None,
            #[cfg(feature = "desktop")]
            desktop_callback: None,
        }
    })
    .clone()
}

#[derive(Deserialize)]
struct SessionQuery {
    oturum: Option<String>,
}

#[derive(Deserialize)]
struct LanguageForm {
    language: Option<String>,
    dil: Option<String>,
    hedef: Option<SettingsTarget>,
    hesap: Option<String>,
    saglayici: Option<String>,
    adres: Option<String>,
}

fn language_selection(form: &LanguageForm) -> Option<&str> {
    match (form.language.as_deref(), form.dil.as_deref()) {
        (Some(canonical), Some(legacy)) if canonical != legacy => None,
        (Some(value), _) | (_, Some(value)) => Some(value),
        (None, None) => None,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum SettingsTarget {
    #[serde(alias = "genel")]
    General,
    #[serde(alias = "hesaplar")]
    Accounts,
    #[serde(alias = "saglayicilar")]
    Providers,
    #[serde(alias = "klasorler")]
    Folders,
    #[serde(alias = "gonderim-adresleri")]
    SendingAddresses,
}

async fn settings_language_location(gate: &Gate, target: SettingsTarget, form: &LanguageForm) -> String {
    let path = match target {
        SettingsTarget::General => return "/ayar".to_owned(),
        SettingsTarget::Accounts => "/ayar/hesaplar",
        SettingsTarget::Providers => {
            return Provider::ALL.into_iter().find(|provider| form.saglayici.as_deref() == Some(provider.key()))
                .map_or_else(|| "/ayar/saglayicilar".to_owned(), |provider| {
                    format!("/ayar/saglayicilar?saglayici={}", provider.key())
                });
        }
        SettingsTarget::Folders => "/ayar/klasorler",
        SettingsTarget::SendingAddresses => "/ayar/gonderim-adresleri",
    };
    let (Some(setup), Some(account)) = (&gate.setup, &form.hesap) else { return path.to_owned(); };
    let Ok(book) = setup.book().await else { return path.to_owned(); };
    let Ok(Some(_)) = book.connection(account).await else { return path.to_owned(); };
    let mut location = format!("{path}?hesap={}", query_value(account));
    if matches!(target, SettingsTarget::SendingAddresses)
        && let Some(address) = current_sender_address(&book, account, form.adres.as_deref()).await
    {
        location.push_str("&adres=");
        location.push_str(&query_value(address));
    }
    location
}

#[derive(Deserialize)]
struct InstallForm {
    bir: String,
    iki: String,
}

#[derive(Deserialize)]
struct LoginForm {
    parola: String,
}

fn empty_u32<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<u32>, D::Error> {
    let text = String::deserialize(input)?;
    match text.as_str() {
        "" => Ok(None),
        value => value.parse::<u32>().map(Some).map_err(serde::de::Error::custom),
    }
}

/// JSON callers keep database ids as strings to avoid JavaScript precision loss.
fn json_id<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<i64>, D::Error> {
    match Option::<serde_json::Value>::deserialize(input)? {
        None => Ok(None),
        Some(serde_json::Value::String(value)) => value.trim().parse::<i64>()
            .map(Some).map_err(|_| serde::de::Error::custom("folder_id must be a record id")),
        Some(serde_json::Value::Number(value)) => value.as_i64()
            .map(Some).ok_or_else(|| serde::de::Error::custom("folder_id must be a record id")),
        Some(_) => Err(serde::de::Error::custom("folder_id must be a record id")),
    }
}

/// The canonical English field wins only when the legacy alias is absent.
/// Supplying both with different values is a contract conflict, not a precedence rule.
fn id_field(legacy: Option<i64>, canonical: Option<i64>) -> Result<Option<i64>, StatusCode> {
    match (legacy, canonical) {
        (Some(legacy), Some(canonical)) if legacy != canonical => Err(StatusCode::BAD_REQUEST),
        (Some(value), Some(_)) | (Some(value), None) => Ok(Some(value)),
        (None, Some(value)) => Ok(Some(value)),
        (None, None) => Ok(None),
    }
}

#[derive(Default, Deserialize)]
struct AccountQuery {
    tekrar: Option<String>,
    hesap: Option<String>,
    klasor: Option<String>,
    klasor_id: Option<i64>,
    folder_id: Option<i64>,
    gorunum: Option<String>,
    mektup_hesap: Option<String>,
    mektup_klasor: Option<String>,
    gecerlilik: Option<i64>,
    #[serde(default, deserialize_with = "empty_u32")]
    mektup: Option<u32>,
    ara: Option<String>,
    sonuc: Option<String>,
    sirala: Option<String>,
    sayfa: Option<usize>,
    suz: Option<String>,
}

impl AccountQuery {
    fn folder_id(&self) -> Result<Option<i64>, StatusCode> {
        id_field(self.klasor_id, self.folder_id)
    }

    async fn scope<'a>(&'a self, page: &'a PageContext) -> Result<ListScope<'a>, StatusCode> {
        let account = self.hesap.as_deref().filter(|value| !value.is_empty());
        let name = self.klasor.as_deref().map(str::trim).filter(|value| !value.is_empty());
        let folder_id = self.folder_id()?;
        let explicit = self.gorunum.as_deref() == Some("tum-gelen");
        let default = page.rows.len() > 1 && account.is_none() && name.is_none() && folder_id.is_none()
            && self.mektup.is_none() && self.gorunum.is_none();
        if explicit && (name.is_some() || folder_id.is_some()) {
            return Err(StatusCode::BAD_REQUEST);
        }
        if page.rows.is_empty() {
            return Ok(ListScope { account: None, folder: None });
        }
        if explicit || default {
            return Ok(ListScope { account: None, folder: None });
        }
        let Some(book) = page.book.as_ref() else { return Err(StatusCode::SERVICE_UNAVAILABLE); };
        let folder = book.select_local_folder(&page.current, folder_id, name).await.map_err(|error| match error {
            FolderSelectionError::Database => StatusCode::SERVICE_UNAVAILABLE,
            FolderSelectionError::Missing => StatusCode::NOT_FOUND,
            FolderSelectionError::Conflict => StatusCode::BAD_REQUEST,
        })?;
        Ok(ListScope { account: Some(page.current.as_str()), folder: Some(folder) })
    }

    fn selected<'a>(&'a self, page: &'a PageContext, scope: &'a ListScope<'a>) -> Option<LetterSource<'a>> {
        let uid = self.mektup.filter(|uid| *uid > 0)?;
        let (account, folder, local_id, remote) = match (self.mektup_hesap.as_deref(), self.mektup_klasor.as_deref()) {
            (Some(account), Some(folder)) if self.gecerlilik.is_some() => (account, folder, None, true),
            (None, None) => {
                let account = scope.account?;
                if self.gecerlilik.is_some() && self.hesap.as_deref().is_some_and(|chosen| chosen != account) { return None; }
                let folder = scope.folder.as_ref()?;
                (account, folder.ad.as_str(), Some(folder.id), false)
            }
            _ => return None,
        };
        if folder.is_empty() || !page.rows.iter().any(|(address, _)| address == account)
            || scope.account.is_some_and(|chosen| chosen != account)
            || self.gecerlilik.is_some_and(|value| !value.checked_abs().is_some_and(imap_number))
        { return None; }
        Some(LetterSource { account, folder, local_id, uid, validity: self.gecerlilik, remote })
    }
}

#[derive(Deserialize)]
struct LimitsForm {
    // Legacy field names.
    ek_siniri: Option<u64>,
    ek_siniri_kb: Option<String>,
    dolum_hesap: Option<u64>,
    parca_genisligi: Option<u64>,
    baglanma_suresi: Option<u64>,
    komut_suresi: Option<u64>,
    gonderim_suresi: Option<u64>,
    oauth_suresi: Option<u64>,
    // Canonical English field names.
    attachment_limit_bytes: Option<u64>,
    attachment_limit_kb: Option<String>,
    sync_accounts: Option<u64>,
    sync_batch: Option<u64>,
    connect_timeout: Option<u64>,
    idle_timeout: Option<u64>,
    smtp_timeout: Option<u64>,
    oauth_timeout: Option<u64>,
}

#[derive(Deserialize)]
struct PartQuery {
    hesap: String,
    klasor: String,
    mektup: i64,
    #[serde(default)]
    parca: String,
    boyut: Option<usize>,
    ad: Option<String>,
    paket: Option<usize>,
    gecerlilik: Option<i64>,
    #[serde(default)]
    iceride: bool,
}

#[derive(Deserialize)]
struct ImageForm {
    hesap: String,
    mektup: i64,
    klasor: Option<String>,
    gecerlilik: Option<i64>,
    gorunum: Option<String>,
    gorunum_klasor: Option<String>,
    gorunum_klasor_id: Option<i64>,
    view_folder_id: Option<i64>,
    ara: Option<String>,
    sirala: Option<String>,
    sayfa: Option<usize>,
    suz: Option<String>,
}

#[derive(Deserialize)]
struct FlagForm {
    hesap: String,
    klasor: String,
    gecerlilik: i64,
    mektup: i64,
    bayrak: String,
}

#[derive(Deserialize)]
struct SelectionReadForm {
    iletiler: Vec<crate::mailbox::ReadLetter>,
    okundu: bool,
    acik: Option<crate::mailbox::ReadLetter>,
}

#[derive(Deserialize)]
struct FolderReadForm {
    hesap: Option<String>,
    klasor: Option<String>,
    #[serde(default, deserialize_with = "json_id")]
    klasor_id: Option<i64>,
    #[serde(default, deserialize_with = "json_id")]
    folder_id: Option<i64>,
    gorunum: Option<String>,
    okundu: bool,
    onay: Option<String>,
    acik: Option<crate::mailbox::ReadLetter>,
}

#[derive(Deserialize)]
struct MoveForm {
    hesap: String,
    klasor: String,
    gecerlilik: i64,
    mektup: i64,
    hedef: Option<String>,
    hedef_id: Option<i64>,
    target_id: Option<i64>,
    hedef_turu: Option<String>,
    onay: Option<String>,
}

#[derive(Deserialize)]
struct RestoreForm {
    hesap: String,
    klasor: String,
    gecerlilik: i64,
    mektup: i64,
    kaynak: String,
}

#[derive(Deserialize)]
struct ExportQuery {
    hesap: String,
    klasor: String,
    mektup: i64,
    gecerlilik: Option<i64>,
}

#[derive(Deserialize)]
struct FolderForm {
    hesap: String,
    ad: String,
    ayar: Option<String>,
}

#[derive(Deserialize)]
struct DeleteLocalFolderForm {
    hesap: String,
    klasor: i64,
    ayar: Option<String>,
}

#[derive(Deserialize)]
struct FolderMapForm {
    hesap: String,
    sunucu: String,
    yerel: String,
    ayar: Option<String>,
    onceki: Option<String>,
}

#[derive(Deserialize)]
struct FolderBatchForm {
    hesap: String,
    ilk: Option<String>,
    #[serde(default)]
    sunucu: Vec<String>,
    #[serde(default)]
    onceki: Vec<i64>,
    #[serde(default)]
    yerel: Vec<i64>,
    #[serde(default)]
    yeni: Vec<String>,
}

#[derive(Deserialize)]
struct FolderUnmapForm {
    hesap: String,
    sunucu: String,
    ayar: Option<String>,
    yerel: Option<String>,
}

#[derive(Deserialize)]
struct FolderRefreshForm {
    hesap: String,
    ayar: Option<String>,
}

#[derive(Deserialize)]
struct LetterDrop {
    hesap: String,
    klasor: String,
    gecerlilik: i64,
    kalici: Option<String>,
    cop: Option<String>,
    #[serde(default)]
    mektup: Vec<i64>,
    #[serde(default)]
    uidler: Vec<i64>,
}

#[derive(Deserialize)]
struct FolderTrashForm {
    hesap: String,
    klasor: Option<String>,
    klasor_id: Option<i64>,
    folder_id: Option<i64>,
    onay: Option<String>,
}

#[derive(Deserialize)]
struct FindForm {
    adres: String,
}

#[derive(Deserialize)]
struct EmptyTrashForm {
    adres: String,
    cop: String,
}

#[derive(Default)]
struct SendForm {
    hesap: String,
    kimden: String,
    kime: String,
    kopya: String,
    gizli: String,
    konu: String,
    govde: String,
    govde_html: Option<String>,
    yanit: Option<i64>,
    yanit_klasor: Option<String>,
    yanit_gecerlilik: Option<i64>,
    bildirim: bool,
    taslak: Option<String>,
    ekler: Vec<Upload>,
    kaynak: Option<ComposeSource>,
    kaynak_ek: Vec<String>,
    kalan: u64,
}

struct Upload {
    name: String,
    kind: String,
    file: std::fs::File,
}

enum ComposeError { Large, Invalid }

async fn compose_form(headers: &axum::http::HeaderMap, body: axum::body::Body, limit: u64) -> Result<SendForm, ComposeError> {
    let kind = headers.get(axum::http::header::CONTENT_TYPE).and_then(|value| value.to_str().ok()).unwrap_or("");
    if kind.to_ascii_lowercase().starts_with("multipart/form-data") {
        return upload_form(kind, body, limit).await;
    }
    let maximum = usize::try_from(limit.saturating_mul(3).saturating_add(65536)).unwrap_or(usize::MAX);
    let bytes = axum::body::to_bytes(body, maximum).await.map_err(|_| ComposeError::Large)?;
    let form = form_from::<PlainSend>(&bytes).map_err(|_| ComposeError::Invalid)?;
    let size = form.govde.len() as u64 + form.govde_html.as_ref().map_or(0, |html| html.len() as u64);
    let kalan = limit.checked_sub(size).ok_or(ComposeError::Large)?;
    Ok(SendForm { hesap: form.hesap, kimden: form.kimden.unwrap_or_default(), kime: form.kime,
        kopya: form.kopya.unwrap_or_default(), gizli: form.gizli.unwrap_or_default(), konu: form.konu,
        govde: form.govde, govde_html: form.govde_html, yanit: form.yanit, yanit_klasor: form.yanit_klasor,
        yanit_gecerlilik: form.yanit_gecerlilik, bildirim: form.bildirim.is_some(), taslak: form.taslak,
        kalan, ..SendForm::default() })
}

#[derive(Deserialize)]
struct PlainSend {
    hesap: String,
    kimden: Option<String>,
    #[serde(default)]
    kime: String,
    kopya: Option<String>,
    gizli: Option<String>,
    konu: String,
    govde: String,
    govde_html: Option<String>,
    yanit: Option<i64>,
    yanit_klasor: Option<String>,
    yanit_gecerlilik: Option<i64>,
    bildirim: Option<String>,
    taslak: Option<String>,
}

fn upload_error(error: multer::Error) -> ComposeError {
    match error {
        multer::Error::FieldSizeExceeded { .. } | multer::Error::StreamSizeExceeded { .. } => ComposeError::Large,
        _ => ComposeError::Invalid,
    }
}

async fn upload_form(kind: &str, body: axum::body::Body, limit: u64) -> Result<SendForm, ComposeError> {
    use tokio::io::{AsyncSeekExt, AsyncWriteExt};
    let boundary = multer::parse_boundary(kind).map_err(upload_error)?;
    let limits = multer::SizeLimit::new().whole_stream(limit.saturating_add(65536))
        .per_field(65536).for_field("mail-body", limit).for_field("govde_html", limit).for_field("ek", limit);
    let mut fields = multer::Multipart::with_constraints(body.into_data_stream(), boundary, multer::Constraints::new().size_limit(limits));
    let mut form = SendForm::default();
    let mut left = limit;
    while let Some(mut field) = fields.next_field().await.map_err(upload_error)? {
        let name = field.name().unwrap_or("").to_owned();
        if name == "ek" {
            let Some(filename) = field.file_name().filter(|name| !name.is_empty()).map(str::to_owned) else { continue; };
            let kind = field.content_type().map(|value| value.essence_str().to_owned()).unwrap_or_else(|| "application/octet-stream".into());
            let file = tokio::task::spawn_blocking(tempfile::tempfile).await.map_err(|_| ComposeError::Invalid)?
                .map_err(|_| ComposeError::Invalid)?;
            let mut file = tokio::fs::File::from_std(file);
            while let Some(bytes) = field.chunk().await.map_err(upload_error)? {
                left = left.checked_sub(bytes.len() as u64).ok_or(ComposeError::Large)?;
                file.write_all(&bytes).await.map_err(|_| ComposeError::Invalid)?;
            }
            file.seek(std::io::SeekFrom::Start(0)).await.map_err(|_| ComposeError::Invalid)?;
            form.ekler.push(Upload { name: filename, kind, file: file.into_std().await });
            continue;
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = field.chunk().await.map_err(upload_error)? {
            if matches!(name.as_str(), "govde" | "govde_html") {
                left = left.checked_sub(chunk.len() as u64).ok_or(ComposeError::Large)?;
            }
            bytes.extend_from_slice(&chunk);
        }
        let text = String::from_utf8(bytes).map_err(|_| ComposeError::Invalid)?;
        match name.as_str() {
            "hesap" => form.hesap = text,
            "kimden" => form.kimden = text,
            "kime" => form.kime = text,
            "kopya" => form.kopya = text,
            "gizli" => form.gizli = text,
            "konu" => form.konu = text,
            "govde" => form.govde = text,
            "govde_html" => form.govde_html = Some(text),
            "kaynak" => form.kaynak = Some(serde_json::from_str(&text).map_err(|_| ComposeError::Invalid)?),
            "kaynak_ek" => form.kaynak_ek.push(text),
            "yanit" => form.yanit = text.parse().ok(),
            "yanit_klasor" if !text.is_empty() => form.yanit_klasor = Some(text),
            "yanit_gecerlilik" => form.yanit_gecerlilik = text.parse().ok(),
            "bildirim" => form.bildirim = !text.is_empty(),
            "taslak" => form.taslak = Some(text),
            _ => {}
        }
    }
    form.kalan = left;
    Ok(form)
}

async fn source_uploads(setup: &crate::setup::Setup, book: &crate::accounts::AccountBook, form: &mut SendForm) -> Result<(), PartError> {
    use std::io::{Seek, Write};
    let source = form.kaynak.as_ref().ok_or(PartError::Missing)?;
    let mail = setup.mailbox().await.map_err(|_| PartError::Connection)?;
    let letter = source.open(&mail).await.map_err(|_| PartError::Missing)?;
    let mut parts = mime_parts(letter.parts.as_deref());
    let mut seen = std::collections::HashSet::new();
    let mut remote = Vec::new();
    let packed = crate::mime::packed_attachments(&letter.body).collect::<Vec<_>>();
    for key in &form.kaynak_ek {
        if !seen.insert(key) { continue; }
        if let Some(section) = key.strip_prefix("p:") {
            let index = parts.iter().position(|part| part.section == section).ok_or(PartError::Missing)?;
            remote.push(parts.swap_remove(index));
        } else if let Some(index) = key.strip_prefix("e:").and_then(|index| index.parse::<usize>().ok()) {
            let (name, kind, body) = packed.get(index).ok_or(PartError::Missing)?;
            let (kind, bytes) = crate::mime::unpack_attachment(kind, body, form.kalan).map_err(|_| PartError::TooLarge)?;
            form.kalan = form.kalan.checked_sub(bytes.len() as u64).ok_or(PartError::TooLarge)?;
            let file = tokio::task::spawn_blocking(move || {
                let mut file = tempfile::tempfile().map_err(|_| PartError::File)?;
                file.write_all(&bytes).map_err(|_| PartError::File)?;
                file.rewind().map_err(|_| PartError::File)?;
                Ok::<_, PartError>(file)
            }).await.map_err(|_| PartError::File)??;
            form.ekler.push(Upload { name: attachment_filename(name).into(), kind, file });
        } else {
            return Err(PartError::Missing);
        }
    }
    if !remote.is_empty() {
        let login = book.imap_login(&source.hesap).await.map_err(|_| PartError::Connection)?.ok_or(PartError::Connection)?;
        let files = crate::engine::download_parts(&login, &source.klasor, source.gecerlilik, source.mektup, remote, &mut form.kalan).await?;
        form.ekler.extend(files.into_iter().map(|(part, file)| Upload {
            name: attachment_filename(part.name.as_deref().unwrap_or_default()).into(), kind: part.kind, file,
        }));
    }
    Ok(())
}

fn build_message(header: String, text: &str, html: Option<&str>, uploads: Vec<Upload>) -> Result<String, std::io::Error> {
    use std::fmt::Write as _;
    use std::io::Read;
    let plain = text_part("text/plain", text.to_owned())?;
    if uploads.is_empty() && html.is_none() { return Ok(format!("{header}{plain}")); }
    let nonce = getrandom::u64().map_err(|_| std::io::Error::other("MIME sınırı üretilemedi"))?;
    let body = if let Some(html) = html {
        let cleaned = crate::html::clean(html);
        let html = text_part("text/html", if cleaned.is_empty() { "<p></p>".into() } else { cleaned })?;
        let alternative = format!("plurimail-alternative-{nonce:016x}");
        format!("Content-Type: multipart/alternative; boundary=\"{alternative}\"\r\n\r\n--{alternative}\r\n{plain}\r\n--{alternative}\r\n{html}\r\n--{alternative}--\r\n")
    } else {
        plain
    };
    if uploads.is_empty() { return Ok(format!("{header}{body}")); }
    let boundary = format!("plurimail-{nonce:016x}");
    let mut raw = format!("{header}Content-Type: multipart/mixed; boundary=\"{boundary}\"\r\n\r\n--{boundary}\r\n{body}\r\n");
    for Upload { name, kind, file } in uploads {
        let kind = crate::mime::safe_media(&kind);
        let name = percent_encoding::utf8_percent_encode(&name, percent_encoding::NON_ALPHANUMERIC);
        write!(&mut raw, "--{boundary}\r\nContent-Type: {kind}\r\nContent-Disposition: attachment; filename*=UTF-8''{name}\r\nContent-Transfer-Encoding: base64\r\n\r\n").ok();
        let mut reader = std::io::BufReader::new(file);
        let mut buffer = [0; 57 * 256];
        loop {
            let mut size = 0;
            while size < buffer.len() {
                let read = reader.read(&mut buffer[size..])?;
                if read == 0 { break; }
                size += read;
            }
            let encoded = crate::mime::b64(&buffer[..size]);
            for line in encoded.as_bytes().chunks(76) {
                raw.push_str(std::str::from_utf8(line).map_err(std::io::Error::other)?);
                raw.push_str("\r\n");
            }
            if size < buffer.len() { break; }
        }
    }
    write!(&mut raw, "--{boundary}--\r\n").ok();
    Ok(raw)
}

fn text_part(kind: &str, text: String) -> Result<String, std::io::Error> {
    let body = lettre::message::Body::new(text.replace("\r\n", "\n").replace('\r', "\n"));
    let encoding = body.encoding();
    let encoded = String::from_utf8(body.into_vec()).map_err(std::io::Error::other)?;
    Ok(format!("Content-Type: {kind}; charset=utf-8\r\nContent-Transfer-Encoding: {encoding}\r\n\r\n{encoded}\r\n"))
}

#[derive(Deserialize)]
struct AccountForm {
    adres: String,
    kullanici: String,
    imap: String,
    imap_port: u16,
    #[serde(default)]
    smtp: String,
    smtp_port: Option<u16>,
    parola: String,
    imap_guvenlik: Option<Security>,
    smtp_guvenlik: Option<Security>,
    smtp_kullanici: Option<String>,
    smtp_parola: Option<String>,
    smtp_ayri_parola: Option<String>,
    salt_alim: Option<String>,
}

impl AccountForm {
    fn logins(&self, language: Language) -> Result<(Login, Option<Login>), String> {
        let imap = Login { host: self.imap.trim().into(), port: self.imap_port,
            security: self.imap_guvenlik.unwrap_or_else(|| Security::imap(self.imap_port)),
            user: self.kullanici.trim().into(), password: self.parola.clone(), oauth: None };
        if imap.host.is_empty() || imap.port == 0 || imap.user.is_empty() || imap.password.is_empty() {
            return Err(language.ui("ui-imap-missing-input").into());
        }
        if self.salt_alim.as_deref() == Some("1") { return Ok((imap, None)); }
        let smtp_port = self.smtp_port.filter(|port| *port != 0);
        let Some(port) = smtp_port.filter(|_| !self.smtp.trim().is_empty()) else {
            return Err(language.ui("ui-smtp-missing-input").into());
        };
        let user = self.smtp_kullanici.as_deref().map(str::trim).filter(|user| !user.is_empty()).unwrap_or(&imap.user);
        let password = self.smtp_parola.as_deref().filter(|password| !password.is_empty()).unwrap_or(&imap.password);
        let smtp = Login { host: self.smtp.trim().into(), port, security: self.smtp_guvenlik.unwrap_or_else(|| Security::smtp(port)),
            user: user.into(), password: password.into(), oauth: None };
        Ok((imap, Some(smtp)))
    }
}
