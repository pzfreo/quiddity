use super::*;
use std::fmt::Write;

// Observe the actual input to suspect_shapes. Even a single suspect can
// pull the entire connected plate into the reader.
fn wire_suspects(file: &[u8], split_records: bool) -> (usize, Vec<u64>) {
    let mut index = Index::new(&ScanOptions::default()).unwrap();
    let mut checks = Checks::default();
    let mut closed = 0;
    streaming::scan_structure(file, if split_records { 7 } else { 4096 }, |event| {
        if let streaming::Event::Instance(i, bytes) = event {
            let slot = index.add(i).unwrap();
            if index.kind(slot) == Kind::Edge && matches!(i.references, [a,b,..] if a == b) {
                closed += 1;
            }
            checks.push(&index, slot, i, bytes).unwrap();
            if split_records {
                checks.flush(&index).unwrap(); // include cross-batch forward references
            }
        }
        Ok(())
    })
    .unwrap();
    index.finish().unwrap();
    let result = checks.finish(&index).unwrap();
    (
        closed,
        result
            .suspect
            .iter()
            .map(|&s| index.id(s).unwrap())
            .collect(),
    )
}

#[test]
fn wrapped_closed_curves_stay_on_the_wire_path() {
    let source = include_str!("../../../../tests/fixtures/broken/unresolved_closed_curve.step");
    let curve = "HYPERBOLA('',#81,10.,5.)";
    let circle = source.replace(curve, "CIRCLE('',#81,10.)");
    assert_eq!(wire_suspects(circle.as_bytes(), false), (2, vec![]));
    let spline = source.replace(curve, "B_SPLINE_CURVE_WITH_KNOTS('',1,(#57,#82,#57),.UNSPECIFIED.,.T.,.F.,(2,1,2),(0.,1.,2.),.UNSPECIFIED.)");
    for wrapper in ["SURFACE_CURVE", "SEAM_CURVE"] {
        let file = spline.replace("#79 = SURFACE_CURVE", &format!("#79 = {wrapper}"));
        assert_eq!(wire_suspects(file.as_bytes(), false), (2, vec![]));
        let bad = file.replace("(2,1,2)", "(2,1,1)");
        assert_eq!(wire_suspects(bad.as_bytes(), false), (2, vec![78]));
    }
}

#[test]
fn generated_plate_stays_on_the_wire_path() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("plate.step");
    let status = std::process::Command::new("python3")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tools/make_holes_plate.py"
        ))
        .arg(&path)
        .status()
        .expect("Cannot run python3 to generate the holes plate. Install Python 3 and check PATH");
    assert!(status.success());
    assert_eq!(
        wire_suspects(&std::fs::read(path).unwrap(), false),
        (4000, vec![])
    );
}

#[test]
fn big_int_coordinates_stay_on_the_wire_path() {
    assert!(ordinary_coordinates(b"#1=CARTESIAN_POINT('',(0,0,1));"));
    assert!(ordinary_coordinates(
        b"#1=DIRECTION('',(-1,0,9007199254740994));"
    ));
    assert!(!ordinary_coordinates(
        b"#1=DIRECTION('',(0,0,9007199254740993));"
    ));
    assert!(!ordinary_coordinates(b"#1=CARTESIAN_POINT('',(0,0,1),$);"));
}

fn suspects(records: &str) -> Vec<u64> {
    let file = format!("ISO-10303-21;DATA;{records}ENDSEC;END-ISO-10303-21;");
    wire_suspects(file.as_bytes(), true).1
}

#[test]
fn ordinary_closed_circles_stay_on_the_wire_path() {
    let records = include_str!("../../../../tests/fixtures/broken/unresolved_closed_curve.step")
        .split_once("DATA;")
        .unwrap()
        .1
        .split_once("ENDSEC;")
        .unwrap()
        .0;
    let circle = records.replace("HYPERBOLA('',#81,10.,5.)", "CIRCLE('',#81,10.)");
    assert!(suspects(&circle).is_empty());
    assert!(suspects(&circle.replace("#81,10.)", "#81,5.)")).is_empty());
    for axis in ["0.,0.,0.", "0.,0.,0.,1.", "0.,0.,1.E-200"] {
        let zero = circle.replace(
            "#83 = DIRECTION('',(0.,0.,1.))",
            &format!("#83 = DIRECTION('',({axis}))"),
        );
        assert!(suspects(&zero).contains(&78));
    }
}

