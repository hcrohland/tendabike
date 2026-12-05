# AGENTS.md

## Commands

- `cargo sqlx prepare` (run from `backend/sqlx/`) - Regenerate the crate-local offline query metadata in `backend/sqlx/.sqlx/`
- **rust-analyzer MCP**: direct tools for fast, incremental feedback (cheaper than a full `cargo` build). Set the workspace first: `rust-analyzer_rust_analyzer_set_workspace` with `"."` (the project root — the Cargo workspace root). Use `…_diagnostics` for compile feedback **between edits** (`cargo check` / `cargo test` stay the final gate), `…_rename` for symbol renames (workspace-wide, including a module's file), and `…_references` / `…_definition` / `…_symbols` / `…_hover` for cross-module navigation.

## Architecture

- **Crates**: `app` (binary), `axum` (web layer), `domain` (business logic), `provider` (provider-agnostic seams: the `EntityFacade` entity-op door, the `ProviderLane` lane seam, and the `strava` driver), `exec` (per-user executor — the `Txn`/`TxnSource` transaction seam), `sqlx` (PostgreSQL); the workspace root is the project root ([`Cargo.toml`](../Cargo.toml), where `target/` lives), not `backend/` — that directory only holds the crate subdirs.
- **Concepts follow the dependency graph (ADR-0013)**: a crate names only concepts from crates it depends on — in code and in doc comments; a concept crossing a missing edge is hidden coupling. [`ADR-0013`](../docs/adr/0013-concepts-follow-the-dependency-graph.md).
- **Layering**: domain traits in [`domain/src/traits/`](domain/src/traits/) → sqlx impls in [`sqlx/src/store/`](sqlx/src/store/) → axum handlers in [`axum/src/domain/`](axum/src/domain/); spec #446 §1 edges: `exec` → `domain` + `provider`, `sqlx` → `exec`, `axum` → `exec` (never `tb_sqlx` — it takes the `PgPool` for its `PostgresStore` session store).
- **The entity owns its store (ADR-0012)**: a store method (`<entity>_<op>`) is called only from its owning entity's code; a cross-entity need goes through the callee's entity method, never its store. Enforced by `.githooks/check-store-access.py`.

## Code Conventions

- **Module layout**: flat file modules — declare `mod foo;` with a `foo.rs` beside it; no `mod.rs`.
- **ID types**: newtype wrappers via `derive_more` (`UserId`, `PartId`, …); the inner field is private — compare/convert with `i32::from(id)`.
- **Error handling**: `TbResult<T>` = `Result<T, Error>` (domain, [`domain/src/error.rs`](domain/src/error.rs)); `ApiResult<T>` = `Result<Json<T>, AppError>` (HTTP mapping, [`axum/src/error.rs`](axum/src/error.rs)).
- **Transactions**: `let mut store = pool.begin().await?; … store.commit().await?` — commit is required after every `begin()`.

## Critical Gotchas

- **cargo sqlx**: run every `cargo sqlx` command from inside `backend/sqlx/` — only `tb_sqlx` uses the query macros, and its offline metadata is crate-local (`backend/sqlx/.sqlx/`); `--workspace` would write it to the workspace root instead.

## DB-to-Domain Mapping

- Helper functions in [`sqlx/src/lib.rs`](sqlx/src/lib.rs): `vec_into()`, `option_into()`, `into_domain()`.

## Tests

To verify your changes: `SQLX_OFFLINE=true cargo test > /tmp/t.log 2>&1` (the offline suites) and `SQLX_OFFLINE=true cargo test -- --ignored > /tmp/t.log 2>&1` (the `#[ignore]`d seam suites), then `grep "test result:" /tmp/t.log` after each run — every line should say `ok` and `0 failed`.

The `#[ignore]`d seam suites in `tb_sqlx` need `SCRATCH_DATABASE_URL` (a real Postgres) to run; if it's set, the two calls together run the full suite locally, as in CI.

```bash
SQLX_OFFLINE=true cargo test > /tmp/t.log 2>&1                # offline suites; grep the file
SQLX_OFFLINE=true cargo test -- --ignored > /tmp/t.log 2>&1   # the #[ignore]d seam suites; grep the file
SQLX_OFFLINE=true cargo test -p tb_<crate> > /tmp/t.log 2>&1  # one crate's DB-free suites
```

A format-only change (`cargo fmt`) is behaviour-preserving: `cargo check` is the sufficient gate — no need to re-run the full behavioral suite (the seam takes ~8s).

Before writing, changing, or exploring tests, read the shared guide — [./docs/tests.md](./docs/tests.md): the seam model, the shared writing conventions, the mockall `.times` gotcha, and a table linking each crate's guide.
