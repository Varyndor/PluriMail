use std::io::Write;
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use plurimail::setup::Setup;
use sqlx::{Connection, PgConnection};
use tokio::process::{Child, Command};
use tokio::time::{Instant, sleep, timeout};

use super::profil::Profil;

const DATABASE: &str = "plurimail";
const ADMIN: &str = "plurimail_yonetim";
const USER: &str = "plurimail_uygulama";
const PG_MAJOR: u32 = 17;
const SCHEMA: i64 = plurimail::schema::VERSION;

pub enum StartupError {
    Maintenance(String),
    Failed(String),
}

impl From<String> for StartupError {
    fn from(message: String) -> Self {
        Self::Failed(message)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Release {
    postgres: u32,
    schema: i64,
}

impl Release {
    fn read(profile: &Path) -> Result<Option<Self>, String> {
        let text = match std::fs::read_to_string(profile.join("surum")) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err("Profil sürüm kaydı okunamadı.".into()),
        };
        let (postgres, schema) = text
            .trim()
            .split_once(' ')
            .ok_or("Profil sürüm kaydı geçersiz.")?;
        let postgres = postgres
            .parse::<u32>()
            .map_err(|_| "Profil PostgreSQL sürümü geçersiz.")?;
        let schema = schema
            .parse::<i64>()
            .map_err(|_| "Profil şema sürümü geçersiz.")?;
        if postgres < 100000 || schema <= 0 {
            return Err("Profil sürüm kaydı geçersiz.".into());
        }
        Ok(Some(Self { postgres, schema }))
    }

    fn save(self, profile: &Path) -> Result<(), String> {
        let mut file = tempfile::NamedTempFile::new_in(profile)
            .map_err(|_| "Profil sürüm kaydı hazırlanamadı.")?;
        writeln!(file, "{} {}", self.postgres, self.schema)
            .and_then(|_| file.as_file().sync_all())
            .map_err(|_| "Profil sürüm kaydı yazılamadı.")?;
        file.persist(profile.join("surum"))
            .map_err(|_| "Profil sürüm kaydı değiştirilemedi.")?;
        Ok(())
    }

    fn current(postgres: u32) -> Self {
        Self {
            postgres,
            schema: SCHEMA,
        }
    }

    pub fn label(self) -> String {
        format!(
            "PostgreSQL {}.{}, PluriMail şema {}",
            self.postgres / 10000,
            self.postgres % 10000,
            self.schema
        )
    }
}

pub struct Postgres {
    bin: PathBuf,
    cluster: PathBuf,
    child: Child,
    port: u16,
    #[cfg(windows)]
    _job: std::os::windows::io::OwnedHandle,
}

pub async fn open(
    root: &Path,
    profile: &Path,
    bin: &Path,
) -> Result<(Postgres, String, PathBuf), StartupError> {
    // Windows PostgreSQL's subprocess lookup cannot open the verbatim drive paths returned by Tauri.
    #[cfg(windows)]
    let bin = dunce::simplified(bin);
    let runtime = check_tools(bin).await?;
    if !profile.exists() {
        prepare(root, bin, profile).await?;
    }
    let recorded = check_profile_version(profile, runtime)?;
    let current = Release::current(runtime);
    if let Some(old) = recorded.filter(|release| *release != current) {
        return Err(needs_maintenance(old, current));
    }
    let (mut server, url, data) = open_cluster(profile, bin).await?;
    let result = async {
        let (schema, trgm) = database_state(&url).await?;
        let actual = schema.ok_or_else(|| "Profil şema sürümü okunamadı.".to_string())?;
        if actual > SCHEMA {
            return Err(StartupError::Failed(
                "Bu profil daha yeni bir PluriMail sürümü gerektiriyor.".into(),
            ));
        }
        if let Some(record) = recorded
            && record.schema != actual
        {
            return Err(StartupError::Failed(
                "Profil şeması kayıtlı sürümle eşleşmiyor.".into(),
            ));
        }
        if actual < SCHEMA {
            return Err(needs_maintenance(
                Release {
                    postgres: runtime,
                    schema: actual,
                },
                current,
            ));
        }
        if !trgm {
            return Err(StartupError::Failed(
                "Profilin pg_trgm uzantısı doğrulanamadı.".into(),
            ));
        }
        if recorded.is_none() {
            current.save(profile)?;
        }
        Ok(())
    }
    .await;
    if let Err(error) = result {
        let _ = server.shutdown().await;
        return Err(error);
    }
    Ok((server, url, data))
}

fn needs_maintenance(old: Release, current: Release) -> StartupError {
    StartupError::Maintenance(format!(
        "Profil güncellemesi gerekli. Kayıtlı sürüm {}. Bu paket {} kullanıyor. Dosya menüsünden Profili güncelle’yi seçin.",
        old.label(),
        current.label()
    ))
}

fn check_profile_version(profile: &Path, runtime: u32) -> Result<Option<Release>, String> {
    let cluster = profile.join("pg");
    let major = std::fs::read_to_string(cluster.join("PG_VERSION"))
        .map_err(|_| "Profilin PostgreSQL ana sürümü okunamadı.")?;
    let major = major
        .trim()
        .parse::<u32>()
        .map_err(|_| "Profilin PostgreSQL ana sürümü geçersiz.")?;
    if major != runtime / 10000 {
        return Err(format!(
            "Profil PostgreSQL {major} kullanıyor. Bu ana sürümü açabilen PluriMail sürümünde yedek alın, sonra bu pakette yedekten geri yükleyin."
        ));
    }
    let release = Release::read(profile)?;
    if let Some(saved) = release {
        if saved.postgres / 10000 != major {
            return Err("Profilin PostgreSQL sürüm kaydı kümeyle eşleşmiyor.".into());
        }
        if saved.postgres > runtime || saved.schema > SCHEMA {
            return Err(format!(
                "Profil {} gerektiriyor. Bu paketle açmak için uyumlu bir önceki profili seçin.",
                saved.label()
            ));
        }
    }
    Ok(release)
}

async fn open_cluster(profile: &Path, bin: &Path) -> Result<(Postgres, String, PathBuf), String> {
    let data = profile.join("veri");
    let secret = Setup::read_db_secret(&data)
        .map_err(|_| "Profilin kasası okunamadı. Geri yükleme gerekiyor.")?;
    let cluster = profile.join("pg");
    let server = Postgres::start(bin, &cluster).await?;
    let url = server.url(USER, &secret, DATABASE);
    Ok((server, url, data))
}

pub async fn upgrade(profile: &Profil, bin: &Path) -> Result<(tempfile::TempDir, PathBuf), String> {
    #[cfg(windows)]
    let bin = dunce::simplified(bin);
    let runtime = check_tools(bin).await?;
    let path = profile.active_directory()?;
    let recorded = check_profile_version(&path, runtime)?;
    let (mut server, url, data) = open_cluster(&path, bin).await?;
    let setup = Setup::open(&url, &data);
    let result = async {
        let old = verified_source_release(&url, recorded, runtime).await?;
        if old == Release::current(runtime) {
            return Err("Profil zaten güncel.".into());
        }
        let root = profile.maintenance_backups()?;
        let backup = plurimail::backup::database_with_tools(&setup, &root, bin).await?;
        Ok::<_, String>((backup, old))
    }
    .await;
    setup.close_pool().await;
    let stopped = server.shutdown().await;
    let (backup, old) = result?;
    stopped?;
    let candidate = restore(&profile.root, bin, &backup)
        .await
        .map_err(|error| format!("{error}\n\nBakım yedeği korundu.\n{}", backup.display()))?;
    if recorded.is_none() {
        old.save(&path)?;
    }
    Ok((candidate, backup))
}

pub async fn inspect_previous(path: &Path, bin: &Path) -> Result<(Release, bool), String> {
    #[cfg(windows)]
    let bin = dunce::simplified(bin);
    let runtime = check_tools(bin).await?;
    let recorded = check_profile_version(path, runtime)?;
    let (mut server, url, data) = open_cluster(path, bin).await?;
    let setup = Setup::open(&url, &data);
    let result = async {
        let release = verified_source_release(&url, recorded, runtime).await?;
        if release.schema == SCHEMA {
            plurimail::backup::validate_restored_data(&setup).await?;
        }
        Ok::<_, String>(release)
    }
    .await;
    setup.close_pool().await;
    let stopped = server.shutdown().await;
    let release = result?;
    stopped?;
    Ok((release, release == Release::current(runtime)))
}

async fn verified_source_release(
    url: &str,
    recorded: Option<Release>,
    runtime: u32,
) -> Result<Release, String> {
    let (schema, trgm) = database_state(url).await?;
    let schema = schema
        .filter(|number| *number > 0 && *number <= SCHEMA)
        .ok_or("Profil şema sürümü bu paketle uyumlu değil.")?;
    if recorded.is_some_and(|release| release.schema != schema) || !trgm {
        return Err("Profilin şeması veya pg_trgm uzantısı doğrulanamadı.".into());
    }
    Ok(Release {
        postgres: recorded.map_or(runtime, |release| release.postgres),
        schema,
    })
}

async fn database_state(url: &str) -> Result<(Option<i64>, bool), String> {
    let mut connection = connect(url).await?;
    sqlx::query_as("select (select max(version) from schema_version), exists (select 1 from pg_extension where extname = 'pg_trgm')")
        .fetch_one(&mut connection).await.map_err(|_| "Profil şeması okunamadı.".into())
}

async fn validate_database(url: &str) -> Result<(), String> {
    if database_state(url).await? != (Some(plurimail::schema::VERSION), true) {
        return Err("Profil şemasının bakım işlemi gerekiyor.".into());
    }
    Ok(())
}

pub async fn restore(root: &Path, bin: &Path, backup: &Path) -> Result<tempfile::TempDir, String> {
    #[cfg(windows)]
    let bin = dunce::simplified(bin);
    let runtime = check_tools(bin).await?;
    let stage = new_profile(root)?;
    let data = stage.path().join("veri");
    let (mut server, password) = create_empty(stage.path(), bin).await?;
    let url = server.url(USER, &password, DATABASE);
    let setup = Setup::open(&url, &data);
    let result = async {
        plurimail::backup::restore_database_with_tools(&setup, backup, bin).await?;
        let Some(version) = database_state(&url).await?.0 else {
            return Err("Yedeğin şema sürümü okunamadı.".into());
        };
        if version > plurimail::schema::VERSION {
            return Err("Yedek daha yeni bir PluriMail sürümü gerektiriyor.".into());
        }
        if version < plurimail::schema::VERSION {
            plurimail::schema::migrate(&url).await?;
        }
        validate_database(&url).await?;
        plurimail::backup::validate_restored_data(&setup).await?;
        Setup::reseal_desktop_vault(&data, &password)?;
        let sealed =
            Setup::read_db_secret(&data).map_err(|_| "Hedef veritabanı kasası doğrulanamadı.")?;
        connect(&server.url(USER, &sealed, DATABASE)).await?;
        Ok::<(), String>(())
    }
    .await;
    setup.close_pool().await;
    let stopped = server.shutdown().await;
    result?;
    stopped?;
    Release::current(runtime).save(stage.path())?;
    Ok(stage)
}

fn new_profile(root: &Path) -> Result<tempfile::TempDir, String> {
    tempfile::Builder::new()
        .prefix("profil-")
        .rand_bytes(6)
        .tempdir_in(root)
        .map_err(|_| "Profil için geçici dizin açılamadı.".into())
}

async fn prepare(root: &Path, bin: &Path, profile: &Path) -> Result<(), String> {
    let stage = new_profile(root)?;
    let data = stage.path().join("veri");
    let (mut server, password) = create_empty(stage.path(), bin).await?;
    let url = server.url(USER, &password, DATABASE);
    let result = async {
        Setup::prepare_desktop_vault(&data, &password)?;
        plurimail::schema::migrate(&url).await?;
        validate_database(&url).await
    }
    .await;
    let shutdown = server.shutdown().await;
    result?;
    shutdown?;
    std::fs::rename(stage.path(), profile)
        .map_err(|_| "Hazırlanan profil etkinleştirilemedi.".into())
}

async fn create_empty(root: &Path, bin: &Path) -> Result<(Postgres, String), String> {
    let cluster = root.join("pg");
    let admin_password = password()?;
    let app_password = password()?;
    let mut password_file =
        tempfile::NamedTempFile::new_in(root).map_err(|_| "Veritabanı kurulumu hazırlanamadı.")?;
    writeln!(password_file, "{admin_password}")
        .and_then(|_| password_file.flush())
        .map_err(|_| "Veritabanı kurulumu hazırlanamadı.")?;
    let status = timeout(
        Duration::from_secs(60),
        command(bin, "initdb")
            .arg("-D")
            .arg(&cluster)
            .args([
                "--locale=C",
                "--locale-provider=icu",
                "--icu-locale=tr-TR",
                "--encoding=UTF8",
                "--auth=scram-sha-256",
                "--username",
                ADMIN,
                "--pwfile",
            ])
            .arg(password_file.path())
            .status(),
    )
    .await;
    password_file
        .close()
        .map_err(|_| "Geçici kurulum dosyası kaldırılamadı.")?;
    if !matches!(status, Ok(Ok(exit)) if exit.success()) {
        return Err("Yerel PostgreSQL kümesi oluşturulamadı.".into());
    }
    let mut server = Postgres::start(bin, &cluster).await?;
    let result = async {
        let mut admin = connect(&server.url(ADMIN, &admin_password, "postgres")).await?;
        // The generated password consists exclusively of hexadecimal digits.
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "create role {USER} login password '{app_password}'"
        )))
        .execute(&mut admin)
        .await
        .map_err(|_| "Veritabanı rolü oluşturulamadı.")?;
        sqlx::query("create database plurimail owner plurimail_uygulama")
            .execute(&mut admin)
            .await
            .map_err(|_| "Yerel veritabanı oluşturulamadı.")?;
        admin
            .close()
            .await
            .map_err(|_| "Kurulum bağlantısı kapatılamadı.")?;
        Ok::<(), String>(())
    }
    .await;
    if let Err(error) = result {
        let _ = server.shutdown().await;
        return Err(error);
    }
    Ok((server, app_password))
}

