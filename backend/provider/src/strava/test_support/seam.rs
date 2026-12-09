//! The Strava HTTP test seam: Strava's provider-specific canned data on top
//! of the kit's canned-response wiring (spec #838) — the `TokenCache` seeder,
//! the deauthorization recorder, the `CANNED_STRAVA` global, and the test
//! fixtures.
//!
//! Available in both build modes:
//! - `test-support` feature: the `tb_exec`/`tb_sqlx` seam suites map canned
//!   responses for the URIs the real loop asks for.
//! - `#[cfg(test)]`: the in-memory Strava-logic tests queue per-thread canned
//!   responses (through the kit's shared thread-local map) and record the
//!   deauthorizations they assert on.
//!
//! The shared canned-response wiring (the thread-local map and the
//! `begin_test` / `queue` / `pop_test_canned` / `requests` accessors) lives
//! in the kit's [`crate::test_support`]; this seam owns only Strava's
//! provider-specific extras.

use std::cell::RefCell;
use std::collections::HashMap;

use oauth2::RefreshToken;
use time::OffsetDateTime;

use crate::facade::{MockSession, UsageId, User, mock_session, mock_session_admin};

use super::super::{ActTypeId, Activity, Part, PartId, PartTypeId, StravaId, StravaUser, UserId};
use crate::facade::ActivityId;
use crate::test_support as kit;

// The recorded `deauthorize()` calls — Strava's extra, kept in its own
// thread-local (the kit's `CannedState` carries no provider-specific fields).
thread_local! {
    static DEAUTHORIZES: RefCell<Vec<StravaId>> = const { RefCell::new(Vec::new()) };
}

/// Begin a test's thread-local scope: marks the thread in test mode (through
/// the kit's shared map) and clears the deauthorization records a previous
/// test left on this thread (per-test isolation — each test runs on its own
/// thread).
///
/// The process-wide `TokenCache` is *not* cleared here: the in-memory tests
/// run in parallel threads and all seed the same warm token (via
/// [`seed_token_cache`]), so a per-test clear would let one test's clear race
/// another test's `get_token` (a cache miss would force a real refresh).
pub fn begin_test() {
    kit::begin_test();
    DEAUTHORIZES.with(|d| *d.borrow_mut() = Vec::new());
}

/// Seed the `TokenCache` with a warm token for `user_id` (test-only): prevents
/// the `get_token` free function from forcing a (network) refresh on the first
/// request.
pub fn seed_token_cache(user_id: UserId, strava_id: StravaId, access_token: &str) {
    super::super::session::TOKEN_CACHE.put(
        user_id,
        crate::token::TokenState::warm(strava_id, access_token),
    );
}

/// Record a deauthorization in the thread-local map (the free function's
/// offline seam).
pub fn record_deauthorize(strava: StravaId) {
    DEAUTHORIZES.with(|d| d.borrow_mut().push(strava));
}

/// The recorded `deauthorize()` calls.
pub fn deauthorizes() -> Vec<StravaId> {
    DEAUTHORIZES.with(|d| d.borrow().clone())
}

/// A [`MockSession`] for `user` with a warm token seeded for `strava`
/// (test-only, no refresh): the thin free functions' `request_json`/
/// `deauthorize` replay the thread-local canned responses and record the
/// requested URIs / deauthorizations the tests assert on (the `queue`/
/// `requests`/`deauthorizes` free functions below).
pub fn strava_session(user: UserId, strava: StravaId) -> MockSession {
    begin_test();
    seed_token_cache(user, strava, "test-access-token");
    mock_session(user)
}

/// An admin [`MockSession`] for `user` with a warm token seeded for `strava`
/// (the admin-verification tests): like [`strava_session`], with `is_admin()`
/// returning `true`.
pub fn strava_admin_session(user: UserId, strava: StravaId) -> MockSession {
    begin_test();
    seed_token_cache(user, strava, "test-access-token");
    mock_session_admin(user)
}

/// The standard test triple: a fresh [`MockStore<StravaSpec>`], a
/// [`MockEntityFacade`] (with `C` = [`MockStore<StravaSpec>`]), and a
/// [`strava_session`] for user 1 / Strava ID 42.
#[cfg(test)]
pub fn setup() -> (
    crate::test_support::MockStore<super::super::StravaSpec>,
    crate::MockEntityFacade<crate::test_support::MockStore<super::super::StravaSpec>>,
    MockSession,
) {
    let mut store = crate::test_support::MockStore::<super::super::StravaSpec>::new();
    store.expect_limited_until().returning(|| None);
    let facade =
        crate::MockEntityFacade::<crate::test_support::MockStore<super::super::StravaSpec>>::new();
    let session = strava_session(UserId::from(1), 42.into());
    (store, facade, session)
}

