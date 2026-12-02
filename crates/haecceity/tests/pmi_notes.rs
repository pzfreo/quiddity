//! What the PMI reader holds for a note's presentation and an attribute set's property: the
//! callouts that present a note (PMI practice §7.3) and the faces they are attached to, and an
//! attribute set's property definition description and `general_property`. The expected values
//! are read off the Part 21 text of the committed fixtures by hand; each case cites its chain.

mod common;

use std::io::Read;

use haecceity::p21::Document;
use haecceity::pmi::{
    self, Anchor, AttributeSet, Callout, FaceIndex, Feature, FindingKind, GeneralProperty, Note,
    NoteOwner, PmiRead,
};
use haecceity::step::{PartDefinition, read_part_definitions};

fn file_bytes(rel: &str) -> Vec<u8> {
    let path = common::fixtures().join("ap242").join(rel);
    let raw = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(raw.as_slice())
        .read_to_end(&mut out)
        .unwrap();
    out
}

fn read_bytes(bytes: Vec<u8>) -> (PmiRead, Vec<PartDefinition>) {
    let parts = read_part_definitions(&bytes).expect("part definitions");
    let doc = Document::parse(bytes).expect("document");
    let r = pmi::read(&doc, &parts).expect("pmi");
    for p in &r.parts {
        p.validate().unwrap();
    }
    (r, parts)
}

fn read(rel: &str) -> (PmiRead, Vec<PartDefinition>) {
    read_bytes(file_bytes(rel))
}

/// The bolt with `extra` instances added before its `ENDSEC;` (its part definition is #5, its
/// shape #4, its shape representation #10 in context #399; #17, #105 and #197 are faces of its
/// solid; #407 is datum A; #451 an annotation occurrence; #539 its draughting model).
fn bolt_with(extra: &str) -> (PmiRead, Vec<PartDefinition>) {
    let text = String::from_utf8(file_bytes("specify/bolt_thread_knurl.step.gz")).unwrap();
    let at = text.rfind("ENDSEC;").unwrap();
    read_bytes(format!("{}{extra}\n{}", &text[..at], &text[at..]).into_bytes())
}

/// The part whose shape is `shape`.
fn part_of(defs: &[PartDefinition], shape: u64) -> usize {
    defs.iter().position(|d| d.shape == shape).unwrap()
}

/// The note (and its index) of part `p` whose property definition is `pdef`.
fn note(r: &PmiRead, p: usize, pdef: u64) -> &Note {
    let i = r.provenance.parts[p]
        .notes
        .iter()
        .position(|ids| ids.contains(&pdef))
        .unwrap_or_else(|| panic!("no note of #{pdef}"));
    &r.parts[p].notes[i]
}

/// The attribute set of part `p` whose property definition is `pdef`.
fn attribute(r: &PmiRead, p: usize, pdef: u64) -> &AttributeSet {
    let i = r.provenance.parts[p]
        .attributes
        .iter()
        .position(|ids| ids.contains(&pdef))
        .unwrap_or_else(|| panic!("no attribute set of #{pdef}"));
    &r.parts[p].attributes[i]
}

/// The faces of a callout's features, as the file's `ADVANCED_FACE` ids.
fn callout_faces(r: &PmiRead, defs: &[PartDefinition], p: usize, c: &Callout) -> Vec<u64> {
    let mut faces = Vec::new();
    for f in &c.features {
        let Feature::Items(items) = &r.parts[p].features[f.0] else {
            panic!("callout feature {} is not made of items", f.0);
        };
        for a in items {
            let Anchor::Face(FaceIndex(i)) = a else {
                panic!("callout feature {} has {a:?}", f.0);
            };
            faces.push(defs[p].faces[*i]);
        }
    }
    faces.sort_unstable();
    faces
}

