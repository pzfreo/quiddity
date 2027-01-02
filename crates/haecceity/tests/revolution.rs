//! Issue #53. The truck fixtures are byte-for-byte copies of the master and 0.6.0
//! exports. The independent fixtures were written by hand: exact quadrant circles
//! about +X, and degree-one B-spline meridians swept by SURFACE_OF_REVOLUTION.
//! Shaft meridian (x,r): (0,0), (0,15), (40,15), (40,10), (100,10), (100,0).
//! Cone meridian: (0,0), (0,3), (4,0). Neither uses truck or an OCCT exporter.
//! revolution_line_shaft has the same exact quadrant topology but unbounded LINE
//! meridians: the first disk starts on the axis, and the annulus's LINE starts
//! at (40,-20,0) toward +Y, on the far side of the axis from its +Y trimming edges.
//! The STEP master pcurves specify which sheet bounds each quadrant.
//!
//! The master shaft's wholly inward boundary is repaired and reported. The master
//! bore is mixed: its four bore faces already face outward. Proved inward normals
//! are now repaired individually when its unchanged wires form an outward boundary.
//! OCCT heals both on import. Pub's hole file repeats entity #539 (and others), with
//! different types. Its permissive OCCT import is not a valid reference solid.

use std::f64::consts::PI;
use std::path::Path;

use haecceity::classify::{Classifier, State};
use haecceity::cloud::FaceProbe;
use haecceity::geom::{self, Surface};
use haecceity::step::{IDENTITY, Placement, read_step_file_placed};

fn fixture(name: &str, placement: &Placement) -> haecceity::Part {
    read_step_file_placed(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures")
            .join(name),
        placement,
    )
    .unwrap()
}

fn motion() -> Placement {
    let [x, y, z] = geom::unit([1.0, 2.0, 3.0]).unwrap();
    let (s, c) = 37f64.to_radians().sin_cos();
    let k = 1.0 - c;
    [
        [c + x * x * k, x * y * k - z * s, x * z * k + y * s, 123.456],
        [y * x * k + z * s, c + y * y * k, y * z * k - x * s, -78.9],
        [z * x * k - y * s, z * y * k + x * s, c + z * z * k, 41.3],
    ]
}

fn close(context: &str, got: f64, want: f64) {
    assert!(
        (got - want).abs() <= 1e-9 * want.abs(),
        "{context}: {got} vs {want}"
    );
}

/// Issue #592: a rational semicircle from pole to pole, swept by SURFACE_OF_REVOLUTION, is a
/// sphere whose B-spline sides collapse at both ends of v. A plane cuts a cap from it at either
/// pole; the cap's one loop runs round the axis and, along its seam, through the pole the cap
/// reaches. The north cap (v = 1) read from the south pole measured the rest of the sphere.
/// Each cap must have its own area 2πR(R − h), volume πH²(3R − H)/3 and centroid on the axis
/// at 3(2R − H)²/(4(3R − H)) from the centre (H = R − h, the cap's height).
#[test]
fn pole_to_pole_revolution_caps_reach_their_own_pole() {
    let (big, h) = (2.0_f64, 1.0_f64);
    let a = (big * big - h * h).sqrt();
    let w = std::f64::consts::FRAC_1_SQRT_2;
    for north in [true, false] {
        let z = if north { h } else { -h };
        let p = |v: [f64; 3]| format!("({:?},{:?},{:?})", v[0], v[1], v[2]);
        // The seam runs pole → rim; the cap's loop is seam, rim circle, seam back, the rim
        // circle anticlockwise from above for the north cap (the face lies left of it seen
        // from outside) and clockwise for the south.
        let (circle_in_cap, plane_sense, plane_edge) = if north {
            (".T.", ".F.", ".F.")
        } else {
            (".F.", ".T.", ".T.")
        };
        let pole = [0.0, 0.0, if north { big } else { -big }];
        // The seam's circle in the xz plane: (R cos t, 0, R sin t), t from the pole to the rim.
        let (seam_axis, seam_x) = if north {
            ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0])
        } else {
            ([0.0, -1.0, 0.0], [0.0, 0.0, -1.0])
        };
        let text = format!(
            "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\nFILE_NAME('','',(''),(''),'','','');\n\
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
#1=APPLICATION_CONTEXT('');\n#2=PRODUCT_CONTEXT('',#1,'mechanical');\n#3=PRODUCT('p','p','',(#2));\n\
#4=PRODUCT_DEFINITION_FORMATION('','',#3);\n#5=PRODUCT_DEFINITION_CONTEXT('part definition',#1,'design');\n\
#6=PRODUCT_DEFINITION('design','',#4,#5);\n#7=PRODUCT_DEFINITION_SHAPE('','',#6);\n\
#8=(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.));\n#9=(NAMED_UNIT(*) PLANE_ANGLE_UNIT() SI_UNIT($,.RADIAN.));\n\
#10=(NAMED_UNIT(*) SI_UNIT($,.STERADIAN.) SOLID_ANGLE_UNIT());\n\
#11=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-7),#8,'distance_accuracy_value','');\n\
#12=(GEOMETRIC_REPRESENTATION_CONTEXT(3) GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#11)) GLOBAL_UNIT_ASSIGNED_CONTEXT((#8,#9,#10)) REPRESENTATION_CONTEXT('','3D'));\n\
#20=CARTESIAN_POINT('',(0.,0.,0.));\n#21=DIRECTION('',(0.,0.,1.));\n#22=DIRECTION('',(1.,0.,0.));\n\
#23=AXIS2_PLACEMENT_3D('',#20,#21,#22);\n#24=AXIS1_PLACEMENT('',#20,#21);\n\
#30=CARTESIAN_POINT('',(0.,0.,{nb:?}));\n#31=CARTESIAN_POINT('',({b:?},0.,{nb:?}));\n\
#32=CARTESIAN_POINT('',({b:?},0.,0.));\n#33=CARTESIAN_POINT('',({b:?},0.,{b:?}));\n#34=CARTESIAN_POINT('',(0.,0.,{b:?}));\n\
#35=(BOUNDED_CURVE() B_SPLINE_CURVE(2,(#30,#31,#32,#33,#34),.UNSPECIFIED.,.F.,.F.) B_SPLINE_CURVE_WITH_KNOTS((3,2,3),(0.,0.5,1.),.UNSPECIFIED.) CURVE() GEOMETRIC_REPRESENTATION_ITEM() RATIONAL_B_SPLINE_CURVE((1.,{w:?},1.,{w:?},1.)) REPRESENTATION_ITEM(''));\n\
#36=SURFACE_OF_REVOLUTION('',#35,#24);\n\
#40=CARTESIAN_POINT('',{rim});\n#41=VERTEX_POINT('',#40);\n#42=CARTESIAN_POINT('',{pole});\n#43=VERTEX_POINT('',#42);\n\
#44=CARTESIAN_POINT('',(0.,0.,{z:?}));\n#45=AXIS2_PLACEMENT_3D('',#44,#21,#22);\n#46=CIRCLE('',#45,{a:?});\n\
#47=EDGE_CURVE('',#41,#41,#46,.T.);\n\
#48=DIRECTION('',{seam_axis});\n#49=DIRECTION('',{seam_x});\n#50=AXIS2_PLACEMENT_3D('',#20,#48,#49);\n\
#51=CIRCLE('',#50,{b:?});\n#52=EDGE_CURVE('',#43,#41,#51,.T.);\n\
#53=ORIENTED_EDGE('',*,*,#52,.T.);\n#54=ORIENTED_EDGE('',*,*,#47,{circle_in_cap});\n#55=ORIENTED_EDGE('',*,*,#52,.F.);\n\
#56=EDGE_LOOP('',(#53,#54,#55));\n#57=FACE_OUTER_BOUND('',#56,.T.);\n#58=ADVANCED_FACE('cap',(#57),#36,.T.);\n\
#60=PLANE('',#45);\n#61=ORIENTED_EDGE('',*,*,#47,{plane_edge});\n#62=EDGE_LOOP('',(#61));\n\
#63=FACE_OUTER_BOUND('',#62,.T.);\n#64=ADVANCED_FACE('cut',(#63),#60,{plane_sense});\n\
#70=CLOSED_SHELL('',(#58,#64));\n#71=MANIFOLD_SOLID_BREP('',#70);\n\
#72=ADVANCED_BREP_SHAPE_REPRESENTATION('',(#23,#71),#12);\n#73=SHAPE_DEFINITION_REPRESENTATION(#7,#72);\n\
ENDSEC;\nEND-ISO-10303-21;\n",
            b = big,
            nb = -big,
            rim = p([a, 0.0, z]),
            pole = p(pole),
            seam_axis = p(seam_axis),
            seam_x = p(seam_x),
        );
        let part = haecceity::read_step(text.as_bytes()).unwrap();
        let which = if north { "north" } else { "south" };
        let height = big - h;
        let cap = 2.0 * PI * big * height;
        let [area, _] = part.face_mass(0).expect("the cap has an area");
        close(&format!("{which} cap: face area"), area, cap);
        let (volume, total) = part.solid_mass(0).expect("the solid has a mass");
        close(
            &format!("{which} cap: volume"),
            volume,
            PI * height * height * (3.0 * big - height) / 3.0,
        );
        close(&format!("{which} cap: area"), total, cap + PI * a * a);
        let (_, centroid) = part.volume_centroid().expect("the solid has a centroid");
        let along = 3.0 * (2.0 * big - height).powi(2) / (4.0 * (3.0 * big - height));
        let want = [0.0, 0.0, if north { along } else { -along }];
        assert!(
            geom::dist(centroid, want) <= 1e-9 * big,
            "{which} cap: centroid {centroid:?} vs {want:?}"
        );
    }
}

