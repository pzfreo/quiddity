//! Hole patterns (`quiddity.holes.recognise_hole_patterns`): bolt circles, linear arrays,
//! rectangular grids and four-corner rectangles among holes of one machining spec.
//!
//! Pure arithmetic over [`HoleRecord`]s. Holes are grouped by solid, spec and drilling axis; circles,
//! grids and rectangles are found per shared opening plane, linear arrays in world space. All
//! candidates are allocated greedily, largest first, so each hole joins at most one pattern.

use std::f64::consts::TAU;

use serde::{Deserialize, Serialize};

use super::holes::{Bottom, CounterBore, HoleRecord};
use super::pattern_geometry::{
    Candidate, Located, PATTERN_ABS_TOL, linear_array_candidates, mean_location, pattern_tol,
    plane_uv, rect_grid,
};
use super::policy;
use crate::kernel::geom::{self, V3};
use crate::kernel::py;

/// Bolt-circle gaps may differ from even spacing by this fraction of it.
const BC_SPACING_FRAC: f64 = 0.04;
/// Opening points share a plane within this fraction of the group's span (the axis snap's
/// bound), plus the coordinate-noise floor.
const OPENING_PLANE_REL_TOL: f64 = 2e-6;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
#[non_exhaustive]
pub enum HolePattern {
    RectGrid {
        holes: Vec<HoleRecord>,
        rows: usize,
        cols: usize,
        row_pitch: f64,
        col_pitch: f64,
        angle: f64,
        center: V3,
    },
    RectangularHoleSet {
        holes: Vec<HoleRecord>,
        center: V3,
        width: f64,
        height: f64,
        angle: f64,
    },
    BoltCircle {
        holes: Vec<HoleRecord>,
        center: V3,
        diameter: f64,
    },
    LinearArray {
        holes: Vec<HoleRecord>,
        pitch: f64,
        direction: V3,
    },
}

impl Located for HoleRecord {
    fn location(&self) -> V3 {
        *self.location
    }
}

fn hole_grid(
    holes: &[&HoleRecord],
    rows: usize,
    cols: usize,
    row_pitch: f64,
    col_pitch: f64,
    angle: f64,
    center: V3,
) -> HolePattern {
    HolePattern::RectGrid {
        holes: owned(holes),
        rows,
        cols,
        row_pitch,
        col_pitch,
        angle,
        center,
    }
}

fn hole_linear(holes: Vec<&HoleRecord>, pitch: f64, direction: V3) -> HolePattern {
    HolePattern::LinearArray {
        holes: owned(&holes),
        pitch,
        direction,
    }
}

fn hypot2(a: (f64, f64), b: (f64, f64)) -> f64 {
    py::hypot(&[b.0 - a.0, b.1 - a.1])
}

/// The machining spec holes of one drilled feature share (`HoleSpec.from_hole`): compared with
/// `==`, as a frozen dataclass is in a dict.
#[derive(Clone, Debug, PartialEq)]
struct HoleSpec {
    axis: V3,
    diameter: f64,
    depth: Option<f64>,
    bottom: Bottom,
    cbore: Option<(f64, f64)>,
    spotface: Option<(f64, f64)>,
    outer_steps: Vec<(f64, f64)>,
    far_steps: Vec<(f64, f64)>,
    csink: Option<(f64, f64)>,
}

fn size(c: &CounterBore) -> (f64, f64) {
    (c.diameter, c.depth)
}

impl HoleSpec {
    fn of(h: &HoleRecord) -> Self {
        HoleSpec {
            axis: h.axis.map(|c| {
                if c.abs() < 1e-6 {
                    0.0
                } else {
                    py::round_to(c, 6)
                }
            }),
            diameter: h.diameter,
            depth: (h.bottom != Bottom::Through).then_some(h.depth),
            bottom: h.bottom,
            // Member faces locate a step; only its size is the shared specification.
            cbore: h.cbore.as_ref().map(size),
            spotface: h.spotface.as_ref().map(size),
            outer_steps: h.outer_steps.iter().map(size).collect(),
            far_steps: h.far_steps.iter().map(size).collect(),
            csink: h
                .csink
                .as_ref()
                .map(|c| (c.major_diameter, c.included_angle)),
        }
    }
}

