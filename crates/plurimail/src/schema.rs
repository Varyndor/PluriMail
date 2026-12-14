// Bu dosyaya uygulanan AGPL-3.0 ek koşulları depo kökündeki NOTICE.md dosyasındadır.

use crate::locale::{Language, operator_language};

pub const VERSION: i64 = 14;
const SIDEBAR_ORDER_VERSION: i64 = 11;
const HISTORICAL_TRASH_FOLDER_LABEL: &str = "Silinen Ögeler";
const HISTORICAL_JUNK_FOLDER_LABEL: &str = "Gereksiz E-posta";
const ENGLISH_FOLDERS: [(&str, &str); 6] = [
    ("gelen", "Inbox"), ("gonderilmis", "Sent"), ("taslak", "Drafts"),
    ("cop", "Trash"), ("gereksiz", "Spam"), ("arsiv", "Archive"),
];
const FOLDER_ROLE_RENAMES: [(&str, &str); 6] = [
    ("gelen", "inbox"), ("gonderilmis", "sent"), ("taslak", "drafts"),
    ("cop", "trash"), ("gereksiz", "spam"), ("arsiv", "archive"),
];
const OUTBOUND_STATE_RENAMES: [(&str, &str); 9] = [
    ("hazirlaniyor", "preparing"), ("kuyrukta", "queued"), ("verildi", "sending"),
    ("kabul", "accepted"), ("kopya_yok", "no_copy"), ("kopya_inceleme", "copy_review"),
    ("belirsiz", "uncertain"), ("hata", "failed"), ("izin_gerekli", "consent_required"),
];

pub async fn migrate(url: &str) -> Result<(), String> {
    migrate_in(url, operator_language()).await
}

pub async fn migrate_in(url: &str, language: Language) -> Result<(), String> {
    let pool = crate::db::pool(url).await.map_err(|_| language.ui("operator-db-connect"))?;

    let mut tx = pool.begin().await.map_err(|_| language.ui("operator-schema-begin").to_string())?;
    sqlx::query("select pg_advisory_xact_lock(904217)")
        .execute(&mut *tx)
        .await
        .map_err(|_| language.ui("operator-schema-lock").to_string())?;
    migrate_locked(&mut tx, language).await?;
    tx.commit().await.map_err(|_| language.ui("operator-schema-commit").to_string())
}

async fn migrate_locked(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, language: Language) -> Result<(), String> {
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
    .map_err(|_| language.ui_with("operator-schema-step", &[("step", "1")]))?;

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
    .map_err(|_| language.ui_with("operator-schema-step", &[("step", "2")]))?;
sqlx::query("alter table mail_row add column if not exists body_ready boolean not null default false")
        .execute(&mut **tx)
        .await
        .map_err(|_| language.ui_with("operator-schema-step", &[("step", "3")]))?;

    sqlx::query("create table if not exists schema_version (version bigint primary key)")
        .execute(&mut **tx)
        .await
        .map_err(|_| language.ui_with("operator-schema-step", &[("step", "0")]))?;

    sqlx::query(
        "create table if not exists oauth_request (
            provider text primary key,
            state text not null
        )",
    )
    .execute(&mut **tx)
    .await
    .map_err(|_| language.ui_with("operator-schema-step", &[("step", "6")]))?;
    sqlx::query(
        "create table if not exists oauth_account (
            provider text primary key,
            secret text not null
        )",
    )
    .execute(&mut **tx)
    .await
    .map_err(|_| language.ui_with("operator-schema-step", &[("step", "7")]))?;

    sqlx::query(
        "create table if not exists app_user (
            id integer primary key,
            password text not null
        )",
    )
    .execute(&mut **tx)
    .await
    .map_err(|_| language.ui_with("operator-schema-step", &[("step", "8")]))?;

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
    .map_err(|_| language.ui_with("operator-schema-step", &[("step", "5")]))?;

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
    .map_err(|_| language.ui_with("operator-schema-step", &[("step", "4")]))?;

    sqlx::query("alter table message_text add column if not exists recipients text not null default ''")
        .execute(&mut **tx).await.ok();
    sqlx::query("alter table message_text add column if not exists copies text not null default ''")
        .execute(&mut **tx).await.ok();
    sqlx::query("alter table message_text add column if not exists origin text not null default ''")
