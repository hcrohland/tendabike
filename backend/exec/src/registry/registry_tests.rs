//! The registry suite: the `ProviderService` forwards at the delivery seam
//! (spec #1131). The gear-import forward is the pin the onboarding spec asks
//! of the first forward that rides the delivery machinery: the op runs in one
//! transaction (the status guard, the in-transaction provider resolution, the
//! driver's import over the canned provider HTTP), the transaction commits,
//! and the op's `Summary` routes through the core — the imported parts arrive
//! on the user's personal SSE stream as upsert entries of the frame (the
//! route answers `204`; the dialog's chips derive from the parts state, not
//! from a response body).
//!
//! The store double is the provider layer's [`MockProviderStore`] composite
//! (the two providers' `MockStore` halves plus the onboarding-status cell):
//! ADR-0014 keeps `tb_exec` provider-ignorant, so the per-provider `Store`
//! markers live in the provider layer's test support and this suite drives
//! the seam through the composite, naming no marker. The
//! transaction lifecycle ([`Txn`]) is exec's, so this module supplies it for
//! the composite (the orphan rule: a local trait over a foreign type). The
//! lane is the shape the executor suite's `MockLane` takes over the composite
//! — the forward never probes or processes (the gear import is a direct op,
//! no event queue), so those halves are harmless placeholders.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tb_provider::OnboardingStatus;
use tb_provider::Probe;
use tb_provider::ProviderLane;
use tb_provider::ProviderService;
use tb_provider::icu::test_support::{gear_json, icu_user, part};
use tb_provider::test_support::{
    MockEntityFacade, MockProviderStore, begin_test, init_test_config_once, queue, requests,
};

use super::ExecutorStatus;
use super::Registry;
use crate::MockDomainFacade;
use crate::Txn;
use crate::TxnSource;
use crate::facade::{Error, PartId, Summary, TbResult, UserId, mock_session};

// The composite's transaction lifecycle: exec's `Txn` over the provider
// layer's `MockProviderStore` (the orphan rule — a local trait over a foreign
// type). The forward commits before it routes the frame; a frame's arrival is
// the witness that the commit path ran (a failed commit answers `Err` and
// routes nothing), so the mock commit needs no further state.
#[async_trait::async_trait]
impl Txn for MockProviderStore {
    async fn commit(self) -> TbResult<()> {
        Ok(())
    }

    async fn rollback(self) -> TbResult<()> {
        Ok(())
    }
}

// ─── The source and lane doubles ────────────────────────────────────────────

/// The [`TxnSource`] the registry owns: `begin` hands out the test's
/// configured connection (the executor suite's `FakeSource` shape — one
/// forward, one transaction, one connection).
#[derive(Clone)]
struct GearSource {
    conns: Arc<Mutex<VecDeque<MockProviderStore>>>,
}

impl GearSource {
    /// A source that hands out the given conns in order (one per `begin`).
    fn with_conns(conns: Vec<MockProviderStore>) -> Self {
        Self {
            conns: Arc::new(Mutex::new(conns.into_iter().collect())),
        }
    }
}

#[async_trait::async_trait]
impl TxnSource for GearSource {
    type Conn = MockProviderStore;

    async fn begin(&self) -> TbResult<MockProviderStore> {
        self.conns
            .lock()
            .expect("the source cell is not poisoned")
            .pop_front()
            .ok_or_else(|| {
                Error::DatabaseFailure(anyhow::anyhow!("begin was called more than once"))
            })
    }
}

/// The lane the registry holds: the carrier of the entity-op facade the
/// forward drives the provider layer through. The gear import is a direct op
/// — no event queue is involved — so `probe` and `process` are never driven.
#[derive(Clone)]
struct GearLane {
    facade: Arc<MockEntityFacade<MockProviderStore>>,
}

#[async_trait::async_trait]
impl ProviderLane for GearLane {
    type Event = ();
    type Store = MockProviderStore;
    type Facade = MockEntityFacade<MockProviderStore>;

    fn facade(&self) -> &Self::Facade {
        self.facade.as_ref()
    }

    // The forward never drives these (the gear import is a direct op, no
    // event queue), so the bodies are harmless placeholders — an empty probe
    // and no summary — never read.
    async fn probe(&self, _user_id: UserId, _store: &mut MockProviderStore) -> Probe<()> {
        Probe::Empty
    }

