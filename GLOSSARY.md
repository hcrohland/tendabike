# Tendabike

A bike maintenance tracker that syncs with Strava: users track parts, schedule services, and log cycling activities.

## Language

### Sync

**Summary**:
The payload an operation or sync endpoint returns, carrying the entities it produced or touched, keyed by id. In a full read it carries all of the user's entities; in responses to mutations or event draining it carries only the changed entities. A deleted entity appears as a tombstone.
_Avoid_: snapshot, diff (each names only one of the two readings)

**tombstone**:
A null entry in a Summary for an entity that no longer exists: the id tells the client which row to remove; the entry carries no entity data.

**live**:
An entry in a Summary that carries its entity's data; the opposite of a tombstone.

**wake**:
The in-memory signal the webhook fires after queueing a Strava event, making a running executor check the queue at once, even mid-idle-wait. It never spawns an executor — a queued event waits for the next spawn (an SSE connect or API write).
_Avoid_: ping, notification, kick

### Notifications

**notification**:
A message addressed to a single recipient, created as a side effect of a domain operation — never directly by the user. It has a kind and a lifecycle.
_Avoid_: wake (the executor's signal), alert (a plan's due-ness severity), message

**ephemeral**:
A notification's lifecycle: it appears as a toast and is gone when dismissed — never in the history, never in the unread count.

**transient**:
A notification's lifecycle: it appears in the history while unread and is deleted when read.

**persistent**:
A notification's lifecycle: it remains in the history after being read; its read state is recorded.

### Shops

**shop**:
A space a user creates for delegated maintenance. Other users — its subscribers — register their own parts into it, and the owner sees and manages those parts. A user owns zero or more shops; a shop has exactly one owner.
_Avoid_: garage (retired term)

**subscription**:
A user's standing request to join a shop, with a lifecycle: pending (awaiting the owner's decision), active (the user is a subscriber), rejected, or cancelled. It links a user to a shop.
_Avoid_: membership, join

**subscriber**:
A user whose subscription to a shop is active; they may register parts into that shop.

### Bike model

**type**:
The kind of thing a part is (e.g. tire, chain, wheel). Every type points by its main reference at the category it belongs to.

**category**:
A type which cannot be attached to another type — a top type such as bike, ski, or shoe.
_Avoid_: main (that is the name of the reference a type points at its category by)

**gear**:
A part whose type is a category — a bike, a ski.

**assembly**:
A part and the parts attached to it at a time, including parts attached to those.

