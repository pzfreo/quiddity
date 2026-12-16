//! Record-agnostic pattern geometry (`quiddity._pattern_geometry`): the collinearity, pitch and
//! lattice arithmetic hole, pocket and slot patterns share.
//!
//! Nothing here knows what a pattern record is: each caller passes a `make` that builds its own
//! record from the members and the measured geometry.
//! Members need only a world centre ([`Located`]).

use crate::kernel::geom::{self, V3, dominant_axis_preferring_z};
use crate::kernel::py;

const PATTERN_REL_TOL: f64 = 0.02;
pub(crate) const PATTERN_ABS_TOL: f64 = 0.1;

/// What a pattern member is to the geometry: its world centre.
pub(crate) trait Located {
    fn location(&self) -> V3;
}

/// A pattern candidate: the record and the (sorted) indices of the members it takes, local to
/// the points it was found among.
pub(crate) type Candidate<R> = (R, Vec<usize>);

/// Allocate largest patterns first by member count, then geometric span. Different equally
/// supported member sets sharing a member
/// establish no unique partition, so all those competing readings refuse. The same member set
/// keeps the caller's explicit classification precedence (rectangle before circle, for example).
/// Refused members cannot reappear in a smaller fallback selected by input order.
pub(crate) fn allocate_candidates<R, const D: usize>(
    mut candidates: Vec<Candidate<R>>,
    points: &[[f64; D]],
) -> Vec<R> {
    for (_, members) in &mut candidates {
        members.sort_unstable();
        members.dedup();
    }
    let span = |members: &[usize]| {
        members
            .iter()
            .flat_map(|&i| {
                members
                    .iter()
                    .map(move |&j| py::dist(&points[i], &points[j]))
            })
            .fold(0_f64, f64::max)
    };
    let mut candidates: Vec<_> = candidates
        .into_iter()
        .map(|candidate| {
            let reach = span(&candidate.1);
            (candidate, reach)
        })
        .collect();
    candidates.sort_by(|a, b| {
        b.0.1
            .len()
            .cmp(&a.0.1.len())
            .then_with(|| py::order(b.1, a.1))
    });
    let mut used = Vec::new();
    let mut out = Vec::new();
    let mut accepted = Vec::new();
    while !candidates.is_empty() {
        let size = candidates[0].0.1.len();
        let reach = candidates[0].1;
        let end = candidates
            .iter()
            .position(|(c, span)| c.1.len() != size || reach - span > geom::COORD_FLOOR)
            .unwrap_or(candidates.len());
        let group: Vec<_> = candidates
            .drain(..end)
            .map(|(candidate, _)| candidate)
            .filter(|(_, idx)| !idx.iter().any(|i| used.contains(i)))
            .collect();
        for (n, (_, idx)) in group.iter().enumerate() {
            let ambiguous = group
                .iter()
                .any(|(_, other)| idx != other && idx.iter().any(|i| other.contains(i)));
            let duplicate = group[..n].iter().any(|(_, other)| idx == other);
            if !ambiguous && !duplicate {
                out.push(n);
            }
        }
        let selected = std::mem::take(&mut out);
        // Keep ownership of records while remembering both accepted and ambiguous members.
        let mut records = Vec::new();
        for (n, (record, idx)) in group.into_iter().enumerate() {
            used.extend(idx);
            if selected.contains(&n) {
                records.push(record);
            }
        }
        // See the accumulator below: batch-local indices never escape this loop.
        accepted.extend(records);
    }
    accepted
}

/// `_pattern_tol`: what two pattern members' spacings may differ by.
pub(crate) fn pattern_tol(nominal: f64) -> f64 {
    PATTERN_REL_TOL * nominal + PATTERN_ABS_TOL
}

/// Two orthonormal vectors spanning the plane perpendicular to *axis*: the dominant axis's
/// canonical in-plane basis, Gram-Schmidt'd against the actual axis (`_plane_uv`). `(0, 0, -1)`
/// and `(0, 0, 1)` give the same pair: a pattern's axis is published as a letter.
pub(crate) fn plane_uv(axis: V3) -> (V3, V3) {
    let a = py::unit(axis).expect("a pattern axis is a unit vector");
    let (u0, v0) = match dominant_axis_preferring_z(a) {
        0 => ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
        1 => ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
        _ => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
    };
    let project_out = |w: V3, dirs: &[V3]| {
        let mut w = w;
        for d in dirs {
            w = geom::sub(w, geom::scale(*d, py::dot(&w, d)));
        }
        py::unit(w).expect("a seed basis is never parallel to its own axis")
    };
    let u = project_out(u0, &[a]);
    (u, project_out(v0, &[a, u]))
}

