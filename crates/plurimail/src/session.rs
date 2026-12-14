// Bu dosyaya uygulanan AGPL-3.0 ek koşulları depo kökündeki NOTICE.md dosyasındadır.

use std::collections::HashMap;
use std::fmt::Debug;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use async_imap::imap_proto::{MailboxDatum, NameAttribute, RequestId, Response, Status};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::Mutex;
use tokio::time::timeout;
use tokio_native_tls::native_tls::TlsConnector;

#[derive(Clone, Copy)]
pub enum Link {
    Watcher,
    Command,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    Network,
    Auth,
}

enum State {
    Down,
    Up,
    Faulty,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct RemoteFolder {
    pub path: String,
    pub role: Option<&'static str>,
    pub separator: Option<String>,
    pub selectable: bool,
}

pub(crate) async fn list_held<S: ImapTransport>(
    session: &mut async_imap::Session<S>, special_use: bool,
) -> Result<Vec<RemoteFolder>, ImapError> {
    let mut folders = Vec::new();
    let plain = "LIST \"\" \"*\"";
    for command in [special_use.then_some("LIST \"\" \"*\" RETURN (SPECIAL-USE)"), Some(plain)].into_iter().flatten() {
        folders.clear();
        let accepted = crate::engine::selected_command(session, command, |response| {
            let Response::MailboxData(MailboxDatum::List(data)) = response else { return };
            let path = decode_utf7(&data.name);
            let (path, role) = if path.eq_ignore_ascii_case("INBOX") {
                ("INBOX".to_string(), Some("inbox"))
            } else {
                let role = data.name_attributes.iter().find_map(|attribute| match attribute {
                    NameAttribute::Sent => Some("sent"),
                    NameAttribute::Drafts => Some("drafts"),
                    NameAttribute::Trash => Some("trash"),
                    NameAttribute::Junk => Some("spam"),
                    NameAttribute::Archive => Some("archive"),
                    _ => None,
                });
                (path, role)
            };
            let selectable = !data.name_attributes.iter().any(|attribute| match attribute {
                NameAttribute::NoSelect => true,
                NameAttribute::Extension(name) => name.eq_ignore_ascii_case("\\NonExistent"),
                _ => false,
            });
            folders.push(RemoteFolder { path, role, separator: data.delimiter.as_deref().map(str::to_owned), selectable });
        }).await?;
        if accepted { return Ok(folders); }
    }
    Err(ImapError::ListRejected)
}

pub(crate) async fn list_remote(login: &Login) -> Result<Vec<RemoteFolder>, ImapError> {
    let mut session = connect_login(login).await?;
    let capabilities = timeout(crate::engine::wait(), session.capabilities()).await
        .map_err(|_| "IMAP özellikleri okunamadı".to_string())?.ok();
    list_held(&mut session, capabilities.is_some_and(|caps| caps.has_str("SPECIAL-USE"))).await
}

pub fn decode_words(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::new();
    let mut index = 0;
    let mut last = 0;
    let mut joined = false;
    while index + 1 < bytes.len() {
        if bytes[index] == b'=' && bytes[index + 1] == b'?' {
            let word = &text[index + 2..];
            let Some(first) = word.find('?') else { break };
            let Some(second) = word[first + 1..].find('?') else { break };
            let body_at = first + 1 + second + 1;
            let Some(close) = word[body_at..].find("?=") else { break };
            let between = &text[last..index];
            if !(joined && between.chars().all(|byte| byte.is_ascii_whitespace())) {
                out.push_str(between);
            }
            let charset = &word[..first];
            let encoding = &word[first + 1..first + 1 + second];
            let body = &word[body_at..body_at + close];
            let raw = if encoding.eq_ignore_ascii_case("Q") {
                decode_q_bytes(body)
            } else if encoding.eq_ignore_ascii_case("B") {
                decode_b_bytes(body)
            } else {
                body.as_bytes().to_vec()
            };
            out.push_str(&crate::mime::charset(charset, &raw));
            last = index + 2 + body_at + close + 2;
            index = last;
            joined = true;
            continue;
        }
        index += 1;
    }
    out.push_str(&text[last..]);
    out
}

fn decode_b_bytes(text: &str) -> Vec<u8> {
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut values = Vec::new();
    for byte in text.bytes() {
        if byte == b'=' { break; }
        if let Some(value) = alphabet.iter().position(|item| *item == byte) {
            values.push(value as u8);
        }
    }
    let mut raw = Vec::new();
    let mut index = 0;
    while index + 1 < values.len() {
        let first = values[index];
        let second = values[index + 1];
        raw.push((first << 2) | (second >> 4));
        if index + 2 < values.len() {
            let third = values[index + 2];
            raw.push((second << 4) | (third >> 2));
            if index + 3 < values.len() {
                raw.push((third << 6) | values[index + 3]);
            }
        }
        index += 4;
    }
    raw
}

fn decode_q_bytes(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut raw = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'_' {
            raw.push(b' ');
            index += 1;
        } else if bytes[index] == b'=' && index + 2 < bytes.len() {
            let high = char::from(bytes[index + 1]).to_digit(16);
            let low = char::from(bytes[index + 2]).to_digit(16);
            raw.push(high.zip(low).map_or(b'?', |(high, low)| ((high << 4) | low) as u8));
            index += 3;
        } else {
            raw.push(bytes[index]);
            index += 1;
        }
    }
    raw
}

pub struct BoxView {
    pub folders: Vec<String>,
    pub letters: Vec<Meta>,
    pub validity: Option<i64>,
}

pub fn uid_validity(line: &str) -> Option<i64> {
    let rest = line.split("[UIDVALIDITY ").nth(1)?;
    rest.split(|byte: char| !byte.is_ascii_digit()).next()?.parse().ok()
}

pub struct Meta {
    pub uid: u32,
    pub from: String,
    pub subject: String,
}

pub(crate) trait ImapTransport: AsyncRead + AsyncWrite + Unpin + Debug + Send {}
impl<S: AsyncRead + AsyncWrite + Unpin + Debug + Send> ImapTransport for S {}

#[derive(Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Security {
    Tls,
    StartTls,
    Plain,
}

impl Security {
    pub(crate) fn imap(port: u16) -> Self {
        if port == 993 { Self::Tls } else { Self::Plain }
    }

    pub(crate) fn smtp(port: u16) -> Self {
        match port {
            465 => Self::Tls,
            587 => Self::StartTls,
            _ => Self::Plain,
        }
    }

    pub(crate) fn read(value: Option<&str>, legacy: Self) -> Result<Self, String> {
        match value {
            Some("tls") => Ok(Self::Tls),
            Some("starttls") => Ok(Self::StartTls),
            Some("plain") => Ok(Self::Plain),
            None => Ok(legacy),
            _ => Err("Bağlantı güvenliği okunamadı.".into()),
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Tls => "tls",
            Self::StartTls => "starttls",
            Self::Plain => "plain",
        }
    }
}

