// Bu dosyaya uygulanan AGPL-3.0 ek koşulları depo kökündeki NOTICE.md dosyasındadır.

use std::collections::{HashMap, VecDeque, hash_map::Entry};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use futures_util::FutureExt;
use sqlx::PgPool;
use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tokio::time::timeout;

use crate::accounts::AccountBook;
use crate::engine::{self, SelectedWriter};
use crate::session::{self, Cause, ImapTransport, Login, Security};
use crate::setup::Setup;
use crate::sync::{Book, Flag};

pub enum Work {
    Idle,
    Auth,
    Panic,
}

pub async fn run_account(name: &str, work: Work, step: impl FnOnce() + Send + 'static) {
    let _ = name;
    match work {
        Work::Auth | Work::Idle => step(),
        Work::Panic => {
            let _ = tokio::spawn(async move { step() }).await;
        }
    }
}

pub fn startup_delays(count: usize, window: Duration, mut next: impl FnMut() -> u64) -> Vec<Duration> {
    let span = window.as_millis().max(1);
    (0..count)
        .map(|_| Duration::from_millis((next() as u128 % span) as u64))
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WorkerState {
    Active,
    Stopping,
    Stopped,
}

#[derive(Clone)]
struct WorkerSignals {
    wake: broadcast::Sender<bool>,
    state: watch::Sender<WorkerState>,
    bodies: mpsc::Sender<BodyRequest>,
    moves: broadcast::Sender<MoveUpdate>,
}

#[derive(Clone)]
pub(crate) struct MoveUpdate {
    folder: String,
    validity: i64,
    uid: i64,
    target: String,
    accepted: bool,
}

struct BodyRequest {
    folder: String,
    uid: u32,
    validity: Option<i64>,
    reply: oneshot::Sender<Result<String, String>>,
}

struct WorkQueue {
    wake: broadcast::Receiver<bool>,
    bodies: mpsc::Receiver<BodyRequest>,
    from_idle: Option<BodyRequest>,
    refresh: bool,
    prefetch: VecDeque<(String, i64)>,
}

impl WorkQueue {
    fn next_body(&mut self) -> Option<BodyRequest> {
        self.from_idle.take().or_else(|| self.bodies.try_recv().ok())
    }

    async fn wait_for_work(&mut self) {
        tokio::select! {
            wake = self.wake.recv() => {
                self.refresh = wake.unwrap_or(true);
            }
            body = self.bodies.recv() => self.from_idle = body,
        }
    }

    async fn wait_to_retry(&mut self, delay: Duration) {
        while let Some(request) = self.next_body() {
            let _ = request.reply.send(Err("IMAP bağlantısı yok".into()));
        }
        let retry = tokio::time::sleep(delay);
        tokio::pin!(retry);
        loop {
            tokio::select! {
                _ = &mut retry => return,
                Some(request) = self.bodies.recv() => {
                    let _ = request.reply.send(Err("IMAP bağlantısı yok".into()));
                }
            }
        }
    }
}

fn workers() -> &'static Mutex<HashMap<String, WorkerSignals>> {
    static WORKERS: OnceLock<Mutex<HashMap<String, WorkerSignals>>> = OnceLock::new();
    WORKERS.get_or_init(|| Mutex::new(HashMap::new()))
}

#[derive(Default)]
pub(crate) struct ImapIssues(Mutex<HashMap<String, String>>);

impl ImapIssues {
    pub(crate) fn get(&self, address: &str) -> Option<String> {
        self.0.lock().expect("IMAP hata kayıtları").get(address).cloned()
    }

    fn record(&self, address: &str, issue: &str) {
        self.0.lock().expect("IMAP hata kayıtları").insert(address.to_owned(), issue.to_owned());
    }

    pub(crate) fn clear(&self, address: &str) {
        self.0.lock().expect("IMAP hata kayıtları").remove(address);
    }
}

struct WorkerGuard<'a> {
    address: &'a str,
    signals: WorkerSignals,
}

impl Drop for WorkerGuard<'_> {
    fn drop(&mut self) {
        workers().lock().expect("hesap görevleri").remove(self.address);
        self.signals.state.send_replace(WorkerState::Stopped);
    }
}

pub fn poke(account: &str) {
    if let Some(worker) = workers().lock().expect("hesap görevleri").get(account) {
        let _ = worker.wake.send(false);
    }
}

pub(crate) fn request_sync(account: &str) {
    if let Some(worker) = workers().lock().expect("hesap görevleri").get(account) {
        let _ = worker.wake.send(true);
    }
}

