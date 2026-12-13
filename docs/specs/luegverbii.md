# luegverbii — Holiday-Home App Spec

**Status:** handed off from wayfinder map [#1187](https://github.com/hcrohland/tendabike/issues/1187). Every decision below was settled in a map ticket; the links at the bottom point at the records. This spec is the complete input for the build — product and architecture, nothing further to decide before building.

## Overview

luegverbii is a private booking app for one family holiday home, for a tiny invited circle of family and friends. Members browse a house guide, see the availability calendar, and request stays; owners approve or decline. There is no money in the app — stays are free, and every request is judged ad hoc by an owner.

The app is built by forking TendaBike and stripping it down: the architecture transfers wholesale, the bike domain does not.

## Users & roles

Three roles, one home:

| Role | Can |
|---|---|
| **owner** | Everything a co-owner can, plus: invite people, promote/demote roles, never removable (can step down) |
| **co-owner** | Approve/decline booking requests, manage bookings |
| **member** | View guide and calendar, request stays, withdraw/cancel their own bookings |

- Only owners invite. Owners promote/demote member ↔ co-owner at any time.
- A member can leave the circle; their bookings stay on record.
- The first owner is seeded at deploy from an environment variable (email); everyone else arrives by invite.

## Access: invites & authentication

- **Invite flow:** an owner enters an email; the app emails a signup link. Links are single-use and expire after 7 days; owners reissue by sending a fresh invite.
- **The link is the gate:** whoever holds it completes signup with any configured provider — the invited email is not bound to the resulting account.
- **Sign-in:** one OIDC flow to an existing private Keycloak instance, which federates Google. Keycloak is the app's single identity source — no password auth, no direct Google wiring. The existing tower-session cookie stack and `users` table carry over; only the OAuth login path is swapped (Keycloak OIDC verification replaces the provider-OAuth callback).

## House guide

- **Sections** (each its own page): welcome/overview, house & amenities, getting there & key details, house rules, local area.
- **Storage:** markdown files in the repo served through the ContentPage pipeline — the owner edits by commit; no editor UI, no database content.
- **Photos:** repo-managed statics referenced by the pages; no upload machinery.
- **Languages:** DE and EN, **German the default** — both UI strings and guide content. The owner commits per-locale markdown translations; no machine-translation fallback.

## Calendar & bookings

- **Calendar:** the full availability calendar is visible to every member — who booked what, and every pending request.
- **States:** `Requested → Approved | Declined`; `Approved → Cancelled`; `Requested → Withdrawn`. Full history is kept — declined and withdrawn bookings stay visible so nobody re-requests dates blind.
- **Overlap is first-class:** overlapping pending requests are allowed, and approved bookings may overlap too. The app never treats date overlap as a conflict; owners approve as they judge.
- **Dates:** bookings are whole-stay blocks; no turnover rules to define.
- **Rules:** no minimum stays, no blackouts.
- **Cancellation:** cancelling an approved booking removes it from the calendar instantly; owners are emailed as a courtesy.
- **Payload:** dates + a party label ("the Nielsen family, 4 people") + the requesting member + an optional free-text note.
- **Concurrency:** no limits — a member may hold several pending requests and active bookings at once.

## Notifications

- **Email** (new mailer against a plain SMTP relay, configured by env vars) carries: booking requests to owners, decisions to requesters, cancellations to owners, and invite links.
- **In-app notifications** ride the existing `Summary`/SSE mechanism as domain-operation-created messages, retargeted from bike kinds to booking kinds — live updates between guests and owners need no polling.

## Architecture: fork & strip

- **Repo:** a GitHub fork of `tendabike` named **luegverbii**, keeping full git history; the strip happens as ordinary commits.
- **Crates:** the five surviving crates keep their roles and shape, renamed with the **`lv_`** prefix (directory convention unchanged: `lv_domain` → `backend/domain/`):

| Crate | Role | Verdict |
|---|---|---|
| `lv_app` (`backend/app`) | composition root: env config, pool, wiring | keep; swap STRAVA_*/ICU_* env for Keycloak OIDC + SMTP vars |
| `lv_domain` (`backend/domain`) | pure domain: entities, Summary, store traits | keep; replace bike entities with the booking domain |
| `lv_axum` (`backend/axum`) | web layer: routes, session, SSE | keep; strip Strava/ICU modules, swap login path to OIDC |
| `lv_sqlx` (`backend/sqlx`) | Postgres adapter, migrations | keep; fresh migrations |
| `lv_exec` (`backend/exec`) | per-user executor / write pipeline | keep; drop the provider-event-draining half |
| ~~`tb_provider`~~ | Strava/ICU drivers | **strip entirely** |

- **Strip:** the provider crate and every Strava/ICU module, table, env var, route, and frontend store; all bike entities (part, activity, usage, attachment, service, plan, partnote) and their UI; provider onboarding; Strava CSV import.
- **Keep:** tower-session plumbing; per-user executor + SSE + Summary/hydration write pipeline; domain-flow conventions and store-seam testing discipline; SvelteKit `adapter-static` + paraglide + `mapableState`/`stream`/`myfetch` client machinery; ContentPage pipeline; `users` table (extended with role) and notification pattern; Dockerfile (cargo-chef → scratch) and both CI workflows.
- **Gaps to build:** OIDC login path (Keycloak); SMTP mailer; the booking domain itself (no cron/scheduler is needed — none exists in TendaBike and nothing requires one).

### Domain model (sketch)

Follow [`docs/agents/new-entity.md`](../agents/new-entity.md) wiring and [`docs/agents/domain-flow.md`](../agents/domain-flow.md) — the domain layer computes everything in one transaction and responses cover the whole `Summary`:

- **user** (keep, extend): identity from Keycloak OIDC; role: owner | co-owner | member.
- **invite**: email, single-use token, 7-day expiry, inviter, used-at.
- **booking**: date range, party label, requester, optional note, state (the lifecycle above), requester/owner transitions as domain operations (request, approve, decline, withdraw, cancel).

Frontend mirrors the entity split (`frontend/src/lib/<name>.ts` ↔ `backend/domain/src/entities/<name>.rs`); new routes replace the stripped bike routes (guide pages via ContentPage, calendar, bookings, member management).

## Out of scope

Ruled at charting, per the map: money/payments; external channel sync (the app's calendar is the single source of truth); multiple properties; public access; hosting/deployment/ops (settled during the build).

## Decision records

- Map: [#1187 Wayfinder map: holiday-home app spec](https://github.com/hcrohland/tendabike/issues/1187)
- [#1188 Inventory what TendaBike gives the fork](https://github.com/hcrohland/tendabike/issues/1188) — findings: [`docs/research/fork-inventory.md` on `research/fork-inventory`](https://github.com/hcrohland/tendabike/blob/research/fork-inventory/docs/research/fork-inventory.md)
- [#1189 Booking lifecycle & date rules](https://github.com/hcrohland/tendabike/issues/1189)
- [#1190 Invites, membership & roles](https://github.com/hcrohland/tendabike/issues/1190)
- [#1191 House-info content model](https://github.com/hcrohland/tendabike/issues/1191)
- [#1192 Fork & strip plan](https://github.com/hcrohland/tendabike/issues/1192)