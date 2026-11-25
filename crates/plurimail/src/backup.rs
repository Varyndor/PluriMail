// Bu dosyaya uygulanan AGPL-3.0 ek koşulları depo kökündeki NOTICE.md dosyasındadır.

use std::fs;
use std::io::{Seek, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use crate::setup::Setup;

pub(crate) async fn protect_files(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>) -> Result<(), String> {
    sqlx::query("select pg_advisory_xact_lock_shared(904219)").execute(&mut **tx).await
        .map(|_| ()).map_err(|_| "yedek kilidi alınamadı".into())
}

pub(crate) async fn lock_files(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>) -> Result<(), String> {
    sqlx::query("select pg_advisory_xact_lock(904219)").execute(&mut **tx).await
        .map(|_| ()).map_err(|_| "yedek kilidi alınamadı".into())
}

pub async fn database(setup: &Setup, root: &Path) -> Result<PathBuf, String> {
    let mut tx = setup.pool().await?.begin().await.map_err(|_| "yedek başlatılamadı".to_string())?;
    lock_files(&mut tx).await?;
    let queued: Vec<(String, String, String)> = sqlx::query_as("select id, path, status from outbound")
        .fetch_all(&mut *tx).await.map_err(|_| "yedek için kuyruk okunamadı".to_string())?;
    if setup.root().join("db.pass").is_file() { return Err("veritabanı kasası henüz tamamlanmadı".into()); }
    let mut dump = database_command("pg_dump", setup.url())?;
    let source = setup.root().to_path_buf();
    let root = root.to_path_buf();
    let backup = tokio::task::spawn_blocking(move || -> Result<PathBuf, String> {
        fs::create_dir_all(&root).map_err(|_| "yedek dizini açılamadı".to_string())?;
        let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| "yedek zamanı alınamadı".to_string())?.as_secs();
        let nonce = getrandom::u64().map_err(|_| "yedek adı üretilemedi".to_string())?;
        let name = format!("db-{time}-{nonce:016x}");
        let partial = root.join(format!(".{name}.partial"));
        private_dir(&partial)?;
        let result = (|| -> Result<PathBuf, String> {
            let path = partial.join("postgres.dump");
            run_database(&mut dump.arg("--format=custom").arg("--no-owner").arg("--no-privileges").arg("--file").arg(&path))?;
            let outbox = partial.join("outbox");
            private_dir(&outbox)?;
            for (id, original, status) in queued {
                if !valid_queue_id(&id) { return Err("yedek kuyruk adı geçersiz".into()); }
                let original = Path::new(&original);
                if original != source.join("outbox").join(&id) { return Err("yedek kuyruk yolu geçersiz".into()); }
                if !original.is_file() && matches!(status.as_str(), "hazirlaniyor" | "hata") { continue; }
                copy_file(original, &outbox.join(id))?;
            }
            copy_file(&source.join("key"), &partial.join("key"))?;
            copy_optional_settings(&source, &partial)?;
            if source.join("mail").is_dir() { copy_tree(&source.join("mail"), &partial.join("mail"))?; }
            fs::write(partial.join("tam"), "PluriMail 1\n").map_err(|_| "yedek tamamlanamadı".to_string())?;
            let final_path = root.join(name);
            fs::rename(&partial, &final_path).map_err(|_| "yedek yerine alınamadı".to_string())?;
            Ok(final_path)
        })();
        if result.is_err() { fs::remove_dir_all(&partial).ok(); }
        result
    }).await.map_err(|_| "yedek işlemi tamamlanamadı".to_string())??;
    tx.commit().await.map_err(|_| "yedek kilidi kapatılamadı".to_string())?;
    Ok(backup)
}

