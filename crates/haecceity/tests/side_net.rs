//! The side net (#591): a face whose integrated region is not the one its file describes is
//! refused, with every integral over it. Built in code: a ring-torus wedge, revolved by θ about
//! z, closed by two disks. Its volume is θRπr² and its area θR·2πr + 2πr².
use haecceity::Part;
use std::f64::consts::PI;

const MAJOR: f64 = 3.0;
const MINOR: f64 = 1.0;

fn wedge_text(theta: f64) -> String {
    let (s, c) = theta.sin_cos();
    let p = |v: [f64; 3]| format!("({:?},{:?},{:?})", v[0], v[1], v[2]);
    let (big, small) = (MAJOR, MINOR);
    format!(
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\nFILE_NAME('','',(''),(''),'','','');\n\
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
#1=APPLICATION_CONTEXT('');\n#2=PRODUCT_CONTEXT('',#1,'mechanical');\n#3=PRODUCT('p','p','',(#2));\n\
#4=PRODUCT_DEFINITION_FORMATION('','',#3);\n#5=PRODUCT_DEFINITION_CONTEXT('part definition',#1,'design');\n\
#6=PRODUCT_DEFINITION('design','',#4,#5);\n#7=PRODUCT_DEFINITION_SHAPE('','',#6);\n\
#8=(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.));\n#9=(NAMED_UNIT(*) PLANE_ANGLE_UNIT() SI_UNIT($,.RADIAN.));\n\
#10=(NAMED_UNIT(*) SI_UNIT($,.STERADIAN.) SOLID_ANGLE_UNIT());\n\
#11=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-7),#8,'distance_accuracy_value','');\n\
#12=(GEOMETRIC_REPRESENTATION_CONTEXT(3) GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#11)) GLOBAL_UNIT_ASSIGNED_CONTEXT((#8,#9,#10)) REPRESENTATION_CONTEXT('','3D'));\n\
#19=CARTESIAN_POINT('',{v0});\n#20=CARTESIAN_POINT('',(0.,0.,0.));\n#21=VERTEX_POINT('',#19);\n\
#22=DIRECTION('',(0.,0.,1.));\n#23=DIRECTION('',(1.,0.,0.));\n\
#24=AXIS2_PLACEMENT_3D('',#20,#22,#23);\n#25=TOROIDAL_SURFACE('',#24,{big:?},{small:?});\n\
#30=DIRECTION('',(0.,-1.,0.));\n#31=AXIS2_PLACEMENT_3D('',#20,#30,#23);\n#32=PLANE('',#31);\n\
#33=CARTESIAN_POINT('',({big:?},0.,0.));\n\
#35=AXIS2_PLACEMENT_3D('',#33,#30,#23);\n#36=CIRCLE('',#35,{small:?});\n#37=EDGE_CURVE('',#21,#21,#36,.T.);\n\
#38=CARTESIAN_POINT('',{v1});\n#39=VERTEX_POINT('',#38);\n\
#40=DIRECTION('',{ne});\n#41=DIRECTION('',{er});\n#42=AXIS2_PLACEMENT_3D('',#20,#40,#41);\n#43=PLANE('',#42);\n\
#44=CARTESIAN_POINT('',{centre});\n\
#46=AXIS2_PLACEMENT_3D('',#44,#40,#41);\n#47=CIRCLE('',#46,{small:?});\n#48=EDGE_CURVE('',#39,#39,#47,.T.);\n\
#50=ORIENTED_EDGE('',*,*,#37,.T.);\n#51=EDGE_LOOP('',(#50));\n#52=FACE_OUTER_BOUND('',#51,.T.);\n\
#53=ADVANCED_FACE('start',(#52),#32,.T.);\n\
#54=ORIENTED_EDGE('',*,*,#48,.T.);\n#55=EDGE_LOOP('',(#54));\n#56=FACE_OUTER_BOUND('',#55,.T.);\n\
#57=ADVANCED_FACE('end',(#56),#43,.T.);\n\
#58=ORIENTED_EDGE('',*,*,#37,.F.);\n#59=ORIENTED_EDGE('',*,*,#48,.F.);\n#60=EDGE_LOOP('',(#58,#59));\n\
#61=FACE_OUTER_BOUND('',#60,.T.);\n#62=ADVANCED_FACE('torus',(#61),#25,.T.);\n\
#63=CLOSED_SHELL('',(#53,#57,#62));\n#64=MANIFOLD_SOLID_BREP('',#63);\n\
#65=ADVANCED_BREP_SHAPE_REPRESENTATION('',(#24,#64),#12);\n#66=SHAPE_DEFINITION_REPRESENTATION(#7,#65);\n\
ENDSEC;\nEND-ISO-10303-21;\n",
        ne = p([-s, c, 0.0]),
        er = p([c, s, 0.0]),
        centre = p([big * c, big * s, 0.0]),
        v0 = p([big + small, 0.0, 0.0]),
        v1 = p([(big + small) * c, (big + small) * s, 0.0]),
    )
}