impl Postgres {
    async fn start(bin: &Path, cluster: &Path) -> Result<Self, String> {
        for _ in 0..3 {
            let reserved = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
                .map_err(|_| "Veritabanı kapısı ayrılamadı.")?;
            let port = reserved
                .local_addr()
                .map_err(|_| "Veritabanı kapısı okunamadı.")?
                .port();
            let mut postgres = command(bin, "postgres");
            postgres.arg("-D").arg(cluster).args([
                "-h",
                "127.0.0.1",
                "-p",
                &port.to_string(),
                "-c",
                "unix_socket_directories=",
            ]);
            #[cfg(target_os = "linux")]
            {
                use rustix::process::{Signal, getpid, getppid, set_parent_process_death_signal};
                let parent = getpid();
                // Only process syscalls run after fork, before PostgreSQL is executed.
                unsafe {
                    postgres.pre_exec(move || {
                        set_parent_process_death_signal(Some(Signal::INT))?;
                        if getppid() != Some(parent) {
                            return Err(std::io::Error::from(std::io::ErrorKind::Interrupted));
                        }
                        Ok(())
                    });
                }
            }
            drop(reserved);
            let child = postgres
                .spawn()
                .map_err(|_| "Yerel PostgreSQL başlatılamadı.")?;
            #[cfg(windows)]
            let job = own_process(&child)?;
            let mut server = Self {
                bin: bin.into(),
                cluster: cluster.into(),
                child,
                port,
                #[cfg(windows)]
                _job: job,
            };
            let deadline = Instant::now() + Duration::from_secs(15);
            while Instant::now() < deadline {
                if server
                    .child
                    .try_wait()
                    .map_err(|_| "Veritabanı süreci okunamadı.")?
                    .is_some()
                {
                    break;
                }
                if server.pid_file(true) {
                    return Ok(server);
                }
                sleep(Duration::from_millis(100)).await;
            }
            let _ = server.shutdown().await;
        }
        Err("Yerel PostgreSQL açılamadı. Profilin kullanımda olup olmadığını kontrol edin.".into())
    }

