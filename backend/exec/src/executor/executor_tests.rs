/*
   tendabike - the bike maintenance tracker

   Copyright (C) 2023  Christoph Rohland

   This program is free software: you can redistribute it and/or modify
   it under the terms of the GNU Affero General Public License as published
   by the Free Software Foundation, either version 3 of the License, or
   (at your option) any later version.

   This program is distributed in the hope that it will be useful,
   but WITHOUT ANY WARRANTY; without even the implied warranty of
   MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
   GNU Affero General Public License for more details.

   You should have received a copy of the GNU Affero General Public License
   along with this program.  If not, see <https://www.gnu.org/licenses/>.

*/

//! Unit tests for the executor loop (ADR-0005, executable spec #446 §10;
//! ADR-0007, executable spec #558 §3/§4). The loop's control flow — message
//! selection, reclaim decision, frame construction — is structured as pure
//! units testable with a channel and dummy futures (no store, no database).
//!
//! The transaction seam is a `mockall` `mock!` witness: [`MockConn`] carries
//! only the `Txn` lifecycle (commit/rollback) — the `TxnSource::Conn` bound —
//! with the domain and provider seams mocked separately. The per-request
//! tests (`run_request`) assert on **canned `mock!` outcomes** (the store
//! returns the values the test sets on `expect_*`): they verify the
//! **executor's** behavior — how it drives the store (`begin` → work →
//! `commit`/`rollback`) and what it does with the results (frame routing,
//! the backoff discipline, the oneshot reply) — not the store's internal
//! behavior. The store's behavior (and the domain logic that runs over it)
//! is verified against real Postgres in `tb_sqlx`'s seam suites.

use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use crate::facade::{
    ApiRead, ApiWrite, CHAIN, Error, Notification, NotificationId, NotificationKind,
    NotificationLifecycle, NotificationState, Part, PartId, PartTypeId, ReadOutcome, Service,
    ServiceId, Session, Shop, ShopId, SubscriptionId, Summary, TbResult, Usage, UsageId, User,
    UserId, UserState, WriteOutcome, mock_session, mock_session_with_shop, sample_purchase_date,
};
use tb_provider::{OnboardingStatus, Probe, ProviderLane, ProviderSpec, Store};
use time::OffsetDateTime;
use tokio::sync::{broadcast, oneshot};
use uuid::Uuid;

use super::{
    Action, DbBackoff, LoopContext, Select, next_action, run_request, select_message,
    sleep_or_take_request, stop_remaining,
};
use crate::message::{Request, push_frame};
use crate::{
    DeliveryContext, DetachedBegin, DomainFacade, FramePusher, Message, MockDomainFacade, Txn,
    TxnSource, request_channel,
};

// --- The `mock!` connection witness ---
// --- The test doubles for the executor's seams (spec #795) ---
//
// [`MockConn`] is a `mockall` `mock!` witness carrying **only** the [`Txn`]
// lifecycle (commit/rollback) — the `TxnSource::Conn` bound. The domain and
// provider seams are mocked separately (the [`MockDomainFacade`] and the
// [`MockLane`]), so the connection is just the transaction the loop opens,
// works in, and closes.
//
// [`MockLane`] is the `mockall` `mock!` witness for the [`ProviderLane`]
// seam: the executor's door into the provider ops (`probe`, `process`,
// `insert_sync`, `update_gear`). Its `Store` is [`MockConn`]
// (the `FakeSource`'s connection), so the loop's transaction ties to it.
//
// `#[async_trait]` on each impl block is the trick that makes the `async fn`
// methods desugar correctly in the generated code (see
// `docs/research/mockall-conn-witness.md` §1).
//
// Test-support only: this module is `#[cfg(test)]`, so no production `pub`
// surface is widened. `mockall` is a dev-dependency of `tb_exec` only.

mockall::mock! {
    pub Conn {}

    #[async_trait::async_trait]
    impl Txn for Conn {
        async fn commit(self) -> TbResult<()>;
        async fn rollback(self) -> TbResult<()>;
    }
}

mockall::mock! {
    pub Lane {}

    #[async_trait::async_trait]
    impl ProviderLane for Lane {
        type Event = ();
        type Store = MockConn;
        type Facade = tb_provider::MockEntityFacade<MockConn>;
        fn facade(&self) -> &tb_provider::MockEntityFacade<MockConn>;
        async fn probe(&self, user_id: UserId, store: &mut MockConn) -> Probe<()>;
        async fn process(&self, user_id: UserId, store: &mut MockConn) -> Option<Summary>;
    }
}

// The `mockall::mock!` macro does not derive `Clone` (the `Core` requires
// `P: Clone`). The `Core` tests never drive the lane, so a `Clone` impl
// that returns a fresh mock (no expectations) is safe.
impl Clone for MockLane {
    fn clone(&self) -> Self {
        Self::new()
    }
}

// The `#[automock]` mock does not derive `Clone` (the `Registry` requires
// `D: Clone`). The tests never drive the facade's expectations after the
// clone, so a `Clone` impl that returns a fresh mock is safe.
impl Clone for MockDomainFacade<MockConn> {
    fn clone(&self) -> Self {
        Self::new()
    }
}

// --- The provider store markers the `DomainService` direct ops carry ---
//
// The registry's `DomainService` impl bounds the connection on
// `ProviderStore + Txn` (the "all provider stores" supertrait — the bound
// the batched admin ops ride). The registry's DB-free direct-op pins drive
// those forwards over `MockConn`: the forwards hand the connection to the
// mocked ops seam and the domain facade, never to the provider store, so
// every marker method is an unscriptable stub — a call is a test bug (the
// store's behavior is `tb_sqlx`'s, verified against real Postgres). The
// impl is generic over the marker (the crate never names a provider's
// marker — ADR-0014): it satisfies the supertrait's blanket impl for every
// marker at once.

#[async_trait::async_trait]
impl<P: ProviderSpec> Store<P> for MockConn {
    async fn user_get_all(&mut self) -> TbResult<Vec<P::User>> {
        panic!("the direct-op forwards never reach the provider store")
    }
    async fn user_get_by_tbid(&mut self, _id: UserId) -> TbResult<P::User> {
        panic!("the direct-op forwards never reach the provider store")
    }
    async fn user_get_by_provider_id(&mut self, _id: &P::Owner) -> TbResult<Option<P::User>> {
        panic!("the direct-op forwards never reach the provider store")
    }
    async fn user_create(&mut self, _user: P::User) -> TbResult<P::User> {
        panic!("the direct-op forwards never reach the provider store")
    }
    async fn user_update_token(
        &mut self,
        _owner: P::Owner,
        _token: Option<String>,
    ) -> TbResult<P::User> {
        panic!("the direct-op forwards never reach the provider store")
    }
    async fn user_delete(&mut self, _user: UserId) -> TbResult<usize> {
        panic!("the direct-op forwards never reach the provider store")
    }
    async fn user_disable(&mut self, _owner: P::Owner) -> TbResult<()> {
        panic!("the direct-op forwards never reach the provider store")
    }
    async fn user_event_count(&mut self, _owner: &P::Owner) -> TbResult<i64> {
        panic!("the direct-op forwards never reach the provider store")
    }
    async fn user_get_onboarding_status(&mut self, _user: UserId) -> TbResult<OnboardingStatus> {
        panic!("the direct-op forwards never reach the provider store")
    }
    async fn user_set_onboarding_status(
        &mut self,
        _user: UserId,
        _status: OnboardingStatus,
    ) -> TbResult<()> {
        panic!("the direct-op forwards never reach the provider store")
    }
    async fn event_get_next(&mut self, _owner: P::Owner) -> TbResult<Option<P::Event>> {
        panic!("the direct-op forwards never reach the provider store")
    }
    async fn event_get_later(&mut self, _key: P::Key, _owner: P::Owner) -> TbResult<Vec<P::Event>> {
        panic!("the direct-op forwards never reach the provider store")
    }
    async fn event_delete_batch(&mut self, _values: Vec<Option<i32>>) -> TbResult<()> {
        panic!("the direct-op forwards never reach the provider store")
    }
    async fn event_delete(&mut self, _event_id: Option<i32>) -> TbResult<()> {
        panic!("the direct-op forwards never reach the provider store")
    }
    async fn event_set_time(&mut self, _event_id: Option<i32>, _time: i64) -> TbResult<()> {
        panic!("the direct-op forwards never reach the provider store")
    }
    async fn event_create(&mut self, _e: P::Event) -> TbResult<()> {
        panic!("the direct-op forwards never reach the provider store")
    }
    fn limited_until(&self) -> Option<i64> {
        panic!("the direct-op forwards never reach the provider store")
    }
}

