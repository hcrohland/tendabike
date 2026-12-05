// This file is part of TendaBike.
//
// TendaBike is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published
// by the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// TendaBike is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with TendaBike. If not, see <https://www.gnu.org/licenses/>.

//! The per-user executor loop integration suite.
//!
//! Drives the real executor loop — `tb_exec::LoopContext` over the real
//! `DbPool` (`TxnSource`/`Txn` implemented on the live `SqlxConn`, the seam
//! the web layer will use) — against real Postgres, with a stubbed
//! `Session`: the loop's transaction lifecycle is what this suite verifies.
//!
//! What the eight seam tests verify, end to end on the live adapter:
//!
//! - an **API write** travels the in-memory channel, runs in one live
//!   transaction, commits, resolves the route's oneshot — and the row is
//!   visible to a fresh connection afterwards;
//! - a **read as a message** travels the in-memory channel, runs in one live
//!   loop-owned transaction (read-only within it by spec #558 §3.6),
//!   resolves the route's oneshot with the `ReadOutcome`, and pushes **no**
//!   stream frame;
//! - a **read enqueued after a write** sees that write (FIFO total order
//!   per user, spec #558 §3.2) — the write's committed row is in the
//!   read's `ReadOutcome`;
//! - an **onboarding gear import** (`UserOnboardingGear`, the first step) runs
//!   the provider's gear import in one live loop-owned transaction and commits
//!   — the created part row is visible to a fresh connection, and the oneshot
//!   carries the discovered gear items — and a `User` read enqueued after it
//!   (FIFO) sees the committed row;
//! - an **onboarding activity sync** (`UserOnboardingSync`, the second step)
//!   runs the provider's `insert_sync` (the queued activity sync, no gear
//!   import) in one live loop-owned transaction and commits — the queue row is
//!   committed with the domain half (spec #829);
//! - a **queued Strava `Stop`** past its expiry is dropped by the queue
//!   probe's housekeeping (committed by the probe) and the queue is empty
//!   afterwards;
//! - an **idle loop** with nothing queued and no streams attached reaps:
//!   `run` returns `Ok` (the web layer's respawn signal), not a hang;
//! - a **failed write** rolls its transaction back (no partial row),
//!   resolves the oneshot with the domain error, and the loop keeps going
//!   until it reaps.
//!
//! ## The scratch database this suite uses
//!
//! The suite is ignored by default (`-- --include-ignored` runs it) and
//! fails loudly whenever it cannot run, exactly like the store seam suite
//! (`store_seam.rs`): without `SCRATCH_DATABASE_URL` every test fails with
//! the no-URL message, and a scratch database that cannot be prepared fails
//! every test with the one root-cause string.
//!
//! One deliberate difference: the suite works on a **suffixed** scratch
//! database (`<scratch>_exec`), not the seam suite's — cargo runs test
//! binaries in parallel, and each suite's one-time setup force-drops the
//! database its URL names, so two suites on one URL would drop each
//! other's database out from under the run. The lifecycle is otherwise
//! shared through `tb_sqlx::scratch` (the same canary, the same
//! one-time setup, the same lock).
//!
//! The per-test reset differs as well, and for a reason: the seam suite
//! rolls every test back, so a sequence reset is the whole cleanup; the
//! executor loop **commits** its messages, and a committed row outlives the
//! test. Each test therefore starts from a truncated-and-re-seeded scratch
//! database (`tb_sqlx::scratch::fresh_fixture`), the same state the unit
//! tests see.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use tb_domain::test_support::{
    mock_session, mock_session_admin, mock_session_with_shop, part_type_ids::CHAIN, sole_live,
};
use tb_domain::{
    ApiRead, ApiWrite, Part, PartId, ReadOutcome, ShopId, Summary, UsageId, UserId, WriteOutcome,
};
use tb_exec::{
    DeliveryContext, DetachedBegin, DomainFacadeImpl, ExecutorStatus, FramePusher, LoopContext,
    Registry, Request, RequestReceiver, ServiceApi, request_channel,
};
use tb_provider::Provider;
use tb_provider::ProviderLane;
use tb_provider::ProviderService;
use tb_provider::icu::IcuSpec;
use tb_provider::strava::StravaSpec;
use tb_provider::strava::event::Event as StravaEvent;
use tb_provider::strava::{
    StravaId,
    test_support::{canned_strava, seed_token_cache},
};
use tb_provider::{EntityFacadeImpl, ProviderLaneImpl, UnifiedLaneImpl};
use tb_sqlx::scratch::{
    LOCK, NO_SCRATCH_URL, SETUP, SETUP_STEP_TIMEOUT, Setup, build_workshop_store, fresh_fixture,
    pool, setup, suffixed_scratch_url,
};
use tb_sqlx::{DbPool, SNAPSHOT_JSON, SqlxConn};
use time::macros::datetime;
use tokio::sync::{MutexGuard, Notify, broadcast};

/// Initialize the provider config once for the seam test process, with
/// placeholder credentials (the token revocation fails, and the ops under
/// test treat that as non-fatal).
fn init_provider_config_once() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        tb_provider::init(tb_provider::ProviderConfig {
            strava_client_id: Some("seam".to_string()),
            strava_client_secret: Some("seam".to_string()),
            strava_redirect_url: "http://localhost:8000/strava/token".to_string(),
            icu_client_id: Some("seam".to_string()),
            icu_client_secret: Some("seam".to_string()),
            icu_redirect_url: "http://localhost:8000/icu/token".to_string(),
            icu_webhook_secret: String::new(),
        });
    });
}

/// The database-name suffix this suite's scratch database carries: cargo
/// runs the `tb_sqlx` test binaries in parallel, and each suite's one-time
/// setup force-drops the database its URL names — a shared name would make
/// the suites drop each other's database out from under the run (see the
/// module docs).
const DB_SUFFIX: &str = "_exec";

/// A no-op `FramePusher`: the seam tests assert on database state and the
/// oneshot replies, not on the pusher's delivery — the loop's delivery
/// intent is unit-tested with the `RecordingPusher` double (spec #706).
struct NoopPusher;

#[async_trait::async_trait]
impl FramePusher for NoopPusher {
    async fn deliver(&self, _context: DeliveryContext, _summary: Summary) {}
}

/// The bound for awaiting the loop or one of its effects in a test: long
/// enough for a slow scratch database, short enough that a wedged loop
/// fails the test instead of hanging the suite.
const TEST_TIMEOUT: Duration = Duration::from_secs(10);

/// The loop's queue re-probe cadence in the tests (spec §4.4, amended —
/// #446): the reaps the tests assert come from the no-streams rule
/// (immediate once the work is done), so this only sets how often an idle
/// loop with streams attached re-probes the queue — long enough that a
/// healthy loop never re-probes mid-message.
const IDLE_TIMEOUT: Duration = Duration::from_millis(300);

/// One seam test's loop: the same single construction path production uses
/// — a context over the live pool (the seam's `TxnSource`/`Txn` on the
/// `SqlxConn`), driven by its request channel. The pusher is a no-op (the
/// suite asserts on database state and oneshot replies, not on delivery),
/// and the wake signal is never fired (the queue is read on the loop's own
/// cadence).
fn loop_ctx(
    pool: DbPool,
    frames: broadcast::Sender<Summary>,
    events: broadcast::Sender<StravaEvent>,
    rx: RequestReceiver,
    user: UserId,
) -> impl std::future::Future<Output = tb_domain::TbResult<()>> {
    LoopContext::new(
        DetachedBegin::new(pool),
        DomainFacadeImpl,
        user,
        frames,
        Box::new(NoopPusher),
        ProviderLaneImpl::<StravaSpec, _>::new(EntityFacadeImpl),
        events,
        IDLE_TIMEOUT,
        Arc::new(Notify::new()),
    )
    .run(rx)
}

/// The in-memory suite's session identity: the fixture's one user and its
/// Strava id (the same pair the seam suite and the `tb_provider::strava` tests use).
fn test_identity() -> (UserId, StravaId) {
    (UserId::from(1), StravaId::from(42))
}

/// Postgres's "there is already a transaction in progress" notices
/// captured by the suite's logger (sqlx surfaces server notices through
/// the `log` crate, target `sqlx::postgres::notice`): the signal of the
/// cancelled-begin pool-poisoning bug, asserted on by
/// `request_burst_does_not_fire_transaction_notice`.
static NOTICES: AtomicUsize = AtomicUsize::new(0);

struct NoticeCapture;

impl log::Log for NoticeCapture {
    fn enabled(&self, _metadata: &log::Metadata) -> bool {
        true
    }
    fn log(&self, record: &log::Record) {
        if record.target() == "sqlx::postgres::notice"
            && record.args().to_string().contains("already a transaction")
        {
            NOTICES.fetch_add(1, Ordering::SeqCst);
        }
    }
    fn flush(&self) {}
}

/// Install the notice-capture logger (process-global: the first call wins,
/// the rest are no-ops). Called from `ready()`, so it is installed before
/// any test in this binary asserts on the counter. It captures nothing but
/// the notice, so the other tests' logging behavior is unchanged.
fn install_notice_capture() {
    let _ = log::set_logger(&NoticeCapture);
    log::set_max_level(log::LevelFilter::Warn);
}

/// One test's hold on the scratch database: a pool for the test's runtime
/// plus the run's lock. The lock is held for the whole test (declared last
/// so it drops last): the tests serialize on the database, so a run is
/// deterministic regardless of the harness's test-parallelism, and the
/// committed rows one test left behind cannot reach another — the next
/// test's `fresh_fixture` runs under the same lock.
struct ExecSeam {
    /// Declared first so it is dropped first: the pool's connections return
    /// to the scratch database while the lock below is still held.
    pool: DbPool,
    /// Declared last so it is dropped last: the lock stays held while this
    /// test's pool is torn down.
    _lock: MutexGuard<'static, ()>,
}