pub struct Login {
    pub host: String,
    pub port: u16,
    pub security: Security,
    pub user: String,
    pub password: String,
    pub(crate) oauth: Option<crate::accounts::OAuthAccess>,
}

impl Login {
    pub(crate) async fn oauth_token(&self) -> Result<Option<String>, crate::accounts::OAuthError> {
        match &self.oauth {
            Some(access) if self.security != Security::Plain => access.token().await.map(Some),
            Some(_) => Err("OAuth kimliği için şifreli bağlantı gerekli.".into()),
            None => Ok(None),
        }
    }
}

#[derive(Debug)]
pub(crate) enum ImapError {
    PasswordRejected,
    AppPasswordRequired,
    YandexRejected,
    OAuthRejected,
    ReconnectRequired,
    ListRejected,
    FlagRejected,
    MoveRejected,
    DeleteRejected,
    ValidityChanged,
    Other(String),
}

impl ImapError {
    pub(crate) fn auth_rejected(&self) -> bool {
        matches!(self, Self::PasswordRejected | Self::AppPasswordRequired | Self::YandexRejected
            | Self::OAuthRejected | Self::ReconnectRequired)
    }
}

impl From<String> for ImapError {
    fn from(text: String) -> Self { Self::Other(text) }
}

impl From<&str> for ImapError {
    fn from(text: &str) -> Self { Self::Other(text.into()) }
}

impl From<crate::accounts::OAuthError> for ImapError {
    fn from(error: crate::accounts::OAuthError) -> Self {
        match error {
            crate::accounts::OAuthError::ReconnectRequired => Self::ReconnectRequired,
            crate::accounts::OAuthError::Other(text) => Self::Other(text),
        }
    }
}

impl std::fmt::Display for ImapError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::PasswordRejected => "giriş olmadı",
            Self::AppPasswordRequired => "uygulama parolası gerekli",
            Self::YandexRejected => "yandex girişi reddedildi",
            Self::OAuthRejected => "oauth imap reddedildi",
            Self::ReconnectRequired => crate::accounts::OAUTH_RECONNECT_REQUIRED,
            Self::ListRejected => "Sunucu klasörleri listelenemedi.",
            Self::FlagRejected => "bayrak reddedildi",
            Self::MoveRejected => "taşıma reddedildi",
            Self::DeleteRejected => "silme reddedildi",
            Self::ValidityChanged => "kaynak klasör geçerliliği değişti",
            Self::Other(text) => text,
        })
    }
}

impl From<ImapError> for String {
    fn from(error: ImapError) -> Self { error.to_string() }
}

async fn greeted<S: ImapTransport>(socket: S) -> Result<async_imap::Client<S>, String> {
    let mut client = async_imap::Client::new(socket);
    let greeting = timeout(crate::engine::wait(), client.read_response()).await
        .map_err(|_| "karşılama zaman aşımı".to_string())?
        .map_err(|_| "karşılama okunamadı".to_string())?
        .ok_or_else(|| "bağlantı koptu".to_string())?;
    if !matches!(greeting.parsed(), Response::Data { status: Status::Ok, .. }) {
        return Err("karşılama yok".to_string());
    }
    Ok(client)
}

async fn login_client<S: ImapTransport>(
    client: async_imap::Client<S>, login: &Login,
) -> Result<async_imap::Session<S>, ImapError> {
    timeout(crate::engine::wait(), client.login(&login.user, &login.password)).await
        .map_err(|_| "giriş zaman aşımı".to_string())?
        .map_err(|(error, _)| match error {
            async_imap::error::Error::No(reason) if reason.to_ascii_lowercase().contains("application-specific password required") =>
                ImapError::AppPasswordRequired,
            async_imap::error::Error::No(_) if ["imap.yandex.com", "imap.ya.ru"]
                .iter().any(|host| login.host.eq_ignore_ascii_case(host)) => ImapError::YandexRejected,
            async_imap::error::Error::No(_) | async_imap::error::Error::Bad(_)
            | async_imap::error::Error::Validate(_) => ImapError::PasswordRejected,
            _ => "giriş okunamadı".into(),
        })
}

pub(crate) async fn connect_login(login: &Login) -> Result<async_imap::Session<Box<dyn ImapTransport>>, ImapError> {
    let token = login.oauth_token().await?;
    let client = connect(&login.host, login.port, login.security).await?;
    match (login.oauth.as_ref(), token) {
        (Some(access), Some(token)) => oauth_client(client, access.provider(), &login.user, &token).await,
        _ => login_client(client, login).await,
    }
}

async fn oauth_client<S: ImapTransport>(
    client: async_imap::Client<S>, provider: crate::accounts::Provider, user: &str, token: &str,
) -> Result<async_imap::Session<S>, ImapError> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let response = format!("user={user}\x01auth=Bearer {token}\x01\x01");
    // Yandex expects the initial response in the AUTHENTICATE command itself.
    let (command, reply) = if provider == crate::accounts::Provider::Yandex {
        (format!("XOAUTH2 {}", STANDARD.encode(response)), String::new())
    } else {
        ("XOAUTH2".to_owned(), response)
    };
    timeout(crate::engine::wait(), client.authenticate(command, Xoauth2(reply))).await
        .map_err(|_| "giriş zaman aşımı".to_string())?
        .map_err(|(error, _)| match error {
            async_imap::error::Error::No(_) | async_imap::error::Error::Bad(_) => ImapError::OAuthRejected,
            _ => "giriş okunamadı".into(),
        })
}

#[cfg(test)]
mod oauth_tests {
    use super::*;
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use crate::accounts::Provider;

    #[tokio::test]
    async fn yandex_xoauth2_sends_initial_response_in_command() {
        let (client, server) = tokio::io::duplex(4096);
        let mut server = BufReader::new(server);
        let mock = async {
            let mut line = String::new();
            server.read_line(&mut line).await.unwrap();
            let (tag, command) = line.trim_end().split_once(' ').unwrap();
            let wire = command.strip_prefix("AUTHENTICATE XOAUTH2 ").expect("XOAUTH2 ilk satırı");
            assert_eq!(STANDARD.decode(wire).unwrap(), b"user=kum@yandex.com\x01auth=Bearer kum-token\x01\x01");
            server.write_all(format!("{tag} OK authenticated\r\n").as_bytes()).await.unwrap();
        };
        let (session, ()) = tokio::join!(
            oauth_client(async_imap::Client::new(client), Provider::Yandex, "kum@yandex.com", "kum-token"), mock,
        );
        assert!(session.is_ok());
    }
}

struct Xoauth2(String);

impl async_imap::Authenticator for Xoauth2 {
    type Response = String;

