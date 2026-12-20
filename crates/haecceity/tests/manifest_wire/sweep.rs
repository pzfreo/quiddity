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
