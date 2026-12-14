#![cfg_attr(all(feature = "desktop", windows), windows_subsystem = "windows")]
// Bu dosyaya uygulanan AGPL-3.0 ek koşulları depo kökündeki NOTICE.md dosyasındadır.

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use plurimail::locale::{Language, operator_language};

#[cfg(feature = "desktop")]
mod desktop;

fn main() -> ExitCode {
    #[cfg(feature = "desktop")]
    if env::args_os().len() == 1 {
        let device = plurimail::locale::device_context();
        let result = if root_user() {
            let language = device.desktop(Default::default()).language();
            Err((language, language.ui("desktop-root-user").into()))
        } else {
            desktop::run(device)
        };
        return match result {
            Ok(()) => ExitCode::SUCCESS,
            Err((language, error)) => {
                desktop::show_error(language, &error);
                ExitCode::from(1)
            }
        };
    }
    service_entry()
}

#[tokio::main]
async fn service_entry() -> ExitCode {
    let language = operator_language();
    let path = env::var_os("PLURIMAIL_CONFIG")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("plurimail.toml"));

    if !path.is_file() {
        eprintln!("{}", language.ui_with("operator-config-missing", &[("path", &path.to_string_lossy())]));
        return ExitCode::from(1);
    }

    if root_user() {
        eprintln!("{}", language.ui("operator-root-user"));
        return ExitCode::from(1);
    }

    if env::args_os().any(|arg| arg == "--yenile" || arg == "--refresh") {
        return refresh(&path, language).await;
    }

    let config = match plurimail::config::load_in(&path, language) {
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
            Some("--yedek") | Some("--backup") => {
                let root = env::var_os("PLURIMAIL_BACKUP").map(PathBuf::from).unwrap_or_else(|| data.join("backup"));
                plurimail::backup::database_in(&setup, &root, language).await.map(|saved| println!("{}", saved.display()))
            }
            Some("--yedekten-don") | Some("--restore") => match args.next() {
                Some(source) => plurimail::backup::restore_database_in(&setup, std::path::Path::new(&source), language)
                    .await.map(|()| eprintln!("{}", language.ui("operator-restore-done"))),
                None => Err(language.ui("operator-backup-path-missing").into()),
            },
            _ => Err(language.ui("operator-unknown-command").into()),
        };
        return match result {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => { eprintln!("{error}"); ExitCode::from(1) }
        };
    }

    let limits = match plurimail::config::prepare_limits_in(&path, language) {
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
    let _runtime = match plurimail::runtime::start_in(Arc::clone(&setup), &path, limits, language).await {
        Ok(runtime) => runtime,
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
async fn refresh(path: &std::path::Path, language: Language) -> ExitCode {
    let config = match plurimail::config::load_in(path, language) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(1);
        }
    };
    let pool = match plurimail::db::pool(&config.database_url).await {
        Ok(pool) => pool,
        Err(_) => {
            eprintln!("{}", language.ui("operator-db-connect"));
            return ExitCode::from(1);
        }
    };
    let setup = plurimail::setup::Setup::open(&config.database_url, std::path::Path::new(&config.data_dir));
    let book = match setup.book_with(pool.clone()) {
        Ok(book) => book,
        Err(_) => {
            eprintln!("{}", language.ui("operator-vault-invalid"));
            return ExitCode::from(1);
        }
    };
    let store = plurimail::mailbox::Box::from_pool(pool);
    for (address, _, _, _) in book.mailboxes().await.unwrap_or_default() {
        let Ok(Some(login)) = book.imap_login(&address).await else {
            eprintln!("{address}: {}", language.ui("operator-refresh-imap"));
            continue;
        };
        match plurimail::engine::refresh_login_folder(&login, &store, &address, "INBOX", language).await {
            Ok((headers, bodies)) => refresh_result(language, &address, "INBOX", Ok((headers, bodies))),
            Err(error) => {
                refresh_result(language, &address, "INBOX", Err(error));
                continue;
            }
        }
        if let Ok(folders) = book.folders(&address).await {
            for (name, _) in folders {
                if name.eq_ignore_ascii_case("INBOX") { continue; }
                match plurimail::engine::refresh_login_folder(&login, &store, &address, &name, language).await {
                    Ok((headers, bodies)) => refresh_result(language, &address, &name, Ok((headers, bodies))),
                    Err(error) => refresh_result(language, &address, &name, Err(error)),
                }
            }
        }
    }
    ExitCode::SUCCESS
}

fn refresh_result(
    language: Language,
    address: &str,
    folder: &str,
    result: Result<(i64, u32), &str>,
) {
    let status = match result {
        Ok((headers, bodies)) => language.ui_with("operator-refresh-ok", &[
            ("headers", &headers.to_string()), ("bodies", &bodies.to_string())
        ]),
        Err(error) => language.ui_with("operator-refresh-failed", &[("error", error)]),
    };
    eprintln!("{address}: {folder} {status}");
}
