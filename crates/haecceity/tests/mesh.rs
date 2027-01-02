//! Face triangulation ([`Part::mesh`], [`Part::triangulate`]) over the corpus, at specify-core's
//! deflections (0.001 of the part's diagonal, 0.3 rad), checked against the exact geometry:
//!
//! - every face triangulates or is refused with a reason, and the refusals are the known ones;
//! - each face's mesh area is within 1% of its [`Part::face_moments`] area, or within what the
//!   boundary's chords may cut off or add (its length times the deflection);
//! - each closed shell whose faces all triangulate, none leaving out a folded triangle, is
//!   watertight: every mesh edge is used exactly once each way;
//! - every triangle faces outward (its normal agrees with the face's at the centroid): one
//!   folded against the surface is left out and counted ([`FaceMesh::folded_dropped`]);
//! - the surface lies within the chordal deflection of a converged analytic face's mesh at
//!   triangle centroids and at the midpoints of a sample of triangle sides (plus the edge
//!   samples' own chord tolerance, which the boundary inherits);
//! - two runs give the same mesh to the bit.
//!
//! What freeform faces do on deviation and faces stopped short of the deflections is printed,
//! not asserted.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use haecceity::Part;
use haecceity::geom::{self, SurfaceType, V3};
use haecceity::mesh::{BoundaryPoint, FaceMesh, MeshRefusal};
use haecceity::read_step_file;
use haecceity::sampling::CHORD_TOLERANCE;

const DEFLECTION: f64 = 0.001;
const ANGULAR: f64 = 0.3;

/// Faces refused, each because its boundary crosses itself in parameter space even unthinned.
/// cgb202 face 399 has a neck that closes within the file's tolerance: its edges 1077 and 1078
/// pass within 15 µm of each other in space, and their samples cross on the surface (samples
/// 283 and 353 of the loop's 673, near (0.110, 0.425)), so no thinning keeps it open. 14052 is
/// the corpus's malformed file (README: its triangular pocket is refused on validity).
///
/// Nineteen faces refused before now mesh: on the tori (cgb207 faces 50, 54; cgb242 faces 422,
/// 426, 429, 430, and 10 and 46, which met no crossing only while their neighbours' refusals had
/// their edges thinned less) an edge meeting a parameter line tangentially strays past it within
/// tolerance, and its samples there are dropped (`straying` in mesh.rs,
/// `torus_edge_straying_past_its_top_circle_is_dropped`); on the B-splines (cgb202 faces 1034,
/// 1214; cgb207 face 222; cgb242 faces 483, 501, 505, 509, 513, 551, 552, 856, 863; cgb243 face
/// 543) the samples beside a collapsed side's apex had stalled on that side, off their edge
/// (`beside_collapsed` in uv.rs, `samples_beside_a_collapsed_side_invert_onto_their_edge`).
/// Parts whose mesh leaves out triangles folded against the surface ([`FaceMesh::folded_dropped`]),
/// the most area (mm²) they may leave out in all, and why it cannot be meshed. Any other part
/// leaves out none. Each closed shell of these parts is open only where triangles were left out
/// (at most three mesh edges for each). NIST ftc_07_rd and ftc_10_rb left out specks at their
/// drill-point cones' apexes until those were meshed unrolled about the apex (#510): they leave
/// out none.
const KNOWN_FOLDED: &[(&str, f64, &str)] = &[
    (
        "cadgenbench_inputs/cgb202.step.gz",
        0.025,
        "B-splines with a collapsed side: edges along it stand off the surface by more than the \
         triangles beside them are high (faces 774, 1435)",
    ),
    (
        "cadgenbench_inputs/cgb203.step",
        5e-4,
        "specks at degenerate corners",
    ),
    (
        "cadgenbench_inputs/cgb207.step",
        0.013,
        "torus cusps where an edge meets the top circle tangentially (faces 50, 54)",
    ),
    (
        "cadgenbench_inputs/cgb242.step.gz",
        0.1,
        "torus cusps as in cgb207 (faces 422, 426, 429: the chord along the top circle \
         cannot be divided, its samples stray past the circle), and slivers at B-spline corners",
    ),
    (
        "cadgenbench_inputs/cgb243.step.gz",
        0.007,
        "a B-spline whose parameter lines double back (face 563) and slivers at corners",
    ),
    (
        "inventory_refusal/13975.step.gz",
        0.003,
        "a B-spline face folded on itself in the file",
    ),
    (
        "nist_ap242/nist_ftc_07_asme1_ap242-e2.stp",
        2e-5,
        "a vertex 53 µm off a sphere's pole, inside the file's tolerance: the sphere chart puts it \
         on the pole line, so a speck beside it folds (#510)",
    ),
    (
        "nist_ap242/nist_stc_07_asme1_ap242-e3.stp",
        2e-5,
        "as nist_ftc_07 e2: a vertex 53 µm off a sphere's pole (#510)",
    ),
];

/// Closed shells whose mesh is open other than where folded triangles were left out, with the
/// most unpaired mesh edges allowed and why.
const KNOWN_LEAKY: &[(&str, usize, usize, &str)] = &[(
    "cadgenbench_inputs/cgb217.step.gz",
    0,
    7,
    "edge 73 is 1.3 µm long and its samples run back along face 29's side v = 0 in parameter \
     space (vertices 48 and 49 within 1e-7 in u): face 29 cannot take its points in order",
)];

const KNOWN_REFUSALS: &[(&str, &[usize])] = &[
    // Thread run-out slivers at most 0.02 µm wide beside edge samples 0.16 mm apart, whose
    // chords sag 0.06 µm across them: folded over their chords even unthinned (#639).
    (
        "cadgenbench/threaded_connector_109.step",
        &[3, 16, 138, 140],
    ),
    ("cadgenbench_inputs/cgb202.step.gz", &[399]),
    // A torus cusp as in KNOWN_FOLDED: refinement converges, but the triangles left out folded
    // against the chord along the top circle cover 5.3% of its meshed area (#717).
    ("cadgenbench_inputs/cgb242.step.gz", &[430]),
    ("inventory_refusal/14052.step.gz", &[1]),
];

fn deflection(part: &Part) -> f64 {
    let d = part.bounds().diagonal();
    DEFLECTION * if d > 0.0 && d.is_finite() { d } else { 1.0 }
}

fn analytic(kind: SurfaceType) -> bool {
    !matches!(kind, SurfaceType::Freeform | SurfaceType::Other)
}

/// A mesh vertex across the part: a point on its edges, or a face's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Vertex {
    Boundary(BoundaryPoint),
    Inner(usize, usize),
}

fn vertex(face: usize, mesh: &FaceMesh, k: usize) -> Vertex {
    match mesh.boundary[k] {
        Some(p) => Vertex::Boundary(p),
        None => Vertex::Inner(face, k),
    }
}

/// Whether every edge of the faces is used twice by them (a seam twice by one face).
fn closed_shell(part: &Part, faces: &[usize]) -> bool {
    let mut uses: BTreeMap<usize, usize> = BTreeMap::new();
    for &f in faces {
        for lp in &part.faces[f].loops {
            for &(e, _) in &lp.edges {
                *uses.entry(e).or_default() += 1;
            }
        }
    }
    !uses.is_empty() && uses.values().all(|&n| n == 2)
}

/// How many of the faces' directed mesh edges are not used exactly once, with their reverse
/// used exactly once.
fn unpaired_edges(faces: &[usize], meshes: &[Result<FaceMesh, MeshRefusal>]) -> usize {
    let mut directed: BTreeMap<(Vertex, Vertex), usize> = BTreeMap::new();
    for &f in faces {
        let mesh = meshes[f].as_ref().expect("all faces meshed");
        for t in &mesh.triangles {
            for i in 0..3 {
                let (a, b) = (vertex(f, mesh, t[i]), vertex(f, mesh, t[(i + 1) % 3]));
                *directed.entry((a, b)).or_default() += 1;
            }
        }
    }
    directed
        .iter()
        .filter(|&(&(a, b), &n)| n != 1 || directed.get(&(b, a)) != Some(&1))
        .count()
}

/// Two boxes sewn along one edge: every face meshes, converged, leaving nothing out, yet the
/// shared edge's mesh edges are each used by four triangles, so the mesh is not closed and only
/// [`haecceity::mesh::open_edges`] says so: one side on each of the four faces along it (#655).
#[test]
fn open_edges_count_sides_not_shared_by_two_triangles() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/edge_sewn_boxes.step");
    let part = read_step_file(&path).unwrap();
    let meshes = part.mesh(deflection(&part), ANGULAR);
    assert_eq!(meshes.len(), 12);
    for (face, mesh) in meshes.iter().enumerate() {
        let mesh = mesh.as_ref().unwrap();
        assert!(mesh.converged && mesh.folded_dropped.0 == 0, "face {face}");
    }
    let open = haecceity::mesh::open_edges(&meshes);
    assert_eq!(open, [1, 0, 0, 1, 0, 0, 0, 1, 1, 0, 0, 0]);
}

/// A twisted B-spline ribbon (one face in an open shell; see the fixtures' README) that
/// refinement cannot bring within the deflections. Its mesh folds where refinement stopped, not
/// on its boundary chords, so it asks for no chord splits and is meshed once: rc.4 to rc.7 asked
/// for them and meshed it again once per kept sample, 68 times (75 times 0.6.0's work). Its
/// 40 refinement rounds keep their tie-breaking to the sides each round changed (#409).
#[test]
fn an_unconverged_ribbon_is_meshed_once() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/twisted-ribbon-unconverged.step.gz");
    let part = read_step_file(&path).unwrap();
    assert_eq!(part.faces.len(), 1);
    let before = haecceity::mesh::face_meshings();
    let work_before = haecceity::mesh::tie_work();
    let meshes = part.mesh(0.04612, ANGULAR);
    let meshings = haecceity::mesh::face_meshings() - before;
    let tie_work = haecceity::mesh::tie_work() - work_before;
    let mesh = meshes[0].as_ref().unwrap();
    assert!(!mesh.converged);
    assert_eq!(
        meshings, 1,
        "the unconverged face was meshed {meshings} times"
    );
    // rc.8 rebuilt every side's tie test and neighbour every refinement round (826,593 here);
    // a side now keeps its answer while its four vertices do (#409): 165,483.
    assert!(
        tie_work <= 200_000,
        "tie-breaking work {tie_work} on the unconverged face"
    );
}

