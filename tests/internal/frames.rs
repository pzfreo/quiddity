//! Part frames: motion equivariance (axes 1e-9, origin 1e-9 of part size) and frame behaviour.

use super::common;

use std::path::PathBuf;

use quiddity::frames::{
    FrameGauge, FrameRefusal, FramedError, PartFrame, infer_part_frame, prepare_framed_step,
};
use quiddity::kernel::step::{IDENTITY, Placement, read_step_file_placed, read_step_placed};

/// The rotation by *degrees* about *axis* (Rodrigues), then *translation*.
fn motion(axis: [f64; 3], degrees: f64, translation: [f64; 3]) -> Placement {
    let n = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
    let [x, y, z] = axis.map(|c| c / n);
    let (s, c) = degrees.to_radians().sin_cos();
    let t = 1.0 - c;
    [
        [
            t * x * x + c,
            t * x * y - s * z,
            t * x * z + s * y,
            translation[0],
        ],
        [
            t * x * y + s * z,
            t * y * y + c,
            t * y * z - s * x,
            translation[1],
        ],
        [
            t * x * z - s * y,
            t * y * z + s * x,
            t * z * z + c,
            translation[2],
        ],
    ]
}

/// The generic motion the equivariance check moves every part by: 37° about (1, 2, 3), then a
/// translation moving every axis.
fn generic_motion() -> Placement {
    motion([1.0, 2.0, 3.0], 37.0, [123.456, -78.9, 41.3])
}

fn largest_difference(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).abs()).fold(0.0, f64::max)
}

fn apply(m: &Placement, p: [f64; 3], point: bool) -> [f64; 3] {
    let t = |i: usize| if point { m[i][3] } else { 0.0 };
    [0, 1, 2].map(|i| m[i][0] * p[0] + m[i][1] * p[1] + m[i][2] * p[2] + t(i))
}

/// How the frame of the part under *motion* differs from the unmoved frame carried by it: the
/// same refusal or gauge, the origin to 1e-9 of *size*, and for a full gauge the axes to 1e-9
/// (in the other gauges the axes are representatives, which may turn differently).
fn equivariance(
    motion: &Placement,
    unmoved: &Result<PartFrame, FrameRefusal>,
    moved: &Result<PartFrame, FrameRefusal>,
    size: f64,
) -> (Vec<&'static str>, f64, String) {
    match (unmoved, moved) {
        (Err(a), Err(b)) if a == b => (vec![], 0.0, String::new()),
        (Ok(a), Ok(b)) => {
            let (mut fields, mut text) = (Vec::new(), Vec::new());
            if a.gauge != b.gauge {
                fields.push("gauge");
                text.push(format!("gauge {:?} unmoved, {:?} moved", a.gauge, b.gauge));
            }
            if a.gauge == FrameGauge::Full {
                for (name, p, q) in [("x", a.x, b.x), ("y", a.y, b.y), ("z", a.z, b.z)] {
                    let off = largest_difference(apply(motion, p, false), q);
                    if off > 1e-9 {
                        fields.push(name);
                        text.push(format!("{name} off {off:.1e}"));
                    }
                }
            }
            let off = largest_difference(apply(motion, a.origin, true), b.origin);
            if off > 1e-9 * size.max(1.0) {
                fields.push("origin");
                text.push(format!("origin off {off:.1e}"));
            }
            (fields, off, text.join("; "))
        }
        _ => (
            vec!["refusal"],
            0.0,
            format!(
                "unmoved {:?}, moved {:?}",
                unmoved.as_ref().map(|f| f.gauge),
                moved.as_ref().map(|f| f.gauge)
            ),
        ),
    }
}

