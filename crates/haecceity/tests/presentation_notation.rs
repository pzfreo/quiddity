//! Requirement-level content checks from Draftwright's tolerance and control-frame cases.
#![cfg(feature = "presentation")]
use haecceity::{pmi::*, presentation};
fn decimal(s: &str) -> Decimal {
    Decimal::parse(s).unwrap()
}
fn mm(s: &str) -> Value {
    Value::length(decimal(s), LengthUnit::Millimetre)
}
fn dimension(tolerance: DimTolerance) -> Dimension {
    {
        let mut built = Dimension::new(
            DimensionKind::Size {
                feature: FeatureId(0),
                kind: SizeKind::Diameter,
                path: None,
                angle: None,
            },
            tolerance,
        );
        built.nominal = Some(mm("10.0"));
        built
    }
}
#[test]
fn dimension_bands_state_the_same_requirement_as_draftwright() {
    for (upper, lower, text) in [
        ("0.2", "-0.2", "⌀10.0 ±0.2"),
        ("0.0762", "-0.0254", "⌀10.0 +0.0762/-0.0254"),
        ("0.09", "0.0", "⌀10.0 +0.09/0"),
        ("0.0", "-0.2", "⌀10.0 0/-0.2"),
        ("-0.014", "-0.039", "⌀10.0 -0.014/-0.039"),
        ("0.039", "0.014", "⌀10.0 +0.039/+0.014"),
    ] {
        let d = dimension(DimTolerance::Deviations(
            Bounds::new(mm(upper), mm(lower)).unwrap(),
        ));
        assert_eq!(presentation::dimension_text(&d), text);
        assert_eq!(presentation::dimension(&d).runs[0].text, text);
    }
}
#[test]
fn stated_precision_fit_classes_and_limits_are_not_sheet_rounded() {
    let d = dimension(DimTolerance::Deviations(
        Bounds::new(mm("0.0000100"), mm("-0.0000100")).unwrap(),
    ));
    assert_eq!(presentation::dimension_text(&d), "⌀10.0 ±0.0000100");
    let class = Iso286Class::new(
        FundamentalDeviation::parse("H").unwrap(),
        ToleranceGrade::It7,
    );
    assert_eq!(
        presentation::dimension_text(&dimension(DimTolerance::Fit {
            class,
            limits: None
        })),
        "⌀10.0 H7"
    );
    let limits = dimension(DimTolerance::Limits(
        Bounds::new(mm("10.015"), mm("10.000")).unwrap(),
    ));
    assert_eq!(presentation::dimension_text(&limits), "⌀10.000 - ⌀10.015");
}
#[test]
fn basic_and_reference_dimensions_have_their_graphic_conventions() {
    let d = dimension(DimTolerance::Basic);
    assert_eq!(presentation::dimension(&d).strokes.len(), 4);
    let mut d = dimension(DimTolerance::None);
    d.modifiers.push(DimensionModifier::Reference);
    assert_eq!(presentation::dimension_text(&d), "(⌀10.0)");
}
#[test]
fn dimensions_choose_the_cax_if_type_and_real_prefix() {
    for (kind, prefix, name) in [
        (SizeKind::Diameter, "⌀", "diameter dimension"),
        (SizeKind::SphericalDiameter, "S⌀", "diameter dimension"),
        (SizeKind::Radius, "R", "radial dimension"),
        (SizeKind::SphericalRadius, "SR", "radial dimension"),
        (SizeKind::ToroidalMinorDiameter, "⌀", "diameter dimension"),
        (SizeKind::ToroidalMajorDiameter, "⌀", "diameter dimension"),
        (
            SizeKind::ToroidalHighMajorDiameter,
            "⌀",
            "diameter dimension",
        ),
        (
            SizeKind::ToroidalLowMajorDiameter,
            "⌀",
            "diameter dimension",
        ),
        (SizeKind::ToroidalMinorRadius, "R", "radial dimension"),
        (SizeKind::ToroidalMajorRadius, "R", "radial dimension"),
        (SizeKind::ToroidalHighMajorRadius, "R", "radial dimension"),
        (SizeKind::ToroidalLowMajorRadius, "R", "radial dimension"),
        (SizeKind::CurveLength, "", "linear dimension"),
        (SizeKind::Thickness, "", "linear dimension"),
        (SizeKind::Other("custom".into()), "", "linear dimension"),
    ] {
        assert_eq!(presentation::size_prefix(&kind), prefix);
        let mut d = dimension(DimTolerance::None);
        if let DimensionKind::Size { kind: k, .. } = &mut d.kind {
            *k = kind;
        }
        assert_eq!(presentation::dimension_type(&d), name);
        assert_eq!(presentation::dimension_text(&d), format!("{prefix}10.0"));
        assert!(!presentation::dimension(&d).polylines().is_empty());
        d.tolerance = DimTolerance::Limits(Bounds::new(mm("10.1"), mm("9.9")).unwrap());
        assert_eq!(
            presentation::dimension_text(&d),
            format!("{prefix}9.9 - {prefix}10.1")
        );
    }
    let mut d = dimension(DimTolerance::None);
    d.kind = DimensionKind::Size {
        feature: FeatureId(0),
        kind: SizeKind::Other("angle".into()),
        path: None,
        angle: Some(AngleSelection::Small),
    };
    d.nominal = Some(Value::angle(decimal("45.0"), AngleUnit::Degree));
    assert_eq!(presentation::dimension_type(&d), "angular dimension");
    assert_eq!(presentation::dimension_text(&d), "45.0°");
}
#[test]
fn deviations_in_another_unit_use_the_nominals_unit_even_at_zero() {
    let upper = Value::length(decimal("0.001"), LengthUnit::Metre);
    let lower = Value::length(decimal("0.0"), LengthUnit::Metre);
    let mut d = dimension(DimTolerance::Deviations(Bounds::new(upper, lower).unwrap()));
    d.nominal = Some(mm("0.0"));
    assert_eq!(presentation::dimension_text(&d), "⌀0.0 +1.0/0");
}