/// A line edge on a B-spline whose parameter runs unevenly along it (a repeated control row:
/// x = 20u² from u = 0) has only its two ends as samples, and its points between them sat at
/// even u, up to 5 mm from where they are: a triangle in each of 13 columns folded, 31% of the
/// face (#717). Each point now sits at its own parameters, and the slab meshes watertight with
/// the face's exact area, 20√405.
#[test]
fn edge_points_between_samples_sit_at_their_own_parameters() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/slab_top_still_row.step");
    let part = read_step_file(&path).unwrap();
    let meshes = part.mesh(deflection(&part), ANGULAR);
    let top = meshes[1].as_ref().unwrap();
    assert_eq!(top.folded_dropped.0, 0);
    let exact = 20.0 * 405f64.sqrt();
    assert!((top.area() - exact).abs() <= 1e-9 * exact, "{}", top.area());
    for (k, &(u, v)) in top.uv.iter().enumerate() {
        let off = geom::dist(part.faces[1].surface.value(u, v), top.points[k]);
        assert!(off <= 1e-9, "point {k} at ({u}, {v}) is {off:.3e} off");
    }
    assert!(meshes.iter().all(|m| m.is_ok()));
    assert_eq!(
        haecceity::mesh::open_edges(&meshes).iter().sum::<usize>(),
        0
    );
}

/// A circle edge that starts at a sphere's pole kept one chord from the pole to a point a
/// millimetre out, across the samples inside the pole's window: the cap filled the gap between
/// that chord and the surface with fins folded against it, and the mesh was open there (#635).
/// The samples at the window's edge are now kept, and the cut ball meshes watertight.
#[test]
fn an_edge_from_a_sphere_pole_is_kept_to_the_pole_window() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sphere_cut_through_pole.step");
    let part = read_step_file(&path).unwrap();
    let meshes = part.mesh(deflection(&part), ANGULAR);
    for m in &meshes {
        let m = m.as_ref().unwrap();
        assert_eq!(m.folded_dropped.0, 0);
        assert!(m.converged);
    }
    assert_eq!(haecceity::mesh::open_edges(&meshes), vec![0; meshes.len()]);
}

/// A face whose refinement converges but whose triangles left out folded still cover more than
/// 2% of its meshed area is refused, as one that stops short is (#717): the B-spline crease
/// folded 5° from itself leaves out 3.3% of it.
#[test]
fn a_converged_face_folded_over_a_material_share_is_refused() {
    let part =
        read_step_file(&common::fixtures().join("bspline_crease_coincident.step.gz")).unwrap();
    let meshes = part.mesh(deflection(&part), ANGULAR);
    let refusal = meshes[0].as_ref().unwrap_err();
    assert_eq!(
        refusal.reason,
        "its mesh folds back over a material share of it"
    );
}

/// The same ribbon at a tenth of that deflection: the vertex cap stops its refinement while
/// the surface still lies more than ten deflections from the mesh, so the face is refused
/// rather than meshed with folds over much of it, and it is not meshed again with its edges'
/// spatial samples, which would not change that (#638). At a hundred times that deflection and
/// an angular deflection of 0.1 the cap stops it within ten deflections of the surface, but its
/// triangles left out folded cover 3.3% of it and those kept cover 5.6% more than its exact
/// area: it is refused too, and not meshed again either (#671).
#[test]
fn a_face_far_off_at_the_vertex_cap_is_refused() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/twisted-ribbon-unconverged.step.gz");
    let part = read_step_file(&path).unwrap();
    for (deflection, angular, reason) in [
        (
            0.004612,
            ANGULAR,
            "its refinement stalls far off the surface at this deflection",
        ),
        (
            4.612,
            0.1,
            "its refinement stalls with its mesh folded over a material share of it",
        ),
    ] {
        let before = haecceity::mesh::face_meshings();
        let meshes = part.mesh(deflection, angular);
        let meshings = haecceity::mesh::face_meshings() - before;
        let refusal = meshes[0].as_ref().unwrap_err();
        assert_eq!(refusal.reason, reason, "at {deflection}");
        assert_eq!(meshings, 1, "the refused face was meshed {meshings} times");
    }
}

#[test]
fn square_mesh_distinguishes_a_selected_trim_from_the_spatial_fallback() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/master-trim-square.step");
    let selected = read_step_file(&path).unwrap();
    let spatial = common::with_spatial_edges(&path, &[118, 130, 142, 154].into_iter().collect());
    let invalid = std::fs::read_to_string(path)
        .unwrap()
        .replace(".PCURVE_S1.", ".PCURVE_S2.");
    let fallback = haecceity::read_step(invalid.as_bytes()).unwrap();

    let area = selected.triangulate(0, 1e-5, ANGULAR).unwrap().area();
    assert!((area - 0.999_866_666_7).abs() < 1e-5, "{area}");
    let spatial_mesh = spatial.triangulate(0, 1e-5, ANGULAR).unwrap();
    assert!((spatial_mesh.area() - 1.0).abs() < 1e-12);
    assert_eq!(
        fallback.triangulate(0, 1e-5, ANGULAR).unwrap(),
        spatial_mesh
    );
}

/// A spherical cap closed by a seam meridian to its pole (control-knob.step face 29, #501): the
/// seam circle's start vertex lies at its parameter 2π less a rounding error, a turn along the
/// seam's line pcurve. Its latitude there is past the pole, and the mesh covered the sphere.
#[test]
fn a_cap_with_a_seam_to_its_pole_meshes_its_own_area() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sphere-cap-seam.step");
    let part = read_step_file(&path).unwrap();
    // 2πRh: radius 57.25, from z = 16 to the pole at z = 18.
    let exact = std::f64::consts::TAU * 57.25 * 2.0;
    let area = part.face_moments(0).unwrap().area;
    assert!((area / exact - 1.0).abs() < 1e-9, "moments {area}");
    let mesh = part.triangulate(0, deflection(&part), ANGULAR).unwrap();
    assert!(
        (mesh.area() / exact - 1.0).abs() < 0.01,
        "mesh {}",
        mesh.area()
    );
}

/// A ball whose one face is bounded by its seam alone, used once each way from pole to pole
/// (#623): the seam's two uses lie on one meridian, and each pole's line runs the whole turn
/// between them. `whole_sphere` was refused (its loop spanned no area) and `seam_ball` (README:
/// brep-conformance 3.0.1) met at 2π less a rounding error and meshed a sliver, area 2.98
/// against 242.6. Each meshes watertight, folding nothing, its area and volume within 1% of
/// 4πr² and 4/3·πr³.
#[test]
fn a_seam_only_ball_meshes_watertight_with_its_area_and_volume() {
    let crate_fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for (path, r) in [
        (
            common::fixtures().join("brep-conformance/whole_sphere.step.gz"),
            1.4716928082270857,
        ),
        (crate_fixtures.join("seam_ball.step"), 4.394143392056794),
    ] {
        let part = read_step_file(&path).unwrap();
        let meshes = part.mesh(deflection(&part), ANGULAR);
        let mesh = meshes[0].as_ref().unwrap();
        assert_eq!(meshes.len(), 1);
        assert_eq!(mesh.folded_dropped.0, 0, "{path:?}");
        assert_eq!(unpaired_edges(&[0], &meshes), 0, "{path:?}");
        let volume: f64 = mesh
            .triangles
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|k| mesh.points[k]);
                geom::dot(a, geom::cross(b, c)) / 6.0
            })
            .sum();
        let pi = std::f64::consts::PI;
        let (area, exact_volume) = (4.0 * pi * r * r, 4.0 / 3.0 * pi * r * r * r);
        // Chord deflection leaves the ball −0.18% in area and −0.39% in volume, as for the same
        // sphere split into two lunes on main (−0.14%, −0.33%).
        assert!(
            (mesh.area() / area - 1.0).abs() < 0.003,
            "{path:?} area {}",
            mesh.area()
        );
        assert!(
            (volume / exact_volume - 1.0).abs() < 0.005,
            "{path:?} volume {volume}"
        );
    }
}

/// A post's foot on a seam-only ball passing within a degree of its pole (#637,
/// `post_feet_ball_pole`, README): the foot's loop is routed through the pole, so it ran along
/// the pole line the ball's own loop runs along, and the ball face was refused. The hole now
/// opens into the outer polygon there and a fan from the pole closes it onto the loop's chords;
/// a generated foot beside the south pole (`post_foot_ball_south_pole`) meshes clean too. Where
/// no fan closes it (`post_foot_ball_pole_r60`: the foot's near corners are within a degree of
/// the pole, so the routed stretch cuts across the hole) the ball face is refused, never meshed
/// open with nothing folded.
#[test]
fn a_post_foot_along_a_balls_pole_line_meshes_watertight() {
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for name in ["post_feet_ball_pole.step", "post_foot_ball_south_pole.step"] {
        assert_whole_part_meshes_clean(&fixtures.join(name));
    }
    let part = read_step_file(&fixtures.join("post_foot_ball_pole_r60.step")).unwrap();
    let refusal = part.triangulate(0, deflection(&part), ANGULAR).unwrap_err();
    assert!(
        refusal.reason.contains("pole line cannot be closed"),
        "{}",
        refusal.reason
    );
}

/// Meshes the part at `path` and checks that every face meshes, folds nothing, is watertight,
/// and has its mesh area within 1% of its exact area (the corpus check's bound).
fn assert_whole_part_meshes_clean(path: &std::path::Path) {
    let part = read_step_file(path).unwrap();
    let meshes = part.mesh(deflection(&part), ANGULAR);
    let faces: Vec<usize> = (0..meshes.len()).collect();
    for (f, mesh) in meshes.iter().enumerate() {
        let mesh = mesh
            .as_ref()
            .unwrap_or_else(|e| panic!("{path:?} f{f}: {}", e.reason));
        assert_eq!(mesh.folded_dropped.0, 0, "{path:?} f{f}");
        let exact = part.face_moments(f).unwrap().area;
        assert!(
            (mesh.area() / exact - 1.0).abs() < 0.01,
            "{path:?} f{f}: mesh {} exact {exact}",
            mesh.area()
        );
    }
    assert_eq!(unpaired_edges(&faces, &meshes), 0, "{path:?}");
}

