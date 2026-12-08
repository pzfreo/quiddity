use super::*;
use std::collections::{BTreeMap, BTreeSet};

pub(super) const NEAR: f64 = 1e-4;
fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < NEAR
}
pub(super) fn principal(d: Point) -> Option<usize> {
    let n = d.iter().map(|x| x * x).sum::<f64>().sqrt();
    if !n.is_finite() || n <= 0. {
        return None;
    }
    let axes: Vec<_> = (0..3).filter(|&k| (d[k] / n).abs() >= 1e-6).collect();
    (axes.len() == 1).then(|| axes[0])
}
fn across(k: usize) -> [usize; 2] {
    match k {
        0 => [1, 2],
        1 => [0, 2],
        _ => [0, 1],
    }
}
pub(super) fn group_id(members: &[String]) -> String {
    member_group_id("pattern", members)
}
fn member_group_id(family: &str, members: &[String]) -> String {
    let mut members = members.to_vec();
    members.sort();
    members.dedup();
    format!("{family}[{}]", members.join(","))
}
fn tolerance(input: &Input) -> Tolerance {
    if input.policy.general_tolerance {
        Tolerance::General
    } else {
        Tolerance::Untoleranced
    }
}
fn size_id(feature: &str, role: &str) -> String {
    format!("dim:{feature}/{role}")
}
pub(super) fn location(
    from: &Support,
    to: &Support,
    axis: usize,
    pattern: Option<PatternRole>,
    input: &Input,
) -> Required {
    location_along(from, to, axis_direction(axis), pattern, input)
}
/// A unit direction's station of `at`.
pub(super) fn station(at: Point, direction: Point) -> f64 {
    at[0] * direction[0] + at[1] * direction[1] + at[2] * direction[2]
}
/// A location's line: its direction's exact bits (directions are canonical per line).
type Line = [u64; 3];
fn line_of(direction: Point) -> Line {
    direction.map(f64::to_bits)
}
/// The axis label of a location id: the principal axis, else `normal` (the two planes' own
/// ids name the line).
fn axis_label(direction: Point) -> String {
    (0..3)
        .find(|&k| direction == axis_direction(k))
        .map_or_else(|| "normal".into(), |k| k.to_string())
}
/// From `from` to `to` along a unit `direction`.
pub(super) fn location_along(
    from: &Support,
    to: &Support,
    direction: Point,
    pattern: Option<PatternRole>,
    input: &Input,
) -> Required {
    Required {
        id: format!(
            "dim:{}/to/{}/{}",
            from.feature,
            to.feature,
            axis_label(direction)
        ),
        kind: Kind::Location {
            from: from.clone(),
            to: to.clone(),
            direction,
        },
        nominal: (station(to.at, direction) - station(from.at, direction)).abs(),
        count: 1,
        pattern,
        tolerance: tolerance(input),
        reference: None,
        covers: vec![to.feature.clone()],
        start: vec![],
    }
}
fn sizes(owner: &str, members: &[&Hole], input: &Input) -> Vec<Required> {
    let first = members[0];
    let mut quantities = vec![Size::new(
        "bore.diameter".into(),
        first.diameter,
        SizeKind::Diameter,
    )];
    // An unknown bottom leaves the bore's extent unestablished as a blind drilling depth.
    if let Some((depth, start, _)) = first
        .bore_depth(input.is_threaded(first))
        .filter(|_| first.bottom != crate::features::holes::Bottom::Unknown)
    {
        let mut size = Size::new("bore.depth".into(), depth, SizeKind::Length);
        size.start = start.to_vec();
        quantities.push(size);
    }
    quantities.extend(first.details.clone());
    quantities
        .into_iter()
        .map(|s| Required {
            id: size_id(owner, &s.role),
            kind: Kind::Size {
                feature: owner.into(),
                role: s.role,
                kind: s.kind,
            },
            nominal: s.nominal,
            count: drillings(members),
            pattern: None,
            tolerance: tolerance(input),
            reference: None,
            covers: members.iter().map(|m| m.support.feature.clone()).collect(),
            start: s.start,
        })
        .collect()
}
fn drillings(members: &[&Hole]) -> usize {
    type Drilling = (String, [i64; 3], Option<usize>);
    type Segment = (f64, f64, f64);
    let mut lines: BTreeMap<Drilling, Vec<Segment>> = BTreeMap::new();
    let mut count = 0;
    for h in members {
        if h.depth.is_some() || !h.details.is_empty() {
            count += 1;
            continue;
        }
        let Some(depth) = h.traversal.filter(|d| d.is_finite() && *d > 0.) else {
            count += 1;
            continue;
        };
        let norm = h.direction.iter().map(|x| x * x).sum::<f64>().sqrt();
        if norm <= 0. {
            count += 1;
            continue;
        }
        let d = h.direction.map(|x| x / norm);
        let at = h.support.at;
        let along = (0..3).map(|k| at[k] * d[k]).sum::<f64>();
        let line = [0, 1, 2].map(|k| ((at[k] - along * d[k]) * 1000.).round() as i64);
        lines
            // Only through holes reach here: no bore depth, threaded or not.
            .entry((spec(h, false), line, h.support.body))
            .or_default()
            .push((along, along + depth, h.diameter));
    }
    for mut segments in lines.into_values() {
        segments.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut reach = f64::NEG_INFINITY;
        for (lo, hi, diameter) in segments {
            if lo - reach >= diameter {
                count += 1;
            }
            reach = reach.max(hi);
        }
    }
    count
}
/// *threaded*: [`Input::is_threaded`], which sets the bore depth compared.
fn spec(h: &Hole, threaded: bool) -> String {
    // Same machining requirement; through traversal length is deliberately absent.
    let details: Vec<_> = h
        .details
        .iter()
        .map(|s| (&s.role, size_key(s.nominal), s.kind))
        .collect();
    let mut details = details;
    details.sort_by(|a, b| a.0.cmp(b.0));
    serde_json::to_string(&(
        size_key(h.diameter),
        h.bore_depth(threaded).map(|d| size_key(d.0)),
        &h.bottom,
        h.direction.map(size_key),
        details,
    ))
    .unwrap()
}
fn size_key(x: f64) -> i64 {
    (x * 1e6).round() as i64
}
fn key(x: f64) -> i64 {
    (x * 10000.).round() as i64
}
fn distinct(mut xs: Vec<f64>) -> Vec<f64> {
    xs.sort_by(f64::total_cmp);
    xs.dedup_by(|a, b| near(*a, *b));
    xs
}
fn even(xs: &[f64]) -> bool {
    xs.len() < 3 || xs.windows(2).all(|w| near(w[1] - w[0], xs[1] - xs[0]))
}
fn lattice(centres: &[Point], k: usize) -> Option<(Vec<f64>, Vec<f64>, Point)> {
    let [u, v] = across(k);
    let cols = distinct(centres.iter().map(|c| c[u]).collect());
    let rows = distinct(centres.iter().map(|c| c[v]).collect());
    if centres.is_empty()
        || cols.len() * rows.len() != centres.len()
        || !even(&cols)
        || !even(&rows)
    {
        return None;
    }
    let sites: BTreeSet<_> = centres.iter().map(|c| (key(c[u]), key(c[v]))).collect();
    if sites.len() != centres.len() {
        return None;
    }
    let mut c = centres[0];
    c[u] = (cols[0] + cols[cols.len() - 1]) / 2.;
    c[v] = (rows[0] + rows[rows.len() - 1]) / 2.;
    Some((cols, rows, c))
}
fn line(centres: &[Point], k: usize) -> Option<(usize, Vec<f64>)> {
    let [u, v] = across(k);
    for (along, across) in [(u, v), (v, u)] {
        let xs = distinct(centres.iter().map(|c| c[along]).collect());
        if xs.len() == centres.len()
            && xs.len() >= 2
            && even(&xs)
            && distinct(centres.iter().map(|c| c[across]).collect()).len() == 1
        {
            return Some((along, xs));
        }
    }
    None
}
fn established<'a>(
    p: &Pattern,
    holes: &BTreeMap<&str, &'a Hole>,
    input: &Input,
) -> Option<Vec<&'a Hole>> {
    let members: Vec<_> = p
        .members
        .iter()
        .map(|m| holes.get(m.as_str()).copied())
        .collect::<Option<_>>()?;
    if members.len() < 2
        || members.iter().any(|h| {
            spec(h, input.is_threaded(h)) != spec(members[0], input.is_threaded(members[0]))
        })
    {
        return None;
    }
    let k = principal(members[0].direction)?;
    let [u, v] = across(k);
    let sites: BTreeSet<_> = members
        .iter()
        .map(|h| (key(h.support.at[u]), key(h.support.at[v])))
        .collect();
    if sites.len() != members.len() {
        return None;
    }
    if let Arrangement::BoltCircle { centre, diameter } = p.arrangement {
        if !diameter.is_finite() || diameter <= 0. {
            return None;
        }
        if members.len() < 5 {
            let corroborated = holes
                .values()
                .filter(|h| !p.members.contains(&h.support.feature))
                .map(|h| (h.support.at, h.direction))
                .chain(input.round_axes.iter().copied())
                .any(|(at, d)| {
                    principal(d) == Some(k)
                        && ((at[u] - centre[u]).powi(2) + (at[v] - centre[v]).powi(2)).sqrt() <= 0.5
                });
            if !corroborated {
                return None;
            }
        }
    }
    Some(members)
}
/// The origin support of a datum given by its plane: `datum:<label>` at the plane's point, with
/// the datum's faces (sorted; they need not lie on the plane), `plane: true`, on the plane's body.
pub(super) fn plane_support(d: &Datum) -> Support {
    let mut faces = d.faces.clone();
    faces.sort_unstable();
    faces.dedup();
    let mut s = Support::new(
        d.plane_feature(),
        faces,
        d.plane.as_ref().map_or([0.; 3], |p| p.at),
        true,
    );
    s.body = d.plane.as_ref().and_then(|p| p.body);
    s
}
/// The direction a location from a datum's stated plane measures along, as `plan` measures
/// it: its principal axis, else the inclined line parallel to it.
pub(super) fn datum_direction(input: &Input, d: &Datum) -> Option<Point> {
    let plane = d.plane.as_ref()?;
    if let Some(k) = principal(plane.normal) {
        return Some(axis_direction(k));
    }
    input
        .inclined
        .iter()
        .map(|p| p.direction)
        .find(|&direction| on_line(d, direction))
}
/// Whether a datum's stated plane is parallel to an inclined line's unit `direction`.
fn on_line(d: &Datum, direction: Point) -> bool {
    let Some(plane) = &d.plane else {
        return false;
    };
    let n = station(plane.normal, plane.normal).sqrt();
    if !n.is_finite() || n <= 0. || principal(plane.normal).is_some() {
        return false;
    }
    let along = station(plane.normal, direction) / n;
    (0..3)
        .map(|k| plane.normal[k] / n - along * direction[k])
        .map(|x| x * x)
        .sum::<f64>()
        .sqrt()
        < 1e-6
}
pub(super) fn origin(input: &Input, axis: usize) -> Support {
    let mut datums = input.datums.clone();
    datums.sort_by(|a, b| a.label.cmp(&b.label).then(a.faces.cmp(&b.faces)));
    let datum = |label: Option<&str>| {
        datums
            .iter()
            .filter(|d| label.is_none_or(|s| s == d.label))
            .find_map(|d| {
                // A stated plane wins over the faces.
                if let Some(plane) = &d.plane {
                    return (principal(plane.normal) == Some(axis)).then(|| plane_support(d));
                }
                let mut matches = input.planes.iter().filter(|p| {
                    p.axis == axis
                        && d.faces.iter().all(|f| p.support.faces.contains(f))
                        && !d.faces.is_empty()
                });
                let p = matches.next()?;
                Some(p.support.clone())
            })
    };
    match &input.policy.origins[axis] {
        Origin::Automatic => {
            if let Some(s) = datum(None) {
                return s;
            }
        }
        Origin::Datum(label) => {
            if let Some(s) = datum(Some(label)) {
                return s;
            }
        }
        Origin::Minimum => return super::levels::envelope(input, axis, 0),
        Origin::Maximum => return super::levels::envelope(input, axis, 1),
    }
    // No datum fixes the axis: the minimum end when a plane lies on it, else the maximum end
    // when a plane lies there (a turned part's flat end, not its curved one), else the minimum
    // end as `envelope` gives it (a curved end at its tangent, or the placeholder).
    super::levels::bound_plane(input, axis, 0)
        .or_else(|| super::levels::bound_plane(input, axis, 1))
        .unwrap_or_else(|| super::levels::envelope(input, axis, 0))
}
/// Each inclined line's direction and origin: the plane on it a datum names (by label, then
/// faces), else the end plane (lowest or highest station, within 1e-6) with the smallest face
/// ids (then feature id). The line's direction is sign-normalised, so which end is lowest flips
/// under a rigid motion; face ids do not, so the origin stays on the same plane in every pose.
/// Lines in their first plane's order.
pub(super) fn inclined_origins(input: &Input) -> Vec<(Point, Support)> {
    let mut lines: Vec<Point> = Vec::new();
    for p in &input.inclined {
        if !lines.contains(&p.direction) {
            lines.push(p.direction);
        }
    }
    let mut datums = input.datums.clone();
    datums.sort_by(|a, b| a.label.cmp(&b.label).then(a.faces.cmp(&b.faces)));
    lines
        .into_iter()
        .map(|d| {
            let on: Vec<_> = input.inclined.iter().filter(|p| p.direction == d).collect();
            // A datum's stated plane parallel to the line wins over the line's own planes.
            if let Some(datum) = datums.iter().find(|datum| on_line(datum, d)) {
                return (d, plane_support(datum));
            }
            let datum = datums.iter().find_map(|datum| {
                on.iter().find(|p| {
                    datum.plane.is_none()
                        && !datum.faces.is_empty()
                        && datum.faces.iter().all(|f| p.support.faces.contains(f))
                })
            });
            let origin = datum.copied().or_else(|| {
                let at = |p: &Inclined| station(p.support.at, d);
                let lo = on.iter().map(|p| at(p)).fold(f64::INFINITY, f64::min);
                let hi = on.iter().map(|p| at(p)).fold(f64::NEG_INFINITY, f64::max);
                on.iter()
                    .copied()
                    .filter(|p| (at(p) - lo).abs() < 1e-6 || (at(p) - hi).abs() < 1e-6)
                    .min_by(|a, b| {
                        a.support
                            .faces
                            .cmp(&b.support.faces)
                            .then(a.support.feature.cmp(&b.support.feature))
                    })
            });
            (d, origin.expect("a line has a plane").support.clone())
        })
        .collect()
}
/// A hole's support as its sizes and locations carry it: its faces without a planar floor
/// (`Hole::carriers`); the feature id and station are its own.
fn carried(h: &Hole) -> Support {
    let mut s = h.support.clone();
    if !h.carriers.is_empty() {
        s.faces = h.carriers.clone();
    }
    s
}
/// An unpatterned hole on no principal axis (Specify's locations.rs `along`/`references`/
/// `distance`): from each principal origin and each inclined line's origin whose normal is
/// square to its axis, to the axis.
fn locate_inclined(hole: &Hole, input: &Input) -> Vec<Required> {
    let carrier = carried(hole);
    let norm = station(hole.direction, hole.direction).sqrt();
    let square = |d: Point| (station(d, hole.direction) / norm).abs() < 1e-6;
    let covers = std::slice::from_ref(&hole.support.feature);
    (0..3)
        .filter(|&k| square(axis_direction(k)))
        .map(|k| location(&origin(input, k), &carrier, k, None, input))
        .chain(
            inclined_origins(input)
                .into_iter()
                .filter(|(d, _)| square(*d))
                .map(|(d, from)| location_along(&from, &carrier, d, None, input)),
        )
        .map(|mut r| {
            r.covers = covers.to_vec();
            r
        })
        .collect()
}
fn locate(
    owner: &Support,
    k: usize,
    role: Option<PatternRole>,
    covers: &[String],
    input: &Input,
) -> Vec<Required> {
    across(k)
        .into_iter()
        .map(|axis| {
            let mut r = location(&origin(input, axis), owner, axis, role.clone(), input);
            r.covers = covers.to_vec();
            r
        })
        .collect()
}
fn pitch(
    owner: &Support,
    axis: usize,
    values: &[f64],
    members: &[&Hole],
    covers: &[String],
    input: &Input,
) -> Required {
    // A grid station may have several members. One actual member witnesses each
    // endpoint; the pattern's pitch applies to the remaining parallel rows too. The second
    // witness lies on the first's row (equal on the other cross axis), never diagonally.
    let station = |value, row: Option<&Support>| {
        carried(
            members
                .iter()
                .filter(|m| {
                    near(m.support.at[axis], value)
                        && row.is_none_or(|r| {
                            (0..3)
                                .filter(|&j| j != axis && Some(j) != principal(m.direction))
                                .all(|j| near(m.support.at[j], r.at[j]))
                        })
                })
                .min_by_key(|m| &m.support.feature)
                .expect("occupied pattern station"),
        )
    };
    let a = station(values[0], None);
    let b = station(values[1], Some(&a));
    let mut r = location(
        &a,
        &b,
        axis,
        Some(PatternRole::Pitch {
            intervals: values.len() - 1,
        }),
        input,
    );
    r.id = format!("dim:{}/pitch/{axis}", owner.feature);
    r.covers = covers.to_vec();
    r
}

