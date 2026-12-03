//! The dev-login route: a compile-gated (`dev` feature) login
//! for the fully-offline dev instance. It turns an offline instance into an
//! authenticated one carrying the canonical workshop's data, in a single hit:
//! it seeds the canonical fixture into the domain store on first use, inserts
//! a `strava_users` row so the dev user's provider resolves, and mints a
//! session through the app's own `RequestSession` path. It refuses at request
//! time whenever a provider is enabled — so it never coexists with a real (or
//! dummy-credential) provider, and is absent from any production binary.
//!
//! The dev user is identified by a row in the existing `strava_users` table
//! (no `Provider::Dev` variant — the activity ids are `dev:`-prefixed, which
//! is opaque domain data).

use axum::{Router, extract::Query, response::Redirect, routing::get};
use tb_domain::{TbResult, UserId};
use tower_sessions::Session;

use crate::{RequestSession, error::AppError};

/// The facade for the `tb_axum -> tb_sqlx` edge (ADR-0015): `dev.rs` is the
/// sole module in `tb_axum` that names `tb_sqlx`, and re-exports the types the
/// composition root and the test suites need (the `DbPool`) so they funnel
/// through `dev::` rather than naming `tb_sqlx` directly.
pub use tb_sqlx::DbPool;

/// The `?admin=1` query: the dev session's admin flag (default non-admin).
/// The value is a string so the query accepts `1`/`0` (the form the docs use)
/// as well as `true`/`false` — `serde_urlencoded`'s `bool` deserializer only
/// accepts the latter, so a `bool` field would 400 on `?admin=1`.
#[derive(serde::Deserialize)]
struct DevQuery {
    #[serde(default)]
    admin: Option<String>,
}

impl DevQuery {
    /// The admin flag: `true` for `?admin=1` (or `?admin=true`), else `false`.
    fn admin_flag(&self) -> bool {
        matches!(self.admin.as_deref(), Some("1") | Some("true"))
    }
}

/// The dev-login router (feature-gated): mounted at `/dev` by the
/// composition root on a fully-offline instance. The `DbPool` is captured in
/// the handler's closure (the route is stateless — it needs no `AppState`).
pub(crate) fn router(db_pool: tb_sqlx::DbPool) -> Router {
    Router::new().route(
        "/login",
        get(
            async move |Query(q): Query<DevQuery>,
                        session: Session|
                        -> Result<Redirect, AppError> {
                dev_login(db_pool, q.admin_flag(), session).await
            },
        ),
    )
}

/// Test support: build the production router plus the dev-login route over the
/// given service API, provider service, and `DbPool`, with a `MemoryStore`
/// session layer applied. The integration suite (`tests/dev_login.rs`) uses it
/// to drive the offline contract against a real scratch database.
#[doc(hidden)]
pub fn dev_test_router(
    api: std::sync::Arc<dyn tb_exec::ServiceApi>,
    provider: std::sync::Arc<dyn tb_provider::ProviderService>,
    db_pool: tb_sqlx::DbPool,
) -> Router {
    let session_layer =
        tower_sessions::SessionManagerLayer::new(tower_sessions::MemoryStore::default());
    crate::routes(
        crate::AppState::new(api, provider, std::time::Duration::from_millis(100)),
        None,
    )
    .nest("/dev", router(db_pool))
    .layer(session_layer)
}

/// `GET /dev/login`: the dev-login body.
async fn dev_login(
    db_pool: tb_sqlx::DbPool,
    admin: bool,
    session: Session,
) -> Result<Redirect, AppError> {
    // Refuse at request time when a provider is enabled: the dev login never
    // coexists with a real (or dummy-credential) provider.
    if !tb_provider::enabled_providers().is_empty() {
        return Err(AppError::TbError(tb_domain::Error::NotFound(
            "dev login is unavailable on an instance with enabled providers".into(),
        )));
    }
    // Ensure the dev user (id 1) exists: seed the canonical fixture into the
    // domain store if the user has no data, and insert a strava_users row so
    // provider_of/user_provider resolves (a user with no provider row is
    // NotFound → GET /api/user 401s).
    seed_dev_user(&db_pool).await?;
    // Mint a session through the app's own path and redirect home.
    RequestSession::create_from_token(UserId::from(1), admin, session).await?;
    Ok(Redirect::to("/"))
}

/// Ensure the dev user (id 1) and its data exist: seed the canonical fixture
/// (`SNAPSHOT_JSON`) into the domain store if the user has no data, and insert
/// a `strava_users` row for the dev user (idempotent — a re-hit re-seeds only
/// when the user has no data and re-inserts the row only when it is absent).
async fn seed_dev_user(db_pool: &tb_sqlx::DbPool) -> TbResult<()> {
    let mut store = db_pool.begin().await?;

    // The dev user has no data iff user 1 is absent.
    let has_user: bool = sqlx::query_scalar("SELECT count(*) > 0 FROM users WHERE id = $1")
        .bind(1i32)
        .fetch_one(&mut **store)
        .await
        .map_err(|e| tb_domain::Error::DatabaseFailure(e.into()))?;

    if !has_user {
        let snap: tb_sqlx::StoreSnapshot = serde_json::from_str(tb_sqlx::SNAPSHOT_JSON)
            .map_err(|e| tb_domain::Error::AnyFailure(anyhow::anyhow!("bad fixture: {e}")))?;
        tb_sqlx::load_snapshot(&mut store, &snap).await?;
    }

    // Insert a strava_users row for the dev user so provider_of resolves. The
    // id is the (opaque) provider id; tendabike_id is the domain user id.
    sqlx::query(
        "INSERT INTO strava_users (id, tendabike_id, refresh_token)
         VALUES ($1, $2, NULL)
         ON CONFLICT (id) DO NOTHING",
    )
    .bind(1i64)
    .bind(1i32)
    .execute(&mut **store)
    .await
    .map_err(|e| tb_domain::Error::DatabaseFailure(e.into()))?;

    store.commit().await?;
    Ok(())
}