    fn process(&mut self, _challenge: &[u8]) -> String {
        std::mem::take(&mut self.0)
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum ImapIssue {
    PasswordRejected,
    AppPasswordRequired,
    YandexRejected,
    OAuthRejected,
    ReconnectRequired,
    LoginRead,
    Connection,
    ConnectTimeout,
    GreetingTimeout,
    LoginTimeout,
    Certificate,
    StartTlsTimeout,
    StartTlsRejected,
    Greeting,
    Disconnected,
    InboxUnavailable,
    InboxTimeout,
    Database,
    Vault,
    SavedSettings,
    SyncStopped,
    Provider,
    Command,
}

impl ImapIssue {
    pub(crate) fn message(self, language: crate::locale::Language) -> &'static str {
        use ImapIssue::*;
        language.ui(match self {
            PasswordRejected => "ui-imap-password-rejected",
            AppPasswordRequired => "ui-imap-app-password",
            YandexRejected => "ui-imap-yandex-rejected",
            OAuthRejected => "ui-imap-oauth-rejected",
            ReconnectRequired => "ui-imap-reconnect",
            LoginRead => "ui-imap-login-read",
            Connection => "ui-imap-unreachable",
            ConnectTimeout => "ui-imap-connect-timeout",
            GreetingTimeout => "ui-imap-greeting-timeout",
            LoginTimeout => "ui-imap-login-timeout",
            Certificate => "ui-imap-certificate",
            StartTlsTimeout => "ui-imap-starttls-timeout",
            StartTlsRejected => "ui-imap-starttls-rejected",
            Greeting => "ui-imap-greeting",
            Disconnected => "ui-imap-disconnected",
            InboxUnavailable => "ui-imap-inbox-unavailable",
            InboxTimeout => "ui-imap-inbox-timeout",
            Database => "ui-imap-database",
            Vault => "ui-imap-vault",
            SavedSettings => "ui-imap-settings-failed",
            SyncStopped => "ui-imap-sync-stopped",
            Provider => "ui-imap-provider",
            Command => "ui-imap-command",
        })
    }
}

pub(crate) fn imap_issue(error: &ImapError) -> ImapIssue {
    use ImapIssue as Issue;
    match error {
        ImapError::PasswordRejected => Issue::PasswordRejected,
        ImapError::AppPasswordRequired => Issue::AppPasswordRequired,
        ImapError::YandexRejected => Issue::YandexRejected,
        ImapError::OAuthRejected => Issue::OAuthRejected,
        ImapError::ReconnectRequired => Issue::ReconnectRequired,
        ImapError::Other(text) => match text.as_str() {
            "giriş okunamadı" => Issue::LoginRead,
            "bağlantı kurulamadı" => Issue::Connection,
            "süre doldu" => Issue::ConnectTimeout,
            "karşılama zaman aşımı" => Issue::GreetingTimeout,
            "giriş zaman aşımı" => Issue::LoginTimeout,
            "Sertifika doğrulanamadı." => Issue::Certificate,
            "IMAP STARTTLS zaman aşımı" => Issue::StartTlsTimeout,
            "IMAP sunucusu STARTTLS isteğini reddetti." => Issue::StartTlsRejected,
            "karşılama okunamadı" | "karşılama yok" => Issue::Greeting,
            "bağlantı koptu" => Issue::Disconnected,
            "INBOX seçilemedi" => Issue::InboxUnavailable,
            error if error.starts_with("OAuth ") || error.starts_with("Sağlayıcı ") => Issue::Provider,
            _ => Issue::Command,
        },
        _ => Issue::Command,
    }
}

async fn connect(host: &str, port: u16, security: Security) -> Result<async_imap::Client<Box<dyn ImapTransport>>, String> {
    let socket = timeout(crate::engine::wait(), TcpStream::connect((host, port))).await
        .map_err(|_| "süre doldu".to_string())?.map_err(|_| "bağlantı kurulamadı".to_string())?;
    let client = match security {
        Security::Tls => greeted(Box::new(connect_tls(host, socket, false).await?) as Box<dyn ImapTransport>).await?,
        Security::Plain => greeted(Box::new(socket) as Box<dyn ImapTransport>).await?,
        Security::StartTls => {
            let mut plain = greeted(socket).await?;
            timeout(crate::engine::wait(), plain.run_command_and_check_ok("STARTTLS", None)).await
                .map_err(|_| "IMAP STARTTLS zaman aşımı".to_string())?
                .map_err(|_| "IMAP sunucusu STARTTLS isteğini reddetti.".to_string())?;
            let tls = connect_tls(host, plain.into_inner(), false).await?;
            async_imap::Client::new(Box::new(tls) as Box<dyn ImapTransport>)
        }
    };
    Ok(client)
}

pub(crate) async fn append_message(
    login: &Login, folder: &str,
    raw: &str, known: Option<(&str, bool)>,
) -> Result<(), String> {
    append_copy(login, folder, raw, known, "(\\Seen)").await
}

pub(crate) async fn append_draft(login: &Login, folder: &str, raw: &str) -> Result<(), String> {
    append_copy(login, folder, raw, None, "(\\Seen \\Draft)").await
}

async fn append_copy(
    login: &Login, folder: &str, raw: &str, known: Option<(&str, bool)>, flags: &str,
) -> Result<(), String> {
    let mut session = connect_login(login).await?;
    let mailbox = encode_utf7(folder);
    if let Some((id, require_confirmation)) = known {
        timeout(crate::engine::wait(), session.examine(&mailbox)).await
            .map_err(|_| "klasör seçimi zaman aşımı".to_string())?.map_err(|_| "klasör seçilemedi".to_string())?;
        match crate::engine::search_uids(&mut session, &format!("HEADER Message-ID {}", imap_quote(id))).await? {
            Some(uids) if !uids.is_empty() => return Ok(()),
            None if require_confirmation => return Err("mevcut kopya doğrulanamadı".into()),
            _ => {}
        }
    }
    let body = raw.replace("\r\n", "\n").replace('\n', "\r\n");
    timeout(crate::engine::wait(), session.append(mailbox, Some(flags), None, body.as_bytes())).await
        .map_err(|_| "kopya süresi doldu".to_string())?.map_err(|_| "kopya yok".into())
}

pub(crate) async fn next_response<S: ImapTransport, R>(
    session: &mut async_imap::Session<S>,
    map: impl FnOnce(&Response<'_>) -> R,
) -> Result<R, String> {
    let reply = session.read_response().await
        .map_err(|_| "IMAP yanıtı okunamadı".to_string())?
        .ok_or_else(|| "bağlantı koptu".to_string())?;
    if matches!(reply.parsed(), Response::Data { status: Status::Bye, .. }) {
        return Err("bağlantı koptu".to_string());
    }
    Ok(map(reply.parsed()))
}

#[derive(PartialEq)]
pub(crate) enum IdleWake { Work, Elapsed, Changed }

pub(crate) async fn idle_held<S: ImapTransport>(
    session: &mut async_imap::Session<S>,
    limit: Duration,
    wake: impl Future<Output = ()>,
) -> Result<IdleWake, String> {
    let waited = if limit.is_zero() { Duration::from_secs(1) } else { limit.min(Duration::from_secs(29 * 60)) };
    let mut wake = std::pin::pin!(wake);
    let (tag, changed) = timeout(crate::engine::wait(), async {
        let tag = session.run_command("IDLE").await.map_err(|_| "IDLE yazılamadı".to_string())?;
        let mut changed = false;
        loop {
            match idle_reply(session, &tag).await? {
                IdleReply::Ready => return Ok::<_, String>((Some(tag), changed)),
                IdleReply::Done(_) => return Ok((None, changed)),
                IdleReply::Changed => changed = true,
                IdleReply::Other => {}
            }
        }
    }).await.map_err(|_| "süre doldu".to_string())??;

    let Some(tag) = tag else {
        return Ok(tokio::select! {
            _ = &mut wake => if changed { IdleWake::Changed } else { IdleWake::Work },
            _ = tokio::time::sleep(waited) => if changed { IdleWake::Changed } else { IdleWake::Elapsed },
        });
    };
    let timer = tokio::time::sleep(waited);
    tokio::pin!(timer);
    let mut reason = if changed { IdleWake::Changed } else { IdleWake::Work };
    while reason == IdleWake::Work {
        tokio::select! {
            _ = &mut wake => break,
            _ = &mut timer => reason = IdleWake::Elapsed,
            response = idle_reply(session, &tag) => {
                match response? {
                    IdleReply::Done(_) => return Ok(IdleWake::Changed),
                    IdleReply::Changed => reason = IdleWake::Changed,
                    _ => {}
                }
            }
        }
    }

    timeout(crate::engine::wait(), async {
        session.run_command_untagged("DONE").await.map_err(|_| "DONE yazılamadı".to_string())?;
        loop {
            match idle_reply(session, &tag).await? {
                IdleReply::Done(true) => return Ok(reason),
                IdleReply::Done(false) => return Err("IDLE kapanmadı".to_string()),
                IdleReply::Changed => reason = IdleWake::Changed,
                _ => {}
            }
        }
    }).await.map_err(|_| "süre doldu".to_string())?
}

enum IdleReply { Ready, Done(bool), Changed, Other }

async fn idle_reply<S: ImapTransport>(session: &mut async_imap::Session<S>, tag: &RequestId) -> Result<IdleReply, String> {
    next_response(session, |reply| match reply {
        Response::Continue(_) => IdleReply::Ready,
        Response::Done { tag: found, status, .. } if found == tag => IdleReply::Done(*status == Status::Ok),
        Response::MailboxData(MailboxDatum::Exists(_)) | Response::Expunge(_)
        | Response::Vanished { .. } | Response::Fetch(..) => IdleReply::Changed,
        _ => IdleReply::Other,
    }).await
}

pub struct Session {
    state: Arc<Mutex<[State; 2]>>,
    uid: Mutex<HashMap<String, (u32, u32)>>,
}

impl Session {
    pub fn new(_account: &str) -> Self {
        Self {
            state: Arc::new(Mutex::new([State::Down, State::Down])),
            uid: Mutex::new(HashMap::new()),
        }
    }

    pub async fn watch_idle(
        &self,
        host: &str,
        port: u16,
        user: &str,
        pass: &str,
        limit: Duration,
        renewals: u32,
    ) -> Result<u32, String> {
        self.watch_idle_result(host, port, user, pass, limit, renewals).await.map_err(String::from)
    }

    pub(crate) async fn watch_idle_result(
        &self, host: &str, port: u16, user: &str, pass: &str, limit: Duration, renewals: u32,
    ) -> Result<u32, ImapError> {
        let socket = TcpStream::connect((host, port))
            .await
            .map_err(|_| "bağlantı kurulamadı".to_string())?;
        if port == 993 {
 let socket = tls_connect(host, socket, false).await?;
 let mut lines = BufReader::new(socket);
 login(&mut lines, user, pass).await?;
  return idle_loop(&mut lines, limit, renewals).await.map_err(Into::into);
 }
 let mut lines = BufReader::new(socket);
 let greeting = read_line(&mut lines).await.map_err(|_| "karşılama yok".to_string())?;
 if !greeting.unwrap_or_default().contains("OK") {
  return Err("karşılama yok #1".into());
 }
 login(&mut lines, user, pass).await?;
  idle_loop(&mut lines, limit, renewals).await.map_err(Into::into)
}
}

async fn login<R: AsyncBufRead + Unpin + tokio::io::AsyncWrite>(lines: &mut R, user: &str, pass: &str) -> Result<(), ImapError> {
    lines.write_all(format!("a1 LOGIN {user} {pass}\r\n").as_bytes()).await.map_err(|_| "giriş yazılamadı".to_string())?;
    loop {
        let line = read_line(lines).await.map_err(|_| "giriş okunamadı".to_string())?.ok_or("giriş okunamadı")?;
        if line.contains(pass) { return Err("parola cevapta".into()); }
        if line.starts_with("a1 ") {
            if !line.contains("OK") { return Err(ImapError::PasswordRejected); }
            return Ok(());
        }
    }
}

async fn idle_loop<R: AsyncBufRead + Unpin + tokio::io::AsyncWrite>(lines: &mut R, limit: Duration, renewals: u32) -> Result<u32, String> {
    let mut done = 0;
    for _ in 0..renewals {
        lines.write_all(b"w1 IDLE\r\n").await.map_err(|_| "idle yazılamadı".to_string())?;
        let ready = read_line(lines).await.map_err(|_| "idle okunamadı".to_string())?;
        if !ready.unwrap_or_default().starts_with('+') { return Err("idle olmadı".to_string()); }
        if limit.is_zero() { return Err("süre yok".to_string()); }
        match timeout(limit, read_line(lines)).await {
            Ok(_) => return Err("erken kesme kopya değil".to_string()),
            Err(_) => {}
        }
        lines.write_all(b"DONE\r\n").await.map_err(|_| "done yazılamadı".to_string())?;
        let closed = read_line(lines).await.map_err(|_| "done okunamadı".to_string())?;
        if !closed.unwrap_or_default().contains("OK") { return Err("done olmadı".to_string()); }
        done += 1;
    }
    Ok(done)
}

impl Session {
    pub async fn note_uid(&self, folder: &str, validity: u32, uid: u32) -> bool {
        let mut uid_map = self.uid.lock().await;
        match uid_map.get(folder).copied() {
            Some((known, _)) if known != validity => {
                uid_map.remove(folder);
                true
            }
            _ => {
                uid_map.insert(folder.to_string(), (validity, uid));
                false
            }
        }
    }

    pub async fn known_uid(&self, folder: &str) -> Option<u32> {
        self.uid.lock().await.get(folder).map(|(_, uid)| *uid)
    }

    pub async fn up(&self, link: Link) {
        self.state.lock().await[index(link)] = State::Up;
    }

    pub async fn down(&self, link: Link, cause: Cause) {
        let mut state = self.state.lock().await;
        state[index(link)] = match cause {
            Cause::Network => State::Down,
            Cause::Auth => State::Faulty,
        };
    }

    pub async fn is_up(&self, link: Link) -> bool {
        matches!(self.state.lock().await[index(link)], State::Up)
    }

    pub async fn is_down(&self, link: Link) -> bool {
        matches!(self.state.lock().await[index(link)], State::Down)
    }

    pub async fn is_faulty(&self) -> bool {
        self.state
            .lock()
            .await
            .iter()
            .any(|state| matches!(state, State::Faulty))
    }

    pub async fn inbox_raw(&self, host: &str, port: u16, user: &str, pass: &str) -> Result<Vec<u8>, String> {
        let mut lines = if port == 993 { Imap::Tls(open_imap(host, port, user, pass, false).await?) } else { Imap::Plain(open_plain(host, port, user, pass).await?) };
        lines.write_all(b"a2 SELECT INBOX\r\n").await.map_err(|_| "seçim yazılamadı".to_string())?;
        let mut raw = Vec::new();
        for _ in 0..20 {
            let Some(chunk) = lines.raw().await.map_err(|_| "okunamadı".to_string())? else { break; };
            let text = String::from_utf8_lossy(&chunk);
            raw.extend_from_slice(&chunk);
            if text.starts_with("a2 ") { break; }
            if raw.len() > 2000 { break; }
        }
        Ok(raw)
    }

    pub async fn inbox_shape(&self, host: &str, port: u16, user: &str, pass: &str) -> Result<String, String> {
        let mut lines = if port == 993 {
            Imap::Tls(open_imap(host, port, user, pass, false).await?)
        } else {
            Imap::Plain(open_plain(host, port, user, pass).await?)
        };
        lines.write_all(b"a2 SELECT INBOX\r\n").await.map_err(|_| "seçim yazılamadı".to_string())?;
        let mut select = String::new();
        for _ in 0..40 {
            let line = lines.read().await.map_err(|_| "seçim okunamadı".to_string())?.ok_or("seçim okunamadı")?;
            select.push_str(&line);
            select.push('|');
            if line.starts_with("a2 ") { break; }
        }
        lines.write_all(b"a3 UID FETCH 1:* (UID ENVELOPE)\r\n").await.map_err(|_| "künye yazılamadı".to_string())?;
        let mut out = select;
        out.push_str("||");
        for _ in 0..8 {
            let line = lines.read().await.map_err(|_| "künye okunamadı".to_string())?.ok_or("künye okunamadı")?;
            out.push_str(&line);
            out.push('|');
            if line.starts_with("a3 ") { break; }
            if out.len() > 1800 { break; }
        }
        Ok(out)
    }

    pub async fn list_shape(&self, host: &str, port: u16, user: &str, pass: &str) -> Result<String, String> {
        let mut lines = if port == 993 {
            Imap::Tls(open_imap(host, port, user, pass, false).await?)
        } else {
            Imap::Plain(open_plain(host, port, user, pass).await?)
        };
        lines.write_all(b"c1 LIST \"\" \"*\"\r\n").await.map_err(|_| "liste yazılamadı".to_string())?;
        let mut out = String::new();
        for _ in 0..30 {
            let line = lines.read().await.map_err(|_| "liste okunamadı".to_string())?.ok_or("liste okunamadı")?;
            let shaped = line.chars().map(|byte| match byte {
                '"' | '(' | ')' | ' ' | '*' | '/' | '.' => byte,
                '0'..='9' => '#',
                'A'..='Z' => 'A',
                'a'..='z' => 'a',
                _ => '.',
            }).collect::<String>();
            out.push_str(&shaped);
            out.push('|');
            if line.starts_with("c1 ") { break; }
        }
        Ok(out)
    }

    pub async fn folder_roles(&self, host: &str, port: u16, user: &str, pass: &str) -> Result<Vec<(String, Option<String>)>, String> {
        let login = Login { host: host.into(), port, security: Security::imap(port), user: user.into(), password: pass.into(), oauth: None };
        Ok(list_remote(&login).await?.into_iter()
            .filter(|folder| folder.selectable).map(|folder| (folder.path, folder.role.map(str::to_owned))).collect())
    }

    pub async fn folders(&self, host: &str, port: u16, user: &str, pass: &str) -> Result<Vec<String>, String> {
        Ok(self.folder_roles(host, port, user, pass).await?.into_iter().map(|(path, _)| path).collect())
    }

    pub async fn folder_counts(&self, host: &str, port: u16, user: &str, pass: &str) -> Result<Vec<(String, u32)>, String> {
        let mut lines = if port == 993 {
            Imap::Tls(open_imap(host, port, user, pass, false).await?)
        } else {
            Imap::Plain(open_plain(host, port, user, pass).await?)
        };
        lines.write_all(b"c1 LIST \"\" \"*\"\r\n").await.map_err(|_| "liste yazılamadı".to_string())?;
        let mut names = Vec::new();
        loop {
            let line = lines.read().await.map_err(|_| "liste okunamadı".to_string())?.ok_or("liste okunamadı")?;
            if line.starts_with("c1 ") {
                break;
            }
            if let Some(name) = line.rsplit('"').nth(1) {
                if !name.is_empty() && !name.contains(' ') {
                    names.push(name.to_string());
                }
            }
        }
        let mut counts = Vec::new();
        for (index, name) in names.iter().enumerate() {
            let tag = format!("c{}", index + 2);
            lines
                .write_all(format!("{tag} STATUS \"{name}\" (MESSAGES)\r\n").as_bytes())
                .await
                .map_err(|_| "durum yazılamadı".to_string())?;
            let mut count = 0u32;
            loop {
                let line = lines.read().await.map_err(|_| "durum okunamadı".to_string())?.ok_or("durum okunamadı")?;
                if let Some(value) = line.split("MESSAGES ").nth(1) {
                    count = value.split(|byte: char| !byte.is_ascii_digit()).next().unwrap_or("0").parse().unwrap_or(0);
                }
                if line.starts_with(&format!("{tag} ")) {
                    break;
                }
            }
            counts.push((name.clone(), count));
        }
        Ok(counts)
    }

    pub async fn body(&self, host: &str, port: u16, user: &str, pass: &str, uid: u32) -> Result<String, String> {
        let mut lines = if port == 993 {
            Imap::Tls(open_imap(host, port, user, pass, false).await?)
        } else {
            Imap::Plain(open_plain(host, port, user, pass).await?)
        };
        lines.write_all(b"a2 SELECT INBOX\r\n").await.map_err(|_| "seçim yazılamadı".to_string())?;
        loop {
            let line = lines.read().await.map_err(|_| "seçim okunamadı".to_string())?.ok_or("seçim okunamadı")?;
            if line.starts_with("a2 ") { break; }
        }
        lines.write_all(format!("a3 UID FETCH {uid} (BODY.PEEK[])\r\n").as_bytes()).await.map_err(|_| "gövde yazılamadı".to_string())?;
        let mut text = String::new();
        loop {
            let raw = lines.raw().await.map_err(|_| "gövde okunamadı".to_string())?.ok_or("gövde okunamadı")?;
            let line = String::from_utf8_lossy(&raw);
            if line.starts_with("a3 ") { break; }
            if let Some(start) = line.find('{') {
                if let Some(end) = line[start..].find('}') {
                    if let Ok(size) = line[start + 1..start + end].parse::<usize>() {
                        let mut body = Vec::new();
                        while body.len() < size {
                            let mut chunk = lines.raw().await.map_err(|_| "gövde okunamadı".to_string())?.ok_or("gövde okunamadı")?;
                            if chunk.last() == Some(&b'\n') { chunk.pop(); if chunk.last() == Some(&b'\r') { chunk.pop(); } }
                            if !body.is_empty() { body.extend_from_slice(b"\r\n"); }
                            let room = size.saturating_sub(body.len());
                            chunk.truncate(room);
                            body.extend_from_slice(&chunk);
                        }
                        text = String::from_utf8_lossy(&body).into_owned();
                tracing::info!("govde uid={uid} bayt={}", text.len());
                    }
                }
            }
        }
        let _ = lines.write_all(b"a4 LOGOUT\r\n").await;
        Ok(crate::mime::pack(&text))
    }

    pub async fn folder_view(&self, host: &str, port: u16, user: &str, pass: &str, folder: &str) -> Result<BoxView, String> {
        self.folder_view_checked(host, port, user, pass, folder, false).await
    }

    pub async fn folder_view_checked(&self, host: &str, port: u16, user: &str, pass: &str, folder: &str, accept_invalid: bool) -> Result<BoxView, String> {
        let mut lines = Imap::Tls(open_imap(host, port, user, pass, accept_invalid).await?);
        lines.write_all(b"a2 LIST \"\" \"*\"\r\n").await.map_err(|_| "liste yazılamadı".to_string())?;
        let mut folders = Vec::new();
        loop {
            let line = lines.read().await.map_err(|_| "liste okunamadı".to_string())?.ok_or("liste okunamadı")?;
            if line.starts_with("a2 ") { break; }
            if let Some(name) = folder_name(&line) { folders.push(name); }
        }
        lines.write_all(format!("a3 SELECT {}\r\n", mailbox_name(folder)).as_bytes()).await.map_err(|_| "seçim yazılamadı".to_string())?;
        let mut validity = None;
    loop {
            let line = lines.read().await.map_err(|_| "seçim okunamadı".to_string())?.ok_or("seçim okunamadı")?;
                    if validity.is_none() { validity = uid_validity(&line); }
if line.starts_with("a3 ") { break; }
        }
        lines.write_all(b"a4 UID FETCH 1:* (UID ENVELOPE)\r\n").await.map_err(|_| "künye yazılamadı".to_string())?;
        let mut letters = Vec::new();
        let mut pending = String::new();
        for _ in 0..800 {
            let raw = lines.raw().await.map_err(|_| "künye okunamadı".to_string())?.ok_or("künye okunamadı")?;
            let mut line = String::from_utf8_lossy(&raw).trim_end_matches(['\r', '\n']).to_string();
            if line.starts_with("a4 ") {
                if let Some(row) = meta_from_line(&pending) { letters.push(row); }
                break;
            }
            while let Some(mark) = literal_size(&line) {
                let mut extra = Vec::new();
                while extra.len() < mark {
                    let mut chunk = lines.raw().await.map_err(|_| "künye okunamadı".to_string())?.ok_or("künye okunamadı")?;
                    if chunk.last() == Some(&b'\n') { chunk.pop(); }
                    if chunk.last() == Some(&b'\r') { chunk.pop(); }
                    if !extra.is_empty() { extra.extend_from_slice(b"\r\n"); }
                    extra.extend_from_slice(&chunk);
                }
                let rest = if extra.len() > mark { extra.split_off(mark) } else { Vec::new() };
                let start = line.rfind('{').unwrap_or(line.len());
                line = format!("{}\"{}\" {}", &line[..start], String::from_utf8_lossy(&extra).replace('"', "\\\""), String::from_utf8_lossy(&rest));
            }
            pending.push(' ');
            pending.push_str(&line);
            if pending.trim().ends_with(')') {
                if let Some(row) = meta_from_line(&pending) { letters.push(row); }
                pending.clear();
            }
        }
        let view = BoxView { folders, letters, validity };
        let _ = lines.write_all(b"a5 LOGOUT\r\n").await;
        Ok(view)
    }

    pub async fn inbox_meta(&self, host: &str, port: u16, user: &str, pass: &str) -> Result<Vec<Meta>, String> {
        let mut lines = if port == 993 {
            Imap::Tls(open_imap(host, port, user, pass, false).await?)
        } else {
            Imap::Plain(open_plain(host, port, user, pass).await?)
        };
        lines
            .write_all(b"a2 SELECT INBOX\r\n")
            .await
            .map_err(|_| "seçim yazılamadı".to_string())?;
        loop {
            let line = lines.read().await.map_err(|_| "seçim okunamadı".to_string())?.ok_or("seçim okunamadı")?;
            if line.starts_with("a2 ") {
                break;
            }
        }
        lines
            .write_all(b"a3 UID FETCH 1:* (UID ENVELOPE)\r\n")
            .await
            .map_err(|_| "künye yazılamadı".to_string())?;
        let mut rows = Vec::new();
        let mut pending = String::new();
        for _ in 0..800 {
            let raw = lines.raw().await.map_err(|_| "künye okunamadı".to_string())?.ok_or("künye okunamadı")?;
            let mut line = String::from_utf8_lossy(&raw).trim_end_matches(['\r', '\n']).to_string();
            if line.starts_with("a3 ") {
                if let Some(row) = meta_from_line(&pending) { rows.push(row); }
                break;
            }
            while let Some(mark) = literal_size(&line) {
                let mut extra = Vec::new();
                while extra.len() < mark {
                    let mut chunk = lines.raw().await.map_err(|_| "künye okunamadı".to_string())?.ok_or("künye okunamadı")?;
                    if chunk.last() == Some(&b'\n') { chunk.pop(); }
                    if chunk.last() == Some(&b'\r') { chunk.pop(); }
                    if !extra.is_empty() { extra.extend_from_slice(b"\r\n"); }
                    extra.extend_from_slice(&chunk);
                }
                let rest = if extra.len() > mark { extra.split_off(mark) } else { Vec::new() };
                let start = line.rfind('{').unwrap_or(line.len());
                line = format!("{}\"{}\" {}", &line[..start], String::from_utf8_lossy(&extra).replace('"', "\\\""), String::from_utf8_lossy(&rest));
            }
            pending.push(' ');
            pending.push_str(&line);
            if pending.trim().ends_with(')') {
                if let Some(row) = meta_from_line(&pending) { rows.push(row); }
                pending.clear();
            }
        }
        let _ = lines.write_all(b"a4 LOGOUT\r\n").await;
        Ok(rows)
    }

    pub async fn inbox_count(&self, host: &str, port: u16, user: &str, pass: &str, accept_invalid: bool) -> Result<u32, String> {
        self.inbox_count_result(host, port, user, pass, accept_invalid).await.map_err(String::from)
    }

    pub(crate) async fn inbox_count_result(&self, host: &str, port: u16, user: &str, pass: &str, accept_invalid: bool) -> Result<u32, ImapError> {
        let socket = timeout(crate::engine::wait(), TcpStream::connect((host, port)))
            .await
            .map_err(|_| "bağlantı kurulamadı".to_string())?
            .map_err(|_| "bağlantı kurulamadı".to_string())?;
        if port == 993 {
            let socket = tls_connect(host, socket, accept_invalid).await?;
            let mut lines = BufReader::new(socket);
            return timeout(crate::engine::wait(), read_count(&mut lines, user, pass)).await
                .map_err(|_| "IMAP doğrulaması zaman aşımı".to_string())?;
        }
        let mut lines = BufReader::new(socket);
        timeout(crate::engine::wait(), read_count(&mut lines, user, pass)).await
            .map_err(|_| "IMAP doğrulaması zaman aşımı".to_string())?
    }
}

async fn read_count<R: AsyncBufRead + Unpin + tokio::io::AsyncWrite>(lines: &mut R, user: &str, pass: &str) -> Result<u32, ImapError> {
    let greeting = read_line(lines).await.map_err(|_| "karşılama yok".to_string())?;
    if !greeting.unwrap_or_default().contains("OK") {
        return Err("karşılama yok".into());
    }
    login(lines, user, pass).await?;
    lines.write_all(b"a2 SELECT INBOX\r\n").await.map_err(|_| "seçim yazılamadı".to_string())?;
    let mut count = None;
    loop {
        let line = read_line(lines).await.map_err(|_| "seçim okunamadı".to_string())?.ok_or("seçim okunamadı")?;
        if let Some(value) = line.strip_prefix("* ").and_then(|rest| rest.strip_suffix(" EXISTS")) {
            count = value.trim().parse().ok();
        }
        if let Some(status) = line.strip_prefix("a2 ") {
            if status.split_whitespace().next() != Some("OK") { return Err("INBOX seçilemedi".into()); }
            break;
        }
    }
    let _ = lines.write_all(b"a3 LOGOUT\r\n").await;
    count.ok_or_else(|| "mektup sayısı yok".into())
}

impl Session {
    pub async fn connect<F>(
        &self,
        link: Link,
        mut attempt: impl FnMut() -> F,
    ) -> Result<(), String>
    where
        F: Future<Output = Result<(), Cause>>,
    {
        for try_index in 0..2 {
            match attempt().await {
                Ok(()) => {
                    self.up(link).await;
                    return Ok(());
                }
                Err(Cause::Auth) => {
                    self.down(link, Cause::Auth).await;
                    return Err("kimlik reddedildi".to_string());
                }
                Err(Cause::Network) if try_index == 0 => {}
                Err(Cause::Network) => {
                    self.down(link, Cause::Network).await;
                    return Err("bağlantı koptu".to_string());
                }
            }
        }
        Err("bağlantı koptu".to_string())
    }
}

enum Imap {
    Plain(BufReader<TcpStream>),
    Tls(BufReader<tokio_native_tls::TlsStream<TcpStream>>),
}

impl Imap {
    async fn write_all(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        match self {
            Imap::Plain(lines) => lines.write_all(bytes).await,
            Imap::Tls(lines) => lines.write_all(bytes).await,
        }
    }

    async fn read(&mut self) -> std::io::Result<Option<String>> {
        match self {
            Imap::Plain(lines) => read_line(lines).await,
            Imap::Tls(lines) => read_line(lines).await,
        }
    }

    async fn raw(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        let mut line = Vec::new();
        let read = match self {
            Imap::Plain(lines) => timeout(crate::engine::wait(), lines.read_until(b'\n', &mut line)).await,
            Imap::Tls(lines) => timeout(crate::engine::wait(), lines.read_until(b'\n', &mut line)).await,
        }.map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "süre doldu"))??;
        if read == 0 { return Ok(None); }
        Ok(Some(line))
    }
}