/// A pattern's group support: every member's faces, at the first member until placed.
fn group_support(p: &Pattern, members: &[&Hole]) -> Support {
    let mut faces = members
        .iter()
        .flat_map(|m| carried(m).faces)
        .collect::<Vec<_>>();
    faces.sort();
    faces.dedup();
    Support {
        feature: p.id(),
        faces,
        body: members[0].support.body,
        at: members[0].support.at,
        plane: false,
        tangent: None,
    }
}
/// The group support every established grid or bolt circle is located by (its centre), whether
/// or not `plan` gives that pattern its own location (a larger pattern may take its members).
/// A line pattern is located by its first member, not a group support.
pub(super) fn pattern_origins(input: &Input) -> Vec<Support> {
    let holes: BTreeMap<_, _> = input
        .holes
        .iter()
        .map(|h| (h.support.feature.as_str(), h))
        .collect();
    let mut out: Vec<Support> = Vec::new();
    for p in &input.patterns {
        let Some(members) = established(p, &holes, input) else {
            continue;
        };
        let k = principal(members[0].direction).unwrap();
        let mut owner = group_support(p, &members);
        owner.at = match p.arrangement {
            Arrangement::Grid => {
                let centres: Vec<_> = members.iter().map(|m| m.support.at).collect();
                let Some((_, _, c)) = lattice(&centres, k) else {
                    continue;
                };
                c
            }
            Arrangement::BoltCircle { centre, .. } => centre,
            Arrangement::Line => continue,
        };
        if !out.iter().any(|s| s.feature == owner.feature) {
            out.push(owner);
        }
    }
    out.sort_by(|a, b| a.feature.cmp(&b.feature));
    out
}

