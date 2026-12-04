// This file is part of TendaBike.
//
// TendaBike is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published
// by the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// TendaBike is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with TendaBike. If not, see <https://www.gnu.org/licenses/>.

//! The `db-populate` prep step's integration suite.
//!
//! Verifies [`tb_sqlx::snapshot::populate`] — the library function the
//! `db-populate` bin wraps — against a real Postgres database: the fixture
//! state (user 1 present) is a populated state (`AlreadyPopulated`), a wiped
//! database comes back `Populated` with the dev user readable and the
//! provider row in place, and a call after the populate is a no-op again.
//!
//! This is a real-database contract: it needs `SCRATCH_DATABASE_URL` (a
//! disposable Postgres), so it is `#[ignore]`d (run with
//! `-- --include-ignored`). It is an integration-test file rather than a test
//! module in the bin: a bin's own test module cannot use the shared
//! `tests/common` scratch helpers — which is why the function lives in the
//! library.
//!
//! The suite works on a **suffixed** scratch database
//! (`<scratch>_db_populate`), not the store-seam suite's: cargo runs test
//! binaries in parallel, and each suite's one-time setup force-drops the
//! database its URL names, so two suites on one URL would drop each other's
//! database out from under the run. The lifecycle is shared through
//! `common/scratch.rs` (the same canary message, the same one-time setup,
//! the same bound, the same lock).

#[path = "common/scratch.rs"]
mod scratch;
use scratch::*;

use tb_domain::{TbResult, UserId, UserStore};
use tb_sqlx::{PopulateOutcome, snapshot::populate};

/// The suite's scratch database url (suffixed, so the parallel store-seam
/// and executor-seam suites never drop this suite's database out from under
/// the run), or the no-URL message.
fn suite_url() -> Result<String, String> {
    suffixed_scratch_url("_db_populate").ok_or_else(|| NO_SCRATCH_URL.to_string())
}

/// Wipe the scratch database (committed): truncate every table to the empty
/// state `populate` must fill. The migration record table is kept (a
/// truncated `_sqlx_migrations` would make the next `DbPool::new` re-apply
/// migrations that already ran).
async fn wipe(pool: &tb_sqlx::DbPool) -> TbResult<()> {
    let mut tx = pool.begin().await?;
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT table_name FROM information_schema.tables \
         WHERE table_schema = 'public' AND table_name NOT IN ('sqlx_migrations', '_sqlx_migrations')",
    )
    .fetch_all(&mut **tx)
    .await
    .map_err(db_err)?;
    sqlx::query(&format!("TRUNCATE {} RESTART IDENTITY", tables.join(", ")))
        .execute(&mut **tx)
        .await
        .map_err(db_err)?;
    tx.commit().await?;
    Ok(())
}

/// The populate contract: the fixture state is already populated, a wiped
/// database comes back `Populated` with the dev user (id 1) readable and the
/// provider row in place, and a call after the populate is a no-op.
#[tokio::test]
#[ignore]
async fn populate_fills_an_empty_db_and_is_a_noop_when_populated() -> TbResult<()> {
    let _lock = LOCK.lock().await;
    let url = suite_url().map_err(|e| tb_domain::Error::AnyFailure(anyhow::anyhow!(e)))?;

    // The one-time scratch-database setup (create + migrate + seed), through
    // the shared fixture builder; the store it returns is rolled back.
    let store = build_workshop_store(Some("_db_populate"))
        .await
        .map_err(|e| tb_domain::Error::AnyFailure(anyhow::anyhow!(e)))?;
    store.rollback().await?;

    let pool = pool(&url)
        .await
        .map_err(|e| tb_domain::Error::AnyFailure(anyhow::anyhow!(e)))?;

    // The fixture state (user 1 present) is a populated state: a call over
    // it is a no-op.
    fresh_fixture(&pool).await?;
    assert_eq!(
        populate(&pool).await?,
        PopulateOutcome::AlreadyPopulated,
        "the fixture state must report AlreadyPopulated"
    );

    // Wipe the database: populate must load the canonical fixture.
    wipe(&pool).await?;
    assert_eq!(
        populate(&pool).await?,
        PopulateOutcome::Populated,
        "populating an empty database must report Populated"
    );

    // The dev user (id 1) is readable, and the provider row is in place
    // (the row `user_provider` reads — the provider resolves).
    let mut store = pool.begin().await?;
    let user = UserStore::user_get(&mut store, UserId::from(1)).await?;
    assert_eq!(
        i32::from(user.id),
        1,
        "the populated database must carry the dev user (id 1)"
    );
    let (provider_id, tendabike_id): (i64, i32) =
        sqlx::query_as("SELECT id, tendabike_id FROM strava_users")
            .fetch_one(&mut **store)
            .await
            .map_err(|e| tb_domain::Error::DatabaseFailure(e.into()))?;
    assert_eq!(
        (provider_id, tendabike_id),
        (1, 1),
        "the populated database must carry the dev user's strava_users row"
    );
    store.rollback().await?;

    // A call after the populate: a no-op.
    assert_eq!(
        populate(&pool).await?,
        PopulateOutcome::AlreadyPopulated,
        "re-running populate must report AlreadyPopulated"
    );
    Ok(())
}