#[test]
fn names_use_full_notation_without_steps_terminal_decimal_point() {
    let mut d = dimension(DimTolerance::Deviations(
        Bounds::new(mm("0.1"), mm("-0.1")).unwrap(),
    ));
    d.kind = DimensionKind::Size {
        feature: FeatureId(0),
        kind: SizeKind::Thickness,
        path: None,
        angle: None,
    };
    d.nominal = Some(mm("3."));
    assert_eq!(presentation::dimension(&d).notation(), "3 ±0.1");
    d.nominal = Some(mm("5."));
    d.tolerance = DimTolerance::None;
    assert_eq!(presentation::dimension(&d).notation(), "5");
    d.kind = dimension(DimTolerance::None).kind;
    d.nominal = Some(mm("3.3"));
    d.tolerance = DimTolerance::Fit {
        class: Iso286Class::new(
            FundamentalDeviation::parse("H").unwrap(),
            ToleranceGrade::It11,
        ),
        limits: None,
    };
    assert_eq!(presentation::dimension(&d).notation(), "⌀3.3 H11");
    assert_eq!(presentation::tolerance::number(&decimal("3.E2")), "3E2");
}

#[test]
fn qualifiers_and_stated_fit_limits_follow_draftwright_pmi_labels() {
    // Draftwright aaa7a73 src/pmi.rs:1934–1941, dimension_label:3739–3775.
    for (qualifier, suffix) in [
        (Qualifier::Maximum, "MAX"),
        (Qualifier::Minimum, "MIN"),
        (Qualifier::Average, "AVG"),
    ] {
        let mut d = dimension(DimTolerance::None);
        d.qualifier = Some(qualifier);
        assert_eq!(
            presentation::dimension(&d).notation(),
            format!("⌀10.0 {suffix}")
        );
    }
    let d = dimension(DimTolerance::Fit {
        class: Iso286Class::new(
            FundamentalDeviation::parse("H").unwrap(),
            ToleranceGrade::It7,
        ),
        limits: Some(Bounds::new(mm("10.015"), mm("10.000")).unwrap()),
    });
    assert_eq!(presentation::dimension(&d).notation(), "⌀10.000 - ⌀10.015");
}
fn profile() -> GeometricTolerance {
    {
        let mut built = GeometricTolerance::new(
            ToleranceKind::SurfaceProfile,
            ToleranceTarget::Feature(FeatureId(0)),
        );
        built.magnitude = Some(mm("0.1"));
        built
    }
}
#[test]
fn scope_rings_follow_draftwright_at_a_bend_clear_of_the_frame() {
    use haecceity::{
        geom::{self, Bounds as Box3},
        presentation::placement::Layout,
    };
    let mut p = {
        let mut built = PartPmi::default();
        built.features = vec![
            Feature::Group {
                kind: GroupKind::AllAround,
                members: vec![FeatureId(1)],
            },
            Feature::Items(vec![]),
        ];
        built
    };
    for (target, auxiliary, rings) in [
        (ToleranceTarget::Feature(FeatureId(0)), vec![], 1),
        (
            ToleranceTarget::Feature(FeatureId(1)),
            vec![AuxiliaryClassification::AllOver],
            2,
        ),
        (ToleranceTarget::WholePart, vec![], 2),
    ] {
        let mut t = profile();
        t.target = target;
        t.auxiliary = auxiliary;
        let c = presentation::tolerance(&t, &p);
        assert_eq!(c.notation(), "⌓ 0.1"); // Scope is graphical, as in Draftwright's runs.
        assert_eq!(c.leader_rings, rings);
        let mut layout = Layout::new(Box3 {
            min: [-10.; 3],
            max: [10.; 3],
        });
        let draw = layout.place([0.; 3], Some([1., 0., 0.]), &c);
        let leader = draw.lines.last().unwrap();
        assert_eq!(leader.len(), 3);
        let elbow = leader[1];
        assert!(geom::dist(elbow, leader[2]) > 2.3 * (0.5 + 0.018 * 20.));
        let actual = &draw.lines[draw.lines.len() - 1 - rings as usize..draw.lines.len() - 1];
        let up = geom::cross(draw.normal, draw.along);
        let frame_near = draw
            .lines
            .iter()
            .take(4)
            .flatten()
            .map(|q| geom::dot(*q, up))
            .fold(f64::INFINITY, f64::min);
        for (i, ring) in actual.iter().enumerate() {
            assert_eq!(ring.len(), 33);
            assert_eq!(ring[0], ring[32]);
            // At the frame's scale, its text the part's text height (#430: 2.5 units, not 3).
            let r = 0.7 * 2.7 * ((0.5 + 0.018 * 20.) / 2.5) * if i == 0 { 1. } else { 1.7 };
            for q in ring {
                assert!((geom::dist(*q, elbow) - r).abs() < 2e-6);
                assert!(
                    geom::dot(*q, up) < frame_near - 1e-6,
                    "scope ring must clear the frame"
                );
            }
        }
    }
    // Traverse scope through a dimension target and nested derived/group membership too.
    p.dimensions.push(dimension(DimTolerance::None));
    let mut t = profile();
    t.target = ToleranceTarget::Dimension(DimensionId(0));
    assert_eq!(presentation::tolerance(&t, &p).leader_rings, 1);
}
#[test]
fn unprinted_draftwright_fields_remain_semantic_only() {
    // The read-only upstream rejects these in pmi.rs blockers and pmi_lowering.rs
    // SCOPE/QUALIFIERS. Do not invent notation it does not draw. The complete list is
    // documented in docs/step-ap242.md, rather than claiming these fields are rendered.
    let expected = "⌀10.0";
    for (_, m) in DimensionModifier::TABLE {
        let mut d = dimension(DimTolerance::None);
        d.modifiers.push(m);
        assert_eq!(presentation::dimension(&d).notation(), expected);
    }
    for principle in [Principle::Independency, Principle::EnvelopeRequirement] {
        let mut d = dimension(DimTolerance::None);
        d.principle = Some(principle);
        assert_eq!(presentation::dimension(&d).notation(), expected);
    }
    let mut d = dimension(DimTolerance::None);
    d.qualifier = Some(Qualifier::Other("arbitrary".into()));
    assert_eq!(presentation::dimension(&d).notation(), expected);
    let p = {
        let mut built = PartPmi::default();
        built.features = vec![Feature::Items(vec![])];
        built
    };
    for (_, m) in ToleranceModifier::ALL {
        let mut t = profile();
        t.modifiers.push(m);
        let expected = match m {
            ToleranceModifier::MaximumMaterialRequirement => "⌓ 0.1Ⓜ",
            ToleranceModifier::LeastMaterialRequirement => "⌓ 0.1Ⓛ",
            _ => "⌓ 0.1",
        };
        assert_eq!(
            presentation::tolerance(&t, &p).notation(),
            expected,
            "{m:?}"
        );
    }
    for field in ["projected", "unequal", "unit_basis", "maximum"] {
        let mut t = profile();
        match field {
            "projected" => {
                t.zone = Some({
                    let mut built = Zone::new(
                        ZoneForm::BetweenTwoEquidistantComplexSurfacesOrTwoParallelPlanes,
                    );
                    built.projected = Some(ProjectedZone::new(mm("10.0")));
                    built
                })
            }
            "unequal" => t.unequal = Some(mm("0.02")),
            "unit_basis" => t.unit_basis = Some(UnitBasis::new(mm("100.0"))),
            _ => t.maximum = Some(mm("0.5")),
        }
        assert_eq!(
            presentation::tolerance(&t, &p).notation(),
            "⌓ 0.1",
            "{field}"
        );
    }
    let mut p = p;
    p.datums
        .push(Datum::new(DatumLabel::new("A").unwrap(), Some(FeatureId(0)), vec![]).unwrap());
    for at_reference in [true, false] {
        let mut t = profile();
        let modifier = DatumModifier::Simple(SimpleDatumModifier::MaximumMaterialRequirement);
        t.datums = Some(
            DatumSystem::new(vec![{
                let mut built = Compartment::default();
                built.references = vec![{
                    let mut built = DatumReference::new(DatumId(0));
                    built.modifiers = if at_reference {
                        vec![modifier.clone()]
                    } else {
                        vec![]
                    };
                    built
                }];
                built.modifiers = if at_reference { vec![] } else { vec![modifier] };
                built
            }])
            .unwrap(),
        );
        assert_eq!(presentation::tolerance(&t, &p).notation(), "⌓ 0.1 A");
    }
}

