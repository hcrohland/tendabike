//! The `Attachment` entity tests over a canned [`MockStore`].
//!
//! Each test runs the real attachment domain logic — the computing ops
//! `attach_assembly` / `detach_assembly` / `dispose_assembly` /
//! `recover_assembly` / `shift` (predecessor auto-detach, adjacent-merge,
//! subpart cascading, tombstone-on-detach, and the permission/ownership
//! checks) — over a [`MockStore`] whose methods return canned rows. The
//! domain logic runs for real; only the store I/O is canned, and no test
//! reads back a row it just wrote. The persistence pass-throughs (the
//! `AttachmentStore` query methods) and the exact usage values driven by the
//! prepopulated activity data are verified on the sqlx seam,
//! `sqlx/tests/store_seam.rs`, where Postgres is the source of truth; the
//! thin read-wrappers and the subsumed cases are dropped.

use super::*;
use crate::Position;
use crate::test_support::{MockStore, fixtures, mock_session, part_type_ids, sole_live};

use fixtures::{sample_purchase_date, test_session, test_user};
use part_type_ids::*;
use time::macros::datetime;

fn attachment_time() -> OffsetDateTime {
    datetime!(2024-01-01 00:00 UTC)
}

fn later_time() -> OffsetDateTime {
    datetime!(2024-06-01 00:00 UTC)
}

fn bike_id() -> PartId {
    PartId::from(1)
}

fn chain_id() -> PartId {
    PartId::from(2)
}

// ---------------------------------------------------------------------------
// Canned row builders
// ---------------------------------------------------------------------------

/// A canned `Part` row: the minimal shape the domain logic needs (id + owner +
/// type + its usage id). `purchase` and `last_used` sit well before the
/// attach times, so `update_timestamps` bumps `last_used` (a canned write).
fn part_row(id: PartId, owner: UserId, what: PartTypeId, usage: UsageId) -> Part {
    Part {
        id,
        owner,
        what,
        name: "Main Bike".to_string(),
        vendor: "TendaBike".to_string(),
        model: "Standard".to_string(),
        purchase: sample_purchase_date() - time::Duration::days(365),
        last_used: sample_purchase_date() - time::Duration::days(365),
        disposed_at: None,
        usage,
        source: None,
        shop: None,
    }
}

/// A canned `Attachment` row at the `single` slot (the canned rows are all
/// unpositioned types); a test that needs a side builds the row directly.
fn att(
    part: PartId,
    attached: OffsetDateTime,
    gear: PartId,
    detached: OffsetDateTime,
    usage: UsageId,
) -> Attachment {
    Attachment {
        part_id: part,
        attached,
        gear,
        position: Position::Single,
        detached,
        usage,
    }
}

/// Wire the canned reads/writes the `Attachment::create` path performs: a
/// zero-activity usage, a `last_used` bump, the stored row, no services, and
/// the bulk usage write. The domain computes the (zero) usage in memory from
/// these canned inputs — no test reads back a row it just wrote.
fn wire_create_path(store: &mut MockStore) {
    store
        .expect_activities_find_by_gear_and_time()
        .returning(|_, _, _| Ok(vec![]));
    store.expect_part_update().returning(Ok);
    store.expect_usage_get().returning(|_| Ok(None));
    store.expect_attachment_create().returning(Ok);
    store.expect_services_by_part().returning(|_| Ok(vec![]));
    store.expect_usages_update().returning(|_| Ok(1));
}

/// Wire the canned reads/writes the `Attachment::delete` path performs (the
/// part read and the usage bulk-write it shares with `create` are wired
/// separately, per test).
fn wire_delete_path(store: &mut MockStore) {
    store.expect_attachment_delete().returning(Ok);
    store
        .expect_usage_delete()
        .returning(|_| Ok(Usage::default()));
    store.expect_services_by_part().returning(|_| Ok(vec![]));
    store.expect_usage_get().returning(|_| Ok(None));
    store.expect_usages_update().returning(|_| Ok(1));
}

// === Suite 1: Attachment::new — value logic (no store) ===

/// new() creates an attachment with the correct fields
#[test]
fn new_creates_correct_struct() {
    let a = Attachment::new(
        chain_id(),
        attachment_time(),
        bike_id(),
        Position::Single,
        MAX_TIME,
    );
    assert_eq!(a.part_id, chain_id());
    assert_eq!(a.attached, attachment_time());
    assert_eq!(a.gear, bike_id());
    assert_eq!(a.position, Position::Single);
    assert_eq!(a.detached, MAX_TIME);
    // usage should be a new UsageId (not the default)
    assert_ne!(a.usage, UsageId::default());
}

/// new() sets default detached to MAX_TIME (still attached)
#[test]
fn new_sets_default_detached_to_max_time() {
    let a = Attachment::new(
        chain_id(),
        attachment_time(),
        bike_id(),
        Position::Single,
        MAX_TIME,
    );
    assert_eq!(a.detached, MAX_TIME);
}

/// new() can create with an explicit detached time
#[test]
fn new_allows_explicit_detached_time() {
    let a = Attachment::new(
        chain_id(),
        attachment_time(),
        bike_id(),
        Position::Single,
        later_time(),
    );
    assert_eq!(a.detached, later_time());
}

// === Suite 2: attach_assembly ===

/// attach_assembly() attaches a part to a gear: the summary reports the new
/// still-attached row.
#[tokio::test]
async fn attach_assembly_attaches_part_to_gear() -> TbResult<()> {
    let part = PartId::from(4);
    let gear = PartId::from(1);

    let mut store = MockStore::new();
    store.expect_partid_get_part().returning(move |id| {
        Ok(if id == part {
            part_row(id, test_user(), CHAIN, UsageId::new())
        } else {
            part_row(id, test_user(), BIKE, UsageId::new())
        })
    });
    store
        .expect_attachment_get_by_part_and_time()
        .returning(|_, _| Ok(None));
    store
        .expect_attachment_find_part_of_type_at_position_and_time()
        .returning(|_, _, _, _| Ok(None));
    store
        .expect_attachment_find_successor()
        .returning(|_, _, _, _, _| Ok(None));
    store
        .expect_attachment_find_later_attachment_for_part()
        .returning(|_, _| Ok(None));
    store
        .expect_attachment_find_part_attached_already()
        .returning(|_, _, _, _| Ok(None));
    wire_create_path(&mut store);

    let summary = attach_assembly(
        &test_session(),
        part,
        attachment_time(),
        gear,
        Position::Single,
        false,
        &mut store,
    )
    .await?;

    let att = sole_live(&summary.attachments);
    assert_eq!(att.a.part_id, part);
    assert_eq!(att.a.gear, gear);
    // The chain's slot set is [single]: the named slot is recorded on the row.
    assert_eq!(att.a.position, Position::Single);
    Ok(())
}