/// Relative length tolerance for two holes' sizes to be one specification in a hole set.
const SET_REL_TOL: f64 = 1e-6;

impl HoleSpec {
    /// The same specification within quiddity's length tolerance ([`policy::length_tol`]),
    /// rather than equal values: the drilling direction (same sense, on its six-decimal
    /// grid, as the patterns group it), bore, bottom,
    /// blind depth and every step's and countersink's size.
    fn same_as(&self, other: &Self) -> bool {
        let length =
            |a: f64, b: f64| (a - b).abs() <= policy::length_tol(a.abs().max(b.abs()), SET_REL_TOL);
        let pair = |a: &(f64, f64), b: &(f64, f64)| length(a.0, b.0) && length(a.1, b.1);
        let option = |a: &Option<(f64, f64)>, b: &Option<(f64, f64)>| match (a, b) {
            (Some(a), Some(b)) => pair(a, b),
            (None, None) => true,
            _ => false,
        };
        let list = |a: &[(f64, f64)], b: &[(f64, f64)]| {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| pair(a, b))
        };
        (0..3).all(|i| (self.axis[i] - other.axis[i]).abs() <= 1e-6)
            && length(self.diameter, other.diameter)
            && self.bottom == other.bottom
            && match (self.depth, other.depth) {
                (Some(a), Some(b)) => length(a, b),
                (None, None) => true,
                _ => false,
            }
            && option(&self.cbore, &other.cbore)
            && option(&self.spotface, &other.spotface)
            && option(&self.csink, &other.csink)
            && list(&self.outer_steps, &other.outer_steps)
            && list(&self.far_steps, &other.far_steps)
    }
}

/// Sets of two or more holes of one specification that no pattern claims (*patterned* holds
/// the claimed indices), as indices into *holes*, each set in hole order and the sets in order
/// of their first hole. Holes linked by matches are one set, so that it doesn't depend on which
/// comes first (#858). Nothing is claimed about the holes' spacing: they are equal holes, not a
/// layout.
pub(crate) fn hole_sets(
    holes: &[HoleRecord],
    patterned: &std::collections::BTreeSet<usize>,
) -> Vec<Vec<usize>> {
    let specs: Vec<HoleSpec> = holes.iter().map(HoleSpec::of).collect();
    let mut sets: Vec<Vec<usize>> = Vec::new();
    for k in (0..holes.len()).filter(|k| !patterned.contains(k)) {
        let mut joined = vec![k];
        sets.retain_mut(|set| {
            let linked = set.iter().any(|&i| specs[i].same_as(&specs[k]));
            if linked {
                joined.append(set);
            }
            !linked
        });
        joined.sort_unstable();
        sets.push(joined);
    }
    sets.sort_unstable();
    sets.retain(|set| set.len() >= 2);
    sets
}

/// Holes whose openings share one plane perpendicular to *axis* (`_opening_plane_clusters`). The
/// tolerance goes by the largest distance between any two, whichever comes first (#858).
fn opening_plane_clusters(members: &[&HoleRecord], axis: V3) -> Vec<Vec<usize>> {
    let direction = py::unit(axis).expect("unit axis");
    let origin = *members[0].location;
    let offsets: Vec<f64> = members
        .iter()
        .map(|m| py::dot(&geom::sub(*m.location, origin), &direction))
        .collect();
    let far = |a: &HoleRecord, b: &HoleRecord| {
        (0..3)
            .map(|i| (a.location[i] - b.location[i]).powi(2))
            .sum::<f64>()
    };
    let scale = members
        .iter()
        .enumerate()
        .flat_map(|(i, a)| members[..i].iter().map(move |b| far(a, b)))
        .fold(0.0, f64::max)
        .sqrt()
        .max(members[0].diameter);
    policy::cluster_coordinates(&offsets, policy::length_tol(scale, OPENING_PLANE_REL_TOL))
}