.execute(&mut **tx)
.await
.map_err(|_| language.ui_with("operator-schema-step", &[("step", "message_text.origin")]))?;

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
    .map_err(|_| language.ui_with("operator-schema-step", &[("step", "9")]))?;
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
    .map_err(|_| language.ui_with("operator-schema-step", &[("step", "10")]))?;
    sqlx::query(
        "create table if not exists thread (
            id bigserial primary key,
            subject text not null,
            last_at timestamptz
        )",
    )
    .execute(&mut **tx)
    .await
    .map_err(|_| language.ui_with("operator-schema-step", &[("step", "11")]))?;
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
    .map_err(|_| language.ui_with("operator-schema-step", &[("step", "12")]))?;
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
    .map_err(|_| language.ui_with("operator-schema-step", &[("step", "13")]))?;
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
    .map_err(|_| language.ui_with("operator-schema-step", &[("step", "14")]))?;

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
        sqlx::query(sql).execute(&mut **tx).await.map_err(|_| language.ui_with("operator-schema-step", &[("step", "2")]))?;
    }
    sqlx::query("insert into schema_version (version) values (2) on conflict (version) do nothing")
        .execute(&mut **tx)
        .await
        .map_err(|_| language.ui("operator-schema-version").to_string())?;
    sqlx::query(
        "insert into schema_version (version) values (0) on conflict (version) do nothing",
    )
    .execute(&mut **tx)
    .await
    .map_err(|_| language.ui("operator-schema-version").to_string())?;

    sqlx::query("alter table folder add column if not exists exists_count bigint not null default 0")
        .execute(&mut **tx)
        .await
        .map_err(|_| language.ui_with("operator-schema-step", &[("step", "folder.exists_count")]))?;
    sqlx::query("alter table folder_mark add column if not exists modseq bigint")
        .execute(&mut **tx).await.map_err(|_| language.ui_with("operator-schema-step", &[("step", "folder_mark.modseq")]))?;
    sqlx::query("alter table folder_mark add column if not exists confirmed boolean not null default false")
        .execute(&mut **tx).await.map_err(|_| language.ui_with("operator-schema-step", &[("step", "folder_mark.confirmed")]))?;
    sqlx::query("alter table folder add column if not exists separator text not null default '/'")
        .execute(&mut **tx)
        .await
        .map_err(|_| language.ui_with("operator-schema-step", &[("step", "folder.separator")]))?;
    sqlx::query("alter table outbound add column if not exists tries integer not null default 0")
        .execute(&mut **tx)
        .await
        .map_err(|_| language.ui_with("operator-schema-step", &[("step", "outbound.tries")]))?;
    sqlx::query("alter table outbound add column if not exists reply text not null default ''")
        .execute(&mut **tx)
        .await
        .map_err(|_| language.ui_with("operator-schema-step", &[("step", "outbound.reply")]))?;
    sqlx::query("alter table outbound add column if not exists next_attempt_at timestamptz not null default now()")
        .execute(&mut **tx).await.map_err(|_| language.ui_with("operator-schema-step", &[("step", "outbound.next_attempt_at")]))?;
    sqlx::query("create index if not exists outbound_bekleyen on outbound (next_attempt_at, id) where status in ('kuyrukta','kopya_yok','verildi')")
        .execute(&mut **tx).await.map_err(|_| language.ui_with("operator-schema-step", &[("step", "outbound_bekleyen")]))?;
    sqlx::query(
        "create index if not exists message_text_liste
         on message_text (account, folder, sent_at desc nulls last, uid desc)",
    )
    .execute(&mut **tx)
    .await
    .map_err(|_| language.ui_with("operator-schema-step", &[("step", "message_text_liste")]))?;
    sqlx::query("create index if not exists mail_row_bekleyen on mail_row (account, folder, uidvalidity, uid) where pending <> ''")
        .execute(&mut **tx).await.map_err(|_| language.ui_with("operator-schema-step", &[("step", "mail_row_bekleyen")]))?;
    sqlx::query("create index if not exists message_text_eksik on message_text (account, folder, uidvalidity, uid desc) where not ready")
        .execute(&mut **tx).await.map_err(|_| language.ui_with("operator-schema-step", &[("step", "message_text_eksik")]))?;
    sqlx::query("create index if not exists message_text_arama_bekleyen on message_text (account, folder, uidvalidity, uid)
                 where ready and search_body is null")
        .execute(&mut **tx).await.map_err(|_| language.ui("operator-schema-fill-index").to_string())?;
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
        .map_err(|_| language.ui("operator-schema-search-index").to_string())?;
    let schema: String = sqlx::query_scalar("select current_schema()::text").fetch_one(&mut **tx).await
        .map_err(|_| language.ui("operator-schema-counter-read").to_string())?;
    let schema = format!("\"{}\"", schema.replace('"', "\"\""));
    sqlx::query("create table if not exists mail_revision (account text primary key, revision bigint not null)")
        .execute(&mut **tx).await.map_err(|_| language.ui("operator-schema-counter-write").to_string())?;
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
    sqlx::query(sqlx::AssertSqlSafe(bump)).execute(&mut **tx).await.map_err(|_| language.ui("operator-schema-trigger-write").to_string())?;
    for table in ["message_text", "mail_row"] {
        for (name, operation, relation) in [
            ("mail_revision_insert", "insert", "new table as new_rows"),
            ("mail_revision_update", "update", "old table as old_rows new table as new_rows"),
            ("mail_revision_delete", "delete", "old table as old_rows"),
        ] {
            let sql = format!("create or replace trigger {name} after {operation} on {table} referencing {relation}
                for each statement execute function {schema}.bump_mail_revision()");
            sqlx::query(sqlx::AssertSqlSafe(sql)).execute(&mut **tx).await.map_err(|_| language.ui("operator-schema-trigger-install").to_string())?;
        }
    }
    sqlx::query("insert into schema_version (version) values (3) on conflict (version) do nothing")
        .execute(&mut **tx).await.map_err(|_| language.ui("operator-schema-version").to_string())?;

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
    .map_err(|_| language.ui_with("operator-schema-step", &[("step", "local_folder")]))?;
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
    .map_err(|_| language.ui_with("operator-schema-step", &[("step", "folder_map")]))?;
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
    .map_err(|_| language.ui_with("operator-schema-step", &[("step", "local_folder tohum")]))?;
    sqlx::query("insert into schema_version (version) values (4) on conflict (version) do nothing")
        .execute(&mut **tx).await.map_err(|_| language.ui("operator-schema-version").to_string())?;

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
        sqlx::query(sql).execute(&mut **tx).await.map_err(|error| language.ui_with("operator-schema-folders", &[("error", &error.to_string())]))?;
    }
    sqlx::query("insert into schema_version (version) values (5) on conflict (version) do nothing")
        .execute(&mut **tx).await.map_err(|_| language.ui("operator-schema-version").to_string())?;

    for sql in [
        "alter table account add column if not exists imap_security text check (imap_security in ('tls', 'starttls', 'plain'))",
        "alter table account add column if not exists smtp_security text check (smtp_security in ('tls', 'starttls', 'plain'))",
        "alter table account add column if not exists smtp_user text",
        "alter table account add column if not exists smtp_secret text",
        "alter table account add column if not exists smtp_enabled boolean not null default true",
    ] {
        sqlx::query(sql).execute(&mut **tx).await.map_err(|_| language.ui("operator-schema-accounts").to_string())?;
    }
    sqlx::query("insert into schema_version (version) values (6) on conflict (version) do nothing")
        .execute(&mut **tx).await.map_err(|_| language.ui("operator-schema-version").to_string())?;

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
        sqlx::query(sql).execute(&mut **tx).await.map_err(|error| language.ui_with("operator-schema-senders", &[("error", &error.to_string())]))?;
    }
    sqlx::query("alter table account add column if not exists oauth_provider text")
        .execute(&mut **tx).await.map_err(|_| language.ui("operator-schema-auth").to_string())?;
    sqlx::query("insert into schema_version (version) values (8) on conflict (version) do nothing")
        .execute(&mut **tx).await.map_err(|_| language.ui("operator-schema-version").to_string())?;
    let provider_schema: bool = sqlx::query_scalar("select exists(select 1 from schema_version where version = 9)")
        .fetch_one(&mut **tx).await.map_err(|_| language.ui("operator-schema-oauth-version").to_string())?;
    if !provider_schema {
        for statement in [
            "alter table account drop constraint if exists account_oauth_provider_check",
            "alter table account add constraint account_oauth_provider_check check (oauth_provider in ('microsoft', 'google', 'yandex'))",
            "insert into schema_version (version) values (9)",
        ] {
            sqlx::query(statement).execute(&mut **tx).await.map_err(|_| language.ui("operator-schema-oauth").to_string())?;
        }
    }
    migrate_folder_defaults(tx, language).await?;
    migrate_sidebar_order(tx, language).await?;
    migrate_message_body_state(tx, language).await?;
    migrate_folder_names(tx, language).await?;
    migrate_machine_names(tx, language).await
}