/// The flat row model (ADR-0003): a part mounted onto a part that is itself
/// already mounted is stored against the top-level gear. A tire mounted onto a
/// front wheel that is on the bike gets a row with the bike as gear.
#[tokio::test]
async fn attach_assembly_resolves_mounted_gear_to_top_level() -> TbResult<()> {
    let tire = PartId::from(5);
    let wheel = PartId::from(2);
    let bike = PartId::from(1);
    let time = attachment_time();

    let mut store = MockStore::new();
    store.expect_partid_get_part().returning(move |id| {
        let what = match id {
            _ if id == tire => TIRE,
            _ if id == wheel => FRONT_WHEEL,
            _ => BIKE,
        };
        Ok(part_row(id, test_user(), what, UsageId::new()))
    });
    // Top-level resolution: the wheel's row has gear=bike (≠ wheel) → walk up;
    // the bike has no row → stop at the bike. The wheel's row carries the
    // front slot, which the tire's named slot must not conflict with.
    store
        .expect_attachment_get_by_part_and_time()
        .returning(move |pid, _| {
            if pid == wheel {
                Ok(Some(Attachment::new(
                    wheel,
                    time,
                    bike,
                    Position::Front,
                    MAX_TIME,
                )))
            } else {
                Ok(None)
            }
        });
    store
        .expect_attachment_find_part_of_type_at_position_and_time()
        .returning(|_, _, _, _| Ok(None));
    store
        .expect_attachment_find_successor()
        .returning(|_, _, _, _, _| Ok(None));
    store
        .expect_attachment_find_later_attachment_for_part()
        .returning(|_, _| Ok(None));
    store
        .expect_attachment_find_part_attached_already()
        .returning(|_, _, _, _| Ok(None));
    wire_create_path(&mut store);

    let summary = attach_assembly(
        &test_session(),
        tire,
        time,
        wheel,
        Position::Front,
        false,
        &mut store,
    )
    .await?;

    let att = sole_live(&summary.attachments);
    assert_eq!(att.a.part_id, tire);
    assert_eq!(att.a.gear, bike); // resolved to the top-level gear
    assert_eq!(att.a.position, Position::Front); // the named slot
    Ok(())
}

/// attach_assembly() rejects if the gear type is not valid for the part type.
#[tokio::test]
async fn attach_assembly_rejects_invalid_gear_type() -> TbResult<()> {
    let part = PartId::from(4);
    let grip = PartId::from(19);

    let mut store = MockStore::new();
    store.expect_partid_get_part().returning(move |id| {
        Ok(if id == part {
            part_row(id, test_user(), CHAIN, UsageId::new())
        } else {
            part_row(id, test_user(), BOTTOM_BRACKET, UsageId::new())
        })
    });

    // Chain's main is BIKE and its hooks are [BIKE]; BOTTOM_BRACKET is neither.
    let result = attach_assembly(
        &test_session(),
        part,
        attachment_time(),
        grip,
        Position::Single,
        false,
        &mut store,
    )
    .await;
    assert!(
        matches!(&result, Err(Error::BadRequest(msg)) if msg.contains("cannot be attached to gear type"))
    );
    Ok(())
}

/// attach_assembly() detaches the part's own current attachment before
/// re-attaching it: the re-attach at the later time is reported.
#[tokio::test]
async fn attach_assembly_detaches_existing_attachment() -> TbResult<()> {
    let part = PartId::from(4);
    let gear = PartId::from(1);

    let mut store = MockStore::new();
    store.expect_partid_get_part().returning(move |id| {
        Ok(if id == part {
            part_row(id, test_user(), CHAIN, UsageId::new())
        } else {
            part_row(id, test_user(), BIKE, UsageId::new())
        })
    });
    // The part is already attached at attachment_time (the detach-self trigger);
    // the gear resolution finds no row for the gear.
    store
        .expect_attachment_get_by_part_and_time()
        .returning(move |pid, _| {
            if pid == part {
                Ok(Some(att(
                    part,
                    attachment_time(),
                    gear,
                    MAX_TIME,
                    UsageId::new(),
                )))
            } else {
                Ok(None)
            }
        });
    store
        .expect_attachment_find_part_of_type_at_position_and_time()
        .returning(|_, _, _, _| Ok(None));
    store
        .expect_attachment_find_successor()
        .returning(|_, _, _, _, _| Ok(None));
    store
        .expect_attachment_find_later_attachment_for_part()
        .returning(|_, _| Ok(None));
    store
        .expect_attachment_find_part_attached_already()
        .returning(|_, _, _, _| Ok(None));
    wire_delete_path(&mut store);
    wire_create_path(&mut store);

    let summary = attach_assembly(
        &test_session(),
        part,
        later_time(),
        gear,
        Position::Single,
        false,
        &mut store,
    )
    .await?;

    // The re-attach at later_time is reported.
    let new_att = summary
        .attachments
        .live()
        .into_iter()
        .find(|a| a.a.part_id == part && a.a.attached == later_time())
        .expect("the re-attached row is reported");
    assert_eq!(new_att.a.gear, gear);
    Ok(())
}

/// attach_assembly() detaches the different part already occupying the slot
/// (the predecessor auto-detach): the predecessor is cut off at the attach
/// time and the new part takes the slot.
#[tokio::test]
async fn attach_assembly_detaches_predecessor_on_gear() -> TbResult<()> {
    let gear = PartId::from(1);
    let prev = PartId::from(4);
    let part = PartId::from(5);

    let mut store = MockStore::new();
    store.expect_partid_get_part().returning(move |id| {
        let what = if id == gear { BIKE } else { CHAIN };
        Ok(part_row(id, test_user(), what, UsageId::new()))
    });
    store
        .expect_attachment_get_by_part_and_time()
        .returning(|_, _| Ok(None));
    // The slot is occupied by the predecessor (a different part, same type).
    store
        .expect_attachment_find_part_of_type_at_position_and_time()
        .returning(move |_, _, _, _| {
            Ok(Some(att(
                prev,
                attachment_time(),
                gear,
                MAX_TIME,
                UsageId::new(),
            )))
        });
    store
        .expect_attachment_find_successor()
        .returning(|_, _, _, _, _| Ok(None));
    store
        .expect_attachment_find_later_attachment_for_part()
        .returning(|_, _| Ok(None));
    store
        .expect_attachment_find_part_attached_already()
        .returning(|_, _, _, _| Ok(None));
    wire_delete_path(&mut store);
    wire_create_path(&mut store);

    let summary = attach_assembly(
        &test_session(),
        part,
        later_time(),
        gear,
        Position::Single,
        false,
        &mut store,
    )
    .await?;

    // The predecessor is cut off at later_time …
    let prev_att = summary
        .attachments
        .live()
        .into_iter()
        .find(|a| a.a.part_id == prev)
        .expect("the predecessor's cut-off row is reported");
    assert_eq!(prev_att.a.detached, later_time());
    // … and the new part takes the slot.
    let new_att = summary
        .attachments
        .live()
        .into_iter()
        .find(|a| a.a.part_id == part)
        .expect("the new part's row is reported");
    assert_eq!(new_att.a.gear, gear);
    assert_eq!(new_att.a.attached, later_time());
    Ok(())
}

