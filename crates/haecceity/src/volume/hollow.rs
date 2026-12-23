//! A probe that fills an opening cut through a curved face: the untrimmed surface runs through
//! it, but the face has its hole there. [`reach`](super::reach) cannot settle such a face, whose
//! boundary lies on the probe's own walls.
//!
//! Where no edge of the face comes into the drawn-in probe, each connected piece of the surface
//! inside is wholly on the face or wholly off it. The surface is cut into patches, and every
//! patch inside is tied to one whose middle is off the face and clear of the boundary: a patch
//! wholly inside through any side it shares, one that the probe's walls cut through the sides
//! that all its inside points reach by moving away from those walls.
use super::reach::{Hull, Net, boundary_slack, half, meets, pieces, transpose};
use super::*;
use geom::{dot, norm, scale};

/// Patches one question may look at, and halvings of one edge.
const MAX_PATCHES: usize = 4096;
const MAX_HALVINGS: u32 = 12;

struct Patch {
    /// Bézier points of a spline's patch; none for an analytic surface.
    net: Option<Net>,
    u: Span,
    v: Span,
    trim: Vec<u32>,
    /// Shown to have no point of the face inside the drawn-in probe.
    off: bool,
}

/// One wall of the probe over a patch, as f = (distance past the drawn-in wall), positive
/// outside: its range, and those of its slopes along u and along v, per width of the patch.
struct Wall {
    f: Span,
    slope: [Span; 2],
}

/// Whether no point of *face* lies inside the drawn-in hull, though its surface does.
pub(super) fn hollow(part: &crate::Part, face: usize, hull: &Hull, inset: f64) -> bool {
    edges_clear(part, face, hull, inset)
        && (settled(part, face, hull, inset) || {
            // A thin probe across the mouth can cut off less of the surface than its boundary
            // is known to. What holds beyond a wall that no edge needs holds within it.
            let mut wide = hull.clone();
            for (at, high) in hull.walls_by_width() {
                let kept = wide.open(at, high);
                if !edges_clear(part, face, &wide, inset) {
                    wide.restore(at, kept);
                }
            }
            settled(part, face, &wide, inset)
        })
}

/// Whether every piece of the surface inside a hull no edge comes into is off the face.
fn settled(part: &crate::Part, face: usize, hull: &Hull, inset: f64) -> bool {
    let surface = &part.faces[face].surface;
    let (Some(domain), Some(loops)) = (part.classification_domain(face), part.uv_loops(face))
    else {
        return false;
    };
    let mut segments = Vec::new();
    for lp in loops {
        segments.extend(lp.points.windows(2).map(|w| [w[0], w[1]]));
        if let (Some(&a), Some(&b)) = (lp.points.last(), lp.points.first())
            && a != b
        {
            segments.push([a, b]);
        }
    }
    let boundary = boundary_slack(part, face);
    let all: Vec<u32> = (0..segments.len() as u32).collect();
    let Some((mut patches, limits, turns)) = cover(part, face, hull, inset, &all) else {
        return false;
    };
    let mut looked = 0;
    let mut fresh = 0;
    loop {
        // Look at the patches not seen yet: outside ones go, a clear middle settles others.
        let mut walls: Vec<Vec<Wall>> = Vec::new();
        let mut kept: Vec<Patch> = Vec::new();
        for (at, mut patch) in patches.into_iter().enumerate() {
            let middle = (0.5 * (patch.u.0 + patch.u.1), 0.5 * (patch.v.0 + patch.v.1));
            let cut = if patch.off {
                Vec::new()
            } else {
                let Some(cut) = walls_over(surface, &patch, hull, inset) else {
                    continue;
                };
                cut
            };
            if at >= fresh {
                looked += 1;
                if looked > MAX_PATCHES {
                    return false;
                }
                let (su, sv) = surface.partials(middle.0, middle.1);
                let slack = |d: V3| boundary / norm(d).max(1e-300);
                let (eu, ev) = (slack(su), slack(sv));
                patch.trim.retain(|&i| {
                    meets(
                        segments[i as usize],
                        (
                            (patch.u.0 - eu, patch.u.1 + eu),
                            (patch.v.0 - ev, patch.v.1 + ev),
                        ),
                        surface.periodic(),
                    )
                });
                if patch.trim.is_empty() {
                    // Wholly on the face or wholly off it. One on the face can still pass the
                    // probe by, round a corner of it.
                    if !domain.contains(middle.0, middle.1) {
                        patch.off = true;
                    } else if hull.holds(surface.value(middle.0, middle.1), inset) {
                        return false;
                    }
                }
            }
            kept.push(patch);
            walls.push(cut);
        }
        // Tie the others to settled neighbours, until nothing changes.
        loop {
            let tied: Vec<usize> = (0..kept.len())
                .filter(|&i| {
                    !kept[i].off
                        && if walls[i].is_empty() {
                            SIDES.iter().any(|&s| {
                                let mut near = beside(&kept, i, s, turns);
                                near.any(|j| kept[j].off)
                            })
                        } else {
                            ways_in(&walls[i]).any(|sides| {
                                sides.iter().all(|&s| {
                                    inner_side(&kept[i], s, limits)
                                        && beside(&kept, i, s, turns).all(|j| kept[j].off)
                                })
                            })
                        }
                })
                .collect();
            if tied.is_empty() {
                break;
            }
            tied.iter().for_each(|&i| kept[i].off = true);
        }
        if kept.iter().all(|p| p.off) {
            return true;
        }
        let (settled, open): (Vec<Patch>, Vec<Patch>) = kept.into_iter().partition(|p| p.off);
        patches = settled;
        fresh = patches.len();
        for p in open {
            patches.extend(halves(surface, &p));
        }
    }
}

