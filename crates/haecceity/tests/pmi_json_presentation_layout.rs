//! Optional editor layout metadata, from the source graph rather than regenerated notation.
#![cfg(feature = "json-import")]
use haecceity::{
    json::{
        self,
        presentation::{self, Graphic, Presentation},
    },
    p21::{self, Attribute as A, Document},
    pmi::{self, PartId},
    step::read_part_definitions,
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, io::Read, path::Path};

fn load(path: &str) -> Document {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
    let bytes = std::fs::read(path).unwrap();
    let mut raw = vec![];
    flate2::read::GzDecoder::new(bytes.as_slice())
        .read_to_end(&mut raw)
        .unwrap();
    Document::parse(raw).unwrap()
}
fn mixed() -> Document {
    load("tests/fixtures/presentation/ctc01-text-filled.step.gz")
}
fn read(doc: &Document) -> (json::Semantic, Presentation) {
    let parts = read_part_definitions(doc.bytes()).unwrap();
    let native = pmi::read(doc, &parts).unwrap();
    let semantic =
        json::identify(native.parts[0].clone(), Some(&native.identifiers.parts[0])).unwrap();
    let drawn = presentation::read(doc, &native, PartId(0), &semantic).unwrap();
    presentation::validate(&serde_json::to_value(&drawn).unwrap()).unwrap();
    presentation::validate_links(&drawn, &semantic).unwrap();
    (semantic, drawn)
}
fn unique(drawn: &Presentation) -> BTreeMap<&str, &Graphic> {
    drawn
        .items
        .values()
        .flatten()
        .chain(&drawn.unlinked)
        .map(|g| (g.id.as_deref().unwrap(), g))
        .collect()
}
fn near(actual: [f64; 3], expected: [f64; 3]) {
    for i in 0..3 {
        assert!(
            (actual[i] - expected[i]).abs() < 1e-6,
            "{actual:?} != {expected:?}"
        );
    }
}

#[test]
fn shared_ctc01_derived_fixture_pins_text_and_filled_triangles() {
    let original = load("../../tests/fixtures/ap242/nist/nist_ctc_01_asme1_ap242-e1.stp.gz");
    let (_, native) = read(&original);
    let original_graphics = unique(&native);
    // NIST's actual source has tessellated glyphs, with no TEXT_LITERAL at all.
    assert_eq!(
        original_graphics
            .values()
            .map(|g| g.text.len())
            .sum::<usize>(),
        0
    );
    assert_eq!(
        original_graphics
            .values()
            .map(|g| g.triangles.len())
            .sum::<usize>(),
        2754
    );
    let doc = mixed();
    let (_, drawn) = read(&doc);
    let graphics = unique(&drawn);
    assert_eq!(graphics.len(), 24);
    assert_eq!(graphics.values().map(|g| g.text.len()).sum::<usize>(), 1);
    assert_eq!(
        graphics.values().map(|g| g.triangles.len()).sum::<usize>(),
        2754
    );
    assert!(
        haecceity::express::validate_document(&doc)
            .iter()
            .all(|v| v.id <= 4376)
    );
    let literal = graphics["step:4389"];
    assert_eq!(literal.text, ["CTC-01 editable test text"]);
    let placed = &literal.text_placements[0];
    assert_eq!(placed.text_index, Some(0));
    assert_eq!(
        placed.stroked, None,
        "the reader did not stroke this literal"
    );
    near(placed.origin, [10., 20., 30.]);
    near(placed.x_axis, [1., 0., 0.]);
    near(placed.normal, [0., -1., 0.]);
    assert_eq!(placed.height, Some(3.));
    assert_eq!(placed.alignment.as_deref(), Some("baseline left"));
    assert_eq!(placed.cell_box, Some([[0., 0.], [60., 3.]]));
    assert_eq!(literal.plane_id.as_deref(), Some("step:4391"));
    assert_eq!(drawn.planes.len(), 24);
    let saved = drawn.views.iter().find(|v| v.name == "MBD_0").unwrap();
    assert_eq!(saved.graphics.len(), 24);
    assert!(saved.graphics.iter().any(|id| id == "step:4389"));
    // #4218's Z and X are read by hand from the NIST source, not from this reader.
    near(
        saved.direction.unwrap(),
        [0.588012775519021, -0.566487095927986, 0.577350280136327],
    );
    near(
        saved.up.unwrap(),
        [-0.41578778129416627, 0.4005669318602988, 0.8164965731872372],
    );
}

#[test]
fn datum_symbols_are_keyed_to_datums_and_retain_the_feature_alias() {
    for (path, names) in [
        (
            "tests/fixtures/presentation/spindle.step.gz",
            vec!["Datum A", "Datum B"],
        ),
        (
            "../../tests/fixtures/ap242/nist/nist_ctc_01_asme1_ap242-e1.stp.gz",
            vec!["Simple Datum.1", "Simple Datum.2", "Simple Datum.3"],
        ),
    ] {
        let (semantic, drawn) = read(&load(path));
        assert_eq!(semantic.pmi.datums.len(), names.len());
        for (i, datum) in semantic.pmi.datums.iter().enumerate() {
            let datum_id = &semantic.ids["datums"][i];
            let graphics = &drawn.items[datum_id];
            assert!(graphics.iter().any(|g| names.contains(&g.name.as_str())));
            let feature_id = &semantic.ids["features"][datum.feature().unwrap().0];
            for graphic in graphics {
                assert!(drawn.items[feature_id].iter().any(|g| g.id == graphic.id));
                assert!(graphic.plane_id.is_some());
            }
        }
    }
}