#[test]
fn unsupported_metadata_only_matters_as_a_dependency() {
    let metadata = "#1=EXPORTER_NOTE(#2,#99);#2=CARTESIAN_POINT('',(1.,2.,3.));";
    assert!(suspects(metadata).is_empty());
    assert_eq!(suspects(&format!("#3=VERTEX_POINT('',#1);{metadata}")), [3]);
    assert_eq!(suspects("#3=VERTEX_POINT('',#99);"), [3]);
}

#[test]
fn generated_reader_is_current() -> Result<(), String> {
    let status = std::process::Command::new("python3")
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
        .args(["tools/step_reader_table.py", "--check"])
        .status()
        .map_err(|e| format!("Cannot run python3 to verify the generated step-io table. Install Python 3 and check PATH ({e})"))?;
    assert!(
        status.success(),
        "step-io table verification failed ({status})"
    );
    Ok(())
}

fn sample(s: Slot) -> String {
    if s.1 > 0 {
        return "()".into();
    }
    match s.0 {
        Real | Measure => "1.".into(),
        Int => "1".into(),
        Enum(names) => format!(".{}.", names[0]),
        Text | TextSelect => "''".into(),
        Any | Ignored | OptionalDerived => "*".into(),
        _ => format!("#{}", s.4[0] + 1),
    }
}

fn row(t: u16, args: &[String]) -> String {
    let value = format!("{}({})", ENTITIES[t as usize].0, args.join(","));
    if t < BASE {
        value
    } else {
        format!("({value})")
    }
}

// Every type has its own live witness in the common prefix. Each independent
// mutation references only those witnesses, never another test case.
struct Batch {
    prefix: String,
    body: String,
    want: Vec<(usize, bool)>,
    total: usize,
    mismatches: usize,
}
impl Batch {
    fn push(&mut self, parts: &[u16], record: &str) {
        write!(self.body, "#{}=", self.want.len() + ENTITIES.len() + 1).unwrap();
        let at = self.body.len();
        write!(self.body, "{record};").unwrap();
        let expected = Lex::new(&self.body.as_bytes()[at..])
            .record::<false>(parts, |reference, id| {
                let target = match id {
                    999998 => return false, // absent
                    999999 => u16::MAX,     // present but unimplemented
                    _ => u16::try_from(id - 1).unwrap(),
                };
                admits(parts, reference, &[target])
            })
            .unwrap_or_else(|| panic!("failed to lex {record}"));
        self.want.push((at, expected));
        self.total += 1;
        if self.want.len() == 16384 {
            self.flush();
        }
    }
    fn flush(&mut self) {
        let file = format!("{}{}ENDSEC;END-ISO-10303-21;", self.prefix, self.body);
        let (_, report) = step_io::read(file.as_bytes()).unwrap();
        let mut actual = vec![None; self.want.len()];
        let mut extension_dropped = false;
        for (id, reason) in report.dropped {
            if id == 999999 {
                extension_dropped = true;
                continue;
            }
            assert!(
                id as usize > ENTITIES.len(),
                "witness {} #{}: {:?}",
                ENTITIES[id as usize - 1].0,
                id,
                reason
            );
            actual[id as usize - 1 - ENTITIES.len()] = Some(reason);
        }
        assert!(extension_dropped);
        for ((at, expected), drop) in self.want.drain(..).zip(actual) {
            if expected != drop.is_none() {
                if self.mismatches < 20 {
                    eprintln!("{} {drop:?}", self.body[at..].split(';').next().unwrap());
                }
                self.mismatches += 1;
            }
        }
        self.body.clear();
    }
}