pub(crate) fn watch_moves(account: &str) -> Option<broadcast::Receiver<MoveUpdate>> {
    workers().lock().expect("hesap görevleri").get(account).map(|worker| worker.moves.subscribe())
}

pub(crate) async fn wait_for_move(
    mut moves: broadcast::Receiver<MoveUpdate>, folder: &str, validity: i64, uid: i64, target: &str,
) -> Option<bool> {
    timeout(engine::wait(), async {
        while let Ok(update) = moves.recv().await {
            if (update.folder.as_str(), update.validity, update.uid, update.target.as_str()) == (folder, validity, uid, target) {
                return Some(update.accepted);
            }
        }
        None
    }).await.ok().flatten()
}

pub fn ask_body(account: &str, folder: &str, uid: u32) -> oneshot::Receiver<Result<String, String>> {
    ask_body_at(account, folder, uid, None)
}

pub(crate) fn ask_body_at(account: &str, folder: &str, uid: u32, validity: Option<i64>) -> oneshot::Receiver<Result<String, String>> {
    let (reply, response) = oneshot::channel();
    let running = workers().lock().expect("hesap görevleri");
    let worker = running.get(account).filter(|worker| *worker.state.borrow() == WorkerState::Active);
    if let Some(worker) = worker {
        let request = BodyRequest { folder: folder.into(), uid, validity, reply };
        if let Err(error) = worker.bodies.try_send(request) {
            let message = if matches!(error, mpsc::error::TrySendError::Full(_)) {
                "gövde sırası dolu"
            } else {
                "IMAP bağlantısı yok"
            };
            let _ = error.into_inner().reply.send(Err(message.into()));
        }
    } else {
        let _ = reply.send(Err("IMAP bağlantısı yok".into()));
    }
    response
}

pub(crate) async fn stop_account(account: &str) {
    let worker = workers().lock().expect("hesap görevleri").get(account).cloned();
    let Some(worker) = worker else { return };
    let mut state = worker.state.subscribe();
    worker.state.send_if_modified(|state| {
        if *state != WorkerState::Active { return false; }
        *state = WorkerState::Stopping;
        true
    });
    let _ = state.wait_for(|state| *state == WorkerState::Stopped).await;
}

pub(crate) fn stop_workers() {
    let running = workers().lock().expect("hesap görevleri");
    for worker in running.values() {
        worker.state.send_if_modified(|state| {
            if *state != WorkerState::Active { return false; }
            *state = WorkerState::Stopping;
            true
        });
    }
}

pub async fn start_saved(setup: &Setup, address: &str) {
    let Ok(pool) = setup.pool().await else {
        setup.imap_issues.record(address, "Yerel veritabanına ulaşılamadı.");
        return;
    };
    let Ok(book) = setup.book_with(pool.clone()) else {
        setup.imap_issues.record(address, "Yerel parola kasası açılamadı.");
        return;
    };
    let login = match book.imap_login(address).await {
        Ok(Some(login)) => login,
        Ok(None) => return,
        Err(_) => {
            setup.imap_issues.record(address, "Kayıtlı IMAP bağlantı bilgileri okunamadı. Bağlantı ayarlarını kontrol edin.");
            let _ = book.mark(address, "hatali").await;
            return;
        }
    };
    let idle = crate::config::configured_limits().map_or(60, |limits| limits.command_secs);
    hold_login(pool.clone(), setup.root(), address.to_owned(), login, Duration::from_secs(idle), &setup.imap_issues).await;
}

pub async fn hold(
    pool: PgPool,
    root: &Path,
    address: String,
    host: String,
    port: u16,
    user: String,
    password: String,
    idle_for: Duration,
) {
    let login = Login { host, port, security: Security::imap(port), user, password, oauth: None };
    let issues = ImapIssues::default();
    hold_login(pool, root, address, login, idle_for, &issues).await;
}