/// A closed B-spline sphere face bounded by its seam alone, used once each way from pole to
/// pole (#632, the freeform twin of #623): its seam's two uses were met at one u, so the face
/// was refused as crossing itself (brep-conformance's `stretched_sphere`, a sheared ball). Each
/// visit to a collapsed side now runs the whole turn between them, and the normal on that side
/// is its limit from inside, not the cross product of a vanishing partial.
#[test]
fn a_seam_only_spline_sphere_meshes_watertight() {
    assert_whole_part_meshes_clean(
        &common::fixtures().join("brep-conformance/stretched_sphere.step.gz"),
    );
}

/// Of the same ball, the fan round a pole has two neighbouring spokes half a turn apart: their triangle
/// stands on edge across the pole, faced the wrong way at these deflections and was left out as folded,
/// which opened its three sides (#983). It now shares the corners out with its neighbour.
#[test]
fn a_fan_with_spokes_half_a_turn_apart_closes_round_a_pole() {
    let file = common::fixtures().join("brep-conformance/stretched_sphere.step.gz");
    let part = read_step_file(&file).unwrap();
    let volume = part.solid_mass(0).unwrap().0;
    let turn = [
        [0.36, 0.48, -0.8, 3.0],
        [-0.8, 0.6, 0.0, -2.0],
        [0.48, 0.64, 0.6, 1.0],
    ];
    for part in [part.transformed(&turn).unwrap(), part] {
        for deflection in [0.0049, 0.006, 0.0085, 0.0115] {
            let meshes = part.mesh(deflection, ANGULAR);
            let mesh = meshes[0].as_ref().unwrap();
            assert_eq!(mesh.folded_dropped.0, 0, "{deflection}");
            assert_eq!(unpaired_edges(&[0], &meshes), 0, "{deflection}");
            let inside = (mesh.triangles.iter())
                .map(|t| {
                    let [a, b, c] = t.map(|k| mesh.points[k]);
                    geom::dot(a, geom::cross(b, c)) / 6.0
                })
                .sum::<f64>();
            assert!((inside / volume - 1.0).abs() < 0.01, "{inside} {volume}");
        }
    }
}

/// So with folds away from a pole: thin triangles in the flat faces of a shaft written as splines, whose
/// parameters are uneven, and in a slim wall's side (#983).
#[test]
fn a_fold_inside_a_face_is_closed_over() {
    for name in ["revolution_line_shaft.step.gz", "fin_beside_cavity.step"] {
        let part = read_step_file(&common::fixtures().join(name)).unwrap();
        let meshes = part.mesh(deflection(&part), ANGULAR);
        let folds = meshes.iter().map(|m| m.as_ref().unwrap().folded_dropped.0);
        assert_eq!(folds.sum::<usize>(), 0, "{name}");
        let faces: Vec<usize> = (0..meshes.len()).collect();
        assert_eq!(unpaired_edges(&faces, &meshes), 0, "{name}");
    }
}

/// A swap never makes a side that is there already: two triangles on the same three corners would lie
/// back to back (#983). The disc turned about a line through its own rim has hundreds of folds; on the
/// squeezed turned profile at 0.02 of the diagonal and 3.0 rad, dropping the condition leaves four
/// triangles on the same three corners as another.
#[test]
fn no_two_triangles_share_their_three_corners() {
    // (Two faces of the profile have no mesh, for a reason of their own, with or without swaps.)
    for (file, share, angular, refused) in [
        (
            "tests/fixtures/coin-turned-about-a-line-through-its-rim.step.gz",
            DEFLECTION,
            ANGULAR,
            vec![],
        ),
        (
            "tests/fixtures/mesh_folds/turned_profile_squeezed.step.gz",
            0.02,
            3.0,
            vec!["its boundary crosses itself in parameter space"; 2],
        ),
    ] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(file);
        let part = read_step_file(&path).unwrap();
        let d = share * part.bounds().diagonal();
        let meshes = part.mesh(d, angular);
        let reasons = meshes.iter().filter_map(|m| m.as_ref().err());
        let reasons: Vec<&str> = reasons.map(|r| &*r.reason).collect();
        assert_eq!(reasons, refused, "{file}");
        for (f, mesh) in meshes.iter().flatten().enumerate() {
            let triangles = &mesh.triangles;
            let corners: BTreeSet<[usize; 3]> = (triangles.iter())
                .map(|t| {
                    let mut t = *t;
                    t.sort_unstable();
                    t
                })
                .collect();
            assert_eq!(corners.len(), triangles.len(), "{file} face {f}");
        }
    }
}

/// Closing some of a face's folds does not make one with holes out of a face that was refused: where
/// folds are left after the swaps, the face is still judged by what was folded before them (#983).
/// Without that rule, this squeezed torus at 0.04 of the diagonal and 3.0 rad would be given with
/// 2 folds and 6 open sides.
#[test]
fn a_face_with_folds_left_is_refused_as_before() {
    let file = "tests/fixtures/mesh_folds/torus_squeezed.step.gz";
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(file);
    let part = read_step_file(&path).unwrap();
    let meshes = part.mesh(0.04 * part.bounds().diagonal(), 3.0);
    assert_eq!(meshes.len(), 1);
    let refusal = meshes[0].as_ref().unwrap_err();
    assert_eq!(
        refusal.reason,
        "its mesh folds back over a material share of it"
    );
}

/// A single-loop B-spline cap whose loop runs once round u (#633): `bs-1_flip`'s cap below its
/// rim, and `spline_cap_cross`'s face 6. The mesher refused each ("1 loop(s) run round u");
/// the loop is now closed along the collapsed side on the face's side, as a sphere cap's is
/// through its pole.
#[test]
fn a_single_loop_spline_cap_meshes_watertight() {
    let side_net = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/side_net");
    for file in ["bs-1_flip.step", "spline_cap_cross.step"] {
        assert_whole_part_meshes_clean(&side_net.join(file));
    }
}

/// A B-spline cone in quarters whose rulings meet at the apex, a side collapsed to a point
/// (#634): the apex vertex is reached at one end of that side and left at the other, but its
/// two uses were merged, so the ruling into it became a diagonal and each face was refused as
/// a jump across the surface.
#[test]
fn a_spline_cone_to_its_apex_meshes_watertight() {
    assert_whole_part_meshes_clean(&common::fixtures().join("revolution_cone.step.gz"));
}

/// A whole sphere bounded by a single vertex loop at its pole (#636): `parts/frames/sphere` and
/// both spheres of `brep_with_voids` were refused, their loop spanning no area. The face is the
/// strip between that pole's line and the other's, as a sphere with a vertex loop at each pole.
#[test]
fn a_whole_sphere_with_one_vertex_loop_meshes_watertight() {
    for name in [
        "parts/frames/sphere.step",
        "multi_solid/brep_with_voids.step.gz",
    ] {
        assert_whole_part_meshes_clean(&common::fixtures().join(name));
    }
}

/// A box with spindle-torus caps (#635, #603): each cap's apex is now one of the mesh's
/// singular points, so its points there are one vertex, and the fins refinement left standing
/// on edge beside the apex are kept, not dropped as folded (8 and 6 before, 90 and 84 open
/// mesh edges).
#[test]
fn spindle_torus_caps_mesh_watertight_at_their_apexes() {
    assert_whole_part_meshes_clean(
        &common::fixtures().join("brep-conformance/spherical_box_with_spindle_caps.step.gz"),
    );
}

/// A seamless torus band wider than half a turn (NIST FTC 11 e3 face 3, #501): its loops sit
/// on the face's side, v ∈ [3.479, 2π], not round the complementary band.
#[test]
fn a_wide_torus_band_meshes_its_own_side() {
    let part =
        read_step_file(&common::fixtures().join("ap242/nist/nist_ftc_11_asme1_ap242-e3.stp.gz"))
            .unwrap();
    let area = part.face_moments(3).unwrap().area;
    let mesh = part
        .mesh(deflection(&part), ANGULAR)
        .swap_remove(3)
        .unwrap();
    assert!(
        (mesh.area() / area - 1.0).abs() < 0.01,
        "mesh {} for moments {area}",
        mesh.area()
    );
}

#[test]
fn selected_trim_mesh_agrees_with_the_independent_cgb243_area() {
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let path = dir.join("cadgenbench_inputs/cgb243.step.gz");
    let part = read_step_file(&path).unwrap();
    let face = 543;
    assert_eq!(part.face_source(face).unwrap().entity, 60_132);
    // Independent Green integration of the four carrier pcurves gives
    // 0.481554752985 and 0.481554754720 mm² after Richardson extrapolation.
    // Two independent higher-order integrals give 0.4815547641 and 0.4815547643.
    // The mesh of cgb243 face 543 follows the file's trim, not the corrected face (#726, Known
    // in 0.7.3-rc.1), so it is held to the trim's area, not to the face's moments.
    let reference = 0.481_554_764_2;
    let exact = reference;
    let d = deflection(&part);
    let single = part.triangulate(face, d, ANGULAR).unwrap();
    let all = part.mesh(d, ANGULAR);
    for mesh in [&single, all[face].as_ref().unwrap()] {
        let area = mesh.area();
        eprintln!(
            "#60132: {} triangles, {area:.12} mm², {:.6}% difference",
            mesh.triangles.len(),
            100.0 * (area / exact - 1.0).abs()
        );
        assert!((area / exact - 1.0).abs() <= 0.01);
    }
    // A denser uniform seed can introduce inward slivers on neighbouring
    // analytic faces even while #60132's area improves. Keep the original
    // corpus winding criterion alongside the independent area check.
    for (face, entity) in [(342, 50_870), (541, 60_095)] {
        assert_eq!(part.face_source(face).unwrap().entity, entity);
        let mesh = all[face].as_ref().unwrap();
        assert!(mesh.converged);
        assert_outward_mesh(&part, face, mesh, d);
    }
    // Rotating the part changes its axis-aligned bounds and hence the default
    // deflection. The 64-segment grid missed 1% at 37 degrees and the scoped
    // 128-segment grid missed it at 85 degrees around Z.
    let (s, c) = 37_f64.to_radians().sin_cos();
    let (s85, c85) = 85_f64.to_radians().sin_cos();
    for placement in [
        [[c, -s, 0., 0.], [s, c, 0., 0.], [0., 0., 1., 0.]],
        [[1., 0., 0., 123.456], [0., c, -s, -78.9], [0., s, c, 41.3]],
        [[c85, -s85, 0., 0.], [s85, c85, 0., 0.], [0., 0., 1., 0.]],
    ] {
        let placed = haecceity::step::read_step_file_placed(&path, &placement).unwrap();
        assert_eq!(placed.face_source(face).unwrap().entity, 60_132);
        let mesh = placed
            .triangulate(face, deflection(&placed), ANGULAR)
            .unwrap();
        assert!((mesh.area() / reference - 1.0).abs() <= 0.01);
    }
}