fn owned(holes: &[&HoleRecord]) -> Vec<HoleRecord> {
    holes.iter().map(|h| (*h).clone()).collect()
}

/// A bolt circle when the 2D points are equally spaced on one circle (`_as_bolt_circle`).
fn as_bolt_circle(holes: &[&HoleRecord], pts: &[(f64, f64)]) -> Option<HolePattern> {
    let n = pts.len() as f64;
    let c = (
        py::sum(pts.iter().map(|p| p.0)) / n,
        py::sum(pts.iter().map(|p| p.1)) / n,
    );
    let radii: Vec<f64> = pts.iter().map(|p| hypot2(c, *p)).collect();
    let r = py::sum(radii.iter().copied()) / n;
    if r < PATTERN_ABS_TOL || radii.iter().any(|ri| (ri - r).abs() > pattern_tol(r)) {
        return None;
    }
    let mut angles: Vec<f64> = pts.iter().map(|p| (p.1 - c.1).atan2(p.0 - c.0)).collect();
    angles.sort_by(|a, b| py::order(*a, *b));
    let mut gaps: Vec<f64> = angles.windows(2).map(|w| w[1] - w[0]).collect();
    gaps.push(TAU - (angles[angles.len() - 1] - angles[0]));
    let even = TAU / n;
    if gaps
        .iter()
        .any(|g| (g - even).abs() > BC_SPACING_FRAC * even)
    {
        return None;
    }
    Some(HolePattern::BoltCircle {
        holes: owned(holes),
        center: mean_location(holes),
        diameter: py::round_to(2.0 * r, 2),
    })
}

/// The circle through three 2D points, `None` when they are collinear (`_circumcircle`).
fn circumcircle(p0: (f64, f64), p1: (f64, f64), p2: (f64, f64)) -> Option<(f64, f64, f64)> {
    let ((ax, ay), (bx, by), (cx, cy)) = (p0, p1, p2);
    let d = 2.0 * (ax * (by - cy) + bx * (cy - ay) + cx * (ay - by));
    if d.abs() < 1e-9 {
        return None;
    }
    let (a2, b2, c2) = (ax * ax + ay * ay, bx * bx + by * by, cx * cx + cy * cy);
    let ux = (a2 * (by - cy) + b2 * (cy - ay) + c2 * (ay - by)) / d;
    let uy = (a2 * (cx - bx) + b2 * (ax - cx) + c2 * (bx - ax)) / d;
    Some((ux, uy, py::hypot(&[ax - ux, ay - uy])))
}

/// `py::round_to(x, 2)` without formatting. Away from a rounding tie `x * 100` (within
/// 1.2e-7 of the exact product below 1e9) rounds to the same integer `q` as the exact value,
/// and `q / 100.0` is the double nearest the decimal `q/100`, as parsing that decimal gives.
/// Anything near a tie, or too large, is formatted.
fn round2(x: f64) -> f64 {
    let y = x * 100.0;
    if y.abs() < 1e9 && ((y - y.floor()) - 0.5).abs() > 1e-6 {
        let fast = y.round() / 100.0;
        debug_assert_eq!(fast.to_bits(), py::round_to(x, 2).to_bits(), "{x}");
        return fast;
    }
    py::round_to(x, 2)
}