async fn migrate_folder_defaults(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, language: Language) -> Result<(), String> {
    let migrated: bool = sqlx::query_scalar("select exists(select 1 from schema_version where version = 10)")
        .fetch_one(&mut **tx).await.map_err(|_| language.ui("operator-schema-role-version"))?;
    if migrated { return Ok(()); }

    sqlx::query("alter table account add column if not exists folder_setup_pending boolean not null default false")
        .execute(&mut **tx).await.map_err(|_| language.ui("operator-schema-role-field"))?;

    for (role, name) in [("cop", HISTORICAL_TRASH_FOLDER_LABEL), ("gereksiz", HISTORICAL_JUNK_FOLDER_LABEL)] {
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
        ).bind(role).bind(name).execute(&mut **tx).await.map_err(|_| language.ui("operator-schema-role-custom"))?;
        sqlx::query("update local_folder set ad = $2 where role = $1 and ad <> $2")
            .bind(role).bind(name).execute(&mut **tx).await.map_err(|_| language.ui("operator-schema-role-name"))?;
    }

    sqlx::query("insert into schema_version (version) values (10)")
        .execute(&mut **tx).await.map_err(|_| language.ui("operator-schema-role-save").to_string())?;
    Ok(())
}

async fn migrate_sidebar_order(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, language: Language) -> Result<(), String> {
    let migrated: bool = sqlx::query_scalar("select exists(select 1 from schema_version where version = $1)")
        .bind(SIDEBAR_ORDER_VERSION)
        .fetch_one(&mut **tx).await.map_err(|_| language.ui("operator-schema-order-version"))?;
    if migrated { return Ok(()); }

    for statement in [
        "alter table account add column sidebar_position bigint",
        "update account set sidebar_position = ordered.position
         from (select id, row_number() over (order by address) as position from account) ordered
         where account.id = ordered.id",
    ] {
        sqlx::query(statement).execute(&mut **tx).await.map_err(|_| language.ui("operator-schema-order"))?;
    }
    sqlx::query("insert into schema_version (version) values ($1)")
        .bind(SIDEBAR_ORDER_VERSION).execute(&mut **tx).await.map_err(|_| language.ui("operator-schema-order"))?;
    Ok(())
}