fn boundary_edge(part: &Part, mesh: &FaceMesh, edge: usize) -> Vec<(BoundaryPoint, V3)> {
    let (a, b) = part.edges[edge].vertices;
    let mut points: Vec<_> = mesh
        .boundary
        .iter()
        .zip(&mesh.points)
        .filter_map(|(&key, &p)| {
            let key = key?;
            match key {
                BoundaryPoint::Vertex(i) if i == a || i == b => Some((key, p)),
                BoundaryPoint::Edge { edge: i, .. } if i == edge => Some((key, p)),
                _ => None,
            }
        })
        .collect();
    points.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
    points
}

#[test]
fn a_substation_spline_bump_survives_scaling_and_a_tighter_mesh_request() {
    let fixture = include_str!("fixtures/selected-knot-bump.step");
    for (unit, size) in [(".DECI.", 1.0), (".MILLI.", 0.01)] {
        let text = fixture.replace(".MILLI.,.METRE.", &format!("{unit},.METRE."));
        let load = || haecceity::read_step(text.as_bytes()).unwrap();
        let part = load();
        let edge = (0..part.edges.len())
            .find(|&e| part.edge_source(e).unwrap().entity == 119)
            .unwrap();
        let fine = size * 0.000025;
        let coarse = 0.001;
        let other = load();
        let first = other.triangulate(0, fine, ANGULAR).unwrap();
        let coarse_first = part.triangulate(0, coarse, ANGULAR).unwrap();
        let mesh = part.triangulate(0, fine, ANGULAR).unwrap();
        assert_eq!(mesh, first);
        assert_eq!(other.triangulate(0, coarse, ANGULAR).unwrap(), coarse_first);
        let rim = boundary_edge(&part, &mesh, edge);
        assert!(rim.len() > 2);
        // The central quadratic Bezier span is wholly between a uniform station
        // and its midpoint. Its x coordinate is linear in the span parameter.
        let maximum = (0..=1024)
            .map(|i| {
                let t = f64::from(i) / 1024.;
                let p = [
                    size * (0.5 + (1. + 4. * t) / 4096.),
                    size * 0.024 * t * (1. - t),
                    0.,
                ];
                rim.windows(2)
                    .map(|w| {
                        let a = w[0].1;
                        let ab = geom::sub(w[1].1, a);
                        let fraction =
                            (geom::dot(geom::sub(p, a), ab) / geom::dot(ab, ab)).clamp(0., 1.);
                        geom::dist(p, geom::add(a, geom::scale(ab, fraction)))
                    })
                    .fold(f64::INFINITY, f64::min)
            })
            .fold(0., f64::max);
        assert!(
            maximum <= fine,
            "size {size}: boundary error {maximum} > {fine}"
        );
    }
}

#[test]
fn spatial_fallback_propagates_to_a_newly_refused_neighbour() {
    let part =
        haecceity::read_step(include_bytes!("fixtures/selected-fallback-pair.step")).unwrap();
    let edge = (0..part.edges.len())
        .find(|&e| part.edge_source(e).unwrap().entity == 132)
        .unwrap();
    let d = 0.001;
    // The standalone upper face accepts its straight selected edge. The lower
    // face needs the bowed spatial edge to enclose its hole.
    let lower = part.triangulate(0, d, ANGULAR).unwrap();
    let upper = part.triangulate(1, d, ANGULAR).unwrap();
    assert!(
        boundary_edge(&part, &lower, edge)
            .iter()
            .any(|(_, p)| p[1] > 0.7)
    );
    assert!(
        boundary_edge(&part, &upper, edge)
            .iter()
            .all(|(_, p)| p[1] < 0.41)
    );
    // Replacing only their shared edge makes the upper loop cross itself.
    // Once its far edge also switches, both faces share the same curved rim.
    let meshes = part.mesh(d, ANGULAR);
    let on_face = |i: usize| boundary_edge(&part, meshes[i].as_ref().unwrap(), edge);
    let shared = on_face(0);
    assert!(shared.iter().any(|(_, p)| p[1] > 0.7));
    assert_eq!(shared, on_face(1));
}

fn assert_outward_mesh(part: &Part, face: usize, mesh: &FaceMesh, d: f64) {
    for tri in &mesh.triangles {
        let points = tri.map(|i| mesh.points[i]);
        let uv = tri.map(|i| mesh.uv[i]);
        let hint = (
            uv.iter().map(|p| p.0).sum::<f64>() / 3.0,
            uv.iter().map(|p| p.1).sum::<f64>() / 3.0,
        );
        let cross = geom::cross(
            geom::sub(points[1], points[0]),
            geom::sub(points[2], points[0]),
        );
        let longest = (0..3)
            .map(|i| geom::dist(points[i], points[(i + 1) % 3]))
            .fold(0.0, f64::max);
        if geom::norm(cross) > 1e-6 * d * longest {
            let (_, (u, v)) = off_surface(part, face, mean(&points), hint).unwrap();
            let normal = part.face_normal(face, u, v).unwrap();
            assert!(
                geom::dot(cross, normal) > 0.0,
                "face {face}: inward triangle {tri:?}"
            );
        }
    }
}

/// Integral knot panels must not stagger the opposite sides of a narrow ribbon
/// when the part's incident faces share an edge sampling plan. A run-out ribbon a few µm wide
/// whose thinned chords sagged across it (faces 8, 10, 143: three times their area, folded) has
/// its edges unthinned; one narrower than even its samples' chords sag is refused (#639).
#[test]
fn whole_part_mesh_preserves_narrow_selected_ribbons() {
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let part = read_step_file(&dir.join("cadgenbench/threaded_connector_109.step")).unwrap();
    let d = deflection(&part);
    let meshes = part.mesh(d, ANGULAR);
    for (face, entity) in [
        (55, 9366),
        (112, 16858),
        (148, 20421),
        (136, 20024),
        (142, 20284),
        (141, 20250),
        (8, 3924),
        (10, 3934),
        (143, 20317),
    ] {
        assert_eq!(part.face_source(face).unwrap().entity, entity);
        let mesh = meshes[face].as_ref().unwrap();
        let area = part.face_moments(face).unwrap().area;
        assert!(mesh.converged, "face {face} did not converge");
        assert!(
            (mesh.area() / area - 1.0).abs() <= 0.01,
            "face {face}: {} against {area}",
            mesh.area()
        );
        assert_eq!(mesh.folded_dropped.0, 0, "face {face} folded");
    }
    for (face, entity) in [(3, 1782), (16, 4301), (138, 20128), (140, 20198)] {
        assert_eq!(part.face_source(face).unwrap().entity, entity);
        let why = meshes[face].as_ref().unwrap_err().reason.clone();
        assert!(
            why.starts_with("it is narrower than its boundary chords' sag"),
            "face {face}: {why}"
        );
    }
}

#[test]
fn a_selected_knot_near_a_step_vertex_has_one_shared_mesh_endpoint() {
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let part = read_step_file(&dir.join("cadgenbench_inputs/cgb245.step")).unwrap();
    // A selected spline sample near the end of STEP edge #28519 must not
    // introduce a second vertex at the cylinder and plane's shared endpoint.
    let faces = &part.solids[0].faces;
    assert!(closed_shell(&part, faces));
    let meshes = part.mesh(deflection(&part), ANGULAR);
    assert_eq!(unpaired_edges(faces, &meshes), 0);
}

#[test]
fn a_selected_curve_crossing_a_closed_spline_chart_keeps_the_shell_watertight() {
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let part = read_step_file(&dir.join("gramel/string_post.step")).unwrap();
    // Edge #634 selects the cylinder pcurve. Its samples also bound the
    // adjoining closed spline #1020, whose inverse crosses the chart seam.
    let edge = (0..part.edges.len())
        .find(|&e| part.edge_source(e).is_some_and(|s| s.entity == 634))
        .unwrap();
    let spline = (0..part.faces.len())
        .find(|&f| part.face_source(f).is_some_and(|s| s.entity == 1668))
        .unwrap();
    let incident = &part.edge_faces()[edge];
    assert_eq!(incident.len(), 2);
    assert!(incident.contains(&spline));
    let faces = &part.solids[0].faces;
    assert!(closed_shell(&part, faces));
    let meshes = part.mesh(deflection(&part), ANGULAR);
    assert_eq!(unpaired_edges(faces, &meshes), 0);
    // Boundary IDs alone could miss a crack if each face placed its own point.
    let mut shared = BTreeMap::new();
    for &face in faces {
        let mesh = meshes[face].as_ref().unwrap();
        if incident.contains(&face) {
            assert!(
                mesh.boundary.iter().any(
                    |key| matches!(key, Some(BoundaryPoint::Edge { edge: e, .. }) if *e == edge)
                )
            );
        }
        for (&key, &point) in mesh.boundary.iter().zip(&mesh.points) {
            if let Some(key) = key {
                let point = point.map(f64::to_bits);
                assert_eq!(*shared.entry(key).or_insert(point), point);
            }
        }
    }
}

fn mean(points: &[V3]) -> V3 {
    let sum = points.iter().fold([0.0; 3], |s, p| geom::add(s, *p));
    geom::scale(sum, 1.0 / points.len() as f64)
}

