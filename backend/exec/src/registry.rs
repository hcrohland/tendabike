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

//! The per-user executor registry (ADR-0007, executable spec #558 §6):
//! the domain-service facade over the per-user executor's lifecycle core.
//!
//! The registry **owns the [`TxnSource`]** (injected at construction; the
//! loop's `source` is a clone of it, and the web layer names the
//! [`crate::DomainService`] trait, never a seam type) and holds
//! the lifecycle core ([`core`]) — the deep "how does an executor stay
//! alive" machinery: the per-user executor map and the per-shop frame-channel
//! map, the spawn-on-first-demand / reap-when-no-stream / respawn logic, the
//! wake signal, the stop-all teardown, the shop-stream lifecycle, and the
//! frame-pusher surface. This module is the thin **facade**: the
//! [`crate::DomainService`] impl (the per-user request channel as its ordered
//! surface, spec #558 §3, and the direct ops as its direct surface,
//! spec #558 §5) and the construction API, delegating every lifecycle call to
//! the core. Presentation layers call it through the [`crate::DomainService`]
//! trait and never name a seam type.
//!
//! The core is source-agnostic: the facade owns the [`TxnSource`] and the
//! `Box<dyn FramePusher>` the loop routes committed `Summary`s through, and
//! passes both to the core's spawn. The facade's `subscribe_shop` keeps the
//! ownership check (through the domain facade, ADR-0013) and delegates only
//! the channel creation to the core. The [`ExecutorStatus`] settled-fate enum
//! lives in the core and is re-exported here so `crate::ExecutorStatus`
//! resolves unchanged.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{broadcast, oneshot, watch};

use tb_provider::OnboardingStatus;
use tb_provider::Provider;
use tb_provider::ProviderLane;
use tb_provider::ProviderOps;
use tb_provider::ProviderService;
use tb_provider::ProviderStore;

use crate::domain::DomainService;
use crate::facade::{
    ActivityId, ApiRead, ApiWrite, Error, PartId, ReadOutcome, Session, ShopId, Summary, TbResult,
    UserId, UserStat, WriteOutcome,
};
use crate::message::Request;
use crate::{DomainFacade, Txn, TxnSource};

mod core;

#[cfg(test)]
mod registry_tests;

use core::{Core, Executor};
pub use core::{DeliveryContext, ExecutorStatus};

/// The loop's queue re-probe cadence while it is idle with streams attached
/// (spec §4.4, amended — #446): an attached stream keeps the executor alive
/// (it is reaped only when no stream is attached), so the window sets how
/// often the idle loop re-probes the provider event queue. A stream-less
/// executor (a write-only spawn) reaps immediately after its work.
const IDLE_TIMEOUT: Duration = Duration::from_secs(60);
/// The SSE heartbeat cadence (spec §4.5): a `: ping` comment keeps the
/// connection alive (and proxies) while the executor is idle (or reaped).
/// The web layer's SSE `KeepAlive` wiring uses this constant.
pub const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(15);

