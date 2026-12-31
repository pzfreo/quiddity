//! Proof that two solids share nothing, though they touch in many places: a tab in a slot, a
//! tube end on a tube. Only what lies near both counts, told box by box, and there only flat and
//! cylindrical faces are covered. The argument is written out in `docs/touching-solids.md`, with the marks used
//! here (S1, R3, C9, section 4).
//!
//! **What is shown.** Beside every examined piece of every wall of either solid near the other,
//! what lies just inside the wall is outside the other solid. Take a ball inside both solids and
//! let it grow until it touches a wall. Straight inside the wall from there, all points up to the
//! ball's middle and beyond lie in it, so in the other solid. Beside an examined piece they don't:
//! so there is no such ball deeper than [`TOUCH`], but for those that touch where a wall wasn't
//! examined. It doesn't matter how many parts or cavities a solid has, or whether one holds the
//! other.
//!
//! **Pieces.** A wall's surface is divided into cells. In a finished one every surface of the other
//! solid lies on the wall (within [`LYING`]), or cuts it in a line, or is clear of it all over; and
//! the wall's own neighbours cut it in lines too. At most two lines run through a cell, crossing at
//! most once. That is shown by bounds over the whole cell. Then what lies between the lines and
//! their strips is a few pieces, each in one part, and one point tells for each: it is asked deeper
//! than what lies on the wall, and before the next surface.
//!
//! **What is booked.** Strips beside the lines, spots of the size of the tolerance, edges that
//! aren't shown to be convex, corners. The balls that touch there have their middles behind a
//! surface of a known area `a`, so together they fill at most `a^1.5 / (6 √π)`, what a ball with
//! that surface does. That must stay below [`HIDDEN`].
//!
//! **So a proof can hide** a layer thinner than the tolerance on the whole contact, and beside
//! edges no more than [`HIDDEN`].
//!
//! **Sides.** Which side of a solid a point is on is read from the first near face on a segment to
//! one of them. It stays in a box where all faces are flat or cylindrical, so faces elsewhere are
//! never asked. ([`Classifier`] must agree on both sides of each near face: that tells a cavity
//! turned the wrong way. It alone tells that a solid is absent from a box no face of it reaches.)
use super::*;
use geom::{add, cross, dot, norm, scale, sub, unit};
use std::f64::consts::{PI, TAU};

/// T of the text: what is left thinner than this is not told, and no point is deeper unbooked.
const TOUCH: f64 = 2. * COORD_FLOOR;
/// How close a surface lies on a wall, at least and at most (S6); the least is also how far a
/// touch line may miss (R3).
const LYING: (f64, f64) = (1e-8, 1e-7);
/// Half the width up to which a strip beside a touch line hides no edge (R3b).
const R3B: f64 = 2.5e-8;
/// What every bound is widened by (R4).
const SLACK: f64 = 1e-9;
/// The largest coordinate or radius (R4), and the smallest radius (section 5).
const LARGEST: f64 = 1e5;
const SMALLEST: f64 = 1e-3;
/// How far beside a face a point is asked, at most and at least (section 3).
const BESIDE: (f64, f64) = (1e-3, 10. * COORD_FLOOR);
/// Cells one question may look at.
const MAX_CELLS: usize = 60_000;
/// What was left out may hide at most this share of the smaller solid, and this much in mm³.
const HIDDEN: (f64, f64) = (1e-8, 1e-3);
/// Near faces of each solid.
const MAX_NEAR: usize = 64;
/// Cores one question may look at (K4).
const MAX_BOXES: usize = 4_000;

/// How deep a surface must be to be clear, and half the width of its strip, for this much lying
/// on (S3, C1).
fn seam(eta: f64) -> f64 {
    2.1 * eta
}

#[derive(Clone, Copy, Debug)]
struct Range(f64, f64);

impl From<Range> for (f64, f64) {
    fn from(r: Range) -> Self {
        (r.0, r.1)
    }
}

impl Range {
    fn around(mid: f64, by: f64) -> Self {
        Self(mid - by, mid + by)
    }
    fn plus(self, o: Self) -> Self {
        Self(self.0 + o.0, self.1 + o.1)
    }
    fn times(self, k: f64) -> Self {
        Self((self.0 * k).min(self.1 * k), (self.0 * k).max(self.1 * k))
    }
    fn by(self, o: Self) -> Self {
        let p = [self.0 * o.0, self.0 * o.1, self.1 * o.0, self.1 * o.1];
        Self(
            p.into_iter().fold(f64::INFINITY, f64::min),
            p.into_iter().fold(f64::NEG_INFINITY, f64::max),
        )
    }
    /// Where both hold. (Round-off can part two that touch.)
    fn within(self, o: Self) -> Self {
        let (a, b) = (self.0.max(o.0), self.1.min(o.1));
        Self(a.min(b), a.max(b))
    }
    fn size(self) -> f64 {
        self.0.abs().max(self.1.abs())
    }
    /// The sign all over, 0 if it can change.
    fn sign(self) -> f64 {
        if self.0 > 0. {
            1.
        } else if self.1 < 0. {
            -1.
        } else {
            0.
        }
    }
}

/// `cos` over an interval of angles.
fn cos_over(a: Range) -> Range {
    if a.1 - a.0 >= PI {
        return Range(-1., 1.);
    }
    let (p, q) = (a.0.cos(), a.1.cos());
    let holds = |k: f64| ((a.0 - k) / TAU).ceil() * TAU + k <= a.1;
    Range(
        if holds(PI) { -1. } else { p.min(q) },
        if holds(0.) { 1. } else { p.max(q) },
    )
}

/// A plane, or a cylinder.
#[derive(Clone, Copy, Debug)]
enum Shape {
    Flat(Frame),
    Round(Frame, f64),
}

type Patch = [Range; 2];

/// A function on a surface over a cell: its value, and its two derivatives.
#[derive(Clone, Copy, Debug)]
struct Over {
    /// At the middle of the cell.
    mid: f64,
    f: Range,
    d: [Range; 2],
}

impl Over {
    /// [`Shape::off`] a cylinder *f* of radius *r* of the points of another, *g* of radius *s*. The
    /// square of the distance is a sum of waves round *g*, some growing along it: parallel ones
    /// come out level along it, and those on one axis level all over.
    fn wound((f, r): (Frame, f64), (g, s): (Frame, f64), [u, v]: Patch) -> Self {
        let across = |p: V3| [dot(p, f.x), dot(p, f.y)];
        let on = |p: [f64; 2], q: [f64; 2]| p[0] * q[0] + p[1] * q[1];
        let a = across(sub(g.origin, f.origin));
        let (b, c) = (across(scale(g.x, s)), across(scale(g.y, s)));
        let d = across(g.z);
        // `high cos(n u - turn)` and its derivative.
        let wave = |cos: f64, sin: f64, n: f64| {
            let (high, turn) = (cos.hypot(sin), sin.atan2(cos));
            let at = Range(n * u.0 - turn, n * u.1 - turn);
            let slope = cos_over(Range(at.0 + PI / 2., at.1 + PI / 2.));
            [cos_over(at).times(high), slope.times(n * high)]
        };
        let one = wave(2. * on(a, b), 2. * on(a, c), 1.);
        let two = wave(0.5 * (on(b, b) - on(c, c)), on(b, c), 2.);
        let along = wave(2. * on(b, d), 2. * on(c, d), 1.);
        let fixed = |x: f64| Range(x, x);
        let square = if v.sign() == 0. {
            Range(0., v.size() * v.size())
        } else {
            v.by(v)
        };
        let still = on(a, a) + 0.5 * (on(b, b) + on(c, c)) - r * r;
        let sum = fixed(still)
            .plus(one[0])
            .plus(two[0])
            .plus(v.by(along[0]))
            .plus(v.times(2. * on(a, d)))
            .plus(square.times(on(d, d)));
        let by_u = one[1].plus(two[1]).plus(v.by(along[1]));
        let by_v = along[0]
            .plus(fixed(2. * on(a, d)))
            .plus(v.times(2. * on(d, d)));
        Self {
            mid: 0.,
            f: sum.times(0.5 / r),
            d: [by_u.times(0.5 / r), by_v.times(0.5 / r)],
        }
    }
}

impl Shape {
    fn of(surface: &Surface) -> Option<Self> {
        match *surface {
            Surface::Plane { frame } => Some(Self::Flat(frame)),
            Surface::Cylinder { frame, radius } => Some(Self::Round(frame, radius)),
            _ => None,
        }
    }

    fn at(&self, [u, v]: [f64; 2]) -> V3 {
        match *self {
            Self::Flat(f) => f.to_world([u, v, 0.]),
            Self::Round(f, r) => f.to_world([r * u.cos(), r * u.sin(), v]),
        }
    }

    /// The unit normal, away from the axis of a cylinder.
    fn normal(&self, p: V3) -> Option<V3> {
        match *self {
            Self::Flat(f) => Some(f.z),
            Self::Round(f, _) => {
                let d = sub(p, f.origin);
                unit(sub(d, scale(f.z, dot(d, f.z))))
            }
        }
    }

    /// The distance of a point from the surface with its sign, to second order beside it.
    fn off(&self, p: V3) -> f64 {
        match *self {
            Self::Flat(f) => dot(sub(p, f.origin), f.z),
            Self::Round(f, r) => {
                let d = sub(p, f.origin);
                let q = sub(d, scale(f.z, dot(d, f.z)));
                (dot(q, q) - r * r) / (2. * r)
            }
        }
    }

    /// The position and its derivatives over a cell, by coordinate.
    fn position(&self, [u, v]: Patch) -> [[Range; 3]; 3] {
        let fixed = |x: f64| Range(x, x);
        match *self {
            Self::Flat(f) => [
                [0, 1, 2].map(|k| {
                    fixed(f.origin[k])
                        .plus(u.times(f.x[k]))
                        .plus(v.times(f.y[k]))
                }),
                f.x.map(fixed),
                f.y.map(fixed),
            ],
            Self::Round(f, r) => {
                let (c, s) = (cos_over(u), cos_over(Range(u.0 - PI / 2., u.1 - PI / 2.)));
                [
                    [0, 1, 2].map(|k| {
                        fixed(f.origin[k])
                            .plus(c.times(r * f.x[k]))
                            .plus(s.times(r * f.y[k]))
                            .plus(v.times(f.z[k]))
                    }),
                    [0, 1, 2].map(|k| s.times(-r * f.x[k]).plus(c.times(r * f.y[k]))),
                    f.z.map(fixed),
                ]
            }
        }
    }

    /// How far the surface reaches in a direction from a point over a cell, and its derivatives.
    /// One wave round a cylinder, so that a level circle comes out level.
    fn reach(&self, n: V3, from: V3, [u, v]: Patch) -> [Range; 3] {
        let fixed = |x: f64| Range(x, x);
        match *self {
            Self::Flat(f) => {
                let (a, b) = (dot(f.x, n), dot(f.y, n));
                let o = fixed(dot(sub(f.origin, from), n));
                [o.plus(u.times(a)).plus(v.times(b)), fixed(a), fixed(b)]
            }
            Self::Round(f, r) => {
                let (a, b, c) = (dot(f.x, n), dot(f.y, n), dot(f.z, n));
                let (high, turn) = (r * a.hypot(b), b.atan2(a));
                let wave = cos_over(Range(u.0 - turn, u.1 - turn)).times(high);
                let slope = cos_over(Range(u.0 - turn + PI / 2., u.1 - turn + PI / 2.));
                let o = fixed(dot(sub(f.origin, from), n));
                [o.plus(wave).plus(v.times(c)), slope.times(high), fixed(c)]
            }
        }
    }

    /// [`Self::off`] of the points of *on*, over a cell.
    fn over(&self, on: &Self, cell: Patch) -> Over {
        let plain = |cell: Patch| match *self {
            Self::Flat(f) => {
                let [p, pu, pv] = on.reach(f.z, f.origin, cell);
                Over {
                    mid: 0.,
                    f: p,
                    d: [pu, pv],
                }
            }
            Self::Round(f, r) => {
                let [x, xu, xv] = on.reach(f.x, f.origin, cell);
                let [y, yu, yv] = on.reach(f.y, f.origin, cell);
                let square = |a: Range| {
                    let s = a.by(a);
                    if a.sign() == 0. { Range(0., s.1) } else { s }
                };
                let q = square(x).plus(square(y)).times(0.5 / r);
                let slope = |a: Range, b: Range| x.by(a).plus(y.by(b)).times(1. / r);
                let over = Over {
                    mid: 0.,
                    f: Range(q.0 - 0.5 * r, q.1 - 0.5 * r),
                    d: [slope(xu, yu), slope(xv, yv)],
                };
                match *on {
                    Self::Flat(_) => over,
                    // Both hold; now one is closer, now the other.
                    Self::Round(g, s) => {
                        let wound = Over::wound((f, r), (g, s), cell);
                        Over {
                            mid: 0.,
                            f: over.f.within(wound.f),
                            d: [0, 1].map(|k| over.d[k].within(wound.d[k])),
                        }
                    }
                }
            }
        };
        let mut over = plain(cell);
        // From the middle outwards by the slopes: closer in a small cell.
        let mid = cell.map(|c| 0.5 * (c.0 + c.1));
        let at = self.off(on.at(mid));
        let by = (0..2)
            .map(|k| over.d[k].size() * 0.5 * (cell[k].1 - cell[k].0))
            .sum::<f64>();
        over.mid = at;
        let near = Range::around(at, by);
        over.f = Range(over.f.0.max(near.0), over.f.1.min(near.1));
        // Round-off (R4).
        let slack = SLACK.max(1e-14 * over.f.size());
        over.f = Range(over.f.0 - slack, over.f.1 + slack);
        let least = self.radius().min(on.radius()).min(1.);
        let by = SLACK / least;
        over.d[0] = over.d[0].plus(Range::around(0., by * on.turn()));
        over.d[1] = over.d[1].plus(Range::around(0., by));
        over
    }

    fn plane(origin: V3, z: V3) -> Option<Self> {
        let z = unit(z)?;
        let k = (0..3).min_by(|&a, &b| z[a].abs().total_cmp(&z[b].abs()))?;
        let mut other = [0.; 3];
        other[k] = 1.;
        let x = unit(cross(other, z))?;
        Some(Self::Flat(Frame::new(origin, x, cross(z, x), z)))
    }

