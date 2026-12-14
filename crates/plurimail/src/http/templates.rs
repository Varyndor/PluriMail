use super::*;
use axum::extract::Request;
use axum::middleware::Next;

const SEND_MESSAGES: &[(&str, &str)] = &[
    ("taslak", "web-send-draft"),
    ("sirada", "web-send-queued"),
    ("gitti", "web-send-sent"),
    ("kopyasiz", "web-send-copy-missing"),
    ("kopya_inceleme", "web-send-copy-review"),
    ("izin_gerekli", "web-send-permission"),
    ("belirsiz", "web-send-uncertain"),
    ("kaldi", "web-send-failed"),
    ("ek_buyuk", "web-send-large"),
    ("bos", "web-send-empty"),
    ("salt_alim", "web-send-receive-only"),
    ("gonderen_yetkisiz", "web-send-address-denied"),
    ("kaynak_yok", "web-send-source-missing"),
    ("kaynak_govde_yok", "web-send-draft-body-missing"),
    ("kaynak_ek_yok", "web-send-source-attachment-missing"),
    ("taslak_hedef_yok", "web-send-drafts-folder-missing"),
];

pub(super) fn send_message_key(code: &str) -> Option<&'static str> {
    SEND_MESSAGES.iter().find(|&&(value, _)| value == code).map(|&(_, key)| key)
}

pub(super) fn connection_message(language: Language, error: crate::accounts::ConnectionError) -> String {
    use crate::accounts::ConnectionError::*;
    let message = match error {
        Imap(issue) => issue.message(language),
        Smtp => language.ui("ui-smtp-connect-failed"),
        RefreshPermission => language.ui("ui-oauth-refresh-permission"),
        Store => language.ui("ui-account-store-failed"),
    };
    message.to_owned()
}

pub(super) fn folder_message(language: Language, error: &FolderError) -> String {
    let key = match error.code {
        "hesap_yok" => "ui-account-missing",
        "imap_liste_reddedildi" => "ui-folder-list-rejected",
        "imap_oturumu_reddedildi" => "ui-imap-password-rejected",
        "izin_gerekli" => "ui-imap-reconnect",
        "klasor_listesi_alinamadi" => "ui-folder-list-failed",
        "klasor_listesi_bos" => "ui-folder-list-empty",
        "klasor_silinemez" => "ui-folder-cannot-delete",
        "klasor_adi_gecersiz" => "ui-folder-name-missing",
        "esleme_degisti" => "ui-folder-mapping-changed",
        "yerel_klasor_yok" => "ui-local-folder-missing",
        "sunucu_klasoru_secilemez" => "ui-server-folder-unavailable",
        "sunucu_klasoru_bagli" => "ui-server-folder-mapped",
        _ => "ui-folder-operation-failed",
    };
    match (error.code, &error.name) {
        ("klasor_adi_kullaniliyor", Some(name)) => language.ui_with("ui-folder-name-used", &[("name", name)]),
        ("birden_cok_esleme", Some(name)) => language.ui_with("ui-folder-duplicate-mapping", &[("name", name)]),
        _ => language.ui(key).to_owned(),
    }
}

pub(super) fn document(template: &str, context: LanguageContext, fields: &[(&str, &str)]) -> String {
    render(template, context.language(), Some(context), fields)
}

pub(super) fn fragment(template: &str, language: Language) -> String {
    render(template, language, None, &[])
}

fn render(template: &str, language: Language, context: Option<LanguageContext>, fields: &[(&str, &str)]) -> String {
    let mut output = String::with_capacity(template.len());
    let mut remaining = template;
    while let Some((prefix, tail)) = remaining.split_once("{{") {
        output.push_str(prefix);
        let Some((key, rest)) = tail.split_once("}}") else {
            output.push_str("{{");
            output.push_str(tail);
            return output;
        };
        match key {
            "lang" => output.push_str(language.code()),
            "dir" => output.push_str(language.direction()),
            "localization" if context.is_some() => {
                let mut data = context.unwrap().browser_messages();
                data["sendResults"] = serde_json::to_value(SEND_MESSAGES.iter().copied()
                    .collect::<std::collections::BTreeMap<_, _>>()).expect("sending status catalogue");
                let json = data.to_string().replace('<', "\\u003c");
                output.push_str("<script type=\"application/json\" id=\"ui-language\">");
                output.push_str(&json);
                output.push_str("</script><script>");
                output.push_str(include_str!("../../../../web/src/localization.js"));
                output.push_str("</script>");
            }
            key if key.starts_with("ui-") || key.starts_with("web-") => {
                output.push_str(&escape_attr(language.ui(key)));
            }
            key => match fields.iter().find(|&&(name, _)| name == key) {
                Some((_, value)) => output.push_str(value),
                None => {
                    output.push_str("{{");
                    output.push_str(key);
                    output.push_str("}}");
                }
            },
        }
        remaining = rest;
    }
    output.push_str(remaining);
    output
}

