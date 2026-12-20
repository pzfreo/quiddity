use super::*;

fn add(s: &str, records: &str) -> String {
    s.replace("ENDSEC;\nEND-ISO", &format!("{records}\nENDSEC;\nEND-ISO"))
}

fn accepted(s: &str, faces: usize) {
    let m = compare(s).unwrap().expect("expected a product");
    assert_eq!(m.products[0].faces.len(), faces);
}

fn refused(s: &str) {
    assert!(compare(s).unwrap().is_none());
}

#[test]
fn header_budget() {
    let padding = "a".repeat(16 * 1024 * 1024);
    let large = change(
        "DATA;",
        &format!("REFERENCE;\n#900 = <{padding}>;\nENDSEC;\nDATA;"),
    );
    accepted(&large, 10);
    let big_header = change("Unknown", &padding);
    let err = scan(Cursor::new(big_header.as_bytes()), &ScanOptions::default()).unwrap_err();
    assert!(err.to_string().contains("manifest header exceeds"));
}

#[test]
fn shape_context_roots() {
    let records = "#900 = SHAPE_REPRESENTATION('',(#11),#901);
#901 = ( GEOMETRIC_REPRESENTATION_CONTEXT(3) GLOBAL_UNIT_ASSIGNED_CONTEXT((#902,#21,#22)) REPRESENTATION_CONTEXT('c','c') );
#902 = ( LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.) );";
    for source in [
        BASE.to_owned(),
        add(
            &change("(#11,#15)", "(#11,#15,#905)"),
            "#904=REPRESENTATION_MAP(#11,#900);\n#905=MAPPED_ITEM('',#904,#15);",
        ),
    ] {
        let ok = add(&source, records);
        accepted(&ok, 10);
        refused(&ok.replace("(#902,#21", "(#99999,#21"));
        refused(&ok.replace(".METRE.", ".BADMETRE."));
        refused(&ok.replace("#900 = SHAPE", "#900 = MYSTERY_SHAPE"));
    }
}

#[test]
fn wrapper_ids_in_source() {
    let s = include_str!("../fixtures/plain-void-assembly.step");
    for record in [
        "EXPORTER_NOTE(#100710)",
        "PROPERTY_DEFINITION('x','',#100710)",
    ] {
        refused(&add(s, &format!("#90001 = {record};")));
    }
    assert!(
        compare(&add(s, "#90001=EXPORTER_NOTE(#100711);"))
            .unwrap()
            .is_some()
    );
}

fn surface() -> String {
    change(
        "MANIFOLD_SOLID_BREP('',#34)",
        "SHELL_BASED_SURFACE_MODEL('',(#34))",
    )
    .replace("ADVANCED_BREP_SHAPE", "MANIFOLD_SURFACE_SHAPE")
}

#[test]
fn shell_wrappers() {
    for n in [1, 2, 8, 9] {
        let mut chain = String::new();
        let mut prev = 34;
        for i in 900..900 + n {
            chain.push_str(&format!("#{i}=ORIENTED_CLOSED_SHELL('',*,#{prev},.T.);\n"));
            prev = i;
        }
        let s = add(
            &change("BREP('',#34)", &format!("BREP('',#{prev})")),
            &chain,
        );
        if n > 8 {
            refused(&s);
        } else {
            accepted(&s, 10);
        }
        if n == 2 {
            let s = add(
                &change(
                    "MANIFOLD_SOLID_BREP('',#34)",
                    &format!("BREP_WITH_VOIDS('',#34,(#{prev}))"),
                ),
                &chain,
            );
            accepted(&s, 20);
        }
    }
}

#[test]
fn bare_shell_face() {
    for s in [BASE.to_owned(), surface()] {
        refused(&s.replace("ADVANCED_FACE('',(#36),#50,.F.)", "FACE('',(#36))"));
    }
}

#[test]
fn ed3_missing_terminator() {
    for entry in ["ANCHOR;\n<solid>=#33", "REFERENCE;\n#990=<other.stp#a>"] {
        accepted(&change("DATA;", &format!("{entry}\nENDSEC;\nDATA;")), 10);
    }
}

