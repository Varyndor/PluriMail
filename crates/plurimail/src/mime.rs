// Bu dosyaya uygulanan AGPL-3.0 ek koşulları depo kökündeki NOTICE.md dosyasındadır.

pub struct Letter {
    pub html: bool,
    pub body: String,
    pub images: Vec<(String, String, String)>,
    pub files: Vec<(String, String, String)>,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct RemotePart {
    pub section: String,
    pub name: Option<String>,
    pub kind: String,
    pub encoding: String,
    pub charset: String,
    pub cid: Option<String>,
    pub octets: u32,
    #[serde(default)]
    pub attached: bool,
}

pub(crate) fn imap_parts(tree: &async_imap::imap_proto::BodyStructure<'_>) -> (Vec<usize>, Vec<RemotePart>) {
    let mut parts = Vec::new();
    let bodies = flatten(tree, "", &mut parts, 0);
    (bodies, parts)
}

fn flatten(tree: &async_imap::imap_proto::BodyStructure<'_>, prefix: &str, found: &mut Vec<RemotePart>, depth: usize) -> Vec<usize> {
    use async_imap::imap_proto::{BodyStructure, ContentEncoding};
    if depth >= 32 { return Vec::new(); }
    let (common, part) = match tree {
        BodyStructure::Multipart { common, bodies, .. } => {
            let alternative = common.ty.subtype.eq_ignore_ascii_case("alternative");
            let related = common.ty.subtype.eq_ignore_ascii_case("related");
            let start = related.then(|| common.ty.params.as_ref().and_then(|params|
                param_values(params.iter().map(|(name, value)| (name.as_ref(), value.as_ref())), "start"))).flatten();
            let root = start.as_deref().and_then(|start| bodies.iter().position(|part| match part {
                BodyStructure::Basic { other, .. } | BodyStructure::Text { other, .. }
                | BodyStructure::Message { other, .. } => other.id.as_deref().is_some_and(|id|
                    id.trim_matches(['<', '>']) == start.trim_matches(['<', '>'])),
                BodyStructure::Multipart { .. } => false,
            })).unwrap_or(0);
            let mut candidates = Vec::new();
            for (index, body) in bodies.iter().enumerate() {
                let number = index + 1;
                let section = if prefix.is_empty() { number.to_string() } else { format!("{prefix}.{number}") };
                let child = flatten(body, &section, found, depth + 1);
                if alternative {
                    candidates.extend(child.into_iter().rev());
                } else if (related && index == root) || (!related && candidates.is_empty()) {
                    candidates = child;
                }
            }
            if alternative { candidates.reverse(); }
            if common.disposition.as_ref().is_some_and(|value| value.ty.eq_ignore_ascii_case("attachment")) {
                candidates.clear();
            }
            return candidates;
        }
        BodyStructure::Basic { common, other, .. } | BodyStructure::Text { common, other, .. }
        | BodyStructure::Message { common, other, .. } => (common, other),
    };
    let kind = format!("{}/{}", common.ty.ty.to_ascii_lowercase(), common.ty.subtype.to_ascii_lowercase());
    let disposition = common.disposition.as_ref();
    let from_disposition = disposition.and_then(|value| value.params.as_ref())
        .and_then(|params| param_values(params.iter().map(|(key, value)| (key.as_ref(), value.as_ref())), "filename"));
    let name = from_disposition.or_else(|| common.ty.params.as_ref()
        .and_then(|params| param_values(params.iter().map(|(key, value)| (key.as_ref(), value.as_ref())), "name")));
    let attached = disposition.is_some_and(|value| value.ty.eq_ignore_ascii_case("attachment"));
    let name = if name.is_none() && (attached || matches!(tree, BodyStructure::Message { .. })) {
        Some(if kind == "message/rfc822" { "ileti.eml" } else { "ek" }.into())
    } else { name };
    let charset = common.ty.params.as_ref().and_then(|params| param_values(params.iter().map(|(key, value)| (key.as_ref(), value.as_ref())), "charset"))
        .unwrap_or_default();
    let encoding = match &part.transfer_encoding {
        ContentEncoding::Base64 => "base64",
        ContentEncoding::QuotedPrintable => "quoted-printable",
        _ => "",
    };
    let is_body = name.is_none() && matches!(kind.as_str(), "text/plain" | "text/html");
    let index = found.len();
    found.push(RemotePart {
        section: if prefix.is_empty() { "1".into() } else { prefix.into() }, name, kind, charset,
        encoding: encoding.into(), cid: part.id.as_ref().map(|id| id.trim_matches(['<', '>']).into()), octets: part.octets, attached,
    });
    if is_body { vec![index] } else { Vec::new() }
}

pub fn attachment_at(packed: &str, name: &str) -> Option<(String, Vec<u8>)> {
    attachment_limited(packed, name, u64::MAX).ok().flatten()
}

pub(crate) fn attachment_limited(packed: &str, name: &str, limit: u64) -> Result<Option<(String, Vec<u8>)>, ()> {
    packed_attachments(packed).find(|(filename, _, _)| filename == name)
        .map(|(_, kind, body)| unpack_attachment(kind, body, limit)).transpose()
}

pub(crate) fn packed_attachments(packed: &str) -> impl Iterator<Item = (String, &str, &str)> {
    crate::html::split_attachments(packed).0.split("</a></p>").filter_map(|link| {
        let after_name = link.strip_prefix("<p class=\"ek\"><a download=\"")?;
        let (name, rest) = after_name.split_once('"')?;
        let (_, href) = rest.split_once("href=\"data:")?;
        let (kind, body) = href.split('"').next()?.split_once(";base64,")?;
        let name = name.replace("&quot;", "\"").replace("&#39;", "'")
            .replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&");
        Some((name, kind, body))
    })
}

pub(crate) fn attachment_size(body: &str) -> u64 {
    let symbols = body.bytes().filter(|byte| !byte.is_ascii_whitespace() && *byte != b'=').count() as u64;
    symbols.saturating_mul(3) / 4
}

pub(crate) fn unpack_attachment(kind: &str, body: &str, limit: u64) -> Result<(String, Vec<u8>), ()> {
    if attachment_size(body) > limit { return Err(()); }
    Ok((kind.to_string(), decode_transfer("base64", body.as_bytes())))
}

pub fn pack(raw: &str) -> String { pack_bytes(raw.as_bytes()) }

pub(crate) fn pack_bytes(raw: &[u8]) -> String {
    let letter = read_piece(raw, 0);
    let mut body = letter.body;
    for (cid, kind, data) in &letter.images {
        if media_is_image(kind) && let Some(needle) = cid_in(&body, cid) {
            body = body.replace(&needle, &format!("data:{kind};base64,{data}"));
        }
    }
    let mut files = String::new();
    for (name, kind, data) in &letter.files {
        let escaped = escape_attribute(name);
        let kind = safe_media(kind);
        files.push_str(&format!("<p class=\"ek\"><a download=\"{escaped}\" href=\"data:{kind};base64,{data}\" data-attachment=\"{escaped}\">{}</a></p>", escape(name)));
    }
    format!("{files}{}", display_text(&body, letter.html))
}

pub(crate) fn display_text(body: &str, html: bool) -> String {
    if html { body.to_owned() } else { format!("<pre class=\"duz\">{}</pre>", escape(body)) }
}

pub(crate) fn display_is_plain(body: &str) -> bool {
    crate::html::split_attachments(body).1.starts_with("<pre class=\"duz\">")
}

pub(crate) fn media_is_image(kind: &str) -> bool {
    matches!(kind, "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/avif")
}

pub(crate) fn safe_media(kind: &str) -> &str {
    let valid = kind.split_once('/').is_some_and(|(major, minor)| {
        !major.is_empty() && !minor.is_empty() && major.bytes().chain(minor.bytes()).all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'+' | b'.' | b'_' | b'!')
        })
    });
    if valid { kind } else { "application/octet-stream" }
}

