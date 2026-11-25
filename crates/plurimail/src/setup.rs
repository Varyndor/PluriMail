// Bu dosyaya uygulanan AGPL-3.0 ek koşulları depo kökündeki NOTICE.md dosyasındadır.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering};

use argon2::password_hash::SaltString;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use sqlx::PgPool;
use tokio::sync::{OnceCell, Semaphore};

static PASSWORD_WORK: OnceLock<Semaphore> = OnceLock::new();

pub struct Setup {
    url: String,
    root: PathBuf,
    pool: OnceCell<PgPool>,
    unread: Arc<crate::mailbox::UnreadCache>,
    pub(crate) imap_issues: crate::schedule::ImapIssues,
    pub(crate) oauth: Arc<crate::accounts::OAuthRuntime>,
    runtime: Option<AtomicBool>,
}

impl Setup {
    pub fn database_url(&self) -> &str {
        &self.url
    }

    pub fn open(url: &str, root: &Path) -> Self {
        Self {
            url: url.to_string(),
            root: root.to_path_buf(),
            pool: OnceCell::new(),
            unread: Arc::default(),
            imap_issues: crate::schedule::ImapIssues::default(),
            oauth: Arc::new(crate::accounts::OAuthRuntime::new(root)),
            runtime: None,
        }
    }

    pub fn from_pool(url: &str, root: &Path, pool: PgPool) -> Self {
        Self { pool: OnceCell::from(pool), ..Self::open(url, root) }
    }

    pub fn managed(url: &str, root: &Path) -> Self {
        Self { runtime: Some(AtomicBool::new(false)), ..Self::open(url, root) }
    }

    pub fn workers_started(&self) {
        if let Some(runtime) = &self.runtime { runtime.store(true, Ordering::Release); }
    }

    pub(crate) fn runtime_ready(&self) -> bool {
        self.runtime.as_ref().is_none_or(|runtime| runtime.load(Ordering::Acquire))
    }

    pub async fn pool(&self) -> Result<&PgPool, String> {
        self.pool.get_or_try_init(|| crate::db::pool(&self.url)).await
    }

    pub(crate) async fn mailbox(&self) -> Result<crate::mailbox::Box, String> {
        Ok(crate::mailbox::Box::cached(self.pool().await?.clone(), Arc::clone(&self.unread)))
    }

    pub(crate) fn forget_folder_counts(&self, account: &str) {
        if let Ok(mut cache) = self.unread.lock() { cache.remove(account); }
    }