/// The furthest an edge may lie from the surface for the proof to stand, unless the file
/// declares less.
const MAX_STRAY: f64 = 0.01;

/// Whether every edge of *face* certainly stays out of the drawn-in hull, by its own curve.
/// How far it lies from the surface only blurs where the face ends on it: the patches that
/// decide keep that much further away ([`boundary_slack`]), so "empty" leaves open a strip of
/// surface that wide along the wall.
fn edges_clear(part: &crate::Part, face: usize, hull: &Hull, inset: f64) -> bool {
    let most = part.file_uncertainty().unwrap_or(MAX_STRAY).min(MAX_STRAY);
    let vertices = part.faces[face].loops.iter().filter_map(|lp| lp.vertex);
    let clear = |range: Extent<'_>, inset: f64| hull.misses(range, None, inset);
    vertices.into_iter().all(|p| {
        let at = |n: V3| (dot(p, n), dot(p, n));
        clear(&at, inset)
    }) && part.edge_deviation(face).iter().all(|&(e, stray)| {
        let edge = &part.edges[e];
        if stray > most.max(COORD_FLOOR) {
            return false;
        }
        let whole = part.edge_interval(e);
        let mut spans: Vec<(Span, u32)> = match &edge.curve {
            Curve::Nurbs(c) => {
                let (lo, hi) = (whole.0.min(whole.1), whole.0.max(whole.1));
                let mut at = vec![lo, hi];
                at.extend(c.breaks().into_iter().filter(|&t| lo < t && t < hi));
                at.sort_by(f64::total_cmp);
                let (a, b) = c.domain();
                if lo < a || hi > b {
                    return false;
                }
                at.windows(2).map(|w| ((w[0], w[1]), 0)).collect()
            }
            _ => vec![(whole, 0)],
        };
        while let Some(((a, b), depth)) = spans.pop() {
            let out = match &edge.curve {
                Curve::Line { .. } => {
                    let ends = [edge.start, edge.end];
                    clear(&|n| spread(ends.iter().map(|&p| dot(p, n))), inset)
                }
                Curve::Nurbs(c) => {
                    let poles: Vec<V3> = c
                        .bezier_on(a, b)
                        .iter()
                        .map(|h| [0, 1, 2].map(|k| h[k] / h[3]))
                        .collect();
                    clear(&|n| spread(poles.iter().map(|&p| dot(p, n))), inset)
                }
                Curve::Circle { frame, radius } => arc_out(
                    (edge.curve.value(a), edge.curve.value(b)),
                    (scale(frame.x, *radius), scale(frame.y, *radius)),
                    b - a,
                    &|range| clear(range, inset),
                ),
                Curve::Ellipse {
                    frame,
                    major,
                    minor,
                } => arc_out(
                    (edge.curve.value(a), edge.curve.value(b)),
                    (scale(frame.x, *major), scale(frame.y, *minor)),
                    b - a,
                    &|range| clear(range, inset),
                ),
            };
            if !out {
                if depth == MAX_HALVINGS || matches!(edge.curve, Curve::Line { .. }) {
                    return false;
                }
                let m = 0.5 * (a + b);
                spans.extend([((a, m), depth + 1), ((m, b), depth + 1)]);
            }
        }
        true
    })
}

/// A shape by the range it spans along a direction.
type Extent<'a> = &'a dyn Fn(V3) -> Span;

/// An arc c + u cos t + v sin t strays from its chord, along a direction, by no more than its
/// swing along it times 1 - cos of half its angle.
fn arc_out(
    (p, q): (V3, V3),
    (u, v): (V3, V3),
    angle: f64,
    clear: &dyn Fn(Extent<'_>) -> bool,
) -> bool {
    let bow = 1. - (0.5 * angle).abs().min(PI).cos();
    clear(&|n| {
        let (lo, hi) = spread([dot(p, n), dot(q, n)].into_iter());
        let sag = dot(u, n).hypot(dot(v, n)) * bow;
        (lo - sag, hi + sag)
    })
}

fn spread(values: impl Iterator<Item = f64>) -> Span {
    values.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| {
        (a.min(x), b.max(x))
    })
}

