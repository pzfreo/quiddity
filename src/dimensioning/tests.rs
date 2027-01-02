use super::*;
use crate::frames::{FrameGauge, PartFrame};
use crate::kernel::pmi;
fn input() -> Input {
    Input {
        frame: PartFrame {
            origin: [0.; 3],
            x: [1., 0., 0.],
            y: [0., 1., 0.],
            z: [0., 0., 1.],
            gauge: FrameGauge::Full,
        },
        bounds: [[0.; 3], [100., 60., 10.]],
        holes: vec![],
        sizes: vec![],
        patterns: vec![],
        planes: vec![],
        ends: vec![],
        inclined: vec![],
        inclined_levels: vec![],
        steps: StepLevels::default(),
        cartesian_envelope: true,
        deferred: vec![],
        datums: vec![],
        round_axes: vec![],
        specified: vec![],
        contracts: vec![],
        positioned: vec![],
        threaded: vec![],
        owned_elsewhere: vec![],
        policy: Policy::default(),
    }
}
fn support(id: &str, at: Point, plane: bool) -> Support {
    Support {
        feature: id.into(),
        faces: vec![],
        body: None,
        at,
        plane,
        tangent: None,
    }
}
fn hole(n: usize, x: f64, y: f64) -> Hole {
    Hole {
        support: support(&format!("hole:{n}"), [x, y, 10.], false),
        direction: [0., 0., -1.],
        diameter: 6.6,
        depth: None,
        traversal: None,
        bottom: crate::features::holes::Bottom::Through,
        details: vec![],
        start: vec![],
        carriers: vec![],
        stage: vec![],
        ends: vec![],
        thread: None,
        drill: None,
    }
}
fn pattern(i: &Input, arrangement: Arrangement) -> Pattern {
    Pattern {
        members: i.holes.iter().map(|h| h.support.feature.clone()).collect(),
        arrangement,
    }
}
fn loc(id: &str, a: f64, b: f64, plane: bool) -> Required {
    Required {
        id: id.into(),
        kind: Kind::Location {
            from: support(&format!("{id}:a"), [a, 0., 0.], plane),
            to: support(&format!("{id}:b"), [b, 0., 0.], plane),
            direction: axis_direction(0),
        },
        nominal: (b - a).abs(),
        count: 1,
        pattern: None,
        tolerance: Tolerance::Untoleranced,
        reference: None,
        covers: vec![id.into()],
        start: vec![],
    }
}
fn merged(
    rs: Vec<Required>,
    specified: &[&str],
    references: bool,
) -> (Vec<Required>, Vec<Conveyed>) {
    super::rules::test_consolidate(rs, specified, references)
}
fn size_count(rs: &[Required]) -> usize {
    rs.iter()
        .filter(|r| matches!(r.kind, Kind::Size { .. }))
        .count()
}
// Draftwright dims/holes.rs: coincidence, specified priority, stable tie break.
#[test]
fn raw_ends_and_tolerance_constrain_merging() {
    for (delta, tol, expected) in [
        (0.02, Tolerance::Untoleranced, 2),
        (1e-9, Tolerance::Untoleranced, 1),
        (0., Tolerance::Basic, 2),
        (0., Tolerance::General, 2),
        (0., Tolerance::Explicit("±0.1".into()), 2),
    ] {
        let a = loc("a", 0., 40., false);
        let mut b = loc("b", 0., 40. + delta, false);
        b.tolerance = tol;
        assert_eq!(merged(vec![a, b], &[], false).0.len(), expected);
    }
}
#[test]
fn specified_then_smaller_id_owns_coincident_claims() {
    let a = loc("a", 0., 40., false);
    let b = loc("b", 0., 40., false);
    for (specified, expected) in [(vec![], "a"), (vec!["b"], "b")] {
        let (rs, cs) = merged(vec![b.clone(), a.clone()], &specified, false);
        assert_eq!(rs[0].id, expected);
        assert_eq!(rs[0].covers, ["a", "b"]);
        assert_eq!(cs[0].by, [expected]);
    }
}
#[test]
fn basic_50_does_not_merge_with_general_50() {
    let mut a = loc("a", 0., 50., false);
    a.tolerance = Tolerance::Basic;
    let mut b = a.clone();
    b.id = "b".into();
    b.tolerance = Tolerance::General;
    assert_eq!(merged(vec![a, b], &[], false).0.len(), 2);
}
// bridge/holes.rs and dimension_rules: identical requirements, blind versus through.
#[test]
fn through_traversal_depth_is_not_a_requirement_but_blind_depth_is() {
    let mut i = input();
    i.holes = vec![hole(1, 15., 15.), hole(2, 45., 15.)];
    let r = plan(&i).0;
    assert_eq!(size_count(&r), 1);
    assert!(r.iter().any(|r| r.count == 2));
    i.holes[0].depth = Some(5.);
    i.holes[0].bottom = crate::features::holes::Bottom::Flat;
    assert_eq!(size_count(&plan(&i).0), 3);
    i.holes[1].depth = Some(8.);
    i.holes[1].bottom = crate::features::holes::Bottom::Flat;
    assert_eq!(size_count(&plan(&i).0), 4);
}
#[test]
fn an_unknown_bottom_is_reported_without_inventing_a_blind_depth() {
    // Specify: gramel/string_post (CTC-02 likewise) got a bore extent stated as a blind depth.
    let mut i = input();
    i.holes = vec![hole(5, 15., 15.)];
    i.holes[0].depth = Some(5.4);
    i.holes[0].bottom = crate::features::holes::Bottom::Unknown;
    let (required, conveyed) = plan(&i);
    assert!(!required.iter().any(|r| r.id == "dim:hole:5/bore.depth"));
    assert!(required.iter().any(|r| r.id == "dim:hole:5/bore.diameter"));
    let c = conveyed
        .iter()
        .find(|c| c.id == "dim:hole:5/bore.depth")
        .unwrap();
    assert!(c.by.is_empty() && c.why.starts_with("bottom is unknown"));
}
#[test]
fn a_specified_depth_states_an_unknown_bottom() {
    // A caller's stated depth (e.g. from the file's PMI) on a hole whose bottom recognition
    // cannot classify is carried, and the hole is no longer reported as unknown.
    let mut i = input();
    i.holes = vec![hole(5, 15., 15.)];
    i.holes[0].depth = Some(5.4);
    i.holes[0].bottom = crate::features::holes::Bottom::Unknown;
    let unknown = |conveyed: &[Conveyed]| {
        conveyed
            .iter()
            .any(|c| c.id == "dim:hole:5/bore.depth" && c.why.starts_with("bottom is unknown"))
    };
    assert!(unknown(&plan(&i).1));
    let mut s = Required::new(
        "pmi:depth".into(),
        Kind::Size {
            feature: "hole:5".into(),
            role: "bore.depth".into(),
            kind: SizeKind::Length,
        },
        5.4,
        1,
        Tolerance::General,
    );
    s.covers = vec!["hole:5".into()];
    i.specified = vec![s];
    let (required, conveyed) = plan(&i);
    assert!(
        required
            .iter()
            .any(|r| r.id == "pmi:depth" && (r.nominal - 5.4).abs() < 1e-9)
    );
    assert!(!unknown(&conveyed));
}
#[test]
fn compound_hole_preserves_every_quantity() {
    let mut i = input();
    let mut h = hole(1, 50., 30.);
    h.depth = Some(5.);
    for (role, nominal, kind) in [
        ("counterbore.diameter", 12., SizeKind::Diameter),
        ("counterbore.depth", 2., SizeKind::Length),
        ("spotface.diameter", 16., SizeKind::Diameter),
        ("spotface.depth", 1., SizeKind::Length),
        ("countersink.diameter", 20., SizeKind::Diameter),
        ("countersink.angle", 90., SizeKind::Angle),
    ] {
        h.details.push(Size::new(role.into(), nominal, kind));
    }
    i.holes.push(h);
    let rs = plan(&i).0;
    assert_eq!(size_count(&rs), 8);
    let angle = rs
        .iter()
        .find(|r| matches!(&r.kind,Kind::Size {role,..} if role=="countersink.angle"))
        .unwrap();
    assert!(matches!(
        angle.dimension_kind(|_| pmi::FeatureId(0)),
        pmi::DimensionKind::Size {
            angle: Some(pmi::AngleSelection::Equal),
            ..
        }
    ));
}
// dimension_rules grid: one size, one centre, pitch for each varying coordinate.
#[test]
fn plate_has_eleven_requirements_and_conveys_member_locations() {
    let mut i = input();
    box_planes(&mut i);
    for x in [20., 50., 80.] {
        for y in [15., 45.] {
            i.holes.push(hole(i.holes.len(), x, y));
        }
    }
    i.patterns.push(pattern(&i, Arrangement::Grid));
    let mut h = hole(8, 50., 30.);
    h.diameter = 8.;
    i.holes.push(h);
    let mut h = hole(9, 95., 30.);
    h.diameter = 4.2;
    i.holes.push(h);
    let (rs, cs) = plan(&i);
    assert_eq!(rs.len(), 11, "{rs:#?}");
    assert!(rs.iter().any(|r| r.count == 6 && r.nominal == 6.6));
    assert_eq!(
        rs.iter()
            .filter(|r| matches!(r.pattern, Some(PatternRole::Pitch { .. })))
            .count(),
        2
    );
    assert!(
        rs.iter()
            .any(|r| r.pattern == Some(PatternRole::Pitch { intervals: 2 }) && r.nominal == 30.)
    );
    assert!(
        cs.iter()
            .all(|c| !c.by.is_empty() && c.by.iter().all(|id| rs.iter().any(|r| r.id == *id)))
    );
}
#[test]
fn pattern_origins_name_each_grids_located_support_without_replanning() {
    // Specify planned every pattern alone to learn its origin support; a smaller grid whose
    // members a larger one takes has no location of its own in the full plan.
    let mut i = input();
    box_planes(&mut i);
    for x in [10., 30., 50.] {
        for y in [15., 45.] {
            let mut h = hole(i.holes.len(), x, y);
            h.support.faces = vec![i.holes.len()];
            i.holes.push(h);
        }
    }
    let big = pattern(&i, Arrangement::Grid);
    let small = Pattern {
        members: big.members[..4].to_vec(),
        arrangement: Arrangement::Grid,
    };
    i.patterns = vec![big.clone(), small.clone()];
    let origins = super::pattern_origins(&i);
    assert_eq!(origins.len(), 2);
    let located = |i: &Input, p: &Pattern| {
        plan(i).0.into_iter().find_map(|r| match r.kind {
            Kind::Location { to, .. } if to.feature == p.id() => Some(to),
            _ => None,
        })
    };
    let mut alone = i.clone();
    alone.patterns = vec![small.clone()];
    alone
        .holes
        .retain(|h| small.members.contains(&h.support.feature));
    for (p, planned) in [(&big, located(&i, &big)), (&small, located(&alone, &small))] {
        let origin = origins.iter().find(|s| s.feature == p.id()).unwrap();
        assert_eq!(Some(origin), planned.as_ref());
    }
    assert!(located(&i, &small).is_none());
}
#[test]
fn grid_is_located_by_centre_and_line_by_first_member() {
    for arrangement in [Arrangement::Grid, Arrangement::Line] {
        let mut i = input();
        box_planes(&mut i);
        i.holes = vec![hole(1, 10., 20.), hole(2, 30., 20.), hole(3, 50., 20.)];
        i.patterns.push(pattern(&i, arrangement.clone()));
        let rs = plan(&i).0;
        let expected = if arrangement == Arrangement::Grid {
            PatternRole::Centre
        } else {
            PatternRole::FirstMember
        };
        assert!(rs.iter().any(|r| r.pattern == Some(expected.clone())
            && r.nominal
                == if arrangement == Arrangement::Grid {
                    30.
                } else {
                    10.
                }));
        assert!(rs.iter().any(|r|r.pattern==Some(PatternRole::Pitch {intervals:2}) && r.nominal==20.));
    }
}
#[test]
fn uneven_or_missing_lattice_members_are_dimensioned_singly() {
    for holes in [
        vec![hole(1, 10., 10.), hole(2, 20., 13.), hole(3, 35., 10.)],
        vec![hole(1, 10., 10.), hole(2, 20., 10.), hole(3, 10., 20.)],
    ] {
        let mut i = input();
        i.holes = holes;
        i.patterns.push(pattern(&i, Arrangement::Grid));
        let rs = plan(&i).0;
        assert!(!rs.iter().any(|r| r.pattern.is_some()));
        assert!(rs.iter().any(|r| r.count == 3));
    }
}
#[test]
fn oblique_coaxial_or_nonidentical_pattern_is_declined() {
    for mode in 0..4 {
        let mut i = input();
        i.holes = vec![hole(1, 10., 10.), hole(2, 30., 10.)];
        match mode {
            0 => {
                for h in &mut i.holes {
                    h.direction = [0., 0.6, 0.8];
                }
            }
            1 => {
                i.holes[1].support.at = i.holes[0].support.at;
                i.holes[1].support.at[2] += 10.;
            }
            2 => i.holes[1].diameter = 8.,
            _ => i.holes[1].depth = Some(5.),
        }
        i.patterns.push(pattern(&i, Arrangement::Line));
        assert!(!plan(&i).0.iter().any(|r| r.pattern.is_some()));
    }
}
fn circle(n: usize) -> Input {
    let mut i = input();
    for j in 0..n {
        let angle = j as f64 * std::f64::consts::TAU / n as f64;
        i.holes
            .push(hole(j, 50. + 20. * angle.cos(), 30. + 20. * angle.sin()));
    }
    i.patterns.push(pattern(
        &i,
        Arrangement::BoltCircle {
            centre: [50., 30., 10.],
            diameter: 40.,
        },
    ));
    i
}
#[test]
fn small_bolt_circle_requires_parallel_centre_corroboration() {
    for n in [3, 4, 5, 6] {
        let mut i = circle(n);
        assert_eq!(
            plan(&i)
                .0
                .iter()
                .any(|r| r.pattern == Some(PatternRole::Centre)),
            n >= 5
        );
        i.round_axes.push(([50.49, 30., 10.], [0., 0., 1.]));
        assert!(
            plan(&i)
                .0
                .iter()
                .any(|r| r.pattern == Some(PatternRole::Centre))
        );
        i.round_axes[0].1 = [1., 0., 0.];
        assert_eq!(
            plan(&i)
                .0
                .iter()
                .any(|r| r.pattern == Some(PatternRole::Centre)),
            n >= 5
        );
    }
    let mut i = circle(4);
    let mut h = hole(10, 50., 30.);
    h.diameter = 8.;
    i.holes.push(h);
    assert!(
        plan(&i)
            .0
            .iter()
            .any(|r| r.pattern == Some(PatternRole::Centre))
    );
}
#[test]
fn missing_duplicate_and_overlapping_members_do_not_claim_twice() {
    let mut i = input();
    i.holes = vec![hole(1, 10., 20.), hole(2, 30., 20.), hole(3, 50., 20.)];
    let mut p = pattern(&i, Arrangement::Line);
    p.members.push("missing".into());
    i.patterns.push(p);
    assert!(!plan(&i).0.iter().any(|r| r.pattern.is_some()));
    i.patterns.clear();
    i.patterns.push(pattern(&i, Arrangement::Line));
    let mut p = i.patterns[0].clone();
    p.members.pop();
    i.patterns.push(p);
    let rs = plan(&i).0;
    assert_eq!(size_count(&rs), 1);
    assert!(rs.iter().any(|r| r.count == 3));
}
// repeated_dimensions: one pitch for parallel rows on the same physical stations.
#[test]
fn parallel_rows_share_pitch_but_different_stations_do_not() {
    for offset in [0., 5.] {
        let mut i = input();
        for (j, (x, y)) in [
            (10., 10.),
            (30., 10.),
            (50., 10.),
            (10. + offset, 40.),
            (30. + offset, 40.),
            (50. + offset, 40.),
        ]
        .into_iter()
        .enumerate()
        {
            i.holes.push(hole(j, x, y));
        }
        for ids in [[0, 1, 2], [3, 4, 5]] {
            i.patterns.push(Pattern {
                members: ids
                    .iter()
                    .map(|&j| i.holes[j].support.feature.clone())
                    .collect(),
                arrangement: Arrangement::Line,
            });
        }
        assert_eq!(
            plan(&i)
                .0
                .iter()
                .filter(|r| matches!(r.pattern, Some(PatternRole::Pitch { .. })))
                .count(),
            if offset == 0. { 1 } else { 2 }
        );
    }
}
#[test]
fn face_level_and_axis_location_share_one_statement() {
    let a = loc("level", 0., 12.5, true);
    let b = loc("hole", 0., 12.5, false);
    let (rs, cs) = merged(vec![a, b], &["hole"], false);
    assert_eq!(rs.len(), 1);
    assert_eq!(rs[0].id, "hole");
    assert_eq!(cs[0].by, ["hole"]);
}
// lint/redundancy and h5_chains: physical station graphs, no closed driving chains.
#[test]
fn closed_plane_chain_conveys_last_interval_or_makes_a_reference() {
    for references in [false, true] {
        let (rs, cs) = merged(
            vec![
                loc("a", 0., 10., true),
                loc("b", 10., 30., true),
                loc("c", 0., 30., true),
            ],
            &[],
            references,
        );
        if references {
            assert_eq!(rs.len(), 3);
            assert_eq!(rs[2].reference.as_ref().unwrap(), &["a", "b"]);
        } else {
            assert_eq!(rs.len(), 2);
            assert_eq!(cs[0].by, ["a", "b"]);
        }
    }
}
#[test]
fn equal_values_different_planes_and_point_paths_are_not_determination() {
    let rs = vec![
        loc("a", 0., 10., true),
        loc("b", 20., 30., true),
        loc("c", 0., 30., true),
    ];
    assert_eq!(merged(rs, &[], false).0.len(), 3);
    let rs = vec![
        loc("a", 0., 10., false),
        loc("b", 10., 30., false),
        loc("c", 0., 30., true),
    ];
    assert_eq!(merged(rs, &[], false).0.len(), 3);
}
#[test]
fn no_toleranced_dimension_is_made_reference_and_specified_chain_is_retained() {
    for tol in [
        Tolerance::General,
        Tolerance::Basic,
        Tolerance::Explicit("±0.1".into()),
    ] {
        let rs = [
            loc("a", 0., 10., true),
            loc("b", 10., 30., true),
            loc("c", 0., 30., true),
        ]
        .map(|mut r| {
            r.tolerance = tol.clone();
            r
        })
        .to_vec();
        let (rs, _) = merged(rs, &["c"], true);
        assert!(rs.iter().all(|r| r.reference.is_none()));
        assert!(rs.iter().any(|r| r.id == "c"));
    }
}
#[test]
fn mixed_tolerance_chain_does_not_determine_a_basic_interval() {
    let mut c = loc("c", 0., 30., true);
    c.tolerance = Tolerance::Basic;
    assert_eq!(
        merged(
            vec![loc("a", 0., 10., true), loc("b", 10., 30., true), c],
            &[],
            true
        )
        .0
        .len(),
        3
    );
}
/// A physical plane (faces 1000..) on each bound of every axis that has no plane yet: the
/// planner never anchors a location to the bounding box itself.
fn box_planes(i: &mut Input) {
    for axis in 0..3 {
        if i.planes.iter().any(|p| p.axis == axis) {
            continue;
        }
        for end in 0..2 {
            let mut at = [0.; 3];
            at[axis] = i.bounds[end][axis];
            let mut s = support(
                &format!("plane:{axis}:{}", if end == 0 { "min" } else { "max" }),
                at,
                true,
            );
            s.faces = vec![1000 + 2 * axis + end];
            i.planes.push(Plane {
                support: s,
                axis,
                body: 0,
            });
        }
    }
}
fn add_planes(i: &mut Input, axis: usize, stations: &[f64]) {
    for (j, &v) in stations.iter().enumerate() {
        let mut at = [0.; 3];
        at[axis] = v;
        i.planes.push(Plane {
            support: support(&format!("plane:{axis}:{j}"), at, true),
            axis,
            body: 0,
        });
    }
}
#[test]
fn explicit_step_heights_and_tied_shoulders_have_one_owner() {
    let mut i = input();
    for (axis, stations) in [
        (0, vec![0., 20., 80., 100.]),
        (1, vec![0., 30., 60.]),
        (2, vec![0., 4., 10.]),
    ] {
        add_planes(&mut i, axis, &stations);
    }
    i.steps.heights = vec![
        i.planes
            .iter()
            .find(|p| p.axis == 2 && p.support.at[2] == 4.)
            .unwrap()
            .support
            .clone(),
    ];
    i.steps.shoulders = i
        .planes
        .iter()
        .filter(|p| {
            p.axis < 2 && p.support.at[p.axis] > 0. && p.support.at[p.axis] < i.bounds[1][p.axis]
        })
        .cloned()
        .collect();
    let rs = plan(&i).0;
    assert_eq!(rs.len(), 7);
    for nominal in [100., 60., 10., 20., 80., 30., 4.] {
        assert!(rs.iter().any(|r| r.nominal == nominal));
    }
}
#[test]
fn datums_choose_label_order_explicit_origin_overrides_and_zero_is_omitted() {
    let mut i = input();
    add_planes(&mut i, 0, &[0., 20., 100.]);
    i.planes[0].support.faces = vec![0];
    i.planes[1].support.faces = vec![1];
    i.planes[2].support.faces = vec![2];
    i.datums = vec![
        Datum {
            label: "B".into(),
            faces: vec![0],
            plane: None,
        },
        Datum {
            label: "A".into(),
            faces: vec![2],
            plane: None,
        },
    ];
    i.holes.push(hole(1, 20., 30.));
    assert!(plan(&i).0.iter().any(|r| r.nominal == 80.));
    i.policy.origins[0] = Origin::Datum("B".into());
    assert!(plan(&i).0.iter().any(|r| r.nominal == 20.));
    i.policy.origins[0] = Origin::Maximum;
    assert!(plan(&i).0.iter().any(|r| r.nominal == 80.));
    i.policy.origins[0] = Origin::Minimum;
    i.holes[0].support.at[0] = 0.;
    assert!(!plan(&i).0.iter().any(|r| r.nominal == 0.));
}
#[test]
fn swapping_datum_a_replans_hole_locations_from_the_new_datum() {
    let mut i = input();
    box_planes(&mut i);
    add_planes(&mut i, 0, &[0., 100.]);
    for (j, p) in i.planes.iter_mut().filter(|p| p.axis == 0).enumerate() {
        p.support.faces = vec![j];
    }
    i.holes = vec![hole(1, 20., 30.), hole(2, 65., 30.)];
    i.holes[1].diameter = 4.;
    let x_from = |i: &Input| {
        let rs = plan(i).0;
        ["hole:1", "hole:2"].map(|h| {
            rs.iter()
                .find_map(|r| match &r.kind {
                    Kind::Location { from, to, .. }
                        if r.kind.axis() == Some(0) && to.feature == h =>
                    {
                        Some((from.faces.clone(), r.nominal))
                    }
                    _ => None,
                })
                .unwrap()
        })
    };
    for (face, expected) in [(0, [20., 65.]), (1, [80., 35.]), (0, [20., 65.])] {
        i.datums = vec![Datum::new("A".into(), vec![face])];
        for ((from, nominal), want) in x_from(&i).into_iter().zip(expected) {
            assert_eq!(from, [face]);
            assert_eq!(nominal, want);
        }
    }
}
#[test]
fn distinct_bodies_never_merge_equal_plane_spans() {
    let a = loc("a", 0., 10., true);
    let mut b = loc("b", 0., 10., true);
    if let Kind::Location { to, .. } = &mut b.kind {
        to.body = Some(1);
    }
    assert_eq!(merged(vec![a, b], &[], false).0.len(), 2);
}
#[test]
fn recognition_order_member_order_and_faces_do_not_change_output_or_ids() {
    let mut i = input();
    for x in [20., 50., 80.] {
        for y in [15., 45.] {
            i.holes.push(hole(i.holes.len(), x, y));
        }
    }
    i.patterns.push(pattern(&i, Arrangement::Grid));
    add_planes(&mut i, 0, &[0., 20., 80., 100.]);
    i.steps.axis = 0;
    i.steps.heights = i.planes[1..3].iter().map(|p| p.support.clone()).collect();
    i.steps.shoulders = vec![Plane {
        support: support("shoulder:40", [0., 40., 0.], true),
        axis: 1,
        body: 0,
    }];
    i.deferred = vec![
        Deferred {
            id: "deferred:pocket:42".into(),
            faces: vec![42],
            family: "pockets".into(),
            reason: None,
        },
        Deferred {
            id: "deferred:slot:43".into(),
            faces: vec![43],
            family: "slots".into(),
            reason: None,
        },
    ];
    let expected = plan(&i);
    i.holes.reverse();
    i.planes.reverse();
    i.patterns[0].members.reverse();
    i.datums.reverse();
    i.steps.heights.reverse();
    i.steps.shoulders.reverse();
    i.deferred.reverse();
    assert_eq!(expected, plan(&i));
    assert_eq!(expected, plan(&i));
}
#[test]
fn pmi_group_and_dimensions_use_consumers_feature_arena() {
    let mut i = input();
    i.holes = vec![hole(1, 10., 20.), hole(2, 30., 20.)];
    let p = pattern(&i, Arrangement::Line);
    assert!(
        matches!(p.pmi_feature(|s|pmi::FeatureId(usize::from(s=="hole:2"))),pmi::Feature::Group {kind:pmi::GroupKind::PatternOfFeatures,members} if members==[pmi::FeatureId(0),pmi::FeatureId(1)])
    );
    assert!(matches!(
        loc("a", 0., 10., false).dimension_kind(|_| pmi::FeatureId(5)),
        pmi::DimensionKind::Location {
            from: pmi::FeatureId(5),
            to: pmi::FeatureId(5),
            ..
        }
    ));
}
#[test]
fn specified_member_remains_an_authority_without_a_conveyed_self_reference() {
    let mut i = input();
    box_planes(&mut i);
    i.holes = vec![hole(1, 10., 20.), hole(2, 30., 20.)];
    i.patterns.push(pattern(&i, Arrangement::Line));
    let mut r = super::rules::test_member_location(&i);
    let generated = r.id.clone();
    r.id = "specified:first-member".into();
    r.tolerance = Tolerance::Basic;
    i.specified.push(r.clone());
    let (rs, cs) = plan(&i);
    assert!(rs.contains(&r));
    assert!(!rs.iter().any(|r| r.id == generated));
    assert_eq!(
        cs.iter().find(|c| c.id == generated).unwrap().by,
        [r.id.clone()]
    );
    assert!(
        cs.iter()
            .find(|c| c.id == generated)
            .unwrap()
            .why
            .contains("regardless of tolerance")
    );
    assert!(!cs.iter().any(|c| c.id == r.id));
}