/// The per-user executor registry (spec §4.4): the domain-service facade over
/// the per-user executor's lifecycle core (the [`core`] module). The core
/// holds the live executor per [`UserId`] (shared across requests — the
/// `AppState` is `Clone`, so an `Arc`) and spawns it on the first demand
/// (SSE connect or write), reaped when no stream is attached (the loop
/// decides — an attached stream keeps the executor alive, the idle window is
/// the queue re-probe cadence), respawned on the next demand — the streams
/// re-register on the respawned executor's frame channel.
///
/// Owns the [`TxnSource`] (generic `S`; `DbPool` in production, the seam
/// suite's doubles in the tests) — the seam is injected at construction and
/// every method uses it, so the presentation layer never names it.
pub struct Registry<S, P, D>
where
    S: TxnSource + Clone + 'static,
    P: ProviderLane<Store = S::Conn> + Clone + Send + Sync + 'static,
    D: DomainFacade<S::Conn> + Clone + Send + Sync + 'static,
{
    source: S,
    /// The domain facade: the executor's door into the domain (spec #795).
    /// Owned by the registry and handed to the core's spawn (a clone per
    /// executor).
    facade: D,
    /// The unified provider lane (ADR-0014): the narrow seam the loop calls
    /// through to probe and process the provider's event queue. The lane
    /// resolves the user's provider and dispatches to the right driver
    /// internally — the registry never names a concrete provider. The
    /// registry owns it and passes a clone to the core's spawn.
    lane: P,
    /// The provider direct ops (ADR-0014): the seam the `ProviderService`
    /// forwards ride — each op opens its transaction here and hands the
    /// connection to the provider layer through this trait, so the registry
    /// names no provider dispatch and no driver (the [`ProviderOps`] trait,
    /// which lives in the provider layer, carries the store bound on its
    /// concrete impl — the `DomainFacade` precedent).
    ops: Arc<dyn ProviderOps<S::Conn>>,
    /// The lifecycle core: the per-user executor map, the per-shop
    /// frame-channel map, and the spawn/reap/wake/stop-all logic. Source-
    /// agnostic — the facade owns the [`TxnSource`] and the `Box<dyn
    /// FramePusher>` it passes to the core's spawn.
    core: Core,
}

// The `Clone` impl is hand-written, not derived: the derive adds an implicit
// `S::Conn: Clone` bound (the `ops` field mentions the conn projection), and
// the connection is not `Clone`. Each field clones on its own — the ops seam
// is shared through its `Arc`.
impl<S, P, D> Clone for Registry<S, P, D>
where
    S: TxnSource + Clone + 'static,
    P: ProviderLane<Store = S::Conn> + Clone + Send + Sync + 'static,
    D: DomainFacade<S::Conn> + Clone + Send + Sync + 'static,
{
    fn clone(&self) -> Self {
        Self {
            source: self.source.clone(),
            facade: self.facade.clone(),
            lane: self.lane.clone(),
            ops: Arc::clone(&self.ops),
            core: self.core.clone(),
        }
    }
}

/// The frame push surface the executor loop uses to route a completed
/// `Summary` to its delivery targets (spec #517; collapsed from
/// three push methods to one `deliver`, spec #706): the implementation (the
/// [`Registry`]'s lifecycle core) owns the complete routing policy — given
/// the acting session's context, it inspects the `Summary`'s content and
/// pushes to each target it names.
///
/// The method is infallible: a push to a target with no live receiver
/// (a reaped shop channel, a settled executor) is a no-op — a lost frame
/// just means a not-yet-connected or gone client, and the client's
/// reconnect + catch-up snapshot covers it (spec §4.5).
#[async_trait::async_trait]
pub trait FramePusher: Send + Sync {
    /// Route a [`Summary`] to its delivery targets given the acting
    /// session's context.
    async fn deliver(&self, context: DeliveryContext, summary: Summary);
}