/// The distance from `p` to the face's surface and its foot's parameters, found from `hint`.
fn off_surface(part: &Part, face: usize, p: V3, hint: (f64, f64)) -> Option<(f64, (f64, f64))> {
    let surface = &part.faces[face].surface;
    let (u, v) = surface.parameters(p, Some(hint))?;
    Some((geom::dist(surface.value(u, v), p), (u, v)))
}

/// The length of the face's boundary, along its edges' samples.
fn perimeter(part: &Part, face: usize) -> f64 {
    part.faces[face]
        .loops
        .iter()
        .flat_map(|lp| &lp.edges)
        .map(|&(e, _)| {
            part.edges[e]
                .samples
                .windows(2)
                .map(|w| geom::dist(w[0], w[1]))
                .sum::<f64>()
        })
        .sum()
}

#[derive(Default)]
struct Report {
    files: usize,
    unread: Vec<String>,
    faces: usize,
    triangles: usize,
    /// (file, face) → reason, and the count per surface type.
    refused: BTreeMap<(String, usize), String>,
    refused_kinds: BTreeMap<String, usize>,
    unconverged: Vec<String>,
    folded: Vec<String>,
    /// Relative area difference per face with a moments area.
    areas: Vec<f64>,
    area_failures: Vec<String>,
    shells: usize,
    open_shells: usize,
    folded_shells: Vec<String>,
    /// File → triangles left out as folded, and their area.
    dropped: BTreeMap<String, (usize, f64)>,
    leaky: Vec<String>,
    /// (file, face) → inward triangles, on analytic faces.
    inward_analytic: BTreeMap<(String, usize), usize>,
    inward_freeform: Vec<String>,
    deviation_analytic: Vec<String>,
    deviation_other: Vec<String>,
    worst_deviation: f64,
    nondeterministic: Vec<String>,
    seconds: f64,
}

impl Report {
    fn absorb(&mut self, r: Report) {
        self.files += r.files;
        self.unread.extend(r.unread);
        self.faces += r.faces;
        self.triangles += r.triangles;
        self.refused.extend(r.refused);
        for (k, n) in r.refused_kinds {
            *self.refused_kinds.entry(k).or_default() += n;
        }
        self.unconverged.extend(r.unconverged);
        self.folded.extend(r.folded);
        self.areas.extend(r.areas);
        self.area_failures.extend(r.area_failures);
        self.shells += r.shells;
        self.open_shells += r.open_shells;
        self.folded_shells.extend(r.folded_shells);
        self.dropped.extend(r.dropped);
        self.leaky.extend(r.leaky);
        self.inward_analytic.extend(r.inward_analytic);
        self.inward_freeform.extend(r.inward_freeform);
        self.deviation_analytic.extend(r.deviation_analytic);
        self.deviation_other.extend(r.deviation_other);
        self.worst_deviation = self.worst_deviation.max(r.worst_deviation);
        self.nondeterministic.extend(r.nondeterministic);
        self.seconds += r.seconds;
    }
}

fn check_file(dir: &std::path::Path, file: &str, out: &mut Report) {
    out.files += 1;
    let part = match read_step_file(&dir.join(file)) {
        Ok(part) => part,
        Err(e) => {
            out.unread.push(format!("{file}: {e}"));
            return;
        }
    };
    let deflection = deflection(&part);
    let start = Instant::now();
    let meshes = part.mesh(deflection, ANGULAR);
    out.seconds += start.elapsed().as_secs_f64();
    assert_eq!(meshes.len(), part.faces.len());
    for (face, result) in meshes.iter().enumerate() {
        out.faces += 1;
        let kind = part.faces[face].surface.kind();
        let name = format!("{file} face {face} ({kind:?})");
        let mesh = match result {
            Ok(mesh) => mesh,
            Err(why) => {
                assert!(!why.reason.is_empty(), "{name}: refused without a reason");
                out.refused
                    .insert((file.to_owned(), face), why.reason.clone());
                *out.refused_kinds.entry(format!("{kind:?}")).or_default() += 1;
                continue;
            }
        };
        assert!(!mesh.triangles.is_empty(), "{name}: no triangles");
        out.triangles += mesh.triangles.len();
        if !mesh.converged {
            out.unconverged.push(name.clone());
        }
        if mesh.folded_dropped.0 > 0 {
            let total = out.dropped.entry(file.to_owned()).or_default();
            total.0 += mesh.folded_dropped.0;
            total.1 += mesh.folded_dropped.1;
            out.folded.push(format!(
                "{name}: {} triangles, {:.3e} mm2",
                mesh.folded_dropped.0, mesh.folded_dropped.1
            ));
        }
        if let Some(m) = part.face_moments(face)
            && m.area > 0.0
        {
            let got = mesh.area();
            out.areas.push((got - m.area) / m.area);
            if (got - m.area).abs() > 0.01 * m.area
                && (got - m.area).abs() > perimeter(&part, face) * deflection
            {
                out.area_failures
                    .push(format!("{name}: mesh {got:.6} moments {:.6}", m.area));
            }
        }
        let (mut inward, mut worst) = (0, 0.0_f64);
        for (t, tri) in mesh.triangles.iter().enumerate() {
            let corners = tri.map(|k| mesh.points[k]);
            let uv = tri.map(|k| mesh.uv[k]);
            let hint = (
                (uv[0].0 + uv[1].0 + uv[2].0) / 3.0,
                (uv[0].1 + uv[1].1 + uv[2].1) / 3.0,
            );
            let doubled = geom::cross(
                geom::sub(corners[1], corners[0]),
                geom::sub(corners[2], corners[0]),
            );
            let longest = (0..3)
                .map(|i| geom::dist(corners[i], corners[(i + 1) % 3]))
                .fold(0.0, f64::max);
            if let Some((d, (u, v))) = off_surface(&part, face, mean(&corners), hint) {
                worst = worst.max(d);
                // A triangle under a millionth of the deflection high has no direction.
                if geom::norm(doubled) > 1e-6 * deflection * longest
                    && part
                        .face_normal(face, u, v)
                        .is_some_and(|n| geom::dot(n, doubled) <= 0.0)
                {
                    inward += 1;
                }
            }
            if t % 5 == 0 {
                for i in 0..3 {
                    let j = (i + 1) % 3;
                    let hint = ((uv[i].0 + uv[j].0) / 2.0, (uv[i].1 + uv[j].1) / 2.0);
                    if let Some((d, _)) =
                        off_surface(&part, face, mean(&[corners[i], corners[j]]), hint)
                    {
                        worst = worst.max(d);
                    }
                }
            }
        }
        if inward > 0 {
            if analytic(kind) {
                out.inward_analytic.insert((file.to_owned(), face), inward);
            } else {
                out.inward_freeform
                    .push(format!("{name}: {inward} of {}", mesh.triangles.len()));
            }
        }
        out.worst_deviation = out.worst_deviation.max(worst / deflection);
        if worst > deflection + CHORD_TOLERANCE {
            let line = format!("{name}: {:.3} deflections", worst / deflection);
            if analytic(kind) && mesh.converged {
                out.deviation_analytic.push(line);
            } else {
                out.deviation_other.push(line);
            }
        }
    }
    for (s, solid) in part.solids.iter().enumerate() {
        if !closed_shell(&part, &solid.faces) {
            out.open_shells += 1;
            continue;
        }
        if solid.faces.iter().any(|&f| meshes[f].is_err()) {
            continue;
        }
        let dropped: usize = solid
            .faces
            .iter()
            .filter_map(|&f| meshes[f].as_ref().ok())
            .map(|m| m.folded_dropped.0)
            .sum();
        out.shells += 1;
        let unpaired = unpaired_edges(&solid.faces, &meshes);
        if dropped > 0 {
            out.folded_shells.push(format!(
                "{file} solid {s}: {unpaired} unpaired mesh edges, {dropped} triangles left out"
            ));
        }
        // A triangle left out opens at most its three sides.
        let allowed = KNOWN_LEAKY
            .iter()
            .find(|k| k.0 == file && k.1 == s)
            .map_or(0, |k| k.2);
        if unpaired > 3 * dropped + allowed {
            out.leaky
                .push(format!("{file} solid {s}: {unpaired} unpaired mesh edges"));
        }
    }
    if part.mesh(deflection, ANGULAR) != meshes {
        out.nondeterministic.push(file.to_owned());
    }
}

/// Two fixtures without the corpus: a whole torus (two seam edges, both periodic directions)
/// and a filleted plate with holes. Every face meshes outward, its area within 1% of its
/// moments area; the solid is watertight; a face meshed alone is the face in the whole part's
/// mesh (neither needs an edge thinned less); and a deflection that is not a length is refused.
#[test]
fn fixture_faces_mesh_watertight_alone_as_in_the_part() {
    for name in ["full_torus.step", "filleted_plate_with_holes.step"] {
        let part = read_step_file(&common::fixtures().join(name)).unwrap();
        let deflection = deflection(&part);
        let meshes = part.mesh(deflection, ANGULAR);
        for (face, mesh) in meshes.iter().enumerate() {
            let mesh = mesh
                .as_ref()
                .unwrap_or_else(|e| panic!("{name} face {face}: {e}"));
            let exact = part.face_moments(face).unwrap().area;
            assert!(
                (mesh.area() - exact).abs() <= 0.01 * exact,
                "{name} face {face}: {} against {exact}",
                mesh.area()
            );
            for tri in &mesh.triangles {
                let corners = tri.map(|k| mesh.points[k]);
                let uv = tri.map(|k| mesh.uv[k]);
                let hint = (
                    (uv[0].0 + uv[1].0 + uv[2].0) / 3.0,
                    (uv[0].1 + uv[1].1 + uv[2].1) / 3.0,
                );
                let (_, (u, v)) = off_surface(&part, face, mean(&corners), hint).unwrap();
                let doubled = geom::cross(
                    geom::sub(corners[1], corners[0]),
                    geom::sub(corners[2], corners[0]),
                );
                assert!(geom::dot(part.face_normal(face, u, v).unwrap(), doubled) > 0.0);
            }
            let alone = part.triangulate(face, deflection, ANGULAR).unwrap();
            assert!(&alone == mesh, "{name} face {face}: alone differs");
        }
        for solid in &part.solids {
            assert!(closed_shell(&part, &solid.faces), "{name}");
            assert_eq!(unpaired_edges(&solid.faces, &meshes), 0, "{name}");
        }
    }
    let part = read_step_file(&common::fixtures().join("full_torus.step")).unwrap();
    let refusal = part.triangulate(0, 0.0, ANGULAR).unwrap_err();
    assert_eq!(refusal.reason, "deflection 0 is not a positive length");
    assert!(part.mesh(f64::NAN, ANGULAR).iter().all(|m| m.is_err()));
}

