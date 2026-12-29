//! How far a face comes into a probe, proved rather than sampled: the surface is cut into
//! patches in its own parameters, each enclosed, until every patch on the face is outside or the
//! patches left fill no more than the caller can spare. A spline patch lies in the hull of its
//! Bézier points; an analytic one within its tangent plane's reach by a bound on the second
//! derivatives. A face that cannot be settled within the work allowed counts as reaching in.
use super::*;
use geom::{add, cross, dot, norm, scale, sub, unit};

/// Patches one question may look at.
const MAX_PATCHES: usize = 4096;
/// Sides of a prism to test against, each on its own.
const MAX_SIDES: usize = 64;

/// The probe's hull as its points and the ranges they span along its own face normals.
#[derive(Clone)]
pub(super) struct Hull {
    points: Vec<V3>,
    slabs: Vec<Slab>,
    bounds: Bounds,
}

impl Hull {
    pub(super) fn of(probe: &Probe<'_>) -> Self {
        let corners = |b: &Bounds| {
            (0..8)
                .map(|i| [0, 1, 2].map(|k| if i >> k & 1 == 0 { b.min[k] } else { b.max[k] }))
                .collect::<Vec<V3>>()
        };
        let mut slabs: Vec<Slab> = Vec::new();
        let points = match probe {
            Probe::Box(b) => corners(b),
            Probe::Prism(p) => {
                let (u, v) = p.across();
                let points: Vec<V3> = p
                    .segments()
                    .flat_map(|(a, _)| {
                        [p.lo, p.hi].map(|h| {
                            let mut q = [h; 3];
                            (q[u], q[v]) = (a[0], a[1]);
                            q
                        })
                    })
                    .collect();
                // Its own sides, unless they are the many chords of a curve.
                if points.len() <= 2 * MAX_SIDES {
                    for (a, b) in p.segments() {
                        let mut n = [0.; 3];
                        (n[u], n[v]) = (b[1] - a[1], a[0] - b[0]);
                        if let Some(n) = unit(n) {
                            let (lo, hi) = extent(&points, n);
                            slabs.push((n, lo, hi));
                        }
                    }
                }
                points
            }
            Probe::Solid(rays) => match planar_slabs(rays) {
                Some(planes) => {
                    slabs = planes;
                    let part = rays.part;
                    rays.faces
                        .iter()
                        .flat_map(|&f| part.face_edges(f))
                        .flat_map(|e| part.edges[e].samples.iter().copied())
                        .collect()
                }
                None => {
                    // A rounded probe: its own flat faces still bound it.
                    let part = rays.part;
                    let exact = rays
                        .faces
                        .iter()
                        .all(|&f| part.faces[f].surface.chart().is_none());
                    for &f in rays.faces.iter().filter(|_| exact) {
                        if let Surface::Plane { frame } = part.faces[f].surface {
                            let (lo, hi) = part.extent_along(&rays.faces, frame.z);
                            slabs.push((frame.z, lo, hi));
                        }
                    }
                    // Extremes of a spline face are searched for, so may fall short.
                    corners(&if exact {
                        own_box(probe)
                    } else {
                        probe.bounds()
                    })
                }
            },
        };
        for k in 0..3 {
            let mut n = [0.; 3];
            n[k] = 1.;
            let (lo, hi) = extent(&points, n);
            slabs.push((n, lo, hi));
        }
        let mut bounds = Bounds::empty();
        for &p in &points {
            bounds.add(p);
        }
        Self {
            points,
            slabs,
            bounds,
        }
    }
}

impl Hull {
    /// Directions, each with the range of the probe's points along it.
    pub(super) fn slabs(&self) -> &[Slab] {
        &self.slabs
    }

    /// Each slab's two walls (its high one or its low one), those of the narrowest first.
    pub(super) fn walls_by_width(&self) -> Vec<(usize, bool)> {
        let width = |&i: &usize| self.slabs[i].2 - self.slabs[i].1;
        let mut order: Vec<usize> = (0..self.slabs.len()).collect();
        order.sort_by(|a, b| width(a).total_cmp(&width(b)));
        order
            .into_iter()
            .flat_map(|i| [(i, false), (i, true)])
            .collect()
    }