/// The frame of every corpus part and named fixture moves with the part, except the listed
/// (`references/frame_equivariance.json`) differences.
#[test]
fn frames_are_equivariant() {
    let generic = generic_motion();
    let corpus = common::corpus_dir();
    if corpus.is_none() {
        assert!(
            std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none(),
            "QUIDDITY_CORPUS_REQUIRED is set but the corpus was not found"
        );
    }
    let known = common::load("references/frame_equivariance.json");
    let known = known.as_array().unwrap();
    common::check_verdicts("references/frame_equivariance.json", known);
    let corpus_parts = corpus
        .as_ref()
        .map_or_else(Vec::new, |dir| common::corpus_parts(dir));
    let mut parts: Vec<(String, PathBuf)> = corpus_parts.clone();
    parts.extend(common::named_fixtures());
    let found = common::parallel::map(&parts, |(file, path)| {
        let mut out = Vec::new();
        let mut frames = Vec::new();
        for placement in [IDENTITY, generic] {
            let part = read_step_file_placed(path, &placement).unwrap();
            let size = part.bounds().diagonal();
            frames.push((infer_part_frame(&part), size));
        }
        let (fields, off, text) = equivariance(&generic, &frames[0].0, &frames[1].0, frames[0].1);
        if !fields.is_empty() {
            out.push((file.to_string(), "equivariance", fields, off, text));
        }
        out
    });
    let mut problems = Vec::new();
    let mut seen = Vec::new();
    for (file, case, fields, off, text) in found.into_iter().flatten() {
        let entry = || {
            let mut e = serde_json::json!({"file": file, "case": case, "fields": fields});
            if fields.contains(&"origin") {
                e["origin_within"] =
                    serde_json::json!(format!("{:.0e}", off * 1.5).parse::<f64>().unwrap());
            }
            e
        };
        match known
            .iter()
            .position(|k| k["file"] == file.as_str() && k["case"] == case)
        {
            Some(i) => {
                seen.push(i);
                let k = &known[i];
                let listed: Vec<&str> = k["fields"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|f| f.as_str().unwrap())
                    .collect();
                let within = k["origin_within"].as_f64().unwrap_or(0.0);
                if listed != fields || (fields.contains(&"origin") && off > within) {
                    problems.push(format!("{file} {case} changed: {text}\n  now: {}", entry()));
                }
            }
            None => problems.push(format!("{file} {case}: {text}\n  needs: {}", entry())),
        }
    }
    for (i, k) in known.iter().enumerate() {
        let corpus_entry = common::load("corpus.json")["files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["file"] == k["file"]);
        if !seen.contains(&i) && !(corpus_entry && corpus.is_none()) {
            problems.push(format!("{k} is listed but now agrees: remove it"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// An open strip of three planes given as a solid. No volume of it is published (#874), but the
/// frame's own, about its centre, depends on round-off, sign included. Where that isn't positive
/// there is no centre, and no frame.
#[test]
fn an_open_strip_without_a_centre_has_no_frame() {
    use quiddity::kernel::brep::{Edge, Face, Loop, Solid};
    use quiddity::kernel::geom::{Curve, Frame, Surface, cross, sub, unit};
    let strip = |turn: &Placement| {
        let (mut faces, mut edges) = (Vec::new(), Vec::new());
        let profile = [[0.0, 0.0], [3.0, 0.0], [4.0, 2.0], [9.0, 2.0]];
        for side in profile.windows(2) {
            let [[a, c], [b, d]] = [side[0], side[1]];
            let corners = [[a, 0.0, c], [b, 0.0, d], [b, 2.0, d], [a, 2.0, c]];
            let p = corners.map(|p| apply(turn, p, true));
            let first = edges.len();
            for i in 0..4 {
                let (start, end) = (p[i], p[(i + 1) % 4]);
                let dir = unit(sub(end, start)).unwrap();
                let line = Curve::Line { origin: start, dir };
                let ends = (first + i, first + (i + 1) % 4);
                edges.push(Edge::new(line, start, end, ends, true, vec![start, end]));
            }
            let x = unit(sub(p[1], p[0])).unwrap();
            let y = unit(sub(p[3], p[0])).unwrap();
            let frame = Frame::new(p[0], x, y, cross(x, y));
            let boundary = Loop::new((first..first + 4).map(|e| (e, true)).collect());
            faces.push(Face::new(Surface::Plane { frame }, vec![boundary]));
        }
        quiddity::Part::new(faces, edges, vec![Solid::new(vec![0, 1, 2])])
    };
    let mut without = 0;
    for turn in 0..72 {
        let part = strip(&motion([1.0, 2.0, 3.0], 5.0 * f64::from(turn), [0.0; 3]));
        assert_eq!(part.solid_mass(0), None);
        if part.volume_centroid_for_frame().unwrap().0 <= 0.0 {
            without += 1;
            assert_eq!(infer_part_frame(&part), Err(FrameRefusal::NoMaterial));
        }
    }
    assert!(without > 0);
}

/// A frame's point transforms are inverse.
#[test]
fn frame_point_transforms_are_inverse() {
    let frame = PartFrame {
        origin: [10.0, 20.0, 30.0],
        x: [0.0, 1.0, 0.0],
        y: [0.0, 0.0, 1.0],
        z: [1.0, 0.0, 0.0],
        gauge: FrameGauge::Full,
    };
    assert_eq!(frame.to_local([14.0, 25.0, 36.0]), [5.0, 6.0, 4.0]);
    assert_eq!(frame.to_world([5.0, 6.0, 4.0]), [14.0, 25.0, 36.0]);
}

/// The working part is the caller's part in the frame's local coordinates, face for face and
/// edge for edge,
/// for one part of each gauge, as read and under the generic motion.
#[test]
fn working_part_is_the_caller_part_in_local_coordinates() {
    let generic = generic_motion();
    let dir = common::fixtures().join("parts/frames");
    for (file, gauge) in [
        ("asymmetric_bored_moved.step", FrameGauge::Full),
        ("box_moved.step", FrameGauge::Orthogonal),
        ("cylinder_rot_x37.step", FrameGauge::Axial),
    ] {
        let bytes = std::fs::read(dir.join(file)).unwrap();
        for placement in [IDENTITY, generic] {
            let caller = read_step_placed(&bytes, &placement).unwrap();
            let framed = prepare_framed_step(&bytes, &placement).unwrap();
            assert_eq!(framed.frame.gauge, gauge, "{file}");
            assert_eq!(framed.frame, infer_part_frame(&caller).unwrap(), "{file}");
            assert_eq!(framed.part.edges.len(), caller.edges.len(), "{file}");
            for (local, edge) in framed.part.edges.iter().zip(&caller.edges) {
                for (p, q) in [(local.start, edge.start), (local.end, edge.end)] {
                    let want = framed.frame.to_local(q);
                    assert!(
                        (0..3).all(|i| (p[i] - want[i]).abs() < 1e-8),
                        "{file}: {p:?} against {want:?}"
                    );
                }
            }
        }
    }
}

/// Framed recognition finds the bore of the full-gauge part, in local coordinates, wherever
/// the caller placed it; the sphere is refused for want of a direction.
#[test]
fn framed_recognition_follows_the_part() {
    let generic = generic_motion();
    let dir = common::fixtures().join("parts/frames");
    let bytes = std::fs::read(dir.join("asymmetric_bored_moved.step")).unwrap();
    let records: Vec<String> = [IDENTITY, generic]
        .iter()
        .map(|placement| {
            let framed = prepare_framed_step(&bytes, placement).unwrap().recognise();
            assert_eq!(framed.features.holes.len(), 1);
            let hole = serde_json::to_value(&framed.features.holes).unwrap();
            format!("{:?}", framed.features.defining["holes"]) + &hole["axis"].to_string()
        })
        .collect();
    assert_eq!(records[0], records[1]);
    let sphere = std::fs::read(dir.join("sphere.step")).unwrap();
    match prepare_framed_step(&sphere, &IDENTITY) {
        Err(FramedError::Frame(r)) => assert_eq!(r, FrameRefusal::NoAnalyticDirection),
        other => panic!("sphere: {:?}", other.map(|f| f.frame)),
    }
}

/// The default recognition reports the working part's faces under the caller's indices
/// (`correspondence::recognise`): the in-memory transform must preserve face numbering.
/// On every corpus part with a frame, each working face has the caller face's surface
/// kind and edges, and each of those edges' ends is the caller's carried into the frame (to 1e-6
/// of the part's size).
#[test]
fn working_faces_are_the_caller_faces_on_every_corpus_part() {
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
    let (mut checked, mut problems) = (0, Vec::new());
    let found = common::parallel::map(&files, |name| {
        let path = dir.join(name);
        let Ok(caller) = read_step_file_placed(&path, &IDENTITY) else {
            return None;
        };
        let Ok(framed) = quiddity::frames::prepare_framed_file(&path, &IDENTITY) else {
            return None;
        };
        let size = caller
            .edges
            .iter()
            .flat_map(|e| e.start.iter().chain(&e.end))
            .fold(1.0f64, |m, c| m.max(c.abs()));
        let mut out = Vec::new();
        for (i, (local, face)) in framed.part.faces.iter().zip(&caller.faces).enumerate() {
            let edges = caller.face_edges(i);
            if local.surface.kind() != face.surface.kind() || framed.part.face_edges(i) != edges {
                out.push(format!("{name}: face {i} is another face"));
                continue;
            }
            for e in edges {
                let (l, c) = (&framed.part.edges[e], &caller.edges[e]);
                for (p, q) in [(l.start, c.start), (l.end, c.end)] {
                    if largest_difference(p, framed.frame.to_local(q)) > 1e-6 * size {
                        out.push(format!("{name}: face {i} edge {e} at {p:?}, not {q:?}"));
                    }
                }
            }
        }
        Some(out)
    });
    for out in found.into_iter().flatten() {
        checked += 1;
        problems.extend(out);
    }
    assert!(checked > 90, "only {checked} corpus parts had a frame");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// #81: the AP242 minority angled faces must not choose roll, and a real placement must
/// carry the frame and the same fillet evidence. A 1° motion is deliberately inside the old
/// direction-class tolerance, so these copies must be transformed in memory, not re-exported.
#[test]
fn axis_majorities_and_intrinsic_frames_survive_sixty_and_one_degree_motions() {
    use quiddity::{correspondence, frames::RecordFrame};
    let corpus = common::corpus_dir();
    // For #120, tangent convex rounds at drafted wall angles and oblique runs are
    // fillets too. For #127, proved concave rounds and their caps join those retained
    // convex records; the complete face audit preserves every existing record.
    let mut cases = vec![
        (
            common::fixtures().join("nist_ctc_02_asme1_ap242-e2.stp.gz"),
            106,
            0,
            0,
        ),
        (
            common::fixtures().join("nist_ftc_07_asme1_ap242-e2.stp.gz"),
            // For #297, 16 internal R0.432 rounds (below the former 0.6 mm floor) join 63.
            79,
            4,
            5,
        ),
    ];
    if let Some(dir) = corpus {
        cases.extend([
            (dir.join("nist/nist_ctc_02_asme1_rc.stp"), 113, 0, 0),
            (dir.join("nist/nist_ftc_07_asme1_rd.stp"), 79, 4, 5),
        ]);
    }
    for (path, fillets, bosses, plates) in cases {
        let part = quiddity::read_step_file(&path).unwrap();
        let frame = infer_part_frame(&part).unwrap();
        assert!(
            [frame.x, frame.y, frame.z]
                .iter()
                .all(|a| a.iter().any(|c| c.abs() == 1.)),
            "{path:?}: {frame:?}"
        );
        let mut original_faces = None;
        for placement in [
            IDENTITY,
            motion([0., 0., 1.], 60., [12.3, -45.6, 78.9]),
            motion([0., 0., 1.], 1., [12.3, -45.6, 78.9]),
            motion([1., 0., 0.], 60., [12.3, -45.6, 78.9]),
            motion([1., 0., 0.], 1., [12.3, -45.6, 78.9]),
        ] {
            let moved = part.transformed(&placement).unwrap();
            let recognised = correspondence::recognise(&moved);
            let RecordFrame::Inferred(actual) = recognised.frame else {
                panic!("{path:?}: frame refused")
            };
            let (fields, _, why) = equivariance(
                &placement,
                &Ok(frame),
                &Ok(actual),
                part.bounds().diagonal(),
            );
            assert!(fields.is_empty(), "{path:?}: {why}");
            assert_eq!(
                recognised.features.fillets.len(),
                fillets,
                "{path:?}: {placement:?}"
            );
            assert_eq!(
                recognised.features.polygonal_bosses.len(),
                bosses,
                "{path:?}"
            );
            assert_eq!(recognised.features.plates.len(), plates, "{path:?}");
            let mut faces = recognised.features.defining["fillets"].clone();
            faces.sort();
            if let Some(original) = &original_faces {
                assert_eq!(&faces, original, "{path:?}");
            } else {
                original_faces = Some(faces);
            }
        }
        if path.file_name().unwrap() == "nist_ctc_02_asme1_ap242-e2.stp.gz" {
            let faces = original_faces.unwrap();
            for face in [
                391, 394, 396, 399, 475, 519, 522, 532, 542, 545, 548, 625, 626, 630, 631, 77, 78,
                79,
            ] {
                assert!(faces.contains(&vec![face]), "missing AP242 fillet {face}");
            }
            // rc's extra small fillet is its face 635, R1.092560827904 on a 2° cylinder.
            // That small feature is absent from this AP242 geometry, whose minimum cylinder
            // radius is 4.19 mm. Do not invent that record to match another edition.
            assert!(
                part.faces
                    .iter()
                    .filter_map(|f| match f.surface {
                        quiddity::kernel::geom::Surface::Cylinder { radius, .. } => Some(radius),
                        _ => None,
                    })
                    .all(|r| r > 4.18)
            );
        }
    }
}

#[test]
fn majority_frame_recovers_specify_fillets_and_parallel_support_chamfer() {
    use quiddity::{correspondence, frames::RecordFrame};
    let Some(dir) = common::corpus_dir() else {
        return;
    };
    for (file, family, count, faces) in [
        (
            "cadgenbench_inputs/cgb202.step.gz",
            "fillets",
            // For #127, 401 proved inside rounds join #120's 307 convex fillets.
            // For #307 (item 4), the walls of two concentric arc slots (R76 and R85, 9 mm
            // apart) between R3 corner rounds were claimed as inside rounds through
            // `curved_wall_corner`; they are slot walls, 25 to 28 times the radius of the
            // rounds they touch, so nine patches leave the count.
            699,
            vec![
                1248, 1250, 1453, 1464, 1473, 1475, 1477, 1623, 1631, 2056, 2057,
            ],
        ),
        // For #127, 34 proved inside rounds join #120's forty convex fillets.
        // For #297, 29 R0.5 rounds (below the former 0.6 mm floor) join those 74.
        // For #307 (item 7), five more patches (four rounds at slot and arc-wall ends) join those 103.
        ("cadgenbench_inputs/cgb207.step", "fillets", 108, vec![176]),
        ("mfcadpp/10252.step", "oriented_chamfers", 1, vec![2]),
    ] {
        let part = quiddity::read_step_file(&dir.join(file)).unwrap();
        let recognised = correspondence::recognise(&part);
        let RecordFrame::Inferred(frame) = recognised.frame else {
            panic!("{file}: frame refused")
        };
        assert!(
            [frame.x, frame.y, frame.z]
                .iter()
                .all(|a| a.iter().any(|c| c.abs() == 1.)),
            "{file}"
        );
        let found = &recognised.features.defining[family];
        // #159 groups interrupted torus arcs; retain the original patch-coverage
        // requirement rather than reducing the historical feature floor.
        let patch_count = if family == "fillets" {
            super::inventory_floor::fillet_patch_count(&part, found)
        } else {
            found.len()
        };
        assert_eq!(patch_count, count, "{file}/{family}");
        for face in faces {
            assert!(
                found.contains(&vec![face]),
                "{file}: missing {family}:{face}"
            );
        }
        if file == "cadgenbench_inputs/cgb202.step.gz" {
            // For #127, all seventeen inward R3 cylinders #89 excluded now pass the
            // full inside-round proof. Pin their concave records (some carry spherical
            // caps); the eleven genuinely convex recovered faces remain above.
            for face in [
                29, 31, 46, 571, 657, 662, 806, 876, 890, 984, 998, 1069, 1087, 1092, 1104, 1225,
                1346,
            ] {
                assert_eq!(part.frame_points_outward(face), Some(false), "face {face}");
                let index = found.iter().position(|fs| fs.contains(&face)).unwrap();
                let fillet = &recognised.features.fillets[index];
                assert_eq!((fillet.radius, fillet.side), (3., "concave"), "face {face}");
            }
        }
        if family == "oriented_chamfers" {
            let chamfer = &recognised.features.oriented_chamfers[0];
            assert_eq!(
                (chamfer.length, chamfer.leg1, chamfer.leg2, chamfer.angle),
                (18.694, 0.54, 0.54, 45.)
            );
            assert_eq!(*chamfer.corner, [31.254, 12.205, 0.]);
        }
    }
}

#[test]
fn corpus_direction_sets_keep_their_winning_frames() {
    let Some(dir) = common::corpus_dir() else {
        return;
    };
    for (file, expected_y) in [
        // cgb203's roll is a six-way tie among equal tiny cylinders (0.172 mm² each, axes at
        // 2.4°, 28.1°, 53.8°, 79.5°, 130.9° and 156.7°), broken by round-off. #670's closed
        // shell puts the centroid on the symmetry axis (it was 3.8e-4 mm off), which leaves the
        // tie visible: the gauge now reads orthogonal and y moves from the 79.5° axis to the
        // 28.1° one, deliberately. Draftwright's drawing of it is byte-identical. The strips
        // since read the walk each face was measured on (#815): the centroid moved by 2.5e-6 mm,
        // nearer the axis again (3.4e-7 to 2.3e-7 mm), and y to the 130.9° axis.
        (
            "cadgenbench_inputs/cgb203.step",
            [-0.6553269367912741, 0.755345355394316, 0.],
        ),
        // #91: cgb217's vote (98, the 45-degree rounds) settles Z; its roll goes to the
        // 13.07-degree set of its cross bores and largest walls (93 votes), whose box is 0.80
        // times the 45-degree box (the file axes' 96-vote box is 0.83 times it).
        (
            "cadgenbench_inputs/cgb217.step.gz",
            [-0.9741017810080629, -0.22610997376701458, 0.],
        ),
        // Distinct-surface maxima over every candidate basis: cgb203 5 > file 4,
        // connector 19 > file 17; no less-voted roll about their leading lines has a smaller
        // box. cgb241 (20 > file 18) keeps its file-axis outline: tests/internal/frames.rs
        // `tightest_roll_keeps_plates_and_sheets_on_their_outline`.
        ("cadgenbench_inputs/cgb241.step", [-1., 0., 0.]),
        (
            "cadgenbench/threaded_connector_109.step",
            [-0.45979133716192094, -0.8880269851028474, 0.],
        ),
    ] {
        let part = quiddity::read_step_file(&dir.join(file)).unwrap();
        let frame = infer_part_frame(&part).unwrap();
        assert!(
            largest_difference(frame.y, expected_y) < 1e-10,
            "{file}: {frame:?}"
        );
        let placement = motion([0., 0., 1.], 1., [12.3, -45.6, 78.9]);
        let moved = part.transformed(&placement).unwrap();
        let (fields, _, why) = equivariance(
            &placement,
            &Ok(frame),
            &infer_part_frame(&moved),
            part.bounds().diagonal(),
        );
        assert!(fields.is_empty(), "{file}: {why}");
    }
}

/// Equal complete direction sets must choose the file axes. Each box has six distinct planes; their four Z planes are shared
/// direction support, so both competing bases have exactly eight distinct surfaces.
#[test]
fn exact_surface_support_tie_prefers_file_axes() {
    use quiddity::kernel::{brep::Part, geom::Surface};
    let source =
        quiddity::read_step_file(&common::fixtures().join("parts/frames/box_rot_x30.step"))
            .unwrap();
    assert_eq!(source.faces.len(), 6);
    assert!(
        source
            .faces
            .iter()
            .all(|f| matches!(f.surface, Surface::Plane { .. }))
    );
    let first = source
        .transformed(&motion([1., 0., 0.], -30., [0.; 3]))
        .unwrap();
    let second = first
        .transformed(&motion([0., 0., 1.], 30., [100., 100., 100.]))
        .unwrap();
    let mut faces = first.faces.clone();
    let mut edges = first.edges.clone();
    let mut solids = first.solids.clone();
    let vertex_offset = edges
        .iter()
        .map(|e| e.vertices.0.max(e.vertices.1))
        .max()
        .unwrap()
        + 1;
    for mut face in second.faces.clone() {
        face.solid = face.solid.map(|i| i + solids.len());
        for wire in &mut face.loops {
            for (edge, _) in &mut wire.edges {
                *edge += edges.len();
            }
        }
        for (edge, _) in &mut face.pcurves {
            *edge += edges.len();
        }
        faces.push(face);
    }
    for mut solid in second.solids.clone() {
        for face in &mut solid.faces {
            *face += first.faces.len();
        }
        solids.push(solid);
    }
    for mut edge in second.edges.clone() {
        edge.vertices.0 += vertex_offset;
        edge.vertices.1 += vertex_offset;
        edges.push(edge);
    }
    let part = Part::new(faces, edges, solids);
    let frame = infer_part_frame(&part).unwrap();
    assert!(
        [frame.x, frame.y, frame.z]
            .iter()
            .all(|a| a.iter().any(|c| c.abs() == 1.)),
        "{frame:?}"
    );
}

/// The oblique channel's coplanar patches used to outvote the file axes 17:16 by face.
/// Its complete basis has only 10 distinct supports against 15 on the file axes. Pin
/// the real slot, its recess, the void and the angled step that the split-face vote lost.
#[test]
fn split_channel_surfaces_do_not_outvote_file_axes() {
    let Some(dir) = common::corpus_dir() else {
        return;
    };
    let part = quiddity::read_step_file(&dir.join("mfcadpp_regressions/11512.step")).unwrap();
    let frame = infer_part_frame(&part).unwrap();
    assert!(
        [frame.x, frame.y, frame.z]
            .iter()
            .all(|a| a.iter().any(|c| c.abs() == 1.)),
        "{frame:?}"
    );
    let recognised = quiddity::correspondence::recognise(&part);
    assert_eq!(recognised.features.plates.len(), 1);
    assert_eq!(recognised.features.risers.len(), 2);
    assert_eq!(recognised.features.chamfers.len(), 1);
    assert!(recognised.features.oriented_chamfers.is_empty());
    assert!(recognised.features.fillets.is_empty());
    // The former fillet was an inward-facing (concave) R1 cylinder, not an external round.
    assert_eq!(part.frame_points_outward(28), Some(false));
    // Face 16 is the angled cut's concave blind cap, perpendicular to the slant run.
    assert_eq!(part.arc(32, 16), Some(quiddity::kernel::brep::Arc::Concave));
    let slant = quiddity::features::bevel::classify_bevel(&part, 32).unwrap();
    let cap = quiddity::features::planes::axis_aligned_axis(&part, 16).unwrap();
    assert_eq!(cap.0, slant.edge_axis);
    assert_eq!(part.faces[16].solid, part.faces[32].solid);
    for (family, faces) in [
        ("rectangular_blind_slots", vec![18, 19, 20, 29]),
        ("section_recesses", vec![18, 19, 20, 29]),
        ("interior_voids", vec![13, 14]),
        ("angled_steps", vec![32, 16]),
    ] {
        assert!(
            recognised.features.defining[family].contains(&faces),
            "{family}: {faces:?}"
        );
    }
}

/// #91: three parallel 30-degree slots (14 distinct surfaces) outvote their plate (6), and a
/// 17-degree slot outvotes its two plates (10 against 8), but the vote only settles the leading
/// line (Z). About it, the plate's own roll has the smaller box around the material (0.53 and
/// 0.44 times the slots' box) and sets the frame. cgb241's sheet keeps its file-axis outline
/// (box 0.94 times that of its 27.4-degree bend walls, 18 votes against 20). The rule never
/// reads the file's axes: a generic motion carries every one of these frames exactly.
#[test]
fn tightest_roll_keeps_plates_and_sheets_on_their_outline() {
    let root = common::fixtures();
    let mut paths = vec![
        // #503: an orthogonal gauge's y sign comes from the part's faces, not the file's axes.
        (root.join("golden_oriented_slots.step"), [0., -1., 0.]),
        (root.join("parts/3f89fd15d4993366.step.gz"), [0., -1., 0.]),
    ];
    if let Some(dir) = common::corpus_dir() {
        paths.push((dir.join("cadgenbench_inputs/cgb241.step"), [-1., 0., 0.]));
    }
    for (path, expected_y) in paths {
        let part = quiddity::read_step_file(&path).unwrap();
        let frame = infer_part_frame(&part).unwrap();
        assert_eq!(frame.x, [0., 0., 1.], "{path:?}");
        assert!(
            largest_difference(frame.y, expected_y) < 1e-12,
            "{path:?}: {frame:?}"
        );
        let placement = motion([1., 2., 3.], 37., [123.456, -78.9, 41.3]);
        let moved = part.transformed(&placement).unwrap();
        let moved_frame = infer_part_frame(&moved).unwrap();
        for (a, b) in [
            (frame.x, moved_frame.x),
            (frame.y, moved_frame.y),
            (frame.z, moved_frame.z),
        ] {
            let carried = apply(&placement, a, false);
            // An orthogonal gauge may reverse a representative axis; a full one may not.
            let along = carried.iter().zip(&b).map(|(p, q)| p * q).sum::<f64>();
            assert!(
                (along.abs() - 1.).abs() < 1e-9 && (frame.gauge != FrameGauge::Full || along > 0.),
                "{path:?}: {frame:?} -> {moved_frame:?}"
            );
        }
        assert_eq!(frame.gauge, moved_frame.gauge, "{path:?}");
    }
}

/// A thin fin whose skin loses a strip on the walk for its moments. They are withheld in public,
/// and its area is not: the frame and the skin's record are as they were before moments were
/// withheld, and the fingerprints' scale is the part's, not that of the faces round the skin.
#[test]
fn a_face_with_an_area_but_no_public_moments_keeps_its_frame_and_scale() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("crates/haecceity/tests/fixtures/thin_fin_moments_lose_a_strip.step.gz");
    let part = quiddity::read_step_file(&path).unwrap();
    assert!(part.face_moments(0).is_none() && part.face_mass(0).is_some());
    let frame = infer_part_frame(&part).unwrap();
    let axes = [[0., -1., 0.], [-1., 0., 0.], [0., 0., -1.]];
    for (got, want) in [frame.x, frame.y, frame.z].into_iter().zip(axes) {
        assert!(largest_difference(got, want) < 1e-9, "{frame:?}");
    }
    // The fin's centre, but for the walk that loses the strip: 3e-4 mm.
    assert!(largest_difference(frame.origin, [60., 11., 0.009_617]) < 1e-3);
    let options = quiddity::RecognitionOptions::default();
    let found = quiddity::serve::recognise_file_with(path.to_str().unwrap(), &options);
    let found = found.unwrap().0;
    let families = found.document.records.iter().map(|r| r.family.as_str());
    assert_eq!(families.collect::<Vec<_>>(), ["freeform_surfaces"]);
    let fingerprints = &found.recognition.fingerprints;
    // √(6000.075 + 4.724) mm.
    assert!((fingerprints.scale - 77.4906).abs() < 1e-3);
    let skin = &fingerprints.faces[0];
    assert!((skin.area.unwrap() - 6000.075).abs() < 1e-3);
    assert_eq!(skin.normal, None);
}

/// A bar 7.3 mm long with a step and a half-round top, radius 1.5 mm. The top is a spline with a
/// narrow knot span, and the front edge of the bottom has parameter curves as its master.
const NARROW_SPAN: &str = "tests/fixtures/narrow_knot_span_bar.step";

/// The bar's profile, its volume, the area of its top and that of the whole solid.
fn bar_sizes() -> [f64; 4] {
    let (radius, length) = (1.5_f64, 7.3);
    let profile = 14. + std::f64::consts::FRAC_PI_2 * radius.powi(2);
    let top = std::f64::consts::PI * radius * length;
    [
        profile,
        profile * length,
        top,
        2. * profile + top + 14. * length,
    ]
}

fn assert_bar_frame(frame: &PartFrame, at: &Placement) {
    // The centres of the two blocks and the half round, by area of the profile.
    let profile = bar_sizes()[0];
    let origin = [13.75 / profile, 3.65, -21.25 / profile];
    assert!(
        largest_difference(frame.origin, apply(at, origin, true)) < 1e-9,
        "{frame:?}"
    );
}

/// Face 0 has no area and the solid no volume, centre, inertia or body key.
fn nothing_measured(part: &quiddity::kernel::brep::Part) {
    assert!(part.face_mass(0).is_none() && part.face_moments(0).is_none());
    assert!(part.face_projected_moments(0, [0., 0., 1.]).is_none());
    assert!(part.solid_mass(0).is_none() && part.solid_mass_open_ok(0).is_none());
    assert!(part.solid_mass_for_key(0).is_none() && part.solid_inertia(0).is_none());
    assert!(part.volume_centroid().is_none());
}

/// #862. The top has no area and the solid no volume, but the part has its frame.
#[test]
fn a_face_with_a_narrow_knot_span_leaves_the_part_its_frame() {
    let part = quiddity::read_step_file(std::path::Path::new(NARROW_SPAN)).unwrap();
    let moved = part.transformed(&generic_motion()).unwrap();
    // The copy for the frame leaves nothing behind on the part or on its recognition view.
    for (part, at) in [(&part, IDENTITY), (&moved, generic_motion())] {
        for part in [part, part.recognition_part()] {
            nothing_measured(part);
            assert_bar_frame(&infer_part_frame(part).unwrap(), &at);
            nothing_measured(part);
        }
    }
}

/// #862. What the frame's copy measured is in no document: no area, volume or body key. The same
/// bar without the narrow span has them all, and the same frame, level and plate.
#[test]
fn nothing_measured_for_the_frame_is_published() {
    fn numbers(value: &serde_json::Value, out: &mut Vec<f64>) {
        match value {
            serde_json::Value::Number(n) => out.extend(n.as_f64()),
            serde_json::Value::Array(a) => a.iter().for_each(|v| numbers(v, out)),
            serde_json::Value::Object(o) => o.values().for_each(|v| numbers(v, out)),
            _ => {}
        }
    }
    let [_, volume, top, area] = bar_sizes();
    let narrow = std::fs::read_to_string(NARROW_SPAN).unwrap();
    let plain = narrow.replace(",0.3,0.301,", ",0.3,0.35,");
    assert_ne!(plain, narrow);
    let options = quiddity::RecognitionOptions::default();
    let read = |text: &str| {
        let part = quiddity::kernel::step::read_step(text.as_bytes()).unwrap();
        let found = quiddity::recognise_with(&part, &options);
        let evidence = [false, true].map(|framed| {
            serde_json::to_value(quiddity::evidence_with(&part, framed, &options).unwrap()).unwrap()
        });
        let document = quiddity::recognition::document(&found, part.faces.len());
        let mut printed = Vec::new();
        numbers(&serde_json::to_value(&document).unwrap(), &mut printed);
        numbers(&serde_json::to_value(&found).unwrap(), &mut printed);
        evidence.iter().for_each(|e| numbers(e, &mut printed));
        let shapes = document
            .records
            .iter()
            .map(|r| (r.family.clone(), r.faces.clone()));
        let shapes: Vec<_> = shapes.filter(|(_, faces)| *faces != [0]).collect();
        let has = |want: f64| printed.iter().any(|x| (x - want).abs() < 1e-6 * want);
        (shapes, [volume, top, area].map(has))
    };
    let (shapes, printed) = read(&narrow);
    let (plain_shapes, plain_printed) = read(&plain);
    assert_eq!(plain_printed, [true; 3]);
    assert_eq!(printed, [false; 3]);
    assert_eq!(shapes, plain_shapes);
}

/// #862. The caller's integration budget holds for the walk that only the frame needs.
#[test]
fn a_frame_over_a_narrow_knot_span_keeps_to_the_integration_budget() {
    let part = quiddity::read_step_file(std::path::Path::new(NARROW_SPAN)).unwrap();
    let part = part.recognition_part();
    let work = part.for_frame().unwrap().with_integration_budget(u64::MAX);
    let work = work.integration_budget().unwrap().work.clone();
    let others = *work[1..].iter().max().unwrap();
    assert!(work[0] > others, "{work:?}");
    for (limit, framed) in [(work[0], true), (work[0] - 1, false), (others, false)] {
        let bounded = part.with_integration_budget(limit);
        assert!(bounded.integration_budget().unwrap().refused.is_empty());
        match infer_part_frame(&bounded) {
            Ok(frame) if framed => assert_bar_frame(&frame, &IDENTITY),
            Err(FrameRefusal::IntegrationBudget) if !framed => {}
            other => panic!("{limit}: {other:?}"),
        }
    }
}

/// #862. Where another face has no area either there is no frame, and no copy is made for one.
#[test]
fn a_second_unmeasured_face_beside_a_narrow_knot_span_leaves_no_frame() {
    use quiddity::kernel::{brep::Part, geom::Surface};
    let bar = quiddity::read_step_file(std::path::Path::new(NARROW_SPAN)).unwrap();
    let bar = Part::new(bar.faces, bar.edges, bar.solids);
    assert!(bar.for_frame().is_some());
    let mut faces = bar.faces;
    let Surface::Plane { frame } = faces[5].surface else {
        panic!("the wall under the round top")
    };
    faces[5].surface = Surface::Cylinder { frame, radius: 0. };
    let part = Part::new(faces, bar.edges, bar.solids);
    assert!(part.face_mass(5).is_none());
    assert!(part.for_frame().is_none());
    assert_eq!(
        infer_part_frame(&part).unwrap_err(),
        FrameRefusal::UnmeasuredFace
    );
}

/// The true centre of a column from z = -10 up to a spline lid: x from 3 to 55 mm, y from 4 to 27.
/// The lid is bilinear between the heights given over its uneven grid.
fn column_centre(heights: impl Fn(usize, usize) -> f64) -> [f64; 3] {
    let (xs, ys) = ([0., 10., 40., 60.], [0., 20., 30.]);
    let (mut volume, mut first) = (0., [0.; 3]);
    for i in 0..3 {
        for j in 0..2 {
            let (x0, x1) = (f64::max(xs[i], 3.), f64::min(xs[i + 1], 55.));
            let (y0, y1) = (f64::max(ys[j], 4.), f64::min(ys[j + 1], 27.));
            // Two Gauss nodes each way: exact, as no integrand is above quadratic in x or y.
            for (p, q) in [(-1., -1.), (-1., 1.), (1., -1.), (1., 1.)] {
                let x = 0.5 * (x0 + x1 + p * (x1 - x0) / 3_f64.sqrt());
                let y = 0.5 * (y0 + y1 + q * (y1 - y0) / 3_f64.sqrt());
                let (u, v) = (
                    (x - xs[i]) / (xs[i + 1] - xs[i]),
                    (y - ys[j]) / (ys[j + 1] - ys[j]),
                );
                let z = (1. - u) * ((1. - v) * heights(i, j) + v * heights(i, j + 1))
                    + u * ((1. - v) * heights(i + 1, j) + v * heights(i + 1, j + 1));
                let weight = 0.25 * (x1 - x0) * (y1 - y0);
                volume += weight * (z + 10.);
                first[0] += weight * (z + 10.) * x;
                first[1] += weight * (z + 10.) * y;
                first[2] += weight * 0.5 * (z * z - 100.);
            }
        }
    }
    first.map(|m| m / volume)
}

/// The edges of these lids end 0.05 mm short of their corners, so the knot cells give the lid no
/// area and the solid gets no volume (#806). The part has its frame about its true centre all the
/// same, on a flat lid and on a warped one, and nothing measured for it gets out.
#[test]
fn a_lid_with_open_corners_leaves_the_part_its_frame() {
    let flat = |i: usize, j: usize| 0.3 * [0., 10., 40., 60.][i] + 0.1 * [0., 20., 30.][j];
    let warped = |i: usize, j: usize| [0., 6., 2., 9.][i] * [1., 0.2, 1.3][j];
    for (name, centre) in [
        ("open_corners_flat_lid.step", column_centre(flat)),
        ("open_corners_warped_lid.step", column_centre(warped)),
    ] {
        let part = quiddity::read_step_file(&common::fixtures().join(name)).unwrap();
        let moved = part.transformed(&generic_motion()).unwrap();
        for (part, at) in [(&part, IDENTITY), (&moved, generic_motion())] {
            nothing_measured(part);
            let frame = infer_part_frame(part).unwrap();
            // The corners are worth 1e-5 mm of the centre.
            let off = largest_difference(frame.origin, apply(&at, centre, true));
            assert!(off < 1e-4, "{name}: {off}");
            let walls = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]].map(|a| apply(&at, a, false));
            for axis in [frame.x, frame.y, frame.z] {
                let along = |wall: &[f64; 3]| {
                    (0..3).map(|i| axis[i] * wall[i]).sum::<f64>().abs() > 1. - 1e-9
                };
                assert!(walls.iter().any(along), "{name}: {frame:?}");
            }
            nothing_measured(part);
        }
        let found = quiddity::recognise_with(&part, &quiddity::RecognitionOptions::default());
        let document = quiddity::recognition::document(&found, part.faces.len());
        let refused = document
            .records
            .iter()
            .filter(|r| r.family == "unmeasured_face_refusals");
        assert_eq!(
            refused.map(|r| r.faces.clone()).collect::<Vec<_>>(),
            [vec![0]],
            "{name}"
        );
    }
}

/// Both splines of this block are crumpled inside, though their edges meet exactly. The upper one
/// is a whole net, the lower one a strip of a net that closes round below the block. Neither has an
/// area, as the grid of their knots can't resolve the folds. Both are walked for the frame.
#[test]
fn faces_crumpled_inside_leave_the_part_its_frame() {
    let path = common::fixtures().join("crumpled_inside_block.step");
    let part = quiddity::read_step_file(&path).unwrap();
    nothing_measured(&part);
    assert!(part.face_mass(1).is_none() && part.face_moments(1).is_none());
    let frame = infer_part_frame(&part).unwrap();
    // Integrated from the control points in fractions, outside haecceity. With flat faces it would
    // be 0.004 and 0.007 mm off in x and z.
    let centre = [29.995833927148, 15.000036901342, 0.007495868553];
    assert!(largest_difference(frame.origin, centre) < 1e-9, "{frame:?}");
    nothing_measured(&part);
    assert!(part.face_mass(1).is_none());
}

/// A column under a lid with open corners, with a spline in place of each plane, has nothing to take
/// a direction from. No copy is walked for its frame then: the caller's budget would refuse that
/// walk, and say so.
#[test]
fn a_part_without_a_plane_or_cylinder_walks_no_copy_for_a_frame() {
    use quiddity::kernel::{brep::Part, geom::Surface, nurbs::NurbsSurface};
    let path = common::fixtures().join("open_corners_warped_lid.step");
    let column = quiddity::read_step_file(&path).unwrap();
    let (mut faces, knots) = (column.faces, vec![-100., -100., 100., 100.]);
    for face in &mut faces {
        let Surface::Plane { frame } = face.surface else {
            continue;
        };
        let at =
            |u: f64, v: f64| [0, 1, 2].map(|i| frame.origin[i] + u * frame.x[i] + v * frame.y[i]);
        let points = [-100., 100.]
            .map(|u| vec![at(u, -100.), at(u, 100.)])
            .to_vec();
        let weights = vec![vec![1.; 2]; 2];
        let sheet = NurbsSurface::new(1, 1, points, weights, knots.clone(), knots.clone());
        face.surface = Surface::Freeform {
            surface: Box::new(sheet.unwrap()),
            kind: "BSPLINE",
        };
    }
    let part = Part::new(faces, column.edges, column.solids);
    let part = part.recognition_part();
    // Only the lid is left without an area, and a copy could be walked.
    assert!(part.face_mass(0).is_none());
    assert!((1..part.faces.len()).all(|face| part.face_mass(face).is_some()));
    let copy = part.for_frame().unwrap();
    assert!(copy.face_mass(0).is_some());
    let work = copy.with_integration_budget(u64::MAX);
    let work = work.integration_budget().unwrap().work.clone();
    let others = *work[1..].iter().max().unwrap();
    assert!(work[0] > others, "{work:?}");
    let bounded = part.with_integration_budget(others);
    assert!(bounded.integration_budget().unwrap().refused.is_empty());
    for part in [part, &bounded] {
        assert_eq!(
            infer_part_frame(part).unwrap_err(),
            FrameRefusal::UnmeasuredFace
        );
    }
}

/// The search for a point on the folded floor stalls (#815). 0.7.3 took its area from the walk all
/// the same, and put the frame of this prism a quarter of its size off its centre: it gets none.
#[test]
fn a_stalled_search_leaves_no_frame() {
    let path = common::fixtures().join("stalled_foot_prism.step");
    let part = quiddity::read_step_file(&path).unwrap();
    nothing_measured(&part);
    assert!(part.recognition_part().for_frame().is_some());
    assert_eq!(
        infer_part_frame(&part).unwrap_err(),
        FrameRefusal::UnmeasuredFace
    );
}
