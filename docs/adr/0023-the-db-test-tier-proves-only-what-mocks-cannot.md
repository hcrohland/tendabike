# ADR-0023: The DB test tier proves only what mocks cannot prove

## Status

Accepted. The record of the test-tier contract for the executor path (the ProviderOps-door refactor, issues #1147–#1151): what the real-Postgres suite proves, and where everything else is proved instead. Sibling record to ADR-0014 (the provider axis) — that refactor dissolved the dispatch into the provider impl and moved the test tiers; this is the contract the moved tiers run under.

## Context

The executor-seam suite (`backend/sqlx/tests/executor_seam.rs`) grew into a broad DB-dependent suite — ~24 tests, hand-built assembly (each test building its own `Registry` and loop context), timing coupling (waits tuned to the loop's cadence), and a process-wide canned-response global (`CANNED_STRAVA`) kept alive for the sync-path tests' spawned-thread session. It proved a mix of two very different kinds of fact:

- transaction semantics and SQL effects — facts only real Postgres can prove (a rollback, an FK cascade, a column width);
- direct-op behaviour, the registry's delivery path, and the loop's control flow — facts a mocked `TxnSource` proves faster, hermetically, and without a database.

The mix had a cost on both sides: the mockable facts paid the full price of a Postgres run (setup, serialization, per-test reset, the canned-seam machinery), and the suite's breadth hid which tests were real-Postgres-only.

## Decision

**The DB tier proves only what mocks cannot prove.** `executor_seam.rs` keeps exactly three kinds of test:

- **Transaction semantics** — a failed write rolls back and the loop reclaims, a read sees every earlier write (the FIFO total order per user), the read is scoped to the request session's shop and the personal read stays personal.
- **SQL effects** — the end-to-end API write on the live adapter, the queue row's 64-bit owner column, the user delete's FK cascades (`notifications.recipient`, `shops.owner`).
- **The canary** — the scratch database is reachable.

Everything else lives in the DB-free tier: the direct ops' behaviour in `tb_provider`'s providerops suite (over the store mocks, the ops' private methods driven for real), the registry's delivery path pinned in `tb_exec`'s registry suite against `MockProviderOps`, and the loop's control flow in `tb_exec`'s executor suite over `FakeSource` / `MockDomainFacade` / `MockLane`. The rule for a new test: if its value is a real-SQL or real-transaction property, it goes in the DB tier; otherwise it goes in the DB-free tier.

## Rejected alternatives

- **Keep the broad seam suite.** Every op-behaviour and control-flow fact would keep paying the full cost of a Postgres run — hand-built assembly, timing coupling, and the process-wide canned seam — for facts the DB-free tier witnesses faster and hermetically.
- **Thin the DB tier to smoke-only** (the canary plus a happy path). Transaction semantics and SQL effects would lose their only proof: a mock cannot prove a rollback, an FK cascade, or a column width. Those are exactly the DB tier's job.

## Consequences

- The process-wide `CANNED_STRAVA` global is retired (#1150): it existed only for the DB suite's spawned-thread session, and post-migration no surviving DB-tier test drives provider HTTP. The thread-local kit (`tb_provider::test_support`) is the one canned seam; the hermeticity machinery built around the global (#1144 — the global and its reset under the suite's lock) is superseded by the kit's per-test scope opener, and the hermeticity guard (a script cannot leak across tests) now lives in the kit's own suite.
- Accepted loss (#1146, decided by the maintainer): the Postgres "there is already a transaction in progress" notice assertion is no longer pinned anywhere — the notice is a real-driver symptom the DB-free tier cannot witness. The known regression paths stay pinned: the behaviour pin (`a_read_arriving_mid_probe_begin_is_taken_and_the_loop_survives`) and the mechanism pin (`detached_begin_runs_the_inner_begin_to_completion_despite_cancellation` — the regression `DetachedBegin`'s doc names); the notice was a symptom-level duplicate.
- The seam suite shrinks to the surviving set and stops carrying the mockable facts; the moved suites run DB-free, and the suite's assembly stays local (the shared construction door for `Registry`/`LoopContext` is a separate candidate, out of this record's scope).
- The tier contract is the seam suites' doc boundary: `backend/docs/tests.md` and the per-crate guides describe what each tier owns under it.