#[test]
fn specified_tolerance_replaces_generated_equivalent_without_merging_other_features() {
    let mut i = input();
    box_planes(&mut i);
    i.holes = vec![hole(1, 10., 20.)];
    let generated = super::rules::test_member_location(&i);
    let mut specified = generated.clone();
    specified.id = "specified:basic-location".into();
    specified.tolerance = Tolerance::Basic;
    i.specified.push(specified.clone());
    let (rs, cs) = plan(&i);
    assert!(rs.contains(&specified));
    assert!(!rs.iter().any(|r| r.id == generated.id));
    let retired = cs.iter().find(|c| c.id == generated.id).unwrap();
    assert_eq!(retired.by, [specified.id]);
    assert!(retired.why.contains("regardless of tolerance"));
    // Equal scalar spans on a different feature remain generated general claims.
    i.holes[0].support.feature = "hole:other".into();
    assert!(
        plan(&i)
            .0
            .iter()
            .any(|r| r.nominal == 10. && r.tolerance == Tolerance::General)
    );
    // Sizes obey the same specified-wins rule.
    let mut size = plan(&i)
        .0
        .into_iter()
        .find(|r| matches!(r.kind, Kind::Size { .. }))
        .unwrap();
    let id = size.id.clone();
    size.id = "specified:basic-size".into();
    size.tolerance = Tolerance::Basic;
    i.specified.push(size.clone());
    let (rs, cs) = plan(&i);
    assert!(rs.contains(&size));
    assert!(!rs.iter().any(|r| r.id == id));
    assert_eq!(cs.iter().find(|c| c.id == id).unwrap().by, [size.id]);
}

#[test]
fn a_pitch_witness_pair_lies_on_one_row_not_a_diagonal() {
    // The lowest-id member at the second station (hole:1) is diagonal to the first witness.
    let mut i = input();
    i.holes = vec![
        hole(0, 10., 15.),
        hole(1, 30., 45.),
        hole(2, 30., 15.),
        hole(3, 10., 45.),
    ];
    i.patterns.push(pattern(&i, Arrangement::Grid));
    for r in plan(&i)
        .0
        .iter()
        .filter(|r| matches!(r.pattern, Some(PatternRole::Pitch { .. })))
    {
        let Kind::Location { from, to, .. } = &r.kind else {
            panic!("pitch must be a location")
        };
        let axis = &r.kind.axis().unwrap();
        let other = 1 - axis;
        assert!((from.at[other] - to.at[other]).abs() < 1e-9, "{}", r.id);
        assert!((r.nominal - (to.at[*axis] - from.at[*axis]).abs()).abs() < 1e-9);
    }
}
#[test]
fn pitch_endpoints_are_actual_members_with_only_their_own_faces() {
    for arrangement in [Arrangement::Line, Arrangement::Grid] {
        let mut i = input();
        for x in [10., 30., 50.] {
            for y in if arrangement == Arrangement::Grid {
                vec![15., 45.]
            } else {
                vec![15.]
            } {
                let mut h = hole(i.holes.len(), x, y);
                h.support.faces = vec![100 + i.holes.len()];
                i.holes.push(h);
            }
        }
        i.patterns.push(pattern(&i, arrangement));
        let rs = plan(&i).0;
        for r in rs
            .iter()
            .filter(|r| matches!(r.pattern, Some(PatternRole::Pitch { .. })))
        {
            let Kind::Location { from, to, .. } = &r.kind else {
                panic!("pitch must be a location")
            };
            let axis = &r.kind.axis().unwrap();
            for endpoint in [from, to] {
                let member = i
                    .holes
                    .iter()
                    .find(|h| h.support.feature == endpoint.feature)
                    .unwrap();
                assert_eq!(endpoint, &member.support);
                assert_eq!(endpoint.faces.len(), 1);
            }
            assert!((to.at[*axis] - from.at[*axis] - r.nominal).abs() < 1e-6);
        }
        i.holes.reverse();
        i.patterns[0].members.reverse();
        assert_eq!(rs, plan(&i).0);
    }
}

#[test]
fn unpatterned_counted_sizes_have_multiple_elements_identity() {
    let mut i = input();
    i.holes = vec![hole(1, 10., 20.), hole(2, 31., 40.)];
    let rs = plan(&i).0;
    let size = rs
        .iter()
        .find(|r| matches!(r.kind, Kind::Size { .. }))
        .unwrap();
    assert!(
        matches!(&size.kind, Kind::Size { feature, .. } if feature == "multiple[hole:1,hole:2]")
    );
    assert_eq!(size.count, 2);
    assert!(!rs.iter().any(|r| r.id.contains("pattern[")));
}

#[test]
fn a_side_without_a_plane_locates_from_its_curved_end_face_or_reports_no_support() {
    // No location is anchored to the bounding box (Specify filtered faceless `envelope:*`
    // supports on GRM-02, the pin and CTC-05). Curved x ends (faces 50, 51) with an x plane
    // inside them: holes and the overall extent measure from the end face at its tangent.
    for (origin, face, nominal) in [(Origin::Minimum, 50, 20.), (Origin::Maximum, 51, 80.)] {
        let mut i = input();
        add_planes(&mut i, 0, &[50.]);
        i.planes[0].support.faces = vec![0];
        for (end, f) in [(0, 50), (1, 51)] {
            let mut s = support(&format!("end:{f}"), [i.bounds[end][0], 0., 0.], false);
            s.faces = vec![f];
            i.ends.push(Plane {
                support: s,
                axis: 0,
                body: 0,
            });
        }
        i.holes = vec![hole(1, 20., 30.)];
        i.holes[0].support.faces = vec![99];
        i.policy.origins[0] = origin;
        let (rs, cs) = plan(&i);
        let (from, n) = rs
            .iter()
            .find_map(|r| match &r.kind {
                Kind::Location { from, to, .. }
                    if r.kind.axis() == Some(0) && to.feature == "hole:1" =>
                {
                    Some((from, r.nominal))
                }
                _ => None,
            })
            .unwrap();
        assert_eq!((from.faces.as_slice(), n), (&[face][..], nominal));
        assert!(rs.iter().any(|r| matches!(&r.kind,
            Kind::Location { from, to, .. } if r.kind.axis() == Some(0) && from.faces == [50] && to.faces == [51])
            && r.nominal == 100.));
        assert!(rs.iter().all(|r| !matches!(&r.kind,
            Kind::Location { from, to, .. } if from.faces.is_empty() || to.faces.is_empty())));
        // y has no face on its bounds: its location and overall extent are reported.
        assert!(
            cs.iter()
                .any(|c| c.id == "dim:envelope:1:overall" && c.by.is_empty())
        );
        assert!(cs.iter().any(|c| c.id == "dim:envelope:1:min/to/hole:1/1"
            && c.why.starts_with("no physical support")));
    }
}

#[test]
fn zero_length_paths_and_patterns_on_both_origins_never_convey_by_nothing() {
    let (rs, cs) = merged(vec![loc("zero", 0., 0., true)], &[], false);
    assert_eq!(rs.len(), 1);
    assert!(cs.is_empty());
    for arrangement in [Arrangement::Line, Arrangement::Grid] {
        let mut i = input();
        i.bounds[0] = [-100., -100., 0.];
        box_planes(&mut i);
        i.holes = if arrangement == Arrangement::Line {
            vec![hole(1, 0., 0.), hole(2, 10., 0.), hole(3, 20., 0.)]
        } else {
            vec![
                hole(1, -10., -10.),
                hole(2, -10., 10.),
                hole(3, 10., -10.),
                hole(4, 10., 10.),
            ]
        };
        for k in 0..2 {
            let mut s = support(&format!("datum:{k}"), [0.; 3], true);
            s.faces = vec![900 + k];
            i.planes.push(Plane {
                support: s,
                axis: k,
                body: 0,
            });
            i.datums.push(Datum {
                label: format!("D{k}"),
                faces: vec![900 + k],
                plane: None,
            });
        }
        i.patterns.push(pattern(&i, arrangement));
        let (rs, cs) = plan(&i);
        assert!(!rs.iter().any(|r| matches!(
            r.pattern,
            Some(PatternRole::Centre | PatternRole::FirstMember)
        )));
        // The patterns' zero-length origin locations are reported as such (never dropped
        // silently); every other conveyed row names surviving requirements.
        assert!(cs.iter().any(|c| c.why.starts_with("zero length")));
        assert!(
            cs.iter()
                .all(|c| (c.by.is_empty() && c.why.starts_with("zero length"))
                    || (!c.by.is_empty() && c.by.iter().all(|id| rs.iter().any(|r| r.id == *id))))
        );
    }
}

#[test]
fn step_and_hole_origins_follow_top_datum_maximum_and_x_max_datum() {
    for choice in 0..3 {
        let mut i = input();
        add_planes(&mut i, 0, &[0., 25., 100.]);
        add_planes(&mut i, 2, &[0., 3., 10.]);
        for (j, p) in i.planes.iter_mut().enumerate() {
            p.support.faces = vec![j];
        }
        i.steps.heights = vec![i.planes[4].support.clone()];
        i.steps.shoulders = vec![i.planes[1].clone()];
        i.holes = vec![hole(1, 20., 30.)];
        // A hole along Y needs both X and Z locations.
        i.holes[0].direction = [0., 1., 0.];
        i.holes[0].support.at[2] = 2.;
        let axis = if choice == 2 { 0 } else { 2 };
        let top = i.planes[if axis == 0 { 2 } else { 5 }].support.clone();
        let nominal = |rs: &[Required], target: &str, axis| {
            rs.iter()
                .find_map(|r| match &r.kind {
                    Kind::Location { to, .. }
                        if to.feature == target && r.kind.axis() == Some(axis) =>
                    {
                        Some(r.nominal)
                    }
                    _ => None,
                })
                .unwrap()
        };
        let baseline = plan(&i).0;
        if choice == 1 {
            i.policy.origins[2] = Origin::Maximum;
        } else {
            i.datums.push(Datum {
                label: "A".into(),
                faces: top.faces,
                plane: None,
            });
        }
        let rs = plan(&i).0;
        let target = if axis == 0 {
            &i.steps.shoulders[0].support.feature
        } else {
            &i.steps.heights[0].feature
        };
        assert_eq!(
            nominal(&baseline, "hole:1", axis),
            if axis == 0 { 20. } else { 2. }
        );
        assert_eq!(
            nominal(&rs, "hole:1", axis),
            if axis == 0 { 80. } else { 8. }
        );
        assert_eq!(
            nominal(&baseline, target, axis),
            if axis == 0 { 25. } else { 3. }
        );
        assert_eq!(nominal(&rs, target, axis), if axis == 0 { 75. } else { 7. });
        assert!(
            rs.iter()
                .filter_map(|r| match &r.kind {
                    Kind::Location { from, to, .. }
                        if r.kind.axis() == Some(axis)
                            && (to.feature == "hole:1" || &to.feature == target) =>
                        Some(from.feature.as_str()),
                    _ => None,
                })
                .all(|id| id == top.feature)
        );
    }
}