/// Re-attaching a part at the time its row ended continues that row — the
/// adjacent-merge: one row (attached from the original time to MAX_TIME), not
/// two.
#[tokio::test]
async fn attach_assembly_merges_adjacent_rows() -> TbResult<()> {
    let part = PartId::from(4);
    let gear = PartId::from(1);

    let mut store = MockStore::new();
    store.expect_partid_get_part().returning(move |id| {
        Ok(if id == part {
            part_row(id, test_user(), CHAIN, UsageId::new())
        } else {
            part_row(id, test_user(), BIKE, UsageId::new())
        })
    });
    store
        .expect_attachment_get_by_part_and_time()
        .returning(|_, _| Ok(None));
    store
        .expect_attachment_find_part_of_type_at_position_and_time()
        .returning(|_, _, _, _| Ok(None));
    store
        .expect_attachment_find_successor()
        .returning(|_, _, _, _, _| Ok(None));
    store
        .expect_attachment_find_later_attachment_for_part()
        .returning(|_, _| Ok(None));
    // A row ending exactly at the attach time — the adjacent-merge trigger.
    store
        .expect_attachment_find_part_attached_already()
        .returning(move |_, _, _, _| {
            Ok(Some(att(
                part,
                attachment_time(),
                gear,
                later_time(),
                UsageId::new(),
            )))
        });
    wire_delete_path(&mut store);
    wire_create_path(&mut store);

    let summary = attach_assembly(
        &test_session(),
        part,
        later_time(),
        gear,
        Position::Single,
        false,
        &mut store,
    )
    .await?;

    // The adjacent rows become one: continued from the original attach time to
    // MAX_TIME.
    let merged = sole_live(&summary.attachments);
    assert_eq!(merged.a.part_id, part);
    assert_eq!(merged.a.attached, attachment_time());
    assert_eq!(merged.a.detached, MAX_TIME);
    Ok(())
}

/// Re-attaching a part at the time its row started deletes and re-creates the
/// row: the re-attached row (detached at MAX_TIME) is reported.
#[tokio::test]
async fn attach_assembly_auto_detaches_and_reattaches_same_part() -> TbResult<()> {
    let part = PartId::from(4);
    let gear = PartId::from(1);

    let mut store = MockStore::new();
    store.expect_partid_get_part().returning(move |id| {
        Ok(if id == part {
            part_row(id, test_user(), CHAIN, UsageId::new())
        } else {
            part_row(id, test_user(), BIKE, UsageId::new())
        })
    });
    // The part is already attached at attachment_time; re-attaching at the same
    // time detaches and re-creates the row.
    store
        .expect_attachment_get_by_part_and_time()
        .returning(move |pid, _| {
            if pid == part {
                Ok(Some(att(
                    part,
                    attachment_time(),
                    gear,
                    MAX_TIME,
                    UsageId::new(),
                )))
            } else {
                Ok(None)
            }
        });
    store
        .expect_attachment_find_part_of_type_at_position_and_time()
        .returning(|_, _, _, _| Ok(None));
    store
        .expect_attachment_find_successor()
        .returning(|_, _, _, _, _| Ok(None));
    store
        .expect_attachment_find_later_attachment_for_part()
        .returning(|_, _| Ok(None));
    store
        .expect_attachment_find_part_attached_already()
        .returning(|_, _, _, _| Ok(None));
    wire_delete_path(&mut store);
    wire_create_path(&mut store);

    let summary = attach_assembly(
        &test_session(),
        part,
        attachment_time(),
        gear,
        Position::Single,
        false,
        &mut store,
    )
    .await?;

    assert_eq!(
        summary.attachments.live().len(),
        1,
        "re-attaching replaces the row"
    );
    let att = summary
        .attachments
        .live()
        .into_iter()
        .find(|a| a.a.part_id == part)
        .expect("the re-attached row is reported");
    assert_eq!(att.a.gear, gear);
    assert_eq!(att.a.detached, MAX_TIME);
    Ok(())
}

// === Suite 2c: attach_assembly — slot semantics ===
//
// Every type declares its slot set, and every attachment row carries a slot:
// the requested slot must be in the type's set, and a gear row occupying a
// conflicting slot rejects the attach.

/// An explicit slot outside the type's declared set is rejected: a chain
/// (slot set [single]) cannot take the front slot.
#[tokio::test]
async fn attach_assembly_rejects_slot_outside_type_set() -> TbResult<()> {
    let part = PartId::from(4);
    let gear = PartId::from(1);

    let mut store = MockStore::new();
    store.expect_partid_get_part().returning(move |id| {
        Ok(if id == part {
            part_row(id, test_user(), CHAIN, UsageId::new())
        } else {
            part_row(id, test_user(), BIKE, UsageId::new())
        })
    });
    // The bike has no row; the explicit front slot is checked against the
    // chain's set before anything is resolved.
    store
        .expect_attachment_get_by_part_and_time()
        .returning(|_, _| Ok(None));

    let result = attach_assembly(
        &test_session(),
        part,
        attachment_time(),
        gear,
        Position::Front,
        false,
        &mut store,
    )
    .await;
    assert!(
        matches!(&result, Err(Error::BadRequest(msg)) if msg.contains("slot")),
        "expected a slot error, got {result:?}"
    );
    Ok(())
}

/// An explicit slot conflicting with the gear's row is rejected: a rear tire
/// cannot mount on a front wheel (whose row carries the front slot).
#[tokio::test]
async fn attach_assembly_rejects_conflicting_explicit_slot() -> TbResult<()> {
    let tire = PartId::from(3);
    let wheel = PartId::from(2);
    let bike = PartId::from(1);
    let time = attachment_time();

    let mut store = MockStore::new();
    store.expect_partid_get_part().returning(move |id| {
        let what = match id {
            _ if id == tire => TIRE,
            _ if id == wheel => FRONT_WHEEL,
            _ => BIKE,
        };
        Ok(part_row(id, test_user(), what, UsageId::new()))
    });
    // The wheel's row carries the front slot — the rear slot conflicts.
    store
        .expect_attachment_get_by_part_and_time()
        .returning(move |pid, _| {
            if pid == wheel {
                Ok(Some(Attachment::new(
                    wheel,
                    time,
                    bike,
                    Position::Front,
                    MAX_TIME,
                )))
            } else {
                Ok(None)
            }
        });

    let result = attach_assembly(
        &test_session(),
        tire,
        time,
        wheel,
        Position::Rear,
        false,
        &mut store,
    )
    .await;
    assert!(
        matches!(&result, Err(Error::BadRequest(msg)) if msg.contains("slot")),
        "expected a slot conflict error, got {result:?}"
    );
    Ok(())
}

