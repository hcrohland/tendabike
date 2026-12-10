# ADR-0023: The registry's facade and lifecycle core stay split

## Status

Accepted.

## Context

The `Registry` (`backend/exec/src/registry.rs`) and its lifecycle core (`backend/exec/src/registry/core.rs`, split from the facade per spec #697) read as a shallow pairing: the facade's `wake`, `stop_all`, `send_frame`, `status`, `shop_open`, and `FramePusher::deliver` are each a one-line delegation to the core, `exec_field` closes an apparent cycle by handing the loop `Box<dyn FramePusher> = Box::new(self.clone())` (the loop's frames come back through the facade into the core that spawned it), and the core's own tests construct `Core::new` directly — which looks like the tests bypassing the facade to reach it. An architecture review therefore proposed folding the core into the `Registry`.

The split is deliberate, and each surface that reads as friction is the seam paying:

- **The core is generic-free on purpose.** It owns no `TxnSource`, no `DomainFacade`, no lane — those arrive as parameters to `exec_field`/`ensure_running`. The facade owns the generics (`S`, `P`, `D`) and the transaction boundaries; the core owns the two `Arc<Mutex<…>>` maps and the spawn/reap/respawn/wake/stop-all machinery.
- **The core tests constructing `Core` directly is the seam's payoff, not a bypass.** "How does an executor stay alive" is verifiable in isolation with injected fakes (`FakeSource`, `MockDomainFacade`, `MockLane`, `RecordingPusher`) — dependencies accepted as parameters, never created.
- **`FramePusher` is a real seam**: two adapters (production: the `Registry` clone; tests: `RecordingPusher` and the seam suite's doubles). It is also what keeps the executor's `LoopContext` from naming the `Registry` — a circular module dependency inside the crate.
- **The "cycle" is intrinsic.** A spawned task needs a handle to deliver frames to its owner; the clone shares the core's `Arc` maps. Removing the trait does not remove the cycle — it makes the loop name a concrete type and loses the test double.

## Decision

**The facade/core split stays. The core remains generic-free and source-agnostic; the facade remains the owner of the seams (`TxnSource`, `DomainFacade`, `ProviderLane`, `FramePusher`) and of the transaction boundaries; the forwarding methods are the accepted interface cost of the seam.**

The deletion test was applied and fails: merging the core into the `Registry` deletes six one-line delegations, but leaks the `S`/`P`/`D` generics into the lifecycle machinery and costs the core its "construct directly, fakes injected" test property — complexity redistributes rather than concentrating.

## Rejected alternatives

- **Fold `Core` into `Registry` and deliver via the concrete type.** Rejected: the generics leak into the lifecycle machinery, the isolated core tests must construct a fully generic `Registry` (including an `Arc<dyn ProviderOps>` they do not exercise), and the `LoopContext` → `Registry` naming cycle reappears inside the crate.
- **Drop the `FramePusher` trait and pass a closure.** Rejected: the seam has two adapters, and the closure would have to outlive the spawn — the same clone-by-value the trait boxes today, with the test double lost.
- **Keep the split but thin the facade's docs.** The one accepted sliver: the delegations and the core methods each carry a doc paragraph, so the same contract is written twice. That is a docs cleanup, not a structural change — and it does not reopen the split.

## Consequences

- Future architecture reviews should not re-propose the merge: the six forwarding methods and the self-clone are the seam's interface cost, evaluated and kept.
- The core's test property is load-bearing: new lifecycle machinery belongs in `core.rs` with its dependencies as parameters, so "how does an executor stay alive" stays verifiable without the facade, the generics, or a database.
- The `FramePusher` seam stays trait-shaped for as long as it has more than one adapter; if the test doubles ever go, the trait question reopens on its own evidence.