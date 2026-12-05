use super::*;
use crate::Error;

#[test]
fn part_type_all_ordered_nonempty() {
    let types = PartType::all_ordered();
    // The development-only light and bulb types (the position machinery's
    // proof types) are present in debug builds and absent in release. Id 8 is
    // unassigned (a gap), not counted.
    let expected = if cfg!(debug_assertions) { 30 } else { 28 };
    assert_eq!(types.len(), expected);
}

#[test]
fn part_type_all_ordered_sorted_by_id() {
    let types = PartType::all_ordered();
    for w in types.windows(2) {
        assert!(w[0].id < w[1].id, "expected {} < {}", w[0].id, w[1].id);
    }
}

#[test]
fn parttypeid_get_valid() {
    let bike = PartTypeId::from_id(1).get().unwrap();
    assert_eq!(bike.name, "Bike");
    assert_eq!(bike.id, PartTypeId::from_id(1));
}

#[test]
fn parttypeid_get_invalid() {
    let err = PartTypeId::from_id(999).get().unwrap_err();
    assert!(matches!(err, Error::NotFound(_)));
}

/// The development-only light type (id 21): a positioned type that proves
/// the position machinery end to end — present in debug builds, absent in
/// release, declaring front and rear.
#[cfg(debug_assertions)]
#[test]
fn light_type_is_positioned() {
    let light = PartTypeId::from_id(21).get().unwrap();
    assert_eq!(light.name, "light");
    assert_eq!(light.main, PartTypeId::from_id(1));
    assert_eq!(light.hooks, vec![PartTypeId::from_id(1)]);
    assert_eq!(light.positions, vec![Position::Front, Position::Rear]);
}

/// The light type is development-only: it is not part of the registry in
/// release builds, so end users never see it.
#[cfg(not(debug_assertions))]
#[test]
fn light_type_absent_in_release() {
    let err = PartTypeId::from_id(21).get().unwrap_err();
    assert!(matches!(err, Error::NotFound(_)));
}

/// The development-only bulb type (id 22): a positioned sub-part of the light
/// that proves the assembly (sub-part inheritance) machinery — present in
/// debug builds, absent in release, declaring front and rear, hooking onto
/// the light.
#[cfg(debug_assertions)]
#[test]
fn bulb_type_is_positioned() {
    let bulb = PartTypeId::from_id(22).get().unwrap();
    assert_eq!(bulb.name, "bulb");
    assert_eq!(bulb.main, PartTypeId::from_id(1));
    assert_eq!(bulb.hooks, vec![PartTypeId::from_id(21)]);
    assert_eq!(bulb.positions, vec![Position::Front, Position::Rear]);
}

/// The bulb type is development-only: it is not part of the registry in
/// release builds, so end users never see it.
#[cfg(not(debug_assertions))]
#[test]
fn bulb_type_absent_in_release() {
    let err = PartTypeId::from_id(22).get().unwrap_err();
    assert!(matches!(err, Error::NotFound(_)));
}

/// The brake is a single positioned part type (id 7): front/rear is a
/// mounting position, not a separate type.
#[test]
fn brake_type_is_positioned() {
    let brake = PartTypeId::from_id(7).get().unwrap();
    assert_eq!(brake.name, "brake");
    assert_eq!(brake.main, PartTypeId::from_id(1));
    assert_eq!(brake.hooks, vec![PartTypeId::from_id(1)]);
    assert_eq!(brake.positions, vec![Position::Front, Position::Rear]);
}

/// The brake pad is a positioned sub-type (id 6) that mounts on the single
/// brake type (id 7) and inherits its position.
#[test]
fn brake_pad_type_is_positioned_on_brake() {
    let pad = PartTypeId::from_id(6).get().unwrap();
    assert_eq!(pad.name, "brake pad");
    assert_eq!(pad.main, PartTypeId::from_id(1));
    assert_eq!(pad.hooks, vec![PartTypeId::from_id(7)]);
    assert_eq!(pad.positions, vec![Position::Front, Position::Rear]);
}

/// Id 8 is unassigned: no part type resolves to it.
#[test]
fn rear_brake_type_is_retired() {
    let err = PartTypeId::from_id(8).get().unwrap_err();
    assert!(matches!(err, Error::NotFound(_)));
}

/// The tire (id 3) and the brake rotor (id 15) are positioned on the wheels:
/// both sides, hooking onto the wheel types.
#[test]
fn tire_and_rotor_are_positioned_on_wheels() {
    let tire = PartTypeId::from_id(3).get().unwrap();
    assert_eq!(
        tire.hooks,
        vec![PartTypeId::from_id(2), PartTypeId::from_id(5)]
    );
    assert_eq!(tire.positions, vec![Position::Front, Position::Rear]);

    let rotor = PartTypeId::from_id(15).get().unwrap();
    assert_eq!(
        rotor.hooks,
        vec![PartTypeId::from_id(2), PartTypeId::from_id(5)]
    );
    assert_eq!(rotor.positions, vec![Position::Front, Position::Rear]);
}

/// Every type declares its slot set: a wheel its side (front wheel [front],
/// rear wheel [rear]), a tire or brake rotor both sides, a cassette [rear],
/// a light or bulb (debug builds) both sides, every other type [single].
#[test]
fn every_type_declares_its_slot_set() {
    for t in PartType::all_ordered() {
        let expected = match i32::from(t.id) {
            2 => vec![Position::Front],
            5 | 9 => vec![Position::Rear],
            3 | 6 | 7 | 15 | 21 if cfg!(debug_assertions) => vec![Position::Front, Position::Rear],
            22 if cfg!(debug_assertions) => vec![Position::Front, Position::Rear],
            _ => vec![Position::Single],
        };
        assert_eq!(t.positions, expected, "type {} ({}) slot set", t.id, t.name);
    }
}

