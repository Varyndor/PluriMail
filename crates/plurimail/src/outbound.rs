// Bu dosyaya uygulanan AGPL-3.0 ek koşulları depo kökündeki NOTICE.md dosyasındadır.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::setup::Setup;
use crate::session::{Login, Security};

use sqlx::PgPool;

#[derive(Clone)]
pub struct Queue {
    pool: PgPool,
    root: PathBuf,
}

impl Queue {
    pub async fn open(url: &str, root: &Path) -> Result<Self, String> {
        let pool = crate::db::pool(url)
            .await
            .map_err(|_| "veritabanına bağlanılamadı".to_string())?;
        Self::from_pool(pool, root)
    }

    pub fn from_pool(pool: PgPool, root: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(root).map_err(|_| "kuyruk dizini açılamadı".to_string())?;
        Ok(Self { pool, root: root.to_path_buf() })
    }

    pub async fn enqueue(&self, account: &str, raw: &str) -> Result<String, String> {
        self.enqueue_from(account, None, raw).await
    }

    pub(crate) async fn enqueue_from(&self, account: &str, identity: Option<&str>, raw: &str) -> Result<String, String> {
        static WRITING: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
        let _slot = WRITING.acquire().await.map_err(|_| "kuyruk kapalı".to_string())?;
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(|_| "kimlik üretilemedi".to_string())?;
        let id = bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
        let message_id = wire_id(raw).map(str::to_owned).unwrap_or_else(|| format!("<{id}@plurimail>"));
        let path = self.root.join(&id);
        let mut guard = self.pool.begin().await.map_err(|_| "kuyruk açılamadı".to_string())?;
        crate::backup::protect_files(&mut guard).await?;
        sqlx::query(
            "insert into outbound (id, account, message_id, path, status, sender_address)
             values ($1, $2, $3, $4, 'preparing', $5)",
        ).bind(&id).bind(account).bind(&message_id)
            .bind(path.to_string_lossy().replace('\\', "/")).bind(identity)
            .execute(&self.pool).await.map_err(|_| "kuyruk satırı yazılamadı".to_string())?;

        let message = if wire_id(raw).is_some() {
            raw.to_owned()
        } else {
            format!("Message-ID: {message_id}\r\n{raw}")
        };
        let result = tokio::task::spawn_blocking(move || write_message(&path, &message)).await
            .map_err(|_| "mektup yazımı tamamlanamadı".to_string())?;
        if let Err(error) = result {
            self.set_status(&id, "preparing", "failed").await?;
            return Err(error);
        }
        self.set_status(&id, "preparing", "queued").await?;
        guard.commit().await.map_err(|_| "kuyruk yazılamadı".to_string())?;
        Ok(id)
    }

    fn prefix(&self) -> String {
        format!("{}/", self.root.to_string_lossy().replace('\\', "/"))
    }

    pub async fn work(self, setup: std::sync::Arc<Setup>) {
        let (_stop, signal) = tokio::sync::watch::channel(false);
        self.work_until(setup, signal).await;
    }