/// #830. Both profiles are radius-5 arcs with centre 3 from the axis. For the lemon,
/// integrate 2π(5 cos θ − 3) 5 dθ from the rim (#73) to the pole at sin θ = 4/5.
/// The bow covers π radians of the apple, so its curved area is
/// 5π(8 + 6 acos(−3/5)), excluding the four plane faces.
#[test]
fn revolution_area_is_independent_of_the_first_edge_at_a_pole() {
    for (name, expected) in [
        ("lemon_tip.step", 0.000_694_470_011_731_561_8),
        ("bow_apple_noisy.step", 334.356_322_838_788_2),
    ] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name);
        let source = std::fs::read_to_string(path).unwrap();
        // These fixtures have one EDGE_LOOP per line. Include the last start too,
        // so all three starts of the cap and all four of the bow are exercised.
        for start in ["original", "one", "half", "last"] {
            let mut text = String::new();
            for line in source.lines() {
                if let Some((prefix, list)) = line.split_once("EDGE_LOOP('',(") {
                    let mut edges: Vec<_> = list.strip_suffix("));").unwrap().split(',').collect();
                    let n = edges.len();
                    if n >= 3 {
                        edges.rotate_left(match start {
                            "one" => 1,
                            "half" => n / 2,
                            "last" => n - 1,
                            _ => 0,
                        });
                    }
                    text.push_str(&format!("{prefix}EDGE_LOOP('',({}));", edges.join(",")));
                } else {
                    text.push_str(line);
                }
                text.push('\n');
            }
            let part = haecceity::read_step(text.as_bytes()).unwrap();
            let [area, _] = part
                .face_mass(0)
                .unwrap_or_else(|| panic!("{name} {start}: refused"));
            close(&format!("{name} {start}"), area, expected);
        }
    }
}

/// #830. A point on a seam is as near from either end of the chart, so neither round-off nor a
/// seam drawn within the file's tolerance may move it across: `stretched_sphere` is a whole
/// ellipsoid bounded by its seam used both ways, and a retry kept on any smaller distance
/// scattered the seam over both ends and read the face as a plane. Its seam ellipse is also
/// tilted here, always by less than the file declares; a tolerance capped at 1e-7 mm scatters
/// the last. (Tilted by 3e-9 rad about its other axis the seam still jumps, and one start gets
/// a wrong label, both as before #830: probably #604, the seam placed twice at one end.) None
/// of these faces is a plane, cylinder, cone or sphere.
#[test]
fn round_off_does_not_move_a_seam_or_relabel_its_face() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let ellipsoid = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/brep-conformance/stretched_sphere.step.gz");
    let mut source = String::new();
    std::io::Read::read_to_string(
        &mut flate2::read::GzDecoder::new(std::fs::File::open(ellipsoid).unwrap()),
        &mut source,
    )
    .unwrap();
    const DECLARED: &str = "LENGTH_MEASURE(1.E-7)";
    let normal =
        "#49=DIRECTION('',(0.050185389210593456,-0.09080856246789074,-0.9946030523240397));";
    let tilted = |by: f64, [x, y, z]: [f64; 3]| {
        let n = [
            0.050185389210593456 + by * x,
            -0.09080856246789074 + by * y,
            -0.9946030523240397 + by * z,
        ];
        let [x, y, z] = n;
        source.replace(normal, &format!("#49=DIRECTION('',({x:?},{y:?},{z:?}));"))
    };
    // About the ellipse's reference direction (#50).
    let axis = [
        0.9850022593803729,
        0.16910560621945964,
        0.034261391692537814,
    ];
    let mut cases = vec![source.clone()];
    for (radians, declared) in [
        (-3e-8, "1.E-7"),
        (3e-9, "1.E-7"),
        (3e-8, "1.E-7"),
        (-3e-5, "1.E-4"),
    ] {
        let text = tilted(radians, axis);
        assert_ne!(text, source);
        assert!(text.contains(DECLARED));
        cases.push(text.replace(DECLARED, &format!("LENGTH_MEASURE({declared})")));
    }
    for (case, text) in cases.iter().enumerate().flat_map(|(i, text)| {
        let turned = text.replace("EDGE_LOOP('',(#272,#273))", "EDGE_LOOP('',(#273,#272))");
        assert_ne!(&turned, text);
        [
            (format!("case {i}"), text.clone()),
            (format!("case {i} turned"), turned),
        ]
    }) {
        let part = haecceity::read_step(text.as_bytes()).unwrap();
        let [seam] = part.uv_loops(0).unwrap() else {
            panic!("{case}: one loop")
        };
        // The chart's u runs from 0 to 1.
        assert!(
            seam.points
                .windows(2)
                .all(|w| (w[1].0 - w[0].0).abs() < 0.5),
            "{case}: the seam jumps across the chart"
        );
        // Right, but for now by luck: both uses of the seam stand at one end (#604).
        assert!(part.recovered(0).is_none(), "{case}");
    }
    // A loose declaration must not stop the lemon's rim, 0.01 mm off, from crossing.
    let lemon = std::fs::read_to_string(fixtures.join("lemon_tip.step")).unwrap();
    assert!(lemon.contains(DECLARED) && lemon.contains("(#69,#88,#89)"));
    for loop_edges in ["(#69,#88,#89)", "(#88,#89,#69)", "(#89,#69,#88)"] {
        let text = lemon
            .replace(DECLARED, "LENGTH_MEASURE(1.E-2)")
            .replace("(#69,#88,#89)", loop_edges);
        let part = haecceity::read_step(text.as_bytes()).unwrap();
        let [area, _] = part.face_mass(0).expect("measured at 0.01 mm");
        close(loop_edges, area, 0.000_694_470_011_731_561_8);
    }
    for name in [
        "lemon_tip.step",
        "bow_apple_noisy.step",
        "spheroid_cap_rim.step",
    ] {
        let part = haecceity::read_step_file(&fixtures.join(name)).unwrap();
        assert!(part.recovered(0).is_none(), "{name}");
    }
}

/// The text of a gzipped fixture beside these tests.
fn gzipped(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    let bytes = haecceity::step::decode_step_file_bytes(&path, std::fs::read(&path).unwrap());
    String::from_utf8(bytes.unwrap()).unwrap()
}

/// The STEP text with every EDGE_LOOP starting `start` edges later.
fn loops_from(source: &str, start: usize) -> String {
    let mut parts = source.split("EDGE_LOOP('',(");
    let mut text = parts.next().unwrap().to_string();
    for part in parts {
        let (list, rest) = part.split_once("))").unwrap();
        let mut edges: Vec<_> = list.split(',').map(str::trim).collect();
        let n = edges.len();
        edges.rotate_left(start % n);
        text.push_str(&format!("EDGE_LOOP('',({})){rest}", edges.join(",")));
    }
    text
}

/// A whole circle of radius 5, centre 3 from the axis, revolved 230 degrees between two
/// planes: the lemon sector from pole to pole, and the same cut at z = 2 (README). The
/// circle starts on the far side of the axis, so both poles are inside knot spans. The whole
/// sector refused; the cut one was 8e-9 of its area out.
#[test]
fn lemon_sectors_with_poles_inside_knot_spans_are_exact() {
    let turn = 230f64.to_radians();
    // The integrals of r^2 dz and r ds for r = sqrt(25 - z^2) - 3, s the arc length.
    let square = |z: f64| {
        34.0 * z - z.powi(3) / 3.0 - 3.0 * (z * (25.0 - z * z).sqrt() + 25.0 * (z / 5.0).asin())
    };
    let skin = |z: f64| 5.0 * z - 15.0 * (z / 5.0).asin();
    for (name, face, top) in [
        ("lemon_sector_230.step", 0, 4.0),
        ("lemon_sector_230_cut.step", 1, 2.0),
    ] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name);
        let source = std::fs::read_to_string(path).unwrap();
        for start in 0..3 {
            let part = haecceity::read_step(loops_from(&source, start).as_bytes()).unwrap();
            let what = format!("{name} start {start}");
            let [area, _] = part
                .face_mass(face)
                .unwrap_or_else(|| panic!("{what}: refused"));
            close(&what, area, turn * (skin(top) - skin(-4.0)));
            let (volume, _) = part.solid_mass(0).expect("the solid has a mass");
            let want = turn / 2.0 * (square(top) - square(-4.0));
            close(&format!("{what} volume"), volume, want);
        }
    }
}

/// kentron's ball of radius 2 swung 120 degrees about an axis 1 from its centre (README):
/// three of its faces revolve a circle that crosses the axis inside a knot span, and the
/// volume came out 2.1e-5 too small. The exact volume integrates its slices across z.
/// Starts 0 to 3 cover every start of its loops of three and four edges.
#[test]
fn a_ball_swung_across_its_axis_is_exact_from_any_loop_start() {
    let source = gzipped("ke-ball-swung.step.gz");
    for start in 0..4 {
        let part = haecceity::read_step(loops_from(&source, start).as_bytes()).unwrap();
        let (volume, area) = part.solid_mass(0).expect("the solid has a mass");
        close(
            &format!("start {start} volume"),
            volume,
            59.333_194_348_870_2,
        );
        close(&format!("start {start} area"), area, 75.532_870_452_060_8);
    }
}

/// A sphere beside a Meissner strip whose sense is flipped in the file no longer corroborates the
/// strip's loop, so the solid is refused, and within a bounded number of integrand
/// evaluations (at most 373,633 a face). Read as a strip all the same, one ran for minutes,
/// past 3,000,000.
#[test]
fn a_flipped_neighbour_of_a_revolved_strip_refuses_within_bounded_work() {
    for (name, spheres) in [
        ("oc-meissner-corner.step.gz", [1, 2, 3]),
        ("oc-meissner-face.step.gz", [1, 3, 5]),
    ] {
        for sphere in spheres {
            let source = gzipped(name);
            let (at, _) = source.match_indices("ADVANCED_FACE(").nth(sphere).unwrap();
            let (before, face) = source.split_at(at);
            let text = format!("{before}{}", face.replacen(",.T.);", ",.F.);", 1));
            let part = haecceity::read_step(text.as_bytes())
                .unwrap()
                .with_integration_budget(1_000_000);
            assert!(part.faces[sphere].reversed);
            let budget = part.integration_budget().unwrap();
            let what = format!("{name}, face {sphere} flipped");
            assert!(budget.refused.is_empty(), "{what}: work {:?}", budget.work);
            assert!(part.solid_mass(0).is_none(), "{what}: measured");
        }
    }
}

