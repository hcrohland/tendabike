# AGENTS.md

**TendaBike** - A bike maintenance tracker that syncs with Strava: users track parts, schedule services, and log cycling activities imported from Strava.

## Working rules

- Work from the interface, not through it. A type's public interface — its module doc and method signatures — is the complete specification. Confirm it with 1–3 representative usages. When the interface is unchanged, callers are out of scope; when calling a function, its internal dependencies are out of scope. Drop into implementation only to modify the type, debug, or when the contract is too thin to decide.
- A crate or package knows only itself and the bundled interfaces of its direct dependencies — never their implementation; reading past the bundle is out of scope. A dependency's interface reaches a consumer as one shape per concern: the provider surface arrives as one router, the provider ops as one facade. A consumer that reassembles a dependency's parts — mounting routes from two modules, or driving a dependency's store seam to test code that depends on its functions — has crossed from the interface into the implementation. A crate bundles its own interface the same way: its concerns reach its consumers whole.
- Keep batch size one: draft a unit, write it, confirm it landed, then draft the next — one ticket per create, one file or function per edit. Each unit's content is written after the previous one lands, not drafted in a batch up front.
- Formatting is done by external formatters, never by hand: write the code, then run cargo fmt (Rust) or npm run format from the repo root — the Cargo workspace root; `backend/` has no `Cargo.toml`.
- Generated files and their checksums come from the generator, never by hand: edit the source and re-run the tool (e.g. `cargo sqlx prepare` for `backend/sqlx/.sqlx/`), and let it rewrite its outputs. Never edit a generated file, rename one, or compute/patch its checksum. The snapshot fixture (`backend/sqlx/src/prepopulated_data.rs`) is the one generated file with a non-trivial rebuild (it needs a scratch Postgres) — its regeneration and the field-level-change path are in [`backend/docs/tests/domain.md`](backend/docs/tests/domain.md) ("Fixture regeneration").
- The local test gate is the full suite of each stack your change touches; CI is the cross-stack gate. A frontend-only change never runs `cargo test`. The gate runs after formatting and is the last verification step before commit.
- Save test output to a file and slice from the file (`cargo test > /tmp/t.log 2>&1`, then grep it), not pipes — one run, unlimited re-reads.

## Backend layout

A Cargo package's directory is its name without the `tb_` prefix: `tb_provider` → `backend/provider/`.

## Domain

- Each entity lives in both halves: `backend/domain/src/entities/<name>.rs` and `frontend/src/lib/<name>.ts`.

## Database

Any database operation — a query, a migration, or the offline cache — follows the workflow in [`backend/docs/database-changes.md`](backend/docs/database-changes.md).

## Documentation

- User guide (end-user-facing): lives in the app — the about page is the entrance (`frontend/static/content/about.md`), topics are `frontend/static/content/about/*.md`, served at `/about/[page]` via the `ContentPage` pipeline.
- Admin/operator guides (setup and troubleshooting): [`docs/guides/admin/`](docs/guides/admin/) — general instance setup, plus the [Strava](docs/guides/admin/strava-provider.md) and [intervals.icu](docs/guides/admin/icu-provider.md) provider guides.

## Commit rules

- Flow, in order: finish the work → if on `main` or a detached HEAD, create a feature branch from a freshly fetched `main` (`git fetch origin && git switch -c <branch> --no-track origin/main`) → commit optimistically (run `git commit` directly; fix and re-commit on hook failure) → push to the feature branch (`git push -u origin <branch>` — the branch has no upstream yet, so `-u` sets it) → if the work is on an issue, comment on it with the commit SHA.
- Commit titles name the change; the issue number goes in a `Closes #N` line in the body, one per issue. `Closes #N` auto-closes the issue on merge, so use it in the commit body — do not call the issue API to change the issue's state.
- Never bypass the pre-commit hook with `--no-verify` or `-n` — make the checks pass instead.
- Never amend or rebase a pushed commit — it severs the branch from its PR and force-pushes are rejected. Make a follow-up commit instead.

## Agent skills

- Issue tracker: when working with issues or specs, read [`docs/agents/issue-tracker.md`](docs/agents/issue-tracker.md).
- Pull requests: the PR lifecycle lives in [`docs/agents/pull-requests.md`](docs/agents/pull-requests.md).
- Triage labels: five-role vocabulary, each label string equal to its role name; see [`docs/agents/triage-labels.md`](docs/agents/triage-labels.md).
- Domain docs: single-context `GLOSSARY.md` and `docs/adr/` at the repo root; see [`docs/agents/domain.md`](docs/agents/domain.md).
- Domain flow: when adding or modifying a mutating operation — a domain operation, an endpoint that serves it, or its client merge — read [`docs/agents/domain-flow.md`](docs/agents/domain-flow.md) first; the domain layer computes everything and responses cover the whole `Summary`.
- New entity: when adding a new entity, follow the wiring checklist in [`docs/agents/new-entity.md`](docs/agents/new-entity.md).
