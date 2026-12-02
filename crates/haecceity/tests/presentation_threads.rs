#![cfg(all(feature = "presentation", feature = "json-import"))]
use haecceity::{
    geom::{self, V3},
    json::{
        self,
        presentation::{self, Graphic, Presentation},
    },
    p21::Document,
    pmi::{self, PartId},
    presentation as notation, step,
};
use std::{
    collections::BTreeSet,
    io::Read,
    path::{Path, PathBuf},
};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/presentation")
}
fn bytes(path: &Path) -> Vec<u8> {
    let raw = std::fs::read(path).unwrap();
    if path.extension().is_some_and(|e| e == "gz") {
        let mut b = vec![];
        flate2::read::GzDecoder::new(raw.as_slice())
            .read_to_end(&mut b)
            .unwrap();
        b
    } else {
        raw
    }
}
fn cases() -> Vec<(PathBuf, Option<PathBuf>)> {
    let mut cases = std::fs::read_dir(root().join("thread-callouts"))
        .unwrap()
        .map(|p| p.unwrap().path())
        .filter(|p| {
            p.to_string_lossy().contains("GRM-") && p.to_string_lossy().ends_with(".step.gz")
        })
        .map(|p| {
            let semantic = p.with_file_name(format!(
                "{}.pmi.json.gz",
                p.file_name()
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .trim_end_matches(".gz")
            ));
            (p, Some(semantic))
        })
        .collect::<Vec<_>>();
    cases.sort();
    cases.extend([
        (
            root().join("thread-callouts/GRM-01_shank.step.gz"),
            Some(root().join("thread-callouts/shank-editor.pmi.json.gz")),
        ),
        (root().join("spindle-q137.step.gz"), None),
        (
            root()
                .join("../../../../../tests/fixtures/ap242/nist/nist_ctc_01_asme1_ap242-e1.stp.gz"),
            None,
        ),
        (
            root().join("../../../../../tests/fixtures/ap242/presentation-placement/plate.step.gz"),
            None,
        ),
        (
            root().join("../xcaf/pmi_plate.geom.step.gz"),
            Some(root().join("../xcaf/pmi_plate.pmi.json")),
        ),
        (
            root().join("thread-callouts/spindle_pmi_before.step.gz"),
            None,
        ),
        (
            root().join("thread-callouts/spindle_pmi_after.step.gz"),
            None,
        ),
    ]);
    cases
}

// Explicit exclusions: these describe identity/support or relationships, not ink.
// Attributes with drawing wording are NOT excluded: the notes compiler binds them.
const NO_DRAWING_FORM: &[(&str, &str)] = &[
    (
        "features",
        "shape support/group; requirement graphics can alias these",
    ),
    (
        "geometry",
        "supplemental geometric support, not a requirement",
    ),
    (
        "derived_geometry",
        "construction/support definition, not a requirement",
    ),
    (
        "tolerance_relations",
        "relationship between drawn control frames",
    ),
];
const NON_DRAWN_ATTRIBUTES: &[(&str, &str)] = &[
    ("pmi-assist answers", "legacy interview resume state"),
    ("specify answers", "interview resume state"),
    ("specify original", "original source provenance"),
    ("specify pmi origin", "requirement provenance"),
    (
        "specify dimension plan",
        "planner quantity identity/support",
    ),
    (
        "specify characteristic numbers",
        "inspection-number registry",
    ),
    (
        "thread manufacturing",
        "pitch/depth are incorporated in the thread callout; drilling parameters are not independent drawing requirements",
    ),
    ("Modeled By", "CAD author metadata"),
    ("CAGE Code", "organization identifier"),
    ("Company", "CAD organization metadata"),
    ("", "opaque CAD presentation payload, not drawing prose"),
];
fn coverage(name: &str, semantic: &json::Semantic, scene: &Presentation) {
    let mut total = 0;
    let mut drawn = 0;
    for (kind, ids) in &semantic.ids {
        for (i, id) in ids.iter().enumerate() {
            total += 1;
            if scene.items.get(id).is_some_and(|g| !g.is_empty()) {
                drawn += 1;
                continue;
            }
            if kind == "attributes" {
                let a = &semantic.pmi.attributes[i];
                assert!(
                    NON_DRAWN_ATTRIBUTES.iter().any(|(name, _)| *name == a.name),
                    "{name}: undrawn attribute {} {id}",
                    a.name
                );
                continue;
            }
            assert!(
                NO_DRAWING_FORM.iter().any(|(k, _)| *k == kind),
                "{name}: missing {kind}: {id}"
            );
        }
    }
    if semantic.pmi.material.is_some() {
        assert!(
            scene
                .items
                .values()
                .flatten()
                .chain(&scene.unlinked)
                .any(|g| g
                    .text
                    .iter()
                    .any(|s| s.to_ascii_lowercase().contains("material")))
        );
    }
    println!("{name}: {drawn}/{total} drawn; all drawing forms covered");
}

// Fit actual stroke vertices to a font run, in the FILE'S stated plane. This
// detects reversed advance/up independently; it is not an axes-only assertion.
fn stroke_fit(g: &Graphic, plane: &presentation::Plane, text: &str) -> Option<(f64, f64, V3)> {
    let ink = notation::font().text(text, 3.);
    fit_lines(g, plane, &ink.lines).map(|(_, x, y, o)| (x, y, o))
}
/// The first run of consecutive polylines of `g` that is `local` under an orthonormal fit
/// (equal scales) in the plane: `(index, advance scale, up scale, origin of local (0, 0))`.
fn fit_lines(
    g: &Graphic,
    plane: &presentation::Plane,
    local: &[Vec<[f64; 2]>],
) -> Option<(usize, f64, f64, V3)> {
    if local.is_empty() {
        return None;
    }
    let up = geom::cross(plane.normal, plane.x_axis);
    for (start, lines) in g.polylines.windows(local.len()).enumerate() {
        if lines.iter().zip(local).any(|(a, b)| a.len() != b.len()) {
            continue;
        }
        let points = lines
            .iter()
            .flatten()
            .zip(local.iter().flatten())
            .collect::<Vec<_>>();
        let n = points.len() as f64;
        let mean = points
            .iter()
            .fold([0.; 3], |s, (p, _)| geom::add(s, **p))
            .map(|v| v / n);
        let mid = [0, 1].map(|k| points.iter().map(|(_, q)| q[k]).sum::<f64>() / n);
        let axes = [plane.x_axis, up];
        let scales = [0, 1].map(|k| {
            let variance = points
                .iter()
                .map(|(_, q)| (q[k] - mid[k]).powi(2))
                .sum::<f64>();
            if variance < 1e-10 {
                return 0.;
            }
            points
                .iter()
                .map(|(p, q)| (q[k] - mid[k]) * geom::dot(geom::sub(**p, mean), axes[k]))
                .sum::<f64>()
                / variance
        });
        if scales[0].abs() < 1e-8 || (scales[0].abs() - scales[1].abs()).abs() > 1e-5 {
            continue;
        }
        let origin = geom::sub(
            mean,
            geom::add(
                geom::scale(axes[0], mid[0] * scales[0]),
                geom::scale(axes[1], mid[1] * scales[1]),
            ),
        );
        if points.iter().all(|(p, q)| {
            geom::dist(
                **p,
                geom::add(
                    origin,
                    geom::add(
                        geom::scale(axes[0], q[0] * scales[0]),
                        geom::scale(axes[1], q[1] * scales[1]),
                    ),
                ),
            ) < 3e-6
        }) {
            return Some((start, scales[0], scales[1], origin));
        }
    }
    None
}

