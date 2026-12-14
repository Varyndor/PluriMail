// Bu dosyaya uygulanan AGPL-3.0 ek koşulları depo kökündeki NOTICE.md dosyasındadır.

use sqlx::{PgPool, Row};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::accounts::USABLE_MAPPINGS;

pub(crate) const SEARCH_DOCUMENT: &str = "(sender || E'\\n' || subject || E'\\n' || preview || E'\\n' || search_body)";

fn sent_iso(column: &str) -> String {
    format!(r#"case when extract(year from {column}) between 1 and 9999
                     and extract(year from {column} at time zone 'UTC') between 1 and 9999
                then to_char({column} at time zone 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"')
           end as sent_iso"#)
}

const VISIBLE_MAIL: &str = "
    with visible_mail as not materialized (
        select m.*,
               m.folder as visible_folder, m.uidvalidity as visible_validity
        from message_text m
        left join mail_row r using (account, folder, uidvalidity, uid)
        where r.pending is distinct from 'drop'
          and (r.pending is null or r.pending not like 'move:%')
        union all
        select m.*, substr(r.pending, 6) as visible_folder, -m.uidvalidity as visible_validity
        from mail_row r
        join message_text m using (account, folder, uidvalidity, uid)
        where r.pending like 'move:%'
          and not exists (
              select 1 from message_text target
              where target.account = m.account and target.folder = substr(r.pending, 6) and target.uid = m.uid
          )
    )";

fn incoming_mail() -> String {
    format!("exists (select 1 {USABLE_MAPPINGS} where a.address = v.account and f.path = v.visible_folder and lf.role = 'inbox')")
}

#[derive(serde::Deserialize, serde::Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ReadLetter {
    #[serde(rename = "hesap")]
    pub account: String,
    #[serde(rename = "klasor")]
    pub folder: String,
    #[serde(rename = "gecerlilik")]
    pub validity: i64,
    #[serde(rename = "mektup")]
    pub uid: i64,
}

pub(crate) enum ReadScope<'a> {
    Selected(&'a [ReadLetter]),
    Folder { account: &'a str, local_id: i64 },
    Inboxes,
}

/// Selects local folders either by their record name or account-local id.
#[derive(Clone, Copy)]
enum FolderKeys<'a> {
    Names(&'a [&'a str]),
    Ids(&'a [i64]),
}

pub(crate) struct ReadChange {
    pub count: i64,
    pub snapshot: String,
    pub accounts: Vec<String>,
    pub includes_open: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub(crate) enum BodyState {
    Content,
    TooLarge,
    Unreadable,
}

impl BodyState {
    pub(crate) const TOO_LARGE_HTML: &str = "<p>İleti gövdesi boyut sınırını aşıyor.</p>";
    pub(crate) const UNREADABLE_HTML: &str = "<p>Bu iletinin okunabilir metin bölümü yok.</p>";

    pub(crate) fn resolve(saved: Option<Self>, body: &str) -> Option<Self> {
        saved.or_else(|| match body {
            "" => None,
            Self::TOO_LARGE_HTML => Some(Self::TooLarge),
            Self::UNREADABLE_HTML => Some(Self::Unreadable),
            _ => Some(Self::Content),
        })
    }

    pub(crate) fn is_warning(self) -> bool {
        matches!(self, Self::TooLarge | Self::Unreadable)
    }

    fn warning_sql(row: &str, too_large: usize) -> String {
        let unreadable = too_large + 1;
        format!("(case when {row}.body_state is null then {row}.body in (${too_large}, ${unreadable})
                      else {row}.body_state in ('too_large', 'unreadable') end)")
    }
}

#[derive(sqlx::FromRow)]
pub struct LetterHead {
    pub validity: i64,
    pub sender: String,
    pub subject: String,
    pub flags: String,
    pub recipients: String,
    pub copies: String,
    pub body: String,
    body_state: Option<BodyState>,
    pub parts: Option<String>,
    pub load_images: bool,
    pub sent: String,
    pub sent_iso: Option<String>,
}

impl LetterHead {
    pub(crate) fn body_state(&self) -> Option<BodyState> {
        BodyState::resolve(self.body_state, &self.body)
    }
}

#[derive(sqlx::FromRow)]
pub struct ListedLetter {
    pub account: String,
    pub uid: i64,
    pub sender: String,
    pub subject: String,
    pub sent: String,
    pub sent_iso: Option<String>,
    pub flags: String,
    pub validity: i64,
    pub folder: String,
    pub preview: String,
}

#[derive(serde::Serialize)]
pub(crate) struct SyncLetter {
    pub uid: i64,
    pub sender: String,
    pub subject: String,
    pub sent: String,
    pub flags: Option<String>,
    pub message_id: String,
    #[serde(rename = "refs")]
    pub references: String,
    pub recipients: String,
    pub copies: String,
}

#[derive(serde::Serialize)]
pub(crate) struct RemoteFlags {
    pub uid: i64,
    pub flags: Option<String>,
}

pub struct ListedPage {
    pub rows: Vec<ListedLetter>,
    pub page: i64,
    pub pages: i64,
}

pub struct Box {
    pool: PgPool,
    unread: Option<Arc<UnreadCache>>,
}

type FolderCounts = Vec<(String, i64)>;
pub(crate) type UnreadCache = Mutex<HashMap<String, (i64, FolderCounts)>>;

pub(crate) enum LocalEditError {
    Missing,
    Conflict,
    Database,
}

impl From<sqlx::Error> for LocalEditError {
    fn from(_: sqlx::Error) -> Self {
        Self::Database
    }
}

async fn apply_remote_flags(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, account: &str, folder: &str, validity: i64, data: &str) -> Result<(), String> {
    sqlx::query(
        "with remote as (
             select uid, flags from jsonb_to_recordset($4::jsonb) as r(uid bigint, flags text) where flags is not null
         ), confirmed as (
             update mail_row r set flags = f.flags from remote f
             where r.account = $1 and r.folder = $2 and r.uidvalidity = $3 and r.uid = f.uid
               and r.pending <> 'drop' and r.pending not like 'move:%' and r.flags is distinct from f.flags
         ), visible as (
             select f.uid, concat_ws(',',
                 case when 'seen' = any(p.ops) or ('-seen' <> all(p.ops) and 'seen' = any(p.remote)) then 'seen' end,
                 case when 'flagged' = any(p.ops) or ('-flagged' <> all(p.ops) and 'flagged' = any(p.remote)) then 'flagged' end
             ) as flags
             from remote f left join mail_row r on r.account = $1 and r.folder = $2 and r.uidvalidity = $3 and r.uid = f.uid
             cross join lateral (select string_to_array(coalesce(r.pending, ''), ',') as ops,
                                        string_to_array(f.flags, ',') as remote) p
             where coalesce(r.pending, '') <> 'drop' and coalesce(r.pending, '') not like 'move:%'
         ) update message_text m set flags = v.flags from visible v
         where m.account = $1 and m.folder = $2 and m.uidvalidity = $3 and m.uid = v.uid and m.flags is distinct from v.flags",
    ).bind(account).bind(folder).bind(validity).bind(data).execute(&mut **tx).await
        .map_err(|_| "uzak bayraklar yazılamadı".to_string())?;
    Ok(())
}

fn escape_like(word: &str) -> String {
    word.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

impl Box {
    pub async fn open(url: &str) -> Result<Self, String> {
        let pool = crate::db::pool(url)
            .await
            .map_err(|_| "veritabanına bağlanılamadı".to_string())?;
        Ok(Self::from_pool(pool))
    }

    pub fn from_pool(pool: PgPool) -> Self {
        Self { pool, unread: None }
    }

    pub(crate) fn cached(pool: PgPool, unread: Arc<UnreadCache>) -> Self {
        Self { pool, unread: Some(unread) }
    }

    pub async fn prepare_search(&self) -> Result<usize, String> {
        type Missing = (String, String, i64, i64, String, String, Option<BodyState>);
        let missing: Vec<Missing> = sqlx::query_as(
            "select account, folder, uidvalidity, uid, xmin::text, body, body_state from message_text
             where ready and search_body is null order by account, folder, uidvalidity, uid limit 8",
        ).fetch_all(&self.pool).await.map_err(|_| "eski arama metni okunamadı".to_string())?;
        let count = missing.len();
        let rows = tokio::task::spawn_blocking(move || missing.into_iter().map(|(account, folder, validity, uid, version, body, state)| {
            let text = if BodyState::resolve(state, &body).is_some_and(BodyState::is_warning) {
                String::new()
            } else {
                crate::html::text_preview(&body)
            };
            (account, folder, validity, uid, version, text)
        }).collect::<Vec<_>>()).await.map_err(|_| "arama metni hazırlanamadı".to_string())?;
        for (account, folder, validity, uid, version, text) in rows {
            sqlx::query("update message_text set search_body = $6 where account = $1 and folder = $2 and uidvalidity = $3
                         and uid = $4 and xmin::text = $5 and search_body is null")
                .bind(account).bind(folder).bind(validity).bind(uid).bind(version).bind(text).execute(&self.pool).await
                .map_err(|_| "arama metni yazılamadı".to_string())?;
        }
        Ok(count)
    }

    pub(crate) async fn sync_mark(&self, account: &str, folder: &str, validity: i64) -> Result<Option<(i64, Option<i64>)>, String> {
        sqlx::query_as("select forward, modseq from folder_mark where account = $1 and folder = $2 and uidvalidity = $3 and confirmed")
            .bind(account).bind(folder).bind(validity).fetch_optional(&self.pool).await
            .map_err(|_| "eşitleme işareti okunamadı".into())
    }

    pub(crate) async fn finish_sync(&self, account: &str, folder: &str, validity: i64, modseq: Option<i64>) -> Result<(), String> {
        sqlx::query("update folder_mark set modseq = $4 where account = $1 and folder = $2 and uidvalidity = $3")
            .bind(account).bind(folder).bind(validity).bind(modseq).execute(&self.pool).await
            .map(|_| ()).map_err(|_| "eşitleme durumu yazılamadı".into())
    }

    pub(crate) async fn write_sync_batch(&self, account: &str, folder: &str, validity: i64, rows: &[SyncLetter], high: i64) -> Result<(), String> {
        let mut tx = self.edit_account(account).await.map_err(|_| "eşitleme yazılamadı".to_string())?;
        if !rows.is_empty() {
            let data = serde_json::to_string(rows).map_err(|_| "künye hazırlanamadı".to_string())?;
            sqlx::query(
                "insert into message_text (account, folder, uidvalidity, uid, sender, subject, preview, body, ready,
                     sent_at, flags, message_id, references_header, thread_id, recipients, copies)
                 select $1, $2, $3, uid, sender, subject, '', '', false,
                        nullif(sent, '')::timestamptz, coalesce(flags, ''), message_id, refs,
                        coalesce(substring(refs from '<[^<>]+>'), message_id), recipients, copies
                 from jsonb_to_recordset($4::jsonb) as a(uid bigint, sender text, subject text, sent text,
                     flags text, message_id text, refs text, recipients text, copies text)
                 on conflict (account, folder, uidvalidity, uid) do update set
                     sender = excluded.sender, subject = excluded.subject, sent_at = excluded.sent_at,
                     message_id = excluded.message_id, references_header = excluded.references_header,
                     thread_id = excluded.thread_id, recipients = excluded.recipients, copies = excluded.copies",
            ).bind(account).bind(folder).bind(validity).bind(&data).execute(&mut *tx).await
                .map_err(|error| { tracing::debug!(%error, "künye grubu yazılamadı"); "künye grubu yazılamadı".to_string() })?;
            apply_remote_flags(&mut tx, account, folder, validity, &data).await?;
        }
        sqlx::query(
            "insert into folder_mark (account, folder, uidvalidity, forward, back, point, confirmed) values ($1,$2,$3,$4,0,0,true)
             on conflict (account, folder, uidvalidity) do update set confirmed = true,
                 forward = case when folder_mark.confirmed then greatest(folder_mark.forward, excluded.forward) else excluded.forward end",
        ).bind(account).bind(folder).bind(validity).bind(high).execute(&mut *tx).await
            .map_err(|_| "eşitleme işareti yazılamadı".to_string())?;
        tx.commit().await.map_err(|_| "eşitleme yazılamadı".into())
    }

    pub(crate) async fn reconcile_uids(&self, account: &str, folder: &str, validity: i64, through: i64, present: &[i64]) -> Result<(), String> {
        let mut tx = self.edit_account(account).await.map_err(|_| "klasör uzlaştırılamadı".to_string())?;
        for statement in [
            "delete from mail_row r where account = $1 and folder = $2 and uidvalidity = $3 and uid <= $4
                and not exists (select 1 from unnest($5::bigint[]) remote(uid) where remote.uid = r.uid)",
            "delete from message_text m where account = $1 and folder = $2 and uidvalidity = $3 and uid <= $4
                and not exists (select 1 from unnest($5::bigint[]) remote(uid) where remote.uid = m.uid)",
        ] {
            sqlx::query(statement).bind(account).bind(folder).bind(validity).bind(through).bind(present)
                .execute(&mut *tx).await.map_err(|_| "klasör uzlaştırılamadı".to_string())?;
        }
        tx.commit().await.map_err(|_| "klasör uzlaştırılamadı".into())
    }

    pub(crate) async fn remove_vanished(&self, account: &str, folder: &str, validity: i64, ranges: &[(i64, i64)]) -> Result<(), String> {
        if ranges.is_empty() { return Ok(()); }
        let (start, end): (Vec<_>, Vec<_>) = ranges.iter().copied().unzip();
        let mut tx = self.edit_account(account).await.map_err(|_| "silinenler yazılamadı".to_string())?;
        for statement in [
            "delete from mail_row r using unnest($4::bigint[], $5::bigint[]) as d(first_uid,last_uid)
                where r.account = $1 and r.folder = $2 and r.uidvalidity = $3 and r.uid between d.first_uid and d.last_uid",
            "delete from message_text m using unnest($4::bigint[], $5::bigint[]) as d(first_uid,last_uid)
                where m.account = $1 and m.folder = $2 and m.uidvalidity = $3 and m.uid between d.first_uid and d.last_uid",
        ] {
            sqlx::query(statement).bind(account).bind(folder).bind(validity).bind(&start).bind(&end)
                .execute(&mut *tx).await.map_err(|_| "silinenler yazılamadı".to_string())?;
        }
        tx.commit().await.map_err(|_| "silinenler yazılamadı".into())
    }

    pub(crate) async fn reconcile_flags(&self, account: &str, folder: &str, validity: i64, rows: &[RemoteFlags]) -> Result<(), String> {
        if rows.is_empty() { return Ok(()); }
        let data = serde_json::to_string(rows).map_err(|_| "bayraklar hazırlanamadı".to_string())?;
        let mut tx = self.edit_account(account).await.map_err(|_| "bayraklar uzlaştırılamadı".to_string())?;
        apply_remote_flags(&mut tx, account, folder, validity, &data).await?;
        tx.commit().await.map_err(|_| "bayraklar uzlaştırılamadı".into())
    }

    pub async fn put_meta(
        &self,
        account: &str,
        folder: &str,
        validity: i64,
        uid: i64,
        sender: &str,
        subject: &str,
        preview: &str,
    ) -> Result<(), String> {
        sqlx::query(
            "insert into message_text
                (account, folder, uidvalidity, uid, sender, subject, preview, body, ready)
             values ($1, $2, $3, $4, $5, $6, $7, '', false)
             on conflict (account, folder, uidvalidity, uid)
             do update set sender = excluded.sender, subject = excluded.subject,
                           preview = case when message_text.ready then message_text.preview else excluded.preview end",
        )
        .bind(account)
        .bind(folder)
        .bind(validity)
        .bind(uid)
        .bind(sender)
        .bind(subject)
        .bind(preview)
        .execute(&self.pool)
        .await
        .map_err(|_| "künye yazılamadı".to_string())?;
        sqlx::query("delete from message_text where account = $1 and folder = $2 and uidvalidity <> $3")
            .bind(account)
            .bind(folder)
            .bind(validity)
            .execute(&self.pool)
            .await
            .map_err(|_| "eski künye silinemedi".to_string())?;
        Ok(())
    }

    pub async fn put_when(&self, account: &str, folder: &str, validity: i64, uid: i64, sent_at: &str, flags: &str, message_id: &str) -> Result<(), String> {
        self.put_received(account, folder, validity, uid, sent_at, flags, message_id, "").await
    }

    pub(crate) async fn put_received(&self, account: &str, folder: &str, validity: i64, uid: i64, sent_at: &str, flags: &str, message_id: &str, references: &str) -> Result<(), String> {
        let current: String = sqlx::query_scalar("select coalesce(flags, '') from message_text where account = $1 and folder = $2 and uidvalidity = $3 and uid = $4")
            .bind(account).bind(folder).bind(validity).bind(uid).fetch_optional(&self.pool).await.map_err(|_| "bayrak okunamadı".to_string())?.unwrap_or_default();
        let mut kept = current.split(',').filter(|item| !item.is_empty()).map(str::to_string).collect::<Vec<_>>();
        for flag in flags.split(',').filter(|item| !item.is_empty()) {
            if !kept.iter().any(|item| item == flag) { kept.push(flag.to_string()); }
        }
        self.put_chain(account, folder, validity, uid, sent_at, &kept.join(","), message_id, references).await
    }

    pub async fn put_chain(&self, account: &str, folder: &str, validity: i64, uid: i64, sent_at: &str, flags: &str, message_id: &str, references: &str) -> Result<(), String> {
        let root = references.split_whitespace().find(|value| value.starts_with('<') && value.ends_with('>')).unwrap_or(message_id);
        sqlx::query(
            "update message_text set sent_at = nullif($5, '')::timestamptz, flags = $6, message_id = $7,
             references_header = $8, thread_id = $9
             where account = $1 and folder = $2 and uidvalidity = $3 and uid = $4",
        )
        .bind(account)
        .bind(folder)
        .bind(validity)
        .bind(uid)
        .bind(sent_at)
        .bind(flags)
        .bind(message_id)
        .bind(references)
        .bind(root)
        .execute(&self.pool)
        .await
        .map_err(|_| "künye yazılamadı".to_string())?;
        Ok(())
    }

    pub async fn ready_bodies(&self) -> Result<Vec<(String, String, i64, i64, String)>, String> {
        let rows: Vec<(String, String, i64, i64, String, Option<BodyState>)> = sqlx::query_as(
            "select account, folder, uidvalidity, uid, body, body_state from message_text where ready and body <> ''",
        )
            .fetch_all(&self.pool).await.map_err(|_| "gövde okunamadı".to_string())?;
        Ok(rows.into_iter().filter_map(|(account, folder, validity, uid, body, state)| {
            (BodyState::resolve(state, &body) == Some(BodyState::Content)).then_some((account, folder, validity, uid, body))
        }).collect())
    }

    pub(crate) async fn move_ready_body(
        &self, store: &crate::store::Store, row: &(String, String, i64, i64, String),
    ) -> Result<bool, String> {
        let (account, folder, validity, uid, body) = row;
        let mut tx = self.pool.begin().await.map_err(|_| "gövde taşıma işlemi açılamadı".to_string())?;
        let saved: Option<Option<BodyState>> = sqlx::query_scalar(
            "select body_state from message_text where account = $1 and folder = $2 and uidvalidity = $3
             and uid = $4 and ready and body = $5 for update",
        ).bind(account).bind(folder).bind(validity).bind(uid).bind(body)
            .fetch_optional(&mut *tx).await.map_err(|_| "gövde okunamadı".to_string())?;
        if saved.and_then(|state| BodyState::resolve(state, body)) != Some(BodyState::Content) {
            return Ok(false);
        }
        let moved = !store.move_bodies(std::slice::from_ref(row))?.is_empty();
        if moved {
            Self::clear_body_in(&mut *tx, account, folder, *validity, *uid).await?;
        }
        tx.commit().await.map_err(|_| "gövde taşıma işlemi tamamlanamadı".to_string())?;
        Ok(moved)
    }

    pub async fn clear_body(&self, account: &str, folder: &str, validity: i64, uid: i64) -> Result<(), String> {
        Self::clear_body_in(&self.pool, account, folder, validity, uid).await
    }

    async fn clear_body_in<'e>(executor: impl sqlx::PgExecutor<'e>, account: &str, folder: &str, validity: i64, uid: i64) -> Result<(), String> {
        sqlx::query("update message_text set body = '', body_state = null where account = $1 and folder = $2 and uidvalidity = $3 and uid = $4")
            .bind(account).bind(folder).bind(validity).bind(uid)
            .execute(executor).await.map_err(|_| "gövde silinemedi".to_string())?;
        Ok(())
    }

    pub async fn body_ready(
        &self,
        account: &str,
        folder: &str,
        validity: i64,
        uid: i64,
        text: &str,
    ) -> Result<u64, String> {
        self.body_with_parts(account, folder, validity, uid, text, BodyState::Content, &[]).await
    }

    pub(crate) async fn body_with_parts(
        &self, account: &str, folder: &str, validity: i64, uid: i64,
        text: &str, state: BodyState, parts: &[crate::mime::RemotePart],
    ) -> Result<u64, String> {
        let plain = if state.is_warning() { String::new() } else { crate::html::text_preview(text) };
        let preview: String = plain.chars().take(120).collect();
        let parts = if parts.is_empty() { None } else {
            Some(serde_json::to_string(parts).map_err(|_| "ileti bölümleri yazılamadı".to_string())?)
        };
        sqlx::query(
            "update message_text set body = $5, preview = $6, ready = true, search_body = $7, mime_parts = $8::jsonb, body_state = $9
             where account = $1 and folder = $2 and uidvalidity = $3 and uid = $4",
        )
        .bind(account)
        .bind(folder)
        .bind(validity)
        .bind(uid)
        .bind(text)
        .bind(preview)
        .bind(plain)
        .bind(parts)
        .bind((!text.is_empty()).then_some(state))
        .execute(&self.pool)
        .await
        .map_err(|_| "gövde yazılamadı".to_string())
        .map(|written| written.rows_affected())
    }

    pub async fn mark_broken(
        &self,
        account: &str,
        folder: &str,
        validity: i64,
        uid: i64,
    ) -> Result<(), String> {
        sqlx::query(
            "update message_text set body = '', ready = false, body_state = null
             where account = $1 and folder = $2 and uidvalidity = $3 and uid = $4",
        )
        .bind(account)
        .bind(folder)
        .bind(validity)
        .bind(uid)
        .execute(&self.pool)
        .await
        .map_err(|_| "bozuk yazılamadı".to_string())?;
        Ok(())
    }

    pub async fn when(&self, account: &str, uid: i64) -> Result<(Option<String>, String, String), String> {
        let row: (Option<String>, String, String) = sqlx::query_as(
            "select sent_at::text, flags, message_id from message_text where account = $1 and uid = $2",
        )
        .bind(account)
        .bind(uid)
        .fetch_one(&self.pool)
        .await
        .map_err(|_| "künye okunamadı".to_string())?;
        Ok(row)
    }

    pub async fn search(&self, account: &str, word: &str) -> Result<Vec<i64>, String> {
        let like = format!("%{}%", escape_like(word));
        let warning = BodyState::warning_sql("m", 3);
        let rows: Vec<(i64,)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "select uid from message_text m
             where account = $1 and ready and body <> ''
               and body ilike $2 escape '\\' and not {warning}
              order by uid"
        )))
        .bind(account)
        .bind(like)
        .bind(BodyState::TOO_LARGE_HTML)
        .bind(BodyState::UNREADABLE_HTML)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| "arama okunamadı".to_string())?;
        Ok(rows.into_iter().map(|row| row.0).collect())
    }

    pub async fn validity_of(&self, account: &str, folder: &str, uid: i64) -> Result<i64, String> {
        sqlx::query_scalar("select uidvalidity from message_text where account = $1 and folder = $2 and uid = $3")
            .bind(account)
            .bind(folder)
            .bind(uid)
            .fetch_optional(&self.pool)
            .await
            .map_err(|_| "künye okunamadı".to_string())?
            .ok_or("künye yok".to_string())
    }

    pub async fn waiting(&self, account: &str, folder: &str) -> Result<Vec<i64>, String> {
        let rows: Vec<(i64,)> = sqlx::query_as(
            "select uid from message_text where account = $1 and folder = $2 and not ready order by uid desc",
        )
        .bind(account)
        .bind(folder)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| "bekleyen okunamadı".to_string())?;
        Ok(rows.into_iter().map(|row| row.0).collect())
    }

    pub async fn pending(&self, account: &str, folder: &str, validity: i64) -> Result<Vec<i64>, String> {
        let rows: Vec<(i64,)> = sqlx::query_as(
            "select uid from message_text where account = $1 and folder = $2 and uidvalidity = $3 and not ready order by uid desc",
        )
        .bind(account)
        .bind(folder)
        .bind(validity)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| "bekleyen okunamadı".to_string())?;
        Ok(rows.into_iter().map(|row| row.0).collect())
    }

    pub(crate) async fn pending_bodies(&self, account: &str, folder: &str, validity: i64) -> Result<Vec<i64>, String> {
        sqlx::query_scalar("select uid from message_text where account = $1 and folder = $2 and uidvalidity = $3 and not ready
                            order by uid desc limit 8")
            .bind(account).bind(folder).bind(validity).fetch_all(&self.pool).await.map_err(|_| "bekleyen okunamadı".into())
    }

    pub async fn put_people(&self, account: &str, uid: i64, recipients: &str, copies: &str) -> Result<(), String> {
        sqlx::query("update message_text set recipients = $3, copies = $4 where account = $1 and uid = $2")
            .bind(account).bind(uid).bind(recipients).bind(copies)
            .execute(&self.pool).await.map_err(|_| "alıcı yazılamadı".to_string())?;
        Ok(())
    }

    pub(crate) async fn put_people_in(&self, account: &str, folder: &str, validity: i64, uid: i64, recipients: &str, copies: &str) -> Result<(), String> {
        sqlx::query(
            "update message_text set recipients = $5, copies = $6
             where account = $1 and folder = $2 and uidvalidity = $3 and uid = $4",
        )
        .bind(account).bind(folder).bind(validity).bind(uid).bind(recipients).bind(copies)
        .execute(&self.pool).await.map_err(|_| "alıcı yazılamadı".to_string())?;
        Ok(())
    }

    pub async fn recipients(&self, account: &str, uid: i64) -> Result<(String, String), String> {
        let found: Option<(String, String)> = sqlx::query_as("select recipients, copies from message_text where account = $1 and uid = $2")
            .bind(account).bind(uid).fetch_optional(&self.pool).await.map_err(|_| "künye okunamadı".to_string())?;
        Ok(found.unwrap_or_default())
    }

    pub async fn head(&self, account: &str, uid: i64) -> Result<Option<(String, String)>, String> {
        let found: Option<(String, String)> = sqlx::query_as(
            "select sender, subject from message_text where account = $1 and uid = $2",
        )
        .bind(account)
        .bind(uid)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| "künye okunamadı".to_string())?;
        Ok(found)
    }

    pub async fn origin_of(&self, account: &str, folder: &str, uid: i64) -> Result<String, String> {
        sqlx::query_scalar("select origin from message_text where account = $1 and folder = $2 and uid = $3")
            .bind(account).bind(folder).bind(uid)
            .fetch_optional(&self.pool).await.map_err(|_| "künye okunamadı".to_string())
            .map(|found| found.unwrap_or_default())
    }

    pub(crate) async fn restore_origin(&self, account: &str, folder: &str, validity: i64, uid: i64) -> Result<Option<String>, String> {
        sqlx::query_scalar("select origin from message_text where account = $1 and folder = $2 and uidvalidity = $3 and uid = $4")
            .bind(account).bind(folder).bind(validity).bind(uid).fetch_optional(&self.pool).await.map_err(|_| "İleti okunamadı.".into())
    }

    pub async fn body_of(&self, account: &str, folder: &str, uid: i64) -> Result<Option<String>, String> {
        Ok(self.visible_body(account, folder, uid).await?
            .and_then(|(body, _)| (!body.is_empty()).then_some(body)))
    }

    pub(crate) async fn visible_body(
        &self, account: &str, folder: &str, uid: i64,
    ) -> Result<Option<(String, Option<BodyState>)>, String> {
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{VISIBLE_MAIL} select body, body_state from visible_mail
             where account = $1 and visible_folder = $2 and uid = $3
             order by visible_validity desc limit 1"
        )))
            .bind(account).bind(folder).bind(uid).fetch_optional(&self.pool).await.map_err(|_| "gövde okunamadı".to_string())
    }

    pub async fn body(&self, account: &str, folder: &str, validity: i64, uid: i64) -> Result<Option<String>, String> {
        Ok(self.stored_body(account, folder, validity, uid).await?.map(|(body, _)| body))
    }

    pub(crate) async fn stored_body(
        &self, account: &str, folder: &str, validity: i64, uid: i64,
    ) -> Result<Option<(String, Option<BodyState>)>, String> {
        sqlx::query_as(
            "select body, body_state from message_text where account = $1 and folder = $2 and uidvalidity = $3 and uid = $4 and ready",
        )
        .bind(account)
        .bind(folder)
        .bind(validity)
        .bind(uid)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| "gövde okunamadı".to_string())
    }

    pub async fn preview(
        &self,
        account: &str,
        folder: &str,
        validity: i64,
        uid: i64,
    ) -> Result<String, String> {
        let text: String = sqlx::query_scalar(
            "select preview from message_text
             where account = $1 and folder = $2 and uidvalidity = $3 and uid = $4",
        )
        .bind(account)
        .bind(folder)
        .bind(validity)
        .bind(uid)
        .fetch_one(&self.pool)
        .await
        .map_err(|_| "önizleme okunamadı".to_string())?;
        Ok(text)
    }

    pub async fn matched(&self, accounts: &[String], word: &str) -> Result<Vec<(String, String, i64, String, String)>, String> {
        Ok(self.matched_with_validity(accounts, word).await?.into_iter()
            .map(|(account, folder, uid, sender, subject, _)| (account, folder, uid, sender, subject)).collect())
    }

    pub(crate) async fn matched_with_validity(&self, accounts: &[String], word: &str) -> Result<Vec<(String, String, i64, String, String, i64)>, String> {
        if accounts.is_empty() { return Ok(Vec::new()); }
        let like = format!("%{}%", escape_like(word));
        let warning = BodyState::warning_sql("v", 3);
        let rows = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{VISIBLE_MAIL} select account, visible_folder, uid, sender, subject, visible_validity
             from visible_mail v where account = any($1) and ready and body <> ''
             and (sender ilike $2 escape '\\' or subject ilike $2 escape '\\'
                  or ((preview ilike $2 escape '\\' or coalesce(search_body, body) ilike $2 escape '\\') and not {warning}))
             order by uid desc"
        )))
        .bind(accounts)
        .bind(like)
        .bind(BodyState::TOO_LARGE_HTML)
        .bind(BodyState::UNREADABLE_HTML)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| "arama okunamadı".to_string())?;
        Ok(rows)
    }

    pub async fn allow_images(&self, account: &str, uid: i64) -> Result<(), String> {
        self.allow_images_in(account, "INBOX", None, uid).await
    }

    pub(crate) async fn allow_images_in(&self, account: &str, folder: &str, validity: Option<i64>, uid: i64) -> Result<(), String> {
        let result = sqlx::query("update message_text set load_images = true
             where account = $1 and folder = $2 and uid = $3 and ($4::bigint is null or uidvalidity = $4)")
            .bind(account).bind(folder).bind(uid).bind(validity)
            .execute(&self.pool).await.map_err(|_| "resim açılmadı".to_string())?;
        if result.rows_affected() == 1 { Ok(()) } else { Err("ileti yok".to_string()) }
    }

    pub(crate) async fn reply_thread(&self, account: &str, folder: &str, validity: Option<i64>, uid: i64) -> Result<(String, String), String> {
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{VISIBLE_MAIL} select message_id, references_header from visible_mail
             where account = $1 and visible_folder = $2 and uid = $3 and ($4::bigint is null or visible_validity = $4)
             order by visible_validity desc limit 1"
        )))
        .bind(account).bind(folder).bind(uid).bind(validity).fetch_one(&self.pool).await
        .map_err(|_| "yanıt kimliği okunamadı".to_string())
    }

    pub async fn images(&self, account: &str, uid: i64) -> Result<bool, String> {
        sqlx::query_scalar("select load_images from message_text where account = $1 and uid = $2")
            .bind(account).bind(uid).fetch_one(&self.pool).await.map_err(|_| "resim okunamadı".to_string())
    }

    pub async fn set_flag(&self, account: &str, folder: &str, uid: i64, flag: &str, ekle: bool) -> Result<(), String> {
        let current: String = sqlx::query_scalar("select coalesce(flags, '') from message_text where account = $1 and folder = $2 and uid = $3")
            .bind(account).bind(folder).bind(uid).fetch_optional(&self.pool).await.map_err(|_| "bayrak okunamadı".to_string())?.unwrap_or_default();
        let mut flags = current.split(',').filter(|item| !item.is_empty() && *item != flag).collect::<Vec<_>>();
        if ekle { flags.push(flag); }
        sqlx::query("update message_text set flags = $4 where account = $1 and folder = $2 and uid = $3")
            .bind(account).bind(folder).bind(uid).bind(flags.join(",")).execute(&self.pool).await.map_err(|_| "bayrak yazılamadı".to_string())?;
        Ok(())
    }

    async fn edit_account(&self, account: &str) -> Result<sqlx::Transaction<'_, sqlx::Postgres>, LocalEditError> {
        let mut transaction = self.pool.begin().await?;
        let found: Option<String> = sqlx::query_scalar("select address from account where address = $1 for update")
            .bind(account).fetch_optional(&mut *transaction).await?;
        if found.is_none() { return Err(LocalEditError::Missing); }
        Ok(transaction)
    }

    pub(crate) async fn flag_locally(&self, account: &str, folder: &str, validity: i64, uid: i64, flag: &str, add: bool) -> Result<String, LocalEditError> {
        let mut transaction = self.edit_account(account).await?;
        let operation = if add { flag.to_string() } else { format!("-{flag}") };
        let queued = sqlx::query(
            "insert into mail_row (account, folder, uidvalidity, uid, flags, pending)
             select account, folder, uidvalidity, uid, flags, $6 from message_text
             where account = $1 and folder = $2 and uidvalidity = $3 and uid = $4
             on conflict (account, folder, uidvalidity, uid) do update
             set pending = array_to_string(array_append(
                 array_remove(array_remove(string_to_array(mail_row.pending, ','), $5), '-' || $5), $6
             ), ',')
             where mail_row.pending <> 'drop' and mail_row.pending not like 'move:%'",
        )
        .bind(account).bind(folder).bind(validity).bind(uid).bind(flag).bind(operation)
        .execute(&mut *transaction).await?;
        if queued.rows_affected() == 0 { return Err(LocalEditError::Conflict); }
        let flags = sqlx::query_scalar(
            "update message_text set flags = case
                when $6 then array_to_string(array_append(array_remove(string_to_array(flags, ','), $5), $5), ',')
                else array_to_string(array_remove(string_to_array(flags, ','), $5), ',') end
             where account = $1 and folder = $2 and uidvalidity = $3 and uid = $4
             returning flags",
        )
        .bind(account).bind(folder).bind(validity).bind(uid).bind(flag).bind(add)
        .fetch_one(&mut *transaction).await?;
        transaction.commit().await?;
        Ok(flags)
    }

    pub(crate) async fn read_locally(
        &self, scope: ReadScope<'_>, read: bool, confirmed: Option<&str>, open: Option<&ReadLetter>,
    ) -> Result<ReadChange, LocalEditError> {
        let selected = match &scope { ReadScope::Selected(letters) => Some(*letters), _ => None };
        let (account, local_id) = match scope {
            ReadScope::Folder { account, local_id } => (Some(account), Some(local_id)),
            _ => (None, None),
        };
        let applying = selected.is_some() || confirmed.is_some();
        let mut transaction = self.pool.begin().await?;
        if applying {
            let accounts: Vec<&str> = match selected {
                Some(letters) => letters.iter().map(|letter| letter.account.as_str()).collect(),
                None => account.into_iter().collect(),
            };
            // Use the same account locks as single-letter edits and acquire them in a stable order.
            let _: Vec<String> = sqlx::query_scalar(
                "select address from account where $1 or address = any($2) order by address for update"
            ).bind(selected.is_none() && account.is_none()).bind(&accounts).fetch_all(&mut *transaction).await?;
        }
        let sql = format!(
            "with requested as (
                select * from jsonb_to_recordset($1) as k(hesap text, klasor text, gecerlilik bigint, mektup bigint)
             ), keys as (
                select m.account, m.folder, m.uidvalidity, m.uid, m.flags from requested k
                join message_text m on (m.account, m.folder, m.uidvalidity, m.uid) = (k.hesap, k.klasor, k.gecerlilik, k.mektup)
                union all
                select m.account, m.folder, m.uidvalidity, m.uid, m.flags {USABLE_MAPPINGS}
                join message_text m on m.account = a.address and m.folder = f.path
                where $1 is null and (($2::text is null and lf.role = 'inbox') or (a.address = $2 and lf.id = $3))
             ), matching as materialized (
                select k.* from keys k left join mail_row r using (account, folder, uidvalidity, uid)
                where k.uidvalidity > 0 and r.pending is distinct from 'drop'
                  and (r.pending is null or r.pending not like 'move:%')
             ), candidates as materialized (
                select * from matching where ('seen' = any(string_to_array(flags, ','))) <> $4
             ), summary as (
                select count(*) as quantity, (select count(*) from matching) as matched,
                    md5(jsonb_build_array($2, $3::text, $4::boolean,
                        string_agg(jsonb_build_array(account, folder, uidvalidity, uid)::text, ','
                            order by account, folder, uidvalidity, uid))::text) as snapshot
                from candidates
             ), queued as (
                insert into mail_row (account, folder, uidvalidity, uid, flags, pending)
                select account, folder, uidvalidity, uid, flags, case when $4 then 'seen' else '-seen' end
                from candidates cross join summary
                where ($1 is not null and matched = jsonb_array_length($1)) or snapshot = $5
                order by account, folder, uidvalidity, uid
                on conflict (account, folder, uidvalidity, uid) do update
                set pending = array_to_string(array_append(
                    array_remove(array_remove(string_to_array(mail_row.pending, ','), 'seen'), '-seen'), excluded.pending
                ), ',')
                where mail_row.pending <> 'drop' and mail_row.pending not like 'move:%'
                returning account, folder, uidvalidity, uid
             ), edited as (
                update message_text m set flags = array_to_string(case
                    when $4 then array_append(array_remove(string_to_array(m.flags, ','), 'seen'), 'seen')
                    else array_remove(string_to_array(m.flags, ','), 'seen') end, ',')
                from queued q where (m.account, m.folder, m.uidvalidity, m.uid) = (q.account, q.folder, q.uidvalidity, q.uid)
                returning m.account
             )
             select quantity, matched, snapshot, (select count(*) from edited), array(select distinct account from edited),
                exists (select 1 from matching where (account, folder, uidvalidity, uid) =
                    ($6->>'hesap', $6->>'klasor', ($6->>'gecerlilik')::bigint, ($6->>'mektup')::bigint))
             from summary"
        );
        let (count, matched, snapshot, edited, accounts, includes_open): (i64, i64, String, i64, Vec<String>, bool) =
            sqlx::query_as(sqlx::AssertSqlSafe(sql))
                .bind(selected.map(sqlx::types::Json)).bind(account).bind(local_id).bind(read).bind(confirmed)
                .bind(open.map(sqlx::types::Json)).fetch_one(&mut *transaction).await?;
        if applying && (edited != count || selected.is_some_and(|letters| matched != letters.len() as i64)
            || confirmed.is_some_and(|value| value != snapshot))
        {
            return Err(LocalEditError::Conflict);
        }
        transaction.commit().await?;
        Ok(ReadChange { count, snapshot, accounts, includes_open })
    }

    pub(crate) async fn relocate_locally(
        &self, account: &str, folder: &str, validity: i64, uids: &[i64], target: Option<&str>,
    ) -> Result<Vec<String>, LocalEditError> {
        let mut transaction = self.edit_account(account).await?;
        let flags = Self::queue_relocation(&mut transaction, account, folder, validity, uids, target).await?;
        transaction.commit().await?;
        Ok(flags)
    }

    async fn queue_relocation(
        transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>, account: &str, folder: &str, validity: i64,
        uids: &[i64], target: Option<&str>,
    ) -> Result<Vec<String>, LocalEditError> {
        let operation = target.map_or_else(|| "drop".to_string(), |target| format!("move:{target}"));
        let mut flags = Vec::with_capacity(uids.len());
        for uid in uids {
            let written = sqlx::query_scalar(
                "insert into mail_row (account, folder, uidvalidity, uid, flags, pending)
                 select account, folder, uidvalidity, uid, flags, $5 from message_text
                 where account = $1 and folder = $2 and uidvalidity = $3 and uid = $4
                 on conflict (account, folder, uidvalidity, uid) do update set pending = excluded.pending
                 where mail_row.pending = excluded.pending or
                       (mail_row.pending <> 'drop' and mail_row.pending not like 'move:%')
                 returning (select flags from message_text
                            where account = $1 and folder = $2 and uidvalidity = $3 and uid = $4)",
            )
            .bind(account).bind(folder).bind(validity).bind(uid).bind(&operation)
            .fetch_optional(&mut **transaction).await?;
            flags.push(written.ok_or(LocalEditError::Conflict)?);
        }
        Ok(flags)
    }

    pub(crate) async fn drop_locally(
        &self, account: &str, folder: &str, validity: i64, uids: &[i64], permanent: Option<bool>, expected: Option<&str>,
    ) -> Result<(String, Vec<String>), LocalEditError> {
        let mut transaction = self.edit_account(account).await?;
        let trash: Option<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "select f.path {USABLE_MAPPINGS} where a.address = $1 and lf.role = 'trash'"
        ))).bind(account).fetch_optional(&mut *transaction).await?;
        let trash = trash.ok_or(LocalEditError::Conflict)?;
        let in_trash = folder == trash;
        if permanent.is_some_and(|wanted| wanted != in_trash) || expected.is_some_and(|wanted| wanted != trash) {
            return Err(LocalEditError::Conflict);
        }
        let target = (!in_trash).then_some(trash.as_str());
        let flags = Self::queue_relocation(&mut transaction, account, folder, validity, uids, target).await?;
        transaction.commit().await?;
        Ok((trash, flags))
    }

    pub(crate) async fn trash_folder_locally(
        &self, account: &str, local_id: i64, confirmed: Option<&str>,
    ) -> Result<(i64, String), LocalEditError> {
        let mut transaction = self.edit_account(account).await?;
        let targets: Vec<(i64, String, Option<String>)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "select lf.id, f.path, lf.role {USABLE_MAPPINGS} where a.address = $1 and (lf.id = $2 or lf.role = 'trash')"
        ))).bind(account).bind(local_id).fetch_all(&mut *transaction).await?;
        let Some((_, folder, _)) = targets.iter().find(|(id, _, _)| *id == local_id) else { return Err(LocalEditError::Conflict) };
        let Some((_, trash, _)) = targets.iter().find(|(_, _, role)| role.as_deref() == Some("trash")) else { return Err(LocalEditError::Conflict) };
        if folder == trash { return Err(LocalEditError::Conflict); }
        let (count, snapshot, queued): (i64, String, i64) = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{VISIBLE_MAIL}, candidates as (
                select account, folder, uidvalidity, uid, flags from visible_mail
                where account = $1 and visible_folder = $2 and visible_validity > 0
             ), summary as (
                select count(*) as quantity,
                       md5(jsonb_build_array($1::text, $2::text, $3::text,
                           string_agg(uidvalidity::text || ':' || uid::text, ',' order by uidvalidity, uid))::text) as snapshot
                from candidates
             ), queued as (
                insert into mail_row (account, folder, uidvalidity, uid, flags, pending)
                select account, folder, uidvalidity, uid, flags, $3 from candidates cross join summary
                where snapshot = $4
                on conflict (account, folder, uidvalidity, uid) do update set pending = excluded.pending
                where mail_row.pending <> 'drop' and mail_row.pending not like 'move:%'
                returning 1
             )
             select quantity, snapshot, (select count(*) from queued) from summary"
        )))
        .bind(account).bind(folder).bind(format!("move:{trash}")).bind(confirmed)
        .fetch_one(&mut *transaction).await?;
        if confirmed.is_some_and(|confirmed| confirmed != snapshot.as_str() || queued != count) {
            return Err(LocalEditError::Conflict);
        }
        transaction.commit().await?;
        Ok((count, snapshot))
    }

    pub async fn unread(&self, account: &str, folder: &str) -> Result<i64, String> {
        sqlx::query_scalar(
            "select count(*) from message_text where account = $1 and folder = $2
             and not ('seen' = any(string_to_array(flags, ',')))",
        )
        .bind(account)
        .bind(folder)
        .fetch_one(&self.pool)
        .await
        .map_err(|_| "sayı okunamadı".to_string())
    }

    pub async fn unread_all(&self, account: &str) -> Result<Vec<(String, i64)>, String> {
        let version: i64 = if self.unread.is_some() {
            sqlx::query_scalar("select revision from mail_revision where account = $1")
                .bind(account).fetch_optional(&self.pool).await.map_err(|_| "sayı okunamadı".to_string())?
                .unwrap_or(0)
        } else { 0 };
        if let Some(cache) = &self.unread && let Ok(cache) = cache.lock()
            && let Some((cached_version, counts)) = cache.get(account) && *cached_version == version
        { return Ok(counts.clone()); }
        let counts: FolderCounts = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{VISIBLE_MAIL} select lf.ad, count(*) filter (where not ('seen' = any(string_to_array(v.flags, ','))))
             {USABLE_MAPPINGS} join visible_mail v on v.account = a.address and v.visible_folder = f.path
             where a.address = $1 group by lf.ad"
        )))
        .bind(account)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| "sayı okunamadı".to_string())?;
        if let Some(cache) = &self.unread && let Ok(mut cache) = cache.lock() {
            if cache.len() >= 64 { cache.clear(); }
            cache.insert(account.to_owned(), (version, counts.clone()));
        }
        Ok(counts)
    }

    pub(crate) async fn unread_inboxes(&self) -> Result<i64, String> {
        sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "{VISIBLE_MAIL} select count(*) from visible_mail v where {}
              and 'seen' <> all(string_to_array(flags, ','))", incoming_mail()
        ))).fetch_one(&self.pool).await.map_err(|_| "sayı okunamadı".into())
    }

    pub async fn open_letter(&self, account: &str, folder: &str, uid: i64) -> Result<Option<LetterHead>, String> {
        self.open_letter_at(account, folder, uid, None).await
    }

    pub(crate) async fn open_letter_at(&self, account: &str, folder: &str, uid: i64, validity: Option<i64>) -> Result<Option<LetterHead>, String> {
        let iso = sent_iso("sent_at");
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
             "{VISIBLE_MAIL} select visible_validity as validity, sender, subject, flags, recipients, copies, body, load_images,
              mime_parts::text as parts, body_state,
             coalesce(to_char(sent_at, 'DD.MM.YYYY HH24:MI'), '') as sent, {iso}
              from visible_mail where account = $1 and visible_folder = $2 and uid = $3
                and ($4::bigint is null or visible_validity = $4)
             order by visible_validity desc limit 1"
        )))
        .bind(account)
        .bind(folder)
        .bind(uid)
        .bind(validity)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| "mektup okunamadı".to_string())
    }

    pub async fn max_uid(&self, account: &str, folder: &str, validity: i64) -> Result<i64, String> {
        sqlx::query_scalar("select coalesce(max(uid), 0) from message_text where account = $1 and folder = $2 and uidvalidity = $3")
            .bind(account).bind(folder).bind(validity)
            .fetch_one(&self.pool).await.map_err(|_| "künye okunamadı".to_string())
    }

    pub async fn listed(&self, account: &str, folder: &str) -> Result<Vec<(i64, String, String, String, String, i64)>, String> {
        Ok(self.listed_details(account, folder, None).await?.into_iter()
            .map(|row| (row.uid, row.sender, row.subject, row.sent, row.flags, row.validity)).collect())
    }

    pub(crate) async fn listed_details(&self, account: &str, folder: &str, word: Option<&str>) -> Result<Vec<ListedLetter>, String> {
        Ok(self.list_page(account, folder, word, "", "", 1, i64::MAX).await?.rows)
    }

    pub(crate) async fn list_page(
        &self, account: &str, folder: &str, word: Option<&str>, order: &str, filter: &str, page: i64, size: i64,
    ) -> Result<ListedPage, String> {
        self.list_scope(Some(account), folder, word, order, filter, page, size).await
    }

    pub async fn list_local(
        &self, account: &str, yerel: &str, word: Option<&str>, order: &str, filter: &str, page: i64, size: i64,
    ) -> Result<ListedPage, String> {
        self.list_paths(Some(account), FolderKeys::Names(&[yerel]), true, word, order, filter, page, size).await
    }

    /// Lists one folder selected by its account-local record id.
    pub(crate) async fn list_folder(
        &self, account: &str, folder: i64, word: Option<&str>, order: &str, filter: &str, page: i64, size: i64,
    ) -> Result<ListedPage, String> {
        self.list_paths(Some(account), FolderKeys::Ids(&[folder]), true, word, order, filter, page, size).await
    }

    pub(crate) async fn list_scope(
        &self, account: Option<&str>, folder: &str, word: Option<&str>, order: &str, filter: &str, page: i64, size: i64,
    ) -> Result<ListedPage, String> {
        self.list_paths(account, FolderKeys::Names(&[folder]), false, word, order, filter, page, size).await
    }

    pub(crate) async fn list_inboxes(
        &self, word: Option<&str>, order: &str, filter: &str, page: i64, size: i64,
    ) -> Result<ListedPage, String> {
        self.list_paths(None, FolderKeys::Ids(&[0]), false, word, order, filter, page, size).await
    }

    async fn list_paths(
        &self, account: Option<&str>, keys: FolderKeys<'_>, local: bool, word: Option<&str>, order: &str, filter: &str, page: i64, size: i64,
    ) -> Result<ListedPage, String> {
        let like = word.map(|word| format!("%{}%", escape_like(word)));
        let sort = match order {
            "kimden" => r#"lower(sender) collate "C", sent_at desc nulls last, uid desc, visible_folder, visible_validity desc"#,
            "konu" => r#"lower(subject) collate "C", sent_at desc nulls last, uid desc, visible_folder, visible_validity desc"#,
            _ => "sent_at desc nulls last, uid desc, visible_folder, visible_validity desc",
        };
        let sort = if account.is_none() { format!("{sort}, account") } else { sort.to_owned() };
        let source = match account {
            None => {
                let array = match keys { FolderKeys::Names(_) => "text", FolderKeys::Ids(_) => "bigint" };
                format!("{} and $1::text is null and cardinality($2::{array}[]) > 0", incoming_mail())
            }
            Some(_) if local && matches!(keys, FolderKeys::Ids(_)) => format!("v.account = $1 and exists (select 1 {USABLE_MAPPINGS}
                where a.address = v.account and f.path = v.visible_folder and lf.id = any($2::bigint[]))"),
            Some(_) if local => format!("v.account = $1 and exists (select 1 {USABLE_MAPPINGS}
                where a.address = v.account and f.path = v.visible_folder and lf.ad = any($2::text[]))"),
            Some(_) => "v.account = $1 and v.visible_folder = any($2::text[])".to_string(),
        };
        let columns = "account, uid, sender, subject, sent_at, flags, visible_validity, visible_folder, preview, folder as stored_folder, uidvalidity as stored_validity";
        let scope = if word.is_some() {
            let warning = BodyState::warning_sql("v", 7);
            let base = format!("select {columns}
                        from visible_mail v where ({source}) and ready and body <> ''");
            let headers = "sender ilike $3 escape '\\' or subject ilike $3 escape '\\'";
            let text = |body| format!("({headers} or ((preview ilike $3 escape '\\' or {body} ilike $3 escape '\\') and not {warning}))");
            format!("{base} and search_body is not null and {SEARCH_DOCUMENT} ilike $3 escape '\\'
                            and {}
                     union all {base} and search_body is null and {}", text("search_body"), text("body"))
        } else {
            format!("select {columns}, thread_id, references_header
                     from visible_mail v where ({source}) and $3::text is null")
        };
        let candidates = if word.is_some() { "select * from scope" } else {
            "select s.* from scope s left join replies r using (account, thread_id) where r.thread_id is null
             union all
             (select distinct on (s.account, s.thread_id) s.* from scope s join replies r using (account, thread_id)
              order by s.account, s.thread_id, s.sent_at desc nulls last, s.uid desc, s.visible_folder, s.visible_validity desc)"
        };
        let replies = if word.is_some() { "" } else {
            ", replies as materialized (select distinct account, thread_id from scope where thread_id <> '' and references_header <> '')"
        };
        let iso = sent_iso("item.sent_at");
        let warning = BodyState::warning_sql("m", 7);
        let sql = format!(
            "{VISIBLE_MAIL}, scope as materialized ({scope}){replies}, candidates as ({candidates}),
            filtered as materialized (
                select * from candidates
                where ($4 <> 'yildiz' or 'flagged' = any(string_to_array(flags, ',')))
                    and ($4 <> 'okunmamis' or 'seen' <> all(string_to_array(flags, ',')))
            ), totals as (
                select (count(*) - 1) / $6::bigint + 1 as pages, count(*) as total from filtered
            ), bounds as (
                select case when total = 0 then 0 else pages end as pages, greatest(1, least($5::bigint, pages)) as page from totals
            )
             select bounds.page, bounds.pages, item.account, item.uid, item.sender, item.subject,
                   coalesce(to_char(item.sent_at, 'DD.MM.YYYY'), '') as sent, {iso},
                    item.flags, item.visible_validity as validity, item.visible_folder as folder,
                    case when item.preview <> '' then
                        case when (select {warning} from message_text m where m.account = item.account
                                   and m.folder = item.stored_folder and m.uidvalidity = item.stored_validity and m.uid = item.uid)
                             then '' else item.preview end
                    else item.preview end as preview
            from bounds left join lateral (
                select * from filtered order by {sort} limit $6 offset (bounds.page - 1) * $6
            ) item on true order by {sort}"
        );
        let fetched = match keys {
            FolderKeys::Names(paths) => sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
                .bind(account).bind(paths).bind(like).bind(filter).bind(page).bind(size)
                .bind(BodyState::TOO_LARGE_HTML).bind(BodyState::UNREADABLE_HTML)
                .fetch_all(&self.pool).await,
            FolderKeys::Ids(ids) => sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
                .bind(account).bind(ids).bind(like).bind(filter).bind(page).bind(size)
                .bind(BodyState::TOO_LARGE_HTML).bind(BodyState::UNREADABLE_HTML)
                .fetch_all(&self.pool).await,
        }.map_err(|error| {
            tracing::debug!(%error, "liste okunamadı");
            "liste okunamadı".to_string()
        })?;
        let mut result = ListedPage { rows: Vec::with_capacity(fetched.len()), page: 1, pages: 0 };
        for row in fetched {
            result.page = row.get("page");
            result.pages = row.get("pages");
            if let Some(uid) = row.get::<Option<i64>, _>("uid") {
                result.rows.push(ListedLetter {
                    account: row.get("account"), uid, sender: row.get("sender"), subject: row.get("subject"), sent: row.get("sent"),
                    sent_iso: row.get("sent_iso"),
                    flags: row.get("flags"), validity: row.get("validity"), folder: row.get("folder"), preview: row.get("preview"),
                });
            }
        }
        Ok(result)
    }

    pub async fn drop_folder(&self, account: &str, folder: &str) -> Result<(), String> {
        let mut tx = self.pool.begin().await.map_err(|_| "klasör silinemedi".to_string())?;
        sqlx::query("delete from message_text where account = $1 and folder = $2")
            .bind(account).bind(folder)
            .execute(&mut *tx).await.map_err(|_| "klasör silinemedi".to_string())?;
        sqlx::query("delete from mail_row where account = $1 and folder = $2")
            .bind(account).bind(folder)
            .execute(&mut *tx).await.map_err(|_| "klasör silinemedi".to_string())?;
        tx.commit().await.map_err(|_| "klasör silinemedi".to_string())
    }

    pub(crate) async fn clear_previous_validity(&self, account: &str, folder: &str, validity: i64) -> Result<(), String> {
        let mut tx = self.pool.begin().await.map_err(|_| "eski künye silinemedi".to_string())?;
        sqlx::query("delete from message_text where account = $1 and folder = $2 and uidvalidity <> $3")
            .bind(account).bind(folder).bind(validity).execute(&mut *tx).await
            .map_err(|_| "eski künye silinemedi".to_string())?;
        sqlx::query("delete from mail_row where account = $1 and folder = $2 and uidvalidity <> $3")
            .bind(account).bind(folder).bind(validity).execute(&mut *tx).await
            .map_err(|_| "eski bayrak silinemedi".to_string())?;
        sqlx::query("delete from folder_mark where account = $1 and folder = $2 and uidvalidity <> $3")
            .bind(account).bind(folder).bind(validity).execute(&mut *tx).await
            .map_err(|_| "eski eşitleme işareti silinemedi".to_string())?;
        tx.commit().await.map_err(|_| "eski künye silinemedi".to_string())
    }

    pub async fn drop_uid(&self, account: &str, folder: &str, validity: i64, uid: i64) -> Result<(), String> {
        let mut tx = self.pool.begin().await.map_err(|_| "satır silinemedi".to_string())?;
        sqlx::query("delete from message_text where account = $1 and folder = $2 and uidvalidity = $3 and uid = $4")
            .bind(account).bind(folder).bind(validity).bind(uid)
            .execute(&mut *tx).await.map_err(|_| "satır silinemedi".to_string())?;
        sqlx::query("delete from mail_row where account = $1 and folder = $2 and uidvalidity = $3 and uid = $4")
            .bind(account).bind(folder).bind(validity).bind(uid)
            .execute(&mut *tx).await.map_err(|_| "satır silinemedi".to_string())?;
        tx.commit().await.map_err(|_| "satır silinemedi".to_string())
    }

    pub(crate) async fn moving_flags(&self, account: &str, folder: &str, validity: i64, uid: i64) -> Result<Option<(String, String)>, String> {
        sqlx::query_as(
            "select m.flags, r.flags from message_text m join mail_row r using (account, folder, uidvalidity, uid)
             where m.account = $1 and m.folder = $2 and m.uidvalidity = $3 and m.uid = $4",
        )
        .bind(account).bind(folder).bind(validity).bind(uid).fetch_optional(&self.pool).await
        .map_err(|_| "bayrak okunamadı".to_string())
    }

    pub(crate) async fn finish_move(
        &self, account: &str, folder: &str, validity: i64, uid: i64,
        target: &str, destination: Option<(i64, i64)>, expected_pending: Option<&str>,
    ) -> Result<(), String> {
        let mut transaction = self.pool.begin().await.map_err(|_| "taşıma kaydedilemedi".to_string())?;
        if let Some(expected) = expected_pending {
            let pending: Option<String> = sqlx::query_scalar(
                "select pending from mail_row where account = $1 and folder = $2 and uidvalidity = $3 and uid = $4 for update",
            )
            .bind(account).bind(folder).bind(validity).bind(uid)
            .fetch_optional(&mut *transaction).await.map_err(|_| "bekleyen okunamadı".to_string())?;
            if pending.as_deref() != Some(expected) { return Ok(()); }
        }
        if let Some((target_validity, target_uid)) = destination {
            Self::copy_move_target(&mut transaction, account, folder, validity, uid, target, target_validity, target_uid)
                .await.map_err(|_| "hedef satırı yazılamadı".to_string())?;
        }
        Self::delete_move_source(&mut transaction, account, folder, validity, uid)
            .await.map_err(|_| "kaynak satırı silinemedi".to_string())?;
        transaction.commit().await.map_err(|_| "taşıma kaydedilemedi".to_string())
    }

    async fn copy_move_target(
        transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>, account: &str, folder: &str, validity: i64, uid: i64,
        target: &str, target_validity: i64, target_uid: i64,
    ) -> Result<u64, sqlx::Error> {
        sqlx::query(
            "insert into message_text
                 (account, folder, uidvalidity, uid, sender, subject, preview, body, ready,
                  recipients, copies, origin, sent_at, flags, message_id, references_header, thread_id, load_images, search_body,
                  mime_parts, body_state)
             select account, $5, $6, $7, sender, subject, preview, body, ready,
                    recipients, copies, folder, sent_at, flags, message_id, references_header, thread_id, load_images, search_body,
                    mime_parts, body_state
             from message_text where account = $1 and folder = $2 and uidvalidity = $3 and uid = $4 for update
             on conflict (account, folder, uidvalidity, uid) do nothing",
        )
        .bind(account).bind(folder).bind(validity).bind(uid).bind(target).bind(target_validity).bind(target_uid)
        .execute(&mut **transaction).await.map(|result| result.rows_affected())
    }

    async fn delete_move_source(
        transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>, account: &str, folder: &str, validity: i64, uid: i64,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "with removed as (
                delete from message_text where account = $1 and folder = $2 and uidvalidity = $3 and uid = $4
             )
             delete from mail_row where account = $1 and folder = $2 and uidvalidity = $3 and uid = $4",
        )
        .bind(account).bind(folder).bind(validity).bind(uid)
        .execute(&mut **transaction).await.map(|_| ())
    }

    pub async fn move_uid(&self, account: &str, folder: &str, validity: i64, uid: i64, target: &str, target_validity: i64) -> Result<(), String> {
        let mut tx = self.pool.begin().await.map_err(|_| "taşınamadı".to_string())?;
        let copied = Self::copy_move_target(&mut tx, account, folder, validity, uid, target, target_validity, uid)
            .await.map_err(|_| "taşınamadı".to_string())?;
        if copied == 0 { return Err("taşınamadı".to_string()); }
        Self::delete_move_source(&mut tx, account, folder, validity, uid)
            .await.map_err(|_| "taşınamadı".to_string())?;
        tx.commit().await.map_err(|_| "taşınamadı".to_string())
    }

    pub async fn addresses(&self) -> Result<Vec<String>, String> {
        let rows: Vec<(String,)> = sqlx::query_as("select address from account order by address")
            .fetch_all(&self.pool).await.map_err(|_| "hesap okunamadı".to_string())?;
        Ok(rows.into_iter().map(|row| row.0).collect())
    }

    pub async fn sweep_foreign(&self, kept: &[String]) -> Result<(), String> {
        if kept.is_empty() { return Err("tutulan hesap yok".to_string()); }
        let before = self.kept_count(kept).await?;
        let mut tx = self.pool.begin().await.map_err(|_| "silme açılmadı".to_string())?;
        for sql in [
            "delete from message_text where account <> all($1)",
            "delete from mail_row where account <> all($1)",
            "delete from folder_mark where account <> all($1)",
            "delete from outbound where account <> all($1)",
            "delete from oauth_request where provider = 'test'",
            "delete from oauth_account where provider = 'test'",
        ] {
            sqlx::query(sql).bind(kept).execute(&mut *tx).await.map_err(|_| "artık silinmedi".to_string())?;
        }
        let after = sqlx::query_scalar::<_, i64>("select count(*) from message_text where account = any($1)")
            .bind(kept).fetch_one(&mut *tx).await.map_err(|_| "sayım olmadı".to_string())?;
        if before != after {
            tx.rollback().await.map_err(|_| "silme geri alınmadı".to_string())?;
            return Err("tutulan satır değişti".to_string());
        }
        tx.commit().await.map_err(|_| "silme bitmedi".to_string())?;
        Ok(())
    }

    async fn kept_count(&self, kept: &[String]) -> Result<i64, String> {
        sqlx::query_scalar("select count(*) from message_text where account = any($1)")
            .bind(kept).fetch_one(&self.pool).await.map_err(|_| "sayım olmadı".to_string())
    }

    pub async fn versions(&self) -> Result<i64, String> {
        sqlx::query_scalar("select count(*) from schema_version where version = 0")
            .fetch_one(&self.pool)
            .await
            .map_err(|_| "sürüm okunamadı".to_string())
    }

    pub async fn count(&self, account: &str, folder: &str, validity: i64) -> Result<i64, String> {
        let count: i64 = sqlx::query_scalar(
            "select count(*) from message_text
             where account = $1 and folder = $2 and uidvalidity = $3",
        )
        .bind(account)
        .bind(folder)
        .bind(validity)
        .fetch_one(&self.pool)
        .await
        .map_err(|_| "sayım okunamadı".to_string())?;
        Ok(count)
    }
}
