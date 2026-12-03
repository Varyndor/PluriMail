use std::collections::{HashMap, VecDeque};
use std::net::IpAddr;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use std::sync::Arc;

use axum::extract::{Form, Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::net::TcpListener;
use tokio::sync::{Mutex, broadcast, oneshot};

use crate::accounts::{AccountBook, OAuthApp, Provider, TRASH_FOLDER_LABEL};
use crate::session::{Login, Security};

#[cfg(feature = "masaustu")]
mod masaustu_oauth;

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
    #[cfg(feature = "masaustu")]
    desktop_callback: Option<std::net::SocketAddr>,
}

impl Gate {
    fn is_desktop(&self) -> bool {
        #[cfg(feature = "masaustu")]
        { self.desktop_callback.is_some() }
        #[cfg(not(feature = "masaustu"))]
        { false }
    }

    fn oauth_app(&self, provider: Provider) -> Result<OAuthApp, String> {
        #[cfg(feature = "masaustu")]
        if let Some(callback) = self.desktop_callback {
            return OAuthApp::desktop(provider, format!("http://{callback}/oauth/donus"));
        }
        self.setup.as_ref().ok_or("Kurulum yok.")?.oauth.app(provider)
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
        #[cfg(feature = "masaustu")]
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
        #[cfg(feature = "masaustu")]
        desktop_callback: None,
    };
    bind("127.0.0.1:0", gate).await
}

pub async fn listen(address: &str, url: &str, root: &std::path::Path, config: &std::path::Path) -> Result<(), String> {
    let setup = Arc::new(crate::setup::Setup::open(url, root));
    listen_with(address, setup, config).await
}

pub async fn listen_with(address: &str, setup: Arc<crate::setup::Setup>, config: &std::path::Path) -> Result<(), String> {
    let trusted_proxy = std::env::var_os("PLURIMAIL_TRUSTED_PROXY_IP").map(|value| {
        value.to_str().and_then(|ip| ip.parse().ok()).ok_or("PLURIMAIL_TRUSTED_PROXY_IP geçersiz")
    }).transpose()?;
    let gate = configured_gate(setup, config, trusted_proxy);
    let app = router(gate).into_make_service_with_connect_info::<std::net::SocketAddr>();
    let listener = TcpListener::bind(address)
        .await
        .map_err(|_| "kapı açılamadı".to_string())?;
    let bound = listener.local_addr().map_err(|_| "kapı okunamadı".to_string())?;
    tracing::info!("HTTP dinliyor {bound}");
    axum::serve(listener, app)
        .await
        .map_err(|_| "kapı kapandı".to_string())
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
        #[cfg(feature = "masaustu")]
        desktop_callback: None,
    }
}

#[cfg(feature = "masaustu")]
pub use desktop::{ACCESS_COOKIE, DesktopHttp, serve_desktop};

#[cfg(feature = "masaustu")]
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

    pub(super) fn remember(gate: &Gate) -> Result<(), String> {
        let setup = gate.setup.as_ref().ok_or("Kurulum yok.")?;
        let config = gate.config.as_ref().ok_or("Masaüstü ayar yolu yok.")?;
        let path = config.with_file_name("masaustu-oturum");
        let vault = crate::vault::Vault::new(&crate::setup::Setup::key(setup.root())?);
        let proof = vault.seal(SESSION_PROOF)?;
        let mut staged = tempfile::NamedTempFile::new_in(path.parent().ok_or("Masaüstü ayar yolu yok.")?)
            .map_err(|_| "Masaüstü oturumu kaydedilemedi.")?;
        staged.write_all(proof.as_bytes()).and_then(|_| staged.as_file().sync_all())
            .map_err(|_| "Masaüstü oturumu kaydedilemedi.")?;
        staged.persist(path).map_err(|_| "Masaüstü oturumu kaydedilemedi.")?;
        Ok(())
    }

    pub(super) fn forget(gate: &Gate) -> Result<(), String> {
        let config = gate.config.as_ref().ok_or("Masaüstü ayar yolu yok.")?;
        match std::fs::remove_file(config.with_file_name("masaustu-oturum")) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err("Masaüstü oturum kaydı kaldırılamadı."),
        }
        .map_err(str::to_owned)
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

    pub async fn serve_desktop(setup: Arc<crate::setup::Setup>, config: &std::path::Path) -> Result<DesktopHttp, String> {
        let listener = TcpListener::bind("127.0.0.1:0").await.map_err(|_| "Yerel bağlantı açılamadı.")?;
        let address = listener.local_addr().map_err(|_| "Yerel bağlantı adresi okunamadı.")?;
        let host = address.to_string();
        let origin = format!("http://{host}");
        let url = url::Url::parse(&origin).map_err(|_| "Yerel bağlantı adresi geçersiz.")?;
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).map_err(|_| "Yerel erişim hazırlanamadı.")?;
        let access = bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
        let expected = access.clone();
        let session = resume(&setup, config).await?;
        let mut gate = configured_gate(setup, config, None);
        if let Some(token) = &session {
            gate.sessions.lock().await.push_back((token.clone(), Instant::now()));
        }
        let receiver = TcpListener::bind("127.0.0.1:0").await.map_err(|_| "Posta izni dönüş bağlantısı açılamadı.")?;
        gate.desktop_callback = Some(receiver.local_addr().map_err(|_| "Posta izni dönüş adresi okunamadı.")?);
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
            let (close_callback, callback_signal) = oneshot::channel();
            let serve = axum::serve(listener, app).with_graceful_shutdown(async {
                let _ = signal.await;
                let _ = close_callback.send(());
            });
            let _ = tokio::join!(serve, masaustu_oauth::listen(receiver, callback_gate, callback_signal));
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
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let Some(path) = gate.config.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
    let Ok(limits) = crate::config::limits(path) else {
        return axum::response::Html(settings_form(None, "Ayar okunamadı.", true, None)).into_response();
    };
    axum::response::Html(settings_form(Some(&limits), "", false, None)).into_response()
}

async fn save_settings(State(gate): State<Gate>, headers: axum::http::HeaderMap, body: axum::body::Body) -> impl IntoResponse {
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let Some(path) = gate.config.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
    let Ok(bytes) = axum::body::to_bytes(body, 64 * 1024).await else { return StatusCode::BAD_REQUEST.into_response(); };
    let Ok(form) = form_from::<LimitsForm>(&bytes) else { return StatusCode::BAD_REQUEST.into_response(); };
    let kb = form.ek_siniri_kb.as_deref();
    let attach_bytes = if let Some(kb) = kb {
        kilobytes_to_bytes(kb).unwrap_or(0)
    } else if let Some(bytes) = form.ek_siniri {
        bytes
    } else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let next = crate::config::Limits {
        attach_bytes,
        pull_accounts: form.dolum_hesap,
        piece_width: form.parca_genisligi,
        connect_secs: form.baglanma_suresi,
        command_secs: form.komut_suresi,
        send_secs: form.gonderim_suresi,
        oauth_secs: form.oauth_suresi,
    };
    if let Err(error) = crate::config::write_limits(path, &next) {
        let notice = format!("Ayar kaydedilemedi ({error}). Yeni değerler formda duruyor.");
        return axum::response::Html(settings_form(Some(&next), &notice, true, kb)).into_response();
    }
    axum::response::Html(settings_form(Some(&next), "Ayarlar kaydedildi.", false, None)).into_response()
}

fn kilobytes_to_bytes(value: &str) -> Option<u64> {
    let value = value.trim();
    let (whole, fraction) = value.split_once(['.', ',']).unwrap_or((value, ""));
    if fraction.len() > 3 || !whole.bytes().chain(fraction.bytes()).all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let whole_bytes = whole.parse::<u64>().ok()?.checked_mul(1000)?;
    let fraction_bytes = if fraction.is_empty() {
        0
    } else {
        fraction.parse::<u64>().ok()? * 10_u64.pow(3 - fraction.len() as u32)
    };
    whole_bytes.checked_add(fraction_bytes)
}

fn settings_form(limits: Option<&crate::config::Limits>, notice: &str, error: bool, kb: Option<&str>) -> String {
    settings_document(limits, notice, error, kb, None)
}

