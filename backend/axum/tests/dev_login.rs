//! The dev-login route's offline contract: on a fully-offline
//! instance (no enabled providers) over a populated database, `GET /dev/login`
//! mints a session for the dev user (id 1) and redirects to `/` — so the
//! user is readable via `GET /api/user`. Over an unpopulated database it is
//! a `409` whose body names the `db-populate` command.
//!
//! The dev user and its data are loaded by the `db-populate` prep step (the
//! `populate` function the `db-populate` bin wraps) — the route itself no
//! longer seeds.
//!
//! This is a real-database contract: it needs `SCRATCH_DATABASE_URL` (a
//! disposable Postgres), so it is `#[ignore]`d (run with `-- --include-ignored`).
//! It runs in its own process so it can initialize the provider crate with no
//! enabled providers (the offline state) — the `lib_tests` contract suite
//! initializes it with providers enabled and is a separate process.

#[cfg(feature = "dev")]
mod common;

#[cfg(feature = "dev")]
use http::{Method, StatusCode, header};

/// The provider config with no providers (fully offline).
#[cfg(feature = "dev")]
fn offline_config() -> tb_provider::ProviderConfig {
    tb_provider::ProviderConfig {
        strava_client_id: None,
        strava_client_secret: None,
        strava_redirect_url: "http://localhost:8000/strava/token".to_string(),
        icu_client_id: None,
        icu_client_secret: None,
        icu_redirect_url: "http://localhost:8000/icu/token".to_string(),
        icu_webhook_secret: String::new(),
    }
}

/// Over a populated database, `GET /dev/login` mints a session for the dev
/// user (id 1) — a `303` redirect to `/` with a `Set-Cookie` — and the dev
/// user (loaded by the `db-populate` prep step) is readable via
/// `GET /api/user`.
#[cfg(feature = "dev")]
#[tokio::test]
#[ignore]
async fn dev_login_offline_mints_a_session() {
    let app = common::dev_login_app(offline_config(), "dev_login", true).await;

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
    // provider "strava") — the populated user is readable.
    let (status, _headers, body) = common::run(&app, Method::GET, "/api/user", Some(cookie)).await;
    assert_eq!(status, StatusCode::OK, "the dev user must be readable");
    let json: serde_json::Value = serde_json::from_slice(&body).expect("user response is json");
    assert_eq!(json["user"]["id"], 1, "the dev user is id 1");
    assert_eq!(
        json["user"]["provider"], "strava",
        "the dev user's provider resolves via the strava_users row"
    );
    // The canonical fixture: the dev user carries the workshop's gear.
    assert!(
        json["summary"]["parts"]
            .as_object()
            .map(|o| !o.is_empty())
            .unwrap_or(false),
        "the dev user must carry the fixture's parts"
    );
}

/// `GET /dev/login?admin=1` is accepted (not a 400): the `?admin=1` form the
/// docs use must parse, and the admin path mints a session exactly like the
/// non-admin path — a `303` redirect to `/` with a `Set-Cookie`.
#[cfg(feature = "dev")]
#[tokio::test]
#[ignore]
async fn dev_login_admin_flag_is_accepted() {
    let app = common::dev_login_app(offline_config(), "dev_login_admin", true).await;

    let (status, headers, _body) = common::run(&app, Method::GET, "/dev/login?admin=1", None).await;
    assert_eq!(
        status,
        StatusCode::SEE_OTHER,
        "`?admin=1` must be accepted (a redirect home), not a 400"
    );
    assert_eq!(headers["location"], "/", "the dev login must redirect to /");
    assert!(
        headers.get(header::SET_COOKIE).is_some(),
        "the admin dev login must set the session cookie"
    );
}

/// Over an unpopulated database, `GET /dev/login` is a `409` whose body
/// names the `db-populate` command — the actionable fix for the missing
/// dev user.
#[cfg(feature = "dev")]
#[tokio::test]
#[ignore]
async fn dev_login_unpopulated_db_is_a_409_naming_the_db_populate_command() {
    let app = common::dev_login_app(offline_config(), "dev_login_unpopulated", false).await;

    let (status, _headers, body) = common::run(&app, Method::GET, "/dev/login", None).await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "an unpopulated database must be a 409, not a minted session"
    );
    let body_str = String::from_utf8_lossy(&body);
    assert!(
        body_str.contains("cargo run -p tb_sqlx --bin db-populate"),
        "the 409 body must name the db-populate command, got: {body_str}"
    );
}