/// A `TxnSource` whose `begin` fails (the DB-down corner) or hands out the
/// test's configured [`MockConn`] — the store the executor's per-request
/// dispatch drives against canned outcomes. `begin` is called exactly once
/// per `run_request` (one loop-owned transaction), so the mock is taken out
/// of the `Mutex` on that call.
pub(crate) struct FakeSource {
    begin_fails: bool,
    /// The first `begin` parks forever (the probe-`begin`-in-flight window
    /// a request arrives into): only [`FakeSource::parking_first`] sets it.
    park_first_begin: bool,
    /// The `begin` calls served so far (shared across clones — the source
    /// is cloned into the loop's spawn): the parking flag reads it.
    begins: Arc<AtomicUsize>,
    /// The conns `begin` hands out, in order (one per call): most tests
    /// install one (one loop-owned transaction per `run_request`); the
    /// `subscribe_shop` tests install one per ownership read.
    conns: Arc<Mutex<VecDeque<MockConn>>>,
}

impl Clone for FakeSource {
    fn clone(&self) -> Self {
        Self {
            begin_fails: self.begin_fails,
            park_first_begin: self.park_first_begin,
            begins: Arc::clone(&self.begins),
            conns: Arc::clone(&self.conns),
        }
    }
}

impl FakeSource {
    /// A source whose `begin` fails with a `DatabaseFailure` (the DB-down
    /// corner): no store is ever handed out.
    pub(crate) fn failing() -> Self {
        Self {
            begin_fails: true,
            park_first_begin: false,
            begins: Arc::new(AtomicUsize::new(0)),
            conns: Arc::new(Mutex::new(VecDeque::new())),
        }
    }

    /// A source that hands out `conn` on its (single) `begin`.
    pub(crate) fn with(conn: MockConn) -> Self {
        Self::with_conns(vec![conn])
    }

    /// A source that hands out the given conns in order (one per `begin`).
    pub(crate) fn with_conns(conns: Vec<MockConn>) -> Self {
        Self {
            begin_fails: false,
            park_first_begin: false,
            begins: Arc::new(AtomicUsize::new(0)),
            conns: Arc::new(Mutex::new(conns.into_iter().collect())),
        }
    }

    /// A source whose **first** `begin` parks forever (never resolves) and
    /// whose later begins hand out `conns` in order: the queue probe's
    /// in-flight-`begin` window a request arrives into — the probe branch is
    /// cancelled (its future dropped mid-`begin`), and the read's
    /// transaction is the next `begin`.
    pub(crate) fn parking_first(conns: Vec<MockConn>) -> Self {
        Self {
            begin_fails: false,
            park_first_begin: true,
            begins: Arc::new(AtomicUsize::new(0)),
            conns: Arc::new(Mutex::new(conns.into_iter().collect())),
        }
    }
}

#[async_trait::async_trait]
impl TxnSource for FakeSource {
    type Conn = MockConn;

    async fn begin(&self) -> TbResult<MockConn> {
        if self.begin_fails {
            return Err(Error::DatabaseFailure(anyhow::anyhow!(
                "the fake database is down"
            )));
        }
        let call = self.begins.fetch_add(1, Ordering::SeqCst);
        if self.park_first_begin && call == 0 {
            // The probe's `begin` parks forever: the biased select takes a
            // ready request and **cancels** the probe branch — this future
            // is dropped mid-poll (the pool-poisoning bug's window: a real
            // `begin` would have its server-side transaction left active on
            // a pooled connection).
            std::future::pending::<()>().await;
            unreachable!("a parked begin never resolves")
        }
        self.conns.lock().unwrap().pop_front().ok_or_else(|| {
            Error::DatabaseFailure(anyhow::anyhow!("begin was called more than once"))
        })
    }
}

/// A [`DomainFacade`] double whose `Clone` **shares** the expectations: the
/// registry spawns the loop with a facade clone (the core's `ensure_running`
/// clones it into the task), and the `#[automock]`'s `Clone` is a fresh mock
/// — a spawned loop's facade would carry no expectations. The wrapper holds
/// the mock behind an `Arc`, so the clone the loop owns drives the same
/// canned outcomes the test scripted (the test sets them before wrapping).
#[derive(Clone)]
pub(crate) struct SharedFacade(Arc<MockDomainFacade<MockConn>>);

impl SharedFacade {
    /// Wrap the scripted mock: the expectations are set on the mock before
    /// it is handed in (the test drives them through it).
    pub(crate) fn new(facade: MockDomainFacade<MockConn>) -> Self {
        Self(Arc::new(facade))
    }
}

#[async_trait::async_trait]
impl DomainFacade<MockConn> for SharedFacade {
    async fn exec(
        &self,
        write: ApiWrite,
        session: &dyn Session,
        store: &mut MockConn,
    ) -> TbResult<WriteOutcome> {
        self.0.exec(write, session, store).await
    }
    async fn read(
        &self,
        read: ApiRead,
        session: &dyn Session,
        store: &mut MockConn,
    ) -> TbResult<ReadOutcome> {
        self.0.read(read, session, store).await
    }
    async fn part_owner(&self, id: PartId, store: &mut MockConn) -> TbResult<UserId> {
        self.0.part_owner(id, store).await
    }
    async fn part(
        &self,
        id: PartId,
        session: &dyn Session,
        store: &mut MockConn,
    ) -> TbResult<Part> {
        self.0.part(id, session, store).await
    }
    async fn rescan_all(&self, store: &mut MockConn) -> TbResult<()> {
        self.0.rescan_all(store).await
    }
    async fn check_owner(&self, id: ShopId, user: UserId, store: &mut MockConn) -> TbResult<Shop> {
        self.0.check_owner(id, user, store).await
    }
}

/// A lane whose probe always reports an **empty** queue: the registry
/// lifecycle tests spawn real loops (the core clones the lane into the
/// spawn, and [`MockLane`]'s `Clone` is a fresh mock — no expectations), so
/// the spawn's lane must be a script that survives the clone. The facade is
/// a fresh unused mock per clone (the lane-selection path these tests drive
/// never reaches it).
pub(crate) struct EmptyLane {
    facade: tb_provider::MockEntityFacade<MockConn>,
}

impl EmptyLane {
    pub(crate) fn new() -> Self {
        Self {
            facade: tb_provider::MockEntityFacade::new(),
        }
    }
}

impl Clone for EmptyLane {
    fn clone(&self) -> Self {
        Self {
            facade: tb_provider::MockEntityFacade::new(),
        }
    }
}

#[async_trait::async_trait]
impl ProviderLane for EmptyLane {
    type Event = ();
    type Store = MockConn;
    type Facade = tb_provider::MockEntityFacade<MockConn>;
    fn facade(&self) -> &tb_provider::MockEntityFacade<MockConn> {
        &self.facade
    }
    async fn probe(&self, _user_id: UserId, _store: &mut MockConn) -> Probe<()> {
        Probe::Empty
    }
    async fn process(&self, _user_id: UserId, _store: &mut MockConn) -> Option<Summary> {
        None
    }
}

