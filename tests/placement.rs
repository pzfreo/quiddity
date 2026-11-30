//! Where features sit ([`quiddity::placement`]), the facts specify-core's revision report
//! (`src/revision.rs` `locate`) worked out from record positions, on real parts.

#[path = "common/references.rs"]
mod common;

use quiddity::correspondence::recognise;
use quiddity::placement::{Placement, placements};
use quiddity::read_step_file;

fn placed(path: &str) -> Vec<Placement> {
    let part = read_step_file(&common::fixtures().join(path)).unwrap();
    placements(&part, &recognise(&part))
}

fn of<'a>(all: &'a [Placement], id: &str) -> &'a Placement {
    all.iter().find(|p| p.record == id).unwrap()
}

/// The sides of its solid's box a hole reaches, through its mouth chamfer too; a counterbored
/// hole whose bore runs the plate's full thickness is through (Specify read it as on +Z only,
/// from its location and the counterbore's depth). A through hole in a flange thinner than
/// the housing reaches one side. In an assembly each solid is measured alone: the base's and
/// the cover's holes each run through their own solid. From the corpus, when present: CTC-02's
/// holes open on its top plane at z = 40, which its tilted bores' snapped top edges once stood
/// 0.0021 mm (2.1 µm) above, and CTC-01's notch runs along Z, the axis it publishes.
#[test]
fn a_hole_opens_on_the_box_sides_its_faces_reach() {
    let spindle = placed("specify/spindle-sample.step.gz");
    let hole = of(&spindle, "holes/0");
    assert_eq!(hole.part_axis, Some(2));
    assert_eq!(hole.opens_on, vec![[0.0, 0.0, 1.0]]);
    assert!(!hole.through);
    let plate = placed("specify/general_locations_plate.step.gz");
    let bore = of(&plate, "holes/3");
    assert_eq!(bore.opens_on, vec![[0.0, 0.0, 1.0], [0.0, 0.0, -1.0]]);
    assert!(bore.through);
    if let Some(corpus) = common::corpus_dir() {
        let part = read_step_file(&corpus.join("nist/nist_ctc_02_asme1_rc.stp")).unwrap();
        let ctc = placements(&part, &recognise(&part));
        assert!(of(&ctc, "holes/35").opens_on.contains(&[0.0, 0.0, 1.0]));
        let part = read_step_file(&corpus.join("nist/nist_ctc_01_asme1_rd.stp")).unwrap();
        let ctc = placements(&part, &recognise(&part));
        assert_eq!(of(&ctc, "rectangular_through_notches/0").part_axis, Some(2));
    }
    // A record with no cylinder face runs along the axis it publishes (a channel's `long_axis`).
    let channels = placed("golden_open_channels.step");
    assert_eq!(of(&channels, "channels/0").part_axis, Some(0));
    // A pattern's published direction is its pitch or pattern axis, not a feature's.
    let slots = placed("golden_straight_and_obround_slots.step");
    assert_eq!(of(&slots, "slot_patterns/0").part_axis, None);
    let stock = placed("golden_polygonal_stock.step");
    assert!(of(&stock, "circular_face_patterns/0").axis.is_none());
    let housing = placed("stock_envelope_housing.step.gz");
    let flange = of(&housing, "holes/0");
    assert_eq!(flange.opens_on, vec![[0.0, 0.0, -1.0]]);
    assert!(!flange.through);
    let stack = placed("stack.step");
    for id in ["holes/3", "holes/8"] {
        assert!(of(&stack, id).through, "{id}");
    }
}

/// The shaft's end holes lie in its Ø8 boss, on its axis (exactly X). In an assembly, holes
/// of other solids on the same line are not coaxial with it: the base's hole, the cover's hole
/// above it and the pin through both are not coaxial with each other (the pin's own steps
/// are).
#[test]
fn a_hole_inside_a_boss_has_it_as_host() {
    let shaft = placed("specify/GRM-02_shaft.step.gz");
    for id in ["holes/0", "holes/1"] {
        let hole = of(&shaft, id);
        assert_eq!(hole.hosts, ["bosses/0"], "{id}");
        assert!(hole.coaxial_with.iter().any(|c| c == "bosses/0"), "{id}");
    }
    let boss = of(&shaft, "bosses/0");
    assert!(boss.hosts.is_empty());
    assert_eq!(boss.axis.unwrap().direction, [1.0, 0.0, 0.0]);
    let stack = placed("stack.step");
    for id in ["holes/3", "holes/8"] {
        assert!(of(&stack, id).coaxial_with.is_empty(), "{id}");
    }
    let pin = &of(&stack, "turned_steps/0").coaxial_with;
    assert!(
        !pin.is_empty() && !pin.iter().any(|c| c.starts_with("holes/")),
        "{pin:?}"
    );
}

/// The round on a boss's top edge shares an edge with the boss's cylinder.
#[test]
fn a_fillet_rounds_the_boss_it_meets() {
    let part = placed("top_round_boss4.step.gz");
    assert_eq!(of(&part, "fillets/0").rounds, ["bosses/0"]);
    assert!(of(&part, "bosses/0").rounds.is_empty());
}
