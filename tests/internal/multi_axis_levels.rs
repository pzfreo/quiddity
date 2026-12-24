//! Step levels along every frame axis (#307 item 10). The fixtures are synthetic (build123d).
use std::collections::{BTreeMap, BTreeSet};

use super::common;
use quiddity::features::{Context, levels};

fn part(name: &str) -> quiddity::Part {
    quiddity::read_step_file(&common::fixtures().join(name)).unwrap()
}

/// Read in file coordinates (no frame), with no other family's claims: each block's top is a
/// level along z, each narrower block's +y side a level along y, the middle block's +x end a level
/// along x. A plane has one normal, so each face is in exactly one level; the riser of the z
/// steps (x = 50, the full width) stays a z riser and is no x level.
#[test]
fn steps_along_three_axes_each_face_in_one_level() {
    let p = part("multi_axis_steps.step.gz");
    let ctx = Context::new(&p);
    let z_levels = levels::discover_step_levels(&ctx);
    let z_risers = levels::discover_risers(&ctx, &z_levels);
    let taken: BTreeSet<usize> = z_levels
        .iter()
        .flat_map(|o| o.defining.iter().copied())
        .chain(z_risers.iter().flat_map(|o| o.defining.iter().copied()))
        .collect();
    let (other, risers) = levels::other_axes(&ctx, &BTreeSet::new(), &taken);
    let mut found: BTreeMap<(char, i64), Vec<usize>> = BTreeMap::new();
    for o in z_levels.iter().chain(&other) {
        found.insert(
            (o.record.height_axis, o.record.z.round() as i64),
            o.defining.clone(),
        );
    }
    let at = |f: usize, k: usize| p.face_bounds(f).min[k];
    let face = |k: usize, v: f64| {
        (0..p.faces.len())
            .filter(|&f| p.face_normal(f, 0., 0.).is_some_and(|n| n[k].abs() > 0.99))
            .filter(|&f| (at(f, k) - v).abs() < 1e-6)
            .collect::<Vec<_>>()
    };
    let want: BTreeMap<(char, i64), Vec<usize>> = [
        (('z', 10), face(2, 10.)),
        (('z', 20), face(2, 20.)),
        (('x', 100), face(0, 100.)),
        (('y', 20), face(1, 20.)),
        (('y', 40), face(1, 40.)),
    ]
    .into_iter()
    .collect();
    assert_eq!(found, want);
    let mut seen = BTreeSet::new();
    for faces in found.values() {
        for &f in faces {
            assert!(seen.insert(f), "face {f} in two levels");
        }
    }
    // The z riser (x = 50) is taken, so it is no x level, and the other walls are levels.
    assert_eq!(
        z_risers
            .iter()
            .map(|o| o.defining.clone())
            .collect::<Vec<_>>(),
        [face(0, 50.)]
    );
    assert!(risers.is_empty());
    // An x level's spans run along y then z, a y level's along z then x.
    let x = other.iter().find(|o| o.record.height_axis == 'x').unwrap();
    assert_eq!(
        (x.record.x_span, x.record.y_span),
        (Some((0., 40.)), Some((0., 20.)))
    );
    assert_eq!(levels::plane_axes(0), [1, 2, 0]);
    assert_eq!(levels::plane_axes(1), [2, 0, 1]);
    assert_eq!(levels::plane_axes(2), [0, 1, 2]);
}

/// A face another family claims is never a level along the frame's x or y. In its inferred
/// frame (z along the file's x) this part is a plate with a pocket and a pad, which claim the
/// tops and sides read as levels above; only the frame's z levels (the x = 50 and x = 100 ends,
/// co-owning as before) remain.
#[test]
fn claimed_faces_give_no_level_along_the_new_axes() {
    let p = part("multi_axis_steps.step.gz");
    let recognition = quiddity::correspondence::recognise(&p);
    let document = quiddity::recognition::document(&recognition, p.faces.len());
    let at_x = |v: f64| {
        (0..p.faces.len())
            .filter(|&f| p.face_normal(f, 0., 0.).is_some_and(|n| n[0].abs() > 0.99))
            .filter(|&f| (p.face_bounds(f).min[0] - v).abs() < 1e-6)
            .collect::<Vec<_>>()
    };
    let mut found: Vec<Vec<usize>> = document
        .records
        .iter()
        .filter(|r| r.family == "step_levels" || r.family == "risers")
        .map(|r| r.faces.clone())
        .collect();
    found.sort();
    let mut want = vec![at_x(50.), at_x(100.)];
    want.sort();
    assert_eq!(found, want);
}

