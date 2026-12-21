//! End-to-end oracle for the checks and repairs above step-io's wire contract.
#![cfg(feature = "manifest")]

#[path = "manifest_wire/sweep.rs"]
mod sweep;

use haecceity::{
    express::TARGET,
    p21::{self, Attribute, Complex, Document, RawEntity},
    step::{
        StepFile,
        manifest::{Manifest, ScanOptions, scan},
    },
};
use std::{collections::HashSet, io::Cursor};

const BASE: &str = include_str!("../../../tests/fixtures/prismatic_translated.step");
const CLOSED: &str = include_str!("../../../tests/fixtures/broken/unresolved_closed_curve.step");
const HYPERBOLA: &str = "HYPERBOLA('',#81,10.,5.)";

#[test]
fn unresolved_closed_curve() {
    let reason = same_refusal(CLOSED.as_bytes());
    assert!(reason.contains("a closed edge's curve (Hyperbola) does not resolve"));
}

#[test]
fn closed_circle_resolution() {
    let circle = CLOSED.replace(HYPERBOLA, "CIRCLE('',#81,10.)");
    for radius in ["10.", "5."] {
        let source = circle.replace("#81,10.)", &format!("#81,{radius})"));
        assert_eq!(
            compare(&source).unwrap().unwrap().products[0].faces,
            [17, 105, 109]
        );
    }
    let zero = circle.replace(
        "#83 = DIRECTION('',(0.,0.,1.))",
        "#83 = DIRECTION('',(0.,0.,0.))",
    );
    assert!(compare(&zero).unwrap().is_none());
    // An unused edge can share the product's vertices and frame.
    let unused = circle.replace(
        "#109 =",
        "#999 = HYPERBOLA('',#81,10.,5.);\n#998 = EDGE_CURVE('',#56,#56,#999,.T.);\n#109 =",
    );
    assert!(compare(&unused).unwrap().is_some());
}