/// brep-bench's two Meissner bodies of width s = 10, as Open CASCADE writes them (README).
/// Each rounds three edges with a pole-to-pole strip of a circle of radius s revolved about
/// a chord of length s. Closed forms: V = (2/3 - (√3/4) acos(1/3)) π s³ and
/// A = (2 - (√3/2) acos(1/3)) π s². A strip turns through the tetrahedron's dihedral angle,
/// acos(1/3), so its area is acos(1/3) s² (1 - √3 π/6). Four of the six strips refused.
///
/// A strip's own sense flipped is read as written, as elsewhere: the strip is then the rest
/// of its lemon, facing inward. One flipped strip gives the body less the whole lemon,
/// 389.1761591; all three give 327.8083852.
#[test]
fn meissner_bodies_measure_from_any_loop_start() {
    let fold = (1.0_f64 / 3.0).acos();
    let volume = (2.0 / 3.0 - 3f64.sqrt() / 4.0 * fold) * PI * 1000.0;
    let area = (2.0 - 3f64.sqrt() / 2.0 * fold) * PI * 100.0;
    let strip = fold * 100.0 * (1.0 - 3f64.sqrt() * PI / 6.0);
    for (name, strips) in [
        ("oc-meissner-corner.step.gz", [4, 5, 6]),
        ("oc-meissner-face.step.gz", [2, 4, 6]),
    ] {
        let source = gzipped(name);
        for start in 0..3 {
            let text = loops_from(&source, start);
            let part = haecceity::read_step(text.as_bytes()).unwrap();
            for face in strips {
                let what = format!("{name} start {start} face {face}");
                let [got, _] = part
                    .face_mass(face)
                    .unwrap_or_else(|| panic!("{what}: refused"));
                close(&what, got, strip);
            }
            let (v, a) = part.solid_mass(0).expect("the solid has a mass");
            close(&format!("{name} start {start} volume"), v, volume);
            close(&format!("{name} start {start} area"), a, area);
        }
    }
}

#[test]
fn revolution_shafts_and_cone_have_analytic_mass_and_moments() {
    for (name, volume, area, centroid) in [
        (
            "truck_pub_shaft_only.step.gz",
            15000.0 * PI,
            2850.0 * PI,
            [40.0, 0.0, 0.0],
        ),
        (
            "revolution_shaft.step.gz",
            15000.0 * PI,
            2850.0 * PI,
            [40.0, 0.0, 0.0],
        ),
        (
            "revolution_line_shaft.step.gz",
            15000.0 * PI,
            2850.0 * PI,
            [40.0, 0.0, 0.0],
        ),
        (
            "revolution_cone.step.gz",
            12.0 * PI,
            24.0 * PI,
            [1.0, 0.0, 0.0],
        ),
    ] {
        for placement in [IDENTITY, motion()] {
            let part = fixture(name, &placement);
            assert!(part.unresolved_faces().is_empty());
            assert!(part.unresolved_edges().is_empty());
            assert!(part.solid_is_valid(0));
            assert!(part.faces.iter().all(|f| matches!(
                f.surface,
                Surface::Freeform {
                    kind: "REVOLUTION",
                    ..
                }
            )));
            let (v, a) = part.solid_mass(0).unwrap();
            close(&format!("{name} volume at {placement:?}"), v, volume);
            close(&format!("{name} solid area at {placement:?}"), a, area);
            let (v, c) = part.volume_centroid().unwrap();
            close(&format!("{name} volume at {placement:?}"), v, volume);
            let want = std::array::from_fn(|i| {
                geom::dot(
                    [placement[i][0], placement[i][1], placement[i][2]],
                    centroid,
                ) + placement[i][3]
            });
            assert!(
                geom::dist(c, want) < 1e-8,
                "{name} centroid: {c:?} vs {want:?}"
            );
            let mut sum = [0.0; 3];
            let mut face_area = 0.0;
            for i in 0..part.faces.len() {
                let m = part.face_moments(i).unwrap();
                face_area += m.area;
                sum = geom::add(sum, m.area_vector);
            }
            close(
                &format!("{name} summed face area at {placement:?}"),
                face_area,
                area,
            );
            assert!(
                geom::norm(sum) < 1e-9 * area,
                "{name} closed area vector: {sum:?}"
            );
        }
    }
}

#[test]
fn mass_keeps_the_prescribed_orientation() {
    for name in ["revolution_shaft.step.gz", "revolution_line_shaft.step.gz"] {
        let mut part = fixture(name, &IDENTITY);
        for face in &mut part.faces {
            face.reversed = !face.reversed;
        }
        let (volume, area) = part.solid_mass(0).unwrap();
        close(&format!("{name} reversed volume"), volume, -15000.0 * PI);
        close(&format!("{name} area"), area, 2850.0 * PI);
    }
}

#[test]
fn radial_line_disk_and_far_side_annulus_have_analytic_signed_flux() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/revolution_line_shaft.step.gz");
    let text =
        haecceity::step::decode_step_file_bytes(&path, std::fs::read(&path).unwrap()).unwrap();
    // The swept curves themselves must be LINEs, not merely the seam edges.
    let (model, _) = step_io::read(text.as_slice()).unwrap();
    assert_eq!(model.all::<step_io::model::SurfaceOfRevolution>().len(), 5);
    assert!(
        model
            .all::<step_io::model::SurfaceOfRevolution>()
            .all(|(_, s)| matches!(s.swept_curve, step_io::model::CurveRef::Line(_)))
    );
    let part = fixture("revolution_line_shaft.step.gz", &IDENTITY);
    for (faces, x, quarter_area, nx) in [
        (0..4, 0.0, 225.0 * PI / 4.0, -1.0),
        (8..12, 40.0, 125.0 * PI / 4.0, 1.0),
    ] {
        for f in faces {
            let [area, flux] = part.face_mass(f).unwrap();
            close(
                &format!("revolution_line_shaft.step.gz face {f} area"),
                area,
                quarter_area,
            );
            assert!((flux - x * nx * quarter_area).abs() < 1e-9 * quarter_area);
            let m = part.face_moments(f).unwrap();
            assert!((m.centroid[0] - x).abs() < 1e-9);
            assert!(geom::dist(m.area_vector, [nx * quarter_area, 0.0, 0.0]) < 1e-9 * quarter_area);
        }
    }
}

#[path = "../../../tests/common/shaft_loops.rs"]
mod shaft_loops;

/// The small end caps meet the axis at v = 1. Starting there must still close
/// the parameter boundary across the centre, where every u is the same point.
#[test]
fn shaft_cap_domains_and_repairs_survive_loop_rotation() {
    for (file, caps) in [
        ("truck_master_shaft_only.step.gz", [4, 9, 14, 19]),
        ("truck_master_shaft_hole.step.gz", [11, 12, 13, 18]),
    ] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures")
            .join(file);
        let [original, one, half] = shaft_loops::reads(&path);
        for part in [one, half] {
            for face in caps {
                assert!(
                    part.domain(face).unwrap().contains(0.5, 0.5),
                    "{file} face {face}"
                );
            }
            assert_eq!(part.input_repairs(), original.input_repairs(), "{file}");
            assert_eq!(
                shaft_loops::senses(&part),
                shaft_loops::senses(&original),
                "{file}"
            );
            close(
                file,
                part.solid_mass(0).unwrap().0,
                original.solid_mass(0).unwrap().0,
            );
            for face in 0..part.faces.len() {
                close(
                    file,
                    part.face_mass(face).unwrap()[0],
                    original.face_mass(face).unwrap()[0],
                );
            }
        }
    }
}

#[test]
fn truck_master_inward_shell_is_repaired_and_reported() {
    for placement in [IDENTITY, motion()] {
        let part = fixture("truck_master_shaft_only.step.gz", &placement);
        assert_eq!(
            part.input_repairs(),
            ["solid 0: inverted closed shell repaired"]
        );
        let (volume, area) = part.solid_mass(0).unwrap();
        // Exact geometry.
        close(
            "truck_master_shaft_only.step.gz repaired volume",
            volume,
            15000.0 * PI,
        );
        close(
            "truck_master_shaft_only.step.gz repaired area",
            area,
            2850.0 * PI,
        );
        assert!(part.faces.iter().all(|f| !f.reversed));
    }
}

#[test]
fn truck_master_bore_repairs_only_proved_inward_normals() {
    use haecceity::classify::{Classifier, State};
    let part = fixture("truck_master_shaft_hole.step.gz", &IDENTITY);
    // Every material side is now proved before correcting the twenty inward normals;
    // the four outward bore normals and all boundary wires are preserved.
    assert_eq!(
        part.input_repairs(),
        ["solid 0: mixed face senses repaired (20 faces)"]
    );
    close(
        "truck_master_shaft_hole.step.gz repaired mixed volume",
        part.solid_mass(0).unwrap().0,
        46139.11558182846,
    );
    assert!(part.solid_is_valid(0));
    for (i, f) in part.faces.iter().enumerate() {
        assert_eq!(f.reversed, [15, 16, 21, 22].contains(&i), "face {i}");
    }
    let classifier = Classifier::for_solid(&part, 0);
    for (face, want) in [
        (0, (State::Out, State::In)),
        (15, (State::Out, State::In)),
        (16, (State::Out, State::In)),
        (21, (State::Out, State::In)),
        (22, (State::Out, State::In)),
    ] {
        let (p, (u, v)) = part.position_at(face, 0.37, 0.41).unwrap();
        let n = part.face_normal(face, u, v).unwrap();
        let sides = (
            classifier.classify(geom::add(p, geom::scale(n, 1e-3))),
            classifier.classify(geom::sub(p, geom::scale(n, 1e-3))),
        );
        assert_eq!(sides, want, "face {face}");
    }
}

