use std::path::{Path, PathBuf};

use plurimail::{backup, http::DesktopHttp, setup::Setup};
use rfd::{AsyncFileDialog, AsyncMessageDialog, MessageButtons, MessageDialogResult, MessageLevel};
use tauri::menu::{Menu, MenuEvent, MenuItem, Submenu};
use tauri::{App, WebviewWindow};
use tokio::sync::{mpsc, oneshot};

use super::{postgres, profil::Profil};

const BACKUP: &str = "yedek-al";
const RESTORE: &str = "yedekten-geri-yukle";
const UPGRADE: &str = "profil-guncelle";
const PREVIOUS: &str = "onceki-profil";
const RETRY: &str = "Yeniden dene";
const CONFIRM: &str = "Geri yükle";

enum Request {
    Backup,
    Restore,
    Upgrade,
    Previous,
}

pub(super) enum Recovery {
    Close,
    Retry,
    Restart,
}

pub(super) struct Actions {
    backup: MenuItem<tauri::Wry>,
    restore: MenuItem<tauri::Wry>,
    upgrade: MenuItem<tauri::Wry>,
    previous: MenuItem<tauri::Wry>,
    requests: mpsc::Receiver<Request>,
}

pub(super) fn menu(
    app: &App,
) -> tauri::Result<(Menu<tauri::Wry>, impl Fn(MenuEvent) + use<>, Actions)> {
    let backup = MenuItem::with_id(app, BACKUP, "&Yedek al", false, None::<&str>)?;
    let restore = MenuItem::with_id(app, RESTORE, "Yedekten &geri yükle", false, None::<&str>)?;
    let upgrade = MenuItem::with_id(app, UPGRADE, "Profili g&üncelle", false, None::<&str>)?;
    let previous = MenuItem::with_id(app, PREVIOUS, "&Önceki profile dön", false, None::<&str>)?;
    let file = Submenu::with_items(
        app,
        "&Dosya",
        true,
        &[&backup, &restore, &upgrade, &previous],
    )?;
    let menu = Menu::with_items(app, &[&file])?;
    let (sender, requests) = mpsc::channel(1);
    let backup_item = backup.clone();
    let restore_item = restore.clone();
    let upgrade_item = upgrade.clone();
    let previous_item = previous.clone();
    let on_request = move |event: MenuEvent| {
        let request = match event.id().as_ref() {
            BACKUP => Request::Backup,
            RESTORE => Request::Restore,
            UPGRADE => Request::Upgrade,
            PREVIOUS => Request::Previous,
            _ => return,
        };
        if sender.try_send(request).is_ok() {
            let _ = backup_item.set_enabled(false);
            let _ = restore_item.set_enabled(false);
            let _ = upgrade_item.set_enabled(false);
            let _ = previous_item.set_enabled(false);
        }
    };
    Ok((
        menu,
        on_request,
        Actions {
            backup,
            restore,
            upgrade,
            previous,
            requests,
        },
    ))
}

impl Actions {
    pub(super) async fn wait_for_exit(
        &mut self,
        window: &WebviewWindow,
        http: &DesktopHttp,
        setup: &Setup,
        profile: &Profil,
        bin: &Path,
        signal: &mut oneshot::Receiver<()>,
    ) -> bool {
        loop {
            let _ = self.backup.set_enabled(true);
            let _ = self.restore.set_enabled(true);
            let _ = self.previous.set_enabled(
                profile
                    .previous_directory()
                    .is_ok_and(|path| path.is_some()),
            );
            tokio::select! {
                biased;
                _ = &mut *signal => return false,
                Some(request) = self.requests.recv() => match request {
                    Request::Backup => save(window, http, setup, bin, signal).await,
                    Request::Restore => {
                        if restore(window, profile, bin, Some((http, setup)), signal).await { return true; }
                    }
                    Request::Previous => {
                        if signed_in(window, http).await {
                            if let Some(restart) = previous(window, profile, bin, signal).await { return restart; }
                        } else {
                            login_required(window, "Önceki profile dön", "Önceki profile dönmek için önce PluriMail’e giriş yapın.").await;
                        }
                    }
                    Request::Upgrade => {}
                }
            }
        }
    }

    pub(super) async fn wait_for_recovery(
        &mut self,
        window: &WebviewWindow,
        profile: &Profil,
        bin: &Path,
        signal: &mut oneshot::Receiver<()>,
        mut retry: oneshot::Receiver<()>,
        maintenance: bool,
    ) -> Recovery {
        let _ = self.backup.set_enabled(false);
        let outcome = loop {
            let _ = self.restore.set_enabled(true);
            let _ = self.upgrade.set_enabled(maintenance);
            let _ = self.previous.set_enabled(
                profile
                    .previous_directory()
                    .is_ok_and(|path| path.is_some()),
            );
            tokio::select! {
                biased;
                _ = &mut *signal => break Recovery::Close,
                _ = &mut retry => break Recovery::Retry,
                Some(request) = self.requests.recv() => match request {
                    Request::Restore => {
                        if restore(window, profile, bin, None, signal).await { break Recovery::Restart; }
                    }
                    Request::Upgrade if maintenance => {
                        if upgrade(window, profile, bin, signal).await { break Recovery::Restart; }
                    }
                    Request::Previous => {
                        if let Some(restart) = previous(window, profile, bin, signal).await {
                            break if restart { Recovery::Restart } else { Recovery::Close };
                        }
                    }
                    _ => {}
                }
            }
        };
        let _ = self.restore.set_enabled(false);
        let _ = self.upgrade.set_enabled(false);
        let _ = self.previous.set_enabled(false);
        outcome
    }
}