impl<S, P, D> Registry<S, P, D>
where
    S: TxnSource + Clone + 'static,
    P: ProviderLane<Store = S::Conn> + Clone + Send + Sync + 'static,
    D: DomainFacade<S::Conn> + Clone + Send + Sync + 'static,
{
    /// The registry with an explicit idle cadence (test ergonomics: a
    /// short idle cadence makes the executor's lifecycle observable).
    /// The SSE heartbeat cadence is the crate constant
    /// [`HEARTBEAT_INTERVAL`] — the `KeepAlive` wiring uses it directly.
    /// `lane` is the unified provider lane (ADR-0014): the loop for a user
    /// runs the lane, which resolves the user's provider and dispatches to
    /// the right driver internally (a user has exactly one). `ops` is the
    /// provider direct ops seam (ADR-0014): the `ProviderService` forwards
    /// ride it.
    pub fn new(
        source: S,
        facade: D,
        lane: P,
        ops: Arc<dyn ProviderOps<S::Conn>>,
        idle_timeout: Duration,
    ) -> Self {
        Self {
            source,
            facade,
            lane,
            ops,
            core: Core::new(idle_timeout),
        }
    }

    /// The registry with the production default (the 60s idle re-probe
    /// cadence).
    pub fn with_defaults(
        source: S,
        facade: D,
        lane: P,
        ops: Arc<dyn ProviderOps<S::Conn>>,
    ) -> Self {
        Self::new(source, facade, lane, ops, IDLE_TIMEOUT)
    }

    /// The registry's transaction shape — begin → run → commit (spec #1135):
    /// open a transaction on the source, hand the connection to `f`, and
    /// commit when `f`'s outcome is `Ok`. `f` returns the outcome together
    /// with the connection — the connection moves through the closure, so
    /// nothing is borrowed across the commit (the executor loop's
    /// `run_message` uses the same by-value shape for its own transactions).
    /// On a failing outcome the helper propagates without committing — the
    /// connection drops and the transaction rolls back through the existing
    /// drop semantics, exactly as the per-op inlined shape did.
    ///
    /// Post-commit work (the wake, the spawn, the stop-all) stays at the call
    /// site: the helper returns the op's result and the caller runs its
    /// after-commit step, so the commit-before-wake ordering stays visible
    /// per op and cannot slip inside the transaction by accident — the DB
    /// queue is the source of truth and a wake is only a signal (the
    /// glossary's `wake`). The helper bounds on the transaction source alone
    /// (the [`TxnSource`] plus its `Conn`'s [`Txn`] lifecycle), so each impl
    /// block keeps its existing bounds and a future same-shaped site — the
    /// admin stats read, the admin rescan, the shop-stream subscribe — adopts
    /// it without redesign.
    async fn with_txn<R, F, Fut>(&self, f: F) -> TbResult<R>
    where
        F: FnOnce(S::Conn) -> Fut,
        Fut: std::future::Future<Output = (TbResult<R>, S::Conn)>,
    {
        let store = self.source.begin().await?;
        let (outcome, store) = f(store).await;
        let result = outcome?;
        store.commit().await?;
        Ok(result)
    }

    /// Fire the wake signal for the user's executor (spec §4.4/§4.6): a
    /// pure signal to a **running** executor — it interrupts the loop's
    /// idle wait so a just-queued provider event is processed at once. It
    /// never spawns an executor: a reaped (or not-yet-spawned) executor
    /// picks the event up on its next spawn (an SSE connect or an API
    /// write) — the DB queue is the source of truth. Infallible by design:
    /// a missed wake only delays the event to the next spawn, so the
    /// webhook treats it as non-critical.
    pub(crate) async fn wake(&self, user_id: UserId) {
        self.core.wake(user_id).await
    }

    /// Stop every live executor (the admin rescan's global re-hydration):
    /// abort every task (the watchdog records `Dead` on the
    /// abort `JoinError`, like a panic) and clear the executor map — the
    /// core's `stop_all`. The next `subscribe`/`write` respawns fresh.
    pub(crate) async fn stop_all(&self) {
        self.core.stop_all().await
    }

    /// Push a frame to the user's SSE streams (test helper: the production
    /// path delivers frames from the loop through the pusher).
    pub async fn send_frame(&self, user_id: UserId, summary: Summary) {
        self.core.send_frame(user_id, summary).await
    }

    /// The user's executor's current fate (test helper).
    pub async fn status(&self, user_id: UserId) -> Option<ExecutorStatus> {
        self.core.status(user_id).await
    }

    /// Whether `shop_id`'s stream is open (test helper): the channel exists
    /// and has a receiver (the "open shop" check, spec #517). Dead channels
    /// (no receiver) are reaped on the way, so this is the observable form
    /// of "the channel is dropped when its last receiver disconnects".
    #[cfg(test)]
    pub async fn shop_open(&self, shop_id: ShopId) -> bool {
        self.core.shop_open(shop_id).await
    }

    /// Test helper: install a synthetic executor for `user_id` (bypassing
    /// the core's `ensure_running`, which needs a session the unit
    /// fakes don't have) and return a receiver on its frame channel. The
    /// executor's fate is `status`.
    #[cfg(test)]
    pub async fn install_executor_for_test(
        &self,
        user_id: UserId,
        status: ExecutorStatus,
    ) -> broadcast::Receiver<Summary> {
        self.core.install_executor_for_test(user_id, status).await
    }
}