    pub(crate) async fn work_until(self, setup: std::sync::Arc<Setup>, mut stop: tokio::sync::watch::Receiver<bool>) {
        while !*stop.borrow() {
            match self.run_due(&setup, &stop).await {
                Ok(()) => {}
                Err(error) => tracing::warn!("{error}"),
            }
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(2)) => {}
                changed = stop.changed() => if changed.is_err() { return; },
            }
        }
    }

    async fn run_due(&self, setup: &Setup, stop: &tokio::sync::watch::Receiver<bool>) -> Result<(), String> {
        let ids: Vec<String> = sqlx::query_scalar(
            "select id from outbound where status in ('queued','no_copy','sending')
             and next_attempt_at <= now() and starts_with(path, $1) order by next_attempt_at, id limit 16",
        ).bind(self.prefix()).fetch_all(&self.pool).await.map_err(|_| "gönderim kuyruğu okunamadı".to_string())?;
        for id in ids {
            if *stop.borrow() { break; }
            if let Err(error) = self.process(&id, setup).await {
                tracing::debug!("gönderim işi tamamlanamadı: {error}");
            }
        }
        Ok(())
    }

    pub(crate) async fn process(&self, id: &str, setup: &Setup) -> Result<(), String> {
        static ACTIVE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
        let _slot = ACTIVE.acquire().await.map_err(|_| "gönderim görevi kapalı".to_string())?;
        let mut lock = self.pool.begin().await.map_err(|_| "kuyruk açılamadı".to_string())?;
        let acquired: bool = sqlx::query_scalar("select pg_try_advisory_xact_lock(hashtextextended($1, 1))")
            .bind(id).fetch_one(&mut *lock).await.map_err(|_| "kuyruk kilitlenemedi".to_string())?;
        if !acquired { return Ok(()); }
        crate::backup::protect_files(&mut lock).await?;
        sqlx::query("update outbound set status = 'uncertain' where id = $1 and starts_with(path, $2)
                     and status = 'sending' and next_attempt_at <= now()")
            .bind(id).bind(self.prefix()).execute(&self.pool).await
            .map_err(|_| "gönderim durumu kurtarılamadı".to_string())?;
        let row: Option<(String, String, String, String, Option<String>)> = sqlx::query_as(
            "update outbound set next_attempt_at = now() + interval '1 minute'
             where id = $1 and starts_with(path, $2) and status in ('queued','no_copy') and next_attempt_at <= now()
             returning account, message_id, path, status, sender_address",
        ).bind(id).bind(self.prefix()).fetch_optional(&self.pool).await.map_err(|_| "kuyruk okunamadı".to_string())?;
        let Some((account, message_id, path, status, identity)) = row else { return Ok(()) };
        let book = setup.book().await?;
        if status == "queued" {
            let smtp = match identity.as_deref() {
                Some(address) => book.sender_smtp(&account, address).await?,
                None => book.smtp_login(&account).await?,
            };
            let Some(smtp) = smtp else { return self.rejected(id).await; };
            let provider_saves_copy = smtp.host.eq_ignore_ascii_case("smtp.gmail.com") && smtp.security != Security::Plain
                && smtp.user.eq_ignore_ascii_case(&account);
            let credential = if smtp.oauth.is_some() { Some(book.secret(&account).await?) } else { None };
            let result = self.deliver(id, &smtp, send_wait(), provider_saves_copy, identity.as_deref()).await;
            if matches!(&result, Err(crate::accounts::OAuthError::ReconnectRequired))
                && let Some(credential) = credential {
                let current: Option<String> = sqlx::query_scalar("select secret from account where address = $1 for update")
                    .bind(&account).fetch_optional(&mut *lock).await.map_err(|_| "gönderim hesabı okunamadı")?;
                if current.as_deref() == Some(credential.as_str()) {
                    sqlx::query("update outbound set status = 'consent_required' where id = $1 and status = 'queued'")
                        .bind(id).execute(&mut *lock).await.map_err(|_| "gönderim izni kaydedilemedi")?;
                }
                return lock.commit().await.map_err(|_| "gönderim izni kaydedilemedi".into());
            }
            result?;
            if provider_saves_copy {
                crate::schedule::request_sync(&account);
                return lock.commit().await.map_err(|_| "gönderim işlemi tamamlanamadı".into());
            }
        }
        let Some(folder) = book.sent_folder(&account).await? else { return Ok(()) };
        let Some(imap) = book.imap_login(&account).await? else { return Ok(()) };
        let raw = read_message(path).await?;
        if wire_id(&raw) != Some(message_id.as_str()) {
            self.set_status(id, "no_copy", "copy_review").await?;
            return Ok(());
        }
        let tries: i32 = sqlx::query_scalar(
            "update outbound set tries = least(tries, 599) + 1, next_attempt_at = now() + make_interval(secs => least(600, 5 * (least(tries,119) + 1)))
             where id = $1 and status = 'no_copy' returning tries",
        ).bind(id).fetch_one(&self.pool).await.map_err(|_| "kopya kuyruğu yazılamadı".to_string())?;
        crate::session::append_message(&imap, &folder, &strip_bcc(&raw), Some((&message_id, tries > 1))).await?;
        self.copied(id).await?;
        crate::schedule::request_sync(&account);
        lock.commit().await.map_err(|_| "kuyruk işlemi tamamlanamadı".into())
    }

    pub async fn prepare(&self, id: &str) -> Result<Option<String>, String> {
        Ok(self.claim(id).await?.map(|raw| strip_bcc(&raw)))
    }

    async fn claim(&self, id: &str) -> Result<Option<String>, String> {
        let path: Option<String> = sqlx::query_scalar(
            "update outbound set status = 'sending'
             where id = $1 and starts_with(path, $2) and status = 'queued' returning path",
        )
        .bind(id)
        .bind(self.prefix())
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| "kuyruk okunamadı".to_string())?;
        let Some(path) = path else {
            return Ok(None);
        };
        match read_message(path).await {
            Ok(raw) => Ok(Some(raw)),
            Err(_) => {
                self.rejected(id).await?;
                Err("mektup okunamadı".to_string())
            }
        }
    }

    pub async fn send(&self, id: &str, host: &str, port: u16) -> Result<(), String> {
        if self.status(id).await? == "accepted" {
            return Ok(());
        }
        let Some(body) = self.claim(id).await? else {
            return Ok(());
        };
        let login = Login { host: host.into(), port, security: Security::smtp(port), user: String::new(), password: String::new(), oauth: None };
        match smtp_send(&login, &body, None).await {
            Ok(()) => self.accepted(id, true).await,
            Err(_) => {
                self.rejected(id).await?;
                Err("Gönderilemedi.".to_string())
            }
        }
    }

    pub async fn send_as(&self, id: &str, host: &str, port: u16, user: &str, pass: &str) -> Result<(), String> {
        self.send_as_with_timeout(id, host, port, user, pass, send_wait()).await
    }

    pub async fn send_as_with_timeout(&self, id: &str, host: &str, port: u16, user: &str, pass: &str, wait: std::time::Duration) -> Result<(), String> {
        let login = Login { host: host.into(), port, security: Security::smtp(port), user: user.into(), password: pass.into(), oauth: None };
        self.deliver(id, &login, wait, true, None).await.map_err(String::from)
    }

    async fn deliver(&self, id: &str, login: &Login, wait: std::time::Duration, copied: bool, expected_sender: Option<&str>) -> Result<(), crate::accounts::OAuthError> {
        if login.user.is_empty() {
            self.fail(id).await?;
            return Err("kimlik yok".into());
        }
        if self.status(id).await? == "accepted" {
            return Ok(());
        }
        let token = login.oauth_token().await?;
        let Some(body) = self.claim(id).await? else {
            return Ok(());
        };
        if expected_sender.is_some_and(|address| sender(&body) != address) {
            self.rejected(id).await?;
            return Err("Kuyrukta kayıtlı gönderen adresi eşleşmedi.".into());
        }
        let result = tokio::time::timeout(wait, smtp_send(login, &body, token.as_deref())).await;
        match result {
            Ok(Ok(())) => self.accepted(id, copied).await.map_err(Into::into),
            Ok(Err(SmtpFailure::Rejected)) => {
                self.rejected(id).await?;
                Err("Gönderilemedi.".into())
            }
            Ok(Err(SmtpFailure::Unconfirmed)) | Err(_) => {
                self.set_status(id, "sending", "uncertain").await?;
                Err("teslim doğrulanamadı".into())
            }
        }
    }

    pub async fn accepted(&self, id: &str, copied: bool) -> Result<(), String> {
        let status = if copied { "accepted" } else { "no_copy" };
        self.set_status(id, "sending", status).await
    }

    pub(crate) async fn copied(&self, id: &str) -> Result<(), String> {
        self.set_status(id, "no_copy", "accepted").await
    }

    pub async fn rejected(&self, id: &str) -> Result<(), String> {
        sqlx::query("update outbound set status = 'failed' where id = $1 and status in ('queued', 'sending') and starts_with(path, $2)")
            .bind(id)
            .bind(self.prefix())
            .execute(&self.pool)
            .await
            .map_err(|_| "kuyruk yazılamadı".to_string())?;
        Ok(())
    }

    async fn fail(&self, id: &str) -> Result<(), String> {
        sqlx::query("update outbound set status = 'failed' where id = $1 and status = 'queued' and starts_with(path, $2)")
            .bind(id)
            .bind(self.prefix())
            .execute(&self.pool)
            .await
            .map_err(|_| "kuyruk yazılamadı".to_string())?;
        Ok(())
    }

    pub async fn retry_due(&self, host: &str, port: u16) -> Result<(), String> {
        for id in self.due().await? {
            let row: Option<(String,)> = sqlx::query_as("select path from outbound where id = $1")
                .bind(&id).fetch_optional(&self.pool).await.map_err(|_| "kuyruk okunamadı".to_string())?;
            let Some((path,)) = row else { continue };
            if !std::path::Path::new(&path).is_file() {
                sqlx::query("update outbound set status = 'failed' where id = $1")
                    .bind(&id).execute(&self.pool).await.map_err(|_| "kuyruk yazılamadı".to_string())?;
                continue;
            }
            let _ = self.send(&id, host, port).await;
        }
        Ok(())
    }

    pub async fn mark_given(&self, id: &str) -> Result<(), String> {
        self.set_status(id, "queued", "sending").await
    }

    pub async fn recover(&self) -> Result<(), String> {
        let mut guard = self.pool.begin().await.map_err(|_| "kuyruk açılamadı".to_string())?;
        crate::backup::lock_files(&mut guard).await?;
        let preparing: Vec<(String, String)> = sqlx::query_as(
            "select id, path from outbound where status = 'preparing' and starts_with(path, $1)",
        ).bind(self.prefix()).fetch_all(&self.pool).await.map_err(|_| "yarım kuyruk okunamadı".to_string())?;
        for (id, path) in preparing {
            let path = PathBuf::from(path);
            let status = if path.is_file() { "queued" } else { "failed" };
            self.set_status(&id, "preparing", status).await?;
            std::fs::remove_file(path.with_extension("partial")).ok();
        }
        sqlx::query("update outbound set status = 'uncertain' where status = 'sending' and starts_with(path, $1)")
            .bind(self.prefix()).execute(&self.pool).await.map_err(|_| "kuyruk yazılamadı".to_string())?;
        sqlx::query("update outbound set next_attempt_at = now() where status in ('queued','no_copy') and starts_with(path, $1)")
            .bind(self.prefix()).execute(&self.pool).await.map_err(|_| "kuyruk yazılamadı".to_string())?;
        guard.commit().await.map_err(|_| "kuyruk kurtarılamadı".into())
    }

    pub async fn status(&self, id: &str) -> Result<String, String> {
        self.one("status", id).await
    }

    pub async fn message_id(&self, id: &str) -> Result<String, String> {
        self.one("message_id", id).await
    }

    pub async fn ids(&self) -> Result<Vec<(String, String)>, String> {
        let rows: Vec<(String, String)> = sqlx::query_as("select id, status from outbound order by id")
            .fetch_all(&self.pool).await.map_err(|_| "kuyruk okunamadı".to_string())?;
        Ok(rows)
    }

    pub async fn due(&self) -> Result<Vec<String>, String> {
        self.list("queued").await
    }

    pub async fn copy_due(&self) -> Result<Vec<String>, String> {
        self.list("no_copy").await
    }

    async fn set_status(&self, id: &str, from: &str, to: &str) -> Result<(), String> {
        sqlx::query("update outbound set status = $3 where id = $1 and status = $2 and starts_with(path, $4)")
            .bind(id)
            .bind(from)
            .bind(to)
            .bind(self.prefix())
            .execute(&self.pool)
            .await
            .map_err(|_| "kuyruk yazılamadı".to_string())?;
        Ok(())
    }

    async fn one(&self, column: &str, id: &str) -> Result<String, String> {
        let sql = match column {
            "status" => "select status from outbound where id = $1",
            "message_id" => "select message_id from outbound where id = $1",
            _ => return Err("kolon yok".to_string()),
        };
        sqlx::query_scalar(sql)
            .bind(id)
            .fetch_one(&self.pool)
            .await
            .map_err(|_| "kuyruk okunamadı".to_string())
    }

    async fn list(&self, status: &str) -> Result<Vec<String>, String> {
        let rows: Vec<(String,)> = sqlx::query_as(
            "select id from outbound where status = $1 and starts_with(path, $2) order by id",
        )
        .bind(status)
        .bind(self.prefix())
        .fetch_all(&self.pool)
        .await
        .map_err(|_| "kuyruk okunamadı".to_string())?;
        Ok(rows.into_iter().map(|row| row.0).collect())
    }
}