    /// Moves a wall out of the way, and gives the slab it was in. Its points then no longer
    /// bound the hull: only its slabs do.
    pub(super) fn open(&mut self, at: usize, high: bool) -> Slab {
        let kept = self.slabs[at];
        if high {
            self.slabs[at].2 = f64::INFINITY;
        } else {
            self.slabs[at].1 = f64::NEG_INFINITY;
        }
        kept
    }

    pub(super) fn restore(&mut self, at: usize, slab: Slab) {
        self.slabs[at] = slab;
    }

    /// Whether a convex shape, by its range along a direction, lies outside the drawn-in hull:
    /// apart from it along one of the hull's own directions or along *n*.
    pub(super) fn misses(
        &self,
        range: &dyn Fn(V3) -> (f64, f64),
        n: Option<V3>,
        inset: f64,
    ) -> bool {
        let apart = |n: V3, (lo, hi): (f64, f64)| {
            let (a, b) = range(n);
            b <= lo + inset || a >= hi - inset
        };
        self.slabs.iter().any(|&(d, lo, hi)| apart(d, (lo, hi)))
            || n.is_some_and(|n| apart(n, extent(&self.points, n)))
    }

    /// Whether a point lies inside every drawn-in wall.
    pub(super) fn holds(&self, p: V3, inset: f64) -> bool {
        self.slabs.iter().all(|&(n, lo, hi)| {
            let d = dot(p, n);
            lo + inset < d && d < hi - inset
        })
    }

    /// How deep a shape reaches past the drawn-in hull's nearer side along *n*.
    fn depth(&self, range: &dyn Fn(V3) -> (f64, f64), n: Option<V3>, inset: f64) -> f64 {
        n.map_or(f64::INFINITY, |n| {
            let ((a, b), (lo, hi)) = (range(n), extent(&self.points, n));
            (b - lo - inset).min(hi - inset - a)
        })
    }

    /// How far to draw the probe in before asking what is inside it, as the passes do: the
    /// coordinate floor, kept small beside the solid, the probe and its narrowest side.
    pub(super) fn inset(&self, solid: f64) -> f64 {
        let narrow = self
            .slabs
            .iter()
            .map(|&(_, lo, hi)| hi - lo)
            .fold(f64::INFINITY, f64::min);
        let size = solid.min(self.bounds.diagonal());
        COORD_FLOOR.min(narrow * 0.25).min(size * 1e-6)
    }
}

fn extent(points: &[V3], n: V3) -> (f64, f64) {
    points
        .iter()
        .map(|&p| dot(p, n))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), d| {
            (lo.min(d), hi.max(d))
        })
}

#[derive(Clone)]
enum Shape {
    /// Homogeneous Bézier points, `[u][v]`.
    Net(Net),
    /// A patch of the analytic surface, by its parameters alone.
    Analytic,
}

struct Patch {
    shape: Shape,
    u: Span,
    v: Span,
    /// The boundary's segments that may cross the patch.
    trim: Vec<u32>,
}

pub(super) type Net = Vec<Vec<[f64; 4]>>;