/// A `MockConn` whose `commit` succeeds: the connection a probe or a
/// message's transaction closes with.
pub(crate) fn committing_conn() -> MockConn {
    let mut conn = MockConn::new();
    conn.expect_commit().returning(|| Ok(()));
    conn
}

/// A future that never resolves: stands in for the queue probe being
/// blocked (a slow or busy queue), so the select has a second, non-ready
/// branch without a store.
struct Never;

impl Future for Never {
    type Output = Option<Probe<()>>;

    fn poll(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Self::Output> {
        Poll::Pending
    }
}

/// A future that immediately resolves with a ready probe outcome.
async fn ready_probe(probe: Probe<()>) -> Option<Probe<()>> {
    Some(probe)
}

fn request() -> (Request, oneshot::Receiver<TbResult<WriteOutcome>>) {
    Request::new_write(
        Box::new(mock_session(UserId::from(1))),
        ApiWrite::NotificationReadAll,
    )
}

/// The context the per-request tests drive: the loop's wiring (source,
/// facade, lane, frames, pusher) with the context's starting state (a fresh
/// backoff, the first-idle flag set). The consumed-event channel, the
/// re-probe cadence, and the wake signal are never touched by `run_request`,
/// so they are fresh dummies.
fn test_context(
    source: FakeSource,
    facade: MockDomainFacade<MockConn>,
    lane: MockLane,
    frames: broadcast::Sender<Summary>,
    pusher: Box<dyn FramePusher>,
) -> LoopContext<FakeSource, MockLane, MockDomainFacade<MockConn>> {
    LoopContext::new(
        source,
        facade,
        UserId::from(1),
        frames,
        pusher,
        lane,
        broadcast::channel(64).0,
        Duration::from_secs(300),
        Arc::new(tokio::sync::Notify::new()),
    )
}

// --- `next_action`: the reclaim decision ---

#[test]
fn next_action_prefer_write_over_everything() {
    // A client action must never wait behind a queued event or active
    // streams (spec §4.3: the select is biased).
    assert_eq!(next_action(true, true, 3), Action::ProcessWrite);
}

#[test]
fn next_action_event_when_no_write() {
    assert_eq!(next_action(false, true, 0), Action::ProcessEvent);
}

#[test]
fn next_action_reap_with_no_streams() {
    // Nothing pending and no one listening: exit — the only reap rule
    // (spec §4.4, amended: the idle window no longer reaps, so no idle
    // arguments).
    assert_eq!(next_action(false, false, 0), Action::Reap);
}

#[test]
fn next_action_sleep_while_streams_listen() {
    // Streams still attached: stay alive — the idle window is the queue
    // re-probe cadence, not a reap trigger (spec §4.4, amended).
    assert_eq!(next_action(false, false, 1), Action::Sleep);
    assert_eq!(next_action(false, false, 2), Action::Sleep);
}

// --- `select_message`: the biased select ---

#[tokio::test]
async fn select_api_write_wins_over_ready_event() {
    // Both ready at the same instant: the write branch is polled first.
    let (_tx, mut rx) = request_channel();
    let (req, _reply) = request();
    let _ = _tx.send(req);
    let wake = tokio::sync::Notify::new();
    let mut wake_fut = Box::pin(wake.notified());
    let sel = select_message(rx.recv(), ready_probe(Probe::Event(())), &mut wake_fut).await;
    assert!(
        matches!(
            sel,
            Select::Request(ref req)
                if matches!(
                    req,
                    Request::Write { write, .. }
                        if matches!(write, ApiWrite::NotificationReadAll)
                )
        ),
        "the ready API write must win the biased select, got {sel:?}"
    );
}

#[tokio::test]
async fn select_event_when_no_write_pending() {
    // An empty-but-open channel parks the write branch; the ready event
    // branch is then taken.
    let (_tx, mut rx) = request_channel();
    let wake = tokio::sync::Notify::new();
    let mut wake_fut = Box::pin(wake.notified());
    let sel = select_message(rx.recv(), ready_probe(Probe::Event(())), &mut wake_fut).await;
    assert!(
        matches!(sel, Select::Event(())),
        "a ready provider event is taken when no write is pending, got {sel:?}"
    );
}

#[tokio::test]
async fn select_idle_when_queue_empty_and_no_write() {
    // Neither branch ready-yet-interesting: an empty queue (committed probe)
    // with no pending write is the idle state the reclaim policy decides on.
    let (_tx, mut rx) = request_channel();
    let wake = tokio::sync::Notify::new();
    let mut wake_fut = Box::pin(wake.notified());
    let sel = select_message(rx.recv(), ready_probe(Probe::Empty), &mut wake_fut).await;
    assert!(
        matches!(sel, Select::Idle),
        "empty queue + no write is Idle, got {sel:?}"
    );
}

#[tokio::test]
async fn select_idle_when_channel_closed_and_queue_empty() {
    // A dropped sender resolves `recv()` with `None`; with an empty queue the
    // select is idle (in production the sender lives for the process, so this
    // is a shutdown corner, not a normal state).
    let (tx, mut rx) = request_channel();
    drop(tx);
    let wake = tokio::sync::Notify::new();
    let mut wake_fut = Box::pin(wake.notified());
    let sel = select_message(rx.recv(), ready_probe(Probe::Empty), &mut wake_fut).await;
    assert!(
        matches!(sel, Select::Idle),
        "closed channel + empty queue is Idle, got {sel:?}"
    );
}

#[tokio::test]
async fn select_probe_error_is_its_own_state() {
    // A failed probe is reported, not silently read as "empty": the loop
    // pauses instead of deciding the queue drained.
    let (_tx, mut rx) = request_channel();
    let wake = tokio::sync::Notify::new();
    let mut wake_fut = Box::pin(wake.notified());
    let sel = select_message(rx.recv(), ready_probe(Probe::Error), &mut wake_fut).await;
    assert!(
        matches!(sel, Select::ProbeError),
        "a failed probe is ProbeError, got {sel:?}"
    );
}

#[tokio::test]
async fn select_limited_when_stop_active() {
    // An active global rate-limit Stop is its own select state (spec #446
    // §4.6): the loop sleeps until the deadline as a branch of the select,
    // interruptible by API writes.
    let (_tx, mut rx) = request_channel();
    let wake = tokio::sync::Notify::new();
    let mut wake_fut = Box::pin(wake.notified());
    let sel = select_message(rx.recv(), ready_probe(Probe::Limited(1234)), &mut wake_fut).await;
    assert!(
        matches!(sel, Select::Limited(1234)),
        "an active Stop is Select::Limited, got {sel:?}"
    );
}

// --- `stop_remaining`: the Stop deadline as a sleep duration ---

#[test]
fn stop_remaining_until_the_deadline() {
    assert_eq!(stop_remaining(1000, 400), Duration::from_secs(600));
}

#[test]
fn stop_remaining_expired_is_zero() {
    // An expired (or now-exactly-at) deadline sleeps nothing: the next probe
    // deletes the Stop and reads on.
    assert_eq!(stop_remaining(1000, 1000), Duration::ZERO);
    assert_eq!(stop_remaining(400, 1000), Duration::ZERO);
}

// --- `DbBackoff`: the in-memory DB-failure backoff (spec #446 §4.6) ---

#[test]
fn db_backoff_doubles_until_the_cap() {
    // Exponential, capped at 30s (spec #446 §4.6): a broken database must not
    // hot-spin the loop, and a recovering one is probed at human pace.
    let mut b = DbBackoff::new();
    assert_eq!(b.record_failure(), Duration::from_secs(1));
    assert_eq!(b.record_failure(), Duration::from_secs(2));
    assert_eq!(b.record_failure(), Duration::from_secs(4));
    assert_eq!(b.record_failure(), Duration::from_secs(8));
    assert_eq!(b.record_failure(), Duration::from_secs(16));
    assert_eq!(
        b.record_failure(),
        Duration::from_secs(30),
        "16s x 2 caps at 30s"
    );
    assert_eq!(
        b.record_failure(),
        Duration::from_secs(30),
        "and stays capped"
    );
}

#[test]
fn db_backoff_resets_after_a_success() {
    // A healthy database (any committed transaction) restarts the backoff at
    // its base: the next failure gets the short pause, not the cap.
    let mut b = DbBackoff::new();
    b.record_failure();
    b.record_failure();
    b.reset();
    assert_eq!(
        b.record_failure(),
        Duration::from_secs(1),
        "a success resets the backoff to its base"
    );
}

#[tokio::test]
async fn select_waits_for_the_write_over_a_slow_queue() {
    // The queue probe is pending (slow); a write that arrives while waiting is
    // taken the moment it is ready — the write never waits behind the probe.
    let (tx, mut rx) = request_channel();
    let sel = tokio::spawn(async move {
        let _ = tx.send(request().0);
        let wake = tokio::sync::Notify::new();
        let mut wake_fut = Box::pin(wake.notified());
        select_message(rx.recv(), Never, &mut wake_fut).await
    });
    // Give the task a moment to park on the never-ready queue probe; the send
    // in the same task has already happened, so the write branch is ready.
    let sel = tokio::time::timeout(Duration::from_secs(5), sel)
        .await
        .expect("a queued write resolves the select")
        .expect("the task does not panic");
    assert!(
        matches!(sel, Select::Request(_)),
        "a write arriving over a slow queue wins, got {sel:?}"
    );
}

#[tokio::test]
async fn select_wake_fired_before_the_select_is_wake() {
    // Permit semantics: a notify that fires before the `notified()` future is
    // created is not lost — the select resolves to the wake state (the loop
    // re-probes the queue on its next cycle), even with a slow probe parked.
    let (_tx, mut rx) = request_channel();
    let wake = tokio::sync::Notify::new();
    wake.notify_one();
    let mut wake_fut = Box::pin(wake.notified());
    let sel = tokio::time::timeout(
        Duration::from_secs(5),
        select_message(rx.recv(), Never, &mut wake_fut),
    )
    .await
    .expect("a pre-fired wake resolves the select");
    assert!(
        matches!(sel, Select::Wake),
        "a fired wake is the wake state, got {sel:?}"
    );
}

#[tokio::test]
async fn select_wake_firing_while_parked_is_wake() {
    // The queue probe is pending (slow) and no write is queued; a wake that
    // fires while the select is parked resolves it to the wake state — the
    // loop re-probes the queue on its next cycle.
    let (_tx, mut rx) = request_channel();
    let wake = std::sync::Arc::new(tokio::sync::Notify::new());
    let wake_in_task = wake.clone();
    let task = tokio::spawn(async move {
        let mut wake_fut = Box::pin(wake_in_task.notified());
        select_message(rx.recv(), Never, &mut wake_fut).await
    });
    // Let the task park on the never-ready probe, then fire the wake.
    tokio::time::sleep(Duration::from_millis(50)).await;
    wake.notify_one();
    let sel = tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("a fired wake resolves the select")
        .expect("the task does not panic");
    assert!(
        matches!(sel, Select::Wake),
        "a wake firing mid-park is the wake state, got {sel:?}"
    );
}

// --- `Message` and the frame push ---

#[test]
fn message_carries_both_sources() {
    let write = ApiWrite::NotificationReadAll;
    assert_eq!(Message::ApiWrite(write.clone()), Message::ApiWrite(write));
    assert_eq!(Message::Event(()), Message::Event(()));
}

#[test]
fn request_bundles_write_and_reply() {
    let (req, mut reply) = request();
    // Open, but nothing sent yet: the reply is pending, not closed.
    assert!(
        matches!(
            reply.try_recv(),
            Err(tokio::sync::oneshot::error::TryRecvError::Empty)
        ),
        "the reply must be open"
    );
    let (tx, mut rx) = request_channel();
    tx.send(req)
        .expect("an unbounded channel accepts the request");
    let Request::Write { write, .. } = rx.try_recv().expect("the request round-trips the channel")
    else {
        panic!("the channel carries the write request");
    };
    assert_eq!(write, ApiWrite::NotificationReadAll);
}

#[test]
fn request_bundles_read_and_reply() {
    // The read variant bundles the `ApiRead` descriptor and its oneshot the
    // same way the write does (spec #558 §3.2).
    let (req, mut reply) = Request::new_read(
        Box::new(mock_session(UserId::from(1))),
        ApiRead::PartCategories,
    );
    assert!(
        matches!(
            reply.try_recv(),
            Err(tokio::sync::oneshot::error::TryRecvError::Empty)
        ),
        "the reply must be open"
    );
    let (tx, mut rx) = request_channel();
    tx.send(req)
        .expect("an unbounded channel accepts the request");
    let Request::Read { read, .. } = rx.try_recv().expect("the request round-trips the channel")
    else {
        panic!("the channel carries the read request");
    };
    assert_eq!(read, ApiRead::PartCategories);
}

#[test]
fn frame_push_delivers_non_empty_summaries() {
    let (tx, mut rx) = broadcast::channel(4);
    let mut frame = Summary::default();
    let usage = Usage::default();
    frame.usages.upsert(usage);

    push_frame(&tx, &frame);
    let got = rx
        .try_recv()
        .expect("a non-empty summary pushes exactly one frame");
    assert_eq!(got, frame);
}

#[test]
fn frame_push_delivers_tombstone_only_summaries() {
    let (tx, mut rx) = broadcast::channel(4);
    let mut frame = Summary::default();
    frame.usages.tombstone(Usage::default().id);

    // A tombstone-only summary is not empty: the delete must still reach
    // the client (spec §4.5).
    push_frame(&tx, &frame);
    let got = rx
        .try_recv()
        .expect("a tombstone-only summary pushes exactly one frame");
    assert_eq!(got, frame);
}

#[test]
fn frame_push_skips_empty_summaries() {
    let (tx, mut rx) = broadcast::channel(4);
    push_frame(&tx, &Summary::default());
    assert!(
        rx.try_recv().is_err(),
        "an empty summary pushes nothing (spec §4.5)"
    );
}

// --- Delivery context construction (spec #706) ---
//
// The loop hands the pusher a [`DeliveryContext`] (the acting user, the
// session's shop, the resolved part owner) plus the committed `Summary`; the
// routing itself — "where does the frame go?" — is the pusher's (the
// `Core::deliver` tests in `registry/core.rs`). The tests here assert the
// loop constructs the right context, not the routing.

/// A `FramePusher` test double: records the `deliver` calls (the
/// [`DeliveryContext`] and the `Summary`) so the loop's delivery intent is
/// observable. `Clone` shares the recording (the `Arc`), so a test keeps an
/// observation handle after moving the pusher into the context.
#[derive(Default, Clone)]
pub(crate) struct RecordingPusher {
    calls: std::sync::Arc<std::sync::Mutex<Vec<DeliverCall>>>,
}

/// One recorded delivery: the routing inputs the loop handed the pusher and
/// the frame it carried.
#[derive(Debug, Clone, PartialEq)]
struct DeliverCall {
    context: DeliveryContext,
    summary: Summary,
}

impl RecordingPusher {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// The recorded deliveries (a clone: the test reads them after the loop).
    fn calls(&self) -> Vec<DeliverCall> {
        self.calls.lock().unwrap().clone()
    }
}

#[async_trait::async_trait]
impl FramePusher for RecordingPusher {
    async fn deliver(&self, context: DeliveryContext, summary: Summary) {
        self.calls
            .lock()
            .unwrap()
            .push(DeliverCall { context, summary });
    }
}

/// A part owned by `owner` (the routing's `push_to_user` target).
pub(crate) fn part_owned_by(owner: UserId) -> Part {
    Part {
        id: PartId::from(1),
        owner,
        what: PartTypeId::from(1),
        name: "Test Part".to_string(),
        vendor: "Vendor".to_string(),
        model: "Model".to_string(),
        purchase: OffsetDateTime::UNIX_EPOCH,
        last_used: OffsetDateTime::UNIX_EPOCH,
        disposed_at: None,
        usage: UsageId::default(),
        source: None,
        shop: None,
    }
}

/// A canned `User` row the read tests' store returns.
fn user_record(id: UserId) -> User {
    User {
        id,
        name: "Bike".to_string(),
        firstname: "Tenda".to_string(),
        avatar: None,
        is_admin: false,
    }
}

/// A non-empty `Summary` (a frame the shop/user streams should deliver).
pub(crate) fn non_empty_summary() -> Summary {
    let mut summary = Summary::default();
    summary.usages.upsert(Usage::default());
    summary
}

/// A canned `Shop` owned by `owner` (the `subscribe_shop` ownership read).
pub(crate) fn shop_owned_by(owner: UserId) -> Shop {
    Shop {
        id: ShopId::from(7),
        owner,
        name: "Test Shop".to_string(),
        description: None,
        auto_approve: true,
        created_at: OffsetDateTime::UNIX_EPOCH,
    }
}

/// A `Summary` carrying a notification for `recipient`.
pub(crate) fn summary_with_notification(recipient: UserId) -> Summary {
    let notification = Notification {
        id: NotificationId::from(Uuid::now_v7()),
        recipient,
        lifecycle: NotificationLifecycle::Persistent,
        kind: NotificationKind::SubRequest {
            subscription_id: SubscriptionId::from(1),
            shop_id: ShopId::from(1),
            shop_name: "Test Shop".to_string(),
        },
        message: None,
        state: NotificationState::New,
        created_at: sample_purchase_date(),
    };
    let mut summary = Summary::default();
    summary.notifications.upsert(notification);
    summary
}

/// A non-empty `Summary` with a single part owned by `owner`: the frame a
/// shop-context write would deliver.
pub(crate) fn summary_owned_by(owner: UserId) -> Summary {
    let mut summary = Summary::default();
    summary.parts.upsert(part_owned_by(owner));
    summary
}

/// A non-empty `Summary` with a service referencing a part (no `Part` in the
/// summary — the common shape for service operations): the frame a
/// shop-context service write would deliver. The part owner is not derivable
/// from this summary; the executor resolves it via the store.
pub(crate) fn summary_with_service() -> Summary {
    let service = Service {
        id: ServiceId::default(),
        part_id: PartId::from(1),
        time: OffsetDateTime::UNIX_EPOCH,
        redone: OffsetDateTime::UNIX_EPOCH,
        name: "Test Service".to_string(),
        notes: String::new(),
        usage: UsageId::default(),
        successor: None,
        plans: Vec::new(),
    };
    let mut summary = Summary::default();
    summary.services.upsert(service);
    summary
}

/// A transient `PartRegistered` notification for `recipient` (the frame a part
/// registration produces): the shared literal the cross-recipient and
/// recipient-fan-out routing tests build their summaries from. It returns the
/// `Notification` value — not a `Summary` — because those tests add it to a
/// larger summary (parts + shops) of their own.
pub(crate) fn notification_part_registered(recipient: UserId) -> Notification {
    Notification {
        id: NotificationId::from(Uuid::now_v7()),
        recipient,
        lifecycle: NotificationLifecycle::Transient,
        kind: NotificationKind::PartRegistered {
            part_id: PartId::from(1),
            shop_id: ShopId::from(1),
            shop_name: "Test Shop".to_string(),
            part_name: "Test Part".to_string(),
        },
        message: None,
        state: NotificationState::New,
        created_at: sample_purchase_date(),
    }
}

// --- `select_message` and the sleep: the read's select discipline ---

#[tokio::test]
async fn select_read_wins_over_ready_event() {
    // Both ready at the same instant: the request branch (a read) is polled
    // first — a read is never delayed by the provider side (spec #558 §3.7).
    let (tx, mut rx) = request_channel();
    let (req, _reply) = Request::new_read(
        Box::new(mock_session(UserId::from(1))),
        ApiRead::PartCategories,
    );
    let _ = tx.send(req);
    let wake = tokio::sync::Notify::new();
    let mut wake_fut = Box::pin(wake.notified());
    let sel = select_message(rx.recv(), ready_probe(Probe::Event(())), &mut wake_fut).await;
    assert!(
        matches!(sel, Select::Request(ref req) if matches!(req, Request::Read { .. })),
        "the ready read must win the biased select, got {sel:?}"
    );
}

#[tokio::test]
async fn read_arriving_during_a_sleep_is_taken_immediately() {
    // A read enqueued while the loop is in a Stop/DbBackoff sleep is taken
    // the moment it is ready (spec #558 §3.7: a read is never delayed by
    // the provider `Stop` nor by the `DbBackoff`), not at the sleep's expiry.
    let (tx, mut rx) = request_channel();
    let wake = std::sync::Arc::new(tokio::sync::Notify::new());
    let wake_in_task = wake.clone();
    let task = tokio::spawn(async move {
        let mut wake_fut = Box::pin(wake_in_task.notified());
        sleep_or_take_request(&mut rx, Duration::from_secs(30), &mut wake_fut).await
    });
    // Let the task park in the 30s sleep, then enqueue the read.
    tokio::time::sleep(Duration::from_millis(50)).await;
    let (req, _reply) = Request::new_read(
        Box::new(mock_session(UserId::from(1))),
        ApiRead::PartCategories,
    );
    tx.send(req).expect("the channel is open");
    let got = tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("the read must interrupt the sleep, not wait its 30s")
        .expect("the task does not panic");
    assert!(
        matches!(got, Some(Request::Read { .. })),
        "the mid-sleep read is taken immediately, got {got:?}"
    );
}

// --- The per-request dispatch against canned store outcomes (spec #558 §3/§4) ---
//
// Each test sets canned `expect_*` returns on the [`MockConn`] (the store the
// executor drives), runs the request through `run_request`, and asserts the
// executor's handling: the transaction lifecycle (`begin` → work →
// `commit`/`rollback`), the oneshot reply, the frame routing, and the backoff
// discipline. The canned store outcomes are independent of any real store —
// the executor's behavior is what is under test.

// --- The read's backoff discipline (spec #558 §3.7) ---

#[tokio::test]
async fn failed_read_never_arms_the_backoff_and_the_loop_survives() {
    // A failed read (a failed `begin`) resolves the oneshot with the error
    // and **never arms the backoff** (spec #558 §3.7: the queue probe is
    // the DB health monitor, and read traffic must not push the 30s cap
    // up) — and the dispatch returns `Ok`, so the loop survives. The store is
    // never reached: `begin` fails fast.
    let source = FakeSource::failing();
    let (frames, _frame_rx) = broadcast::channel(4);
    let (request, reply) = Request::new_read(
        Box::new(mock_session(UserId::from(1))),
        ApiRead::PartCategories,
    );
    let pusher = RecordingPusher::new();
    let mut ctx = test_context(
        source,
        MockDomainFacade::new(),
        MockLane::new(),
        frames,
        Box::new(pusher),
    );
    ctx.backoff.record_failure();
    ctx.backoff.record_failure(); // prime: the next pause would be 4s
    let result = run_request(&mut ctx, request).await;
    assert!(result.is_ok(), "a failed read must not end the loop");
    let err = reply
        .await
        .expect("the oneshot resolves")
        .expect_err("a failed begin must 500 the read");
    assert!(matches!(err, Error::AnyFailure(_)), "got {err:?}");
    assert_eq!(
        ctx.backoff.record_failure(),
        Duration::from_secs(4),
        "a failed read must not arm the backoff (the prime was 1s → 2s, next is 4s)"
    );
}

#[tokio::test]
async fn domain_failed_read_resets_the_backoff_and_the_loop_survives() {
    // A read that fails with a domain error rolls back cleanly: a healthy
    // transaction, so it **resets** the backoff (spec #558 §3.7) — and the
    // loop survives. The canned store reports the part as missing (the domain
    // error); the executor rolls the transaction back and 500s the read.
    let mut conn = MockConn::new();
    conn.expect_rollback().returning(|| Ok(()));
    let source = FakeSource::with(conn);
    let (frames, _frame_rx) = broadcast::channel(4);
    let (request, reply) = Request::new_read(
        Box::new(mock_session(UserId::from(1))),
        ApiRead::Part(PartId::from(999_999)),
    );
    // The domain reports the part as missing (the domain error): the executor
    // rolls the transaction back and 500s the read.
    let mut facade = MockDomainFacade::new();
    facade.expect_read().returning(|_r, _s, _st| {
        Box::pin(async { Err(Error::NotFound("the part does not exist".to_string())) })
    });
    let pusher = RecordingPusher::new();
    let mut ctx = test_context(source, facade, MockLane::new(), frames, Box::new(pusher));
    ctx.backoff.record_failure();
    ctx.backoff.record_failure(); // prime: the next pause would be 4s
    let result = run_request(&mut ctx, request).await;
    assert!(result.is_ok(), "a domain-failed read must not end the loop");
    let err = reply
        .await
        .expect("the oneshot resolves")
        .expect_err("a missing part is NotFound");
    assert!(matches!(err, Error::NotFound(_)), "got {err:?}");
    assert_eq!(
        ctx.backoff.record_failure(),
        Duration::from_secs(1),
        "a read transaction that rolled back after a domain error resets the backoff"
    );
}

#[tokio::test]
async fn cleanly_committed_read_resets_the_backoff() {
    // A cleanly committed read is a healthy transaction: it **resets** the
    // backoff (spec #558 §3.7) and resolves the oneshot with the
    // `ReadOutcome`. The canned store returns a user and an empty state
    // (no parts/activities/shops): the `UserState` composite is built from the
    // canned outcomes — the executor's handling (commit + backoff reset) is
    // what is asserted, not the store's behavior.
    let mut conn = MockConn::new();
    conn.expect_commit().returning(|| Ok(()));
    let source = FakeSource::with(conn);
    let (frames, _frame_rx) = broadcast::channel(4);
    let (request, reply) =
        Request::new_read(Box::new(mock_session(UserId::from(1))), ApiRead::User);
    // The canned domain read returns a user and an empty state (no
    // parts/activities/shops): the `UserState` composite is the canned
    // outcome — the executor's handling (commit + backoff reset) is what is
    // asserted, not the domain's behavior.
    let state = UserState {
        user: user_record(UserId::from(1)),
        summary: Summary::default(),
    };
    let mut facade = MockDomainFacade::new();
    facade.expect_read().returning(move |_r, _s, _st| {
        let state = state.clone();
        Box::pin(async move { Ok(ReadOutcome::User(Box::new(state))) })
    });
    let pusher = RecordingPusher::new();
    let mut ctx = test_context(source, facade, MockLane::new(), frames, Box::new(pusher));
    ctx.backoff.record_failure();
    ctx.backoff.record_failure(); // prime: the next pause would be 4s
    let result = run_request(&mut ctx, request).await;
    assert!(result.is_ok(), "a committed read must not end the loop");
    let outcome = reply
        .await
        .expect("the oneshot resolves")
        .expect("the user read succeeds");
    let ReadOutcome::User(state) = outcome else {
        panic!("the User read returns the UserState composite");
    };
    assert!(
        state.summary.parts.is_empty(),
        "the canned store returns no parts: the summary is empty, got {:?}",
        state.summary.parts
    );
    assert_eq!(
        ctx.backoff.record_failure(),
        Duration::from_secs(1),
        "a cleanly committed read resets the backoff"
    );
}

// --- The write's delivery context by the request's session (spec #706) ---

#[tokio::test]
async fn run_request_shop_context_delivers_the_shop_delivery_context() {
    // A write whose **request** session is in a shop context delivers the
    // committed `Summary` through the pusher with the shop's
    // [`DeliveryContext`] — the session's shop and the part owner resolved in
    // the loop's transaction (pre-commit). The routing itself is the
    // pusher's (`Core::deliver`'s tests). The canned domain write returns a
    // summary referencing a part (owned by the session user, 1); the facade
    // resolves that part's owner.
    let mut conn = MockConn::new();
    conn.expect_commit().returning(|| Ok(()));
    let source = FakeSource::with(conn);
    let (frames, _frame_rx) = broadcast::channel(4);
    let pusher = RecordingPusher::new();
    // The write carries the shop context in its own (the request's) session.
    let (request, reply) = Request::new_write(
        Box::new(mock_session_with_shop(UserId::from(1), ShopId::from(7))),
        ApiWrite::PartCreate {
            name: "Shop Chain".to_string(),
            vendor: "Shimano".to_string(),
            model: "CN-HG62".to_string(),
            what: CHAIN,
            purchase: sample_purchase_date(),
        },
    );
    // The canned domain write returns a summary referencing a part; the
    // facade resolves that part's owner (the shop context's delivery input).
    let mut facade = MockDomainFacade::new();
    facade.expect_exec().returning(move |_w, _s, _st| {
        Box::pin(async move { Ok(WriteOutcome::Summary(summary_owned_by(UserId::from(1)))) })
    });
    facade
        .expect_part_owner()
        .returning(|_id, _st| Box::pin(async { Ok(UserId::from(1)) }));

    let mut ctx = test_context(
        source,
        facade,
        MockLane::new(),
        frames,
        Box::new(pusher.clone()),
    );
    let result = run_request(&mut ctx, request).await;
    assert!(result.is_ok(), "a committed write must not end the loop");
    let outcome = reply
        .await
        .expect("the oneshot resolves")
        .expect("the write succeeds");
    let summary = outcome.summary().clone();

    // The loop delivers the summary through the pusher with the shop's
    // context: the session's shop and the resolved part owner.
    let calls = pusher.calls();
    assert_eq!(
        calls.len(),
        1,
        "the write delivers exactly one frame, got {calls:?}"
    );
    assert_eq!(
        calls[0].context,
        DeliveryContext {
            user_id: UserId::from(1),
            shop: Some(ShopId::from(7)),
            part_owner: Some(UserId::from(1)),
        },
        "the delivery context carries the shop and the resolved part owner"
    );
    assert_eq!(
        calls[0].summary, summary,
        "the delivered summary is the write's summary"
    );
}

#[tokio::test]
async fn personal_write_delivers_the_personal_delivery_context() {
    // A write whose **request** session is personal delivers the committed
    // `Summary` through the pusher with a personal [`DeliveryContext`] (no
    // shop, no part owner) — the routing itself is the pusher's. The canned
    // domain write returns a summary referencing a part (owned by the session
    // user, 1); no part owner is resolved (the session has no shop).
    let mut conn = MockConn::new();
    conn.expect_commit().returning(|| Ok(()));
    let source = FakeSource::with(conn);
    let (frames, _frame_rx) = broadcast::channel(4);
    let pusher = RecordingPusher::new();
    // The write carries a personal session (the request's session).
    let (request, reply) = Request::new_write(
        Box::new(mock_session(UserId::from(1))),
        ApiWrite::PartCreate {
            name: "Personal Chain".to_string(),
            vendor: "Shimano".to_string(),
            model: "CN-HG62".to_string(),
            what: CHAIN,
            purchase: sample_purchase_date(),
        },
    );
    // The canned domain write returns a summary referencing a part; no part
    // owner is resolved (the session has no shop).
    let mut facade = MockDomainFacade::new();
    facade.expect_exec().returning(move |_w, _s, _st| {
        Box::pin(async move { Ok(WriteOutcome::Summary(summary_owned_by(UserId::from(1)))) })
    });

    let mut ctx = test_context(
        source,
        facade,
        MockLane::new(),
        frames,
        Box::new(pusher.clone()),
    );
    let result = run_request(&mut ctx, request).await;
    assert!(result.is_ok(), "a committed write must not end the loop");
    let outcome = reply
        .await
        .expect("the oneshot resolves")
        .expect("the write succeeds");
    let summary = outcome.summary().clone();

    // The loop delivers the summary through the pusher with a personal
    // context (no shop, no part owner).
    let calls = pusher.calls();
    assert_eq!(
        calls.len(),
        1,
        "the write delivers exactly one frame, got {calls:?}"
    );
    assert_eq!(
        calls[0].context,
        DeliveryContext {
            user_id: UserId::from(1),
            shop: None,
            part_owner: None,
        },
        "the delivery context is personal (no shop, no part owner)"
    );
    assert_eq!(
        calls[0].summary, summary,
        "the delivered summary is the write's summary"
    );
}

// --- The loop end to end: the run-level control flow (moved from the
// executor-seam suite) ---
//
// The seam suite's loop control-flow tests drove the real loop over the real
// pool; the loop's control flow is DB-free, so they live here: the real
// [`LoopContext::run`] over the `FakeSource` / [`MockDomainFacade`] /
// [`MockLane`] doubles, asserting the loop's own behavior — the reap
// decision, the read's transaction + reply + no-frame, the idle-window
// discipline, the cancellation of an in-flight probe. The store behavior
// they used to stand in for is `tb_sqlx`'s.

/// An idle loop — empty queue, no streams attached — reaps: `run` returns
/// `Ok` promptly (the web layer respawns on it), not a hang and not an
/// error. The request channel stays open (the API branch is pending), so
/// every idle cycle reaches the queue probe, which reports the queue empty;
/// the first idle cycle never reaps (the first-idle flag), the second reaps.
#[tokio::test]
async fn idle_loop_reclaims() {
    // An empty queue: every probe reports `Empty` and commits its housekeeping.
    let source = FakeSource::with_conns((0..4).map(|_| committing_conn()).collect());
    let mut lane = MockLane::new();
    lane.expect_probe()
        .returning(|_user_id, _store| Probe::Empty);
    let (frames, frame_rx) = broadcast::channel(8);
    // No streams attached: the frame receiver must not outlive the loop, or
    // the no-streams reap rule (spec §4.4, amended — #446) never fires.
    drop(frame_rx);
    let (_tx, rx) = request_channel();
    let ctx = LoopContext::new(
        source,
        MockDomainFacade::<MockConn>::new(),
        UserId::from(1),
        frames,
        Box::new(RecordingPusher::new()),
        lane,
        broadcast::channel(8).0,
        Duration::from_millis(50),
        Arc::new(tokio::sync::Notify::new()),
    );
    let started = std::time::Instant::now();
    let outcome = tokio::time::timeout(Duration::from_secs(5), ctx.run(rx))
        .await
        .expect("an idle loop must reap in time");
    outcome.expect("a reaped loop returns Ok");
    // The reap came from the no-streams rule (the first idle cycle sleeps,
    // the second reaps) — certainly far under the test bound.
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the reap must not take the whole test bound"
    );
}

