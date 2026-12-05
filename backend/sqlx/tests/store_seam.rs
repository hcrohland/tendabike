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

//! Store seam integration suite.
//!
//! Loads the standard prepopulated domain fixture into a real Postgres
//! database and verifies the store's I/O contract: the fixture roundtrip,
//! and the store-path rules that only the database adapter can exercise —
//! attachment delete identity, successor lookup, adjacent-merge trigger,
//! `find_part_attached_already` for a never-attached part, activity
//! duplicate-id rejection, update field preservation, time-range boundary,
//! user+time minute match, `get_all` ordering, and the first-user admin seat
//! (the first user of an empty `users` table is the admin, atomically).
//!
//! Domain-level rules (attach, detach, dispose, upsert, delete, and the
//! `ApiWrite`/`ApiRead` dispatch paths) are owned by the in-memory suite in
//! `tb_domain`; this suite asserts only what the store adapter itself must
//! get right.
//!
//! The suite is deterministic: all tests run serialized against one freshly
//! created scratch database; a one-time seed loads the fixture into it, and
//! every test opens a transaction with the sequences reset just past the
//! fixture ids and rolls back, so each test starts from exactly the
//! prepopulated state.
//!
//! The suite manages its scratch database at `SCRATCH_DATABASE_URL` (falling
//! back to `.env`): on first use it force-drops any database left behind by
//! a previous run, creates a fresh one via `MigrateDatabase`, runs the
//! migrations, and seeds the fixture; nothing is dropped at the end of the
//! run, so the next run starts from the same clean slate. The URL's user
//! must hold createdb rights on that server. The suite never connects to
//! `DATABASE_URL` or `DB_URL`, which point at the developer's working
//! database: the original `DATABASE_URL`-based design seeded that database
//! in place, and a local run destroyed real data. It reads the two variables
//! only to refuse a collision — a scratch URL that equals either fails the
//! run instead of dropping real data.
//!
//! The suite is ignored by default: every test carries
//! `#[ignore]`, so a plain `cargo test --workspace` run (no database)
//! reports the 21 tests ignored and executes none of them,
//! and the existing in-memory suites stay green. It runs with
//! `cargo test -- --include-ignored` (the `--` matters: `--include-ignored`
//! is a libtest flag, not a cargo flag), and it fails loudly whenever it
//! cannot run: without `SCRATCH_DATABASE_URL`, every test fails with the
//! no-URL message, and a scratch database that cannot be prepared fails
//! every test with the one root-cause string. A test that verified nothing
//! never passes.
//!
//! The CI job that runs this suite against a real Postgres service is the
//! required `rust` job in `.github/workflows/test.yml`: it
//! carries a `postgres:18` service, sets `SCRATCH_DATABASE_URL` to a scratch
//! database, and runs `cargo test --release -- --include-ignored`, so the
//! suite is part of the one required gate.
//! `database_is_reachable` is the named canary: it fails the job loudly when
//! the scratch database cannot be prepared.

use std::collections::HashMap;
use std::str::FromStr;
use std::time::Duration;

use tb_domain::test_support::{
    fixtures::{sample_purchase_date, test_session},
    part_type_ids,
};
use tb_domain::{
    ActTypeId, Activity, ActivityId, ActivityStore, Attachment, AttachmentStore, MAX_TIME,
    NotificationStore, Part, PartId, PartStore, PartTypeId, ServicePlan, ServicePlanId,
    ServicePlanStore, UsageId, UsageStore, UserId, UserStore,
};
use tb_provider::Store;
use tb_provider::icu::{IcuEvent, IcuId, IcuObjectType, IcuSpec};
use tb_sqlx::SqlxConn;
use tb_sqlx::{SNAPSHOT_JSON, StoreSnapshot};
use time::{OffsetDateTime, macros::datetime};
use tokio::sync::MutexGuard;
use uuid::Uuid;

use part_type_ids::{BIKE, CHAIN};

#[path = "common/scratch.rs"]
mod scratch;
use scratch::*;

/// A test handle: one transaction on the shared test database. The lock is
/// held for the whole test so all tests in this suite run serialized; the
/// transaction is rolled back when the store is dropped.
struct Seam {
    /// Declared first so it is dropped first: the transaction rolls back
    /// while the lock below is still held.
    store: tb_sqlx::SqlxConn<'static>,
    /// Declared last so it is dropped last: the lock stays held while the
    /// test's transaction is rolled back on drop.
    _lock: MutexGuard<'static, ()>,
}

/// Open a fresh fixture transaction for a test, or the root-cause string of
/// why the seam cannot be opened (the test then fails loudly with it).
///
/// The lock first: the one-time scratch-database setup and the pool
/// connection (and its no-op migration run) are taken while the lock is
/// held, so tests never contend for the database.
///
/// The fixture builder (`build_workshop_store`) seeds the scratch database
/// from the `StoreSnapshot` fixture and returns a `Store` over that Postgres
/// connection. The pool is local to the builder: it is dropped when the
/// builder returns, and the transaction keeps the pool alive internally
/// through its own `Arc` handle until it is rolled back.
async fn seam() -> Result<Seam, String> {
    let lock = LOCK.lock().await;
    let store = build_workshop_store(None).await?;
    Ok(Seam { store, _lock: lock })
}

