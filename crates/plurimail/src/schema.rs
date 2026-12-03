pub const VERSION: i64 = 11;

pub async fn migrate(url: &str) -> Result<(), String> {
    let pool = crate::db::pool(url).await.map_err(|error| {
        let text = error.to_string();
        let mut masked = String::new();
        for (index, line) in text.lines().enumerate() {
            if index > 0 {
                masked.push('\n');
            }
            if line.contains("postgres://") {
                masked.push_str("postgres://***");
            } else {
                masked.push_str(line);
            }
        }
        format!("veritabanına bağlanılamadı: {masked}")
    })?;

    let mut tx = pool.begin().await.map_err(|_| "şema işlemi açılamadı".to_string())?;
    sqlx::query("select pg_advisory_xact_lock(904217)")
        .execute(&mut *tx)
        .await
        .map_err(|_| "şema kilidi alınamadı".to_string())?;
    migrate_locked(&mut tx).await?;
    tx.commit().await.map_err(|_| "şema işlemi tamamlanamadı".to_string())
}

async fn migrate_locked(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>) -> Result<(), String> {
    sqlx::query(
        "create table if not exists mail_row (
            account text not null,
            folder text not null,
            uidvalidity bigint not null,
            uid bigint not null,
            flags text not null,
            pending text not null,
            primary key (account, folder, uidvalidity, uid)
        )",
    )
    .execute(&mut **tx)
    .await
    .map_err(|_| "şema adımı başarısız: 1".to_string())?;

    sqlx::query(
        "create table if not exists folder_mark (
            account text not null,
            folder text not null,
            uidvalidity bigint not null,
            forward bigint not null,
            back bigint not null,
            point bigint not null,
            primary key (account, folder, uidvalidity)
        )",
    )
    .execute(&mut **tx)
    .await
    .map_err(|_| "şema adımı başarısız: 2".to_string())?;
sqlx::query("alter table mail_row add column if not exists body_ready boolean not null default false")
        .execute(&mut **tx)
        .await
        .map_err(|_| "şema adımı başarısız: 3".to_string())?;

    sqlx::query("create table if not exists schema_version (version bigint primary key)")
        .execute(&mut **tx)
        .await
        .map_err(|_| "şema adımı başarısız: 0".to_string())?;

    sqlx::query(
        "create table if not exists oauth_request (
            provider text primary key,
            state text not null
        )",
    )
    .execute(&mut **tx)
    .await
    .map_err(|_| "şema adımı başarısız: 6".to_string())?;
    sqlx::query(
        "create table if not exists oauth_account (
            provider text primary key,
            secret text not null
        )",
    )
    .execute(&mut **tx)
    .await
    .map_err(|_| "şema adımı başarısız: 7".to_string())?;

    sqlx::query(
        "create table if not exists app_user (
            id integer primary key,
            password text not null
        )",
    )
    .execute(&mut **tx)
    .await
    .map_err(|_| "şema adımı başarısız: 8".to_string())?;

    sqlx::query(
        "create table if not exists outbound (
            id text primary key,
            account text not null,
            message_id text not null,
            path text not null,
            status text not null,
            tries integer not null default 0,
            reply text not null default ''
        )",
    )
    .execute(&mut **tx)
    .await
    .map_err(|_| "şema adımı başarısız: 5".to_string())?;

    sqlx::query(
        "create table if not exists message_text (
            account text not null,
            folder text not null,
            uidvalidity bigint not null,
            uid bigint not null,
            sender text not null,
            subject text not null,
            preview text not null,
            body text not null,
            ready boolean not null,
            primary key (account, folder, uidvalidity, uid)
        )",
    )
    .execute(&mut **tx)
    .await
    .map_err(|_| "şema adımı başarısız: 4".to_string())?;

    sqlx::query("alter table message_text add column if not exists recipients text not null default ''")
        .execute(&mut **tx).await.ok();
    sqlx::query("alter table message_text add column if not exists copies text not null default ''")
        .execute(&mut **tx).await.ok();
    sqlx::query("alter table message_text add column if not exists origin text not null default ''")
