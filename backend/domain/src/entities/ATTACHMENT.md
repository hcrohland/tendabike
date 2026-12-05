# Attachment Entity

## Purpose

The attachment entity models a **temporal, hierarchical relationship** between parts on a bike. An attachment records that a sub-part was attached to a specific gear (e.g., frame) at a given slot during a time interval. This is the core data structure for tracking **part installation/removal history** and computing **usage-based service schedules**.

---

## Core Data Structure

### `Attachment` (`domain/src/entities/attachment.rs:39-55`)

| Field      | Type                | Description                                                                                           |
| ---------- | ------------------- | ----------------------------------------------------------------------------------------------------- |
| `part_id`  | `PartId`            | The sub-part being attached (e.g., a chain)                                                           |
| `attached` | `OffsetDateTime`    | When the part was installed                                                                           |
| `gear`     | `PartId`            | The top-level part of the assembly the part is in (itself while loose) — see the flat row model below |
| `position` | `Position`          | The slot of the row's place in the assembly (`front`/`rear`/`single`): one of the part type's declared slots — a property of the mounting, not the part |
| `detached` | `OffsetDateTime`    | When the part was removed — `MAX_TIME` (year 9100) means "still attached"                             |
| `usage`    | `UsageId`           | UUID referencing a usage record that aggregates activity metrics                                       |

**Composite primary key**: `(part_id, attached)` — the timeline is append-only via new rows.

### The Flat Row Model

Every attached part holds exactly one row, and the row is flat against the top of the assembly: `gear` is the top-level part (itself while the part is loose) and `position` is the slot the part occupies in the assembly. The tree of mounts is not stored — it is derived from the rows: a subpart of a part at a slot is a row on the same gear in that slot (or in the single slot, for parts without a front/rear distinction).

A tire on the front wheel of a bike is one row: `gear = bike.id`, `position = front` — the same slot as the wheel it is mounted on, and thereby on the bike. The client derives the tree the same way from the (gear, slot) pairs of the flat row set of a top-level `gear`.

The layout keeps the entity free of redundant data and makes activity registration a single query: activities record the gear, and every row of a gear's assembly has `attachment.gear == gear.id` — one query per row reaches all the gear's rides.

When an assembly is attached or detached with `all`, its rows are re-rooted: `shift_subparts` rewrites the assembly's rows to the new top-level part. A loose wheel with a tire holds rows with `gear = wheel.id`; attach the wheel to a bike and both rows become `gear = bike.id`; detaching with `all` collapses them back onto the loose wheel.

The domain enforces the layout at write time: `attach_assembly` resolves the requested gear to its top-level part before writing, so the caller passes the part they physically mounted onto — attach a tire to a front wheel that is already on the bike and the row comes out `gear = bike.id` directly, no `all` needed. The type checks run against the passed gear first, so physically impossible mounts are still rejected.

### `AttachmentDetail` (`attachment.rs:61-74`)

Extends `Attachment` with denormalized `name` and `what` (type ID) fields to simplify client serialization, especially for parts that were sold/disposed.

---

## Part Type System & Hierarchy

Attachments are governed by the **PartType** registry (`domain/src/entities/types.rs`) which defines:

- **`id`** — unique type identifier (e.g., chain = 4)
- **`main`** — which gear type this part belongs to (always 1 = Bike for bike components)
- **`hooks`** — which part types this can attach to
- **`positions`** — the set of slots this type's parts can occupy. Front wheel is `[front]`, rear wheel `[rear]`, tire, brake rotor and brake pad `[front, rear]`, cassette `[rear]`, light and bulb (development-only) `[front, rear]`; every other non-gear type `[single]`. A gear type (a top-level category, never attached to anything) carries no slot set at all

The hierarchy looks like:

```
Bike (main=1, hooks=[])
  ├── Front Wheel (hooks=[1→Bike])
  │     └── Tire (hooks=[2→FrontWheel, 5→RearWheel])
  │     └── Brake Rotor (hooks=[2,5→Wheels])
  ├── Rear Wheel (hooks=[1→Bike])
  │     └── Cassette (hooks=[5→RearWheel])
  │     └── Brake Rotor (hooks=[2,5→Wheels])
  ├── Chain (hooks=[1→Bike])
  ├── Brake (hooks=[1→Bike], positions=[front, rear])
  │     └── Brake Pad (hooks=[7→Brake], positions=[front, rear])
  ├── Crank (hooks=[1→Bike])
  │     └── Chainring (hooks=[13→Crank])
  │           └── Pedal (hooks=[13→Crank])
  ├── Seat Post (hooks=[1→Bike])
  │     └── Saddle (hooks=[10→SeatPost])
  ├── Fork (hooks=[1→Bike])
  └── Rear Shock (hooks=[1→Bike])
```

