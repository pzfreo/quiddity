//! Closing the shell (#670). Each face integrates its own copy of every edge it bounds: its
//! trim lifted onto its own surface, or the 3D edge's foot points on it. Two faces' copies of
//! a shared edge stray apart by up to the file's tolerance, so the faces alone are an open
//! shell: their flux depends on the point it is measured from, and is wrong by the flux of the
//! ribbon between the copies. On a sliver a few µm thick, a 1e-11 mm ribbon is a 1e-6 error.
//!
//! Each edge use is closed here by a ruled strip from the face's copy of the edge to the
//! edge's 3D curve. The two strips of a shared edge meet on that curve, so the faces and their
//! strips bound a closed shell (but for the vertices' gaps, whose areas are the square of the
//! copies' distance), and its flux no longer depends on the point.
use super::net::LoopReading;
use super::*;
use std::collections::BTreeSet;

/// Gauss–Legendre on [0, 1] across a strip: three nodes integrate every density used (at most
/// quartic along a ruling) exactly.
const ACROSS: [(f64, f64); 3] = [
    (0.112_701_665_379_258_31, 5.0 / 18.0),
    (0.5, 8.0 / 18.0),
    (0.887_298_334_620_741_7, 5.0 / 18.0),
];

/// A strip no wider than this share of its points' distance from the world origin is round-off:
/// the two copies of the edge are one curve, as written.
const ROUND_OFF: f64 = 8.0 * f64::EPSILON;

/// The strip closing one edge use, its area element dA·n oriented as the strip closes the
/// face's copy of the edge walked the way its loop lists it, kept as its moments: every flux
/// the shell sums is a polynomial of degree at most three in the point, so these give it about
/// any point exactly.
#[derive(Clone, Debug)]
pub(crate) struct Strip {
    /// The face, its loop and the place in that of the edge.
    place: (usize, usize, usize),
    /// The point the moments are taken about (the edge's start): the strip is the difference
    /// of two curves a tolerance apart, which world coordinates far out would round away.
    origin: V3,
    /// ½∫ B × dB along the face's copy B of the edge, about `origin`, the way the loop lists
    /// it, and ∫ dB: the copy's share of the face's area vector (Stokes) about any point.
    rim: V3,
    chord: V3,
    /// ∫ n, ∫ pᵢ nⱼ, ∫ pᵢ pⱼ nₖ and ∫ pᵢ pⱼ (p·n) over the strip, p about `origin`.
    area: V3,
    first: [[f64; 3]; 3],
    second: [[[f64; 3]; 3]; 3],
    third: [[f64; 3]; 3],
    /// Whether the copy's greatest distance from the edge's 3D curve is within the round-off of
    /// the strip's world coordinates: the copy is the edge, and its strip is noise.
    negligible: bool,
    /// The copy's greatest distance from the edge's 3D curve, of the points it is ruled through.
    width: f64,
    /// Its true area: `area` can cancel, as it does round a circular rim.
    extent: f64,
    /// The round-off its world coordinates leave in its area vector: their round-off times the
    /// copy's length.
    slack: f64,
}

pub(super) const OPEN: &str = "its faces don't close";

/// The first few of `all`, and how many more.
pub(super) fn few(what: &str, all: &[usize]) -> String {
    let shown: Vec<_> = all.iter().take(5).map(usize::to_string).collect();
    let (s, shown) = (if all.len() > 1 { "s" } else { "" }, shown.join(", "));
    match all.len() {
        0..=5 => format!("{what}{s} {shown}"),
        n => format!("{what}{s} {shown} and {} more", n - 5),
    }
}

/// A published shell is refused where the area vector it is left with, after its strips if they
/// were applied, is more than this share of its area. A closed one has none. Kept parts leave at
/// most 4.2e-7; swept balls 7e-3 to 2e-5 wrong leave 4.8e-3 to 3.0e-5. 1e-6 was the
/// other candidate, and between the two sit `varying_pitch_sweep` at 1.4e-6, its volume 1.8e-6
/// off, and one bench gear at 5.6e-6, with nothing to judge it by.
pub(super) const OPEN_SHELL: f64 = 1e-5;
/// Applied strips must close what they set out to close. Where they leave more than this share of
/// their own area some may be false, and they are judged as rejected ones are. Right
/// parts leave at most 2.3% (a loft from a square to a round; others 0.4%), a fin 9e-6 off leaves
/// 7%, and thin blades 0.1% or more off leave 16% and up. The opening they leave does not say how
/// wrong the volume is, for false strips nearly cancel in it: a fold 2% off was open by what can
/// move its volume by 0.6% at most. Nor does it say that they are false: no strip closes a corner
/// that two edges stop short of.
const LEFT_BY_STRIPS: f64 = 0.03;
/// Strips that were built but do not close the shell are not applied. Where each alone would have
/// moved the volume, by more than this share in all, the shell alone is not trusted either. Their
/// signs are left out: a blade loose at both ends has strips that nearly cancel, 8.9e-4 off. For
/// applied strips that leave too much, what the opening can move is added.
///
/// Applied strips are asked the same: where they move the volume by more than this, it may be no
/// other than with those from the nearest feet. A walk that found the other leg close by closes a
/// thin sheet by it, on its wrong side: 1.4% off with edges within 1.2e-7 mm. This costs right
/// volumes where an edge strays more than half the way to the other leg, for there the nearest
/// foot is the wrong one. It does not see a thin feature on a thick body, which dilutes what its
/// strips are worth (a made-up rib with exact edges was 7.1e-5 of the volume off), nor strips that
/// cancel (a thin blade was 1.5e-3 off, its strips worth 7e-7 with their signs).
pub(super) const REJECTED_STRIPS: f64 = 1e-4;
/// Rejected strips that are worth more by the feet the faces' walks found are excused where those
/// from the nearest feet, with what the false ones cost the faces, are not, and where the volume
/// lacks no more than this share of itself by them. Their signs count in that: edges that stray
/// opposite ways at two ends move the centre, by up to 2.6e-5 of the width in a review's folds,
/// and not the volume. A clean thin fold needs 6e-6.
const EXCUSED_STRIPS: f64 = 1e-5;
/// Strips close tolerance gaps. Applied ones may have at most this share of a solid's area, for a
/// wider opening is a surface that is missing or misplaced, and strips that close it entirely
/// leave nothing for the other rules to see: blades whose mouth is a plane off its own edges.
///
/// The value was chosen by the owner, on 22 December 2026: a stricter one costs sound real parts
/// their answer, among 1,000 CAD models that are not public. Thin sheets that cross themselves
/// lean on it alone, for their strips move no volume: of 68 made up, 12% to 60% wrong, 26 are
/// published at 1/2,000, 42 at 1/1,000 and 52 at this. Do not loosen it without asking the owner
/// and measuring those again.
pub(super) const WIDE_STRIPS: f64 = 2e-3;
/// The same for one shell of a solid, of its own area, and stricter: a cavity's volume is then
/// open by up to 0.17%. A right part has a cavity of 27 mm³ at 6.7e-4.
pub(super) const WIDE_STRIPS_OF_A_SHELL: f64 = 1e-3;
/// Nor may applied strips move the volume by more than this share of it. They can close a shell
/// on its wrong side, which leaves nothing open: a thin blade with a corner 0.001 mm off its skin
/// was 4.2% wrong with its strips, worth 4.6%, and 0.4% without. The value lies between those and
/// what right parts need: in the test corpus 1.1e-4 at most, 1.4e-3 for a cavity by itself, and
/// 1.1e-2 on blades of ordinary size with a loose corner. It limits what the strips change, not
/// how wrong the volume is: thin blades 2.5% wrong are published at a worth of 1.5%.
pub(super) const MOVED_BY_STRIPS: f64 = 0.02;