/// The registry invariant: for every type, the (parent type, slot) pairs
/// across its hook list are unique — no slot is admitted by two parents, so
/// the parent of any row is unambiguous. A parent admits a slot when its own
/// slot set contains it, or when the parent is single (a single parent lets
/// the child choose from the child's own set).
#[test]
fn registry_hook_list_parent_slot_pairs_are_unique() {
    for t in PartType::all_ordered() {
        let mut seen: Vec<(PartTypeId, Position)> = Vec::new();
        for slot in &t.positions {
            for parent in &t.hooks {
                let parent_type = parent.get().expect("registry type");
                let admits = parent_type.positions.contains(slot)
                    || parent_type.positions == [Position::Single];
                if admits {
                    let pair = (*parent, *slot);
                    assert!(
                        !seen.contains(&pair),
                        "type {} ({}) admits slot {slot} through two parents",
                        t.id,
                        t.name
                    );
                    seen.push(pair);
                }
            }
        }
    }
}

/// `parent_at()` resolves the unique parent of a part type at a slot: the
/// front tire's parent is the front wheel, the rear tire's the rear wheel,
/// the cassette's the rear wheel, and a single-slot parent (the bike) lets
/// the child choose its slot.
#[test]
fn parent_at_resolves_the_unique_parent() {
    assert_eq!(
        PartTypeId::from_id(3).parent_at(Position::Front).unwrap(),
        PartTypeId::from_id(2),
        "front tire -> front wheel"
    );
    assert_eq!(
        PartTypeId::from_id(3).parent_at(Position::Rear).unwrap(),
        PartTypeId::from_id(5),
        "rear tire -> rear wheel"
    );
    assert_eq!(
        PartTypeId::from_id(9).parent_at(Position::Rear).unwrap(),
        PartTypeId::from_id(5),
        "cassette -> rear wheel"
    );
    assert_eq!(
        PartTypeId::from_id(4).parent_at(Position::Single).unwrap(),
        PartTypeId::from_id(1),
        "chain -> bike"
    );
    assert_eq!(
        PartTypeId::from_id(7).parent_at(Position::Front).unwrap(),
        PartTypeId::from_id(1),
        "front brake -> bike (a single parent lets the child choose)"
    );
}

#[test]
fn parttypeid_is_main_bike() {
    assert!(PartTypeId::from_id(1).is_main().unwrap());
}

#[test]
fn parttypeid_is_main_shoe() {
    assert!(PartTypeId::from_id(301).is_main().unwrap());
}

#[test]
fn parttypeid_is_main_chain() {
    assert!(!PartTypeId::from_id(4).is_main().unwrap());
}

#[test]
fn parttypeid_is_main_invalid() {
    assert!(PartTypeId::from_id(999).is_main().is_err());
}

#[test]
fn parttypeid_subtypes_bike() {
    let subs = PartTypeId::from_id(1).subtypes();
    assert!(subs.contains(&PartTypeId::from_id(4)));
    assert!(subs.contains(&PartTypeId::from_id(3)));
    assert!(subs.contains(&PartTypeId::from_id(2)));
    assert!(subs.contains(&PartTypeId::from_id(11)));
    assert!(subs.contains(&PartTypeId::from_id(14)));
    assert!(subs.contains(&PartTypeId::from_id(1)));
}

#[test]
fn parttypeid_subtypes_tire_only_self() {
    let subs = PartTypeId::from_id(3).subtypes();
    assert_eq!(subs, vec![PartTypeId::from_id(3)]);
}

#[test]
fn parttypeid_subtypes_shoe_includes_binding() {
    let subs = PartTypeId::from_id(302).subtypes();
    assert!(subs.contains(&PartTypeId::from_id(309)));
}

#[test]
fn parttypeid_act_types_bike() {
    let acts = PartTypeId::from_id(1).act_types();
    assert_eq!(
        acts,
        vec![
            ActTypeId::from(1),
            ActTypeId::from(5),
            ActTypeId::from(9),
            ActTypeId::from(11),
            ActTypeId::from(12),
            ActTypeId::from(13)
        ]
    );
}

#[test]
fn parttypeid_act_types_shoe() {
    let acts = PartTypeId::from_id(301).act_types();
    assert_eq!(
        acts,
        vec![ActTypeId::from(3), ActTypeId::from(4), ActTypeId::from(8)]
    );
}

#[test]
fn activitytype_all_ordered_nonempty() {
    let acts = ActivityType::all_ordered();
    assert_eq!(acts.len(), 14);
}

#[test]
fn icu_only_activity_types_present() {
    // The icu-only cycling subtypes (spec #764): 11–13, all gear_type 1.
    for (id, name) in [
        (11, "Mountain Bike Ride"),
        (12, "Gravel Ride"),
        (13, "Cyclocross"),
    ] {
        let t = ActivityType::all_ordered()
            .into_iter()
            .find(|a| a.id == ActTypeId::from(id))
            .unwrap_or_else(|| panic!("missing activity type {id}"));
        assert_eq!(t.name, name);
        assert_eq!(t.gear_type, PartTypeId::from_id(1));
    }
}