#[test]
fn exhaustive_reader_contract() {
    let mut b = Batch {
        prefix: "ISO-10303-21;HEADER;FILE_DESCRIPTION((''),'2;1');FILE_NAME('','',(''),(''),'','','');FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));ENDSEC;DATA;".into(),
        body: String::new(), want: vec![], total: 0, mismatches: 0,
    };
    let mut examples = Vec::new();
    for (n, e) in ENTITIES.iter().enumerate() {
        assert_eq!(code(n >= BASE as usize, e.0), n as u16);
        let args = e.1.iter().copied().map(sample).collect::<Vec<_>>();
        writeln!(b.prefix, "#{}={};", n + 1, row(n as u16, &args)).unwrap();
        examples.push(args);
    }
    b.prefix.push_str("#999999=UNSUPPORTED_TEST_RECORD();");
    b.flush();
    for (n, e) in ENTITIES.iter().enumerate() {
        let owner = n as u16;
        let mut args = examples[n].clone();
        for len in 0..=args.len() {
            b.push(&[owner], &row(owner, &args[..len]));
        }
        for value in [
            "#1",
            "#999998",
            "#999999",
            "(#999998)",
            "WRAPPED((#999999))",
        ] {
            args.push(value.into());
            b.push(&[owner], &row(owner, &args));
            args.pop();
        }
        for (i, s) in e.1.iter().enumerate() {
            for value in [
                "$",
                "*",
                "''",
                "1",
                "1.",
                "1.5",
                ".F.",
                ".BAD.",
                "#1",
                "#999998",
                "#999999",
                "WRAPPED((#999998))",
                "()",
                "(1)",
                "(1.)",
                "LENGTH_MEASURE(1.)",
                "LABEL('a')",
            ] {
                args[i] = value.into();
                b.push(&[owner], &row(owner, &args));
                for _ in 0..s.1 {
                    args[i] = format!("({})", args[i]);
                    b.push(&[owner], &row(owner, &args));
                }
            }
            for &(tag, kind) in s.5 {
                let valid = match kind {
                    Value::Enum(v) => format!(".{}.", v[0]),
                    Value::Measure => "1.".to_string(),
                    Value::TextSelect => "'x'".to_string(),
                    Value::TypedRef(_) => "()".to_string(),
                    _ => unreachable!(),
                };
                for target in (1..=ENTITIES.len()).chain([999998, 999999]) {
                    let id = format!("#{target}");
                    let inner = if matches!(kind, Value::TypedRef(_)) {
                        format!("({id})")
                    } else {
                        id
                    };
                    args[i] = format!("{tag}({inner})");
                    for _ in 0..s.1 {
                        args[i] = format!("({})", args[i]);
                    }
                    b.push(&[owner], &row(owner, &args));
                }
                for inner in [valid.as_str(), "$", "*", ".BAD."] {
                    args[i] = format!("{tag}({inner})");
                    for _ in 0..s.1 {
                        args[i] = format!("({})", args[i]);
                    }
                    b.push(&[owner], &row(owner, &args));
                }
            }
            if s.3 {
                args[i] = "(1.,2.,3.,4.)".into();
                if s.1 == 2 {
                    args[i] = format!("({})", args[i]);
                }
                b.push(&[owner], &row(owner, &args));
            }
            // An omitted target list is itself a bug. Choose cases by the
            // leaf kind so even empty tables face every candidate target.
            if matches!(s.0, Ref | BareMeasure | BareEnum) {
                for target in 1..=ENTITIES.len() {
                    args[i] = format!("#{target}");
                    for _ in 0..s.1 {
                        args[i] = format!("({})", args[i]);
                    }
                    b.push(&[owner], &row(owner, &args));
                    for &(p, j, by, _) in NARROW {
                        if p == owner && i == j {
                            let other = row(by, &examples[by as usize]);
                            let own = row(owner, &args);
                            b.push(
                                &[owner, by],
                                &format!("{}{}", &own[..own.len() - 1], &other[1..]),
                            );
                        }
                    }
                }
            }
            args[i].clone_from(&examples[n][i]);
        }
    }
    b.flush();
    eprintln!("{} reader cases across {} types", b.total, ENTITIES.len());
    assert_eq!(b.mismatches, 0);
}