/// The spline's Bézier pieces whose hulls come into the drawn-in probe, with their parameters.
pub(super) fn pieces(
    s: &crate::nurbs::NurbsSurface,
    hull: &Hull,
    inset: f64,
) -> Vec<(Net, Span, Span)> {
    let mut out = Vec::new();
    let active = |knots: &[f64], degree: usize, n: usize| -> Vec<usize> {
        (degree..n).filter(|&i| knots[i] < knots[i + 1]).collect()
    };
    let (p, q) = (s.degree_u, s.degree_v);
    for i in active(&s.knots_u, p, s.control_points.len()) {
        for j in active(&s.knots_v, q, s.control_points[0].len()) {
            let rows = i - p..=i;
            let cols = j - q..=j;
            let near = |n: V3| {
                s.control_points[rows.clone()]
                    .iter()
                    .flat_map(|r| &r[cols.clone()])
                    .map(|&p| dot(p, n))
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), d| {
                        (a.min(d), b.max(d))
                    })
            };
            if hull.misses(&near, None, inset) {
                continue;
            }
            let net: Vec<Vec<[f64; 4]>> = rows
                .clone()
                .map(|a| {
                    let row: Vec<[f64; 4]> = cols
                        .clone()
                        .map(|b| {
                            let (c, w) = (s.control_points[a][b], s.weights[a][b]);
                            [c[0] * w, c[1] * w, c[2] * w, w]
                        })
                        .collect();
                    bezier(&row, &s.knots_v[j + 1 - q..j + 1 + q])
                })
                .collect();
            let net = transpose(
                &transpose(&net)
                    .iter()
                    .map(|c| bezier(c, &s.knots_u[i + 1 - p..i + 1 + p]))
                    .collect::<Vec<_>>(),
            );
            out.push((
                net,
                (s.knots_u[i], s.knots_u[i + 1]),
                (s.knots_v[j], s.knots_v[j + 1]),
            ));
        }
    }
    out
}

type Segment = [(f64, f64); 2];

/// How near the boundary's chords a patch may still hold a piece of it: they stray from it by
/// the sampling tolerance, and the edges themselves from the surface.
pub(super) fn boundary_slack(part: &crate::Part, face: usize) -> f64 {
    let stray = (part.edge_deviation(face).iter()).fold(0., |m: f64, &(_, d)| m.max(d));
    4. * crate::sampling::CHORD_TOLERANCE + stray
}

