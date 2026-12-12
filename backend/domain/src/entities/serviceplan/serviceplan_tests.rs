use std::collections::HashMap;

use super::*;
use crate::MAX_TIME;
use crate::test_support::{
    MockStore, fixtures, mock_session, mock_session_with_shop, part_type_ids, sole_live,
};

use fixtures::{sample_purchase_date, test_session, test_user};

fn sample_plan(part: Option<PartId>, name: &str, uid: Option<UserId>) -> ServicePlan {
    ServicePlan {
        id: ServicePlanId::new(),
        part,
        what: PartTypeId::from(1),
        position: None,
        name: name.to_string(),
        days: Some(30),
        hours: None,
        km: None,
        climb: None,
        descend: None,
        rides: None,
        uid,
        energy: None,
        snoozes: HashMap::new(),
    }
}

/// A canned `Part` row: the minimal shape the domain logic needs (id + owner).
fn part_row(id: PartId, owner: UserId) -> Part {
    Part {
        id,
        owner,
        what: PartTypeId::from(4),
        name: "Test Chain".to_string(),
        vendor: "Shimano".to_string(),
        model: "CN-M510".to_string(),
        purchase: sample_purchase_date(),
        last_used: sample_purchase_date(),
        disposed_at: None,
        usage: UsageId::new(),
        source: None,
        shop: None,
    }
}

/// A canned `Service` row: the minimal shape the domain logic needs.
fn service_row(id: ServiceId, part: PartId, plans: Vec<ServicePlanId>) -> Service {
    let t = time::macros::datetime!(2024-06-15 10:00 UTC);
    Service {
        id,
        part_id: part,
        time: t,
        redone: t,
        name: "Service".to_string(),
        notes: String::new(),
        usage: UsageId::new(),
        successor: None,
        plans,
    }
}

/// A canned `Shop` row: the minimal shape the domain logic needs (id + owner).
fn shop_row(id: ShopId, owner: UserId) -> Shop {
    Shop {
        id,
        owner,
        name: "Shop 99".to_string(),
        description: None,
        auto_approve: true,
        created_at: sample_purchase_date(),
    }
}

// === Suite 6: ServicePlan — CRUD ===