/// The points within *tol* of the circle *c*, *r*: `|hypot2(c, p) - r| <= tol`, in point
/// order. The squared distance decides a point unless it lies within a rounding margin of
/// the band's edges; the margin is far above the squares' rounding error, so only a point that
/// close needs the correctly rounded `hypot2`.
fn points_on_circle(c: (f64, f64), r: f64, tol: f64, pts: &[(f64, f64)], idx: &mut Vec<usize>) {
    idx.clear();
    let margin = 1e-9 * (1.0 + r.abs() + tol);
    let sq = |x: f64| x.max(0.0) * x.max(0.0);
    let (out_hi, in_hi) = (sq(r + tol + margin), sq(r + tol - margin));
    let (out_lo, in_lo) = (sq(r - tol - margin), sq(r - tol + margin));
    let fast = [r, tol, margin, out_hi].iter().all(|v| v.is_finite());
    for (m, &p) in pts.iter().enumerate() {
        let (dx, dy) = (p.0 - c.0, p.1 - c.1);
        let d2 = dx * dx + dy * dy;
        let hit = if fast && (d2 > out_hi || d2 < out_lo) {
            false
        } else if fast && d2 < in_hi && d2 > in_lo {
            true
        } else {
            (hypot2(c, p) - r).abs() <= tol
        };
        if hit {
            idx.push(m);
        }
    }
}

/// True only when [`as_bolt_circle`] would surely reject *pts* for a radius off the mean by
/// more than `pattern_tol`: plain sums and square roots stand in for the compensated ones, and
/// the bound is widened by a margin far above their rounding error, so a near-bound case is
/// left to `as_bolt_circle`.
fn radii_clearly_uneven(pts: &[(f64, f64)]) -> bool {
    let n = pts.len() as f64;
    let c = (
        pts.iter().map(|p| p.0).sum::<f64>() / n,
        pts.iter().map(|p| p.1).sum::<f64>() / n,
    );
    let radius = |p: &(f64, f64)| ((p.0 - c.0).powi(2) + (p.1 - c.1).powi(2)).sqrt();
    let r = pts.iter().map(radius).sum::<f64>() / n;
    let scale = pts.iter().fold(c.0.abs() + c.1.abs() + r, |s, p| {
        s.max(p.0.abs() + p.1.abs())
    });
    let margin = 1e-6 * (1.0 + scale);
    scale.is_finite()
        && pts
            .iter()
            .any(|p| (radius(p) - r).abs() > pattern_tol(r) + margin)
}

/// Every bolt circle in a group: each triple seeds a circle, the points on it are gathered and
/// kept if evenly populated (`_bolt_circle_candidates`). Indices are local to *pts*.
fn bolt_circle_candidates(
    members: &[&HoleRecord],
    pts: &[(f64, f64)],
) -> Vec<Candidate<HolePattern>> {
    let n = pts.len();
    let (mut out, mut seen) = (Vec::new(), std::collections::HashSet::<[u64; 3]>::new());
    let (mut idx, mut sub_pts) = (Vec::<usize>::new(), Vec::<(f64, f64)>::new());
    for i in 0..n {
        for j in i + 1..n {
            for k in j + 1..n {
                let Some((cx, cy, r)) = circumcircle(pts[i], pts[j], pts[k]) else {
                    continue;
                };
                if r < PATTERN_ABS_TOL {
                    continue;
                }
                let key = [round2(cx), round2(cy), round2(r)];
                // The rounded circle seen before, compared as `==` would: a set of bits with
                // -0.0 folded into 0.0. A NaN never equals a seen key, so it is never stored.
                if key.iter().all(|c| !c.is_nan()) && !seen.insert(key.map(|c| (c + 0.0).to_bits()))
                {
                    continue;
                }
                let tol = pattern_tol(r);
                points_on_circle((cx, cy), r, tol, pts, &mut idx);
                if idx.len() < 3 {
                    continue;
                }
                sub_pts.clear();
                sub_pts.extend(idx.iter().map(|&m| pts[m]));
                if radii_clearly_uneven(&sub_pts) {
                    continue;
                }
                let sub: Vec<&HoleRecord> = idx.iter().map(|&m| members[m]).collect();
                if let Some(p) = as_bolt_circle(&sub, &sub_pts) {
                    out.push((p, idx.clone()));
                }
            }
        }
    }
    out
}

