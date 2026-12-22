//! Datum candidates ([`quiddity::datums`]) on Specify's parts (`tests/fixtures/specify`, see its
//! README), against the defaults specify-core 9963b6df chooses from them:
//! `tests/datums.rs::default_datum_a_takes_every_coplanar_face` (the slotted block: A is both
//! bottom faces) and `tests/turned_defaults.rs` (GRM-05: A [0], B [2]; GRM-03: A [6], B [0], and
//! with its thread and knurl answered, A [2], B [0]; string_post, from the corpus when present:
//! A [0], B [8]). Specify's choice is replayed here as it will read the candidates: A the turned
//! axis, else the group of the largest flat face; B the group (less its recess faces) of the
//! largest non-recess flat face square to the turned axis.

#[path = "common/references.rs"]
mod common;

use std::collections::BTreeSet;

use quiddity::correspondence::recognise;
use quiddity::datums::{DatumCandidates, PlaneGroup, candidates, coplanar_faces};
use quiddity::kernel::measure::parallel;
use quiddity::{Part, read_step_file};

fn load(name: &str) -> Part {
    read_step_file(&common::fixtures().join("specify").join(name)).unwrap()
}

fn found(part: &Part) -> DatumCandidates {
    candidates(part, &recognise(part))
}

/// Specify's turned A: the largest-area turned seat with no rough (thread or knurl) face.
fn turned_a(c: &DatumCandidates, rough: &[usize]) -> Vec<usize> {
    let turned = c.turned.as_ref().expect("a turned part");
    turned
        .seats
        .iter()
        .map(|&k| &c.axes[k])
        .find(|g| !g.faces.iter().any(|f| rough.contains(f)))
        .expect("a plain seat")
        .faces
        .clone()
}

/// The faces of the group holding the largest flat face of `groups` (the first of equals),
/// less recess faces and faces at a slot's open end when `seats` (Specify's `recess_planes`).
fn largest<'a>(groups: impl Iterator<Item = &'a PlaneGroup>, seats: bool) -> Vec<usize> {
    let mut best: Option<(&PlaneGroup, f64)> = None;
    for g in groups {
        for (face, &area) in g.faces.iter().zip(&g.face_areas) {
            if !g.area_is_measured() && area.is_nan() {
                continue;
            }
            assert!(area.is_finite(), "unexpected area on face {face}");
            if seats && (g.recess_faces.contains(face) || g.at_open_end.contains(face)) {
                continue;
            }
            if best.is_none_or(|(_, top)| area > top) {
                best = Some((g, area));
            }
        }
    }
    let (g, _) = best.expect("a flat face");
    g.faces
        .iter()
        .copied()
        .filter(|f| !seats || !(g.recess_faces.contains(f) || g.at_open_end.contains(f)))
        .collect()
}

/// Specify's turned B: the seat square to the turned axis.
fn shoulder(c: &DatumCandidates) -> Vec<usize> {
    let axis = c.turned.as_ref().expect("a turned part");
    largest(
        c.planes
            .iter()
            .filter(|p| parallel(p.normal, axis.direction)),
        true,
    )
}

/// Every face of `c`'s plane groups in `pick` (recess faces, or faces at an open end).
fn all(c: &DatumCandidates, pick: fn(&PlaneGroup) -> &Vec<usize>) -> BTreeSet<usize> {
    c.planes
        .iter()
        .flat_map(|p| pick(p).iter().copied())
        .collect()
}

fn plane_faces(part: &Part, test: impl Fn([f64; 3], [f64; 3]) -> bool) -> Vec<usize> {
    (0..part.faces.len())
        .filter(|&f| {
            quiddity::kernel::measure::plane(part, f).is_some_and(|p| test(p.normal, p.point))
        })
        .collect()
}

