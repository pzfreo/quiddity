//! Face moments: the area, centroid and second moments of faces whose values are known
//! independently, in more than one placement.

mod common;

use haecceity::step::read_step_file;

/// The three S1 pcurves of #17 delimit a triangle on the file's degree-(1,6)
/// spline. Tensor Gauss integration of the surface Jacobian, position and
/// centred tensor on that triangle gives these references at orders 8, 16
/// and 32. Both placements must retain the selected area and all its moments.
#[test]
fn tiny_declared_spline_triangle_keeps_its_moments_away_from_the_origin() {
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let part = read_step_file(&dir.join("cadgenbench/threaded_connector_109.step")).unwrap();
    assert_eq!(part.face_source(0).unwrap().entity, 17);
    let origin = [51.56, 0.04771, 367.61423];
    let placed = part
        .transformed(&[
            [1., 0., 0., -origin[0]],
            [0., 1., 0., -origin[1]],
            [0., 0., 1., -origin[2]],
        ])
        .unwrap();
    let centre = [51.559984959625815, 0.04771000100467721, 367.61422777543277];
    let tensor = [
        [9.47942887e-19, -7.74988935e-17, -1.51942339e-18],
        [-7.74988935e-17, 1.8015568032873e-14, 3.53208562e-16],
        [-1.51942339e-18, 3.53208562e-16, 6.92491561e-18],
    ];
    for (p, offset) in [(&part, [0.; 3]), (&placed, origin)] {
        let m = p.face_moments(0).expect("selected triangle has moments");
        assert!((m.area / 3.307124882796035e-8 - 1.).abs() < 1e-8);
        assert!((m.area / p.face_mass(0).unwrap()[0] - 1.).abs() < 1e-8);
        for (i, row) in tensor.iter().enumerate() {
            assert!((m.centroid[i] - (centre[i] - offset[i])).abs() < 1e-9);
            for (got, want) in m.second_moments[i].iter().zip(row) {
                assert!((got / want - 1.).abs() < 1e-6, "{got} vs {want}");
            }
        }
    }
}

/// cgb217 face 29 (`#2586`, a B-spline surface carrying a band whose own seam is not its closed
/// surface's seam) had no moments at specify-core-rust's pin (a16d7af; the walk across the
/// surface's seam came with f0e2104). The kernel integrates the region the 3D edges bound, which
/// independent Green's-theorem and slice integrations both put at 49.92958114.
#[test]
fn cgb217_face_29_has_moments() {
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let part = read_step_file(&dir.join("cadgenbench_inputs/cgb217.step.gz")).unwrap();
    assert_eq!(part.face_source(29).map(|s| s.entity), Some(2586));
    let m = part.face_moments(29).expect("cgb217 face 29 has moments");
    assert!((m.area - 49.92958114).abs() <= 1e-7 * 49.93, "{}", m.area);
}