async fn signed_in(window: &WebviewWindow, http: &DesktopHttp) -> bool {
    let Ok(cookies) = window.cookies_for_url(http.url.clone()) else {
        return false;
    };
    match cookies.iter().find(|cookie| cookie.name() == "oturum") {
        Some(cookie) => http.signed_in(cookie.value()).await,
        None => false,
    }
}

async fn save(
    window: &WebviewWindow,
    http: &DesktopHttp,
    setup: &Setup,
    bin: &Path,
    signal: &oneshot::Receiver<()>,
) {
    loop {
        if !signed_in(window, http).await {
            login_required(
                window,
                "Yedek al",
                "Yedek almak için önce PluriMail’e giriş yapın.",
            )
            .await;
            return;
        }
        let result = match choose_folder(window, "Yedek klasörünü seçin").await {
            Ok(Some(path)) if signal.is_empty() => {
                if !signed_in(window, http).await {
                    login_required(
                        window,
                        "Yedek al",
                        "Yedek almak için önce PluriMail’e giriş yapın.",
                    )
                    .await;
                    return;
                }
                let _ = window.set_title("PluriMail · Yedek alınıyor…");
                let result = backup::database_with_tools(setup, &path, bin).await;
                let _ = window.set_title("PluriMail");
                result
            }
            Ok(_) => return,
            Err(error) => Err(error),
        };
        if !signal.is_empty() {
            return;
        }
        match result {
            Ok(path) => {
                message(
                    window,
                    "Yedek tamamlandı",
                    format!("Yedek klasörü\n{}", path.display()),
                    MessageLevel::Info,
                    MessageButtons::Ok,
                )
                .await;
                return;
            }
            Err(error) => {
                if !retry(window, "Yedek alınamadı", error).await || !signal.is_empty() {
                    return;
                }
            }
        }
    }
}

async fn restore(
    window: &WebviewWindow,
    profile: &Profil,
    bin: &Path,
    active: Option<(&DesktopHttp, &Setup)>,
    signal: &oneshot::Receiver<()>,
) -> bool {
    loop {
        if let Some((http, setup)) = active
            && !signed_in(window, http).await
            && !matches!(setup.ready().await, Ok(false))
        {
            message(
                window,
                "Yedekten geri yükle",
                "Yedekten geri yüklemek için önce PluriMail’e giriş yapın.".into(),
                MessageLevel::Info,
                MessageButtons::Ok,
            )
            .await;
            return false;
        }
        let result = match choose_folder(window, "Geri yüklenecek yedek klasörünü seçin").await
        {
            Ok(Some(path)) if signal.is_empty() => {
                let answer = message(window, "Yedeği geri yükle",
                    format!("{}\n\nYedek doğrulanınca PluriMail bu profille yeniden açılır. Önceki profil saklanır.", path.display()),
                    MessageLevel::Warning, MessageButtons::OkCancelCustom(CONFIRM.into(), "Vazgeç".into())).await;
                if answer != MessageDialogResult::Custom(CONFIRM.into()) || !signal.is_empty() {
                    return false;
                }
                let _ = window.set_title("PluriMail · Yedek geri yükleniyor…");
                let result =
                    postgres::restore(&profile.root, bin, &path)
                        .await
                        .and_then(|candidate| {
                            if !signal.is_empty() {
                                return Ok(false);
                            }
                            profile.activate(candidate).map(|()| true)
                        });
                let _ = window.set_title("PluriMail");
                result
            }
            Ok(_) => return false,
            Err(error) => Err(error),
        };
        match result {
            Ok(true) => {
                if signal.is_empty() {
                    message(
                        window,
                        "Geri yükleme tamamlandı",
                        "PluriMail geri yüklenen profille yeniden açılacak.".into(),
                        MessageLevel::Info,
                        MessageButtons::Ok,
                    )
                    .await;
                }
                return signal.is_empty();
            }
            Ok(false) => return false,
            Err(error) => {
                if !signal.is_empty() || !retry(window, "Yedek geri yüklenemedi", error).await {
                    return false;
                }
            }
        }
    }
}

async fn retry(window: &WebviewWindow, title: &'static str, error: String) -> bool {
    message(
        window,
        title,
        error,
        MessageLevel::Error,
        MessageButtons::OkCancelCustom(RETRY.into(), "Vazgeç".into()),
    )
    .await
        == MessageDialogResult::Custom(RETRY.into())
}