/// The faces of *file*'s published step levels, or `None` without the corpus (refused when the
/// corpus is required).
fn level_faces(file: &str) -> Option<BTreeSet<usize>> {
    let Some(dir) = common::corpus_dir() else {
        assert!(
            std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none(),
            "QUIDDITY_CORPUS_REQUIRED is set but the corpus was not found"
        );
        return None;
    };
    let p = quiddity::read_step_file(&dir.join(file)).unwrap();
    let recognition = quiddity::correspondence::recognise(&p);
    let document = quiddity::recognition::document(&recognition, p.faces.len());
    Some(
        document
            .records
            .iter()
            .filter(|r| r.family == "step_levels")
            .flat_map(|r| r.faces.iter().copied())
            .collect(),
    )
}

/// ctc_02's drafted walls (tilted 2-5 degrees, spanning 6.1 along the frame's z) are no level,
/// while its flat shelves 540 and 390 apart, facing each other across the part, stay levels:
/// that gap is longer than the faces are wide, so they are not one channel's walls.
#[test]
fn drafted_walls_are_no_level_and_wide_facing_shelves_are() {
    let Some(faces) = level_faces("nist/nist_ctc_02_asme1_rc.stp") else {
        return;
    };
    for f in [205, 323, 367] {
        assert!(!faces.contains(&f), "drafted face {f} is a level");
    }
    for f in [214, 358, 188, 313] {
        assert!(faces.contains(&f), "shelf {f} is no level");
    }
}

/// ctc_04's 25-wide slots: each wall faces the other across the slot, fully overlapping, so
/// neither is a level along the frame's y.
#[test]
fn slot_walls_are_no_level() {
    let Some(faces) = level_faces("nist/nist_ctc_04_asme1_rd.stp") else {
        return;
    };
    for f in [154, 156, 67, 162] {
        assert!(!faces.contains(&f), "slot wall {f} is a level");
    }
}

