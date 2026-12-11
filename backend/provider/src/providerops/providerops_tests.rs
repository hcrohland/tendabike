//! The providerops suite (ADR-0014): the direct ops — the dispatch bodies
//! (the `match provider` routing and the driver delegation, private methods
//! of `ProviderOpsImpl`) and the ops forwarding to other modules' functions
//! (`provider_of`, the onboarding ops) — against the store mocks.
//!
//! The ops are bounded on the single
//! [`Store`](crate::store::Store) interface over each provider's marker
//! (`Store<StravaSpec> + Store<IcuSpec>`), so the suite's store double
//! composes the two providers' [`MockStore`](crate::test_support::MockStore)
//! doubles — delegating field by field. Domain work goes through the
//! entity-op facade (a [`MockEntityFacade`]); the arms' work runs for real
//! against the canned store outcomes. The login's token exchange is the one
//! piece that needs the live provider API, so the login tests cover the
//! arms' scope check (which precedes it).

use std::sync::{Arc, Mutex};

use crate::Provider;
use crate::facade::{
    Error, PartId, PartTypeId, Stat, TbResult, User, UserId, mock_session, mock_session_admin,
};
use crate::icu::test_support::{gear_json, icu_user, part};
use crate::icu::{IcuEvent, IcuId, IcuObjectType, IcuSpec, IcuUser};
use crate::onboarding::OnboardingStatus;
use crate::store::Store;
use crate::strava::event::{Event, ObjectType};
use crate::strava::test_support::{deauthorizes, seed_token_cache, strava_user};
use crate::strava::{StravaId, StravaSpec, StravaUser};
use crate::test_support::{
    MockEntityFacade, MockStore, begin_test, icu_webhook_secret, init_test_config_once, queue,
    requests,
};
use crate::{onboard_gear, onboard_postpone, onboard_sync, onboarding_status};

use super::{ProviderOps, ProviderOpsImpl};

// ─── The composite store double ─────────────────────────────────────────────
//
// The ops' `Store<StravaSpec> + Store<IcuSpec>` bound: the two
// providers' store doubles, delegated field by field. The mocks carry the
// canned outcomes the tests assert on.

/// The providerops suite's store double (shared with the unified lane
/// suite), [`MockStore<StravaSpec>`] plus
/// [`MockStore<IcuSpec>`], delegated field by field — the
/// `Store<StravaSpec> + Store<IcuSpec>` bound the dispatch bodies carry
/// (the [`ProviderStore`](crate::ProviderStore) supertrait's blanket impl
/// makes it that bound). The single [`MockStore`](crate::test_support::MockStore)
/// double stands in for the per-provider data-store mocks (spec #1029, ticket
/// #1034).
///
/// The per-driver onboarding status seam (spec #1131's amendment) rides a
/// one-row cell: the resolved driver user row's `onboarding_status` the guards
/// read and the transitions write — pending by default (the onboarding
/// precondition), scripted per test. A user has one provider row by
/// convention, so the cell stands for whichever driver the test resolves.
#[derive(Default)]
pub(crate) struct OpsStore {
    pub(crate) strava: MockStore<StravaSpec>,
    pub(crate) icu: MockStore<IcuSpec>,
    pub(crate) status: Mutex<OnboardingStatus>,
}

#[async_trait::async_trait]
impl Store<StravaSpec> for OpsStore {
    async fn user_get_all(&mut self) -> TbResult<Vec<StravaUser>> {
        self.strava.user_get_all().await
    }
    async fn user_get_by_tbid(&mut self, id: UserId) -> TbResult<StravaUser> {
        self.strava.user_get_by_tbid(id).await
    }
    async fn user_get_by_provider_id(&mut self, id: &StravaId) -> TbResult<Option<StravaUser>> {
        self.strava.user_get_by_provider_id(id).await
    }
    async fn user_create(&mut self, user: StravaUser) -> TbResult<StravaUser> {
        self.strava.user_create(user).await
    }
    async fn user_update_token(
        &mut self,
        owner: StravaId,
        token: Option<String>,
    ) -> TbResult<StravaUser> {
        self.strava.user_update_token(owner, token).await
    }
    async fn user_delete(&mut self, user: UserId) -> TbResult<usize> {
        self.strava.user_delete(user).await
    }
    async fn user_disable(&mut self, owner: StravaId) -> TbResult<()> {
        self.strava.user_disable(owner).await
    }
    async fn user_event_count(&mut self, owner: &StravaId) -> TbResult<i64> {
        self.strava.user_event_count(owner).await
    }
    async fn user_get_onboarding_status(&mut self, _user: UserId) -> TbResult<OnboardingStatus> {
        Ok(*self.status.lock().expect("the status cell is not poisoned"))
    }
    async fn user_set_onboarding_status(
        &mut self,
        _user: UserId,
        status: OnboardingStatus,
    ) -> TbResult<()> {
        *self.status.lock().expect("the status cell is not poisoned") = status;
        Ok(())
    }
    async fn event_get_next(&mut self, owner: StravaId) -> TbResult<Option<Event>> {
        self.strava.event_get_next(owner).await
    }
    async fn event_get_later(&mut self, key: i64, owner: StravaId) -> TbResult<Vec<Event>> {
        self.strava.event_get_later(key, owner).await
    }
    async fn event_delete_batch(&mut self, values: Vec<Option<i32>>) -> TbResult<()> {
        self.strava.event_delete_batch(values).await
    }
    async fn event_delete(&mut self, event_id: Option<i32>) -> TbResult<()> {
        self.strava.event_delete(event_id).await
    }
    async fn event_set_time(&mut self, event_id: Option<i32>, time: i64) -> TbResult<()> {
        self.strava.event_set_time(event_id, time).await
    }
    async fn event_create(&mut self, e: Event) -> TbResult<()> {
        self.strava.event_create(e).await
    }
    fn limited_until(&self) -> Option<i64> {
        self.strava.limited_until()
    }
}

#[async_trait::async_trait]
impl Store<IcuSpec> for OpsStore {
    async fn user_get_all(&mut self) -> TbResult<Vec<IcuUser>> {
        self.icu.user_get_all().await
    }
    async fn user_get_by_tbid(&mut self, id: UserId) -> TbResult<IcuUser> {
        self.icu.user_get_by_tbid(id).await
    }
    async fn user_get_by_provider_id(&mut self, id: &IcuId) -> TbResult<Option<IcuUser>> {
        self.icu.user_get_by_provider_id(id).await
    }
    async fn user_create(&mut self, user: IcuUser) -> TbResult<IcuUser> {
        self.icu.user_create(user).await
    }
    async fn user_update_token(
        &mut self,
        owner: IcuId,
        token: Option<String>,
    ) -> TbResult<IcuUser> {
        self.icu.user_update_token(owner, token).await
    }
    async fn user_delete(&mut self, user: UserId) -> TbResult<usize> {
        self.icu.user_delete(user).await
    }
    async fn user_disable(&mut self, owner: IcuId) -> TbResult<()> {
        self.icu.user_disable(owner).await
    }
    async fn user_event_count(&mut self, owner: &IcuId) -> TbResult<i64> {
        self.icu.user_event_count(owner).await
    }
    async fn user_get_onboarding_status(&mut self, _user: UserId) -> TbResult<OnboardingStatus> {
        Ok(*self.status.lock().expect("the status cell is not poisoned"))
    }
    async fn user_set_onboarding_status(
        &mut self,
        _user: UserId,
        status: OnboardingStatus,
    ) -> TbResult<()> {
        *self.status.lock().expect("the status cell is not poisoned") = status;
        Ok(())
    }
    async fn event_get_next(&mut self, owner: IcuId) -> TbResult<Option<IcuEvent>> {
        self.icu.event_get_next(owner).await
    }
    async fn event_get_later(&mut self, key: String, owner: IcuId) -> TbResult<Vec<IcuEvent>> {
        self.icu.event_get_later(key, owner).await
    }
    async fn event_delete_batch(&mut self, values: Vec<Option<i32>>) -> TbResult<()> {
        self.icu.event_delete_batch(values).await
    }
    async fn event_delete(&mut self, event_id: Option<i32>) -> TbResult<()> {
        self.icu.event_delete(event_id).await
    }
    async fn event_set_time(&mut self, event_id: Option<i32>, time: i64) -> TbResult<()> {
        self.icu.event_set_time(event_id, time).await
    }
    async fn event_create(&mut self, e: IcuEvent) -> TbResult<()> {
        self.icu.event_create(e).await
    }
    fn limited_until(&self) -> Option<i64> {
        self.icu.limited_until()
    }
}