fn escape_attribute(text: &str) -> String {
    escape(text).replace('"', "&quot;").replace('\'', "&#39;")
}

pub fn cid_in(body: &str, cid: &str) -> Option<String> {
    let tail = cid.split(['@', '/']).next().unwrap_or(cid);
    let lower = body.to_ascii_lowercase();
    let mut from = 0;
    while let Some(at) = lower[from..].find("cid:") {
        let start = from + at;
        let after = start + 4;
        let end = body[after..].find(['"', '\'', '>', ' ', ')']).map(|len| after + len).unwrap_or(body.len());
        let found = &body[after..end];
        if !found.is_empty() && (found == cid || found.ends_with(tail) || cid.ends_with(found)) {
            return Some(body[start..end].to_string());
        }
        from = end.max(after);
    }
    None
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

pub fn render(raw: &str) -> Letter { read_piece(raw.as_bytes(), 0) }

fn empty() -> Letter {
    Letter { html: false, body: String::new(), images: Vec::new(), files: Vec::new() }
}

fn read_piece(raw: &[u8], depth: usize) -> Letter {
    let mut letter = empty();
    if depth >= 32 { return letter; }
    let (headers, content) = split_head(raw);
    let kind = header_value(&headers, "content-type");
    let encoding = header_value(&headers, "content-transfer-encoding");
    let disposition = header_value(&headers, "content-disposition");
    let name = parameter(&disposition, "filename").or_else(|| parameter(&kind, "name"));
    let cid = header_value(&headers, "content-id");
    let media = kind.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    let media = if media.is_empty() { "text/plain" } else { media.as_str() };
    if disposition.split(';').next().is_some_and(|value| value.trim().eq_ignore_ascii_case("attachment"))
        || (name.is_some() && !media.starts_with("text/") && cid.is_empty())
    {
        letter.files.push((name.unwrap_or_default(), media.into(), b64(&decode_transfer(&encoding, content))));
    } else if let Some(boundary) = parameter(&kind, "boundary") && media.starts_with("multipart/") {
        let pieces = sections(content, &boundary);
        let start = parameter(&kind, "start");
        let root = start.as_deref().and_then(|start| pieces.iter().position(|piece| {
            let id = header_value(&split_head(piece).0, "content-id");
            id.trim_matches(['<', '>']) == start.trim_matches(['<', '>'])
        })).unwrap_or(0);
        for (index, piece) in pieces.into_iter().enumerate() {
            let inner = read_piece(piece, depth + 1);
            if !inner.body.trim().is_empty() && match media {
                "multipart/related" => index == root,
                "multipart/alternative" => true,
                _ => letter.body.is_empty(),
            } {
                letter.html = inner.html;
                letter.body = inner.body;
            }
            letter.images.extend(inner.images);
            letter.files.extend(inner.files);
        }
    } else if !cid.is_empty() && media.starts_with("image/") {
        letter.images.push((cid.trim_matches(['<', '>']).into(), media.into(), b64(&decode_transfer(&encoding, content))));
    } else if matches!(media, "text/html" | "text/plain") {
        let data = decode_transfer(&encoding, content);
        letter.html = media == "text/html";
        letter.body = charset(&parameter(&kind, "charset").unwrap_or_default(), &data);
    }
    letter
}

fn sections<'a>(content: &'a [u8], boundary: &str) -> Vec<&'a [u8]> {
    let marker = format!("--{boundary}");
    let mut found = Vec::new();
    let mut start = None;
    let mut offset = 0;
    for line in content.split_inclusive(|byte| *byte == b'\n') {
        let marker_line = line.trim_ascii_end();
        if let Some(tail) = marker_line.strip_prefix(marker.as_bytes()) && matches!(tail, b"" | b"--") {
            if let Some(from) = start {
                let part: &[u8] = &content[from..offset];
                found.push(part.strip_suffix(b"\r\n").or_else(|| part.strip_suffix(b"\n")).unwrap_or(part));
            }
            if tail == b"--" { return found; }
            start = Some(offset + line.len());
        }
        offset += line.len();
    }
    if let Some(from) = start { found.push(&content[from..]); }
    found
}