#[test]
fn spindle_plane_positions_and_unoriented_draughting_group_are_source_values() {
    let (_, drawn) = read(&load("tests/fixtures/presentation/spindle.step.gz"));
    assert_eq!(drawn.planes.len(), 14);
    let plane = drawn.planes.iter().find(|p| p.id == "step:1899").unwrap();
    near(plane.origin, [16.8732, 0., 4.70608]);
    near(plane.x_axis, [1., 0., 0.]);
    near(plane.normal, [0., -1., 0.]);
    let view = drawn
        .views
        .iter()
        .find(|v| v.name == "PMI callouts")
        .unwrap();
    assert_eq!(view.graphics.len(), 14);
    assert!(
        view.direction.is_none() && view.up.is_none(),
        "no camera is invented for this model"
    );
}

#[test]
fn placeholders_keep_position_and_line_spacing_without_inventing_text_or_height() {
    let (_, drawn) = read(&load(
        "../../tests/fixtures/ap242/nist/nist_ctc_02_asme1_ap242-e2.stp.gz",
    ));
    let placeholders: Vec<_> = unique(&drawn)
        .values()
        .flat_map(|g| &g.text_placements)
        .filter(|p| p.text_index.is_none())
        .collect();
    let graphics = unique(&drawn);
    let first = graphics
        .values()
        .find(|g| g.step_ids.contains(&232))
        .unwrap();
    assert!((first.text_placements[0].line_spacing.unwrap() - 2.1).abs() < 1e-6);
    assert_eq!(placeholders.len(), 46);
    assert!(placeholders.iter().all(|p| p.height.is_none()));
    assert_eq!(
        placeholders
            .iter()
            .filter(|p| p.line_spacing == Some(0.))
            .count(),
        17
    );
    assert_eq!(
        placeholders
            .iter()
            .filter(|p| p.line_spacing.is_some_and(|n| (n - 2.1).abs() < 1e-6))
            .count(),
        29
    );
    assert_eq!(
        graphics
            .values()
            .filter(|g| g
                .unsupported
                .iter()
                .any(|why| why.contains("non-positive or unresolved placeholder line spacing")))
            .count(),
        17
    );
    assert!(
        placeholders
            .iter()
            .all(|p| p.origin.iter().all(|n| n.is_finite()))
    );
}

#[test]
fn mapped_two_dimensional_text_uses_both_mapping_frames() {
    let doc = mixed();
    let mut edit = p21::Edit::new();
    let point = |x, y| {
        p21::simple(
            "CARTESIAN_POINT",
            vec![A::String("".into()), A::List(vec![A::Real(x), A::Real(y)])],
        )
    };
    let source_point = edit.add(point(2., 3.));
    let source_x = edit.add(p21::simple(
        "DIRECTION",
        vec![
            A::String("".into()),
            A::List(vec![A::Real(0.), A::Real(1.)]),
        ],
    ));
    let source_axis = edit.add(p21::simple(
        "AXIS2_PLACEMENT_2D",
        vec![
            A::String("".into()),
            source_point.to_ref(),
            source_x.to_ref(),
        ],
    ));
    let origin_point = edit.add(point(1., 1.));
    let origin = edit.add(p21::simple(
        "AXIS2_PLACEMENT_2D",
        vec![A::String("".into()), origin_point.to_ref(), A::Unset],
    ));
    let mut literal = doc.get(4383).unwrap().clone();
    if let p21::RawEntity::Simple { attributes, .. } = &mut literal {
        attributes[2] = source_axis.to_ref();
    }
    edit.replace(4383, literal);
    let rep = edit.add(p21::simple(
        "TEXT_STRING_REPRESENTATION",
        vec![
            A::String("mapped literal".into()),
            A::List(vec![A::EntityRef(4383)]),
            A::EntityRef(4351),
        ],
    ));
    let mapping = edit.add(p21::simple(
        "REPRESENTATION_MAP",
        vec![origin.to_ref(), rep.to_ref()],
    ));
    let target_point = edit.add(p21::simple(
        "CARTESIAN_POINT",
        vec![
            A::String("".into()),
            A::List(vec![A::Real(100.), A::Real(200.), A::Real(300.)]),
        ],
    ));
    let target = edit.add(p21::simple(
        "AXIS2_PLACEMENT_3D",
        vec![
            A::String("".into()),
            target_point.to_ref(),
            A::EntityRef(4378),
            A::EntityRef(4379),
        ],
    ));
    let annotation = edit.add(p21::simple(
        "ANNOTATION_TEXT",
        vec![
            A::String("mapped literal".into()),
            mapping.to_ref(),
            target.to_ref(),
        ],
    ));
    let mut occurrence = doc.get(4388).unwrap().clone();
    if let p21::RawEntity::Simple { attributes, .. } = &mut occurrence {
        attributes[2] = annotation.to_ref();
    }
    edit.replace(4388, occurrence);
    edit.replace(
        4390,
        p21::simple(
            "PLANE",
            vec![A::String("mapped literal".into()), target.to_ref()],
        ),
    );
    let doc = Document::parse(doc.apply(&edit).unwrap().bytes).unwrap();
    let (_, drawn) = read(&doc);
    let graphics = unique(&drawn);
    let literal = &graphics["step:4389"].text_placements[0];
    near(literal.origin, [101., 200., 302.]);
    near(literal.x_axis, [0., 0., 1.]);
    near(literal.normal, [0., -1., 0.]);
    assert_eq!(literal.height, Some(3.));
}