/// Notes attach to faces only through links the file states. specify-core's pre-release files
/// write each thread or knurl note on the part, followed by an aspect naming its face that its
/// callout's `draughting_model_item_association` relates to; nothing links the note to that
/// aspect (only the order written did), so the note stays on the part with no callout. A note
/// stated on such an aspect (its property definition's `definition`) is on its faces and has
/// the callout related to the aspect.
#[test]
fn notes_take_faces_and_callouts_only_by_stated_links() {
    // (file, part shape, note's property definition): each note's aspect is unlinked.
    let cases: [(&str, u64, u64); 8] = [
        ("bolt_thread_knurl", 4, 444),
        ("bolt_thread_knurl", 4, 475),
        ("assembly_plate_pin", 34, 1526),
        ("assembly_plate_pin", 971, 1621),
        ("thumbwheel_thread_knurl", 4, 689),
        ("thumbwheel_thread_knurl", 4, 722),
        ("thumbwheel_thread_knurl", 4, 749),
        ("string_post_tapped", 4, 3157),
    ];
    for (file, shape, pdef) in cases {
        let (r, defs) = read(&format!("specify/{file}.step.gz"));
        let n = note(&r, part_of(&defs, shape), pdef);
        assert_eq!(n.on, None, "{file} #{pdef}");
        assert!(n.callouts.is_empty(), "{file} #{pdef}: {:?}", n.callouts);
    }
    // No note of any specify-core file has a callout.
    for file in [
        "assembly_plate_pin",
        "bolt_thread_knurl",
        "bracket_positions",
        "nist_ctc_01_merge",
        "spool_fits",
        "string_post_tapped",
        "thumbwheel_thread_knurl",
    ] {
        let (r, _) = read(&format!("specify/{file}.step.gz"));
        for (p, part) in r.parts.iter().enumerate() {
            for n in &part.notes {
                assert!(n.callouts.is_empty(), "{file} part {p}: {n:?}");
            }
        }
    }
    // The bolt's external-thread aspect #446 (usage #447 → #17; association #540 → callout
    // #452), with a note stated on it.
    let (r, defs) = bolt_with(
        "#2000=DESCRIPTIVE_REPRESENTATION_ITEM('surface finish','Ra 0.8');
#2001=REPRESENTATION('surface finish requirement',(#2000),#399);
#2002=PROPERTY_DEFINITION('manufacturing requirement','surface finish',#446);
#2003=PROPERTY_DEFINITION_REPRESENTATION(#2002,#2001);",
    );
    let n = note(&r, 0, 2002);
    assert_eq!(n.kind, "surface finish");
    assert_eq!(n.callouts.len(), 1, "{:?}", n.callouts);
    let c = &n.callouts[0];
    assert_eq!(c.name, "External thread requirement");
    assert_eq!(callout_faces(&r, &defs, 0, c), [17]);
    assert_eq!(n.on, Some(NoteOwner::Feature(c.features[0])));
    // The part note written before the aspect stays as it was.
    assert_eq!(note(&r, 0, 444).on, None);
}

