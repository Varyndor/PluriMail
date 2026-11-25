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
) -> Result<Vec<RemoteFolder>, String> {
    let mut folders = Vec::new();
    let plain = "LIST \"\" \"*\"";
    for command in [special_use.then_some("LIST \"\" \"*\" RETURN (SPECIAL-USE)"), Some(plain)].into_iter().flatten() {
        folders.clear();
        let accepted = crate::engine::selected_command(session, command, |response| {
            let Response::MailboxData(MailboxDatum::List(data)) = response else { return };
            let path = decode_utf7(&data.name);
            let (path, role) = if path.eq_ignore_ascii_case("INBOX") {
                ("INBOX".to_string(), Some("gelen"))
            } else {
                let role = data.name_attributes.iter().find_map(|attribute| match attribute {
                    NameAttribute::Sent => Some("gonderilmis"),
                    NameAttribute::Drafts => Some("taslak"),
                    NameAttribute::Trash => Some("cop"),
                    NameAttribute::Junk => Some("gereksiz"),
                    NameAttribute::Archive => Some("arsiv"),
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
    Err("Sunucu klasörleri listelenemedi.".into())
}

pub(crate) async fn list_remote(login: &Login) -> Result<Vec<RemoteFolder>, String> {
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
            let charset = word[..first].to_ascii_lowercase();
            let encoding = &word[first + 1..first + 1 + second];
            let body = &word[body_at..body_at + close];
            let raw = if encoding.eq_ignore_ascii_case("Q") {
                decode_q_bytes(body)
            } else if encoding.eq_ignore_ascii_case("B") {
                decode_b_bytes(body)
            } else {
                body.as_bytes().to_vec()
            };
            out.push_str(&charset_text(&charset, &raw));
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
            let pair = &text[index + 1..index + 3];
            raw.push(u8::from_str_radix(pair, 16).unwrap_or(b'?'));
            index += 3;
        } else {
            raw.push(bytes[index]);
            index += 1;
        }
    }
    raw
}

pub(crate) fn charset_text(charset: &str, raw: &[u8]) -> String {
    if charset == "utf-8" || charset == "us-ascii" || charset.is_empty() {
        return String::from_utf8_lossy(raw).into_owned();
    }
    if charset == "iso-8859-9" || charset == "windows-1254" {
        return raw.iter().map(|byte| windows_1254(*byte)).collect();
    }
    String::from_utf8_lossy(raw).into_owned()
}

fn windows_1254(byte: u8) -> char {
    match byte {
        0x80 => '\u{20ac}', 0x82 => '\u{201a}', 0x83 => '\u{0192}', 0x84 => '\u{201e}', 0x85 => '\u{2026}', 0x86 => '\u{2020}', 0x87 => '\u{2021}',
        0x88 => '\u{02c6}', 0x89 => '\u{2030}', 0x8A => '\u{0160}', 0x8B => '\u{2039}', 0x8C => '\u{0152}', 0x91 => '\u{2018}', 0x92 => '\u{2019}',
        0x93 => '\u{201c}', 0x94 => '\u{201d}', 0x95 => '\u{2022}', 0x96 => '\u{2013}', 0x97 => '\u{2014}', 0x98 => '\u{02dc}', 0x99 => '\u{2122}',
        0x9A => '\u{0161}', 0x9B => '\u{203a}', 0x9C => '\u{0153}', 0x9F => '\u{0178}', 0xD0 => '\u{011e}', 0xDD => '\u{0130}', 0xDE => '\u{015e}',
        0xF0 => '\u{011f}', 0xFD => '\u{0131}', 0xFE => '\u{015f}', other => other as char,
    }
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
    pub(crate) async fn oauth_token(&self) -> Result<Option<String>, String> {
        match &self.oauth {
            Some(access) if self.security != Security::Plain => access.token().await.map(Some),
            Some(_) => Err("OAuth kimliği için şifreli bağlantı gerekli.".into()),
            None => Ok(None),
        }
    }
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
) -> Result<async_imap::Session<S>, String> {
    timeout(crate::engine::wait(), client.login(&login.user, &login.password)).await
        .map_err(|_| "giriş zaman aşımı".to_string())?
        .map_err(|(error, _)| match error {
            async_imap::error::Error::No(reason) if reason.to_ascii_lowercase().contains("application-specific password required") =>
                "uygulama parolası gerekli".to_string(),
            async_imap::error::Error::No(_) if ["imap.yandex.com", "imap.ya.ru"]
                .iter().any(|host| login.host.eq_ignore_ascii_case(host)) => "yandex girişi reddedildi".to_string(),
            async_imap::error::Error::No(_) | async_imap::error::Error::Bad(_)
            | async_imap::error::Error::Validate(_) => "giriş olmadı".to_string(),
            _ => "giriş okunamadı".to_string(),
        })
}

pub(crate) async fn connect_login(login: &Login) -> Result<async_imap::Session<Box<dyn ImapTransport>>, String> {
    let token = login.oauth_token().await?;
    let client = connect(&login.host, login.port, login.security).await?;
    match (login.oauth.as_ref(), token) {
        (Some(access), Some(token)) => oauth_client(client, access.provider(), &login.user, &token).await,
        _ => login_client(client, login).await,
    }
}

async fn oauth_client<S: ImapTransport>(
    client: async_imap::Client<S>, provider: crate::accounts::Provider, user: &str, token: &str,
) -> Result<async_imap::Session<S>, String> {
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
            async_imap::error::Error::No(_) | async_imap::error::Error::Bad(_) => "oauth imap reddedildi".into(),
            _ => "giriş okunamadı".into(),
        })
}

struct Xoauth2(String);

impl async_imap::Authenticator for Xoauth2 {
    type Response = String;

    fn process(&mut self, _challenge: &[u8]) -> String {
        std::mem::take(&mut self.0)
    }
}

pub(crate) fn imap_auth_rejected(error: &str) -> bool {
    matches!(error, "giriş olmadı" | "oauth imap reddedildi" | "uygulama parolası gerekli" | "yandex girişi reddedildi")
        || error == crate::accounts::OAUTH_RECONNECT_REQUIRED
}

pub(crate) fn imap_issue(error: &str) -> &str {
    match error {
        "giriş olmadı" => "IMAP oturumu açılamadı. Kullanıcı adını ve posta parolasını kontrol edin.",
        "uygulama parolası gerekli" => "IMAP sunucusu uygulama parolası istiyor. Sağlayıcınızdan posta uygulama parolası oluşturun veya sağlayıcıyla bağlanın.",
        "yandex girişi reddedildi" => "Yandex giriş bilgisini reddetti. Kullanıcı adını doğrulayın, Yandex Mail’de IMAP erişimini açın ve posta uygulama parolası kullanın.",
        "giriş okunamadı" => "IMAP giriş yanıtı okunamadı.",
        "bağlantı kurulamadı" => "IMAP sunucusuna ulaşılamadı. Sunucu adresini ve bağlantı noktasını kontrol edin.",
        "süre doldu" => "IMAP bağlantısı için bekleme süresi doldu. Sunucu adresini, bağlantı noktasını ve ağ erişimini kontrol edin.",
        "karşılama zaman aşımı" => "IMAP sunucusu ilk yanıtı zamanında vermedi. Bağlantı noktasını ve güvenlik ayarını kontrol edin.",
        "giriş zaman aşımı" => "IMAP sunucusu giriş isteğine zamanında yanıt vermedi.",
        "oauth imap reddedildi" => "IMAP sunucusu sağlayıcı iznini reddetti. Doğru posta hesabını seçtiğinizi ve IMAP erişiminin açık olduğunu kontrol edin.",
        error if error.starts_with("OAuth ") || error.starts_with("Sağlayıcı ") => error,
        "Sertifika doğrulanamadı." => "IMAP TLS bağlantısı doğrulanamadı. Sunucu adını ve güvenlik ayarını kontrol edin.",
        "IMAP STARTTLS zaman aşımı" => "IMAP STARTTLS isteği zaman aşımına uğradı.",
        "IMAP sunucusu STARTTLS isteğini reddetti." => "IMAP sunucusu STARTTLS isteğini reddetti.",
        "karşılama okunamadı" | "karşılama yok" => "IMAP sunucusunun karşılama yanıtı alınamadı.",
        "bağlantı koptu" => "IMAP bağlantısı kesildi.",
        "INBOX seçilemedi" => "Sunucudaki Gelen Kutusu seçilemedi.",
        _ => "IMAP işlemi tamamlanamadı. Yeniden bağlanarak sunucu ayarlarını doğrulayabilirsiniz.",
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
        let socket = TcpStream::connect((host, port))
            .await
            .map_err(|_| "bağlantı kurulamadı".to_string())?;
        if port == 993 {
 let socket = tls_connect(host, socket, false).await?;
 let mut lines = BufReader::new(socket);
 login(&mut lines, user, pass).await?;
 return idle_loop(&mut lines, limit, renewals).await;
 }
 let mut lines = BufReader::new(socket);
 let greeting = read_line(&mut lines).await.map_err(|_| "karşılama yok".to_string())?;
 if !greeting.unwrap_or_default().contains("OK") {
 return Err("karşılama yok #1".to_string());
 }
 login(&mut lines, user, pass).await?;
 idle_loop(&mut lines, limit, renewals).await
}
}

async fn login<R: AsyncBufRead + Unpin + tokio::io::AsyncWrite>(lines: &mut R, user: &str, pass: &str) -> Result<(), String> {
    lines.write_all(format!("a1 LOGIN {user} {pass}\r\n").as_bytes()).await.map_err(|_| "giriş yazılamadı".to_string())?;
    loop {
        let line = read_line(lines).await.map_err(|_| "giriş okunamadı".to_string())?.ok_or("giriş okunamadı")?;
        if line.contains(pass) { return Err("parola cevapta".to_string()); }
        if line.starts_with("a1 ") {
            if !line.contains("OK") { return Err("giriş olmadı".to_string()); }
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

async fn read_count<R: AsyncBufRead + Unpin + tokio::io::AsyncWrite>(lines: &mut R, user: &str, pass: &str) -> Result<u32, String> {
    let greeting = read_line(lines).await.map_err(|_| "karşılama yok".to_string())?;
    if !greeting.unwrap_or_default().contains("OK") {
        return Err("karşılama yok".to_string());
    }
    lines.write_all(format!("a1 LOGIN {user} {pass}\r\n").as_bytes()).await.map_err(|_| "giriş yazılamadı".to_string())?;
    loop {
        let line = read_line(lines).await.map_err(|_| "giriş okunamadı".to_string())?.ok_or("giriş okunamadı")?;
        if line.contains(pass) { return Err("parola cevapta".to_string()); }
        if line.starts_with("a1 ") {
            if !line.contains("OK") { return Err("giriş olmadı".to_string()); }
            break;
        }
    }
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
    count.ok_or("mektup sayısı yok".to_string())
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
