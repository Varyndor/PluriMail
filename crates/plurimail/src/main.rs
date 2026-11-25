// Bu dosyaya uygulanan AGPL-3.0 ek koşulları depo kökündeki NOTICE.md dosyasındadır.

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

#[tokio::main]
async fn main() -> ExitCode {
    let path = env::var_os("PLURIMAIL_CONFIG")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("plurimail.toml"));

    if !path.is_file() {
        eprintln!("ayar dosyası yok: {}", path.display());
        return ExitCode::from(1);
    }

    if root_user() {
        eprintln!("servis root ile çalışmaz");
        return ExitCode::from(1);
    }

    if env::args().any(|arg| arg == "--yenile") {
        return refresh(&path).await;
    }

    let config = match plurimail::config::load(&path) {
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(1);
        }
        Ok(config) => config,
    };

    let mut args = env::args_os().skip(1);
    if let Some(command) = args.next() {
        let data = std::path::Path::new(&config.data_dir);
        let setup = plurimail::setup::Setup::open(&config.database_url, data);
        let result = match command.to_str() {
            Some("--yedek") => {
                let root = env::var_os("PLURIMAIL_BACKUP").map(PathBuf::from).unwrap_or_else(|| data.join("backup"));
                plurimail::backup::database(&setup, &root).await.map(|saved| println!("{}", saved.display()))
            }
            Some("--yedekten-don") => match args.next() {
                Some(source) => plurimail::backup::restore_database(&setup, std::path::Path::new(&source)).await,
                None => Err("yedek dizini belirtilmedi".into()),
            },
            _ => Err("komut tanınmadı".into()),
        };
        return match result {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => { eprintln!("{error}"); ExitCode::from(1) }
        };
    }

    let limits = match plurimail::config::limits(&path) {
        Ok(limits) => limits,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(1);
        }
    };
    let runtime = std::time::Duration::from_secs(limits.connect_secs);
    plurimail::config::set_running_limits(&path, limits);
    plurimail::log::init();
    let setup = Arc::new(plurimail::setup::Setup::managed(
        &config.database_url,
        std::path::Path::new(&config.data_dir),
    ));
    let database = tokio::time::timeout(runtime, setup.pool()).await;
    let mut started = false;
    if matches!(database, Ok(Ok(_))) {
        if let Err(error) = validate_vault(&setup).await {
            eprintln!("{error}");
            return ExitCode::from(1);
        }
        if start_workers(&setup, runtime).await.is_ok() {
            setup.workers_started();
            started = true;
        }
    }
    let background = Arc::clone(&setup);
    tokio::spawn(async move {
        if !started {
            loop {
                match start_workers(&background, runtime).await {
                    Ok(()) => { background.workers_started(); break; }
                    Err(error) => tracing::warn!("{error}"),
                }
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            }
        }
        loop {
            match plurimail::log::pulse_with(&background).await {
                Ok(line) => tracing::info!("{line}"),
                Err(error) => tracing::debug!("{error}"),
            }
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        }
    });

    serve(&config, &path, setup).await
}

fn root_user() -> bool {
    #[cfg(unix)]
    if rustix::process::geteuid().is_root() { return true; }
    env::var("PLURIMAIL_UID").ok().as_deref() == Some("0")
}

async fn validate_vault(setup: &plurimail::setup::Setup) -> Result<(), String> {
    let data = setup.root();
    if data.join("db.pass").is_file() {
        setup.take_db_pass(true).await.map_err(|_| "kasa doğrulanamadı".to_string())?;
    } else if data.join("db.vault").is_file() {
        setup.db_secret().await.map_err(|_| "kasa doğrulanamadı".to_string())?;
    } else if !data.join("key").is_file() {
        return Err("kasa yok".into());
    }
    Ok(())
}

async fn start_workers(setup: &Arc<plurimail::setup::Setup>, window: std::time::Duration) -> Result<(), String> {
    let pool = setup.pool().await?.clone();
    validate_vault(setup).await?;
    let book = setup.book_with(pool.clone())?;
    let boxes = book.mailboxes().await?;
    let outbox = setup.root().join("outbox");
    let queue = plurimail::outbound::Queue::from_pool(pool.clone(), &outbox)?;
    queue.recover().await?;
    tokio::spawn(queue.work(Arc::clone(setup)));
    let search = plurimail::mailbox::Box::from_pool(pool);
    tokio::spawn(async move {
        loop {
            let wait = match search.prepare_search().await {
                Ok(0) => 60,
                Ok(_) => 1,
                Err(error) => { tracing::debug!("{error}"); 60 }
            };
            tokio::time::sleep(std::time::Duration::from_secs(wait)).await;
        }
    });
    let delays = plurimail::schedule::startup_delays(boxes.len(), window, rand_delay);
    for ((address, _, _, _), delay) in boxes.into_iter().zip(delays) {
        let setup = Arc::clone(setup);
        tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            plurimail::schedule::start_saved(&setup, &address).await;
        });
    }
    Ok(())
}

async fn serve(config: &plurimail::config::Config, path: &std::path::Path, setup: Arc<plurimail::setup::Setup>) -> ExitCode {
    if let Err(error) = plurimail::http::listen_with(&config.listen, setup, path).await {
        eprintln!("{error}");
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}

async fn refresh(path: &std::path::Path) -> ExitCode {
    let config = match plurimail::config::load(path) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(1);
        }
    };
    let pool = match plurimail::db::pool(&config.database_url).await {
        Ok(pool) => pool,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(1);
        }
    };
    let setup = plurimail::setup::Setup::open(&config.database_url, std::path::Path::new(&config.data_dir));
    let book = match setup.book_with(pool.clone()) {
        Ok(book) => book,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(1);
        }
    };
    let store = plurimail::mailbox::Box::from_pool(pool);
    for (address, _, _, _) in book.mailboxes().await.unwrap_or_default() {
        let Ok(Some(login)) = book.imap_login(&address).await else {
            eprintln!("{address}: IMAP ayarları okunamadı");
            continue;
        };
        match plurimail::engine::refresh_login_folder(&login, &store, &address, "INBOX").await {
            Ok((headers, bodies)) => eprintln!("{address}: künye {headers}, gövde {bodies}"),
            Err(error) => {
                eprintln!("{address}: INBOX alınamadı: {error}");
                continue;
            }
        }
        if let Ok(folders) = book.folders(&address).await {
            for (name, _) in folders {
                if name.eq_ignore_ascii_case("INBOX") { continue; }
                match plurimail::engine::refresh_login_folder(&login, &store, &address, &name).await {
                    Ok((headers, bodies)) => eprintln!("{address}: {name} künye {headers}, gövde {bodies}"),
                    Err(error) => eprintln!("{address}: {name} alınamadı: {error}"),
                }
            }
        }
    }
    ExitCode::SUCCESS
}

fn rand_delay() -> u64 {
    let mut bytes = [0u8; 8];
    let _ = getrandom::fill(&mut bytes);
    u64::from_le_bytes(bytes)
}