    /// The plane through the line along which two walls touch, at right angles to both (R3).
    /// `Some(None)` where they don't, `None` where they nearly do.
    fn touch(&self, other: &Self, about: V3, reach: f64) -> Option<Option<Self>> {
        // Frames can begin far off: the point of an axis nearest to *about* tells.
        let near = |f: Frame| add(f.origin, scale(f.z, dot(sub(about, f.origin), f.z)));
        let (origin, z, gap, sine) = match (*self, *other) {
            (Self::Flat(p), Self::Round(c, r)) | (Self::Round(c, r), Self::Flat(p)) => {
                let h = dot(sub(near(c), p.origin), p.z);
                (near(c), cross(p.z, c.z), h.abs() - r, dot(p.z, c.z).abs())
            }
            (Self::Round(a, r), Self::Round(b, s)) => {
                let d = sub(near(b), near(a));
                let d = sub(d, scale(a.z, dot(d, a.z)));
                let far = norm(d);
                let (outer, inner) = (far - (r + s), far - (r - s).abs());
                let gap = if outer.abs() < inner.abs() {
                    outer
                } else {
                    inner
                };
                (near(a), cross(d, a.z), gap, norm(cross(a.z, b.z)))
            }
            (Self::Flat(_), Self::Flat(_)) => return Some(None),
        };
        if gap.abs() > 1e-5 || sine > 1e-3 {
            return Some(None);
        }
        // A tilted cylinder's side is off by a little more, its radius times 1 - cos.
        let bent = [self, other]
            .map(|s| s.radius())
            .into_iter()
            .filter(|r| r.is_finite());
        let bent = 0.5 * sine * sine * bent.fold(0., f64::max);
        (gap.abs() + sine * reach + bent <= LYING.0).then(|| Self::plane(origin, z))
    }

    /// Whether a segment stays on one side of the surface, further off than *by* all along.
    fn clear_of(&self, p: V3, q: V3, by: f64) -> bool {
        let (a, b) = (self.off(p), self.off(q));
        // Along a segment it is a parabola, lowest in between or at an end.
        let least = match *self {
            Self::Flat(_) => a.min(b),
            Self::Round(f, r) => {
                let d = sub(q, p);
                let d = sub(d, scale(f.z, dot(d, f.z)));
                let bow = dot(d, d) / (2. * r);
                let t = 0.5 * (1. - (b - a) / bow.max(f64::MIN_POSITIVE));
                if t > 0. && t < 1. {
                    a - bow * t * t
                } else {
                    a.min(b)
                }
            }
        };
        least > by + SLACK || a.max(b) < -by - SLACK
    }

    /// A flat wall with its first side along the lines that need the narrowest cells: beside a
    /// round surface that touches it, or where a round and a flat surface that touch each other
    /// cross it. Cells follow them then.
    fn along(self, others: &[Self]) -> Self {
        let Self::Flat(f) = self else {
            return self;
        };
        let crossing = |z: V3| unit(cross(z, f.z)).filter(|_| norm(cross(z, f.z)) > 1e-3);
        let gap = |p: Frame, c: Frame, r: f64| {
            let level = dot(p.z, c.z).abs() < 1e-6;
            level.then(|| (dot(sub(c.origin, p.origin), p.z).abs() - r).abs())
        };
        let way = |s: &Self| match *s {
            Self::Round(c, r) => Some((gap(f, c, r)?, c.z)),
            Self::Flat(p) => {
                let touched = others.iter().any(|t| match *t {
                    Self::Round(c, r) => gap(p, c, r).is_some_and(|g| g < 1e-5),
                    Self::Flat(_) => false,
                });
                Some((if touched { 1e-5 } else { LARGEST }, crossing(p.z)?))
            }
        };
        let best = (others.iter().filter_map(way)).min_by(|a, b| a.0.total_cmp(&b.0));
        let turned = best.and_then(|(_, way)| {
            let x = unit(sub(way, scale(f.z, dot(way, f.z))))?;
            Some(Self::Flat(Frame::new(f.origin, x, cross(f.z, x), f.z)))
        });
        turned.unwrap_or(self)
    }

    /// The surface square to a wall along an edge that splits it (C12).
    fn split(&self, edge: &crate::brep::Edge) -> Option<Self> {
        let shape = match (*self, &edge.curve) {
            (Self::Flat(p), Curve::Circle { frame, radius }) => {
                (norm(cross(frame.z, p.z)) < 1e-9).then_some(Self::Round(*frame, *radius))
            }
            (Self::Round(..), Curve::Circle { frame, .. }) => Some(Self::Flat(*frame)),
            (Self::Flat(p), _) => Self::plane(edge.start, cross(p.z, sub(edge.end, edge.start))),
            (Self::Round(c, _), _) => Self::plane(c.origin, cross(sub(edge.start, c.origin), c.z)),
        };
        shape.filter(Self::fits)
    }

    fn radius(&self) -> f64 {
        match *self {
            Self::Flat(_) => f64::INFINITY,
            Self::Round(_, r) => r,
        }
    }

    /// Whether it bends no tighter than the text allows, and has no larger numbers (R4).
    fn fits(&self) -> bool {
        let (Self::Flat(f) | Self::Round(f, _)) = self;
        let r = self.radius();
        f.origin.iter().all(|x| x.abs() <= LARGEST)
            && (r.is_infinite() || (SMALLEST..=LARGEST).contains(&r))
    }

    /// The parameters of a point on the surface.
    fn place(&self, p: V3) -> [f64; 2] {
        match *self {
            Self::Flat(f) => {
                let d = sub(p, f.origin);
                [dot(d, f.x), dot(d, f.y)]
            }
            Self::Round(f, _) => {
                let d = sub(p, f.origin);
                [dot(d, f.y).atan2(dot(d, f.x)), dot(d, f.z)]
            }
        }
    }

    /// Whether two surfaces are one within *by*, as far as *reach* from *about*.
    fn same(&self, other: &Self, about: V3, reach: f64, by: f64) -> bool {
        let across = |v: V3, n: V3| sub(v, scale(n, dot(v, n)));
        let apart = match (*self, *other) {
            (Self::Flat(a), Self::Flat(b)) => {
                let on = sub(about, scale(a.z, dot(sub(about, a.origin), a.z)));
                norm(cross(a.z, b.z)) * reach + other.off(on).abs()
            }
            (Self::Round(a, r), Self::Round(b, s)) => {
                let on = add(a.origin, scale(a.z, dot(sub(about, a.origin), a.z)));
                let off = norm(across(sub(on, b.origin), b.z));
                let sine = norm(cross(a.z, b.z));
                sine * reach + off + (r - s).abs() + 0.5 * sine * sine * r.max(s)
            }
            _ => return false,
        };
        apart <= by
    }

    /// The length of a unit of the first parameter.
    fn turn(&self) -> f64 {
        match *self {
            Self::Flat(_) => 1.,
            Self::Round(_, r) => r,
        }
    }
}

/// A line that cuts a wall: where another surface crosses it.
#[derive(Clone, Copy, Debug)]
struct Line {
    shape: Shape,
    /// How far beside it the wall's own edge may run (section 6, R5), if the wall ends there.
    edge: Option<f64>,
    /// Whether it is a touch line of the wall and its neighbour, or splits it: such an edge
    /// counts for nothing where only a narrow strip is booked beside it (R3b, C2).
    smooth: bool,
    /// Whether it is a surface of the other solid.
    other: bool,
}

impl Line {
    /// Half the width of the strip that is booked round it.
    fn level(&self, eta: f64) -> f64 {
        let own = self.edge.unwrap_or(0.);
        own.max(if self.other { seam(eta) } else { seam(LYING.0) })
    }

    fn over(&self, on: &Shape, cell: Patch) -> Over {
        self.shape.over(on, cell)
    }

    fn off(&self, on: &Shape, at: [f64; 2]) -> f64 {
        self.shape.off(on.at(at))
    }
}

/// A bound on the speed of a spline between two parameters, by the control points and weights that
/// act there. The derivative is a mean of `p (w (P - C) - v (Q - C)) / step` over neighbours P and
/// Q, divided by the weight at the point C.
fn fastest(c: &crate::nurbs::NurbsCurve, s: f64, t: f64) -> f64 {
    let (p, knots, points, weights) = (c.degree(), c.knots(), c.control_points(), c.weights());
    let (lo, hi) = c.domain();
    // One that runs on past the start of a closed curve is held to the whole of it.
    let (s, t) = if s.min(t) < lo || s.max(t) > hi {
        (lo, hi)
    } else {
        (s.min(t), s.max(t))
    };
    let acts = |i: usize| knots[i] < t && knots[i + p + 1] > s;
    let near: Vec<usize> = (0..points.len()).filter(|&i| acts(i)).collect();
    let weight = |i: usize| weights.get(i).copied().unwrap_or(1.);
    let (least, greatest) = (near.iter()).fold((f64::INFINITY, 0f64), |(l, g), &i| {
        (l.min(weight(i)), g.max(weight(i)))
    });
    let wide = (near.iter())
        .flat_map(|&i| near.iter().map(move |&j| (i, j)))
        .fold(0f64, |w, (i, j)| w.max(geom::dist(points[i], points[j])));
    (near.windows(2))
        .filter(|w| knots[w[1] + p] > knots[w[1]])
        .map(|w| {
            let step = knots[w[1] + p] - knots[w[1]];
            let far = if greatest - least <= 1e-12 * greatest {
                geom::dist(points[w[0]], points[w[1]])
            } else {
                2. * wide * greatest / least
            };
            p as f64 * far / step
        })
        .fold(0., f64::max)
}

/// How far an edge strays from a surface at most, by bounds (S5).
fn stray(part: &crate::Part, edge: usize, shape: &Shape) -> f64 {
    let curve = &part.edges[edge].curve;
    let (a, b) = part.edge_interval(edge);
    let round = matches!(shape, Shape::Round(..));
    let most = |from: f64, to: f64, steps: usize| {
        (0..=steps)
            .map(|i| {
                let t = from + (to - from) * i as f64 / steps as f64;
                shape.off(curve.value(t)).abs()
            })
            .fold(0., f64::max)
    };
    let bound = match curve {
        Curve::Line { .. } => most(a, b, 8) * if round { 2. } else { 1. },
        // One or two waves round the whole curve: 64 places miss little of them.
        Curve::Circle { .. } | Curve::Ellipse { .. } => most(0., TAU, 64) / (TAU / 64.).cos(),
        Curve::Nurbs(c) => {
            let n = c.degree() * if round { 2 } else { 1 };
            let (lo, hi) = (a.min(b), a.max(b));
            let mut ends = vec![lo, hi];
            let (from, to) = c.domain();
            // Its knots, also those of a closed curve that runs on past its start.
            for turns in [-1., 0., 1.] {
                let by = turns * (to - from);
                ends.extend(
                    c.knots()
                        .iter()
                        .map(|k| k + by)
                        .filter(|&k| k > lo && k < hi),
                );
            }
            ends.sort_by(f64::total_cmp);
            ends.dedup();
            let (least, greatest) =
                (c.weights().iter()).fold((f64::INFINITY, 0f64), |(l, g), &w| (l.min(w), g.max(w)));
            let shares = if least > 0. && least.is_finite() {
                (greatest / least).powi(2)
            } else if c.weights().is_empty() {
                1.
            } else {
                return f64::INFINITY;
            };
            let worst = (ends.windows(2))
                .map(|w| most(w[0], w[1], 2 * n * n))
                .fold(0., f64::max);
            2. * shares * worst
        }
    };
    bound + SLACK
}

/// A box that surely holds a face. The box of [`RayCaster`] is made from points on its edges, and
/// chords between them follow each edge to a quarter of `edge_tol`, by the hull of its control
/// points. What bulges past its edges is held at its extremes, but for a free-form face: there it
/// is the box of all its control points. Points of an edge that strays from a surface were moved
/// onto it, and an edge can end beside its curve: the box is widened by as much (C19 B, C).
/// `None` where nothing is known, also where the face has no domain to tell its inside by (D).
fn outer(rays: &RayCaster<'_>, face: usize) -> Option<Held> {
    let part = rays.part;
    part.classification_domain(face)?;
    let mut b = rays.face_boxes[face];
    let mut pad = rays.edge_tol;
    for e in part.face_edges(face) {
        let strays = (part.edge_faces()[e].iter())
            .flat_map(|&f| part.edge_deviation(f))
            .filter(|d| d.0 == e)
            .fold(0., |m: f64, d| m.max(d.1));
        pad = pad.max(rays.edge_tol + 2. * strays + ends_off(part, e));
    }
    for e in part.face_edges(face) {
        let Curve::Nurbs(c) = &part.edges[e].curve else {
            continue;
        };
        // Whether such a face bulges past its edges is told by their points.
        let bulges = matches!(
            part.faces[face].surface,
            Surface::Cone { .. } | Surface::Sphere { .. } | Surface::Torus { .. }
        );
        let held = (c.control_points().iter()).all(|&p| b.contains(p, pad));
        if (bulges || !held) && !followed(part, e) {
            return None;
        }
    }
    match &part.faces[face].surface {
        Surface::Freeform { surface, .. } => {
            (surface.control_points.iter().flatten()).for_each(|&p| b.add(p));
        }
        Surface::Offset(_) | Surface::Other { .. } => return None,
        _ => {}
    }
    let bounds = widened(&b, pad);
    Some(Held { face, bounds, pad })
}

fn widened(b: &Bounds, by: f64) -> Bounds {
    Bounds {
        min: b.min.map(|x| x - by),
        max: b.max.map(|x| x + by),
    }
}

/// How far the ends of an edge lie from its curve there.
fn ends_off(part: &crate::Part, edge: usize) -> f64 {
    let e = &part.edges[edge];
    let (a, b) = part.edge_interval(edge);
    let off = |t: f64, p: V3| geom::dist(e.curve.value(t), p);
    off(a, e.start).max(off(b, e.end))
}

/// Whether the points on an edge surely follow its curve: the sampler can stop before it has
/// shown that (C19 A).
fn followed(part: &crate::Part, edge: usize) -> bool {
    let e = &part.edges[edge];
    let closed = e.is_closed();
    crate::sampling::sample_proved(&e.curve, e.start, e.end, e.same_sense, closed).1
}

/// A face in its box.
#[derive(Clone, Copy)]
struct Held {
    face: usize,
    bounds: Bounds,
    /// How far the face may reach past the points on its edges.
    pad: f64,
}