#[test]
fn scene_topology() {
    for (old, new) in [
        ("EDGE_CURVE('',#40,#42,#44,.T.)", "EDGE('',#40,#42)"),
        (
            "#39,.F.);",
            "#861,.F.);\n#861=ORIENTED_EDGE('',*,*,#39,.T.);",
        ),
        (
            "EDGE_LOOP('',(#38,#73,#101,#129))",
            "POLY_LOOP('',(#41,#43,#76))",
        ),
        ("EDGE_LOOP('',(#38,#73,#101,#129))", "LOOP('')"),
        (
            "EDGE_LOOP('',(#38,#73,#101,#129))",
            "VERTEX_LOOP('',#852);\n#852=VERTEX('')",
        ),
        ("VERTEX_POINT('',#41)", "VERTEX('')"),
        ("CARTESIAN_POINT('',(-20.,-13.,10.))", "POINT('')"),
        (
            "PLANE('',#51)",
            "SURFACE_OF_REVOLUTION('',#45,#960);\n#960=( AXIS1_PLACEMENT(#53) GEOMETRIC_REPRESENTATION_ITEM() PLACEMENT(#52) REPRESENTATION_ITEM('') )",
        ),
    ] {
        refused(&change(old, new));
    }
}

#[test]
fn unplaced_surface() {
    refused(&add(
        BASE,
        "#820=SHELL_BASED_SURFACE_MODEL('',(#821));
#821=OPEN_SHELL('',(#35));
#822=SHAPE_REPRESENTATION('',(#820),#699);
#823=SHAPE_DEFINITION_REPRESENTATION(#824,#822);
#824=PROPERTY_DEFINITION('','',#5);",
    ));
}

#[test]
fn section_order() {
    for section in ["DATA;", "HEADER;"] {
        refused(&change("END-ISO", &format!("{section}ENDSEC;\nEND-ISO")));
    }
}

#[test]
fn ignored_signature() {
    for entry in ["", "'abc'=#1;"] {
        accepted(
            &change("DATA;", &format!("SIGNATURE;\n{entry}\nENDSEC;\nDATA;")),
            10,
        );
    }
}

#[test]
fn malformed_reference() {
    for section in ["REFERENCE;\n'x'=#1;", "REFERENCE;\nfoo;"] {
        refused(&change("DATA;", &format!("{section}\nENDSEC;\nDATA;")));
    }
}

#[test]
fn header_terminator() {
    accepted(&change("}'));\nENDSEC", "}'))\nENDSEC"), 10);
}

#[test]
fn reserved_names() {
    for r in [
        "DATA(1.)",
        "header(1.)",
        "FOO(ENDSEC(1.))",
        "(DATA() FOO())",
    ] {
        refused(&add(BASE, &format!("#900={r};")));
    }
}

#[test]
fn parser_depth() {
    for prefix in ["(", "A("] {
        for n in [63, 64] {
            let s = add(
                BASE,
                &format!("#900=FOO({}1.{});", prefix.repeat(n), ")".repeat(n)),
            );
            if n == 63 {
                accepted(&s, 10);
            } else {
                refused(&s);
            }
        }
    }
}

#[test]
fn repair_source_extents() {
    for s in [
        change(
            "ADVANCED_FACE('',(#36),#50,.F.)",
            "( ADVANCED_FACE() FACE((#36)) FACE_SURFACE(#50,.F.) GEOMETRIC_REPRESENTATION_ITEM() REPRESENTATION_ITEM('') TOPOLOGICAL_REPRESENTATION_ITEM() )",
        ),
        change("(-20.,-13.,10.)", "(-20,-13,10)"),
    ] {
        accepted(
            &add(&s, "#9223372036854775808=CARTESIAN_POINT('',(0.,0.,0.));"),
            10,
        );
        accepted(&s.replace("'Unknown');", "'Unknown')"), 10);
        accepted(&s.replace("DATA;", "SIGNATURE;\nENDSEC;\nDATA;"), 10);
        accepted(
            &s.replace("DATA;", "REFERENCE;\n#990=<other.stp#a>\nENDSEC;\nDATA;"),
            10,
        );
    }
}