#[test]
fn independent_inversion_repairs_but_first_outward_mixed_face_skips_repair() {
    use haecceity::classify::{Classifier, State};
    for name in ["revolution_shaft.step.gz", "revolution_line_shaft.step.gz"] {
        let original = fixture(name, &IDENTITY);
        assert!(original.input_repairs().is_empty());
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures")
            .join(name);
        let text =
            haecceity::step::decode_step_file_bytes(&path, std::fs::read(&path).unwrap()).unwrap();
        let text = String::from_utf8(text).unwrap();
        for mixed in [false, true] {
            // Change only the independent file's face senses, exercising the import path
            // without changing the fixture bytes or relying on truck's exporter.
            let mut face_count = 0;
            let inverted = text
                .lines()
                .map(|line| {
                    if line.contains(" = ADVANCED_FACE(") {
                        let i = face_count;
                        face_count += 1;
                        assert!(line.ends_with(",.T.);"));
                        if !mixed || i != 0 {
                            return line.replace(",.T.);", ",.F.);");
                        }
                    }
                    line.to_owned()
                })
                .collect::<Vec<_>>()
                .join("\n");
            assert_eq!(face_count, original.faces.len());
            let imported = haecceity::read_step(inverted.as_bytes()).unwrap();
            // Start with fresh caches and keep the same master pcurves in both
            // comparisons, including trims defined on the adjacent revolution.
            let mut raw = original.transformed(&IDENTITY).unwrap();
            for (i, face) in raw.faces.iter_mut().enumerate() {
                if !mixed || i != 0 {
                    face.reversed = !face.reversed;
                }
            }
            // A mixed shell's senses contradict its shell: the side net refuses it (#591).
            let before = raw.solid_mass(0);
            if mixed {
                assert_eq!(before, None);
            } else {
                assert!(before.unwrap().0 < 0.0);
            }
            let repaired = raw.repair_inverted_shells();
            assert_eq!(imported.input_repairs(), repaired.input_repairs());
            assert_eq!(imported.solid_mass(0), repaired.solid_mass(0));
            // The bounded cheap proof deliberately retains a mixed shell when its
            // first decisive witness is outward. Avoiding eager quadrature restores
            // main's cost; retain this limitation explicitly rather than claiming
            // face-order-independent mixed repair.
            if mixed {
                assert!(repaired.input_repairs().is_empty());
                assert_eq!(repaired.solid_mass(0), None);
                for (i, face) in repaired.faces.iter().enumerate() {
                    assert_eq!(
                        face.reversed,
                        if i == 0 {
                            original.faces[i].reversed
                        } else {
                            !original.faces[i].reversed
                        }
                    );
                    for (a, b) in face.loops.iter().zip(&original.faces[i].loops) {
                        assert_eq!(a.edges, b.edges);
                    }
                }
                continue;
            }
            let message = "solid 0: inverted closed shell repaired";
            assert_eq!(repaired.input_repairs(), [message]);
            close(
                &format!("{name} repaired volume"),
                repaired.solid_mass(0).unwrap().0,
                15000.0 * PI,
            );
            close(
                &format!("{name} repaired centroid volume"),
                repaired.volume_centroid().unwrap().0,
                15000.0 * PI,
            );
            for f in 0..original.faces.len() {
                assert_eq!(repaired.faces[f].reversed, original.faces[f].reversed);
                assert!(
                    geom::dist(
                        repaired.face_moments(f).unwrap().area_vector,
                        original.face_moments(f).unwrap().area_vector
                    ) < 1e-8
                );
            }
            let classifier = Classifier::for_solid(&repaired, 0);
            assert_eq!(classifier.classify([20.0, 0.0, 0.0]), State::In);
            assert_eq!(classifier.classify([20.0, 20.0, 0.0]), State::Out);
            assert_eq!(repaired.repair_inverted_shells().input_repairs().len(), 1);
        }
    }
}

#[test]
fn malformed_truck_pub_hole_is_refused() {
    let error = read_step_file_placed(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/broken/truck_pub_shaft_hole.step.gz"),
        &IDENTITY,
    )
    .expect_err("duplicate STEP entity IDs must not be silently overwritten");
    assert!(
        error.to_string().contains("duplicate entity #539"),
        "{error}"
    );
}

// Model last-ulp differences in step-io's trigonometric NURBS conversion, rebuilding
// its caches too. Before the geometric retry, rotated shaft trial 0 gave 49974.59424876291.
#[test]
fn revolution_control_net_ulp_perturbations() {
    use haecceity::nurbs::NurbsSurface;
    for (name, volume, area, cx) in [
        (
            "truck_pub_shaft_only.step.gz",
            15000.0 * PI,
            2850.0 * PI,
            40.0,
        ),
        ("revolution_shaft.step.gz", 15000.0 * PI, 2850.0 * PI, 40.0),
        (
            "revolution_line_shaft.step.gz",
            15000.0 * PI,
            2850.0 * PI,
            40.0,
        ),
        ("revolution_cone.step.gz", 12.0 * PI, 24.0 * PI, 1.0),
    ] {
        for placement in [IDENTITY, motion()] {
            let original = fixture(name, &placement);
            for trial in 0..32u64 {
                let mut bits = trial + 1;
                let mut faces = original.faces.clone();
                for face in &mut faces {
                    if let Surface::Freeform { surface, .. } = &mut face.surface {
                        let mut poles = surface.control_points.clone();
                        for p in poles.iter_mut().flatten() {
                            for x in p {
                                bits ^= bits << 13;
                                bits ^= bits >> 7;
                                bits ^= bits << 17;
                                let shift = (bits % 17) as i32 - 8;
                                for _ in 0..shift.abs() {
                                    *x = if shift > 0 {
                                        x.next_up()
                                    } else {
                                        x.next_down()
                                    };
                                }
                            }
                        }
                        **surface = NurbsSurface::new(
                            surface.degree_u,
                            surface.degree_v,
                            poles,
                            surface.weights.clone(),
                            surface.knots_u.clone(),
                            surface.knots_v.clone(),
                        )
                        .unwrap();
                    }
                }
                let part =
                    haecceity::Part::new(faces, original.edges.clone(), original.solids.clone());
                let context = format!("{name} control-net trial {trial} pose {placement:?}");
                let (v, a) = part
                    .solid_mass(0)
                    .unwrap_or_else(|| panic!("{context} solid mass unresolved"));
                close(&format!("{context} volume"), v, volume);
                close(&format!("{context} area"), a, area);
                let (v, c) = part
                    .volume_centroid()
                    .unwrap_or_else(|| panic!("{context} centroid unresolved"));
                close(&format!("{context} centroid volume"), v, volume);
                let want = [0, 1, 2].map(|i| placement[i][0] * cx + placement[i][3]);
                assert!(
                    geom::dist(c, want) < 1e-9,
                    "{context} centroid {c:?} vs {want:?}"
                );
            }
        }
    }
}