#[test]
fn style_height_and_display_coordinates_use_the_representation_unit() {
    let doc = mixed();
    let mut edit = p21::Edit::new();
    edit.replace(
        4386,
        p21::simple(
            "TEXT_STYLE_WITH_BOX_CHARACTERISTICS",
            vec![
                A::String("".into()),
                A::EntityRef(4385),
                A::List(vec![A::Typed {
                    type_name: "BOX_HEIGHT".into(),
                    value: Box::new(A::Real(4.5)),
                }]),
            ],
        ),
    );
    edit.replace(
        4366,
        p21::Complex::new([
            p21::leaf("LENGTH_UNIT", vec![]),
            p21::leaf("NAMED_UNIT", vec![A::Derived]),
            p21::leaf(
                "SI_UNIT",
                vec![A::Enum("CENTI".into()), A::Enum("METRE".into())],
            ),
        ])
        .unwrap()
        .into_record(),
    );
    let doc = Document::parse(doc.apply(&edit).unwrap().bytes).unwrap();
    let (_, drawn) = read(&doc);
    let graphics = unique(&drawn);
    let text = &graphics["step:4389"].text_placements[0];
    near(text.origin, [100., 200., 300.]);
    assert_eq!(
        text.height,
        Some(45.),
        "style height takes precedence over the extent"
    );
    let plane = drawn.planes.iter().find(|p| p.id == "step:4391").unwrap();
    near(plane.origin, [100., 200., 300.]);
}

#[test]
fn saved_views_only_reference_their_own_graphics_once_despite_semantic_aliases() {
    let doc = mixed();
    let mut edit = p21::Edit::new();
    edit.add(p21::simple(
        "DRAUGHTING_MODEL",
        vec![
            A::String("only editable text".into()),
            A::List(vec![A::EntityRef(16), A::EntityRef(4391)]),
            A::EntityRef(4351),
        ],
    ));
    let other = edit.add(p21::simple(
        "DRAUGHTING_CALLOUT",
        vec![
            A::String("same literal in another callout".into()),
            A::List(vec![A::EntityRef(4388)]),
        ],
    ));
    edit.add(p21::simple(
        "DRAUGHTING_MODEL",
        vec![
            A::String("other graphic".into()),
            A::List(vec![other.to_ref()]),
            A::EntityRef(4351),
        ],
    ));
    let doc = Document::parse(doc.apply(&edit).unwrap().bytes).unwrap();
    let (_, drawn) = read(&doc);
    // The camera's name is MBD_0 in both models; identities include the model.
    let subset = drawn
        .views
        .iter()
        .find(|v| v.graphics == ["step:4389"])
        .unwrap();
    assert!(subset.direction.is_some() && subset.up.is_some());
    assert!(
        drawn
            .views
            .iter()
            .any(|v| v.name == "MBD_0" && v.graphics.len() == 24)
    );
    let other = drawn
        .views
        .iter()
        .find(|v| v.name == "other graphic")
        .unwrap();
    assert_eq!(other.graphics.len(), 1);
    assert_ne!(
        other.graphics, subset.graphics,
        "shared literal geometry must not leak between views"
    );
    assert_eq!(
        drawn
            .views
            .iter()
            .map(|v| &v.id)
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        drawn.views.len()
    );
}

#[test]
fn old_documents_remain_valid_and_optional_references_are_checked() {
    let (_, drawn) = read(&mixed());
    let mut value = serde_json::to_value(drawn).unwrap();
    let mut old = value.clone();
    old.as_object_mut().unwrap().remove("planes");
    old.as_object_mut().unwrap().remove("views");
    for graphic in old["items"]
        .as_object_mut()
        .unwrap()
        .values_mut()
        .flat_map(|g| g.as_array_mut().unwrap())
    {
        for key in ["id", "plane_id", "text_placements"] {
            graphic.as_object_mut().unwrap().remove(key);
        }
    }
    for graphic in old["unlinked"].as_array_mut().unwrap() {
        for key in ["id", "plane_id", "text_placements"] {
            graphic.as_object_mut().unwrap().remove(key);
        }
    }
    presentation::validate(&old).unwrap();
    let decoded: Presentation = serde_json::from_value(old.clone()).unwrap();
    assert_eq!(serde_json::to_value(decoded).unwrap(), old);
    value["views"][0]["graphics"][0] = json!("absent graphic");
    assert!(
        presentation::validate(&value)
            .unwrap_err()
            .to_string()
            .contains("unknown graphic")
    );
    let mut value: Value = serde_json::to_value(read(&mixed()).1).unwrap();
    value["unlinked"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|g| g["id"] == "step:4389")
        .unwrap()["text_placements"][0]["text_index"] = json!(99);
    assert!(
        presentation::validate(&value)
            .unwrap_err()
            .to_string()
            .contains("index out of range")
    );
}

