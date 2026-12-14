// Bu dosyaya uygulanan AGPL-3.0 ek koşulları depo kökündeki NOTICE.md dosyasındadır.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::future::Future;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use sqlx::PgPool;
use tokio::sync::{Mutex, Notify};

use crate::session::{Login, RemoteFolder, Security};
use crate::vault::Vault;

pub(crate) const OAUTH_RECONNECT_REQUIRED: &str =
    "OAuth izni geçersiz veya süresi dolmuş. Sağlayıcıyla yeniden bağlanın.";

pub(crate) const USABLE_MAPPINGS: &str = "from account a
    join local_folder lf on lf.account_id = a.id
    join folder_map fm on fm.account_id = a.id and fm.local_folder_id = lf.id and not fm.needs_review
    join folder f on f.account_id = a.id and f.path = fm.server_path and f.present and f.selectable";

struct Flight {
    result: Mutex<Option<Result<String, String>>>,
    done: Notify,
}

pub struct RefreshGate {
    inflight: Mutex<HashMap<String, Arc<Flight>>>,
}

impl RefreshGate {
    pub fn new() -> Self {
        Self {
            inflight: Mutex::new(HashMap::new()),
        }
    }

    pub async fn refresh(
        &self,
        account: &str,
        call: std::pin::Pin<Box<dyn Future<Output = Result<String, String>> + Send>>,
    ) -> Result<String, String> {
        let (flight, leader) = {
            let mut map = self.inflight.lock().await;
            if let Some(existing) = map.get(account) {
                (existing.clone(), false)
            } else {
                let flight = Arc::new(Flight {
                    result: Mutex::new(None),
                    done: Notify::new(),
                });
                map.insert(account.to_string(), flight.clone());
                (flight, true)
            }
        };

        if !leader {
            loop {
                if let Some(result) = flight.result.lock().await.clone() {
                    return result;
                }
                flight.done.notified().await;
            }
        }

        let result = call.await;
        let mut map = self.inflight.lock().await;
        *flight.result.lock().await = Some(result.clone());
        flight.done.notify_waiters();
        map.remove(account);
        result
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Srv {
    pub host: String,
    pub port: u16,
}

pub struct FoundServers {
    pub imap: Option<Srv>,
    pub smtp: Option<Srv>,
    pub(crate) imap_security: Security,
    pub(crate) smtp_security: Security,
}

pub fn servers_from_srv(imap: Option<Srv>, smtp: Option<Srv>) -> FoundServers {
    FoundServers { imap, smtp, imap_security: Security::Tls, smtp_security: Security::Tls }
}

pub async fn lookup(domain: &str) -> Result<FoundServers, String> {
    if let Some(profile) = profile(domain) { return Ok(profile.servers()); }
    let resolver = hickory_resolver::TokioResolver::builder_tokio().map_err(|_| "dns yok")?.build();
    lookup_dns(domain, &resolver).await
}

pub async fn lookup_with(domain: &str, config: hickory_resolver::config::ResolverConfig) -> Result<FoundServers, String> {
    use hickory_resolver::name_server::TokioConnectionProvider;
    use hickory_resolver::Resolver;
    let resolver = Resolver::builder_with_config(config, TokioConnectionProvider::default()).build();
    lookup_dns(domain, &resolver).await
}

async fn lookup_dns(domain: &str, resolver: &hickory_resolver::TokioResolver) -> Result<FoundServers, String> {
    let domain = domain.trim_end_matches('.').to_ascii_lowercase();
    if domain == "invalid" || domain.ends_with(".invalid") { return Err("dns yok".into()); }
    let (imaps, imap, submissions, submission) = tokio::join!(
        srv(resolver, format!("_imaps._tcp.{domain}.")),
        srv(resolver, format!("_imap._tcp.{domain}.")),
        srv(resolver, format!("_submissions._tcp.{domain}.")),
        srv(resolver, format!("_submission._tcp.{domain}.")),
    );
    let imap_security = if imaps.is_some() { Security::Tls } else { Security::StartTls };
    let smtp_security = if submissions.is_some() { Security::Tls } else { Security::StartTls };
    Ok(FoundServers { imap: imaps.or(imap), smtp: submissions.or(submission), imap_security, smtp_security })
}

async fn srv(resolver: &hickory_resolver::TokioResolver, name: String) -> Option<Srv> {
    let answer = tokio::time::timeout(crate::engine::wait(), resolver.srv_lookup(name)).await.ok()?.ok()?;
    let record = answer.iter().filter(|srv| !srv.target().is_root() && srv.port() != 0)
        .min_by_key(|srv| (srv.priority(), std::cmp::Reverse(srv.weight())))?;
    Some(Srv {
        host: record.target().to_string().trim_end_matches('.').to_string(),
        port: record.port(),
    })
}

pub(crate) struct Profile {
    pub name: &'static str,
    imap: &'static str,
    smtp: &'static str,
    smtp_port: u16,
    pub application_password: bool,
    local_imap_user: bool,
    pub oauth: Option<Provider>,
}

impl Profile {
    pub(crate) fn servers(&self) -> FoundServers {
        FoundServers {
            imap: Some(Srv { host: self.imap.into(), port: 993 }),
            smtp: Some(Srv { host: self.smtp.into(), port: self.smtp_port }),
            imap_security: Security::Tls,
            smtp_security: Security::smtp(self.smtp_port),
        }
    }

    pub(crate) fn imap_user<'a>(&self, address: &'a str) -> &'a str {
        if self.local_imap_user { address.split_once('@').map_or(address, |(user, _)| user) } else { address }
    }
}

const OUTLOOK: Profile = Profile {
    name: "Microsoft", imap: "outlook.office365.com", smtp: "smtp-mail.outlook.com", smtp_port: 587,
    application_password: false, local_imap_user: false, oauth: Some(Provider::Microsoft),
};
const MICROSOFT_365: Profile = Profile { smtp: "smtp.office365.com", ..OUTLOOK };
const GOOGLE: Profile = Profile {
    name: "Google", imap: "imap.gmail.com", smtp: "smtp.gmail.com", smtp_port: 465,
    application_password: true, local_imap_user: false, oauth: Some(Provider::Google),
};
const YANDEX: Profile = Profile {
    name: "Yandex", imap: "imap.yandex.com", smtp: "smtp.yandex.com", smtp_port: 465,
    application_password: true, local_imap_user: false, oauth: Some(Provider::Yandex),
};

fn outlook_personal_domain(domain: &str) -> bool {
    matches!(domain, "outlook.com" | "outlook.com.tr" | "outlook.co.uk" | "outlook.de" | "outlook.fr" | "outlook.it"
        | "hotmail.com" | "hotmail.com.tr" | "hotmail.co.uk" | "hotmail.de" | "hotmail.fr" | "hotmail.it"
        | "live.com" | "live.co.uk" | "live.de" | "live.fr" | "live.it" | "windowslive.com" | "msn.com")
}

pub(crate) fn profile(domain: &str) -> Option<Profile> {
    let domain = domain.trim_end_matches('.').to_ascii_lowercase();
    let app = |name, imap, smtp, smtp_port| Profile {
        name, imap, smtp, smtp_port, application_password: true, local_imap_user: false, oauth: None,
    };
    Some(match domain.as_str() {
        domain if outlook_personal_domain(domain) => OUTLOOK,
        domain if domain.ends_with(".onmicrosoft.com") => MICROSOFT_365,
        "gmail.com" | "googlemail.com" => GOOGLE,
        "yandex.com" | "yandex.ru" | "yandex.com.tr" | "yandex.kz" | "yandex.by" | "ya.ru" =>
            YANDEX,
        "icloud.com" | "me.com" | "mac.com" => Profile {
            local_imap_user: true, ..app("iCloud", "imap.mail.me.com", "smtp.mail.me.com", 587)
        },
        "yahoo.com" | "yahoo.co.uk" | "yahoo.com.tr" | "ymail.com" | "rocketmail.com" =>
            app("Yahoo", "imap.mail.yahoo.com", "smtp.mail.yahoo.com", 465),
        "aol.com" | "aim.com" => app("AOL", "imap.aol.com", "smtp.aol.com", 465),
        "fastmail.com" | "fastmail.fm" => app("Fastmail", "imap.fastmail.com", "smtp.fastmail.com", 465),
        "zoho.com" | "zohomail.com" => app("Zoho", "imap.zoho.com", "smtp.zoho.com", 465),
        _ => return None,
    })
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Provider {
    Microsoft,
    Google,
    Yandex,
}

impl Provider {
    pub(crate) const ALL: [Self; 3] = [Self::Microsoft, Self::Google, Self::Yandex];

    pub(crate) fn name(self) -> &'static str {
        match self { Self::Microsoft => "Microsoft", Self::Google => "Google", Self::Yandex => "Yandex" }
    }

    pub(crate) fn key(self) -> &'static str {
        match self { Self::Microsoft => "microsoft", Self::Google => "google", Self::Yandex => "yandex" }
    }

    pub(crate) fn read(value: &str) -> Result<Self, String> {
        match value {
            "microsoft" => Ok(Self::Microsoft),
            "google" => Ok(Self::Google),
            "yandex" => Ok(Self::Yandex),
            _ => Err("OAuth sağlayıcısı okunamadı.".into()),
        }
    }

    pub(crate) fn profile(self, address: &str) -> Profile {
        match self {
            Self::Microsoft => address.rsplit_once('@').and_then(|(_, domain)| profile(domain))
                .filter(|profile| profile.oauth == Some(self)).unwrap_or(MICROSOFT_365),
            Self::Google => GOOGLE,
            Self::Yandex => YANDEX,
        }
    }

    pub(crate) fn registration(self) -> &'static str {
        match self {
            Self::Microsoft => "https://learn.microsoft.com/en-us/entra/identity-platform/quickstart-register-app",
            Self::Google => "https://console.cloud.google.com/auth/clients",
            Self::Yandex => "https://oauth.yandex.ru/client/new/id/",
        }
    }

    pub(crate) fn secret_required(self) -> bool {
        self != Self::Microsoft
    }

    pub(crate) fn desktop_authority(self) -> String {
        let host = if self == Self::Microsoft { "localhost" } else { "127.0.0.1" };
        format!("{host}:{DESKTOP_OAUTH_PORT}")
    }

    pub(crate) fn desktop_redirect(self) -> String {
        self.desktop_redirect_path("/oauth/callback")
    }

    fn desktop_redirect_path(self, path: &str) -> String {
        format!("http://{}{path}", self.desktop_authority())
    }

    fn desktop_redirect_matches(self, redirect_uri: &str) -> bool {
        ["/oauth/callback", "/oauth/donus"]
            .into_iter()
            .any(|path| redirect_uri == self.desktop_redirect_path(path))
    }

    fn scopes(self, receive_only: bool) -> &'static str {
        match (self, receive_only) {
            (Self::Google, _) => "https://mail.google.com/",
            (Self::Microsoft, true) => "offline_access https://outlook.office.com/IMAP.AccessAsUser.All",
            (Self::Microsoft, false) => "offline_access https://outlook.office.com/IMAP.AccessAsUser.All https://outlook.office.com/SMTP.Send",
            (Self::Yandex, true) => "mail:imap_full",
            (Self::Yandex, false) => "mail:imap_full mail:smtp",
        }
    }
}

