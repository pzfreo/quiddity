//! Synthetic overlap pairs. Only the spacing of the two cuts changes.
use crate::Part;
use crate::correspondence::{recognise, recognise_with_evidence};
use crate::datums::candidates;
use crate::kernel::{
    brep::{Edge, Face, Loop},
    geom::{self, Curve, Frame, Surface},
    step::read_step,
    sweep::extrude_face,
};
use serde_json::{Value, to_value};
use std::io::Read;

// Drill the 1 mm base of the five-flange sheet. At (1.2,1.599) the
// unit circles cross between mesh vertices, beyond the file uncertainty.
fn sheet_source(overlap: bool) -> String {
    let mut source = String::new();
    flate2::read::GzDecoder::new(
        &include_bytes!("../../tests/fixtures/sheet-metal/coaxial-flanges.step.gz")[..],
    )
    .read_to_string(&mut source)
    .unwrap();
    let bore = |n: u32, x: f64, y: f64| {
        let v = x + 1.;
        format!(
            "#{n}00=CYLINDRICAL_SURFACE('',#{n}01,1.);
#{n}01=AXIS2_PLACEMENT_3D('',#{n}02,#13,#14);
#{n}02=CARTESIAN_POINT('',({x:?},{y:?},0.));
#{n}03=CARTESIAN_POINT('',({v:?},{y:?},0.));
#{n}04=VERTEX_POINT('',#{n}03);
#{n}05=CIRCLE('',#{n}01,1.);
#{n}06=EDGE_CURVE('',#{n}04,#{n}04,#{n}05,.T.);
#{n}07=ORIENTED_EDGE('',*,*,#{n}06,.T.);
#{n}08=EDGE_LOOP('',(#{n}07));
#{n}09=FACE_BOUND('',#{n}08,.T.);
#{n}10=FACE_BOUND('',#{n}08,.F.);
#{n}11=AXIS2_PLACEMENT_3D('',#{n}12,#13,#14);
#{n}12=CARTESIAN_POINT('',({x:?},{y:?},1.));
#{n}13=CARTESIAN_POINT('',({v:?},{y:?},1.));
#{n}14=VERTEX_POINT('',#{n}13);
#{n}15=CIRCLE('',#{n}11,1.);
#{n}16=EDGE_CURVE('',#{n}14,#{n}14,#{n}15,.T.);
#{n}17=ORIENTED_EDGE('',*,*,#{n}16,.T.);
#{n}18=EDGE_LOOP('',(#{n}17));
#{n}19=FACE_BOUND('',#{n}18,.F.);
#{n}20=FACE_BOUND('',#{n}18,.T.);
#{n}21=ADVANCED_FACE('',(#{n}10,#{n}20),#{n}00,.F.);"
        )
    };
    let first = bore(30, 10., 10.);
    let second = bore(31, 11.2, if overlap { 11.599 } else { 13. });
    source
        .replace("(#290)", "(#290,#3009,#3109)")
        .replace("(#541)", "(#541,#3019,#3119)")
        .replace("#2378));", "#2378,#3021,#3121));")
        .replace("DATA;", &format!("DATA;\n{first}\n{second}"))
}

fn measurement(value: &Value, name: &str, overlap: bool, expected: f64) {
    let field = value.get(name).unwrap();
    if overlap {
        assert!(field.is_null(), "{name} = {field}");
    } else {
        assert!(
            (field.as_f64().unwrap() - expected).abs() < 1e-10,
            "{name} = {field}"
        );
    }
}