/// Every generated claim before specified requirements and coincident consolidation. With
/// `holes_only`, hole and pattern grammar only (no feature sizes, levels or extents).
fn generate(input: &Input, holes_only: bool) -> (Vec<Required>, Vec<Conveyed>) {
    let mut out = Vec::new();
    let mut conveyed = Vec::new();
    let holes: BTreeMap<_, _> = input
        .holes
        .iter()
        .map(|h| (h.support.feature.as_str(), h))
        .collect();
    let mut patterns = input.patterns.clone();
    for p in &mut patterns {
        p.members.sort();
    }
    patterns.sort_by(|a, b| {
        b.members
            .len()
            .cmp(&a.members.len())
            .then(a.id().cmp(&b.id()))
    });
    let mut taken = BTreeSet::new();
    for p in &patterns {
        let Some(members) = established(p, &holes, input) else {
            continue;
        };
        if p.members.iter().any(|m| taken.contains(m)) {
            continue;
        }
        let k = principal(members[0].direction).unwrap();
        let centres: Vec<_> = members.iter().map(|m| m.support.at).collect();
        let mut owner = group_support(p, &members);
        let mut spacing = Vec::new();
        let role = match p.arrangement {
            Arrangement::Grid => {
                let Some((cols, rows, c)) = lattice(&centres, k) else {
                    continue;
                };
                owner.at = c;
                for (axis, values) in across(k).into_iter().zip([cols, rows]) {
                    if values.len() > 1 {
                        spacing.push(pitch(&owner, axis, &values, &members, &p.members, input));
                    }
                }
                PatternRole::Centre
            }
            Arrangement::Line => {
                let Some((axis, values)) = line(&centres, k) else {
                    continue;
                };
                owner.at = *centres.iter().find(|c| near(c[axis], values[0])).unwrap();
                spacing.push(pitch(&owner, axis, &values, &members, &p.members, input));
                PatternRole::FirstMember
            }
            Arrangement::BoltCircle { centre, diameter } => {
                owner.at = centre;
                spacing.push(Required {
                    id: size_id(&owner.feature, "bolt_circle.diameter"),
                    kind: Kind::Size {
                        feature: owner.feature.clone(),
                        role: "bolt_circle.diameter".into(),
                        kind: SizeKind::Diameter,
                    },
                    nominal: diameter,
                    count: 1,
                    pattern: Some(PatternRole::Centre),
                    tolerance: tolerance(input),
                    reference: None,
                    covers: p.members.clone(),
                    start: vec![],
                });
                PatternRole::Centre
            }
        };
        taken.extend(p.members.iter().cloned());
        let shared_sizes = sizes(&owner.feature, &members, input);
        let location_owner = if role == PatternRole::FirstMember {
            &carried(
                members
                    .iter()
                    .filter(|m| m.support.at == owner.at)
                    .min_by_key(|m| &m.support.feature)
                    .unwrap(),
            )
        } else {
            &owner
        };
        let shared_locations = locate(location_owner, k, Some(role), &p.members, input);
        for m in &members {
            for r in sizes(&m.support.feature, &[m], input) {
                let Kind::Size { role, .. } = &r.kind else {
                    unreachable!()
                };
                conveyed.push(Conveyed {
                    id: r.id,
                    by: vec![size_id(&owner.feature, role)],
                    why: "pattern size states each identical member".into(),
                });
            }
            for r in locate(
                &carried(m),
                k,
                None,
                std::slice::from_ref(&m.support.feature),
                input,
            ) {
                let Kind::Location { direction, .. } = r.kind else {
                    unreachable!()
                };
                // A member on its origin's station is reported as zero length (below), and a
                // zero-length shared location states nothing a member could be conveyed by.
                if r.nominal < RESOLUTION {
                    if !shared_locations.iter().any(|s| s.id == r.id) {
                        out.push(r);
                    }
                    continue;
                }
                let by: Vec<_> = shared_locations
                    .iter()
                    .chain(&spacing)
                    .filter(|s| s.nominal >= RESOLUTION || !matches!(s.kind, Kind::Location { .. }))
                    .filter(|s| {
                        matches!(&s.kind, Kind::Location { direction: d, .. } if *d == direction)
                            || matches!(p.arrangement, Arrangement::BoltCircle { .. })
                    })
                    .map(|r| r.id.clone())
                    .collect();
                if shared_locations.iter().any(|s| s.id == r.id) {
                    continue; // This member is the retained first-member location itself.
                } else if by.is_empty() {
                    out.push(r);
                } else {
                    conveyed.push(Conveyed {
                        id: r.id,
                        by,
                        why: "pattern origin and spacing locate the member".into(),
                    });
                }
            }
        }
        out.extend(shared_sizes);
        out.extend(shared_locations);
        out.extend(spacing);
    }
    // Unpatterned equal holes share their complete machining spec, not just one diameter.
    let mut groups: BTreeMap<String, Vec<&Hole>> = BTreeMap::new();
    for h in holes
        .values()
        .filter(|h| !taken.contains(&h.support.feature))
    {
        groups
            .entry(spec(h, input.is_threaded(h)))
            .or_default()
            .push(h);
    }
    for members in groups.values() {
        let owner = if members.len() == 1 {
            members[0].support.feature.clone()
        } else {
            member_group_id(
                "multiple",
                &members
                    .iter()
                    .map(|m| m.support.feature.clone())
                    .collect::<Vec<_>>(),
            )
        };
        let shared = sizes(&owner, members, input);
        for m in members {
            if members.len() > 1 {
                for r in sizes(&m.support.feature, &[m], input) {
                    let Kind::Size { role, .. } = &r.kind else {
                        unreachable!()
                    };
                    conveyed.push(Conveyed {
                        id: r.id,
                        by: vec![size_id(&owner, role)],
                        why: "identical machining specifications share a counted size".into(),
                    });
                }
            }
            if let Some(k) = principal(m.direction) {
                out.extend(locate(
                    &carried(m),
                    k,
                    None,
                    std::slice::from_ref(&m.support.feature),
                    input,
                ));
            } else {
                out.extend(locate_inclined(m, input));
            }
        }
        out.extend(shared);
    }
    // Recognised feature sizes (turned diameters, envelope sizes), each stated as recognised.
    out.extend(
        input
            .sizes
            .iter()
            .filter(|_| !holes_only)
            .map(|s| Required {
                id: size_id(&s.support.feature, &s.size.role),
                kind: Kind::Size {
                    feature: s.support.feature.clone(),
                    role: s.size.role.clone(),
                    kind: s.size.kind,
                },
                nominal: s.size.nominal,
                count: 1,
                pattern: None,
                tolerance: tolerance(input),
                reference: None,
                covers: vec![s.support.feature.clone()],
                start: vec![],
            }),
    );
    // Report rather than invent: the planner states no depth for an unknown bottom, unless a
    // specified depth (matched as it replaces a generated one) states it.
    conveyed.extend(
        input
            .holes
            .iter()
            .filter(|h| h.bottom == crate::features::holes::Bottom::Unknown)
            .filter(|h| {
                h.depth.is_some_and(|depth| {
                    let feature = &h.support.feature;
                    let mut g = Required::new(
                        size_id(feature, "bore.depth"),
                        Kind::Size {
                            feature: feature.clone(),
                            role: "bore.depth".into(),
                            kind: SizeKind::Length,
                        },
                        depth,
                        1,
                        tolerance(input),
                    );
                    g.covers = vec![feature.clone()];
                    !input
                        .specified
                        .iter()
                        .any(|s| is_depth(s) && specified_equivalent(s, &g))
                })
            })
            .map(|h| Conveyed {
                id: size_id(&h.support.feature, "bore.depth"),
                by: vec![],
                why: "bottom is unknown: the bore's extent is not an established blind drilling depth"
                    .into(),
            }),
    );
    if !holes_only {
        out.extend(super::levels::requirements(input, &mut conveyed));
    }
    // A location is stated between real faces only: a side with no face on its bound has no
    // physical origin, so its locations are reported instead of anchored to the bounding box.
    // A zero-length location (the target lies on its origin's station) is reported, not dropped.
    out.retain(|r| match &r.kind {
        Kind::Location { direction, .. } if r.nominal < RESOLUTION => {
            conveyed.push(Conveyed {
                id: r.id.clone(),
                by: vec![],
                why: format!(
                    "zero length: the target lies on its origin's station along axis {}",
                    axis_label(*direction)
                ),
            });
            false
        }
        Kind::Location {
            from,
            to,
            direction,
        } if from.faces.is_empty() && from.feature.starts_with("envelope:")
            || to.faces.is_empty() && to.feature.starts_with("envelope:") =>
        {
            conveyed.push(Conveyed {
                id: r.id.clone(),
                by: vec![],
                why: format!(
                    "no physical support: no principal plane on axis {} to locate from",
                    axis_label(*direction)
                ),
            });
            false
        }
        _ => true,
    });
    (out, conveyed)
}