impl Held {
    /// Whether the face can have a part in a box: its own box does, and its surface comes as near
    /// to the middle as the corners are (K1).
    fn reaches(&self, part: &crate::Part, region: &Bounds) -> bool {
        let b = &self.bounds;
        (0..3).all(|k| b.min[k] <= region.max[k] && region.min[k] <= b.max[k])
            && least_gap(&part.faces[self.face].surface, region.centre())
                <= 0.5 * region.diagonal() + self.pad + SLACK
    }
}

/// A solid with its faces in their boxes.
struct Whole<'a> {
    solid: &'a Classifier<'a>,
    faces: Vec<Held>,
    /// Surely holds the solid.
    outer: Bounds,
    /// Whether the solid may be told to be absent from a box at all: every face is flat, round or
    /// conical. Which part of another surface a face is can be read wrongly (#933, #992). Then so can
    /// the side of a point far from it, and the solid's own box can be too small.
    plain: bool,
}

impl<'a> Whole<'a> {
    fn of(solid: &'a Classifier<'a>) -> Option<Self> {
        let rays = solid.rays();
        let faces: Vec<Held> = (rays.faces.iter())
            .map(|&f| outer(rays, f))
            .collect::<Option<_>>()?;
        let mut all = Bounds::empty();
        faces.iter().for_each(|f| all.merge(&f.bounds));
        let plain = faces.iter().all(|f| {
            let surface = &rays.part.faces[f.face].surface;
            Shape::of(surface).is_some() || matches!(surface, Surface::Cone { .. })
        });
        Some(Self {
            solid,
            faces,
            outer: all,
            plain,
        })
    }

    /// The volume of one whole, valid solid with no coordinate too large (R4): else nothing told
    /// of it counts.
    fn volume(&self) -> Option<f64> {
        let rays = self.solid.rays();
        let part = rays.part;
        let id = part.faces[*rays.faces.first()?].solid?;
        if rays.faces != part.solids.get(id)?.faces || !part.solid_is_valid(id) {
            return None;
        }
        let mut ends = self.outer.min.iter().chain(&self.outer.max);
        if ends.any(|x| x.abs() > LARGEST) {
            return None;
        }
        part.solid_mass(id).map(|m| m.0).filter(|&v| v > 0.)
    }

    fn near<'b>(&'b self, region: &'b Bounds) -> impl Iterator<Item = &'b Held> {
        (self.faces.iter()).filter(|f| f.reaches(self.solid.rays().part, region))
    }

    /// Whether the solid has nothing in a box that no face of it reaches: then all of the box is
    /// on one side. That is only told of a solid whose faces are all of a plain kind: by a part past
    /// its own box, or by two places (K2).
    fn leaves(&self, region: &Bounds) -> bool {
        let own = &self.outer;
        let beyond = |k: usize| region.min[k] < own.min[k] || region.max[k] > own.max[k];
        let c = region.centre();
        let other =
            [0, 1, 2].map(|k| c[k] + [0.31, -0.23, 0.17][k] * (region.max[k] - region.min[k]));
        self.plain
            && ((0..3).any(beyond)
                || [c, other]
                    .iter()
                    .all(|&p| self.solid.classify(p) == State::Out))
    }
}

/// A point's distance from a surface at least; 0 where nothing is known.
fn least_gap(surface: &Surface, p: V3) -> f64 {
    let round = |f: &Frame| {
        let l = f.to_local(p);
        (l[0].hypot(l[1]), l[2])
    };
    // What is turned about an axis is measured in the half plane through the point. What lies in
    // the other half counts too: a cone past its tip, a torus that cuts itself.
    let either = |gap: &dyn Fn(f64) -> f64, r: f64| gap(r).abs().min(gap(-r).abs());
    match surface {
        Surface::Plane { frame } => round(frame).1.abs(),
        Surface::Cylinder { frame, radius } => (round(frame).0 - radius).abs(),
        Surface::Cone {
            frame,
            radius,
            semi_angle,
        } => {
            let (r, z) = round(frame);
            let (sin, cos) = semi_angle.sin_cos();
            either(&|r| (r - radius) * cos - z * sin, r)
        }
        Surface::Sphere { frame, radius } => {
            let (r, z) = round(frame);
            (r.hypot(z) - radius).abs()
        }
        Surface::Torus {
            frame,
            major,
            minor,
        } => {
            let (r, z) = round(frame);
            either(&|r| (r - major).hypot(z) - minor, r)
        }
        Surface::Freeform { .. } | Surface::Offset(_) | Surface::Other { .. } => 0.,
    }
}

struct Near {
    face: usize,
    bounds: Bounds,
    shape: Shape,
    /// 1 where the shape's normal leaves the solid, else -1.
    sense: f64,
    /// Points on the face, clear of its edges.
    points: Vec<V3>,
}

struct Body<'a> {
    rays: &'a RayCaster<'a>,
    /// Nothing of the solid lies outside.
    outer: Bounds,
    /// All its faces that reach here are near ones: a point is asked nowhere else.
    region: Bounds,
    near: Vec<Near>,
    /// The points of all near faces.
    points: Vec<V3>,
    /// Closer than this to an edge, a point's place on a face is not certain.
    clear: f64,
    /// The booked edges' length and the number of corners near (section 7).
    edges: f64,
    corners: usize,
}

impl<'a> Body<'a> {
    fn of(whole: &'a Whole<'a>, region: &Bounds) -> Option<Self> {
        let solid = whole.solid;
        let rays = solid.rays();
        let part = rays.part;
        let mut body = Self {
            rays,
            outer: whole.outer,
            region: *region,
            near: Vec::new(),
            points: Vec::new(),
            clear: (4. * rays.edge_tol).max(1e-4),
            edges: 0.,
            corners: 0,
        };
        let faces: Vec<&Held> = whole.near(region).collect();
        if faces.len() > MAX_NEAR {
            return None;
        }
        for &Held {
            face: f, bounds, ..
        } in faces
        {
            let face = &part.faces[f];
            let shape = Shape::of(&face.surface).filter(Shape::fits)?;
            let sense = if face.reversed { -1. } else { 1. };
            let mut near = Near {
                face: f,
                bounds,
                shape,
                sense,
                points: Vec::new(),
            };
            let whole = body.extent(&near, &shape, region);
            if whole.iter().any(|r| r.0 > r.1) {
                continue;
            }
            // Its box reaches here, but not the face.
            let Some(points) = body.points_on(&near, whole, region) else {
                continue;
            };
            near.points = points;
            // The solid's own sides must be told alike by counting crossings.
            if let Some(&p) = near.points.get(near.points.len() / 2) {
                let n = scale(shape.normal(p)?, sense * BESIDE.0);
                if solid.classify(add(p, n)) != State::Out || solid.classify(sub(p, n)) != State::In
                {
                    return None;
                }
            }
            body.near.push(near);
        }
        body.points = body.near.iter().flat_map(|n| n.points.clone()).collect();
        body.book_edges()?;
        Some(body)
    }

    /// Whether an edge has a part in the region.
    fn reaches(&self, edge: usize) -> bool {
        let samples = &self.rays.part.edges[edge].samples;
        let (region, pad) = (&self.region, self.clear);
        // Stretch by stretch: a circle's box holds all it runs round.
        let near = |w: &[V3]| {
            (0..3).all(|k| {
                let (lo, hi) = (w[0][k].min(w[1][k]), w[0][k].max(w[1][k]));
                lo - pad <= region.max[k] && hi + pad >= region.min[k]
            })
        };
        samples.len() < 2 || samples.windows(2).any(near)
    }

    /// Counts the near corners (section 4 d), and the length of near edges that aren't shown to
    /// be convex or to be touch lines (section 4 c, C2).
    fn book_edges(&mut self) -> Option<()> {
        let part = self.rays.part;
        let (about, reach) = (self.region.centre(), self.region.diagonal());
        let mut edges: Vec<usize> = (self.near.iter())
            .flat_map(|n| part.face_edges(n.face))
            .collect();
        edges.sort_unstable();
        edges.dedup();
        // Before their points tell which of them are near (C19 A, B).
        if (edges.iter()).any(|&e| ends_off(part, e) > COORD_FLOOR || !followed(part, e)) {
            return None;
        }
        edges.retain(|&e| self.reaches(e));
        let mut corners = Vec::new();
        for e in edges {
            let edge = &part.edges[e];
            corners.extend([edge.vertices.0, edge.vertices.1]);
            let (f, g) = match part.edge_faces()[e][..] {
                [f, g] => (f, g),
                // The seam of a round wall: no edge of it.
                [f] if matches!(part.faces[f].surface, Surface::Cylinder { .. }) => {
                    continue;
                }
                _ => return None,
            };
            let of = |f: usize| Shape::of(&part.faces[f].surface).filter(Shape::fits);
            let (one, two) = (of(f)?, of(g)?);
            let smooth = if one.same(&two, about, reach, LYING.0) {
                Some(one.split(edge)?)
            } else {
                one.touch(&two, about, reach)?
            };
            let (places, lengths) = self.places(e);
            if let Some(shape) = smooth {
                // A touch line, or a wall split along an edge: booked narrow enough to count for
                // nothing (R3b). Else it is straight, or a circle the text takes.
                if stray(part, e, &shape) > seam(LYING.0) {
                    self.edges += lengths.iter().sum::<f64>();
                }
                continue;
            }
            // The least sine between the walls in each stretch: it changes by at most as much as
            // both bend (C15).
            let bend = 1. / one.radius() + 1. / two.radius();
            let sine = |p: V3| Some(norm(cross(one.normal(p)?, two.normal(p)?)));
            let sines: Vec<f64> = places.iter().map(|&p| sine(p)).collect::<Option<_>>()?;
            let least = |i: usize| sines[i].min(sines[i + 1]) - bend * lengths[i];
            let stretches = 0..lengths.len();
            if stretches.clone().all(|i| least(i) > 0.02) && self.convex(e, [(f, one), (g, two)]) {
                continue;
            }
            for i in stretches {
                // The line bends at most this much (C14). Where that can't be said: what lies as
                // far as T from any connected curve has at most this surface (C18).
                let gentle = least(i) > 0. && bend * SMALLEST <= least(i);
                self.edges += lengths[i] * if gentle { 1. } else { 3. };
                self.corners += usize::from(!gentle);
            }
        }
        corners.sort_unstable();
        corners.dedup();
        self.corners += corners.len();
        Some(())
    }

    /// Places along an edge, close enough together to follow how its walls lie to each other, and
    /// at least the length from each to the next: for a spline by its greatest speed there (C18).
    fn places(&self, edge: usize) -> (Vec<V3>, Vec<f64>) {
        const N: usize = 256;
        let curve = &self.rays.part.edges[edge].curve;
        let (a, b) = self.rays.part.edge_interval(edge);
        let at = |i: usize| a + (b - a) * i as f64 / N as f64;
        let places: Vec<V3> = (0..=N).map(|i| curve.value(at(i))).collect();
        let length = |i: usize| {
            let chord = 1.05 * geom::dist(places[i], places[i + 1]);
            match curve {
                Curve::Nurbs(c) => {
                    chord.max(fastest(c, at(i), at(i + 1)) * (at(i + 1) - at(i)).abs())
                }
                _ => chord,
            }
        };
        let lengths = (0..N).map(length).collect();
        (places, lengths)
    }

    /// Whether both walls of an edge run back from it. They do all along if they do anywhere, for
    /// walls that are nowhere tangent.
    fn convex(&self, edge: usize, walls: [(usize, Shape); 2]) -> bool {
        let part = self.rays.part;
        let curve = &part.edges[edge].curve;
        let (a, b) = part.edge_interval(edge);
        let out = |(f, s): (usize, Shape), p: V3| {
            let sense = if part.faces[f].reversed { -1. } else { 1. };
            Some(scale(s.normal(p)?, sense))
        };
        let step = 2.5 * self.clear;
        let runs_back = |share: f64| {
            let p = curve.value(a + (b - a) * share);
            let (n, m) = (out(walls[0], p)?, out(walls[1], p)?);
            let back = |(f, s): (usize, Shape), n: V3, m: V3| {
                let back = unit(sub(scale(n, dot(n, m)), m))?;
                let on = |by: f64| {
                    let q = add(p, scale(back, by));
                    self.on_face(f, s.at(s.place(q)))
                };
                Some(on(step)? && !on(-step)?)
            };
            Some(back(walls[0], n, m)? && back(walls[1], m, n)?)
        };
        [0.13, 0.37, 0.61, 0.87]
            .into_iter()
            .all(|t| runs_back(t) == Some(true))
    }

    /// Whether no face comes into the core, though the surface of one does: next to its place
    /// there no edge runs, and that place isn't on the face (K3).
    fn misses(&self, core: &Bounds) -> bool {
        let (c, half) = (core.centre(), 0.5 * core.diagonal());
        self.near.iter().all(|n| {
            if least_gap(&self.rays.part.faces[n.face].surface, c) > half + SLACK {
                return true;
            }
            // All of the surface in the core lies this near the place, in one part.
            let round = 2. * half + SLACK;
            let place = n.shape.at(n.shape.place(c));
            let mut edges = self.rays.part.face_edges(n.face).into_iter();
            4. * round <= n.shape.radius()
                && !edges.any(|e| {
                    self.rays
                        .polyline_within(e, place, 1.1 * round + self.clear)
                })
                && !self.rays.claims(n.face, place)
        })
    }

    /// Points of a face in the region, found by halving: the region can be as thin as a contact.
    /// `None` where the face's surface is shown not to reach it.
    fn points_on(&self, near: &Near, whole: Patch, region: &Bounds) -> Option<Vec<V3>> {
        let mut points = Vec::new();
        let mut reaches = false;
        let mut todo = std::collections::VecDeque::from([(whole, 0)]);
        let mut looked = 0;
        while let Some((cell, depth)) = todo.pop_front() {
            looked += 1;
            if looked > 6_000 || points.len() >= 48 {
                reaches = true;
                break;
            }
            let b = near.shape.position(cell)[0];
            if (0..3).any(|k| b[k].0 > region.max[k] || b[k].1 < region.min[k]) {
                continue;
            }
            let p = near.shape.at(cell.map(|c| 0.5 * (c.0 + c.1)));
            if region.contains(p, 0.) && self.on_face(near.face, p) == Some(true) {
                points.push(p);
            }
            reaches |= depth >= 24 || !points.is_empty();
            if depth < 24 {
                let turn = near.shape.turn();
                let size = [turn * (cell[0].1 - cell[0].0), cell[1].1 - cell[1].0];
                let k = usize::from(size[1] > size[0]);
                let at = cell[k].0 + 0.4871 * (cell[k].1 - cell[k].0);
                let (mut a, mut b) = (cell, cell);
                a[k].1 = at;
                b[k].0 = at;
                todo.extend([(a, depth + 1), (b, depth + 1)]);
            }
        }
        reaches.then_some(points)
    }