fn tls_connector(accept_invalid: bool) -> Result<tokio_native_tls::TlsConnector, String> {
    let mut builder = TlsConnector::builder();
    if accept_invalid {
        builder.danger_accept_invalid_certs(true);
    }
    let connector = builder.build().map_err(|_| "Sertifika doğrulanamadı.".to_string())?;
    Ok(tokio_native_tls::TlsConnector::from(connector))
}

pub async fn connect_tls(host: &str, socket: TcpStream, accept_invalid: bool) -> Result<tokio_native_tls::TlsStream<TcpStream>, String> {
    tls_connect(host, socket, accept_invalid).await
}

async fn tls_connect(
    host: &str,
    socket: TcpStream,
    accept_invalid: bool,
) -> Result<tokio_native_tls::TlsStream<TcpStream>, String> {
    let connector = tls_connector(accept_invalid)?;
    timeout(crate::engine::wait(), connector.connect(host, socket))
        .await
        .map_err(|_| "Sertifika doğrulanamadı.".to_string())?
        .map_err(|_| "Sertifika doğrulanamadı.".to_string())
}

async fn open_plain(host: &str, port: u16, user: &str, pass: &str) -> Result<BufReader<TcpStream>, String> {
    let socket = timeout(crate::engine::wait(), TcpStream::connect((host, port)))
        .await
        .map_err(|_| "bağlantı kurulamadı".to_string())?
        .map_err(|_| "bağlantı kurulamadı".to_string())?;
    let mut lines = BufReader::new(socket);
    let greeting = read_line(&mut lines).await.map_err(|_| "karşılama yok".to_string())?;
    if !greeting.unwrap_or_default().contains("OK") {
        return Err("karşılama yok #4".to_string());
    }
    lines
        .write_all(format!("a1 LOGIN {user} {pass}\r\n").as_bytes())
        .await
        .map_err(|_| "giriş yazılamadı".to_string())?;
    loop {
        let line = read_line(&mut lines).await.map_err(|_| "giriş okunamadı".to_string())?.ok_or("giriş okunamadı")?;
        if line.contains(pass) {
            return Err("parola cevapta".to_string());
        }
        if line.starts_with("a1 ") {
            if !line.contains("OK") {
                return Err("giriş olmadı".to_string());
            }
            break;
        }
    }
    Ok(lines)
}