.execute(&mut **tx)
.await
.map_err(|_| "şema adımı başarısız: message_text.origin".to_string())?;

    sqlx::query(
        "create table if not exists account (
            id bigserial primary key,
            address text not null unique,
            imap_host text not null,
            imap_port integer not null,
            smtp_host text not null,
            smtp_port integer not null,
            user_name text not null,
            secret text not null,
            status text not null
        )",
    )
    .execute(&mut **tx)
    .await
    .map_err(|_| "şema adımı başarısız: 9".to_string())?;
    sqlx::query(
        "create table if not exists folder (
            id bigserial primary key,
            account_id bigint not null references account(id),
            parent_id bigint references folder(id),
            path text not null,
            role text,
            uidvalidity bigint,
            forward_uid bigint not null default 0,
            back_uid bigint not null default 0,
            sync_point bigint not null default 0,
            exists_count bigint not null default 0,
            separator text not null default '/',
            unique (account_id, path)
        )",
    )
    .execute(&mut **tx)
    .await
    .map_err(|_| "şema adımı başarısız: 10".to_string())?;
    sqlx::query(
        "create table if not exists thread (
            id bigserial primary key,
            subject text not null,
            last_at timestamptz
        )",
    )
    .execute(&mut **tx)
    .await
    .map_err(|_| "şema adımı başarısız: 11".to_string())?;
    sqlx::query(
        "create table if not exists message (
            id bigserial primary key,
            account_id bigint not null references account(id),
            folder_id bigint not null references folder(id),
            uidvalidity bigint not null,
            uid bigint not null,
            thread_id bigint references thread(id),
            sender text not null,
            recipients text not null,
            subject text not null,
            sent_at timestamptz,
            size bigint not null,
            flags text not null,
            preview text not null,
            body_path text,
            body_size bigint,
            body_state text not null,
            load_images boolean not null default false,
            unique (folder_id, uidvalidity, uid)
        )",
    )
    .execute(&mut **tx)
    .await
    .map_err(|_| "şema adımı başarısız: 12".to_string())?;
    sqlx::query(
        "create table if not exists attachment (
            id bigserial primary key,
            message_id bigint not null references message(id),
            part_no integer not null,
            file_name text not null,
            content_type text not null,
            size bigint not null,
            path text,
            downloaded boolean not null,
            skipped boolean not null,
            unique (message_id, part_no)
        )",
    )
    .execute(&mut **tx)
    .await
    .map_err(|_| "şema adımı başarısız: 13".to_string())?;
    sqlx::query(
        "create table if not exists flag_op (
            id bigserial primary key,
            message_id bigint not null references message(id),
            flag text not null,
            status text not null,
            tries integer not null,
            unique (message_id, flag)
        )",
    )
    .execute(&mut **tx)
    .await
    .map_err(|_| "şema adımı başarısız: 14".to_string())?;

    for sql in [
        "alter table message_text add column if not exists sent_at timestamptz",
        "alter table message_text add column if not exists flags text not null default ''",
        "alter table message_text add column if not exists message_id text not null default ''",
        "alter table message_text add column if not exists references_header text not null default ''",
        "alter table message_text add column if not exists thread_id text not null default ''",
        "alter table message_text add column if not exists load_images boolean not null default false",
        "alter table message_text add column if not exists search_body text",
        "alter table message_text add column if not exists mime_parts jsonb",
    ] {
        sqlx::query(sql).execute(&mut **tx).await.map_err(|_| "şema adımı başarısız: 2".to_string())?;
    }
    sqlx::query("insert into schema_version (version) values (2) on conflict (version) do nothing")
        .execute(&mut **tx)
        .await
        .map_err(|_| "sürüm yazılamadı".to_string())?;
    sqlx::query(
        "insert into schema_version (version) values (0) on conflict (version) do nothing",
    )
    .execute(&mut **tx)
    .await
    .map_err(|_| "sürüm yazılamadı".to_string())?;

    sqlx::query("alter table folder add column if not exists exists_count bigint not null default 0")
        .execute(&mut **tx)
        .await
        .map_err(|_| "şema adımı başarısız: folder.exists_count".to_string())?;
    sqlx::query("alter table folder_mark add column if not exists modseq bigint")
        .execute(&mut **tx).await.map_err(|_| "şema adımı başarısız: folder_mark.modseq".to_string())?;
    sqlx::query("alter table folder_mark add column if not exists confirmed boolean not null default false")
        .execute(&mut **tx).await.map_err(|_| "şema adımı başarısız: folder_mark.confirmed".to_string())?;
    sqlx::query("alter table folder add column if not exists separator text not null default '/'")
        .execute(&mut **tx)
        .await
        .map_err(|_| "şema adımı başarısız: folder.separator".to_string())?;
    sqlx::query("alter table outbound add column if not exists tries integer not null default 0")
        .execute(&mut **tx)
        .await
        .map_err(|_| "şema adımı başarısız: outbound.tries".to_string())?;
    sqlx::query("alter table outbound add column if not exists reply text not null default ''")
        .execute(&mut **tx)
        .await
        .map_err(|_| "şema adımı başarısız: outbound.reply".to_string())?;
    sqlx::query("alter table outbound add column if not exists next_attempt_at timestamptz not null default now()")
        .execute(&mut **tx).await.map_err(|_| "şema adımı başarısız: outbound.next_attempt_at".to_string())?;
    sqlx::query("create index if not exists outbound_bekleyen on outbound (next_attempt_at, id) where status in ('kuyrukta','kopya_yok','verildi')")
        .execute(&mut **tx).await.map_err(|_| "şema adımı başarısız: outbound_bekleyen".to_string())?;
    sqlx::query(
        "create index if not exists message_text_liste
         on message_text (account, folder, sent_at desc nulls last, uid desc)",
    )
    .execute(&mut **tx)
    .await
    .map_err(|_| "şema adımı başarısız: message_text_liste".to_string())?;
    sqlx::query("create index if not exists mail_row_bekleyen on mail_row (account, folder, uidvalidity, uid) where pending <> ''")
        .execute(&mut **tx).await.map_err(|_| "şema adımı başarısız: mail_row_bekleyen".to_string())?;
    sqlx::query("create index if not exists message_text_eksik on message_text (account, folder, uidvalidity, uid desc) where not ready")
        .execute(&mut **tx).await.map_err(|_| "şema adımı başarısız: message_text_eksik".to_string())?;
    sqlx::query("create index if not exists message_text_arama_bekleyen on message_text (account, folder, uidvalidity, uid)
                 where ready and search_body is null")
        .execute(&mut **tx).await.map_err(|_| "arama dolum indeksi yazılamadı".to_string())?;
    let search_index = format!(
        "do $$ declare extension_schema text; begin
           if current_schema() = 'public' and exists (select 1 from pg_available_extensions where name = 'pg_trgm') then
               create extension if not exists pg_trgm with schema public;
               select n.nspname into extension_schema from pg_extension e join pg_namespace n on n.oid=e.extnamespace
                   where e.extname = 'pg_trgm';
               execute format('create index if not exists message_text_arama on message_text using gin
                   ({} %I.gin_trgm_ops) where ready and body <> '''' and search_body is not null', extension_schema);
           end if;
         exception when insufficient_privilege or feature_not_supported then null;
         end $$", crate::mailbox::SEARCH_DOCUMENT.replace('\'', "''"),
    );
    sqlx::query(sqlx::AssertSqlSafe(search_index)).execute(&mut **tx).await
        .map_err(|_| "arama indeksi yazılamadı".to_string())?;
    let schema: String = sqlx::query_scalar("select current_schema()::text").fetch_one(&mut **tx).await
        .map_err(|_| "sayaç şeması okunamadı".to_string())?;
    let schema = format!("\"{}\"", schema.replace('"', "\"\""));
    sqlx::query("create table if not exists mail_revision (account text primary key, revision bigint not null)")
        .execute(&mut **tx).await.map_err(|_| "sayaç şeması yazılamadı".to_string())?;
    let bump = format!(
        "create or replace function {schema}.bump_mail_revision() returns trigger language plpgsql as $$
         begin
            if TG_OP = 'INSERT' then
                insert into {schema}.mail_revision as r select distinct account, 1 from new_rows order by account
                    on conflict(account) do update set revision = r.revision + 1;
            elsif TG_OP = 'DELETE' then
                insert into {schema}.mail_revision as r select distinct account, 1 from old_rows order by account
                    on conflict(account) do update set revision = r.revision + 1;
            else
                insert into {schema}.mail_revision as r select account, 1 from
                    (select account from new_rows union select account from old_rows) touched order by account
                    on conflict(account) do update set revision = r.revision + 1;
            end if;
            return null;
         end $$",
    );
    sqlx::query(sqlx::AssertSqlSafe(bump)).execute(&mut **tx).await.map_err(|_| "sayaç tetikleyicisi yazılamadı".to_string())?;
    for table in ["message_text", "mail_row"] {
        for (name, operation, relation) in [
            ("mail_revision_insert", "insert", "new table as new_rows"),
            ("mail_revision_update", "update", "old table as old_rows new table as new_rows"),
            ("mail_revision_delete", "delete", "old table as old_rows"),
        ] {
            let sql = format!("create or replace trigger {name} after {operation} on {table} referencing {relation}
                for each statement execute function {schema}.bump_mail_revision()");
            sqlx::query(sqlx::AssertSqlSafe(sql)).execute(&mut **tx).await.map_err(|_| "sayaç tetikleyicisi kurulamadı".to_string())?;
        }
    }
    sqlx::query("insert into schema_version (version) values (3) on conflict (version) do nothing")
        .execute(&mut **tx).await.map_err(|_| "sürüm yazılamadı".to_string())?;

    sqlx::query(
        "create table if not exists local_folder (
             id bigserial primary key,
             account_id bigint not null references account(id) on delete cascade,
             ad text not null,
             sabit boolean not null default false,
             sira integer not null default 0,
             unique (account_id, ad)
         )",
    )
    .execute(&mut **tx)
    .await
    .map_err(|_| "şema adımı başarısız: local_folder".to_string())?;
    sqlx::query(
        "create table if not exists folder_map (
             account_id bigint not null references account(id) on delete cascade,
             server_path text not null,
             local_folder_id bigint not null references local_folder(id) on delete cascade,
             primary key (account_id, server_path)
         )",
    )
    .execute(&mut **tx)
    .await
    .map_err(|_| "şema adımı başarısız: folder_map".to_string())?;
    sqlx::query(
        "insert into local_folder (account_id, ad, sabit, sira)
         select a.id, f.ad, true, f.sira from account a
         cross join (values ('Gelen Kutusu', 0), ('Gönderilen', 1), ('Taslaklar', 2),
                            ('Çöp Kutusu', 3), ('Gereksiz', 4), ('Arşiv', 5)) as f(ad, sira)
         where not exists (select 1 from schema_version where version = 10)
           and not exists (select 1 from local_folder lf where lf.account_id = a.id and lf.ad = f.ad)",
    )
    .execute(&mut **tx)
    .await
    .map_err(|_| "şema adımı başarısız: local_folder tohum".to_string())?;
    sqlx::query("insert into schema_version (version) values (4) on conflict (version) do nothing")
        .execute(&mut **tx).await.map_err(|_| "sürüm yazılamadı".to_string())?;

    for sql in [
        "alter table folder alter column separator drop not null",
        "alter table folder add column if not exists selectable boolean not null default true",
        "alter table folder add column if not exists present boolean not null default true",
        "alter table local_folder add column if not exists role text",
        "update local_folder lf set role = defaults.role, sabit = true
         from (values ('Gelen Kutusu', 'gelen'), ('Gönderilen', 'gonderilmis'), ('Taslaklar', 'taslak'),
                      ('Çöp Kutusu', 'cop'), ('Gereksiz', 'gereksiz'), ('Arşiv', 'arsiv')) defaults(ad, role)
         where not exists (select 1 from schema_version where version = 10)
           and lf.ad = defaults.ad and (lf.role is distinct from defaults.role or not lf.sabit)",
        "create unique index if not exists local_folder_account_role on local_folder (account_id, role)",
        "create unique index if not exists local_folder_account_identity on local_folder (account_id, id)",
        "alter table folder_map add column if not exists needs_review boolean not null default false",
        "update folder_map fm set needs_review = true where not needs_review and (
           not exists (select 1 from folder f where f.account_id = fm.account_id and f.path = fm.server_path)
           or not exists (select 1 from local_folder lf where lf.account_id = fm.account_id and lf.id = fm.local_folder_id)
           or exists (select 1 from folder_map other where other.account_id = fm.account_id
                      and other.local_folder_id = fm.local_folder_id and other.server_path <> fm.server_path
                      and not other.needs_review))",
        "create unique index if not exists folder_map_account_local on folder_map (account_id, local_folder_id) where not needs_review",
        "do $$ begin
           alter table folder_map add constraint folder_map_local_account
               foreign key (account_id, local_folder_id) references local_folder (account_id, id) not valid;
         exception when duplicate_object then null; end $$",
        "do $$ begin
           alter table folder_map add constraint folder_map_server_account
               foreign key (account_id, server_path) references folder (account_id, path) not valid;
         exception when duplicate_object then null; end $$",
    ] {
        sqlx::query(sql).execute(&mut **tx).await.map_err(|error| format!("klasör şeması kurulamadı: {error}"))?;
    }
    sqlx::query("insert into schema_version (version) values (5) on conflict (version) do nothing")
        .execute(&mut **tx).await.map_err(|_| "sürüm yazılamadı".to_string())?;

    for sql in [
        "alter table account add column if not exists imap_security text check (imap_security in ('tls', 'starttls', 'plain'))",
        "alter table account add column if not exists smtp_security text check (smtp_security in ('tls', 'starttls', 'plain'))",
        "alter table account add column if not exists smtp_user text",
        "alter table account add column if not exists smtp_secret text",
        "alter table account add column if not exists smtp_enabled boolean not null default true",
    ] {
        sqlx::query(sql).execute(&mut **tx).await.map_err(|_| "hesap bağlantı şeması kurulamadı".to_string())?;
    }
    sqlx::query("insert into schema_version (version) values (6) on conflict (version) do nothing")
        .execute(&mut **tx).await.map_err(|_| "sürüm yazılamadı".to_string())?;

    for sql in [
        "alter table account add column if not exists recipient_header text not null default ''
         check (recipient_header in ('', 'x-original-to', 'delivered-to', 'x-envelope-to'))",
        "create table if not exists sender_identity (
            account_id bigint not null references account(id) on delete cascade,
            address text not null check (address = lower(address)),
            smtp_host text,
            smtp_port integer check (smtp_port between 1 and 65535),
            smtp_security text check (smtp_security in ('tls', 'starttls', 'plain')),
            smtp_user text,
            smtp_secret text,
            primary key (account_id, address),
            check (num_nonnulls(smtp_host, smtp_port, smtp_security, smtp_user, smtp_secret) in (0, 5))
        )",
        "alter table outbound add column if not exists sender_address text",
        "insert into schema_version (version) values (7) on conflict (version) do nothing",
    ] {
        sqlx::query(sql).execute(&mut **tx).await.map_err(|error| format!("gönderen adresi şeması kurulamadı: {error}"))?;
    }
    sqlx::query("alter table account add column if not exists oauth_provider text")
        .execute(&mut **tx).await.map_err(|_| "hesap yetkilendirme şeması kurulamadı".to_string())?;
    sqlx::query("insert into schema_version (version) values (8) on conflict (version) do nothing")
        .execute(&mut **tx).await.map_err(|_| "sürüm yazılamadı".to_string())?;
    let provider_schema: bool = sqlx::query_scalar("select exists(select 1 from schema_version where version = 9)")
        .fetch_one(&mut **tx).await.map_err(|_| "OAuth şema sürümü okunamadı.".to_string())?;
    if !provider_schema {
        for statement in [
            "alter table account drop constraint if exists account_oauth_provider_check",
            "alter table account add constraint account_oauth_provider_check check (oauth_provider in ('microsoft', 'google', 'yandex'))",
            "insert into schema_version (version) values (9)",
        ] {
            sqlx::query(statement).execute(&mut **tx).await.map_err(|_| "OAuth sağlayıcı şeması kurulamadı.".to_string())?;
        }
    }
    migrate_folder_defaults(tx).await?;
    migrate_sidebar_order(tx).await
}

async fn migrate_folder_defaults(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>) -> Result<(), String> {
    let migrated: bool = sqlx::query_scalar("select exists(select 1 from schema_version where version = 10)")
        .fetch_one(&mut **tx).await.map_err(|_| "Standart klasör şema sürümü okunamadı.")?;
    if migrated { return Ok(()); }

    sqlx::query("alter table account add column if not exists folder_setup_pending boolean not null default false")
        .execute(&mut **tx).await.map_err(|_| "Otomatik klasör bağlantısı alanı eklenemedi.")?;

    for (role, name) in [("cop", crate::accounts::TRASH_FOLDER_LABEL), ("gereksiz", crate::accounts::JUNK_FOLDER_LABEL)] {
        sqlx::query(
            "update local_folder custom set ad = (
                select format('%s (özel klasör %s)', $2::text, n)
                from generate_series(1, (select count(*) + 1 from local_folder where account_id = custom.account_id)) n
                where not exists (select 1 from local_folder used where used.account_id = custom.account_id
                                  and used.ad = format('%s (özel klasör %s)', $2::text, n))
                order by n limit 1
             ) from local_folder standard
             where standard.account_id = custom.account_id and standard.role = $1
               and custom.id <> standard.id and custom.ad = $2",
        ).bind(role).bind(name).execute(&mut **tx).await.map_err(|_| "Aynı adlı özel klasör korunamadı.")?;
        sqlx::query("update local_folder set ad = $2 where role = $1 and ad <> $2")
            .bind(role).bind(name).execute(&mut **tx).await.map_err(|_| "Standart klasör adı güncellenemedi.")?;
    }

    sqlx::query("insert into schema_version (version) values (10)")
        .execute(&mut **tx).await.map_err(|_| "Standart klasör şema sürümü yazılamadı.".to_string())?;
    Ok(())
}

async fn migrate_sidebar_order(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>) -> Result<(), String> {
    let migrated: bool = sqlx::query_scalar("select exists(select 1 from schema_version where version = $1)")
        .bind(VERSION)
        .fetch_one(&mut **tx).await.map_err(|_| "Hesap sırası şema sürümü okunamadı.")?;
    if migrated { return Ok(()); }

    for statement in [
        "alter table account add column sidebar_position bigint",
        "update account set sidebar_position = ordered.position
         from (select id, row_number() over (order by address) as position from account) ordered
         where account.id = ordered.id",
    ] {
        sqlx::query(statement).execute(&mut **tx).await.map_err(|_| "Hesap sırası şeması kurulamadı.")?;
    }
    sqlx::query("insert into schema_version (version) values ($1)")
        .bind(VERSION).execute(&mut **tx).await.map_err(|_| "Hesap sırası şeması kurulamadı.")?;
    Ok(())
}

/// Yalnız test çağırır. Sürümü yazar, sonraki adım bozuktur.
/// İşlem geri alınca o sürüm de geri gelir.
pub async fn migrate_then_fail(url: &str) -> Result<(), String> {
    let pool = crate::db::pool(url)
        .await
        .map_err(|_| "veritabanına bağlanılamadı".to_string())?;
    let mut tx = pool
        .begin()
        .await
        .map_err(|_| "şema işlemi açılamadı".to_string())?;

    sqlx::query("insert into schema_version (version) values (99)")
        .execute(&mut *tx)
        .await
        .map_err(|_| "sürüm yazılamadı".to_string())?;
    sqlx::query("bu bir sql değildir")
        .execute(&mut *tx)
        .await
        .map_err(|_| "şema adımı başarısız".to_string())?;

    tx.commit()
        .await
        .map_err(|_| "şema işlemi tamamlanamadı".to_string())
}