#[derive(Clone, Copy)]
enum ExtraSettings<'a> {
    Accounts(&'a str),
    Folders(&'a str),
    Senders(&'a str),
    Providers(&'a str),
}

fn settings_notice(notice: &str, error: bool) -> String {
    if notice.is_empty() { String::new() } else {
        let (class, role) = if error { ("form-not hata", "alert") } else { ("form-not", "status") };
        format!("<p class=\"{class}\" role=\"{role}\">{}</p>", escape(notice))
    }
}

fn settings_document(limits: Option<&crate::config::Limits>, notice: &str, error: bool, kb: Option<&str>, extra: Option<ExtraSettings<'_>>) -> String {
    let mut page = include_str!("ayar.html").replace("{{surum}}", APP_VERSION)
        .replace("{{not}}", &settings_notice(notice, error))
        .replace("{{gizli}}", if limits.is_none() { " hidden" } else { "" });
    let fields = [
        ("dolum_hesap", limits.map(|limits| limits.pull_accounts.to_string())),
        ("parca_genisligi", limits.map(|limits| limits.piece_width.to_string())),
        ("baglanma_suresi", limits.map(|limits| limits.connect_secs.to_string())),
        ("komut_suresi", limits.map(|limits| limits.command_secs.to_string())),
        ("gonderim_suresi", limits.map(|limits| limits.send_secs.to_string())),
        ("oauth_suresi", limits.map(|limits| limits.oauth_secs.to_string())),
    ];
    for (field, value) in fields {
        page = page.replace(&format!("{{{{{field}}}}}"), value.as_deref().unwrap_or_default());
    }
    let kb = kb.map(escape_attr).or_else(|| limits.map(|limits| {
        let bytes = limits.attach_bytes;
        format!("{},{:03}", bytes / 1000, bytes % 1000).trim_end_matches('0').trim_end_matches(',').to_string()
    }));
    let current = " aria-current=\"page\"";
    let (title, content) = match extra {
        Some(ExtraSettings::Accounts(content)) => ("Hesaplar", content),
        Some(ExtraSettings::Folders(content)) => ("Klasörler", content),
        Some(ExtraSettings::Senders(content)) => ("Gönderim adresleri", content),
        Some(ExtraSettings::Providers(content)) => ("Posta sağlayıcıları", content),
        None => ("Ayarlar", ""),
    };
    page = page.replace("{{ek_siniri_kb}}", kb.as_deref().unwrap_or_default())
        .replace("{{ayar-basligi}}", title)
        .replace("{{genel-aktif}}", if extra.is_none() { current } else { "" })
        .replace("{{hesap-aktif}}", if matches!(extra, Some(ExtraSettings::Accounts(_))) { current } else { "" })
        .replace("{{klasor-aktif}}", if matches!(extra, Some(ExtraSettings::Folders(_))) { current } else { "" })
        .replace("{{gonderen-aktif}}", if matches!(extra, Some(ExtraSettings::Senders(_))) { current } else { "" })
        .replace("{{saglayici-aktif}}", if matches!(extra, Some(ExtraSettings::Providers(_))) { current } else { "" });
    page.replace("{{ek-ayarlari}}", content)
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
    if !known(&gate, &headers).await { return Err(StatusCode::UNAUTHORIZED); }
    #[cfg(feature = "masaustu")]
    if gate.is_desktop() { return Ok(masaustu_oauth::settings()); }
    let session = session_token(&headers).ok_or(StatusCode::UNAUTHORIZED)?;
    let setup = gate.setup.as_ref().ok_or(StatusCode::NOT_FOUND)?;
    let notice = if query.sonuc.as_deref() == Some("kaydedildi") { "Sağlayıcı ayarı kaydedildi." } else { "" };
    Ok(render_provider_settings(setup, session, query.saglayici.unwrap_or(Provider::Microsoft), notice, false))
}

async fn save_provider_settings(
    State(gate): State<Gate>, headers: axum::http::HeaderMap, Form(form): Form<ProviderSettingsForm>,
) -> Result<axum::response::Response, StatusCode> {
    if !known(&gate, &headers).await { return Err(StatusCode::UNAUTHORIZED); }
    if gate.is_desktop() { return Err(StatusCode::METHOD_NOT_ALLOWED); }
    let session = session_token(&headers).ok_or(StatusCode::UNAUTHORIZED)?;
    if form.dogrulama != provider_settings_proof(session) { return Err(StatusCode::FORBIDDEN); }
    let setup = gate.setup.as_ref().ok_or(StatusCode::NOT_FOUND)?;
    let _write = gate.account_writes.lock().await;
    if !known(&gate, &headers).await { return Err(StatusCode::UNAUTHORIZED); }
    let key = form.saglayici;
    let result: Result<(), String> = async {
        let mut tx = setup.pool().await?.begin().await.map_err(|_| "OAuth ayarı kaydedilemedi.")?;
        crate::backup::protect_files(&mut tx).await?;
        setup.oauth.save_app(key, OAuthApp {
            client_id: form.istemci.trim().into(),
            client_secret: (!form.sir.trim().is_empty()).then(|| form.sir.trim().into()),
            redirect_uri: form.donus.trim().into(),
        })?;
        tx.commit().await.map_err(|_| "OAuth ayarı kaydedilemedi.".into())
    }.await;
    Ok(match result {
        Ok(()) => axum::response::Redirect::to(&format!("/ayar/saglayicilar?saglayici={}&sonuc=kaydedildi", key.key())).into_response(),
        Err(error) => render_provider_settings(setup, session, key, &error, true),
    })
}

fn render_provider_settings(
    setup: &crate::setup::Setup, session: &str, selected: Provider, notice: &str, error: bool,
) -> axum::response::Response {
    let proof = provider_settings_proof(session);
    let mut content = r#"<section class="ayar-grubu" aria-labelledby="oauth-kurulum-baslik">
      <h2 id="oauth-kurulum-baslik">Tarayıcıdan posta erişimi</h2>
      <p>Sağlayıcının panelinde bu kurulum adına bir uygulama açın. Aşağıdaki dönüş adresini kaydedin ve istemci bilgilerini ilgili alana girin.</p>
      <div class="oauth-donus-alani">
        <label for="oauth-donus-oneri">Bu sitenin dönüş adresi</label>
        <input id="oauth-donus-oneri" type="url" readonly aria-describedby="oauth-donus-notu">
        <button id="oauth-donus-kopyala" class="dugme" type="button">Kopyala</button>
        <p id="oauth-donus-notu" role="status">Posta hesabı eklerken bu site adresini kullanın.</p>
      </div>
    </section>"#.to_owned();
    for provider in Provider::ALL {
        let app = setup.oauth.app(provider).ok();
        let ready = app.is_some();
        let secret_saved = app.as_ref().is_some_and(|app| app.client_secret.is_some());
        let steps = match provider {
            Provider::Microsoft => "Windows Live, Hotmail ve Outlook.com için kişisel Microsoft hesaplarına izin veren bir Entra kaydı kullanın. Web platformuna dönüş adresini ekleyin ve istemci sırrının Değer alanını kopyalayın.",
            Provider::Google => "Google Auth Platform’da Web application istemcisi açın. Deneme modunda posta hesabını Audience → Test users listesine ekleyin. Posta erişim kapsamı https://mail.google.com/.",
            Provider::Yandex => "Yandex OAuth’ta For user authorization ve Web services seçin. Posta erişim kapsamları mail:imap_full ve mail:smtp. Yandex Mail ayarlarında IMAP ve OAuth belirteçlerine izin verin.",
        };
        content.push_str(&format!(r#"<details class="ayar-grubu oauth-saglayici"{open}>
          <summary>{name} <span class="oauth-durum" data-hazir="{ready}">{state}</span></summary>
          <p>{steps} <a href="{registration}" target="_blank" rel="noopener noreferrer">Uygulama kaydını aç</a></p>
          <form method="post" action="/ayar/saglayicilar" class="oauth-ayar-formu">
            <input type="hidden" name="saglayici" value="{key}">
            <input type="hidden" name="dogrulama" value="{proof}">
            <label>İstemci kimliği<input name="istemci" value="{client_id}" autocomplete="off" maxlength="1024" required></label>
            <label>İstemci sırrı<input name="sir" type="password" maxlength="4096" autocomplete="new-password"{secret_required}></label>
            <p>{secret_note}</p>
            <label>Dönüş adresi<input name="donus" data-oauth-donus type="url" value="{redirect}" maxlength="2048" required></label>
            <button class="dugme birincil" type="submit">Kaydet</button>
          </form>
        </details>"#,
            open = if provider == selected { " open" } else { "" }, name = provider.name(), key = provider.key(),
            state = if ready { "Hazır" } else { "Kurulum gerekli" }, registration = provider.registration(),
            client_id = escape_attr(app.as_ref().map_or("", |app| &app.client_id)),
            redirect = escape_attr(app.as_ref().map_or("", |app| &app.redirect_uri)),
            secret_required = if provider.secret_required() && !secret_saved { " required" } else { "" },
            secret_note = if secret_saved { "Aynı istemci kimliğiyle boş bırakırsanız kayıtlı sır kullanılır." }
                else if provider.secret_required() { "Sağlayıcı panelinde gösterilen istemci sırrını girin." }
                else { "Microsoft Web uygulaması için gerekir. Yerel genel istemci kaydında boş bırakılır." },
        ));
    }
    content.push_str("<p class=\"oauth-ayar-notu\">İstemci kimliği değişirse o sağlayıcıya bağlı posta hesaplarından yeniden izin alınır.</p>");
    let html = settings_document(None, notice, error, None, Some(ExtraSettings::Providers(&content)));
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
    if !known(&gate, &headers).await { return Err(StatusCode::UNAUTHORIZED); }
    let setup = gate.setup.as_ref().ok_or(StatusCode::NOT_FOUND)?;
    let book = setup.book().await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let notice = match query.sonuc.as_deref() {
        Some("kaydedildi") => "Hesap ayarları kaydedildi. Eşitleme yeniden başlatıldı.",
        Some("baglandi") => "IMAP bağlantısı doğrulandı. Eşitleme yeniden başlatıldı.",
        _ => "",
    };
    render_account_settings(setup, &book, query.hesap.as_deref(), None, notice, false).await
}

async fn render_account_settings(
    setup: &crate::setup::Setup, book: &crate::accounts::AccountBook, requested: Option<&str>,
    posted: Option<&AccountForm>, notice: &str, error: bool,
) -> Result<axum::response::Html<String>, StatusCode> {
    let accounts = book.displayed_states().await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let Some(address) = requested.or_else(|| accounts.first().map(|row| row.0.as_str())) else {
        let content = "<p>Bağlantı ayarlarını görmek için <a href=\"/hesap-ekle\">bir hesap ekleyin</a>.</p>";
        return Ok(axum::response::Html(settings_document(None, notice, error, None, Some(ExtraSettings::Accounts(content)))));
    };
    let (_, status, _, _) = accounts.iter().find(|row| row.0 == address).ok_or(StatusCode::NOT_FOUND)?;
    let options = accounts.iter().map(|(name, _, _, _)| format!("<option value=\"{}\"{}>{}</option>",
        escape_attr(name), if name == address { " selected" } else { "" }, escape(name))).collect::<String>();
    let issue = setup.imap_issues.get(address).map(|issue| format!(
        "<p class=\"form-not hata\">Son IMAP sorunu · {}</p>", escape(&issue)
    )).unwrap_or_default();
    let feedback = settings_notice(notice, error);
    let mut content = format!(r#"<section class="ayar-grubu hesap-ozeti" aria-label="Posta kutusu bağlantısı">
        <div class="hesap-ozeti-ust">
          <form class="hesap-secici" action="/ayar/hesaplar" method="get">
            <label for="baglanti-hesap">Posta kutusu</label><select id="baglanti-hesap" name="hesap">{options}</select>
          </form>
          <div class="hesap-ozeti-islemler">
            <div class="hesap-baglanti-durumu" data-durum="{state}">
              <span>Bağlantı durumu</span><strong>{status_text}</strong>
            </div>
            <form method="post" action="/ayar/hesaplar/yeniden-baglan">
              <input type="hidden" name="adres" value="{address}"><button class="dugme" type="submit">Yeniden bağlan</button>
            </form>
          </div>
        </div>
        <div class="hesap-ozeti-notlar">{feedback}{issue}</div>
      </section>"#,
        address = escape_attr(address), state = escape_attr(status), status_text = account_status(status));
    match book.connection_settings(address).await {
        Ok(Some(saved)) if saved.oauth_provider.is_some() => {
            let provider = Provider::read(saved.oauth_provider.as_deref().unwrap_or_default()).map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
            content.push_str(&format!("<section class=\"ayar-grubu\"><h2>{} bağlantısı</h2><p>IMAP · {}:{}</p>{}</section>",
                provider.name(), escape(&saved.imap_host), saved.imap_port,
                if saved.smtp_enabled { format!("<p>SMTP · {}:{}</p>", escape(&saved.smtp_host), saved.smtp_port) }
                else { "<p>Yalnızca posta al</p>".into() }));
        }
        Ok(Some(saved)) => {
            let initial;
            let form = if let Some(posted) = posted { posted } else {
                initial = account_connection_form(address, saved);
                &initial
            };
            content.push_str(&account_connection_html(address, form));
        }
        Ok(None) => return Err(StatusCode::NOT_FOUND),
        Err(_) => content.push_str("<p class=\"form-not hata\" role=\"alert\">Kayıtlı bağlantı ayarları okunamadı.</p>"),
    }
    Ok(axum::response::Html(settings_document(None, "", false, None, Some(ExtraSettings::Accounts(&content)))))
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

fn account_connection_html(address: &str, form: &AccountForm) -> String {
    let imap_security = security_options(form.imap_guvenlik.unwrap_or_else(|| Security::imap(form.imap_port)));
    let smtp_security = security_options(form.smtp_guvenlik.unwrap_or_else(|| Security::smtp(form.smtp_port.unwrap_or(587))));
    let smtp_port = form.smtp_port.map(|port| port.to_string()).unwrap_or_default();
    let receive_only = form.salt_alim.as_deref() == Some("1");
    let separate = form.smtp_ayri_parola.as_deref() == Some("1");
    format!(r#"<form id="hesap-ayar-formu" method="post" action="/ayar/hesaplar">
      <input type="hidden" name="adres" value="{address}">
      <section class="ayar-grubu" aria-labelledby="hesap-imap-baslik">
        <h2 id="hesap-imap-baslik">Gelen posta (IMAP)</h2>
        <div class="hesap-baglanti-alanlari">
          <div class="hesap-sunucu">
            <label class="hesap-alan"><span>Sunucu</span><input name="imap" value="{imap}" required></label>
            <label class="hesap-alan"><span>Bağlantı noktası</span><input name="imap_port" type="number" min="1" max="65535" value="{imap_port}" required></label>
          </div>
          <label class="hesap-alan"><span>Bağlantı güvenliği</span><select name="imap_guvenlik">{imap_security}</select></label>
          <label class="hesap-alan"><span>Kullanıcı adı</span><input name="kullanici" value="{imap_user}" autocomplete="off" required></label>
          <div class="hesap-alan">
            <label for="hesap-imap-parola">Posta parolası</label>
            <input id="hesap-imap-parola" name="parola" type="password" autocomplete="new-password" aria-describedby="imap-parola-notu">
            <p class="yardim" id="imap-parola-notu">Boş bırakırsanız kayıtlı parola kullanılır.</p>
          </div>
        </div>
      </section>
      <section class="ayar-grubu" aria-labelledby="hesap-smtp-baslik">
        <div class="hesap-baglanti-ust">
          <h2 id="hesap-smtp-baslik">Giden posta (SMTP)</h2>
          <label class="hesap-secim"><input name="salt_alim" type="checkbox" value="1" aria-controls="hesap-ayar-smtp"{receive_checked}>Yalnızca posta al</label>
        </div>
        <fieldset class="hesap-baglanti-alanlari" id="hesap-ayar-smtp" aria-labelledby="hesap-smtp-baslik"{smtp_hidden}>
          <div class="hesap-sunucu">
            <label class="hesap-alan"><span>Sunucu</span><input name="smtp" value="{smtp}" required></label>
            <label class="hesap-alan"><span>Bağlantı noktası</span><input name="smtp_port" type="number" min="1" max="65535" value="{smtp_port}" required></label>
          </div>
          <label class="hesap-alan"><span>Bağlantı güvenliği</span><select name="smtp_guvenlik">{smtp_security}</select></label>
          <label class="hesap-alan"><span>Kullanıcı adı</span><input name="smtp_kullanici" value="{smtp_user}" autocomplete="off" placeholder="Boşsa IMAP kullanıcı adı kullanılır"></label>
          <div class="hesap-alan">
            <label class="hesap-secim"><input name="smtp_ayri_parola" type="checkbox" value="1"{separate_checked}>SMTP için ayrı parola kullan</label>
            <div class="hesap-alan" id="hesap-ayar-smtp-parola"{password_hidden}>
              <label for="hesap-smtp-parola">SMTP parolası</label>
              <input id="hesap-smtp-parola" name="smtp_parola" type="password" autocomplete="new-password" aria-describedby="smtp-parola-notu">
              <p class="yardim" id="smtp-parola-notu">Boş bırakırsanız kayıtlı SMTP parolası kullanılır.</p>
            </div>
          </div>
        </fieldset>
      </section>
      <footer class="hesap-kayit"><button class="dugme birincil" type="submit">Ayarları doğrula ve kaydet</button></footer>
    </form>"#,
        address = escape_attr(address), imap = escape_attr(&form.imap), imap_port = form.imap_port,
        imap_user = escape_attr(&form.kullanici), smtp = escape_attr(&form.smtp),
        smtp_user = escape_attr(form.smtp_kullanici.as_deref().unwrap_or_default()),
        receive_checked = if receive_only { " checked" } else { "" },
        smtp_hidden = if receive_only { " hidden disabled" } else { "" },
        separate_checked = if separate { " checked" } else { "" },
        password_hidden = if separate { "" } else { " hidden" },
    )
}

async fn save_account_settings(
    State(gate): State<Gate>, headers: axum::http::HeaderMap, Form(mut form): Form<AccountForm>,
) -> Result<axum::response::Response, StatusCode> {
    if !known(&gate, &headers).await { return Err(StatusCode::UNAUTHORIZED); }
    let setup = gate.setup.as_ref().ok_or(StatusCode::NOT_FOUND)?;
    let _write = gate.account_writes.lock().await;
    let book = setup.book().await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let address = form.adres.clone();
    let saved = match book.connection_settings(&address).await {
        Ok(Some(saved)) => saved,
        Ok(None) => return Err(StatusCode::NOT_FOUND),
        Err(error) => return Ok(render_account_settings(setup, &book, Some(&address), Some(&form), &error, true).await?.into_response()),
    };
    if saved.oauth_provider.is_some() {
        return Ok(render_account_settings(setup, &book, Some(&address), None,
            "Bağlantı iznini yenilemek için Yeniden bağlan düğmesini kullanın.", true).await?.into_response());
    }
    let result = async {
        if form.parola.is_empty() {
            form.parola = book.imap_login(&address).await.ok().flatten()
                .ok_or("Kayıtlı IMAP parolası okunamadı. Posta parolasını girin.")?.password;
        }
        if form.salt_alim.as_deref() != Some("1") && form.smtp_ayri_parola.as_deref() == Some("1") {
            if form.smtp_parola.as_deref().unwrap_or_default().is_empty() {
                if !saved.smtp_separate_password { return Err("SMTP için ayrı parola girin.".into()); }
                form.smtp_parola = Some(book.smtp_login(&address).await.ok().flatten()
                    .ok_or("Kayıtlı SMTP parolası okunamadı. SMTP parolasını girin.")?.password);
            }
        } else {
            form.smtp_parola = None;
        }
        let (imap, smtp) = form.logins()?;
        book.update_configured(saved.id, &address, &imap, smtp.as_ref()).await
    }.await;
    if let Err(error) = result {
        return Ok(render_account_settings(setup, &book, Some(&address), Some(&form), &error, true).await?.into_response());
    }
    restart_saved_account(setup, &book, &address).await;
    Ok(axum::response::Redirect::to(&format!("{}&sonuc=kaydedildi", account_settings_url(&address))).into_response())
}

async fn reconnect_account(
    State(gate): State<Gate>, headers: axum::http::HeaderMap, Form(form): Form<FindForm>,
) -> Result<axum::response::Response, StatusCode> {
    if !known(&gate, &headers).await { return Err(StatusCode::UNAUTHORIZED); }
    let setup = gate.setup.as_ref().ok_or(StatusCode::NOT_FOUND)?;
    let _write = gate.account_writes.lock().await;
    let book = setup.book().await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let address = form.adres.as_str();
    if let Some(saved) = book.connection_settings(address).await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
        && let Some(provider) = saved.oauth_provider {
        let provider = Provider::read(&provider).map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        let session = session_token(&headers).ok_or(StatusCode::UNAUTHORIZED)?;
        return match begin_oauth(&gate, session, address, provider, !saved.smtp_enabled).await {
            Ok(response) => Ok(response),
            Err(error) => Ok(render_account_settings(setup, &book, Some(address), None, &error, true).await?.into_response()),
        };
    }
    let result = match book.imap_login(address).await {
        Ok(Some(login)) => crate::accounts::AccountBook::check_imap(&login).await,
        Ok(None) => return Err(StatusCode::NOT_FOUND),
        Err(_) => Err("Kayıtlı IMAP bağlantı bilgileri okunamadı. Bağlantı ayarlarını kontrol edin.".into()),
    };
    if let Err(error) = result {
        return Ok(render_account_settings(setup, &book, Some(address), None, &error, true).await?.into_response());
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
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let notice = match query.sonuc.as_deref() {
        Some("baglandi") => "Klasör eşleştirmeleri kaydedildi.",
        Some("kaldirildi") => "Klasör bağlantısı kaldırıldı.",
        Some("yerel") => "Yerel klasör oluşturuldu.",
        Some("yerel-silindi") => "Yerel klasör silindi.",
        Some("yenilendi") => "Klasör listesi yenilendi.",
        _ if query.ilk.is_some() => "Hesap eklendi. İsterseniz klasörlerini şimdi eşleştirin.",
        _ => "",
    };
    render_folder_settings(&gate, query.hesap.as_deref(), notice, false, query.ilk.is_some(), &[]).await.into_response()
}

fn folder_settings_url(account: &str) -> String {
    if account.is_empty() { "/ayar/klasorler".to_string() }
    else { format!("/ayar/klasorler?hesap={}", query_value(account)) }
}

async fn render_folder_settings(
    gate: &Gate, account: Option<&str>, notice: &str, error: bool, onboarding: bool,
    drafts: &[crate::accounts::FolderSelection],
) -> Result<axum::response::Html<String>, StatusCode> {
    use std::fmt::Write as _;
    let setup = gate.setup.as_ref().ok_or(StatusCode::NOT_FOUND)?;
    let book = setup.book().await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let accounts = book.addresses().await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let Some(address) = account.or_else(|| accounts.first().map(String::as_str)) else {
        return Ok(axum::response::Html(settings_document(None, notice, error, None,
            Some(ExtraSettings::Folders("<p>Klasörleri ayarlamak için <a href=\"/hesap-ekle\">bir hesap ekleyin</a>.</p>")))));
    };
    if !accounts.iter().any(|item| item == address) { return Err(StatusCode::NOT_FOUND); }
    let (local, remote) = tokio::join!(book.folder_settings(address), book.folder_choices(address));
    let local = local.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let remote = remote.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let account_fields = format!("<input type=\"hidden\" name=\"hesap\" value=\"{}\"><input type=\"hidden\" name=\"ayar\" value=\"1\">", escape_attr(address));
    let account_options = accounts.iter().map(|item| format!("<option value=\"{}\"{}>{}</option>",
        escape_attr(item), if item == address { " selected" } else { "" }, escape(item))).collect::<String>();
    let skip = if onboarding { format!("<a class=\"dugme\" href=\"/?hesap={}\">Şimdilik geç</a>", query_value(address)) } else { String::new() };
    let deletable = local.iter().filter(|folder| !folder.sabit && folder.role.is_none()).map(|folder| {
        format!("<option value=\"{}\">{}</option>", folder.id, escape(&folder.ad))
    }).collect::<String>();
    let delete_button = if deletable.is_empty() { "" } else { "<button class=\"dugme\" id=\"klasor-sil-ac\" type=\"button\" data-dialog=\"klasor-sil-dialog\" aria-haspopup=\"dialog\">Klasör sil</button>" };
    let mut html = format!("<section class=\"ayar-grubu klasor-araclar\">
        <form class=\"klasor-hesap\" method=\"get\" action=\"/ayar/klasorler\"><label for=\"klasor-hesap\">Hesap</label>
          <select id=\"klasor-hesap\" name=\"hesap\" aria-describedby=\"klasor-hesap-ipucu\">{account_options}</select>
          <span id=\"klasor-hesap-ipucu\" hidden>Hesap seçildiğinde klasör ayarları açılır.</span></form>
        <div class=\"klasor-islemleri\"><form method=\"post\" action=\"/klasor-yenile\">{account_fields}
          <button class=\"dugme\" aria-label=\"Sunucu listesini yenile\">Yenile</button></form>
          {delete_button}{skip}</div></section>");
    html.push_str("<section class=\"ayar-grubu esleme-karti\" aria-label=\"Klasör eşleştirmeleri\">");
    if remote.is_empty() {
        html.push_str("<p>Listelenen klasör yok. Yeniden denemek için listeyi yenileyin.</p>");
    } else {
        let onboarding_field = if onboarding { "<input type=\"hidden\" name=\"ilk\" value=\"1\">" } else { "" };
        let drafts: std::collections::HashMap<_, _> = drafts.iter().map(|row| (row.path.as_str(), row)).collect();
        let _ = write!(html, "<form id=\"klasor-esleme\" method=\"post\" action=\"/klasorleri-bagla\">{account_fields}{onboarding_field}
            <div class=\"esleme-listesi\"><div class=\"esleme-baslik\" aria-hidden=\"true\"><span>Sunucudaki klasör</span><span>PluriMail’deki klasör</span></div>");
        for (index, remote) in remote.iter().enumerate() {
            let path = escape(&remote.path);
            if !remote.selectable {
                let _ = write!(html, "<div class=\"esleme-satiri\"><span>{path}</span><span class=\"esleme-kapali\">Seçilemez</span></div>");
                continue;
            }
            let current = local.iter().find(|folder| folder.path.as_deref() == Some(remote.path.as_str())).map_or(0, |folder| folder.id);
            let draft = drafts.get(remote.path.as_str());
            let target = draft.map_or(current, |draft| draft.target);
            let new_name = draft.map_or("", |draft| draft.new_name.as_str());
            let _ = write!(html, "<div class=\"esleme-satiri\">
                <label for=\"yerel-{index}\">{path}</label><div class=\"esleme-hedefi\">
                <input type=\"hidden\" name=\"sunucu\" value=\"{}\">
                <input type=\"hidden\" name=\"onceki\" value=\"{current}\">
                <select id=\"yerel-{index}\" name=\"yerel\">
                <option value=\"0\">Bağlantı yok</option>", escape_attr(&remote.path));
            for folder in &local {
                let selected = if target == folder.id { " selected" } else { "" };
                let _ = write!(html, "<option value=\"{}\"{selected}>{}</option>", folder.id, escape(&folder.ad));
            }
            let selected = if target == -1 { " selected" } else { "" };
            let _ = write!(html, "<option value=\"-1\"{selected}>Yeni yerel klasör…</option></select>
                <label class=\"esleme-yeni\">Yeni yerel klasör adı
                <input name=\"yeni\" value=\"{}\"></label></div></div>", escape_attr(new_name));
        }
        html.push_str("</div>");
        if remote.iter().any(|folder| folder.selectable) {
            html.push_str("<div class=\"esleme-alt\"><button class=\"dugme birincil\" type=\"submit\">Klasörleri bağla</button></div>");
        }
        html.push_str("</form>");
    }
    html.push_str("</section>");
    if !deletable.is_empty() {
        let _ = write!(html, "<dialog id=\"klasor-sil-dialog\" aria-labelledby=\"klasor-sil-baslik\">
            <form method=\"post\" action=\"/klasor-sil\">{account_fields}
                <h2 id=\"klasor-sil-baslik\">Klasör sil</h2>
                <label for=\"silinecek-klasor\">PluriMail klasörü</label>
                <select id=\"silinecek-klasor\" name=\"klasor\" required autofocus>
                    <option value=\"\" selected disabled>Klasör seçin</option>{deletable}</select>
                <p>Seçilen PluriMail klasörü ve eşleştirmesi kaldırılır.</p>
                <div class=\"dialog-islemleri\"><button class=\"dugme\" id=\"klasor-sil-vazgec\" data-dialog-close type=\"button\">Vazgeç</button>
                    <button class=\"dugme tehlike\" type=\"submit\">Sil</button></div>
            </form></dialog>");
    }
    Ok(axum::response::Html(settings_document(None, notice, error, None, Some(ExtraSettings::Folders(&html)))))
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
    baslik: Option<String>,
    smtp_modu: Option<String>,
    smtp: Option<String>,
    smtp_port: Option<u16>,
    smtp_guvenlik: Option<Security>,
    smtp_kullanici: Option<String>,
    smtp_parola: Option<String>,
}

const RECIPIENT_HEADERS: [(&str, &str); 4] = [
    ("", "Kimden adresini elle seç"),
    ("x-original-to", "X-Original-To"),
    ("delivered-to", "Delivered-To"),
    ("x-envelope-to", "X-Envelope-To"),
];

const SENDER_SETTINGS_HELP: &str = r#"
    <details class="gonderim-yardim" id="gonderim-yardim">
      <summary>Teslimat başlıkları ve gönderim nasıl çalışır?</summary>
      <dl>
        <dt><code>X-Original-To</code></dt>
        <dd>Posta sunucusunun yönlendirme öncesi gördüğü alıcıyı gösterebilir. Şube adresini burada görüyorsanız bu başlık uygundur.</dd>
        <dt><code>Delivered-To</code></dt>
        <dd>Bir teslimat adımında kullanılan adresi gösterir. Merkez kutunun adresini de içerebilir. Yönlendirilen adresi tek satırda saklıyorsa bu başlığı seçin.</dd>
        <dt><code>X-Envelope-To</code></dt>
        <dd>Bazı sunucular SMTP teslimat adresini bu başlığa yazar. Hangi adımın adresini tuttuğunu sağlayıcınızdan veya örnek bir iletinin kaynağından doğrulayın.</dd>
      </dl>
      <p>Örneğin <code>info@sube.example</code> postası <code>info@merkez.example</code> kutusunda okunur. Seçili başlıkta tek bir bağlı gönderim adresi varsa PluriMail yanıtın <strong>Kimden</strong> alanına o adresi getirir. Başlık eksikse, tekrarlanıyorsa veya birden çok adres içeriyorsa seçim size bırakılır. Emin değilseniz <strong>Kimden adresini elle seç</strong> seçeneğini kullanın.</p>
      <p><strong>SMTP bağlantısı</strong> yanıtın hangi sunucudan gönderileceğini belirler. Merkez hesabın şube adresinden gönderim izni varsa kutunun SMTP bağlantısını seçin. Adresin kendi giriş bilgileri varsa <strong>Ayrı SMTP kullan</strong> seçeneğini seçin. Taslaklar ve gönderilen iletilerin kopyaları merkez kutuda tutulur.</p>
    </details>
"#;

fn sender_settings_url(account: &str) -> String {
    format!("/ayar/gonderim-adresleri?hesap={}", query_value(account))
}

async fn sender_settings_page(
    State(gate): State<Gate>, headers: axum::http::HeaderMap, Query(query): Query<SenderSettingsQuery>,
) -> impl IntoResponse {
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let notice = match query.kayit.as_deref() {
        Some("kaydedildi") => "Gönderim adresi kaydedildi.",
        Some("kaldirildi") => "Gönderim adresi kaldırıldı.",
        Some("baslik") => "Teslimat başlığı kaydedildi.",
        _ => "",
    };
    render_sender_settings(&gate, query.hesap.as_deref(), query.adres.as_deref(), None, notice, false).await.into_response()
}

async fn render_sender_settings(
    gate: &Gate, account: Option<&str>, editing: Option<&str>, posted: Option<&SenderSettingsForm>, notice: &str, error: bool,
) -> Result<axum::response::Html<String>, StatusCode> {
    use std::fmt::Write as _;
    let setup = gate.setup.as_ref().ok_or(StatusCode::NOT_FOUND)?;
    let book = setup.book().await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let accounts = book.addresses().await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let Some(account) = account.or_else(|| accounts.first().map(String::as_str)) else {
        return Ok(axum::response::Html(settings_document(None, notice, error, None,
            Some(ExtraSettings::Senders("<p>Gönderim adresi bağlamak için <a href=\"/hesap-ekle\">bir hesap ekleyin</a>.</p>")))));
    };
    let senders = book.senders(Some(account)).await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let primary = senders.iter().find(|sender| sender.adres == account).ok_or(StatusCode::NOT_FOUND)?;
    let base = sender_settings_url(account);
    let account_field = format!("<input type=\"hidden\" name=\"hesap\" value=\"{}\">", escape_attr(account));
    let accounts = accounts.iter().map(|address| format!("<option value=\"{}\"{}>{}</option>", escape_attr(address),
        if address == account { " selected" } else { "" }, escape(address))).collect::<String>();
    let header_options = RECIPIENT_HEADERS.iter().map(|(key, label)| format!("<option value=\"{key}\"{}>{label}</option>",
        if *key == primary.recipient_header { " selected" } else { "" })).collect::<String>();
    let mut html = format!("<form class=\"klasor-hesap\" action=\"/ayar/gonderim-adresleri\" method=\"get\">
        <label for=\"gonderim-hesap\">Posta kutusu</label><select id=\"gonderim-hesap\" name=\"hesap\">{accounts}</select>
        </form><section class=\"ayar-grubu gonderim-bolumu\"><h2>Özgün alıcıyı belirleme</h2>
        <form method=\"post\" action=\"/ayar/gonderim-adresleri\">{account_field}<input type=\"hidden\" name=\"islem\" value=\"baslik\">
        <label class=\"alan\"><span>Güvenilir teslimat başlığı</span><select name=\"baslik\" aria-describedby=\"gonderim-baslik-notu\">{header_options}</select></label>
        <p class=\"yardim\" id=\"gonderim-baslik-notu\">Bu başlığı, posta sunucusu aynı adlı dış başlıkları temizleyip teslimat adresini kendisi yazdığında seçin.</p>
        <button class=\"dugme\" type=\"submit\">Başlığı kaydet</button></form>{SENDER_SETTINGS_HELP}</section>
        <section class=\"ayar-grubu gonderim-bolumu\"><h2>Bu kutunun gönderim adresleri</h2><ul class=\"gonderim-listesi\">");
    for sender in &senders {
        let method = if !sender.gonderebilir { "Gönderim kapalı" } else if sender.ayri_smtp { "Ayrı SMTP" } else { "Kutunun SMTP bağlantısı" };
        let address = escape(&sender.adres);
        let actions = if sender.adres == account { String::new() } else {
            format!("<div class=\"klasor-islemleri\"><a class=\"dugme\" href=\"{}\">Düzenle</a>
            <form action=\"/ayar/gonderim-adresleri\" method=\"post\">{account_field}
            <input type=\"hidden\" name=\"adres\" value=\"{}\"><button class=\"dugme tehlike\" type=\"submit\" name=\"islem\" value=\"kaldir\" aria-label=\"{} gönderim adresini kaldır\">Kaldır</button></form></div>",
                escape_attr(&format!("{base}&adres={}", query_value(&sender.adres))), escape_attr(&sender.adres), escape_attr(&sender.adres))
        };
        let _ = write!(html, "<li><div><strong>{address}</strong><span class=\"yardim\">{method}</span></div>{actions}</li>");
    }
    html.push_str("</ul></section>");
    let existing = editing.and_then(|address| senders.iter().find(|sender| sender.adres == address && address != account));
    let saved = if posted.is_none() && let Some(sender) = existing.filter(|sender| sender.ayri_smtp) {
        book.sender_smtp(account, &sender.adres).await.ok().flatten()
    } else { None };
    let address = posted.and_then(|form| form.adres.as_deref()).or_else(|| existing.map(|choice| choice.adres.as_str())).unwrap_or("");
    let host = posted.and_then(|form| form.smtp.as_deref()).or_else(|| saved.as_ref().map(|login| login.host.as_str())).unwrap_or("");
    let user = posted.and_then(|form| form.smtp_kullanici.as_deref()).or_else(|| saved.as_ref().map(|login| login.user.as_str())).unwrap_or("");
    let port = posted.and_then(|form| form.smtp_port).or_else(|| saved.as_ref().map(|login| login.port)).unwrap_or(587);
    let security = posted.and_then(|form| form.smtp_guvenlik).or_else(|| saved.as_ref().map(|login| login.security)).unwrap_or(Security::StartTls);
    let separate = posted.and_then(|form| form.smtp_modu.as_deref()).map_or(saved.is_some(), |mode| mode == "ayri");
    let _ = write!(html, "<section class=\"ayar-grubu gonderim-bolumu\"><h2>{}</h2>
        <form action=\"/ayar/gonderim-adresleri\" method=\"post\" id=\"gonderim-adresi-formu\">
        {account_field}<input type=\"hidden\" name=\"islem\" value=\"ekle\">
        <label class=\"alan\"><span>Gönderim adresi</span><input name=\"adres\" type=\"email\" autocomplete=\"off\" value=\"{}\" required{}></label>
        <label class=\"alan\"><span>SMTP bağlantısı</span><select name=\"smtp_modu\">
        <option value=\"kutu\"{}>Kutunun SMTP bağlantısını kullan</option><option value=\"ayri\"{}>Ayrı SMTP kullan</option></select></label>
        <fieldset class=\"gonderim-smtp\"{}><legend>Ayrı SMTP bağlantısı</legend>
        <label class=\"alan\"><span>SMTP sunucusu</span><input name=\"smtp\" value=\"{}\" required></label>
        <label class=\"alan\"><span>SMTP bağlantı noktası</span><input name=\"smtp_port\" type=\"number\" min=\"1\" max=\"65535\" value=\"{port}\" required></label>
        <label class=\"alan\"><span>Bağlantı güvenliği</span><select name=\"smtp_guvenlik\">{}</select></label>
        <label class=\"alan\"><span>SMTP kullanıcı adı</span><input name=\"smtp_kullanici\" autocomplete=\"username\" value=\"{}\" required></label>
        <label class=\"alan\"><span>SMTP parolası</span><input name=\"smtp_parola\" type=\"password\" autocomplete=\"new-password\" required></label></fieldset>
        <button class=\"dugme birincil\" type=\"submit\">Adresi kaydet</button></form></section>",
        if existing.is_some() { "Gönderim adresini düzenle" } else { "Gönderim adresi ekle" }, escape_attr(address),
        if existing.is_some() { " readonly" } else { "" }, if separate { "" } else { " selected" },
        if separate { " selected" } else { "" }, if separate { "" } else { " hidden disabled" },
        escape_attr(host), security_options(security), escape_attr(user));
    Ok(axum::response::Html(settings_document(None, notice, error, None, Some(ExtraSettings::Senders(&html)))))
}

async fn save_sender_settings(
    State(gate): State<Gate>, headers: axum::http::HeaderMap, Form(form): Form<SenderSettingsForm>,
) -> impl IntoResponse {
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let Some(setup) = gate.setup.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
    let Ok(book) = setup.book().await else { return StatusCode::SERVICE_UNAVAILABLE.into_response(); };
    let result = match form.islem.as_str() {
        "baslik" => match form.baslik.as_deref().filter(|name| RECIPIENT_HEADERS.iter().any(|(key, _)| key == name)) {
            Some(header) => book.save_recipient_header(&form.hesap, header).await.map(|_| "baslik"),
            None => return StatusCode::BAD_REQUEST.into_response(),
        },
        "kaldir" => match form.adres.as_deref() {
            Some(address) => book.remove_sender(&form.hesap, address).await.map(|_| "kaldirildi"),
            None => return StatusCode::BAD_REQUEST.into_response(),
        },
        "ekle" => match form.sender_login() {
            Ok((address, smtp)) => book.save_sender(&form.hesap, &address, smtp.as_ref()).await.map(|_| "kaydedildi"),
            Err(error) => Err(error),
        },
        _ => return StatusCode::BAD_REQUEST.into_response(),
    };
    match result {
        Ok(saved) => (StatusCode::SEE_OTHER, [(axum::http::header::LOCATION, format!("{}&kayit={saved}", sender_settings_url(&form.hesap)))]).into_response(),
        Err(error) => render_sender_settings(&gate, Some(&form.hesap), form.adres.as_deref(), Some(&form), &error, true).await
            .map(|page| (StatusCode::UNPROCESSABLE_ENTITY, page)).into_response(),
    }
}

impl SenderSettingsForm {
    fn sender_login(&self) -> Result<(String, Option<Login>), String> {
        let address = self.adres.as_deref().unwrap_or("").trim();
        if address.len() > 254 || address.contains(['\r', '\n', '\0']) {
            return Err("Geçerli bir gönderim adresi girin.".into());
        }
        let address = address.parse::<lettre::Address>().map_err(|_| "Geçerli bir gönderim adresi girin.")?.to_string().to_lowercase();
        match self.smtp_modu.as_deref() {
            Some("kutu") => Ok((address, None)),
            Some("ayri") => {
                let host = self.smtp.as_deref().unwrap_or("").trim();
                let user = self.smtp_kullanici.as_deref().unwrap_or("").trim();
                let password = self.smtp_parola.as_deref().unwrap_or("");
                let port = self.smtp_port.unwrap_or(0);
                if host.is_empty() || user.is_empty() || password.is_empty() || port == 0 {
                    return Err("Ayrı SMTP bağlantısı için sunucuyu, bağlantı noktasını, kullanıcı adını ve parolayı girin.".into());
                }
                Ok((address, Some(Login { host: host.into(), port, security: self.smtp_guvenlik.unwrap_or_else(|| Security::smtp(port)),
                    user: user.into(), password: password.into(), oauth: None })))
            }
            _ => Err("SMTP bağlantısını seçin.".into()),
        }
    }
}

async fn folder_result(gate: &Gate, headers: &axum::http::HeaderMap, settings: bool, address: &str, result: Result<&str, String>) -> axum::response::Response {
    match result {
        Ok(status) if settings => (StatusCode::SEE_OTHER, [(axum::http::header::LOCATION,
            format!("{}&sonuc={status}", folder_settings_url(address)))]).into_response(),
        Ok(status) if wants_json(headers) => Json(serde_json::json!({"sonuc": status})).into_response(),
        Ok(_) => StatusCode::OK.into_response(),
        Err(error) if settings => match render_folder_settings(gate, Some(address), &error, true, false, &[]).await {
            Ok(page) => (StatusCode::CONFLICT, page).into_response(),
            Err(status) => status.into_response(),
        },
        Err(error) if wants_json(headers) => (StatusCode::CONFLICT, Json(serde_json::json!({"hata": error}))).into_response(),
        Err(error) => (StatusCode::CONFLICT, error).into_response(),
    }
}

async fn attachment(State(gate): State<Gate>, headers: axum::http::HeaderMap, Query(form): Query<PartQuery>) -> impl IntoResponse {
    use axum::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS};
    use tokio::io::AsyncReadExt;

    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let Some(setup) = gate.setup.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
    let Some(config) = gate.config.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
    let Ok(limits) = crate::config::limits(config) else { return StatusCode::SERVICE_UNAVAILABLE.into_response(); };
    if form.boyut.is_some_and(|size| size as u64 > limits.attach_bytes) {
        return axum::response::Html("<p>Ek çok büyük.</p>").into_response();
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
            return (StatusCode::PAYLOAD_TOO_LARGE, "Ek çok büyük.").into_response();
        };
        (name, kind, bytes.len() as u64, axum::body::Body::from(bytes), false)
    } else if let Some(name) = form.ad {
        let (kind, bytes) = match crate::mime::attachment_limited(&letter.body, &name, limits.attach_bytes) {
            Ok(Some(part)) => part,
            Ok(None) => return StatusCode::NOT_FOUND.into_response(),
            Err(()) => return (StatusCode::PAYLOAD_TOO_LARGE, "Ek çok büyük.").into_response(),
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
            Err("büyük") => return (StatusCode::PAYLOAD_TOO_LARGE, "Ek çok büyük.").into_response(),
            Err("geçerlilik") => return StatusCode::CONFLICT.into_response(),
            Err(_) => return StatusCode::BAD_GATEWAY.into_response(),
        };
        let inline = form.iceride && part.cid.is_some() && crate::mime::media_is_image(&part.kind);
        let stream = futures_util::stream::try_unfold(file, |mut file| async {
            let mut chunk = vec![0; 65536];
            let size = file.read(&mut chunk).await?;
            chunk.truncate(size);
            Ok::<_, std::io::Error>((size != 0).then_some((chunk, file)))
        });
        (part.name.unwrap_or_else(|| "ek".into()), part.kind, size, axum::body::Body::from_stream(stream), inline)
    };
    let disposition = if inline { "inline" } else { "attachment" };
    let filename = percent_encoding::utf8_percent_encode(&name, percent_encoding::NON_ALPHANUMERIC);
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
}

impl ReadingParts {
    fn attachments_html(&self) -> String {
        if self.files.is_empty() { return String::new(); }
        let links = self.files.iter().map(|file| format!(
            "<li><a href=\"{}\" download=\"{}\" data-ek-id=\"{}\"><span>{}</span><span class=\"ek-indir\">İndir</span></a></li>",
            escape_attr(&file.url), escape_attr(&file.ad), escape_attr(&file.id), escape(&file.ad),
        )).collect::<String>();
        format!("<section class=\"ekler\" aria-label=\"Ekler\"><span>Ekler ({})</span><ul>{links}</ul></section>", self.files.len())
    }
}

fn display_parts(content: &str, parts: Option<&str>, account: &str, folder: &str, uid: u32, validity: i64, load_images: bool) -> ReadingParts {
    if content.is_empty() { return ReadingParts::default(); }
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
            files.push(ReadingFile { id: format!("p:{}", part.section), ad: part.name.unwrap_or_else(|| "ek".into()), url: href });
        }
    }
    for (index, (ad, _, _)) in crate::mime::packed_attachments(packed).enumerate() {
        let url = format!("/ek?hesap={}&klasor={}&mektup={uid}&gecerlilik={validity}&paket={index}", query_value(account), query_value(folder));
        files.push(ReadingFile { id: format!("e:{index}"), ad, url });
    }
    ReadingParts { body: crate::html::show(&body, load_images), files }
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
    let page = match page_context(&gate, query.hesap.as_deref()).await {
        Ok(page) => page,
        Err(status) => return status.into_response(),
    };
    let scope = query.scope(&page);
    let source = query.selected(&page, scope);
    let options = ListOptions::new(&query);
    let (folders, result, opened, total_unread) = match (&page.book, &page.mail) {
        (Some(book), Some(mail)) if !page.rows.is_empty() => {
            let folders = async {
                match scope.account.or_else(|| source.map(|letter| letter.account)) {
                    Some(account) if !account.is_empty() => book.folder_settings(account).await,
                    _ => Ok(Vec::new()),
                }
            };
            let rows = options.load(mail, scope);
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
        "yildiz": row.flags.split(',').any(|flag| flag == "flagged"), "okundu": row.flags.split(',').any(|flag| flag == "seen")
    })).collect::<Vec<_>>();
    let navigation = if scope.account.is_some() { folders.iter().map(|folder| serde_json::json!({
        "ad": folder.ad, "rol": folder.role, "bagli": folder.path.is_some()
    })).collect::<Vec<_>>() } else { Vec::new() };
    let trash = folders.iter().find(|folder| folder.role.as_deref() == Some("cop")).and_then(|folder| folder.path.as_deref());
    let drafts = folders.iter().find(|folder| folder.role.as_deref() == Some("taslak")).and_then(|folder| folder.path.as_deref());
    let destinations = folders.iter().filter(|folder| folder.path.as_ref().is_some_and(|path|
        opened.as_ref().is_none_or(|(current, _)| current != path))).map(|folder| &folder.ad).collect::<Vec<_>>();
    let selected = opened.as_ref().zip(source).map(|((path, letter), source)| serde_json::json!({
        "hesap": source.account, "klasor": path, "uid": source.uid.to_string(), "gecerlilik": letter.validity.to_string(), "cop": trash,
        "kimden": letter.sender, "konu": letter.subject, "tarih": letter.sent, "taslak": drafts == Some(path.as_str()),
        "yildiz": letter.flags.split(',').any(|flag| flag == "flagged"), "okundu": letter.flags.split(',').any(|flag| flag == "seen")
    }));
    let body = opened.as_ref().map(|(_, letter)| letter.body.as_str()).unwrap_or_default();
    let display = match (&opened, source) {
        (Some((path, letter)), Some(source)) => display_parts(body, letter.parts.as_deref(), source.account, path, source.uid, letter.validity, letter.load_images),
        _ => ReadingParts::default(),
    };
    Json(serde_json::json!({"hesaplar": page.rows.iter().map(|(address, status)| serde_json::json!({"adres": address, "durum": status})).collect::<Vec<_>>(),
        "klasorler": navigation, "tasi_hedefleri": destinations, "mektuplar": letters,
        "govde": crate::html::split_attachments(body).1, "govde_html": display.body, "ekler": display.files,
        "gorunum": if scope.account.is_none() { "tum-gelen" } else { "hesap" }, "secili_hesap": scope.account.unwrap_or_default(),
        "secili_klasor": scope.folder, "tum_gelen_okunmamis": total_unread, "mektup_erisilemiyor": query.mektup.is_some() && opened.is_none(),
        "sayfa": result.page, "sayfa_sayisi": result.pages, "secili_mektup": selected})).into_response()
}

async fn box_body(State(gate): State<Gate>, headers: axum::http::HeaderMap, Query(query): Query<AccountQuery>) -> impl IntoResponse {
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let Ok(page) = page_context(&gate, query.hesap.as_deref()).await else { return StatusCode::SERVICE_UNAVAILABLE.into_response(); };
    let source = query.selected(&page, query.scope(&page));
    let (Some(mail), Some(source)) = (&page.mail, source) else { return StatusCode::NOT_FOUND.into_response(); };
    let Some(book) = page.book.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
    let Ok(Some((path, mut letter))) = source.open(mail, book).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if letter.body.is_empty() && letter.validity > 0 {
        let Some(loaded) = fetch_letter(mail, source.account, &path, letter.validity, source.uid).await else {
            return StatusCode::BAD_GATEWAY.into_response();
        };
        letter = loaded;
    }
    let display = display_parts(&letter.body, letter.parts.as_deref(), source.account, &path, source.uid, letter.validity, letter.load_images);
    Json(serde_json::json!({"govde_html": display.body, "ekler": display.files})).into_response()
}

async fn app_page(State(gate): State<Gate>, headers: axum::http::HeaderMap) -> impl IntoResponse {
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    axum::response::Html(include_str!("../../../web/dist/index.html")).into_response()
}

async fn app_asset(State(gate): State<Gate>, headers: axum::http::HeaderMap, axum::extract::Path(name): axum::extract::Path<String>) -> impl IntoResponse {
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    if name != "index.js" { return StatusCode::NOT_FOUND.into_response(); }
    ([(axum::http::header::CONTENT_TYPE, "text/javascript")], include_str!("../../../web/dist/assets/index.js")).into_response()
}

async fn home(
    State(gate): State<Gate>,
    headers: axum::http::HeaderMap,
    uri: axum::http::Uri,
) -> impl IntoResponse {
    let parts: PagePartQuery = serde_html_form::from_str(uri.query().unwrap_or_default()).unwrap_or_default();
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
    let Query(query) = match Query::<AccountQuery>::try_from_uri(&uri) {
        Ok(query) => query,
        Err(error) => return error.into_response(),
    };
    if let Some(part) = part {
        return page_part(&gate, &query, part).await.into_response();
    }
    if authenticated {
        let notice = match query.sonuc.as_deref() {
            Some("taslak") => "Taslak kaydedildi.".to_string(),
            Some("taslak_hedef_yok") => "Taslaklar için bir sunucu klasörü bağlayın.".to_string(),
            Some("hesap-eklendi") => "Hesap eklendi.".to_string(),
            Some("klasorler-baglandi") => "Klasör eşleştirmeleri kaydedildi.".to_string(),
                Some("gitti") => "Gönderildi.".to_string(),
                Some("sirada") => "İleti gönderim kuyruğunda.".to_string(),
                Some("kopyasiz") => "İleti gönderildi. Gönderilen klasörüne henüz kopyalanmadı.".to_string(),
                Some("kopya_inceleme") => "İleti gönderildi. Gönderilen klasöründeki kopyayı kontrol edin.".to_string(),
                Some("izin_gerekli") => "İleti kuyrukta bekliyor. Ayarlar → Hesaplar’dan posta hesabını yeniden bağlayın.".to_string(),
                Some("belirsiz") => "Posta sunucusunun iletiyi kabul edip etmediği doğrulanamadı. Yeniden göndermeden önce Gönderilen klasörünü kontrol edin.".to_string(),
                Some("bos") => "Alıcıyı ve ileti metnini kontrol edin.".to_string(),
                Some("salt_alim") => "Bu hesap yalnızca posta alabiliyor.".to_string(),
                Some("tasindi") => "Taşındı.".to_string(),
                Some("silindi") => "Silindi.".to_string(),
                Some("geri") => "Geri yüklendi.".to_string(),
                Some("kaldi") => "İşlem tamamlanamadı.".to_string(),
                _ => String::new(),
        };
        return accounts_page(&gate, &notice, &Filled::default(), &query)
            .await
            .into_response();
    }
    match gate.setup.as_ref() {
        Some(setup) => match setup.ready().await {
            Ok(true) if setup.runtime_ready() => axum::response::Html(login_page(false)).into_response(),
            Ok(true) => (StatusCode::SERVICE_UNAVAILABLE, "PluriMail hazırlanıyor.").into_response(),
            Ok(false) => axum::response::Html(install_page(None)).into_response(),
            Err(error) => (StatusCode::SERVICE_UNAVAILABLE, format!("PluriMail hazır değil. {error}")).into_response(),
        },
        None => axum::response::Html(install_page(None)).into_response(),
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
    headers: axum::http::HeaderMap,
    Form(form): Form<LoginForm>,
) -> impl IntoResponse {
    let Some(setup) = gate.setup.as_ref() else {
        return (StatusCode::NOT_FOUND, "giriş yok").into_response();
    };
    if !setup.runtime_ready() { return StatusCode::SERVICE_UNAVAILABLE.into_response(); }
    let addr = client_ip(connect.0.ip(), gate.trusted_proxy, &headers).to_string();
    let locked = gate.fails.lock().await.get(&addr).is_some_and(|(count, at)| {
        *count >= 5 && at.elapsed() < Duration::from_secs(15 * 60)
    });
    if locked { return axum::response::Html(login_page(true)).into_response(); }
    let unlocked = setup.unlock(&form.parola).await;
    if unlocked.as_ref().is_err_and(|error| error.as_str() == "parola işlemleri yoğun") {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    }
    if unlocked.is_err() {
        if !locked {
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
        }
        return axum::response::Html(login_page(true)).into_response();
    }
    gate.fails.lock().await.remove(&addr);
    start_session(&gate).await
}

fn new_session_token() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| "Oturum oluşturulamadı.".to_string())?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

async fn start_session(gate: &Gate) -> axum::response::Response {
    let token = match new_session_token() {
        Ok(token) => token,
        Err(error) => return (StatusCode::INTERNAL_SERVER_ERROR, error).into_response(),
    };
    let desktop = gate.is_desktop();
    let mut sessions = gate.sessions.lock().await;
    if desktop {
        #[cfg(feature = "masaustu")]
        if let Err(error) = desktop::remember(gate) {
            return (StatusCode::INTERNAL_SERVER_ERROR, error).into_response();
        }
        sessions.clear();
    } else {
        sessions.retain(|(_, started)| started.elapsed() < SESSION_AGE);
        if sessions.len() == 4 { sessions.pop_front(); }
    }
    sessions.push_back((token.clone(), Instant::now()));
    session_redirect(session_cookie(gate, &token, (!desktop).then_some(SESSION_AGE.as_secs())))
}

fn session_redirect(cookie: String) -> axum::response::Response {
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
}

async fn leave(State(gate): State<Gate>, headers: axum::http::HeaderMap) -> impl IntoResponse {
    let token = session_token(&headers);
    let desktop = gate.is_desktop();
    if desktop || token.is_some() {
        let _write = if desktop { Some(gate.account_writes.lock().await) } else { None };
        let mut sessions = gate.sessions.lock().await;
        #[cfg(feature = "masaustu")]
        if desktop && let Err(error) = desktop::forget(&gate) {
            return (StatusCode::INTERNAL_SERVER_ERROR, error).into_response();
        }
        sessions.retain(|(item, _)| !desktop && Some(item.as_str()) != token);
        drop(sessions);
        gate.oauth_requests.lock().await.retain(|_, request| !desktop && Some(request.session.as_str()) != token);
    }
    session_redirect(session_cookie(&gate, "", Some(0)))
}

async fn install(
    State(gate): State<Gate>,
    Form(form): Form<InstallForm>,
) -> impl IntoResponse {
    let Some(setup) = gate.setup.as_ref() else {
        return (StatusCode::NOT_FOUND, "kurulum yok").into_response();
    };
    match setup.create(&form.bir, &form.iki).await {
        Ok(()) if gate.is_desktop() => start_session(&gate).await,
        Ok(()) => axum::response::Html(install_page(Some(true))).into_response(),
        Err(error) if error == "parolalar aynı değil" => axum::response::Html(install_page(Some(false))).into_response(),
        Err(error) if error == "kurulum tamamlanmış" => (StatusCode::CONFLICT, "Kurulum zaten tamamlandı.").into_response(),
        Err(error) if error == "parola işlemleri yoğun" => StatusCode::TOO_MANY_REQUESTS.into_response(),
        Err(_) => (StatusCode::SERVICE_UNAVAILABLE, "Kurulum tamamlanamadı.").into_response(),
    }
}

fn login_page(error: bool) -> String {
    let notice = if error {
        "<p class=\"form-not hata\" id=\"giris-hatasi\" role=\"alert\">PluriMail’e giriş yapılamadı. Parolanızı kontrol edin.</p>"
    } else { "" };
    include_str!("giris.html").replace("{{surum}}", APP_VERSION)
        .replace("{{not}}", notice)
        .replace("{{durum}}", if error { " aria-invalid=\"true\" aria-describedby=\"giris-hatasi\"" } else { "" })
}

fn install_page(result: Option<bool>) -> String {
    let finished = result == Some(true);
    let error = result == Some(false);
    include_str!("kurulum.html")
        .replace("{{surum}}", APP_VERSION)
        .replace("{{baslik}}", if finished { "Kurulum tamam." } else { "Uygulama parolası oluştur" })
        .replace("{{form-gizli}}", if finished { " hidden" } else { "" })
        .replace("{{sonuc-gizli}}", if finished { "" } else { " hidden" })
        .replace("{{not}}", if error { "<p class=\"form-not hata\" id=\"kur-hata\" role=\"alert\">Parolalar aynı değil. İki alana aynı parolayı yazın.</p>" } else { "" })
        .replace("{{durum}}", if error { " aria-invalid=\"true\" aria-describedby=\"kur-hata\"" } else { "" })
}

#[derive(Deserialize)]
struct AddQuery {
    adres: Option<String>,
}

async fn add_page(State(gate): State<Gate>, headers: axum::http::HeaderMap, Query(query): Query<AddQuery>) -> impl IntoResponse {
    if !known(&gate, &headers).await {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if let Some(address) = query.adres.as_deref().map(str::trim).filter(|address| account_domain(address).is_some()) {
        return discover_account(&gate, address).await;
    }
    accounts_page(&gate, "", &Filled { open: true, ..Filled::default() }, &AccountQuery::default())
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
    if account_domain(address).is_none() {
        return accounts_page(&gate, "adres yok", &Filled::default(), &AccountQuery::default()).await.into_response();
    }
    discover_account(&gate, address).await
}

async fn discover_account(gate: &Gate, address: &str) -> axum::response::Response {
    let Some(domain) = account_domain(address) else { return StatusCode::BAD_REQUEST.into_response(); };
    let profile = crate::accounts::profile(domain);
    let found = crate::accounts::lookup(domain).await;
    let notice = match (&found, &profile) {
        (_, Some(profile)) if profile.oauth == Some(Provider::Microsoft) =>
            "Microsoft hesabınız için Outlook ayarlarında IMAP erişimini açın ve Microsoft ile bağlanın.".to_owned(),
        (_, Some(profile)) if profile.name == "Yandex" =>
            "Yandex sunucuları bulundu. IMAP erişimini açıp Yandex ile bağlanın veya posta uygulama parolası kullanın.".into(),
        (_, Some(profile)) if profile.application_password =>
            format!("{} sunucuları bulundu. Parolayla bağlanacaksanız sağlayıcının uygulama parolasını kullanın.", profile.name),
        (Ok(found), _) if found.imap.is_some() && found.smtp.is_some() =>
            "Sunucular bulundu. Posta parolasını girip hesabı bağlayın.".into(),
        (Ok(found), _) if found.imap.is_some() || found.smtp.is_some() =>
            "Sunucu ayarlarının bir kısmı bulundu. Eksik alanları doldurun.".into(),
        _ => "IMAP ve SMTP ayarları bulunamadı. Sunucu bilgilerini elle girin.".into(),
    };
    let filled = Filled::discovered(address, profile.as_ref(), found.ok());
    accounts_page(gate, &notice, &filled, &AccountQuery::default()).await.into_response()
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
    #[cfg(feature = "masaustu")]
    returned: Option<OAuthReturn>,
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
    if account_domain(address).is_none() { return (StatusCode::BAD_REQUEST, "Geçerli bir e-posta adresi girin.").into_response(); }
    match begin_oauth(&gate, session, address, form.saglayici, form.salt_alim.as_deref() == Some("1")).await {
        Ok(response) => response,
        Err(error) => oauth_account_notice(&gate, address, form.saglayici, &error).await,
    }
}

async fn begin_oauth(gate: &Gate, session: &str, address: &str, provider: Provider, receive_only: bool) -> Result<axum::response::Response, String> {
    let app = gate.oauth_app(provider)?;
    let state = crate::accounts::oauth_nonce()?;
    let verifier = crate::accounts::oauth_nonce()?;
    let location = app.authorization(provider, address, &state, &verifier, receive_only);
    let mut requests = gate.oauth_requests.lock().await;
    requests.retain(|_, request| request.started.elapsed() < OAUTH_AGE
        && (request.session != session || request.address != address));
    if requests.len() >= 32 { return Err("Bekleyen yetkilendirme sayısı doldu. Birkaç dakika sonra yeniden deneyin.".into()); }
    #[cfg(feature = "masaustu")]
    let desktop = gate.is_desktop().then(|| masaustu_oauth::waiting_page(address, provider, &state, &location));
    requests.insert(state, OAuthRequest {
        session: session.into(), address: address.into(), provider, app, verifier, started: Instant::now(), receive_only,
        #[cfg(feature = "masaustu")]
        returned: None,
    });
    #[cfg(feature = "masaustu")]
    if let Some(response) = desktop { return Ok(response); }
    Ok(axum::response::Redirect::to(&location).into_response())
}

#[derive(Deserialize)]
struct OAuthReturn {
    state: String,
    code: Option<String>,
    error: Option<String>,
}

async fn oauth_return(Query(form): Query<OAuthReturn>) -> axum::response::Response {
    if form.state.len() != 43 || form.code.as_ref().is_some_and(|code| code.len() > 8192) { return StatusCode::BAD_REQUEST.into_response(); }
    let error = match form.error.as_deref() { Some("access_denied") => "access_denied", Some(_) => "provider_error", None => "" };
    let html = format!(r#"<!doctype html><html lang="tr"><meta charset="utf-8"><title>PluriMail posta izni</title>
        <form method="post" action="/oauth/donus"><input type="hidden" name="state" value="{}">
        <input type="hidden" name="code" value="{}"><input type="hidden" name="error" value="{error}">
        <button type="submit">PluriMail’e dön</button></form>
        <script>history.replaceState(null, "", "/oauth/donus"); document.forms[0].submit();</script></html>"#,
        escape_attr(&form.state), escape_attr(form.code.as_deref().unwrap_or_default()));
    ([("cache-control", "no-store"), ("referrer-policy", "no-referrer")], axum::response::Html(html)).into_response()
}

async fn oauth_finish(State(gate): State<Gate>, headers: axum::http::HeaderMap, Form(form): Form<OAuthReturn>) -> axum::response::Response {
    let Some(session) = session_token(&headers) else { return StatusCode::UNAUTHORIZED.into_response(); };
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let request = {
        let mut requests = gate.oauth_requests.lock().await;
        requests.retain(|_, request| request.started.elapsed() < OAUTH_AGE);
        if requests.get(&form.state).is_some_and(|request| request.session == session) { requests.remove(&form.state) } else { None }
    };
    let Some(request) = request else {
        return (StatusCode::BAD_REQUEST, "Bu posta izni isteği geçersiz veya süresi dolmuş. Hesap ekleme ekranından yeniden başlayın.").into_response();
    };
    complete_oauth(&gate, request, form).await
}

async fn complete_oauth(gate: &Gate, request: OAuthRequest, form: OAuthReturn) -> axum::response::Response {
    let outcome: Result<String, String> = async {
        match form.error.as_deref() {
            Some("access_denied") => return Err("Posta erişimi izni verilmedi.".into()),
            Some(error) if !error.is_empty() => return Err("Sağlayıcı yetkilendirmeyi tamamlayamadı.".into()),
            _ => {}
        }
        let code = form.code.as_deref().filter(|code| !code.is_empty() && code.len() <= 8192).ok_or("Sağlayıcı yetki kodu vermedi.")?;
        let tokens = request.app.exchange(request.provider, &request.address, code, &request.verifier).await?;
        let setup = gate.setup.as_ref().ok_or("Kurulum yok.")?;
        let _write = gate.account_writes.lock().await;
        if !session_valid(gate, &request.session).await { return Err("PluriMail oturumunun süresi doldu.".into()); }
        let book = setup.book().await?;
        let address = &request.address;
        let first = book.connection(address).await?.is_none();
        let desktop_client = gate.is_desktop().then_some(request.app.client_id.as_str());
        book.add_oauth(address, request.provider, tokens, request.receive_only, desktop_client).await?;
        let folders_bound = refresh_added_account(setup, &book, address, first).await;
        Ok(if !first { format!("{}&sonuc=baglandi", account_settings_url(address)) }
            else if folders_bound { format!("/?hesap={}&sonuc=hesap-eklendi", query_value(address)) }
            else { format!("{}&ilk=1", folder_settings_url(address)) })
    }.await;
    match outcome {
        Ok(location) => axum::response::Redirect::to(&location).into_response(),
        Err(error) => oauth_account_notice(gate, &request.address, request.provider, &error).await,
    }
}

async fn oauth_account_notice(gate: &Gate, address: &str, provider: Provider, error: &str) -> axum::response::Response {
    let profile = provider.profile(address);
    let filled = Filled { oauth: Some(provider), error: true,
        ..Filled::discovered(address, Some(&profile), Some(profile.servers())) };
    accounts_page(gate, error, &filled, &AccountQuery::default()).await.into_response()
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
        "kabul" => "gitti",
        "kopya_yok" => "kopyasiz",
        "kopya_inceleme" => "kopya_inceleme",
        "izin_gerekli" => "izin_gerekli",
        "belirsiz" => "belirsiz",
        "hata" => "kaldi",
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
    let private_json = |value| ([(axum::http::header::CACHE_CONTROL, "private, no-store")], Json(value));
    let setup = gate.setup.as_ref().ok_or(StatusCode::NOT_FOUND)?;
    let mail = setup.mailbox().await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let book = setup.book().await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let mut letter = source.open(&mail).await?;
    if source.is_draft() { source.check_draft(&book).await?; }
    let (remote_headers, senders) = tokio::join!(source.headers(&book), book.senders(Some(&source.hesap)));
    let remote_headers = remote_headers?;
    let senders = senders.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let header = |name| crate::mime::header_value(&remote_headers, name);
    if source.is_draft() {
        let uid = u32::try_from(source.mektup).map_err(|_| StatusCode::BAD_REQUEST)?;
        if letter.body.is_empty() {
            letter = fetch_letter(&mail, &source.hesap, &source.klasor, source.gecerlilik, uid).await
                .ok_or(StatusCode::BAD_GATEWAY)?;
        }
        let display = display_parts(&letter.body, letter.parts.as_deref(), &source.hesap, &source.klasor, uid, source.gecerlilik, false);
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
            "govde_html": display.body, "ekler": display.files, "bildirim": !header("disposition-notification-to").is_empty(),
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
            if error == "geçerlilik" { StatusCode::CONFLICT } else { StatusCode::BAD_GATEWAY }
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
            } else { axum::response::Html("<p>Ek çok büyük.</p>").into_response() };
        }
        Err(ComposeError::Invalid) => return StatusCode::BAD_REQUEST.into_response(),
    };
    if [&form.kime, &form.kopya, &form.gizli, &form.konu, &form.hesap, &form.kimden].iter().any(|value| value.contains(['\r', '\n', '\0'])) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    if form.hesap.trim().is_empty() { return axum::response::Html("<p>hesap seçilmedi</p>").into_response(); }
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
        if source.open(&mail).await.is_err() { return send_result(&headers, &address, "kaynak_yok", None); }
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
            return send_result(&headers, &address, if error == "büyük" { "ek_buyuk" } else { "kaynak_ek_yok" }, None);
        }
    }
    let copy = form.kopya.trim();
    let hidden = form.gizli.trim();
    if draft_folder.is_none() && ((form.govde.trim().is_empty() && form.ekler.is_empty())
        || crate::outbound::recipients(&format!("To: {}\r\nCc: {copy}\r\nBcc: {hidden}\r\n\r\n", form.kime.trim())).is_empty()) {
        return send_result(&headers, &address, "bos", None);
    }
    let subject = if form.konu.trim().is_empty() { "(konu yok)".to_string() } else { form.konu.trim().to_string() };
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
    let scope = ListScope {
        account: (form.gorunum.as_deref() != Some("tum-gelen")).then_some(form.hesap.as_str()),
        folder: form.gorunum_klasor.as_deref().unwrap_or("Gelen Kutusu"),
    };
    let query = AccountQuery { ara: form.ara, sirala: form.sirala, sayfa: form.sayfa, suz: form.suz, ..AccountQuery::default() };
    let options = ListOptions::new(&query);
    let Ok(uid) = u32::try_from(form.mektup) else { return StatusCode::BAD_REQUEST.into_response(); };
    let validity = match form.gecerlilik {
        Some(validity) => Some(validity),
        None => mail.validity_of(&form.hesap, folder, form.mektup).await.ok(),
    };
    let location = LetterSource { account: &form.hesap, folder, uid, validity, remote: true }.address(scope, options, options.page);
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
    let scope = match (&form.hesap, &form.klasor, form.gorunum.as_deref()) {
        (None, None, Some("tum-gelen")) => crate::mailbox::ReadScope::Inboxes,
        (Some(account), Some(folder), None) if !account.trim().is_empty() && !folder.is_empty() && !folder.contains(['\r', '\n', '\0']) => {
            crate::mailbox::ReadScope::Folder { account: account.trim(), local: folder }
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
    let target = form.hedef.as_str();
    if let Err(status) = letter_source(account, folder, form.gecerlilik) { return status.into_response(); }
    if !imap_number(form.mektup) || target.trim().is_empty() || target.contains(['\r', '\n', '\0']) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let Some(setup) = gate.setup.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
    let Ok(book) = setup.book().await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response(); };
    let resolved = match form.hedef_turu.as_deref() {
        Some(role @ ("arsiv" | "gereksiz")) => book.role_path(account, role).await
            .map(|path| path.filter(|mapped| mapped == target)),
        Some("yerel") => book.local_path(account, target).await,
        None => match book.local_path(account, target).await {
            Ok(Some(path)) => Ok(Some(path)),
            Ok(None) => book.server_available(account, target).await.map(|available| available.then(|| target.to_string())),
            Err(error) => Err(error),
        },
        _ => return StatusCode::BAD_REQUEST.into_response(),
    };
    let resolved = match resolved {
        Ok(Some(path)) => path,
        Ok(None) => return (StatusCode::CONFLICT, "Taşıma hedefini klasör ayarlarından bağlayın.").into_response(),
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
    let result = book.add_local_folder(address, ad).await.map(|_| "yerel");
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
        Err(error) if wants_json(&headers) => (StatusCode::CONFLICT, Json(serde_json::json!({"hata": error}))).into_response(),
        Err(error) => match render_folder_settings(&gate, Some(address), &error, true, form.ilk.is_some(), &selections).await {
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
    let text = if let Some(validity) = form.gecerlilik {
        mail.open_letter_at(&form.hesap, &form.klasor, form.mektup, Some(validity)).await.ok().flatten()
            .map(|letter| letter.body).filter(|body| !body.is_empty())
    } else {
        mail.body_of(&form.hesap, &form.klasor, form.mektup).await.ok().flatten()
    };
    let Some(text) = text else { return StatusCode::NOT_FOUND.into_response(); };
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
    let folder = form.klasor.as_str();
    if account.is_empty() || folder.is_empty() || folder.contains(['\r', '\n', '\0']) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let Some(setup) = gate.setup.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
    let Ok(mail) = setup.mailbox().await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response(); };
    match mail.trash_folder_locally(account, folder, form.onay.as_deref()).await {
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
    let Ok(Some(trash)) = book.trash_folder(address).await else { return StatusCode::CONFLICT.into_response(); };
    if trash != source { return StatusCode::CONFLICT.into_response(); }
    let Ok(origin) = mail.restore_origin(address, source, form.gecerlilik, form.mektup).await else { return StatusCode::SERVICE_UNAVAILABLE.into_response(); };
    let Some(origin) = origin else { return StatusCode::NOT_FOUND.into_response(); };
    let target = if origin.is_empty() {
        let Ok(Some(inbox)) = book.role_path(address, "gelen").await else {
            return (StatusCode::CONFLICT, "Gelen Kutusu için bir sunucu klasörü bağlayın.").into_response();
        };
        inbox
    } else { origin };
    if target == source || !matches!(book.server_available(address, &target).await, Ok(true)) {
        return (StatusCode::CONFLICT, "Geri yükleme hedefi sunucuda bulunamadı.").into_response();
    }
    let login = match book.imap_login(address).await {
        Ok(Some(login)) => login,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let moved = crate::engine::move_with_login(&login, &mail, address, source, form.gecerlilik, form.mektup, &target).await.is_ok();
    let word = if moved { "geri" } else { "kaldi" };
    (StatusCode::SEE_OTHER, [(axum::http::header::LOCATION, format!("/?hesap={}&klasor={}&sonuc={word}", query_value(address), query_value(TRASH_FOLDER_LABEL)))]).into_response()
}

async fn empty_trash(State(gate): State<Gate>, headers: axum::http::HeaderMap, body: axum::body::Body) -> impl IntoResponse {
    if !known(&gate, &headers).await { return StatusCode::UNAUTHORIZED.into_response(); }
    let Ok(bytes) = axum::body::to_bytes(body, 64 * 1024).await else { return StatusCode::BAD_REQUEST.into_response(); };
    let Ok(form) = form_from::<EmptyTrashForm>(&bytes) else { return StatusCode::BAD_REQUEST.into_response(); };
    let Some(setup) = gate.setup.as_ref() else { return StatusCode::NOT_FOUND.into_response(); };
    let Ok(book) = setup.book().await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response(); };
    let Ok(cop) = book.trash_folder(&form.adres).await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response(); };
    let Some(cop) = cop else { return StatusCode::NOT_FOUND.into_response(); };
    if cop != form.cop { return StatusCode::CONFLICT.into_response(); }
    let Ok(mail) = setup.mailbox().await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response(); };
    let word = if let Ok(Some(login)) = book.imap_login(&form.adres).await
        && crate::engine::empty_folder(&login, &mail, &form.adres, &cop).await.is_ok() { "silindi" } else { "kaldi" };
    (StatusCode::SEE_OTHER, [(axum::http::header::LOCATION, format!("/?hesap={}&klasor={}&sonuc={word}", query_value(&form.adres), query_value(TRASH_FOLDER_LABEL)))]).into_response()
}