/// The lane-selection surface (ADR-0014): `exec_field` hands the unified
/// lane to the core's spawn and `send_request` rides it — the registry's
/// single home for "which lane does this user run?". The selection (the
/// user's real provider, the
/// [`provider_of`](tb_provider::provider_of) lookup) lives **inside the
/// unified lane's** `probe`/`process`, not here — the registry is
/// provider-ignorant (no `match provider`, no per-provider `Store` bound).
impl<S, P, D> Registry<S, P, D>
where
    S: TxnSource + Clone + 'static,
    P: ProviderLane<Store = S::Conn> + Clone + Send + Sync + 'static,
    D: DomainFacade<S::Conn> + Clone + Send + Sync + 'static,
{
    /// Lock the core, ensure the user's executor is live (spawning it if it
    /// is absent or settled), and pull one field from it: the shared shape
    /// of `subscribe`, `events`, and `write`. The unified lane (ADR-0014)
    /// resolves the user's provider and dispatches to the right driver
    /// internally — the registry never names a concrete provider. The
    /// facade builds the `Box<dyn FramePusher>` (from `self.clone()`, which
    /// shares the core's maps) and passes it with the source to the core;
    /// the lock is dropped when this returns, before the caller's next
    /// await.
    async fn exec_field<R>(&self, user_id: UserId, f: impl FnOnce(&Executor) -> R) -> TbResult<R> {
        let pusher: Box<dyn FramePusher> = Box::new(self.clone());
        self.core
            .exec_field(&self.source, &self.facade, &self.lane, user_id, pusher, f)
            .await
    }

    /// Enqueue a [`Request`] on the user's executor and await its oneshot
    /// — the shared shape of the registry's `read` and `write` (spec
    /// #558 §3): spawn-or-join the executor,
    /// send the request on the user's request channel, and await the oneshot
    /// (unbounded — the message is serialized behind any in-flight one,
    /// spec #558 §3.7). `dropped` names the message in the reply-drop
    /// error ("read", "write"). `exec_field`
    /// drops the registry lock on return, so the unbounded reply await
    /// runs without it.
    async fn send_request<Out>(
        &self,
        user_id: UserId,
        request: Request,
        reply: oneshot::Receiver<TbResult<Out>>,
        dropped: &str,
    ) -> TbResult<Out> {
        let request_sender = self
            .exec_field(user_id, |exec| exec.request_sender.clone())
            .await?;
        if request_sender.send(request).is_err() {
            // The executor died between the liveness check and the send
            // (spec §4.6): the message is lost, the client retries.
            return Err(Error::AnyFailure(anyhow::anyhow!(
                "the executor for user {user_id} is gone"
            )));
        }
        reply.await.map_err(|_| {
            Error::AnyFailure(anyhow::anyhow!(
                "the executor for user {user_id} dropped the {dropped}"
            ))
        })?
    }
}

/// The shop-stream subscription (spec #517): the inherent
/// surface with the narrow `Txn` bound (the ownership check goes through
/// the domain facade). The [`DomainService`] impl delegates
/// to this; the web layer calls it through the trait.
impl<S, P, D> Registry<S, P, D>
where
    S: TxnSource + Clone + 'static,
    S::Conn: Txn,
    P: ProviderLane<Store = S::Conn> + Clone + Send + Sync + 'static,
    D: DomainFacade<S::Conn> + Clone + Send + Sync + 'static,
{
    /// Register a shop stream for `shop_id` (spec #517): verify
    /// the caller is the shop owner in a transaction (a non-owner is
    /// `Forbidden`, mapped to a 403 by the web layer), then create the shop
    /// channel on demand and return a subscription to it.
    pub async fn subscribe_shop(
        &self,
        user_id: UserId,
        shop_id: ShopId,
    ) -> TbResult<broadcast::Receiver<Summary>> {
        // Verify ownership in a transaction through the domain facade (the
        // web layer maps `Forbidden` to a 403).
        let mut store = self.source.begin().await?;
        self.facade
            .check_owner(shop_id, user_id, &mut store)
            .await?;
        store.commit().await?;

        // Create the shop channel on demand and subscribe (the "open shop"
        // check is implicit: `receiver_count() > 0`). The owner tag is the
        // verified caller: it lets a
        // notification frame fan out to every open shop stream of its
        // recipient.
        Ok(self.core.subscribe_shop(shop_id, user_id).await)
    }
}