pub async fn restore_database(setup: &Setup, backup: &Path) -> Result<(), String> {
    if fs::read_to_string(backup.join("tam")).as_deref().ok() != Some("PluriMail 1\n") {
        return Err("tamamlanmış PluriMail yedeği yok".into());
    }
    if fs::metadata(backup.join("key")).map(|item| item.len()).ok() != Some(32) {
        return Err("yedek anahtarı geçersiz".into());
    }
    let mut guard = setup.pool().await?.begin().await.map_err(|_| "geri dönüş kilidi alınamadı")?;
    lock_files(&mut guard).await?;
    if !empty_database(&mut guard).await? { return Err("geri dönüş için boş veritabanı gerekli".into()); }
    let schema: String = sqlx::query_scalar("select current_schema()::text").fetch_one(&mut *guard).await
        .map_err(|_| "hedef şema okunamadı")?;
    let root = std::path::absolute(setup.root()).map_err(|_| "hedef veri dizini geçersiz")?;
    let existed = empty_data_dir(&root)?;
    let spool = format!("{}/", setup.root().join("outbox").to_string_lossy().replace('\\', "/"));
    let mut restore = database_command("pg_restore", setup.url())?;
    let mut psql = database_command("psql", setup.url())?;
    let backup = backup.to_path_buf();
    let destination = root.clone();
    let (stage, result) = tokio::task::spawn_blocking(move || -> Result<_, String> {
        let parent = destination.parent().ok_or("hedef veri dizini geçersiz")?;
        fs::create_dir_all(parent).map_err(|_| "hedef dizinin üst yolu açılamadı")?;
        let stage = tempfile::Builder::new().prefix(".plurimail-geri-").tempdir_in(parent)
            .map_err(|_| "geçici geri dönüş dizini açılamadı")?;
        let data = stage.path().join("veri");
        private_dir(&data)?;
        copy_file(&backup.join("key"), &data.join("key"))?;
        copy_optional_settings(&backup, &data)?;
        copy_tree(&backup.join("outbox"), &data.join("outbox"))?;
        if backup.join("mail").is_dir() { copy_tree(&backup.join("mail"), &data.join("mail"))?; }

        // Prepare the complete SQL stream before psql can commit any of it.
        let mut script = tempfile::tempfile_in(stage.path()).map_err(|_| "geçici şema dosyası açılamadı")?;
        let output = script.try_clone().map_err(|_| "geçici şema dosyası açılamadı")?;
        run_database(restore.args(["--no-owner", "--no-privileges", "--file=-"])
            .arg(backup.join("postgres.dump")).stdout(Stdio::from(output)))?;
        script.seek(std::io::SeekFrom::End(0)).and_then(|_| {
            writeln!(script, "\nupdate :\"plurimail_schema\".outbound set path = :'plurimail_outbox' || id;")
        }).and_then(|_| script.rewind()).map_err(|_| "kuyruk yolu geri dönüşe eklenemedi")?;

        if empty_data_dir(&destination)? {
            fs::remove_dir(&destination).map_err(|_| "boş hedef dizin hazırlanamadı")?;
        }
        if fs::rename(&data, &destination).is_err() {
            if existed { let _ = private_dir(&destination); }
            return Err("geri dönüş dosyaları hedefe alınamadı".into());
        }
        let result = run_database(psql.args(["--no-psqlrc", "--single-transaction", "--set=ON_ERROR_STOP=1", "--file=-"])
            .arg(format!("--set=plurimail_schema={schema}"))
            .arg(format!("--set=plurimail_outbox={spool}")).stdin(Stdio::from(script)));
        Ok((stage, result))
    }).await.map_err(|_| "geri dönüş tamamlanamadı".to_string())??;

    if let Err(error) = result {
        if empty_database(&mut guard).await != Ok(true) {
            return Err(format!("{error}. Veritabanı boş doğrulanamadı. Geri dönüş dosyaları hedefte tutuldu."));
        }
        fs::rename(&root, stage.path().join("veri"))
            .map_err(|_| format!("{error}. Geri dönüş dosyaları hedeften alınamadı."))?;
        if existed { private_dir(&root)?; }
        return Err(error);
    }
    guard.commit().await.map_err(|_| "geri dönüş kilidi kapatılamadı".into())
}

async fn empty_database(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>) -> Result<bool, String> {
    sqlx::query_scalar("select not exists (select 1 from pg_tables where schemaname = current_schema())")
        .fetch_one(&mut **tx).await.map_err(|_| "hedef veritabanı okunamadı".into())
}