#[test]
fn sheet_flange_keeps_its_place_and_only_loses_its_own_area() {
    for overlap in [false, true] {
        let part = read_step(sheet_source(overlap).as_bytes()).unwrap();
        assert_eq!(part.face_has_hole_overlap(3), overlap);
        let result = recognise_with_evidence(&part);
        let reading = &result.recognition;
        let sheet = &reading.features.sheet_metal_bodies[0];
        assert_eq!(sheet.paired_area_fraction_is_measured(), !overlap);
        assert_eq!(sheet.flanges.len(), 5);
        assert_eq!(sheet.flanges[0].area_is_measured(), !overlap);
        assert!(sheet.flanges[1..].iter().all(|f| f.area_is_measured()));
        let doc = crate::recognition::document(reading, part.faces.len());
        let evidence = result.evidence.unwrap();
        let json = to_value(reading).unwrap();
        assert_eq!(json, to_value(recognise(&part)).unwrap());
        let family = "sheet_metal_bodies";
        for record in [
            &json[family][0],
            &to_value(
                &doc.records
                    .iter()
                    .find(|r| r.family == family)
                    .unwrap()
                    .parameters,
            )
            .unwrap(),
            &evidence
                .features
                .iter()
                .find(|r| r.family == family)
                .unwrap()
                .record,
        ] {
            measurement(record, "paired_area_fraction", overlap, 0.9388622520098144);
            let flange = &record["flanges"][0];
            assert_eq!(flange["reference_faces"], serde_json::json!([3]));
            measurement(flange, "area", overlap, 1600. - 2. * std::f64::consts::PI);
            measurement(&record["flanges"][2], "area", false, 160.);
        }
    }
}

#[test]
fn thin_wall_fraction_uses_the_whole_surface() {
    for overlap in [false, true] {
        let part = read_step(sheet_source(overlap).as_bytes())
            .unwrap()
            .into_recognition_part();
        let result = recognise_with_evidence(&part);
        let wall = &result.recognition.features.thin_wall_bodies[0];
        assert_eq!(wall.paired_area_fraction_is_measured(), !overlap);
        let evidence = result.evidence.unwrap();
        let record = evidence
            .features
            .iter()
            .find(|r| r.family == "thin_wall_bodies")
            .unwrap();
        for value in [&to_value(wall).unwrap(), &record.record] {
            measurement(value, "paired_area_fraction", overlap, 0.9388622520098144);
        }
    }
}

fn prism(outline: &[[f64; 2]], holes: &[f64], z: f64, height: f64) -> Part {
    let mut edges = Vec::new();
    let mut polygon = |points: &[[f64; 2]]| {
        let start = edges.len();
        Loop::new(
            (0..points.len())
                .map(|i| {
                    let j = (i + 1) % points.len();
                    let [a, b] = [i, j].map(|k| [points[k][0], points[k][1], 0.]);
                    edges.push(Edge::new(
                        Curve::Line {
                            origin: a,
                            dir: geom::unit(geom::sub(b, a)).unwrap(),
                        },
                        a,
                        b,
                        (start + i, start + j),
                        true,
                        vec![a, b],
                    ));
                    (start + i, true)
                })
                .collect(),
        )
    };
    let mut loops = vec![polygon(outline)];
    for &x in holes {
        loops.push(polygon(&[
            [x - 0.08, -0.08],
            [x - 0.08, 0.08],
            [x + 0.08, 0.08],
            [x + 0.08, -0.08],
        ]));
    }
    let frame = Frame::new([0.; 3], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]);
    let part = Part::new(
        vec![Face::new(Surface::Plane { frame }, loops)],
        edges,
        vec![],
    );
    extrude_face(&part, 0, [0., 0., z], [0., 0., height]).unwrap()
}

// Every surface is planar, so the circular trial has to use its fallback centre.
fn plate(spacing: f64, shift: f64) -> Part {
    prism(
        &[
            [-40., -50.],
            [40., -50.],
            [50., -40.],
            [50., 40.],
            [40., 50.],
            [-40., 50.],
            [-50., 40.],
            [-50., -40.],
        ],
        &[shift - spacing / 2., shift + spacing / 2.],
        0.,
        2.,
    )
}