/// Run a test body against a fresh fixture transaction: opens the seam
/// (failing the test loudly with the root-cause string when it cannot — this
/// machine has no `SCRATCH_DATABASE_URL`, or the scratch database could not
/// be prepared), hands the store to the body by value, and returns the
/// body's result. The body never commits, so the transaction is rolled
/// back when the body's future drops; the `Seam`'s lock stays held until
/// that drop, so the suite still runs serialized — the destructure binds
/// `_lock` before `store`, and locals drop in reverse binding order, so the
/// lock outlives the store's rollback.
async fn with_seam<R>(f: impl FnOnce(tb_sqlx::SqlxConn<'static>) -> R) -> tb_domain::TbResult<()>
where
    R: std::future::Future<Output = tb_domain::TbResult<()>>,
{
    let Seam { _lock, store } = match seam().await {
        Ok(seam) => seam,
        Err(err) => panic!("{err}"),
    };
    f(store).await
}

// ---------------------------------------------------------------------------
// Sample data helpers, mirroring the in-memory suite's helpers
// ---------------------------------------------------------------------------

/// The in-memory suite's first attachment time (2024-01-01).
fn attachment_time() -> OffsetDateTime {
    datetime!(2024-01-01 00:00 UTC)
}

/// The in-memory suite's later attachment time (2024-06-01).
fn later_time() -> OffsetDateTime {
    datetime!(2024-06-01 00:00 UTC)
}

/// The in-memory suite's activity start (2023-11-14T22:13:20Z).
fn activity_start() -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(1700000000).unwrap()
}

/// An attachment with a fresh usage id, as `Attachment::new` builds it (that
/// constructor is `pub(crate)` in the domain, so the seam builds the same
/// value from the public fields).
fn att(
    part: PartId,
    attached: OffsetDateTime,
    gear: PartId,
    position: tb_domain::Position,
    detached: OffsetDateTime,
) -> Attachment {
    Attachment {
        part_id: part,
        attached,
        gear,
        position,
        detached,
        usage: UsageId::from(Uuid::now_v7()),
    }
}

/// Insert an attachment row in a historical shape the store's create cannot
/// produce (a raw hook value, a NULL position): the migration tests seed
/// pre-migration rows this way.
async fn insert_raw_att(
    store: &mut SqlxConn<'_>,
    part: PartId,
    attached: OffsetDateTime,
    gear: PartId,
    hook: i32,
    position: Option<&str>,
    detached: OffsetDateTime,
) -> tb_domain::TbResult<()> {
    sqlx::query(
        "INSERT INTO attachments (part_id, attached, gear, hook, position, detached)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(i32::from(part))
    .bind(attached)
    .bind(i32::from(gear))
    .bind(hook)
    .bind(position)
    .bind(detached)
    .execute(&mut ***store)
    .await
    .map(|_| ())
    .map_err(db_err)
}

/// A test ride with the in-memory suite's sample metrics (one hour, 3500s,
/// 50km, 500m up, 300m down, 1000W), parameterized only by the fields the
/// call sites vary: the id, the name, the start instant, and the gear.
fn ride(id: i64, name: &str, start: OffsetDateTime, gear: Option<PartId>) -> Activity {
    Activity {
        id: ActivityId::from(format!("strava:{id}")),
        user_id: UserId::from(1),
        what: ActTypeId::from(1),
        name: name.to_string(),
        start,
        duration: 3600,
        time: Some(3500),
        distance: Some(50000),
        climb: Some(500),
        descend: Some(300),
        energy: Some(1000),
        gear,
        device_name: None,
        external_id: None,
    }
}

/// Create a part like the in-memory tests do.
async fn create_part(
    name: &str,
    vendor: &str,
    model: &str,
    what: PartTypeId,
    store: &mut tb_sqlx::SqlxConn<'_>,
) -> Part {
    Part::create(
        name.to_string(),
        vendor.to_string(),
        model.to_string(),
        what,
        None,
        sample_purchase_date(),
        &test_session(),
        store,
    )
    .await
    .expect("creating a part works")
}

// ---------------------------------------------------------------------------
// Availability
// ---------------------------------------------------------------------------

/// The named canary. The `rust` CI job sets `SCRATCH_DATABASE_URL`
/// unconditionally, so whenever this test runs the scratch database must
/// actually be preparable (dropped if a previous run left it behind, created,
/// migrated, and seeded): the failure is reported here with the suite's
/// unified root-cause string. The bound makes a blackholed endpoint fail in
/// seconds instead of burning the pool's 30-second acquire timeout per test.
///
/// With no `SCRATCH_DATABASE_URL` — a local machine without a scratch
/// database — it fails with the no-URL message like the other tests; the
/// `#[ignore]` attribute keeps it out of plain runs.
#[tokio::test]
#[ignore]
async fn database_is_reachable() {
    let Some(url) = scratch_url() else {
        panic!("{NO_SCRATCH_URL}");
    };
    // Under the lock, like the other tests: the one-time setup runs exactly
    // once per run, and this test is where its failure is reported. The
    // guard's only use of the lock is to hold it for the setup, hence the
    // underscore.
    let _lock = LOCK.lock().await;
    let outcome =
        tokio::time::timeout(Duration::from_secs(10), SETUP.get_or_init(|| setup(&url))).await;
    match outcome {
        Ok(Setup::Ready(_)) => {}
        Ok(Setup::Failed(err)) => panic!(
            "SCRATCH_DATABASE_URL is set ({url}) but the scratch database could \
             not be prepared: {err}"
        ),
        Err(_) => panic!(
            "SCRATCH_DATABASE_URL is set ({url}) but the scratch database could \
             not be prepared: it did not become ready within 10s — is the \
             Postgres service running?"
        ),
    }
    // `_lock` is dropped here, with this test's runtime.
}

// ---------------------------------------------------------------------------
// Fixture
// ---------------------------------------------------------------------------

/// The standard prepopulated fixture, the same snapshot the in-memory suite
/// uses.
fn fixture() -> StoreSnapshot {
    serde_json::from_str(SNAPSHOT_JSON).expect("SNAPSHOT_JSON must be valid JSON")
}

/// The prepopulated fixture loads back from the database unchanged.
#[tokio::test]
#[ignore]
async fn fixture_roundtrip() -> tb_domain::TbResult<()> {
    with_seam(|mut store| async move {
        let snap = fixture();

        // users
        let user = UserStore::user_get(&mut store, UserId::from(1)).await?;
        assert_eq!(user.name, snap.users[0].name);
        assert_eq!(user.firstname, snap.users[0].firstname);
        assert_eq!(user.is_admin, snap.users[0].is_admin);
        assert_eq!(user.avatar, snap.users[0].avatar);
        assert_eq!(user.onboarding_status, snap.users[0].onboarding_status);

        // parts
        for part in &snap.parts {
            let stored = store.partid_get_part(part.id).await?;
            assert_eq!(&stored, part, "part {} roundtrip differs", part.id);
        }

        // attachments
        let mut counted = 0;
        for part in &snap.parts {
            let stored = store.attachments_all_by_part(part.id).await?;
            let expected = snap
                .attachments
                .iter()
                .filter(|a| a.part_id == part.id)
                .collect::<Vec<_>>();
            assert_eq!(
                stored.len(),
                expected.len(),
                "part {} attachment count",
                part.id
            );
            for expected in &expected {
                assert!(
                    stored.iter().any(|a| a == *expected),
                    "part {} is missing one of its attachments",
                    part.id
                );
            }
            counted += stored.len();
        }
        assert_eq!(counted, snap.attachments.len());

        // usages
        for usage in &snap.usages {
            let stored = UsageStore::usage_get(&mut store, usage.id).await?;
            assert_eq!(stored.as_ref(), Some(usage), "usage {} differs", usage.id);
        }

        // activities
        let acts = store.activity_get_all(&UserId::from(1)).await?;
        assert_eq!(acts.len(), snap.activities.len());
        for expected in &snap.activities {
            assert!(
                acts.iter().any(|a| a == expected),
                "activity {} ({}) missing",
                expected.id,
                expected.name
            );
        }

        Ok(())
    })
    .await
}

// ---------------------------------------------------------------------------
// User: store-path rules
// ---------------------------------------------------------------------------

/// The first user created in an empty `users` table gets the instance's
/// admin seat (`is_admin = true`); the second and every subsequent user
/// does not (spec #905).
#[tokio::test]
#[ignore]
async fn first_user_in_empty_table_is_admin() -> tb_domain::TbResult<()> {
    with_seam(|mut store| async move {
        // Empty the users table (and its dependents) inside this test's
        // rolled-back transaction.
        sqlx::query("TRUNCATE users CASCADE")
            .execute(&mut **store)
            .await
            .map_err(db_err)?;

        let first = UserStore::user_create(&mut store, "Ana", "Admin", &None).await?;
        assert!(
            first.is_admin,
            "the first user of an empty database is the admin"
        );

        let second = UserStore::user_create(&mut store, "Bob", "Bike", &None).await?;
        assert!(!second.is_admin, "the second user is not the admin");

        Ok(())
    })
    .await
}

/// Concurrent first logins race for the admin seat (spec #905): the
/// check-and-insert must be atomic. The racing create blocks on the
/// winner's open transaction — a bounded `lock_timeout` turns the block
/// into a deterministic failure (a non-atomic check-then-insert would not
/// block and would mint a second admin) — and once the winner commits, the
/// loser creates a non-admin.
///
/// Unlike the other tests this one *commits* (the race needs two live
/// transactions), so it restores the prepopulated fixture before returning.
#[tokio::test]
#[ignore]
async fn concurrent_first_logins_produce_exactly_one_admin() -> tb_domain::TbResult<()> {
    let _lock = LOCK.lock().await;
    let url = match scratch_url() {
        Some(url) => url,
        None => panic!("{NO_SCRATCH_URL}"),
    };
    match SETUP.get_or_init(|| setup(&url)).await {
        Setup::Ready(_) => {}
        Setup::Failed(err) => panic!("the scratch database could not be prepared: {err}"),
    }
    let pool = pool(&url)
        .await
        .unwrap_or_else(|err| panic!("the scratch database could not be prepared: {err}"));

    // The race needs an empty `users` table visible to both transactions,
    // so this truncate commits (unlike the other tests' rolled-back one).
    let mut tx = pool.begin().await?;
    sqlx::query("TRUNCATE users CASCADE")
        .execute(&mut **tx)
        .await
        .map_err(db_err)?;
    tx.commit().await?;

    // The winner: creates the first user (the admin) and holds its
    // transaction — and with it the first-user lock — open.
    let mut winner = pool.begin().await?;
    let first = UserStore::user_create(&mut winner, "Ada", "Lovelace", &None).await?;
    assert!(
        first.is_admin,
        "the first user of an empty database is the admin"
    );

    // The loser: its create must block on the winner's lock. The bounded
    // `lock_timeout` makes the block a deterministic failure.
    let mut loser = pool.begin().await?;
    sqlx::query("SET LOCAL lock_timeout = '250ms'")
        .execute(&mut **loser)
        .await
        .map_err(db_err)?;
    let err = UserStore::user_create(&mut loser, "Grace", "Hopper", &None)
        .await
        .expect_err("the racing create must block on the winner's first-user lock");
    assert!(
        matches!(err, tb_domain::Error::DatabaseFailure(_)),
        "the blocked create must surface as a DatabaseFailure, got {err:?}"
    );

    // The winner commits: the lock is released and the first user is
    // committed. The loser's transaction is aborted by the timed-out
    // statement, so the retry starts a fresh one.
    winner.commit().await?;
    let mut loser = pool.begin().await?;
    let second = UserStore::user_create(&mut loser, "Grace", "Hopper", &None).await?;
    assert!(
        !second.is_admin,
        "the racing create that lost the race is not the admin"
    );
    let admins: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE is_admin")
        .fetch_one(&mut **loser)
        .await
        .map_err(db_err)?;
    assert_eq!(admins, 1, "exactly one admin after the race");
    loser.commit().await?;

    // This test committed rows: restore the prepopulated fixture for the
    // rest of the suite.
    fresh_fixture(&pool).await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Attachment: store-path rules
// ---------------------------------------------------------------------------

/// The position column roundtrips on real Postgres: a row written with a slot
/// reads it back, and a legacy row whose position column is NULL reads back
/// as the single slot (the domain maps NULL to single).
#[tokio::test]
#[ignore]
async fn attachment_position_roundtrip() -> tb_domain::TbResult<()> {
    with_seam(|mut store| async move {
        let bike = create_part("Bike 1", "TendaBike", "Standard", BIKE, &mut store).await;
        let wheel = create_part(
            "Front Wheel",
            "Zipp",
            "404 Firecrest",
            part_type_ids::FRONT_WHEEL,
            &mut store,
        )
        .await;
        let chain = create_part("Test Chain", "Shimano", "CN-M510", CHAIN, &mut store).await;

        let t1 = attachment_time();
        AttachmentStore::attachment_create(
            &mut store,
            att(wheel.id, t1, bike.id, tb_domain::Position::Front, MAX_TIME),
        )
        .await?;
        AttachmentStore::attachment_create(
            &mut store,
            att(
                chain.id,
                t1,
                bike.id,
                tb_domain::Position::Single,
                later_time(),
            ),
        )
        .await?;

        let read_wheel = store
            .attachment_get_by_part_and_time(wheel.id, t1)
            .await?
            .expect("the wheel row");
        assert_eq!(read_wheel.position, tb_domain::Position::Front);

        let read_chain = store
            .attachment_get_by_part_and_time(chain.id, t1)
            .await?
            .expect("the chain row");
        assert_eq!(read_chain.position, tb_domain::Position::Single);

        // A legacy row with a NULL position reads back as the single slot.
        insert_raw_att(
            &mut store,
            chain.id,
            later_time(),
            bike.id,
            1,
            None,
            MAX_TIME,
        )
        .await?;
        let read_null = store
            .attachment_get_by_part_and_time(chain.id, later_time())
            .await?
            .expect("the legacy row");
        assert_eq!(read_null.position, tb_domain::Position::Single);

        Ok(())
    })
    .await
}

/// The brake-consolidation migration re-points existing front/rear brake data
/// onto the single positioned brake type (id 7) and back-fills the position
/// from the old type (front-type -> front, rear-type -> rear), across parts,
/// attachment rows, and service plans. The rear-brake type (id 8) is retired;
/// its id is a gap. The re-pointing statements mirror
/// `migrations/*_brake_position.up.sql`; they run here against rows the test
/// inserts in the pre-migration shape, since the migration itself already ran
/// (on an empty database) during the one-time scratch setup.
#[tokio::test]
#[ignore]
async fn brake_consolidation_migration_repoints_and_backfills() -> tb_domain::TbResult<()> {
    with_seam(|mut store| async move {
        let t1 = attachment_time();
        let bike = create_part("Bike 1", "TendaBike", "Standard", BIKE, &mut store).await;
        // Pre-migration shape: the front and rear brake are separate types
        // (7 and 8), and the brake pad hooks onto whichever brake it is on.
        let front_brake = create_part(
            "Front Brake",
            "Shimano",
            "BR-R571",
            PartTypeId::from_id(7),
            &mut store,
        )
        .await;
        let rear_brake = create_part(
            "Rear Brake",
            "Shimano",
            "BR-R571",
            PartTypeId::from_id(8),
            &mut store,
        )
        .await;
        let front_pad = create_part(
            "Front Pads",
            "Shimano",
            "J03C",
            PartTypeId::from_id(6),
            &mut store,
        )
        .await;
        let rear_pad = create_part(
            "Rear Pads",
            "Shimano",
            "J03C",
            PartTypeId::from_id(6),
            &mut store,
        )
        .await;

        // Attachment rows in the pre-migration shape: no position back-filled,
        // the brake pads hooked onto their specific brake type. The raw insert
        // seeds the shape the store's create cannot produce (the hook is the
        // pre-migration value, the position is NULL).
        insert_raw_att(&mut store, front_brake.id, t1, bike.id, 1, None, MAX_TIME).await?;
        insert_raw_att(&mut store, rear_brake.id, t1, bike.id, 1, None, MAX_TIME).await?;
        insert_raw_att(
            &mut store,
            front_pad.id,
            t1,
            front_brake.id,
            7,
            None,
            MAX_TIME,
        )
        .await?;
        insert_raw_att(
            &mut store,
            rear_pad.id,
            t1,
            rear_brake.id,
            8,
            None,
            MAX_TIME,
        )
        .await?;

        // Service plans targeting the old front/rear brake types.
        let front_plan = Uuid::now_v7();
        let rear_plan = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO service_plans (id, what, name) VALUES ($1, 7, 'Front brake service')",
        )
        .bind(front_plan)
        .execute(&mut **store)
        .await
        .map_err(db_err)?;
        sqlx::query(
            "INSERT INTO service_plans (id, what, name) VALUES ($1, 8, 'Rear brake service')",
        )
        .bind(rear_plan)
        .execute(&mut **store)
        .await
        .map_err(db_err)?;

        // Apply the migration's re-pointing + back-fill (mirrors the up file).
        sqlx::query(
            "UPDATE attachments a SET position = 'front' FROM parts p
             WHERE a.part_id = p.id AND p.what = 7 AND a.position IS NULL",
        )
        .execute(&mut **store)
        .await
        .map_err(db_err)?;
        sqlx::query(
            "UPDATE attachments a SET position = 'rear' FROM parts p
             WHERE a.part_id = p.id AND p.what = 8 AND a.position IS NULL",
        )
        .execute(&mut **store)
        .await
        .map_err(db_err)?;
        sqlx::query(
            "UPDATE attachments SET position = 'front' WHERE hook = 7 AND position IS NULL",
        )
        .execute(&mut **store)
        .await
        .map_err(db_err)?;
        sqlx::query("UPDATE attachments SET position = 'rear' WHERE hook = 8 AND position IS NULL")
            .execute(&mut **store)
            .await
            .map_err(db_err)?;
        sqlx::query("UPDATE parts SET what = 7 WHERE what = 8")
            .execute(&mut **store)
            .await
            .map_err(db_err)?;
        sqlx::query("UPDATE attachments SET hook = 7 WHERE hook = 8")
            .execute(&mut **store)
            .await
            .map_err(db_err)?;
        sqlx::query(
            "UPDATE service_plans SET position = 'front' WHERE what = 7 AND position IS NULL",
        )
        .execute(&mut **store)
        .await
        .map_err(db_err)?;
        sqlx::query(
            "UPDATE service_plans SET position = 'rear' WHERE what = 8 AND position IS NULL",
        )
        .execute(&mut **store)
        .await
        .map_err(db_err)?;
        sqlx::query("UPDATE service_plans SET what = 7 WHERE what = 8")
            .execute(&mut **store)
            .await
            .map_err(db_err)?;

        // Parts: both brakes are now the single brake type; no rear brake (8)
        // remains.
        assert_eq!(
            store.partid_get_part(front_brake.id).await?.what,
            PartTypeId::from_id(7)
        );
        assert_eq!(
            store.partid_get_part(rear_brake.id).await?.what,
            PartTypeId::from_id(7)
        );

        // Brake-part attachment rows: the position is back-filled from the old
        // type.
        assert_eq!(
            store
                .attachment_get_by_part_and_time(front_brake.id, t1)
                .await?
                .expect("front brake row")
                .position,
            tb_domain::Position::Front
        );
        assert_eq!(
            store
                .attachment_get_by_part_and_time(rear_brake.id, t1)
                .await?
                .expect("rear brake row")
                .position,
            tb_domain::Position::Rear
        );

        // Brake-pad attachment rows: re-pointed to the single brake hook with
        // the position back-filled. The hook column is frozen (the domain no
        // longer reads it), so it is checked on the raw row.
        let front_pad_att = store
            .attachment_get_by_part_and_time(front_pad.id, t1)
            .await?
            .expect("front pad row");
        assert_eq!(front_pad_att.position, tb_domain::Position::Front);
        let rear_pad_att = store
            .attachment_get_by_part_and_time(rear_pad.id, t1)
            .await?
            .expect("rear pad row");
        assert_eq!(rear_pad_att.position, tb_domain::Position::Rear);
        let pad_hooks: Vec<i32> =
            sqlx::query_scalar("SELECT hook FROM attachments WHERE part_id IN ($1, $2)")
                .bind(i32::from(front_pad.id))
                .bind(i32::from(rear_pad.id))
                .fetch_all(&mut **store)
                .await
                .map_err(db_err)?;
        assert_eq!(
            pad_hooks,
            vec![7, 7],
            "the pad hooks are re-pointed to the brake type"
        );

        // Service plans: re-pointed to the single brake type with the position
        // preserved.
        let by_id: std::collections::HashMap<Uuid, (i32, Option<String>)> =
            sqlx::query_as("SELECT id, what, position FROM service_plans WHERE id IN ($1, $2)")
                .bind(front_plan)
                .bind(rear_plan)
                .fetch_all(&mut **store)
                .await
                .map_err(db_err)?
                .into_iter()
                .map(|(id, what, position)| (id, (what, position)))
                .collect();
        assert_eq!(by_id[&front_plan], (7, Some("front".to_string())));
        assert_eq!(by_id[&rear_plan], (7, Some("rear".to_string())));

        Ok(())
    })
    .await
}

/// The wheel-slot back-fill migration (generalizing the brake consolidation)
/// gives every attachment row and wheel-hooked service plan a slot, derived
/// from the old hook values and the wheel types: front-wheel hooks -> front,
/// rear-wheel hooks -> rear, wheel rows -> their slot from the part type,
/// remaining nulls -> single. The hook column is left untouched (it stays
/// authoritative until the code stops reading it), and pre-existing positions
/// (brake rows) are preserved. The down migration reverses exactly the rows
/// the up migration set. The statements mirror
/// `migrations/*_attachment_position_slot.up.sql` / `.down.sql`; they run
/// here against rows the test inserts in the pre-migration shape, since the
/// migration itself already ran (on an empty database) during the one-time
/// scratch setup.
#[tokio::test]
#[ignore]
async fn wheel_slot_backfill_migration_backfills_and_reverses() -> tb_domain::TbResult<()> {
    with_seam(|mut store| async move {
        let t1 = attachment_time();
        let bike = create_part("Bike 1", "TendaBike", "Standard", BIKE, &mut store).await;
        let front_wheel = create_part(
            "Front Wheel",
            "DT Swiss",
            "X1950",
            part_type_ids::FRONT_WHEEL,
            &mut store,
        )
        .await;
        let rear_wheel = create_part(
            "Rear Wheel",
            "DT Swiss",
            "X1950",
            part_type_ids::REAR_WHEEL,
            &mut store,
        )
        .await;
        let front_tire = create_part(
            "Front Tire",
            "Vittoria",
            "Rubino",
            part_type_ids::TIRE,
            &mut store,
        )
        .await;
        let rear_tire = create_part(
            "Rear Tire",
            "Vittoria",
            "Rubino",
            part_type_ids::TIRE,
            &mut store,
        )
        .await;
        let chain = create_part("Test Chain", "Shimano", "CN-M510", CHAIN, &mut store).await;
        // A positioned (brake) row that already carries a position before the
        // migration: the back-fill must leave it alone.
        let front_brake = create_part(
            "Front Brake",
            "Shimano",
            "BR-R571",
            PartTypeId::from_id(7),
            &mut store,
        )
        .await;

        // Attachment rows in the pre-migration shape: no position back-filled.
        // Wheel rows hook the bike (hook 1); tires hook their wheel. The raw
        // insert seeds the shape the store's create cannot produce (the hook
        // is the pre-migration value, the position is NULL).
        insert_raw_att(&mut store, front_wheel.id, t1, bike.id, 1, None, MAX_TIME).await?;
        insert_raw_att(&mut store, rear_wheel.id, t1, bike.id, 1, None, MAX_TIME).await?;
        insert_raw_att(&mut store, front_tire.id, t1, bike.id, 2, None, MAX_TIME).await?;
        insert_raw_att(&mut store, rear_tire.id, t1, bike.id, 5, None, MAX_TIME).await?;
        insert_raw_att(&mut store, chain.id, t1, bike.id, 1, None, MAX_TIME).await?;
        // The brake row already carries a position (pre-existing).
        insert_raw_att(
            &mut store,
            front_brake.id,
            t1,
            bike.id,
            1,
            Some("front"),
            MAX_TIME,
        )
        .await?;

        // Service plans in the pre-migration shape: tire plans hook a wheel,
        // a chain plan hooks the bike.
        let front_plan = Uuid::now_v7();
        let rear_plan = Uuid::now_v7();
        let chain_plan = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO service_plans (id, what, hook, name) VALUES ($1, 3, 2, 'Front tire service')",
        )
        .bind(front_plan)
        .execute(&mut **store)
        .await
        .map_err(db_err)?;
        sqlx::query(
            "INSERT INTO service_plans (id, what, hook, name) VALUES ($1, 3, 5, 'Rear tire service')",
        )
        .bind(rear_plan)
        .execute(&mut **store)
        .await
        .map_err(db_err)?;
        sqlx::query(
            "INSERT INTO service_plans (id, what, hook, name) VALUES ($1, 4, 1, 'Chain service')",
        )
        .bind(chain_plan)
        .execute(&mut **store)
        .await
        .map_err(db_err)?;

        // Apply the up migration's back-fill (mirrors the up file).
        sqlx::query(
            "UPDATE attachments SET position = 'front' WHERE hook = 2 AND position IS NULL",
        )
        .execute(&mut **store)
        .await
        .map_err(db_err)?;
        sqlx::query(
            "UPDATE attachments SET position = 'rear' WHERE hook = 5 AND position IS NULL",
        )
        .execute(&mut **store)
        .await
        .map_err(db_err)?;
        sqlx::query(
            "UPDATE attachments a SET position = 'front' FROM parts p
             WHERE a.part_id = p.id AND p.what = 2 AND a.position IS NULL",
        )
        .execute(&mut **store)
        .await
        .map_err(db_err)?;
        sqlx::query(
            "UPDATE attachments a SET position = 'rear' FROM parts p
             WHERE a.part_id = p.id AND p.what = 5 AND a.position IS NULL",
        )
        .execute(&mut **store)
        .await
        .map_err(db_err)?;
        sqlx::query("UPDATE attachments SET position = 'single' WHERE position IS NULL")
            .execute(&mut **store)
            .await
            .map_err(db_err)?;
        sqlx::query(
            "UPDATE service_plans SET position = 'front' WHERE hook = 2 AND position IS NULL",
        )
        .execute(&mut **store)
        .await
        .map_err(db_err)?;
        sqlx::query(
            "UPDATE service_plans SET position = 'rear' WHERE hook = 5 AND position IS NULL",
        )
        .execute(&mut **store)
        .await
        .map_err(db_err)?;

        // Attachment rows: the slot is back-filled from the hook / part type.
        assert_eq!(
            store
                .attachment_get_by_part_and_time(front_wheel.id, t1)
                .await?
                .expect("front wheel row")
                .position,
            tb_domain::Position::Front
        );
        assert_eq!(
            store
                .attachment_get_by_part_and_time(rear_wheel.id, t1)
                .await?
                .expect("rear wheel row")
                .position,
            tb_domain::Position::Rear
        );
        assert_eq!(
            store
                .attachment_get_by_part_and_time(front_tire.id, t1)
                .await?
                .expect("front tire row")
                .position,
            tb_domain::Position::Front
        );
        assert_eq!(
            store
                .attachment_get_by_part_and_time(rear_tire.id, t1)
                .await?
                .expect("rear tire row")
                .position,
            tb_domain::Position::Rear
        );
        assert_eq!(
            store
                .attachment_get_by_part_and_time(chain.id, t1)
                .await?
                .expect("chain row")
                .position,
            tb_domain::Position::Single
        );
        // The pre-existing brake position is preserved, not clobbered.
        assert_eq!(
            store
                .attachment_get_by_part_and_time(front_brake.id, t1)
                .await?
                .expect("front brake row")
                .position,
            tb_domain::Position::Front
        );

        // Service plans: wheel hooks get the slot; the bike-hooked plan stays
        // slot-less.
        let by_id: std::collections::HashMap<Uuid, Option<String>> =
            sqlx::query_as("SELECT id, position FROM service_plans WHERE id IN ($1, $2, $3)")
                .bind(front_plan)
                .bind(rear_plan)
                .bind(chain_plan)
                .fetch_all(&mut **store)
                .await
                .map_err(db_err)?
                .into_iter()
                .collect();
        assert_eq!(by_id[&front_plan], Some("front".to_string()));
        assert_eq!(by_id[&rear_plan], Some("rear".to_string()));
        assert_eq!(by_id[&chain_plan], None);

        // Apply the down migration's reversal (mirrors the down file) and
        // confirm it resets exactly the rows the up migration set, leaving the
        // pre-existing brake position intact.
        sqlx::query("UPDATE attachments SET position = NULL WHERE hook IN (2, 5)")
            .execute(&mut **store)
            .await
            .map_err(db_err)?;
        sqlx::query(
            "UPDATE attachments a SET position = NULL FROM parts p
             WHERE a.part_id = p.id AND p.what IN (2, 5)",
        )
        .execute(&mut **store)
        .await
        .map_err(db_err)?;
        sqlx::query("UPDATE attachments SET position = NULL WHERE position = 'single'")
            .execute(&mut **store)
            .await
            .map_err(db_err)?;
        sqlx::query("UPDATE service_plans SET position = NULL WHERE hook IN (2, 5)")
            .execute(&mut **store)
            .await
            .map_err(db_err)?;

        // The domain maps a NULL position to the single slot, so the
        // reversal is checked on the raw column: the back-filled rows are
        // NULL again, and the pre-existing brake position survives.
        let nulls: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM attachments
             WHERE part_id IN ($1, $2, $3, $4, $5) AND position IS NULL",
        )
        .bind(i32::from(front_wheel.id))
        .bind(i32::from(rear_wheel.id))
        .bind(i32::from(front_tire.id))
        .bind(i32::from(rear_tire.id))
        .bind(i32::from(chain.id))
        .fetch_one(&mut **store)
        .await
        .map_err(db_err)?;
        assert_eq!(nulls, 5, "the back-filled rows are NULL again");
        // The pre-existing brake position survives the reversal.
        assert_eq!(
            store
                .attachment_get_by_part_and_time(front_brake.id, t1)
                .await?
                .expect("front brake row")
                .position,
            tb_domain::Position::Front
        );

        let reversed: std::collections::HashMap<Uuid, Option<String>> =
            sqlx::query_as("SELECT id, position FROM service_plans WHERE id IN ($1, $2, $3)")
                .bind(front_plan)
                .bind(rear_plan)
                .bind(chain_plan)
                .fetch_all(&mut **store)
                .await
                .map_err(db_err)?
                .into_iter()
                .collect();
        assert_eq!(reversed[&front_plan], None);
        assert_eq!(reversed[&rear_plan], None);
        assert_eq!(reversed[&chain_plan], None);

        Ok(())
    })
    .await
}

