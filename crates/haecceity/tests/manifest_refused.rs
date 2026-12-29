//! A product whose own geometry is damaged is refused by itself (#941).
#![cfg(feature = "manifest")]
use haecceity::step::{
    StepError, StepFile,
    manifest::{Manifest, Product, Refusal, ScanOptions, scan},
};
use std::io::{Cursor, Write};

const ASSEMBLY: &str = include_str!("../../../tests/fixtures/ap242/assembly/assembly.step");
const NESTED: &str = include_str!("../../../tests/fixtures/ap242/assembly/nested.step");

fn read(source: &str) -> Result<Manifest, StepError> {
    scan(Cursor::new(source), &ScanOptions::default())
}
/// The source with `old` replaced once by `new`, blank-padded so that no offset moves.
fn damage(source: &str, old: &str, new: &str) -> String {
    assert_eq!(source.matches(old).count(), 1, "{old}");
    source.replacen(old, &format!("{new:<0$}", old.len()), 1)
}
/// What `m` says of the products must be what the sound file's manifest says, but for the
/// refused ones, which have no faces and no longer reach the records behind the damage.
fn same_but_refused(m: &Manifest, sound: &Manifest, refused: &[&str]) {
    let strip = |p: &Product| {
        let mut p = p.clone();
        if refused.contains(&p.id.as_str()) {
            p.sha256 = None;
            (p.ranges, p.entities, p.bytes) = (Vec::new(), 0, 0);
            p.refused = true;
            p.faces.clear();
            p.edge_count = 0;
        }
        p
    };
    for p in m.products.iter().filter(|p| p.refused) {
        assert!(p.faces.is_empty() && p.edge_count == 0);
        assert!(refused.contains(&p.id.as_str()), "{}", p.id);
    }
    let of = |m: &Manifest| m.products.iter().map(strip).collect::<Vec<_>>();
    assert_eq!(of(m), of(sound));
    assert_eq!(m.instances, sound.instances);
    assert_eq!(m.assemblies, sound.assemblies);
    assert_eq!(m.common, sound.common);
    let mut ids: Vec<_> = m.refusals.iter().flat_map(|r| &r.products).collect();
    ids.sort();
    assert_eq!(ids, refused);
    assert!(m.refusals.iter().all(|r| r.damaged));
}

#[test]
fn a_damaged_product_is_refused_and_the_others_are_as_in_the_sound_file() {
    // The pin is placed twice; in the second file inside a sub-assembly.
    for (source, solid, edge, curve) in [
        (
            ASSEMBLY,
            "('',#979)",
            "EDGE_CURVE('',#1199,#1199,#1222,.T.)",
            "#1223 = CIRCLE(",
        ),
        (
            NESTED,
            "('',#1002)",
            "EDGE_CURVE('',#1222,#1222,#1245,.T.)",
            "#1246 = CIRCLE(",
        ),
    ] {
        let sound = read(source).unwrap();
        for (old, new) in [
            (solid, "('',$)"),
            (edge, "EDGE_CURVE('',$,$,$,.T.)"),
            (edge, "DIRECTION('',(1.,0.,0.))"),
            // A closed edge on a curve that doesn't close.
            (curve, &curve.replace(" = CIRCLE", "=PARABOLA")),
        ] {
            let bad = damage(source, old, new);
            assert!(StepFile::read(bad.as_bytes()).is_err());
            let m = read(&bad).unwrap();
            same_but_refused(&m, &sound, &["p1"]);
            let Refusal { entity, reason, .. } = &m.refusals[0];
            if new.contains("PARABOLA") {
                let edge = format!("#{entity} = {edge}");
                assert!(source.contains(&edge), "{edge}");
                assert!(reason.contains(&format!("edge #{entity}: ")), "{reason}");
                assert!(reason.contains("does not resolve"), "{reason}");
            } else {
                assert!(reason.contains(&format!("#{entity} ")), "{reason}");
            }

            let mut file = tempfile::tempfile().unwrap();
            file.write_all(bad.as_bytes()).unwrap();
            assert_eq!(m.read_product(&file, "p0").unwrap().faces.len(), 13);
            let error = m.read_product(&file, "p1").unwrap_err().to_string();
            assert!(error.contains(&m.refusals[0].reason), "{error}");

            let mut gz = flate2::write::GzEncoder::new(Vec::new(), Default::default());
            gz.write_all(bad.as_bytes()).unwrap();
            let zipped = scan(Cursor::new(gz.finish().unwrap()), &ScanOptions::default()).unwrap();
            assert_eq!(zipped.products, m.products);
        }
    }
}

