# Provider tests

Shared conventions (the seam model, writing conventions, the mockall `.times` gotcha, the shared provider kit) are in [tests.md](../tests.md).

## Modules

| Module | Responsibility |
|--------|---------------|
| `providerops.rs` | The provider layer's direct ops as a seam (ADR-0014): the `ProviderOps` trait — the fifteen ops the executor's registry forwards — and `ProviderOpsImpl`, the door's deep module: the `match provider` routing and the driver delegation as its private methods, the onboarding ops and `provider_of` forwarding to their modules' functions |
| `onboarding.rs` | The provider-owned first-run lifecycle (spec #1131, ADR-0022): the `OnboardingStatus` state (the status column lives on the driver user tables — read and written through the per-driver `Store` markers' status methods), the uniform preamble (resolve → enabled-gate → guard), the three transitions (`onboard_gear`, `onboard_sync`, `onboard_postpone`), and the status read (`onboarding_status`, resolving the provider and reading the resolved driver's row) |
| `facade.rs` | `EntityFacade` trait — the entity-op door (gear CRUD, user ops); `MockEntityFacade` via `#[automock]` |
| `queue.rs` | Provider-agnostic event-queue kernel (spec #1029): `get_event` (the read-side rules — rate-limit gate, latest-per-key dedup) and `fail_event` (the four-arm failure policy) — written once, generic over the `ProviderSpec` marker, driven through the single `Store` interface (the event identity is the marker's type-level accessors) |
| `strava/` | Strava driver: `user` (onboard, gear, stats), `event` (sync enqueue, processing — one event per `process` call), `gear`, `activity`, `session` (token cache) |
| `icu/` | intervals.icu driver: `user` (onboard, gear, stats), `event` (sync enqueue, processing — one event per `process` call, one `SYNC` batch per call), `gear`, `activity`, `http` |
| `test_support.rs` | Shared provider kit: canned-response kit (`queue`, `queue_error`, `requests`, `begin_test` — the one canned seam), the hermeticity guard (a script cannot leak across tests), and the dummy oauth client (`DummyClient`, `dummy_client`, `basic_dummy_client`) |

## Shared pattern

Each driver owns its **provider → domain mapping** (JSON → domain entities) and the driver-logic free functions over it. The logic runs for real against the driver's `MockStore<Spec>` (the `#[automock]` of the single `Store` trait); domain ops go through `MockEntityFacade` (`C` inferred as the mock store); the HTTP API is stubbed behind the shared canned-response kit. Assert on canned store outcomes for state; on `requests()` for API calls.

## Strava driver

- **`MockStore<StravaSpec>`** (`store.rs`) — the `Store` automock.
- **`strava_session` / `strava_admin_session`** (`strava/test_support.rs`) — build a `MockSession` with a warm `TokenCache` (no refresh). `strava_session` begins the thread-local canned-response scope. Extra: `deauthorizes() -> Vec<StravaId>` records `deauthorize()` calls.
- **JSON helpers**: `activity_json(id, type, gear)` (timestamp `1767348000`, distance `25000.0`, elevation `300.0`), `gear_json(id, frame_type)` (`None` = shoes), `strava_user(tbid, stravaid, enabled)`.

```rust
use crate::strava::test_support::{setup, gear_json};
use crate::test_support::queue;

#[tokio::test]
async fn my_test() -> TbResult<()> {
    let (mut store, _facade, _session) = setup();
    queue("/gear/b1", &gear_json("b1", Some(0)));
    // ...
    Ok(())
}
```

- The thread-local kit is the one canned seam: the process-wide global that once served the `tb_sqlx` executor-seam suite's spawned-thread session is retired (#1150, [ADR-0023](../../../docs/adr/0023-the-db-test-tier-proves-only-what-mocks-cannot.md)) — the seam suite scripts no canned responses, and the hermeticity guard (a script cannot leak across tests; the per-test scope opener clears the map) is pinned in the kit's own suite (`test_support.rs`).

**Gotchas:** `refresh_token().map(|t| t.secret())` borrows a local — use `.map(|t| t.secret().to_string())`. Test fn names must not shadow module functions under test. `42.into().method(...)` is ambiguous — use `StravaId::from(42)`.

## ICU driver

- **`MockStore<IcuSpec>`** (`store.rs`) — the `Store` automock.
- **`setup()`** (`icu/test_support.rs`) — builds a fresh `MockStore<IcuSpec>` + `MockEntityFacade` and calls `begin_test()`. No token cache to seed (icu tokens are durable, read from `icu_users`), so `setup()` is the only entry point.
- **Fixtures**: `icu_user(tbid, icuathlete, enabled)`, `user(id)`, `icu_id(n)`, `part(id, owner, what, source)`, `activity_json(id, type, gear)` (timestamp `1767348000`, distance `25000.0`, moving time `3300`, joules `4000.0`), `stub_activity_json(id, type)` (distance + moving_time null), `gear_json(id, type)`.

```rust
use crate::icu::test_support::{setup, activity_json};
use crate::test_support::queue;

#[tokio::test]
async fn my_test() -> TbResult<()> {
    let (mut store, _facade) = setup();
    queue("/activity/abc123", &activity_json("abc123", "Ride", Some("g1")));
    // ...
    Ok(())
}
```

- `icu_user(…, enabled)` sets `access_token` to `Some("test-token")` when enabled, `None` otherwise — read by `http::request_json` to authenticate.

### Test files

| File | Covers |
|------|--------|
| `providerops/providerops_tests.rs` | The direct ops (ADR-0014): the `match provider` routing and the driver delegation (the `ProviderOpsImpl` private methods) plus the ops forwarding to their modules' functions (`provider_of`, the onboarding ops) — over `DispatchStore` (the two providers' `MockStore`s composed, field by field) and `MockEntityFacade`, the arms' work running for real against the canned store outcomes |
| `unified/unified_tests.rs` | The unified lane's selection: an icu user's probe reads the **icu** queue (the `provider_of` lookup + the typed switch) — the regression the executor-seam suite once pinned end to end |
| `queue/queue_tests.rs` | The kit's event-queue kernel (spec #1029): `get_event` (the read-side rules — the rate-limit gate, the latest-per-key dedup, the drop-of-older), `fail_event` (the four-arm failure policy), and `insert_sync` (the one sync-enqueue op, issue #1127 — through both real markers), driven by a single `MockStore` over a test `ProviderSpec` marker — the marker's `Driver` is a `TestDriver` stub that implements the full driver trait (inert stubs for the provider-specific core, never called from the queue ops, plus a dummy client with locally-pointing auth/token URLs — spec #1062) |
| `activity/activity_tests.rs` | Activity import: JSON → `Activity` mapping, type mapping, stub detection, gear reference |
| `gear/gear_tests.rs` | Gear import: JSON → `Part` mapping, `into_partid` upsert |
| `event/event_tests.rs` | Event queue: `process` (one event per call), `process_sync` (one batch per call), `accept` |
| `user/user_tests.rs` | User ops: `upsert`, `get_all_stats`, `onboard`, token management |
| `http/http_tests.rs` | HTTP seam: `request_json` against canned responses |