/// An attachment delete addresses its row by part + attach time — the
/// database's key — so a stale gear field in the argument does not change
/// which row is deleted (unified rule #407).
#[tokio::test]
#[ignore]
async fn attachment_delete_identity() -> tb_domain::TbResult<()> {
    with_seam(|mut store| async move {
        let bike1 = create_part("Bike 1", "TendaBike", "Standard", BIKE, &mut store).await;
        let bike2 = create_part("Bike 2", "TendaBike", "Pro", BIKE, &mut store).await;
        let chain = create_part("Test Chain", "Shimano", "CN-M510", CHAIN, &mut store).await;

        let t1 = attachment_time();
        let a1 = att(
            chain.id,
            t1,
            bike1.id,
            tb_domain::Position::Single,
            MAX_TIME,
        );
        AttachmentStore::attachment_create(&mut store, a1).await?;

        // A stale gear field in the argument — the row is still addressed by
        // part + attach time and is deleted.
        let stale = Attachment {
            gear: bike2.id,
            ..a1
        };
        let deleted = AttachmentStore::attachment_delete(&mut store, stale).await?;
        assert_eq!(deleted.gear, bike1.id);

        let atts = store.attachments_all_by_part(chain.id).await?;
        assert!(atts.is_empty(), "the row was deleted");

        Ok(())
    })
    .await
}