/// A read as a message end to end through the loop (spec #558 §3.6/§8): the
/// `Request::Read` travels the in-memory channel, runs in one loop-owned
/// transaction, resolves the route's oneshot with the `ReadOutcome`, and
/// pushes **no** stream frame (a read produces no `Summary`). The idle loop
/// then reaps and `run` returns `Ok`. (Moved from the executor-seam suite;
/// the canned read outcome stands in for the domain's.)
#[tokio::test]
async fn read_as_message_round_trip() {
    // The read's transaction, then the empty-queue probes until the reap:
    // the loop races the test's `drop(frame_rx)`, so the first idle cycle
    // may still see the stream attached (Sleep) before the no-streams rule
    // reaps — the first idle cycle never reaps either way. Eight conns cover
    // every interleaving.
    let source = FakeSource::with_conns((0..8).map(|_| committing_conn()).collect());
    let mut lane = MockLane::new();
    lane.expect_probe()
        .returning(|_user_id, _store| Probe::Empty);
    let (frames, mut frame_rx) = broadcast::channel(16);
    let (tx, rx) = request_channel();
    let (request, reply) =
        Request::new_read(Box::new(mock_session(UserId::from(1))), ApiRead::User);
    tx.send(request).expect("the channel is open");

    // The canned domain read: the `UserState` composite the loop resolves
    // the oneshot with.
    let mut facade = MockDomainFacade::<MockConn>::new();
    let state = UserState {
        user: user_record(UserId::from(1)),
        summary: Summary::default(),
    };
    facade.expect_read().returning(move |_r, _s, _st| {
        let state = state.clone();
        Box::pin(async move { Ok(ReadOutcome::User(Box::new(state))) })
    });

    let ctx = LoopContext::new(
        source,
        facade,
        UserId::from(1),
        frames,
        Box::new(RecordingPusher::new()),
        lane,
        broadcast::channel(16).0,
        Duration::from_millis(50),
        Arc::new(tokio::sync::Notify::new()),
    );
    let mut loop_task = tokio::spawn(ctx.run(rx));

    // The route's oneshot resolves with the read's data.
    let outcome = tokio::time::timeout(Duration::from_secs(5), reply)
        .await
        .expect("the route's reply must resolve in time")
        .expect("the loop must resolve the oneshot, not drop it")
        .expect("the user read must succeed");
    let ReadOutcome::User(state) = outcome else {
        panic!("the User read returns the UserState composite");
    };
    assert_eq!(state.user.id, UserId::from(1));

    // A read pushes no frame (spec #558 §3.6): the reply resolved after the
    // loop's committed read, so any frame would already be in the channel.
    assert!(
        frame_rx.try_recv().is_err(),
        "a read must push no stream frame"
    );

    // No streams left attached: the no-streams rule reaps the loop.
    drop(frame_rx);
    let outcome = tokio::time::timeout(Duration::from_secs(5), &mut loop_task)
        .await
        .expect("the idle loop must reap in time")
        .expect("the loop must not panic");
    outcome.expect("a reaped loop returns Ok");
}

