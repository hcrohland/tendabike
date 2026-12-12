/// This module contains the web interface for managing activities.
///
/// Activities are a central concept in the Tendabike application. They represent
/// a user's cycling activity, and can be created, read, updated, and deleted
/// through the web interface provided by this module.
///
/// The module also provides endpoints for managing activity parts, such as
/// setting a default part and rescanning all parts.
///
/// The update lane is the unified vec-based one: `PUT /api/activ` takes a vec
/// of full activity objects — a single-ride edit is a one-item vec, a value
/// import commit is the N matched activities the rider resolved in the browser
/// — and the domain replaces each one in a single transaction.
use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{delete, get, post, put},
};

use http::StatusCode;

use crate::{
    AxumAdmin, RequestSession,
    appstate::AppState,
    domain::result_mismatch,
    error::{ApiResult, AppError},
};
use tb_domain::{Activity, ActivityId, ApiRead, ApiWrite, PartId, ReadOutcome};

async fn def_part_api(
    user: RequestSession,
    State(state): State<AppState>,
    Json(gear_id): Json<PartId>,
) -> Result<StatusCode, AppError> {
    state
        .domain
        .write(
            Box::new(user),
            ApiWrite::ActivityDefaultGear { gear: gear_id },
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn rescan(admin: AxumAdmin, State(state): State<AppState>) -> Result<StatusCode, AppError> {
    // The rescan is all-users maintenance that bypasses the executors (the
    // spec §3/§6.4 carve-out): the domain service's direct op runs the one
    // transaction (`Activity::rescan_all`), then stops every live executor
    // — open streams end, and each client's native reconnect + catch-up
    // snapshot re-hydrates it. Provider-neutral (ADR-0014): a domain op, not
    // a provider concept. The admin's acting session rides along.
    state.domain.rescan(Box::new(admin.session())).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// web interface to read an activity
async fn act_get(
    user: RequestSession,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Activity> {
    match state
        .domain
        .read(Box::new(user), ApiRead::Activity(ActivityId::from(id)))
        .await?
    {
        ReadOutcome::Activity(activity) => Ok(Json(activity)),
        _ => Err(result_mismatch("activity", "activity")),
    }
}

/// web interface to update activities — the unified vec-based update lane:
/// a single-ride edit is a one-item vec, an import commit the N matched
/// activities. The ids ride inside each item, so there is no path id and no
/// id-match check. The write rides the user's executor (like every write) and
/// answers `204` with no body: the updated activities reach the client as the
/// executor's `Summary` frame, the standard write contract. An activity that
/// is unknown or not the caller's fails the whole write with a `400` naming
/// the offending rows.
async fn act_put(
    user: RequestSession,
    State(state): State<AppState>,
    Json(activities): Json<Vec<Activity>>,
) -> Result<StatusCode, AppError> {
    state
        .domain
        .write(Box::new(user), ApiWrite::ActivityUpdate { activities })
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// web interface to delete an activity
async fn act_delete(
    Path(id): Path<String>,
    user: RequestSession,
    State(state): State<AppState>,
) -> Result<StatusCode, AppError> {
    state
        .domain
        .write(
            Box::new(user),
            ApiWrite::ActivityDelete {
                id: ActivityId::from(id),
            },
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/", put(act_put))
        .route("/{id}", delete(act_delete).get(act_get))
        .route("/rescan", get(rescan))
        .route("/defaultgear", post(def_part_api))
}
