//! Cylinder mates and planar contacts ([`quiddity::mates`]) on Specify's assemblies, against
//! specify-core 9963b6df `tests/mates.rs`: `tests/fixtures/stack.step` (its `stack.step`: a base,
//! a cover on it and a pin through the cover) and `tests/fixtures/specify/assembly.step.gz` (a
//! plate with one pin part placed twice), and its plate alone.

#[path = "common/references.rs"]
mod common;

use std::f64::consts::PI;

use quiddity::Part;
use quiddity::kernel::measure;
use quiddity::kernel::step::{Placement, StepFile};
use quiddity::mates::{CylinderMate, cylinder_mates, planar_contacts};

const BASE: usize = 0;
const COVER: usize = 1;
const PIN: usize = 2;

/// The file's parts, named, each with its placements.
fn assembly(name: &str) -> Vec<(String, Part, Vec<Placement>)> {
    let bytes = quiddity::kernel::step::decode_step_file_bytes(
        std::path::Path::new(name),
        std::fs::read(common::fixtures().join(name)).unwrap(),
    )
    .unwrap();
    let file = StepFile::read(&bytes).unwrap();
    file.parts
        .iter()
        .enumerate()
        .map(|(i, def)| {
            (
                def.name.clone(),
                file.part(i).unwrap(),
                def.placements.iter().map(|p| p.placement).collect(),
            )
        })
        .collect()
}

fn placed(parts: &[(String, Part, Vec<Placement>)]) -> Vec<(&Part, &[Placement])> {
    parts.iter().map(|(_, p, at)| (p, at.as_slice())).collect()
}

/// The mates of `part`'s faces, from its side: (its diameter, its bore, the other part, the
/// other's diameter, the other's bore).
fn seen_from(mates: &[CylinderMate], part: usize) -> Vec<(f64, bool, usize, f64, bool)> {
    let mut out = Vec::new();
    for m in mates {
        if m.a.part == part {
            out.push((m.diameters[0], m.bore_a, m.b.part, m.diameters[1], m.bore_b));
        }
        if m.b.part == part {
            out.push((m.diameters[1], m.bore_b, m.a.part, m.diameters[0], m.bore_a));
        }
    }
    out
}

#[test]
fn the_stack_mates_and_contacts_are_specify_s() {
    let parts = assembly("stack.step");
    assert_eq!(
        parts.iter().map(|p| p.0.as_str()).collect::<Vec<_>>(),
        ["base", "cover", "pin"]
    );
    let placed = placed(&parts);
    let mates = cylinder_mates(&placed);
    let near = |a: f64, b: f64| (a - b).abs() < 1e-6;

    // a_screw_through_a_clearance_hole_into_a_tap_drill: each Ø4.2 tap drill of the base lines
    // up with a Ø5.5 clearance hole of the cover, both bores.
    let base = seen_from(&mates, BASE);
    let drills: Vec<_> = base.iter().filter(|m| near(m.0, 4.2)).collect();
    assert!(!drills.is_empty());
    assert!(
        drills
            .iter()
            .all(|m| m.1 && m.2 == COVER && near(m.3, 5.5) && m.4),
        "{drills:?}"
    );
    // a_pin_in_its_bores_is_a_fit_on_both: the Ø8 bores of base and cover take the Ø8 pin.
    for part in [BASE, COVER] {
        let bores: Vec<_> = seen_from(&mates, part)
            .into_iter()
            .filter(|m| near(m.0, 8.0))
            .collect();
        assert!(
            bores
                .iter()
                .any(|m| m.1 && m.2 == PIN && near(m.3, 8.0) && !m.4),
            "{bores:?}"
        );
    }
    // mates_are_by_face: the pin's Ø8 shaft meets only bores of its own size (h6, one value).
    let pin = seen_from(&mates, PIN);
    let shaft: Vec<_> = pin.iter().filter(|m| near(m.0, 8.0)).collect();
    assert!(!shaft.is_empty());
    assert!(
        shaft.iter().all(|m| !m.1 && m.4 && near(m.3, 8.0)),
        "{shaft:?}"
    );

    // the_stacks_contact_areas_are_the_exact_areas: the base's top on the cover's underside,
    // and the pin's Ø10 head on the cover's top round its Ø8 hole; nothing refused.
    let (contacts, refused) = planar_contacts(&placed);
    assert!(refused.is_empty(), "{refused:?}");
    let plate = 2400.0 - 4.0 * PI * 2.75f64.powi(2) - PI * 16.0;
    let annulus = PI * (25.0 - 16.0);
    assert_eq!(contacts.len(), 2, "{contacts:?}");
    let between = |x: usize, y: usize| {
        contacts
            .iter()
            .find(|c| (c.a.part, c.b.part) == (x, y))
            .unwrap_or_else(|| panic!("{x}-{y}: {contacts:?}"))
    };
    let underside = between(BASE, COVER);
    assert!(
        (underside.area - plate).abs() <= 5e-4,
        "{underside:?} {plate}"
    );
    assert!((between(COVER, PIN).area - annulus).abs() <= 5e-4);
    // datum_a_is_the_face_where_the_part_meets_another: the cover's largest contact is the one
    // with the base, on a face that faces down.
    let normal = measure::plane(&parts[COVER].1, underside.b.face)
        .unwrap()
        .normal;
    let at = &parts[COVER].2[underside.b.instance];
    let z = at[2][0] * normal[0] + at[2][1] * normal[1] + at[2][2] * normal[2];
    assert!(z < 0.0, "the cover's datum A faces down");
}

#[test]
fn each_instance_of_a_part_is_placed() {
    let parts = assembly("specify/assembly.step.gz");
    assert_eq!(parts[1].2.len(), 2);
    let (contacts, refused) = planar_contacts(&placed(&parts));
    assert!(refused.is_empty(), "{refused:?}");
    // The plate meets each pin's end, a Ø6 disc.
    assert_eq!(contacts.len(), 2, "{contacts:?}");
    let mut instances: Vec<usize> = contacts.iter().map(|c| c.b.instance).collect();
    instances.sort_unstable();
    assert_eq!(instances, [0, 1]);
    for c in &contacts {
        assert_eq!((c.a.part, c.b.part), (0, 1));
        assert!((c.area - 9.0 * PI).abs() <= 1.5e-3, "{c:?}");
    }
}

#[test]
fn a_part_alone_has_no_mates_or_contacts() {
    let parts = assembly("specify/plate.step.gz");
    assert_eq!(parts.len(), 1);
    assert!(cylinder_mates(&placed(&parts)).is_empty());
    let (contacts, refused) = planar_contacts(&placed(&parts));
    assert!(contacts.is_empty() && refused.is_empty());
}