/// Four holes at the corners of one proved rectangle (`_rectangular_hole_set`).
fn rectangular_hole_set(holes: &[&HoleRecord], pts: &[(f64, f64)]) -> Option<HolePattern> {
    if holes.len() != 4 || pts.len() != 4 {
        return None;
    }
    let span = pts
        .iter()
        .flat_map(|a| pts.iter().map(move |b| hypot2(*a, *b)))
        .fold(f64::NEG_INFINITY, f64::max);
    if span <= PATTERN_ABS_TOL {
        return None;
    }
    let tol = pattern_tol(span);
    let mid = |a: usize, b: usize| ((pts[a].0 + pts[b].0) / 2.0, (pts[a].1 + pts[b].1) / 2.0);
    [((0, 1), (2, 3)), ((0, 2), (1, 3)), ((0, 3), (1, 2))]
        .into_iter()
        .find(|&(f, s)| {
            hypot2(mid(f.0, f.1), mid(s.0, s.1)) <= tol
                && (hypot2(pts[f.0], pts[f.1]) - hypot2(pts[s.0], pts[s.1])).abs() <= tol
        })?;
    let c = (
        py::sum(pts.iter().map(|p| p.0)) / 4.0,
        py::sum(pts.iter().map(|p| p.1)) / 4.0,
    );
    let mut order: Vec<usize> = (0..4).collect();
    order.sort_by(|&a, &b| {
        let angle = |i: usize| (pts[i].1 - c.1).atan2(pts[i].0 - c.0);
        py::order(angle(a), angle(b))
    });
    let vectors: Vec<(f64, f64)> = (0..4)
        .map(|i| {
            (
                pts[order[(i + 1) % 4]].0 - pts[order[i]].0,
                pts[order[(i + 1) % 4]].1 - pts[order[i]].1,
            )
        })
        .collect();
    let lengths: Vec<f64> = vectors.iter().map(|v| py::hypot(&[v.0, v.1])).collect();
    let shortest = lengths.iter().copied().fold(f64::INFINITY, f64::min);
    if shortest <= tol
        || (lengths[0] - lengths[2]).abs() > tol
        || (lengths[1] - lengths[3]).abs() > tol
    {
        return None;
    }
    if (vectors[0].0 * vectors[1].0 + vectors[0].1 * vectors[1].1).abs() > tol * span {
        return None;
    }
    let long = if lengths[0] >= lengths[1] { 0 } else { 1 };
    let (width, height) = (lengths[long], lengths[1 - long]);
    let mut angle = py::modulo(vectors[long].1.atan2(vectors[long].0).to_degrees(), 180.0);
    if (width - height).abs() <= tol {
        angle = py::modulo(angle, 90.0);
    }
    let ordered: Vec<&HoleRecord> = order.iter().map(|&i| holes[i]).collect();
    Some(HolePattern::RectangularHoleSet {
        holes: owned(&ordered),
        center: mean_location(holes),
        width: py::round_to(width, 2),
        height: py::round_to(height, 2),
        angle: py::round_to(angle, 2),
    })
}

internal_entry! {
/// `recognise_hole_patterns`: the patterns among holes of one solid.
pub fn recognise_hole_patterns(holes: &[HoleRecord]) -> Vec<HolePattern> {
    patterns(holes, |_| None)
}
}

/// The patterns among a part's holes, each solid's apart (#737): a row or grid is drilled in one
/// body, and another body's equal holes in the same plane would break it up. A hole's solid is
/// its bore's (*face_solids*, by face), so two solids in one place keep their own patterns too.
pub(crate) fn per_solid(holes: &[HoleRecord], face_solids: &[Option<usize>]) -> Vec<HolePattern> {
    patterns(holes, |h| {
        h.bore_faces.first().and_then(|&f| face_solids[f])
    })
}

