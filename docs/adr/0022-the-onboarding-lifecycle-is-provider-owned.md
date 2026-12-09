# ADR-0022: The onboarding lifecycle is provider-owned

## Status

Accepted.

_Amended: the status column's placement follows its logical ownership — the no-migration compromise (the column staying on `users`) is superseded (the spec owner ratified it): the migration moves the column onto the driver user tables (`strava_users`, `icu_users`), the status seam moves off the `ProviderStore` supertrait and onto the per-driver `Store` markers, and the postponement op joins the uniform preamble (resolve → gate → guard → transition), so the freeze declines a disabled provider there too. See the State and Guards paragraphs in the Decision._

## Context

Onboarding — the first-run flow that imports a rider's gear and queues their first activity sync from their connected provider — was spread across layers: the `OnboardingStatus` type and the field lived on the domain's `User` entity, the status guards sat inline in the executor's `ApiWrite` dispatch, the transitions were three domain write arms that reached back into the provider layer, the gear import answered `200` with a discovered-gear list, and the postponement answered `200` with the updated user. Every one of those placements put a provider lifecycle in a layer that cannot own it:

- The status is about the provider connection (which gear can be imported, what a first sync means) — provider state, not rider state. The domain `User` carrying it forced every `User` shape (the entity, the record read, the wire record, the fixture) to name a field it has no business knowing.
- The write arms made the executor's loop an onboarding executor: the lane seam carried two onboarding-named methods (`import_gear`, `queue_sync`), and the write runner — which is otherwise a flat execute-commit-frame — carried an extraction branch for the gear import's response body.
- The `UserRecord` read (the light record-only `ApiRead` arm) existed only to serve the onboarding read-backs; with them gone it is dead machinery.
- The response bodies (`200 + gear list`, `200 + updated user`) violate the write contract: operations with side effects answer `204` and the change rides the `Summary` frame. The gear import's frame already carries the imported parts; the response list was a second, diffing copy of the same state.

## Decision

**The provider layer owns the onboarding lifecycle — the status type, its guards, its transitions, and its stored state — and serves it as three direct ops plus one read.**

- **State.** `OnboardingStatus` (`pending` = 0, `initial_sync_postponed` = 2, `completed` = 99) lives in `tb_provider::onboarding`. The domain `User` entity loses the field; the wire `UserRecord` loses it with it. The column lives on the driver user tables (`strava_users.onboarding_status` / `icu_users.onboarding_status`, `DEFAULT 0` = pending — physical placement follows logical ownership): the per-driver `Store` markers' status methods read and write it, keyed by the tendabike id, and a created driver row starts pending from the column default.
- **Guards and transitions.** Each op shares one uniform preamble — resolve the user's provider in-transaction, gate on the enabled set, read the current status from the resolved driver's table — then guards, transitions, and commits in its own transaction: `onboard_gear` (pending only — imports gear through the provider's own import), `onboard_sync` (not-completed-or-postponed — queues the first sync), `onboard_postpone` (pending only — records the postponement; it resolves and gates like the other two, so the freeze declines a disabled provider there too). The guards are invariants of the provider lifecycle, so they live with it (ADR-0008's rule, applied to the provider layer).
- **Serving.** The three ops are `ProviderService` direct ops (`backend/provider/src/onboarding.rs`), forwarded by the `Registry` — the same seam the other provider direct ops ride (ADR-0014). The gear op delivers its frame through `core.deliver` after commit, with the imported parts' owner set to the acting user; all three answer `204`.
- **The gate.** `GET /api/onboarding/status` (a `ProviderService` read) answers the bare status string — the client's gating source. The frontend loads it with the initial snapshot into a small status store; the dialog's and the header's gates read it. The dialog's gear chips derive from the parts state the gear frame already carries — no response-body consumption, no diffing.
- **The loop sheds it.** `run_write` returns to execute-commit-frame with no onboarding branch; the lane seam sheds `import_gear`/`queue_sync` and is a pure event-queue seam again; the `UserRecord` read arm and the gear-list write outcome leave the domain.

## Rejected alternatives

- **Keep the status on the domain `User`, move only the guards.** Rejected: the field was the problem — every `User` shape names it, and the read-backs existed to serve it. A provider lifecycle's state belongs with its lifecycle.
- **Keep the three ops as domain write arms calling provider imports.** Rejected: that is the status quo — the loop knows onboarding, the lane seam carries onboarding methods, and the write runner carries an extraction branch. The ops need no domain op: their whole content is provider state + provider import.
- **Answer the gear import `200` with the gear list (status quo).** Rejected: the frame already carries the imported parts; the list is a duplicate the client would diff. `204` + frame + parts-state derivation is the write contract's shape (spec #1131).

## Consequences

- The domain is provider-ignorant again about onboarding: no status type, no field, no write arms, no record read. `ApiWrite`/`ApiRead` lose their onboarding members.
- The executor's loop has no onboarding code: the write runner is execute-commit-frame, and the lane seam is the event queue it was specified to be.
- The client's write path is uniform: fire, take the `204`, let the frame land; the onboarding transitions update the client's own status store because the routes answer no body.
- The frozen-provider path (a provider disabled mid-onboarding) is uniform across the three ops — including the postponement: the op fails with `Unavailable` through the provider layer's `require_enabled` (ADR-0016) — the guard never gets a chance to matter, and the status stays put.