    /// The range of a face's parameters within the region.
    fn extent(&self, near: &Near, shape: &Shape, region: &Bounds) -> Patch {
        let along = |n: V3, o: V3| {
            let (a, b) = span(&[near.bounds], n);
            let (c, d) = span(&[*region], n);
            let base = dot(o, n);
            Range(a.max(c) - base, b.min(d) - base)
        };
        match *shape {
            Shape::Flat(f) => [along(f.x, f.origin), along(f.y, f.origin)],
            // From an odd angle, so that no cell ends on a seam or a quarter.
            Shape::Round(f, _) => [Range(0.1234567, 0.1234567 + TAU), along(f.z, f.origin)],
        }
    }

    /// Whether a point of a face's surface lies on the face; `None` too close to an edge.
    fn on_face(&self, face: usize, p: V3) -> Option<bool> {
        let part = self.rays.part;
        let mut beside = None;
        for e in part.face_edges(face) {
            // The seam of a round wall is no edge of it.
            if matches!(part.edge_faces()[e][..], [_]) {
                if self
                    .rays
                    .polyline_within(e, p, 4. * self.rays.edge_tol.min(COORD_FLOOR))
                {
                    return None;
                }
            } else if self.rays.polyline_within(e, p, 3. * self.clear)
                && beside.replace(e).is_some()
            {
                // Two edges near: only clear of both.
                let near = |e: usize| self.rays.polyline_within(e, p, self.clear);
                let clear = !part.face_edges(face).into_iter().any(near);
                return clear.then(|| self.rays.claims(face, p));
            }
        }
        match beside {
            Some(e) if self.rays.polyline_within(e, p, self.clear) => {
                self.rays.claims(face, self.away(face, e, p)?).into()
            }
            _ => Some(self.rays.claims(face, p)),
        }
    }

    /// A point beside one edge, moved straight away from it to where the polyline of the edge
    /// tells its side too. The exact curve has no point as close on the way: the side is the same.
    fn away(&self, face: usize, edge: usize, p: V3) -> Option<V3> {
        let part = self.rays.part;
        let curve = &part.edges[edge].curve;
        let foot = |p: V3| curve.value(curve.parameter(p));
        let c = foot(p);
        let far = geom::dist(p, c);
        // The wall may end this far beside the edge (section 6). And the foot must be the one the
        // polyline shows, of its only stretch near.
        if far <= BESIDE.1 || far > self.clear + self.rays.edge_tol {
            return None;
        }
        let samples = &part.edges[edge].samples;
        let near = |w: &[V3]| {
            let (d, e) = (sub(w[1], w[0]), sub(p, w[0]));
            let t = (dot(e, d) / dot(d, d).max(f64::MIN_POSITIVE)).clamp(0., 1.);
            norm(sub(e, scale(d, t))) <= 3. * self.clear
        };
        let near: Vec<bool> = samples.windows(2).map(near).collect();
        let stretches = near.windows(2).filter(|w| w[0] != w[1]).count() + usize::from(near[0]);
        if stretches > 2 {
            return None;
        }
        let q = add(c, scale(sub(p, c), 2. * self.clear / far));
        let shape = Shape::of(&part.faces[face].surface)?;
        let q = shape.at(shape.place(q));
        let same = geom::dist(foot(q), c) <= far.min(0.1 * self.clear)
            && geom::dist(q, foot(q)) >= 1.9 * self.clear
            && !self.rays.polyline_within(edge, q, self.clear);
        same.then_some(q)
    }

    /// Whether a point in the region lies inside the solid.
    fn holds(&self, p: V3) -> Option<bool> {
        if !self.outer.contains(p, 0.) {
            return Some(false);
        }
        if !self.region.contains(p, 0.) {
            return None;
        }
        // Straight to a face, where it has a foot: the region can be as thin as a contact, and
        // other points of it at a flat angle.
        let foot = |n: &Near| {
            let foot = add(p, scale(n.shape.normal(p)?, -n.shape.off(p)));
            // (On a cylinder that is the foot to second order; its place is made exact.)
            let foot = match n.shape {
                Shape::Flat(_) => foot,
                Shape::Round(..) => n.shape.at(n.shape.place(p)),
            };
            let far = geom::dist(p, foot);
            (self.region.contains(foot, 0.) && self.on_face(n.face, foot) == Some(true))
                .then(|| self.first_met(p, foot, far))?
        };
        if let Some(told) = self.near.iter().find_map(foot) {
            return Some(told);
        }
        let far = |&i: &usize| geom::dist(p, self.points[i]);
        let mut order: Vec<usize> = (0..self.points.len()).collect();
        let few = order.len().min(8);
        if few < order.len() {
            order.select_nth_unstable_by(few, |a, b| far(a).total_cmp(&far(b)));
        }
        order[..few].sort_by(|a, b| far(a).total_cmp(&far(b)));
        // Near ones first, then some from all over.
        let step = (order.len() / 12).max(1);
        (0..few)
            .chain((few..order.len()).step_by(step))
            .map(|i| order[i])
            .find_map(|i| self.first_met(p, self.points[i], far(&i)))
    }

    /// The side the first near face on a segment shows; `None` where a face is met near an edge
    /// or at a flat angle, or the segment runs beside one.
    fn first_met(&self, p: V3, to: V3, far: f64) -> Option<bool> {
        let dir = unit(sub(to, p)).filter(|_| far > 0.)?;
        // Where each is met, whether from inside, and whether its sides were checked.
        let mut met: Vec<(f64, bool, bool)> = Vec::new();
        for n in &self.near {
            let hits: Vec<f64> = match n.shape {
                Shape::Flat(f) => {
                    let (h, slope) = (n.shape.off(p), dot(dir, f.z));
                    if slope.abs() < 1e-2 {
                        // Beside the plane all along, or not clear of it.
                        let end = n.shape.off(to);
                        if h.abs().min(end.abs()) > COORD_FLOOR && h.signum() == end.signum() {
                            continue;
                        }
                        return None;
                    }
                    vec![-h / slope]
                }
                Shape::Round(f, r) => {
                    let d = sub(p, f.origin);
                    let flat = |a: V3| sub(a, scale(f.z, dot(a, f.z)));
                    let (d, e) = (flat(d), flat(dir));
                    let (a, b, c) = (dot(e, e), dot(d, e), dot(d, d) - r * r);
                    if a < 1e-4 {
                        if (c / (2. * r)).abs() > 0.02 * far + COORD_FLOOR {
                            continue;
                        }
                        return None;
                    }
                    let q = b * b - a * c;
                    // Past the wall, by a margin.
                    if q < -1e-2 * a * r * r {
                        continue;
                    }
                    if q < 1e-2 * a * r * r {
                        // At a flat angle: only where it happens does it matter.
                        let t = -b / a;
                        let about = 0.2 * r / a.sqrt();
                        if t + about < 0. || t - about > far {
                            continue;
                        }
                        return None;
                    }
                    let q = q.sqrt();
                    vec![(-b - q) / a, (-b + q) / a]
                }
            };
            for t in hits {
                if t < 0. - COORD_FLOOR || t > far + COORD_FLOOR {
                    continue;
                }
                let at = add(p, scale(dir, t));
                if !self.rays.face_boxes[n.face].contains(at, self.clear) {
                    continue;
                }
                if !self.on_face(n.face, at)? {
                    continue;
                }
                // The point asked must be clear of the face itself.
                if t < COORD_FLOOR {
                    return None;
                }
                let out = dot(n.shape.normal(at)?, dir) * n.sense;
                met.push((t, out > 0., !n.points.is_empty()));
            }
        }
        let first = *met.iter().min_by(|a, b| a.0.total_cmp(&b.0))?;
        // Two walls that lie on each other show both sides (U1).
        let both = (met.iter()).any(|m| m.0 - first.0 <= COORD_FLOOR && m.1 != first.1);
        // Only a face whose sides were checked tells.
        (!both && first.2).then_some(first.1)
    }
}

/// What a face of one solid is cut by.
struct Cut<'a> {
    /// The area booked so far (section 7).
    left_out: Cell<f64>,
    /// Points of pieces already settled.
    settled_at: std::cell::RefCell<Vec<([f64; 2], Way)>>,
    /// Places looked at in search of one that can be told: they count as cells.
    looked: Cell<usize>,
    on: Shape,
    lines: Vec<Line>,
    /// The other solid's surfaces, each with its line.
    others: Vec<(Shape, usize)>,
    body: &'a Body<'a>,
    other: &'a Body<'a>,
    near: &'a Near,
}

/// How the lines are taken in a cell: which run along the wall (ON), and within how much.
#[derive(Clone, Debug, Default)]
struct Way {
    loose: Vec<usize>,
    eta: f64,
}

/// Why a cell isn't done.
enum Left {
    Divide,
    Refuse,
    /// Not told, though nothing speaks against it.
    Unknown,
}