#[test]
fn counted_step_ladder_reverses_at_maximum_and_expands_at_interior_origin() {
    let mut i = input();
    i.bounds[1][2] = 40.;
    add_planes(&mut i, 2, &[0., 10., 20., 30., 40.]);
    for (j, p) in i.planes.iter_mut().enumerate() {
        p.support.faces = vec![j];
    }
    i.steps.heights = i.planes[1..4].iter().map(|p| p.support.clone()).collect();
    box_planes(&mut i);
    i.policy.origins[2] = Origin::Maximum;
    let rs = plan(&i).0;
    let repeat = rs.iter().find(|r| r.count == 4).unwrap();
    assert_eq!(repeat.nominal, 10.);
    assert!(
        matches!(&repeat.kind, Kind::Location { from, to, .. } if from.at[2] == 40. && to.at[2] == 30.)
    );
    assert_eq!(rs.len(), 4); // counted repeats are not lint station paths in Draftwright
    i.datums.push(Datum {
        label: "A".into(),
        faces: vec![2],
        plane: None,
    });
    i.policy.origins[2] = Origin::Automatic;
    let rs = plan(&i).0;
    assert!(rs.iter().all(|r| r.count == 1));
    assert!(!rs.iter().any(|r| r.nominal == 0.));
}

#[test]
fn slit_segments_count_one_drilling_but_wide_gaps_blind_and_enlarged_bores_do_not() {
    for (gap, blind, enlarged, expected) in [
        (1.2, false, false, 1),
        (48., false, false, 2),
        (1.2, true, false, 2),
        (1.2, false, true, 2),
    ] {
        let mut i = input();
        let mut a = hole(1, 0., 20.);
        a.traversal = Some(8.9);
        a.support.at[2] = 0.;
        a.direction = [0., 0., 1.];
        let mut b = a.clone();
        b.support.feature = "hole:2".into();
        b.support.at[2] = 8.9 + gap;
        for h in [&mut a, &mut b] {
            if blind {
                h.depth = Some(8.9);
                h.traversal = None;
            }
            if enlarged {
                h.details.push(Size::new(
                    "counterbore.diameter".into(),
                    12.,
                    SizeKind::Diameter,
                ));
            }
        }
        i.holes = vec![a, b];
        let rs = plan(&i).0;
        assert!(
            rs.iter()
                .filter(|r| matches!(r.kind, Kind::Size { .. }))
                .all(|r| r.count == expected)
        );
    }
}
#[test]
fn adapter_keeps_face_identity_and_part_frame_for_real_recognition() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/ties/square_hole_grid.step");
    let part = crate::read_step_file(&path).unwrap();
    let i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
    assert!(!i.holes.is_empty());
    assert!(
        i.holes
            .iter()
            .all(|h| !h.support.faces.is_empty() && h.support.feature.starts_with("hole:"))
    );
    assert_eq!(
        plan(&i),
        plan(&Input::from_recognition(&part, vec![], Policy::default()).unwrap())
    );
    for h in &i.holes {
        let at = i.frame.to_world(h.support.at);
        assert!(at.iter().all(|x| x.is_finite()));
    }
}

// The planning frame's origin is the material centroid, a curved-face integral whose
// transcendentals differ in the last ulp between native libm and WASM's port. On parts centred
// on the file axes it must come out exactly zero, so the Input is identical across targets
// (Draftwright's WASM/native parity; #556 is the general fix for off-axis origins).
#[test]
fn planning_origin_on_a_centred_part_is_exactly_zero() {
    for name in ["prismatic.step", "prismatic_rot_y90.step"] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name);
        let part = crate::read_step_file(&path).unwrap();
        let i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
        assert_eq!(
            i.frame.origin.map(f64::to_bits),
            [0; 3],
            "{name}: {:?}",
            i.frame.origin
        );
    }
}

#[test]
fn principal_direction_normalizes_and_does_not_swallow_small_inclinations() {
    for (d, expected) in [
        ([0., 0., -1.], Some(2)),
        ([1e-9, 2., 0.], Some(1)),
        ([0., 0.01, 1.], None),
        ([0., 0.001, 1.], None),
        ([0.; 3], None),
    ] {
        assert_eq!(super::rules::principal(d), expected);
    }
}

#[test]
fn merged_point_survivor_retains_its_physical_plane_chain_ownership() {
    for references in [false, true] {
        let (rs, cs) = merged(
            vec![
                loc("a-hole", 0., 10., false),
                loc("a-plane", 0., 10., true),
                loc("b", 10., 30., true),
                loc("c", 0., 30., true),
            ],
            &[],
            references,
        );
        assert_eq!(rs[0].id, "a-hole");
        assert_eq!(rs[0].covers, ["a-hole", "a-plane"]);
        if references {
            assert_eq!(rs.len(), 3);
            assert_eq!(rs[2].reference.as_ref().unwrap(), &["a-hole", "b"]);
        } else {
            assert_eq!(rs.len(), 2);
            assert_eq!(cs.iter().find(|c| c.id == "c").unwrap().by, ["a-hole", "b"]);
        }
    }
}

#[test]
fn an_overall_extent_does_not_claim_to_locate_interior_steps() {
    let mut i = input();
    add_planes(&mut i, 0, &[0., 20., 80., 100.]);
    i.steps.axis = 0;
    i.steps.heights = i.planes[1..3].iter().map(|p| p.support.clone()).collect();
    let rs = plan(&i).0;
    let overall = rs.iter().find(|r| r.nominal == 100.).unwrap();
    assert_eq!(overall.covers, ["plane:0:0", "plane:0:3"]);
    for (nominal, feature) in [(20., "plane:0:1"), (80., "plane:0:2")] {
        assert_eq!(
            rs.iter().find(|r| r.nominal == nominal).unwrap().covers,
            [feature]
        );
    }
}

#[test]
fn from_recognition_with_reuses_the_callers_recognition() {
    use crate::correspondence::RECOGNITIONS;
    let count = || RECOGNITIONS.with(std::cell::Cell::get);
    for fixture in [
        "tests/fixtures/ties/square_hole_grid.step",
        "tests/fixtures/golden_plates_pads_levels_and_slanted_steps.step",
        "tests/fixtures/specify/pin.step.gz",
    ] {
        let part =
            crate::read_step_file(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(fixture))
                .unwrap();
        let before = count();
        let recognition = crate::correspondence::recognise(&part);
        let reused =
            Input::from_recognition_with(&part, &recognition, vec![], Policy::default()).unwrap();
        assert_eq!(count() - before, 1, "{fixture}: recognised once");
        let before = count();
        let fresh = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
        assert_eq!(count() - before, 1, "{fixture}");
        assert_eq!(reused, fresh, "{fixture}");
    }
}

#[test]
fn the_uncarried_planning_move_gives_the_carried_moves_input() {
    // #553: the planning frame's move no longer carries every face's master integrals. On a
    // trimmed prismatic, turned and threaded part, and one whose step levels pass or fail on
    // their face areas (`features::levels`' area thresholds), the input is the one the carried
    // move gave, byte for byte, both fresh and from the caller's recognition.
    use super::recognition::CARRY_EVERY_INTEGRAL;
    for fixture in [
        "tests/fixtures/prismatic.step",
        "tests/fixtures/golden_turned_steps_and_grooves.step",
        "tests/fixtures/ap242/specify/thumbwheel_thread_knurl.step.gz",
        "tests/fixtures/local_steps/both_ends.step.gz",
    ] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(fixture);
        let read = || crate::read_step_file(&path).unwrap();
        let json = |i: Input| serde_json::to_string(&i).unwrap();
        let part = read();
        assert!(
            !std::ptr::eq(part.recognition_part(), &part),
            "{fixture}: a part with STEP master pcurves"
        );
        CARRY_EVERY_INTEGRAL.set(true);
        let carried = json(Input::from_recognition(&read(), vec![], Policy::default()).unwrap());
        CARRY_EVERY_INTEGRAL.set(false);
        let fresh = json(Input::from_recognition(&read(), vec![], Policy::default()).unwrap());
        let recognition = crate::correspondence::recognise(&part);
        let reused = json(
            Input::from_recognition_with(&part, &recognition, vec![], Policy::default()).unwrap(),
        );
        assert_eq!(fresh, carried, "{fixture}");
        assert_eq!(reused, carried, "{fixture}");
    }
}

#[test]
fn owned_elsewhere_conveys_the_shoulder_levels_it_names_and_is_additive() {
    for fixture in [
        "tests/fixtures/ties/square_pocket.step",
        "tests/fixtures/golden_plates_pads_levels_and_slanted_steps.step",
    ] {
        let part =
            crate::read_step_file(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(fixture))
                .unwrap();
        let mut i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
        let today = plan(&i);
        // Unset: not serialised, JSON without it reads back as the same Input and plan.
        let json = serde_json::to_value(&i).unwrap();
        assert!(json.get("owned_elsewhere").is_none(), "{fixture}");
        let read: Input = serde_json::from_value(json).unwrap();
        assert_eq!(read, i, "{fixture}");
        assert_eq!(plan(&read), today, "{fixture}");
        // Set to every shoulder's faces: no shoulder level is required, each is conveyed.
        assert!(!i.steps.shoulders.is_empty(), "{fixture}: has shoulders");
        let ids: Vec<Id> = i
            .steps
            .shoulders
            .iter()
            .map(|p| {
                let origin = super::rules::origin(&i, p.axis);
                super::rules::location(&origin, &p.support, p.axis, None, &i).id
            })
            .collect();
        assert!(
            ids.iter().all(|id| today.0.iter().any(|r| r.id == *id)),
            "{fixture}: today every shoulder is located"
        );
        i.owned_elsewhere = i
            .steps
            .shoulders
            .iter()
            .flat_map(|p| p.support.faces.iter().copied())
            .collect();
        let (rs, cs) = plan(&i);
        // The planes each shoulder covers go with it.
        let mut skipped = ids.clone();
        for (p, id) in i.steps.shoulders.iter().zip(&ids) {
            let origin = super::rules::origin(&i, p.axis);
            let covers = &today.0.iter().find(|r| r.id == *id).unwrap().covers;
            for q in i.planes.iter().filter(|q| {
                q.axis == p.axis
                    && q.support.feature != p.support.feature
                    && covers.contains(&q.support.feature)
            }) {
                skipped.push(super::rules::location(&origin, &q.support, q.axis, None, &i).id);
            }
        }
        let ids = skipped;
        // Every other requirement is unchanged.
        for r in today.0.iter().filter(|r| !ids.contains(&r.id)) {
            assert!(rs.contains(r), "{fixture}: {} changed or lost", r.id);
        }
        for id in &ids {
            assert!(!rs.iter().any(|r| r.id == *id), "{fixture}: {id} required");
            assert!(
                cs.iter().any(|c| c.id == *id
                    && c.by.is_empty()
                    && c.why == "deferred: owned by the caller's planner"),
                "{fixture}: {id} not conveyed"
            );
        }
    }
    // A plane the shoulder covers (its faces all on the shoulder) is conveyed with it.
    let mut i = input();
    add_planes(&mut i, 0, &[0., 40., 100.]);
    for (p, faces) in i.planes.iter_mut().zip([vec![10], vec![1, 2], vec![12]]) {
        p.support.faces = faces;
    }
    let mut wall = i.planes[1].clone();
    wall.support.feature = "plane:0:wall".into();
    wall.support.faces = vec![2];
    i.planes.push(wall.clone());
    i.steps.shoulders = vec![i.planes[1].clone()];
    let origin = super::rules::origin(&i, 0);
    let ids: Vec<Id> = [&i.planes[1], &wall]
        .iter()
        .map(|p| super::rules::location(&origin, &p.support, 0, None, &i).id)
        .collect();
    let today = plan(&i).0;
    let shoulder = today.iter().find(|r| r.id == ids[0]).unwrap();
    assert!(shoulder.covers.contains(&wall.support.feature));
    i.owned_elsewhere = vec![1];
    let (rs, cs) = plan(&i);
    for id in &ids {
        assert!(!rs.iter().any(|r| r.id == *id), "{id} required");
        assert!(
            cs.iter()
                .any(|c| c.id == *id && c.why == "deferred: owned by the caller's planner"),
            "{id} not conveyed"
        );
    }
}

#[test]
fn pocket_floor_is_deferred_and_never_acquires_a_step_height() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/ties/square_pocket.step");
    let part = crate::read_step_file(&path).unwrap();
    let i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
    let pockets: Vec<_> = i
        .deferred
        .iter()
        .filter(|d| d.family.contains("pocket") || d.family.contains("recess"))
        .collect();
    assert!(!pockets.is_empty());
    assert!(i.steps.heights.is_empty());
    let (rs, cs) = plan(&i);
    // The envelope, and the pocket's plane levels (its floor and four walls), each located from
    // its axis's origin as a shoulder, never as a height on the ladder.
    assert_eq!(rs.len(), 8);
    let floor: Vec<_> = i.steps.shoulders.iter().filter(|p| p.axis == 2).collect();
    assert_eq!(floor.len(), 1);
    assert!(
        pockets
            .iter()
            .any(|d| floor[0].support.faces.iter().all(|f| d.faces.contains(f)))
    );
    assert!(rs.iter().any(
        |r| matches!(&r.kind, Kind::Location { to, .. } if to.faces == floor[0].support.faces)
    ));
    assert!(pockets.iter().all(|d| {
        cs.iter()
            .any(|c| c.id == d.id && c.by.is_empty() && c.why.starts_with("deferred: owned by "))
    }));
}

#[test]
fn step_ladder_uses_base_heights_and_consolidates_equal_rises() {
    let mut i = input();
    i.bounds[1][2] = 40.;
    add_planes(&mut i, 2, &[0., 10., 20., 30., 40.]);
    i.steps.heights = i.planes[1..4].iter().map(|p| p.support.clone()).collect();
    box_planes(&mut i);
    let rs = plan(&i).0;
    let ladder: Vec<_> = rs.iter().filter(|r| r.count == 4).collect();
    assert_eq!(ladder.len(), 1);
    assert_eq!(ladder[0].nominal, 10.);
    assert_eq!(ladder[0].covers.len(), 3);
    assert_eq!(rs.len(), 4); // three envelope extents plus a counted rise
    i.steps.heights[1].at[2] = 23.;
    let rs = plan(&i).0;
    assert_eq!(rs.len(), 6);
    assert!(rs.iter().any(|r| r.nominal == 23. && r.count == 1));
}

#[test]
fn arbitrary_interior_planes_are_not_step_requirements() {
    let mut i = input();
    for k in 0..3 {
        let top = i.bounds[1][k];
        add_planes(&mut i, k, &[0., 2., top]);
    }
    assert_eq!(plan(&i).0.len(), 3);
}

#[test]
fn turned_envelope_states_its_length_and_outer_diameter() {
    // A turned envelope has no Cartesian box extents: its length between the end planes, and
    // its outer diameter as a diameter (the pin: 32 overall, the 10 mm step is the OD). Nothing
    // is left deferred to the envelope.
    let (i, rs, cs) = specify_part("pin.step.gz");
    assert!(!i.cartesian_envelope);
    let lengths: Vec<_> = rs
        .iter()
        .filter(|r| {
            matches!(&r.kind, Kind::Location { from, to, .. }
            if r.kind.axis() == Some(2) && from.plane && to.plane && r.covers.contains(&from.feature)
                && r.covers.contains(&to.feature))
        })
        .map(|r| r.nominal)
        .collect();
    assert_eq!(lengths, [32.]);
    assert!(!rs.iter().any(
        |r| matches!(&r.kind, Kind::Location { .. } if r.kind.axis() != Some(2)
        && r.covers.len() == 2 && r.covers.iter().all(|c| c.starts_with("end:")))
    ));
    assert!(rs.iter().any(|r| r.nominal == 10.
        && matches!(
            &r.kind,
            Kind::Size {
                kind: SizeKind::Diameter,
                ..
            }
        )));
    assert!(!cs.iter().any(|c| c.id.starts_with("deferred:envelope:")));
    // Without a turned step on the outline (the disc), the envelope cylinder states it.
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/turned_body_disc.step");
    let part = crate::read_step_file(&path).unwrap();
    let mut i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
    assert!(!i.cartesian_envelope);
    i.sizes
        .retain(|s| s.support.feature.starts_with("envelope:"));
    assert_eq!(i.sizes.len(), 1);
    let across = i.bounds[1][0] - i.bounds[0][0];
    assert!((i.sizes[0].size.nominal - across).abs() < 1e-6);
}

#[test]
fn recognition_keeps_the_unowned_step_height_in_a_mixed_part() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/golden_plates_pads_levels_and_slanted_steps.step");
    let part = crate::read_step_file(&path).unwrap();
    let i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
    assert_eq!(i.steps.heights.len(), 1);
    assert_eq!(i.steps.heights[0].faces, [14]);
    let height = i.steps.heights[0].at[2] - i.bounds[0][2];
    assert!((height - 16.).abs() < 1e-6);
    assert!(plan(&i).0.iter().any(
        |r| (r.nominal - height).abs() < 1e-6 && r.covers.contains(&i.steps.heights[0].feature)
    ));
    assert!(i.deferred.iter().any(|d| d.family == "pads"));
    assert!(
        i.deferred
            .iter()
            .any(|d| d.family.contains("pocket") || d.family.contains("recess"))
    );
}

#[test]
fn cylindrical_boss_caps_are_deferred_with_their_consulted_faces() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/revisions/boss_resized.old.step.gz");
    let part = crate::read_step_file(&path).unwrap();
    let i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
    let local = part.transformed(&i.frame.normalisation()).unwrap();
    let found = crate::features::recognise(&local);
    assert!(!found.bosses.is_empty());
    for (boss, defining) in found.bosses.iter().zip(&found.defining["bosses"]) {
        let axis = super::rules::principal(boss.axis).unwrap();
        let cap = local
            .faces
            .iter()
            .enumerate()
            .find_map(|(f, face)| {
                let crate::kernel::geom::Surface::Plane { frame } = &face.surface else {
                    return None;
                };
                (super::rules::principal(frame.z) == Some(axis)
                    && (frame.origin[axis] - boss.location[axis]).abs() < 1e-6)
                    .then_some(f)
            })
            .expect("the fixture's cylindrical boss has a planar cap");
        assert!(
            !defining.contains(&cap),
            "cap is consulted rather than defining"
        );
        assert!(
            i.deferred
                .iter()
                .any(|d| d.family == "bosses" && d.faces.contains(&cap))
        );
        assert!(i.steps.heights.iter().all(|s| !s.faces.contains(&cap)));
        assert!(
            i.steps
                .shoulders
                .iter()
                .all(|p| !p.support.faces.contains(&cap))
        );
    }
}