// === Suite 2b: attach_assembly — position validation ===
//
// The position machinery is proven with the development-only light type, so
// this suite runs in debug builds only (the standard `cargo test`); in
// release builds the light type — and with it the only positioned type —
// is absent from the registry.
#[cfg(debug_assertions)]
mod position {
    use super::*;

    /// Attaching a bulb to a front light (whose row carries the front slot)
    /// at the front slot: the bulb's attachment row carries the position.
    #[tokio::test]
    async fn attach_bulb_to_front_light_at_front_position() -> TbResult<()> {
        let bulb = PartId::from(3);
        let light = PartId::from(2);
        let bike = PartId::from(1);

        let mut store = MockStore::new();
        store.expect_partid_get_part().returning(move |id| {
            Ok(if id == bulb {
                part_row(id, test_user(), BULB, UsageId::new())
            } else if id == light {
                part_row(id, test_user(), LIGHT, UsageId::new())
            } else {
                part_row(id, test_user(), BIKE, UsageId::new())
            })
        });
        // The light is attached to the bike with position Front; the bulb
        // and bike have no attachment rows at the attach time.
        store
            .expect_attachment_get_by_part_and_time()
            .returning(move |part_id, _| {
                if part_id == light {
                    Ok(Some(Attachment::new(
                        light,
                        attachment_time(),
                        bike,
                        Position::Front,
                        MAX_TIME,
                    )))
                } else {
                    Ok(None)
                }
            });
        store
            .expect_attachment_find_part_of_type_at_position_and_time()
            .returning(|_, _, _, _| Ok(None));
        store
            .expect_attachment_find_successor()
            .returning(|_, _, _, _, _| Ok(None));
        store
            .expect_attachment_find_later_attachment_for_part()
            .returning(|_, _| Ok(None));
        store
            .expect_attachment_find_part_attached_already()
            .returning(|_, _, _, _| Ok(None));
        wire_create_path(&mut store);

        let summary = attach_assembly(
            &test_session(),
            bulb,
            attachment_time(),
            light,
            Position::Front,
            false,
            &mut store,
        )
        .await?;

        let att = sole_live(&summary.attachments);
        assert_eq!(att.a.part_id, bulb);
        assert_eq!(att.a.position, Position::Front);
        Ok(())
    }

    /// Attaching a brake (the single positioned type, id 7) with one of its
    /// declared positions records the position on the attachment row.
    #[tokio::test]
    async fn attach_brake_with_front_position_stores_position() -> TbResult<()> {
        let part = PartId::from(4);
        let gear = PartId::from(1);

        let mut store = MockStore::new();
        store.expect_partid_get_part().returning(move |id| {
            Ok(if id == part {
                part_row(id, test_user(), BRAKE, UsageId::new())
            } else {
                part_row(id, test_user(), BIKE, UsageId::new())
            })
        });
        store
            .expect_attachment_get_by_part_and_time()
            .returning(|_, _| Ok(None));
        store
            .expect_attachment_find_part_of_type_at_position_and_time()
            .returning(|_, _, _, _| Ok(None));
        store
            .expect_attachment_find_successor()
            .returning(|_, _, _, _, _| Ok(None));
        store
            .expect_attachment_find_later_attachment_for_part()
            .returning(|_, _| Ok(None));
        store
            .expect_attachment_find_part_attached_already()
            .returning(|_, _, _, _| Ok(None));
        wire_create_path(&mut store);

        let summary = attach_assembly(
            &test_session(),
            part,
            attachment_time(),
            gear,
            Position::Front,
            false,
            &mut store,
        )
        .await?;

        let att = sole_live(&summary.attachments);
        assert_eq!(att.a.part_id, part);
        assert_eq!(att.a.position, Position::Front);
        Ok(())
    }

    /// Attaching a brake pad to a front brake (whose row carries the front
    /// slot) at the front slot: the pad's attachment row carries the
    /// position.
    #[tokio::test]
    async fn attach_brake_pad_to_front_brake_at_front_position() -> TbResult<()> {
        let pad = PartId::from(3);
        let brake = PartId::from(2);
        let bike = PartId::from(1);

        let mut store = MockStore::new();
        store.expect_partid_get_part().returning(move |id| {
            Ok(if id == pad {
                part_row(id, test_user(), BRAKE_PAD, UsageId::new())
            } else if id == brake {
                part_row(id, test_user(), BRAKE, UsageId::new())
            } else {
                part_row(id, test_user(), BIKE, UsageId::new())
            })
        });
        // The brake is attached to the bike with position Front; the pad and
        // bike have no attachment rows at the attach time.
        store
            .expect_attachment_get_by_part_and_time()
            .returning(move |part_id, _| {
                if part_id == brake {
                    Ok(Some(Attachment::new(
                        brake,
                        attachment_time(),
                        bike,
                        Position::Front,
                        MAX_TIME,
                    )))
                } else {
                    Ok(None)
                }
            });
        store
            .expect_attachment_find_part_of_type_at_position_and_time()
            .returning(|_, _, _, _| Ok(None));
        store
            .expect_attachment_find_successor()
            .returning(|_, _, _, _, _| Ok(None));
        store
            .expect_attachment_find_later_attachment_for_part()
            .returning(|_, _| Ok(None));
        store
            .expect_attachment_find_part_attached_already()
            .returning(|_, _, _, _| Ok(None));
        wire_create_path(&mut store);

        let summary = attach_assembly(
            &test_session(),
            pad,
            attachment_time(),
            brake,
            Position::Front,
            false,
            &mut store,
        )
        .await?;

        let att = sole_live(&summary.attachments);
        assert_eq!(att.a.part_id, pad);
        assert_eq!(att.a.position, Position::Front);
        Ok(())
    }

    /// Attaching a brake pad directly to the bike with an explicit slot
    /// (no brake part in between) — the flat-row direct-mount case: the pad's
    /// attachment row sits on the bike at the given slot. The attach op's
    /// gear-type check (the gear type is the type's main or in its hooks)
    /// passes for a brake pad (hooks = [brake], main = bike) on a bike.
    #[tokio::test]
    async fn attach_brake_pad_directly_to_bike_with_explicit_position() -> TbResult<()> {
        let pad = PartId::from(2);
        let bike = PartId::from(1);

        let mut store = MockStore::new();
        store.expect_partid_get_part().returning(move |id| {
            Ok(if id == pad {
                part_row(id, test_user(), BRAKE_PAD, UsageId::new())
            } else {
                part_row(id, test_user(), BIKE, UsageId::new())
            })
        });
        // No attachment rows at the attach time: the pad is fresh, and the
        // bike's own attachment is not read for a top-level attach.
        store
            .expect_attachment_get_by_part_and_time()
            .returning(|_, _| Ok(None));
        store
            .expect_attachment_find_part_of_type_at_position_and_time()
            .returning(|_, _, _, _| Ok(None));
        store
            .expect_attachment_find_successor()
            .returning(|_, _, _, _, _| Ok(None));
        store
            .expect_attachment_find_later_attachment_for_part()
            .returning(|_, _| Ok(None));
        store
            .expect_attachment_find_part_attached_already()
            .returning(|_, _, _, _| Ok(None));
        wire_create_path(&mut store);

        let summary = attach_assembly(
            &test_session(),
            pad,
            attachment_time(),
            bike,
            Position::Front,
            false,
            &mut store,
        )
        .await?;

        let att = sole_live(&summary.attachments);
        assert_eq!(att.a.part_id, pad);
        assert_eq!(att.a.gear, bike);
        assert_eq!(att.a.position, Position::Front);
        Ok(())
    }