/// Strips that leave more than this share of their own area open are not summed again. It limits the
/// work: a shell the exact sum would have closed stays as it was. Measured on 23 December 2026 on
/// 43,502 made-up thin solids: limits from 1e-4 to 1e-2 publish the same ones, their volumes alike
/// to 2e-9; without one, two more were published and three were more exact.
const NEARLY_CLOSED: f64 = 1e-3;

/// How often the parts of one strip summed exactly may be halved, and how many parts of all a
/// solid's strips may be tried. They limit the work: a solid that needs more stays as it was. Both are
/// counted, so a file always gets the same answer. The most that a published solid needed was 64 and
/// 1,129, of 233 made-up ones that only the exact sums close (23 December 2026). A strip whose feet
/// jump to and fro between two legs never stands still, and each of its points can take a search of
/// the whole surface: at 1,000 halvings a solid of six faces took ten seconds.
const HALVINGS_OF_A_STRIP: usize = 100;
const PARTS_OF_A_SOLID: usize = 1_400;

/// The share of a strip that the part its foot stops in is cut down to.
const SHORTEST_PART: f64 = 1e-6;

/// `foot` in the turn of `own`, on a surface that closes in a parameter after its span.
fn beside(spans: (f64, f64), foot: (f64, f64), own: (f64, f64)) -> (f64, f64) {
    let turned = |x: f64, own: f64, span: f64| {
        let turns = ((x - own) / span).round();
        if span.is_finite() {
            x - span * turns
        } else {
            x
        }
    };
    (
        turned(foot.0, own.0, spans.0),
        turned(foot.1, own.1, spans.1),
    )
}

/// Whether two feet of an edge's point are one but for round-off, as [`foot`] takes it beside a
/// side, or for whole turns of a closed surface. By their parameters, not their distance: near a
/// pole or a sharp edge two feet can be 1e-10 mm apart and a tenth of the surface.
fn same_foot(
    (u0, u1, v0, v1): (f64, f64, f64, f64),
    spans: (f64, f64),
    a: (f64, f64),
    b: (f64, f64),
) -> bool {
    let a = beside(spans, a, b);
    (a.0 - b.0).abs() <= 1e-12 * (u1 - u0) && (a.1 - b.1).abs() <= 1e-12 * (v1 - v0)
}

/// What a strip is summed to: ½∫ B × dB and ∫ dB along the copy and its length, and over the strip
/// its moments and true area, as in [`Strip`].
#[derive(Clone, Copy, Default)]
struct Sums {
    rim: V3,
    chord: V3,
    length: f64,
    area: V3,
    extent: f64,
    first: [[f64; 3]; 3],
    second: [[[f64; 3]; 3]; 3],
    third: [[f64; 3]; 3],
}

impl Sums {
    fn plus(&self, other: &Sums) -> Sums {
        let row = |a: &[V3; 3], b: &[V3; 3]| [0, 1, 2].map(|i| geom::add(a[i], b[i]));
        Sums {
            rim: geom::add(self.rim, other.rim),
            chord: geom::add(self.chord, other.chord),
            length: self.length + other.length,
            area: geom::add(self.area, other.area),
            extent: self.extent + other.extent,
            first: row(&self.first, &other.first),
            second: [0, 1, 2].map(|i| row(&self.second[i], &other.second[i])),
            third: row(&self.third, &other.third),
        }
    }
}

/// One face's strips, per loop, per edge use in the loop's order; `None` where the copy the
/// face integrated cannot be rebuilt.
#[derive(Debug, Default)]
pub(crate) struct FaceStrips(pub(crate) Vec<Vec<Option<Strip>>>);

/// One face's strips summed exactly, unless one of them could not be, and the parts tried for it.
#[derive(Debug)]
pub(crate) struct ExactStrips {
    strips: Option<FaceStrips>,
    parts: usize,
}

/// To what a strip's parts are to stand still, and how many more its face may try.
#[derive(Clone, Copy)]
struct Exact<'a> {
    still: f64,
    left: &'a std::cell::Cell<usize>,
}

#[cfg(test)]
thread_local! {
    /// How often a nearest foot was another than the walk's, and what each adds was integrated.
    static MOVED_FEET: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The nearest feet a strip was built from, node by node: each with what it was sought for, the
/// edge's parameter, where the surface closes and the foot it was sought from.
type NearestFeet = RefCell<Vec<((f64, (f64, f64), (f64, f64)), (f64, f64))>>;

/// A shell's closing strips, each with the sign that orients it outward.
pub(super) type Closure<'a> = Vec<(f64, &'a Strip)>;

/// The strips a shell has, whether they close it, and what is left open of `area` as published.
struct Closing<'a> {
    strips: Closure<'a>,
    closes: bool,
    left: f64,
    area: f64,
    /// What the strips would leave open, as a share of their own area.
    missed: f64,
}

/// An edge's uses by some faces: the face, its loop, the place in that, and which way.
type EdgeUses = std::collections::BTreeMap<usize, Vec<(usize, usize, usize, bool)>>;

/// What the strips of some faces' edges say of the gaps there, whether or not they close a shell.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct EdgeGaps {
    /// The widest strip from the nearest places on its face, 0 where all are round-off; `None`
    /// where no edge has its two.
    pub(super) widest: Option<f64>,
    /// The edges that are not used by two faces, or by one twice, or lack a strip.
    pub(super) unmeasured: usize,
}

/// By how much of their area strips may differ from those of the nearest feet and still tell the gaps'
/// share. Measured on 1,634 files: where there is a volume, they differ by at most 0.46%, or by 25%
/// and more.
const FALSE_STRIPS: f64 = 0.01;

