use std::sync::{Arc, RwLock};
use std::time::Duration;

use plurimail::http::ACCESS_COOKIE;
use reqwest::header::{CONTENT_DISPOSITION, COOKIE};
use tauri::{State, WebviewWindow};
use tokio::io::AsyncWriteExt;
use url::{Origin, Url};

const OPEN_ERROR: &str = "Bağlantı sistem tarayıcısında açılamadı.";
const DOWNLOAD_ERROR: &str = "Dosya indirilemedi.";
const SAVE_ERROR: &str = "Dosya seçilen yere kaydedilemedi.";

fn current_url(window: &WebviewWindow, origin: &RwLock<Option<Origin>>) -> Result<Url, String> {
    let url = window
        .url()
        .map_err(|_| "Yerel pencere adresi okunamadı.")?;
    if window.label() != "ana"
        || origin.read().expect("yerel köken").as_ref() != Some(&url.origin())
    {
        return Err("Bu işlem yerel posta penceresinde kullanılabilir.".into());
    }
    Ok(url)
}

#[tauri::command]
pub async fn masaustu_baglanti_ac(
    window: WebviewWindow,
    origin: State<'_, Arc<RwLock<Option<Origin>>>>,
    adres: String,
) -> Result<(), String> {
    let current = current_url(&window, &origin)?;
    let url = Url::parse(&adres).map_err(|_| "Bağlantı adresi geçersiz.")?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.origin() == current.origin()
    {
        return Err("Bu bağlantı sistem tarayıcısında açılamaz.".into());
    }
    tokio::task::spawn_blocking(move || tauri_plugin_opener::open_url(url.as_str(), None::<&str>))
        .await
        .map_err(|_| OPEN_ERROR.to_owned())?
        .map_err(|_| OPEN_ERROR.into())
}

#[tauri::command]
pub async fn masaustu_indir(
    window: WebviewWindow,
    origin: State<'_, Arc<RwLock<Option<Origin>>>>,
    adres: String,
    ad: String,
) -> Result<bool, String> {
    let current = current_url(&window, &origin)?;
    let url = Url::parse(&adres).map_err(|_| "İndirme adresi geçersiz.")?;
    if url.origin() != current.origin()
        || !matches!(url.path(), "/ek" | "/disa")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err("İndirme adresi geçersiz.".into());
    }
    let cookies = window
        .cookies_for_url(url.clone())
        .map_err(|_| "Oturum okunamadı.")?;
    let token = |name, size| {
        cookies
            .iter()
            .find(|cookie| cookie.name() == name)
            .map(|cookie| cookie.value())
            .filter(|value| {
                value.len() == size && value.bytes().all(|byte| byte.is_ascii_hexdigit())
            })
            .ok_or("Dosyayı indirmek için yeniden giriş yapın.")
    };
    let cookie = format!(
        "{ACCESS_COOKIE}={}; oturum={}",
        token(ACCESS_COOKIE, 64)?,
        token("oturum", 32)?
    );

    let (picked, result) = tokio::sync::oneshot::channel();
    let parent = window.clone();
    let name = suggested_name(&ad);
    window
        .run_on_main_thread(move || {
            let dialog = rfd::AsyncFileDialog::new()
                .set_parent(&parent)
                .set_title("Dosyayı kaydet")
                .set_file_name(name)
                .save_file();
            tauri::async_runtime::spawn(async move {
                let _ = picked.send(dialog.await.map(|file| file.path().to_path_buf()));
            });
        })
        .map_err(|_| "Dosya kaydetme penceresi açılamadı.")?;
    let Some(path) = result
        .await
        .map_err(|_| "Dosya kaydetme penceresi açılamadı.")?
    else {
        return Ok(false);
    };
    // Local requests bypass the system proxy and never forward the WebView cookies on redirects.
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .build()
        .map_err(|_| DOWNLOAD_ERROR)?;
    let mut response = client
        .get(url)
        .header(COOKIE, cookie)
        .send()
        .await
        .map_err(|_| DOWNLOAD_ERROR)?;
    if matches!(response.status().as_u16(), 401 | 403) {
        return Err("Dosyayı indirmek için yeniden giriş yapın.".into());
    }
    let attachment = response
        .headers()
        .get(CONTENT_DISPOSITION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|value| value == "attachment");
    if response.status() != reqwest::StatusCode::OK || !attachment {
        return Err(DOWNLOAD_ERROR.into());
    }

    let directory = path
        .parent()
        .filter(|path| path.is_absolute())
        .ok_or(SAVE_ERROR)?;
    let temp = tempfile::NamedTempFile::new_in(directory).map_err(|_| SAVE_ERROR)?;
    let (file, staged) = temp.into_parts();
    let mut writer = tokio::fs::File::from_std(file);
    while let Some(chunk) = response.chunk().await.map_err(|_| DOWNLOAD_ERROR)? {
        writer.write_all(&chunk).await.map_err(|_| SAVE_ERROR)?;
    }
    writer.sync_all().await.map_err(|_| SAVE_ERROR)?;
    drop(writer);
    tokio::task::spawn_blocking(move || staged.persist(path))
        .await
        .map_err(|_| SAVE_ERROR)?
        .map_err(|_| SAVE_ERROR)?;
    Ok(true)
}

fn suggested_name(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = name
        .chars()
        .map(|ch| {
            if ch.is_control() || matches!(ch, '<' | '>' | ':' | '"' | '|' | '?' | '*') {
                '_'
            } else {
                ch
            }
        })
        .collect();
    let clean = clean.trim().trim_matches('.');
    if clean.is_empty() {
        "PluriMail-dosya".into()
    } else {
        clean.into()
    }
}