    fn pid_file(&self, ready: bool) -> bool {
        let Some(pid) = self.child.id() else {
            return false;
        };
        let Ok(text) = std::fs::read(self.cluster.join("postmaster.pid")) else {
            return false;
        };
        // Windows PostgreSQL can write the data directory in its local code page.
        let text = String::from_utf8_lossy(&text);
        let mut lines = text.lines();
        lines
            .next()
            .and_then(|line| line.trim().parse::<u32>().ok())
            == Some(pid)
            && lines
                .nth(2)
                .and_then(|line| line.trim().parse::<u16>().ok())
                == Some(self.port)
            && (!ready || lines.nth(3).is_some_and(|line| line.trim() == "ready"))
    }

    fn url(&self, user: &str, password: &str, db: &str) -> String {
        format!("postgres://{user}:{password}@127.0.0.1:{}/{db}", self.port)
    }

    pub async fn shutdown(&mut self) -> Result<(), String> {
        if self
            .child
            .try_wait()
            .map_err(|_| "Veritabanı süreci okunamadı.")?
            .is_some()
        {
            return Ok(());
        }
        if self.pid_file(false) {
            let status = timeout(
                Duration::from_secs(12),
                command(&self.bin, "pg_ctl")
                    .arg("stop")
                    .arg("-D")
                    .arg(&self.cluster)
                    .args(["-m", "fast", "-w", "-t", "10"])
                    .status(),
            )
            .await;
            if matches!(status, Ok(Ok(exit)) if exit.success())
                && matches!(timeout(Duration::from_secs(2), self.child.wait()).await, Ok(Ok(exit)) if exit.success())
            {
                return Ok(());
            }
        }
        let _ = self.child.kill().await;
        Err("Yerel PostgreSQL kontrollü biçimde kapatılamadı.".into())
    }
}