#[test]
fn physical_text_height_is_legible_across_small_and_large_parts_and_units() {
    use haecceity::{
        geom::Bounds,
        presentation::placement::{Layout, text_height},
    };
    for (extent, expected) in [(10., 0.68), (37.6, 1.1768), (100., 2.3), (300., 5.9)] {
        assert!((text_height(extent) - expected).abs() < 1e-12);
        for mm_per_unit in [1., 25.4, 0.001] {
            let bounds = Bounds {
                min: [0.; 3],
                max: [extent / mm_per_unit; 3],
            };
            assert!(
                (Layout::with_unit(bounds, mm_per_unit).text_height() * mm_per_unit - expected)
                    .abs()
                    < 1e-12
            );
        }
    }
}

#[test]
fn surface_texture_uses_draftwrights_iso_1302_legs_bar_and_removal_marks() {
    use presentation::notes;
    let mut t = {
        let mut built = SurfaceTexture::new(MaterialRemoval::AnyProcessAllowed);
        built.on = Some(FeatureId(0));
        built.parameters = vec![
            SurfaceTextureParameter::new(
                "Ra".into(),
                Length::new(decimal("3.2"), LengthUnit::Micrometre),
            ),
            SurfaceTextureParameter::new(
                "Rz".into(),
                Length::new(decimal("0.004"), LengthUnit::Millimetre),
            ),
        ];
        built
    };
    assert_eq!(notes::texture_parameters(&t), ["Ra 3.2", "Rz 0.004 mm"]);
    let basic = notes::surface_texture(&t);
    assert_eq!(basic.strokes.len(), 3);
    assert!(basic.arcs.is_empty());
    // Draftwright's short and long legs are 1.4 and 3 text heights, both at 60 degrees.
    let short = basic.strokes[0];
    let long = basic.strokes[1];
    assert_eq!(short[1], long[0]);
    for leg in [short, long] {
        assert!(
            ((leg[1][1] - leg[0][1]).abs() / (leg[1][0] - leg[0][0]).abs() - 3f64.sqrt()).abs()
                < 1e-12
        );
    }
    assert_eq!(short[0][1], 1.4 * 3.);
    assert_eq!(long[1][1], 3. * 3.);
    assert_eq!(
        basic
            .runs
            .iter()
            .map(|r| r.text.as_str())
            .collect::<Vec<_>>(),
        ["Ra 3.2", "Rz 0.004 mm"]
    );
    t.material_removal = MaterialRemoval::Required;
    let required = notes::surface_texture(&t);
    assert_eq!(required.strokes.len(), 4);
    assert_eq!(required.strokes[3][0][1], required.strokes[3][1][1]);
    t.material_removal = MaterialRemoval::NotAllowed;
    let prohibited = notes::surface_texture(&t);
    assert_eq!(prohibited.strokes.len(), 3);
    assert_eq!(prohibited.arcs.len(), 1);
    assert!((prohibited.arcs[0][2] - 1.4).abs() < 1e-12);
    for c in [basic, required, prohibited] {
        assert!(c.runs.iter().all(|t| {
            presentation::font()
                .text(&t.text, t.size)
                .missing
                .is_empty()
        }));
    }
}