#[test]
fn annular_counterbore_floor_is_owned_by_the_hole_depth_not_the_ladder() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/golden_counterbored_and_countersunk_holes.step");
    let part = crate::read_step_file(&path).unwrap();
    let i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
    assert!(
        i.holes
            .iter()
            .any(|h| h.details.iter().any(|s| s.role == "counterbore.depth"))
    );
    assert!(i.steps.heights.is_empty());
    assert!(
        plan(&i)
            .0
            .iter()
            .any(|r| matches!(&r.kind,Kind::Size {role,..} if role=="counterbore.depth"))
    );
}

#[test]
fn oblique_counterbore_depth_starts_at_the_axis_entry_plane_intersection() {
    use crate::kernel::geom::{Surface, dot, sub};
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/ap242/nist/nist_ctc_02_asme1_ap242-e2.stp.gz");
    let part = crate::read_step_file(&path).unwrap();
    let i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
    let hole = i
        .holes
        .iter()
        // 374 and 375 are the far step's faces (far_steps), part of the hole.
        .find(|h| h.support.feature == "hole:98.99.101.102.374.375")
        .unwrap();
    let depth = hole
        .details
        .iter()
        .find(|s| s.role == "counterbore.depth")
        .unwrap();
    assert_eq!(depth.nominal, 21.484724);
    assert_eq!(depth.kind, SizeKind::Length);
    let required = plan(&i)
        .0
        .into_iter()
        .find(|r| r.id == "dim:hole:98.99.101.102.374.375/counterbore.depth")
        .unwrap();
    assert_eq!(
        required.kind,
        Kind::Size {
            feature: hole.support.feature.clone(),
            role: "counterbore.depth".into(),
            kind: SizeKind::Length,
        }
    );
    assert_eq!(required.covers, std::slice::from_ref(&hole.support.feature));
    assert_eq!(required.count, 1);
    assert_eq!(required.nominal, depth.nominal);

    // Independent geometric construction in file coordinates: the entry is on
    // plane 619 and on the counterbore axis; its deep station is the wall's end.
    let Surface::Plane { frame: entry } = part.faces[619].surface else {
        panic!("entry plane")
    };
    let Surface::Cylinder {
        frame: wall,
        radius,
    } = part.faces[98].surface
    else {
        panic!("counterbore wall")
    };
    assert_eq!(radius, 57.5);
    let axis = sub(
        i.frame.to_world(std::array::from_fn(|k| {
            hole.support.at[k] + hole.direction[k]
        })),
        i.frame.to_world(hole.support.at),
    );
    let cos = dot(entry.z, axis);
    assert!(cos.abs() > 1e-9 && cos.abs() < 0.999999);
    assert!(
        part.face_edges(98)
            .iter()
            .any(|e| part.face_edges(619).contains(e))
    );
    let travel = dot(sub(entry.origin, wall.origin), entry.z) / cos;
    let point = std::array::from_fn(|k| wall.origin[k] + travel * axis[k]);
    assert!(dot(sub(point, entry.origin), entry.z).abs() < 1e-8);
    assert!((point[0] + 203.515275872).abs() < 1e-7);
    assert!((point[1] - 200.).abs() < 1e-7);
    assert!((point[2] + 185.).abs() < 1e-7);
    let end = [98, 99]
        .into_iter()
        .map(|f| part.face_projection_bounds(f, axis).unwrap().1)
        .max_by(f64::total_cmp)
        .unwrap();
    assert!((end - dot(point, axis) - required.nominal).abs() < 0.0000005);

    // CTC-04's ⌀12 drill-point holes under ⌀20 × 20 counterbores: drilled 20 from the
    // counterbore floor (their threaded drilling depth, `drill`), 40 from the face.
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/ap242/nist/nist_ctc_04_asme1_ap242.stp.gz");
    let part = crate::read_step_file(&path).unwrap();
    let i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
    let drilled: Vec<_> = i.holes.iter().filter(|h| h.drill.is_some()).collect();
    assert_eq!(drilled.len(), 4);
    for h in drilled {
        let d = h.drill.as_ref().unwrap();
        // From the face (planes 394 and 401) 40; from the coplanar counterbore floors 20.
        assert_eq!((h.depth, &h.start[..]), (Some(40.), &[394, 401][..]));
        assert_eq!((d.depth, &d.start[..]), (20., &[68, 73, 82, 87][..]));
        assert!((d.ends[1].station - d.ends[0].station - 20.).abs() < 1e-6);
    }
}

#[test]
fn perpendicular_entries_keep_their_recognised_depths() {
    for fixture in [
        "golden_counterbored_and_countersunk_holes.step",
        "flat_floor_controls.step.gz",
    ] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(fixture);
        let part = crate::read_step_file(&path).unwrap();
        let i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
        let local = part.transformed(&i.frame.normalisation()).unwrap();
        let found = crate::features::recognise(&local);
        assert!(!i.holes.is_empty());
        assert_eq!(i.holes.len(), found.holes.len());
        for (hole, recognised) in i.holes.iter().zip(&found.holes) {
            assert_eq!(
                hole.depth,
                (recognised.bottom != crate::features::holes::Bottom::Through)
                    .then_some(recognised.depth)
            );
            if let Some(cbore) = &recognised.cbore {
                let depth = hole
                    .details
                    .iter()
                    .find(|s| s.role == "counterbore.depth")
                    .unwrap();
                assert_eq!(depth.nominal, 6.);
                assert_eq!(depth.nominal, cbore.depth);
            }
        }
        let depths: Vec<_> = plan(&i)
            .0
            .into_iter()
            .filter(|r| matches!(&r.kind, Kind::Size { role, .. } if role.ends_with(".depth")))
            .map(|r| r.nominal)
            .collect();
        assert_eq!(
            depths,
            if fixture.starts_with("golden_") {
                vec![6.]
            } else {
                vec![8., 8.]
            }
        );
    }
}

#[test]
fn counted_repeats_are_not_exact_station_edges_in_draftwright_lint() {
    let mut repeat = loc("a-repeat", 0., 10., true);
    repeat.count = 4;
    let (rs, cs) = merged(
        vec![
            repeat,
            loc("b-tail", 10., 40., true),
            loc("c-overall", 0., 40., true),
        ],
        &[],
        true,
    );
    assert_eq!(rs.len(), 3);
    assert!(rs.iter().all(|r| r.reference.is_none()));
    assert!(cs.is_empty());
}

#[test]
fn inclined_hex_recess_walls_are_not_missing_step_levels_10038() {
    let Some(corpus) = std::env::var_os("QUIDDITY_CORPUS") else {
        return;
    };
    let path = std::path::PathBuf::from(corpus).join("mfcadpp/10038.step");
    let part = crate::read_step_file(&path).unwrap();
    let i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
    assert_eq!(i.steps.heights.len(), 1);
    assert_eq!(i.steps.heights[0].faces, [4]);
    let height = i.steps.heights[0].at[2] - i.bounds[0][2];
    assert!((height - 7.167971980549).abs() < 1e-6);
    for face in [45, 48] {
        let d = i
            .deferred
            .iter()
            .find(|d| d.family == "section_recesses" && d.faces.contains(&face))
            .unwrap();
        assert!(plan(&i).1.iter().any(|c| c.id == d.id && c.by.is_empty()));
        assert!(i.steps.heights.iter().all(|s| !s.faces.contains(&face)));
    }
}

#[test]
fn a_far_step_depth_starts_where_the_axis_meets_its_tilted_far_entry() {
    // CTC-02's two 115 mm far steps are entered through a plane tilted 2 degrees from the
    // square: the axis meets it 2.008 mm (57.5 sin 2 / cos 2) short of the trimmed wall's far
    // reach, so the depth is 19.91329, not the wall's 21.92. Far steps count from the far
    // surface: the 75 mm step inside the 115 reads 19.91329 + 8; the 100 mm step (outermost on
    // its hole) keeps its 8.
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/ap242/nist/nist_ctc_02_asme1_ap242-e2.stp.gz");
    let part = crate::read_step_file(&path).unwrap();
    let i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
    let mut found: Vec<(f64, f64)> = Vec::new();
    for h in &i.holes {
        for k in 0..2 {
            let size = |what: &str| {
                h.details
                    .iter()
                    .find(|s| s.role == format!("far_steps.{k}.{what}"))
                    .map(|s| s.nominal)
            };
            if let (Some(d), Some(depth)) = (size("diameter"), size("depth")) {
                found.push((d, depth));
            }
        }
    }
    found.sort_by(|a, b| a.partial_cmp(b).unwrap());
    assert_eq!(
        found,
        [
            (75., 27.91329),
            (75., 27.91329),
            (100., 8.),
            (100., 8.),
            (115., 19.91329),
            (115., 19.91329)
        ]
    );
    // Each far depth starts at the face it is measured from: the 2 degree tilted far entry for
    // the 115 (and the 75 inside it), the square far face for the 100, never a step's own floor.
    let local = part.transformed(&i.frame.normalisation()).unwrap();
    for h in &i.holes {
        let Some(outermost) = h.details.iter().find(|s| s.role == "far_steps.0.diameter") else {
            continue;
        };
        for depth in h
            .details
            .iter()
            .filter(|s| s.role.starts_with("far_steps.") && s.role.ends_with(".depth"))
        {
            assert!(!depth.start.is_empty(), "{}", h.support.feature);
            for &f in &depth.start {
                let crate::kernel::geom::Surface::Plane { frame } = &local.faces[f].surface else {
                    panic!("planar start");
                };
                let square = crate::kernel::geom::dot(frame.z, h.direction).abs() > 1. - 1e-9;
                assert_eq!(
                    square,
                    outermost.nominal == 100.,
                    "{} {f}",
                    h.support.feature
                );
            }
        }
    }
}

#[test]
fn step_levels_on_every_axis_are_shoulders_except_a_hole_steps_floor() {
    // CTC-02's transverse step levels become shoulders on their own axes. The floors of its holes'
    // near and far steps are levels too, but each step's depth already measures its floor, so a
    // shoulder there would state the span twice (e.g. a 100 mm far step's 8 mm).
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/ap242/nist/nist_ctc_02_asme1_ap242-e2.stp.gz");
    let part = crate::read_step_file(&path).unwrap();
    let i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
    let frame = super::levels::planning_frame(crate::frames::infer_part_frame(&part).unwrap());
    let local = part
        .transformed_carrying_integrals(&frame.normalisation())
        .unwrap();
    let found = crate::features::take_inventory(&local, crate::features::recognise_in).unwrap();
    let mut floors = Vec::new();
    for h in &found.holes {
        let axis = super::rules::principal(h.axis).unwrap();
        for s in h.cbore.iter().chain(&h.far_steps) {
            for f in s.faces.iter().flat_map(|&w| local.neighbours(w)) {
                let b = local.face_bounds(f);
                let r = s.diameter / 2. + 1e-4;
                if found.defining["step_levels"].iter().any(|l| l == &vec![f])
                    && (0..3)
                        .filter(|&k| k != axis)
                        .all(|k| b.min[k] >= h.location[k] - r && b.max[k] <= h.location[k] + r)
                {
                    floors.push(f);
                }
            }
        }
    }
    assert!(floors.len() >= 8, "{floors:?}");
    let shoulders = &i.steps.shoulders;
    assert!(shoulders.iter().any(|p| p.axis == 0));
    for p in shoulders {
        assert!(
            !p.support.faces.iter().all(|f| floors.contains(f)),
            "{:?}",
            p.support.faces
        );
    }
}