// ─── Fixtures ───────────────────────────────────────────────────────────────

/// A raw Strava webhook body: an activity-create event for owner `owner`.
fn strava_activity_body(owner: i32) -> String {
    format!(
        r#"{{"object_type":"activity","object_id":11,"aspect_type":"create","updates":{{}},"owner_id":{owner},"subscription_id":1,"event_time":1767348000}}"#
    )
}

/// A raw Strava webhook body: an athlete deauthorization for owner `owner`.
fn strava_deauth_body(owner: i32) -> String {
    format!(
        r#"{{"object_type":"athlete","object_id":{owner},"aspect_type":"update","updates":{{"authorized":"false"}},"owner_id":{owner},"subscription_id":1,"event_time":1767348000}}"#
    )
}

/// A raw intervals.icu webhook body with the given `secret` and events JSON
/// array elements.
fn icu_body(secret: &str, events: &str) -> String {
    format!(r#"{{"secret":"{secret}","events":[{events}]}}"#)
}

/// One intervals.icu webhook event element.
fn icu_event_json(athlete: &str, typ: &str, activity: &str, timestamp: &str) -> String {
    format!(
        r#"{{"athlete_id":"{athlete}","type":"{typ}","timestamp":"{timestamp}","activity":{{"id":"{activity}"}}}}"#
    )
}

/// One intervals.icu webhook event element with **no** `activity` field (the
/// test delivery: the app's shared secret but no activity object).
fn icu_event_json_no_activity(athlete: &str, typ: &str, timestamp: &str) -> String {
    format!("{{\"athlete_id\":\"{athlete}\",\"type\":\"{typ}\",\"timestamp\":\"{timestamp}\"}}")
}

// ─── accept_event: the Strava arm ───────────────────────────────────────────

/// The Strava arm parses the raw body and queues the event (the `strava_events`
/// row), returning the owner's TendaBike id (the caller's wake).
#[tokio::test]
async fn accept_event_strava_queues_an_activity_event() -> TbResult<()> {
    init_test_config_once();
    let mut store = OpsStore::default();
    let user = strava_user(UserId::from(7), 42, true);
    store
        .strava
        .expect_user_get_by_provider_id()
        .returning(move |_id| Ok(Some(user.clone())));
    let created = Arc::new(Mutex::new(None));
    let created_cell = created.clone();
    store.strava.expect_event_create().returning(move |e| {
        *created_cell.lock().expect("the capture is not poisoned") = Some(e.clone());
        Ok(())
    });

    let ops = ProviderOpsImpl::new(MockEntityFacade::<OpsStore>::new());
    let queued = ops
        .accept_event(Provider::Strava, &strava_activity_body(42), &mut store)
        .await?;

    assert_eq!(queued, vec![UserId::from(7)]);
    let event = created
        .lock()
        .expect("the capture is not poisoned")
        .clone()
        .expect("the event was queued");
    assert_eq!(event.object_id, 11);
    assert_eq!(event.event_time, 1767348000);
    assert_eq!(event.owner_id, StravaId::from(42));
    Ok(())
}

/// The Strava arm's athlete-deauth branch: the owner is disabled (their queued
/// events dropped, their token cleared), nothing is queued, no wake.
#[tokio::test]
async fn accept_event_strava_athlete_deauth_disables_the_user() -> TbResult<()> {
    init_test_config_once();
    let mut store = OpsStore::default();
    let user = strava_user(UserId::from(7), 42, true);
    let lookup = user.clone();
    store
        .strava
        .expect_user_get_by_provider_id()
        .returning(move |_id| Ok(Some(lookup.clone())));
    store
        .strava
        .expect_user_disable()
        .returning(|_owner| Ok(()));

    let ops = ProviderOpsImpl::new(MockEntityFacade::<OpsStore>::new());
    let queued = ops
        .accept_event(Provider::Strava, &strava_deauth_body(42), &mut store)
        .await?;

    assert!(queued.is_empty(), "a deauth queues nothing (no wake)");
    Ok(())
}

/// The Strava arm rejects an unknown owner (the `strava_events` key would have
/// no user) — a `BadRequest`, nothing queued.
#[tokio::test]
async fn accept_event_strava_unknown_owner_is_rejected() -> TbResult<()> {
    init_test_config_once();
    let mut store = OpsStore::default();
    store
        .strava
        .expect_user_get_by_provider_id()
        .returning(|_id| Ok(None));

    let ops = ProviderOpsImpl::new(MockEntityFacade::<OpsStore>::new());
    let err = ops
        .accept_event(Provider::Strava, &strava_activity_body(42), &mut store)
        .await
        .expect_err("an unknown owner is rejected");
    assert!(matches!(err, Error::BadRequest(_)));
    Ok(())
}

/// The Strava arm rejects a malformed envelope (the parse failure is a
/// `BadRequest` before any store work).
#[tokio::test]
async fn accept_event_strava_malformed_body_is_rejected() -> TbResult<()> {
    init_test_config_once();
    let mut store = OpsStore::default();

    let ops = ProviderOpsImpl::new(MockEntityFacade::<OpsStore>::new());
    let err = ops
        .accept_event(Provider::Strava, "not a json body", &mut store)
        .await
        .expect_err("a malformed body is rejected");
    assert!(matches!(err, Error::BadRequest(_)));
    Ok(())
}

// ─── accept_event: the icu arm ──────────────────────────────────────────────

/// The icu arm verifies the secret, filters to the subscribed activity types,
/// parses the timestamp, and queues one row per subscribed event — returning
/// the users a row was queued for (the caller's wake list).
#[tokio::test]
async fn accept_event_icu_queues_subscribed_events_only() -> TbResult<()> {
    let secret = icu_webhook_secret();
    let mut store = OpsStore::default();
    let user = icu_user(UserId::from(9), "a1", true);
    store
        .icu
        .expect_user_get_by_provider_id()
        .returning(move |_id| Ok(Some(user.clone())));
    let created = Arc::new(Mutex::new(Vec::new()));
    let created_cell = created.clone();
    store.icu.expect_event_create().returning(move |e| {
        created_cell
            .lock()
            .expect("the capture is not poisoned")
            .push(e.clone());
        Ok(())
    });

    let body = icu_body(
        &secret,
        &format!(
            "{},{}",
            icu_event_json(
                "a1",
                "ACTIVITY_UPLOADED",
                "act-1",
                "2024-12-06T06:40:47.011+00:00"
            ),
            icu_event_json(
                "a1",
                "ACTIVITY_HEART_RATE",
                "act-2",
                "2024-12-06T06:40:47.011+00:00"
            )
        ),
    );
    let ops = ProviderOpsImpl::new(MockEntityFacade::<OpsStore>::new());
    let queued = ops.accept_event(Provider::Icu, &body, &mut store).await?;

    // Only the subscribed event was queued (the other type is not subscribed).
    assert_eq!(queued, vec![UserId::from(9)]);
    let created = created.lock().expect("the capture is not poisoned");
    assert_eq!(created.len(), 1);
    let event = &created[0];
    assert_eq!(event.icu_athlete_id, IcuId::from("a1"));
    assert_eq!(event.activity_id, "act-1");
    assert_eq!(event.event_time, 1733467247);
    Ok(())
}

/// The icu arm rejects a bad secret (a `NotAuth`) before any store work.
#[tokio::test]
async fn accept_event_icu_rejects_a_bad_secret() -> TbResult<()> {
    init_test_config_once();
    let mut store = OpsStore::default();
    let body = icu_body(
        "a-different-secret",
        &icu_event_json(
            "a1",
            "ACTIVITY_UPLOADED",
            "act-1",
            "2024-12-06T06:40:47.011+00:00",
        ),
    );

    let ops = ProviderOpsImpl::new(MockEntityFacade::<OpsStore>::new());
    let err = ops
        .accept_event(Provider::Icu, &body, &mut store)
        .await
        .expect_err("a bad secret is rejected");
    assert!(matches!(err, Error::NotAuth(_)));
    Ok(())
}

/// The icu arm rejects a malformed envelope (the parse failure is a
/// `BadRequest` before any store work).
#[tokio::test]
async fn accept_event_icu_malformed_body_is_rejected() -> TbResult<()> {
    init_test_config_once();
    let mut store = OpsStore::default();

    let ops = ProviderOpsImpl::new(MockEntityFacade::<OpsStore>::new());
    let err = ops
        .accept_event(Provider::Icu, "not a json body", &mut store)
        .await
        .expect_err("a malformed body is rejected");
    assert!(matches!(err, Error::BadRequest(_)));
    Ok(())
}

/// The icu arm rejects an invalid timestamp (a `BadRequest`) once the secret
/// is verified.
#[tokio::test]
async fn accept_event_icu_rejects_an_invalid_timestamp() -> TbResult<()> {
    let secret = icu_webhook_secret();
    let mut store = OpsStore::default();
    let body = icu_body(
        &secret,
        &icu_event_json("a1", "ACTIVITY_UPLOADED", "act-1", "not-a-timestamp"),
    );

    let ops = ProviderOpsImpl::new(MockEntityFacade::<OpsStore>::new());
    let err = ops
        .accept_event(Provider::Icu, &body, &mut store)
        .await
        .expect_err("an invalid timestamp is rejected");
    assert!(matches!(err, Error::BadRequest(_)));
    Ok(())
}

/// The icu arm accepts a **test delivery** (a valid secret, a `TEST` event
/// that carries **no** `activity`) with nothing queued — the event is not
/// queueable, so it is dropped (and info-logged) and intervals.icu does not
/// retry it.
#[tokio::test]
async fn accept_event_icu_test_delivery_is_accepted_and_queues_nothing() -> TbResult<()> {
    let secret = icu_webhook_secret();
    let mut store = OpsStore::default();
    let body = icu_body(
        &secret,
        &icu_event_json_no_activity("a1", "TEST", "2024-12-06T06:40:47.011+00:00"),
    );

    let ops = ProviderOpsImpl::new(MockEntityFacade::<OpsStore>::new());
    let queued = ops.accept_event(Provider::Icu, &body, &mut store).await?;

    assert!(
        queued.is_empty(),
        "a test delivery queues nothing (no wake)"
    );
    Ok(())
}

/// The icu arm queues an **`ACTIVITY_DELETED`** event — it is a
/// subscribed type, and the queued row carries the event type (the queue's
/// delete dispatch key).
#[tokio::test]
async fn accept_event_icu_queues_a_deleted_event() -> TbResult<()> {
    let secret = icu_webhook_secret();
    let mut store = OpsStore::default();
    let user = icu_user(UserId::from(9), "a1", true);
    store
        .icu
        .expect_user_get_by_provider_id()
        .returning(move |_id| Ok(Some(user.clone())));
    let created = Arc::new(Mutex::new(Vec::new()));
    let created_cell = created.clone();
    store.icu.expect_event_create().returning(move |e| {
        created_cell
            .lock()
            .expect("the capture is not poisoned")
            .push(e.clone());
        Ok(())
    });

    let body = icu_body(
        &secret,
        &icu_event_json(
            "a1",
            "ACTIVITY_DELETED",
            "act-1",
            "2024-12-06T06:40:47.011+00:00",
        ),
    );
    let ops = ProviderOpsImpl::new(MockEntityFacade::<OpsStore>::new());
    let queued = ops.accept_event(Provider::Icu, &body, &mut store).await?;

    // The deleted event is subscribed and queued (the wake list).
    assert_eq!(queued, vec![UserId::from(9)]);
    let created = created.lock().expect("the capture is not poisoned");
    assert_eq!(created.len(), 1);
    let event = &created[0];
    assert_eq!(event.icu_athlete_id, IcuId::from("a1"));
    assert_eq!(event.activity_id, "act-1");
    assert_eq!(event.event_type, "ACTIVITY_DELETED");
    Ok(())
}

/// The icu arm skips a **non-subscribed** event (even one that carries an
/// `activity`) with nothing queued — only the subscribed activity types are
/// imported, so the event is skipped (and debug-logged).
#[tokio::test]
async fn accept_event_icu_non_subscribed_event_is_skipped() -> TbResult<()> {
    let secret = icu_webhook_secret();
    let mut store = OpsStore::default();
    let body = icu_body(
        &secret,
        &icu_event_json(
            "a1",
            "ACTIVITY_HEART_RATE",
            "act-1",
            "2024-12-06T06:40:47.011+00:00",
        ),
    );

    let ops = ProviderOpsImpl::new(MockEntityFacade::<OpsStore>::new());
    let queued = ops.accept_event(Provider::Icu, &body, &mut store).await?;

    assert!(
        queued.is_empty(),
        "a non-analyzed event queues nothing (no wake)"
    );
    Ok(())
}

// ─── deauthorize / delete_user ──────────────────────────────────────────────

/// The Strava deauthorize arm: the target's provider resolves (the Strava
/// row), and the driver's `user_deauthorize` revokes the token (the warm
/// cache entry keeps the revocation off the wire; in test mode it is
/// recorded) and disables the local row — the store's `user_disable` op
/// (their queued events dropped, their token cleared).
#[tokio::test]
async fn deauthorize_strava_disables_the_user() -> TbResult<()> {
    begin_test();
    // The revoke path's token: the warm cache entry (a miss would force a
    // real refresh, which needs Strava credentials the test runner doesn't
    // have).
    seed_token_cache(UserId::from(7), StravaId::from(42), "test-access-token");
    let mut store = OpsStore::default();
    // The `provider_of` lookup and the driver's deauth read resolve the
    // Strava row.
    let strava = strava_user(UserId::from(7), 42, true);
    store
        .strava
        .expect_user_get_by_tbid()
        .times(2)
        .returning(move |_| Ok(strava.clone()));
    // The disable: the queued events dropped, the token cleared.
    store
        .strava
        .expect_user_disable()
        .times(1)
        .returning(|_owner| Ok(()));

    let mut session = mock_session_admin(UserId::from(1));
    let ops = ProviderOpsImpl::new(MockEntityFacade::<OpsStore>::new());
    ops.deauthorize(&mut session, UserId::from(7), &mut store)
        .await?;

    assert_eq!(
        deauthorizes(),
        vec![StravaId::from(42)],
        "the revocation ran (test mode records it)"
    );
    Ok(())
}

/// The Strava delete arm: the target's provider resolves (the Strava row),
/// and the driver's `user_delete` deauthorizes them (the revoke, recorded in
/// test mode, plus the disable), deletes their `strava_users` row, and
/// deletes their domain rows — the entity-op facade's work (ADR-0012).
#[tokio::test]
async fn delete_user_strava_deletes_the_user() -> TbResult<()> {
    begin_test();
    // As the deauth test: the delete's deauthorization half revokes the
    // token (the warm cache entry; in test mode the revocation is recorded).
    seed_token_cache(UserId::from(7), StravaId::from(42), "test-access-token");
    let mut store = OpsStore::default();
    let mut facade = MockEntityFacade::new();
    // The domain delete is the entity-op facade's work (ADR-0012).
    facade.expect_delete_user().returning(|_, _| Ok(()));
    // The `provider_of` lookup and the driver's deauth read resolve the
    // Strava row.
    let strava = strava_user(UserId::from(7), 42, true);
    store
        .strava
        .expect_user_get_by_tbid()
        .times(2)
        .returning(move |_| Ok(strava.clone()));
    store
        .strava
        .expect_user_disable()
        .times(1)
        .returning(|_owner| Ok(()));
    store
        .strava
        .expect_user_delete()
        .times(1)
        .returning(|_id| Ok(1));

    let mut session = mock_session_admin(UserId::from(1));
    let ops = ProviderOpsImpl::new(facade);
    ops.delete_user(&mut session, UserId::from(7), &mut store)
        .await?;
    Ok(())
}

// ─── the icu arm ─────────────────────────────────────────────────────────────

/// The icu deauthorize arm disables the user (their queued events dropped,
/// their durable token cleared) — the admin "disable user" op that used to
/// `todo!()`-panic for icu users.
#[tokio::test]
async fn deauthorize_icu_disables_the_user() -> TbResult<()> {
    let mut store = OpsStore::default();
    // The provider lookup: no Strava row, an icu row → the icu arm.
    store
        .strava
        .expect_user_get_by_tbid()
        .returning(|_| Err(Error::NotFound("no strava user".into())));
    let icu = icu_user(UserId::from(9), "a1", true);
    let icu_read = icu.clone();
    store
        .icu
        .expect_user_get_by_tbid()
        .returning(move |_| Ok(icu_read.clone()));
    // The disable: recorded so the test proves it ran (an unpinned
    // `expect_*` is satisfied by zero calls).
    let disabled: Arc<Mutex<Vec<IcuId>>> = Arc::new(Mutex::new(Vec::new()));
    let disabled_rec = disabled.clone();
    store
        .icu
        .expect_user_disable()
        .times(1)
        .returning(move |owner| {
            disabled_rec
                .lock()
                .expect("the capture is not poisoned")
                .push(owner);
            Ok(())
        });

    let mut session = mock_session_admin(UserId::from(1));
    let ops = ProviderOpsImpl::new(MockEntityFacade::<OpsStore>::new());
    ops.deauthorize(&mut session, UserId::from(9), &mut store)
        .await?;
    assert_eq!(
        disabled
            .lock()
            .expect("the capture is not poisoned")
            .as_slice(),
        [IcuId::from("a1")],
        "the icu user is disabled"
    );
    Ok(())
}

/// The icu delete arm deauthorizes the user, deletes their `icu_users` row,
/// and deletes their domain rows — the admin "delete user" op that used to
/// `todo!()`-panic for icu users.
#[tokio::test]
async fn delete_user_icu_deletes_the_user() -> TbResult<()> {
    let mut store = OpsStore::default();
    let mut facade = MockEntityFacade::new();
    // The domain delete is the entity-op facade's work (ADR-0012).
    facade
        .expect_delete_user()
        .times(1)
        .returning(|_, _| Ok(()));
    // The provider lookup: no Strava row, an icu row → the icu arm.
    store
        .strava
        .expect_user_get_by_tbid()
        .returning(|_| Err(Error::NotFound("no strava user".into())));
    let icu = icu_user(UserId::from(9), "a1", true);
    let icu_read = icu.clone();
    store
        .icu
        .expect_user_get_by_tbid()
        .returning(move |_| Ok(icu_read.clone()));
    // The deauth's disable and the row delete: pinned so the test proves the
    // whole sequence ran (an unpinned `expect_*` is satisfied by zero calls).
    let disabled: Arc<Mutex<Vec<IcuId>>> = Arc::new(Mutex::new(Vec::new()));
    let disabled_rec = disabled.clone();
    store
        .icu
        .expect_user_disable()
        .times(1)
        .returning(move |owner| {
            disabled_rec
                .lock()
                .expect("the capture is not poisoned")
                .push(owner);
            Ok(())
        });
    store
        .icu
        .expect_user_delete()
        .times(1)
        .returning(|_id| Ok(1));

    let mut session = mock_session_admin(UserId::from(1));
    let ops = ProviderOpsImpl::new(facade);
    ops.delete_user(&mut session, UserId::from(9), &mut store)
        .await?;
    assert_eq!(
        disabled
            .lock()
            .expect("the capture is not poisoned")
            .as_slice(),
        [IcuId::from("a1")],
        "the delete deauthorizes (disables) the icu user"
    );
    Ok(())
}

// ─── login: both arms ───────────────────────────────────────────────────────

/// The login's Strava arm rejects an insufficient scope (a `BadRequest` before
/// the token exchange). The Strava flow is a plain authorization-code
/// exchange: the (PKCE) code verifier is not used by it.
#[tokio::test]
async fn login_strava_rejects_an_insufficient_scope() -> TbResult<()> {
    init_test_config_once();
    let mut store = OpsStore::default();
    let facade = MockEntityFacade::new();

    let ops = ProviderOpsImpl::new(facade);
    let err = ops
        .login(Provider::Strava, "code", "read", None, &mut store)
        .await
        .expect_err("an insufficient scope is rejected");
    assert!(matches!(err, Error::BadRequest(_)));
    Ok(())
}

/// The login's icu arm rejects an insufficient (present) scope (a
/// `BadRequest` before the token exchange).
#[tokio::test]
async fn login_icu_rejects_an_insufficient_scope() -> TbResult<()> {
    init_test_config_once();
    let mut store = OpsStore::default();
    let facade = MockEntityFacade::new();

    let ops = ProviderOpsImpl::new(facade);
    let err = ops
        .login(
            Provider::Icu,
            "code",
            "WRONG:SCOPE",
            Some("verifier"),
            &mut store,
        )
        .await
        .expect_err("an insufficient scope is rejected");
    assert!(matches!(err, Error::BadRequest(_)));
    Ok(())
}

/// The login's icu arm rejects a missing code verifier (a `BadRequest`
/// before the token exchange): the web layer always recovers the verifier
/// from the signed state, so its absence is a protocol violation.
#[tokio::test]
async fn login_icu_rejects_a_missing_code_verifier() -> TbResult<()> {
    let mut store = OpsStore::default();
    let facade = MockEntityFacade::new();

    let ops = ProviderOpsImpl::new(facade);
    let err = ops
        .login(Provider::Icu, "code", "", None, &mut store)
        .await
        .expect_err("a missing verifier is rejected");
    assert!(matches!(err, Error::BadRequest(_)));
    Ok(())
}

// ─── provider_of: the provider-internal identity lookup ─────────────────────
//
// The single home for "which provider does this user have?": a row in the
// Strava user table means Strava, a row in the icu user table means icu. The
// Strava table is checked first (a user has exactly one provider).

/// A Strava row for the user → the provider is Strava (the strava table is
/// checked first).
#[tokio::test]
async fn provider_of_strava_when_a_strava_row_exists() -> TbResult<()> {
    let mut store = OpsStore::default();
    let strava = strava_user(UserId::from(7), 42, true);
    store
        .strava
        .expect_user_get_by_tbid()
        .returning(move |_| Ok(strava.clone()));

    let provider = crate::provider_of(&mut store, UserId::from(7)).await?;
    assert_eq!(provider, Provider::Strava);
    Ok(())
}

/// No Strava row but an icu row → the provider is icu.
#[tokio::test]
async fn provider_of_icu_when_only_an_icu_row_exists() -> TbResult<()> {
    let mut store = OpsStore::default();
    store
        .strava
        .expect_user_get_by_tbid()
        .returning(|_| Err(Error::NotFound("no strava user".into())));
    let icu = icu_user(UserId::from(9), "a1", true);
    store
        .icu
        .expect_user_get_by_tbid()
        .returning(move |_| Ok(icu.clone()));

    let provider = crate::provider_of(&mut store, UserId::from(9)).await?;
    assert_eq!(provider, Provider::Icu);
    Ok(())
}

/// No row in either table → a `NotFound` (the caller propagates it).
#[tokio::test]
async fn provider_of_not_found_when_no_row_exists() -> TbResult<()> {
    let mut store = OpsStore::default();
    store
        .strava
        .expect_user_get_by_tbid()
        .returning(|_| Err(Error::NotFound("no strava user".into())));
    store
        .icu
        .expect_user_get_by_tbid()
        .returning(|_| Err(Error::NotFound("no icu user".into())));

    let err = crate::provider_of(&mut store, UserId::from(7))
        .await
        .expect_err("no row in either table is a NotFound");
    assert!(matches!(err, Error::NotFound(_)));
    Ok(())
}

// ─── gear_url: the provider-neutral gear redirect URL ──────────────────────
//
// The op derives the part's real provider in-transaction from the part's
// owner (the `provider_of` lookup — the same identity rule as
// `deauthorize` / `delete_user`), not on the route: the part read is the
// ownership check, and the provider arm is picked from the derived provider.

/// A part owned by a Strava user takes the Strava arm — the part's source
/// builds the Strava gear URL.
#[tokio::test]
async fn gear_url_strava_owner_builds_the_strava_url() -> TbResult<()> {
    let mut store = OpsStore::default();
    let mut facade = MockEntityFacade::new();
    // The part read (the ownership check) returns the sourced part; the
    // owner's provider lookup finds the Strava row.
    let part = part(
        PartId::from(7),
        UserId::from(7),
        PartTypeId::from(1),
        Some("b42".to_string()),
    );
    let part_read = part.clone();
    facade
        .expect_part()
        .times(1)
        .returning(move |_id, _user, _store| Ok(part_read.clone()));
    let strava = strava_user(UserId::from(7), 42, true);
    store
        .strava
        .expect_user_get_by_tbid()
        .times(1)
        .returning(move |_| Ok(strava.clone()));

    let ops = ProviderOpsImpl::new(facade);
    let url = ops
        .gear_url(
            Box::new(mock_session(UserId::from(7))),
            PartId::from(7),
            &mut store,
        )
        .await?;
    assert_eq!(url, Some("https://strava.com/bikes/42".to_string()));
    Ok(())
}

/// A part owned by an icu user takes the icu arm — the typed absence
/// (`None`): icu gear is a private settings item with no public page.
#[tokio::test]
async fn gear_url_icu_owner_is_the_typed_absence() -> TbResult<()> {
    let mut store = OpsStore::default();
    let mut facade = MockEntityFacade::new();
    let part = part(
        PartId::from(7),
        UserId::from(9),
        PartTypeId::from(1),
        Some("icu:g1".to_string()),
    );
    let part_read = part.clone();
    facade
        .expect_part()
        .times(1)
        .returning(move |_id, _user, _store| Ok(part_read.clone()));
    // The owner's provider lookup: no Strava row, an icu row → icu.
    store
        .strava
        .expect_user_get_by_tbid()
        .times(1)
        .returning(|_| Err(Error::NotFound("no strava user".into())));
    let icu = icu_user(UserId::from(9), "a1", true);
    store
        .icu
        .expect_user_get_by_tbid()
        .times(1)
        .returning(move |_| Ok(icu.clone()));

    let ops = ProviderOpsImpl::new(facade);
    let url = ops
        .gear_url(
            Box::new(mock_session(UserId::from(9))),
            PartId::from(7),
            &mut store,
        )
        .await?;
    assert_eq!(url, None);
    Ok(())
}

/// A failed part read (the ownership check's `Forbidden`) propagates — the
/// route maps a failed op to home (`/`).
#[tokio::test]
async fn gear_url_propagates_a_failed_part_read() -> TbResult<()> {
    let mut store = OpsStore::default();
    let mut facade = MockEntityFacade::new();
    facade
        .expect_part()
        .times(1)
        .returning(|_id, _user, _store| Err(Error::Forbidden("not your part".to_string())));

    let ops = ProviderOpsImpl::new(facade);
    let res = ops
        .gear_url(
            Box::new(mock_session(UserId::from(2))),
            PartId::from(7),
            &mut store,
        )
        .await;
    assert!(matches!(res, Err(Error::Forbidden(_))));
    Ok(())
}

// ─── user_url: the provider-neutral user redirect URL ──────────────────────
//
// The op derives the target's real provider in-transaction from the target's
// tbid (the `provider_of` lookup — the same identity rule as
// `deauthorize` / `delete_user`), not on the route. A pure data-store read:
// no facade.

/// A Strava target takes the Strava arm — the public athlete profile URL.
#[tokio::test]
async fn user_url_strava_target_builds_the_strava_url() -> TbResult<()> {
    let mut store = OpsStore::default();
    let strava = strava_user(UserId::from(3), 42, true);
    // The user row is read twice: the `provider_of` lookup, then the driver's
    // `strava_url` (the athlete id for the public profile URL).
    store
        .strava
        .expect_user_get_by_tbid()
        .times(2)
        .returning(move |_| Ok(strava.clone()));

    let ops = ProviderOpsImpl::new(MockEntityFacade::<OpsStore>::new());
    let url = ops.user_url(UserId::from(3), &mut store).await?;
    assert_eq!(url, "https://strava.com/athletes/42");
    Ok(())
}

/// An icu target takes the icu arm — the public athlete profile URL built
/// from the athlete id in the icu user row.
#[tokio::test]
async fn user_url_icu_target_builds_the_icu_url() -> TbResult<()> {
    let mut store = OpsStore::default();
    // The target's provider lookup: no Strava row, an icu row → icu.
    store
        .strava
        .expect_user_get_by_tbid()
        .times(1)
        .returning(|_| Err(Error::NotFound("no strava user".into())));
    let icu = icu_user(UserId::from(3), "a1", true);
    // The icu row is read twice: the `provider_of` lookup, then the driver's
    // `user_url` (the athlete id for the public profile URL).
    store
        .icu
        .expect_user_get_by_tbid()
        .times(2)
        .returning(move |_| Ok(icu.clone()));

    let ops = ProviderOpsImpl::new(MockEntityFacade::<OpsStore>::new());
    let url = ops.user_url(UserId::from(3), &mut store).await?;
    assert_eq!(url, "https://intervals.icu/athletes/a1");
    Ok(())
}

// ─── sync_users: the provider-agnostic all-users sync ───────────────────────
//
// The admin `trigger_processing` op: queue a sync for every non-disabled user
// on their own provider's lane — a Strava user gets a Strava `Sync` event, an
// icu user is queued via the icu onboarding path.

/// The icu lane: an enabled icu user gets a `SYNC` event queued — a pure
/// activity re-sync, no gear import (gear import is an onboarding-only
/// concern).
#[tokio::test]
async fn sync_users_queues_icu_users() -> TbResult<()> {
    init_test_config_once();
    let mut store = OpsStore::default();
    let mut facade: MockEntityFacade<OpsStore> = MockEntityFacade::new();
    // The icu HTTP seam in test mode: the gear list is non-empty, so a gear
    // import WOULD call the gear store — the re-trigger must not.
    begin_test();
    queue(
        "/athlete/a1/gear",
        &format!("[{}]", gear_json("g1", "Bike")),
    );
    // The re-trigger is a pure activity re-sync: the gear store is not called.
    facade.expect_part_by_source().times(0);
    facade.expect_create_part().times(0);
    // No Strava row for this user → the `provider_of` lookup resolves icu.
    store
        .strava
        .expect_user_get_by_tbid()
        .returning(|_| Err(Error::NotFound("no strava user".into())));
    // The provider lookup and the lane's user read resolve the icu user; the
    // kit sync-enqueue op's owner lookup reads the same row.
    let icu = icu_user(UserId::from(9), "a1", true);
    let icu_read = icu.clone();
    store
        .icu
        .expect_user_get_by_tbid()
        .returning(move |_| Ok(icu_read.clone()));
    // The kit sync-enqueue op queues the fresh `SYNC` row.
    let created = Arc::new(Mutex::new(Vec::new()));
    let created_rec = created.clone();
    store.icu.expect_event_create().returning(move |e| {
        created_rec.lock().unwrap().push(e);
        Ok(())
    });

    let ops = ProviderOpsImpl::new(facade);
    let mut session = mock_session_admin(UserId::from(1));
    let queued = ops
        .sync_users(
            &mut session,
            Some(UserId::from(9)),
            1_700_000_000,
            &mut store,
        )
        .await?;

    assert_eq!(
        queued,
        vec![UserId::from(9)],
        "the icu user is queued on their own lane"
    );
    let events = created.lock().unwrap().clone();
    assert_eq!(events.len(), 1, "one SYNC event is queued");
    assert_eq!(
        events[0].object_type,
        IcuObjectType::Sync,
        "the queued row is a SYNC"
    );
    assert_eq!(
        events[0].oldest,
        Some(1_700_000_000),
        "the SYNC's lower bound is the trigger time"
    );
    assert_eq!(events[0].event_time, 0, "the newest sentinel is 0");
    Ok(())
}

/// The Strava lane (existing behavior, preserved): an enabled Strava user gets
/// a `Sync` event queued.
#[tokio::test]
async fn sync_users_queues_strava_users() -> TbResult<()> {
    init_test_config_once();
    let mut store = OpsStore::default();
    // The all-users Strava read; no icu users.
    store
        .strava
        .expect_user_get_all()
        .returning(|| Ok(vec![strava_user(UserId::from(7), 42, true)]));
    store.icu.expect_user_get_all().returning(|| Ok(Vec::new()));
    // The kit sync-enqueue op's owner lookup + the queue insert.
    let strava = strava_user(UserId::from(7), 42, true);
    store
        .strava
        .expect_user_get_by_tbid()
        .returning(move |_| Ok(strava.clone()));
    let created = Arc::new(Mutex::new(Vec::new()));
    let created_rec = created.clone();
    store.strava.expect_event_create().returning(move |e| {
        created_rec.lock().unwrap().push(e.clone());
        Ok(())
    });

    let ops = ProviderOpsImpl::new(MockEntityFacade::<OpsStore>::new());
    let mut session = mock_session_admin(UserId::from(1));
    let queued = ops
        .sync_users(&mut session, None, 1_700_000_000, &mut store)
        .await?;

    assert_eq!(queued, vec![UserId::from(7)], "the Strava user is queued");
    let events = created.lock().unwrap().clone();
    assert_eq!(events.len(), 1, "one Sync event is queued");
    assert_eq!(events[0].owner_id, StravaId::from(42));
    Ok(())
}

/// Disabled users (both providers) are skipped (with a log warning) — no sync
/// is queued for them.
#[tokio::test]
async fn sync_users_skips_disabled() -> TbResult<()> {
    init_test_config_once();
    let mut store = OpsStore::default();
    // A disabled Strava user and a disabled icu user.
    store
        .strava
        .expect_user_get_all()
        .returning(|| Ok(vec![strava_user(UserId::from(7), 42, false)]));
    store
        .icu
        .expect_user_get_all()
        .returning(|| Ok(vec![icu_user(UserId::from(9), "a1", false)]));

    let ops = ProviderOpsImpl::new(MockEntityFacade::<OpsStore>::new());
    let mut session = mock_session_admin(UserId::from(1));
    let queued = ops
        .sync_users(&mut session, None, 1_700_000_000, &mut store)
        .await?;

    assert!(queued.is_empty(), "disabled users are skipped");
    Ok(())
}

/// A single-user trigger for a Strava user queues a `Sync` event for that
/// user (on their own lane).
#[tokio::test]
async fn sync_users_single_strava() -> TbResult<()> {
    init_test_config_once();
    let mut store = OpsStore::default();
    // The provider lookup, the lane read, and the `insert_sync`'s read all
    // resolve the Strava user.
    let strava = strava_user(UserId::from(7), 42, true);
    store
        .strava
        .expect_user_get_by_tbid()
        .returning(move |_| Ok(strava.clone()));
    let created = Arc::new(Mutex::new(Vec::new()));
    let created_rec = created.clone();
    store.strava.expect_event_create().returning(move |e| {
        created_rec.lock().unwrap().push(e.clone());
        Ok(())
    });

    let ops = ProviderOpsImpl::new(MockEntityFacade::<OpsStore>::new());
    let mut session = mock_session_admin(UserId::from(1));
    let queued = ops
        .sync_users(
            &mut session,
            Some(UserId::from(7)),
            1_700_000_000,
            &mut store,
        )
        .await?;

    assert_eq!(
        queued,
        vec![UserId::from(7)],
        "the single Strava user is queued"
    );
    assert_eq!(created.lock().unwrap().len(), 1);
    Ok(())
}

/// A single-user trigger for a user with no row in either provider table is a
/// `NotFound` (the `provider_of` lookup).
#[tokio::test]
async fn sync_users_unknown_user() {
    let mut store = OpsStore::default();
    store
        .strava
        .expect_user_get_by_tbid()
        .returning(|_| Err(Error::NotFound("no strava user".into())));
    store
        .icu
        .expect_user_get_by_tbid()
        .returning(|_| Err(Error::NotFound("no icu user".into())));

    let ops = ProviderOpsImpl::new(MockEntityFacade::<OpsStore>::new());
    let mut session = mock_session_admin(UserId::from(1));
    let res = ops
        .sync_users(
            &mut session,
            Some(UserId::from(99)),
            1_700_000_000,
            &mut store,
        )
        .await;
    assert!(matches!(res, Err(Error::NotFound(_))));
}

/// The trigger is admin-only: a non-admin session is `Forbidden` before any
/// store work.
#[tokio::test]
async fn sync_users_forbidden_for_non_admin() {
    let mut store = OpsStore::default();
    let ops = ProviderOpsImpl::new(MockEntityFacade::<OpsStore>::new());
    let mut session = crate::facade::mock_session(UserId::from(1));

    let res = ops
        .sync_users(&mut session, None, 1_700_000_000, &mut store)
        .await;
    assert!(matches!(res, Err(Error::Forbidden(_))));
}

// ─── all_stats: the provider-agnostic all-user stat read ────────────────────
//
// The admin `GET /user/all` read: every enabled provider's users, each row
// stamped with its provider's wire value by the driver's `all_stats` — the
// admin's list is provider-agnostic (an admin of one provider sees the
// other provider's users too).

/// Both lanes: a Strava user and an icu user each appear in the list,
/// stamped with their provider's wire value, in the `Provider` enum's
/// definition order (Strava first). The admin's provider is irrelevant —
/// the read is not the admin's own lane.
#[tokio::test]
async fn all_stats_lists_users_of_both_providers() -> TbResult<()> {
    init_test_config_once();
    let mut store = OpsStore::default();
    let mut facade: MockEntityFacade<OpsStore> = MockEntityFacade::new();
    // The all-user reads: one Strava user, one icu user.
    store
        .strava
        .expect_user_get_all()
        .returning(|| Ok(vec![strava_user(UserId::from(7), 42, true)]));
    store
        .icu
        .expect_user_get_all()
        .returning(|| Ok(vec![icu_user(UserId::from(9), "a1", true)]));
    // The per-user queued-event counts (the driver's `all_stats` read).
    store
        .strava
        .expect_user_event_count()
        .returning(|_owner| Ok(3));
    store
        .icu
        .expect_user_event_count()
        .returning(|_owner| Ok(1));
    // The domain stat per user.
    facade.expect_get_stat().returning(|id, _s| {
        Ok(Stat::new(User {
            id: *id,
            name: "n".to_string(),
            firstname: "f".to_string(),
            avatar: None,
            is_admin: false,
        }))
    });

    let ops = ProviderOpsImpl::new(facade);
    let stats = ops.all_stats(&mut store).await?;

    assert_eq!(stats.len(), 2, "both providers' users appear");
    assert_eq!(
        stats[0].stat.user.id,
        UserId::from(7),
        "the Strava user is first (the enum order)"
    );
    assert_eq!(
        stats[0].provider, "strava",
        "the Strava row is stamped strava"
    );
    assert_eq!(stats[0].events, 3);
    assert!(!stats[0].disabled);
    assert_eq!(
        stats[1].stat.user.id,
        UserId::from(9),
        "the icu user appears"
    );
    assert_eq!(stats[1].provider, "icu", "the icu row is stamped icu");
    assert_eq!(stats[1].events, 1);
    assert!(!stats[1].disabled);
    Ok(())
}

/// A disabled user's row still appears (with its `disabled` flag set) — the
/// admin list shows disabled users, it does not skip them (the skip is the
/// sync trigger's, not the stat read's).
#[tokio::test]
async fn all_stats_includes_disabled_users_flagged() -> TbResult<()> {
    init_test_config_once();
    let mut store = OpsStore::default();
    let mut facade: MockEntityFacade<OpsStore> = MockEntityFacade::new();
    // A disabled Strava user; no icu users.
    store
        .strava
        .expect_user_get_all()
        .returning(|| Ok(vec![strava_user(UserId::from(7), 42, false)]));
    store.icu.expect_user_get_all().returning(|| Ok(Vec::new()));
    store
        .strava
        .expect_user_event_count()
        .returning(|_owner| Ok(0));
    facade.expect_get_stat().returning(|id, _s| {
        Ok(Stat::new(User {
            id: *id,
            name: "n".to_string(),
            firstname: "f".to_string(),
            avatar: None,
            is_admin: false,
        }))
    });

    let ops = ProviderOpsImpl::new(facade);
    let stats = ops.all_stats(&mut store).await?;

    assert_eq!(stats.len(), 1, "the disabled user appears");
    assert!(stats[0].disabled, "the disabled flag is set");
    Ok(())
}

// ─── The onboarding ops (spec #1131, ADR-0022) ──────────────────────────────
//
// The provider-owned first-run lifecycle at the op level: the uniform
// preamble (the in-transaction provider resolve plus the freeze gate), the
// guards, the status transitions, the gear import's parts (the op's Summary
// frame), the sync's queueing, and the status read — against the store
// double's status cell (the resolved driver row's status) and the
// canned-HTTP kit.
//
// The freeze path (a disabled provider's decline, ADR-0016) is exercised
// per test through the config's per-thread enabled-set override
// (`config::test_set_enabled`): the process-wide config enables both
// providers, so the decline tests script the disabled provider on their own
// test thread. The freeze's error shape is covered at the config seam
// (`config.rs`'s error test) and the axum layer's disabled-provider login
// test.

/// The gear import (the Strava arm): the guard passes (pending), the provider
/// resolves (the Strava user row), the driver's import runs over the canned
/// HTTP, and the created parts ride the op's [`Summary`] — read back through
/// the facade and upserted (the frame the registry pushes; the dialog's chips
/// derive from the parts state). The status does not change (the rider
/// decides on the sync next, or postpones).
#[tokio::test]
async fn onboard_gear_imports_and_reports_the_parts() -> TbResult<()> {
    init_test_config_once();
    begin_test();
    // The Strava HTTP seam's token path: a warm token for the importing user
    // (the process-wide cache — a miss would force a real refresh).
    crate::strava::test_support::seed_token_cache(
        UserId::from(7),
        StravaId::from(42),
        "test-access-token",
    );
    // The Strava gear list, then the gear detail (the import's HTTP calls).
    queue("/athlete", r#"{"bikes":[{"id":"b-seam"}],"shoes":[]}"#);
    queue(
        "/gear/b-seam",
        &crate::strava::test_support::gear_json("b-seam", Some(0)),
    );
    let mut store = OpsStore::default();
    let mut facade: MockEntityFacade<OpsStore> = MockEntityFacade::new();
    // The provider resolution reads the Strava user row.
    store
        .strava
        .expect_user_get_by_tbid()
        .returning(|_| Ok(strava_user(UserId::from(7), 42, true)));
    // The part is not yet imported (before and after the gear fetch), so the
    // import creates it; the read-back returns the part the op reports.
    facade
        .expect_part_by_source()
        .returning(|_s, _store| Ok(None));
    facade
        .expect_create_part()
        .returning(|_n, _v, _m, _w, _s, _p, _u, _store| {
            Ok(part(
                PartId::from(11),
                UserId::from(7),
                1.into(),
                Some("b-seam".to_string()),
            ))
        });
    let readback = part(
        PartId::from(11),
        UserId::from(7),
        1.into(),
        Some("b-seam".to_string()),
    );
    let readback_rec = readback.clone();
    facade
        .expect_part()
        .returning(move |_id, _session, _store| Ok(readback_rec.clone()));

    let summary = onboard_gear(UserId::from(7), &facade, &mut store).await?;

    // The frame: the created part, read back and upserted under its id.
    assert_eq!(summary.parts.len(), 1, "one part rides the frame");
    assert_eq!(
        summary.parts.get(&PartId::from(11)),
        Some(&readback),
        "the frame carries the read-back part"
    );
    assert_eq!(
        requests(),
        vec!["/athlete".to_string(), "/gear/b-seam".to_string()],
        "the import ran over the provider HTTP"
    );
    // The gear import does not change the status (the sync decision is next).
    assert_eq!(
        *store.status.lock().unwrap(),
        OnboardingStatus::Pending,
        "the gear import leaves the status pending"
    );
    Ok(())
}

/// The gear import (the icu arm): the provider resolution falls through the
/// absent Strava row to the icu row, and the icu import runs (the gear list
/// over the canned HTTP).
#[tokio::test]
async fn onboard_gear_resolves_the_icu_provider() -> TbResult<()> {
    init_test_config_once();
    begin_test();
    queue(
        "/athlete/a1/gear",
        &format!("[{}]", gear_json("g1", "Bike")),
    );
    let mut store = OpsStore::default();
    let mut facade: MockEntityFacade<OpsStore> = MockEntityFacade::new();
    // No Strava row → the `provider_of` lookup resolves icu; the icu import's
    // athlete-id read resolves the same row.
    store
        .strava
        .expect_user_get_by_tbid()
        .returning(|_| Err(Error::NotFound("no strava user".into())));
    store
        .icu
        .expect_user_get_by_tbid()
        .returning(|_| Ok(icu_user(UserId::from(9), "a1", true)));
    facade
        .expect_part_by_source()
        .returning(|_s, _store| Ok(None));
    facade
        .expect_create_part()
        .returning(|_n, _v, _m, _w, _s, _p, _u, _store| {
            Ok(part(
                PartId::from(12),
                UserId::from(9),
                1.into(),
                Some("icu:g1".to_string()),
            ))
        });
    let readback = part(
        PartId::from(12),
        UserId::from(9),
        1.into(),
        Some("icu:g1".to_string()),
    );
    let readback_rec = readback.clone();
    facade
        .expect_part()
        .returning(move |_id, _session, _store| Ok(readback_rec.clone()));

    let summary = onboard_gear(UserId::from(9), &facade, &mut store).await?;

    assert_eq!(summary.parts.len(), 1, "one part rides the frame");
    assert_eq!(summary.parts.get(&PartId::from(12)), Some(&readback));
    assert_eq!(requests(), vec!["/athlete/a1/gear".to_string()]);
    Ok(())
}

/// The gear import's guard: a completed or postponed rider's dialog is gone —
/// a second import is rejected (the import-once invariant), and the status is
/// untouched. The uniform preamble resolves first (the Strava row), then the
/// guard fires before any facade work.
#[tokio::test]
async fn onboard_gear_rejects_when_not_pending() {
    init_test_config_once();
    let mut store = OpsStore::default();
    // The preamble's provider resolution reads the Strava row; the guard
    // fires before any facade work (no facade expectations to set).
    store
        .strava
        .expect_user_get_by_tbid()
        .returning(|_| Ok(strava_user(UserId::from(7), 42, true)));
    let facade: MockEntityFacade<OpsStore> = MockEntityFacade::new();
    for status in [
        OnboardingStatus::Completed,
        OnboardingStatus::InitialSyncPostponed,
    ] {
        *store.status.lock().unwrap() = status;
        let res = onboard_gear(UserId::from(7), &facade, &mut store).await;
        assert!(
            matches!(&res, Err(Error::BadRequest(msg))
                if msg == "Onboarding already completed or postponed"),
            "the {status:?} rider's import is rejected: {res:?}"
        );
        assert_eq!(
            *store.status.lock().unwrap(),
            status,
            "the rejection leaves the status untouched"
        );
    }
}

/// The sync op (the Strava arm): the guard passes, the status transitions to
/// completed, and the sync is queued through the kit op (the driver's
/// `insert_sync` — the owner lookup, the future-time guard, the marker's sync
/// shape) in the caller's transaction.
#[tokio::test]
async fn onboard_sync_queues_and_completes() -> TbResult<()> {
    init_test_config_once();
    let mut store = OpsStore::default();
    // The provider resolution and the kit op's owner lookup read the same row.
    let strava = strava_user(UserId::from(7), 42, true);
    store
        .strava
        .expect_user_get_by_tbid()
        .returning(move |_| Ok(strava.clone()));
    let created = Arc::new(Mutex::new(Vec::new()));
    let created_rec = created.clone();
    store.strava.expect_event_create().returning(move |e| {
        created_rec.lock().unwrap().push(e);
        Ok(())
    });

    onboard_sync(UserId::from(7), 1_700_000_000, &mut store).await?;

    assert_eq!(
        *store.status.lock().unwrap(),
        OnboardingStatus::Completed,
        "the sync completes the onboarding"
    );
    let events = created.lock().unwrap().clone();
    assert_eq!(events.len(), 1, "one sync event is queued");
    assert_eq!(events[0].object_type, ObjectType::Sync);
    assert_eq!(events[0].event_time, 1_700_000_000);
    assert_eq!(events[0].owner_id, StravaId::from(42));
    Ok(())
}

/// A postponed rider may still trigger the sync (the header's Import Historic
/// Activities): the guard rejects only a completed rider.
#[tokio::test]
async fn onboard_sync_from_postponed_completes() -> TbResult<()> {
    init_test_config_once();
    let mut store = OpsStore::default();
    *store.status.lock().unwrap() = OnboardingStatus::InitialSyncPostponed;
    let strava = strava_user(UserId::from(7), 42, true);
    store
        .strava
        .expect_user_get_by_tbid()
        .returning(move |_| Ok(strava.clone()));
    let created = Arc::new(Mutex::new(Vec::new()));
    let created_rec = created.clone();
    store.strava.expect_event_create().returning(move |e| {
        created_rec.lock().unwrap().push(e);
        Ok(())
    });

    onboard_sync(UserId::from(7), 1_700_000_000, &mut store).await?;

    assert_eq!(
        *store.status.lock().unwrap(),
        OnboardingStatus::Completed,
        "the sync completes the onboarding"
    );
    assert_eq!(created.lock().unwrap().len(), 1, "the sync is queued");
    Ok(())
}

/// The sync op's guard: a completed rider's sync is already queued or drained
/// — a second trigger is rejected, and the status is untouched. The uniform
/// preamble resolves first (the Strava row), then the guard fires.
#[tokio::test]
async fn onboard_sync_rejects_when_completed() {
    init_test_config_once();
    let mut store = OpsStore::default();
    *store.status.lock().unwrap() = OnboardingStatus::Completed;
    // The preamble's provider resolution reads the Strava row.
    store
        .strava
        .expect_user_get_by_tbid()
        .returning(|_| Ok(strava_user(UserId::from(7), 42, true)));
    let res = onboard_sync(UserId::from(7), 1_700_000_000, &mut store).await;
    assert!(
        matches!(&res, Err(Error::BadRequest(msg))
            if msg == "Initial sync already triggered"),
        "the completed rider's sync is rejected: {res:?}"
    );
    assert_eq!(
        *store.status.lock().unwrap(),
        OnboardingStatus::Completed,
        "the rejection leaves the status untouched"
    );
}

/// The postponement: pending → initial-sync-postponed, through the resolved
/// driver's status row. The uniform preamble resolves the provider first
/// (spec #1131's amendment: the postponement joins the resolve-and-gate
/// shape, superseding the earlier provider-free ratification).
#[tokio::test]
async fn onboard_postpone_transitions_to_postponed() -> TbResult<()> {
    init_test_config_once();
    let mut store = OpsStore::default();
    // The preamble's provider resolution reads the Strava row.
    store
        .strava
        .expect_user_get_by_tbid()
        .returning(|_| Ok(strava_user(UserId::from(7), 42, true)));
    onboard_postpone(UserId::from(7), &mut store).await?;
    assert_eq!(
        *store.status.lock().unwrap(),
        OnboardingStatus::InitialSyncPostponed
    );
    Ok(())
}

/// The postponement's guard: the transition is once-per-lifetime — a completed
/// or postponed rider's second postponement is rejected, and the status is
/// untouched. The uniform preamble resolves first (the Strava row), then the
/// guard fires.
#[tokio::test]
async fn onboard_postpone_rejects_when_not_pending() {
    init_test_config_once();
    let mut store = OpsStore::default();
    // The preamble's provider resolution reads the Strava row.
    store
        .strava
        .expect_user_get_by_tbid()
        .returning(|_| Ok(strava_user(UserId::from(7), 42, true)));
    for status in [
        OnboardingStatus::InitialSyncPostponed,
        OnboardingStatus::Completed,
    ] {
        *store.status.lock().unwrap() = status;
        let res = onboard_postpone(UserId::from(7), &mut store).await;
        assert!(
            matches!(&res, Err(Error::BadRequest(msg))
                if msg == "Initial sync already completed or postponed"),
            "the {status:?} rider's postponement is rejected: {res:?}"
        );
        assert_eq!(
            *store.status.lock().unwrap(),
            status,
            "the rejection leaves the status untouched"
        );
    }
}

// ─── The freeze path (a disabled provider's decline, ADR-0016) ──────────────
//
// The per-thread enabled-set override scripts the disabled provider: the
// process-wide config (`init_test_config_once`) enables both, so each test
// here narrows the set on its own thread and restores it afterwards.

/// The gear import's decline: the user's provider resolves (the Strava row),
/// the provider is disabled on this server, and the import is declined with
/// the clear freeze error — before any driver work (no HTTP), with the status
/// untouched.
#[tokio::test]
async fn onboard_gear_declines_when_provider_disabled() {
    init_test_config_once();
    // Strava is disabled on this thread: only icu is enabled. The override
    // dies with the test thread either way (the suite's per-thread isolation).
    crate::config::test_set_enabled(Some(vec![Provider::Icu]));
    begin_test();
    let mut store = OpsStore::default();
    // The guard passes (pending); the provider resolution reads the Strava
    // row; the freeze declines before the driver runs.
    store
        .strava
        .expect_user_get_by_tbid()
        .returning(|_| Ok(strava_user(UserId::from(7), 42, true)));
    let facade: MockEntityFacade<OpsStore> = MockEntityFacade::new();
    let res = onboard_gear(UserId::from(7), &facade, &mut store).await;
    crate::config::test_set_enabled(None);
    assert!(
        matches!(&res, Err(Error::Unavailable(msg))
            if msg.contains("strava") && msg.contains("disabled on this server")),
        "the disabled provider's import is declined: {res:?}"
    );
    assert_eq!(
        *store.status.lock().unwrap(),
        OnboardingStatus::Pending,
        "the decline leaves the status untouched"
    );
    // The decline precedes the driver: no provider HTTP ran.
    assert!(
        requests().is_empty(),
        "no provider HTTP ran: {:?}",
        requests()
    );
}

/// The sync's decline: the user's provider resolves (the Strava row), the
/// provider is disabled, and the sync is declined with the clear freeze
/// error — the status stays pending and no sync event is queued (the
/// transition and the queueing never happen).
#[tokio::test]
async fn onboard_sync_declines_when_provider_disabled() {
    init_test_config_once();
    crate::config::test_set_enabled(Some(vec![Provider::Icu]));
    let mut store = OpsStore::default();
    store
        .strava
        .expect_user_get_by_tbid()
        .returning(|_| Ok(strava_user(UserId::from(7), 42, true)));
    let res = onboard_sync(UserId::from(7), 1_700_000_000, &mut store).await;
    crate::config::test_set_enabled(None);
    assert!(
        matches!(&res, Err(Error::Unavailable(msg))
            if msg.contains("strava") && msg.contains("disabled on this server")),
        "the disabled provider's sync is declined: {res:?}"
    );
    assert_eq!(
        *store.status.lock().unwrap(),
        OnboardingStatus::Pending,
        "the decline leaves the status pending"
    );
}

/// The postponement's decline (spec #1131's amendment: the op joins the
/// uniform preamble, so the freeze declines a disabled provider here too):
/// the user's provider resolves (the Strava row), the provider is disabled,
/// and the postponement is declined with the clear freeze error — the status
/// stays pending (the transition never happens).
#[tokio::test]
async fn onboard_postpone_declines_when_provider_disabled() {
    init_test_config_once();
    // Strava is disabled on this thread: only icu is enabled. The override
    // dies with the test thread either way (the suite's per-thread isolation).
    crate::config::test_set_enabled(Some(vec![Provider::Icu]));
    let mut store = OpsStore::default();
    // The preamble's provider resolution reads the Strava row; the freeze
    // declines before the guard and the transition.
    store
        .strava
        .expect_user_get_by_tbid()
        .returning(|_| Ok(strava_user(UserId::from(7), 42, true)));
    let res = onboard_postpone(UserId::from(7), &mut store).await;
    crate::config::test_set_enabled(None);
    assert!(
        matches!(&res, Err(Error::Unavailable(msg))
            if msg.contains("strava") && msg.contains("disabled on this server")),
        "the disabled provider's postponement is declined: {res:?}"
    );
    assert_eq!(
        *store.status.lock().unwrap(),
        OnboardingStatus::Pending,
        "the decline leaves the status pending"
    );
}

// ─── The status read (spec #1131's amendment: the read resolves too) ────────

/// The status read resolves the provider and reads the resolved driver's
/// status row: the Strava arm answers the cell's status (a non-default one,
/// to pin that the read passes the stored value through).
#[tokio::test]
async fn onboarding_status_reads_through_the_resolved_driver() -> TbResult<()> {
    let mut store = OpsStore::default();
    *store.status.lock().unwrap() = OnboardingStatus::InitialSyncPostponed;
    store
        .strava
        .expect_user_get_by_tbid()
        .returning(|_| Ok(strava_user(UserId::from(7), 42, true)));

    let status = onboarding_status(UserId::from(7), &mut store).await?;

    assert_eq!(status, OnboardingStatus::InitialSyncPostponed);
    Ok(())
}

/// The status read falls through an absent Strava row to the icu row (the
/// `provider_of` resolution), reading the icu driver's status row.
#[tokio::test]
async fn onboarding_status_falls_through_to_the_icu_driver() -> TbResult<()> {
    let mut store = OpsStore::default();
    *store.status.lock().unwrap() = OnboardingStatus::Completed;
    store
        .strava
        .expect_user_get_by_tbid()
        .returning(|_| Err(Error::NotFound("no strava user".into())));
    store
        .icu
        .expect_user_get_by_tbid()
        .returning(|_| Ok(icu_user(UserId::from(9), "a1", true)));

    let status = onboarding_status(UserId::from(9), &mut store).await?;

    assert_eq!(status, OnboardingStatus::Completed);
    Ok(())
}