---

## Attach/Detach Operations

### `attach_assembly()` (`attachment.rs:439-514`)

The main public function for installing a part. It:

1. **Validates** that the gear's type is the part type's `main` or in its `hooks` list, and that the slot is one of the type's declared slots (the slot is mandatory: the client resolves it) — a slot outside the type's set is rejected, as is a conflict with the gear's own slot
2. **Detaches** any existing attachment of this part (if already attached elsewhere)
3. **Detaches** any part currently occupying the target slot on the gear (replacement behavior)
4. Calls `attach_one()` which:
   - Finds successor attachments at the same slot (time-based overlap detection)
   - Merges adjacent attachments (same part, same gear/slot, contiguous time ranges)
   - Creates the new attachment with correct `detached` boundary from successor
   - Copies ownership/shop context from gear to the new part via `set_owner_and_shop()`
5. If `all=true`, **reattaches all subparts** that were detached with the main part

> **State space**: the database allows two parts of the same type at the same slot to overlap in time (e.g. two tires on one wheel) — nothing in the schema or the store prevents it. The attach operation never produces such a state: it replaces the part already occupying the slot at the attach time (step 3), and cuts the new attachment off at the successor's start when another part of the same type takes the slot later.

### `detach_assembly()` (`attachment.rs:516-531`)

Removes a part from its gear at a given time. With `all=true`, also detaches all subparts recursively via `shift_subparts()`.

### `shift()` (`attachment.rs:113-123`)

Moves a part from one gear to another — effectively detach + reattach in one atomic operation.

### `dispose_assembly()` / `recover_assembly()` (`attachment.rs:533-601`)

For soft-deleting parts — checks no active attachments exist, then marks the part as disposed. Subparts can be detached or also disposed depending on the `all` flag.

---

## Usage Recalculation

Attachments are the bridge between **cycling activities** and **part wear/service schedules**:

1. **`calculate_usage()`** (`attachment.rs:96-103`) — Finds all `Activity` records where `activity.start` falls within `[attached, detached)` for this attachment's gear and aggregates their metrics (time, distance, climb, energy) into a single `Usage`.

2. **`create()`** — When an attachment is created:
   - Calculates aggregated usage from activities covering the attach period
   - Updates the part's `last_used` timestamp
   - Recalculates all pending service usages for this part via `Service::recalculate()`
   - Stores everything atomically

3. **`register_activity()`** (`attachment.rs:258-296`) — Called when a new activity is imported. Finds all parts currently attached to the bike's gear at the activity start time and accumulates usage counters on each.

---

## `Summary` Aggregation

`Summary` (`domain/src/summary.rs`) is the only summary form: nine id-keyed maps, one per entity kind, each `HashMap<Id, Option<E>>`. A `Some(entity)` value is a live entity; a `None` value is a tombstone marking the entity as deleted. Merging is per-id, last-wins: each id in the right-hand side overwrites the entry in the left-hand side.

```rust
struct Summary {
    activities: HashMap<ActivityId, Option<Activity>>,
    parts: HashMap<PartId, Option<Part>>,
    attachments: HashMap<String, Option<AttachmentDetail>>,  // key = `AttachmentDetail::idx()`
    usages: HashMap<UsageId, Option<Usage>>,
    services: HashMap<ServiceId, Option<Service>>,
    plans: HashMap<ServicePlanId, Option<ServicePlan>>,
    part_notes: HashMap<PartNoteId, Option<PartNote>>,
    shops: HashMap<ShopId, Option<Shop>>,
    users: HashMap<UserId, Option<UserPublic>>,
}
```

The attachment key is `AttachmentDetail::idx()` — `"{part_id}/{attached}"` in epoch milliseconds — the same key format as the client's `Attachment.idx`, so the wire key names the client's map row directly.