async fn hold_login(pool: PgPool, root: &Path, address: String, login: Login, idle_for: Duration, issues: &ImapIssues) {
    let Ok(accounts) = Setup::book_at(root, pool.clone()) else { return };
    let (wake, queued) = broadcast::channel(16);
    let (bodies, requests) = mpsc::channel(16);
    let (state, mut stop) = watch::channel(WorkerState::Active);
    let (moves, _) = broadcast::channel(64);
    let signals = WorkerSignals { wake, state, bodies, moves: moves.clone() };
    {
        let mut running = workers().lock().expect("hesap görevleri");
        match running.entry(address.clone()) {
            Entry::Occupied(_) => return,
            Entry::Vacant(entry) => { entry.insert(signals.clone()); }
        }
    }
    let _guard = WorkerGuard { address: &address, signals };
    let account = HeldAccount {
        address: &address,
        accounts,
        writes: Book::from_pool(pool.clone()),
        store: crate::mailbox::Box::from_pool(pool),
        idle_for,
        moves,
        issues,
    };
    let mut queue = WorkQueue { wake: queued, bodies: requests, from_idle: None, refresh: false, prefetch: VecDeque::new() };
    loop {
        let run = account.run(&login, &mut queue);
        tokio::select! {
            _ = stop.wait_for(|state| *state != WorkerState::Active) => return,
            result = std::panic::AssertUnwindSafe(run).catch_unwind() => if result.is_ok() { return; },
        }
        issues.record(&address, "IMAP hesabının eşitleme görevi kesildi.");
        let _ = account.accounts.mark(&address, "hatali").await;
        tokio::select! {
            _ = stop.wait_for(|state| *state != WorkerState::Active) => return,
            _ = queue.wait_to_retry(Duration::from_secs(2)) => {}
        }
    }
}

struct HeldAccount<'a> {
    address: &'a str,
    accounts: AccountBook,
    writes: Book,
    store: crate::mailbox::Box,
    idle_for: Duration,
    moves: broadcast::Sender<MoveUpdate>,
    issues: &'a ImapIssues,
}

#[derive(Clone, Copy)]
struct Selection {
    validity: i64,
    exists: u32,
    next: Option<i64>,
    modseq: Option<i64>,
}

