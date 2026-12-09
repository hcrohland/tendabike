//! The provider routes (spec #1131, ADR-0022, ADR-0016): the
//! provider-facing HTTP surface as one router mounted at `/api` — the
//! provider availability list (`GET /api/providers`) and the rider's
//! onboarding direct ops at first run: the gear import, the sync
//! trigger, the postponement, and the status read.
//!
//! These are provider ops, not domain routes: each mutation forwards to the
//! provider service, which derives the user's provider in-transaction (the
//! domain stores no onboarding state, ADR-0022). The onboarding URLs are
//! provider-neutral (spec #977): mounted once at `/api/onboarding/…`, never
//! under a provider prefix. The per-provider OAuth handshake routes live in
//! their own modules (`strava`, `icu`).

use axum::{
    Json, Router,
    extract::{Query, State},
    http::StatusCode,
    routing::{get, post},
};

use crate::{
    ApiResult, RequestSession, appstate::AppState, domain::user::InitialSyncQuery, error::AppError,
};
use tb_domain::Session;

/// `GET /api/providers`: the enabled providers, in the
/// `Provider` enum's definition order, as wire values (`["strava"]`).
/// Unauthenticated: the response carries no user data — it is the
/// instance's provider configuration (ADR-0016). The connect screen (the
/// anonymous landing page) offers only the providers it lists, and renders
/// the failure page when the list is empty.
async fn list(State(state): State<AppState>) -> Json<Vec<String>> {
    let providers = state.provider.enabled_providers();
    Json(
        providers
            .iter()
            .map(|p| p.wire_value().to_string())
            .collect(),
    )
}

/// `POST /api/onboarding/gear` (spec #829, the first step): import the
/// user's gear from the provider. No activity sync is queued — the user
/// decides on that next (the second step, [`trigger_initial_sync`]). The
/// route is provider-neutral (spec #977): the provider-layer op derives the
/// user's provider in-transaction, and the created parts ride the op's
/// `Summary` frame through the delivery machinery — the route answers `204`
/// (spec #1131); the dialog's chips derive from the parts state, not from a
/// response body.
async fn trigger_gear_import(
    user: RequestSession,
    State(state): State<AppState>,
) -> Result<StatusCode, AppError> {
    state.provider.onboard_gear(Box::new(user)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /api/onboarding/sync` (spec #829, the second step): queue the
/// activity sync. No gear import — that was the first step
/// ([`trigger_gear_import`]). The route is provider-neutral (spec #977):
/// the provider-layer op guards (the initial sync not yet completed),
/// transitions the status, and queues the sync in one transaction (spec
/// #1131). Answers `204` — the client's state updates from the frame and
/// its own status read.
async fn trigger_initial_sync(
    user: RequestSession,
    State(state): State<AppState>,
    Query(query): Query<InitialSyncQuery>,
) -> Result<StatusCode, AppError> {
    state
        .provider
        .onboard_sync(Box::new(user), query.time)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /api/onboarding/postpone` (spec #974): postpone the initial
/// activity sync. Provider-agnostic (spec #977) — mounted once at the
/// provider-neutral path; the provider-layer op shares the uniform preamble
/// (the in-transaction provider resolve plus the freeze gate — spec #1131's
/// amendment), then guards and transitions. Answers `204`.
async fn postpone_initial_sync(
    user: RequestSession,
    State(state): State<AppState>,
) -> Result<StatusCode, AppError> {
    state.provider.onboard_postpone(Box::new(user)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /api/onboarding/status` (spec #1131): the rider's onboarding
/// status — the client's gating source (the dialog and the header read it
/// from here, not from the user record). The bare serialized status
/// (`"pending"` | `"initial_sync_postponed"` | `"completed"`). One
/// transaction through the provider service (the `user_provider`
/// precedent); the route extracts the rider's id from the session.
async fn onboarding_status(
    user: RequestSession,
    State(state): State<AppState>,
) -> ApiResult<tb_provider::OnboardingStatus> {
    let status = state.provider.onboarding_status(user.user_id()).await?;
    Ok(Json(status))
}

/// The provider router: every provider route in one place — the
/// availability list at `/providers` and the onboarding direct ops at
/// `/onboarding/…` — mounted by `lib.rs` at `/api`.
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .nest("/providers", Router::new().route("/", get(list)))
        .nest(
            "/onboarding",
            Router::new()
                .route("/gear", post(trigger_gear_import))
                .route("/sync", post(trigger_initial_sync))
                .route("/postpone", post(postpone_initial_sync))
                .route("/status", get(onboarding_status)),
        )
}