/// A tolerance or datum frame draws its text as geometry (`letters` is empty), so check the
/// frame lines and the text ink of the expected callout, fitted separately to the graphic:
/// neither mirrored, one scale, text roles on the text, and each text placement and height
/// where the callout's runs put them. Returns whether the graphic held the callout.
fn check_frame_ink(
    label: &str,
    g: &Graphic,
    plane: &presentation::Plane,
    c: &notation::Callout,
) -> bool {
    let all = c.polylines();
    let (frame, ink) = all.split_at(c.frame_strokes);
    let (Some((fi, fx, fy, _)), Some((ti, tx, ty, origin))) =
        (fit_lines(g, plane, frame), fit_lines(g, plane, ink))
    else {
        return false;
    };
    assert!(
        fx > 0. && fy > 0. && tx > 0. && ty > 0.,
        "{label}: mirrored frame or text"
    );
    assert!(
        (fx - tx).abs() < 1e-4 * fx && (fy - ty).abs() < 1e-4 * fy,
        "{label}: text scale differs from the frame's: frame {fx} {fy} text {tx} {ty} at {ti} frame at {fi}"
    );
    assert_eq!(
        ti,
        fi + frame.len(),
        "{label}: text does not follow the frame"
    );
    if let Some(roles) = &g.polyline_roles {
        assert!(
            roles[fi..ti]
                .iter()
                .all(|r| *r == presentation::PolylineRole::Frame),
            "{label}"
        );
        assert!(
            roles[ti..ti + ink.len()]
                .iter()
                .all(|r| *r == presentation::PolylineRole::Text),
            "{label}"
        );
    }
    let up = geom::cross(plane.normal, plane.x_axis);
    for p in &g.text_placements {
        let Some(i) = p.text_index else { continue };
        let run = &c.runs[i];
        let expected = geom::add(
            origin,
            geom::add(
                geom::scale(plane.x_axis, run.at[0] * tx),
                geom::scale(up, run.at[1] * ty),
            ),
        );
        assert!(
            geom::dist(expected, p.origin) < 3e-6,
            "{label}: placement of {:?} is off the text ink",
            run.text
        );
        assert_eq!(run.size, notation::gdt::TEXT_HEIGHT);
        assert!(
            (p.height.unwrap() - run.size * tx).abs() < 3e-6,
            "{label}: height of {:?}",
            run.text
        );
    }
    true
}
fn callout(kind: &str, i: usize, p: &pmi::PartPmi) -> Option<notation::Callout> {
    match kind {
        "dimensions" => Some(notation::dimension(&p.dimensions[i])),
        "tolerances" => Some(notation::tolerance(&p.tolerances[i], p)),
        "datums" => Some(notation::datum(p.datums[i].label().as_str())),
        "threads" => Some(notation::thread(&p.threads[i], p)),
        _ => None,
    }
}
#[test]
fn all_drawing_forms_have_graphics_and_glyphs_agree_with_planes() {
    for (path, companion) in cases() {
        let name = path.file_name().unwrap().to_str().unwrap();
        let doc = Document::parse(bytes(&path)).unwrap();
        let defs = step::read_part_definitions(doc.bytes()).unwrap();
        let read = pmi::read(&doc, &defs).unwrap();
        let semantic = if let Some(c) = companion {
            json::from_str(
                std::str::from_utf8(&bytes(&c)).unwrap(),
                &json::Anchors::read(&doc, &defs[0]),
            )
            .unwrap()
        } else {
            json::identify(read.parts[0].clone(), Some(&read.identifiers.parts[0])).unwrap()
        };
        let part = step::read_part(doc.bytes(), &defs[0]).unwrap();
        let generated = presentation::generated(&semantic, &part).unwrap();
        coverage(name, &semantic, &generated);
        clear_callouts(name, &generated);
        glyph_placements(name, &generated);
        for (i, t) in semantic.pmi.threads.iter().enumerate() {
            let g = &generated.items[&semantic.ids["threads"][i]][0];
            let (near, bound) = nearest_clear(&part, &semantic.pmi, t.feature, g, &generated);
            assert!(
                near <= bound,
                "{name}: thread too far from feature: {} {near} > {bound}",
                g.name
            );
        }
        presentation::validate(&serde_json::to_value(&generated).unwrap()).unwrap();
        let saved = presentation::read(&doc, &read, PartId(0), &semantic).unwrap();
        let mut checked = BTreeSet::new();
        let mut file_checked = BTreeSet::new();
        let (mut frames, mut saved_frames) = (0, 0);
        for (kind, ids) in &semantic.ids {
            for (i, id) in ids.iter().enumerate() {
                for g in generated.items.get(id).into_iter().flatten() {
                    if !checked.insert(g.id.clone()) {
                        continue;
                    }
                    assert_eq!(g.polylines.len(), g.polyline_roles.as_ref().unwrap().len());
                    if kind == "tolerances" {
                        let c = notation::tolerance(&semantic.pmi.tolerances[i], &semantic.pmi);
                        let roles = g.polyline_roles.as_ref().unwrap();
                        // Replacing whole cell strings must also remove their ISO
                        // glyph strokes, while keeping frame and standalone rings.
                        assert_eq!(
                            roles
                                .iter()
                                .filter(|r| **r == presentation::PolylineRole::Frame)
                                .count(),
                            c.frame_strokes
                        );
                        assert_eq!(
                            roles
                                .iter()
                                .filter(|r| **r == presentation::PolylineRole::Symbol)
                                .count(),
                            usize::from(c.leader_rings)
                        );
                        assert_eq!(
                            roles
                                .iter()
                                .filter(|r| **r == presentation::PolylineRole::Text)
                                .count(),
                            c.polylines().len() - c.frame_strokes
                        );
                    }
                    let plane = generated
                        .planes
                        .iter()
                        .find(|p| Some(&p.id) == g.plane_id.as_ref())
                        .unwrap();
                    for text in &g.text_placements {
                        assert_eq!(text.x_axis, plane.x_axis);
                        assert_eq!(text.normal, plane.normal);
                        let b = text.cell_box.unwrap();
                        assert!(b[0][0] <= 0. && b[1][0] >= 0. && b[0][1] <= 0. && b[1][1] >= 0.);
                    }
                    if let Some(c) = callout(kind, i, &semantic.pmi) {
                        if c.frame_strokes > 0 && matches!(kind.as_str(), "tolerances" | "datums") {
                            assert!(
                                check_frame_ink(
                                    &format!("{name}: generated {}", g.name),
                                    g,
                                    plane,
                                    &c
                                ),
                                "{name}: generated {} does not hold its frame and text",
                                g.name
                            );
                            frames += 1;
                        }
                        for t in &c.letters {
                            if notation::text_width(&t.text, 3.) == 0. {
                                continue;
                            }
                            let (x, y, _) = stroke_fit(g, plane, &t.text).unwrap_or_else(|| {
                                panic!("{name}: cannot fit generated {}", t.text)
                            });
                            assert!(x > 0. && y > 0., "{name}: reversed generated {}", g.name);
                        }
                    }
                }
                if let Some(c) = callout(kind, i, &semantic.pmi) {
                    for g in saved.items.get(id).into_iter().flatten() {
                        let Some(plane) = saved
                            .planes
                            .iter()
                            .find(|p| Some(&p.id) == g.plane_id.as_ref())
                        else {
                            continue;
                        };
                        if c.frame_strokes > 0
                            && matches!(kind.as_str(), "tolerances" | "datums")
                            && check_frame_ink(
                                &format!("FILE DATA MISMATCH {name} {:?} {}", g.id, g.name),
                                g,
                                plane,
                                &c,
                            )
                        {
                            file_checked.insert(g.id.clone());
                            saved_frames += 1;
                        }
                        for t in &c.letters {
                            if let Some((x, y, _)) = stroke_fit(g, plane, &t.text) {
                                file_checked.insert(g.id.clone());
                                assert!(
                                    x > 0. && y > 0.,
                                    "FILE DATA MISMATCH {name} {:?} {}: advance={x} up={y}, plane={plane:?}",
                                    g.id,
                                    g.name
                                );
                            }
                        }
                    }
                }
            }
        }
        // Graphic-only notes may have no semantic link. Inspect their own
        // readable names as well; NIST's filled CAD-font triangles have no
        // single-stroke font run to fit and are not stroked glyphs.
        for g in saved.items.values().flatten().chain(&saved.unlinked) {
            let Some(plane) = saved
                .planes
                .iter()
                .find(|p| Some(&p.id) == g.plane_id.as_ref())
            else {
                continue;
            };
            let title = (g.name == "General notes").then_some("GENERAL NOTES");
            for line in g.name.lines().chain(title) {
                if let Some((x, y, _)) = stroke_fit(g, plane, line) {
                    assert!(
                        x > 0. && y > 0.,
                        "{name}: reversed source glyphs in {:?}",
                        g.id
                    );
                    file_checked.insert(g.id.clone());
                }
            }
        }
        let drawn = semantic.ids.get("tolerances").map_or(0, Vec::len)
            + semantic.ids.get("datums").map_or(0, Vec::len);
        println!("{name}: {frames} generated and {saved_frames} saved frames fitted of {drawn}");
        assert!(
            frames > 0 || drawn == 0,
            "{name}: no generated frame was fitted"
        );
        // The written STEP's own presentation, read back: frames and text as stored.
        let (edit, _) = pmi::write(
            &doc,
            &defs,
            &[(PartId(0), semantic.pmi.clone())],
            pmi::write::Mode::Replace,
            pmi::write::PresentationPolicy::RemovePresentation,
        )
        .unwrap_or_else(|e| panic!("{name}: {e}"));
        let written = Document::parse(doc.apply(&edit).unwrap().bytes).unwrap();
        let written_defs = step::read_part_definitions(written.bytes()).unwrap();
        let written_read = pmi::read(&written, &written_defs).unwrap();
        let written_semantic = json::identify(
            written_read.parts[0].clone(),
            Some(&written_read.identifiers.parts[0]),
        )
        .unwrap();
        let file =
            presentation::read(&written, &written_read, PartId(0), &written_semantic).unwrap();
        let mut written_frames = 0;
        for kind in ["tolerances", "datums"] {
            for (i, id) in written_semantic
                .ids
                .get(kind)
                .into_iter()
                .flatten()
                .enumerate()
            {
                let c = callout(kind, i, &written_semantic.pmi).unwrap();
                for g in file.items.get(id).into_iter().flatten() {
                    let plane = file
                        .planes
                        .iter()
                        .find(|p| Some(&p.id) == g.plane_id.as_ref())
                        .unwrap();
                    assert!(
                        check_frame_ink(&format!("{name}: written {}", g.name), g, plane, &c),
                        "{name}: the written file does not hold {} as its frame and text",
                        g.name
                    );
                    written_frames += 1;
                }
            }
        }
        println!("{name}: {written_frames} written frames fitted");
        assert!(
            written_frames > 0 || drawn == 0,
            "{name}: no written frame was fitted"
        );
        println!(
            "{name}: glyph direction checked on {} saved graphics",
            file_checked.len()
        );
    }
}

#[test]
fn blind_internal_and_external_threads_are_drawn_and_written_without_a_size_dimension() {
    use pmi::{
        AttributeSet, AttributeValue, Decimal, FeatureId, Hand, LengthUnit, NoteOwner, PartPmi,
        ThreadSide, Value,
    };
    let path = root().join("thread-callouts/GRM-01_shank.step.gz");
    let doc = Document::parse(bytes(&path)).unwrap();
    let defs = step::read_part_definitions(doc.bytes()).unwrap();
    let semantic = json::from_str(
        std::str::from_utf8(&bytes(
            &root().join("thread-callouts/GRM-01_shank.step.pmi.json.gz"),
        ))
        .unwrap(),
        &json::Anchors::read(&doc, &defs[0]),
    )
    .unwrap();
    let mut thread = semantic.pmi.threads[0].clone();
    thread.feature = FeatureId(0);
    thread.partial_area = Some(FeatureId(0));
    thread.qualifier = Some("M3x0.5".into());
    thread.fit_class = "6H".into();
    let value = |s| Value::length(Decimal::parse(s).unwrap(), LengthUnit::Millimetre);
    for (side, depth, expected) in [
        (ThreadSide::Internal, "12.", "M3×0.5-6H ↧ 12"),
        // #402: ↧ is a hole's depth; an external thread states its length in words.
        (ThreadSide::External, "8.", "M3×0.5-6g LH; 8 THREAD LENGTH"),
    ] {
        thread.side = side;
        if side == ThreadSide::External {
            thread.fit_class = "6g".into();
            thread.hand = Hand::Left;
        }
        let p = {
            let mut built = PartPmi::default();
            built.features = vec![semantic.pmi.features[semantic.pmi.threads[0].feature.0].clone()];
            built.threads = vec![thread.clone()];
            built.attributes = vec![{
                let mut built = AttributeSet::default();
                built.name = "thread manufacturing".into();
                built.on = Some(NoteOwner::Feature(FeatureId(0)));
                built.items = vec![(
                    if side == ThreadSide::Internal {
                        "minimum full thread"
                    } else {
                        "thread length"
                    }
                    .into(),
                    AttributeValue::Measure(value(depth)),
                )];
                built
            }];
            built
        };
        assert_eq!(notation::thread(&p.threads[0], &p).notation(), expected);
        let mut paired = p.clone();
        paired.threads[0].fit_class_2 = Some("5H".into());
        assert!(
            notation::thread(&paired.threads[0], &paired)
                .notation()
                .contains("/5H")
        );
        let part = step::read_part(doc.bytes(), &defs[0]).unwrap();
        let generated =
            presentation::generated(&json::identify(p.clone(), None).unwrap(), &part).unwrap();
        let g = generated.items.values().flatten().next().unwrap();
        assert_eq!(g.text, [expected]);
        // At the nearest clear spot to where it is called out from (#403).
        let (near, bound) = nearest_clear(&part, &p, FeatureId(0), g, &generated);
        assert!(near <= bound, "{near} > {bound}");
        let (edit, _) = pmi::write(
            &doc,
            &defs,
            &[(PartId(0), p)],
            pmi::write::Mode::Add,
            pmi::write::PresentationPolicy::RemovePresentation,
        )
        .unwrap();
        let written = Document::parse(doc.apply(&edit).unwrap().bytes).unwrap();
        let written_defs = step::read_part_definitions(written.bytes()).unwrap();
        let read = pmi::read(&written, &written_defs).unwrap();
        assert!(
            read.callouts.iter().any(|g| g.name == expected),
            "thread-only STEP needs a callout"
        );
        let semantic =
            json::identify(read.parts[0].clone(), Some(&read.identifiers.parts[0])).unwrap();
        let file = presentation::read(&written, &read, PartId(0), &semantic).unwrap();
        assert!(
            file.items[&semantic.ids["threads"][0]]
                .iter()
                .any(|g| g.name == expected)
        );
    }
}

