# tb_exec tests

All `tb_exec` tests run in-memory (no database): the executor loop's control flow is structured as pure units testable with a channel and dummy futures (no store, no database), and the seams the loop drives are `mockall` witnesses, not hand-rolled stores. There are three of them: the **transaction** seam ([`MockConn`], `Txn`-only), the **domain** seam ([`MockDomainFacade`]), and the **provider lane** seam ([`MockLane`]). The loop tests live in `executor/executor_tests.rs` (the `#[cfg(test)]` module declared in `executor.rs`). The `Registry` lifecycle is split (spec #697): the lifecycle-core tests (spawn, `status`, `wake`, `stop_all`, the shop/user push no-op + delivery, the `push_to_recipient_shops` fan-out) live in `registry/core.rs`'s `#[cfg(test)] mod tests` (the core is driven **directly**, not through the facade). The `Registry`'s forward suite (`registry/registry_tests.rs`) drives the **provider direct-ops** seam ([`MockProviderOps`] — the provider layer's `test-support` automock) — the forwards are pinned at the delivery seam, and the provider functions are mocked, never the provider crate's store types; the suite also pins the registry lifecycle the admin forwards drive (the rescan's `stop_all`, the per-user spawn, the shop-subscribe policy, the stream surviving a reap). The loop's control-flow tests, together with these registry pins, moved here from the executor-seam suite when the DB tier narrowed to what mocks cannot prove (ADR-0023, issue #1149) — `tb_sqlx`'s `executor_seam.rs` keeps only the transaction semantics, the SQL effects, and the canary (see [`sqlx.md`](sqlx.md)).

Shared conventions (the seam model, writing conventions, the mockall `.times` gotcha) are in [tests.md](../tests.md).

## Behavior ownership

`tb_exec` owns the **frame-push / orchestration logic**: the executor loop's control flow — message selection, the reclaim decision, the frame construction and routing, the backoff discipline, and the oneshot reply — driving the domain (the `ApiWrite`/`ApiRead` dispatch through the `DomainFacade` door) and the provider (the `ProviderLane`'s queue probe and event processing) inside transactions it owns, plus the registry's direct-op forwards (through the `ProviderOps` seam) and their delivery. The loop drives three seams — the transaction ([`MockConn`]), the domain ([`MockDomainFacade`]), and the provider lane ([`MockLane`]) — all described in Key infrastructure.

## Coverage

