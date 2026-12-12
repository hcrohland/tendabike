//! The registry suite: the direct-op forwards at the delivery seam (spec
//! #1131, ADR-0014) and the lifecycle the admin forwards drive. The
//! gear-import forward is the pin the onboarding spec asks of the first
//! forward that rides the delivery machinery: the op runs in the transaction
//! the registry owns, the transaction commits, and the op's `Summary` routes
//! through the core — the imported parts arrive on the user's personal SSE
//! stream as upsert entries of the frame (the route answers `204`; the
//! dialog's chips derive from the parts state, not from a response body).
//!
//! The executor drives the provider's direct ops through the `ProviderOps`
//! seam (the `DomainFacade` precedent, which lives in the provider layer):
//! the suite mocks the provider functions — never the provider crate's store
//! types. The op's internals (the guards, the in-transaction provider
//! resolve, the gear import over the provider HTTP) are the provider layer's
//! concern, verified against the provider store doubles in `tb_provider`'s
//! providerops suite.
//!
//! The webhook intake, the admin stat read and trigger, the per-user drain
//! trigger, the rescan, and the
//! shop-subscribe policy are pinned here: the delivery path — the
//! transaction, the per-user wake/spawn, the stream delivery — is the
//! registry's own control flow; the ops' behaviour is `tb_provider`'s. The
//! executor-seam suite keeps what only a real Postgres can prove.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use tb_provider::{MockProviderOps, Provider, ProviderActivityId, ProviderLane, ProviderService};

use super::ExecutorStatus;
use super::Registry;
use crate::domain::DomainService;
use crate::executor::executor_tests::{
    EmptyLane, FakeSource, MockConn, MockLane, SharedFacade, committing_conn, part_owned_by,
    shop_owned_by, summary_owned_by,
};
use crate::facade::{
    ActivityId, ApiWrite, CHAIN, Error, PartId, ShopId, Stat, Summary, TbResult, User, UserId,
    UserStat, mock_session, mock_session_admin, sample_purchase_date,
};
use crate::{DeliveryContext, DomainFacade, FramePusher, MockDomainFacade, TxnSource};

/// The bound for awaiting the registry's effects in a test: long enough for
/// a slow spawn, short enough that a wedged executor fails the test instead
/// of hanging the suite.
const TEST_TIMEOUT: Duration = Duration::from_secs(10);