#[derive(PartialEq, Eq)]
pub(crate) struct OAuthApp {
    pub(crate) client_id: String,
    pub(crate) client_secret: Option<String>,
    pub(crate) redirect_uri: String,
}

// Keep the issuing desktop client in the same sealed value as its refresh token.
const DESKTOP_REFRESH_PREFIX: &str = "\0masaustu\0";
pub(crate) const DESKTOP_OAUTH_FILE: &str = "oauth-masaustu.toml";
pub(crate) const DESKTOP_OAUTH_PORT: u16 = 8788;

#[derive(serde::Deserialize, serde::Serialize)]
struct StoredOAuthApp {
    client_id: String,
    redirect_uri: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    client_secret: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    client_secret_vault: Option<String>,
}

#[derive(serde::Deserialize)]
pub(crate) struct OAuthTokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
    expires_in: u64,
    token_type: String,
}

impl OAuthTokens {
    fn cached(self, sealed_refresh: String) -> CachedAccess {
        CachedAccess {
            sealed_refresh, access: self.access_token,
            expires: Instant::now() + Duration::from_secs(self.expires_in.min(86_400).saturating_sub(30)),
        }
    }
}

pub(crate) fn oauth_nonce() -> Result<String, String> {
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| "OAuth isteği hazırlanamadı.")?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn microsoft_oauth_endpoint(address: &str, action: &str) -> String {
    let personal = address.rsplit_once('@').is_some_and(|(_, domain)| {
        outlook_personal_domain(&domain.trim_end_matches('.').to_ascii_lowercase())
    });
    let tenant = if personal { "consumers" } else { "common" };
    format!("https://login.microsoftonline.com/{tenant}/oauth2/v2.0/{action}")
}

impl OAuthApp {
    fn validate(&self, provider: Provider, desktop: bool) -> Result<(), String> {
        let redirect = url::Url::parse(&self.redirect_uri).map_err(|_| "OAuth dönüş adresi geçersiz.")?;
        let loopback = matches!(redirect.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        let secure = redirect.scheme() == "https" || redirect.scheme() == "http" && loopback;
        let secret_required = if desktop { provider == Provider::Yandex } else { provider.secret_required() || !loopback };
        if self.client_id.trim().is_empty()
            || self.client_id.len() > 1024
            || secret_required && self.client_secret.as_deref().is_none_or(str::is_empty)
            || self.client_secret.as_deref().is_some_and(|secret| secret.len() > 4096)
            || desktop && !provider.desktop_redirect_matches(&self.redirect_uri)
            || self.redirect_uri.len() > 2048 || !secure || redirect.host().is_none()
            || !redirect.username().is_empty() || redirect.password().is_some()
            || !matches!(redirect.path(), "/oauth/callback" | "/oauth/donus")
            || redirect.query().is_some() || redirect.fragment().is_some() {
            return Err(format!("{} OAuth uygulama ayarları geçersiz. İstemci bilgilerini ve dönüş adresini kontrol edin.", provider.name()));
        }
        Ok(())
    }

    pub(crate) fn authorization(&self, provider: Provider, address: &str, state: &str, verifier: &str, receive_only: bool) -> String {
        use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
        use sha2::{Digest, Sha256};
        let endpoint = match provider {
            Provider::Microsoft => microsoft_oauth_endpoint(address, "authorize"),
            Provider::Google => "https://accounts.google.com/o/oauth2/v2/auth".into(),
            Provider::Yandex => "https://oauth.yandex.com/authorize".into(),
        };
        let mut url = url::Url::parse(&endpoint).expect("OAuth adresi");
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let mut query = url.query_pairs_mut();
        query.extend_pairs([
            ("client_id", self.client_id.as_str()), ("redirect_uri", &self.redirect_uri),
            ("response_type", "code"), ("scope", provider.scopes(receive_only)),
            ("state", state), ("code_challenge", &challenge), ("code_challenge_method", "S256"),
            ("login_hint", address),
        ]);
        match provider {
            Provider::Google => { query.extend_pairs([("access_type", "offline"), ("prompt", "consent")]); }
            Provider::Yandex => { query.append_pair("force_confirm", "yes"); }
            Provider::Microsoft => {}
        }
        drop(query);
        url.into()
    }

    pub(crate) async fn exchange(&self, provider: Provider, address: &str, code: &str, verifier: &str) -> Result<OAuthTokens, String> {
        let mut fields = vec![("grant_type", "authorization_code"), ("code", code), ("code_verifier", verifier)];
        if provider != Provider::Yandex { fields.push(("redirect_uri", &self.redirect_uri)); }
        self.tokens(provider, address, fields).await.map_err(String::from)
    }

    async fn tokens(&self, provider: Provider, address: &str, mut fields: Vec<(&str, &str)>) -> Result<OAuthTokens, OAuthError> {
        let endpoint = match provider {
            Provider::Microsoft => microsoft_oauth_endpoint(address, "token"),
            Provider::Google => "https://oauth2.googleapis.com/token".into(),
            Provider::Yandex => "https://oauth.yandex.com/token".into(),
        };
        fields.push(("client_id", &self.client_id));
        if let Some(secret) = &self.client_secret { fields.push(("client_secret", secret)); }
        let wait = crate::config::configured_limits().map_or(30, |limits| limits.oauth_secs);
        let client = reqwest::Client::builder().https_only(true).redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(wait)).build().map_err(|_| "OAuth bağlantısı hazırlanamadı.")?;
        let mut response = client.post(endpoint).form(&fields).send().await.map_err(|error| {
            if error.is_timeout() { "OAuth sunucusu zamanında yanıt vermedi." } else { "OAuth sunucusuna ulaşılamadı." }
        })?;
        let status = response.status();
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| "OAuth yanıtı okunamadı.")? {
            if body.len() + chunk.len() > 64 * 1024 { return Err("OAuth yanıtı çok büyük.".into()); }
            body.extend_from_slice(&chunk);
        }
        if !status.is_success() {
            let error = serde_json::from_slice::<serde_json::Value>(&body).ok();
            return Err(match error.as_ref().and_then(|error| error["error"].as_str()) {
                Some("invalid_grant") => OAuthError::ReconnectRequired,
                Some("invalid_client" | "unauthorized_client") => "Sağlayıcı PluriMail OAuth uygulama kaydını kabul etmedi.".into(),
                Some("invalid_scope") => "Sağlayıcı posta izinlerini kabul etmedi. Uygulama kaydındaki IMAP ve SMTP izinlerini kontrol edin.".into(),
                _ => "Sağlayıcı OAuth belirteci vermedi.".into(),
            });
        }
        let tokens: OAuthTokens = serde_json::from_slice(&body).map_err(|_| "OAuth belirteci okunamadı.")?;
        if !tokens.token_type.eq_ignore_ascii_case("bearer") || tokens.expires_in == 0
            || tokens.access_token.is_empty() || !tokens.access_token.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err("OAuth erişim belirteci geçersiz.".into());
        }
        Ok(tokens)
    }
}

struct CachedAccess {
    sealed_refresh: String,
    access: String,
    expires: Instant,
}

type TokenSlot = Arc<Mutex<Option<CachedAccess>>>;

pub(crate) struct OAuthRuntime {
    path: PathBuf,
    cache: std::sync::Mutex<HashMap<String, TokenSlot>>,
}

impl OAuthRuntime {
    #[cfg(feature = "desktop")]
    pub(crate) fn validate_saved_apps(&self) -> Result<(), String> {
        for desktop in [false, true] {
            for provider in Self::registry(&self.settings_path(desktop))?.keys() {
                self.app_for(Provider::read(provider)?, desktop)?;
            }
        }
        Ok(())
    }

    pub(crate) fn new(root: &Path) -> Self {
        Self { path: root.join("oauth.toml"), cache: std::sync::Mutex::default() }
    }

    pub(crate) fn app(&self, provider: Provider) -> Result<OAuthApp, String> {
        self.app_for(provider, false)
    }

    pub(crate) fn app_for(&self, provider: Provider, desktop: bool) -> Result<OAuthApp, String> {
        let missing = || if desktop {
            format!("{} ile bağlanmak için Ayarlar → Posta sağlayıcıları bölümünde uygulama kaydınızı girin.", provider.name())
        } else {
            format!("{} ile bağlanmak için PluriMail OAuth uygulama kaydı gerekli.", provider.name())
        };
        let stored = Self::registry(&self.settings_path(desktop))?.remove(provider.key())
            .ok_or_else(missing)?;
        let client_secret = self.read_app_secret(&stored)?;
        let app = OAuthApp { client_id: stored.client_id, client_secret, redirect_uri: stored.redirect_uri };
        app.validate(provider, desktop)?;
        Ok(app)
    }

    fn read_app_secret(&self, stored: &StoredOAuthApp) -> Result<Option<String>, String> {
        match &stored.client_secret_vault {
            Some(secret) => self.vault()?.open(secret).map(Some).map_err(|_| "OAuth istemci sırrı kasadan okunamadı.".into()),
            None => Ok(stored.client_secret.clone()),
        }
    }

    fn settings_path(&self, desktop: bool) -> PathBuf {
        if desktop { self.path.with_file_name(DESKTOP_OAUTH_FILE) } else { self.path.clone() }
    }