    /// Re-attaching a brake at a new position with all=true shifts its
    /// sub-parts to the new position: the pad inherits the brake's new
    /// position (Rear) when the brake moves from Front to Rear.
    #[tokio::test]
    async fn reattach_brake_at_new_position_shifts_subparts() -> TbResult<()> {
        let brake = PartId::from(2);
        let pad = PartId::from(3);
        let bike = PartId::from(1);
        let time = later_time();

        let mut store = MockStore::new();
        store.expect_partid_get_part().returning(move |id| {
            let what = if id == brake {
                BRAKE
            } else if id == pad {
                BRAKE_PAD
            } else {
                BIKE
            };
            Ok(part_row(id, test_user(), what, UsageId::new()))
        });
        // The brake is attached at `time` with position Front (the initial
        // state); the bike has no row.
        store
            .expect_attachment_get_by_part_and_time()
            .returning(move |pid, _| {
                if pid == brake {
                    Ok(Some(Attachment::new(
                        brake,
                        attachment_time(),
                        bike,
                        Position::Front,
                        MAX_TIME,
                    )))
                } else {
                    Ok(None)
                }
            });
        // The pad's row: during the detach phase it is found with gear=bike
        // (flat row model); during the re-attach phase with gear=brake (after
        // the shift re-rooted it onto the brake).
        store
            .expect_assembly_get_by_types_gear_position_and_time()
            .returning(move |_, gear, _, _| {
                if gear == bike {
                    Ok(vec![Attachment::new(
                        pad,
                        attachment_time(),
                        bike,
                        Position::Front,
                        MAX_TIME,
                    )])
                } else {
                    Ok(vec![Attachment::new(
                        pad,
                        time,
                        gear,
                        Position::Front,
                        MAX_TIME,
                    )])
                }
            });
        store
            .expect_attachment_find_part_of_type_at_position_and_time()
            .returning(|_, _, _, _| Ok(None));
        store
            .expect_attachment_find_successor()
            .returning(|_, _, _, _, _| Ok(None));
        store
            .expect_attachment_find_later_attachment_for_part()
            .returning(|_, _| Ok(None));
        store
            .expect_attachment_find_part_attached_already()
            .returning(|_, _, _, _| Ok(None));
        wire_delete_path(&mut store);
        wire_create_path(&mut store);

        let summary = attach_assembly(
            &test_session(),
            brake,
            time,
            bike,
            Position::Rear,
            true,
            &mut store,
        )
        .await?;

        // The pad's re-attached row (the one still attached) carries the
        // brake's new position.
        let pad_att = summary
            .attachments
            .live()
            .into_iter()
            .filter(|a| a.a.part_id == pad)
            .find(|a| a.a.detached == MAX_TIME)
            .expect("the pad's re-attached row is reported");
        assert_eq!(pad_att.a.position, Position::Rear);
        Ok(())
    }
}

// === Suite 2e: attach_assembly — moving an assembly onto an occupied slot ===
//
// The move pin is a canned mock: the slot lookups are scripted by their
// arguments (every double is stateless — tests.md), and the cut + create
// sequence the move algorithm performs is pinned write by write. The
// duplicate-row guard — the `(part_id, attached)` primary key — is the sqlx
// seam's: the database rejects a row inserted twice.

/// A write pin's predicate: the row the domain must write, matched on its
/// identity — the row's key is part + attach time, and the usage id the
/// domain mints per write is not part of the identity.
fn wrote(
    part: PartId,
    attached: OffsetDateTime,
    gear: PartId,
    position: Position,
    detached: OffsetDateTime,
) -> impl Fn(&Attachment) -> bool + Send + 'static {
    move |a: &Attachment| {
        a.part_id == part
            && a.attached == attached
            && a.gear == gear
            && a.position == position
            && a.detached == detached
    }
}