async fn drop_account(
State(gate): State<Gate>,
headers: axum::http::HeaderMap,
Form(form): Form<FindForm>,
) -> impl IntoResponse {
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
                "hesap silindi"
            }
            Err(_) => "silinemedi",
        }
    }
    Err(_) => "anahtar yok",
};
accounts_page(&gate, notice, &Filled::default(), &AccountQuery::default())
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
    let Some(domain) = account_domain(address) else {
        return accounts_page(&gate, "adres yok", &Filled::default(), &AccountQuery::default()).await.into_response();
    };
    if let Some(profile) = crate::accounts::profile(domain) && profile.oauth == Some(Provider::Microsoft) {
        let error = "Bu hesap için Microsoft ile bağlan düğmesini kullanın.";
        if wants_json(&headers) { return (StatusCode::UNPROCESSABLE_ENTITY, Json(serde_json::json!({"hata": error}))).into_response(); }
        return oauth_account_notice(&gate, address, Provider::Microsoft, error).await;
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
        return accounts_page(&gate, "kurulum yok", &Filled::default(), &AccountQuery::default()).await.into_response();
    };
    let _write = gate.account_writes.lock().await;
    let book = match setup.book().await {
        Ok(book) => book,
        Err(_) => return accounts_page(&gate, "anahtar yok", &Filled::default(), &AccountQuery::default()).await.into_response(),
    };
    let first_connection = matches!(book.connection(address).await, Ok(None));
    let configured = form.imap_guvenlik.is_some() || form.smtp_guvenlik.is_some() || form.salt_alim.is_some()
        || form.smtp_kullanici.is_some() || form.smtp_parola.is_some();
    let result = if configured {
        match form.logins() {
            Ok((imap, smtp)) => book.add_configured(address, &imap, smtp.as_ref()).await,
            Err(error) => Err(error),
        }
    } else {
        let Some(port) = form.smtp_port else { return StatusCode::BAD_REQUEST.into_response(); };
        book.add(address, &form.imap, i32::from(form.imap_port), &form.smtp,
            i32::from(port), &form.kullanici, &form.parola).await
            .map_err(|_| "Bağlantı kurulamadı. Sunucu bilgilerini ve posta parolasını kontrol edin.".to_string())
    };
    if let Err(error) = result {
        if configured && wants_json(&headers) {
            return (StatusCode::UNPROCESSABLE_ENTITY, Json(serde_json::json!({"hata": error}))).into_response();
        }
        return accounts_page(&gate, &error, &Filled { error: true, ..filled }, &AccountQuery::default()).await.into_response();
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
    error: bool,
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

fn security_options(selected: Security) -> String {
    [(Security::Tls, "TLS"), (Security::StartTls, "STARTTLS"), (Security::Plain, "Şifreleme yok")]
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
}

const ALL_INBOXES: &str = "Tüm Gelen Kutuları";

#[derive(Clone, Copy)]
struct ListScope<'a> {
    account: Option<&'a str>,
    folder: &'a str,
}