    fn registry(path: &Path) -> Result<BTreeMap<String, StoredOAuthApp>, String> {
        match std::fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).map_err(|_| "OAuth ayar dosyası okunamadı.".into()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(_) => Err("OAuth ayar dosyası okunamadı.".into()),
        }
    }

    fn vault(&self) -> Result<Vault, String> {
        let root = self.path.parent().ok_or("OAuth ayar dizini bulunamadı.")?;
        Ok(Vault::new(&crate::setup::Setup::key(root)?))
    }

    pub(crate) fn save_app(&self, provider: Provider, mut app: OAuthApp, desktop: bool) -> Result<(), String> {
        let path = self.settings_path(desktop);
        let mut apps = Self::registry(&path)?;
        let vault = self.vault()?;
        if app.client_secret.is_none() && let Some(saved) = apps.get(provider.key()) && saved.client_id == app.client_id {
            app.client_secret = self.read_app_secret(saved)?;
        }
        app.validate(provider, desktop)?;
        apps.insert(provider.key().into(), StoredOAuthApp {
            client_id: app.client_id, redirect_uri: app.redirect_uri, client_secret: None,
            client_secret_vault: app.client_secret.as_deref().map(|secret| vault.seal(secret)).transpose()?,
        });
        for entry in apps.values_mut() {
            if let Some(secret) = entry.client_secret.take() && entry.client_secret_vault.is_none() {
                entry.client_secret_vault = Some(vault.seal(&secret)?);
            }
        }
        let content = toml::to_string(&apps).map_err(|_| "OAuth ayarı hazırlanamadı.")?;
        let root = self.path.parent().ok_or("OAuth ayar dizini bulunamadı.")?;
        let mut temporary = tempfile::NamedTempFile::new_in(root).map_err(|_| "Geçici OAuth dosyası açılamadı.")?;
        temporary.write_all(content.as_bytes()).and_then(|_| temporary.as_file().sync_all())
            .map_err(|_| "OAuth ayar dosyası yazılamadı.")?;
        temporary.persist(&path).map_err(|_| "OAuth ayar dosyası değiştirilemedi.")?;
        Ok(())
    }

    fn slot(&self, address: &str) -> Result<TokenSlot, String> {
        Ok(self.cache.lock().map_err(|_| "OAuth önbelleği açılamadı.")?
            .entry(address.into()).or_default().clone())
    }
}

#[derive(Clone)]
pub(crate) enum OAuthAccess {
    Initial(Provider, String),
    Saved {
        address: String,
        provider: Provider,
        pool: PgPool,
        vault: Arc<Vault>,
        runtime: Arc<OAuthRuntime>,
    },
}

#[derive(Debug)]
pub(crate) enum OAuthError {
    ReconnectRequired,
    Other(String),
}

impl From<String> for OAuthError {
    fn from(text: String) -> Self { Self::Other(text) }
}

impl From<&str> for OAuthError {
    fn from(text: &str) -> Self { Self::Other(text.into()) }
}

impl From<OAuthError> for String {
    fn from(error: OAuthError) -> Self {
        match error {
            OAuthError::ReconnectRequired => OAUTH_RECONNECT_REQUIRED.into(),
            OAuthError::Other(text) => text,
        }
    }
}

impl OAuthAccess {
    pub(crate) fn provider(&self) -> Provider {
        match self {
            Self::Initial(provider, _) | Self::Saved { provider, .. } => *provider,
        }
    }

    pub(crate) async fn token(&self) -> Result<String, OAuthError> {
        match self {
            Self::Initial(_, token) => Ok(token.clone()),
            Self::Saved { .. } => {
                let access = self.clone();
                tokio::spawn(async move { access.saved_token().await }).await
                    .map_err(|_| "OAuth belirteci yenilenemedi.".to_string())?
            }
        }
    }

    async fn saved_token(self) -> Result<String, OAuthError> {
        let (address, provider, pool, vault, runtime) = match self {
            Self::Initial(_, token) => return Ok(token),
            Self::Saved { address, provider, pool, vault, runtime } => (address, provider, pool, vault, runtime),
        };
        let slot = runtime.slot(&address)?;
        let mut cached = slot.lock().await;
        let query = "select secret from account where address = $1 and oauth_provider = $2";
        let sealed: String = sqlx::query_scalar(query).bind(&address).bind(provider.key())
            .fetch_one(&pool).await.map_err(|_| "OAuth hesabı okunamadı.")?;
        if let Some(access) = cached.as_ref().filter(|entry| entry.sealed_refresh == sealed && entry.expires > Instant::now()) {
            return Ok(access.access.clone());
        }
        let mut tx = pool.begin().await.map_err(|_| "OAuth hesabı açılamadı.")?;
        let sealed: String = sqlx::query_scalar("select secret from account where address = $1 and oauth_provider = $2 for update")
            .bind(&address).bind(provider.key())
            .fetch_one(&mut *tx).await.map_err(|_| "OAuth hesabı okunamadı.")?;
        let credential = vault.open(&sealed)?;
        let (app, refresh, desktop_client) = if let Some(stored) = credential.strip_prefix(DESKTOP_REFRESH_PREFIX) {
            let (id, refresh) = stored.split_once('\0').ok_or(OAuthError::ReconnectRequired)?;
            let app = runtime.app_for(provider, true).map_err(|_| OAuthError::ReconnectRequired)?;
            if app.client_id != id || refresh.is_empty() { return Err(OAuthError::ReconnectRequired); }
            (app, refresh, Some(id))
        } else {
            (runtime.app(provider)?, credential.as_str(), None)
        };
        let tokens = app.tokens(provider, &address, vec![("grant_type", "refresh_token"), ("refresh_token", refresh)]).await?;
        let sealed_refresh = if let Some(next) = tokens.refresh_token.as_deref().filter(|next| !next.is_empty() && *next != refresh) {
            let next = refresh_credential(next, desktop_client);
            let next = vault.seal(&next)?;
            sqlx::query("update account set secret = $2 where address = $1").bind(&address).bind(&next)
                .execute(&mut *tx).await.map_err(|_| "OAuth yenileme belirteci kaydedilemedi.")?;
            next
        } else { sealed };
        tx.commit().await.map_err(|_| "OAuth yenilemesi kaydedilemedi.")?;
        let entry = tokens.cached(sealed_refresh);
        let access = entry.access.clone();
        *cached = Some(entry);
        Ok(access)
    }
}

fn refresh_credential<'a>(refresh: &'a str, desktop_client: Option<&str>) -> std::borrow::Cow<'a, str> {
    match desktop_client {
        Some(id) => format!("{DESKTOP_REFRESH_PREFIX}{id}\0{refresh}").into(),
        None => refresh.into(),
    }
}

pub struct AccountBook {
    pool: PgPool,
    vault: Arc<Vault>,
    oauth: Option<Arc<OAuthRuntime>>,
}

#[derive(serde::Serialize)]
pub(crate) struct SenderChoice {
    pub hesap: String,
    pub adres: String,
    pub gonderebilir: bool,
    pub ayri_smtp: bool,
    #[serde(skip)]
    pub recipient_header: String,
}

#[derive(Clone, sqlx::FromRow)]
pub(crate) struct LocalFolder {
    pub id: i64,
    pub ad: String,
    pub sabit: bool,
    pub role: Option<String>,
    pub path: Option<String>,
}

/// A request could not be turned into a folder owned by the selected account.
pub(crate) enum FolderSelectionError {
    Database,
    Missing,
    Conflict,
}

/// Returns the system role represented by a retired local folder name.
/// Names are historical record values, not display translations.
fn historical_role(name: &str) -> Option<&'static str> {
    match name {
        "Gelen Kutusu" => Some("inbox"),
        "Gönderilen" => Some("sent"),
        "Taslaklar" => Some("drafts"),
        "Çöp Kutusu" | "Silinen Ögeler" => Some("trash"),
        "Gereksiz" | "Gereksiz E-posta" => Some("spam"),
        "Arşiv" => Some("archive"),
        _ => None,
    }
}

pub(crate) struct FolderError {
    pub(crate) code: &'static str,
    pub(crate) message: String,
    pub(crate) name: Option<String>,
}

impl FolderError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self { code, message: message.into(), name: None }
    }

    fn with_name(code: &'static str, message: String, name: &str) -> Self {
        Self { code, message, name: Some(name.into()) }
    }
}

impl From<String> for FolderError {
    fn from(message: String) -> Self { Self::new("klasor_islemi_basarisiz", message) }
}

impl From<&str> for FolderError {
    fn from(message: &str) -> Self { Self::new("klasor_islemi_basarisiz", message) }
}

impl From<FolderError> for String {
    fn from(error: FolderError) -> Self { error.message }
}

#[derive(sqlx::FromRow)]
pub(crate) struct FolderChoice {
    pub path: String,
    pub selectable: bool,
}

pub(crate) struct FolderSelection {
    pub path: String,
    pub previous: i64,
    pub target: i64,
    pub new_name: String,
}

#[derive(sqlx::FromRow)]
pub(crate) struct ConnectionSettings {
    pub id: i64,
    pub imap_host: String,
    pub imap_port: i32,
    pub imap_security: Option<String>,
    pub user_name: String,
    pub smtp_host: String,
    pub smtp_port: i32,
    pub smtp_security: Option<String>,
    pub smtp_user: Option<String>,
    pub smtp_separate_password: bool,
    pub smtp_enabled: bool,
    pub oauth_provider: Option<String>,
}

pub(crate) enum ConnectionError {
    Imap(crate::session::ImapIssue),
    Smtp,
    RefreshPermission,
    Store,
}

impl AccountBook {
    pub(crate) async fn connection(&self, address: &str) -> Result<Option<(String, i32, String)>, String> {
        sqlx::query_as("select imap_host, imap_port, user_name from account where address = $1")
            .bind(address).fetch_optional(&self.pool).await.map_err(|_| "hesap okunamadı".into())
    }

    pub async fn open(url: &str, key: &[u8; 32]) -> Result<Self, String> {
        let pool = crate::db::pool(url)
            .await
            .map_err(|_| "veritabanına bağlanılamadı".to_string())?;
        Ok(Self::from_pool(pool, key))
    }

    pub fn from_pool(pool: PgPool, key: &[u8; 32]) -> Self {
        Self { pool, vault: Arc::new(Vault::new(key)), oauth: None }
    }

    pub(crate) fn with_oauth(mut self, oauth: Arc<OAuthRuntime>) -> Self {
        self.oauth = Some(oauth);
        self
    }

    pub async fn add(
        &self,
        address: &str,
        imap_host: &str,
        imap_port: i32,
        smtp_host: &str,
        smtp_port: i32,
        user: &str,
        password: &str,
    ) -> Result<(), String> {
        let session = crate::session::Session::new(address);
        session
            .inbox_count(imap_host, imap_port as u16, user, password, false)
            .await?;
        self.save_connected(address, imap_host, imap_port, smtp_host, smtp_port, user, password)
            .await
    }

