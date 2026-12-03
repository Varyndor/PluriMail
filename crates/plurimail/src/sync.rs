// Bu dosyaya uygulanan AGPL-3.0 ek koşulları depo kökündeki NOTICE.md dosyasındadır.

use sqlx::PgPool;

use crate::session::Cause;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Flag {
    Seen,
    Flagged,
}

impl Flag {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Flag::Seen => "seen",
            Flag::Flagged => "flagged",
        }
    }

    fn parse(text: &str) -> Vec<Flag> {
        text.split(',')
            .filter_map(|part| match part {
                "seen" => Some(Flag::Seen),
                "flagged" => Some(Flag::Flagged),
                _ => None,
            })
            .collect()
    }
}

fn merge_flag(current: &str, flag: &str) -> String {
    let mut flags = current.split(',').filter(|item| !item.is_empty()).map(str::to_string).collect::<Vec<_>>();
    for item in flag.split(',').filter(|item| !item.is_empty()) {
        if !flags.iter().any(|kept| kept == item) { flags.push(item.to_string()); }
    }
    flags.join(",")
}

pub enum Change {
    New { uid: i64, flags: Vec<Flag> },
}

pub struct Row {
    pub flags: Vec<Flag>,
    pub pending: Vec<Flag>,
    pub body_ready: bool,
}

pub struct Marks {
    pub forward: i64,
    pub back: i64,
    pub point: i64,
}

pub struct Fill {
    pool: PgPool,
}

impl Fill {
    pub async fn open(url: &str) -> Result<Self, String> {
        let pool = crate::db::pool(url)
            .await
            .map_err(|_| "veritabanına bağlanılamadı".to_string())?;
        Ok(Self { pool })
    }