/// Finding the successor of an attachment: another part, of the same type,
/// at the same slot, attached later — the part's own later rows never count
/// (unified rule #407).
#[tokio::test]
#[ignore]
async fn attachment_find_successor() -> tb_domain::TbResult<()> {
    with_seam(|mut store| async move {
        let bike = create_part("Main Bike", "TendaBike", "Standard", BIKE, &mut store).await;
        let chain = create_part("Test Chain", "Shimano", "CN-M510", CHAIN, &mut store).await;
        let chain2 = create_part("Chain 2", "KMC", "X10", CHAIN, &mut store).await;

        // chain: t1..t2 and its own later row t2..MAX (never its successor);
        // chain2 takes the same slot at t2.
        store
            .attachment_create(att(
                chain.id,
                attachment_time(),
                bike.id,
                tb_domain::Position::Single,
                later_time(),
            ))
            .await?;
        store
            .attachment_create(att(
                chain.id,
                later_time(),
                bike.id,
                tb_domain::Position::Single,
                MAX_TIME,
            ))
            .await?;
        store
            .attachment_create(att(
                chain2.id,
                later_time(),
                bike.id,
                tb_domain::Position::Single,
                MAX_TIME,
            ))
            .await?;

        let successor = store
            .attachment_find_successor(
                chain.id,
                bike.id,
                tb_domain::Position::Single,
                attachment_time(),
                CHAIN,
            )
            .await?
            .expect("the other chain's later row is the successor");
        assert_eq!(successor.part_id, chain2.id);
        assert_eq!(successor.attached, later_time());

        Ok(())
    })
    .await
}