#[test]
fn slotted_block_datum_a_is_both_coplanar_bottoms() {
    let part = load("slotted_block.step.gz");
    let c = found(&part);
    assert!(c.turned.is_none());
    // Specify's test: the planes facing down at z = -5, two faces split by the channel.
    let bottoms = plane_faces(&part, |n, p| n[2] < -0.5 && (p[2] + 5.0).abs() < 1e-9);
    assert_eq!(bottoms.len(), 2);
    assert_eq!(largest(c.planes.iter(), false), bottoms);
    // Here the largest face's group is also the largest group.
    assert_eq!(c.planes[0].faces, bottoms);
    assert!(!c.planes[0].recess);
    assert!((c.planes[0].offset - 5.0).abs() < 1e-9, "{:?}", c.planes[0]);
    // The coplanar pick from either bottom selects both.
    for &f in &bottoms {
        assert_eq!(coplanar_faces(&part, f), bottoms);
    }
    // The pocket floors and the channel's faces are recess faces; the outside faces are not.
    let recess = all(&c, |p| &p.recess_faces);
    for f in [5, 6, 7, 18, 19] {
        assert!(recess.contains(&f), "face {f}: {recess:?}");
    }
    assert!(bottoms.iter().all(|f| !recess.contains(f)));
    // The through channel opens through the block's ends at y = ±30: those faces are at its
    // open ends, not recess faces.
    let ends = plane_faces(&part, |n, p| {
        n[1].abs() > 0.5 && (p[1].abs() - 30.0).abs() < 1e-9
    });
    assert_eq!(ends.len(), 2);
    let open = all(&c, |p| &p.at_open_end);
    assert_eq!(open.iter().copied().collect::<Vec<_>>(), ends);
    assert!(ends.iter().all(|f| !recess.contains(f)));
}

#[test]
fn turned_parts_take_specify_s_axis_and_shoulder() {
    let grm05 = load("GRM-05_depth_lock_bolt.step.gz");
    let c = found(&grm05);
    assert_eq!(turned_a(&c, &[]), [0]);
    assert!((c.axes[c.turned.as_ref().unwrap().seats[0]].diameter - 10.0).abs() < 1e-9);
    assert_eq!(shoulder(&c), [2]);

    let grm03 = load("GRM-03_thumbwheel_drive_screw.step.gz");
    let c = found(&grm03);
    assert_eq!(turned_a(&c, &[]), [6]);
    assert_eq!(shoulder(&c), [0]);
    // With the M3 thread (face 6) and the knurl (face 3) answered, Specify skips both seats:
    // the Ø5 seat is A. Both stay in the candidates.
    let a = turned_a(&c, &[6, 3]);
    assert_eq!(a, [2]);
    let seat = c.axes.iter().find(|g| g.faces == a).unwrap();
    assert!((seat.diameter - 5.0).abs() < 1e-9);
    assert!(c.axes.iter().any(|g| g.faces.contains(&6)));
    assert!(c.axes.iter().any(|g| g.faces.contains(&3)));
}

#[test]
fn string_post_takes_specify_s_axis_and_shoulder() {
    let Some(corpus) = common::corpus_dir() else {
        return;
    };
    let part = read_step_file(&corpus.join("gramel/string_post.step")).unwrap();
    let c = found(&part);
    assert_eq!(turned_a(&c, &[]), [0]);
    assert_eq!(shoulder(&c), [8]);
    // The blind hole's flat bottom is a recess face.
    assert!(c.planes.iter().any(|p| p.recess && p.faces == [19]));
}

/// MFCAD++ 1000's channel ends at z = 0 and z ≈ 29.1416, which its record publishes on the
/// 0.01 grid (hi 29.14): the end planes come from the channel's own faces, so both ends are
/// found though the published level is 0.0016 mm off.
#[test]
fn a_channel_end_off_the_published_grid_is_found() {
    let Some(corpus) = common::corpus_dir() else {
        return;
    };
    let part = read_step_file(&corpus.join("mfcadpp/1000.step")).unwrap();
    let c = found(&part);
    let flagged: BTreeSet<usize> = all(&c, |p| &p.recess_faces)
        .union(&all(&c, |p| &p.at_open_end))
        .copied()
        .collect();
    // The channel's walls (records' channels/0: faces 27 and 29) end where it does.
    let (lo, hi) = part.extent_along(&[27, 29], [0.0, 0.0, 1.0]);
    assert!((hi - 29.14).abs() > 1e-3, "{hi}: the end is off the grid");
    for level in [lo, hi] {
        let at = plane_faces(&part, |n, p| {
            n[2].abs() > 0.5 && (p[2] - level).abs() < 1e-4
        });
        assert!(!at.is_empty(), "no plane at z = {level}");
        assert!(
            at.iter().all(|f| flagged.contains(f)),
            "z = {level}: {at:?} not all flagged ({flagged:?})"
        );
    }
}