#[test]
fn radial_line_sheet_choice_tolerates_axis_coordinate_roundoff() {
    let name = "revolution_line_shaft.step.gz";
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name);
    let bytes =
        haecceity::step::decode_step_file_bytes(&path, std::fs::read(&path).unwrap()).unwrap();
    let text = String::from_utf8(bytes).unwrap();
    for shift in [-8i32, -4, -2, -1, 0, 1, 2, 4, 8] {
        let mut changed = 0;
        let text = text
            .lines()
            .map(|line| {
                if line.contains("CARTESIAN_POINT") {
                    let (prefix, coords) = line.rsplit_once(",(").unwrap();
                    let coords = coords.strip_suffix("));").unwrap();
                    let mut p: Vec<f64> = coords
                        .split(',')
                        .map(|x| x.trim().parse().unwrap())
                        .collect();
                    if p.len() == 3 {
                        p[1] += 1.0; // translate the whole geometry, leaving 2D pcurves alone
                        if line.starts_with("#72 =") {
                            // This LINE's origin lies on the axis. Nudge its translated y=1
                            // either way by a few ulps, rather than testing subnormal zero.
                            for _ in 0..shift.abs() {
                                p[1] = if shift > 0 {
                                    p[1].next_up()
                                } else {
                                    p[1].next_down()
                                };
                            }
                            changed += 1;
                        }
                        return format!("{prefix},({:.17E},{:.17E},{:.17E}));", p[0], p[1], p[2]);
                    }
                }
                line.to_owned()
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(changed, 1);
        let part = haecceity::read_step(text.as_bytes()).unwrap();
        let context = format!("{name} axis origin {shift} ulps");
        let (v, a) = part
            .solid_mass(0)
            .unwrap_or_else(|| panic!("{context} solid mass unresolved"));
        close(&format!("{context} volume"), v, 15000.0 * PI);
        close(&format!("{context} area"), a, 2850.0 * PI);
        let (_, c) = part.volume_centroid().unwrap();
        assert!(
            geom::dist(c, [40., 1., 0.]) < 1e-9,
            "{context} centroid {c:?}"
        );
    }
}

#[test]
fn fully_reversed_shell_restores_wires_validity_and_convexity() {
    let name = "parts/frames/box_moved.step";
    let original = fixture(name, &IDENTITY);
    assert_eq!(original.faces.len(), 6);
    assert!(
        original
            .faces
            .iter()
            .all(|f| matches!(f.surface, Surface::Plane { .. }))
    );
    assert!(original.solid_is_geometrically_valid(0));
    // This box is rigidly moved, including a rotation. Its three mutually orthogonal
    // incident edge vectors give the analytic volume independently of surface flux.
    let vertex = original.edges[0].vertices.0;
    let sides: Vec<_> = original
        .edges
        .iter()
        .filter_map(|e| {
            if e.vertices.0 == vertex {
                Some(geom::sub(e.end, e.start))
            } else if e.vertices.1 == vertex {
                Some(geom::sub(e.start, e.end))
            } else {
                None
            }
        })
        .collect();
    assert_eq!(sides.len(), 3);
    for i in 0..3 {
        for j in i + 1..3 {
            assert!(
                geom::dot(sides[i], sides[j]).abs()
                    < 1e-9 * geom::norm(sides[i]) * geom::norm(sides[j])
            );
        }
    }
    let volume = geom::dot(sides[0], geom::cross(sides[1], sides[2])).abs();
    close(
        &format!("{name} analytic box volume"),
        original.solid_mass(0).unwrap().0,
        volume,
    );
    let mut faces = original.faces.clone();
    for face in &mut faces {
        face.reversed = !face.reversed;
        for lp in &mut face.loops {
            lp.edges.reverse();
            for (_, forward) in &mut lp.edges {
                *forward = !*forward;
            }
        }
    }
    let raw = haecceity::Part::new(faces, original.edges.clone(), original.solids.clone());
    assert!(raw.solid_is_valid(0));
    close(
        &format!("{name} fully reversed volume"),
        raw.solid_mass(0).unwrap().0,
        -volume,
    );
    let repaired = raw.repair_inverted_shells();
    assert_eq!(
        repaired.input_repairs(),
        ["solid 0: inverted closed shell repaired"]
    );
    close(
        &format!("{name} repaired volume"),
        repaired.solid_mass(0).unwrap().0,
        volume,
    );
    assert!(
        repaired.solid_is_geometrically_valid(0),
        "{name} repaired bad faces: {:?}",
        repaired.bad_faces(0)
    );
    for f in 0..original.faces.len() {
        for n in original.neighbours(f) {
            assert_eq!(
                repaired.arc(f, n),
                original.arc(f, n),
                "{name} convexity at {f}/{n}"
            );
        }
    }
}

/// The mixed-normal fallback never guesses a missing material side or reverses
/// mixed/inward wires piecemeal. These inputs retain their original face senses.
#[test]
fn mixed_normal_repair_refuses_unproved_faces_and_inward_wires() {
    let repaired = fixture("truck_master_shaft_hole.step.gz", &IDENTITY);
    for variant in 0..3 {
        let mut faces = repaired.faces.clone();
        for (i, face) in faces.iter_mut().enumerate() {
            if ![15, 16, 21, 22].contains(&i) {
                face.reversed = !face.reversed;
            }
            if variant == 1 {
                for lp in &mut face.loops {
                    lp.edges.reverse();
                    for (_, forward) in &mut lp.edges {
                        *forward = !*forward;
                    }
                }
            }
        }
        if variant == 0 {
            faces[15].surface = Surface::Other { kind: "unproved" };
        } else if variant == 2 {
            faces[15].loops[0].edges.pop();
        }
        let senses: Vec<_> = faces.iter().map(|f| f.reversed).collect();
        let part = haecceity::Part::new(faces, repaired.edges.clone(), repaired.solids.clone())
            .repair_inverted_shells();
        assert!(part.input_repairs().is_empty(), "variant {variant}");
        assert_eq!(
            part.faces.iter().map(|f| f.reversed).collect::<Vec<_>>(),
            senses
        );
    }
}

/// Pin the permitted face-order limitation of the bounded outward shortcut.
/// Rotations placing an already-outward bore face first retain the mixed shell;
/// rotations starting inward still repair it after all the full proofs.
#[test]
fn mixed_shaft_repair_documents_the_first_outward_witness_limit() {
    let original = fixture("truck_master_shaft_hole.step.gz", &IDENTITY);
    let n = original.faces.len();
    let expected = original.solid_mass(0).unwrap();
    for rotation in 0..n {
        let mut faces = original.faces.clone();
        for (i, face) in faces.iter_mut().enumerate() {
            if ![15, 16, 21, 22].contains(&i) {
                face.reversed = !face.reversed;
            }
        }
        faces.rotate_left(rotation);
        let mut solids = original.solids.clone();
        for f in &mut solids[0].faces {
            *f = (*f + n - rotation) % n;
        }
        solids[0].faces.rotate_left(rotation);
        let raw = haecceity::Part::new(faces, original.edges.clone(), solids);
        // The mixed shell's senses contradict its shell: the side net refuses it (#591).
        assert_eq!(raw.solid_mass(0), None, "rotation {rotation}");
        let part = raw.repair_inverted_shells();
        let retained = [15, 16, 21, 22].contains(&rotation);
        if retained {
            assert!(part.input_repairs().is_empty(), "rotation {rotation}");
            assert_eq!(part.solid_mass(0), None, "rotation {rotation}");
        } else {
            assert_eq!(
                part.input_repairs(),
                ["solid 0: mixed face senses repaired (20 faces)"],
                "rotation {rotation}"
            );
        }
        for (i, face) in part.faces.iter().enumerate() {
            let expected_face = &original.faces[(i + rotation) % n];
            assert_eq!(face.reversed, retained || expected_face.reversed);
            for (a, b) in face.loops.iter().zip(&expected_face.loops) {
                assert_eq!(a.edges, b.edges);
            }
        }
        if !retained {
            let mass = part.solid_mass(0).unwrap();
            close("permuted volume", mass.0, expected.0);
            close("permuted area", mass.1, expected.1);
        }
    }
}

/// Issue #593: a circle tangent to the axis, revolved part of a turn, is bounded by a horn torus
/// (major = minor) whose two boundary circles meet at its apex, where u is arbitrary. The vertex
/// there is off the apex by round-off, as written files have it, in a few directions: its foot
/// point's u is then whatever that direction gives. The face must span the revolved angle, not
/// its complement: Pappus's volume θRπr², area θR·2πr plus the two end disks, and the centroid
/// on the bisector at the disk's centroid radius.
#[test]
fn horn_torus_through_its_apex_spans_the_revolved_angle() {
    let r = 1.5;
    for (theta, foot) in [PI / 2.0, PI]
        .into_iter()
        .flat_map(|theta| [1.0, 3.2, 4.1, 5.0].map(|foot: f64| (theta, foot)))
    {
        let (s, c) = theta.sin_cos();
        let p = |v: [f64; 3]| format!("({:?},{:?},{:?})", v[0], v[1], v[2]);
        let n_end = [-s, c, 0.0];
        let text = format!(
            "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\nFILE_NAME('','',(''),(''),'','','');\n\
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
#1=APPLICATION_CONTEXT('');\n#2=PRODUCT_CONTEXT('',#1,'mechanical');\n#3=PRODUCT('p','p','',(#2));\n\
#4=PRODUCT_DEFINITION_FORMATION('','',#3);\n#5=PRODUCT_DEFINITION_CONTEXT('part definition',#1,'design');\n\
#6=PRODUCT_DEFINITION('design','',#4,#5);\n#7=PRODUCT_DEFINITION_SHAPE('','',#6);\n\
#8=(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.));\n#9=(NAMED_UNIT(*) PLANE_ANGLE_UNIT() SI_UNIT($,.RADIAN.));\n\
#10=(NAMED_UNIT(*) SI_UNIT($,.STERADIAN.) SOLID_ANGLE_UNIT());\n\
#11=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-7),#8,'distance_accuracy_value','');\n\
#12=(GEOMETRIC_REPRESENTATION_CONTEXT(3) GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#11)) GLOBAL_UNIT_ASSIGNED_CONTEXT((#8,#9,#10)) REPRESENTATION_CONTEXT('','3D'));\n\
#19=CARTESIAN_POINT('',{vertex});\n#20=CARTESIAN_POINT('',(0.,0.,0.));\n#21=VERTEX_POINT('',#19);\n\
#22=DIRECTION('',(0.,0.,1.));\n#23=DIRECTION('',(1.,0.,0.));\n\
#24=AXIS2_PLACEMENT_3D('',#20,#22,#23);\n#25=TOROIDAL_SURFACE('',#24,{r:?},{r:?});\n\
#30=DIRECTION('',(0.,-1.,0.));\n#31=AXIS2_PLACEMENT_3D('',#20,#30,#23);\n#32=PLANE('',#31);\n\
#33=CARTESIAN_POINT('',({r:?},0.,0.));\n#34=DIRECTION('',(-1.,0.,0.));\n\
#35=AXIS2_PLACEMENT_3D('',#33,#30,#34);\n#36=CIRCLE('',#35,{r:?});\n#37=EDGE_CURVE('',#21,#21,#36,.T.);\n\
#40=DIRECTION('',{ne});\n#41=DIRECTION('',{er});\n#42=AXIS2_PLACEMENT_3D('',#20,#40,#41);\n#43=PLANE('',#42);\n\
#44=CARTESIAN_POINT('',{centre});\n#45=DIRECTION('',{ner});\n\
#46=AXIS2_PLACEMENT_3D('',#44,#40,#45);\n#47=CIRCLE('',#46,{r:?});\n#48=EDGE_CURVE('',#21,#21,#47,.T.);\n\
#50=ORIENTED_EDGE('',*,*,#37,.T.);\n#51=EDGE_LOOP('',(#50));\n#52=FACE_OUTER_BOUND('',#51,.T.);\n\
#53=ADVANCED_FACE('start',(#52),#32,.T.);\n\
#54=ORIENTED_EDGE('',*,*,#48,.T.);\n#55=EDGE_LOOP('',(#54));\n#56=FACE_OUTER_BOUND('',#55,.T.);\n\
#57=ADVANCED_FACE('end',(#56),#43,.T.);\n\
#58=ORIENTED_EDGE('',*,*,#37,.F.);\n#59=ORIENTED_EDGE('',*,*,#48,.F.);\n#60=EDGE_LOOP('',(#58,#59));\n\
#61=FACE_OUTER_BOUND('',#60,.T.);\n#62=ADVANCED_FACE('torus',(#61),#25,.T.);\n\
#63=CLOSED_SHELL('',(#53,#57,#62));\n#64=MANIFOLD_SOLID_BREP('',#63);\n\
#65=ADVANCED_BREP_SHAPE_REPRESENTATION('',(#24,#64),#12);\n#66=SHAPE_DEFINITION_REPRESENTATION(#7,#65);\n\
ENDSEC;\nEND-ISO-10303-21;\n",
            ne = p(n_end),
            er = p([c, s, 0.0]),
            ner = p([-c, -s, 0.0]),
            centre = p([r * c, r * s, 0.0]),
            vertex = p([1e-15 * foot.cos(), 1e-15 * foot.sin(), 0.0]),
        );
        let part = haecceity::read_step(text.as_bytes()).unwrap();
        let disk = PI * r * r;
        let (volume, area) = part.solid_mass(0).expect("the solid has a mass");
        close(
            &format!("θ = {theta}, foot {foot}: volume"),
            volume,
            theta * r * disk,
        );
        close(
            &format!("θ = {theta}, foot {foot}: area"),
            area,
            theta * r * 2.0 * PI * r + 2.0 * disk,
        );
        let (_, centroid) = part.volume_centroid().expect("the solid has a centroid");
        // The disk's centroid radius about the axis is r + r²/(4r) (∫ρ² over ∫ρ), on the bisector.
        let rho = 2.0 * (r + r / 4.0) * (theta / 2.0).sin() / theta;
        let want = [rho * (theta / 2.0).cos(), rho * (theta / 2.0).sin(), 0.0];
        assert!(
            geom::dist(centroid, want) <= 1e-9 * r,
            "θ = {theta}, foot {foot}: centroid {centroid:?} vs {want:?}"
        );
    }
}

/// Issue #599: two brep-conformance 3.0.1 revolved solids (README) that refused mass.
/// `paraboloid_tip.step` is a paraboloid ρ² = 8z cut by a plane 1e-4 below its apex: its rim,
/// 0.03 mm from the apex, inverted to the apex itself (Newton stops on a collapsed side), so the
/// cap's side could not be read. `half_lemon.step` is a lemon (a circle of radius 5 whose centre
/// lies 3 from the axis, revolved) halved through its axis: its loop's two meridians jump half a
/// turn at each pole, read as a loop winding round the axis through both poles, which is
/// refused. Both must have their exact volume and area. A noisy 181° horn revolve must not be
/// read as the whole horn torus more, nor two or four stacked lemons as their complement, nor an
/// open shell of them as anything but its own area (#660), nor two stacked lemons' area as 3e-8
/// off (#666), nor a bow apple as a value 6e-6 off (#659), and a two-sheet crescent must have its
/// exact mass (#677).
#[test]
fn a_paraboloid_tip_and_a_half_lemon_have_their_exact_mass() {
    let at = |name: &str| {
        haecceity::read_step_file(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures")
                .join(name),
        )
        .unwrap()
    };
    // The written plane lies 9.9999999999943962e-5 below the apex (40-digit arithmetic on the
    // file's numbers), so the tip is the paraboloid's cap of height h and rim radius² 8h.
    let (h, k) = (9.999_999_999_994_397e-5_f64, 8.0_f64);
    let r2 = k * h;
    let curved = PI * r2.sqrt() / (6.0 * h * h) * ((r2 + 4.0 * h * h).powf(1.5) - r2 * r2.sqrt());
    let part = at("paraboloid_tip.step");
    let (volume, area) = part.solid_mass(0).expect("the paraboloid tip has a mass");
    close("paraboloid tip: volume", volume, PI * r2 * h / 2.0);
    close("paraboloid tip: area", area, curved + PI * r2);
    // The half lemon: the arc of radius ρ = 5 from pole to pole, its centre a = 3 from the axis,
    // the poles h = 4 either side of it; θ = asin(h/ρ).
    let (rho, a, h) = (5.0_f64, 3.0_f64, 4.0_f64);
    let theta = (h / rho).asin();
    let whole = PI
        * ((rho * rho + a * a) * 2.0 * h
            - 2.0 * h.powi(3) / 3.0
            - 2.0 * a * (h * a + rho * rho * theta));
    let skin = 2.0 * PI * rho * (2.0 * h - 2.0 * a * theta);
    let lens = 2.0 * (rho * rho * theta - h * a);
    let part = at("half_lemon.step");
    let (volume, area) = part.solid_mass(0).expect("the half lemon has a mass");
    close("half lemon: volume", volume, whole / 2.0);
    close("half lemon: area", area, skin / 2.0 + lens);
    // `horn_181_noisy.step` (README): a disc of radius 1.5 tangent to the axis, revolved 181°,
    // its edges and vertices off by up to 1e-9. Leaving out every step at a pole read it as
    // the whole horn torus more (100.1148): it must have its own mass, or none.
    let rho = 1.5_f64;
    let turn = 181f64.to_radians();
    if let Some((volume, area)) = at("horn_181_noisy.step").solid_mass(0) {
        close("horn 181°: volume", volume, turn * rho * PI * rho * rho);
        close(
            "horn 181°: area",
            area,
            turn * 2.0 * PI * rho * rho + 2.0 * PI * rho * rho,
        );
    }
    // `horn_1_noisy.step` (README): the same disc revolved 1°, its points off by up to 1e-12.
    // Its nodes beside the pole lay 1e-13 off the axis, and following their angles read two
    // whole horn tori more (133.42, #651).
    let turn = 1f64.to_radians();
    let (volume, area) = at("horn_1_noisy.step")
        .solid_mass(0)
        .expect("the 1° horn has a mass");
    close("horn 1°: volume", volume, turn * rho * PI * rho * rho);
    close(
        "horn 1°: area",
        area,
        turn * 2.0 * PI * rho * rho + 2.0 * PI * rho * rho,
    );
    // `tangent_to_axis_270.step` (README): a profile touching the axis at an interior knot,
    // revolved 270°. Its step along that point was taken the short way, the 90° complement
    // (#599). Volume and area from an independent 40-digit integration of the file's profile.
    let (volume, area) = at("tangent_to_axis_270.step")
        .solid_mass(0)
        .expect("the 270° revolve touching its axis has a mass");
    close(
        "tangent to axis 270°: volume",
        volume,
        2_131.834_550_635_302,
    );
    close("tangent to axis 270°: area", area, 1_024.767_389_840_935_2);
    // `lemon_stack_225_noisy.step` (README): two of the lemons above stacked on the axis, one
    // profile touching it at an angle at its interior knot, revolved 225°, off by up to 1e-9.
    // The side planes' edges both have their middles at that touch, where each plane's domain
    // is pinched, so the loop was not corroborated and its pole steps were taken the short way:
    // the 45° complement (#660).
    let (rho, a, h) = (5.0_f64, 3.0_f64, 4.0_f64);
    let theta = (h / rho).asin();
    let whole = PI
        * ((rho * rho + a * a) * 2.0 * h
            - 2.0 * h.powi(3) / 3.0
            - 2.0 * a * (h * a + rho * rho * theta));
    let skin = 2.0 * PI * rho * (2.0 * h - 2.0 * a * theta);
    let lens = 2.0 * (rho * rho * theta - h * a);
    let turn = 225f64.to_radians() / (2.0 * PI);
    let (volume, area) = at("lemon_stack_225_noisy.step")
        .solid_mass(0)
        .expect("the stacked lemons have a mass");
    close("stacked lemons 225°: volume", volume, 2.0 * turn * whole);
    close(
        "stacked lemons 225°: area",
        area,
        2.0 * turn * skin + 2.0 * lens,
    );
    // `lemon_stack_180.step` (README): the same two lemons revolved 180°, no noise. Past the
    // interior pole a node was inverted onto another meridian beside the axis, and the nodes
    // after it slid along the axis: its area 3e-8 off, its volume exact (#666).
    let turn = 0.5;
    let (volume, area) = at("lemon_stack_180.step")
        .solid_mass(0)
        .expect("the stacked lemons have a mass");
    let exact = |context: &str, got: f64, want: f64| {
        assert!(
            (got - want).abs() <= 1e-12 * want,
            "{context}: {got} vs {want}"
        );
    };
    exact("stacked lemons 180°: volume", volume, 2.0 * turn * whole);
    exact(
        "stacked lemons 180°: area",
        area,
        2.0 * turn * skin + 2.0 * lens,
    );
    // `lemon_stack4_270_noisy.step` (README): four lemons stacked, revolved 270°, off by up to
    // 1e-9. Every quarter, half and three quarters of the side planes' edges lies where the
    // profile touches the axis, so the loop was not corroborated, and it read its 90°
    // complement (#660).
    let turn = 0.75;
    let (volume, area) = at("lemon_stack4_270_noisy.step")
        .solid_mass(0)
        .expect("the four stacked lemons have a mass");
    close("four lemons 270°: volume", volume, 4.0 * turn * whole);
    close(
        "four lemons 270°: area",
        area,
        4.0 * turn * skin + 4.0 * lens,
    );
    // Open shells of the stacked revolves alone, off by up to 1e-9 (README): no neighbours
    // corroborate their loops. `lemon_stack_open_225_noisy.step`, two lemons over 225°, read
    // 0.2 of its area (#660): taken the face's way, its steps at the poles are not the short way,
    // and nothing checks its sense, so it must have its own area or none.
    // `lemon_stack4_open_90_noisy.step`, four lemons over 90°, read three times its area, its
    // walk following noise beside the poles: its steps are the short way, and it answers.
    if let Some([area, _]) = at("lemon_stack_open_225_noisy.step").face_mass(0) {
        close("open two lemons 225°: area", area, 2.0 * 0.625 * skin);
    }
    let [area, _] = at("lemon_stack4_open_90_noisy.step")
        .face_mass(0)
        .expect("the open four lemons have an area");
    close("open four lemons 90°: area", area, 4.0 * 0.25 * skin);
    // The two lemons again, their profile with knot spans of 1e-4 and 1e-6 radians beside each
    // pole, revolved 90° with no noise (README). `lemon_stack_knots_90.step` read five times
    // its volume: reading its sides' edges at each knot span's quarters put every reading of
    // the shortest spans at the pinch. `lemon_stack_knots_90_300.step`, from 300°, was 1.6e-3
    // off: a node 2e-4 past the pinch was inverted onto another pole, and the walk followed it.
    // `lemon_stack_knots_open_90.step`, the face alone, was 5.7e-4 off (#660).
    let turn = 0.25;
    for name in ["lemon_stack_knots_90.step", "lemon_stack_knots_90_300.step"] {
        let (volume, area) = at(name)
            .solid_mass(0)
            .expect("the stacked lemons have a mass");
        exact(name, volume, 2.0 * turn * whole);
        exact(name, area, 2.0 * turn * skin + 2.0 * lens);
    }
    let [area, _] = at("lemon_stack_knots_open_90.step")
        .face_mass(0)
        .expect("the open stacked lemons have an area");
    exact("open knotted lemons 90°: area", area, 2.0 * turn * skin);
    // `bow_apple_noisy.step` (README): one apple face over two 90° sectors, its loop reaching
    // each pole twice, off by up to 1e-10. Its edge leaving a pole was inverted from the
    // previous edge's angle there, a quarter turn and more away, and its first node fell on a
    // wrong point (6e-6 of the volume, #659). Closing the turn at the first edge instead
    // of between sectors then refused this start (#830). See README for the closed forms.
    let (volume, area) = at("bow_apple_noisy.step")
        .solid_mass(0)
        .expect("the bow apple has a mass");
    close("bow apple: volume", volume, 768.870_163_820_388_1);
    close("bow apple: area", area, 603.786_066_397_606_3);
    // `crescent_225.step` (README): the lemon's arc out from pole to pole and back on a second
    // arc, of radius ρ' = √(3.3² + 16) about a centre 3.3 from the axis, one face, revolved 225°
    // with no noise. A point half a millimetre from a pole on one sheet was inverted onto the
    // other, its pole step read the wrong way round, and the solid refused (#677).
    let segment = |rho: f64, a: f64| {
        let theta = (h / rho).asin();
        (
            PI * ((rho * rho + a * a) * 2.0 * h
                - 2.0 * h.powi(3) / 3.0
                - 2.0 * a * (h * a + rho * rho * theta)),
            2.0 * PI * rho * (2.0 * h - 2.0 * a * theta),
            rho * rho * theta - h * a,
        )
    };
    let (outer, inner) = (
        segment(5.0, 3.0),
        segment((3.3f64 * 3.3 + 16.0).sqrt(), 3.3),
    );
    let turn = 225.0 / 360.0;
    let (volume, area) = at("crescent_225.step")
        .solid_mass(0)
        .expect("the crescent has a mass");
    exact("crescent 225°: volume", volume, turn * (outer.0 - inner.0));
    exact(
        "crescent 225°: area",
        area,
        turn * (outer.1 + inner.1) + 2.0 * (outer.2 - inner.2),
    );
}

/// Issue #951: the search for a face's furthest points stopped at the end of its surface's
/// parameters, also where the surface closes and the face goes on. `half_lemon.step` has the seam of
/// its surface in the middle of the face; its box was 0.047 mm too small on one side. The extents
/// were worked out from the arc turned about the axis, outside the library.
#[test]
fn a_box_goes_on_across_the_seam_of_a_closed_surface() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/half_lemon.step");
    let part = haecceity::read_step_file(&path).unwrap();
    let (min, max) = (
        [1.899_250_876, -0.474_730_764, 0.038_701_024],
        [4.966_523_162, 4.008_392_260, 7.021_643_555],
    );
    for bounds in [part.bounds(), part.solid_bounds(0)] {
        for k in 0..3 {
            assert!((bounds.min[k] - min[k]).abs() < 1e-6, "{bounds:?}");
            assert!((bounds.max[k] - max[k]).abs() < 1e-6, "{bounds:?}");
        }
    }
}