#[test]
fn part_settings_have_shared_wording_and_indexed_general_notes() {
    use presentation::notes::{self, Source};
    let attribute = |kind: &str, text: &str, index| {
        let mut built = AttributeSet::default();
        built.name = "semantic text".into();
        built.items = vec![
            (kind.into(), AttributeValue::Text(text.into())),
            ("note index".into(), AttributeValue::Integer(index)),
        ];
        built
    };
    let p = {
        let mut built = PartPmi::default();
        built.material = Some(Material::new("6082-T6".into()));
        built.general = vec![GeneralTolerance::Class {
            text: "ISO 2768-m".into(),
            standard: None,
        }];
        built.surface_textures = vec![{
            let mut built = SurfaceTexture::new(MaterialRemoval::AnyProcessAllowed);
            built.parameters = vec![SurfaceTextureParameter::new(
                "Ra".into(),
                Length::new(decimal("3.2"), LengthUnit::Micrometre),
            )];
            built
        }];
        built.attributes = vec![
            attribute("general note", "Second note", 2),
            attribute("heat treatment", "T6", 0),
            attribute("edge condition", "Break sharp edges 0.2 max", 0),
            attribute("surface treatment", "Black", 0),
            attribute("general note", "First note", 1),
        ];
        built
    };
    let rows = notes::general_notes(&p);
    assert_eq!(
        rows.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(),
        [
            "GENERAL TOLERANCES ISO 2768-m",
            "SURFACE FINISH Ra 3.2 UNLESS OTHERWISE STATED",
            "Break sharp edges 0.2 max",
            "Coating: Black",
            "Heat treatment: T6",
            "First note",
            "Second note",
            "MATERIAL: 6082-T6"
        ]
    );
    assert_eq!(rows[5].source, Source::Attribute(4));
    assert_eq!(rows[6].source, Source::Attribute(0));
    let block = notes::notes_block(&rows);
    assert_eq!(block.runs[0].text, "GENERAL NOTES");
    assert_eq!(block.runs.len(), rows.len() + 1);
    assert_eq!(block.runs[1].text, "1  GENERAL TOLERANCES ISO 2768-m");
    assert_eq!(
        block.runs[2].text,
        "2  SURFACE FINISH Ra 3.2 UNLESS OTHERWISE STATED"
    );
    assert_eq!(block.runs[3].text, "3  Break sharp edges 0.2 max");
    assert_eq!(block.runs[6].text, "6  First note");
    assert_eq!(block.runs[7].text, "7  Second note");
    assert_eq!(block.runs[8].text, "8  MATERIAL: 6082-T6");
    for (kind, text, expected) in [
        ("surface treatment", "Anodise black", "Anodise black"),
        ("surface treatment", "Zinc plated", "Zinc plated"),
        (
            "heat treatment",
            "Solution treat and age to T6",
            "Solution treat and age to T6",
        ),
        ("heat treatment", "EN8", "Heat treatment: EN8"),
    ] {
        assert_eq!(notes::part_note_text(kind, text), expected);
    }
    assert!(notes::general_notes(&PartPmi::default()).is_empty());
    let mut unindexed = attribute("general note", "Unindexed", 0);
    unindexed.items.retain(|(key, _)| key != "note index");
    let mixed = {
        let mut built = PartPmi::default();
        built.attributes = vec![unindexed, attribute("general note", "Indexed", 1)];
        built
    };
    assert_eq!(
        notes::general_notes(&mixed)
            .iter()
            .map(|r| r.text.as_str())
            .collect::<Vec<_>>(),
        ["Indexed", "Unindexed"]
    );
    let aliases = {
        let mut built = PartPmi::default();
        built.attributes = vec![
            attribute("coating", "Black", 0),
            attribute("edges", "Deburr", 0),
        ];
        built
    };
    assert_eq!(
        notes::general_notes(&aliases)
            .iter()
            .map(|r| r.text.as_str())
            .collect::<Vec<_>>(),
        ["Deburr", "Coating: Black"]
    );
    let mut p = p;
    for a in &mut p.attributes {
        a.on = Some(NoteOwner::Feature(FeatureId(0)));
    }
    p.material = None;
    p.general.clear();
    p.surface_textures[0].on = Some(FeatureId(0));
    assert!(
        notes::general_notes(&p).is_empty(),
        "face settings are not part-level defaults"
    );
}