/// An attached stream keeps the loop alive past the idle window (spec
/// #558 §4.4, amended — #446): the idle window is the cadence at which the
/// idle loop re-probes the queue, not a reap trigger. Well past the window
/// the loop is still running (it has not reaped); when the stream
/// disconnects (the receiver drops), the no-streams rule reaps it. (Moved
/// from the executor-seam suite, where the frame-forwarding half was the
/// registry's `send_frame` pin; the loop's half is the survival.)
#[tokio::test]
async fn attached_stream_keeps_the_executor_alive() {
    // A probe per idle cycle (the channel stays open, so every cycle reaches
    // the queue probe): 12 cover the test's whole run.
    let conns: Vec<MockConn> = (0..12).map(|_| committing_conn()).collect();
    let source = FakeSource::with_conns(conns);
    let mut lane = MockLane::new();
    lane.expect_probe()
        .returning(|_user_id, _store| Probe::Empty);
    let (frames, frame_rx) = broadcast::channel(8);
    // The channel stays open (the sender held): the loop's API branch is
    // pending, so the idle cycles reach the probe.
    let (_hold, rx) = request_channel();
    let idle_window = Duration::from_millis(300);
    let ctx = LoopContext::new(
        source,
        MockDomainFacade::<MockConn>::new(),
        UserId::from(1),
        frames,
        Box::new(RecordingPusher::new()),
        lane,
        broadcast::channel(8).0,
        idle_window,
        Arc::new(tokio::sync::Notify::new()),
    );
    let mut loop_task = tokio::spawn(ctx.run(rx));

    // Wait well past the idle window (3× the cadence): under the old
    // reap-on-idle policy this loop would have been reclaimed by now.
    tokio::time::sleep(idle_window * 3).await;

    // The loop is still running: no reap — the run task has not finished.
    assert!(
        tokio::time::timeout(Duration::from_millis(50), &mut loop_task)
            .await
            .is_err(),
        "an attached stream must keep the loop alive past the idle window"
    );

    // The stream disconnects (the receiver drops): the no-streams rule reaps
    // the loop on its next idle cycle.
    drop(frame_rx);
    let outcome = tokio::time::timeout(Duration::from_secs(5), &mut loop_task)
        .await
        .expect("the loop must reap once the stream disconnects")
        .expect("the loop must not panic");
    outcome.expect("a reaped loop returns Ok");
}