pub(super) fn plan(input: &Input) -> (Vec<Required>, Vec<Conveyed>) {
    let snapped = snap_specified(input);
    let input = snapped.as_ref().unwrap_or(input);
    if input.contracts.is_empty() {
        let (mut out, mut conveyed) = generate(input, false);
        on_outline_axis(&mut out, &mut conveyed, input);
        let (mut required, conveyed) = finish(input, out, conveyed);
        positioned(&mut required, input);
        connect_envelope(&mut required, input);
        return (required, conveyed);
    }
    // Each location contract's claims join the specified requirements, planned before any
    // coincident consolidation, so a General neighbour cannot swallow a contracted origin.
    let claims = contract_claims(input);
    let mut effective = input.clone();
    effective.specified.extend(claims.iter().cloned());
    let (mut out, mut conveyed) = generate(&effective, false);
    covered_by_contracts(&mut out, &mut conveyed, &claims);
    on_outline_axis(&mut out, &mut conveyed, &effective);
    let (mut required, conveyed) = finish(&effective, out, conveyed);
    positioned(&mut required, &effective);
    connect_envelope(&mut required, &effective);
    (required, conveyed)
}

/// A stated location along one of the planner's lines (a principal axis or an inclined plane's
/// normal) in another sign or rounding states the same line: it takes the planner's direction,
/// so its stations and line match the generated locations' (D8: a station a stated location
/// locates is not located again). `None` when every stated direction is already the planner's.
fn snap_specified(input: &Input) -> Option<Input> {
    let lines: Vec<Point> = (0..3)
        .map(axis_direction)
        .chain(input.inclined.iter().map(|p| p.direction))
        .collect();
    let snap = |d: Point| {
        let norm = station(d, d).sqrt();
        lines
            .iter()
            .copied()
            .find(|&c| norm > 0. && (station(d, c).abs() / norm - 1.).abs() < 1e-9)
            .filter(|&c| line_of(c) != line_of(d))
    };
    let needs = |r: &Required| matches!(&r.kind, Kind::Location { direction, .. } if snap(*direction).is_some());
    if !input.specified.iter().any(needs) {
        return None;
    }
    let mut snapped = input.clone();
    for r in &mut snapped.specified {
        if let Kind::Location { direction, .. } = &mut r.kind
            && let Some(c) = snap(*direction)
        {
            *direction = c;
        }
    }
    Some(snapped)
}

/// An axis's overall extent ties both its ends together, but not to an interior origin (a datum
/// shoulder): when no stated locations join the origin's station to either end, one location
/// joins it to the nearer end (then the lexically first), so every station of the axis is
/// reached from its origin. This bridges two separate chains, so it never closes one.
fn connect_envelope(required: &mut Vec<Required>, input: &Input) {
    for axis in 0..3 {
        let Some((lo, hi)) = super::levels::overall(input, axis) else {
            continue;
        };
        // The overall extent, generated or stated (a stated location between the same two
        // stations replaces the generated one).
        let spans_extent = |r: &Required| {
            r.kind.axis() == Some(axis)
                && matches!(&r.kind, Kind::Location { from, to, .. }
                    if (near(from.at[axis], lo.at[axis]) && near(to.at[axis], hi.at[axis]))
                        || (near(from.at[axis], hi.at[axis]) && near(to.at[axis], lo.at[axis])))
        };
        if !required.iter().any(spans_extent) {
            continue;
        }
        let from = origin(input, axis);
        let at = from.at[axis];
        if from.faces.is_empty() || near(at, lo.at[axis]) || near(at, hi.at[axis]) {
            continue;
        }
        // The stations the origin reaches through located spans along this axis, and through
        // each stated depth's span (its published ends) on a hole drilled along it.
        let mut edges: Vec<(f64, f64)> = required
            .iter()
            .filter(|r| r.kind.axis() == Some(axis))
            .filter_map(|r| match &r.kind {
                Kind::Location { from, to, .. } => Some((from.at[axis], to.at[axis])),
                _ => None,
            })
            .collect();
        for r in required.iter().filter(|r| is_depth(r)) {
            let Kind::Size { role, .. } = &r.kind else {
                continue;
            };
            for h in input.holes.iter().filter(|h| {
                r.covers.contains(&h.support.feature) && principal(h.direction) == Some(axis)
            }) {
                let ends = if role == "bore.depth" {
                    input.bore_depth(h).map_or(&h.ends[..], |d| d.2)
                } else {
                    match h.details.iter().find(|s| &s.role == role) {
                        Some(s) => &s.ends,
                        None => continue,
                    }
                };
                if let [a, b] = ends {
                    // Ends are stations along the hole's direction, which is +/- this axis.
                    let sign = h.direction[axis].signum();
                    edges.push((sign * a.station, sign * b.station));
                }
            }
        }
        let mut reached = vec![at];
        let mut grew = true;
        while grew {
            grew = false;
            for &(a, b) in &edges {
                for (x, y) in [(a, b), (b, a)] {
                    if reached.iter().any(|r| near(*r, x)) && !reached.iter().any(|r| near(*r, y)) {
                        reached.push(y);
                        grew = true;
                    }
                }
            }
        }
        if reached
            .iter()
            .any(|r| near(*r, lo.at[axis]) || near(*r, hi.at[axis]))
        {
            continue;
        }
        let end = [&lo, &hi]
            .into_iter()
            .min_by(|a, b| {
                (a.at[axis] - at)
                    .abs()
                    .total_cmp(&(b.at[axis] - at).abs())
                    .then(a.feature.cmp(&b.feature))
            })
            .unwrap();
        let r = location(&from, end, axis, None, input);
        if !required.iter().any(|o| o.id == r.id) {
            required.push(r);
            required.sort_by(|a, b| a.id.cmp(&b.id));
        }
    }
}