- **Reclaim decision** (`next_action`): prefer a pending write over everything, a ready Strava event when no write, reap with no streams, sleep while streams listen
- **Message selection** (`select_message`): an API write wins over a ready Strava event, a Strava event when no write is pending, idle when the queue is empty and no write, idle when the channel is closed, a Strava error is its own state, limited when a stop is active, a read wins over a ready Strava event, a wake fired before / while parked
- **Housekeeping** (`stop_remaining`): the queue probe reaps queued events past the deadline; an expired deadline reaps nothing
- **Backoff** (`DbBackoff`): doubles until the cap, resets after a success
- **Frame routing** (`push_frame` / `Core::deliver`): non-empty and tombstone-only summaries delivered, empty summaries skipped (the pusher's guard), the `DeliveryContext` carries the acting user, the session's shop, and the resolved part owner; the complete routing policy lives in `Core::deliver` (user context to the personal stream, shop context to the shop stream / the part owner / not the shop owner (except when the part owner), the shops-the-operation-touched fan-out, the cross-recipient notification routing, the recipient shop-stream fan-out, the shop-context personal-stream catch-up)
- **Per-request** (`run_request`): a read arriving during a sleep is taken immediately, a failed read never arms the backoff and the loop survives, a committed read resets the backoff, a shop-context write delivers the shop delivery context, a personal write delivers the personal delivery context
- **Loop end to end** (`executor/executor_tests.rs` — moved from the executor-seam suite, #1149): the real `LoopContext::run` over `FakeSource` / `MockDomainFacade` / `MockLane` — an idle loop with no streams reaps (`idle_loop_reclaims`), a read round-trips as a message (one loop-owned transaction, the oneshot reply, no frame pushed — `read_as_message_round_trip`), an attached stream keeps the executor alive past the idle window (`attached_stream_keeps_the_executor_alive`). The cancellation discipline: `a_read_arriving_mid_probe_begin_is_taken_and_the_loop_survives` (the behaviour pin — a read arriving while the probe's `begin` is in flight is taken and the loop survives) and `detached_begin_runs_the_inner_begin_to_completion_despite_cancellation` (the mechanism pin for `DetachedBegin` — the regression `txn.rs` names)
- **Registry lifecycle core** (`registry/core.rs`): the executor spawns on first demand and is `Running`, `stop_all` tears it down and the next demand respawns it, `wake` is a pure signal that never spawns, `push_to_shop` delivers to an open shop stream / is a no-op without a subscriber, `push_to_user` delivers to a running executor / is a no-op for a reaped one, the `deliver` routing policy (the shops-the-operation-touched fan-out, the cross-recipient notification routing, the recipient shop-stream fan-out, the shop-context personal-stream catch-up)
- **Registry forwards + lifecycle** (`registry/registry_tests.rs`, moved from the executor-seam suite): the gear-import forward delivers the op's `Summary` through the delivery machinery — the imported parts ride the user's personal stream as upsert entries of the frame, and the reply is the delivered frame; `accept_event` runs the intake in a transaction; `all_stats` returns the ops seam's rows; `trigger_processing` spawns an executor per queued user; `rescan` stops the executors; the shop-subscribe policy (a non-owner is `Forbidden` and opens no shop channel, the owner receives a stream receiver, and a shop-context `deliver` reaches the open shop stream); and the stream survives the executor's reap — driven through the `ProviderOps` seam mock (the mock lives in `tb_provider` under `test-support`; the provider functions are mocked, never the provider crate's store types, and the op's internals are `tb_provider`'s providerops suite's concern)

## Key infrastructure

All in `executor/executor_tests.rs` (the `#[cfg(test)]` module declared in `executor.rs`); the doubles and fixtures are widened to `pub(crate)` and imported (not copied) by the `registry/core.rs` and `registry/registry_tests.rs` tests.

**The seams (what the loop drives):**

- **`MockConn`** — a `mockall` `mock!` witness (`#[cfg(test)]`) carrying the `Txn` lifecycle (`commit`/`rollback`) — the `TxnSource::Conn` bound. The domain and provider work no longer rides it: it is just the transaction the loop opens, works in, and closes. It also carries the provider store markers as an unscriptable generic impl — the `DomainService` direct ops' `ProviderStore + Txn` bound: every marker method panics ("the direct-op forwards never reach the provider store"), a call is a test bug, and the impl is generic over the marker so the crate never names a provider's marker (ADR-0014). `#[async_trait]` on the `impl Txn` block is what makes the `async fn` methods desugar (see [`docs/research/mockall-conn-witness.md`](../../../docs/research/mockall-conn-witness.md) §1).
- **`MockDomainFacade`** — the `mockall` `#[automock]` witness for the `DomainFacade` door (the `exec`/`read`/`part`/`part_owner` dispatches), a crate-internal `cfg(test)` double generated on the `DomainFacade` trait in `facade.rs`. Generic over the store type `C`; the tests instantiate it over `MockConn` (the loop's transaction). Set expectations with the flat `expect_exec` / `expect_read` / `expect_part` / `expect_part_owner` API.
- **`MockLane`** — a `mockall` `mock!` witness for the `ProviderLane` seam (`facade`/`probe`/`process`, and the `Facade` associated type): the executor's door into the provider's queue (the probe's read-side housekeeping and the event processing). Its `Store` is `MockConn` (the `FakeSource`'s connection), so the loop's transaction ties to it; its `Facade` is `tb_provider::MockEntityFacade<MockConn>`. Its `Clone` is a fresh mock — the spawn tests use the `EmptyLane` double instead.

**The registry forwards' seam (what the `ProviderService` and `DomainService` forwards drive):**

- **`MockProviderOps`** — the `mockall` `#[automock]` witness for the `ProviderOps` door (the provider layer's direct ops — the trait and its concrete impl live in `tb_provider`'s `providerops.rs`), generated under `tb_provider`'s `test-support` feature. Generic over the store type `C`; the forward suite instantiates it over `MockConn` — the executor's suite mocks the provider functions and never names the provider crate's store types.

**The `TxnSource` / lane / pusher test doubles:**

- **`FakeSource`** — a `TxnSource` whose `begin` hands out the test's configured `MockConn` (one per loop-owned transaction) or fails (the DB-down corner); `FakeSource::parking_first` parks the first `begin` forever — the in-flight window a read arrives into (the probe-cancellation pin).
- **`committing_conn`** — a `MockConn` whose `commit` succeeds: the canned connection a probe or a message's loop-owned transaction closes with.
- **`SharedFacade`** — a `DomainFacade` double whose `Clone` **shares** the expectations (the mock behind an `Arc`): the registry spawns the loop with a facade clone, and the `#[automock]`'s `Clone` is a fresh mock — a spawned loop would carry no expectations.
- **`EmptyLane`** — a `Clone`-surviving lane whose probe always reports an **empty** queue: the registry lifecycle tests spawn real loops, and the spawn's lane must survive the core's clone.
- **`RecordingPusher`** — a `FramePusher` test double: records the `deliver` calls (the `DeliveryContext` and the `Summary`) so the loop's delivery intent is observable. `Clone` shares the recording (`Arc`), so a test keeps an observation handle after moving the pusher into the context.
- **`test_context`** — the loop's wiring and state (`LoopContext`), built with a `FakeSource`, a `MockDomainFacade<MockConn>`, a `MockLane`, a frame channel, and a `RecordingPusher`; the per-request tests (`run_request`) drive one message through the real loop.

**The dummy futures and fixtures:**

- **`ready_probe` / `Never`** — the canned queue-probe futures the `select_message` / `next_action` units test against (immediately-ready vs. never-ready).
- **fixtures** — `request(...)` (a `Request` bundling a write/read and its oneshot reply) and the canned domain values (`part_owned_by`, `summary_owned_by`, `summary_with_service`, `non_empty_summary`, `notification_part_registered`, `part_test_bike`, `user_record`). The set grows — the test module in `executor/executor_tests.rs` is the source of truth, so read it for the current fixtures.

## Writing new tests

```rust
use super::{test_context, run_request};
use crate::{FakeSource, MockConn, MockDomainFacade, MockLane, RecordingPusher};

#[tokio::test]
async fn my_test() -> TbResult<()> {
    // The transaction: a `Txn`-only `MockConn` the loop opens, works in, and
    // commits.
    let mut conn = MockConn::new();
    conn.expect_commit().returning(|| Ok(()));
    let source = FakeSource::with(conn);
    // The domain door: the dispatch is canned — the domain logic does not run
    // behind the mock.
    let mut facade = MockDomainFacade::new();
    facade.expect_read().returning(|_r, _s, _st| {
        Box::pin(async { Ok(ReadOutcome::Part(/* a canned Part */)) })
    });
    let ctx = test_context(
        source,
        facade,
        MockLane::new(),
        broadcast::channel(4).0,
        Box::new(RecordingPusher::new()),
    );
    // ... drive a `Request` through `run_request`; assert on the frame the
    // `RecordingPusher` recorded and the oneshot reply.
    Ok(())
}
```

- Script only the seam methods the operation calls — the `Txn` (`commit`/`rollback`) on `MockConn`, the dispatches on `MockDomainFacade`, the provider ops on `MockLane`.
- The pure control-flow units (`next_action`, `select_message`, `stop_remaining`, `DbBackoff`) take a channel and dummy futures (`ready_probe` / `Never`) — no `MockConn` at all.
- Canned domain values come from the fixtures (`summary_owned_by`, `non_empty_summary`, …).

## Gotchas

- **The seams are canned, the logic is real.** The per-request tests (`run_request`) assert on canned outcomes from the `MockConn` / `MockDomainFacade` / `MockLane` mocks: they verify the executor's behavior — how it drives the seams (`begin` → work → `commit`/`rollback`) and what it does with the results (frame routing, the backoff discipline, the oneshot reply) — not the seams' internal behavior. The domain logic runs for real behind the concrete `DomainFacadeImpl` in production, and the store's behavior (and the domain logic that runs over it) is verified against real Postgres in `tb_sqlx`'s seam suites (see [`sqlx.md`](sqlx.md)).
- **`mockall` is a `tb_exec` dev-dependency for the crate's own suite** — the `MockConn`, `MockLane`, and `MockDomainFacade` witnesses are crate-internal `cfg(test)` doubles; no production `pub` item depends on them. The `test-support` feature is what a *dependent's* test suite enables: it exists solely for the web layer's contract suite and gates the `DomainService` automock (`domain.rs`). The `ProviderService` and `ProviderOps` automocks live with their traits, in the provider layer (`tb_provider`'s `test-support` feature).
- **`#[async_trait]` on each `impl` block** is what makes the `async fn` methods desugar in the generated `mock!` code — a plain `impl` on the async methods does not compile.
- The loop computes no domain state of its own: it drives the `DomainFacade` dispatch and the `ProviderLane` ops inside transactions it owns, so a test that wants a domain result asserts on the frame the loop pushes, not on a store row.