/// Issue #983: a profile that runs from its axis back to it closes to a point at both ends of v,
/// and a tip's face reaches either. Its outline stays open along the tip, and rounding, or the
/// file's few decimals, put the face on the other half of its surface: points inside the tip were
/// outside, and distances and boxes wrong with it. Its seam tells which half it is.
#[test]
fn a_turned_tip_lies_on_its_own_half_of_the_profile() {
    let read = |name: &str| {
        haecceity::read_step_file(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures")
                .join(name),
        )
        .unwrap()
    };
    let states = |part: &haecceity::Part, along: &[f64], axis: [f64; 3], from: [f64; 3]| {
        let solid = Classifier::new(part);
        let at = |h: f64| geom::add(from, geom::scale(axis, h));
        along
            .iter()
            .map(|&h| solid.classify(at(h)))
            .collect::<Vec<_>>()
    };
    // Its axis, and the point on it that heights are measured from; wrong in turn 5 before.
    let up = [
        0.22698799477974396,
        -0.8828897546528405,
        0.41107436231771743,
    ];
    let base = [-18.20206700764011, 1.9366511212403523, 19.584222685476277];
    let tip = read("turned_tip.step");
    for k in 0..12 {
        let (s, c) = (0.7 * f64::from(k)).sin_cos();
        let (t, d) = (1.3 * f64::from(k)).sin_cos();
        let turn = [[c, -s * d, s * t], [s, c * d, -c * t], [0.0, t, d]];
        let part = tip
            .transformed(&turn.map(|r| [r[0], r[1], r[2], 0.0]))
            .unwrap();
        let axis = turn.map(|r| geom::dot(r, up));
        let base = turn.map(|r| geom::dot(r, base));
        let at = |h: f64| geom::add(base, geom::scale(axis, h));
        assert_eq!(
            states(&part, &[2.5, 3.5, 3.9, 4.1], axis, base),
            [State::In, State::In, State::In, State::Out],
            "turn {k}"
        );
        // The tip is a ball of 1 mm about the point 3 mm up, to 1e-5 mm: distances to it, and its box.
        let across = geom::unit(geom::cross(axis, [axis[1], axis[2], axis[0]])).unwrap();
        let probe = FaceProbe::new(&part, 0);
        for lean in [0.2_f64, 0.7, 1.2] {
            let way = geom::add(
                geom::scale(axis, lean.cos()),
                geom::scale(across, lean.sin()),
            );
            let off = geom::add(at(3.0), geom::scale(way, 1.25));
            assert!(
                (probe.distance(off) - 0.25).abs() < 5e-5,
                "turn {k}, {lean}"
            );
        }
        let (bounds, top) = (part.face_bounds(0), at(3.999));
        let holds = |i: usize| (bounds.min[i]..=bounds.max[i]).contains(&top[i]);
        assert!((0..3).all(holds), "turn {k}");
    }
    // Each file's axis, and the point on it that heights are measured from.
    let axes = [
        (
            [
                -0.9042123245741424,
                -0.06194760051489002,
                -0.4225666419378996,
            ],
            [17.54150284366588, 11.791027912335771, -15.271887679849634],
        ),
        (
            [
                0.06425650365093041,
                -0.8166604258316063,
                -0.5735301653959429,
            ],
            [-5.010340770001598, -10.200018371840049, 0.21918070922350097],
        ),
    ];
    for (name, along, right) in [
        (
            "turned_tip_six_decimals.step",
            [2.5, 3.5, 3.9, 4.1],
            [State::In, State::In, State::In, State::Out],
        ),
        (
            "turned_lens_six_decimals.step",
            [1.9, 2.1, 3.9, 4.1],
            [State::Out, State::In, State::In, State::Out],
        ),
    ] {
        let part = read(name);
        let (axis, from) = axes[usize::from(name.contains("lens"))];
        assert_eq!(states(&part, &along, axis, from), right, "{name}");
    }
}