/// The wedge's (volume, area).
fn exact(theta: f64) -> (f64, f64) {
    let disk = PI * MINOR * MINOR;
    (
        theta * MAJOR * disk,
        theta * MAJOR * 2.0 * PI * MINOR + 2.0 * disk,
    )
}

/// The wedge as read, and the index of its torus face.
fn wedge(theta: f64) -> (Part, usize) {
    let part = haecceity::read_step(wedge_text(theta).as_bytes()).unwrap();
    assert!(part.input_repairs().is_empty());
    let torus = part
        .faces
        .iter()
        .position(|f| matches!(f.surface, haecceity::geom::Surface::Torus { .. }))
        .unwrap();
    (part, torus)
}

/// The same topology and geometry, built afresh after `edit` (no import repair).
fn edited(theta: f64, edit: impl FnOnce(&mut Part, usize)) -> (Part, usize) {
    let (mut part, torus) = wedge(theta);
    edit(&mut part, torus);
    (Part::new(part.faces, part.edges, part.solids), torus)
}

fn close(context: &str, got: f64, want: f64) {
    assert!(
        (got - want).abs() <= 1e-9 * want.abs().max(1.0),
        "{context}: {got} vs {want}"
    );
}

fn assert_answers(context: &str, part: &Part, (volume, area): (f64, f64)) {
    for face in 0..part.faces.len() {
        assert_eq!(part.net_refusal(face), None, "{context}: face {face}");
    }
    let (v, a) = part.solid_mass(0).expect(context);
    close(&format!("{context}: volume"), v, volume);
    close(&format!("{context}: area"), a, area);
    assert!(part.volume_centroid().is_some(), "{context}: centroid");
    assert!(part.solid_inertia(0).is_some(), "{context}: inertia");
}

/// The face is refused, and so is every integral over it.
fn assert_refused(context: &str, part: &Part, face: usize, why: &str) {
    assert_eq!(part.net_refusal(face), Some(why), "{context}");
    assert_eq!(part.face_mass(face), None, "{context}: face mass");
    assert_eq!(part.face_moments(face), None, "{context}: face moments");
    assert_eq!(part.solid_mass(0), None, "{context}: solid mass");
    assert_eq!(part.volume_centroid(), None, "{context}: centroid");
    assert!(part.solid_inertia(0).is_none(), "{context}: inertia");
}

/// Sign test: a closed face, not anchored by a seam, must be integrated over the side its own
/// sense and loops give, and that side must be the shell's. A torus whose sense alone is
/// flipped, or whose loop alone is written backwards (its rim edges used as the disks use
/// them), contradicts the shell: the complement is a valid region on a torus, so the face is
/// refused rather than answered either way.
#[test]
fn a_closed_face_against_its_loops_is_refused() {
    for theta in [0.4 * PI, PI / 2.0] {
        let (part, _) = wedge(theta);
        assert_answers(&format!("θ = {theta} as written"), &part, exact(theta));
        let (part, torus) = edited(theta, |part, torus| {
            part.faces[torus].reversed = !part.faces[torus].reversed;
        });
        assert_refused(&format!("θ = {theta}"), &part, torus, "complement");
        let (part, torus) = edited(theta, |part, torus| {
            let lp = &mut part.faces[torus].loops[0].edges;
            lp.reverse();
            for (_, forward) in lp.iter_mut() {
                *forward = !*forward;
            }
        });
        assert_refused(
            &format!("θ = {theta}, loop backwards"),
            &part,
            torus,
            "complement",
        );
    }
    // From a half turn up, the torus face of this file (its seam on the start disk) is
    // integrated over the other part of the ring: 6.43 for the 270° wedge's 44.41. The face
    // takes the side its loops do not give, and is refused.
    for theta in [PI, 1.5 * PI] {
        let (part, torus) = wedge(theta);
        assert_refused(
            &format!("θ = {theta} as written"),
            &part,
            torus,
            "complement",
        );
    }
}

