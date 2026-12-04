//! The dev-login route: a compile-gated (`dev` feature) login for the dev
//! instance, which runs offline unconditionally (the `dev` feature blanks
//! the provider credentials at startup — see ADR-0016's dev-builds note).
//! It turns the offline instance into an authenticated one in a single hit:
//! it mints a session for the dev user (id 1) through the app's own
//! `RequestSession` path and redirects home. The dev user's data — the
//! canonical fixture and the `strava_users` row that makes the provider
//! resolve — is loaded by the `db-populate` prep step (`tb_sqlx`), not by
//! this route: an unpopulated database is a `409` that names the command.
//! The route is absent from any production binary.
//!
//! The dev user is identified by a row in the existing `strava_users` table
//! (no `Provider::Dev` variant — the activity ids are `dev:`-prefixed, which
//! is opaque domain data).

use axum::{
    Router,
    extract::{Query, State},
    response::Redirect,
    routing::get,
};
use tb_domain::{Error, UserId};
use tower_sessions::Session;

use crate::{AppState, RequestSession, error::AppError};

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
/// composition root (the dev build runs offline unconditionally). The route
/// is stateless beyond the shared `AppState` (the `ProviderService` seam is
/// how it checks the dev user's provider — the legal `axum → exec` edge).
pub(crate) fn router() -> Router<AppState> {
    Router::new().route(
        "/login",
        get(
            async |State(state): State<AppState>,
                   Query(q): Query<DevQuery>,
                   session: Session|
                   -> Result<Redirect, AppError> {
                dev_login(&state, q.admin_flag(), session).await
            },
        ),
    )
}

/// Test support: build the production router plus the dev-login route over
/// the given service API and provider service, with a `MemoryStore` session
/// layer applied. The integration suites (`tests/dev_login.rs` and
/// `tests/dev_login_configured.rs`) use it to drive the dev-login contract
/// against a real scratch database.
#[doc(hidden)]
pub fn dev_test_router(
    api: std::sync::Arc<dyn tb_exec::ServiceApi>,
    provider: std::sync::Arc<dyn tb_provider::ProviderService>,
) -> Router {
    let session_layer =
        tower_sessions::SessionManagerLayer::new(tower_sessions::MemoryStore::default());
    crate::routes(
        crate::AppState::new(api, provider, std::time::Duration::from_millis(100)),
        None,
    )
    .layer(session_layer)
}

/// `GET /dev/login`: the dev-login body.
async fn dev_login(state: &AppState, admin: bool, session: Session) -> Result<Redirect, AppError> {
    // The dev user (id 1) must exist with a resolvable provider: the
    // `db-populate` prep step loads the canonical fixture, which carries the
    // dev user's `strava_users` row. An unpopulated database (no row →
    // `NotFound`) is a 409 that names the fix.
    match state.provider.user_provider(UserId::from(1)).await {
        Ok(_) => {}
        Err(Error::NotFound(_)) => {
            return Err(AppError::TbError(Error::Conflict(
                "the dev database is not populated; run \
                 `cargo run -p tb_sqlx --bin db-populate` (with DATABASE_URL set) \
                 and retry"
                    .into(),
            )));
        }
        Err(e) => return Err(e.into()),
    }
    // Mint a session through the app's own path and redirect home.
    RequestSession::create_from_token(UserId::from(1), admin, session).await?;
    Ok(Redirect::to("/"))
}
