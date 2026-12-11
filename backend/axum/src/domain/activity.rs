/// This module contains the web interface for managing activities.
///
/// Activities are a central concept in the Tendabike application. They represent
/// a user's cycling activity, and can be created, read, updated, and deleted
/// through the web interface provided by this module.
///
/// The module also provides endpoints for managing activity parts, such as
/// setting a default part and rescanning all parts.
///
/// Finally, the module provides the value-import endpoint: the rider's CSV
/// export is parsed, mapped and matched in the browser, and the commit posts
/// the resolved rows for the domain to apply onto the matched activities.
use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{delete, get, post},
};

use http::StatusCode;
use serde::Deserialize;

use crate::{
    AxumAdmin, RequestSession,
    appstate::AppState,
    domain::result_mismatch,
    error::{ApiResult, AppError},
};
use tb_domain::{Activity, ActivityId, ApiRead, ApiWrite, ImportRow, PartId, ReadOutcome};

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

/// web interface to change an activity
async fn act_put(
    Path(id): Path<String>,
    user: RequestSession,
    State(state): State<AppState>,
    Json(activity): Json<Activity>,
) -> Result<StatusCode, AppError> {
    if ActivityId::from(id) != activity.id {
        Err(tb_domain::Error::BadRequest(
            "ActivityId does not match activity".to_string(),
        ))?
    }
    state
        .domain
        .write(Box::new(user), ApiWrite::ActivityUpdate { activity })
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

/// The parsed body of `POST /api/activ/import`: the rows the client resolved
/// (the spec #1164 `ImportCommit` — each row's activity id and the values to
/// commit onto it).
#[derive(Deserialize)]
struct ImportCommit {
    rows: Vec<ImportRow>,
}

/// `POST /api/activ/import` — commit the rows of a value import. The write
/// rides the user's executor (like every write) and answers `204` with no
/// body: the updated activities reach the client as the executor's `Summary`
/// frame, the standard write contract. A row whose activity is not the
/// caller's fails the whole commit with a `400` naming the offending rows.
async fn import_values(
    user: RequestSession,
    State(state): State<AppState>,
    Json(commit): Json<ImportCommit>,
) -> Result<StatusCode, AppError> {
    state
        .domain
        .write(
            Box::new(user),
            ApiWrite::ActivityImport { rows: commit.rows },
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/import", post(import_values))
        .route("/{id}", delete(act_delete).get(act_get).put(act_put))
        .route("/rescan", get(rescan))
        .route("/defaultgear", post(def_part_api))
}