/// The frame push surface (spec #517): the executor loop
/// routes a completed `Summary` through this, and the implementation
/// delegates the routing to the core — the deep "where does a frame go?"
/// policy lives there (spec #705/#706), locking its own maps (the shop
/// stream map, the executor map) — the two are independent, so a push never
/// holds both locks.
#[async_trait::async_trait]
impl<S, P, D> FramePusher for Registry<S, P, D>
where
    S: TxnSource + Clone + 'static,
    P: ProviderLane<Store = S::Conn> + Clone + Send + Sync + 'static,
    D: DomainFacade<S::Conn> + Clone + Send + Sync + 'static,
{
    /// Delegate the routing to the core (the complete frame-routing policy).
    async fn deliver(&self, context: DeliveryContext, summary: Summary) {
        self.core.deliver(context, summary).await
    }
}

/// The domain service's impl for the registry (spec #558 §2): the per-user
/// channel ops ride [`Self::send_request`] (spawn-or-join the executor,
/// enqueue, await the oneshot).
#[async_trait::async_trait]
impl<S, P, D> DomainService for Registry<S, P, D>
where
    // The generic channel ops (`read`/`write`/`subscribe`) ride the executor
    // and need only `Txn` (their domain work rides the facade and the lane).
    // The four provider-neutral direct ops (`all_stats`, `rescan`,
    // `subscribe_shop`, `trigger_processing`, ADR-0014) own their own
    // transactions — the rescan's `rescan_all` and the shop-ownership check
    // ride the domain facade (no store bound), and the `all_stats` and
    // `sync_users` ops ride the provider-agnostic [`ProviderStore`] supertrait
    // (the single home for the "all provider stores" bound) — so this impl
    // carries the `ProviderStore + Txn` bound.
    S: TxnSource + Clone + 'static,
    S::Conn: ProviderStore + Txn,
    P: ProviderLane<Store = S::Conn> + Clone + Send + Sync + 'static,
    D: DomainFacade<S::Conn> + Clone + Send + Sync + 'static,
{
    /// Enqueue one [`ApiRead`] on the user's executor and await its data
    /// (spec #558 §3): the loop runs the read in its own transaction
    /// (read-only within it by spec) and resolves the [`ReadOutcome`] —
    /// the route maps a `Err` through the existing `AppError` helper,
    /// exactly as today.
    async fn read(&self, session: Box<dyn Session>, read: ApiRead) -> TbResult<ReadOutcome> {
        let user_id = session.user_id();
        let (request, reply) = Request::new_read(session, read);
        self.send_request(user_id, request, reply, "read").await
    }

    /// Enqueue one [`ApiWrite`] on the user's executor and await the full
    /// outcome (the `Summary` plus, for the descend, its match report)
    /// (spec §6.2): the oneshot is unbounded — through a 15-minute
    /// rate-limit backoff the write may wait long, and that is the spec'd
    /// behavior. The route projects its payload: a create's `201` entity
    /// or the descend's report body from the `WriteOutcome`, a `204`
    /// otherwise.
    async fn write(&self, session: Box<dyn Session>, write: ApiWrite) -> TbResult<WriteOutcome> {
        let user_id = session.user_id();
        let (request, reply) = Request::new_write(session, write);
        self.send_request(user_id, request, reply, "write").await
    }

    /// Register a stream for the user (spawning the executor if it is not
    /// running) and return a subscription to its frame channel plus a handle
    /// to its fate, so the stream can tell a clean reap from a dead executor.
    async fn subscribe(
        &self,
        session: Box<dyn Session>,
    ) -> TbResult<(
        broadcast::Receiver<Summary>,
        watch::Receiver<ExecutorStatus>,
    )> {
        let user_id = session.user_id();
        self.exec_field(user_id, |exec| {
            (exec.frames.subscribe(), exec.status.clone())
        })
        .await
    }

    /// The admin all-user stat read (spec #558 §3.3): one transaction (the
    /// provider-agnostic `all_stats` dispatch) — the list is
    /// provider-agnostic (an admin of one provider sees the other
    /// providers' users too), so it
    /// reads every enabled provider's users in its own transaction, not
    /// through the admin's own provider lane (the direct-op shape, like
    /// `rescan` and `trigger_processing`).
    async fn all_stats(&self, _session: Box<dyn Session>) -> TbResult<Vec<UserStat>> {
        let mut store = self.source.begin().await?;
        let stats = tb_provider::dispatch::all_stats(self.lane.facade(), &mut store).await?;
        store.commit().await?;
        Ok(stats)
    }

    /// The admin rescan (spec #558 §5.2): one transaction
    /// (`Activity::rescan_all`), then stop every live executor — the
    /// rescan is all-users maintenance that bypasses the executors (the
    /// spec §3/§6.4 carve-out), so no frame carries its effect: open
    /// streams end, and each client's native reconnect + catch-up snapshot
    /// re-hydrates it.
    async fn rescan(&self, _session: Box<dyn Session>) -> TbResult<()> {
        let mut store = self.source.begin().await?;
        self.facade.rescan_all(&mut store).await?;
        store.commit().await?;
        self.stop_all().await;
        Ok(())
    }

    /// Register a shop stream for `shop_id` (spec #517): verify
    /// the caller is the shop owner in a transaction (a non-owner is
    /// `Forbidden`, mapped to a 403 by the web layer), then create the shop
    /// channel on demand and return a subscription to it. The ownership check
    /// is a `ShopId` store call (ADR-0012); the channel creation is delegated
    /// to the core.
    async fn subscribe_shop(
        &self,
        user_id: UserId,
        shop_id: ShopId,
    ) -> TbResult<broadcast::Receiver<Summary>> {
        self.subscribe_shop(user_id, shop_id).await
    }

    /// Trigger processing for all (or one) users (spec #558 §5.2): admin-only
    /// (the acting `session` must be an admin — `Forbidden` otherwise). One
    /// transaction (`sync_users`) queuing a sync per (non-disabled) user on
    /// their own provider's lane (a pure activity re-sync — a sync event; no
    /// gear import), then — per queued user —
    /// spawn the executor (a no-op if it is already running) and wake it.
    /// `user_id` narrows the trigger to one user, regardless of provider (the
    /// route's `?user_id=` query).
    async fn trigger_processing(
        &self,
        mut session: Box<dyn Session>,
        user_id: Option<UserId>,
        event_time: i64,
    ) -> TbResult<()> {
        let queued = self
            .with_txn(|mut conn| async move {
                (
                    tb_provider::dispatch::sync_users(
                        &mut *session,
                        user_id,
                        event_time,
                        &mut conn,
                    )
                    .await,
                    conn,
                )
            })
            .await?;
        // Per queued user: spawn the executor (a no-op if it is already
        // running) so it drains the queued Sync even when the user is
        // offline, then wake it (interrupt its idle wait so the Sync is
        // processed at once).
        for user_id in queued {
            self.exec_field(user_id, |_| ()).await?;
            self.wake(user_id).await;
        }
        Ok(())
    }
}