/// Shell polarity: where the open faces oppose their loops, turning a closed face's sense alone
/// turns its region to the complement, so no reading of the file makes the shell whole. With
/// the disks' senses flipped, or every sense, the torus face is refused, whichever side its
/// integration took (the 90° wedge's own side, the 270° wedge's complement).
#[test]
fn a_closed_face_in_an_inverted_shell_is_refused() {
    for theta in [PI / 2.0, 1.5 * PI] {
        for all in [false, true] {
            let (part, torus) = edited(theta, |part, torus| {
                for (f, face) in part.faces.iter_mut().enumerate() {
                    face.reversed ^= all || f != torus;
                }
            });
            let context = format!("θ = {theta}, every sense flipped: {all}");
            assert_refused(&context, &part, torus, "complement");
        }
    }
}

fn fixture(name: &str) -> Part {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/side_net")
        .join(name);
    haecceity::read_step_file(&path).unwrap()
}

/// Seam anchors: a seamed torus band's region is fixed by its seam, so its loop reading is
/// its own, not outvoted by the shell's parity. Bands written backwards keep the sphere caps
/// they meet read as written: three bands against two caps in a void, two against two alone.
#[test]
fn seamed_faces_fix_their_loop_readings() {
    let bead = 207.914_783_918_743_1;
    for (name, volume) in [
        ("vd_b3_back.step", 1000.0 - bead),
        ("bead_backAB.step", bead),
    ] {
        let part = fixture(name);
        for face in 0..part.faces.len() {
            assert_eq!(part.net_refusal(face), None, "{name}: face {face}");
        }
        let (v, _) = part.solid_mass(0).expect(name);
        assert!(
            (v - volume).abs() <= 1e-6 * volume,
            "{name}: {v} vs {volume}"
        );
    }
}

/// A declared void never adds volume (#607). `void_b3_back.step` is `vd_b3_back.step` with the
/// void's faces already reversed under the same `ORIENTED_CLOSED_SHELL .F.` (ISO 10303-59
/// `wrongly_oriented_void`): read naively, box plus bead. Its faces proved inward, the void is
/// read as if the sense were `.T.`, a recorded repair giving the standard file's B-rep exactly.
#[test]
fn a_wrongly_oriented_void_is_reversed() {
    let standard = fixture("vd_b3_back.step");
    let inward = fixture("void_b3_back.step");
    assert!(standard.input_repairs().is_empty());
    assert_eq!(
        inward.input_repairs(),
        ["solid 0: wrongly oriented void shell reversed"]
    );
    assert!(inward.same_brep(&standard));
    let volume = 1000.0 - 207.914_783_918_743_1;
    for part in [&standard, &inward] {
        let (v, _) = part.solid_mass(0).unwrap();
        assert!((v - volume).abs() <= 1e-6 * volume, "{v} vs {volume}");
    }
}

/// A volume that cannot be honoured is refused everywhere (#607). `inv_c.step`: the box's outer
/// shell faces
/// inward, with one void facing inward and one outward; no repair applies (the void repair
/// needs an outward outer shell) and the signed volume stays negative. `m3_135.step`: a cube
/// void with three of its six faces flipped, each with its wires, whose signed volume is about
/// zero, so it would subtract nothing.
#[test]
fn an_unrepaired_void_or_negative_volume_is_refused() {
    for name in ["inv_c.step", "m3_135.step"] {
        let part = fixture(name);
        assert!(part.input_repairs().is_empty(), "{name}");
        assert!(part.solid_volume_refused(0), "{name}");
        assert_eq!(part.solid_mass(0), None, "{name}");
        assert!(part.solid_inertia(0).is_none(), "{name}");
        assert_eq!(part.volume_centroid(), None, "{name}");
    }
}