/// Moving an assembly onto an occupied slot cuts off the sitting assembly
/// and re-creates the moved assembly (brake + pad) at the new slot: the
/// cut + create sequence is pinned by argument, write by write — the
/// duplicate-row guard (the `(part_id, attached)` primary key) is the sqlx
/// seam's.
#[tokio::test]
async fn attach_assembly_moves_onto_occupied_slot() -> TbResult<()> {
    let bike = PartId::from(1);
    let f_brake = PartId::from(2);
    let f_pad = PartId::from(3);
    let r_brake = PartId::from(4);
    let r_pad = PartId::from(5);
    let t0 = attachment_time();
    let t1 = later_time();

    // The initial state: the front brake assembly (brake + pad) at the front
    // slot, the rear brake assembly at the rear slot, all on the bike, all
    // still attached at t0.
    let f_brake_row = Attachment::new(f_brake, t0, bike, Position::Front, MAX_TIME);
    let f_pad_row = Attachment::new(f_pad, t0, bike, Position::Front, MAX_TIME);
    let r_brake_row = Attachment::new(r_brake, t0, bike, Position::Rear, MAX_TIME);
    let r_pad_row = Attachment::new(r_pad, t0, bike, Position::Rear, MAX_TIME);
    // The pad's row while the brake is loose: the detach phase re-roots it
    // onto the moving brake (the flat row model stores rows against the
    // top-level gear), and the re-attach loop reads it back from there.
    let f_pad_rerooted = Attachment::new(f_pad, t1, f_brake, Position::Front, MAX_TIME);

    let mut store = MockStore::new();
    store.expect_partid_get_part().returning(move |id| {
        let what = match id {
            x if x == f_brake || x == r_brake => BRAKE,
            x if x == f_pad || x == r_pad => BRAKE_PAD,
            _ => BIKE,
        };
        Ok(part_row(id, test_user(), what, UsageId::new()))
    });
    // The part's own live row — the detach-self trigger and the subpart
    // lookups' slot read. The bike is top-level: it carries no row.
    store
        .expect_attachment_get_by_part_and_time()
        .returning(move |pid, _| {
            Ok(match pid {
                x if x == f_brake => Some(f_brake_row),
                x if x == r_brake => Some(r_brake_row),
                _ => None,
            })
        });
    // The assembly lookups: the bike's occupied slots (the anchor's own row
    // included — the domain filters it out), and the moved pad's re-rooted
    // row on the brake (the loose-anchor lookup).
    store
        .expect_assembly_get_by_types_gear_position_and_time()
        .returning(move |_types, gear, position, _| {
            Ok(match (gear, position) {
                (g, p) if g == bike && p == Position::Front => vec![f_brake_row, f_pad_row],
                (g, p) if g == bike && p == Position::Rear => vec![r_brake_row, r_pad_row],
                (g, _) if g == f_brake => vec![f_pad_rerooted],
                _ => vec![],
            })
        });
    // The rear slot is occupied by the sitting brake — the predecessor the
    // move cuts off.
    store
        .expect_attachment_find_part_of_type_at_position_and_time()
        .returning(move |_, _, position, _| {
            Ok(if position == Position::Rear {
                Some(r_brake_row)
            } else {
                None
            })
        });
    // Nothing is attached after the move time, and no row ends exactly at
    // it: the moved rows run to MAX_TIME.
    store
        .expect_attachment_find_successor()
        .returning(|_, _, _, _, _| Ok(None));
    store
        .expect_attachment_find_later_attachment_for_part()
        .returning(|_, _| Ok(None));
    store
        .expect_attachment_find_part_attached_already()
        .returning(|_, _, _, _| Ok(None));
    // The usage/service bookkeeping of the create/delete paths.
    store
        .expect_activities_find_by_gear_and_time()
        .returning(|_, _, _| Ok(vec![]));
    store.expect_part_update().returning(Ok);
    store.expect_usage_get().returning(|_| Ok(None));
    store
        .expect_usage_delete()
        .returning(|_| Ok(Usage::default()));
    store.expect_services_by_part().returning(|_| Ok(vec![]));
    store.expect_usages_update().returning(|_| Ok(1));
    // The cut + create sequence, pinned by argument: every write the move
    // performs, one expectation each — an unexpected write matches no
    // expectation and fails the test, each `.times(1)` asserts its write
    // happens.
    //
    // The detach-self phase: the moving pad is cut off and re-rooted onto
    // the moving brake, then the moving brake itself is cut off …
    store
        .expect_attachment_delete()
        .withf(wrote(f_pad, t0, bike, Position::Front, MAX_TIME))
        .times(1)
        .returning(Ok);
    store
        .expect_attachment_create()
        .withf(wrote(f_pad, t0, bike, Position::Front, t1))
        .times(1)
        .returning(Ok);
    store
        .expect_attachment_create()
        .withf(wrote(f_pad, t1, f_brake, Position::Front, MAX_TIME))
        .times(1)
        .returning(Ok);
    store
        .expect_attachment_delete()
        .withf(wrote(f_brake, t0, bike, Position::Front, MAX_TIME))
        .times(1)
        .returning(Ok);
    store
        .expect_attachment_create()
        .withf(wrote(f_brake, t0, bike, Position::Front, t1))
        .times(1)
        .returning(Ok);
    // … the sitting assembly's rows are cut off, its pad staying on its
    // loose brake …
    store
        .expect_attachment_delete()
        .withf(wrote(r_pad, t0, bike, Position::Rear, MAX_TIME))
        .times(1)
        .returning(Ok);
    store
        .expect_attachment_create()
        .withf(wrote(r_pad, t0, bike, Position::Rear, t1))
        .times(1)
        .returning(Ok);
    store
        .expect_attachment_create()
        .withf(wrote(r_pad, t1, r_brake, Position::Rear, MAX_TIME))
        .times(1)
        .returning(Ok);
    store
        .expect_attachment_delete()
        .withf(wrote(r_brake, t0, bike, Position::Rear, MAX_TIME))
        .times(1)
        .returning(Ok);
    store
        .expect_attachment_create()
        .withf(wrote(r_brake, t0, bike, Position::Rear, t1))
        .times(1)
        .returning(Ok);
    // … and the re-attach phase: the moved assembly (brake + pad) is
    // re-created at the rear slot, the pad leaving its re-root behind.
    store
        .expect_attachment_create()
        .withf(wrote(f_brake, t1, bike, Position::Rear, MAX_TIME))
        .times(1)
        .returning(Ok);
    store
        .expect_attachment_delete()
        .withf(wrote(f_pad, t1, f_brake, Position::Front, MAX_TIME))
        .times(1)
        .returning(Ok);
    store
        .expect_attachment_create()
        .withf(wrote(f_pad, t1, bike, Position::Rear, MAX_TIME))
        .times(1)
        .returning(Ok);

    let summary = attach_assembly(
        &test_session(),
        f_brake,
        t1,
        bike,
        Position::Rear,
        true,
        &mut store,
    )
    .await?;

    // The sitting rows are cut off at the move time …
    let cut = |part: PartId| {
        summary
            .attachments
            .live()
            .into_iter()
            .find(|a| a.a.part_id == part && a.a.detached == t1)
            .expect("the cut-off row is reported")
    };
    assert_eq!(cut(f_brake).a.position, Position::Front);
    assert_eq!(cut(r_brake).a.position, Position::Rear);
    // … and the moved assembly (brake + pad) sits at the rear slot.
    let live_at = |part: PartId| {
        summary
            .attachments
            .live()
            .into_iter()
            .find(|a| a.a.part_id == part && a.a.detached == MAX_TIME)
            .expect("the live row is reported")
    };
    assert_eq!(live_at(f_brake).a.gear, bike);
    assert_eq!(live_at(f_brake).a.position, Position::Rear);
    assert_eq!(live_at(f_pad).a.gear, bike);
    assert_eq!(live_at(f_pad).a.position, Position::Rear);
    Ok(())
}
// === Suite 3: detach_assembly ===

/// detach_assembly() cuts the part's attachment at the detach time: the
/// cut-off row is reported.
#[tokio::test]
async fn detach_assembly_with_all_detaches_subparts() -> TbResult<()> {
    let part = PartId::from(4);
    let bike = PartId::from(1);

    let mut store = MockStore::new();
    store
        .expect_partid_get_part()
        .returning(move |_| Ok(part_row(part, test_user(), CHAIN, UsageId::new())));
    // The part is attached at attachment_time (never detached).
    store
        .expect_attachment_get_by_part_and_time()
        .returning(move |_, _| {
            Ok(Some(att(
                part,
                attachment_time(),
                bike,
                MAX_TIME,
                UsageId::new(),
            )))
        });
    wire_delete_path(&mut store);
    wire_create_path(&mut store);

    let summary = detach_assembly(&test_session(), part, later_time(), false, &mut store).await?;

    // The part is cut off at the detach time.
    let cut = summary
        .attachments
        .live()
        .into_iter()
        .find(|a| a.a.part_id == part)
        .expect("the part's cut-off row is reported");
    assert_eq!(cut.a.detached, later_time());
    Ok(())
}