All multi-entity operations (attach, detach, dispose) accumulate their effects into a `Summary`, which is returned as-is: attach composes the summaries of the detaches it performs and of the one attachment it creates, detach folds its subparts' shifts in before its own detach, and dispose accumulates the summaries of everything it soft-deletes.

---

## SQL Storage Layer

### Table (`sqlx/migrations/...up.sql:104-117`)

```sql
CREATE TABLE attachments (
    part_id integer REFERENCES parts(id),
    attached timestamp with time zone,     -- PART OF PK
    gear integer NOT NULL REFERENCES parts(id),
    position text CHECK (position IN ('front', 'rear', 'single')),  -- the slot; every row carries one
    detached timestamp with time zone NOT NULL,
    usage uuid NOT NULL DEFAULT gen_random_uuid(),
    PRIMARY KEY (part_id, attached)         -- temporal primary key
);

-- Indexes: attachments_gear_idx (gear), attachments_time_range_idx (attached, detached)
```

### Key store methods (`sqlx/src/store/attachment.rs`)

| Method                                             | Description                                                        |
| -------------------------------------------------- | ------------------------------------------------------------------ |
| `attachment_create()`                              | Insert a new attachment row                                  |
| `attachment_delete()`                              | Delete by `(part_id, attached)` composite key                      |
| `attachment_get_by_part_and_time()`                | Find the part's row at a point in time (with `FOR UPDATE` lock)    |
| `attachment_get_by_gear_and_time()`                | Find all rows of a gear's assembly at a given time                 |
| `attachments_all_by_part()`                        | Full timeline history for a part                                   |
| `assembly_get_by_types_gear_position_and_time()`   | The slot-scoped subpart lookup: the gear's rows of the given types at the slot (a single-slot anchor matches every slot) |
| `attachment_find_part_of_type_at_position_and_time()` | Find the part of a given type at the gear's slot at a time       |
| `attachment_find_successor()`                      | Find the next attachment at the same slot (for overlap detection)  |
| `attachment_find_part_attached_already()`          | Find the immediately preceding attachment at the same slot (for merging) |
| `attachment_find_later_attachment_for_part()`      | Find the next attachment of this part after a given time           |

---

## API Endpoints

### `POST /api/part/attach` (`axum/src/domain/attachment.rs:36-64`)