/// The patterns among the holes of each solid (*solid_of*) and specification.
fn patterns(
    holes: &[HoleRecord],
    solid_of: impl Fn(&HoleRecord) -> Option<usize>,
) -> Vec<HolePattern> {
    let mut groups: Vec<(Option<usize>, HoleSpec, Vec<&HoleRecord>)> = Vec::new();
    for h in holes {
        let (solid, spec) = (solid_of(h), HoleSpec::of(h));
        match groups.iter_mut().find(|g| g.0 == solid && g.1 == spec) {
            Some((_, _, members)) => members.push(h),
            None => groups.push((solid, spec, vec![h])),
        }
    }
    let mut patterns = Vec::new();
    for (_, spec, members) in groups {
        if members.len() < 3 {
            continue;
        }
        let (u, v) = plane_uv(spec.axis);
        let pts: Vec<(f64, f64)> = members
            .iter()
            .map(|h| {
                (
                    py::sum((0..3).map(|i| h.location[i] * u[i])),
                    py::sum((0..3).map(|i| h.location[i] * v[i])),
                )
            })
            .collect();
        let planes = opening_plane_clusters(&members, spec.axis);
        if planes.len() == 1
            && let Some(grid) = rect_grid(&members, &pts, hole_grid)
        {
            patterns.push(grid);
            continue;
        }
        let mut candidates: Vec<Candidate<HolePattern>> = Vec::new();
        for indices in &planes {
            if indices.len() < 3 {
                continue;
            }
            let plane_members: Vec<&HoleRecord> = indices.iter().map(|&i| members[i]).collect();
            let plane_points: Vec<(f64, f64)> = indices.iter().map(|&i| pts[i]).collect();
            if let Some(rectangle) = rectangular_hole_set(&plane_members, &plane_points) {
                candidates.push((rectangle, indices.clone()));
            }
            if let Some(grid) = rect_grid(&plane_members, &plane_points, hole_grid) {
                candidates.push((grid, indices.clone()));
            }
            for (pattern, local) in bolt_circle_candidates(&plane_members, &plane_points) {
                candidates.push((pattern, local.iter().map(|&l| indices[l]).collect()));
            }
        }
        let locations: Vec<V3> = members.iter().map(|m| *m.location).collect();
        candidates.extend(linear_array_candidates(&members, &locations, hole_linear));
        patterns.extend(super::pattern_geometry::allocate_candidates(
            candidates, &locations,
        ));
    }
    patterns
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #737: two solids each with a 2 x 3 grid keep it side by side, where the gap between the
    /// plates broke the six-column grid into rows, and in one place, where the holes doubled.
    #[test]
    fn each_solid_keeps_its_own_grid() {
        let template: HoleRecord = serde_json::from_value(serde_json::json!({
            "axis": [0.0, 0.0, 1.0], "location": [0.0, 0.0, 0.0], "diameter": 3.0, "depth": 2.0,
            "bottom": "through", "cbore": null, "spotface": null, "csink": null
        }))
        .unwrap();
        for shift in [37.0, 0.0] {
            // Hole i's bore is face i.
            let holes: Vec<HoleRecord> = (0..12)
                .map(|i| {
                    let (solid, col, row) = (i / 6, i % 3, i % 6 / 3);
                    let mut hole = template.clone();
                    hole.bore_faces = vec![i];
                    hole.location = [
                        10.0 * col as f64 + shift * solid as f64,
                        8.0 * row as f64,
                        0.0,
                    ]
                    .into();
                    hole
                })
                .collect();
            let face_solids: Vec<Option<usize>> = (0..12).map(|i| Some(i / 6)).collect();
            let patterns = per_solid(&holes, &face_solids);
            assert_eq!(patterns.len(), 2, "{shift}: {patterns:?}");
            for (solid, pattern) in patterns.iter().enumerate() {
                let HolePattern::RectGrid {
                    holes, rows, cols, ..
                } = pattern
                else {
                    panic!("{shift}: {pattern:?}");
                };
                assert_eq!(rows * cols, 6);
                assert!(holes.iter().all(|h| h.bore_faces[0] / 6 == solid));
            }
        }
    }

    /// #858: the same holes in another order are the same pattern and the same set.
    #[test]
    fn the_order_of_the_holes_changes_nothing() {
        let hole = |diameter: f64, location: V3| -> HoleRecord {
            serde_json::from_value(serde_json::json!({
                "axis": [0.0, 0.0, 1.0], "location": location, "diameter": diameter, "depth": 2.0,
                "bottom": "through", "cbore": null, "spotface": null, "csink": null
            }))
            .unwrap()
        };
        // Two rows whose openings lie 0.00015 mm apart. By a middle hole's distances they were two
        // planes, and two rows of three.
        let grid: Vec<HoleRecord> = (0..6)
            .map(|i| {
                let (col, row) = (f64::from(i % 3), f64::from(i / 3));
                hole(6.0, [50.0 * col, 20.0 * row, 1.5e-4 * row])
            })
            .collect();
        // Each diameter matches the next, the first not the last.
        let sizes = [9.99991, 9.99992, 9.99993].map(|d| hole(d, [0.0, 0.0, 0.0]));
        for first in 0..6 {
            let mut turned = grid.clone();
            turned.rotate_left(first);
            let found = recognise_hole_patterns(&turned);
            assert!(
                matches!(
                    &found[..],
                    [HolePattern::RectGrid {
                        rows: 3,
                        cols: 2,
                        ..
                    }]
                ),
                "hole {first} first: {found:?}"
            );
            let mut turned = sizes.to_vec();
            turned.rotate_left(first % 3);
            if first > 2 {
                turned.reverse();
            }
            assert_eq!(hole_sets(&turned, &Default::default()), [[0, 1, 2]]);
        }
    }

    #[test]
    fn clusters_are_bounded_not_chained() {
        let c = policy::cluster_coordinates(&[0.0, 0.4, 0.8, 1.2], 0.5);
        assert_eq!(c, vec![vec![0, 1], vec![2, 3]]);
    }

    /// #391: a staggered perforation is not a rectangular grid, so every triple of its holes
    /// seeds the bolt-circle search. 100 equal holes plus one 8-hole circle: the search took
    /// seconds in release before the fix (debug far longer) and well under one second after.
    /// `.config/nextest.toml` gives this test a time limit, so the slow search fails it.
    #[test]
    fn a_staggered_perforation_beside_a_bolt_circle_is_searched_quickly() {
        let template: HoleRecord = serde_json::from_value(serde_json::json!({
            "axis": [0.0, 0.0, 1.0], "location": [0.0, 0.0, 0.0], "diameter": 3.0, "depth": 2.0,
            "bottom": "through", "cbore": null, "spotface": null, "csink": null
        }))
        .unwrap();
        let at = |x: f64, y: f64| {
            let mut h = template.clone();
            h.location = [x, y, 0.0].into();
            h
        };
        let mut holes = Vec::new();
        for i in 0..10 {
            for j in 0..10 {
                let stagger = if i % 2 == 1 { 5.0 } else { 0.0 };
                holes.push(at(10.0 * j as f64 + stagger, 5.0 * 3f64.sqrt() * i as f64));
            }
        }
        for k in 0..8 {
            let a = TAU * k as f64 / 8.0;
            holes.push(at(-100.0 + 37.0 * a.cos(), -100.0 + 37.0 * a.sin()));
        }
        let patterns = recognise_hole_patterns(&holes);
        assert!(
            matches!(&patterns[..], [HolePattern::BoltCircle { holes, diameter, .. }]
                if holes.len() == 8 && *diameter == 74.0),
            "{patterns:?}"
        );
    }
}
