use std::path::Path;
use std::sync::{Arc, Once};
use std::time::Duration;

use tokio::sync::{oneshot, watch};
use tokio::task::{JoinHandle, JoinSet};

use crate::config::Limits;
use crate::locale::{Language, operator_language};
use crate::setup::Setup;

pub struct Runtime {
    stop: Option<oneshot::Sender<()>>,
    worker: JoinHandle<()>,
}

impl Runtime {
    pub async fn shutdown(mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if tokio::time::timeout(Duration::from_secs(8), &mut self.worker)
            .await
            .is_err()
        {
            self.worker.abort();
            let _ = (&mut self.worker).await;
        }
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        self.worker.abort();
    }
}

pub async fn start(setup: Arc<Setup>, path: &Path, limits: Limits) -> Result<Runtime, String> {
    start_in(setup, path, limits, operator_language()).await
}

pub async fn start_in(setup: Arc<Setup>, path: &Path, limits: Limits, language: Language) -> Result<Runtime, String> {
    let window = Duration::from_secs(limits.connect_secs);
    crate::config::set_running_limits(path, limits);
    static LOG: Once = Once::new();
    LOG.call_once(crate::log::init);

    let mut tasks = JoinSet::new();
    let mut queue = None;
    if matches!(tokio::time::timeout(window, setup.pool()).await, Ok(Ok(_))) {
        match start_workers(&setup, window, &mut tasks).await {
            Ok(started) => {
                setup.workers_started();
                queue = Some(started);
            }
            Err(issue @ (StartupIssue::Schema | StartupIssue::VaultInvalid | StartupIssue::VaultMissing)) => {
                issue.warn(language);
                return Err(issue.description(language).into());
            }
            Err(issue) => issue.warn(language),
        }
    }
    let (stop, mut shutdown) = oneshot::channel();
    let worker = tokio::spawn(async move {
        let queue = match queue {
            Some(queue) => queue,
            None => loop {
                let attempt = tokio::select! {
                    _ = &mut shutdown => return,
                    attempt = start_workers(&setup, window, &mut tasks) => attempt,
                };
                match attempt {
                    Ok(queue) => {
                        setup.workers_started();
                        break queue;
                    }
                    Err(issue) => issue.warn(language),
                }
                tokio::select! {
                    _ = &mut shutdown => return,
                    _ = tokio::time::sleep(Duration::from_secs(2)) => {}
                }
            },
        };
        let pulse = Arc::clone(&setup);
        tasks.spawn(async move {
            loop {
                match crate::log::pulse_with_in(&pulse, language).await {
                    Ok(line) => tracing::info!("{line}"),
                    Err(error) => tracing::debug!("{error}"),
                }
                tokio::time::sleep(Duration::from_secs(60)).await;
            }
        });
        let (queue_stop, queue_signal) = watch::channel(false);
        let sending = queue.work_until(setup, queue_signal);
        tokio::pin!(sending);
        tokio::select! {
            _ = &mut shutdown => {
                let _ = queue_stop.send(true);
                tasks.shutdown().await;
                crate::schedule::stop_workers();
                let _ = tokio::time::timeout(Duration::from_secs(5), sending).await;
            }
            _ = &mut sending => {}
        }
    });
    Ok(Runtime {
        stop: Some(stop),
        worker,
    })
}

enum StartupIssue {
    Database,
    Schema,
    VaultInvalid,
    VaultMissing,
    Workers,
}

impl StartupIssue {
    fn fields(&self) -> (&'static str, &'static str) {
        match self {
            Self::Database => ("db_connect_failed", "operator-db-connect"),
            Self::Schema => ("db_schema_incompatible", "operator-schema-incompatible"),
            Self::VaultInvalid => ("vault_invalid", "operator-vault-invalid"),
            Self::VaultMissing => ("vault_missing", "operator-vault-missing"),
            Self::Workers => ("workers_start_failed", "operator-workers-start"),
        }
    }

    fn description(&self, language: Language) -> &'static str {
        language.ui(self.fields().1)
    }

    fn warn(&self, language: Language) {
        let (code, key) = self.fields();
        tracing::warn!("event={code} {}", language.ui(key));
    }
}

async fn validate_vault(setup: &Setup) -> Result<(), StartupIssue> {
    let data = setup.root();
    if data.join("db.pass").is_file() {
        setup
            .take_db_pass(true)
            .await
            .map_err(|_| StartupIssue::VaultInvalid)?;
    } else if data.join("db.vault").is_file() {
        setup
            .db_secret()
            .await
            .map_err(|_| StartupIssue::VaultInvalid)?;
    } else if !data.join("key").is_file() {
        return Err(StartupIssue::VaultMissing);
    }
    Ok(())
}

async fn start_workers(
    setup: &Arc<Setup>,
    window: Duration,
    tasks: &mut JoinSet<()>,
) -> Result<crate::outbound::Queue, StartupIssue> {
    let pool = setup.pool().await.map_err(|_| StartupIssue::Database)?.clone();
    let schema: Option<i64> = sqlx::query_scalar("select max(version) from schema_version")
        .fetch_one(&pool)
        .await
        .map_err(|error| match error.as_database_error().and_then(|error| error.code()).as_deref() {
            Some("42P01") => StartupIssue::Schema,
            _ => StartupIssue::Database,
        })?;
    if schema != Some(crate::schema::VERSION) {
        return Err(StartupIssue::Schema);
    }
    validate_vault(setup).await?;
    let book = setup.book_with(pool.clone()).map_err(|_| StartupIssue::VaultInvalid)?;
    let boxes = book.mailboxes().await.map_err(|_| StartupIssue::Workers)?;
    let outbox = setup.root().join("outbox");
    let queue = crate::outbound::Queue::from_pool(pool.clone(), &outbox).map_err(|_| StartupIssue::Workers)?;
    queue.recover().await.map_err(|_| StartupIssue::Workers)?;
    let search = crate::mailbox::Box::from_pool(pool);
    tasks.spawn(async move {
        loop {
            let wait = match search.prepare_search().await {
                Ok(0) => 60,
                Ok(_) => 1,
                Err(error) => {
                    tracing::debug!("{error}");
                    60
                }
            };
            tokio::time::sleep(Duration::from_secs(wait)).await;
        }
    });
    let delays = crate::schedule::startup_delays(boxes.len(), window, || {
        let mut bytes = [0u8; 8];
        let _ = getrandom::fill(&mut bytes);
        u64::from_le_bytes(bytes)
    });
    for ((address, _, _, _), delay) in boxes.into_iter().zip(delays) {
        let setup = Arc::clone(setup);
        tasks.spawn(async move {
            tokio::time::sleep(delay).await;
            crate::schedule::start_saved(&setup, &address).await;
        });
    }
    Ok(queue)
}
