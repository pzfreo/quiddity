//! What is published of a face whose mass is refused, whichever check refuses it and whichever
//! way it is asked, and what the inside still reads.
use super::shapes::*;
use super::*;
use crate::geom::Frame;
use crate::step::Placement;
use std::f64::consts::{PI, TAU};

/// A closed solid, some of its faces refused by one check and the others sound.
struct Case {
    reason: &'static str,
    part: Part,
    refused: Vec<usize>,
}

/// A quarter of a ring, its torus face's sense turned: it says the other three quarters.
fn turned_ring() -> Part {
    let mut s = Shell::default();
    let across = |a: f64| {
        let (sin, cos) = a.sin_cos();
        let origin = [3. * cos, 3. * sin, 0.];
        Frame::new(origin, [cos, sin, 0.], [0., 0., 1.], [sin, -cos, 0.])
    };
    let rims = [0., 0.5 * PI].map(|a| {
        let frame = across(a);
        s.edge(Curve::Circle { frame, radius: 1. }, 0., TAU)
    });
    let ring = Surface::Torus {
        frame: upright([0.; 3]),
        major: 3.,
        minor: 1.,
    };
    s.face(ring, vec![vec![(rims[0], false), (rims[1], true)]]);
    s.faces[0].reversed = true;
    let start = across(0.);
    s.face(Surface::Plane { frame: start }, vec![vec![(rims[0], true)]]);
    let end = across(0.5 * PI);
    let out = Frame::new(end.origin, end.y, end.x, geom::scale(end.z, -1.));
    s.face(Surface::Plane { frame: out }, vec![vec![(rims[1], false)]]);
    s.build()
}

/// A disk with two bores that overlap, or do not, given a height.
fn bored(apart: f64) -> Part {
    let mut s = Shell::default();
    let mut circle = |x: f64, radius: f64| {
        let frame = upright([x, 0., 0.]);
        s.edge(Curve::Circle { frame, radius }, 0., TAU)
    };
    let (rim, bores) = (circle(0., 5.), [circle(0., 1.), circle(apart, 1.)]);
    let loops = vec![
        vec![(rim, true)],
        vec![(bores[0], false)],
        vec![(bores[1], false)],
    ];
    s.face(
        Surface::Plane {
            frame: upright([0.; 3]),
        },
        loops,
    );
    crate::sweep::extrude_face(&s.build(), 0, [0.; 3], [0., 0., 4.]).unwrap()
}

/// Two blocks with a fin whose skin the walk loses: one of even legs, whose edges bound far more
/// than is left, and one of uneven legs, whose edges bound just that.
fn lost_skins() -> [(&'static str, Part); 2] {
    [
        ("belied", finned(0.05, 0., [0., 0., 1e-3])),
        ("witness", finned(0.04, 2., [0., -1e-3, 0.])),
    ]
}

fn cases() -> Vec<Case> {
    let case = |reason, part, refused: &[usize]| Case {
        reason,
        part,
        refused: refused.to_vec(),
    };
    let mut cases = vec![
        case("side net", turned_ring(), &[0]),
        case("overlap", bored(1.5), &[0, 1]),
    ];
    let lost = lost_skins();
    cases.extend(lost.map(|(reason, part)| case(reason, part, &[0])));
    // Two that the edges alone betray: their surface is a micron off them all, so no point on an
    // edge speaks. A face of several loops is not judged by them until it is asked for.
    let (legs, gap) = ([100., 0.05], 0.05);
    let raised = |mut part: Part| {
        let base = 25. - 0.5 * gap + 1e-3;
        part.faces[0].surface = skin(legs, gap, base, [20., 0.]);
        part.fresh_copy()
    };
    let finned = || finned(gap, legs[1], [0., 0., 1e-3]);
    cases.push(case("belied", raised(finned()), &[0]));
    let part = raised(windowed(finned(), legs, gap));
    assert!(part.raw_face_terms(0).is_some());
    assert!(!part.cache[0].mass.get().unwrap().refused);
    cases.push(case("belied", part, &[0]));
    cases
}

/// The one check that refuses the face.
fn reason(part: &Part, face: usize) -> &'static str {
    let terms = part.raw_face_terms(face).unwrap();
    let mut found = Vec::new();
    if part.net_refused(face) {
        found.push("side net");
    }
    if part.overlap_refused(face) {
        found.push("overlap");
    }
    if part.belies_its_edges(face, terms, &vec![1.; part.faces[face].loops.len()]) {
        found.push("belied");
    } else if part.cache[face].mass.get().unwrap().refused {
        found.push("witness");
    }
    assert_eq!(found.len(), 1, "face {face}: {found:?}");
    found[0]
}