/// A hole whose first point is not inside the outer polygon as thinned is placed by another of
/// its points (#506): parts/349d4f2a44971104's walls 1, 3, 5 and 7 hold a bore circle tangent to
/// their outer loop, with its first point on that side. Each meshes with no folded triangle, its area
/// within 1% of its moments area, and the part's mesh is watertight.
#[test]
fn a_hole_touching_its_outer_loop_at_its_first_point_meshes() {
    let name = "parts/349d4f2a44971104.step.gz";
    let part = read_step_file(&common::fixtures().join(name)).unwrap();
    let meshes = part.mesh(deflection(&part), ANGULAR);
    for face in [1, 3, 5, 7] {
        let mesh = meshes[face]
            .as_ref()
            .unwrap_or_else(|e| panic!("{name} face {face}: {e}"));
        let exact = part.face_moments(face).unwrap().area;
        assert!(
            (mesh.area() - exact).abs() <= 0.01 * exact,
            "{name} face {face}: {} against {exact}",
            mesh.area()
        );
        assert_eq!(mesh.folded_dropped.0, 0, "{name} face {face}");
    }
    // Watertight: each mesh edge used as often each way (the bore's seam, also the wall's
    // edge, has four uses and its chords two each way).
    let mut directed: BTreeMap<(Vertex, Vertex), usize> = BTreeMap::new();
    for (face, mesh) in meshes.iter().enumerate() {
        let mesh = mesh.as_ref().unwrap();
        for t in &mesh.triangles {
            for i in 0..3 {
                let ends = (vertex(face, mesh, t[i]), vertex(face, mesh, t[(i + 1) % 3]));
                *directed.entry(ends).or_default() += 1;
            }
        }
    }
    for (&(a, b), &n) in &directed {
        assert_eq!(directed.get(&(b, a)), Some(&n), "{name}: {a:?} to {b:?}");
    }
}

#[test]
fn corpus_faces_mesh_watertight_outward_and_within_deflection() {
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let corpus = common::load("corpus.json");
    let files: Vec<String> = corpus["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["file"].as_str().unwrap().to_owned())
        .collect();
    let mut all = Report::default();
    for r in common::parallel::map(&files, |file| {
        let mut r = Report::default();
        check_file(&dir, file, &mut r);
        r
    }) {
        all.absorb(r);
    }

    println!(
        "{} files ({} unread), {} faces, {} triangles; meshing took {:.1} s summed over threads",
        all.files,
        all.unread.len(),
        all.faces,
        all.triangles,
        all.seconds
    );
    println!("refused by surface type: {:?}", all.refused_kinds);
    for ((file, face), why) in &all.refused {
        println!("  {file} face {face}: {why}");
    }
    let mut areas: Vec<f64> = all.areas.iter().map(|a| a.abs()).collect();
    areas.sort_by(f64::total_cmp);
    let n = areas.len();
    let at = |q: f64| areas[((n - 1) as f64 * q) as usize];
    println!(
        "area against face_moments: {} of {n} within 1%; |difference| median {:.2e}, p90 {:.2e}, \
         p99 {:.2e}, max {:.2e}; {} beyond both 1% and perimeter x deflection",
        areas.iter().filter(|&&a| a <= 0.01).count(),
        at(0.5),
        at(0.9),
        at(0.99),
        at(1.0),
        all.area_failures.len()
    );
    println!(
        "closed shells: {} checked, {} open only where folded triangles were left out {:#?}, {} \
         open",
        all.shells,
        all.folded_shells.len(),
        all.folded_shells,
        all.open_shells
    );
    println!(
        "{} faces stopped short of the deflections; {} with folded triangles left out; {} \
         freeform faces with inward triangles; {} freeform or stopped faces beyond the \
         deflection; worst deviation {:.3} deflections",
        all.unconverged.len(),
        all.folded.len(),
        all.inward_freeform.len(),
        all.deviation_other.len(),
        all.worst_deviation
    );

    for ((file, face), n) in &all.inward_analytic {
        println!("inward triangles on analytic faces: {file} face {face}: {n}");
    }
    for (what, list) in [
        ("not watertight", &all.leaky),
        (
            "beyond the deflection on analytic faces",
            &all.deviation_analytic,
        ),
        ("area beyond both bounds", &all.area_failures),
    ] {
        for line in list {
            println!("{what}: {line}");
        }
    }

    assert!(all.unread.is_empty(), "unread: {:#?}", all.unread);
    let known: BTreeSet<(String, usize)> = KNOWN_REFUSALS
        .iter()
        .flat_map(|(file, faces)| faces.iter().map(|&f| ((*file).to_owned(), f)))
        .collect();
    let refused: BTreeSet<(String, usize)> = all.refused.keys().cloned().collect();
    assert_eq!(refused, known, "refusals changed: {:#?}", all.refused);
    assert!(
        all.area_failures.is_empty(),
        "areas: {:#?}",
        all.area_failures
    );
    assert!(all.leaky.is_empty(), "not watertight: {:#?}", all.leaky);
    for (file, &(n, area)) in &all.dropped {
        let cap = KNOWN_FOLDED
            .iter()
            .find(|k| k.0 == file)
            .map_or(0.0, |k| k.1);
        assert!(
            area <= cap,
            "{file}: {n} folded triangles left out, {area:.3e} mm2, more than {cap:.1e}"
        );
    }
    assert!(
        all.inward_analytic.is_empty() && all.inward_freeform.is_empty(),
        "inward triangles: {:?} {:#?}",
        all.inward_analytic,
        all.inward_freeform
    );
    assert!(
        all.deviation_analytic.is_empty(),
        "beyond the deflection: {:#?}",
        all.deviation_analytic
    );
    assert!(
        all.nondeterministic.is_empty(),
        "two runs differ: {:?}",
        all.nondeterministic
    );
}

/// A corpus face meshed with the whole part, its area within 1% of its moments area.
fn meshed(part: &Part, face: usize, name: &str) -> FaceMesh {
    let mesh = part.mesh(deflection(part), ANGULAR).swap_remove(face);
    let mesh = mesh.unwrap_or_else(|e| panic!("{name} face {face}: {e}"));
    let exact = part.face_moments(face).unwrap().area;
    assert!(
        (mesh.area() - exact).abs() <= 0.01 * exact,
        "{name} face {face}: {} against {exact}",
        mesh.area()
    );
    mesh
}

/// cgb207 face 50 and cgb242 face 422 are torus faces whose edge meets the tube's top circle
/// (their side along v = π/2, or -π/2) tangentially and runs on past it within the file's
/// tolerance (to v = 1.5719 and -1.5726), crossing the side in parameter space. The samples past
/// it are dropped, the faces mesh, and no mesh vertex lies past the circle.
#[test]
fn torus_edge_straying_past_its_top_circle_is_dropped() {
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let half = std::f64::consts::FRAC_PI_2;
    for (file, face, line, sign) in [
        ("cadgenbench_inputs/cgb207.step", 50, half, 1.0),
        ("cadgenbench_inputs/cgb242.step.gz", 422, -half, -1.0),
    ] {
        let part = read_step_file(&dir.join(file)).unwrap();
        let past = |v: f64, by: f64| sign * (v - line) > by;
        let lp = &part.uv_loops(face).unwrap()[0];
        assert!(
            lp.points.iter().any(|p| past(p.1, 1e-4)),
            "{file} face {face}: no sample strays past v = {line}"
        );
        let mesh = meshed(&part, face, file);
        assert!(
            mesh.uv.iter().all(|p| !past(p.1, 1e-9)),
            "{file} face {face}: a mesh vertex lies past v = {line}"
        );
    }
}

/// cgb202 face 1034 and cgb243 face 543 are B-spline faces with a side collapsed to a point,
/// their boundary running through it. The samples after it were inverted from the apex's
/// parameters, where the search stalls on the side, and stopped there 0.04 to 0.1 mm from their
/// edge, so the loop jumped across the face. Now every loop point lies within 0.01 mm of its edge
/// sample (3 µm at most, the edges standing off the surface within their tolerance), and the
/// faces mesh.
#[test]
fn samples_beside_a_collapsed_side_invert_onto_their_edge() {
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    // The mesh of cgb243 face 543 follows the file's trim, not the corrected face (#726, Known
    // in 0.7.3-rc.1), so it is held to the trim's area (0.4815547642 mm²).
    for (file, face, trim) in [
        ("cadgenbench_inputs/cgb202.step.gz", 1034, None),
        (
            "cadgenbench_inputs/cgb243.step.gz",
            543,
            Some(0.481_554_764_2),
        ),
    ] {
        let part = read_step_file(&dir.join(file)).unwrap();
        let f = &part.faces[face];
        let mut worst = 0.0_f64;
        for (li, lp) in part.uv_loops(face).unwrap().iter().enumerate() {
            for (k, source) in lp.sources.iter().enumerate() {
                let Some((place, sample)) = *source else {
                    continue;
                };
                let edge = f.loops[li].edges[place].0;
                let (u, v) = lp.points[k];
                let off = geom::dist(f.surface.value(u, v), part.edges[edge].samples[sample]);
                assert!(
                    off <= 0.01,
                    "{file} face {face}: edge {edge} sample {sample} lies {off:.3e} mm off"
                );
                worst = worst.max(off);
            }
        }
        println!("{file} face {face}: loop points at most {worst:.2e} mm off their samples");
        if let Some(area) = trim {
            let mesh = part
                .mesh(deflection(&part), ANGULAR)
                .swap_remove(face)
                .unwrap();
            assert!((mesh.area() / area - 1.0).abs() <= 0.01, "{}", mesh.area());
        } else {
            meshed(&part, face, file);
        }
    }
}

/// Tiny B-spline caps beside a side collapsed to a point (`lemon_tip`, `paraboloid_tip`,
/// README), bounded by their seam used both ways and a rim circle (#643, #644). The rim's
/// samples next to the seam were inverted to the domain's end, crawling along the seam towards
/// the point, up to a rim radius (0.013 and 0.028 mm) off it, so the loop crossed itself and
/// the cap was refused. Each part now meshes watertight, folding nothing, the cap within 1% of
/// its exact area.
#[test]
fn a_tiny_cap_beside_a_collapsed_side_meshes_watertight() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for name in ["lemon_tip.step", "paraboloid_tip.step"] {
        let part = read_step_file(&dir.join(name)).unwrap();
        let meshes = part.mesh(deflection(&part), ANGULAR);
        assert_eq!(
            haecceity::mesh::open_edges(&meshes),
            vec![0; meshes.len()],
            "{name}"
        );
        for mesh in &meshes {
            assert_eq!(mesh.as_ref().unwrap().folded_dropped.0, 0, "{name}");
        }
        meshed(&part, 0, name);
    }
}