#[derive(Clone, Copy)]
struct LetterSource<'a> {
    account: &'a str,
    folder: &'a str,
    uid: u32,
    validity: Option<i64>,
    remote: bool,
}

impl<'a> LetterSource<'a> {
    fn from_row(row: &'a crate::mailbox::ListedLetter) -> Option<Self> {
        Some(Self { account: &row.account, folder: &row.folder, uid: u32::try_from(row.uid).ok()?, validity: Some(row.validity), remote: true })
    }

    async fn open(self, mail: &crate::mailbox::Box, book: &crate::accounts::AccountBook) -> Result<Option<(String, crate::mailbox::LetterHead)>, String> {
        let path = if self.remote {
            self.folder.to_string()
        } else {
            let Some(path) = book.local_path(self.account, self.folder).await? else { return Ok(None); };
            path
        };
        Ok(mail.open_letter_at(self.account, &path, i64::from(self.uid), self.validity).await?.map(|letter| (path, letter)))
    }

    fn address(self, scope: ListScope<'_>, options: ListOptions<'_>, page: usize) -> String {
        format!("{}&mektup_hesap={}&mektup_klasor={}&mektup={}&gecerlilik={}",
            options.address(scope, page),
            query_value(self.account), query_value(self.folder), self.uid, self.validity.unwrap_or_default())
    }
}