async fn upgrade(
    window: &WebviewWindow,
    profile: &Profil,
    bin: &Path,
    signal: &oneshot::Receiver<()>,
) -> bool {
    if !confirm(window, "Profili güncelle", "Önce mevcut profil yedeklenir. Güncelleme ayrı bir profilde doğrulanınca PluriMail yeniden açılır.".into(), "Güncelle").await
        || !signal.is_empty() { return false; }
    let _ = window.set_title("PluriMail · Profil güncelleniyor…");
    let result = async {
        profile.config()?;
        let (candidate, backup) = postgres::upgrade(profile, bin).await?;
        if !signal.is_empty() {
            return Ok::<_, String>(None);
        }
        profile.activate(candidate)?;
        Ok(Some(backup))
    }
    .await;
    let _ = window.set_title("PluriMail");
    match result {
        Ok(Some(backup)) => {
            if signal.is_empty() {
                message(window, "Profil güncellendi", format!("PluriMail yeni profille yeniden açılacak. Önceki profil ve bakım yedeği saklandı.\n\n{}", backup.display()),
                    MessageLevel::Info, MessageButtons::Ok).await;
            }
            signal.is_empty()
        }
        Ok(None) => false,
        Err(error) => {
            if signal.is_empty() {
                message(
                    window,
                    "Profil güncellenemedi",
                    error,
                    MessageLevel::Error,
                    MessageButtons::Ok,
                )
                .await;
            }
            false
        }
    }
}

async fn previous(
    window: &WebviewWindow,
    profile: &Profil,
    bin: &Path,
    signal: &oneshot::Receiver<()>,
) -> Option<bool> {
    let result = async {
        let path = profile.previous_directory()?.ok_or("Geri dönülebilecek bir profil bulunamadı.")?;
        let (release, restart) = postgres::inspect_previous(&path, bin).await?;
        let next = if restart { "PluriMail önceki profille yeniden açılacak." } else {
            "PluriMail kapanacak. Aşağıdaki şemayı ve PostgreSQL sürümünü destekleyen PluriMail paketini açın."
        };
        let text = format!("{next}\n\n{}\nMevcut profil de saklanacak.", release.label());
        if !signal.is_empty() || !confirm(window, "Önceki profile dön", text, "Önceki profile dön").await || !signal.is_empty() {
            return Ok::<_, String>(None);
        }
        profile.select(&path)?;
        Ok(Some(restart))
    }.await;
    match result {
        Ok(outcome) => outcome,
        Err(error) => {
            if signal.is_empty() {
                message(
                    window,
                    "Önceki profil açılamadı",
                    error,
                    MessageLevel::Error,
                    MessageButtons::Ok,
                )
                .await;
            }
            None
        }
    }
}

async fn confirm(
    window: &WebviewWindow,
    title: &'static str,
    detail: String,
    action: &'static str,
) -> bool {
    message(
        window,
        title,
        detail,
        MessageLevel::Warning,
        MessageButtons::OkCancelCustom(action.into(), "Vazgeç".into()),
    )
    .await
        == MessageDialogResult::Custom(action.into())
}

async fn login_required(window: &WebviewWindow, title: &'static str, detail: &'static str) {
    message(
        window,
        title,
        detail.into(),
        MessageLevel::Info,
        MessageButtons::Ok,
    )
    .await;
}

async fn choose_folder(
    window: &WebviewWindow,
    title: &'static str,
) -> Result<Option<PathBuf>, String> {
    const ERROR: &str = "Yedek klasörü seçme penceresi açılamadı.";
    let (sender, selection) = oneshot::channel();
    let parent = window.clone();
    window
        .run_on_main_thread(move || {
            let dialog = AsyncFileDialog::new()
                .set_parent(&parent)
                .set_title(title)
                .pick_folder();
            tauri::async_runtime::spawn(async move {
                let _ = sender.send(dialog.await.map(|file| file.path().to_path_buf()));
            });
        })
        .map_err(|_| ERROR)?;
    selection.await.map_err(|_| ERROR.into())
}

pub(super) async fn message(
    window: &WebviewWindow,
    title: &'static str,
    detail: String,
    level: MessageLevel,
    buttons: MessageButtons,
) -> MessageDialogResult {
    // GTK's asynchronous dialog returns Ok for the custom confirmation button.
    let custom_ok = match &buttons {
        MessageButtons::OkCancelCustom(label, _) => Some(label.clone()),
        _ => None,
    };
    let (sender, result) = oneshot::channel();
    let parent = window.clone();
    if window
        .run_on_main_thread(move || {
            let dialog = AsyncMessageDialog::new()
                .set_parent(&parent)
                .set_title(title)
                .set_description(detail)
                .set_level(level)
                .set_buttons(buttons)
                .show();
            tauri::async_runtime::spawn(async move {
                let _ = sender.send(dialog.await);
            });
        })
        .is_err()
    {
        return MessageDialogResult::Cancel;
    }
    match (result.await.unwrap_or_default(), custom_ok) {
        (MessageDialogResult::Ok, Some(label)) => MessageDialogResult::Custom(label),
        (answer, _) => answer,
    }
}