async fn connect(url: &str) -> Result<PgConnection, String> {
    timeout(Duration::from_secs(5), PgConnection::connect(url))
        .await
        .map_err(|_| "Yerel veritabanı bağlantısı zamanında kurulamadı.".to_string())?
        .map_err(|_| "Yerel veritabanına bağlanılamadı.".to_string())
}

async fn check_tools(bin: &Path) -> Result<u32, String> {
    if !bin.is_absolute() {
        return Err("PostgreSQL araç dizini mutlak bir yol olmalı.".into());
    }
    for name in [
        "initdb",
        "postgres",
        "pg_ctl",
        "pg_dump",
        "pg_restore",
        "psql",
    ] {
        let path = bin.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        if !path.is_file() {
            return Err(format!(
                "Paket içindeki PostgreSQL aracı bulunamadı ({name})."
            ));
        }
    }
    let output = timeout(
        Duration::from_secs(5),
        command(bin, "postgres")
            .arg("--version")
            .stdout(Stdio::piped())
            .output(),
    )
    .await;
    let release = match output {
        Ok(Ok(result)) if result.status.success() => {
            postgres_version(&String::from_utf8_lossy(&result.stdout))
        }
        _ => None,
    };
    release
        .filter(|version| *version / 10000 == PG_MAJOR)
        .ok_or_else(|| format!("Paket içindeki PostgreSQL {PG_MAJOR} sürümü doğrulanamadı."))
}

