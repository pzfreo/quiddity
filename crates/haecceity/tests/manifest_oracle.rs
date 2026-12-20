//! End-to-end oracle for the checks and repairs above step-io's wire contract.
#![cfg(feature = "manifest")]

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

fn change(old: &str, new: &str) -> String {
    assert!(BASE.contains(old), "{old}");
    BASE.replacen(old, new, 1)
}

macro_rules! refused {
    ($test:ident,$old:expr,$new:expr) => {
        #[test]
        fn $test() {
            let source = change($old, $new);
            let reason = StepFile::read(source.as_bytes())
                .err()
                .expect("whole read accepted")
                .to_string();
            assert_eq!(
                scan(Cursor::new(source.as_bytes()), &ScanOptions::default())
                    .unwrap_err()
                    .to_string(),
                reason
            );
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
