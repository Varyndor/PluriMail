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

#[cfg(all(windows, feature = "desktop"))]
fn windows_user_sid() -> Result<String, String> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    let error = "Windows kullanıcı kimliği okunamadı.";
    unsafe {
        let mut handle = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut handle) == 0 {
            return Err(error.into());
        }
        let token = OwnedHandle::from_raw_handle(handle);
        let mut length = 0;
        GetTokenInformation(token.as_raw_handle(), TokenUser, null_mut(), 0, &mut length);
        if (length as usize) < std::mem::size_of::<TOKEN_USER>() {
            return Err(error.into());
        }
        // TokenUser contains a pointer into the suitably aligned output buffer.
        let mut buffer = vec![0usize; (length as usize).div_ceil(std::mem::size_of::<usize>())];
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            buffer.as_mut_ptr().cast(),
            length,
            &mut length,
        ) == 0
        {
            return Err(error.into());
        }
        let mut text = null_mut();
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        if ConvertSidToStringSidW(user.User.Sid, &mut text) == 0 {
            return Err(error.into());
        }
        let length = (0..).take_while(|&index| *text.add(index) != 0).count();
        let sid = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
        LocalFree(text.cast());
        Ok(sid)
    }
}

#[cfg(all(windows, feature = "desktop"))]
pub fn private_windows_directory(path: &Path, allow_existing: bool) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::MetadataExt;
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{
        ERROR_ALREADY_EXISTS, ERROR_SUCCESS, GetLastError, LocalFree,
    };
    use windows_sys::Win32::Security::Authorization::{
        ConvertSecurityDescriptorToStringSecurityDescriptorW,
        ConvertStringSecurityDescriptorToSecurityDescriptorW, GetNamedSecurityInfoW,
        SE_FILE_OBJECT,
    };
    use windows_sys::Win32::Security::{DACL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION, SECURITY_ATTRIBUTES};
    use windows_sys::Win32::Storage::FileSystem::{CreateDirectoryW, FILE_ATTRIBUTE_REPARSE_POINT};

    let sid = windows_user_sid()?;
    // The default owner of a directory created by an elevated token may be Administrators.
    let owner = format!("O:{sid}");
    let user_ace = format!("(A;OICI;FA;;;{sid})");
    let security_info = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
    let name: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let sddl: Vec<_> = format!("{owner}D:P{user_ace}").encode_utf16().chain([0]).collect();
    let mut descriptor = null_mut();
    // The terminated SDDL and path live for both Win32 calls. The returned descriptor belongs to LocalFree.
    let created = unsafe {
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            1,
            &mut descriptor,
            null_mut(),
        ) == 0
        {
            return Err("Profilin erişim kuralları hazırlanamadı.".into());
        }
        let attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        let success = CreateDirectoryW(name.as_ptr(), &attributes) != 0;
        let result = if success {
            ERROR_SUCCESS
        } else {
            GetLastError()
        };
        LocalFree(descriptor);
        result
    };
    if created != ERROR_SUCCESS && !(allow_existing && created == ERROR_ALREADY_EXISTS) {
        return Err("Profil dizini oluşturulamadı.".into());
    }
    let validate = || {
        let metadata = path
            .symlink_metadata()
            .map_err(|_| "Profil dizini okunamadı.")?;
        if !metadata.is_dir() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err("Profil dizini geçersiz.".into());
        }
        // Both Windows APIs return local allocations. Read the terminated string before releasing it.
        let current = unsafe {
            let mut actual = null_mut();
            if GetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                security_info,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
                &mut actual,
            ) != ERROR_SUCCESS
            {
                return Err("Profil dizininin izinleri okunamadı.".into());
            }
            let mut text = null_mut();
            let mut length = 0;
            let converted = ConvertSecurityDescriptorToStringSecurityDescriptorW(
                actual,
                1,
                security_info,
                &mut text,
                &mut length,
            );
            LocalFree(actual);
            if converted == 0 || text.is_null() {
                return Err("Profil dizininin izinleri okunamadı.".into());
            }
            let utf16 = std::slice::from_raw_parts(text, length as usize);
            let current = String::from_utf16_lossy(utf16)
                .trim_end_matches('\0')
                .to_owned();
            LocalFree(text.cast());
            current
    };
        let dacl = current.strip_prefix(&owner).and_then(|rest| {
            rest.strip_prefix("D:PAI").or_else(|| rest.strip_prefix("D:P"))
        });
        match dacl {
            Some("(A;OICI;FA;;;OW)") => Ok(()),
            Some(ace) if ace == user_ace => Ok(()),
            _ => Err("Profil dizininin kullanıcı izinleri geçersiz.".into()),
        }
    };
    let result = validate();
    if result.is_err() && !allow_existing && created == ERROR_SUCCESS {
        let _ = std::fs::remove_dir(path);
    }
    result
}

pub struct Setup {
    url: String,
    root: PathBuf,
    pool: OnceCell<PgPool>,
    unread: Arc<crate::mailbox::UnreadCache>,
    pub(crate) imap_issues: crate::schedule::ImapIssues,
    pub(crate) oauth: Arc<crate::accounts::OAuthRuntime>,
    runtime: Option<AtomicBool>,
}

pub(crate) enum SetupError {
    PasswordMismatch,
    AlreadyInstalled,
    InvalidPassword,
    Busy,
    Internal(String),
}

impl From<String> for SetupError {
    fn from(message: String) -> Self {
        Self::Internal(message)
    }
}

