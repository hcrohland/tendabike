//! Rebuilds `backend/sqlx/src/prepopulated_data.rs` from the canonical
//! workshop store.
//!
//! The fixture builder is re-based on a scratch Postgres DB:
//! the canonical workshop's domain-operation sequence runs against a
//! `PostgresStore` (a `SqlxConn` over the scratch database), the rows are
//! read back into `StoreSnapshot`, and serialized. Codegen requires a
//! scratch Postgres DB (set `SCRATCH_DATABASE_URL`), consistent with the
//! `#[ignore]`d sqlx suites.
//!
//! Run: `cargo run -p tb_sqlx --bin build-snapshot`

use sqlx::migrate::MigrateDatabase;
use std::time::Duration;

use std::collections::HashMap;

use tb_domain::{
    ActTypeId, Activity, ActivityId, ActivityStore, AttachmentStore, MAX_TIME, OnboardingStatus,
    Part, PartId, PartStore, PartTypeId, Position, Service, ServiceId, ServicePlan, ServicePlanId,
    ServicePlanStore, ServiceStore, Session, Usage, UsageId, UsageStore, UserId, UserStore,
    attach_assembly,
};
use tb_sqlx::{DbPool, StoreSnapshot};
use time::OffsetDateTime;
use uuid::Uuid;

/// The scratch database url from the environment (the codegen requires a
/// scratch Postgres DB, consistent with the `#[ignore]`d sqlx suites).
fn scratch_url() -> String {
    let _ = dotenvy::dotenv();
    std::env::var("SCRATCH_DATABASE_URL").expect(
        "SCRATCH_DATABASE_URL is not set — the codegen requires a scratch \
         Postgres DB; set it to a disposable database URL and re-run",
    )
}

/// Bound one scratch-database step so a blackholed endpoint fails in
/// seconds instead of hanging the run.
async fn bounded<T>(
    fut: impl std::future::Future<Output = Result<T, sqlx::Error>>,
) -> anyhow::Result<T> {
    match tokio::time::timeout(Duration::from_secs(10), fut).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(err)) => Err(anyhow::anyhow!("{err}")),
        Err(_) => Err(anyhow::anyhow!("timed out after 10s")),
    }
}

/// The fixed attach time for the fixture (the same value the in-memory
/// builder used).
const ATTACH_TIME: OffsetDateTime = time::macros::datetime!(2023-01-01 00:00 UTC);

/// A sample purchase date (the same value the in-memory builder used).
fn sample_purchase_date() -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(1700000000).unwrap()
}

/// A test session with a fixed identity (the fixture's one user).
struct TestSession;

impl Session for TestSession {
    fn user_id(&self) -> UserId {
        UserId::from(1)
    }
    fn shop(&self) -> Option<tb_domain::ShopId> {
        None
    }
    fn is_admin(&self) -> bool {
        false
    }
}