    pub async fn save_connected(
        &self,
        address: &str,
        imap_host: &str,
        imap_port: i32,
        smtp_host: &str,
        smtp_port: i32,
        user: &str,
        password: &str,
    ) -> Result<(), String> {
        let imap = Login { host: imap_host.into(), port: u16::try_from(imap_port).map_err(|_| "IMAP bağlantı noktası geçersiz.")?,
            security: Security::imap(imap_port as u16), user: user.into(), password: password.into(), oauth: None };
        let smtp = Login { host: smtp_host.into(), port: u16::try_from(smtp_port).map_err(|_| "SMTP bağlantı noktası geçersiz.")?,
            security: Security::smtp(smtp_port as u16), user: user.into(), password: password.into(), oauth: None };
        self.save_logins(address, &imap, Some(&smtp), None).await
    }

    pub(crate) async fn check_imap(imap: &Login) -> Result<(), ConnectionError> {
        use crate::session::ImapIssue;
        let mut client = crate::session::connect_login(imap).await
            .map_err(|error| ConnectionError::Imap(crate::session::imap_issue(&error)))?;
        tokio::time::timeout(crate::engine::wait(), client.examine("INBOX")).await
            .map_err(|_| ConnectionError::Imap(ImapIssue::InboxTimeout))?
            .map_err(|_| ConnectionError::Imap(ImapIssue::InboxUnavailable))?;
        Ok(())
    }

    async fn check_logins(imap: &Login, smtp: Option<&Login>) -> Result<(), ConnectionError> {
        let smtp_test = async {
            if let Some(smtp) = smtp {
                crate::outbound::check_smtp(smtp).await.map_err(|_| ConnectionError::Smtp)?;
            }
            Ok(())
        };
        let (incoming, outgoing) = tokio::join!(Self::check_imap(imap), smtp_test);
        incoming?;
        outgoing
    }

    pub(crate) async fn add_configured(&self, address: &str, imap: &Login, smtp: Option<&Login>) -> Result<(), ConnectionError> {
        Self::check_logins(imap, smtp).await?;
        self.save_logins(address, imap, smtp, None).await.map_err(|_| ConnectionError::Store)
    }

    pub(crate) async fn update_configured(&self, id: i64, address: &str, imap: &Login, smtp: Option<&Login>) -> Result<(), ConnectionError> {
        Self::check_logins(imap, smtp).await?;
        self.save_logins(address, imap, smtp, Some(id)).await.map_err(|_| ConnectionError::Store)
    }

    async fn save_logins(&self, address: &str, imap: &Login, smtp: Option<&Login>, existing: Option<i64>) -> Result<(), String> {
        self.save_connection(address, imap, smtp, existing, None, &imap.password).await.map(|_| ())
    }

    pub(crate) async fn add_oauth(&self, address: &str, provider: Provider, tokens: OAuthTokens, receive_only: bool,
        desktop_client: Option<&str>) -> Result<(), ConnectionError> {
        let refresh = tokens.refresh_token.as_deref().filter(|token| !token.is_empty())
            .ok_or(ConnectionError::RefreshPermission)?;
        let profile = provider.profile(address);
        let imap = Login { host: profile.imap.into(), port: 993, security: Security::Tls,
            user: address.into(), password: String::new(), oauth: Some(OAuthAccess::Initial(provider, tokens.access_token.clone())) };
        let smtp = (!receive_only).then(|| Login { host: profile.smtp.into(), port: profile.smtp_port,
            security: Security::smtp(profile.smtp_port), user: address.into(), password: String::new(),
            oauth: Some(OAuthAccess::Initial(provider, tokens.access_token.clone())) });
        Self::check_logins(&imap, smtp.as_ref()).await?;
        let credential = refresh_credential(refresh, desktop_client);
        let sealed = self.save_connection(address, &imap, smtp.as_ref(), None, Some(provider), &credential).await.map_err(|_| ConnectionError::Store)?;
        if let Some(runtime) = &self.oauth && let Ok(slot) = runtime.slot(address) {
            *slot.lock().await = Some(tokens.cached(sealed));
        }
        Ok(())
    }

    async fn save_connection(&self, address: &str, imap: &Login, smtp: Option<&Login>, existing: Option<i64>,
        provider: Option<Provider>, credential: &str) -> Result<String, String> {
        let secret = self.vault.seal(credential)?;
        let smtp_secret = smtp.filter(|login| login.password != imap.password)
            .map(|login| self.vault.seal(&login.password)).transpose()?;
        let smtp_user = smtp.filter(|login| login.user != imap.user).map(|login| login.user.as_str());
        let mut tx = self.pool.begin().await.map_err(|_| "hesap yazılamadı".to_string())?;
        if let Some(id) = existing {
            let current: Option<i64> = sqlx::query_scalar("select id from account where id = $1 and address = $2 for update")
                .bind(id).bind(address).fetch_optional(&mut *tx).await.map_err(|_| "Hesap okunamadı.")?;
            if current.is_none() { return Err("Hesap bulunamadı.".into()); }
        }
        let id: i64 = sqlx::query_scalar(
            "insert into account
                (address, imap_host, imap_port, smtp_host, smtp_port, user_name, secret, status,
                 imap_security, smtp_security, smtp_user, smtp_secret, smtp_enabled, oauth_provider, folder_setup_pending)
             values ($1, $2, $3, $4, $5, $6, $7, 'bagli', $8, $9, $10, $11, $12, $13, true)
             on conflict (address) do update set
                imap_host = excluded.imap_host,
                imap_port = excluded.imap_port,
                smtp_host = excluded.smtp_host,
                smtp_port = excluded.smtp_port,
                user_name = excluded.user_name,
                secret = excluded.secret,
                imap_security = excluded.imap_security,
                smtp_security = excluded.smtp_security,
                smtp_user = excluded.smtp_user,
                smtp_secret = excluded.smtp_secret,
                smtp_enabled = excluded.smtp_enabled,
                oauth_provider = excluded.oauth_provider,
                status = excluded.status
             returning id",
        )
        .bind(address)
        .bind(&imap.host)
        .bind(i32::from(imap.port))
        .bind(smtp.map_or("", |login| login.host.as_str()))
        .bind(smtp.map_or(0, |login| i32::from(login.port)))
        .bind(&imap.user)
        .bind(&secret)
        .bind(imap.security.name())
        .bind(smtp.map(|login| login.security.name()))
        .bind(smtp_user)
        .bind(smtp_secret)
        .bind(smtp.is_some())
        .bind(provider.map(Provider::key))
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| "hesap yazılamadı".to_string())?;
        Self::seed_local(&mut tx, id).await.map_err(String::from)?;
        if smtp.is_some() {
            sqlx::query("update outbound set status = 'queued', next_attempt_at = now()
                         where account = $1 and status = 'consent_required'")
                .bind(address).execute(&mut *tx).await.map_err(|_| "gönderim kuyruğu güncellenemedi")?;
        }
        tx.commit().await.map_err(|_| "hesap yazılamadı".to_string())?;
        Ok(secret)
    }

    pub async fn mark(&self, address: &str, status: &str) -> Result<(), String> {
        sqlx::query("update account set status = $2 where address = $1")
            .bind(address)
            .bind(status)
            .execute(&self.pool)
            .await
            .map_err(|_| "hesap yazılamadı".to_string())?;
        Ok(())
    }

    pub async fn states(&self) -> Result<Vec<(String, String)>, String> {
        let rows: Vec<(String, String)> = sqlx::query_as("select address, status from account order by address")
            .fetch_all(&self.pool)
            .await
            .map_err(|_| "hesap okunamadı".to_string())?;
        Ok(rows)
    }