impl<'a> Cut<'a> {
    fn of(
        near: &'a Near,
        body: &'a Body<'a>,
        other: &'a Body<'a>,
        region: &Bounds,
    ) -> Option<Self> {
        let part = body.rays.part;
        let shape = near.shape;
        let on = {
            let near = body.near.iter().chain(&other.near);
            shape.along(&near.map(|n| n.shape).collect::<Vec<_>>())
        };
        let (about, reach) = (region.centre(), region.diagonal());
        let mut lines: Vec<Line> = Vec::new();
        let mut take = |line: Line| {
            // One within round-off.
            let known = (lines.iter()).position(|l| l.shape.same(&line.shape, about, reach, SLACK));
            let i = known.unwrap_or(lines.len());
            if let Some(l) = lines.get_mut(i) {
                l.other |= line.other;
                l.smooth |= line.smooth;
                l.edge = match (l.edge, line.edge) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    (a, b) => a.or(b),
                };
            } else {
                lines.push(line);
            }
            i
        };
        let others = (other.near.iter())
            .map(|n| {
                let line = Line {
                    shape: n.shape,
                    edge: None,
                    smooth: false,
                    other: true,
                };
                (n.shape, take(line))
            })
            .collect();
        for e in part.face_edges(near.face) {
            if !body.reaches(e) {
                continue;
            }
            let edge = &part.edges[e];
            let own = stray(part, e, &on);
            for &f in part.edge_faces()[e].iter().filter(|&&f| f != near.face) {
                // A neighbour that isn't flat or round has no edge near, or this face stays open.
                let s = Shape::of(&part.faces[f].surface).filter(Shape::fits)?;
                let theirs = stray(part, e, &s);
                if own.max(theirs) > COORD_FLOOR {
                    return None;
                }
                let split = on.same(&s, about, reach, LYING.0);
                let (shape, by, smooth) = if split {
                    // A face split along an edge: the neighbour runs on in the same surface.
                    let shape = on.split(edge)?;
                    (shape, stray(part, e, &shape), true)
                } else if let Some(plane) = on.touch(&s, about, reach)? {
                    // R5 a: the edge against the touch line itself.
                    (plane, stray(part, e, &plane), true)
                } else {
                    // R5 b.
                    (s, 2. * (own + theirs), false)
                };
                if by > BESIDE.1 {
                    return None;
                }
                take(Line {
                    shape,
                    edge: Some(by),
                    smooth,
                    other: false,
                });
            }
        }
        Some(Self {
            left_out: Cell::new(0.),
            looked: Cell::new(0),
            settled_at: std::cell::RefCell::default(),
            on,
            lines,
            others,
            body,
            other,
            near,
        })
    }

    /// Whether just inside every piece of the face that reaches the core the other solid is absent.
    /// *fits*: whether the area booked here so far isn't too much.
    fn proved(&self, core: &Bounds, cells: &mut usize, fits: &dyn Fn(f64) -> bool) -> bool {
        let mut whole = self.body.extent(self.near, &self.on, core);
        if whole.iter().any(|r| r.0 > r.1) {
            return true;
        }
        // Past the face, by odd shares: a line on the border of a cell can't be told. Not so far
        // that a cell leaves the region (S2).
        let room = 0.4 * (core.min[0] - self.body.region.min[0] - BESIDE.0);
        for r in &mut whole {
            let wide = r.1 - r.0 + 0.1;
            *r = Range(
                r.0 - (0.0237 * wide).min(0.79 * room),
                r.1 + (0.0311 * wide).min(room),
            );
        }
        let [mut u, v] = whole;
        if let Shape::Round(..) = self.on {
            u = Range(0.1234567, 0.1234567 + TAU);
        }
        let parts = if matches!(self.on, Shape::Round(..)) {
            7
        } else {
            1
        };
        let step = (u.1 - u.0) / parts as f64;
        let mut todo: Vec<Patch> = (0..parts)
            .map(|k| [Range(u.0 + step * k as f64, u.0 + step * (k + 1) as f64), v])
            .collect();
        let turn = self.on.turn();
        while let Some(cell) = todo.pop() {
            *cells += 1 + self.looked.take();
            if *cells > MAX_CELLS || !fits(self.left_out.get()) {
                return false;
            }
            let p = self.on.position(cell)[0];
            if (0..3).any(|k| p[k].0 > core.max[k] || p[k].1 < core.min[k]) {
                continue;
            }
            let region = &self.body.region;
            let known = (0..3)
                .all(|k| p[k].0 >= region.min[k] + BESIDE.0 && p[k].1 <= region.max[k] - BESIDE.0);
            let told = if known {
                self.settled(cell)
            } else {
                // S2.
                Err(Left::Divide)
            };
            match told {
                Ok(()) => {}
                Err(Left::Refuse) => return false,
                Err(Left::Divide | Left::Unknown) => {
                    let size = [turn * (cell[0].1 - cell[0].0), cell[1].1 - cell[1].0];
                    let k = if known { self.across(cell) } else { None }
                        .unwrap_or(usize::from(size[1] > size[0]));
                    if size[k] <= TOUCH {
                        self.leave_out_wide(size[0] * size[1], cell);
                        continue;
                    }
                    // Off the middle, so that a line on it doesn't follow the cells' sides.
                    let at = cell[k].0 + 0.4871 * (cell[k].1 - cell[k].0);
                    let (mut a, mut b) = (cell, cell);
                    a[k].1 = at;
                    b[k].0 = at;
                    todo.extend([a, b]);
                }
            }
        }
        true
    }

    /// The way across the lines in a cell, if they run along one of its sides: dividing it along
    /// them tells nothing.
    fn across(&self, cell: Patch) -> Option<usize> {
        let mut by = [0f64; 2];
        for l in &self.lines {
            let o = l.over(&self.on, cell);
            let level = l.level(LYING.0);
            if o.f.0 <= level && o.f.1 >= -level && !self.lies(l, &o, LYING.1) {
                for k in 0..2 {
                    by[k] = by[k].max(o.d[k].size() * (cell[k].1 - cell[k].0));
                }
            }
        }
        let k = usize::from(by[1] > by[0]);
        (by[k] > 4. * by[1 - k]).then_some(k)
    }

    fn leave_out(&self, area: f64) {
        self.left_out.set(self.left_out.get() + area);
    }

    /// Books a place that can be wider than beside a touch line: with the length of an edge in it
    /// (C2).
    fn leave_out_wide(&self, area: f64, cell: Patch) {
        let smooth = |l: &Line| {
            let f = l.over(&self.on, cell).f;
            let level = l.level(LYING.1) + R3B;
            l.smooth && f.0 <= level && f.1 >= -level
        };
        let length = self.on.turn() * (cell[0].1 - cell[0].0) + cell[1].1 - cell[1].0;
        let edges = self.lines.iter().filter(|l| smooth(l)).count();
        self.leave_out(area + PI * TOUCH * length * edges as f64);
    }

    /// [`Line::over`], with the range told by the sides or corners of the cell where the line's
    /// function only rises or falls.
    fn tight(&self, line: &Line, cell: Patch) -> Over {
        let mut over = line.over(&self.on, cell);
        let [p, q] = over.d.map(Range::sign);
        let fixed = |x: f64| Range(x, x);
        let ends: Vec<Range> = if p != 0. && q != 0. {
            [cell[0].0, cell[0].1]
                .into_iter()
                .flat_map(|u| [[u, cell[1].0], [u, cell[1].1]])
                .map(|at| Range::around(line.off(&self.on, at), SLACK))
                .collect()
        } else if p != 0. {
            [cell[0].0, cell[0].1]
                .map(|u| line.over(&self.on, [fixed(u), cell[1]]).f)
                .to_vec()
        } else if q != 0. {
            [cell[1].0, cell[1].1]
                .map(|v| line.over(&self.on, [cell[0], fixed(v)]).f)
                .to_vec()
        } else {
            return over;
        };
        let lo = ends.iter().map(|r| r.0).fold(f64::INFINITY, f64::min);
        let hi = ends.iter().map(|r| r.1).fold(f64::NEG_INFINITY, f64::max);
        over.f = Range(over.f.0.max(lo), over.f.1.min(hi));
        over
    }

    fn settled(&self, cell: Patch) -> Result<(), Left> {
        let turn = self.on.turn();
        let size = [turn * (cell[0].1 - cell[0].0), cell[1].1 - cell[1].0];
        let overs: Vec<Over> = self.lines.iter().map(|l| self.tight(l, cell)).collect();
        // The other solid's surfaces that lie on the wall all over the cell, and within how much.
        let mut way = Way {
            loose: Vec::new(),
            eta: LYING.0,
        };
        // Only those that aren't clear already: two that leave the wall beside each other would
        // else never both be told.
        loop {
            let near = |o: &Over| o.f.0 <= seam(way.eta) && o.f.1 >= -seam(way.eta);
            let more = (self.lines.iter().zip(&overs).enumerate())
                .find(|(i, (l, o))| !way.loose.contains(i) && near(o) && self.lies(l, o, LYING.1))
                .map(|(i, (_, o))| (i, o.f.size()));
            let Some((i, by)) = more else {
                break;
            };
            way.loose.push(i);
            way.eta = way.eta.max(by);
        }
        way.loose.sort_unstable();
        // The lines in the cell, each once, with their levels.
        let mut lines: Vec<(Line, Over, f64)> = Vec::new();
        for (i, (&line, &over)) in self.lines.iter().zip(&overs).enumerate() {
            let loose = way.loose.contains(&i);
            let level = match line.edge {
                // It lies on the wall, but the wall ends at it too.
                Some(_) if loose => line.level(way.eta),
                _ if loose => continue,
                _ => line.level(way.eta),
            };
            if over.f.0 > level || over.f.1 < -level {
                continue;
            }
            // R5+: the wall's edge may run anywhere here.
            if line.edge.is_some() && over.f.size() <= level {
                self.leave_out_wide(size[0] * size[1], cell);
                return Ok(());
            }
            if over.d.iter().all(|d| d.sign() == 0.) {
                return Err(Left::Divide);
            }
            // S6: one with a line already there, if all of both strips is as narrow as the
            // tolerance. Where |a - r b| <= by, |b| <= c gives |a| <= r c + by.
            let wider = lines.iter().enumerate().find_map(|(at, one)| {
                let strip = self.strip(cell, &[*one, (line, over, level)]);
                let [a, b] = [&one.0, &line].map(|l| l.over(&self.on, strip));
                let half = strip.map(|c| 0.5 * (c.1 - c.0));
                let same = (0..2).map(|k| a.d[k].0 * b.d[k].0).sum::<f64>().signum();
                let r = same * line_slope(&a, turn) / line_slope(&b, turn);
                let by = (0..2)
                    .map(|i| a.d[i].plus(b.d[i].times(-r)).size() * half[i])
                    .sum::<f64>()
                    + (a.mid - r * b.mid).abs()
                    + SLACK;
                let both = one.2.max(r.abs() * level + by);
                (2. * both / least_slope(&a, turn) <= TOUCH).then_some((at, both))
            });
            if let Some((at, both)) = wider {
                lines[at].2 = both;
                lines[at].0.smooth |= line.smooth;
            } else {
                lines.push((line, over, level));
            }
        }
        if lines.len() > 2 {
            return Err(Left::Divide);
        }
        // The side over which all lines are graphs.
        let graph = |k: usize| lines.iter().all(|(_, o, _)| o.d[k].sign() != 0.);
        let Some(k) = [1, 0].into_iter().find(|&k| graph(k)) else {
            return self.square(cell, &lines, &way).unwrap_or(Err(Left::Divide));
        };
        let (along, across) = (cell[1 - k], cell[k]);
        let place = |s: f64, t: f64| if k == 1 { [s, t] } else { [t, s] };
        let value = |i: usize, s: f64, t: f64| lines[i].0.off(&self.on, place(s, t));
        for (line, o, level) in &lines {
            // S1: its level lines rise or fall all along, or run from end to end of the cell.
            if o.d[1 - k].sign() == 0. {
                let side = |t: f64| {
                    let edge = if k == 1 {
                        [along, Range(t, t)]
                    } else {
                        [Range(t, t), along]
                    };
                    let f = line.over(&self.on, edge).f;
                    f64::from(i8::from(f.0 > *level) - i8::from(f.1 < -level))
                };
                if side(across.0) * side(across.1) != -1. {
                    return Err(Left::Divide);
                }
            }
        }
        // Between two lines that don't cross: the signs there, and the greatest width.
        let mut between: Option<(f64, f64)> = None;
        if let [(_, a, _), (_, b, _)] = lines[..] {
            // They cross at most once, or not at all, and so do their level lines.
            let steep = |o: &Over| {
                let d = o.d[k];
                o.d[1 - k].by(Range(1. / d.1, 1. / d.0)).times(-1.)
            };
            let (p, q) = (steep(&a), steep(&b));
            let once = p.0 > q.1 || q.0 > p.1;
            let mut ordered = || {
                let sign = a.d[k].sign() * b.d[k].sign();
                let r = sign * line_slope(&a, turn) / line_slope(&b, turn);
                let strip = self.strip(cell, &lines);
                let [a, b] = [0, 1].map(|i| lines[i].0.over(&self.on, strip));
                let by = (0..2)
                    .map(|i| a.d[i].plus(b.d[i].times(-r)).size() * 0.5 * (strip[i].1 - strip[i].0))
                    .sum::<f64>();
                let apart = (a.mid - r * b.mid).abs();
                between = Some((sign, (apart + by + SLACK) / least_slope(&a, turn)));
                apart > by + lines[0].2 + r.abs() * lines[1].2 + SLACK
            };
            if !ordered() && !once {
                return Err(Left::Divide);
            }
        }
        // The strips are booked, by the lines' least slopes.
        let whole = size[0] * size[1];
        for (line, o, level) in &lines {
            let least = o.d[k].0.abs().min(o.d[k].1.abs());
            let area = (2. * level / least * (along.1 - along.0) * turn).min(whole);
            let unit = if k == 0 { turn } else { 1. };
            if line.smooth && level / least * unit > R3B {
                self.leave_out_wide(area, cell);
            } else {
                self.leave_out(area);
            }
        }
        // The pieces by the lines' signs, outside their strips: the widest place of each, on a
        // grid along the side.
        const N: usize = 9;
        let mut found: [Option<(f64, f64, f64)>; 4] = [None; 4];
        for g in 0..N {
            let s = along.0 + (along.1 - along.0) * (g as f64 + 0.03) / (N as f64 - 0.94);
            for (key, wide, t) in pieces(&lines, across, &|i, t| value(i, s, t)) {
                if found[key].is_none_or(|(old, ..)| wide > old) {
                    found[key] = Some((wide, s, t));
                }
            }
        }
        // How much wider a piece can be between two places of the grid.
        let steepest = lines
            .iter()
            .map(|(_, o, _)| o.d[1 - k].size() / o.d[k].0.abs().min(o.d[k].1.abs()))
            .fold(0., f64::max);
        let unseen = 2. * steepest * (along.1 - along.0) / (N as f64 - 1.);
        let turn = |k: usize| if k == 0 { self.on.turn() } else { 1. };
        for (key, place_found) in found.iter().enumerate().take(1 << lines.len()) {
            let Some((wide, s, t)) = *place_found else {
                // Not on the grid. Every piece of the cell runs out to its border, for lines
                // that cross at most once close off none: so look there. One with no part on the
                // border outside the strips lies wholly in booked strips (S1).
                let Some((long, at)) = self.on_border(&lines, key, cell) else {
                    continue;
                };
                // A corner's tip here, but the piece may run on beyond the cell.
                match self.asked(at, &way) {
                    Err(Left::Unknown) if long <= TOUCH => return Err(Left::Divide),
                    told => told?,
                }
                continue;
            };
            if wide * turn(k) <= TOUCH {
                let side = |i: usize| if key >> i & 1 == 1 { 1. } else { -1. };
                let most = match between {
                    Some((sign, most)) if side(0) * side(1) * sign < 0. => most,
                    _ => f64::INFINITY,
                };
                if ((wide + unseen) * turn(k)).min(most) > TOUCH {
                    return Err(Left::Divide);
                }
                self.leave_out_wide(TOUCH * (size[0] + size[1]), cell);
                continue;
            }
            self.asked(place(s, t), &way)?;
        }
        Ok(())
    }

    /// A cell with two lines, one across each way. `None` where that isn't shown.
    ///
    /// Each line and its level lines run from side to side, and the lean of the one times that of
    /// the other is below 1: so they cross once, and each of the four pieces is one part that
    /// holds a corner of the cell. (From any point of it a way between the two leans leads there.)
    fn square(
        &self,
        cell: Patch,
        lines: &[(Line, Over, f64)],
        way: &Way,
    ) -> Option<Result<(), Left>> {
        let [one, two] = lines else {
            return None;
        };
        let across = |(_, o, _): &(Line, Over, f64), k: usize| o.d[k].sign() != 0.;
        // The first across the second side of the cell, the second across the first.
        let pair = match (across(one, 1), across(two, 0)) {
            (true, true) => [two, one],
            _ if across(one, 0) && across(two, 1) => [one, two],
            _ => return None,
        };
        let turn = self.on.turn();
        let size = [turn * (cell[0].1 - cell[0].0), cell[1].1 - cell[1].0];
        let mut lean = 1.;
        let mut booked = 0.;
        for (k, (line, o, level)) in pair.into_iter().enumerate() {
            let side = |t: f64| {
                let mut edge = cell;
                edge[k] = Range(t, t);
                let f = line.over(&self.on, edge).f;
                i8::from(f.0 > *level) - i8::from(f.1 < -level)
            };
            if side(cell[k].0) * side(cell[k].1) != -1 {
                return None;
            }
            let least = o.d[k].0.abs().min(o.d[k].1.abs());
            lean *= o.d[1 - k].size() / least;
            let unit = if k == 0 { turn } else { 1. };
            booked += (2. * level / least * unit * size[1 - k]).min(size[0] * size[1]);
            if line.smooth && level / least * unit > R3B {
                booked += PI * TOUCH * (size[0] + size[1]);
            }
        }
        if lean > 0.9 {
            return None;
        }
        // Half way from where they cross to each corner.
        let mut at = cell.map(|c| 0.5 * (c.0 + c.1));
        for _ in 0..8 {
            for (k, (line, ..)) in pair.iter().enumerate() {
                let f = |t: f64| {
                    let mut p = at;
                    p[k] = t;
                    line.off(&self.on, p)
                };
                at[k] = root(cell[k], &f)?;
            }
        }
        for corner in 0..4 {
            let end = [0, 1].map(|k| {
                if corner >> k & 1 == 1 {
                    cell[k].1
                } else {
                    cell[k].0
                }
            });
            let p = [0, 1].map(|k| 0.5 * (at[k] + end[k]));
            let same = pair.iter().all(|(line, _, level)| {
                let (f, g) = (line.off(&self.on, p), line.off(&self.on, end));
                f.signum() == g.signum() && f.abs() > *level + SLACK
            });
            if !same {
                return None;
            }
            match self.asked(p, way) {
                Ok(()) => {}
                Err(told) => return Some(Err(told)),
            }
        }
        self.leave_out(booked);
        Some(Ok(()))
    }

    /// The part of a cell all these lines stay in, told by their steepest slopes from where they
    /// are half way along it; the whole cell where that can't be told.
    /// With their levels, whose lines stay in it too.
    fn strip(&self, cell: Patch, lines: &[(Line, Over, f64)]) -> Patch {
        let mid = cell.map(|c| 0.5 * (c.0 + c.1));
        // How little a line leans on the side it is a graph over.
        let lean = |k: usize| {
            (lines.iter())
                .map(|(_, o, _)| {
                    let least = o.d[k].0.abs().min(o.d[k].1.abs());
                    if o.d[k].sign() == 0. {
                        f64::INFINITY
                    } else {
                        o.d[1 - k].size() / least * (cell[1 - k].1 - cell[1 - k].0) * 0.5
                    }
                })
                .fold(0., f64::max)
        };
        let across = |k: usize| cell[k].1 - cell[k].0;
        let k = usize::from(lean(1) / across(1) < lean(0) / across(0));
        let by = lean(k);
        if !by.is_finite() {
            return cell;
        }
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        let mut wide = 0f64;
        for (l, o, c) in lines {
            wide = wide.max(c / o.d[k].0.abs().min(o.d[k].1.abs()));
            let f = |t: f64| {
                let mut at = mid;
                at[k] = t;
                l.off(&self.on, at)
            };
            let Some(t) = root(cell[k], &f) else {
                return cell;
            };
            (lo, hi) = (lo.min(t), hi.max(t));
        }
        let pad = by * 1.001 + wide + 1e-9 * across(k);
        let mut strip = cell;
        strip[k] = Range((lo - pad).max(cell[k].0), (hi + pad).min(cell[k].1));
        strip
    }

    /// The longest stretch of a cell's border on which the lines have the signs of *key*, outside
    /// their strips, and its middle. Each level line meets a side at most once.
    fn on_border(
        &self,
        lines: &[(Line, Over, f64)],
        key: usize,
        cell: Patch,
    ) -> Option<(f64, [f64; 2])> {
        let mut best: Option<(f64, [f64; 2])> = None;
        for (k, x) in [
            (0, cell[1].0),
            (0, cell[1].1),
            (1, cell[0].0),
            (1, cell[0].1),
        ] {
            let at = |t: f64| if k == 0 { [t, x] } else { [x, t] };
            let turn = if k == 0 { self.on.turn() } else { 1. };
            for (here, wide, t) in pieces(lines, cell[k], &|i, t| lines[i].0.off(&self.on, at(t))) {
                let long = turn * wide;
                if here == key && best.is_none_or(|(old, _)| long > old) {
                    best = Some((long, at(t)));
                }
            }
        }
        best
    }

    /// Whether the piece a point lies in belongs to no part of the face, or the other solid is
    /// absent just inside it. Where the point is too near an edge to tell, the piece is followed
    /// to where it is wider.
    fn asked(&self, at: [f64; 2], way: &Way) -> Result<(), Left> {
        let turn = self.on.turn();
        // How far the nearest line is, about.
        let room = |at: [f64; 2]| {
            let cell = at.map(|x| Range(x, x));
            self.counted(way)
                .map(|l| {
                    let o = l.over(&self.on, cell);
                    let slope =
                        (0.5 * (o.d[0].0 + o.d[0].1) / turn).hypot(0.5 * (o.d[1].0 + o.d[1].1));
                    // Beside a line where a surface nearly touches, the slope is small.
                    l.off(&self.on, at).abs() / slope.max(1e-3)
                })
                .fold(1., f64::min)
        };
        let near = |p: [f64; 2], q: [f64; 2]| (turn * (p[0] - q[0])).hypot(p[1] - q[1]);
        if let Some(told) = self.told(at, way) {
            if told.is_ok() {
                self.settled_at.borrow_mut().push((at, way.clone()));
            }
            return told;
        }
        // A piece settled at another place.
        {
            let known = self.settled_at.borrow();
            let mut close: Vec<(f64, [f64; 2])> = Vec::new();
            // The last ones: the cells follow each other (U2).
            for (k, with) in known.iter().rev().take(256) {
                if with.loose != way.loose || with.eta > way.eta {
                    continue;
                }
                let k = *k;
                close.push((near(at, k), k));
                if close.len() > 6 {
                    close.sort_by(|a, b| a.0.total_cmp(&b.0));
                    close.truncate(3);
                }
            }
            close.sort_by(|a, b| a.0.total_cmp(&b.0));
            if close.iter().take(3).any(|&(_, k)| self.joined(at, k, way)) {
                return Ok(());
            }
        }
        // The widest place reached so far first.
        let mut reached = vec![(room(at), at, at)];
        let mut been: Vec<([f64; 2], f64)> = Vec::new();
        for _ in 0..400 {
            self.looked.set(self.looked.get() + 1);
            let Some(best) =
                (0..reached.len()).max_by(|&a, &b| reached[a].0.total_cmp(&reached[b].0))
            else {
                break;
            };
            let (here, at, from) = reached.swap_remove(best);
            if been.iter().any(|&(p, d)| near(p, at) < d) || !self.joined(from, at, way) {
                continue;
            }
            if let Some(told) = self.told(at, way) {
                if told.is_ok() {
                    self.settled_at.borrow_mut().push((at, way.clone()));
                }
                return told;
            }
            been.push((at, 0.3 * here));
            // Along the nearest line, for a piece that runs to a point there, and across it.
            let cell = at.map(|x| Range(x, x));
            // How far each line is, and which way it lies.
            let mut lines: Vec<(f64, [f64; 2])> = self
                .counted(way)
                .map(|l| {
                    let o = l.over(&self.on, cell);
                    let d = [
                        0.5 * (o.d[0].0 + o.d[0].1) / turn,
                        0.5 * (o.d[1].0 + o.d[1].1),
                    ];
                    let slope = d[0].hypot(d[1]).max(1e-3);
                    let to = -o.mid.signum() / slope;
                    (o.mid.abs() / slope, [to * d[0], to * d[1]])
                })
                .collect();
            lines.sort_by(|a, b| a.0.total_cmp(&b.0));
            let across = lines.first().map_or([0., 1.], |l| l.1);
            let along = [across[1], -across[0]];
            // Between two lines, to the middle first: from there it is furthest to see.
            if let [(near, there), (far, back), ..] = lines[..]
                && there[0] * back[0] + there[1] * back[1] < -0.5
            {
                let by = 0.5 * (near - far);
                let to = [at[0] + by * there[0] / turn, at[1] + by * there[1]];
                let r = room(to);
                if r > 1.01 * here {
                    reached.push((r, to, at));
                }
            }
            let step = here.max(1e-7);
            for (step_to, sizes) in [
                (along, [8192., 2048., 512., 64.]),
                (across, [16., 4., 1., 0.4]),
            ] {
                let clear = self.body.clear;
                let far = sizes
                    .map(|k| k * step)
                    .into_iter()
                    .chain([2. * clear, 8. * clear]);
                for far in far.flat_map(|x| [x, -x]) {
                    let to = [at[0] + far * step_to[0] / turn, at[1] + far * step_to[1]];
                    // Across a line there may be more room, but that is another piece.
                    let same =
                        |l: &Line| l.off(&self.on, to).signum() == l.off(&self.on, at).signum();
                    let r = room(to);
                    if r > 0.3 * here && self.counted(way).all(same) {
                        reached.push((r, to, at));
                    }
                }
            }
        }
        Err(Left::Unknown)
    }

    /// Whether a surface of the other solid lies on the wall all over a cell (S6, R1+).
    fn lies(&self, line: &Line, over: &Over, eta: f64) -> bool {
        let turn = self.on.turn();
        line.other
            && over.f.size() <= eta
            && (over.d[0].size() / turn).max(over.d[1].size()) <= 0.05
    }

    /// The lines, but for those that run along the wall.
    fn counted(&self, way: &Way) -> impl Iterator<Item = &Line> {
        (self.lines.iter().enumerate())
            .filter(move |(i, _)| !way.loose.contains(i))
            .map(|(_, l)| l)
    }

    /// Whether a short way stays out of every line's strip: shown by bounds over boxes along it.
    /// A surface that lies on the wall must do so all the way.
    fn joined(&self, a: [f64; 2], b: [f64; 2], way: &Way) -> bool {
        // It stays in the region (S2): beyond it faces that aren't known may cross the wall. The
        // search goes far along a line, and on a round wall a way can bulge out between two places.
        let region = &self.body.region;
        let inside = |path: Patch, _: [f64; 2]| {
            let p = self.on.position(path)[0];
            (0..3).all(|k| {
                p[k].0 >= region.min[k] + COORD_FLOOR && p[k].1 <= region.max[k] - COORD_FLOOR
            })
        };
        // At the least limit, or at the greatest, for all lines alike.
        let clear = [way.eta, LYING.1].into_iter().any(|eta| {
            (self.lines.iter().enumerate()).all(|(i, l)| {
                self.along(a, b, &|path, step| {
                    let over = l.over(&self.on, path);
                    let level = if way.loose.contains(&i) {
                        if !self.lies(l, &over, eta) {
                            return false;
                        }
                        // The wall can end at it all the same.
                        let Some(own) = l.edge else {
                            return true;
                        };
                        own.max(seam(LYING.0))
                    } else {
                        l.level(eta)
                    };
                    // Along the way the line's function changes little where the way follows it.
                    let by = (over.d[0].times(step[0]))
                        .plus(over.d[1].times(step[1]))
                        .size();
                    over.f.0 > level || over.f.1 < -level || over.mid.abs() > by + level + SLACK
                })
            })
        });
        clear && self.along(a, b, &inside)
    }

    fn along(&self, a: [f64; 2], b: [f64; 2], holds: &dyn Fn(Patch, [f64; 2]) -> bool) -> bool {
        let mut todo = vec![(0., 1.)];
        let mut looked = 0;
        while let Some((s, t)) = todo.pop() {
            looked += 1;
            if looked > 64 {
                return false;
            }
            let at = |t: f64, k: usize| a[k] + t * (b[k] - a[k]);
            let path = [0, 1].map(|k| {
                let (p, q) = (at(s, k), at(t, k));
                Range(p.min(q), p.max(q))
            });
            let step = [0, 1].map(|k| 0.5 * (at(t, k) - at(s, k)));
            if path[0].1 - path[0].0 > 1. || !holds(path, step) {
                let m = 0.5 * (s + t);
                todo.extend([(s, m), (m, t)]);
            }
        }
        true
    }

    /// [`Self::asked`] at one point; `None` where it can't be told there.
    fn told(&self, at: [f64; 2], way: &Way) -> Option<Result<(), Left>> {
        let p = self.on.at(at);
        // S2.
        if !self.other.region.contains(p, -BESIDE.0) {
            return None;
        }
        let on_face = self.body.on_face(self.near.face, p);
        if on_face == Some(false) {
            return Some(Ok(()));
        }
        let n = scale(self.on.normal(p)?, -self.near.sense);
        // Well below every radius near, so no round wall's far side is reached (section 3, R1).
        let least = (self.others.iter()).fold(self.on.radius(), |r, (s, _)| r.min(s.radius()));
        let mut beside = BESIDE.0.min(0.01 * least);
        while beside >= BESIDE.1 {
            let q = add(p, scale(n, beside));
            // None of the other solid's surfaces between the wall and the point, but one that
            // lies on the wall.
            let free = |&(s, line): &(Shape, usize)| {
                way.loose.contains(&line) || s.clear_of(p, q, seam(way.eta.max(LYING.0)))
            };
            if self.others.iter().all(free) {
                // Where the other solid is absent, it doesn't matter whether the face reaches here.
                return match (self.other.holds(q)?, on_face) {
                    (false, _) => Some(Ok(())),
                    (true, Some(_)) => Some(Err(Left::Refuse)),
                    (true, None) => None,
                };
            }
            beside *= 0.4;
        }
        None
    }
}

