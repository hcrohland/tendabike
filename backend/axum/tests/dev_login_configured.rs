//! The dev-login route's dev-build contract: with provider credentials
//! *configured*, `GET /dev/login` mints a session for the dev user (id 1) —
//! the dev build blanks the credentials at startup (`dev` feature), so the
//! dev login never coexists with a real provider. The dev user and its data
//! are loaded by the `db-populate` prep step (the route itself no longer
//! seeds).
//!
//! This is a real-database contract: it needs `SCRATCH_DATABASE_URL` (a
//! disposable Postgres), so it is `#[ignore]`d (run with
//! `-- --include-ignored`). It runs in its own process so it can initialize
//! the provider crate with credentials configured — `tests/dev_login.rs`
//! initializes it with none and is a separate process.

#[cfg(feature = "dev")]
mod common;

#[cfg(feature = "dev")]
use http::{Method, StatusCode, header};

/// The provider config with credentials configured (both client ids set).
#[cfg(feature = "dev")]
fn configured_config() -> tb_provider::ProviderConfig {
    tb_provider::ProviderConfig {
        strava_client_id: Some("configured-strava-client-id".to_string()),
        strava_client_secret: Some("configured-strava-client-secret".to_string()),
        strava_redirect_url: "http://localhost:8000/strava/token".to_string(),
        icu_client_id: Some("configured-icu-client-id".to_string()),
        icu_client_secret: Some("configured-icu-client-secret".to_string()),
        icu_redirect_url: "http://localhost:8000/icu/token".to_string(),
        icu_webhook_secret: String::new(),
    }
}

/// The dev-build contract end to end: with provider credentials configured,
/// `GET /dev/login` mints a session for the dev user (id 1) — the configured
/// credentials are a startup concern (blanked by the `dev` feature), not a
/// refusal trigger on the route.
#[cfg(feature = "dev")]
#[tokio::test]
#[ignore]
async fn dev_login_mints_a_session_with_credentials_configured() {
    let app = common::dev_login_app(configured_config(), "dev_login_configured", true).await;

    // `GET /dev/login` → a `303` redirect to `/` with a `Set-Cookie` (the
    // minted session).
    let (status, headers, _body) = common::run(&app, Method::GET, "/dev/login", None).await;
    assert_eq!(
        status,
        StatusCode::SEE_OTHER,
        "the dev login must redirect home"
    );
    assert_eq!(headers["location"], "/", "the dev login must redirect to /");
    let set_cookie = headers
        .get(header::SET_COOKIE)
        .expect("the dev login must set the session cookie")
        .to_str()
        .expect("cookie is a string");
    let cookie = set_cookie.split(';').next().expect("cookie value");
    assert!(!cookie.is_empty(), "the session cookie must be non-empty");

    // `GET /api/user` with the cookie → `200` carrying the dev user (id 1,
    // provider "strava") — the seeded user is readable.
    let (status, _headers, body) = common::run(&app, Method::GET, "/api/user", Some(cookie)).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the seeded dev user must be readable"
    );
    let json: serde_json::Value = serde_json::from_slice(&body).expect("user response is json");
    assert_eq!(json["user"]["id"], 1, "the dev user is id 1");
    assert_eq!(
        json["user"]["provider"], "strava",
        "the dev user's provider resolves via the strava_users row"
    );
}