async fn migrate_message_body_state(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, language: Language) -> Result<(), String> {
    let migrated: bool = sqlx::query_scalar("select exists(select 1 from schema_version where version = 12)")
        .fetch_one(&mut **tx).await.map_err(|_| language.ui("operator-schema-body-version"))?;
    if migrated { return Ok(()); }

    sqlx::query("alter table message_text add column body_state text
                 constraint message_text_body_state_check check (body_state in ('content', 'too_large', 'unreadable'))")
        .execute(&mut **tx).await.map_err(|_| language.ui("operator-schema-body-column"))?;
    sqlx::query("insert into schema_version (version) values (12)")
        .execute(&mut **tx).await.map_err(|_| language.ui("operator-schema-body-save"))?;
    Ok(())
}

/// Moves the six system records to English names without touching their ids,
/// mappings, IMAP paths, order, or a user folder with the same canonical name.
async fn migrate_folder_names(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, language: Language) -> Result<(), String> {
    let migrated: bool = sqlx::query_scalar("select exists(select 1 from schema_version where version = 13)")
        .fetch_one(&mut **tx).await.map_err(|_| language.ui("operator-schema-folder-name-version"))?;
    if migrated { return Ok(()); }

    for (role, canonical) in ENGLISH_FOLDERS {
        sqlx::query(
            "with standard as (
                 select lf.id, lf.account_id, lf.ad
                 from local_folder lf
                 where lf.role = $1
             ), chosen as (
                 select standard.id,
                        case
                            when not exists (
                                select 1 from local_folder other
                                where other.account_id = standard.account_id
                                  and other.id <> standard.id and other.ad = $2
                            ) then $2
                            else (
                                select candidate.ad
                                from (
                                    select 1 as sira, format('%s (System)', $2::text) as ad
                                    union all
                                    select n + 1, format('%s (System %s)', $2::text, n)
                                    from generate_series(2, 1000) n
                                ) candidate
                                where not exists (
                                    select 1 from local_folder used
                                    where used.account_id = standard.account_id
                                      and used.id <> standard.id and used.ad = candidate.ad
                                )
                                order by candidate.sira
                                limit 1
                            )
                        end as ad
                 from standard
             )
             update local_folder lf
             set ad = chosen.ad
             from chosen
             where lf.id = chosen.id and lf.ad is distinct from chosen.ad",
        )
        .bind(role).bind(canonical)
        .execute(&mut **tx)
        .await
        .map_err(|_| language.ui("operator-schema-folder-name"))?;
    }
    sqlx::query("insert into schema_version (version) values (13)")
        .execute(&mut **tx)
        .await
        .map_err(|_| language.ui("operator-schema-folder-name-save"))?;
    Ok(())
}

