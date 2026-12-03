# tb_axum tests

All tests run in-memory (no database; the DB boundary is a fast-failing source, not a real connection), with one exception: `#[ignore]`d real-database integration tests (`tests/dev_login.rs` and `tests/dev_login_configured.rs`, behind the `dev` feature) drive the dev-login offline and dev-build contracts against a live scratch Postgres and need `SCRATCH_DATABASE_URL` to run (see [tests.md](../tests.md) for the scratch-database convention). Unit tests are colocated in each module's `#[cfg(test)] mod tests` (`error.rs`, `oauth_common.rs`, `strava/webhook.rs`, `domain/partnote.rs`); router tests live in `lib_tests.rs` (the `#[cfg(test)]` module declared in `lib.rs`) and exercise the real router built by the private `routes()` helper. Shared conventions (the seam model, writing conventions, the mockall `.times` gotcha) are in [tests.md](../tests.md).

## Behavior ownership

`tb_axum` owns the **HTTP layer behavior**: status codes, JSON shapes, routing, the `Error` → response mapping, the SSE/stream surface, and the executor integration at the HTTP boundary (writes riding the executor, onboarding sync / postpone, webhook wake, executor reap and respawn). The whole suite runs against `MockServiceApi` (see Key infrastructure); loop + real-store truth lives in `sqlx/tests/executor_seam.rs` on real Postgres, and the read/write dispatch logic in the domain suite.

## Coverage

- **Error mapping** (`error.rs`): every `Error` variant → expected HTTP status + body text through `AppError::into_response()`
- **OAuth helpers** (`oauth_common.rs`): HMAC-SHA256 known-answer vector for `hmac_signature()`, `gentoken`/`getpath` roundtrip, corrupted-signature and malformed-state rejection, and the PKCE `gentoken_pkce`/`getpath_and_verifier` roundtrip (path + verifier, including a path with a literal `+`) with its corrupted-signature and verifier-less rejection
- **Webhook validation** (`strava/webhook.rs`): `Hub::validate()` accepts a valid subscribe, rejects wrong token / unknown mode
- **Partnote MIME** (`domain/partnote.rs`): file-extension → MIME type helper
- **Router boundaries** (`lib_tests.rs`, `test_app` fixture): public endpoints (`/api/types/*`, `/strava/callback`, `/strava/login`, `/strava/token`, `/logout`), 401 on unauthenticated `/api/*`, 404 (hidden) on admin-only routes for non-admins, 500 when an authenticated request reaches the DB layer, 405 wrong method, 404 unknown path
- **Executor and stream** (`lib_tests.rs`, `test_app_live` fixture): SSE `event-stream` + heartbeats, summary frames forwarded to the stream, an attached stream keeping the executor alive, writes riding the executor (201 with the created entity, 204 otherwise), onboarding sync / postpone, admin sync consuming the Strava queue, webhook wake draining the queue before the idle timeout, a wake never spawning a reaped executor, executor reap and respawn (including panic → dead → respawn), admin rescan answering 204 and stopping live streams, the hooks route being gone, and the full cutover scenario (write rides the stream, hooks gone)
- **Dev-login route** (the `dev` feature): the offline mint-and-seed case (the dev user's session minted, `?admin=1` accepted, the canonical fixture seeded, the dev user readable via `GET /api/user`) is covered by the `#[ignore]`d `tests/dev_login.rs` integration test on a real scratch database, and the dev-build contract (provider credentials *configured* — the `dev` feature forces the enabled set empty, so `GET /api/providers` answers `[]` and the dev login still mints) by the `#[ignore]`d `tests/dev_login_configured.rs` integration test in its own process

## Key infrastructure

All in `lib_tests.rs` (the `#[cfg(test)]` module declared in `lib.rs`).

- **`MockServiceApi`** (`tb_exec`) — the `mockall` service-API double the whole suite runs against: no loop, no in-memory store, no executor tokio plumbing. The mock's expectations (`.times(n)` + arg predicates) verify the handler called the right operation with the right args; the canned replies are the mock's; the error mapping (404/500/401/403/400/409/429) is the mock returning `Err(...)` directly — no failing `begin` anywhere.
- **`test_app(store, api, provider)`** — full production `Router` from `routes()` + `SessionManagerLayer` (tower-sessions `MemoryStore` sessions) + `AppState::new(api, provider)`.
- **`dev_test_router(api, provider, db_pool)`** (the `dev` feature; `#[doc(hidden)]` in `dev.rs`) — the production router plus the dev-login route over a `MemoryStore` session layer; the `tests/dev_login.rs` and `tests/dev_login_configured.rs` integration suites use it to drive the offline and dev-build contracts against a real scratch database.
- **`run` / `run_json` / `run_raw`** — `tower::ServiceExt::oneshot` roundtrip; returns `(StatusCode, HeaderMap, Vec<u8>)`. `run_raw` is the multipart/raw-body helper (raw bytes plus an explicit content type — `run_json` cannot carry one), and `run`/`run_json` are refactored on top of it.
- **`run_sse` / `read_sse_frames`** — GET a long-lived SSE endpoint and keep the body open (collecting it would hang); read frames with a per-frame timeout.
- **`user_cookie(store)` / `admin_cookie(store)`** — create a session via `RequestSession::new_dummy(is_admin)`, return the `id` cookie header.
- **`RequestSession::new_dummy(is_admin)`** — `#[cfg(test)]` constructor in `session.rs` (fields are private; always construct sessions this way in tests).
- **`CANNED_STRAVA` / `canned_strava(uri, json)`** — the test-only Strava canned-response hook (defined in the Strava module, see [strava.md](strava.md)); the onboarding path's gear-import fetches (`/athlete` + `/gear/{id}`) run against these canned responses offline.
- **`init_test_config_once()`** — `Once`-guarded test-process init: `tb_provider::init(ProviderConfig { … })` with fixed test credentials (so the redirect-URL assertions are deterministic, with no env vars to override) and `crate::oauth_common::init_csrf_key(&None)` (no secret, so the `CSRF_KEY` is a per-process random key, which is fine for token roundtrips).

## Gotchas

- Auth-gated and admin-gated routes are asserted by status alone (401 `Please login` / 404) — on the `test_app` fixture, anything past the extractors hits `FakeSource::begin`, fails with a `DatabaseFailure`, and yields 500, so don't assert deeper behavior there; use the `test_app_live` fixture for behavior beyond the gate.
- The concrete database never enters `tb_axum`: `start()` receives `tb_sqlx::DbPool` from the composition root (`app/src/main.rs` builds `DbPool::new(&database_url)` and passes it in), and the tests substitute `FakeSource`/`LiveSource` at the same `TxnSource` seam.
- The dev-login contracts (`tests/dev_login.rs`, `tests/dev_login_configured.rs`) are `#[ignore]`d and need `SCRATCH_DATABASE_URL` (a disposable Postgres) to run; each runs in its own process so it can initialize the provider crate its own way — `dev_login.rs` with no providers (the offline state) and `dev_login_configured.rs` with credentials configured (the `dev` feature forces the enabled set empty) — and the `lib_tests` contract suite is a separate process. Run them with `cargo test -p tb_axum --features tb_axum/dev --test dev_login -- --include-ignored` and `cargo test -p tb_axum --features tb_axum/dev --test dev_login_configured -- --include-ignored`.
