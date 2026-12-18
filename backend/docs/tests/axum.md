# tb_axum tests

All `tb_axum` tests run in-memory (no database — the contract suite runs against `mockall` mocks of the two service handles: no loop, no store, no executor tokio plumbing), with one exception: the `#[ignore]`d real-database dev-login integration test (see Gotchas). Unit tests are colocated in each module's `#[cfg(test)] mod tests` (`error.rs`, `oauth_common.rs`, `strava/webhook.rs`, `domain/partnote.rs`); router tests live in `lib_tests.rs` (the `#[cfg(test)]` module declared in `lib.rs`) and exercise the real router built by the private `routes()` helper; the `tests/dev_login.rs` + `tests/common/` integration suite (the `dev` feature) drives the dev-login contract against a live scratch Postgres. Shared conventions (the seam model, writing conventions, the mockall `.times` gotcha) are in [tests.md](../tests.md).

## Behavior ownership

`tb_axum` owns the **HTTP layer behavior**: status codes, JSON shapes, routing, the `Error` → response mapping, the SSE/stream wire shape, and the service forwards at the HTTP boundary (the onboarding routes, the webhook intake, the admin ops). The whole suite runs against `MockDomainService` + `MockProviderService` (see Key infrastructure) — the mock's expectations verify the handler called the right operation with the right args, and the canned replies are the mock's.

## Coverage

