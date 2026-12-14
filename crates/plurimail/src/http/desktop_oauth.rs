use super::{
    Gate, LanguageContext, OAUTH_AGE, OAuthReturn, Provider, templates, complete_oauth, escape,
    escape_attr, gate_language, localized, oauth_account_notice, session_token, session_valid,
};
use axum::Router;
use axum::extract::{Form, Query, State};
use axum::extract::rejection::QueryRejection;
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use serde::Deserialize;
use tokio::net::TcpListener;
use tokio::sync::oneshot;

const PRIVATE: [(&str, &str); 2] = [
    ("cache-control", "no-store"),
    ("referrer-policy", "no-referrer"),
];

#[derive(Clone, Copy)]
pub(super) enum CallbackStatus {
    Ready,
    Unavailable,
}

pub(super) async fn listen(listener: TcpListener, gate: Gate, stop: oneshot::Receiver<()>) {
    let app = Router::new()
        .route("/oauth/callback", get(returned))
        .route("/oauth/donus", get(returned))
        .with_state(gate);
    let _ = axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = stop.await;
        })
        .await;
}

pub(super) fn routes(app: Router<Gate>) -> Router<Gate> {
    app.route("/oauth/masaustu-sonuc", post(result))
}

fn valid_state(state: &str) -> bool {
    state.len() == 43
        && state
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

async fn returned(
    State(gate): State<Gate>,
    method: Method,
    headers: HeaderMap,
    form: Result<Query<OAuthReturn>, QueryRejection>,
) -> Response {
    let browser_language = LanguageContext::automatic(
        headers.get_all(header::ACCEPT_LANGUAGE).iter().map(|value| value.as_bytes()),
    );
    if method != Method::GET {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    if !matches!(gate.desktop_callback, Some(CallbackStatus::Ready)) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let host = headers.get(header::HOST).and_then(|value| value.to_str().ok());
    if !Provider::ALL.into_iter().any(|provider| host == Some(provider.desktop_authority().as_str())) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Query(mut form) = match form {
        Ok(form) => form,
        Err(error) => return browser_result(browser_language, error.status(), "ui-oauth-invalid-response"),
    };
    let valid_answer = match (&form.code, &form.error) {
        (Some(code), None) => {
            !code.is_empty()
                && code.len() <= 8192
                && code.bytes().all(|byte| byte.is_ascii_graphic())
        }
        (None, Some(error)) => !error.is_empty() && error.len() <= 128,
        _ => false,
    };
    if !valid_state(&form.state) || !valid_answer {
        return browser_result(browser_language, StatusCode::BAD_REQUEST, "ui-oauth-invalid-response");
    }

    let mut requests = gate.oauth_requests.lock().await;
    let expired_language = requests.get(&form.state)
        .filter(|request| host == Some(request.provider.desktop_authority().as_str()))
        .map_or(browser_language, |request| request.language);
    requests.retain(|_, request| request.started.elapsed() < OAUTH_AGE);
    if let Some(request) = requests.get_mut(&form.state)
        && request.returned.is_none()
        && host == Some(request.provider.desktop_authority().as_str())
        && session_valid(&gate, &request.session).await
    {
        form.error = form.error.as_deref().map(|error| {
            if error == "access_denied" {
                "access_denied".into()
            } else {
                "provider_error".into()
            }
        });
        request.returned = Some(form);
        return browser_result(
            request.language,
            StatusCode::OK,
            "ui-oauth-response-received",
        );
    }
    browser_result(
        expired_language,
        StatusCode::GONE,
        "ui-oauth-invalid-or-expired",
    )
}

fn browser_result(context: LanguageContext, status: StatusCode, key: &str) -> Response {
    let html = templates::document(
        r#"<!doctype html><html lang="{{lang}}" dir="{{dir}}"><meta charset="utf-8"><title>{{ui-oauth-title}}</title>
        <p>{{message}}</p><script>history.replaceState(null, "", location.pathname);</script></html>"#,
        context, &[("message", &escape(context.language().ui(key)))],
    );
    localized(context.language(), (status, PRIVATE, [(header::CONTENT_SECURITY_POLICY,
        "default-src 'none'; script-src 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'")], Html(html)))
}

pub(super) fn waiting_page(
    address: &str,
    provider: Provider,
    state: &str,
    location: &str,
    context: LanguageContext,
) -> Response {
    let title = context.language().ui_with("ui-oauth-provider-title", &[("provider", provider.name())]);
    let html = templates::document(include_str!("oauth-wait.html"), context, &[
        ("oauth-title", &escape(&title)), ("address", &escape(address)),
        ("state", &escape_attr(state)), ("permission_url", &escape_attr(location)),
    ]);
    // The local POST form on the waiting page preserves the origin header.
    localized(context.language(), (
        [("cache-control", "no-store"), ("referrer-policy", "same-origin")],
        Html(html),
    ))
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Action {
    Status,
    Complete,
    Cancel,
}

#[derive(Deserialize)]
struct ResultForm {
    state: String,
    action: Action,
}

async fn result(
    State(gate): State<Gate>,
    headers: HeaderMap,
    Form(form): Form<ResultForm>,
) -> Response {
    let Some(session) = session_token(&headers) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if !session_valid(&gate, session).await {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if !valid_state(&form.state) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let request = {
        let mut requests = gate.oauth_requests.lock().await;
        requests.retain(|_, request| request.started.elapsed() < OAUTH_AGE);
        let Some(request) = requests
            .get(&form.state)
            .filter(|request| request.session == session)
        else {
            return (
                StatusCode::GONE,
                PRIVATE,
                gate_language(&gate, &headers).language().ui("web-oauth-expired"),
            )
                .into_response();
        };
        match form.action {
            Action::Status if request.returned.is_some() => {
                return (StatusCode::OK, PRIVATE).into_response();
            }
            Action::Status => return (StatusCode::NO_CONTENT, PRIVATE).into_response(),
            Action::Complete if request.returned.is_none() => {
                return StatusCode::CONFLICT.into_response();
            }
            _ => requests
                .remove(&form.state)
                .expect("doğrulanmış posta izni"),
        }
    };
    if form.action == Action::Cancel {
        return oauth_account_notice(
            &gate,
            &request.address,
            request.provider,
            request.language.language().ui("ui-oauth-cancelled"),
            request.language,
        )
        .await;
    }
    let mut request = request;
    let returned = request
        .returned
        .take()
        .expect("doğrulanmış posta izni dönüşü");
    let context = request.language;
    complete_oauth(&gate, request, returned, context).await
}