/// Poll the registry's status map until the user's executor reports `want`
/// (bounded by [`TEST_TIMEOUT`]): the reap/respawn transitions are these
/// lifecycle tests' observables. The map's entry outlives a clean reap —
/// the watchdog records `Reaped` on the fate watch, it does not remove the
/// entry (only `stop_all` clears the map).
async fn wait_for_status<S, P, D>(reg: &Registry<S, P, D>, user: UserId, want: ExecutorStatus)
where
    S: TxnSource + Clone,
    P: ProviderLane<Store = S::Conn> + Clone + Send + Sync + 'static,
    D: DomainFacade<S::Conn> + Clone + Send + Sync + 'static,
{
    let deadline = tokio::time::Instant::now() + TEST_TIMEOUT;
    loop {
        if reg.status(user).await == Some(want) {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the executor must reach {want:?} in time"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The registry's gear-import forward (spec #1131): the provider op runs in
/// the registry's transaction (the ops seam serves the canned `Summary` the
/// op would return — the imported parts), the transaction commits, and the
/// parts ride the user's personal SSE stream as upsert entries of the frame
/// — the route answers `204`, so the frame is the only delivery surface the
/// dialog's chips see.
#[tokio::test]
async fn onboard_gear_delivers_the_imported_parts_on_the_user_stream() -> TbResult<()> {
    let user_id = UserId::from(9);
    // The provider-op seam: the gear import is canned — the op's `Summary`
    // carries the imported parts (the op's internals are the provider
    // layer's concern).
    let part = part_owned_by(user_id);
    let mut canned = Summary::default();
    canned.parts.upsert(part.clone());
    let mut ops = MockProviderOps::<MockConn>::new();
    ops.expect_onboard_gear()
        .withf(move |uid, _store| *uid == user_id)
        .times(1)
        .returning(move |_uid, _store| {
            let canned = canned.clone();
            Box::pin(async move { Ok(canned) })
        });
    // The transaction the forward owns: `begin` hands out the connection the
    // op works against (canned), `commit` closes it.
    let mut conn = MockConn::new();
    conn.expect_commit().returning(|| Ok(()));
    let registry = Registry::new(
        FakeSource::with(conn),
        MockDomainFacade::<MockConn>::new(),
        MockLane::new(),
        Arc::new(ops),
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

    // The frame: the imported part, upserted under its id, on the user's
    // personal stream (the session is personal — no shop, so the delivery
    // context routes the single push to the acting user).
    let frame = frames
        .try_recv()
        .expect("the gear-import frame rides the user's stream");
    assert_eq!(frame.parts.len(), 1, "one part rides the frame");
    assert_eq!(
        frame.parts.get(&PartId::from(1)),
        Some(&part),
        "the frame carries the imported part as an upsert entry"
    );
    // The forward answers the same Summary it delivered.
    assert_eq!(summary, frame, "the reply is the delivered frame");
    Ok(())
}

/// The webhook intake forward (ADR-0014): the ops seam runs the intake in
/// the registry's transaction (the queue insert and the wake list are
/// canned — the op's internals are the provider layer's concern), the
/// transaction commits, and the forward answers `Ok`. The per-queued-user
/// wake is a pure signal (the core's `wake` pins its semantics); the DB
/// queue is the source of truth, so the wake never gates the delivery.
#[tokio::test]
async fn accept_event_runs_the_intake_in_a_transaction() -> TbResult<()> {
    // The webhook's provider, derived through the provider layer's typed
    // id — the crate never names a provider variant (ADR-0014: the
    // `Provider` enum is the opaque interface the route's webhook path
    // carries), and the forward passes it through untouched.
    let provider = Provider::try_from(
        ProviderActivityId::try_from(ActivityId::from("strava:12345"))
            .expect("a strava-prefixed activity id"),
    )
    .expect("the provider from its typed id");
    let mut ops = MockProviderOps::<MockConn>::new();
    ops.expect_accept_event()
        .withf(move |got, _body, _store| *got == provider)
        .times(1)
        .returning(|_provider, _body, _store| Box::pin(async { Ok(vec![UserId::from(9)]) }));
    // The transaction the forward owns: `commit` closes it, exactly once.
    let mut conn = MockConn::new();
    conn.expect_commit().times(1).returning(|| Ok(()));
    let registry = Registry::new(
        FakeSource::with(conn),
        MockDomainFacade::<MockConn>::new(),
        MockLane::new(),
        Arc::new(ops),
        Duration::from_secs(60),
    );

    let body = r#"{"object_type":"activity","object_id":7,"aspect_type":"create","updates":{},"owner_id":42,"subscription_id":0,"event_time":100}"#;
    registry.accept_event(provider, body).await?;
    Ok(())
}

/// The admin stat read forward (spec #558 §3.3): the ops seam runs the
/// provider-agnostic `all_stats` op in the registry's transaction (the rows
/// are canned — the op's internals are the provider layer's concern), the
/// transaction commits, and the op's rows are the forward's answer. The
/// read is not the admin's own lane: it rides the ops seam like every other
/// direct op.
#[tokio::test]
async fn all_stats_returns_the_ops_seams_rows() -> TbResult<()> {
    let mut ops = MockProviderOps::<MockConn>::new();
    ops.expect_all_stats().times(1).returning(|_store| {
        Box::pin(async {
            Ok(vec![UserStat {
                stat: Stat::new(User {
                    id: UserId::from(7),
                    name: "n".to_string(),
                    firstname: "f".to_string(),
                    avatar: None,
                    is_admin: false,
                }),
                events: 3,
                disabled: false,
                provider: "strava".to_string(),
            }])
        })
    });
    let mut conn = MockConn::new();
    conn.expect_commit().times(1).returning(|| Ok(()));
    let registry = Registry::new(
        FakeSource::with(conn),
        MockDomainFacade::<MockConn>::new(),
        MockLane::new(),
        Arc::new(ops),
        Duration::from_secs(60),
    );

    let stats =
        DomainService::all_stats(&registry, Box::new(mock_session(UserId::from(1)))).await?;

    assert_eq!(stats.len(), 1, "the op's row rides the forward");
    assert_eq!(stats[0].provider, "strava");
    assert_eq!(stats[0].events, 3);
    assert!(!stats[0].disabled);
    assert_eq!(stats[0].stat.user.id, UserId::from(7));
    Ok(())
}

/// The admin rescan forward (spec #558 §5.2): one transaction — the domain
/// facade's `rescan_all` (canned) — then `stop_all`: the live executor is
/// aborted (the watchdog records `Dead` on the abort `JoinError`), its frame
/// channel closed, so the open stream ends (the client's native reconnect +
/// catch-up snapshot re-hydrates it).
#[tokio::test]
async fn rescan_stops_the_executors() -> TbResult<()> {
    // The rescan's transaction and the spawned executor's first probe both
    // begin on the fake source — either conn serves either (both commit).
    let source = FakeSource::with_conns(vec![committing_conn(), committing_conn()]);
    let mut facade = MockDomainFacade::<MockConn>::new();
    facade
        .expect_rescan_all()
        .times(1)
        .returning(|_store| Box::pin(async { Ok(()) }));
    let registry = Registry::new(
        source,
        facade,
        EmptyLane::new(),
        Arc::new(MockProviderOps::<MockConn>::new()),
        Duration::from_secs(3600),
    );
    // Subscribe: spawns the executor and attaches the stream the rescan
    // must close.
    let (mut frames, status) = registry
        .subscribe(Box::new(mock_session(UserId::from(1))))
        .await
        .expect("subscribing");

    let outcome = tokio::time::timeout(
        TEST_TIMEOUT,
        DomainService::rescan(&registry, Box::new(mock_session(UserId::from(1)))),
    )
    .await
    .expect("the rescan must finish in time");
    outcome.expect("the rescan must succeed");

    // The executor is dead (the abort's watchdog recorded it on the fate
    // watch — the registry's own map is cleared by `stop_all`).
    let deadline = tokio::time::Instant::now() + TEST_TIMEOUT;
    loop {
        if *status.borrow() == ExecutorStatus::Dead {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the aborted executor must record Dead"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // The frame channel is closed: the open stream ends (the recv's own
    // `Err(Closed)` — all senders dropped by the abort + map clear).
    let recv = tokio::time::timeout(TEST_TIMEOUT, frames.recv())
        .await
        .expect("the close must be observed in time");
    assert!(recv.is_err(), "the rescan must close the frame channel");
    Ok(())
}

/// The admin trigger forward (spec #558 §5.2/§8): one transaction — the
/// ops seam's `sync_users` (canned: two users queued) — then, per queued
/// user, the executor is spawned (a no-op if already running) and woken.
/// The DB-free witness: both queued users' executors are running afterwards
/// (the spawn is the forward's delivery; the wake's signal semantics are the
/// core's, and the queue drain itself is the loop's + the DB's).
#[tokio::test]
async fn trigger_processing_spawns_an_executor_per_queued_user() -> TbResult<()> {
    let mut ops = MockProviderOps::<MockConn>::new();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen_rec = seen.clone();
    ops.expect_sync_users()
        .times(1)
        .returning(move |_session, user_id, time, _store| {
            seen_rec.lock().unwrap().push((user_id, time));
            Box::pin(async { Ok(vec![UserId::from(1), UserId::from(2)]) })
        });
    // The forward's transaction; the spawned executors' probes find no
    // connection (the DB-down corner) and park in the backoff — `Running`.
    let mut conn = MockConn::new();
    conn.expect_commit().times(1).returning(|| Ok(()));
    let registry = Registry::new(
        FakeSource::with(conn),
        MockDomainFacade::<MockConn>::new(),
        MockLane::new(),
        Arc::new(ops),
        Duration::from_secs(3600),
    );

    DomainService::trigger_processing(
        &registry,
        Box::new(mock_session_admin(UserId::from(1))),
        None,
        200,
    )
    .await?;

    // The forward spawned an executor per queued user.
    wait_for_status(&registry, UserId::from(1), ExecutorStatus::Running).await;
    wait_for_status(&registry, UserId::from(2), ExecutorStatus::Running).await;
    // The trigger was the admin's all-users trigger at the given time.
    assert_eq!(*seen.lock().unwrap(), vec![(None, 200)]);
    Ok(())
}

/// The admin's per-user drain trigger: `process_queue` is pure
/// executor-lifecycle work — it spawns the user's executor (a no-op if it is
/// already running) so pending events drain even for an offline user, and it
/// performs zero queue writes: the ops seam is untouched (the bare
/// `MockProviderOps` panics on any call), and no transaction is opened.
#[tokio::test]
async fn process_queue_spawns_the_executor_without_queue_writes() -> TbResult<()> {
    let user_id = UserId::from(4);
    // The ops seam carries no expectations: any queue write on the op's
    // path would panic. The spawned executor's probe finds no connection
    // (the DB-down corner) and parks in the backoff — `Running`.
    let registry = Registry::new(
        FakeSource::with(MockConn::new()),
        MockDomainFacade::<MockConn>::new(),
        MockLane::new(),
        Arc::new(MockProviderOps::<MockConn>::new()),
        Duration::from_secs(3600),
    );

    DomainService::process_queue(
        &registry,
        Box::new(mock_session_admin(UserId::from(1))),
        user_id,
    )
    .await?;

    wait_for_status(&registry, user_id, ExecutorStatus::Running).await;
    Ok(())
}

/// The op's defense-in-depth admin check: a non-admin session is `Forbidden`
/// and no executor is spawned — the web guard is the first gate, the op
/// re-checks the acting session's admin flag.
#[tokio::test]
async fn process_queue_forbids_a_non_admin() -> TbResult<()> {
    let registry = Registry::new(
        FakeSource::with(MockConn::new()),
        MockDomainFacade::<MockConn>::new(),
        MockLane::new(),
        Arc::new(MockProviderOps::<MockConn>::new()),
        Duration::from_secs(3600),
    );

    let err = DomainService::process_queue(
        &registry,
        Box::new(mock_session(UserId::from(2))),
        UserId::from(4),
    )
    .await
    .expect_err("a non-admin's trigger must be forbidden");
    assert!(
        matches!(err, Error::Forbidden(_)),
        "the non-admin's trigger is forbidden: {err:?}"
    );
    // Nothing was spawned: no executor exists for the target user.
    assert_eq!(
        registry.status(UserId::from(4)).await,
        None,
        "the forbidden trigger spawns nothing"
    );
    Ok(())
}

/// The shop-subscribe policy (spec #517): the `subscribe_shop` ownership
/// gate — a non-owner's connect is `Forbidden` (the ownership read is the
/// domain facade's, canned; its SQL is the store seam's concern), the
/// owner's connect returns a stream receiver, and a shop-context `deliver`
/// reaches the open shop stream.
#[tokio::test]
async fn shop_subscribe_policy() -> TbResult<()> {
    let shop = ShopId::from(7);
    let mut facade = MockDomainFacade::<MockConn>::new();
    // (a) The non-owner: the ownership read is `Forbidden`.
    facade
        .expect_check_owner()
        .withf(|_shop, user, _store| *user == UserId::from(2))
        .times(1)
        .returning(|_shop, _user, _store| {
            Box::pin(async { Err(Error::Forbidden("not the owner".to_string())) })
        });
    // (b) The owner: the ownership read passes.
    facade
        .expect_check_owner()
        .withf(|_shop, user, _store| *user == UserId::from(1))
        .times(1)
        .returning(|_shop, _user, _store| Box::pin(async { Ok(shop_owned_by(UserId::from(1))) }));
    // The non-owner's transaction hands out a connection the gate drops
    // uncommitted; the owner's commits.
    let source = FakeSource::with_conns(vec![MockConn::new(), committing_conn()]);
    let registry = Registry::new(
        source,
        facade,
        MockLane::new(),
        Arc::new(MockProviderOps::<MockConn>::new()),
        Duration::from_secs(60),
    );

    // (a) A non-owner is forbidden: no shop channel is opened.
    let err = DomainService::subscribe_shop(&registry, UserId::from(2), shop)
        .await
        .expect_err("a non-owner's subscribe must be forbidden");
    assert!(
        matches!(err, Error::Forbidden(_)),
        "the non-owner's subscribe must be Forbidden, got {err:?}"
    );
    assert!(
        !registry.shop_open(shop).await,
        "a forbidden connect opens no shop channel"
    );

    // (b) The owner subscribes and receives a stream receiver.
    let mut rx = DomainService::subscribe_shop(&registry, UserId::from(1), shop)
        .await
        .expect("the owner can subscribe");

    // (c) A shop-context delivery reaches the open shop stream (the facade
    // delegates the routing to the core).
    let summary = summary_owned_by(UserId::from(1));
    registry
        .deliver(
            DeliveryContext {
                user_id: UserId::from(1),
                shop: Some(shop),
                part_owner: None,
            },
            summary.clone(),
        )
        .await;
    let got = tokio::time::timeout(TEST_TIMEOUT, rx.recv())
        .await
        .expect("the shop stream must deliver in time")
        .expect("the shop stream must not end");
    assert_eq!(got, summary);
    Ok(())
}

/// The stream survives the executor's reap (spec #558 §4.5, amended —
/// #446): a stream-less (write-only) spawn reaps as soon as its work is
/// done — no streams attached is the only reap rule — and a stream
/// connecting to the reaped executor respawns it and settles: the stream
/// stays alive and a later frame is forwarded (no further reap: the
/// attached stream keeps the executor alive).
#[tokio::test]
async fn stream_survives_executor_reap() -> TbResult<()> {
    // The write's transaction and the probes before and after the reap.
    let source = FakeSource::with_conns((0..8).map(|_| committing_conn()).collect());
    let mut facade = MockDomainFacade::<MockConn>::new();
    // The write's domain outcome (canned — the domain's concern).
    facade
        .expect_exec()
        .times(1)
        .returning(|_w, _s, _st| Box::pin(async { Ok(Summary::default()) }));
    let registry = Registry::new(
        source,
        SharedFacade::new(facade),
        EmptyLane::new(),
        Arc::new(MockProviderOps::<MockConn>::new()),
        Duration::from_millis(300),
    );
    let user = UserId::from(1);

    // A write-only spawn: no stream attached, so the executor reaps as soon
    // as its work is done (the no-streams rule — the first idle cycle
    // sleeps, the second reaps).
    registry
        .write(
            Box::new(mock_session(user)),
            ApiWrite::PartCreate {
                name: "Seam Reap".to_string(),
                vendor: "Shimano".to_string(),
                model: "CN-HG62".to_string(),
                what: CHAIN,
                purchase: sample_purchase_date(),
            },
        )
        .await
        .expect("the write must succeed");
    wait_for_status(&registry, user, ExecutorStatus::Reaped).await;

    // The stream connects to the reaped executor: the connect respawns it
    // and settles — the stream stays alive and a later frame is forwarded
    // (no further reap: the attached stream keeps the executor alive).
    let (mut frames, _status) = registry
        .subscribe(Box::new(mock_session(user)))
        .await
        .expect("subscribing");
    wait_for_status(&registry, user, ExecutorStatus::Running).await;
    registry.send_frame(user, Summary::default()).await;
    let frame = tokio::time::timeout(TEST_TIMEOUT, frames.recv())
        .await
        .expect("the stream must stay open after the respawn")
        .expect("the stream must not end while a stream is attached");
    assert_eq!(frame, Summary::default());
    Ok(())
}