/// Step levels and risers in `quiddity evidence` are the recognition document's, part by part
/// over the corpus: framed evidence against the published (framed) document, file-coordinate
/// evidence against the caller-space recognition of the same part.
#[test]
fn evidence_step_levels_and_risers_match_the_documents() {
    let Some(dir) = common::corpus_dir() else {
        assert!(
            std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none(),
            "QUIDDITY_CORPUS_REQUIRED is set but the corpus was not found"
        );
        return;
    };
    let files: Vec<String> = common::load("corpus.json")["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["file"].as_str().unwrap().to_string())
        .collect();
    let sorted = |mut faces: Vec<Vec<usize>>| {
        for f in &mut faces {
            f.sort_unstable();
        }
        faces.sort();
        faces
    };
    let differ = common::parallel::map(&files, |file| {
        let p = quiddity::read_step_file(&dir.join(file)).unwrap();
        let mut differ = Vec::new();
        for framed in [true, false] {
            let recognition = if framed {
                quiddity::correspondence::recognise(&p)
            } else {
                quiddity::correspondence::caller_space_recognise(&p)
            };
            let document = quiddity::recognition::document(&recognition, p.faces.len());
            let evidence = match quiddity::evidence_view::document(&p, framed) {
                Ok(evidence) => evidence,
                // inventory_refusal/13975's frame is refused (a face the side net refuses,
                // #591): it has no framed evidence to compare.
                Err(_) if framed && file.ends_with("inventory_refusal/13975.step.gz") => continue,
                Err(e) => panic!("{file}: {e:?}"),
            };
            for family in ["step_levels", "risers"] {
                let published = sorted(
                    document
                        .records
                        .iter()
                        .filter(|r| r.family == family)
                        .map(|r| r.faces.clone())
                        .collect(),
                );
                let found = sorted(
                    evidence
                        .features
                        .iter()
                        .filter(|f| f.family == family)
                        .map(|f| f.defining_faces.clone())
                        .collect(),
                );
                if found != published {
                    differ.push(format!("{file} {family} framed {framed}"));
                }
            }
        }
        differ
    });
    let differ: Vec<String> = differ.into_iter().flatten().collect();
    let parts: std::collections::BTreeSet<&str> = differ
        .iter()
        .map(|d| d.split(' ').next().unwrap())
        .collect();
    assert!(
        differ.is_empty(),
        "{} parts differ: {differ:?}",
        parts.len()
    );
}

/// Faces 7 and 10 of this part cover exactly the 15% of the cross-section a full-width riser
/// needs, in the part's own frame. Rounding must not decide: they are risers wherever it sits.
#[test]
fn a_riser_exactly_on_its_area_floor_is_one_in_every_position() {
    let p = part("parts/passages/bda5cdaafd5da2cf.step.gz");
    let frame = quiddity::frames::infer_part_frame(&p).unwrap();
    let p = p.transformed(&frame.normalisation()).unwrap();
    let risers = |p: &quiddity::Part| -> BTreeSet<Vec<usize>> {
        let found = quiddity::features::recognise(p);
        found.defining["risers"].iter().cloned().collect()
    };
    let expected = risers(&p);
    for face in [7, 10] {
        assert!(expected.contains(&vec![face]), "{expected:?}");
    }
    let mut seed = 0.417_f64;
    let mut random = || {
        seed = (seed * 997.13 + 0.317).fract();
        2. * seed - 1.
    };
    for size in [1e-9, 1e-7, 1e-3, 1., 1_000.] {
        for _ in 0..8 {
            let to = [random(), random(), random()].map(|r| size * r);
            let moved = p.transformed(&[
                [1., 0., 0., to[0]],
                [0., 1., 0., to[1]],
                [0., 0., 1., to[2]],
            ]);
            assert_eq!(risers(&moved.unwrap()), expected, "{to:?}");
        }
    }
}

/// A block 40 x 32.25 x 20 with a step 10 high on x < 20, whose top stops *gap* short of the
/// block's y = 32.25 side. Faces: 0 bottom, 1 step top, 2 lower top, 3 the riser (x = 20),
/// 4 the step's y side, 5 x = 40, 6 y = 32.25, 7 y = 0, 8 x = 0.
fn step_short_of_a_side(gap: f64) -> quiddity::Part {
    let (e, w) = (32.25, 32.25 - gap);
    let points = [
        [0., 0., 0.],
        [40., 0., 0.],
        [40., e, 0.],
        [0., e, 0.],
        [40., 0., 10.],
        [40., e, 10.],
        [0., e, 10.],
        [20., 0., 10.],
        [20., w, 10.],
        [0., w, 10.],
        [0., 0., 20.],
        [20., 0., 20.],
        [20., w, 20.],
        [0., w, 20.],
    ];
    let faces = [
        vec![0, 3, 2, 1],
        vec![10, 11, 12, 13],
        vec![7, 4, 5, 6, 9, 8],
        vec![7, 8, 12, 11],
        vec![8, 9, 13, 12],
        vec![1, 2, 5, 4],
        vec![2, 3, 6, 5],
        vec![0, 1, 4, 7, 11, 10],
        vec![10, 13, 9, 6, 3, 0],
    ];
    quiddity::features::support_patches::polygon_part(&points, &faces, true).unwrap()
}

/// A step wall is a riser only when it crosses its whole body, to within 0.5 mm. Ending 0.499
/// or exactly 0.5 mm short of a side (31.75 against 32.25) it does, 0.51 short it does not,
/// wherever the part sits: rounding must not decide. The wall covers about 49% of the
/// cross-section, so the 15% area floor plays no part. 31.75 and 32.25 lie either side of 32,
/// so a shift of 1e-10 rounds them differently.
#[test]
fn a_riser_ending_exactly_its_margin_short_of_a_side_is_one_in_every_position() {
    let risers = |p: &quiddity::Part| -> Vec<Vec<usize>> {
        levels::risers_with_faces(p, &levels::RiserOptions::default())
            .into_iter()
            .map(|r| r.faces)
            .collect()
    };
    let mut shifts: Vec<[f64; 3]> = vec![[0.; 3]];
    for d in [
        [1., 0., 0.],
        [0., 1., 0.],
        [0., 0., 1.],
        [1., 1., 1.],
        [1., -1., 0.],
        [0., 1., -1.],
    ] {
        for size in [1e-10, -1e-10] {
            shifts.push(d.map(|c| c * size));
        }
    }
    shifts.extend([
        [1e-3, -2e-3, 3e-3],
        [1.25, -3.5, 0.75],
        [-750.3, 412.9, 96.1],
        [1000., 1000., 1000.],
    ]);
    for (gap, counts) in [(0.499, true), (0.5, true), (0.51, false)] {
        let p = step_short_of_a_side(gap);
        let want: Vec<Vec<usize>> = if counts { vec![vec![3]] } else { vec![] };
        for to in &shifts {
            let moved = p
                .transformed(&[
                    [1., 0., 0., to[0]],
                    [0., 1., 0., to[1]],
                    [0., 0., 1., to[2]],
                ])
                .unwrap();
            assert_eq!(risers(&moved), want, "gap {gap}, moved by {to:?}");
        }
    }
}
