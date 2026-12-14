use std::sync::{Arc, RwLock};
use std::time::Duration;

use plurimail::locale::Language;
use plurimail::http::ACCESS_COOKIE;
use reqwest::header::{CONTENT_DISPOSITION, COOKIE};
use tauri::{State, WebviewWindow};
use tokio::io::AsyncWriteExt;
use url::{Origin, Url};


fn current_url(window: &WebviewWindow, origin: &RwLock<Option<Origin>>, language: Language) -> Result<Url, String> {
    let url = window
        .url()
        .map_err(|_| language.ui("desktop-file-address"))?;
    if window.label() != "main"
        || origin.read().expect("yerel köken").as_ref() != Some(&url.origin())
    {
        return Err(language.ui("desktop-file-local-only").into());
    }
    Ok(url)
}

#[tauri::command]
pub async fn desktop_open_link(
    window: WebviewWindow,
    origin: State<'_, Arc<RwLock<Option<Origin>>>>,
    language: State<'_, Language>,
    url: String,
) -> Result<(), String> {
    let language = *language;
    let current = current_url(&window, &origin, language)?;
    let url = Url::parse(&url).map_err(|_| language.ui("desktop-link-invalid"))?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.origin() == current.origin()
    {
        return Err(language.ui("desktop-link-blocked").into());
    }
    tokio::task::spawn_blocking(move || tauri_plugin_opener::open_url(url.as_str(), None::<&str>))
        .await
        .map_err(|_| language.ui("desktop-link-open").to_owned())?
        .map_err(|_| language.ui("desktop-link-open").into())
}

#[tauri::command]
pub async fn desktop_save_attachment(
    window: WebviewWindow,
    origin: State<'_, Arc<RwLock<Option<Origin>>>>,
    language: State<'_, Language>,
    url: String,
    name: String,
) -> Result<bool, String> {
    let language = *language;
    let current = current_url(&window, &origin, language)?;
    let url = Url::parse(&url).map_err(|_| language.ui("desktop-file-invalid"))?;
    if url.origin() != current.origin()
        || !matches!(url.path(), "/ek" | "/disa")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(language.ui("desktop-file-invalid").into());
    }
    let cookies = window
        .cookies_for_url(url.clone())
        .map_err(|_| language.ui("desktop-file-session"))?;
    let token = |name, size| {
        cookies
            .iter()
            .find(|cookie| cookie.name() == name)
            .map(|cookie| cookie.value())
            .filter(|value| {
                value.len() == size && value.bytes().all(|byte| byte.is_ascii_hexdigit())
            })
            .ok_or(language.ui("desktop-file-login"))
    };
    let cookie = format!(
        "{ACCESS_COOKIE}={}; oturum={}",
        token(ACCESS_COOKIE, 64)?,
        token("oturum", 32)?
    );

    let (picked, result) = tokio::sync::oneshot::channel();
    let parent = window.clone();
    let name = suggested_name(&name, language);
    window
        .run_on_main_thread(move || {
            let dialog = rfd::AsyncFileDialog::new()
                .set_parent(&parent)
                .set_title(language.ui("desktop-file-save"))
                .set_file_name(name)
                .save_file();
            tauri::async_runtime::spawn(async move {
                let _ = picked.send(dialog.await.map(|file| file.path().to_path_buf()));
            });
        })
        .map_err(|_| language.ui("desktop-file-dialog"))?;
    let Some(path) = result
        .await
        .map_err(|_| language.ui("desktop-file-dialog"))?
    else {
        return Ok(false);
    };
    // Local requests bypass the system proxy and never forward the WebView cookies on redirects.
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .build()
        .map_err(|_| language.ui("desktop-file-download"))?;
    let mut response = client
        .get(url)
        .header(COOKIE, cookie)
        .send()
        .await
        .map_err(|_| language.ui("desktop-file-download"))?;
    if matches!(response.status().as_u16(), 401 | 403) {
        return Err(language.ui("desktop-file-login").into());
    }
    let attachment = response
        .headers()
        .get(CONTENT_DISPOSITION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|value| value == "attachment");
    if response.status() != reqwest::StatusCode::OK || !attachment {
        return Err(language.ui("desktop-file-download").into());
    }

    let directory = path
        .parent()
        .filter(|path| path.is_absolute())
        .ok_or(language.ui("desktop-file-write"))?;
    let temp = tempfile::NamedTempFile::new_in(directory).map_err(|_| language.ui("desktop-file-write"))?;
    let (file, staged) = temp.into_parts();
    let mut writer = tokio::fs::File::from_std(file);
    while let Some(chunk) = response.chunk().await.map_err(|_| language.ui("desktop-file-download"))? {
        writer.write_all(&chunk).await.map_err(|_| language.ui("desktop-file-write"))?;
    }
    writer.sync_all().await.map_err(|_| language.ui("desktop-file-write"))?;
    drop(writer);
    tokio::task::spawn_blocking(move || staged.persist(path))
        .await
        .map_err(|_| language.ui("desktop-file-write"))?
        .map_err(|_| language.ui("desktop-file-write"))?;
    Ok(true)
}

fn suggested_name(name: &str, language: Language) -> String {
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
        language.ui("desktop-file-name").into()
    } else {
        clean.into()
    }
}
