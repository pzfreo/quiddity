//! A square notch in the edge of a block, 12 mm wide (#970).
use quiddity::features;
use quiddity::kernel::brep::Part;
use quiddity::kernel::geom::V3;

type Place = fn(V3) -> V3;

/// A 60 x 40 x 20 block with a notch *length* in from one side and *depth* down from the top.
fn notched(length: f64, depth: f64, place: Place) -> Part {
    let (back, floor) = (40. - length, 20. - depth);
    let points = [
        [0., 0., 0.],
        [60., 0., 0.],
        [60., 40., 0.],
        [0., 40., 0.],
        [0., 0., 20.],
        [60., 0., 20.],
        [60., 40., 20.],
        [36., 40., 20.],
        [36., back, 20.],
        [24., back, 20.],
        [24., 40., 20.],
        [0., 40., 20.],
        [36., 40., floor],
        [36., back, floor],
        [24., back, floor],
        [24., 40., floor],
    ]
    .map(place);
    let faces = [
        vec![0, 3, 2, 1],
        vec![4, 5, 6, 7, 8, 9, 10, 11],
        vec![0, 1, 5, 4],
        vec![1, 2, 6, 5],
        vec![0, 4, 11, 3],
        vec![2, 3, 11, 10, 15, 12, 7, 6],
        vec![7, 12, 13, 8],
        vec![9, 14, 15, 10],
        vec![8, 13, 14, 9],
        vec![12, 15, 14, 13],
    ];
    features::support_patches::polygon_part(&points, &faces, true).unwrap()
}

/// Shorter than wide it is no slot, and was no feature at all. Now it is published once, whichever
/// of the two families takes it, with the smaller of its two depths. At equal depths it opens in the
/// larger face, here the block's top. How the block lies changes nothing.
#[test]
fn a_square_notch_is_published_once_with_its_smaller_depth() {
    let places: [(Place, usize); 4] = [
        (|p| p, 2),
        (|[x, y, z]| [z, x, y], 0),
        (|[x, y, z]| [-y, x, z], 2),
        (|[x, y, z]| [x, -z, y], 1),
    ];
    let sizes = [8., 11., 11.9, 11.903, 12., 12.1, 13.];
    for (length, depth) in sizes.iter().flat_map(|&l| sizes.map(|d| (l, d))) {
        for (place, top) in places {
            let found = features::inventory(&notched(length, depth, place))
                .unwrap()
                .physical;
            let slots = found.rectangular_blind_slots.iter();
            let notches = found.edge_open_prismatic_recesses.iter();
            let depths: Vec<f64> = slots
                .map(|s| s.depth)
                .chain(
                    notches
                        .clone()
                        .map(|n| n.run_interval[1] - n.run_interval[0]),
                )
                .collect();
            let case = format!("{length} long, {depth} deep, top across {top}: {depths:?}");
            assert_eq!(depths.len(), 1, "{case}");
            let smaller = (depths[0] - length.min(depth)).abs() < 1e-9;
            assert!(smaller || (length - depth).abs() < 0.004, "{case}");
            // Depths a few decimals of a file apart are equal.
            let alike = (length - depth).abs() < 0.004;
            if let (true, Some(notch)) = (alike, notches.clone().next()) {
                assert_eq!(notch.axis, ['x', 'y', 'z'][top], "{case}");
            }
        }
    }
}

/// The notch has no dimensions of its own yet, and what the plan gave before it was a feature must
/// stay: its floor's height as a step, and the places of its three walls.
#[test]
fn a_square_notch_keeps_its_dimensions() {
    use quiddity::dimensioning::{Input, Policy, plan};
    let input = Input::from_recognition(&notched(10., 8., |p| p), vec![], Policy::default());
    let (required, _) = plan(&input.unwrap());
    let given: Vec<(&str, f64)> = required
        .iter()
        .map(|r| (r.id.as_str(), (r.nominal * 1e6).round() / 1e6))
        .collect();
    for wanted in [
        ("dim:plane:0/to/step:9/2", 12.),
        ("dim:plane:4/to/plane:7/0", 24.),
        ("dim:plane:4/to/plane:6/0", 36.),
        ("dim:plane:2/to/plane:8/1", 30.),
    ] {
        assert!(given.contains(&wanted), "{wanted:?} not in {given:?}");
    }
}
