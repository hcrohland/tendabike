//! Shared helpers for the dev-login integration suites (`dev` feature): the
//! scratch-database setup and the app builder both suites drive. Each suite
//! file is its own test binary and initializes the provider crate its own
//! way (the provider config is once-per-process).

use std::sync::{Arc, Once};

use axum::Router;
use http::{Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use sqlx::migrate::MigrateDatabase;
use tower::ServiceExt;

/// The scratch database url for `db_name`: `SCRATCH_DATABASE_URL`'s host with
/// the database name swapped to `db_name` (each test uses its own database,
/// so the suites can run in parallel without racing on one DB). The contract
/// needs a disposable Postgres, like the `#[ignore]`d sqlx seam suites.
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
pub async fn run(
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

/// The full dev-login app over the `db_name` scratch database: the given
/// provider config (initialized once per process), a clean scratch database,
/// the canonical fixture loaded when asked to `populate` (the `db-populate`
/// prep step), the Registry over it, and the production router plus the
/// dev-login route over a `MemoryStore` session layer.
pub async fn dev_login_app(
    provider_config: tb_provider::ProviderConfig,
    db_name: &str,
    populate: bool,
) -> Router {
    // The provider crate's `init` is once-per-process, so guard it: every
    // test in this binary shares the one config the suite passed in.
    static ONCE: Once = Once::new();
    ONCE.call_once(|| tb_provider::init(provider_config));

    // Build a clean scratch database pool (a per-test database).
    let pg_pool = fresh_scratch_pool(db_name).await;
    let db_pool = tb_sqlx::DbPool::new(pg_pool)
        .await
        .expect("migrate the scratch database");

    // The dev user and its data exist only when the `db-populate` prep step
    // has run (the route mints only when the dev user's provider resolves).
    if populate {
        tb_sqlx::snapshot::populate(&db_pool)
            .await
            .expect("populate the scratch database");
    }

    // Build the Registry (DomainService + ProviderService) over the pool — the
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
        Arc::new(tb_provider::ProviderOpsImpl::new(
            tb_provider::EntityFacadeImpl,
        )),
    );
    let domain: Arc<dyn tb_exec::DomainService> = Arc::new(registry.clone());
    let provider: Arc<dyn tb_provider::ProviderService> = Arc::new(registry);

    // Build the production router plus the dev-login route, over a
    // `MemoryStore` session layer.
    tb_axum::dev::dev_test_router(domain, provider)
}
