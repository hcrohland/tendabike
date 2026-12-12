# Backend tests (shared)

Shared conventions for every `tb_*` test suite. Each crate's guide covers its own doubles, fixtures, coverage map, and crate-specific gotchas — read the one for the crate you're touching:

| Crate | Guide |
|-------|-------|
| `tb_domain` | [domain.md](tests/domain.md) |
| `tb_provider` | [provider.md](tests/provider.md) |
| `tb_axum` | [axum.md](tests/axum.md) |
| `tb_exec` | [exec.md](tests/exec.md) |
| `tb_sqlx` | [sqlx.md](tests/sqlx.md) |

The run recipe is in [`AGENTS.md`](../AGENTS.md) → *Tests*.

## The seam model

Every suite runs the crate's own logic for real and scripts only its I/O seams, delegating the behaviour it doesn't own to the suite that does. The DB tier — `tb_sqlx`'s `#[ignore]`d seam suites on real Postgres — proves only what mocks cannot prove: transaction semantics, SQL effects, the canary (the tier contract: [ADR-0023](../../docs/adr/0023-the-db-test-tier-proves-only-what-mocks-cannot.md)). Everything else is DB-free.

| Crate | Owns | Scripts (mocks) | Delegates to |
|-------|------|-----------------|--------------|
| `tb_domain` | domain results (`Summary`, `TbResult`) | the store seam (`MockStore`) | store I/O → `tb_sqlx` |
| `tb_provider` | the provider logic: the direct ops (the `ProviderOps` impl), the driver logic, the provider → domain mapping | the provider store seam (`MockStore<Spec>`) and the entity-op facade (`MockEntityFacade`); `MockProviderOps` (under `test-support`) is the seam mock `tb_exec`'s suite scripts | store I/O → `tb_sqlx`; domain results → `tb_domain` |
| `tb_exec` | frame-push / orchestration: the loop's control flow, the registry's delivery path | the loop's seams (`MockConn`, `MockDomainFacade`, `MockLane`) and the provider direct-ops seam (`MockProviderOps`) | store I/O → `tb_sqlx`; domain results → `tb_domain`; provider mapping and op behaviour → `tb_provider` |
| `tb_axum` | the HTTP layer (status, JSON, routing, `Error`→response, SSE) | the domain (`MockDomainService`) and the provider service (`MockProviderService`) | loop control flow → `tb_exec`; store + transaction truth → `tb_sqlx`; domain dispatch logic → `tb_domain` |
| `tb_sqlx` | store I/O + the executor's transaction semantics, SQL effects, and canary, on real Postgres | nothing at the store level | domain results → `tb_domain`; orchestration → `tb_exec` |

## Writing tests

- `#[tokio::test]` for async; return `TbResult<()>` so `?` propagates domain errors with context.
- Script only the seam methods the operation under test calls. Every double is stateless: an unscripted call panics — a test bug, not a store/seam bug.
- Canned rows and domain values are struct literals (domain entities have pub fields); the suites have no wall clock, so every fixture time is a fixed value.

## Gotchas

- **mockall 0.15:** an `expect_*()` with no `.times(n)` is satisfied by zero calls — pin `.times(n)` to assert a call happens (or `.times(0)` that it doesn't), else a test passes without the behaviour it gates.
- **Worktrees:** `backend/sqlx/.env` is untracked, so a fresh worktree runs the seam suites off the devcontainer's `SCRATCH_DATABASE_URL` instead. Builds can reuse the main checkout's warm cache with `CARGO_TARGET_DIR=<main-checkout>/target` — cargo locks per artifact, so concurrent use is safe. `node_modules` is untracked too — the hook runs the frontend checks on any commit staging `frontend/` files (a merge from main counts), so run `npm ci` at the worktree root before the first such commit.

## The shared provider kit

The provider HTTP seams share one canned-response kit, `tb_provider::test_support` (`provider/src/test_support.rs`): the per-thread `thread_local` map is the only scripted-response store — the kit is the one canned seam. The kit owns the map and the accessors below; each driver's seam keeps only its fixture constructors and its provider-specific extras (e.g. Strava's deauthorization recorder and token-cache seeder). The hermeticity guard — a script cannot leak across tests — is pinned in the kit's own suite. The shared surface:

- `begin_test()` — reset the map to a fresh state and mark the thread in test mode (per-test isolation); driver `setup()` helpers call it
- `in_test_mode()` — whether the thread is in test mode
- `queue(uri, json)` — script a JSON response body for an **exact** request URI (FIFO per URI)
- `queue_error(uri, error)` — script an error for an exact URI
- `pop_test_canned(uri, provider)` — the seams' read-side entry: records the request, returns the queued body/error; in test mode an unqueued URI yields `Error::BadRequest`
- `requests() -> Vec<String>` — every requested URI, in order (assert on it to verify API calls)
