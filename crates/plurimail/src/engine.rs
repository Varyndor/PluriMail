// Bu dosyaya uygulanan AGPL-3.0 ek koşulları depo kökündeki NOTICE.md dosyasındadır.

use std::future::Future;
use std::time::Duration;

use async_imap::imap_proto::{AttributeValue, MailboxDatum, Outcome, Response, ResponseCode, Status, rfc4315::UidSetMember};
use futures_util::StreamExt;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;

use crate::locale::Language;
use crate::mailbox::{BodyState, Box, RemoteFlags, SyncLetter};
use crate::session::{ImapError, Login, Security, Session};

pub struct Progress {
    pub total: i64,
    pub stored: i64,
    pub pulling: bool,
}

impl Progress {
    pub fn bar(&self) -> Option<(i64, i64)> {
        if self.total == 0 || self.stored >= self.total {
            None
        } else {
            Some((self.stored, self.total))
        }
    }
}

pub async fn pull_inbox(host: &str, port: u16, user: &str, pass: &str, account: &str, store: &Box) -> Result<Progress, String> {
    pull_plain(host, port, user, pass, account, store, "INBOX").await
}

pub async fn pull_folder(host: &str, port: u16, user: &str, pass: &str, account: &str, store: &Box, folder: &str) -> Result<Progress, String> {
    if port == 993 { pull_checked(host, port, user, pass, account, store, false, folder).await } else { pull_plain(host, port, user, pass, account, store, folder).await }
}

async fn pull_plain(host: &str, port: u16, user: &str, pass: &str, account: &str, store: &Box, folder: &str) -> Result<Progress, String> {
    let mut lines = open(host, port, user, pass).await?;
    lines.write_all(format!("a2 SELECT {}\r\n", crate::session::mailbox_name(folder)).as_bytes()).await.map_err(|_| "seçim yazılamadı".to_string())?;
    let mut exists = 0i64;
    let mut validity = None;
    loop {
        let line = read(&mut lines).await?;
        if let Some(value) = line.strip_prefix("* ").and_then(|rest| rest.strip_suffix(" EXISTS")) {
            exists = value.trim().parse().unwrap_or(0);
        }
        if validity.is_none() {
            validity = crate::session::uid_validity(&line);
        }
        if line.starts_with("a2 ") {
            break;
        }
    }
    let Some(validity) = validity else {
        return Err("uidvalidity yok".to_string());
    };
    if exists == 0 {
        let _ = lines.write_all(b"a4 LOGOUT\r\n").await;
        return Ok(Progress { total: 0, stored: 0, pulling: false });
    }
    let next = store.max_uid(account, folder, validity).await?.saturating_add(1);
    lines.write_all(format!("a3 UID FETCH {next}:* (UID ENVELOPE)\r\n").as_bytes()).await.map_err(|_| "künye yazılamadı".to_string())?;
    let mut stored = 0i64;
    loop {
        let line = read(&mut lines).await?;
        if line.starts_with("a3 ") {
            break;
        }
        if let Some(meta) = meta_from(&line) {
            store.put_meta(account, folder, validity, i64::from(meta.0), &meta.1, &meta.2, "").await?;
            stored += 1;
        }
    }
    let _ = lines.write_all(b"a4 LOGOUT\r\n").await;
    Ok(Progress { total: exists, stored, pulling: stored < exists })
}

async fn pull_checked(host: &str, port: u16, user: &str, pass: &str, account: &str, store: &Box, accept_invalid: bool, folder: &str) -> Result<Progress, String> {
    let socket = timeout(wait(), TcpStream::connect((host, port))).await.map_err(|_| "bağlantı kurulamadı".to_string())?.map_err(|_| "bağlantı kurulamadı".to_string())?;
    let tls = crate::session::connect_tls(host, socket, accept_invalid).await?;
    pull_session(tls, user, pass, account, store, folder).await
}

async fn pull_session<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + std::fmt::Debug + Send>(socket: T, user: &str, pass: &str, account: &str, store: &Box, folder: &str) -> Result<Progress, String> {
    let mut client = async_imap::Client::new(socket);
    client.read_response().await.map_err(|_| "Sertifika doğrulanamadı.".to_string())?.ok_or("Sertifika doğrulanamadı.".to_string())?;
    let mut session = client.login(user, pass).await.map_err(|_| "Kimlik doğrulanamadı.".to_string())?;
    let mailbox = session.select(crate::session::encode_utf7(folder)).await.map_err(|_| "seçim olmadı".to_string())?;
    let Some(validity) = mailbox.uid_validity else {
        let _ = session.logout().await;
        return Err("uidvalidity yok".to_string());
    };
    let result = pull_selected(&mut session, store, account, folder, i64::from(validity)).await;
    let _ = session.logout().await;
    result
}