#[test]
fn the_json_of_a_refused_product_has_no_faces() {
    let m = read(&damage(ASSEMBLY, "('',#979)", "('',$)")).unwrap();
    let json = serde_json::to_value(&m).unwrap();
    assert_eq!(json["products"][1]["refused"], true);
    assert_eq!(json["refusals"][0]["damaged"], true);
    for field in ["faces", "edge_count"] {
        assert!(json["products"][1].get(field).is_none());
        assert!(json["products"][0].get(field).is_some());
        // Only a refused product may lack them.
        let mut lacking = json.clone();
        lacking["products"][0]
            .as_object_mut()
            .unwrap()
            .remove(field);
        let error = serde_json::from_value::<Manifest>(lacking).unwrap_err();
        assert!(error.to_string().contains(field), "{error}");
    }
    assert_eq!(serde_json::from_value::<Manifest>(json.clone()).unwrap(), m);
    let selected =
        Manifest::read_selected(json.to_string().as_bytes(), &["p1".into()], |_| Ok(())).unwrap();
    assert_eq!(selected.products, m.products[1..]);
    // A sound file's manifest has none of the new fields.
    let sound = serde_json::to_string(&read(ASSEMBLY).unwrap()).unwrap();
    assert!(!sound.contains("refused") && !sound.contains("damaged"));
}

/// What the reader repairs is not lost, in a sound product or in a placement.
#[test]
fn repairs_elsewhere_do_not_refuse_the_file() {
    let voids = include_str!("fixtures/plain-void-assembly.step");
    let frame = damage(
        ASSEMBLY,
        "#17 = DIRECTION('',(0.,0.,1.))",
        "#17 = DIRECTION('',(0,0,1))",
    );
    for (source, solid, id) in [
        (voids, "#100033 = MANIFOLD_SOLID_BREP('',#100034)", 100033),
        (&frame, "#978 = MANIFOLD_SOLID_BREP('',#979)", 978),
    ] {
        let sound = read(source).unwrap();
        assert!(sound.refusals.is_empty());
        let new = format!("{}$)", &solid[..solid.rfind('#').unwrap()]);
        let m = read(&damage(source, solid, &new)).unwrap();
        same_but_refused(&m, &sound, &["p1"]);
        assert_eq!(m.refusals[0].entity, id);
    }
}

/// Beside a damaged product, any doubt about where the others are placed refuses the file.
#[test]
fn a_damaged_placement_refuses_the_file() {
    let axis = "#25 = DIRECTION('',(0.36483319454,-7.454276336658E-02,0.928084110731))";
    let point = "#24 = CARTESIAN_POINT('',(30.,0.,5.))";
    let transform = "#1269 = ITEM_DEFINED_TRANSFORMATION('','',#11,#23)";
    for (old, new) in [
        (axis, "#25 = DIRECTION('',$)"),
        (axis, "#25 = DIRECTION('',(0.,0.,0.))"),
        (axis, "#25 = DIRECTION('',(0.,1.))"),
        // Parallel to the frame's other direction.
        (
            axis,
            "#25=DIRECTION('',(0.813018687901,0.511291847175,-0.278534127417))",
        ),
        (point, "#24 = CARTESIAN_POINT('',$)"),
        (point, "#24 = CARTESIAN_POINT('',(30.,5.))"),
        (
            transform,
            "#1269 = ITEM_DEFINED_TRANSFORMATION('','',#11,$)",
        ),
        // Not a frame.
        (
            transform,
            "#1269 = ITEM_DEFINED_TRANSFORMATION('','',#11,#13)",
        ),
        (
            transform,
            "#1269 = ITEM_DEFINED_TRANSFORMATION('','',#12,#23)",
        ),
        (
            "#23 = AXIS2_PLACEMENT_3D('',#24,#25,#26)",
            "#23 = DIRECTION('',(0.,0.,1.))",
        ),
        (
            "#23 = AXIS2_PLACEMENT_3D('',#24,#25,#26)",
            "#23 = ( AXIS2_PLACEMENT_3D(#25,#26) GEOMETRIC_REPRESENTATION_ITEM() PLACEMENT(#24) REPRESENTATION_ITEM('') )",
        ),
        // The frame both products and every occurrence use.
        (
            "#11 = AXIS2_PLACEMENT_3D('',#12,",
            "#11 = AXIS2_PLACEMENT_3D('',$,",
        ),
        (
            "#12 = CARTESIAN_POINT('',(0.,0.,0.))",
            "#12 = CARTESIAN_POINT('',$)",
        ),
        (
            "NEXT_ASSEMBLY_USAGE_OCCURRENCE('3','pin','',#5,#972,$)",
            "DIRECTION('',(0.,0.,1.))",
        ),
    ] {
        assert_eq!(ASSEMBLY.matches(old).count(), 1, "{old}");
        let placement = ASSEMBLY.replace(old, new);
        for solid in ["('',#979)", "('',#42)"] {
            assert!(read(&damage(&placement, solid, "('',$)")).is_err(), "{new}");
        }
    }
}