- **Error mapping** (`error.rs`): every `Error` variant → expected HTTP status + body text through `AppError::into_response()`
- **OAuth helpers** (`oauth_common.rs`): HMAC-SHA256 known-answer vector for `hmac_signature()`, `gentoken`/`getpath` roundtrip, corrupted-signature and malformed-state rejection, and the PKCE `gentoken_pkce`/`getpath_and_verifier` roundtrip (path + verifier, including a path with a literal `+`) with its corrupted-signature and verifier-less rejection
- **Webhook validation** (`strava/webhook.rs`): `Hub::validate()` accepts a valid subscribe, rejects wrong token / unknown mode
- **Log filter selection** (`lib_tests.rs`): `select_log_filter()` — a RUST_LOG environment filter wins over the config's `log_filter`, then the config's, then the default (`debug`)
- **Partnote MIME** (`domain/partnote.rs`): file-extension → MIME type helper
- **Router boundaries** (`lib_tests.rs`, `test_app` fixture): public endpoints (`/api/types/*`, `/strava/callback`, `/strava/login`, `/strava/token`, `/icu/login`, `/icu/token`, `/logout`, `/api/providers`), 401 on unauthenticated `/api/*` (the session extractor rejects before the mock — a call would panic), 404 (hidden) on admin-only routes for non-admins, 405 wrong method, 404 unknown path
- **Read and write routes** (`lib_tests.rs`): the read routes answering their canned `ReadOutcome`s (the user state, the export, the activity, the part, the part notes, the shops and subscriptions, the search, the admin stat read), the active-shop header scoping the read session (and not leaking across requests), the write routes answering 201 with the created entity / 204 (the mock's `Summary`), and the note file upload / download roundtrip
- **Streams and the service forwards** (`lib_tests.rs`):
  - SSE wire contract over the mock: `text/event-stream` + `: ping` heartbeats, a frame pushed on the mock's broadcast forwarded as a `data:` event, a clean reap settling the stream (re-subscribe, later frames still forwarded), a dead executor ending it
  - Onboarding: the routes answering 204 with their guards (400 on a violated guard), the bare status endpoint (404 on the provider resolve's `NotFound`), the provider-prefixed onboarding paths not routed
  - Admin and webhook: the admin rescan answering 204 and the admin triggers (the batched sync, the per-user drain) answering 200, the webhook accepting the raw body (200)
- **Dev-login route** (the `dev` feature): the offline mint case (over a populated database — the dev user's data loaded by the `db-populate` prep step — the dev user's session minted, `?admin=1` accepted, the dev user readable via `GET /api/user`) and the unpopulated case (`409` whose body names the `db-populate` command) are covered by the `#[ignore]`d `tests/dev_login.rs` integration test on a real scratch database — the route is config-invariant (the provider-configuration difference is invisible to it), so a configured-credentials variant adds no coverage. The credential blanking itself (`blank_dev_credentials` in `lib.rs`) is unit-tested in `lib_tests.rs`

## Key infrastructure

All in `lib_tests.rs` (the `#[cfg(test)]` module declared in `lib.rs`).

- **`MockDomainService` + `MockProviderService`** (`tb_exec` / `tb_provider`, under `test-support`) — the two service doubles the whole suite runs against: no loop, no in-memory store, no executor tokio plumbing. The mocks' expectations (`.times(n)` + arg predicates) verify the handler called the right operation with the right args; the canned replies are the mocks'; the error mapping (404/500/401/403/400/409/429) is the mock returning `Err(...)` directly — no failing `begin` anywhere.
- **`mock_ctx()` / `build_app(store, mock, provider)`** — one contract test's fixture: the session store (`MemoryStore`), the two mocks, and the production router built over them (set the expectations before building).
- **`test_app(store, domain, provider)`** — full production `Router` from `routes()` + `SessionManagerLayer` (tower-sessions `MemoryStore` sessions) + `AppState::new(domain, provider, heartbeat_interval)` (the tests inject a fast heartbeat so the stream suite runs in sub-second wall-clock).
- **`dev_test_router(domain, provider)`** (the `dev` feature; `#[doc(hidden)]` in `dev.rs`) — the production router (the dev-login route nested at `/dev` by the `dev` feature) over a `MemoryStore` session layer; the `tests/dev_login.rs` integration suite uses it to drive the dev-login contract against a real scratch database.
- **`tests/common/`** (the `dev` feature) — the shared helpers the `tests/dev_login.rs` suite drives: `dev_login_app(provider_config, db_name, populate)` (the once-per-process provider init, a clean scratch database, the `db-populate` prep step (`tb_sqlx::snapshot::populate`) when asked to populate, the `Registry` over it, and the `dev_test_router` app) and `run(app, method, uri, cookie)` (the `oneshot` roundtrip).
- **`run` / `run_json` / `run_with_body` / `run_raw` / `run_headers`** — `tower::ServiceExt::oneshot` roundtrip; returns `(StatusCode, HeaderMap, Vec<u8>)`. `run_raw` is the multipart/raw-body helper (raw bytes plus an explicit content type — `run_json` cannot carry one), and the rest are refactored on top of it.
- **`run_sse` / `read_sse_frames`** — GET a long-lived SSE endpoint and keep the body open (collecting it would hang); read frames with a per-frame timeout.
- **`user_cookie(store)` / `admin_cookie(store)`** — create a session via `RequestSession::new_dummy(is_admin)`, return the `id` cookie header.
- **`RequestSession::new_dummy(is_admin)`** — `#[cfg(test)]` constructor in `session.rs` (fields are private; always construct sessions this way in tests).
- **`init_test_config_once()`** — `Once`-guarded test-process init: `tb_provider::init(ProviderConfig { … })` with fixed test credentials (so the redirect-URL assertions are deterministic, with no env vars to override) and `crate::oauth_common::init_csrf_key(&None)` (no secret, so the `CSRF_KEY` is a per-process random key, which is fine for token roundtrips).

## Gotchas

- Auth-gated and admin-gated routes are asserted by status alone (401 `Please login` / 404) — the extractors reject before the service handles, and the mocks carry no expectations there (any call would panic); script the mock's reply for behavior beyond the gate.
- The concrete database never enters `tb_axum`'s request path: `start()` receives the raw `PgPool` from the composition root (`app/src/main.rs` connects it from the config URL) — it is the session store's (`PostgresStore`), not a seam type — and the request path is the two `Arc<dyn _>` service handles, which the contract suite mocks; no `TxnSource` is involved at all.
- The dev-login contract (`tests/dev_login.rs`) is `#[ignore]`d and needs `SCRATCH_DATABASE_URL` (a disposable Postgres) to run; it runs in its own process so it can initialize the provider crate with no enabled providers (the offline state) — the `lib_tests` contract suite initializes it with providers enabled and is a separate process. Run it with `cargo test -p tb_axum --features tb_axum/dev --test dev_login -- --ignored`.