fn sub<const D: usize>(a: [f64; D], b: [f64; D]) -> [f64; D] {
    std::array::from_fn(|i| a[i] - b[i])
}

/// Distance along and perpendicular to a directed line (`_line_position`).
fn line_position<const D: usize>(
    point: [f64; D],
    origin: [f64; D],
    direction: [f64; D],
) -> (f64, f64) {
    let rel = sub(point, origin);
    let along = py::dot(&rel, &direction);
    let perpendicular: [f64; D] = std::array::from_fn(|i| rel[i] - along * direction[i]);
    (along, py::hypot(&perpendicular))
}

/// A linear array when the points are collinear at constant pitch (`_as_linear_array`): *make*
/// gets the members ordered along the array, the pitch and the world direction first to last.
fn as_linear_array<M: Located, R, const D: usize>(
    members: &[&M],
    pts: &[[f64; D]],
    make: &impl Fn(Vec<&M>, f64, V3) -> R,
) -> Option<R> {
    let n = pts.len();
    // The farthest-apart pair are the ends, whatever the row's orientation.
    let mut best = (0, 1);
    for i in 0..n {
        for j in i + 1..n {
            if py::dist(&pts[i], &pts[j]) > py::dist(&pts[best.0], &pts[best.1]) {
                best = (i, j);
            }
        }
    }
    let (first, last) = (pts[best.0], pts[best.1]);
    let span = py::dist(&last, &first);
    if span < PATTERN_ABS_TOL {
        return None;
    }
    let direction = sub(last, first).map(|c| c / span);
    // Off-line tolerance scales with the pitch, not the span.
    let line_tol = pattern_tol(span / (n - 1) as f64);
    let mut projections = Vec::with_capacity(n);
    for p in pts {
        let (along, perpendicular) = line_position(*p, first, direction);
        if perpendicular > line_tol {
            return None;
        }
        projections.push(along);
    }
    let mut ts = projections.clone();
    ts.sort_by(|a, b| py::order(*a, *b));
    let pitch = span / (n - 1) as f64;
    if ts
        .windows(2)
        .any(|w| (w[1] - w[0] - pitch).abs() > pattern_tol(pitch))
    {
        return None;
    }
    let mut ordered: Vec<(f64, &M)> = projections
        .into_iter()
        .zip(members.iter().copied())
        .collect();
    ordered.sort_by(|a, b| py::order(a.0, b.0));
    let d = geom::sub(
        ordered[ordered.len() - 1].1.location(),
        ordered[0].1.location(),
    );
    let norm = py::hypot(&d);
    Some(make(
        ordered.into_iter().map(|(_, m)| m).collect(),
        py::round_to(pitch, 2),
        d.map(|c| py::without_negative_zero(c / norm)),
    ))
}