/// The first patches, the parameters' limits (none where a parameter closes), and its turns.
type Cover = (Vec<Patch>, [Option<Span>; 2], [f64; 2]);

/// Patches that hold every point of the surface inside the probe and near the face.
fn cover(part: &crate::Part, face: usize, hull: &Hull, inset: f64, trim: &[u32]) -> Option<Cover> {
    let surface = &part.faces[face].surface;
    let patch = |net, u, v| Patch {
        net,
        u,
        v,
        trim: trim.to_vec(),
        off: false,
    };
    if let Surface::Freeform { surface: s, .. } = surface {
        let (u0, u1, v0, v1) = s.domain();
        let first = pieces(s, hull, inset)
            .into_iter()
            .map(|(net, u, v)| patch(Some(net), u, v))
            .collect();
        return Some((first, [Some((u0, u1)), Some((v0, v1))], [0.; 2]));
    }
    // Past the face's own ends the surface goes on: a piece that narrows to a point there still
    // has something beyond to be tied to.
    let (.., v0, v1) = part.uv_bounds(face)?;
    let (v, limit, turn) = match *surface {
        Surface::Torus { .. } => ((0., TAU), None, TAU),
        Surface::Cone {
            radius, semi_angle, ..
        } => {
            let more = 0.5 * (v1 - v0);
            let (mut lo, mut hi) = (v0 - more, v1 + more);
            // Not through the apex.
            let apex = -radius / semi_angle.sin();
            if apex <= v0 {
                lo = lo.max(apex);
            } else if apex >= v1 {
                hi = hi.min(apex);
            } else {
                return None;
            }
            ((lo, hi), Some((lo, hi)), 0.)
        }
        _ => return None,
    };
    let quarter = 0.25 * TAU;
    let first = (0..4)
        .flat_map(|i| (0..4).map(move |j| (f64::from(i), f64::from(j))))
        .map(|(i, j)| {
            let step = 0.25 * (v.1 - v.0);
            patch(
                None,
                (i * quarter, (i + 1.) * quarter),
                (v.0 + j * step, v.0 + (j + 1.) * step),
            )
        })
        .collect();
    Some((first, [None, limit], [TAU, turn]))
}

/// The walls that cut the patch; `None` when it lies outside one of them.
fn walls_over(surface: &Surface, patch: &Patch, hull: &Hull, inset: f64) -> Option<Vec<Wall>> {
    let (a, b) = (0.5 * (patch.u.1 - patch.u.0), 0.5 * (patch.v.1 - patch.v.0));
    let middle = (0.5 * (patch.u.0 + patch.u.1), 0.5 * (patch.v.0 + patch.v.1));
    let flat = patch.net.is_none().then(|| {
        let (su, sv) = surface.partials(middle.0, middle.1);
        (
            surface.value(middle.0, middle.1),
            su,
            sv,
            seconds(surface, patch.v),
        )
    });
    let mut walls = Vec::new();
    for &(n, lo, hi) in hull.slabs() {
        for (n, c) in [(n, hi - inset), (scale(n, -1.), -(lo + inset))] {
            let wall = match (&patch.net, &flat) {
                (Some(net), _) => {
                    // f times the weight, a Bézier form of its own, has f's sign.
                    let f: Vec<Vec<f64>> = net
                        .iter()
                        .map(|r| {
                            r.iter()
                                .map(|h| dot([h[0], h[1], h[2]], n) - c * h[3])
                                .collect()
                        })
                        .collect();
                    let along = |rows: &[Vec<f64>]| {
                        let degree = (rows[0].len() - 1) as f64;
                        spread(
                            rows.iter()
                                .flat_map(|r| r.windows(2))
                                .map(|w| degree * (w[1] - w[0])),
                        )
                    };
                    Wall {
                        f: spread(f.iter().flatten().copied()),
                        slope: [along(&transpose(&f)), along(&f)],
                    }
                }
                (None, Some((p, su, sv, [uu, uv, vv]))) => {
                    let (at, gu, gv) = (dot(*p, n) - c, dot(*su, n), dot(*sv, n));
                    let reach = gu.abs() * a
                        + gv.abs() * b
                        + 0.5 * (uu * a * a + 2. * uv * a * b + vv * b * b);
                    let (ru, rv) = (uu * a + uv * b, uv * a + vv * b);
                    Wall {
                        f: (at - reach, at + reach),
                        slope: [
                            (2. * a * (gu - ru), 2. * a * (gu + ru)),
                            (2. * b * (gv - rv), 2. * b * (gv + rv)),
                        ],
                    }
                }
                _ => return Some(Vec::new()),
            };
            if wall.f.0 >= 0. {
                return None;
            }
            if wall.f.1 >= 0. || wall.f.1.is_nan() {
                walls.push(wall);
            }
        }
    }
    Some(walls)
}

