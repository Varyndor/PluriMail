// Bu dosyaya uygulanan AGPL-3.0 ek koşulları depo kökündeki NOTICE.md dosyasındadır.

#![cfg_attr(all(feature = "masaustu", windows), windows_subsystem = "windows")]

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

#[cfg(feature = "masaustu")]
mod masaustu;

fn main() -> ExitCode {
    #[cfg(feature = "masaustu")]
    if env::args_os().len() == 1 {
        let result = if root_user() { Err("Uygulama root ile çalışmaz.".into()) } else { masaustu::run() };
        return match result {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{error}");
                ExitCode::from(1)
            }
        };
    }
    servis()
}

#[tokio::main]
async fn servis() -> ExitCode {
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
    let setup = Arc::new(plurimail::setup::Setup::managed(
        &config.database_url,
        std::path::Path::new(&config.data_dir),
    ));
    let _calisma = match plurimail::calisma::baslat(Arc::clone(&setup), &path, limits).await {
        Ok(calisma) => calisma,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(1);
        }
    };

    serve(&config, &path, setup).await
}

fn root_user() -> bool {
    #[cfg(unix)]
    if rustix::process::geteuid().is_root() { return true; }
    env::var("PLURIMAIL_UID").ok().as_deref() == Some("0")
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