/// The slot-filtered predecessor lookup returns only the part at the queried
/// slot: a front brake at the front slot does not match a query for the rear
/// slot (the flat-row model stores both on the same top-level gear, so the
/// slot filter is what keeps them apart).
#[tokio::test]
#[ignore]
async fn attachment_find_part_of_type_at_position_and_time() -> tb_domain::TbResult<()> {
    with_seam(|mut store| async move {
        let bike = create_part("Main Bike", "TendaBike", "Standard", BIKE, &mut store).await;
        let front_brake = create_part(
            "Front Brake",
            "Shimano",
            "BR-R580",
            part_type_ids::BRAKE,
            &mut store,
        )
        .await;
        let rear_brake = create_part(
            "Rear Brake",
            "Shimano",
            "BR-R580",
            part_type_ids::BRAKE,
            &mut store,
        )
        .await;

        let t1 = attachment_time();
        store
            .attachment_create(att(
                front_brake.id,
                t1,
                bike.id,
                tb_domain::Position::Front,
                MAX_TIME,
            ))
            .await?;
        store
            .attachment_create(att(
                rear_brake.id,
                t1,
                bike.id,
                tb_domain::Position::Rear,
                MAX_TIME,
            ))
            .await?;

        let front = store
            .attachment_find_part_of_type_at_position_and_time(
                part_type_ids::BRAKE,
                bike.id,
                tb_domain::Position::Front,
                t1,
            )
            .await?
            .expect("the front brake is at the front slot");
        assert_eq!(front.part_id, front_brake.id);

        let rear = store
            .attachment_find_part_of_type_at_position_and_time(
                part_type_ids::BRAKE,
                bike.id,
                tb_domain::Position::Rear,
                t1,
            )
            .await?
            .expect("the rear brake is at the rear slot");
        assert_eq!(rear.part_id, rear_brake.id);

        Ok(())
    })
    .await
}

/// The slot-scoped subpart lookup: a sided anchor (front) returns only the
/// subparts at that slot, and a single-slot anchor (a loose top-level part)
/// matches subparts in any slot — the flat rows of a bike's front and rear
/// subparts both sit on the bike, so the slot filter is what scopes them.
#[tokio::test]
#[ignore]
async fn assembly_get_by_types_gear_position_and_time() -> tb_domain::TbResult<()> {
    with_seam(|mut store| async move {
        let bike = create_part("Main Bike", "TendaBike", "Standard", BIKE, &mut store).await;
        let front_tire = create_part(
            "Front Tire",
            "Vittoria",
            "Rubino",
            part_type_ids::TIRE,
            &mut store,
        )
        .await;
        let rear_tire = create_part(
            "Rear Tire",
            "Vittoria",
            "Rubino",
            part_type_ids::TIRE,
            &mut store,
        )
        .await;
        let chain = create_part("Test Chain", "Shimano", "CN-M510", CHAIN, &mut store).await;

        let t1 = attachment_time();
        store
            .attachment_create(att(
                front_tire.id,
                t1,
                bike.id,
                tb_domain::Position::Front,
                MAX_TIME,
            ))
            .await?;
        store
            .attachment_create(att(
                rear_tire.id,
                t1,
                bike.id,
                tb_domain::Position::Rear,
                MAX_TIME,
            ))
            .await?;
        store
            .attachment_create(att(
                chain.id,
                t1,
                bike.id,
                tb_domain::Position::Single,
                MAX_TIME,
            ))
            .await?;

        // The front anchor (a front wheel's subparts): only the front tire.
        let front = store
            .assembly_get_by_types_gear_position_and_time(
                vec![part_type_ids::TIRE],
                bike.id,
                tb_domain::Position::Front,
                t1,
            )
            .await?;
        assert_eq!(front.len(), 1);
        assert_eq!(front[0].part_id, front_tire.id);

        // The rear anchor: only the rear tire.
        let rear = store
            .assembly_get_by_types_gear_position_and_time(
                vec![part_type_ids::TIRE],
                bike.id,
                tb_domain::Position::Rear,
                t1,
            )
            .await?;
        assert_eq!(rear.len(), 1);
        assert_eq!(rear[0].part_id, rear_tire.id);

        // The loose anchor (single slot): the subparts in any slot — both
        // tires and the chain.
        let all = store
            .assembly_get_by_types_gear_position_and_time(
                vec![part_type_ids::TIRE, CHAIN],
                bike.id,
                tb_domain::Position::Single,
                t1,
            )
            .await?;
        let ids: Vec<PartId> = all.iter().map(|a| a.part_id).collect();
        assert_eq!(ids.len(), 3, "the loose anchor matches every slot");
        assert!(ids.contains(&front_tire.id));
        assert!(ids.contains(&rear_tire.id));
        assert!(ids.contains(&chain.id));

        Ok(())
    })
    .await
}

/// Finding the attachment already attached to a part: the row of this part
/// at this gear and slot that ended exactly at the query time — the
/// adjacent-merge trigger (unified rule #407).
#[tokio::test]
#[ignore]
async fn attachment_find_part_attached_already() -> tb_domain::TbResult<()> {
    with_seam(|mut store| async move {
        let bike = create_part("Main Bike", "TendaBike", "Standard", BIKE, &mut store).await;
        let chain = create_part("Test Chain", "Shimano", "CN-M510", CHAIN, &mut store).await;

        // Row t1..t2.
        store
            .attachment_create(att(
                chain.id,
                attachment_time(),
                bike.id,
                tb_domain::Position::Single,
                later_time(),
            ))
            .await?;

        // The row covers t1 but does not end there — not the merge trigger.
        let found = store
            .attachment_find_part_attached_already(
                chain.id,
                bike.id,
                tb_domain::Position::Single,
                attachment_time(),
            )
            .await?;
        assert!(found.is_none());

        // The row ends exactly at t2 — the adjacent-merge trigger.
        let found = store
            .attachment_find_part_attached_already(
                chain.id,
                bike.id,
                tb_domain::Position::Single,
                later_time(),
            )
            .await?
            .expect("the row ending exactly at the time is the merge trigger");
        assert_eq!(found.attached, attachment_time());

        Ok(())
    })
    .await
}

/// `find_part_attached_already` for a part that was never attached is
/// `None` on both stores (no divergence).
#[tokio::test]
#[ignore]
async fn find_attached_already_never_attached() -> tb_domain::TbResult<()> {
    with_seam(|mut store| async move {
        let bike = create_part("Main Bike", "TendaBike", "Standard", BIKE, &mut store).await;
        let chain = create_part("Test Chain", "Shimano", "CN-M510", CHAIN, &mut store).await;

        let found = store
            .attachment_find_part_attached_already(
                chain.id,
                bike.id,
                tb_domain::Position::Single,
                attachment_time(),
            )
            .await?;
        assert!(found.is_none());

        Ok(())
    })
    .await
}

// ---------------------------------------------------------------------------
// Activity: store-path rules
// ---------------------------------------------------------------------------

/// The activity id is a primary key: the INSERT hits the key
/// on a duplicate id and maps to `Error::DatabaseFailure`.
#[tokio::test]
#[ignore]
async fn activity_create_rejects_duplicate_id() -> tb_domain::TbResult<()> {
    with_seam(|mut store| async move {
        let ride = ride(100, "Ride", activity_start(), None);
        store.activity_create(ride.clone()).await?;

        // The first ride is stored, and a different id still succeeds.
        let id = ActivityId::from("strava:100");
        let stored = store
            .activity_read_by_id(&id)
            .await?
            .expect("the first ride is stored");
        assert_eq!(stored.id, id);
        let mut other = ride.clone();
        other.id = ActivityId::from("strava:101");
        store.activity_create(other).await?;

        // The duplicate create comes last: a failed statement aborts the
        // Postgres transaction, so nothing may follow it inside this test.
        let err = store
            .activity_create(ride.clone())
            .await
            .expect_err("a duplicate activity id must fail");
        assert!(
            matches!(err, tb_domain::Error::DatabaseFailure(_)),
            "a duplicate activity id must be a DatabaseFailure, got {err:?}"
        );

        Ok(())
    })
    .await
}

/// Activity update replaces the data fields but keeps the stored row's
/// `utc_offset`, `device_name`, and `external_id` — the fields a frontend
/// round-trip can lose; one rule on both stores (#408 rule 1).
#[tokio::test]
#[ignore]
async fn activity_update_preserves_fields() -> tb_domain::TbResult<()> {
    with_seam(|mut store| async move {
        // A ride stored at 22:13:20+01:00, with device metadata.
        let act = Activity {
            device_name: Some("Garmin Edge".to_string()),
            external_id: Some("garmin_12345".to_string()),
            ..ride(
                100,
                "Morning Ride",
                activity_start().to_offset(time::UtcOffset::from_whole_seconds(3600).unwrap()),
                None,
            )
        };
        store.activity_create(act.clone()).await?;

        // A client that lost the device data updates the name only, with the
        // start in a UTC representation.
        let lossy = Activity {
            name: "Modified Ride".to_string(),
            start: activity_start().to_offset(time::UtcOffset::UTC),
            device_name: None,
            external_id: None,
            ..act.clone()
        };
        let updated = store.activity_update(lossy).await?;

        // The rule: the data fields are replaced …
        assert_eq!(updated.name, "Modified Ride");
        assert_eq!(
            updated.start.unix_timestamp(),
            activity_start().unix_timestamp()
        );
        // … and the stored row keeps its offset, device name, and external id.
        assert_eq!(updated.start.offset().whole_seconds(), 3600);
        assert_eq!(updated.device_name.as_deref(), Some("Garmin Edge"));
        assert_eq!(updated.external_id.as_deref(), Some("garmin_12345"));

        // An update of a missing activity is a NotFound on both stores.
        let ghost = Activity {
            id: ActivityId::from("strava:999"),
            ..act
        };
        let err = store.activity_update(ghost).await;
        assert!(
            matches!(err, Err(tb_domain::Error::NotFound(_))),
            "updating a missing activity must be NotFound, got {err:?}"
        );

        Ok(())
    })
    .await
}