#[cfg(feature = "presentation")]
#[test]
fn generated_text_metadata_matches_the_placed_glyph_ink() {
    use haecceity::pmi::*;
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/ties/cube.step"
    ))
    .unwrap();
    let parts = read_part_definitions(&bytes).unwrap();
    let model = {
        let mut built = PartPmi::default();
        built.features = vec![Feature::Items(vec![Anchor::Face(FaceIndex(0))])];
        built.dimensions = vec![{
            let mut built = Dimension::new(
                DimensionKind::Size {
                    feature: FeatureId(0),
                    kind: SizeKind::Thickness,
                    path: None,
                    angle: None,
                },
                DimTolerance::None,
            );
            built.nominal = Some(haecceity::pmi::Value::length(
                Decimal::parse("10.").unwrap(),
                LengthUnit::Millimetre,
            ));
            built
        }];
        built
    };
    let callout = haecceity::presentation::dimension(&model.dimensions[0]);
    let semantic = json::identify(model, None).unwrap();
    let part = haecceity::step::read_part(&bytes, &parts[0]).unwrap();
    let generated = presentation::generated(&semantic, &part).unwrap();
    let graphic = &generated.items[&semantic.ids["dimensions"][0]][0];
    let text = &graphic.text_placements[0];
    let mut ink = haecceity::geom::Bounds::empty();
    for p in graphic
        .polylines
        .iter()
        .skip(10) // Measured linear dimensions precede lettering with ten witness/arrow lines.
        .take(callout.polylines().len())
        .flatten()
    {
        ink.add(*p);
    }
    near(text.origin, ink.centre());
    assert!(text.height.unwrap() > 0.);
    assert_eq!(text.stroked, Some(true));
    let encoded = serde_json::to_value(&generated).unwrap();
    presentation::validate(&encoded).unwrap();
    assert_eq!(
        serde_json::from_value::<Presentation>(encoded).unwrap(),
        generated
    );
    assert_eq!(generated.views.len(), generated.planes.len());
    for plane in &generated.planes {
        let view = generated
            .views
            .iter()
            .find(|v| v.id == format!("{}/view", plane.id))
            .unwrap();
        near(view.direction.unwrap(), plane.normal.map(|n| -n));
        near(
            view.up.unwrap(),
            haecceity::geom::cross(plane.normal, plane.x_axis),
        );
        assert_eq!(view.graphics.len(), 1);
        assert_eq!(view.graphics[0], graphic.id.as_deref().unwrap());
    }
    assert_eq!(text.alignment.as_deref(), Some("centre"));
    assert!(
        generated
            .planes
            .iter()
            .any(|plane| Some(&plane.id) == graphic.plane_id.as_ref())
    );
}

#[test]
fn stroked_is_optional_boolean_independent_of_graphic_source() {
    let (_, drawn) = read(&mixed());
    let mut value = serde_json::to_value(drawn).unwrap();
    let literal = value["unlinked"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|g| g["id"] == "step:4389")
        .unwrap();
    literal["source"] = json!("generated");
    assert!(literal["text_placements"][0].get("stroked").is_none());
    for flag in [json!(true), json!(false)] {
        let literal = value["unlinked"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|g| g["id"] == "step:4389")
            .unwrap();
        literal["text_placements"][0]["stroked"] = flag;
        presentation::validate(&value).unwrap();
        let decoded: Presentation = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(serde_json::to_value(decoded).unwrap(), value);
    }
    let literal = value["unlinked"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|g| g["id"] == "step:4389")
        .unwrap();
    literal["text_placements"][0]["stroked"] = json!("yes");
    assert!(presentation::validate(&value).is_err());
}

// #431: a clear space beside each callout's text start, kept by the layout and read back from
// the callout's annotation placeholder alone.
const SPACE: [f64; 2] = [3.4, 2.];

fn spaced() -> pmi::write::LayoutOptions {
    pmi::write::LayoutOptions::default().with_clear_space_beside_text(SPACE)
}

/// The plate with its producer's PMI: (document, semantic, B-rep).
fn plate() -> (Document, json::Semantic, haecceity::brep::Part) {
    let doc = load("tests/fixtures/xcaf/pmi_plate.geom.step.gz");
    let defs = read_part_definitions(doc.bytes()).unwrap();
    let semantic = json::from_str(
        &std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/xcaf/pmi_plate.pmi.json"),
        )
        .unwrap(),
        &json::Anchors::read(&doc, &defs[0]),
    )
    .unwrap();
    let part = haecceity::step::read_part(doc.bytes(), &defs[0]).unwrap();
    (doc, semantic, part)
}

/// Each distinct graphic once.
fn graphics(p: &Presentation) -> Vec<&Graphic> {
    let mut out: Vec<&Graphic> = vec![];
    for g in p.items.values().flatten().chain(&p.unlinked) {
        if !out.iter().any(|o| o.id == g.id) {
            out.push(g);
        }
    }
    out
}

fn same_space(a: &presentation::ClearSpace, b: &presentation::ClearSpace, scale: f64) -> bool {
    let close = |x: f64, y: f64| (x - y).abs() <= 1e-6 * scale;
    (0..3).all(|k| {
        close(a.origin[k], b.origin[k])
            && (a.x_axis[k] - b.x_axis[k]).abs() <= 1e-6
            && (a.normal[k] - b.normal[k]).abs() <= 1e-6
    }) && close(a.width, b.width)
        && close(a.height, b.height)
}