/// A solid read from a file that still measures negative after the import's repairs is refused
/// (#610), with or without voids: `thin_plate_F.step`, a plate 1e-6 mm thick turned inside out,
/// too thin for the import to prove its material side (signed −1e-4). What it can prove it
/// repairs. `ho_TOR_T_F.step` is a spindle-torus half whose sense alone is flipped (signed
/// −34.481; as written it is 42.643): proved since rays no longer count hits on the torus's
/// inner sheet (#915). `bs1_flip.step`, a B-spline
/// cap whose sense alone is flipped, bounds the other side of its circle, the cap below z = 1,
/// facing inward; since #609 places a single-loop B-spline cap's domain on that side, the
/// import proves it inverted and repairs it, as it does `bs-1_flip.step`, the same flip of the
/// larger cap, which bounds the small cap below z = −1. Each answers the cap it bounds.
/// A copy whose senses and wires are turned after import keeps its signed volume.
#[test]
fn a_negative_solid_as_read_is_repaired_or_refused() {
    let part = fixture("thin_plate_F.step");
    assert!(part.input_repairs().is_empty());
    assert!(part.solid_volume_refused(0));
    assert_eq!(part.solid_mass(0), None);
    assert!(part.solid_inertia(0).is_none());
    assert_eq!(part.volume_centroid(), None);
    let half = 42.643_139_347_679_615;
    let part = fixture("ho_TOR_T_F.step");
    assert_eq!(
        part.input_repairs(),
        ["solid 0: mixed face senses repaired (1 faces)"]
    );
    assert!((part.solid_mass(0).unwrap().0 - half).abs() < 1e-9 * half);
    let part = fixture("bs1_flip.step");
    assert_eq!(
        part.input_repairs(),
        ["solid 0: inverted closed shell repaired"]
    );
    let large = PI * 3.0 * 3.0 * (3.0 * 2.0 - 3.0) / 3.0;
    assert!((part.solid_mass(0).unwrap().0 - large).abs() < 1e-9 * large);
    let part = fixture("bs-1_flip.step");
    assert_eq!(
        part.input_repairs(),
        ["solid 0: inverted closed shell repaired"]
    );
    let cap = PI * 1.0 * 1.0 * (3.0 * 2.0 - 1.0) / 3.0;
    assert!((part.solid_mass(0).unwrap().0 - cap).abs() < 1e-9 * cap);
    let mut flipped = part.transformed(&haecceity::step::IDENTITY).unwrap();
    for face in &mut flipped.faces {
        face.reversed = !face.reversed;
        for lp in &mut face.loops {
            lp.edges.reverse();
            for (_, forward) in &mut lp.edges {
                *forward = !*forward;
            }
        }
    }
    assert!((flipped.solid_mass(0).unwrap().0 + cap).abs() < 1e-9 * cap);
    // A seam-fixed spindle-torus face whose sense alone is flipped: the anchor checks its sense
    // against the shell, also where the volume stays positive (`cyl_apple_F`).
    assert_eq!(fixture("cyl_apple_F.step").solid_mass(0), None);
    let whole = 90.0 * PI + half;
    assert!((fixture("cyl_apple_T.step").solid_mass(0).unwrap().0 - whole).abs() < 1e-9 * whole);
}

