//! The unified lane's suite (ADR-0014): the lane selection — the
//! [`provider_of`](crate::provider_of) lookup plus the typed switch that
//! delegates the user's `probe`/`process` to the right per-provider lane.
//!
//! The icu selection is the regression the executor-seam suite pinned end
//! to end (spec #1029, user story 13): an icu user's queued event must be
//! read from the **icu** queue — a single-Strava-lane registry would probe
//! the Strava store, find no row, and report [`Probe::UserGone`], exiting
//! the executor cleanly with the event never processed.

use crate::facade::{Error, Summary, TbResult, UserId};
use crate::icu::test_support::{activity_json, icu_user};
use crate::icu::{IcuEvent, IcuId, IcuObjectType};
use crate::test_support::{MockEntityFacade, begin_test, init_test_config_once, queue, requests};
use crate::{Lane, Probe, ProviderLane, UnifiedEvent, UnifiedLane};

use super::super::providerops::providerops_tests::OpsStore;

// The [`UnifiedLane`] `ProviderLane` impl bounds the facade on `Clone` (the
// lane is `Clone`, and its per-provider lanes carry the facade); the
// `#[automock]` doesn't derive it, so the suite's facade type gets the impl
// here — the same "fresh mock" `Clone` idiom the executor's suite uses for
// its lane and facade doubles. The lane selection never reaches the facade
// (the probe reads the queue), so an unscripted call is a test bug.
impl Clone for MockEntityFacade<OpsStore> {
    fn clone(&self) -> Self {
        Self::new()
    }
}

/// The icu user's probe reads the **icu** queue (the user's real provider),
/// not the Strava queue: the lane resolves icu (no Strava row, an icu row)
/// and delegates to the icu lane, whose queue read returns the user's
/// queued event. The Strava store is consulted only by the `provider_of`
/// lookup (`.times(1)` — a second call would mean the Strava lane ran).
#[tokio::test]
async fn probe_reads_the_icu_users_own_queue() -> TbResult<()> {
    let mut store = OpsStore::default();
    // The `provider_of` lookup: no Strava row, an icu row → icu.
    store
        .strava
        .expect_user_get_by_tbid()
        .times(1)
        .returning(|_| Err(Error::NotFound("no strava user".into())));
    let icu = icu_user(UserId::from(9), "a1", true);
    let icu_read = icu.clone();
    // The lookup and the icu lane's probe user read resolve the same row.
    store
        .icu
        .expect_user_get_by_tbid()
        .times(2)
        .returning(move |_| Ok(icu_read.clone()));
    // The queue read: the rate-limit gate passes, and the queued event
    // comes back (the dedup's later-read returns it as the latest per key).
    store.icu.expect_limited_until().returning(|| None);
    let event = IcuEvent {
        id: Some(1),
        icu_athlete_id: IcuId::from("a1"),
        activity_id: "act-1".to_string(),
        event_time: 100,
        object_type: IcuObjectType::Activity,
        event_type: "ACTIVITY_UPLOADED".to_string(),
        oldest: None,
    };
    let queued = event.clone();
    store
        .icu
        .expect_event_get_next()
        .returning(move |_owner| Ok(Some(queued.clone())));
    let latest = event.clone();
    store
        .icu
        .expect_event_get_later()
        .returning(move |_key, _owner| Ok(vec![latest.clone()]));

    let facade = MockEntityFacade::<OpsStore>::new();
    let lane = UnifiedLane::new(Lane::new(facade.clone()), Lane::new(facade));

    let probe = lane.probe(UserId::from(9), &mut store).await;

    assert_eq!(
        probe,
        Probe::Event(UnifiedEvent::Icu(event)),
        "the icu user's probe reads the icu queue, not the Strava queue"
    );
    Ok(())
}

/// The icu user's queued event, driven end to end through the lane: the
/// probe reads the **icu** queue, and the process run drives the icu
/// driver — the driver's activity fetch runs over the canned HTTP, the
/// imported activity rides the reply, and the queue row is consumed
/// (deleted once, after the import).
#[tokio::test]
async fn the_icu_users_queued_event_is_driven_end_to_end() -> TbResult<()> {
    init_test_config_once();
    begin_test();
    let mut store = OpsStore::default();
    // The `provider_of` lookup (the probe's and the process's): no Strava
    // row, an icu row → icu. The Strava store is consulted by the lookup
    // only — two calls, one per `provider_of`; a Strava-lane read would be
    // a third (unscripted).
    store
        .strava
        .expect_user_get_by_tbid()
        .times(2)
        .returning(|_| Err(Error::NotFound("no strava user".into())));
    let icu = icu_user(UserId::from(9), "a1", true);
    let icu_read = icu.clone();
    // The lookup, the probe's user read, the process's athlete-id read, and
    // the HTTP token read resolve the same row.
    store
        .icu
        .expect_user_get_by_tbid()
        .times(..)
        .returning(move |_| Ok(icu_read.clone()));
    // The queue reads (the probe's and the driver's double read): the
    // rate-limit gate passes, and the one queued ACTIVITY event comes back
    // (the dedup's later-read returns it as the latest per key).
    store.icu.expect_limited_until().returning(|| None);
    let event = IcuEvent {
        id: Some(1),
        icu_athlete_id: IcuId::from("a1"),
        activity_id: "act-1".to_string(),
        event_time: 100,
        object_type: IcuObjectType::Activity,
        event_type: "ACTIVITY_UPLOADED".to_string(),
        oldest: None,
    };
    let queued = event.clone();
    store
        .icu
        .expect_event_get_next()
        .returning(move |_owner| Ok(Some(queued.clone())));
    let latest = event.clone();
    store
        .icu
        .expect_event_get_later()
        .returning(move |_key, _owner| Ok(vec![latest.clone()]));
    // The queue row is consumed: deleted once, after the import.
    store
        .icu
        .expect_event_delete()
        .times(1)
        .returning(|_id| Ok(()));
    // The driver's activity fetch over the canned HTTP.
    queue("/activity/act-1", &activity_json("act-1", "Ride", None));
    // The domain work: the activity upsert, its `Summary` the reply.
    let mut facade = MockEntityFacade::<OpsStore>::new();
    facade
        .expect_upsert_activity()
        .times(1)
        .returning(|act, _user, _store| {
            let mut summary = Summary::default();
            summary.activities.upsert(act);
            Ok(summary)
        });

    let lane = UnifiedLane::new(Lane::new(facade.clone()), Lane::new(facade));

    // The probe: the icu user's queued event, read from the icu queue.
    let probe = lane.probe(UserId::from(9), &mut store).await;
    assert_eq!(
        probe,
        Probe::Event(UnifiedEvent::Icu(event)),
        "the icu user's probe reads the icu queue"
    );

    // The process: the event reaches the icu driver — its activity fetch
    // ran, and the imported activity rides the reply.
    let summary = lane
        .process(UserId::from(9), &mut store)
        .await
        .expect("the icu driver's process ran");
    assert_eq!(
        summary.activities.len(),
        1,
        "the imported activity rides the reply"
    );
    assert_eq!(
        requests(),
        vec!["/activity/act-1".to_string()],
        "the icu driver's activity fetch ran"
    );
    Ok(())
}
