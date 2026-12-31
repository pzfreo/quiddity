//! Hidden-line projections: every edge stretch drawn with an exact curve follows its points,
//! and named views draw what they must.

mod common;

use haecceity::read_step_file;

/// Drawn with exact curves, of every `exact_curves_follow_their_points` edge stretch: the share
/// measured when the floor was set (30,228 of 33,272 over every part at c06efb6, 0.90851), so
/// fewer exact curves fail. CTC-05 joined the fixture later (#75) with 1,357 of 1,685 (its
/// circles seen edge-on are straight stretches drawn by their points): the floor is the same
/// count for the other parts with CTC-05's added, 0.9085 × 33,268 + 1,357 of 34,953. The share
/// is of the first corpus's drawn parts (`common::first_corpus`), as measured; a part added
/// later is held to the per-part rule alone (every stretch that is not straight is exact), so
/// a new part's straight stretches drawn by their points cannot move the floor.
const EXACT_SHARE: f64 = 0.903526;

/// The corpus parts the drawing checks leave out: those not in the drawing set when it was
/// chosen.
const NOT_DRAWN: [&str; 14] = [
    "cadgenbench/flanged_spool_132.step",
    "cadgenbench/threaded_connector_109.step",
    "cadgenbench_inputs/cgb202.step.gz",
    "cadgenbench_inputs/cgb203.step",
    "cadgenbench_inputs/cgb207.step",
    "cadgenbench_inputs/cgb217.step.gz",
    "cadgenbench_inputs/cgb241.step",
    "cadgenbench_inputs/cgb242.step.gz",
    "cadgenbench_inputs/cgb243.step.gz",
    "nist/nist_ctc_02_asme1_rc.stp",
    "nist/nist_ctc_04_asme1_rd.stp",
    "nist/nist_ftc_06_asme1_rd.stp",
    "nist/nist_ftc_08_asme1_rc.stp",
    "nist/nist_ftc_10_asme1_rb.stp",
];

/// Parts whose file leaves a vertex off its curve, with how far an exact curve may stray from
/// the stretch's points there (the curve is right; the points are pinned to the vertex). CTC-05:
/// edge 226 (a circle of radius 6.34997 between faces 78 and 79) ends on a vertex 0.018 mm off
/// its circle's plane, 0.018 mm in the top and side views. The others' gaps are the file's own
/// too (the poles at a B-spline's ends against its vertices):
/// - KTH T1: edge #5585's curve #1008 ends 1.07e-3 from vertex #4885 (105 edges, 5e-4 to
///   1.07e-3);
/// - FTC-11: edge #863's curve #1038 ends 3.75e-3 from vertex #967, #861's 2.5e-3 (curve
///   #1037's poles at z 0.43, its vertices at 0.4275; 10 edges);
/// - STC-07: edge #1120's curve #1112 ends 3.15e-5 in (8.0e-4 mm) from vertex #1119 (28
///   edges, 6.4e-4 to 8.0e-4 mm);
/// - STC-10: edge #4650's vertex #5202 stands 3.42e-4 off its circle #3249 (radius 0.1306).
const END_GAPS: [(&str, f64); 5] = [
    ("nist/nist_ctc_05_asme1_rd.stp", 0.02),
    ("kth/T1_cutting_tool_assembly_100_AP242.stp", 0.0012),
    ("nist_ap242/nist_ftc_11_asme1_ap242-e3.stp", 0.004),
    ("nist_ap242/nist_stc_07_asme1_ap242-e3.stp", 0.001),
    ("nist_ap242/nist_stc_10_asme1_ap242-e2.stp", 4e-4),
];