#[test]
fn clear_space_written_by_pmi_write_and_read_back_by_json_write_is_the_generated_one() {
    let (doc, semantic, part) = plate();
    let defs = read_part_definitions(doc.bytes()).unwrap();
    let generated =
        presentation::generated_with_layout(&semantic, &part, &Presentation::default(), &spaced())
            .unwrap()
            .presentation;
    // A measured dimension's space stands beside its value text, as every other callout's
    // beside its text, and is read back from its placeholder the same way.
    let measured = |g: &Graphic| {
        g.polyline_roles
            .as_ref()
            .is_some_and(|r| r.contains(&presentation::PolylineRole::Extension))
    };
    let spaces: Vec<_> = graphics(&generated)
        .into_iter()
        .filter_map(|g| g.clear_space.clone())
        .collect();
    assert!(
        graphics(&generated)
            .iter()
            .any(|g| measured(g) && g.clear_space.is_some()),
        "no measured dimension"
    );
    assert!(spaces.len() > 3, "{} clear spaces", spaces.len());
    let scale = part.bounds().max_extent();
    // Without the request the presentation reports none, as before.
    let plain = presentation::generated(&semantic, &part).unwrap();
    assert!(graphics(&plain).iter().all(|g| g.clear_space.is_none()));

    // (a) pmi::write with the same request places each callout's placeholder at its space.
    let (edit, _) = pmi::write::write_with_layout(
        &doc,
        &defs,
        &[(PartId(0), semantic.pmi.clone())],
        pmi::write::Mode::Replace,
        pmi::write::PresentationPolicy::default(),
        &spaced(),
    )
    .unwrap();
    let written = Document::parse(doc.apply(&edit).unwrap().bytes).unwrap();
    let wdefs = read_part_definitions(written.bytes()).unwrap();
    let wread = pmi::read(&written, &wdefs).unwrap();
    let wsemantic =
        json::identify(wread.parts[0].clone(), Some(&wread.identifiers.parts[0])).unwrap();
    let back =
        presentation::read_with_layout(&written, &wread, PartId(0), &wsemantic, &spaced()).unwrap();
    let read_spaces: Vec<_> = graphics(&back)
        .into_iter()
        .filter_map(|g| g.clear_space.clone())
        .collect();
    for s in &spaces {
        assert!(
            read_spaces.iter().any(|r| same_space(s, r, scale)),
            "pmi::write: no placeholder at the generated space {s:?}"
        );
    }

    // (b) json::write with the request: each callout read back reports the space it was
    // generated with, from its placeholder alone.
    let (bytes, _) = json::write_with_layout(
        &doc,
        &defs,
        &[(PartId(0), semantic.clone())],
        pmi::write::PresentationPolicy::default(),
        &[],
        &spaced(),
    )
    .unwrap();
    let written = Document::parse(bytes).unwrap();
    let wdefs = read_part_definitions(written.bytes()).unwrap();
    let wread = pmi::read(&written, &wdefs).unwrap();
    let wsemantic =
        json::identify(wread.parts[0].clone(), Some(&wread.identifiers.parts[0])).unwrap();
    let back =
        presentation::read_with_layout(&written, &wread, PartId(0), &wsemantic, &spaced()).unwrap();
    for (id, gs) in &generated.items {
        for g in gs {
            let Some(s) = &g.clear_space else { continue };
            let read = back
                .items
                .get(id)
                .into_iter()
                .flatten()
                .find_map(|r| r.clear_space.as_ref().filter(|r| same_space(s, r, scale)));
            let r = read.unwrap_or_else(|| panic!("{id} {}: space not read back {s:?}", g.name));
            assert!(r.clear || !s.clear, "{id} {}: read back not clear", g.name);
        }
    }
    // Read back by form with the same options, the written callouts match the layout they were
    // written with: their polyline roles come back (never stored in a file), as do the spaces.
    let shape = haecceity::step::read_part(written.bytes(), &wdefs[0]).unwrap();
    let formed = presentation::read_with_form_and_layout(
        &written,
        &wread,
        PartId(0),
        &wsemantic,
        &shape,
        &spaced(),
    )
    .unwrap();
    let roled = graphics(&formed)
        .into_iter()
        .filter(|g| g.polyline_roles.is_some())
        .count();
    assert!(roled > 0, "no written callout matched by form");
    assert_eq!(
        graphics(&formed)
            .into_iter()
            .filter(|g| g.clear_space.is_some())
            .count(),
        graphics(&back)
            .into_iter()
            .filter(|g| g.clear_space.is_some())
            .count()
    );
}

