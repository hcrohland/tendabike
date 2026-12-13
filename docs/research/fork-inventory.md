# Fork inventory: what TendaBike gives the holiday-home app

Ticket #1188 (wayfinder map #1187). Question: what does this codebase provide
that a private holiday-home booking app needs — and what is
Strava/bike-specific and must be stripped? This is a keep/strip list for the
fork-&-strip-plan ticket (#1192). Sources are cited inline as repo paths; all
claims were read from the code on `main` at the time of writing.

## 1. Auth / sessions

**Keep (adapt) — the session plumbing; the login flow itself is OAuth-only and does not transfer directly.**

- There is **no email/password authentication**. Login happens exclusively
  through an activity-provider OAuth flow (Strava or intervals.icu): the
  provider callback writes the session and upserts the user
  (`backend/axum/src/domain/user.rs`, spec #558 §5.2). A holiday-home app
  will need real account auth — that is **new work, a gap, not a keeper**.
- Generic and reusable:
  - `backend/axum/src/session.rs` — the acting-session type over
    `tower-sessions`: identity half in the session cookie, per-request
    context half in a header (ADR-0009). The tower-session +
    `PostgresStore` wiring (`backend/axum/src/lib.rs`, `start()`) is
    provider-agnostic.
  - `backend/axum/src/oauth_common.rs` — the HMAC-signed CSRF state token
    and shared callback-completion machinery; provider-agnostic and
    reusable if the fork keeps any OAuth login (e.g. a social provider),
    otherwise strip with the providers.
  - The `users` table (`id, name, firstname, is_admin, avatar`,
    `backend/sqlx/migrations/20250101000000_initial_schema.up.sql`) and
    `backend/domain/src/entities/user.rs` are generic — keep the shape,
    extend for the fork's needs.
  - The `is_admin` flag and the admin route guard (`AxumAdmin` marker,
    `backend/axum/src/domain/user.rs`) transfer as-is.

## 2. Email sending

**Does not exist — a gap.** No mailer, SMTP, or `lettre`/`mailer` crate
anywhere in the workspace (grep over `backend/` returns nothing). The only
outbound messaging is in-app notifications (below). The fork must add email
sending from scratch (booking confirmations, etc.).

## 3. Background jobs / scheduling

**No cron/scheduler exists.** What exists is a per-user event/write
processor, which is partially reusable:

- `backend/exec/` — the per-user executor (ADR-0012): one long-lived task
  per user consumes an in-memory API-write channel and a provider event
  queue, runs each message in one transaction, publishes the resulting
  `Summary` to the user's SSE streams, and is reaped when idle. The
  transaction seam (`Txn`/`TxnSource`), the registry, and the
  serialize-per-user + fan-out pattern are generic architecture — **keep as
  the write pipeline**; the Strava-event-draining half of it is specific.
- `backend/provider/src/queue.rs` — the provider-agnostic event-queue
  kernel (read-side rules, rate-limit gate, dedup, failure policy), written
  once and generic over the provider spec. **Keep the kernel shape**; a
  holiday-home app likely does not need a webhook event queue at all, so
  this may be strippable wholesale once providers go.
- SSE push (`backend/axum/src/stream.rs`, `/api/user/stream`) — generic
  live-update transport; the client half is `frontend/src/lib/stream.ts`.
  **Keep** (useful for booking-status updates between guests/owner).
- In-app **notifications** ride the `Summary` as their own map and fan out
  to recipient streams (`docs/agents/domain-flow.md`, "Notifications";
  `backend/domain/src/entities/notification.rs`) — a generic
  domain-operation-created-message mechanism. **Keep the pattern**; it can
  carry booking requests/confirmations in-app even without email.

## 4. Deployment config

**Keep (strip the provider env vars).**

- `Dockerfile` — multi-stage: cargo-chef Rust build (offline `SQLX_OFFLINE`)
  + node SvelteKit static build, assembled into a `scratch` image where one
  binary serves the API and the static frontend. Fully generic apart from
  image name and binary name — **keep**.
- `backend/app/src/config.rs` + `AxumConfig` (`backend/axum/src/lib.rs`) —
  env resolution: `DATABASE_URL`, `DOMAINNAME`, `BIND_ADDR`, `STATIC_WWW`,
  `CSRF_SECRET` are generic; `STRAVA_*` / `ICU_*` credential variables are
  **strip** (the optional-credentials/graceful-freeze pattern, ADR-0016, is
  a nice template if the fork has any optional integrations).
- `.github/workflows/test.yml` (svelte + rust jobs, seam suite against real
  Postgres) and `.github/workflows/docker-image.yml` (ghcr build with
  buildkit remote cache) — **keep**, rename.
- `docs/guides/admin/index.md` — instance-setup guide structure is a
  template; the provider guides (`strava-provider.md`, `icu-provider.md`)
  are **strip**.

## 5. Crate / module layout

**Keep the workspace shape minus `tb_provider`.** Six-crate Cargo workspace
(root `Cargo.toml`):

| Crate | Role | Verdict |
|---|---|---|
| `backend/app` | composition root: env config, pool, wiring, `start()` | keep |
| `backend/domain` | pure domain: entities, `Summary`, store traits, test doubles | keep (replace entities) |
| `backend/axum` | web layer: routes, session, SSE, errors | keep (strip strava/icu modules) |
| `backend/sqlx` | Postgres adapter: migrations, stores, offline `.sqlx/` | keep (fresh migrations) |
| `backend/exec` | per-user executor / write pipeline | keep (see §3) |
| `backend/provider` | Strava/ICU drivers, OAuth, queues, lanes | **strip entirely** |

The naming convention (crate `tb_x` → directory `backend/x`), the
composition-root pattern (`backend/app/src/main.rs`), and the workspace
lint profile (`todo`/`unimplemented` denied, `dead_code` forbidden,
`debug = 1` for tests) all transfer unchanged.

## 6. Domain-flow conventions

**Keep — these are architecture, documented in `docs/agents/domain-flow.md`
and `GLOSSARY.md`.** The load-bearing rules that transfer:

- The domain layer is the only thing that computes entity state; every
  mutation computes side effects inline in one transaction and returns the
  `Summary` of everything touched (with tombstones for deletes).
- API handlers and event webhooks are only triggers: they enqueue on the
  user's executor; the client's single path into entity state is
  `updateSummary` over SSE frames, plus a one-shot hydration snapshot
  (`GET /api/user/summary`).
- Write contract: creates answer `201` with the created entity; side-effect
  mutations answer `204` and reach the client as a frame.
- Store seam: domain is storage-agnostic behind traits
  (`backend/domain/src/traits/`); Postgres is the production adapter;
  DB-free suites run over `mockall` doubles; entity-owns-its-store is
  machine-checked (`.githooks/check-store-access.py`).
- The 201/204 recipe, the `new-entity.md` wiring checklist, and the
  documentation discipline (module docs as spec) are process assets.

What does **not** transfer: the concrete domain operations (activity
`register`/`Factor`, attachment walking, usage accounting) and the ADRs
numbered for bike concepts — though several ADRs are generic architecture
worth re-reading: 0002 (client-side derivatives), 0008 (guards where the
invariant lives), 0009 (per-request context), 0012 (executor drives domain),
0014/0015 (one interface / facade imports), 0016 (graceful freeze of
disabled integrations), 0019 (uniform color prop).

## 7. SvelteKit frontend patterns

**Keep the stack and the state machinery; strip the bike UI.**

- Stack: SvelteKit 3 + Svelte 5 runes + `adapter-static` (the SPA is built
  static and served by the Rust binary — no SSR), Tailwind 4 + flowbite-svelte,
  vitest + @testing-library/svelte, prettier
  (`frontend/package.json`).
- i18n: paraglide/inlang with message files in `frontend/messages/`
  (English + German + German-Switzerland) — **keep** (holiday-home guests
  are likely multilingual).
- Reusable client primitives (`frontend/src/lib/`):
  - `mapable.svelte.ts` — the `mapableState` collection factory
    (`setMap`/`updateMap`/`deleteItem` over `$state` records of entities by
    id) and `state-object.md` conventions.
  - `stream.ts` — the single SSE frame handler feeding `updateSummary`.
  - `utils.ts` — `myfetch`/`handleError`; the 401-redirect-to-about flow in
    `user.svelte.ts` (`initData`/`refresh`).
  - `ContentPage.svelte` + `frontend/static/content/*.md` — static
    markdown content pipeline (about pages, data protection) served at
    `/about/[page]` — **keep** (needed for terms/privacy of a booking app).
  - Entity-class-per-file pattern (`part.ts` as reference client handler)
    and the mirrored `frontend/src/lib/<name>.ts` ↔
    `backend/domain/src/entities/<name>.rs` split (AGENTS.md "Domain").
- Strip: `Activity/`, `Part/`, `Service/`, `ServicePlan/`, `Shop/`,
  `Spares/`, `Attachment/`, `Usage/`, `Statistics.svelte`, `ToyGroup.svelte`,
  the matching routes (`activities`, `part`, `plans`, `shops`, `spares`,
  `stats`, `cat`, `subscriptions`, `register`), `csvimport.ts`
  (Strava CSV import), `provider.svelte.ts` / `onboarding.svelte.ts`
  (provider onboarding gate).

## 8. Entities: generic vs bike-specific

| Entity | Source | Verdict |
|---|---|---|
| user | `entities/user.rs`, `users` table | keep (extend) |
| notification | `entities/notification.rs` | keep pattern; retarget kinds |
| shop / subscription | `entities/shop.rs` | concept only — a delegated space with owner/subscriber lifecycle; the fork may reuse the *shape* for owner/guest, but the code is shop-specific: treat as reference, not keeper |
| activity, usage, part, attachment, service, service_plan, partnote | `entities/` | strip (bike maintenance core) |
| strava_users, strava_events, icu tables | migrations | strip with `tb_provider` |

## 9. Summary for #1192

**Keep:** six-crate workspace minus provider; composition root; tower-session
auth plumbing; per-user executor + SSE stream + Summary/hydration lanes;
domain-flow conventions and store-seam testing discipline; static-adapter
SvelteKit + paraglide i18n + mapableState/stream/myfetch client machinery;
ContentPage pipeline; Dockerfile + CI + admin-guide structure; users table
and notification pattern.

**Strip:** the entire `tb_provider` crate and every Strava/ICU module, table,
env var, route, and frontend store; all bike entities and their UI; provider
onboarding; Strava CSV import.

**Gaps the fork must build:** email/password (or other) account auth; email
sending; any cron/scheduled jobs (none exists); booking-domain entities.