/// Every stretch drawn with an exact curve is that curve: its ends meet the stretch's (cut on a
/// chord), and the curve between them lies along the stretch's points (within their chords'
/// 0.2 µm tolerance). At least `EXACT_SHARE` of the first corpus's edge stretches are drawn with
/// exact curves, and of each part's, every one that is not straight (a circle or an ellipse seen edge-on is a
/// segment, drawn by its points).
#[test]
fn exact_curves_follow_their_points() {
    use haecceity::hlr::{Class, View, project};
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let files: Vec<String> = common::load("corpus.json")["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["file"].as_str().unwrap().to_owned())
        .filter(|f| !NOT_DRAWN.contains(&f.as_str()))
        .collect();
    let first = common::first_corpus();
    // Every part spread over every core; the counts and problems come back in corpus order.
    let found = common::parallel::map(&files, |file| {
        let (mut exact, mut edges, mut problems) = (0, 0, Vec::new());
        // The stretches that are not straight, and how many of them are exact.
        let (mut curved, mut curved_exact) = (0, 0);
        let part = read_step_file(&dir.join(file)).unwrap();
        // How far an exact curve may stray from its stretch's points: 3e-4, or a part's listed
        // gap.
        let end_gap = END_GAPS
            .iter()
            .find(|(f, _)| f == file)
            .map_or(3e-4, |&(_, gap)| gap);
        for (toward, up) in [
            ([0.0, -1.0, 0.0], [0.0, 0.0, 1.0]),
            ([0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
            ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            ([1.0, -1.0, 1.0], [0.0, 0.0, 1.0]),
        ] {
            let view = View::new(toward, up).unwrap();
            for piece in project(&part, &view).unwrap() {
                let pts = &piece.points;
                // Every stretch draws something: none is shorter than the 1e-9 of the part's
                // size below which a stretch is passed over.
                let length: f64 = pts
                    .windows(2)
                    .map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]))
                    .sum();
                if length <= 1e-9
                    || piece
                        .exact
                        .as_ref()
                        .is_some_and(|c| c.range().0 == c.range().1)
                {
                    problems.push(format!("{file} {toward:?}: a stretch of no length {pts:?}"));
                }
                if piece.class != Class::Outline {
                    edges += 1;
                    if !straight(pts) {
                        curved += 1;
                        curved_exact += usize::from(piece.exact.is_some());
                    }
                }
                let Some(curve) = &piece.exact else { continue };
                exact += 1;
                let (t0, t1) = curve.range();
                let gap = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
                let ends = gap(curve.at(t0), pts[0]).max(gap(curve.at(t1), pts[pts.len() - 1]));
                let along = (0..=32)
                    .map(|k| {
                        let q = curve.at(t0 + (t1 - t0) * k as f64 / 32.0);
                        pts.windows(2)
                            .map(|w| segment_distance(q, w[0], w[1]))
                            .fold(f64::INFINITY, f64::min)
                    })
                    .fold(0.0, f64::max);
                if ends > end_gap || along > end_gap {
                    problems.push(format!(
                        "{file} {toward:?}: {curve:?} ends {ends:.1e} along {along:.1e}"
                    ));
                }
            }
        }
        let line = format!("{file}: {curved_exact} of {curved} curved edge stretches exact");
        if curved_exact < curved {
            problems.push(line);
        }
        (first.contains(file), exact, edges, problems)
    });
    let (mut exact, mut edges, mut problems) = (0, 0, Vec::new());
    let (mut all_exact, mut all_edges) = (0, 0);
    for (in_first, x, e, p) in found {
        if in_first {
            exact += x;
            edges += e;
        }
        all_exact += x;
        all_edges += e;
        problems.extend(p);
    }
    println!(
        "{exact} of {edges} first-corpus edge stretches exact; {all_exact} of {all_edges} in all"
    );
    assert!(
        exact as f64 >= EXACT_SHARE * edges as f64,
        "{exact} of {edges} edge stretches exact, below the floor of {EXACT_SHARE}"
    );
    assert!(
        problems.is_empty(),
        "{} problems:\n{}",
        problems.len(),
        problems
            .iter()
            .take(40)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

/// Whether the points lie along one line (within the exact curves' 3e-4 tolerance): measured
/// from the line through the first and the point furthest from it, as a stretch seen edge-on
/// can run there and back.
fn straight(pts: &[[f64; 2]]) -> bool {
    let gap = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let far = pts
        .iter()
        .copied()
        .max_by(|p, q| gap(*p, pts[0]).total_cmp(&gap(*q, pts[0])))
        .unwrap_or(pts[0]);
    let length = gap(far, pts[0]);
    length == 0.0
        || pts.iter().all(|p| {
            let cross = (far[0] - pts[0][0]) * (p[1] - pts[0][1])
                - (far[1] - pts[0][1]) * (p[0] - pts[0][0]);
            cross.abs() / length <= 3e-4
        })
}

fn segment_distance(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 {
        0.0
    } else {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0)
    };
    (p[0] - a[0] - t * dx).hypot(p[1] - a[1] - t * dy)
}

/// CTC-05's shaft, seen from the front, has both its outlines visible (#75). The right one is
/// the line joining the shaft cylinder's two halves, standing 1.5e-8 inside the surface: a ray
/// from it along the view grazes the cylinder and would meet the other half just past its start.
#[test]
fn ctc05_shaft_outlines_are_visible() {
    use haecceity::hlr::{Class, View, project};
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let part = read_step_file(&dir.join("nist/nist_ctc_05_asme1_rd.stp")).unwrap();
    let view = View::new([0.0, -1.0, 0.0], [0.0, 0.0, 1.0]).unwrap();
    let pieces = project(&part, &view).unwrap();
    for x in [-31.75, 31.75] {
        let on: Vec<_> = pieces
            .iter()
            .filter(|p| p.class == Class::Outline)
            .filter(|p| p.points.iter().all(|q| (q[0] - x).abs() < 1e-6))
            .filter(|p| {
                p.points
                    .iter()
                    .all(|q| (285.75 - 1e-6..=476.25 + 1e-6).contains(&q[1]))
            })
            .collect();
        let length: f64 = on
            .iter()
            .map(|p| p.points.last().unwrap()[1] - p.points[0][1])
            .map(f64::abs)
            .sum();
        assert!((length - 190.5).abs() < 1e-6, "x = {x}: {length} drawn");
        assert!(on.iter().all(|p| p.visible), "x = {x}: hidden stretches");
    }
}

/// Balls of radius 5 mm at the origin, with a stem, a flat or two stems, written without a seam: a
/// circle, and a point at one pole at most. Their outline was looked for only from the circle to that
/// pole, and a side of it was missing (#999). The one with a seam was whole, and so was the dome whose
/// rim passes beside the poles: between rim and pole there is nothing to find. Seen from three sides
/// and askew, every place of the circle that is on the body is drawn, once, and nothing else is.
#[test]
fn a_balls_outline_is_whole_and_drawn_once() {
    use haecceity::geom::{self, Surface};
    use haecceity::hlr::{Class, ProjectionOrigin, View, project_with_origin};
    type On = fn([f64; 3]) -> bool;
    let beside_stem: On = |p| p[0].hypot(p[1]) >= 2.0;
    let knob: On = |p| p[2] > 0.0 || p[0].hypot(p[1]) >= 2.0;
    let files: [(&str, On); 10] = [
        ("knob_across", knob),
        ("knob_with_a_seam", knob),
        ("flat_across", |p| p[2] >= -3.0),
        ("ball_on_two_stems", beside_stem),
        ("dome_beside_a_pole", |p| p[2] >= 0.09),
        // These were read as the piece that is cut away (#933), but for the half ball.
        ("bead_of_circles", beside_stem),
        ("flat_of_a_circle", |p| p[2] <= 3.0),
        ("flat_and_bore", |p| p[2] <= 3.0 && p[0].hypot(p[1]) >= 2.0),
        ("half_ball_of_a_circle", |p| p[2] <= 0.0),
        ("half_a_ball_between_flats", |p| p[2].abs() <= 2.5),
    ];
    let views = [
        ([0.0, -1.0, 0.0], [0.0, 0.0, 1.0]),
        ([0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
        ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        ([0.48, -0.64, 0.6], [0.0, 0.0, 1.0]),
    ];
    for (name, on) in files {
        let file = format!("tests/fixtures/{name}.step");
        let part = read_step_file(std::path::Path::new(&file)).unwrap();
        for (look, up) in views {
            let view = View::new(look, up).unwrap();
            let right = geom::unit(geom::cross(up, look)).unwrap();
            let above = geom::cross(look, right);
            let drawn = project_with_origin(&part, &view).unwrap();
            let steps = |p: &haecceity::hlr::Projected| -> Vec<_> {
                p.points.windows(2).map(|w| (w[0], w[1])).collect()
            };
            let all: Vec<_> = drawn.iter().flat_map(|(p, _)| steps(p)).collect();
            let mut arc = 0.0;
            for k in 0..3600 {
                let (s, c) = (0.1 * f64::from(k) + 0.05).to_radians().sin_cos();
                let place = geom::add(geom::scale(right, 5.0 * c), geom::scale(above, 5.0 * s));
                if !on(place) {
                    continue;
                }
                arc += 5.0 * 0.1f64.to_radians();
                let q = view.map(place);
                let near = |&(a, b): &_| segment_distance(q, a, b) < 5e-3;
                assert!(
                    all.iter().any(near),
                    "{name}, {look:?}: missing at {k} tenths of a degree"
                );
            }
            let mut length = 0.0;
            for (piece, origin) in &drawn {
                let ProjectionOrigin::Face(face) = *origin else {
                    continue;
                };
                let ball = matches!(part.faces[face].surface, Surface::Sphere { .. });
                if piece.class != Class::Outline || !ball {
                    continue;
                }
                for (a, b) in steps(piece) {
                    assert!((a[0].hypot(a[1]) - 5.0).abs() < 1e-3, "{name}: {a:?}");
                    length += (a[0] - b[0]).hypot(a[1] - b[1]);
                }
            }
            assert!(length < arc + 0.04, "{name}, {look:?}: {length} for {arc}");
        }
    }
}
