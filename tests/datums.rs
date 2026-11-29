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
use quiddity::datums::{DatumCandidates, PlaneGroup, candidates, coplanar_region};
use quiddity::kernel::measure::parallel;
use quiddity::{Part, read_step_file};

fn load(name: &str) -> Part {
    read_step_file(&common::fixtures().join("specify").join(name)).unwrap()
}

fn found(part: &Part, exclude: &[usize]) -> DatumCandidates {
    candidates(
        part,
        &recognise(part),
        &exclude.iter().copied().collect::<BTreeSet<_>>(),
    )
}

/// The faces of the group holding the largest flat face of `groups` (the first of equals),
/// less recess faces when `seats`.
fn largest<'a>(groups: impl Iterator<Item = &'a PlaneGroup>, seats: bool) -> Vec<usize> {
    let mut best: Option<(&PlaneGroup, f64)> = None;
    for g in groups {
        for (face, &area) in g.faces.iter().zip(&g.face_areas) {
            if seats && g.recess_faces.contains(face) {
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
        .filter(|f| !seats || !g.recess_faces.contains(f))
        .collect()
}

/// Specify's turned B: the seat square to the turned axis.
fn shoulder(c: &DatumCandidates) -> Vec<usize> {
    let axis = c.turned_axis.as_ref().expect("a turned part");
    largest(
        c.planes
            .iter()
            .filter(|p| parallel(p.normal, axis.direction)),
        true,
    )
}

#[test]
fn slotted_block_datum_a_is_both_coplanar_bottoms() {
    let part = load("slotted_block.step.gz");
    let c = found(&part, &[]);
    assert!(c.turned_axis.is_none());
    // Specify's test: the planes facing down at z = -5, two faces split by the channel.
    let bottoms: Vec<usize> = (0..part.faces.len())
        .filter(|&f| {
            quiddity::kernel::measure::plane(&part, f)
                .is_some_and(|p| p.normal[2] < -0.5 && (p.point[2] + 5.0).abs() < 1e-9)
        })
        .collect();
    assert_eq!(bottoms.len(), 2);
    assert_eq!(largest(c.planes.iter(), false), bottoms);
    // Here the largest face's group is also the largest group.
    assert_eq!(c.planes[0].faces, bottoms);
    assert!(!c.planes[0].recess);
    assert!((c.planes[0].offset - 5.0).abs() < 1e-9, "{:?}", c.planes[0]);
    // The coplanar pick from either bottom selects both.
    for &f in &bottoms {
        assert_eq!(coplanar_region(&part, f), bottoms);
    }
    // The pocket floors and the channel's faces are recess faces; the outside faces are not.
    let recess: BTreeSet<usize> = c
        .planes
        .iter()
        .flat_map(|p| p.recess_faces.iter().copied())
        .collect();
    for f in [5, 6, 7, 18, 19] {
        assert!(recess.contains(&f), "face {f}: {recess:?}");
    }
    assert!(bottoms.iter().all(|f| !recess.contains(f)));
}

#[test]
fn turned_parts_take_specify_s_axis_and_shoulder() {
    let grm05 = load("GRM-05_depth_lock_bolt.step.gz");
    let c = found(&grm05, &[]);
    assert_eq!(c.turned_axis.as_ref().unwrap().faces, [0]);
    assert!((c.turned_axis.as_ref().unwrap().diameter - 10.0).abs() < 1e-9);
    assert_eq!(c.axes[0].faces, [0]);
    assert_eq!(shoulder(&c), [2]);

    let grm03 = load("GRM-03_thumbwheel_drive_screw.step.gz");
    let c = found(&grm03, &[]);
    assert_eq!(c.turned_axis.as_ref().unwrap().faces, [6]);
    assert_eq!(shoulder(&c), [0]);
    // With the M3 thread (face 6) and the knurl (face 3) excluded, the Ø5 seat is A; the
    // thread still counts as turned evidence, and neither is offered as an axis.
    let c = found(&grm03, &[6, 3]);
    let a = c.turned_axis.as_ref().unwrap();
    assert_eq!(a.faces, [2]);
    assert!((a.diameter - 5.0).abs() < 1e-9);
    assert_eq!(shoulder(&c), [0]);
    assert!(
        c.axes
            .iter()
            .all(|g| !g.faces.contains(&6) && !g.faces.contains(&3))
    );
}

#[test]
fn string_post_takes_specify_s_axis_and_shoulder() {
    let Some(corpus) = common::corpus_dir() else {
        return;
    };
    let part = read_step_file(&corpus.join("gramel/string_post.step")).unwrap();
    let c = found(&part, &[]);
    assert_eq!(c.turned_axis.as_ref().unwrap().faces, [0]);
    assert_eq!(shoulder(&c), [8]);
    // The blind hole's flat bottom is a recess face.
    assert!(c.planes.iter().any(|p| p.recess && p.faces == [19]));
}