/// The same where the profile touches its axis in between as well: the face is one lobe of two, and a
/// point of the other isn't in it. And a lens with a hole drilled across its seam, whose skin was
/// taken for the two small discs the drill took out.
#[test]
fn a_seam_tells_which_part_of_a_turned_surface_a_face_is() {
    let read = |name: &str| {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        haecceity::read_step_file(&dir.join(name)).unwrap()
    };
    let lobe = read("turned_lobe_six_decimals.step");
    let solid = Classifier::new(&lobe);
    for (p, right) in [
        ([7.9354, 11.1919, 3.0465], State::In),
        ([7.7164, 12.3976, 3.4973], State::In),
        ([7.9630, 11.3235, 2.9261], State::In),
        ([7.9385, 12.0246, 3.6295], State::In),
        ([7.9649, 11.6155, 2.8492], State::In),
        ([7.4005, 11.4432, 3.1589], State::In),
        ([8.4126, 11.8321, 4.0285], State::Out),
        ([7.0103, 10.6024, 3.3907], State::Out),
        ([7.0868, 11.7946, 2.1563], State::Out),
        ([8.2556, 12.0019, 4.2705], State::Out),
    ] {
        assert_eq!(solid.classify(p), right, "{p:?}");
    }
    let lens = read("drilled_lens.step.gz");
    let drill = lens.faces.iter().find_map(|face| match face.surface {
        Surface::Cylinder { frame, radius } => Some((frame, radius)),
        _ => None,
    });
    let (drill, radius) = drill.expect("a drilled hole");
    let skin = (0..lens.faces.len())
        .find(|&f| matches!(lens.faces[f].surface, Surface::Freeform { .. }))
        .unwrap();
    // A ball of radius 1 to 0.001 mm; its poles are the ends of its seam.
    let ends = |e: usize| [lens.edges[e].start, lens.edges[e].end];
    let corners: Vec<_> = lens.face_edges(skin).into_iter().flat_map(ends).collect();
    let apart = |&(a, b): &(usize, usize)| geom::dist(corners[a], corners[b]);
    let pairs = (0..corners.len()).flat_map(|a| (0..a).map(move |b| (a, b)));
    let (a, b) = pairs.max_by(|p, q| apart(p).total_cmp(&apart(q))).unwrap();
    let centre = geom::scale(geom::add(corners[a], corners[b]), 0.5);
    let probe = FaceProbe::new(&lens, skin);
    let mut asked = 0;
    for k in 0..200 {
        let (z, turn) = (f64::from(k) / 100.0 - 0.995, 2.399_963 * f64::from(k));
        let across = (1.0 - z * z).sqrt();
        let way = [across * turn.cos(), across * turn.sin(), z];
        let [x, y, _] = drill.to_local(geom::add(centre, way));
        // Not over the hole, nor right beside it.
        if x.hypot(y) < 1.3 * radius {
            continue;
        }
        asked += 1;
        let off = probe.distance(geom::add(centre, geom::scale(way, 1.25)));
        assert!((off - 0.25).abs() < 3e-3, "{k}: {off}");
    }
    assert!(asked > 150, "{asked}");
}