fn split_head(raw: &[u8]) -> (String, &[u8]) {
    let crlf = raw.windows(4).position(|bytes| bytes == b"\r\n\r\n").map(|index| (index, 4));
    let lf = raw.windows(2).position(|bytes| bytes == b"\n\n").map(|index| (index, 2));
    let delimiter = crlf.into_iter().chain(lf).min_by_key(|(offset, _)| *offset);
    match delimiter {
        Some((offset, width)) => (String::from_utf8_lossy(&raw[..offset]).into_owned(), &raw[offset + width..]),
        None => (String::new(), raw),
    }
}

pub(crate) fn header_value(headers: &str, name: &str) -> String {
    let mut value = String::new();
    let mut matched = false;
    for line in headers.lines() {
        if line.starts_with([' ', '\t']) {
            if matched { value.push(' '); value.push_str(line.trim()); }
        } else if matched {
            break;
        } else if let Some((key, text)) = line.split_once(':') && key.trim().eq_ignore_ascii_case(name) {
            value.push_str(text.trim());
            matched = true;
        }
    }
    value
}

pub(crate) fn parameter(header: &str, name: &str) -> Option<String> {
    let mut fields = Vec::new();
    let mut quoted = false;
    let mut escaped = false;
    let mut start = 0;
    for (offset, character) in header.char_indices() {
        if escaped { escaped = false; continue; }
        if quoted && character == '\\' { escaped = true; continue; }
        if character == '"' { quoted = !quoted; }
        if character == ';' && !quoted {
            fields.push(&header[start..offset]);
            start = offset + 1;
        }
    }
    fields.push(&header[start..]);
    let values: Vec<_> = fields.into_iter().skip(1).filter_map(|field| {
        let (key, value) = field.split_once('=')?;
        let value = value.trim();
        let value = if let Some(inner) = value.strip_prefix('"').and_then(|text| text.strip_suffix('"')) {
            let mut output = String::new();
            let mut characters = inner.chars();
            while let Some(character) = characters.next() {
                output.push(if character == '\\' { characters.next().unwrap_or(character) } else { character });
            }
            output
        } else { value.into() };
        Some((key.trim().to_ascii_lowercase(), value))
    }).collect();
    param_values(values.iter().map(|(key, value)| (key.as_str(), value.as_str())), name)
}