/// The stretches of a side outside the strips of all lines: their signs, length and middle.
/// *value*: a line's function along the side, on which it rises or falls or keeps its sign.
fn pieces(
    lines: &[(Line, Over, f64)],
    side: Range,
    value: &dyn Fn(usize, f64) -> f64,
) -> Vec<(usize, f64, f64)> {
    let mut cuts = vec![side.0, side.1];
    for (i, (.., level)) in lines.iter().enumerate() {
        for level in [-level, *level] {
            cuts.extend(root(side, &|t| value(i, t) - level));
        }
    }
    cuts.sort_by(f64::total_cmp);
    let piece = |w: &[f64]| {
        let t = 0.5 * (w[0] + w[1]);
        let mut key = 0;
        for (i, (.., level)) in lines.iter().enumerate() {
            let f = value(i, t);
            if f.abs() <= *level {
                return None;
            }
            key |= usize::from(f > 0.) << i;
        }
        (w[1] > w[0]).then_some((key, w[1] - w[0], t))
    };
    cuts.windows(2).filter_map(piece).collect()
}

/// Where a function that changes its sign along a side does so.
fn root(side: Range, f: &dyn Fn(f64) -> f64) -> Option<f64> {
    let (mut a, mut b) = side.into();
    let first = f(a).signum();
    if first == f(b).signum() {
        return None;
    }
    for _ in 0..60 {
        let m = 0.5 * (a + b);
        if f(m).signum() == first {
            a = m;
        } else {
            b = m;
        }
    }
    Some(0.5 * (a + b))
}

/// The least slope over a cell, per length.
fn least_slope(o: &Over, turn: f64) -> f64 {
    let least = |r: Range| {
        if r.sign() == 0. {
            0.
        } else {
            r.0.abs().min(r.1.abs())
        }
    };
    (least(o.d[0]) / turn)
        .hypot(least(o.d[1]))
        .max(f64::MIN_POSITIVE)
}

fn line_slope(o: &Over, turn: f64) -> f64 {
    let mid = |r: Range| 0.5 * (r.0 + r.1);
    (mid(o.d[0]) / turn)
        .hypot(mid(o.d[1]))
        .max(f64::MIN_POSITIVE)
}

/// Whether a solid and a solid probe are proved to share nothing deeper than [`TOUCH`], but for
/// what [`HIDDEN`] allows beside edges.
pub(super) fn apart(solid: &Classifier<'_>, probe: &Probe<'_>) -> bool {
    let (Probe::Solid(tool), Some([])) = (probe, solid.members.as_deref()) else {
        return false;
    };
    let Some(id) = tool.faces.first().and_then(|&f| tool.part.faces[f].solid) else {
        return false;
    };
    if tool
        .part
        .solids
        .get(id)
        .is_none_or(|s| s.faces != tool.faces)
    {
        return false;
    }
    let turned = Classifier::for_solid(tool.part, id);
    let (Some(one), Some(two)) = (Whole::of(solid), Whole::of(&turned)) else {
        return false;
    };
    let both = Bounds {
        min: [0, 1, 2].map(|k| one.outer.min[k].max(two.outer.min[k])),
        max: [0, 1, 2].map(|k| one.outer.max[k].min(two.outer.max[k])),
    };
    if (0..3).any(|k| both.min[k] > both.max[k]) {
        return true;
    }
    let (Some(a), Some(b)) = (one.volume(), two.volume()) else {
        return false;
    };
    let allowed = (HIDDEN.0 * a.min(b)).min(HIDDEN.1);
    // What they share lies in any box round the overlap. A contact alone is a thin box, with few
    // points to ask from: a wider one is easier, if no other kind of face comes in with it. Where
    // that takes many boxes, a thin one takes fewer.
    let wide = (0.02 * one.outer.diagonal().min(two.outer.diagonal())).max(4. * BESIDE.0);
    let cover = |pad: f64| cores([&one, &two], widened(&both, pad), pad);
    let shown = |pad: f64, cores: Vec<Bounds>| apart_in([&one, &two], cores, pad, allowed);
    let (wide, thin) = (0.5 * wide, 2. * BESIDE.0);
    let mut first = cover(wide);
    if let Some(cores) = first.take_if(|c| c.len() == 1)
        && shown(wide, cores)
    {
        return true;
    }
    cover(thin).is_some_and(|c| shown(thin, c)) || first.is_some_and(|c| shown(wide, c))
}

