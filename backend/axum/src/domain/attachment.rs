//! This module contains the implementation of the attachment API endpoints.
//!
//! The attachment API allows users to attach and detach parts to other parts.
//! The API endpoints are `/attach` and `/detach`.
//!
//! The module defines two async functions `attach_rt` and `detach_rt` that handle the requests to the API endpoints.
//! The `router` function creates a new router and maps the API endpoints to their respective functions.

use axum::{Json, Router, extract::State, routing::post};
use http::StatusCode;
use log::debug;
use serde::Deserialize;
use time::OffsetDateTime;

use crate::{RequestSession, appstate::AppState, error::AppError};
use tb_domain::{ApiWrite, PartId, Position};

/// Description of an Attach request

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
pub(crate) struct Event {
    /// the part which should be change
    part_id: PartId,
    /// when it the change happens
    #[serde(with = "time::serde::rfc3339")]
    time: OffsetDateTime,
    /// The gear the part is or will be attached to
    gear: PartId,
    /// the slot on that gear (the client resolves it: one of the part type's
    /// declared slots, always present)
    position: Position,
    /// if true, the the whole assembly will be detached
    all: bool,
}

/// route for attach API
async fn attach_rt(
    user: RequestSession,
    State(state): State<AppState>,
    Json(event): Json<Event>,
) -> Result<StatusCode, AppError> {
    debug!("attach {event:?}");
    let Event {
        part_id,
        time,
        gear,
        position,
        all,
    } = event;
    state
        .domain
        .write(
            Box::new(user),
            ApiWrite::AttachmentAttach {
                part: part_id,
                time,
                gear,
                position,
                all,
            },
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The detach request: minimal, no gear and no slot (the detach addresses
/// the part's own row by part + time).
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
struct Detach {
    part_id: PartId,
    #[serde(with = "time::serde::rfc3339")]
    time: OffsetDateTime,
    all: bool,
}

/// route for detach API
async fn detach_rt(
    user: RequestSession,
    State(state): State<AppState>,
    Json(event): Json<Detach>,
) -> Result<StatusCode, AppError> {
    debug!("detach {event:?}");
    let Detach { part_id, time, all } = event;
    state
        .domain
        .write(
            Box::new(user),
            ApiWrite::AttachmentDetach {
                part: part_id,
                time,
                all,
            },
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
struct Dispose {
    part_id: PartId,
    #[serde(with = "time::serde::rfc3339")]
    time: OffsetDateTime,
    all: bool,
}

async fn dispose_rt(
    user: RequestSession,
    State(state): State<AppState>,
    Json(event): Json<Dispose>,
) -> Result<StatusCode, AppError> {
    debug!("{event:?}");
    let Dispose {
        part_id: part,
        time,
        all,
    } = event;
    state
        .domain
        .write(
            Box::new(user),
            ApiWrite::AttachmentDispose { part, time, all },
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn recover_rt(
    user: RequestSession,
    State(state): State<AppState>,
    Json(event): Json<Dispose>,
) -> Result<StatusCode, AppError> {
    debug!("Recover {event:?}");
    let Dispose {
        part_id: part, all, ..
    } = event;
    state
        .domain
        .write(Box::new(user), ApiWrite::AttachmentRecover { part, all })
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/attach", post(attach_rt))
        .route("/detach", post(detach_rt))
        .route("/dispose", post(dispose_rt))
        .route("/recover", post(recover_rt))
}