/// An attribute set holds its property definition's description and its general property:
/// specify-core's structured requirements are described 'pmi-assist' and associated with
/// `general_property('', 'user defined attribute', $)`; NIST CTC-02's editable text has no
/// description (`$`) and its general property is named as the attribute; the writer's attribute
/// sets are described 'user defined attribute', their general property named as the attribute.
#[test]
fn attribute_sets_carry_their_description_and_general_property() {
    let uda = |name: &str| GeneralProperty::new(String::new(), name.into());
    // (file, property definition, its name; associations in each case's comment): each
    // property definition's description is 'pmi-assist', each general property
    // ('', 'user defined attribute', $).
    let cases: [(&str, u64, &str); 6] = [
        // #468 ← association #470 → #469.
        ("bolt_thread_knurl", 468, "external thread"),
        // #495 ← #497 → #496.
        ("bolt_thread_knurl", 495, "knurl"),
        // #715 → #716, #742 → #743, #773 → #774.
        ("thumbwheel_thread_knurl", 715, "internal thread"),
        ("thumbwheel_thread_knurl", 742, "knurl"),
        ("thumbwheel_thread_knurl", 773, "external thread"),
        // #3183 → #3184.
        ("string_post_tapped", 3183, "internal thread"),
    ];
    for (file, pdef, name) in cases {
        let (r, _) = read(&format!("specify/{file}.step.gz"));
        let a = attribute(&r, 0, pdef);
        assert_eq!(a.name, name, "{file} #{pdef}");
        assert_eq!(
            a.description.as_deref(),
            Some("pmi-assist"),
            "{file} #{pdef}"
        );
        assert_eq!(
            a.general_property,
            Some(uda("user defined attribute")),
            "{file} #{pdef}"
        );
    }
    // The assembly's two parts: plate #1551, pin #1647, each 'pmi-assist'.
    let (r, defs) = read("specify/assembly_plate_pin.step.gz");
    for (shape, pdef) in [(34, 1551), (971, 1647)] {
        let a = attribute(&r, part_of(&defs, shape), pdef);
        assert_eq!(a.description.as_deref(), Some("pmi-assist"), "#{pdef}");
        assert_eq!(a.general_property, Some(uda("user defined attribute")));
    }
    // NIST CTC-02: #22163 PROPERTY_DEFINITION('semantic text',$,#1554) ← #21932 → #21937
    // GENERAL_PROPERTY('','semantic text',$).
    let (r, _) = read("nist/nist_ctc_02_asme1_ap242-e2.stp.gz");
    let a = attribute(&r, 0, 22163);
    assert_eq!(a.description, None);
    assert_eq!(a.general_property, Some(uda("semantic text")));
    // Round-6 writer: single-face datum GISU ownership removes the extra carrier.
    // #6675 PROPERTY_DEFINITION('inspection','user defined attribute',#6519)
    // ← #6678 → #6674 GENERAL_PROPERTY('','inspection',$); #6681 'semantic
    // text' ← #6684 → #6680 GENERAL_PROPERTY('','semantic text',$).
    let (r, _) = read("write/every_kind.step.gz");
    for (pdef, name) in [(6675, "inspection"), (6681, "semantic text")] {
        let a = attribute(&r, 0, pdef);
        assert_eq!(a.description.as_deref(), Some("user defined attribute"));
        assert_eq!(a.general_property, Some(uda(name)), "#{pdef}");
    }
}

/// A callout related to the note's property definition is the note's, with the faces of the
/// part's shape aspects it is also related to; what cannot be held is reported, not dropped.
#[test]
fn a_callout_on_the_property_definition_and_what_is_not_held() {
    let (r, defs) = bolt_with(
        "#2000=DESCRIPTIVE_REPRESENTATION_ITEM('coating','Anodise');
#2001=REPRESENTATION('coating requirement',(#2000),#399);
#2002=PROPERTY_DEFINITION('manufacturing requirement','coating',#5);
#2003=PROPERTY_DEFINITION_REPRESENTATION(#2002,#2001);
#2004=SHAPE_ASPECT('coated','',#4,.T.);
#2005=GEOMETRIC_ITEM_SPECIFIC_USAGE('coated','',#2004,#10,#105);
#2006=DRAUGHTING_CALLOUT('Coating',(#451));
#2007=DRAUGHTING_MODEL_ITEM_ASSOCIATION('','',#2002,#539,#2006);
#2008=DRAUGHTING_MODEL_ITEM_ASSOCIATION('','',#2004,#539,#2006);
#2009=DRAUGHTING_MODEL_ITEM_ASSOCIATION('','',#407,#539,#2006);
#2010=DRAUGHTING_MODEL_ITEM_ASSOCIATION('','',#2002,#539,#10);
#2011=DRAUGHTING_CALLOUT('Coating, bare',(#451));
#2012=DRAUGHTING_MODEL_ITEM_ASSOCIATION('','',#2002,#539,#2011);",
    );
    let n = note(&r, 0, 2002);
    assert_eq!(n.kind, "coating");
    assert_eq!(n.on, None);
    // #2006: related to the note (#2007), to aspect #2004 (#2008, usage #2005 → #105), and to
    // datum A (#2009, no feature: reported); #2011: to the note alone.
    assert_eq!(n.callouts.len(), 2, "{:?}", n.callouts);
    assert_eq!(n.callouts[0].name, "Coating");
    assert_eq!(callout_faces(&r, &defs, 0, &n.callouts[0]), [105]);
    assert_eq!(n.callouts[1].name, "Coating, bare");
    assert!(n.callouts[1].features.is_empty());
    let found = |subject: u64| {
        r.findings
            .iter()
            .find(|f| f.ids.first() == Some(&subject))
            .unwrap_or_else(|| panic!("no finding on #{subject}: {:#?}", r.findings))
    };
    // #2009 relates the callout to datum A, which is not a feature.
    let f = found(2009);
    assert_eq!(f.kind, FindingKind::NotModelled);
    assert_eq!(f.ids, [2009, 2006, 407]);
    // #2010 relates the note to a shape representation, which is no callout.
    let f = found(2010);
    assert_eq!(f.kind, FindingKind::NotModelled);
    assert_eq!(f.ids, [2010, 10, 2002]);
    // The existing notes are as before: the external thread note #444 is on the part with no
    // callout (nothing the file states links it to its aspect's callout).
    assert!(note(&r, 0, 444).callouts.is_empty());
}