Attaches a part to a gear at a specific time and slot. The slot is mandatory in the request: the client resolves it (the type's slot set rides on the type registry; a single-slot type has exactly one), and the server validates it against the type's declared slots (a missing slot is a 422).

### `POST /api/part/detach` (`axum/src/domain/attachment.rs:76-96`)

Detaches a part from its gear at a specific time. Minimal request: no gear, no slot (the detach addresses the part's own row by part + time).

### Request bodies (`axum/src/domain/attachment.rs:20-74`)

```rust
struct Event {
    part_id: PartId,            // the part to attach
    time: OffsetDateTime,       // operation timestamp
    gear: PartId,               // the target gear
    position: Position,         // the slot on that gear (mandatory)
    all: bool,                  // attach the whole assembly including subparts
}

struct Detach {
    part_id: PartId,            // the part to detach
    time: OffsetDateTime,       // operation timestamp
    all: bool,                  // detach the whole assembly including subparts
}
```

---

## Query Methods

| Function                               | Description                                                                               |
| -------------------------------------- | ----------------------------------------------------------------------------------------- |
| `subparts(part_id, time)`              | Returns `PartId`s of all parts currently attached to this part at `time`                  |
| `subattachments(part, gear, time)`     | The anchor's subparts on a gear at a time: looked up in the anchor's slot (every slot for a loose anchor), excluding the anchor's own row |
| `for_part_with_usage(part_id)`         | Returns all attachment timeline entries with denormalized details + usage records         |
| `activities_by_part(part, begin, end)` | Returns all activities between the first attachment and last detachment in the time range |
| `is_attached(part_id, time)`           | Simple predicate checking if a part is attached at a point in time                        |

---

## Frontend Model

`frontend/src/lib/attachment.ts:5-53`

```typescript
class Attachment {
  part_id: number;      // sub-part ID
  attached: Date;       // installed date
  gear: number;         // the top-level part of the assembly (itself while loose)
  position: Position;   // the slot of the row's place ("front"/"rear"/"single"); mandatory on every row
  detached: Date;       // removed date (or far future)
  what: number;         // part type ID (denormalized)
  name: string;         // part name (denormalized)
  idx: string;          // unique key = "{part_id}/{attached_timestamp}"
  usage: string;        // UsageId UUID

  isAttached(time?: Date): boolean    // is this part on the bike at time?
  isDetached(): boolean               // has been removed?
  positionLabel(): string             // the position word of the row's place
  fmtTime(): string                   // the attached/detached range as a display string
  activities(): Activity[]            // the gear's activities in the attachment period
}
```

### Helper Functions

| Function                                | Description                                                 |
| --------------------------------------- | ----------------------------------------------------------- |
| `atts_at(gear, what, position?)`        | The gear's live attachments of a type, optionally at one slot |
| `att_at(gear, what, position?)`         | Find the newest attachment for a type at a slot right now   |
| `part_at(gear, what, position?)`        | Find part ID at a slot, or return the gear if none          |
| `attachment_for_part(part, time)`       | Return attachment for part at a given time, or undefined    |
| `mounted_on(part, time)`                | The top-level gear a part is attached to at a time (undefined for a detached part — the self-row is not a mount) |
| `prev_attach_time(t, part, gear, what, position?)` | The latest attach/detach boundary before `t`       |
| `default_attach_date(gear, what, position?)` | The install date default: now if the slot has a row, else the gear's purchase date |

---

## Design Patterns & Key Behaviors

1. **Append-only timeline** — no updates to existing attachment rows; removal is done by inserting a new row with `detached` set. This preserves full historical accuracy.

2. **Automatic time boundary management** — `attach_one()` automatically calculates when the new attachment ends based on successor attachments at the same slot, and when preceding adjacent attachments end (for merging).

3. **Ownership propagation** — when a part is attached to a gear, its `owner` and `shop` are copied from the gear via `PartId::set_owner_and_shop()`.

4. **Slot validation** — the slot is mandatory on the wire (the client resolves it from the type's slot set), and the attach operation checks that the gear type is the part type's `main` or in its `hooks` list and that the slot is one of the type's declared slots — preventing invalid physical configurations.

5. **Usage assembled from activities** — usage metrics are not manually entered; they are derived by matching activity timestamps against attachment time windows.

---

## Tests

Test coverage lives in `domain/src/entities/attachment/attachment_tests.rs` with ~15+ tests across:

| Category                | Tests | What they cover                                                 |
| ----------------------- | ----- | --------------------------------------------------------------- |
| `new()`                 | 3     | Struct creation, default/explicit detached time                 |
| `subparts()`            | 3     | Empty list, children at time, exclusion of detached parts       |
| `for_part_with_usage()` | 3     | Empty results, single attachment with details, timeline entries |
| `detach_assembly()`     | 3     | Detach part, detach with all=true, set detached time            |
| `shift()`               | 1+    | Moving parts between gears at different times                   |

**Test infrastructure**:

- `MockStore` — the `mockall` `mock!` store double (all store traits on one type)
- `mock_session` / `mock_session_with_shop` / `mock_session_admin` for the session
- Helpers: `test_user()`, `test_session()`, `sample_purchase_date()` (fixed times; the suite has no wall clock)
- Part type constants: 17 uppercase constants in `test_support/part_type_ids`

---

## Key Files

| File                                                   | Role                                            |
| ------------------------------------------------------ | ----------------------------------------------- |
| `domain/src/entities/attachment.rs`                    | Core entity and operations                      |
| `domain/src/entities/attachment/attachment_tests.rs`   | Unit tests (`#[cfg(test)]` suite)               |
| `domain/src/traits/attachment.rs`                      | Store trait interface (10 methods)              |
| `domain/src/entities/types.rs`                         | PartType definitions with hooks                 |
| `domain/src/entities/types/objects.rs`                 | Static part type registry (20 types)            |
| `domain/src/summary.rs`                                | Id-keyed `Summary` for multi-entity operations  |
| `domain/src/entities/service.rs`                       | Service recalculation triggered by attachments  |
| `sqlx/src/store/attachment.rs`                         | PostgreSQL storage implementation               |
| `sqlx/migrations/20250101000000_initial_schema.up.sql` | Database schema                                 |
| `axum/src/domain/attachment.rs`                        | REST API handlers                               |
| `frontend/src/lib/attachment.ts`                       | TypeScript entity class and helpers             |
