//! #127: CTC-05's non-tangent R8-inch surfaces must reach the document as profiles.
use super::common;
use quiddity::correspondence;
use quiddity::kernel::geom::{self, Surface, V3};
use quiddity::recognition::{self, FaceAccounting};

fn direction(value: &serde_json::Value) -> V3 {
    match value.as_str() {
        Some("x") => [1., 0., 0.],
        Some("y") => [0., 1., 0.],
        Some("z") => [0., 0., 1.],
        _ => serde_json::from_value(value.clone()).unwrap(),
    }
}

#[test]
fn ctc05_four_r203_2_faces_are_convex_profiles_with_intrinsic_axes() {
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let original = quiddity::read_step_file(&dir.join("nist/nist_ctc_05_asme1_rd.stp")).unwrap();
    for degrees in [0_f64, 27.4] {
        let (s, c) = degrees.to_radians().sin_cos();
        let part = original
            .transformed(&[[c, 0., s, 12.], [0., 1., 0., -4.], [-s, 0., c, 7.]])
            .unwrap();
        for reading in [
            correspondence::recognise(&part),
            correspondence::caller_space_recognise(&part),
        ] {
            let doc = recognition::document(&reading, part.faces.len());
            for face in [14, 15, 168, 169] {
                let profiles: Vec<_> = doc
                    .records
                    .iter()
                    .filter(|r| r.family == "cylindrical_profiles" && r.faces.contains(&face))
                    .collect();
                assert_eq!(profiles.len(), 1, "face {face}, {degrees} degrees");
                let r = profiles[0];
                assert_eq!(r.record_type, "CylindricalProfile");
                assert_eq!(r.faces, vec![face]);
                assert_eq!(r.parameters["faces"], serde_json::json!([face]));
                assert_eq!(r.parameters["radius"], 203.2);
                assert_eq!(r.parameters["side"], "convex");
                let Surface::Cylinder { frame, .. } = part.faces[face].surface else {
                    panic!()
                };
                let axis = direction(&r.parameters["axis"]);
                assert!(geom::cross(axis, frame.z).iter().all(|x| x.abs() < 1e-10));
                let point: V3 = serde_json::from_value(r.parameters["axis_point"].clone()).unwrap();
                assert!(geom::norm(geom::cross(geom::sub(point, frame.origin), frame.z)) < 0.001);
                let (u0, u1, _, _) = part.uv_bounds(face).unwrap();
                assert!((r.parameters["sweep"].as_f64().unwrap() - (u1 - u0)).abs() < 1e-10);
                let FaceAccounting::Feature { record_ids } =
                    &doc.face_accounting.as_ref().unwrap()[face]
                else {
                    panic!("profile lacks accounting")
                };
                assert!(record_ids.contains(&r.id));
                assert!(
                    doc.records
                        .iter()
                        .filter(|r| r.faces.contains(&face))
                        .all(|r| r.family == "cylindrical_profiles")
                );
                let fp = reading
                    .fingerprints
                    .features
                    .iter()
                    .find(|fp| fp.id == r.id)
                    .unwrap();
                assert_eq!(fp.faces, vec![face]);
                assert_eq!(fp.sizes["radius"], 203.2);
                assert_eq!(fp.traits["side"], "convex");
            }
        }
    }
}