/// Every maximal constant-pitch collinear run of three or more (`_linear_array_candidates`):
/// each pair seeds a line, the points on it are sorted along it and split where the pitch
/// breaks. Indices are local to *pts*.
pub(crate) fn linear_array_candidates<M: Located, R, const D: usize>(
    members: &[&M],
    pts: &[[f64; D]],
    make: impl Fn(Vec<&M>, f64, V3) -> R,
) -> Vec<Candidate<R>> {
    let (n, p0, mut r) = (pts.len(), pts.first().copied().unwrap_or([0.0; D]), 0.0f64);
    let finite = pts.iter().all(|p| {
        let d = 2.0 * py::dist(p, &p0);
        r = r.max(d);
        p.iter().all(|c| c.is_finite()) && d.is_finite()
    });
    let cert = |s: &([f64; D], Vec<bool>, [f64; 5]), (i, j), d: [f64; D], tol: f64| {
        let [p_in, p_out, g0, g1, sl] = s.2;
        let delta = (0..D).map(|k| (d[k] - s.0[k]).powi(2)).sum::<f64>().sqrt();
        let err = (D as f64) * 1e-9 * (1.0 + r + tol);
        let shift = 2.0 * r * delta + p_in + err;
        let eta = |g| (g + 2.0 * p_in) * delta + err;
        let ok_p = p_in + shift < tol && p_out * (1.0 - delta) - shift > tol;
        let ok_g = tol.is_finite() && delta < 0.1 && g0 > eta(g0) && 2.05 * eta(g1) < sl;
        s.1[i] && s.1[j] && ok_p && ok_g
    };
    let (mut out, mut seen) = (Vec::new(), std::collections::HashSet::<Vec<usize>>::new());
    let (mut scans, mut positions) = (Vec::new(), Vec::with_capacity(n));
    for i in 0..n {
        for j in i + 1..n {
            let span = py::dist(&pts[j], &pts[i]);
            if span < PATTERN_ABS_TOL {
                continue;
            }
            let direction = sub(pts[j], pts[i]).map(|c| c / span);
            let tol = pattern_tol(span);
            if finite && scans.iter().any(|s| cert(s, (i, j), direction, tol)) {
                continue;
            }
            positions.clear();
            let (mut in_max, mut out_min) = (0.0f64, f64::INFINITY);
            for (m, &pt) in pts.iter().enumerate() {
                #[cfg(test)]
                tests::POINT_PROJECTIONS.set(tests::POINT_PROJECTIONS.get() + 1);
                let (along, perp) = line_position(pt, pts[i], direction);
                positions.extend((perp <= tol).then_some((m, along)));
                in_max = in_max.max(if perp <= tol { perp } else { 0.0 });
                out_min = out_min.min(if perp <= tol { f64::INFINITY } else { perp });
            }
            if positions.len() < 3 {
                continue;
            }
            positions.sort_by(|a, b| py::order(a.1, b.1));
            let order: Vec<usize> = positions.iter().map(|p| p.0).collect();
            let ts: Vec<f64> = positions.iter().map(|p| p.1).collect();
            let mut min_slack = f64::INFINITY;
            let mut a = 0;
            while a + 2 < order.len() {
                let pitch = ts[a + 1] - ts[a];
                let ptol = pattern_tol(pitch);
                let mut b = a + 1;
                while b + 1 < order.len() && {
                    let d = ((ts[b + 1] - ts[b]) - pitch).abs();
                    min_slack = min_slack.min((ptol - d).abs());
                    d <= ptol
                } {
                    b += 1;
                }
                let run = &order[a..=b];
                let mut run_key = run.to_vec();
                run_key.sort_unstable();
                if run.len() >= 3 && seen.insert(run_key.clone()) {
                    let sub: Vec<&M> = run.iter().map(|&m| members[m]).collect();
                    let sub_pts: Vec<[f64; D]> = run.iter().map(|&m| pts[m]).collect();
                    if let Some(p) = as_linear_array(&sub, &sub_pts, &make) {
                        out.push((p, run_key));
                    }
                }
                // A broken pitch starts the next run at the break.
                a = b;
            }
            let (mut g0, mut g1) = (f64::INFINITY, 0.0f64);
            ts.windows(2)
                .for_each(|w| (g0, g1) = (g0.min(w[1] - w[0]), g1.max(w[1] - w[0])));
            let ok = r < 1e100 && g0 > 0.0 && min_slack > 0.0 && min_slack.is_finite();
            if finite && ok && scans.len() < 128 {
                let mut on = vec![false; n];
                order.iter().for_each(|&m| on[m] = true);
                scans.push((direction, on, [in_max, out_min, g0, g1, min_slack]));
            }
        }
    }
    out
}

/// The members' mean world centre.
pub(crate) fn mean_location<M: Located>(members: &[&M]) -> V3 {
    let n = members.len() as f64;
    [0, 1, 2].map(|i| py::sum(members.iter().map(|m| m.location()[i])) / n)
}