async fn open_imap(host: &str, port: u16, user: &str, pass: &str, accept_invalid: bool) -> Result<BufReader<tokio_native_tls::TlsStream<TcpStream>>, String> {
    let socket = timeout(crate::engine::wait(), TcpStream::connect((host, port)))
        .await
        .map_err(|_| "bağlantı kurulamadı".to_string())?
        .map_err(|_| "bağlantı kurulamadı".to_string())?;
    let socket = tls_connect(host, socket, accept_invalid).await?;
    let mut lines = BufReader::new(socket);
    let greeting = read_line(&mut lines).await.map_err(|_| "Sertifika doğrulanamadı.".to_string())?;
    if !greeting.as_deref().unwrap_or("").contains("OK") {
        return Err("Sertifika doğrulanamadı.".to_string());
    }
    lines
        .write_all(format!("a1 LOGIN {user} {pass}\r\n").as_bytes())
        .await
        .map_err(|_| "giriş yazılamadı".to_string())?;
    loop {
        let line = read_line(&mut lines).await.map_err(|_| "giriş okunamadı".to_string())?.ok_or("giriş okunamadı")?;
        if line.contains(pass) {
            return Err("parola cevapta".to_string());
        }
        if line.starts_with("a1 ") {
            if !line.contains("OK") {
                return Err("giriş olmadı".to_string());
            }
            break;
        }
    }
    Ok(lines)
}

