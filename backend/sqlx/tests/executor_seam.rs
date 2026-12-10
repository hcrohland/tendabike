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
//! The tier contract (the ProviderOps door refactor, issue #1149): this
//! suite keeps **only what a mocked `TxnSource` cannot prove** — the
//! transaction semantics, the SQL effects, and the canary. Everything
//! mockable moved to the DB-free tier: the direct ops' behaviour to
//! `tb_provider`'s providerops suite (the registry's delivery path pinned in
//! `tb_exec`'s registry suite against `MockProviderOps`), and the loop's
//! control flow to `tb_exec`'s executor suite (`MockDomainFacade`,
//! `FakeSource`, `MockLane`).
//!
//! What the surviving seam tests verify, end to end on the live adapter:
//!
//! - an **API write** travels the in-memory channel, runs in one live
//!   transaction, commits, resolves the route's oneshot — and the row is
//!   visible to a fresh connection afterwards;
//! - a **failed write** rolls its transaction back (no partial row),
//!   resolves the oneshot with the domain error, and the loop keeps going
//!   until it reaps;
//! - a **read enqueued after a write** sees that write (FIFO total order
//!   per user, spec #558 §3.2) — the write's committed row is in the
//!   read's `ReadOutcome`;
//! - a **`User` read scoped to the request session's shop** returns the
//!   shop's parts, and a **personal read** stays personal — the loop runs
//!   the read against the request's session, not its spawn-time one;
//! - the **webhook intake's queue insert** stores a 64-bit `owner_id`
//!   intact (the column's width, read back on a fresh connection);
//! - a **user delete** takes the user's notifications and garage with it
//!   (the `notifications.recipient` and `shops.owner` FK cascades);
//! - the **scratch database is reachable** (the named canary).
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
use std::time::Duration;

use tb_domain::test_support::{
    mock_session, mock_session_admin, mock_session_with_shop, part_type_ids::CHAIN, sole_live,
};
use tb_domain::{ApiRead, ApiWrite, PartId, ReadOutcome, ShopId, Summary, UserId};
use tb_exec::{
    DeliveryContext, DetachedBegin, DomainFacadeImpl, FramePusher, LoopContext, Registry, Request,
    RequestReceiver, request_channel,
};
use tb_provider::Provider;
use tb_provider::ProviderOpsImpl;
use tb_provider::ProviderService;
use tb_provider::icu::IcuSpec;
use tb_provider::strava::StravaSpec;
use tb_provider::strava::event::Event as StravaEvent;
use tb_provider::strava::{
    StravaId,
    test_support::{clear_canned_strava, seed_token_cache},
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
/// the seam suite's rolled-back model only needs the sequence reset), and
/// clear the `CANNED_STRAVA` map.
///
/// Also initializes the provider config (the `Once` makes it idempotent):
/// the direct ops and the lane's `process` read the enabled set
/// (ADR-0016), and the tests run in parallel — an uninitialized config
/// would panic whichever test reaches the provider layer first.
async fn ready() -> ExecSeam {
    let _lock = LOCK.lock().await;
    clear_canned_strava();
    init_provider_config_once();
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

// ---------------------------------------------------------------------------
// The direct ops (spec #558 §5.2/§8) — the SQL-effect survivors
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
        Arc::new(ProviderOpsImpl::new(EntityFacadeImpl)),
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