/// A spheroid cap whose one loop starts and ends at its pole (`spheroid_cap_rim`, README) is
/// closed along its collapsed side (#633), from the loop's last u back to its first. Its first
/// u there was 3.3e-31, and the closing run ended at 0 (`4 + (3.3e-31 - 4)` rounds), so the
/// polygon stepped back east at the corner, inside out, and the cap meshed with a hole there
/// (6 open sides, #647). The part now meshes watertight, folding nothing, the cap within 1% of
/// its exact area.
#[test]
fn a_cap_closed_along_its_collapsed_side_meshes_without_a_corner_hole() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/spheroid_cap_rim.step");
    let part = read_step_file(&path).unwrap();
    let meshes = part.mesh(deflection(&part), ANGULAR);
    assert_eq!(haecceity::mesh::open_edges(&meshes), vec![0; meshes.len()]);
    for mesh in &meshes {
        assert_eq!(mesh.as_ref().unwrap().folded_dropped.0, 0);
    }
    meshed(&part, 0, "spheroid_cap_rim");
}

/// Faces 2 and 3 of `tangent_to_axis_seam_crack` (README) run along a seam to a side collapsed
/// to a point. Beside it refinement crowds points against the seam, each a hair (1e-8) off its
/// line, in a fan from a seam point; the last triangle along the seam, flat in parameter space
/// and standing on edge, was left out as folded because one corner is an edge point, and the
/// mesh cracked there (one fold and 3 open sides on each face, #645). It is kept as such a
/// triangle off the edges is: the part meshes watertight, folding nothing, each face within 1%
/// of its exact area.
#[test]
fn a_sliver_fanned_along_a_seam_is_kept() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/tangent_to_axis_seam_crack.step");
    let part = read_step_file(&path).unwrap();
    let meshes = part.mesh(deflection(&part), ANGULAR);
    assert_eq!(haecceity::mesh::open_edges(&meshes), vec![0; meshes.len()]);
    for mesh in &meshes {
        assert_eq!(mesh.as_ref().unwrap().folded_dropped.0, 0);
    }
    for face in [2, 3] {
        meshed(&part, face, "tangent_to_axis_seam_crack");
    }
}

#[test]
fn selected_affine_strip_keeps_its_interior_offset() {
    let part = haecceity::read_step(include_bytes!("fixtures/selected-affine-strip.step")).unwrap();
    let whole = part.mesh(0.00001, 0.3);
    let single = part.triangulate(0, 0.00001, 0.3).unwrap();
    let reference = part.face_moments(0).unwrap().area;
    assert!((reference - 0.00096).abs() < 1e-12);
    for mesh in [whole[0].as_ref().unwrap(), &single] {
        assert!((mesh.area() - reference).abs() <= 0.01 * reference);
        assert!(
            mesh.points
                .iter()
                .any(|p| { p[0] > 0.0 && p[0] < 1.0 && (p[1] - 0.00004).abs() < 1e-12 })
        );
    }
}

/// Specify-core's repro faces: no triangle over 1e-4 mm² faces against the surface (at the
/// surface point nearest its centroid, from each corner's parameters), whether the face is
/// meshed alone or with its part, and cgb203 face 4 (whose triangles refinement chased into a
/// boundary side's gap) converges.
#[test]
fn repro_faces_fold_no_triangle_and_converge() {
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let cases: &[(&str, &[usize])] = &[
        ("cadgenbench_inputs/cgb203.step", &[4, 55]),
        ("cadgenbench_inputs/cgb202.step.gz", &[433]),
        ("cadgenbench_inputs/cgb243.step.gz", &[537]),
        ("cadgenbench/threaded_connector_109.step", &[8, 10, 12]),
    ];
    for &(file, faces) in cases {
        let part = read_step_file(&dir.join(file)).unwrap();
        let deflection = deflection(&part);
        let whole = part.mesh(deflection, ANGULAR);
        for &face in faces {
            let alone = part.triangulate(face, deflection, ANGULAR).unwrap();
            let surface = &part.faces[face].surface;
            for mesh in [whole[face].as_ref().unwrap(), &alone] {
                if (file, face) == ("cadgenbench_inputs/cgb203.step", 4) {
                    assert!(mesh.converged, "{file} face {face}: not converged");
                }
                for (t, tri) in mesh.triangles.iter().enumerate() {
                    if mesh.triangle_area(t) <= 1e-4 {
                        continue;
                    }
                    let corners = tri.map(|k| mesh.points[k]);
                    let centre = mean(&corners);
                    let (_, (u, v)) = tri
                        .iter()
                        .filter_map(|&k| {
                            let (u, v) = surface.parameters(centre, Some(mesh.uv[k]))?;
                            Some((geom::dist(surface.value(u, v), centre), (u, v)))
                        })
                        .min_by(|a, b| a.0.total_cmp(&b.0))
                        .unwrap();
                    let doubled = geom::cross(
                        geom::sub(corners[1], corners[0]),
                        geom::sub(corners[2], corners[0]),
                    );
                    let normal = part.face_normal(face, u, v).unwrap();
                    assert!(
                        geom::dot(doubled, normal) > 0.0,
                        "{file} face {face}: triangle {t} faces inward"
                    );
                }
            }
        }
    }
}

/// A face's parameter periods: a whole torus closes both ways at 2π; a plane neither way; a
/// face the part does not have has none.
#[test]
fn face_periods_name_the_closed_directions() {
    let torus = read_step_file(&common::fixtures().join("full_torus.step")).unwrap();
    let tau = std::f64::consts::TAU;
    let face = (0..torus.faces.len())
        .find(|&f| torus.faces[f].surface.kind() == SurfaceType::Torus)
        .unwrap();
    assert_eq!(torus.face_periods(face), Some((Some(tau), Some(tau))));
    assert_eq!(torus.face_periods(torus.faces.len()), None);
    let plate = read_step_file(&common::fixtures().join("filleted_plate_with_holes.step")).unwrap();
    let plane = (0..plate.faces.len())
        .find(|&f| plate.faces[f].surface.kind() == SurfaceType::Plane)
        .unwrap();
    assert_eq!(plate.face_periods(plane), Some((None, None)));
}

/// The deviation path meshes a whole torus, a whole sphere (and a spherical cavity, reversed)
/// and a cylindrical band each as a regular grid on the surface: outward, its area within 1%
/// of the face's, every vertex the surface's own, none shared with an edge.
#[test]
fn whole_periodic_faces_mesh_as_grids_for_deviation() {
    for (name, face) in [
        ("full_torus.step", None),
        ("parts/frames/sphere.step", Some(0)),
        ("multi_solid/brep_with_voids.step.gz", Some(1)),
        ("top_round_boss13.step.gz", Some(0)),
    ] {
        let part = read_step_file(&common::fixtures().join(name)).unwrap();
        let deflection = deflection(&part);
        let face = face.unwrap_or_else(|| {
            (0..part.faces.len())
                .find(|&f| part.faces[f].surface.kind() == SurfaceType::Torus)
                .unwrap()
        });
        let mesh = part
            .triangulate_for_deviation(face, deflection, ANGULAR)
            .unwrap();
        assert!(mesh.boundary.iter().all(Option::is_none), "{name}");
        let exact = part.face_moments(face).unwrap().area;
        assert!(
            (mesh.area() - exact).abs() <= 0.01 * exact,
            "{name}: {} against {exact}",
            mesh.area()
        );
        let surface = &part.faces[face].surface;
        for (k, &(u, v)) in mesh.uv.iter().enumerate() {
            assert!(
                geom::dist(surface.value(u, v), mesh.points[k]) < 1e-9,
                "{name}"
            );
        }
        assert_outward_mesh(&part, face, &mesh, deflection);
    }
}

/// cgb217 face 29, a B-spline closed round u whose edge crosses the surface's u = 0 / 1 seam:
/// the edge samples just past the seam, inverted onto u = 0 (up to 0.18 mm off), are inverted
/// again from the other end, and a side between samples standing off the surface by the
/// edge's own gap is not taken for a jump. Meshed for deviation at 0.1 mm and at a fine 3 µm,
/// it meshes, and the surface strays from neither mesh by more than 0.1 mm (triangle
/// centroids and side midpoints).
#[test]
fn a_spline_edge_across_its_seam_meshes_to_a_fine_deviation() {
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let part = read_step_file(&dir.join("cadgenbench_inputs/cgb217.step.gz")).unwrap();
    let face = 29;
    let surface = &part.faces[face].surface;
    for deflection in [0.1, 0.003] {
        let mesh = part
            .triangulate_for_deviation(face, deflection, ANGULAR)
            .unwrap_or_else(|e| panic!("{deflection}: {e}"));
        let mut worst = 0.0_f64;
        for tri in &mesh.triangles {
            let corners = tri.map(|k| mesh.points[k]);
            let mut probes = vec![mean(&corners)];
            for i in 0..3 {
                probes.push(mean(&[corners[i], corners[(i + 1) % 3]]));
            }
            for p in probes {
                let near = tri
                    .iter()
                    .filter_map(|&k| surface.parameters(p, Some(mesh.uv[k])))
                    .map(|(u, v)| geom::dist(surface.value(u, v), p))
                    .fold(f64::INFINITY, f64::min);
                worst = worst.max(near);
            }
        }
        assert!(worst <= 0.1, "{deflection}: {worst}");
        // Every vertex at its parameters: an edge point stands off the surface by no more
        // than the edge's few-micron gap, not by a wrong side of the seam.
        let (period, _) = part.face_periods(face).unwrap();
        let period = period.unwrap();
        for (k, &(u, v)) in mesh.uv.iter().enumerate() {
            let off = geom::dist(surface.value(u.rem_euclid(period), v), mesh.points[k]);
            assert!(off <= 0.02, "{deflection}: vertex {k} {off}");
        }
    }
}