async fn page_context(gate: &Gate, chosen: Option<&str>) -> Result<PageContext, StatusCode> {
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
    Ok(PageContext { book, mail, rows, current, default_account })
}

async fn page_part(gate: &Gate, query: &AccountQuery, part: PagePart) -> Result<axum::response::Html<String>, StatusCode> {
    let page = page_context(gate, query.hesap.as_deref()).await?;
    let scope = query.scope(&page);
    let options = ListOptions::new(query);
    match part {
        PagePart::List => part_list(&page, scope, options, query.selected(&page, scope)).await,
        PagePart::Letter => {
            let source = query.selected(&page, scope);
            let reading = render_reading(&page, source, query.mektup.is_some(), true, query.tekrar.is_some(), scope, options).await?;
            Ok(axum::response::Html(format!("<article aria-label=\"okuma\">{reading}</article>")))
        }
        PagePart::Folders => {
            let (folders, _) = render_folders(&page, scope).await?;
            Ok(axum::response::Html(format!("<div class=\"folders\">{folders}</div>")))
        }
    }
}

async fn part_list(page: &PageContext, scope: ListScope<'_>, options: ListOptions<'_>, source: Option<LetterSource<'_>>) -> Result<axum::response::Html<String>, StatusCode> {
    let rows = if page.rows.is_empty() {
        crate::mailbox::ListedPage { rows: Vec::new(), page: 1, pages: 0 }
    } else {
        let mail = page.mail.as_ref().ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;
        options.load(mail, scope).await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
    };
    Ok(axum::response::Html(render_list(&rows, page, scope, options, source).await))
}