#[test]
fn editable_note_accents_and_micrometre_units_are_drawn() {
    let ink = presentation::font().text("café Ra 3.2 µm", 3.);
    assert!(ink.missing.is_empty());
    assert!(
        presentation::text::glyph('é').unwrap().1.len()
            > presentation::text::glyph('e').unwrap().1.len()
    );
}

#[test]
fn latin1_letters_have_real_bounded_distinct_glyphs() {
    let letters: Vec<char> = ('\u{00C0}'..='\u{00FF}')
        .filter(|&c| !matches!(c, '×' | '÷'))
        .collect();
    let all_text: String = letters.iter().collect();
    assert!(presentation::font().text(&all_text, 3.).missing.is_empty());
    assert!(presentation::font().supports('÷'));

    let diameter = presentation::text::glyph('⌀').unwrap();
    assert_eq!(presentation::text::glyph('Ø').unwrap(), diameter);
    assert_eq!(presentation::text::glyph('ø').unwrap(), diameter);

    let bases = [
        ('À', 'A'),
        ('Á', 'A'),
        ('Â', 'A'),
        ('Ã', 'A'),
        ('Ä', 'A'),
        ('Å', 'A'),
        ('Ç', 'C'),
        ('È', 'E'),
        ('É', 'E'),
        ('Ê', 'E'),
        ('Ë', 'E'),
        ('Ì', 'I'),
        ('Í', 'I'),
        ('Î', 'I'),
        ('Ï', 'I'),
        ('Ð', 'D'),
        ('Ñ', 'N'),
        ('Ò', 'O'),
        ('Ó', 'O'),
        ('Ô', 'O'),
        ('Õ', 'O'),
        ('Ö', 'O'),
        ('Ù', 'U'),
        ('Ú', 'U'),
        ('Û', 'U'),
        ('Ü', 'U'),
        ('Ý', 'Y'),
        ('Þ', 'P'),
        ('à', 'a'),
        ('á', 'a'),
        ('â', 'a'),
        ('ã', 'a'),
        ('ä', 'a'),
        ('å', 'a'),
        ('ç', 'c'),
        ('è', 'e'),
        ('é', 'e'),
        ('ê', 'e'),
        ('ë', 'e'),
        ('ì', 'i'),
        ('í', 'i'),
        ('î', 'i'),
        ('ï', 'i'),
        ('ð', 'o'),
        ('ñ', 'n'),
        ('ò', 'o'),
        ('ó', 'o'),
        ('ô', 'o'),
        ('õ', 'o'),
        ('ö', 'o'),
        ('ù', 'u'),
        ('ú', 'u'),
        ('û', 'u'),
        ('ü', 'u'),
        ('ý', 'y'),
        ('þ', 'p'),
        ('ÿ', 'y'),
    ];
    for (c, base) in bases {
        let (adv, ink) = presentation::text::glyph(c).unwrap();
        let (base_adv, base_ink) = presentation::text::glyph(base).unwrap();
        assert_eq!(adv, base_adv, "{c} advance must match {base}");
        assert_ne!(ink, base_ink, "{c} ink must differ from {base}");
    }
    let i_dot = &presentation::text::glyph('i').unwrap().1[0];
    for c in ['ì', 'í', 'î', 'ï'] {
        let (_, ink) = presentation::text::glyph(c).unwrap();
        assert!(
            !ink.iter().any(|s| s == i_dot),
            "{c} must omit the dot of i"
        );
    }

    let mut distinct: Vec<(char, Vec<Vec<[f64; 2]>>)> = Vec::new();
    for c in letters {
        assert!(presentation::font().supports(c), "missing {c}");
        let (adv, ink) = presentation::text::glyph(c).unwrap();
        assert!(adv > 0., "{c}");
        assert!(ink.iter().any(|s| s.len() > 1), "empty glyph {c}");
        for p in ink.iter().flatten() {
            assert!(
                p[1] >= -8. && p[1] <= 29.,
                "{c} point out of [-8, 29]: {p:?}"
            );
        }
        if !matches!(c, 'Ø' | 'ø') {
            assert_ne!(ink, diameter.1, "{c} must not reuse diameter ink");
            for (other, other_ink) in &distinct {
                assert_ne!(&ink, other_ink, "{c} and {other} share ink");
            }
            for ascii in ('A'..='Z').chain('a'..='z') {
                assert_ne!(
                    ink,
                    presentation::text::glyph(ascii).unwrap().1,
                    "{c} duplicates {ascii}"
                );
            }
            distinct.push((c, ink));
        }
    }
    for unsupported in ['Œ', 'œ', 'Ÿ', 'ő'] {
        assert!(!presentation::font().supports(unsupported), "{unsupported}");
    }
}

