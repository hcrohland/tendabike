# Database changes

This file is the disclosure target for the whole DB-change workflow: the frequent
cases below, the rules that govern them, and the collision case.

A migration's version is its filename prefix: the **date** in front, an
**ordering serial** behind (e.g. `20261115` + `151216`). `cargo sqlx migrate add`
always mints the newest version.

## The workflow

Two cases:

- **Query change (no schema change):** edit the query, then `cargo sqlx prepare`
  to refresh the offline cache. Verify with `cargo sqlx prepare --check`.
- **Schema change (new migration):** `cargo sqlx migrate add <description>` →
  edit the up/down SQL → `cargo sqlx migrate run` → update any queries the new
  columns affect → `cargo sqlx prepare`. Verify `cargo sqlx migrate info` shows
  it installed with no "different checksum" flag and `cargo sqlx prepare --check`
  passes.

## The rules
- A migration is **frozen once applied** — change its behaviour with a new
  migration, not by editing the applied one. The only way to unfreeze it is
  `cargo sqlx migrate revert`, and that works **only while the migration is
  uncommitted** (not in git). Once committed, it's frozen for good.
- **Never edit the database by hand, and never reset it.** Every change goes
  through `cargo sqlx migrate` (`run`, `revert`, `add`). `migrate override` is
  off limits.
- **Never edit the offline cache by hand.** The files in `backend/sqlx/.sqlx/`
  and their checksums are generated exclusively by `cargo sqlx prepare` —
  re-run it after a query or schema change. Don't edit a `.sqlx` entry, rename
  one, or recompute its checksum: if it's stale, `cargo sqlx prepare` rewrites
  it.

## Resolve a migration collision
A **collision** is two migrations that can't both apply under one version — a
same-version clash from divergent branches. On the DB it shows as `migrate run`
refusing a duplicate version, or (if a renumber happened without a revert) a
checksum mismatch: *"previously applied but has been modified."* The DB has
applied at most one of the two — **yours** or **main's**.

**Prevent it:** merge `main` before committing your migration. The clean fix
below is only available while your migration is uncommitted; catching the clash
early keeps you in that window.

The rule: **a migration cannot keep a colliding version.** You yield yours (never
main's) and re-express it under a new version — but only once it is
**un-applied**.

**Precondition:** your colliding migration is the **latest applied** and
**uncommitted**. `migrate revert` undoes only the latest migration (and needs
your down file), and a committed migration is frozen — so if yours is committed,
or if migrations were applied after yours, stop and escalate. Don't rewrite
shared history.

1. **Make your migration un-applied.**
   - Yours was applied → `cargo sqlx migrate revert`.
   - Main's was applied, or neither was → leave the DB as is.
2. **Re-express it under a new version.** `cargo sqlx migrate add
   <description>` mints the newest version (later than main's, by construction).
   Move your up and down SQL into the new migration, then remove the old
   (colliding) one.
3. **Run both.** `cargo sqlx migrate run` applies main's (its version) and yours
   (the new one), in order.

Done when `migrate info` shows both installed with no "different checksum" flag
and `cargo sqlx prepare --check` passes.

## Recover from a drifted shared database

A **drift** is the live database's schema no longer matching your code because a
concurrent agent or worktree on the *same* database applied a migration you don't
have. The tell: `cargo sqlx prepare --check` (or the offline `cargo check`) fails
on a column or table **your changes don't touch** — your queries are right for your
code; the DB moved out from under them. (If the failing column is one *you* added,
it's just an un-run migration — `cargo sqlx migrate run`.)

Do not reset or drop the shared database: a concurrent session depends on it.
Fall back to a fresh one:

1. **Create a fresh database** named after your branch — `tendabike-<branchname>`
   (a slash becomes a dash, e.g. `tendabike-fix-shop-bugs-1095` for
   `fix/shop-bugs-1095`). Point `DATABASE_URL` at it and run
   `cargo sqlx database setup`, which creates the database and applies your
   migrations.
2. **Regenerate the offline cache** against the clean DB. `cargo sqlx prepare`.

Done when `cargo sqlx prepare --check` passes. Commit with that `DATABASE_URL` set.