#[test]
fn a_file_with_every_product_damaged_is_refused() {
    let pin = damage(ASSEMBLY, "('',#979)", "('',$)");
    let both = damage(&pin, "('',#42)", "('',$)");
    let error = read(&both).unwrap_err().to_string();
    assert!(
        error.contains("every product is damaged; the first is #35 plate")
            && error.contains("#41 "),
        "{error}"
    );
}

/// Every record of the file in turn: whatever is lost, the scan either refuses the file or
/// refuses exactly the damaged product, and the whole read never accepts what the scan refuses.
#[test]
fn damage_to_any_one_record() {
    let mut refused = [0; 2];
    let (mut files, mut accepted) = (0, 0);
    let source = ASSEMBLY;
    {
        let sound = read(source).unwrap();
        let mut at = source.find("DATA;").unwrap();
        while let Some(start) = source[at..].find("\n#").map(|i| at + i + 1) {
            let end = start + source[start..].find(";\n").unwrap();
            at = end;
            // Its last reference; a record without one loses its last value.
            let body = start + source[start..end].find('=').unwrap();
            let Some(from) = source[body..end].rfind(['#', ',']).map(|i| body + i + 1) else {
                continue;
            };
            let from = if source[..from].ends_with('#') {
                from - 1
            } else {
                from
            };
            let len = source[from..end]
                .find([',', ')', ' '])
                .unwrap_or(end - from);
            for new in ["$", "'x'"] {
                if len < new.len() {
                    continue;
                }
                let bad = format!("{}{new:<len$}{}", &source[..from], &source[from + len..]);
                let whole = StepFile::read(bad.as_bytes());
                let label = &bad[start..end];
                match read(&bad) {
                    Err(_) => {
                        assert!(whole.is_err(), "only the scan refuses {label}");
                        files += 1;
                    }
                    Ok(m) if m.refusals.is_empty() => {
                        let whole = whole.unwrap_or_else(|e| panic!("{label}: {e}"));
                        for (p, w) in m.products.iter().zip(&whole.parts) {
                            assert_eq!(p.faces, w.faces, "{label}");
                            assert_eq!(p.edge_count, w.edges.len() as u64, "{label}");
                        }
                        let placed = whole.parts.iter().flat_map(|w| &w.placements);
                        let scanned = m
                            .products
                            .iter()
                            .flat_map(|p| m.instances.iter().filter(move |i| i.product == p.id));
                        assert!(
                            scanned.map(|i| i.placement).eq(placed.map(|p| p.placement)),
                            "{label}"
                        );
                        accepted += 1;
                    }
                    Ok(m) => {
                        assert!(whole.is_err(), "only the scan refuses a product: {label}");
                        assert_eq!(m.refusals.len(), 1, "{label}");
                        let id = m.refusals[0].products[0].as_str();
                        let p = usize::from(id == "p1");
                        let range = [start as u64, end as u64];
                        let owns = |r: &[u64; 2]| r[0] <= range[0] && range[1] <= r[1];
                        assert!(sound.products[p].ranges.iter().any(owns), "{label}");
                        assert!(!sound.products[1 - p].ranges.iter().any(owns), "{label}");
                        assert_eq!(m.instances, sound.instances, "{label}");
                        assert_eq!(m.products[1 - p], sound.products[1 - p], "{label}");
                        refused[p] += 1;
                    }
                }
            }
        }
    }
    eprintln!(
        "plate refused {}, pin {}; files refused {files}, accepted {accepted}",
        refused[0], refused[1]
    );
    assert!(refused.iter().all(|&n| n > 100) && files > 10 && accepted > 0);
}