#[test]
fn multiline_general_notes_keep_their_lines_and_clear_neighboring_rows() {
    use presentation::notes::{self, Row, Source};
    let rows = [
        Row::new(Source::Attribute(0), "First line\nSecond line"),
        Row::new(Source::Attribute(1), "café"),
    ];
    let block = notes::notes_block(&rows);
    assert_eq!(block.runs[1].text, "1  First line\n   Second line");
    for pair in block.letters.windows(2) {
        let a = presentation::font().text(&pair[0].text, pair[0].size);
        let b = presentation::font().text(&pair[1].text, pair[1].size);
        assert!(pair[0].at[1] + a.min[1] > pair[1].at[1] + b.max[1]);
        assert!(
            (pair[0].at[0] + a.min[0] - (pair[1].at[0] + b.min[0])).abs() < 1e-12,
            "left alignment"
        );
    }
}

#[test]
fn public_frames_use_the_sheet_font_without_a_part_model() {
    use presentation::gdt;
    let datums = vec!["A".into(), "B-C".into()];
    for (tolerance, zone, expected_ink) in [
        ("0.05", None, "0.05"),
        ("0.0254", Some("diameter"), "0.0254"),
        ("0.25", Some("spherical_diameter"), "Sø0.25"),
    ] {
        let measured = std::cell::RefCell::new(Vec::new());
        let width = |s: &str, h: f64| {
            measured.borrow_mut().push((s.to_owned(), h));
            7.
        };
        let frame = gdt::control_frame("position", tolerance, zone, Some("M"), &datums, &width);
        assert_eq!(*measured.borrow(), [(expected_ink.to_owned(), 3.)]);
        let wider =
            gdt::control_frame("position", tolerance, zone, Some("M"), &datums, &|_, _| 17.);
        assert!((wider.size[0] - frame.size[0] - 10.).abs() < 1e-12);
        assert_eq!(frame.cells, wider.cells);
        assert_eq!(frame.size[1], 6.);
        assert!((wider.letters[0].at[0] - frame.letters[0].at[0] - 5.).abs() < 1e-12);
        assert!(
            (wider.letters.last().unwrap().at[0] - frame.letters.last().unwrap().at[0] - 10.).abs()
                < 1e-12
        );
    }
}

#[test]
fn public_frames_use_the_cad_fonts_without_a_part_model() {
    use presentation::gdt;
    let datums = vec!["A".into(), "B-C".into()];
    for (tolerance, zone) in [
        ("0.05", None),
        ("0.0254", Some("diameter")),
        ("0.25", Some("spherical_diameter")),
    ] {
        let frame = gdt::cad_control_frame("position", tolerance, zone, Some("M"), &datums);
        // The frame measures itself: no caller font, text as geometry, CAD's box height.
        assert!(frame.letters.is_empty());
        assert_eq!(frame.size[1], 2. * gdt::TEXT_HEIGHT);
        assert_eq!(frame.cells.len(), 4);
        assert_eq!(frame.cell_boxes.len(), 4);
        assert!(frame.strokes.len() > frame.frame_strokes);
        let widths: f64 = frame.cell_boxes.iter().map(|b| b[1][0] - b[0][0]).sum();
        assert!((widths - frame.size[0]).abs() < 1e-9);
    }
}