/// A read arriving while the queue probe's `begin` is in flight is taken the
/// moment it is ready — the biased select takes the request branch and
/// **cancels** the probe (its future dropped mid-`begin`) — and the loop
/// survives the cancellation: the read's transaction commits and its oneshot
/// resolves, and the loop continues to reap. (Moved from the executor-seam
/// suite's request-burst test — the loop's half of the cancellation
/// discipline the `GET /api/user/summary` burst exercised. The Postgres
/// half — the "there is already a transaction in progress" notice a
/// cancelled `begin` used to fire on a pooled connection — is a real-driver
/// property the DB-free tier cannot witness; it is reported, not pinned
/// here.)
#[tokio::test]
async fn a_read_arriving_mid_probe_begin_is_taken_and_the_loop_survives() {
    // The probe's `begin` parks forever (the in-flight window); the later
    // begins hand out the read's transaction and the two idle probes.
    let source = FakeSource::parking_first(vec![
        committing_conn(),
        committing_conn(),
        committing_conn(),
    ]);
    let mut lane = MockLane::new();
    lane.expect_probe()
        .returning(|_user_id, _store| Probe::Empty);
    let (frames, frame_rx) = broadcast::channel(8);
    // No streams attached: the loop reaps once the channel closes.
    drop(frame_rx);
    let (tx, rx) = request_channel();

    // The canned domain read (the only facade call: the burst's read).
    let mut facade = MockDomainFacade::<MockConn>::new();
    let state = UserState {
        user: user_record(UserId::from(1)),
        summary: Summary::default(),
    };
    facade.expect_read().returning(move |_r, _s, _st| {
        let state = state.clone();
        Box::pin(async move { Ok(ReadOutcome::User(Box::new(state))) })
    });

    let ctx = LoopContext::new(
        source,
        facade,
        UserId::from(1),
        frames,
        Box::new(RecordingPusher::new()),
        lane,
        broadcast::channel(8).0,
        Duration::from_millis(50),
        Arc::new(tokio::sync::Notify::new()),
    );
    let mut loop_task = tokio::spawn(ctx.run(rx));

    // Let the loop park in the probe's in-flight `begin` (it never resolves
    // — the branch is waiting to be cancelled).
    tokio::time::sleep(Duration::from_millis(50)).await;

    // The read arrives into the window: the select takes it and cancels the
    // probe branch mid-`begin`.
    let (request, reply) =
        Request::new_read(Box::new(mock_session(UserId::from(1))), ApiRead::User);
    tx.send(request).expect("the channel is open");
    let outcome = tokio::time::timeout(Duration::from_secs(5), reply)
        .await
        .expect("the route's reply must resolve in time")
        .expect("the loop must resolve the oneshot, not drop it");
    outcome.expect("the read must succeed despite the in-flight probe begin");

    // The loop survived the cancelled begin: it continues (the read's
    // transaction committed) and reaps once the channel closes and no stream
    // is attached.
    drop(tx);
    let outcome = tokio::time::timeout(Duration::from_secs(5), &mut loop_task)
        .await
        .expect("the loop must reap in time")
        .expect("the loop must not panic");
    outcome.expect("a reaped loop returns Ok");
}

