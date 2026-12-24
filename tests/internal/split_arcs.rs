//! #858: an arc that a cylinder's seam splits into two edges bounds a recess wall as a whole one
//! does.
use super::{common, tie_breaks::motions};
use quiddity::features::{
    self,
    recess_faces::{Face, planar_faces},
};
use quiddity::kernel::brep::Part;
use quiddity::kernel::geom::Curve;

/// The part with every loop started `by` edges on.
fn started(part: &Part, by: usize) -> Part {
    let mut faces = part.faces.clone();
    for lp in faces.iter_mut().flat_map(|f| &mut f.loops) {
        let n = lp.edges.len().max(1);
        lp.edges.rotate_left(by % n);
    }
    Part::new(faces, part.edges.clone(), part.solids.clone())
}

/// Width, depth and length of the part's pockets in its own frame, the narrowest first.
fn pockets(part: &Part) -> Vec<[f64; 3]> {
    let frame = quiddity::frames::infer_part_frame(part).unwrap();
    let part = part.transformed(&frame.normalisation()).unwrap();
    let found = features::recognise(&part).pockets;
    let mut sizes: Vec<_> = found.iter().map(|p| [p.width, p.depth, p.length]).collect();
    sizes.sort_by(|a, b| a.partial_cmp(b).unwrap());
    sizes
}

/// As drawn, moved and turned, and every start of the part's longest loop.
fn each_reading(part: &Part, check: impl Fn(&Part, &str)) {
    let loops = part.faces.iter().flat_map(|f| &f.loops);
    let longest = loops.map(|lp| lp.edges.len()).max().unwrap();
    for at in motions() {
        let placed = part.transformed(&at).unwrap();
        for start in 0..longest {
            check(&started(&placed, start), &format!("{at:?}, start {start}"));
        }
    }
}

/// The planar faces with two circular edges.
fn with_two_arcs(part: &Part) -> Vec<Face> {
    let circle = |&e: &usize| matches!(part.edges[e].curve, Curve::Circle { .. });
    let two = |f: &Face| part.face_edges(f.node).iter().filter(|e| circle(e)).count() == 2;
    planar_faces(part, 0).into_iter().filter(two).collect()
}

/// Two of the three slots across a round bar have their walls' arcs in two pieces.
#[test]
fn slots_whose_walls_arcs_are_split_are_found() {
    let path = common::fixtures().join("split_arcs/split_arc_slots.step.gz");
    let part = quiddity::read_step_file(&path).unwrap();
    assert_eq!(with_two_arcs(&part).len(), 4);
    let chord = |depth: f64| 2. * (18.5_f64.powi(2) - (18.5 - depth).powi(2)).sqrt();
    let want = [(5., 8.), (7., 9.), (12., 6.)];
    each_reading(&part, |part, name| {
        let got = pockets(part);
        assert_eq!(got.len(), want.len(), "{name}: {got:?}");
        for (got, (width, depth)) in got.iter().zip(want) {
            for (got, want) in got.iter().zip([width, depth, chord(depth)]) {
                assert!((got - want).abs() < 0.01, "{name}: {got} for {want}");
            }
        }
    });
}

/// NIST's FTC 10 has two grooves, 5 wide, 2 deep and 23 long, side by side. The outer wall of each
/// ends in a quarter circle, which the file draws in two arcs.
#[test]
fn both_grooves_of_ftc_10_are_found() {
    let path = common::fixtures().join("ap242/nist/nist_ftc_10_asme1_ap242-e2.stp.gz");
    let part = quiddity::read_step_file(&path).unwrap();
    for start in 0..4 {
        let got = pockets(&started(&part, start));
        let groove = |p: &&[f64; 3]| {
            let near = |(got, want): (&f64, f64)| (got - want).abs() < 0.01;
            p.iter().zip([5., 2., 23.]).all(near)
        };
        assert_eq!(got.iter().filter(groove).count(), 2, "{start}: {got:?}");
    }
}

/// Two arcs of one circle with a line between them are two arcs, as at the mouths of a flatted bore.
#[test]
fn arcs_of_one_circle_that_do_not_meet_stay_two() {
    let path = common::fixtures().join("golden_double_d_bore.step");
    let part = quiddity::read_step_file(&path).unwrap();
    let mouths = with_two_arcs(&part);
    assert_eq!(mouths.len(), 2);
    assert!(mouths.iter().all(|f| !f.wall));
}