/// A hole or pattern centre on the axis of the outline cylinder (one that fills the part's
/// extent along the location's direction: a turned part's OD, a round bar), or a plane
/// containing that axis, is located across that axis by the axis itself: its generated location
/// from the cylinder's tangent, just the radius, is conveyed (a coaxial hole, a cross hole
/// through the axis, a bolt circle round it, a slot's centre plane).
fn on_outline_axis(out: &mut Vec<Required>, conveyed: &mut Vec<Conveyed>, input: &Input) {
    out.retain(|r| {
        let Kind::Location { from, to, direction } = &r.kind else {
            return true;
        };
        let Some(t) = &from.tangent else {
            return true;
        };
        let extent = station(input.bounds[1], *direction) - station(input.bounds[0], *direction);
        if input.specified.iter().any(|s| s.id == r.id)
            || matches!(r.pattern, Some(PatternRole::Pitch { .. }))
            || (2. * t.radius - extent.abs()).abs() > 1e-6 * extent.abs().max(1.)
            || (station(to.at, *direction) - station(t.axis_point, *direction)).abs() > 1e-6
        {
            return true;
        }
        conveyed.push(Conveyed {
            id: r.id.clone(),
            by: vec![],
            why: format!(
                "on the axis: it lies on the axis of the outline cylinder (face {}), which locates it across that axis",
                t.face
            ),
        });
        false
    });
}

/// Features a position tolerance controls (Specify's `retain_unpositioned_targets`, with its
/// tolerances): a General location, not a pitch, to a point (a hole or pattern) whose covers mix
/// positioned and unpositioned features keeps the unpositioned part of the shared offset: its
/// covers drop the positioned ones, and its target moves to an unpositioned member on the same
/// station (1e-4) when it named a positioned one. Where no unpositioned member shares the
/// station, the row is kept as it is (the consumer decides a wholly positioned measurement).
fn positioned(required: &mut [Required], input: &Input) {
    if input.positioned.is_empty() {
        return;
    }
    let is_positioned = |id: &str| input.positioned.iter().any(|p| p == id);
    for r in required.iter_mut() {
        if r.tolerance != Tolerance::General
            || matches!(r.pattern, Some(PatternRole::Pitch { .. }))
            || !r.covers.iter().any(|c| is_positioned(c))
        {
            continue;
        }
        let Kind::Location { to, direction, .. } = &mut r.kind else {
            continue;
        };
        if to.plane {
            continue;
        }
        let Some(remaining) = input.holes.iter().find(|h| {
            let s = &h.support;
            s.body == to.body
                && (station(s.at, *direction) - station(to.at, *direction)).abs() < NEAR
                && r.covers.contains(&s.feature)
                && !is_positioned(&s.feature)
        }) else {
            continue;
        };
        if is_positioned(&to.feature) {
            *to = carried(remaining);
        }
        r.covers.retain(|c| !is_positioned(c));
    }
}

/// The locations (and bolt circle diameters) each contract states for its members, with its
/// tolerance: the hole grammar of its members alone, measured from the datums it names (by
/// label), keeping only locations from them, pitches and bolt circle diameters; a contract that
/// names no datums keeps only its pitches and bolt circle diameters (Specify's behaviour). Ids
/// are `contract:<generated id>`.
fn contract_claims(input: &Input) -> Vec<Required> {
    let mut claims: Vec<Required> = Vec::new();
    for c in &input.contracts {
        let mut sub = input.clone();
        sub.holes.retain(|h| c.members.contains(&h.support.feature));
        sub.patterns
            .retain(|p| p.members.iter().all(|m| c.members.contains(m)));
        if !c.datums.is_empty() {
            sub.datums.retain(|d| c.datums.contains(&d.label));
        }
        sub.contracts.clear();
        sub.specified.clear();
        let from_datum = |from: &Support| {
            sub.datums.iter().any(|d| {
                if d.plane.is_some() {
                    from.feature == d.plane_feature()
                } else {
                    !d.faces.is_empty() && d.faces.iter().all(|i| from.faces.contains(i))
                }
            })
        };
        for mut r in generate(&sub, true).0 {
            match &r.kind {
                // A location from a datum the contract names, or a pitch; a contract naming no
                // datums governs only its pitches and bolt circle (Specify's behaviour).
                Kind::Location { from, .. } => {
                    if !matches!(r.pattern, Some(PatternRole::Pitch { .. }))
                        && (c.datums.is_empty() || !from_datum(from))
                    {
                        continue;
                    }
                }
                Kind::Size { role, .. } if role == "bolt_circle.diameter" => {}
                Kind::Size { .. } => continue,
            }
            r.id = format!("contract:{}", r.id);
            r.tolerance = c.tolerance.clone();
            if !claims.iter().any(|o| o.id == r.id) {
                claims.push(r);
            }
        }
    }
    claims
}

/// A generated location of contracted members only, along a line a contract claim locates each
/// of them on, is that contract's (Specify's generation_covered): conveyed by those claims.
fn covered_by_contracts(
    out: &mut Vec<Required>,
    conveyed: &mut Vec<Conveyed>,
    claims: &[Required],
) {
    let lines: Vec<(&str, Line, &Id)> = claims
        .iter()
        .filter_map(|c| match &c.kind {
            Kind::Location { direction, .. } => Some(
                c.covers
                    .iter()
                    .map(move |m| (m.as_str(), line_of(*direction), &c.id)),
            ),
            _ => None,
        })
        .flatten()
        .collect();
    out.retain(|r| {
        let Kind::Location { direction, .. } = &r.kind else {
            return true;
        };
        let line = line_of(*direction);
        let mut by: Vec<Id> = Vec::new();
        for m in &r.covers {
            let ids: Vec<_> = lines
                .iter()
                .filter(|(f, l, _)| f == m && *l == line)
                .map(|(_, _, id)| (*id).clone())
                .collect();
            if ids.is_empty() {
                return true;
            }
            by.extend(ids);
        }
        if by.is_empty() || claims.iter().any(|c| c.id == r.id) {
            return true;
        }
        by.sort();
        by.dedup();
        conveyed.push(Conveyed {
            id: r.id.clone(),
            by,
            why: "a location contract locates its members along this direction".into(),
        });
        false
    });
}