fn clear_callouts(name: &str, scene: &Presentation) {
    use presentation::PolylineRole;
    let mut seen = BTreeSet::new();
    let graphics = scene
        .items
        .values()
        .flatten()
        .chain(&scene.unlinked)
        .filter(|g| seen.insert(g.id.clone()))
        .collect::<Vec<_>>();
    for (i, a) in graphics.iter().enumerate() {
        let plane = scene
            .planes
            .iter()
            .find(|p| Some(&p.id) == a.plane_id.as_ref())
            .unwrap();
        let up = geom::cross(plane.normal, plane.x_axis);
        let bounds = |g: &Graphic| {
            let mut b = geom::Bounds::empty();
            for (line, role) in g.polylines.iter().zip(g.polyline_roles.as_ref().unwrap()) {
                if matches!(
                    role,
                    PolylineRole::Leader | PolylineRole::Dimension | PolylineRole::Extension
                ) {
                    continue;
                }
                for &p in line {
                    b.add([geom::dot(p, plane.x_axis), geom::dot(p, up), 0.]);
                }
            }
            b
        };
        let x = bounds(a);
        for b in &graphics[i + 1..] {
            let other = scene
                .planes
                .iter()
                .find(|p| Some(&p.id) == b.plane_id.as_ref())
                .unwrap();
            if geom::dot(plane.normal, other.normal).abs() < 1. - 1e-8 {
                continue;
            }
            let y = bounds(b);
            let gap = (0..2)
                .map(|k| (x.min[k] - y.max[k]).max(y.min[k] - x.max[k]))
                .fold(f64::NEG_INFINITY, f64::max);
            assert!(
                gap >= -2e-6,
                "{name}: {} overlaps {}: {gap}",
                a.name,
                b.name
            );
        }
    }
}

#[test]
fn the_reported_spindle_frame_reads_along_positive_y_and_up_negative_z() {
    let doc = Document::parse(bytes(
        &root().join("thread-callouts/spindle_pmi_before.step.gz"),
    ))
    .unwrap();
    let defs = step::read_part_definitions(doc.bytes()).unwrap();
    let read = pmi::read(&doc, &defs).unwrap();
    let semantic = json::identify(read.parts[0].clone(), Some(&read.identifiers.parts[0])).unwrap();
    let scene = presentation::read(&doc, &read, PartId(0), &semantic).unwrap();
    let g = scene
        .items
        .values()
        .flatten()
        .find(|g| g.name == "⌖ ⌀0.2 A")
        .unwrap();
    let plane = scene
        .planes
        .iter()
        .find(|p| Some(&p.id) == g.plane_id.as_ref())
        .unwrap();
    assert!(geom::dist(plane.normal, [-1., 0., 0.]) < 1e-12);
    assert_eq!(plane.x_axis, [0., 1., 0.]);
    assert!(geom::dist(geom::cross(plane.normal, plane.x_axis), [0., 0., -1.]) < 1e-12);
    let (advance, up, _) = stroke_fit(g, plane, "0.2").unwrap();
    assert!(advance > 0. && up > 0.);
    println!(
        "Spindle #12: {advance} positive advance, {up} positive up; file plane and glyphs agree"
    );
}

#[test]
fn optional_roles_and_boxes_validate_without_breaking_old_documents() {
    let doc = Document::parse(bytes(&root().join("thread-callouts/GRM-01_shank.step.gz"))).unwrap();
    let defs = step::read_part_definitions(doc.bytes()).unwrap();
    let semantic = json::from_str(
        std::str::from_utf8(&bytes(
            &root().join("thread-callouts/GRM-01_shank.step.pmi.json.gz"),
        ))
        .unwrap(),
        &json::Anchors::read(&doc, &defs[0]),
    )
    .unwrap();
    let part = step::read_part(doc.bytes(), &defs[0]).unwrap();
    let scene = presentation::generated(&semantic, &part).unwrap();
    let mut value = serde_json::to_value(&scene).unwrap();
    for rows in value["items"].as_object_mut().unwrap().values_mut() {
        for g in rows.as_array_mut().unwrap() {
            g.as_object_mut().unwrap().remove("polyline_roles");
            for p in g["text_placements"].as_array_mut().unwrap() {
                p.as_object_mut().unwrap().remove("cell_box");
            }
        }
    }
    presentation::validate(&value).unwrap();
    let old: Presentation = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(serde_json::to_value(old).unwrap(), value);
    let key = scene.items.keys().next().unwrap();
    let mut value = serde_json::to_value(&scene).unwrap();
    value["items"][key][0]["polyline_roles"] = serde_json::json!([]);
    assert!(presentation::validate(&value).is_err());
    let mut value = serde_json::to_value(&scene).unwrap();
    value["items"][key][0]["text_placements"][0]["cell_box"] =
        serde_json::json!([[2., 0.], [1., 1.]]);
    assert!(presentation::validate(&value).is_err());
}

// Match every ordinary generated run to its actual vertices and placement,
// including GENERAL NOTES, material-only unlinked blocks and face finishes.
// Control and datum frames draw all their text as CAD-font geometry (not the sheet font
// these runs are fitted against); their cell boxes and glyphs are checked in gdt's tests.
fn glyph_placements(name: &str, scene: &Presentation) {
    let mut seen = BTreeSet::new();
    for g in scene.items.values().flatten().chain(&scene.unlinked) {
        if !seen.insert(&g.id) {
            continue;
        }
        assert_eq!(g.polyline_roles.as_ref().unwrap().len(), g.polylines.len());
        let plane = scene
            .planes
            .iter()
            .find(|p| Some(&p.id) == g.plane_id.as_ref())
            .unwrap();
        for placed in &g.text_placements {
            assert_eq!(placed.x_axis, plane.x_axis);
            assert_eq!(placed.normal, plane.normal);
            assert!(placed.cell_box.is_some());
            let Some(i) = placed.text_index else {
                continue;
            };
            if g.id.as_deref().is_some_and(|id| {
                id.starts_with("generated:tolerances:") || id.starts_with("generated:datums:")
            }) {
                continue;
            }
            if notation::font().text(&g.text[i], 3.).lines.is_empty() {
                continue;
            }
            let (x, y, origin) = stroke_fit(g, plane, &g.text[i])
                .unwrap_or_else(|| panic!("{name}: missing run {}", g.text[i]));
            assert!(x > 0. && y > 0., "{name}: reversed {}", g.name);
            assert!(
                geom::dist(origin, placed.origin) < 3e-6,
                "{name}: text origin disagrees with glyphs: {}",
                g.text[i]
            );
            assert!(
                (x * 3. - placed.height.unwrap()).abs() < 3e-6,
                "{name}: text height disagrees with glyphs"
            );
        }
    }
}

