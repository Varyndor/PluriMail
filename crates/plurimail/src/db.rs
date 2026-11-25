// Bu dosyaya uygulanan AGPL-3.0 ek koşulları depo kökündeki NOTICE.md dosyasındadır.

use std::sync::OnceLock;

use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;

static SHARED: OnceLock<tokio::sync::Mutex<Option<(String, PgPool)>>> = OnceLock::new();

pub async fn shared(url: &str) -> Result<PgPool, String> {
    let cell = SHARED.get_or_init(|| tokio::sync::Mutex::new(None));
    let mut guard = cell.lock().await;
    if let Some((known, pool)) = guard.as_ref() {
        if known != url {
            return Err("havuz adresi farklı".to_string());
        }
        return Ok(pool.clone());
    }
    let pool = pool(url).await?;
    *guard = Some((url.to_string(), pool.clone()));
    Ok(pool)
}

pub async fn pool(url: &str) -> Result<PgPool, String> {
    PgPoolOptions::new()
        .connect(url)
        .await
        .map_err(|_| "veritabanına bağlanılamadı".to_string())
}
