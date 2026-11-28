//! Standard writer forms exercised by both write and clean-copy round-trip tests.
use haecceity::pmi::*;

fn d(s: &str) -> Decimal {
    Decimal::parse(s).unwrap()
}
fn mm(s: &str) -> Value {
    Value::length(d(s), LengthUnit::Millimetre)
}
fn face(n: usize) -> Feature {
    Feature::Items(vec![Anchor::Face(FaceIndex(n))])
}
fn item(name: &str, attrs: Vec<GeometryValue>) -> GeometryItem {
    {
        let mut built = GeometryItem::default();
        built.leaves = vec![(name.to_ascii_uppercase(), attrs)];
        built
    }
}

pub fn every_kind() -> PartPmi {
    let gv = |s: &str| GeometryValue::Real(d(s));
    let point = item(
        "cartesian_point",
        vec![
            GeometryValue::Text("".into()),
            GeometryValue::List(vec![gv("0."), gv("0."), gv("0.")]),
        ],
    );
    let plane = item(
        "axis2_placement_3d",
        vec![
            GeometryValue::Text("".into()),
            GeometryValue::Item(Box::new(point)),
            GeometryValue::Unset,
            GeometryValue::Unset,
        ],
    );
    let tolerance = |target, value| {
        let mut built = GeometricTolerance::new(ToleranceKind::Position, target);
        built.magnitude = Some(mm(value));
        built
    };
    let mut p = {
        let mut built = PartPmi::default();
        built.features = vec![
            face(0),
            face(1),
            Feature::Items(vec![Anchor::Geometry(GeometryId(0))]),
        ];
        built.geometry = vec![{
            let mut built = Geometry::new(plane);
            built.length_unit = Some(LengthUnit::Millimetre);
            built
        }];
        built.tolerances = vec![
            tolerance(ToleranceTarget::Feature(FeatureId(0)), "0.2"),
            tolerance(ToleranceTarget::Feature(FeatureId(0)), "0.1"),
            tolerance(
                ToleranceTarget::Relation {
                    relating: FeatureId(0),
                    related: FeatureId(1),
                    name: "controlled pair".into(),
                },
                "0.3",
            ),
        ];
        built.tolerance_relations = [
            RelationKind::Composite,
            RelationKind::Precedence,
            RelationKind::Simultaneity,
        ]
        .into_iter()
        .map(|kind| ToleranceRelation::new(kind, ToleranceId(0), ToleranceId(1)))
        .collect();
        built.decimal_places = Some(3);
        built.general = vec![GeneralTolerance::Table {
            name: "stated linear defaults".into(),
            cells: vec![{
                let mut built = ToleranceCell::default();
                built.items = vec![
                    ("lower limit".into(), CellValue::Value(mm("0."))),
                    ("upper limit".into(), CellValue::Value(mm("100."))),
                    (
                        "plus minus tolerance value".into(),
                        CellValue::Value(mm("0.1")),
                    ),
                    ("number of decimal places".into(), CellValue::Count(d("3."))),
                    (
                        "cell description".into(),
                        CellValue::Text("linear dimensions".into()),
                    ),
                ];
                built
            }],
        }];
        built.material = Some({
            let mut built = Material::new("steel".into());
            built.name = Some("test steel".into());
            built.density = Some(Density::new(
                d("7850."),
                vec![("kilogram".into(), d("1.")), ("metre".into(), d("-3."))],
            ));
            built
        });
        built.notes = (1..=5)
            .map(|i| {
                Note::new(
                    format!("general note {i}"),
                    format!("{i}. Preserve this requirement."),
                )
            })
            .collect();
        built
    };
    p.notes.extend([
        {
            let mut built = Note::new("surface finish".into(), "Ra 1.6 µm".into());
            built.on = Some(NoteOwner::Feature(FeatureId(1)));
            built
        },
        {
            let mut built = Note::new("internal thread".into(), "M8 x 1.25-6H RH".into());
            built.on = Some(NoteOwner::Feature(FeatureId(1)));
            built
        },
    ]);
    p.tolerances[0].zone = Some({
        let mut built = Zone::new(ZoneForm::CylindricalOrCircular);
        built.projected = Some({
            let mut built = ProjectedZone::new(mm("10."));
            built.end = Some(FeatureId(1));
            built
        });
        built.affected_plane = Some(FeatureId(2));
        built.affected_plane_kind = Some(AffectedPlaneKind::IntersectionPlane);
        built
    });
    p
}
