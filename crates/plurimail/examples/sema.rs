#[tokio::main]
async fn main() {
    let url = std::env::var("PLURIMAIL_DATABASE_URL").expect("adres yok");
    match plurimail::schema::migrate(&url).await {
        Ok(()) => println!("sema kuruldu"),
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}