/// Open one test's seam: take the run's lock, wait for this suite's
/// one-time setup (the suffixed scratch database), build this test's pool,
/// and reset the database to the pristine fixture (truncate + re-seed +
/// re-point the sequences — the committed-write model's per-test cleanup;
/// the seam suite's rolled-back model only needs the sequence reset).
///
/// Also initializes the provider config (the `Once` makes it idempotent):
/// the direct ops and the lane's `process` read the enabled set
/// (ADR-0016), and the tests run in parallel — an uninitialized config
/// would panic whichever test reaches the provider layer first.
async fn ready() -> ExecSeam {
    let _lock = LOCK.lock().await;
    init_provider_config_once();
    install_notice_capture();
    let url = match suffixed_scratch_url(DB_SUFFIX) {
        Some(url) => url,
        None => panic!("{NO_SCRATCH_URL}"),
    };
    // The fixture builder seeds the scratch database from the `StoreSnapshot`
    // fixture and returns a `Store` over that Postgres connection. The
    // executor suite drops the transaction (it drives the loop over its own
    // pool) but the builder's one-time setup (create, migrate, seed) is what
    // the suite's pool is based on.
    build_workshop_store(Some(DB_SUFFIX))
        .await
        .expect("the executor scratch database could not be prepared");
    let pool = pool(&url)
        .await
        .expect("the scratch database pool could not be built");
    fresh_fixture(&pool)
        .await
        .expect("re-seeding the fixture failed");
    // The loop's Strava path (gear hydration, sync, deauthorize) reads its
    // token from the `TokenCache` (spec #602): seed it with a warm token so
    // the seam never forces a real refresh (which needs Strava credentials
    // the CI runner doesn't have, and would poison the process-wide client).
    let (user, strava) = test_identity();
    seed_token_cache(user, strava, "test-access-token");
    ExecSeam { pool, _lock }
}

// ---------------------------------------------------------------------------
// Availability
// ---------------------------------------------------------------------------

/// The `database_is_reachable` canary's body: under the lock, wait for this
/// suite's one-time setup of its scratch database — or fail loudly with the
/// suite's unified root-cause string (an unconfigured URL, or the setup's
/// error). The bound makes a blackholed endpoint fail in seconds instead of
/// burning the pool's acquire timeout per test.
async fn canary(url: Option<String>) {
    let Some(url) = url else {
        panic!("{NO_SCRATCH_URL}");
    };
    // Under the lock, like the other tests: the one-time setup runs exactly
    // once per run, and the canary is where its failure is reported. The
    // guard's only use of the lock is to hold it for the setup, hence the
    // underscore.
    let _lock = LOCK.lock().await;
    let outcome = tokio::time::timeout(SETUP_STEP_TIMEOUT, SETUP.get_or_init(|| setup(&url))).await;
    match outcome {
        Ok(Setup::Ready(_)) => {}
        Ok(Setup::Failed(err)) => panic!(
            "SCRATCH_DATABASE_URL is set ({url}) but the scratch database could \
             not be prepared: {err}"
        ),
        Err(_) => panic!(
            "SCRATCH_DATABASE_URL is set ({url}) but the scratch database could \
             not be prepared: it did not become ready within {SETUP_STEP_TIMEOUT:?} — \
             is the Postgres service running?"
        ),
    }
}

/// The named canary, mirroring the store seam suite's: whenever the suite
/// runs, this suite's scratch database must actually be preparable. With no
/// `SCRATCH_DATABASE_URL` — a local machine without a scratch database — it
/// fails with the no-URL message like the other tests; the `#[ignore]`
/// attribute keeps it out of plain runs.
#[tokio::test]
#[ignore]
async fn database_is_reachable() {
    canary(suffixed_scratch_url(DB_SUFFIX)).await;
}

// ---------------------------------------------------------------------------
// The seam tests
// ---------------------------------------------------------------------------

/// An API write end to end on the live adapter: the channel's request runs
/// in one live transaction, commits, resolves the route's oneshot with the
/// write's outcome (the `Summary`), and the row is visible to a fresh
/// connection afterwards. The idle loop then reaps and `run` returns `Ok`.
#[tokio::test]
#[ignore]
async fn api_write_end_to_end() {
    let seam = ready().await;
    seed_strava_user(&seam.pool, false).await;
    let (tx, rx) = request_channel();
    let (frames, frame_rx) = broadcast::channel(16);
    let (events, _events_rx) = broadcast::channel(16);
    let (request, reply) = Request::new_write(
        Box::new(mock_session(UserId::from(1))),
        ApiWrite::PartCreate {
            name: "Seam Chain".to_string(),
            vendor: "Shimano".to_string(),
            model: "CN-HG62".to_string(),
            what: CHAIN,
            purchase: datetime!(2024-01-01 00:00 UTC),
        },
    );
    tx.send(request).expect("the channel is open");

    let mut loop_task = tokio::spawn(loop_ctx(
        seam.pool.clone(),
        frames,
        events,
        rx,
        UserId::from(1),
    ));

    // The route's oneshot resolves with the write's outcome; the part
    // write's `Summary` is the frame the loop delivers through the pusher
    // (the suite's `NoopPusher` is a no-op: the delivery's targets are the
    // unit tests' concern, not the seam's).
    let outcome = tokio::time::timeout(TEST_TIMEOUT, reply)
        .await
        .expect("the route's reply must resolve in time")
        .expect("the loop must resolve the oneshot, not drop it")
        .expect("the part write must succeed");
    let summary = outcome.summary().clone();
    assert_eq!(summary.parts.len(), 1);
    let part = sole_live(&summary.parts);
    assert_eq!(part.name, "Seam Chain");
    assert_eq!(part.owner, test_identity().0);

    // No streams left attached: the no-streams rule is the only reap rule
    // (spec §4.4, amended — #446), so the loop's reap needs the receiver
    // gone.
    drop(frame_rx);

    // A fresh connection sees the committed row.
    let mut conn = seam.pool.begin().await.expect("a fresh connection");
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM parts WHERE name = 'Seam Chain'")
        .fetch_one(&mut **conn)
        .await
        .expect("reading back the committed part");
    assert_eq!(n, 1, "the write's row must be committed");

    // Idle and unclaimed, the loop reaps and `run` returns `Ok`.
    drop(conn);
    let outcome = tokio::time::timeout(TEST_TIMEOUT, &mut loop_task)
        .await
        .expect("the idle loop must reap in time")
        .expect("the loop must not panic");
    outcome.expect("a reaped loop returns Ok");
}

/// An idle loop — empty queue, closed channel, no streams attached —
/// reaps: `run` returns `Ok` promptly (the web layer respawns on it), not
/// a hang and not an error.
#[tokio::test]
#[ignore]
async fn idle_loop_reclaims() {
    let seam = ready().await;
    seed_strava_user(&seam.pool, false).await;
    let (_tx, rx) = request_channel();
    let (frames, _frame_rx) = broadcast::channel(8);
    let (events, _events_rx) = broadcast::channel(8);
    // No streams attached: the frame receiver must not outlive the loop, or
    // the no-streams reap rule (spec §4.4, amended — #446) never fires.
    drop(_frame_rx);
    let started = std::time::Instant::now();
    let outcome = tokio::time::timeout(
        TEST_TIMEOUT,
        loop_ctx(seam.pool.clone(), frames, events, rx, UserId::from(1)),
    )
    .await
    .expect("an idle loop must reap in time");
    outcome.expect("a reaped loop returns Ok");
    // The reap came from the no-streams rule (the first idle cycle, spec
    // §4.4, amended — #446) — certainly far under the test bound.
    assert!(
        started.elapsed() < TEST_TIMEOUT,
        "the reap must not take the whole test bound"
    );
}

/// A read as a message end to end on the live adapter (spec #558 §3.6/§8):
/// the `Request::Read` travels the in-memory channel, runs in one live
/// loop-owned transaction (read-only within it by spec), resolves the
/// route's oneshot with the `ReadOutcome`, and pushes **no** stream frame
/// (a read produces no `Summary`). The idle loop then reaps and `run`
/// returns `Ok`.
#[tokio::test]
#[ignore]
async fn read_as_message_round_trip() {
    let seam = ready().await;
    seed_strava_user(&seam.pool, false).await;
    let (tx, rx) = request_channel();
    let (frames, mut frame_rx) = broadcast::channel(16);
    let (events, _events_rx) = broadcast::channel(16);
    let (request, reply) =
        Request::new_read(Box::new(mock_session(UserId::from(1))), ApiRead::User);
    tx.send(request).expect("the channel is open");

    let mut loop_task = tokio::spawn(loop_ctx(
        seam.pool.clone(),
        frames,
        events,
        rx,
        UserId::from(1),
    ));

    // The route's oneshot resolves with the read's data — the unified user
    // read (spec #558 §3.5): the fixture's full state.
    let outcome = tokio::time::timeout(TEST_TIMEOUT, reply)
        .await
        .expect("the route's reply must resolve in time")
        .expect("the loop must resolve the oneshot, not drop it")
        .expect("the user read must succeed");
    let ReadOutcome::User(state) = outcome else {
        panic!("the User read returns the UserState composite");
    };
    assert_eq!(state.user.id, test_identity().0);
    assert_eq!(state.summary.parts.len(), 25, "the fixture's full state");

    // A read pushes no frame (spec #558 §3.6): the reply resolved after the
    // loop's committed read, so any frame would already be in the channel.
    assert!(
        frame_rx.try_recv().is_err(),
        "a read must push no stream frame"
    );

    // No streams left attached: the no-streams rule is the only reap rule
    // (spec §4.4, amended — #446), so the loop's reap needs the receiver
    // gone.
    drop(frame_rx);
    let outcome = tokio::time::timeout(TEST_TIMEOUT, &mut loop_task)
        .await
        .expect("the idle loop must reap in time")
        .expect("the loop must not panic");
    outcome.expect("a reaped loop returns Ok");
}