/// Listing activities in a time range: `begin` is included, `end` is
/// excluded — one rule on both stores (#408 rule 2).
#[tokio::test]
#[ignore]
async fn activity_find_range_boundary() -> tb_domain::TbResult<()> {
    with_seam(|mut store| async move {
        let bike = create_part("Road Bike", "Trek", "Domane", BIKE, &mut store).await;
        let start = datetime!(2024-02-01 12:00 UTC);
        let act = ride(100, "Boundary Ride", start, Some(bike.id));
        store.activity_create(act).await?;

        // A window that ends exactly at the activity's start: the boundary ride
        // is outside the range, because end is exclusive.
        let begin = start - time::Duration::minutes(30);
        let found = store
            .activities_find_by_gear_and_time(bike.id, begin, start)
            .await?;
        assert!(
            found.is_empty(),
            "a ride exactly at the range end must be excluded, got {found:?}"
        );

        // A window that begins exactly at the activity's start: begin is
        // inclusive.
        let found = store
            .activities_find_by_gear_and_time(bike.id, start, start + time::Duration::minutes(30))
            .await?;
        assert_eq!(
            found.len(),
            1,
            "a ride exactly at the range begin must be included"
        );
        assert_eq!(found[0].id, ActivityId::from("strava:100"));

        Ok(())
    })
    .await
}

/// The import lookup by user and time matches by the minute, not the
/// instant: the activity's local wall-clock minute (its start in the stored
/// offset) must equal the query's UTC wall-clock minute; one rule on both
/// stores (#408 rule 3). Zero matches is NotFound, exactly one returns the
/// activity, and the maintainer-confirmed duplicate rule applies: two or
/// more activities in the same minute is an Error::Ambiguous.
#[tokio::test]
#[ignore]
async fn activity_get_by_user_and_time() -> tb_domain::TbResult<()> {
    with_seam(|mut store| async move {
        let start = datetime!(2024-02-01 12:00:30 UTC);
        let act = ride(100, "Minute Ride", start, None);
        store.activity_create(act.clone()).await?;

        // A different instant of the same minute: the minute match finds the
        // activity (a zero-offset ride's local minute is its UTC minute).
        let query = start + time::Duration::seconds(15);
        let found = store.get_by_user_and_time(UserId::from(1), query).await?;
        assert_eq!(found.id, ActivityId::from("strava:100"));

        // A different minute: no match.
        let other_minute = start + time::Duration::minutes(2);
        let err = store
            .get_by_user_and_time(UserId::from(1), other_minute)
            .await;
        assert!(
            matches!(err, Err(tb_domain::Error::NotFound(_))),
            "a different minute must not match, got {err:?}"
        );

        // A ride with a +02:00 offset matches only queries whose UTC wall clock
        // equals the ride's local minute (10:53), not its UTC minute (08:53).
        let local_start = OffsetDateTime::from_unix_timestamp(1706777630) // 08:53:50 UTC
            .unwrap()
            .to_offset(time::UtcOffset::from_whole_seconds(7200).unwrap());
        let act2 = Activity {
            id: ActivityId::from("strava:101"),
            start: local_start,
            ..act
        };
        store.activity_create(act2.clone()).await?;

        let query = OffsetDateTime::from_unix_timestamp(1706777630 + 7200 - 20).unwrap(); // 10:53:30 UTC — the ride's local minute
        let found = store.get_by_user_and_time(UserId::from(1), query).await?;
        assert_eq!(found.id, ActivityId::from("strava:101"));

        let next_minute = query + time::Duration::seconds(60); // 10:54:30 UTC
        let err = store
            .get_by_user_and_time(UserId::from(1), next_minute)
            .await;
        assert!(
            matches!(err, Err(tb_domain::Error::NotFound(_))),
            "a different minute must not match, got {err:?}"
        );

        // The confirmed duplicate rule: a second ride in the first ride's minute
        // makes the lookup ambiguous — an error, not a silent first-match, so a
        // conflicting CSV row lands in the bad list.
        let dup = Activity {
            id: ActivityId::from("strava:102"),
            start: start + time::Duration::seconds(15), // 12:00:45 — the first ride's minute
            ..act2.clone()
        };
        store.activity_create(dup).await?;
        let err = store
            .get_by_user_and_time(UserId::from(1), start + time::Duration::seconds(20))
            .await;
        assert!(
            matches!(err, Err(tb_domain::Error::Ambiguous(_))),
            "two same-minute rides must return Error::Ambiguous, got {err:?}"
        );

        Ok(())
    })
    .await
}

/// `get_all` returns the user's activities in ascending start instant —
/// the database's `ORDER BY start` is the one rule on both stores (issue
/// #405). The later ride is created first; the listing must not follow
/// creation order.
#[tokio::test]
#[ignore]
async fn activity_get_all_orders_by_start() -> tb_domain::TbResult<()> {
    with_seam(|mut store| async move {
        let bike = PartId::from(1);

        // The later ride is created first.
        let later = ride(
            100,
            "Later Ride",
            activity_start() + time::Duration::hours(1),
            Some(bike),
        );
        store.activity_create(later).await?;

        // The earlier ride is created second.
        let earlier = ride(101, "Earlier Ride", activity_start(), Some(bike));
        store.activity_create(earlier).await?;

        // The three fixture rides (May 2023) precede the two created rides
        // (November 2023), and the created rides come back in start order,
        // not creation order.
        let acts = store.activity_get_all(&UserId::from(1)).await?;
        let names: Vec<&str> = acts.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "Morning Ride",
                "Hill Repeats",
                "Recovery Spin",
                "Earlier Ride",
                "Later Ride"
            ]
        );

        Ok(())
    })
    .await
}

// ---------------------------------------------------------------------------
// Notification: store-path rules
// ---------------------------------------------------------------------------

/// `notification_create` inserts a row and returns it: the id is server-assigned
/// (v7), the state is `new`, and the kind's data is round-tripped through the
/// row's id/name columns.
#[tokio::test]
#[ignore]
async fn notification_create_roundtrip() -> tb_domain::TbResult<()> {
    with_seam(|mut store| async move {
        let recipient = UserId::from(1);
        let kind = tb_domain::NotificationKind::SubRequest {
            subscription_id: tb_domain::SubscriptionId::from(1),
            shop_id: tb_domain::ShopId::from(1),
            shop_name: "Bike Barn".to_string(),
        };
        let notif = store
            .notification_create(
                recipient,
                tb_domain::NotificationLifecycle::Persistent,
                kind.clone(),
                Some("Please approve".to_string()),
            )
            .await?;

        assert_eq!(notif.recipient, recipient);
        assert_eq!(
            notif.lifecycle,
            tb_domain::NotificationLifecycle::Persistent
        );
        assert_eq!(notif.kind, kind);
        assert_eq!(notif.message, Some("Please approve".to_string()));
        assert_eq!(notif.state, tb_domain::NotificationState::New);

        Ok(())
    })
    .await
}

/// `notification_read` on a persistent notification marks it `seen` and
/// returns the updated row: the row still exists in the database.
#[tokio::test]
#[ignore]
async fn notification_read_persistent_marks_seen() -> tb_domain::TbResult<()> {
    with_seam(|mut store| async move {
        let recipient = UserId::from(1);
        let notif = store
            .notification_create(
                recipient,
                tb_domain::NotificationLifecycle::Persistent,
                tb_domain::NotificationKind::SubResponse {
                    subscription_id: tb_domain::SubscriptionId::from(1),
                    shop_id: tb_domain::ShopId::from(1),
                    shop_name: "Test Shop".to_string(),
                },
                Some("Welcome!".to_string()),
            )
            .await?;

        let read = store.notification_read(notif.id, recipient).await?;
        let read = read.expect("notification should be found for recipient");
        assert_eq!(read.id, notif.id);
        assert_eq!(read.state, tb_domain::NotificationState::Seen);
        assert_eq!(read.lifecycle, tb_domain::NotificationLifecycle::Persistent);

        // The row still exists (persistent stays in history).
        let all = store.notification_all_for_user(recipient).await?;
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].id, notif.id);
        assert_eq!(all[0].state, tb_domain::NotificationState::Seen);

        Ok(())
    })
    .await
}

/// `notification_read` on a transient notification deletes the row and
/// returns the notification as it was before deletion.
#[tokio::test]
#[ignore]
async fn notification_read_transient_deletes_row() -> tb_domain::TbResult<()> {
    with_seam(|mut store| async move {
        let recipient = UserId::from(1);
        let notif = store
            .notification_create(
                recipient,
                tb_domain::NotificationLifecycle::Transient,
                tb_domain::NotificationKind::PartRegistered {
                    part_id: PartId::from(1),
                    shop_id: tb_domain::ShopId::from(1),
                    shop_name: "Test Shop".to_string(),
                    part_name: "Test Part".to_string(),
                },
                None,
            )
            .await?;

        let read = store.notification_read(notif.id, recipient).await?;
        let read = read.expect("notification should be found for recipient");
        assert_eq!(read.id, notif.id);
        assert_eq!(read.lifecycle, tb_domain::NotificationLifecycle::Transient);

        // The row is gone (transient is deleted on read).
        let all = store.notification_all_for_user(recipient).await?;
        assert!(all.is_empty(), "transient notification should be deleted");

        Ok(())
    })
    .await
}