**hook**:
The types a type mounts on directly — the type's mount shape. Shape-only: it declares what may mount onto what, and the row's parent type is derived from it, but no row carries a hook: the concrete place of a mounting is the attachment's slot.
_Avoid_: attachment point (the row's gear and slot), mount (the act)

**attachment**:
A part mounted at a slot of a gear, over a span of time. It is the part's place in the assembly: the slot the part occupies on the gear, recorded on the row. A type without a front/rear distinction carries the single slot.
_Avoid_: file

**position**:
The mount point — front, rear, or single — a part occupies in the assembly, recorded on the attachment because a part can be re-mounted at a different slot. A property of the mounting, not the part: every non-gear type declares the set of slots it can occupy, and every attachment of it carries one of them. A gear type is a top-level category, never attached to anything, and declares no slot set.
_Avoid_: prefix (the client's legacy word for it)

### Service

**service plan**:
The rule for when a part — or a type of part across a user's gear — is due for service, stated as one or more usage-based limit keys (km, rides, hours, climb, descend, energy, days). It is due when the part's usage since its last service exceeds a limit. It can be **snoozed**: a per-part fraction that stretches the effective limit to postpone due-ness without work.
_Avoid_: schedule, reminder, maintenance rule

**service log**:
A record of one service performed on a part: when, a name, and notes. The logs on a part can form a successor chain (a later log succeeds an earlier one via the successor link), and due-ness counts usage since the latest one.
_Avoid_: maintenance record, work order, service entry

**due-ness**:
A plan's computed state for a part: how close the part is to the plan's limits, from its usage since the last service. A client-side derivative (not stored) that yields a severity — alert (overdue), warn (within 5% of a limit), ok.
_Avoid_: severity (the display state it yields), status, deadline

### Activity

**value import**:
The rider-initiated flow that brings a provider CSV export (a Garmin export) into TendaBike: the client parses the file, maps its columns onto activity fields, matches each row to an activity by the minute-level start-time rule, and previews the whole import — the match is a client-side derivative (a preview, never stored state, ADR-0002) — then commits the matched activities as a vec of full activity objects, which the domain replaces the stored activities with in one all-or-nothing transaction (the unified update lane, `PUT /api/activ`); the updated activities reach the client as the executor's `Summary` frame. Each activity can be matched only once: duplicate rows are skipped automatically.
_Avoid_: Garmin upload (the old modal and its `{good, bad}` match report), sync (the provider lane is a separate flow)

### Session

**acting session**:
The caller's identity and context as a domain operation runs. Carried with each request; immutable for the operation's duration — the domain reads it, never mutates it. The **identity** (who the caller is) is stable for the browser; the **context** is per-request. Today the context is the active `shop` — the shop the caller is acting in, stated per request rather than held as a persisted browser-wide state, so a caller's tabs can each act in their own shop. The context is open to carrying more.
_Avoid_: session (the connection also has a cookie session and the loop a Strava session), user id

### Documentation

**user guide**:
TendaBike's end-user-facing documentation: the topics that explain the app to a rider, in a fixed reading order from onboarding to statistics. Distinct from the admin guides, which document running an instance.
_Avoid_: help (the in-app surface that renders the user guide), admin guide

### Providers

**provider**:
The external system a user's activities come from, and the one the user authenticates through. A user has exactly one, chosen at signup and immutable. Today: Strava; intervals.icu is the second.
_Avoid_: source (a part's external id), lane (the dispatch abstraction)

**enabled provider**:
A member of the runtime subset of the provider enum that the instance is configured to run — enabled iff its primary credential (client id) is set, derived from configuration at startup. The compile-time enum enumerates all possible providers; the enabled set is the subset actually running.
_Avoid_: active provider, enabled source

**provider layer**:
The `tb_provider` crate: the provider-agnostic seams (the `EntityFacade` entity-op door, the `ProviderOps` direct-ops door, the `ProviderLane` lane seam, the rate-limit kernel) plus the provider integrations, each a feature module. Today the Strava driver is its `strava` module; a future provider adds its own feature module.
_Avoid_: provider (the external system a user syncs from — not the crate)

**provider kit**:
The shared scaffolding in `tb_provider` crate-root modules that every provider module depends on: the failure policy, the lane marker, the rate-limit shim, the HTTP classification, the client builder, the activity-type table, the provider-spec marker, the store interface, the provider driver trait, and the test-support machinery. A provider module carries only what is genuinely its own — the wire shapes, the token model, the queue semantics.
_Avoid_: provider layer (the whole crate, not just the shared scaffolding)

**provider activity id**:
The provider layer's typed activity id: the cross-provider form the opaque `ActivityId` converts to and from, and the single home for the `strava:` / `icu:` prefix knowledge. The domain's `ActivityId` stays an opaque string — the prefix is a provider concern (ADR-0013).
_Avoid_: activity id (the domain's opaque `ActivityId`)

**sync event**:
A queued row that requests a durable backfill of a user's activities from their provider — the durable backfill cursor. At most one is live per user: duplicates may pile up in the queue, but the queue's dedup keeps the latest-inserted one (the read tie-breaks equal event times by row id), so the walk the rider requested last is the walk that runs. The backfill direction (oldest→newest vs newest→oldest) is encoded in the provider marker's event shape, never in the enqueue op.
_Avoid_: webhook event (a push-shaped activity event), REPLACE enqueue (the old write-time-delete semantics, removed)

### Onboarding

**onboarding**:
The provider-owned first-run lifecycle: import the rider's gear from their connected provider, then queue (or postpone) their first historic activity sync. Its state — the **onboarding status** (`pending`, `initial_sync_postponed`, `completed`) — lives in the provider layer, with the guards and the transitions; the domain `User` carries no onboarding field, and the client gates on the dedicated status endpoint (spec #1131, ADR-0022).
_Avoid_: signup (the account creation, which precedes it), first sync (only one of its steps)