/// The cores (section 1): boxes that together hold all the two solids can share. One where either
/// solid has nothing is left out (K2), and one with a face near that is neither flat nor cylindrical
/// is halved (K4). `None` where such a face stays near.
fn cores(solids: [&Whole<'_>; 2], all: Bounds, pad: f64) -> Option<Vec<Bounds>> {
    let (mut cores, mut todo, mut looked) = (Vec::new(), vec![all], 0);
    while let Some(core) = todo.pop() {
        looked += 1;
        let region = widened(&core, pad);
        if (solids.iter()).any(|s| s.near(&region).next().is_none() && s.leaves(&region)) {
            continue;
        }
        let taken = |s: &&Whole<'_>| {
            let part = s.solid.rays().part;
            (s.near(&region)).all(|f| Shape::of(&part.faces[f.face].surface).is_some())
        };
        if solids.iter().all(taken) {
            cores.push(core);
            continue;
        }
        if looked > MAX_BOXES {
            return None;
        }
        todo.extend(halves(&core, pad)?);
    }
    Some(cores)
}

/// Both halves of a box across its longest side, if that isn't shorter than *least*.
fn halves(core: &Bounds, least: f64) -> Option<[Bounds; 2]> {
    let k = geom::dominant_axis(sub(core.max, core.min));
    if core.max[k] - core.min[k] < least {
        return None;
    }
    let (mut a, mut b) = (*core, *core);
    a.max[k] = core.centre()[k];
    b.min[k] = a.max[k];
    Some([a, b])
}

/// What was booked over all cores (section 7, K6), and how many cells were looked at.
#[derive(Default)]
struct Booked {
    cells: usize,
    area: f64,
    length: f64,
    corners: usize,
}

impl Booked {
    /// Whether that, with this much more area, hides no more than is allowed (section 5): of all
    /// bodies with as much surface a ball holds the most.
    fn fits(&self, more: f64, allowed: f64) -> bool {
        let corners = 8. * PI * TOUCH * TOUCH * self.corners as f64;
        let surface = 1.005 * (self.area + more + PI * TOUCH * self.length) + corners;
        surface.powf(1.5) / (6. * PI.sqrt()) <= allowed
    }
}