fn empty_data_dir(root: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(root) {
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {
            if fs::read_dir(root).map_err(|_| "hedef dizin okunamadı")?.next().is_none() { Ok(true) }
            else { Err("geri dönüş için boş veri dizini gerekli".into()) }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        _ => Err("geri dönüş için boş veri dizini gerekli".into()),
    }
}

fn copy_optional_settings(from: &Path, to: &Path) -> Result<(), String> {
    for name in ["db.vault", "oauth.toml"] {
        let path = from.join(name);
        match fs::metadata(&path) {
            Ok(_) => copy_file(&path, &to.join(name))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err("yedeklenecek kasa veya sağlayıcı ayarı okunamadı".into()),
        }
    }
    Ok(())
}

fn valid_queue_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn private_dir(path: &Path) -> Result<(), String> {
    let builder = fs::DirBuilder::new();
    #[cfg(unix)]
    let builder = {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = builder;
        builder.mode(0o700);
        builder
    };
    builder.create(path).map_err(|_| "yedek dizini açılamadı".into())
}

fn copy_file(from: &Path, to: &Path) -> Result<(), String> {
    let mut input = fs::File::open(from).map_err(|_| "yedeklenecek dosya açılamadı".to_string())?;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut output = options.open(to).map_err(|_| "yedek dosyası açılamadı".to_string())?;
    std::io::copy(&mut input, &mut output).and_then(|_| output.flush()).and_then(|_| output.sync_all())
        .map_err(|_| "yedek dosyası tamamlanamadı".into())
}

fn database_command(program: &str, database_url: &str) -> Result<std::process::Command, String> {
    let url = url::Url::parse(database_url).map_err(|_| "yedek veritabanı adresi okunamadı".to_string())?;
    let options: sqlx::postgres::PgConnectOptions = database_url.parse()
        .map_err(|_| "yedek veritabanı adresi okunamadı".to_string())?;
    let tool = std::env::var_os("PLURIMAIL_PG_BIN").map(|dir| PathBuf::from(dir).join(format!("{program}{}", std::env::consts::EXE_SUFFIX)))
        .unwrap_or_else(|| PathBuf::from(program));
    let mut command = std::process::Command::new(tool);
    command.arg("--no-password").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    command.env("PGHOST", options.get_host()).env("PGPORT", options.get_port().to_string())
        .env("PGUSER", options.get_username()).env("PGDATABASE", options.get_database().unwrap_or(options.get_username()));
    if let Some(password) = url.password() {
        let password = percent_encoding::percent_decode_str(password).decode_utf8()
            .map_err(|_| "yedek veritabanı parolası okunamadı".to_string())?;
        command.env("PGPASSWORD", password.as_ref());
    }
    Ok(command)
}

fn run_database(command: &mut std::process::Command) -> Result<(), String> {
    let status = command.status()
        .map_err(|_| "PostgreSQL yedek aracı açılamadı".to_string())?;
    if status.success() { Ok(()) } else { Err(format!("PostgreSQL yedek aracı başarısız oldu ({status})")) }
}

pub struct Backup {
    root: PathBuf,
}

impl Backup {
    pub fn open(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
        }
    }

    pub fn save_ready(&self, name: &str, meta: Option<&str>, mail: Option<&str>) -> Result<bool, String> {
        let (Some(meta), Some(mail)) = (meta, mail) else { return Ok(false) };
        self.save(name, meta, mail)?;
        Ok(true)
    }

    pub fn due(&self, day: &str) -> bool {
        self.list().ok().is_none_or(|names| !names.iter().any(|name| name.starts_with(day)))
    }

    pub fn copy_day(&self, day: &str, meta: &Path, mail: &Path) -> Result<bool, String> {
        if !self.due(day) { return Ok(false); }
        if !(meta.is_file() && mail.is_dir()) { return Ok(false); }
        let dir = self.root.join(day);
        fs::create_dir_all(&dir).map_err(|_| "yedek açılamadı".to_string())?;
        fs::copy(meta, dir.join("meta")).map_err(|_| "künye yazılamadı".to_string())?;
        copy_tree(mail, &dir.join("mail"))?;
        fs::write(dir.join("tam"), "tam").map_err(|_| "tamam yazılamadı".to_string())?;
        self.trim()?;
        Ok(true)
    }

    pub fn save(&self, name: &str, meta: &str, mail: &str) -> Result<(), String> {
        let dir = self.root.join(name);
        fs::create_dir_all(&dir).map_err(|_| "yedek açılamadı".to_string())?;
        fs::write(dir.join("meta"), meta).map_err(|_| "künye yazılamadı".to_string())?;
        fs::write(dir.join("mail"), mail).map_err(|_| "mektup yazılamadı".to_string())?;
        fs::write(dir.join("tam"), "tam").map_err(|_| "tamam yazılamadı".to_string())?;
        self.trim()?;
        Ok(())
    }

    pub fn list(&self) -> Result<Vec<String>, String> {
        let mut names = Vec::new();
        if !self.root.is_dir() {
            return Ok(names);
        }
        for entry in fs::read_dir(&self.root).map_err(|_| "yedek okunamadı".to_string())? {
            let path = entry.map_err(|_| "yedek okunamadı".to_string())?.path();
            if path.is_dir() && path.join("tam").is_file() && path.join("mail").exists() && path.join("meta").is_file() {
                if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
                    names.push(name.to_string());
                }
            }
        }
        names.sort();
        Ok(names)
    }

    pub fn restore(&self, name: &str, live: &Path, running: bool) -> Result<(), String> {
        if running {
            return Err("servis ayakta".to_string());
        }
        let dir = self.root.join(name);
        if !(dir.join("tam").is_file() && dir.join("mail").exists() && dir.join("meta").is_file()) {
            return Err("yedek eksik".to_string());
        }
        fs::create_dir_all(live).map_err(|_| "dönüş açılamadı".to_string())?;
        fs::copy(dir.join("meta"), live.join("meta")).map_err(|_| "künye dönmedi".to_string())?;
        let mail = dir.join("mail");
        if mail.is_dir() {
            copy_tree(&mail, &live.join("mail"))?;
        } else {
            fs::copy(&mail, live.join("mail")).map_err(|_| "mektup dönmedi".to_string())?;
        }
        Ok(())
    }

    fn trim(&self) -> Result<(), String> {
        let mut names = self.list()?;
        while names.len() > 7 {
            let oldest = names.remove(0);
            fs::remove_dir_all(self.root.join(oldest)).map_err(|_| "eski yedek silinemedi".to_string())?;
        }
        Ok(())
    }
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|_| "mektup yazılamadı".to_string())?;
    for entry in fs::read_dir(from).map_err(|_| "mektup yazılamadı".to_string())? {
        let path = entry.map_err(|_| "mektup yazılamadı".to_string())?.path();
        let name = path.file_name().ok_or("ad yok")?;
        if path.is_dir() {
            copy_tree(&path, &to.join(name))?;
        } else {
            fs::copy(&path, to.join(name)).map_err(|_| "mektup yazılamadı".to_string())?;
        }
    }
    Ok(())
}