pub(crate) async fn pull_selected<T: crate::session::ImapTransport>(
    session: &mut async_imap::Session<T>,
    store: &Box,
    account: &str,
    folder: &str,
    validity: i64,
) -> Result<Progress, String> {
    let next = store.max_uid(account, folder, validity).await?.saturating_add(1);
    let range = format!("{next}:*");
    let query = "(UID ENVELOPE FLAGS INTERNALDATE BODY.PEEK[HEADER.FIELDS (MESSAGE-ID REFERENCES)])";
    let mut rows = timeout(wait(), session.uid_fetch(&range, query)).await
        .map_err(|_| "süre doldu".to_string())?
        .map_err(|_| "künye okunamadı".to_string())?;
    let mut stored = 0i64;
    while let Some(row) = timeout(wait(), rows.next()).await.map_err(|_| "süre doldu".to_string())? {
        let row = row.map_err(|_| "künye okunamadı".to_string())?;
        let Some(uid) = row.uid.map(i64::from).filter(|uid| *uid >= next) else { continue };
        let Some(envelope) = row.envelope() else { continue };
        let from = person(envelope.from.as_ref().and_then(|list| list.first()));
        let subject = crate::session::decode_words(&envelope.subject.as_ref().map(|text| String::from_utf8_lossy(text).into_owned()).unwrap_or_default());
        store.put_meta(account, folder, validity, uid, &from, &subject, "").await?;
        let flags = row.flags().filter_map(|flag| match flag {
            async_imap::types::Flag::Seen => Some("seen"),
            async_imap::types::Flag::Flagged => Some("flagged"),
            _ => None,
        }).collect::<Vec<_>>().join(",");
        let sent = row.internal_date().map(|date| date.to_rfc3339()).unwrap_or_default();
        let message_id = row.header().map(|header| header_value(Some(header), "message-id"))
            .or_else(|| envelope.message_id.as_ref().map(|id| String::from_utf8_lossy(id).into_owned()))
            .unwrap_or_default();
        let references = header_value(row.header(), "references");
        store.put_received(account, folder, validity, uid, &sent, &flags, &message_id, &references).await?;
        let to = envelope.to.as_ref().map(|list| list.iter().map(|item| person(Some(item))).filter(|item| !item.is_empty()).collect::<Vec<_>>().join(", ")).unwrap_or_default();
        let cc = envelope.cc.as_ref().map(|list| list.iter().map(|item| person(Some(item))).filter(|item| !item.is_empty()).collect::<Vec<_>>().join(", ")).unwrap_or_default();
        store.put_people_in(account, folder, validity, uid, &to, &cc).await?;
        stored += 1;
    }
    Ok(Progress { total: stored, stored, pulling: false })
}