#[test]
fn wrapper_depth() {
    for kind in [
        "SURFACE_CURVE",
        "SEAM_CURVE",
        "INTERSECTION_CURVE",
        "BOUNDED_SURFACE_CURVE",
    ] {
        let mut chain = String::new();
        let mut prev = 45;
        for i in 900..917 {
            chain.push_str(&format!("#{i}={kind}('',#{prev},(#49,#61),.PCURVE_S1.);\n"));
            prev = i;
        }
        refused(&add(BASE, &chain));
        refused(&add(BASE, &chain.replace("#45,", "#916,")));
    }
}

#[test]
fn placed_limits() {
    let mut s = BASE.to_owned();
    s.replace_range(s.find("#704 =").unwrap()..s.find("#709 =").unwrap(), "");
    for outer in [251, 126] {
        let mut a = String::from(
            "#2005=PRODUCT_DEFINITION('design','',#2006,#9);
#2006=PRODUCT_DEFINITION_FORMATION('','',#2007);
#2007=PRODUCT('SUB','SUB','',(#8));
#2003=SHAPE_DEFINITION_REPRESENTATION(#2004,#2010);
#2004=PRODUCT_DEFINITION_SHAPE('','',#2005);
#2010=SHAPE_REPRESENTATION('',(#11),#19);\n",
        );
        for i in 0..outer + 400 {
            let (p, c) = if i < outer { (5, 2005) } else { (2005, 27) };
            a.push_str(&format!(
                "#{}=NEXT_ASSEMBLY_USAGE_OCCURRENCE('{i}','','',#{p},#{c},$);\n",
                3000 + i
            ));
        }
        // Don't allocate half a million built faces in the oracle.
        let file = add(&s, &a);
        let e =
            scan(Cursor::new(file.as_bytes()), &ScanOptions::default()).expect_err("placed limit");
        assert!(
            e.to_string()
                .contains(if outer == 251 { "instance" } else { "faces" }),
            "{e}"
        );
    }
}

#[test]
fn loop_size() {
    refused(&change("#38,#73,#101,#129", &vec!["#38"; 10001].join(",")));
}

#[test]
fn surface_bridge() {
    let s = surface().replace("(#26,#32)", "(#26,#810)");
    let s = add(
        &s,
        "#810=SHAPE_REPRESENTATION('',(#11),#699);
#811=SHAPE_REPRESENTATION('',(#11),#699);
#812=SHAPE_REPRESENTATION_RELATIONSHIP('','',#810,#811);
#813=SHAPE_REPRESENTATION_RELATIONSHIP('','',#811,#32);",
    );
    accepted(&s, 10);
}

#[test]
fn dependent_bridge() {
    let mut s = BASE.to_owned();
    s.replace_range(
        s.find("#705 =").unwrap()..s.find("#706 =").unwrap(),
        "#705=SHAPE_REPRESENTATION_RELATIONSHIP('','',#32,#10);\n",
    );
    accepted(&s, 10);
}

#[test]
fn unreachable_cycle() {
    refused(&add(
        BASE,
        "#1005=PRODUCT_DEFINITION('design','',#1006,#9);
#1006=PRODUCT_DEFINITION_FORMATION('','',#1007);
#1007=PRODUCT('CYC','CYC','',(#8));
#1003=SHAPE_DEFINITION_REPRESENTATION(#1004,#1010);
#1004=PRODUCT_DEFINITION_SHAPE('','',#1005);
#1010=ADVANCED_BREP_SHAPE_REPRESENTATION('',(#11,#33),#699);
#1011=NEXT_ASSEMBLY_USAGE_OCCURRENCE('c','','',#1005,#1005,$);",
    ));
}