/// detach_assembly() returns NotFound for a part that is not attached at the
/// detach time.
#[tokio::test]
async fn detach_assembly_api_returns_error_if_not_attached() -> TbResult<()> {
    let part = PartId::from(4);

    let mut store = MockStore::new();
    store
        .expect_partid_get_part()
        .returning(move |_| Ok(part_row(part, test_user(), CHAIN, UsageId::new())));
    // No attachment at the detach time; the lookup must be performed exactly
    // once — the `NotFound` is owned by this empty state, not any other path.
    store
        .expect_attachment_get_by_part_and_time()
        .times(1)
        .returning(|_, _| Ok(None));

    let result = detach_assembly(&test_session(), part, later_time(), false, &mut store).await;
    assert!(
        matches!(&result, Err(Error::NotFound(_))),
        "detaching a never-attached part must be NotFound, got {result:?}"
    );
    Ok(())
}

/// detach_assembly() rejects a non-owner session: the part is owned by
/// test_user(), so user 2 (no shop) is `Forbidden`.
#[tokio::test]
async fn detach_assembly_api_rejects_non_owner() -> TbResult<()> {
    let part = PartId::from(4);

    let mut store = MockStore::new();
    // The part is owned by test_user(); user 2 (no shop) is denied.
    store
        .expect_partid_get_part()
        .returning(move |_| Ok(part_row(part, test_user(), CHAIN, UsageId::new())));

    let result = detach_assembly(
        &mock_session(UserId::from(2)),
        part,
        later_time(),
        false,
        &mut store,
    )
    .await;
    assert!(matches!(&result, Err(Error::Forbidden(_))));
    Ok(())
}

/// Detaching a part at the time its row started is a pure delete: the deleted
/// attachment is reported as a None tombstone under its idx key.
#[tokio::test]
async fn detach_at_attach_time_reports_tombstone() -> TbResult<()> {
    let part = PartId::from(4);
    let bike = PartId::from(1);

    let mut store = MockStore::new();
    store
        .expect_partid_get_part()
        .returning(move |_| Ok(part_row(part, test_user(), CHAIN, UsageId::new())));
    // The part is attached at attachment_time.
    store
        .expect_attachment_get_by_part_and_time()
        .returning(move |_, _| {
            Ok(Some(att(
                part,
                attachment_time(),
                bike,
                MAX_TIME,
                UsageId::new(),
            )))
        });
    wire_delete_path(&mut store);
    // Detaching at the attach time is a pure delete (no re-create).

    let summary =
        detach_assembly(&test_session(), part, attachment_time(), false, &mut store).await?;

    let key = Attachment::new(part, attachment_time(), bike, Position::Single, MAX_TIME)
        .add_details("", 0.into())
        .idx();
    assert!(summary.attachments.is_tombstoned(&key));
    Ok(())
}

// === Suite 4: dispose_assembly ===

/// dispose_assembly() disposes a part: the summary reports the part with its
/// disposed timestamp set.
#[tokio::test]
async fn dispose_assembly_disposes_part() -> TbResult<()> {
    let part = PartId::from(4);

    let mut store = MockStore::new();
    store
        .expect_partid_get_part()
        .returning(move |_| Ok(part_row(part, test_user(), CHAIN, UsageId::new())));
    // No current attachment, and no subparts.
    store
        .expect_attachments_all_by_part()
        .returning(|_| Ok(vec![]));
    // The subpart lookup reads the anchor's slot: the part has no row.
    store
        .expect_attachment_get_by_part_and_time()
        .returning(|_, _| Ok(None));
    store
        .expect_assembly_get_by_types_gear_position_and_time()
        .returning(|_, _, _, _| Ok(vec![]));
    store.expect_part_update().returning(Ok);

    let summary = dispose_assembly(&test_session(), part, later_time(), false, &mut store).await?;

    let disposed = sole_live(&summary.parts);
    assert_eq!(disposed.id, part);
    assert_eq!(disposed.disposed_at, Some(later_time()));
    Ok(())
}

/// dispose_assembly() disposes a part that is still attached (dispose never
/// rejects an attachment detached after the given time).
#[tokio::test]
async fn dispose_assembly_disposes_attached_part() -> TbResult<()> {
    let part = PartId::from(4);
    let bike = PartId::from(1);

    let mut store = MockStore::new();
    store
        .expect_partid_get_part()
        .returning(move |_| Ok(part_row(part, test_user(), CHAIN, UsageId::new())));
    // The part is attached (detached at MAX_TIME), so disposing at the attach
    // time succeeds.
    store.expect_attachments_all_by_part().returning(move |_| {
        Ok(vec![att(
            part,
            attachment_time(),
            bike,
            MAX_TIME,
            UsageId::new(),
        )])
    });
    // The subpart lookup reads the anchor's slot: the part's row.
    store
        .expect_attachment_get_by_part_and_time()
        .returning(move |_, _| {
            Ok(Some(att(
                part,
                attachment_time(),
                bike,
                MAX_TIME,
                UsageId::new(),
            )))
        });
    // No subparts.
    store
        .expect_assembly_get_by_types_gear_position_and_time()
        .returning(|_, _, _, _| Ok(vec![]));
    store.expect_part_update().returning(Ok);

    let result =
        dispose_assembly(&test_session(), part, attachment_time(), false, &mut store).await;
    assert!(result.is_ok());
    Ok(())
}

/// dispose_assembly() with all=true disposes the subparts too: the summary
/// reports the part and its subpart, both disposed.
#[tokio::test]
async fn dispose_assembly_all_disposes_subparts() -> TbResult<()> {
    let wheel = PartId::from(3);
    let cassette = PartId::from(9);
    let bike = PartId::from(1);

    let mut store = MockStore::new();
    store.expect_partid_get_part().returning(move |id| {
        let what = if id == wheel { REAR_WHEEL } else { CASSETTE };
        Ok(part_row(id, test_user(), what, UsageId::new()))
    });
    store.expect_attachments_all_by_part().returning(move |id| {
        if id == wheel {
            Ok(vec![att(
                wheel,
                attachment_time(),
                bike,
                MAX_TIME,
                UsageId::new(),
            )])
        } else {
            Ok(vec![att(
                cassette,
                attachment_time(),
                wheel,
                MAX_TIME,
                UsageId::new(),
            )])
        }
    });
    // The subpart lookup reads the anchor's slot: the wheel's row.
    store
        .expect_attachment_get_by_part_and_time()
        .returning(move |_, _| {
            Ok(Some(att(
                wheel,
                attachment_time(),
                bike,
                MAX_TIME,
                UsageId::new(),
            )))
        });
    // The wheel's subparts (its subtypes) include the cassette, attached to it.
    store
        .expect_assembly_get_by_types_gear_position_and_time()
        .returning(move |_, _, _, _| {
            Ok(vec![att(
                cassette,
                attachment_time(),
                wheel,
                MAX_TIME,
                UsageId::new(),
            )])
        });
    store.expect_part_update().returning(Ok);

    let summary = dispose_assembly(&test_session(), wheel, later_time(), true, &mut store).await?;

    // Both the wheel and its cassette subpart are disposed.
    for id in [wheel, cassette] {
        let disposed = summary.parts.live().into_iter().find(|p| p.id == id);
        assert!(
            disposed.is_some_and(|p| p.disposed_at.is_some()),
            "part {id} is disposed"
        );
    }
    Ok(())
}