    async fn process(&self, _user_id: UserId, _store: &mut MockProviderStore) -> Option<Summary> {
        None
    }
}

// The `#[automock]` mock does not derive `Clone` (the `Registry` requires
// `D: Clone`). The forward never drives the domain facade's expectations, so
// a `Clone` impl that returns a fresh mock is safe (the executor suite's
// shape).
impl Clone for MockDomainFacade<MockProviderStore> {
    fn clone(&self) -> Self {
        Self::new()
    }
}

// ─── The gear-import forward ────────────────────────────────────────────────

/// The registry's gear-import forward (spec #1131): the provider layer's op
/// runs in one transaction over the icu arm (no Strava row → the
/// in-transaction provider resolution falls through to the icu row; the gear
/// list over the canned HTTP), the transaction commits, and the imported
/// part rides the user's personal SSE stream as an upsert entry of the frame
/// — the route answers `204`, so the frame is the only delivery surface the
/// dialog's chips see.
#[tokio::test]
async fn onboard_gear_delivers_the_imported_parts_on_the_user_stream() -> TbResult<()> {
    init_test_config_once();
    begin_test();
    queue(
        "/athlete/a1/gear",
        &format!("[{}]", gear_json("g1", "Bike")),
    );

    let user_id = UserId::from(9);
    // The status cell is shared so the test reads it back after the composite
    // moves into the source (the gear import leaves it pending).
    let status = Arc::new(Mutex::new(OnboardingStatus::Pending));
    let mut conn = MockProviderStore::new(status.clone());
    // No Strava row → the `provider_of` lookup resolves icu; the icu
    // import's athlete-id and token reads resolve the same row.
    conn.strava
        .expect_user_get_by_tbid()
        .returning(|_| Err(Error::NotFound("no strava user".into())));
    conn.icu
        .expect_user_get_by_tbid()
        .returning(move |_| Ok(icu_user(user_id, "a1", true)));
    // The part is not yet imported, so the import creates it; the read-back
    // returns the part the op reports.
    let mut facade = MockEntityFacade::<MockProviderStore>::new();
    facade
        .expect_part_by_source()
        .returning(|_s, _store| Ok(None));
    facade
        .expect_create_part()
        .returning(move |_n, _v, _m, _w, _s, _p, _u, _store| {
            Ok(part(
                PartId::from(12),
                user_id,
                1.into(),
                Some("icu:g1".to_string()),
            ))
        });
    let readback = part(
        PartId::from(12),
        user_id,
        1.into(),
        Some("icu:g1".to_string()),
    );
    let readback_rec = readback.clone();
    facade
        .expect_part()
        .returning(move |_id, _session, _store| Ok(readback_rec.clone()));

    let registry = Registry::new(
        GearSource::with_conns(vec![conn]),
        MockDomainFacade::<MockProviderStore>::new(),
        GearLane {
            facade: Arc::new(facade),
        },
        Duration::from_secs(60),
    );
    // The synthetic running executor stands in for the rider's live loop:
    // its frame channel is the user's SSE stream the frame must reach.
    let mut frames = registry
        .install_executor_for_test(user_id, ExecutorStatus::Running)
        .await;

    let summary = registry
        .onboard_gear(Box::new(mock_session(user_id)))
        .await?;

    // The frame: the created part, read back and upserted under its id, on
    // the user's personal stream (the session is personal — no shop, so the
    // delivery context routes the single push to the acting user).
    let frame = frames
        .try_recv()
        .expect("the gear-import frame rides the user's stream");
    assert_eq!(frame.parts.len(), 1, "one part rides the frame");
    assert_eq!(
        frame.parts.get(&PartId::from(12)),
        Some(&readback),
        "the frame carries the read-back part as an upsert entry"
    );
    // The forward answers the same Summary it delivered.
    assert_eq!(summary, frame, "the reply is the delivered frame");
    // The import ran over the provider HTTP (the icu arm).
    assert_eq!(requests(), vec!["/athlete/a1/gear".to_string()]);
    // The gear import leaves the status pending (the sync decision is next).
    assert_eq!(
        *status.lock().expect("the status cell is not poisoned"),
        OnboardingStatus::Pending,
        "the gear import leaves the status pending"
    );
    Ok(())
}