pub(crate) fn param_values<'a>(values: impl Iterator<Item = (&'a str, &'a str)>, name: &str) -> Option<String> {
    let mut plain = None;
    let mut extended = None;
    let mut segments = std::collections::BTreeMap::new();
    for (key, value) in values {
        let key = key.to_ascii_lowercase();
        match key.strip_prefix(name) {
            Some("") => plain = Some(value),
            Some("*") => extended = Some(value),
            Some(suffix) if suffix.starts_with('*') => {
                let sequence = suffix[1..].trim_end_matches('*');
                if let Ok(index) = sequence.parse::<usize>() {
                    segments.insert(index, (value, suffix.ends_with('*')));
                }
            }
            _ => {}
        }
    }
    if let Some(value) = extended {
        let (label, text) = extended_value(value);
        return Some(charset(label, &percent_encoding::percent_decode_str(text).collect::<Vec<_>>()));
    }
    if segments.contains_key(&0) {
        let mut bytes = Vec::new();
        let mut label = "";
        for (index, (found, (value, encoded))) in segments.into_iter().enumerate() {
            if index != found { break; }
            let value = if index == 0 && encoded {
                let (charset, text) = extended_value(value);
                label = charset;
                text
            } else { value };
            if encoded { bytes.extend(percent_encoding::percent_decode_str(value)); }
            else { bytes.extend_from_slice(value.as_bytes()); }
        }
        return Some(charset(label, &bytes));
    }
    plain.map(crate::session::decode_words)
}

fn extended_value(value: &str) -> (&str, &str) {
    value.split_once('\'').and_then(|(label, text)| text.split_once('\'').map(|(_, payload)| (label, payload)))
        .unwrap_or(("", value))
}

pub(crate) fn charset(label: &str, data: &[u8]) -> String {
    let label = label.trim();
    if label.eq_ignore_ascii_case("us-ascii") {
        return String::from_utf8_lossy(data).into_owned();
    }
    match encoding_rs::Encoding::for_label(label.as_bytes()) {
        Some(encoding) => encoding.decode(data).0.into_owned(),
        None => String::from_utf8_lossy(data).into_owned(),
    }
}

pub(crate) fn decode_transfer(encoding: &str, data: &[u8]) -> Vec<u8> {
    if encoding.eq_ignore_ascii_case("base64") {
        let compact: Vec<_> = data.iter().copied().filter(|byte| !byte.is_ascii_whitespace()).collect();
        use base64::Engine;
        return base64::engine::general_purpose::STANDARD.decode(&compact)
            .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(&compact)).unwrap_or_default();
    }
    if !encoding.eq_ignore_ascii_case("quoted-printable") { return data.to_vec(); }
    let mut raw = Vec::with_capacity(data.len());
    let mut rest = data;
    while let Some((&byte, tail)) = rest.split_first() {
        rest = tail;
        if byte == b'=' {
            if let Some(left) = rest.strip_prefix(b"\r\n").or_else(|| rest.strip_prefix(b"\n")) {
                rest = left;
                continue;
            }
            if let [a, b, tail @ ..] = rest
                && let (Some(high), Some(low)) = (char::from(*a).to_digit(16), char::from(*b).to_digit(16))
            {
                raw.push((high * 16 + low) as u8);
                rest = tail;
                continue;
            }
        }
        raw.push(byte);
    }
    raw
}

pub fn b64(data: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(data)
}