#[test]
fn clear_spaces_touch_their_own_callout_and_nothing_else_enters_them() {
    let mut checked = 0;
    let parts: Vec<(json::Semantic, haecceity::brep::Part)> = {
        let (_, semantic, part) = plate();
        let doc = load("../../tests/fixtures/ap242/nist/nist_ctc_01_asme1_ap242-e1.stp.gz");
        let defs = read_part_definitions(doc.bytes()).unwrap();
        let read = pmi::read(&doc, &defs).unwrap();
        let ctc = json::identify(read.parts[0].clone(), None).unwrap();
        let ctc_part = haecceity::step::read_part(doc.bytes(), &defs[0]).unwrap();
        vec![(semantic, part), (ctc, ctc_part)]
    };
    for (semantic, part) in &parts {
        // Drawn in by the caller, the space stays free beside the label.
        let p = presentation::generated_with_layout(
            semantic,
            part,
            &Presentation::default(),
            &spaced().drawing_in_clear_space(),
        )
        .unwrap()
        .presentation;
        let all = graphics(&p);
        for g in &all {
            let Some(s) = g.clear_space.as_ref().filter(|s| s.clear) else {
                continue;
            };
            checked += 1;
            let h = s.height / SPACE[1];
            let n = s.normal;
            let x = s.x_axis;
            let up = cross(n, x);
            let flat = |q: [f64; 3]| {
                let d = sub(q, s.origin);
                [dot(d, x), dot(d, up), dot(d, n)]
            };
            // Inside the space's interior, seen in its plane, for a segment in that plane.
            let enters = |a: [f64; 3], b: [f64; 3]| -> bool {
                let (a, b) = (flat(a), flat(b));
                if a[2].abs() > 0.5 * h || b[2].abs() > 0.5 * h {
                    return false;
                }
                let e = 1e-6 * h;
                // Clip the segment to -width < u < 0, 0 < v < height.
                let (mut t0, mut t1) = (0f64, 1f64);
                for (k, lo, hi) in [(0, -s.width + e, -e), (1, e, s.height - e)] {
                    let d = b[k] - a[k];
                    if d.abs() < 1e-15 {
                        if a[k] <= lo || a[k] >= hi {
                            return false;
                        }
                    } else {
                        let (p, q) = ((lo - a[k]) / d, (hi - a[k]) / d);
                        t0 = t0.max(p.min(q));
                        t1 = t1.min(p.max(q));
                    }
                }
                t0 < t1
            };
            let roles = g.polyline_roles.clone().unwrap_or_default();
            let measured = roles.contains(&presentation::PolylineRole::Extension);
            // Its own text or frame stands against the space's start edge.
            let mut own = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY];
            for (i, line) in g.polylines.iter().enumerate() {
                let role = roles.get(i);
                if matches!(
                    role,
                    Some(
                        presentation::PolylineRole::Leader
                            | presentation::PolylineRole::Extension
                            | presentation::PolylineRole::Dimension
                    )
                ) {
                    // Its own leader, extension and dimension lines do not cross it.
                    if role == Some(&presentation::PolylineRole::Leader) || measured {
                        for w in line.windows(2) {
                            assert!(!enters(w[0], w[1]), "{}: own {role:?} crosses", g.name);
                        }
                    }
                    continue;
                }
                for &q in line {
                    let f = flat(q);
                    own = [own[0].min(f[0]), own[1].min(f[1]), own[2].max(f[1])];
                }
                for w in line.windows(2) {
                    assert!(!enters(w[0], w[1]), "{}: own ink inside its space", g.name);
                }
            }
            assert!(
                own[0] >= -1e-6 * h && own[0] <= 0.7 * h,
                "{}: space {} from its text",
                g.name,
                own[0]
            );
            assert!(
                own[1] < s.height && own[2] > 0.,
                "{}: beside its text",
                g.name
            );
            for other in &all {
                // In the space's plane: parallel planes only.
                let parallel = p
                    .planes
                    .iter()
                    .find(|q| Some(&q.id) == other.plane_id.as_ref())
                    .is_some_and(|q| dot(q.normal, n).abs() > 1. - 1e-6);
                if other.id == g.id || !parallel {
                    continue;
                }
                for line in &other.polylines {
                    for w in line.windows(2) {
                        assert!(
                            !enters(w[0], w[1]),
                            "{}'s space entered by {}",
                            g.name,
                            other.name
                        );
                    }
                }
                if let Some(o) = &other.clear_space
                    && dot(o.normal, n).abs() > 1. - 1e-6
                {
                    let up = cross(o.normal, o.x_axis);
                    let back = add(o.origin, scale(o.x_axis, -o.width));
                    let c = [
                        o.origin,
                        back,
                        add(back, scale(up, o.height)),
                        add(o.origin, scale(up, o.height)),
                    ];
                    let inside = (0..4).any(|i| enters(c[i], c[(i + 1) % 4]))
                        || enters(c[0], c[2])
                        || enters(c[1], c[3]);
                    assert!(!inside, "{}'s space overlaps {}'s", g.name, other.name);
                }
            }
        }
    }
    assert!(checked > 10, "{checked} clear spaces checked");
}

#[test]
fn without_drawing_in_its_space_a_label_stands_centred_in_its_slot() {
    let (_, semantic, part) = plate();
    let laid = |o: pmi::write::LayoutOptions| {
        presentation::generated_with_layout(&semantic, &part, &Presentation::default(), &o)
            .unwrap()
            .presentation
    };
    let centred = laid(spaced());
    let beside = laid(spaced().drawing_in_clear_space());
    let extent = part.bounds().max_extent();
    let close = |a: [f64; 3], b: [f64; 3]| (0..3).all(|k| (a[k] - b[k]).abs() <= 1e-6 * extent);
    let mut moved = 0;
    for (c, b) in graphics(&centred).into_iter().zip(graphics(&beside)) {
        assert_eq!(c.id, b.id);
        let (Some(cs), Some(bs)) = (&c.clear_space, &b.clear_space) else {
            assert_eq!(c.polylines, b.polylines, "{}", c.name);
            continue;
        };
        // One layout: the same slot either way.
        assert!(same_space(cs, bs, extent) && !bs.centred, "{}", c.name);
        if !cs.centred {
            assert_eq!(c.polylines, b.polylines, "{}", c.name);
            continue;
        }
        moved += 1;
        let shift = scale(cs.x_axis, -cs.width / 2.);
        let along = |q: [f64; 3]| dot(sub(q, cs.origin), cs.x_axis);
        let roles = c.polyline_roles.clone().unwrap();
        let last = c.polylines.len() - 1;
        let (mut label, mut slot) = ([f64::INFINITY, f64::NEG_INFINITY], -cs.width);
        for (i, (cl, bl)) in c.polylines.iter().zip(&b.polylines).enumerate() {
            if i == last && roles[i] == presentation::PolylineRole::Leader {
                // From the same point on the feature to the same point of the moved label.
                assert!(close(cl[0], bl[0]), "{}: leader start", c.name);
                assert!(
                    close(*cl.last().unwrap(), add(*bl.last().unwrap(), shift)),
                    "{}: leader end",
                    c.name
                );
                continue;
            }
            let translated =
                cl.len() == bl.len() && cl.iter().zip(bl).all(|(p, q)| close(*p, add(*q, shift)));
            // A measured dimension's extension and dimension lines (with its arrows) stay.
            let stays = matches!(
                roles[i],
                presentation::PolylineRole::Symbol
                    | presentation::PolylineRole::Extension
                    | presentation::PolylineRole::Dimension
            );
            assert!(
                translated || (stays && cl == bl),
                "{}: line {i} ({:?}) not moved with its label",
                c.name,
                roles[i]
            );
            if translated {
                for (&p, &q) in cl.iter().zip(bl) {
                    label = [label[0].min(along(p)), label[1].max(along(p))];
                    slot = slot.max(along(q));
                }
            }
        }
        // The slot runs from the space's far edge to the label's end beside it; the centred
        // label's ink is centred in it, but for the text's own lead-in at its start.
        let lead = label[0] + 0.5 * cs.width;
        assert!(lead >= -1e-6 * extent, "{}: label before its slot", c.name);
        let spare = [label[0] + cs.width, slot - label[1]];
        assert!(
            (spare[0] - lead - spare[1]).abs() <= 1e-6 * extent,
            "{}: spare {spare:?}, lead {lead}",
            c.name
        );
    }
    assert!(moved > 3, "{moved} labels centred");
}