/// Whether the shells are left open by too large a share of their area, the strips applied.
fn left_open(shells: &[Closing<'_>]) -> bool {
    let left: f64 = shells.iter().map(|shell| shell.left).sum();
    let area: f64 = shells.iter().map(|shell| shell.area).sum();
    left > OPEN_SHELL * area
}

/// The area of the strips applied to the shells, as a share of their own.
fn applied_share(shells: &[Closing<'_>]) -> f64 {
    let applied = shells.iter().filter(|shell| shell.closes);
    let strips = applied.flat_map(|shell| &shell.strips);
    let area: f64 = shells.iter().map(|shell| shell.area).sum();
    strips.map(|(_, strip)| strip.extent).sum::<f64>() / area
}

impl Strip {
    /// ∫ q·n, q the point less `reference`.
    pub(super) fn flux(&self, reference: V3) -> f64 {
        let s = geom::sub(self.origin, reference);
        trace(&self.first) + geom::dot(s, self.area)
    }

    /// ∫ q·n, ∫ qᵢ nⱼ and ∫ qᵢ (q·n), q the point less `reference`.
    pub(super) fn centroid_moments(&self, reference: V3) -> (f64, [[f64; 3]; 3], V3) {
        let s = geom::sub(self.origin, reference);
        let (a, b) = (self.area, &self.first);
        let (tr, sa) = (trace(b), geom::dot(s, a));
        let bs = [0, 1, 2].map(|i| geom::dot(b[i], s));
        let e = self.contracted();
        let first = [0, 1, 2].map(|i| [0, 1, 2].map(|j| b[i][j] + s[i] * a[j]));
        let q = [0, 1, 2].map(|i| e[i] + bs[i] + s[i] * (tr + sa));
        (tr + sa, first, q)
    }

    /// ∫ qᵢ qⱼ (q·n), q the point less `reference`.
    pub(super) fn second_flux(&self, reference: V3) -> [[f64; 3]; 3] {
        let s = geom::sub(self.origin, reference);
        let (a, b, c, d) = (self.area, &self.first, &self.second, &self.third);
        let (tr, sa) = (trace(b), geom::dot(s, a));
        let bs = [0, 1, 2].map(|i| geom::dot(b[i], s));
        let e = self.contracted();
        [0, 1, 2].map(|i| {
            [0, 1, 2].map(|j| {
                d[i][j]
                    + geom::dot(c[i][j], s)
                    + s[j] * (e[i] + bs[i])
                    + s[i] * (e[j] + bs[j])
                    + s[i] * s[j] * (tr + sa)
            })
        })
    }

    /// ∫ pᵢ (p·n).
    fn contracted(&self) -> V3 {
        [0, 1, 2].map(|i| (0..3).map(|k| self.second[i][k][k]).sum())
    }

    /// ∫ n.
    pub(super) fn area(&self) -> V3 {
        self.area
    }

    /// ½∫ B × dB about `reference`.
    fn rim_about(&self, reference: V3) -> V3 {
        let s = geom::sub(self.origin, reference);
        geom::add(self.rim, geom::scale(geom::cross(s, self.chord), 0.5))
    }

    /// The strip ruled from the copy B to the edge C, over the parameter cuts `ts` in the order
    /// the loop walks them; `at(t)` gives (B, B', C, C') about `origin`. With `exact`, each part
    /// is halved until that moves its area by no more than it says; `None` where that takes more
    /// work than is allowed.
    fn ruled(
        place: (usize, usize, usize),
        origin: V3,
        ts: &[f64],
        exact: Option<Exact<'_>>,
        mut at: impl FnMut(f64) -> Option<(V3, V3, V3, V3)>,
    ) -> Option<Strip> {
        let mut width = 0.0f64;
        let mut reach = origin.iter().map(|x| x.abs()).fold(0.0, f64::max);
        let mut add = |sums: &mut Sums, from: f64, to: f64| {
            let (half, centre) = (0.5 * (to - from), 0.5 * (to + from));
            // The embedded 10-point Gauss rule: the strip's flux is wanted to a few digits.
            for &(x, _, wg) in kronrod_nodes().iter().filter(|n| n.2 != 0.0) {
                let (b, db, c, dc) = at(centre + half * x)?;
                let weight = wg * half;
                let (d, dd) = (geom::sub(c, b), geom::sub(dc, db));
                width = width.max(geom::norm(d));
                reach = reach.max(geom::norm(geom::add(origin, b)));
                sums.rim = geom::add(sums.rim, geom::scale(geom::cross(b, db), 0.5 * weight));
                sums.chord = geom::add(sums.chord, geom::scale(db, weight));
                sums.length += geom::norm(db) * weight.abs();
                for &(s, ws) in &ACROSS {
                    let p = geom::add(b, geom::scale(d, s));
                    let along = geom::add(db, geom::scale(dd, s));
                    let n = geom::scale(geom::cross(d, along), weight * ws);
                    let pn = geom::dot(p, n);
                    sums.area = geom::add(sums.area, n);
                    sums.extent += geom::norm(n);
                    for i in 0..3 {
                        for j in 0..3 {
                            sums.first[i][j] += p[i] * n[j];
                            sums.third[i][j] += p[i] * p[j] * pn;
                            for (k, n) in n.iter().enumerate() {
                                sums.second[i][j][k] += p[i] * p[j] * n;
                            }
                        }
                    }
                }
            }
            // Whether the foot stands still at either end, while the edge runs on.
            Some([from, to].map(|t| {
                exact.is_some()
                    && at(t).is_some_and(|(_, db, _, dc)| geom::norm(db) <= 1e-6 * geom::norm(dc))
            }))
        };
        let (mut sums, mut halvings) = (Sums::default(), HALVINGS_OF_A_STRIP);
        for w in ts.windows(2) {
            let Some(Exact { still, left }) = exact else {
                add(&mut sums, w[0], w[1])?;
                continue;
            };
            let mut part = |from: f64, to: f64| {
                let mut sums = Sums::default();
                let stands = add(&mut sums, from, to)?;
                Some((sums, stands))
            };
            let mut parts = vec![(w[0], w[1], part(w[0], w[1])?)];
            while let Some((from, to, (whole, stands))) = parts.pop() {
                left.set(left.get().checked_sub(1)?);
                let middle = 0.5 * (from + to);
                let (first, second) = (part(from, middle)?, part(middle, to)?);
                let halves = first.0.plus(&second.0);
                let moved =
                    geom::dist(halves.area, whole.area).max((halves.extent - whole.extent).abs());
                // Where the foot stops at a corner of the surface, a part and its halves can all
                // have their points on one side of that: it is cut down to it.
                let stops = stands[0] != stands[1]
                    && (to - from).abs() > SHORTEST_PART * (ts[ts.len() - 1] - ts[0]).abs();
                if moved <= still && !stops {
                    sums = sums.plus(&halves);
                } else {
                    halvings = halvings.checked_sub(1)?;
                    parts.push((middle, to, second));
                    parts.push((from, middle, first));
                }
            }
        }
        let Sums {
            rim,
            chord,
            length,
            area,
            extent,
            first,
            second,
            third,
        } = sums;
        let finite = third
            .iter()
            .chain(&first)
            .flatten()
            .chain(second.iter().flatten().flatten())
            .chain(&area)
            .chain(&rim)
            .chain(&chord)
            .all(|x| x.is_finite());
        (finite && width.is_finite()).then_some(Strip {
            place,
            origin,
            rim,
            chord,
            area,
            first,
            second,
            third,
            negligible: width <= ROUND_OFF * reach,
            width,
            extent,
            slack: ROUND_OFF * reach * length,
        })
    }
}

fn trace(m: &[[f64; 3]; 3]) -> f64 {
    m[0][0] + m[1][1] + m[2][2]
}

/// The point of `curve` nearest `b`, from parameter `tau`, with its motion as `b` moves at `db`
/// (to first order in their distance): (B, B', C, C').
fn nearest_on(curve: &Curve, mut tau: f64, b: V3, db: V3) -> Option<(V3, V3, V3, V3)> {
    let (mut c, mut dc) = (curve.value(tau), curve.derivative(tau));
    for _ in 0..2 {
        let speed = geom::dot(dc, dc);
        if speed.is_nan() || speed <= 0.0 {
            return None;
        }
        tau += geom::dot(geom::sub(b, c), dc) / speed;
        (c, dc) = (curve.value(tau), curve.derivative(tau));
    }
    let rate = geom::dot(db, dc) / geom::dot(dc, dc);
    Some((b, db, c, geom::scale(dc, rate)))
}

impl Part {
    pub(super) fn face_strips(&self, face: usize) -> &FaceStrips {
        self.cache[face]
            .strips
            .get_or_init(|| Box::new(self.compute_face_strips(face, None).unwrap_or_default()))
    }

    /// [`Part::face_strips`], summed until they stand still. The points of the face's walk are
    /// where the face's integral needs them: a strip can have a bend between two of them, where a
    /// foot leaves the surface's side, and is then summed to a millionth or so.
    fn exact_strips(&self, face: usize) -> &ExactStrips {
        self.cache[face].exact_strips.get_or_init(|| {
            // A hundredth of what they may leave open of a shell.
            let area = self.raw_face_terms(face).map_or(0.0, |m| m[0].abs());
            let left = std::cell::Cell::new(PARTS_OF_A_SOLID);
            let exact = Exact {
                still: 1e-13 * area,
                left: &left,
            };
            Box::new(ExactStrips {
                strips: self.compute_face_strips(face, Some(exact)),
                parts: PARTS_OF_A_SOLID - left.get(),
            })
        })
    }

    /// Whether the strips of `faces` are summed exactly: only if all the solid's can be, with no
    /// more than [`PARTS_OF_A_SOLID`] tried, whichever of its shells is asked for. So the answer depends
    /// neither on what was asked before nor on the order of faces and edges, which only decides how
    /// soon a refusal is seen.
    fn sums_exactly(&self, faces: &[usize]) -> bool {
        let solid = faces.first().and_then(|&f| self.faces[f].solid);
        let whole = solid
            .filter(|_| faces.iter().all(|&f| self.faces[f].solid == solid))
            .map_or(faces, |s| &self.solids[s].faces);
        let mut left = PARTS_OF_A_SOLID;
        whole.iter().all(|&f| {
            let exact = self.exact_strips(f);
            let rest = left.checked_sub(exact.parts);
            left = rest.unwrap_or(0);
            rest.is_some() && exact.strips.is_some()
        })
    }

    fn compute_face_strips(&self, face: usize, exact: Option<Exact<'_>>) -> Option<FaceStrips> {
        let fc = &self.faces[face];
        // The copies are the ones the published mass integrated.
        self.raw_face_terms(face)?;
        let method = self.cache[face].mass.get().map(|m| m.method);
        let boundary = match method {
            Some(BoundaryMethod::Declared) => self.declared_boundary(face),
            _ => None,
        };
        let certified = match method {
            Some(BoundaryMethod::CertifiedPatch) => self.certified_paths(face),
            _ => None,
        };
        let mut strips = Vec::with_capacity(fc.loops.len());
        for (i, lp) in fc.loops.iter().enumerate() {
            let mut own = Vec::with_capacity(lp.edges.len());
            for (k, &(e, forward)) in lp.edges.iter().enumerate() {
                // A seam is paired with itself. Shell closure never
                // reads its strips, which each build an inversion grid.
                let seam = lp.edges.contains(&(e, !forward));
                if seam && (exact.is_some() || lp.edges.len() <= 4) {
                    own.push(None);
                    continue;
                }
                // An edge that lies on its face to round-off has nothing to be summed exactly.
                if exact.is_some() {
                    let first = self.face_strips(face).0.get(i)?.get(k)?.as_ref()?;
                    if first.negligible {
                        own.push(Some(first.clone()));
                        continue;
                    }
                }
                let strip = if let Some(paths) = certified {
                    // The certified patch walks its one loop's pcurves in order.
                    let path = paths.get(k).filter(|_| i == 0);
                    path.and_then(|(pc, a, b)| {
                        self.certified_strip((face, i, k), e, pc, (*a, *b), exact)
                    })
                } else {
                    let trim = boundary.and_then(|b| b.edges.get(&e));
                    let sides = self.cache[face].sides.get();
                    let walk = sides.filter(|_| trim.is_none());
                    let walk = walk.and_then(|s| s.walk((i, k)));
                    let walk = walk.map(|walk| walk.panels.as_slice());
                    self.strip((face, i, k), trim, walk, None, exact)
                };
                // Summed exactly they count all together or not at all.
                if exact.is_some() && strip.is_none() {
                    return None;
                }
                own.push(strip);
            }
            strips.push(own);
        }
        Some(FaceStrips(strips))
    }

    /// The strip of the edge at `place`, whose copy is `trim` lifted onto the face's surface, or
    /// the edge's foot points on it: those of the face's own `walk`, if any, or the nearest, which
    /// are then kept in `nearest`.
    fn strip(
        &self,
        place: (usize, usize, usize),
        trim: Option<&EdgeTrim>,
        walk: Option<&[net::WalkPanel]>,
        nearest: Option<&NearestFeet>,
        exact: Option<Exact<'_>>,
    ) -> Option<Strip> {
        let (face, i, k) = place;
        let (e, forward) = self.faces[face].loops[i].edges[k];
        let ed = &self.edges[e];
        let (ea, eb) = edge_interval(&ed.curve, ed.start, ed.end, ed.same_sense, ed.is_closed());
        let (ta, tb) = trim.map_or((ea, eb), |c| c.interval);
        let (t0, t1) = if forward { (ta, tb) } else { (tb, ta) };
        let origin = ed.start;
        let world = &self.faces[face].surface;
        let surface = translated_surface(world, origin)?;
        let curve = translated_curve(&ed.curve, origin);
        let spans = closed_spans(&surface);
        // A walk that does not run from end to end is not the edge's. (A moved part keeps its
        // walks, and its edges' ends are found again to round-off.)
        let near = |a: f64, b: f64| (a - b).abs() <= 1e-9 * (t1 - t0).abs();
        let walk = walk.filter(|panels| {
            let joined = panels.windows(2).all(|w| w[0].ends.1 == w[1].ends.0);
            let ends = panels.first().zip(panels.last());
            joined && ends.is_some_and(|(a, b)| near(a.ends.0, t0) && near(b.ends.1, t1))
        });
        let ts = match trim {
            // (An exact sum halves for itself. Far from the origin the walk is cut into hundreds of
            // panels by its feet's round-off, and starting from them used up the solid's parts.)
            _ if let Some(walk) = walk.filter(|_| exact.is_none()) => {
                std::iter::once(walk.first()?.ends.0)
                    .chain(walk.iter().map(|p| p.ends.1))
                    .collect()
            }
            Some(trim) => {
                let mut ts = trim.nodes()?.to_vec();
                if !forward {
                    ts.reverse();
                }
                ts
            }
            None => curve_cuts(&surface, &curve, t0, t1)?,
        };
        let scale = (eb - ea) / (tb - ta);
        if !scale.is_finite() {
            return None;
        }
        let mut walked = walk
            .filter(|_| exact.is_none())
            .map(|w| w.iter().flat_map(|p| &p.nodes));
        let tolerance = world
            .chart()
            .map_or(0.0, |s| stall_tolerance(s.control_bounds()));
        // A certified perimeter spline is exactly the edge curve, including
        // its parameter. Its strip has zero width but its rim still votes.
        let mut hint = None;
        if trim.is_none()
            && ed.is_closed()
            && let Surface::Freeform { surface: s, .. } = world
            && let Some(([a, b], _)) = self.spline_cap(face)
        {
            if matches!(curve, Curve::Nurbs(_)) {
                return Strip::ruled(place, origin, &ts, exact, |t| {
                    let (p, d) = (curve.value(t), curve.derivative(t));
                    Some((p, d, p, d))
                });
            }
            // Start the circle on its known generator instead of building
            // a second inversion grid for the translated surface.
            let u = s.domain().0;
            let nearest = if geom::dist(s.value(u, a), origin) < geom::dist(s.value(u, b), origin) {
                a
            } else {
                b
            };
            hint = Some((u, nearest));
        }
        Strip::ruled(place, origin, &ts, exact, |t| {
            if let Some(trim) = trim {
                let (p, d) = trim.checked_uv_and_derivative(world, t)?;
                let (u, v) = wrap_closed(&surface, spans, (p[0], p[1]));
                let (b, su, sv) = point_and_partials(&surface, u, v);
                let db = geom::add(geom::scale(su, d[0]), geom::scale(sv, d[1]));
                // The edge's point nearest B, from the parameter the trim's interval maps to.
                return nearest_on(&curve, ea + (t - ta) * scale, b, db);
            }
            let c = curve.value(t);
            let dc = curve.derivative(t);
            // A translated spline has no inversion grid. For a circular meridian
            // reuse the face's grid to seed the first node of each strip. Check
            // against the translated curve before letting it guide the local solve.
            if walked.is_none()
                && hint.is_none()
                && let Surface::Freeform {
                    kind: "REVOLUTION",
                    surface: s,
                } = world
                && spans.0.is_finite()
                && self.circular_meridian(face)
            {
                let p = ed.curve.value(t);
                let ([u, v], _, _) = net::revolution_sample(s, p, None);
                let fits = |&(a, b): &(f64, f64)| {
                    geom::dist(surface.value(a, b), c) <= 1e-12 * (1. + geom::norm(c))
                };
                hint = Some((u, v))
                    .filter(fits)
                    .or_else(|| foot(world, spans, p, None, None).filter(fits));
            }
            // The face's own point and its motion, where its integral walked the edge: a search
            // of the strip's own can settle on the other leg of a sheet bent back on itself, and
            // its false strips can cancel in the test of whether they close the shell. The walk
            // may have settled there too, so a point on the edge comes before either.
            let (found, motion) = match &mut walked {
                Some(nodes) => {
                    let &(at, q, motion) = nodes.next()?;
                    debug_assert!(near(at, t));
                    (q, Some(motion))
                }
                None => {
                    // Between two of the walk's points, which are on the face's own leg, the
                    // nearer of the feet from either: a search from one on the surface's side
                    // stays on it.
                    let nodes = || walk.into_iter().flatten().flat_map(|p| &p.nodes);
                    let before = nodes().filter(|n| n.0 <= t);
                    let after = nodes().filter(|n| n.0 > t);
                    let sides = [
                        before.max_by(|a, b| a.0.total_cmp(&b.0)),
                        after.min_by(|a, b| a.0.total_cmp(&b.0)),
                    ];
                    // (The walk counts on past a seam.)
                    let from = |n: &Met| {
                        let within = wrap_closed(&surface, spans, n.1);
                        foot(&surface, spans, c, Some(within), None)
                    };
                    let off = |&(u, v): &(f64, f64)| {
                        let (u, v) = wrap_closed(&surface, spans, (u, v));
                        geom::dist(surface.value(u, v), c)
                    };
                    let feet = sides.into_iter().flatten().filter_map(from);
                    let nearest = feet.min_by(|a, b| off(a).total_cmp(&off(b)));
                    let found = nearest.or_else(|| foot(&surface, spans, c, hint, None));
                    (found?, None)
                }
            };
            let p = ed.curve.value(t);
            let at = if let Some(feet) = nearest {
                let at = nearest_foot(world, spans, p, found, tolerance);
                feet.borrow_mut().push(((t, spans, found), at));
                at
            } else {
                let q = wrap_closed(world, spans, found);
                match world.chart() {
                    Some(s) if s.sole_foot(p, q, tolerance) => found,
                    _ => on_edge(world, spans, p, found, tolerance),
                }
            };
            let motion = motion.filter(|_| at == found);
            hint = Some(at);
            let (u, v) = wrap_closed(&surface, spans, at);
            let (b, su, sv) = point_and_partials(&surface, u, v);
            let normal = geom::cross(su, sv);
            let nn = geom::dot(normal, normal);
            if motion.is_none() && (nn.is_nan() || nn <= 0.0) {
                return None;
            }
            // The exact motion of the foot: an edge that stands off its surface moves faster or
            // slower than its foot, by the width over the surface's radius.
            let (du, dv) = motion.unwrap_or_else(|| uv_velocity(&surface, spans, u, v, c, dc));
            let db = geom::add(geom::scale(su, du), geom::scale(sv, dv));
            Some((b, db, c, dc))
        })
    }

    /// The strip of edge `e` whose copy is the certified patch's pcurve `pc` over `(a, b)`, the
    /// way its loop walks it, on the face's spline. The pcurve shares the edge's parameter
    /// (its ends were matched to the edge's).
    fn certified_strip(
        &self,
        place: (usize, usize, usize),
        e: usize,
        pc: &Curve,
        (a, b): (f64, f64),
        exact: Option<Exact<'_>>,
    ) -> Option<Strip> {
        let origin = self.edges[e].start;
        let surface = translated_surface(&self.faces[place.0].surface, origin)?;
        let curve = translated_curve(&self.edges[e].curve, origin);
        let ts = curve_cuts(&surface, pc, a, b)?;
        Strip::ruled(place, origin, &ts, exact, |t| {
            let q = pc.value(t);
            let dq = pc.derivative(t);
            let (bp, su, sv) = point_and_partials(&surface, q[0], q[1]);
            let db = geom::add(geom::scale(su, dq[0]), geom::scale(sv, dq[1]));
            nearest_on(&curve, t, bp, db)
        })
    }

    /// The middle of the shell's vertex uses' box.
    fn shell_middle(&self, faces: &[usize]) -> V3 {
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for &f in faces {
            for lp in &self.faces[f].loops {
                for &(e, _) in &lp.edges {
                    for p in [self.edges[e].start, self.edges[e].end] {
                        for i in 0..3 {
                            lo[i] = lo[i].min(p[i]);
                            hi[i] = hi[i].max(p[i]);
                        }
                    }
                }
            }
        }
        if lo[0] > hi[0] {
            return [0.0; 3];
        }
        [0, 1, 2].map(|i| 0.5 * (lo[i] + hi[i]))
    }

    /// The strips closing the shell `faces`, each signed outward; `None` where the shell cannot
    /// be closed, and its faces' flux stands alone as before #670:
    /// - an edge used more than twice by its faces (a non-manifold shell; a seam, used twice by
    ///   one face, needs no strip: its two copies are one curve);
    /// - a loop whose reading in the shell is ambiguous, or an edge whose two uses do not run
    ///   opposite ways as read;
    /// - no face whose area vector shows which way its integration took its loops, or two
    ///   that disagree;
    /// - every strip is round-off: the shell is closed as written;
    /// - the strips do not close it.
    ///
    /// An edge used once, or whose two copies cannot both be rebuilt, keeps its ribbon open, and
    /// the others close.
    pub(super) fn shell_closure(&self, faces: &[usize]) -> Option<Closure<'_>> {
        let closing = self.closing(faces)?;
        closing.closes.then_some(closing.strips)
    }

    /// Whether `faces` are too far from closed for their volume to be published: exactly a solid's
    /// own, in any order, by its verdict; others of one solid, as a shell of it, at their own scale.
    /// Faces of several solids are measured together, and what two of those leave open can cancel.
    pub(super) fn left_open(&self, faces: &[usize]) -> bool {
        let whole = |solid: usize| {
            let own = &self.solids[solid].faces;
            let set = |faces: &[usize]| faces.iter().copied().collect::<BTreeSet<_>>();
            own.len() == faces.len() && set(own) == set(faces)
        };
        match faces.first().and_then(|&f| self.faces[f].solid) {
            Some(solid) if whole(solid) => self.solid_opening(solid).is_some(),
            Some(solid) if faces.iter().all(|&f| self.faces[f].solid == Some(solid)) => self
                .opening(&[faces], faces, WIDE_STRIPS_OF_A_SHELL)
                .is_some(),
            _ => self.opening(&[faces], faces, WIDE_STRIPS).is_some(),
        }
    }

    /// The solid is measured as one shell, and what its declared shells leave open must not
    /// cancel in that. Shells it does not declare are not told apart, and can. The verdict is kept,
    /// for it may take a search of the solid's surfaces.
    pub(super) fn solid_opening(&self, solid: usize) -> Option<&str> {
        let openings = self.net.openings.get_or_init(|| {
            let each = self.solids.iter().map(|_| OnceLock::new());
            each.collect()
        });
        let opening = openings[solid].get_or_init(|| self.compute_solid_opening(solid));
        opening.as_deref()
    }

    fn compute_solid_opening(&self, solid: usize) -> Option<String> {
        let faces = &self.solids[solid].faces;
        let whole = self.opening(&[faces], faces, WIDE_STRIPS);
        if whole.is_some() || self.declared_void_shells(solid) == 0 {
            return whole;
        }
        let (outer, voids) = self.volume_shells(solid)?;
        let shells: Vec<_> = std::iter::once(&outer).chain(&voids).collect();
        self.opening(&shells, faces, WIDE_STRIPS)
    }

    /// A line on why the solid has no volume: a face that cannot be measured, or what leaves its
    /// shell open. `None` where it has one, or [`Part::solid_volume_refused`] has other grounds.
    #[doc(hidden)]
    pub fn solid_refusal(&self, solid: usize) -> Option<String> {
        let mut faces = self.solids[solid].faces.clone();
        faces.retain(|&f| self.face_mass(f).is_none());
        let why = match faces.len() {
            0 => self.solid_opening(solid)?.to_owned(),
            _ => few("face", &faces) + " can't be measured",
        };
        Some(format!("solid {solid} has no volume: {why}"))
    }

    /// The share of the solid's area that [`WIDE_STRIPS`] is a limit to, the larger where it is
    /// judged in two ways, by all its faces and by the shells it declares; `None` where there is
    /// none to compare in one of them.
    pub(super) fn compared_share(&self, solid: usize) -> Option<f64> {
        let faces = &self.solids[solid].faces;
        let whole = self.share_of(&[faces], faces)?;
        let declared = self.declared_void_shells(solid) != 0;
        let Some((outer, voids)) = declared.then(|| self.volume_shells(solid)).flatten() else {
            return Some(whole);
        };
        let shells: Vec<_> = std::iter::once(&outer).chain(&voids).collect();
        Some(whole.max(self.share_of(&shells, faces)?))
    }

    /// The share of the area of `shells` that the strips applied take. `None` where it is not
    /// compared, or not the gaps': a face has no area or is missing, or a shell's edges are off their
    /// faces, or not measured, and no strips are applied to it, or the shells are left open by more
    /// than [`OPEN_SHELL`], with strips or without, or the strips applied run from false feet.
    fn share_of<S: AsRef<[usize]>>(&self, shells: &[S], faces: &[usize]) -> Option<f64> {
        let closings = self.closings(shells)?;
        let told = shells.iter().zip(&closings).all(|(faces, shell)| {
            shell.closes || {
                let gaps = self.edge_gaps(faces.as_ref());
                gaps.widest.is_none_or(|w| w == 0.0) && gaps.unmeasured == 0
            }
        });
        (told
            && !left_open(&closings)
            && self.lone_edges(shells, &closings, faces).is_none()
            && !self.strips_are_false(&closings))
        .then(|| applied_share(&closings))
    }

    /// Whether the strips applied would have another area by more than [`FALSE_STRIPS`] of it if
    /// they ran from the nearest places on their faces.
    fn strips_are_false(&self, shells: &[Closing<'_>]) -> bool {
        let applied = shells.iter().filter(|shell| shell.closes);
        let (mut extent, mut change) = (0.0, 0.0);
        for (_, strip) in applied.flat_map(|shell| &shell.strips) {
            extent += strip.extent;
            if let Some(near) = self.nearest_strip(strip, &NearestFeet::default()) {
                change += (near.extent - strip.extent).abs();
            }
        }
        change > FALSE_STRIPS * extent
    }

    /// The strip from the nearest places on its face, which are left in `feet`; `None` where that has
    /// a curve of its own for the edge.
    fn nearest_strip(&self, strip: &Strip, feet: &NearestFeet) -> Option<Strip> {
        let (face, i, k) = strip.place;
        if self.cache[face].mass.get()?.method != BoundaryMethod::Projected {
            return None;
        }
        let walk = self.cache[face].sides.get()?.walk((i, k))?;
        self.strip(strip.place, None, Some(&walk.panels), Some(feet), None)
    }

    fn closings<S: AsRef<[usize]>>(&self, shells: &[S]) -> Option<Vec<Closing<'_>>> {
        let closings = shells.iter().map(|faces| self.closing(faces.as_ref()));
        closings.collect()
    }

    /// Whether a face is missing beside the edges that `faces` use once ([`Part::lacks_a_face`]).
    /// There, strips that were not applied count as the cracks between two such edges do.
    fn lone_edges<S: AsRef<[usize]>>(
        &self,
        shells: &[S],
        closings: &[Closing<'_>],
        faces: &[usize],
    ) -> Option<String> {
        self.lacks_a_face(faces, |nearest| {
            let shells = shells
                .iter()
                .zip(closings)
                .filter(|(_, shell)| !shell.closes);
            let doubts = shells.map(|(faces, shell)| self.doubt(faces.as_ref(), shell, nearest));
            doubts.map(|(worth, _)| worth).sum::<f64>()
        })
    }

    /// What `shells` leave open that is too much for the volume of `faces`, all of them, in words.
    fn opening<S: AsRef<[usize]>>(
        &self,
        shells: &[S],
        faces: &[usize],
        wide: f64,
    ) -> Option<String> {
        let closings = self.closings(shells)?;
        let lone = self.lone_edges(shells, &closings, faces);
        if lone.is_some() {
            return lone;
        }
        if left_open(&closings) {
            return Some(OPEN.into());
        }
        let share = applied_share(&closings);
        if share > wide {
            let one_in = (1.0 / share).max(1.0);
            return Some(format!("gaps too large, 1 in {one_in:.0} of its surface"));
        }
        let moved = self.moved_by_strips(shells, &closings, faces);
        if moved > MOVED_BY_STRIPS && moved.is_finite() {
            let moved = 100.0 * moved;
            return Some(format!(
                "closing the gaps changes the volume by {moved:.1}%"
            ));
        }
        if self.strips_miss_the_nearest(shells, &closings, faces) {
            return Some("its closing strips don't run to the nearest points of its faces".into());
        }
        (moved > MOVED_BY_STRIPS || self.doubtful_strips_matter(shells, &closings, faces))
            .then(|| OPEN.into())
    }

    /// By what share of the volume of `faces`, as published, the strips applied to `shells` move it,
    /// each shell's about the mean of its vertices' uses, where its faces are measured from.
    /// Infinite where nothing is left of that volume.
    fn moved_by_strips<S: AsRef<[usize]>>(
        &self,
        shells: &[S],
        closings: &[Closing<'_>],
        faces: &[usize],
    ) -> f64 {
        let applied = shells
            .iter()
            .zip(closings)
            .filter(|(_, shell)| shell.closes);
        let moved = applied.map(|(faces, shell)| {
            let centre = self.vertex_use_mean(faces.as_ref());
            let fluxes = shell.strips.iter().map(|(sign, s)| sign * s.flux(centre));
            fluxes.sum::<f64>().abs() / 3.0
        });
        let moved: f64 = moved.sum();
        if moved == 0.0 {
            return 0.0;
        }
        moved
            / self
                .shell_gauge(faces)
                .map_or(0.0, |(volume, _)| volume.abs())
    }

    /// Whether the strips applied to `shells` move the volume of `faces` by more than
    /// [`REJECTED_STRIPS`] of it, and it would be another by more than that with the nearest feet.
    fn strips_miss_the_nearest<S: AsRef<[usize]>>(
        &self,
        shells: &[S],
        closings: &[Closing<'_>],
        faces: &[usize],
    ) -> bool {
        if self.moved_by_strips(shells, closings, faces) <= REJECTED_STRIPS {
            return false;
        }
        let applied = shells
            .iter()
            .zip(closings)
            .filter(|(_, shell)| shell.closes);
        let change = applied.map(|(faces, shell)| {
            let centre = self.vertex_use_mean(faces.as_ref());
            // A false foot that the face and its strip share moves nothing, and one that only the
            // face has is not seen in its strip: what the face would change by counts, signed.
            let changes = shell.strips.iter().filter_map(|&(sign, strip)| {
                let (near, lost) = self.nearest_flux(strip, centre)?;
                Some(sign * (near - strip.flux(centre)) + lost)
            });
            changes.sum::<f64>().abs() / 3.0
        });
        let volume = self.shell_gauge(faces).map_or(0.0, |(volume, _)| volume);
        change.sum::<f64>() > REJECTED_STRIPS * volume.abs()
    }

    /// Whether the strips that did not close their shell, applied or not, may have cost the volume
    /// of `faces` more than [`REJECTED_STRIPS`] of it. That is the volume as published, small where
    /// a wall is thin: what an outer shell and its voids hold each by themselves does not count.
    fn doubtful_strips_matter<S: AsRef<[usize]>>(
        &self,
        shells: &[S],
        closings: &[Closing<'_>],
        faces: &[usize],
    ) -> bool {
        let doubts = |nearest: bool| {
            let shells = shells.iter().zip(closings);
            let each = shells.map(|(faces, shell)| self.doubt(faces.as_ref(), shell, nearest));
            each.fold((0.0, 0.0), |sum, (worth, lack)| {
                (sum.0 + worth, sum.1 + lack)
            })
        };
        let (worth, _) = doubts(false);
        if worth == 0.0 {
            return false;
        }
        let volume = self.shell_gauge(faces).map_or(0.0, |(volume, _)| volume);
        let limit = REJECTED_STRIPS * volume.abs();
        // The nearest points take a search of the whole surface.
        worth > limit && {
            let (worth, lack) = doubts(true);
            worth > limit || lack > EXCUSED_STRIPS * volume.abs()
        }
    }

    /// What the strips that did not close the shell of `faces` are worth of a volume, all together
    /// and with their signs. Rejected ones are taken by the `nearest` points of their faces, and
    /// with what the walk's false ones cost the faces.
    fn doubt(&self, faces: &[usize], shell: &Closing<'_>, nearest: bool) -> (f64, f64) {
        let extent: f64 = shell.strips.iter().map(|(_, s)| s.extent).sum();
        if shell.closes && shell.left <= LEFT_BY_STRIPS * extent {
            return (0.0, 0.0);
        }
        let centre = self.vertex_use_mean(faces);
        let (mut worth, mut net, mut cost) = (0.0, 0.0, 0.0);
        for &(sign, strip) in &shell.strips {
            let near = (nearest && !shell.closes).then(|| self.nearest_flux(strip, centre));
            let (flux, lost) = near.flatten().unwrap_or((strip.flux(centre), 0.0));
            worth += flux.abs() / 3.0;
            net += sign * flux / 3.0;
            cost += lost.abs() / 3.0;
        }
        if shell.closes {
            let loops = faces.iter().flat_map(|&f| &self.faces[f].loops);
            let edges = loops.flat_map(|lp| &lp.edges);
            let points = edges.flat_map(|&(e, _)| &self.edges[e].samples);
            let far = points.map(|&p| geom::dist(p, centre));
            cost += shell.left * far.fold(0.0, f64::max) / 3.0;
        }
        (worth + cost, net.abs() + cost)
    }

    /// The flux about `centre` of `strip` by the points of its face nearest the edge, and what the
    /// face's own flux out of its shell would change by with them; `None` where the face has a curve
    /// of its own for the edge. The walk's feet may lie across a sharp edge or on another leg, which costs the
    /// face nothing where the edge runs along the surface's own lines, and else can cost all of it.
    fn nearest_flux(&self, strip: &Strip, centre: V3) -> Option<(f64, f64)> {
        let (face, i, k) = strip.place;
        let feet = NearestFeet::default();
        let near = self.nearest_strip(strip, &feet)?;
        let sides = self.cache[face].sides.get()?;
        let walk = sides.walk((i, k))?;
        // The strip runs over the walk's own nodes, and has sought each of them.
        let mut feet = feet.into_inner().into_iter();
        let surface = &self.faces[face].surface;
        let curve = &self.edges[self.faces[face].loops[i].edges[k].0].curve;
        let chart = surface.chart()?;
        let tolerance = stall_tolerance(chart.control_bounds());
        let spans = closed_spans(surface);
        let (along_v, from) = walk.inner;
        let span = if along_v { spans.1 } else { spans.0 };
        // What the walk's integral adds at a foot that moves so.
        let adds = |(u, v): (f64, f64), (du, dv): (f64, f64)| {
            let (weight, end) = if along_v { (-du, v) } else { (dv, u) };
            if weight == 0.0 {
                return Some(0.0);
            }
            let line = surface_cuts(surface, span, along_v, from, end)?;
            let [flux] = integrate(&line, |s| {
                let at = if along_v { (u, s) } else { (s, v) };
                let (u, v) = wrap_closed(surface, spans, at);
                let (p, su, sv) = point_and_partials(surface, u, v);
                Some([geom::dot(geom::sub(p, centre), geom::cross(su, sv))])
            })?;
            Some(weight * flux)
        };
        let mut cost = 0.0;
        for panel in &walk.panels {
            let half = 0.5 * (panel.ends.1 - panel.ends.0);
            let rule = kronrod_nodes().iter().filter(|node| node.2 != 0.0);
            for (&(t, own, moves), &(_, _, weight)) in panel.nodes.iter().zip(rule) {
                let p = curve.value(t);
                let sought = feet.next().filter(|(of, _)| *of == (t, spans, own));
                let (u, v) = sought.map_or_else(
                    || nearest_foot(surface, spans, p, own, tolerance),
                    |(_, foot)| foot,
                );
                // A search from elsewhere ends at the same foot but for round-off, and the walk's
                // integral then adds the same.
                if same_foot(chart.domain(), spans, (u, v), own) {
                    continue;
                }
                #[cfg(test)]
                MOVED_FEET.with(|n| n.set(n.get() + 1));
                let turning = uv_velocity(surface, spans, u, v, p, curve.derivative(t));
                let at = beside(spans, (u, v), own);
                cost += weight * half * (adds(at, turning)? - adds(own, moves)?);
            }
        }
        let out = if self.faces[face].reversed { -1.0 } else { 1.0 };
        Some((near.flux(centre), out * sides.direction(i)? * cost))
    }

    /// Ordered by edge, so that what is summed over them is summed in the same order every time.
    fn edge_uses(&self, faces: &[usize]) -> EdgeUses {
        let mut uses = EdgeUses::new();
        for &f in faces {
            for (i, lp) in self.faces[f].loops.iter().enumerate() {
                if lp.vertex.is_some() {
                    continue;
                }
                for (k, &(e, forward)) in lp.edges.iter().enumerate() {
                    uses.entry(e).or_default().push((f, i, k, forward));
                }
            }
        }
        uses
    }

    /// The gaps along the edges of `faces`. Unlike [`Part::closing`] it needs no shell: a face may
    /// be missing, or have no area.
    pub(super) fn edge_gaps(&self, faces: &[usize]) -> EdgeGaps {
        let mut gaps = EdgeGaps::default();
        let mut off = Vec::new();
        for uses in self.edge_uses(faces).values() {
            let strips = match uses.as_slice() {
                // A seam: its two copies are one curve.
                [a, b] if a.0 == b.0 => continue,
                [a, b] => {
                    [a, b].map(|&(f, i, k, _)| self.face_strips(f).0.get(i)?.get(k)?.as_ref())
                }
                _ => [None, None],
            };
            let [Some(a), Some(b)] = strips else {
                gaps.unmeasured += 1;
                continue;
            };
            gaps.widest = Some(0.0);
            off.extend([a, b].into_iter().filter(|strip| !strip.negligible));
        }
        // A strip can run from another leg of a bent sheet, so it is an upper limit to the gap. The
        // nearest place takes a search of the whole surface: from the widest strip down, until none
        // is left that could be wider.
        off.sort_by(|a, b| b.width.total_cmp(&a.width));
        for strip in off {
            let widest = gaps.widest.unwrap_or(0.0);
            if strip.width <= widest {
                break;
            }
            let gap = self.gap_beyond(strip, widest).unwrap_or(strip.width);
            gaps.widest = Some(widest.max(gap.min(strip.width)));
        }
        gaps
    }

    /// How far the edge of `strip` lies from the nearest place on its face, or `widest` where that is
    /// no less; `None` where the face has a curve of its own for the edge. A spline surface is
    /// searched in two ways, and the nearer place counts: [`nearest_foot`] can miss the nearest one
    /// past a sharp fold, and the search knot span by knot span past a tight bend within a span.
    /// (The first stays as it is: whether there is a volume hangs on it.)
    fn gap_beyond(&self, strip: &Strip, widest: f64) -> Option<f64> {
        let near = |strip: &Strip| self.nearest_strip(strip, &NearestFeet::default());
        let (face, i, k) = strip.place;
        let surface = &self.faces[face].surface;
        let Surface::Freeform { surface: s, .. } = surface else {
            return Some(near(strip)?.width);
        };
        if self.cache[face].mass.get()?.method != BoundaryMethod::Projected {
            return None;
        }
        let walk = self.cache[face].sides.get()?.walk((i, k))?;
        let curve = &self.edges[self.faces[face].loops[i].edges[k].0].curve;
        let (turns, spans) = (closed_spans(surface), s.knot_spans());
        let tolerance = stall_tolerance(s.control_bounds());
        let nodes = walk.panels.iter().flat_map(|panel| &panel.nodes);
        Some(nodes.fold(widest, |widest, &(t, foot, _)| {
            let p = curve.value(t);
            let off = |q| {
                let (u, v) = wrap_closed(surface, turns, q);
                geom::dist(s.value(u, v), p)
            };
            let near = s.distance_by_span(&spans, p, off(foot), widest);
            if near <= widest {
                return widest;
            }
            near.min(off(nearest_foot(surface, turns, p, foot, tolerance)))
                .max(widest)
        }))
    }

    /// The furthest a vertex of the edges of `faces` lies from the curve of an edge that ends at
    /// it; `None` where there is no edge, or one whose distance is no number.
    pub(super) fn corner_gap(&self, faces: &[usize]) -> Option<f64> {
        let uses = self.edge_uses(faces);
        let ends = uses.keys().flat_map(|&e| {
            let edge = &self.edges[e];
            [edge.start, edge.end].map(|p| {
                let nearest = edge.curve.value(edge.curve.parameter(p));
                Some(geom::dist(nearest, p)).filter(|gap| gap.is_finite())
            })
        });
        ends.reduce(|a, b| Some(a?.max(b?))).flatten()
    }

    /// The strips of the shell's edges, signed outward, whether or not they close it, and the
    /// round-off in them all; `None` where the shell's structure or directions give no sign.
    fn signed_strips(&self, faces: &[usize], exact: bool) -> Option<(Closure<'_>, f64)> {
        let readings = self.loop_readings();
        let uses = self.edge_uses(faces);
        let reading = |f: usize, i: usize| match readings.get(f)?.get(i)? {
            LoopReading::AsWritten => Some(1.0),
            LoopReading::Reversed => Some(-1.0),
            LoopReading::Ambiguous => None,
        };
        // The shell's structure first, so a shell that cannot be closed builds no strips.
        let mut pairs = Vec::new();
        for list in uses.values() {
            match list.as_slice() {
                // Nothing to close it to: its ribbon stays open, and the rest close.
                [_] => {}
                [a, b] if a.0 == b.0 => {}
                [a, b] => {
                    let ra = reading(a.0, a.1)? * if a.3 { 1.0 } else { -1.0 };
                    let rb = reading(b.0, b.1)? * if b.3 { 1.0 } else { -1.0 };
                    if ra == rb {
                        return None;
                    }
                    pairs.push([a, b]);
                }
                _ => return None,
            }
        }
        // An edge whose copies cannot both be rebuilt keeps its ribbon open; the rest close.
        let mut strips = Vec::new();
        for pair in pairs {
            let built = pair.map(|&(f, i, k, _)| {
                let strips = if exact {
                    self.exact_strips(f).strips.as_ref()?
                } else {
                    self.face_strips(f)
                };
                let strip = strips.0.get(i)?.get(k)?.as_ref()?;
                Some((f, reading(f, i)?, strip))
            });
            if exact && built.iter().any(Option::is_none) {
                return None;
            }
            if let [Some(a), Some(b)] = built {
                strips.extend([a, b]);
            }
        }
        if strips.is_empty() {
            return None;
        }
        // Which way the integrations took the loops the shell reads: the faces' area vectors
        // against their copies' rims (Stokes), from each face whose area vector decides it.
        // The rims are taken about the shell's middle: a loop whose copies do not quite meet
        // at its vertices has a rim that depends on the point, by the gaps times its distance.
        let middle = self.shell_middle(faces);
        let mut rims: std::collections::BTreeMap<usize, V3> = Default::default();
        for &(f, sign, strip) in &strips {
            let rim = rims.entry(f).or_insert([0.0; 3]);
            *rim = geom::add(*rim, geom::scale(strip.rim_about(middle), sign));
        }
        let mut way = None;
        for (&f, &rim) in &rims {
            let [area, _, nx, ny, nz] = self.net_face_terms(f)?;
            let sense = if self.faces[f].reversed { -1.0 } else { 1.0 };
            let vector = geom::scale([nx, ny, nz], sense);
            let size = geom::norm(vector);
            // Decided where the area vector is not lost in the face's own area, and its copies'
            // rims give it (a face with an apex or an unclosed seam may not).
            let off = geom::dist(vector, rim).min(geom::dist(vector, geom::scale(rim, -1.0)));
            if size <= 1e-6 * area || off > 1e-3 * size {
                continue;
            }
            let vote = geom::dot(vector, rim).signum();
            match way {
                None => way = Some(vote),
                Some(w) if w != vote => return None,
                _ => {}
            }
        }
        let way = way?;
        let slack: f64 = strips.iter().map(|(_, _, strip)| strip.slack).sum();
        let closure: Closure<'_> = strips
            .into_iter()
            .filter(|(_, _, strip)| !strip.negligible)
            .map(|(_, sign, strip)| (way * sign, strip))
            .collect();
        Some((closure, slack))
    }

    /// How the shell closes. Where its strips do not close it, they are summed once more, exactly:
    /// what a shell has open can cancel, as at the two ends of a symmetric blade, and then its
    /// strips must too, to far less than they are first summed to. Then they must close it to
    /// round-off: strips that halve what is open now, and did not before, do not close it.
    fn closing(&self, faces: &[usize]) -> Option<Closing<'_>> {
        let shell = self.closing_by(faces, false)?;
        if shell.closes
            || shell.strips.is_empty()
            || shell.missed > NEARLY_CLOSED
            || !self.sums_exactly(faces)
        {
            return Some(shell);
        }
        let exact = self.closing_by(faces, true)?;
        Some(if exact.closes { exact } else { shell })
    }

    fn closing_by(&self, faces: &[usize], exact: bool) -> Option<Closing<'_>> {
        let (strips, slack) = self.signed_strips(faces, exact).unwrap_or_default();
        // The strips must close the shell: its area vector, which a closed surface has zero,
        // at least halves, or ends within 1e-11 of the shell's area (where the faces' own
        // round-off is as large as the strips) or within the round-off the strips' world
        // coordinates leave in it (a sliver far from the origin). Where the strips leave it open, the shell is open
        // elsewhere too (a face's own wire open between its edges); where they open it, a copy
        // was not rebuilt as its face integrated it (a revolve's walk beside its poles): either
        // way they are not its closure.
        let (mut open, mut total) = ([0.0; 3], 0.0);
        for &f in faces {
            let [area, _, nx, ny, nz] = self.net_face_terms(f)?;
            let sense = if self.faces[f].reversed { -1.0 } else { 1.0 };
            open = geom::add(open, geom::scale([nx, ny, nz], sense));
            total += area.abs();
        }
        let closed = strips.iter().fold(open, |sum, &(sign, strip)| {
            geom::add(sum, geom::scale(strip.area, sign))
        });
        let (open, closed) = (geom::norm(open), geom::norm(closed));
        let closes = !strips.is_empty()
            && (closed <= 1e-11 * total || closed <= slack || !exact && closed <= 0.5 * open);
        let extent: f64 = strips.iter().map(|(_, strip)| strip.extent).sum();
        Some(Closing {
            strips,
            closes,
            left: if closes { closed } else { open },
            area: total,
            missed: closed / extent,
        })
    }
}

#[cfg(test)]
mod tests;