pub(crate) async fn selected_command<T: crate::session::ImapTransport>(
    session: &mut async_imap::Session<T>, command: &str, mut receive: impl FnMut(&Response<'_>),
) -> Result<bool, String> {
    let tag = timeout(wait(), session.run_command(command)).await.map_err(|_| "süre doldu".to_string())?
        .map_err(|_| "IMAP komutu yazılamadı".to_string())?;
    let deadline = tokio::time::Instant::now() + wait();
    loop {
        let done = tokio::time::timeout_at(deadline, crate::session::next_response(session, |response| {
            if let Response::Done { tag: matched, status, .. } = response && *matched == tag {
                return Some(command_accepted(status));
            }
            receive(response);
            None
        })).await.map_err(|_| "süre doldu".to_string())??;
        if let Some(done) = done { return done; }
    }
}

pub(crate) async fn search_uids<T: crate::session::ImapTransport>(
    session: &mut async_imap::Session<T>, terms: &str,
) -> Result<Option<Vec<i64>>, String> {
    let mut result = None;
    let accepted = selected_command(session, &format!("UID SEARCH {terms}"), |response| {
        if let Response::MailboxData(MailboxDatum::Search(uids)) = response {
            let rows: &mut Vec<i64> = result.get_or_insert_with(Vec::new);
            rows.extend(uids.iter().map(|uid| i64::from(*uid)));
        }
    }).await?;
    Ok(result.filter(|_| accepted).map(|mut uids| { uids.sort_unstable(); uids.dedup(); uids }))
}

fn fetch_uid(attributes: &[AttributeValue<'_>]) -> Option<i64> {
    attributes.iter().find_map(|attribute| match attribute {
        AttributeValue::Uid(uid) => Some(i64::from(*uid)),
        _ => None,
    })
}

fn fetched_flags(attributes: &[AttributeValue<'_>]) -> Option<String> {
    let flags = attributes.iter().find_map(|attribute| match attribute {
        AttributeValue::Flags(flags) => Some(flags),
        _ => None,
    })?;
    Some(flags.iter().filter_map(|flag| {
        if flag.eq_ignore_ascii_case("\\Seen") { Some("seen") }
        else if flag.eq_ignore_ascii_case("\\Flagged") { Some("flagged") }
        else { None }
    }).collect::<Vec<_>>().join(","))
}

pub(crate) async fn sync_metadata<T: crate::session::ImapTransport>(
    session: &mut async_imap::Session<T>, range: &str, minimum: i64,
) -> Result<Vec<SyncLetter>, String> {
    let mut rows = std::collections::BTreeMap::new();
    let query = format!("UID FETCH {range} (UID ENVELOPE FLAGS INTERNALDATE BODY.PEEK[HEADER.FIELDS (MESSAGE-ID REFERENCES)])");
    let accepted = selected_command(session, &query, |response| {
        let Response::Fetch(_, attributes) = response else { return };
        let Some(uid) = fetch_uid(attributes).filter(|uid| *uid >= minimum) else { return };
        let mut envelope = None;
        let mut headers = None;
        let mut sent = "";
        for attribute in attributes {
            match attribute {
                AttributeValue::Envelope(found) => envelope = Some(found),
                AttributeValue::InternalDate(date) => sent = date.trim(),
                AttributeValue::BodySection { section: Some(_), data: Some(bytes), .. }
                | AttributeValue::Rfc822Header(Some(bytes)) => headers = Some(bytes.as_ref()),
                _ => {}
            }
        }
        let Some(envelope) = envelope else { return };
        let message_id = header_value(headers, "message-id");
        let message_id = if message_id.is_empty() {
            envelope.message_id.as_ref().map(|id| String::from_utf8_lossy(id).into_owned()).unwrap_or_default()
        } else { message_id };
        let people = |list: Option<&Vec<async_imap::imap_proto::Address<'_>>>| list.into_iter().flatten()
            .map(|item| person(Some(item))).filter(|item| !item.is_empty()).collect::<Vec<_>>().join(", ");
        rows.insert(uid, SyncLetter {
            uid,
            sender: person(envelope.from.as_ref().and_then(|list| list.first())),
            subject: envelope.subject.as_ref().map(|subject| crate::session::decode_words(&String::from_utf8_lossy(subject))).unwrap_or_default(),
            sent: sent.to_owned(),
            flags: fetched_flags(attributes),
            message_id,
            references: header_value(headers, "references"),
            recipients: people(envelope.to.as_ref()),
            copies: people(envelope.cc.as_ref()),
        });
    }).await?;
    if !accepted { return Err("künye okunamadı".into()); }
    Ok(rows.into_values().collect())
}

pub(crate) async fn sync_flags<T: crate::session::ImapTransport>(
    session: &mut async_imap::Session<T>, range: &str, modifier: &str,
) -> Result<Option<(Vec<RemoteFlags>, Vec<(i64, i64)>)>, String> {
    let mut rows = std::collections::BTreeMap::new();
    let mut vanished = Vec::new();
    let query = format!("UID FETCH {range} (UID FLAGS){modifier}");
    let accepted = selected_command(session, &query, |response| match response {
        Response::Fetch(_, attributes) => {
            if let Some(uid) = fetch_uid(attributes) {
                rows.insert(uid, RemoteFlags { uid, flags: fetched_flags(attributes) });
            }
        }
        Response::Vanished { uids, .. } => vanished.extend(uids.iter().map(|range| (i64::from(*range.start()), i64::from(*range.end())))),
        _ => {}
    }).await?;
    Ok(accepted.then(|| (rows.into_values().collect(), vanished)))
}

pub(crate) struct FetchedBody {
    pub html: String,
    pub state: BodyState,
    pub parts: Vec<crate::mime::RemotePart>,
}

impl FetchedBody {
    fn new(html: Option<String>, too_large: bool, parts: Vec<crate::mime::RemotePart>) -> Self {
        let (html, state) = match html {
            Some(html) => (html, BodyState::Content),
            None if too_large => (BodyState::TOO_LARGE_HTML.into(), BodyState::TooLarge),
            None => (BodyState::UNREADABLE_HTML.into(), BodyState::Unreadable),
        };
        Self { html, state, parts }
    }
}

pub(crate) async fn body_selected<T: crate::session::ImapTransport>(
    session: &mut async_imap::Session<T>, uid: i64,
) -> Result<Option<FetchedBody>, String> {
    let limit = crate::config::configured_limits().map_or(25 * 1024 * 1024, |limits| limits.attach_bytes)
        .min(u64::from(u32::MAX) - 1) as u32;
    let mut structure = None;
    let mut exists = false;
    let mut total = None;
    let request = format!("UID FETCH {uid} (UID RFC822.SIZE BODYSTRUCTURE)");
    let accepted = selected_command(session, &request, |response| {
        let Response::Fetch(_, attrs) = response else { return };
        if fetch_uid(attrs) != Some(uid) { return; }
        exists = true;
        for attr in attrs {
            match attr {
                AttributeValue::BodyStructure(tree) => structure = Some(crate::mime::imap_parts(tree)),
                AttributeValue::Rfc822Size(size) => total = Some(*size),
                _ => {}
            }
        }
    }).await?;
    if !accepted || !exists { return Ok(None); }
    if let Some((candidates, mut parts)) = structure {
        let mut html = None;
        let mut too_large = false;
        let mut unavailable = false;
        for index in candidates {
            let part = &parts[index];
            if part.octets > limit {
                too_large = true;
                continue;
            }
            if part.octets == 0 { continue; }
            let data = part_chunk(session, uid, &part.section, 0, part.octets).await?;
            let Some(rows) = data.filter(|bytes| bytes.len() == part.octets as usize) else {
                unavailable = true;
                continue;
            };
            let text = crate::mime::charset(&part.charset, &crate::mime::decode_transfer(&part.encoding, &rows));
            if !text.trim().is_empty() {
                html = Some(crate::mime::display_text(&text, part.kind == "text/html"));
                break;
            }
        }
        if html.is_none() && unavailable { return Ok(None); }
        parts.retain(|part| part.name.is_some() || part.cid.is_some() || !part.kind.starts_with("text/"));
        return Ok(Some(FetchedBody::new(html, too_large, parts)));
    }
    if total.is_some_and(|size| size > limit) {
        return Ok(Some(FetchedBody::new(None, true, Vec::new())));
    }
    let raw = part_chunk(session, uid, "", 0, limit.saturating_add(1)).await?;
    Ok(raw.filter(|bytes| !bytes.is_empty() && total.is_none_or(|size| bytes.len() >= size as usize)).and_then(|raw| {
        if raw.len() > limit as usize {
            return Some(FetchedBody::new(None, true, Vec::new()));
        }
        let packed = crate::mime::pack_bytes(&raw);
        (!packed.is_empty()).then(|| FetchedBody::new(Some(packed), false, Vec::new()))
    }))
}

async fn part_chunk<T: crate::session::ImapTransport>(
    session: &mut async_imap::Session<T>, uid: i64, section: &str, offset: u32, count: u32,
) -> Result<Option<Vec<u8>>, String> {
    use async_imap::imap_proto::SectionPath;
    let expected = if section.is_empty() { None } else {
        let digits: Result<Vec<u32>, _> = section.split('.').map(str::parse).collect();
        let digits = digits.map_err(|_| "geçersiz ileti bölümü".to_string())?;
        if digits.contains(&0) { return Err("geçersiz ileti bölümü".into()); }
        Some(SectionPath::Part(digits, None))
    };
    let mut data = None;
    let query = format!("UID FETCH {uid} (UID BODY.PEEK[{section}]<{offset}.{count}>)");
    let accepted = selected_command(session, &query, |response| {
        let Response::Fetch(_, attributes) = response else { return };
        if fetch_uid(attributes) != Some(uid) { return; }
        for attr in attributes {
            if let AttributeValue::BodySection { section: part, index, data: Some(bytes) } = attr
                && part == &expected && index.unwrap_or(0) == offset && bytes.len() <= count as usize
            {
                data = Some(bytes.to_vec());
            }
        }
    }).await?;
    Ok(data.filter(|_| accepted))
}

#[derive(Debug)]
pub(crate) enum PartError {
    Connection,
    Missing,
    File,
    TooLarge,
    ValidityChanged,
}

pub(crate) async fn compose_headers(login: &Login, folder: &str, validity: i64, uid: i64) -> Result<String, PartError> {
    use async_imap::imap_proto::{MessageSection, SectionPath};
    let mut session = examine_at(login, folder, validity).await?;
    let command = format!("UID FETCH {uid} (UID BODY.PEEK[HEADER.FIELDS (REPLY-TO BCC IN-REPLY-TO REFERENCES DISPOSITION-NOTIFICATION-TO X-PLURIMAIL-FORMAT X-ORIGINAL-TO DELIVERED-TO X-ENVELOPE-TO)])");
    let mut headers = None;
    let accepted = selected_command(&mut session, &command, |response| {
        let Response::Fetch(_, attributes) = response else { return };
        if fetch_uid(attributes) != Some(uid) { return; }
        for attribute in attributes {
            if let AttributeValue::BodySection { section: Some(SectionPath::Full(MessageSection::Header)), index: None, data: Some(bytes) }
                | AttributeValue::Rfc822Header(Some(bytes)) = attribute
            {
                if bytes.len() <= 65536 { headers = Some(String::from_utf8_lossy(bytes).into_owned()); }
            }
        }
    }).await.map_err(|_| PartError::Connection)?;
    headers.filter(|_| accepted).ok_or(PartError::Missing)
}

async fn examine_at(login: &Login, folder: &str, validity: i64) -> Result<async_imap::Session<std::boxed::Box<dyn crate::session::ImapTransport>>, PartError> {
    let mut session = crate::session::connect_login(login).await.map_err(|_| PartError::Connection)?;
    let mailbox = timeout(wait(), session.examine(crate::session::encode_utf7(folder))).await
        .map_err(|_| PartError::Connection)?.map_err(|_| PartError::Connection)?;
    if mailbox.uid_validity.map(i64::from) != Some(validity) { return Err(PartError::ValidityChanged); }
    Ok(session)
}

static ATTACHMENT_CONNECTIONS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

pub(crate) async fn download_part(
    login: &Login, folder: &str, validity: i64, uid: i64,
    part: &crate::mime::RemotePart, limit: u64,
) -> Result<(tokio::fs::File, u64), PartError> {
    let _permit = ATTACHMENT_CONNECTIONS.acquire().await.map_err(|_| PartError::Connection)?;
    let mut session = examine_at(login, folder, validity).await?;
    download_selected_part(&mut session, uid, part, limit).await
}

pub(crate) async fn download_parts(
    login: &Login, folder: &str, validity: i64, uid: i64,
    parts: Vec<crate::mime::RemotePart>, remaining: &mut u64,
) -> Result<Vec<(crate::mime::RemotePart, std::fs::File)>, PartError> {
    if parts.is_empty() { return Ok(Vec::new()); }
    let _permit = ATTACHMENT_CONNECTIONS.acquire().await.map_err(|_| PartError::Connection)?;
    let mut session = examine_at(login, folder, validity).await?;
    let mut files = Vec::with_capacity(parts.len());
    for part in parts {
        let (file, size) = download_selected_part(&mut session, uid, &part, *remaining).await?;
        *remaining -= size;
        files.push((part, file.into_std().await));
    }
    Ok(files)
}

async fn download_selected_part<T: crate::session::ImapTransport>(
    session: &mut async_imap::Session<T>, uid: i64, part: &crate::mime::RemotePart, limit: u64,
) -> Result<(tokio::fs::File, u64), PartError> {
    use tokio::io::{AsyncSeekExt, AsyncWriteExt};
    if part.encoding.is_empty() && u64::from(part.octets) > limit { return Err(PartError::TooLarge); }
    let file = tokio::task::spawn_blocking(tempfile::tempfile).await.map_err(|_| PartError::File)?.map_err(|_| PartError::File)?;
    let mut file = tokio::fs::File::from_std(file);
    let mut offset = 0;
    let mut size = 0u64;
    let mut pending: Vec<u8> = Vec::new();
    while offset < part.octets {
        let count = (part.octets - offset).min(65536);
        let Some(bytes) = part_chunk(session, uid, &part.section, offset, count).await.map_err(|_| PartError::Connection)?
             else { return Err(PartError::Missing); };
        if bytes.is_empty() { return Err(PartError::Missing); }
        offset += bytes.len() as u32;
        let len = if part.encoding == "base64" {
            pending.extend(bytes.into_iter().filter(|byte| !byte.is_ascii_whitespace()));
            if offset == part.octets { pending.len() } else { pending.len() / 4 * 4 }
        } else {
            pending.extend(bytes);
            if part.encoding == "quoted-printable" && offset < part.octets {
                let tail = pending.len().saturating_sub(2);
                pending[tail..].iter().rposition(|byte| *byte == b'=').map_or(pending.len(), |index| tail + index)
            } else { pending.len() }
        };
        let rest = pending.split_off(len);
        let decoded = crate::mime::decode_transfer(&part.encoding, &pending);
        pending = rest;
        size = size.saturating_add(decoded.len() as u64);
        if size > limit { return Err(PartError::TooLarge); }
        file.write_all(&decoded).await.map_err(|_| PartError::File)?;
    }
    file.seek(std::io::SeekFrom::Start(0)).await.map_err(|_| PartError::File)?;
    Ok((file, size))
}

pub async fn move_ready(mail: &Box, root: &std::path::Path) -> Result<usize, String> {
    let store = crate::store::Store::open(root);
    let mut moved = 0;
    for row in mail.ready_bodies().await? {
        if mail.move_ready_body(&store, &row).await? {
            moved += 1;
        }
    }
    Ok(moved)
}

pub async fn read_text(mail: &Box, root: &std::path::Path, account: &str, folder: &str, validity: i64, uid: i64) -> Result<String, String> {
    if let Some((text, state)) = mail.stored_body(account, folder, validity, uid).await?
        && readable_body(state, &text)
    {
        return Ok(text);
    }
    crate::store::Store::open(root).read_body(account, folder, &validity.to_string(), &uid.to_string())?.ok_or("gövde yok".to_string())
}

pub async fn body_text(store: &Box, host: &str, port: u16, user: &str, pass: &str, account: &str, uid: u32) -> Result<String, String> {
    body_folder(store, host, port, user, pass, account, "INBOX", uid).await
}

pub async fn body_folder(store: &Box, host: &str, port: u16, user: &str, pass: &str, account: &str, folder: &str, uid: u32) -> Result<String, String> {
    if let Ok(Some((text, state))) = store.visible_body(account, folder, i64::from(uid)).await
        && readable_body(state, &text)
    {
        return Ok(text);
    }
    if folder != "INBOX"
        && let Ok(Some((text, state))) = store.visible_body(account, "INBOX", i64::from(uid)).await
        && readable_body(state, &text)
    {
        if let Ok(validity) = store.validity_of(account, folder, i64::from(uid)).await {
            let _ = store.body_ready(account, folder, validity, i64::from(uid), &text).await;
        }
        return Ok(text);
    }
    let text = Session::new(account).body(host, port, user, pass, uid).await?;
    if text.is_empty() { return Err("gövde yok".into()); }
    let mut validity = store.validity_of(account, folder, i64::from(uid)).await.ok();
    if validity.is_none() && folder != "INBOX" {
        validity = store.validity_of(account, "INBOX", i64::from(uid)).await.ok();
    }
    let Some(validity) = validity else { return Err("künye yok".to_string()); };
    tracing::info!("govde {uid} gecerlilik={validity} bayt={}", text.len());
    let wrote = store.body_ready(account, folder, validity, i64::from(uid), &text).await?;
    if wrote == 0 && folder != "INBOX" {
        store.body_ready(account, "INBOX", validity, i64::from(uid), &text).await?;
    }
    Ok(text)
}

pub async fn store_flag(host: &str, port: u16, user: &str, pass: &str, book: &crate::sync::Book, account: &str, folder: &str, validity: i64, uid: i64, flag: crate::sync::Flag, ekle: bool) -> Result<(), String> {
    let result = async {
        let mut lines = open(host, port, user, pass).await?;
        select_for_write(&mut lines, folder).await?;
        write_flag(&mut lines, book, account, folder, validity, uid, flag, ekle).await
    }.await;
    if matches!(&result, Err(error) if !matches!(error, ImapError::FlagRejected)) {
        book.queue_flag(account, folder, validity, uid, flag, ekle).await?;
        crate::schedule::poke(account);
    }
    result.map_err(String::from)
}

/// Writes the flag on the selected IMAP socket of the source folder.
pub async fn store_flag_on<S: ImapWrite>(
    lines: &mut S,
    book: &crate::sync::Book,
    account: &str,
    folder: &str,
    validity: i64,
    uid: i64,
    flag: crate::sync::Flag,
    ekle: bool,
) -> Result<(), String> {
    write_flag(lines, book, account, folder, validity, uid, flag, ekle).await.map_err(String::from)
}

pub(crate) async fn write_flag<S: ImapWrite>(
    lines: &mut S, book: &crate::sync::Book, account: &str, folder: &str, validity: i64, uid: i64,
    flag: crate::sync::Flag, ekle: bool,
) -> Result<(), ImapError> {
    let name = match flag { crate::sync::Flag::Seen => "\\Seen", crate::sync::Flag::Flagged => "\\Flagged" };
    let sign = if ekle { "+" } else { "-" };
    let command = format!("UID STORE {uid} {sign}FLAGS ({name})");
    let accepted = lines.write_command("b1", &command, "bayrak yazılamadı").await?;
    book.finish_flags(account, folder, validity, &[uid], flag, ekle, accepted).await?;
    if !accepted {
        return Err(ImapError::FlagRejected);
    }
    Ok(())
}

pub(crate) async fn store_seen_batch_on<S: ImapWrite>(
    lines: &mut S, book: &crate::sync::Book, account: &str, folder: &str, validity: i64, uids: &[i64], add: bool,
) -> Result<bool, String> {
    let sign = if add { "+" } else { "-" };
    let command = format!("UID STORE {} {sign}FLAGS (\\Seen)", uid_set(uids));
    let accepted = lines.write_command("b1", &command, "bayrak yazılamadı").await?;
    if accepted {
        book.finish_flags(account, folder, validity, uids, crate::sync::Flag::Seen, add, true).await?;
    }
    Ok(accepted)
}

pub(crate) async fn empty_folder(login: &Login, store: &Box, account: &str, folder: &str) -> Result<(), String> {
    let mut session = crate::session::connect_login(login).await?;
    let selected = timeout(wait(), session.select(crate::session::encode_utf7(folder))).await
        .map_err(|_| "klasör seçimi zaman aşımı".to_string())?.map_err(|_| "klasör seçilemedi".to_string())?;
    let validity = selected.uid_validity.map(i64::from).ok_or("uidvalidity yok")?;
    if selected.exists != 0 && !selected_command(&mut session, "STORE 1:* +FLAGS (\\Deleted)", |_| {}).await? {
        return Err("klasör boşaltılamadı".into());
    }
    if !selected_command(&mut session, "EXPUNGE", |_| {}).await? {
        return Err("klasör boşaltılamadı".into());
    }
    let remaining = search_uids(&mut session, "ALL").await?;
    let through = selected.uid_next.map_or(i64::from(u32::MAX), |next| i64::from(next) - 1);
    store.reconcile_uids(account, folder, validity, through, remaining.as_deref().unwrap_or_default()).await
}

pub async fn remove_mail(host: &str, port: u16, user: &str, pass: &str, store: &Box, account: &str, folder: &str, validity: i64, uid: i64) -> Result<(), String> {
    let mut lines = open(host, port, user, pass).await?;
    select_for_write(&mut lines, folder).await?;
    remove_on(&mut lines, store, account, folder, validity, uid).await
}

/// Deletes only the given UID on the selected IMAP socket of the source folder.
pub async fn remove_on<S: ImapWrite>(
    lines: &mut S,
    store: &Box,
    account: &str,
    folder: &str,
    validity: i64,
    uid: i64,
) -> Result<(), String> {
    delete_selected(lines, store, account, folder, validity, uid).await.map_err(String::from)
}

pub(crate) async fn delete_selected<S: ImapWrite>(
    lines: &mut S, store: &Box, account: &str, folder: &str, validity: i64, uid: i64,
) -> Result<(), ImapError> {
    let mark = format!("UID STORE {uid} +FLAGS (\\Deleted)");
    if !lines.write_command("b1", &mark, "silinemedi").await? {
        return Err(ImapError::DeleteRejected);
    }
    let expunge = format!("UID EXPUNGE {uid}");
    if !lines.write_command("b2", &expunge, "silinemedi").await? {
        return Err(ImapError::DeleteRejected);
    }
    store.drop_uid(account, folder, validity, uid).await.map_err(Into::into)
}

pub async fn move_mail(host: &str, port: u16, user: &str, pass: &str, store: &Box, account: &str, folder: &str, validity: i64, uid: i64, target: &str, _target_validity: i64) -> Result<(), String> {
    let login = Login { host: host.into(), port, security: Security::imap(port), user: user.into(), password: pass.into(), oauth: None };
    move_with_login(&login, store, account, folder, validity, uid, target).await.map_err(String::from)
}

pub(crate) async fn move_with_login(login: &Login, store: &Box, account: &str, folder: &str, validity: i64, uid: i64, target: &str) -> Result<(), ImapError> {
    let mut session = crate::session::connect_login(login).await?;
    let source = timeout(wait(), session.select(crate::session::encode_utf7(folder))).await
        .map_err(|_| "klasör seçimi zaman aşımı".to_string())?.map_err(|_| "klasör seçilemedi".to_string())?;
    if source.uid_validity.map(i64::from) != Some(validity) {
        return Err(ImapError::ValidityChanged);
    }
    let destination = SelectedWriter(&mut session).move_receipt(uid, target).await?;
    store.finish_move(account, folder, validity, uid, target, destination, None).await?;
    if destination.is_none() {
        crate::schedule::request_sync(account);
    }
    Ok(())
}

pub async fn refresh_login_folder(
    login: &Login,
    store: &Box,
    account: &str,
    folder: &str,
    language: Language,
) -> Result<(i64, u32), &'static str> {
    let mut session = crate::session::connect_login(login).await
        .map_err(|error| crate::session::imap_issue(&error).message(language))?;
    let selected = timeout(wait(), session.examine(crate::session::encode_utf7(folder))).await
        .map_err(|_| language.ui("operator-refresh-folder-timeout"))?
        .map_err(|_| language.ui("operator-refresh-folder-rejected"))?;
    let validity = selected.uid_validity.map(i64::from)
        .ok_or(language.ui("operator-refresh-folder-identity"))?;
    let progress = pull_selected(&mut session, store, account, folder, validity).await
        .map_err(|_| language.ui("operator-refresh-headers"))?;
    let mut bodies = 0;
    let store_error = language.ui("operator-refresh-store");
    for uid in store.pending(account, folder, validity).await.map_err(|_| store_error)? {
        match body_selected(&mut session, uid).await {
            Ok(Some(body)) => {
                if store.body_with_parts(account, folder, validity, uid, &body.html, body.state, &body.parts).await
                    .map_err(|_| store_error)? > 0
                {
                    bodies += 1;
                }
            }
            Ok(None) => {}
            Err(error) => tracing::debug!("Gövde alınamadı {uid}: {error}"),
        }
    }
    Ok((progress.stored, bodies))
}

/// Moves the message to the target on the selected IMAP socket of the source folder.
pub async fn move_on<S: ImapWrite>(
    lines: &mut S,
    store: &Box,
    account: &str,
    folder: &str,
    validity: i64,
    uid: i64,
    target: &str,
    target_validity: i64,
) -> Result<(), String> {
    let command = format!("UID MOVE {uid} {}", crate::session::mailbox_name(target));
    if !lines.write_command("b1", &command, "tasinamadi").await? {
        return Err(ImapError::MoveRejected.into());
    }
    store.move_uid(account, folder, validity, uid, target, target_validity).await
}

pub(crate) async fn move_queued_on<T: crate::session::ImapTransport>(
    writer: &mut SelectedWriter<'_, T>,
    store: &Box,
    account: &str,
    folder: &str,
    validity: i64,
    uid: i64,
    target: &str,
) -> Result<bool, ImapError> {
    let destination = writer.move_receipt(uid, target).await?;
    let operation = format!("move:{target}");
    store.finish_move(account, folder, validity, uid, target, destination, Some(&operation)).await?;
    Ok(destination.is_none())
}

pub async fn pull_tls(host: &str, port: u16, user: &str, pass: &str, account: &str, store: &Box) -> Result<Progress, String> {
    pull_checked(host, port, user, pass, account, store, false, "INBOX").await
}

pub async fn pull_imap(host: &str, port: u16, user: &str, pass: &str, account: &str, store: &Box) -> Result<Progress, String> {
    let socket = timeout(wait(), TcpStream::connect((host, port))).await.map_err(|_| "bağlantı kurulamadı".to_string())?.map_err(|_| "bağlantı kurulamadı".to_string())?;
    pull_session(socket, user, pass, account, store, "INBOX").await
}

pub async fn pull_bodies(host: &str, port: u16, user: &str, pass: &str, account: &str, store: &Box) -> Result<u32, String> {
    pull_bodies_in(host, port, user, pass, account, store, "INBOX").await
}

pub async fn pull_bodies_in(host: &str, port: u16, user: &str, pass: &str, account: &str, store: &Box, folder: &str) -> Result<u32, String> {
    let rows = store.waiting(account, folder).await?;
    tracing::info!("bekleyen {}", rows.len());
    let mut done = 0u32;
    for uid in rows {
        match body_folder(store, host, port, user, pass, account, folder, uid as u32).await {
            Ok(_) => done += 1,
            Err(error) => tracing::info!("govde {uid} yazilamadi: {error}"),
        }
    }
    Ok(done)
}

pub(crate) fn wait() -> Duration {
    let secs = crate::config::configured_limits().map_or(8, |limits| limits.connect_secs);
    Duration::from_secs(secs)
}

fn readable_body(state: Option<BodyState>, text: &str) -> bool {
    if text.is_empty() || BodyState::resolve(state, text) != Some(BodyState::Content) { return false; }
    let head: String = text.chars().take(400).collect();
    !head.contains("=?") && !head.contains("Content-Type:") && !head.contains("content-type:")
}

fn person(item: Option<&async_imap::imap_proto::Address<'_>>) -> String {
    let Some(item) = item else { return String::new() };
    let mailbox = item.mailbox.as_ref().map(|text| String::from_utf8_lossy(text).into_owned()).unwrap_or_default();
    let host = item.host.as_ref().map(|text| String::from_utf8_lossy(text).into_owned()).unwrap_or_default();
    let address = if host.is_empty() { mailbox } else { format!("{mailbox}@{host}") };
    let name = item.name.as_ref().map(|text| crate::session::decode_words(&String::from_utf8_lossy(text))).unwrap_or_default();
    if name.is_empty() { address } else if address.is_empty() { name } else { format!("{name} <{address}>") }
}

fn header_value(bytes: Option<&[u8]>, name: &str) -> String {
    bytes.map(|raw| crate::mime::header_value(&String::from_utf8_lossy(raw), name)).unwrap_or_default()
}

fn meta_from(line: &str) -> Option<(u32, String, String)> {
    let uid = line.split("UID ").nth(1)?.split(|byte: char| !byte.is_ascii_digit()).next()?.parse().ok()?;
    let envelope = line.split("ENVELOPE (").nth(1)?;
    let subject = envelope.split('"').nth(1).unwrap_or("").to_string();
    let from = envelope.split('"').nth(3).unwrap_or("").to_string();
    Some((uid, from, subject))
}

async fn open(host: &str, port: u16, user: &str, pass: &str) -> Result<tokio::io::BufReader<TcpStream>, String> {
    let socket = timeout(wait(), TcpStream::connect((host, port)))
        .await
        .map_err(|_| "bağlantı kurulamadı".to_string())?
        .map_err(|_| "bağlantı kurulamadı".to_string())?;
    let mut lines = tokio::io::BufReader::new(socket);
    let greeting = read(&mut lines).await?;
    if !greeting.contains("OK") {
        return Err("karşılama yok".to_string());
    }
    lines.write_all(format!("a1 LOGIN {user} {pass}\r\n").as_bytes()).await.map_err(|_| "giriş yazılamadı".to_string())?;
    loop {
        let line = read(&mut lines).await?;
        if line.starts_with("a1 ") {
            if !line.contains("OK") {
                return Err("Kimlik doğrulanamadı.".to_string());
            }
            break;
        }
    }
    Ok(lines)
}

async fn select_for_write(lines: &mut tokio::io::BufReader<TcpStream>, folder: &str) -> Result<(), String> {
    let command = format!("SELECT {}", crate::session::mailbox_name(folder));
    if !command_on(lines, "b0", &command, "seçim yazılamadı").await? {
        return Err("seçim olmadı".to_string());
    }
    Ok(())
}

/// Lets commands run on the selected IMAP connection.
pub trait ImapWrite {
    fn write_command<'a>(&'a mut self, tag: &'a str, command: &'a str, write_error: &'a str)
        -> impl Future<Output = Result<bool, String>> + Send + 'a;
}

impl<S: AsyncBufRead + AsyncWrite + Unpin + Send> ImapWrite for S {
    async fn write_command(&mut self, tag: &str, command: &str, write_error: &str) -> Result<bool, String> {
        command_on(self, tag, command, write_error).await
    }
}

pub(crate) struct SelectedWriter<'a, T: crate::session::ImapTransport>(pub &'a mut async_imap::Session<T>);

impl<T: crate::session::ImapTransport> ImapWrite for SelectedWriter<'_, T> {
    async fn write_command(&mut self, tag: &str, command: &str, write_error: &str) -> Result<bool, String> {
        let (accepted, _) = self.command_reply(tag, command, write_error).await?;
        Ok(accepted)
    }
}

