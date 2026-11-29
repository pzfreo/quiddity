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

/// The sides of the box a hole reaches, through its mouth chamfer too; a counterbored hole
/// whose bore runs the plate's full thickness is through (Specify read it as on +Z only, from
/// its location and the counterbore's depth).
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
}

/// The shaft's end holes lie in its Ø8 boss, on its axis.
#[test]
fn a_hole_inside_a_boss_has_it_as_host() {
    let shaft = placed("specify/GRM-02_shaft.step.gz");
    for id in ["holes/0", "holes/1"] {
        let hole = of(&shaft, id);
        assert_eq!(hole.hosts, ["bosses/0"], "{id}");
        assert!(hole.coaxial_with.iter().any(|c| c == "bosses/0"), "{id}");
    }
    assert!(of(&shaft, "bosses/0").hosts.is_empty());
}

/// The round on a boss's top edge shares an edge with the boss's cylinder.
#[test]
fn a_fillet_rounds_the_boss_it_meets() {
    let part = placed("top_round_boss4.step.gz");
    assert_eq!(of(&part, "fillets/0").rounds, ["bosses/0"]);
    assert!(of(&part, "bosses/0").rounds.is_empty());
}
