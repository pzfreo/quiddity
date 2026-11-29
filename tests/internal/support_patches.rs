//! Support coverage (`support_patches::covered_patch`): specific patches and supports with the
//! answer each must give.

use super::common;

use quiddity::features::support_patches::{covered_patch, polygon_face};
use quiddity::kernel::geom::Surface;

/// A square in the plane z = 0, from (x0, y0) to (x1, y1).
fn square(x0: f64, y0: f64, x1: f64, y1: f64) -> quiddity::Part {
    polygon_face(&[[x0, y0, 0.0], [x1, y0, 0.0], [x1, y1, 0.0], [x0, y1, 0.0]]).unwrap()
}

/// A 10 x 10 patch is covered by the union of coplanar supports that tile it (two halves, or
/// three overlapping strips), but not by one half, nor by supports leaving a 1 mm gap, nor by a
/// support on a parallel plane.
#[test]
fn a_planar_patch_is_covered_only_by_supports_that_tile_it() {
    let patch = square(0.0, 0.0, 10.0, 10.0);
    let covered = |supports: &[quiddity::Part]| {
        let refs: Vec<_> = supports.iter().map(|s| (s, 0)).collect();
        covered_patch((&patch, 0), &refs)
    };
    assert!(covered(&[
        square(0.0, 0.0, 5.0, 10.0),
        square(5.0, 0.0, 10.0, 10.0)
    ]));
    assert!(covered(&[
        square(-1.0, -1.0, 4.0, 11.0),
        square(3.0, -1.0, 8.0, 11.0),
        square(7.0, -1.0, 11.0, 11.0),
    ]));
    assert!(!covered(&[square(0.0, 0.0, 5.0, 10.0)]));
    assert!(!covered(&[
        square(0.0, 0.0, 4.5, 10.0),
        square(5.5, 0.0, 10.0, 10.0)
    ]));
    let raised = polygon_face(&[
        [0.0, 0.0, 1.0],
        [10.0, 0.0, 1.0],
        [10.0, 10.0, 1.0],
        [0.0, 10.0, 1.0],
    ])
    .unwrap();
    assert!(!covered(&[raised]));
}

/// golden_simple_through_hole's bore (a cylindrical seat): covered by itself, not by nothing,
/// and not by the part's other faces.
#[test]
fn a_cylindrical_seat_is_covered_by_itself() {
    let part =
        quiddity::read_step_file(&common::fixtures().join("golden_simple_through_hole.step"))
            .unwrap();
    let bores: Vec<usize> = (0..part.faces.len())
        .filter(|&f| matches!(part.faces[f].surface, Surface::Cylinder { .. }))
        .collect();
    assert!(!bores.is_empty());
    for &f in &bores {
        assert!(covered_patch((&part, f), &[(&part, f)]), "face {f}");
        assert!(!covered_patch((&part, f), &[]), "face {f}");
        let others: Vec<_> = (0..part.faces.len())
            .filter(|&g| g != f)
            .map(|g| (&part, g))
            .collect();
        assert!(!covered_patch((&part, f), &others), "face {f}");
    }
}