#[test]
fn a_centred_file_read_back_finds_its_slot() {
    let (doc, semantic, part) = plate();
    let defs = read_part_definitions(doc.bytes()).unwrap();
    let extent = part.bounds().max_extent();
    for options in [spaced(), spaced().drawing_in_clear_space()] {
        let generated = presentation::generated_with_layout(
            &semantic,
            &part,
            &Presentation::default(),
            &options,
        )
        .unwrap()
        .presentation;
        let (bytes, _) = json::write_with_layout(
            &doc,
            &defs,
            &[(PartId(0), semantic.clone())],
            pmi::write::PresentationPolicy::default(),
            &[],
            &options,
        )
        .unwrap();
        let written = Document::parse(bytes).unwrap();
        let wdefs = read_part_definitions(written.bytes()).unwrap();
        let wread = pmi::read(&written, &wdefs).unwrap();
        let wsemantic =
            json::identify(wread.parts[0].clone(), Some(&wread.identifiers.parts[0])).unwrap();
        let back =
            presentation::read_with_layout(&written, &wread, PartId(0), &wsemantic, &options)
                .unwrap();
        let mut centred = 0;
        for (id, gs) in &generated.items {
            for g in gs {
                let Some(s) = &g.clear_space else { continue };
                let r = back
                    .items
                    .get(id)
                    .into_iter()
                    .flatten()
                    .find_map(|r| r.clear_space.as_ref().filter(|r| same_space(s, r, extent)))
                    .unwrap_or_else(|| panic!("{id} {}: slot not read back {s:?}", g.name));
                assert_eq!(r.centred, s.centred, "{id} {}", g.name);
                assert!(r.clear || !s.clear, "{id} {}: read back not clear", g.name);
                centred += usize::from(r.centred);
            }
        }
        assert_eq!(
            centred > 3,
            !options.draws_in_clear_space,
            "{centred} centred"
        );
    }
}

#[test]
fn a_measured_dimensions_space_touches_its_value_text_and_reads_back() {
    let (doc, semantic, part) = plate();
    let defs = read_part_definitions(doc.bytes()).unwrap();
    let extent = part.bounds().max_extent();
    for options in [spaced(), spaced().drawing_in_clear_space()] {
        let generated = presentation::generated_with_layout(
            &semantic,
            &part,
            &Presentation::default(),
            &options,
        )
        .unwrap()
        .presentation;
        let (bytes, _) = json::write_with_layout(
            &doc,
            &defs,
            &[(PartId(0), semantic.clone())],
            pmi::write::PresentationPolicy::default(),
            &[],
            &options,
        )
        .unwrap();
        let written = Document::parse(bytes).unwrap();
        let wdefs = read_part_definitions(written.bytes()).unwrap();
        let wread = pmi::read(&written, &wdefs).unwrap();
        let wsemantic =
            json::identify(wread.parts[0].clone(), Some(&wread.identifiers.parts[0])).unwrap();
        let back =
            presentation::read_with_layout(&written, &wread, PartId(0), &wsemantic, &options)
                .unwrap();
        let mut measured = 0;
        for (id, gs) in &generated.items {
            for g in gs {
                let roles = g.polyline_roles.clone().unwrap_or_default();
                let Some(s) = g
                    .clear_space
                    .as_ref()
                    .filter(|_| roles.contains(&presentation::PolylineRole::Extension))
                else {
                    continue;
                };
                measured += 1;
                let h = s.height / SPACE[1];
                assert_eq!(s.centred, !options.draws_in_clear_space, "{}", g.name);
                // The value text (in its frame, a basic dimension's) starts at the space's start
                // edge, or half the space's width back into it when centred in its slot, and
                // stands level with the space.
                let up = cross(s.normal, s.x_axis);
                let (mut u, mut v) = (f64::INFINITY, f64::INFINITY);
                for (line, role) in g.polylines.iter().zip(&roles) {
                    if matches!(
                        role,
                        presentation::PolylineRole::Text | presentation::PolylineRole::Frame
                    ) {
                        for &q in line {
                            u = u.min(dot(sub(q, s.origin), s.x_axis));
                            v = v.min(dot(sub(q, s.origin), up));
                        }
                    }
                }
                let lead = u + if s.centred { s.width / 2. } else { 0. };
                assert!(
                    lead >= -1e-6 * h && lead <= 0.7 * h,
                    "{}: value text {lead} from its space",
                    g.name
                );
                assert!(v > -1e-6 * h && v < s.height, "{}: not level", g.name);
                // Read back from its placeholder alone, the same space.
                assert!(
                    back.items.get(id).into_iter().flatten().any(|r| r
                        .clear_space
                        .as_ref()
                        .is_some_and(|r| same_space(s, r, extent) && r.centred == s.centred)),
                    "{id} {}: space not read back",
                    g.name
                );
            }
        }
        assert!(measured > 1, "{measured} measured dimensions");
    }
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn scale(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Thread-callout fixture `name` with its PMI: (document, semantic).
fn thread_part(name: &str) -> (Document, json::Semantic) {
    let doc = load(&format!(
        "tests/fixtures/presentation/thread-callouts/{name}.step.gz"
    ));
    let defs = read_part_definitions(doc.bytes()).unwrap();
    let mut text = String::new();
    flate2::read::GzDecoder::new(
        std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
            "tests/fixtures/presentation/thread-callouts/{name}.step.pmi.json.gz"
        )))
        .unwrap()
        .as_slice(),
    )
    .read_to_string(&mut text)
    .unwrap();
    let semantic = json::from_str(&text, &json::Anchors::read(&doc, &defs[0])).unwrap();
    (doc, semantic)
}