fn finish(
    input: &Input,
    mut out: Vec<Required>,
    mut conveyed: Vec<Conveyed>,
) -> (Vec<Required>, Vec<Conveyed>) {
    let specified: BTreeSet<_> = input.specified.iter().map(|r| r.id.clone()).collect();
    // An authored claim replaces its generated equivalent even when it supplies a
    // different tolerance. Do this before coincident generated claims merge covers.
    // Where a stated depth of another value starts: its generated equivalent's floor, less
    // the stated value, on a plane of the hole's body (e.g. the counterbore floor).
    let mut starts: BTreeMap<Id, Vec<usize>> = BTreeMap::new();
    // Why a stated depth of another value replaces a generated one, by generated id.
    let mut reasons: BTreeMap<Id, String> = BTreeMap::new();
    for s in input.specified.iter().filter(|s| is_depth(s)) {
        let Some(g) = out
            .iter()
            .find(|r| is_depth(r) && specified_equivalent(s, r))
        else {
            continue;
        };
        if near(g.nominal, s.nominal) {
            if s.start.is_empty() {
                starts.insert(s.id.clone(), g.start.clone());
            }
            continue;
        }
        let hole = input
            .holes
            .iter()
            .find(|h| s.covers.contains(&h.support.feature));
        let plane_of = |axis: usize, f: usize| {
            input
                .planes
                .iter()
                .find(|p| p.axis == axis && p.support.faces.contains(&f))
        };
        let floor_start = hole.and_then(|h| {
            let axis = principal(h.direction)?;
            let from = plane_of(axis, *g.start.first()?)?.support.at[axis];
            let at = from + h.direction[axis].signum() * (g.nominal - s.nominal);
            input.planes.iter().find(|p| {
                p.axis == axis
                    && p.support.body == h.support.body
                    && (p.support.at[axis] - at).abs() < 0.0051
            })
        });
        let start = if s.start.is_empty() {
            floor_start.map(|p| p.support.faces.clone())
        } else {
            Some(s.start.clone())
        };
        let why = match &start {
            Some(faces) => {
                let named = floor_start
                    .filter(|p| &p.support.faces == faces)
                    .map_or_else(
                        || super::recognition::face_id("faces", faces),
                        |p| p.support.feature.clone(),
                    );
                format!("a stated depth from {named} replaces the generated depth from the face")
            }
            None => format!(
                "the stated depth ({}) disagrees with the geometric depth from the face ({}); the stated value is kept",
                s.nominal, g.nominal
            ),
        };
        reasons.insert(g.id.clone(), why);
        if s.start.is_empty()
            && let Some(start) = start
        {
            starts.insert(s.id.clone(), start);
        }
    }
    out.retain(|r| {
        if let Some(authority) = input.specified.iter().filter(|s| specified_equivalent(s, r))
            .min_by_key(|s| &s.id) {
            if authority.id != r.id {
                conveyed.push(Conveyed {
                    id: r.id.clone(), by: vec![authority.id.clone()],
                    why: reasons.get(&r.id).cloned().unwrap_or_else(|| "specified requirement replaces the same feature and span regardless of tolerance".into()),
                });
            }
            false
        } else {
            !specified.contains(&r.id)
        }
    });
    out.extend(input.specified.iter().cloned().map(|mut s| {
        if let Some(start) = starts.remove(&s.id) {
            s.start = start;
        }
        s
    }));
    let spans = depth_spans(&mut out, &mut conveyed, &specified, input);
    specified_chains(&mut out, &mut conveyed, input);
    let (required, mut conveyed) = consolidate(
        out,
        conveyed,
        &specified,
        &spans,
        input.policy.references,
        sole_body(input),
    );
    conveyed.extend(input.deferred.iter().map(|d| Conveyed {
        id: d.id.clone(),
        by: vec![],
        why: d.reason.as_ref().map_or_else(
            || format!("deferred: owned by {} (later slice)", d.family),
            |r| format!("deferred: {r}"),
        ),
    }));
    conveyed.sort_by(|a, b| a.id.cmp(&b.id));
    conveyed.dedup_by(|a, b| a.id == b.id);
    (required, conveyed)
}

/// Stated locations already connect their stations. A generated plane interval whose two
/// stations a chain of specified locations joins adds nothing; a chain the origin does not
/// reach gets one generated connection, to its station nearest that interval's other end (the
/// origin) among those no stated location locates (D8), else the nearest, and every other
/// generated interval from there into the chain is conveyed by it.
fn specified_chains(out: &mut Vec<Required>, conveyed: &mut Vec<Conveyed>, input: &Input) {
    type Edge = (Line, Option<usize>, f64, f64, Id);
    type Chain = (Line, Option<usize>, i64, i64);
    let edges: Vec<Edge> = input
        .specified
        .iter()
        .filter_map(|r| match &r.kind {
            Kind::Location {
                from,
                to,
                direction,
            } if from.body == to.body => Some((
                line_of(*direction),
                from.body,
                station(from.at, *direction),
                station(to.at, *direction),
                r.id.clone(),
            )),
            _ => None,
        })
        .collect();
    if edges.is_empty() {
        return;
    }
    // The specified route between two stations, if one exists.
    let route = |axis: Line, body: Option<usize>, a: f64, b: f64| -> Option<Vec<Id>> {
        let edges: Vec<_> = edges
            .iter()
            .filter(|e| e.0 == axis && e.1 == body)
            .map(|e| (e.0, e.2, e.3, e.4.clone()))
            .collect();
        if near(a, b) {
            return Some(vec![]);
        }
        path(&edges, (axis, a, b))
    };
    // A generated location to a plane, from any origin: a plane, or a curved end's tangent.
    let generated = |r: &Required| {
        !input.specified.iter().any(|s| s.id == r.id)
            && r.count == 1
            && r.pattern.is_none()
            && r.reference.is_none()
            && matches!(&r.kind, Kind::Location { from, to, .. } if to.plane && from.body == to.body)
    };
    // Each candidate: (index, axis, body, origin end, chain end).
    let mut joined = Vec::new();
    let mut into: BTreeMap<Chain, Vec<(usize, f64)>> = BTreeMap::new();
    for (n, r) in out.iter().enumerate().filter(|(_, r)| generated(r)) {
        let Kind::Location {
            from,
            to,
            direction,
        } = &r.kind
        else {
            unreachable!()
        };
        let axis = &line_of(*direction);
        let (a, b) = (station(from.at, *direction), station(to.at, *direction));
        let on = |x: f64| {
            edges
                .iter()
                .any(|e| e.0 == *axis && e.1 == from.body && (near(e.2, x) || near(e.3, x)))
        };
        if let Some(by) = route(*axis, from.body, a, b).filter(|by| !by.is_empty()) {
            joined.push((n, by));
        } else if on(b) && !on(a) {
            // The chain is keyed by its lowest station, the origin by its own station.
            let chain = edges
                .iter()
                .filter(|e| e.0 == *axis && e.1 == from.body)
                .flat_map(|e| [e.2, e.3])
                .filter(|&x| route(*axis, from.body, b, x).is_some())
                .fold(f64::INFINITY, f64::min);
            into.entry((*axis, from.body, key(a), key(chain)))
                .or_default()
                .push((n, b));
        }
    }
    let mut gone = BTreeSet::new();
    for (n, by) in joined {
        gone.insert(n);
        conveyed.push(Conveyed {
            id: out[n].id.clone(),
            by,
            why: "specified locations already join its stations".into(),
        });
    }
    for ((axis, body, origin, _), mut candidates) in into {
        let origin = origin as f64 / 10000.;
        candidates.sort_by(|x, y| {
            (x.1 - origin)
                .abs()
                .total_cmp(&(y.1 - origin).abs())
                .then(out[x.0].id.cmp(&out[y.0].id))
        });
        // The connection goes to a station no stated location of the chain locates (D8: never
        // a second location in a direction), the nearest such; when every stated location
        // shares one reference station (Specify's rule, taken by Paul), that reference.
        let first = candidates[0].1;
        let chain: Vec<_> = edges
            .iter()
            .filter(|e| e.0 == axis && e.1 == body && route(axis, body, first, e.2).is_some())
            .collect();
        if let Some(i) = candidates
            .iter()
            .position(|c| !chain.iter().any(|e| near(e.3, c.1)))
        {
            let kept = candidates.remove(i);
            candidates.insert(0, kept);
        }
        let (kept, at) = candidates[0];
        for &(n, b) in &candidates[1..] {
            let mut by = vec![out[kept].id.clone()];
            by.extend(route(axis, body, at, b).unwrap_or_default());
            gone.insert(n);
            conveyed.push(Conveyed {
                id: out[n].id.clone(),
                by,
                why: "one location connects the specified chain to the origin".into(),
            });
        }
    }
    let mut n = 0;
    out.retain(|_| {
        n += 1;
        !gone.contains(&(n - 1))
    });
}
/// A straight depth's span: body, axis, entry and end stations, and the depth's id.
type DepthSpan = (Option<usize>, Line, f64, f64, Id);
/// Recognition publishes hole and enlargement depths to 0.01 mm.
const DEPTH_NEAR: f64 = 0.0051;