    pub fn from_pool(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn seed(&self, account: &str, folder: &str, validity: i64, high: i64) -> Result<(), String> {
        sqlx::query(
            "insert into folder_mark (account, folder, uidvalidity, forward, back, point)
             values ($1, $2, $3, $4, $4, 0)
             on conflict (account, folder, uidvalidity)
             do update set forward = excluded.forward, back = excluded.back, point = 0",
        )
        .bind(account)
        .bind(folder)
        .bind(validity)
        .bind(high)
        .execute(&self.pool)
        .await
        .map_err(|_| "işaret yazılamadı".to_string())?;
        Ok(())
    }

    pub async fn pull_back(
        &self,
        account: &str,
        folder: &str,
        validity: i64,
        width: i64,
    ) -> Result<(), String> {
        sqlx::query(
            "update folder_mark set back = greatest(back - $4, 0)
             where account = $1 and folder = $2 and uidvalidity = $3",
        )
        .bind(account)
        .bind(folder)
        .bind(validity)
        .bind(width)
        .execute(&self.pool)
        .await
        .map_err(|_| "geriye dolum yazılamadı".to_string())?;
        Ok(())
    }

    pub async fn note_new(
        &self,
        account: &str,
        folder: &str,
        validity: i64,
        uid: i64,
        flags: &[Flag],
    ) -> Result<(), String> {
        let mut tx = self.pool.begin().await.map_err(|_| "yazma açılamadı".to_string())?;
        sqlx::query(
            "insert into mail_row (account, folder, uidvalidity, uid, flags, pending, body_ready)
             values ($1, $2, $3, $4, $5, '', false)
             on conflict (account, folder, uidvalidity, uid) do nothing",
        )
        .bind(account)
        .bind(folder)
        .bind(validity)
        .bind(uid)
        .bind(join(flags))
        .execute(&mut *tx)
        .await
        .map_err(|_| "yeni mektup yazılamadı".to_string())?;
        sqlx::query(
            "update folder_mark set forward = greatest(forward, $4)
             where account = $1 and folder = $2 and uidvalidity = $3",
        )
        .bind(account)
        .bind(folder)
        .bind(validity)
        .bind(uid)
        .execute(&mut *tx)
        .await
        .map_err(|_| "ileri işaret yazılamadı".to_string())?;
        tx.commit().await.map_err(|_| "yazma tamamlanamadı".to_string())
    }

    pub async fn note_gap(
        &self,
        account: &str,
        folder: &str,
        validity: i64,
        uid: i64,
    ) -> Result<(), String> {
        let _ = (account, folder, validity, uid);
        Ok(())
    }

    pub async fn empty_span(
        &self,
        account: &str,
        folder: &str,
        validity: i64,
        width: i64,
    ) -> Result<(), String> {
        sqlx::query(
            "update folder_mark set back = greatest(back - $4, 0)
             where account = $1 and folder = $2 and uidvalidity = $3 and back = forward",
        )
        .bind(account)
        .bind(folder)
        .bind(validity)
        .bind(width)
        .execute(&self.pool)
        .await
        .map_err(|_| "boş aralık yazılamadı".to_string())?;
        Ok(())
    }

    pub async fn denied(
        &self,
        _account: &str,
        _folder: &str,
        _validity: i64,
        cause: Cause,
    ) -> Result<(), String> {
        match cause {
            Cause::Auth => Err("kimlik reddedildi".to_string()),
            Cause::Network => Ok(()),
        }
    }

    pub async fn commit_meta(
        &self,
        account: &str,
        folder: &str,
        validity: i64,
        point: i64,
    ) -> Result<(), String> {
        let mut tx = self.pool.begin().await.map_err(|_| "yazma açılamadı".to_string())?;
        sqlx::query(
            "insert into mail_row (account, folder, uidvalidity, uid, flags, pending, body_ready)
             values ($1, $2, $3, $4, '', '', false)
             on conflict (account, folder, uidvalidity, uid) do nothing",
        )
        .bind(account)
        .bind(folder)
        .bind(validity)
        .bind(point)
        .execute(&mut *tx)
        .await
        .map_err(|_| "künye yazılamadı".to_string())?;
        sqlx::query(
            "update folder_mark set point = greatest(point, $4)
             where account = $1 and folder = $2 and uidvalidity = $3",
        )
        .bind(account)
        .bind(folder)
        .bind(validity)
        .bind(point)
        .execute(&mut *tx)
        .await
        .map_err(|_| "nokta yazılamadı".to_string())?;
        tx.commit().await.map_err(|_| "yazma tamamlanamadı".to_string())
    }

    pub async fn marks(&self, account: &str, folder: &str, validity: i64) -> Result<Marks, String> {
        let found: (i64, i64, i64) = sqlx::query_as(
            "select forward, back, point from folder_mark
             where account = $1 and folder = $2 and uidvalidity = $3",
        )
        .bind(account)
        .bind(folder)
        .bind(validity)
        .fetch_one(&self.pool)
        .await
        .map_err(|_| "işaret okunamadı".to_string())?;
        Ok(Marks {
            forward: found.0,
            back: found.1,
            point: found.2,
        })
    }

    pub async fn row(
        &self,
        account: &str,
        folder: &str,
        validity: i64,
        uid: i64,
    ) -> Result<Option<Row>, String> {
        let found: Option<(String, String, bool)> = sqlx::query_as(
            "select flags, pending, body_ready from mail_row
             where account = $1 and folder = $2 and uidvalidity = $3 and uid = $4",
        )
        .bind(account)
        .bind(folder)
        .bind(validity)
        .bind(uid)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| "satır okunamadı".to_string())?;
        Ok(found.map(|(flags, pending, body_ready)| Row {
            flags: Flag::parse(&flags),
            pending: Flag::parse(&pending),
            body_ready,
        }))
    }
}

pub fn prioritize(queue: &mut Vec<i64>, uid: i64) {
    if let Some(index) = queue.iter().position(|item| *item == uid) {
        let chosen = queue.remove(index);
        queue.insert(0, chosen);
    }
}

pub struct Book {
    pool: PgPool,
}

impl Book {
    pub async fn open(url: &str) -> Result<Self, String> {
        let pool = crate::db::pool(url)
            .await
            .map_err(|_| "veritabanına bağlanılamadı".to_string())?;
        Ok(Self { pool })
    }

    pub fn from_pool(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn apply(
        &self,
        account: &str,
        folder: &str,
        validity: i64,
        changes: &[Change],
    ) -> Result<(), String> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| "yazma açılamadı".to_string())?;