pub fn recipients(raw: &str) -> Vec<String> {
    let headers = raw.split_once("\r\n\r\n").or_else(|| raw.split_once("\n\n")).map_or(raw, |(headers, _)| headers);
    let mut seen = std::collections::HashSet::new();
    ["to", "cc", "bcc"].into_iter().flat_map(|name| mail_addresses(&crate::mime::header_value(headers, name)))
        .filter(|address| seen.insert(address.to_ascii_lowercase())).collect()
}

pub(crate) fn mail_addresses(value: &str) -> Vec<String> {
    if let Ok(mailboxes) = value.parse::<lettre::message::Mailboxes>() {
        return mailboxes.into_iter().map(|mailbox| mailbox.email.to_string()).collect();
    }
    value.split(',').filter_map(|part| {
        let part = part.trim();
        let address = part.rsplit_once('<').and_then(|(_, address)| address.strip_suffix('>')).unwrap_or(part);
        address.parse::<lettre::Address>().ok().map(|address| address.to_string())
    }).collect()
}

fn sender(raw: &str) -> String {
    let headers = raw.split_once("\r\n\r\n").or_else(|| raw.split_once("\n\n")).map_or(raw, |(headers, _)| headers);
    mail_addresses(&crate::mime::header_value(headers, "from")).into_iter().next().unwrap_or_else(|| "ben@ornek".to_string())
}