fn command_accepted(status: &Status) -> Result<bool, String> {
    match status {
        Status::Ok => Ok(true),
        Status::No | Status::Bad => Ok(false),
        _ => Err("IMAP yanıtı geçersiz".to_string()),
    }
}

struct CopyReceipt { validity: u32, source: u32, target: u32 }

fn copied_uid(outcome: &Outcome<'_>) -> Option<CopyReceipt> {
    fn single_uid(set: &[UidSetMember]) -> Option<u32> {
        match set {
            [UidSetMember::Uid(uid)] if *uid > 0 => Some(*uid),
            [UidSetMember::UidRange(range)] if range.start() == range.end() && *range.start() > 0 => Some(*range.start()),
            _ => None,
        }
    }
    let Some(ResponseCode::CopyUid(validity, source, target)) = &outcome.code else { return None; };
    (*validity > 0).then_some(CopyReceipt {
        validity: *validity, source: single_uid(source)?, target: single_uid(target)?,
    })
}

impl<T: crate::session::ImapTransport> SelectedWriter<'_, T> {
    pub(crate) async fn move_batch(&mut self, uids: &[i64], target: &str) -> Result<(bool, std::collections::HashMap<i64, (i64, i64)>), String> {
        let sequence = uid_set(uids);
        let command = format!("UID MOVE {sequence} {}", crate::session::mailbox_name(target));
        let tag = timeout(wait(), self.0.run_command(&command)).await.map_err(|_| "süre doldu".to_string())?
            .map_err(|_| "taşıma yazılamadı".to_string())?;
        let mut mapped = std::collections::HashMap::new();
        let deadline = tokio::time::Instant::now() + wait();
        loop {
            let done = tokio::time::timeout_at(deadline, crate::session::next_response(self.0, |response| {
                let (done, outcome) = match response {
                    Response::Done { tag: matched, status, outcome } if *matched == tag => (Some(command_accepted(status)), outcome),
                    Response::Data { status: Status::Ok, outcome } => (None, outcome),
                    _ => return None,
                };
                if let Some(ResponseCode::CopyUid(validity, source, target)) = &outcome.code && *validity > 0 {
                    let source = expand_copy_set(source, uids.len());
                    let target = expand_copy_set(target, uids.len());
                    if let (Some(source), Some(target)) = (source, target) && source.len() == target.len() {
                        mapped.extend(source.into_iter().zip(target).filter(|(old, _)| uids.contains(old))
                            .map(|(old, new)| (old, (i64::from(*validity), new))));
                    }
                }
                done
            })).await.map_err(|_| "süre doldu".to_string())??;
            if let Some(accepted) = done { return accepted.map(|accepted| (accepted, mapped)); }
        }
    }

    async fn move_receipt(&mut self, uid: i64, target: &str) -> Result<Option<(i64, i64)>, ImapError> {
        let command = format!("UID MOVE {uid} {}", crate::session::mailbox_name(target));
        let (accepted, copied) = self.command_reply("b1", &command, "taşınamadı").await?;
        if !accepted { return Err(ImapError::MoveRejected); }
        Ok(copied.filter(|copy| i64::from(copy.source) == uid)
            .map(|copy| (i64::from(copy.validity), i64::from(copy.target))))
    }

    async fn command_reply(&mut self, tag: &str, command: &str, write_error: &str) -> Result<(bool, Option<CopyReceipt>), String> {
        timeout(wait(), async {
            // Fetch, IDLE and writes share the same IMAP parser buffer.
            self.0.run_command_untagged(format!("{tag} {command}")).await
                .map_err(|_| write_error.to_string())?;
            let mut copied = None;
            loop {
                let (accepted, receipt) = crate::session::next_response(self.0, |reply| match reply {
                    Response::Done { tag: found, status, outcome } if found.0 == tag => (Some(command_accepted(status)), copied_uid(outcome)),
                    Response::Data { status: Status::Ok, outcome } => (None, copied_uid(outcome)),
                    _ => (None, None),
                }).await?;
                if receipt.is_some() { copied = receipt; }
                if let Some(accepted) = accepted {
                    return accepted.map(|accepted| (accepted, copied));
                }
            }
        }).await.map_err(|_| "süre doldu".to_string())?
    }
}