async fn render_reading(page: &PageContext, source: Option<LetterSource<'_>>, requested: bool, wait: bool, retry: bool, scope: ListScope<'_>, options: ListOptions<'_>) -> Result<String, StatusCode> {
    let (Some(book), Some(mail), Some(source)) = (&page.book, &page.mail, source) else {
        return Ok(if requested { "<p class=\"empty\">Bu ileti artık erişilebilir değil.</p>" } else { "<p class=\"empty\">Bir e-posta seçilmedi.</p>" }.into());
    };
    Ok(letter_text(mail, source, book, wait, retry, scope, options).await)
}

async fn render_folders(page: &PageContext, scope: ListScope<'_>) -> Result<(String, bool), StatusCode> {
    let (Some(book), Some(mail)) = (&page.book, &page.mail) else { return Ok((String::new(), false)); };
    let inboxes = async {
        if page.rows.is_empty() || (scope.account.is_some() && page.rows.len() < 2) { return Ok::<_, StatusCode>(String::new()); }
        let count = mail.unread_inboxes().await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        let current = if scope.account.is_none() { " aria-current=\"true\"" } else { "" };
        let badge = unread_badge(count);
        Ok(format!("<ul class=\"ortak-kutu\" aria-label=\"Ortak posta kutusu\"><li><a href=\"/?gorunum=tum-gelen\" data-rol=\"gelen\" data-gorunum=\"tum-gelen\"{current}><span class=\"klasor-adi\">{ALL_INBOXES}</span>{badge}</a></li></ul>"))
    };
    let account = async {
        let Some(account) = scope.account.filter(|account| !account.is_empty()) else { return Ok::<_, StatusCode>((String::new(), false)); };
        let (local, counts) = tokio::join!(
            book.folder_settings(account), mail.unread_all(account)
        );
        let local = local.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        let counts = counts.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        let trash = local.iter().any(|folder| folder.ad == scope.folder && folder.role.as_deref() == Some("cop") && folder.path.is_some());
        let folders = saved_folders(account, &local, scope.folder, &counts);
        Ok((format!("<div class=\"klasor-grubu\"><h2 class=\"nav-baslik\" id=\"klasorler-baslik\">Klasörler</h2><ul class=\"klasor-listesi\" aria-labelledby=\"klasorler-baslik\">{folders}</ul></div>"), trash))
    };
    let (mut folders, (account, trash)) = tokio::try_join!(inboxes, account)?;
    folders.push_str(&account);
    Ok((folders, trash))
}