/// A callout's distance from its feature, and its bound (#403, approved: callouts at the hole's
/// mouth and clear of the part). The callout stands at the nearest clear spot, so its nearest
/// ink is within what it takes to clear the part's outline in its plane, from where it is
/// called out, plus 6 text heights of slack (a row further out for a frame under its size, and a
/// step aside of a dimension's extension line running out past the feature: the plate's M5 and
/// its 95), and never more than a quarter of the part's diagonal. (Before: its text within 2
/// text heights of the feature, which held only while callouts stood over the part; 5 text
/// heights before extension lines were kept clear their whole length.)
fn nearest_clear(
    part: &haecceity::Part,
    p: &pmi::PartPmi,
    f: pmi::FeatureId,
    g: &Graphic,
    scene: &Presentation,
) -> (f64, f64) {
    let plane = g
        .plane_id
        .as_ref()
        .and_then(|id| scene.planes.iter().find(|q| &q.id == id))
        .unwrap();
    let sites: Vec<V3> = notation::placement::callout_sites(part, p, f)
        .into_iter()
        .map(|s| s.0)
        .chain(notation::placement::feature_site(part, p, f).map(|s| s.0))
        .collect();
    let roles = g.polyline_roles.clone().unwrap_or_default();
    let ink: Vec<V3> = g
        .polylines
        .iter()
        .zip(&roles)
        .filter(|(_, r)| !matches!(r, presentation::PolylineRole::Leader))
        .flat_map(|(l, _)| l.iter().copied())
        .collect();
    let (site, near) = sites
        .iter()
        .map(|s| {
            (
                *s,
                ink.iter()
                    .map(|q| geom::dist(*s, *q))
                    .fold(f64::INFINITY, f64::min),
            )
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap();
    let b = part.bounds();
    let y = geom::cross(plane.normal, plane.x_axis);
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for i in 0..8 {
        let c = [
            if i & 1 == 0 { b.min[0] } else { b.max[0] },
            if i & 2 == 0 { b.min[1] } else { b.max[1] },
            if i & 4 == 0 { b.min[2] } else { b.max[2] },
        ];
        for (k, axis) in [plane.x_axis, y].into_iter().enumerate() {
            lo[k] = lo[k].min(geom::dot(c, axis));
            hi[k] = hi[k].max(geom::dot(c, axis));
        }
    }
    let at = [geom::dot(site, plane.x_axis), geom::dot(site, y)];
    let clear = (0..2)
        .flat_map(|k| [at[k] - lo[k], hi[k] - at[k]])
        .fold(f64::INFINITY, f64::min)
        .max(0.);
    let text = notation::placement::text_height(b.max_extent());
    (near, (clear + 6. * text).min(0.25 * b.diagonal()))
}

fn thumbwheel() -> (json::Semantic, haecceity::Part) {
    let path = root().join("thread-callouts/GRM-03_thumbwheel_drive_screw.step.gz");
    let doc = Document::parse(bytes(&path)).unwrap();
    let defs = step::read_part_definitions(doc.bytes()).unwrap();
    let semantic = json::from_str(
        std::str::from_utf8(&bytes(
            &path.with_file_name("GRM-03_thumbwheel_drive_screw.step.pmi.json.gz"),
        ))
        .unwrap(),
        &json::Anchors::read(&doc, &defs[0]),
    )
    .unwrap();
    (semantic, step::read_part(doc.bytes(), &defs[0]).unwrap())
}

/// #403, on GRM-03 (axis X; the spigot ⌀4, hub and wheel ⌀10 are shafts; the M2 tapped hole
/// is face 14): every diameter's text on a shaft lies outside the shaft, not straddling its
/// surface; and a frame naming the hole's face through another feature than its thread's is
/// still stacked with the thread, in its plane.
#[test]
fn shaft_callouts_stand_outside_and_a_frame_stacks_with_its_holes_thread() {
    let (mut semantic, part) = thumbwheel();
    let hole = semantic.pmi.threads[0].feature;
    semantic
        .pmi
        .features
        .push(semantic.pmi.features[hole.0].clone());
    semantic
        .ids
        .get_mut("features")
        .unwrap()
        .push("features:hole-again".into());
    semantic.pmi.tolerances[0].target =
        pmi::ToleranceTarget::Feature(pmi::FeatureId(semantic.pmi.features.len() - 1));
    let scene = presentation::generated(&semantic, &part).unwrap();
    for (d, id) in semantic
        .pmi
        .dimensions
        .iter()
        .zip(&semantic.ids["dimensions"])
    {
        let pmi::DimensionKind::Size { .. } = d.kind else {
            continue;
        };
        let radius = d.nominal.as_ref().unwrap().si() / 2.;
        let g = &scene.items[id][0];
        let roles = g.polyline_roles.as_ref().unwrap();
        for (line, role) in g.polylines.iter().zip(roles) {
            if *role == presentation::PolylineRole::Text {
                for p in line {
                    assert!(p[1].hypot(p[2]) >= radius - 1e-6, "{}: {p:?}", g.name);
                }
            }
        }
    }
    let plane = |collection: &str| {
        let g = &scene.items[&semantic.ids[collection][0]][0];
        let p = &scene
            .planes
            .iter()
            .find(|p| Some(&p.id) == g.plane_id.as_ref())
            .unwrap();
        (p.origin, p.normal)
    };
    let (thread, frame) = (plane("threads"), plane("tolerances"));
    assert!(geom::dot(thread.1, frame.1) > 1. - 1e-9);
    assert!(geom::dot(geom::sub(frame.0, thread.0), thread.1).abs() < 1e-6);
}

/// #403: the generated layout is the same whatever the order of the items in the PartPmi
/// (Specify's live plan and its re-read saved file list the same items in different orders).
#[test]
fn generated_layout_does_not_depend_on_item_order() {
    let (semantic, part) = thumbwheel();
    let mut reversed = semantic.clone();
    reversed.pmi.dimensions.reverse();
    reversed.pmi.tolerances.reverse();
    reversed.pmi.threads.reverse();
    for collection in ["dimensions", "tolerances", "threads"] {
        reversed.ids.get_mut(collection).unwrap().reverse();
    }
    let a = presentation::generated(&semantic, &part).unwrap();
    let b = presentation::generated(&reversed, &part).unwrap();
    assert_eq!(a.items.len(), b.items.len());
    for (id, graphics) in &a.items {
        let lines = |g: &[Graphic]| g.iter().map(|g| g.polylines.clone()).collect::<Vec<_>>();
        assert_eq!(lines(graphics), lines(&b.items[id]), "{id}");
    }
}

/// #348: the preview is what Save writes. For a plate with a 4-hole pattern and position
/// tolerances, the GRM-03 thumbwheel and the sheet-metal bracket, every graphic
/// `presentation::generated` gives for a part's PMI is, to a micrometre, the graphic of the same
/// name read back from the file `pmi::write` writes for that PMI into the bare part (as Save
/// adds it): callouts, linear dimensions and the notes block alike.
#[test]
fn the_preview_is_what_save_writes() {
    use pmi::write::{Mode, PresentationPolicy};
    let bare = |doc: &Document| {
        let defs = step::read_part_definitions(doc.bytes()).unwrap();
        let read = pmi::read(doc, &defs).unwrap();
        let (edit, _) = pmi::write(
            doc,
            &defs,
            &[(PartId(0), pmi::PartPmi::default())],
            Mode::Remove,
            PresentationPolicy::RemovePresentation,
        )
        .unwrap();
        (
            Document::parse(doc.apply(&edit).unwrap().bytes).unwrap(),
            read.parts[0].clone(),
        )
    };
    let thumbwheel = {
        let path = root().join("thread-callouts/GRM-03_thumbwheel_drive_screw.step.gz");
        let doc = Document::parse(bytes(&path)).unwrap();
        let (semantic, _) = self::thumbwheel();
        (doc, semantic.pmi)
    };
    let cases = [
        (
            "mounting plate",
            bare(
                &Document::parse(bytes(
                    &root().join("one-engine/mounting-plate.specify.step.gz"),
                ))
                .unwrap(),
            ),
        ),
        (
            "bent bracket",
            bare(
                &Document::parse(bytes(
                    &root().join("one-engine/bent-bracket.specify.step.gz"),
                ))
                .unwrap(),
            ),
        ),
        ("thumbwheel", thumbwheel),
        // An inch part as Specify writes it, all its items: its two linear hole patterns'
        // position frames (#406: the write and the preview chose different planes for them).
        (
            "NIST CTC-05 (Specify)",
            bare(
                &Document::parse(bytes(
                    &root().join("one-engine/nist-ctc-05.specify.step.gz"),
                ))
                .unwrap(),
            ),
        ),
        // An inch part, planned without its source presentation; the two callouts its PMI
        // does not link (regions) are taken out too, so that no foreign ink is in the way.
        ("NIST CTC-05", {
            let (doc, p) = bare(
                &Document::parse(bytes(&root().join(
                    "../../../../../tests/fixtures/ap242/nist/nist_ctc_05_asme1_ap242.stp.gz",
                )))
                .unwrap(),
            );
            let callouts: BTreeSet<u64> = doc
                .ids()
                .filter(|&id| {
                    haecceity::removal::entity_name(doc.get(id).unwrap()) == "draughting_callout"
                })
                .collect();
            let plan =
                haecceity::removal::plan(&doc, &callouts, PresentationPolicy::RemovePresentation)
                    .unwrap();
            let mut edit = haecceity::p21::Edit::new();
            plan.into_edit(&mut edit);
            (Document::parse(doc.apply(&edit).unwrap().bytes).unwrap(), p)
        }),
    ];
    for (name, (doc, p)) in cases {
        let defs = step::read_part_definitions(doc.bytes()).unwrap();
        let part = step::read_part(doc.bytes(), &defs[0]).unwrap();
        let preview =
            presentation::generated(&json::identify(p.clone(), None).unwrap(), &part).unwrap();
        let (edit, _) = pmi::write(
            &doc,
            &defs,
            &[(PartId(0), p)],
            Mode::Add,
            PresentationPolicy::RemovePresentation,
        )
        .unwrap();
        let written = Document::parse(doc.apply(&edit).unwrap().bytes).unwrap();
        let wdefs = step::read_part_definitions(written.bytes()).unwrap();
        let read = pmi::read(&written, &wdefs).unwrap();
        let semantic =
            json::identify(read.parts[0].clone(), Some(&read.identifiers.parts[0])).unwrap();
        let file = presentation::read(&written, &read, PartId(0), &semantic).unwrap();
        let ink = |g: &Graphic| g.polylines.iter().flatten().copied().collect::<Vec<_>>();
        // Written to a micrometre of the file's length unit (millimetres or inches).
        let tolerance = if name.starts_with("NIST CTC-05") {
            25.4e-6
        } else {
            1e-6
        };
        let files: Vec<_> = file
            .items
            .values()
            .flatten()
            .chain(&file.unlinked)
            .collect();
        let mut kinds = BTreeSet::new();
        let mut seen = BTreeSet::new();
        for g in preview.items.values().flatten().chain(&preview.unlinked) {
            if g.polylines.is_empty() || !seen.insert(g.id.clone()) {
                continue;
            }
            let a = ink(g);
            let same = files.iter().any(|h| {
                let b = ink(h);
                // Matched by ink alone: the preview names a datum's or target's graphic by its
                // notation ("C"), the file by its callout's name ("Datum C"), as in rc.7.
                a.len() == b.len()
                    && a.iter()
                        .zip(&b)
                        .all(|(p, q)| (0..3).all(|k| (p[k] - q[k]).abs() <= tolerance))
            });
            assert!(
                same,
                "{name}: {:?} is not written where the preview shows it: {} points from {:?}; file {:?}",
                g.name,
                a.len(),
                a.first(),
                files
                    .iter()
                    .filter(|h| h.name == g.name)
                    .map(|h| {
                        let b = ink(h);
                        let worst = a
                            .iter()
                            .zip(&b)
                            .enumerate()
                            .map(|(i, (p, q))| {
                                ((0..3).map(|k| (p[k] - q[k]).abs()).fold(0., f64::max), i)
                            })
                            .fold((0., 0), |m, x| if x.0 > m.0 { x } else { m });
                        (b.len(), worst)
                    })
                    .collect::<Vec<_>>()
            );
            kinds.insert(
                g.polyline_roles
                    .as_ref()
                    .is_some_and(|r| r.contains(&presentation::PolylineRole::Dimension)),
            );
        }
        assert!(seen.len() >= 9, "{name}: {} graphics", seen.len());
        assert_eq!(
            kinds.len(),
            2,
            "{name}: both callouts and linear dimensions compared"
        );
    }
}

/// The parts the layout is held to (#403): the 4-hole plate, the GRM-03 thumbwheel, the bent
/// bracket and NIST CTC-02 with its datum targets, each with its PMI and its bare part.
fn layout_cases() -> Vec<(&'static str, Document, pmi::PartPmi)> {
    use pmi::write::{Mode, PresentationPolicy};
    let bare = |doc: &Document, part: usize| {
        let defs = step::read_part_definitions(doc.bytes()).unwrap();
        let read = pmi::read(doc, &defs).unwrap();
        let (edit, _) = pmi::write(
            doc,
            &defs,
            &[(PartId(part), pmi::PartPmi::default())],
            Mode::Remove,
            PresentationPolicy::RemovePresentation,
        )
        .unwrap();
        (
            Document::parse(doc.apply(&edit).unwrap().bytes).unwrap(),
            read.parts[part].clone(),
        )
    };
    let file = |p: &str| Document::parse(bytes(&root().join(p))).unwrap();
    let (plate, plate_pmi) = bare(&file("one-engine/mounting-plate.specify.step.gz"), 0);
    let (bracket, bracket_pmi) = bare(&file("one-engine/bent-bracket.specify.step.gz"), 0);
    let (ctc, ctc_pmi) = bare(
        &file("../../../../../tests/fixtures/ap242/write-presentation/nist_ctc_02_targets.step.gz"),
        0,
    );
    let wheel = file("thread-callouts/GRM-03_thumbwheel_drive_screw.step.gz");
    vec![
        ("mounting plate", plate, plate_pmi),
        ("thumbwheel", wheel, thumbwheel().0.pmi),
        ("bent bracket", bracket, bracket_pmi),
        ("NIST CTC-02", ctc, ctc_pmi),
    ]
}

/// Clearance violations of a part's generated (= written) presentation (#403): in each
/// annotation plane, seen along its normal, a callout's ink box (its text, frames and symbols;
/// not its leader) must keep `clearance` mm from the part's visible edges (hidden-line
/// projection) and from every extension and dimension line of another graphic in that plane.
fn clearance_violations(
    part: &haecceity::Part,
    scene: &Presentation,
    clearance: f64,
) -> Vec<String> {
    use haecceity::hlr;
    use presentation::PolylineRole as Role;
    let mut out = Vec::new();
    let mut graphics: Vec<&Graphic> = Vec::new();
    let mut seen = BTreeSet::new();
    for g in scene.items.values().flatten().chain(&scene.unlinked) {
        if seen.insert(g.id.clone()) {
            graphics.push(g);
        }
    }
    let plane_of = |g: &Graphic| {
        g.plane_id
            .as_ref()
            .and_then(|id| scene.planes.iter().find(|p| &p.id == id))
    };
    let mut views: Vec<(V3, Vec<[[f64; 2]; 2]>)> = Vec::new();
    for g in &graphics {
        let Some(plane) = plane_of(g) else { continue };
        let roles = g.polyline_roles.clone().unwrap_or_default();
        if roles.is_empty() || g.name == "General notes" {
            continue;
        }
        let n = plane.normal;
        // One view per direction (its edges are cached by direction).
        let up = if n[2].abs() > 0.9 {
            [0., 1., 0.]
        } else {
            [0., 0., 1.]
        };
        let Some(view) = hlr::View::new(n, up) else {
            continue;
        };
        // The callout's own ink in its plane: not a datum target's drawing on its surface (a
        // further occurrence there, like a leader touching its feature).
        let ink: Vec<[f64; 2]> = g
            .polylines
            .iter()
            .zip(&roles)
            .filter(|(l, r)| {
                matches!(r, Role::Text | Role::Frame | Role::Symbol)
                    && l.iter()
                        .all(|p| geom::dot(geom::sub(*p, plane.origin), n).abs() < 1e-3)
            })
            .flat_map(|(l, _)| l.iter().map(|p| view.map(*p)))
            .collect();
        if ink.is_empty() {
            continue;
        }
        let lo = [0, 1].map(|k| ink.iter().map(|p| p[k]).fold(f64::INFINITY, f64::min) + clearance);
        let hi =
            [0, 1].map(|k| ink.iter().map(|p| p[k]).fold(f64::NEG_INFINITY, f64::max) - clearance);
        if lo[0] >= hi[0] || lo[1] >= hi[1] {
            continue;
        }
        if !views.iter().any(|(m, _)| geom::dot(*m, n) > 1. - 1e-9) {
            let edges = hlr::project(part, &view)
                .unwrap()
                .into_iter()
                .filter(|e| e.visible)
                .flat_map(|e| {
                    e.points
                        .windows(2)
                        .map(|w| [w[0], w[1]])
                        .collect::<Vec<_>>()
                })
                .collect();
            views.push((n, edges));
        }
        let edges = &views
            .iter()
            .find(|(m, _)| geom::dot(*m, n) > 1. - 1e-9)
            .unwrap()
            .1;
        let crosses = |a: [f64; 2], b: [f64; 2]| {
            // Liang–Barsky clip of the segment against the shrunken box.
            let (mut t0, mut t1) = (0f64, 1f64);
            let d = [b[0] - a[0], b[1] - a[1]];
            for k in 0..2 {
                for (p, q) in [(-d[k], a[k] - lo[k]), (d[k], hi[k] - a[k])] {
                    if p.abs() < 1e-15 {
                        if q < 0. {
                            return false;
                        }
                    } else {
                        let r = q / p;
                        if p < 0. {
                            t0 = t0.max(r);
                        } else {
                            t1 = t1.min(r);
                        }
                    }
                }
            }
            t0 < t1
        };
        // Read from the side its plane faces: the part does not stand in front of its text
        // there (a shaft's end-on size read from behind its wheel would be mirrored from
        // the free end).
        let centre = {
            let pts: Vec<V3> = g
                .polylines
                .iter()
                .zip(&roles)
                .filter(|(_, r)| matches!(r, Role::Text))
                .flat_map(|(l, _)| l.iter().copied())
                .filter(|p| geom::dot(geom::sub(*p, plane.origin), n).abs() < 1e-3)
                .collect();
            (!pts.is_empty()).then(|| {
                pts.iter().fold([0.; 3], |m, p| {
                    geom::add(m, geom::scale(*p, 1. / pts.len() as f64))
                })
            })
        };
        if let Some(c) = centre
            && haecceity::rays::RayCaster::for_faces(part, (0..part.faces.len()).collect())
                .any_hit(c, n, 1e-6, 1e9)
                == Some(true)
        {
            out.push(format!("{:?} reads from a side the part hides", g.name));
        }
        if let Some(e) = edges.iter().find(|e| crosses(e[0], e[1])) {
            out.push(format!("{:?} crosses a part edge at {:?}", g.name, e));
        }
        for h in &graphics {
            if std::ptr::eq(*h, *g) {
                continue;
            }
            let Some(other) = plane_of(h) else { continue };
            if geom::dot(other.normal, n).abs() < 1. - 1e-9
                || geom::dot(geom::sub(other.origin, plane.origin), n).abs() > 1e-6
            {
                continue;
            }
            let hroles = h.polyline_roles.clone().unwrap_or_default();
            for (l, r) in h.polylines.iter().zip(&hroles) {
                if matches!(r, Role::Extension | Role::Dimension)
                    && l.windows(2)
                        .any(|w| crosses(view.map(w[0]), view.map(w[1])))
                {
                    out.push(format!("{:?} crosses {:?}'s {r:?} line", g.name, h.name));
                    break;
                }
            }
            // Its leader does not run along the other's extension and dimension lines (within
            // a text height, parallel, for more than half a text height).
            let text = notation::placement::text_height(part.bounds().max_extent());
            let lines: Vec<[[f64; 2]; 2]> = h
                .polylines
                .iter()
                .zip(&hroles)
                .filter(|(_, r)| matches!(r, Role::Extension | Role::Dimension))
                .flat_map(|(l, _)| {
                    l.windows(2)
                        .map(|w| [view.map(w[0]), view.map(w[1])])
                        .collect::<Vec<_>>()
                })
                .collect();
            let leaders = g
                .polylines
                .iter()
                .zip(&roles)
                .filter(|(l, r)| {
                    matches!(r, Role::Leader)
                        && l.iter()
                            .all(|p| geom::dot(geom::sub(*p, plane.origin), n).abs() < 1e-3)
                })
                .map(|(l, _)| l);
            'leaders: for l in leaders {
                for w in l.windows(2) {
                    let (a, b) = (view.map(w[0]), view.map(w[1]));
                    for e in &lines {
                        if let Some(near) = runs_along(a, b, e[0], e[1], text / 2.)
                            && near < text
                        {
                            out.push(format!(
                                "{:?}'s leader runs along {:?}'s line {near:.2} away",
                                g.name, h.name
                            ));
                            break 'leaders;
                        }
                    }
                }
            }
        }
    }
    out
}

/// #403: on the plate, the thumbwheel, the bracket and CTC-02, no callout's ink comes within
/// 0.1 mm of a visible part edge or of another graphic's extension or dimension line in its
/// plane (its own leader excepted).
#[test]
fn callouts_keep_clear_of_the_part_and_of_extension_lines() {
    let mut all = Vec::new();
    for (name, doc, p) in layout_cases() {
        let defs = step::read_part_definitions(doc.bytes()).unwrap();
        let part = step::read_part(doc.bytes(), &defs[0]).unwrap();
        let semantic = json::identify(p, None).unwrap();
        let scene = presentation::generated(&semantic, &part).unwrap();
        let mut found = clearance_violations(&part, &scene, 0.1);
        // A datum target's symbol stands beside its point (#403, as in rc.7): the nearest spot
        // clear of the other graphics, over the part's outline where the face's view crosses
        // it, never far off. Its leader is held to the frames' proximity rule instead: what it
        // takes to clear the part's outline in the symbol's plane plus 5 text heights, capped
        // at a quarter of the part's diagonal.
        let text = 0.5 + 0.018 * part.bounds().max_extent();
        for (i, t) in semantic.pmi.datum_targets.iter().enumerate() {
            let Some(at) = t.placement().map(|p| p.origin.each_ref().map(|l| l.mm())) else {
                continue;
            };
            for g in scene
                .items
                .get(&semantic.ids["datum_targets"][i])
                .into_iter()
                .flatten()
            {
                // Only the outline checks give way: crossing another callout or a line still fails.
                found.retain(|v| {
                    v != &format!("{:?} reads from a side the part hides", g.name)
                        && !v.starts_with(&format!("{:?} crosses a part edge at ", g.name))
                });
                let Some(plane) = g
                    .plane_id
                    .as_ref()
                    .and_then(|p| scene.planes.iter().find(|q| &q.id == p))
                else {
                    continue;
                };
                let leader = g
                    .polylines
                    .iter()
                    .filter(|l| {
                        l.len() >= 2
                            && (geom::dist(l[0], at) < 1e-6
                                || geom::dist(*l.last().unwrap(), at) < 1e-6)
                    })
                    .map(|l| l.windows(2).map(|w| geom::dist(w[0], w[1])).sum::<f64>())
                    .fold(0., f64::max);
                let clear = clear_distance(part.bounds(), at, plane.normal, plane.x_axis);
                let bound = (clear + 5. * text).min(0.25 * part.bounds().diagonal());
                println!("{name}: {:?} leader {leader:.1} (bound {bound:.1})", g.name);
                if leader > bound {
                    found.push(format!(
                        "{:?} stands {leader:.1} from its point, past {bound:.1}",
                        g.name
                    ));
                }
            }
        }
        // End-on to a shaft, a callout reads from the shaft's free end.
        let features = semantic
            .pmi
            .dimensions
            .iter()
            .zip(&semantic.ids["dimensions"])
            .filter_map(|(d, id)| match d.kind {
                pmi::DimensionKind::Size { feature, .. } => Some((feature, id)),
                _ => None,
            })
            .chain(
                semantic
                    .pmi
                    .tolerances
                    .iter()
                    .zip(&semantic.ids["tolerances"])
                    .filter_map(|(t, id)| match t.target {
                        pmi::ToleranceTarget::Feature(f) => Some((f, id)),
                        _ => None,
                    }),
            );
        for (f, id) in features {
            let Some(end) = notation::placement::shaft_end(&part, &semantic.pmi, f) else {
                continue;
            };
            for g in scene.items.get(id).into_iter().flatten() {
                let plane = g
                    .plane_id
                    .as_ref()
                    .and_then(|p| scene.planes.iter().find(|q| &q.id == p));
                if let Some(plane) = plane
                    && geom::dot(plane.normal, end) < -1. + 1e-6
                {
                    found.push(format!("{:?} reads from the shaft's fixed end", g.name));
                }
            }
        }
        println!("{name}: {} clearance violations", found.len());
        all.extend(found.into_iter().map(|v| format!("{name}: {v}")));
    }
    assert!(all.is_empty(), "{all:#?}");
}

/// #403/#348: the layout's expensive work is bounded, so the live preview stays quick: on CTC-02
/// it projects the part's outline at most once per direction it tries callout planes in (each
/// distinct annotation-plane normal), never once per callout or per candidate spot.
#[test]
fn a_layout_projects_the_outline_once_per_direction() {
    let (_, doc, p) = layout_cases().pop().unwrap();
    let defs = step::read_part_definitions(doc.bytes()).unwrap();
    let part = step::read_part(doc.bytes(), &defs[0]).unwrap();
    let semantic = json::identify(p, None).unwrap();
    let before = notation::placement::projections_made();
    let scene = presentation::generated(&semantic, &part).unwrap();
    let made = notation::placement::projections_made() - before;
    let mut normals: Vec<V3> = Vec::new();
    for plane in &scene.planes {
        if !normals
            .iter()
            .any(|n| geom::dot(*n, plane.normal) > 1. - 1e-9)
        {
            normals.push(plane.normal);
        }
    }
    // Candidate planes the layout tried but did not keep add at most the six principal
    // directions beyond those kept.
    assert!(
        made <= normals.len() + 6,
        "{made} projections for {} plane directions",
        normals.len()
    );
}

/// Every polyline coordinate's bits, by item id: positions compared exactly.
fn bits(scene: &Presentation) -> std::collections::BTreeMap<String, Vec<u64>> {
    scene
        .items
        .iter()
        .map(|(id, gs)| {
            (
                id.clone(),
                gs.iter()
                    .flat_map(|g| g.polylines.iter().flatten().flatten().map(|x| x.to_bits()))
                    .collect(),
            )
        })
        .collect()
}

/// Specify's live preview (#348): the items Save writes laid out on their own (`generated`),
/// then unsaved suggestions around them (`generated_around`). On the plate, the dimensions,
/// notes and datums are written and the position tolerances suggested: the written items'
/// placement is bit-identical with and without the suggestions (and as `generated_around`
/// with nothing placed); the suggestions stand clear of them; their placement does not depend
/// on their order; and a suggestion with no clear spot is placed at the best one, reported.
#[test]
fn suggestions_are_laid_out_around_placed_items() {
    let (_, doc, p) = layout_cases().remove(0);
    let defs = step::read_part_definitions(doc.bytes()).unwrap();
    let part = step::read_part(doc.bytes(), &defs[0]).unwrap();
    let mut written = p.clone();
    written.tolerances.clear();
    let mut suggested = p.clone();
    suggested.dimensions.clear();
    suggested.general.clear();
    suggested.material = None;
    suggested.notes.clear();
    suggested.surface_textures.clear();
    suggested.attributes.clear();
    assert!(!suggested.tolerances.is_empty());
    let written = json::identify(written, None).unwrap();
    let alone = presentation::generated(&written, &part).unwrap();
    let around_nothing =
        presentation::generated_around(&written, &part, &Presentation::default()).unwrap();
    assert_eq!(bits(&around_nothing.presentation), bits(&alone));

    let semantic = json::identify(suggested.clone(), None).unwrap();
    let around = presentation::generated_around(&semantic, &part, &alone).unwrap();
    assert!(around.warnings.is_empty(), "{:?}", around.warnings);
    // The written items are where they were.
    assert_eq!(
        bits(&presentation::generated(&written, &part).unwrap()),
        bits(&alone)
    );
    // Only the suggestions come back, clear of the part and of the written items' lines.
    for id in semantic.ids["tolerances"].iter() {
        assert!(around.presentation.items.contains_key(id));
    }
    for id in written.ids["dimensions"].iter() {
        assert!(!around.presentation.items.contains_key(id));
    }
    let mut both = alone.clone();
    for (id, gs) in &around.presentation.items {
        both.items
            .entry(format!("suggested {id}"))
            .or_default()
            .extend(gs.iter().cloned());
    }
    both.planes
        .extend(around.presentation.planes.iter().cloned());
    let found = clearance_violations(&part, &both, 0.1);
    assert!(found.is_empty(), "{found:#?}");
    // Nor do they overlap a written callout in its plane.
    let ink_box = |g: &Graphic, plane: &json::presentation::Plane| {
        let y = geom::cross(plane.normal, plane.x_axis);
        let roles = g.polyline_roles.clone().unwrap_or_default();
        let mut lo = [f64::INFINITY; 2];
        let mut hi = [f64::NEG_INFINITY; 2];
        for (l, r) in g.polylines.iter().zip(&roles) {
            if matches!(
                r,
                presentation::PolylineRole::Text
                    | presentation::PolylineRole::Frame
                    | presentation::PolylineRole::Symbol
            ) {
                for q in l {
                    for (k, axis) in [plane.x_axis, y].into_iter().enumerate() {
                        lo[k] = lo[k].min(geom::dot(*q, axis));
                        hi[k] = hi[k].max(geom::dot(*q, axis));
                    }
                }
            }
        }
        (lo, hi)
    };
    let plane_of = |scene: &Presentation, g: &Graphic| {
        g.plane_id
            .as_ref()
            .and_then(|id| scene.planes.iter().find(|q| &q.id == id))
            .cloned()
    };
    for g in around.presentation.items.values().flatten() {
        let Some(a) = plane_of(&around.presentation, g) else {
            continue;
        };
        for h in alone.items.values().flatten() {
            let Some(b) = plane_of(&alone, h) else {
                continue;
            };
            if geom::dot(a.normal, b.normal) < 1. - 1e-9
                || geom::dot(geom::sub(a.origin, b.origin), a.normal).abs() > 1e-6
            {
                continue;
            }
            let (x, y) = (ink_box(g, &a), ink_box(h, &a));
            let apart = (0..2).any(|k| x.1[k] < y.0[k] || y.1[k] < x.0[k]);
            assert!(apart, "{:?} overlaps the written {:?}", g.name, h.name);
        }
    }
    // The same whatever the suggestions' order.
    let mut reordered = suggested.clone();
    reordered.tolerances.reverse();
    let again =
        presentation::generated_around(&json::identify(reordered, None).unwrap(), &part, &alone)
            .unwrap();
    assert_eq!(bits(&again.presentation), bits(&around.presentation));
    // With the space around the part filled, a suggestion is placed at the best spot and
    // reported, not silently laid over the fixed graphics.
    let mut wall = Graphic::new(json::presentation::Source::Generated, "wall".into());
    let b = part.bounds();
    let (lo, hi) = (geom::sub(b.min, [500.; 3]), geom::add(b.max, [500.; 3]));
    wall.polylines = vec![
        vec![lo, hi],
        vec![[lo[0], hi[1], lo[2]], [hi[0], lo[1], hi[2]]],
    ];
    let mut full = Presentation::default();
    full.unlinked.push(wall);
    let crowded = presentation::generated_around(&semantic, &part, &full).unwrap();
    assert!(
        crowded
            .warnings
            .iter()
            .any(|w| w.contains("placed at the best available")),
        "{:?}",
        crowded.warnings
    );
}

/// How far a point is inside the part's bounds as seen in a plane (normal, x axis): the
/// shortest distance out of them projected into the plane; 0 outside them.
fn clear_distance(bounds: geom::Bounds, at: V3, normal: V3, x: V3) -> f64 {
    let y = geom::cross(normal, x);
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for i in 0..8 {
        let c = [0, 1, 2].map(|k| {
            if i & (1 << k) == 0 {
                bounds.min[k]
            } else {
                bounds.max[k]
            }
        });
        for (k, axis) in [x, y].into_iter().enumerate() {
            lo[k] = lo[k].min(geom::dot(c, axis));
            hi[k] = hi[k].max(geom::dot(c, axis));
        }
    }
    let p = [geom::dot(at, x), geom::dot(at, y)];
    (0..2)
        .flat_map(|k| [p[k] - lo[k], hi[k] - p[k]])
        .fold(f64::INFINITY, f64::min)
        .max(0.)
}

/// Whether segment a–b runs parallel to c–d (within 10°) for more than `overlap` of their
/// length side by side: then the greatest distance between them over that stretch.
fn runs_along(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2], overlap: f64) -> Option<f64> {
    let u = [d[0] - c[0], d[1] - c[1]];
    let len = u[0].hypot(u[1]);
    let v = [b[0] - a[0], b[1] - a[1]];
    let lv = v[0].hypot(v[1]);
    if len < 1e-12 || lv < 1e-12 {
        return None;
    }
    let u = [u[0] / len, u[1] / len];
    if ((v[0] * u[0] + v[1] * u[1]) / lv).abs() < 10f64.to_radians().cos() {
        return None;
    }
    let along = |p: [f64; 2]| (p[0] - c[0]) * u[0] + (p[1] - c[1]) * u[1];
    let across = |p: [f64; 2]| ((p[0] - c[0]) * u[1] - (p[1] - c[1]) * u[0]).abs();
    let (ta, tb) = (along(a), along(b));
    let lo = ta.min(tb).max(0.);
    let hi = ta.max(tb).min(len);
    if hi - lo <= overlap {
        return None;
    }
    let at = |t: f64| {
        let s = (t - ta) / (tb - ta);
        [a[0] + s * v[0], a[1] + s * v[1]]
    };
    Some(across(at(lo)).max(across(at(hi))))
}

