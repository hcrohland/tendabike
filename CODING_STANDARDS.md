# Coding Standards

## Props

Prop defaults are set in the `$props()` destructuring, not as `?? fallback`s at the use site. Declare `required = false`, then pass `{required}` — not `required={required ?? false}`.

## Comments

Comments describe what the code **does**, not what **changed**. The commit message is where the change is explained; the comment is where the code is explained.

- No issue references in comments (`issue #717`, `Closes #N`, etc.). Deliberately a reviewer judgement call, not a lint candidate: the ref is the *tell* for change-language, and acting on it rewords the "what changed" prose — a bigger fix than deleting the ref. A grep treats the symptom (drops the ref, keeps the change-language) and is evadable, so the reviewer is the gate. Spec references (`spec #795`, `spec #795 §2.1`) carry design rationale and are allowed
- No change-language: "no longer", "previously", "now carries", "was removed", "moved to"
- No restating the diff: if the code says `message: None`, the comment doesn't need to say "the message is no longer stored here"
- Minimal diff: an edit to a comment touches only the lines the change alters — no reflows and no rewording of surrounding text, even when the wrap looks stale

## User-facing strings

Reuse an existing message that already expresses the same text rather than adding a duplicate. The shared `action_*` labels (`action_delete`, `action_close`, …) cover most buttons and are the first place to look; a new message is for genuinely new phrasing, not a rewording of a string the app already has.

## Rendered output

A behaviour-preserving change moves no pixels. When a diff touches a surface the user reads (a label, a row, a card, a page), any rendered difference must trace to an intended change. The test: run the changed composition rule against the data it composes — if the rendered output changes and the ticket does not intend it, flag it. A difference the implementer calls "a data artifact" is a difference.

## One file per module name

A frontend lib module must not exist in both `<name>.ts` and `<name>.svelte.ts` forms. One file per module name: if a module uses `$state`, it is a single `.svelte.ts` file; if it does not, it is a single `.ts` file.

## Wire shapes

The type an endpoint returns is named in the entity's lib module (e.g. `UserState`, `Summary` in `frontend/src/lib/user.svelte.ts`); a fetch result is never `any[]` or an inline object literal at the call site. Naming the shape is what puts every field — including ones like `disabled` — in front of the type-checker; `any[]` hides them.

## New columns

A field added to a persisted entity's wire shape is **NULL on every row that predates it**. The DB-to-domain read path must tolerate that absence with a default (`unwrap_or` / `unwrap_or_default`) — never `.expect()`, which is a runtime panic on existing data, not a compile error: the compiler can't see that old rows lack the value. New rows carry the value from the write path; the read-path default covers the rows that predate the column.

## ID types

A struct field that carries a domain ID is typed as the newtype (`StravaId`, `UserId`, …), not the bare integer. The newtype's serde derives handle (de)serialization from the wire number transparently.

## Test guides

Each crate's test guide (`backend/docs/tests/<crate>.md`) is the navigation surface for its test infrastructure. When a test double, fixture, or seam is added, renamed, or removed, update the guide in the same commit — a guide pointing at a double that no longer exists is a broken pointer.

## Cross-crate narration

A crate's test suite and its guide narrate only their own crate. Naming another crate's test internals — what its suite covers or skips, how it assembles — leaks that crate's internals into the wrong context: the reader of one crate's tests should not need the other's. An interface reference (a trait import, a seam type) is the dependency stated; narration of the other side's test structure is not.

## Fixture shapes

A hand-built fixture row (an attachment, a part, a plan) is a claim that the domain can produce that shape. When the fixture's shape is load-bearing for the behaviour under test, ground it in the domain's write path — its tests, the store's writes, the ADR — before encoding it. A test that passes on a row the domain can never write encodes a hypothesis as fact, and the next reader takes the comment at face value.

## Test hygiene

The prune criteria — the signs an audit looks for and the reviewer rejects, established by the #1160 provider prune and reapplied across the crates in #1180. Each line names the sign, then the healthy form.

The home is deliberate: the shared test guide (`backend/docs/tests.md`) is the implementer's required read, and the implementer carries the most context pressure — enforcement material lives here instead, with the reviewer/fixer, who has the least (they receive the diff, no exploration needed).

- **Mock-echo**: the assertion checks the double's own canned reply — the test proves the double, not the code. Healthy: the assertion consumes what the production code computed — a transformed value, a captured argument, a summary shape.
- **Tautology**: a `Default`/`Clone`/`PartialEq` derive, a constant asserted against its own definition, or a library's formatting pinned as domain behaviour. Healthy: pin the domain's computation or the wire contract.
- **Witness test**: a test of an `#[automock]`/`mock!` double itself — set an expectation, assert the canned outcome. Healthy: tests drive the production logic across the seam; the double's generation is mockall's job.
- **Test-only-helper test**: a test of a `#[cfg(test)]`-only helper whose production counterpart is pinned elsewhere or nowhere. Healthy: pin the production path; when the helper goes, its tests go with it or move to the production pin.
- **Unpinned `expect_*`**: the test name claims a call the mock satisfies with zero calls. Healthy: `.times(n)` wherever the call happening *is* the behaviour.
- **Stateful double**: a hand-rolled call-order counter scripting canned responses. Healthy: stateless id-keyed expectations; `.times(n)` for the call count. An observation recorder that shares its recording (the `RecordingPusher` pattern) is not the violation — the statelessness rule binds scripting responses, not observing calls.
- **Delegation violation**: a test asserting behaviour another suite owns — a domain test simulating store keying or PK enforcement, a seam test re-asserting a domain result. Healthy: the shared guide's seam-model table assigns ownership; pin your own layer's facts, delegate the rest.

## Public surface

Every item has the narrowest visibility that compiles: `pub` only if a different crate names it, `pub(crate)` only if a different module names it, `private` otherwise.

The test: drop the modifier. If it still compiles, the item was over-exposed. A public item no consumer names is case-specific weight exported past the seam (see [Generality](#generality)).

## Removed names

A removed Rust item is gated by the compiler — a dead call stops compiling. A consumer that references the removal as a string is not: a route path, an endpoint, a message key compiles clean and fails at runtime. When a diff removes a name the repo references as a string, sweep the working tree for surviving references (grep the pattern) in the same change. A spec's "nothing links to it" is a claim, not a sweep.

## Glob imports

No glob imports (`use x::*`) — name the items. The one exception is `pub use <module>::*;`, which collects a module's exports for public consumption (the `lib.rs`/aggregator re-exports). Two narrower allowances: `use super::*;` inside a test module (`*_tests.rs` or an inline `#[cfg(test)] mod tests`), and an enum-variant glob (`use SomeEnum::*;`) inside a `match` arm.

## Generality

Flag designs that are more specific than their weakest consumer requires. The seam should be as general as the least-capable caller needs:

- A trait bound that only the concrete impl needs belongs on the impl, not the trait (consumers' mocks shouldn't carry it).
- Identical setup/teardown across multiple test modules is one helper, not N copies.
- A mock that implements traits the code under test never calls is over-broad; narrow it to what's exercised.

The test: could a second consumer (a new provider, a new test module) use this shape unchanged? If not, the shape is carrying case-specific weight that belongs elsewhere.

## Shared helpers

A change to a helper several surfaces read (a label, a predicate, a formatter) must account for every consumer: a changed gating condition carries a test per branch, and the diff shows the consumers were checked, not just the surface that prompted the change.
