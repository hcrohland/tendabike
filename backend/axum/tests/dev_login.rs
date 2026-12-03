//! The dev-login route's offline contract: on a fully-offline
//! instance (no enabled providers), `GET /dev/login` mints a session for the
//! dev user (id 1), seeds the canonical fixture into the domain store, and
//! redirects to `/` — so the seeded user is readable via `GET /api/user`.
//!
//! This is a real-database contract: it needs `SCRATCH_DATABASE_URL` (a
//! disposable Postgres), so it is `#[ignore]`d (run with `-- --include-ignored`).
//! It runs in its own process so it can initialize the provider crate with no
//! enabled providers (the offline state) — the `lib_tests` contract suite
//! initializes it with providers enabled and is a separate process.

#[cfg(feature = "dev")]
use std::sync::{Arc, Once};

#[cfg(feature = "dev")]
use axum::Router;
#[cfg(feature = "dev")]
use http::{Method, Request, StatusCode, header};
#[cfg(feature = "dev")]
use http_body_util::BodyExt;
#[cfg(feature = "dev")]
use sqlx::migrate::MigrateDatabase;
#[cfg(feature = "dev")]
use tower::ServiceExt;

/// The scratch database url for `db_name`: `SCRATCH_DATABASE_URL`'s host with
/// the database name swapped to `db_name` (each test uses its own database, so
/// the offline-contract tests can run in parallel without racing on one DB).
/// The contract needs a disposable Postgres, like the `#[ignore]`d sqlx seam
/// suites.
#[cfg(feature = "dev")]
fn scratch_url(db_name: &str) -> String {
    let base = std::env::var("SCRATCH_DATABASE_URL").expect(
        "SCRATCH_DATABASE_URL is not set — the dev-login contract needs a scratch \
         database; set it to a disposable database URL and re-run",
    );
    let (prefix, _) = base
        .rsplit_once('/')
        .expect("scratch URL has a database name");
    format!("{prefix}/{db_name}")
}

/// A clean scratch database pool for `db_name`: force-drop any leftover
/// database, create a fresh one, and connect (so the "user has no data" check
/// is meaningful).
#[cfg(feature = "dev")]
async fn fresh_scratch_pool(db_name: &str) -> sqlx::PgPool {
    let url = scratch_url(db_name);
    let exists = sqlx::Postgres::database_exists(&url)
        .await
        .expect("check the scratch database");
    if exists {
        sqlx::Postgres::force_drop_database(&url)
            .await
            .expect("drop the leftover scratch database");
    }
    sqlx::Postgres::create_database(&url)
        .await
        .expect("create the scratch database");
    sqlx::PgPool::connect(&url)
        .await
        .expect("connect to the scratch database")
}

/// A single request against `app`, returning its status, headers, and body.
#[cfg(feature = "dev")]
async fn run(
    app: &Router,
    method: Method,
    uri: &str,
    cookie: Option<&str>,
) -> (StatusCode, http::HeaderMap, Vec<u8>) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, "localhost");
    if let Some(cookie) = cookie {
        builder = builder.header(header::COOKIE, cookie);
    }
    let req = builder
        .body(axum::body::Body::empty())
        .expect("valid request");
    let res = app
        .clone()
        .oneshot(req)
        .await
        .expect("oneshot request should succeed");
    let status = res.status();
    let headers = res.headers().clone();
    let body = res.into_body().collect().await.expect("body").to_bytes();
    (status, headers, body.to_vec())
}

/// The full offline dev-login app over the `db_name` scratch database: the
/// provider config with no enabled providers, a clean scratch database, the
/// Registry over it, and the production router plus the dev-login route over a
/// `MemoryStore` session layer. The offline-contract tests share this setup.
#[cfg(feature = "dev")]
async fn offline_app(db_name: &str) -> Router {
    // Initialize the provider config with NO providers (fully offline). The
    // provider crate's `init` is once-per-process, so guard it: both offline
    // tests run in one process and initialize with the same (offline) config.
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        tb_provider::init(tb_provider::ProviderConfig {
            strava_client_id: None,
            strava_client_secret: None,
            strava_redirect_url: "http://localhost:8000/strava/token".to_string(),
            icu_client_id: None,
            icu_client_secret: None,
            icu_redirect_url: "http://localhost:8000/icu/token".to_string(),
            icu_webhook_secret: String::new(),
        });
    });

    // Build a clean scratch database pool (a per-test database).
    let pg_pool = fresh_scratch_pool(db_name).await;
    let db_pool = tb_axum::dev::DbPool::new(pg_pool)
        .await
        .expect("migrate the scratch database");

    // Build the Registry (ServiceApi + ProviderService) over the pool — the
    // same composition the app's binary uses.
    let registry = tb_exec::Registry::with_defaults(
        tb_exec::DetachedBegin::new(db_pool.clone()),
        tb_exec::DomainFacadeImpl,
        tb_provider::UnifiedLaneImpl::<_>::new(
            tb_provider::ProviderLaneImpl::<tb_provider::strava::StravaSpec, _>::new(
                tb_provider::EntityFacadeImpl,
            ),
            tb_provider::ProviderLaneImpl::<tb_provider::icu::IcuSpec, _>::new(
                tb_provider::EntityFacadeImpl,
            ),
        ),
    );
    let api: Arc<dyn tb_exec::ServiceApi> = Arc::new(registry.clone());
    let provider: Arc<dyn tb_provider::ProviderService> = Arc::new(registry);

    // Build the production router plus the dev-login route, over a
    // `MemoryStore` session layer.
    tb_axum::dev::dev_test_router(api, provider, db_pool)
}

#[cfg(feature = "dev")]
#[tokio::test]
#[ignore]
async fn dev_login_offline_mints_a_session_and_seeds_the_fixture() {
    let app = offline_app("dev_login").await;

    // `GET /dev/login` → a `303` redirect to `/` with a `Set-Cookie` (the
    // minted session).
    let (status, headers, _body) = run(&app, Method::GET, "/dev/login", None).await;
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
    let (status, _headers, body) = run(&app, Method::GET, "/api/user", Some(cookie)).await;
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
    // The seeded canonical fixture: the dev user carries the workshop's gear.
    assert!(
        json["summary"]["parts"]
            .as_object()
            .map(|o| !o.is_empty())
            .unwrap_or(false),
        "the dev user must carry the seeded fixture's parts"
    );
}

/// `GET /dev/login?admin=1` is accepted (not a 400): the `?admin=1` form the
/// docs use must parse, and the admin path mints a session exactly like the
/// non-admin path — a `303` redirect to `/` with a `Set-Cookie`.
#[cfg(feature = "dev")]
#[tokio::test]
#[ignore]
async fn dev_login_admin_flag_is_accepted() {
    let app = offline_app("dev_login_admin").await;

    let (status, headers, _body) = run(&app, Method::GET, "/dev/login?admin=1", None).await;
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