fn send_wait() -> Duration {
    let secs = crate::config::configured_limits().map_or(1, |limits| limits.send_secs);
    Duration::from_secs(secs.max(1))
}

fn wire_id(raw: &str) -> Option<&str> {
    raw.lines().take_while(|line| !line.is_empty()).find_map(|line| {
        let (name, value) = line.split_once(':')?;
        (name.eq_ignore_ascii_case("Message-ID") && !value.trim().is_empty()).then_some(value.trim())
    })
}

fn write_message(path: &Path, raw: &str) -> Result<(), String> {
    let partial = path.with_extension("partial");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&partial).map_err(|_| "mektup yazılamadı".to_string())?;
    let written = file.write_all(raw.as_bytes()).and_then(|_| file.sync_all());
    drop(file);
    if written.and_then(|_| std::fs::rename(&partial, path)).is_err() {
        std::fs::remove_file(&partial).ok();
        return Err("mektup yerine konamadı".into());
    }
    Ok(())
}

async fn read_message(path: String) -> Result<String, String> {
    tokio::task::spawn_blocking(move || std::fs::read_to_string(path)).await
        .map_err(|_| "mektup okunamadı".to_string())?.map_err(|_| "mektup okunamadı".into())
}

enum SmtpFailure {
    Rejected,
    Unconfirmed,
}

