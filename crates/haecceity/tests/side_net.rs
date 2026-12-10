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

/// Loop reading: a torus loop written backwards (as OpenCascade writes seamed torus bands:
/// it uses its rim edges the same way as the disks do) is read reversed through the shell,
/// so the face it bounds is the same and still answers.
#[test]
fn a_loop_written_backwards_is_read_through_the_shell() {
    for theta in [0.4 * PI, PI / 2.0] {
        let (part, _) = edited(theta, |part, torus| {
            let lp = &mut part.faces[torus].loops[0].edges;
            lp.reverse();
            for (_, forward) in lp.iter_mut() {
                *forward = !*forward;
            }
        });
        assert_answers(&format!("θ = {theta}"), &part, exact(theta));
    }
}

/// Sign test: a closed face whose sense alone is flipped is integrated over the region its
/// loops give, against the side its sense gives: the complement is a valid region on a torus,
/// so the face is refused rather than answered either way.
#[test]
fn a_closed_face_against_its_loops_is_refused() {
    for theta in [0.4 * PI, PI / 2.0] {
        let (part, _) = wedge(theta);
        assert_answers(&format!("θ = {theta} as written"), &part, exact(theta));
        let (part, torus) = edited(theta, |part, torus| {
            part.faces[torus].reversed = !part.faces[torus].reversed;
        });
        assert_refused(&format!("θ = {theta}"), &part, torus, "complement");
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

/// Shell polarity: a shell whose every sense is flipped still answers (its negative volume),
/// as its open faces show how the file writes its senses. A closed face that agrees with its
/// loops in such a shell is the odd one out and is refused.
#[test]
fn an_inverted_shell_answers_and_holds_its_closed_faces_to_it() {
    let theta = PI / 2.0;
    let (volume, area) = exact(theta);
    let (part, _) = edited(theta, |part, _| {
        for face in &mut part.faces {
            face.reversed = !face.reversed;
        }
    });
    assert_answers("all senses flipped", &part, (-volume, area));
    let (part, torus) = edited(theta, |part, torus| {
        for (f, face) in part.faces.iter_mut().enumerate() {
            face.reversed ^= f != torus;
        }
    });
    assert_refused("the disks' senses flipped", &part, torus, "complement");
}