/// #406: the layout's choices do not hang on rounding noise. Moving the part by a rigid motion
/// of a few nanometres and a picoradian (another platform's libm or summation order differs
/// as little) moves every graphic by as little: no callout changes its hole, rim, side or
/// slot. (Linux and macOS wrote different every_kind files: a pattern's equal holes ordered by
/// noise, a hole's rim on its face's seam, an axis's own direction taken as across it.)
#[test]
fn placements_do_not_depend_on_rounding_noise() {
    let mut cases: Vec<(&str, Document, pmi::PartPmi)> = layout_cases()
        .into_iter()
        .filter(|c| c.0 != "NIST CTC-02")
        .collect();
    let every_kind = Document::parse(bytes(
        &root().join("../../../../../tests/fixtures/ap242/write-presentation/every_kind.step.gz"),
    ))
    .unwrap();
    let defs = step::read_part_definitions(every_kind.bytes()).unwrap();
    let p = pmi::read(&every_kind, &defs).unwrap().parts[0].clone();
    cases.push(("every_kind", every_kind, p));
    let points = |scene: &Presentation| -> Vec<(String, String, Vec<V3>)> {
        scene
            .items
            .iter()
            .map(|(id, gs)| {
                (
                    id.clone(),
                    gs[0].name.clone(),
                    gs.iter()
                        .flat_map(|g| g.polylines.iter().flatten().copied())
                        .collect(),
                )
            })
            .collect()
    };
    let mut moved_items = Vec::new();
    for (name, doc, p) in cases {
        let defs = step::read_part_definitions(doc.bytes()).unwrap();
        let part = step::read_part(doc.bytes(), &defs[0]).unwrap();
        let semantic = json::identify(p, None).unwrap();
        let base = points(&presentation::generated(&semantic, &part).unwrap());
        for (k, d) in [
            (0, -4e-9),
            (1, 4e-9),
            (2, 1.2e-9),
            (1, 5e-9),
            (2, -5e-9),
            (0, 1.5e-9),
        ] {
            // A rotation of d/1000 rad in one principal plane and a shift of d mm.
            let mut t = step::IDENTITY;
            t[k][3] = d;
            let (i, j) = [(0, 1), (1, 2), (0, 2)][k];
            let a: f64 = d * 1e-3;
            (t[i][i], t[j][j], t[i][j], t[j][i]) = (a.cos(), a.cos(), -a.sin(), a.sin());
            let got = points(
                &presentation::generated(&semantic, &part.transformed(&t).unwrap()).unwrap(),
            );
            for ((id, n, a), (_, _, b)) in base.iter().zip(&got) {
                let far =
                    a.len() != b.len() || a.iter().zip(b).any(|(p, q)| geom::dist(*p, *q) > 1e-5);
                if far {
                    moved_items.push(format!("{name}: {n:?} ({id}) moved at k={k} d={d:e}"));
                }
            }
        }
    }
    assert!(moved_items.is_empty(), "{moved_items:#?}");
}