/// Moves machine role and sending-state values to their English canonical names.
async fn migrate_machine_names(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, language: Language) -> Result<(), String> {
    let migrated: bool = sqlx::query_scalar("select exists(select 1 from schema_version where version = 14)")
        .fetch_one(&mut **tx).await.map_err(|_| language.ui("operator-schema-machine-version"))?;
    if migrated { return Ok(()); }

    let unknown_role: Option<String> = sqlx::query_scalar(
        "select role from local_folder
         where role is not null and role not in
           ('gelen','gonderilmis','taslak','cop','gereksiz','arsiv',
            'inbox','sent','drafts','trash','spam','archive')
         limit 1",
    ).fetch_optional(&mut **tx).await.map_err(|_| language.ui("operator-schema-machine"))?;
    if let Some(role) = unknown_role {
        return Err(language.ui_with("operator-schema-machine-role", &[("role", &role)]));
    }

    let role_conflict: Option<(String, String)> = sqlx::query_as(
        "select legacy.role, canonical.role
         from (values ('gelen','inbox'), ('gonderilmis','sent'), ('taslak','drafts'),
                      ('cop','trash'), ('gereksiz','spam'), ('arsiv','archive'))
              as map(legacy, canonical)
         join local_folder legacy on legacy.role = map.legacy
         join local_folder canonical on canonical.account_id = legacy.account_id
           and canonical.role = map.canonical and canonical.id <> legacy.id
         limit 1",
    ).fetch_optional(&mut **tx).await.map_err(|_| language.ui("operator-schema-machine"))?;
    if let Some((legacy, canonical)) = role_conflict {
        return Err(language.ui_with("operator-schema-machine-role-conflict",
            &[("role", &legacy), ("canonical", &canonical)]));
    }

    let unknown_state: Option<String> = sqlx::query_scalar(
        "select status from outbound
         where status not in
           ('hazirlaniyor','kuyrukta','verildi','kabul','kopya_yok','kopya_inceleme',
            'belirsiz','hata','izin_gerekli','preparing','queued','sending','accepted',
            'no_copy','copy_review','uncertain','failed','consent_required')
         limit 1",
    ).fetch_optional(&mut **tx).await.map_err(|_| language.ui("operator-schema-machine"))?;
    if let Some(state) = unknown_state {
        return Err(language.ui_with("operator-schema-machine-state", &[("state", &state)]));
    }

    for (legacy, canonical) in FOLDER_ROLE_RENAMES {
        sqlx::query("update local_folder set role = $2 where role = $1")
            .bind(legacy).bind(canonical).execute(&mut **tx).await
            .map_err(|_| language.ui("operator-schema-machine"))?;
    }
    for (legacy, canonical) in OUTBOUND_STATE_RENAMES {
        sqlx::query("update outbound set status = $2 where status = $1")
            .bind(legacy).bind(canonical).execute(&mut **tx).await
            .map_err(|_| language.ui("operator-schema-machine"))?;
    }
    sqlx::query("drop index if exists outbound_bekleyen")
        .execute(&mut **tx).await.map_err(|_| language.ui("operator-schema-machine-index"))?;
    sqlx::query("create index if not exists outbound_bekleyen
                 on outbound (next_attempt_at, id) where status in ('queued','no_copy','sending')")
        .execute(&mut **tx).await.map_err(|_| language.ui("operator-schema-machine-index"))?;
    sqlx::query("insert into schema_version (version) values (14)")
        .execute(&mut **tx).await.map_err(|_| language.ui("operator-schema-machine-save"))?;
    Ok(())
}

/// Called by tests only. Writes the version; the next step is broken.
/// Rolling back the transaction also reverts that version.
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
