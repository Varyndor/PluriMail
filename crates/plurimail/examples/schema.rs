// Bu dosyaya uygulanan AGPL-3.0 ek koşulları depo kökündeki NOTICE.md dosyasındadır.

use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    let language = plurimail::locale::operator_language();
    let Some(url) = std::env::var("PLURIMAIL_DATABASE_URL").ok().filter(|url| !url.trim().is_empty()) else {
        eprintln!("{}", language.ui("operator-schema-url"));
        return ExitCode::FAILURE;
    };
    match plurimail::schema::migrate_in(&url, language).await {
        Ok(()) => {
            println!("{}", language.ui("operator-schema-ready"));
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