impl HeldAccount<'_> {
    async fn run(&self, login: &Login, queue: &mut WorkQueue) {
        let mut attempt = 0;
        loop {
            let work = async {
                if self.accounts.count(self.address).await? == 0 { return Ok(()); }
                let session = session::connect_login(login).await?;
                self.connected(session, queue, &mut attempt).await
            }.await;
            match work {
                Ok(()) => return,
                Err(error) if session::imap_auth_rejected(&error) => {
                    self.issues.record(self.address, session::imap_issue(&error));
                    let _ = self.accounts.mark(self.address, "hatali").await;
                    return;
                }
                Err(error) => {
                    self.issues.record(self.address, session::imap_issue(&error));
                    tracing::debug!("IMAP bağlantısı yenilenecek: {error}");
                    let _ = self.accounts.mark(self.address, "kopuk").await;
                }
            }
            let jitter = Duration::from_millis(getrandom::u64().unwrap_or(0) % 500);
            let wait = Duration::from_secs(1 << attempt.min(6)) + jitter;
            attempt = attempt.saturating_add(1);
            queue.wait_to_retry(wait).await;
        }
    }

    async fn connected<S: ImapTransport>(
        &self,
        mut session: async_imap::Session<S>,
        queue: &mut WorkQueue,
        attempt: &mut u32,
    ) -> Result<(), String> {
        let capabilities = timeout(engine::wait(), session.capabilities()).await
            .map_err(|_| "IMAP özellikleri okunamadı".to_string())?.ok();
        let qresync = if capabilities.as_ref().is_some_and(|caps| caps.has_str("QRESYNC")) {
            engine::selected_command(&mut session, "ENABLE QRESYNC", |_| {}).await?
        } else { false };
        let batch_moves = capabilities.as_ref().is_some_and(|caps| caps.has_str("MOVE") && caps.has_str("UIDPLUS"));
        if !qresync && capabilities.as_ref().is_some_and(|caps| caps.has_str("CONDSTORE")) {
            engine::selected_command(&mut session, "ENABLE CONDSTORE", |_| {}).await?;
        }
        let special_use = capabilities.as_ref().is_some_and(|caps| caps.has_str("SPECIAL-USE"));
        match session::list_held(&mut session, special_use).await {
            Ok(folders) if !folders.is_empty() => self.accounts.save_inventory(self.address, &folders).await?,
            Ok(_) => tracing::debug!("IMAP klasör listesi boş döndü"),
            Err(error) if error == "Sunucu klasörleri listelenemedi." => tracing::debug!("{error}"),
            Err(error) => return Err(error),
        }
        let mut selection = None;
        let mut needs_pull = true;
        let _ = self.accounts.mark(self.address, "doluyor").await;
        let mut announced = false;
        loop {
            self.answer_bodies(&mut session, &mut selection, queue).await?;
            let more = self.flush_writes(&mut session, &mut selection, batch_moves).await?;
            if needs_pull {
                selection = None;
                queue.prefetch.clear();
                self.pull(&mut session, &mut selection, queue, qresync).await?;
                needs_pull = false;
            }
            if more { continue; }
            select_folder(&mut session, &mut selection, "INBOX").await?
                .ok_or_else(|| "INBOX seçilemedi".to_string())?;
            if !announced {
                self.accounts.mark(self.address, "bagli").await?;
                self.issues.clear(self.address);
                announced = true;
            }
            *attempt = 0;
            let idle = crate::config::running_limits().map_or(self.idle_for, |limits| Duration::from_secs(limits.command_secs));
            let idle = if queue.prefetch.is_empty() { idle } else { idle.min(Duration::from_secs(2)) };
            let reason = session::idle_held(&mut session, idle, queue.wait_for_work()).await?;
            needs_pull = queue.refresh || reason == session::IdleWake::Changed;
            queue.refresh = false;
            if !needs_pull && reason == session::IdleWake::Elapsed {
                if let Some((folder, validity)) = queue.prefetch.pop_front() {
                    self.prefetch(&mut session, &mut selection, queue, &folder, validity).await?;
                } else {
                    needs_pull = true;
                }
            }
        }
    }

    async fn pull<S: ImapTransport>(
        &self,
        session: &mut async_imap::Session<S>,
        selection: &mut Option<(String, Selection)>,
        queue: &mut WorkQueue,
        qresync: bool,
    ) -> Result<(), String> {
        let folders = self.accounts.folders(self.address).await?;
        let saved = folders.iter().filter(|(name, _)| !name.eq_ignore_ascii_case("INBOX")).map(|(name, _)| name.as_str());
        for folder in std::iter::once("INBOX").chain(saved) {
            self.pull_folder(session, selection, folder, Some(queue), qresync).await?;
        }
        Ok(())
    }

    async fn pull_folder<S: ImapTransport>(
        &self, session: &mut async_imap::Session<S>, selection: &mut Option<(String, Selection)>, folder: &str,
        mut queue: Option<&mut WorkQueue>, qresync: bool,
    ) -> Result<(), String> {
        let Some(selected) = select_folder(session, selection, folder).await? else { return Ok(()) };
        let account = self.address;
        let validity = selected.validity;
        let mark = self.store.sync_mark(account, folder, validity).await?;
        if mark.is_none() {
            self.store.clear_previous_validity(account, folder, validity).await?;
        }
        let (high, old_modseq) = mark.unwrap_or_default();
        let next = high.saturating_add(1);
        if selected.exists == 0 {
            let through = selected.next.map_or(i64::from(u32::MAX), |next| next - 1);
            self.store.reconcile_uids(account, folder, validity, through, &[]).await?;
            self.store.write_sync_batch(account, folder, validity, &[], high.max(selected.next.map_or(0, |next| next - 1))).await?;
            return self.store.finish_sync(account, folder, validity, selected.modseq).await;
        }

        let mut used_delta = false;
        if let (Some(old), Some(now)) = (old_modseq, selected.modseq) && now >= old {
            if now == old && qresync {
                used_delta = true;
            } else {
                let modifier = format!(" (CHANGEDSINCE {old}{})", if qresync { " VANISHED" } else { "" });
                if let Some((flags, vanished)) = engine::sync_flags(session, "1:*", &modifier).await? {
                    for rows in flags.chunks(512) {
                        self.store.reconcile_flags(account, folder, validity, rows).await?;
                    }
                    self.store.remove_vanished(account, folder, validity, &vanished).await?;
                    used_delta = true;
                }
            }
        }

        let all = if used_delta && qresync { None } else { engine::search_uids(session, "ALL").await? };
        let known = match &all {
            Some(uids) => Some(uids.iter().copied().filter(|uid| *uid >= next).collect::<Vec<_>>()),
            None if used_delta && qresync => engine::search_uids(session, &format!("UID {next}:*")).await?
                .map(|uids| uids.into_iter().filter(|uid| *uid >= next).collect()),
            None => None,
        };
        if let Some(uids) = known {
            for batch in uids.chunks(128) {
                let start = batch[0];
                let end = batch[batch.len() - 1];
                let rows = engine::sync_metadata(session, &format!("{start}:{end}"), start).await?;
                if batch.iter().any(|uid| !rows.iter().any(|row| row.uid == *uid)) {
                    return Err("IMAP künye kapsamı değişti".into());
                }
                self.store.write_sync_batch(account, folder, validity, &rows, end).await?;
                if let Some(queue) = queue.as_deref_mut() {
                    self.answer_bodies(session, selection, queue).await?;
                    select_folder(session, selection, folder).await?;
                }
            }
        } else {
            let rows = engine::sync_metadata(session, &format!("{next}:*"), next).await?;
            for batch in rows.chunks(128) {
                self.store.write_sync_batch(account, folder, validity, batch, batch[batch.len() - 1].uid).await?;
                if let Some(queue) = queue.as_deref_mut() { self.answer_bodies(session, selection, queue).await?; }
            }
        }
        self.store.write_sync_batch(account, folder, validity, &[], high).await?;
        select_folder(session, selection, folder).await?;
        if let Some(uids) = all {
            let through = selected.next.map_or_else(|| uids.last().copied().unwrap_or(0).max(high), |next| next - 1);
            self.store.reconcile_uids(account, folder, validity, through, &uids).await?;
            if !used_delta {
                for batch in uids.iter().copied().filter(|uid| *uid <= high).collect::<Vec<_>>().chunks(512) {
                    let range = format!("{}:{}", batch[0], batch[batch.len() - 1]);
                    let Some((flags, _)) = engine::sync_flags(session, &range, "").await? else {
                        return Err("IMAP bayrakları okunamadı".into());
                    };
                    self.store.reconcile_flags(account, folder, validity, &flags).await?;
                    if let Some(queue) = queue.as_deref_mut() {
                        self.answer_bodies(session, selection, queue).await?;
                        select_folder(session, selection, folder).await?;
                    }
                }
            }
        } else if !used_delta && high > 0 {
            if let Some((flags, _)) = engine::sync_flags(session, &format!("1:{high}"), "").await? {
                for batch in flags.chunks(512) { self.store.reconcile_flags(account, folder, validity, batch).await?; }
            }
        }
        self.store.finish_sync(account, folder, validity, selected.modseq).await?;
        if let Some(queue) = queue {
            self.answer_bodies(session, selection, queue).await?;
            self.prefetch(session, selection, queue, folder, validity).await?;
        }
        Ok(())
    }

    async fn prefetch<S: ImapTransport>(
        &self, session: &mut async_imap::Session<S>, selection: &mut Option<(String, Selection)>,
        queue: &mut WorkQueue, folder: &str, validity: i64,
    ) -> Result<(), String> {
        let pending = self.store.pending_bodies(self.address, folder, validity).await?;
        let mut wrote = 0;
        for uid in pending {
            if self.download_body(session, selection, folder, validity, uid).await?.is_some() { wrote += 1; }
            self.answer_bodies(session, selection, queue).await?;
        }
        if wrote == 8 { queue.prefetch.push_back((folder.to_owned(), validity)); }
        Ok(())
    }

    async fn answer_bodies<S: ImapTransport>(
        &self,
        session: &mut async_imap::Session<S>,
        selection: &mut Option<(String, Selection)>,
        queue: &mut WorkQueue,
    ) -> Result<(), String> {
        while let Some(BodyRequest { folder, uid, validity, reply }) = queue.next_body() {
            if reply.is_closed() { continue; }
            let uid = i64::from(uid);
            let letter = self.store.open_letter_at(self.address, &folder, uid, validity).await?;
            let Some(letter) = letter else {
                let _ = reply.send(Err("künye yok".into()));
                continue;
            };
            if !letter.body.is_empty() && !engine::body_can_retry(&letter.body) {
                let _ = reply.send(Ok(letter.body));
                continue;
            }
            if letter.validity <= 0 {
                let _ = reply.send(Err("klasör değişti".into()));
                continue;
            }
            match self.download_body(session, selection, &folder, letter.validity, uid).await {
                Ok(body) => { let _ = reply.send(body.ok_or_else(|| "gövde yok".into())); }
                Err(error) => {
                    let _ = reply.send(Err(error.clone()));
                    return Err(error);
                }
            }
        }
        Ok(())
    }

    async fn download_body<S: ImapTransport>(
        &self,
        session: &mut async_imap::Session<S>,
        selection: &mut Option<(String, Selection)>,
        folder: &str,
        validity: i64,
        uid: i64,
    ) -> Result<Option<String>, String> {
        let selected = select_folder(session, selection, folder).await?;
        if !selected.is_some_and(|selected| selected.validity == validity) { return Ok(None); }
        let Some(body) = engine::body_selected(session, uid).await? else { return Ok(None) };
        let written = self.store.body_with_parts(self.address, folder, validity, uid, &body.html, &body.parts).await?;
        Ok((written != 0).then_some(body.html))
    }

    async fn flush_writes<S: ImapTransport>(
        &self,
        session: &mut async_imap::Session<S>,
        selection: &mut Option<(String, Selection)>,
        batch_moves: bool,
    ) -> Result<bool, String> {
        let batch = self.writes.queued_writes(self.address).await?;
        let more = batch.len() == 32;
        if batch_moves && let Some((folder, validity, _, pending)) = batch.first()
            && let Some(target) = pending.strip_prefix("move:") && batch.len() > 1
            && batch.iter().all(|(name, generation, _, operation)| (name, generation, operation) == (folder, validity, pending))
        {
            let uids: Vec<_> = batch.iter().map(|(_, _, uid, _)| *uid).collect();
            self.flush_move_batch(session, selection, folder, *validity, target, pending, &uids).await?;
            return Ok(more);
        }
        let mut targets = HashMap::new();
        let mut refresh_targets = std::collections::BTreeSet::new();
        let mut batch = batch.into_iter().peekable();
        while let Some((folder, validity, uid, pending)) = batch.next() {
            let target = pending.strip_prefix("move:");
            let report_move = |accepted| {
                if let Some(target) = target {
                    let _ = self.moves.send(MoveUpdate {
                        folder: folder.clone(), validity, uid, target: target.to_string(), accepted,
                    });
                }
            };
            let target_exists = match target {
                Some(target) => match targets.get(target) {
                    Some(exists) => *exists,
                    None => {
                        let exists = select_folder(session, selection, target).await?.is_some();
                        targets.insert(target.to_owned(), exists);
                        exists
                    }
                },
                None => true,
            };
            let source = select_folder(session, selection, &folder).await?;
            if !target_exists || !source.is_some_and(|source| source.validity == validity) {
                if target.is_some() {
                    let reason = if !target_exists { "hedef klasör seçilemedi" } else { "kaynak klasör veya UIDVALIDITY değişti" };
                    tracing::warn!("IMAP taşıması durduruldu: {reason}");
                }
                self.writes.clear_queued(self.address, &folder, validity, uid, &pending).await?;
                report_move(false);
                continue;
            }
            let mut writer = SelectedWriter(session);
            if matches!(pending.as_str(), "seen" | "-seen")
                && batch.peek().is_some_and(|(name, generation, _, operation)| (name, *generation, operation) == (&folder, validity, &pending))
            {
                let mut uids = vec![uid];
                while let Some((_, _, next, _)) = batch.next_if(|(name, generation, _, operation)| {
                    (name, *generation, operation) == (&folder, validity, &pending)
                }) {
                    uids.push(next);
                }
                let add = pending == "seen";
                if !engine::store_seen_batch_on(&mut writer, &self.writes, self.address, &folder, validity, &uids, add).await? {
                    for uid in uids {
                        match engine::store_flag_on(&mut writer, &self.writes, self.address, &folder, validity, uid, Flag::Seen, add).await {
                            Ok(()) => {}
                            Err(error) if error == "bayrak reddedildi" => {}
                            Err(error) => return Err(error),
                        }
                    }
                }
                continue;
            }
            let result = match target {
                Some(target) => {
                    // Taşımadan önce, henüz onaylanmamış yerel bayrakları kaynak UID'ye uygula.
                    if let Some((local, confirmed)) = self.store.moving_flags(self.address, &folder, validity, uid).await? {
                        for (name, flag) in [("seen", Flag::Seen), ("flagged", Flag::Flagged)] {
                            let add = local.split(',').any(|value| value == name);
                            if add == confirmed.split(',').any(|value| value == name) { continue; }
                            match engine::store_flag_on(&mut writer, &self.writes, self.address, &folder, validity, uid, flag, add).await {
                                Ok(()) => {}
                                Err(error) if error == "bayrak reddedildi" => {}
                                Err(error) => return Err(error),
                            }
                        }
                    }
                    engine::move_queued_on(&mut writer, &self.store, self.address, &folder, validity, uid, target).await
                }
                None if pending == "drop" => engine::remove_on(&mut writer, &self.store, self.address, &folder, validity, uid).await.map(|_| false),
                None => {
                    for change in pending.split(',') {
                        let (flag, add) = match change {
                            "seen" => (Flag::Seen, true),
                            "-seen" => (Flag::Seen, false),
                            "flagged" => (Flag::Flagged, true),
                            "-flagged" => (Flag::Flagged, false),
                            _ => continue,
                        };
                        match engine::store_flag_on(&mut writer, &self.writes, self.address, &folder, validity, uid, flag, add).await {
                            Ok(()) => {}
                            Err(error) if error == "bayrak reddedildi" => {}
                            Err(error) => return Err(error),
                        }
                    }
                    continue;
                }
            };
            match result {
                Ok(refresh) => {
                    if refresh && let Some(target) = target {
                        refresh_targets.insert(target.to_owned());
                    }
                    report_move(true);
                }
                Err(error) if error == "taşıma reddedildi" || error == "silme reddedildi" => {
                    if target.is_some() { tracing::warn!("Posta sunucusu UID MOVE komutunu reddetti"); }
                    self.writes.clear_queued(self.address, &folder, validity, uid, &pending).await?;
                    report_move(false);
                }
                Err(error) => return Err(error),
            }
        }
        for target in refresh_targets {
            self.pull_folder(session, selection, &target, None, false).await?;
        }
        Ok(more)
    }

    async fn flush_move_batch<S: ImapTransport>(
        &self, session: &mut async_imap::Session<S>, selection: &mut Option<(String, Selection)>,
        folder: &str, validity: i64, target: &str, pending: &str, uids: &[i64],
    ) -> Result<(), String> {
        let account = self.address;
        let target_exists = select_folder(session, selection, target).await?.is_some();
        let source = select_folder(session, selection, folder).await?;
        let report = |uid, accepted| {
            let _ = self.moves.send(MoveUpdate { folder: folder.into(), validity, uid, target: target.into(), accepted });
        };
        if !target_exists || !source.is_some_and(|source| source.validity == validity) {
            for &uid in uids {
                self.writes.clear_queued(account, folder, validity, uid, pending).await?;
                report(uid, false);
            }
            return Ok(());
        }
        let mut writer = SelectedWriter(session);
        for &uid in uids {
            if let Some((local, confirmed)) = self.store.moving_flags(account, folder, validity, uid).await? {
                for flag in [Flag::Seen, Flag::Flagged] {
                    let name = flag.as_str();
                    let add = local.split(',').any(|value| value == name);
                    if add == confirmed.split(',').any(|value| value == name) { continue; }
                    match engine::store_flag_on(&mut writer, &self.writes, account, folder, validity, uid, flag, add).await {
                        Ok(()) => {}
                        Err(error) if error == "bayrak reddedildi" => {}
                        Err(error) => return Err(error),
                    }
                }
            }
        }
        let (accepted, receipts) = writer.move_batch(uids, target).await?;
        let unconfirmed: Vec<_> = uids.iter().copied().filter(|uid| !receipts.contains_key(uid)).collect();
        let present = if unconfirmed.is_empty() { Some(Vec::new()) } else {
            engine::search_uids(session, &format!("UID {}", engine::uid_set(&unconfirmed))).await?
        };
        let mut refresh = false;
        for &uid in uids {
            if let Some(&receipt) = receipts.get(&uid) {
                self.store.finish_move(account, folder, validity, uid, target, Some(receipt), Some(pending)).await?;
                report(uid, true);
            } else if let Some(present) = &present {
                if present.binary_search(&uid).is_err() {
                    self.store.finish_move(account, folder, validity, uid, target, None, Some(pending)).await?;
                    refresh = true;
                    report(uid, accepted);
                } else {
                    self.writes.clear_queued(account, folder, validity, uid, pending).await?;
                    report(uid, false);
                }
            }
        }
        if present.is_none() { return Err("toplu taşıma sonucu doğrulanamadı".into()); }
        if refresh { self.pull_folder(session, selection, target, None, false).await?; }
        Ok(())
    }
}