/// The box round every part of *face* deeper inside the hull than *inset*: `Some(None)` when
/// there is none. `None` when neither that nor a box of at most *spare* could be proved.
pub(super) fn reach(
    part: &crate::Part,
    face: usize,
    hull: &Hull,
    inset: f64,
    spare: f64,
) -> Option<Option<Bounds>> {
    let surface = &part.faces[face].surface;
    let domain = part.classification_domain(face)?;
    let (loops, (u0, u1, v0, v1)) = (part.uv_loops(face)?, part.uv_bounds(face)?);
    // What is searched must hold the whole face: where the two disagree, the range that is wider.
    let wider = |own: Span, all: Span| {
        if all.1 - all.0 > own.1 - own.0 {
            all
        } else {
            own
        }
    };
    let (u0, u1) = wider((u0, u1), domain.u_range());
    let (v0, v1) = wider((v0, v1), domain.v_range());
    let mut segments: Vec<Segment> = Vec::new();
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
    let separated = |range: &dyn Fn(V3) -> (f64, f64), n: Option<V3>| hull.misses(range, n, inset);
    let mut todo: Vec<Patch> = Vec::new();
    match surface {
        Surface::Freeform { surface: s, .. } => {
            for (net, u, v) in pieces(s, hull, inset) {
                todo.push(Patch {
                    shape: Shape::Net(net),
                    u,
                    v,
                    trim: all.clone(),
                });
            }
        }
        Surface::Offset(_) | Surface::Other { .. } => return None,
        _ => todo.push(Patch {
            shape: Shape::Analytic,
            u: (u0, u1),
            v: (v0, v1),
            trim: all,
        }),
    }
    let periodic = surface.periodic();
    let mut looked = 0;
    let mut next = Vec::new();
    let mut held = Bounds::empty();
    // One round halves every patch still reaching in.
    while let Some(patch) = todo.pop().or_else(|| {
        if next.is_empty() || volume(&held) <= spare {
            return None;
        }
        held = Bounds::empty();
        std::mem::swap(&mut todo, &mut next);
        todo.pop()
    }) {
        looked += 1;
        if looked > MAX_PATCHES {
            return None;
        }
        let (um, vm) = (0.5 * (patch.u.0 + patch.u.1), 0.5 * (patch.v.0 + patch.v.1));
        let (a, b) = (0.5 * (patch.u.1 - patch.u.0), 0.5 * (patch.v.1 - patch.v.0));
        let (su, sv) = surface.partials(um, vm);
        let normal = unit(cross(su, sv));
        let centre = surface.value(um, vm);
        // How far the patch bends off flat, and how long it is, each way.
        let (bend, long, out, within, deep) = match &patch.shape {
            Shape::Net(net) => {
                let points: Vec<Vec<V3>> = net
                    .iter()
                    .map(|r| r.iter().map(|h| [0, 1, 2].map(|k| h[k] / h[3])).collect())
                    .collect();
                let range = |n: V3| {
                    points
                        .iter()
                        .flatten()
                        .map(|&p| dot(p, n))
                        .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), d| {
                            (a.min(d), b.max(d))
                        })
                };
                let measure = |rows: &[Vec<V3>]| {
                    let bend = rows
                        .iter()
                        .flat_map(|r| r.windows(3))
                        .map(|w| norm(add(sub(w[0], scale(w[1], 2.)), w[2])))
                        .fold(0., f64::max);
                    let long = rows
                        .iter()
                        .map(|r| geom::dist(r[0], r[r.len() - 1]))
                        .fold(0., f64::max);
                    (bend, long)
                };
                let ((bv, lv), (bu, lu)) = (measure(&points), measure(&transpose(&points)));
                (
                    [bu, bv],
                    [lu, lv],
                    separated(&range, normal),
                    held_by(&range, &hull.bounds),
                    hull.depth(&range, normal, inset),
                )
            }
            Shape::Analytic => {
                let (uu, uv, vv) = match *surface {
                    Surface::Torus { major, minor, .. } => (major + minor, minor, minor),
                    Surface::Cone {
                        radius, semi_angle, ..
                    } => {
                        let s = semi_angle.sin();
                        let r = |v: f64| (radius + v * s).abs();
                        (r(patch.v.0).max(r(patch.v.1)), s.abs(), 0.)
                    }
                    Surface::Cylinder { radius, .. } => (radius, 0., 0.),
                    Surface::Sphere { radius, .. } => (radius, radius, radius),
                    _ => (0., 0., 0.),
                };
                let sag = 0.5 * (uu * a * a + 2. * uv * a * b + vv * b * b);
                let range = |n: V3| {
                    let (at, half) = (dot(centre, n), dot(su, n).abs() * a + dot(sv, n).abs() * b);
                    (at - half - sag, at + half + sag)
                };
                (
                    [uu * a * a, vv * b * b],
                    [2. * a * norm(su), 2. * b * norm(sv)],
                    separated(&range, normal),
                    held_by(&range, &hull.bounds),
                    hull.depth(&range, normal, inset),
                )
            }
        };
        if out {
            continue;
        }
        // A patch the boundary does not come near is wholly on the face or wholly off it.
        let slack = |d: V3| boundary / norm(d).max(1e-300);
        let (eu, ev) = (slack(su), slack(sv));
        let trim: Vec<u32> = patch
            .trim
            .iter()
            .copied()
            .filter(|&i| {
                meets(
                    segments[i as usize],
                    (
                        (patch.u.0 - eu, patch.u.1 + eu),
                        (patch.v.0 - ev, patch.v.1 + ev),
                    ),
                    periodic,
                )
            })
            .collect();
        let on = domain.contains(um, vm);
        if trim.is_empty() && !on {
            continue;
        }
        if spare == 0. && on && hull.holds(centre, inset) {
            return None;
        }
        held.merge(&within);
        // Halve the way it bends while bending is what keeps it from clearing the probe;
        // otherwise the longer way.
        let along_u = if bend[0].max(bend[1]) > 0.25 * deep {
            bend[0] >= bend[1]
        } else {
            long[0] >= long[1]
        };
        let halves: [Patch; 2] = [0, 1].map(|side| {
            let pick = |s: Span, m: f64| if side == 0 { (s.0, m) } else { (m, s.1) };
            let (u, v) = if along_u {
                (pick(patch.u, um), patch.v)
            } else {
                (patch.u, pick(patch.v, vm))
            };
            let shape = match &patch.shape {
                Shape::Analytic => Shape::Analytic,
                Shape::Net(net) if along_u => Shape::Net(transpose(
                    &transpose(net)
                        .iter()
                        .map(|r| half(r, side))
                        .collect::<Vec<_>>(),
                )),
                Shape::Net(net) => Shape::Net(net.iter().map(|r| half(r, side)).collect()),
            };
            Patch {
                shape,
                u,
                v,
                trim: trim.clone(),
            }
        });
        next.extend(halves);
    }
    Some((!next.is_empty()).then_some(held))
}