fn smtp_transport(login: &Login, token: Option<&str>) -> Result<lettre::AsyncSmtpTransport<lettre::Tokio1Executor>, lettre::transport::smtp::Error> {
    use lettre::transport::smtp::authentication::{Credentials, Mechanism};
    use lettre::transport::smtp::client::{Tls, TlsParameters};
    use lettre::{AsyncSmtpTransport, Tokio1Executor};

    let builder = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&login.host).port(login.port);
    let builder = match login.security {
        Security::Tls => builder.tls(Tls::Wrapper(TlsParameters::new(login.host.clone())?)),
        Security::StartTls => builder.tls(Tls::Required(TlsParameters::new(login.host.clone())?)),
        Security::Plain => builder,
    };
    let builder = if token.is_some() { builder.authentication(vec![Mechanism::Xoauth2]) } else { builder };
    Ok(if login.user.is_empty() {
        builder.build()
    } else {
        builder.credentials(Credentials::new(login.user.clone(), token.unwrap_or(&login.password).to_owned())).build()
    })
}

pub(crate) async fn check_smtp(login: &Login) -> Result<(), String> {
    let token = login.oauth_token().await?;
    let mailer = smtp_transport(login, token.as_deref()).map_err(|_| "SMTP güvenlik ayarı geçersiz.")?;
    match tokio::time::timeout(send_wait(), mailer.test_connection()).await {
        Ok(Ok(true)) => Ok(()),
        Ok(Err(error)) if error.is_tls() => Err("SMTP TLS bağlantısı doğrulanamadı.".into()),
        Ok(_) => Err("SMTP sunucusunu ve gönderim kimliğini kontrol edin.".into()),
        Err(_) => Err("SMTP doğrulaması zaman aşımına uğradı.".into()),
    }
}