#[test]
fn closed_edge_contract() {
    let mut failures = Vec::new();
    for curve in [
        HYPERBOLA,
        "PARABOLA('',#81,5.)",
        "LINE('',#57,#61)",
        "CIRCLE('',#81,10.)",
        "CIRCLE('',#81,5.)",
        "CIRCLE('',#50,10.)",
        "ELLIPSE('',#81,10.,5.)",
        "ELLIPSE('',#81,6.,5.)",
        "POLYLINE('',(#57,#82,#57))",
        "POLYLINE('',(#57))",
        "B_SPLINE_CURVE('',1,(#57,#82),.UNSPECIFIED.,.F.,.F.)",
        "B_SPLINE_CURVE_WITH_KNOTS('',1,(#57,#82),.UNSPECIFIED.,.F.,.F.,(2,2),(0.,1.),.UNSPECIFIED.)",
        "B_SPLINE_CURVE_WITH_KNOTS('',1,(#57,#82),.UNSPECIFIED.,.F.,.F.,(2,1),(0.,1.),.UNSPECIFIED.)",
        "B_SPLINE_CURVE_WITH_KNOTS('',1,(#57,#82),.UNSPECIFIED.,.T.,.F.,(2,2),(1.,0.),.UNSPECIFIED.)",
        "B_SPLINE_CURVE_WITH_KNOTS('',1,(#57,#82),.UNSPECIFIED.,.T.,.F.,(2,2),(0.,0.),.UNSPECIFIED.)",
        "BEZIER_CURVE('',1,(#57,#82),.UNSPECIFIED.,.F.,.F.)",
        "UNIFORM_CURVE('',1,(#57,#82),.UNSPECIFIED.,.F.,.F.)",
        "QUASI_UNIFORM_CURVE('',1,(#57,#82),.UNSPECIFIED.,.F.,.F.)",
        "TRIMMED_CURVE('',#59,(PARAMETER_VALUE(0.)),(PARAMETER_VALUE(1.)),.T.,.PARAMETER.)",
        "OFFSET_CURVE_3D('',#59,1.,.F.,#84)",
        "COMPOSITE_CURVE('',(),.F.)",
        "PCURVE('',#31,#86)",
        "SEAM_CURVE('',#59,(#85,#92),.PCURVE_S1.)",
    ] {
        for wrapper in [
            "SURFACE_CURVE",
            "SEAM_CURVE",
            "BOUNDED_SURFACE_CURVE",
            "INTERSECTION_CURVE",
            "direct",
        ] {
            let mut source = CLOSED.replace(HYPERBOLA, curve);
            if wrapper == "direct" {
                source = source.replace("#56,#56,#79", "#56,#56,#80");
            } else {
                source = source.replace("#79 = SURFACE_CURVE", &format!("#79 = {wrapper}"));
            }
            if let Err(error) = compare(&source) {
                failures.push(format!("{wrapper} {curve} {error}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn compare(source: &str) -> Result<Option<Manifest>, String> {
    let whole = StepFile::read(source.as_bytes());
    let scan = scan(Cursor::new(source.as_bytes()), &ScanOptions::default());
    match (whole, scan) {
        (Err(_), Err(_)) => Ok(None),
        (Err(e), Ok(_)) => Err(format!("only whole read refused: {e}")),
        (Ok(_), Err(e)) => Err(format!("only scan refused: {e}")),
        (Ok(w), Ok(m)) => {
            if !m.refusals.is_empty()
                || w.assemblies != m.assemblies
                || w.parts.len() != m.products.len()
            {
                return Err("products, assemblies or refusals differ".into());
            }
            for (p, q) in w.parts.iter().zip(&m.products) {
                let placements = m
                    .instances
                    .iter()
                    .filter(|i| i.product == q.id)
                    .map(|i| i.placement);
                if p.product_definition != q.product_definition
                    || p.shape != q.shape
                    || p.name != q.name
                    || p.product_id != q.product_id
                    || p.faces != q.faces
                    || !placements.eq(p.placements.iter().map(|i| i.placement))
                {
                    return Err(format!(
                        "product or placements differ, faces {:?} vs {:?}",
                        p.faces, q.faces
                    ));
                }
            }
            Ok(Some(m))
        }
    }
}

fn same_refusal(b: &[u8]) -> String {
    let whole = StepFile::read(b)
        .err()
        .expect("whole read accepted")
        .to_string();
    let scanned = scan(Cursor::new(b), &ScanOptions::default()).expect_err("scan accepted");
    assert_eq!(scanned.to_string(), whole);
    whole
}

#[test]
fn unmapped_complex_faces() {
    let parts = [
        "ADVANCED_FACE()",
        "FACE((#36))",
        "FACE_SURFACE(#50,.F.)",
        "GEOMETRIC_REPRESENTATION_ITEM()",
        "REPRESENTATION_ITEM('')",
        "TOPOLOGICAL_REPRESENTATION_ITEM()",
    ];
    let mut cases = vec![vec![parts[1], parts[4], parts[5]]];
    for i in [1, 4, 5] {
        let mut v = parts.to_vec();
        v.remove(i);
        cases.push(v);
    }
    for i in [0, 1, 4] {
        let mut v = parts.to_vec();
        v.insert(i, parts[i]);
        cases.push(v);
    }
    for (i, extra) in [
        "ADVANCED_FACE(1)",
        "FACE((#36),1)",
        "FACE_SURFACE(#50,.F.,1)",
        "GEOMETRIC_REPRESENTATION_ITEM(1)",
        "REPRESENTATION_ITEM('','')",
        "TOPOLOGICAL_REPRESENTATION_ITEM(1)",
    ]
    .into_iter()
    .enumerate()
    {
        let mut v = parts.to_vec();
        v[i] = extra;
        cases.push(v);
    }
    for case in cases {
        let file = change(
            "ADVANCED_FACE('',(#36),#50,.F.)",
            &format!("( {} )", case.join(" ")),
        );
        let doc = Document::parse(file.as_bytes().to_vec()).unwrap();
        assert!(
            !TARGET
                .validate(doc.get(35).unwrap(), &|_| Some(vec![]))
                .is_empty(),
            "{case:?}"
        );
        let error = same_refusal(file.as_bytes());
        assert!(
            error.contains("#35") && error.contains("complex face"),
            "{error}"
        );
    }
}

#[test]
fn header_contract() {
    let schema = BASE.lines().find(|s| s.starts_with("FILE_SCHEMA")).unwrap();
    let desc = BASE.lines().find(|s| s.starts_with("FILE_DESC")).unwrap();
    let header = &BASE[BASE.find(desc).unwrap()..BASE.find("ENDSEC;").unwrap()];
    for bad in [
        change(desc, ""),
        change(schema, ""),
        change(header, ""),
        change(schema, "FILE_SCHEMA(('x');"),
        change(schema, "FILE_SCHEMA((#5));"),
        change(schema, "FILE_SCHEMA((@));"),
    ] {
        same_refusal(bad.as_bytes());
    }
    for b in [0, 11, 12, 127, 160] {
        let mut file = BASE.as_bytes().to_vec();
        file.insert(BASE.find(schema).unwrap() + 13, b);
        same_refusal(&file);
    }
}

#[test]
fn token_separators() {
    for token in [
        "#35 =",
        "ADVANCED_FACE(",
        "(#36)",
        "'part',$",
        "DATA;\n",
        "END-ISO-10303-21;",
    ] {
        for blank in ["\x0c", "\x0b", "\0", "\x7f", "\u{a0}"] {
            same_refusal(change(token, &format!("{blank}{token}")).as_bytes());
        }
    }
    for blank in [" ", "\t", "\r", "\n", "/*\x0c\x0b*/"] {
        let file = change("ADVANCED_FACE(", &format!("advanced_face{blank}("));
        assert!(compare(&file).unwrap().is_some());
    }
}

#[test]
fn missing_curve_in_wrapper() {
    let file = CLOSED.replace("SURFACE_CURVE('',#80,", "SURFACE_CURVE('',$,");
    assert!(same_refusal(file.as_bytes()).contains("#79 SURFACE_CURVE was dropped"));
}

fn change(old: &str, new: &str) -> String {
    assert!(BASE.contains(old), "{old}");
    BASE.replacen(old, new, 1)
}

macro_rules! refused {
    ($test:ident,$old:expr,$new:expr) => {
        #[test]
        fn $test() {
            same_refusal(change($old, $new).as_bytes());
        }
    };
}
const OE: &str = "ORIENTED_EDGE('',*,*,#39,.F.)";
refused!(
    h_oe_derived_complex_ctx,
    OE,
    "ORIENTED_EDGE('',#699,*,#39,.F.)"
);
refused!(
    h_oe_derived_complex_unit,
    OE,
    "ORIENTED_EDGE('',#20,*,#39,.F.)"
);
refused!(
    h_oe_derived_list_complex,
    OE,
    "ORIENTED_EDGE('',(#699),*,#39,.F.)"
);
refused!(
    e_edge_complex,
    "EDGE_CURVE('',#40,#42,#44,.T.)",
    "( EDGE(#40,#42) EDGE_CURVE(#44,.T.) REPRESENTATION_ITEM('') TOPOLOGICAL_REPRESENTATION_ITEM() )"
);
refused!(
    e_loop_complex_oe,
    OE,
    "( EDGE(*,*) ORIENTED_EDGE(#39,.F.) REPRESENTATION_ITEM('') TOPOLOGICAL_REPRESENTATION_ITEM() )"
);
refused!(
    e_vertex_complex,
    "VERTEX_POINT('',#41)",
    "( REPRESENTATION_ITEM('') TOPOLOGICAL_REPRESENTATION_ITEM() VERTEX() VERTEX_POINT(#41) )"
);
refused!(
    e_axis_complex,
    "AXIS2_PLACEMENT_3D('',#52,#53,#54)",
    "( AXIS2_PLACEMENT_3D(#53,#54) GEOMETRIC_REPRESENTATION_ITEM() PLACEMENT(#52) REPRESENTATION_ITEM('') )"
);
refused!(
    a_face_no_bounds,
    "ADVANCED_FACE('',(#36),#50,.F.)",
    "ADVANCED_FACE('',(),#50,.F.)"
);
refused!(
    e_loop_empty,
    "EDGE_LOOP('',(#38,#73,#101,#129))",
    "EDGE_LOOP('',())"
);
refused!(
    e_shell_empty,
    "CLOSED_SHELL('',(#35,#155,#355,#405,#459,#584,#611,#638,#665,#692)\n  )",
    "CLOSED_SHELL('',())"
);
const ANCHOR: &str = "ENDSEC;\nANCHOR;\n<a1> = #41;\nENDSEC;\nEND-ISO";
refused!(g_anchor_noint, "ENDSEC;\nEND-ISO", ANCHOR);

#[test]
fn f_int_anchor() {
    let s = change("ENDSEC;\nEND-ISO", ANCHOR).replace("(-20.,-13.,10.)", "(-20,-13,10)");
    assert!(compare(&s).unwrap().is_none());
}

#[test]
fn e_shell_complex_face() {
    let source = change(
        "ADVANCED_FACE('',(#36),#50,.F.)",
        "( ADVANCED_FACE() FACE((#36)) FACE_SURFACE(#50,.F.) REPRESENTATION_ITEM('') TOPOLOGICAL_REPRESENTATION_ITEM() )",
    );
    let m = compare(&source).unwrap().unwrap();
    assert_eq!(
        m.products[0].faces,
        [35, 155, 355, 405, 459, 584, 611, 638, 665, 692]
    );
}

// Spread the simple attributes across their EXPRESS declarations in external
// mapping order. Include supertypes with no attributes as well.
fn external(name: &str, attrs: &[Attribute]) -> RawEntity {
    let mut parts = Vec::new();
    let mut stack = vec![name];
    let mut seen = HashSet::new();
    let slots = TARGET.explicit_attributes(name).unwrap();
    assert_eq!(slots.len(), attrs.len(), "{name}");
    while let Some(n) = stack.pop() {
        let e = TARGET.entity(n).unwrap();
        if seen.insert(e.name) {
            stack.extend(e.supertypes);
            let own = slots
                .iter()
                .zip(attrs)
                .filter(|(s, _)| s.entity == e.name)
                .map(|(_, v)| v.clone())
                .collect();
            parts.push(p21::leaf(&e.name.to_ascii_uppercase(), own));
        }
    }
    Complex::new(parts).unwrap().into_record()
}

#[test]
fn whole_reader_contract() {
    let mut errors = Vec::new();
    let mut count = 0;
    let mut case = |name: String, source: &str| {
        count += 1;
        if let Err(e) = compare(source) {
            errors.push(format!("{name}: {e}"));
        }
    };
    let doc = Document::parse(BASE.as_bytes().to_vec()).unwrap();
    let mut seen = HashSet::new();
    let mut lists = HashSet::new();
    for (id, r) in doc.iter() {
        let mut emit = |label: String, record: &RawEntity| {
            let mut src = BASE.to_owned();
            src.replace_range(
                doc.span(id).unwrap(),
                &format!("#{id}={};", p21::encode(record).unwrap()),
            );
            case(label, &src);
        };
        if let RawEntity::Simple {
            name, attributes, ..
        } = r
            && (32..699).contains(&id)
            && seen.insert(name)
        {
            emit(format!("complex {name}"), &external(name, attributes));
        }

        let mut mutate = |name: &str, attrs: &[Attribute]| {
            for (i, a) in attrs.iter().enumerate() {
                if let Attribute::List(v) = a
                    && lists.insert((name.to_owned(), i))
                {
                    for len in [0, 1] {
                        let mut changed = r.clone();
                        let target = match &mut changed {
                            RawEntity::Simple { attributes, .. } => attributes,
                            RawEntity::Complex { parts, .. } => {
                                &mut parts
                                    .iter_mut()
                                    .find(|p| p.name == name)
                                    .unwrap()
                                    .attributes
                            }
                        };
                        target[i] = Attribute::List(v.iter().take(len).cloned().collect());
                        emit(format!("{name}[{i}] len {len}"), &changed);
                    }
                }
            }
        };
        match r {
            RawEntity::Simple {
                name, attributes, ..
            } => mutate(name, attributes),
            RawEntity::Complex { parts, .. } => {
                for p in parts {
                    mutate(&p.name, &p.attributes)
                }
            }
        }
    }
    for (id, old) in [
        (35, "ADVANCED_FACE('',(#36),#50,.F.)"),
        (36, "FACE_BOUND('',#37,.F.)"),
        (38, OE),
        (39, "EDGE_CURVE('',#40,#42,#44,.T.)"),
    ] {
        let prefix = old.rsplit_once(',').unwrap().0;
        for value in [
            ".T.",
            ".F.",
            ".U.",
            "$",
            "*",
            ".t.",
            ".TRUE.",
            "#12",
            "1",
            " .F. ",
            "/*x*/.F.",
            "BOOLEAN(.T.)",
            "\"0AB\"",
            ",.T.",
        ] {
            case(
                format!("sense #{id} {value}"),
                &change(old, &format!("{prefix},{value})")),
            );
        }
        for target in [
            "#40",
            "#12",
            "#20",
            "#699",
            "#223",
            "#99999",
            "(#699)",
            "WRAPPED(#20)",
        ] {
            case(
                format!("extra #{id} {target}"),
                &change(old, &format!("{},{target})", &old[..old.len() - 1])),
            );
            if id == 38 {
                for pair in [format!("{target},*"), format!("*,{target}")] {
                    case(
                        format!("derived {pair}"),
                        &change(old, &old.replace("*,*", &pair)),
                    );
                }
            }
        }
    }
    for value in ["*,*,#39,.F.,#990", "#990,*,#39,.F.", "*,(#990),#39,.F."] {
        let source = change(OE, &format!("ORIENTED_EDGE('',{value})")).replace("#708 =", 
            "#990 = ( REPRESENTATION_ITEM('') TOPOLOGICAL_REPRESENTATION_ITEM() VERTEX() VERTEX_POINT(#41) );\n#708 =");
        case(format!("complex vertex {value}"), &source);
    }
    for (old, new) in [
        ("(-20.,-13.,10.)", "(-20,-13,10)"),
        ("(-20.,-13.,10.)", "(-20.,-13,10.)"),
        ("(-20.,-13.,10.)", "(9007199254740993,-13,10)"),
        ("(38.,0.)", "(38,0)"),
        ("#41 = CARTESIAN_POINT('',", "#41 = CARTESIAN_POINT($,"),
        ("1.,0.,-0.", "1,0,0"),
        ("-2.094395102393,0.,2.094395102393", "-2,0,2"),
        ("(1.,0.,-0.)", "(1,0,0)"),
        (
            "RATIONAL_B_SPLINE_CURVE((1.,",
            "RATIONAL_B_SPLINE_CURVE((1,",
        ),
        (
            "#708 =",
            "#720 = NEXT_ASSEMBLY_USAGE_OCCURRENCE('4','x','',#5,#795,$);\n#708 =",
        ),
        ("ENDSEC;\nEND-ISO", ANCHOR),
    ] {
        case(new.into(), &change(old, new));
    }
    case(
        "plain void".into(),
        include_str!("fixtures/q789/box-hollowed.step"),
    );
    eprintln!("{count} whole-reader cases");
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}