/// The draughting models (name, item count) and the camera count of a document.
fn views(doc: &Document) -> (Vec<(String, usize)>, usize) {
    use haecceity::p21::{Attribute, RawEntity};
    let mut models = vec![];
    let mut cameras = 0;
    for id in doc.ids() {
        if let Some(RawEntity::Simple {
            name, attributes, ..
        }) = doc.get(id)
        {
            if name == "CAMERA_MODEL_D3" {
                cameras += 1;
            }
            if name == "DRAUGHTING_MODEL"
                && let [Attribute::String(n), Attribute::List(items), ..] = attributes.as_slice()
            {
                models.push((n.clone(), items.len()));
            }
        }
    }
    (models, cameras)
}

/// #418: saving a part again with Add (one new note each time) puts the callouts in the
/// part's written "PMI callouts" view, never a numbered copy, so the views stay as they are.
#[test]
fn repeated_add_saves_extend_one_pmi_callouts_view() {
    let src = bytes(&root().join("one-engine/mounting-plate.specify.step.gz"));
    let mut doc = Document::parse(src).unwrap();
    let mut first = None;
    for i in 1..=3 {
        let defs = step::read_part_definitions(doc.bytes()).unwrap();
        let before = pmi::read(&doc, &defs).unwrap().parts[0].clone();
        let mut add = pmi::PartPmi::default();
        add.notes
            .push(pmi::Note::new("general note".into(), format!("SAVE {i}")));
        let (edit, _) = pmi::write::write(
            &doc,
            &defs,
            &[(PartId(0), add.clone())],
            pmi::write::Mode::Add,
            pmi::write::PresentationPolicy::RemovePresentation,
        )
        .unwrap();
        doc = Document::parse(doc.apply(&edit).unwrap().bytes).unwrap();
        let defs = step::read_part_definitions(doc.bytes()).unwrap();
        let got = pmi::read(&doc, &defs).unwrap().parts[0].clone();
        // This file reads a written note back as an attribute set: the save adds exactly
        // that one, and every other item reads back as before.
        let mut rest = got.clone();
        rest.attributes.retain(|a| {
            a.items
                != [(
                    "general note".to_string(),
                    pmi::AttributeValue::Text(format!("SAVE {i}")),
                )]
        });
        assert_eq!(rest.attributes.len() + 1, got.attributes.len(), "save {i}");
        assert_eq!(
            json::identity_differences(&before, &rest),
            Vec::<String>::new()
        );
        let (models, cameras) = views(&doc);
        let names: Vec<_> = models.iter().map(|(n, _)| n.clone()).collect();
        // The fixture predates #407, so its "PMI callouts" has no camera of its own: the
        // first save writes one written view, and every later save extends that one.
        assert_eq!(
            names
                .iter()
                .filter(|n| n.starts_with("PMI callouts"))
                .count(),
            2,
            "save {i}: {names:?}"
        );
        assert!(
            models.iter().all(|(_, items)| *items > 0),
            "save {i}: {models:?}"
        );
        let counts = (names.clone(), cameras);
        match &first {
            None => first = Some(counts),
            Some(first) => assert_eq!(&counts, first, "save {i}"),
        }
    }
}