fn postgres_version(text: &str) -> Option<u32> {
    let (_, version) = text.split_once("(PostgreSQL) ")?;
    let (major, minor) = version.split_whitespace().next()?.split_once('.')?;
    let major = major.parse::<u32>().ok()?;
    let minor = minor.parse::<u32>().ok()?;
    (minor < 10000).then_some(major.checked_mul(10000)?.checked_add(minor)?)
}

fn command(bin: &Path, name: &str) -> Command {
    let mut command = Command::new(bin.join(format!("{name}{}", std::env::consts::EXE_SUFFIX)));
    command
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    command
}

fn password() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| "Veritabanı parolası üretilemedi.")?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

#[cfg(windows)]
fn own_process(child: &Child) -> Result<std::os::windows::io::OwnedHandle, String> {
    use std::os::windows::io::FromRawHandle;
    use std::ptr::null;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };
    let process = child
        .raw_handle()
        .ok_or("Veritabanı süreç tanıtıcısı alınamadı.")?;
    // The job is owned here and is closed on either failure or application exit.
    unsafe {
        let job = CreateJobObjectW(null(), null());
        if job.is_null() {
            return Err("Veritabanı için süreç grubu oluşturulamadı.".into());
        }
        let owned = std::os::windows::io::OwnedHandle::from_raw_handle(job);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of_val(&limits) as u32,
        ) == 0
            || AssignProcessToJobObject(job, process) == 0
        {
            return Err("Veritabanı uygulama sürecine bağlanamadı.".into());
        }
        Ok(owned)
    }
}