/// A ball of 100 mm with a bore of 0.46 mm along its axis, six decimals. The ball was read as the
/// other part of its surface. Its rim round the axis is small and real: what is in the bore is
/// outside, and what is beside it inside.
#[test]
fn a_small_bore_on_the_axis_stays_open() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let ball = haecceity::read_step_file(&dir.join("bored_ball_six_decimals.step")).unwrap();
    let solid = Classifier::new(&ball);
    for (p, right) in [
        ([-15.3745, 135.9005, -48.2706], State::In),
        ([-35.8705, 89.645, -114.028], State::In),
        ([5.3435, 136.0318, -86.9031], State::In),
        ([5.0461, 135.8103, -87.4634], State::In),
        ([4.8458, 135.5599, -87.1303], State::Out),
        ([5.4201, 135.9067, -87.1935], State::Out),
        ([5.0734, 135.6869, -87.3513], State::Out),
    ] {
        assert_eq!(solid.classify(p), right, "{p:?}");
    }
}

/// A ball of 0.1 mm with a flat of 0.0043 mm at its pole, and ways from its centre over the rest. Its
/// outline's parameter range is a sliver at the other pole.
fn ball_with_a_tiny_flat() -> (haecceity::Part, [f64; 3], Vec<[f64; 3]>) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let ball = haecceity::read_step_file(&dir.join("ball_with_a_tiny_flat.step")).unwrap();
    let Surface::Freeform { surface, .. } = &ball.faces[0].surface else {
        panic!("a spline face");
    };
    // It is turned in its second parameter.
    let (u0, u1, v0, _) = surface.domain();
    let poles = [surface.value(u0, v0), surface.value(u1, v0)];
    let centre = geom::scale(geom::add(poles[0], poles[1]), 0.5);
    let axis = geom::unit(geom::sub(poles[1], poles[0])).unwrap();
    let across = geom::unit(geom::cross(axis, [axis[1], axis[2], axis[0]])).unwrap();
    let other = geom::cross(axis, across);
    let ways = (0..40).map(|k| {
        let (sin, cos) = f64::from(k % 8).sin_cos();
        let side = geom::add(geom::scale(across, cos), geom::scale(other, sin));
        let lean = [0.3_f64, 0.9, 1.6, 2.2, 2.9][k as usize / 8];
        geom::sub(geom::scale(side, lean.sin()), geom::scale(axis, lean.cos()))
    });
    let ways = ways.collect();
    (ball, centre, ways)
}

/// Distances started in that sliver, and came out as those to the pole.
#[test]
fn a_distance_starts_in_the_turned_faces_own_range() {
    let (ball, centre, ways) = ball_with_a_tiny_flat();
    let probe = FaceProbe::new(&ball, 0);
    for way in ways {
        let off = probe.distance(geom::add(centre, geom::scale(way, 0.06)));
        assert!((off - 0.01).abs() < 1e-5, "{way:?}: {off}");
    }
}

/// And the face's points all lay there.
#[test]
fn a_turned_faces_cloud_covers_its_own_range() {
    let (ball, centre, ways) = ball_with_a_tiny_flat();
    let cloud = ball.face_cloud(0, 1e-3);
    for way in ways {
        let on = geom::add(centre, geom::scale(way, 0.05));
        let near = cloud.iter().map(|&p| geom::dist(p, on));
        let near = near.fold(f64::INFINITY, f64::min);
        assert!(near < 0.02, "{way:?}: {near}");
    }
}

/// What a seam must not be believed for. A bulb of 1,200 mm with a slim tube behind it is near its axis
/// all along the tube, but comes to it nowhere there. And a face of two lobes with a rim in the lower one
/// has its axis inside at the top and needs no seam: the edge it uses twice only joins a window to the
/// rim, and its upper lobe has no edge at all. So it is with a slit that ends 0.01 mm short of the neck, and
/// with a window that has a piece of the neck's ring for an edge. In a file of three decimals the whole seam
/// lies off the surface, and is there all the same.
#[test]
fn a_slim_part_and_a_bridged_window_stay_whole() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for (name, inside) in [
        (
            "dropper_with_a_slim_tube.step",
            [
                [-1921.3307, 2589.5321, 1209.5613],
                [-1920.6227, 2588.4195, -1188.23],
                [-1918.5546, 2590.3106, -1328.1747],
            ],
        ),
        (
            "window_bridged_to_a_rim.step.gz",
            [
                [2.2194, 0.7318, -0.9922],
                [1.7303, 1.3812, -0.2831],
                [1.3422, 0.6355, -0.555],
            ],
        ),
        (
            "slit_short_of_a_neck.step.gz",
            [
                [1.4136, 2.6176, -3.0179],
                [1.9008, 2.9628, -2.5605],
                [0.9838, 3.0503, -2.5455],
            ],
        ),
        (
            "window_on_a_neck.step",
            [
                [0.3573, -2.6506, -2.5405],
                [0.1044, -2.2638, -2.0181],
                [0.3644, -2.1524, -2.2091],
            ],
        ),
        (
            "two_lobes_in_three_decimals.step",
            [
                [-0.662, 0.1178, -1.1027],
                [-0.1829, 0.0916, -0.561],
                [-0.3785, 0.2978, -0.604],
            ],
        ),
    ] {
        let part = haecceity::read_step_file(&dir.join(name)).unwrap();
        let solid = Classifier::new(&part);
        for p in inside {
            assert_eq!(solid.classify(p), State::In, "{name}: {p:?}");
        }
    }
}

/// A face of some of a profile's lobes holds those and no others, by points on the axis in the middle of a
/// lobe. The upper of two: its seam ends at a neck no wider than five decimals leave. The upper two of
/// four, with necks of 0.0001 mm: the seam's end is found a hair beyond the neck below, and must not count
/// as an edge there. And a whole shell of 0.05 mm with a seam wound round it: samples found in the wrong
/// place beside its neck are many enough to pass for the file's own noise, were that not held to what
/// counts as touching. One of 0.2 mm in three decimals, whose samples all lie further off the surface than
/// a fixed limit would allow. A bent horn whose seam is cut short at its neck: a section swept along a bend
/// is not turned round one axis. A slim needle whose seam stops at its waist: a waist in a part slim all
/// along is no place of the axis. A lobe with half its seam off the surface: a stretch with a piece of the
/// seam left out isn't told. And one whose left-out piece has both neighbours in the same stretch, which
/// isn't told either.
#[test]
fn a_face_holds_its_own_lobes_and_no_others() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let (within, off) = (State::In, State::Out);
    for (name, points) in [
        (
            "upper_lobe_of_two.step",
            vec![
                ([10.5661, 6.2499, 0.781], within),
                ([9.6159, 5.6626, -0.878], off),
            ],
        ),
        (
            "upper_two_of_four_lobes.step",
            vec![
                ([11.1612, -5.331, -20.3159], within),
                ([12.8592, -5.0331, -21.3298], within),
                ([7.7651, -5.9267, -18.2883], off),
                ([9.4631, -5.6288, -19.3021], off),
            ],
        ),
        (
            "seam_wound_round_a_tiny_shell.step.gz",
            vec![
                ([-0.00471, 0.22729, 0.12485], within),
                ([-0.01343, 0.20791, 0.12159], within),
                ([-0.18198, 0.16335, 0.12533], within),
                ([-0.1913, 0.21018, 0.10325], off),
                ([-0.0841, 0.14749, 0.20433], off),
            ],
        ),
        (
            "seam_wound_in_three_decimals.step.gz",
            vec![
                ([0.0607, 0.3726, -0.147], within),
                ([0.1693, 0.1286, -0.2242], within),
                ([0.0457, 0.5464, -0.273], within),
                ([0.1269, 0.2486, -0.2732], off),
                ([-0.0817, 0.2197, -0.5374], off),
            ],
        ),
        (
            "horn_of_two_lobes_cut_at_its_neck.step",
            vec![
                ([1.82422, -2.52424, 6.14943], within),
                ([1.32684, -2.33391, 6.02123], within),
                ([1.69792, -2.16329, 5.51691], within),
                ([1.13077, 0.58958, 2.33003], off),
            ],
        ),
        (
            "needle_with_a_waist_cut_there.step",
            vec![
                ([-4.10018, 1.53068, -2.66668], within),
                ([-5.30204, 1.97889, -3.44428], within),
                ([-6.50172, 2.42613, -4.22578], within),
                ([-0.10544, -0.00431, -0.08055], off),
            ],
        ),
        (
            "lobe_with_half_its_seam_off_the_surface.step",
            vec![
                ([0.80294, 1.88513, 2.52281], within),
                ([0.58809, 1.93890, 2.60589], within),
                ([0.84207, 1.60941, 2.49369], within),
            ],
        ),
        (
            "lobe_with_a_hidden_piece_of_seam.step",
            vec![([0.96413, 1.93588, 2.77385], within)],
        ),
    ] {
        let part = haecceity::read_step_file(&dir.join(name)).unwrap();
        let solid = Classifier::new(&part);
        for (p, state) in points {
            assert_eq!(solid.classify(p), state, "{name}: {p:?}");
        }
    }
}

/// A stretched ball, one face with its seam: its box took in little more than the seam. The right
/// sides are OpenCascade's, 7.9.
#[test]
fn a_whole_turned_face_is_boxed_whole() {
    let file = "../../tests/fixtures/brep-conformance/stretched_sphere.step.gz";
    let part = haecceity::read_step_file(Path::new(file)).unwrap();
    let bounds = part.bounds();
    for (i, right) in [2.2584, 1.6128, 4.0349].into_iter().enumerate() {
        let side = bounds.max[i] - bounds.min[i];
        assert!((side - right).abs() < 1e-4, "{side}, not {right}");
    }
}

/// A profile that turns back at a neck and ends in a lip just past it: started from the best place of its
/// seam's region alone, the search for the box's lowest x ended at the lip, 0.0095 mm short.
#[test]
fn a_box_starts_from_the_outlines_places_too() {
    let file = "tests/fixtures/lip_past_a_neck.step";
    let part = haecceity::read_step_file(Path::new(file)).unwrap();
    let bounds = part.face_bounds(0);
    for (i, (low, high)) in [
        (-4.637_555, -2.625_815),
        (0.437_537, 2.688_545),
        (0.230_372, 2.479_877),
    ]
    .into_iter()
    .enumerate()
    {
        assert!((bounds.min[i] - low).abs() < 1e-4, "{:?}", bounds.min);
        assert!((bounds.max[i] - high).abs() < 1e-4, "{:?}", bounds.max);
    }
}