#[test]
fn a_general_property_that_is_not_one_is_reported() {
    let (r, _) = bolt_with(
        "#2020=DESCRIPTIVE_REPRESENTATION_ITEM('gauge','plug');
#2021=REPRESENTATION('inspection',(#2020),#399);
#2022=PROPERTY_DEFINITION('inspection','pmi-assist',#5);
#2023=PROPERTY_DEFINITION_REPRESENTATION(#2022,#2021);
#2024=GENERAL_PROPERTY('g1','inspection','first');
#2025=GENERAL_PROPERTY_ASSOCIATION('',$,#2024,#2022);
#2026=GENERAL_PROPERTY('g2','inspection',$);
#2027=GENERAL_PROPERTY_ASSOCIATION('',$,#2026,#2022);
#2030=DESCRIPTIVE_REPRESENTATION_ITEM('jig','J-4');
#2031=REPRESENTATION('fixture',(#2030),#399);
#2032=PROPERTY_DEFINITION('fixture','',#5);
#2033=PROPERTY_DEFINITION_REPRESENTATION(#2032,#2031);
#2034=GENERAL_PROPERTY_ASSOCIATION('',$,#2030,#2032);
#2040=DESCRIPTIVE_REPRESENTATION_ITEM('gauge','ring');
#2041=REPRESENTATION('check',(#2040),#399);
#2042=PROPERTY_DEFINITION('check','',#5);
#2043=PROPERTY_DEFINITION_REPRESENTATION(#2042,#2041);
#2044=GENERAL_PROPERTY('g3','check','a ring gauge');
#2045=GENERAL_PROPERTY_ASSOCIATION('',$,#2044,#2042);",
    );
    // Two associations (general_property_association WR1): read, its general property not held.
    let a = attribute(&r, 0, 2022);
    assert_eq!(a.description.as_deref(), Some("pmi-assist"));
    assert_eq!(a.general_property, None);
    let f = r
        .findings
        .iter()
        .find(|f| f.ids.first() == Some(&2022))
        .unwrap();
    assert_eq!(f.kind, FindingKind::Nonconformance);
    assert_eq!(f.ids, [2022, 2025, 2027]);
    // An association whose base is no general property.
    let a = attribute(&r, 0, 2032);
    assert_eq!(a.description, None);
    assert_eq!(a.general_property, None);
    let f = r
        .findings
        .iter()
        .find(|f| f.ids.first() == Some(&2034))
        .unwrap();
    assert_eq!(f.kind, FindingKind::Unresolved);
    assert_eq!(f.ids, [2034, 2032]);
    // One, stated in full.
    assert_eq!(
        attribute(&r, 0, 2042).general_property,
        Some({
            let mut built = GeneralProperty::new("g3".into(), "check".into());
            built.description = Some("a ring gauge".into());
            built
        })
    );
}