/// A void must lie inside its solid (#609), checked by ray parity against the outer shell.
/// Refused: `cross_ok.step`, a 40 mm box whose correctly oriented 35 × 10 × 10 void crosses the
/// wall at x = 20 by 5 mm (read naively 60500), and `cross_ok_rz30.step`, the same turned 30°
/// about z; `ball_cross.step`, a ball void (r = 8, one seam face) crossing the wall at y = 20
/// between its edges; `spline_cap_cross.step`, a B-spline sphere cap void (r = 19.9, bounded by
/// one circle) crossing two walls; `ball18_cross_y.step`, a ball void (r = 18) crossing the wall
/// at y = 20 by 1.5 mm between the face's grid points, found at its extreme along y. Kept:
/// `near_wall_void.step`, a void 1e-6 mm short of the wall; `hemi_wall_rx45.step`, a hemisphere
/// void (r = 5) 1e-3 mm from the wall, turned 45° about x; `ball18_wall_rx45.step`, that r = 18
/// ball 1e-3 mm short of the wall, turned 45° about x; `sphere_zone_void.step`, a cylinder capped
/// by a sphere zone bounded by two circles, with a ball void (r = 0.5) inside the zone.
/// `ball_wrong.step` (#607), whose
/// seam-bounded void faces into the material, is now proved inward and reversed, as its face's
/// domain is now the whole sphere.
#[test]
fn a_void_crossing_its_outer_shell_is_refused() {
    for name in [
        "cross_ok.step",
        "cross_ok_rz30.step",
        "ball_cross.step",
        "spline_cap_cross.step",
        "ball18_cross_y.step",
    ] {
        let part = fixture(name);
        assert!(part.solid_volume_refused(0), "{name}");
        assert_eq!(part.solid_mass(0), None, "{name}");
        assert!(part.solid_inertia(0).is_none(), "{name}");
        assert_eq!(part.volume_centroid(), None, "{name}");
    }
    let hemisphere = 64000.0 - 2.0 / 3.0 * std::f64::consts::PI * 125.0;
    let ball = 64000.0 - 4.0 / 3.0 * std::f64::consts::PI * 343.0;
    let ball18 = 64000.0 - 4.0 / 3.0 * std::f64::consts::PI * 5832.0;
    for (name, volume) in [
        ("near_wall_void.step", 64000.0 - 12000.0 + 400e-6),
        ("hemi_wall_rx45.step", hemisphere),
        ("ball_wrong.step", ball),
        ("ball18_wall_rx45.step", ball18),
        ("sphere_zone_void.step", 321.096_949_135_656_8),
    ] {
        let (v, _) = fixture(name).solid_mass(0).unwrap();
        assert!(
            (v - volume).abs() <= 1e-9 * volume,
            "{name}: {v} vs {volume}"
        );
    }
}

/// A sphere or spindle-torus face whose sense alone is flipped, in a solid whose volume stays
/// positive (#619): a seamed hemisphere cap (read naively as the lower hemisphere, without its
/// seam), and a sphere zone or spindle-torus band between two circles (read naively as the two
/// caps outside it). Each is refused; the same solids as written keep their volumes.
#[test]
fn a_face_against_its_own_edges_is_refused() {
    for name in [
        "cyl_sph_seam_F.step",
        "cylsphband_1.5_two_F.step",
        "cylsphband_1.5_seam_F.step",
        "cyltorband_1.5_two_F.step",
        "cring_-0.5_0.6_two_F.step",
        "p_cyl_0.01_F.step",
    ] {
        let part = fixture(name);
        assert_eq!(part.solid_mass(0), None, "{name}");
        assert_eq!(part.volume_centroid(), None, "{name}");
    }
    for (name, volume) in [
        ("cyl_sph_seam_T.step", 108.0 * PI),
        ("cylsphband_1.5_two_T.step", 102.375 * PI),
        // π∫₀^1.5 (1 + √(4 − z²))² dz above the cylinder.
        (
            "cyltorband_1.5_two_T.step",
            90.0 * PI + PI * (1.5 + 6.0 - 1.125 + 1.5 * 1.75_f64.sqrt() + 4.0 * 0.75_f64.asin()),
        ),
        // A ring torus (R = 2, r = 1) band -0.5 <= z <= 0.6 on a cylinder of its lower rim's
        // radius and height 10 (#626): pi * integral of (2 + sqrt(1 - z^2))^2 dz.
        ("cring_-0.5_0.6_two_T.step", {
            let primitive = |z: f64| {
                5.0 * z - z.powi(3) / 3.0 + 2.0 * z * (1.0 - z * z).sqrt() + 2.0 * z.asin()
            };
            let rim = 2.0 + 0.75_f64.sqrt();
            PI * rim * rim * 10.0 + PI * (primitive(0.6) - primitive(-0.5))
        }),
    ] {
        let v = fixture(name).solid_mass(0).unwrap().0;
        assert!((v - volume).abs() < 1e-9 * volume, "{name}: {v}");
    }
}