#[test]
fn public_symbols_match_every_model_name_and_have_geometry() {
    use presentation::gdt;
    for (name, expected) in [
        ("straightness", "⏤"),
        ("flatness", "⏥"),
        ("circularity", "○"),
        ("cylindricity", "⌭"),
        ("profile_line", "⌒"),
        ("profile_surface", "⌓"),
        ("angularity", "∠"),
        ("perpendicularity", "⟂"),
        ("parallelism", "∥"),
        ("position", "⌖"),
        ("concentricity", "◎"),
        ("coaxiality", "◎"),
        ("symmetry", "⌯"),
        ("circular_runout", "↗"),
        ("total_runout", "⌰"),
    ] {
        assert_eq!(gdt::symbol(name), expected);
        let mut c = presentation::Callout::default();
        gdt::characteristic(name, [4., 5.], &mut c);
        assert!(!c.polylines().is_empty(), "{name}");
    }
}

#[test]
fn public_label_and_finish_use_supplied_widths_and_removal_marks() {
    use presentation::notes;
    let label = presentation::label_with_width("Plex", &|s, h| {
        assert_eq!((s, h), ("Plex", 3.));
        7.
    });
    assert_eq!(label.size, [10.6, 6.]);
    assert_eq!(label.letters[0].at, [5.3, 3.]);
    assert_eq!(
        presentation::label("Plex").size[0],
        presentation::text_width("Plex", 3.) + 3.6
    );
    let texture = {
        let mut built = SurfaceTexture::new(MaterialRemoval::Required);
        built.parameters = vec![SurfaceTextureParameter::new(
            "Ra".into(),
            Length::new(decimal("3.2"), LengthUnit::Micrometre),
        )];
        built
    };
    let a = notes::surface_texture_with_width(&texture, &|s, h| {
        assert_eq!((s, h), ("Ra 3.2", 3.));
        7.
    });
    let b = notes::surface_texture_with_width(&texture, &|_, _| 17.);
    assert!((b.size[0] - a.size[0] - 10.).abs() < 1e-12);
    assert!((b.letters[0].at[0] - a.letters[0].at[0] - 5.).abs() < 1e-12);
    let (bar, arcs) = notes::removal_marks(MaterialRemoval::Required, 6.);
    assert_eq!(
        bar,
        [[
            [-6. * (1. / 3f64.sqrt()), 6.],
            [6. * (1. / 3f64.sqrt()), 6.]
        ]]
    );
    assert!(arcs.is_empty());
    let (bar, arcs) = notes::removal_marks(MaterialRemoval::NotAllowed, 6.);
    assert!(bar.is_empty());
    assert_eq!(arcs, [[0., 4., 2., 0., 360.]]);
    assert_eq!(
        notes::removal_marks(MaterialRemoval::AnyProcessAllowed, 6.),
        (vec![], vec![])
    );
}

#[test]
fn public_fit_discovery_lists_are_ordered_and_match_the_table() {
    use presentation::tolerance::*;
    assert_eq!(HOLE_CLASSES, ["H", "G", "F"]);
    assert_eq!(SHAFT_CLASSES, ["h", "g", "f", "js", "k", "n", "p"]);
    assert_eq!(GRADES, [5, 6, 7, 8, 9, 10, 11]);
    assert_eq!(MAX_NOMINAL_MM, 250.);
    for class in HOLE_CLASSES.into_iter().chain(SHAFT_CLASSES) {
        for grade in GRADES {
            let code = format!("{class}{grade}");
            assert_eq!(fit(&code), Ok((class, grade)));
            assert!(deviations(&code, MAX_NOMINAL_MM).is_some());
            assert!(deviations(&code, MAX_NOMINAL_MM + 0.001).is_none());
        }
    }
}

#[test]
fn leading_and_trailing_blank_note_lines_keep_their_actual_stations() {
    use presentation::notes::{self, Row, Source};
    let rows: Vec<_> = ["A", "\nB", "C\n", "D"]
        .into_iter()
        .map(|text| Row::new(Source::Material, text))
        .collect();
    let block = notes::notes_block(&rows);
    let centres: Vec<_> = block.letters.iter().skip(1).map(|t| t.at[1]).collect();
    for (pair, expected) in centres.windows(2).zip([9.6, 4.8, 9.6]) {
        assert!((pair[0] - pair[1] - expected).abs() < 1e-12);
    }
    let block = notes::notes_block(&[Row::new(Source::Attribute(0), "\n \t\nVisible\n")]);
    assert_eq!(block.cells[1], "\n \t\n1  Visible\n");
}