fn meta_from_line(line: &str) -> Option<Meta> {
    let uid = line.split("UID ").nth(1)?.split(|byte: char| !byte.is_ascii_digit()).next()?.parse().ok()?;
    let envelope = line.split("ENVELOPE (").nth(1)?;
    let fields = envelope_fields(envelope);
    let subject = decode_words(fields.get(1).map(|field| field.trim_matches('"')).unwrap_or(""));
    let from = decode_words(fields.iter().skip(2).find_map(|field| field.split('"').nth(1)).unwrap_or(""));
    Some(Meta { uid, from, subject })
}

fn literal_size(line: &str) -> Option<usize> {
    let start = line.rfind('{')?;
    let end = line[start..].find('}')?;
    line[start + 1..start + end].parse().ok()
}

fn envelope_fields(text: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for byte in text.chars() {
        if byte == '"' && !current.ends_with('\\') {
            quoted = !quoted;
            current.push(byte);
            continue;
        }
        if !quoted && (byte == '(' || byte == ')') {
            if !current.is_empty() { fields.push(std::mem::take(&mut current)); }
            continue;
        }
        if !quoted && byte == ' ' {
            if !current.is_empty() { fields.push(std::mem::take(&mut current)); }
            continue;
        }
        current.push(byte);
    }
    if !current.is_empty() { fields.push(current); }
    fields
}