/// The shop-scoping fix end to end on the live adapter: a `User` read whose
/// **request** session is in a shop context returns
/// only the shop's parts (not the user's whole state), even when the executor
/// was spawned in a personal context — and a personal read enqueued after it
/// returns the full state. The loop runs the read against the request's
/// session, not its spawn-time one.
#[tokio::test]
#[ignore]
async fn shop_context_read_is_scoped_to_the_request_session() {
    let seam = ready().await;
    seed_strava_user(&seam.pool, false).await;
    let shop = ShopId::from(1);
    // Seed a shop owned by the fixture user and register one of the fixture's
    // parts in it (the prepopulated fixture has no shops).
    {
        let mut conn = seam.pool.begin().await.expect("a transaction");
        sqlx::query(
            "INSERT INTO shops (id, owner, name, description) VALUES (1, 1, 'Seam Shop', '')",
        )
        .execute(&mut **conn)
        .await
        .expect("seeding the shop");
        sqlx::query("UPDATE parts SET shop = 1 WHERE id = (SELECT min(id) FROM parts)")
            .execute(&mut **conn)
            .await
            .expect("registering a part in the shop");
        conn.commit().await.expect("committing the seed");
    }

    let (tx, rx) = request_channel();
    let (frames, frame_rx) = broadcast::channel(16);
    let (events, _events_rx) = broadcast::channel(16);
    // The shop-context read, then a personal read — enqueued in order (FIFO).
    // Each carries its own acting session; the executor's spawn-time session
    // is personal.
    let (shop_read, shop_reply) = Request::new_read(
        Box::new(mock_session_with_shop(UserId::from(1), shop)),
        ApiRead::User,
    );
    tx.send(shop_read).expect("the channel is open");
    let (personal_read, personal_reply) =
        Request::new_read(Box::new(mock_session(UserId::from(1))), ApiRead::User);
    tx.send(personal_read).expect("the channel is open");

    let mut loop_task = tokio::spawn(loop_ctx(
        seam.pool.clone(),
        frames,
        events,
        rx,
        UserId::from(1),
    ));

    // The shop-context read is scoped to the shop's part (not the 25-part
    // fixture state) — the request's shop session scopes the read.
    let shop_state = tokio::time::timeout(TEST_TIMEOUT, shop_reply)
        .await
        .expect("the shop read's reply must resolve in time")
        .expect("the loop must resolve the oneshot, not drop it")
        .expect("the user read must succeed");
    let ReadOutcome::User(shop_state) = shop_state else {
        panic!("the User read returns the UserState composite");
    };
    assert_eq!(
        shop_state.summary.parts.len(),
        1,
        "the shop-context read is scoped to the shop's parts"
    );

    // The personal read (the request's personal session) returns the full
    // state — the sticky-shop case: a shop read before it must not leak in.
    let personal_state = tokio::time::timeout(TEST_TIMEOUT, personal_reply)
        .await
        .expect("the personal read's reply must resolve in time")
        .expect("the loop must resolve the oneshot, not drop it")
        .expect("the user read must succeed");
    let ReadOutcome::User(personal_state) = personal_state else {
        panic!("the User read returns the UserState composite");
    };
    assert_eq!(
        personal_state.summary.parts.len(),
        25,
        "the personal read returns the full state"
    );

    drop(frame_rx);
    let outcome = tokio::time::timeout(TEST_TIMEOUT, &mut loop_task)
        .await
        .expect("the idle loop must reap in time")
        .expect("the loop must not panic");
    outcome.expect("a reaped loop returns Ok");
}

/// The sticky-shop fix, read side, end to end: a
/// `User` read whose **request** session is personal returns the user's full
/// state — not a shop's subset — even when the user owns a shop with
/// registered parts. The loop is identity-only (a `user_id`, no shop), so the
/// read runs against the request's personal session alone.
#[tokio::test]
#[ignore]
async fn personal_read_returns_personal_data() {
    let seam = ready().await;
    seed_strava_user(&seam.pool, false).await;
    // Seed a shop owned by the fixture user and register one of the fixture's
    // parts in it (the prepopulated fixture has no shops).
    {
        let mut conn = seam.pool.begin().await.expect("a transaction");
        sqlx::query(
            "INSERT INTO shops (id, owner, name, description) VALUES (1, 1, 'Seam Shop', '')",
        )
        .execute(&mut **conn)
        .await
        .expect("seeding the shop");
        sqlx::query("UPDATE parts SET shop = 1 WHERE id = (SELECT min(id) FROM parts)")
            .execute(&mut **conn)
            .await
            .expect("registering a part in the shop");
        conn.commit().await.expect("committing the seed");
    }

    let (tx, rx) = request_channel();
    let (frames, frame_rx) = broadcast::channel(16);
    let (events, _events_rx) = broadcast::channel(16);
    // The personal read carries a personal (the request's) session.
    let (personal_read, personal_reply) =
        Request::new_read(Box::new(mock_session(UserId::from(1))), ApiRead::User);
    tx.send(personal_read).expect("the channel is open");

    // The loop is identity-only (a `user_id`, no shop): the read runs against
    // the request's personal session alone, so a shop context can't leak in.
    let mut loop_task = tokio::spawn(loop_ctx(
        seam.pool.clone(),
        frames,
        events,
        rx,
        UserId::from(1),
    ));

    // The personal read returns the FULL state — not the shop's one part —
    // even though the executor was spawned in the shop context.
    let personal_state = tokio::time::timeout(TEST_TIMEOUT, personal_reply)
        .await
        .expect("the personal read's reply must resolve in time")
        .expect("the loop must resolve the oneshot, not drop it")
        .expect("the user read must succeed");
    let ReadOutcome::User(personal_state) = personal_state else {
        panic!("the User read returns the UserState composite");
    };
    assert_eq!(
        personal_state.summary.parts.len(),
        25,
        "a personal read on a shop-spawned executor returns the full state"
    );

    drop(frame_rx);
    let outcome = tokio::time::timeout(TEST_TIMEOUT, &mut loop_task)
        .await
        .expect("the idle loop must reap in time")
        .expect("the loop must not panic");
    outcome.expect("a reaped loop returns Ok");
}

/// FIFO total order per user (spec #558 §3.2/§8): a read enqueued after a
/// write sees that write — the loop consumes the channel in order, so the
/// write's transaction commits before the read's `begin`, and the read's
/// `ReadOutcome` carries the written row.
#[tokio::test]
#[ignore]
async fn read_sees_every_earlier_write() {
    let seam = ready().await;
    seed_strava_user(&seam.pool, false).await;
    let (tx, rx) = request_channel();
    let (frames, frame_rx) = broadcast::channel(16);
    let (events, _events_rx) = broadcast::channel(16);
    // The write, then the read — enqueued in order before the loop starts
    // (the channel is the FIFO the loop consumes in order).
    let (write_request, write_reply) = Request::new_write(
        Box::new(mock_session(UserId::from(1))),
        ApiWrite::PartCreate {
            name: "Seam Chain".to_string(),
            vendor: "Shimano".to_string(),
            model: "CN-HG62".to_string(),
            what: CHAIN,
            purchase: datetime!(2024-01-01 00:00 UTC),
        },
    );
    tx.send(write_request).expect("the channel is open");
    let (read_request, read_reply) =
        Request::new_read(Box::new(mock_session(UserId::from(1))), ApiRead::User);
    tx.send(read_request).expect("the channel is open");

    let mut loop_task = tokio::spawn(loop_ctx(
        seam.pool.clone(),
        frames,
        events,
        rx,
        UserId::from(1),
    ));

    // The write commits first (its oneshot resolves with its `Summary`).
    let write_outcome = tokio::time::timeout(TEST_TIMEOUT, write_reply)
        .await
        .expect("the write's reply must resolve in time")
        .expect("the loop must resolve the write's oneshot")
        .expect("the part write must succeed");
    let written = sole_live(&write_outcome.summary().parts);

    // The read — enqueued after the write — sees the committed row.
    let read_outcome = tokio::time::timeout(TEST_TIMEOUT, read_reply)
        .await
        .expect("the read's reply must resolve in time")
        .expect("the loop must resolve the read's oneshot")
        .expect("the user read must succeed");
    let ReadOutcome::User(state) = read_outcome else {
        panic!("the User read returns the UserState composite");
    };
    // The fixture's 25 parts plus the write's — and the written part is in
    // the read's state, exactly as committed.
    assert_eq!(
        state.summary.parts.len(),
        26,
        "the read must see the earlier write"
    );
    assert_eq!(
        state.summary.parts.get(&written.id),
        Some(&written),
        "the read's state must carry the write's row"
    );

    drop(frame_rx);
    let outcome = tokio::time::timeout(TEST_TIMEOUT, &mut loop_task)
        .await
        .expect("the idle loop must reap in time")
        .expect("the loop must not panic");
    outcome.expect("a reaped loop returns Ok");
}