/// `notification_read_all` applies the lifecycle to all of the user's
/// notifications: persistent ones are marked seen, transient ones are deleted.
#[tokio::test]
#[ignore]
async fn notification_read_all_mixed_lifecycles() -> tb_domain::TbResult<()> {
    with_seam(|mut store| async move {
        let recipient = UserId::from(1);

        // Create one persistent and one transient notification.
        let persistent = store
            .notification_create(
                recipient,
                tb_domain::NotificationLifecycle::Persistent,
                tb_domain::NotificationKind::SubRequest {
                    subscription_id: tb_domain::SubscriptionId::from(1),
                    shop_id: tb_domain::ShopId::from(1),
                    shop_name: "Test Shop".to_string(),
                },
                None,
            )
            .await?;
        let transient = store
            .notification_create(
                recipient,
                tb_domain::NotificationLifecycle::Transient,
                tb_domain::NotificationKind::PartRegistered {
                    part_id: PartId::from(1),
                    shop_id: tb_domain::ShopId::from(1),
                    shop_name: "Test Shop".to_string(),
                    part_name: "Test Part".to_string(),
                },
                None,
            )
            .await?;

        let read_all = store.notification_read_all(recipient).await?;
        assert_eq!(read_all.len(), 2);

        // The persistent one is now seen.
        let p = read_all
            .iter()
            .find(|n| n.id == persistent.id)
            .expect("persistent notification in read_all");
        assert_eq!(p.state, tb_domain::NotificationState::Seen);

        // The transient one is returned (before deletion).
        let t = read_all
            .iter()
            .find(|n| n.id == transient.id)
            .expect("transient notification in read_all");
        assert_eq!(t.lifecycle, tb_domain::NotificationLifecycle::Transient);

        // After read_all: persistent stays (seen), transient is gone.
        let remaining = store.notification_all_for_user(recipient).await?;
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, persistent.id);
        assert_eq!(remaining[0].state, tb_domain::NotificationState::Seen);

        Ok(())
    })
    .await
}

/// `notification_all_for_user` returns all of the user's notifications
/// without applying any lifecycle (pure read for hydration).
#[tokio::test]
#[ignore]
async fn notification_all_for_user_is_pure_read() -> tb_domain::TbResult<()> {
    with_seam(|mut store| async move {
        let recipient = UserId::from(1);

        let n1 = store
            .notification_create(
                recipient,
                tb_domain::NotificationLifecycle::Persistent,
                tb_domain::NotificationKind::SubRequest {
                    subscription_id: tb_domain::SubscriptionId::from(1),
                    shop_id: tb_domain::ShopId::from(1),
                    shop_name: "Test Shop".to_string(),
                },
                None,
            )
            .await?;
        let n2 = store
            .notification_create(
                recipient,
                tb_domain::NotificationLifecycle::Transient,
                tb_domain::NotificationKind::PartRegistered {
                    part_id: PartId::from(1),
                    shop_id: tb_domain::ShopId::from(1),
                    shop_name: "Test Shop".to_string(),
                    part_name: "Test Part".to_string(),
                },
                None,
            )
            .await?;

        let all = store.notification_all_for_user(recipient).await?;
        assert_eq!(all.len(), 2);
        assert!(all.iter().any(|n| n.id == n1.id));
        assert!(all.iter().any(|n| n.id == n2.id));

        // Both are still `new` (no lifecycle applied).
        assert!(
            all.iter()
                .all(|n| n.state == tb_domain::NotificationState::New)
        );

        // The rows are still in the database.
        let all_again = store.notification_all_for_user(recipient).await?;
        assert_eq!(all_again.len(), 2);

        Ok(())
    })
    .await
}

/// `notification_read` on a non-existent id returns `Ok(None)`.
#[tokio::test]
#[ignore]
async fn notification_read_not_found() -> tb_domain::TbResult<()> {
    with_seam(|mut store| async move {
        let recipient = UserId::from(1);
        let nonexistent = tb_domain::NotificationId::from(uuid::Uuid::now_v7());
        let result = store.notification_read(nonexistent, recipient).await?;
        assert!(
            result.is_none(),
            "expected None for non-existent notification, got {:?}",
            result
        );
        Ok(())
    })
    .await
}

/// `notification_delete` removes the row for its recipient and returns
/// `Some(id)`.
#[tokio::test]
#[ignore]
async fn notification_delete_removes_row() -> tb_domain::TbResult<()> {
    with_seam(|mut store| async move {
        let recipient = UserId::from(1);
        let notif = store
            .notification_create(
                recipient,
                tb_domain::NotificationLifecycle::Persistent,
                tb_domain::NotificationKind::SubRequest {
                    subscription_id: tb_domain::SubscriptionId::from(1),
                    shop_id: tb_domain::ShopId::from(1),
                    shop_name: "Test Shop".to_string(),
                },
                None,
            )
            .await?;

        let deleted = store.notification_delete(notif.id, recipient).await?;
        assert_eq!(deleted, Some(notif.id));

        // The row is gone.
        let all = store.notification_all_for_user(recipient).await?;
        assert!(all.is_empty(), "deleted notification should be gone");

        Ok(())
    })
    .await
}

/// `notification_delete` is recipient-guarded: a non-recipient deletes nothing
/// and gets `None` (no existence leak); the row stays for its owner.
#[tokio::test]
#[ignore]
async fn notification_delete_non_recipient_returns_none() -> tb_domain::TbResult<()> {
    with_seam(|mut store| async move {
        let owner = UserId::from(1);
        let other = UserId::from(2);
        let notif = store
            .notification_create(
                owner,
                tb_domain::NotificationLifecycle::Persistent,
                tb_domain::NotificationKind::SubRequest {
                    subscription_id: tb_domain::SubscriptionId::from(1),
                    shop_id: tb_domain::ShopId::from(1),
                    shop_name: "Test Shop".to_string(),
                },
                None,
            )
            .await?;

        let deleted = store.notification_delete(notif.id, other).await?;
        assert!(
            deleted.is_none(),
            "a non-recipient should not delete the notification"
        );

        // The row is still there for the owner.
        let all = store.notification_all_for_user(owner).await?;
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].id, notif.id);

        Ok(())
    })
    .await
}

// ---------------------------------------------------------------------------
// icu_events: the durable backfill cursor
// ---------------------------------------------------------------------------

/// The `icu_events` `oldest` column roundtrips: a `SYNC` row created with an
/// `oldest` bound reads back with the same bound (and `event_time` as the
/// `newest` cursor).
#[tokio::test]
#[ignore]
async fn icu_event_sync_oldest_roundtrips() -> tb_domain::TbResult<()> {
    with_seam(|mut store| async move {
        let icu_id = IcuId::from("seam-athlete");
        let event = IcuEvent::new_sync(icu_id.clone(), 1_700_000_000);
        <SqlxConn as Store<IcuSpec>>::event_create(&mut store, event).await?;

        let stored = <SqlxConn as Store<IcuSpec>>::event_get_next(&mut store, icu_id)
            .await?
            .expect("the SYNC row is queued");
        assert_eq!(stored.object_type, IcuObjectType::Sync);
        assert_eq!(
            stored.oldest,
            Some(1_700_000_000),
            "the oldest bound roundtrips"
        );
        assert_eq!(stored.event_time, 0, "the newest sentinel is 0");
        assert_eq!(stored.activity_id, "sync", "the activity_id sentinel");

        Ok(())
    })
    .await
}

/// An `ACTIVITY` row has no `oldest` bound (`NULL`): the column is `None` on
/// the read-back.
#[tokio::test]
#[ignore]
async fn icu_event_activity_has_no_oldest() -> tb_domain::TbResult<()> {
    with_seam(|mut store| async move {
        let icu_id = IcuId::from("seam-athlete");
        let event = IcuEvent::new(icu_id.clone(), "act-1", 1_700_000_000, "ACTIVITY_UPLOADED");
        <SqlxConn as Store<IcuSpec>>::event_create(&mut store, event).await?;

        let stored = <SqlxConn as Store<IcuSpec>>::event_get_next(&mut store, icu_id)
            .await?
            .expect("the ACTIVITY row is queued");
        assert_eq!(stored.object_type, IcuObjectType::Activity);
        assert_eq!(stored.oldest, None, "an ACTIVITY row has no oldest bound");

        Ok(())
    })
    .await
}

/// The REPLACE enqueue: `icu_events_delete_sync_for_user` drops the user's
/// `SYNC` row (and only the `SYNC` row), so a re-enqueue leaves at most one
/// `SYNC` per user.
#[tokio::test]
#[ignore]
async fn icu_event_sync_replace_keeps_one() -> tb_domain::TbResult<()> {
    with_seam(|mut store| async move {
        let icu_id = IcuId::from("seam-athlete");
        // An `ACTIVITY` row and a `SYNC` row for the user.
        <SqlxConn as Store<IcuSpec>>::event_create(
            &mut store,
            IcuEvent::new(icu_id.clone(), "act-1", 1_700_000_000, "ACTIVITY_UPLOADED"),
        )
        .await?;
        <SqlxConn as Store<IcuSpec>>::event_create(
            &mut store,
            IcuEvent::new_sync(icu_id.clone(), 0),
        )
        .await?;

        // The REPLACE drops only the `SYNC` row.
        let deleted = <SqlxConn as Store<IcuSpec>>::event_delete_sync(&mut store, &icu_id).await?;
        assert_eq!(deleted, 1, "the SYNC row is dropped");

        // The `ACTIVITY` row survives; re-enqueue the `SYNC`.
        <SqlxConn as Store<IcuSpec>>::event_create(
            &mut store,
            IcuEvent::new_sync(icu_id.clone(), 1_700_000_000),
        )
        .await?;

        let count = <SqlxConn as Store<IcuSpec>>::user_event_count(&mut store, &icu_id).await?;
        assert_eq!(count, 2, "the ACTIVITY row plus one SYNC row");
        // Exactly one `SYNC` row remains (the re-enqueued one). The `SYNC`
        // row's cursor is `0` (the sentinel), so it is the oldest queued row.
        let next = <SqlxConn as Store<IcuSpec>>::event_get_next(&mut store, icu_id).await?;
        assert!(
            next.is_some() && next.as_ref().unwrap().object_type == IcuObjectType::Sync,
            "the re-enqueued SYNC row is queued"
        );

        Ok(())
    })
    .await
}

