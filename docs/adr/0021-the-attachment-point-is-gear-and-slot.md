# The attachment point is (gear, slot); the hook is shape-only

**Status:** Accepted.

The attachment row recorded where a part sits in two overlapping ways: the `hook` — the type of the part it is mounted on — and the optional `position` — front or rear, recorded only for positioned types. A tire row carried no position at all, so the client guessed "front"/"rear" from the hook type's name, and every consumer (the assembly tree, the attach successor/predecessor logic, the service plans) juggled hook + position + type to answer one question: *where does this part sit?* The attachment point is now **(gear, slot)**: every attachment records the slot it occupies — **front**, **rear**, or **single** — and the position is no longer optional. The type's hook list becomes *shape-only*: it declares which part types a type can mount onto, and nothing more. The hook is gone from the row, the attach request, the service plan, the wire, and the client; the row's parent type is derived from (part type, slot) via the registry where needed.

The migration backfilled the slot from the old hook values and the wheel types (front-wheel hooks → front, rear-wheel hooks → rear, wheel rows → their side from the part type, remaining nulls → single) and then dropped the column; it is reversible — the down migration re-derives the hook from (part type, slot) via the registry (inlined, since the registry is configuration per [ADR-0004](0004-types-collection-is-configuration-not-state.md)) and maps `single` back to the pre-slot NULL position. No part-type remapping was needed, and the client is served by the same instance, so there is no compatibility window.

## Considered options

- **Merge the front/rear wheel types into one wheel type.** Rejected: a front wheel and a rear wheel are physically different — different part types can mount on each (a cassette mounts on the rear wheel only) — and the two types keep that distinction in the registry.
- **Reuse `front` for unpositioned parts** (no new slot value). Rejected: a chain is not "at the front" — reusing a sided word for the unpaired slot would lie in the vocabulary and force every consumer to special-case it. A distinct `single` value keeps the slot honest: front/rear are sides, single is "no side".
- **Keep the hook column as redundant denormalization.** Rejected: the hook is derivable from (part type, slot) via the registry's shape-only hook list, so the column duplicated data the registry already owns. Keeping it mixed two concepts in one row — the shape of the assembly and the concrete slot — and invited the row to disagree with the registry. The cost of dropping it (a reversible migration that re-derives the value on rollback) is one-time and small.

## Consequences

- Every consumer answers *where does this part sit?* from the row alone: `gear` plus `position`. The client's position label no longer falls back to the hook type's name, and the attach form asks for a slot only when the part type has one.
- The slot vocabulary is registry-driven: every non-gear type declares its slot set (front wheel `[front]`, rear wheel `[rear]`, tire, brake rotor and brake pad `[front, rear]` — a pad must match a front or a rear brake, so the spec's `[single]` default does not apply to it — cassette `[rear]`, every other non-gear type `[single]`; a gear type carries no slot set, it is never attached), and an attach names a slot from that set. A registry invariant test pins the (parent type, slot) pairs across a hook list to be unique, so the parent of any row is unambiguous.
- The parent-matching rule replaces hook matching: the parent of a row is the row on the same gear whose type is in the child type's hook list and whose slot equals the child's slot (or is single).
- Service plans target slots the same way: a plan with no position covers all slots of the type; a plan with a position targets that slot.
- The down migration's hook re-derivation is inlined from the registry; a part type the mapping does not cover leaves its hook NULL, and the NOT NULL re-assertion fails the rollback loudly instead of writing a guessed value.
- The glossary defines `hook` as shape-only, `attachment` as a part mounted at a slot of a gear, and `position` as the mount point (front, rear, single); [ADR-0003](0003-flat-attachment-rows-against-the-top-level-gear.md) names the row's `position` where it once named the `hook`.