pub(super) async fn language_response(
    State(gate): State<Gate>,
    request: Request,
    next: Next,
) -> Response {
    let context = gate_language(&gate, request.headers());
    let Some(path) = request.extensions().get::<axum::extract::MatchedPath>()
        .map(|path| path.as_str().to_owned()) else {
        return next.run(request).await;
    };
    let is_fragment = path == "/" && request.uri().query().is_some_and(|query| {
        url::form_urlencoded::parse(query.as_bytes()).any(|(name, _)| name == "parca")
    });
    let accepts_html = request.headers().get(header::ACCEPT)
        .is_some_and(|value| value.to_str().is_ok_and(|value| value.contains("text/html")));
    let is_form_page = matches!(path.as_str(),
        "/uygulama" | "/hesap-ekle" | "/oauth/callback" | "/oauth/donus" | "/oauth/baslat" | "/bul")
        || path.starts_with("/ayar");
    let document = !is_fragment && !wants_json(request.headers()) && (accepts_html || is_form_page);
    let mut response = next.run(request).await;
    if matches!(path.as_str(), "/hazir" | "/ready" | "/ek" | "/disa" | "/logo.png" | "/favicon.ico"
        | "/favicon-32x32.png" | "/assets/{name}" | "/isaret" | "/liste") {
        return response;
    }
    let language = context.language();
    if !response.headers().contains_key(header::CONTENT_LANGUAGE) {
        let status = response.status();
        let content_type = response.headers().get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok()).unwrap_or_default();
        if status.is_client_error() || status.is_server_error() {
            if document && !content_type.starts_with("text/html") {
                response = error_page(context, status);
            } else if content_type.starts_with("text/plain") {
                // An extractor rejection can contain a submitted field value.
                response = (status, status_message(language, status)).into_response();
            }
        }
        response = localized(language, response);
    }
    if response.headers().get(header::CONTENT_LANGUAGE).is_some_and(|value| value == language.code()) {
        response.headers_mut().insert("x-plurimail-format", HeaderValue::from_static(context.format.code()));
    }
    response
}

pub(super) async fn missing(State(gate): State<Gate>, headers: HeaderMap) -> Response {
    error_page(gate_language(&gate, &headers), StatusCode::NOT_FOUND)
}

fn status_message(language: Language, status: StatusCode) -> &'static str {
    let key = match status {
        StatusCode::UNAUTHORIZED => "web-session-expired",
        StatusCode::NOT_FOUND => "ui-page-missing",
        StatusCode::BAD_REQUEST | StatusCode::UNPROCESSABLE_ENTITY
        | StatusCode::UNSUPPORTED_MEDIA_TYPE => "ui-invalid-request",
        StatusCode::CONFLICT => "ui-request-conflict",
        StatusCode::TOO_MANY_REQUESTS => "ui-request-busy",
        _ => "ui-request-failed",
    };
    language.ui(key)
}

fn error_page(context: LanguageContext, status: StatusCode) -> Response {
    let language = context.language();
    let message = escape(status_message(language, status));
    let html = document(
        r#"<!doctype html><html lang="{{lang}}" dir="{{dir}}"><meta charset="utf-8">
        <meta name="viewport" content="width=device-width, initial-scale=1">
        <title>{{message}} · PluriMail</title><main><h1>{{message}}</h1>
        <a href="/">{{ui-back-to-mailbox}}</a></main></html>"#,
        context, &[("message", &message)],
    );
    localized(language, (status, Html(html)))
}