/// The onboarding gear import's store boundary end to end on the live adapter
/// (spec #829, the first step): the `UserOnboardingGear` write travels the
/// in-memory channel, runs the provider's gear import in one live loop-owned
/// transaction, and commits — the created part row (the fixture's 25 plus the
/// onboarding's) is visible to a fresh connection, and the oneshot carries the
/// discovered gear items. No activity sync is queued. The `User` read enqueued
/// after it (FIFO total order per user) sees the committed row.
#[tokio::test]
#[ignore]
async fn onboarding_gear_imports_gear_and_fifo_read() {
    let seam = ready().await;
    // The onboarding user's Strava row: the onboarding's gear import derives
    // the provider from the provider-internal user data (ADR-0014). The
    // fixture user is already completed, so the transition is driven on a
    // fresh, pending user the test mints itself.
    mint_onboarding_user(&seam.pool).await;
    // The offline seam: the onboarding's canned Strava gear (one `b-seam` bike
    // the fixture does not know) in the process-wide `CANNED_STRAVA` global —
    // the loop runs in a spawned task, so the thread-local map is the wrong
    // seam here.
    canned_strava("/athlete", r#"{"bikes":[{"id":"b-seam"}],"shoes":[]}"#);
    canned_strava(
        "/gear/b-seam",
        r#"{"id":"b-seam","name":"Seam Bike","brand_name":"SeamBrand","model_name":"SB1","frame_type":1}"#,
    );
    let (tx, rx) = request_channel();
    let (frames, frame_rx) = broadcast::channel(16);
    let (events, _events_rx) = broadcast::channel(16);
    // The onboarding gear import, then the snapshot read — enqueued in order
    // before the loop starts (the channel is the FIFO the loop consumes in
    // order).
    let (gear_request, gear_reply) = Request::new_write(
        Box::new(mock_session(UserId::from(2))),
        ApiWrite::UserOnboardingGear,
    );
    tx.send(gear_request).expect("the channel is open");
    let (read_request, read_reply) =
        Request::new_read(Box::new(mock_session(UserId::from(2))), ApiRead::User);
    tx.send(read_request).expect("the channel is open");

    let mut loop_task = tokio::spawn(loop_ctx(
        seam.pool.clone(),
        frames,
        events,
        rx,
        UserId::from(2),
    ));

    // The onboarding gear import commits: the oneshot resolves with the
    // onboarding outcome (the created gear items).
    let outcome = tokio::time::timeout(TEST_TIMEOUT, gear_reply)
        .await
        .expect("the gear reply must resolve in time")
        .expect("the loop must resolve the oneshot, not drop it")
        .expect("the onboarding gear import must succeed");
    let WriteOutcome::OnboardingGear { gear, .. } = outcome else {
        panic!("the onboarding gear import carries the OnboardingGear outcome");
    };
    assert_eq!(
        gear.len(),
        1,
        "the onboarding response lists the discovered gear"
    );
    assert_eq!(
        gear[0].name, "Seam Bike",
        "the gear item's name is the part's"
    );

    // The created part row is committed: the fixture's 25 parts plus the
    // onboarding's, visible to a fresh connection.
    let mut conn = seam.pool.raw().acquire().await.expect("a fresh connection");
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM parts")
        .fetch_one(&mut *conn)
        .await
        .expect("reading the parts table");
    assert_eq!(n, 26, "the onboarding's part row is committed (25 → 26)");
    drop(conn);

    // The read — enqueued after the onboarding gear import — sees the committed
    // row: the onboarding user's single part (the fixture's 25 belong to user 1).
    let read_outcome = tokio::time::timeout(TEST_TIMEOUT, read_reply)
        .await
        .expect("the read's reply must resolve in time")
        .expect("the loop must resolve the read's oneshot")
        .expect("the user read must succeed");
    let ReadOutcome::User(state) = read_outcome else {
        panic!("the User read returns the UserState composite");
    };
    assert_eq!(
        state.summary.parts.len(),
        1,
        "the FIFO read sees the onboarding user's committed gear"
    );

    drop(frame_rx);
    let outcome = tokio::time::timeout(TEST_TIMEOUT, &mut loop_task)
        .await
        .expect("the idle loop must reap in time")
        .expect("the loop must not panic");
    outcome.expect("a reaped loop returns Ok");
}

/// A failed write: the domain op errors, the transaction rolls back (no
/// partial row), the oneshot carries the domain error to the route, and
/// the loop keeps going until it reaps.
#[tokio::test]
#[ignore]
async fn failed_write_rolls_back_and_reclaims() {
    let seam = ready().await;
    seed_strava_user(&seam.pool, false).await;
    let fixture_parts: usize = serde_json::from_str::<tb_sqlx::StoreSnapshot>(SNAPSHOT_JSON)
        .expect("SNAPSHOT_JSON must be valid JSON")
        .parts
        .len();

    let (tx, rx) = request_channel();
    let (frames, _frame_rx) = broadcast::channel(8);
    let (events, _events_rx) = broadcast::channel(8);
    // No streams attached: the frame receiver must not outlive the loop, or
    // the no-streams reap rule (spec §4.4, amended — #446) never fires.
    drop(_frame_rx);
    // Deleting a part that does not exist: `NotFound` from the domain.
    let (request, reply) = Request::new_write(
        Box::new(mock_session(UserId::from(1))),
        ApiWrite::PartDelete {
            id: PartId::from(999_999),
        },
    );
    tx.send(request).expect("the channel is open");

    let mut loop_task = tokio::spawn(loop_ctx(
        seam.pool.clone(),
        frames,
        events,
        rx,
        UserId::from(1),
    ));

    // The route gets the domain error, not a 500 and not a hang.
    let err = tokio::time::timeout(TEST_TIMEOUT, reply)
        .await
        .expect("the route's reply must resolve in time")
        .expect("the loop must resolve the oneshot, not drop it")
        .expect_err("a delete of a missing part must fail");
    assert!(
        matches!(err, tb_domain::Error::NotFound(_)),
        "the route must receive the domain error, got {err:?}"
    );

    // Nothing was written: the rollback left the fixture exactly as the
    // per-test re-seed left it.
    let mut conn = seam.pool.begin().await.expect("a fresh connection");
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM parts")
        .fetch_one(&mut **conn)
        .await
        .expect("reading the parts table");
    assert_eq!(
        n as usize, fixture_parts,
        "a failed write must leave no partial row behind"
    );
    drop(conn);

    // The loop survived the failure and reaped.
    let outcome = tokio::time::timeout(TEST_TIMEOUT, &mut loop_task)
        .await
        .expect("the idle loop must reap in time")
        .expect("the loop must not panic");
    outcome.expect("a reaped loop returns Ok");
}

/// The onboarding activity sync's store boundary end to end on the live
/// adapter (spec #829, the second step): the `UserOnboardingSync` message's
/// one loop-owned transaction does the domain half (the status update) **and**
/// the Strava-side `insert_sync` — one message = one loop-owned transaction
/// containing the message's entire work (domain + Strava). No gear import —
/// that was the first step. The queue row commits with the domain half.
#[tokio::test]
#[ignore]
async fn onboarding_sync_write_queues_the_sync_event() {
    let seam = ready().await;
    // The onboarding user's Strava row: the sync write derives the provider
    // from the provider-internal user data (ADR-0014) to queue on the
    // strava_events queue. The fixture user is already completed, so the
    // transition is driven on a fresh, pending user the test mints itself.
    mint_onboarding_user(&seam.pool).await;
    // The offline seam: an empty activity page for the queued sync's fetch —
    // the loop runs in a spawned task, so the thread-local map is the wrong
    // seam here.
    canned_strava("/activities?after=100&per_page=25", "[]");
    let (tx, rx) = request_channel();
    let (frames, _frame_rx) = broadcast::channel(8);
    let (events, _events_rx) = broadcast::channel(8);
    // No streams attached: the frame receiver must not outlive the loop, or
    // the no-streams reap rule (spec §4.4, amended — #446) never fires.
    drop(_frame_rx);
    let (request, reply) = Request::new_write(
        Box::new(mock_session(UserId::from(2))),
        ApiWrite::UserOnboardingSync { time: 100 },
    );
    tx.send(request).expect("the channel is open");
    // A read enqueued behind the write: the loop's biased select takes the
    // API branch (this read) before the queue probe, so the probe — which
    // would process the just-queued sync (the empty canned page deletes the
    // row) — runs only after the read. That holds the queue row in place for
    // the committed-row check below: the loop runs in a spawned task, so
    // without the barrier the check races the probe and the row can be gone
    // before it reads (CI scheduling lets the loop win that race).
    let (read_request, read_reply) =
        Request::new_read(Box::new(mock_session(UserId::from(2))), ApiRead::User);
    tx.send(read_request).expect("the channel is open");

    let mut loop_task = tokio::spawn(loop_ctx(
        seam.pool.clone(),
        frames,
        events,
        rx,
        UserId::from(2),
    ));

    // The write commits: the oneshot resolves with the plain Summary outcome —
    // no gear to report (the sync step imports no gear).
    let outcome = tokio::time::timeout(TEST_TIMEOUT, reply)
        .await
        .expect("the route's reply must resolve in time")
        .expect("the loop must resolve the oneshot, not drop it")
        .expect("the onboarding sync write must succeed");
    let WriteOutcome::Summary(summary) = outcome else {
        panic!("the onboarding sync carries the plain Summary outcome");
    };
    assert!(
        summary.parts.is_empty(),
        "the sync step imports no gear: the frame's summary is empty"
    );

    // The Strava-side event is in the queue: the write's one loop-owned
    // transaction did the domain half and the `insert_sync` (spec #558
    // §5.1) — the queue row is committed with the domain half. The read
    // barrier above holds it in place (the probe that would process and
    // delete it runs only after the read).
    let (_user, strava) = test_identity();
    let n = queue_sync_count(&seam.pool, strava, 100).await;
    assert_eq!(n, 1, "the write's transaction must queue the sync event");

    // The read barrier resolves (the loop has processed it), so the loop's
    // next cycle probes the queue and finds the sync: the canned activity
    // page is empty, so the import is a no-op and the loop reaps.
    let read_outcome = tokio::time::timeout(TEST_TIMEOUT, read_reply)
        .await
        .expect("the read's reply must resolve in time")
        .expect("the loop must resolve the read's oneshot, not drop it")
        .expect("the read must succeed");
    drop(read_outcome);

    let outcome = tokio::time::timeout(TEST_TIMEOUT, &mut loop_task)
        .await
        .expect("the loop must settle in time")
        .expect("the loop must not panic");
    outcome.expect("a reaped loop returns Ok");
}

/// The queue's sync count for `strava` at `event_time` on a fresh
/// connection (the onboarding test's committed-row check).
async fn queue_sync_count(pool: &DbPool, strava: StravaId, event_time: i64) -> i64 {
    let mut conn = pool.begin().await.expect("a fresh connection");
    let n: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM strava_events \
         WHERE object_type = 'sync' AND owner_id = $1 AND event_time = $2",
    )
    .bind(i64::from(strava))
    .bind(event_time)
    .fetch_one(&mut **conn)
    .await
    .expect("reading the queue");
    drop(conn);
    n
}