pub fn mailbox_name(folder: &str) -> String {
    imap_quote(&encode_utf7(folder))
}

pub(crate) fn imap_quote(value: &str) -> String {
    let quoted = value.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{quoted}\"")
}

fn folder_name(line: &str) -> Option<String> {
    let marker = line.rfind(" \"/\" ")?;
    let rest = line[marker + 5..].trim();
    let name = if let Some(name) = rest.strip_prefix('"').and_then(|text| text.strip_suffix('"')) {
        name.to_string()
    } else if rest.is_empty() {
        return None;
    } else {
        rest.to_string()
    };
    Some(decode_utf7(&name))
}

pub fn encode_utf7(text: &str) -> String {
    fn append_shift(out: &mut String, utf16: &mut Vec<u8>) {
        if utf16.is_empty() { return; }
        let encoded = crate::mime::b64(utf16);
        out.push('&');
        out.extend(encoded.trim_end_matches('=').chars().map(|byte| if byte == '/' { ',' } else { byte }));
        out.push('-');
        utf16.clear();
    }

    let mut out = String::with_capacity(text.len());
    let mut utf16 = Vec::new();
    for letter in text.chars() {
        if (' '..='~').contains(&letter) {
            append_shift(&mut out, &mut utf16);
            out.push(letter);
            if letter == '&' { out.push('-'); }
        } else {
            for unit in letter.encode_utf16(&mut [0; 2]) {
                utf16.extend(unit.to_be_bytes());
            }
        }
    }
    append_shift(&mut out, &mut utf16);
    out
}

