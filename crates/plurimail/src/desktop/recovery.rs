use std::path::{Path, PathBuf};

use plurimail::{backup, locale::Language, http::DesktopHttp, setup::Setup};
use rfd::{AsyncFileDialog, AsyncMessageDialog, MessageButtons, MessageDialogResult, MessageLevel};
use tauri::menu::{Menu, MenuEvent, MenuItem, Submenu};
use tauri::{App, Manager, WebviewWindow};
use tokio::sync::{mpsc, oneshot};

use super::{postgres, profile::Profile};

const BACKUP: &str = "backup";
const RESTORE: &str = "restore";
const UPGRADE: &str = "upgrade-profile";
const PREVIOUS: &str = "previous-profile";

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
    language: Language,
) -> tauri::Result<(Menu<tauri::Wry>, impl Fn(MenuEvent) + use<>, Actions)> {
    let backup = MenuItem::with_id(app, BACKUP, language.ui("desktop-backup-menu"), false, None::<&str>)?;
    let restore = MenuItem::with_id(app, RESTORE, language.ui("desktop-restore-menu"), false, None::<&str>)?;
    let upgrade = MenuItem::with_id(app, UPGRADE, language.ui("desktop-upgrade-menu"), false, None::<&str>)?;
    let previous = MenuItem::with_id(app, PREVIOUS, language.ui("desktop-previous-menu"), false, None::<&str>)?;
    let file = Submenu::with_items(
        app,
        language.ui("desktop-file-menu"),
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
        profile: &Profile,
        bin: &Path,
        signal: &mut oneshot::Receiver<()>,
    ) -> bool {
    let language = *window.state::<Language>();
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
                            login_required(window, language.ui("desktop-previous"), language.ui("desktop-previous-sign-in")).await;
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
        profile: &Profile,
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
    let language = *window.state::<Language>();
    loop {
        if !signed_in(window, http).await {
            login_required(
                window,
                language.ui("desktop-backup"),
                language.ui("desktop-backup-sign-in"),
            )
            .await;
            return;
        }
        let result = match choose_folder(window, language.ui("desktop-backup-pick")).await {
            Ok(Some(path)) if signal.is_empty() => {
                if !signed_in(window, http).await {
                    login_required(
                        window,
                        language.ui("desktop-backup"),
                        language.ui("desktop-backup-sign-in"),
                    )
                    .await;
                    return;
                }
                let _ = window.set_title(language.ui("desktop-backup-progress"));
                let result = backup::database_with_tools_in(setup, &path, bin, language).await;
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
                    language.ui("desktop-backup-done"),
                    format!("{}\n{}", language.ui("desktop-backup-folder"), path.display()),
                    MessageLevel::Info,
                    MessageButtons::Ok,
                )
                .await;
                return;
            }
            Err(error) => {
                if !retry(window, language.ui("desktop-backup-failed"), error).await || !signal.is_empty() {
                    return;
                }
            }
        }
    }
}

async fn restore(
    window: &WebviewWindow,
    profile: &Profile,
    bin: &Path,
    active: Option<(&DesktopHttp, &Setup)>,
    signal: &oneshot::Receiver<()>,
) -> bool {
    let language = *window.state::<Language>();
    loop {
        if let Some((http, setup)) = active
            && !signed_in(window, http).await
            && !matches!(setup.ready().await, Ok(false))
        {
            message(
                window,
                language.ui("desktop-restore"),
                language.ui("desktop-restore-sign-in").into(),
                MessageLevel::Info,
                MessageButtons::Ok,
            )
            .await;
            return false;
        }
        let result = match choose_folder(window, language.ui("desktop-restore-pick")).await
        {
            Ok(Some(path)) if signal.is_empty() => {
                let detail = format!("{}\n\n{}", path.display(), language.ui("desktop-restore-confirm-detail"));
                if !confirm(window, language.ui("desktop-restore-confirm"), detail,
                    language.ui("desktop-restore-action")).await || !signal.is_empty() {
                    return false;
                }
                let _ = window.set_title(language.ui("desktop-restore-progress"));
                let result =
                    postgres::restore(&profile.root, bin, &path, language)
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
                        language.ui("desktop-restore-done"),
                        language.ui("desktop-restore-done-detail").into(),
                        MessageLevel::Info,
                        MessageButtons::Ok,
                    )
                    .await;
                }
                return signal.is_empty();
            }
            Ok(false) => return false,
            Err(error) => {
                if !signal.is_empty() || !retry(window, language.ui("desktop-restore-failed"), error).await {
                    return false;
                }
            }
        }
    }
}

async fn retry(window: &WebviewWindow, title: &'static str, error: String) -> bool {
    confirm_with_level(window, title, error, window.state::<Language>().ui("desktop-retry"), MessageLevel::Error).await
}

async fn upgrade(
    window: &WebviewWindow,
    profile: &Profile,
    bin: &Path,
    signal: &oneshot::Receiver<()>,
) -> bool {
    let language = *window.state::<Language>();
    if !confirm(window, language.ui("desktop-upgrade"), language.ui("desktop-upgrade-confirm").into(), language.ui("desktop-upgrade-action")).await
        || !signal.is_empty() { return false; }
    let _ = window.set_title(language.ui("desktop-upgrade-progress"));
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
                message(window, language.ui("desktop-upgrade-done"), format!("{}\n\n{}", language.ui("desktop-upgrade-done-detail"), backup.display()),
                    MessageLevel::Info, MessageButtons::Ok).await;
            }
            signal.is_empty()
        }
        Ok(None) => false,
        Err(error) => {
            if signal.is_empty() {
                message(
                    window,
                    language.ui("desktop-upgrade-failed"),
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
    profile: &Profile,
    bin: &Path,
    signal: &oneshot::Receiver<()>,
) -> Option<bool> {
    let language = *window.state::<Language>();
    let result = async {
        let path = profile.previous_directory()?.ok_or(language.ui("desktop-previous-missing"))?;
        let (release, restart) = postgres::inspect_previous(&path, bin, language).await?;
        let next = if restart { language.ui("desktop-previous-reopen") } else {
            language.ui("desktop-previous-close")
        };
        let text = format!("{next}\n\n{}\n{}", release.label(language), language.ui("desktop-previous-kept"));
        if !signal.is_empty() || !confirm(window, language.ui("desktop-previous"), text, language.ui("desktop-previous")).await || !signal.is_empty() {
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
                    language.ui("desktop-previous-failed"),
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
    confirm_with_level(window, title, detail, action, MessageLevel::Warning).await
}

async fn confirm_with_level(
    window: &WebviewWindow,
    title: &'static str,
    detail: String,
    action: &'static str,
    level: MessageLevel,
) -> bool {
    let cancel = window.state::<Language>().ui("desktop-cancel");
    let answer = message(window, title, detail, level,
        MessageButtons::OkCancelCustom(action.into(), cancel.into())).await;
    // The asynchronous GTK backend reports the affirmative button as Ok.
    matches!(answer, MessageDialogResult::Ok)
        || matches!(answer, MessageDialogResult::Custom(label) if label == action)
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
    let error = window.state::<Language>().ui("desktop-backup-folder-error");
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
        .map_err(|_| error)?;
    selection.await.map_err(|_| error.into())
}

pub(super) async fn message(
    window: &WebviewWindow,
    title: &'static str,
    detail: String,
    level: MessageLevel,
    buttons: MessageButtons,
) -> MessageDialogResult {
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
    result.await.unwrap_or_default()
}