/// NIST STC 06 face 33, a hemisphere whose one loop is the equator, closed through its pole
/// along the seam meridian (#679). At 0.01 of the diagonal (4.05 mm) the meridian's quarter arc
/// sags 3.7 mm, inside the deflection: left one chord, refinement crowded points against it and
/// each triangle there stood in the meridian's plane over the arc's segment, on both sides of
/// the seam, 8.6% over its exact area (refused); at 0.05, 7% over and kept. The meridian is now
/// sampled to the angular deflection, as an edge is: the face meshes, converged, with no fold,
/// within 1% over its exact area and short of it only by its chords.
#[test]
fn a_hemisphere_closed_through_its_pole_meshes_its_area_at_coarse_deflections() {
    let part =
        read_step_file(&common::fixtures().join("ap242/nist/nist_stc_06_asme1_ap242-e3.stp.gz"))
            .unwrap();
    let face = 33;
    let exact = part.face_mass(face).unwrap()[0];
    let diagonal = part.bounds().diagonal();
    for share in [0.01, 0.05] {
        let mesh = part
            .mesh(share * diagonal, ANGULAR)
            .swap_remove(face)
            .unwrap_or_else(|e| panic!("{share}: {e}"));
        let ratio = mesh.area() / exact;
        assert!(mesh.converged && mesh.folded_dropped.0 == 0, "{share}");
        assert!((0.97..=1.01).contains(&ratio), "{share}: {ratio}");
    }
}

/// NIST FTC 07's ball ends (spheres of radius 1.524) at 0.01 of the diagonal (4.27 mm, more
/// than their diameter, #684). An edge chord across the window by a sphere's pole, where the
/// sphere has no parameters, took the face's first pole within the deflection of the skipped
/// samples, and the far pole was too: the edge's point there was put across the ball, a fin
/// 3 mm long through both its faces (the cylinder beside it 124% over, with a fold of 176 mm²
/// left out). The pole the samples lie by is taken: no face there folds or covers
/// more than 1% beyond its exact area.
#[test]
fn an_edge_by_a_small_spheres_pole_keeps_its_points_on_the_edge() {
    let part =
        read_step_file(&common::fixtures().join("ap242/nist/nist_ftc_07_asme1_ap242-e2.stp.gz"))
            .unwrap();
    let meshes = part.mesh(0.01 * part.bounds().diagonal(), ANGULAR);
    for face in [26, 70, 171, 172, 173, 273] {
        let mesh = meshes[face].as_ref().unwrap();
        let exact = part.face_mass(face).unwrap()[0];
        assert!(
            mesh.area() <= 1.01 * exact && mesh.folded_dropped.0 == 0,
            "face {face}: {} for {exact}, {:?} folded",
            mesh.area(),
            mesh.folded_dropped
        );
    }
}

/// A quarter ball of radius 0.5 (`quarter_sphere_small`, README): its sphere face is bounded by
/// two half-meridian edges from pole to pole, each shared with a plane. At 0.001 of the
/// diagonal an edge's chord from the pole vertex to its next point sags past the deflection at
/// its middle, so the sphere divided that side alone while the plane kept the chord: four open
/// sides on the sphere and one on each plane (#686). The side is that edge's chord, kept by
/// both faces: at 0.001, 0.01 and 0.1 of the diagonal the part meshes watertight, folding
/// nothing, each face within 1% of its exact area.
#[test]
fn a_spheres_edge_chord_from_its_pole_vertex_is_kept_by_both_faces() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/quarter_sphere_small.step");
    let part = read_step_file(&path).unwrap();
    for share in [0.001, 0.01, 0.1] {
        let meshes = part.mesh(share * part.bounds().diagonal(), ANGULAR);
        assert_eq!(
            haecceity::mesh::open_edges(&meshes),
            vec![0; meshes.len()],
            "{share}"
        );
        for (face, mesh) in meshes.iter().enumerate() {
            let mesh = mesh.as_ref().unwrap();
            let exact = part.face_moments(face).unwrap().area;
            assert_eq!(mesh.folded_dropped.0, 0, "{share} face {face}");
            assert!(
                (mesh.area() - exact).abs() <= 0.01 * exact,
                "{share} face {face}: {} against {exact}",
                mesh.area()
            );
        }
    }
}

/// A spherical cap running to its pole, closed by a seam edge used twice in its own loop
/// (`mesh_spherical_cap`, README). The mesher took the seam, two sides on one line, for one side
/// and left out triangles beside it (#735). Every face meshes to 0.1 and 0.05 mm deviation with no
/// crack on the way, and the part's mesh is closed.
#[test]
fn a_sphere_cap_with_a_seam_meshes_to_a_fine_deviation() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/mesh_spherical_cap.step");
    let part = read_step_file(&path).unwrap();
    let diagonal = part.bounds().diagonal();
    for limit in [0.1, 0.05] {
        for face in 0..part.faces.len() {
            let exact = part.face_moments(face).unwrap().area;
            let allowed = if part.faces[face].surface.kind() == SurfaceType::Sphere {
                0.95 * limit
            } else {
                limit
            };
            let mut target = (0.001 * diagonal).min(limit);
            let mut accepted = false;
            for attempt in 1..=8 {
                let mesh = part
                    .triangulate_for_deviation(face, target, ANGULAR)
                    .unwrap_or_else(|e| panic!("limit {limit} face {face} target {target}: {e}"));
                let deviation = part
                    .mesh_deviation(face, &mesh)
                    .unwrap_or_else(|e| panic!("limit {limit} face {face} target {target}: {e}"));
                assert!(
                    !mesh.converged || deviation.boundary <= 2.0 * target,
                    "limit {limit} face {face} cracked at {target}: {deviation:?}"
                );
                let area_ok = (mesh.area() - exact).abs() <= 0.01 * exact;
                if area_ok && deviation.surface <= allowed && deviation.boundary <= allowed {
                    accepted = true;
                    break;
                }
                if !mesh.converged || attempt == 8 {
                    panic!(
                        "limit {limit} face {face} gave up on attempt {attempt} at {target} (converged {}): area {} against {exact}, {deviation:?}",
                        mesh.converged,
                        mesh.area()
                    );
                }
                target *= if area_ok { 0.5 } else { 0.1 };
            }
            assert!(accepted);
        }
    }
    let meshes = part.mesh(deflection(&part), ANGULAR);
    assert_eq!(haecceity::mesh::open_edges(&meshes), vec![0; meshes.len()]);
}

/// The seamed spherical dome of `GRM-01_shank` (face 3): every triangle faces within about 25° of
/// the sphere's radius and the mesh is not over the exact area. Meshed without `SphereChart`, it
/// had a fin standing on edge along the seam (#735).
#[test]
fn a_seamed_sphere_dome_has_no_seam_fin() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/presentation/thread-callouts/GRM-01_shank.step.gz");
    let part = read_step_file(&path).unwrap();
    let haecceity::geom::Surface::Sphere { frame, .. } = part.faces[3].surface else {
        panic!("expected sphere on face 3");
    };
    let sign = if frame.direct() != part.faces[3].reversed {
        1.0
    } else {
        -1.0
    };
    let mesh = part
        .mesh(deflection(&part), ANGULAR)
        .swap_remove(3)
        .unwrap();
    let exact = part.face_moments(3).unwrap().area;
    let min_dot = mesh
        .triangles
        .iter()
        .map(|&[ia, ib, ic]| {
            let (a, b, c) = (mesh.points[ia], mesh.points[ib], mesh.points[ic]);
            let normal = geom::unit(geom::cross(geom::sub(b, a), geom::sub(c, a))).unwrap();
            let centroid = geom::scale(geom::add(geom::add(a, b), c), 1.0 / 3.0);
            let radial = geom::scale(geom::unit(geom::sub(centroid, frame.origin)).unwrap(), sign);
            geom::dot(normal, radial)
        })
        .fold(f64::INFINITY, f64::min);
    assert!(
        min_dot >= 0.9 && mesh.area() <= exact,
        "face 3: {} triangles, area {} vs exact {exact}, min_dot {min_dot}",
        mesh.triangles.len(),
        mesh.area()
    );
}

/// A 270° revolve of half an ellipse about its axis (`spheroid_270`, README): its face lies on a
/// surface of revolution of the whole ellipse, a B-spline closed both ways with a pole at a side
/// of its v range and one at an interior knot, and runs from pole to pole between two meridian
/// edges. Its loop was unwrapped the short way round each pole, so the mesh covered the 90°
/// complement, 66.7% short and kept (#689). At 0.001, 0.01 and 0.1 of the diagonal the part now
/// meshes watertight, folding nothing, each face within 1.5% of its exact area (the angular
/// deflection's shortfall at the coarsest).
#[test]
fn a_spheroid_over_half_a_turn_meshes_its_own_side_of_the_poles() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/spheroid_270.step");
    let part = read_step_file(&path).unwrap();
    for share in [0.001, 0.01, 0.1] {
        let meshes = part.mesh(share * part.bounds().diagonal(), ANGULAR);
        assert_eq!(
            haecceity::mesh::open_edges(&meshes),
            vec![0; meshes.len()],
            "{share}"
        );
        for (face, mesh) in meshes.iter().enumerate() {
            let mesh = mesh.as_ref().unwrap();
            let exact = part.face_moments(face).unwrap().area;
            assert_eq!(mesh.folded_dropped.0, 0, "{share} face {face}");
            assert!(
                (mesh.area() - exact).abs() <= 0.015 * exact,
                "{share} face {face}: {} against {exact}",
                mesh.area()
            );
        }
    }
}