/// #418: the JSON path keeps foreign graphics of unchanged items through "As Drawn" link
/// models, and draws none of its own for them; writing the same annotations again replaces
/// those models instead of adding more.
#[test]
fn repeated_json_writes_keep_the_as_drawn_views_steady() {
    let src = bytes(&root().join("one-engine/mounting-plate.specify.step.gz"));
    let mut doc = Document::parse(src).unwrap();
    let defs = step::read_part_definitions(doc.bytes()).unwrap();
    let read = pmi::read(&doc, &defs).unwrap();
    let semantic = json::identify(read.parts[0].clone(), Some(&read.identifiers.parts[0])).unwrap();
    let mut first = None;
    for i in 1..=3 {
        let defs = step::read_part_definitions(doc.bytes()).unwrap();
        let (b, _) = json::write(
            &doc,
            &defs,
            &[(PartId(0), semantic.clone())],
            pmi::write::PresentationPolicy::RemovePresentation,
        )
        .unwrap();
        doc = Document::parse(b).unwrap();
        let defs = step::read_part_definitions(doc.bytes()).unwrap();
        let got = pmi::read(&doc, &defs).unwrap().parts[0].clone();
        assert_eq!(
            json::identity_differences(&semantic.pmi, &got),
            Vec::<String>::new()
        );
        // Each item is drawn once: its kept foreign graphic or a new one, never both.
        let read = pmi::read(&doc, &defs).unwrap();
        let mut drawn: std::collections::BTreeMap<String, usize> = Default::default();
        for callout in &read.callouts {
            let items: BTreeSet<_> = callout
                .links
                .iter()
                .flat_map(|l| l.targets.iter().map(|t| format!("{:?}", t.item)))
                .collect();
            for item in items {
                *drawn.entry(item).or_default() += 1;
            }
        }
        assert!(!drawn.is_empty());
        assert!(drawn.values().all(|&n| n == 1), "write {i}: {drawn:?}");
        let (models, cameras) = views(&doc);
        assert!(
            models.iter().all(|(_, items)| *items > 0),
            "write {i}: {models:?}"
        );
        let names: Vec<_> = models.into_iter().map(|(n, _)| n).collect();
        assert!(names.iter().any(|n| n.starts_with("As Drawn")), "{names:?}");
        // The views of a fresh write, one written "PMI callouts" with its camera and the Notes
        // view, plus the source's camera-less "PMI callouts" (written before #407), which
        // holds the kept foreign graphics, and their "As Drawn" links.
        let views: Vec<_> = names
            .iter()
            .filter(|n| !n.starts_with("As Drawn"))
            .collect();
        assert_eq!(
            views,
            ["PMI callouts", "PMI callouts (2)", "Notes"],
            "write {i}"
        );
        assert_eq!(cameras, 2, "write {i}");
        let counts = (names, cameras);
        match &first {
            None => first = Some(counts),
            Some(first) => assert_eq!(&counts, first, "write {i}"),
        }
    }
    // A relabelled datum's symbol shows the new letter: no graphic presenting it is kept,
    // whatever features its links also reach, and the other datums keep theirs. Also on NIST
    // CTC-01, whose symbols are linked through further features and a plain shape aspect.
    let ctc = Document::parse(bytes(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/ap242/nist/nist_ctc_01_asme1_ap242-e1.stp.gz"),
    ))
    .unwrap();
    let ctc_semantic = {
        let defs = step::read_part_definitions(ctc.bytes()).unwrap();
        let read = pmi::read(&ctc, &defs).unwrap();
        json::identify(read.parts[0].clone(), Some(&read.identifiers.parts[0])).unwrap()
    };
    for (doc, mut semantic) in [(doc, semantic), (ctc, ctc_semantic)] {
        let datum = semantic.pmi.datums[0].clone();
        semantic.pmi.datums[0] = pmi::Datum::new(
            pmi::DatumLabel::new("Q").unwrap(),
            datum.feature(),
            datum.targets().to_vec(),
        )
        .unwrap();
        let defs = step::read_part_definitions(doc.bytes()).unwrap();
        let before = pmi::read(&doc, &defs).unwrap();
        let (b, _) = json::write(
            &doc,
            &defs,
            &[(PartId(0), semantic)],
            pmi::write::PresentationPolicy::RemovePresentation,
        )
        .unwrap();
        let doc = Document::parse(b).unwrap();
        let read = pmi::read(&doc, &defs).unwrap();
        // The datum symbols of each datum, by id: linked through its datum feature, and not
        // a dimension or tolerance on that feature.
        let presenting = |read: &pmi::PmiRead| -> Vec<BTreeSet<u64>> {
            (0..read.parts[0].datums.len())
                .map(|d| {
                    read.callouts
                        .iter()
                        .filter(|c| {
                            c.links.iter().any(|l| {
                                l.entity.contains("datum_feature")
                                    && l.targets.iter().any(|t| {
                                        t.item == pmi::PresentedItem::Datum(pmi::DatumId(d))
                                    })
                            }) && !c.links.iter().any(|l| {
                                l.targets.iter().any(|t| {
                                    matches!(
                                        t.item,
                                        pmi::PresentedItem::Dimension(_)
                                            | pmi::PresentedItem::Tolerance(_)
                                    )
                                })
                            })
                        })
                        .map(|c| c.id)
                        .collect()
                })
                .collect()
        };
        let (old, new) = (presenting(&before), presenting(&read));
        assert_eq!(new[0].len(), 1, "{new:?}");
        assert!(
            new[0].is_disjoint(&old[0]),
            "the old symbol is gone: {new:?}"
        );
        assert_eq!(old[1..], new[1..], "the other datums keep their graphics");
    }
}