/// A straight depth states the span from its hole's entry along the drilling axis. A generated
/// plane-to-plane location over the same exact stations, in the same body, states it again:
/// convey it by the depth (e.g. a counterbore floor's shoulder measured from its entry face).
/// Returns each straight depth's span, `(body, axis, entry, end, id)`, between the exact stations
/// of its entry and floor planes, for the station walks.
fn depth_spans(
    out: &mut Vec<Required>,
    conveyed: &mut Vec<Conveyed>,
    specified: &BTreeSet<Id>,
    input: &Input,
) -> Vec<DepthSpan> {
    let sole = sole_body(input);
    let mut spans = Vec::new();
    for r in out.iter() {
        let Kind::Size {
            role,
            kind: SizeKind::Length,
            ..
        } = &r.kind
        else {
            continue;
        };
        if !role.ends_with(".depth")
            || role.starts_with("far_steps.")
            || role.starts_with("far_lips.")
        {
            continue;
        }
        for h in input
            .holes
            .iter()
            .filter(|h| r.covers.contains(&h.support.feature))
        {
            // The planes along the hole's axis: a principal axis's, or the inclined line's whose
            // normal is the drilling direction (either sign).
            let (dir, planes): (Point, Vec<&Support>) = if let Some(axis) = principal(h.direction) {
                let planes = input.planes.iter().filter(|p| p.axis == axis);
                (axis_direction(axis), planes.map(|p| &p.support).collect())
            } else {
                let norm = station(h.direction, h.direction).sqrt();
                let Some(d) = input
                    .inclined
                    .iter()
                    .map(|p| p.direction)
                    .find(|&d| (station(d, h.direction).abs() / norm - 1.).abs() < 1e-6)
                else {
                    continue;
                };
                let planes = input.inclined.iter().filter(|p| p.direction == d);
                (d, planes.map(|p| &p.support).collect())
            };
            let at = |s: &Support| station(s.at, dir);
            // A depth starts at its published start faces (the surface the hole opens on).
            let start: &[usize] = if !r.start.is_empty() {
                &r.start
            } else if role == "bore.depth" {
                input.bore_depth(h).map_or(&h.start[..], |d| d.1)
            } else {
                h.details
                    .iter()
                    .find(|s| &s.role == role)
                    .map_or(&h.start, |s| &s.start)
            };
            let entry = planes
                .iter()
                .find(|p| start.first().is_some_and(|f| p.faces.contains(f)))
                .map_or(at(&h.support), |p| at(p));
            let end = entry + station(h.direction, dir).signum() * r.nominal;
            // The depth's own planes: the hole's floor face's plane where it has one, else the
            // nearest plane in its body (or on no body) at the (0.01 mm published) station.
            let own = |x: f64| {
                let near: Vec<_> = planes
                    .iter()
                    .filter(|p| {
                        bodies_agree(p.body, h.support.body, sole) && (at(p) - x).abs() < DEPTH_NEAR
                    })
                    .collect();
                near.iter()
                    .find(|p| p.faces.iter().any(|f| h.support.faces.contains(f)))
                    .or_else(|| {
                        near.iter()
                            .min_by(|a, b| (at(a) - x).abs().total_cmp(&(at(b) - x).abs()))
                    })
                    .map(|p| at(p))
            };
            if let (Some(entry), Some(end)) = (own(entry), own(end)) {
                spans.push((h.support.body, line_of(dir), entry, end, r.id.clone()));
            }
        }
    }
    out.retain(|r| {
        let Some((axis, lo, hi)) = plane_span(r) else {
            return true;
        };
        let Kind::Location { from, to, .. } = &r.kind else {
            unreachable!()
        };
        if specified.contains(&r.id) || !bodies_agree(from.body, to.body, sole) {
            return true;
        }
        // Both supports are coplanar with the depth's own entry and floor planes, in its body.
        let by: Vec<_> = spans
            .iter()
            .filter(|(body, k, entry, end, _)| {
                bodies_agree(*body, from.body, sole)
                    && bodies_agree(*body, to.body, sole)
                    && *k == axis
                    && (entry.min(*end) - lo).abs() < 1e-6
                    && (entry.max(*end) - hi).abs() < 1e-6
            })
            .map(|s| s.4.clone())
            .collect();
        if by.is_empty() {
            return true;
        }
        conveyed.push(Conveyed {
            id: r.id.clone(),
            by,
            why: "a depth states the same span from its hole's entry".into(),
        });
        false
    });
    spans
}
fn span(r: &Required) -> Option<(Line, f64, f64)> {
    if let Kind::Location {
        from,
        to,
        direction,
    } = &r.kind
    {
        let (a, b) = (station(from.at, *direction), station(to.at, *direction));
        Some((line_of(*direction), a.min(b), a.max(b)))
    } else {
        None
    }
}
/// A depth of one hole quantity: a stated depth of another value on the same feature and role
/// is the same requirement measured from another start (a file's depth from a counterbore floor).
fn is_depth(r: &Required) -> bool {
    matches!(&r.kind, Kind::Size { role, kind: SizeKind::Length, .. } if role.ends_with(".depth"))
}
fn specified_equivalent(a: &Required, b: &Required) -> bool {
    let canonical = |ids: &[String]| ids.iter().cloned().collect::<BTreeSet<_>>();
    if a.count != b.count
        || matches!(a.pattern, Some(PatternRole::Pitch { .. }))
            != matches!(b.pattern, Some(PatternRole::Pitch { .. }))
        || (matches!(a.pattern, Some(PatternRole::Pitch { .. })) && a.pattern != b.pattern)
        || (!near(a.nominal, b.nominal) && !(is_depth(a) && is_depth(b)))
    {
        return false;
    }
    match (&a.kind, &b.kind) {
        (
            Kind::Location {
                from: af,
                to: at,
                direction: ak,
            },
            Kind::Location {
                from: bf,
                to: bt,
                direction: bk,
            },
        ) => {
            let support = |a: &Support, b: &Support| {
                a.feature == b.feature
                    && a.body == b.body
                    && near(station(a.at, *ak), station(b.at, *ak))
                    && a.faces.iter().collect::<BTreeSet<_>>() == b.faces.iter().collect()
            };
            ak == bk
                && ((support(af, bf) && support(at, bt)) || (support(af, bt) && support(at, bf)))
        }
        _ => a.kind == b.kind && canonical(&a.covers) == canonical(&b.covers),
    }
}
fn same(a: &Required, b: &Required, sole: Option<usize>) -> bool {
    if a.tolerance != b.tolerance
        || matches!(a.pattern, Some(PatternRole::Pitch { .. }))
            != matches!(b.pattern, Some(PatternRole::Pitch { .. }))
        || (matches!(a.pattern, Some(PatternRole::Pitch { .. })) && a.pattern != b.pattern)
        || a.count != b.count
        || a.reference != b.reference
    {
        return false;
    }
    match (span(a), span(b)) {
        (Some((ka, la, ha)), Some((kb, lb, hb))) => {
            ka == kb
                && near(la, lb)
                && near(ha, hb)
                && match (&a.kind, &b.kind) {
                    (Kind::Location { to: a, .. }, Kind::Location { to: b, .. }) => {
                        bodies_agree(a.body, b.body, sole)
                    }
                    _ => false,
                }
        }
        _ => a.kind == b.kind && near(a.nominal, b.nominal),
    }
}
/// Two supports' bodies agree when they are the same body, or when the part has one solid
/// (`sole`) and the other support is on no body: a face of the file's surface model, outside
/// every solid, coplanar with the solid's own faces (CTC-02's 663, CTC-04's 517).
fn bodies_agree(a: Option<usize>, b: Option<usize>, sole: Option<usize>) -> bool {
    a == b || (sole.is_some() && (a.is_none() || b.is_none()) && (a == sole || b == sole))
}
/// The part's one solid, when its planes, inclined planes and holes name exactly one.
fn sole_body(input: &Input) -> Option<usize> {
    let bodies: BTreeSet<usize> = input
        .planes
        .iter()
        .filter_map(|p| p.support.body)
        .chain(input.inclined.iter().filter_map(|p| p.support.body))
        .chain(input.holes.iter().filter_map(|h| h.support.body))
        .collect();
    (bodies.len() == 1).then(|| *bodies.first().unwrap())
}
fn plane_span(r: &Required) -> Option<(Line, f64, f64)> {
    match &r.kind {
        Kind::Location { from, to, .. }
            if from.plane
                && to.plane
                && r.count == 1
                && r.pattern.is_none()
                && r.reference.is_none() =>
        {
            span(r)
        }
        _ => None,
    }
}
/// Draftwright lint's bounded breadth-first station walk. Point locations and pitches
/// alone are not edges. A merged plane claim preserves its survivor's plane ownership;
/// equality of scalar values alone is not physical determination.
fn path(edges: &[(Line, f64, f64, Id)], target: (Line, f64, f64)) -> Option<Vec<Id>> {
    let (axis, lo, hi) = target;
    let mut queue = vec![(lo, Vec::new())];
    let mut seen = vec![lo];
    let mut cursor = 0;
    while cursor < queue.len() {
        let (at, route) = queue[cursor].clone();
        cursor += 1;
        if near(at, hi) && !route.is_empty() {
            return Some(route);
        }
        for (k, a, b, id) in edges {
            if *k != axis {
                continue;
            }
            let next = if near(*a, at) {
                *b
            } else if near(*b, at) {
                *a
            } else {
                continue;
            };
            if seen.iter().any(|x| near(*x, next)) {
                continue;
            }
            seen.push(next);
            let mut route = route.clone();
            route.push(id.clone());
            queue.push((next, route));
        }
    }
    None
}
fn consolidate(
    mut out: Vec<Required>,
    mut conveyed: Vec<Conveyed>,
    specified: &BTreeSet<Id>,
    depths: &[DepthSpan],
    references: bool,
    sole: Option<usize>,
) -> (Vec<Required>, Vec<Conveyed>) {
    // A coincident claim to a solid's face owns one to a face on no body (a surface model's).
    let bodiless = |r: &Required| matches!(&r.kind, Kind::Location { to, .. } if to.body.is_none());
    out.sort_by(|a, b| {
        specified
            .contains(&b.id)
            .cmp(&specified.contains(&a.id))
            .then(bodiless(a).cmp(&bodiless(b)))
            .then(a.id.cmp(&b.id))
    });
    let mut kept: Vec<Required> = Vec::new();
    let mut plane_owners = BTreeSet::new();
    for mut r in out {
        let physical_plane_interval = plane_span(&r).is_some();
        r.covers.sort();
        r.covers.dedup();
        if let Some(owner) = kept.iter_mut().find(|o| same(o, &r, sole)) {
            if physical_plane_interval {
                plane_owners.insert(owner.id.clone());
            }
            if owner.id != r.id {
                conveyed.push(Conveyed {
                    id: r.id,
                    by: vec![owner.id.clone()],
                    why: "same physical span and tolerance class; stated once".into(),
                });
            }
            owner.covers.extend(r.covers);
            owner.covers.sort();
            owner.covers.dedup();
        } else {
            if physical_plane_interval {
                plane_owners.insert(r.id.clone());
            }
            kept.push(r);
        }
    }
    // Stated requirements are authorities; generated plane intervals close no new chains. A
    // stated location is an edge whatever its tolerance (Specify's station_path walks the stored
    // and authored edges), and so is every surviving straight depth's span in the same body.
    let depth_edges: Vec<_> = depths
        .iter()
        .filter_map(|(body, axis, entry, end, id)| {
            let depth = kept.iter().find(|d| &d.id == id)?;
            Some((
                *body,
                depth.tolerance.clone(),
                (*axis, entry.min(*end), entry.max(*end), id.clone()),
            ))
        })
        .collect();
    let mut edges = Vec::new();
    let mut result = Vec::new();
    for mut r in kept {
        if let Some(target) = plane_owners.contains(&r.id).then(|| span(&r)).flatten() {
            let body = match &r.kind {
                Kind::Location { to, .. } => to.body,
                _ => None,
            };
            let eligible = edges
                .iter()
                .filter(|(_, _, _, id)| {
                    result.iter().any(|o: &Required| {
                        &o.id == id
                            && (o.tolerance == r.tolerance || specified.contains(&o.id))
                            && match &o.kind {
                                Kind::Location { to, .. } => bodies_agree(to.body, body, sole),
                                _ => false,
                            }
                    })
                })
                .cloned()
                .chain(
                    depth_edges
                        .iter()
                        .filter(|(b, tolerance, _)| {
                            bodies_agree(*b, body, sole) && *tolerance == r.tolerance
                        })
                        .map(|(_, _, edge)| edge.clone()),
                )
                .collect::<Vec<_>>();
            if let Some(by) = path(&eligible, target)
                && !specified.contains(&r.id)
            {
                if references && r.tolerance == Tolerance::Untoleranced {
                    r.reference = Some(by);
                } else {
                    conveyed.push(Conveyed {
                        id: r.id,
                        by,
                        why: "support-plane interval determined by an existing station path".into(),
                    });
                    continue;
                }
            } else {
                edges.push((target.0, target.1, target.2, r.id.clone()));
            }
        }
        result.push(r);
    }
    // A generated depth whose span a chain of stated locations already joins (Specify's depth
    // reference pass) states nothing new: a reference under `references` when untoleranced, else
    // conveyed by that chain.
    let stated: Vec<_> = result
        .iter()
        .filter(|r| specified.contains(&r.id) && plane_span(r).is_some())
        .filter_map(|r| {
            let (axis, lo, hi) = span(r)?;
            let Kind::Location { to, .. } = &r.kind else {
                return None;
            };
            Some((to.body, (axis, lo, hi, r.id.clone())))
        })
        .collect();
    if !stated.is_empty() {
        let mut gone = BTreeSet::new();
        for (body, axis, entry, end, id) in depths {
            if specified.contains(id) {
                continue;
            }
            let edges: Vec<_> = stated
                .iter()
                .filter(|(b, _)| b == body)
                .map(|(_, e)| e.clone())
                .collect();
            let Some(by) = path(&edges, (*axis, *entry, *end)) else {
                continue;
            };
            let Some(r) = result.iter_mut().find(|r| &r.id == id) else {
                continue;
            };
            if references && r.tolerance == Tolerance::Untoleranced {
                r.reference = Some(by);
            } else if gone.insert(id.clone()) {
                conveyed.push(Conveyed {
                    id: id.clone(),
                    by,
                    why: "stated locations already join its entry and floor".into(),
                });
            }
        }
        result.retain(|r| !gone.contains(&r.id));
    }
    // Flatten ownership so consumers never need to chase omitted ids.
    conveyed.retain(|c| !result.iter().any(|r| r.id == c.id));
    let map: BTreeMap<_, _> = conveyed
        .iter()
        .map(|c| (c.id.clone(), c.by.clone()))
        .collect();
    fn expand(id: &str, map: &BTreeMap<Id, Vec<Id>>, seen: &mut BTreeSet<Id>, out: &mut Vec<Id>) {
        if !seen.insert(id.into()) {
            return;
        }
        if let Some(ids) = map.get(id) {
            for next in ids {
                expand(next, map, seen, out);
            }
        } else {
            out.push(id.into());
        }
    }
    for c in &mut conveyed {
        let mut by = Vec::new();
        for id in &c.by {
            expand(id, &map, &mut BTreeSet::new(), &mut by);
        }
        by.sort();
        by.dedup();
        c.by = by;
    }
    result.sort_by(|a, b| a.id.cmp(&b.id));
    conveyed.sort_by(|a, b| a.id.cmp(&b.id));
    conveyed.dedup_by(|a, b| a.id == b.id);
    (result, conveyed)
}

#[cfg(test)]
pub(super) fn test_consolidate(
    rs: Vec<Required>,
    ids: &[&str],
    references: bool,
) -> (Vec<Required>, Vec<Conveyed>) {
    consolidate(
        rs,
        vec![],
        &ids.iter().map(|s| s.to_string()).collect(),
        &[],
        references,
        None,
    )
}
#[cfg(test)]
pub(super) fn test_member_location(i: &Input) -> Required {
    locate(
        &i.holes[0].support,
        2,
        None,
        std::slice::from_ref(&i.holes[0].support.feature),
        i,
    )
    .remove(0)
}