    pub async fn create(&self, first: &str, second: &str) -> Result<(), String> {
        if first != second || first.is_empty() {
            return Err("parolalar aynı değil".to_string());
        }
        if self.has_user().await? {
            return Err("kurulum tamamlanmış".into());
        }
        let password = first.to_owned();
        let salt_bytes = {
            let mut bytes = [0u8; 16];
            getrandom::fill(&mut bytes).map_err(|_| "tuz üretilemedi".to_string())?;
            bytes
        };
        let salt = SaltString::encode_b64(&salt_bytes).map_err(|_| "tuz üretilemedi".to_string())?;
        let hash = password_work(move || {
            Argon2::default().hash_password(password.as_bytes(), &salt)
                .map(|hash| hash.to_string()).map_err(|_| "özet yazılamadı".into())
        }).await?;
        let mut tx = self.pool().await?.begin().await.map_err(|_| "kurulum açılamadı".to_string())?;
        crate::backup::protect_files(&mut tx).await?;
        sqlx::query("select pg_advisory_xact_lock(904218)")
            .execute(&mut *tx).await.map_err(|_| "kurulum kilitlenemedi".to_string())?;
        let inserted = sqlx::query("insert into app_user (id, password) values (1, $1) on conflict (id) do nothing")
            .bind(hash)
            .execute(&mut *tx)
            .await
            .map_err(|_| "özet yazılamadı".to_string())?;
        if inserted.rows_affected() == 0 { return Err("kurulum tamamlanmış".into()); }
        let key_path = self.root.join("key");
        if !key_path.exists() {
            let accounts: bool = sqlx::query_scalar("select exists (select 1 from account)")
                .fetch_one(&mut *tx).await.map_err(|_| "hesaplar doğrulanamadı".to_string())?;
            if accounts || self.root.join("db.vault").exists() { return Err("mevcut kasa anahtarı yok".into()); }
            std::fs::create_dir_all(&self.root).map_err(|_| "dizin açılamadı".to_string())?;
            let mut key = [0u8; 32];
            getrandom::fill(&mut key).map_err(|_| "anahtar üretilemedi".to_string())?;
            write_secret_once(&key_path, &key)?;
        }
        Self::key(&self.root)?;
        tx.commit().await.map_err(|_| "kurulum tamamlanamadı".into())
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn root(&self) -> &std::path::Path {
        &self.root
    }

    pub async fn book(&self) -> Result<crate::accounts::AccountBook, String> {
        self.book_with(self.pool().await?.clone())
    }

    pub fn book_with(&self, pool: sqlx::PgPool) -> Result<crate::accounts::AccountBook, String> {
        let key = Self::key(&self.root)?;
        Ok(crate::accounts::AccountBook::from_pool(pool, &key).with_oauth(Arc::clone(&self.oauth)))
    }

    pub(crate) fn book_at(root: &Path, pool: PgPool) -> Result<crate::accounts::AccountBook, String> {
        let key = Self::key(root)?;
        Ok(crate::accounts::AccountBook::from_pool(pool, &key)
            .with_oauth(Arc::new(crate::accounts::OAuthRuntime::new(root))))
    }

    pub(crate) fn key(root: &Path) -> Result<[u8; 32], String> {
        let key_path = root.join("key");
        owner_only(&key_path)?;
        let bytes = std::fs::read(&key_path).map_err(|_| "anahtar yok".to_string())?;
        if bytes.len() != 32 {
            return Err("anahtar yok".to_string());
        }
        let mut key = [0u8; 32];
        key.copy_from_slice(&bytes);
        Ok(key)
    }

    pub async fn ready(&self) -> Result<bool, String> {
        if !self.has_user().await? { return Ok(false); }
        Self::key(&self.root)?;
        Ok(true)
    }

    async fn has_user(&self) -> Result<bool, String> {
        sqlx::query_scalar("select exists (select 1 from app_user where id = 1)")
            .fetch_one(self.pool().await?)
            .await
            .map_err(|_| "hazır okunamadı".to_string())
    }

    pub async fn unlock(&self, password: &str) -> Result<(), String> {
        Self::key(&self.root)?;
        let stored = hash_of(self).await?;
        let password = password.to_owned();
        password_work(move || {
            let parsed = PasswordHash::new(stored.trim()).map_err(|_| "özet okunamadı".to_string())?;
            Argon2::default().verify_password(password.as_bytes(), &parsed)
                .map_err(|_| "giriş olmadı".to_string())
        }).await
    }

    pub async fn db_secret(&self) -> Result<String, String> {
        let path = self.root.join("db.vault");
        owner_only(&path)?;
        let stored = std::fs::read_to_string(path).map_err(|_| "kasa yok".to_string())?;
        vault_of(self)?.open(stored.trim())
    }

    pub async fn take_db_pass(&self, confirmed: bool) -> Result<(), String> {
        let mut tx = self.pool().await?.begin().await.map_err(|_| "kasa açılamadı".to_string())?;
        crate::backup::protect_files(&mut tx).await?;
        let file = self.root.join("db.pass");
        let plain = std::fs::read_to_string(&file).map_err(|_| "db.pass yok".to_string())?;
        let vault_path = self.root.join("db.vault");
        if !vault_path.exists() {
            let sealed = vault_of(self)?.seal(&plain)?;
            write_secret_once(&vault_path, sealed.as_bytes())?;
        }
        if self.db_secret().await? != plain {
            return Err("kasa farkli".into());
        }
        if confirmed {
            std::fs::remove_file(&file).map_err(|_| "db.pass silinemedi".to_string())?;
        }
        tx.commit().await.map_err(|_| "kasa işlemi tamamlanamadı".into())
    }
}

async fn password_work<T: Send + 'static>(work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    let permit = PASSWORD_WORK.get_or_init(|| Semaphore::new(2)).try_acquire()
        .map_err(|_| "parola işlemleri yoğun".to_string())?;
    tokio::task::spawn_blocking(move || { let _permit = permit; work() })
        .await.map_err(|_| "parola işlemi tamamlanamadı".to_string())?
}

fn vault_of(setup: &Setup) -> Result<crate::vault::Vault, String> {
    Ok(crate::vault::Vault::new(&Setup::key(&setup.root)?))
}

fn write_secret_once(path: &Path, content: &[u8]) -> Result<(), String> {
    let nonce = getrandom::u64().map_err(|_| "geçici dosya adı üretilemedi".to_string())?;
    let temp = path.with_extension(format!("{nonce:016x}.partial"));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temp).map_err(|_| "geçici kasa dosyası açılamadı".to_string())?;
    let written = file.write_all(content).and_then(|_| file.sync_all());
    drop(file);
    let installed = written.and_then(|_| std::fs::hard_link(&temp, path));
    std::fs::remove_file(&temp).ok();
    match installed {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => owner_only(path),
        Err(_) => Err("kasa dosyası yazılamadı".into()),
    }
}

fn owner_only(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(path)
            .map_err(|_| "anahtar yok".to_string())?
            .permissions()
            .mode()
            & 0o777;
        if mode != 0o600 {
            return Err("anahtar izni fazla".to_string());
        }
    }
    #[cfg(not(unix))]
    { let _ = path; }
    Ok(())
}

async fn hash_of(setup: &Setup) -> Result<String, String> {
    let stored: Option<String> = sqlx::query_scalar("select password from app_user where id = 1")
        .fetch_optional(setup.pool().await?)
        .await
        .map_err(|_| "özet okunamadı".to_string())?;
    if let Some(value) = stored {
        return Ok(value);
    }
    std::fs::read_to_string(setup.root.join("password")).map_err(|_| "özet okunamadı".to_string())
}