#[test]
fn a_flat_bore_floor_is_measured_by_the_depth_not_a_shoulder() {
    // Specify's pin: the 8 mm blind bore's flat floor (face 5) is a recognised step level, but
    // the bore's depth measures it; a shoulder location (24 mm from face 6) stated it again.
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/specify/pin.step.gz");
    let part = crate::read_step_file(&path).unwrap();
    let i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
    let hole = i
        .holes
        .iter()
        .find(|h| h.support.faces.contains(&5))
        .unwrap();
    assert_eq!(hole.bottom, crate::features::holes::Bottom::Flat);
    assert!(i.steps.shoulders.iter().all(|p| p.support.faces != [5]));
    let (required, _) = plan(&i);
    assert!(
        required
            .iter()
            .any(|r| r.id == format!("dim:{}/bore.depth", hole.support.feature))
    );
    assert!(!required.iter().any(|r| matches!(&r.kind,
        Kind::Location { from, to, .. } if from.faces == [5] || to.faces == [5])));
}
#[test]
fn a_depth_conveys_a_plane_location_over_the_same_span() {
    // A coplanar two-face shoulder on a blind bore's floor, located from the top origin that is
    // also the bore's entry, states the bore's 8 mm depth again (Specify: CTC-02, mfcad 10252).
    let mut i = input();
    add_planes(&mut i, 2, &[0., 2., 10.]);
    let mut floor = i.planes[1].clone();
    floor.support.faces = vec![7, 8];
    // A different plane 3 um off the floor's station: within the depth's 0.01 mm publication,
    // but not the depth's own floor or coplanar with it, so its location stays required.
    let mut other = i.planes[1].clone();
    other.support.feature = "plane:2:3".into();
    other.support.at[2] = 2.003;
    i.planes.push(other.clone());
    i.steps.shoulders = vec![floor, other];
    let mut h = hole(1, 50., 30.);
    h.depth = Some(8.);
    h.bottom = crate::features::holes::Bottom::Flat;
    i.holes = vec![h];
    i.policy.origins[2] = Origin::Maximum;
    let (required, conveyed) = plan(&i);
    let depth = "dim:hole:1/bore.depth";
    assert!(required.iter().any(|r| r.id == depth));
    let shoulder = "dim:plane:2:2/to/plane:2:1/2";
    assert!(!required.iter().any(|r| r.id == shoulder));
    assert_eq!(
        conveyed.iter().find(|c| c.id == shoulder).unwrap().by,
        [depth]
    );
    assert!(
        required
            .iter()
            .any(|r| r.id == "dim:plane:2:2/to/plane:2:3/2")
    );
}
#[test]
fn step_heights_sit_on_exact_plane_stations_and_split_mixed_clusters() {
    // FTC-09's level cluster near z -96.4 holds faces 98/100 (z -96.154) and face 79 (z -96.629,
    // 0.475 lower). The height took the cluster's station with faces 98/100, and a second,
    // shoulder location stated the 98/100 plane again at its true station.
    let Some(corpus) = std::env::var_os("QUIDDITY_CORPUS") else {
        return;
    };
    let path = std::path::PathBuf::from(corpus).join("nist/nist_ftc_09_asme1_rd.stp");
    let part = crate::read_step_file(&path).unwrap();
    let i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
    assert!(!i.steps.heights.is_empty());
    for s in &i.steps.heights {
        let plane = i
            .planes
            .iter()
            .find(|p| p.axis == 2 && s.faces.iter().all(|f| p.support.faces.contains(f)))
            .unwrap();
        assert_eq!(plane.support.body, s.body);
        assert_eq!(plane.support.at[2], s.at[2], "{}", s.feature);
    }
    let (required, _) = plan(&i);
    let station = i
        .planes
        .iter()
        .find(|p| p.support.faces.contains(&98))
        .unwrap();
    let on = required
        .iter()
        .filter(|r| {
            matches!(&r.kind, Kind::Location { to, .. }
            if r.kind.axis() == Some(2) && (to.at[2] - station.support.at[2]).abs() < 1e-4)
        })
        .count();
    assert_eq!(on, 1);
}
#[test]
fn a_boss_cap_no_record_claims_is_left_to_its_boss() {
    // threaded_connector_109: face 215, the free end of boss 169.173..213, is consulted by the
    // boss and claimed by no published record (face accounting: Supporting). Its step level
    // gave it a shoulder location (119.42 from plane 159); the boss's deferral reports it.
    let Some(corpus) = std::env::var_os("QUIDDITY_CORPUS") else {
        return;
    };
    let path = std::path::PathBuf::from(corpus).join("cadgenbench/threaded_connector_109.step");
    let part = crate::read_step_file(&path).unwrap();
    let i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
    assert!(
        i.deferred
            .iter()
            .any(|d| d.family == "bosses" && d.faces.contains(&215))
    );
    assert!(
        i.steps
            .shoulders
            .iter()
            .all(|p| !p.support.faces.contains(&215))
    );
    let rs = plan(&i).0;
    let located = |face: usize| {
        rs.iter().any(|r| matches!(&r.kind,
            Kind::Location { from, to, .. } if from.faces.contains(&face) || to.faces.contains(&face)))
    };
    assert!(!located(215));
    // Caps 18 and 160 are claimed by published step-level records (accounting: Feature), so
    // they keep their interim shoulder locations.
    assert!(located(18) && located(160));
}
#[test]
fn a_chamfered_bores_depth_starts_at_the_face_it_is_drilled_from() {
    // Paul, "From the face": the depth counts from the mouth plane carrying the chamfer's outer
    // edge, and publishes those faces as its start. Then the floor needs no location of its own.
    let read = |f: &str| {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/specify")
            .join(f);
        let part = crate::read_step_file(&path).unwrap();
        Input::from_recognition(&part, vec![], Policy::default()).unwrap()
    };
    let coplanar = |i: &Input, face: usize| {
        i.planes
            .iter()
            .find(|p| p.support.faces.contains(&face))
            .unwrap()
            .support
            .faces
            .clone()
    };
    // CTC-05: the 254 mm bore under a 9.525 mm chamfer on face 8; floor face 38.
    let i = read("nist_ctc_05_asme1_ap242.stp.gz");
    let hole = i.holes.iter().find(|h| h.diameter == 254.).unwrap();
    assert_eq!(hole.depth, Some(101.6));
    assert_eq!(hole.start, coplanar(&i, 8));
    let rs = plan(&i).0;
    let depth = rs
        .iter()
        .find(|r| r.id == format!("dim:{}/bore.depth", hole.support.feature))
        .unwrap();
    assert_eq!(depth.nominal, 101.6);
    assert!(!rs.iter().any(|r| matches!(&r.kind,
        Kind::Location { to, .. } if r.kind.axis() == Some(2) && to.faces == [38])));
    // The spindle: the 4.2 bore under a 0.8 mm chamfer on the top face (0), floor face 5.
    let i = read("spindle-sample.step.gz");
    let hole = i.holes.iter().find(|h| h.diameter == 4.2).unwrap();
    assert_eq!(hole.depth, Some(10.));
    assert_eq!(hole.start, coplanar(&i, 0));
    assert!(
        i.steps
            .shoulders
            .iter()
            .all(|p| p.support.feature != "plane:5")
    );
}
#[test]
fn a_mouth_chamfer_is_stated_by_its_size_and_angle() {
    // #464: the spindle's 4.2 bore opens through a 0.8 x 45 deg chamfer (cone face 1), below the
    // countersink ratio. It is stated as two size details on the hole, and nothing else moves.
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/specify/spindle-sample.step.gz");
    let part = crate::read_step_file(&path).unwrap();
    let i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
    let hole = i.holes.iter().find(|h| h.diameter == 4.2).unwrap();
    let chamfer: Vec<_> = hole
        .details
        .iter()
        .filter(|s| s.role.contains("mouth_chamfer"))
        .map(|s| (s.role.as_str(), s.nominal, s.kind, s.stage.clone()))
        .collect();
    assert_eq!(
        chamfer,
        [
            ("mouth_chamfer.size", 0.8, SizeKind::Length, vec![1]),
            ("mouth_chamfer.angle", 45., SizeKind::Angle, vec![1]),
        ]
    );
    let rs = plan(&i).0;
    let id = &hole.support.feature;
    for (role, nominal, kind) in [
        ("mouth_chamfer.size", 0.8, SizeKind::Length),
        ("mouth_chamfer.angle", 45., SizeKind::Angle),
    ] {
        let r = rs
            .iter()
            .find(|r| r.id == format!("dim:{id}/{role}"))
            .unwrap();
        assert_eq!(
            r.kind,
            Kind::Size {
                feature: id.clone(),
                role: role.into(),
                kind
            }
        );
        assert_eq!(r.nominal, nominal);
    }
    // Every other requirement is the plan without the chamfer details.
    let mut without = i.clone();
    for h in &mut without.holes {
        h.details.retain(|s| !s.role.contains("mouth_chamfer"));
    }
    let others: Vec<_> = rs
        .into_iter()
        .filter(|r| !r.id.contains("mouth_chamfer"))
        .collect();
    assert_eq!(others, plan(&without).0);
}
#[test]
fn curved_ends_are_measured_at_their_tangent_on_real_parts() {
    // Paul (option b): where a bound has no principal plane, measure from the curved end face.
    let Some(corpus) = std::env::var_os("QUIDDITY_CORPUS") else {
        return;
    };
    let corpus = std::path::PathBuf::from(corpus);
    let planned = |name: &str| {
        let part = crate::read_step_file(&corpus.join(name)).unwrap();
        let i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
        let rs = plan(&i).0;
        (i, rs)
    };
    let from_end = |rs: &[Required], to: &str, axis: usize| {
        rs.iter()
            .find_map(|r| match &r.kind {
                Kind::Location { from, to: t, .. }
                    if r.kind.axis() == Some(axis)
                        && t.feature == to
                        && from.feature.starts_with("end:") =>
                {
                    Some((from.clone(), r.nominal))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("{to} on axis {axis}"))
    };
    // CTC-02: the rounded x ends; holes at 375, 185, 230 and the overall 680 from x = -340.
    let (i, rs) = planned("nist/nist_ctc_02_asme1_rc.stp");
    for (hole, nominal) in [
        ("hole:1.2.3.4", 375.),
        ("hole:101.102.103.104", 185.),
        ("hole:113.114.115.116", 230.),
    ] {
        let (from, n) = from_end(&rs, hole, 0);
        assert!(!from.plane && !from.faces.is_empty());
        assert!((from.at[0] - i.bounds[0][0]).abs() < 1e-6 && (from.at[0] + 340.).abs() < 1e-3);
        assert!((n - nominal).abs() < 1e-6, "{hole} {n}");
    }
    assert!(
        rs.iter()
            .any(|r| matches!(&r.kind, Kind::Location { from, to, .. }
        if r.kind.axis() == Some(0) && from.feature.starts_with("end:") && to.feature.starts_with("end:"))
                && (r.nominal - 680.).abs() < 1e-6)
    );
    // cgb202: hole 1279 from the true x extreme, not from plane 1634 inside it.
    let (i, rs) = planned("cadgenbench_inputs/cgb202.step.gz");
    let (from, _) = from_end(&rs, "hole:1279", 0);
    assert_eq!(from.at[0], i.bounds[0][0]);
    assert!(!from.faces.contains(&1634));
    // threaded_connector_109: hole 155 is located on x and y, not dropped.
    // threaded_connector_109: hole 155 is not dropped silently on x and y: it lies on the axis of
    // the round outline, which locates it (conveyed so), and its curved end is that outline.
    let (i, _) = planned("cadgenbench/threaded_connector_109.step");
    let cs = plan(&i).1;
    for axis in [0, 1] {
        assert!(cs.iter().any(|c| c.id.starts_with("dim:end:")
            && c.id.ends_with(&format!("/to/hole:155/{axis}"))
            && c.why.starts_with("on the axis:")));
    }
    // So are the planes through that axis (65.47, the radius, from the tangent).
    for plane in [
        "plane:182.206.225.249.284.308/0",
        "plane:170.194.237.261.272.296/1",
    ] {
        assert!(
            cs.iter()
                .any(|c| c.id.ends_with(plane) && c.why.starts_with("on the axis:"))
        );
    }
}
#[test]
fn a_plain_blind_holes_floor_gets_no_shoulder_on_specifys_parts() {
    // Specify's whole-suite run (rc.2): a plain blind bore's flat floor must not acquire a
    // step-level shoulder when the bore enters at a located face: the pin's 8 mm bore (floor
    // face 5), and each pin of the assembly (one shoulder per pin body, not two).
    let shoulders = |f: &str| {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/specify")
            .join(f);
        let part = crate::read_step_file(&path).unwrap();
        let i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
        i.steps
            .shoulders
            .iter()
            .map(|p| (p.support.feature.clone(), p.body))
            .collect::<Vec<_>>()
    };
    assert_eq!(shoulders("pin.step.gz"), [("plane:2".to_string(), 0)]);
    // The floor is not dropped silently: its location is conveyed by the depth.
    let (_, _, cs) = specify_part("pin.step.gz");
    let c = cs
        .iter()
        .find(|c| c.id == "dim:plane:6/to/plane:5/2")
        .unwrap();
    assert_eq!(c.by, ["dim:hole:3.5/bore.depth"]);
    // Each pin of the assembly: its bottom (z 3.616) and shoulder (15.616) are located, but not
    // its bore floor, 8 below its top face (27.616).
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/specify/assembly.step.gz");
    let part = crate::read_step_file(&path).unwrap();
    let i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
    let floor = i.bounds[1][2] - 8.;
    for body in [1, 2] {
        let mut stations: Vec<_> = i
            .steps
            .shoulders
            .iter()
            .filter(|p| p.body == body && p.axis == 2)
            .map(|p| ((p.support.at[2] - i.bounds[0][2]) * 1000.).round() / 1000.)
            .collect();
        stations.sort_by(f64::total_cmp);
        assert_eq!(stations, [10., 22.], "body {body}");
        assert!(
            i.steps
                .shoulders
                .iter()
                .all(|p| p.axis != 2 || (p.support.at[2] - floor).abs() > 1e-3)
        );
    }
}
#[test]
fn stated_locations_are_one_chain_the_plan_connects_once() {
    // Specify's add mode on CTC-01: the file states 24->20.28 (150) and 24->8.44 (650) along x.
    // The plan located 24, 20.28 and 8.44 again from plane 4, closing the chain twice over. Both
    // stated spans measure from plane 24, so the one connection goes to it (800); the others
    // are conveyed through it (Specify's rule, Paul's choice).
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/ap242/nist/nist_ctc_01_asme1_ap242-e1.stp.gz");
    let part = crate::read_step_file(&path).unwrap();
    let mut i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
    let plane = |f: &str| {
        i.planes
            .iter()
            .find(|p| p.support.feature == f)
            .unwrap()
            .support
            .clone()
    };
    let stated: Vec<_> = ["plane:20.28", "plane:8.44"]
        .iter()
        .map(|to| {
            let mut r = super::rules::location(&plane("plane:24"), &plane(to), 0, None, &i);
            r.id = format!("stored:24-{to}");
            r.tolerance = Tolerance::Explicit("file".into());
            r
        })
        .collect();
    i.specified = stated.clone();
    let (rs, cs) = plan(&i);
    let x_from_4: Vec<_> = rs
        .iter()
        .filter(|r| {
            matches!(&r.kind, Kind::Location { from, to, .. }
            if r.kind.axis() == Some(0) && from.feature == "plane:4" && to.plane)
        })
        .map(|r| r.id.as_str())
        .collect();
    // Other x levels (2.2) are located from plane 4 too; of the chain, only 24 is.
    assert!(x_from_4.contains(&"dim:plane:4/to/plane:24/0"));
    assert!(
        !x_from_4
            .iter()
            .any(|id| id.ends_with("plane:20.28/0") || id.ends_with("plane:8.44/0"))
    );
    for id in [
        "dim:plane:4/to/plane:8.44/0",
        "dim:plane:4/to/plane:20.28/0",
    ] {
        let c = cs.iter().find(|c| c.id == id).unwrap();
        assert!(
            c.by.contains(&"dim:plane:4/to/plane:24/0".to_string()),
            "{c:?}"
        );
        assert!(c.by.iter().any(|b| b.starts_with("stored:")), "{c:?}");
    }
    assert!(stated.iter().all(|s| rs.contains(s)));
}
#[test]
fn counterbored_depths_count_from_the_face_and_a_stated_floor_depth_keeps_its_start() {
    // cgb202's 190 mm bore under a 200 mm, 35 deep counterbore: the bore depth counts from the
    // face (271), not from the counterbore floor (236) (Draftwright, 25 Nov; CTC-04's oblique
    // 12 mm bores likewise read 40, not 20). A file's own bore depth taken from that floor (236)
    // keeps its value and says it starts at the floor.
    let Some(corpus) = std::env::var_os("QUIDDITY_CORPUS") else {
        return;
    };
    let path = std::path::PathBuf::from(corpus).join("cadgenbench_inputs/cgb202.step.gz");
    let part = crate::read_step_file(&path).unwrap();
    let mut i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
    let rs = plan(&i).0;
    let id = "dim:hole:1878.1879/bore.depth";
    let bore = rs.iter().find(|r| r.id == id).unwrap().clone();
    let cbore = rs
        .iter()
        .find(|r| r.id == "dim:hole:1878.1879/counterbore.depth")
        .unwrap();
    assert_eq!((bore.nominal, cbore.nominal), (271., 35.));
    assert!(!bore.start.is_empty() && bore.start == cbore.start);
    let mut stated = bore.clone();
    stated.id = "stored:bore-depth".into();
    stated.nominal = 236.;
    stated.start = vec![];
    stated.tolerance = Tolerance::Explicit("file".into());
    i.specified = vec![stated];
    let (rs, cs) = plan(&i);
    assert!(!rs.iter().any(|r| r.id == id));
    let replaced = cs.iter().find(|c| c.id == id).unwrap();
    assert_eq!(replaced.by, ["stored:bore-depth"]);
    assert!(
        replaced.why.starts_with("a stated depth from plane:")
            && replaced
                .why
                .ends_with("replaces the generated depth from the face"),
        "{}",
        replaced.why
    );
    let kept = rs.iter().find(|r| r.id == "stored:bore-depth").unwrap();
    assert_eq!(kept.nominal, 236.);
    // It starts at the counterbore floor: a plane 35 inside the face, not the face.
    let station = |faces: &[usize]| {
        i.planes
            .iter()
            .find(|p| p.support.faces.contains(&faces[0]))
            .map(|p| p.support.at[p.axis])
            .unwrap()
    };
    assert!(!kept.start.is_empty());
    assert!(((station(&kept.start) - station(&bore.start)).abs() - 35.).abs() < 1e-3);
    // A stated depth that merely disagrees (270: no plane 1 inside the face) is kept, and the
    // disagreement is reported.
    i.specified[0].nominal = 270.;
    let (rs, cs) = plan(&i);
    let kept = rs.iter().find(|r| r.id == "stored:bore-depth").unwrap();
    assert_eq!(kept.nominal, 270.);
    let c = cs.iter().find(|c| c.id == id).unwrap();
    assert!(
        c.why
            .contains("(270) disagrees with the geometric depth from the face (271)"),
        "{}",
        c.why
    );
}

fn specify_part(name: &str) -> (Input, Vec<Required>, Vec<Conveyed>) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/specify")
        .join(name);
    let part = crate::read_step_file(&path).unwrap();
    let i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
    let (rs, cs) = plan(&i);
    (i, rs, cs)
}

#[test]
fn turned_step_diameters_are_stated_on_their_cylinders() {
    // Specify's general.rs:296-307: each turned step's diameter, on its cylinder faces (the pin's
    // 10 and 6), no longer deferred.
    let (i, rs, cs) = specify_part("pin.step.gz");
    let mut diameters: Vec<_> = rs
        .iter()
        .filter_map(|r| match &r.kind {
            Kind::Size {
                feature,
                role,
                kind: SizeKind::Diameter,
            } if feature.starts_with("turned_steps:") && role == "diameter" => {
                Some((feature.clone(), r.nominal))
            }
            _ => None,
        })
        .collect();
    diameters.sort_by(|a, b| a.1.total_cmp(&b.1));
    assert_eq!(
        diameters,
        [
            ("turned_steps:4".into(), 6.),
            ("turned_steps:0".into(), 10.)
        ]
    );
    let part = crate::read_step_file(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/specify/pin.step.gz"),
    )
    .unwrap();
    for s in &i.sizes {
        assert!(!s.support.faces.is_empty());
        assert!(s.support.faces.iter().all(|&f| matches!(
            part.faces[f].surface,
            crate::kernel::geom::Surface::Cylinder { .. }
        )));
    }
    assert!(
        !cs.iter()
            .any(|c| c.id.starts_with("deferred:turned_steps:"))
    );
}

#[test]
fn every_interior_plane_level_is_located_at_its_exact_station() {
    // Specify's general.rs levels: every plane level of the pocket, slot, channel, flat and
    // turned families, and planes no family claims, is located from its axis's origin at the
    // plane's own station; none is left deferred as a non-step plane or turned profile.
    for name in ["GRM-02_shaft.step.gz", "general_locations_plate.step.gz"] {
        let (i, rs, cs) = specify_part(name);
        for p in &i.planes {
            let at = p.support.at[p.axis];
            if (at - i.bounds[0][p.axis]).abs() < 1e-4 || (at - i.bounds[1][p.axis]).abs() < 1e-4 {
                continue;
            }
            let located = rs.iter().any(|r| {
                matches!(&r.kind, Kind::Location { to, .. }
                    if r.kind.axis() == Some(p.axis) && to.body == p.support.body && to.at[p.axis] == at)
            }) || cs.iter().any(|c| {
                c.id.ends_with(&format!("/to/{}/{}", p.support.feature, p.axis))
            });
            let hole_floor = i
                .holes
                .iter()
                .any(|h| p.support.faces.iter().any(|f| h.support.faces.contains(f)));
            assert!(
                located || hole_floor,
                "{name}: {} at {at}",
                p.support.feature
            );
        }
        assert!(
            !cs.iter()
                .any(|c| c.why.contains("non-step plane") || c.why.contains("turned profile")),
            "{name}"
        );
    }
}

#[test]
fn depth_spans_and_stated_locations_close_station_paths() {
    // Specify's station_path: a depth's span is an edge of the walk, so the counterbore floor
    // (plane 26.27) located from plane 4 is determined by the top (plane 2) and the counterbore
    // depth, and conveyed by them.
    let (mut i, rs, cs) = specify_part("general_locations_plate.step.gz");
    let floor = "dim:plane:4/to/plane:26.27/2";
    let depth = "dim:hole:13.25/counterbore.depth";
    assert!(!rs.iter().any(|r| r.id == floor) && rs.iter().any(|r| r.id == depth));
    let c = cs.iter().find(|c| c.id == floor).unwrap();
    assert_eq!(c.by, [depth, "dim:plane:4/to/plane:2/2"]);
    // Stated locations of the top and the floor, of any tolerance, join the depth's entry and
    // floor: the generated depth states nothing new.
    let plane = |f: &str| {
        i.planes
            .iter()
            .find(|p| p.support.feature == f)
            .unwrap()
            .support
            .clone()
    };
    i.specified = ["plane:2", "plane:26.27"]
        .iter()
        .map(|to| {
            let mut r = super::rules::location(&plane("plane:4"), &plane(to), 2, None, &i);
            r.id = format!("stored:{to}");
            r.tolerance = Tolerance::Explicit("file".into());
            r
        })
        .collect();
    let (rs, cs) = plan(&i);
    assert!(!rs.iter().any(|r| r.id == depth));
    let c = cs.iter().find(|c| c.id == depth).unwrap();
    assert_eq!(c.by, ["stored:plane:2", "stored:plane:26.27"]);
}

#[test]
fn inclined_holes_and_planes_are_located_along_their_normals() {
    // A location is along a direction: older JSON's integer axis still reads.
    let old = r#"{"location":{"from":{"feature":"a","faces":[1],"body":0,"at":[0,0,1],"plane":true},
        "to":{"feature":"b","faces":[2],"body":0,"at":[0,0,3],"plane":true},"axis":2}}"#;
    let kind: Kind = serde_json::from_str(old).unwrap();
    assert!(matches!(&kind, Kind::Location { direction, .. } if *direction == [0., 0., 1.]));
    assert_eq!(kind.axis(), Some(2));
    // CTC-03: the 45-degree holes 77-80 (Specify's locations.rs along/references/distance) are
    // located along y and along the inclined face's normal, from plane 45 (12.7 and 44.45).
    let Some(corpus) = std::env::var_os("QUIDDITY_CORPUS") else {
        return;
    };
    let path = std::path::PathBuf::from(corpus).join("nist/nist_ctc_03_asme1_rc.stp");
    let part = crate::read_step_file(&path).unwrap();
    let i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
    let (rs, _) = plan(&i);
    let of = |hole: &str| {
        let mut v: Vec<_> = rs
            .iter()
            .filter(|r| r.covers.iter().any(|c| c == hole))
            .filter_map(|r| match &r.kind {
                Kind::Location {
                    from, direction, ..
                } => Some((from.feature.clone(), *direction, r.nominal)),
                _ => None,
            })
            .collect();
        v.sort_by(|a, b| a.0.cmp(&b.0));
        v
    };
    for (hole, along) in [("hole:77", 12.7), ("hole:79", 44.45)] {
        let v = of(hole);
        assert_eq!(v.len(), 2, "{v:?}");
        assert_eq!((v[0].0.as_str(), v[0].1[1]), ("plane:45", 0.));
        assert!((v[0].1[0] * v[0].1[0] + v[0].1[2] * v[0].1[2] - 1.).abs() < 1e-9);
        assert!((v[0].2 - along).abs() < 1e-6, "{v:?}");
        assert_eq!(v[1].1, axis_direction(1));
        let hole = i.holes.iter().find(|h| h.support.feature == hole).unwrap();
        assert!(super::rules::principal(hole.direction).is_none());
        assert!(super::rules::station(hole.direction, v[0].1).abs() < 1e-6);
    }
    assert!(i.inclined.iter().any(|p| p.support.feature == "plane:45"));
    // The lines' own origin planes (45, 5) are reported, not silently unlocated.
    let (_, cs) = plan(&i);
    for origin in ["deferred:inclined origin:45", "deferred:inclined origin:5"] {
        let c = cs.iter().find(|c| c.id == origin).unwrap();
        assert!(
            c.by.is_empty()
                && c.why
                    .starts_with("deferred: an inclined plane's own position")
        );
    }
}