/// The cursor advance: `icu_event_set_time` moves the `SYNC` row's
/// `event_time` (the `newest` cursor) to the advanced value.
#[tokio::test]
#[ignore]
async fn icu_event_set_time_advances_cursor() -> tb_domain::TbResult<()> {
    with_seam(|mut store| async move {
        let icu_id = IcuId::from("seam-athlete");
        let event = IcuEvent::new_sync(icu_id.clone(), 0);
        <SqlxConn as Store<IcuSpec>>::event_create(&mut store, event).await?;

        // Advance the cursor (the `newest` bound) to a stored value.
        let row = <SqlxConn as Store<IcuSpec>>::event_get_next(&mut store, icu_id.clone())
            .await?
            .expect("the SYNC row is queued");
        <SqlxConn as Store<IcuSpec>>::event_set_time(&mut store, row.id, 1_690_000_000).await?;

        let stored = <SqlxConn as Store<IcuSpec>>::event_get_next(&mut store, icu_id)
            .await?
            .expect("the SYNC row is still queued");
        assert_eq!(
            stored.event_time, 1_690_000_000,
            "the cursor advanced to the stored value"
        );
        assert_eq!(stored.oldest, Some(0), "the oldest bound is unchanged");

        Ok(())
    })
    .await
}

/// The dedup read (spec #996): `icu_event_get_later` returns exactly the
/// queued rows for the given `(activity_id, icu_athlete_id)` in `event_time`
/// ASC order — another activity's rows and the `SYNC` sentinel row are
/// excluded (the guard: no cross-collapsing).
#[tokio::test]
#[ignore]
async fn icu_event_get_later_groups_by_activity() -> tb_domain::TbResult<()> {
    with_seam(|mut store| async move {
        let icu_id = IcuId::from("seam-athlete");
        // Two rows for `act-1` (out of order, to check the ASC sort), one
        // for `act-2`, and the `SYNC` sentinel row.
        <SqlxConn as Store<IcuSpec>>::event_create(
            &mut store,
            IcuEvent::new(icu_id.clone(), "act-1", 1_700_000_001, "ACTIVITY_UPDATED"),
        )
        .await?;
        <SqlxConn as Store<IcuSpec>>::event_create(
            &mut store,
            IcuEvent::new(icu_id.clone(), "act-1", 1_700_000_000, "ACTIVITY_UPLOADED"),
        )
        .await?;
        <SqlxConn as Store<IcuSpec>>::event_create(
            &mut store,
            IcuEvent::new(icu_id.clone(), "act-2", 1_600_000_000, "ACTIVITY_UPLOADED"),
        )
        .await?;
        <SqlxConn as Store<IcuSpec>>::event_create(
            &mut store,
            IcuEvent::new_sync(icu_id.clone(), 0),
        )
        .await?;

        let later =
            <SqlxConn as Store<IcuSpec>>::event_get_later(&mut store, "act-1".into(), icu_id)
                .await?;
        assert_eq!(
            later.len(),
            2,
            "only act-1's rows (the other activity and the SYNC sentinel are excluded)"
        );
        assert_eq!(later[0].event_time, 1_700_000_000, "event_time ASC");
        assert_eq!(later[1].event_time, 1_700_000_001, "event_time ASC");
        assert!(
            later.iter().all(|e| e.activity_id == "act-1"),
            "every row is the requested activity"
        );

        Ok(())
    })
    .await
}

/// The dedup drop (spec #996): `icu_events_delete_batch` deletes exactly the
/// named rows — the other activity's row survives.
#[tokio::test]
#[ignore]
async fn icu_events_delete_batch_deletes_named_rows() -> tb_domain::TbResult<()> {
    with_seam(|mut store| async move {
        let icu_id = IcuId::from("seam-athlete");
        <SqlxConn as Store<IcuSpec>>::event_create(
            &mut store,
            IcuEvent::new(icu_id.clone(), "act-1", 1_700_000_000, "ACTIVITY_UPLOADED"),
        )
        .await?;
        <SqlxConn as Store<IcuSpec>>::event_create(
            &mut store,
            IcuEvent::new(icu_id.clone(), "act-2", 1_700_000_001, "ACTIVITY_UPLOADED"),
        )
        .await?;

        let drop = <SqlxConn as Store<IcuSpec>>::event_get_later(
            &mut store,
            "act-1".into(),
            icu_id.clone(),
        )
        .await?;
        let keep = <SqlxConn as Store<IcuSpec>>::event_get_later(
            &mut store,
            "act-2".into(),
            icu_id.clone(),
        )
        .await?;
        <SqlxConn as Store<IcuSpec>>::event_delete_batch(&mut store, vec![drop[0].id]).await?;

        let count = <SqlxConn as Store<IcuSpec>>::user_event_count(&mut store, &icu_id).await?;
        assert_eq!(count, 1, "only the named row is deleted");
        let remaining =
            <SqlxConn as Store<IcuSpec>>::event_get_later(&mut store, "act-2".into(), icu_id)
                .await?;
        assert_eq!(remaining.len(), 1);
        assert_eq!(
            remaining[0].id, keep[0].id,
            "the other activity's row survives"
        );

        Ok(())
    })
    .await
}

// ---------------------------------------------------------------------------
// ServicePlan: store-path rules
// ---------------------------------------------------------------------------

/// A plan's snooze map round-trips through the `snoozes` jsonb column: a plan
/// created with an empty map picks up its accumulated fractions on update and
/// reads them back unchanged.
#[tokio::test]
#[ignore]
async fn serviceplan_snoozes_roundtrip() -> tb_domain::TbResult<()> {
    with_seam(|mut store| async move {
        let part = PartId::from(1);
        let mut plan = ServicePlan {
            id: ServicePlanId::from(
                Uuid::from_str("1b9d6bcd-bbfd-4b2d-9b5d-ab8dfbbd4bed").unwrap(),
            ),
            part: Some(part),
            what: PartTypeId::from(2),
            position: None,
            name: "Snooze Plan".to_string(),
            days: Some(30),
            hours: None,
            km: None,
            climb: None,
            descend: None,
            rides: None,
            uid: None,
            energy: None,
            snoozes: HashMap::new(),
        };
        let created = store.serviceplan_create(plan.clone()).await?;
        assert!(created.snoozes.is_empty());
        plan.snoozes.insert(part, 1.5);
        let updated = store.serviceplan_update(plan).await?;
        let read = store.serviceplan_get(updated.id).await?;
        assert_eq!(
            read.snoozes.get(&part),
            Some(&1.5),
            "the accumulated fraction survives the roundtrip"
        );
        Ok(())
    })
    .await
}

/// `plans_snoozing` returns exactly the plans whose `snoozes` jsonb carries the
/// part's key: the jsonb key-existence query, which only the database adapter
/// can exercise.
#[tokio::test]
#[ignore]
async fn serviceplan_plans_snoozing_matches_part_key() -> tb_domain::TbResult<()> {
    with_seam(|mut store| async move {
        let part_a = PartId::from(1);
        let part_b = PartId::from(2);

        let mut plan_a = ServicePlan {
            id: ServicePlanId::from(
                Uuid::from_str("1b9d6bcd-bbfd-4b2d-9b5d-ab8dfbbd4c01").unwrap(),
            ),
            part: None,
            what: PartTypeId::from(2),
            position: None,
            name: "Snoozed A".to_string(),
            days: Some(30),
            hours: None,
            km: None,
            climb: None,
            descend: None,
            rides: None,
            uid: None,
            energy: None,
            snoozes: HashMap::new(),
        };
        plan_a.snoozes.insert(part_a, 1.5);

        let mut plan_b = ServicePlan {
            id: ServicePlanId::from(
                Uuid::from_str("1b9d6bcd-bbfd-4b2d-9b5d-ab8dfbbd4c02").unwrap(),
            ),
            part: None,
            what: PartTypeId::from(2),
            position: None,
            name: "Snoozed B".to_string(),
            days: Some(30),
            hours: None,
            km: None,
            climb: None,
            descend: None,
            rides: None,
            uid: None,
            energy: None,
            snoozes: HashMap::new(),
        };
        plan_b.snoozes.insert(part_b, 0.25);

        let a = store.serviceplan_create(plan_a).await?;
        let b = store.serviceplan_create(plan_b).await?;

        let snoozing_a = store.plans_snoozing(part_a).await?;
        assert_eq!(
            snoozing_a.len(),
            1,
            "only the plan carrying part_a's key matches"
        );
        assert_eq!(snoozing_a[0].id, a.id);

        let snoozing_b = store.plans_snoozing(part_b).await?;
        assert_eq!(
            snoozing_b.len(),
            1,
            "only the plan carrying part_b's key matches"
        );
        assert_eq!(snoozing_b[0].id, b.id);
        Ok(())
    })
    .await
}