async fn empty_list(letters: String, page: &PageContext, scope: ListScope<'_>, options: ListOptions<'_>) -> String {
    if !letters.is_empty() { return letters; }
    if page.rows.is_empty() {
        return "<li class=\"empty\"><p>Henüz hesap yok. Posta kutunuzu görmek için bir hesap ekleyin.</p><button class=\"dugme birincil\" type=\"button\" data-hesap-ekle>Hesap ekle</button></li>".into();
    }
    let message = if options.search.is_some() {
        "Aramanızla eşleşen ileti yok."
    } else if !options.filter.is_empty() {
        "Bu filtreye uyan ileti yok."
    } else if scope.account.is_none() {
        "Gelen kutularında ileti yok."
    } else {
        if let (Some(book), Some(account)) = (&page.book, scope.account)
            && matches!(book.local_path(account, scope.folder).await, Ok(None))
        {
            return "<li class=\"empty\">Bu klasöre henüz bir sunucu klasörü bağlanmadı.</li>".into();
        }
        "Bu klasörde e-posta yok."
    };
    format!("<li class=\"empty\">{message}</li>")
}

async fn accounts_page(gate: &Gate, notice: &str, filled: &Filled, query: &AccountQuery) -> Result<axum::response::Html<String>, StatusCode> {
    let page = page_context(gate, query.hesap.as_deref()).await?;
    let scope = query.scope(&page);
    let options = ListOptions::new(query);
    let chosen = scope.account.unwrap_or_default();
    let accounts = page.rows
        .iter()
        .map(|(address, status)| {
            let mark = if address == chosen { "true" } else { "false" };
            format!(
                "<li><a href=\"/?hesap={}\" aria-current=\"{mark}\" title=\"{}\"><i class=\"dot\" data-durum=\"{}\" aria-hidden=\"true\"></i><span><strong>{}</strong><small>{}</small></span></a></li>",
                query_value(address), escape_attr(address), escape_attr(status), escape(address), account_status(status)
            )
        })
        .collect::<String>();
    let list = async {
        match page.mail.as_ref().filter(|_| !page.rows.is_empty()) {
            Some(mail) => options.load(mail, scope).await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE),
            None => Ok(crate::mailbox::ListedPage { rows: Vec::new(), page: 1, pages: 0 }),
        }
    };
    let senders = async {
        match &page.book {
            Some(book) if !page.rows.is_empty() => book.senders(None).await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE),
            _ => Ok(Vec::new()),
        }
    };
    let (listed, (folders, trash), senders) = tokio::try_join!(list, render_folders(&page, scope), senders)?;
    let sender_options = senders.iter().map(|sender| format!(
        "<option data-hesap=\"{}\" data-adres=\"{}\" data-gonderebilir=\"{}\"></option>",
        escape_attr(&sender.hesap), escape_attr(&sender.adres), sender.gonderebilir,
    )).collect::<String>();
    let source = if query.mektup.is_some() {
        query.selected(&page, scope)
    } else {
        listed.rows.first().filter(|_| options.search.is_none()).and_then(LetterSource::from_row)
    };
    let letters = render_list(&listed, &page, scope, options, source).await;
    let reading = render_reading(&page, source, query.mektup.is_some(), false, false, scope, options).await?;
    let account_notice = if !filled.adres.trim().is_empty() || matches!(notice, "adres yok" | "kurulum yok" | "anahtar yok") { notice } else { "" };
    let account_error = filled.error || !account_notice.is_empty() && (account_notice.contains("kurulamadı") || account_notice.ends_with(" yok"));
    let password_help = match filled.oauth {
        Some(Provider::Google) =>
            r#"<p>Parolayla bağlanmak için Google hesabında iki adımlı doğrulamayı açın ve <a href="https://myaccount.google.com/apppasswords" target="_blank" rel="noopener noreferrer">Google uygulama parolası oluşturun</a>.</p>"#,
        Some(Provider::Yandex) =>
            r#"<p><a href="https://www.yandex.com/support/yandex-360/customers/mail/en/mail-clients/others" target="_blank" rel="noopener noreferrer">Yandex Mail’de IMAP ve OAuth erişimini açın</a>. Parolayla bağlanacaksanız <a href="https://id.yandex.com/security/app-passwords" target="_blank" rel="noopener noreferrer">posta uygulama parolası oluşturun</a>.</p>"#,
        _ => "",
    };
    let setup_help = filled.oauth
        .filter(|provider| gate.oauth_app(*provider).is_err())
        .map(|provider| {
            let text = if gate.is_desktop() { "Masaüstü yetkilendirme durumunu gör" } else { "Posta sağlayıcısı ayarlarını aç" };
            format!(r#"<p><a href="/ayar/saglayicilar?saglayici={}">{text}</a></p>"#, provider.key())
        })
        .unwrap_or_default();
    let help = if password_help.is_empty() && setup_help.is_empty() { String::new() }
        else { format!(r#"<div id="hesap-yardim">{setup_help}{password_help}</div>"#) };
    let oauth = filled.oauth.map(|provider| format!(r#"<form class="hesap-form" method="post" action="/oauth/baslat" id="oauth-hesap">
        <input type="hidden" name="adres" value="{}"><input type="hidden" name="saglayici" value="{}">
        <label class="salt-alim"><input type="checkbox" name="salt_alim" value="1">Yalnızca posta al</label>
        <div class="dialog-araclari"><button class="dugme birincil" type="submit">{} ile bağlan</button>
        <button class="dugme" type="button" data-kapat>Vazgeç</button></div></form>"#,
        escape_attr(&filled.adres), provider.key(), provider.name())).unwrap_or_default();
    let show_servers = account_error || !filled.adres.trim().is_empty() && (filled.imap.is_empty() || filled.smtp.is_empty() && !filled.receive_only);
    let imap_security = filled.imap_security.unwrap_or(if filled.imap_port == "143" { Security::StartTls } else { Security::Tls });
    let smtp_security = filled.smtp_security.unwrap_or(if filled.smtp_port == "465" { Security::Tls } else { Security::StartTls });
    let heading = if options.search.is_some() { "Arama sonuçları".to_owned() } else if scope.account.is_none() { ALL_INBOXES.to_owned() } else { scope.folder.to_owned() };
    let html = include_str!("hesap.html")
        .replace("{{hesaplar}}", &accounts)
        .replace("{{oturumu-kapat}}", if gate.is_desktop() { "Oturumu kapat" } else { "Çıkış" })
        .replace("{{hesap-sirala-gizli}}", if page.rows.len() > 1 { "" } else { " hidden" })
        .replace("{{varsayilan-hesap}}", &escape_attr(&page.default_account))
        .replace("{{gonderim-adresleri}}", &sender_options)
        .replace("{{klasorler}}", &folders)
        .replace("{{epostalar}}", &letters)
        .replace("{{okuma}}", &reading)
        .replace("{{not}}", &escape(if account_notice.is_empty() { notice } else { "" }))
        .replace("{{hesap-notu}}", &escape(account_notice))
        .replace("{{hesap-not-sinif}}", if account_error { "hata" } else { "" })
        .replace("{{hesap-yardim}}", &help)
        .replace("{{hesap-acik}}", if filled.open || account_error { " data-acik" } else { "" })
        .replace("{{oauth-hesap}}", &oauth)
        .replace("{{parola-formu-gizli}}", if filled.oauth == Some(Provider::Microsoft) { " hidden" } else { "" })
        .replace("{{sunucu-acik}}", if show_servers { " open" } else { "" })
        .replace("{{adres}}", &escape_attr(&filled.adres))
        .replace("{{kullanici}}", &escape_attr(&filled.kullanici))
        .replace("{{imap}}", &escape_attr(&filled.imap))
        .replace("{{imap_port}}", if filled.imap_port.is_empty() { "993" } else { &filled.imap_port })
        .replace("{{imap-guvenlik}}", &security_options(imap_security))
        .replace("{{smtp}}", &escape_attr(&filled.smtp))
        .replace("{{smtp_port}}", if filled.smtp_port.is_empty() { "587" } else { &filled.smtp_port })
        .replace("{{smtp-guvenlik}}", &security_options(smtp_security))
        .replace("{{smtp-kullanici}}", &escape_attr(&filled.smtp_user))
        .replace("{{salt-alim-checked}}", if filled.receive_only { " checked" } else { "" })
        .replace("{{smtp-attrs}}", if filled.receive_only { " disabled hidden" } else { "" })
        .replace("{{secilen}}", &escape(chosen))
        .replace("{{kutu-basligi}}", &escape(&heading))
        .replace("{{cop-gizli}}", if trash { "" } else { " hidden" })
        .replace("{{ara}}", &escape(options.search.unwrap_or("")))
        .replace("{{suz-tumu}}", if matches!(options.filter, "okunmamis" | "yildiz") { "" } else { " checked" })
        .replace("{{suz-okunmamis}}", if options.filter == "okunmamis" { " checked" } else { "" })
        .replace("{{suz-yildiz}}", if options.filter == "yildiz" { " checked" } else { "" })
        .replace("value=\"kimden\"", &format!("value=\"kimden\"{}", if options.order == "kimden" { " selected" } else { "" }))
        .replace("value=\"konu\"", &format!("value=\"konu\"{}", if options.order == "konu" { " selected" } else { "" }));
    let pack = serde_json::json!({
        "hesaplar": page.rows.iter().map(|(address, status)| serde_json::json!({"adres": address, "durum": status})).collect::<Vec<_>>(),
        "acik": source.map(|source| source.uid.to_string()).unwrap_or_default(),
    });
    let html = html.replace("</body>", &format!("<script type=\"application/json\" id=\"kutu\">{}</script></body>", pack.to_string().replace('<', "\\u003c")));
    Ok(axum::response::Html(html))
}

fn account_status(status: &str) -> &str {
    match status {
        "bagli" => "Bağlı",
        "salt_alim" => "Yalnızca posta alımı",
        "kopuk" => "Bağlantı kesildi",
        "hatali" => "Bağlantı sorunu",
        "doluyor" => "Eşitleniyor",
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
    scope: ListScope<'_>,
    options: ListOptions<'_>,
) -> String {
    let LetterSource { account: chosen, uid, .. } = source;
    let Ok(Some((path, mut letter))) = source.open(mail, book).await else {
        return if source.validity.is_some() { "<p class=\"empty\">Bu ileti artık erişilebilir değil.</p>" }
            else { "<p class=\"empty\">Gövde okunamadı.</p>" }.to_string();
    };
    if retry && letter.validity > 0 && crate::engine::body_can_retry(&letter.body)
        && let Some(new) = fetch_letter(mail, chosen, &path, letter.validity, uid).await
    {
        letter = new;
    }
    let load_images = letter.load_images;
    let validity = letter.validity;
    let (text, parts) = if !letter.body.is_empty() {
        (Some(letter.body), letter.parts)
    } else if validity > 0 && wait_for_body {
        match fetch_letter(mail, chosen, &path, validity, uid).await {
            Some(loaded) => (Some(loaded.body), loaded.parts),
            None => (None, None),
        }
    } else {
        (None, None)
    };
    let display = text.as_deref().map(|text| display_parts(text, parts.as_deref(), chosen, &path, uid, validity, load_images));
    let images_hidden = !load_images && display.as_ref().is_some_and(|display| display.body.contains("src=\"\""));
    let banner = if images_hidden {
        let view = options.image_fields(scope);
        format!("<div class=\"resim-serit\"><p>Dış kaynaklı resimler gizlendi. Bu e-postada resim var.</p><form method=\"post\" action=\"/resim\"><input type=\"hidden\" name=\"hesap\" value=\"{}\"><input type=\"hidden\" name=\"klasor\" value=\"{}\"><input type=\"hidden\" name=\"gecerlilik\" value=\"{}\"><input type=\"hidden\" name=\"mektup\" value=\"{uid}\">{view}<button class=\"dugme\">Resimleri yükle</button></form></div>", escape_attr(chosen), escape_attr(&path), letter.validity)
    } else {
        String::new()
    };
    let details = [("Kimden", letter.sender.as_str()), ("Kime", letter.recipients.as_str()),
        ("Bilgi", letter.copies.as_str()), ("Tarih", letter.sent.as_str())]
        .iter().filter(|(_, value)| !value.is_empty()).map(|(label, value)| {
            format!("<div><dt>{label}</dt><dd>{}</dd></div>", escape(value))
        }).collect::<String>();
    let title = if letter.subject.trim().is_empty() { "(Konu yok)" } else { &letter.subject };
    let attachments = display.as_ref().map_or_else(String::new, ReadingParts::attachments_html);
    let (trash, junk, archive, drafts) = tokio::join!(
        book.trash_folder(chosen), book.junk_folder(chosen), book.archive_folder(chosen), book.draft_folder(chosen),
    );
    let draft_action = if validity > 0 && drafts.ok().flatten().as_deref() == Some(path.as_str()) {
        "<button class=\"dugme taslak-duzenle\" type=\"button\" data-taslagi-ac>Taslağı düzenle</button>"
    } else { "" };
    let export = if text.as_deref().is_some_and(|body| !crate::engine::body_can_retry(body)) {
        let address = format!("/disa?hesap={}&klasor={}&mektup={uid}&gecerlilik={validity}", query_value(chosen), query_value(&path));
        format!("<a class=\"dugme\" href=\"{}\" download=\"{uid}.html\">Dışa aktar</a>", escape_attr(&address))
    } else { String::new() };
    let heading = format!("<header class=\"konu\"><h1 tabindex=\"-1\">{}</h1><dl class=\"mektup-meta\">{details}</dl>{attachments}{draft_action}{export}</header>", escape(title));
    let seen = if letter.flags.split(',').any(|flag| flag == "seen") { "1" } else { "0" };
    let starred = if letter.flags.split(',').any(|flag| flag == "flagged") { "1" } else { "0" };
    let controls = format!(
        "<template class=\"ust-acts\" data-hesap=\"{}\" data-uid=\"{uid}\" data-okundu=\"{seen}\" data-yildiz=\"{starred}\" data-klasor=\"{}\" data-gecerlilik=\"{}\" data-cop=\"{}\" data-gereksiz=\"{}\" data-arsiv=\"{}\"><button class=\"yanit\" type=\"button\" onclick=\"yanitla()\">Yanıtla</button><button class=\"ilet\" type=\"button\" onclick=\"ilet()\">İlet</button><button type=\"button\" data-islem=\"okundu\">Okundu</button><button type=\"button\" data-islem=\"yildiz\">Yıldız</button><button type=\"button\" data-islem=\"sil\">Sil</button><button type=\"button\" data-islem=\"gereksiz\">Gereksiz</button><button type=\"button\" data-islem=\"arsiv\">Arşiv</button></template>",
        escape_attr(chosen), escape_attr(&path), letter.validity,
        escape_attr(&trash.ok().flatten().unwrap_or_default()),
        escape_attr(&junk.ok().flatten().unwrap_or_default()),
        escape_attr(&archive.ok().flatten().unwrap_or_default()),
    );
    let original = format!("<template id=\"ozgun\" data-kimden=\"{}\" data-konu=\"{}\" data-kime=\"{}\" data-kopya=\"{}\" data-tarih=\"{}\"></template>",
        escape_attr(&letter.sender), escape_attr(&letter.subject), escape_attr(&letter.recipients), escape_attr(&letter.copies), escape_attr(&letter.sent));
    let body = match display {
        Some(display) => {
            let normal = !text.as_deref().is_some_and(crate::engine::body_can_retry);
            let plain = text.as_deref().is_some_and(crate::mime::display_is_plain);
            let action = if !normal && validity > 0 {
                "<button class=\"dugme\" type=\"button\" data-govde-tekrar>Gövdeyi tekrar aç</button>"
            } else { "" };
            format!("<div class=\"mektup{}\"{}>{}{action}</div>", if plain { " duz-mektup" } else { "" },
                if normal { "" } else { " data-govde-eksik" }, display.body)
        }
        None if !wait_for_body && letter.validity > 0 => "<div class=\"empty\" data-govde-yukle><p>İleti yükleniyor…</p></div>".to_string(),
        None => "<div class=\"empty\"><p>Gövde okunamadı.</p><button class=\"dugme\" type=\"button\" data-govde-tekrar>Gövdeyi tekrar aç</button></div>".to_string(),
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
    // Beklerken aynı UID başka bir UIDVALIDITY ile yeniden kullanılabilir.
    mail.open_letter_at(account, folder, i64::from(uid), Some(validity)).await.ok()?
        .filter(|letter| !letter.body.is_empty())
}

fn letter_row(row: &crate::mailbox::ListedLetter, scope: ListScope<'_>, options: ListOptions<'_>, page: usize, open: Option<LetterSource<'_>>) -> String {
    let crate::mailbox::ListedLetter { account, uid, sender, subject, sent, flags, validity, folder, preview } = row;
    let current = open.is_some_and(|source| source.account == account && source.folder == folder
        && i64::from(source.uid) == *uid && source.validity.is_none_or(|value| value == *validity));
    let seen = flags.split(',').any(|flag| flag == "seen");
    let starred = flags.split(',').any(|flag| flag == "flagged");
    let unread = if seen { "" } else { " style=\"font-weight:700\"" };
    let state = format!("{}{}", if seen { "" } else { "Okunmamış. " }, if starred { "Yıldızlı. " } else { "" });
    let subject = if subject.trim().is_empty() { "(Konu yok)" } else { subject };
    let select = if options.search.is_some() {
        "<span aria-hidden=\"true\"></span>".to_string()
    } else {
        format!("<input type=\"checkbox\" data-uid=\"{uid}\" data-gecerlilik=\"{validity}\" aria-label=\"{} iletisini seç\"{}>",
            escape_attr(subject), if *validity <= 0 { " disabled" } else { "" })
    };
    let preview = crate::html::text_preview(preview);
    let preview = if preview.is_empty() { String::new() } else { format!("<span class=\"onizleme\">{}</span>", escape(&html_unescape(&preview))) };
    let pending = if *validity < 0 { "<span class=\"satir-durum\">Taşıma onayı bekleniyor</span>" } else { "" };
    let address = escape_attr(&LetterSource::from_row(row).map_or_else(|| options.address(scope, page), |source| source.address(scope, options, page)));
    let account_label = if scope.account.is_none() {
        format!("<span class=\"satir-hesap\" title=\"{}\">{}</span>", escape_attr(account), escape(account))
    } else {
        String::new()
    };
    format!(
        "<li class=\"posta-satir\">{select}<a href=\"{address}\"{unread}{selected} data-sira=\"0\" data-hesap=\"{account}\" data-klasor=\"{folder}\" data-mektup-id=\"{uid}\" data-gecerlilik=\"{validity}\" data-okundu=\"{seen}\" data-yildiz=\"{starred}\"><span class=\"satir-isaret\"><span class=\"sr-only bayrak-bilgisi\">{state}</span></span><span class=\"subject\" title=\"{subject_title}\">{subject}</span><span class=\"from\" title=\"{sender_title}\">{sender}</span><span class=\"when\">{sent}</span>{account_label}{preview}{pending}</a></li>",
        selected = if current { " aria-current=\"true\"" } else { "" },
        seen = u8::from(seen), starred = u8::from(starred),
        sender = escape(sender), sender_title = escape_attr(sender),
        subject = escape(subject), subject_title = escape_attr(subject),
        sent = escape(sent),
        account = escape_attr(account), folder = escape_attr(folder),
    )
}

fn unread_badge(count: i64) -> String {
    if count > 0 { format!("<b aria-label=\"{count} okunmamış\">{count}</b>") } else { String::new() }
}

fn saved_folders(chosen: &str, local: &[crate::accounts::LocalFolder], open: &str, counts: &[(String, i64)]) -> String {
    local.iter().map(|folder| {
        let ad = &folder.ad;
        let count = counts.iter().find(|(name, _)| name == ad).map(|(_, count)| *count).unwrap_or(0);
        let badge = unread_badge(count);
        let path = folder.path.as_deref().unwrap_or_default();
        format!("<li><a href=\"/?hesap={}&klasor={}\" data-rol=\"{}\"{} data-klasor=\"{}\" data-sunucu=\"{}\" title=\"{}\"><span class=\"klasor-adi\">{}</span>{badge}</a></li>",
            query_value(chosen), query_value(ad), folder.role.as_deref().unwrap_or("diger"),
            if ad == open { " aria-current=\"true\"" } else { "" },
            escape_attr(ad), escape_attr(path), escape_attr(ad), escape(ad))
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

    async fn load(self, mail: &crate::mailbox::Box, scope: ListScope<'_>) -> Result<crate::mailbox::ListedPage, String> {
        let page = i64::try_from(self.page).unwrap_or(i64::MAX).max(1);
        match scope.account {
            Some(account) => mail.list_local(account, scope.folder, self.search, self.order, self.filter, page, 50).await,
            None => mail.list_scope(None, scope.folder, self.search, self.order, self.filter, page, 50).await,
        }
    }

    fn address(self, scope: ListScope<'_>, page: usize) -> String {
        let mut address = match scope.account {
            Some(account) => format!("/?hesap={}&klasor={}", query_value(account), query_value(scope.folder)),
            None => "/?gorunum=tum-gelen".to_owned(),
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

    fn image_fields(self, scope: ListScope<'_>) -> String {
        let mut fields = format!("<input type=\"hidden\" name=\"gorunum_klasor\" value=\"{}\"><input type=\"hidden\" name=\"sayfa\" value=\"{}\">",
            escape_attr(scope.folder), self.page);
        if scope.account.is_none() { fields.push_str("<input type=\"hidden\" name=\"gorunum\" value=\"tum-gelen\">"); }
        for (key, value) in self.fields() {
            fields.push_str(&format!("<input type=\"hidden\" name=\"{key}\" value=\"{}\">", escape_attr(value)));
        }
        fields
    }
}

async fn render_list(
    result: &crate::mailbox::ListedPage, context: &PageContext, scope: ListScope<'_>, options: ListOptions<'_>, source: Option<LetterSource<'_>>,
) -> String {
    let (page, pages) = (result.page as usize, result.pages as usize);
    let letters = result.rows.iter().map(|row| letter_row(row, scope, options, page, source)).collect::<String>();
    let letters = empty_list(letters, context, scope, options).await;
    let pagination = if pages > 1 {
        let previous = if page > 1 {
            let mut address = options.address(scope, page - 1);
            if page == 2 { address.push_str("&sayfa=1"); }
            format!("<a class=\"dugme\" href=\"{}\">Önceki</a>", escape_attr(&address))
        } else {
            "<span>Önceki</span>".to_string()
        };
        let next = if page < pages {
            format!("<a class=\"dugme\" href=\"{}\">Sonraki</a>", escape_attr(&options.address(scope, page + 1)))
        } else {
            "<span>Sonraki</span>".to_string()
        };
        format!("<nav class=\"sayfa\" aria-label=\"Posta listesi sayfaları\">{previous}<span aria-current=\"page\">{page} / {pages}</span>{next}</nav>")
    } else { String::new() };
    format!("<div class=\"liste-verisi\" data-sayfa=\"{page}\"><ul aria-label=\"e-postalar\">{letters}</ul>{pagination}</div>")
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
        .route("/uygulama", get(app_page))
        .route("/kutu", get(box_json))
        .route("/kutu/govde", get(box_body))
        .route("/assets/{name}", get(app_asset))
        .route("/logo.png", get(logo))
        .route("/favicon.ico", get(favicon))
        .route("/favicon-32x32.png", get(favicon_png))
        .route("/kur", post(install))
        .route("/giris", post(enter))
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
    let app = if gate.is_desktop() { app } else { app.route("/oauth/donus", get(oauth_return).post(oauth_finish)) };
    #[cfg(feature = "masaustu")]
    let app = if gate.is_desktop() { masaustu_oauth::routes(app) } else { app };
    app.with_state(gate)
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
            #[cfg(feature = "masaustu")]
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

#[derive(Default, Deserialize)]
struct AccountQuery {
    tekrar: Option<String>,
    hesap: Option<String>,
    klasor: Option<String>,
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
    fn scope<'a>(&'a self, page: &'a PageContext) -> ListScope<'a> {
        let account = self.hesap.as_deref().filter(|value| !value.is_empty());
        let explicit = self.gorunum.as_deref() == Some("tum-gelen");
        let default = page.rows.len() > 1 && account.is_none() && self.klasor.is_none()
            && self.mektup.is_none() && self.gorunum.is_none();
        ListScope {
            account: (!(explicit || default)).then_some(page.current.as_str()),
            folder: self.klasor.as_deref().unwrap_or("Gelen Kutusu"),
        }
    }

    fn selected<'a>(&'a self, page: &'a PageContext, scope: ListScope<'a>) -> Option<LetterSource<'a>> {
        let uid = self.mektup.filter(|uid| *uid > 0)?;
        let (account, folder, remote) = match (self.mektup_hesap.as_deref(), self.mektup_klasor.as_deref()) {
            (Some(account), Some(folder)) if self.gecerlilik.is_some() => (account, folder, true),
            (None, None) => {
                let account = scope.account?;
                if self.gecerlilik.is_some() && self.hesap.as_deref().is_some_and(|chosen| chosen != account) { return None; }
                (account, scope.folder, false)
            }
            _ => return None,
        };
        if folder.is_empty() || !page.rows.iter().any(|(address, _)| address == account)
            || scope.account.is_some_and(|chosen| chosen != account)
            || self.gecerlilik.is_some_and(|value| !value.checked_abs().is_some_and(imap_number))
        { return None; }
        Some(LetterSource { account, folder, uid, validity: self.gecerlilik, remote })
    }
}

#[derive(Deserialize)]
struct LimitsForm {
    ek_siniri: Option<u64>,
    ek_siniri_kb: Option<String>,
    dolum_hesap: u64,
    parca_genisligi: u64,
    baglanma_suresi: u64,
    komut_suresi: u64,
    gonderim_suresi: u64,
    oauth_suresi: u64,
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
    hedef: String,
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
    klasor: String,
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
        .per_field(65536).for_field("govde", limit).for_field("govde_html", limit).for_field("ek", limit);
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

async fn source_uploads(setup: &crate::setup::Setup, book: &crate::accounts::AccountBook, form: &mut SendForm) -> Result<(), &'static str> {
    use std::io::{Seek, Write};
    let source = form.kaynak.as_ref().ok_or("bölüm")?;
    let mail = setup.mailbox().await.map_err(|_| "bağlantı")?;
    let letter = source.open(&mail).await.map_err(|_| "bölüm")?;
    let mut parts = mime_parts(letter.parts.as_deref());
    let mut seen = std::collections::HashSet::new();
    let mut remote = Vec::new();
    let packed = crate::mime::packed_attachments(&letter.body).collect::<Vec<_>>();
    for key in &form.kaynak_ek {
        if !seen.insert(key) { continue; }
        if let Some(section) = key.strip_prefix("p:") {
            let index = parts.iter().position(|part| part.section == section).ok_or("bölüm")?;
            remote.push(parts.swap_remove(index));
        } else if let Some(index) = key.strip_prefix("e:").and_then(|index| index.parse::<usize>().ok()) {
            let (name, kind, body) = packed.get(index).ok_or("bölüm")?;
            let (kind, bytes) = crate::mime::unpack_attachment(kind, body, form.kalan).map_err(|_| "büyük")?;
            form.kalan = form.kalan.checked_sub(bytes.len() as u64).ok_or("büyük")?;
            let file = tokio::task::spawn_blocking(move || {
                let mut file = tempfile::tempfile().map_err(|_| "dosya")?;
                file.write_all(&bytes).map_err(|_| "dosya")?;
                file.rewind().map_err(|_| "dosya")?;
                Ok::<_, &'static str>(file)
            }).await.map_err(|_| "dosya")??;
            form.ekler.push(Upload { name: name.clone(), kind, file });
        } else {
            return Err("bölüm");
        }
    }
    if !remote.is_empty() {
        let login = book.imap_login(&source.hesap).await.map_err(|_| "bağlantı")?.ok_or("bağlantı")?;
        let files = crate::engine::download_parts(&login, &source.klasor, source.gecerlilik, source.mektup, remote, &mut form.kalan).await?;
        form.ekler.extend(files.into_iter().map(|(part, file)| Upload {
            name: part.name.unwrap_or_else(|| "ek".into()), kind: part.kind, file,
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
    fn logins(&self) -> Result<(Login, Option<Login>), String> {
        let imap = Login { host: self.imap.trim().into(), port: self.imap_port,
            security: self.imap_guvenlik.unwrap_or_else(|| Security::imap(self.imap_port)),
            user: self.kullanici.trim().into(), password: self.parola.clone(), oauth: None };
        if imap.host.is_empty() || imap.port == 0 || imap.user.is_empty() || imap.password.is_empty() {
            return Err("IMAP bağlantısı kurulamadı. Sunucu adresini, bağlantı noktasını ve posta hesabının giriş bilgilerini girin.".into());
        }
        if self.salt_alim.as_deref() == Some("1") { return Ok((imap, None)); }
        let smtp_port = self.smtp_port.filter(|port| *port != 0);
        let Some(port) = smtp_port.filter(|_| !self.smtp.trim().is_empty()) else {
            return Err("SMTP bağlantısı kurulamadı. Giden posta sunucusunu ve bağlantı noktasını girin veya yalnızca posta almayı seçin.".into());
        };
        let user = self.smtp_kullanici.as_deref().map(str::trim).filter(|user| !user.is_empty()).unwrap_or(&imap.user);
        let password = self.smtp_parola.as_deref().filter(|password| !password.is_empty()).unwrap_or(&imap.password);
        let smtp = Login { host: self.smtp.trim().into(), port, security: self.smtp_guvenlik.unwrap_or_else(|| Security::smtp(port)),
            user: user.into(), password: password.into(), oauth: None };
        Ok((imap, Some(smtp)))
    }
}