#[test]
fn a_location_contract_is_planned_before_a_general_neighbour_can_swallow_it() {
    // Specify's answered hole.position: hole 1 is positioned (Basic) from datums A and B; hole 2
    // shares its x station but is General. The contract's claims are planned before coincident
    // consolidation: hole 1's Basic x location survives beside hole 2's General one, and hole 1's
    // generated General locations are the contract's.
    let mut i = input();
    box_planes(&mut i);
    i.holes = vec![hole(1, 20., 30.), hole(2, 20., 45.)];
    i.datums = vec![
        Datum::new("A".into(), vec![1000]),
        Datum::new("B".into(), vec![1002]),
    ];
    let (rs, _) = plan(&i);
    let x = |rs: &[Required]| {
        rs.iter()
            .filter(|r| r.kind.axis() == Some(0) && r.covers.iter().all(|c| c.starts_with("hole:")))
            .map(|r| (r.id.clone(), r.tolerance.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(x(&rs).len(), 1, "{:?}", x(&rs));
    i.contracts = vec![Contract::new(
        vec!["hole:1".into()],
        Tolerance::Basic,
        vec!["A".into(), "B".into()],
    )];
    let (rs, cs) = plan(&i);
    assert_eq!(
        x(&rs),
        [
            (
                "contract:dim:plane:0:min/to/hole:1/0".into(),
                Tolerance::Basic
            ),
            ("dim:plane:0:min/to/hole:2/0".into(), Tolerance::General),
        ]
    );
    for axis in [0, 1] {
        let id = format!("dim:plane:{axis}:min/to/hole:1/{axis}");
        let c = cs.iter().find(|c| c.id == id).unwrap();
        assert_eq!(c.by, [format!("contract:{id}")]);
    }
    // A contract naming no datums governs only pitches and bolt circles: none here.
    i.contracts[0].datums.clear();
    assert!(!plan(&i).0.iter().any(|r| r.id.starts_with("contract:")));
}

#[test]
fn depths_publish_their_stage_and_anchored_ends() {
    // Specify's writer recomputed these (depth_cylinders, planar_depth_entry, resolve_depth_kind):
    // each depth's ends lie on real geometry and span its nominal within the published 0.01 mm.
    let check = |i: &Input| {
        let mut kinds = std::collections::BTreeSet::new();
        for h in &i.holes {
            let bore = h
                .depth
                .filter(|_| h.bottom != crate::features::holes::Bottom::Through)
                .map(|d| (d, &h.stage, &h.ends, &h.start));
            let steps = h
                .details
                .iter()
                .filter(|s| s.role.ends_with(".depth"))
                .map(|s| (s.nominal, &s.stage, &s.ends, &s.start));
            for (nominal, stage, ends, start) in bore.into_iter().chain(steps) {
                assert!(
                    !stage.is_empty() && ends.len() == 2,
                    "{}",
                    h.support.feature
                );
                assert!(((ends[1].station - ends[0].station).abs() - nominal).abs() < 0.0051);
                if !start.is_empty() {
                    assert!(
                        matches!(&ends[0].anchor, Anchor::Faces(f) if f.iter().all(|x| start.contains(x)))
                    );
                }
                kinds.insert(match &ends[1].anchor {
                    Anchor::Faces(_) => "faces",
                    Anchor::Edges(_) => "edges",
                    Anchor::AxisPoint { .. } => "axis point",
                });
            }
        }
        kinds
    };
    // The pin's 8 mm bore ends on its flat floor (face 5); the plate's counterbore on its floor.
    let (i, _, _) = specify_part("pin.step.gz");
    check(&i);
    assert!(matches!(&i.holes[0].ends[1].anchor, Anchor::Faces(f) if f == &[5]));
    let (i, _, _) = specify_part("general_locations_plate.step.gz");
    check(&i);
    let cbore = i
        .holes
        .iter()
        .flat_map(|h| &h.details)
        .find(|s| s.role == "counterbore.depth")
        .unwrap();
    assert!(matches!(&cbore.ends[1].anchor, Anchor::Faces(f) if f == &[26]));
    // CTC-04's drilled bores end on their drill-point rims.
    let Some(corpus) = std::env::var_os("QUIDDITY_CORPUS") else {
        return;
    };
    let path = std::path::PathBuf::from(&corpus).join("nist/nist_ctc_04_asme1_rd.stp");
    let part = crate::read_step_file(&path).unwrap();
    let i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
    assert!(check(&i).contains("edges"));
    // An inch part's counterbores (20.6375 published as 20.64) still find their stage.
    let path = std::path::PathBuf::from(&corpus).join("nist/nist_ftc_06_asme1_rd.stp");
    let part = crate::read_step_file(&path).unwrap();
    let i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
    check(&i);
}

#[test]
fn a_positioned_holes_shared_offset_keeps_its_unpositioned_part() {
    // Specify's retain_unpositioned_targets: hole 1 is positioned by a position tolerance; hole 2
    // shares its x station, so one General x location covers both. It keeps hole 2's part: its
    // target moves to hole 2 and its covers drop hole 1. Hole 1's own y location, which no
    // unpositioned member shares, is kept as it is.
    let mut i = input();
    box_planes(&mut i);
    i.holes = vec![hole(1, 20., 30.), hole(2, 20., 45.)];
    i.positioned = vec!["hole:1".into()];
    let (rs, _) = plan(&i);
    let row = |id: &str| rs.iter().find(|r| r.id == id).unwrap();
    let x = row("dim:plane:0:min/to/hole:1/0");
    assert!(matches!(&x.kind, Kind::Location { to, .. } if to.feature == "hole:2"));
    assert_eq!(x.covers, ["hole:2"]);
    assert_eq!(row("dim:plane:1:min/to/hole:1/1").covers, ["hole:1"]);
}

#[test]
fn holes_on_a_round_outlines_axis_need_no_location_across_it() {
    // The pin's coaxial 4.2 bore and the spindle's cross hole 7 lie on their OD's axis: a location
    // from the OD's tangent (just the radius) is conveyed. The spindle's hole 7 keeps its axial one.
    let on_axis = |cs: &[Conveyed], id: &str| {
        let c = cs.iter().find(|c| c.id == id).unwrap();
        assert!(
            c.by.is_empty() && c.why.starts_with("on the axis:"),
            "{c:?}"
        );
    };
    let (i, rs, cs) = specify_part("pin.step.gz");
    for axis in [0, 1] {
        on_axis(
            &cs,
            &format!("dim:end:0:axis:{axis}:min/to/hole:3.5/{axis}"),
        );
    }
    assert!(
        !rs.iter()
            .any(|r| r.kind.axis().is_some() && r.covers.iter().any(|c| c == "hole:3.5"))
    );
    // The end support says where the bound touches the cylinder (face 0, radius 5).
    let end = i
        .ends
        .iter()
        .find(|e| e.support.feature == "end:0:axis:0:min")
        .unwrap();
    let t = end.support.tangent.as_ref().unwrap();
    assert_eq!((t.face, t.radius), (0, 5.));
    assert!((t.point[0] - i.bounds[0][0]).abs() < 1e-6);
    let (_, rs, cs) = specify_part("spindle-sample.step.gz");
    on_axis(&cs, "dim:end:9:axis:1:min/to/hole:7/1");
    assert!(rs.iter().any(|r| r.id == "dim:plane:10/to/hole:7/2"));
    // GRM-02's 8 mm bar: its transverse extent is its diameter, not a face-to-itself location;
    // its cross hole 14 is on the axis.
    let (_, rs, cs) = specify_part("GRM-02_shaft.step.gz");
    let extent = cs
        .iter()
        .find(|c| c.id == "dim:end:0.1:axis:1:min/to/end:0.1:axis:1:max/1")
        .unwrap();
    assert_eq!(extent.by, ["dim:envelope:0.1/diameter"]);
    assert!(
        rs.iter()
            .any(|r| r.id == "dim:envelope:0.1/diameter" && r.nominal == 8.)
    );
    on_axis(&cs, "dim:end:0.1:axis:1:min/to/hole:14/1");
}

#[test]
fn ramp_shoulder_stations_have_their_own_physical_faces() {
    // CTC-04's inclined face 393 bounds two x shoulders (60.016 and 130.016): each station gets
    // the faces that end there (398, 399), at their exact bound, so the two no longer share one
    // face set (Specify's length:planes:234-393 id clash). Where a plane of the body lies at the
    // exact station (mfcad 10224's plane 15) it is the shoulder's face, stated once.
    let Some(corpus) = std::env::var_os("QUIDDITY_CORPUS") else {
        return;
    };
    let read = |name: &str| {
        let part = crate::read_step_file(&std::path::PathBuf::from(&corpus).join(name)).unwrap();
        Input::from_recognition(&part, vec![], Policy::default()).unwrap()
    };
    let i = read("nist/nist_ctc_04_asme1_rd.stp");
    let ramp: Vec<_> = i
        .steps
        .shoulders
        .iter()
        .filter(|p| p.axis == 0 && p.support.faces.contains(&393))
        .map(|p| (p.support.faces.clone(), p.support.at[0]))
        .collect();
    assert_eq!(ramp.len(), 2, "{ramp:?}");
    assert_ne!(ramp[0].0, ramp[1].0);
    assert!(
        ramp.iter().any(|(f, _)| f.contains(&398)) && ramp.iter().any(|(f, _)| f.contains(&399))
    );
    let i = read("mfcadpp/10224.step");
    let s = i
        .steps
        .shoulders
        .iter()
        .find(|p| p.axis == 0 && p.support.faces.contains(&3))
        .unwrap();
    assert!(s.support.plane && s.support.faces.contains(&15));
    let plane15 = i.planes.iter().find(|p| p.support.faces == [15]).unwrap();
    assert_eq!(s.support.at[0], plane15.support.at[0]);
    let rs = plan(&i).0;
    assert!(!rs.iter().any(|r| r.id == "dim:plane:0/to/plane:15/0"));
    assert!(
        rs.iter()
            .any(|r| r.id.starts_with("dim:plane:0/to/shoulder:3:")
                && r.covers.contains(&"plane:15".to_string()))
    );
}

#[test]
fn a_shoulder_has_its_wall_s_faces_at_every_size() {
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/divided_risers");
    let x_shoulders = |part: &crate::Part| -> Vec<Vec<usize>> {
        let i = Input::from_recognition(part, vec![], Policy::default()).unwrap();
        i.steps
            .shoulders
            .into_iter()
            .filter(|p| p.axis == 0)
            .map(|p| p.support.faces)
            .collect()
    };
    let two_steps = crate::read_step_file(&dir.join("two_steps.step.gz")).unwrap();
    assert_eq!(x_shoulders(&two_steps), vec![vec![9], vec![7]]);

    let mut text = String::new();
    std::io::Read::read_to_string(
        &mut flate2::read::GzDecoder::new(
            std::fs::File::open(dir.join("wall_across.step.gz")).unwrap(),
        ),
        &mut text,
    )
    .unwrap();
    for h in 40..=100 {
        let scaled = text.replace(",60.));", &format!(",{h}.));"));
        let part = crate::read_step(scaled.as_bytes()).unwrap();
        assert_eq!(x_shoulders(&part), vec![vec![7, 8]], "h = {h}");
    }
}

#[test]
fn steps_cut_from_below_are_steps_at_every_size() {
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/steps_from_below");
    let planned = |name: &str| {
        let part = crate::read_step_file(&dir.join(name)).unwrap();
        let i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
        plan(&i).0
    };
    fn z_ids(rs: &[Required]) -> Vec<&str> {
        rs.iter()
            .filter(|r| r.id.ends_with("/2"))
            .map(|r| r.id.as_str())
            .collect()
    }

    let stairs = planned("stairs.step.gz");
    let repeat = stairs
        .iter()
        .find(|r| r.id == "dim:plane:4/to/step:6/2")
        .unwrap_or_else(|| panic!("{stairs:?}"));
    assert!((repeat.nominal - 10.).abs() < 1e-6, "{repeat:?}");
    assert_eq!(repeat.count, 4, "{repeat:?}");
    let stairs_z = z_ids(&stairs);
    for target in ["plane:6", "step:8", "step:10"] {
        let suffix = format!("/to/{target}/2");
        assert!(
            !stairs_z.iter().any(|id| id.ends_with(&suffix)),
            "{stairs_z:?}"
        );
    }

    for (a, b, id, nominal) in [
        (
            "two_steps_90.step.gz",
            "two_steps_91.step.gz",
            "dim:plane:5/to/step:8/2",
            16.,
        ),
        (
            "bent_plate_66.step.gz",
            "bent_plate_67.step.gz",
            "dim:plane:4/to/step:6/2",
            16.,
        ),
    ] {
        let (ra, rb) = (planned(a), planned(b));
        assert_eq!(z_ids(&ra), z_ids(&rb), "{a} vs {b}");
        for (name, rs) in [(a, &ra), (b, &rb)] {
            let step = rs
                .iter()
                .find(|r| r.id == id)
                .unwrap_or_else(|| panic!("{name}: {rs:?}"));
            assert!((step.nominal - nominal).abs() < 1e-6, "{name}: {step:?}");
        }
    }
}
#[cfg(feature = "presentation")]
#[test]
fn located_reads_where_the_files_pmi_locates_holes() {
    // Specify's feature_table.rs Located: CTC-04's one location dimension on a hole locates it
    // along its measured direction (y, from the dimension's own geometry), and the hole on the
    // same line too; CTC-01's datum holes B and C are origins across their axes.
    let read = |name: &str| {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/ap242/nist")
            .join(name);
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(
            &mut flate2::read::GzDecoder::new(std::fs::File::open(&path).unwrap()),
            &mut bytes,
        )
        .unwrap();
        let defs = crate::kernel::step::read_part_definitions(&bytes).unwrap();
        let doc = crate::kernel::p21::Document::parse(bytes).unwrap();
        let pmi = crate::kernel::pmi::read(&doc, &defs)
            .unwrap()
            .parts
            .remove(0);
        let part = crate::read_step_file(&path).unwrap();
        let found = located(&part, &crate::correspondence::recognise(&part), &pmi);
        (pmi, found)
    };
    let (pmi, found) = read("nist_ctc_04_asme1_ap242.stp.gz");
    let y: Vec<_> = found
        .iter()
        .filter(|l| l.direction.is_some_and(|d| (d[1].abs() - 1.).abs() < 1e-9))
        .collect();
    assert_eq!(
        y.iter().map(|l| l.feature.as_str()).collect::<Vec<_>>(),
        ["hole:15.16", "hole:53.54"]
    );
    for l in &y {
        let [LocatedBy::Dimension(d)] = l.by[..] else {
            panic!("{l:?}")
        };
        assert!(matches!(
            pmi.dimensions[d].kind,
            pmi::DimensionKind::Location { .. }
        ));
    }
    let (_, found) = read("nist_ctc_01_asme1_ap242-e1.stp.gz");
    assert!(
        found
            .iter()
            .any(|l| l.direction.is_none() && matches!(l.by[..], [LocatedBy::Datum(_)]))
    );
}

#[test]
fn lengths_below_the_published_resolution_are_coincidences() {
    // Plans publish to 0.01 mm: a location under 0.005 reads 0.00 (cgb243's 0.00043 between two
    // inclined planes is conveyed as zero length), and a plane 3 µm inside a curved end's tangent
    // (cgb241's plane 21) is on the bound, its origin, not 0.0029 from it.
    let Some(corpus) = std::env::var_os("QUIDDITY_CORPUS") else {
        return;
    };
    let planned = |name: &str| {
        let part = crate::read_step_file(&std::path::PathBuf::from(&corpus).join(name)).unwrap();
        plan(&Input::from_recognition(&part, vec![], Policy::default()).unwrap())
    };
    let (rs, cs) = planned("cadgenbench_inputs/cgb243.step.gz");
    // The line is rooted at its end plane with the smaller face ids (231), whatever the pose.
    let id = "dim:plane:231/to/plane:236/normal";
    assert!(!rs.iter().any(|r| r.id == id));
    assert!(
        cs.iter()
            .any(|c| c.id == id && c.why.starts_with("zero length"))
    );
    let (rs, _) = planned("cadgenbench_inputs/cgb241.step");
    assert!(rs.iter().all(
        |r| matches!(&r.kind, Kind::Location { .. }) && r.nominal >= RESOLUTION
            || matches!(&r.kind, Kind::Size { .. })
    ));
    assert!(
        rs.iter()
            .any(|r| r.id.starts_with("dim:plane:21/to/") && r.kind.axis() == Some(0))
    );
}

#[test]
fn draft_faces_are_deferred_and_designed_inclines_located() {
    // Paul (finding 1, option a): a plane within Policy::draft_angle_max_deg (5) of a principal
    // direction is a draft face, deferred with its inclination, never located. FTC-07's 1 and 2
    // degree faces are all deferred; CTC-02's compound 10.4 degree faces stay located; with the
    // threshold at 0, FTC-07's draft faces are located again.
    let Some(corpus) = std::env::var_os("QUIDDITY_CORPUS") else {
        return;
    };
    let tilt = |d: &Point| {
        d.iter()
            .fold(0f64, |m, x| m.max(x.abs()))
            .min(1.)
            .acos()
            .to_degrees()
    };
    let planned = |name: &str, policy: Policy| {
        let part = crate::read_step_file(&std::path::PathBuf::from(&corpus).join(name)).unwrap();
        let i = Input::from_recognition(&part, vec![], policy).unwrap();
        let (rs, cs) = plan(&i);
        (i, rs, cs)
    };
    let inclined = |rs: &[Required]| -> Vec<f64> {
        rs.iter()
            .filter_map(|r| match &r.kind {
                Kind::Location { direction, .. } if r.kind.axis().is_none() => {
                    Some(tilt(direction))
                }
                _ => None,
            })
            .collect()
    };
    let (i, rs, cs) = planned("nist/nist_ftc_07_asme1_rd.stp", Policy::default());
    assert!(inclined(&rs).iter().all(|t| *t > 5.));
    // The Input keeps the draft faces with their inclinations; only `plan` defers them.
    assert!(i.inclined.iter().any(|p| tilt(&p.direction) < 5.));
    let drafts: Vec<_> = cs
        .iter()
        .filter(|c| c.id.starts_with("deferred:inclined plane:"))
        .collect();
    assert!(!drafts.is_empty());
    assert!(
        drafts
            .iter()
            .all(|c| c.why.contains("(a draft face) has no principal station"))
    );
    let (_, rs, _) = planned("nist/nist_ctc_02_asme1_rc.stp", Policy::default());
    assert!(inclined(&rs).iter().any(|t| (t - 10.4).abs() < 0.05));
    assert!(inclined(&rs).iter().all(|t| *t > 5.));
    let policy = Policy {
        draft_angle_max_deg: 0.,
        ..Default::default()
    };
    let (_, rs, _) = planned("nist/nist_ftc_07_asme1_rd.stp", policy);
    assert!(inclined(&rs).iter().any(|t| *t < 5.));
}

#[test]
fn hole_sizes_and_locations_are_carried_on_the_bore_not_its_floor() {
    // Specify's bore_supports (bug 4): CTC-05's hole 37.38 keeps its id, but its locations sit on
    // its bore (37), not its flat floor (38); string_post's blind 17.19 is carried on 17 alone,
    // so a group with hole 5 is {5, 17}.
    let (i, rs, _) = specify_part("nist_ctc_05_asme1_ap242.stp.gz");
    let h = i
        .holes
        .iter()
        .find(|h| h.support.feature == "hole:37.38")
        .unwrap();
    assert_eq!(
        (h.support.faces.as_slice(), h.carriers.as_slice()),
        (&[37, 38][..], &[37][..])
    );
    let r = rs
        .iter()
        .find(|r| r.id == "dim:plane:9/to/hole:37.38/0")
        .unwrap();
    assert!(matches!(&r.kind, Kind::Location { to, .. } if to.faces == [37]));
    let Some(corpus) = std::env::var_os("QUIDDITY_CORPUS") else {
        return;
    };
    let part =
        crate::read_step_file(&std::path::PathBuf::from(corpus).join("gramel/string_post.step"))
            .unwrap();
    let i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
    let h = i
        .holes
        .iter()
        .find(|h| h.support.feature == "hole:17.19")
        .unwrap();
    assert_eq!(h.carriers, [17]);
}

#[test]
fn a_depth_with_no_planar_start_starts_on_its_circular_rim() {
    // Specify's a_circular_entry_wins_over_a_conservative_cylinder_trim_bound: cgb217's 24.5
    // bore 105.106 opens on no plane; its depth starts on the bore's circular entry rim, not an
    // invented point on the axis.
    let Some(corpus) = std::env::var_os("QUIDDITY_CORPUS") else {
        return;
    };
    let path = std::path::PathBuf::from(corpus).join("cadgenbench_inputs/cgb217.step.gz");
    let part = crate::read_step_file(&path).unwrap();
    let i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
    let h = i
        .holes
        .iter()
        .find(|h| h.support.feature == "hole:105.106")
        .unwrap();
    assert!(h.start.is_empty());
    assert_eq!(h.depth, Some(24.5));
    let Anchor::Edges(rims) = &h.ends[0].anchor else {
        panic!("{:?}", h.ends[0])
    };
    assert!(rims.iter().all(|&e| matches!(
        part.edges[e].curve,
        crate::kernel::geom::Curve::Circle { .. }
    )));
    assert!(((h.ends[1].station - h.ends[0].station).abs() - 24.5).abs() < 0.0051);
}

#[test]
fn an_interior_origin_is_joined_to_the_envelope() {
    // GRM-05 with Specify's default datums (A the cylinder, B the shoulder plane 2): the overall
    // 32 joined planes 3 and 8 to each other but neither to datum B, so B's place along the bolt
    // was undetermined. One location from B to the nearer end (plane 3, 14) joins them; the other
    // end is not located again (no closed chain).
    let Some(corpus) = std::env::var_os("QUIDDITY_CORPUS") else {
        return;
    };
    let path = std::path::PathBuf::from(corpus).join("gramel/GRM-05_depth_lock_bolt.step");
    let part = crate::read_step_file(&path).unwrap();
    let mut i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
    i.datums = vec![
        Datum::new("A".into(), vec![0]),
        Datum::new("B".into(), vec![2]),
    ];
    let rs = plan(&i).0;
    let along: Vec<_> = rs
        .iter()
        .filter(|r| r.kind.axis() == Some(2))
        .map(|r| (r.id.as_str(), (r.nominal * 1000.).round() / 1000.))
        .collect();
    assert!(
        along.contains(&("dim:plane:2/to/plane:3/2", 14.)),
        "{along:?}"
    );
    assert!(
        along.contains(&("dim:plane:3/to/plane:8/2", 32.)),
        "{along:?}"
    );
    assert!(
        !along
            .iter()
            .any(|(id, _)| *id == "dim:plane:2/to/plane:8/2")
    );
    // A stated depth is a link too: GRM-03 with its blind bore's floor (plane 13) as the datum.
    // The 3.8 bore depth from plane 11 already joins the origin to that end; no bridge repeats it.
    let path = std::path::PathBuf::from(std::env::var_os("QUIDDITY_CORPUS").unwrap())
        .join("gramel/GRM-03_thumbwheel_drive_screw.step");
    let part = crate::read_step_file(&path).unwrap();
    let mut i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
    i.datums = vec![Datum::new("A".into(), vec![13])];
    let rs = plan(&i).0;
    assert!(rs.iter().any(|r| r.id == "dim:hole:12.13/bore.depth"));
    assert!(
        !rs.iter().any(|r| r.id.starts_with("dim:plane:13/to/plane:")
            && r.kind.axis() == Some(0)
            && (r.nominal - 3.8).abs() < 1e-6),
        "{:?}",
        rs.iter().map(|r| (&r.id, r.nominal)).collect::<Vec<_>>()
    );
}

#[test]
fn equal_counterbores_at_both_mouths_are_both_stated() {
    // Specify #169: a 10 mm through bore with a 26 x 7 counterbore at each end. Recognition
    // reads one counterbore claiming both mouths; the plan states the near one (z 0 -> 7) and
    // the far one as far_steps.0 (z 40 -> 33), each with its own stage and ends.
    let part = crate::regression_tests::face_grooves::revolve(
        &[
            (20., 0.),
            (20., 40.),
            (13., 40.),
            (13., 33.),
            (5., 33.),
            (5., 7.),
            (13., 7.),
            (13., 0.),
        ],
        &[],
    );
    let i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
    let h = i
        .holes
        .iter()
        .find(|h| (h.diameter - 10.).abs() < 1e-6)
        .unwrap();
    let size = |role: &str| h.details.iter().find(|s| s.role == role).unwrap();
    assert_eq!(size("counterbore.diameter").nominal, 26.);
    assert_eq!(size("far_steps.0.diameter").nominal, 26.);
    let (near, far) = (size("counterbore.depth"), size("far_steps.0.depth"));
    assert_eq!((near.nominal, far.nominal), (7., 7.));
    assert!(!near.stage.is_empty() && !far.stage.is_empty() && near.stage != far.stage);
    // The two depths run from opposite faces to their own floors: stations 7 apart, and the
    // far one starts where the near one does not.
    for s in [near, far] {
        assert!(((s.ends[1].station - s.ends[0].station).abs() - 7.).abs() < 1e-6);
    }
    assert!((near.ends[0].station - far.ends[0].station).abs() > 39.);
    let rs = plan(&i).0;
    assert!(
        rs.iter()
            .any(|r| matches!(&r.kind, Kind::Size { role, .. } if role == "far_steps.0.depth"))
    );
}

#[test]
fn a_drafted_cylinder_end_has_its_tangent_point() {
    // #314: CTC-02's rounded x ends are cylinders tilted about 3 degrees to the bound plane. The
    // bound touches each at one point, on the face's extreme generator: published as its tangent
    // (on the face's cylinder, at the bound station). CTC-04's z-min end is two inclined planes
    // (393, 400) and two r30 cylinders whose axis is the bound's own (395, 402): the bound meets
    // those only at an edge (the planes' lower edges, the cylinders' end circles), so no cylinder
    // touches it tangentially and there is no tangent.
    let Some(corpus) = std::env::var_os("QUIDDITY_CORPUS") else {
        return;
    };
    let read = |name: &str| {
        let part = crate::read_step_file(&std::path::PathBuf::from(&corpus).join(name)).unwrap();
        Input::from_recognition(&part, vec![], Policy::default()).unwrap()
    };
    let i = read("nist/nist_ctc_02_asme1_rc.stp");
    for (feature, end) in [
        ("end:210.211.212.217.218.219:axis:0:min", 0),
        ("end:354.355.356.361.362.363:axis:0:max", 1),
    ] {
        let e = i
            .ends
            .iter()
            .find(|e| e.support.feature == feature)
            .unwrap();
        let t = e.support.tangent.as_ref().unwrap();
        assert!(e.support.faces.contains(&t.face));
        assert!((t.point[0] - i.bounds[end][0]).abs() < 1e-4);
        // On the cylinder: its distance from the axis line is the radius.
        let d = crate::kernel::geom::sub(t.point, t.axis_point);
        let along = super::rules::station(d, t.axis);
        let off = (super::rules::station(d, d) - along * along).sqrt();
        assert!((off - t.radius).abs() < 1e-6, "{off} vs {}", t.radius);
        assert!(
            t.axis[0].abs() > 1e-3,
            "a drafted cylinder, not one square to the bound"
        );
    }
    let i = read("nist/nist_ctc_04_asme1_rd.stp");
    let e = i
        .ends
        .iter()
        .find(|e| e.support.feature == "end:393.395.400.402:axis:2:min")
        .unwrap();
    assert!(e.support.tangent.is_none());
}
#[test]
fn inclined_line_origins_are_invariant_under_rigid_motion() {
    // Specify's schema6 poses of golden_oriented_slots: the mixed pose (a proper rotation plus a
    // translation) flips the sign-normalised direction of the slots' inclined lines.
    use crate::kernel::step::{IDENTITY, Placement, read_step_file_placed};
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/golden_oriented_slots.step");
    let (s, c) = std::f64::consts::FRAC_PI_6.sin_cos();
    let (b, a) = 37_f64.to_radians().sin_cos();
    let poses: [(&str, Placement); 4] = [
        ("base", IDENTITY),
        (
            "z30",
            [[c, -s, 0., 37.], [s, c, 0., -19.], [0., 0., 1., 11.]],
        ),
        (
            "generic",
            [
                [0.8 * c, -s, 0.6 * c, 37.],
                [0.8 * s, c, 0.6 * s, -19.],
                [-0.6, 0., 0.8, 11.],
            ],
        ),
        (
            "mixed",
            [
                [-c, -s, 0., 37.],
                [a * s, -a * c, -b, -19.],
                [b * s, -b * c, a, 11.],
            ],
        ),
    ];
    let mut reference: Option<Vec<(String, f64)>> = None;
    for (name, placement) in poses {
        let part = read_step_file_placed(&path, &placement).unwrap();
        let i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
        let normal: Vec<(String, f64)> = plan(&i)
            .0
            .into_iter()
            .filter(|r| r.id.ends_with("/normal"))
            .map(|r| (r.id, r.nominal))
            .collect();
        assert!(!normal.is_empty(), "{name}: no inclined locations");
        match &reference {
            None => reference = Some(normal),
            Some(base) => {
                let ids = |v: &[(String, f64)]| v.iter().map(|r| r.0.clone()).collect::<Vec<_>>();
                assert_eq!(ids(&normal), ids(base), "{name}: inclined location ids");
                for ((id, x), (_, y)) in normal.iter().zip(base) {
                    assert!((x - y).abs() < 1e-6, "{name}: {id} is {x}, base {y}");
                }
            }
        }
    }
}

#[test]
fn one_input_plans_under_either_draft_limit() {
    // Specify picks the draft limit from the part's process after the analysis: the Input keeps
    // every inclined plane with its inclination and `plan` applies the limit. FTC-07's 1 degree
    // face 201 (an inclined plane) and 2 degree face 213 (a step level's) are draft faces at 5
    // and located along their normals at 0, from the same Input.
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/nist_ftc_07_asme1_ap242-e2.stp.gz");
    let part = crate::read_step_file(&path).unwrap();
    let mut i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
    let deferred = |cs: &[Conveyed], face: &str| {
        cs.iter().any(|c| {
            c.id.strip_prefix("deferred:inclined plane:")
                .is_some_and(|faces| faces.split('.').any(|f| f == face))
        })
    };
    let located = |rs: &[Required], id: &str| {
        rs.iter().any(|r| {
            r.id == id
                && matches!(&r.kind, Kind::Location { direction, .. }
                    if r.kind.axis().is_none() && super::rules::principal(*direction).is_none())
        })
    };
    let ids = [
        "dim:plane:5.294/to/plane:201/normal",
        "dim:plane:141/to/plane:213/normal",
    ];
    let (rs, cs) = plan(&i);
    assert!(deferred(&cs, "201") && deferred(&cs, "213"));
    assert!(ids.iter().all(|id| !located(&rs, id)));
    i.policy.draft_angle_max_deg = 0.;
    let (rs, cs) = plan(&i);
    assert!(!deferred(&cs, "201") && !deferred(&cs, "213"));
    assert!(ids.iter().all(|id| located(&rs, id)));
}
#[test]
fn coincident_reports_covered_features_at_the_target_station() {
    // Two unequal holes on one x station: one x location covers both (Specify's
    // `coincident:<id>` group); the y locations' targets stand alone.
    let mut i = input();
    box_planes(&mut i);
    let mut wide = hole(2, 15., 45.);
    wide.diameter = 9.;
    i.holes = vec![hole(1, 15., 15.), wide];
    let rs = plan(&i).0;
    let groups = coincident(&i, &rs);
    let x = rs
        .iter()
        .find(|r| r.kind.axis() == Some(0) && r.covers.len() == 2)
        .expect("one x location covers both holes");
    assert_eq!(groups.len(), 1, "{groups:?}");
    assert_eq!(groups[&x.id], ["hole:1", "hole:2"]);
}
#[test]
fn stated_location_direction_never_snaps_to_the_larger_offset() {
    let mut i = input();
    box_planes(&mut i);
    i.holes = vec![hole(1, 15., 15.), hole(2, 45., 15.), hole(3, 40., 50.)];
    let s = |n: usize| i.holes[n].support.clone();
    let plane = |f: &str| {
        i.planes
            .iter()
            .find(|p| p.support.feature == f)
            .unwrap()
            .support
            .clone()
    };
    // To a plane: its normal, though the offset is larger along x.
    assert_eq!(
        i.location_direction(&s(1), &plane("plane:1:min")),
        Some([0., 1., 0.])
    );
    // Two holes on one row: along the row, whatever their axial stations.
    let mut deeper = s(1);
    deeper.at[2] = 3.;
    assert_eq!(i.location_direction(&s(0), &deeper), Some([1., 0., 0.]));
    // Diagonal holes: along their offset, square to their axes; never the larger offset's
    // principal axis (#574).
    let d = i.location_direction(&s(0), &s(2)).unwrap();
    let len = (25f64 * 25. + 35. * 35.).sqrt();
    assert!(
        (d[0] - 25. / len).abs() < 1e-12 && (d[1] - 35. / len).abs() < 1e-12 && d[2] == 0.,
        "{d:?}"
    );
}

#[test]
fn stated_location_between_diagonal_holes_runs_along_their_offset() {
    // Specify's #421 pair: parallel z axes through (25, -15) and (-30, 10), 60.415 apart.
    let mut i = input();
    box_planes(&mut i);
    i.holes = vec![hole(1, 25., -15.), hole(2, -30., 10.)];
    let (a, b) = (i.holes[0].support.clone(), i.holes[1].support.clone());
    let len = (55f64 * 55. + 25. * 25.).sqrt();
    let d = i.location_direction(&a, &b).unwrap();
    assert!(
        (d[0] + 55. / len).abs() < 1e-12 && (d[1] - 25. / len).abs() < 1e-12 && d[2] == 0.,
        "{d:?}"
    );
    // From the other end: the same line, the other way.
    let back = i.location_direction(&b, &a).unwrap();
    assert!((0..3).all(|k| (back[k] + d[k]).abs() < 1e-12), "{back:?}");
    // A hole to a point with no axis (here a pattern-less support at a diagonal): still none.
    let mut point = b.clone();
    point.feature = "point:0".into();
    assert_eq!(i.location_direction(&a, &point), None);
}

#[test]
fn a_lip_inside_a_counterbore_is_a_further_step_of_the_hole() {
    // LM10UU: a ⌀10 through bore (face 14) with a ⌀16.4 × 1.4 counterbore at each end (18 near,
    // 10 far). On each counterbore floor stands a ⌀11.2 lip round the bore (cylinders 16 and 12),
    // its free end (15, 13) 0.7 below the end face. Recognition reads each lip as a boss; the
    // hole states its diameter and level, and every step's diameter names its own cylinder.
    let (i, rs, cs) = specify_part("bearing-lm10uu.step.gz");
    let hole = i
        .holes
        .iter()
        .find(|h| h.support.feature == "hole:10.14.18")
        .unwrap();
    assert_eq!(hole.diameter, 10.);
    let detail = |role: &str| hole.details.iter().find(|s| s.role == role).unwrap();
    for (step, diameter, depth, cylinder, floor) in [
        ("counterbore", 16.4, 1.4, 18, 17),
        ("far_steps.0", 16.4, 1.4, 10, 11),
        ("lips.0", 11.2, 0.7, 16, 15),
        ("far_lips.0", 11.2, 0.7, 12, 13),
    ] {
        let id = |q: &str| format!("dim:{}/{step}.{q}", hole.support.feature);
        let nominal = |q: &str| rs.iter().find(|r| r.id == id(q)).map(|r| r.nominal);
        assert_eq!(nominal("diameter"), Some(diameter), "{step}");
        assert_eq!(nominal("depth"), Some(depth), "{step}");
        assert_eq!(
            detail(&format!("{step}.diameter")).stage,
            [cylinder],
            "{step}"
        );
        let d = detail(&format!("{step}.depth"));
        assert_eq!(d.stage, [cylinder], "{step}");
        assert!(matches!(&d.ends[1].anchor, Anchor::Faces(faces) if faces == &[floor]));
        // The floor's location is conveyed by the depth that ends on it, and by nothing else.
        let floor_id = format!("plane:{floor}");
        let c = cs
            .iter()
            .find(|c| c.id.ends_with(&format!("/to/{floor_id}/1")))
            .unwrap_or_else(|| panic!("{floor_id} is conveyed"));
        assert_eq!(c.by, [id("depth")], "{floor_id}");
    }
    assert!(
        !i.deferred.iter().any(|d| d.family == "bosses"),
        "{:?}",
        i.deferred
    );
    // A step's depth ends on its real floor plane past a round between wall and floor: the
    // hub's ⌀73 counterbore wall stops 15 deep where its R3 floor round starts; floor 18 is 18.
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/interrupted_fillet_hub.step");
    let part = crate::read_step_file(&path).unwrap();
    let i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
    let depth = i
        .holes
        .iter()
        .find(|h| h.support.feature == "hole:16.22")
        .and_then(|h| h.details.iter().find(|s| s.role == "counterbore.depth"))
        .unwrap();
    assert_eq!(depth.nominal, 18.);
    assert!(matches!(&depth.ends[1].anchor, Anchor::Faces(faces) if faces == &[18]));
}

#[test]
fn a_modelled_internal_thread_is_carried_on_its_hole() {
    // cgb243: M13.6×1.5 and M61.6×1.5 internal threads are modelled in three bores (⌀12 through,
    // ⌀60 through, ⌀60 blind); the ⌀60 bore along x lies inside an external thread and carries
    // none. The blind hole's full thread ends 11.13 in from its mouth, short of its 14.96 drill.
    let Some(corpus) = std::env::var_os("QUIDDITY_CORPUS") else {
        return;
    };
    let path = std::path::PathBuf::from(corpus).join("cadgenbench_inputs/cgb243.step.gz");
    let i = Input::from_recognition(
        &crate::read_step_file(&path).unwrap(),
        vec![],
        Policy::default(),
    )
    .unwrap();
    let threaded: Vec<_> = i
        .holes
        .iter()
        .filter_map(|h| Some((h.diameter, h.depth, h.thread.as_ref()?)))
        .collect();
    assert_eq!(threaded.len(), 3);
    assert!(threaded.iter().all(|(d, _, t)| t.pitch == 1.5
        && t.minor_diameter == d.round()
        && t.hand == "right"
        && !t.faces.is_empty()));
    let blind: Vec<_> = threaded
        .iter()
        .filter(|(_, depth, _)| depth.is_some())
        .collect();
    assert_eq!(blind.len(), 1);
    let (_, depth, t) = blind[0];
    assert!(t.depth < depth.unwrap() && (t.depth - t.length).abs() < 1e-3);
}
#[test]
fn a_threaded_counterbored_blind_hole_keeps_its_own_drilling_depth() {
    // Draftwright's settled rule (25 Nov): threaded blind holes keep the bore's own length plus
    // the mouth chamfer; only unthreaded ones take the depth from the face. ⌀5 bores, each with
    // its drilling depth (`drill`, 5.5: bore 5 + chamfer 0.5, from face 7):
    // 1, modelled thread, under a ⌀10 × 3 counterbore (8.5 from face 9); 2, its unthreaded twin;
    // 3, under a countersink 1.5 deep (7 from face 9), threaded by the caller (PMI).
    let mut i = input();
    for (n, x, depth, recess) in [
        (1, 20., 8.5, ("counterbore", 3.)),
        (2, 50., 8.5, ("counterbore", 3.)),
        (3, 80., 7., ("countersink", 1.5)),
    ] {
        let mut h = hole(n, x, 30.);
        h.diameter = 5.;
        h.depth = Some(depth);
        h.bottom = crate::features::holes::Bottom::Flat;
        h.start = vec![9];
        h.details.push(Size::new(
            format!("{}.diameter", recess.0),
            10.,
            SizeKind::Diameter,
        ));
        h.details.push(Size::new(
            if recess.0 == "counterbore" {
                "counterbore.depth".into()
            } else {
                "countersink.angle".into()
            },
            if recess.0 == "counterbore" {
                recess.1
            } else {
                90.
            },
            if recess.0 == "counterbore" {
                SizeKind::Length
            } else {
                SizeKind::Angle
            },
        ));
        h.drill = Some(Drill {
            depth: 5.5,
            start: vec![7],
            ends: vec![],
        });
        i.holes.push(h);
    }
    i.holes[0].thread = Some(HoleThread {
        faces: vec![11, 12],
        major_diameter: 6.,
        minor_diameter: 5.,
        pitch: 1.,
        hand: "right".into(),
        starts: 1,
        length: 4.,
        depth: 7.,
    });
    i.threaded = vec!["hole:3".into()];
    let rs = plan(&i).0;
    let depth = |hole: &str| {
        rs.iter()
            .find(|r| {
                r.covers == [hole]
                    && matches!(&r.kind, Kind::Size { role, .. } if role == "bore.depth")
            })
            .map(|r| (r.nominal, r.start.clone()))
            .unwrap()
    };
    assert_eq!(depth("hole:1"), (5.5, vec![7]));
    assert_eq!(depth("hole:2"), (8.5, vec![9]));
    assert_eq!(depth("hole:3"), (5.5, vec![7]));
}
#[test]
fn a_station_a_stated_location_locates_is_not_located_again() {
    // D8 (never a second location in a direction). CTC-04's inclined line 246, 272, 359 (245,
    // 271, 358 in the NIST rd file Specify reads) is rooted at 246. The file states 272 from
    // 359; a consumer's direction of the same normal in the other sign is the same line, so the
    // one generated connection into that chain goes to its reference 359, and 246-272 is
    // conveyed through it, not planned beside the stored 359-272.
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/ap242/nist/nist_ctc_04_asme1_ap242.stp.gz");
    let part = crate::read_step_file(&path).unwrap();
    let mut i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
    let plane = |f: &str| {
        i.inclined
            .iter()
            .find(|p| p.support.feature == f)
            .unwrap()
            .clone()
    };
    let (from, to) = (plane("plane:359"), plane("plane:272"));
    let mut stored = super::rules::location_along(
        &from.support,
        &to.support,
        from.direction.map(|x| -x),
        None,
        &i,
    );
    stored.id = "stored:359-272".into();
    stored.tolerance = Tolerance::Explicit("file".into());
    i.specified = vec![stored];
    let (rs, cs) = plan(&i);
    let twice = "dim:plane:246/to/plane:272/normal";
    assert!(!rs.iter().any(|r| r.id == twice));
    let c = cs.iter().find(|c| c.id == twice).unwrap();
    assert_eq!(
        c.by,
        ["dim:plane:246/to/plane:359/normal", "stored:359-272"]
    );
    assert!(rs.iter().any(|r| r.id == "stored:359-272"));
    // Principal: stated 20 from 80 and 80 from 100 locate 20 and 80, so the chain's one
    // connection from the origin (0) goes to 100, which no stated location locates, though 20 is
    // nearer; 0-20 and 0-80 are conveyed through it and every plane stays located.
    let mut i = input();
    add_planes(&mut i, 0, &[0., 20., 80., 100.]);
    i.steps.shoulders = i.planes[1..3].to_vec();
    let at = |j: usize| i.planes[j].support.clone();
    i.specified = [(2, 1), (3, 2)]
        .iter()
        .map(|&(a, b)| {
            let mut r = super::rules::location(&at(a), &at(b), 0, None, &i);
            r.id = format!("stored:{a}-{b}");
            r.tolerance = Tolerance::Explicit("file".into());
            r
        })
        .collect();
    let (rs, cs) = plan(&i);
    let x: Vec<_> = rs
        .iter()
        .filter(|r| r.kind.axis() == Some(0))
        .map(|r| r.id.as_str())
        .collect();
    assert!(x.contains(&"dim:plane:0:0/to/plane:0:3/0"), "{x:?}");
    for j in [1, 2] {
        let id = format!("dim:plane:0:0/to/plane:0:{j}/0");
        assert!(!x.contains(&id.as_str()), "{x:?}");
        let c = cs
            .iter()
            .find(|c| c.id == id)
            .unwrap_or_else(|| panic!("{x:?} {cs:?}"));
        assert_eq!(c.by[0], "dim:plane:0:0/to/plane:0:3/0", "{c:?}");
    }
}
#[test]
fn no_station_is_located_twice_or_left_unlocated() {
    // D8 (never a second location in a direction), four cases from Specify.
    let Some(corpus) = std::env::var_os("QUIDDITY_CORPUS") else {
        return;
    };
    let read = |name: &str| {
        let part = crate::read_step_file(&std::path::PathBuf::from(&corpus).join(name)).unwrap();
        Input::from_recognition(&part, vec![], Policy::default()).unwrap()
    };
    let has = |rs: &[Required], id: &str| rs.iter().any(|r| r.id == id);
    let by = |cs: &[Conveyed], id: &str| cs.iter().find(|c| c.id == id).map(|c| c.by.clone());
    // 1. GRM-05 from datum B (plane 2, interior): the file's overall 3-8 replaces the generated
    // extent, and the origin still gets its one link to the nearer end (2-3).
    let mut i = read("gramel/GRM-05_depth_lock_bolt.step");
    i.datums = vec![
        Datum::new("A".into(), vec![0]),
        Datum::new("B".into(), vec![2]),
    ];
    i.policy.general_tolerance = true;
    let rs = plan(&i).0;
    let link = "dim:plane:2/to/plane:3/2";
    assert!(has(&rs, link));
    let mut stored = rs
        .iter()
        .find(|r| r.id == "dim:plane:3/to/plane:8/2")
        .unwrap()
        .clone();
    stored.id = "stored:3-8".into();
    stored.tolerance = Tolerance::Explicit("file".into());
    i.specified = vec![stored];
    let rs = plan(&i).0;
    assert!(has(&rs, link) && has(&rs, "stored:3-8"));
    // 2. CTC-02 y: 134-336 and the counterbore's depth 8 (336 to its floor's plane 663, a face
    // of the file's surface model on no body) already locate 663.
    let (rs, cs) = plan(&read("nist/nist_ctc_02_asme1_rc.stp"));
    let floor = "dim:plane:134/to/plane:663/1";
    assert!(!has(&rs, floor) && has(&rs, "dim:plane:134/to/plane:336/1"));
    assert_eq!(
        by(&cs, floor).unwrap(),
        [
            "dim:hole:123.125.337.338.340.342.344.345/counterbore.depth",
            "dim:plane:134/to/plane:336/1"
        ]
    );
    // 3. CTC-04 z: surface-model plane 517 is coplanar with step 423/429; the station is
    // located once, to the solid's step. With no datum, z runs from the flat maximum end (plane
    // 381), not the curved minimum end.
    let i = read("nist/nist_ctc_04_asme1_rd.stp");
    let (rs, cs) = plan(&i);
    let step = "dim:plane:381/to/step:423.429/2";
    let stray = "dim:plane:381/to/plane:517/2";
    assert!(has(&rs, step) && !has(&rs, stray));
    assert_eq!(by(&cs, stray).unwrap(), [step]);
    // 4. CTC-04 inclined: the counterbores' depth 20 states 68.73.82.87 to 393.400 along their
    // axis, the inclined normal, as a depth does on a principal axis.
    let normal = "dim:plane:68.73.82.87/to/plane:393.400/normal";
    assert!(!has(&rs, normal));
    assert_eq!(
        by(&cs, normal).unwrap(),
        [
            "dim:multiple[hole:69.70.71.72.171.172,hole:74.75.76.77.169.170,hole:83.84.85.86.146.147,hole:88.89.90.91.144.145]/counterbore.depth"
        ]
    );
}
#[test]
fn a_stated_link_from_a_curved_ends_location_locates_its_station_once() {
    // D8 (never a second location in a direction): the gramil spindle (Specify's
    // spindle_pmi_after.step, the same 17 faces) is located along y from its curved end's tangent
    // (end:0.1, #314). The file states 12 from 4 (4.75); end-4 (1.625) and that link already
    // locate 12, so end-12 (6.375) is conveyed through them, not planned beside them.
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/ap242/presentation-placement/spindle.step.gz");
    let part = crate::read_step_file(&path).unwrap();
    let mut i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
    let plane = |f: &str| {
        i.planes
            .iter()
            .find(|p| p.support.feature == f)
            .unwrap()
            .support
            .clone()
    };
    let mut stored = super::rules::location(&plane("plane:4"), &plane("plane:12"), 1, None, &i);
    stored.id = "stored:dim:plane:4/to/plane:12/1".into();
    stored.tolerance = Tolerance::Explicit("file".into());
    i.specified = vec![stored];
    let (rs, cs) = plan(&i);
    let (link, twice) = (
        "dim:end:0.1:axis:1:min/to/plane:4/1",
        "dim:end:0.1:axis:1:min/to/plane:12/1",
    );
    assert!(rs.iter().any(|r| r.id == link) && !rs.iter().any(|r| r.id == twice));
    let c = cs.iter().find(|c| c.id == twice).unwrap();
    assert_eq!(c.by, [link, "stored:dim:plane:4/to/plane:12/1"]);
}

#[test]
fn a_datum_given_by_a_plane_with_no_face_on_it_is_an_origin() {
    // specify-pmi#317: CTC-02's datum B is the centre plane x = 0 its targets B1-B4 set on the
    // drafted side faces 4, 19, 6, 13; no face lies on it. A is face 411 (z = -330), C face 18.
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/ap242/nist/nist_ctc_02_asme1_ap242-e2.stp.gz");
    let part = crate::read_step_file(&path).unwrap();
    let a = Datum::new("A".into(), vec![411]);
    let c = Datum::new("C".into(), vec![18]);
    let targets = vec![4, 19, 6, 13];
    // The normal's length and sense do not matter.
    let b = Datum::with_plane("B".into(), targets.clone(), [0.; 3], [-2., 0., 0.]);
    let datums = |b| vec![a.clone(), b, c.clone()];
    let with = Input::from_recognition(&part, datums(b), Policy::default()).unwrap();
    // B by its target faces alone: none is on a principal plane, so x has no datum origin.
    let mut without = with.clone();
    without.datums = datums(Datum::new("B".into(), targets));
    let (rs, _) = plan(&with);
    let x0 = with.frame.to_local([0.; 3])[0];
    for (hole, x) in [
        ("hole:106.442.611.612", 35.),
        ("hole:123.425.577.578", 185.),
    ] {
        let r = rs
            .iter()
            .find(|r| r.id == format!("dim:datum:B/to/{hole}/0"))
            .unwrap();
        let Kind::Location { from, to, .. } = &r.kind else {
            panic!("{r:?}")
        };
        assert_eq!(
            (
                from.feature.as_str(),
                &from.faces[..],
                from.plane,
                to.feature.as_str()
            ),
            ("datum:B", &[4, 6, 13, 19][..], true, hole)
        );
        assert!(
            (from.at[0] - x0).abs() < 1e-9 && (r.nominal - x).abs() < 1e-6,
            "{r:?}"
        );
        // On the targets' solid, as the hole is; a stated location from it measures along x.
        assert!(from.body.is_some() && from.body == to.body, "{r:?}");
        assert_eq!(with.location_direction(from, to), Some(axis_direction(0)));
    }
    // The plane's point need not be on the origin: x = 10 through [10, 5, 7], normal +x.
    let mut shifted = with.clone();
    if let Some(p) = &mut shifted.datums[1].plane {
        p.at = shifted.frame.to_local([10., 5., 7.]);
        p.normal = [1., 0., 0.];
    }
    let (moved, _) = plan(&shifted);
    for (hole, x) in [
        ("hole:106.442.611.612", 25.),
        ("hole:123.425.577.578", 195.),
    ] {
        let id = format!("dim:datum:B/to/{hole}/0");
        let r = moved.iter().find(|r| r.id == id).unwrap();
        assert!((r.nominal - x).abs() < 1e-6, "{r:?}");
    }
    // Face-given datum A still measures z from face 411's plane, and nothing off x changes.
    let (old, _) = plan(&without);
    assert!(!old.iter().any(|r| r.id.contains("datum:B")));
    let off_x = |rs: &[Required]| -> Vec<Required> {
        rs.iter()
            .filter(|r| r.kind.axis() != Some(0))
            .cloned()
            .collect()
    };
    assert_eq!(off_x(&rs), off_x(&old));
    let z = rs
        .iter()
        .find(|r| r.id == "dim:plane:91.411/to/hole:103.104.205.206.301.302.443.444/2")
        .unwrap();
    assert!((z.nominal - 190.).abs() < 1e-6, "{z:?}");
}

#[test]
fn a_datum_plane_parallel_to_an_inclined_line_is_its_origin() {
    // Older JSON (no `plane`) still reads.
    let old: Datum = serde_json::from_str(r#"{"label":"A","faces":[1]}"#).unwrap();
    assert_eq!(old, Datum::new("A".into(), vec![1]));
    let mut i = input();
    let d = [0.6, 0., 0.8];
    for (n, t) in [(1, 10.), (2, 30.)] {
        let mut s = support(&format!("plane:{n}"), d.map(|x| x * t), true);
        s.faces = vec![n];
        i.inclined.push(Inclined {
            support: s,
            direction: d,
            body: 0,
            inclination_deg: Some(36.87),
        });
    }
    let (_, cs) = plan(&i);
    assert!(cs.iter().any(|c| c.id == "deferred:inclined origin:1"));
    // Datum I is a plane through the origin with no face on it, normal opposite the line's.
    i.datums = vec![Datum::with_plane(
        "I".into(),
        vec![],
        [0.; 3],
        [-3., 0., -4.],
    )];
    let (rs, cs) = plan(&i);
    for (n, t) in [(1, 10.), (2, 30.)] {
        let r = rs
            .iter()
            .find(|r| r.id == format!("dim:datum:I/to/plane:{n}/normal"))
            .unwrap();
        assert!((r.nominal - t).abs() < 1e-9, "{r:?}");
    }
    assert!(
        !cs.iter()
            .any(|c| c.id.starts_with("deferred:inclined origin"))
    );
}

#[test]
fn without_a_datum_a_flat_maximum_end_is_the_origin_over_a_curved_minimum_cgb203() {
    // cgb203's minimum z end is curved (measured at its tangent, -105.709), its maximum end is
    // plane 148 (+28.3). With no datum the lengths run from the flat end: 134.009 overall and
    // the 90 mm length to plane 145.
    let Some(corpus) = std::env::var_os("QUIDDITY_CORPUS") else {
        return;
    };
    let path = std::path::PathBuf::from(corpus).join("cadgenbench_inputs/cgb203.step");
    let part = crate::read_step_file(&path).unwrap();
    let i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
    assert_eq!(rules::origin(&i, 2).faces, [148]);
    let mut z: Vec<(String, String, f64)> = plan(&i)
        .0
        .iter()
        .filter_map(|r| match &r.kind {
            Kind::Location {
                from,
                to,
                direction,
            } if direction[2].abs() > 0.99 => Some((
                from.feature.clone(),
                to.feature.clone(),
                (r.nominal * 1e3).round() / 1e3,
            )),
            _ => None,
        })
        .collect();
    z.sort_by(|a, b| a.2.total_cmp(&b.2));
    // The overall extent runs between the two ends; every other z length starts at plane 148.
    let end = "end:69.81.93.105.117.129.140:axis:2:min";
    assert_eq!(
        z,
        [
            ("plane:148".into(), "plane:145".into(), 90.),
            (end.into(), "plane:148".into(), 134.009),
        ]
    );
}

#[test]
fn an_inclined_planes_tilt_is_read_on_the_fingerprint_grid() {
    // The hexagon's flanks are 30° to the axis. `acos` gives 30.000000000012566 on native
    // macOS (aarch64) and 30.000000000012562 on wasm32, so the tilt is read on the 8-decimal
    // grid (#577).
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/golden_polygonal_stock.step");
    let part = crate::read_step_file(&path).unwrap();
    let i = Input::from_recognition(&part, vec![], Policy::default()).unwrap();
    let tilts: Vec<f64> = i
        .inclined
        .iter()
        .filter_map(|p| p.inclination_deg)
        .collect();
    assert_eq!(tilts, [30.; 4]);
}
