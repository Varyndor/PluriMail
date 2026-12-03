use super::{
    ExtraSettings, Gate, OAUTH_AGE, OAuthReturn, Provider, complete_oauth, escape, escape_attr,
    oauth_account_notice, session_token, session_valid, settings_document,
};
use axum::Router;
use axum::extract::{Form, Query, State};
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

pub(super) async fn listen(listener: TcpListener, gate: Gate, stop: oneshot::Receiver<()>) {
    let app = Router::new()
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
    Query(mut form): Query<OAuthReturn>,
) -> Response {
    if method != Method::GET {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let Some(address) = gate.desktop_callback else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let host = address.to_string();
    if !headers
        .get(header::HOST)
        .is_some_and(|value| value == host.as_str())
    {
        return StatusCode::FORBIDDEN.into_response();
    }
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
        return browser_result(
            StatusCode::BAD_REQUEST,
            "Posta sağlayıcısının dönüşü geçersiz.",
        );
    }

    let mut requests = gate.oauth_requests.lock().await;
    requests.retain(|_, request| request.started.elapsed() < OAUTH_AGE);
    if let Some(request) = requests.get_mut(&form.state)
        && request.returned.is_none()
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
            StatusCode::OK,
            "Yanıt PluriMail’e ulaştı. Bu sekmeyi kapatıp uygulamaya dönebilirsiniz.",
        );
    }
    browser_result(
        StatusCode::GONE,
        "Bu posta izni isteği artık geçerli değil. PluriMail’den yeniden başlayın.",
    )
}

fn browser_result(status: StatusCode, message: &str) -> Response {
    let html = format!(
        r#"<!doctype html><html lang="tr"><meta charset="utf-8"><title>PluriMail posta izni</title>
        <p>{message}</p><script>history.replaceState(null, "", location.pathname);</script></html>"#
    );
    (status, PRIVATE, [(header::CONTENT_SECURITY_POLICY,
        "default-src 'none'; script-src 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'")], Html(html)).into_response()
}

pub(super) fn waiting_page(
    address: &str,
    provider: Provider,
    state: &str,
    location: &str,
) -> Response {
    let html = include_str!("oauth-bekle.html")
        .replace("{{saglayici}}", provider.name())
        .replace("{{adres}}", &escape(address))
        .replace("{{state}}", &escape_attr(state))
        .replace("{{izin_adresi}}", &escape_attr(location));
    // Bekleme sayfasındaki yerel POST formu köken başlığını korur.
    (
        [("cache-control", "no-store"), ("referrer-policy", "same-origin")],
        Html(html),
    )
        .into_response()
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Action {
    Durum,
    Tamamla,
    Iptal,
}

#[derive(Deserialize)]
struct ResultForm {
    state: String,
    islem: Action,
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
                "Bu posta izni isteği artık geçerli değil.",
            )
                .into_response();
        };
        match form.islem {
            Action::Durum if request.returned.is_some() => {
                return (StatusCode::OK, PRIVATE).into_response();
            }
            Action::Durum => return (StatusCode::NO_CONTENT, PRIVATE).into_response(),
            Action::Tamamla if request.returned.is_none() => {
                return StatusCode::CONFLICT.into_response();
            }
            _ => requests
                .remove(&form.state)
                .expect("doğrulanmış posta izni"),
        }
    };
    if form.islem == Action::Iptal {
        return oauth_account_notice(
            &gate,
            &request.address,
            request.provider,
            "Posta izni isteği iptal edildi.",
        )
        .await;
    }
    let mut request = request;
    let returned = request
        .returned
        .take()
        .expect("doğrulanmış posta izni dönüşü");
    complete_oauth(&gate, request, returned).await
}

pub(super) fn settings() -> Response {
    let mut content = String::from(
        r#"<section class="ayar-grubu" aria-labelledby="oauth-masaustu-baslik">
        <h2 id="oauth-masaustu-baslik">Masaüstü posta yetkilendirmesi</h2>
        <p>Hesap eklerken izin ekranı sistem tarayıcısında açılır.</p><ul>"#,
    );
    for provider in Provider::ALL {
        let name = provider.name();
        let status = if provider.desktop_client_id().is_ok() {
            "Uygulama kaydı var"
        } else if provider == Provider::Yandex {
            "Belirteç yenilemesi doğrulanacak"
        } else {
            "Bu pakette uygulama kaydı yok"
        };
        content.push_str(&format!("<li><strong>{name}</strong> · {status}</li>"));
    }
    content.push_str("</ul></section>");
    (
        PRIVATE,
        Html(settings_document(
            None,
            "",
            false,
            None,
            Some(ExtraSettings::Providers(&content)),
        )),
    )
        .into_response()
}
