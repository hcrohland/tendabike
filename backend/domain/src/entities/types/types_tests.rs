use super::*;
use crate::Error;

#[test]
fn part_type_all_ordered_nonempty() {
    let types = PartType::all_ordered();
    // The development-only light and bulb types (the position machinery's
    // proof types) are present in debug builds and absent in release.
    let expected = if cfg!(debug_assertions) { 31 } else { 29 };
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

/// Only the light and bulb types are positioned: every other type declares
/// no positions.
#[test]
fn only_light_and_bulb_are_positioned() {
    for t in PartType::all_ordered() {
        let positioned = !t.positions.is_empty();
        if cfg!(debug_assertions) {
            assert_eq!(
                positioned,
                t.id == PartTypeId::from_id(21) || t.id == PartTypeId::from_id(22),
                "type {} ({})",
                t.id,
                t.name
            );
        } else {
            assert!(!positioned, "type {} ({}) declares positions", t.id, t.name);
        }
    }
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