/// Bounds on the second derivatives of a cone or torus over a range of v.
fn seconds(surface: &Surface, v: Span) -> [f64; 3] {
    match *surface {
        Surface::Torus { major, minor, .. } => [major + minor, minor, minor],
        Surface::Cone {
            radius, semi_angle, ..
        } => {
            let s = semi_angle.sin();
            let r = |v: f64| (radius + v * s).abs();
            [r(v.0).max(r(v.1)), s.abs(), 0.]
        }
        _ => [f64::INFINITY; 3],
    }
}

/// A side of a patch: which parameter ends there, and at its high end or its low one.
type Side = (usize, bool);
const SIDES: [Side; 4] = [(0, false), (0, true), (1, false), (1, true)];

/// Directions along which every one of the walls falls all over the patch, as the sides a point
/// moving that way can leave by.
fn ways_in(walls: &[Wall]) -> impl Iterator<Item = Vec<Side>> + '_ {
    let middle = |s: Span| 0.5 * (s.0 + s.1);
    let down = |w: &Wall| {
        let g = [middle(w.slope[0]), middle(w.slope[1])];
        let l = g[0].hypot(g[1]).max(1e-300);
        [-g[0] / l, -g[1] / l]
    };
    let mut ways: Vec<[f64; 2]> = walls.iter().map(down).collect();
    let sum = ways.iter().fold([0.; 2], |s, d| [s[0] + d[0], s[1] + d[1]]);
    ways.push(sum);
    ways.extend([[1., 0.], [-1., 0.], [0., 1.], [0., -1.]]);
    ways.into_iter()
        .filter(move |d| {
            walls.iter().all(|w| {
                let most: f64 = (0..2)
                    .map(|k| (d[k] * w.slope[k].0).max(d[k] * w.slope[k].1))
                    .sum();
                most < 0.
            })
        })
        .map(|d| {
            (0..2)
                .filter(|&k| d[k] != 0.)
                .map(|k| (k, d[k] > 0.))
                .collect()
        })
}

/// Whether there is surface beyond the side.
fn inner_side(p: &Patch, (k, high): Side, limits: [Option<Span>; 2]) -> bool {
    let s = [p.u, p.v][k];
    limits[k].is_none_or(|(lo, hi)| if high { s.1 < hi } else { s.0 > lo })
}

/// The patches that share more than a corner of the side. One that is missing lies outside.
fn beside(
    patches: &[Patch],
    i: usize,
    (k, high): Side,
    turns: [f64; 2],
) -> impl Iterator<Item = usize> + '_ {
    let own = [patches[i].u, patches[i].v];
    let end = if high { own[k].1 } else { own[k].0 };
    let across = own[1 - k];
    // Halving keeps shared ends bit for bit, but for the turn of a closed parameter.
    let same =
        move |a: f64, b: f64| a == b || (turns[k] > 0. && ((a - b).abs() - turns[k]).abs() < 1e-12);
    patches
        .iter()
        .enumerate()
        .filter(move |&(j, p)| {
            let o = [p.u, p.v];
            let facing = if high { o[k].0 } else { o[k].1 };
            j != i && same(facing, end) && o[1 - k].0 < across.1 && across.0 < o[1 - k].1
        })
        .map(|(j, _)| j)
}

/// The patch cut across its longer way.
fn halves(surface: &Surface, p: &Patch) -> [Patch; 2] {
    let (um, vm) = (0.5 * (p.u.0 + p.u.1), 0.5 * (p.v.0 + p.v.1));
    let (su, sv) = surface.partials(um, vm);
    let along_u = norm(su) * (p.u.1 - p.u.0) >= norm(sv) * (p.v.1 - p.v.0);
    [0, 1].map(|side| {
        let pick = |s: Span, m: f64| if side == 0 { (s.0, m) } else { (m, s.1) };
        let net = p.net.as_ref().map(|net| {
            if along_u {
                let turned: Net = transpose(net).iter().map(|r| half(r, side)).collect();
                transpose(&turned)
            } else {
                net.iter().map(|r| half(r, side)).collect()
            }
        });
        Patch {
            net,
            u: if along_u { pick(p.u, um) } else { p.u },
            v: if along_u { p.v } else { pick(p.v, vm) },
            trim: p.trim.clone(),
            off: false,
        }
    })
}