/// #418: saving a part again keeps its views. Specify writes a bare part by Replace, and saves
/// a change as specify-pmi's `kernel_write` does: the changed item taken out (`removal::plan`,
/// adding only what it would empty), then one Add of the new item (the file keeps the others;
/// an Add does not state again what the file states). On the plate: three surface-finish changes (the general-notes block),
/// the general tolerance changed, the holes' position tolerances changed (callouts), and a
/// dimension removed with nothing new. On GRM-01's shank, whose thread links its own feature
/// definition (as Specify's do), an Add of one note. After each, the views are those the
/// Replace wrote, nothing dangles, and the PMI reads back with the change.
#[test]
fn saving_changes_keeps_the_written_views() {
    use haecceity::p21::{Attribute, Edit};
    use haecceity::removal::{self, PresentationPolicy as Policy};
    let write = |doc: &Document, pmi: pmi::PartPmi, mode| {
        let defs = step::read_part_definitions(doc.bytes()).unwrap();
        let (edit, _) = pmi::write::write(
            doc,
            &defs,
            &[(PartId(0), pmi)],
            mode,
            pmi::write::PresentationPolicy::RemovePresentation,
        )
        .unwrap();
        Document::parse(doc.apply(&edit).unwrap().bytes).unwrap()
    };
    let read = |doc: &Document| {
        let defs = step::read_part_definitions(doc.bytes()).unwrap();
        pmi::read(doc, &defs).unwrap()
    };
    // Take out `seeds` (and the descriptions on them), then Add what `change` makes.
    let save = |doc: Document, mut seeds: BTreeSet<u64>, change: &dyn Fn(&mut pmi::PartPmi)| {
        let mut doc = doc;
        let descriptions: Vec<u64> = doc
            .ids()
            .filter(|&id| {
                matches!(doc.get(id), Some(haecceity::p21::RawEntity::Simple { name, attributes, .. })
                    if (name == "DESCRIPTION_ATTRIBUTE" || name == "ID_ATTRIBUTE")
                        && matches!(attributes.get(1), Some(Attribute::EntityRef(t)) if seeds.contains(t)))
            })
            .collect();
        seeds.extend(descriptions);
        if !seeds.is_empty() {
            let plan = loop {
                match removal::plan(&doc, &seeds, Policy::RemovePresentation) {
                    Ok(plan) => break plan,
                    Err(r)
                        if r.blockers.is_empty()
                            && r.missing.is_empty()
                            && r.infrastructure.is_empty()
                            && r.anchored.is_empty()
                            && r.emptied.iter().any(|e| !seeds.contains(&e.id)) =>
                    {
                        seeds.extend(r.emptied.iter().map(|e| e.id));
                    }
                    Err(r) => panic!("{r}"),
                }
            };
            let mut edit = Edit::new();
            plan.into_edit(&mut edit);
            doc = Document::parse(doc.apply(&edit).unwrap().bytes).unwrap();
        }
        let mut pmi = pmi::PartPmi::default();
        change(&mut pmi);
        write(&doc, pmi, pmi::write::Mode::Add)
    };
    // The views as written, and every reference resolving.
    let check = |doc: &Document, written: &(Vec<(String, usize)>, usize), label: &str| {
        let mut all = vec![];
        for id in doc.ids() {
            haecceity::p21::visit_attributes(doc.get(id).unwrap(), &mut |a| {
                if let Attribute::EntityRef(r) = a {
                    all.push(*r);
                }
            });
        }
        assert!(
            all.iter().all(|id| doc.get(*id).is_some()),
            "{label}: dangling reference"
        );
        let (models, cameras) = views(doc);
        let names = |m: &[(String, usize)]| m.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>();
        assert_eq!(names(&models), names(&written.0), "{label}");
        assert_eq!(cameras, written.1, "{label}");
        assert!(
            models.iter().all(|(_, items)| *items > 1),
            "{label}: {models:?}"
        );
    };

    let plate = Document::parse(bytes(
        &root().join("one-engine/mounting-plate.specify.step.gz"),
    ))
    .unwrap();
    let mut doc = write(
        &plate,
        read(&plate).parts[0].clone(),
        pmi::write::Mode::Replace,
    );
    let written = views(&doc);
    assert_eq!(
        written
            .0
            .iter()
            .map(|(n, _)| n.as_str())
            .collect::<Vec<_>>(),
        ["PMI callouts", "Notes"]
    );
    for ra in ["1.6", "0.8", "3.2"] {
        let before = read(&doc);
        let k = before.parts[0]
            .surface_textures
            .iter()
            .position(|s| s.on.is_none())
            .unwrap();
        let mut texture = before.parts[0].surface_textures[k].clone();
        texture.parameters[0].value = pmi::Length::new(
            pmi::Decimal::parse(ra).unwrap(),
            pmi::LengthUnit::Micrometre,
        );
        let seeds = before.provenance.parts[0].surface_textures[k]
            .iter()
            .copied()
            .collect();
        doc = save(doc, seeds, &|p| p.surface_textures.push(texture.clone()));
        check(&doc, &written, &format!("Ra {ra}"));
        let got = read(&doc).parts[0].clone();
        let part_wide: Vec<_> = got
            .surface_textures
            .iter()
            .filter(|s| s.on.is_none())
            .collect();
        assert_eq!(part_wide, [&texture], "Ra {ra}");
    }
    // The general tolerance changed.
    let before = read(&doc);
    let general = pmi::GeneralTolerance::Class {
        text: "ISO 2768-f".into(),
        standard: pmi::standards::Iso2768::recognise("ISO 2768-f"),
    };
    let seeds = before.provenance.parts[0].general[0]
        .iter()
        .copied()
        .collect();
    doc = save(doc, seeds, &|p| p.general.push(general.clone()));
    check(&doc, &written, "general tolerance");
    assert_eq!(read(&doc).parts[0].general, std::slice::from_ref(&general));
    // The holes' position tolerances changed (they share their datum system, so they go
    // together): callouts, not notes.
    let before = read(&doc);
    let positions: Vec<usize> = (0..before.parts[0].tolerances.len())
        .filter(|&t| before.parts[0].tolerances[t].kind == pmi::ToleranceKind::Position)
        .collect();
    assert!(!positions.is_empty());
    let changed: Vec<_> = positions
        .iter()
        .map(|&t| {
            let mut changed = before.parts[0].tolerances[t].clone();
            changed.magnitude = Some(pmi::Value::length(
                pmi::Decimal::parse("0.3").unwrap(),
                pmi::LengthUnit::Millimetre,
            ));
            changed
        })
        .collect();
    let seeds = positions
        .iter()
        .flat_map(|&t| before.provenance.parts[0].tolerances[t].iter().copied())
        .collect();
    // With the features and datums they name, which the file states already.
    let (features, datums) = (
        before.parts[0].features.clone(),
        before.parts[0].datums.clone(),
    );
    doc = save(doc, seeds, &|p| {
        p.features = features.clone();
        p.datums = datums.clone();
        p.tolerances.extend(changed.iter().cloned());
    });
    check(&doc, &written, "position tolerances");
    let got = read(&doc).parts[0].tolerances.clone();
    assert!(changed.iter().all(|c| got.contains(c)), "{got:?}");
    // A dimension removed, nothing new.
    let before = read(&doc);
    let last = before.parts[0].dimensions.len() - 1;
    // With the notes on it, as Specify gives way to them.
    let mut seeds: BTreeSet<u64> = before.provenance.parts[0].dimensions[last]
        .iter()
        .copied()
        .collect();
    for (i, set) in before.parts[0].attributes.iter().enumerate() {
        if set.on == Some(pmi::NoteOwner::Dimension(pmi::DimensionId(last))) {
            seeds.extend(before.provenance.parts[0].attributes[i].iter().copied());
        }
    }
    doc = save(doc, seeds, &|_| {});
    check(&doc, &written, "removal");
    assert_eq!(read(&doc).parts[0].dimensions.len(), last);

    // GRM-01's shank, written by Replace with its thread, then an Add of one note.
    let shank =
        Document::parse(bytes(&root().join("thread-callouts/GRM-01_shank.step.gz"))).unwrap();
    let defs = step::read_part_definitions(shank.bytes()).unwrap();
    let semantic = json::from_str(
        std::str::from_utf8(&bytes(
            &root().join("thread-callouts/GRM-01_shank.step.pmi.json.gz"),
        ))
        .unwrap(),
        &json::Anchors::read(&shank, &defs[0]),
    )
    .unwrap();
    assert!(!semantic.pmi.threads.is_empty());
    let doc = write(&shank, semantic.pmi, pmi::write::Mode::Replace);
    let written = views(&doc);
    let doc = save(doc, BTreeSet::new(), &|p| {
        p.notes
            .push(pmi::Note::new("semantic text".into(), "DEBURR".into()))
    });
    check(&doc, &written, "shank note");
}

/// By-form read-back, the fallback behind the file's own placeholders: a file `pmi::write`
/// writes for a bare part's PMI (the mounting plate, GRM-03) reads back, for every graphic the
/// layout generates, the generated graphic's polyline roles, with the text placements of its
/// placeholders; with the placeholders stripped from its bytes, the generated text placements
/// by form; and with its strokes nudged as well, neither.
#[test]
fn a_written_file_reads_back_its_roles_and_text_placements_by_form() {
    use haecceity::p21::{Attribute as A, Edit, RawEntity};
    use pmi::write::{Mode, PresentationPolicy};
    let plate = {
        let doc = Document::parse(bytes(
            &root().join("one-engine/mounting-plate.specify.step.gz"),
        ))
        .unwrap();
        let defs = step::read_part_definitions(doc.bytes()).unwrap();
        let p = pmi::read(&doc, &defs).unwrap().parts[0].clone();
        let (edit, _) = pmi::write(
            &doc,
            &defs,
            &[(PartId(0), pmi::PartPmi::default())],
            Mode::Remove,
            PresentationPolicy::RemovePresentation,
        )
        .unwrap();
        (Document::parse(doc.apply(&edit).unwrap().bytes).unwrap(), p)
    };
    let thumb = (
        Document::parse(bytes(
            &root().join("thread-callouts/GRM-03_thumbwheel_drive_screw.step.gz"),
        ))
        .unwrap(),
        thumbwheel().0.pmi,
    );
    for (name, (doc, p)) in [("mounting plate", plate), ("GRM-03", thumb)] {
        let defs = step::read_part_definitions(doc.bytes()).unwrap();
        let (edit, _) = pmi::write(
            &doc,
            &defs,
            &[(PartId(0), p)],
            Mode::Add,
            PresentationPolicy::RemovePresentation,
        )
        .unwrap();
        let written = doc.apply(&edit).unwrap().bytes;
        // Read as a caller would: plain, by form, and the layout's own graphics for the file's PMI.
        let read_back = |bytes: Vec<u8>| {
            let doc = Document::parse(bytes).unwrap();
            let defs = step::read_part_definitions(doc.bytes()).unwrap();
            let read = pmi::read(&doc, &defs).unwrap();
            let semantic =
                json::identify(read.parts[0].clone(), Some(&read.identifiers.parts[0])).unwrap();
            let shape = step::read_part(doc.bytes(), &defs[0]).unwrap();
            let plain = presentation::read(&doc, &read, PartId(0), &semantic).unwrap();
            let by_form =
                presentation::read_with_form(&doc, &read, PartId(0), &semantic, &shape).unwrap();
            let generated = presentation::generated(&semantic, &shape).unwrap();
            (doc, plain, by_form, generated)
        };
        // Each generated graphic with ink, and the file graphic of its item with the same roles.
        let matched = |by_form: &Presentation, generated: &Presentation| {
            let mut seen = BTreeSet::new();
            let mut pairs = Vec::new();
            for (key, graphics) in &generated.items {
                for g in graphics {
                    if g.polylines.is_empty() || !seen.insert(g.id.clone()) {
                        continue;
                    }
                    let file = by_form.items[key]
                        .iter()
                        .find(|f| {
                            f.polyline_roles.is_some() && f.polylines.len() == g.polylines.len()
                        })
                        .unwrap_or_else(|| panic!("{name}: {} {key} not matched by form", g.name));
                    assert_eq!(file.polyline_roles, g.polyline_roles, "{name}: {}", g.name);
                    pairs.push((key.clone(), g.clone(), file.clone()));
                }
            }
            assert!(pairs.len() >= 9, "{name}: {} graphics", pairs.len());
            pairs
        };
        // 1. As written: roles by form, text placements from the file's placeholders.
        let (_, plain, by_form, generated) = read_back(written.clone());
        let mut placeholders = 0;
        for (key, g, file) in matched(&by_form, &generated) {
            let as_read = plain.items[&key].iter().find(|f| f.id == file.id).unwrap();
            assert_eq!(as_read.polylines, file.polylines, "{name}: strokes kept");
            if !as_read.text_placements.is_empty() {
                placeholders += 1;
                assert_eq!(file.text_placements, as_read.text_placements);
            } else {
                assert_eq!(file.text_placements, g.text_placements);
            }
        }
        assert!(placeholders > 0, "{name}: no placeholder placements");
        // 2. Placeholders stripped from the bytes: the generated text placements, by form.
        let stripped = String::from_utf8(written.clone())
            .unwrap()
            .replace(
                "ANNOTATION_PLACEHOLDER_OCCURRENCE(",
                "STRIPPED_PLACEHOLDER_OCCURRENCE(",
            )
            .into_bytes();
        let (stripped_doc, plain, by_form, generated) = read_back(stripped);
        assert!(
            plain
                .items
                .values()
                .flatten()
                .all(|g| g.text_placements.is_empty()),
            "{name}: placeholders left"
        );
        for (_, g, file) in matched(&by_form, &generated) {
            assert_eq!(
                file.text_placements, g.text_placements,
                "{name}: {}",
                g.name
            );
            assert_eq!(file.text, g.text, "{name}: {}", g.name);
        }
        // 3. Every stroke also nudged by 1 µm: nothing by form.
        let mut nudge = Edit::new();
        for id in stripped_doc.ids() {
            if let Some(RawEntity::Simple {
                name, attributes, ..
            }) = stripped_doc.get(id)
                && name.eq_ignore_ascii_case("coordinates_list")
            {
                let mut attributes = attributes.clone();
                if let A::List(points) = &mut attributes[2] {
                    for p in points {
                        if let A::List(xyz) = p
                            && let A::Real(x) = &mut xyz[0]
                        {
                            *x += 1e-3;
                        }
                    }
                }
                nudge.replace(id, haecceity::p21::simple(name, attributes));
            }
        }
        let nudged = stripped_doc.apply(&nudge).unwrap().bytes;
        let (_, plain, by_form, _) = read_back(nudged);
        assert_eq!(by_form, plain, "{name}: nudged strokes matched by form");
    }
}