/// Give each rim of the #619 sphere band a return trip to the north pole (#786).
/// The two meridians coincide above z = 1.5, outside the band.
fn band_with_pole_seams(step: &str) -> Part {
    let step = step
        .replace(
            "#35=EDGE_LOOP('',(#34));",
            "#100=CARTESIAN_POINT('',(0.,0.,3.));
#101=VERTEX_POINT('',#100);
#102=VERTEX_POINT('',#100);
#103=DIRECTION('',(0.,-1.,0.));
#104=AXIS2_PLACEMENT_3D('',#15,#103,#17);
#105=CIRCLE('',#104,3.);
#106=EDGE_CURVE('',#14,#101,#105,.T.);
#107=EDGE_CURVE('',#27,#102,#105,.T.);
#108=ORIENTED_EDGE('',*,*,#106,.T.);
#109=ORIENTED_EDGE('',*,*,#106,.F.);
#110=ORIENTED_EDGE('',*,*,#107,.T.);
#111=ORIENTED_EDGE('',*,*,#107,.F.);
#35=EDGE_LOOP('',(#34,#108,#109));",
        )
        .replace(
            "#37=EDGE_LOOP('',(#36));",
            "#37=EDGE_LOOP('',(#111,#36,#110));",
        );
    let part = haecceity::read_step(step.as_bytes()).unwrap();
    let band = part
        .faces
        .iter()
        .find(|f| matches!(f.surface, haecceity::geom::Surface::Sphere { .. }))
        .unwrap();
    assert_eq!(band.loops.len(), 2);
    assert!(band.loops.iter().all(|lp| lp.edges.len() == 3));
    part
}

#[test]
fn sphere_band_with_overlapping_pole_seams() {
    let step = include_str!("fixtures/side_net/cylsphband_1.5_two_T.step");
    // Area in units of π: cylinder 60, base 9, sphere zone 9, top 6.75.
    let exact = (102.375 * PI, 84.75 * PI);
    assert_answers("band with pole seams", &band_with_pole_seams(step), exact);
    // A rim can miss the sphere by more than the closed-form cap cutoff (128 ε R)
    // while still well within file uncertainty. Perturb only the lower rim.
    let rounded = step.replace("CIRCLE('',#18,3.0)", "CIRCLE('',#18,3.0000000000003)");
    assert_ne!(step, rounded);
    assert_answers("rounded lower rim", &band_with_pole_seams(&rounded), exact);
}

#[test]
fn flipped_sphere_band_with_overlapping_pole_seams_is_refused() {
    let step = include_str!("fixtures/side_net/cylsphband_1.5_two_F.step");
    // A rounded sphere radius puts both rims outside the closed-form cap cutoff.
    let rounded = step.replace(
        "SPHERICAL_SURFACE('',#24,3.0)",
        "SPHERICAL_SURFACE('',#24,3.0000000000003)",
    );
    assert_ne!(step, rounded);
    for input in [step, &rounded] {
        let flipped = band_with_pole_seams(input);
        assert!(flipped.shell_mass(&flipped.solids[0].faces).unwrap().0 > 0.0);
        assert!(flipped.solid_volume_refused(0));
        assert_eq!(flipped.solid_mass(0), None);
        assert_eq!(flipped.volume_centroid(), None);
    }
}

/// Mixed senses: open faces sharing edges with opposite sides contradict each other. A box
/// with one face's sense flipped (volume 4 for 6, read naively) refuses the odd face.
#[test]
fn an_open_face_against_its_shell_is_refused() {
    let part = fixture("box_flip1.step");
    let odd: Vec<_> = (0..part.faces.len())
        .filter(|&f| part.net_refusal(f).is_some())
        .collect();
    assert_eq!(odd.len(), 1);
    assert_eq!(part.net_refusal(odd[0]), Some("sense"));
    assert_eq!(part.solid_mass(0), None);
}