async fn select_folder<S: ImapTransport>(
    session: &mut async_imap::Session<S>,
    selected: &mut Option<(String, Selection)>,
    folder: &str,
) -> Result<Option<Selection>, String> {
    if let Some((name, info)) = selected && name == folder {
        return Ok(Some(*info));
    }
    *selected = None;
    let mailbox = match timeout(engine::wait(), session.select(session::encode_utf7(folder))).await
        .map_err(|_| "süre doldu".to_string())? {
        Ok(mailbox) => mailbox,
        Err(async_imap::error::Error::No(_) | async_imap::error::Error::Bad(_)) => return Ok(None),
        Err(_) => return Err("klasör seçilemedi".to_string()),
    };
    let validity = mailbox.uid_validity.filter(|validity| *validity != 0)
        .ok_or_else(|| "uidvalidity yok".to_string())?;
    let info = Selection {
        validity: i64::from(validity),
        exists: mailbox.exists,
        next: mailbox.uid_next.map(i64::from),
        modseq: mailbox.highest_modseq.and_then(|value| i64::try_from(value).ok()),
    };
    *selected = Some((folder.to_string(), info));
    Ok(Some(info))
}

pub async fn keep_account(
    url: &str,
    root: &std::path::Path,
    address: String,
    host: String,
    port: u16,
    user: String,
    password: String,
    idle_for: Duration,
) {
    keep_account_with(Arc::new(Setup::open(url, root)), address, host, port, user, password, idle_for).await;
}