type Publisher = (&'static str, fn(&Part, usize) -> bool);

const OF_A_FACE: [Publisher; 4] = [
    ("face mass", |p, f| p.face_mass(f).is_some()),
    ("face moments", |p, f| p.face_moments(f).is_some()),
    ("projected moments", |p, f| {
        let along = geom::unit([1., 2., 3.]).unwrap();
        p.face_projected_moments(f, along).is_some()
    }),
    // One face closes nothing, and has no published volume.
    ("flux", |p, f| p.shell_mass_open_ok(&[f]).is_some()),
];

const OF_A_SOLID: [Publisher; 4] = [
    ("shell mass", |p, _| {
        p.shell_mass(&p.solids[0].faces).is_some()
    }),
    ("solid mass", |p, _| p.solid_mass(0).is_some()),
    ("volume centroid", |p, _| p.volume_centroid().is_some()),
    ("inertia", |p, _| p.solid_inertia(0).is_some()),
];

/// A turn and a shift.
fn placement() -> Placement {
    let (s, c) = 0.7f64.sin_cos();
    [[c, -s, 0., 40.], [0., 0., -1., -70.], [s, c, 0., 20.]]
}

#[test]
fn a_refused_face_is_published_nowhere() {
    let at = placement();
    for Case {
        reason: why,
        part,
        refused,
    } in cases()
    {
        for &face in &refused {
            assert_eq!(reason(&part.fresh_copy(), face), why);
        }
        let moved = part.transformed(&at).unwrap();
        let carried = part.transformed_carrying_integrals(&at).unwrap();
        for (place, part) in [
            ("as built", &part),
            ("moved", &moved),
            ("carried", &carried),
        ] {
            // Whichever is asked first, on a part that has measured nothing yet or has all.
            for (first, ask) in OF_A_FACE.iter().chain(&OF_A_SOLID) {
                let part = part.fresh_copy();
                ask(&part, refused[0]);
                for face in 0..part.faces.len() {
                    for (publisher, answers) in OF_A_FACE {
                        assert_eq!(
                            answers(&part, face),
                            !refused.contains(&face),
                            "{why}, {place}, {first} first: {publisher} of face {face}"
                        );
                    }
                }
                for (publisher, answers) in OF_A_SOLID {
                    let asked = format!("{why}, {place}, {first} first: {publisher}");
                    assert!(!answers(&part, 0), "{asked}");
                }
            }
        }
    }
    // The same shapes without their fault answer everywhere.
    let window = windowed(finned(5., 2., [0.; 3]), [100., 2.], 5.);
    for part in [bored(3.), finned(1., 2., [0.; 3]), window] {
        for (publisher, answers) in OF_A_FACE.iter().chain(&OF_A_SOLID) {
            for face in 0..part.faces.len() {
                assert!(answers(&part, face), "{publisher} of face {face}");
            }
        }
    }
}

/// Closed but for one fault, each seen by one rule of [`Part::left_open`], and the same without.
fn left_open() -> [(&'static str, Part); 4] {
    use super::ribbon::{OPEN_SHELL, REJECTED_STRIPS, WIDE_STRIPS};
    let little = 0.5 * OPEN_SHELL;
    let lift = 10. * REJECTED_STRIPS;
    [
        ("open", open_tetrahedron(10. * OPEN_SHELL)),
        (
            "leftover",
            loose_tetrahedron(1.6 * little, 160. * little, 0.),
        ),
        ("rejected", loose_tetrahedron(0.2 * little, 0., lift)),
        ("wide", shifted_top(1., 6. * WIDE_STRIPS)),
    ]
}

/// No face is at fault where a shell is left open, so each keeps what is measured on it.
#[test]
fn a_shell_left_open_publishes_no_volume() {
    let sound = [("sound", polyhedron(&tetrahedron(), 0.))];
    for (rule, part) in left_open().into_iter().chain(sound) {
        let moved = part.transformed(&placement()).unwrap();
        let carried = part.transformed_carrying_integrals(&placement()).unwrap();
        for (place, part) in [
            ("as built", &part),
            ("moved", &moved),
            ("carried", &carried),
        ] {
            for (first, ask) in OF_A_FACE.iter().chain(&OF_A_SOLID) {
                let part = part.fresh_copy();
                ask(&part, 0);
                for (publisher, answers) in OF_A_FACE {
                    for face in 0..part.faces.len() {
                        assert!(
                            answers(&part, face),
                            "{rule}, {place}, {first}: {publisher}"
                        );
                    }
                }
                for (publisher, answers) in OF_A_SOLID {
                    let asked = format!("{rule}, {place}, {first} first: {publisher}");
                    assert_eq!(answers(&part, 0), rule == "sound", "{asked}");
                }
                assert_eq!(
                    part.solid_volume_refused(0),
                    rule != "sound",
                    "{rule}, {place}"
                );
                // Recognition, probes and the repairs.
                let faces = &part.solids[0].faces;
                assert!(part.solid_mass_open_ok(0).is_some(), "{rule}, {place}");
                assert!(
                    part.volume_centroid_for_frame().is_some(),
                    "{rule}, {place}"
                );
                assert!(part.shell_gauge(faces).is_some(), "{rule}, {place}");
                assert!(part.raw_solid_mass(0).is_some(), "{rule}, {place}");
            }
        }
    }
}

#[test]
fn a_refused_face_is_still_read_inside() {
    for Case { reason, part, .. } in cases() {
        let faces = &part.solids[0].faces;
        // The repairs' signed volumes. A void's gauge asks the side net, and no other check.
        assert!(part.raw_solid_mass(0).is_some(), "{reason}");
        assert!(part.shell_mass_by_raw(faces).is_some(), "{reason}");
        assert_eq!(part.shell_gauge(faces).is_some(), reason != "side net");
        // Recognition's: which way the solid looks.
        let known = reason != "side net";
        assert_eq!(part.shell_volume_unpublished(faces).is_some(), known);
        assert_eq!(part.solid_looks_outward(0), known, "{reason}");
        let mut inside_out = part.fresh_copy();
        inside_out.reverse_faces(faces, true);
        assert!(!inside_out.solid_looks_outward(0), "{reason}");
        // Recognition reads a face whose holes overlap, and no other.
        let overlap = reason == "overlap";
        let view = part.recognition_part();
        assert_eq!(part.net_face_terms(0).is_some(), overlap, "{reason}");
        assert_eq!(view.face_mass(0).is_some(), overlap, "{reason}");
        assert_eq!(view.solid_mass_open_ok(0).is_some(), overlap, "{reason}");
    }
}

/// A repair reads the sign of a volume. A skin that is refused must not stop it, or the solid's
/// other faces, which are right, stay the wrong way out. No publisher shows that.
///
/// A skin the witness refuses has no row: the repair also asks of every face which side of it is
/// material, by points on it, and where the feet have lost one leg of uneven ones it finds none
/// on the skin. Such a solid is left as written whatever is refused.
#[test]
fn a_lost_skin_does_not_stop_a_repair() {
    let outward = |part: &Part, face: usize| {
        let [_, _, x, y, z] = part.raw_face_terms(face).unwrap();
        let sense = if part.faces[face].reversed { -1. } else { 1. };
        [x, y, z].map(|c| sense * c)
    };
    let [(_, sound), _] = lost_skins();
    assert_eq!(reason(&sound, 0), "belied");
    let faces = sound.solids[0].faces.clone();
    for wires in [true, false] {
        let mut part = sound.fresh_copy();
        part.reverse_faces(&faces, wires);
        let part = part.repair_inverted_shells();
        let repaired = ["solid 0: inverted closed shell repaired"];
        assert_eq!(part.input_repairs(), repaired, "wires {wires}");
        for &face in &faces[1..] {
            let off = geom::dist(outward(&part, face), outward(&sound, face));
            assert!(off < 1e-9, "wires {wires}, face {face}");
        }
        assert_eq!(part.face_mass(0), None);
        assert_eq!(part.solid_mass(0), None);
    }
    // As a void, a shell that faces outwards adds volume, and is turned.
    let block = polyhedron(&cube(100.), 0.);
    let walls = block.faces.len();
    let part = with_void(block, sound.fresh_copy()).repair_inverted_shells();
    let repaired = ["solid 0: wrongly oriented void shell reversed"];
    assert_eq!(part.input_repairs(), repaired);
    for &face in &faces[1..] {
        let turned = geom::add(outward(&part, walls + face), outward(&sound, face));
        assert!(geom::norm(turned) < 1e-9, "void face {face}");
    }
    assert_eq!(part.face_mass(walls), None);
    assert_eq!(part.solid_mass(0), None);
}