/// SP-01: ServicePlan create with specific part
#[tokio::test]
async fn service_plan_create_specific_part() -> TbResult<()> {
    let mut store = MockStore::new();
    let part = PartId::from(1);

    let plan = ServicePlan {
        id: ServicePlanId::new(),
        part: Some(part),
        what: PartTypeId::from(2),
        position: None,
        name: "Service Plan".to_string(),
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
    store.expect_serviceplan_create().returning(Ok);

    let created = ServicePlan::create(plan, &test_session(), &mut store).await?;

    assert_eq!(created.part, Some(part));
    assert_eq!(created.uid, None);
    // create() does NOT auto-set what; it's stored as-is
    assert_eq!(created.what, PartTypeId::from(2));
    Ok(())
}

/// SP-02: ServicePlan create generic plan (no specific part)
#[tokio::test]
async fn service_plan_create_generic_plan() -> TbResult<()> {
    let mut store = MockStore::new();

    let plan = ServicePlan {
        id: ServicePlanId::new(),
        part: None,
        what: PartTypeId::from(3),
        position: None,
        name: "Generic Plan".to_string(),
        days: Some(60),
        hours: None,
        km: None,
        climb: None,
        descend: None,
        rides: None,
        uid: None,
        energy: None,
        snoozes: HashMap::new(),
    };
    store.expect_serviceplan_create().returning(Ok);

    let created = ServicePlan::create(plan, &test_session(), &mut store).await?;

    assert_eq!(created.part, None);
    assert_eq!(created.uid, Some(test_user()));
    Ok(())
}

/// SP-03: ServicePlan create stores what as-provided (not auto-set from part type)
#[tokio::test]
async fn service_plan_create_sets_what_to_part_type() -> TbResult<()> {
    let mut store = MockStore::new();
    let part = PartId::from(1);

    // create() does NOT auto-set what from part type; it stores as-is
    let plan = ServicePlan {
        id: ServicePlanId::new(),
        part: Some(part),
        what: PartTypeId::from(99),
        position: None,
        name: "Wrong What".to_string(),
        days: Some(10),
        hours: None,
        km: None,
        climb: None,
        descend: None,
        rides: None,
        uid: None,
        energy: None,
        snoozes: HashMap::new(),
    };
    store.expect_serviceplan_create().returning(Ok);

    let created = ServicePlan::create(plan, &test_session(), &mut store).await?;

    assert_eq!(created.what, PartTypeId::from(99));
    Ok(())
}

/// SP-08: ServicePlan update preserves immutable fields
#[tokio::test]
async fn service_plan_update_preserves_immutable_fields() -> TbResult<()> {
    let id = ServicePlanId::new();
    let stored = ServicePlan {
        id,
        part: None,
        what: PartTypeId::from(5),
        position: None,
        name: "Original".to_string(),
        days: Some(30),
        hours: None,
        km: None,
        climb: None,
        descend: None,
        rides: None,
        uid: Some(test_user()),
        energy: None,
        snoozes: HashMap::new(),
    };

    let mut store = MockStore::new();
    store
        .expect_serviceplan_get()
        .returning(move |_| Ok(stored.clone()));
    store.expect_serviceplan_update().returning(Ok);

    // Update only name; the immutable fields come back from the stored plan.
    let update = ServicePlan {
        id,
        part: None,
        what: PartTypeId::from(99),
        position: None,
        name: "Updated".to_string(),
        days: Some(60),
        hours: None,
        km: None,
        climb: None,
        descend: None,
        rides: None,
        uid: Some(UserId::from(99)),
        energy: None,
        snoozes: HashMap::new(),
    };
    let result = update.update(&test_session(), &mut store).await?;

    assert_eq!(result.name, "Updated");
    assert_eq!(result.part, None);
    assert_eq!(result.what, PartTypeId::from(5));
    assert_eq!(result.uid, Some(test_user()));
    Ok(())
}

/// SP-09: ServicePlan update requires ownership (specific part)
#[tokio::test]
async fn service_plan_update_requires_ownership_specific() -> TbResult<()> {
    let id = ServicePlanId::new();
    let part = PartId::from(1);
    let stored = ServicePlan {
        id,
        part: Some(part),
        what: PartTypeId::from(1),
        position: None,
        name: "Owned Plan".to_string(),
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

    let mut store = MockStore::new();
    store
        .expect_serviceplan_get()
        .returning(move |_| Ok(stored.clone()));
    // the part is owned by test_user(), so the other user (no shop) is denied
    store
        .expect_partid_get_part()
        .returning(move |_| Ok(part_row(part, test_user())));

    let other_user = mock_session(UserId::from(99));
    let update = ServicePlan {
        id,
        part: Some(part),
        what: PartTypeId::from(99),
        position: None,
        name: "Hacked".to_string(),
        days: Some(1),
        hours: None,
        km: None,
        climb: None,
        descend: None,
        rides: None,
        uid: None,
        energy: None,
        snoozes: HashMap::new(),
    };
    let result = update.update(&other_user, &mut store).await;
    assert!(result.is_err());

    Ok(())
}

/// SP-10: ServicePlan update requires ownership (generic plan)
#[tokio::test]
async fn service_plan_update_requires_ownership_generic() -> TbResult<()> {
    let id = ServicePlanId::new();
    let stored = ServicePlan {
        id,
        part: None,
        what: PartTypeId::from(1),
        position: None,
        name: "Generic Owned".to_string(),
        days: Some(30),
        hours: None,
        km: None,
        climb: None,
        descend: None,
        rides: None,
        uid: Some(test_user()),
        energy: None,
        snoozes: HashMap::new(),
    };

    let mut store = MockStore::new();
    store
        .expect_serviceplan_get()
        .returning(move |_| Ok(stored.clone()));

    let other_user = mock_session(UserId::from(99));
    let update = ServicePlan {
        id,
        part: None,
        what: PartTypeId::from(99),
        position: None,
        name: "Hacked".to_string(),
        days: Some(1),
        hours: None,
        km: None,
        climb: None,
        descend: None,
        rides: None,
        uid: Some(UserId::from(99)),
        energy: None,
        snoozes: HashMap::new(),
    };
    let result = update.update(&other_user, &mut store).await;
    assert!(result.is_err());

    Ok(())
}

/// SP-12: deleting a plan unlinks it from the owner's services and returns them
#[tokio::test]
async fn service_plan_delete_unlinks_owner_services() -> TbResult<()> {
    let part = PartId::from(1);
    let created = sample_plan(Some(part), "Unlink Plan", None);
    let plan_id = created.id;
    let service = service_row(ServiceId::new(), part, vec![plan_id]);
    let service_id = service.id;

    let mut store = MockStore::new();
    store
        .expect_serviceplan_get()
        .returning(move |_| Ok(created.clone()));
    // checkuser + owner read both hit partid_get_part; the part is owned by test_user()
    store
        .expect_partid_get_part()
        .returning(move |_| Ok(part_row(part, test_user())));
    store
        .expect_part_get_all_for_userid()
        .returning(move |_| Ok(vec![part_row(part, test_user())]));
    store
        .expect_services_by_part()
        .returning(move |_| Ok(vec![service.clone()]));
    store.expect_service_update().returning(Ok);
    store.expect_serviceplan_delete().returning(|_| Ok(1));

    let res = plan_id.delete(&test_session(), &mut store).await?;

    // the response carries the updated service
    assert_eq!(res.len(), 1);
    assert_eq!(res[0].id, service_id);
    assert!(res[0].plans.is_empty());
    Ok(())
}

/// SP-12a: the unlink is scoped to the deleted plan's owner's services only
#[tokio::test]
async fn service_plan_delete_unlink_scoped_to_owner() -> TbResult<()> {
    let created = sample_plan(None, "Generic Unlink", Some(test_user()));
    let plan_id = created.id;
    let mine = PartId::from(1);
    let my_service = service_row(ServiceId::new(), mine, vec![plan_id]);
    let my_service_id = my_service.id;

    let mut store = MockStore::new();
    store
        .expect_serviceplan_get()
        .returning(move |_| Ok(created.clone()));
    // only the owner's parts are consulted, so any other user's service is never touched
    store
        .expect_part_get_all_for_userid()
        .returning(move |_| Ok(vec![part_row(mine, test_user())]));
    store
        .expect_services_by_part()
        .returning(move |_| Ok(vec![my_service.clone()]));
    store.expect_service_update().returning(Ok);
    store.expect_serviceplan_delete().returning(|_| Ok(1));

    let res = plan_id.delete(&test_session(), &mut store).await?;

    // only the owner's updated service is in the response
    assert_eq!(res.len(), 1);
    assert_eq!(res[0].id, my_service_id);
    assert!(res[0].plans.is_empty());
    Ok(())
}

// === ServicePlan — snooze ===

/// SP-20: snoozing a (part, plan) by a fraction records it in the plan's
/// snooze map for that part, and the Summary carries the updated plan.
#[tokio::test]
async fn service_plan_snooze_records_fraction() -> TbResult<()> {
    let part = PartId::from(1);
    let stored = sample_plan(Some(part), "Snooze Plan", None);
    let plan_id = stored.id;

    let mut store = MockStore::new();
    store
        .expect_serviceplan_get()
        .returning(move |_| Ok(stored.clone()));
    store
        .expect_partid_get_part()
        .returning(move |_| Ok(part_row(part, test_user())));
    store.expect_serviceplan_update().returning(Ok);

    let summary = plan_id
        .snooze(part, 0.5, &test_session(), &mut store)
        .await?;

    let plan = sole_live(&summary.plans);
    assert_eq!(plan.snoozes.get(&part), Some(&0.5));
    Ok(())
}

/// SP-21: snoozes stack: each snooze adds its fraction to the part's
/// accumulated fraction (f1 + f2), and the fraction may exceed 1.0.
#[tokio::test]
async fn service_plan_snooze_accumulates() -> TbResult<()> {
    let part = PartId::from(1);
    let mut stored = sample_plan(Some(part), "Stacking Plan", None);
    stored.snoozes.insert(part, 0.75);
    let plan_id = stored.id;

    let mut store = MockStore::new();
    store
        .expect_serviceplan_get()
        .returning(move |_| Ok(stored.clone()));
    store
        .expect_partid_get_part()
        .returning(move |_| Ok(part_row(part, test_user())));
    store.expect_serviceplan_update().returning(Ok);

    let summary = plan_id
        .snooze(part, 0.75, &test_session(), &mut store)
        .await?;

    let plan = sole_live(&summary.plans);
    assert_eq!(plan.snoozes.get(&part), Some(&1.5));
    Ok(())
}

/// SP-22: a fraction of 0 is a no-op: no update is written, and the
/// Summary is empty.
#[tokio::test]
async fn service_plan_snooze_zero_is_noop() -> TbResult<()> {
    let part = PartId::from(1);
    let stored = sample_plan(Some(part), "Noop Plan", None);
    let plan_id = stored.id;

    let mut store = MockStore::new();
    store
        .expect_serviceplan_get()
        .returning(move |_| Ok(stored.clone()));
    store
        .expect_partid_get_part()
        .returning(move |_| Ok(part_row(part, test_user())));
    store.expect_serviceplan_update().times(0).returning(Ok);

    let summary = plan_id
        .snooze(part, 0.0, &test_session(), &mut store)
        .await?;

    assert!(summary.is_empty());
    Ok(())
}

/// SP-23a: a non-finite fraction (NaN, ±inf) is rejected.
#[tokio::test]
async fn service_plan_snooze_non_finite_fraction_rejected() -> TbResult<()> {
    let part = PartId::from(1);
    let stored = sample_plan(Some(part), "Nonfinite Plan", None);
    let plan_id = stored.id;

    for fraction in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let stored_clone = stored.clone();
        let mut store = MockStore::new();
        store
            .expect_serviceplan_get()
            .returning(move |_| Ok(stored_clone.clone()));
        store
            .expect_partid_get_part()
            .returning(move |_| Ok(part_row(part, test_user())));

        let result = plan_id
            .snooze(part, fraction, &test_session(), &mut store)
            .await;
        assert!(result.is_err(), "fraction {fraction} must be rejected");
    }
    Ok(())
}

/// SP-23: a negative fraction is rejected.
#[tokio::test]
async fn service_plan_snooze_negative_fraction_rejected() -> TbResult<()> {
    let part = PartId::from(1);
    let stored = sample_plan(Some(part), "Negative Plan", None);
    let plan_id = stored.id;

    let mut store = MockStore::new();
    store
        .expect_serviceplan_get()
        .returning(move |_| Ok(stored.clone()));
    store
        .expect_partid_get_part()
        .returning(move |_| Ok(part_row(part, test_user())));

    let result = plan_id
        .snooze(part, -0.5, &test_session(), &mut store)
        .await;
    assert!(result.is_err());
    Ok(())
}

/// SP-24: snoozing requires ownership, the same guard as the update.
#[tokio::test]
async fn service_plan_snooze_requires_ownership() -> TbResult<()> {
    let part = PartId::from(1);
    let stored = sample_plan(Some(part), "Owned Plan", None);
    let plan_id = stored.id;

    let mut store = MockStore::new();
    store
        .expect_serviceplan_get()
        .returning(move |_| Ok(stored.clone()));
    store
        .expect_partid_get_part()
        .returning(move |_| Ok(part_row(part, test_user())));

    let other_user = mock_session(UserId::from(99));
    let result = plan_id.snooze(part, 0.5, &other_user, &mut store).await;
    assert!(result.is_err());
    Ok(())
}

/// SP-25: editing a plan's limits resets all of that plan's snoozes.
#[tokio::test]
async fn service_plan_update_resets_snoozes() -> TbResult<()> {
    let part = PartId::from(1);
    let mut stored = sample_plan(Some(part), "Reset Plan", None);
    stored.snoozes.insert(part, 2.5);
    let id = stored.id;

    let mut store = MockStore::new();
    store
        .expect_serviceplan_get()
        .returning(move |_| Ok(stored.clone()));
    store
        .expect_partid_get_part()
        .returning(move |_| Ok(part_row(part, test_user())));
    store.expect_serviceplan_update().returning(Ok);

    let mut update = sample_plan(Some(part), "Reset Plan", None);
    update.id = id;
    let result = update.update(&test_session(), &mut store).await?;

    assert!(result.snoozes.is_empty());
    Ok(())
}

/// SP-26: creating a plan ignores any client-supplied snoozes.
#[tokio::test]
async fn service_plan_create_ignores_snoozes() -> TbResult<()> {
    let part = PartId::from(1);
    let mut plan = sample_plan(Some(part), "Fresh Plan", None);
    plan.snoozes.insert(part, 9.0);

    let mut store = MockStore::new();
    store.expect_serviceplan_create().returning(Ok);

    let created = ServicePlan::create(plan, &test_session(), &mut store).await?;

    assert!(created.snoozes.is_empty());
    Ok(())
}

/// SP-27: snoozing a generic plan by a part of its type is coherent and
/// records the fraction — the generic counterpart of the specific case.
#[tokio::test]
async fn service_plan_snooze_generic_coherent_part() -> TbResult<()> {
    let part = PartId::from(1);
    let mut stored = sample_plan(None, "Generic Coherent", Some(test_user()));
    // the plan's type matches the part's type, so the pair coheres
    stored.what = PartTypeId::from(4);
    let plan_id = stored.id;

    let mut store = MockStore::new();
    store
        .expect_serviceplan_get()
        .returning(move |_| Ok(stored.clone()));
    store
        .expect_partid_get_part()
        .returning(move |_| Ok(part_row(part, test_user())));
    store.expect_serviceplan_update().returning(Ok);

    let summary = plan_id
        .snooze(part, 0.5, &test_session(), &mut store)
        .await?;

    let plan = sole_live(&summary.plans);
    assert_eq!(plan.snoozes.get(&part), Some(&0.5));
    Ok(())
}

/// SP-28: snoozing a specific plan by a part that is not its own is rejected:
/// the (part, plan) pair must cohere, so an incoherent specific pair stores
/// no inert entry.
#[tokio::test]
async fn service_plan_snooze_specific_incoherent_part_rejected() -> TbResult<()> {
    let plan_part = PartId::from(1);
    let other_part = PartId::from(2);
    let stored = sample_plan(Some(plan_part), "Specific Plan", None);
    let plan_id = stored.id;

    let mut store = MockStore::new();
    store
        .expect_serviceplan_get()
        .returning(move |_| Ok(stored.clone()));
    // the ownership check reads the plan's own part before the coherence
    // guard rejects the incoherent snoozed part
    store
        .expect_partid_get_part()
        .returning(move |_| Ok(part_row(plan_part, test_user())));

    let result = plan_id
        .snooze(other_part, 0.5, &test_session(), &mut store)
        .await;
    assert!(matches!(result, Err(Error::BadRequest(_))));
    Ok(())
}

/// SP-29: snoozing a generic plan by a part of a different type is rejected:
/// the generic pair coheres only on a matching type.
#[tokio::test]
async fn service_plan_snooze_generic_incoherent_part_rejected() -> TbResult<()> {
    let part = PartId::from(1);
    let stored = sample_plan(None, "Generic Plan", Some(test_user()));
    // the plan's type (1) differs from the part's type (4), so the pair is
    // incoherent
    let plan_id = stored.id;

    let mut store = MockStore::new();
    store
        .expect_serviceplan_get()
        .returning(move |_| Ok(stored.clone()));
    store
        .expect_partid_get_part()
        .returning(move |_| Ok(part_row(part, test_user())));

    let result = plan_id.snooze(part, 0.5, &test_session(), &mut store).await;
    assert!(matches!(result, Err(Error::BadRequest(_))));
    Ok(())
}

/// SP-12b: a shop session deleting a specific-part plan unlinks the part owner's services
#[tokio::test]
async fn service_plan_delete_unlinks_part_owner_via_shop_session() -> TbResult<()> {
    let part = PartId::from(1);
    let shop = ShopId::from(1);
    let created = sample_plan(Some(part), "Shop Delete", None);
    let plan_id = created.id;
    let service = service_row(ServiceId::new(), part, vec![plan_id]);
    let service_id = service.id;

    let shop_session = mock_session_with_shop(UserId::from(99), shop);

    let mut store = MockStore::new();
    store
        .expect_serviceplan_get()
        .returning(move |_| Ok(created.clone()));
    // the part is owned by test_user(); the shop session (owner 99) passes checkuser via the shop
    store
        .expect_partid_get_part()
        .returning(move |_| Ok(part_row(part, test_user())));
    store
        .expect_shop_get()
        .returning(move |_| Ok(shop_row(shop, UserId::from(99))));
    store
        .expect_part_get_all_for_userid()
        .returning(move |_| Ok(vec![part_row(part, test_user())]));
    store
        .expect_services_by_part()
        .returning(move |_| Ok(vec![service.clone()]));
    store.expect_service_update().returning(Ok);
    store.expect_serviceplan_delete().returning(|_| Ok(1));

    let res = plan_id.delete(&shop_session, &mut store).await?;

    // the part owner's updated service is in the response
    assert_eq!(res.len(), 1);
    assert_eq!(res[0].id, service_id);
    assert!(res[0].plans.is_empty());
    Ok(())
}

// === ServicePlan — snooze position coherence ===

/// SP-42: snoozing a positioned generic plan by a part of its type mounted at
/// the plan's position is coherent and records the fraction — the positioned
/// counterpart of SP-27.
#[tokio::test]
async fn service_plan_snooze_positioned_coherent_position() -> TbResult<()> {
    let part = PartId::from(1);
    let mut stored = sample_plan(None, "Positioned Plan", Some(test_user()));
    // the plan's type matches the part's type, and the part is mounted at
    // the plan's position
    stored.what = PartTypeId::from(4);
    stored.position = Some(Position::Front);
    let plan_id = stored.id;

    let att = Attachment::new(
        part,
        sample_purchase_date(),
        PartId::from(10),
        Position::Front,
        MAX_TIME,
    );

    let mut store = MockStore::new();
    store
        .expect_serviceplan_get()
        .returning(move |_| Ok(stored.clone()));
    store
        .expect_partid_get_part()
        .returning(move |_| Ok(part_row(part, test_user())));
    store
        .expect_attachment_get_by_part_and_time()
        .returning(move |_, _| Ok(Some(att)));
    store.expect_serviceplan_update().returning(Ok);

    let summary = plan_id
        .snooze(part, 0.5, &test_session(), &mut store)
        .await?;

    let plan = sole_live(&summary.plans);
    assert_eq!(plan.snoozes.get(&part), Some(&0.5));
    Ok(())
}

/// SP-43: snoozing a positioned generic plan by a part of its type mounted at a
/// different position is rejected: the plan applies only to its position, so
/// an incoherent pair stores no inert entry.
#[tokio::test]
async fn service_plan_snooze_positioned_incoherent_position_rejected() -> TbResult<()> {
    let part = PartId::from(1);
    let mut stored = sample_plan(None, "Positioned Plan", Some(test_user()));
    stored.what = PartTypeId::from(4);
    stored.position = Some(Position::Front);
    let plan_id = stored.id;

    // the part is mounted at a different position than the plan's
    let att = Attachment::new(
        part,
        sample_purchase_date(),
        PartId::from(10),
        Position::Rear,
        MAX_TIME,
    );

    let mut store = MockStore::new();
    store
        .expect_serviceplan_get()
        .returning(move |_| Ok(stored.clone()));
    store
        .expect_partid_get_part()
        .returning(move |_| Ok(part_row(part, test_user())));
    store
        .expect_attachment_get_by_part_and_time()
        .returning(move |_, _| Ok(Some(att)));

    let result = plan_id.snooze(part, 0.5, &test_session(), &mut store).await;
    assert!(matches!(result, Err(Error::BadRequest(_))));
    Ok(())
}

// === ServicePlan — position validation ===

/// SP-40: creating a generic plan with a valid position for a positioned type
/// (the dev-only light type) succeeds. The light type is dev-only — absent
/// from the registry in release builds — so the test is gated like the
/// sibling light/bulb tests.
#[cfg(debug_assertions)]
#[tokio::test]
async fn service_plan_create_with_valid_position() -> TbResult<()> {
    let light = part_type_ids::LIGHT;
    let mut store = MockStore::new();
    let plan = ServicePlan {
        id: ServicePlanId::new(),
        part: None,
        what: light, // light type (dev-only, positioned)
        position: Some(Position::Front),
        name: "Front light service".to_string(),
        days: Some(90),
        hours: None,
        km: None,
        climb: None,
        descend: None,
        rides: None,
        uid: None,
        energy: None,
        snoozes: HashMap::new(),
    };
    store.expect_serviceplan_create().returning(Ok);

    let created = ServicePlan::create(plan, &test_session(), &mut store).await?;

    assert_eq!(created.position, Some(Position::Front));
    assert_eq!(created.what, light);
    Ok(())
}

/// SP-41: creating a plan with a position not in the type's declared set is
/// rejected.
#[tokio::test]
async fn service_plan_create_with_invalid_position_rejected() -> TbResult<()> {
    let mut store = MockStore::new();
    // The chain type (id 4) declares only the single slot, so front is invalid.
    let plan = ServicePlan {
        id: ServicePlanId::new(),
        part: None,
        what: PartTypeId::from(4), // chain (single slot only)
        position: Some(Position::Front),
        name: "Invalid position".to_string(),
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

    let result = ServicePlan::create(plan, &test_session(), &mut store).await;
    assert!(matches!(result, Err(Error::BadRequest(_))));
    Ok(())
}