async fn smtp_send(login: &Login, body: &str, token: Option<&str>) -> Result<(), SmtpFailure> {
    use lettre::address::Envelope;
    use lettre::AsyncTransport;

    let mailer = smtp_transport(login, token).map_err(|_| SmtpFailure::Rejected)?;
    let from = sender(body).parse().map_err(|_| SmtpFailure::Rejected)?;
    let targets = recipients(body);
    if targets.is_empty() { return Err(SmtpFailure::Rejected); }
    let mut parsed = Vec::new();
    for target in &targets {
        parsed.push(target.parse().map_err(|_| SmtpFailure::Rejected)?);
    }
    let envelope = Envelope::new(Some(from), parsed).map_err(|_| SmtpFailure::Rejected)?;
    let raw = strip_bcc(body);
    mailer.send_raw(&envelope, raw.as_bytes()).await.map(|_| ()).map_err(|error| {
        if error.is_transient() || error.is_permanent() || error.is_tls() {
            SmtpFailure::Rejected
        } else {
            SmtpFailure::Unconfirmed
        }
    })
}

pub fn check_size(bytes: usize, limit: u64) -> Result<(), String> {
    if bytes as u64 > limit { Err("Ek çok büyük.".to_string()) } else { Ok(()) }
}

pub fn smtp_copy(raw: &str) -> String {
    strip_bcc(raw)
}

pub fn reply_to(to: &str, subject: &str, body: &str, original: &str, message_id: &str) -> String {
    let base = reply(to, subject, body, original);
    if message_id.is_empty() { return base; }
    let Some((header, rest)) = base.split_once("\r\n\r\n") else { return base };
    format!("{header}\r\nIn-Reply-To: {message_id}\r\nReferences: {message_id}\r\n\r\n{rest}")
}

pub fn reply_all(sender: &str, to: &str, copy: &str) -> String {
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for raw in to.split(',').chain(copy.split(',')) {
        let address = raw.trim().to_ascii_lowercase();
        if address.is_empty() || address == sender.to_ascii_lowercase() || !seen.insert(address) { continue; }
        out.push(raw.trim().to_string());
    }
    out.join(", ")
}

pub fn reply(to: &str, subject: &str, body: &str, original: &str) -> String {
    let subject = if subject.to_ascii_lowercase().starts_with("re:") { subject.to_string() } else { format!("Re: {subject}") };
    format!("To: {to}\r\nSubject: {subject}\r\n\r\n{body}\r\n\r\n--- özgün ---\r\n{original}\r\n")
}

pub fn forward(to: &str, subject: &str, note: &str, original_from: &str, original: &str) -> String {
    let subject = if subject.to_ascii_lowercase().starts_with("fwd:") { subject.to_string() } else { format!("Fwd: {subject}") };
    format!("To: {to}\r\nSubject: {subject}\r\n\r\n{note}\r\n\r\n---------- İletilen mesaj ----------\r\nKimden: {original_from}\r\nKonu: {subject}\r\n\r\n{original}\r\n")
}

pub fn dot_stuff(body: &str) -> String {
    let mut out = String::new();
    for (index, line) in body.split("\r\n").enumerate() {
        if index > 0 { out.push_str("\r\n"); }
        if line.starts_with('.') { out.push('.'); }
        out.push_str(line);
    }
    out
}

fn strip_bcc(raw: &str) -> String {
    let Some((header, body)) = raw.split_once("\r\n\r\n") else {
        return raw.to_string();
    };
    let header = header
        .split("\r\n")
        .filter(|line| !line.to_ascii_lowercase().starts_with("bcc:"))
        .collect::<Vec<_>>()
        .join("\r\n");
    format!("{header}\r\n\r\n{body}")
}