pub(crate) fn uid_set(uids: &[i64]) -> String {
    uids.iter().map(i64::to_string).collect::<Vec<_>>().join(",")
}

fn expand_copy_set(set: &[UidSetMember], max: usize) -> Option<Vec<i64>> {
    let mut expanded = Vec::new();
    for part in set {
        let (start, end) = match part {
            UidSetMember::Uid(uid) => (*uid, *uid),
            UidSetMember::UidRange(range) => (*range.start(), *range.end()),
        };
        if start == 0 || end < start || (u64::from(end) - u64::from(start) + 1) > max.saturating_sub(expanded.len()) as u64 {
            return None;
        }
        expanded.extend((start..=end).map(i64::from));
    }
    Some(expanded)
}

async fn command_on<S: AsyncBufRead + AsyncWrite + Unpin>(
    lines: &mut S,
    tag: &str,
    command: &str,
    write_error: &str,
) -> Result<bool, String> {
    let request = format!("{tag} {command}\r\n");
    timeout(wait(), async {
        lines.write_all(request.as_bytes()).await.map_err(|_| write_error.to_string())?;
        lines.flush().await.map_err(|_| write_error.to_string())?;
        loop {
            let reply = read_response(lines).await?;
            let mut words = reply.split_ascii_whitespace();
            match (words.next(), words.next()) {
                (Some(found), Some(status)) if found == tag => {
                    if status.eq_ignore_ascii_case("OK") { return Ok(true); }
                    if status.eq_ignore_ascii_case("NO") || status.eq_ignore_ascii_case("BAD") {
                        return Ok(false);
                    }
                    return Err("IMAP yanıtı geçersiz".to_string());
                }
                (Some("*"), Some(status)) if status.eq_ignore_ascii_case("BYE") => {
                    return Err("bağlantı koptu".to_string());
                }
                _ => {}
            }
        }
    })
    .await
    .map_err(|_| "süre doldu".to_string())?
}

async fn read(lines: &mut tokio::io::BufReader<TcpStream>) -> Result<String, String> {
    timeout(wait(), read_response(lines)).await.map_err(|_| "süre doldu".to_string())?
}

async fn read_response(lines: &mut (impl AsyncBufRead + Unpin)) -> Result<String, String> {
    let mut line = String::new();
    let read = lines.read_line(&mut line)
        .await
        .map_err(|_| "okunamadı".to_string())?;
    if read == 0 {
        return Err("bağlantı koptu".to_string());
    }
    Ok(line.trim_end_matches(['\r', '\n']).to_string())
}