/// The per-user sync direct op end to end on the live adapter (ADR-0014):
/// the enqueue transaction — the provider layer's dispatch reads the user's
/// real provider in-transaction and enqueues the `Sync` event, committed.
/// The op returns once the event is queued; the loop consumes it in the
/// background.
#[tokio::test]
#[ignore]
async fn sync_enqueues() {
    let seam = ready().await;
    let (user, strava) = test_identity();
    // The user's Strava row (the enqueue txn's lookup).
    {
        let mut conn = seam.pool.begin().await.expect("a transaction");
        sqlx::query(
            "INSERT INTO strava_users (id, tendabike_id, refresh_token) VALUES ($1, $2, 'tok') \
         ON CONFLICT (tendabike_id) DO UPDATE SET id = EXCLUDED.id, \
         refresh_token = EXCLUDED.refresh_token",
        )
        .bind(i64::from(strava))
        .bind(i32::from(user))
        .execute(&mut **conn)
        .await
        .expect("seeding the strava user");
        conn.commit().await.expect("committing the seed");
    }
    let registry = Registry::new(
        DetachedBegin::new(seam.pool.clone()),
        DomainFacadeImpl,
        UnifiedLaneImpl::<_>::new(
            ProviderLaneImpl::<StravaSpec, _>::new(EntityFacadeImpl),
            ProviderLaneImpl::<IcuSpec, _>::new(EntityFacadeImpl),
        ),
        Duration::from_secs(3600),
    );

    let outcome = tokio::time::timeout(
        TEST_TIMEOUT,
        registry.sync(Box::new(mock_session(UserId::from(1))), user, 100),
    )
    .await
    .expect("the sync must complete in time");
    outcome.expect("the sync must succeed");

    // The event is queued (the DB queue is the source of truth).
    let n = queue_sync_count(&seam.pool, strava, 100).await;
    assert_eq!(n, 1, "the enqueued sync must be in the queue");
}