pub fn decode_utf7(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((plain, shift)) = rest.split_once('&') {
        out.push_str(plain);
        let Some((word, tail)) = shift.split_once('-') else {
            out.push('&');
            out.push_str(shift);
            return out;
        };
        if word.is_empty() {
            out.push('&');
        } else {
            let mut bytes = Vec::new();
            for byte in word.bytes() {
                let value = match byte {
                    b'A'..=b'Z' => byte - b'A',
                    b'a'..=b'z' => byte - b'a' + 26,
                    b'0'..=b'9' => byte - b'0' + 52,
                    b'+' => 62,
                    b',' => 63,
                    _ => continue,
                };
                bytes.push(value);
            }
            let mut bits = 0u32;
            let mut count = 0;
            let mut raw = Vec::new();
            for value in bytes {
                bits = (bits << 6) | u32::from(value);
                count += 6;
                if count >= 16 {
                    count -= 16;
                    raw.push(((bits >> count) & 0xffff) as u16);
                }
            }
            out.push_str(&String::from_utf16_lossy(&raw));
        }
        rest = tail;
    }
    out.push_str(rest);
    out
}

async fn read_line<R: AsyncBufRead + Unpin>(reader: &mut R) -> std::io::Result<Option<String>> {
    let mut line = Vec::new();
    let read = timeout(crate::engine::wait(), reader.read_until(b'\n', &mut line))
        .await
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "süre doldu"))??;
    if read == 0 {
        return Ok(None);
    }
    while line.last().is_some_and(|byte| *byte == b'\n' || *byte == b'\r') {
        line.pop();
    }
    Ok(Some(String::from_utf8_lossy(&line).into_owned()))
}

fn index(link: Link) -> usize {
    match link {
        Link::Watcher => 0,
        Link::Command => 1,
    }
}