/// Create a part like the in-memory builder did.
async fn mk_part(
    session: &dyn Session,
    name: &str,
    vendor: &str,
    model: &str,
    typ: PartTypeId,
    store: &mut tb_sqlx::SqlxConn<'_>,
) -> tb_domain::TbResult<Part> {
    Part::create(
        name.into(),
        vendor.into(),
        model.into(),
        typ,
        None,
        sample_purchase_date(),
        session,
        store,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
fn mk_activity(
    id: ActivityId,
    name: &str,
    start: OffsetDateTime,
    duration: i32,
    time: Option<i32>,
    distance: Option<i32>,
    climb: Option<i32>,
    gear: PartId,
) -> Activity {
    Activity {
        id,
        user_id: UserId::from(1),
        what: ActTypeId::from(1),
        name: name.into(),
        start,
        duration,
        time,
        distance,
        climb,
        descend: None,
        energy: Some(500),
        gear: Some(gear),
        device_name: None,
        external_id: None,
    }
}

/// Run the canonical workshop's domain-operation sequence against a
/// `PostgresStore` (a `SqlxConn` over the scratch database) and read the
/// rows back into a `StoreSnapshot`.
async fn build_workshop_snapshot(pool: &DbPool) -> tb_domain::TbResult<StoreSnapshot> {
    let mut store = pool.begin().await?;
    let s = TestSession;

    // Create user 1 (the customer who owns all workshop parts).
    store.user_create("Tenda", "Bike", &None).await?;

    // Demote the fixture user from admin: `user_create` gives the first user
    // of an empty database the admin seat (spec #905), but the fixture user
    // is a plain rider — the first-user-is-admin behavior keeps its dedicated
    // empty-table seam test (`first_user_in_empty_table_is_admin`). A targeted
    // update, not a domain op: there is no demote operation (out of scope),
    // and this is test tooling, not a domain rule.
    sqlx::query("UPDATE users SET is_admin = false WHERE id = 1")
        .execute(&mut **store)
        .await
        .map_err(|err| tb_domain::Error::DatabaseFailure(err.into()))?;

    // Complete the fixture user's onboarding through the existing
    // onboarding-status update (status: completed): the fixture is a
    // post-onboarding workshop, and the pending-to-completed transition keeps
    // its dedicated seam coverage (the onboarding tests mint their own fresh
    // user).
    UserStore::update_onboarding_status(&mut store, &UserId::from(1), OnboardingStatus::Completed)
        .await?;

    // ─── Bike A: Main Bike ────────────────────────────────────────────
    let bike_a = Part::create(
        "Main Bike".into(),
        "TendaBike".into(),
        "Standard Frame".into(),
        part_type::BIKE,
        None,
        sample_purchase_date() - time::Duration::days(365),
        &s,
        &mut store,
    )
    .await?;

    let fw_a = mk_part(
        &s,
        "Front Wheel A",
        "Zipp",
        "404 Firecrest",
        part_type::FRONT_WHEEL,
        &mut store,
    )
    .await?;
    let rw_a = mk_part(
        &s,
        "Rear Wheel A",
        "DT Swiss",
        "XR 1501",
        part_type::REAR_WHEEL,
        &mut store,
    )
    .await?;
    let ch_a = mk_part(
        &s,
        "Chain A",
        "Shimano",
        "CN-M510",
        part_type::CHAIN,
        &mut store,
    )
    .await?;
    let t_a1 = mk_part(
        &s,
        "Tire Front A",
        "Continental",
        "GP5000",
        part_type::TIRE,
        &mut store,
    )
    .await?;
    let t_a2 = mk_part(
        &s,
        "Tire Rear A",
        "Continental",
        "GP5000 ST",
        part_type::TIRE,
        &mut store,
    )
    .await?;

    attach_assembly(
        &s,
        fw_a.id,
        ATTACH_TIME,
        bike_a.id,
        part_type::BIKE,
        None,
        false,
        &mut store,
    )
    .await?;
    attach_assembly(
        &s,
        rw_a.id,
        ATTACH_TIME,
        bike_a.id,
        part_type::BIKE,
        None,
        false,
        &mut store,
    )
    .await?;
    attach_assembly(
        &s,
        ch_a.id,
        ATTACH_TIME,
        bike_a.id,
        part_type::BIKE,
        None,
        false,
        &mut store,
    )
    .await?;
    attach_assembly(
        &s,
        t_a1.id,
        ATTACH_TIME,
        bike_a.id,
        part_type::FRONT_WHEEL,
        None,
        false,
        &mut store,
    )
    .await?;
    attach_assembly(
        &s,
        t_a2.id,
        ATTACH_TIME,
        bike_a.id,
        part_type::REAR_WHEEL,
        None,
        false,
        &mut store,
    )
    .await?;

    // ─── Bike B: Road Bike ────────────────────────────────────────────
    let bike_b = Part::create(
        "Road Bike".into(),
        "Trek".into(),
        "Domane".into(),
        part_type::BIKE,
        None,
        sample_purchase_date() - time::Duration::days(365),
        &s,
        &mut store,
    )
    .await?;

    let fw_b = mk_part(
        &s,
        "Front Wheel B",
        "Mavic",
        "Carbon WS",
        part_type::FRONT_WHEEL,
        &mut store,
    )
    .await?;
    let rw_b = mk_part(
        &s,
        "Rear Wheel B",
        "Mavic",
        "Carbon WS",
        part_type::REAR_WHEEL,
        &mut store,
    )
    .await?;
    let ch_b = mk_part(
        &s,
        "Chain B",
        "SRAM",
        "PC-XX1",
        part_type::CHAIN,
        &mut store,
    )
    .await?;
    let t_b1 = mk_part(
        &s,
        "Tire Front B",
        "Schwalbe",
        "One",
        part_type::TIRE,
        &mut store,
    )
    .await?;
    let t_b2 = mk_part(
        &s,
        "Tire Rear B",
        "Schwalbe",
        "One Plus",
        part_type::TIRE,
        &mut store,
    )
    .await?;

    attach_assembly(
        &s,
        fw_b.id,
        ATTACH_TIME,
        bike_b.id,
        part_type::BIKE,
        None,
        false,
        &mut store,
    )
    .await?;
    attach_assembly(
        &s,
        rw_b.id,
        ATTACH_TIME,
        bike_b.id,
        part_type::BIKE,
        None,
        false,
        &mut store,
    )
    .await?;
    attach_assembly(
        &s,
        ch_b.id,
        ATTACH_TIME,
        bike_b.id,
        part_type::BIKE,
        None,
        false,
        &mut store,
    )
    .await?;
    attach_assembly(
        &s,
        t_b1.id,
        ATTACH_TIME,
        bike_b.id,
        part_type::FRONT_WHEEL,
        None,
        false,
        &mut store,
    )
    .await?;
    attach_assembly(
        &s,
        t_b2.id,
        ATTACH_TIME,
        bike_b.id,
        part_type::REAR_WHEEL,
        None,
        false,
        &mut store,
    )
    .await?;

    // ─── Spares (loose; the spare wheel is not mounted, just carries its tire) ───
    let _sc1 = mk_part(
        &s,
        "Spare Chain 1",
        "Shimano",
        "HG-54",
        part_type::CHAIN,
        &mut store,
    )
    .await?;
    let _sc2 = mk_part(
        &s,
        "Spare Chain 2",
        "SRAM",
        "PC-1031",
        part_type::CHAIN,
        &mut store,
    )
    .await?;
    let _st = mk_part(
        &s,
        "Spare Tire",
        "Continental",
        "Supersonic",
        part_type::TIRE,
        &mut store,
    )
    .await?;

    let sw = mk_part(
        &s,
        "Spare Wheel",
        "HED",
        "Stinger 3",
        part_type::FRONT_WHEEL,
        &mut store,
    )
    .await?;
    let st2 = mk_part(
        &s,
        "Spare Wheel Tire",
        "Continental",
        "GP5000",
        part_type::TIRE,
        &mut store,
    )
    .await?;
    attach_assembly(
        &s,
        st2.id,
        ATTACH_TIME,
        sw.id,
        part_type::FRONT_WHEEL,
        None,
        false,
        &mut store,
    )
    .await?;

    // ─── Brakes and brake pads ────────────────────────────────────────
    // Bike A's front and rear brakes (positioned, attached to the bike), each
    // carrying a brake pad (attached to the brake, position inherited); Bike
    // B's front and rear brake pads attached directly to the bike with
    // explicit positions (no brake parts — the flat-row direct-mount case);
    // one spare brake and one spare brake pad, unattached. No type-table
    // change: the attach op's two-check validation (hook in the type's hooks;
    // gear type is the type's main or in its hooks) plus the flat-row storage
    // (ADR-0003) support pad-on-bike out of the box.
    let fa_brake_a = mk_part(
        &s,
        "Front Brake A",
        "Shimano",
        "BR-R580",
        part_type::BRAKE,
        &mut store,
    )
    .await?;
    let ra_brake_a = mk_part(
        &s,
        "Rear Brake A",
        "Shimano",
        "BR-R580",
        part_type::BRAKE,
        &mut store,
    )
    .await?;
    let fa_pad_a = mk_part(
        &s,
        "Front Brake Pad A",
        "Shimano",
        "J03C",
        part_type::BRAKE_PAD,
        &mut store,
    )
    .await?;
    let ra_pad_a = mk_part(
        &s,
        "Rear Brake Pad A",
        "Shimano",
        "J03C",
        part_type::BRAKE_PAD,
        &mut store,
    )
    .await?;
    let fa_pad_b = mk_part(
        &s,
        "Front Brake Pad B",
        "SRAM",
        "Centerline",
        part_type::BRAKE_PAD,
        &mut store,
    )
    .await?;
    let ra_pad_b = mk_part(
        &s,
        "Rear Brake Pad B",
        "SRAM",
        "Centerline",
        part_type::BRAKE_PAD,
        &mut store,
    )
    .await?;
    let _spare_brake = mk_part(
        &s,
        "Spare Brake",
        "Magura",
        "HS33",
        part_type::BRAKE,
        &mut store,
    )
    .await?;
    let _spare_pad = mk_part(
        &s,
        "Spare Brake Pad",
        "Shimano",
        "J03C",
        part_type::BRAKE_PAD,
        &mut store,
    )
    .await?;

    // Bike A's brakes: positioned, attached to the bike.
    attach_assembly(
        &s,
        fa_brake_a.id,
        ATTACH_TIME,
        bike_a.id,
        part_type::BIKE,
        Some(Position::Front),
        false,
        &mut store,
    )
    .await?;
    attach_assembly(
        &s,
        ra_brake_a.id,
        ATTACH_TIME,
        bike_a.id,
        part_type::BIKE,
        Some(Position::Rear),
        false,
        &mut store,
    )
    .await?;
    // Bike A's pads: attached to the brake, position inherited from the brake.
    attach_assembly(
        &s,
        fa_pad_a.id,
        ATTACH_TIME,
        fa_brake_a.id,
        part_type::BRAKE,
        None,
        false,
        &mut store,
    )
    .await?;
    attach_assembly(
        &s,
        ra_pad_a.id,
        ATTACH_TIME,
        ra_brake_a.id,
        part_type::BRAKE,
        None,
        false,
        &mut store,
    )
    .await?;
    // Bike B's pads: attached directly to the bike with explicit positions
    // (no brake parts — the flat-row direct-mount case).
    attach_assembly(
        &s,
        fa_pad_b.id,
        ATTACH_TIME,
        bike_b.id,
        part_type::BRAKE,
        Some(Position::Front),
        false,
        &mut store,
    )
    .await?;
    attach_assembly(
        &s,
        ra_pad_b.id,
        ATTACH_TIME,
        bike_b.id,
        part_type::BRAKE,
        Some(Position::Rear),
        false,
        &mut store,
    )
    .await?;

    // ─── Activities on Bike A (for usage calculation) ─────────────────
    // The activity ids are `dev:`-prefixed: the prefix is opaque domain data
    // (see the `snapshot.rs` guard test for why it must not be `strava:`).
    let base = sample_purchase_date() - time::Duration::days(180);
    mk_activity(
        ActivityId::from("dev:1"),
        "Morning Ride",
        base,
        3600,
        Some(25),
        Some(50_000),
        Some(400),
        bike_a.id,
    )
    .upsert(&s, &mut store)
    .await?;
    mk_activity(
        ActivityId::from("dev:2"),
        "Hill Repeats",
        base + time::Duration::hours(2),
        1800,
        Some(5200),
        Some(40_000),
        Some(600),
        bike_a.id,
    )
    .upsert(&s, &mut store)
    .await?;
    mk_activity(
        ActivityId::from("dev:3"),
        "Recovery Spin",
        base + time::Duration::days(1),
        2400,
        Some(2800),
        Some(35_000),
        Some(100),
        bike_a.id,
    )
    .upsert(&s, &mut store)
    .await?;

    // Compute usage from activities — populates usages for Bike A + all attached subparts.
    Activity::rescan_all(&mut store).await?;

    // ─── Service plans ────────────────────────────────────────────────
    // Five plans spanning all due-ness severities, all with usage-based limit
    // keys (no day-based limits — a days limit's due value is wall-clock-
    // relative and would drift the severity distribution over time). The limit
    // values are chosen against the deterministic usage the rescan computes
    // (the fixture's activities and times are fixed): 125 km and 3 rides for
    // Bike A's attached parts. The severities (a client-side derivative) are:
    // the chain plan red (overdue), the front-tire plan yellow (warn), the
    // front-brake-pad plan green (ok), the generic chain plan green (ok), and
    // the rear-tire plan nominally overdue but snoozed into the yellow band.
    let chain_plan = store
        .serviceplan_create(ServicePlan {
            id: ServicePlanId::from(Uuid::now_v7()),
            part: Some(ch_a.id),
            what: part_type::CHAIN,
            hook: None,
            position: None,
            name: "Chain Replacement".into(),
            days: None,
            hours: None,
            km: Some(100),
            climb: None,
            descend: None,
            rides: None,
            uid: None,
            energy: None,
            snoozes: HashMap::new(),
        })
        .await?;
    let _front_tire_plan = store
        .serviceplan_create(ServicePlan {
            id: ServicePlanId::from(Uuid::now_v7()),
            part: Some(t_a1.id),
            what: part_type::TIRE,
            hook: None,
            position: None,
            name: "Front Tire".into(),
            days: None,
            hours: None,
            km: Some(130),
            climb: None,
            descend: None,
            rides: None,
            uid: None,
            energy: None,
            snoozes: HashMap::new(),
        })
        .await?;
    let _front_pad_plan = store
        .serviceplan_create(ServicePlan {
            id: ServicePlanId::from(Uuid::now_v7()),
            part: Some(fa_pad_a.id),
            what: part_type::BRAKE_PAD,
            hook: None,
            position: Some(Position::Front),
            name: "Front Brake Pads".into(),
            days: None,
            hours: None,
            km: Some(1000),
            climb: None,
            descend: None,
            rides: None,
            uid: None,
            energy: None,
            snoozes: HashMap::new(),
        })
        .await?;
    let _generic_chain_plan = store
        .serviceplan_create(ServicePlan {
            id: ServicePlanId::from(Uuid::now_v7()),
            part: None,
            what: part_type::CHAIN,
            hook: Some(part_type::BIKE),
            position: None,
            name: "Chain Check".into(),
            days: None,
            hours: None,
            km: None,
            climb: None,
            descend: None,
            rides: Some(10),
            uid: Some(UserId::from(1)),
            energy: None,
            snoozes: HashMap::new(),
        })
        .await?;
    // The rear-tire plan: nominally overdue (base limit 100 km < 125 km used)
    // but snoozed by 0.3, stretching the effective limit to 130 km and the
    // remaining due into the yellow band (5 km < 6.5 km = 5% of 130). The warn
    // band keeps the snooze action offered in the UI (re-snoozable) — the
    // snooze feature's core story.
    let _rear_tire_plan = store
        .serviceplan_create(ServicePlan {
            id: ServicePlanId::from(Uuid::now_v7()),
            part: Some(t_a2.id),
            what: part_type::TIRE,
            hook: None,
            position: None,
            name: "Rear Tire".into(),
            days: None,
            hours: None,
            km: Some(100),
            climb: None,
            descend: None,
            rides: None,
            uid: None,
            energy: None,
            snoozes: {
                let mut m = HashMap::new();
                m.insert(t_a2.id, 0.3);
                m
            },
        })
        .await?;

    // ─── Service logs ─────────────────────────────────────────────────
    // Two service logs on Bike A's chain, linked by a successor chain, both
    // dated before the fixture's activities — a load-bearing ordering: due-ness
    // counts usage since the latest service, so the logs must predate the
    // activities for the chain plan to stay overdue. Each log's usage is the
    // usage at its service time (zero: no activity precedes it).
    let service_time_new = base - time::Duration::days(30);
    let service_time_old = base - time::Duration::days(60);
    // The newer log first (to get its id for the successor link).
    let new_usage = Usage {
        id: UsageId::from(Uuid::now_v7()),
        ..Default::default()
    };
    UsageStore::usages_update(&mut store, std::slice::from_ref(&new_usage)).await?;
    let service_new = store
        .service_create(Service {
            id: ServiceId::from(Uuid::now_v7()),
            part_id: ch_a.id,
            time: service_time_new,
            redone: MAX_TIME,
            name: "Chain Service".into(),
            notes: "Replaced the chain".into(),
            usage: new_usage.id,
            successor: None,
            plans: vec![chain_plan.id],
        })
        .await?;
    let old_usage = Usage {
        id: UsageId::from(Uuid::now_v7()),
        ..Default::default()
    };
    UsageStore::usages_update(&mut store, std::slice::from_ref(&old_usage)).await?;
    let _service_old = store
        .service_create(Service {
            id: ServiceId::from(Uuid::now_v7()),
            part_id: ch_a.id,
            time: service_time_old,
            redone: MAX_TIME,
            name: "Chain Service".into(),
            notes: "Replaced the chain".into(),
            usage: old_usage.id,
            successor: Some(service_new.id),
            plans: vec![chain_plan.id],
        })
        .await?;

    // Read the rows back into a `StoreSnapshot`.
    let user = UserStore::user_get(&mut store, UserId::from(1)).await?;
    let users = vec![user];

    let parts = PartStore::part_get_all_for_userid(&mut store, &UserId::from(1)).await?;

    let mut attachments = vec![];
    for part in &parts {
        let part_atts = AttachmentStore::attachments_all_by_part(&mut store, part.id).await?;
        attachments.extend(part_atts);
    }

    // Read back the service plans (specific per part + generic per user) and
    // the service logs (per part).
    let mut plans = vec![];
    for part in &parts {
        plans.extend(ServicePlanStore::by_part(&mut store, part.id).await?);
    }
    plans.extend(ServicePlanStore::by_user(&mut store, UserId::from(1)).await?);

    let mut services = vec![];
    for part in &parts {
        services.extend(ServiceStore::services_by_part(&mut store, part.id).await?);
    }

    // Collect usage ids from parts, attachments, and services, then read each.
    let mut usage_ids: Vec<UsageId> = parts.iter().map(|p| p.usage).collect();
    for att in &attachments {
        usage_ids.push(att.usage);
    }
    for service in &services {
        usage_ids.push(service.usage);
    }
    usage_ids.sort();
    usage_ids.dedup();
    let mut usages = vec![];
    for uid in usage_ids {
        if let Some(usage) = UsageStore::usage_get(&mut store, uid).await? {
            usages.push(usage);
        }
    }

    let activities = ActivityStore::activity_get_really_all(&mut store).await?;

    // Commit the transaction.
    store.commit().await?;

    // Sort deterministically (the same ordering the in-memory builder used).
    let mut snap = StoreSnapshot {
        users,
        parts,
        attachments,
        usages,
        activities,
        plans,
        services,
    };
    snap.users.sort_by_key(|u| i32::from(u.id));
    snap.parts.sort_by_key(|p| p.id);
    snap.attachments.sort_by_key(|a| (a.part_id, a.attached));
    snap.usages.sort_by_key(|u| u.id);
    snap.activities.sort_by_key(|a| a.id.clone());
    snap.plans.sort_by_key(|p| Uuid::from(p.id));
    snap.services.sort_by_key(|s| Uuid::from(s.id));
    Ok(snap)
}

/// Part type id constants (the same values the in-memory builder used).
mod part_type {
    use tb_domain::PartTypeId;

    pub const BIKE: PartTypeId = PartTypeId::from_id(1);
    pub const FRONT_WHEEL: PartTypeId = PartTypeId::from_id(2);
    pub const TIRE: PartTypeId = PartTypeId::from_id(3);
    pub const CHAIN: PartTypeId = PartTypeId::from_id(4);
    pub const REAR_WHEEL: PartTypeId = PartTypeId::from_id(5);
    pub const BRAKE_PAD: PartTypeId = PartTypeId::from_id(6);
    pub const BRAKE: PartTypeId = PartTypeId::from_id(7);
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> anyhow::Result<()> {
    let url = scratch_url();

    // Create the scratch database (force-drop any leftover from a previous
    // run), then run migrations through the same `DbPool::new` the app uses.
    let exists = bounded(sqlx::Postgres::database_exists(&url)).await?;
    if exists {
        bounded(sqlx::Postgres::force_drop_database(&url)).await?;
    }
    bounded(sqlx::Postgres::create_database(&url)).await?;

    let pg_pool = sqlx::PgPool::connect(&url).await?;
    let pool = DbPool::new(pg_pool).await?;

    // Pin the identity sequences at 1 (a committed step before the workshop
    // build): the initial schema restarts `parts_id_seq` at 300 for real
    // (non-fixture) data, but the fixture's canonical sequence mints the
    // reserved ids 1–17 and new parts continue from 18. Restarting both
    // sequences at 1 aligns the generator with that design, so a rebuild
    // keeps the fixture's part/user ids and the diff shows only intentional
    // content changes (the fresh v7 UUIDs are the only churn — nothing
    // couples to fixture UUIDs).
    {
        let mut conn = pool.begin().await?;
        sqlx::query("ALTER SEQUENCE parts_id_seq RESTART WITH 1")
            .execute(&mut **conn)
            .await?;
        sqlx::query("ALTER SEQUENCE users_id_seq RESTART WITH 1")
            .execute(&mut **conn)
            .await?;
        conn.commit().await?;
    }

    let snap = build_workshop_snapshot(&pool).await?;

    println!(
        "Parts: {}, attachments: {}, usages: {}, activities: {}, plans: {}, services: {}",
        snap.parts.len(),
        snap.attachments.len(),
        snap.usages.len(),
        snap.activities.len(),
        snap.plans.len(),
        snap.services.len()
    );

    let json = serde_json::to_string_pretty(&snap)?;

    let content = format!(
        "//! Prepopulated store data for tests.\n\
         //! Generated by the `build-snapshot` bin.\n\
         //! Regenerate: cargo run -p tb_sqlx --bin build-snapshot\n\
         \n\
         /// Formatted JSON snapshot of the prepopulated store.\n\
         /// This is a pretty-printed JSON string that gets deserialized into `StoreSnapshot`.\n\
         pub const SNAPSHOT_JSON: &str = r#\"{}\"#;\n",
        json
    );

    // Write to this crate's `prepopulated_data.rs`.
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/prepopulated_data.rs");
    std::fs::write(path, &content)?;
    println!("Wrote {}", path);

    Ok(())
}