pub async fn keep_account_with(
    setup: Arc<Setup>,
    address: String,
    host: String,
    port: u16,
    user: String,
    password: String,
    idle_for: Duration,
) {
    let mut attempt = 0u32;
    loop {
        let step = turn(&setup, &address, &host, port, &user, &password, idle_for);
        match futures_util::FutureExt::catch_unwind(std::panic::AssertUnwindSafe(step)).await {
            Err(_) => {
                mark_fault(&setup, &address).await;
                return;
            }
            Ok(Work::Auth) => {
                mark_fault(&setup, &address).await;
                return;
            }
            Ok(Work::Panic) => {}
            Ok(Work::Idle) => attempt = 0,
        }
        let wait = retry_after(Cause::Network, Duration::from_secs(1), attempt, Duration::from_millis(50))
            .unwrap_or(Duration::from_secs(1));
        attempt = attempt.saturating_add(1);
        tokio::time::sleep(wait).await;
    }
}

async fn turn(
    setup: &Arc<Setup>,
    address: &str,
    host: &str,
    port: u16,
    user: &str,
    password: &str,
    idle_for: Duration,
) -> Work {
    match crate::session::Session::new(address).inbox_count(host, port, user, password, false).await {
        Err(text) if text.contains("giriş olmadı") => return Work::Auth,
        Err(_) => return Work::Panic,
        Ok(_) => {}
    }
    let pull_host = host.to_string();
    let pull_user = user.to_string();
    let pull_pass = password.to_string();
    let pull_account = address.to_string();
    let setup = Arc::clone(setup);
    let command = tokio::spawn(async move {
        if let Ok(store) = setup.mailbox().await {
            let pulled = if port == 993 {
                crate::engine::pull_tls(&pull_host, port, &pull_user, &pull_pass, &pull_account, &store).await
            } else {
                crate::engine::pull_inbox(&pull_host, port, &pull_user, &pull_pass, &pull_account, &store).await
            };
            if pulled.is_ok() {
                let _ = crate::engine::pull_bodies_in(&pull_host, port, &pull_user, &pull_pass, &pull_account, &store, "INBOX").await;
                if let Ok(book) = setup.book().await {
                    if let Ok(folders) = book.folders(&pull_account).await {
                        for (name, _) in folders {
                            if name.eq_ignore_ascii_case("INBOX") { continue; }
                            let _ = crate::engine::pull_folder(&pull_host, port, &pull_user, &pull_pass, &pull_account, &store, &name).await;
                            let _ = crate::engine::pull_bodies_in(&pull_host, port, &pull_user, &pull_pass, &pull_account, &store, &name).await;
                        }
                    }
                }
            }
        }
    });
    let watched = crate::session::Session::new(address).watch_idle(host, port, user, password, idle_for, 1).await;
    let limit = if idle_for.is_zero() { Duration::from_secs(1) } else { idle_for };
    if tokio::time::timeout(limit, command).await.is_err() {
        return Work::Panic;
    }
    match watched {
        Ok(_) => Work::Idle,
        Err(text) if text.contains("giriş olmadı") => Work::Auth,
        Err(_) => Work::Panic,
    }
}

async fn mark_fault(setup: &Setup, address: &str) {
    if let Ok(book) = setup.book().await {
        let _ = book.mark(address, "hatali").await;
    }
}

pub fn retry_after(cause: Cause, base: Duration, attempt: u32, jitter: Duration) -> Option<Duration> {
    match cause {
        Cause::Auth => None,
        Cause::Network => {
            let grown = base.saturating_mul(1 << attempt.min(16));
            Some(grown + jitter)
        }
    }
}