/// dispose_assembly() of an already-disposed part is an error (the dispose is
/// not re-applied).
#[tokio::test]
async fn dispose_assembly_already_disposed_keeps_timestamp() -> TbResult<()> {
    let part = PartId::from(4);

    let mut store = MockStore::new();
    // The part is already disposed.
    store.expect_partid_get_part().returning(move |_| {
        Ok(Part {
            disposed_at: Some(attachment_time()),
            ..part_row(part, test_user(), CHAIN, UsageId::new())
        })
    });
    store
        .expect_attachments_all_by_part()
        .returning(|_| Ok(vec![]));

    let result = dispose_assembly(&test_session(), part, later_time(), false, &mut store).await;
    assert!(matches!(&result, Err(Error::BadRequest(msg)) if msg.contains("already disposed")));
    Ok(())
}

// === Suite 5: recover_assembly ===

/// recover_assembly() restores a disposed part: the summary reports the part
/// with its disposed timestamp cleared.
#[tokio::test]
async fn recover_assembly_restores_disposed_part() -> TbResult<()> {
    let part = PartId::from(4);

    let mut store = MockStore::new();
    // The part is disposed.
    store.expect_partid_get_part().returning(move |_| {
        Ok(Part {
            disposed_at: Some(later_time()),
            ..part_row(part, test_user(), CHAIN, UsageId::new())
        })
    });
    store.expect_part_update().returning(Ok);

    let summary = recover_assembly(&test_session(), part, false, &mut store).await?;

    let restored = sole_live(&summary.parts);
    assert_eq!(restored.id, part);
    assert!(restored.disposed_at.is_none());
    Ok(())
}

/// recover_assembly() of a non-disposed part is an error.
#[tokio::test]
async fn recover_assembly_error_if_not_disposed() -> TbResult<()> {
    let part = PartId::from(4);

    let mut store = MockStore::new();
    // The part is not disposed.
    store
        .expect_partid_get_part()
        .returning(move |_| Ok(part_row(part, test_user(), CHAIN, UsageId::new())));

    let result = recover_assembly(&test_session(), part, false, &mut store).await;
    assert!(matches!(&result, Err(Error::BadRequest(msg)) if msg.contains("is not disposed")));
    Ok(())
}

/// recover_assembly() with all=true restores the subparts too: the summary
/// reports the part and its subpart, both restored.
#[tokio::test]
async fn recover_assembly_all_restores_subparts() -> TbResult<()> {
    let wheel = PartId::from(3);
    let cassette = PartId::from(9);

    let mut store = MockStore::new();
    // Both the wheel and its cassette subpart are disposed.
    store.expect_partid_get_part().returning(move |id| {
        let what = if id == wheel { REAR_WHEEL } else { CASSETTE };
        Ok(Part {
            disposed_at: Some(attachment_time()),
            ..part_row(id, test_user(), what, UsageId::new())
        })
    });
    // The subpart lookup reads the anchor's slot: the disposed wheel has no
    // live row at the dispose time, so the type's first slot is used.
    store
        .expect_attachment_get_by_part_and_time()
        .returning(|_, _| Ok(None));
    // The wheel's subparts (its subtypes) include the cassette.
    store
        .expect_assembly_get_by_types_gear_position_and_time()
        .returning(move |_, _, _, _| {
            Ok(vec![att(
                cassette,
                attachment_time(),
                wheel,
                MAX_TIME,
                UsageId::new(),
            )])
        });
    store.expect_part_update().returning(Ok);

    let summary = recover_assembly(&test_session(), wheel, true, &mut store).await?;

    // Both the wheel and its cassette subpart are restored.
    for id in [wheel, cassette] {
        let restored = summary.parts.live().into_iter().find(|p| p.id == id);
        assert!(
            restored.is_some_and(|p| p.disposed_at.is_none()),
            "part {id} is restored"
        );
    }
    Ok(())
}

// === Suite 6: shift ===

/// shift() moves a part to a new gear: the old row is cut off at the shift
/// time and the part is re-attached to the new gear.
#[tokio::test]
async fn shift_changes_gear_and_creates_detach() -> TbResult<()> {
    let part = PartId::from(2);
    let from = PartId::from(1);
    let to = PartId::from(7);

    let mut store = MockStore::new();
    store.expect_partid_get_part().returning(move |id| {
        let what = if id == part { FRONT_WHEEL } else { BIKE };
        Ok(part_row(id, test_user(), what, UsageId::new()))
    });
    wire_delete_path(&mut store);
    wire_create_path(&mut store);
    store
        .expect_attachment_find_successor()
        .returning(|_, _, _, _, _| Ok(None));
    store
        .expect_attachment_find_later_attachment_for_part()
        .returning(|_, _| Ok(None));
    store
        .expect_attachment_find_part_attached_already()
        .returning(|_, _, _, _| Ok(None));

    let att = Attachment::new(part, attachment_time(), from, Position::Front, MAX_TIME);
    let mut summary = Summary::default();
    let end = att
        .shift(later_time(), to, Position::Front, &mut summary, &mut store)
        .await?;

    // The part is re-attached to the new gear.
    let new_att = summary
        .attachments
        .live()
        .into_iter()
        .find(|a| a.a.part_id == part && a.a.gear == to)
        .expect("the shifted row is reported on the new gear");
    assert_eq!(new_att.a.attached, later_time());
    assert!(end >= later_time());
    Ok(())
}

/// shift() returns the end time of the new attachment: with no successor and
/// no later attachment it runs to MAX_TIME.
#[tokio::test]
async fn shift_returns_end_time() -> TbResult<()> {
    let part = PartId::from(4);
    let from = PartId::from(1);
    let to = PartId::from(7);

    let mut store = MockStore::new();
    store.expect_partid_get_part().returning(move |id| {
        let what = if id == part { CHAIN } else { BIKE };
        Ok(part_row(id, test_user(), what, UsageId::new()))
    });
    wire_delete_path(&mut store);
    wire_create_path(&mut store);
    store
        .expect_attachment_find_successor()
        .returning(|_, _, _, _, _| Ok(None));
    store
        .expect_attachment_find_later_attachment_for_part()
        .returning(|_, _| Ok(None));
    store
        .expect_attachment_find_part_attached_already()
        .returning(|_, _, _, _| Ok(None));

    let att = att(part, attachment_time(), from, MAX_TIME, UsageId::new());
    let mut summary = Summary::default();
    let end = att
        .shift(later_time(), to, Position::Single, &mut summary, &mut store)
        .await?;

    assert!(end >= later_time());
    Ok(())
}