/// The provider-agnostic provider service's impl for the registry (ADR-0014):
/// the direct ops are thin forwards — each runs the provider layer's op in
/// one transaction through the [`ProviderOps`] seam (the concrete impl lives
/// in the provider layer itself and forwards to its free functions — the
/// dispatch module's single `match provider`, or the onboarding module's op),
/// and commits. No provider dispatch and no driver naming in this crate.
/// The begin → run → commit shape of the ADR-0014 ops is the registry's
/// private `with_txn` helper (spec #1135) — its single home across the
/// registry's two trait impls (`DomainService::trigger_processing` rides it
/// too) — and post-commit work (the wake per queued user in `accept_event`)
/// stays at the call site, after the helper returns: the DB queue is the
/// source of truth and a wake is only a signal, so the commit-before-wake
/// ordering cannot break by accident. The registry owns the store (the
/// transaction boundary, ADR-0012); the ops seam carries the store bound
/// (the `DomainFacade` precedent: the trait is provider-agnostic, the
/// concrete bound rides on the impl).
#[async_trait::async_trait]
impl<S, P, D> ProviderService for Registry<S, P, D>
where
    S: TxnSource + Clone + 'static,
    P: ProviderLane<Store = S::Conn> + Clone + Send + Sync + 'static,
    D: DomainFacade<S::Conn> + Clone + Send + Sync + 'static,
{
    /// The login (ADR-0014): one transaction — the ops seam runs the
    /// provider layer's login work (the scope check, the token exchange,
    /// the athlete wire-shape parsing, and the upsert), returning the
    /// identity and the admin flag.
    async fn login<'a>(
        &self,
        provider: Provider,
        code: &'a str,
        scope: &'a str,
        verifier: Option<&'a str>,
    ) -> TbResult<(UserId, bool)> {
        self.with_txn(|mut conn| async move {
            (
                self.ops
                    .login(provider, code, scope, verifier, &mut conn)
                    .await,
                conn,
            )
        })
        .await
    }

    /// The webhook intake (ADR-0014): one transaction — the ops seam runs
    /// the provider layer's intake work (the envelope parse, the secret
    /// verification, the event filtering, the timestamp parse, and the
    /// queue insert), then the wake per queued user (fire-and-forget).
    async fn accept_event(&self, provider: Provider, body: &str) -> TbResult<()> {
        let queued = self
            .with_txn(|mut conn| async move {
                (self.ops.accept_event(provider, body, &mut conn).await, conn)
            })
            .await?;
        // Fire the in-memory wake signal (spec §4.4) per queued user: a pure
        // signal to a running executor — it never spawns one, and the DB
        // queue is the source of truth, so a missed wake only delays the
        // event to the next spawn.
        for user_id in queued {
            self.wake(user_id).await;
        }
        Ok(())
    }

    /// The per-user sync (ADR-0014): one transaction — the ops seam reads
    /// the user's real provider in-transaction and enqueues a `Sync` event
    /// on their provider queue.
    async fn sync(
        &self,
        _session: Box<dyn Session>,
        user_id: UserId,
        event_time: i64,
    ) -> TbResult<()> {
        self.with_txn(|mut conn| async move {
            (self.ops.sync(user_id, event_time, &mut conn).await, conn)
        })
        .await
    }

    /// The deauthorization (ADR-0014): one transaction — the ops seam
    /// resolves the target's provider in-transaction, builds their session
    /// in-txn, then deauthorizes.
    async fn deauthorize(&self, mut session: Box<dyn Session>, tbid: UserId) -> TbResult<()> {
        self.with_txn(|mut conn| async move {
            (
                self.ops.deauthorize(&mut *session, tbid, &mut conn).await,
                conn,
            )
        })
        .await
    }

    /// The user delete (ADR-0014): one transaction — the ops seam resolves
    /// the target's provider in-transaction, builds their session in-txn,
    /// then deletes.
    async fn delete_user(&self, mut session: Box<dyn Session>, tbid: UserId) -> TbResult<()> {
        self.with_txn(|mut conn| async move {
            (
                self.ops.delete_user(&mut *session, tbid, &mut conn).await,
                conn,
            )
        })
        .await
    }

    /// The activity redirect URL (ADR-0014): one transaction — the ops seam
    /// runs the provider layer's `activity_url` op (keyed by the provider
    /// parsed from the activity id's prefix, which checks the activity's
    /// ownership), then the provider URL.
    async fn activity_url(&self, session: Box<dyn Session>, id: ActivityId) -> TbResult<String> {
        self.with_txn(|mut conn| async move {
            (self.ops.activity_url(session, id, &mut conn).await, conn)
        })
        .await
    }

    /// The gear redirect URL (ADR-0014): one transaction — the ops seam
    /// runs the provider layer's `gear_url` op (which checks the part's
    /// ownership). The one non-total op: the provider without a gear URL is
    /// the typed absence (`None`).
    async fn gear_url(&self, session: Box<dyn Session>, id: PartId) -> TbResult<Option<String>> {
        self.with_txn(
            |mut conn| async move { (self.ops.gear_url(session, id, &mut conn).await, conn) },
        )
        .await
    }

    /// The user redirect URL (ADR-0014): one transaction — the ops seam runs
    /// the provider layer's `user_url` op for the target's tbid (no
    /// session); each provider builds its own public profile page.
    async fn user_url(&self, id: UserId) -> TbResult<String> {
        self.with_txn(|mut conn| async move { (self.ops.user_url(id, &mut conn).await, conn) })
            .await
    }

    /// The user's provider identity (ADR-0014): one transaction — the ops
    /// seam runs the provider layer's `provider_of` lookup, derived from the
    /// provider-internal user data (the domain stores no provider).
    async fn user_provider(&self, id: UserId) -> TbResult<Provider> {
        self.with_txn(|mut conn| async move { (self.ops.provider_of(id, &mut conn).await, conn) })
            .await
    }

    /// The onboarding gear import (spec #1131): one transaction — the ops
    /// seam runs the provider layer's onboarding op (the guards, the
    /// in-transaction provider resolve, the driver's gear import, and the
    /// created parts read back as the `Summary`); the frame rides the
    /// delivery machinery after the commit (the route answers 204 — the
    /// chips arrive by frame).
    async fn onboard_gear(&self, session: Box<dyn Session>) -> TbResult<Summary> {
        // The acting rider's identity: the op acts on the session's user,
        // and the delivery context routes the frame.
        let user_id = session.user_id();
        let shop = session.shop();
        let mut store = self.source.begin().await?;
        let summary = self.ops.onboard_gear(user_id, &mut store).await?;
        store.commit().await?;
        // The onboarding parts are the rider's own gear by construction:
        // the delivery context's part owner is the acting user (no owner
        // lookup).
        self.core
            .deliver(
                DeliveryContext {
                    user_id,
                    shop,
                    part_owner: shop.map(|_| user_id),
                },
                summary.clone(),
            )
            .await;
        Ok(summary)
    }

    /// The onboarding activity sync (spec #1131): one transaction — the ops
    /// seam runs the provider layer's onboarding op (the guards, the status
    /// transition to completed, and the sync queued through the kit's
    /// sync-enqueue op — both halves commit together: no stuck state).
    async fn onboard_sync(&self, session: Box<dyn Session>, time: i64) -> TbResult<()> {
        let user_id = session.user_id();
        let mut store = self.source.begin().await?;
        self.ops.onboard_sync(user_id, time, &mut store).await?;
        store.commit().await?;
        Ok(())
    }

    /// The onboarding postponement (spec #1131): one transaction — the ops
    /// seam runs the provider layer's onboarding op (the uniform preamble:
    /// the in-transaction provider resolve plus the freeze gate, then the
    /// guards and the status transition to initial-sync-postponed).
    async fn onboard_postpone(&self, session: Box<dyn Session>) -> TbResult<()> {
        let user_id = session.user_id();
        let mut store = self.source.begin().await?;
        self.ops.onboard_postpone(user_id, &mut store).await?;
        store.commit().await?;
        Ok(())
    }

    /// The onboarding status (spec #1131): one transaction — the ops seam
    /// runs the provider layer's status read (the `user_provider`
    /// precedent): the op resolves the provider and reads the resolved
    /// driver's status row; the client's gating source for the dialog and
    /// the header.
    async fn onboarding_status(&self, user_id: UserId) -> TbResult<OnboardingStatus> {
        let mut store = self.source.begin().await?;
        let status = self.ops.onboarding_status(user_id, &mut store).await?;
        store.commit().await?;
        Ok(status)
    }

    /// The enabled providers (ADR-0016): the provider layer's config-derived
    /// set, in the `Provider` enum's definition order. No transaction: a
    /// pure config read.
    fn enabled_providers(&self) -> Vec<Provider> {
        tb_provider::enabled_providers().to_vec()
    }
}