#[test]
fn a_half_round_groove_is_a_profile_in_every_pose() {
    // Exactly half a turn: before #879 the last digit of its sweep decided whether it was read.
    use quiddity::kernel::brep::Part;
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/half_round_groove.step");
    let part = quiddity::read_step_file(&path).unwrap();
    let groove = (0..part.faces.len())
        .find(|&f| matches!(part.faces[f].surface, Surface::Cylinder { .. }))
        .unwrap();
    let check = |part: &Part, what: &str| {
        let features = quiddity::features::recognise(part);
        let [profile] = features.cylindrical_profiles.as_slice() else {
            panic!("{what}: {:?}", features.cylindrical_profiles);
        };
        assert_eq!((profile.radius, profile.side), (6., "concave"), "{what}");
        assert_eq!(profile.faces, vec![groove], "{what}");
        assert!((profile.sweep - std::f64::consts::PI).abs() < 1e-7);
        let doc = recognition::document(&correspondence::recognise(part), part.faces.len());
        let published = doc.records.iter().filter(|r| r.faces.contains(&groove));
        let families: Vec<_> = published.map(|r| r.family.to_string()).collect();
        assert_eq!(families, ["cylindrical_profiles"], "{what}");
    };
    for start in 0..part.faces[groove].loops[0].edges.len() {
        let mut faces = part.faces.clone();
        faces[groove].loops[0].edges.rotate_left(start);
        let part = Part::new(faces, part.edges.clone(), part.solids.clone());
        let axes = [[0., 0., 1.], [1., 2., 3.], [-2., 1., 0.4], [3., -1., 2.]];
        for (i, axis) in axes.into_iter().enumerate() {
            for (degrees, distance) in [
                (0., 0.),
                (0., 1e-9),
                (11.7, 1e-7),
                (37.3, 1_000.),
                (61.7, 3_000.),
                (88.1, 10_000.),
                (143.9, 10_000.),
            ] {
                let [x, y, z] = geom::unit(axis).unwrap();
                let (s, c) = f64::to_radians(degrees).sin_cos();
                let t = 1. - c;
                let to = [0.7 * distance, -0.6 * distance, 0.4 * distance];
                let moved = part
                    .transformed(&[
                        [t * x * x + c, t * x * y - s * z, t * x * z + s * y, to[0]],
                        [t * x * y + s * z, t * y * y + c, t * y * z - s * x, to[1]],
                        [t * x * z - s * y, t * y * z + s * x, t * z * z + c, to[2]],
                    ])
                    .unwrap();
                check(
                    &moved,
                    &format!("start {start}, axis {i}, {degrees}, {distance}"),
                );
            }
        }
    }
}

#[test]
fn ctc05_round_pocket_ends_are_profiles_in_every_version_and_pose() {
    // The pockets' own records leave `end_radius` empty, so only the profiles state the R19.05 of
    // these exact half turns. Rounding used to decide whether they did.
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    for file in [
        "nist/nist_ctc_05_asme1_rd.stp",
        "nist_ap242/nist_ctc_05_asme1_ap242.stp",
    ] {
        let original = quiddity::read_step_file(&dir.join(file)).unwrap();
        for (degrees, distance) in [(0., 0.), (0., 1e-9), (11.7, 1_000.), (61.7, 3_000.)] {
            let (s, c) = f64::to_radians(degrees).sin_cos();
            let part = original
                .transformed(&[
                    [c, 0., s, distance],
                    [0., 1., 0., -0.6 * distance],
                    [-s, 0., c, 0.4 * distance],
                ])
                .unwrap();
            let features = quiddity::features::recognise(&part);
            let ends = features.cylindrical_profiles.iter();
            assert_eq!(
                ends.filter(|p| (p.radius, p.side) == (19.05, "concave"))
                    .count(),
                2,
                "{file}, {degrees}, {distance}"
            );
        }
    }
}

#[test]
fn cgb242s_three_open_spot_faces_each_keep_their_round_end() {
    // Alike in the part, and exact half turns: rounding used to keep one and lose two.
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let part = quiddity::read_step_file(&dir.join("cadgenbench_inputs/cgb242.step.gz")).unwrap();
    let features = quiddity::features::recognise(&part);
    let ends: Vec<_> = features
        .cylindrical_profiles
        .iter()
        .filter(|p| (p.radius, p.side) == (7.5, "concave"))
        .map(|p| p.faces.clone())
        .collect();
    for faces in [vec![166], vec![170, 171], vec![183]] {
        assert!(ends.contains(&faces), "{faces:?}: {ends:?}");
    }
}
