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
    let big_header = change("Unknown", &"h".repeat(17 * 1024 * 1024));
    let manifest = compare(&big_header).unwrap().unwrap();
    assert_eq!(manifest.products[0].faces.len(), 10);
    let mut file = tempfile::tempfile().unwrap();
    std::io::Write::write_all(&mut file, big_header.as_bytes()).unwrap();
    manifest.read_product(&file, "p0").unwrap();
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
        let s = wrapped(BASE, "BREP('',#34)", "BREP('',ROOT)", n);
        if n > 8 {
            same_refusal(s.as_bytes());
        } else {
            accepted(&s, 10);
        }
    }
}

fn wrapped(s: &str, base: &str, replacement: &str, depth: usize) -> String {
    let mut chain = String::new();
    let mut prev = 34;
    for i in 900..900 + depth {
        chain.push_str(&format!("#{i}=ORIENTED_CLOSED_SHELL('',*,#{prev},.T.);\n"));
        prev = i;
    }
    add(
        &s.replace(base, &replacement.replace("ROOT", &format!("#{prev}"))),
        &chain,
    )
}

#[test]
fn oriented_surface_shells() {
    check_surface("ROOT", 10);
}

#[test]
fn mixed_surface_shells() {
    check_surface("#34,ROOT", 20);
}

fn check_surface(items: &str, faces: usize) {
    for depth in [1, 7, 8, 9] {
        let s = wrapped(
            &surface(),
            "MODEL('',(#34))",
            &format!("MODEL('',({items}))"),
            depth,
        );
        if depth == 9 {
            same_refusal(s.as_bytes());
        } else {
            accepted(&s, faces);
        }
    }
}

#[test]
fn unresolved_cavity() {
    for depth in [2, 7, 8, 9, 10] {
        let s = wrapped(
            BASE,
            "MANIFOLD_SOLID_BREP('',#34)",
            "BREP_WITH_VOIDS('',#34,(ROOT))",
            depth,
        );
        if depth > 8 {
            assert!(same_refusal(s.as_bytes()).contains("shell"));
        } else {
            accepted(&s, 20);
        }
    }
}

#[test]
fn wire_shell_in_surface() {
    let wire_only = surface().replace("MODEL('',(#34))", "MODEL('',(#950))");
    refused(&add(
        &wire_only,
        "#950=WIRE_SHELL('',(#951));\n#951=VERTEX_LOOP('',#40);",
    ));
    let s = surface().replace("MODEL('',(#34))", "MODEL('',(#34,#950))");
    for bound in ["VERTEX_LOOP('',#40)", "EDGE_LOOP('',(#38,#73,#101,#129))"] {
        accepted(
            &add(&s, &format!("#950=WIRE_SHELL('',(#951));\n#951={bound};")),
            10,
        );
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
            if i == 915 {
                accepted(&add(BASE, &chain), 10);
            }
        }
        refused(&add(BASE, &chain));
        refused(&add(BASE, &chain.replace("#45,", "#916,")));
    }
}

#[test]
fn placed_limits() {
    // Factor repeated occurrences through one subassembly. Checking
    // the manifest avoids building up to half a million placed faces.
    for (kind, outer, inner, extra) in [
        ("definitions", 333, 299, 99),
        ("solids", 125, 400, 0),
        ("faces", 125, 400, 0),
        ("instances", 251, 400, 0),
        ("faces", 126, 400, 0),
    ] {
        let mut s = BASE.to_owned();
        s.replace_range(s.find("#704 =").unwrap()..s.find("#709 =").unwrap(), "");
        let mut a = String::from(
            "#2005=PRODUCT_DEFINITION('design','',#2006,#9);
#2006=PRODUCT_DEFINITION_FORMATION('','',#2007);
#2007=PRODUCT('SUB','SUB','',(#8));
#2003=SHAPE_DEFINITION_REPRESENTATION(#2004,#2010);
#2004=PRODUCT_DEFINITION_SHAPE('','',#2005);
#2010=SHAPE_REPRESENTATION('',(#11),#19);\n",
        );
        let leaf = if kind == "definitions" {
            a.push_str(
                "#2105=PRODUCT_DEFINITION('design','',#2106,#9);
#2106=PRODUCT_DEFINITION_FORMATION('','',#2107);
#2107=PRODUCT('EMPTY','EMPTY','',(#8));\n",
            );
            2105
        } else {
            27
        };
        if kind == "solids" {
            s = s.replace("(#11,#33)", "(#11,#33,#833)");
            s.replace_range(s.find("#34 =").unwrap()..s.find("#35 =").unwrap(),
                "#833=MANIFOLD_SOLID_BREP('',#834);\n#834=CLOSED_SHELL('',(#155));\n#34=CLOSED_SHELL('',(#35));\n");
        }
        for i in 0..outer + inner + extra {
            let (p, c) = if i < outer {
                (5, 2005)
            } else if i < outer + inner {
                (2005, leaf)
            } else {
                (5, 27)
            };
            a.push_str(&format!(
                "#{}=NEXT_ASSEMBLY_USAGE_OCCURRENCE('{i}','','',#{p},#{c},$);\n",
                3000 + i
            ));
        }
        let file = add(&s, &a);
        let scan_file = |s: &str| scan(Cursor::new(s.as_bytes()), &ScanOptions::default());
        let beyond = if outer == 125 || kind == "definitions" {
            let m = scan_file(&file).unwrap();
            assert_eq!(
                m.instances.len(),
                if kind == "definitions" { 99 } else { 50000 }
            );
            if kind == "definitions" {
                add(
                    &file,
                    "#8500=NEXT_ASSEMBLY_USAGE_OCCURRENCE('one','','',#5,#27,$);",
                )
            } else {
                // A single extra body on the root adds one solid and one face.
                add(
                    &file.replace("(#11,#15)", "(#11,#15,#8500)"),
                    "#8500=MANIFOLD_SOLID_BREP('',#8501);\n#8501=CLOSED_SHELL('',(#355));",
                )
            }
        } else {
            file
        };
        if kind == "faces" {
            // Deliberately not the whole read's limit (#810): a selected read
            // of one product stays small, as in assembly_layout::scale_200mb.
            let m = scan_file(&beyond).unwrap();
            let placed: usize = m
                .instances
                .iter()
                .map(|i| m.product(&i.product).unwrap().faces.len())
                .sum();
            assert!(placed > haecceity::step::limits::FACES, "{placed}");
            continue;
        }
        let Err(e) = scan_file(&beyond) else {
            panic!("missed {kind} limit")
        };
        assert!(e.to_string().contains("instance"), "{kind}: {e}");
    }
}

#[test]
fn loop_size() {
    accepted(
        &change("#38,#73,#101,#129", &vec!["#38"; 10000].join(",")),
        10,
    );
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

#[test]
fn malformed_anchor_entries() {
    for entry in ["(1)=#33;", "$;", "*;", ".E.=#33;", "+1;"] {
        let s = change(
            "DATA;",
            &format!("ANCHOR;\n<good>=#33;\n/* comment */ {entry}\nENDSEC;\nDATA;"),
        );
        let message = same_refusal(s.as_bytes());
        assert!(
            message.contains("ANCHOR") && message.contains("line 11"),
            "{message}"
        );
    }
    for value in ["$", "(1,2)", "'a;b'"] {
        accepted(
            &change(
                "DATA;",
                &format!("ANCHOR;\n<good>={value};\nENDSEC;\nDATA;"),
            ),
            10,
        );
    }
}