#[test]
fn datum_candidates_keep_rank_in_either_view() {
    for (spacing, overlap) in [(0.2, false), (0.12, true)] {
        // Two disjoint coplanar patches, and a slightly smaller competing plane.
        let base = plate(spacing, 0.);
        let mut faces = base.faces[..2].to_vec();
        faces[1].loops.truncate(1);
        let mut patch = prism(&[[60., 0.], [65., 0.], [65., 4.], [60., 4.]], &[], 0., 2.);
        for e in &mut patch.edges {
            e.vertices.0 += base.edges.len();
            e.vertices.1 += base.edges.len();
        }
        for (e, _) in &mut patch.faces[0].loops[0].edges {
            *e += base.edges.len();
        }
        faces.push(patch.faces.remove(0));
        for f in &mut faces {
            f.solid = None;
        }
        let part = Part::new(
            faces,
            base.edges.into_iter().chain(patch.edges).collect(),
            vec![],
        );
        let reading = recognise(&part);
        for view in [&part, part.recognition_part()] {
            let datums = candidates(view, &reading);
            assert_eq!(datums.planes[1].faces, [1]);
            assert!(datums.planes[1].area_is_measured());
            let g = &datums.planes[0];
            assert_eq!(g.faces, [0, 2]);
            assert_eq!(g.area_is_measured(), !overlap);
            let json = to_value(g).unwrap();
            let large = 9800. - 2. * 0.16_f64.powi(2);
            measurement(&json, "area", overlap, large + 20.);
            let entries = json["face_areas"].as_array().unwrap();
            assert_eq!(entries.len(), 2);
            if overlap {
                assert!(entries[0].is_null());
            } else {
                assert!((entries[0].as_f64().unwrap() - large).abs() < 1e-10);
            }
            assert!((entries[1].as_f64().unwrap() - 20.).abs() < 1e-10);
        }
    }
}

// Give the base a raised pad. The plate finder needs the base to occupy
// less than half the body's height.
fn with_pad(mut base: Part) -> Part {
    let mut pad = prism(&[[25., -5.], [35., -5.], [35., 5.], [25., 5.]], &[], 2., 5.);
    for e in &mut pad.edges {
        e.vertices.0 += base.edges.len();
        e.vertices.1 += base.edges.len();
    }
    for f in &mut pad.faces {
        for (edge, _) in &mut f.loops[0].edges {
            *edge += base.edges.len();
        }
    }
    base.faces[1]
        .loops
        .push(pad.faces.remove(0).loops.remove(0));
    base.edges.extend(pad.edges);
    base.faces.extend(pad.faces);
    base.solids[0].faces = (0..base.faces.len()).collect();
    Part::new(base.faces, base.edges, base.solids)
}

#[test]
fn plate_reference_position_survives_overlap() {
    for (spacing, overlap) in [(0.2, false), (0.12, true)] {
        let part = with_pad(plate(spacing, 0.));
        assert_eq!(part.face_has_hole_overlap(0), overlap);
        let json = to_value(recognise(&part)).unwrap();
        let area = 9800. - 2. * 0.16_f64.powi(2);
        measurement(
            &json["plates"][0],
            "u",
            false,
            -30. * 100. / (2. * area - 100.),
        );
        measurement(&json["plates"][0], "v", false, 0.);
    }
}

#[test]
fn circular_pattern_checks_the_fallback_position() {
    for (spacing, overlap) in [(0.2, false), (0.12, true)] {
        let part = plate(spacing, 0.);
        assert_eq!(part.face_has_hole_overlap(0), overlap);
        let json = to_value(recognise(&part)).unwrap();
        let pattern = &json["circular_face_patterns"][0];
        assert_eq!(pattern["count"], 4);
        let origin = &pattern["axis_origin"];
        for (i, x) in [0., 0., 1.].into_iter().enumerate() {
            assert!((origin[i].as_f64().unwrap() - x).abs() < 1e-8);
        }
    }
    let off_axis = plate(0.12, 30.);
    assert!(off_axis.face_has_hole_overlap(0));
    // Moving the holes biases the trial away from the octagon's true axis.
    // The trial still has to pass the rotational fit before publication.
    let gauge = off_axis.recognition_part();
    let first_moment: f64 = (0..gauge.faces.len())
        .map(|i| gauge.face_mass(i).unwrap()[0] * gauge.face_centre(i).unwrap()[0])
        .sum();
    assert!(first_moment.abs() > 1.);
    let json = to_value(recognise(&off_axis)).unwrap();
    assert!(
        json["circular_face_patterns"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}
