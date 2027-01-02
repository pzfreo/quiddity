//! The AP242 PMI writer: written PMI reads back as written, the original file's bytes are
//! kept, and every row of the design's Anti-requirements table has its test, named after it.

mod common;

use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};

use haecceity::express;
use haecceity::p21::{Attribute, Document, RawEntity};
use haecceity::pmi::write::{
    ItemRef, Mode, PresentationPolicy, SchemaChange, WriteError, WriteReport, differences,
    differences_as_stated,
};
use haecceity::pmi::{self, *};
use haecceity::step::{PartDefinition, read_part_definitions};

fn file_bytes(path: &Path) -> Vec<u8> {
    let raw = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    if path.extension().is_some_and(|e| e == "gz") {
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(raw.as_slice())
            .read_to_end(&mut out)
            .unwrap();
        out
    } else {
        raw
    }
}

struct File {
    parts: Vec<PartDefinition>,
    doc: Document,
}

fn open(path: &Path) -> File {
    let bytes = file_bytes(path);
    let parts = read_part_definitions(&bytes).expect("part definitions");
    let doc = Document::parse(bytes).expect("document");
    File { parts, doc }
}

fn fixture(rel: &str) -> File {
    open(&common::fixtures().join(rel))
}

/// A specify-core-written part, whose PMI each test replaces with its own.
fn spool() -> File {
    fixture("ap242/specify/spool_fits.step.gz")
}

fn gap_spool() -> File {
    let f = spool();
    let mut edit = haecceity::p21::Edit::new();
    edit.set_file_schema(vec![express::TARGET_SCHEMA.into()]);
    open_bytes(f.doc.apply(&edit).unwrap().bytes)
}

fn dec(t: &str) -> Decimal {
    Decimal::parse(t).unwrap()
}

fn mm(t: &str) -> Value {
    Value::length(dec(t), LengthUnit::Millimetre)
}

fn length(t: &str, unit: LengthUnit) -> Length {
    Length::new(dec(t), unit)
}

fn faces(f: &[usize]) -> Feature {
    Feature::Items(f.iter().map(|&i| Anchor::Face(FaceIndex(i))).collect())
}

fn label(l: &str) -> DatumLabel {
    DatumLabel::new(l).unwrap()
}

fn datum(l: &str, f: usize) -> Datum {
    Datum::new(label(l), Some(FeatureId(f)), Vec::new()).unwrap()
}

fn system(datums: &[usize]) -> DatumSystem {
    DatumSystem::new(
        datums
            .iter()
            .map(|&d| {
                let mut built = Compartment::default();
                built.references = vec![DatumReference::new(DatumId(d))];
                built
            })
            .collect(),
    )
    .unwrap()
}

fn tolerance(kind: ToleranceKind, target: ToleranceTarget, magnitude: &str) -> GeometricTolerance {
    {
        let mut built = GeometricTolerance::new(kind, target);
        built.magnitude = Some(mm(magnitude));
        built
    }
}

fn size(feature: usize, nominal: &str, tolerance: DimTolerance) -> Dimension {
    {
        let mut built = Dimension::new(
            DimensionKind::Size {
                feature: FeatureId(feature),
                kind: SizeKind::Diameter,
                path: None,
                angle: None,
            },
            tolerance,
        );
        built.nominal = Some(mm(nominal));
        built
    }
}

fn bounds(upper: &str, lower: &str) -> Bounds {
    Bounds::new(mm(upper), mm(lower)).unwrap()
}

fn fit(class: &str) -> Iso286Class {
    let split = class.find(|c: char| c.is_ascii_digit()).unwrap();
    Iso286Class::new(
        FundamentalDeviation::parse(&class[..split]).unwrap(),
        ToleranceGrade::parse(&class[split..]).unwrap(),
    )
}

struct Written {
    doc: Document,
    read: PmiRead,
    report: WriteReport,
    /// The original's largest id: added instances are above it.
    max: u64,
}

impl Written {
    /// The added instances.
    fn added(&self) -> Vec<u64> {
        self.doc.ids().filter(|&id| id > self.max).collect()
    }

    fn text(&self, id: u64) -> String {
        String::from_utf8_lossy(&self.doc.bytes()[self.doc.span(id).unwrap()]).into_owned()
    }

    fn names(&self, id: u64) -> Vec<String> {
        match self.doc.get(id).unwrap() {
            RawEntity::Simple { name, .. } => vec![name.to_ascii_lowercase()],
            RawEntity::Complex { parts, .. } => {
                parts.iter().map(|p| p.name.to_ascii_lowercase()).collect()
            }
        }
    }
}

fn write(f: &File, pmi: &[(PartId, PartPmi)], mode: Mode) -> Result<Written, WriteError> {
    let (edit, report) = pmi::write(
        &f.doc,
        &f.parts,
        pmi,
        mode,
        PresentationPolicy::RemovePresentation,
    )?;
    let bytes = f.doc.apply(&edit).unwrap().bytes;
    let parts = read_part_definitions(&bytes).unwrap();
    let doc = Document::parse(bytes).unwrap();
    let read = pmi::read(&doc, &parts).unwrap();
    Ok(Written {
        doc,
        read,
        report,
        max: f.doc.max_id(),
    })
}

/// #418: whether `id` is a written "PMI callouts" model (named so, holding its own camera)
/// that `after` only extends with more items: Add puts its callouts there.
fn extends_written_callouts(before: &Document, after: &Document, id: u64) -> bool {
    let (
        Some(RawEntity::Simple {
            name,
            attributes: x,
            ..
        }),
        Some(RawEntity::Simple { attributes: y, .. }),
    ) = (before.get(id), after.get(id))
    else {
        return false;
    };
    let ([Attribute::String(n), Attribute::List(old), c], [m, Attribute::List(new), d]) =
        (x.as_slice(), y.as_slice())
    else {
        return false;
    };
    let camera = old.iter().any(|a| {
        matches!(a, Attribute::EntityRef(c) if matches!(before.get(*c),
            Some(RawEntity::Simple { name, attributes, .. })
                if name == "CAMERA_MODEL_D3" && attributes.first() == Some(&Attribute::String(n.clone()))))
    });
    name == "DRAUGHTING_MODEL"
        && n.starts_with("PMI callouts")
        && camera
        && m == &x[0]
        && c == d
        && new.len() > old.len()
        && new.starts_with(old)
}

/// The ids a write rewrote must be written "PMI callouts" models it only extended (#418).
fn assert_rewrites_only_extend_callouts(before: &Document, after: &Written) {
    for &id in &after.report.rewritten {
        assert!(
            extends_written_callouts(before, &after.doc, id),
            "#{id} rewritten"
        );
    }
}

/// Original instance text, including producer spelling/spacing, must survive at its id.
fn assert_original_entities_unchanged(before: &Document, after: &Document) {
    for id in before
        .ids()
        .filter(|&id| !extends_written_callouts(before, after, id))
    {
        let span = after
            .span(id)
            .unwrap_or_else(|| panic!("original #{id} removed"));
        assert_eq!(
            &before.bytes()[before.span(id).unwrap()],
            &after.bytes()[span],
            "original #{id} rewritten"
        );
    }
}

/// A file's saved views but the writer's "PMI callouts" models, each a view since it has a
/// camera (#407): the Notes and foreign views these tests are about, in the reader's order.
#[cfg(feature = "presentation")]
fn views_but_callouts(views: &[SavedView]) -> Vec<SavedView> {
    views
        .iter()
        .filter(|v| !v.name.starts_with("PMI callouts"))
        .cloned()
        .collect()
}

/// Pin the only original DATA edits permitted when Add reuses our Notes view.
#[cfg(feature = "presentation")]
fn assert_notes_add_preserves_other_bytes(before: &Document, view: &SavedView, after: &Written) {
    use common::pmi_usage::reference;
    let r = |id, entity, attribute| reference(before, id, entity, attribute).unwrap();
    let vrs = r(view.camera, "camera_model_d3", "view_reference_system");
    let volume = r(view.camera, "camera_model_d3", "perspective_of_volume");
    let window = r(volume, "view_volume", "view_window");
    let placement = r(window, "planar_box", "placement");
    let removed = BTreeSet::from([
        view.camera,
        vrs,
        volume,
        window,
        placement,
        r(vrs, "placement", "location"),
        r(vrs, "axis2_placement_3d", "axis"),
        r(vrs, "axis2_placement_3d", "ref_direction"),
        r(placement, "placement", "location"),
        r(placement, "axis2_placement_3d", "axis"),
        r(placement, "axis2_placement_3d", "ref_direction"),
    ]);
    assert_eq!(removed.len(), 11, "exact private camera support");
    let mut rewritten = BTreeSet::from([view.id, view.representation]);
    rewritten.extend(
        before
            .ids()
            .filter(|&id| extends_written_callouts(before, &after.doc, id)),
    );
    assert_eq!(
        after.report.removed,
        removed.iter().copied().collect::<Vec<_>>()
    );
    assert_eq!(
        after.report.rewritten,
        rewritten.iter().copied().collect::<Vec<_>>()
    );
    let excluded: BTreeSet<_> = removed.union(&rewritten).copied().collect();
    assert_eq!(excluded.len(), 13 + rewritten.len() - 2);
    for id in before.ids().filter(|id| !excluded.contains(id)) {
        let span = after
            .doc
            .span(id)
            .unwrap_or_else(|| panic!("original #{id} removed"));
        assert_eq!(
            &before.bytes()[before.span(id).unwrap()],
            &after.doc.bytes()[span],
            "original #{id} rewritten"
        );
    }
}

/// Writes `p` as part 0's PMI (replacing what it had) and checks it reads back as written,
/// with no finding about what was written.
fn written(f: &File, p: &PartPmi) -> Written {
    let w = write(f, &[(PartId(0), p.clone())], Mode::Replace)
        .unwrap_or_else(|e| panic!("not written: {e}"));
    assert_reads_back(&w, PartId(0), p);
    w
}

/// `pmi::verify` of a replace of part 0's PMI with `p` (written into `f`, read back as `w`).
fn assert_verified(f: &File, w: &Written, p: &PartPmi) {
    assert_verified_as(f, w, p, Mode::Replace);
}

/// `pmi::verify` of a write of part 0's PMI `p` with `mode`.
fn assert_verified_as(f: &File, w: &Written, p: &PartPmi, mode: Mode) {
    let before = pmi::read(&f.doc, &f.parts).unwrap();
    let parts = read_part_definitions(w.doc.bytes()).unwrap();
    let v = pmi::verify(
        pmi::Snapshot::new(&f.doc, &f.parts, &before),
        &f.doc,
        &[(PartId(0), p.clone())],
        mode,
        pmi::Snapshot::new(&w.doc, &parts, &w.read),
    );
    assert!(v.is_ok(), "{:?}", v.into_result());
}

fn assert_reads_back(w: &Written, part: PartId, p: &PartPmi) {
    let d = differences_as_stated(&pmi::write::standard_form(p), &w.read.parts[part.0]);
    assert!(
        d.is_empty(),
        "read back differs:\n{}\nfindings: {:#?}",
        d.join("\n"),
        w.read
            .findings
            .iter()
            .filter(|f| f.kind != FindingKind::Fact && f.ids.iter().any(|&id| id > w.max))
            .collect::<Vec<_>>()
    );
    let on_written: Vec<&Finding> = w
        .read
        .findings
        .iter()
        .filter(|f| f.kind != FindingKind::Fact && f.ids.iter().any(|&id| id > w.max))
        .collect();
    assert!(
        on_written.is_empty(),
        "findings on written instances: {on_written:#?}"
    );
    let facts: Vec<_> = w
        .read
        .findings
        .iter()
        .filter(|f| {
            f.kind == FindingKind::Fact
                && f.part == Some(part)
                && f.ids.iter().any(|&id| id > w.max)
        })
        .collect();
    let projected_without_geometry = p
        .tolerances
        .iter()
        .filter(|t| {
            t.zone
                .as_ref()
                .and_then(|z| z.projected.as_ref())
                .is_some_and(|z| z.end.is_none())
        })
        .count();
    assert_eq!(facts.len(), projected_without_geometry);
    assert!(facts.iter().all(|f| f.entity == "projected_zone_definition"
        && f.detail == "projected zone states a projection-end shape aspect with no geometry"));
}

/// Four planar features, datums A–D on them.
fn four_datums() -> PartPmi {
    {
        let mut built = PartPmi::default();
        built.features = vec![faces(&[0]), faces(&[1]), faces(&[2]), faces(&[3])];
        built.datums = vec![datum("A", 0), datum("B", 1), datum("C", 2), datum("D", 3)];
        built
    }
}

// ---------------------------------------------------------------------------------------------
// Anti-requirements, one test per row (design: Anti-requirements)
// ---------------------------------------------------------------------------------------------

/// Datum precedence on the datum (one label per letter per tolerance): A|B, B|C|A and D|B|C on
/// one part read back exactly, with one DATUM per letter in the file.
#[test]
fn datum_precedence_is_the_systems_not_the_datums() {
    let mut p = four_datums();
    p.features.push(faces(&[4]));
    for (sys, kind) in [
        (vec![0, 1], ToleranceKind::Perpendicularity),
        (vec![1, 2, 0], ToleranceKind::Parallelism),
        (vec![3, 1, 2], ToleranceKind::Position),
    ] {
        let mut t = tolerance(kind, ToleranceTarget::Feature(FeatureId(4)), "0.1");
        t.datums = Some(system(&sys));
        p.tolerances.push(t);
    }
    let w = written(&spool(), &p);
    for l in ["A", "B", "C", "D"] {
        let n = w
            .added()
            .into_iter()
            .filter(|&id| w.names(id) == ["datum"] && w.text(id).contains(&format!("'{l}')")))
            .count();
        assert_eq!(n, 1, "datum {l} written {n} times");
    }
    let systems: Vec<String> = w.read.parts[0]
        .tolerances
        .iter()
        .map(|t| {
            t.datums
                .as_ref()
                .unwrap()
                .compartments()
                .iter()
                .map(|c| {
                    w.read.parts[0].datums[c.references[0].datum.0]
                        .label()
                        .to_string()
                })
                .collect::<Vec<_>>()
                .join("|")
        })
        .collect();
    let mut systems = systems;
    systems.sort();
    assert_eq!(systems, ["A|B", "B|C|A", "D|B|C"]);
}

/// Lower deviation negated: +0.1/−0.05 and g6 (−0.009/−0.025) round trip, written as signed
/// offsets.
#[test]
fn lower_deviations_keep_their_sign() {
    let p = {
        let mut built = PartPmi::default();
        built.features = vec![faces(&[0]), faces(&[1])];
        built.dimensions = vec![
            size(0, "20.", DimTolerance::Deviations(bounds("0.1", "-0.05"))),
            size(
                1,
                "70.",
                DimTolerance::Deviations(bounds("-0.009", "-0.025")),
            ),
        ];
        built
    };
    let w = written(&spool(), &p);
    let values: Vec<String> = w
        .added()
        .into_iter()
        .filter(|&id| w.names(id) == ["tolerance_value"])
        .map(|id| {
            let RawEntity::Simple { attributes, .. } = w.doc.get(id).unwrap() else {
                unreachable!()
            };
            attributes
                .iter()
                .map(|a| match a {
                    Attribute::EntityRef(m) => w.text(*m),
                    _ => panic!("tolerance_value bound is not a measure"),
                })
                .collect::<Vec<_>>()
                .join(" / ")
        })
        .collect();
    assert_eq!(values.len(), 2);
    assert!(
        values
            .iter()
            .any(|v| v.contains("LENGTH_MEASURE(-0.05)") && v.contains("LENGTH_MEASURE(0.1)")),
        "{values:?}"
    );
    assert!(
        values
            .iter()
            .any(|v| v.contains("LENGTH_MEASURE(-0.025)") && v.contains("LENGTH_MEASURE(-0.009)")),
        "{values:?}"
    );
}

/// Both deviations below nominal unreadable: g6 and f7 (−0.020/−0.041) are written and read.
#[test]
fn deviations_both_below_nominal_are_written_and_read() {
    let p = {
        let mut built = PartPmi::default();
        built.features = vec![faces(&[0]), faces(&[1])];
        built.dimensions = vec![
            size(
                0,
                "70.",
                DimTolerance::Deviations(bounds("-0.010", "-0.029")),
            ),
            size(
                1,
                "20.",
                DimTolerance::Deviations(bounds("-0.020", "-0.041")),
            ),
        ];
        built
    };
    written(&spool(), &p);
}

/// ISO 286 grade written wrongly (fits as bare limits): Ø20 H7, Ø70 g6 and Ø20 H7
/// (20.000/20.021) read back as fits, `LIMITS_AND_FITS('H','hole','7','')`.
#[test]
fn iso286_fits_are_written_as_fits() {
    let p = {
        let mut built = PartPmi::default();
        built.features = vec![faces(&[0]), faces(&[1]), faces(&[2])];
        built.dimensions = vec![
            size(
                0,
                "20.",
                DimTolerance::Fit {
                    class: fit("H7"),
                    limits: None,
                },
            ),
            size(
                1,
                "70.",
                DimTolerance::Fit {
                    class: fit("g6"),
                    limits: None,
                },
            ),
            size(
                2,
                "20.",
                DimTolerance::Fit {
                    class: fit("H7"),
                    limits: Some(bounds("20.021", "20.000")),
                },
            ),
        ];
        built
    };
    let w = written(&spool(), &p);
    let fits: Vec<String> = w
        .added()
        .into_iter()
        .filter(|&id| w.names(id) == ["limits_and_fits"])
        .map(|id| w.text(id))
        .collect();
    assert_eq!(fits.len(), 3);
    assert_eq!(
        fits.iter()
            .filter(|t| t.contains("('H','hole','7','')"))
            .count(),
        2,
        "{fits:?}"
    );
    assert_eq!(
        fits.iter()
            .filter(|t| t.contains("('g','shaft','6','')"))
            .count(),
        1,
        "{fits:?}"
    );
    assert!(
        w.read.parts[0]
            .dimensions
            .iter()
            .all(|d| matches!(d.tolerance, DimTolerance::Fit { .. }))
    );
}

/// Tolerance unit taken from the last dimension written (1000×): tolerances on a part with no
/// dimension carry their own unit; millimetre values written into an inch-context part (NIST
/// STC-06) keep their unit and their text.
#[test]
fn tolerance_units_are_each_values_own() {
    // No dimension at all: a flatness and a position in millimetres, a profile in inches.
    let mut p = four_datums();
    p.tolerances.push(tolerance(
        ToleranceKind::Flatness,
        ToleranceTarget::Feature(FeatureId(0)),
        "0.05",
    ));
    let mut inch = tolerance(
        ToleranceKind::SurfaceProfile,
        ToleranceTarget::Feature(FeatureId(1)),
        "0.002",
    );
    inch.magnitude = Some(Value::length(dec("0.002"), LengthUnit::Inch));
    p.tolerances.push(inch);
    written(&spool(), &p);

    // Millimetre values onto an inch part, beside its own PMI.
    let f = fixture("ap242/nist/nist_stc_06_asme1_ap242-e3.stp.gz");
    let free = free_faces(&f, 0, 2);
    let new = {
        let mut built = PartPmi::default();
        built.features = vec![faces(&[free[0]]), faces(&[free[1]])];
        built.dimensions = vec![size(
            1,
            "12.5",
            DimTolerance::Deviations(bounds("0.1", "-0.05")),
        )];
        built.tolerances = vec![tolerance(
            ToleranceKind::Flatness,
            ToleranceTarget::Feature(FeatureId(0)),
            "0.0030",
        )];
        built
    };
    let w = write(&f, &[(PartId(0), new.clone())], Mode::Add).unwrap_or_else(|e| panic!("{e}"));
    let after = &w.read.parts[0];
    let flat = after
        .tolerances
        .iter()
        .find(|t| {
            t.kind == ToleranceKind::Flatness
                && t.magnitude
                    .as_ref()
                    .is_some_and(|m| m.decimal().as_str() == "0.0030")
        })
        .expect("the flatness reads back");
    assert_eq!(
        flat.magnitude.as_ref().unwrap().as_length().unwrap().unit,
        LengthUnit::Millimetre
    );
    let dim = after
        .dimensions
        .iter()
        .find(|d| {
            d.nominal
                .as_ref()
                .is_some_and(|n| n.decimal().as_str() == "12.5")
        })
        .expect("the dimension reads back");
    assert_eq!(
        dim.nominal.as_ref().unwrap().as_length().unwrap().unit,
        LengthUnit::Millimetre
    );
    assert_eq!(
        dim.tolerance,
        DimTolerance::Deviations(bounds("0.1", "-0.05"))
    );
}

/// Values changed by unit conversion: written in their own unit with their own digits (every
/// inch NIST file's values keep their text: `pmi_roundtrip.rs`); here stated texts that a
/// conversion or shortest-form printing would change.
#[test]
fn values_keep_their_stated_text() {
    let p = {
        let mut built = PartPmi::default();
        built.features = vec![faces(&[0]), faces(&[1])];
        built.dimensions = vec![{
            let mut built = size(0, "1.", DimTolerance::None);
            built.nominal = Some(Value::length(dec("0.3750"), LengthUnit::Inch));
            built.tolerance = DimTolerance::Deviations(
                Bounds::new(
                    Value::length(dec("0.0030"), LengthUnit::Inch),
                    Value::length(dec("-0.0010"), LengthUnit::Inch),
                )
                .unwrap(),
            );
            built
        }];
        built.tolerances = vec![tolerance(
            ToleranceKind::Flatness,
            ToleranceTarget::Feature(FeatureId(1)),
            "2.50E-02",
        )];
        built
    };
    let w = written(&spool(), &p);
    let text: String = w.added().into_iter().map(|id| w.text(id)).collect();
    for t in ["(0.3750)", "(0.0030)", "(-0.0010)", "(2.50E-02)", "'INCH'"] {
        assert!(text.contains(t), "{t} not written");
    }
}

/// PMI that has been read cannot be written back: read → replace → read of a specify-core file
/// is the same PMI (every file: `pmi_roundtrip.rs`).
#[test]
fn pmi_read_is_written_back() {
    let f = spool();
    let r = pmi::read(&f.doc, &f.parts).unwrap();
    let mut p = r.parts[0].clone();
    p.notes.clear(); // decision 5: the text route is not written
    written(&f, &p);
}

/// Malformed RUNOUT_ZONE_DEFINITION: the validator rejects a two-attribute zone; the writer
/// writes three (zone, boundaries, orientation) only for a stated orientation.
#[test]
fn runout_zone_definitions_have_their_three_attributes() {
    let bad = haecceity::p21::simple(
        "RUNOUT_ZONE_DEFINITION",
        vec![Attribute::EntityRef(1), Attribute::List(Vec::new())],
    );
    let types = |id: u64| match id {
        1 => Some(vec!["TOLERANCE_ZONE".to_string()]),
        _ => Some(vec!["RUNOUT_ZONE_ORIENTATION".to_string()]),
    };
    let v = express::validate(&bad, &types);
    assert!(
        v.iter().any(|v| v.kind == express::Kind::AttributeCount),
        "{v:?}"
    );

    let mut p = four_datums();
    let mut t = tolerance(
        ToleranceKind::CircularRunout,
        ToleranceTarget::Feature(FeatureId(1)),
        "0.02",
    );
    t.datums = Some(system(&[0]));
    t.zone = Some({
        let mut built = Zone::new(ZoneForm::Other(String::new()));
        built.runout_angle = Some(Value::angle(dec("30."), AngleUnit::Degree));
        built
    });
    p.tolerances.push(t);
    let mut plain = tolerance(
        ToleranceKind::TotalRunout,
        ToleranceTarget::Feature(FeatureId(2)),
        "0.03",
    );
    plain.datums = Some(system(&[0]));
    plain.zone = Some(Zone::new(ZoneForm::Other(String::new())));
    p.tolerances.push(plain);
    let w = written(&spool(), &p);
    let zones: Vec<u64> = w
        .added()
        .into_iter()
        .filter(|&id| w.names(id) == ["runout_zone_definition"])
        .collect();
    assert_eq!(zones.len(), 1, "one stated orientation, one definition");
}

/// Untyped MEASURE_WITH_UNIT: the validator rejects an untyped value; nothing the writer makes
/// has one.
#[test]
fn untyped_measures_cannot_be_written() {
    let bad = haecceity::p21::simple(
        "LENGTH_MEASURE_WITH_UNIT",
        vec![Attribute::Real(0.5), Attribute::EntityRef(1)],
    );
    let types = |_| {
        Some(vec![
            "LENGTH_UNIT".into(),
            "NAMED_UNIT".into(),
            "SI_UNIT".into(),
        ])
    };
    let v = express::validate(&bad, &types);
    assert!(v.iter().any(|v| v.kind == express::Kind::Untyped), "{v:?}");

    let mut p = four_datums();
    p.dimensions.push(size(
        0,
        "20.",
        DimTolerance::Deviations(bounds("0.1", "-0.05")),
    ));
    let mut t = tolerance(
        ToleranceKind::Position,
        ToleranceTarget::Dimension(DimensionId(0)),
        "0.2",
    );
    t.datums = Some(system(&[1, 2]));
    t.modifiers = vec![ToleranceModifier::MaximumMaterialRequirement];
    p.tolerances.push(t);
    let w = written(&spool(), &p);
    let mut measures = 0;
    for id in w.added() {
        if let RawEntity::Simple {
            name, attributes, ..
        } = w.doc.get(id).unwrap()
            && name.ends_with("MEASURE_WITH_UNIT")
        {
            measures += 1;
            assert!(
                matches!(attributes[0], Attribute::Typed { .. }),
                "#{id} untyped"
            );
        }
        if let RawEntity::Complex { parts, .. } = w.doc.get(id).unwrap() {
            for leaf in parts.iter().filter(|l| l.name == "MEASURE_WITH_UNIT") {
                measures += 1;
                assert!(
                    matches!(leaf.attributes[0], Attribute::Typed { .. }),
                    "#{id} untyped"
                );
            }
        }
    }
    assert!(measures >= 4);
}

/// Complex entities where the simple form is expected: a perpendicularity with datums is a
/// simple PERPENDICULARITY_TOLERANCE (the validator rejects it as a complex instance); a
/// position with datums and a modifier is the complex instance it must be.
#[test]
fn complex_instances_only_where_required() {
    let bad = haecceity::p21::Complex::new([
        haecceity::p21::leaf(
            "GEOMETRIC_TOLERANCE",
            vec![
                Attribute::String(String::new()),
                Attribute::String(String::new()),
                Attribute::EntityRef(1),
                Attribute::EntityRef(2),
            ],
        ),
        haecceity::p21::leaf(
            "GEOMETRIC_TOLERANCE_WITH_DATUM_REFERENCE",
            vec![Attribute::List(vec![Attribute::EntityRef(3)])],
        ),
        haecceity::p21::leaf("PERPENDICULARITY_TOLERANCE", vec![]),
    ])
    .unwrap()
    .into_record();
    let types = |id: u64| {
        Some(vec![
            match id {
                1 => "LENGTH_MEASURE_WITH_UNIT",
                2 => "SHAPE_ASPECT",
                _ => "DATUM_SYSTEM",
            }
            .to_string(),
        ])
    };
    let v = express::validate(&bad, &types);
    assert!(
        v.iter().any(|v| v.kind == express::Kind::InternalMapping),
        "{v:?}"
    );

    let mut p = four_datums();
    p.features.push(faces(&[4]));
    let mut perp = tolerance(
        ToleranceKind::Perpendicularity,
        ToleranceTarget::Feature(FeatureId(4)),
        "0.05",
    );
    perp.datums = Some(system(&[0]));
    let mut pos = tolerance(
        ToleranceKind::Position,
        ToleranceTarget::Feature(FeatureId(4)),
        "0.1",
    );
    pos.datums = Some(system(&[0, 1]));
    pos.modifiers = vec![ToleranceModifier::MaximumMaterialRequirement];
    p.tolerances = vec![perp, pos];
    let w = written(&spool(), &p);
    let kinds: BTreeSet<Vec<String>> = w
        .added()
        .into_iter()
        .map(|id| w.names(id))
        .filter(|n| {
            n.iter()
                .any(|x| x.ends_with("_tolerance") && x != "plus_minus_tolerance")
        })
        .collect();
    assert!(
        kinds.contains(&vec!["perpendicularity_tolerance".to_string()]),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&vec![
            "geometric_tolerance".to_string(),
            "geometric_tolerance_with_datum_reference".to_string(),
            "geometric_tolerance_with_modifiers".to_string(),
            "position_tolerance".to_string(),
        ]),
        "{kinds:?}"
    );
}

/// Datums imported only when referenced: a datum no tolerance references reads back.
#[test]
fn unreferenced_datums_are_written_and_read() {
    let p = {
        let mut built = PartPmi::default();
        built.features = vec![faces(&[0]), faces(&[5, 6])];
        built.datums = vec![datum("E", 0), datum("F", 1)];
        built
    };
    written(&spool(), &p);
}

/// The references of instance `id`, in attribute order.
fn refs_of(doc: &Document, id: u64) -> Vec<u64> {
    let mut out = Vec::new();
    haecceity::p21::visit_attributes(doc.get(id).unwrap(), &mut |a| {
        if let Attribute::EntityRef(n) = a {
            out.push(*n);
        }
    });
    out
}

/// The datum feature symbols of the written file (decision 6): per
/// `draughting_model_item_association`, the label of the datum its datum feature establishes,
/// with its callout checked to be a tessellated 'datum' set in an annotation plane of a
/// draughting model that no `mechanical_design_and_draughting_relationship` relates to the
/// part's shape representation (left out, docs/step-ap242.md decisions of 2026-10-09).
fn datum_symbols(w: &Written) -> Vec<String> {
    let mut out = Vec::new();
    for id in w.doc.ids() {
        // #416: with the callout's placeholder where the schema has them.
        let (feature, model, callout, placeholder) =
            match (&w.names(id)[..], &refs_of(&w.doc, id)[..]) {
                ([n], &[feature, model, callout]) if n == "draughting_model_item_association" => {
                    (feature, model, callout, None)
                }
                ([n], &[feature, model, callout, placeholder])
                    if n == "draughting_model_item_association_with_placeholder" =>
                {
                    (feature, model, callout, Some(placeholder))
                }
                ([n], _) if n.starts_with("draughting_model_item_association") => {
                    panic!("#{id}: {}", w.text(id))
                }
                _ => continue,
            };
        // This helper checks datum symbols only. Other PMI's complete graph is checked by
        // every_requirement_has_a_callout below, including associations to datum features.
        let occurrence = refs_of(&w.doc, callout)[0];
        let set = *refs_of(&w.doc, occurrence).last().unwrap();
        if !w.text(set).contains("TESSELLATED_GEOMETRIC_SET('datum'") {
            continue;
        }
        assert!(
            w.text(id)
                .contains("'PMI representation to presentation link'")
        );
        assert!(
            w.names(feature).iter().any(|n| n.contains("datum_feature")),
            "#{id} links {:?}",
            w.names(feature)
        );
        assert_eq!(w.names(model), ["draughting_model"]);
        assert_eq!(w.names(callout), ["draughting_callout"]);
        let contents = refs_of(&w.doc, callout);
        let (occurrence, held) = match contents[..] {
            [occurrence] => (occurrence, None),
            [occurrence, held] => (occurrence, Some(held)),
            _ => panic!("{}", w.text(callout)),
        };
        assert_eq!(held, placeholder, "{}", w.text(callout));
        if let Some(held) = held {
            assert_eq!(w.names(held), ["annotation_placeholder_occurrence"]);
        }
        assert_eq!(w.names(occurrence), ["tessellated_annotation_occurrence"]);
        let set = *refs_of(&w.doc, occurrence).last().unwrap();
        assert!(
            w.text(set).contains("TESSELLATED_GEOMETRIC_SET('datum'"),
            "{}",
            w.text(set)
        );
        let plane = refs_of(&w.doc, model)
            .into_iter()
            .find(|&p| w.names(p) == ["annotation_plane"] && refs_of(&w.doc, p).contains(&callout))
            .expect("the callout's annotation plane is in the model");
        assert!(refs_of(&w.doc, plane).len() >= 3);
        for &relationship in w.doc.referrers(model) {
            if w.names(relationship) != ["mechanical_design_and_draughting_relationship"] {
                continue;
            }
            // The Notes -> global relationship is required by §9.4.4;
            // the global model still has no relationship to the part shape.
            assert_eq!(
                common::pmi_usage::reference(
                    &w.doc,
                    relationship,
                    "representation_relationship",
                    "rep_2"
                ),
                Some(model)
            );
            let saved = common::pmi_usage::reference(
                &w.doc,
                relationship,
                "representation_relationship",
                "rep_1",
            )
            .unwrap();
            assert_eq!(w.names(saved), ["draughting_model"]);
            assert_eq!(
                test_attribute(&w.doc, saved, "representation", "name"),
                Some(&Attribute::String("Notes".into()))
            );
        }
        let datum = w
            .doc
            .referrers(feature)
            .iter()
            .filter(|&&r| w.names(r) == ["shape_aspect_relationship"])
            .map(|&r| refs_of(&w.doc, r)[1])
            .find(|&d| w.names(d) == ["datum"])
            .expect("the feature establishes a datum");
        let text = w.text(datum);
        let label = text.rsplit('\'').nth(1).unwrap().to_string();
        out.push(label);
    }
    out.sort();
    out
}

/// Datum feature symbols (decision 6): each added datum gets one, linked to its datum feature,
/// valid against the schema (the writer's own check) and not read as PMI; replace and remove
/// take the symbols with their datums, leaving none of what the first write added; a datum
/// resolved to the file's own (add) gets none.
#[test]
fn datum_feature_symbols_go_with_their_datums() {
    let f = spool();
    let w = written(&f, &four_datums());
    assert_eq!(datum_symbols(&w), ["A", "B", "C", "D"]);
    assert_eq!(
        w.report.datum_symbols,
        ["A", "B", "C", "D"].map(|l| (PartId(0), l.to_string()))
    );
    let again = File {
        parts: read_part_definitions(w.doc.bytes()).unwrap(),
        doc: Document::parse(w.doc.bytes().to_vec()).unwrap(),
    };
    // Replace with datum A only: the other three symbols go with their datums.
    let only_a = {
        let mut built = PartPmi::default();
        built.features = vec![faces(&[0])];
        built.datums = vec![datum("A", 0)];
        built
    };
    let w2 = written(&again, &only_a);
    assert_eq!(datum_symbols(&w2), ["A"]);
    assert!(
        w2.doc
            .ids()
            .all(|id| id <= f.doc.max_id() || id > w.doc.max_id()),
        "an instance of the first write survives its replacement"
    );
    // Remove: nothing of the first write is left.
    let w3 = write(&again, &[(PartId(0), PartPmi::default())], Mode::Remove).unwrap();
    assert!(datum_symbols(&w3).is_empty());
    assert!(w3.doc.ids().all(|id| id <= f.doc.max_id()));
    // Under the Refuse policy the symbols are presentation like any other: a replace that
    // would orphan them is refused, naming them.
    match pmi::write(
        &again.doc,
        &again.parts,
        &[(PartId(0), PartPmi::default())],
        Mode::Remove,
        PresentationPolicy::Refuse,
    ) {
        Err(WriteError::Removal(r)) => assert!(
            r.blockers
                .iter()
                .any(|b| b.entity == "draughting_model_item_association"),
            "{r:?}"
        ),
        other => panic!("refused: {:?}", other.err()),
    }
    // Add with the file's datum A: reused, no symbol.
    let w4 = write(&again, &[(PartId(0), only_a)], Mode::Add).unwrap();
    assert!(w4.report.datum_symbols.is_empty());
    assert_eq!(datum_symbols(&w4).len(), 4);
}

/// A description goes with its item, whoever wrote it (maintainer decision 2026-12-02): Specify's
/// stamp, the caller attribute Specify writes for the editor's project, and anyone else's text
/// are removed with the dimension they describe, by Replace and by Remove; a description of
/// the part's shape, which stays, stays.
#[test]
fn descriptions_go_with_their_items_whoever_wrote_them() {
    let text = String::from_utf8(spool().doc.bytes().to_vec()).unwrap();
    let at = text.rfind("ENDSEC;").unwrap();
    let f = open_bytes(
        format!(
            "{}#9001 = DESCRIPTION_ATTRIBUTE('specify-core:written:v1',#6331);\n\
             #9002 = DESCRIPTION_ATTRIBUTE('specify-pmi:caller-attribute:v1',#6358);\n\
             #9003 = DESCRIPTION_ATTRIBUTE('checked by QA',#6368);\n\
             #9004 = DESCRIPTION_ATTRIBUTE('part note',#10);\n{}",
            &text[..at],
            &text[at..]
        )
        .into_bytes(),
    );
    for mode in [Mode::Replace, Mode::Remove] {
        let w = write(&f, &[(PartId(0), PartPmi::default())], mode)
            .unwrap_or_else(|e| panic!("{mode:?}: {e}"));
        for id in [6331, 6358, 6368, 9001, 9002, 9003] {
            assert!(w.doc.get(id).is_none(), "{mode:?}: #{id} kept");
        }
        assert_eq!(refs_of(&w.doc, 9004), [10], "{mode:?}");
    }
}

/// A size and a tolerance on a feature of several faces (maintainer decision 2026-10-09): one
/// `geometric_item_specific_usage` per face, which OpenCascade reads, never an
/// `item_identified_representation_usage` of a `set_representation_item`. A shape aspect has
/// one usage per representation (UR2), so each face is a member shape aspect of its own,
/// shared by every feature on that face (UR1, §5.1), and the feature is composed of its
/// members; it reads back as the feature of those faces.
#[test]
fn a_feature_of_several_faces_has_a_usage_per_face() {
    let f = spool();
    let p = {
        let mut built = PartPmi::default();
        built.features = vec![faces(&[0]), faces(&[9, 10]), faces(&[10]), faces(&[5, 6])];
        built.datums = vec![datum("A", 0), datum("B", 2)];
        built.dimensions = vec![size(
            3,
            "20.",
            DimTolerance::Deviations(bounds("0.1", "-0.1")),
        )];
        built.tolerances = vec![{
            let mut t = tolerance(
                ToleranceKind::SurfaceProfile,
                ToleranceTarget::Feature(FeatureId(1)),
                "0.1",
            );
            t.datums = Some(system(&[0, 1]));
            t
        }];
        built
    };
    let w = written(&f, &p);
    assert_verified(&f, &w, &p);
    for ids in [
        &w.read.provenance.parts[0].dimensions[0],
        &w.read.provenance.parts[0].tolerances[0],
    ] {
        let semantic = root(&w.doc, ids, &["dimensional_size", "geometric_tolerance"]);
        let aspect = refs_of(&w.doc, semantic)
            .into_iter()
            .find(|&id| w.names(id).iter().any(|n| express::is_a(n, "shape_aspect")))
            .unwrap();
        assert!(
            w.names(aspect)
                .iter()
                .any(|n| express::is_a(n, "composite_shape_aspect")),
            "{}",
            w.text(aspect)
        );
    }
    let added = w.added();
    for &id in &added {
        assert!(
            !w.text(id).contains("SET_REPRESENTATION_ITEM"),
            "{}",
            w.text(id)
        );
        assert!(
            w.names(id) != ["item_identified_representation_usage"],
            "{}",
            w.text(id)
        );
    }
    // Every usage identifies one face; each face is identified once.
    let usages: Vec<u64> = added
        .iter()
        .copied()
        .filter(|&id| w.names(id) == ["geometric_item_specific_usage"])
        .collect();
    let mut identified: Vec<u64> = usages.iter().map(|&u| refs_of(&w.doc, u)[2]).collect();
    let n = identified.len();
    identified.sort_unstable();
    identified.dedup();
    assert_eq!(identified.len(), n, "a face is identified twice");
    assert_eq!(n, 5, "faces 0, 5, 6, 9, 10: one usage each");
    let violations: Vec<_> = haecceity::express_rules::check_all(&w.doc)
        .into_iter()
        .filter(|v| v.id > w.max)
        .collect();
    assert!(violations.is_empty(), "{violations:#?}");
}

/// Add onto a file whose kept plain shape aspect identifies a feature's faces by one usage of
/// a `set_representation_item` (§6.5.1, as earlier writes did): reference that aspect
/// directly, and no face gains a second usage (item_identified_representation_usage UR1).
#[test]
fn add_reuses_an_aspect_of_exactly_the_features_faces() {
    let f = spool();
    let def = &f.parts[0];
    let (face9, face10) = (def.faces[9], def.faces[10]);
    let gisu = f
        .doc
        .ids()
        .find(|&id| {
            matches!(f.doc.get(id).unwrap(), RawEntity::Simple { name, .. }
                if name.eq_ignore_ascii_case("geometric_item_specific_usage"))
        })
        .unwrap();
    let rep = refs_of(&f.doc, gisu)[1];
    let (aspect, usage) = (f.doc.max_id() + 1, f.doc.max_id() + 2);
    let mut text = String::from_utf8(f.doc.bytes().to_vec()).unwrap();
    let at = text.rfind("ENDSEC;").unwrap();
    text.insert_str(
        at,
        &format!(
            "#{aspect}=SHAPE_ASPECT('','',#{},.T.);\n#{usage}=ITEM_IDENTIFIED_REPRESENTATION_USAGE('','',#{aspect},#{rep},SET_REPRESENTATION_ITEM((#{face9},#{face10})));\n",
            def.shape
        ),
    );
    let g = open_bytes(text.into_bytes());
    let add = {
        let mut built = PartPmi::default();
        built.features = vec![faces(&[9, 10])];
        built.tolerances = vec![tolerance(
            ToleranceKind::SurfaceProfile,
            ToleranceTarget::Feature(FeatureId(0)),
            "0.1",
        )];
        built
    };
    let w = write(&g, &[(PartId(0), add)], Mode::Add).unwrap_or_else(|e| panic!("{e}"));
    let added = w.added();
    let compositions: Vec<u64> = added
        .iter()
        .copied()
        .filter(|&id| w.names(id) == ["shape_aspect_relationship"])
        .collect();
    assert!(
        compositions.is_empty(),
        "reuse the exact kept aspect directly"
    );
    let target = added
        .iter()
        .copied()
        .find(|&id| w.names(id) == ["surface_profile_tolerance"])
        .unwrap();
    assert_eq!(
        test_attribute(
            &w.doc,
            target,
            "geometric_tolerance",
            "toleranced_shape_aspect"
        ),
        Some(&Attribute::EntityRef(aspect))
    );
    assert!(
        added
            .iter()
            .all(|&id| w.names(id) != ["geometric_item_specific_usage"]),
        "no new usage of faces 9 and 10"
    );
    let t = w.read.parts[0]
        .tolerances
        .iter()
        .find(|t| t.kind == ToleranceKind::SurfaceProfile && t.datums.is_none())
        .expect("the added profile tolerance");
    let ToleranceTarget::Feature(fid) = t.target else {
        panic!("{t:?}");
    };
    assert_eq!(w.read.parts[0].features[fid.0], faces(&[9, 10]));
}

/// A new datum composes the kept dimensioned feature, preserving its original identity
/// and text. This supersedes #181 round 4's in-place Add specialization assertion.
#[test]
fn add_datum_preserves_the_kept_geometric_carrier() {
    for (face_set, complex) in [
        (&[9][..], false),
        (&[9, 10][..], false),
        (&[9, 10][..], true),
    ] {
        let f = spool();
        let first = {
            let mut built = PartPmi::default();
            built.features = vec![faces(face_set)];
            built.dimensions = vec![size(0, "10.", DimTolerance::Basic)];
            built
        };
        let w = written(&f, &first);
        let first_dim = root(
            &w.doc,
            &w.read.provenance.parts[0].dimensions[0],
            &["dimensional_size"],
        );
        let owner =
            common::pmi_usage::reference(&w.doc, first_dim, "dimensional_size", "applies_to")
                .unwrap();
        let g = if complex {
            let RawEntity::Simple { attributes, .. } = w.doc.get(owner).unwrap() else {
                panic!("composite")
            };
            let mut edit = haecceity::p21::Edit::new();
            edit.replace(
                owner,
                haecceity::p21::Complex::new([
                    haecceity::p21::leaf("COMPOSITE_SHAPE_ASPECT", vec![]),
                    haecceity::p21::leaf("SHAPE_ASPECT", attributes.clone()),
                ])
                .unwrap()
                .into_record(),
            );
            open_bytes(w.doc.apply(&edit).unwrap().bytes)
        } else {
            open_bytes(w.doc.bytes().to_vec())
        };
        let add = {
            let mut built = PartPmi::default();
            built.features = vec![faces(face_set)];
            built.datums = vec![datum("Z", 0)];
            built.tolerances = vec![tolerance(
                ToleranceKind::SurfaceProfile,
                ToleranceTarget::Feature(FeatureId(0)),
                "0.1",
            )];
            built
        };
        let w = write(&g, &[(PartId(0), add)], Mode::Add).unwrap();
        assert!(!common::pmi_usage::is_a(&w.doc, owner, "datum_feature"));
        assert_rewrites_only_extend_callouts(&g.doc, &w);
        assert!(w.report.removed.is_empty());
        assert_original_entities_unchanged(&g.doc, &w.doc);
        assert_eq!(
            w.report.geometry_carrier_exemptions.len(),
            if face_set.len() == 1 {
                1
            } else {
                face_set.len() + 1
            }
        );
        let exemption = w
            .report
            .geometry_carrier_exemptions
            .iter()
            .find(|e| {
                e.condition
                    == if face_set.len() == 1 {
                        "kept-carrier-datum-feature"
                    } else {
                        "kept-carrier-datum-composite"
                    }
            })
            .unwrap();
        assert_eq!(exemption.feature, owner);
        assert!(exemption.aspect > g.doc.max_id());
        let usages: Vec<_> = w
            .added()
            .into_iter()
            .filter(|u| common::pmi_usage::is_a(&w.doc, *u, "geometric_item_specific_usage"))
            .collect();
        assert_eq!(usages.len(), face_set.len());
        for usage in usages {
            assert!(
                common::pmi_usage::reference(
                    &w.doc,
                    usage,
                    "item_identified_representation_usage",
                    "used_representation"
                )
                .unwrap()
                    > g.doc.max_id()
            );
        }
        assert!(common::pmi_usage::violations(&w.doc).is_empty());
        assert!(new_violations(&g.doc, &w.doc).is_empty());
        let tol = w
            .added()
            .into_iter()
            .find(|id| common::pmi_usage::is_a(&w.doc, *id, "geometric_tolerance"))
            .unwrap();
        assert_eq!(
            common::pmi_usage::reference(
                &w.doc,
                tol,
                "geometric_tolerance",
                "toleranced_shape_aspect"
            ),
            Some(exemption.aspect)
        );
    }
}

#[test]
fn ctc01_add_datums_preserve_foreign_perpendicularity_and_location() {
    use common::pmi_usage::{is_a, reference};
    let input = fixture("ap242/nist/nist_ctc_01_asme1_ap242-e1.stp.gz");
    let before = pmi::read(&input.doc, &input.parts).unwrap();
    let p = &before.parts[0];
    let perpendicularity = p
        .tolerances
        .iter()
        .find(|t| t.kind == ToleranceKind::Perpendicularity)
        .unwrap();
    let ToleranceTarget::Feature(perp) = perpendicularity.target else {
        panic!("perpendicularity feature");
    };
    let location = p
        .dimensions
        .iter()
        .find_map(|d| {
            if let DimensionKind::Location { from, to, .. } = d.kind {
                [from, to]
                    .into_iter()
                    .find(|f| !p.datums.iter().any(|d| d.feature() == Some(*f)) && *f != perp)
            } else {
                None
            }
        })
        .unwrap();
    // Independent STEP anchors: #298/GISU #246 identifies face #788;
    // location endpoint #322/GISU #271 identifies face #805.
    for (name, f, carrier, face) in [
        ("perpendicularity", perp, 298, 788),
        ("location", location, 322, 805),
    ] {
        let face_index = input.parts[0]
            .faces
            .iter()
            .position(|id| *id == face)
            .unwrap();
        assert_eq!(p.features[f.0], faces(&[face_index]));
        let add = {
            let mut built = PartPmi::default();
            built.features = vec![p.features[f.0].clone()];
            built.datums = vec![datum("D", 0)];
            built.material = Some(Material::new("6061-T6".into()));
            built
        };
        let w = write(&input, &[(PartId(0), add.clone())], Mode::Add).unwrap();
        assert_verified_as(&input, &w, &add, Mode::Add);
        assert_original_entities_unchanged(&input.doc, &w.doc);
        assert!(w.report.rewritten.is_empty());
        assert!(w.report.removed.is_empty());
        let d = w.read.parts[0]
            .datums
            .iter()
            .find(|d| d.label().as_str() == "D")
            .unwrap();
        assert_eq!(
            w.read.parts[0].features[d.feature().unwrap().0],
            p.features[f.0]
        );
        assert!(!is_a(&w.doc, 298, "datum_feature"));
        assert_eq!(
            test_attribute(&w.doc, 298, "shape_aspect", "product_definitional"),
            Some(&Attribute::Enum("F".into()))
        );
        assert!(
            w.report
                .geometry_carrier_exemptions
                .iter()
                .all(|e| e.condition == "kept-carrier-datum-feature"
                    && e.aspect > input.doc.max_id())
        );
        assert_eq!(w.report.geometry_carrier_exemptions.len(), 1);
        assert_eq!(w.report.geometry_carrier_exemptions[0].feature, carrier);
        let datum_feature = w.report.geometry_carrier_exemptions[0].aspect;
        let structural: Vec<_> = common::pmi_usage::exemptions(&w.doc)
            .into_iter()
            .filter(|e| e.condition == "kept-carrier-datum-feature" && e.aspect == datum_feature)
            .collect();
        assert_eq!(structural.len(), 1);
        assert_eq!(structural[0].feature, carrier);
        assert_eq!(
            test_attribute(
                &w.doc,
                datum_feature,
                "shape_aspect",
                "product_definitional"
            ),
            Some(&Attribute::Enum("T".into()))
        );
        let usage = w
            .doc
            .referrers(datum_feature)
            .iter()
            .copied()
            .find(|u| {
                is_a(&w.doc, *u, "geometric_item_specific_usage")
                    && reference(
                        &w.doc,
                        *u,
                        "item_identified_representation_usage",
                        "definition",
                    ) == Some(datum_feature)
            })
            .expect("the new datum has its own GISU");
        assert!(usage > input.doc.max_id());
        assert_eq!(
            reference(
                &w.doc,
                usage,
                "item_identified_representation_usage",
                "identified_item"
            ),
            Some(face)
        );
        let rep = reference(
            &w.doc,
            usage,
            "item_identified_representation_usage",
            "used_representation",
        )
        .unwrap();
        assert!(
            rep > input.doc.max_id(),
            "UR1/UR2 require independent representation keys"
        );
        // The exemption cannot excuse datum_feature.WR2, even on the same graph.
        let Some(RawEntity::Simple { attributes, .. }) = w.doc.get(datum_feature) else {
            panic!("datum feature");
        };
        let mut false_attributes = attributes.clone();
        false_attributes[3] = Attribute::Enum("F".into());
        let mut edit = haecceity::p21::Edit::new();
        edit.replace(
            datum_feature,
            haecceity::p21::simple("DATUM_FEATURE", false_attributes),
        );
        let forged = Document::parse(w.doc.apply(&edit).unwrap().bytes).unwrap();
        assert!(
            !common::pmi_usage::exemptions(&forged)
                .iter()
                .any(|e| e.aspect == datum_feature)
        );
        assert!(
            haecceity::express_rules::check_all(&forged)
                .iter()
                .any(|v| v.id == datum_feature && v.rule == "datum_feature.WR2")
        );
        assert!(w.doc.referrers(datum_feature).iter().any(|r| reference(
            &w.doc,
            *r,
            "shape_aspect_relationship",
            "relating_shape_aspect"
        ) == Some(datum_feature)));
        // XCAF imports datum labels only when a control cites them. Keep the
        // exact reproducer above and also exercise that reader-visible form.
        let mut cited = add.clone();
        cited.features.push(faces(&[0]));
        let mut control = tolerance(
            ToleranceKind::Perpendicularity,
            ToleranceTarget::Feature(FeatureId(1)),
            "0.01",
        );
        control.datums = Some(system(&[0]));
        cited.tolerances.push(control);
        let cited_write = write(&input, &[(PartId(0), cited.clone())], Mode::Add).unwrap();
        assert_verified_as(&input, &cited_write, &cited, Mode::Add);
        assert_original_entities_unchanged(&input.doc, &cited_write.doc);
        if let Some(dir) = std::env::var_os("HAECCEITY_ROLE_ADD_OUTPUT") {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                Path::new(&dir).join(format!("ctc01-{name}-datum-cited.step")),
                cited_write.doc.bytes(),
            )
            .unwrap();
            std::fs::write(
                Path::new(&dir).join(format!("ctc01-{name}-datum.input.step")),
                input.doc.bytes(),
            )
            .unwrap();
            std::fs::write(
                Path::new(&dir).join(format!("ctc01-{name}-datum.step")),
                w.doc.bytes(),
            )
            .unwrap();
        }
    }
}

/// Mixed kept/uncovered faces must not turn a datum root into a blanket exemption.
#[test]
fn ctc01_multi_face_datums_report_only_the_kept_face_members() {
    use common::pmi_usage::{exemptions, introduced_violations, reference, violations};
    let input = fixture("ap242/nist/nist_ctc_01_asme1_ap242-e1.stp.gz");
    let index = |id| {
        input.parts[0]
            .faces
            .iter()
            .position(|face| *face == id)
            .unwrap()
    };
    // #805 already has three producer usages in the input. They must stay
    // unchanged and visible, rather than receiving unrelated exemptions.
    let baseline = violations(&input.doc);
    assert!(
        baseline
            .iter()
            .any(|v| v.starts_with("item #805 identified by ")),
        "{baseline:?}"
    );
    for (set, expected) in [
        (vec![index(788), index(805)], vec![298, 322]),
        (vec![index(788), 0], vec![298]),
    ] {
        let add = {
            let mut built = PartPmi::default();
            built.features = vec![faces(&set)];
            built.datums = vec![datum("D", 0)];
            built
        };
        let w = write(&input, &[(PartId(0), add.clone())], Mode::Add).unwrap();
        assert_verified_as(&input, &w, &add, Mode::Add);
        assert_original_entities_unchanged(&input.doc, &w.doc);
        assert!(w.report.rewritten.is_empty());
        assert!(w.report.removed.is_empty());
        let mut reported: Vec<_> = w
            .report
            .geometry_carrier_exemptions
            .iter()
            .map(|e| (e.condition, e.aspect, e.feature))
            .collect();
        let mut checked: Vec<_> = exemptions(&w.doc)
            .into_iter()
            .filter(|e| e.aspect > input.doc.max_id())
            .map(|e| (e.condition, e.aspect, e.feature))
            .collect();
        reported.sort();
        checked.sort();
        assert_eq!(reported, checked);
        assert_eq!(
            reported.iter().map(|e| e.2).collect::<BTreeSet<_>>(),
            expected.into_iter().collect()
        );
        assert!(reported.iter().all(|(condition, aspect, _)| *condition
            == "kept-carrier-datum-member"
            && *aspect > input.doc.max_id()));
        assert!(
            introduced_violations(&input.doc, &w.doc).is_empty(),
            "{:?}",
            introduced_violations(&input.doc, &w.doc)
        );
        assert_eq!(violations(&w.doc), baseline);
        let usages: Vec<_> = w
            .added()
            .into_iter()
            .filter(|u| common::pmi_usage::is_a(&w.doc, *u, "geometric_item_specific_usage"))
            .collect();
        assert_eq!(usages.len(), 2);
        for usage in usages {
            let face = reference(
                &w.doc,
                usage,
                "item_identified_representation_usage",
                "identified_item",
            )
            .unwrap();
            let rep = reference(
                &w.doc,
                usage,
                "item_identified_representation_usage",
                "used_representation",
            )
            .unwrap();
            if face == input.parts[0].faces[0] {
                assert!(
                    rep <= input.doc.max_id(),
                    "uncovered face must use the ordinary representation"
                );
            } else {
                assert!(rep > input.doc.max_id());
            }
        }
        if let Some(dir) = std::env::var_os("HAECCEITY_ROLE_ADD_OUTPUT") {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                Path::new(&dir).join(format!("ctc01-multi-{}.step", set[1])),
                w.doc.bytes(),
            )
            .unwrap();
        }
    }
}

#[test]
fn add_set_subset_is_independent_and_reported_with_or_without_datums() {
    use common::pmi_usage::{exemptions, is_a, reference, violations};
    let clean = written(&spool(), &PartPmi::default());
    let rep = clean
        .doc
        .ids()
        .find(|id| {
            is_a(&clean.doc, *id, "shape_representation")
                && !is_a(&clean.doc, *id, "draughting_model")
        })
        .unwrap();
    let owner = clean.doc.max_id() + 1;
    let usage = owner + 1;
    let text = String::from_utf8(clean.doc.bytes().to_vec()).unwrap();
    let input=open_bytes(appended(&text,&format!("#{owner}=SHAPE_ASPECT('foreign','',#{},.T.);\n#{usage}=ITEM_IDENTIFIED_REPRESENTATION_USAGE('','',#{owner},#{rep},SET_REPRESENTATION_ITEM((#{},#{})));",spool().parts[0].shape,spool().parts[0].faces[0],spool().parts[0].faces[1])).into_bytes());
    for with_datum in [false, true] {
        let add = {
            let mut built = PartPmi::default();
            built.features = vec![faces(&[2]), faces(&[0])];
            built.datums = if with_datum {
                vec![datum("Z", 0)]
            } else {
                vec![]
            };
            built.tolerances = vec![tolerance(
                ToleranceKind::Flatness,
                ToleranceTarget::Feature(FeatureId(1)),
                "0.01",
            )];
            built
        };
        let w = write(&input, &[(PartId(0), add.clone())], Mode::Add).unwrap();
        assert_verified_as(&input, &w, &add, Mode::Add);
        assert_original_entities_unchanged(&input.doc, &w.doc);
        assert!(w.report.rewritten.is_empty());
        assert!(w.report.removed.is_empty());
        assert!(violations(&w.doc).is_empty(), "{:?}", violations(&w.doc));
        assert!(
            w.report
                .preserved_normalizations
                .contains(&(usage, "kept-usage-factoring"))
        );
        assert_eq!(w.report.geometry_carrier_exemptions.len(), 1);
        let e = &w.report.geometry_carrier_exemptions[0];
        assert_eq!(
            (e.condition, e.feature),
            ("kept-carrier-independent-feature", owner)
        );
        assert_eq!(
            exemptions(&w.doc)
                .iter()
                .map(|e| (e.condition, e.aspect, e.feature))
                .collect::<Vec<_>>(),
            vec![(e.condition, e.aspect, e.feature)]
        );
        let u = w
            .added()
            .into_iter()
            .find(|u| {
                is_a(&w.doc, *u, "geometric_item_specific_usage")
                    && reference(
                        &w.doc,
                        *u,
                        "item_identified_representation_usage",
                        "definition",
                    ) == Some(e.aspect)
            })
            .unwrap();
        assert!(
            reference(
                &w.doc,
                u,
                "item_identified_representation_usage",
                "used_representation"
            )
            .unwrap()
                > input.doc.max_id()
        );
        // Reopen: the independent carrier is now safe to reuse. Add must not
        // create yet another GISU merely because its representation is fresh.
        let reopened = open_bytes(w.doc.bytes().to_vec());
        let again = {
            let mut built = PartPmi::default();
            built.features = vec![faces(&[0])];
            built.tolerances = vec![tolerance(
                ToleranceKind::Flatness,
                ToleranceTarget::Feature(FeatureId(0)),
                "0.02",
            )];
            built
        };
        let next = write(&reopened, &[(PartId(0), again.clone())], Mode::Add).unwrap();
        assert_verified_as(&reopened, &next, &again, Mode::Add);
        assert_original_entities_unchanged(&reopened.doc, &next.doc);
        assert!(next.report.geometry_carrier_exemptions.is_empty());
        assert!(
            violations(&next.doc).is_empty(),
            "{:?}",
            violations(&next.doc)
        );
        assert!(!next.added().iter().any(|id| is_a(
            &next.doc,
            *id,
            "geometric_item_specific_usage"
        )));
    }
}

#[test]
fn false_product_definitional_carrier_is_never_promoted() {
    use common::pmi_usage::is_a;
    let clean = written(&spool(), &PartPmi::default());
    let rep = clean
        .doc
        .ids()
        .find(|id| {
            is_a(&clean.doc, *id, "shape_representation")
                && !is_a(&clean.doc, *id, "draughting_model")
        })
        .unwrap();
    let input = open_bytes(clean.doc.bytes().to_vec());
    let owner = input.doc.max_id() + 1;
    let usage = owner + 1;
    let text = String::from_utf8(input.doc.bytes().to_vec()).unwrap();
    for set in [false, true] {
        let usage_record = if set {
            format!(
                "ITEM_IDENTIFIED_REPRESENTATION_USAGE('','',#{owner},#{rep},SET_REPRESENTATION_ITEM((#{},#{})))",
                input.parts[0].faces[0], input.parts[0].faces[1]
            )
        } else {
            format!(
                "GEOMETRIC_ITEM_SPECIFIC_USAGE('','',#{owner},#{rep},#{})",
                input.parts[0].faces[0]
            )
        };
        let input = open_bytes(
            appended(
                &text,
                &format!(
                    "#{owner}=SHAPE_ASPECT('foreign','',#{},.F.);\n#{usage}={usage_record};",
                    input.parts[0].shape
                ),
            )
            .into_bytes(),
        );
        // Add keeps the carrier. Replace may consume it, but must never promote it.
        let add = {
            let mut built = PartPmi::default();
            built.features = vec![faces(&[0])];
            built.datums = vec![datum("Z", 0)];
            built
        };
        for mode in [Mode::Add, Mode::Replace] {
            let w = write(&input, &[(PartId(0), add.clone())], mode).unwrap();
            assert_verified_as(&input, &w, &add, mode);
            if let Some(span) = w.doc.span(owner) {
                assert!(!is_a(&w.doc, owner, "datum_feature"));
                assert_eq!(
                    test_attribute(&w.doc, owner, "shape_aspect", "product_definitional"),
                    Some(&Attribute::Enum("F".into()))
                );
                assert_eq!(
                    &input.doc.bytes()[input.doc.span(owner).unwrap()],
                    &w.doc.bytes()[span]
                );
            } else {
                assert_eq!(mode, Mode::Replace);
                assert!(w.report.removed.contains(&owner));
            }
            for id in w
                .added()
                .into_iter()
                .filter(|id| is_a(&w.doc, *id, "datum_feature"))
            {
                assert_eq!(
                    test_attribute(&w.doc, id, "shape_aspect", "product_definitional"),
                    Some(&Attribute::Enum("T".into()))
                );
            }
            if mode == Mode::Add {
                assert_original_entities_unchanged(&input.doc, &w.doc);
                assert!(
                    common::pmi_usage::violations(&w.doc).is_empty(),
                    "{:?}",
                    common::pmi_usage::violations(&w.doc)
                );
                assert_eq!(w.report.geometry_carrier_exemptions.len(), 1);
                assert_eq!(
                    common::pmi_usage::exemptions(&w.doc)
                        .iter()
                        .filter(|e| e.condition == "kept-carrier-datum-feature")
                        .count(),
                    1
                );
            }
        }
    }
}

/// Part notes in words (coating, heat treatment, edges) as the PMI practice's editable text
/// (§7.4: 'semantic text', a user defined attribute; on the part, on its
/// `product_definition_shape`, Table 17).
fn part_notes() -> Vec<AttributeSet> {
    [
        ("coating", "Anodise to MIL-A-8625 Type II, black"),
        ("heat treatment", "None"),
        ("edges", "Break sharp edges 0.2 max"),
    ]
    .into_iter()
    .map(|(k, v)| {
        let mut built = AttributeSet::default();
        built.name = "semantic text".into();
        built.items = vec![(k.into(), AttributeValue::Text(v.into()))];
        built
    })
    .collect()
}

/// Ra 3.2 µm on the part (any process) and Ra 0.8 µm, Rz 4 µm on `faces` (material removal
/// required).
fn textures(faces: Option<FeatureId>) -> Vec<SurfaceTexture> {
    let um = |t| length(t, LengthUnit::Micrometre);
    let mut out = vec![{
        let mut built = SurfaceTexture::new(MaterialRemoval::AnyProcessAllowed);
        built.parameters = vec![SurfaceTextureParameter::new("Ra".into(), um("3.2"))];
        built
    }];
    if let Some(f) = faces {
        out.push({
            let mut built = SurfaceTexture::new(MaterialRemoval::Required);
            built.on = Some(f);
            built.parameters = vec![
                SurfaceTextureParameter::new("Ra".into(), um("0.8")),
                SurfaceTextureParameter::new("Rz".into(), um("4.")),
            ];
            built
        });
    }
    out
}

/// `text` with `from` replaced by `to` in the line of instance `#id` (which holds it once).
fn edited(text: &str, id: u64, from: &str, to: &str) -> String {
    let tag = format!("#{id}=");
    let old = text.lines().find(|l| l.starts_with(&tag)).unwrap();
    assert_eq!(old.matches(from).count(), 1, "{from} in {old}");
    text.replacen(old, &old.replacen(from, to, 1), 1)
}

/// `text` with `line` appended to its data section.
fn appended(text: &str, line: &str) -> String {
    let at = text.rfind("ENDSEC;").unwrap();
    format!("{}{line}\n{}", &text[..at], &text[at..])
}

/// Notes and surface finish in standard forms (decision 5; maintainer decisions 2026-10-09,
/// specify-core's U3): part notes as 'semantic text' (PMI practice §7.4) and surface texture as
/// AP242's surface conditions (ISO 10303-1110: `Surface_texture`, its
/// `Standard_surface_texture_parameter`s in `surface_texture_representation`s). Both read back
/// as written; the instances satisfy `surface_texture_representation` WR1–WR5,
/// `general_property_association` WR1–WR2 and the global rule
/// `restrict_representation_for_surface_condition` (`express_rules::check_all`, each rule also
/// shown failing on an edit of the written file that breaks it), and the writer's own schema
/// and rule checks. WR5 with the association's WR2
/// makes the parameter 'surface_condition', not the mapping's 'surface texture parameter'
/// (docs/step-ap242.md, question 3). A parameter without its 'surface_condition' association
/// is reported, not read.
#[test]
fn notes_and_surface_textures_are_standard_forms() {
    let f = spool();
    let mut p = {
        let mut built = PartPmi::default();
        built.features = vec![faces(&[9, 10])];
        built.attributes = part_notes();
        built.surface_textures = textures(Some(FeatureId(0)));
        built
    };
    let w = written(&f, &p);
    assert_verified(&f, &w, &p);
    let pds = f.parts[0].shape;
    let name_of = |id: u64| w.text(id).split('\'').nth(1).unwrap_or("").to_string();
    // A general_property's name follows its id.
    let gp_name = |id: u64| w.text(id).split('\'').nth(3).unwrap_or("").to_string();
    let added = w.added();
    let of = |entity: &str| -> Vec<u64> {
        added
            .iter()
            .copied()
            .filter(|&id| w.names(id) == [entity])
            .collect()
    };
    // Notes: 'semantic text' on the part's shape.
    let notes: Vec<u64> = of("property_definition")
        .into_iter()
        .filter(|&id| name_of(id) == "semantic text")
        .collect();
    assert_eq!(notes.len(), 3);
    for n in notes {
        assert_eq!(refs_of(&w.doc, n), [pds], "{}", w.text(n));
    }
    // Surface textures: 'surface texture' with one representation, each parameter related to
    // it and represented by a surface_texture_representation of two items (the 'measuring
    // method' and the value), associated with a general property. The rules these forms meet
    // are express_rules', below.
    let pdrs = of("property_definition_representation");
    let rep_of = |pd: u64| -> u64 {
        let found: Vec<u64> = pdrs
            .iter()
            .filter(|&&r| refs_of(&w.doc, r)[0] == pd)
            .map(|&r| refs_of(&w.doc, r)[1])
            .collect();
        assert_eq!(found.len(), 1, "{}", w.text(pd));
        found[0]
    };
    let textures_: Vec<u64> = of("property_definition")
        .into_iter()
        .filter(|&id| name_of(id) == "surface texture")
        .collect();
    assert_eq!(textures_.len(), 2);
    for &t in &textures_ {
        rep_of(t);
    }
    let mut parameters = Vec::new();
    for r in of("property_definition_relationship") {
        assert_eq!(name_of(r), "surface texture parameter");
        let [relating, related] = refs_of(&w.doc, r)[..] else {
            panic!("{}", w.text(r));
        };
        assert!(textures_.contains(&relating));
        assert_eq!(name_of(related), "surface_condition");
        let rep = rep_of(related);
        assert_eq!(w.names(rep), ["surface_texture_representation"]);
        // The representation's references: its items, then its context.
        let mut items = refs_of(&w.doc, rep);
        items.pop();
        assert_eq!(items.len(), 2, "{}", w.text(rep));
        // The writer relates it to no 'measuring direction' (which WR4 would allow): it is
        // used by its property_definition_representation alone.
        assert!(
            w.doc
                .referrers(rep)
                .iter()
                .all(|&x| w.names(x) == ["property_definition_representation"])
        );
        parameters.push((related, rep, items));
    }
    assert_eq!(parameters.len(), 3);
    // The rules (express_rules::check_all): surface_texture_representation WR1–WR5,
    // general_property_association WR1–WR2 (the notes' associations and the parameters') and
    // the global rule restrict_representation_for_surface_condition hold on what the write
    // added; an edit of the written file breaking each is reported as that rule alone.
    let rules = |doc: &Document| -> BTreeSet<(u64, &'static str)> {
        haecceity::express_rules::check_all(doc)
            .into_iter()
            .map(|v| (v.id, v.rule))
            .collect()
    };
    let base = rules(&w.doc);
    let on_added: Vec<_> = base.iter().filter(|&&(id, _)| id > w.max).collect();
    assert!(on_added.is_empty(), "{on_added:?}");
    let text = String::from_utf8(w.doc.bytes().to_vec()).unwrap();
    let broken = |t: &str| -> BTreeSet<&'static str> {
        assert_ne!(t, text);
        rules(&Document::parse(t.as_bytes().to_vec()).unwrap())
            .difference(&base)
            .map(|&(_, r)| r)
            .collect()
    };
    let (param, rep, ref items) = parameters[0];
    let (method, value) = (items[0], items[1]);
    assert_eq!(name_of(method), "measuring method");
    let other_rep = parameters[1].1;
    let point = w
        .doc
        .ids()
        .find(|&id| w.names(id) == ["cartesian_point"])
        .unwrap();
    let gpa = of("general_property_association")
        .into_iter()
        .find(|&g| gp_name(refs_of(&w.doc, g)[0]) == "semantic text")
        .unwrap();
    let [gp, derived] = refs_of(&w.doc, gpa)[..] else {
        panic!("{}", w.text(gpa));
    };
    let next = w.doc.max_id() + 1;
    let items_ = format!("(#{method},#{value})");
    for (case, t, rule) in [
        (
            "a texture's representation named otherwise",
            text.replace(
                "REPRESENTATION('surface texture'",
                "REPRESENTATION('surface finish'",
            ),
            "restrict_representation_for_surface_condition.WR1",
        ),
        (
            "a point among the items",
            edited(
                &text,
                rep,
                &items_,
                &format!("(#{method},#{value},#{point})"),
            ),
            "surface_texture_representation.WR1",
        ),
        (
            "no 'measuring method'",
            edited(&text, method, "'measuring method'", "'measuring mode'"),
            "surface_texture_representation.WR2",
        ),
        (
            "no measure",
            edited(&text, rep, &items_, &format!("(#{method})")),
            "surface_texture_representation.WR3",
        ),
        (
            "related to another parameter's representation",
            appended(
                &text,
                &format!("#{next}=REPRESENTATION_RELATIONSHIP('','',#{rep},#{other_rep});"),
            ),
            "surface_texture_representation.WR4",
        ),
        (
            "a second representation of the parameter",
            appended(
                &text,
                &format!("#{next}=PROPERTY_DEFINITION_REPRESENTATION(#{param},#{rep});"),
            ),
            "surface_texture_representation.WR5",
        ),
        (
            "a second association of a definition",
            appended(
                &text,
                &format!("#{next}=GENERAL_PROPERTY_ASSOCIATION('',$,#{gp},#{derived});"),
            ),
            "general_property_association.WR1",
        ),
    ] {
        assert_eq!(broken(&t), BTreeSet::from([rule]), "{case}");
    }
    // A parameter named as the mapping names it (breaking the association's WR2) reads the
    // same.
    let mapped = text.replace(
        "PROPERTY_DEFINITION('surface_condition'",
        "PROPERTY_DEFINITION('surface texture parameter'",
    );
    assert_eq!(
        broken(&mapped),
        BTreeSet::from(["general_property_association.WR2"])
    );
    let r = pmi::read(&Document::parse(mapped.into_bytes()).unwrap(), &f.parts).unwrap();
    assert_eq!(r.parts[0].surface_textures, p.surface_textures);
    // A parameter whose general property is not 'surface_condition' breaks WR5 (and the
    // association's WR2: the names differ): reported, and its texture not read.
    let renamed = text.replace(
        "GENERAL_PROPERTY('','surface_condition',$)",
        "GENERAL_PROPERTY('','roughness',$)",
    );
    assert_eq!(
        broken(&renamed),
        BTreeSet::from([
            "general_property_association.WR2",
            "surface_texture_representation.WR5"
        ])
    );
    let r = pmi::read(&Document::parse(renamed.into_bytes()).unwrap(), &f.parts).unwrap();
    assert!(r.parts[0].surface_textures.is_empty());
    assert!(
        r.findings.iter().any(|x| x.detail.contains("WR5")),
        "{:?}",
        r.findings
    );
    // Remove: nothing of them is left.
    let again = File {
        parts: read_part_definitions(w.doc.bytes()).unwrap(),
        doc: Document::parse(w.doc.bytes().to_vec()).unwrap(),
    };
    let w2 = write(&again, &[(PartId(0), PartPmi::default())], Mode::Remove).unwrap();
    assert!(w2.read.parts[0].surface_textures.is_empty());
    assert!(w2.read.parts[0].attributes.is_empty());
    // The micrometre the first write added stays: the removal plan never removes units
    // (shared infrastructure, docs/step-ap242.md stage 2).
    let left: Vec<String> = w2
        .doc
        .ids()
        .filter(|&id| id > f.doc.max_id())
        .map(|id| w2.text(id))
        .collect();
    assert_eq!(
        left,
        ["(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MICRO.,.METRE.));"].map(|t| {
            let id = w2.doc.ids().find(|&id| id > f.doc.max_id()).unwrap_or(0);
            format!("#{id}={t}")
        })
    );
    // Integer-spelled decimals also have a valid REAL encoding.
    p.surface_textures[1].parameters[0].value = length("35", LengthUnit::Micrometre);
    write(&f, &[(PartId(0), p)], Mode::Replace).unwrap();
}

/// One datum per name per document (assemblies): datum A on each part of the two-part
/// assembly, each on its own faces; replacing one part's PMI leaves the other's PMI and every
/// byte of its instances untouched. The AP214 file becomes AP242 (decision 1) only because
/// every instance validates against the target edition.
#[test]
fn datums_belong_to_their_part() {
    let f = fixture("ap242/assembly/assembly.step");
    assert_eq!(f.parts.len(), 2);
    let a = |faces_: &[usize], m: &str| {
        let mut built = PartPmi::default();
        built.features = vec![faces(faces_), faces(&[faces_[0] + 1])];
        built.datums = vec![datum("A", 0)];
        built.tolerances = vec![{
            let mut t = tolerance(
                ToleranceKind::Perpendicularity,
                ToleranceTarget::Feature(FeatureId(1)),
                m,
            );
            t.datums = Some(system(&[0]));
            t
        }];
        built
    };
    let (p0, p1) = (a(&[0], "0.05"), a(&[1], "0.07"));
    let w = write(
        &f,
        &[(PartId(1), p1.clone()), (PartId(0), p0.clone())],
        Mode::Replace,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert!(matches!(w.report.schema, SchemaChange::Upgraded { .. }));
    assert!(w.report.repairs.is_empty(), "valid AP214 needs no repair");
    assert_eq!(w.doc.file_schema().unwrap(), [express::TARGET_SCHEMA]);
    assert_reads_back(&w, PartId(0), &p0);
    assert_reads_back(&w, PartId(1), &p1);
    let datums = w
        .added()
        .into_iter()
        .filter(|&id| w.names(id) == ["datum"])
        .count();
    assert_eq!(datums, 2, "datum A once per part");

    // Replace part 0 only.
    let bytes = w.doc.bytes().to_vec();
    let g = open_bytes(bytes);
    let p0b = a(&[2], "0.01");
    let w2 =
        write(&g, &[(PartId(0), p0b.clone())], Mode::Replace).unwrap_or_else(|e| panic!("{e}"));
    assert_reads_back(&w2, PartId(0), &p0b);
    assert!(differences_as_stated(&p1, &w2.read.parts[1]).is_empty());
    let r = pmi::read(&g.doc, &g.parts).unwrap();
    for id in r.provenance.parts[1].all() {
        assert_eq!(
            g.doc.bytes()[g.doc.span(id).unwrap()],
            w2.doc.bytes()[w2.doc.span(id).unwrap()],
            "part 1's #{id} changed"
        );
    }
    assert_eq!(
        w2.report.schema,
        SchemaChange::Kept(vec![express::TARGET_SCHEMA.to_string()])
    );
}

/// The draftwright-editor's assembly fixture (a plate, and a pin placed twice, part 1) and
/// specify-core's intent for the pin of the same parts (`assembly_plate_pin.intent.json`,
/// binding part 1: datums, a thread, a position, a fit, a runout and part notes).
fn editor_pin() -> (File, PartPmi) {
    let f = fixture("ap242/assembly/editor_assembly.step");
    let intents: Json = serde_json::from_str(
        &std::fs::read_to_string(
            common::fixtures().join("ap242/specify/assembly_plate_pin.intent.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let pin = intents
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["binding"]["part"] == 1)
        .unwrap();
    assert_eq!(pin["binding"]["face_count"], 7);
    (f, intent_pmi(pin).0)
}

/// One part of an assembly written alone (assemblies slice 1): the pin's PMI, replacing part 1
/// only, reads back on part 1 and nothing is read on part 0; every instance of the original,
/// part 0's shape among them, keeps its bytes (`write/editor_assembly_pin_alone`, read back in
/// `a_part_written_alone_reads_back_its_notes`).
#[test]
fn one_part_of_an_assembly_is_written_alone() {
    let (f, p) = editor_pin();
    assert_eq!(f.parts.len(), 2);
    assert!(
        pmi::read(&f.doc, &f.parts)
            .unwrap()
            .parts
            .iter()
            .all(|q| differences_as_stated(&PartPmi::default(), q).is_empty()),
        "the fixture has no PMI"
    );
    let w = write(&f, &[(PartId(1), p.clone())], Mode::Replace).unwrap_or_else(|e| panic!("{e}"));
    assert!(matches!(w.report.schema, SchemaChange::Upgraded { .. }));
    assert!(w.report.repairs.is_empty());
    assert_reads_back(&w, PartId(1), &p);
    let d = differences_as_stated(&PartPmi::default(), &w.read.parts[0]);
    assert!(d.is_empty(), "PMI read on part 0: {}", d.join("; "));
    assert!(w.read.provenance.parts[0].all().is_empty());
    // Part 0's shape: its product definition, its product_definition_shape and everything its
    // faces reach, and with them every other original instance, byte for byte.
    let plate = &f.parts[0];
    let mut reach: Vec<u64> = [plate.product_definition, plate.shape]
        .into_iter()
        .chain(plate.faces.iter().copied())
        .collect();
    let mut seen = BTreeSet::new();
    while let Some(id) = reach.pop() {
        if seen.insert(id) {
            reach.extend(refs_of(&f.doc, id));
        }
    }
    assert!(seen.len() > plate.faces.len() * 10, "{}", seen.len());
    let same =
        |id: u64| f.doc.bytes()[f.doc.span(id).unwrap()] == w.doc.bytes()[w.doc.span(id).unwrap()];
    for &id in &seen {
        assert!(same(id), "part 0's #{id} changed");
    }
    let changed: Vec<u64> = f.doc.ids().filter(|&id| !same(id)).collect();
    assert!(
        changed.is_empty(),
        "original instances changed: {changed:?}"
    );
}

fn open_bytes(bytes: Vec<u8>) -> File {
    let parts = read_part_definitions(&bytes).unwrap();
    let doc = Document::parse(bytes).unwrap();
    File { parts, doc }
}

/// Threads, knurls and the general tolerance appended as raw text: written as `thread`,
/// `turned_knurl` and the 'default tolerances' class through the emission layer, their
/// WHERE rules checked, read back from those entities. A `default_tolerance_table` (an ISO
/// 2768-1 or an ASME-style one) is read, not written (decision 3): refused by name.
#[test]
fn threads_knurls_and_general_tolerances_are_standard_entities() {
    let p = {
        let mut built = PartPmi::default();
        built.features = vec![faces(&[0]), faces(&[1]), faces(&[2])];
        built.threads = vec![{
            let mut built = Thread::new(
                FeatureId(0),
                ThreadSide::Internal,
                length("8.", LengthUnit::Millimetre),
                Ratio(dec("1.")),
                "M".into(),
                "6H".into(),
                Hand::Right,
            );
            built.partial_area = Some(FeatureId(0));
            built.minor_diameter = Some(length("6.647", LengthUnit::Millimetre));
            built.pitch_diameter = Some(length("7.188", LengthUnit::Millimetre));
            built.runout = Some(FeatureId(1));
            built
        }];
        built.knurls = vec![{
            let mut built = Knurl::new(
                FeatureId(2),
                KnurlPattern::Diamond,
                length("20.", LengthUnit::Millimetre),
                length("19.8", LengthUnit::Millimetre),
                length("0.8", LengthUnit::Millimetre),
            );
            built.number_of_teeth = Some(Count(78));
            built.tooth_depth = Some(length("0.4", LengthUnit::Millimetre));
            built.helix_angle = Some(Angle::new(dec("30."), AngleUnit::Degree));
            built
        }];
        built.general = vec![GeneralTolerance::Class {
            text: "ISO 2768-mK".into(),
            standard: pmi::standards::Iso2768::recognise("ISO 2768-mK"),
        }];
        built
    };
    let w = written(&spool(), &p);
    let names: BTreeSet<Vec<String>> = w.added().into_iter().map(|id| w.names(id)).collect();
    for e in ["thread", "turned_knurl", "applied_area", "thread_runout"] {
        assert!(names.contains(&vec![e.to_string()]), "no {e}");
    }

    for table in [
        GeneralTolerance::Table {
            name: "ISO 2768-1 m".into(),
            cells: Vec::new(),
        },
        GeneralTolerance::Table {
            name: "ASME Y14.5 2 places".into(),
            cells: Vec::new(),
        },
    ] {
        let p = {
            let mut built = PartPmi::default();
            built.general = vec![table];
            built
        };
        match write(&spool(), &[(PartId(0), p)], Mode::Replace) {
            Err(WriteError::Refused(r)) => {
                assert_eq!(r.len(), 1);
                assert_eq!(r[0].item, ItemRef::General(0));
                assert!(r[0].why.contains("at least one cell"), "{}", r[0].why);
            }
            other => panic!("a table is refused: {:?}", other.err()),
        }
    }
}

fn thread_on(feature: usize, side: ThreadSide, runout: Option<usize>) -> Thread {
    {
        let mut built = Thread::new(
            FeatureId(feature),
            side,
            length("6.", LengthUnit::Millimetre),
            Ratio(dec("1.")),
            "M".into(),
            if side == ThreadSide::Internal {
                "6H"
            } else {
                "6g"
            }
            .into(),
            Hand::Right,
        );
        built.partial_area = Some(FeatureId(feature));
        built.minor_diameter = Some(length("4.917", LengthUnit::Millimetre));
        built.pitch_diameter = Some(length("5.35", LengthUnit::Millimetre));
        built.runout = runout.map(FeatureId);
        built
    }
}

/// The schema violations (`express::validate_document`) and rule violations
/// (`express_rules::check_all`) of `after` that `before` does not have.
fn new_violations(before: &Document, after: &Document) -> Vec<String> {
    let schema = express::validate_document(before);
    let rules = haecceity::express_rules::check_all(before);
    let mut out: Vec<String> = express::validate_document(after)
        .into_iter()
        .filter(|v| !schema.contains(v))
        .map(|v| v.to_string())
        .collect();
    out.extend(
        haecceity::express_rules::check_all(after)
            .into_iter()
            .filter(|v| !rules.contains(v))
            .map(|v| v.to_string()),
    );
    out
}

/// The `product_definition_shape`s of feature definitions (a thread's or knurl's, thread WR13).
fn feature_definition_shapes(doc: &Document) -> Vec<u64> {
    doc.ids()
        .filter(|&id| match doc.get(id).unwrap() {
            RawEntity::Simple {
                name, attributes, ..
            } if name.eq_ignore_ascii_case("product_definition_shape") => {
                matches!(attributes.get(2), Some(Attribute::EntityRef(d))
                    if matches!(doc.get(*d).unwrap(), RawEntity::Simple { name, .. }
                        if express::is_a(&name.to_ascii_lowercase(), "characterized_object")))
            }
            _ => false,
        })
        .collect()
}

/// specify-core-rust's U14 PMI on the spool's first four free faces: an internal thread (no
/// runout); an external thread with a runout and a straight knurl; and other PMI (a flatness)
/// to replace either with.
struct ThreadSets {
    internal: PartPmi,
    external_and_knurl: PartPmi,
    other: PartPmi,
}

fn thread_sets(f: &File) -> ThreadSets {
    let free = free_faces(f, 0, 4);
    ThreadSets {
        internal: {
            let mut built = PartPmi::default();
            built.features = vec![faces(&[free[0]])];
            built.threads = vec![thread_on(0, ThreadSide::Internal, None)];
            built
        },
        external_and_knurl: {
            let mut built = PartPmi::default();
            built.features = vec![faces(&[free[0]]), faces(&[free[1]]), faces(&[free[2]])];
            built.threads = vec![thread_on(0, ThreadSide::External, Some(1))];
            built.knurls = vec![{
                let mut built = Knurl::new(
                    FeatureId(2),
                    KnurlPattern::Straight,
                    length("20.", LengthUnit::Millimetre),
                    length("19.8", LengthUnit::Millimetre),
                    length("0.8", LengthUnit::Millimetre),
                );
                built.number_of_teeth = Some(Count(78));
                built.tooth_depth = Some(length("0.4", LengthUnit::Millimetre));
                built.root_fillet = Some(length("0.1", LengthUnit::Millimetre));
                built
            }];
            built
        },
        other: {
            let mut built = PartPmi::default();
            built.features = vec![faces(&[free[3]])];
            built.tolerances = vec![tolerance(
                ToleranceKind::Flatness,
                ToleranceTarget::Feature(FeatureId(0)),
                "0.05",
            )];
            built
        },
    }
}

/// A part with a thread haecceity wrote is written again (specify-core-rust's U14): read back
/// with nothing unconsumed (thread WR16's bare 'thread runout' aspect is the thread's), then
/// replaced with other PMI, replaced with the other thread set, and removed. Each write takes
/// the feature definition's `product_definition_shape` with its thread, is schema- and
/// rule-valid, and verifies (`pmi::verify`: exactly the items written, no consumed instance
/// surviving).
#[test]
fn a_written_thread_is_replaced_and_removed() {
    let f = spool();
    let s = thread_sets(&f);
    for (case, p, swap) in [
        ("internal", &s.internal, &s.external_and_knurl),
        ("external and knurl", &s.external_and_knurl, &s.internal),
    ] {
        let w = written(&f, p);
        assert_verified(&f, &w, p);
        assert!(
            w.read
                .findings
                .iter()
                .all(|x| x.kind != FindingKind::Unconsumed),
            "{case}: {:#?}",
            w.read.findings
        );
        let v = new_violations(&f.doc, &w.doc);
        assert!(v.is_empty(), "{case}: {v:#?}");
        let shapes = feature_definition_shapes(&w.doc);
        assert_eq!(shapes.len(), p.threads.len() + p.knurls.len(), "{case}");

        let g = open_bytes(w.doc.bytes().to_vec());
        for (mode, q) in [
            (Mode::Replace, &s.other),
            (Mode::Replace, swap),
            (Mode::Remove, &PartPmi::default()),
        ] {
            let w2 = write(&g, &[(PartId(0), q.clone())], mode)
                .unwrap_or_else(|e| panic!("{case} {mode:?}: {e}"));
            assert_reads_back(&w2, PartId(0), q);
            assert_verified_as(&g, &w2, q, mode);
            let v = new_violations(&g.doc, &w2.doc);
            assert!(v.is_empty(), "{case} {mode:?}: {v:#?}");
            for &id in &shapes {
                assert!(w2.doc.get(id).is_none(), "{case} {mode:?}: #{id} kept");
            }
            assert_eq!(
                feature_definition_shapes(&w2.doc).len(),
                q.threads.len() + q.knurls.len(),
                "{case} {mode:?}"
            );
        }
    }
}

/// #401: a knurl gets a callout on its knurled face, its diameter after knurling, pattern and
/// pitch, linked (as a thread's is) to the `product_definition_shape` of its `turned_knurl`.
#[cfg(feature = "presentation")]
#[test]
fn a_knurl_has_a_callout_linked_to_its_turned_knurl() {
    let f = spool();
    let w = written(&f, &thread_sets(&f).external_and_knurl);
    let text = "⌀20 AFTER KNURL; STRAIGHT KNURL P0.8";
    let callout = w
        .added()
        .into_iter()
        .find(|&id| {
            w.names(id) == ["draughting_callout"]
                && test_attribute(&w.doc, id, "representation_item", "name")
                    == Some(&Attribute::String(text.into()))
        })
        .expect("a knurl callout");
    let links: Vec<_> = w
        .added()
        .into_iter()
        .filter(|&id| {
            w.names(id)[0].starts_with("draughting_model_item_association")
                && refs_of(&w.doc, id).get(2) == Some(&callout)
        })
        .collect();
    assert_eq!(links.len(), 1);
    let shape = refs_of(&w.doc, links[0])[0];
    assert_eq!(w.names(shape), ["product_definition_shape"]);
    assert_eq!(w.names(refs_of(&w.doc, shape)[0]), ["turned_knurl"]);
    assert!(w.read.callouts.iter().any(|c| c.name == text));
}

/// The removal plan takes a feature definition's `product_definition_shape` only with what
/// uses it (`product_definition_shape` WR1 and UR1: the shape of a characterized object is that
/// object's), and still refuses a part's own shape as shared infrastructure and a feature
/// definition's shape that kept instances reference.
#[test]
fn removal_takes_a_feature_definitions_shape_only_with_its_feature() {
    use haecceity::removal::{self, PresentationPolicy as Policy};
    let f = spool();
    let free = free_faces(&f, 0, 1);
    let p = {
        let mut built = PartPmi::default();
        built.features = vec![faces(&[free[0]])];
        built.threads = vec![thread_on(0, ThreadSide::Internal, None)];
        built
    };
    let w = written(&f, &p);
    let g = open_bytes(w.doc.bytes().to_vec());
    let [shape] = feature_definition_shapes(&g.doc)[..] else {
        panic!("one feature definition shape")
    };
    let thread: BTreeSet<u64> = w.read.provenance.parts[0].threads[0]
        .iter()
        .copied()
        .collect();
    assert!(
        thread.contains(&shape),
        "the reader consumes it with its thread"
    );
    for policy in [Policy::Refuse, Policy::RemovePresentation] {
        let result = removal::plan(&g.doc, &thread, policy);
        if cfg!(feature = "presentation") && policy == Policy::Refuse {
            // Threads now own presentation too: Refuse must protect their callout.
            assert!(
                result.is_err(),
                "thread callout requires RemovePresentation"
            );
        } else {
            // Generic removal preserves independently named models: the written model keeps
            // its camera (#407; before it had one, the removal emptied it and was refused until
            // the caller named the model; the writer removes a model left with only its
            // camera).
            let plan = result.unwrap_or_else(|e| panic!("{policy:?}: {e}"));
            assert!(plan.removed.contains(&shape), "{policy:?}");
        }

        // Alone, the thread's aspects (kept) still reference it.
        let alone = removal::plan(&g.doc, &BTreeSet::from([shape]), policy).unwrap_err();
        assert!(alone.infrastructure.is_empty(), "{policy:?}: {alone}");
        assert!(!alone.blockers.is_empty(), "{policy:?}: {alone}");

        // The part's own shape stays shared infrastructure.
        let own = g.parts[0].shape;
        let refused = removal::plan(&g.doc, &BTreeSet::from([own]), policy).unwrap_err();
        assert_eq!(
            refused.infrastructure,
            [(own, "product_definition_shape".to_string())],
            "{policy:?}"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Editing: add, replace, remove; refusals; determinism
// ---------------------------------------------------------------------------------------------

/// Faces of `part` no usage of the file identifies (so new features take them without
/// sharing an item with the file's own), the first `n`.
fn free_faces(f: &File, part: usize, n: usize) -> Vec<usize> {
    let mut out = Vec::new();
    for (i, &face) in f.parts[part].faces.iter().enumerate() {
        let used = f.doc.referrers(face).iter().any(|&r| {
            let names: Vec<String> = match f.doc.get(r).unwrap() {
                RawEntity::Simple { name, .. } => vec![name.to_ascii_lowercase()],
                RawEntity::Complex { parts, .. } => {
                    parts.iter().map(|p| p.name.to_ascii_lowercase()).collect()
                }
            };
            names
                .iter()
                .any(|n| express::is_a(n, "item_identified_representation_usage"))
        });
        if !used {
            out.push(i);
            if out.len() == n {
                break;
            }
        }
    }
    assert_eq!(out.len(), n, "not enough free faces");
    out
}

/// A set of PMI to add beside a file's own: a datum on a free face, a fit, a perpendicularity
/// to the new datum.
fn addition(f: &File, part: usize, existing: &PartPmi) -> PartPmi {
    let free = free_faces(f, part, 2);
    let mut l = "Z".to_string();
    while existing.datums.iter().any(|d| d.label().as_str() == l) {
        l.push('Z');
    }
    let mut perp = tolerance(
        ToleranceKind::Perpendicularity,
        ToleranceTarget::Dimension(DimensionId(0)),
        "0.05",
    );
    perp.datums = Some(system(&[0]));
    {
        let mut built = PartPmi::default();
        built.features = vec![faces(&[free[0]]), faces(&[free[1]])];
        built.datums = vec![datum(&l, 0)];
        built.dimensions = vec![size(
            1,
            "10.",
            DimTolerance::Fit {
                class: fit("H7"),
                limits: None,
            },
        )];
        built.tolerances = vec![perp];
        built
    }
}

/// Byte preservation: PMI added onto every NIST AP242 file and every specify-core input
/// leaves every original instance byte for byte, the original PMI reads back unchanged (the
/// new items besides), and FILE_SCHEMA as it was.
#[test]
fn add_keeps_every_original_byte() {
    let mut files: Vec<PathBuf> = std::fs::read_dir(common::fixtures().join("ap242/specify"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.to_string_lossy().ends_with(".step.gz"))
        .collect();
    // The committed NIST models, and the rest of NIST's set when HAECCEITY_NIST_PMI names it.
    let committed: Vec<PathBuf> = std::fs::read_dir(common::fixtures().join("ap242/nist"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.to_string_lossy().ends_with(".stp.gz"))
        .collect();
    let name = |p: &Path| p.file_name().unwrap().to_string_lossy().replace(".gz", "");
    let committed_names: BTreeSet<String> = committed.iter().map(|p| name(p)).collect();
    files.extend(committed);
    files.extend(
        nist_files()
            .into_iter()
            .filter(|p| !committed_names.contains(&name(p))),
    );
    files.sort();
    let mut problems = Vec::new();
    for path in files {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let bytes = file_bytes(&path);
        let Ok(parts) = read_part_definitions(&bytes) else {
            continue;
        };
        let f = File {
            parts,
            doc: Document::parse(bytes).unwrap(),
        };
        let r0 = pmi::read(&f.doc, &f.parts).unwrap();
        let add = addition(&f, 0, &r0.parts[0]);
        let w = match write(&f, &[(PartId(0), add.clone())], Mode::Add) {
            Ok(w) => w,
            Err(e) => {
                problems.push(format!("{name}: {e}"));
                continue;
            }
        };
        for id in f.doc.ids() {
            if f.doc.bytes()[f.doc.span(id).unwrap()] != w.doc.bytes()[w.doc.span(id).unwrap()] {
                problems.push(format!("{name}: #{id} changed"));
            }
        }
        if w.doc.file_schema() != f.doc.file_schema() {
            problems.push(format!("{name}: FILE_SCHEMA changed"));
        }
        for (i, p) in r0.parts.iter().enumerate() {
            let d: Vec<String> = differences_as_stated(p, &w.read.parts[i])
                .into_iter()
                .filter(|d| d.contains("only in the first"))
                .collect();
            if !d.is_empty() {
                problems.push(format!(
                    "{name} part {i}: original PMI lost: {}",
                    d.join("; ")
                ));
            }
        }
        // What was added reads back: the original's items plus exactly these.
        let mut expect = r0.parts[0].clone();
        merge(&mut expect, &add);
        let d = differences_as_stated(&expect, &w.read.parts[0]);
        if !d.is_empty() {
            problems.push(format!("{name}: added PMI differs: {}", d.join("; ")));
        }
        if w.read
            .findings
            .iter()
            .any(|x| x.ids.iter().any(|&id| id > w.max))
        {
            problems.push(format!("{name}: findings on added instances"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// `b`'s items appended to `a` (indices shifted).
fn merge(a: &mut PartPmi, b: &PartPmi) {
    let (nf, nd, nn) = (a.features.len(), a.datums.len(), a.dimensions.len());
    let f = |x: FeatureId| FeatureId(x.0 + nf);
    a.features.extend(b.features.iter().cloned());
    for d in &b.datums {
        a.datums
            .push(Datum::new(d.label().clone(), d.feature().map(f), Vec::new()).unwrap());
    }
    for d in &b.dimensions {
        let mut d = d.clone();
        if let DimensionKind::Size { feature, .. } = &mut d.kind {
            *feature = f(*feature);
        }
        a.dimensions.push(d);
    }
    for t in &b.tolerances {
        let mut t = t.clone();
        t.target = match t.target {
            ToleranceTarget::Feature(x) => ToleranceTarget::Feature(f(x)),
            ToleranceTarget::Dimension(x) => ToleranceTarget::Dimension(DimensionId(x.0 + nn)),
            other => other,
        };
        if let Some(s) = &t.datums {
            t.datums = Some(
                DatumSystem::new(
                    s.compartments()
                        .iter()
                        .map(|c| {
                            let mut built = Compartment::default();
                            built.references = c
                                .references
                                .iter()
                                .map(|r| {
                                    let mut built = DatumReference::new(DatumId(r.datum.0 + nd));
                                    built.modifiers = r.modifiers.clone();
                                    built
                                })
                                .collect();
                            built.modifiers = c.modifiers.clone();
                            built
                        })
                        .collect(),
                )
                .unwrap(),
            );
        }
        a.tolerances.push(t);
    }
}

/// PMI practice §6.9.7: one datum system per reference frame of a part. A tolerance Add
/// writes against a frame the part already has cites that frame's kept `datum_system`
/// rather than a second, equal one.
#[test]
fn add_reuses_an_equal_datum_system() {
    use common::pmi_usage::is_a;
    let f = spool();
    let r0 = pmi::read(&f.doc, &f.parts).unwrap();
    let old = &r0.parts[0];
    let ds = old
        .tolerances
        .iter()
        .find_map(|t| t.datums.clone())
        .expect("a tolerance with a datum system");
    let cited: Vec<DatumId> = ds
        .compartments()
        .iter()
        .flat_map(|c| c.references.iter().map(|r| r.datum))
        .collect();
    let mut add = PartPmi::default();
    for (i, d) in cited.iter().enumerate() {
        let datum = &old.datums[d.0];
        add.features
            .push(old.features[datum.feature().unwrap().0].clone());
        add.datums
            .push(Datum::new(datum.label().clone(), Some(FeatureId(i)), Vec::new()).unwrap());
    }
    let index = |d: DatumId| DatumId(cited.iter().position(|&c| c == d).unwrap());
    let compartments = ds
        .compartments()
        .iter()
        .map(|c| {
            let mut built = c.clone();
            for r in &mut built.references {
                r.datum = index(r.datum);
            }
            built
        })
        .collect();
    add.features.push(faces(&free_faces(&f, 0, 1)));
    let mut t = tolerance(
        ToleranceKind::Perpendicularity,
        ToleranceTarget::Feature(FeatureId(cited.len())),
        "0.04",
    );
    t.datums = Some(DatumSystem::new(compartments).unwrap());
    add.tolerances = vec![t];
    let systems = |doc: &Document| -> Vec<String> {
        doc.ids()
            .filter(|&id| is_a(doc, id, "datum_system"))
            .map(|id| {
                refs_of(doc, id)
                    .into_iter()
                    .skip(1)
                    .map(|c| format!("{:?}", doc.get(c).unwrap()))
                    .collect::<Vec<_>>()
                    .join("|")
            })
            .collect()
    };
    let w = write(&f, &[(PartId(0), add)], Mode::Add).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(w.report.reused_datums.len(), cited.len());
    let after = systems(&w.doc);
    assert_eq!(after.len(), systems(&f.doc).len(), "{after:#?}");
    let new = w.read.parts[0]
        .tolerances
        .iter()
        .find(|t| t.kind == ToleranceKind::Perpendicularity && t.magnitude == Some(mm("0.04")))
        .unwrap();
    assert_eq!(
        new.datums.as_ref().map(|d| d.compartments().len()),
        Some(ds.compartments().len())
    );
}

/// Add resolves a label the part already has to its datum (same faces); other faces are
/// refused by name.
#[test]
fn add_resolves_an_existing_datum_label() {
    let f = spool();
    let r0 = pmi::read(&f.doc, &f.parts).unwrap();
    let old = &r0.parts[0];
    let a = old
        .datums
        .iter()
        .find(|d| d.label().as_str() == "A")
        .expect("datum A");
    let fa = old.features[a.feature().unwrap().0].clone();
    let free = free_faces(&f, 0, 1);
    let mut t = tolerance(
        ToleranceKind::Parallelism,
        ToleranceTarget::Feature(FeatureId(1)),
        "0.04",
    );
    t.datums = Some(system(&[0]));
    let add = {
        let mut built = PartPmi::default();
        built.features = vec![fa, faces(&free)];
        built.datums = vec![datum("A", 0)];
        built.tolerances = vec![t];
        built
    };
    let w = write(&f, &[(PartId(0), add)], Mode::Add).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(w.report.reused_datums.len(), 1);
    assert!(w.added().into_iter().all(|id| w.names(id) != ["datum"]));
    let after = &w.read.parts[0];
    assert_eq!(after.datums.len(), old.datums.len());
    let par = after
        .tolerances
        .iter()
        .find(|t| t.kind == ToleranceKind::Parallelism)
        .unwrap();
    let ds = par.datums.as_ref().unwrap();
    assert_eq!(
        after.datums[ds.compartments()[0].references[0].datum.0]
            .label()
            .as_str(),
        "A"
    );

    let other = {
        let mut built = PartPmi::default();
        built.features = vec![faces(&free)];
        built.datums = vec![datum("A", 0)];
        built
    };
    match write(&f, &[(PartId(0), other)], Mode::Add) {
        Err(WriteError::Refused(r)) => {
            assert_eq!(r[0].item, ItemRef::Datum(0));
            assert!(r[0].why.contains("other faces"), "{}", r[0].why);
        }
        other => panic!("refused: {:?}", other.err()),
    }
}

/// Add resolves a label the part sets up by datum targets when the planned datum feature is
/// the faces those targets lie on (`target_faces`): new frames cite the file's datum, whose
/// targets stay as written, and no datum feature is made; other faces are refused by name
/// (for specify-pmi#317).
#[test]
fn add_resolves_a_datum_set_up_by_targets_on_its_faces() {
    let f = fixture("ap242/nist/nist_ctc_02_asme1_ap242-e2.stp.gz");
    let r0 = pmi::read(&f.doc, &f.parts).unwrap();
    let old = &r0.parts[0];
    assert_eq!((old.datums.len(), old.datum_targets.len()), (10, 9));
    // The datum entity read as datum `d`.
    let entity = |doc: &Document, r: &PmiRead, d: usize| {
        r.provenance.parts[0].datums[d]
            .iter()
            .copied()
            .find(|&id| {
                matches!(doc.get(id), Some(RawEntity::Simple { name, .. })
                    if name.eq_ignore_ascii_case("datum"))
            })
            .unwrap()
    };
    let by_label = |l: &str| {
        let d = old.datums.iter().position(|d| d.label().as_str() == l);
        entity(&f.doc, &r0, d.unwrap())
    };
    let (a, c) = (by_label("A"), by_label("C"));
    let free = free_faces(&f, 0, 1);
    let mut t = tolerance(
        ToleranceKind::Position,
        ToleranceTarget::Feature(FeatureId(2)),
        "0.1",
    );
    t.datums = Some(system(&[0, 1]));
    let add = |a_on: usize| {
        let mut built = PartPmi::default();
        built.features = vec![faces(&[a_on]), faces(&[18]), faces(&free)];
        built.datums = vec![datum("A", 0), datum("C", 1)];
        built.tolerances = vec![t.clone()];
        built
    };
    let w = write(&f, &[(PartId(0), add(411))], Mode::Add).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(w.report.reused_datums.len(), 2);
    for id in w.added() {
        let names = w.names(id);
        assert!(
            !names.iter().any(|n| n == "datum" || n == "datum_feature"),
            "#{id} {names:?}"
        );
    }
    let after = &w.read.parts[0];
    assert_eq!(after.datums, old.datums);
    assert_eq!(after.datum_targets, old.datum_targets);
    assert_eq!(after.tolerances.len(), old.tolerances.len() + 1);
    let pos = after
        .tolerances
        .iter()
        .find(|t| matches!(t.target, ToleranceTarget::Feature(x) if after.features[x.0] == faces(&free)))
        .expect("the added position tolerance");
    assert_eq!(pos.kind, ToleranceKind::Position);
    let cited: Vec<u64> = pos
        .datums
        .as_ref()
        .unwrap()
        .compartments()
        .iter()
        .map(|c| entity(&w.doc, &w.read, c.references[0].datum.0))
        .collect();
    assert_eq!(cited, vec![a, c]);

    // Face 74 is not where A's targets lie (face 411).
    match write(&f, &[(PartId(0), add(74))], Mode::Add) {
        Err(WriteError::Refused(r)) => {
            assert_eq!(r[0].item, ItemRef::Datum(0));
            assert!(
                r[0].why.contains("other faces")
                    && r[0].why.contains("targets on faces 411")
                    && r[0].why.contains("faces 74"),
                "{}",
                r[0].why
            );
        }
        other => panic!("refused: {:?}", other.err()),
    }
}

/// A location measured from a datum (CTC-02's B, the centre plane its targets set up, for
/// specify-pmi#317): Add writes a `dimensional_location` whose `relating_shape_aspect` is the
/// file's `datum` B itself, and it reads back as a location from that datum. A location from
/// B's faces still relates the faces' shape aspect. Its callout measures along B's plane
/// normal (x) when the nominal fits, and is refused with a reason, not measured along y, when
/// it does not.
#[test]
fn add_writes_a_location_from_a_datum_as_relating_the_datum() {
    let f = fixture("ap242/nist/nist_ctc_02_asme1_ap242-e2.stp.gz");
    let r0 = pmi::read(&f.doc, &f.parts).unwrap();
    let old = &r0.parts[0];
    let b = old
        .datums
        .iter()
        .position(|d| d.label().as_str() == "B")
        .unwrap();
    let b_entity = r0.provenance.parts[0].datums[b]
        .iter()
        .copied()
        .find(|&id| {
            matches!(f.doc.get(id), Some(RawEntity::Simple { name, .. })
                if name.eq_ignore_ascii_case("datum"))
        })
        .unwrap();
    // A hole 20 mm from B's centre plane x = 0, its axis across x.
    let hole = vec![470];
    let location = |from: usize, nominal: &str| {
        let mut built = Dimension::new(
            DimensionKind::Location {
                from: FeatureId(from),
                to: FeatureId(2),
                kind: LocationKind::LinearDistance,
                path: None,
                directed: false,
                angle: None,
            },
            DimTolerance::None,
        );
        built.nominal = Some(mm(nominal));
        built
    };
    let mut add = PartPmi::default();
    // B as Specify plans it: the faces its targets lie on, resolved to the file's datum.
    add.features = vec![
        faces(&[4, 6, 13, 19]),
        Feature::Datum(DatumId(0)),
        faces(&hole),
    ];
    add.datums = vec![datum("B", 0)];
    add.dimensions = vec![location(1, "20"), location(0, "341"), location(1, "340")];
    let w = write(&f, &[(PartId(0), add)], Mode::Add).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(w.report.reused_datums.len(), 1);
    let relating: Vec<(u64, Vec<String>)> = w
        .added()
        .into_iter()
        .filter(|&id| w.names(id) == ["dimensional_location"])
        .map(|id| {
            let t = w.text(id);
            let refs: Vec<u64> = t
                .split('#')
                .skip(2)
                .map(|x| {
                    x.trim_end_matches(|c: char| !c.is_ascii_digit())
                        .split(|c: char| !c.is_ascii_digit())
                        .next()
                        .unwrap()
                        .parse()
                        .unwrap()
                })
                .collect();
            (refs[0], w.names(refs[0]))
        })
        .collect();
    assert_eq!(relating.len(), 3, "{relating:?}");
    let datum = (b_entity, vec!["datum".to_string()]);
    assert_eq!(relating.iter().filter(|r| **r == datum).count(), 2);
    assert!(
        relating
            .iter()
            .any(|(id, n)| *id != b_entity && n.iter().any(|n| n.ends_with("shape_aspect"))),
        "{relating:?}"
    );

    // Read back: the location from B ends on the datum itself; nothing else changed.
    let after = &w.read.parts[0];
    assert_eq!(after.datums, old.datums);
    assert_eq!(after.dimensions.len(), old.dimensions.len() + 3);
    let from_datum: Vec<&Dimension> = after
        .dimensions
        .iter()
        .filter(|d| {
            matches!(d.kind, DimensionKind::Location { from, .. }
                if matches!(after.features[from.0], Feature::Datum(x) if x.0 == b))
        })
        .collect();
    assert_eq!(from_datum.len(), 2);
    let DimensionKind::Location { to, .. } = from_datum[0].kind else {
        unreachable!()
    };
    assert_eq!(after.features[to.0], faces(&hole));
    assert_eq!(from_datum[0].nominal, Some(mm("20.")));
    #[cfg(feature = "presentation")]
    {
        let defs = read_part_definitions(w.doc.bytes()).unwrap();
        let part = haecceity::step::read_part(w.doc.bytes(), &defs[0]).unwrap();
        let ms = haecceity::presentation::linear::measurements(&part, &defs[0], after);
        // The location from the datum (not from B's faces) with this nominal.
        let measured = |nominal: &str| {
            let i = after
                .dimensions
                .iter()
                .position(|d| {
                    d.nominal == Some(mm(nominal)) && from_datum.iter().any(|x| std::ptr::eq(*x, d))
                })
                .unwrap();
            ms[i].as_ref().map(|m| m.direction)
        };
        let along = measured("20.").expect("measured from B's plane");
        assert!((along[0].abs() - 1.).abs() < 1e-9, "{along:?}");
        assert_eq!(measured("340."), None);
        assert_eq!(
            w.report
                .presentation_warnings
                .iter()
                .filter(|m| m.contains("not the distance from the datum's plane"))
                .count(),
            1,
            "{:?}",
            w.report.presentation_warnings
        );
    }
    // Written again as read, it reads back the same.
    let again = written(&f, after);
    assert!(pmi::write::differences(after, &again.read.parts[0]).is_empty());
}

/// FTC-10's hole on faces 238/239 runs along y; the reader derives its axis as `-0., 1., 0.`.
/// A derived axis written as `0, 1, 0` (as Specify states it) verifies: a negative zero is
/// zero, not a different axis (Specify's Save on FTC-10 was refused for it).
#[test]
fn a_derived_axis_stated_with_zero_verifies_against_a_negative_zero() {
    let f = fixture("ap242/nist/nist_ftc_10_asme1_ap242-e2.stp.gz");
    let l = |t: &str| length(t, LengthUnit::Millimetre);
    let mut axis = DerivedGeometry::new(
        DerivedGeometryKind::Axis,
        [l("31.9"), l("21"), l("-30")],
        Direction([dec("0"), dec("1"), dec("0")]),
    );
    axis.deriving_faces = vec![FaceIndex(238), FaceIndex(239)];
    axis.radius = Some(l("1.2295"));
    let mut p = PartPmi::default();
    p.features = vec![
        faces(&[238, 239]),
        Feature::Derived {
            kind: DerivedKind::Derived,
            from: vec![FeatureId(0)],
            geometry: Some(DerivedGeometryId(0)),
        },
        faces(&free_faces(&f, 0, 1)),
    ];
    p.derived_geometry = vec![axis];
    p.dimensions = vec![{
        let mut built = Dimension::new(
            DimensionKind::Location {
                from: FeatureId(1),
                to: FeatureId(2),
                kind: LocationKind::LinearDistance,
                path: None,
                directed: false,
                angle: None,
            },
            DimTolerance::None,
        );
        built.nominal = Some(mm("10"));
        built
    }];
    let w = write(&f, &[(PartId(0), p.clone())], Mode::Add).unwrap_or_else(|e| panic!("{e}"));
    let read = &w.read.parts[0];
    let g = read
        .features
        .iter()
        .find_map(|x| match x {
            Feature::Derived {
                geometry: Some(g), ..
            } => Some(&read.derived_geometry[g.0]),
            _ => None,
        })
        .unwrap();
    assert_eq!(g.direction.0[0].as_str(), "-0");
    assert_verified_as(&f, &w, &p, Mode::Add);
}

/// Remove on a specify-core-written file removes exactly its PMI: nothing is read afterwards,
/// every instance the reader did not consume stays byte for byte (presentation containers
/// rewritten, listed), and what the reader consumed is gone.
#[test]
fn remove_takes_exactly_the_parts_pmi() {
    for name in ["spool_fits", "bolt_thread_knurl", "assembly_plate_pin"] {
        let f = fixture(&format!("ap242/specify/{name}.step.gz"));
        let r0 = pmi::read(&f.doc, &f.parts).unwrap();
        let all: Vec<(PartId, PartPmi)> = (0..f.parts.len())
            .map(|i| (PartId(i), PartPmi::default()))
            .collect();
        let w = write(&f, &all, Mode::Remove).unwrap_or_else(|e| panic!("{name}: {e}"));
        for (i, p) in w.read.parts.iter().enumerate() {
            assert_eq!(p, &PartPmi::default(), "{name} part {i} keeps PMI");
        }
        let consumed: BTreeSet<u64> = r0.provenance.parts.iter().flat_map(|p| p.all()).collect();
        let removed: BTreeSet<u64> = w.report.removed.iter().copied().collect();
        assert!(
            consumed.is_subset(&removed),
            "{name}: consumed instances survive"
        );
        let rewritten: BTreeSet<u64> = w.report.rewritten.iter().copied().collect();
        for id in f.doc.ids() {
            if removed.contains(&id) || rewritten.contains(&id) {
                assert!(w.doc.get(id).is_none() || rewritten.contains(&id));
                continue;
            }
            assert_eq!(
                f.doc.bytes()[f.doc.span(id).unwrap()],
                w.doc.bytes()[w.doc.span(id).unwrap()],
                "{name}: #{id} changed"
            );
        }
        // Everything removed beyond the consumed PMI is presentation or the PMI's own parts.
        for id in removed.difference(&consumed) {
            let fam = haecceity::removal::instance_family(&f.doc, *id);
            assert_ne!(
                fam,
                express::Family::SemanticPmi,
                "{name}: unconsumed PMI #{id} removed"
            );
        }
        assert!(w.added().is_empty());
    }
}

/// Every refusal of every part at once, each naming its item.
#[test]
fn refusals_name_every_item() {
    let f = spool();
    let p = {
        let mut built = PartPmi::default();
        built.features = vec![
            faces(&[0]),
            Feature::Group {
                members: vec![FeatureId(0)],
                kind: GroupKind::Unstated,
            },
        ];
        built.datum_targets = vec![
            DatumTarget::new(
                1,
                TargetShape::Line {
                    length: length("-1.", LengthUnit::Millimetre),
                },
                Some(Placement::new(std::array::from_fn(|_| {
                    length("0.", LengthUnit::Millimetre)
                }))),
                None,
                None,
            )
            .unwrap(),
        ];
        built.datums = vec![Datum::new(label("A"), None, vec![DatumTargetId(0)]).unwrap()];
        built.notes = vec![Note::new("surface texture".into(), "Ra 1.6".into())];
        built.material = Some({
            let mut built = Material::new("steel".into());
            built.density = Some(Density::new(dec("7.85"), vec![("gram".into(), dec("1."))]));
            built
        });
        built.decimal_places = Some(4);
        built.general = vec![GeneralTolerance::Table {
            name: "precision".into(),
            cells: vec![common::pmi_targets::decimal_cell()],
        }];
        built.dimensions = vec![{
            let mut built = size(0, "1.", DimTolerance::None);
            built.nominal = Some(Value::length(dec("35"), LengthUnit::Millimetre));
            built
        }];
        built
    };
    match write(&f, &[(PartId(0), p)], Mode::Replace) {
        Err(WriteError::Refused(r)) => {
            let items: BTreeSet<ItemRef> = r.iter().map(|x| x.item).collect();
            for i in [
                ItemRef::Feature(1),
                ItemRef::DatumTarget(0),
                ItemRef::Material,
                ItemRef::DecimalPlaces,
            ] {
                assert!(items.contains(&i), "{i:?} not refused: {r:#?}");
            }
        }
        other => panic!("refused: {:?}", other.err()),
    }
}

/// Determinism: the same input gives the same bytes (each write's maps hash with fresh seeds).
#[test]
fn writes_are_deterministic() {
    let f = fixture("ap242/nist/nist_stc_06_asme1_ap242-e3.stp.gz");
    let r = pmi::read(&f.doc, &f.parts).unwrap();
    let mut p = r.parts[0].clone();
    p.tolerance_relations.clear();
    let run = || {
        let (edit, _) = pmi::write(
            &f.doc,
            &f.parts,
            &[(PartId(0), p.clone())],
            Mode::Replace,
            PresentationPolicy::RemovePresentation,
        )
        .unwrap();
        f.doc.apply(&edit).unwrap().bytes
    };
    let a = run();
    let b = run();
    assert!(a == b, "two writes differ");
}

/// NIST's MBE PMI test models: the `.stp` files of the directory `HAECCEITY_NIST_PMI` names
/// (NIST's `NIST-PMI-STEP-Files`); none when it is not set, unless
/// `HAECCEITY_NIST_PMI_REQUIRED` is.
fn nist_files() -> Vec<PathBuf> {
    let Some(dir) = std::env::var_os("HAECCEITY_NIST_PMI").map(PathBuf::from) else {
        assert!(
            std::env::var_os("HAECCEITY_NIST_PMI_REQUIRED").is_none(),
            "HAECCEITY_NIST_PMI_REQUIRED is set but HAECCEITY_NIST_PMI is not"
        );
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "stp"))
        .collect();
    out.sort();
    out
}

// ---------------------------------------------------------------------------------------------
// Corpus: specify-core's intents written onto the original files, compared with what
// specify-core wrote
// ---------------------------------------------------------------------------------------------

type Json = serde_json::Value;

fn num(v: &Json) -> Decimal {
    // JSON numbers as their shortest decimal, written with a point (a Part 21 REAL).
    let t = v.to_string();
    let t = if t.contains('.') || t.contains('e') || t.contains('E') {
        t
    } else {
        format!("{t}.")
    };
    Decimal::parse(&t).unwrap()
}

/// specify-core's intent for one part as a [`PartPmi`] (millimetres, specify-core's face
/// numbering), and what of it has no standard form (refused here, compared nowhere).
fn intent_pmi(intent: &Json) -> (PartPmi, Vec<String>) {
    let mut p = PartPmi::default();
    let mut not_written = Vec::new();
    let feature = |p: &mut PartPmi, faces_: &Json| -> FeatureId {
        let f = faces(
            &faces_
                .as_array()
                .unwrap()
                .iter()
                .map(|x| x.as_u64().unwrap() as usize)
                .collect::<Vec<_>>(),
        );
        if let Some(i) = p.features.iter().position(|x| *x == f) {
            return FeatureId(i);
        }
        p.features.push(f);
        FeatureId(p.features.len() - 1)
    };
    let mut labels: Vec<String> = Vec::new();
    for d in intent["datums"].as_array().unwrap() {
        let f = feature(&mut p, &d["faces"]);
        let l = d["letter"].as_str().unwrap();
        labels.push(l.to_string());
        p.datums
            .push(Datum::new(label(l), Some(f), Vec::new()).unwrap());
    }
    let datums = |r: &Json| -> Option<DatumSystem> {
        let ls = r["datums"].as_array()?;
        Some(system(
            &ls.iter()
                .map(|l| {
                    labels
                        .iter()
                        .position(|x| x == l.as_str().unwrap())
                        .unwrap()
                })
                .collect::<Vec<_>>(),
        ))
    };
    let mm_n = |v: &Json| Value::length(num(v), LengthUnit::Millimetre);
    for r in intent["requirements"].as_array().unwrap() {
        let kind = r["kind"].as_str().unwrap();
        match kind {
            "size" => {
                let f = feature(&mut p, &r["faces"]);
                let tolerance = match r["fit"].as_str() {
                    Some(c) => DimTolerance::Fit {
                        class: fit(c),
                        limits: None,
                    },
                    None if r["upper"].is_number() => DimTolerance::Deviations(
                        Bounds::new(mm_n(&r["upper"]), mm_n(&r["lower"])).unwrap(),
                    ),
                    None => DimTolerance::None,
                };
                p.dimensions.push({
                    let mut built = size(f.0, "1.", tolerance);
                    built.nominal = Some(mm_n(&r["nominal"]));
                    built
                });
            }
            "location" => {
                let to = feature(&mut p, &r["faces"]);
                let from = feature(&mut p, &r["reference"]);
                p.dimensions.push({
                    let mut built = Dimension::new(
                        DimensionKind::Location {
                            from,
                            to,
                            kind: LocationKind::LinearDistance,
                            path: None,
                            directed: false,
                            angle: None,
                        },
                        if r["basic"].as_bool() == Some(true) {
                            DimTolerance::Basic
                        } else {
                            DimTolerance::None
                        },
                    );
                    built.nominal = Some(mm_n(&r["distance"]));
                    built
                });
            }
            "position" | "runout" | "flatness" | "perpendicularity" | "parallelism" | "profile" => {
                let f = feature(&mut p, &r["faces"]);
                let k = match kind {
                    "position" => ToleranceKind::Position,
                    "runout" => ToleranceKind::CircularRunout,
                    "flatness" => ToleranceKind::Flatness,
                    "perpendicularity" => ToleranceKind::Perpendicularity,
                    "parallelism" => ToleranceKind::Parallelism,
                    _ => ToleranceKind::SurfaceProfile,
                };
                let mut t = tolerance(k, ToleranceTarget::Feature(f), "1.");
                t.magnitude = Some(mm_n(&r["tolerance"]));
                t.datums = datums(r);
                if r["diametral"].as_bool() == Some(true) {
                    t.zone = Some(Zone::new(ZoneForm::CylindricalOrCircular));
                }
                if r["mmc"].as_bool() == Some(true) {
                    t.modifiers
                        .push(ToleranceModifier::MaximumMaterialRequirement);
                }
                p.tolerances.push(t);
            }
            "thread" => {
                let f = feature(&mut p, &r["faces"]);
                let designation = r["designation"].as_str().unwrap();
                let major = num(&r.get("nominal").cloned().unwrap_or_else(|| {
                    serde_json::from_str(designation.trim_start_matches('M')).unwrap()
                }));
                p.threads.push({
                    let mut built = Thread::new(
                        f,
                        if r["side"] == "internal" {
                            ThreadSide::Internal
                        } else {
                            ThreadSide::External
                        },
                        Length::new(major.clone(), LengthUnit::Millimetre),
                        Ratio(dec("1.")),
                        "M".into(),
                        r["class"].as_str().unwrap().into(),
                        if r["hand"] == "LH" {
                            Hand::Left
                        } else {
                            Hand::Right
                        },
                    );
                    built.partial_area = Some(f);
                    built.qualifier = Some(r["spec"].as_str().unwrap().into());
                    built.nominal_size = Some(Length::new(major, LengthUnit::Millimetre));
                    built
                });
                // Pitch, tapping drill and depths are not thread semantics (design: Threads
                // and knurls): a user defined attribute set on the thread's feature.
                let mut items = vec![(
                    "pitch".to_string(),
                    AttributeValue::Measure(mm_n(&r["pitch"])),
                )];
                for (k, n) in [
                    ("drill_diameter", "tapping drill diameter"),
                    ("drill_depth", "tapping drill depth"),
                    ("full_thread", "full thread depth"),
                    ("length", "thread length"),
                ] {
                    if r[k].is_number() {
                        items.push((n.to_string(), AttributeValue::Measure(mm_n(&r[k]))));
                    }
                }
                if r["through"].is_boolean() {
                    not_written.push(format!(
                        "thread on {}: 'through' is a boolean, which the writer refuses (the reader cannot read it back)",
                        r["faces"]
                    ));
                }
                p.attributes.push({
                    let mut built = AttributeSet::default();
                    built.name = "thread manufacturing".into();
                    built.on = Some(NoteOwner::Feature(f));
                    built.items = items;
                    built
                });
            }
            other => not_written.push(format!(
                "{other} on {}: the intent lacks parameters its standard entity requires",
                r["faces"]
            )),
        }
    }
    let part = &intent["part"];
    if let Some(m) = part["material"].as_str() {
        p.material = Some(Material::new(m.into()));
    }
    if let Some(g) = part["general_tolerance"].as_str() {
        p.general.push(GeneralTolerance::Class {
            text: g.into(),
            standard: pmi::standards::Iso2768::recognise(g),
        });
    }
    for k in ["surface_finish", "edges"] {
        if part[k].is_string() {
            not_written.push(format!("{k}: no standard form in the model (decision 5)"));
        }
    }
    (p, not_written)
}

/// The original file of a specify-core case.
fn original(input: &str) -> Option<PathBuf> {
    let (kind, rel) = input.split_once(':').unwrap();
    match kind {
        "corpus" => {
            let dir = common::corpus_dir();
            if dir.is_none() {
                assert!(
                    std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none(),
                    "QUIDDITY_CORPUS_REQUIRED is set but the corpus is missing"
                );
            }
            dir.map(|d| d.join(rel))
        }
        "assembly" => Some(common::fixtures().join("ap242/assembly").join(rel)),
        "nist" => Some(
            common::fixtures()
                .join("ap242/nist")
                .join(format!("{rel}.gz")),
        ),
        _ => panic!("{input}"),
    }
}

/// For every specify-core case: its intent written onto the ORIGINAL file (AP214 files become
/// AP242, decision 1, each pinned upgradable in corpus_upgrade.json) reads back as written;
/// compared with what specify-core wrote, every difference matches a pinned pattern with a
/// verdict (`references/pmi_write.json` "corpus").
#[test]
fn specify_intents_written_onto_the_original_files() {
    let pins = load_pins();
    let patterns = pins["corpus"]["patterns"].as_array().unwrap();
    common::check_verdicts("references/pmi_write.json corpus", patterns);
    let mut problems = Vec::new();
    let mut actual = serde_json::Map::new();
    let dir = common::fixtures().join("ap242/specify");
    let mut cases: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .filter_map(|n| n.strip_suffix(".meta.json").map(str::to_string))
        .collect();
    cases.sort();
    for case in cases {
        let meta: Json = serde_json::from_str(
            &std::fs::read_to_string(dir.join(format!("{case}.meta.json"))).unwrap(),
        )
        .unwrap();
        let Some(path) = original(meta["input"].as_str().unwrap()) else {
            continue;
        };
        let intents: Json = serde_json::from_str(
            &std::fs::read_to_string(dir.join(format!("{case}.intent.json"))).unwrap(),
        )
        .unwrap();
        let intents: Vec<Json> = match intents {
            Json::Array(a) => a,
            one => vec![one],
        };
        let f = open(&path);
        let spec = fixture(&format!("ap242/specify/{case}.step.gz"));
        let spec_read = pmi::read(&spec.doc, &spec.parts).unwrap();
        let mut pmi_ = Vec::new();
        let mut entry = serde_json::Map::new();
        for intent in &intents {
            let part = intent["binding"]["part"].as_u64().unwrap() as usize;
            let (p, not_written) = intent_pmi(intent);
            for n in not_written {
                entry
                    .entry("not written")
                    .or_insert(Json::Array(Vec::new()))
                    .as_array_mut()
                    .unwrap()
                    .push(format!("part {part}: {n}").into());
            }
            pmi_.push((PartId(part), p));
        }
        let w = match write(&f, &pmi_, Mode::Add) {
            Ok(w) => w,
            Err(e) => {
                problems.push(format!("{case}: {e}"));
                continue;
            }
        };
        entry.insert("schema".into(), format!("{:?}", w.report.schema).into());
        let mut diffs: Vec<String> = Vec::new();
        let before = pmi::read(&f.doc, &f.parts).unwrap();
        for (part, p) in &pmi_ {
            if before.parts[part.0] == PartPmi::default() {
                assert_reads_back(&w, *part, p);
            } else {
                // Beside the file's own PMI (NIST CTC-01): what was written is all there.
                let lost: Vec<String> = differences_as_stated(p, &w.read.parts[part.0])
                    .into_iter()
                    .filter(|d| d.contains("only in the first"))
                    .collect();
                assert!(lost.is_empty(), "{case}: {lost:?}");
            }
            // Compared by meaning; and as stated only for values in metres (specify-core's
            // tolerance unit), which are equal in meaning.
            let stated = differences_as_stated(&spec_read.parts[part.0], &w.read.parts[part.0])
                .into_iter()
                .filter(|d| d.contains("Metre"));
            for d in differences(&spec_read.parts[part.0], &w.read.parts[part.0])
                .into_iter()
                .chain(stated)
            {
                let matched = patterns.iter().find(|pt| {
                    pt["match"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .all(|m| d.contains(m.as_str().unwrap()))
                });
                match matched {
                    Some(pt) => {
                        diffs.push(format!("part {}: {}", part.0, pt["key"].as_str().unwrap()))
                    }
                    None => problems.push(format!(
                        "{case} part {}: unexplained difference: {d}",
                        part.0
                    )),
                }
            }
        }
        let mut counts: std::collections::BTreeMap<String, usize> =
            std::collections::BTreeMap::new();
        for d in diffs {
            *counts.entry(d).or_insert(0) += 1;
        }
        entry.insert("differences".into(), serde_json::to_value(counts).unwrap());
        actual.insert(case, Json::Object(entry));
    }
    let pinned = pins["corpus"]["cases"].as_object().unwrap();
    for (case, got) in &actual {
        if pinned.get(case) != Some(got) {
            problems.push(format!(
                "corpus {case}:\n  pinned {:?}\n  actual {got}",
                pinned.get(case)
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

fn load_pins() -> Json {
    serde_json::from_str(
        &std::fs::read_to_string(common::fixtures().join(if cfg!(feature = "presentation") {
            "references/pmi_write-presentation.json"
        } else {
            "references/pmi_write.json"
        }))
        .unwrap(),
    )
    .unwrap()
}

/// The item's own instance among its provenance: the first of the given entity types.
fn root(doc: &Document, prov: &[u64], types: &[&str]) -> u64 {
    prov.iter()
        .copied()
        .find(|&id| {
            let names: Vec<String> = match doc.get(id).unwrap() {
                haecceity::p21::RawEntity::Simple { name, .. } => vec![name.to_ascii_lowercase()],
                haecceity::p21::RawEntity::Complex { parts, .. } => {
                    parts.iter().map(|p| p.name.to_ascii_lowercase()).collect()
                }
            };
            names
                .iter()
                .any(|n| types.iter().any(|t| haecceity::express::is_a(n, t)))
        })
        .unwrap_or(0)
}

/// Prepare the legacy producer input for a conformant Add golden. The raw Specify
/// fixture remains unchanged: its four duplicated per-face carriers are coalesced
/// before Add, preserving every semantic requirement and presentation association.
fn canonical_thumbwheel_input(f: File) -> File {
    use common::pmi_usage::{is_a, reference};
    use std::collections::BTreeMap;
    let mut carriers: BTreeMap<(u64, u64), Vec<(u64, u64)>> = BTreeMap::new();
    for usage in f
        .doc
        .ids()
        .filter(|id| is_a(&f.doc, *id, "geometric_item_specific_usage"))
    {
        let owner = reference(
            &f.doc,
            usage,
            "item_identified_representation_usage",
            "definition",
        )
        .unwrap();
        if !matches!(f.doc.get(owner), Some(RawEntity::Simple {name,..}) if name.eq_ignore_ascii_case("shape_aspect"))
        {
            continue;
        }
        let rep = reference(
            &f.doc,
            usage,
            "item_identified_representation_usage",
            "used_representation",
        )
        .unwrap();
        let item = reference(
            &f.doc,
            usage,
            "item_identified_representation_usage",
            "identified_item",
        )
        .unwrap();
        carriers
            .entry((rep, item))
            .or_default()
            .push((owner, usage));
    }
    let mut aliases = BTreeMap::new();
    let mut duplicate_faces = 0;
    for group in carriers.values_mut().filter(|group| group.len() > 1) {
        duplicate_faces += 1;
        group.sort_unstable();
        for &(owner, usage) in &group[1..] {
            aliases.insert(owner, group[0].0);
            aliases.insert(usage, group[0].1);
        }
    }
    assert_eq!(duplicate_faces, 4, "producer carrier duplicates changed");
    // OCCT suppresses the independent internal-thread callout if this presentation
    // carrier is merged into Position's carrier. Keep only that graphical context;
    // the exact structural exception is pinned in both golden directories.
    aliases.remove(&691);
    aliases.remove(&692);
    fn redirect(a: &mut Attribute, aliases: &BTreeMap<u64, u64>) {
        match a {
            Attribute::EntityRef(id) => {
                if let Some(canonical) = aliases.get(id) {
                    *id = *canonical;
                }
            }
            Attribute::List(items) => {
                for item in items {
                    redirect(item, aliases);
                }
            }
            Attribute::Typed { value, .. } => redirect(value, aliases),
            _ => {}
        }
    }
    let before = pmi::read(&f.doc, &f.parts).unwrap();
    // The producer writes each thread or knurl note on the part, followed by the aspect that
    // names its faces; nothing in the file links the two. State the link (the note's property
    // definition on its aspect, or on the aspect it is coalesced into): internal thread #689
    // after #691, knurl #722 after #724, external thread #749 after #751.
    let note_owners: BTreeMap<u64, u64> = [(689, 691), (722, 724), (749, 751)]
        .into_iter()
        .map(|(note, owner)| {
            let owner = if owner == 691 {
                660
            } else {
                *aliases.get(&owner).unwrap_or(&owner)
            };
            (note, owner)
        })
        .collect();
    let mut edit = haecceity::p21::Edit::new();
    for id in f.doc.ids() {
        if aliases.contains_key(&id) {
            edit.remove(id);
            continue;
        }
        let original = f.doc.get(id).unwrap();
        let mut record = original.clone();
        if id == 691 {
            let RawEntity::Simple { attributes, .. } = &mut record else {
                panic!("presentation carrier");
            };
            // Ownership is explicit now; do not retain the ordering-only note marker.
            attributes[0] = Attribute::String(String::new());
        }
        if let Some(owner) = note_owners.get(&id) {
            let RawEntity::Simple { attributes, .. } = &mut record else {
                panic!("note property");
            };
            attributes[2] = Attribute::EntityRef(*owner);
        }
        match &mut record {
            RawEntity::Simple { attributes, .. } => {
                for a in attributes {
                    redirect(a, &aliases);
                }
            }
            RawEntity::Complex { parts, .. } => {
                for part in parts {
                    for a in &mut part.attributes {
                        redirect(a, &aliases);
                    }
                }
            }
        }
        if &record != original {
            edit.replace(id, record);
        }
    }
    let result = open_bytes(f.doc.apply(&edit).unwrap().bytes);
    let after = pmi::read(&result.doc, &result.parts).unwrap();
    // As before but for the stated links: those three notes are now on their faces.
    let mut unlinked = after.parts[0].clone();
    let mut linked = 0;
    for (i, note) in unlinked.notes.iter_mut().enumerate() {
        if after.provenance.parts[0].notes[i]
            .iter()
            .any(|id| note_owners.contains_key(id))
        {
            assert!(matches!(note.on, Some(NoteOwner::Feature(_))), "{note:?}");
            note.on = None;
            linked += 1;
        }
    }
    assert_eq!(linked, 3);
    let differences = differences_as_stated(&before.parts[0], &unlinked);
    assert!(differences.is_empty(), "{differences:?}");
    result
}

/// The committed written files: one with every
/// kind of item the writer makes, on a specify-core part; a written thread replaced and removed
/// (U14); an add beside specify-core's notes, stated on their faces (U10); and specify-core's intents written
/// onto their original corpus files. `None` for a case whose input is missing (the corpus).
fn written_cases() -> Vec<(String, Option<Vec<u8>>)> {
    let mut out = Vec::new();
    #[cfg(all(feature = "json-import", feature = "presentation"))]
    out.push((
        "source_placements_cube".into(),
        Some(common::pmi_source::written()),
    ));
    out.push((
        "pmi_gaps".into(),
        Some(
            written(&gap_spool(), &common::pmi_gaps::every_kind())
                .doc
                .bytes()
                .to_vec(),
        ),
    ));
    let mut gram = common::pmi_gaps::every_kind();
    gram.material.as_mut().unwrap().density = Some(Density::new(
        dec("7.85"),
        vec![
            ("gram".into(), dec("1.")),
            ("centimetre".into(), dec("-3.")),
        ],
    ));
    out.push((
        "pmi_gaps_gram".into(),
        Some(written(&gap_spool(), &gram).doc.bytes().to_vec()),
    ));
    // Every kind of item, replacing a specify-core part's PMI.
    out.push(("every_kind".to_string(), Some(every_kind_written(spool()))));

    let f = gap_spool();
    for (name, p) in [
        (
            "datum_targets",
            common::pmi_targets::separate_support(common::pmi_targets::every_kind()),
        ),
        (
            "datum_targets_shared_support",
            common::pmi_targets::every_kind(),
        ),
        ("decimal_default", {
            let mut built = PartPmi::default();
            built.decimal_places = Some(3);
            built
        }),
    ] {
        out.push((name.into(), Some(written(&f, &p).doc.bytes().to_vec())));
    }
    for (name, source) in [
        ("nist_ctc_02_targets", "nist_ctc_02_asme1_ap242-e2"),
        ("nist_ftc_10_targets", "nist_ftc_10_asme1_ap242-e2"),
    ] {
        let f = fixture(&format!("ap242/nist/{source}.stp.gz"));
        let read = pmi::read(&f.doc, &f.parts).unwrap();
        let p =
            common::pmi_targets::with_occt_probes(common::pmi_targets::from_read(&read.parts[0]));
        out.push((name.into(), Some(written(&f, &p).doc.bytes().to_vec())));
    }

    // A thread haecceity wrote, written again (U14, `a_written_thread_is_replaced_and_removed`):
    // the internal thread replaced by the external thread and knurl, and those removed.
    let f = spool();
    let s = thread_sets(&f);
    for (name, first, mode, second) in [
        (
            "thread_replaced",
            &s.internal,
            Mode::Replace,
            &s.external_and_knurl,
        ),
        (
            "thread_removed",
            &s.external_and_knurl,
            Mode::Remove,
            &PartPmi::default(),
        ),
    ] {
        let g = open_bytes(written(&f, first).doc.bytes().to_vec());
        let w = write(&g, &[(PartId(0), second.clone())], mode)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_reads_back(&w, PartId(0), second);
        out.push((name.to_string(), Some(w.doc.bytes().to_vec())));
    }

    // specify-core's notes on faces (U10): its thumbwheel, its external thread, internal
    // thread and knurl notes stated on their faces (`canonical_thumbwheel_input`), with a
    // flatness added beside them.
    let dir = common::fixtures().join("ap242/specify");
    let f = canonical_thumbwheel_input(open(&dir.join("thumbwheel_thread_knurl.step.gz")));
    let free = free_faces(&f, 0, 1);
    let flat = {
        let mut built = PartPmi::default();
        built.features = vec![faces(&[free[0]])];
        built.tolerances = vec![tolerance(
            ToleranceKind::Flatness,
            ToleranceTarget::Feature(FeatureId(0)),
            "0.05",
        )];
        built
    };
    let w = write(&f, &[(PartId(0), flat)], Mode::Add).unwrap_or_else(|e| panic!("{e}"));
    let anchored = w.read.parts[0]
        .notes
        .iter()
        .filter(|n| n.on.is_some())
        .count();
    assert_eq!(anchored, 3, "{:#?}", w.read.parts[0].notes);
    out.push((
        "thumbwheel_notes_add".to_string(),
        Some(w.doc.bytes().to_vec()),
    ));

    // One part of an assembly written alone (`one_part_of_an_assembly_is_written_alone`).
    let (f, p) = editor_pin();
    let (edit, _) = pmi::write(
        &f.doc,
        &f.parts,
        &[(PartId(1), p)],
        Mode::Replace,
        PresentationPolicy::RemovePresentation,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    out.push((
        "editor_assembly_pin_alone".to_string(),
        Some(f.doc.apply(&edit).unwrap().bytes),
    ));

    // specify-core's intents onto the original files.
    for case in [
        "assembly_plate_pin",
        "spool_fits",
        "string_post_tapped",
        "thumbwheel_thread_knurl",
    ] {
        let meta: Json = serde_json::from_str(
            &std::fs::read_to_string(dir.join(format!("{case}.meta.json"))).unwrap(),
        )
        .unwrap();
        let Some(path) = original(meta["input"].as_str().unwrap()) else {
            out.push((format!("{case}_intent"), None));
            continue;
        };
        let intents: Json = serde_json::from_str(
            &std::fs::read_to_string(dir.join(format!("{case}.intent.json"))).unwrap(),
        )
        .unwrap();
        let intents: Vec<Json> = match intents {
            Json::Array(a) => a,
            one => vec![one],
        };
        let f = open(&path);
        let pmi_: Vec<(PartId, PartPmi)> = intents
            .iter()
            .map(|i| {
                (
                    PartId(i["binding"]["part"].as_u64().unwrap() as usize),
                    intent_pmi(i).0,
                )
            })
            .collect();
        let (edit, _) = pmi::write(
            &f.doc,
            &f.parts,
            &pmi_,
            Mode::Add,
            PresentationPolicy::RemovePresentation,
        )
        .unwrap_or_else(|e| panic!("{case}: {e}"));
        out.push((
            format!("{case}_intent"),
            Some(f.doc.apply(&edit).unwrap().bytes),
        ));
    }
    out
}

/// The every_kind case: every kind of item, replacing a specify-core part's PMI.
fn every_kind_written(f: File) -> Vec<u8> {
    let mut p = four_datums();
    p.features.extend([
        faces(&[4]),
        faces(&[5]),
        faces(&[6]),
        faces(&[7]),
        faces(&[8]),
        faces(&[9, 10]),
    ]);
    p.dimensions = vec![
        size(4, "20.", DimTolerance::Deviations(bounds("0.1", "-0.05"))),
        size(
            5,
            "70.",
            DimTolerance::Fit {
                class: fit("g6"),
                limits: None,
            },
        ),
        size(
            6,
            "20.",
            DimTolerance::Fit {
                class: fit("H7"),
                limits: Some(bounds("20.021", "20.000")),
            },
        ),
        size(7, "12.", DimTolerance::Limits(bounds("12.1", "11.9"))),
        {
            let mut built = Dimension::new(
                DimensionKind::Location {
                    from: FeatureId(0),
                    to: FeatureId(8),
                    kind: LocationKind::LinearDistance,
                    path: None,
                    directed: false,
                    angle: None,
                },
                DimTolerance::Basic,
            );
            built.nominal = Some(mm("30."));
            built
        },
    ];
    let zone = |form: ZoneForm| Zone::new(form);
    let mut pos = tolerance(
        ToleranceKind::Position,
        ToleranceTarget::Dimension(DimensionId(0)),
        "0.2",
    );
    pos.datums = Some(system(&[0, 1, 2]));
    pos.modifiers = vec![ToleranceModifier::MaximumMaterialRequirement];
    pos.zone = Some(zone(ZoneForm::CylindricalOrCircular));
    let mut perp = tolerance(
        ToleranceKind::Perpendicularity,
        ToleranceTarget::Feature(FeatureId(1)),
        "0.05",
    );
    perp.datums = Some(system(&[0]));
    let mut par = tolerance(
        ToleranceKind::Parallelism,
        ToleranceTarget::Feature(FeatureId(3)),
        "0.04",
    );
    par.datums = Some(system(&[3, 1, 2]));
    let mut run = tolerance(
        ToleranceKind::CircularRunout,
        ToleranceTarget::Feature(FeatureId(5)),
        "0.02",
    );
    run.datums = Some(system(&[0, 1]));
    let mut total = tolerance(
        ToleranceKind::TotalRunout,
        ToleranceTarget::Feature(FeatureId(6)),
        "0.03",
    );
    total.datums = Some(system(&[0]));
    let mut prof = tolerance(
        ToleranceKind::SurfaceProfile,
        ToleranceTarget::Feature(FeatureId(9)),
        "0.1",
    );
    prof.datums = Some(system(&[0, 1]));
    p.tolerances = vec![
        tolerance(
            ToleranceKind::Flatness,
            ToleranceTarget::Feature(FeatureId(0)),
            "0.02",
        ),
        pos,
        perp,
        par,
        run,
        total,
        prof,
    ];
    p.general = vec![GeneralTolerance::Class {
        text: "ISO 2768-mK".into(),
        standard: pmi::standards::Iso2768::recognise("ISO 2768-mK"),
    }];
    p.material = Some(Material::new("Aluminium 6082-T6".into()));
    p.attributes = vec![{
        let mut built = AttributeSet::default();
        built.name = "inspection".into();
        built.on = Some(NoteOwner::Feature(FeatureId(4)));
        built.items = vec![("gauge".into(), AttributeValue::Text("plug".into()))];
        built
    }];
    p.attributes.extend(part_notes());
    p.surface_textures = textures(Some(FeatureId(9)));
    let (edit, _) = pmi::write(
        &f.doc,
        &f.parts,
        &[(PartId(0), p)],
        Mode::Replace,
        PresentationPolicy::RemovePresentation,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    f.doc.apply(&edit).unwrap().bytes
}

fn write_dir() -> PathBuf {
    common::fixtures().join(if cfg!(feature = "presentation") {
        "ap242/write-presentation"
    } else {
        "ap242/write"
    })
}

/// Development aid: writes the written cases to `tests/fixtures/ap242/write/`
/// (`cargo test --release --test pmi_write export_written_files -- --ignored`).
#[test]
#[ignore]
fn export_written_files() {
    std::fs::create_dir_all(write_dir()).unwrap();
    for (name, bytes) in written_cases() {
        let bytes = bytes.unwrap_or_else(|| panic!("{name}: input missing"));
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
        std::io::Write::write_all(&mut gz, &bytes).unwrap();
        std::fs::write(
            write_dir().join(format!("{name}.step.gz")),
            gz.finish().unwrap(),
        )
        .unwrap();
    }
}

/// Each written case, written twice on one machine, is the same bytes: the writer is
/// deterministic, whatever tolerance the committed files are compared with.
#[test]
fn written_twice_is_the_same_bytes() {
    let (first, second) = (written_cases(), written_cases());
    for ((name, a), (_, b)) in first.into_iter().zip(second) {
        assert!(a == b, "{name}: two writes differ");
    }
}

/// The committed written files are what the writer writes now; re-export them when this fails.
#[test]
fn written_files_are_the_writers_current_output() {
    for (name, bytes) in written_cases() {
        let Some(bytes) = bytes else { continue };
        let committed = file_bytes(&write_dir().join(format!("{name}.step.gz")));
        // Equivalent as data, reals to a part in 1e9: a last bit another platform's arithmetic
        // leaves is not a change (Paul, #406); `written_twice_is_the_same_bytes` pins that
        // the writer itself is deterministic.
        if let Err(at) = common::step_equivalent::step_equivalent(&committed, &bytes, 1e-9) {
            panic!("{name}: the writer's output changed ({at}); run export_written_files");
        }
        let doc = Document::parse(bytes).unwrap();
        common::pmi_conformance::assert_conforms(&doc);
        assert_composite_components(&doc);
    }
}

/// One part of an assembly written alone (`write/editor_assembly_pin_alone`, from
/// `one_part_of_an_assembly_is_written_alone`) reads back with the pin's thread, material and
/// general tolerance and one general-notes block on the pin; the plate has neither.
#[cfg(feature = "presentation")]
#[test]
fn a_part_written_alone_reads_back_its_notes() {
    let f = open(&write_dir().join("editor_assembly_pin_alone.step.gz"));
    let reading = pmi::read(&f.doc, &f.parts).unwrap();
    assert_eq!(reading.parts[1].threads.len(), 1);
    assert!(reading.parts[0].material.is_none());
    assert!(reading.parts[0].general.is_empty());
    assert_eq!(reading.parts[1].material.as_ref().unwrap().id, "Steel C45");
    assert!(
        matches!(&reading.parts[1].general[..], [GeneralTolerance::Class{text,..}] if text=="ISO 2768-f")
    );
    let blocks:Vec<_>=f.doc.ids().filter(|&id| matches!(f.doc.get(id),Some(RawEntity::Simple{name,..}) if name.eq_ignore_ascii_case("draughting_callout")) && test_attribute(&f.doc,id,"representation_item","name")==Some(&Attribute::String("General notes".into()))).collect();
    assert_eq!(blocks.len(), 1);
    assert_eq!(refs_of(&f.doc, blocks[0]).len(), 2);
    use haecceity::presentation::notes::{Row, Source, notes_block};
    let expected = notes_block(&[
        Row::new(Source::General(0), "GENERAL TOLERANCES ISO 2768-f"),
        Row::new(Source::Material, "MATERIAL: Steel C45"),
    ]);
    assert_general_notes_names(&f.doc, blocks[0], &expected);
}

/// An area target that shares its face owns the face's usage (§6.6.2 Figure 44), but nothing
/// else is written on the target: a flatness on that face and the placed targets lying on it
/// (§6.6.3) relate to a plain shape aspect of the face, composed of the target, and read back.
#[test]
fn features_on_an_area_targets_face_are_not_the_target() {
    use common::pmi_usage::{is_a, reference};
    let mut p = common::pmi_targets::separate_support(common::pmi_targets::every_kind());
    p.tolerances.push(tolerance(
        ToleranceKind::Flatness,
        ToleranceTarget::Feature(FeatureId(1)),
        "0.02",
    ));
    let w = written(&gap_spool(), &p);
    let area = w
        .doc
        .ids()
        .find(|&id| {
            is_a(&w.doc, id, "datum_target")
                && test_attribute(&w.doc, id, "shape_aspect", "description")
                    == Some(&Attribute::String("area".into()))
        })
        .unwrap();
    let plain = |id: u64| matches!(w.doc.get(id), Some(RawEntity::Simple { name, .. }) if name.eq_ignore_ascii_case("shape_aspect"));
    let flatness = w
        .doc
        .ids()
        .find(|&id| is_a(&w.doc, id, "flatness_tolerance"))
        .unwrap();
    let face = reference(
        &w.doc,
        flatness,
        "geometric_tolerance",
        "toleranced_shape_aspect",
    )
    .unwrap();
    assert!(plain(face), "flatness on #{face}");
    let supports: Vec<_> = w
        .doc
        .ids()
        .filter(|&id| is_a(&w.doc, id, "feature_for_datum_target_relationship"))
        .map(|id| {
            reference(
                &w.doc,
                id,
                "shape_aspect_relationship",
                "relating_shape_aspect",
            )
            .unwrap()
        })
        .collect();
    assert_eq!(supports.len(), 5);
    assert!(supports.iter().all(|&s| s == face), "{supports:?} {face}");
    assert!(w.doc.referrers(face).iter().any(|&r| {
        is_a(&w.doc, r, "shape_aspect_relationship")
            && reference(
                &w.doc,
                r,
                "shape_aspect_relationship",
                "related_shape_aspect",
            ) == Some(area)
    }));
}

/// PMI practice §8.3: Add to NIST's CTC-05, presented only by polylines (22 curve
/// occurrences), writes its new callouts as polylines too, never tessellated, and each new
/// callout reads back linked to the item it presents.
#[cfg(feature = "presentation")]
#[test]
fn add_to_a_polyline_file_writes_polyline_callouts() {
    use common::pmi_usage::is_a;
    let f = fixture("ap242/nist/nist_ctc_05_asme1_ap242.stp.gz");
    let count = |doc: &Document, ty: &str| doc.ids().filter(|&id| is_a(doc, id, ty)).count();
    assert_eq!(count(&f.doc, "annotation_curve_occurrence"), 22);
    assert_eq!(count(&f.doc, "tessellated_annotation_occurrence"), 0);
    let free = free_faces(&f, 0, 1);
    let mut p = PartPmi::default();
    p.features = vec![faces(&[free[0]])];
    p.datums = vec![datum("Z", 0)];
    p.tolerances = vec![tolerance(
        ToleranceKind::Flatness,
        ToleranceTarget::Feature(FeatureId(0)),
        "0.05",
    )];
    let w = write(&f, &[(PartId(0), p)], Mode::Add).unwrap();
    assert_eq!(count(&w.doc, "tessellated_annotation_occurrence"), 0);
    let new: Vec<_> = w.read.callouts.iter().filter(|c| c.id > w.max).collect();
    assert_eq!(new.len(), 2, "the datum symbol and the flatness frame");
    assert_eq!(count(&w.doc, "annotation_curve_occurrence"), 22 + 2);
    for c in new {
        assert!(
            c.links.len() == 1 && !c.links[0].targets.is_empty(),
            "{}: {:?}",
            c.name,
            c.links
        );
    }
    common::pmi_conformance::assert_conforms(&w.doc);
}

/// #395: every datum target gets one symbol, a callout named for its label whose set is
/// Table 18's 'datum target', linked (§7.3) to that target alone: all seven shapes in
/// `datum_targets`, CTC-02's nine (A1–A3, B1–B4, C1, K1). As in NIST's CTC-02, a datum
/// established only by targets gets no separate datum symbol: §7.3 links presentation to
/// datum features and targets, never to a datum.
#[cfg(feature = "presentation")]
#[test]
fn every_datum_target_reads_back_with_its_own_symbol() {
    for (name, labels) in [
        (
            "datum_targets",
            vec!["A1", "A2", "A3", "A4", "A5", "A6", "A7"],
        ),
        (
            "nist_ctc_02_targets",
            vec!["A1", "A2", "A3", "B1", "B2", "B3", "B4", "C1", "K1"],
        ),
    ] {
        let f = open(&write_dir().join(format!("{name}.step.gz")));
        let reading = pmi::read(&f.doc, &f.parts).unwrap();
        let p = &reading.parts[0];
        let mut found = Vec::new();
        for (i, t) in p.datum_targets.iter().enumerate() {
            let d = p
                .datums
                .iter()
                .find(|d| d.targets().contains(&DatumTargetId(i)))
                .unwrap();
            let label = format!("{}{}", d.label().as_str(), t.number());
            let symbols: Vec<_> = reading
                .callouts
                .iter()
                .filter(|c| {
                    c.links.iter().any(|l| {
                        l.targets
                            .iter()
                            .any(|t| t.item == PresentedItem::DatumTarget(DatumTargetId(i)))
                    })
                })
                .collect();
            assert_eq!(symbols.len(), 1, "{name} {label} {symbols:#?}");
            let c = symbols[0];
            assert_eq!(c.name, format!("Datum target {label}"), "{name}");
            assert_eq!(c.links.len(), 1, "{name} {label}");
            // An explicit (area or curve) target's aspect is also its feature's.
            assert!(
                c.links[0]
                    .targets
                    .iter()
                    .all(|x| x.item == PresentedItem::DatumTarget(DatumTargetId(i))
                        || matches!(t.shape(), TargetShape::Area(f) | TargetShape::Curve(f)
                        if x.item == PresentedItem::Feature(*f))),
                "{name} {label}: {:?}",
                c.links[0].targets
            );
            // §6.6.1 / §6.6.2: each target has a property_definition; an area target's
            // face is identified by a usage whose definition is the target itself.
            let entity = c.links[0].definition;
            let users = |ty: &str, declared: &str, attribute: &str| {
                f.doc
                    .referrers(entity)
                    .iter()
                    .filter(|&&r| {
                        common::pmi_usage::is_a(&f.doc, r, ty)
                            && common::pmi_usage::reference(&f.doc, r, declared, attribute)
                                == Some(entity)
                    })
                    .count()
            };
            assert_eq!(
                users("property_definition", "property_definition", "definition"),
                1,
                "{name} {label}"
            );
            if matches!(t.shape(), TargetShape::Area(_)) {
                assert_eq!(
                    users(
                        "geometric_item_specific_usage",
                        "item_identified_representation_usage",
                        "definition"
                    ),
                    1,
                    "{name} {label}"
                );
            }
            // Each occurrence's set is Table 18's 'datum target'; its strokes, per occurrence.
            let reals = |a: &Attribute| match a {
                Attribute::List(v) => v
                    .iter()
                    .map(|x| match x {
                        Attribute::Real(r) => *r,
                        Attribute::Integer(i) => *i as f64,
                        _ => panic!("coordinate"),
                    })
                    .collect::<Vec<_>>(),
                _ => panic!("list"),
            };
            let occurrences: Vec<Vec<Vec<[f64; 3]>>> = refs_of(&f.doc, c.id)
                .into_iter()
                // A placeholder (#416) draws nothing.
                .filter(|&o| {
                    !matches!(f.doc.get(o), Some(RawEntity::Simple { name, .. })
                        if name.eq_ignore_ascii_case("annotation_placeholder_occurrence"))
                })
                .map(|o| {
                    let set = *refs_of(&f.doc, o).last().unwrap();
                    assert_eq!(
                        test_attribute(&f.doc, set, "representation_item", "name"),
                        Some(&Attribute::String("datum target".into())),
                        "{name} {label}"
                    );
                    let curves = refs_of(&f.doc, set)[0];
                    let list = refs_of(&f.doc, curves)[0];
                    let Some(Attribute::List(coords)) =
                        test_attribute(&f.doc, list, "coordinates_list", "position_coords")
                    else {
                        panic!("coordinates")
                    };
                    let coords: Vec<[f64; 3]> = coords
                        .iter()
                        .map(|p| reals(p).try_into().unwrap())
                        .collect();
                    let Some(Attribute::List(strips)) =
                        test_attribute(&f.doc, curves, "tessellated_curve_set", "line_strips")
                    else {
                        panic!("strips")
                    };
                    strips
                        .iter()
                        .map(|s| reals(s).iter().map(|&i| coords[i as usize - 1]).collect())
                        .collect()
                })
                .collect();
            // A placed target's leader starts at the target. On its surface: a point's cross
            // there (CTC-02's targets on isolated points too); a circle's ring of its diameter
            // with section lines; a rectangle's closed outline with section lines; a circular
            // curve's ring alone. Other targets draw nothing on the surface.
            if let Some(placement) = t.placement() {
                let at = placement.origin.each_ref().map(|l| l.value.to_f64());
                let near = |p: [f64; 3]| (0..3).all(|k| (p[k] - at[k]).abs() < 1e-5);
                let distance =
                    |p: [f64; 3]| (0..3).map(|k| (p[k] - at[k]).powi(2)).sum::<f64>().sqrt();
                assert!(
                    near(occurrences[0].last().unwrap()[0]),
                    "{name} {label}: leader tip"
                );
                let surface = occurrences.get(1).cloned().unwrap_or_default();
                let ring = |d: &Length| {
                    surface.iter().any(|l| {
                        l.len() > 4
                            && l.iter()
                                .all(|&p| (distance(p) - d.value.to_f64() / 2.).abs() < 1e-4)
                    })
                };
                let closed = |l: &Vec<[f64; 3]>| l.len() > 4 && l.first() == l.last();
                let hatched = surface.iter().filter(|l| l.len() == 2).count() >= 3;
                match t.shape() {
                    TargetShape::Point => assert!(
                        surface.len() == 2
                            && surface.iter().all(|l| l.len() == 2
                                && near([0, 1, 2].map(|k| (l[0][k] + l[1][k]) / 2.))),
                        "{name} {label}: cross {surface:?}"
                    ),
                    TargetShape::Circle { diameter } => {
                        assert!(ring(diameter) && hatched, "{name} {label}")
                    }
                    TargetShape::CircularCurve { diameter } => {
                        assert!(ring(diameter) && surface.len() == 1, "{name} {label}")
                    }
                    TargetShape::Rectangle { .. } => assert!(
                        surface.iter().filter(|l| closed(l)).count() == 1 && hatched,
                        "{name} {label}"
                    ),
                    _ => assert!(surface.is_empty(), "{name} {label}"),
                }
            }
            found.push(label);
        }
        found.sort();
        assert_eq!(found, labels, "{name}");
        assert!(
            !reading.callouts.iter().any(|c| c.links.iter().any(|l| l
                .targets
                .iter()
                .any(|t| matches!(t.item, PresentedItem::Datum(d)
                    if p.datums[d.0].feature().is_none())))),
            "{name}: a symbol for a datum established only by targets"
        );
    }
}

/// These six AP203 files (the corpus's copies of NIST's) have only the two closed upgrade
/// defects. Adding a datum must upgrade them and read it back; an empty add must preserve even
/// their defective bytes.
#[test]
fn nist_ap203_upgrade_repairs() {
    let Some(root) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let mut failures = Vec::new();
    use haecceity::pmi::write::UpgradeRepairKind::*;
    for (name, repair, ids) in [
        (
            "nist_ctc_01_asme1_rd.stp",
            R1ApprovalAssignment,
            vec![14, 15],
        ),
        (
            "nist_ctc_02_asme1_rc.stp",
            R2ConversionUnitDimensions,
            vec![20750],
        ),
        (
            "nist_ctc_03_asme1_rc.stp",
            R1ApprovalAssignment,
            vec![14, 15],
        ),
        (
            "nist_ctc_05_asme1_rd.stp",
            R2ConversionUnitDimensions,
            vec![6596, 6599, 6625, 6634, 6651, 6660, 6669],
        ),
        (
            "nist_ftc_06_asme1_rd.stp",
            R1ApprovalAssignment,
            vec![14, 15],
        ),
        (
            "nist_ftc_09_asme1_rd.stp",
            R2ConversionUnitDimensions,
            vec![5778, 5781, 5805, 5814, 5827, 5836],
        ),
    ] {
        let f = open(&root.join("nist").join(name));
        let empty = write(&f, &[(PartId(0), PartPmi::default())], Mode::Add).unwrap();
        assert_eq!(empty.doc.bytes(), f.doc.bytes(), "{name}: empty add");
        assert!(empty.report.repairs.is_empty());
        let p = {
            let mut built = PartPmi::default();
            built.features = vec![faces(&[0])];
            built.datums = vec![datum("Z", 0)];
            built
        };
        let refusal = write(&f, &[(PartId(0), p.clone())], Mode::Add)
            .err()
            .expect("Add must not repair original entities");
        assert!(
            matches!(&refusal, WriteError::AddPreservation { ids: changed, .. } if *changed == ids)
        );
        if name == "nist_ctc_01_asme1_rd.stp" {
            assert_eq!(
                refusal.to_string(),
                "Add would change original entities [14, 15]; R1 approval assignment on entities [14, 15]. Replace performs these repairs. When the part has no PMI, Replace keeps everything already in the part; on a part with existing PMI, Replace re-authors that PMI."
            );
        }
        let w = match write(&f, &[(PartId(0), p.clone())], Mode::Replace) {
            Ok(w) => w,
            Err(e) => {
                failures.push(format!("{name}: {e}"));
                continue;
            }
        };
        assert_eq!(w.doc.file_schema().unwrap(), [express::TARGET_SCHEMA]);
        assert_reads_back(&w, PartId(0), &p);
        assert_eq!(
            w.report
                .repairs
                .iter()
                .map(|r| (r.id, r.repair))
                .collect::<Vec<_>>(),
            ids.into_iter().map(|id| (id, repair)).collect::<Vec<_>>(),
            "{name}"
        );
        assert_repair_bytes(&f.doc, &w.doc, &w.report);
        assert!(express::TARGET.validate_document(&w.doc).is_empty());
        assert!(new_violations(&f.doc, &w.doc).is_empty());
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn ap214_with_records(records: &str) -> File {
    let f = fixture("ap242/assembly/assembly.step");
    let mut bytes = f.doc.bytes().to_vec();
    let end = bytes.windows(7).rposition(|w| w == b"ENDSEC;").unwrap();
    bytes.splice(end..end, records.bytes());
    open_bytes(bytes)
}

fn upgrade_datum() -> PartPmi {
    {
        let mut built = PartPmi::default();
        built.features = vec![faces(&[0])];
        built.datums = vec![datum("Z", 0)];
        built
    }
}

#[test]
fn upgrade_refuses_approval_items_outside_both_selects() {
    // Edition 4's approval_item takes any representation_item, so the item is an entity in
    // neither select and with no supertype in either.
    let f = ap214_with_records(
        "#900000000=APPROVAL_STATUS('approved');\n\
         #900000001=APPROVAL(#900000000,'');\n\
         #900000002=DIMENSIONAL_EXPONENTS(0.,0.,0.,0.,0.,0.,0.);\n\
         #900000003=CC_DESIGN_APPROVAL(#900000001,(#900000002));\n",
    );
    assert_eq!(
        write(&f, &[(PartId(0), PartPmi::default())], Mode::Add)
            .unwrap()
            .doc
            .bytes(),
        f.doc.bytes()
    );
    match write(&f, &[(PartId(0), upgrade_datum())], Mode::Add) {
        Err(WriteError::Edition { violations, .. }) => {
            assert!(
                violations.iter().any(|v| v.id == 900000003
                    && v.attribute.as_deref() == Some("cc_design_approval.items"))
            );
        }
        other => panic!("not refused: {:?}", other.err()),
    }
}

#[test]
fn conversion_dimensions_reuse_and_follow_conversion_and_derived_units() {
    let f = ap214_with_records(
        "#900000000=DIMENSIONAL_EXPONENTS(1.,0.,0.,0.,0.,0.,0.);\n\
         #900000001=(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.));\n\
         #900000002=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(25.4),#900000001);\n\
         #900000003=(CONVERSION_BASED_UNIT('INCH',#900000002) LENGTH_UNIT() NAMED_UNIT(*));\n\
         #900000004=(NAMED_UNIT(*) PLANE_ANGLE_UNIT() SI_UNIT($,.RADIAN.));\n\
         #900000005=PLANE_ANGLE_MEASURE_WITH_UNIT(PLANE_ANGLE_MEASURE(0.0174532925199433),#900000004);\n\
         #900000006=(CONVERSION_BASED_UNIT('DEGREE',#900000005) NAMED_UNIT(*) PLANE_ANGLE_UNIT());\n\
         #900000007=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(12.),#900000003);\n\
         #900000008=(CONVERSION_BASED_UNIT('FOOT',#900000007) LENGTH_UNIT() NAMED_UNIT(*));\n\
         #900000009=DERIVED_UNIT_ELEMENT(#900000001,2.);\n\
         #900000010=DERIVED_UNIT_ELEMENT(#900000001,-1.);\n\
         #900000011=DERIVED_UNIT((#900000009,#900000010));\n\
         #900000012=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.),#900000011);\n\
         #900000013=(CONVERSION_BASED_UNIT('DERIVED LENGTH',#900000012) LENGTH_UNIT() NAMED_UNIT(*));\n\
         #900000014=(CONVERSION_BASED_UNIT('SECOND ANGLE UNIT',#900000005) NAMED_UNIT(*) PLANE_ANGLE_UNIT());\n\
         #900000015=(CONVERSION_BASED_UNIT('EXPLICIT INCH',#900000002) LENGTH_UNIT() NAMED_UNIT(#900000000));\n",
    );
    let empty = write(&f, &[(PartId(0), PartPmi::default())], Mode::Add).unwrap();
    assert!(empty.report.repairs.is_empty());
    assert_eq!(empty.doc.bytes(), f.doc.bytes());
    let mut p = upgrade_datum();
    // The repair must also share exponents the PMI emitter just added, using its provisional id.
    p.attributes.push({
        let mut built = AttributeSet::default();
        built.name = "inspection angle".into();
        built.items = vec![(
            "angle".into(),
            AttributeValue::Measure(Value::angle(dec("30."), AngleUnit::Degree)),
        )];
        built
    });
    assert!(matches!(
        write(&f, &[(PartId(0), p.clone())], Mode::Add),
        Err(WriteError::AddPreservation { ids, .. })
            if ids == vec![900000003, 900000006, 900000008, 900000013, 900000014]
    ));
    let w = write(&f, &[(PartId(0), p.clone())], Mode::Replace).unwrap();
    assert_reads_back(&w, PartId(0), &p);
    assert_eq!(
        w.added()
            .iter()
            .filter(|&&id| w.names(id) == ["dimensional_exponents"])
            .count(),
        1
    );
    assert_eq!(
        w.report
            .repairs
            .iter()
            .map(|r| (r.id, r.repair))
            .collect::<Vec<_>>(),
        [900000003, 900000006, 900000008, 900000013, 900000014].map(|id| (
            id,
            haecceity::pmi::write::UpgradeRepairKind::R2ConversionUnitDimensions
        ))
    );
    for (id, dimensions) in [
        (900000003, [1., 0., 0., 0., 0., 0., 0.]),
        (900000006, [0.; 7]),
        (900000014, [0.; 7]),
        (900000008, [1., 0., 0., 0., 0., 0., 0.]),
        (900000013, [1., 0., 0., 0., 0., 0., 0.]),
    ] {
        let RawEntity::Complex { parts, .. } = w.doc.get(id).unwrap() else {
            panic!()
        };
        let named = parts.iter().find(|p| p.name == "NAMED_UNIT").unwrap();
        let Attribute::EntityRef(dim_id) = named.attributes[0] else {
            panic!()
        };
        if id != 900000006 && id != 900000014 {
            assert_eq!(dim_id, 900000000, "reuse length dimensions");
        }
        let RawEntity::Simple {
            name, attributes, ..
        } = w.doc.get(dim_id).unwrap()
        else {
            panic!()
        };
        assert_eq!(name, "DIMENSIONAL_EXPONENTS");
        assert_eq!(attributes, &dimensions.map(Attribute::Real));
        let RawEntity::Complex {
            parts: original, ..
        } = f.doc.get(id).unwrap()
        else {
            panic!()
        };
        assert_eq!(
            parts
                .iter()
                .filter(|p| p.name != "NAMED_UNIT")
                .collect::<Vec<_>>(),
            original
                .iter()
                .filter(|p| p.name != "NAMED_UNIT")
                .collect::<Vec<_>>()
        );
        assert!(parts.windows(2).all(|p| p[0].name < p[1].name));
    }
    assert_repair_bytes(&f.doc, &w.doc, &w.report);
}

#[test]
fn conversion_dimensions_that_cannot_be_determined_are_refused() {
    for unit in ["#900000000", "#900000002"] {
        let f = ap214_with_records(&format!(
            "#900000000=DIRECTION('',(1.,0.,0.));\n\
             #900000001=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.),{unit});\n\
             #900000002=(CONVERSION_BASED_UNIT('UNKNOWN',#900000001) LENGTH_UNIT() NAMED_UNIT(*));\n"
        ));
        let error = write(&f, &[(PartId(0), upgrade_datum())], Mode::Add)
            .err()
            .unwrap();
        assert!(matches!(error, WriteError::Edition { .. }));
        assert!(error.to_string().contains("#900000002"));
        assert!(error.to_string().contains("cannot determine"));
    }
}

/// Check the report's exact records and all intervening original bytes (including comments
/// and whitespace); only FILE_SCHEMA, the RP description, repaired records and additions may differ.
fn assert_repair_bytes(before: &Document, after: &Document, report: &WriteReport) {
    let repaired: BTreeSet<u64> = report.repairs.iter().map(|r| r.id).collect();
    for id in before.ids() {
        if !repaired.contains(&id) {
            assert_eq!(
                before.bytes()[before.span(id).unwrap()],
                after.bytes()[after.span(id).unwrap()],
                "untouched #{id}"
            );
        }
    }
    for r in &report.repairs {
        assert_eq!(
            r.original_record.as_bytes(),
            &before.bytes()[before.span(r.id).unwrap()]
        );
        assert_eq!(
            r.new_record.as_bytes(),
            &after.bytes()[after.span(r.id).unwrap()]
        );
        assert!(r.to_string().contains(&format!("#{}", r.id)));
    }
    // Reconstruct the output directly from original bytes plus the reported replacements,
    // the schema replacement and exactly the added records. This also verifies non-record bytes.
    let header_span = |doc: &Document, keyword: &[u8]| {
        let start = doc
            .bytes()
            .windows(keyword.len())
            .position(|w| w == keyword)
            .unwrap();
        let end = start
            + doc.bytes()[start..]
                .iter()
                .position(|&b| b == b';')
                .unwrap()
            + 1;
        start..end
    };
    let mut replacements: Vec<_> = report
        .repairs
        .iter()
        .map(|r| (before.span(r.id).unwrap(), r.new_record.as_bytes().to_vec()))
        .collect();
    for keyword in [b"FILE_SCHEMA".as_slice(), b"FILE_DESCRIPTION".as_slice()] {
        replacements.push((
            header_span(before, keyword),
            after.bytes()[header_span(after, keyword)].to_vec(),
        ));
    }
    replacements.sort_by_key(|(span, _)| span.start);
    let mut expected = before.bytes().to_vec();
    for (span, text) in replacements.into_iter().rev() {
        expected.splice(span, text);
    }
    let new_ids: Vec<_> = after.ids().filter(|&id| id > before.max_id()).collect();
    assert_eq!(report.added, new_ids.len());
    let insertion = expected.windows(7).rposition(|w| w == b"ENDSEC;").unwrap();
    let first = after.span(*new_ids.first().unwrap()).unwrap().start;
    let end = after
        .bytes()
        .windows(7)
        .rposition(|w| w == b"ENDSEC;")
        .unwrap();
    expected.splice(
        insertion..insertion,
        after.bytes()[first..end].iter().copied(),
    );
    assert_eq!(expected, after.bytes(), "all untouched bytes");
}

#[test]
fn gaps_write_standard_entities_and_migrate_notes() {
    let f = gap_spool();
    let p = common::pmi_gaps::every_kind();
    let w = written(&f, &p);
    assert_verified(&f, &w, &p);
    assert_eq!(w.report.note_migrations.len(), 7);
    assert!(w.report.note_migrations[5].2.starts_with("surface texture"));
    assert!(w.report.note_migrations[6].2.starts_with("semantic text"));
    assert!(!String::from_utf8_lossy(w.doc.bytes()).contains("manufacturing requirement"));
    let types: BTreeSet<_> = w.added().into_iter().flat_map(|id| w.names(id)).collect();
    for name in [
        "geometric_tolerance_relationship",
        "default_tolerance_table",
        "default_tolerance_table_cell",
        "derived_unit",
        "derived_unit_element",
        "surface_texture_representation",
        "general_property_association",
        "projected_zone_definition",
    ] {
        assert!(types.contains(name), "{name}");
    }
    let made: BTreeSet<_> = w.added().into_iter().collect();
    assert!(
        express::TARGET
            .validate_document(&w.doc)
            .iter()
            .all(|v| !made.contains(&v.id))
    );
    assert!(
        haecceity::express_rules::check_all(&w.doc)
            .iter()
            .all(|v| !made.contains(&v.id))
    );
}

#[test]
fn five_numbered_part_notes_keep_order_on_replace_and_resume() {
    let all = pmi::write::standard_form(&common::pmi_gaps::every_kind());
    let notes: Vec<_> = all
        .attributes
        .into_iter()
        .filter(|a| a.on.is_none())
        .collect();
    let text = |p: &PartPmi| {
        p.attributes
            .iter()
            .filter(|a| a.name == "semantic text" && a.on.is_none())
            .flat_map(|a| &a.items)
            .map(|(_, v)| v.clone())
            .collect::<Vec<_>>()
    };
    let p = {
        let mut built = PartPmi::default();
        built.attributes = notes[..3].to_vec();
        built
    };
    let first = written(&spool(), &p);
    let f = open_bytes(first.doc.bytes().to_vec());
    let rest = {
        let mut built = PartPmi::default();
        built.attributes = notes[3..].to_vec();
        built
    };
    let resumed = write(&f, &[(PartId(0), rest.clone())], Mode::Add).unwrap();
    assert_verified_as(&f, &resumed, &rest, Mode::Add);
    let expected = {
        let mut built = PartPmi::default();
        built.attributes = notes;
        built
    };
    assert_eq!(text(&resumed.read.parts[0]), text(&expected));
    let replaced = written(
        &open_bytes(resumed.doc.bytes().to_vec()),
        &resumed.read.parts[0],
    );
    assert_eq!(text(&replaced.read.parts[0]), text(&expected));
    let note_owners: Vec<_> = replaced
        .added()
        .into_iter()
        .filter(|&id| {
            replaced
                .text(id)
                .contains("PROPERTY_DEFINITION('semantic text'")
        })
        .collect();
    assert_eq!(note_owners.len(), 5);
}

#[test]
fn specify_requirements_replace_as_standard_requirements() {
    let mut files: Vec<(&str, File)> = [
        "assembly_plate_pin",
        "bolt_thread_knurl",
        "bracket_positions",
        "spool_fits",
        "string_post_tapped",
        "thumbwheel_thread_knurl",
        "nist_ctc_01_merge",
    ]
    .into_iter()
    .map(|name| (name, fixture(&format!("ap242/specify/{name}.step.gz"))))
    .collect();
    // The bolt with its notes stated on their aspects (external thread #444 on #446, knurl
    // #475 on #477): the callouts associated with those aspects are the notes'.
    let bolt = fixture("ap242/specify/bolt_thread_knurl.step.gz");
    let mut edit = haecceity::p21::Edit::new();
    for (note, aspect) in [(444, 446), (475, 477)] {
        let mut record = bolt.doc.get(note).unwrap().clone();
        let RawEntity::Simple { attributes, .. } = &mut record else {
            panic!("note property");
        };
        attributes[2] = Attribute::EntityRef(aspect);
        edit.replace(note, record);
    }
    files.push((
        "bolt_stated",
        open_bytes(bolt.doc.apply(&edit).unwrap().bytes),
    ));
    for (name, f) in files {
        let old = pmi::read(&f.doc, &f.parts).unwrap();
        let requests: Vec<_> = old
            .parts
            .iter()
            .enumerate()
            .map(|(i, p)| {
                (PartId(i), {
                    let mut built = PartPmi::default();
                    built.features = p.features.clone();
                    built.geometry = p.geometry.clone();
                    built.derived_geometry = p.derived_geometry.clone();
                    built.notes = p.notes.clone();
                    built
                })
            })
            .collect();
        let w = write(&f, &requests, Mode::Replace).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(
            !String::from_utf8_lossy(w.doc.bytes()).contains("manufacturing requirement"),
            "{name}"
        );
        assert_eq!(
            w.report.note_migrations.len(),
            old.parts.iter().map(|p| p.notes.len()).sum::<usize>()
        );
        let expected_callouts: Vec<_> = old
            .provenance
            .parts
            .iter()
            .enumerate()
            .flat_map(|(part, prov)| {
                prov.note_callouts
                    .iter()
                    .enumerate()
                    .flat_map(move |(note, ids)| {
                        ids.iter().map(move |&id| (PartId(part), note, id))
                    })
            })
            .collect();
        if name == "bolt_stated" {
            assert!(
                !expected_callouts.is_empty(),
                "{name} must exercise real specify-core presentation"
            );
        }
        for (part, note, id) in &expected_callouts {
            assert!(
                w.doc.get(*id).is_none(),
                "{name}: old callout #{id} survived"
            );
            assert!(
                w.report.presentation_removed.iter().any(|(i, _)| i == id),
                "{name}: unreported #{id}"
            );
            assert!(
                w.report
                    .note_presentation_removed
                    .iter()
                    .any(|(p, n, i, _)| p == part && n == note && i == id),
                "{name}: #{id} lost its note association"
            );
        }
        assert_eq!(
            w.report.note_presentation_removed.len(),
            expected_callouts.len()
        );
        for (part, p) in &requests {
            assert_reads_back(&w, *part, p);
        }
        let again: Vec<_> = w
            .read
            .parts
            .iter()
            .cloned()
            .enumerate()
            .map(|(i, p)| (PartId(i), p))
            .collect();
        let second = write(&open_bytes(w.doc.bytes().to_vec()), &again, Mode::Replace).unwrap();
        for (part, p) in &again {
            assert_reads_back(&second, *part, p);
        }
    }
}

#[test]
fn relation_targets_still_require_edition_four() {
    let mut p = common::pmi_gaps::every_kind();
    p.material = None;
    let Err(WriteError::Refused(r)) = write(&spool(), &[(PartId(0), p)], Mode::Replace) else {
        panic!("edition 1 excludes relation targets");
    };
    assert!(
        r.iter()
            .any(|r| r.item == ItemRef::Tolerance(2) && r.why.contains("edition 4"))
    );
}

#[test]
fn tolerance_table_counts_are_numbers_and_values_keep_qualifiers() {
    let mut p = common::pmi_gaps::every_kind();
    let GeneralTolerance::Table { cells, .. } = &mut p.general[0] else {
        unreachable!()
    };
    cells[0].items[3].1 = CellValue::Count(dec("3")); // schema COUNT_MEASURE = NUMBER
    let CellValue::Value(v) = &mut cells[0].items[1].1 else {
        unreachable!()
    };
    v.decimal_places = Some(2);
    let w = written(&gap_spool(), &p);
    assert_verified(&gap_spool(), &w, &p);
    assert!(
        w.added()
            .iter()
            .any(|&id| w.text(id).contains("COUNT_MEASURE(3)"))
    );
}

#[test]
fn a_refused_migrated_note_names_the_original_input_item() {
    let note = |kind: &str, text: &str, feature| {
        let mut built = Note::new(kind.into(), text.into());
        built.on = Some(NoteOwner::Feature(FeatureId(feature)));
        built
    };
    let mut p = {
        let mut built = PartPmi::default();
        built.features = vec![
            faces(&[0]),
            Feature::Group {
                members: vec![FeatureId(0)],
                kind: GroupKind::Unstated,
            },
        ];
        built.attributes = vec![{
            let mut built = AttributeSet::default();
            built.name = "existing attribute".into();
            built.on = Some(NoteOwner::Feature(FeatureId(0)));
            built.items = vec![(
                "instruction".into(),
                AttributeValue::Text("Keep clean.".into()),
            )];
            built
        }];
        built.notes = vec![
            note("surface finish", "Ra 1.6 µm", 0),
            note("instruction", "Keep clean.", 0),
            note("instruction", "Protect this group.", 1),
            note("surface finish", "Ra 3.2 µm", 1),
        ];
        built
    };
    // Offset both destination lists, and interleave migrations to exercise both filters.
    p.surface_textures
        .push(pmi::write::standard_form(&p).surface_textures[0].clone());
    let Err(WriteError::Refused(r)) = write(&gap_spool(), &[(PartId(0), p)], Mode::Replace) else {
        panic!("an unstated group and the notes on it must be refused");
    };
    assert_eq!(
        r.iter().map(|r| r.item).collect::<BTreeSet<_>>(),
        BTreeSet::from([ItemRef::Feature(1), ItemRef::Note(2), ItemRef::Note(3)])
    );
    for refusal in r.iter().filter(|r| matches!(r.item, ItemRef::Note(_))) {
        assert!(refusal.why.contains("owner feature 1 is refused"));
        assert!(refusal.why.contains("unstated kind"));
    }
}

#[test]
fn a_legacy_target_note_migrates_to_semantic_text() {
    let p = {
        let mut built = PartPmi::default();
        built.features = vec![faces(&[0])];
        built.datum_targets =
            vec![DatumTarget::new(1, TargetShape::Area(FeatureId(0)), None, None, None).unwrap()];
        built.datums = vec![Datum::new(label("A"), None, vec![DatumTargetId(0)]).unwrap()];
        built.notes = vec![{
            let mut built = Note::new("target note".into(), "Keep this target clean.".into());
            built.on = Some(NoteOwner::DatumTarget(DatumTargetId(0)));
            built
        }];
        built
    };
    let f = gap_spool();
    let w = written(&f, &p);
    assert_verified(&f, &w, &p);
    assert_eq!(w.report.note_migrations.len(), 1);
    assert!(w.report.note_migrations[0].2.starts_with("semantic text"));
    assert_eq!(w.report.practice_schema_conflicts.len(), 1);
}

#[test]
fn legacy_finish_numbers_migrate_without_refusing_the_note() {
    for (text, textures) in [("Ra 3e0 µm", 1), ("Ra 1e9999 µm", 0), ("Ra 32", 0)] {
        let p = {
            let mut built = PartPmi::default();
            built.features = vec![faces(&[0])];
            built.notes = vec![{
                let mut built = Note::new("surface finish".into(), text.into());
                built.on = Some(NoteOwner::Feature(FeatureId(0)));
                built
            }];
            built
        };
        let w = written(&gap_spool(), &p);
        assert_eq!(w.read.parts[0].surface_textures.len(), textures);
        assert_eq!(w.report.note_migrations.len(), 1);
        if textures == 0 {
            assert!(w.read.parts[0].attributes.iter().any(|a| {
                a.items
                    .iter()
                    .any(|(_, v)| *v == AttributeValue::Text(text.into()))
            }));
        }
    }
}

#[test]
fn tolerance_relationship_cycles_are_refused_by_name() {
    let mut p = common::pmi_gaps::every_kind();
    // Opposite directions with different names must still be acyclic.
    p.tolerance_relations.push(ToleranceRelation::new(
        RelationKind::Precedence,
        ToleranceId(1),
        ToleranceId(0),
    ));
    let Err(WriteError::Invalid { errors, .. }) =
        write(&gap_spool(), &[(PartId(0), p)], Mode::Replace)
    else {
        panic!("cycle must be refused");
    };
    assert!(
        errors
            .iter()
            .any(|e| e.0.contains("geometric_tolerance_relationship.WR3"))
    );
}

#[test]
fn affected_plane_variants_and_ambiguous_refusal() {
    for kind in [
        AffectedPlaneKind::IntersectionPlane,
        AffectedPlaneKind::OrientationPlane,
        AffectedPlaneKind::IntersectionLine,
    ] {
        let mut p = common::pmi_gaps::every_kind();
        p.tolerances[0].zone.as_mut().unwrap().affected_plane_kind = Some(kind);
        let description = match kind {
            AffectedPlaneKind::IntersectionPlane => "representative plane element",
            AffectedPlaneKind::OrientationPlane => "",
            AffectedPlaneKind::IntersectionLine => {
                let point = p.geometry[0].item.leaves[0].1[1].clone();
                let mut second = point.clone();
                if let GeometryValue::Item(item) = &mut second
                    && let GeometryValue::List(coords) = &mut item.leaves[0].1[1]
                {
                    coords[0] = GeometryValue::Real(dec("10."));
                }
                p.geometry[0].item = {
                    let mut built = GeometryItem::default();
                    built.leaves = vec![(
                        "POLYLINE".into(),
                        vec![
                            GeometryValue::Text("".into()),
                            GeometryValue::List(vec![point, second]),
                        ],
                    )];
                    built
                };
                "representative line element"
            }
            other => panic!("unhandled affected plane kind {other:?}"),
        };
        let f = gap_spool();
        let w = written(&f, &p);
        assert_verified(&f, &w, &p);
        let z = w.read.parts[0].tolerances[0].zone.as_ref().unwrap();
        assert_eq!(z.affected_plane_kind, Some(kind));
        let aspects: Vec<_> = w
            .added()
            .into_iter()
            .filter(|&id| {
                w.names(id) == ["shape_aspect"] && w.text(id).contains(&format!("'{description}'"))
            })
            .collect();
        assert!(!aspects.is_empty());
    }
    let mut p = common::pmi_gaps::every_kind();
    p.tolerances[0].zone.as_mut().unwrap().affected_plane_kind = None;
    let Err(WriteError::Refused(r)) = write(&gap_spool(), &[(PartId(0), p)], Mode::Replace) else {
        panic!("ambiguous plane");
    };
    assert!(
        r.iter()
            .any(|r| r.item == ItemRef::Tolerance(0) && r.why.contains("explicit intersection"))
    );
}

#[test]
fn unitless_roughness_on_an_inch_part_keeps_its_words() {
    let f = fixture("ap242/nist/nist_stc_06_asme1_ap242-e3.stp.gz");
    let p = {
        let mut built = PartPmi::default();
        built.features = vec![faces(&[0])];
        built.notes = vec![{
            let mut built = Note::new("surface finish".into(), "Ra 32".into());
            built.on = Some(NoteOwner::Feature(FeatureId(0)));
            built
        }];
        built
    };
    let w = written(&f, &p);
    assert!(w.read.parts[0].surface_textures.is_empty());
    assert!(w.report.note_migrations[0].2.starts_with("semantic text"));
    assert!(w.report.note_migrations[0].2.contains("units"));
    assert_eq!(
        w.read.parts[0].attributes[0].items[0].1,
        AttributeValue::Text("Ra 32".into())
    );
}

#[test]
fn practice_targets_and_decimal_cells_have_only_reported_conflicts() {
    let p = common::pmi_targets::every_kind();
    let f = gap_spool();
    let w = written(&f, &p);
    assert_verified(&f, &w, &p);
    let conflicts = &w.report.practice_schema_conflicts;
    assert_eq!(
        conflicts
            .iter()
            .filter(|v| v.rule == "datum_target.WR5")
            .count(),
        7
    );
    assert_eq!(
        conflicts
            .iter()
            .filter(|v| v.rule.starts_with("default_tolerance_table_cell."))
            .count(),
        2
    );
    let made: BTreeSet<_> = w.added().into_iter().collect();
    assert!(conflicts.iter().all(|v| made.contains(&v.id)));
    assert!(
        express::validate_document(&w.doc)
            .iter()
            .all(|v| !made.contains(&v.id))
    );
    let raw: Vec<_> = haecceity::express_rules::check_all(&w.doc)
        .into_iter()
        .filter(|v| made.contains(&v.id))
        .collect();
    assert_eq!(
        raw, *conflicts,
        "the unmodified rule engine must still report exactly the conflicts"
    );
    let target = conflicts
        .iter()
        .find(|v| v.rule == "datum_target.WR5")
        .unwrap()
        .id;
    let mut edit = haecceity::p21::Edit::new();
    let mut raw = w.doc.get(target).unwrap().clone();
    let RawEntity::Simple {
        attributes: attrs, ..
    } = &mut raw
    else {
        panic!("target");
    };
    attrs[0] = haecceity::p21::Attribute::String("A1".into());
    edit.replace(target, raw);
    let changed = Document::parse(w.doc.apply(&edit).unwrap().bytes).unwrap();
    let rules: BTreeSet<_> = haecceity::express_rules::check_all(&changed)
        .into_iter()
        .filter(|v| v.id == target)
        .map(|v| v.rule)
        .collect();
    assert_eq!(
        rules,
        BTreeSet::from(["datum_target.WR4", "datum_target.WR5"])
    );
    // WR4 is not exempted: only the shape-description conflict WR5 is authorized.
    // The exemption cannot swallow another rule on the very same target.
    let mut raw = changed.get(target).unwrap().clone();
    let RawEntity::Simple {
        attributes: attrs, ..
    } = &mut raw
    else {
        panic!("target");
    };
    attrs[4] = haecceity::p21::Attribute::String("0".into());
    let mut edit = haecceity::p21::Edit::new();
    edit.replace(target, raw);
    let changed = Document::parse(changed.apply(&edit).unwrap().bytes).unwrap();
    assert!(
        haecceity::express_rules::check_all(&changed)
            .iter()
            .any(|v| v.id == target && v.rule == "datum_target.WR3")
    );
}

#[test]
fn decimal_only_default_and_named_cell_roundtrip() {
    let f = gap_spool();
    for p in [
        {
            let mut built = PartPmi::default();
            built.decimal_places = Some(3);
            built
        },
        {
            let mut built = PartPmi::default();
            built.decimal_places = Some(3);
            built.general = vec![GeneralTolerance::Table {
                name: "precision".into(),
                cells: vec![common::pmi_targets::decimal_cell()],
            }];
            built
        },
    ] {
        let w = written(&f, &p);
        assert_verified(&f, &w, &p);
        assert_eq!(w.read.parts[0], p);
        assert_eq!(
            w.report
                .practice_schema_conflicts
                .iter()
                .map(|v| v.rule)
                .collect::<Vec<_>>(),
            [
                "default_tolerance_table_cell.WR3",
                "default_tolerance_table_cell.WR4"
            ]
        );
        let read_f = open_bytes(w.doc.bytes().to_vec());
        let again = written(&read_f, &w.read.parts[0]);
        assert_eq!(again.read.parts[0], p);
    }
}

#[test]
fn only_authorized_target_rules_are_exempted() {
    let mut p = common::pmi_targets::every_kind();
    let t = &p.datum_targets[0];
    p.datum_targets[0] = DatumTarget::new(
        t.number(),
        t.shape().clone(),
        t.placement().cloned(),
        Some(Direction([dec("1."), dec("0."), dec("0.")])),
        t.on(),
    )
    .unwrap();
    let Err(WriteError::Refused(r)) = write(&gap_spool(), &[(PartId(0), p)], Mode::Replace) else {
        panic!("non-exempt placed-target WR3");
    };
    assert!(
        r.iter().any(|r| r.item == ItemRef::DatumTarget(0)
            && r.why.contains("placed_datum_target_feature.WR3"))
    );
}

#[test]
fn anonymous_decimal_carriers_keep_original_refusal_indices() {
    let p = {
        let mut built = PartPmi::default();
        built.decimal_places = Some(3);
        built.general = vec![
            GeneralTolerance::Table {
                name: "".into(),
                cells: vec![common::pmi_targets::decimal_cell()],
            },
            GeneralTolerance::Table {
                name: "invalid".into(),
                cells: vec![],
            },
        ];
        built
    };
    let Err(WriteError::Refused(r)) = write(&spool(), &[(PartId(0), p)], Mode::Replace) else {
        panic!("invalid second table");
    };
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].item, ItemRef::General(1));
}

#[test]
fn movable_lines_and_real_datum_features_keep_their_standard_forms() {
    let mut p = common::pmi_targets::every_kind();
    let t = &p.datum_targets[1];
    p.datum_targets[1] = DatumTarget::new(
        t.number(),
        t.shape().clone(),
        t.placement().cloned(),
        Some(Direction([dec("1."), dec("0."), dec("0.")])),
        t.on(),
    )
    .unwrap();
    let targets = p.datums[0].targets().to_vec();
    p.datums[0] = Datum::new(label("A"), Some(FeatureId(0)), targets).unwrap();
    let f = gap_spool();
    let w = written(&f, &p);
    assert_verified(&f, &w, &p);
    assert_eq!(w.report.datum_symbols, [(PartId(0), "A".into())]);
    let mut invalid = common::pmi_targets::every_kind();
    invalid.datum_targets[6] =
        DatumTarget::new(7, TargetShape::Curve(FeatureId(0)), None, None, None).unwrap();
    let Err(WriteError::Refused(r)) = write(&f, &[(PartId(0), invalid)], Mode::Replace) else {
        panic!("a face is not curve geometry");
    };
    assert!(
        r.iter()
            .any(|r| r.item == ItemRef::DatumTarget(6) && r.why.contains("§6.6.2"))
    );
}

/// PMI added (or written again) on faces a location dimension of the file is measured from
/// shares that feature's usage, as on any other face: a `dimensional_location` relating the
/// feature is not a composition of it. With a toleranced location or one with its nominal alone
/// (under the general tolerance, specify-core-rust#63) alike, no face is identified twice
/// (item_identified_representation_usage.UR1).
#[test]
fn a_location_dimensions_reference_feature_is_shared() {
    let f = spool();
    let pmi = |tolerance: DimTolerance| {
        let mut built = PartPmi::default();
        built.features = vec![faces(&[0]), faces(&[1])];
        built.dimensions = vec![size(0, "8.", tolerance.clone()), {
            let mut built = Dimension::new(
                DimensionKind::Location {
                    from: FeatureId(1),
                    to: FeatureId(0),
                    kind: LocationKind::LinearDistance,
                    path: None,
                    directed: false,
                    angle: None,
                },
                tolerance,
            );
            built.nominal = Some(mm("10."));
            built
        }];
        built
    };
    let other = {
        let mut built = PartPmi::default();
        built.features = vec![faces(&[0]), faces(&[1])];
        built.dimensions = vec![size(
            0,
            "8.",
            DimTolerance::Deviations(bounds("0.1", "-0.1")),
        )];
        built.tolerances = vec![tolerance(
            ToleranceKind::Flatness,
            ToleranceTarget::Feature(FeatureId(1)),
            "0.02",
        )];
        built
    };
    for (case, first) in [
        (
            "toleranced",
            pmi(DimTolerance::Deviations(bounds("0.3", "-0.3"))),
        ),
        ("nominal only", pmi(DimTolerance::None)),
    ] {
        let w = write(&f, &[(PartId(0), first.clone())], Mode::Replace).unwrap();
        assert_reads_back(&w, PartId(0), &first);
        let g = open_bytes(w.doc.bytes().to_vec());
        for mode in [Mode::Add, Mode::Replace] {
            let w2 = write(&g, &[(PartId(0), other.clone())], mode)
                .unwrap_or_else(|e| panic!("{case} {mode:?}: {e}"));
            let v = new_violations(&g.doc, &w2.doc);
            assert!(v.is_empty(), "{case} {mode:?}: {v:#?}");
        }
    }
}

#[cfg(feature = "presentation")]
#[test]
fn every_requirement_has_a_callout() {
    use haecceity::presentation;
    let f = spool();
    let mut p = four_datums();
    p.dimensions = vec![
        size(0, "10.0", DimTolerance::Deviations(bounds("0.0762", "0.0"))),
        size(
            1,
            "20.0",
            DimTolerance::Fit {
                class: fit("H7"),
                limits: None,
            },
        ),
        size(2, "12.0", DimTolerance::Limits(bounds("12.1", "11.9"))),
        {
            let mut built = Dimension::new(
                DimensionKind::Location {
                    from: FeatureId(0),
                    to: FeatureId(1),
                    kind: LocationKind::LinearDistance,
                    path: None,
                    directed: false,
                    angle: None,
                },
                DimTolerance::Basic,
            );
            built.nominal = Some(mm("30.0"));
            built
        },
    ];
    for (_, kind) in ToleranceKind::ALL {
        let mut t = tolerance(kind, ToleranceTarget::Feature(FeatureId(0)), "0.0254");
        if kind.datums() == DatumRequirement::Required {
            t.datums = Some(system(&[0, 1]));
        }
        p.tolerances.push(t);
    }
    // Also cover a semantic dimension as the tolerance's target, shared target features,
    // and the ringed material and cylindrical zone symbols.
    p.tolerances[9].target = ToleranceTarget::Dimension(DimensionId(0));
    p.tolerances[9].zone = Some(Zone::new(ZoneForm::WithinACylinder));
    p.tolerances[9]
        .modifiers
        .push(ToleranceModifier::MaximumMaterialRequirement);
    p.tolerances[9].datums = Some(system(&[0, 1, 2]));
    let w = written(&f, &p);
    assert_verified(&f, &w, &p);
    assert!(new_violations(&f.doc, &w.doc).is_empty());
    let of = |name: &str| {
        w.added()
            .into_iter()
            .filter(|&id| w.names(id).iter().any(|n| express::is_a(n, name)))
            .collect::<Vec<_>>()
    };
    assert!(of("symbol_representation").is_empty());
    assert!(of("dimensional_size_with_datum_feature").is_empty());
    // A size on a datum feature must not introduce a second usage of the same definition.
    let links = of("draughting_model_item_association");
    let definitions: BTreeSet<_> = links.iter().map(|&id| refs_of(&w.doc, id)[0]).collect();
    assert_eq!(definitions.len(), links.len());
    let callouts = of("draughting_callout");
    assert_eq!(
        callouts.len(),
        p.datums.len() + p.dimensions.len() + p.tolerances.len()
    );
    assert_eq!(of("annotation_plane").len(), callouts.len());
    assert_eq!(of("draughting_model").len(), 1);
    assert_eq!(
        of("draughting_model_item_association").len(),
        callouts.len()
    );
    let expected: Vec<_> = p
        .dimensions
        .iter()
        .map(|d| {
            (
                presentation::dimension_type(d),
                presentation::dimension(d).notation(),
            )
        })
        .chain(p.tolerances.iter().map(|t| {
            (
                presentation::tolerance_type(t),
                presentation::tolerance(t, &p).notation(),
            )
        }))
        .collect();
    for (kind, text) in expected {
        let callout = *callouts.iter().find(|&&id| {
            let occurrence=refs_of(&w.doc,id)[0];
            let set=*refs_of(&w.doc,occurrence).last().unwrap();
            matches!(w.doc.get(id),Some(RawEntity::Simple { attributes,.. }) if attributes[0] == Attribute::String(text.clone())) &&
                matches!(w.doc.get(set),Some(RawEntity::Simple { attributes,.. }) if attributes[0] == Attribute::String(kind.into()))
        }).unwrap_or_else(|| panic!("missing {kind}: {text}"));
        let occurrence = refs_of(&w.doc, callout)[0];
        assert_eq!(w.names(occurrence), ["tessellated_annotation_occurrence"]);
        let occurrence_refs = refs_of(&w.doc, occurrence);
        assert_eq!(
            w.names(occurrence_refs[0]),
            ["presentation_style_assignment"]
        );
        let set = *occurrence_refs.last().unwrap();
        assert!(
            w.text(set)
                .starts_with(&format!("TESSELLATED_GEOMETRIC_SET('{kind}'"))
                || w.text(set)
                    .contains(&format!("=TESSELLATED_GEOMETRIC_SET('{kind}'"))
        );
        let curves = refs_of(&w.doc, set)[0];
        assert_eq!(w.names(curves), ["tessellated_curve_set"]);
        let coordinates = refs_of(&w.doc, curves)[0];
        // Real text and symbols, rather than one placeholder segment.
        assert!(w.text(coordinates).len() > 200);
        let links: Vec<_> = of("draughting_model_item_association")
            .into_iter()
            .filter(|&id| refs_of(&w.doc, id).last() == Some(&callout))
            .collect();
        assert_eq!(links.len(), 1, "{text}");
        let a = refs_of(&w.doc, links[0]);
        assert_eq!(w.names(a[1]), ["draughting_model"]);
        assert_eq!(a[1], of("draughting_model")[0]);
        assert_eq!(
            test_attribute(
                &w.doc,
                links[0],
                "item_identified_representation_usage",
                "name"
            ),
            Some(&Attribute::String(
                "PMI representation to presentation link".into()
            ))
        );
        assert!(
            w.names(a[0])
                .iter()
                .any(|n| express::is_a(n, "dimensional_size")
                    || express::is_a(n, "dimensional_location")
                    || express::is_a(n, "geometric_tolerance"))
        );
        let plane = of("annotation_plane")
            .into_iter()
            .find(|&id| refs_of(&w.doc, id).contains(&callout))
            .unwrap();
        assert!(refs_of(&w.doc, of("draughting_model")[0]).contains(&plane));
    }
    let before = haecceity::step::read_step(f.doc.bytes()).unwrap();
    let after = haecceity::step::read_step(w.doc.bytes()).unwrap();
    assert_eq!(before.solids.len(), after.solids.len());
    for i in 0..before.solids.len() {
        assert_eq!(before.bad_faces(i), after.bad_faces(i));
        assert_eq!(before.solid_is_valid(i), after.solid_is_valid(i));
    }
}

fn test_attribute<'d>(
    doc: &'d Document,
    id: u64,
    entity: &str,
    name: &str,
) -> Option<&'d Attribute> {
    match doc.get(id)? {
        RawEntity::Simple {
            name: kind,
            attributes,
            ..
        } => {
            let slots = express::TARGET.explicit_attributes(kind)?;
            attributes.get(
                slots
                    .iter()
                    .position(|a| a.entity == entity && a.name == name)?,
            )
        }
        RawEntity::Complex { parts, .. } => {
            let part = parts.iter().find(|p| p.name.eq_ignore_ascii_case(entity))?;
            let decl = express::TARGET.entity(entity)?;
            part.attributes
                .get(decl.attributes.iter().position(|a| a.name == name)?)
        }
    }
}

#[test]
fn an_empty_add_is_byte_identical_even_with_foreign_presentation() {
    for file in [
        "ap242/nist/nist_ctc_01_asme1_ap242-e1.stp.gz",
        "ap242/specify/spool_fits.step.gz",
        "golden_oriented_slots.step",
    ] {
        let f = fixture(file);
        let w = write(&f, &[(PartId(0), PartPmi::default())], Mode::Add).unwrap();
        assert_eq!(f.doc.bytes(), w.doc.bytes(), "{file}");
    }
}

#[cfg(feature = "presentation")]
#[test]
fn semantic_callouts_follow_replace_and_remove_without_auxiliary_representations() {
    let f = spool();
    let mut p = four_datums();
    p.dimensions.push(size(
        0,
        "20.0",
        DimTolerance::Deviations(bounds("0.1", "0.0")),
    ));
    p.tolerances.push(tolerance(
        ToleranceKind::Flatness,
        ToleranceTarget::Feature(FeatureId(0)),
        "0.02",
    ));
    let first = written(&f, &p);
    let g = open_bytes(first.doc.bytes().to_vec());
    for (mode, next) in [
        (Mode::Remove, PartPmi::default()),
        (Mode::Replace, p.clone()),
    ] {
        let after = write(&g, &[(PartId(0), next.clone())], mode).unwrap();
        assert_verified_as(&g, &after, &next, mode);
        assert!(new_violations(&g.doc, &after.doc).is_empty());
        for id in first.added() {
            if first
                .names(id)
                .iter()
                .any(|n| express::TARGET.family(n) == Some(express::Family::Presentation))
            {
                assert!(
                    after.doc.get(id).is_none(),
                    "{mode:?}: stale presentation {}",
                    first.text(id)
                );
            }
        }
    }
}

/// #416: each semantic callout has one placeholder (CAx-IF PMI §7.2.2), its line spacing the
/// text height drawn (14 curve widths), datums included; a re-save neither duplicates nor
/// orphans one.
#[cfg(feature = "presentation")]
#[test]
fn every_semantic_callout_has_one_placeholder_at_the_text_height() {
    // An edition-4 file: edition 1 has no placeholders.
    let f = fixture("ap242/presentation-placement/spindle.step.gz");
    let p = pmi::read(&f.doc, &f.parts).unwrap().parts[0].clone();
    let first = written(&f, &p);
    let g = open_bytes(first.doc.bytes().to_vec());
    let again = write(&g, &[(PartId(0), p.clone())], Mode::Replace).unwrap();
    assert!(new_violations(&g.doc, &again.doc).is_empty());
    let mut counts = Vec::new();
    for w in [&first, &again] {
        let doc = &w.doc;
        let is = |id: u64, n: &str| w.names(id).iter().any(|k| k == n);
        let real = |a: Option<&Attribute>| match a {
            Some(Attribute::Real(x)) => *x,
            Some(Attribute::Typed { value, .. }) => match **value {
                Attribute::Real(x) => x,
                _ => panic!("not a length"),
            },
            other => panic!("not a length: {other:?}"),
        };
        let widths: BTreeSet<_> = doc
            .ids()
            .filter(|&id| is(id, "curve_style"))
            .map(|id| real(test_attribute(doc, id, "curve_style", "curve_width")).to_bits())
            .collect();
        assert_eq!(widths.len(), 1, "one pen");
        let height = 14. * f64::from_bits(*widths.first().unwrap());
        let placeholders: Vec<u64> = doc
            .ids()
            .filter(|&id| is(id, "annotation_placeholder_occurrence"))
            .collect();
        // The general notes block is no item's callout: each note links its own rows.
        let callouts: Vec<u64> = doc
            .ids()
            .filter(|&id| is(id, "draughting_callout") && !w.text(id).contains("'General notes'"))
            .collect();
        assert_eq!(placeholders.len(), callouts.len());
        let mut datums = 0;
        for &c in &callouts {
            let held: Vec<u64> = refs_of(doc, c)
                .into_iter()
                .filter(|&r| placeholders.contains(&r))
                .collect();
            assert_eq!(held.len(), 1, "{}", w.text(c));
            let spacing = real(test_attribute(
                doc,
                held[0],
                "annotation_placeholder_occurrence",
                "line_spacing",
            ));
            assert!(spacing > 0. && (spacing - height).abs() < 1e-4 * height.max(1.));
            let links: Vec<u64> = doc
                .referrers(held[0])
                .iter()
                .copied()
                .filter(|&r| is(r, "draughting_model_item_association_with_placeholder"))
                .collect();
            assert_eq!(links.len(), 1);
            datums += usize::from(w.text(c).contains("'Datum "));
        }
        assert_eq!(datums, 2);
        counts.push(placeholders.len());
    }
    assert_eq!(counts[0], counts[1]);
}

/// #430: frames and datum flags are drawn at the part's one text height, as every other
/// callout is (ISO 3098): a datum letter is the placeholder's text height tall and every frame
/// twice that.
#[cfg(feature = "presentation")]
#[test]
fn frames_and_datum_letters_are_drawn_at_the_text_height() {
    use haecceity::geom;
    let f = fixture("ap242/presentation-placement/spindle.step.gz");
    let p = pmi::read(&f.doc, &f.parts).unwrap().parts[0].clone();
    let w = written(&f, &p);
    let doc = &w.doc;
    let is = |id: u64, n: &str| w.names(id).iter().any(|k| k == n);
    let (mut frames, mut letters) = (0, 0);
    for c in doc.ids().filter(|&id| is(id, "draughting_callout")) {
        let Some(&held) = refs_of(doc, c)
            .iter()
            .find(|&&r| is(r, "annotation_placeholder_occurrence"))
        else {
            continue;
        };
        let Some(Attribute::Real(h)) = test_attribute(
            doc,
            held,
            "annotation_placeholder_occurrence",
            "line_spacing",
        ) else {
            panic!("line spacing")
        };
        let (_, normal, x) = annotation_basis(doc, c);
        let y = geom::cross(normal, x);
        let local = |q: &[f64; 3]| [geom::dot(*q, x), geom::dot(*q, y)];
        let lines = graphic_lines(doc, c);
        // A frame: its first four strips are the box's four sides.
        let sides: Vec<[[f64; 2]; 2]> = lines
            .iter()
            .take(4)
            .filter(|l| l.len() == 2)
            .map(|l| [local(&l[0]), local(&l[1])])
            .collect();
        let straight = |s: &[[f64; 2]; 2], k: usize| (s[0][k] - s[1][k]).abs() < 1e-9 * h;
        if sides.len() < 4 || !sides.iter().all(|s| straight(s, 0) || straight(s, 1)) {
            continue;
        }
        let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for q in sides.iter().flatten() {
            for k in 0..2 {
                lo[k] = lo[k].min(q[k]);
                hi[k] = hi[k].max(q[k]);
            }
        }
        let name = w.text(c);
        assert!(
            ((hi[1] - lo[1]) - 2. * h).abs() < 1e-6 * h,
            "{name}: frame {} tall, text height {h}",
            hi[1] - lo[1]
        );
        frames += 1;
        if name.contains("'Datum ") {
            let ink: Vec<[f64; 2]> = lines[4..]
                .iter()
                .flatten()
                .map(local)
                .filter(|q| (0..2).all(|k| q[k] > lo[k] + 1e-9 && q[k] < hi[k] - 1e-9))
                .collect();
            let top = ink.iter().map(|q| q[1]).fold(f64::NEG_INFINITY, f64::max);
            let bottom = ink.iter().map(|q| q[1]).fold(f64::INFINITY, f64::min);
            assert!(
                ((top - bottom) - h).abs() < 1e-6 * h,
                "{name}: letter {} tall, text height {h}",
                top - bottom
            );
            letters += 1;
        }
    }
    assert_eq!(letters, 2);
    assert!(frames > letters, "{frames} frames");
}

#[cfg(feature = "presentation")]
fn sample_placement(doc: &Document, bounds: haecceity::geom::Bounds, expected: usize) {
    let number = |a: &Attribute| match a {
        Attribute::Real(x) => *x,
        Attribute::Integer(x) => *x as f64,
        _ => panic!("not a coordinate: {a:?}"),
    };
    let xyz = |a: &Attribute| {
        let Attribute::List(v) = a else {
            panic!("not a point")
        };
        assert_eq!(v.len(), 3);
        [number(&v[0]), number(&v[1]), number(&v[2])]
    };
    let distance = |a: [f64; 3], b: [f64; 3]| {
        a.into_iter()
            .zip(b)
            .map(|(a, b)| (a - b).powi(2))
            .sum::<f64>()
            .sqrt()
    };
    let mut count = 0;
    let mut largest: f64 = 0.;
    for callout in doc.ids().filter(|&id| matches!(doc.get(id), Some(RawEntity::Simple {name,..}) if name.eq_ignore_ascii_case("draughting_callout"))) {
        count += 1;
        let occurrence = refs_of(doc, callout)[0];
        let set = *refs_of(doc, occurrence).last().unwrap();
        if test_attribute(doc,set,"representation_item","name") == Some(&Attribute::String("linear dimension".into())) || test_attribute(doc,set,"representation_item","name") == Some(&Attribute::String("note".into())) { continue; }
        let curves = refs_of(doc, set)[0];
        let coords = refs_of(doc, curves)[0];
        let Some(Attribute::List(points)) = test_attribute(doc, coords, "coordinates_list", "position_coords") else { panic!("coordinates") };
        let points: Vec<_> = points.iter().map(xyz).collect();
        let Some(Attribute::List(strips)) = test_attribute(doc, curves, "tessellated_curve_set", "line_strips") else { panic!("strips") };
        let Attribute::List(leader) = strips.last().unwrap() else { panic!("leader") };
        assert!(leader.len() >= 2, "a leader must have a feature foot and attachment");
        let anchor = points[number(&leader[0]) as usize - 1];
        for k in 0..3 {
            assert!(anchor[k] >= bounds.min[k]-1e-5 && anchor[k] <= bounds.max[k]+1e-5, "anchor outside part: {anchor:?}, {bounds:?}");
        }
        let plane = doc.ids().find(|&id| matches!(doc.get(id),Some(RawEntity::Simple{name,..}) if name.eq_ignore_ascii_case("annotation_plane")) && refs_of(doc,id).contains(&callout)).unwrap();
        let geometric_plane = refs_of(doc, plane)[1];
        let placement = refs_of(doc, geometric_plane)[0];
        let origin_id = refs_of(doc, placement)[0];
        let origin = xyz(test_attribute(doc,origin_id,"cartesian_point","coordinates").unwrap());
        let mut farthest = distance(anchor, origin);
        for &point in &points { farthest = farthest.max(distance(anchor,point)); }
        let ratio = farthest / bounds.max_extent();
        assert!(ratio < 0.5, "callout #{callout} extends {ratio:.3} part lengths from feature {anchor:?}; origin {origin:?}");
        largest = largest.max(ratio);
        let name = test_attribute(doc, callout,"representation_item","name").unwrap();
        println!("{name:?}: anchor={anchor:?} plane={origin:?} max={ratio:.4}x");
    }
    assert_eq!(count, expected);
    println!(
        "bbox={bounds:?}; {count} callouts; datum/diameter/frame maximum feature distance={largest:.5}x"
    );
}

#[cfg(feature = "presentation")]
#[test]
fn all_three_specify_samples_have_real_linear_dimensions_and_local_callouts() {
    for (name, dims, tols, count, with_settings) in [
        ("spindle", 9, 2, 13, 14),
        ("plate", 21, 2, 26, 27),
        ("corners-flatness", 12, 2, 17, 18),
    ] {
        println!("sample {name}");
        let f = fixture(&format!("ap242/presentation-placement/{name}.step.gz"));
        let read = pmi::read(&f.doc, &f.parts).unwrap();
        let p = &read.parts[0];
        assert_eq!(p.dimensions.len(), dims);
        assert_eq!(p.tolerances.len(), tols);
        let bounds = haecceity::step::read_step(f.doc.bytes()).unwrap().bounds();
        sample_placement(&f.doc, bounds, count);
        let w = written(&f, p);
        assert_verified(&f, &w, p);
        assert!(new_violations(&f.doc, &w.doc).is_empty());
        sample_placement(&w.doc, bounds, with_settings + p.threads.len());
        assert_notes_clear(&w.doc);
        sample_linear_dimensions(&w.doc, &w.read, &f.parts[0]);
        sample_datums_and_frames(&w.doc, &w.read, &f.parts[0]);
        assert_frames_and_diameters_clear(&w.doc);
        if let Some(dir) = std::env::var_os("HAECCEITY_PMI_SAMPLE_DIR") {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(Path::new(&dir).join(format!("{name}.step")), w.doc.bytes()).unwrap();
        }
    }
}

/// Keep the measured faces, circular edges and datum references: B is a two-face
/// planar datum unused by GD&T; A is a one-face cylinder used by both controls.
/// Round 4 changes the aggregate's entity type and location endpoints, not those facts.
#[cfg(feature = "presentation")]
#[test]
fn spindle_datums_have_complete_links_and_circular_edges() {
    let f = fixture("ap242/presentation-placement/spindle.step.gz");
    let read = pmi::read(&f.doc, &f.parts).unwrap();
    let p = &read.parts[0];
    let w = written(&f, p);
    assert_eq!(datum_symbols(&w), ["A", "B"]);
    let is_a = |id, kind| w.names(id).iter().any(|n| express::is_a(n, kind));
    let mut b_planes = Vec::new();
    for (label, face_count, surface_kind, references) in
        [("A", 1, "cylindrical_surface", 2), ("B", 2, "plane", 0)]
    {
        let index = w.read.parts[0]
            .datums
            .iter()
            .position(|d| d.label().as_str() == label)
            .unwrap();
        let datum = &w.read.parts[0].datums[index];
        let Feature::Items(items) = &w.read.parts[0].features[datum.feature().unwrap().0] else {
            panic!("face datum")
        };
        assert_eq!(items.len(), face_count);
        for item in items {
            let Anchor::Face(face) = item else {
                panic!("face")
            };
            let face = f.parts[0].faces[face.0];
            let Attribute::EntityRef(surface) =
                test_attribute(&w.doc, face, "face_surface", "face_geometry").unwrap()
            else {
                panic!("surface")
            };
            assert!(is_a(*surface, surface_kind));
            if label == "B" {
                let Attribute::EntityRef(pos) =
                    test_attribute(&w.doc, *surface, "elementary_surface", "position").unwrap()
                else {
                    panic!("plane position")
                };
                let ids = refs_of(&w.doc, *pos);
                // Plane origins and normal directions (reference directions may differ).
                b_planes.push((
                    test_attribute(&w.doc, ids[0], "cartesian_point", "coordinates").unwrap(),
                    test_attribute(&w.doc, ids[1], "direction", "direction_ratios").unwrap(),
                ));
            }
            let mut visited = BTreeSet::new();
            let mut stack = vec![face];
            while let Some(id) = stack.pop() {
                if visited.insert(id) {
                    stack.extend(refs_of(&w.doc, id));
                }
            }
            assert!(
                visited.iter().any(|&id| is_a(id, "circle")),
                "{label}: face #{face} has no circular edge"
            );
        }
        let used = w.read.parts[0]
            .tolerances
            .iter()
            .filter(|t| {
                t.datums
                    .iter()
                    .flat_map(|s| s.compartments())
                    .flat_map(|c| &c.references)
                    .any(|r| r.datum.0 == index)
            })
            .count();
        assert_eq!(used, references);
    }
    assert_eq!(b_planes.len(), 2);
    assert_eq!(
        b_planes[0], b_planes[1],
        "B's member faces must be coplanar"
    );
    for text in ["3", "5", "⌀3.3 H11", "⌖ ⌀0.2 A", "⌖ ⌀0.3Ⓜ A"] {
        assert!(
            w.doc.ids().any(|id| is_a(id, "draughting_callout")
                && test_attribute(&w.doc, id, "representation_item", "name")
                    == Some(&Attribute::String(text.into()))),
            "missing full notation {text}"
        );
    }
}

fn graphic_lines(doc: &Document, callout: u64) -> Vec<Vec<haecceity::geom::V3>> {
    refs_of(doc, callout)
        .into_iter()
        // A placeholder (#416) draws nothing.
        .filter(|&r| {
            !matches!(doc.get(r), Some(RawEntity::Simple { name, .. })
                if name.eq_ignore_ascii_case("annotation_placeholder_occurrence"))
        })
        .flat_map(|occurrence| occurrence_lines(doc, occurrence))
        .collect()
}
fn occurrence_lines(doc: &Document, occurrence: u64) -> Vec<Vec<haecceity::geom::V3>> {
    let set = *refs_of(doc, occurrence).last().unwrap();
    let curve = refs_of(doc, set)[0];
    let coords = refs_of(doc, curve)[0];
    let number = |a: &Attribute| match a {
        Attribute::Real(x) => *x,
        Attribute::Integer(x) => *x as f64,
        _ => panic!("coordinate {a:?}"),
    };
    let Some(Attribute::List(points)) =
        test_attribute(doc, coords, "coordinates_list", "position_coords")
    else {
        panic!("points")
    };
    let points: Vec<[f64; 3]> = points
        .iter()
        .map(|a| {
            let Attribute::List(p) = a else {
                panic!("point")
            };
            [number(&p[0]), number(&p[1]), number(&p[2])]
        })
        .collect();
    let Some(Attribute::List(lines)) =
        test_attribute(doc, curve, "tessellated_curve_set", "line_strips")
    else {
        panic!("lines")
    };
    lines
        .iter()
        .map(|a| {
            let Attribute::List(ids) = a else {
                panic!("strip")
            };
            ids.iter().map(|i| points[number(i) as usize - 1]).collect()
        })
        .collect()
}
/// How far a point is inside the part's outline as seen in a plane (normal, x axis): the
/// shortest distance out of the part's bounds projected into the plane; 0 outside them.
fn clear_distance(
    bounds: haecceity::geom::Bounds,
    at: [f64; 3],
    normal: [f64; 3],
    x: [f64; 3],
) -> f64 {
    use haecceity::geom;
    let y = geom::cross(normal, x);
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for i in 0..8 {
        let c = [
            if i & 1 == 0 {
                bounds.min[0]
            } else {
                bounds.max[0]
            },
            if i & 2 == 0 {
                bounds.min[1]
            } else {
                bounds.max[1]
            },
            if i & 4 == 0 {
                bounds.min[2]
            } else {
                bounds.max[2]
            },
        ];
        for (k, axis) in [x, y].into_iter().enumerate() {
            let t = geom::dot(c, axis);
            lo[k] = lo[k].min(t);
            hi[k] = hi[k].max(t);
        }
    }
    let p = [geom::dot(at, x), geom::dot(at, y)];
    (0..2)
        .flat_map(|k| [p[k] - lo[k], hi[k] - p[k]])
        .fold(f64::INFINITY, f64::min)
        .max(0.)
}
fn annotation_basis(doc: &Document, callout: u64) -> ([f64; 3], [f64; 3], [f64; 3]) {
    let plane=doc.ids().find(|&id|matches!(doc.get(id),Some(RawEntity::Simple{name,..}) if name.eq_ignore_ascii_case("annotation_plane")) && refs_of(doc,id).contains(&callout)).unwrap();
    let geometric = refs_of(doc, plane)[1];
    let pos = refs_of(doc, geometric)[0];
    let ids = refs_of(doc, pos);
    let xyz = |id, kind, field| {
        let Some(Attribute::List(a)) = test_attribute(doc, id, kind, field) else {
            panic!("vector")
        };
        let n = |i| match a[i] {
            Attribute::Real(x) => x,
            Attribute::Integer(x) => x as f64,
            _ => panic!("number"),
        };
        [n(0), n(1), n(2)]
    };
    (
        xyz(ids[0], "cartesian_point", "coordinates"),
        xyz(ids[1], "direction", "direction_ratios"),
        xyz(ids[2], "direction", "direction_ratios"),
    )
}
fn sample_datums_and_frames(doc: &Document, read: &PmiRead, def: &PartDefinition) {
    use haecceity::geom;
    let part = haecceity::step::read_part(doc.bytes(), def).unwrap();
    let p = &read.parts[0];
    let largest = part.bounds().max_extent();
    let is = |id, kind| match doc.get(id).unwrap() {
        RawEntity::Simple { name, .. } => express::is_a(name, kind),
        RawEntity::Complex { parts, .. } => parts.iter().any(|p| express::is_a(&p.name, kind)),
    };
    fn faces(p: &PartPmi, f: FeatureId, depth: usize, out: &mut Vec<usize>) {
        assert!(depth <= p.features.len());
        match &p.features[f.0] {
            Feature::Items(items) => out.extend(items.iter().filter_map(|a| {
                if let Anchor::Face(f) = a {
                    Some(f.0)
                } else {
                    None
                }
            })),
            Feature::Group { members, .. } | Feature::Derived { from: members, .. } => {
                for f in members {
                    faces(p, *f, depth + 1, out);
                }
            }
            _ => panic!("unhandled variant"),
        }
    }
    for (i, d) in p.datums.iter().enumerate() {
        let name = format!("Datum {}", d.label());
        let callout = doc
            .ids()
            .find(|&id| {
                is(id, "draughting_callout")
                    && test_attribute(doc, id, "representation_item", "name")
                        == Some(&Attribute::String(name.clone()))
            })
            .unwrap();
        let lines = graphic_lines(doc, callout);
        let leader = lines.last().unwrap();
        let foot = leader[0];
        let (_, plane_normal, _) = annotation_basis(doc, callout);
        let mut fs = Vec::new();
        faces(p, d.feature().unwrap(), 0, &mut fs);
        let face = fs
            .iter()
            .copied()
            .find(|&f| {
                let surface = &part.faces[f].surface;
                surface.parameters(foot, None).is_some_and(|(u, v)| {
                    let (u0, u1, v0, v1) = part.uv_bounds(f).unwrap();
                    let du = (u1 - u0).abs().max(1e-6) * 1e-5;
                    let dv = (v1 - v0).abs().max(1e-6) * 1e-5;
                    geom::dist(surface.value(u, v), foot) < 2e-6
                        && [(u, v), (u - du, v), (u + du, v), (u, v - dv), (u, v + dv)]
                            .iter()
                            .all(|&(u, v)| part.domain(f).unwrap().contains(u, v))
                })
            })
            .unwrap_or_else(|| {
                panic!("datum {i} {name} foot {foot:?} is not interior to any of its faces {fs:?}")
            });
        let surface = &part.faces[face].surface;
        let (u, v) = surface.parameters(foot, None).unwrap();
        let n = geom::scale(
            surface.normal(u, v).unwrap(),
            if part.faces[face].reversed { -1. } else { 1. },
        );
        assert!(
            geom::dot(n, plane_normal).abs() < 1e-8,
            "{name}: annotation plane must contain the face normal"
        );
        let stem = geom::unit(geom::sub(leader[1], foot)).unwrap();
        assert!(
            geom::dot(stem, n) > 1. - 1e-8,
            "{name}: leader must leave along the outward face normal"
        );
        for lp in &part.faces[face].loops {
            for &(edge, _) in &lp.edges {
                let e = &part.edges[edge];
                assert!(
                    geom::dist(foot, e.curve.value(e.curve.parameter(foot))) > 1e-5,
                    "{name}: foot on a boundary curve"
                );
            }
        }
        println!(
            "{name}: interior face {face}, anchor={foot:?}, face normal={n:?}, annotation normal={plane_normal:?}"
        );
    }
    let mut checked_tolerances = BTreeSet::new();
    for callout in doc.ids().filter(|&id| is(id, "draughting_callout")) {
        // A Table 18 name is a display category, not the semantic owner. In
        // particular, thread callouts use "label". Check every actual tolerance
        // through its DMIA rather than guessing from presentation set names.
        let Some(index) = doc
            .referrers(callout)
            .iter()
            .copied()
            .filter(|&id| is(id, "draughting_model_item_association"))
            .find_map(|association| {
                let root = refs_of(doc, association)[0];
                read.provenance.parts[0]
                    .tolerances
                    .iter()
                    .position(|ids| ids.contains(&root))
            })
        else {
            continue;
        };
        assert!(
            checked_tolerances.insert(index),
            "tolerance {index} checked twice"
        );
        let lines = graphic_lines(doc, callout);
        let leader = lines.last().unwrap();
        let reach = leader
            .iter()
            .map(|q| geom::dist(*q, leader[0]))
            .fold(0., f64::max);
        let mut fs = Vec::new();
        match p.tolerances[index].target {
            ToleranceTarget::Feature(f) => faces(p, f, 0, &mut fs),
            ToleranceTarget::Dimension(d) => match p.dimensions[d.0].kind {
                DimensionKind::Size { feature, .. } => faces(p, feature, 0, &mut fs),
                DimensionKind::Location { from, to, .. } => {
                    faces(p, from, 0, &mut fs);
                    faces(p, to, 0, &mut fs);
                }
                _ => panic!("unhandled variant"),
            },
            ToleranceTarget::Relation {
                relating, related, ..
            } => {
                faces(p, relating, 0, &mut fs);
                faces(p, related, 0, &mut fs);
            }
            ToleranceTarget::WholePart => fs.extend(0..part.faces.len()),
            _ => panic!("unhandled variant"),
        }
        let mut feature_bounds = geom::Bounds::empty();
        for f in fs {
            feature_bounds.merge(&part.face_bounds(f));
        }
        let extent = feature_bounds.max_extent();
        // #403 (approved: callouts at the hole's mouth and clear of the part): a frame stands at
        // the nearest clear spot, so its nearest ink is at most what it takes to clear the
        // part's outline in the frame's plane plus 6 text heights of slack from its feature
        // (a frame under its size or thread is a row further out, and a step aside of a
        // dimension's extension line running out past the feature; 5 before extension lines
        // were kept clear their whole length), and never more than a quarter of the part's
        // diagonal. (Before, its leader within a quarter of the
        // feature's extent, which held only while frames stood over the part.)
        let (_, normal, x_axis) = annotation_basis(doc, callout);
        // The layout's capital height for this part (`placement::text_height`).
        let text = 0.5 + 0.018 * largest;
        let clear = clear_distance(part.bounds(), leader[0], normal, x_axis);
        let diagonal = part.bounds().diagonal();
        let nearest = lines[..lines.len() - 1]
            .iter()
            .flatten()
            .map(|q| geom::dist(*q, leader[0]))
            .fold(f64::INFINITY, f64::min);
        assert!(
            nearest <= (clear + 6. * text).min(0.25 * diagonal),
            "frame #{callout}: nearest ink {nearest} exceeds {clear} to clear the part + 6 text \
             heights ({text}), capped at a quarter of the diagonal {diagonal} (feature extent \
             {extent}, leader {reach})"
        );
        println!(
            "frame #{callout} leader={reach:.6}, feature extent={extent:.6} ({:.6} part lengths)",
            reach / largest
        );
    }
    // Feature-off writes datum symbols only, so there are no tolerance frames
    // to check. Presentation builds must cover every stated tolerance.
    let expected = if cfg!(feature = "presentation") {
        p.tolerances.len()
    } else {
        0
    };
    assert_eq!(
        checked_tolerances.len(),
        expected,
        "every written tolerance frame must have a checked callout"
    );
}
#[cfg(feature = "presentation")]
fn measured_foot(
    part: &haecceity::Part,
    def: &PartDefinition,
    p: &PartPmi,
    f: FeatureId,
    q: [f64; 3],
) -> bool {
    use haecceity::geom::{self, Surface};
    match &p.features[f.0] {
        Feature::Items(items) => items.iter().any(|a| match a {
            Anchor::Face(face) => match part.faces[face.0].surface {
                Surface::Plane { frame } => {
                    let length = part.bounds().max_extent();
                    let caster = haecceity::rays::RayCaster::for_faces(part, vec![face.0]);
                    let origin = geom::sub(q, geom::scale(frame.z, length));
                    caster
                        .hits_on(&[face.0], origin, frame.z, 2. * length)
                        .is_some_and(|hits| {
                            hits.iter().any(|hit| {
                                geom::dist(q, geom::add(origin, geom::scale(frame.z, hit.t)))
                                    < 1e-7 * length
                            })
                        })
                }
                Surface::Cylinder { frame, .. }
                | Surface::Cone { frame, .. }
                | Surface::Torus { frame, .. } => {
                    let b = part.face_bounds(face.0);
                    let t = geom::dot(geom::sub(q, frame.origin), frame.z);
                    let axial: Vec<_> = [b.min[0], b.max[0]]
                        .into_iter()
                        .flat_map(|x| {
                            [b.min[1], b.max[1]].into_iter().flat_map(move |y| {
                                [b.min[2], b.max[2]].into_iter().map(move |z| {
                                    geom::dot(geom::sub([x, y, z], frame.origin), frame.z)
                                })
                            })
                        })
                        .collect();
                    let lo = axial.iter().copied().fold(f64::INFINITY, f64::min);
                    let hi = axial.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                    geom::norm(geom::cross(geom::sub(q, frame.origin), frame.z)) < 1e-7
                        && ((t - lo).abs() < 1e-7 || (t - hi).abs() < 1e-7)
                }
                _ => false,
            },
            Anchor::Edge(e) => {
                let entity = def.edges[e.0];
                let i = (0..part.edges.len())
                    .find(|&i| part.edge_source(i).is_some_and(|s| s.entity == entity))
                    .unwrap();
                let edge = &part.edges[i];
                // Witnesses are endpoints or the trimmed midpoint, not a point anywhere
                // on the infinite supporting curve. Check both independently.
                geom::dist(edge.curve.value(edge.curve.parameter(q)), q) < 1e-7
                    && [
                        edge.start,
                        edge.curve.value(edge.curve.parameter(edge.midpoint())),
                        edge.end,
                    ]
                    .iter()
                    .any(|p| geom::dist(*p, q) < 1e-7)
            }
            Anchor::Geometry(_) => false,
            _ => panic!("unhandled variant"),
        }),
        Feature::Group { members, .. } | Feature::Derived { from: members, .. } => {
            members.iter().any(|f| measured_foot(part, def, p, *f, q))
        }
        _ => panic!("unhandled variant"),
    }
}
#[cfg(feature = "presentation")]
fn sample_linear_dimensions(doc: &Document, read: &PmiRead, def: &PartDefinition) {
    use haecceity::{
        geom::{self, Bounds},
        presentation::linear,
    };
    let part = haecceity::step::read_part(doc.bytes(), def).unwrap();
    let bounds = part.bounds();
    let length = bounds.max_extent();
    let gap = (0.5 + 0.018 * length) / 3.;
    let p = &read.parts[0];
    let fixed:Vec<_>=doc.ids().filter_map(|id| {
        if !matches!(doc.get(id),Some(RawEntity::Simple{name,..})if name.eq_ignore_ascii_case("draughting_callout")){return None;}
        let occurrence=refs_of(doc,id)[0];let set=*refs_of(doc,occurrence).last().unwrap();
        if test_attribute(doc,set,"representation_item","name")==Some(&Attribute::String("linear dimension".into())) {return None;}
        let lines=graphic_lines(doc,id);let mut b=Bounds::empty();for p in lines.iter().take(lines.len()-1).flatten(){b.add(*p);}
        Some((id,b,annotation_basis(doc,id).1))
    }).collect();
    let mut labels = Vec::new();
    let mut projected = Vec::new();
    let mut ladder = Vec::new();
    let mut linear_count = 0;
    for (i, d) in p.dimensions.iter().enumerate() {
        let root = *read.provenance.parts[0].dimensions[i]
            .iter()
            .find(|&&id| match doc.get(id) {
                Some(RawEntity::Simple { name, .. }) => {
                    express::is_a(name, "dimensional_size")
                        || express::is_a(name, "dimensional_location")
                }
                Some(RawEntity::Complex { parts, .. }) => parts.iter().any(|p| {
                    express::is_a(&p.name, "dimensional_size")
                        || express::is_a(&p.name, "dimensional_location")
                }),
                _ => false,
            })
            .unwrap();
        let association=doc.ids().find(|&id|matches!(doc.get(id),Some(RawEntity::Simple{name,..}) if name.to_ascii_lowercase().starts_with("draughting_model_item_association")) && refs_of(doc,id)[0]==root).unwrap();
        let callout = refs_of(doc, association)[2];
        let lines = graphic_lines(doc, callout);
        let (origin, n, u) = annotation_basis(doc, callout);
        let v = geom::unit(geom::sub(
            *lines[0].last().unwrap(),
            lines[0][lines[0].len() - 2],
        ))
        .unwrap();
        let mut text = Bounds::empty();
        if !linear::is_linear(d) {
            for &q in lines.iter().take(lines.len() - 1).flatten() {
                text.add(q);
            }
            let up = geom::cross(n, u);
            let centre = text.centre();
            let extent = |axis| {
                (0..8)
                    .map(|mask| {
                        geom::dot(
                            std::array::from_fn(|k| {
                                if mask & (1 << k) == 0 {
                                    text.min[k]
                                } else {
                                    text.max[k]
                                }
                            }),
                            axis,
                        )
                    })
                    .fold([f64::INFINITY, f64::NEG_INFINITY], |r, t| {
                        [r[0].min(t), r[1].max(t)]
                    })
            };
            let x = extent(u);
            let y = extent(up);
            let polygon = [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)]
                .map(|(a, b)| {
                    geom::add(
                        centre,
                        geom::add(
                            geom::scale(u, a * (x[1] - x[0]) / 2.),
                            geom::scale(up, b * (y[1] - y[0]) / 2.),
                        ),
                    )
                })
                .to_vec();
            projected.push((callout, n, [polygon.clone(), polygon]));
            labels.push((callout, text, n));
            continue;
        }
        linear_count += 1;
        assert!(
            lines.len() > 10,
            "dimension must have extensions, split line, two triangular arrows and text"
        );
        let feet = [
            geom::sub(lines[0][0], geom::scale(v, gap)),
            geom::sub(lines[1][0], geom::scale(v, gap)),
        ];
        let ends = [lines[2][0], *lines[3].last().unwrap()];
        for (other, b, normal) in &fixed {
            if geom::dot(n, *normal).abs() > 1. - 1e-8 {
                let axes: Vec<_> = (0..3).filter(|&k| n[k].abs() < 0.5).collect();
                if axes.len() == 2 {
                    assert!(
                        !axes
                            .iter()
                            .all(|&k| ends[0][k].min(ends[1][k]) < b.max[k] - 1e-8
                                && ends[0][k].max(ends[1][k]) > b.min[k] + 1e-8),
                        "dimension #{callout} crosses retained annotation #{other}"
                    );
                }
            }
        }
        let span = geom::sub(ends[1], ends[0]);
        let nominal = d.nominal.as_ref().unwrap().si().abs();
        assert!(
            (geom::norm(span) - nominal).abs() <= 1e-6 * nominal,
            "D{i}: span {:?} nominal {nominal}",
            ends
        );
        assert!(geom::norm(geom::cross(span, u)) < 1e-8 * length);
        let (from, to) = match d.kind {
            DimensionKind::Location { from, to, .. } => (from, to),
            DimensionKind::Size { feature, .. } => (feature, feature),
            _ => panic!("unhandled variant"),
        };
        assert!(
            measured_foot(&part, def, p, from, feet[0]),
            "D{i} first foot {:?} misses {from:?}",
            feet[0]
        );
        assert!(
            measured_foot(&part, def, p, to, feet[1]),
            "D{i} second foot {:?} misses {to:?}",
            feet[1]
        );
        // A plane fixes the measured direction independently of the renderer's chosen basis.
        if let Feature::Items(items) = &p.features[from.0] {
            for a in items {
                if let Anchor::Face(face) = a
                    && let geom::Surface::Plane { frame } = part.faces[face.0].surface
                {
                    assert!(geom::norm(geom::cross(frame.z, span)) < 1e-8 * length);
                }
            }
        }
        for (j, foot) in feet.iter().enumerate() {
            assert!(
                geom::norm(geom::cross(
                    geom::sub(*lines[j].last().unwrap(), lines[j][lines[j].len() - 2]),
                    v
                )) < 1e-8 * length
            );
            assert!(
                (geom::dot(*foot, u) - geom::dot(ends[j], u)).abs() < 1e-7 * length
                    || (geom::dot(*foot, u) - geom::dot(ends[1 - j], u)).abs() < 1e-7 * length
            );
            assert!(
                geom::dot(*lines[j].last().unwrap(), v) > geom::dot(ends[0], v),
                "extension overshoots dimension line"
            );
        }
        for q in lines.iter().skip(10).flatten() {
            text.add(*q);
        }
        let centre = text.centre();
        assert!(
            geom::dist(centre, origin) < 1e-7 * length,
            "text centred at annotation origin"
        );
        assert!(
            geom::norm(geom::cross(geom::sub(centre, ends[0]), u)) < 1e-7 * length,
            "text is on dimension line"
        );
        let station = geom::dot(geom::sub(centre, ends[0]), u);
        assert!(
            station > 0. && station < geom::norm(span),
            "text between arrows"
        );
        for head in [&lines[4..7], &lines[7..10]] {
            assert_eq!(head[0][0], head[2][1]);
            assert_eq!(head[0][1], head[1][0]);
            assert_eq!(head[1][1], head[2][0]);
        }
        let edge = (0..8)
            .map(|mask| {
                geom::dot(
                    std::array::from_fn(|k| {
                        if mask & (1 << k) == 0 {
                            bounds.min[k]
                        } else {
                            bounds.max[k]
                        }
                    }),
                    v,
                )
            })
            .fold(f64::NEG_INFINITY, f64::max);
        let offset = geom::dot(ends[0], v) - edge;
        assert!(offset > 0.);
        ladder.push((nominal, i, u, v, offset, geom::dot(origin, n)));
        let rect = |width: f64, height: f64| {
            [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)]
                .map(|(x, y)| {
                    geom::add(
                        origin,
                        geom::add(
                            geom::scale(u, x * width / 2.),
                            geom::scale(v, y * height / 2.),
                        ),
                    )
                })
                .to_vec()
        };
        let ink: Vec<_> = lines.iter().skip(10).flatten().copied().collect();
        let extent = |axis| {
            let stations: Vec<_> = ink
                .iter()
                .map(|q| geom::dot(geom::sub(*q, origin), axis))
                .collect();
            stations.iter().copied().fold(f64::NEG_INFINITY, f64::max)
                - stations.iter().copied().fold(f64::INFINITY, f64::min)
        };
        projected.push((
            callout,
            n,
            [rect(extent(u), extent(v)), rect(nominal, gap * 0.3)],
        ));
        labels.push((callout, text, n));
        println!(
            "linear D{i} {}: feet={feet:?} dimension={ends:?} text={centre:?} offset={offset:.6} gap={gap:.6} plane_normal={n:?}",
            haecceity::presentation::dimension_text(d)
        );
    }
    assert_eq!(
        linear_count,
        p.dimensions.iter().filter(|d| linear::is_linear(d)).count()
    );
    // Actual serialized ink and dimension spans are checked in all seven distinct
    // principal/isometric views, including different plane groups. An edge-on plane
    // has zero-area text and is not a legible view (a planar ladder necessarily collapses).
    let mut worst = (f64::INFINITY, 0, 0, [0.; 3]);
    for view in linear::VIEWS {
        for (i, (a, n, polygons)) in projected.iter().enumerate() {
            for (b, m, others) in &projected[..i] {
                if geom::dot(*n, view).abs() < 1e-8 || geom::dot(*m, view).abs() < 1e-8 {
                    continue;
                }
                for x in polygons {
                    for y in others {
                        let clearance = linear::projected_clearance(x, y, view);
                        assert!(
                            clearance > 1e-8,
                            "projected dimension text/line overlap #{a}, #{b}, view {view:?}, clearance {clearance}"
                        );
                        if clearance < worst.0 {
                            worst = (clearance, *a, *b, view);
                        }
                    }
                }
            }
        }
    }
    // Other dimension notation still has its explicit face-on projection check.
    for (i, (a, x, n)) in labels.iter().enumerate() {
        for (b, y, m) in &labels[..i] {
            if geom::dot(*n, *m).abs() > 1. - 1e-8 {
                let axes: Vec<_> = (0..3).filter(|&k| n[k].abs() < 0.5).collect();
                if axes.len() == 2 {
                    assert!(
                        !axes
                            .iter()
                            .all(|&k| x.min[k] < y.max[k] - 1e-8 && x.max[k] > y.min[k] + 1e-8),
                        "projected text boxes overlap #{a}, #{b}"
                    );
                }
            }
        }
    }
    println!(
        "principal/isometric worst projected text/line clearance={:.9} mm, callouts #{} / #{}, view {:?}; zero overlaps in readable views",
        worst.0, worst.1, worst.2, worst.3
    );
    ladder.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    for (i, a) in ladder.iter().enumerate() {
        for b in &ladder[..i] {
            if geom::dot(a.2, b.2) > 1. - 1e-8 && geom::dot(a.3, b.3) > 1. - 1e-8 {
                assert!(
                    (a.5 - b.5).abs() < 1e-8,
                    "parallel dimensions on the same side must share a plane: {a:?}, {b:?}"
                );
                assert!(
                    a.4 > b.4 + 1e-8,
                    "shorter dimension must be nearer part: {a:?}, {b:?}"
                );
            }
        }
    }
    println!(
        "{linear_count} real linear dimensions; {} dimension text boxes disjoint",
        labels.len()
    );
}

#[cfg(feature = "presentation")]
#[test]
fn linear_sizes_use_opposed_faces_and_axis_locations_use_both_centrelines() {
    let f = fixture("ap242/presentation-placement/plate.step.gz");
    let mut p = pmi::read(&f.doc, &f.parts).unwrap().parts.remove(0);
    let width = p.features.len();
    p.features.push(faces(&[2, 4]));
    let mut thickness = size(
        width,
        "10.",
        DimTolerance::Deviations(bounds("0.1", "-0.1")),
    );
    if let DimensionKind::Size { kind, .. } = &mut thickness.kind {
        *kind = SizeKind::Thickness;
    }
    let between_axes = {
        let mut built = Dimension::new(
            DimensionKind::Location {
                from: FeatureId(5),
                to: FeatureId(6),
                kind: LocationKind::LinearDistance,
                path: None,
                directed: false,
                angle: None,
            },
            DimTolerance::Basic,
        );
        built.nominal = Some(mm("30."));
        built
    };
    p.dimensions = vec![thickness, between_axes];
    let w = written(&f, &p);
    assert_verified(&f, &w, &p);
    assert!(new_violations(&f.doc, &w.doc).is_empty());
    sample_linear_dimensions(&w.doc, &w.read, &f.parts[0]);
}

#[cfg(feature = "presentation")]
#[test]
fn nist_edge_witnesses_follow_semantic_entities_not_loop_order() {
    use haecceity::{
        geom,
        presentation::{self, linear},
    };
    let f = fixture("ap242/specify/nist_ctc_01_merge.step.gz");
    let mut edge_feet = 0;
    let mut reordered = 0;
    for def in &f.parts {
        let part = haecceity::step::read_part(f.doc.bytes(), def).unwrap();
        reordered += def
            .edges
            .iter()
            .enumerate()
            .filter(|(i, id)| part.edge_source(*i).is_none_or(|s| s.entity != **id))
            .count();
        // The merged fixture has no direct edge-to-edge linear requirements. Exercise
        // every semantic edge as an extension target on its real geometry, including
        // all 70 whose B-rep order differs; choose an independent second edge.
        let midpoint = |id: u64| {
            let i = (0..part.edges.len())
                .find(|&i| part.edge_source(i).is_some_and(|s| s.entity == id))
                .unwrap();
            part.edges[i]
                .curve
                .value(part.edges[i].curve.parameter(part.edges[i].midpoint()))
        };
        let mut p = {
            let mut built = PartPmi::default();
            built.features = (0..def.edges.len())
                .map(|i| Feature::Items(vec![Anchor::Edge(EdgeIndex(i))]))
                .collect();
            built
        };
        for (i, &id) in def.edges.iter().enumerate() {
            let a = midpoint(id);
            let j = def
                .edges
                .iter()
                .position(|&id| geom::dist(a, midpoint(id)) > 1e-6)
                .unwrap();
            p.dimensions.push({
                let mut built = Dimension::new(
                    DimensionKind::Location {
                        from: FeatureId(i),
                        to: FeatureId(j),
                        kind: LocationKind::LinearDistance,
                        path: None,
                        directed: false,
                        angle: None,
                    },
                    DimTolerance::None,
                );
                built.nominal = Some(mm(&geom::dist(a, midpoint(def.edges[j])).to_string()));
                built
            });
        }
        let measurements = linear::measurements(&part, def, &p);
        for (d, m) in p.dimensions.iter().zip(measurements) {
            let m = m.expect("every edge-anchored dimension must resolve");
            let features = match d.kind {
                DimensionKind::Location { from, to, .. } => [from, to],
                DimensionKind::Size { feature, .. } => [feature; 2],
                _ => panic!("unhandled variant"),
            };
            let drawn = linear::Ladder::new(part.bounds()).draw(&m, &presentation::dimension(d));
            for (i, feature) in features.into_iter().enumerate() {
                if matches!(&p.features[feature.0], Feature::Items(items) if items.iter().any(|a| matches!(a,Anchor::Edge(_))))
                {
                    let line = &drawn.placed.lines[i];
                    let v =
                        geom::unit(geom::sub(*line.last().unwrap(), line[line.len() - 2])).unwrap();
                    let foot = geom::sub(line[0], geom::scale(v, drawn.gap));
                    assert!(
                        measured_foot(&part, def, &p, feature, foot),
                        "semantic edge missed: {feature:?} {foot:?}"
                    );
                    edge_feet += 1;
                }
            }
        }
    }
    assert_eq!(
        reordered, 70,
        "the fixture must exercise reversed loop edge order"
    );
    assert_eq!(
        edge_feet, 636,
        "both extension feet on all 318 semantic edges"
    );
    println!("{edge_feet} semantic edge extension feet checked; {reordered} reordered edges");
}

#[cfg(feature = "presentation")]
#[test]
fn read_back_deviations_use_notation_numbers() {
    let f = spool();
    let mut p = {
        let mut built = PartPmi::default();
        built.features = vec![faces(&[0])];
        built
    };
    for (upper, lower) in [("1.", "-1."), ("0.5", "-1."), ("1.E-2", "0.")] {
        p.dimensions.push(size(
            0,
            "10.",
            DimTolerance::Deviations(bounds(upper, lower)),
        ));
    }
    let w = written(&f, &p);
    for (d, expected) in
        w.read.parts[0]
            .dimensions
            .iter()
            .zip(["⌀10 ±1.0", "⌀10 +0.5/-1.0", "⌀10 +1E-2/0"])
    {
        assert_eq!(haecceity::presentation::dimension(d).notation(), expected);
        assert!(
            w.added()
                .into_iter()
                .any(|id| w.names(id) == ["draughting_callout"]
                    && test_attribute(&w.doc, id, "representation_item", "name")
                        == Some(&Attribute::String(expected.into())))
        );
    }
}

#[cfg(feature = "presentation")]
#[test]
fn scope_symbols_survive_the_written_entity_graph() {
    use haecceity::{geom, presentation};
    let f = gap_spool();
    for (target, auxiliary, rings) in [
        (ToleranceTarget::Feature(FeatureId(1)), vec![], 1),
        (
            ToleranceTarget::Feature(FeatureId(0)),
            vec![AuxiliaryClassification::AllOver],
            2,
        ),
        (ToleranceTarget::WholePart, vec![], 2),
    ] {
        let mut p = {
            let mut built = PartPmi::default();
            built.features = vec![
                faces(&[0]),
                Feature::Group {
                    kind: GroupKind::AllAround,
                    members: vec![FeatureId(0)],
                },
            ];
            built
        };
        let mut t = tolerance(ToleranceKind::SurfaceProfile, target, "0.1");
        t.auxiliary = auxiliary;
        p.tolerances.push(t);
        let w = written(&f, &p);
        assert_verified(&f, &w, &p);
        assert!(new_violations(&f.doc, &w.doc).is_empty());
        let callout = w
            .added()
            .into_iter()
            .find(|&id| w.names(id) == ["draughting_callout"])
            .unwrap();
        let lines = graphic_lines(&w.doc, callout);
        let local = presentation::tolerance(&p.tolerances[0], &p);
        assert_eq!(lines.len(), local.polylines().len() + rings + 1);
        let leader = lines.last().unwrap();
        assert_eq!(leader.len(), 3);
        for ring in &lines[lines.len() - 1 - rings..lines.len() - 1] {
            assert_eq!(ring.len(), 33);
            assert_eq!(ring.first(), ring.last());
            let centre = geom::scale(geom::add(ring[0], ring[16]), 0.5);
            assert!(
                geom::dist(centre, leader[1]) < 2e-6,
                "ring centred on leader bend"
            );
        }
    }
}

/// SFA §6.3–6.5 counts geometric components, not the datum-establishment relation.
fn assert_composite_components(doc: &Document) {
    for id in doc.ids() {
        let composite = match doc.get(id) {
            Some(RawEntity::Simple { name, .. }) => express::is_a(name, "composite_shape_aspect"),
            Some(RawEntity::Complex { parts, .. }) => parts
                .iter()
                .any(|p| express::is_a(&p.name, "composite_shape_aspect")),
            _ => false,
        };
        if !composite {
            continue;
        }
        let components: BTreeSet<_> = doc.referrers(id).iter().copied().filter(|&r| {
            matches!(doc.get(r), Some(RawEntity::Simple { name, .. }) if name.eq_ignore_ascii_case("shape_aspect_relationship"))
                && test_attribute(doc, r, "shape_aspect_relationship", "relating_shape_aspect") == Some(&Attribute::EntityRef(id))
        }).filter_map(|r| {
            let Some(Attribute::EntityRef(member)) = test_attribute(doc, r, "shape_aspect_relationship", "related_shape_aspect") else { return None; };
            let datum = match doc.get(*member) {
                Some(RawEntity::Simple { name, .. }) => express::is_a(name, "datum"),
                Some(RawEntity::Complex { parts, .. }) => parts.iter().any(|p| express::is_a(&p.name, "datum")),
                _ => false,
            };
            (!datum).then_some(*member)
        }).collect();
        assert!(
            components.len() >= 2,
            "composite #{id} needs at least two geometric components, got {components:?}"
        );
    }
}

#[test]
fn all_written_goldens_have_at_least_two_components_per_composite() {
    // Current writer output is checked by written_files_are_the_writers_current_output;
    // reuse that export pass, rather than write every case a second time for this guard.
    for entry in std::fs::read_dir(write_dir()).unwrap() {
        let path = entry.unwrap().path();
        if path.to_string_lossy().ends_with(".step.gz") {
            assert_composite_components(&Document::parse(file_bytes(&path)).unwrap());
        }
    }
}

/// The measured semantic rules apply with and without graphical dimension writing.
#[test]
fn composite_features_and_locations_reuse_their_geometry_carriers() {
    for (name, count) in [("spindle", 2), ("plate", 3), ("corners-flatness", 3)] {
        let f = fixture(&format!("ap242/presentation-placement/{name}.step.gz"));
        let old = pmi::read(&f.doc, &f.parts).unwrap();
        let p = &old.parts[0];
        let w = written(&f, p);
        assert_verified(&f, &w, p);
        assert!(new_violations(&f.doc, &w.doc).is_empty());
        let is = |id, kind| w.names(id).iter().any(|n| express::is_a(n, kind));
        fn geometry(doc: &Document, id: u64, depth: usize, faces: &mut BTreeSet<u64>) {
            assert!(depth < 100, "cyclic composition");
            for &r in doc.referrers(id) {
                if test_attribute(doc, r, "item_identified_representation_usage", "definition")
                    == Some(&Attribute::EntityRef(id))
                    && matches!(doc.get(r),Some(RawEntity::Simple{name,..})if name.eq_ignore_ascii_case("geometric_item_specific_usage"))
                    && let Some(Attribute::EntityRef(face)) = test_attribute(
                        doc,
                        r,
                        "item_identified_representation_usage",
                        "identified_item",
                    )
                {
                    faces.insert(*face);
                }
                if matches!(doc.get(r),Some(RawEntity::Simple{name,..})if name.eq_ignore_ascii_case("shape_aspect_relationship"))
                    && test_attribute(doc, r, "shape_aspect_relationship", "relating_shape_aspect")
                        == Some(&Attribute::EntityRef(id))
                {
                    let Some(Attribute::EntityRef(m)) =
                        test_attribute(doc, r, "shape_aspect_relationship", "related_shape_aspect")
                    else {
                        panic!("component")
                    };
                    geometry(doc, *m, depth + 1, faces);
                }
            }
        }
        let mut composites = 0;
        let mut locations = 0;
        for id in w.added() {
            if is(id, "shape_aspect") {
                let mut face_set = BTreeSet::new();
                geometry(&w.doc, id, 0, &mut face_set);
                face_set.retain(|id| f.parts[0].faces.contains(id));
                if face_set.len() == 1 {
                    assert!(
                        !is(id, "composite_shape_aspect"),
                        "a single face cannot be composite: {}",
                        w.text(id)
                    );
                }
                if is(id, "datum_feature") && face_set.len() == 1 {
                    assert!(
                        !is(id, "composite_shape_aspect"),
                        "single-face datum must be plain: {}",
                        w.text(id)
                    );
                    assert!(
                        w.doc.referrers(id).iter().any(|&r| {
                            w.names(r) == ["geometric_item_specific_usage"]
                                && test_attribute(
                                    &w.doc,
                                    r,
                                    "item_identified_representation_usage",
                                    "definition",
                                ) == Some(&Attribute::EntityRef(id))
                        }),
                        "single-face datum needs its own face GISU: {}",
                        w.text(id)
                    );
                }
                if face_set.len() > 1 {
                    assert!(
                        is(id, "composite_shape_aspect"),
                        "{name}: multi-face {} must be composite",
                        w.text(id)
                    );
                    assert!(w.doc.referrers(id).iter().any(|&r| test_attribute(
                        &w.doc,
                        r,
                        "shape_aspect_relationship",
                        "relating_shape_aspect"
                    ) == Some(&Attribute::EntityRef(
                        id
                    ))));
                    composites += 1;
                }
            }
            if is(id, "dimensional_location") {
                locations += 1;
                for field in ["relating_shape_aspect", "related_shape_aspect"] {
                    let Some(Attribute::EntityRef(a)) =
                        test_attribute(&w.doc, id, "shape_aspect_relationship", field)
                    else {
                        panic!("location endpoint")
                    };
                    assert!(is(*a, "shape_aspect"));
                    let endpoint_geometry = common::pmi_usage::geometry(&w.doc, *a);
                    for datum in w.doc.ids().filter(|d| {
                        is(*d, "datum_feature") && !is(*d, "composite_group_shape_aspect")
                    }) {
                        if !endpoint_geometry.is_empty()
                            && (common::pmi_usage::neutral(&w.doc, *a) || is(*a, "datum_feature"))
                            && common::pmi_usage::geometry(&w.doc, datum) == endpoint_geometry
                        {
                            assert_eq!(
                                *a, datum,
                                "{name}: datum-face endpoint must be the datum feature"
                            );
                        }
                    }
                    assert_ne!(
                        test_attribute(&w.doc, *a, "shape_aspect", "name"),
                        Some(&Attribute::String("DIMENSION".into()))
                    );
                }
            }
        }
        assert!(
            composites > 0 && locations > 0,
            "sample must exercise both multi-face aspects and location endpoints"
        );
        assert_composite_components(&w.doc);
        assert_eq!(w.read.parts[0].datums.len(), count);
        sample_datums_and_frames(&w.doc, &w.read, &f.parts[0]);
        #[cfg(feature = "presentation")]
        assert_frames_and_diameters_clear(&w.doc);
    }
}

#[test]
fn a_multi_face_area_target_is_composite_with_per_face_usages() {
    let f = gap_spool();
    let p = {
        let mut built = PartPmi::default();
        built.features = vec![faces(&[0, 1])];
        built.datum_targets =
            vec![DatumTarget::new(1, TargetShape::Area(FeatureId(0)), None, None, None).unwrap()];
        built.datums = vec![Datum::new(label("A"), None, vec![DatumTargetId(0)]).unwrap()];
        built
    };
    let w = written(&f, &p);
    assert_verified(&f, &w, &p);
    // The existing CAx-IF datum_target.WR5 conflict is reported for any area
    // target; combining it with CSA must add no further schema/rule finding.
    let findings = new_violations(&f.doc, &w.doc);
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert!(findings[0].contains("datum_target.WR5"), "{findings:?}");
    let target = w
        .added()
        .into_iter()
        .find(|&id| w.names(id).iter().any(|n| express::is_a(n, "datum_target")))
        .unwrap();
    assert!(
        w.names(target)
            .iter()
            .any(|n| express::is_a(n, "composite_shape_aspect"))
    );
    let components: Vec<_> = w
        .doc
        .referrers(target)
        .iter()
        .copied()
        .filter(|&id| {
            test_attribute(
                &w.doc,
                id,
                "shape_aspect_relationship",
                "relating_shape_aspect",
            ) == Some(&Attribute::EntityRef(target))
                && test_attribute(&w.doc, id, "shape_aspect_relationship", "name")
                    == Some(&Attribute::String(String::new()))
        })
        .collect();
    // Two geometry components, plus the relationship establishing the datum.
    assert_eq!(components.len(), 3);
    assert_eq!(
        w.added()
            .into_iter()
            .filter(|&id| w.names(id) == ["geometric_item_specific_usage"])
            .count(),
        2
    );
}

#[test]
fn a_location_on_a_datum_group_shares_its_datum_members_geometry_once() {
    let f = spool();
    let mut d = size(0, "10.", DimTolerance::Basic);
    d.kind = DimensionKind::Location {
        from: FeatureId(2),
        to: FeatureId(3),
        kind: LocationKind::LinearDistance,
        path: None,
        directed: false,
        angle: None,
    };
    let p = {
        let mut built = PartPmi::default();
        built.features = vec![
            faces(&[0]),
            faces(&[1]),
            Feature::Group {
                members: vec![FeatureId(0), FeatureId(1)],
                kind: GroupKind::PatternOfFeatures,
            },
            faces(&[2]),
        ];
        built.datums = vec![datum("A", 0), datum("B", 1), datum("C", 2)];
        built.dimensions = vec![d];
        built
    };
    let w = written(&f, &p);
    assert_verified(&f, &w, &p);
    assert!(new_violations(&f.doc, &w.doc).is_empty());
    let loc = root(
        &w.doc,
        &w.read.provenance.parts[0].dimensions[0],
        &["dimensional_location"],
    );
    let from = common::pmi_usage::reference(
        &w.doc,
        loc,
        "shape_aspect_relationship",
        "relating_shape_aspect",
    )
    .unwrap();
    assert!(common::pmi_usage::is_a(&w.doc, from, "datum_feature"));
    assert_eq!(
        common::pmi_usage::geometry(&w.doc, from),
        [f.parts[0].faces[0], f.parts[0].faces[1]]
            .into_iter()
            .collect()
    );
    let to = common::pmi_usage::reference(
        &w.doc,
        loc,
        "shape_aspect_relationship",
        "related_shape_aspect",
    )
    .unwrap();
    assert!(common::pmi_usage::neutral(&w.doc, to));
    assert!(!common::pmi_usage::is_a(&w.doc, to, "datum_feature"));
    assert_eq!(
        common::pmi_usage::geometry(&w.doc, to),
        [f.parts[0].faces[2]].into_iter().collect()
    );
    assert!(
        w.doc
            .referrers(to)
            .iter()
            .any(|r| common::pmi_usage::reference(
                &w.doc,
                *r,
                "item_identified_representation_usage",
                "definition"
            ) == Some(to))
    );
    assert!(common::pmi_usage::violations(&w.doc).is_empty());
}

#[test]
fn add_locations_reuse_foreign_datum_features_directly() {
    let f = fixture("ap242/presentation-placement/spindle.step.gz");
    let before = pmi::read(&f.doc, &f.parts).unwrap();
    let p = &before.parts[0];
    let b = p
        .datums
        .iter()
        .find(|d| d.label().as_str() == "B")
        .unwrap()
        .feature()
        .unwrap();
    let d = p
        .dimensions
        .iter()
        .find(|d| matches!(d.kind, DimensionKind::Location { from, .. } if from == b))
        .unwrap()
        .clone();
    let addition = {
        let mut built = PartPmi::default();
        built.features = p.features.clone();
        built.datums = p.datums.clone();
        built.dimensions = vec![d];
        built
    };
    let w = write(&f, &[(PartId(0), addition.clone())], Mode::Add).unwrap();
    assert_verified_as(&f, &w, &addition, Mode::Add);
    for id in f.doc.ids() {
        assert_eq!(
            &f.doc.bytes()[f.doc.span(id).unwrap()],
            &w.doc.bytes()[w.doc.span(id).unwrap()],
            "foreign entity #{id} changed"
        );
    }
    assert_eq!(f.doc.file_schema(), w.doc.file_schema());
    assert!(new_violations(&f.doc, &w.doc).is_empty());
    let loc = w
        .added()
        .into_iter()
        .find(|&id| w.names(id) == ["dimensional_location"])
        .unwrap();
    let Some(Attribute::EntityRef(a)) = test_attribute(
        &w.doc,
        loc,
        "shape_aspect_relationship",
        "relating_shape_aspect",
    ) else {
        panic!("endpoint")
    };
    assert!(
        w.names(*a)
            .iter()
            .any(|n| express::is_a(n, "datum_feature"))
    );
    assert!(
        *a <= f.doc.max_id(),
        "the location must reference the kept datum"
    );
    let components: Vec<_> = w
        .doc
        .referrers(*a)
        .iter()
        .copied()
        .filter(|&r| {
            w.names(r) == ["shape_aspect_relationship"]
                && test_attribute(
                    &w.doc,
                    r,
                    "shape_aspect_relationship",
                    "relating_shape_aspect",
                ) == Some(&Attribute::EntityRef(*a))
        })
        .filter(|&r| {
            common::pmi_usage::reference(
                &w.doc,
                r,
                "shape_aspect_relationship",
                "related_shape_aspect",
            )
            .is_some_and(|member| !common::pmi_usage::is_a(&w.doc, member, "datum"))
        })
        .collect();
    assert_eq!(components.len(), 2, "reuse both original face carriers");
}

#[cfg(feature = "presentation")]
fn settings_pmi() -> PartPmi {
    let note = |kind: &str, text: &str, index| {
        let mut built = AttributeSet::default();
        built.name = "semantic text".into();
        built.items = vec![
            (kind.into(), AttributeValue::Text(text.into())),
            ("note index".into(), AttributeValue::Integer(index)),
        ];
        built
    };
    {
        let mut built = PartPmi::default();
        built.features = vec![faces(&[0])];
        built.datums = vec![datum("A", 0)];
        built.material = Some(Material::new("6082-T6".into()));
        built.general = vec![GeneralTolerance::Class {
            text: "ISO 2768-m".into(),
            standard: Some(pmi::standards::Iso2768::recognise("ISO 2768-m").unwrap()),
        }];
        built.surface_textures = textures(Some(FeatureId(0)));
        built.attributes = vec![
            note("general note", "Second note", 2),
            note("heat treatment", "T6", 0),
            note("surface treatment", "Anodise black", 0),
            note("edge condition", "Break sharp edges 0.2 max", 0),
            note("general note", "First note", 1),
        ];
        built
    }
}

#[cfg(feature = "presentation")]
#[test]
fn written_settings_have_one_notes_block_and_face_texture_symbols_with_valid_links() {
    use haecceity::{geom, presentation};
    let f = gap_spool();
    let p = settings_pmi();
    let w = written(&f, &p);
    assert_verified(&f, &w, &p);
    assert_reads_back(&w, PartId(0), &p);
    assert!(new_violations(&f.doc, &w.doc).is_empty());
    let callouts: Vec<_> = w
        .added()
        .into_iter()
        .filter(|&id| w.names(id) == ["draughting_callout"])
        .collect();
    assert_eq!(callouts.len(), 3, "datum, face texture, general notes");
    let note = *callouts
        .iter()
        .find(|&&id| {
            test_attribute(&w.doc, id, "representation_item", "name")
                == Some(&Attribute::String("General notes".into()))
        })
        .unwrap();
    let expected = presentation::notes::notes_block(&presentation::notes::general_notes(&p));
    assert_general_notes_names(&w.doc, note, &expected);
    let occurrences = refs_of(&w.doc, note);
    assert_eq!(
        occurrences.len(),
        8,
        "one occurrence per property; header shares the first"
    );
    let rows = presentation::notes::general_notes(&p);
    let block = presentation::notes::notes_block(&rows);
    let provenance = &w.read.provenance.parts[0];
    let source_property = |source| {
        use presentation::notes::Source;
        let ids = match source {
            Source::Material => &provenance.material,
            Source::General(i) => &provenance.general[i],
            Source::Texture(i) => &provenance.surface_textures[i],
            Source::Note(i) => &provenance.notes[i],
            Source::Attribute(i) => {
                assert_eq!(w.read.parts[0].attributes[i].items, p.attributes[i].items);
                &provenance.attributes[i]
            }
            other => panic!("unhandled note source {other:?}"),
        };
        root(&w.doc, ids, &["property_definition"])
    };
    let (origin, normal, along) = annotation_basis(&w.doc, note);
    let up = geom::cross(normal, along);
    let physical = haecceity::step::read_part(f.doc.bytes(), &f.parts[0]).unwrap();
    let scale = presentation::placement::text_height(physical.bounds().max_extent()) / 3.;
    let mut properties = BTreeSet::new();
    for occurrence in occurrences {
        let set = *refs_of(&w.doc, occurrence).last().unwrap();
        assert_eq!(
            test_attribute(&w.doc, set, "representation_item", "name"),
            Some(&Attribute::String("note".into()))
        );
        // Each property links its own occurrence, keeping IIRU UR1 and UR2 satisfied.
        let links: Vec<_> = w
            .added()
            .into_iter()
            .filter(|&id| {
                w.names(id) == ["draughting_model_item_association"]
                    && refs_of(&w.doc, id).last() == Some(&occurrence)
            })
            .collect();
        assert_eq!(links.len(), 1);
        let ids = refs_of(&w.doc, links[0]);
        assert_eq!(w.names(ids[0]), ["property_definition"]);
        assert_eq!(w.names(ids[1]), ["draughting_model"]);
        assert_eq!(
            test_attribute(
                &w.doc,
                links[0],
                "item_identified_representation_usage",
                "name"
            ),
            Some(&Attribute::String(
                "PMI representation to presentation link".into()
            ))
        );
        let source = rows
            .iter()
            .map(|r| r.source)
            .find(|&source| source_property(source) == ids[0])
            .expect("link to a stated property");
        let mut expected_lines = Vec::new();
        for (i, text) in block.letters.iter().enumerate() {
            if rows[i.saturating_sub(1)].source != source {
                continue;
            }
            expected_lines.extend(
                presentation::font()
                    .text(&text.text, text.size)
                    .lines
                    .into_iter()
                    .map(|line| {
                        line.into_iter()
                            .map(|q| {
                                geom::add(
                                    origin,
                                    geom::add(
                                        geom::scale(along, (q[0] + text.at[0]) * scale),
                                        geom::scale(up, (q[1] + text.at[1]) * scale),
                                    ),
                                )
                            })
                            .collect::<Vec<_>>()
                    }),
            );
        }
        let actual_lines = occurrence_lines(&w.doc, occurrence);
        assert_eq!(
            actual_lines.len(),
            expected_lines.len(),
            "strokes for {source:?}"
        );
        for (actual, expected) in actual_lines.iter().zip(expected_lines) {
            assert_eq!(actual.len(), expected.len());
            assert!(
                actual
                    .iter()
                    .zip(expected)
                    .all(|(a, b)| geom::dist(*a, b) < 1e-9),
                "the drawn row must state its associated property {source:?}"
            );
        }
        properties.insert(ids[0]);
    }
    assert_eq!(properties.len(), 8);
    // Notes form a compact column beside the part in their front plane.
    assert_notes_clear(&w.doc);
    let texture = *callouts
        .iter()
        .find(|&&id| w.text(id).contains("Ra 0.8 Rz 4"))
        .unwrap();
    let links: Vec<_> = w
        .added()
        .into_iter()
        .filter(|&id| {
            w.names(id)[0].starts_with("draughting_model_item_association")
                && refs_of(&w.doc, id).get(2) == Some(&texture)
        })
        .collect();
    assert_eq!(links.len(), 1);
    let ids = refs_of(&w.doc, links[0]);
    assert_eq!(w.names(ids[0]), ["property_definition"]);
    assert_eq!(
        test_attribute(
            &w.doc,
            links[0],
            "item_identified_representation_usage",
            "name"
        ),
        Some(&Attribute::String(
            "PMI representation to presentation link".into()
        ))
    );
    assert_texture_tip(&w.doc, &p, &f.parts[0], texture, FeatureId(0));
    let set = *refs_of(&w.doc, refs_of(&w.doc, texture)[0]).last().unwrap();
    assert_eq!(
        test_attribute(&w.doc, set, "representation_item", "name"),
        Some(&Attribute::String("surface roughness".into()))
    );
}

#[cfg(feature = "presentation")]
#[test]
fn absent_settings_add_no_notes_and_append_does_not_restate_foreign_settings() {
    let f = gap_spool();
    let original = written(&f, &settings_pmi());
    let carried = open_bytes(original.doc.bytes().to_vec());
    let no_settings = PartPmi::default();
    let unchanged = write(&carried, &[(PartId(0), no_settings)], Mode::Add).unwrap();
    assert_eq!(unchanged.doc.bytes(), carried.doc.bytes());
    let new = {
        let mut built = PartPmi::default();
        built.attributes = vec![{
            let mut built = AttributeSet::default();
            built.name = "semantic text".into();
            built.items = vec![(
                "general note".into(),
                AttributeValue::Text("Added only".into()),
            )];
            built
        }];
        built
    };
    let w = write(&carried, &[(PartId(0), new.clone())], Mode::Add).unwrap();
    assert_verified_as(&carried, &w, &new, Mode::Add);
    assert_notes_add_preserves_other_bytes(
        &carried.doc,
        &views_but_callouts(&original.read.saved_views)[0],
        &w,
    );
    assert_notes_clear(&w.doc);
    let new_notes: Vec<_> = w
        .added()
        .into_iter()
        .filter(|&id| w.names(id) == ["draughting_callout"])
        .collect();
    assert_eq!(new_notes.len(), 1);
    let expected = haecceity::presentation::notes::notes_block(
        &haecceity::presentation::notes::general_notes(&new),
    );
    assert_general_notes_names(&w.doc, new_notes[0], &expected);
    let blank = written(&f, &PartPmi::default());
    assert!(
        blank
            .added()
            .iter()
            .all(|&id| blank.names(id) != ["draughting_callout"])
    );
}

/// #516: NX writes its "between" symbol as `<#h>` (NIST FTC-08's `L1<#h>L2`). The feature
/// note's callout draws the symbol; the semantic text keeps the source's string.
#[cfg(feature = "presentation")]
#[test]
fn feature_note_draws_nx_between_markup_as_the_symbol() {
    let f = gap_spool();
    let p = {
        let mut built = PartPmi::default();
        built.features = vec![faces(&[0])];
        built.attributes = vec![{
            let mut built = AttributeSet::default();
            built.name = "semantic text".into();
            built.on = Some(NoteOwner::Feature(FeatureId(0)));
            built.items = vec![(String::new(), AttributeValue::Text("L1<#h>L2".into()))];
            built
        }];
        built
    };
    let w = written(&f, &p);
    let names: Vec<_> = w
        .added()
        .into_iter()
        .filter(|&id| w.names(id) == ["draughting_callout"])
        .filter_map(|id| test_attribute(&w.doc, id, "representation_item", "name").cloned())
        .collect();
    assert_eq!(names, [Attribute::String("L1\u{2194}L2".into())]);
    let text = String::from_utf8_lossy(w.doc.bytes());
    assert!(text.contains("DESCRIPTIVE_REPRESENTATION_ITEM('','L1<#h>L2')"));
    assert_eq!(
        text.matches("<#h>").count(),
        1,
        "only the semantic text keeps the markup"
    );
}

// Names follow Table 18; check the complete wording in the actual drawn strokes.
#[cfg(feature = "presentation")]
fn assert_general_notes_names(
    doc: &Document,
    callout: u64,
    expected: &haecceity::presentation::Callout,
) {
    use haecceity::geom;
    let assert_title = |id| {
        assert_eq!(
            test_attribute(doc, id, "representation_item", "name"),
            Some(&Attribute::String("General notes".into()))
        )
    };
    assert_title(callout);
    let plane = doc
        .ids()
        .find(|&id| {
            matches!(doc.get(id),
        Some(RawEntity::Simple{name,..}) if name.eq_ignore_ascii_case("annotation_plane"))
                && refs_of(doc, id).contains(&callout)
        })
        .unwrap();
    assert_title(plane);
    assert_title(refs_of(doc, plane)[1]);
    let occurrences = refs_of(doc, callout);
    assert!(!occurrences.is_empty());
    for occurrence in occurrences {
        assert_title(occurrence);
        let set = *refs_of(doc, occurrence).last().unwrap();
        assert_eq!(
            test_attribute(doc, set, "representation_item", "name"),
            Some(&Attribute::String("note".into()))
        );
        let curves = refs_of(doc, set);
        assert_eq!(curves.len(), 1);
        assert_eq!(
            test_attribute(doc, curves[0], "representation_item", "name"),
            Some(&Attribute::String("note".into()))
        );
        assert!(!occurrence_lines(doc, occurrence).is_empty());
    }
    let (origin, normal, along) = annotation_basis(doc, callout);
    let up = geom::cross(normal, along);
    let mut actual: Vec<Vec<[f64; 2]>> = graphic_lines(doc, callout)
        .into_iter()
        .map(|line| {
            line.into_iter()
                .map(|p| {
                    let q = geom::sub(p, origin);
                    [geom::dot(q, along), geom::dot(q, up)]
                })
                .collect()
        })
        .collect();
    let expected = expected.polylines();
    let width = |lines: &[Vec<[f64; 2]>]| {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for p in lines.iter().flatten() {
            lo = lo.min(p[0]);
            hi = hi.max(p[0]);
        }
        hi - lo
    };
    // The model sets text height. Fit that one scale; preserve all authored
    // glyphs, positions, stroke vertices and the annotation-plane origin.
    let scale = width(&actual) / width(&expected);
    assert!(scale.is_finite() && scale > 0.);
    assert_eq!(actual.len(), expected.len(), "complete notes-block ink");
    for line in expected {
        let index = actual
            .iter()
            .position(|candidate| {
                candidate.len() == line.len()
                    && candidate.iter().zip(&line).all(|(a, b)| {
                        (a[0] - b[0] * scale).abs() < 1e-8 * scale.max(1.)
                            && (a[1] - b[1] * scale).abs() < 1e-8 * scale.max(1.)
                    })
            })
            .expect("each expected note stroke must be drawn in its authored position");
        actual.swap_remove(index);
    }
    assert!(actual.is_empty());
}

#[cfg(feature = "presentation")]
fn assert_notes_clear(doc: &Document) {
    use haecceity::{geom, presentation::placement};
    // Keep the part-relative column, but test actual strokes and the new small
    // clearance. Whole block bounds need not have two capital heights between
    // them: their unused space is allowed to overlap.
    let defs = read_part_definitions(doc.bytes()).unwrap();
    let part = haecceity::step::read_part(doc.bytes(), &defs[0]).unwrap();
    let bounds = part.bounds();
    let gap = 2. * placement::text_height(bounds.max_extent());
    let mut notes: Vec<Vec<Vec<[f64; 3]>>> = Vec::new();
    for id in doc.ids().filter(|&id| {
        test_attribute(doc, id, "representation_item", "name")
            == Some(&Attribute::String("General notes".into()))
            && matches!(doc.get(id), Some(RawEntity::Simple { name, .. }) if name.eq_ignore_ascii_case("draughting_callout"))
    }) {
        let lines = graphic_lines(doc, id);
        let mut ink = geom::Bounds::empty();
        for &p in lines.iter().flatten() { ink.add(p); }
        assert!((ink.min[0] - bounds.max[0] - gap).abs() < 1e-6);
        assert!(ink.max[2] <= bounds.min[2] - gap + 1e-6);
        assert!((ink.min[1] - bounds.centre()[1]).abs() < 1e-6);
        for other in &notes {
            for view in haecceity::presentation::linear::VIEWS.into_iter().filter(|v| v[1].abs() > 1e-8) {
                assert!(!common::ink::within_clearance(&lines, other, view, 0.05 * gap - 1e-6), "notes ink must retain clearance in {view:?}");
            }
        }
        notes.push(lines);
    }
}

#[cfg(feature = "presentation")]
#[test]
fn full_notes_and_face_finishes_clear_the_three_sample_parts_without_moving_dimensions() {
    use haecceity::presentation;
    for name in ["spindle", "plate", "corners-flatness"] {
        let f = fixture(&format!("ap242/presentation-placement/{name}.step.gz"));
        let read = pmi::read(&f.doc, &f.parts).unwrap();
        let mut p = read.parts[0].clone();
        let settings = settings_pmi();
        p.material = settings.material;
        p.general = settings.general;
        p.attributes = settings.attributes;
        let mut textures = settings.surface_textures;
        let feature = p.datums[0].feature().unwrap();
        textures[1].on = Some(feature);
        p.surface_textures = textures;
        let w = written(&f, &p);
        assert_verified(&f, &w, &p);
        assert_reads_back(&w, PartId(0), &p);
        assert!(new_violations(&f.doc, &w.doc).is_empty());
        let blocks: Vec<_> = w
            .added()
            .into_iter()
            .filter(|&id| {
                w.names(id) == ["draughting_callout"]
                    && test_attribute(&w.doc, id, "representation_item", "name")
                        == Some(&Attribute::String("General notes".into()))
            })
            .collect();
        assert_eq!(blocks.len(), 1, "{name}: one complete notes block");
        let expected = presentation::notes::notes_block(&presentation::notes::general_notes(&p));
        assert_general_notes_names(&w.doc, blocks[0], &expected);
        assert_notes_clear(&w.doc);
        sample_linear_dimensions(&w.doc, &w.read, &f.parts[0]);
        sample_datums_and_frames(&w.doc, &w.read, &f.parts[0]);
        assert_frames_and_diameters_clear(&w.doc);
        let textures: Vec<_> = w
            .added()
            .into_iter()
            .filter(|&id| {
                w.names(id) == ["draughting_callout"]
                    && test_attribute(&w.doc, id, "representation_item", "name")
                        == Some(&Attribute::String("Ra 0.8 Rz 4".into()))
            })
            .collect();
        assert_eq!(textures.len(), 1, "{name}: one surface texture symbol");
        assert_texture_tip(&w.doc, &p, &f.parts[0], textures[0], feature);
    }
}

#[cfg(feature = "presentation")]
fn assert_texture_tip(
    doc: &Document,
    p: &PartPmi,
    def: &PartDefinition,
    callout: u64,
    feature: FeatureId,
) {
    use haecceity::{geom, presentation};
    let part = haecceity::step::read_part(doc.bytes(), def).unwrap();
    let (_, _, face) = presentation::placement::feature_site(&part, p, feature).unwrap();
    let lines = graphic_lines(doc, callout);
    let tip = lines[0][1];
    assert_eq!(tip, lines[1][0], "both ISO legs meet on the face");
    let surface = &part.faces[face].surface;
    let (u, v) = surface.parameters(tip, None).unwrap();
    assert!(geom::dist(surface.value(u, v), tip) < 2e-6);
    let (u0, u1, v0, v1) = part.uv_bounds(face).unwrap();
    let du = (u1 - u0).abs().max(1e-6) * 1e-5;
    let dv = (v1 - v0).abs().max(1e-6) * 1e-5;
    assert!(
        [(u, v), (u - du, v), (u + du, v), (u, v - dv), (u, v + dv)]
            .iter()
            .all(|&(u, v)| part.domain(face).unwrap().contains(u, v)),
        "ISO symbol tip is strictly inside the semantic face"
    );
    let normal = geom::scale(
        surface.normal(u, v).unwrap(),
        if part.faces[face].reversed { -1. } else { 1. },
    );
    let (origin, plane_normal, along) = annotation_basis(doc, callout);
    assert!(
        geom::dist(origin, tip) < 1e-9,
        "annotation plane is anchored at the symbol tip"
    );
    assert!(geom::dot(normal, plane_normal).abs() < 1e-6);
    assert!(
        geom::dot(normal, geom::cross(plane_normal, along)) > 1. - 1e-6,
        "symbol rises outward from the face"
    );
}

// Native STEP may renumber support aspects and reorder properties without changing meaning.
#[test]
fn differences_accept_native_feature_aliases_and_attribute_canonicalization() {
    let p = {
        let mut built = PartPmi::default();
        built.features = vec![
            Feature::Items(vec![Anchor::Face(FaceIndex(0))]),
            Feature::Items(vec![Anchor::Face(FaceIndex(1))]),
        ];
        built.attributes = vec![
            {
                let mut built = AttributeSet::default();
                built.name = "a".into();
                built.on = Some(NoteOwner::Feature(FeatureId(0)));
                built.items = vec![("value".into(), AttributeValue::Text("x".into()))];
                built
            },
            {
                let mut built = AttributeSet::default();
                built.name = "b".into();
                built.on = Some(NoteOwner::Feature(FeatureId(1)));
                built.items = vec![("value".into(), AttributeValue::Text("y".into()))];
                built
            },
        ];
        built
    };
    let mut canonicalized = p.clone();
    canonicalized.features.swap(0, 1);
    canonicalized.attributes[0].on = Some(NoteOwner::Feature(FeatureId(1)));
    canonicalized.attributes[1].on = Some(NoteOwner::Feature(FeatureId(0)));
    canonicalized.attributes.swap(0, 1);
    canonicalized.attributes[0].description = Some("user defined attribute".into());
    // Equal-content support aliases are also accepted by the original comparator.
    canonicalized
        .features
        .push(canonicalized.features[1].clone());
    canonicalized.attributes[1].on = Some(NoteOwner::Feature(FeatureId(2)));
    assert!(differences(&p, &canonicalized).is_empty());
    assert!(differences_as_stated(&p, &canonicalized).is_empty());
    #[cfg(feature = "json-import")]
    assert!(!haecceity::json::identity_differences(&p, &canonicalized).is_empty());
}

#[cfg(feature = "presentation")]
#[test]
fn blank_notes_emit_no_empty_curves_and_keep_row_spacing() {
    use haecceity::presentation::notes;
    let f = gap_spool();
    let mut p = PartPmi::default();
    for (i, text) in ["First", "", " \t ", "Middle\n\n \t\nLast\n", "End"]
        .iter()
        .enumerate()
    {
        p.attributes.push({
            let mut built = AttributeSet::default();
            built.name = "semantic text".into();
            built.items = vec![
                ("general note".into(), AttributeValue::Text((*text).into())),
                ("note index".into(), AttributeValue::Integer(i as i64 + 1)),
            ];
            built
        });
    }
    let block = notes::notes_block(&notes::general_notes(&p));
    assert_eq!(block.letters.len(), 6);
    assert!(block.letters[1].at[1] - block.letters[4].at[1] > 3. * 4.8);
    let w = written(&f, &p);
    assert_verified(&f, &w, &p);
    assert_reads_back(&w, PartId(0), &p);
    assert!(new_violations(&f.doc, &w.doc).is_empty());
    let mut curves = 0;
    for id in w
        .added()
        .into_iter()
        .filter(|&id| w.names(id) == ["tessellated_curve_set"])
    {
        curves += 1;
        let Some(Attribute::List(strips)) =
            test_attribute(&w.doc, id, "tessellated_curve_set", "line_strips")
        else {
            panic!("strips")
        };
        assert!(!strips.is_empty(), "curve #{id}");
        assert!(
            strips
                .iter()
                .all(|s| matches!(s, Attribute::List(points) if points.len() >= 2))
        );
    }
    assert_eq!(
        curves, 3,
        "blank requirements have no tessellated occurrences"
    );
}

#[cfg(feature = "presentation")]
fn assert_frames_and_diameters_clear(doc: &Document) {
    use haecceity::{geom, presentation::linear};
    let mut ink = Vec::new();
    for id in doc.ids().filter(|&id| matches!(doc.get(id), Some(RawEntity::Simple { name, .. }) if name.eq_ignore_ascii_case("draughting_callout"))) {
        let occurrence = refs_of(doc, id)[0];
        let set = *refs_of(doc, occurrence).last().unwrap();
        let Some(Attribute::String(kind)) = test_attribute(doc, set, "representation_item", "name") else { panic!("kind") };
        if matches!(kind.as_str(), "linear dimension" | "datum" | "note" | "surface roughness") { continue; }
        let mut lines = graphic_lines(doc, id);
        let leader = lines.pop().unwrap();
        let (_, normal, along) = annotation_basis(doc, id);
        let up = geom::cross(normal, along);
        let interval = |axis| lines.iter().flatten().map(|p| geom::dot(*p, axis)).fold([f64::INFINITY, f64::NEG_INFINITY], |r, t| [r[0].min(t), r[1].max(t)]);
        let x = interval(along); let y = interval(up);
        // Independent oriented ink rectangle from serialized strokes, not layout metadata.
        let depth = geom::dot(lines[0][0], normal);
        let polygon: Vec<_> = [(x[0], y[0]), (x[1], y[0]), (x[1], y[1]), (x[0], y[1])].into_iter().map(|(x,y)| geom::add(geom::scale(normal, depth), geom::add(geom::scale(along, x), geom::scale(up, y)))).collect();
        ink.push((id, polygon, leader, normal, lines));
    }
    fn clearance(polygon: &[geom::V3], other: &[geom::V3], view: geom::V3) -> f64 {
        let mut clearance = linear::projected_clearance(polygon, other, view);
        let n = geom::unit(view).unwrap();
        for axis in [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]] {
            let Some(axis) = geom::unit(geom::sub(axis, geom::scale(n, geom::dot(axis, n)))) else {
                continue;
            };
            let interval = |p: &[geom::V3]| {
                p.iter()
                    .map(|p| geom::dot(*p, axis))
                    .fold([f64::INFINITY, f64::NEG_INFINITY], |r, t| {
                        [r[0].min(t), r[1].max(t)]
                    })
            };
            let x = interval(polygon);
            let y = interval(other);
            clearance = clearance.max((x[0] - y[1]).max(y[0] - x[1]));
        }
        clearance
    }
    let mut worst = (f64::INFINITY, 0, 0, [0.; 3]);
    for (i, (a, polygon, leader, normal, strokes)) in ink.iter().enumerate() {
        for (b, other, other_leader, other_normal, other_strokes) in &ink[..i] {
            for view in linear::VIEWS {
                // Proper crossings of actual ink, including both leaders, in every
                // view. Collinear collapsed edge-on strokes and shared attachment
                // endpoints are not transverse crossings.
                let n = geom::unit(view).unwrap();
                for x in strokes
                    .iter()
                    .chain(std::iter::once(leader))
                    .flat_map(|l| l.windows(2))
                {
                    for y in other_strokes
                        .iter()
                        .chain(std::iter::once(other_leader))
                        .flat_map(|l| l.windows(2))
                    {
                        let dx = geom::sub(x[1], x[0]);
                        let dy = geom::sub(y[1], y[0]);
                        let delta = geom::sub(y[0], x[0]);
                        let cross = |u, v| geom::dot(n, geom::cross(u, v));
                        let den = cross(dx, dy);
                        if den.abs() < 1e-10 {
                            continue;
                        }
                        let t = cross(delta, dy) / den;
                        let u = cross(delta, dx) / den;
                        assert!(
                            !(t > 1e-7 && t < 1. - 1e-7 && u > 1e-7 && u < 1. - 1e-7),
                            "frame/diameter crossing #{a} / #{b}, view {view:?}, {x:?} / {y:?}"
                        );
                    }
                }
                if geom::dot(*normal, view).abs() < 1e-8
                    || geom::dot(*other_normal, view).abs() < 1e-8
                {
                    continue;
                }
                for (x, y) in std::iter::once((polygon.as_slice(), other.as_slice()))
                    .chain(other_leader.windows(2).map(|l| (polygon.as_slice(), l)))
                    .chain(leader.windows(2).map(|l| (l, other.as_slice())))
                {
                    let gap = clearance(x, y, view);
                    assert!(
                        gap > 1e-8,
                        "frame/diameter #{a} / #{b} view {view:?}: {gap}, {x:?} / {y:?}"
                    );
                    if gap < worst.0 {
                        worst = (gap, *a, *b, view);
                    }
                }
            }
        }
    }
    println!(
        "frame/diameter clearance {:.9} mm, #{} / #{}, view {:?}",
        worst.0, worst.1, worst.2, worst.3
    );
}

#[test]
fn invalid_density_units_report_the_dimensional_reason_and_old_grams_still_read() {
    let raw = include_bytes!("fixtures/q142/invalid-density.step.gz");
    let mut bytes = vec![];
    flate2::read::GzDecoder::new(&raw[..])
        .read_to_end(&mut bytes)
        .unwrap();
    let invalid = String::from_utf8(bytes.clone())
        .unwrap()
        .replace("(#505,3.)", "(#505,4.)");
    let f = open_bytes(invalid.into_bytes());
    let read = pmi::read(&f.doc, &f.parts).unwrap();
    assert!(read.parts[0].material.as_ref().unwrap().density.is_none());
    assert!(
        read.findings
            .iter()
            .any(|f| f.detail.contains("not mass / length cubed"))
    );
    let text = String::from_utf8(bytes)
        .unwrap()
        .replace("(#505,3.)", "(#505,1.)")
        .replace("(#506,2.)", "(#506,-3.)");
    let f = open_bytes(text.into_bytes());
    let read = pmi::read(&f.doc, &f.parts).unwrap();
    let density = read.parts[0]
        .material
        .as_ref()
        .unwrap()
        .density
        .as_ref()
        .unwrap();
    assert_eq!(
        density.unit,
        vec![
            ("gram".into(), dec("1.")),
            ("centimetre".into(), dec("-3."))
        ]
    );
    let written = write(&f, &[(PartId(0), read.parts[0].clone())], Mode::Replace).unwrap();
    let text = String::from_utf8_lossy(written.doc.bytes());
    assert!(text.contains("CONVERSION_BASED_UNIT('gram',"));
    assert!(text.contains("SI_UNIT(.KILO.,.GRAM.)"));
    assert_eq!(written.read.parts[0].material, read.parts[0].material);
    let custom = text.replace(
        "CONVERSION_BASED_UNIT('gram',",
        "CONVERSION_BASED_UNIT('custom mass',",
    );
    let custom = open_bytes(custom.into_bytes());
    let read = pmi::read(&custom.doc, &custom.parts).unwrap();
    assert_eq!(
        read.parts[0]
            .material
            .as_ref()
            .unwrap()
            .density
            .as_ref()
            .unwrap()
            .unit[0]
            .0,
        "custom mass"
    );
    assert!(
        !read
            .findings
            .iter()
            .any(|f| f.detail.contains("not mass / length cubed"))
    );
}

/// #142 Round 4: the actual OCCT 8 producer file has both the hard-coded
/// mass^3/length^2 bug and an untyped REAL select. Neither is used by the written density.
#[test]
fn occt_density_plate_reads_with_findings_and_writes_practice_form() {
    let raw = include_bytes!("fixtures/q142/occt-density-plate.step.gz");
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(&raw[..])
        .read_to_end(&mut bytes)
        .unwrap();
    let f = open_bytes(bytes);
    let read = pmi::read(&f.doc, &f.parts).unwrap();
    let p = &read.parts[0];
    let material = p.material.as_ref().unwrap();
    assert_eq!(material.id, "Alu_G6061_T6");
    assert_eq!(
        material.density,
        Some(Density::new(
            dec("2.7"),
            vec![
                ("gram".into(), dec("1.")),
                ("centimetre".into(), dec("-3."))
            ]
        ))
    );
    for detail in [
        "OCCT writes mass^3 · length^2",
        "density value untyped (OCCT)",
    ] {
        assert!(
            read.findings
                .iter()
                .any(|f| f.detail.contains(detail) && f.ids.contains(&725)),
            "{:#?}",
            read.findings
        );
    }
    let w = written(&f, p);
    assert_verified(&f, &w, p);
    assert!(express::TARGET.validate_document(&w.doc).is_empty());
    assert!(haecceity::express_rules::check_all(&w.doc).is_empty());
    let text = String::from_utf8_lossy(w.doc.bytes());
    assert!(text.contains("'density measure',POSITIVE_RATIO_MEASURE(2.7)"));
    assert!(text.contains("CONVERSION_BASED_UNIT('gram',"));
    assert!(text.contains("SI_UNIT(.KILO.,.GRAM.)"));
    // Source named units may be retained as unreferenced source instances;
    // the new density must use the conversion-based unit above.
    assert!(!text.contains("MEASURE_REPRESENTATION_ITEM('density',2.7,"));
    let measure = w
        .added()
        .into_iter()
        .find(|&id| {
            matches!(test_attribute(&w.doc, id, "representation_item", "name"),
            Some(Attribute::String(name)) if name == "density measure")
        })
        .unwrap();
    let Some(Attribute::EntityRef(unit)) =
        test_attribute(&w.doc, measure, "measure_with_unit", "unit_component")
    else {
        panic!("density has no derived unit");
    };
    let elements = refs_of(&w.doc, *unit);
    assert_eq!(elements.len(), 2);
    for (element, expected) in elements.iter().zip([1., -3.]) {
        assert_eq!(
            test_attribute(&w.doc, *element, "derived_unit_element", "exponent"),
            Some(&Attribute::Real(expected))
        );
        let Some(Attribute::EntityRef(named)) =
            test_attribute(&w.doc, *element, "derived_unit_element", "unit")
        else {
            panic!("missing base unit");
        };
        if expected == 1. {
            assert!(w.text(*named).contains("CONVERSION_BASED_UNIT('gram',"));
        } else {
            assert!(w.text(*named).contains("SI_UNIT(.CENTI.,.METRE.)"));
        }
    }
    assert!(
        !w.read.findings.iter().any(|f| f.detail.contains("density")),
        "{:#?}",
        w.read.findings
    );
}

#[test]
fn occt_density_repair_requires_exactly_two_mass_and_length_factors() {
    let raw = include_bytes!("fixtures/q142/invalid-density.step.gz");
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(&raw[..])
        .read_to_end(&mut bytes)
        .unwrap();
    let text = String::from_utf8(bytes).unwrap();
    // The Round 3 reproducer is a typed version of OCCT's unit bug.
    // A reversed derived-unit SET must work as well.
    for input in [
        text.clone(),
        text.replace("((#507,#508))", "((#508,#507))"),
        text.replace("(#505,3.)", "(#505,3.00)")
            .replace("(#506,2.)", "(#506,2.E0)"),
    ] {
        let f = open_bytes(input.into_bytes());
        let read = pmi::read(&f.doc, &f.parts).unwrap();
        let d = read.parts[0]
            .material
            .as_ref()
            .unwrap()
            .density
            .as_ref()
            .unwrap();
        assert_eq!(d.value, dec("2.7"));
        assert!(d.unit.contains(&("gram".into(), dec("1."))));
        assert!(d.unit.contains(&("centimetre".into(), dec("-3."))));
        assert_eq!(
            read.findings
                .iter()
                .filter(|f| f.detail.contains("OCCT writes"))
                .count(),
            1
        );
        assert!(!read.findings.iter().any(|f| f.detail.contains("untyped")));
    }
    for input in [
        text.replace("(#505,3.)", "(#505,1.)"),
        text.replace("(#506,2.)", "(#506,3.)"),
        // Different exact decimals must not qualify through f64 rounding.
        text.replace("(#505,3.)", "(#505,3.00000000000000000001)"),
        text.replace("(#506,2.)", "(#506,2.00000000000000000001)"),
        // Same aggregate mass^3/length^2 dimensions, but three factors: refuse.
        text.replace("(#505,3.)", "(#505,1.5)")
            .replace("((#507,#508))", "((#507,#508,#513))")
            .replace(
                "ENDSEC;\nEND-ISO",
                "#513=DERIVED_UNIT_ELEMENT(#505,1.5);\nENDSEC;\nEND-ISO",
            ),
    ] {
        assert_ne!(input, text);
        let f = open_bytes(input.into_bytes());
        let read = pmi::read(&f.doc, &f.parts).unwrap();
        assert!(read.parts[0].material.as_ref().unwrap().density.is_none());
        assert!(
            read.findings
                .iter()
                .any(|f| f.detail.contains("not mass / length cubed"))
        );
        assert!(
            !read
                .findings
                .iter()
                .any(|f| f.detail.contains("OCCT writes"))
        );
    }
}

/// The only closed subtype rewrite has the same explicit attribute layout in both carried
/// EXPRESS schemas (including inherited attributes, optionality, types and aggregate bounds).
#[test]
fn ap214_product_type_attribute_contract() {
    use express::{AggregateKind, Ty};
    for edition in express::EDITIONS {
        assert!(!edition.is_declared("product_type"));
        let slots = edition
            .explicit_attributes("product_related_product_category")
            .unwrap();
        assert_eq!(slots.len(), 3);
        for (slot, name, owner, optional) in [
            (&slots[0], "name", "product_category", false),
            (&slots[1], "description", "product_category", true),
            (
                &slots[2],
                "products",
                "product_related_product_category",
                false,
            ),
        ] {
            assert_eq!(
                (slot.name, slot.entity, slot.optional),
                (name, owner, optional)
            );
            assert!(!slot.derived && slot.redeclared.is_empty());
        }
        assert!(matches!(slots[0].ty, Ty::Named("label")));
        assert!(matches!(slots[1].ty, Ty::Named("text")));
        let Ty::Aggregate(products) = slots[2].ty else {
            panic!("products is a SET")
        };
        assert_eq!(products.kind, AggregateKind::Set);
        assert_eq!((products.lower, products.upper), (Some(1), None));
        assert!(!products.optional && !products.unique);
        assert!(matches!(products.of, Ty::Named("product")));
    }
}

fn product_type_pmi() -> PartPmi {
    {
        let mut built = PartPmi::default();
        built.features = vec![faces(&[3])];
        built.tolerances = vec![tolerance(
            ToleranceKind::Flatness,
            ToleranceTarget::Feature(FeatureId(0)),
            "0.05",
        )];
        built.material = Some(Material::new("6061-T6".into()));
        built
    }
}

#[test]
fn ap214_product_type_keyword_only_and_readback() {
    use haecceity::pmi::write::EditionRewrite;
    let f =
        open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ap214_product_type.step"));
    let empty = write(&f, &[(PartId(0), PartPmi::default())], Mode::Add).unwrap();
    assert_eq!(empty.doc.bytes(), f.doc.bytes());
    assert!(empty.report.edition_rewrites.is_empty());
    let p = product_type_pmi();
    assert!(
        matches!(write(&f, &[(PartId(0), p.clone())], Mode::Add), Err(WriteError::AddPreservation { ids, .. }) if ids == vec![132])
    );
    let w = write(&f, &[(PartId(0), p.clone())], Mode::Replace).unwrap();
    assert_reads_back(&w, PartId(0), &p);
    assert_verified_as(&f, &w, &p, Mode::Replace);
    assert_eq!(
        w.report.edition_rewrites,
        [EditionRewrite::new(
            132,
            "PRODUCT_TYPE",
            "PRODUCT_RELATED_PRODUCT_CATEGORY"
        )]
    );
    assert!(w.report.repairs.is_empty());
    for id in f.doc.ids() {
        let before = &f.doc.bytes()[f.doc.span(id).unwrap()];
        let after = &w.doc.bytes()[w.doc.span(id).unwrap()];
        if id == 132 {
            assert_eq!(
                after,
                String::from_utf8(before.to_vec())
                    .unwrap()
                    .replace("PrOdUcT_TyPe", "PRODUCT_RELATED_PRODUCT_CATEGORY")
                    .as_bytes()
            );
        } else {
            assert_eq!(before, after, "#{id} changed");
        }
    }
    // Reverse the schema edit, the added RP reference and instances, and the
    // keyword: every remaining byte, including whitespace/comments, is original.
    let mut undo = haecceity::p21::Edit::new();
    undo.set_file_schema(f.doc.file_schema().unwrap());
    for id in w.doc.ids().filter(|id| *id > f.doc.max_id()) {
        undo.remove(id);
    }
    let bytes = w.doc.apply(&undo).unwrap().bytes;
    let restored = String::from_utf8(bytes).unwrap().replacen(
        "PRODUCT_RELATED_PRODUCT_CATEGORY /* category */",
        "PrOdUcT_TyPe /* category */",
        1,
    );
    let rp_entry = format!(",'{}'", common::pmi_conformance::PMI_RP);
    assert!(
        restored.contains(&rp_entry),
        "PMI writes must identify the RP"
    );
    let restored = restored.replacen(&rp_entry, "", 1);
    assert_eq!(restored.as_bytes(), f.doc.bytes());

    // Neither AP242 nor AP203 qualifies for an AP214 rewrite. AP242 keeps its preexisting
    // undeclared instance (as before); AP203 must pass a complete upgrade and refuses.
    for schema in [express::TARGET_SCHEMA, "CONFIG_CONTROL_DESIGN"] {
        let mut edit = haecceity::p21::Edit::new();
        edit.set_file_schema(vec![schema.into()]);
        let other = open_bytes(f.doc.apply(&edit).unwrap().bytes);
        let result = write(&other, &[(PartId(0), p.clone())], Mode::Add);
        if schema == express::TARGET_SCHEMA {
            let w = result.unwrap();
            assert!(w.report.edition_rewrites.is_empty());
            assert_eq!(
                &w.doc.bytes()[w.doc.span(132).unwrap()],
                &other.doc.bytes()[other.doc.span(132).unwrap()]
            );
        } else {
            assert!(matches!(result, Err(WriteError::Edition { .. })));
        }
    }
}

#[test]
fn ap214_non_table_entity_still_refuses() {
    // AP214's APPLICATION_CONTEXT_RELATIONSHIP is absent from AP242. No guessed mapping.
    let f = ap214_with_records("#900000000=APPLICATION_CONTEXT_RELATIONSHIP('',$,#2,#2);\n");
    let e = write(&f, &[(PartId(0), upgrade_datum())], Mode::Add)
        .err()
        .expect("undeclared entity must refuse");
    assert!(e.to_string().contains("#900000000 application_context_relationship undeclared: application_context_relationship is not declared in AP242_"), "{e}");
    assert!(matches!(e, WriteError::Edition { .. }));
}

#[test]
fn ap214_extra_attributes_are_not_dropped() {
    let f =
        open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ap214_product_type.step"));
    let Some(RawEntity::Simple { attributes, .. }) = f.doc.get(132) else {
        panic!("simple")
    };
    let mut attributes = attributes.clone();
    attributes.push(Attribute::Unset);
    let mut edit = haecceity::p21::Edit::new();
    edit.replace(132, haecceity::p21::simple("PRODUCT_TYPE", attributes));
    let f = open_bytes(f.doc.apply(&edit).unwrap().bytes);
    let e = write(&f, &[(PartId(0), product_type_pmi())], Mode::Add)
        .err()
        .expect("extra attribute must refuse");
    let WriteError::Edition { violations, .. } = e else {
        panic!("{e}")
    };
    assert!(
        violations
            .iter()
            .any(|v| v.id == 132 && v.kind == express::Kind::AttributeCount)
    );
}

#[test]
fn add_plain_requirements_do_not_inherit_specialized_aspect_meaning() {
    use common::pmi_usage::{geometry, is_a, neutral, reference, violations};
    for kind in [
        "APPLIED_AREA",
        "THREAD_RUNOUT",
        "COMPOSITE_GROUP_SHAPE_ASPECT",
        "ALL_AROUND_SHAPE_ASPECT",
        "BETWEEN_SHAPE_ASPECT",
        "COMPOSITE_UNIT_SHAPE_ASPECT",
        "TOLERANCE_ZONE",
    ] {
        for count in [1, 2] {
            if kind == "COMPOSITE_UNIT_SHAPE_ASPECT" && count == 1 {
                continue; // A unit composite needs multiple constituents.
            }
            let input = spool();
            let base = {
                let mut built = PartPmi::default();
                built.features = vec![faces(&[0])];
                built.tolerances = vec![tolerance(
                    ToleranceKind::Flatness,
                    ToleranceTarget::Feature(FeatureId(0)),
                    "0.1",
                )];
                built
            };
            let clean = written(&input, &base);
            let f = open_bytes(clean.doc.bytes().to_vec());
            let free = free_faces(&f, 0, 2);
            let def = &f.parts[0];
            let old = pmi::read(&f.doc, &f.parts).unwrap();
            let tol = root(
                &f.doc,
                &old.provenance.parts[0].tolerances[0],
                &["geometric_tolerance"],
            );
            let gisu = f
                .doc
                .ids()
                .find(|id| is_a(&f.doc, *id, "geometric_item_specific_usage"))
                .unwrap();
            let rep = reference(
                &f.doc,
                gisu,
                "item_identified_representation_usage",
                "used_representation",
            )
            .unwrap();
            let mut edit = haecceity::p21::Edit::new();
            let form = edit.add(haecceity::p21::simple(
                "TOLERANCE_ZONE_FORM",
                vec![Attribute::String("between two parallel planes".into())],
            ));
            let base = vec![
                Attribute::String("kept specialized scope".into()),
                Attribute::String(
                    if kind == "COMPOSITE_GROUP_SHAPE_ASPECT" {
                        "pattern of features"
                    } else {
                        ""
                    }
                    .into(),
                ),
                Attribute::EntityRef(def.shape),
                Attribute::Enum("T".into()),
            ];
            let record = if kind == "TOLERANCE_ZONE" {
                let mut attrs = base.clone();
                attrs.extend([
                    Attribute::List(vec![Attribute::EntityRef(tol)]),
                    form.to_ref(),
                ]);
                haecceity::p21::simple(kind, attrs)
            } else {
                haecceity::p21::simple(kind, base.clone())
            };
            let owner = edit.add(record);
            for (i, face) in free[..count].iter().enumerate() {
                let leaf = if count == 1 {
                    owner
                } else {
                    let leaf = edit.add(haecceity::p21::simple(
                        "SHAPE_ASPECT",
                        vec![
                            Attribute::String(format!("member {i}")),
                            Attribute::String("".into()),
                            Attribute::EntityRef(def.shape),
                            Attribute::Enum("T".into()),
                        ],
                    ));
                    edit.add(haecceity::p21::simple(
                        "SHAPE_ASPECT_RELATIONSHIP",
                        vec![
                            Attribute::String("".into()),
                            Attribute::String("".into()),
                            owner.to_ref(),
                            leaf.to_ref(),
                        ],
                    ));
                    leaf
                };
                edit.add(haecceity::p21::simple(
                    "GEOMETRIC_ITEM_SPECIFIC_USAGE",
                    vec![
                        Attribute::String("".into()),
                        Attribute::String("".into()),
                        leaf.to_ref(),
                        Attribute::EntityRef(rep),
                        Attribute::EntityRef(def.faces[*face]),
                    ],
                ));
            }
            let g = open_bytes(f.doc.apply(&edit).unwrap().bytes);
            let owner = g
                .doc
                .ids()
                .find(|id| {
                    test_attribute(&g.doc, *id, "shape_aspect", "name")
                        == Some(&Attribute::String("kept specialized scope".into()))
                })
                .unwrap();
            let before = geometry(&g.doc, owner);
            let add = {
                let mut built = PartPmi::default();
                built.features = vec![faces(&free[..count])];
                built.dimensions = vec![size(0, "10.", DimTolerance::Basic)];
                built.tolerances = vec![tolerance(
                    ToleranceKind::Flatness,
                    ToleranceTarget::Feature(FeatureId(0)),
                    "0.1",
                )];
                built
            };
            let w = write(&g, &[(PartId(0), add)], Mode::Add)
                .unwrap_or_else(|e| panic!("{kind} {count}: {e}"));
            assert_eq!(
                geometry(&w.doc, owner),
                before,
                "{kind}: scope geometry changed"
            );
            assert_eq!(
                w.names(owner),
                g.doc
                    .get(owner)
                    .map(|e| match e {
                        RawEntity::Simple { name, .. } => vec![name.to_ascii_lowercase()],
                        RawEntity::Complex { parts, .. } =>
                            parts.iter().map(|p| p.name.to_ascii_lowercase()).collect(),
                    })
                    .unwrap()
            );
            for id in w.added() {
                let target = if is_a(&w.doc, id, "dimensional_size") {
                    reference(&w.doc, id, "dimensional_size", "applies_to")
                } else if is_a(&w.doc, id, "geometric_tolerance") {
                    reference(&w.doc, id, "geometric_tolerance", "toleranced_shape_aspect")
                } else {
                    None
                };
                if let Some(target) = target {
                    assert_ne!(target, owner, "{kind}");
                    assert!(neutral(&w.doc, target), "{kind}");
                    assert_eq!(geometry(&w.doc, target), before);
                }
            }
            assert!(
                violations(&w.doc).is_empty(),
                "{kind} {count}: {:?}",
                violations(&w.doc)
            );
        }
    }
}

#[test]
fn unrelated_note_on_a_legacy_part_adds_no_classification_entities() {
    use common::pmi_usage::{introduced_violations, is_a, same_kept_scope, violations};
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/xcaf/plate-legacy-datum-location.step.gz");
    let input = open(&path);
    let add = {
        let mut built = PartPmi::default();
        built.attributes = part_notes();
        built
    };
    let output = write(&input, &[(PartId(0), add.clone())], Mode::Add).unwrap();
    assert_verified_as(&input, &output, &add, Mode::Add);
    assert_original_entities_unchanged(&input.doc, &output.doc);
    for ty in [
        "applied_classification_assignment",
        "class",
        "classification_role",
    ] {
        assert!(
            !output.added().iter().any(|id| is_a(&output.doc, *id, ty)),
            "unexpected {ty}"
        );
    }
    assert!(output.report.geometry_carrier_exemptions.is_empty());
    assert_eq!(violations(&input.doc).len(), 4);
    assert_eq!(violations(&output.doc), violations(&input.doc));
    assert!(introduced_violations(&input.doc, &output.doc).is_empty());
    for alias in [1004, 1109] {
        assert!(same_kept_scope(&input.doc, &output.doc, alias));
    }
}

#[test]
fn add_on_legacy_plate_preserves_datums_and_forwarders() {
    use common::pmi_usage::{
        geometry, introduced_violations, is_a, reference, same_kept_scope, violations,
    };
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/xcaf/plate-legacy-datum-location.step.gz");
    let f = open(&path);
    let empty = write(&f, &[(PartId(0), PartPmi::default())], Mode::Add).unwrap();
    assert_eq!(empty.doc.bytes(), f.doc.bytes());
    assert!(empty.report.geometry_carrier_exemptions.is_empty());
    let old = pmi::read(&f.doc, &f.parts).unwrap();
    let b = old.parts[0]
        .datums
        .iter()
        .find(|d| d.label().as_str() == "B")
        .unwrap()
        .feature()
        .unwrap();
    let feature = old.parts[0].features[b.0].clone();
    let conflict = {
        let mut built = PartPmi::default();
        built.features = vec![feature.clone()];
        built.datums = vec![datum("Z", 0)];
        built
    };
    assert!(matches!(
        write(&f, &[(PartId(0), conflict)], Mode::Add),
        Err(WriteError::Refused(_))
    ));
    // A legacy carrier awaiting its datum assignment must be preferred to its
    // DIMENSION wrapper. Remove the old establishment first, respecting WR1.
    let mut edit = haecceity::p21::Edit::new();
    for id in [1107, 1108, 1121] {
        edit.remove(id);
    }
    edit.replace(
        1122,
        haecceity::p21::simple(
            "DATUM_SYSTEM",
            vec![
                Attribute::String("A".into()),
                Attribute::String("".into()),
                Attribute::EntityRef(26),
                Attribute::Enum("F".into()),
                Attribute::List(vec![Attribute::EntityRef(1120)]),
            ],
        ),
    );
    let f = open_bytes(f.doc.apply(&edit).unwrap().bytes);
    let p = {
        let mut built = PartPmi::default();
        built.features = vec![feature];
        built.datums = vec![datum("Z", 0)];
        built.dimensions = vec![size(0, "30.", DimTolerance::Basic)];
        built.tolerances = vec![tolerance(
            ToleranceKind::Flatness,
            ToleranceTarget::Feature(FeatureId(0)),
            "0.1",
        )];
        built
    };
    let w = write(&f, &[(PartId(0), p)], Mode::Add).unwrap();
    assert!(is_a(&w.doc, 1100, "datum_feature"));
    assert_original_entities_unchanged(&f.doc, &w.doc);
    assert!(
        w.doc.get(1109).is_some(),
        "keep the old multi-member forwarder"
    );
    assert!(w.doc.get(1004).is_some());
    for loc in [1008, 1112] {
        let owner = reference(
            &w.doc,
            loc,
            "shape_aspect_relationship",
            "relating_shape_aspect",
        )
        .unwrap();
        assert_eq!(
            Some(owner),
            reference(
                &f.doc,
                loc,
                "shape_aspect_relationship",
                "relating_shape_aspect"
            )
        );
    }
    for id in w
        .added()
        .into_iter()
        .filter(|id| is_a(&w.doc, *id, "dimensional_size"))
    {
        assert_eq!(
            reference(&w.doc, id, "dimensional_size", "applies_to"),
            Some(1100)
        );
    }
    assert_eq!(geometry(&w.doc, 1100), geometry(&f.doc, 1100));
    assert_eq!(violations(&f.doc).len(), 4);
    assert_eq!(violations(&w.doc), violations(&f.doc));
    assert!(introduced_violations(&f.doc, &w.doc).is_empty());
    for alias in [1004, 1109] {
        assert!(same_kept_scope(&f.doc, &w.doc, alias));
    }
    assert_eq!(
        w.report
            .preserved_normalizations
            .iter()
            .filter(|(_, n)| *n == "legacy-endpoint-retirement")
            .map(|(id, _)| *id)
            .collect::<Vec<_>>(),
        vec![1004, 1109]
    );
}

#[test]
fn add_a_datum_to_a_kept_pattern_with_a_position_tolerance() {
    use common::pmi_usage::{geometry, is_a, violations};
    let initial = {
        let mut built = PartPmi::default();
        built.features = vec![
            faces(&[0]),
            faces(&[1]),
            Feature::Group {
                members: vec![FeatureId(0), FeatureId(1)],
                kind: GroupKind::PatternOfFeatures,
            },
        ];
        built.tolerances = vec![tolerance(
            ToleranceKind::Position,
            ToleranceTarget::Feature(FeatureId(2)),
            "0.1",
        )];
        built
    };
    let first = written(&spool(), &initial);
    let group = first
        .doc
        .ids()
        .find(|id| is_a(&first.doc, *id, "composite_group_shape_aspect"))
        .unwrap();
    let input = open_bytes(first.doc.bytes().to_vec());
    let add = {
        let mut built = PartPmi::default();
        built.features = initial.features.clone();
        built.datums = vec![datum("C", 2)];
        built
    };
    let w = write(&input, &[(PartId(0), add.clone())], Mode::Add).unwrap();
    assert_verified_as(&input, &w, &add, Mode::Add);
    assert!(!is_a(&w.doc, group, "datum_feature"));
    assert!(is_a(&w.doc, group, "composite_group_shape_aspect"));
    assert_eq!(geometry(&w.doc, group), geometry(&input.doc, group));
    assert_rewrites_only_extend_callouts(&input.doc, &w);
    assert_original_entities_unchanged(&input.doc, &w.doc);
    assert_eq!(w.report.geometry_carrier_exemptions.len(), 1);
    let exemption = &w.report.geometry_carrier_exemptions[0];
    assert_eq!(exemption.condition, "kept-carrier-datum-feature");
    assert_eq!(exemption.feature, group);
    assert!(is_a(&w.doc, exemption.aspect, "datum_feature"));
    assert!(is_a(
        &w.doc,
        exemption.aspect,
        "composite_group_shape_aspect"
    ));
    assert!(violations(&w.doc).is_empty(), "{:?}", violations(&w.doc));
    let mut cited = add.clone();
    cited.features.push(faces(&[3]));
    let mut control = tolerance(
        ToleranceKind::Perpendicularity,
        ToleranceTarget::Feature(FeatureId(3)),
        "0.01",
    );
    control.datums = Some(system(&[0]));
    cited.tolerances.push(control);
    let cited_write = write(&input, &[(PartId(0), cited.clone())], Mode::Add).unwrap();
    assert_verified_as(&input, &cited_write, &cited, Mode::Add);
    assert_original_entities_unchanged(&input.doc, &cited_write.doc);
    if let Some(dir) = std::env::var_os("HAECCEITY_ROLE_ADD_OUTPUT") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            Path::new(&dir).join("kept-pattern-datum-cited.step"),
            cited_write.doc.bytes(),
        )
        .unwrap();
        std::fs::write(
            Path::new(&dir).join("kept-pattern-datum.input.step"),
            input.doc.bytes(),
        )
        .unwrap();
        std::fs::write(
            Path::new(&dir).join("kept-pattern-datum.step"),
            w.doc.bytes(),
        )
        .unwrap();
    }
}

#[test]
fn add_a_datum_and_size_to_a_kept_flatness_face() {
    use common::pmi_usage::{is_a, reference, violations};
    let initial = {
        let mut built = PartPmi::default();
        built.features = vec![faces(&[0])];
        built.tolerances = vec![tolerance(
            ToleranceKind::Flatness,
            ToleranceTarget::Feature(FeatureId(0)),
            "0.1",
        )];
        built
    };
    let first = written(&spool(), &initial);
    for scoped in [false, true] {
        let mut input = open_bytes(first.doc.bytes().to_vec());
        if scoped {
            let tol = root(
                &input.doc,
                &first.read.provenance.parts[0].tolerances[0],
                &["geometric_tolerance"],
            );
            let owner = reference(
                &input.doc,
                tol,
                "geometric_tolerance",
                "toleranced_shape_aspect",
            )
            .unwrap();
            let Some(RawEntity::Simple { attributes, .. }) = input.doc.get(owner) else {
                panic!("plain feature");
            };
            let mut edit = haecceity::p21::Edit::new();
            edit.replace(
                owner,
                haecceity::p21::simple("APPLIED_AREA", attributes.clone()),
            );
            input = open_bytes(input.doc.apply(&edit).unwrap().bytes);
        }
        let add = {
            let mut built = PartPmi::default();
            built.features = initial.features.clone();
            built.datums = vec![datum("A", 0)];
            built.dimensions = vec![size(0, "30.", DimTolerance::Basic)];
            built
        };
        let w = write(&input, &[(PartId(0), add.clone())], Mode::Add).unwrap();
        assert_verified_as(&input, &w, &add, Mode::Add);
        assert_original_entities_unchanged(&input.doc, &w.doc);
        let dim = root(
            &w.doc,
            &w.read.provenance.parts[0].dimensions[0],
            &["dimensional_size"],
        );
        let feature = reference(&w.doc, dim, "dimensional_size", "applies_to").unwrap();
        assert!(is_a(&w.doc, feature, "datum_feature"));
        assert_eq!(
            is_a(&w.doc, dim, "dimensional_size_with_datum_feature"),
            !cfg!(feature = "presentation")
        );
        if !cfg!(feature = "presentation") {
            assert_eq!(feature, dim, "§6.5.3 combines the datum and its own size");
            assert!(matches!(
                w.read.parts[0].tolerances[0].target,
                ToleranceTarget::Feature(_)
            ));
            let mut edit = haecceity::p21::Edit::new();
            for &r in w.doc.referrers(dim) {
                if reference(
                    &w.doc,
                    r,
                    "dimensional_characteristic_representation",
                    "dimension",
                ) == Some(dim)
                {
                    edit.remove(r);
                }
            }
            let bare = Document::parse(w.doc.apply(&edit).unwrap().bytes).unwrap();
            if !scoped {
                assert!(
                    !violations(&bare).is_empty(),
                    "a bare typed shell is still redundant"
                );
            }
        }
        assert!(violations(&w.doc).is_empty(), "{:?}", violations(&w.doc));
        if let Some(dir) = std::env::var_os("HAECCEITY_ROLE_ADD_OUTPUT") {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                Path::new(&dir).join(format!("kept-face-datum-size-{scoped}.input.step")),
                input.doc.bytes(),
            )
            .unwrap();
            std::fs::write(
                Path::new(&dir).join(format!("kept-face-datum-size-{scoped}.step")),
                w.doc.bytes(),
            )
            .unwrap();
        }
    }
    // §6.5.3 does not combine a datum with a size on another feature.
    let input = open_bytes(first.doc.bytes().to_vec());
    let add = {
        let mut built = PartPmi::default();
        built.features = vec![faces(&[0]), faces(&[1])];
        built.datums = vec![datum("A", 0)];
        built.dimensions = vec![size(1, "30.", DimTolerance::Basic)];
        built
    };
    let w = write(&input, &[(PartId(0), add.clone())], Mode::Add).unwrap();
    assert_verified_as(&input, &w, &add, Mode::Add);
    assert!(
        !w.doc
            .ids()
            .any(|id| is_a(&w.doc, id, "dimensional_size_with_datum_feature"))
    );
}

#[test]
fn graphical_carrier_exception_requires_no_semantic_consumer() {
    use common::pmi_usage::{exemptions, violations};
    let f = open(&write_dir().join("thumbwheel_notes_add.step.gz"));
    let e = exemptions(&f.doc)
        .into_iter()
        .find(|e| e.condition == "shared-carrier-graphical-presentation")
        .unwrap();
    let mut edit = haecceity::p21::Edit::new();
    edit.add(haecceity::p21::simple(
        "SHAPE_ASPECT_RELATIONSHIP",
        vec![
            Attribute::String(String::new()),
            Attribute::String(String::new()),
            Attribute::EntityRef(e.aspect),
            Attribute::EntityRef(e.feature),
        ],
    ));
    let changed = Document::parse(f.doc.apply(&edit).unwrap().bytes).unwrap();
    assert!(
        !exemptions(&changed)
            .iter()
            .any(|e| e.condition == "shared-carrier-graphical-presentation")
    );
    assert!(
        violations(&changed)
            .iter()
            .any(|v| v.contains("identified by"))
    );
}

#[test]
fn shared_carrier_goldens_have_only_explicit_geometry_exemptions() {
    let mut problems = Vec::new();
    for prefix in ["write/", "write-presentation/"] {
        let mut names = Vec::new();
        for entry in std::fs::read_dir(common::fixtures().join("ap242").join(prefix)).unwrap() {
            let path = entry.unwrap().path();
            if !path.to_string_lossy().ends_with(".step.gz") {
                continue;
            }
            let name = format!("{prefix}{}", path.file_name().unwrap().to_string_lossy());
            let doc = Document::parse(file_bytes(&path)).unwrap();
            problems.extend(
                common::pmi_usage::violations(&doc)
                    .into_iter()
                    .map(|p| format!("{name}: {p}")),
            );
            problems.extend(common::pmi_usage::check_exemptions(&name, &doc));
            names.push(name);
        }
        assert!(!names.is_empty(), "no goldens in {prefix}");
        common::pmi_usage::check_exemption_files(prefix, &names);
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn shared_carrier_exemptions_are_structural_and_reported() {
    use common::pmi_usage::{exemptions, violations};
    let f = gap_spool();
    for p in [
        common::pmi_gaps::every_kind(),
        common::pmi_targets::every_kind(),
    ] {
        let w = written(&f, &p);
        let actual = exemptions(&w.doc);
        let mut reported: Vec<_> = w
            .report
            .geometry_carrier_exemptions
            .iter()
            .map(|e| (e.condition, e.aspect, e.feature))
            .collect();
        let mut structural: Vec<_> = actual
            .iter()
            .map(|e| (e.condition, e.aspect, e.feature))
            .collect();
        reported.sort();
        structural.sort();
        assert_eq!(reported, structural);
        assert!(!actual.is_empty());
        if actual[0].condition == "shared-carrier-datum-target-support" {
            let mut edit = haecceity::p21::Edit::new();
            for e in &actual {
                let Some(RawEntity::Simple { attributes, .. }) = w.doc.get(e.association) else {
                    panic!("support association");
                };
                edit.replace(
                    e.association,
                    haecceity::p21::simple("SHAPE_ASPECT_RELATIONSHIP", attributes.clone()),
                );
            }
            let forged = Document::parse(w.doc.apply(&edit).unwrap().bytes).unwrap();
            assert!(exemptions(&forged).is_empty());
            assert!(
                violations(&forged).len() >= actual.len(),
                "a plain SAR must not acquire the support exemption"
            );
        }
        assert!(violations(&w.doc).is_empty(), "{:?}", violations(&w.doc));
    }
    let mut support = common::pmi_targets::every_kind();
    support
        .datums
        .push(Datum::new(DatumLabel::new("Z").unwrap(), Some(FeatureId(0)), vec![]).unwrap());
    let w = written(&f, &support);
    assert!(
        w.report.geometry_carrier_exemptions.is_empty(),
        "datum support needs no shared-carrier exception"
    );
    assert!(violations(&w.doc).is_empty());
    // An unshared controlled pair stays strict. Merely having the functional SAR
    // does not qualify a forwarding aspect for the exception.
    let mut p = common::pmi_gaps::every_kind();
    p.tolerances = p.tolerances.split_off(2);
    p.tolerance_relations.clear();
    p.attributes.clear();
    p.notes.clear();
    p.surface_textures.clear();
    let w = written(&f, &p);
    assert!(w.report.geometry_carrier_exemptions.is_empty());
    assert!(exemptions(&w.doc).is_empty());
    assert!(violations(&w.doc).is_empty());
    // A datum carrier remains a direct endpoint, even in a shared controlled pair.
    p.datums
        .push(Datum::new(DatumLabel::new("Z").unwrap(), Some(FeatureId(0)), vec![]).unwrap());
    p.tolerances.push(tolerance(
        ToleranceKind::Flatness,
        ToleranceTarget::Feature(FeatureId(0)),
        "0.1",
    ));
    let w = written(&f, &p);
    assert!(w.report.geometry_carrier_exemptions.is_empty());
    assert!(violations(&w.doc).is_empty());
}

#[test]
fn shared_carrier_isolation_tracks_add_sharing_and_datum_promotion() {
    use common::pmi_usage::{exemptions, is_a, reference, violations};
    let f = gap_spool();
    let mut pair = common::pmi_gaps::every_kind();
    pair.tolerances = pair.tolerances.split_off(2);
    pair.tolerance_relations.clear();
    pair.attributes.clear();
    pair.notes.clear();
    pair.surface_textures.clear();
    let initial = written(&f, &pair);
    assert!(initial.report.geometry_carrier_exemptions.is_empty());
    let input = open_bytes(initial.doc.bytes().to_vec());
    let add = {
        let mut built = PartPmi::default();
        built.features = vec![faces(&[0])];
        built.tolerances = vec![tolerance(
            ToleranceKind::Flatness,
            ToleranceTarget::Feature(FeatureId(0)),
            "0.1",
        )];
        built
    };
    let shared = write(&input, &[(PartId(0), add.clone())], Mode::Add).unwrap();
    assert_verified_as(&input, &shared, &add, Mode::Add);
    assert_eq!(shared.report.geometry_carrier_exemptions.len(), 1);
    assert_eq!(
        shared.report.geometry_carrier_exemptions[0].condition,
        "kept-carrier-independent-feature"
    );
    assert_eq!(exemptions(&shared.doc).len(), 1);
    assert_rewrites_only_extend_callouts(&input.doc, &shared);
    assert_original_entities_unchanged(&input.doc, &shared.doc);
    assert!(!shared.report.preserved_normalizations.is_empty());
    assert!(
        violations(&shared.doc).is_empty(),
        "{:?}",
        violations(&shared.doc)
    );
    // A new datum composes the true kept carrier; functional endpoints survive unchanged.
    let input = open_bytes(shared.doc.bytes().to_vec());
    let add = {
        let mut built = PartPmi::default();
        built.features = vec![faces(&[0])];
        built.datums =
            vec![Datum::new(DatumLabel::new("Z").unwrap(), Some(FeatureId(0)), vec![]).unwrap()];
        built
    };
    let promoted = write(&input, &[(PartId(0), add.clone())], Mode::Add).unwrap();
    assert_verified_as(&input, &promoted, &add, Mode::Add);
    assert_eq!(promoted.report.geometry_carrier_exemptions.len(), 1);
    assert_eq!(
        promoted.report.geometry_carrier_exemptions[0].condition,
        "kept-carrier-datum-feature"
    );
    assert_original_entities_unchanged(&input.doc, &promoted.doc);
    assert!(
        violations(&promoted.doc).is_empty(),
        "{:?}",
        violations(&promoted.doc)
    );
    for e in &shared.report.geometry_carrier_exemptions {
        assert!(promoted.doc.get(e.aspect).is_some());
    }
    // A new target must respect a characteristic already kept on its support.
    let initial = written(&f, &{
        let mut built = PartPmi::default();
        built.features = vec![faces(&[0])];
        built.tolerances = vec![tolerance(
            ToleranceKind::Flatness,
            ToleranceTarget::Feature(FeatureId(0)),
            "0.1",
        )];
        built
    });
    let input = open_bytes(initial.doc.bytes().to_vec());
    let mut add = common::pmi_targets::every_kind();
    add.tolerances.clear();
    let targets = write(&input, &[(PartId(0), add.clone())], Mode::Add).unwrap();
    assert_verified_as(&input, &targets, &add, Mode::Add);
    assert_eq!(targets.report.geometry_carrier_exemptions.len(), 5);
    assert!(
        violations(&targets.doc).is_empty(),
        "{:?}",
        violations(&targets.doc)
    );
    // Adding a control to an existing unshared support isolates its kept associations.
    let initial = written(
        &f,
        &common::pmi_targets::separate_support(common::pmi_targets::every_kind()),
    );
    let input = open_bytes(initial.doc.bytes().to_vec());
    let add = {
        let mut built = PartPmi::default();
        built.features = vec![faces(&[1])];
        built.tolerances = vec![tolerance(
            ToleranceKind::Flatness,
            ToleranceTarget::Feature(FeatureId(0)),
            "0.1",
        )];
        built
    };
    let support = write(&input, &[(PartId(0), add.clone())], Mode::Add).unwrap();
    assert_verified_as(&input, &support, &add, Mode::Add);
    assert_eq!(
        support.report.geometry_carrier_exemptions.len(),
        1,
        "{:?}",
        support.report.geometry_carrier_exemptions
    );
    assert_eq!(exemptions(&support.doc).len(), 1);
    assert_original_entities_unchanged(&input.doc, &support.doc);
    assert_rewrites_only_extend_callouts(&input.doc, &support);
    assert!(
        violations(&support.doc).is_empty(),
        "{:?}",
        violations(&support.doc)
    );
    // Composite supports have no own GISU to hide; placed targets add no geometry.
    let mut multi = common::pmi_targets::every_kind();
    multi.features[0] = faces(&[0, 2]);
    let w = written(&f, &multi);
    assert!(w.report.geometry_carrier_exemptions.is_empty());
    assert!(violations(&w.doc).is_empty());
    // Unlike a simple datum_feature, OCCT's composite DF complex takes the ordinary
    // SAR branch. Isolate its controlled pair, keeping the feature itself the DF.
    let mut complex = common::pmi_gaps::every_kind();
    complex.features[0] = faces(&[0, 2]);
    complex
        .datums
        .push(Datum::new(DatumLabel::new("Z").unwrap(), Some(FeatureId(0)), vec![]).unwrap());
    complex.tolerances[0].datums = Some(system(&[0]));
    let w = written(&f, &complex);
    assert_eq!(w.report.geometry_carrier_exemptions.len(), 2);
    assert!(violations(&w.doc).is_empty(), "{:?}", violations(&w.doc));
    for t in w
        .added()
        .into_iter()
        .filter(|id| is_a(&w.doc, *id, "geometric_tolerance"))
    {
        if let Some(target) = reference(&w.doc, t, "geometric_tolerance", "toleranced_shape_aspect")
            && is_a(&w.doc, target, "shape_aspect")
        {
            assert!(is_a(&w.doc, target, "datum_feature"));
        }
    }
    // Older writers could leave a private shell around a stopping datum carrier.
    // An unrelated Add must retain that shell and report the skipped unwrapping.
    let mut simple = common::pmi_gaps::every_kind();
    simple.material = None;
    simple.datums.push(datum("Z", 0));
    let initial = written(&f, &simple);
    let pair = initial
        .doc
        .ids()
        .find_map(|id| {
            is_a(&initial.doc, id, "geometric_tolerance")
                .then(|| {
                    reference(
                        &initial.doc,
                        id,
                        "geometric_tolerance",
                        "toleranced_shape_aspect",
                    )
                })
                .flatten()
                .filter(|id| is_a(&initial.doc, *id, "shape_aspect_relationship"))
        })
        .unwrap();
    let carrier = reference(
        &initial.doc,
        pair,
        "shape_aspect_relationship",
        "relating_shape_aspect",
    )
    .unwrap();
    assert!(is_a(&initial.doc, carrier, "datum_feature"));
    let mut edit = haecceity::p21::Edit::new();
    let shell = edit.add(haecceity::p21::simple(
        "SHAPE_ASPECT",
        vec![
            Attribute::String("".into()),
            Attribute::String("".into()),
            Attribute::EntityRef(f.parts[0].shape),
            Attribute::Enum("T".into()),
        ],
    ));
    edit.add(haecceity::p21::simple(
        "SHAPE_ASPECT_RELATIONSHIP",
        vec![
            Attribute::String("".into()),
            Attribute::String("".into()),
            shell.to_ref(),
            Attribute::EntityRef(carrier),
        ],
    ));
    let mut record = initial.doc.get(pair).unwrap().clone();
    let RawEntity::Simple { attributes, .. } = &mut record else {
        panic!("plain controlled pair")
    };
    attributes[2] = shell.to_ref();
    edit.replace(pair, record);
    let input = open_bytes(initial.doc.apply(&edit).unwrap().bytes);
    let add = {
        let mut built = PartPmi::default();
        built.material = Some(Material::new("6061-T6".into()));
        built
    };
    let retained = write(&input, &[(PartId(0), add.clone())], Mode::Add).unwrap();
    assert_verified_as(&input, &retained, &add, Mode::Add);
    #[cfg(feature = "presentation")]
    assert_notes_add_preserves_other_bytes(
        &input.doc,
        &views_but_callouts(&initial.read.saved_views)[0],
        &retained,
    );
    #[cfg(not(feature = "presentation"))]
    assert_original_entities_unchanged(&input.doc, &retained.doc);
    assert!(
        retained
            .report
            .preserved_normalizations
            .contains(&(pair, "functional-sar-unwrapping"))
    );

    if let Some(dir) = std::env::var_os("HAECCEITY_OCCT_ADD_OUTPUT") {
        std::fs::create_dir_all(&dir).unwrap();
        for (name, w) in [
            ("pair-shared", &shared),
            ("pair-datum", &promoted),
            ("targets-added", &targets),
            ("support-shared", &support),
            ("complex-datum-pair", &w),
        ] {
            std::fs::write(Path::new(&dir).join(format!("{name}.step")), w.doc.bytes()).unwrap();
        }
    }
}

#[test]
fn valueless_dimension_keeps_principle_and_qualifier_without_a_measure() {
    for qualifier in [None, Some(Qualifier::Maximum)] {
        let mut d = size(0, "1.", DimTolerance::None);
        d.nominal = None;
        d.principle = Some(Principle::EnvelopeRequirement);
        d.qualifier = qualifier;
        let p = {
            let mut built = PartPmi::default();
            built.features = vec![faces(&[0])];
            built.dimensions = vec![d];
            built
        };
        let w = written(&spool(), &p);
        assert_eq!(w.read.parts[0].dimensions, p.dimensions);
        assert!(w.added().iter().all(|&id| {
            !w.names(id)
                .iter()
                .any(|name| name == "measure_representation_item")
        }));
        assert!(
            w.added()
                .iter()
                .any(|&id| w.names(id) == ["shape_dimension_representation"])
        );
    }
}

#[test]
fn projected_zone_without_end_geometry_keeps_its_fact() {
    let f = fixture("ap242/nist/nist_ctc_04_asme1_ap242.stp.gz");
    let before = pmi::read(&f.doc, &f.parts).unwrap();
    let facts: Vec<_> = before
        .findings
        .iter()
        .filter(|f| f.kind == FindingKind::Fact)
        .collect();
    assert_eq!(facts.len(), 1);
    assert_eq!(facts[0].entity, "projected_zone_definition");
    assert_eq!(
        facts[0].detail,
        "projected zone states a projection-end shape aspect with no geometry"
    );
    let p = &before.parts[0];
    assert!(p.tolerances.iter().any(|t| {
        t.zone
            .as_ref()
            .and_then(|z| z.projected.as_ref())
            .is_some_and(|p| p.end.is_none())
    }));
    let w = written(&f, p);
    assert_verified(&f, &w, p);
    let after: Vec<_> = w
        .read
        .findings
        .iter()
        .filter(|f| f.kind == FindingKind::Fact)
        .collect();
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].detail, facts[0].detail);
    assert!(after[0].preserved_fact(&before.findings, &w.read.findings));
}

#[test]
fn presentation_goldens_obey_cax_if_structure() {
    // The existing written_files_are_the_writers_current_output test checks
    // these against freshly written outputs and applies this same validator.
    for entry in std::fs::read_dir(write_dir()).unwrap() {
        let path = entry.unwrap().path();
        if !path.to_string_lossy().ends_with(".step.gz") {
            continue;
        }
        let doc = Document::parse(file_bytes(&path)).unwrap();
        let issues = common::pmi_conformance::issues(&doc);
        assert!(issues.is_empty(), "{}: {issues:#?}", path.display());
    }
}

#[test]
fn pmi_header_reference_preserves_other_content_and_is_idempotent() {
    let f = gap_spool();
    let pmi = common::pmi_gaps::every_kind();
    let w = written(&f, &pmi);
    let header = |doc: &Document| {
        doc.header()
            .iter()
            .find_map(|h| match h {
                RawEntity::Simple {
                    name, attributes, ..
                } if name == "FILE_DESCRIPTION" => Some(attributes.clone()),
                _ => None,
            })
            .unwrap()
    };
    let before = header(&f.doc);
    let after = header(&w.doc);
    assert_eq!(&after[1..], &before[1..]);
    let (Attribute::List(old), Attribute::List(new)) = (&before[0], &after[0]) else {
        unreachable!()
    };
    assert_eq!(&new[..old.len()], old);
    assert_eq!(
        new.last(),
        Some(&Attribute::String(common::pmi_conformance::PMI_RP.into()))
    );
    for record in f.doc.header() {
        if !matches!(record, RawEntity::Simple { name, .. } if name == "FILE_DESCRIPTION" || name == "FILE_SCHEMA")
        {
            let RawEntity::Simple {
                name, attributes, ..
            } = record
            else {
                unreachable!()
            };
            assert!(w.doc.header().iter().any(|after| matches!(after,
                RawEntity::Simple { name: n, attributes: a, .. } if n == name && a == attributes)));
        }
    }
    let f = File {
        parts: read_part_definitions(w.doc.bytes()).unwrap(),
        doc: w.doc,
    };
    let again = write(&f, &[(PartId(0), pmi)], Mode::Replace).unwrap();
    assert_eq!(header(&again.doc), after);
}

fn header_fixture(description: Option<&str>) -> File {
    let f = fixture("ties/cube.step");
    let mut bytes = f.doc.bytes().to_vec();
    let start = bytes
        .windows(b"FILE_DESCRIPTION".len())
        .position(|s| s == b"FILE_DESCRIPTION")
        .unwrap();
    let end = bytes
        .windows(b"FILE_NAME".len())
        .position(|s| s == b"FILE_NAME")
        .unwrap();
    let replacement = description.map_or_else(String::new, |s| format!("{s}\n"));
    bytes.splice(start..end, replacement.bytes());
    open_bytes(bytes)
}
fn header_material() -> PartPmi {
    {
        let mut built = PartPmi::default();
        built.material = Some(Material::new("synthetic material".into()));
        built
    }
}
fn description_text(doc: &Document) -> Option<String> {
    let text = std::str::from_utf8(doc.bytes()).unwrap();
    let start = text.find("FILE_DESCRIPTION")?;
    let end = text.find("FILE_NAME").unwrap();
    Some(text[start..end].to_owned())
}

#[test]
fn pmi_header_malformed_description_does_not_block_writes() {
    let f = header_fixture(Some("FILE_DESCRIPTION( 'not a list' , '2;1' );"));
    let w = written(&f, &header_material());
    assert_eq!(description_text(&w.doc), description_text(&f.doc));
    assert_eq!(
        w.read.parts[0].material.as_ref().unwrap().id,
        "synthetic material"
    );
}

#[test]
fn pmi_header_current_reference_retains_all_original_bytes() {
    let description = format!(
        "FILE_DESCRIPTION( ( /* keep */ '\\X2\\03B1\\X0\\' , '{}' ), '2;1' );",
        common::pmi_conformance::PMI_RP
    );
    let f = header_fixture(Some(&description));
    let w = written(&f, &header_material());
    assert_eq!(description_text(&w.doc), description_text(&f.doc));
}

#[test]
fn pmi_header_replaces_older_reference_and_preserves_unicode_description() {
    let description = "FILE_DESCRIPTION(('\\X2\\03B1\\X0\\','CAx-IF Rec.Pracs.---Representation and Presentation of Product Manufacturing Information (PMI)---4.0.12---2023-03-10','other header content'),'2;1');";
    let f = header_fixture(Some(description));
    let w = written(&f, &header_material());
    let attrs = |doc: &Document| {
        doc.header()
            .iter()
            .find_map(|r| match r {
                RawEntity::Simple {
                    name, attributes, ..
                } if name == "FILE_DESCRIPTION" => Some(attributes.clone()),
                _ => None,
            })
            .unwrap()
    };
    let before = attrs(&f.doc);
    let after = attrs(&w.doc);
    let (Attribute::List(old), Attribute::List(new)) = (&before[0], &after[0]) else {
        panic!("description list")
    };
    assert_eq!(new.len(), 3);
    assert_eq!(new[0], old[0]);
    assert_eq!(
        new[1],
        Attribute::String(common::pmi_conformance::PMI_RP.into())
    );
    assert_eq!(new[2], old[2]);
    assert_eq!(&after[1..], &before[1..]);
    assert!(
        description_text(&w.doc)
            .unwrap()
            .contains("\\X2\\03B1\\X0\\")
    );
}

#[cfg(feature = "presentation")]
fn assert_notes_view_window_and_callout_membership(
    doc: &Document,
    view: &haecceity::pmi::SavedView,
) {
    use common::pmi_usage::{is_a, reference};
    let volume = reference(doc, view.camera, "camera_model_d3", "perspective_of_volume").unwrap();
    let window = reference(doc, volume, "view_volume", "view_window").unwrap();
    let placement = reference(doc, window, "planar_box", "placement").unwrap();
    assert!(is_a(doc, placement, "axis2_placement_3d"));
    let location = reference(doc, placement, "placement", "location").unwrap();
    let Some(Attribute::List(corner)) =
        test_attribute(doc, location, "cartesian_point", "coordinates")
    else {
        panic!("window origin")
    };
    assert_eq!(corner.len(), 3);
    assert_eq!(
        Some(&corner[2]),
        test_attribute(doc, volume, "view_volume", "view_plane_distance"),
        "window origin lies on the view plane, with the identical REAL value"
    );
    let mut callouts = 0;
    for plane in view
        .contents
        .iter()
        .filter(|id| is_a(doc, **id, "annotation_plane"))
    {
        let Some(Attribute::List(elements)) =
            test_attribute(doc, *plane, "annotation_plane", "elements")
        else {
            panic!("plane elements")
        };
        for element in elements {
            let Attribute::EntityRef(callout) = element else {
                panic!("plane element reference")
            };
            if is_a(doc, *callout, "draughting_callout") {
                callouts += 1;
                assert!(
                    view.contents.contains(callout),
                    "Notes items must contain plane #{plane}'s callout #{callout}"
                );
            }
        }
    }
    assert!(callouts > 0, "exercise callouts in the Notes-view planes");
}

#[cfg(feature = "presentation")]
#[test]
fn notes_saved_view_frames_part_and_ink_and_roundtrips() {
    use common::pmi_usage::is_a;
    let f = gap_spool();
    let p = settings_pmi();
    let w = written(&f, &p);
    assert!(haecceity::express_rules::check_all(&w.doc).is_empty());
    common::pmi_conformance::assert_conforms(&w.doc);
    let view = w
        .read
        .saved_views
        .iter()
        .find(|v| v.name == "Notes")
        .unwrap();
    assert!(view.is_default);
    let doc = &w.doc;
    let reference = |id, entity, name| match test_attribute(doc, id, entity, name).unwrap() {
        Attribute::EntityRef(id) => *id,
        _ => panic!("reference"),
    };
    let real = |id, entity, name| match test_attribute(doc, id, entity, name).unwrap() {
        Attribute::Real(x) => *x,
        _ => panic!("real"),
    };
    let xyz = |id, entity, name| {
        let Attribute::List(a) = test_attribute(doc, id, entity, name).unwrap() else {
            panic!("vector")
        };
        std::array::from_fn::<_, 3, _>(|i| match a[i] {
            Attribute::Real(x) => x,
            Attribute::Integer(x) => x as f64,
            _ => panic!("number"),
        })
    };
    let plane = *view
        .contents
        .iter()
        .find(|&&id| is_a(doc, id, "annotation_plane"))
        .unwrap();
    assert_eq!(view.contents.len(), 4);
    assert_notes_view_window_and_callout_membership(doc, view);
    let callout = common::pmi_usage::reference(doc, plane, "annotation_plane", "elements");
    assert!(callout.is_none(), "elements is an aggregate");
    let Attribute::List(elements) =
        test_attribute(doc, plane, "annotation_plane", "elements").unwrap()
    else {
        panic!("elements")
    };
    let Attribute::EntityRef(callout) = elements[0] else {
        panic!("callout")
    };
    let (_, normal, along) = annotation_basis(doc, callout);
    let vrs = reference(view.camera, "camera_model_d3", "view_reference_system");
    let eye = xyz(
        reference(vrs, "placement", "location"),
        "cartesian_point",
        "coordinates",
    );
    let z = xyz(
        reference(vrs, "axis2_placement_3d", "axis"),
        "direction",
        "direction_ratios",
    );
    let x = xyz(
        reference(vrs, "axis2_placement_3d", "ref_direction"),
        "direction",
        "direction_ratios",
    );
    assert_eq!(z, normal.map(|v| -v));
    assert_eq!(x, along.map(|v| -v));
    let y = [
        z[1] * x[2] - z[2] * x[1],
        z[2] * x[0] - z[0] * x[2],
        z[0] * x[1] - z[1] * x[0],
    ];
    let text_up = [
        normal[1] * along[2] - normal[2] * along[1],
        normal[2] * along[0] - normal[0] * along[2],
        normal[0] * along[1] - normal[1] * along[0],
    ];
    assert_eq!(y, text_up, "camera up must agree with the text");
    let volume = reference(view.camera, "camera_model_d3", "perspective_of_volume");
    let d = real(volume, "view_volume", "view_plane_distance");
    assert!(d > 0.);
    assert_eq!(
        xyz(
            reference(volume, "view_volume", "projection_point"),
            "cartesian_point",
            "coordinates"
        ),
        [0.; 3]
    );
    for field in ["front_plane_clipping", "back_plane_clipping"] {
        assert_eq!(
            test_attribute(doc, volume, "view_volume", field),
            Some(&Attribute::Enum("F".into()))
        );
    }
    let win = reference(volume, "view_volume", "view_window");
    let width = real(win, "planar_extent", "size_in_x");
    let height = real(win, "planar_extent", "size_in_y");
    let placement = reference(win, "planar_box", "placement");
    let Attribute::List(corner) = test_attribute(
        doc,
        reference(placement, "placement", "location"),
        "cartesian_point",
        "coordinates",
    )
    .unwrap() else {
        panic!("corner")
    };
    assert_eq!(
        corner,
        &vec![
            Attribute::Real(-width / 2.),
            Attribute::Real(-height / 2.),
            Attribute::Real(d)
        ]
    );
    assert!(is_a(doc, placement, "axis2_placement_3d"));
    assert_eq!(
        xyz(
            reference(placement, "axis2_placement_3d", "axis"),
            "direction",
            "direction_ratios"
        ),
        [0., 0., 1.]
    );
    assert_eq!(
        xyz(
            reference(placement, "axis2_placement_3d", "ref_direction"),
            "direction",
            "direction_ratios"
        ),
        [1., 0., 0.]
    );
    let b = haecceity::step::read_part(doc.bytes(), &f.parts[0])
        .unwrap()
        .bounds();
    let mut points = Vec::new();
    for mask in 0..8 {
        points.push(std::array::from_fn(|i| {
            if mask & (1 << i) == 0 {
                b.min[i]
            } else {
                b.max[i]
            }
        }));
    }
    points.extend(graphic_lines(doc, callout).into_iter().flatten());
    let dot = |a: [f64; 3], b: [f64; 3]| a.into_iter().zip(b).map(|(a, b)| a * b).sum::<f64>();
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in points {
        let q = std::array::from_fn(|i| p[i] - eye[i]);
        for (i, axis) in [x, y, z].into_iter().enumerate() {
            let v = dot(q, axis);
            lo[i] = lo[i].min(v);
            hi[i] = hi[i].max(v);
        }
        assert!(dot(q, x).abs() <= width / 2. + 1e-6);
        assert!(dot(q, y).abs() <= height / 2. + 1e-6);
        assert!(dot(q, z) > 0. && dot(q, z) < 2. * d);
    }
    assert!((width - 1.1 * (hi[0] - lo[0])).abs() < 1e-6);
    assert!((height - 1.1 * (hi[1] - lo[1])).abs() < 1e-6);
    let diagonal = (0..3).map(|i| (hi[i] - lo[i]).powi(2)).sum::<f64>().sqrt();
    assert!((d - 2. * diagonal).abs() < 1e-6);
    let mapped = *view
        .contents
        .iter()
        .find(|&&id| is_a(doc, id, "mapped_item"))
        .unwrap();
    let styled = doc
        .referrers(mapped)
        .iter()
        .copied()
        .find(|&id| is_a(doc, id, "styled_item"))
        .unwrap();
    let styles = common::pmi_usage::attr(doc, styled, "styled_item", "styles");
    let Some(Attribute::List(styles)) = styles else {
        panic!("styles")
    };
    let Attribute::EntityRef(style) = styles[0] else {
        panic!("style")
    };
    assert_eq!(
        test_attribute(doc, style, "presentation_style_assignment", "styles"),
        Some(&Attribute::List(vec![Attribute::Typed {
            type_name: "NULL_STYLE".into(),
            value: Box::new(Attribute::Enum("NULL".into()))
        }]))
    );
    assert!(doc.referrers(styled).iter().any(|id| test_attribute(
        doc,
        *id,
        "representation",
        "name"
    ) == Some(&Attribute::String(
        "Notes part styling".into()
    ))));
    let source = reference(mapped, "mapped_item", "mapping_source");
    assert_eq!(
        reference(source, "representation_map", "mapping_origin"),
        reference(mapped, "mapped_item", "mapping_target")
    );
    let relation = doc
        .ids()
        .find(|&id| {
            is_a(doc, id, "mechanical_design_and_draughting_relationship")
                && common::pmi_usage::reference(doc, id, "representation_relationship", "rep_1")
                    == Some(view.representation)
        })
        .unwrap();
    let global = reference(relation, "representation_relationship", "rep_2");
    assert_eq!(
        test_attribute(doc, global, "representation", "name"),
        Some(&Attribute::String("PMI callouts".into()))
    );
    assert!(refs_of(doc, global).contains(&plane));
    let reopened = open_bytes(w.doc.bytes().to_vec());
    let again = written(&reopened, &w.read.parts[0]);
    let views = views_but_callouts(&again.read.saved_views);
    assert_eq!(views.len(), 1);
    assert!(views[0].is_default);
    let removed = write(&reopened, &[(PartId(0), PartPmi::default())], Mode::Remove).unwrap();
    assert!(removed.read.saved_views.is_empty());
    for id in [
        view.id,
        view.camera,
        view.representation,
        volume,
        win,
        mapped,
        source,
        relation,
    ] {
        assert!(removed.doc.get(id).is_none(), "owned #{id} remains");
    }
}

#[cfg(feature = "presentation")]
#[test]
fn notes_add_keeps_existing_default_and_reports_an_ordinary_view() {
    let w = written(&gap_spool(), &settings_pmi());
    let model = views_but_callouts(&w.read.saved_views)[0].representation;
    let RawEntity::Simple {
        name, attributes, ..
    } = w.doc.get(model).unwrap()
    else {
        panic!("model")
    };
    let mut values = attributes.clone();
    values[0] = Attribute::String("Imported default".into());
    let mut edit = haecceity::p21::Edit::new();
    edit.replace(model, haecceity::p21::simple(name, values));
    let before = open_bytes(w.doc.apply(&edit).unwrap().bytes);
    let p = {
        let mut built = PartPmi::default();
        built.attributes = part_notes();
        built
    };
    let added = write(&before, &[(PartId(0), p)], Mode::Add).unwrap();
    for id in before.doc.ids() {
        assert_same_record(&before.doc, &added.doc, id);
    }
    assert_eq!(
        added
            .read
            .saved_views
            .iter()
            .filter(|v| v.is_default)
            .count(),
        1
    );
    let views = views_but_callouts(&added.read.saved_views);
    assert_eq!(views.len(), 2);
    assert!(!views[1].is_default);
    assert!(
        added
            .report
            .saved_view_findings
            .iter()
            .any(|f| f.kind == FindingKind::Fact && f.detail.contains("ordinary saved view"))
    );
    assert!(haecceity::express_rules::check_all(&added.doc).is_empty());
}

#[cfg(feature = "presentation")]
#[test]
fn notes_on_several_planes_leave_add_views_unchanged_and_report_a_fact() {
    let w = written(&gap_spool(), &settings_pmi());
    let plane = w
        .doc
        .ids()
        .find(|&id| {
            common::pmi_usage::is_a(&w.doc, id, "annotation_plane")
                && test_attribute(&w.doc, id, "representation_item", "name")
                    == Some(&Attribute::String("General notes".into()))
        })
        .unwrap();
    let surface = common::pmi_usage::reference(&w.doc, plane, "styled_item", "item").unwrap();
    let pos =
        common::pmi_usage::reference(&w.doc, surface, "elementary_surface", "position").unwrap();
    let point = common::pmi_usage::reference(&w.doc, pos, "placement", "location").unwrap();
    let mut edit = haecceity::p21::Edit::new();
    // Parallel, distinct planes still count as several planes.
    edit.replace(
        point,
        haecceity::p21::simple(
            "CARTESIAN_POINT",
            vec![
                Attribute::String("".into()),
                Attribute::List(vec![
                    Attribute::Real(0.),
                    Attribute::Real(17.),
                    Attribute::Real(0.),
                ]),
            ],
        ),
    );
    let before = open_bytes(w.doc.apply(&edit).unwrap().bytes);
    let p = {
        let mut built = PartPmi::default();
        built.attributes = part_notes();
        built
    };
    let added = write(&before, &[(PartId(0), p)], Mode::Add).unwrap();
    for id in before.doc.ids() {
        assert_same_record(&before.doc, &added.doc, id);
    }
    // The views are as they were: the added callouts go in the written "PMI callouts" view
    // (#418), not a view of their own.
    assert_eq!(
        views_but_callouts(&added.read.saved_views),
        views_but_callouts(&w.read.saved_views)
    );
    assert_eq!(added.read.saved_views.len(), w.read.saved_views.len());
    assert!(
        added
            .report
            .saved_view_findings
            .iter()
            .any(|f| f.kind == FindingKind::Fact
                && f.detail
                    == "general notes span several planes; no Notes saved view was written")
    );
}

#[cfg(all(feature = "presentation", feature = "json-import"))]
#[test]
fn source_general_notes_on_several_planes_have_no_notes_view() {
    let (doc, defs, semantic) = common::pmi_source::cube();
    let source = common::pmi_source::input(&semantic);
    let (bytes, report) = haecceity::json::write_with_presentation(
        &doc,
        &defs,
        &[(PartId(0), semantic)],
        PresentationPolicy::RemovePresentation,
        &[(PartId(0), source)],
    )
    .unwrap();
    let f = open_bytes(bytes);
    let read = pmi::read(&f.doc, &f.parts).unwrap();
    assert!(views_but_callouts(&read.saved_views).is_empty());
    assert!(
        report
            .saved_view_findings
            .iter()
            .any(|f| f.kind == FindingKind::Fact
                && f.detail.contains("general notes span several planes"))
    );
    common::pmi_conformance::assert_conforms(&f.doc);
}

#[cfg(feature = "presentation")]
#[test]
fn foreign_saved_view_camera_survives_without_duplicating_replaced_ink() {
    let w = written(&gap_spool(), &settings_pmi());
    let view = views_but_callouts(&w.read.saved_views)[0].clone();
    let RawEntity::Simple {
        name, attributes, ..
    } = w.doc.get(view.representation).unwrap()
    else {
        panic!("model")
    };
    let mut values = attributes.clone();
    values[0] = Attribute::String("Imported view".into());
    let mut edit = haecceity::p21::Edit::new();
    edit.replace(view.representation, haecceity::p21::simple(name, values));
    let before = open_bytes(w.doc.apply(&edit).unwrap().bytes);
    for (mode, p) in [
        (Mode::Replace, settings_pmi()),
        (Mode::Remove, PartPmi::default()),
    ] {
        let after = write(&before, &[(PartId(0), p)], mode).unwrap();
        let kept = after
            .read
            .saved_views
            .iter()
            .find(|v| v.id == view.id)
            .unwrap();
        assert_eq!(kept.name, view.name);
        assert_eq!(kept.camera, view.camera);
        assert_eq!(kept.is_default, view.is_default);
        assert_same_record(&before.doc, &after.doc, view.camera);
        if mode == Mode::Remove {
            assert!(kept.contents.iter().all(|id| !common::pmi_usage::is_a(
                &after.doc,
                *id,
                "annotation_plane"
            )));
        }
        assert_eq!(
            after
                .read
                .saved_views
                .iter()
                .filter(|v| v.is_default)
                .count(),
            1
        );
    }
}

#[cfg(feature = "presentation")]
fn assert_same_record(before: &Document, after: &Document, id: u64) {
    if extends_written_callouts(before, after, id) {
        return;
    }
    match (before.get(id).unwrap(), after.get(id).unwrap()) {
        (
            RawEntity::Simple {
                name: a,
                attributes: x,
                ..
            },
            RawEntity::Simple {
                name: b,
                attributes: y,
                ..
            },
        ) => {
            assert_eq!(a, b);
            assert_eq!(x, y);
        }
        (RawEntity::Complex { parts: a, .. }, RawEntity::Complex { parts: b, .. }) => {
            assert_eq!(a.len(), b.len());
            for (a, b) in a.iter().zip(b) {
                assert_eq!(a.name, b.name);
                assert_eq!(a.attributes, b.attributes);
            }
        }
        _ => panic!("record #{id} changed its mapping"),
    }
}

#[cfg(all(feature = "presentation", feature = "json-import"))]
#[test]
fn coplanar_source_general_notes_share_one_saved_view_plane() {
    let (doc, defs, semantic) = common::pmi_source::cube();
    let mut source = common::pmi_source::input(&semantic);
    let mut graphic = source.items[&semantic.ids["notes"][1]][0].clone();
    graphic.text_placements[0].origin = [180., 110., 70.];
    source
        .items
        .insert(semantic.ids["notes"][2].clone(), vec![graphic]);
    let (bytes, report) = haecceity::json::write_with_presentation(
        &doc,
        &defs,
        &[(PartId(0), semantic)],
        PresentationPolicy::RemovePresentation,
        &[(PartId(0), source)],
    )
    .unwrap();
    assert!(report.saved_view_findings.is_empty());
    let f = open_bytes(bytes);
    let read = pmi::read(&f.doc, &f.parts).unwrap();
    let views = views_but_callouts(&read.saved_views);
    assert_eq!(views.len(), 1);
    let view = &views[0];
    assert_eq!(view.name, "Notes");
    assert!(view.is_default);
    assert_eq!(view.contents.len(), 5);
    assert_notes_view_window_and_callout_membership(&f.doc, view);
    let plane = view
        .contents
        .iter()
        .copied()
        .find(|&id| common::pmi_usage::is_a(&f.doc, id, "annotation_plane"))
        .unwrap();
    let Some(Attribute::List(elements)) =
        test_attribute(&f.doc, plane, "annotation_plane", "elements")
    else {
        panic!("elements")
    };
    assert_eq!(
        elements.len(),
        2,
        "both general notes share the referenced plane"
    );
    assert!(haecceity::express_rules::check_all(&f.doc).is_empty());
    common::pmi_conformance::assert_conforms(&f.doc);
}

#[cfg(all(feature = "presentation", feature = "json-import"))]
#[test]
fn foreign_saved_views_do_not_orphan_semantic_placeholders() {
    let f = open_bytes(common::pmi_source::written());
    // The fixture has source placeholders in a global model. Give that model
    // an imported camera-only saved view, exercising the pre-edition-2 route.
    let model = f
        .doc
        .ids()
        .find(|&id| common::pmi_usage::is_a(&f.doc, id, "draughting_model"))
        .unwrap();
    let context =
        common::pmi_usage::reference(&f.doc, model, "representation", "context_of_items").unwrap();
    let point = f.doc.ids().find(|&id|common::pmi_usage::is_a(&f.doc,id,"cartesian_point") && matches!(test_attribute(&f.doc,id,"cartesian_point","coordinates"),Some(Attribute::List(v)) if v.len()==3)).unwrap();
    let n = f.doc.max_id() + 1;
    let lines = format!(
        "#{n}=AXIS2_PLACEMENT_3D('',#{point},$,$);\n#{}=CARTESIAN_POINT('',(-10.,-10.));\n#{}=AXIS2_PLACEMENT_2D('',#{},$);\n#{}=PLANAR_BOX('',20.,20.,#{});\n#{}=VIEW_VOLUME(.PARALLEL.,#{point},40.,0.,.F.,80.,.F.,.T.,#{});\n#{}=CAMERA_MODEL_D3('Imported',#{n},#{});\n#{}=DRAUGHTING_MODEL('Imported',(#{}),#{context});\n",
        n + 1,
        n + 2,
        n + 1,
        n + 3,
        n + 2,
        n + 4,
        n + 3,
        n + 5,
        n + 4,
        n + 6,
        n + 5
    );
    let mut text = String::from_utf8(f.doc.bytes().to_vec()).unwrap();
    let end = text.rfind("ENDSEC;").unwrap();
    text.insert_str(end, &lines);
    let before = open_bytes(text.into_bytes());
    let mut edit = haecceity::p21::Edit::new();
    let RawEntity::Simple {
        name, attributes, ..
    } = before.doc.get(n + 6).unwrap()
    else {
        panic!("model")
    };
    let mut values = attributes.clone();
    let mut items = vec![Attribute::EntityRef(n + 5)];
    let Some(Attribute::List(contents)) =
        test_attribute(&before.doc, model, "representation", "items")
    else {
        panic!("items")
    };
    items.extend(contents.clone());
    values[1] = Attribute::List(items);
    edit.replace(n + 6, haecceity::p21::simple(name, values));
    let before = open_bytes(before.doc.apply(&edit).unwrap().bytes);
    let read = pmi::read(&before.doc, &before.parts).unwrap();
    let after = write(
        &before,
        &[(PartId(0), read.parts[0].clone())],
        Mode::Replace,
    )
    .unwrap();
    common::pmi_conformance::assert_conforms(&after.doc);
    assert!(
        after
            .read
            .saved_views
            .iter()
            .any(|v| v.name == "Imported" && v.camera == n + 5)
    );
}

#[cfg(feature = "presentation")]
#[test]
fn add_reuses_owned_notes_model_and_camera_up_is_upright() {
    let w = written(&gap_spool(), &settings_pmi());
    let old = views_but_callouts(&w.read.saved_views)[0].clone();
    let before = open_bytes(w.doc.bytes().to_vec());
    let added = write(
        &before,
        &[(PartId(0), {
            let mut built = PartPmi::default();
            built.attributes = part_notes();
            built
        })],
        Mode::Add,
    )
    .unwrap();
    let views = views_but_callouts(&added.read.saved_views);
    assert_eq!(views.len(), 1);
    let view = &views[0];
    assert_eq!(view.id, old.id);
    assert_eq!(view.representation, old.representation);
    assert!(view.is_default);
    assert_ne!(view.camera, old.camera);
    assert_eq!(
        added
            .doc
            .ids()
            .filter(
                |id| test_attribute(&added.doc, *id, "representation", "name")
                    == Some(&Attribute::String("Notes".into()))
            )
            .count(),
        1
    );
    assert_notes_add_preserves_other_bytes(&before.doc, &old, &added);
    assert_notes_view_window_and_callout_membership(&added.doc, view);
    let planes: Vec<_> = view
        .contents
        .iter()
        .filter(|id| common::pmi_usage::is_a(&added.doc, **id, "annotation_plane"))
        .collect();
    assert_eq!(
        planes.len(),
        2,
        "reuse retains the old and added notes planes"
    );
    assert!(haecceity::express_rules::check_all(&added.doc).is_empty());
    let f = open_bytes(added.doc.bytes().to_vec());
    let removed = write(&f, &[(PartId(0), PartPmi::default())], Mode::Remove).unwrap();
    assert!(removed.read.saved_views.is_empty());
}

#[cfg(feature = "presentation")]
#[test]
fn edition_one_add_notes_succeeds_without_upgrading_or_repairing_source() {
    let f = fixture("ap242/nist/nist_ctc_01_asme1_ap242-e1.stp.gz");
    let added = write(
        &f,
        &[(PartId(0), {
            let mut built = PartPmi::default();
            built.attributes = part_notes();
            built
        })],
        Mode::Add,
    )
    .unwrap();
    assert_eq!(
        added.doc.file_schema().unwrap(),
        f.doc.file_schema().unwrap()
    );
    assert!(added.report.repairs.is_empty());
    assert!(added.added().iter().all(|id| !common::pmi_usage::is_a(
        &added.doc,
        *id,
        "model_geometric_view"
    )));
    assert!(
        added
            .report
            .saved_view_findings
            .iter()
            .any(|f| f.kind == FindingKind::Fact && f.detail.contains("edition 1 retained"))
    );
    for id in f.doc.ids() {
        assert_same_record(&f.doc, &added.doc, id);
    }
}

#[cfg(feature = "presentation")]
#[test]
fn nist_replace_presentation_counts_match_main() {
    use common::pmi_usage::is_a;
    // #395: one generated symbol per datum target, and a second occurrence on the
    // surface for each point, circle, rectangle and circular-curve target. #407: a source
    // callout the replacement takes a part of goes whole (CTC-02's note Text.1, one of
    // FTC-06's and six of STC-10's had stayed without it: 37 → 36, 64 → 63, 96 → 90 kept
    // callouts, their occurrences and parts removed with them). #416: each written callout
    // holds its placeholder where the file's edition has them (the last term; none in
    // edition 1, CTC-01 and CTC-05; CTC-03's and FTC-06's kept callout has NIST's own).
    // #454: FTC-06's surface profile #348 is read (on the whole part), so its
    // callout #2017 and its presentation go with the replacement: 2081 → 2110 removed.
    for (name, callouts, occurrences, removed) in [
        ("nist_ctc_01_asme1_ap242-e1", 21, 21, 487),
        ("nist_ctc_02_asme1_ap242-e2", 36 + 9, 36 + 9 + 9 + 45, 1492),
        ("nist_ctc_03_asme1_ap242-e2", 29, 30 + 28, 939),
        ("nist_ctc_05_asme1_ap242", 20 + 2, 40 + 2 + 2, 96),
        ("nist_ftc_06_asme1_ap242-e2", 63 + 6, 64 + 6 + 2 + 68, 2110),
        ("nist_stc_10_asme1_ap242-e2", 90, 90 + 90, 2635),
    ] {
        let input = fixture(&format!("ap242/nist/{name}.stp.gz"));
        let mut p = pmi::read(&input.doc, &input.parts).unwrap().parts;
        let w = loop {
            let request: Vec<_> = p
                .iter()
                .enumerate()
                .map(|(i, p)| (PartId(i), p.clone()))
                .collect();
            match write(&input, &request, Mode::Replace) {
                Ok(w) => break w,
                Err(WriteError::Refused(rs)) => {
                    for (i, p) in p.iter_mut().enumerate() {
                        *p = pmi::without(
                            p,
                            &rs.iter()
                                .filter(|r| r.part == PartId(i))
                                .map(|r| r.item)
                                .collect::<Vec<_>>(),
                        );
                    }
                }
                Err(e) => panic!("{name}: {e}"),
            }
        };
        assert_eq!(
            w.doc
                .ids()
                .filter(|id| is_a(&w.doc, *id, "draughting_callout"))
                .count(),
            callouts,
            "{name}"
        );
        assert_eq!(
            w.doc
                .ids()
                .filter(|id| [
                    "annotation_curve_occurrence",
                    "tessellated_annotation_occurrence",
                    "annotation_placeholder_occurrence"
                ]
                .iter()
                .any(|ty| is_a(&w.doc, *id, ty)))
                .count(),
            occurrences,
            "{name}"
        );
        assert_eq!(w.report.presentation_removed.len(), removed, "{name}");
    }
}

#[cfg(feature = "presentation")]
#[test]
fn edition_one_replace_skips_optional_view_when_upgrade_cannot_validate() {
    let f = fixture("ap242/nist/nist_ctc_01_asme1_ap242-e1.stp.gz");
    // Preserve an existing nonintegral legacy literal: R3 cannot repair it for
    // edition 4. Optional presentation must not turn that into a write refusal.
    let id = f.doc.max_id() + 1;
    let mut text = String::from_utf8(f.doc.bytes().to_vec()).unwrap();
    let end = text.rfind("ENDSEC;").unwrap();
    text.insert_str(
        end,
        &format!("#{id}=INTEGER_REPRESENTATION_ITEM('legacy',1.5);\n"),
    );
    let f = open_bytes(text.into_bytes());
    let p = {
        let mut built = PartPmi::default();
        built.attributes = part_notes();
        built
    };
    let w = write(&f, &[(PartId(0), p)], Mode::Replace).unwrap();
    assert_eq!(w.doc.file_schema().unwrap(), f.doc.file_schema().unwrap());
    assert_same_record(&f.doc, &w.doc, id);
    assert!(w.report.repairs.is_empty());
    assert!(
        w.report
            .saved_view_findings
            .iter()
            .any(|f| f.kind == FindingKind::Fact && f.detail.contains("edition 1 retained"))
    );
    assert!(!w.added().iter().any(|id| common::pmi_usage::is_a(
        &w.doc,
        *id,
        "model_geometric_view"
    )));
}

#[cfg(feature = "presentation")]
#[test]
fn edition_one_replace_without_a_notes_view_keeps_schema_and_literals() {
    use common::pmi_usage::{is_a, reference};
    for (model_name, plane_name, finding) in [
        (
            "Foreign notes",
            "General notes",
            "general notes span several planes",
        ),
        (
            "Notes",
            "Unrelated",
            "existing Notes draughting model retained",
        ),
    ] {
        let f = fixture("ap242/nist/nist_ctc_01_asme1_ap242-e1.stp.gz");
        let context = f
            .doc
            .ids()
            .find(|id| is_a(&f.doc, *id, "geometric_representation_context"))
            .unwrap();
        let style = f
            .doc
            .ids()
            .find(|id| is_a(&f.doc, *id, "presentation_style_assignment"))
            .unwrap();
        let n = f.doc.max_id() + 1;
        // Independent foreign note ink survives Replace; its Z-normal plane
        // differs from the writer's Y-normal notes plane. The alternate case
        // reserves the Notes model name without adding another notes plane.
        let records = format!(
            "#{n}=CARTESIAN_POINT('',(0.,0.,0.));\n#{}=CARTESIAN_POINT('',(1.,0.,0.));\n#{}=POLYLINE('',(#{n},#{}));\n#{}=ANNOTATION_CURVE_OCCURRENCE('',(#{style}),#{});\n#{}=DRAUGHTING_CALLOUT('',(#{}));\n#{}=AXIS2_PLACEMENT_3D('',#{n},$,$);\n#{}=PLANE('',#{});\n#{}=ANNOTATION_PLANE('{plane_name}',(#{style}),#{},(#{}));\n#{}=DRAUGHTING_MODEL('{model_name}',(#{}),#{context});\n",
            n + 1,
            n + 2,
            n + 1,
            n + 3,
            n + 2,
            n + 4,
            n + 3,
            n + 5,
            n + 6,
            n + 5,
            n + 7,
            n + 6,
            n + 4,
            n + 8,
            n + 7
        );
        let mut text = String::from_utf8(f.doc.bytes().to_vec()).unwrap();
        let end = text.rfind("ENDSEC;").unwrap();
        text.insert_str(end, &records);
        let input = open_bytes(text.into_bytes());
        let w = write(
            &input,
            &[(PartId(0), {
                let mut built = PartPmi::default();
                built.attributes = part_notes();
                built
            })],
            Mode::Replace,
        )
        .unwrap();
        assert_eq!(
            w.doc.file_schema().unwrap(),
            input.doc.file_schema().unwrap()
        );
        assert!(matches!(w.report.schema, SchemaChange::Kept(_)));
        assert!(
            w.report.repairs.is_empty(),
            "{model_name}: no R3 repairs without a view"
        );
        assert!(w.read.saved_views.iter().all(|v| v.name != "Notes"));
        assert!(
            w.report
                .saved_view_findings
                .iter()
                .any(|f| f.kind == FindingKind::Fact && f.detail.contains(finding))
        );
        for id in n..=n + 8 {
            assert_eq!(
                &input.doc.bytes()[input.doc.span(id).unwrap()],
                &w.doc.bytes()[w.doc.span(id).unwrap()]
            );
        }
        // Pin one original integral REAL that would be repaired by R3.
        let integer = input
            .doc
            .ids()
            .find(|id| {
                is_a(&input.doc, *id, "integer_representation_item")
                    && matches!(
                        test_attribute(&input.doc, *id, "literal_number", "the_value"),
                        Some(Attribute::Real(_))
                    )
            })
            .unwrap();
        assert_eq!(
            &input.doc.bytes()[input.doc.span(integer).unwrap()],
            &w.doc.bytes()[w.doc.span(integer).unwrap()]
        );
        assert_eq!(
            reference(&w.doc, n + 8, "representation", "context_of_items"),
            Some(context)
        );
    }
}

#[test]
fn material_identifier_fallback_is_nonempty_and_preserves_separate_name_presence() {
    for name in [None, Some("Alu_G6061_T6"), Some("Aluminium 6061 T6")] {
        let p = {
            let mut built = PartPmi::default();
            built.material = Some({
                let mut built = Material::new("Alu_G6061_T6".into());
                built.name = name.map(str::to_owned);
                built
            });
            built
        };
        let w = written(&gap_spool(), &p);
        assert_eq!(w.read.parts[0].material, p.material);
        let item = w
            .added()
            .into_iter()
            .find(|id| {
                test_attribute(&w.doc, *id, "representation_item", "name")
                    == Some(&Attribute::String("Alu_G6061_T6".into()))
                    && common::pmi_usage::is_a(&w.doc, *id, "descriptive_representation_item")
            })
            .unwrap();
        assert_eq!(
            test_attribute(
                &w.doc,
                item,
                "descriptive_representation_item",
                "description"
            ),
            Some(&Attribute::String(name.unwrap_or("Alu_G6061_T6").into()))
        );
        assert!(haecceity::express_rules::check_all(&w.doc).is_empty());
        let before = open_bytes(w.doc.bytes().to_vec());
        let again = written(&before, &w.read.parts[0]);
        assert_eq!(again.read.parts[0].material, p.material);
        assert_verified(&before, &again, &p);
    }
}

/// Two derived axes of one CTC-02 hole's stages, each with an equal explicit
/// `cartesian_point` (Specify's far-step depths both start at the axis point on the sloping
/// far face): each derived aspect identifies its own point item, so the write keeps
/// item_identified_representation_usage UR1, and each reads back with its point.
#[test]
fn derived_aspects_with_equal_supplemental_points_write_and_read_back() {
    let f = fixture("ap242/nist/nist_ctc_02_asme1_ap242-e2.stp.gz");
    // Two coaxial stage cylinders (r 57.5 and r 37.5) on the axis x = 0, z = -140.
    let face = |id: u64| f.parts[0].faces.iter().position(|&x| x == id).unwrap();
    let stages = [face(2616), face(2956)];
    let depth = |from: usize, to: usize| {
        let mut built = Dimension::new(
            DimensionKind::Location {
                from: FeatureId(from),
                to: FeatureId(to),
                kind: LocationKind::LinearDistance,
                path: None,
                directed: false,
                angle: None,
            },
            DimTolerance::None,
        );
        built.nominal = Some(mm("10"));
        built
    };
    let mut p = PartPmi::default();
    p.features = vec![
        faces(&[stages[0]]),
        faces(&[stages[1]]),
        Feature::Derived {
            kind: DerivedKind::Derived,
            from: vec![FeatureId(0)],
            geometry: None,
        },
        Feature::Derived {
            kind: DerivedKind::Derived,
            from: vec![FeatureId(1)],
            geometry: None,
        },
    ];
    p.dimensions = vec![depth(2, 3)];
    // The computed axes, as the reader derives them.
    let computed: Vec<DerivedGeometry> = {
        let w = write(&f, &[(PartId(0), p.clone())], Mode::Replace).unwrap();
        let r = &w.read.parts[0];
        r.features
            .iter()
            .filter_map(|x| match x {
                Feature::Derived {
                    geometry: Some(g), ..
                } => Some(r.derived_geometry[g.0].clone()),
                _ => None,
            })
            .collect()
    };
    assert_eq!(computed.len(), 2);
    let point = || {
        let coordinates = ["0.", "44.913289501", "-140."]
            .iter()
            .map(|c| GeometryValue::Real(dec(c)))
            .collect();
        let mut item = GeometryItem::default();
        item.leaves = vec![(
            "CARTESIAN_POINT".into(),
            vec![
                GeometryValue::Text(String::new()),
                GeometryValue::List(coordinates),
            ],
        )];
        let mut g = Geometry::new(item);
        g.length_unit = Some(LengthUnit::Millimetre);
        g
    };
    p.geometry = vec![point(), point()];
    p.derived_geometry = computed
        .into_iter()
        .enumerate()
        .map(|(i, mut g)| {
            g.supplemental = vec![GeometryId(i)];
            g
        })
        .collect();
    for (i, d) in [2, 3].into_iter().enumerate() {
        let Feature::Derived { geometry, .. } = &mut p.features[d] else {
            unreachable!()
        };
        *geometry = Some(DerivedGeometryId(i));
    }
    let w = written(&f, &p);
    let r = &w.read.parts[0];
    let points: Vec<_> = r
        .derived_geometry
        .iter()
        .map(|g| {
            assert_eq!(g.supplemental.len(), 1);
            &r.geometry[g.supplemental[0].0]
        })
        .collect();
    assert_eq!(points.len(), 2);
    assert!(points.iter().all(|g| g.item == point().item), "{points:?}");
    // Two equal point items, each identified once.
    let points: BTreeSet<u64> = w
        .added()
        .into_iter()
        .filter(|&id| w.names(id) == ["geometric_item_specific_usage"])
        .map(|id| w.text(id))
        .filter_map(|t| {
            let item: u64 = t
                .rsplit('#')
                .next()?
                .trim_end_matches([')', ';'])
                .parse()
                .ok()?;
            (w.names(item) == ["cartesian_point"]).then_some(item)
        })
        .collect();
    assert_eq!(points.len(), 2);
}

/// #406: the writer's choices do not hang on rounding noise. every_kind written from its part
/// turned by a picoradian (every point and direction moved in its last bits, as another
/// platform's libm moves them) writes the same entities, every number within a part in 1e6:
/// no callout changes its hole, rim, side or slot. (Before #406's fix a datum symbol moved
/// 80 mm.) Bit-for-bit agreement across platforms is `written_files_are_the_writers_current_output`
/// on each CI platform.
#[cfg(feature = "presentation")]
#[test]
fn written_choices_do_not_depend_on_rounding_noise() {
    let input = spool().doc.bytes().to_vec();
    let turned = |turn: f64, axes: (usize, usize)| {
        let text = String::from_utf8(input.clone()).unwrap();
        let mut out = String::new();
        for line in text.lines() {
            let entity = ["DIRECTION('',(", "CARTESIAN_POINT('',("]
                .into_iter()
                .find_map(|kind| line.split_once(kind).map(|(id, rest)| (id, kind, rest)));
            match entity {
                Some((id, kind, rest)) if rest.ends_with("));") => {
                    let v: Vec<f64> = rest
                        .trim_end_matches("));")
                        .split(',')
                        .map(|v| v.trim().parse().unwrap())
                        .collect();
                    let mut w = v.clone();
                    let (i, j) = axes;
                    if v.len() == 3 {
                        w[i] = v[i] - turn * v[j];
                        w[j] = v[j] + turn * v[i];
                    }
                    let w: Vec<_> = w.iter().map(|x| format!("{x:.17E}")).collect();
                    out.push_str(&format!("{id}{kind}{}));", w.join(",")));
                }
                _ => out.push_str(line),
            }
            out.push('\n');
        }
        out.into_bytes()
    };
    // The entities the writer adds, as written.
    let added = |input: Vec<u8>| {
        let f = open_bytes(input);
        let first = f.doc.max_id();
        let text = String::from_utf8(every_kind_written(f)).unwrap();
        text.lines()
            .filter(|l| {
                l.strip_prefix('#')
                    .and_then(|l| l.split_once('='))
                    .and_then(|(id, _)| id.trim().parse::<u64>().ok())
                    .is_some_and(|id| id > first)
            })
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    // Every number within a part in 1e6 (absolute below 1), all else exact.
    let near = |a: &str, b: &str| {
        let split = |s: &str| -> Vec<String> {
            let mut parts = Vec::new();
            let mut cur = String::new();
            for c in s.chars() {
                if "(),".contains(c) {
                    parts.push(std::mem::take(&mut cur));
                    parts.push(c.to_string());
                } else {
                    cur.push(c);
                }
            }
            parts.push(cur);
            parts
        };
        let (x, y) = (split(a), split(b));
        x.len() == y.len()
            && x.iter().zip(&y).all(|(p, q)| {
                p == q
                    || match (p.parse::<f64>(), q.parse::<f64>()) {
                        (Ok(u), Ok(v)) => (u - v).abs() <= 1e-6 * u.abs().max(v.abs()).max(1.),
                        _ => false,
                    }
            })
    };
    let base = added(input.clone());
    let mut moved = Vec::new();
    for (turn, axes) in [
        (1e-12, (0, 1)),
        (-4e-12, (1, 2)),
        (1.2e-12, (0, 2)),
        (5e-12, (1, 2)),
    ] {
        let got = added(turned(turn, axes));
        assert_eq!(base.len(), got.len(), "turned {turn:e} about {axes:?}");
        moved.extend(
            base.iter()
                .zip(&got)
                .filter(|(a, b)| !near(a, b))
                .take(3)
                .map(|(a, b)| format!("{turn:e} {axes:?}: {a:.120} / {b:.120}")),
        );
    }
    assert!(moved.is_empty(), "{moved:#?}");
}

/// #407: a source callout goes whole or stays whole. CTC-02 rewritten with its targets only:
/// every source callout that is still there has every occurrence it had, and its annotation
/// plane, associations and representation links still name it; the note `Text.1`, whose
/// placeholder (anchor and leader) the replacement takes, is gone with all its parts (kept
/// without it, Solid Edge drew its text as a fan from the origin). And the written "PMI
/// callouts" model is a view with a camera, the front-top-right isometric from +X -Y +Z
/// (#417; Solid Edge opened the camera-less model from below).
#[cfg(feature = "presentation")]
#[test]
fn a_source_callout_goes_whole_and_the_written_view_has_a_camera() {
    use common::pmi_usage::{is_a, reference};
    let f = fixture("ap242/nist/nist_ctc_02_asme1_ap242-e2.stp.gz");
    let read = pmi::read(&f.doc, &f.parts).unwrap();
    let p = common::pmi_targets::with_occt_probes(common::pmi_targets::from_read(&read.parts[0]));
    let w = written(&f, &p);
    let contents = |doc: &Document, id: u64| match doc.get(id) {
        Some(RawEntity::Simple { attributes, .. }) => attributes.get(1).cloned(),
        _ => None,
    };
    let holders = |doc: &Document, id: u64| -> BTreeSet<u64> {
        doc.referrers(id)
            .iter()
            .copied()
            .filter(|&r| {
                ["draughting_model_item_association", "annotation_plane"]
                    .iter()
                    .chain(&["characterized_item_within_representation"])
                    .any(|ty| is_a(doc, r, ty))
            })
            .collect()
    };
    let mut kept = 0;
    for id in f
        .doc
        .ids()
        .filter(|&id| is_a(&f.doc, id, "draughting_callout"))
    {
        if w.doc.get(id).is_none() {
            continue;
        }
        kept += 1;
        assert_eq!(
            contents(&f.doc, id),
            contents(&w.doc, id),
            "callout #{id} kept without all its occurrences"
        );
        let lost: Vec<_> = holders(&f.doc, id)
            .into_iter()
            .filter(|r| w.doc.get(*r).is_none())
            .collect();
        assert!(lost.is_empty(), "callout #{id} kept without {lost:?}");
    }
    let names = |doc: &Document, name: &str| {
        doc.ids()
            .filter(|&id| {
                matches!(doc.get(id), Some(RawEntity::Simple { attributes, .. })
                    if attributes.first() == Some(&Attribute::String(name.into())))
            })
            .count()
    };
    assert!(names(&f.doc, "Text.1") > 0);
    assert_eq!(names(&w.doc, "Text.1"), 0, "Text.1 is removed completely");
    println!("{kept} source callouts kept whole");
    // It reads again as written (`written` asserts the read-back), and has its view.
    let view = w
        .read
        .saved_views
        .iter()
        .find(|v| v.name == "PMI callouts")
        .expect("the written model is a view");
    assert!(is_a(&w.doc, view.camera, "camera_model_d3"));
    let vrs = reference(
        &w.doc,
        view.camera,
        "camera_model_d3",
        "view_reference_system",
    )
    .unwrap();
    let axis = reference(&w.doc, vrs, "axis2_placement_3d", "axis").unwrap();
    let Some(RawEntity::Simple { attributes, .. }) = w.doc.get(axis) else {
        panic!("axis")
    };
    let Some(Attribute::List(ratios)) = attributes.get(1) else {
        panic!("ratios")
    };
    let third = 1. / 3f64.sqrt();
    for (r, want) in ratios.iter().zip([-third, third, -third]) {
        let Attribute::Real(x) = r else {
            panic!("real")
        };
        assert!((x - want).abs() < 1e-12, "{ratios:?}");
    }
}

/// #417: the written "PMI callouts" view looks at the part from the side its Notes view
/// faces, so the general notes read the right way round in it (Solid Edge showed them
/// mirrored from +X +Y +Z).
#[cfg(feature = "presentation")]
#[test]
fn the_callouts_view_looks_from_the_side_the_notes_face() {
    use common::pmi_usage::reference;
    let f = open(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/presentation/one-engine/mounting-plate.specify.step.gz"),
    );
    let read = pmi::read(&f.doc, &f.parts).unwrap();
    let w = written(&f, &read.parts[0]);
    let direction = |name: &str| -> [f64; 3] {
        let view = w
            .read
            .saved_views
            .iter()
            .find(|v| v.name == name)
            .unwrap_or_else(|| panic!("no {name} view"));
        let vrs = reference(
            &w.doc,
            view.camera,
            "camera_model_d3",
            "view_reference_system",
        )
        .unwrap();
        let axis = reference(&w.doc, vrs, "axis2_placement_3d", "axis").unwrap();
        let Some(RawEntity::Simple { attributes, .. }) = w.doc.get(axis) else {
            panic!("axis")
        };
        let Some(Attribute::List(ratios)) = attributes.get(1) else {
            panic!("ratios")
        };
        std::array::from_fn(|i| match ratios[i] {
            Attribute::Real(x) => x,
            _ => panic!("real"),
        })
    };
    let (callouts, notes) = (direction("PMI callouts"), direction("Notes"));
    let along: f64 = (0..3).map(|i| callouts[i] * notes[i]).sum();
    assert!(
        along > 0.5,
        "callouts view {callouts:?} against notes view {notes:?}"
    );
}

/// #459: an edition-1 file is held to the rules edition 1 declares. Edition 1 declares only WR1
/// on `item_identified_representation_usage`, so the UR1 collisions edition 4's rules find in
/// CTC-01 are not reported as the original's.
#[test]
fn edition_one_write_reports_no_rule_edition_one_lacks() {
    const UR1: &str = "item_identified_representation_usage.UR1";
    let f = fixture("ap242/nist/nist_ctc_01_asme1_ap242-e1.stp.gz");
    assert!(
        haecceity::express_rules::check_all(&f.doc)
            .iter()
            .any(|v| v.rule == UR1),
        "edition 4's UR1 finds collisions in the file"
    );
    let mut add = PartPmi::default();
    add.material = Some(Material::new("6061-T6".into()));
    let w = write(&f, &[(PartId(0), add)], Mode::Add).unwrap();
    assert!(
        !w.report
            .preexisting_rule_violations
            .iter()
            .any(|v| v.rule == UR1)
    );
}

/// #459: a write edition 1 allows is accepted though edition 4's UR1 would refuse it. A
/// `draughting_model_item_association` (an `item_identified_representation_usage`) added to
/// CTC-01 identifies a face in the part's shape representation; a datum on that face gets its
/// own usage of the same face in the same representation, a UR1 duplicate edition 1 does not
/// declare.
#[test]
fn edition_one_write_is_not_refused_by_rules_edition_one_lacks() {
    const UR1: &str = "item_identified_representation_usage.UR1";
    // #643 is the part's shape representation, #764 one of its faces no usage identifies and
    // #4269 the part's product_definition_shape.
    let base = fixture("ap242/nist/nist_ctc_01_asme1_ap242-e1.stp.gz");
    let text = String::from_utf8(base.doc.bytes().to_vec()).unwrap();
    let association = base.doc.max_id() + 1;
    let f = open_bytes(
        appended(
            &text,
            &format!("#{association}=DRAUGHTING_MODEL_ITEM_ASSOCIATION('','',#4269,#643,#764);"),
        )
        .into_bytes(),
    );
    let face = f.parts[0].faces.iter().position(|&id| id == 764).unwrap();
    let mut add = PartPmi::default();
    add.features = vec![faces(&[face])];
    add.datums = vec![datum("D", 0)];
    let w = write(&f, &[(PartId(0), add)], Mode::Add).unwrap();
    // Edition 4's UR1 would refuse it: the association and a new usage now share its key.
    let ur1: BTreeSet<u64> = haecceity::express_rules::check_all(&w.doc)
        .into_iter()
        .filter(|v| v.rule == UR1)
        .map(|v| v.id)
        .collect();
    assert!(ur1.contains(&association));
    assert!(ur1.iter().any(|&id| id > f.doc.max_id()));
    assert!(w.report.practice_schema_conflicts.is_empty());
}

/// #517: FTC-08's L1 and L2 labels were each linked to a read shape aspect and to one with no
/// geometry the reader skips. Replace dropped only the first link, so the source labels stayed
/// beside the generated L1 and L2. The source callouts left are the hatched L1–L2 region and
/// the general notes block, which no removed link presented directly.
#[test]
fn replace_drops_source_labels_half_linked_to_unread_aspects() {
    let f = fixture("ap242/nist/nist_ftc_08_asme1_ap242-e2.stp.gz");
    let read = pmi::read(&f.doc, &f.parts).unwrap();
    let w = write(&f, &[(PartId(0), read.parts[0].clone())], Mode::Replace)
        .unwrap_or_else(|e| panic!("{e}"));
    let kept: Vec<String> = w
        .doc
        .ids()
        .filter(|&id| id <= w.max && w.names(id) == ["draughting_callout"])
        .map(
            |id| match test_attribute(&w.doc, id, "representation_item", "name") {
                Some(Attribute::String(s)) => s.clone(),
                other => panic!("#{id}: {other:?}"),
            },
        )
        .collect();
    assert_eq!(kept, ["Note (55)", "Rectangular Region (61)"]);
}

/// #517: FTC-08's general notes block (#1238, NX's strokes) presents the semantic notes item
/// that replace writes again. The block stays and takes the notes: no generated callout draws
/// them a second time, nor after a second replace of the written file.
#[test]
fn replace_keeps_one_notes_callout_the_source_block() {
    let f = fixture("ap242/nist/nist_ftc_08_asme1_ap242-e2.stp.gz");
    let read = pmi::read(&f.doc, &f.parts).unwrap();
    let w = write(&f, &[(PartId(0), read.parts[0].clone())], Mode::Replace)
        .unwrap_or_else(|e| panic!("{e}"));
    let notes: Vec<u64> = w
        .doc
        .ids()
        .filter(|&id| w.names(id) == ["draughting_callout"])
        .filter(|&id| {
            let text = w.text(id);
            text.contains("NOTES (UNLESS") || text.contains("'General notes'")
        })
        .collect();
    assert!(notes.is_empty(), "generated notes callouts {notes:?}");
    assert_eq!(w.names(1238), ["draughting_callout"]);
    assert!(w.text(1238).contains("'Note (55)'"));
    // Specify saves again: replacing the written file with its own reading draws the notes
    // once still, and changes the block and the instance count not at all.
    let again = open_bytes(w.doc.bytes().to_vec());
    let w2 = write(
        &again,
        &[(PartId(0), w.read.parts[0].clone())],
        Mode::Replace,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let notes = w2
        .doc
        .ids()
        .filter(|&id| w2.names(id) == ["draughting_callout"])
        .filter(|&id| {
            let text = w2.text(id);
            text.contains("NOTES (UNLESS") || text.contains("'General notes'")
        })
        .count();
    assert_eq!(notes, 0);
    assert_eq!(w2.text(1238), w.text(1238));
    assert_eq!(w2.doc.ids().count(), w.doc.ids().count());
}

#[test]
fn latin1_note_roundtrips_character_for_character() {
    let text: String = ('\u{00C0}'..='\u{00FF}')
        .filter(|&c| !matches!(c, '×' | '÷'))
        .collect();
    let mut p = PartPmi::default();
    p.notes = vec![Note::new("general note".into(), text.clone())];
    let w = written(&spool(), &p);
    assert_eq!(
        w.read.parts[0].attributes[0].items[0].1,
        AttributeValue::Text(text)
    );
}

#[cfg(feature = "presentation")]
#[test]
fn unsupported_letter_in_note_is_refused_with_letter_and_text() {
    let text = "Gewinde prüfen, erős";
    let mut p = PartPmi::default();
    p.notes = vec![Note::new("general note".into(), text.into())];
    let Err(err) = write(&spool(), &[(PartId(0), p)], Mode::Replace) else {
        panic!("a note with an unsupported letter must be refused");
    };
    let WriteError::Refused(refusals) = err else {
        panic!("expected WriteError::Refused, got {err:?}");
    };
    assert_eq!(refusals.len(), 1);
    assert_eq!(refusals[0].part, PartId(0));
    assert_eq!(refusals[0].item, ItemRef::Note(0));
    assert!(refusals[0].why.contains('ő'), "{}", refusals[0].why);
    assert!(refusals[0].why.contains(text), "{}", refusals[0].why);
}

#[cfg(feature = "presentation")]
#[test]
fn unsupported_letters_across_two_parts_are_all_refused_in_order() {
    let f = fixture("ap242/assembly/assembly.step");
    assert_eq!(f.parts.len(), 2);
    let (t0, t1) = ("Erster Teil, erős", "Zweiter Teil, űr");
    let mut p0 = PartPmi::default();
    p0.notes = vec![Note::new("general note".into(), t0.into())];
    let mut p1 = PartPmi::default();
    p1.notes = vec![Note::new("general note".into(), t1.into())];
    let Err(err) = write(&f, &[(PartId(1), p1), (PartId(0), p0)], Mode::Replace) else {
        panic!("notes with unsupported letters on both parts must be refused");
    };
    let WriteError::Refused(refusals) = err else {
        panic!("expected WriteError::Refused, got {err:?}");
    };
    assert_eq!(refusals.len(), 2);
    assert_eq!(refusals[0].part, PartId(0));
    assert_eq!(refusals[0].item, ItemRef::Note(0));
    assert!(refusals[0].why.contains('ő'), "{}", refusals[0].why);
    assert!(refusals[0].why.contains(t0), "{}", refusals[0].why);
    assert_eq!(refusals[1].part, PartId(1));
    assert_eq!(refusals[1].item, ItemRef::Note(0));
    assert!(refusals[1].why.contains('ű'), "{}", refusals[1].why);
    assert!(refusals[1].why.contains(t1), "{}", refusals[1].why);
}

#[cfg(feature = "presentation")]
#[test]
fn unsupported_letter_in_shared_feature_datum_names_that_datum() {
    let mut p = PartPmi::default();
    p.features = vec![faces(&[0])];
    p.datums = vec![datum("A", 0), datum("Ő", 0)];
    let Err(err) = write(&spool(), &[(PartId(0), p)], Mode::Replace) else {
        panic!("a datum with an unsupported letter must be refused");
    };
    let WriteError::Refused(refusals) = err else {
        panic!("expected WriteError::Refused, got {err:?}");
    };
    assert_eq!(refusals.len(), 1);
    assert_eq!(refusals[0].part, PartId(0));
    assert_eq!(refusals[0].item, ItemRef::Datum(1));
    assert!(refusals[0].why.contains('Ő'), "{}", refusals[0].why);
}