fn apart_in(solids: [&Whole<'_>; 2], mut todo: Vec<Bounds>, pad: f64, allowed: f64) -> bool {
    let (mut booked, mut looked) = (Booked::default(), 0);
    while let Some(core) = todo.pop() {
        looked += 1;
        match apart_near(solids, &core, pad, allowed, &mut booked) {
            Told::Apart => {}
            Told::Refuse => return false,
            Told::Divide => match halves(&core, 0.1 * pad) {
                Some(two) if looked <= MAX_BOXES => todo.extend(two),
                _ => return false,
            },
        }
    }
    true
}

/// What one core tells.
enum Told {
    Apart,
    /// Nothing is booked yet, and a smaller core may tell.
    Divide,
    Refuse,
}

fn apart_near(
    solids: [&Whole<'_>; 2],
    core: &Bounds,
    pad: f64,
    allowed: f64,
    booked: &mut Booked,
) -> Told {
    let region = widened(core, pad);
    let [Some(a), Some(b)] = solids.map(|s| Body::of(s, &region)) else {
        return Told::Refuse;
    };
    for (body, whole) in [&a, &b].into_iter().zip(solids) {
        if body.near.is_empty() && whole.leaves(&region) {
            return Told::Apart;
        }
        // Walls that come into the region, but not into the core: all of the core is on one side.
        if body.points.is_empty() && body.misses(core) && whole.leaves(core) {
            return Told::Apart;
        }
    }
    if a.points.is_empty() || b.points.is_empty() {
        return Told::Divide;
    }
    booked.length += a.edges + b.edges;
    booked.corners += a.corners + b.corners;
    let proved = [(&a, &b), (&b, &a)].into_iter().all(|(one, other)| {
        one.near.iter().all(|n| {
            Cut::of(n, one, other, &region).is_some_and(|c| {
                // What is booked only grows: once it is too much there is no proof.
                let mut cells = booked.cells;
                let proved = c.proved(core, &mut cells, &|here| booked.fits(here, allowed));
                booked.cells = cells;
                booked.area += c.left_out.get();
                proved
            })
        })
    });
    if proved && booked.fits(0., allowed) {
        Told::Apart
    } else {
        Told::Refuse
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::volume::tests::fixture;

    fn moved(part: &crate::Part, by: V3) -> crate::Part {
        let [x, y, z] = by;
        let motion = [[1., 0., 0., x], [0., 1., 0., y], [0., 0., 1., z]];
        part.transformed(&motion).unwrap()
    }

    /// Both ways round, straight and turned out of the axes.
    fn asked(a: (&crate::Part, usize), b: (&crate::Part, usize)) -> Vec<(bool, Option<f64>)> {
        let (s, c) = 0.7_f64.sin_cos();
        let motion = [
            [c, -s * 0.6, s * 0.8, 120.],
            [s, c * 0.6, -c * 0.8, -70.],
            [0., 0.8, 0.6, 33.],
        ];
        let turn = |p: &crate::Part| p.transformed(&motion).unwrap();
        let (one, two) = (turn(a.0), turn(b.0));
        [
            (a, b),
            (b, a),
            ((&one, a.1), (&two, b.1)),
            ((&two, b.1), (&one, a.1)),
        ]
        .into_iter()
        .map(|((body, i), (tool, j))| {
            let body = Classifier::for_solid(body, i);
            let probe = Probe::Solid(RayCaster::for_solid(tool, j));
            let volume = common_volume(&body, &probe);
            assert_eq!(fills_at_most(&body, &probe, 0.), volume == Some(0.));
            (apart(&body, &probe), volume)
        })
        .collect()
    }

    #[test]
    fn solids_that_touch_all_round_share_nothing() {
        for (name, ways) in [
            // An equal pipe tee, whose cylinders cross in curves that cross themselves.
            (
                "tee_in_its_mould",
                [[1., 0., 0.], [0., 1., 0.], [0., 0., -1.]],
            ),
            // A tab with shoulders through a slot with round ends.
            (
                "tab_in_a_slot",
                [[0., 1., 0.], [0., -1., 0.], [0., 0., -1.]],
            ),
            (
                "block_and_its_cavity",
                [[1., 0., 0.], [0., 1., 0.], [0.5, 0.5, 0.5]],
            ),
        ] {
            let part = fixture(&format!("touching/{name}.step.gz"));
            for told in asked((&part, 0), (&part, 1)) {
                assert_eq!(told, (true, Some(0.)), "{name}");
            }
            // A hair into each other, that is no proof and no zero.
            for (way, by) in ways.into_iter().zip([1e-5, 1e-4, 1e-2]) {
                let other = moved(&part, scale(way, by));
                for (proved, volume) in asked((&part, 0), (&other, 1)) {
                    assert!(
                        !proved && volume != Some(0.),
                        "{name} {way:?} {by}: {volume:?}"
                    );
                }
            }
        }
    }

    /// Cones or rings near, but not where both solids are: told in several boxes. Pushed into each
    /// other they are not apart, however little.
    #[test]
    fn solids_are_told_apart_box_by_box() {
        for (name, clear) in [
            // The rod fills the nut's bore; the nut's edges are cut by cones.
            ("chamfered_nut_on_a_rod", 0.),
            // A ring of radius 16.8 with a groove, in the middle of a hole of radius 26.
            ("grooved_ring_clear_of_a_plate", 9.2),
        ] {
            let part = fixture(&format!("touching/{name}.step.gz"));
            // Turned out of the axes the boxes fit worse, and there is no answer.
            let told = asked((&part, 0), (&part, 1));
            assert_eq!(told[..2], [(true, Some(0.)); 2], "{name}");
            assert!(told[2..].iter().all(|t| t.1.is_none_or(|v| v == 0.)));
            for (way, by) in [[0.6, 0.8, 0.], [1., 0., 0.], [0., -1., 0.]]
                .into_iter()
                .zip([1e-5, 1e-4, 1e-2])
            {
                let other = moved(&part, scale(way, clear + by));
                for (proved, volume) in asked((&part, 0), (&other, 1)) {
                    assert!(
                        !proved && volume != Some(0.),
                        "{name} {way:?} {by}: {volume:?}"
                    );
                }
            }
            // One with a face missing has no inside: nothing tells that it is absent.
            let mut open = part.fresh_copy();
            open.solids[1].faces.pop();
            for i in [0, 1] {
                let probe = Probe::Solid(RayCaster::for_solid(&open, i));
                assert!(!apart(&Classifier::for_solid(&open, 1 - i), &probe));
            }
        }
    }

    /// A ball read as the piece cut away has too small a box and its inside outside (#933): it must not
    /// be left out of a box, or what lies in it would share nothing with it.
    #[test]
    fn a_ball_read_as_the_other_piece_proves_nothing() {
        let bar = fixture("bar_into_the_bored_ball.step");
        let mut ball = fixture("ball_bored_askew.step");
        for (apart, volume) in asked((&ball, 0), (&bar, 0)) {
            assert!(!apart && volume != Some(0.), "{volume:?}");
        }
        let face = ball.faces.iter_mut().find(|f| f.rest_of_ball[0]).unwrap();
        face.rest_of_ball = [false; 2];
        let ball = ball.fresh_copy();
        for (apart, volume) in asked((&ball, 0), (&bar, 0)) {
            assert!(!apart && volume != Some(0.), "misread: {volume:?}");
        }
    }

    /// A way between two places in the region can bulge out of it (S2).
    #[test]
    fn a_way_stays_in_the_region() {
        let part = fixture("touching/crossed_rods.step.gz");
        let solid = Classifier::for_solid(&part, 1);
        let (frame, r) = (solid.rays().faces.iter())
            .find_map(|&f| match part.faces[f].surface {
                Surface::Cylinder { frame, radius } => Some((frame, radius)),
                _ => None,
            })
            .unwrap();
        // A slab through the axis: both sides of the rod are in, its top isn't.
        let k = geom::dominant_axis(frame.y);
        let mut region = widened(&solid.rays().bounds(), 1.);
        region.min[k] = frame.origin[k] - 0.1 * r;
        region.max[k] = frame.origin[k] + 0.1 * r;
        let whole = Whole::of(&solid).unwrap();
        let body = Body::of(&whole, &region).unwrap();
        let round = |n: &&Near| matches!(n.shape, Shape::Round(..));
        let near = body.near.iter().find(round).unwrap();
        let mut cut = Cut::of(near, &body, &body, &region).unwrap();
        cut.lines.clear();
        let v = cut.on.place(region.centre())[1];
        let way = Way {
            loose: Vec::new(),
            eta: LYING.0,
        };
        let (a, b, c) = ([-0.05, v], [0.05, v], [PI - 0.05, v]);
        assert!(
            [a, b, c]
                .iter()
                .all(|&p| region.contains(cut.on.at(p), -BESIDE.0))
        );
        assert!(cut.joined(a, b, &way));
        assert!(!cut.joined(b, c, &way));
    }

    /// No place of a surface is nearer than told, also past a cone's tip and where a ring cuts
    /// itself.
    #[test]
    fn a_surface_is_no_nearer_than_its_least_gap() {
        let frame = Frame::new([1., 2., 3.], [0.6, 0.8, 0.], [-0.8, 0.6, 0.], [0., 0., 1.]);
        let surfaces = [
            Surface::Cylinder { frame, radius: 2. },
            Surface::Cone {
                frame,
                radius: 1.,
                semi_angle: 0.6,
            },
            Surface::Sphere { frame, radius: 2. },
            Surface::Torus {
                frame,
                major: 3.,
                minor: 1.,
            },
            Surface::Torus {
                frame,
                major: 1.,
                minor: 2.,
            },
        ];
        for surface in surfaces {
            for i in 0..200 {
                let t = f64::from(i);
                let p = [1., 2., 3.].map(|k: f64| 2. + 4. * (t * k * 1.37 + k).sin());
                let gap = least_gap(&surface, p);
                let nearest = (0..4_000).fold(f64::INFINITY, |d, j| {
                    let (u, v) = (TAU * f64::from(j % 80) / 80., f64::from(j / 80) - 25.);
                    let v = v * if surface.kind() == crate::geom::SurfaceType::Torus {
                        TAU / 50.
                    } else {
                        0.4
                    };
                    d.min(geom::dist(surface.value(u, v), p))
                });
                assert!(
                    gap <= nearest + 1e-9 && nearest < gap + 0.6,
                    "{surface:?} {p:?}"
                );
            }
        }
    }

    /// Without a wall between them it isn't enough that no wall is crossed.
    #[test]
    fn a_solid_inside_another_shares_all_of_itself() {
        let part = fixture("touching/block_and_its_cavity.step.gz");
        // The filling block, moved wholly into the wall's material: 12 mm of 13.
        let small = fixture("touching/tab_in_a_slot.step.gz");
        let c = sub([0., 0., 14.], small.solid_bounds(1).centre());
        let small = moved(&small, c);
        assert!(!apart(
            &Classifier::for_solid(&part, 0),
            &Probe::Solid(RayCaster::for_solid(&small, 1))
        ));
    }

    /// The reader turns a cavity's shell the right way. One that is turned wrong all the same
    /// must not tell sides.
    #[test]
    fn a_cavity_turned_the_wrong_way_proves_nothing() {
        let mut part = fixture("touching/block_and_its_cavity.step.gz");
        let inner = part.solid_bounds(1);
        let shell: Vec<usize> = (part.solids[0].faces.iter().copied())
            .filter(|&f| {
                let b = part.face_bounds(f);
                (0..3).all(|k| b.min[k] >= inner.min[k] - 1e-6 && b.max[k] <= inner.max[k] + 1e-6)
            })
            .collect();
        assert_eq!(shell.len(), 6);
        for f in shell {
            part.faces[f].reversed = !part.faces[f].reversed;
        }
        let probe = Probe::Solid(RayCaster::for_solid(&part, 1));
        assert!(!apart(&Classifier::for_solid(&part, 0), &probe));
    }

    /// Past the region there may be faces that nobody collected.
    #[test]
    fn a_point_past_the_known_faces_is_not_told() {
        let part = fixture("touching/block_and_its_cavity.step.gz");
        let solid = Classifier::for_solid(&part, 0);
        // The block reaches to 20, its cavity to 6 along x.
        let mut region = solid.rays().bounds();
        region.min[0] = 5.;
        region.max[0] = 10.;
        let whole = Whole::of(&solid).unwrap();
        let body = Body::of(&whole, &region).unwrap();
        assert_eq!(body.holds([5.5, 0., 0.]), Some(false));
        assert_eq!(body.holds([9., 0., 0.]), Some(true));
        assert_eq!(body.holds([12., 0., 0.]), None);
        assert_eq!(body.holds([0., 0., 0.]), None);
    }

    /// A face without a point where its sides were checked tells no side.
    #[test]
    fn an_unchecked_face_tells_no_side() {
        let part = fixture("touching/block_and_its_cavity.step.gz");
        let solid = Classifier::for_solid(&part, 1);
        let whole = Whole::of(&solid).unwrap();
        let mut body = Body::of(&whole, &widened(&solid.rays().bounds(), 1.)).unwrap();
        let p = [0.5, 0.25, 1.];
        assert_eq!(body.holds(p), Some(true));
        body.near.iter_mut().for_each(|n| n.points.clear());
        assert_eq!(body.holds(p), None);
    }

    /// A thin rod just under a face, wholly inside: radius 0.0015, 0.0001 under the face. And a
    /// wire of radius 0.0004, thinner than what is taken at all.
    #[test]
    fn a_thin_rod_just_under_a_face_is_seen() {
        for name in ["thin_rod_under_a_face", "wire_under_a_face"] {
            let part = fixture(&format!("touching/{name}.step.gz"));
            for (proved, volume) in asked((&part, 0), (&part, 1)) {
                assert!(!proved && volume != Some(0.), "{name}: {volume:?}");
            }
        }
    }

    /// The way to a point beside a wall can dip through a flat bulge though both its ends are
    /// outside.
    #[test]
    fn a_way_through_a_bulge_is_not_clear() {
        let frame = Frame::new([0.; 3], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]);
        let bulge = Shape::Round(frame, 0.1);
        let way = |up: f64| bulge.clear_of([up, -5e-4, 0.], [up, 5e-4, 0.], seam(LYING.0));
        // 1e-7 inside at the middle, 1.15e-6 outside at the ends.
        assert!(bulge.off([0.1 - 1e-7, 5e-4, 0.]) > 1e-6);
        assert!(!way(0.1 - 1e-7) && !way(0.1) && !way(0.1 + 1e-8));
        assert!(way(0.1 + 1e-7) && way(0.09));
    }

    /// The box made from an edge's sample points can end above the solid's lowest line. A rod of
    /// radius 5 with its ends cut round, 2e-5 mm deep in a block, once passed for apart.
    #[test]
    fn a_box_from_sample_points_proves_nothing() {
        let part = fixture("touching/rod_with_round_cut_ends.step.gz");
        let (block, rod) = (part.solid_bounds(0), part.solid_bounds(1));
        assert!(rod.min[2] > block.max[2] + 2e-6);
        for i in [0, 1] {
            let body = Classifier::for_solid(&part, i);
            let probe = Probe::Solid(RayCaster::for_solid(&part, 1 - i));
            assert!(!apart(&body, &probe));
            assert!(Whole::of(&body).unwrap().outer.min[2] < part.solid_bounds(i).min[2]);
        }
        // Clear of each other they are apart.
        let other = moved(&part, [0., 0., 1e-4]);
        for (proved, volume) in asked((&part, 0), (&other, 1)) {
            assert_eq!((proved, volume), (true, Some(0.)));
        }
    }

    /// Edges that end beside their curve, or lie off their faces, or whose points may not follow
    /// them: the boxes give way, and near ones prove nothing (C19 A to C).
    #[test]
    fn edges_that_are_not_where_they_should_be_prove_nothing() {
        let part = fixture("touching/block_and_its_cavity.step.gz");
        let whole = |p: &crate::Part| Some(Whole::of(&Classifier::for_solid(p, 1))?.outer);
        let proved = |p: &crate::Part| {
            let probe = Probe::Solid(RayCaster::for_solid(p, 1));
            apart(&Classifier::for_solid(p, 0), &probe)
        };
        let plain = whole(&part).unwrap();
        assert!(proved(&part));
        let edge = part.face_edges(part.solids[1].faces[0])[0];
        // A line whose curve runs beside it.
        let off = |by: f64| {
            let mut part = part.fresh_copy();
            let Curve::Line { origin, dir } = &mut part.edges[edge].curve else {
                unreachable!()
            };
            let across = cross(*dir, [0.3, 0.5, 0.8]);
            *origin = add(*origin, scale(unit(across).unwrap(), by));
            part
        };
        assert!(proved(&off(1e-7)) && !proved(&off(1e-5)));
        assert!((ends_off(&off(1e-2), edge) - 1e-2).abs() < 1e-9);
        assert!(whole(&off(1e-2)).unwrap().diagonal() > plain.diagonal() + 1e-2);
        // One whose points lie off its faces.
        let mut bent = part.fresh_copy();
        let e = &mut bent.edges[edge];
        let mid = scale(add(e.start, e.end), 0.5);
        e.samples.insert(1, add(mid, [1e-2, 1e-2, 1e-2]));
        assert!(whole(&bent).unwrap().diagonal() > plain.diagonal() + 1e-2);
        // A spline with a needle 1,000 mm long in 1e-9 of its parameter.
        let (from, to) = (0.5, 0.5 + 1e-9);
        let knots = [&[0.; 4][..], &[from; 3], &[to; 3], &[1.; 4]].concat();
        let needle = |i: usize| if i == 4 || i == 5 { 1e3 } else { 0. };
        let points: Vec<V3> = (0..10).map(|i| [i as f64, needle(i), 0.]).collect();
        let mut spline = part.fresh_copy();
        let (a, b) = (points[0], points[9]);
        let curve = crate::nurbs::NurbsCurve::new(3, points, vec![1.; 10], knots);
        let e = &mut spline.edges[edge];
        (e.start, e.end, e.curve) = (a, b, Curve::Nurbs(curve.unwrap()));
        assert_eq!(
            (followed(&part, edge), followed(&spline, edge)),
            (true, false)
        );
        assert!(whole(&spline).is_none() && !proved(&spline));
    }

    /// How far two walls miss each other counts where they are looked at, not where their frames
    /// begin (R3).
    #[test]
    fn a_touch_line_is_told_in_the_region() {
        let flat = Shape::plane([0.; 3], [0., 0., 1.]).unwrap();
        let round = |start: f64, tilt: f64, up: f64, r: f64| {
            let z = unit([1., 0., tilt]).unwrap();
            let x = unit(cross([0., 1., 0.], z)).unwrap();
            Shape::Round(Frame::new([start, 0., up], x, cross(z, x), z), r)
        };
        let (about, reach) = ([0., 0., 1.], 10.);
        let touch = |a: Shape, b: Shape| a.touch(&b, about, reach).map(|t| t.is_some());
        // The frame begins 1,000 mm off. Tilted by 9e-10 it misses by 9e-7 mm here.
        for (tilt, want) in [(0., Some(true)), (9e-10, None)] {
            let rod = round(-1e3, tilt, 5., 5.);
            assert_eq!((touch(flat, rod), touch(rod, flat)), (want, want));
            let other = round(0., 0., -3., 3.);
            assert_eq!((touch(other, rod), touch(rod, other)), (want, want));
        }
        // It misses by 0.9 mm there, and touches here.
        let rod = round(-1e3, 9e-4, 4.1, 5.);
        assert_eq!(touch(flat, rod), None);
        let rod = round(-1e3, 1e-10, 5. - 1e-7, 5.);
        assert_eq!(touch(flat, rod), Some(true));
        // A radius so large that its side is off by 2e-8 mm at a tilt that moves it by 6e-9.
        let vast = round(0., 6.4e-7, 1e5, 1e5);
        assert!(flat.touch(&vast, [0.; 3], 0.01).is_none());
        assert!(!vast.same(&round(0., 0., 1e5, 1e5), [0., 0., 1e5], 0.01, LYING.0));
        // The same for a whole pair of solids: all cylinders of the plate and its tab.
        let part = fixture("touching/tab_in_a_slot.step.gz");
        let far = |tilt: f64| {
            let mut part = part.fresh_copy();
            for face in &mut part.faces {
                if let Surface::Cylinder { frame, .. } = &mut face.surface {
                    frame.origin = add(frame.origin, scale(frame.z, -1e3));
                    frame.z = unit(add(frame.z, scale(frame.x, tilt))).unwrap();
                    frame.x = unit(cross(frame.y, frame.z)).unwrap();
                }
            }
            let probe = Probe::Solid(RayCaster::for_solid(&part, 1));
            apart(&Classifier::for_solid(&part, 0), &probe)
        };
        assert_eq!((far(0.), far(9e-10)), (true, false));
    }

    /// Two walls of one solid that lie on each other show both of its sides (U1).
    #[test]
    fn two_walls_on_each_other_tell_no_side() {
        let part = fixture("touching/block_and_its_cavity.step.gz");
        let solid = Classifier::for_solid(&part, 1);
        let whole = Whole::of(&solid).unwrap();
        let mut body = Body::of(&whole, &widened(&solid.rays().bounds(), 1.)).unwrap();
        let top = part.solid_bounds(1).max[2];
        let (p, to) = ([0.5, 0.25, top + 0.5], [0.5, 0.25, top - 0.5]);
        assert_eq!(body.first_met(p, to, 1.), Some(false));
        let wall = (body.near.iter())
            .find(|n| n.shape.off([0.5, 0.25, top]).abs() < 1e-9)
            .unwrap();
        let other = Near {
            face: wall.face,
            bounds: wall.bounds,
            shape: wall.shape,
            sense: -wall.sense,
            points: wall.points.clone(),
        };
        // Whichever comes first in the list.
        body.near.push(other);
        assert_eq!(body.first_met(p, to, 1.), None);
        body.near.reverse();
        assert_eq!(body.first_met(p, to, 1.), None);
    }

    /// Two lines that cross twice in a cell close off a piece that no side of it shows: such a cell
    /// is divided (S1).
    #[test]
    fn lines_that_cross_twice_divide_a_cell() {
        let part = fixture("touching/crossed_rods.step.gz");
        let solid = Classifier::for_solid(&part, 0);
        let whole = Whole::of(&solid).unwrap();
        let region = widened(&solid.rays().bounds(), 1.);
        let body = Body::of(&whole, &region).unwrap();
        let flat = |n: &&Near| matches!(n.shape, Shape::Flat(..));
        let near = body.near.iter().find(flat).unwrap();
        let mut cut = Cut::of(near, &body, &body, &region).unwrap();
        let Shape::Flat(wall) = cut.on else {
            panic!("flat")
        };
        let line = |shape| Line {
            shape,
            edge: None,
            smooth: false,
            other: true,
        };
        let straight = Frame {
            origin: wall.origin,
            x: wall.z,
            y: wall.x,
            z: wall.y,
        };
        // A circle of radius 10 mm whose top is so far above the straight line.
        let arc = |above: f64| {
            let origin = add(wall.origin, scale(wall.y, above - 10.));
            Shape::Round(Frame { origin, ..wall }, 10.)
        };
        let cell = [Range(-0.1, 0.1), Range(-0.02, 0.02)];
        for (above, twice) in [(1e-4, true), (0.01, false), (-0.01, false)] {
            cut.lines = vec![line(Shape::Flat(straight)), line(arc(above))];
            let divided = matches!(cut.settled(cell), Err(Left::Divide));
            assert_eq!(divided, twice, "{above}");
        }
    }

    /// Solids that only touch, but where that isn't shown: what is booked beside their edges may
    /// hide too much of so small a tee. A rod on a block, its side split into faces, is shown to.
    #[test]
    fn what_is_not_shown_is_not_proved() {
        // Straight, and turned out of the axes.
        for (name, shown) in [("small_tee", [true, false]), ("split_rod", [true, true])] {
            let part = fixture(&format!("touching/{name}.step.gz"));
            let told = asked((&part, 0), (&part, 1));
            let proofs: Vec<bool> = told.iter().map(|t| t.0).collect();
            let [straight, turned] = shown;
            assert_eq!(proofs, [straight, straight, turned, turned], "{name}");
        }
    }

    /// Curved faces that meet at a point: the lens they share is far smaller than it is wide. A
    /// point at its rim, within the tolerance of both, once spoke for all of it.
    #[test]
    fn a_lens_is_no_touch_however_flat() {
        // Radii 5 and 3 at a right angle, 1e-5 mm into each other.
        let part = fixture("touching/crossed_rods.step.gz");
        for (proved, volume) in asked((&part, 0), (&part, 1)) {
            assert!(!proved && volume != Some(0.), "{volume:?}");
        }
        // Apart by as much, and by nothing, they share nothing.
        for up in [1e-5, 2e-5] {
            let other = moved(&part, [0., 0., up]);
            assert!(asked((&part, 0), (&other, 1)).iter().all(|t| t.0), "{up}");
        }
        for (angle, depth) in [(0.02, 3e-6), (0.4, 4e-6), (1.1, 1e-5), (1.5, 1e-3)] {
            let [a, b] = crate::volume::tests::rods(angle, 20. - depth, [0.7, 2.4]);
            for (proved, volume) in asked((&a, 0), (&b, 0)) {
                assert!(!proved && volume != Some(0.), "{angle} {depth}: {volume:?}");
            }
            let [a, b] = crate::volume::tests::rods(angle, 20., [0.7, 2.4]);
            assert!(asked((&a, 0), (&b, 0)).iter().all(|t| t.0), "{angle}");
        }
    }
}