/// A patch's box within the hull's.
fn held_by(range: &dyn Fn(V3) -> (f64, f64), b: &Bounds) -> Bounds {
    let sides = [0, 1, 2].map(|k| {
        let mut n = [0.; 3];
        n[k] = 1.;
        let (lo, hi) = range(n);
        (lo.max(b.min[k]), hi.min(b.max[k]))
    });
    Bounds {
        min: sides.map(|s| s.0),
        max: sides.map(|s| s.1),
    }
}

pub(super) fn volume(b: &Bounds) -> f64 {
    (0..3).map(|k| (b.max[k] - b.min[k]).max(0.)).product()
}

pub(super) fn transpose<T: Copy>(rows: &[Vec<T>]) -> Vec<Vec<T>> {
    (0..rows[0].len())
        .map(|j| rows.iter().map(|r| r[j]).collect())
        .collect()
}

/// The Bézier points on the middle span of *knots* (the span's 2·degree neighbours) of the
/// spline with these active control points: its polar form at the span's ends.
fn bezier(ctrl: &[[f64; 4]], knots: &[f64]) -> Vec<[f64; 4]> {
    let p = ctrl.len() - 1;
    if p == 0 {
        return ctrl.to_vec();
    }
    let (a, b) = (knots[p - 1], knots[p]);
    (0..=p)
        .map(|i| {
            let mut d = ctrl.to_vec();
            for r in 1..=p {
                let t = if r <= i { b } else { a };
                for j in (r..=p).rev() {
                    let (lo, hi) = (knots[j - 1], knots[j + p - r]);
                    let k = (t - lo) / (hi - lo);
                    let before = d[j - 1];
                    for (x, y) in d[j].iter_mut().zip(before) {
                        *x = (1. - k) * y + k * *x;
                    }
                }
            }
            d[p]
        })
        .collect()
}

/// One half of a Bézier row, by de Casteljau.
pub(super) fn half(row: &[[f64; 4]], side: usize) -> Vec<[f64; 4]> {
    let mut d = row.to_vec();
    let n = d.len();
    let mut out = Vec::with_capacity(n);
    for r in 0..n {
        out.push(if side == 0 { d[0] } else { d[n - 1 - r] });
        for j in 0..n - 1 - r {
            let after = d[j + 1];
            for (x, y) in d[j].iter_mut().zip(after) {
                *x = 0.5 * (*x + y);
            }
        }
    }
    if side == 1 {
        out.reverse();
    }
    out
}

/// Whether a boundary segment comes into the rectangle, on any turn of a periodic parameter.
pub(super) fn meets([a, b]: Segment, (u, v): (Span, Span), periodic: (bool, bool)) -> bool {
    let turns = |p: bool| if p { -2..=2 } else { 0..=0 };
    turns(periodic.0).any(|i| {
        turns(periodic.1).any(|j| {
            let (du, dv) = (f64::from(i) * TAU, f64::from(j) * TAU);
            let (mut t0, mut t1) = (0f64, 1f64);
            for (x, y, (lo, hi)) in [(a.0 + du, b.0 + du, u), (a.1 + dv, b.1 + dv, v)] {
                let d = y - x;
                if d == 0. {
                    if x < lo || x > hi {
                        return false;
                    }
                    continue;
                }
                let (p, q) = ((lo - x) / d, (hi - x) / d);
                (t0, t1) = (t0.max(p.min(q)), t1.min(p.max(q)));
            }
            t0 <= t1
        })
    })
}