/// Builds a [`StravaUser`] for tests.
pub fn strava_user(tbid: UserId, stravaid: i64, enabled: bool) -> StravaUser {
    StravaUser {
        id: stravaid.into(),
        tendabike_id: tbid,
        refresh_token: enabled.then(|| RefreshToken::new("test-token".to_string())),
    }
}

/// A canned [`Part`] for tests.
pub fn part(id: PartId, owner: UserId, what: PartTypeId, source: Option<String>) -> Part {
    let now = OffsetDateTime::UNIX_EPOCH;
    Part {
        id,
        owner,
        what,
        name: "Test Part".to_string(),
        vendor: "Test Vendor".to_string(),
        model: "Test Model".to_string(),
        purchase: now,
        last_used: now,
        disposed_at: None,
        usage: UsageId::default(),
        source,
        shop: None,
    }
}

/// A canned [`Activity`] with the given id and owner.
pub fn activity(id: ActivityId, user: UserId) -> Activity {
    Activity {
        id,
        user_id: user,
        what: ActTypeId::from(1),
        name: "Test Ride".to_string(),
        start: OffsetDateTime::UNIX_EPOCH,
        duration: 3600,
        time: None,
        distance: Some(25000),
        climb: Some(300),
        descend: None,
        energy: None,
        gear: None,
        device_name: None,
        external_id: None,
    }
}

/// A canned [`User`] with the given id.
pub fn user(id: UserId) -> User {
    User {
        id,
        name: "Test User".to_string(),
        firstname: "Test".to_string(),
        avatar: None,
        is_admin: false,
    }
}

/// Minimal Strava activity JSON with the given id, type, and gear id.
pub fn activity_json(id: i64, typ: &str, gear: Option<&str>) -> String {
    let gear = match gear {
        Some(g) => format!("\"{g}\""),
        None => "null".to_string(),
    };
    format!(
        r#"{{"id":{id},"type":"{typ}","name":"Test Ride","start_date":"2026-01-02T10:00:00Z","utc_offset":0,"elapsed_time":3600,"moving_time":3300,"distance":25000.0,"total_elevation_gain":300.0,"kilojoules":4000.0,"gear_id":{gear},"device_name":"Test Device","external_id":null}}"#
    )
}

/// Minimal Strava gear JSON with the given id; `frame_type` None means shoes.
pub fn gear_json(id: &str, frame_type: Option<i32>) -> String {
    let ft = frame_type
        .map(|t| t.to_string())
        .unwrap_or_else(|| "null".into());
    format!(
        r#"{{"id":"{id}","name":"Test Bike","brand_name":"Test Brand","model_name":"Test Model","frame_type":{ft}}}"#
    )
}

// ─── Canned Strava responses (feature `test-support`) ──────────────────────
//
// The seam suite runs the real loop, whose session is a plain `Session`, so
// the suite maps canned responses for the URIs the loop asks for — an empty
// activity list makes the sync's activities fetch succeed offline (no new
// activities: the loop's processing consumes the event and commits).
// `request_json` consults [`global_canned_response`] before reaching the
// Strava API.

/// The canned Strava responses, keyed by URI (see the section docs).
pub static CANNED_STRAVA: std::sync::LazyLock<std::sync::Mutex<HashMap<String, String>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(HashMap::new()));

/// Maps a canned response for `uri` (test-only, see [`CANNED_STRAVA`]).
pub fn canned_strava(uri: &str, json: &str) {
    CANNED_STRAVA
        .lock()
        .expect("the canned Strava responses are not poisoned")
        .insert(uri.to_string(), json.to_string());
}

/// Clears the process-wide canned-response map (test-only): the per-test
/// reset a seam suite calls under its lock, so a script one test registers
/// never reaches the next (issue #1136 — a leaked script masked a production
/// regression for three weeks). The suite's tests serialize on one lock, so
/// no other test is mid-request while the clear runs.
pub fn clear_canned_strava() {
    CANNED_STRAVA
        .lock()
        .expect("the canned Strava responses are not poisoned")
        .clear();
}

/// The process-wide canned response for `uri`, if one is mapped (test-only,
/// the seam-suite's global seam — distinct from the thread-local
/// [`pop_test_canned`]).
pub fn global_canned_response(uri: &str) -> Option<String> {
    CANNED_STRAVA
        .lock()
        .expect("the canned Strava responses are not poisoned")
        .get(uri)
        .cloned()
}