// --- The cancellation-safe `begin` (DetachedBegin) ---

/// A `TxnSource` whose `begin` takes a measurable moment (the wire
/// round-trip: the `BEGIN` is sent, the response not yet read) and records
/// that it started and ran to completion.
#[derive(Clone)]
struct SlowSource {
    started: Arc<AtomicBool>,
    completed: Arc<AtomicBool>,
}

#[async_trait::async_trait]
impl TxnSource for SlowSource {
    type Conn = MockConn;
    async fn begin(&self) -> TbResult<MockConn> {
        self.started.store(true, Ordering::SeqCst);
        // The wire round-trip: long enough that the caller can cancel mid-way.
        tokio::time::sleep(Duration::from_millis(50)).await;
        self.completed.store(true, Ordering::SeqCst);
        Ok(MockConn::new())
    }
}

/// [`DetachedBegin`]'s cancellation safety (the pool-poisoning fix): a
/// cancelled `begin` — the future dropped while the inner `begin` is in
/// flight (the select's probe branch being dropped when a read arrives) —
/// still runs the inner `begin` to completion in the spawned task, so the
/// wire-level `BEGIN` is read and the transaction is dropped cleanly (never
/// left dangling on a pooled connection inside a server-side transaction).
///
/// This is the mechanism pin for the pool-poisoning fix. The old
/// executor-seam suite pinned it symptomatically —
/// `request_burst_does_not_fire_transaction_notice` (retired: the Postgres
/// notice is a real-DB symptom the DB-free tier cannot witness, a
/// symptom-level duplicate no longer pinned anywhere, #1146) — so the
/// mechanism the notice guarded is pinned here.
#[tokio::test]
async fn detached_begin_runs_the_inner_begin_to_completion_despite_cancellation() {
    let started = Arc::new(AtomicBool::new(false));
    let completed = Arc::new(AtomicBool::new(false));
    let source = DetachedBegin::new(SlowSource {
        started: started.clone(),
        completed: completed.clone(),
    });

    // Cancel the begin while the inner begin is in flight: the select takes
    // the ready branch (the 10ms sleep) while the inner begin (50ms) is
    // still running — the exact interleaving the request burst drove.
    let cancelled = tokio::select! {
        result = source.begin() => Some(result),
        _ = tokio::time::sleep(Duration::from_millis(10)) => None,
    };
    assert!(
        cancelled.is_none(),
        "the begin must be cancelled by the ready branch"
    );
    assert!(
        started.load(Ordering::SeqCst),
        "the inner begin started (the select polled the begin branch)"
    );

    // The inner begin's task is separate (DetachedBegin spawns it), so it
    // runs to completion despite the caller's cancellation.
    let mut waited = Duration::ZERO;
    while !completed.load(Ordering::SeqCst) && waited < Duration::from_secs(5) {
        tokio::time::sleep(Duration::from_millis(5)).await;
        waited += Duration::from_millis(5);
    }
    assert!(
        completed.load(Ordering::SeqCst),
        "the inner begin ran to completion despite the caller's cancellation"
    );
}