/// The all-users admin sync direct op (spec #558 §5.2/§8): one transaction
/// (`sync_users`) queuing a `Sync` event per (non-disabled) user, then a
/// wake **per queued user**. The test's two executors are running and
/// idle-waiting with streams attached (the long idle window never
/// re-probes mid-test), so the per-user wake is the only drain trigger:
/// without it the queues would stay full for the whole idle window.
#[tokio::test]
#[ignore]
async fn trigger_processing_drains_each_queued_user() {
    let seam = ready().await;
    let (user, strava) = test_identity();
    // A second user (the users row plus the Strava row).
    let (user2, strava2) = (UserId::from(2), StravaId::from(43));
    {
        let mut conn = seam.pool.begin().await.expect("a transaction");
        sqlx::query(
            "INSERT INTO users (id, name, firstname, is_admin) VALUES (2, 'Seam Two', 'Seam', false)",
        )
        .execute(&mut **conn)
        .await
        .expect("seeding the second user");
        sqlx::query(
            "INSERT INTO strava_users (id, tendabike_id, refresh_token) VALUES ($1, $2, 'tok') \
         ON CONFLICT (tendabike_id) DO UPDATE SET id = EXCLUDED.id, \
         refresh_token = EXCLUDED.refresh_token",
        )
        .bind(i64::from(strava))
        .bind(i32::from(user))
        .execute(&mut **conn)
        .await
        .expect("seeding the strava user");
        sqlx::query(
            "INSERT INTO strava_users (id, tendabike_id, refresh_token) VALUES ($1, $2, 'tok') \
         ON CONFLICT (tendabike_id) DO UPDATE SET id = EXCLUDED.id, \
         refresh_token = EXCLUDED.refresh_token",
        )
        .bind(i64::from(strava2))
        .bind(i32::from(user2))
        .execute(&mut **conn)
        .await
        .expect("seeding the second strava user");
        conn.commit().await.expect("committing the seed");
    }
    // User 2 also goes through the Strava path (its sync's activities
    // fetch): seed its token too (the `ready()` seed covers only user 1).
    seed_token_cache(user2, strava2, "test-access-token");
    // The offline seam: both users' syncs find no activities and complete
    // (the `after` cursor is the event time).
    canned_strava("/activities?after=200&per_page=25", "[]");
    let registry = Registry::new(
        DetachedBegin::new(seam.pool.clone()),
        DomainFacadeImpl,
        UnifiedLaneImpl::<_>::new(
            ProviderLaneImpl::<StravaSpec, _>::new(EntityFacadeImpl),
            ProviderLaneImpl::<IcuSpec, _>::new(EntityFacadeImpl),
        ),
        Duration::from_secs(3600),
    );
    // Both executors running and idle-waiting (streams attached keep them
    // alive; the one-hour re-probe never fires mid-test).
    let (_frames1, _status1) = registry
        .subscribe(Box::new(mock_session(UserId::from(1))))
        .await
        .expect("subscribing user 1");
    let (_frames2, _status2) = registry
        .subscribe(Box::new(mock_session(user2)))
        .await
        .expect("subscribing user 2");
    // Let both executors finish their first (empty) probe and park in the
    // idle sleep: from here on, the per-user wake is the only drain
    // trigger (the re-probe is an hour out).
    tokio::time::sleep(Duration::from_secs(1)).await;

    let outcome = tokio::time::timeout(
        TEST_TIMEOUT,
        ServiceApi::trigger_processing(
            &registry,
            Box::new(mock_session_admin(UserId::from(1))),
            None,
            200,
        ),
    )
    .await
    .expect("the all-users sync must return in time");
    outcome.expect("the all-users sync must succeed");

    // Both queues drain — the per-user wake is the only trigger (the idle
    // re-probe is an hour out).
    let deadline = tokio::time::Instant::now() + TEST_TIMEOUT;
    loop {
        let n1 = queue_sync_count(&seam.pool, strava, 200).await;
        let n2 = queue_sync_count(&seam.pool, strava2, 200).await;
        if n1 == 0 && n2 == 0 {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "both queued syncs must be consumed (user 1: {n1}, user 2: {n2})"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

// ---------------------------------------------------------------------------
// The direct ops (spec #558 §5.2/§8)
// ---------------------------------------------------------------------------

/// Seed the fixture user's Strava row (and, when `queue_event`, one queued
/// event for it) — the direct ops' setup shape.
async fn seed_strava_user(pool: &DbPool, queue_event: bool) {
    let (user, strava) = test_identity();
    let mut conn = pool.begin().await.expect("a transaction");
    sqlx::query(
        "INSERT INTO strava_users (id, tendabike_id, refresh_token) VALUES ($1, $2, 'tok') \
         ON CONFLICT (tendabike_id) DO UPDATE SET id = EXCLUDED.id, \
         refresh_token = EXCLUDED.refresh_token",
    )
    .bind(i64::from(strava))
    .bind(i32::from(user))
    .execute(&mut **conn)
    .await
    .expect("seeding the strava user");
    if queue_event {
        sqlx::query(
            "INSERT INTO strava_events \
             (object_type, object_id, aspect_type, updates, owner_id, subscription_id, event_time) \
             VALUES ('activity', 7, 'create', '{}', $1, 0, 100)",
        )
        .bind(i64::from(strava))
        .execute(&mut **conn)
        .await
        .expect("seeding the queued event");
    }
    conn.commit().await.expect("committing the seed");
}

/// Mint the onboarding tests' fresh user (user 2, pending onboarding) plus its
/// Strava row and token: the fixture user (user 1) is already completed, so the
/// pending-to-completed transition is driven on a fresh user the test mints
/// itself. The user's Strava id is the same the fixture user's uses (the
/// canned offline seam is not user-specific).
async fn mint_onboarding_user(pool: &DbPool) {
    let (user, strava) = (UserId::from(2), StravaId::from(42));
    let mut conn = pool.begin().await.expect("a transaction");
    sqlx::query(
        "INSERT INTO users (id, name, firstname, is_admin, onboarding_status) \
         VALUES (2, 'Seam', 'Onboard', false, 0)",
    )
    .execute(&mut **conn)
    .await
    .expect("minting the onboarding user");
    sqlx::query(
        "INSERT INTO strava_users (id, tendabike_id, refresh_token) VALUES ($1, $2, 'tok')",
    )
    .bind(i64::from(strava))
    .bind(i32::from(user))
    .execute(&mut **conn)
    .await
    .expect("seeding the onboarding user's strava row");
    conn.commit().await.expect("committing the mint");
    // The loop's Strava path reads its token from the `TokenCache`; the
    // `ready()` seed covers only the fixture user, so seed user 2's too.
    seed_token_cache(user, strava, "test-access-token");
}

/// Seed the fixture user's icu row (the user is icu-only: no Strava row) —
/// the icu-lane regression's setup shape.
async fn seed_icu_user(pool: &DbPool) {
    let user = UserId::from(1);
    let mut conn = pool.begin().await.expect("a transaction");
    sqlx::query(
        "INSERT INTO icu_users (tbid, icu_athlete_id, access_token) \
         VALUES ($1, 'ath-42', 'tok')",
    )
    .bind(i32::from(user))
    .execute(&mut **conn)
    .await
    .expect("seeding the icu user");
    conn.commit().await.expect("committing the seed");
}

/// Queue one icu `ACTIVITY` event for the fixture user's icu athlete — the
/// icu-lane regression's queued event (the lane must read it from the icu
/// queue, not the Strava queue).
async fn queue_icu_event(pool: &DbPool) {
    let mut conn = pool.begin().await.expect("a transaction");
    sqlx::query(
        "INSERT INTO icu_events \
         (icu_athlete_id, activity_id, event_time, object_type, event_type) \
         VALUES ('ath-42', 'act-1', 100, 'ACTIVITY', 'ACTIVITY_UPLOADED')",
    )
    .execute(&mut **conn)
    .await
    .expect("seeding the queued icu event");
    conn.commit().await.expect("committing the seed");
}

/// One test's registry over the live pool (the direct ops' shape): the
/// suite's short idle cadence; the ops under test never rely on the
/// re-probe.
fn registry(
    pool: &DbPool,
) -> Registry<DetachedBegin<DbPool>, UnifiedLaneImpl<SqlxConn<'static>>, DomainFacadeImpl> {
    Registry::new(
        DetachedBegin::new(pool.clone()),
        DomainFacadeImpl,
        UnifiedLaneImpl::<_>::new(
            ProviderLaneImpl::<StravaSpec, _>::new(EntityFacadeImpl),
            ProviderLaneImpl::<IcuSpec, _>::new(EntityFacadeImpl),
        ),
        IDLE_TIMEOUT,
    )
}

/// The queue's row count for `strava` on a fresh connection.
async fn queue_count(pool: &DbPool, strava: StravaId) -> i64 {
    let mut conn = pool.begin().await.expect("a fresh connection");
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM strava_events WHERE owner_id = $1")
        .bind(i64::from(strava))
        .fetch_one(&mut **conn)
        .await
        .expect("reading the queue");
    drop(conn);
    n
}

/// The admin rescan direct op (spec #558 §5.2/§8): one transaction
/// (`Activity::rescan_all`), then `stop_all` — every live executor aborted
/// (the watchdog records `Dead` on the abort `JoinError`), its frame
/// channel closed, so the open stream ends (the client's native reconnect
/// + catch-up snapshot re-hydrates it).
#[tokio::test]
#[ignore]
async fn rescan_stops_the_executors() {
    let seam = ready().await;
    let (_user, _strava) = test_identity();
    seed_strava_user(&seam.pool, false).await;
    let reg = registry(&seam.pool);
    let (mut frames, status) = reg
        .subscribe(Box::new(mock_session(UserId::from(1))))
        .await
        .expect("subscribing");
    // Let the executor finish its first (empty) probe: it is live when the
    // rescan stops it.
    tokio::time::sleep(Duration::from_millis(500)).await;

    let outcome = tokio::time::timeout(
        TEST_TIMEOUT,
        ServiceApi::rescan(&reg, Box::new(mock_session(UserId::from(1)))),
    )
    .await
    .expect("the rescan must finish in time");
    outcome.expect("the rescan must succeed");

    // The executor is dead (the abort's watchdog recorded it on the fate
    // channel — the registry's own map is cleared by `stop_all`).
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
}

/// The admin all-user stat read (spec #558 §3.3): the read is
/// provider-agnostic — the list carries every enabled provider's users, each
/// row stamped with its provider's wire value. Regression: the read used to
/// ride the admin's own provider lane, so a Strava admin never saw the icu
/// users.
#[tokio::test]
#[ignore]
async fn all_stats_lists_users_of_both_providers() {
    let seam = ready().await;
    // The admin (user 1, the fixture user) is a Strava user.
    seed_strava_user(&seam.pool, false).await;
    // The icu user (user 2: the users row plus the icu row).
    let user2 = UserId::from(2);
    {
        let mut conn = seam.pool.begin().await.expect("a transaction");
        sqlx::query(
            "INSERT INTO users (id, name, firstname, is_admin) VALUES (2, 'Seam Two', 'Seam', false)",
        )
        .execute(&mut **conn)
        .await
        .expect("seeding the second user");
        sqlx::query(
            "INSERT INTO icu_users (tbid, icu_athlete_id, access_token) \
             VALUES ($1, 'ath-43', 'tok')",
        )
        .bind(i32::from(user2))
        .execute(&mut **conn)
        .await
        .expect("seeding the icu user");
        conn.commit().await.expect("committing the seed");
    }
    let reg = registry(&seam.pool);

    let stats = tokio::time::timeout(
        TEST_TIMEOUT,
        ServiceApi::all_stats(&reg, Box::new(mock_session_admin(UserId::from(1)))),
    )
    .await
    .expect("the stats read must return in time")
    .expect("the stats read must succeed");

    assert_eq!(stats.len(), 2, "both providers' users appear");
    let strava_stat = stats
        .iter()
        .find(|s| s.stat.user.id == UserId::from(1))
        .expect("the Strava user appears");
    assert_eq!(
        strava_stat.provider, "strava",
        "the Strava row is stamped strava"
    );
    let icu_stat = stats
        .iter()
        .find(|s| s.stat.user.id == user2)
        .expect("the icu user appears");
    assert_eq!(icu_stat.provider, "icu", "the icu row is stamped icu");
}

/// The webhook accept direct op (spec #558 §5.2/§8): one transaction — the
/// queue insert (or the athlete-deauth branch) — then the wake if a user
/// was queued (fire-and-forget: it never spawns). A failed ingest (an
/// unknown owner) 500s to Strava (its own retry policy applies).
#[tokio::test]
#[ignore]
async fn accept_event_queues_the_event() {
    let seam = ready().await;
    // The intake reads the enabled set (ADR-0016): the suite's all-enabled
    // config keeps the arm's behavior unchanged.
    init_provider_config_once();
    let (_user, strava) = test_identity();
    seed_strava_user(&seam.pool, false).await;
    let reg = registry(&seam.pool);

    // A valid activity event (the webhook's wire shape, deserialized the
    // way the route does).
    let body = serde_json::json!({
        "object_type": "activity",
        "object_id": 7,
        "aspect_type": "create",
        "updates": {},
        "owner_id": i64::from(strava),
        "subscription_id": 0,
        "event_time": 100
    })
    .to_string();
    let outcome = tokio::time::timeout(TEST_TIMEOUT, reg.accept_event(Provider::Strava, &body))
        .await
        .expect("the accept must finish in time");
    outcome.expect("the accept must succeed");

    // The event is queued (the DB queue is the source of truth; no
    // executor was running, so nothing consumed it).
    let n = queue_count(&seam.pool, strava).await;
    assert_eq!(n, 1, "the accepted event must be queued");

    // An unknown owner: the ingest fails (the 500 to Strava).
    let bad = serde_json::json!({
        "object_type": "activity",
        "object_id": 7,
        "aspect_type": "create",
        "updates": {},
        "owner_id": 999,
        "subscription_id": 0,
        "event_time": 100
    })
    .to_string();
    let err = reg
        .accept_event(Provider::Strava, &bad)
        .await
        .expect_err("unknown owner");
    assert!(
        matches!(err, tb_domain::Error::BadRequest(_)),
        "the unknown-owner ingest must fail, got {err:?}"
    );
}

/// The webhook accept with a 64-bit owner id: the queue insert stores
/// `strava_events.owner_id` as a 64-bit value, and a fresh connection reads
/// it back intact.
#[tokio::test]
#[ignore]
async fn accept_event_stores_a_64bit_owner_id() {
    let seam = ready().await;
    // The intake reads the enabled set (ADR-0016): the suite's all-enabled
    // config keeps the arm's behavior unchanged.
    init_provider_config_once();
    // The Strava row, with an athlete id above i32::MAX.
    let owner: i64 = 5_000_000_000;
    {
        let mut conn = seam.pool.begin().await.expect("a transaction");
        sqlx::query(
            "INSERT INTO strava_users (id, tendabike_id, refresh_token) VALUES ($1, $2, 'tok') \
         ON CONFLICT (tendabike_id) DO UPDATE SET id = EXCLUDED.id, \
         refresh_token = EXCLUDED.refresh_token",
        )
        .bind(owner)
        .bind(1i32)
        .execute(&mut **conn)
        .await
        .expect("seeding the strava user");
        conn.commit().await.expect("committing the seed");
    }
    let reg = registry(&seam.pool);

    let body = serde_json::json!({
        "object_type": "activity",
        "object_id": 7,
        "aspect_type": "create",
        "updates": {},
        "owner_id": owner,
        "subscription_id": 0,
        "event_time": 100
    })
    .to_string();
    let outcome = tokio::time::timeout(TEST_TIMEOUT, reg.accept_event(Provider::Strava, &body))
        .await
        .expect("the accept must finish in time");
    outcome.expect("the accept must succeed");

    // The event is queued for the 64-bit owner (read back on a fresh
    // connection, which the i64 bind proves).
    let n = queue_count(&seam.pool, StravaId::from(owner)).await;
    assert_eq!(
        n, 1,
        "the accepted event must be queued for the 64-bit owner"
    );
}

/// The webhook accept's athlete-deauth branch (spec #558 §5.2): one
/// transaction — the deauthorization disables the user (the queued events
/// dropped, the refresh token cleared) — and no wake (nothing was queued).
#[tokio::test]
#[ignore]
async fn accept_event_athlete_deauth_disables_the_user() {
    let seam = ready().await;
    // As the queue test: the intake reads the enabled set (ADR-0016).
    init_provider_config_once();
    let (_user, strava) = test_identity();
    seed_strava_user(&seam.pool, true).await;
    let reg = registry(&seam.pool);

    let body = serde_json::json!({
        "object_type": "athlete",
        "object_id": 0,
        "aspect_type": "update",
        "updates": {"authorized": "false"},
        "owner_id": i64::from(strava),
        "subscription_id": 0,
        "event_time": 100
    })
    .to_string();
    let outcome = tokio::time::timeout(TEST_TIMEOUT, reg.accept_event(Provider::Strava, &body))
        .await
        .expect("the accept must finish in time");
    outcome.expect("the accept must succeed");

    // The user is disabled (the refresh token cleared) and the queue is
    // empty: the deauthorization's one transaction did both.
    let mut conn = seam.pool.begin().await.expect("a fresh connection");
    let token: Option<String> =
        sqlx::query_scalar("SELECT refresh_token FROM strava_users WHERE id = $1")
            .bind(i64::from(strava))
            .fetch_one(&mut **conn)
            .await
            .expect("reading the strava user");
    assert!(token.is_none(), "the deauth must clear the refresh token");
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM strava_events")
        .fetch_one(&mut **conn)
        .await
        .expect("reading the queue");
    assert_eq!(n, 0, "the deauth must drop the queued events");
    drop(conn);
}

/// The deauthorization direct op (spec #558 §5.2/§8): one transaction —
/// the target's session built in-txn, then `user_deauthorize` (the Strava
/// token revocation, a failure of which is non-fatal and logged, plus the
/// local disable). No wake, no message; the existing queue race is
/// preserved.
#[tokio::test]
#[ignore]
async fn deauthorize_disables_the_user_and_clears_the_queue() {
    let seam = ready().await;
    // The op's Strava token revocation builds the Strava client: the
    // credentials are placeholders (the revocation fails, and
    // `user_deauthorize` treats that as non-fatal).
    init_provider_config_once();
    let (user, strava) = test_identity();
    seed_strava_user(&seam.pool, true).await;
    let reg = registry(&seam.pool);

    let outcome = tokio::time::timeout(
        TEST_TIMEOUT,
        reg.deauthorize(Box::new(mock_session_admin(UserId::from(1))), user),
    )
    .await
    .expect("the deauthorization must finish in time");
    outcome.expect("the deauthorization must succeed");

    // The one transaction disabled the user: the refresh token is cleared
    // and the queued events are gone.
    let n = queue_count(&seam.pool, strava).await;
    assert_eq!(n, 0, "the deauth must drop the queued events");
    let mut conn = seam.pool.begin().await.expect("a fresh connection");
    let token: Option<String> =
        sqlx::query_scalar("SELECT refresh_token FROM strava_users WHERE id = $1")
            .bind(i64::from(strava))
            .fetch_one(&mut **conn)
            .await
            .expect("reading the strava user");
    assert!(token.is_none(), "the deauth must clear the refresh token");
    drop(conn);
}

/// The user delete direct op (spec #558 §5.2/§8): one transaction — the
/// target's session, the deauthorization, the row deletions (the user plus
/// their parts, services, plans, attachments, activities, usages). No wake,
/// no message.
#[tokio::test]
#[ignore]
async fn delete_user_removes_the_rows() {
    let seam = ready().await;
    // As the deauth test: the delete's deauthorization half builds the
    // Strava client (placeholder credentials; the failure is non-fatal).
    init_provider_config_once();
    let (user, strava) = test_identity();
    seed_strava_user(&seam.pool, true).await;
    let reg = registry(&seam.pool);

    let outcome = tokio::time::timeout(
        TEST_TIMEOUT,
        reg.delete_user(Box::new(mock_session_admin(UserId::from(1))), user),
    )
    .await
    .expect("the delete must finish in time");
    outcome.expect("the delete must succeed");

    // The rows are gone: the Strava row, the user row, the user's parts.
    let mut conn = seam.pool.begin().await.expect("a fresh connection");
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM strava_users WHERE id = $1")
        .bind(i64::from(strava))
        .fetch_one(&mut **conn)
        .await
        .expect("reading the strava users");
    assert_eq!(n, 0, "the strava user row must be gone");
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM users WHERE id = $1")
        .bind(i32::from(user))
        .fetch_one(&mut **conn)
        .await
        .expect("reading the users");
    assert_eq!(n, 0, "the user row must be gone");
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM parts WHERE owner = $1")
        .bind(i32::from(user))
        .fetch_one(&mut **conn)
        .await
        .expect("reading the parts");
    assert_eq!(n, 0, "the user's parts must be gone");
    drop(conn);
}

/// The user delete direct op when the target has notifications and owns a
/// garage: the `notifications.recipient` FK must not block the delete —
/// the user's notifications go with the user, and the user's garage goes
/// with them (its `shops.owner` FK cascades).
#[tokio::test]
#[ignore]
async fn delete_user_with_notifications() {
    let seam = ready().await;
    // As the deauth test: the delete's deauthorization half builds the
    // Strava client (placeholder credentials; the failure is non-fatal).
    init_provider_config_once();
    let (user, _strava) = test_identity();
    seed_strava_user(&seam.pool, false).await;
    // Seed a notification addressed to the fixture user (its `recipient`
    // FK is what blocks the user delete) and a garage they own (its
    // `shops.owner` FK cascades, so the garage must go with the user).
    let mut conn = seam.pool.begin().await.expect("a transaction");
    sqlx::query(
        "INSERT INTO notifications \
         (id, recipient, lifecycle, kind, subscription_id, shop_id, shop_name, message) \
         VALUES (gen_random_uuid(), $1, 'persistent', 'sub_request', 0, 0, 'Test Shop', 'msg')",
    )
    .bind(i32::from(user))
    .execute(&mut **conn)
    .await
    .expect("seeding the notification");
    sqlx::query("INSERT INTO shops (owner, name) VALUES ($1, 'Seam Garage')")
        .bind(i32::from(user))
        .execute(&mut **conn)
        .await
        .expect("seeding the garage");
    conn.commit().await.expect("committing the seed");
    let reg = registry(&seam.pool);

    let outcome = tokio::time::timeout(
        TEST_TIMEOUT,
        reg.delete_user(Box::new(mock_session_admin(UserId::from(1))), user),
    )
    .await
    .expect("the delete must finish in time");
    outcome.expect("the delete must succeed");

    // The user row is gone, and their notifications and garage with it.
    let mut conn = seam.pool.begin().await.expect("a fresh connection");
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM users WHERE id = $1")
        .bind(i32::from(user))
        .fetch_one(&mut **conn)
        .await
        .expect("reading the users");
    assert_eq!(n, 0, "the user row must be gone");
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM notifications WHERE recipient = $1")
        .bind(i32::from(user))
        .fetch_one(&mut **conn)
        .await
        .expect("reading the notifications");
    assert_eq!(n, 0, "the user's notifications must be gone");
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM shops WHERE owner = $1")
        .bind(i32::from(user))
        .fetch_one(&mut **conn)
        .await
        .expect("reading the shops");
    assert_eq!(n, 0, "the user's garage must be gone");
    drop(conn);
}

/// The shop-subscribe policy against the live adapter: the
/// `subscribe_shop` ownership read is a real store call on Postgres — a
/// non-owner's connect is `Forbidden` (the web layer maps it to a 403), the
/// owner's connect returns a stream receiver, and a shop-context `deliver`
/// reaches the open shop stream.
#[tokio::test]
#[ignore]
async fn shop_subscribe_policy() {
    let seam = ready().await;
    let shop = ShopId::from(1);
    // Seed a shop owned by the fixture user (the prepopulated fixture has
    // no shops).
    {
        let mut conn = seam.pool.begin().await.expect("a transaction");
        sqlx::query(
            "INSERT INTO shops (id, owner, name, description) VALUES (1, 1, 'Seam Shop', '')",
        )
        .execute(&mut **conn)
        .await
        .expect("seeding the shop");
        conn.commit().await.expect("committing the seed");
    }
    let registry = Registry::new(
        DetachedBegin::new(seam.pool.clone()),
        DomainFacadeImpl,
        UnifiedLaneImpl::<_>::new(
            ProviderLaneImpl::<StravaSpec, _>::new(EntityFacadeImpl),
            ProviderLaneImpl::<IcuSpec, _>::new(EntityFacadeImpl),
        ),
        Duration::from_secs(3600),
    );

    // (a) A non-owner is forbidden: the ownership read runs against the
    // shop row just seeded (owner 1), so user 2 is rejected.
    let err = ServiceApi::subscribe_shop(&registry, UserId::from(2), shop)
        .await
        .expect_err("a non-owner's subscribe must be forbidden");
    assert!(
        matches!(err, tb_domain::Error::Forbidden(_)),
        "the non-owner's subscribe must be Forbidden, got {err:?}"
    );

    // (b) The owner subscribes and receives a stream receiver.
    let mut rx = ServiceApi::subscribe_shop(&registry, UserId::from(1), shop)
        .await
        .expect("the owner can subscribe");

    // (c) A shop-context delivery reaches the open shop stream (the facade
    // delegates the routing to the core).
    let mut summary = Summary::default();
    summary.parts.upsert(Part {
        id: PartId::from(1),
        owner: UserId::from(1),
        what: CHAIN,
        name: "Seam Part".to_string(),
        vendor: "Seam Vendor".to_string(),
        model: "Seam Model".to_string(),
        purchase: datetime!(2024-01-01 00:00 UTC),
        last_used: datetime!(2024-01-01 00:00 UTC),
        disposed_at: None,
        usage: UsageId::default(),
        source: None,
        shop: None,
    });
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
}

// ---------------------------------------------------------------------------
// The executor lifecycle (spec #558 §4.4/§4.5)
// ---------------------------------------------------------------------------

/// Poll the registry's status map until the user's executor reports `want`
/// (bounded by `TEST_TIMEOUT`): the reap/respawn transitions are these
/// lifecycle tests' observables. The map's entry outlives a clean reap —
/// the watchdog records `Reaped` on the fate watch, it does not remove the
/// entry (only `stop_all` clears the map).
async fn wait_for_status<S, P, D>(reg: &Registry<S, P, D>, user: UserId, want: ExecutorStatus)
where
    S: tb_exec::TxnSource + Clone,
    P: ProviderLane<Store = S::Conn> + Clone + Send + Sync + 'static,
    D: tb_exec::DomainFacade<S::Conn> + Clone + Send + Sync + 'static,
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

/// An attached stream keeps the executor alive past the idle window
/// (spec #558 §4.4, amended — #446): the idle window is the cadence at
/// which the idle loop re-probes the `strava_events` queue, not a reap
/// trigger. `subscribe` is what the SSE endpoint does (it registers the
/// stream on the frame channel and pins the executor), so the test's
/// subscription's fate watch **is** the original executor's status: well
/// past the window it still says `Running` (a reap-and-respawn churn would
/// leave it `Reaped`), and a frame pushed past the window arrives on the
/// stream (the channel is open and forwarding).
#[tokio::test]
#[ignore]
async fn attached_stream_keeps_the_executor_alive() {
    let seam = ready().await;
    let (user, _strava) = test_identity();
    // The user's Strava row: the spawn reads it to build the session.
    seed_strava_user(&seam.pool, false).await;
    // A short idle cadence (the queue re-probe cadence) so the old
    // reap-on-idle policy would have reclaimed this executor quickly.
    let registry = Registry::new(
        DetachedBegin::new(seam.pool.clone()),
        DomainFacadeImpl,
        UnifiedLaneImpl::<_>::new(
            ProviderLaneImpl::<StravaSpec, _>::new(EntityFacadeImpl),
            ProviderLaneImpl::<IcuSpec, _>::new(EntityFacadeImpl),
        ),
        Duration::from_millis(300),
    );

    // The stream connects: `subscribe` is what the SSE endpoint does — it
    // registers this stream on the executor's frame channel and pins the
    // executor (spawning it if needed).
    let (mut frames, status) = registry
        .subscribe(Box::new(mock_session(UserId::from(1))))
        .await
        .expect("subscribing");
    wait_for_status(&registry, user, ExecutorStatus::Running).await;

    // Wait well past the idle window (3× the 300ms cadence): under the old
    // policy this executor would have reaped by now.
    tokio::time::sleep(Duration::from_millis(1000)).await;

    // (a) The original executor is still running — no reap, no respawn:
    // the subscription's fate watch still says `Running`.
    assert_eq!(
        *status.borrow(),
        ExecutorStatus::Running,
        "an attached stream must keep its executor running past the idle window"
    );

    // (b) The stream is still alive: a frame pushed well past the idle
    // window arrives on the subscriber's receiver.
    registry.send_frame(user, Summary::default()).await;
    let frame = tokio::time::timeout(TEST_TIMEOUT, frames.recv())
        .await
        .expect("the stream must stay open past the idle window")
        .expect("the stream must not end while a stream is attached");
    assert_eq!(frame, Summary::default());
}

/// The stream survives the executor's reap (spec #558 §4.5, amended —
/// #446): a stream-less (write-only) spawn reaps as soon as its work is
/// done — no streams attached is the only reap rule — and a stream
/// connecting to the reaped executor respawns it and settles: the stream
/// stays alive and a later frame is forwarded (no further reap: the
/// attached stream keeps the executor alive).
#[tokio::test]
#[ignore]
async fn stream_survives_executor_reap() {
    let seam = ready().await;
    let (user, _strava) = test_identity();
    // The user's Strava row: both spawns read it to build their sessions.
    seed_strava_user(&seam.pool, false).await;
    // A short idle cadence (the queue re-probe cadence) so the write-only
    // spawn reaps quickly.
    let registry = Registry::new(
        DetachedBegin::new(seam.pool.clone()),
        DomainFacadeImpl,
        UnifiedLaneImpl::<_>::new(
            ProviderLaneImpl::<StravaSpec, _>::new(EntityFacadeImpl),
            ProviderLaneImpl::<IcuSpec, _>::new(EntityFacadeImpl),
        ),
        Duration::from_millis(300),
    );

    // A write-only spawn: no stream attached, so the executor reaps as
    // soon as its work is done (the no-streams rule — immediate, not after
    // an idle window). A part create: the fixture user is onboarded, so an
    // onboarding write would be rejected for them and a plain part write is
    // the valid write here.
    registry
        .write(
            Box::new(mock_session(UserId::from(1))),
            ApiWrite::PartCreate {
                name: "Seam Reap".to_string(),
                vendor: "Shimano".to_string(),
                model: "CN-HG62".to_string(),
                what: CHAIN,
                purchase: datetime!(2024-01-01 00:00 UTC),
            },
        )
        .await
        .expect("the write must succeed");
    wait_for_status(&registry, user, ExecutorStatus::Reaped).await;

    // The stream connects to the reaped executor: the connect respawns it
    // and settles — the stream stays alive and a later frame is forwarded
    // (no further reap: the attached stream keeps the executor alive).
    let (mut frames, _status) = registry
        .subscribe(Box::new(mock_session(UserId::from(1))))
        .await
        .expect("subscribing");
    wait_for_status(&registry, user, ExecutorStatus::Running).await;
    registry.send_frame(user, Summary::default()).await;
    let frame = tokio::time::timeout(TEST_TIMEOUT, frames.recv())
        .await
        .expect("the stream must stay open after the respawn")
        .expect("the stream must not end while a stream is attached");
    assert_eq!(frame, Summary::default());
}

/// The icu-lane regression (spec #1029, user story 13): an icu user's queued
/// event must be driven through the lane. The user is icu-only (no Strava
/// row) with a queued icu `ACTIVITY` event; the registry's lane must select
/// the icu lane for the user, so the probe reads the **icu**
/// queue (not the Strava queue). A single-Strava-lane registry probes the
/// Strava store → `NotFound` → `Probe::UserGone` → the loop exits cleanly
/// (`Reaped`), and the icu event is never processed. With both lanes driven,
/// the icu lane's probe finds the event and the executor stays alive
/// (`Running` — the attached stream keeps it up).
#[tokio::test]
#[ignore]
async fn icu_users_queued_events_are_driven() {
    let seam = ready().await;
    let user = UserId::from(1);
    // The user is icu-only: an icu row and a queued icu event, no Strava row.
    seed_icu_user(&seam.pool).await;
    queue_icu_event(&seam.pool).await;
    let reg = registry(&seam.pool);
    // Subscribe: spawns the executor and attaches a stream.
    let (_frames, status) = reg
        .subscribe(Box::new(mock_session(user)))
        .await
        .expect("subscribing");
    // Give the executor time to probe the queue (its first cycle).
    tokio::time::sleep(Duration::from_millis(500)).await;
    // The executor must still be `Running`: the icu lane's probe reads the icu
    // queue (the user's real provider), so the user is not `UserGone` and the
    // loop does not exit. A single-Strava-lane registry would probe the Strava
    // store → `NotFound` → `UserGone` → a clean exit (`Reaped`).
    assert_eq!(
        *status.borrow(),
        ExecutorStatus::Running,
        "the icu user's executor must stay alive: its lane reads the icu queue, not the Strava queue"
    );
}

/// A burst of user reads — the `GET /api/user/summary` shape (the frontend
/// calls summary for both entering and leaving a shop, so the reads arrive
/// back-to-back) — must not fire Postgres's "there is already a transaction
/// in progress" notice.
///
/// Each arriving read is a cancellation point of the loop's biased select:
/// a `queue_probe` whose `begin` is in flight (the `BEGIN` sent, the
/// response not yet read) is dropped the moment the read branch wins.
/// sqlx increments the client's transaction depth only *after* reading the
/// `BEGIN` response, and its drop guard is a no-op at depth 0 — a
/// cancelled begin therefore returns the connection to the pool with the
/// server-side transaction still active, and the next `begin` on that
/// connection issues a second, noticed `BEGIN`. This test drives the real
/// loop over the real pool with enter/leave read pairs (sub-millisecond
/// apart, like the browser's two fetches) and asserts the notice never
/// fires: the loop's transaction lifecycle must be safe under the
/// select's cancellations.
#[tokio::test]
#[ignore]
async fn request_burst_does_not_fire_transaction_notice() {
    let seam = ready().await;
    let (tx, rx) = request_channel();
    // Pre-fill the channel before the loop spawns: the loop's first select
    // must find work, or its no-streams idle decision reaps it before the
    // burst starts (the reaped loop closes the channel under the senders).
    let (request, warm_reply) =
        Request::new_read(Box::new(mock_session(UserId::from(1))), ApiRead::User);
    tx.send(request).expect("the channel is open");
    let (frames, frame_rx) = broadcast::channel(8);
    let (events, _events_rx) = broadcast::channel(8);
    // A stream stays attached for the whole burst (the user is on the page:
    // the SSE connect is what keeps the loop alive through the gap between
    // the enter-shop and leave-shop summary calls — without it, the
    // probe's `Empty` + no-streams rule reaps the loop in the gap, before
    // the second read can land in the probe's window).

    let mut loop_task = tokio::spawn(loop_ctx(
        seam.pool.clone(),
        frames,
        events,
        rx,
        UserId::from(1),
    ));

    // Warm the pool with a full complement of idle connections: the bug's
    // window is between the probe's `BEGIN` being sent and its response
    // being read, and the probe's `begin` only reaches that window when
    // its acquire is instant (an idle connection). With a cold pool the
    // probe's acquire opens a fresh connection (milliseconds), and the
    // next request lands before the `BEGIN` is even sent — a clean
    // pre-wire cancel. Ten parallel acquires give the probe idle
    // connections for the whole burst.
    {
        let mut warmed = Vec::new();
        for _ in 0..10 {
            warmed.push(
                seam.pool
                    .raw()
                    .acquire()
                    .await
                    .expect("a warm-up connection"),
            );
        }
        drop(warmed);
    }
    // The warm-up read's reply: the loop is alive and the pool is warmed.
    let outcome = tokio::time::timeout(TEST_TIMEOUT, warm_reply)
        .await
        .expect("the warm-up reply must resolve in time")
        .expect("the loop must resolve the oneshot, not drop it");
    outcome.expect("the warm-up read must succeed");

    // The burst shape of `GET /api/user/summary`: one client calls it for
    // entering a shop and again for leaving — the two reads arrive
    // back-to-back (the browser's two fetches, milliseconds apart at the
    // backend). The leave-read lands within the few hundred microseconds
    // after the enter-read's commit — exactly the window in which the
    // loop's next select has the queue probe's `begin` in flight (`BEGIN`
    // sent, response unread) — and cancels it mid-wire (the bug's exact
    // interleaving). Pairs are separated by a short gap so the loop
    // settles (probe + idle sleep) between them, like real page navigation.
    const PAIRS: usize = 200;
    let baseline = NOTICES.load(Ordering::SeqCst);
    let tx2 = tx.clone();
    let sender = tokio::spawn(async move {
        for pair in 0..PAIRS {
            for which in 0..2 {
                let (request, reply) =
                    Request::new_read(Box::new(mock_session(UserId::from(1))), ApiRead::User);
                if tx2.send(request).is_err() {
                    return; // channel closed: the loop ended; report via the join
                }
                let outcome = tokio::time::timeout(TEST_TIMEOUT, reply)
                    .await
                    .expect("the route's reply must resolve in time")
                    .expect("the loop must resolve the oneshot, not drop it");
                outcome.expect("the user read must succeed");
                // The second read of the pair goes out just after the
                // first's reply (the browser's back-to-back fetches, with
                // sub-millisecond jitter): the reply is the moment the
                // loop's next select starts the queue probe, and this send
                // lands in the probe begin's in-flight window (after the
                // `BEGIN` is sent, before its response is read).
                if which == 0 {
                    tokio::time::sleep(Duration::from_micros(30 + (pair % 120) as u64)).await;
                }
            }
            // The gap between page navigations: the loop settles (probe +
            // idle sleep) before the next pair.
            tokio::time::sleep(Duration::from_millis(5 + (pair % 15) as u64)).await;
        }
    });
    drop(tx);
    let _ = sender.await; // a closed channel ends the sender quietly; the loop's fate is below
    drop(frame_rx); // the stream disconnects only after the burst: the no-streams rule can now reap

    // The channel is closed and no stream is attached: the loop reaps.
    let outcome = tokio::time::timeout(TEST_TIMEOUT, &mut loop_task)
        .await
        .expect("the idle loop must reap in time")
        .expect("the loop must not panic");
    outcome.expect("a reaped loop returns Ok");

    let notices = NOTICES.load(Ordering::SeqCst) - baseline;
    assert_eq!(
        notices, 0,
        "the burst fired {notices} 'there is already a transaction in progress' \
         notice(s): a cancelled probe begin left a pooled connection inside a \
         server-side transaction the client does not know about"
    );
}