/// #518: a space's `clear` is the same laid out before a save and read back from the file
/// written (`read_with_layout`), on the GRM parts (the thumbwheel among them) and the plate,
/// with the label centred or beside its space: placed at a spot clear of the part and the
/// other graphics, or not. Spaces over the part's own edges read not clear both ways.
#[test]
fn clear_flags_agree_between_layout_and_read_back() {
    let mut cases: Vec<(Document, json::Semantic)> = [
        "GRM-01_shank",
        "GRM-02_shaft",
        "GRM-03_thumbwheel_drive_screw",
        "GRM-04_drive_plate",
        "GRM-05_depth_lock_bolt",
        "GRM-06_blade_retainer",
        "GRM-07_blade",
    ]
    .into_iter()
    .map(thread_part)
    .collect();
    let (doc, semantic, _) = plate();
    cases.push((doc, semantic));
    let mut over_part = 0;
    for (doc, semantic) in cases {
        let defs = read_part_definitions(doc.bytes()).unwrap();
        let part = haecceity::step::read_part(doc.bytes(), &defs[0]).unwrap();
        let scale = part.bounds().max_extent();
        for options in [spaced(), spaced().drawing_in_clear_space()] {
            let laid = presentation::generated_with_layout(
                &semantic,
                &part,
                &Presentation::default(),
                &options,
            )
            .unwrap()
            .presentation;
            let (bytes, _) = json::write_with_layout(
                &doc,
                &defs,
                &[(PartId(0), semantic.clone())],
                pmi::write::PresentationPolicy::default(),
                &[],
                &options,
            )
            .unwrap();
            let written = Document::parse(bytes).unwrap();
            let wdefs = read_part_definitions(written.bytes()).unwrap();
            let wread = pmi::read(&written, &wdefs).unwrap();
            let wsemantic =
                json::identify(wread.parts[0].clone(), Some(&wread.identifiers.parts[0])).unwrap();
            let back =
                presentation::read_with_layout(&written, &wread, PartId(0), &wsemantic, &options)
                    .unwrap();
            let read = graphics(&back);
            let mut spaces = 0;
            for g in graphics(&laid) {
                let Some(s) = &g.clear_space else { continue };
                spaces += 1;
                let r = read
                    .iter()
                    .find_map(|r| r.clear_space.as_ref().filter(|r| same_space(s, r, scale)))
                    .unwrap_or_else(|| panic!("{}: space not read back {s:?}", g.name));
                assert_eq!(s.clear, r.clear, "{}: clear laid out vs read back", g.name);
                // A hole's stack straddles its face site, inside the part already, and is
                // never kept off the part's edges (#403); others over them are not clear.
                if crosses_edges(s, &part) && !s.clear && !r.clear {
                    over_part += 1;
                }
            }
            assert!(spaces > 3, "{spaces} clear spaces");
        }
    }
    assert!(over_part > 0, "no space over the part's edges");
}

/// Whether one of the part's edges, seen along the space's normal, crosses its interior.
fn crosses_edges(s: &presentation::ClearSpace, part: &haecceity::brep::Part) -> bool {
    let (x, n) = (s.x_axis, s.normal);
    let up = cross(n, x);
    let flat = |q: [f64; 3]| {
        let d = sub(q, s.origin);
        [dot(d, x), dot(d, up)]
    };
    let e = 1e-6 * s.height;
    part.edges.iter().any(|edge| {
        let points = if edge.samples.len() >= 2 {
            edge.samples.clone()
        } else {
            vec![edge.start, edge.end]
        };
        points.windows(2).any(|w| {
            let (a, b) = (flat(w[0]), flat(w[1]));
            let (mut t0, mut t1) = (0f64, 1f64);
            for (k, lo, hi) in [(0, -s.width + e, -e), (1, e, s.height - e)] {
                let d = b[k] - a[k];
                if d.abs() < 1e-15 {
                    if a[k] <= lo || a[k] >= hi {
                        return false;
                    }
                } else {
                    let (p, q) = ((lo - a[k]) / d, (hi - a[k]) / d);
                    t0 = t0.max(p.min(q));
                    t1 = t1.min(p.max(q));
                }
            }
            t0 < t1
        })
    })
}