#[test]
fn surface_texture_keeps_stated_decimals_and_units_without_float_noise() {
    use presentation::notes;
    // ISO 1302 preferred Ra series, plus the reported non-series value and precision.
    let values = [
        "50", "25", "12.5", "6.3", "3.2", "1.6", "0.8", "0.4", "0.2", "0.1", "0.05", "0.025",
        "10.4", "10.400", "1.04E1",
    ];
    let mut texture = {
        let mut built = SurfaceTexture::new(MaterialRemoval::AnyProcessAllowed);
        built.parameters = values
            .iter()
            .map(|s| {
                SurfaceTextureParameter::new(
                    "Ra".into(),
                    Length::new(decimal(s), LengthUnit::Micrometre),
                )
            })
            .collect();
        built
    };
    let expected: Vec<_> = values.iter().map(|s| format!("Ra {s}")).collect();
    assert_eq!(notes::texture_parameters(&texture), expected);
    let mut pmi = PartPmi::default();
    pmi.surface_textures.push(texture.clone());
    assert_eq!(
        notes::general_notes(&pmi)[0].text,
        format!(
            "SURFACE FINISH {} UNLESS OTHERWISE STATED",
            expected.join(", ")
        )
    );
    for (unit, suffix) in [
        (LengthUnit::Millimetre, "mm"),
        (LengthUnit::Centimetre, "cm"),
        (LengthUnit::Metre, "m"),
        (LengthUnit::Inch, "in"),
        (LengthUnit::Foot, "ft"),
        (
            LengthUnit::Other {
                name: "custom".into(),
                metres: decimal("0.002"),
            },
            "custom",
        ),
    ] {
        texture.parameters = vec![SurfaceTextureParameter::new(
            "Ra".into(),
            Length::new(decimal("0.010400"), unit),
        )];
        let expected = format!("Ra 0.010400 {suffix}");
        assert_eq!(
            notes::texture_parameters(&texture),
            std::slice::from_ref(&expected)
        );
        assert_eq!(notes::surface_texture(&texture).letters[0].text, expected);
    }
}

#[test]
fn independent_label_lines_have_unpadded_geometry_and_no_lane_offsets() {
    use std::cell::RefCell;
    let measured = RefCell::new(Vec::new());
    let lines = ["ABC", "gyp", "", "⌀10 ±0.1"];
    let labels = presentation::label_lines_with_width(&lines, &|s, h| {
        measured.borrow_mut().push((s.to_owned(), h));
        presentation::text_width(s, h)
    });
    assert_eq!(*measured.borrow(), lines.map(|s| (s.to_owned(), 3.)));
    for (value, c) in lines.iter().zip(&labels) {
        let ink = presentation::font().text(value, 3.);
        assert_eq!(c.size, [ink.max[0] - ink.min[0], ink.max[1] - ink.min[1]]);
        assert_eq!(c.cells, [*value]);
        assert_eq!(c.runs[0].text, *value);
        assert_eq!(c.letters[0].at, [c.size[0] / 2., c.size[1] / 2.]);
        assert!(c.strokes.is_empty() && c.arcs.is_empty());
        for point in c.polylines().iter().flatten() {
            for (k, coordinate) in point.iter().enumerate() {
                assert!(*coordinate >= -1e-12 && *coordinate <= c.size[k] + 1e-12);
            }
        }
    }
    assert_eq!(labels[2].size, [0., 0.]);
    let custom = presentation::label_lines_with_width(&["A", "B"], &|_, h| 4. * h);
    assert!(
        custom
            .iter()
            .all(|c| c.size == [12., 3.] && c.letters[0].at == [6., 1.5])
    );
    assert!(presentation::label_lines_with_width(&[], &|_, _| panic!("empty input")).is_empty());
}

/// #403: a size on a pattern of four holes states the count first, "4× ⌀10.0 ±0.1" (ISO
/// 129-1, ASME Y14.5-2018 §1.9.5); a size on one hole, and the pattern's position frame, do not.
#[test]
fn a_patterns_size_states_its_count_and_its_frame_does_not() {
    let mut p = PartPmi::default();
    p.features = (0..4).map(|_| Feature::Items(vec![])).collect();
    p.features.push(Feature::Group {
        members: (0..4).map(FeatureId).collect(),
        kind: GroupKind::PatternOfFeatures,
    });
    let band = DimTolerance::Deviations(Bounds::new(mm("0.1"), mm("-0.1")).unwrap());
    let mut d = dimension(band);
    assert_eq!(presentation::dimension_in(&d, &p).notation(), "⌀10.0 ±0.1");
    d.kind = DimensionKind::Size {
        feature: FeatureId(4),
        kind: SizeKind::Diameter,
        path: None,
        angle: None,
    };
    assert_eq!(
        presentation::dimension_in(&d, &p).notation(),
        "4× ⌀10.0 ±0.1"
    );
    // A multiple-elements group of the pattern and one more hole counts all five elements.
    p.features.push(Feature::Items(vec![]));
    p.features.push(Feature::Group {
        members: vec![FeatureId(4), FeatureId(5)],
        kind: GroupKind::MultipleElements,
    });
    let mut grouped = d.clone();
    grouped.kind = DimensionKind::Size {
        feature: FeatureId(6),
        kind: SizeKind::Diameter,
        path: None,
        angle: None,
    };
    assert_eq!(
        presentation::dimension_in(&grouped, &p).notation(),
        "5× ⌀10.0 ±0.1"
    );
    let mut position = profile();
    position.kind = ToleranceKind::Position;
    position.target = ToleranceTarget::Feature(FeatureId(4));
    assert!(
        !presentation::tolerance(&position, &p)
            .notation()
            .contains('×')
    );
}