impl SetupError {
    fn message(self) -> String {
        match self {
            Self::PasswordMismatch => "parolalar aynı değil".into(),
            Self::AlreadyInstalled => "kurulum tamamlanmış".into(),
            Self::InvalidPassword => "giriş olmadı".into(),
            Self::Busy => "parola işlemleri yoğun".into(),
            Self::Internal(message) => message,
        }
    }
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

    #[cfg(feature = "desktop")]
    pub async fn close_pool(&self) {
        if let Some(pool) = self.pool.get() {
            let _ = tokio::time::timeout(std::time::Duration::from_secs(5), pool.close()).await;
        }
    }

    pub(crate) async fn mailbox(&self) -> Result<crate::mailbox::Box, String> {
        Ok(crate::mailbox::Box::cached(self.pool().await?.clone(), Arc::clone(&self.unread)))
    }

    pub(crate) fn forget_folder_counts(&self, account: &str) {
        if let Ok(mut cache) = self.unread.lock() { cache.remove(account); }
    }

    pub async fn create(&self, first: &str, second: &str) -> Result<(), String> {
        self.create_checked(first, second).await.map_err(SetupError::message)
    }

    pub(crate) async fn create_checked(&self, first: &str, second: &str) -> Result<(), SetupError> {
        if first != second || first.is_empty() {
            return Err(SetupError::PasswordMismatch);
        }
        if self.has_user().await? {
            return Err(SetupError::AlreadyInstalled);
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
                .map(|hash| hash.to_string()).map_err(|_| SetupError::Internal("özet yazılamadı".into()))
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
        if inserted.rows_affected() == 0 { return Err(SetupError::AlreadyInstalled); }
        let key_path = self.root.join("key");
        if !key_path.exists() {
            let accounts: bool = sqlx::query_scalar("select exists (select 1 from account)")
                .fetch_one(&mut *tx).await.map_err(|_| "hesaplar doğrulanamadı".to_string())?;
            if accounts || self.root.join("db.vault").exists() {
                return Err(SetupError::Internal("mevcut kasa anahtarı yok".into()));
            }
            std::fs::create_dir_all(&self.root).map_err(|_| "dizin açılamadı".to_string())?;
            let mut key = [0u8; 32];
            getrandom::fill(&mut key).map_err(|_| "anahtar üretilemedi".to_string())?;
            write_secret_once(&key_path, &key)?;
        }
        Self::key(&self.root)?;
        tx.commit().await.map_err(|_| SetupError::Internal("kurulum tamamlanamadı".into()))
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
        self.unlock_checked(password).await.map_err(SetupError::message)
    }

    pub(crate) async fn unlock_checked(&self, password: &str) -> Result<(), SetupError> {
        Self::key(&self.root)?;
        let stored = hash_of(self).await?;
        let password = password.to_owned();
        password_work(move || {
            let parsed = PasswordHash::new(stored.trim()).map_err(|_| "özet okunamadı".to_string())?;
            Argon2::default().verify_password(password.as_bytes(), &parsed)
                .map_err(|error| match error {
                    argon2::password_hash::Error::Password => SetupError::InvalidPassword,
                    _ => SetupError::Internal("giriş olmadı".into()),
                })
        }).await
    }

    pub async fn db_secret(&self) -> Result<String, String> {
        Self::read_db_secret(&self.root)
    }

    pub fn read_db_secret(root: &Path) -> Result<String, String> {
        let path = root.join("db.vault");
        owner_only(&path)?;
        let stored = std::fs::read_to_string(path).map_err(|_| "kasa yok".to_string())?;
        crate::vault::Vault::new(&Self::key(root)?).open(stored.trim())
    }

    #[cfg(feature = "desktop")]
    pub fn prepare_desktop_vault(root: &Path, password: &str) -> Result<(), String> {
        std::fs::create_dir(root).map_err(|_| "Kasa dizini oluşturulamadı.")?;
        let mut key = [0u8; 32];
        getrandom::fill(&mut key).map_err(|_| "Kasa anahtarı üretilemedi.")?;
        write_secret_once(&root.join("key"), &key)?;
        let encrypted = crate::vault::Vault::new(&key).seal(password)?;
        write_secret_once(&root.join("db.vault"), encrypted.as_bytes())
    }

    #[cfg(feature = "desktop")]
    pub fn reseal_desktop_vault(root: &Path, password: &str) -> Result<(), String> {
        let sealed = crate::vault::Vault::new(&Self::key(root)?).seal(password)?;
        let mut file = tempfile::NamedTempFile::new_in(root).map_err(|_| "Hedef veritabanı kasası açılamadı.")?;
        file.write_all(sealed.as_bytes()).and_then(|_| file.as_file().sync_all())
            .map_err(|_| "Hedef veritabanı kasası yazılamadı.")?;
        file.persist(root.join("db.vault")).map_err(|_| "Hedef veritabanı kasası değiştirilemedi.")?;
        Ok(())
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

async fn password_work<T: Send + 'static>(work: impl FnOnce() -> Result<T, SetupError> + Send + 'static) -> Result<T, SetupError> {
    let permit = PASSWORD_WORK.get_or_init(|| Semaphore::new(2)).try_acquire()
        .map_err(|_| SetupError::Busy)?;
    tokio::task::spawn_blocking(move || { let _permit = permit; work() })
        .await.map_err(|_| SetupError::Internal("parola işlemi tamamlanamadı".into()))?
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