/// A fully populated N×M lattice of the whole group (`_rect_grid`); 2×2 is a rectangle, not a
/// grid. The shortest pairwise vector is the first basis, along which the columns run; *make*
/// gets `(members, rows, cols, row_pitch, col_pitch, angle, center)`, the angle the column
/// direction's modulo 180°.
pub(crate) fn rect_grid<M: Located, R>(
    members: &[&M],
    pts: &[(f64, f64)],
    make: impl FnOnce(&[&M], usize, usize, f64, f64, f64, V3) -> R,
) -> Option<R> {
    let n = pts.len();
    if n < 6 {
        return None;
    }
    let mut diffs: Vec<(f64, f64, f64)> = Vec::new();
    for i in 0..n {
        for j in 0..n {
            if i == j {
                continue;
            }
            let (dx, dy) = (pts[j].0 - pts[i].0, pts[j].1 - pts[i].1);
            let length = py::hypot(&[dx, dy]);
            if length > PATTERN_ABS_TOL {
                diffs.push((length, dx, dy));
            }
        }
    }
    if diffs.is_empty() {
        return None;
    }
    diffs.sort_by(|a, b| py::tuple_order(&[a.0, a.1, a.2], &[b.0, b.1, b.2]));
    let shortest = diffs[0].0;
    // Equal pitches may offer two bases. The longer populated row establishes the columns;
    // a coordinate-lexicographic vector must not interchange row/column measurements.
    let mut best: Option<(usize, usize, f64, f64, f64)> = None;
    let mut bases: Vec<(f64, f64)> = Vec::new();
    for &(l1, b1x, b1y) in diffs
        .iter()
        .take_while(|d| d.0 - shortest <= geom::COORD_FLOOR)
    {
        let u1 = (b1x / l1, b1y / l1);
        // Repeated shortest edges describe the same unordered direction. Try that basis
        // once, rather than rescanning all O(n²) differences for each of O(n) copies.
        if bases
            .iter()
            .any(|&(x, y)| (x * u1.1 - y * u1.0).abs() * l1 <= geom::COORD_FLOOR)
        {
            continue;
        }
        bases.push(u1);
        let Some(&(l2, b2x, b2y)) = diffs
            .iter()
            .find(|(l, dx, dy)| ((dx * u1.0 + dy * u1.1) / l).abs() < 0.2)
        else {
            continue;
        };
        let u2 = (b2x / l2, b2y / l2);
        let a0 = pts
            .iter()
            .map(|p| p.0 * u1.0 + p.1 * u1.1)
            .fold(f64::INFINITY, f64::min);
        let b0 = pts
            .iter()
            .map(|p| p.0 * u2.0 + p.1 * u2.1)
            .fold(f64::INFINITY, f64::min);
        let mut cells = Vec::with_capacity(n);
        let mut valid = true;
        for p in pts {
            let (da, db) = (p.0 * u1.0 + p.1 * u1.1 - a0, p.0 * u2.0 + p.1 * u2.1 - b0);
            let (ci, cj) = ((da / l1).round_ties_even(), (db / l2).round_ties_even());
            if (da - ci * l1).abs() > pattern_tol(l1) || (db - cj * l2).abs() > pattern_tol(l2) {
                valid = false;
                break;
            }
            cells.push((ci as i64, cj as i64));
        }
        if !valid {
            continue;
        }
        let mut distinct = cells.clone();
        distinct.sort_unstable();
        distinct.dedup();
        if distinct.len() != n {
            continue;
        }
        let cols = (cells.iter().map(|c| c.0).max().unwrap() + 1) as usize;
        let rows = (cells.iter().map(|c| c.1).max().unwrap() + 1) as usize;
        if rows < 2 || cols < 2 || rows.max(cols) < 3 || rows * cols != n {
            continue;
        }
        let candidate = (
            rows,
            cols,
            py::round_to(l2, 2),
            py::round_to(l1, 2),
            py::round_to(py::modulo(u1.1.atan2(u1.0).to_degrees(), 180.), 2),
        );
        let rank = |c: &(usize, usize, f64, f64, f64)| [c.1 as f64, c.0 as f64, c.2, c.3];
        if best.as_ref().is_none_or(|old| {
            let order = py::tuple_order(&rank(&candidate), &rank(old));
            order.is_gt()
        }) {
            best = Some(candidate);
        }
    }
    let (rows, cols, row_pitch, col_pitch, angle) = best?;
    Some(make(
        members,
        rows,
        cols,
        row_pitch,
        col_pitch,
        angle,
        mean_location(members),
    ))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    thread_local! {
        pub(super) static POINT_PROJECTIONS: Cell<usize> = const { Cell::new(0) };
    }

    #[derive(Debug, PartialEq)]
    struct Pt(usize, V3);
    impl Located for Pt {
        fn location(&self) -> V3 {
            self.1
        }
    }

    type RawRec = (Vec<usize>, u64, [u64; 3]);

    fn naive_linear<const D: usize>(members: &[&Pt], pts: &[[f64; D]]) -> Vec<Candidate<RawRec>> {
        let make = |ms: Vec<&Pt>, p: f64, d: V3| {
            (
                ms.into_iter().map(|m| m.0).collect(),
                p.to_bits(),
                d.map(f64::to_bits),
            )
        };
        let n = pts.len();
        let (mut out, mut seen) = (Vec::new(), Vec::<Vec<usize>>::new());
        for i in 0..n {
            for j in i + 1..n {
                let span = py::dist(&pts[j], &pts[i]);
                if span < PATTERN_ABS_TOL {
                    continue;
                }
                let dir = sub(pts[j], pts[i]).map(|c| c / span);
                let tol = pattern_tol(span);
                let mut pos: Vec<(usize, f64)> = (0..n)
                    .filter_map(|m| {
                        let (a, p) = line_position(pts[m], pts[i], dir);
                        (p <= tol).then_some((m, a))
                    })
                    .collect();
                pos.sort_by(|a, b| py::order(a.1, b.1));
                let mut a = 0;
                while a + 2 < pos.len() {
                    let pitch = pos[a + 1].1 - pos[a].1;
                    let mut b = a + 1;
                    while b + 1 < pos.len()
                        && ((pos[b + 1].1 - pos[b].1) - pitch).abs() <= pattern_tol(pitch)
                    {
                        b += 1;
                    }
                    let mut key: Vec<usize> = pos[a..=b].iter().map(|p| p.0).collect();
                    key.sort_unstable();
                    if key.len() >= 3 && !seen.contains(&key) {
                        seen.push(key.clone());
                        let sub_m: Vec<&Pt> = pos[a..=b].iter().map(|p| members[p.0]).collect();
                        let sub_p: Vec<[f64; D]> = pos[a..=b].iter().map(|p| pts[p.0]).collect();
                        if let Some(r) = as_linear_array(&sub_m, &sub_p, &make) {
                            out.push((r, key));
                        }
                    }
                    a = b;
                }
            }
        }
        out
    }

    #[test]
    fn linear_candidates_skip_certified_rescanning_and_keep_awkward_ties() {
        let make = |ms: Vec<&Pt>, p: f64, d: V3| {
            (
                ms.into_iter().map(|m| m.0).collect(),
                p.to_bits(),
                d.map(f64::to_bits),
            )
        };
        let check = |ps: &[V3]| {
            let items: Vec<Pt> = (0..ps.len()).map(|i| Pt(i, ps[i])).collect();
            let refs: Vec<&Pt> = items.iter().collect();
            let got = linear_array_candidates(&refs, ps, make);
            assert_eq!(got, naive_linear(&refs, ps));
        };
        let row: Vec<V3> = (0..64)
            .map(|k| [8.0 * k as f64, 6.0 * k as f64, 3.0].map(|c| py::quantise(c, 11)))
            .collect();
        POINT_PROJECTIONS.set(0);
        check(&row);
        let projections = POINT_PROJECTIONS.get();
        assert!(projections <= 256, "point projections = {projections}");

        // Broken reverse pitch, duplicates, near-tolerance bend and crossing tied-span rows.
        check(&[
            [40.0, 0.0, 0.0],
            [30.25, 0.0, 0.0],
            [20.0, 0.0, 0.0],
            [20.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [10.04, 0.0, 0.0],
            [0.0, 0.0, 0.0],
            [0.0, 10.0, 0.0],
            [0.0, 20.0, 0.0],
            [0.0, 50.0, 0.0],
            [10.0, 50.24, 0.0],
            [20.0, 50.0, 0.0],
            [30.0, 50.0, 0.0],
        ]);

        let far = [
            [0.0, 1e200],
            [0.0, 0.0],
            [10.0, 0.0],
            [20.0, 0.0096],
            [10000.0, 5.0],
            [10010.0, 5.255],
            [10020.0, 5.01],
            [10005.0, 5.46],
        ];
        let f_items: Vec<Pt> = (0..8).map(|i| Pt(i, [far[i][0], far[i][1], 0.0])).collect();
        let f_refs: Vec<&Pt> = f_items.iter().collect();
        let got_far = linear_array_candidates(&f_refs, &far, make);
        assert_eq!(got_far, naive_linear(&f_refs, &far));
        assert_eq!(
            [&got_far[0].1[..], &got_far[1].1[..]],
            [&[1, 2, 3][..], &[4, 5, 6][..]]
        );
    }

    #[test]
    fn plane_uv_is_orthonormal_and_canonical_on_principal_axes() {
        assert_eq!(
            plane_uv([0.0, 0.0, -1.0]),
            ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0])
        );
        let (u, v) = plane_uv([0.3, 0.1, 0.9]);
        let a = geom::unit([0.3, 0.1, 0.9]).unwrap();
        assert!(
            geom::dot(u, a).abs() < 1e-15
                && geom::dot(v, a).abs() < 1e-15
                && geom::dot(u, v).abs() < 1e-15
        );
    }
}