    pub(crate) async fn displayed_states(&self) -> Result<Vec<(String, String, Option<i64>, i64)>, String> {
        sqlx::query_as("select address, case when status = 'bagli' and not smtp_enabled then 'salt_alim' else status end,
            sidebar_position, id from account order by address")
            .fetch_all(&self.pool).await.map_err(|_| "hesap okunamadı".into())
    }

    pub(crate) async fn sidebar_states(&self) -> Result<(Vec<(String, String)>, String), String> {
        let mut rows = self.displayed_states().await?;
        let default = rows.first().map(|row| row.0.clone()).unwrap_or_default();
        rows.sort_by_key(|row| (row.2.is_none(), row.2, row.3));
        Ok((rows.into_iter().map(|(address, status, _, _)| (address, status)).collect(), default))
    }

    pub(crate) async fn set_sidebar_order(&self, order: &[String]) -> Result<(), String> {
        sqlx::query("update account set sidebar_position = ordered.position
            from unnest($1::text[]) with ordinality as ordered(address, position)
            where account.address = ordered.address and sidebar_position is distinct from ordered.position")
            .bind(order).execute(&self.pool).await.map_err(|_| "Hesap sırası kaydedilemedi.")?;
        Ok(())
    }

    pub async fn state(&self, address: &str) -> Result<String, String> {
        sqlx::query_scalar("select status from account where address = $1")
            .bind(address)
            .fetch_one(&self.pool)
            .await
            .map_err(|_| "hesap okunamadı".to_string())
    }

    pub async fn mailboxes(&self) -> Result<Vec<(String, String, i32, String)>, String> {
        let rows: Vec<(String, String, i32, String)> = sqlx::query_as(
            "select address, imap_host, imap_port, user_name from account order by address",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|_| "hesap okunamadı".to_string())?;
        Ok(rows)
    }

    pub async fn save_folders(&self, address: &str, folders: &[(String, Option<String>)]) -> Result<(), String> {
        let id: i64 = sqlx::query_scalar("select id from account where address = $1")
            .bind(address)
            .fetch_one(&self.pool)
            .await
            .map_err(|_| "hesap okunamadi".to_string())?;
        let mut tx = self.pool.begin().await.map_err(|_| "klasor yazilamadi".to_string())?;
        for (path, role) in folders {
            sqlx::query(
                "insert into folder (account_id, path, role) values ($1, $2, $3)
                  on conflict (account_id, path) do update set role = excluded.role, present = true",
            )
            .bind(id)
            .bind(path)
            .bind(role)
            .execute(&mut *tx)
            .await
            .map_err(|_| "klasor yazilamadi".to_string())?;
        }
        tx.commit().await.map_err(|_| "klasor yazilamadi".to_string())
    }

    pub(crate) async fn refresh_folders(&self, address: &str) -> Result<Vec<RemoteFolder>, FolderError> {
        use crate::session::ImapError;
        let login = self.imap_login(address).await?.ok_or_else(|| FolderError::new("hesap_yok", "Hesap bulunamadı."))?;
        let folders = crate::session::list_remote(&login).await.map_err(|error| {
            let code = match &error {
                ImapError::ListRejected => "imap_liste_reddedildi",
                ImapError::ReconnectRequired => "consent_required",
                error if error.auth_rejected() => "imap_oturumu_reddedildi",
                _ => "klasor_listesi_alinamadi",
            };
            FolderError::new(code, String::from(error))
        })?;
        if folders.is_empty() { return Err(FolderError::new("klasor_listesi_bos", "Sunucu klasör listesi boş döndü.")); }
        self.save_inventory(address, &folders).await?;
        Ok(folders)
    }

    pub(crate) async fn save_inventory(&self, address: &str, folders: &[RemoteFolder]) -> Result<(), String> {
        if folders.is_empty() { return Err("Sunucu klasör listesi boş döndü.".into()); }
        let mut tx = self.pool.begin().await.map_err(|_| "Klasörler kaydedilemedi.".to_string())?;
        let id = Self::lock_account(&mut tx, address).await?;
        let paths: Vec<_> = folders.iter().map(|folder| folder.path.as_str()).collect();
        let mut changed = sqlx::query("update folder set present = false where account_id = $1 and present and path <> all($2)")
            .bind(id).bind(paths).execute(&mut *tx).await.map_err(|_| "Klasörler kaydedilemedi.")?.rows_affected() > 0;
        for folder in folders {
            let result = sqlx::query(
                "insert into folder (account_id, path, role, separator, selectable, present) values ($1, $2, $3, $4, $5, true)
                 on conflict (account_id, path) do update set role = excluded.role, separator = excluded.separator,
                   selectable = excluded.selectable, present = true
                 where (folder.role, folder.separator, folder.selectable, folder.present) is distinct from
                       (excluded.role, excluded.separator, excluded.selectable, true)",
            ).bind(id).bind(&folder.path).bind(folder.role).bind(&folder.separator).bind(folder.selectable)
                .execute(&mut *tx).await.map_err(|_| "Klasörler kaydedilemedi.")?;
            changed |= result.rows_affected() > 0;
        }
        let reviewed = sqlx::query(
            "update folder_map fm set needs_review = true from folder f
             where fm.account_id = $1 and fm.account_id = f.account_id and fm.server_path = f.path
               and not fm.needs_review and (not f.present or not f.selectable)",
        ).bind(id).execute(&mut *tx).await.map_err(|_| "Klasör bağlantıları güncellenemedi.")?;
        changed |= reviewed.rows_affected() > 0;
        changed |= Self::bind_initial_folders(&mut tx, id, address).await?;
        if changed { Self::bump_revision(&mut tx, address).await?; }
        tx.commit().await.map_err(|_| "Klasörler kaydedilemedi.".into())
    }

    async fn bind_initial_folders(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, id: i64, address: &str) -> Result<bool, String> {
        let roles: Vec<String> = sqlx::query_scalar(
            "with setup as (
                update account set folder_setup_pending = false where id = $1 and folder_setup_pending returning id
             ), candidates as (
                select f.account_id, f.role, min(f.path) as path from folder f join setup on setup.id = f.account_id
                where f.present and f.selectable and f.role is not null
                group by f.account_id, f.role having count(*) = 1
             ), bound as (
                insert into folder_map (account_id, server_path, local_folder_id)
                select f.account_id, f.path, lf.id from candidates f
                join local_folder lf on lf.account_id = f.account_id and lf.role = f.role
                where not exists (select 1 from folder_map fm where fm.account_id = f.account_id
                                  and (fm.server_path = f.path or fm.local_folder_id = lf.id))
                on conflict do nothing
                returning local_folder_id
             ) select lf.role from bound join local_folder lf on lf.id = bound.local_folder_id",
        ).bind(id).fetch_all(&mut **tx).await.map_err(|_| "Standart klasörler bağlanamadı.")?;
        if roles.iter().any(|role| role == "sent") { Self::resume_sent_copies(tx, address).await.map_err(String::from)?; }
        Ok(!roles.is_empty())
    }

    pub(crate) async fn standard_folders_bound(&self, address: &str) -> Result<bool, String> {
        let count: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "select count(*) {USABLE_MAPPINGS} where a.address = $1 and lf.role is not null",
        ))).bind(address).fetch_one(&self.pool).await.map_err(|_| "Standart klasörler okunamadı.")?;
        Ok(count as usize == Self::DEFAULT_FOLDERS.len())
    }

    pub async fn folders(&self, address: &str) -> Result<Vec<(String, Option<String>)>, String> {
        let rows: Vec<(String, Option<String>)> = sqlx::query_as(
            "select f.path, f.role from folder f
             join account a on a.id = f.account_id
             where a.address = $1 and f.present and f.selectable order by f.path",
        )
        .bind(address)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| "klasor okunamadi".to_string())?;
        Ok(rows)
    }

    const DEFAULT_FOLDERS: [(&'static str, &'static str); 6] = [
        ("Inbox", "inbox"), ("Sent", "sent"), ("Drafts", "drafts"),
        ("Trash", "trash"), ("Spam", "spam"), ("Archive", "archive"),
    ];

    pub async fn seed_local_folders(&self, address: &str) -> Result<(), String> {
        let mut tx = self.pool.begin().await.map_err(|_| "klasor yazilamadi".to_string())?;
        let id = Self::lock_account(&mut tx, address).await?;
        Self::seed_local(&mut tx, id).await.map_err(String::from)?;
        tx.commit().await.map_err(|_| "klasor yazilamadi".to_string())
    }

    async fn lock_account(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, address: &str) -> Result<i64, String> {
        sqlx::query_scalar("select id from account where address = $1 for update")
            .bind(address).fetch_optional(&mut **tx).await.map_err(|_| "Hesap okunamadı.")?
            .ok_or_else(|| "Hesap bulunamadı.".into())
    }

    /// Finds a current record by name. A retired system name resolves to its
    /// role only when the account has no current record with that name.
    async fn local_record_by_name(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, account: i64, name: &str,
    ) -> Result<Option<(i64, Option<String>)>, String> {
        let exact: Option<(i64, Option<String>)> = sqlx::query_as(
            "select id, role from local_folder where account_id = $1 and ad = $2",
        )
        .bind(account).bind(name)
        .fetch_optional(&mut **tx)
        .await
        .map_err(|_| "Yerel klasörler okunamadı.")?;
        if exact.is_some() { return Ok(exact); }
        let Some(role) = historical_role(name) else { return Ok(None); };
        Ok(sqlx::query_as("select id, role from local_folder where account_id = $1 and role = $2")
            .bind(account).bind(role)
            .fetch_optional(&mut **tx)
            .await
            .map_err(|_| "Yerel klasörler okunamadı.")?)
    }

    /// Returns the current record name represented by a submitted name.
    async fn local_name_by_history(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, account: i64, name: &str,
    ) -> Result<Option<String>, String> {
        let exact: Option<String> = sqlx::query_scalar(
            "select ad from local_folder where account_id = $1 and ad = $2",
        )
        .bind(account).bind(name)
        .fetch_optional(&mut **tx)
        .await
        .map_err(|_| "Yerel klasörler okunamadı.")?;
        if exact.is_some() { return Ok(exact); }
        let Some(role) = historical_role(name) else { return Ok(None); };
        Ok(sqlx::query_scalar("select ad from local_folder where account_id = $1 and role = $2")
            .bind(account).bind(role)
            .fetch_optional(&mut **tx)
            .await
            .map_err(|_| "Yerel klasörler okunamadı.")?)
    }

    async fn seed_local(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, id: i64) -> Result<(), FolderError> {
        for (index, (canonical, role)) in Self::DEFAULT_FOLDERS.iter().enumerate() {
            let existing_role: Option<i64> = sqlx::query_scalar(
                "select id from local_folder where account_id = $1 and role = $2",
            )
            .bind(id).bind(*role)
            .fetch_optional(&mut **tx)
            .await
            .map_err(|_| FolderError::new("klasor_yazilamadi", "Local folders could not be read."))?;
            if existing_role.is_some() { continue; }
            let ad = Self::available_folder_name(tx, id, canonical).await?;
            sqlx::query(
                "insert into local_folder (account_id, ad, sabit, sira, role) values ($1, $2, true, $3, $4)
                 on conflict (account_id, ad) do nothing",
            )
            .bind(id)
            .bind(ad)
            .bind(index as i32)
            .bind(*role)
            .execute(&mut **tx)
            .await
            .map_err(|_| FolderError::new("klasor_yazilamadi", "Local folders could not be written."))?;
        }
        Ok(())
    }

    /// Keeps a user folder with the canonical name and gives the system folder
    /// the first free English separator instead.
    async fn available_folder_name(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, account: i64, canonical: &str,
    ) -> Result<String, FolderError> {
        sqlx::query_scalar(
            "select candidate.ad from (
                select $2::text as ad, 0 as sira
                union all
                select format('%s (System)', $2::text), 1
                union all
                select format('%s (System %s)', $2::text, n), n + 1
                from generate_series(2, 1000) n
             ) candidate
             where not exists (select 1 from local_folder used
                               where used.account_id = $1 and used.ad = candidate.ad)
             order by candidate.sira limit 1",
        )
        .bind(account).bind(canonical)
        .fetch_one(&mut **tx)
        .await
        .map_err(|_| FolderError::new("klasor_yazilamadi", "A folder name could not be reserved."))
    }

    pub async fn local_folders(&self, address: &str) -> Result<Vec<(String, bool)>, String> {
        sqlx::query_as(
            "select lf.ad, lf.sabit from local_folder lf
             join account a on a.id = lf.account_id
             where a.address = $1 order by lf.sira, lf.ad",
        )
        .bind(address)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| "klasor okunamadi".to_string())
    }

    pub(crate) async fn folder_settings(&self, address: &str) -> Result<Vec<LocalFolder>, String> {
        sqlx::query_as(
            "select lf.id, lf.ad, lf.sabit, lf.role, max(f.path) filter (where f.present and f.selectable and not fm.needs_review) as path
             from local_folder lf join account a on a.id = lf.account_id
             left join folder_map fm on fm.account_id = lf.account_id and fm.local_folder_id = lf.id
             left join folder f on f.account_id = fm.account_id and f.path = fm.server_path
             where a.address = $1 group by lf.id order by lf.sira, lf.ad",
        ).bind(address).fetch_all(&self.pool).await.map_err(|_| "Klasörler okunamadı.".into())
    }

    /// Resolves the mailbox selection to one folder owned by the account.
    /// A numeric id is canonical; a name is accepted for saved links. A retired
    /// system name resolves to its role only when no current record has that name.
    pub(crate) async fn select_local_folder(
        &self, address: &str, id: Option<i64>, name: Option<&str>,
    ) -> Result<LocalFolder, FolderSelectionError> {
        let folders = self.folder_settings(address).await.map_err(|_| FolderSelectionError::Database)?;
        let by_id = id.and_then(|wanted| folders.iter().find(|folder| folder.id == wanted).cloned());
        let by_name = name.and_then(|wanted| {
            folders.iter().find(|folder| folder.ad == wanted).cloned()
                .or_else(|| historical_role(wanted)
                    .and_then(|role| folders.iter().find(|folder| folder.role.as_deref() == Some(role)).cloned()))
        });
        match (by_id, by_name) {
            (Some(by_id), Some(by_name)) if by_id.id == by_name.id => Ok(by_id),
            (Some(_), Some(_)) => Err(FolderSelectionError::Conflict),
            (Some(by_id), None) if id.is_some() && name.is_none() => Ok(by_id),
            (None, Some(by_name)) if id.is_none() && name.is_some() => Ok(by_name),
            (None, None) if id.is_none() && name.is_none() => folders
                .into_iter().find(|folder| folder.role.as_deref() == Some("inbox"))
                .ok_or(FolderSelectionError::Missing),
            _ => Err(FolderSelectionError::Missing),
        }
    }

    pub(crate) async fn folder_by_role(&self, address: &str, role: &str) -> Result<Option<LocalFolder>, String> {
        self.folder_settings(address).await
            .map(|folders| folders.into_iter().find(|folder| folder.role.as_deref() == Some(role)))
    }

    pub(crate) async fn folder_choices(&self, address: &str) -> Result<Vec<FolderChoice>, String> {
        sqlx::query_as(
            "select f.path, f.selectable from folder f
             join account a on a.id = f.account_id
             where a.address = $1 and f.present order by f.path",
        ).bind(address).fetch_all(&self.pool).await.map_err(|_| "Klasörler okunamadı.".into())
    }

    async fn bump_revision(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, address: &str) -> Result<(), String> {
        sqlx::query(
            "insert into mail_revision (account, revision) values ($1, 1)
             on conflict (account) do update set revision = mail_revision.revision + 1",
        )
        .bind(address)
        .execute(&mut **tx)
        .await
        .map_err(|_| "sayac guncellenemedi".to_string())?;
        Ok(())
    }

    pub async fn add_local_folder(&self, address: &str, ad: &str) -> Result<(), String> {
        self.create_local_folder(address, ad).await.map_err(String::from)
    }

    pub(crate) async fn create_local_folder(&self, address: &str, ad: &str) -> Result<(), FolderError> {
        let mut tx = self.pool.begin().await.map_err(|_| "Klasör eklenemedi.".to_string())?;
        let id = Self::lock_account(&mut tx, address).await?;
        Self::insert_local_folder(&mut tx, id, ad).await?;
        tx.commit().await.map_err(|_| "Klasör eklenemedi.".into())
    }

    pub(crate) async fn delete_local_folder(&self, address: &str, folder: i64) -> Result<(), FolderError> {
        let mut tx = self.pool.begin().await.map_err(|_| "Yerel klasör silinemedi.".to_string())?;
        let account = Self::lock_account(&mut tx, address).await?;
        let deleted = sqlx::query("delete from local_folder where account_id = $1 and id = $2 and not sabit and role is null")
            .bind(account).bind(folder).execute(&mut *tx).await.map_err(|_| "Yerel klasör silinemedi.")?;
        if deleted.rows_affected() == 0 {
            return Err(FolderError::new("klasor_silinemez", "Yalnızca bu hesaba eklediğiniz yerel klasörleri silebilirsiniz."));
        }
        Self::bump_revision(&mut tx, address).await?;
        tx.commit().await.map_err(|_| "Yerel klasör silinemedi.".into())
    }

    async fn insert_local_folder(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, account: i64, name: &str) -> Result<i64, FolderError> {
        let name = name.trim();
        if name.is_empty() || name.contains(['\r', '\n', '\0']) {
            return Err(FolderError::new("klasor_adi_gecersiz", "Yeni yerel klasörün adını girin."));
        }
        sqlx::query_scalar(
            "insert into local_folder (account_id, ad, sabit, sira)
             values ($1, $2, false, (select coalesce(max(sira), -1) + 1 from local_folder where account_id = $1))
             on conflict (account_id, ad) do nothing returning id",
        )
        .bind(account).bind(name).fetch_optional(&mut **tx).await.map_err(|_| "Yerel klasör eklenemedi.")?
        .ok_or_else(|| FolderError::with_name("klasor_adi_kullaniliyor", format!("{name} adlı bir yerel klasör zaten var."), name))
    }

    pub(crate) async fn save_folder_links(&self, address: &str, selections: &[FolderSelection]) -> Result<bool, FolderError> {
        let mut tx = self.pool.begin().await.map_err(|_| "Eşleştirmeler kaydedilemedi.".to_string())?;
        let account = Self::lock_account(&mut tx, address).await?;
        let current: Vec<(String, i64)> = sqlx::query_as(
            "select f.path, coalesce(lf.id, 0) from folder f
             left join folder_map fm on fm.account_id = f.account_id and fm.server_path = f.path and not fm.needs_review
             left join local_folder lf on lf.id = fm.local_folder_id and lf.account_id = f.account_id
             where f.account_id = $1 and f.present and f.selectable",
        ).bind(account).fetch_all(&mut *tx).await.map_err(|_| "Sunucu klasörleri okunamadı.")?;
        let mut current: HashMap<_, _> = current.into_iter().collect();
        if selections.len() != current.len() || !selections.iter().all(|row| current.remove(&row.path) == Some(row.previous)) {
            return Err(FolderError::new("esleme_degisti", "Klasör listesi veya bağlantılar değişti. Seçimlerinizi gözden geçirin."));
        }

        let locals: Vec<(i64, String, Option<String>)> = sqlx::query_as("select id, ad, role from local_folder where account_id = $1")
            .bind(account).fetch_all(&mut *tx).await.map_err(|_| "Yerel klasörler okunamadı.")?;
        let mut assigned = HashSet::new();
        let mut changed_paths = Vec::new();
        let mut paths = Vec::new();
        let mut targets = Vec::new();
        let mut sent_changed = false;
        for row in selections {
            let target = match row.target {
                -1 => Self::insert_local_folder(&mut tx, account, &row.new_name).await?,
                0 => 0,
                id => {
                    let Some((_, name, role)) = locals.iter().find(|(local, _, _)| *local == id) else {
                        return Err(FolderError::new("yerel_klasor_yok", "Seçilen yerel klasör bu hesaba ait değil."));
                    };
                    if !assigned.insert(id) {
                        return Err(FolderError::with_name("birden_cok_esleme", format!("{name} için yalnızca bir sunucu klasörü seçin."), name));
                    }
                    sent_changed |= row.previous != id && role.as_deref() == Some("sent");
                    id
                }
            };
            if target == row.previous { continue; }
            changed_paths.push(row.path.as_str());
            if target != 0 {
                paths.push(row.path.as_str());
                targets.push(target);
            }
        }
        if changed_paths.is_empty() { return Ok(false); }

        sqlx::query("delete from folder_map where account_id = $1
                     and (server_path = any($2) or (needs_review and local_folder_id = any($3)))")
            .bind(account).bind(changed_paths).bind(&targets).execute(&mut *tx).await.map_err(|_| "Eşleştirmeler kaydedilemedi.")?;
        sqlx::query("insert into folder_map (account_id, server_path, local_folder_id)
                     select $1, path, local_id from unnest($2::text[], $3::bigint[]) as item(path, local_id)")
            .bind(account).bind(paths).bind(targets).execute(&mut *tx).await.map_err(|_| "Eşleştirmeler kaydedilemedi.")?;
        if sent_changed { Self::resume_sent_copies(&mut tx, address).await?; }
        Self::bump_revision(&mut tx, address).await?;
        tx.commit().await.map_err(|_| "Eşleştirmeler kaydedilemedi.".to_string())?;
        Ok(true)
    }

    pub async fn map_folder(&self, address: &str, server_path: &str, yerel: &str) -> Result<(), String> {
        self.change_folder(address, server_path, yerel, None).await.map_err(String::from)
    }

    pub(crate) async fn change_folder(&self, address: &str, server_path: &str, yerel: &str, expected: Option<&str>) -> Result<(), FolderError> {
        let mut tx = self.pool.begin().await.map_err(|_| "Eşleştirme kaydedilemedi.".to_string())?;
        let id = Self::lock_account(&mut tx, address).await?;
        let found: bool = sqlx::query_scalar("select exists (select 1 from folder where account_id = $1 and path = $2 and present and selectable)")
            .bind(id).bind(server_path).fetch_one(&mut *tx).await.map_err(|_| "Sunucu klasörü okunamadı.")?;
        if !found { return Err(FolderError::new("sunucu_klasoru_secilemez", "Bu sunucu klasörü seçilemiyor. Listeyi yenileyin.")); }
        let local = Self::local_record_by_name(&mut tx, id, yerel).await.map_err(|_| "esleme yazilamadi".to_string())?;
        let (local, role) = local.ok_or_else(|| FolderError::new("yerel_klasor_yok", "Yerel klasör bulunamadı."))?;
        let links: Vec<(String, i64, bool)> = sqlx::query_as(
            "select fm.server_path, fm.local_folder_id, fm.needs_review from folder_map fm
             join local_folder lf on lf.id = fm.local_folder_id and lf.account_id = fm.account_id
             where fm.account_id = $1 and (fm.server_path = $2 or (fm.local_folder_id = $3 and not fm.needs_review))",
        ).bind(id).bind(server_path).bind(local).fetch_all(&mut *tx).await.map_err(|_| "Eşleştirme okunamadı.")?;
        if links.iter().any(|(path, owner, _)| path == server_path && *owner != local) {
            return Err(FolderError::new("sunucu_klasoru_bagli", "Bu sunucu klasörü başka bir yerel klasöre bağlı."));
        }
        let current = links.iter().find(|(_, owner, needs_review)| *owner == local && !needs_review)
            .map(|(path, _, _)| path.as_str()).unwrap_or("");
        if expected.is_some_and(|path| path != current) {
            return Err(FolderError::new("esleme_degisti", "Eşleştirme değişti. Sayfayı yenileyin."));
        }
        sqlx::query("delete from folder_map where account_id = $1 and local_folder_id = $2 and server_path <> $3")
            .bind(id).bind(local).bind(server_path)
            .execute(&mut *tx)
            .await
            .map_err(|_| "esleme yazilamadi".to_string())?;
        sqlx::query(
            "insert into folder_map (account_id, server_path, local_folder_id) values ($1, $2, $3)
             on conflict (account_id, server_path) do update set local_folder_id = excluded.local_folder_id, needs_review = false",
        )
        .bind(id)
        .bind(server_path)
        .bind(local)
        .execute(&mut *tx)
        .await
        .map_err(|_| "esleme yazilamadi".to_string())?;
        if role.as_deref() == Some("sent") && current != server_path {
            Self::resume_sent_copies(&mut tx, address).await?;
        }
        Self::bump_revision(&mut tx, address).await?;
        tx.commit().await.map_err(|_| "Eşleştirme kaydedilemedi.".into())
    }

    async fn resume_sent_copies(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, address: &str) -> Result<(), FolderError> {
        sqlx::query("update outbound set next_attempt_at = now() where account = $1 and status = 'no_copy'")
            .bind(address).execute(&mut **tx).await
            .map_err(|_| FolderError::new("kopya_kuyrugu_guncellenemedi", "The sent-copy queue could not be updated."))?;
        Ok(())
    }

    pub async fn unmap_folder(&self, address: &str, server_path: &str) -> Result<(), String> {
        self.remove_folder_link(address, server_path, None).await.map_err(String::from)
    }

    pub(crate) async fn remove_folder_link(&self, address: &str, server_path: &str, expected: Option<&str>) -> Result<(), FolderError> {
        let mut tx = self.pool.begin().await.map_err(|_| "Bağlantı kaldırılamadı.".to_string())?;
        let id = Self::lock_account(&mut tx, address).await?;
        let expected = match expected {
            None => None,
            Some(name) => Self::local_name_by_history(&mut tx, id, name).await
                .map_err(|_| "esleme kaldirilamadi".to_string())?
                .or(Some(name.to_string())),
        };
        let result = sqlx::query("delete from folder_map fm where account_id = $1 and server_path = $2
              and ($3::text is null or exists (select 1 from local_folder lf where lf.id = fm.local_folder_id
                   and lf.account_id = fm.account_id and lf.ad = $3))")
            .bind(id)
            .bind(server_path)
            .bind(expected.as_deref())
            .execute(&mut *tx)
            .await
            .map_err(|_| "esleme kaldirilamadi".to_string())?;
        if result.rows_affected() == 0 && expected.is_some() {
            return Err(FolderError::new("esleme_degisti", "Eşleştirme değişti. Sayfayı yenileyin."));
        }
        Self::bump_revision(&mut tx, address).await?;
        tx.commit().await.map_err(|_| "Bağlantı kaldırılamadı.".into())
    }

    pub async fn unmapped_folders(&self, address: &str) -> Result<Vec<String>, String> {
        sqlx::query_scalar(
            "select f.path from folder f
             join account a on a.id = f.account_id
             where a.address = $1 and f.present and f.selectable
               and not exists (select 1 from folder_map fm where fm.account_id = f.account_id and fm.server_path = f.path and not fm.needs_review)
             order by f.path",
        )
        .bind(address)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| "klasor okunamadi".to_string())
    }

    pub async fn resolve_server(&self, address: &str, yerel: &str) -> Result<Vec<String>, String> {
        let paths: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "select f.path {USABLE_MAPPINGS} where a.address = $1 and lf.ad = $2"
        )))
        .bind(address)
        .bind(yerel)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| "esleme okunamadi".to_string())?;
        let current: bool = sqlx::query_scalar(
            "select exists (select 1 from local_folder lf join account a on a.id = lf.account_id
             where a.address = $1 and lf.ad = $2)",
        )
        .bind(address).bind(yerel)
        .fetch_one(&self.pool)
        .await
        .map_err(|_| "esleme okunamadi".to_string())?;
        if current { return Ok(paths); }
        if let Some(role) = historical_role(yerel) {
            let path = self.role_path(address, role).await?;
            return Ok(path.into_iter().collect());
        }
        Ok(Vec::new())
    }

    pub async fn local_path(&self, address: &str, yerel: &str) -> Result<Option<String>, String> {
        Ok(self.resolve_server(address, yerel).await?.into_iter().next())
    }

    pub(crate) async fn local_path_id(&self, address: &str, folder: i64) -> Result<Option<String>, String> {
        sqlx::query_scalar(sqlx::AssertSqlSafe(format!("select f.path {USABLE_MAPPINGS} where a.address = $1 and lf.id = $2")))
            .bind(address).bind(folder).fetch_optional(&self.pool).await.map_err(|_| "Eşleştirme okunamadı.".into())
    }

    pub(crate) async fn role_path(&self, address: &str, role: &str) -> Result<Option<String>, String> {
        sqlx::query_scalar(sqlx::AssertSqlSafe(format!("select f.path {USABLE_MAPPINGS} where a.address = $1 and lf.role = $2")))
            .bind(address).bind(role).fetch_optional(&self.pool).await.map_err(|_| "Eşleştirme okunamadı.".into())
    }

    pub async fn sent_folder(&self, address: &str) -> Result<Option<String>, String> {
        self.role_path(address, "sent").await
    }

    pub async fn draft_folder(&self, address: &str) -> Result<Option<String>, String> {
        self.role_path(address, "drafts").await
    }

    pub async fn trash_folder(&self, address: &str) -> Result<Option<String>, String> {
        self.role_path(address, "trash").await
    }

    pub async fn junk_folder(&self, address: &str) -> Result<Option<String>, String> {
        self.role_path(address, "spam").await
    }

    pub async fn archive_folder(&self, address: &str) -> Result<Option<String>, String> {
        self.role_path(address, "archive").await
    }

    pub(crate) async fn server_available(&self, address: &str, path: &str) -> Result<bool, String> {
        sqlx::query_scalar("select exists (select 1 from folder f join account a on a.id = f.account_id
             where a.address = $1 and f.path = $2 and f.present and f.selectable)")
            .bind(address).bind(path).fetch_one(&self.pool).await.map_err(|_| "Klasör okunamadı.".into())
    }

    pub async fn addresses(&self) -> Result<Vec<String>, String> {
        let rows: Vec<(String,)> =
            sqlx::query_as("select address from account order by address")
                .fetch_all(&self.pool)
                .await
                .map_err(|_| "hesap okunamadı".to_string())?;
        Ok(rows.into_iter().map(|row| row.0).collect())
    }

    pub async fn remove(&self, address: &str, root: &std::path::Path) -> Result<(), String> {
        let mut files = self.pool.begin().await.map_err(|_| "hesap silinemedi".to_string())?;
        crate::backup::protect_files(&mut files).await?;
        if self.count(address).await? == 0 {
            return Err("hesap yok".to_string());
        }
        let paths: Vec<(String,)> = sqlx::query_as("select path from outbound where account = $1")
            .bind(address)
            .fetch_all(&self.pool)
            .await
            .map_err(|_| "hesap silinemedi".to_string())?;
        let mut tx = self.pool.begin().await.map_err(|_| "hesap silinemedi".to_string())?;
        for sql in [
            "delete from message_text where account = $1",
            "delete from mail_row where account = $1",
            "delete from folder_mark where account = $1",
            "delete from outbound where account = $1",
            "delete from mail_revision where account = $1",
            "delete from folder_map where account_id = (select id from account where address = $1)",
            "delete from local_folder where account_id = (select id from account where address = $1)",
            "delete from folder where account_id = (select id from account where address = $1)",
            "delete from account where address = $1",
        ] {
            sqlx::query(sql)
                .bind(address)
                .execute(&mut *tx)
                .await
                .map_err(|_| "hesap silinemedi".to_string())?;
        }
        tx.commit().await.map_err(|_| "hesap silinemedi".to_string())?;
        if let Some(runtime) = &self.oauth && let Ok(mut cache) = runtime.cache.lock() { cache.remove(address); }
        for (path,) in &paths {
            let file = std::path::PathBuf::from(path);
            if file.starts_with(root) {
                std::fs::remove_file(&file).ok();
            }
        }
        files.commit().await.map_err(|_| "hesap silinemedi".to_string())?;
        for sql in [
            "select count(*) from account where address = $1",
            "select count(*) from message_text where account = $1",
            "select count(*) from mail_row where account = $1",
            "select count(*) from folder_mark where account = $1",
            "select count(*) from outbound where account = $1",
            "select count(*) from mail_revision where account = $1",
            "select count(*) from folder_map where account_id = (select id from account where address = $1)",
            "select count(*) from local_folder where account_id = (select id from account where address = $1)",
            "select count(*) from folder where account_id = (select id from account where address = $1)",
        ] {
            let left: i64 = sqlx::query_scalar(sql)
                .bind(address)
                .fetch_one(&self.pool)
                .await
                .map_err(|_| "hesap silinemedi".to_string())?;
            if left != 0 {
                return Err("kalinti kaldi".to_string());
            }
        }
        Ok(())
    }

    pub async fn count(&self, address: &str) -> Result<i64, String> {
        sqlx::query_scalar("select count(*) from account where address = $1")
            .bind(address)
            .fetch_one(&self.pool)
            .await
            .map_err(|_| "hesap sayılamadı".to_string())
    }

    pub async fn smtp(&self, address: &str) -> Result<(String, i32), String> {
        sqlx::query_as("select smtp_host, smtp_port from account where address = $1")
            .bind(address)
            .fetch_one(&self.pool)
            .await
            .map_err(|_| "smtp okunamadı".to_string())
    }

    pub(crate) async fn connection_settings(&self, address: &str) -> Result<Option<ConnectionSettings>, String> {
        sqlx::query_as("select id, imap_host, imap_port, imap_security, user_name, smtp_host, smtp_port,
            smtp_security, smtp_user, smtp_secret is not null as smtp_separate_password, smtp_enabled, oauth_provider
            from account where address = $1")
            .bind(address).fetch_optional(&self.pool).await.map_err(|_| "Bağlantı ayarları okunamadı.".into())
    }

    pub async fn imap_login(&self, address: &str) -> Result<Option<Login>, String> {
        let row = sqlx::query_as("select imap_host, imap_port, imap_security, user_name, secret, oauth_provider from account where address = $1")
            .bind(address).fetch_optional(&self.pool).await.map_err(|_| "IMAP ayarları okunamadı.")?;
        row.map(|row| self.read_login(address, row, Security::imap)).transpose()
    }

    pub(crate) async fn smtp_login(&self, address: &str) -> Result<Option<Login>, String> {
        let row = sqlx::query_as("select smtp_host, smtp_port, smtp_security, coalesce(smtp_user, user_name),
            coalesce(smtp_secret, secret), oauth_provider from account where address = $1 and smtp_enabled")
            .bind(address).fetch_optional(&self.pool).await.map_err(|_| "SMTP ayarları okunamadı.")?;
        row.map(|row| self.read_login(address, row, Security::smtp)).transpose()
    }

    pub(crate) async fn senders(&self, account: Option<&str>) -> Result<Vec<SenderChoice>, String> {
        let rows: Vec<(String, String, bool, bool, String)> = sqlx::query_as(
            "select a.address, a.address, a.smtp_enabled, false, a.recipient_header
             from account a where ($1::text is null or a.address = $1)
             union all
             select a.address, i.address, a.smtp_enabled or i.smtp_host is not null, i.smtp_host is not null, a.recipient_header
             from account a join sender_identity i on i.account_id = a.id
             where ($1::text is null or a.address = $1)
             order by 1, 2"
        ).bind(account).fetch_all(&self.pool).await.map_err(|_| "Gönderim adresleri okunamadı.")?;
        Ok(rows.into_iter().map(|(hesap, adres, gonderebilir, ayri_smtp, recipient_header)| {
            SenderChoice { hesap, adres, gonderebilir, ayri_smtp, recipient_header }
        }).collect())
    }

    pub(crate) async fn sender(&self, account: &str, address: &str) -> Result<Option<(String, bool)>, String> {
        sqlx::query_as(
            "select case when lower(a.address) = lower($2) then a.address else i.address end,
                    a.smtp_enabled or i.smtp_host is not null
             from account a left join sender_identity i on i.account_id = a.id and i.address = lower($2)
             where a.address = $1 and (lower(a.address) = lower($2) or i.address is not null)"
        ).bind(account).bind(address).fetch_optional(&self.pool).await.map_err(|_| "Gönderim adresi okunamadı.".into())
    }

    pub(crate) async fn sender_smtp(&self, account: &str, address: &str) -> Result<Option<Login>, String> {
        let row = sqlx::query_as(
            "select coalesce(i.smtp_host, a.smtp_host), coalesce(i.smtp_port, a.smtp_port),
                    coalesce(i.smtp_security, a.smtp_security), coalesce(i.smtp_user, a.smtp_user, a.user_name),
                    coalesce(i.smtp_secret, a.smtp_secret, a.secret),
                    case when i.smtp_host is null then a.oauth_provider end
             from account a join sender_identity i on i.account_id = a.id
             where a.address = $1 and i.address = $2 and (i.smtp_host is not null or a.smtp_enabled)"
        ).bind(account).bind(address).fetch_optional(&self.pool).await.map_err(|_| "Gönderim adresinin SMTP ayarları okunamadı.")?;
        row.map(|row| self.read_login(account, row, Security::smtp)).transpose()
    }

    pub(crate) async fn save_sender(&self, account: &str, address: &str, smtp: Option<&Login>) -> Result<(), String> {
        if address.eq_ignore_ascii_case(account) {
            return Err("Posta kutusunun kendi adresi zaten kullanılabilir.".into());
        }
        let secret = if let Some(smtp) = smtp {
            crate::outbound::check_smtp(smtp).await?;
            Some(self.vault.seal(&smtp.password)?)
        } else { None };
        let result = sqlx::query(
            "insert into sender_identity (account_id, address, smtp_host, smtp_port, smtp_security, smtp_user, smtp_secret)
             select id, $2, $3, $4, $5, $6, $7 from account where address = $1
             on conflict (account_id, address) do update
             set smtp_host = excluded.smtp_host, smtp_port = excluded.smtp_port, smtp_security = excluded.smtp_security,
                 smtp_user = excluded.smtp_user, smtp_secret = excluded.smtp_secret"
        ).bind(account).bind(address).bind(smtp.map(|login| login.host.as_str()))
            .bind(smtp.map(|login| i32::from(login.port))).bind(smtp.map(|login| login.security.name()))
            .bind(smtp.map(|login| login.user.as_str())).bind(secret)
            .execute(&self.pool).await.map_err(|_| "Gönderim adresi kaydedilemedi.")?;
        if result.rows_affected() == 0 { return Err("Posta kutusu bulunamadı.".into()); }
        Ok(())
    }

    pub(crate) async fn remove_sender(&self, account: &str, address: &str) -> Result<(), String> {
        sqlx::query("delete from sender_identity where account_id = (select id from account where address = $1) and address = $2")
            .bind(account).bind(address).execute(&self.pool).await.map_err(|_| "Gönderim adresi kaldırılamadı.")?;
        Ok(())
    }

    pub(crate) async fn save_recipient_header(&self, account: &str, header: &str) -> Result<(), String> {
        let result = sqlx::query("update account set recipient_header = $2 where address = $1")
            .bind(account).bind(header).execute(&self.pool).await.map_err(|_| "Teslimat başlığı kaydedilemedi.")?;
        if result.rows_affected() == 0 { return Err("Posta kutusu bulunamadı.".into()); }
        Ok(())
    }

    fn read_login(&self, address: &str, (host, port, security, user, secret, provider): (String, i32, Option<String>, String, String, Option<String>),
        legacy: fn(u16) -> Security) -> Result<Login, String> {
        let port = u16::try_from(port).map_err(|_| "Sunucunun bağlantı noktası okunamadı.")?;
        let security = Security::read(security.as_deref(), legacy(port))?;
        let (password, oauth) = if let Some(provider) = provider {
            let provider = Provider::read(&provider)?;
            let profile = provider.profile(address);
            if user != address || !((host == profile.imap && port == 993 && security == Security::Tls)
                || (host == profile.smtp && port == profile.smtp_port && security == Security::smtp(port))) {
                return Err("OAuth posta sunucusu ayarları geçersiz.".into());
            }
            let runtime = self.oauth.clone().ok_or("OAuth uygulama ayarları bulunamadı.")?;
            (String::new(), Some(OAuthAccess::Saved {
                address: address.into(), provider, pool: self.pool.clone(), vault: Arc::clone(&self.vault), runtime,
            }))
        } else { (self.vault.open(&secret)?, None) };
        Ok(Login { host, port, security, user, password, oauth })
    }

    pub async fn secret(&self, address: &str) -> Result<String, String> {
        sqlx::query_scalar("select secret from account where address = $1")
            .bind(address)
            .fetch_one(&self.pool)
            .await
            .map_err(|_| "sır okunamadı".to_string())
    }

    pub async fn open_secret(&self, address: &str) -> Result<String, String> {
        let stored = self.secret(address).await?;
        self.vault.open(&stored)
    }
}

pub struct Oauth {
    pool: PgPool,
    vault: Vault,
}

impl Oauth {
    pub async fn open(url: &str, key: &[u8; 32]) -> Result<Self, String> {
        let pool = crate::db::pool(url)
            .await
            .map_err(|_| "veritabanına bağlanılamadı".to_string())?;
        Ok(Self {
            pool,
            vault: Vault::new(key),
        })
    }

    pub fn from_pool(pool: PgPool, key: &[u8; 32]) -> Self {
        Self { pool, vault: Vault::new(key) }
    }

    pub async fn begin(&self, provider: &str) -> Result<String, String> {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(|_| "durum üretilemedi".to_string())?;
        let state = bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
        sqlx::query(
            "insert into oauth_request (provider, state) values ($1, $2)
             on conflict (provider) do update set state = excluded.state",
        )
        .bind(provider)
        .bind(&state)
        .execute(&self.pool)
        .await
        .map_err(|_| "istek yazılamadı".to_string())?;
        Ok(state)
    }

    pub async fn finish(
        &self,
        provider: &str,
        state: &str,
        code: &str,
        registered: bool,
    ) -> Result<(), String> {
        if !registered || code.is_empty() {
            return Err("sağlayıcı kaydı yok".to_string());
        }
        let known: Option<String> =
            sqlx::query_scalar("select state from oauth_request where provider = $1")
                .bind(provider)
                .fetch_optional(&self.pool)
                .await
                .map_err(|_| "istek okunamadı".to_string())?;
        if known.as_deref() != Some(state) {
            return Err("durum uyuşmadı".to_string());
        }
        let secret = self.vault.seal(code)?;
        let mut tx = self.pool.begin().await.map_err(|_| "yazma açılamadı".to_string())?;
        sqlx::query("delete from oauth_request where provider = $1 and state = $2")
            .bind(provider)
            .bind(state)
            .execute(&mut *tx)
            .await
            .map_err(|_| "istek silinemedi".to_string())?;
        sqlx::query(
            "insert into oauth_account (provider, secret) values ($1, $2)
             on conflict (provider) do nothing",
        )
        .bind(provider)
        .bind(secret)
        .execute(&mut *tx)
        .await
        .map_err(|_| "hesap yazılamadı".to_string())?;
        tx.commit().await.map_err(|_| "yazma tamamlanamadı".to_string())
    }

    pub async fn accounts(&self, provider: &str) -> Result<i64, String> {
        sqlx::query_scalar("select count(*) from oauth_account where provider = $1")
            .bind(provider)
            .fetch_one(&self.pool)
            .await
            .map_err(|_| "hesap sayılamadı".to_string())
    }

    pub async fn pending(&self, provider: &str) -> Result<bool, String> {
        let state: Option<String> =
            sqlx::query_scalar("select state from oauth_request where provider = $1")
                .bind(provider)
                .fetch_optional(&self.pool)
                .await
                .map_err(|_| "istek okunamadı".to_string())?;
        Ok(state.is_some())
    }

    pub async fn stored(&self, provider: &str) -> Result<String, String> {
        sqlx::query_scalar("select secret from oauth_account where provider = $1")
            .bind(provider)
            .fetch_one(&self.pool)
            .await
            .map_err(|_| "sır okunamadı".to_string())
    }
}