        sqlx::query("delete from mail_row where account = $1 and folder = $2 and uidvalidity <> $3")
            .bind(account)
            .bind(folder)
            .bind(validity)
            .execute(&mut *tx)
            .await
            .map_err(|_| "eski klasör silinemedi".to_string())?;

        for change in changes {
            let Change::New { uid, flags } = change;
            let flags = join(flags);
            sqlx::query(
                "insert into mail_row (account, folder, uidvalidity, uid, flags, pending)
                 values ($1, $2, $3, $4, $5, '')
                 on conflict (account, folder, uidvalidity, uid)
                 do update set flags = excluded.flags, pending = mail_row.pending",
            )
            .bind(account)
            .bind(folder)
            .bind(validity)
            .bind(uid)
            .bind(flags)
            .execute(&mut *tx)
            .await
            .map_err(|_| "satır yazılamadı".to_string())?;
        }

        tx.commit()
            .await
            .map_err(|_| "yazma tamamlanamadı".to_string())
    }

    pub async fn ensure(&self, account: &str, folder: &str, validity: i64, uid: i64) -> Result<(), String> {
        self.apply(account, folder, validity, &[Change::New { uid, flags: vec![] }]).await
    }

    pub async fn clear_pending(&self, account: &str, folder: &str, validity: i64, uid: i64) -> Result<(), String> {
        sqlx::query("update mail_row set pending = '' where account = $1 and folder = $2 and uidvalidity = $3 and uid = $4")
            .bind(account).bind(folder).bind(validity).bind(uid)
            .execute(&self.pool).await.map_err(|_| "bekleyen silinemedi".to_string())?;
        Ok(())
    }

    pub(crate) async fn queued_writes(&self, account: &str) -> Result<Vec<(String, i64, i64, String)>, String> {
        sqlx::query_as(
            "select folder, uidvalidity, uid, pending from mail_row
             where account = $1 and pending <> '' order by folder, uidvalidity, uid limit 32",
        )
        .bind(account).fetch_all(&self.pool).await
        .map_err(|_| "bekleyenler okunamadı".to_string())
    }

    pub(crate) async fn clear_queued(&self, account: &str, folder: &str, validity: i64, uid: i64, pending: &str) -> Result<(), String> {
        sqlx::query(
            "update mail_row set pending = '' where account = $1 and folder = $2
             and uidvalidity = $3 and uid = $4 and pending = $5",
        )
        .bind(account).bind(folder).bind(validity).bind(uid).bind(pending)
        .execute(&self.pool).await.map_err(|_| "bekleyen silinemedi".to_string())?;
        Ok(())
    }

    pub(crate) async fn queue_flag(&self, account: &str, folder: &str, validity: i64, uid: i64, flag: Flag, add: bool) -> Result<(), String> {
        let name = flag.as_str();
        let operation = if add { name.to_string() } else { format!("-{name}") };
        sqlx::query(
            "update mail_row set pending = array_to_string(
                array_append(array_remove(array_remove(string_to_array(pending, ','), $5), '-' || $5), $6), ','
             ) where account = $1 and folder = $2 and uidvalidity = $3 and uid = $4
               and pending <> 'drop' and pending not like 'move:%'",
        )
        .bind(account).bind(folder).bind(validity).bind(uid).bind(name).bind(operation)
        .execute(&self.pool).await.map_err(|_| "yerel bayrak yazılamadı".to_string())?;
        Ok(())
    }

    pub(crate) async fn finish_flags(&self, account: &str, folder: &str, validity: i64, uids: &[i64], flag: Flag, add: bool, accepted: bool) -> Result<(), String> {
        let name = flag.as_str();
        let operation = if add { name.to_string() } else { format!("-{name}") };
        sqlx::query(
            "with applied as (update mail_row set flags = case
                when $7 and $8 then array_to_string(array_append(array_remove(string_to_array(flags, ','), $5), $5), ',')
                when $7 then array_to_string(array_remove(string_to_array(flags, ','), $5), ',')
                else flags end,
                pending = case when pending = 'drop' or pending like 'move:%' then pending
                    else array_to_string(array_remove(string_to_array(pending, ','), $6), ',') end
             where account = $1 and folder = $2 and uidvalidity = $3 and uid = any($4) returning uid, flags, pending)
             update message_text m set flags = array_to_string(case
                 when $5 = any(string_to_array(a.flags, ',')) then array_append(array_remove(string_to_array(m.flags, ','), $5), $5)
                 else array_remove(string_to_array(m.flags, ','), $5) end, ',')
             from applied a where m.account = $1 and m.folder = $2 and m.uidvalidity = $3 and m.uid = a.uid
               and $5 <> all(string_to_array(a.pending, ',')) and ('-' || $5) <> all(string_to_array(a.pending, ','))",
        )
        .bind(account).bind(folder).bind(validity).bind(uids).bind(name).bind(operation).bind(accepted).bind(add)
        .execute(&self.pool).await.map_err(|_| "bayrak sonucu yazılamadı".to_string())?;
        Ok(())
    }

    pub async fn accept_flag(&self, account: &str, folder: &str, validity: i64, uid: i64, flag: Flag) -> Result<(), String> {
        let current = self.flag_text(account, folder, validity, uid, "flags").await?;
        let pending = self.flag_text(account, folder, validity, uid, "pending").await?;
        let flags = merge_flag(&merge_flag(&current, &pending), flag.as_str());
        sqlx::query("update mail_row set flags = $5, pending = '' where account = $1 and folder = $2 and uidvalidity = $3 and uid = $4")
            .bind(account).bind(folder).bind(validity).bind(uid).bind(flags)
            .execute(&self.pool).await.map_err(|_| "bayrak kabul edilmedi".to_string())?;
        Ok(())
    }

    async fn flag_text(&self, account: &str, folder: &str, validity: i64, uid: i64, column: &str) -> Result<String, String> {
        let sql = match column {
            "flags" => "select flags from mail_row where account = $1 and folder = $2 and uidvalidity = $3 and uid = $4",
            "pending" => "select pending from mail_row where account = $1 and folder = $2 and uidvalidity = $3 and uid = $4",
            _ => return Err("kolon yok".to_string()),
        };
        sqlx::query_scalar(sql).bind(account).bind(folder).bind(validity).bind(uid).fetch_optional(&self.pool).await.map_err(|_| "bayrak okunamadı".to_string()).map(|found| found.unwrap_or_default())
    }

    pub async fn mark_local(
        &self,
        account: &str,
        folder: &str,
        validity: i64,
        uid: i64,
        flag: Flag,
    ) -> Result<(), String> {
        let pending = merge_flag(&self.flag_text(account, folder, validity, uid, "pending").await?, flag.as_str());
        sqlx::query(
            "update mail_row set pending = $5
             where account = $1 and folder = $2 and uidvalidity = $3 and uid = $4",
        )
        .bind(account)
        .bind(folder)
        .bind(validity)
        .bind(uid)
        .bind(pending)
        .execute(&self.pool)
        .await
        .map_err(|_| "yerel bayrak yazılamadı".to_string())?;
        Ok(())
    }

    pub async fn pending_of(&self, account: &str, uid: i64) -> Result<String, String> {
        let value: Option<String> = sqlx::query_scalar("select pending from mail_row where account = $1 and uid = $2")
            .bind(account).bind(uid).fetch_optional(&self.pool).await.map_err(|_| "bekleyen okunamadı".to_string())?;
        Ok(value.unwrap_or_default())
    }

    pub async fn row(
        &self,
        account: &str,
        folder: &str,
        validity: i64,
        uid: i64,
    ) -> Result<Option<Row>, String> {
        let found: Option<(String, String)> = sqlx::query_as(
            "select flags, pending from mail_row
             where account = $1 and folder = $2 and uidvalidity = $3 and uid = $4",
        )
        .bind(account)
        .bind(folder)
        .bind(validity)
        .bind(uid)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| "satır okunamadı".to_string())?;
        Ok(found.map(|(flags, pending)| Row {
            flags: Flag::parse(&flags),
            pending: Flag::parse(&pending),
            body_ready: false,
        }))
    }
}

fn join(flags: &[Flag]) -> String {
    flags.iter().map(|flag| flag.as_str()).collect::<Vec<_>>().join(",")
}
