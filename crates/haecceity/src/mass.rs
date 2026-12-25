//! Areas and volumes (`BRepGProp`): surface integrals over each face's trimmed parameter
//! domain, reduced by Green's theorem to boundary integrals. An evaluable explicit
//! STEP master trim defines the region. If it cannot be integrated, use the
//! foot points of the 3D edge curves on the surface. The two regions may differ
//! by the file's own 2D/3D disagreement. See `docs/face-integration-work.md`.
//! `tests/face_areas.rs` checks every corpus face against OpenCascade.
//!
//! ∬_D f du dv = −∮ H du with H(u, v) = ∫ f(u, s) ds from a fixed v, or ∮ G dv with
//! G(u, v) = ∫ f(s, v) ds from a fixed u. The first ignores boundary pieces of constant u
//! (seams, which files may omit) and serves faces whose loops run round u; the second ignores
//! pieces of constant v (a sphere's poles, a cone's apex) and serves every other face. Where a
//! loop runs round u and ends at a singular line, H starts from that line, and G starts from a
//! B-spline side that collapses to a point, so the line itself contributes nothing and the
//! parameter left undetermined there does not matter. Along each edge the integral is
//! adaptive (Gauss–Kronrod), split where the foot point turns a corner onto or off the
//! surface's boundary or crosses a knot line. The UV integrator reads each loop's direction
//! from the geometry. Spheres use oriented wires in space, and closed carriers with only
//! seams or collapsed sides can be integrated directly over their parameter rectangle.

mod closed;
mod declared;
mod fold;
mod inertia;
mod missing;
mod net;
mod patch;
mod preferred;
#[cfg(test)]
mod publication_tests;
mod ribbon;
#[cfg(test)]
mod shapes;
mod sphere;
pub(crate) use declared::{BoundaryPolicy, EdgeDeviations};
pub(super) use declared::{
    DeclaredBoundary, EdgeTrim, SelectedCurve, SelectedCurvePool, TrimCrossings, TrimSamples,
};
pub use inertia::SolidInertia;
pub(super) use inertia::SolidInertiaCache;
pub(super) use preferred::PreferredPaths;
pub(super) use ribbon::{ExactStrips, FaceStrips};
pub(super) use sphere::SpherePatch;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::OnceLock;

use super::brep::Part;
use super::geom::{self, Curve, Surface, V3};
use super::nurbs::breaks;
use super::sampling::{edge_interval, extreme_parameters};
use super::uv::UvLoop;
pub(crate) use net::{NetCache, Recorded};

fn bisect_cut(mut lo: f64, mut hi: f64, before_cut: impl Fn(f64) -> bool) -> f64 {
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        let endpoint = if before_cut(mid) { &mut lo } else { &mut hi };
        // A fixed bracket gives the same midpoint and the same decision on every
        // remaining step. Compare bits so signed zero cannot hide an interval change.
        if mid.to_bits() == endpoint.to_bits() {
            return mid;
        }
        *endpoint = mid;
    }
    0.5 * (lo + hi)
}

const MAX_CACHED_CUTS: usize = 2048;

/// Points per parameter direction of the grid [`Part::void_misplaced`] samples each void face
/// with.
const PLACEMENT_GRID: usize = 8;

/// Cut searches within one legacy integral of a face. The surface, its parameter
/// domain, and its edges are fixed across the coarse and refined passes. The edge
/// index, ordered bracket and original UV seed then determine the entire search,
/// including how a failed projection contributes to the bracket.
#[derive(Default)]
struct CutCache {
    cuts: HashMap<(usize, [u64; 4]), f64>,
}

impl CutCache {
    fn search(
        &mut self,
        edge: usize,
        bracket: (f64, f64),
        seed: (f64, f64),
        find: impl FnOnce() -> f64,
    ) -> f64 {
        let parameters = [bracket.0, bracket.1, seed.0, seed.1].map(f64::to_bits);
        let key = (edge, parameters);
        if let Some(&cut) = self.cuts.get(&key) {
            return cut;
        }
        let cut = find();
        if self.cuts.len() < MAX_CACHED_CUTS {
            self.cuts.insert(key, cut);
        }
        cut
    }
}

/// Gauss–Legendre nodes and weights on [-1, 1], in ascending order.
fn gauss_nodes() -> &'static [(f64, f64)] {
    static NODES: OnceLock<Vec<(f64, f64)>> = OnceLock::new();
    NODES.get_or_init(|| gauss_legendre(16))
}

fn gauss_legendre(order: usize) -> Vec<(f64, f64)> {
    (0..order)
        .map(|i| {
            // Newton on the Legendre polynomial from Chebyshev's estimate of the root.
            let mut x = (std::f64::consts::PI * (i as f64 + 0.75) / (order as f64 + 0.5)).cos();
            let mut derivative = 0.0;
            for _ in 0..100 {
                let (mut p0, mut p1) = (1.0, x);
                for k in 2..=order {
                    let k = k as f64;
                    (p0, p1) = (p1, ((2.0 * k - 1.0) * x * p1 - (k - 1.0) * p0) / k);
                }
                derivative = order as f64 * (x * p1 - p0) / (x * x - 1.0);
                let step = p1 / derivative;
                x -= step;
                if step.abs() < 1e-16 {
                    break;
                }
            }
            (x, 2.0 / ((1.0 - x * x) * derivative * derivative))
        })
        .rev() // ascending, so a panel's nodes are visited in walking order
        .collect()
}

/// ∫ f over the interval running through `cuts` in order, one Gauss panel between each
/// consecutive pair, for every component of f at once; `None` as soon as f is (the face's
/// integration budget is spent, [`spend_work`]).
fn integrate<const N: usize>(
    cuts: &[f64],
    f: impl Fn(f64) -> Option<[f64; N]>,
) -> Option<[f64; N]> {
    let mut total = [0.0; N];
    for w in cuts.windows(2) {
        let (half, centre) = (0.5 * (w[1] - w[0]), 0.5 * (w[1] + w[0]));
        for &(x, weight) in gauss_nodes() {
            let y = f(centre + half * x)?;
            for k in 0..N {
                total[k] += weight * half * y[k];
            }
        }
    }
    Some(total)
}

/// The Legendre coefficients 14 and 15 of a function from its values at the [`gauss_nodes`]:
/// each node's weight times (2k + 1)/2 · P_k at the node, k = 14, 15.
fn gauss_tail() -> &'static [[f64; 2]] {
    static TAIL: OnceLock<Vec<[f64; 2]>> = OnceLock::new();
    TAIL.get_or_init(|| {
        gauss_nodes()
            .iter()
            .map(|&(x, w)| {
                let (mut p0, mut p1) = (1.0, x);
                let mut p = [0.0; 16];
                p[0] = p0;
                p[1] = p1;
                for (k, slot) in p.iter_mut().enumerate().skip(2) {
                    let kf = k as f64;
                    (p0, p1) = (p1, ((2.0 * kf - 1.0) * x * p1 - (kf - 1.0) * p0) / kf);
                    *slot = p1;
                }
                [w * 14.5 * p[14], w * 15.5 * p[15]]
            })
            .collect()
    })
}

/// How large the area density's last two Legendre coefficients on a panel may be for one
/// 16-point Gauss rule to resolve it, relative to its mean magnitude. They decay as ρ^-k for a
/// density analytic in a Bernstein ellipse of parameter ρ, and the rule's error as ρ^-32: a
/// tail of 1e-6 leaves an error near 1e-13 of the panel's integral.
const GAUSS_TAIL: f64 = 1e-6;

/// How often the Legendre tail alone may halve a panel.
const MAX_TAIL_DEPTH: usize = 10;

/// How often [`integrate_resolved`] halves an unresolved panel before it asks each halving to
/// pay its way by [`TAIL_GAIN`]. A density whose singularity is near but off the span (#601's
/// slabs, a twisted ribbon) can take a few halvings before its tail starts to fall.
const FREE_TAIL_DEPTH: usize = 4;

/// How much a halving past [`FREE_TAIL_DEPTH`] must shrink a panel's relative Legendre tail
/// for [`integrate_resolved`] to keep halving it. An analytic density's tail falls by orders
/// of magnitude once halving moves its singularity relatively farther off; one that does not
/// fall (round-off in a density near zero beside a degenerate point, where |S_u × S_v| is the
/// small difference of large products, or a singularity at the panel's end) would be halved
/// to the deepest level for nothing (cadgenbench cgb207: +89% integration cost).
const TAIL_GAIN: f64 = 2.0;

const MAX_CHECK_SPLITS: usize = 256;
const MAX_CHECK_DEPTH: usize = 2 * MAX_DEPTH;

#[derive(Clone, Copy, Default)]
struct PanelMoments([f64; 3]);

impl PanelMoments {
    fn add(&mut self, node: f64, term: f64) {
        self.0[0] += term;
        self.0[1] += node * term;
        self.0[2] += node * node * term;
    }
}

fn check_nodes() -> &'static [(f64, f64)] {
    static CHECK_NODES: OnceLock<Vec<(f64, f64)>> = OnceLock::new();
    CHECK_NODES.get_or_init(|| {
        let rule = gauss_legendre(14);
        [-1., 1.]
            .into_iter()
            .flat_map(|side| {
                rule.iter()
                    .map(move |&(node, weight)| (0.5 * (node + side), 0.5 * weight))
            })
            .collect()
    })
}

fn split_error<const N: usize>(
    a: f64,
    b: f64,
    whole: PanelMoments,
    index: usize,
    density: &impl Fn(f64) -> Option<[f64; N]>,
) -> Option<f64> {
    let mut split = PanelMoments::default();
    let half = 0.5 * (b - a);
    let centre = 0.5 * (a + b);
    for &(node, weight) in check_nodes() {
        let value = density(centre + half * node)?[index];
        split.add(node, weight * half * value);
    }
    discrepancy(whole, split)
}

fn discrepancy(whole: PanelMoments, split: PanelMoments) -> Option<f64> {
    let mut error = 0.0_f64;
    for (left, right) in whole.0.into_iter().zip(split.0) {
        let difference = (left - right).abs();
        if !difference.is_finite() {
            return None;
        }
        error = error.max(difference);
    }
    Some(error)
}

fn interpolation<const COUNT: usize>(indices: [usize; COUNT]) -> Vec<[f64; COUNT]> {
    let nodes = indices.map(|index| gauss_nodes()[index].0);
    check_nodes()
        .iter()
        .map(|&(at, _)| {
            nodes.map(|base| {
                nodes
                    .iter()
                    .filter(|&&node| node != base)
                    .map(|&node| (at - node) / (base - node))
                    .product()
            })
        })
        .collect()
}

fn reconstructed_error<const COUNT: usize>(
    matrix: &[[f64; COUNT]],
    samples: &[[f64; 4]; COUNT],
    half: f64,
    whole: PanelMoments,
) -> Option<f64> {
    let mut split = PanelMoments::default();
    let reference = samples[0][3];
    for (row, &(node, weight)) in matrix.iter().zip(check_nodes()) {
        let mut value = [0.; 4];
        for (&coefficient, sample) in row.iter().zip(samples) {
            for axis in 0..4 {
                value[axis] += coefficient * sample[axis];
            }
        }
        let [x, y, z, denominator] = value;
        if !(denominator >= 0.5 * reference && denominator <= 2. * reference) {
            return None;
        }
        let density = geom::norm([x, y, z]) / denominator.powi(3);
        split.add(node, weight * half * density);
    }
    discrepancy(whole, split).filter(|&error| error <= 1e-13 * whole.0[0].abs())
}

fn split_tolerance(area: f64) -> f64 {
    let round_off = (f64::EPSILON.sqrt() * area).min(geom::COORD_FLOOR.powi(2));
    (1e-11 * area).max(round_off)
}

/// The translated retry can also refine small inner discrepancies if
/// their sum exceeded the face allowance on the first pass.
enum Projection<'a> {
    Stock(&'a std::cell::Cell<bool>),
    Recentred {
        origin: V3,
        swapped: bool,
        refine: bool,
    },
}

impl Projection<'_> {
    fn resolved(&self, error: f64, area: f64) -> bool {
        let resolved = error <= split_tolerance(area);
        #[cfg(test)]
        let resolved =
            resolved && !(matches!(self, Self::Stock(_)) && tests::STOCK_UNRESOLVED.get());
        if !resolved && let Self::Stock(failed) = self {
            failed.set(true);
        }
        resolved
    }

    fn refinement_weight(&self, weight: f64) -> f64 {
        // Normally a single panel must cost 1% of the absolute face floor
        // to justify another split. Near a fold tens of thousands of small
        // discrepancies can add up. Allow for 100,000 such contributions
        // on retry. Only the split trigger changes, never the error charge.
        match self {
            Self::Recentred { refine: true, .. } => weight * 1000.,
            _ => weight,
        }
    }
}

/// [`integrate`] over a spline's knot spans. The Legendre tail of component `index` asks
/// for refinement on steep patches (#601), but a small tail need not mean convergence
/// (#769). Check the area and its first two moments about the panel centre on fresh nodes
/// on both halves. Extra splits are bounded; every remaining discrepancy, including at the
/// depth limit, is charged in absolute value to the face. Unsplit panels keep the original
/// summation order. A split panel's rule is taken back out of the sum and its halves' added.
///
/// Within one knot span write the homogeneous surface as H = (W S, W), degree p along
/// the inner parameter. The components of W³ (S_u × S_v) are signed 3-row minors of
/// (H, H_u, H_v). Their degree is at most 3p−2: the leading terms of H and its inner
/// derivative are proportional. Eight nodes through cubic, or sixteen through quintic,
/// therefore determine both this vector and W exactly. Interpolate those polynomials,
/// not the norm: take the norm and divide by W³ at the same 28 fresh check nodes.
/// Use direct evaluation for poorly spaced or ill-conditioned samples and on disagreement.
/// An offset has no rational degree here. Its unit normal introduces a square root.
fn integrate_resolved<const N: usize>(
    cuts: &[f64],
    f: impl Fn(f64) -> Option<([f64; N], V3, f64)>,
    index: usize,
    refinement_weight: f64,
    rational_degree: Option<usize>,
) -> Option<([f64; N], f64)> {
    let index = index.min(N - 1);
    // One rule over (a, b), each node's term added to `into` as [`integrate`] adds it: the
    // panel's sum and its tail relative to its mean |density|.
    let mut error = 0.;
    let mut extra_splits = 0;
    let mut rule = |a: f64, b: f64, into: &mut [f64; N], depth: usize, parent: f64| {
        let (half, centre) = (0.5 * (b - a), 0.5 * (b + a));
        let mut sum = [0.0; N];
        let mut moments = PanelMoments::default();
        let (mut tail, mut size) = ([0.0; 2], 0.0);
        let mut reconstruct =
            N != 4 && matches!(rational_degree, Some(0..=5)) && half.abs() > 1e-4 * centre.abs();
        let mut samples = [[0.; 4]; 16];
        for ((&(x, weight), t), sample) in gauss_nodes().iter().zip(gauss_tail()).zip(&mut samples)
        {
            let (y, normal, denominator) = f(centre + half * x)?;
            reconstruct &= y[index] == geom::norm(normal) && denominator > 0.;
            let [nx, ny, nz] = geom::scale(normal, denominator.powi(3));
            *sample = [nx, ny, nz, denominator];
            for k in 0..N {
                into[k] += weight * half * y[k];
                sum[k] += weight * half * y[k];
            }
            moments.add(x, weight * half * y[index]);
            tail[0] += t[0] * y[index];
            tail[1] += t[1] * y[index];
            size += weight * y[index].abs();
        }
        // `size` is twice the mean magnitude; the coefficients are on the same scale.
        let ratio = (tail[0].abs() + tail[1].abs()) / (0.5 * size);
        let can_split = centre != a && centre != b;
        if can_split
            && depth < MAX_TAIL_DEPTH
            && ratio > GAUSS_TAIL
            && (depth < FREE_TAIL_DEPTH || ratio * TAIL_GAIN <= parent)
        {
            return Some((sum, Some(ratio)));
        }
        let estimate = if !reconstruct {
            None
        } else if matches!(rational_degree, Some(0..=3)) {
            const SUBSET: [usize; 8] = [0, 2, 4, 6, 9, 11, 13, 15];
            static CUBIC: OnceLock<Vec<[f64; 8]>> = OnceLock::new();
            let matrix = CUBIC.get_or_init(|| interpolation(SUBSET));
            reconstructed_error(matrix, &SUBSET.map(|slot| samples[slot]), half, moments)
        } else {
            static QUINTIC: OnceLock<Vec<[f64; 16]>> = OnceLock::new();
            let matrix = QUINTIC.get_or_init(|| interpolation(std::array::from_fn(|slot| slot)));
            reconstructed_error(matrix, &samples, half, moments)
        };
        let difference =
            estimate.or_else(|| split_error(a, b, moments, index, &|at| Some(f(at)?.0)))?;
        if can_split
            && depth < MAX_CHECK_DEPTH
            && difference > 1e-9 * sum[index].abs()
            && difference * refinement_weight > geom::COORD_FLOOR.powi(2) * 0.01
            && extra_splits < MAX_CHECK_SPLITS
        {
            extra_splits += 1;
            return Some((sum, Some(ratio)));
        }
        error += difference;
        Some((sum, None))
    };
    // (a, b) by its halves, each halved in turn while it asks for it.
    fn halves<const N: usize>(
        rule: &mut impl FnMut(f64, f64, &mut [f64; N], usize, f64) -> Option<([f64; N], Option<f64>)>,
        (a, b): (f64, f64),
        depth: usize,
        parent: f64,
    ) -> Option<[f64; N]> {
        let m = 0.5 * (a + b);
        let mut out = [0.0; N];
        for (a, b) in [(a, m), (m, b)] {
            let (sum, split) = rule(a, b, &mut [0.0; N], depth, parent)?;
            let part = if let Some(ratio) = split {
                halves(rule, (a, b), depth + 1, ratio)?
            } else {
                sum
            };
            for k in 0..N {
                out[k] += part[k];
            }
        }
        Some(out)
    }
    let mut total = [0.0; N];
    for w in cuts.windows(2) {
        let (sum, split) = rule(w[0], w[1], &mut total, 0, f64::INFINITY)?;
        if let Some(ratio) = split {
            let refined = halves(&mut rule, (w[0], w[1]), 1, ratio)?;
            for k in 0..N {
                total[k] += refined[k] - sum[k];
            }
        }
    }
    Some((total, error))
}

/// The face's shared moment integration, one result per consumer (`Part::face_raw_moments`).
#[derive(Clone, Copy, Debug)]
pub(super) struct RawMoments {
    local: Option<[f64; 26]>,
    centre: Option<[f64; 26]>,
}

#[derive(Clone, Debug)]
pub(super) struct IntegralOrigin {
    placement: crate::step::Placement,
    source: std::sync::Arc<Part>,
}

impl IntegralOrigin {
    pub(super) fn new(source: Part, placement: crate::step::Placement) -> Self {
        Self {
            placement,
            source: std::sync::Arc::new(source),
        }
    }

    pub(super) fn for_recognition(&self) -> Self {
        Self {
            placement: self.placement,
            source: self.source.recognition_source(),
        }
    }

    pub(super) fn placed(&self, outer: &crate::step::Placement) -> Self {
        Self {
            placement: crate::step::compose(outer, &self.placement),
            source: self.source.clone(),
        }
    }

    fn place_point(&self, point: V3) -> V3 {
        self.placement
            .map(|row| geom::dot([row[0], row[1], row[2]], point) + row[3])
    }

    fn for_recognition_budget(&self) -> Self {
        // A part moved after budgeting can have a measured source in caller
        // coordinates. Start a new budget with the original STEP source.
        let mut origin = self.clone();
        while let Some(parent) = &origin.source.integral_origin {
            origin = parent.placed(&origin.placement);
        }
        let mut source = origin.source.fresh_copy();
        source.integration_budget = None;
        source.reset_recognition_boundaries();
        origin.source = std::sync::Arc::new(source);
        origin
    }

    pub(super) fn with_faces_in_order(&self, order: &[usize]) -> Option<Self> {
        Some(Self::new(
            self.source.with_faces_in_order(order)?,
            self.placement,
        ))
    }
}

#[cfg(test)]
thread_local! {
    /// Test hook: `Some(true)` makes the face-moment group's integrand non-finite,
    /// `Some(false)` the centroid group's.
    static POISONED_GROUP: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    /// Test hook: panic at the next metered evaluation (a genuine panic inside a budget pass).
    static PANIC_WHILE_METERED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Test hook: (part address, shift, scale factor) moves that part's `moment_frame`
    /// references, so the carry's change of local reference is not round-off.
    static MOVED_FRAME: std::cell::Cell<Option<(usize, V3, f64)>> =
        const { std::cell::Cell::new(None) };
    /// Integrand evaluations of face integrals on this thread: a structural cost for tests.
    static INTEGRAND_EVALUATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static MASTER_INTEGRATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

thread_local! {
    /// The work meter of the face integration running on this thread, while
    /// [`Part::with_integration_budget`] measures one: (work units spent, limit).
    static METER: std::cell::Cell<Option<(u64, u64)>> = const { std::cell::Cell::new(None) };
}

/// Count one work unit, an integrand evaluation (one surface point and partials) inside face
/// integration, against the face being metered on this thread. `None` once the count would
/// pass the limit (the count then stays at `limit + 1`): every integrator returns `None` at
/// once on it, so the face's integration stops there. Outside metering this always succeeds.
#[inline]
pub(super) fn spend_work() -> Option<()> {
    spend_work_units(1)
}

fn spend_work_units(work: u64) -> Option<()> {
    if work == 0 {
        return Some(());
    }
    // Unmetered integration (every call without a budget) pays one relaxed load.
    if METERS.load(std::sync::atomic::Ordering::Relaxed) == 0 {
        return Some(());
    }
    METER.with(|meter| match meter.get() {
        None => Some(()),
        #[cfg(test)]
        Some(_) if PANIC_WHILE_METERED.with(|p| p.replace(false)) => {
            panic!("forced panic while metered")
        }
        Some((spent, limit)) if spent > limit => None,
        Some((spent, limit)) => {
            if work <= limit - spent {
                meter.set(Some((spent + work, limit)));
                Some(())
            } else {
                meter.set(Some((limit + 1, limit)));
                None
            }
        }
    })
}

#[inline]
fn work_meter_active() -> bool {
    METERS.load(std::sync::atomic::Ordering::Relaxed) != 0
        && METER.with(|meter| meter.get().is_some())
}

/// How many threads are metering a face now.
static METERS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Metering on this thread for as long as it lives: on every exit, a panic included, the
/// thread's meter is cleared and it no longer counts in [`METERS`], so a later unbudgeted
/// integration on the same thread (a server's or the Python wheel's, which catch panics and
/// keep the thread) is not metered against a stale limit.
struct MeterGuard;

impl MeterGuard {
    fn new() -> Self {
        METERS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        MeterGuard
    }
}

impl Drop for MeterGuard {
    fn drop(&mut self) {
        METER.with(|meter| meter.set(None));
        METERS.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Whether the face being metered on this thread has passed its limit.
pub(super) fn work_exhausted() -> bool {
    if METERS.load(std::sync::atomic::Ordering::Relaxed) == 0 {
        return false;
    }
    METER.with(|meter| meter.get().is_some_and(|(spent, limit)| spent > limit))
}

/// The integrand evaluations *f* makes on this thread, for tests. Not to be used inside an
/// integration budget: it takes over the thread's meter.
#[doc(hidden)]
pub fn count_integration_work<R>(f: impl FnOnce() -> R) -> (R, u64) {
    let _guard = MeterGuard::new();
    METER.with(|meter| meter.set(Some((0, u64::MAX))));
    let out = f();
    let (spent, _) = METER.with(|meter| meter.take()).unwrap_or((0, u64::MAX));
    (out, spent)
}

/// A per-face integration budget applied to a part ([`Part::with_integration_budget`]): the
/// limit, the work each face's integration took (`limit + 1` for a face abandoned on passing
/// it) and the faces refused.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct IntegrationBudget {
    /// The most work units one face's integration may take.
    pub limit: u64,
    /// Work units each face's integration took, by face; `limit + 1` where it was abandoned.
    pub work: Vec<u64>,
    /// Faces whose integration would exceed the limit, ascending.
    pub refused: Vec<usize>,
}

/// Knot spans in u from which a B-spline face's inner integral may run along v instead (#302).
const LARGE_NET_SPANS: usize = 32;

/// Sub-panels each v knot span is cut into by the cheaper form's second trial.
const REFINED_PANELS: usize = 4;

/// How small a node's motion across its inner integral's parameter, against its motion along
/// the other, is not counted (round-off in an edge along a parameter line of the surface).
const NEGLIGIBLE_MOTION: f64 = 1e-12;

/// How far, as a share of the parameter's span, a seam edge's foot points may lie from the line
/// where a closed B-spline surface meets itself and the edge still be read as lying on it.
const SEAM_ROUND_OFF: f64 = 1e-9;

/// [`integrate`], also reporting whether every panel's rule agrees with the same rule on its
/// two halves to 1e-9 of the terms' magnitudes in each component (and 1e-12 of the largest component's): a density with a narrow
/// dip (a strip whose normal nearly reverses) fails it, and its caller then uses the other
/// form. The sum is the whole-panel rule's, as [`integrate`]'s.
fn integrate_checked<const N: usize>(
    cuts: &[f64],
    f: impl Fn(f64) -> Option<[f64; N]>,
) -> Option<([f64; N], bool)> {
    let mut total = [0.0; N];
    let mut resolved = true;
    let rule = |a: f64, b: f64, y: &mut [f64; N], size: &mut [f64; N]| {
        let (half, centre) = (0.5 * (b - a), 0.5 * (b + a));
        for &(x, weight) in gauss_nodes() {
            let v = f(centre + half * x)?;
            for k in 0..N {
                y[k] += weight * half * v[k];
                size[k] += (weight * half * v[k]).abs();
            }
        }
        Some(())
    };
    for w in cuts.windows(2) {
        let (mut whole, mut halves, mut size) = ([0.0; N], [0.0; N], [0.0; N]);
        rule(w[0], w[1], &mut whole, &mut [0.0; N])?;
        let mid = 0.5 * (w[0] + w[1]);
        rule(w[0], mid, &mut halves, &mut size)?;
        rule(mid, w[1], &mut halves, &mut size)?;
        // A component whose terms are all round-off beside the others' (a coordinate near
        // zero) cannot be judged against its own size.
        let largest = size.iter().fold(0.0f64, |m, &x| m.max(x));
        for k in 0..N {
            total[k] += whole[k];
            resolved &= (whole[k] - halves[k]).abs() <= 1e-9 * size[k] + 1e-12 * largest;
        }
    }
    Some((total, resolved && total.iter().all(|x| x.is_finite())))
}

/// Most panels or periods an integral is cut into. An angular range is a few turns and a conic's
/// a few radians; the longest is a straight run in a surface's parameters, one panel per unit
/// (a cylinder's v is a length), so a million is a kilometre at a millimetre. Only nonsense
/// geometry (a coordinate of 1e288 from a corrupt file) reaches it, and the integral is then
/// left undetermined rather than allocated or silently coarsened (#52).
const MAX_PANELS: usize = 1 << 20;

/// The cuts from a to b: `panels` equal pieces, each further split at any of `breaks` (where
/// the integrand's polynomial pieces meet) strictly inside it; `None` past [`MAX_PANELS`].
fn cuts(a: f64, b: f64, panels: usize, breaks: &[f64]) -> Option<Vec<f64>> {
    if panels > MAX_PANELS || !(a.is_finite() && b.is_finite()) {
        return None;
    }
    let panels = panels.max(1);
    let mut out: Vec<f64> = (0..=panels)
        .map(|k| a + (b - a) * k as f64 / panels as f64)
        .chain(breaks.iter().copied().filter(|&x| (x - a) * (x - b) < 0.0))
        .collect();
    out.sort_by(|x, y| {
        if b < a {
            y.total_cmp(x)
        } else {
            x.total_cmp(y)
        }
    });
    out.dedup();
    Some(out)
}

/// Knot boundaries on the branch traversed by this edge or surface integral.
fn knots_on_interval(knots: Vec<f64>, period: Option<f64>, a: f64, b: f64) -> Option<Vec<f64>> {
    let Some(span) = period else {
        return Some(knots);
    };
    let Some(&lo) = knots.first() else {
        return Some(knots);
    };
    let turns = |t: f64| ((t - lo) / span).floor();
    let first = turns(a.min(b));
    let last = turns(a.max(b));
    if !(span > 0.
        && first.is_finite()
        && last.is_finite()
        && first >= i64::MIN as f64
        && last < i64::MAX as f64)
    {
        return None;
    }
    let (first, last) = (first as i64, last as i64);
    if first == 0 && last == 0 {
        return Some(knots);
    }
    let count = usize::try_from(last.checked_sub(first)?)
        .ok()?
        .checked_add(1)?;
    if count.checked_mul(knots.len())? > MAX_PANELS {
        return None;
    }
    Some(
        (first..=last)
            .flat_map(|turn| knots.iter().map(move |k| k + turn as f64 * span))
            .collect(),
    )
}

fn clustered_linear(degree: usize, knots: &[f64]) -> bool {
    degree == 1
        && knots.windows(2).any(|pair| {
            pair[1] > pair[0] && pair[1] - pair[0] < f64::EPSILON.sqrt() * pair[0].abs()
        })
}

/// Clustered knots can leave very few representable abscissae on a whole span.
/// For degree one the homogeneous basis on each span is exactly (1−t,t) in its
/// local fraction t. Giving each distinct interval unit width preserves that
/// basis and the normal times the integration element, even for rational nets.
/// Keep multiplicities, and use the new coordinates only between exact knots.
fn uniform_linear_spans(surface: &Surface, along_v: bool) -> Option<crate::nurbs::NurbsSurface> {
    let Surface::Freeform { surface, .. } = surface else {
        return None;
    };
    let (degree, knots) = if along_v {
        (surface.degree_v, &surface.knots_v)
    } else {
        (surface.degree_u, &surface.knots_u)
    };
    if !clustered_linear(degree, knots) {
        return None;
    }
    let (mut ku, mut kv) = (surface.knots_u.clone(), surface.knots_v.clone());
    let uniform = if along_v { &mut kv } else { &mut ku };
    uniform[0] = 0.;
    for (index, pair) in knots.windows(2).enumerate() {
        uniform[index + 1] = uniform[index] + f64::from(pair[1] > pair[0]);
    }
    crate::nurbs::NurbsSurface::new(
        surface.degree_u,
        surface.degree_v,
        surface.control_points.clone(),
        surface.weights.clone(),
        ku,
        kv,
    )
}

/// `cuts` with each panel divided into `parts` equal ones.
fn split_panels(cuts: &[f64], parts: usize) -> Vec<f64> {
    let mut out = vec![cuts[0]];
    for w in cuts.windows(2) {
        // Each panel ends exactly where it did.
        out.extend((1..parts).map(|k| w[0] + (w[1] - w[0]) * k as f64 / parts as f64));
        out.push(w[1]);
    }
    out
}

/// How an integral along one surface parameter is cut: in one piece where the integrands are
/// polynomial in it (planes, and the straight direction of cylinders and cones), at the knots
/// of a B-spline surface (repeated each `span` round, where the surface closes in that
/// parameter), else every radian.
fn surface_cuts(surface: &Surface, span: f64, along_v: bool, a: f64, b: f64) -> Option<Vec<f64>> {
    match surface {
        Surface::Plane { .. } => Some(vec![a, b]),
        Surface::Cylinder { .. } | Surface::Cone { .. } if along_v => Some(vec![a, b]),
        _ if let Some(surface) = surface.chart() => {
            let knots = if along_v {
                breaks(surface.knots_v, surface.degree_v)
            } else {
                breaks(surface.knots_u, surface.degree_u)
            };
            let knots = knots_on_interval(knots, span.is_finite().then_some(span), a, b)?;
            cuts(a, b, 1, &knots)
        }
        _ => cuts(a, b, (b - a).abs().ceil() as usize, &[]),
    }
}

/// How an integral along an edge is cut: lines in one piece, conics every half radian, B-spline
/// curves at their knots (and in a few pieces besides, for the surface's own variation) — and
/// wherever the edge passes through a sphere's pole, where u jumps and the integrand with it.
fn curve_cuts(surface: &Surface, curve: &Curve, t0: f64, t1: f64) -> Option<Vec<f64>> {
    let mut breaks = match surface {
        // A pole is where the curve is extreme along the axis; a pass near it (within the
        // band boundary samples route along the pole) is cut there too, which is harmless.
        Surface::Sphere { frame, radius } => extreme_parameters(curve, (t0, t1), &[frame.z])
            .into_iter()
            .filter(|&t| {
                let height = geom::dot(geom::sub(curve.value(t), frame.origin), frame.z);
                height.abs() > radius * 0.02f64.cos()
            })
            .collect(),
        _ => Vec::new(),
    };
    match curve {
        Curve::Line { .. } => cuts(t0, t1, 1, &breaks),
        Curve::Circle { .. } | Curve::Ellipse { .. } => {
            cuts(t0, t1, ((t1 - t0).abs() / 0.5).ceil() as usize, &breaks)
        }
        Curve::Nurbs(n) => {
            // Includes the reader's exact quadratic parabola and hyperbola spans.
            // A closed curve's edge may run past its domain's end.
            breaks.extend(knots_on_interval(n.breaks(), curve.period(), t0, t1)?);
            cuts(t0, t1, 4, &breaks)
        }
    }
}

/// A B-spline surface's side of constant u, and of constant v, that collapses to a single
/// point (as at the tip of a surface closing like a cone), if any.
pub(crate) fn collapsed_sides(surface: &Surface) -> (Option<f64>, Option<f64>) {
    let (u, v) = collapsed_ends(surface);
    (u[0].or(u[1]), v[0].or(v[1]))
}

/// Every side of constant u, and of constant v, of a B-spline surface that collapses to a single
/// point, at the low and the high end of each range: a meridian running from pole to pole
/// collapses at both ends.
pub(crate) fn collapsed_ends(surface: &Surface) -> ([Option<f64>; 2], [Option<f64>; 2]) {
    let Some(surface) = surface.chart() else {
        return ([None; 2], [None; 2]);
    };
    let (u0, u1, v0, v1) = surface.domain();
    let (lo, hi) = surface.control_bounds();
    let tiny = 1e-9 * geom::dist(lo, hi).max(1e-300);
    let point = |f: &dyn Fn(f64) -> V3| {
        let first = f(0.0);
        (1..=8).all(|k| geom::dist(f(k as f64 / 8.0), first) <= tiny)
    };
    let side_u = |u: f64| point(&|s| surface.value(u, v0 + (v1 - v0) * s));
    let side_v = |v: f64| point(&|s| surface.value(u0 + (u1 - u0) * s, v));
    (
        [u0, u1].map(|u| side_u(u).then_some(u)),
        [v0, v1].map(|v| side_v(v).then_some(v)),
    )
}

/// Every line of constant u or of constant v along which a B-spline surface collapses to a
/// single point: its sides ([`collapsed_ends`]), and its interior knot lines (a revolved profile
/// touching its axis at a knot), each as whether the parameter left undetermined along it is u
/// (a line of constant v), and its other parameter.
pub(crate) fn collapsed_lines(surface: &Surface) -> Vec<(bool, f64)> {
    let Some(s) = surface.chart() else {
        return Vec::new();
    };
    let (u0, u1, v0, v1) = s.domain();
    let (lo, hi) = s.control_bounds();
    let tiny = 1e-9 * geom::dist(lo, hi).max(1e-300);
    let point = |f: &dyn Fn(f64) -> V3| {
        let first = f(0.0);
        (1..=8).all(|k| geom::dist(f(k as f64 / 8.0), first) <= tiny)
    };
    let mut lines = Vec::new();
    for v in breaks(s.knots_v, s.degree_v) {
        if point(&|t| s.value(u0 + (u1 - u0) * t, v)) {
            lines.push((true, v));
        }
    }
    for u in breaks(s.knots_u, s.degree_u) {
        if point(&|t| s.value(u, v0 + (v1 - v0) * t)) {
            lines.push((false, u));
        }
    }
    lines
}

/// [`collapsed_lines`], and every line of constant v inside a knot span where a revolved
/// profile crosses its axis: a whole circle revolved about a chord has two such poles.
/// Row 0 and the row half a turn from it mirror each other in the axis, so half their
/// difference is the profile's signed distance from it.
fn pole_lines(surface: &Surface) -> Vec<(bool, f64)> {
    let mut lines = collapsed_lines(surface);
    let Surface::Freeform {
        kind: "REVOLUTION",
        surface: s,
    } = surface
    else {
        return lines;
    };
    let rows = &s.control_points;
    if !closed_spans(surface).0.is_finite() || rows.len() < 3 || rows.len().is_multiple_of(2) {
        return lines;
    }
    // The control polygon bounds the profile: with every point on one side, no crossing.
    let across: Vec<V3> = rows[0]
        .iter()
        .zip(&rows[rows.len() / 2])
        .map(|(&p, &q)| geom::sub(p, q))
        .collect();
    let Some(&widest) = across
        .iter()
        .max_by(|a, b| geom::norm(**a).total_cmp(&geom::norm(**b)))
    else {
        return lines;
    };
    let Some(e) = geom::unit(widest) else {
        return lines;
    };
    if across.iter().all(|&d| geom::dot(d, e) >= 0.) {
        return lines;
    }
    let (u0, u1, v0, v1) = s.domain();
    let (lo, hi) = s.control_bounds();
    let tiny = 1e-9 * geom::dist(lo, hi).max(1e-300);
    let radius = |v: f64| geom::dot(geom::sub(s.value(u0, v), s.value(0.5 * (u0 + u1), v)), e);
    const SAMPLES: usize = 16;
    for span in breaks(&s.knots_v, s.degree_v).windows(2) {
        let at = |k: usize| span[0] + (span[1] - span[0]) * k as f64 / SAMPLES as f64;
        for k in 0..SAMPLES {
            let (mut a, mut b) = (at(k), at(k + 1));
            let (ra, rb) = (radius(a), radius(b));
            if ra * rb > 0. || (ra == 0. && k == 0) || (rb == 0. && k + 1 == SAMPLES) {
                continue;
            }
            for _ in 0..60 {
                let mid = 0.5 * (a + b);
                if (radius(mid) < 0.) == (ra < 0.) {
                    a = mid;
                } else {
                    b = mid;
                }
            }
            let v = 0.5 * (a + b);
            let pole = s.value(u0, v);
            let known = lines
                .iter()
                .any(|&(along_u, c)| along_u && (c - v).abs() <= 1e-9 * (v1 - v0));
            if !known
                && (1..=8)
                    .all(|k| geom::dist(s.value(u0 + (u1 - u0) * k as f64 / 8., v), pole) <= tiny)
            {
                lines.push((true, v));
            }
        }
    }
    lines
}

/// The parameter spans across which a B-spline surface closes on itself (its sides of
/// constant u, or of constant v, coincide), infinite where it does not.
pub(crate) fn closed_spans(surface: &Surface) -> (f64, f64) {
    let Some(surface) = surface.chart() else {
        return (f64::INFINITY, f64::INFINITY);
    };
    let (u0, u1, v0, v1) = surface.domain();
    let (lo, hi) = surface.control_bounds();
    let tiny = 1e-9 * geom::dist(lo, hi).max(1e-300);
    let same = |f: &dyn Fn(f64) -> (V3, V3)| {
        (0..=8).all(|k| {
            let (a, b) = f(k as f64 / 8.0);
            geom::dist(a, b) <= tiny
        })
    };
    let u_closed = same(&|s| {
        let v = v0 + (v1 - v0) * s;
        (surface.value(u0, v), surface.value(u1, v))
    });
    let v_closed = same(&|s| {
        let u = u0 + (u1 - u0) * s;
        (surface.value(u, v0), surface.value(u, v1))
    });
    (
        if u_closed { u1 - u0 } else { f64::INFINITY },
        if v_closed { v1 - v0 } else { f64::INFINITY },
    )
}

/// Parameters a whole number of `spans` round a closed B-spline surface, brought back into its
/// domain (the lower side of each closed direction, where the domain starts).
fn wrap_closed(surface: &Surface, spans: (f64, f64), (u, v): (f64, f64)) -> (f64, f64) {
    let Some(s) = surface.chart() else {
        return (u, v);
    };
    let (u0, u1, v0, v1) = s.domain();
    let wrap = |x: f64, lo: f64, hi: f64, span: f64| {
        if span.is_finite() && (x < lo || x > hi) {
            lo + (x - lo).rem_euclid(span)
        } else {
            x
        }
    };
    (wrap(u, u0, u1, spans.0), wrap(v, v0, v1, spans.1))
}

/// Whether the loop goes out from one pole of the surface to another and back, on one side of
/// the pair: it bounds a strip between them, not a turn about either. A pole's samples carry no
/// parameter along its line, so adding up their steps can count a turn from round-off.
/// `lines` are the surface's [`pole_lines`].
fn pole_to_pole(
    surface: &Surface,
    spans: (f64, f64),
    lines: &[(bool, f64)],
    lp: &UvLoop,
    along_u: bool,
) -> bool {
    let Some(s) = surface.chart() else {
        return false;
    };
    let (u0, u1, v0, v1) = s.domain();
    // The parameter across the lines, its two ends one line where the surface closes.
    let (first, last, span) = if along_u {
        (v0, v1, spans.1)
    } else {
        (u0, u1, spans.0)
    };
    let one_end = |y: f64| {
        if span.is_finite() && (y - last).abs() <= 1e-9 {
            first
        } else {
            y
        }
    };
    let mut poles: Vec<f64> = lines
        .iter()
        .filter(|line| line.0 == along_u)
        .map(|line| one_end(line.1))
        .collect();
    poles.dedup();
    if poles.len() < 2 {
        return false;
    }
    let ys: Vec<f64> = lp
        .points
        .iter()
        .map(|p| one_end(if along_u { p.1 } else { p.0 }))
        .collect();
    // Round the loop: the pole it is at, or none.
    let mut runs: Vec<Option<f64>> = ys
        .iter()
        .map(|y| poles.iter().copied().find(|c| (y - c).abs() <= 1e-9))
        .collect();
    runs.dedup();
    if runs.len() > 1 && runs.first() == runs.last() {
        runs.pop();
    }
    let visits: Vec<f64> = runs.iter().copied().flatten().collect();
    let &[a, b] = visits.as_slice() else {
        return false;
    };
    let mut between = ys
        .iter()
        .filter(|&&y| (y - a).abs() > 1e-9 && (y - b).abs() > 1e-9)
        .map(|&y| (y > a) != (y > b));
    a != b
        && runs.len() == 4
        && between
            .next()
            .is_some_and(|side| between.all(|other| other == side))
}

/// Whether a loop on a surface closed in u (across `span`) winds round it: its parameters, each
/// step brought to the nearest whole span, add up to more than half of one; or a step is so long
/// (over a quarter span) that the way round it is not certain.
fn winds_round(lp: &UvLoop, span: f64) -> bool {
    if !span.is_finite() {
        return false;
    }
    let mut net = 0.0;
    for w in lp.points.windows(2) {
        let d = w[1].0 - w[0].0;
        let d = d - span * (d / span).round();
        if d.abs() > 0.25 * span {
            return true;
        }
        net += d;
    }
    net.abs() > 0.5 * span
}

/// A boundary node met on the walk: its curve parameter, its surface parameters and their
/// velocity.
type Met = (f64, (f64, f64), (f64, f64));

/// The length of a parallel (a line of constant v, or u) beside a pole that places a point along
/// it to no better than a twentieth of a radian, for points placed to `precision`.
fn pole_blur(precision: f64) -> f64 {
    2.0 * std::f64::consts::PI * 20.0 * precision
}

/// The parameter of a curve between `a` and `b` where, leaving `a`, it first lies a sixteenth of
/// its greatest distance from `point(a)` away from it: read so by geometry, not by parameter, as
/// a profile may spend a whole knot span within a millionth of a radian of a pole (#660: an
/// edge a sixteenth along by parameter read 3e-6 mm from the pole, too close to place it).
fn clear_of_end(point: &impl Fn(f64) -> V3, a: f64, b: f64) -> f64 {
    const SAMPLES: usize = 64;
    let end = point(a);
    let at = |k: usize| a + (b - a) * k as f64 / SAMPLES as f64;
    let away = |t: f64| geom::dist(point(t), end);
    let far = (1..=SAMPLES).map(|k| away(at(k))).fold(0.0, f64::max);
    let target = far / 16.0;
    let Some(k) = (1..=SAMPLES).find(|&k| away(at(k)) >= target) else {
        return a + (b - a) / 16.0;
    };
    let (mut lo, mut hi) = (at(k - 1), at(k));
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        if away(mid) >= target {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    hi
}

/// A loop's step along a line of its B-spline surface that collapses to a point (a pole), from
/// one edge's end to the next edge's start ([`Part::pole_steps`]).
#[derive(Clone, Copy, Debug)]
struct PoleStep {
    /// Whether the parameter left undetermined along the line is u (a line of constant v).
    along_u: bool,
    /// The way the loop runs along the line (+1 toward higher values): with the face on its left
    /// seen from its outward normal.
    sense: f64,
    /// That parameter on the edge before the step, a sixteenth of it from its end, and on the edge
    /// after it, a sixteenth from its start (well clear of the line, where it is determined).
    before: f64,
    after: f64,
    /// The span across which the surface closes in that parameter.
    span: f64,
    /// Whether the step is taken the face's way (`sense` holds). On a loop coming to the same
    /// line twice (a bow) only the cut identified by [`Self::bow_cut`] is sided. The other
    /// steps take the next edge up on its own parameter,
    /// on the turn nearest the walk, so that its first node's inversion is seeded there and a
    /// point beside the pole is held there (#659: seeded on the previous edge's parameter, a
    /// bow's first node beside the pole was inverted to a wrong point, 6e-6 of its volume).
    sided: bool,
}

impl PoleStep {
    /// A corroborated bow can visit its meridians in circular order, alternating
    /// between two poles. If the short steps make one turn, the walk implicitly
    /// drops that turn at the first edge. Dropping it at the other pole measures
    /// the complement (#830). Close the lift across a gap between sectors instead:
    /// there the short step runs against the face's sense. Choose the widest such
    /// gap to keep the lifted range small. The walk still checks closure and sense.
    fn bow_cut(steps: &[Option<(usize, Self)>]) -> Option<usize> {
        let (a, first) = steps.first().copied().flatten()?;
        let (b, _) = steps.get(1).copied().flatten()?;
        if a == b || !steps.len().is_multiple_of(2) {
            return None;
        }
        let short = |x: f64| {
            let turns = x / first.span;
            turns - turns.round()
        };
        let mut travel = 0.0_f64;
        let mut widest = 0.0;
        let mut cut = None;
        for (k, &entry) in steps.iter().enumerate() {
            let (line, step) = entry?;
            let (_, next) = steps[(k + 1) % steps.len()]?;
            // The readings near the two ends must identify the same meridian.
            if line != [a, b][k % 2]
                || step.along_u != first.along_u
                || step.sense == next.sense
                || short(next.before - step.after).abs() > 1e-7
            {
                return None;
            }
            let gap = short(step.after - step.before);
            if gap.abs() <= 1e-7 || gap.abs() >= 0.5 - 1e-7 || gap * travel < 0. {
                return None;
            }
            travel += gap;
            if -step.sense * gap > widest {
                widest = gap.abs();
                cut = Some(k);
            }
        }
        if (travel.abs() - 1.).abs() > 1e-7 {
            return None;
        }
        cut
    }

    /// The parameter after the step, lifted from `from` (the loop's lift of `before`): the step
    /// runs the loop's way along the line, a whole turn where it ends where it began (a seam).
    fn lift(&self, from: f64) -> f64 {
        let r = (self.sense * (self.after - from)).rem_euclid(self.span);
        let r = if r <= 1e-7 * self.span { self.span } else { r };
        from + self.sense * r
    }
}

/// Where the walk round an edge stands: the parameters the next node unwraps against, how far
/// it has got through the edge's anchors and past any singular point, and the first and latest
/// nodes it has met.
#[derive(Clone, Copy)]
struct Walk {
    last: (f64, f64),
    next_anchor: usize,
    regular_seen: bool,
    in_band: bool,
    crossed: bool,
    first: Option<Met>,
    latest: Option<Met>,
    /// ∫ (u − u_ref) dv so far: the parameter-space area the walk sweeps (Green's theorem).
    swept: f64,
}

/// The 21-point Gauss–Kronrod rule on [-1, 1] (QUADPACK's `qk21`) in ascending order: each
/// node with its Kronrod weight and its weight in the embedded 10-point Gauss rule (zero at the
/// Kronrod-only nodes).
fn kronrod_nodes() -> &'static [(f64, f64, f64)] {
    static NODES: OnceLock<Vec<(f64, f64, f64)>> = OnceLock::new();
    NODES.get_or_init(|| {
        const X: [f64; 11] = [
            0.9956571630258081,
            0.9739065285171717,
            0.9301574913557082,
            0.8650633666889845,
            0.7808177265864169,
            0.6794095682990244,
            0.5627571346686047,
            0.4333953941292472,
            0.2943928627014602,
            0.14887433898163122,
            0.0,
        ];
        const K: [f64; 11] = [
            0.011694638867371874,
            0.032558162307964725,
            0.054755896574351995,
            0.07503967481091996,
            0.0931254545836976,
            0.10938715880229764,
            0.12349197626206584,
            0.13470921731147334,
            0.14277593857706009,
            0.14773910490133849,
            0.1494455540029169,
        ];
        const G: [f64; 5] = [
            0.06667134430868814,
            0.1494513491505806,
            0.21908636251598204,
            0.26926671930999635,
            0.29552422471475287,
        ];
        let gauss = |i: usize| if i % 2 == 1 { G[i / 2] } else { 0.0 };
        let lower = (0..11).map(|i| (-X[i], K[i], gauss(i)));
        let upper = (0..10).rev().map(|i| (X[i], K[i], gauss(i)));
        lower.chain(upper).collect()
    })
}

/// One Gauss–Kronrod rule over a panel: the Kronrod sum, its error estimate (the difference
/// from the embedded Gauss rule, on the area scale), the first component's terms' magnitudes
/// and the state after its last node. The first component is an area density. Errors in the remaining components are scaled by
/// their terms' magnitudes to the area scale: a constant area density can hide variation in
/// first and second moments. Using terms' magnitudes also handles cancelling fluxes.
type Panel<S, const N: usize> = ([f64; N], f64, f64, S);

/// Which components drive refinement. Moments retain their own density and scaling;
/// the five mass components use exactly the rule of a standalone `face_mass` call.
#[derive(Clone, Copy)]
enum Components {
    Prefix(usize),
    Mass([usize; 5]),
}

#[derive(Clone, Copy)]
struct IntegralRule {
    components: Components,
    observe_mass: Option<[usize; 5]>,
}

type Estimate = (f64, f64); // error estimate, magnitude of the density's terms

fn estimate<const N: usize>(
    sum: &[f64; N],
    gauss: &[f64; N],
    size: &[f64; N],
    components: Components,
) -> Estimate {
    fn over<const N: usize>(
        sum: &[f64; N],
        gauss: &[f64; N],
        size: &[f64; N],
        first: usize,
        indices: impl Iterator<Item = usize>,
    ) -> Estimate {
        let error = indices
            .map(|k| {
                let scale = size[first].max(size[k]);
                if scale > 0.0 {
                    (sum[k] - gauss[k]).abs() * (size[first] / scale)
                } else {
                    0.0
                }
            })
            .fold(0.0, f64::max);
        (error, size[first])
    }
    match components {
        Components::Prefix(n) => over(sum, gauss, size, 0, 0..n),
        Components::Mass(indices) => over(sum, gauss, size, indices[0], indices.into_iter()),
    }
}

fn kronrod<S, const N: usize>(
    state: S,
    a: f64,
    b: f64,
    mut term: impl FnMut(&mut S, f64) -> Option<[f64; N]>,
) -> Option<Panel<S, N>> {
    kronrod_rule(
        state,
        a,
        b,
        |state, at, _, _| term(state, at),
        IntegralRule {
            components: Components::Prefix(N),
            observe_mass: None,
        },
    )
    .map(|p| p.0)
}

/// The rule over (a, b) of `term`, visited in ascending order of the panel's parameter from
/// `state`.
fn kronrod_rule<S, const N: usize>(
    mut state: S,
    a: f64,
    b: f64,
    mut term: impl FnMut(&mut S, f64, f64, f64) -> Option<[f64; N]>,
    rule: IntegralRule,
) -> Option<(Panel<S, N>, Estimate)> {
    let (half, centre) = (0.5 * (b - a), 0.5 * (b + a));
    let (mut sum, mut gauss, mut size) = ([0.0; N], [0.0; N], [0.0; N]);
    for &(x, wk, wg) in kronrod_nodes() {
        let y = term(&mut state, centre + half * x, x, wk * half)?;
        if y.iter().any(|x| !x.is_finite()) {
            return None;
        }
        for k in 0..N {
            sum[k] += wk * half * y[k];
            gauss[k] += wg * half * y[k];
            size[k] += (wk * half * y[k]).abs();
        }
    }
    let (error, magnitude) = estimate(&sum, &gauss, &size, rule.components);
    let mass = rule.observe_mass.map_or((0.0, 0.0), |indices| {
        let (error, size) = estimate(&sum, &gauss, &size, Components::Mass(indices));
        (if error <= 1e-9 * size { 0.0 } else { error }, size)
    });
    Some(((sum, error, magnitude, state), mass))
}

/// ∫ over the interval running through `cuts`: the sum, the largest error estimate of a panel
/// not resolved relative to its own terms, the sum of the terms' magnitudes, and the state at
/// the end. Without a `floor`, one rule per panel. With one, adaptively: a panel is halved,
/// each half in turn, until its error estimate is below its terms' scale or the floor (the
/// scale below which the integral is not resolved). The integrand is visited in walking order,
/// carrying a state (`eval` runs one rule over (a, b) from a state, and may name a kink inside,
/// where the panel is then split instead of halved; a kink its rule cannot have seen, short of
/// its outermost nodes, splits it even where its error estimate is resolved), so a refined half
/// restarts from where the walk stood. Kink splits are budgeted per interval, not per panel: both
/// halves of a split inherit the panel's count, so a per-panel budget bounds only each path, and
/// a kink that reappears just past every split (an inversion jumping between branches along a
/// stretch of boundary) would grow the tree as 2^`MAX_KINKS`.
/// The last argument to `eval` requests a kink location only when it can be used.
/// Quadrature nodes and the walking state are evaluated in their original order.
/// With `stop_on_excess`, a result whose excess exceeds the fixed floor may be only
/// a prefix: callers must propagate that rejection before using its integral or state.
/// Exhaustive mode is retained for tests of the quadrature and its work bound.
fn adaptive<S: Copy, const N: usize>(
    cuts: &[f64],
    start: S,
    floor: Option<f64>,
    stop_on_excess: bool,
    eval: &mut impl FnMut(S, f64, f64, bool) -> Option<(Panel<S, N>, Option<(f64, bool)>)>,
) -> Option<Panel<S, N>> {
    let mut state = start;
    let (mut total, mut excess, mut magnitude) = ([0.0; N], 0.0f64, 0.0);
    let resolved = |error: f64, size: f64, floor: f64| error <= (1e-9 * size).max(floor);
    for w in cuts.windows(2) {
        // Pending panels, the next on top, with how often they have been halved; and the
        // interval's kink splits left (finite in number, so splitting there spends no halving).
        let mut stack = vec![(w[0], w[1], 0)];
        let mut kinks = MAX_KINKS;
        while let Some((a, b, depth)) = stack.pop() {
            let locate_kinks = floor.is_some() && depth < MAX_DEPTH && kinks > 0;
            let ((sum, error, size, end), kink) = eval(state, a, b, locate_kinks)?;
            let inside = |t: f64| (t - a) * (t - b) < 0.0 && t != a && t != b;
            let kink = kink.filter(|&(t, _)| inside(t) && kinks > 0);
            let unseen = kink.is_some_and(|(_, unseen)| unseen);
            let settled = match floor {
                None => true,
                Some(floor) => depth >= MAX_DEPTH || (resolved(error, size, floor) && !unseen),
            };
            if settled {
                for k in 0..N {
                    total[k] += sum[k];
                }
                magnitude += size;
                if !resolved(error, size, 0.0) {
                    excess = excess.max(error);
                }
                state = end;
                if stop_on_excess && floor.is_some_and(|floor| excess > floor) {
                    return Some((total, excess, magnitude, state));
                }
            } else {
                let (m, depth) = match kink {
                    Some((t, _)) => {
                        kinks -= 1;
                        (t, depth)
                    }
                    None => (0.5 * (a + b), depth + 1),
                };
                stack.push((m, b, depth));
                stack.push((a, m, depth));
            }
        }
    }
    Some((total, excess, magnitude, state))
}

/// How many times a boundary panel may be halved (to a 4096th), and an interval split at kinks.
const MAX_DEPTH: usize = 12;
const MAX_KINKS: usize = 64;

/// The foot point of `p` on the surface, inverted from `seed` (within the domain): where a
/// B-spline surface's inversion is held on the domain's boundary in one parameter, the nearest
/// point along that side. The inversion clamps its two-parameter steps, so the free parameter
/// it settles at is not the side's nearest point, and the boundary integrals need the point
/// whose motion [`uv_velocity`] gives. A side where the surface closes (`spans`) is its seam,
/// not a boundary: an inversion stopped there from one side is tried again from the other.
pub(super) fn foot(
    surface: &Surface,
    spans: (f64, f64),
    p: V3,
    hint: Option<(f64, f64)>,
    tangent: Option<(V3, &Kinks)>,
) -> Option<(f64, f64)> {
    foot_by(
        surface,
        spans,
        p,
        hint,
        tangent,
        &|p, hint| surface.parameters(p, hint),
        &|u, v| point_and_partials(surface, u, v),
    )
}

/// The foot `q` of the edge's point `p`, or where it lies farther than `tolerance` from it and a
/// search finds a point of the surface within that, that point: a hinted search, and the face's
/// walk, can settle on the other leg of a sheet bent back on itself. Of several such points it is
/// the first found, which need not be the nearest.
pub(crate) fn on_edge(
    surface: &Surface,
    spans: (f64, f64),
    p: V3,
    q: (f64, f64),
    tolerance: f64,
) -> (f64, f64) {
    let Some(chart) = surface.chart() else {
        return q;
    };
    let near = |q: &(f64, f64)| {
        let (u, v) = wrap_closed(surface, spans, *q);
        geom::dist(surface.value(u, v), p) <= tolerance
    };
    // (A search that stalls at a fold is not kept, and must not refuse what is.)
    let search = |hint| {
        track_feet(|| foot(surface, spans, p, hint, None))
            .0
            .filter(near)
    };
    let sought = || {
        search(None).or_else(|| {
            chart
                .starts(p, tolerance)
                .into_iter()
                .find_map(|q| search(Some(q)))
        })
    };
    if near(&q) { q } else { sought().unwrap_or(q) }
}

#[cfg(test)]
thread_local! {
    /// How often a nearest foot was sought.
    static NEAREST_FEET: Cell<usize> = const { Cell::new(0) };
}

/// The nearest foot of the edge's point `p`: the foot `q`, or a nearer one from any part of the
/// surface that could hold it. Within `tolerance` one is as good as another.
fn nearest_foot(
    surface: &Surface,
    spans: (f64, f64),
    p: V3,
    q: (f64, f64),
    tolerance: f64,
) -> (f64, f64) {
    #[cfg(test)]
    NEAREST_FEET.with(|sought| sought.set(sought.get() + 1));
    let off = |q| {
        let (u, v) = wrap_closed(surface, spans, q);
        geom::dist(surface.value(u, v), p)
    };
    let mut best = (off(q), q);
    let starts = surface.chart().map(|chart| chart.starts(p, best.0));
    let starts = starts.into_iter().flatten().map(Some);
    for hint in std::iter::once(None).chain(starts) {
        if best.0 <= tolerance {
            break;
        }
        if let Some(q) = track_feet(|| foot(surface, spans, p, hint, None)).0
            && off(q) < best.0
        {
            best = (off(q), q);
        }
    }
    best.1
}

thread_local! {
    /// Whether the current face encountered an unresolved projection at a fold.
    static STALLED_FOOT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Isolate a nested publication or a declared-boundary trial from its caller.
fn track_feet<T>(run: impl FnOnce() -> T) -> (T, bool) {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            STALLED_FOOT.set(self.0);
        }
    }
    let _restore = Restore(STALLED_FOOT.replace(false));
    (run(), STALLED_FOOT.get())
}

/// Refuse the whole face on a stall, except for a rejected declared boundary
/// or a side probe proved harmless in [`Part::boundary_integral`].
fn watch_feet(integrate: impl FnOnce() -> FaceMass) -> FaceMass {
    let (mut mass, stalled) = track_feet(integrate);
    if stalled {
        mass.terms = None;
    }
    mass
}

/// Refuse an integration whose projections stall at a fold, wherever it runs:
/// a moment integral after the mass is cached publishes numbers too. The stall
/// stays recorded for an enclosing [`watch_feet`], which then refuses its face.
fn refuse_on_stall<T>(integrate: impl FnOnce() -> Option<T>) -> Option<T> {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            STALLED_FOOT.set(self.0 || STALLED_FOOT.get());
        }
    }
    let _restore = Restore(STALLED_FOOT.replace(false));
    let result = integrate();
    if STALLED_FOOT.get() { None } else { result }
}

/// How much of a face's area its area vector may miss that of its edges by. Edges lie off their
/// surfaces: on right spline faces of real parts it misses by up to 0.027 of the area (cgb202
/// f1429; 0.1 on the fixture `late_turn.step`), and by more only on a sliver, below the floor in
/// [`Part::belies_its_edges`]. On a face lost by walking one leg of a bent sheet twice it
/// misses by hundreds of times the area.
const BELIED: f64 = 0.2;

/// The area vector of a face's edges, the longest step between one and the next, and an estimate
/// (not a bound) of what the rounding of their coordinates leaves in the vector.
struct WireArea {
    vector: V3,
    open: f64,
    rounding: f64,
}

thread_local! {
    /// What the walk of the face whose mass is being published shows; `None` outside one.
    static WITNESS: RefCell<Option<Witness>> = const { RefCell::new(None) };
}

#[derive(Default)]
struct Witness {
    /// Whether to look, for a spline face.
    on: bool,
    /// The mass is known from the walk seen: what follows is refined for other components.
    settled: bool,
    /// Whether a foot had stalled by then.
    stalled: bool,
    /// An attempt in the cheaper inner form was rejected, for whichever component asked for.
    rejected: bool,
    /// The mass seen among other components may not be the one measured alone, bit for bit
    /// ([`Part::moment_integral`]).
    apart: bool,
    /// What the walk of each (loop, edge) adds by its feet and would add by others exactly on
    /// the edge, node by node: the differences' sizes in area and in flux ([`Part::witness`]).
    seen: HashMap<(usize, usize), [f64; 2]>,
    /// The feet it found off each (loop, edge), one to a panel.
    loose: HashMap<(usize, usize), Vec<LooseFoot>>,
}

/// A foot that misses its edge's point by more than [`LEAST_MISS`].
struct LooseFoot {
    point: V3,
    foot: (f64, f64),
    miss: f64,
    /// The length of edge its panel covers.
    run: f64,
}

/// A foot no farther from its edge than this, in mm, is on it.
const LEAST_MISS: f64 = 1e-7;

/// Another part of a surface is about as near to an edge's point as the foot found for it where it
/// lies within this many times the foot's miss. (On lost skins it was within 3.4 times.)
const ABOUT_AS_NEAR: f64 = 20.;

/// Whether the walk in progress is the one its face's mass is taken from. Only such a walk may
/// leave notes with the mass: once the mass is known, other components may need the edges
/// walked again, on other panels, and what was asked for first must not show in them.
pub(super) fn walk_counts_for_mass() -> bool {
    WITNESS.with_borrow(|now| now.as_ref().is_some_and(|now| !now.settled))
}

/// The face's mass is known from the walk just made.
fn settle_walk() {
    WITNESS.with_borrow_mut(|now| {
        if let Some(now) = now {
            (now.settled, now.stalled) = (true, STALLED_FOOT.get());
        }
    });
}

/// Whether the walk the mass was taken from stalled, not one made for other components since.
fn stalled_for_mass() -> bool {
    WITNESS.with_borrow(|now| now.as_ref().is_some_and(|now| now.stalled))
}

/// What the walk in progress sees of the mass was reached in another way than alone.
fn set_mass_apart() {
    WITNESS.with_borrow_mut(|now| {
        if let Some(now) = now {
            now.apart = true;
        }
    });
}

fn mass_is_apart() -> bool {
    WITNESS.with_borrow(|now| now.as_ref().is_none_or(|now| now.apart))
}

/// Whether an attempt in the cheaper inner form was rejected in this publication.
fn trial_rejected() -> bool {
    WITNESS.with_borrow(|now| now.as_ref().is_some_and(|now| now.rejected))
}

/// Whether the surface has another place about as near to an edge's point as the foot found: not
/// the same one across a smooth seam, or at a pole, but the other side of a sharp seam.
fn has_another_foot(surface: &Surface, at: &LooseFoot) -> bool {
    let Some(chart) = surface.chart() else {
        return false;
    };
    let spans = closed_spans(surface);
    let reach = ABOUT_AS_NEAR * at.miss;
    let place = |q| {
        let (u, v) = wrap_closed(surface, spans, q);
        let (x, su, sv) = point_and_partials(surface, u, v);
        (x, geom::unit(geom::cross(su, sv)))
    };
    let (own, normal) = place(at.foot);
    let same = stall_tolerance(chart.control_bounds());
    chart.starts(at.point, reach).into_iter().any(|start| {
        let (found, _) = track_feet(|| foot(surface, spans, at.point, Some(start), None));
        found.map(place).is_some_and(|(x, turned)| {
            let smooth = normal
                .zip(turned)
                .is_none_or(|(a, b)| geom::dot(a, b) > 1. - 1e-6);
            geom::dist(x, at.point) <= reach && !(geom::dist(x, own) <= same && smooth)
        })
    })
}

/// A new attempt at a face's integral starts: what a rejected one's walk showed is not its.
fn restart_walk() {
    WITNESS.with_borrow_mut(|now| {
        if let Some(now) = now {
            now.settled = false;
            (now.seen, now.loose) = Default::default();
        }
    });
}

/// Run a publication of a face's mass, returning what its walk's witness saw. A face
/// published meanwhile (a sphere reads a neighbour) has its own.
fn witnessed<T>(on: bool, run: impl FnOnce() -> T) -> (T, [f64; 2], Vec<LooseFoot>) {
    struct Restore(Option<Witness>);
    impl Drop for Restore {
        fn drop(&mut self) {
            WITNESS.set(self.0.take());
        }
    }
    let new = Witness {
        on,
        ..Witness::default()
    };
    let _restore = Restore(WITNESS.replace(Some(new)));
    let out = run();
    let Witness { seen, loose, .. } = WITNESS.take().unwrap_or_default();
    let sum = |k: usize| seen.values().map(|x| x[k]).sum();
    let loose = loose.into_values().flatten().collect();
    (out, [sum(0), sum(1)], loose)
}

/// How much of a face's area a walk's nodes may add amiss, summed without signs, and of its area
/// times its size, in flux, before it is not believed ([`Part::witness`]). Not a bound on the
/// error, which was up to 1.3 times the sum where the sum was below 1e-5 (thin folds), and up
/// to 67 times where a leg was half lost (#815); a budget of 1e-7 keeps even that within 1e-5.
/// Between the folds whose loose edges cost them up to 6e-8 and the smallest stretch lost in
/// earnest, 5e-6 of a thin torus, no face was found. The flux of a thin solid's faces weighs
/// far more against its volume than their area: its sums were below 6e-11 on all of those.
const STRAY_AREA: f64 = 1e-7;
const STRAY_FLUX: f64 = 1e-9;

/// The diagonal of a surface's control net.
fn control_size(s: crate::nurbs::Chart) -> f64 {
    let (lo, hi) = s.control_bounds();
    geom::dist(lo, hi)
}

fn stall_tolerance((lo, hi): (V3, V3)) -> f64 {
    // A converged foot can lose precision when the patch is far from the origin.
    let scale = lo
        .into_iter()
        .chain(hi)
        .map(f64::abs)
        .fold(geom::dist(lo, hi), f64::max);
    (1e-11 * scale).min(1e-9)
}

/// The other end of the seam from (*u*, *v*), if it stands on one: a side where the surface
/// closes (`spans`).
fn across_seam(
    (u0, u1, v0, v1): (f64, f64, f64, f64),
    spans: (f64, f64),
    (u, v): (f64, f64),
) -> Option<(f64, f64)> {
    let across = |x: f64, lo: f64, hi: f64, span: f64| {
        (span.is_finite() && (x == lo || x == hi)).then_some(if x == lo { hi } else { lo })
    };
    match (across(u, u0, u1, spans.0), across(v, v0, v1, spans.1)) {
        (Some(u), _) => Some((u, v)),
        (None, Some(v)) => Some((u, v)),
        (None, None) => None,
    }
}

fn foot_by(
    surface: &Surface,
    spans: (f64, f64),
    p: V3,
    hint: Option<(f64, f64)>,
    tangent: Option<(V3, &Kinks)>,
    parameters: &impl Fn(V3, Option<(f64, f64)>) -> Option<(f64, f64)>,
    partials: &impl Fn(f64, f64) -> (V3, V3, V3),
) -> Option<(f64, f64)> {
    let (mut u, mut v) = parameters(p, hint)?;
    let Some(s) = surface.chart() else {
        return Some((u, v));
    };
    if let Some((tangent, kinks)) = tangent {
        (u, v) = across_crease(kinks, p, tangent, (u, v), parameters, partials);
    }
    let (u0, u1, v0, v1) = s.domain();
    if let Some(retry) = across_seam(s.domain(), spans, (u, v)).and_then(|q| parameters(p, Some(q)))
        && geom::dist(s.value(retry.0, retry.1), p) < geom::dist(s.value(u, v), p)
    {
        (u, v) = retry;
    }
    // Within round-off of a side is on it (the inversion may stop a hair inside).
    let snap = |x: &mut f64, lo: f64, hi: f64, span: f64| {
        if span.is_finite() {
            return false;
        }
        let near = 1e-12 * (hi - lo);
        if *x <= lo + near {
            *x = lo;
        } else if *x >= hi - near {
            *x = hi;
        }
        *x == lo || *x == hi
    };
    let inverted = (u, v);
    let (mut on_u, mut on_v) = (snap(&mut u, u0, u1, spans.0), snap(&mut v, v0, v1, spans.1));
    // Within round-off of two sides, only the parameter nearer its side is put on it, and the
    // other is refined along that side below: it reaches its own side only if the point lies
    // there. Snapped onto the corner, a point on one side within 1e-12 of the other was held in
    // both parameters and its velocity was zero, so the strip of the boundary integral between
    // the corner and that point was lost (#667: an edge along u = 1 of a rational face, whose
    // corner weights make the integrand 240 and 660 there, missed 1e-12 at each end, 4.0e-10
    // of the face's area).
    if on_u && on_v {
        let off = |x: f64, lo: f64, hi: f64| (x - lo).abs().min((hi - x).abs()) / (hi - lo);
        let (du, dv) = (off(inverted.0, u0, u1), off(inverted.1, v0, v1));
        if dv > du {
            (v, on_v) = (inverted.1, false);
        } else if du > dv {
            (u, on_u) = (inverted.0, false);
        }
    }

    // At a fold two sheets meet. Newton's determinant can round to zero
    // with both partials nonzero, leaving the foot on either sheet or only
    // halfway there. A smooth integrand can then give a wrong area (#815).
    // Test rank before snapping, but allow refinement along a held side
    // to bring the residual within tolerance.
    let checked_foot = |u, v| {
        let (q, su, sv) = partials(inverted.0, inverted.1);
        let (uu, vv) = (geom::dot(su, su), geom::dot(sv, sv));
        // Leave vanishing partials to the pole recovery in boundary_integral.
        if uu > 1e-24 * vv && vv > 1e-24 * uu {
            let normal = geom::cross(su, sv);
            if geom::dot(normal, normal) <= 4. * f64::EPSILON * uu * vv {
                let at = if (u, v) == inverted { q } else { s.value(u, v) };
                if geom::dist(at, p) > stall_tolerance(s.control_bounds()) {
                    STALLED_FOOT.set(true);
                }
            }
        }
        Some((u, v))
    };
    if on_u == on_v {
        return checked_foot(u, v);
    }
    for _ in 0..50 {
        let (q, su, sv) = partials(u, v);
        let r = geom::sub(p, q);
        let (before, x) = if on_v { (u, &mut u) } else { (v, &mut v) };
        let (d, lo, hi) = if on_v { (su, u0, u1) } else { (sv, v0, v1) };
        let dd = geom::dot(d, d);
        if dd <= 0.0 {
            break;
        }
        *x = (before + geom::dot(d, r) / dd).clamp(lo, hi);
        if (*x - before).abs() <= 1e-15 * (hi - lo) {
            break;
        }
    }
    checked_foot(u, v)
}

/// A straight edge leaves a fold but the probe stayed at the endpoint or slid along its side (#790).
/// On a single Bézier patch there are no interior knot lines to cross. Exclude
/// the straight side the edge leaves into the patch, then bound the distance
/// to each competing side from below by projecting its entire control polygon
/// onto a unit normal to its chord. A residual-sized ball must miss all three.
fn clear_of_other_sides(surface: &Surface, uv: (f64, f64), start: V3, target: V3) -> bool {
    let Surface::Freeform { surface: s, .. } = surface else {
        return false;
    };
    let (u, v) = (s.degree_u, s.degree_v);
    let bezier = |k: &[f64], d| k.len() == 2 * (d + 1) && k[0] == k[d] && k[d + 1] == k[2 * d + 1];
    if !bezier(&s.knots_u, u) || !bezier(&s.knots_v, v) {
        return false;
    }
    let p = s.value(uv.0, uv.1);
    let tolerance = stall_tolerance(s.control_bounds());
    if geom::dist(p, start) > tolerance {
        return false;
    }
    let margin = geom::dist(p, target) + tolerance;
    let net = &s.control_points;
    let mut leaving = false;
    for (row, side, opposite, degree) in [
        (true, 0, u, v),
        (true, u, 0, v),
        (false, 0, v, u),
        (false, v, 0, u),
    ] {
        let control = |j: usize, i: usize| if row { net[j][i] } else { net[i][j] };
        let at = |i| control(side, i);
        let chord = geom::sub(at(degree), at(0));
        let to = geom::sub(target, at(0));
        let Some(axis) = geom::unit(geom::cross(chord, geom::cross(to, chord))) else {
            return false;
        };
        let gap = |q| geom::dot(geom::sub(p, q), axis);
        if (0..=degree).all(|i| gap(at(i)) > margin) {
            continue;
        }
        // The line goes inward from this ruling, with the opposite ruling
        // beyond the residual even in the direction of departure.
        if leaving
            || degree != 1
            || geom::norm(geom::cross(geom::sub(p, at(0)), chord)) > tolerance * geom::norm(chord)
            || gap(target) >= -tolerance
            || net.iter().flatten().any(|&q| gap(q) > tolerance)
            || !(0..=degree).all(|i| gap(control(opposite, i)) < -margin)
        {
            return false;
        }
        leaving = true;
    }
    leaving
}

/// The inversion `(u, v)` of a boundary point `p` whose edge runs along `tangent`, or the one
/// seeded across a kink of the surface beside it where the edge lies flatter in that one. A kink
/// is a knot line across which the surface turns within no more than a sliver of parameter (an
/// interior knot of full multiplicity, or coincident or nearly coincident control rows:
/// [`kinked`]): seeded from one side, Newton stops at a stationary point of the
/// distance on that side, which a point just past the kink has (the kink's other face leans back
/// over it), a residual proportional to its distance from the kink away (#629: a boundary node
/// 5e-4 past a ridge inverted 1e-3 away to the ridge's near side, with its velocity reversed,
/// and the face's area was 2.8e-6 low). Which side the point is on is read from the edge, not
/// from how close each inversion lands: the edge lies in the surface it bounds, so its tangent
/// lies in the tangent plane on its own side, and crosses the other side's, tilted by the kink,
/// at any distance from it. How close each lands does not tell (a surface folded back on itself
/// has both sides within an edge's tolerance of the point, and beside a pole every parameter
/// lands within round-off of it). Only the kinks bounding the knot span the inversion lands in
/// are tried: the point is seeded at its mirror image across each.
fn across_crease(
    kinks: &Kinks,
    p: V3,
    tangent: V3,
    (u, v): (f64, f64),
    parameters: &impl Fn(V3, Option<(f64, f64)>) -> Option<(f64, f64)>,
    partials: &impl Fn(f64, f64) -> (V3, V3, V3),
) -> (f64, f64) {
    // How far the edge leans out of the tangent plane at (u, v): the sine of the angle.
    let tilt = |(u, v): (f64, f64)| {
        let (_, su, sv) = partials(u, v);
        let n = geom::cross(su, sv);
        let scale = geom::norm(n) * geom::norm(tangent);
        (scale > 0.0).then(|| geom::dot(n, tangent).abs() / scale)
    };
    let mut best: Option<((f64, f64), Option<f64>)> = None;
    for (x, along_u) in [(u, true), (v, false)] {
        let lines = kinks.lines(along_u);
        let i = lines.partition_point(|&k| k <= x);
        let near = [i.checked_sub(1), Some(i)]
            .into_iter()
            .flatten()
            .filter(|&j| kinks.at(along_u, j));
        for j in near {
            let (_, before) = *best.get_or_insert_with(|| ((u, v), tilt((u, v))));
            let Some(before) = before else {
                return (u, v);
            };
            let mirror = (2.0 * lines[j] - x).clamp(lines[0], lines[lines.len() - 1]);
            let seed = if along_u { (mirror, v) } else { (u, mirror) };
            if let Some(q) = parameters(p, Some(seed))
                && let Some(after) = tilt(q)
                && after < 0.5 * before
            {
                best = Some((q, Some(after)));
            }
        }
    }
    best.map_or((u, v), |b| b.0)
}

/// Whether the surface turns across its knot line at `knot` (along u if `along_u`): the surface
/// passes through a row of control points there, and the control polygon bends at a point of
/// that row. It passes through one at an interior knot of full multiplicity, and at a knot of
/// lower multiplicity where the control points living there coincide (#649: a crease made from
/// coincident control rows, where the cross-derivative vanishes and the surface turns as its
/// polygon does, through the legs either side of the coincident points). Where they nearly
/// coincide it turns within a sliver of parameter next to the knot, which is a crease to an
/// inversion too (#657). One such column is enough: with every column coincident but one (#657:
/// 1e-4 apart, read 72% low) the line is creased wherever that column's basis function
/// vanishes, and where a line is not creased after all, [`across_crease`] keeps the inversion it
/// had. Where the polygon runs straight through every point (the knots of a rational
/// circle, a smooth surface split into Bézier patches) the surface is tangent-continuous across
/// it and an inversion crosses it freely.
/// `tiny` is 1e-12 of the control net's diagonal.
fn kinked(s: &crate::nurbs::NurbsSurface, along_u: bool, knot: f64, tiny: f64) -> bool {
    let (knots, degree) = if along_u {
        (&s.knots_u, s.degree_u)
    } else {
        (&s.knots_v, s.degree_v)
    };
    let first = knots.partition_point(|&k| k < knot);
    let last = knots.partition_point(|&k| k <= knot);
    // The rows of control points whose basis functions live at the knot: `through` alone at
    // full multiplicity, and the `degree - multiplicity` before it below that.
    let multiplicity = (last - first).min(degree);
    if first < 1 + degree - multiplicity {
        return false;
    }
    let (row, through) = (first - 1 - (degree - multiplicity), first - 1);
    let point = |a: usize, b: usize| {
        if along_u {
            s.control_points.get(a).and_then(|r| r.get(b)).copied()
        } else {
            s.control_points.get(b).and_then(|r| r.get(a)).copied()
        }
    };
    let across = if along_u {
        s.control_points.first().map_or(0, Vec::len)
    } else {
        s.control_points.len()
    };
    (0..across).any(|b| {
        let (Some(before), Some(at), Some(last), Some(after)) = (
            point(row.wrapping_sub(1), b),
            point(row, b),
            point(through, b),
            point(through + 1, b),
        ) else {
            return false;
        };
        let (d0, d1) = (geom::sub(at, before), geom::sub(after, last));
        let (n0, n1) = (geom::norm(d0), geom::norm(d1));
        // Below full multiplicity the column passes through its rows at the knot only where
        // they coincide; where they nearly do, it turns within a parameter interval of about
        // their spread over the legs either side (#657: rows 1e-11 apart turned 30° within
        // 1e-11 of the knot, and inversions stopped on the near side as at a true crease). The
        // test is that ratio, free of scale; a column that turns more gently is crossed freely,
        // and #629's side choice keeps an inversion only where the edge lies much flatter in it.
        let apart = tiny.max(NEAR_CREASE * n0.min(n1));
        // Straight within round-off; a leg within round-off of the net's size says nothing (a
        // row collapsed onto an axis: brep-conformance's revolve tangent to its axis 947041,
        // whose legs there are 1e-15 long and point anywhere, was refused).
        n0 > tiny
            && n1 > tiny
            && (row..through).all(|a| match (point(a, b), point(a + 1, b)) {
                (Some(p), Some(q)) => geom::dist(p, q) <= apart,
                _ => false,
            })
            && (geom::dot(d0, d1) <= 0.0 || geom::norm(geom::cross(d0, d1)) > 1e-9 * n0 * n1)
    })
}

/// A B-spline surface's knot lines along u and v, and which interior ones are kinks
/// ([`kinked`]), each judged at most once and only when asked. [`across_crease`] asks at every
/// boundary node of a face with a kink: reading the lines afresh there (#650), and the net's
/// size for every line judged (#658), cost spline-fillet solids most of their measurement (#713).
pub(super) struct Kinks<'a> {
    s: &'a crate::nurbs::NurbsSurface,
    tiny: f64,
    lines: [Vec<f64>; 2],
    kinked: [Vec<std::cell::Cell<Option<bool>>>; 2],
}

impl<'a> Kinks<'a> {
    fn new(s: &'a crate::nurbs::NurbsSurface) -> Self {
        let (lo, hi) = s.control_bounds();
        let lines = [
            breaks(&s.knots_u, s.degree_u),
            breaks(&s.knots_v, s.degree_v),
        ];
        let kinked = [0, 1].map(|k| vec![std::cell::Cell::new(None); lines[k].len()]);
        Self {
            s,
            tiny: 1e-12 * geom::dist(lo, hi),
            lines,
            kinked,
        }
    }

    /// The knot lines along u (if `along_u`) or v.
    fn lines(&self, along_u: bool) -> &[f64] {
        &self.lines[usize::from(!along_u)]
    }

    /// Whether knot line `j` along u (if `along_u`) or v is interior and a kink.
    fn at(&self, along_u: bool, j: usize) -> bool {
        let k = usize::from(!along_u);
        let lines = &self.lines[k];
        if j == 0 || j + 1 >= lines.len() {
            return false;
        }
        let cell = &self.kinked[k][j];
        cell.get().unwrap_or_else(|| {
            let kink = kinked(self.s, along_u, lines[j], self.tiny);
            cell.set(Some(kink));
            kink
        })
    }

    /// Whether any interior knot line is a kink.
    fn any(&self) -> bool {
        [true, false]
            .into_iter()
            .any(|along_u| (0..self.lines(along_u).len()).any(|j| self.at(along_u, j)))
    }
}

/// How far apart, against the polygon's legs either side, a column's control points at a knot
/// may be for the column to count as creased there ([`kinked`]). Inversions went wrong below
/// 4e-7 of it, and the side choice changed nothing beyond 1e-12 at any ratio up to 0.5, so the
/// bound sits between, clear of both.
const NEAR_CREASE: f64 = 1e-3;

pub(crate) struct SurfaceInversion<'a> {
    surface: &'a Surface,
    evaluator: Option<Box<std::cell::RefCell<crate::nurbs::SurfaceEvaluation<'a>>>>,
}

pub(crate) struct SurfaceValue<'a> {
    surface: &'a Surface,
    evaluator: Option<Box<std::cell::RefCell<crate::nurbs::SurfacePointEvaluation<'a>>>>,
}

impl<'a> SurfaceValue<'a> {
    pub(crate) fn new(surface: &'a Surface, reuse: bool) -> Self {
        let evaluator = match surface {
            Surface::Freeform { surface, .. } if reuse => Some(Box::new(std::cell::RefCell::new(
                crate::nurbs::SurfacePointEvaluation::new(surface),
            ))),
            _ => None,
        };
        Self { surface, evaluator }
    }

    pub(crate) fn value(&self, u: f64, v: f64) -> V3 {
        match &self.evaluator {
            Some(evaluator) => evaluator.borrow_mut().value(u, v),
            None => self.surface.value(u, v),
        }
    }
}

impl<'a> SurfaceInversion<'a> {
    pub(crate) fn new(surface: &'a Surface, reuse: bool) -> Self {
        let evaluator = match surface {
            Surface::Freeform { surface, .. } if reuse => Some(Box::new(std::cell::RefCell::new(
                crate::nurbs::SurfaceEvaluation::new(surface),
            ))),
            _ => None,
        };
        Self { surface, evaluator }
    }

    pub(crate) fn parameters(&self, p: V3, hint: Option<(f64, f64)>) -> Option<(f64, f64)> {
        match &self.evaluator {
            Some(evaluator) => Some(evaluator.borrow_mut().invert(p, hint)),
            None => self.surface.parameters(p, hint),
        }
    }

    /// [`Self::parameters`], tried again from the other end of the seam (`spans`) when it stops
    /// there: the search clamps at the end of the chart, short of a point beyond it. The other
    /// end is kept only when it is nearer by more than *tolerance*, the file's own. A point
    /// that close to the seam is on it, as near from either end as the file can say, and
    /// neither round-off nor a seam curve drawn within tolerance may choose between them:
    /// that scattered a whole ellipsoid's seam over both ends (#830).
    pub(crate) fn past_seam(
        &self,
        spans: (f64, f64),
        p: V3,
        hint: Option<(f64, f64)>,
        tolerance: f64,
    ) -> Option<(f64, f64)> {
        let q = self.parameters(p, hint)?;
        let Some(s) = self.surface.chart() else {
            return Some(q);
        };
        let gap = |q: (f64, f64)| geom::dist(s.value(q.0, q.1), p);
        Some(
            across_seam(s.domain(), spans, q)
                .and_then(|other| self.parameters(p, Some(other)))
                .filter(|&retry| gap(q) - gap(retry) > tolerance)
                .unwrap_or(q),
        )
    }

    pub(crate) fn foot(
        &self,
        spans: (f64, f64),
        p: V3,
        hint: Option<(f64, f64)>,
    ) -> Option<(f64, f64)> {
        let Some(evaluator) = self.evaluator.as_ref() else {
            return foot(self.surface, spans, p, hint, None);
        };
        foot_by(
            self.surface,
            spans,
            p,
            hint,
            None,
            &|p, hint| self.parameters(p, hint),
            &|u, v| evaluator.borrow_mut().value_and_partials(u, v),
        )
    }

    pub(crate) fn beside(
        &self,
        p: V3,
        collapsed: (Option<f64>, Option<f64>),
    ) -> Option<(f64, f64)> {
        crate::uv::beside_collapsed_by(self.surface, p, collapsed, &|p, hint| {
            self.parameters(p, hint)
        })
    }
}

// Share the two trigonometric evaluations between the point and tangent.
// Preserve the multiplication order and the frame's own coordinate sums.
#[inline]
fn cylinder_node(frame: &geom::Frame, radius: f64, u: f64, v: f64) -> (V3, V3, V3) {
    let (c, s) = (u.cos(), u.sin());
    (
        frame.to_world([radius * c, radius * s, v]),
        frame.dir_to_world([-radius * s, radius * c, 0.]),
        frame.z,
    )
}

/// The surface's point and first partials at (u, v).
fn point_and_partials(surface: &Surface, u: f64, v: f64) -> (V3, V3, V3) {
    match surface {
        Surface::Freeform { surface, .. } => surface.value_and_partials(u, v),
        Surface::Offset(s) => s.value_and_partials(u, v),
        _ => {
            let (su, sv) = surface.partials(u, v);
            (surface.value(u, v), su, sv)
        }
    }
}

/// The distinct knots (`knots`: the domain's, ascending) either side of `x`: the greatest
/// not above it and the least above it, or the first two (the last two) distinct knots where
/// `x` is below (not below) them all. The pair [`breaks`] would give, found by search.
fn piece_of(knots: &[f64], x: f64) -> (f64, f64) {
    let above = |t: f64| knots.partition_point(|&k| k <= t);
    let j = above(x);
    if j == 0 {
        (knots[0], knots[above(knots[0])])
    } else if j == knots.len() {
        let hi = knots[j - 1];
        (knots[knots.partition_point(|&k| k < hi) - 1], hi)
    } else {
        (knots[j - 1], knots[j])
    }
}

/// The parameter-space velocity (du/dt, dv/dt) of the foot point (u, v) on the surface of a
/// curve point `p` moving at `c`. With r = p − S(u, v) normal to the surface, differentiating
/// r·Su = r·Sv = 0 gives [Su·Su − r·Suu, Su·Sv − r·Suv; Su·Sv − r·Suv, Sv·Sv − r·Svv]·(du, dv)
/// = (Su·c, Sv·c): an edge off its surface (within its tolerance) has its foot point moving
/// faster or slower than its tangent's projection, by the distance over the radius of
/// curvature, and the boundary integrals must follow the nodes they are evaluated at. The
/// second partials, needed only in that small correction, are central differences. A foot
/// point held on a B-spline surface's boundary (the edge runs just outside it) moves only
/// along it: the held parameter's row drops out. Sides where the surface closes (`spans`)
/// hold nothing.
fn uv_velocity(surface: &Surface, spans: (f64, f64), u: f64, v: f64, p: V3, c: V3) -> (f64, f64) {
    let (s, su, sv) = point_and_partials(surface, u, v);
    let r = geom::sub(p, s);
    let (mut a, mut b, mut d) = (geom::dot(su, su), geom::dot(su, sv), geom::dot(sv, sv));
    let (p, q) = (geom::dot(su, c), geom::dot(sv, c));
    // Undisturbed, the first fundamental form: at a degenerate point it decides alone.
    // Compare rank with the product of the two tangent metrics, not their largest
    // square: rescaling either UV coordinate must not turn a regular patch singular.
    let metric = (a, d);
    let (hu, hv, (u0, u1, v0, v1), piece) = match surface.chart() {
        Some(surface) => {
            let (u0, u1, v0, v1) = surface.domain();
            // The polynomial piece the point is in (a knot belongs to the piece above it, as
            // the walk's kinks are found): the second partials jump across a knot line, and a
            // difference straddling it would smear that jump over the stencil's width, where
            // no panel is split.
            let span = |x: f64, knots: &[f64], degree: usize| {
                piece_of(&knots[degree..knots.len() - degree], x)
            };
            let (pu, pv) = (
                span(u, surface.knots_u, surface.degree_u),
                span(v, surface.knots_v, surface.degree_v),
            );
            (
                1e-5 * (u1 - u0),
                1e-5 * (v1 - v0),
                (u0, u1, v0, v1),
                (pu.0, pu.1, pv.0, pv.1),
            )
        }
        _ => {
            let all = (f64::MIN, f64::MAX, f64::MIN, f64::MAX);
            (1e-5, 1e-5, all, all)
        }
    };
    if geom::norm(r) > 0.0 {
        // Differences inside the point's piece, one-sided at its edges; a stencil point that
        // would reach the piece's upper knot stops just short of it, where a partial that is
        // discontinuous there (a knot of full multiplicity) is still this piece's.
        let (ua, ub) = ((u - hu).max(piece.0), (u + hu).min(piece.1 - 1e-3 * hu));
        let (va, vb) = ((v - hv).max(piece.2), (v + hv).min(piece.3 - 1e-3 * hv));
        // A rotated trim often leaves a nonzero foot-point residual.
        // Plane partials are constant and cylinder partials depend only on u.
        // Reuse them, keeping the differences and divisions even for a
        // collapsed stencil (large parameters can round both ends together).
        let invariant_v = matches!(surface, Surface::Plane { .. } | Surface::Cylinder { .. });
        #[cfg(test)]
        let invariant_v = invariant_v && !tests::GENERIC_NODES.get();
        let (su_a, su_b, su_c, sv_c, su_d, sv_d) = if invariant_v {
            let (a, b) = if matches!(surface, Surface::Plane { .. }) {
                (su, su)
            } else {
                (surface.partials(ua, v).0, surface.partials(ub, v).0)
            };
            (a, b, su, sv, su, sv)
        } else {
            let (_, su_a, _) = point_and_partials(surface, ua, v);
            let (_, su_b, _) = point_and_partials(surface, ub, v);
            let (_, su_c, sv_c) = point_and_partials(surface, u, va);
            let (_, su_d, sv_d) = point_and_partials(surface, u, vb);
            (su_a, su_b, su_c, sv_c, su_d, sv_d)
        };
        let along = |x: V3, y: V3, h: f64| geom::dot(r, geom::sub(y, x)) / h;
        a -= along(su_a, su_b, ub - ua);
        b -= along(su_c, su_d, vb - va);
        d -= along(sv_c, sv_d, vb - va);
    }
    let one = |num: f64, den: f64, scale: f64| {
        if den.abs() <= 1e-6 * scale {
            0.0
        } else {
            num / den
        }
    };
    match (
        !spans.0.is_finite() && (u <= u0 || u >= u1),
        !spans.1.is_finite() && (v <= v0 || v >= v1),
    ) {
        (true, true) => return (0.0, 0.0),
        (true, false) => return (0.0, one(q, d, metric.1)),
        (false, true) => return (one(p, a, metric.0), 0.0),
        (false, false) => {}
    }
    let det = a * d - b * b;
    // At a degenerate point (a pole, a collapsed B-spline edge) the parameters are not
    // determined; such points contribute nothing to the boundary integrals.
    if det.abs() <= 1e-12 * metric.0 * metric.1 {
        return (0.0, 0.0);
    }
    ((d * p - b * q) / det, (a * q - b * p) / det)
}

fn mass_density(p: V3, su: V3, sv: V3) -> [f64; 5] {
    let n = geom::cross(su, sv);
    [geom::norm(n), geom::dot(p, n), n[0], n[1], n[2]]
}

/// `surface` with its points less `origin`: the same parameters, evaluated without the offset.
fn translated_surface(surface: &Surface, origin: V3) -> Option<Surface> {
    let mut local = surface.clone();
    match &mut local {
        Surface::Plane { frame }
        | Surface::Cylinder { frame, .. }
        | Surface::Cone { frame, .. }
        | Surface::Sphere { frame, .. }
        | Surface::Torus { frame, .. } => frame.origin = geom::sub(frame.origin, origin),
        Surface::Freeform { surface, .. } => **surface = surface.relative_to(origin)?,
        Surface::Offset(s) => s.transform_points(|p| geom::sub(p, origin)),
        Surface::Other { .. } => return None,
    }
    Some(local)
}

/// `curve` with its points less `origin`, parameters unchanged.
fn translated_curve(curve: &Curve, origin: V3) -> Curve {
    let mut local = curve.clone();
    match &mut local {
        Curve::Line { origin: at, .. } => *at = geom::sub(*at, origin),
        Curve::Circle { frame, .. } | Curve::Ellipse { frame, .. } => {
            frame.origin = geom::sub(frame.origin, origin)
        }
        Curve::Nurbs(c) => c.transform_points(|p| geom::sub(p, origin)),
    }
    local
}

fn valid_mass(m: [f64; 5]) -> Option<[f64; 5]> {
    (m[0] > 0. && m.iter().all(|x| x.is_finite())).then_some(m)
}

/// Canonical mass and its boundary authority are published together. A concurrent
/// first moment query cannot publish a legacy region after mass selected the master trim.
#[derive(Clone, Copy, Debug)]
pub(super) struct FaceMass {
    terms: Option<[f64; 5]>,
    method: BoundaryMethod,
    /// The terms are kept for the orientation repairs only ([`Part::mass_refused`]).
    refused: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BoundaryMethod {
    Projected,
    CertifiedPatch,
    Rectangle(Rectangle),
    Declared,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rectangle {
    FullPatch,
    MeridianSector([u8; 2]),
}

impl Rectangle {
    fn integrate<const N: usize>(
        self,
        surface: &Surface,
        f: impl Fn(V3, V3, V3) -> [f64; N],
    ) -> Option<[f64; N]> {
        match self {
            Self::FullPatch => patch::integrate(surface, f),
            Self::MeridianSector([lo, hi]) => closed::integrate_rectangle(
                &[0., 1., 2., 3., 4.][lo as usize..=hi as usize],
                &[0., 1., 2.],
                false,
                |u, v| point_and_partials(surface, u, v),
                f,
                Components::Prefix(N),
            ),
        }
    }
}

impl FaceMass {
    fn legacy(terms: Option<[f64; 5]>) -> Self {
        Self {
            terms,
            method: BoundaryMethod::Projected,
            refused: false,
        }
    }
}

impl Part {
    /// A copy of this part, with fresh caches, whose faces' integrations were each measured
    /// against `limit` work units ([`IntegrationBudget`]): one unit is one integrand evaluation
    /// inside the face's area and moment integration (the one [`Part::face_moments`],
    /// [`Part::face_mass`] and [`Part::volume_centroid`] share). A face whose integration would
    /// take more is abandoned as soon as its count passes the limit and refused: its area,
    /// moments and every integral over it are `None` on the copy and on its
    /// [`Part::transformed`] copies, as for a face that cannot be integrated. The count depends
    /// only on the face's geometry in this placement, not on the order faces are measured in,
    /// threads or the clock. Every other face's integration is kept (cached) on the copy.
    pub fn with_integration_budget(&self, limit: u64) -> Part {
        let mut part = self.fresh_copy();
        if let Some(origin) = &mut part.integral_origin {
            if part.boundary_policy != BoundaryPolicy::Recognition {
                let source = origin.source.with_integration_budget(limit);
                part.integration_budget = source.integration_budget.clone();
                origin.source = std::sync::Arc::new(source);
                return part;
            }
            *origin = origin.for_recognition_budget();
        }
        part.integration_budget = None;
        if part.boundary_policy == BoundaryPolicy::Recognition {
            part.reset_recognition_boundaries();
        }
        let mut work = Vec::with_capacity(part.faces.len());
        let mut refused = Vec::new();
        let guard = MeterGuard::new();
        for face in 0..part.faces.len() {
            METER.with(|meter| meter.set(Some((0, limit))));
            // Each step returns at once (`None`) when the work passes the limit.
            part.ungated_face_moments(face);
            if !work_exhausted() {
                part.face_raw_moments(face);
            }
            if !work_exhausted() {
                part.raw_face_terms(face);
            }
            let exhausted = work_exhausted();
            let (spent, _) = METER.with(|meter| meter.take()).unwrap_or((0, limit));
            if exhausted {
                refused.push(face);
            }
            work.push(spent);
        }
        drop(guard);
        part.integration_budget = Some(std::sync::Arc::new(IntegrationBudget {
            limit,
            work,
            refused,
        }));
        part
    }

    fn reset_recognition_boundaries(&mut self) {
        // A cached boundary includes the recognition decision. Re-enter it
        // under this budget so that already sampled edges still cost work.
        for cache in &mut self.cache {
            cache.declared = std::sync::OnceLock::new();
        }
    }

    /// The integration budget this part was measured against, if any
    /// ([`Part::with_integration_budget`]).
    pub fn integration_budget(&self) -> Option<&IntegrationBudget> {
        self.integration_budget.as_deref()
    }

    /// Whether the face's integration was refused by the part's integration budget.
    pub fn integration_refused(&self, face: usize) -> bool {
        self.integration_budget
            .as_ref()
            .is_some_and(|budget| budget.refused.binary_search(&face).is_ok())
    }

    /// The finite chart's seam periods are independent of the trim or meshing tolerance.
    pub(crate) fn face_closed_spans(&self, face: usize) -> (f64, f64) {
        *self.cache[face]
            .closed_spans
            .get_or_init(|| closed_spans(&self.faces[face].surface))
    }

    /// Reuse singular-side detection for every edge received by the same surface.
    pub(crate) fn face_collapsed_sides(&self, face: usize) -> (Option<f64>, Option<f64>) {
        *self.cache[face]
            .collapsed_sides
            .get_or_init(|| collapsed_sides(&self.faces[face].surface))
    }

    /// The solid's volume and area (`solid.volume`, `solid.area`). The volume is a third of the
    /// flux of the position vector out through its faces (a void's faces subtract), measured
    /// from the mean of the solid's vertex uses (OpenCascade's `roughBaryCenter`). A file's
    /// faces rarely close exactly (edges stray from their surfaces within tolerance, so the
    /// outward area vectors leave a residue: −0.0225 mm² along z on nist_ctc_01), and the flux
    /// through such a shell depends on the point it is measured from; one that moves with the
    /// part keeps the volume unchanged by a placement, as OpenCascade's is.
    ///
    /// `None` when the solid is refused ([`Part::solid_volume_refused`]).
    pub fn solid_mass(&self, solid: usize) -> Option<(f64, f64)> {
        self.solid_mass_open_ok(solid)
            .filter(|_| self.solid_opening(solid).is_none())
    }

    /// [`Part::solid_mass`] even where the shell is left open, for probes and recognition. It can
    /// be wrong: never publish it.
    #[doc(hidden)]
    pub fn solid_mass_open_ok(&self, solid: usize) -> Option<(f64, f64)> {
        let mass = self.shell_mass_open_ok(&self.solids[solid].faces)?;
        (!self.volume_refused(solid, mass.0, mass.1)).then_some(mass)
    }

    /// Whether solid *solid*'s volume is refused, by [`Part::solid_mass`], [`Part::solid_inertia`]
    /// and [`Part::volume_centroid`]. A solid read from a file, its senses as the import left
    /// them, is refused when its signed volume is negative (#610): the import's repair could not
    /// prove its shell inverted, or its senses are mixed: the file does not describe a solid.
    /// So is one with a sphere or spindle-torus face whose sense contradicts its own edges
    /// (#619, `sense_contradicts_edges`), whatever its volume.
    /// A solid that declares voids (`BREP_WITH_VOIDS`) is refused when its volume cannot be
    /// honoured (#607):
    /// - shared edges between declared shells do not resolve into an unambiguous
    ///   outer shell and cavity (see `volume_shells`);
    /// - a void shell does not measure negative by more than 1e-6·A^{3/2}, A its area
    ///   (about 1e-5 of the volume of a sphere of that area): a `wrongly_oriented_void` the
    ///   import could not prove and repair, or a void of mixed face senses, whose signed volume
    ///   means nothing;
    /// - the outer shell's and the voids' signed volumes do not add up to the solid's, within
    ///   1e-6·A^{3/2} of the solid's whole area;
    /// - its signed volume is negative after the import's repairs;
    /// - or a point of a void lies outside its outer shell (#609, `Part::void_misplaced`).
    ///
    /// Any solid is refused when a face measured re-centred on one of its vertices (far from
    /// the origin, #616) leaves its coordinates' round-off times the solid's area above 1e-9
    /// of its volume, or when what its faces leave out at open tips may be more than 1e-6 of it.
    ///
    /// So is any solid whose shell is left open: its faces and the strips between them do not
    /// close, so its flux is no volume. What its declared void shells leave open is added up;
    /// shells that the file does not declare are measured together, and their openings can cancel.
    /// A missing face is found by its edges all the same: some of them have only one face, and no
    /// other such edge beside them.
    ///
    /// `false` does not promise a volume: [`Part::solid_mass`] is also `None` where a face's mass
    /// is refused or cannot be computed.
    ///
    /// None of these is ever a correct answer. A built solid without declared voids, or one
    /// whose senses were changed after import, keeps its signed volume, negative for an
    /// inside-out shell.
    pub fn solid_volume_refused(&self, solid: usize) -> bool {
        let faces = &self.solids[solid].faces;
        match self.shell_mass_open_ok(faces) {
            Some((v, a)) => self.volume_refused(solid, v, a) || self.solid_opening(solid).is_some(),
            None => self.offset_gap(faces),
        }
    }

    /// How far apart solid *solid*'s faces are along their edges, and how much surface it takes to
    /// close them, also for a solid whose volume is refused.
    ///
    /// These numbers do not decide whether there is a volume: [`Part::solid_mass`] refuses one for
    /// other reasons too ([`Part::solid_volume_refused`]), some of them with every gap small.
    ///
    /// Nor do gaps of 0 say that the solid is closed: a face can have a hole that no edge tells
    /// of. Where `surface_share` is `None`, it is not known to be closed. Where a face is missing,
    /// the edges around it have one face only: they are in `unmeasured_edges`, and the gaps are
    /// those of the other edges.
    ///
    /// `None` only where the solid has edges and not one of them could be measured. A whole solid
    /// with a volume has none either where every face draws its own edges.
    ///
    /// It searches whole surfaces for the places nearest to their edges. On a large part with many
    /// folded faces that can take long.
    pub fn solid_gaps(&self, solid: usize) -> Option<SolidGaps> {
        let gaps = self.edge_gaps(&self.solids[solid].faces);
        (gaps.widest.is_some() || gaps.unmeasured == 0).then(|| SolidGaps {
            largest_gap: gaps.widest,
            largest_corner_gap: self.corner_gap(&self.solids[solid].faces),
            surface_share: self.compared_share(solid),
            unmeasured_edges: gaps.unmeasured,
        })
    }

    // Approximate trim curves can put a neighbouring cap or blend beyond
    // the file's uncertainty. The offset still has its own face integral,
    // but a strip between two different boundaries cannot recover the solid.
    fn offset_gap(&self, faces: &[usize]) -> bool {
        faces.iter().any(|&i| {
            let face = &self.faces[i];
            let s = &face.surface;
            if !matches!(s, Surface::Offset(_)) {
                return false;
            }
            *self.cache[i].offset_gap.get_or_init(|| {
                let spans = self.face_closed_spans(i);
                let precision = self.pole_precision();
                face.loops.iter().flat_map(|l| &l.edges).any(|&(e, _)| {
                    self.edges[e].samples.iter().any(|&p| {
                        !foot(s, spans, p, None, None)
                            .is_some_and(|(u, v)| geom::dist(s.value(u, v), p) <= precision)
                    })
                })
            })
        })
    }

    fn volume_refused(&self, solid: usize, volume: f64, area: f64) -> bool {
        if self.solid_as_read(solid)
            && (volume < 0.0
                || self.solids[solid]
                    .faces
                    .iter()
                    .any(|&f| self.sense_contradicts_edges(f)))
        {
            return true;
        }
        // A face measured re-centred (#616) carries its coordinates' round-off δ: the volume
        // is then good to about δ·area, refused past 1e-9 of it (a thin wall far out).
        let round_off = self.solids[solid]
            .faces
            .iter()
            .filter_map(|&face| self.cache[face].recentred.get().copied())
            .fold(0.0, f64::max);
        if round_off > 0.0 && round_off * area > 1e-9 * volume.abs() {
            return true;
        }
        // A tip that a face leaves open within the file's uncertainty hides
        // little of the face (`check_trim_gap`), but more of a thin wall.
        let faces = &self.solids[solid].faces;
        let centre = self.vertex_use_mean(faces);
        let open: f64 = faces.iter().map(|&f| self.flux_at_tips(f, centre)).sum();
        if open / 3. > 1e-6 * volume.abs() {
            return true;
        }
        if self.declared_void_shells(solid) == 0 {
            return false;
        }
        let Some((outer, voids)) = self.volume_shells(solid) else {
            return true;
        };
        let tolerance = |area: f64| 1e-6 * area.powf(1.5);
        let mut sum = match self.shell_gauge(&outer) {
            Some((v, _)) => v,
            None => return true,
        };
        for faces in &voids {
            match self.shell_gauge(faces) {
                Some((v, a)) if v < -tolerance(a) => sum += v,
                _ => return true,
            }
        }
        !(volume >= 0.0 && (volume - sum).abs() <= tolerance(area))
            || self.void_misplaced(&outer, &voids)
    }

    /// Some writers list patches closing holes in the outer shell among the
    /// void faces (#786). Only regroup when shared edge identities force it:
    /// one declared void, two connected shells, every edge paired oppositely,
    /// and all declared outer faces in the same component. The signed volume
    /// and placement checks then use these same two shells.
    fn volume_shells(&self, solid: usize) -> Option<(Vec<usize>, Vec<Vec<usize>>)> {
        let outer = self.declared_outer_faces(solid);
        let voids = self.declared_void_faces(solid);
        let outside: std::collections::HashSet<_> = outer.iter().copied().collect();
        let shared = voids
            .iter()
            .flat_map(|v| v.iter())
            .any(|&f| self.neighbours(f).iter().any(|n| outside.contains(n)));
        if !shared {
            return Some((
                outer.to_vec(),
                voids.into_iter().map(<[_]>::to_vec).collect(),
            ));
        }
        if voids.len() != 1 || !self.solid_is_valid(solid) || self.shell_count(solid) != 2 {
            return None;
        }
        let faces = &self.solids[solid].faces;
        let mut uses = std::collections::HashSet::new();
        for &f in faces {
            for &(e, forward) in self.faces[f].loops.iter().flat_map(|lp| &lp.edges) {
                if !uses.insert((e, forward)) {
                    return None;
                }
            }
        }
        let mut stack = vec![*outer.first()?];
        let mut connected = std::collections::HashSet::new();
        while let Some(f) = stack.pop() {
            if connected.insert(f) {
                stack.extend(
                    self.neighbours(f)
                        .into_iter()
                        .filter(|&n| self.faces[n].solid == Some(solid)),
                );
            }
        }
        if !outside.is_subset(&connected) {
            return None;
        }
        let (outer, inner) = faces.iter().copied().partition(|f| connected.contains(f));
        Some((outer, vec![inner]))
    }

    /// Whether a declared void of solid *solid* is not inside its outer shell (ISO 10303-42
    /// `wrongly_placed_void` or `intersecting_shells_in_solid`, #609): ray parity against the
    /// outer shell's faces finds a point of a void face outside it. Also true if shared
    /// edges leave the shell assignment ambiguous. The points are the void's
    /// vertices, edge samples and a [`PLACEMENT_GRID`]² grid over each face's parameter domain
    /// (points on the face only), so a crossing narrower than that sampling is not seen. Only a
    /// clean `Out` counts: a point on the outer shell, within the classifier's on-tolerance, or
    /// one the rays cannot settle decides nothing, so a void touching its solid's wall, or
    /// within 1e-6 of it, keeps its volume.
    pub fn solid_void_misplaced(&self, solid: usize) -> bool {
        self.declared_void_shells(solid) != 0
            && self
                .volume_shells(solid)
                .is_none_or(|(outer, voids)| self.void_misplaced(&outer, &voids))
    }

    /// The check behind [`Self::solid_void_misplaced`] (cached per void face).
    fn void_misplaced(&self, outer: &[usize], voids: &[Vec<usize>]) -> bool {
        use crate::classify::{Classifier, State};
        let around = std::cell::OnceCell::new();
        voids
            .iter()
            // All cavities are tested against the same complete outer shell.
            .flatten()
            .any(|&face| {
                *self.cache[face].outside_outer.get_or_init(|| {
                    let (around, directions) = around.get_or_init(|| {
                        // The axes and each outer plane's normal: a void face's extremes along
                        // them are where it would first pass a wall.
                        let mut directions: Vec<V3> =
                            vec![[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
                        for &o in outer {
                            if let Surface::Plane { frame } = &self.faces[o].surface
                                && !directions
                                    .iter()
                                    .any(|&d| geom::norm(geom::cross(d, frame.z)) <= 1e-9)
                            {
                                directions.push(frame.z);
                            }
                        }
                        (Classifier::for_faces(self, outer.to_vec()), directions)
                    });
                    // And each curved outer face's outward direction towards this face: from
                    // a cylinder's or cone's axis, a sphere's centre, a torus's core circle.
                    let centre = self.face_bounds(face).centre();
                    let mut directions = directions.clone();
                    for &o in outer {
                        let d = match &self.faces[o].surface {
                            Surface::Cylinder { frame, .. } | Surface::Cone { frame, .. } => {
                                let d = geom::sub(centre, frame.origin);
                                geom::sub(d, geom::scale(frame.z, geom::dot(d, frame.z)))
                            }
                            Surface::Sphere { frame, .. } => geom::sub(centre, frame.origin),
                            Surface::Torus { frame, major, .. } => {
                                let d = geom::sub(centre, frame.origin);
                                let radial =
                                    geom::sub(d, geom::scale(frame.z, geom::dot(d, frame.z)));
                                let Some(radial) = geom::unit(radial) else {
                                    continue;
                                };
                                geom::sub(d, geom::scale(radial, *major))
                            }
                            _ => continue,
                        };
                        if let Some(d) = geom::unit(d)
                            && !directions
                                .iter()
                                .any(|&e| geom::norm(geom::cross(d, e)) <= 1e-9)
                        {
                            directions.push(d);
                        }
                    }
                    let directions = directions.as_slice();
                    // The boxes the classifier prunes by (none known: no room).
                    let boxes = self.ray_face_boxes.get();
                    let clearance = |p: V3| {
                        outer
                            .iter()
                            .map(|&o| {
                                boxes.map_or(0.0, |b| clearance(&self.faces[o].surface, &b[o], p))
                            })
                            .fold(f64::INFINITY, f64::min)
                    };
                    let f = &self.faces[face];
                    let mut edges = self.face_edges(face);
                    edges.sort_unstable();
                    edges.dedup();
                    let domain = self.classification_domain(face);
                    let grid = domain.map(|domain| {
                        let ((u0, u1), (v0, v1)) = (domain.u_range(), domain.v_range());
                        let at = |i: usize| (i as f64 + 0.5) / PLACEMENT_GRID as f64;
                        (0..PLACEMENT_GRID * PLACEMENT_GRID).filter_map(move |k| {
                            let (u, v) = (
                                u0 + at(k / PLACEMENT_GRID) * (u1 - u0),
                                v0 + at(k % PLACEMENT_GRID) * (v1 - v0),
                            );
                            domain.contains(u, v).then(|| f.surface.value(u, v))
                        })
                    });
                    let points = f
                        .loops
                        .iter()
                        .filter_map(|lp| lp.vertex)
                        .chain(
                            edges
                                .iter()
                                .flat_map(|&e| self.edges[e].samples.iter().copied()),
                        )
                        .chain(grid.into_iter().flatten())
                        .chain(self.face_extreme_points(face, directions, domain));
                    // A point nearer a point inside than any outer face's surface (or box) is
                    // inside, as is one joined to it by a segment that cleanly crosses no outer
                    // face; only the others are classified.
                    let mut inside: Option<(V3, f64)> = None;
                    for p in points {
                        if let Some((q, room)) = inside {
                            if geom::dist(q, p) < room {
                                continue;
                            }
                            if around.joined(q, p) {
                                inside = Some((p, clearance(p)));
                                continue;
                            }
                        }
                        match around.classify(p) {
                            State::Out => return true,
                            State::In => inside = Some((p, clearance(p))),
                            _ => {}
                        }
                    }
                    false
                })
            })
    }

    /// Signed volume and area of closed, oriented shells. An outer shell has positive
    /// volume; a solid's inward-facing void shell has negative volume. The reference point
    /// follows these faces so the integral remains stable under rigid motion.
    ///
    /// The faces' fluxes are closed by the strips between each face's copy of an edge and the
    /// edge's 3D curve where the shell can be closed ([`Part::shell_closure`], #670), so that
    /// the volume does not depend on that point. `None` where they leave the shell open.
    pub fn shell_mass(&self, faces: &[usize]) -> Option<(f64, f64)> {
        self.shell_mass_open_ok(faces)
            .filter(|_| !self.left_open(faces))
    }

    /// [`Part::shell_mass`] even where the shell is left open, like
    /// [`Part::solid_mass_open_ok`].
    #[doc(hidden)]
    pub fn shell_mass_open_ok(&self, faces: &[usize]) -> Option<(f64, f64)> {
        let mass = self.shell_gauge(faces)?;
        (!faces.iter().any(|&f| self.withheld(f))).then_some(mass)
    }

    /// Whether the solid's faces look outwards, by the sign of a volume that may itself be refused.
    #[doc(hidden)]
    pub fn solid_looks_outward(&self, solid: usize) -> bool {
        self.solid_mass_for_key(solid).is_some_and(|(v, _)| v > 0.0)
    }

    /// A solid's volume and area to tell it from others by. They can be wrong where
    /// [`Part::solid_mass`] refuses: never publish them as measurements.
    #[doc(hidden)]
    pub fn solid_mass_for_key(&self, solid: usize) -> Option<(f64, f64)> {
        self.shell_gauge(&self.solids[solid].faces)
            .filter(|&(v, a)| !self.volume_refused(solid, v, a))
    }

    /// A shell's signed volume to tell which way it looks and which shell is the largest. It can
    /// be wrong where [`Part::shell_mass`] refuses: never publish it.
    #[doc(hidden)]
    pub fn shell_volume_unpublished(&self, faces: &[usize]) -> Option<f64> {
        self.shell_gauge(faces).map(|(volume, _)| volume)
    }

    /// [`Part::shell_mass`] whatever its faces' masses are refused for, but the side net: the
    /// repair of a void's orientation needs only the sign. A face whose walk is not believed
    /// keeps its raw terms here, and leaves the shell without strips.
    pub(crate) fn shell_gauge(&self, faces: &[usize]) -> Option<(f64, f64)> {
        if self.offset_gap(faces) {
            return None;
        }
        let (volume, area) = self.shell_mass_by(faces, |face| {
            let terms = self.raw_face_terms(face)?;
            (!self.net_refused(face)).then_some(terms)
        })?;
        let Some(closure) = self.shell_closure(faces) else {
            return Some((volume, area));
        };
        let centre = self.vertex_use_mean(faces);
        let flux = crate::py::fsum(
            closure
                .iter()
                .map(|&(sign, strip)| sign * strip.flux(centre)),
        );
        Some((volume + flux / 3.0, area))
    }

    /// [`Part::solid_mass`] before the side net: the orientation repairs read the signed
    /// volume of the senses they are testing, which the net would refuse.
    pub(crate) fn raw_solid_mass(&self, solid: usize) -> Option<(f64, f64)> {
        self.shell_mass_by(&self.solids[solid].faces, |face| self.raw_face_terms(face))
    }

    /// [`Part::shell_mass`] before the side net, like [`Part::raw_solid_mass`].
    pub(crate) fn shell_mass_by_raw(&self, faces: &[usize]) -> Option<(f64, f64)> {
        self.shell_mass_by(faces, |face| self.raw_face_terms(face))
    }

    fn shell_mass_by(
        &self,
        faces: &[usize],
        terms: impl Fn(usize) -> Option<[f64; 5]>,
    ) -> Option<(f64, f64)> {
        let centre = self.vertex_use_mean(faces);
        let (mut flux, mut area) = (0.0, 0.0);
        for &face in faces {
            let [a, f, nx, ny, nz] = terms(face)?;
            let f = f - geom::dot(centre, [nx, ny, nz]);
            area += a;
            flux += if self.faces[face].reversed { -f } else { f };
        }
        Some((flux / 3.0, area))
    }

    /// The mean of the shell's vertex uses (OpenCascade's `roughBaryCenter`).
    fn vertex_use_mean(&self, faces: &[usize]) -> V3 {
        let mut centre = [0.0; 3];
        let mut uses = 0usize;
        for &face in faces {
            for lp in &self.faces[face].loops {
                // TopExp_Explorer meets each edge's two vertices at each use, and a vertex loop
                // as the two ends of the degenerate edge OpenCascade makes of it.
                let points = lp
                    .edges
                    .iter()
                    .flat_map(|&(e, _)| [self.edges[e].start, self.edges[e].end])
                    .chain(lp.vertex.into_iter().flat_map(|p| [p, p]));
                for p in points {
                    centre = geom::add(centre, p);
                    uses += 1;
                }
            }
        }
        geom::scale(centre, 1.0 / uses.max(1) as f64)
    }

    /// The face's area and the flux of the position vector through it along the surface's
    /// natural normal.
    pub fn face_mass(&self, face: usize) -> Option<[f64; 2]> {
        self.face_terms(face).map(|m| [m[0], m[1]])
    }

    /// Did a proven hole overlap withhold this face's public mass? A projected
    /// candidate alone may be a material island. Consult the published attempt.
    #[doc(hidden)]
    pub fn face_has_hole_overlap(&self, face: usize) -> bool {
        if self.boundary_policy == BoundaryPolicy::Recognition {
            return self.overlap_refusals.binary_search(&face).is_ok();
        }
        let fc = &self.faces[face];
        if fc.loops.len() < 2 || !matches!(fc.surface, Surface::Plane { .. }) {
            return false;
        }
        let cache = &self.cache[face];
        *cache.overlap.get_or_init(|| {
            if self.raw_face_terms(face).is_none() {
                return false;
            }
            let Some((outer, holes)) = cache.sides.get().and_then(|r| r.holes.as_deref()) else {
                return false;
            };
            let boundary = self.measured_boundary(face);
            let proof = if holes.len() + 1 == fc.loops.len() {
                self.candidate_overlap(face, boundary)
            } else {
                self.planar_overlap(face, boundary, *outer, holes)
            };
            proof == Some(true)
        })
    }

    fn overlap_refused(&self, face: usize) -> bool {
        self.boundary_policy == BoundaryPolicy::Master && self.face_has_hole_overlap(face)
    }

    /// [`Part::face_terms`] but for a hole overlap, which withholds only what is published.
    pub(crate) fn net_face_terms(&self, face: usize) -> Option<[f64; 5]> {
        let terms = self.raw_face_terms(face)?;
        (!self.mass_refused(face)).then_some(terms)
    }

    /// The face's area, the flux of the position vector through it and its area vector ∬ n dA,
    /// along the surface's natural normal; `None` where they are [`Part::withheld`].
    fn face_terms(&self, face: usize) -> Option<[f64; 5]> {
        let terms = self.raw_face_terms(face)?;
        (!self.withheld(face)).then_some(terms)
    }

    /// Whether nothing measured on the face is to be published: the one gate for every public
    /// mass, moment, centroid and inertia. What is read inside goes through
    /// [`Part::net_face_terms`], which a hole overlap does not stop, or for the orientation
    /// repairs through the raw terms and [`Part::shell_gauge`]. Asked, like
    /// [`Part::mass_refused`], only once the face's mass is published.
    fn withheld(&self, face: usize) -> bool {
        self.mass_refused(face) || self.overlap_refused(face)
    }

    /// [`Part::face_terms`] as integrated, before the side net: for the integrations and the
    /// net itself.
    fn raw_face_terms(&self, face: usize) -> Option<[f64; 5]> {
        if self.integration_refused(face) {
            return None;
        }
        self.ensure_file_integrals(face);
        self.cache[face]
            .mass
            .get_or_init(|| {
                self.publish_face_mass(face, || {
                    if matches!(self.faces[face].surface, Surface::Sphere { .. }) {
                        return self.spherical_mass(face);
                    }
                    self.preferred_face_mass(face)
                        .unwrap_or_else(|| self.projected_face_mass(face))
                })
            })
            .terms
    }

    // Coincident ends or zero signed area alone do not prove a point.
    fn point_loop(&self, lp: &crate::brep::Loop, trim: Option<&DeclaredBoundary>) -> bool {
        let Some(&(first, _)) = lp.edges.first() else {
            return lp.vertex.is_some();
        };
        let p = self.edges[first].start;
        lp.edges.iter().all(|&(e, _)| {
            let edge = &self.edges[e];
            if edge.start != p || edge.end != p || trim.is_some_and(|b| b.edges.contains_key(&e)) {
                return false;
            }
            match &edge.curve {
                Curve::Line { .. } => true,
                Curve::Nurbs(c) => c.control_points().iter().all(|&q| q == p),
                _ => false,
            }
        })
    }

    /// The face's mass as `integrate` publishes it, keeping the directions its loops took
    /// for the side net ([`Part::net_refusal`]).
    fn publish_face_mass(&self, face: usize, integrate: impl FnOnce() -> FaceMass) -> FaceMass {
        let fc = &self.faces[face];
        if matches!(fc.surface, Surface::Plane { .. })
            && !fc.loops.is_empty()
            && fc.loops.iter().all(|lp| self.point_loop(lp, None))
            && self.declared_boundary(face).is_none()
        {
            return FaceMass::legacy(Some([0.; 5]));
        }
        // Both standalone and shared moment queries finish all ordinary mass
        // attempts here. Only a refusal can select the rectangle fallback.
        let (mass, recorded) = net::recording(face, || {
            let spline = fc.surface.chart().is_some();
            let (mut mass, [area, flux], loose) = witnessed(spline, || watch_feet(integrate));
            mass.refused = mass.terms.is_some_and(|terms| {
                let strayed = fc.surface.chart().is_some_and(|s| {
                    let within = area <= STRAY_AREA * terms[0]
                        && flux <= STRAY_FLUX * terms[0] * control_size(s);
                    // (No number is no evidence for the walk.)
                    !within
                });
                strayed
                    || spline
                        && fc.loops.len() == 1
                        && !self.measured_on_file_curves(face, mass.method)
                        && self
                            .strays_from_its_edges(face, terms, &[1.])
                            .is_some_and(|off| !self.is_loosely_edged(face, off, &loose))
            });
            // The whole patch (always of one loop) has no feet to doubt, but its edges judge it
            // too, even where the file gives every edge's curve.
            if (mass.terms.is_none() || mass.refused)
                && !work_exhausted()
                && let Some((region, dir)) = self
                    .fallback_patch_direction(face)
                    .map(|dir| (Rectangle::FullPatch, dir))
                    .or_else(|| {
                        self.meridian_sector(face)
                            .map(|(bounds, dir)| (Rectangle::MeridianSector(bounds), dir))
                    })
                && let Some(terms) = region
                    .integrate(&self.faces[face].surface, mass_density)
                    .and_then(valid_mass)
            {
                let refused = self.belies_its_edges(face, terms, &[1.]);
                if mass.terms.is_none() || !refused {
                    net::restart_directions(face);
                    net::record_direction(face, 0, dir);
                    return FaceMass {
                        terms: Some(terms),
                        method: BoundaryMethod::Rectangle(region),
                        refused,
                    };
                }
            }
            mass
        });
        let _ = self.cache[face].sides.set(recorded);
        mass
    }

    /// Whether a face was measured on curves the file gives in its own surface, for every edge.
    /// No foot was searched for there, and they may bound a sliver far narrower than the edges
    /// lie off the surface. A curve given in a neighbour's surface needs feet on this one.
    fn measured_on_file_curves(&self, face: usize, method: BoundaryMethod) -> bool {
        matches!(
            method,
            BoundaryMethod::Declared | BoundaryMethod::CertifiedPatch
        ) && self.declared_boundary(face).is_some_and(|boundary| {
            let mut edges = self.faces[face].loops.iter().flat_map(|lp| &lp.edges);
            edges.all(|(e, _)| boundary.edges.get(e).is_some_and(|t| !t.is_transferred()))
        })
    }

    /// Whether the face's integral, though finite, is published nowhere: the side net refuses
    /// it, or its walk is not believed (#815). The raw terms stay, for the orientation repairs
    /// need a signed volume. Never to be asked, nor [`Part::net_refused`], from inside a face's
    /// integration: the loops' readings integrate other faces, and would wait on this one.
    pub(super) fn mass_refused(&self, face: usize) -> bool {
        self.net_refused(face)
            || *self.cache[face].belied.get_or_init(|| {
                let Some(terms) = self.raw_face_terms(face) else {
                    return false;
                };
                let Some(mass) = self.cache[face].mass.get() else {
                    return false;
                };
                // One loop is judged as it is published ([`Self::publish_face_mass`]).
                if mass.refused || self.faces[face].loops.len() < 2 {
                    return mass.refused;
                }
                // A hole's bound may be written the wrong way round and its area still be
                // right: each loop is turned as the shell reads it, from the edges it shares,
                // not from the feet under test. (But a set of loops with a seamed closed face
                // among them is turned as a whole by that face's own walk: of no matter
                // within the set, as the whole wire is taken either way round.) Where the
                // shell cannot say, as of two loops sharing one rim, one of them reversed, the
                // edges do not judge the face.
                let sides: Option<Vec<f64>> = self.loop_readings()[face]
                    .iter()
                    .map(|reading| match reading {
                        net::LoopReading::AsWritten => Some(1.),
                        net::LoopReading::Reversed => Some(-1.),
                        net::LoopReading::Ambiguous => None,
                    })
                    .collect();
                sides.is_some_and(|sides| {
                    !self.measured_on_file_curves(face, mass.method)
                        && self.belies_its_edges(face, terms, &sides)
                })
            })
    }

    /// Whether a spline face's integral cannot be of the surface its edges bound (#815). By
    /// Stokes' theorem its area vector ∬ n dA is ½∮ C × dC over the edges themselves, whatever
    /// part of the surface their feet were found on; and it is no longer than the area. A walk
    /// that ran out and back on one leg of a sheet bent like a hairpin leaves next to no area,
    /// far less than its edges bound, where the legs are of one length. Edges may lie off their
    /// surface, and need not close the wire: a coarse test, on what the feet cannot show. Legs of
    /// different lengths pass it: their edges bound no more than the walk measured
    /// ([`Self::witness`] is for those). `sides` turns each loop; the whole wire is taken either
    /// way round, for a file may list a loop against its face.
    fn belies_its_edges(&self, face: usize, terms: [f64; 5], sides: &[f64]) -> bool {
        self.strays_from_its_edges(face, terms, sides).is_some()
    }

    /// How far (mm²) the area vector is off its edges', where that is too far.
    fn strays_from_its_edges(
        &self,
        face: usize,
        [area, _, x, y, z]: [f64; 5],
        sides: &[f64],
    ) -> Option<f64> {
        self.faces[face].surface.chart()?;
        // 1e-7 mm where the file states none.
        let precision = self.file_uncertainty().unwrap_or(1e-7);
        // On a sliver as narrow as the edges are loose the vector says nothing: a square of
        // that size, however loosely the file states it.
        let limit = (BELIED * area).max((precision * precision).min(1e-6));
        let wire = self.edge_area_vector(face, sides, 0.1 * limit)?;
        // A wire with a gap in it bounds no one area.
        if wire.open > precision {
            return None;
        }
        let vector = [x, y, z];
        let off = geom::dist(vector, wire.vector).min(geom::norm(geom::add(vector, wire.vector)));
        // A wire that is no number (NaN) says nothing either.
        (off > limit.max(wire.rounding)).then_some(off)
    }

    /// Whether an area vector `off` its edges' is that of a strip as narrow as its edges are loose
    /// (#815), and not of a leg walked twice. The two differ by what lies between the edges and
    /// their feet: at most the feet's misses along the edges, summed here by one node to a panel
    /// and so allowed twice. No foot may miss by more than the file states, nor be in doubt: on a
    /// leg walked by mistake the right one is nearer, or about as near where the edges are loose
    /// themselves. In doubt the edges decide.
    fn is_loosely_edged(&self, face: usize, off: f64, loose: &[LooseFoot]) -> bool {
        let surface = &self.faces[face].surface;
        let allowed = self.file_uncertainty().unwrap_or(1e-7);
        let between: f64 = loose.iter().map(|at| at.miss * at.run).sum();
        off <= 2. * between
            && loose.iter().all(|at| at.miss <= allowed)
            && !loose.iter().any(|at| has_another_foot(surface, at))
    }

    /// ½∮ C × dC over a face's edges, each loop turned by its `sides` and closed straight across
    /// from edge to edge; `None` where a panel's error stays above `floor` (mm²).
    fn edge_area_vector(&self, face: usize, sides: &[f64], floor: f64) -> Option<WireArea> {
        let origin = self.face_mass_origin(face)?;
        let (mut vector, mut open, mut length) = ([0.0; 3], 0.0f64, 0.0);
        let reach = Cell::new(0.0f64);
        for (lp, &side) in self.faces[face].loops.iter().zip(sides) {
            let mut ends = Vec::with_capacity(lp.edges.len());
            for &(e, forward) in &lp.edges {
                let ed = &self.edges[e];
                let (t0, t1) =
                    edge_interval(&ed.curve, ed.start, ed.end, ed.same_sense, ed.is_closed());
                // A rim whose curve just misses closing on its one vertex has no interval of its
                // own: the wire would lack all it bounds.
                if t0 == t1 {
                    return None;
                }
                let knots = match &ed.curve {
                    Curve::Nurbs(c) => knots_on_interval(c.breaks(), ed.curve.period(), t0, t1)?,
                    _ => Vec::new(),
                };
                let at = |t: f64| {
                    let p = ed.curve.value(t);
                    reach.set(p.into_iter().map(f64::abs).fold(reach.get(), f64::max));
                    geom::sub(p, origin)
                };
                let mut panel = |(): (), a: f64, b: f64, _: bool| {
                    let (half, centre) = (0.5 * (b - a), 0.5 * (b + a));
                    let (mut sum, mut gauss) = ([0.0; 4], [0.0; 4]);
                    for &(x, wk, wg) in kronrod_nodes() {
                        let t = centre + half * x;
                        let d = ed.curve.derivative(t);
                        let [x, y, z] = geom::cross(at(t), d).map(|c| 0.5 * c);
                        for (k, y) in [x, y, z, geom::norm(d)].into_iter().enumerate() {
                            sum[k] += wk * half * y;
                            gauss[k] += wg * half * y;
                        }
                    }
                    let error = (0..3)
                        .map(|k| (sum[k] - gauss[k]).abs())
                        .fold(0.0, f64::max);
                    Some(((sum, error, 0.0, ()), None))
                };
                let ([x, y, z, run], excess, ..) =
                    adaptive(&cuts(t0, t1, 1, &knots)?, (), Some(floor), true, &mut panel)?;
                if excess > floor {
                    return None;
                }
                let turned = if forward { side } else { -side };
                vector = geom::add(vector, geom::scale([x, y, z], turned));
                length += run.abs();
                let (a, b) = (at(t0), at(t1));
                ends.push(if forward { (a, b) } else { (b, a) });
            }
            for (k, &(_, from)) in ends.iter().enumerate() {
                let to = ends[(k + 1) % ends.len()].0;
                open = open.max(geom::dist(from, to));
                vector = geom::add(vector, geom::scale(geom::cross(from, to), 0.5 * side));
            }
        }
        Some(WireArea {
            vector,
            open,
            rounding: f64::EPSILON * reach.get() * length,
        })
    }

    /// Another foot of an edge's point (with the edge's velocity there), and how it moves, where
    /// the walk's own foot `q` misses it (#815). A seeded search may settle up to 0.05 mm away,
    /// on another leg of a sheet bent closer than that, while a point of the surface lies on
    /// the edge ([`on_edge`]), or within the file's own uncertainty where the walk's does not.
    /// It never enters an area: [`Self::boundary_integral`] sums, without signs, how much more
    /// or less the walk's nodes would add by it, one node to a panel. A wrong stretch between
    /// two such nodes is not seen.
    fn witness(
        &self,
        surface: &Surface,
        spans: (f64, f64),
        precision: f64,
        (point, tangent): (V3, V3),
        (q, miss): ((f64, f64), f64),
    ) -> Option<((f64, f64), (f64, f64))> {
        let chart = surface.chart()?;
        if miss <= precision {
            return None;
        }
        let on = |tolerance| on_edge(surface, spans, point, q, tolerance);
        let mut other = on(stall_tolerance(chart.control_bounds()));
        if other == q {
            other = on(self.file_uncertainty().unwrap_or(1e-7));
        }
        if other == q {
            return None;
        }
        let velocity = uv_velocity(surface, spans, other.0, other.1, point, tangent);
        Some((other, velocity))
    }

    fn face_mass_origin(&self, face: usize) -> Option<V3> {
        self.faces[face].loops.iter().find_map(|lp| {
            lp.vertex
                .or_else(|| lp.edges.first().map(|&(e, _)| self.edges[e].start))
        })
    }

    fn preferred_face_mass(&self, face: usize) -> Option<FaceMass> {
        let boundary = self.declared_boundary(face)?;
        #[cfg(test)]
        MASTER_INTEGRATIONS.with(|calls| calls.set(calls.get() + 1));
        if let Some(terms) = self
            .integrate_preferred_face(face, mass_density, Components::Prefix(5), true, None)
            .and_then(valid_mass)
        {
            return Some(FaceMass {
                terms: Some(terms),
                method: BoundaryMethod::CertifiedPatch,
                refused: false,
            });
        }
        // Translating the part adds a constant multiple of its area vector to
        // the position flux. Integrate about a boundary vertex so a change of
        // placement cannot dominate the error test for the selected trim.
        let origin = self.face_mass_origin(face)?;
        let terms = self
            .integrate_boundary(
                face,
                Some(boundary),
                None,
                |p, su, sv| mass_density(geom::sub(p, origin), su, sv),
                IntegralRule {
                    components: Components::Prefix(5),
                    observe_mass: None,
                },
                &mut None,
                true,
            )
            .and_then(|mut terms| {
                terms[1] += geom::dot(origin, [terms[2], terms[3], terms[4]]);
                valid_mass(terms)
            });
        // Once the selected trim requires cell integration, a numerical
        // refusal cannot authorize a different projected boundary.
        if terms.is_none() {
            self.trim_grid(face, Some(boundary), false)?;
        }
        Some(FaceMass {
            terms,
            method: BoundaryMethod::Declared,
            refused: false,
        })
    }

    /// Use the accepted mass boundary for higher moments, regardless of query order.
    pub(super) fn measured_boundary(&self, face: usize) -> Option<&DeclaredBoundary> {
        self.raw_face_terms(face)?;
        (self.cache[face].mass.get()?.method != BoundaryMethod::Projected)
            .then(|| self.declared_boundary(face))
            .flatten()
    }

    /// Length of the boundary accepted for mass, excluding seams and poles.
    /// `spatial_length` supplies the exact 3D edge path for unselected edges.
    #[doc(hidden)]
    pub fn measured_boundary_length(
        &self,
        face: usize,
        spatial_length: impl Fn(usize) -> f64,
    ) -> Option<f64> {
        self.face_terms(face)?;
        let boundary = self.measured_boundary(face);
        let surface = &self.faces[face].surface;
        let mut uses = std::collections::BTreeMap::<usize, usize>::new();
        for &(edge, _) in self.faces[face].loops.iter().flat_map(|lp| &lp.edges) {
            *uses.entry(edge).or_default() += 1;
        }
        let lengths = uses
            .into_iter()
            .filter(|&(_, count)| count == 1)
            .map(
                |(edge, _)| match boundary.and_then(|b| b.edges.get(&edge)) {
                    Some(trim) => trim.length(surface),
                    None => Some(spatial_length(edge)),
                },
            )
            .collect::<Option<Vec<_>>>()?;
        Some(crate::py::fsum(lengths))
    }

    fn projected_face_mass(&self, face: usize) -> FaceMass {
        let density = mass_density;
        let rule = IntegralRule {
            components: Components::Prefix(5),
            observe_mass: None,
        };
        FaceMass::legacy(
            self.integrate_face_legacy(face, density, rule, &mut None, true)
                .and_then(valid_mass),
        )
    }

    /// Share the cold coarse pass, but choose and publish canonical mass and its
    /// boundary under one OnceLock before any moment result can escape.
    fn moment_integral<const N: usize, const M: usize>(
        &self,
        face: usize,
        mass: [usize; 5],
        remember: bool,
        f: impl Fn(V3, V3, V3) -> [f64; N],
    ) -> Option<[f64; M]> {
        if self.integration_refused(face) {
            return None;
        }
        self.ensure_file_integrals(face);
        let mut shared = None;
        let mut attempted = false;
        let choice = self.cache[face].mass.get_or_init(|| {
            self.publish_face_mass(face, || {
                if let Some(master) = self.preferred_face_mass(face) {
                    return master;
                }
                attempted = true;
                let mut observed = None;
                let stalled = STALLED_FOOT.get();
                shared = self.integrate_face_legacy(
                    face,
                    &f,
                    IntegralRule {
                        components: Components::Prefix(M),
                        observe_mass: Some(mass),
                    },
                    &mut observed,
                    remember,
                );
                // Extra fields can fail before the projected canonical mass is known, or have
                // the cheaper form rejected where the mass alone would accept it: then the
                // mass is measured alone, as when it is asked first, or as far as that is not done.
                // Nor does a foot that stalled for the extra fields tell on it.
                match observed {
                    Some(mass) if !trial_rejected() => {
                        STALLED_FOOT.set(stalled || stalled_for_mass());
                        mass
                    }
                    observed => {
                        STALLED_FOOT.set(stalled);
                        match observed.filter(|_| !mass_is_apart()) {
                            Some(seen) => self.mass_seen_or_by_trial(face, seen),
                            None => self.projected_face_mass(face),
                        }
                    }
                }
            })
        });
        choice.terms?;
        let asked = |y: [f64; N]| std::array::from_fn(|k| y[k]);
        let components = Components::Prefix(M);
        if choice.method == BoundaryMethod::CertifiedPatch
            && let Some(sum) =
                refuse_on_stall(|| self.integrate_preferred_face(face, &f, components, false, None))
        {
            return Some(asked(sum));
        }
        if attempted && !matches!(choice.method, BoundaryMethod::Rectangle(_)) {
            return shared.map(asked);
        }
        let boundary = if matches!(
            choice.method,
            BoundaryMethod::Declared | BoundaryMethod::CertifiedPatch
        ) {
            Some(self.declared_boundary(face)?)
        } else {
            None
        };
        let rule = IntegralRule {
            components,
            observe_mass: None,
        };
        // Over every component, the mass's too, as where the mass is not known yet: the cheaper
        // inner form is taken or left by a check on all it integrates. Over the moments alone it
        // was left where the mass had taken it, and a hairpin's leg was lost.
        self.integrate_boundary(face, boundary, None, f, rule, &mut None, remember)
            .map(asked)
    }

    /// The mass measured alone, where the full form has just seen it among a face's moments after
    /// their trials in the cheaper form were rejected. Alone it has trials of its own. If those are
    /// rejected too, the full form would follow, and find what was `seen`, bit for bit:
    /// - its first pass has one rule per panel, on cuts that only the edge and its feet set;
    /// - the second, where one is needed, is refined for the mass's five components alone, by their
    ///   own error and floor, with the moments carried along. The moments' own refinement is a
    ///   third pass, begun when the mass is done;
    /// - an inner integral is split by the area density alone;
    /// - each component is summed by itself, in the same order.
    ///
    /// So are the witness, the walks and the loops' directions, which are kept until the mass is done.
    /// Nor is a mass refused there found alone: the measurement about a vertex of the face, which
    /// follows, is the mass's own in both.
    ///
    /// Whoever lets the moments change what the mass is measured by must set the pass apart
    /// ([`set_mass_apart`]); the mass is then measured alone, and does not come here. So it is where
    /// - the moments' finer trial was accepted: there was no full form;
    /// - the outer loop is measured by cells, which are split for the moments too;
    /// - the face, far from the origin, was measured again about its vertex, and the moments after;
    /// - the area seen is none, for alone that is not measured again;
    /// - a foot stalled before the pass, which it may do only once.
    fn mass_seen_or_by_trial(&self, face: usize, seen: FaceMass) -> FaceMass {
        let walk = WITNESS.with_borrow_mut(|now| {
            let on = now.as_ref().is_some_and(|now| now.on);
            now.replace(Witness {
                on,
                ..Witness::default()
            })
        });
        let sides = net::replace_recorded(face, net::Recorded::default());
        let place = (face, None, None);
        let rule = IntegralRule {
            components: Components::Prefix(5),
            observe_mass: None,
        };
        let trial = || self.cheaper_trials(place, &mass_density, rule, &mut None, true);
        let (trial, stalled) = track_feet(trial);
        let mass = match trial {
            Some(terms) => FaceMass::legacy(valid_mass(terms)),
            // (Out of budget the trial is not rejected, and the face is to have no mass.)
            None if work_exhausted() => self.projected_face_mass(face),
            None => {
                WITNESS.set(walk);
                net::replace_recorded(face, sides);
                STALLED_FOOT.set(STALLED_FOOT.get() || stalled_for_mass());
                #[cfg(test)]
                tests::TAKEN.set(tests::TAKEN.get() + 1);
                seen
            }
        };
        // (A foot that stalled in the mass's own trial refuses it in whichever form.)
        STALLED_FOOT.set(STALLED_FOOT.get() || stalled);
        mass
    }

    /// Whether a face's moments are of the area its mass is (#815). A moment integral's own walk
    /// of a spline face is refined for other components than the mass's. It is walked again after
    /// the mass, unwatched, and can lose a stretch the mass's walk did not: 1.2e-5 of a fin 0.02 mm
    /// thick, its moments with it. Its area and area vector, a group's first components, must be
    /// the mass's to [`STRAY_AREA`] of the area; a group carried to a moved copy brings them along.
    /// Only what a walk is refined for is compared: one that is not has the area wrong at a tight
    /// bend, 2.9e-3 of a sound fold, for the root in its density. Moments that fail are published
    /// nowhere, but are measured. Recognition's view of a part does not ask: it reads whether a
    /// face has moments at all, not them.
    fn fits_mass(&self, face: usize, group: &[f64; 26]) -> bool {
        let Some([area, _, x, y, z]) = self.cache[face].mass.get().and_then(|mass| mass.terms)
        else {
            // (Only a face without a walk of its own.)
            return true;
        };
        self.keeps(face, area, group[0] - area)
            && self.keeps(
                face,
                area,
                geom::dist([group[1], group[2], group[3]], [x, y, z]),
            )
    }

    /// The face's moments for the volume's, where they are of the area its mass is.
    fn sound_centre(&self, face: usize) -> Option<[f64; 26]> {
        let centre = self.face_raw_moments(face).centre?;
        self.fits_mass(face, &centre).then_some(centre)
    }

    /// Whether the face's moments for the volume's are there, but of another area than its mass.
    fn centre_in_doubt(&self, face: usize) -> bool {
        self.faces[face].surface.chart().is_some()
            && self
                .face_raw_moments(face)
                .centre
                .is_some_and(|centre| !self.fits_mass(face, &centre))
    }

    fn keeps_area(&self, face: usize, mass: Option<[f64; 5]>, own: f64) -> bool {
        let [area, ..] = mass.unwrap_or([f64::NAN; 5]);
        self.keeps(face, area, own - area)
    }

    fn keeps(&self, face: usize, area: f64, stray: f64) -> bool {
        self.faces[face].surface.chart().is_none()
            || self.boundary_policy == BoundaryPolicy::Recognition
            || stray.abs() <= STRAY_AREA * area
    }

    /// [`Self::integrate_boundary_in`] over the projected edges, first by the form of Green's theorem whose inner
    /// integral crosses fewer knot spans where that form is eligible (a face with one very
    /// large B-spline net in u and a few spans in v, #302), then, should it refuse or fail
    /// its own check, by the stock form. Only a completed, checked result of the cheaper form
    /// is returned. A face whose one rule per knot span fails the check is tried once more
    /// with each span cut into [`REFINED_PANELS`] (its area density is a high-degree
    /// polynomial in v, which one 16-point rule does not resolve), against the same check. A
    /// face both refuse is remembered in the face's cache when `remember` (the integrand is
    /// fixed by the face and the rule: not one that depends on a caller's argument), keyed by
    /// its width and whether mass is observed, so no later like integration repeats the trials.
    fn integrate_face_legacy<const N: usize>(
        &self,
        face: usize,
        f: impl Fn(V3, V3, V3) -> [f64; N],
        rule: IntegralRule,
        observed: &mut Option<FaceMass>,
        remember: bool,
    ) -> Option<[f64; N]> {
        self.integrate_boundary(face, None, None, f, rule, observed, remember)
    }

    /// [`Self::integrate_face_legacy`] over `boundary` (the file's selected trim, or the 3D
    /// edges' foot points when `None`), evaluating `local_surface` in place of the face's own
    /// carrier where given. A remembered refusal is keyed by the boundary choice too: the
    /// selected trim and the projected edges are different loops, so one's refused trial says
    /// nothing about the other's.
    #[allow(clippy::too_many_arguments)]
    fn integrate_boundary<const N: usize>(
        &self,
        face: usize,
        boundary: Option<&DeclaredBoundary>,
        local_surface: Option<&Surface>,
        f: impl Fn(V3, V3, V3) -> [f64; N],
        rule: IntegralRule,
        observed: &mut Option<FaceMass>,
        remember: bool,
    ) -> Option<[f64; N]> {
        refuse_on_stall(|| {
            self.integrate_boundary_watched(
                face,
                boundary,
                local_surface,
                f,
                rule,
                observed,
                remember,
            )
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn integrate_boundary_watched<const N: usize>(
        &self,
        face: usize,
        boundary: Option<&DeclaredBoundary>,
        local_surface: Option<&Surface>,
        f: impl Fn(V3, V3, V3) -> [f64; N],
        rule: IntegralRule,
        observed: &mut Option<FaceMass>,
        remember: bool,
    ) -> Option<[f64; N]> {
        restart_walk();
        // A moment query can arrive first, or request a translated carrier.
        // Reuse a proven point boundary or rectangle selected by canonical mass.
        if let Some(mass) = self.cache[face].mass.get() {
            if mass.terms == Some([0.; 5]) {
                return Some([0.; N]);
            }
            if let BoundaryMethod::Rectangle(region) = mass.method {
                return region.integrate(local_surface.unwrap_or(&self.faces[face].surface), f);
            }
        }
        if let Some(surface) = self.closed_spline(face) {
            net::record_geometric(face);
            let sheet = self.circular_sheet(face, surface);
            let surface = match local_surface {
                Some(Surface::Freeform { surface, .. }) => surface,
                _ => surface,
            };
            return closed::integrate_spline(surface, sheet, f, rule.components);
        }
        if boundary.is_none()
            && let Some((range, dir)) = self.spline_cap(face)
            && let Surface::Freeform { surface, .. } =
                local_surface.unwrap_or(&self.faces[face].surface)
        {
            net::restart_directions(face);
            net::record_direction(face, 0, dir);
            return closed::integrate_spline(surface, Some(range), f, rule.components);
        }
        if let Some(range) = self.spindle_sweep(face, boundary) {
            net::record_geometric(face);
            return closed::integrate_spindle(
                local_surface.unwrap_or(&self.faces[face].surface),
                range,
                f,
                rule.components,
            );
        }
        if self.faces[face].loops.len() == 1
            && let Some(dir) = self.patch_direction(face, 0, boundary, None)
        {
            net::restart_directions(face);
            net::record_direction(face, 0, dir);
            return patch::integrate(local_surface.unwrap_or(&self.faces[face].surface), f);
        }
        if self.faces[face].loops.len() == 1
            && boundary.is_none()
            && let Some((strip, dir)) = self.seam_patch(face, local_surface)
        {
            net::restart_directions(face);
            net::record_direction(face, 0, dir);
            return patch::integrate(&strip, f);
        }
        if let Some(grid) = self.trim_grid(face, boundary, false) {
            return grid.integrate(self, face, boundary, None, local_surface, &f);
        }
        // A foot that stalls in a rejected trial tells on what is asked for here, but not on the mass
        // seen in the full form. One that stalled before may do so only once.
        #[cfg(test)]
        if tests::STALLS_BEFORE.take() {
            STALLED_FOOT.set(true);
        }
        let before = STALLED_FOOT.get();
        let place = (face, boundary, local_surface);
        if let Some(sum) = self.cheaper_trials(place, &f, rule, observed, remember) {
            return Some(sum);
        }
        let in_trial = STALLED_FOOT.replace(before);
        if before {
            set_mass_apart();
        }
        let split_failed = std::cell::Cell::new(false);
        let stock = self.integrate_boundary_from(
            (face, boundary, local_surface),
            Projection::Stock(&split_failed),
            &f,
            rule,
            observed,
            None,
        );
        STALLED_FOOT.set(in_trial || STALLED_FOOT.get());
        if stock.is_some() || boundary.is_some() || local_surface.is_some() {
            return stock;
        }
        // Projected edges far from the origin (#616): a world point on an edge carries round-off
        // of its coordinates' size, so foot points of a small face 1.85e5 mm out scatter by
        // ~3e-11 in u, and the Kronrod-Gauss difference of that noise exceeds the face's 1e-11
        // floor. A refused face is tried once more with its carrier and edges translated to one
        // of its vertices before their points are inverted: the same parameters, without the
        // offset's round-off. A spline's integrand is evaluated about that vertex too. The floor
        // and the checks are unchanged.
        //
        // The stored geometry itself is still perturbed by that round-off δ, so the face is
        // retried only while δ times its perimeter stays below 1e-9 of its area (a narrow face
        // far out stays refused), and a solid with such a face is refused unless δ times its
        // area stays below 1e-9 of its volume ([`Part::solid_volume_refused`]: a thin wall).
        // A mass the stock pass established is never retried, and moments are retried only on
        // a face whose mass was, so no query order sees a different verdict.
        if matches!(observed, Some(FaceMass { terms: Some(_), .. })) {
            return None;
        }
        let computing_mass = self.cache[face].mass.get().is_none();
        if !computing_mass && self.cache[face].recentred.get().is_none() {
            return None;
        }
        let origin = self.face_mass_origin(face)?;
        let round_off = geom::norm(origin) * f64::EPSILON;
        // Beside a fold, the projected edge can have a poorly determined dv even
        // after translation. On a ruled face we can integrate along the ruling
        // and weight by -du instead. Unlike the cheaper trial, this uses the
        // full inner refinement and charges its split errors to the face (#769).
        let retry = |swapped| Projection::Recentred {
            origin,
            swapped,
            refine: split_failed.get(),
        };
        let mut swapped = self.retry_along_ruling(face);
        if computing_mass {
            let integrate = |swapped| {
                self.integrate_boundary_from(
                    (face, None, None),
                    retry(swapped),
                    mass_density,
                    IntegralRule {
                        components: Components::Prefix(5),
                        observe_mass: None,
                    },
                    &mut None,
                    None,
                )
            };
            let mass = integrate(swapped).and_then(valid_mass).or_else(|| {
                if !swapped {
                    return None;
                }
                swapped = false;
                integrate(false).and_then(valid_mass)
            })?;
            let perimeter = self.edge_perimeter(face);
            #[cfg(test)]
            if tests::RETRY_REFUSED.get() {
                return None;
            }
            if !perimeter.is_finite() || round_off * perimeter > 1e-9 * mass[0] {
                return None;
            }
            // For a standalone mass query this is already the requested
            // integral. Only the shared moment query needs the extra fields.
            if N == 5 && rule.observe_mass.is_none() {
                let _ = self.cache[face].recentred.set(round_off);
                return Some(std::array::from_fn(|k| mass[k]));
            }
            set_mass_apart();
        }
        let mut retried = None;
        let trial = if swapped && !computing_mass {
            self.integrate_boundary_from(
                (face, None, None),
                retry(true),
                &f,
                rule,
                &mut retried,
                None,
            )
        } else {
            None
        };
        let result = trial.or_else(|| {
            self.integrate_boundary_from(
                (face, None, None),
                retry(swapped && computing_mass),
                f,
                rule,
                &mut retried,
                None,
            )
        });
        let rescued = matches!(retried, Some(FaceMass { terms: Some(_), .. }));
        if retried.is_some() {
            *observed = retried;
        }
        if computing_mass && (rescued || (result.is_some() && rule.observe_mass.is_none())) {
            let _ = self.cache[face].recentred.set(round_off);
        }
        result
    }

    /// The integral in the cheaper inner form, if one of its trials is accepted. That both were
    /// rejected is remembered if asked for (`remember`), and noted in the publication in progress.
    fn cheaper_trials<const N: usize>(
        &self,
        (face, boundary, local_surface): (usize, Option<&DeclaredBoundary>, Option<&Surface>),
        f: &impl Fn(V3, V3, V3) -> [f64; N],
        rule: IntegralRule,
        observed: &mut Option<FaceMass>,
        remember: bool,
    ) -> Option<[f64; N]> {
        let key = (N, rule.observe_mass.is_some(), boundary.is_some());
        if !self.cheaper_inner_form(face) || remember && self.cache[face].trial_refused(key) {
            return None;
        }
        for split in [1, REFINED_PANELS] {
            #[cfg(test)]
            if tests::STALLS_IN_TRIAL.replace(tests::STALLS_IN_TRIAL.get() - 1) == 1 {
                STALLED_FOOT.set(true);
            }
            let unresolved = std::cell::Cell::new(false);
            let mut trial = None;
            let swapped = self.integrate_boundary_in(
                (face, boundary, local_surface),
                f,
                rule,
                &mut trial,
                Some((&unresolved, split)),
            );
            if swapped.is_some()
                && !unresolved.get()
                && matches!(trial, None | Some(FaceMass { terms: Some(_), .. }))
            {
                *observed = trial;
                // (After a trial that was rejected this is the finer one's, not the full form's.)
                set_mass_apart();
                #[cfg(test)]
                let swapped = swapped.map(|mut y| {
                    if tests::NEGATED_TRIAL.get() && rule.observe_mass.is_none() {
                        y[0] = -y[0];
                    }
                    y
                });
                return swapped;
            }
            WITNESS.with_borrow_mut(|now| {
                if let Some(now) = now {
                    now.rejected = true;
                }
            });
            // Only a panel the half-panel check found unresolved is worth cutting finer.
            if !unresolved.get() {
                break;
            }
        }
        if remember {
            self.cache[face].refuse_trial(key);
        }
        None
    }

    /// An open patch with one loop reaching a nearly singular corner.
    /// Only change primitives where the original integral extends across
    /// the patch, amplifying errors in the projected velocity.
    /// Compare partials over the whole parameter ranges so reparameterising
    /// either axis leaves the choice unchanged. This selects a trial only.
    fn retry_along_ruling(&self, face: usize) -> bool {
        let fc = &self.faces[face];
        let Surface::Freeform { surface: s, .. } = &fc.surface else {
            return false;
        };
        if fc.loops.len() != 1
            || s.degree_v != 1
            || !s
                .weights
                .iter()
                .all(|row| row.len() == 2 && row[0] == row[1])
            || clustered_linear(s.degree_u, &s.knots_u)
            || self.face_closed_spans(face) != (f64::INFINITY, f64::INFINITY)
            || self.face_collapsed_sides(face) != (None, None)
        {
            return false;
        }
        let (u0, u1, v0, v1) = s.domain();
        self.uv_loops(face).is_some_and(|loops| {
            let points = &loops[0].points;
            points.iter().any(|&(u, v)| {
                if (u - points[0].0).abs() < (1. - 1e-4) * (u1 - u0)
                    || (v - v0).min(v1 - v) > 0.01 * (v1 - v0)
                {
                    return false;
                }
                let (_, su, sv) = s.value_and_partials(u, v);
                let a = geom::scale(su, u1 - u0);
                let b = geom::scale(sv, v1 - v0);
                geom::norm(geom::cross(a, b)) <= 1e-5 * geom::dot(a, a).max(geom::dot(b, b))
            })
        })
    }

    /// The length of the face's edges (a seam counted at each use), each as eight chords.
    fn edge_perimeter(&self, face: usize) -> f64 {
        let mut length = 0.0;
        for &(e, _) in self.faces[face].loops.iter().flat_map(|lp| &lp.edges) {
            let ed = &self.edges[e];
            let (t0, t1) =
                edge_interval(&ed.curve, ed.start, ed.end, ed.same_sense, ed.is_closed());
            let at = |k: usize| ed.curve.value(t0 + (t1 - t0) * k as f64 / 8.0);
            length += (0..8).map(|k| geom::dist(at(k), at(k + 1))).sum::<f64>();
        }
        length
    }

    /// Whether the face's inner integral should try running along v. An open, unpinched spline
    /// can have a rational u and affine v or at least [`LARGE_NET_SPANS`] spans in u and eight
    /// times those in v. Keep clustered linear spans on the inside: moving them to
    /// the boundary loses the precision of their local parameter. A cylinder or cone (one panel
    /// along v) whose loops, closed in the lifted parameters, run through at least
    /// [`LARGE_NET_SPANS`] radians of u (a thread's helical edge, which along u costs a panel
    /// per radian at every boundary node).
    fn cheaper_inner_form(&self, face: usize) -> bool {
        let surface = &self.faces[face].surface;
        match surface {
            Surface::Freeform { surface: s, .. } => {
                if surface.periodic() != (false, false) || clustered_linear(s.degree_u, &s.knots_u)
                {
                    return false;
                }
                // Closed in u is allowed (the integrand wraps the lifted parameters across the
                // seam, as the stock form's does); a loop that winds round u never reaches the
                // cheaper form in `integrate_boundary_in`, which runs its own along-v form.
                let (_, sv) = closed_spans(surface);
                if sv.is_finite() || collapsed_sides(surface) != (None, None) {
                    return false;
                }
                // A rational primitive in u can vary too quickly for one
                // Gauss panel per knot span. If the surface is affine in v,
                // take the checked primitive along v so the adaptive outer
                // rule sees the rational variation in u instead.
                if s.degree_v == 1
                    && s.weights
                        .iter()
                        .all(|row| row.len() == 2 && row[0] == row[1])
                    && s.weights.windows(2).any(|rows| rows[0][0] != rows[1][0])
                {
                    return true;
                }
                let nu = breaks(&s.knots_u, s.degree_u).len();
                let nv = breaks(&s.knots_v, s.degree_v).len();
                nu >= LARGE_NET_SPANS && nu >= 8 * nv
            }
            Surface::Cylinder { .. } | Surface::Cone { .. } => {
                let (Some(loops), Some(domain)) = (self.uv_loops(face), self.domain(face)) else {
                    return false;
                };
                let (lo, hi) = domain.v_range();
                if [lo, hi]
                    .into_iter()
                    .any(|v| surface.singular_v(v).is_some())
                {
                    return false;
                }
                let us = loops.iter().flat_map(|l| l.points.iter().map(|p| p.0));
                let (min, max) = us.fold((f64::MAX, f64::MIN), |(a, b), u| (a.min(u), b.max(u)));
                max - min >= LARGE_NET_SPANS as f64
            }
            _ => false,
        }
    }

    fn integrate_boundary_in<const N: usize>(
        &self,
        spec: (usize, Option<&DeclaredBoundary>, Option<&Surface>),
        f: impl Fn(V3, V3, V3) -> [f64; N],
        rule: IntegralRule,
        observed: &mut Option<FaceMass>,
        cheaper: Option<(&std::cell::Cell<bool>, usize)>,
    ) -> Option<[f64; N]> {
        self.integrate_boundary_from(
            spec,
            Projection::Stock(&std::cell::Cell::new(false)),
            f,
            rule,
            observed,
            cheaper,
        )
    }

    /// [`Self::integrate_boundary_in`], inverting the projected edges' points against the
    /// carrier and edges translated to the given origin. The flag requests
    /// the other primitive on a ruled face ([`Self::integrate_boundary`]).
    fn integrate_boundary_from<const N: usize>(
        &self,
        (face, boundary, local_surface): (usize, Option<&DeclaredBoundary>, Option<&Surface>),
        projection: Projection<'_>,
        f: impl Fn(V3, V3, V3) -> [f64; N],
        rule: IntegralRule,
        observed: &mut Option<FaceMass>,
        cheaper: Option<(&std::cell::Cell<bool>, usize)>,
    ) -> Option<[f64; N]> {
        net::restart_directions(face);
        if work_exhausted() {
            return None;
        }
        let fc = &self.faces[face];
        let surface = &fc.surface;
        let (pu, pv) = surface.periodic();
        let uv = self.loops_on(face, boundary)?;
        let domain = self.domain_on(face, boundary)?;
        let (outer, shifts) = self.place_loops(face, boundary)?;
        let spans = closed_spans(surface);
        // On a closed spline, inversion may give a seam vertex the very same
        // parameter at both ends of a loop that goes all the way around.
        // Add increments on the nearest branch, as the face domain does. A
        // local trim that crosses the seam and comes back has zero net turns.
        // A loop's points on a side that collapses to a point (a pole) carry no parameter
        // along it: the loop jumps along the side between its points beside the pole, the
        // short way as elsewhere. Two such jumps of half a turn to round-off (a half-lemon's
        // two meridians, pole to pole, #599) are as short either way, and tipped the count
        // either way on round-off; along a loop's two pole lines they run opposite ways, so they
        // cancel, and the loop is counted without them. Any other loop is counted as it was.
        let ends = collapsed_ends(surface);
        // A line inside the domain that collapses to a point where the face's domain ends there
        // (a revolved profile touching its axis at a knot) serves as a side collapsed to a
        // point does: the inner integral starting from it vanishes along it, so the loop's step
        // along it adds nothing (from elsewhere, that step carried the whole face, and left its
        // panels unresolved at round-off, 561f's face 5).
        let lines = pole_lines(surface);
        let winding = |i: usize, along_u: bool, span: f64, threshold: f64| {
            let lp = &uv[i];
            let pick = |p: &(f64, f64)| if along_u { p.0 } else { p.1 };
            if span.is_finite() {
                // Without its neighbours' word for the loop's sense, no step along a pole is
                // lifted the face's way ([`Self::pole_steps`]), and the walk would cross the
                // pole on an arbitrary parameter.
                if pole_to_pole(surface, spans, &lines, lp, along_u)
                    && self.loop_corroborated(face, i)
                {
                    return false;
                }
                let poles = if along_u { ends.1 } else { ends.0 };
                let on_pole = |p: &(f64, f64)| {
                    let across = if along_u { p.1 } else { p.0 };
                    poles.iter().flatten().any(|&c| (across - c).abs() <= 1e-9)
                };
                let wrap = |step: f64| step - span * (step / span).round();
                let off: Vec<usize> = (0..lp.points.len())
                    .filter(|&i| !on_pole(&lp.points[i]))
                    .collect();
                // Round the loop from one point off the poles to the next, flagging a jump
                // across pole points of half a turn.
                let steps: Vec<(f64, bool)> = (0..off.len())
                    .map(|k| {
                        let (i, j) = (off[k], off[(k + 1) % off.len()]);
                        let step = wrap(pick(&lp.points[j]) - pick(&lp.points[i]));
                        let across = if j > i {
                            j - i > 1
                        } else {
                            i + 1 < lp.points.len() || j > 0
                        };
                        (
                            step,
                            across && (step.abs() - span / 2.).abs() <= 1e-9 * span,
                        )
                    })
                    .collect();
                let travel: f64 = if steps.iter().filter(|s| s.1).count() == 2 {
                    steps.iter().filter(|s| !s.1).map(|s| s.0).sum()
                } else {
                    lp.points
                        .windows(2)
                        .map(|pair| wrap(pick(&pair[1]) - pick(&pair[0])))
                        .sum()
                };
                return travel.abs() > span / 2.;
            }
            // On an open spline the two ends of a loop can be far
            // apart in u only because the shared vertex is a whole
            // collapsed side. Closing along it adds no dv. In particular
            // two meridians through both poles enclose a finite strip,
            // not a turn about either pole.
            if along_u
                && !spans.1.is_finite()
                && let [Some(lo), Some(hi)] = ends.1
                && let (Some(a), Some(b)) = (lp.points.first(), lp.points.last())
                && [lo, hi]
                    .iter()
                    .any(|&v| (a.1 - v).abs() <= 1e-9 && (b.1 - v).abs() <= 1e-9)
                && [lo, hi]
                    .iter()
                    .all(|&v| lp.points.iter().any(|p| (p.1 - v).abs() <= 1e-9))
            {
                return false;
            }
            lp.points
                .first()
                .zip(lp.points.last())
                .is_some_and(|(a, b)| (pick(b) - pick(a)).abs() > threshold)
        };
        let half = |range: (f64, f64)| 0.5 * (range.1 - range.0);
        let along_v = (0..uv.len()).any(|i| {
            if pu {
                uv[i].winds_u
            } else {
                winding(i, true, spans.0, half(domain.u_range()))
            }
        });
        let winds_v = |i: usize| {
            uv[i].winds_v || (spans.1.is_finite() && winding(i, false, spans.1, f64::INFINITY))
        };
        let far_v = if pv { 1.0 } else { half(domain.v_range()) };
        if along_v && (0..uv.len()).any(|i| winding(i, false, spans.1, far_v)) {
            return None;
        }
        // The cheaper form reads no loop that winds round a surface closed in u (its parameters
        // wrap at the seam, so the loop's ends agree whatever it encircles): the stock form
        // decides such a face.
        if cheaper.is_some() && uv.iter().any(|lp| winds_round(lp, spans.0)) {
            return None;
        }
        let (recentre, swapped) = match projection {
            Projection::Stock(_) => (None, false),
            Projection::Recentred {
                origin, swapped, ..
            } => (Some(origin), swapped),
        };
        if swapped && along_v {
            return None;
        }
        let evaluation_surface = local_surface.unwrap_or(surface);
        // The retry far from the origin also evaluates a spline about its own vertex. In
        // world coordinates the partials are small differences of large numbers, and their
        // round-off alone can exceed what the half-panel check allows (#878).
        let translated = match recentre {
            Some(origin) if surface.chart().is_some() => {
                Some((translated_surface(evaluation_surface, origin)?, origin))
            }
            _ => None,
        };
        let evaluation_surface = translated.as_ref().map_or(evaluation_surface, |t| &t.0);
        let f = |p: V3, su: V3, sv: V3| match &translated {
            Some((_, origin)) => f(geom::add(p, *origin), su, sv),
            None => f(p, su, sv),
        };
        // A complete exterior loop can be integrated independently. Keep the
        // original boundary walk, reference and orientation checks for holes.
        let exterior = if fc.loops.len() > 1
            && cheaper.is_none()
            && !along_v
            && spans == (f64::INFINITY, f64::INFINITY)
        {
            if let Some(dir) = self.patch_direction(face, outer, boundary, None) {
                let sum = patch::integrate(evaluation_surface, f)?;
                Some((outer, dir, sum))
            } else {
                None
            }
        } else {
            None
        };
        // Changing the primitive does not change the loop's winding or
        // the swept area used to read its direction.
        let winding_u = along_v;
        let along_v = along_v || swapped;
        let evaluator = match evaluation_surface {
            Surface::Freeform { surface, .. } => Some(std::cell::RefCell::new(
                crate::nurbs::SurfaceEvaluation::for_integral(
                    surface,
                    along_v || cheaper.is_some(),
                ),
            )),
            _ => None,
        };
        let inner_period = if along_v { spans.1 } else { spans.0 };
        let uniform = if boundary.is_none() && cheaper.is_none() && !inner_period.is_finite() {
            uniform_linear_spans(evaluation_surface, along_v)
        } else {
            None
        };
        let uniform_evaluator = uniform
            .as_ref()
            .map(|s| RefCell::new(crate::nurbs::SurfaceEvaluation::new(s)));
        type Evaluator<'a> = Option<RefCell<crate::nurbs::SurfaceEvaluation<'a>>>;
        // On an open patch there is no need to recover the domain and
        // check for wrapping at every inner Gauss node.
        let wrap = spans.0.is_finite() || spans.1.is_finite();
        let charge = || {
            #[cfg(test)]
            INTEGRAND_EVALUATIONS.with(|n| n.set(n.get() + 1));
            spend_work()
        };
        let density = &f;
        let evaluate = |u: f64, v: f64, active: &Evaluator<'_>| {
            charge()?;
            let (u, v) = if wrap {
                wrap_closed(surface, spans, (u, v))
            } else {
                (u, v)
            };
            let ((p, su, sv), denominator) = match active {
                Some(evaluator) => evaluator.borrow_mut().weighted_partials(u, v),
                None => (point_and_partials(evaluation_surface, u, v), 1.),
            };
            Some((f(p, su, sv), geom::cross(su, sv), denominator))
        };
        let f = |u, v| Some(evaluate(u, v, &evaluator)?.0);
        let plane = matches!(surface, Surface::Plane { .. });
        let loops: Vec<_> = (0..fc.loops.len())
            .filter(|&i| fc.loops[i].vertex.is_none())
            .filter(|&i| !plane || !self.point_loop(&fc.loops[i], boundary))
            .collect();
        let first = *loops.first()?;
        let start = uv[first].points.first().copied()?;
        let start = (start.0 + shifts[first].0, start.1 + shifts[first].1);
        // Where a B-spline side collapses to a point, the parameter along it is undetermined
        // beside it, and the inner integral starts from that side, so that it vanishes there as
        // it does from a sphere's pole.
        let collapsed = collapsed_sides(surface);
        // The cheaper form (only a face [`Self::cheaper_inner_form`] passed, no loop round u)
        // integrates along v from the loop's first point; the swept area is still measured
        // along u from it, and the loops' direction still reads it.
        let cheaper = cheaper.filter(|_| !along_v);
        // A surface that collapses at both ends of the inner integral's parameter (a meridian
        // running from pole to pole) bounds a face by one loop round the other parameter, and
        // that face reaches one pole or the other: parity cannot tell which, and the inner
        // integral must start from the pole the face reaches (from the other, it measures the
        // rest of the surface, #592). The loop runs through that pole (its seam meets it
        // there). The face lies left of its loops seen from its outward normal (su × sv,
        // turned over with a reversed face), so the loop's direction round the other parameter
        // names the same pole, and the face's sense is then every loop's direction. A loop
        // through both poles, or one whose direction names the other pole, is refused; one
        // through neither (no seam) must agree with its neighbours
        // ([`Self::loop_corroborated`]). Two such loops bound a band, which any reference
        // serves; another odd count is refused.
        let sense = if fc.reversed { -1.0 } else { 1.0 };
        let poles = if along_v { ends.1 } else { ends.0 };
        let pole = if cheaper.is_none() && poles.iter().all(Option::is_some) {
            let travel = |lp: &UvLoop, pick: fn(&(f64, f64)) -> f64, span: f64| -> f64 {
                if span.is_finite() {
                    lp.points
                        .windows(2)
                        .map(|pair| {
                            let step = pick(&pair[1]) - pick(&pair[0]);
                            step - span * (step / span).round()
                        })
                        .sum()
                } else {
                    lp.points
                        .first()
                        .zip(lp.points.last())
                        .map_or(0.0, |(a, b)| pick(b) - pick(a))
                }
            };
            let round: Vec<(usize, f64)> = (0..fc.loops.len())
                .filter(|&i| fc.loops[i].vertex.is_none())
                .filter_map(|i| {
                    let lp = &uv[i];
                    if along_v {
                        let wound = if pu {
                            lp.winds_u
                        } else {
                            winding(i, true, spans.0, half(domain.u_range()))
                        };
                        wound.then(|| (i, travel(lp, |p| p.0, spans.0)))
                    } else {
                        winds_v(i).then(|| (i, travel(lp, |p| p.1, spans.1)))
                    }
                })
                .collect();
            match round.as_slice() {
                &[(i, t)] if t.is_finite() && t != 0.0 => {
                    let across = |q: &(f64, f64)| if along_v { q.1 } else { q.0 };
                    let through = poles.map(|c| {
                        c.is_some_and(|c| {
                            uv[i].points.iter().any(|q| (across(q) - c).abs() <= 1e-9)
                        })
                    });
                    // Round u, the face of a forward loop lies toward high v; round v, toward
                    // low u.
                    let ahead = (t > 0.0) != fc.reversed;
                    let named = usize::from(ahead == along_v);
                    // A loop through neither pole (a rim circle with no seam) is held to its
                    // neighbours instead: the face's sense is then theirs.
                    let corroborated = through == [named == 0, named == 1]
                        || (through == [false, false] && self.loop_corroborated(face, i));
                    if !corroborated {
                        return None;
                    }
                    poles[named].map(|c| (c, i))
                }
                [_] => return None,
                round if round.len() % 2 == 1 => return None,
                _ => None,
            }
        } else {
            None
        };
        let (pole, round_loop) = (pole.map(|p| p.0), pole.map(|p| p.1));
        if swapped && !lines.is_empty() {
            return None;
        }
        let inner_line = |along_u: bool, (lo, hi): (f64, f64)| {
            lines
                .iter()
                .copied()
                .filter(|line| line.0 == along_u)
                .map(|line| line.1)
                .find(|&c| (lo - c).abs() < 1e-6 || (hi - c).abs() < 1e-6)
        };
        // Changing the lower limit adds a function of v alone to G. On a
        // closed rectangle the two vertical sides traverse exactly the same
        // v interval in opposite directions. Require native, gapless UV lines
        // (including a line stored as a spline). One missing native curve
        // leaves the original reference, even on a mixed trim.
        // A dense side can see detail missed by its opposite. Exactly zero
        // twist and exact coplanarity require an affine chart. Otherwise
        // check every pole against the bilinear net to 1e-12 of scale.
        // In both cases |twist| <= |x cross y| / (4 max(|x|, |y|)).
        let cheaper_u = || -> Result<f64, &'static str> {
            let boundary = boundary.ok_or("spatial trim")?;
            let Surface::Freeform {
                surface: s,
                kind: "BSPLINE",
            } = surface
            else {
                return Err("carrier");
            };
            if first != outer
                || exterior.is_some()
                || !lines.is_empty()
                || spans != (f64::INFINITY, f64::INFINITY)
                || pu
                || pv
                || s.degree_u.max(s.degree_v) > 5
            {
                return Err("carrier");
            }
            let mut dense = None;
            let mut other = 0;
            let mut extra_spline = false;
            for (i, lp) in fc.loops.iter().enumerate() {
                if lp.edges.len() != 4 {
                    return Err("not rectangle");
                }
                let (mut begin, mut last, mut previous_axis) = (None, None, None);
                for &(edge, forward) in &lp.edges {
                    let trim = boundary.edges.get(&edge).ok_or("spatial trim")?;
                    let curve = trim.native_curve().ok_or("transferred trim")?;
                    let (a, b) = trim.interval;
                    let (a, b) = if forward { (a, b) } else { (b, a) };
                    let (p, q) = (curve.value(a), curve.value(b));
                    if last.is_some_and(|end| end != p) {
                        return Err("gap");
                    }
                    let fixed = usize::from(p[0] != q[0]);
                    if previous_axis == Some(fixed)
                        || p[fixed] != q[fixed]
                        || p[1 - fixed] == q[1 - fixed]
                    {
                        return Err("not rectangle");
                    }
                    if f64::EPSILON * a.abs().max(b.abs()) > 1e-12 * (b - a).abs() {
                        return Err("distant origin");
                    }
                    begin.get_or_insert(p);
                    last = Some(q);
                    previous_axis = Some(fixed);
                    match curve {
                        Curve::Line { dir, .. } if dir[fixed] == 0. => {
                            if fixed == 0 {
                                other += trim.nodes().ok_or("panels")?.len() - 1;
                            }
                        }
                        Curve::Nurbs(c) if i == outer && fixed == 0 && dense.is_none() => {
                            dense = Some((p[0], trim, c, (q[1] - p[1]) / (b - a)));
                        }
                        _ => extra_spline = true,
                    }
                }
                if last != begin {
                    return Err("gap");
                }
            }
            let (u, trim, c, speed) = dense.ok_or("no spline")?;
            if !s.weights.iter().flatten().all(|&w| w == s.weights[0][0]) {
                return Err("rational surface");
            }
            let regular = |k: &[f64], d: usize| {
                let n = k.len() - d - 1;
                let spans = &k[d..=n];
                let largest = spans.windows(2).map(|w| w[1] - w[0]).fold(0., f64::max);
                d > 0
                    && k[0] == k[d]
                    && k[n] == k[n + d]
                    && spans.windows(2).all(|w| w[1] - w[0] >= 0.5 * largest)
            };
            if !regular(&s.knots_u, s.degree_u) || !regular(&s.knots_v, s.degree_v) {
                return Err("knot spacing");
            }
            if extra_spline {
                return Err("additional curved side");
            }
            let (pts, k, d) = (c.control_points(), c.knots(), c.degree());
            if d > 3
                || !c.weights().iter().all(|&w| w == c.weights()[0])
                || !pts.iter().all(|x| x[0] == u)
            {
                return Err("nonlinear side");
            }
            // Every derivative control must have the chord's velocity.
            for (j, pair) in pts.windows(2).enumerate() {
                let rate = d as f64 * (pair[1][1] - pair[0][1]) / (k[j + d + 1] - k[j + 1]);
                if !(1. - 1e-12..=1. + 1e-12).contains(&(rate / speed)) {
                    return Err("nonlinear side");
                }
            }
            if u == start.0 || trim.nodes().ok_or("panels")?.len() - 1 < 4 * other {
                return Err("cost");
            }
            let rows = &s.control_points;
            let (a, b) = (&rows[0], &rows[rows.len() - 1]);
            let n = a.len() - 1;
            let x = geom::sub(b[0], a[0]);
            let y = geom::sub(a[n], a[0]);
            let twist = geom::sub(geom::sub(b[n], b[0]), y);
            let normal = geom::cross(x, y);
            let scale = geom::norm(normal) / geom::norm(x).max(geom::norm(y));
            // The twist changes the normal by at most (|x|+|y|)|twist|.
            if !(scale > 0. && geom::norm(twist) <= 0.25 * scale) {
                return Err("twist");
            }
            // On a flat net the inverse chart verifies both coordinates.
            // On a graph it cannot bound height: check the full bilinear lift.
            if twist == [0.; 3]
                && rows
                    .iter()
                    .flatten()
                    .all(|&q| geom::dot(normal, geom::sub(q, a[0])) == 0.)
            {
                return patch::has_affine_chart(s)
                    .then_some(u)
                    .ok_or("affine chart");
            }
            for (i, row) in rows.iter().enumerate() {
                let r = patch::greville(&s.knots_u, s.degree_u, i);
                let base = geom::add(a[0], geom::scale(x, r));
                let delta = geom::add(y, geom::scale(twist, r));
                for (j, &point) in row.iter().enumerate() {
                    let v = patch::greville(&s.knots_v, s.degree_v, j);
                    if geom::dist(point, geom::add(base, geom::scale(delta, v))) > 1e-12 * scale {
                        return Err("bilinear lift");
                    }
                }
            }
            Ok(u)
        };
        let reference = if along_v {
            let (lo, hi) = domain.v_range();
            [lo, hi]
                .into_iter()
                .find_map(|v| surface.singular_v(v).filter(|s| (s - v).abs() < 1e-6))
                .or(pole)
                .or(collapsed.1)
                .or_else(|| inner_line(true, (lo, hi)))
                .unwrap_or(start.1)
        } else if cheaper.is_some() {
            start.1
        } else {
            pole.or(collapsed.0)
                .or_else(|| inner_line(false, domain.u_range()))
                .or_else(|| {
                    let choice = cheaper_u();
                    #[cfg(test)]
                    {
                        tests::DECISION.with(|r| r.set(Some(choice)));
                        if let Some(u) = tests::FORCE_U.with(|r| r.get()) {
                            return Some(u);
                        }
                    }
                    choice.ok()
                })
                .unwrap_or(start.0)
        };
        // Every other loop of such a face bounds a hole in it: in parameter space the face lies
        // outside it, so the loop runs clockwise (negative swept area) for a forward face. A
        // hole running the other way contradicts the face's sense, and is refused.
        // A loop that steps along a pole is lifted there with the face on its left
        // ([`Self::pole_steps`]): its direction is the face's sense, which its swept area, where
        // it has one, must agree with.
        let steps: Vec<Vec<Option<PoleStep>>> = (0..fc.loops.len())
            .map(|i| self.pole_steps(face, boundary, i, &lines))
            .collect::<Option<_>>()?;
        // (The swept area, read only where the loops do not run round u, is measured from the
        // same reference.)
        let u_ref = if winding_u {
            0.0
        } else if cheaper.is_some() || swapped {
            start.0
        } else {
            reference
        };
        // Whether the inner integral runs along v, so the boundary integral runs over u.
        let inner_v = along_v || cheaper.is_some();
        let inner_budget = std::cell::Cell::<Option<f64>>::new(None);
        // The area density, whose Legendre tail decides whether a spline's inner panel is
        // resolved ([`integrate_resolved`]): the observed mass's first component where mass is
        // observed (a projected moment's density leads with its projected area), else the
        // rule's.
        let area_index = match (rule.observe_mass, rule.components) {
            (Some(indices), _) | (None, Components::Mass(indices)) => indices[0],
            (None, Components::Prefix(_)) => 0,
        };
        // A node moving along its inner integral's own parameter line (an edge that is a side
        // of the surface: dv = 0 to round-off for the stock form) weighs nothing; where that
        // integral crosses many knot spans, its terms are not evaluated.
        let inner_spans = |along_v: bool| match surface.chart() {
            Some(s) if along_v => breaks(s.knots_v, s.degree_v).len(),
            Some(s) => breaks(s.knots_u, s.degree_u).len(),
            _ => 0,
        };
        let (cheap_spans, stock_spans) = (inner_spans(true), inner_spans(false));
        // Motions are compared as shares of their own active parameter ranges (the domain, not
        // the knot vector's ends, which a writer may pad), so a surface whose u and v differ in
        // scale is judged the same as a normalised one.
        let (u_extent, v_extent) = match surface.chart() {
            Some(s) => {
                let (u0, u1, v0, v1) = s.domain();
                let extent = |a: f64, b: f64| if b > a { b - a } else { 1.0 };
                (extent(u0, u1), extent(v0, v1))
            }
            _ => (1.0, 1.0),
        };
        // `weight` is the motion across the inner integral's line (u when that line runs along v),
        // `other` the motion along it.
        let negligible = |weight: f64, other: f64, spans: usize, inner_is_v: bool| {
            let (weight_extent, other_extent) = if inner_is_v {
                (u_extent, v_extent)
            } else {
                (v_extent, u_extent)
            };
            spans > LARGE_NET_SPANS
                && weight.abs() * other_extent <= NEGLIGIBLE_MOTION * other.abs() * weight_extent
        };
        let split_errors = std::cell::Cell::new(0.);
        let fixed_v = !along_v;
        #[cfg(test)]
        let fixed_v = fixed_v && !tests::GENERIC_NODES.get();
        let term = |u: f64, v: f64, du: f64, dv: f64, outer_weight: f64| {
            if let Some((unresolved, split)) = cheaper {
                if negligible(du, dv, cheap_spans, true) {
                    return Some([0.0; N]);
                }
                let mut cuts = surface_cuts(surface, spans.1, true, reference, v)?;
                if split > 1 {
                    cuts = split_panels(&cuts, split);
                }
                let (y, resolved) = integrate_checked(&cuts, |s| f(u, s))?;
                if !resolved {
                    unresolved.set(true);
                }
                return Some(y.map(|y| -du * y));
            }
            let (weight, span, end) = if along_v {
                if negligible(du, dv, cheap_spans, true) {
                    return Some([0.0; N]);
                }
                (-du, spans.1, v)
            } else {
                if negligible(dv, du, stock_spans, false) {
                    return Some([0.0; N]);
                }
                (dv, spans.0, u)
            };
            let primitive = |s| if along_v { f(u, s) } else { f(s, v) };
            if boundary.is_some() && matches!(surface, Surface::Plane { .. }) {
                // The position is affine and the normal constant on a plane.
                // Every area, flux or moment density used here has degree at
                // most two along a parameter line. Two Gauss nodes integrate
                // it exactly, including when a short edge has high UV speed.
                let half = 0.5 * (end - reference);
                let middle = reference + half;
                let delta = half / 3.0_f64.sqrt();
                let from = primitive(middle - delta)?;
                let to = primitive(middle + delta)?;
                return Some(std::array::from_fn(|k| (weight * half) * (from[k] + to[k])));
            }
            // A node that does not move across its inner integral's line adds nothing, whatever
            // the integral (#742).
            if weight == 0. {
                return Some([0.0; N]);
            }
            let cuts = surface_cuts(surface, span, along_v, reference, end)?;
            let y = if let Some(budget) = inner_budget.get() {
                preferred::integrate_inner_on(
                    &cuts,
                    budget / weight.abs(),
                    primitive,
                    rule,
                    Some(surface),
                )?
                .0
            } else if let Some(surface) = surface.chart() {
                let scale = (outer_weight * weight).abs();
                let degree =
                    matches!(evaluation_surface, Surface::Freeform { .. }).then_some(if along_v {
                        surface.degree_v
                    } else {
                        surface.degree_u
                    });
                let integrate_line = |range: &[f64], active: &Evaluator<'_>| {
                    let sample = |at| {
                        if along_v {
                            evaluate(u, at, active)
                        } else {
                            evaluate(at, v, active)
                        }
                    };
                    integrate_resolved(
                        range,
                        sample,
                        area_index,
                        projection.refinement_weight(scale),
                        degree,
                    )
                };
                let (sum, error) = if let Some(unit) = &uniform {
                    let (original, regular) = if along_v {
                        (&surface.knots_v, &unit.knots_v)
                    } else {
                        (&surface.knots_u, &unit.knots_u)
                    };
                    let map = |at: f64| {
                        original
                            .binary_search_by(|item| item.total_cmp(&at))
                            .ok()
                            .map(|pos| regular[pos])
                    };
                    let mut sum = [0.; N];
                    let mut error = 0.;
                    for pair in cuts.windows(2) {
                        let (part, residual) = match (map(pair[0]), map(pair[1])) {
                            (Some(start), Some(end))
                                if (start - end).abs() == 1.
                                    && (pair[1] - pair[0]).abs()
                                        < f64::EPSILON.sqrt() * pair[0].abs() =>
                            {
                                integrate_line(&[start, end], &uniform_evaluator)?
                            }
                            _ => integrate_line(pair, &evaluator)?,
                        };
                        for k in 0..N {
                            sum[k] += part[k];
                        }
                        error += residual;
                    }
                    (sum, error)
                } else {
                    integrate_line(&cuts, &evaluator)?
                };
                if boundary.is_none() {
                    split_errors.set(split_errors.get() + scale * error);
                }
                sum
            } else if fixed_v && let Surface::Plane { frame } = evaluation_surface {
                // Rotation can leave a tiny nonzero dv on a horizontal trim.
                // Keep every weighted node. Resolve the surface once per line
                // and use exactly the operations of Surface::value and partials.
                #[cfg(test)]
                tests::ANALYTIC_LINES.set(tests::ANALYTIC_LINES.get() + 1);
                integrate(&cuts, |s| {
                    charge()?;
                    Some(density(frame.to_world([s, v, 0.]), frame.x, frame.y))
                })?
            } else if fixed_v && let Surface::Cylinder { frame, radius } = evaluation_surface {
                #[cfg(test)]
                tests::ANALYTIC_LINES.set(tests::ANALYTIC_LINES.get() + 1);
                integrate(&cuts, |s| {
                    charge()?;
                    let (p, su, sv) = cylinder_node(frame, *radius, s, v);
                    Some(density(p, su, sv))
                })?
            } else {
                integrate(&cuts, primitive)?
            };
            Some(y.map(|y| weight * y))
        };
        let cut_cache = (matches!(
            surface,
            Surface::Freeform {
                kind: "BSPLINE" | "BEZIER",
                ..
            }
        ) && spans == (f64::INFINITY, f64::INFINITY)
            && collapsed == (None, None))
            .then(|| RefCell::new(CutCache::default()));
        let cut_cache = cut_cache.as_ref();
        // One rule per panel; then again, refining where needed, for a loop with a panel
        // unresolved at the scale of the whole face's terms.
        restart_walk();
        debug_assert!(WITNESS.with_borrow(|now| now.is_none()) || walk_counts_for_mass());
        if rule.observe_mass.is_some() && exterior.is_some() {
            set_mass_apart();
        }
        let mut passes = Vec::with_capacity(loops.len());
        for &i in &loops {
            if let Some((outer, dir, sum)) = exterior
                && i == outer
            {
                let size = sum[area_index].abs();
                passes.push(((sum.map(|y| dir * y), 0., size, dir), (0., size)));
                continue;
            }
            passes.push(self.boundary_integral(
                (face, boundary, recentre),
                (i, shifts[i]),
                (&lines, &steps[i]),
                &term,
                (None, rule, cut_cache),
                (u_ref, reference, inner_v),
            )?);
        }
        let stepped: Vec<bool> = steps
            .iter()
            .map(|steps| steps.iter().flatten().any(|step| step.sided))
            .collect();
        // Keep the usual outer-minus-holes reading unless it fails and
        // strictly separated loops prove a different nesting (#792).
        let sweeps = || loops.iter().zip(&passes).map(|(&i, (p, _))| (i, p.3));
        let holes = if plane && loops.len() >= 3 && self.needs_parity(face, outer, sweeps()) {
            self.planar_holes(face, boundary, &loops)
                .filter(|h| !h[outer] && loops.iter().any(|&i| i != outer && !h[i]))
        } else {
            None
        };
        let direction = |i: usize, winding: bool, swept: f64| {
            if let Some(holes) = &holes {
                let sign = if holes[i] { -1. } else { 1. };
                Some(sign * swept.signum())
            } else if round_loop == Some(i) {
                Some(sense)
            } else if round_loop.is_some() {
                (swept != 0.0 && -swept.signum() == sense).then_some(sense)
            } else if stepped[i] && winding {
                Some(sense)
            } else if stepped[i] {
                self.direction_on(face, boundary, i, Some(swept))
                    .filter(|&d| d == sense)
            } else if plane && !winding {
                // Reuse this placement instead of rebuilding all boxes for each bore.
                Some(Self::swept_direction(i == outer, swept))
            } else {
                self.direction_on(face, boundary, i, (!winding).then_some(swept))
            }
        };
        // Record the reading. Raw integration, including import repair, never
        // needs to decide whether the subtracted regions overlap.
        let mut check = plane
            && loops.len() > 1
            && holes.is_none()
            && self.boundary_policy == BoundaryPolicy::Master;
        let mut subtracted = Vec::new();
        let mut record = |i, dir, area| {
            net::record_direction(face, i, dir);
            if check && i != outer && dir * area < 0. {
                subtracted.push(i);
            }
            if check && Some(&i) == loops.last() {
                check = false;
                net::record_holes(face, outer, std::mem::take(&mut subtracted));
            }
        };
        // Canonical mass validity uses its own errors, floor, refinement and loop sense,
        // irrespective of which additional components this caller needs.
        #[cfg(test)]
        if cheaper.is_none() && tests::WITNESS_STRAYS_IN_FULL.get() {
            WITNESS.with_borrow_mut(|now| {
                if let Some(now) = now {
                    now.seen.insert((usize::MAX, 0), [f64::INFINITY, 0.]);
                }
            });
        }
        #[cfg(test)]
        if cheaper.is_none() && tests::STALLS_IN_FULL.get() {
            STALLED_FOOT.set(true);
        }
        if let Some(indices) = rule.observe_mass {
            let mass_floor = 1e-11 * passes.iter().map(|p| p.1.1).sum::<f64>();
            let mut mass = [0.0; 5];
            for (&i, (panel, estimate)) in loops.iter().zip(&passes) {
                let (sum, swept) = if estimate.0 > mass_floor {
                    let (refined, _) = self.boundary_integral(
                        (face, boundary, recentre),
                        (i, shifts[i]),
                        (&lines, &steps[i]),
                        &term,
                        (
                            Some(mass_floor),
                            IntegralRule {
                                components: Components::Mass(indices),
                                observe_mass: None,
                            },
                            cut_cache,
                        ),
                        (u_ref, reference, inner_v),
                    )?;
                    if refined.1 > mass_floor {
                        *observed = Some(FaceMass::legacy(None));
                        return None;
                    }
                    (refined.0, refined.3)
                } else {
                    (panel.0, panel.3)
                };
                let winding = winding_u || winds_v(i);
                let direction = direction(i, winding, swept)?;
                record(i, direction, sum[area_index]);
                for k in 0..5 {
                    mass[k] += direction * sum[indices[k]];
                }
            }
            // Alone an area that is none ends the measurement. Here the face may be measured again.
            if valid_mass(mass).is_none() {
                set_mass_apart();
            }
            let mass = (mass[0] > 0.0
                && mass.iter().all(|x| x.is_finite())
                && projection.resolved(split_errors.get(), mass[0]))
            .then_some(mass);
            *observed = Some(FaceMass::legacy(mass));
            mass?;
            settle_walk();
        }
        let mut floor = 1e-11 * passes.iter().map(|p| p.0.2).sum::<f64>();
        if let Some(boundary) = boundary {
            // The positive outer weights on an edge sum to its parameter span.
            // Allow one unit-interval closing segment per edge. Half the face
            // error budget covers all inner integrals together.
            let mut span = 0.;
            for &(e, _) in fc.loops.iter().flat_map(|lp| &lp.edges) {
                let ed = &self.edges[e];
                let (a, b) = boundary.edges.get(&e).map_or_else(
                    || edge_interval(&ed.curve, ed.start, ed.end, ed.same_sense, ed.is_closed()),
                    |c| c.interval,
                );
                span += 1. + (b - a).abs();
            }
            if !(span.is_finite() && span > 0. && floor.is_finite() && floor > 0.) {
                return None;
            }
            floor *= 0.5;
            inner_budget.set(Some(floor / span));
        }
        let mut total = [0.0; N];
        for (&i, ((mut sum, excess, _, mut swept), _)) in loops.iter().zip(passes) {
            if (boundary.is_some() && !exterior.is_some_and(|(outer, _, _)| outer == i))
                || excess > floor
            {
                let (refined, _) = self.boundary_integral(
                    (face, boundary, recentre),
                    (i, shifts[i]),
                    (&lines, &steps[i]),
                    &term,
                    (
                        Some(floor),
                        IntegralRule {
                            observe_mass: None,
                            ..rule
                        },
                        cut_cache,
                    ),
                    (u_ref, reference, inner_v),
                )?;
                // A panel still unresolved at the floor after the deepest halving leaves the
                // area unknown to that scale: refused rather than reported as if exact.
                if refined.1 > floor {
                    return None;
                }
                sum = refined.0;
                swept = refined.3;
            }
            // A loop that winds round either parameter has no signed area to read.
            let winding = winding_u || winds_v(i);
            let direction = direction(i, winding, swept)?;
            // (Of a mass known by now the direction is recorded, and this walk may be on another
            // leg.)
            if rule.observe_mass.is_none() {
                record(i, direction, sum[area_index]);
            }
            for k in 0..N {
                total[k] += direction * sum[k];
            }
        }
        projection
            .resolved(split_errors.get(), total[area_index].abs())
            .then_some(total)
    }

    /// How precisely a point beside a pole is placed: the file's uncertainty, kept within
    /// [1e-9, 1e-7] (1e-7 where the file states none).
    fn pole_precision(&self) -> f64 {
        self.file_uncertainty()
            .map_or(1e-7, |t| t.clamp(1e-9, 1e-7))
    }

    /// For each edge of loop *i* of the face, the step along a line of its closed B-spline surface
    /// that collapses to a point (a pole: a side, or an interior knot line where a revolved profile
    /// touches its axis) by which the loop comes to it from the previous edge, if it does. The
    /// parameter along such a line is undetermined, so the step's length is known only to whole
    /// turns, and the short way (#651, #599: a 270° revolve read as its 90° complement) is not the
    /// face's: the face lies left of its loops seen from its outward normal (su × sv, turned over
    /// with a reversed face), so a loop runs along a line with the face below it (a top side)
    /// toward lower u, and along one with the face above toward higher u, and likewise in v. The
    /// side is read from the two edges, a sixteenth of each from the line; where they lie on
    /// opposite sides, or so near the line that the parameter is not read there, or the
    /// parameter does not close, there is no step. `None` refuses the loop: it has no
    /// neighbours to corroborate its sense, and a step the face's way is not the short way.
    fn pole_steps(
        &self,
        face: usize,
        boundary: Option<&DeclaredBoundary>,
        i: usize,
        lines: &[(bool, f64)],
    ) -> Option<Vec<Option<PoleStep>>> {
        let fc = &self.faces[face];
        let surface = &fc.surface;
        let Some(s) = surface.chart() else {
            return Some(Vec::new());
        };
        if lines.is_empty() {
            return Some(Vec::new());
        }
        let spans = closed_spans(surface);
        let (u0, u1, v0, v1) = s.domain();
        let points: Vec<V3> = lines
            .iter()
            .map(|&(along_u, c)| {
                if along_u {
                    surface.value(u0, c)
                } else {
                    surface.value(c, v0)
                }
            })
            .collect();
        let precision = self.pole_precision();
        let touch = 10.0 * precision;
        let blur = pole_blur(precision);
        let edges = &fc.loops[i].edges;
        // A loop of one edge leaves and returns to the pole on itself: its step there is not a
        // junction of two sides of a sector, and is left to the walk (which refuses it). The
        // face lies left of the loop only where the writer's loops say so: its neighbours run
        // theirs with their own senses (truck writes its shaft ends' loops the other way).
        // A loop with no neighbours at all (an open shell's face) has nothing to say so: its
        // steps are taken the face's way only where that is also the short way, and the loop
        // is refused where it is not (#660: an open stack of lemons, 225° read as 135°, or
        // whole turns off where the walk, unheld beside the poles, followed noise).
        if edges.len() < 2 {
            return Some(Vec::new());
        }
        let edge_faces = self.edge_faces();
        let alone = edges
            .iter()
            .all(|&(e, _)| edge_faces[e].iter().all(|&f| f == face));
        if !alone && !self.loop_corroborated(face, i) {
            return Some(Vec::new());
        }
        // Per edge: the line its start and its end touch, and its parameters a sixteenth from
        // each end.
        type Near = Option<(f64, f64)>;
        type On = Option<Vec<usize>>;
        let ends: Vec<(On, On, Near, Near)> = edges
            .iter()
            .map(|&(e, forward)| {
                let ed = &self.edges[e];
                let trim = boundary.and_then(|b| b.edges.get(&e));
                let (mut t0, mut t1) = trim.map_or_else(
                    || edge_interval(&ed.curve, ed.start, ed.end, ed.same_sense, ed.is_closed()),
                    |c| c.interval,
                );
                if !forward {
                    std::mem::swap(&mut t0, &mut t1);
                }
                // A foot off its point is tried again from seeds across the domain (#677: on a
                // two-sheet crescent, the profile running out to one pole and back on a second
                // arc, a point half a millimetre from the pole on one sheet inverted unseeded to
                // the other, 0.02 mm off it, and read the step's side the wrong way): from its
                // mirror image across each line inside the domain that collapses to a point, and
                // from the middle of each knot span across the lines, and the nearest kept.
                let uv = |t: f64| match trim {
                    Some(trim) => Some(trim.surface_uv(surface, t)),
                    None => {
                        let p = ed.curve.value(t);
                        let q = foot(surface, spans, p, None, None)?;
                        let off = |q: (f64, f64)| geom::dist(surface.value(q.0, q.1), p);
                        let mut best = (q, off(q));
                        if best.1 > touch {
                            let mut seeds: Vec<(f64, f64)> = Vec::new();
                            for along_u in [true, false] {
                                if !lines.iter().any(|line| line.0 == along_u) {
                                    continue;
                                }
                                let (x, lo, hi, knots) = if along_u {
                                    (q.1, v0, v1, breaks(s.knots_v, s.degree_v))
                                } else {
                                    (q.0, u0, u1, breaks(s.knots_u, s.degree_u))
                                };
                                let mirrors = lines
                                    .iter()
                                    .filter(|&&(a, c)| a == along_u && c > lo && c < hi)
                                    .map(|&(_, c)| (2.0 * c - x).clamp(lo, hi));
                                let middles = knots.windows(2).map(|w| 0.5 * (w[0] + w[1]));
                                seeds.extend(
                                    mirrors
                                        .chain(middles)
                                        .map(|y| if along_u { (q.0, y) } else { (y, q.1) }),
                                );
                            }
                            for seed in seeds {
                                if let Some(r) = foot(surface, spans, p, Some(seed), None) {
                                    let d = off(r);
                                    if d < 0.5 * best.1 {
                                        best = (r, d);
                                    }
                                }
                            }
                        }
                        Some(wrap_closed(surface, spans, best.0))
                    }
                };
                let point = |t: f64| match trim {
                    Some(trim) => {
                        let (u, v) = trim.surface_uv(surface, t);
                        surface.value(u, v)
                    }
                    None => ed.curve.value(t),
                };
                // (Two lines may meet at one point: a horn torus's meridian leaves its pole and
                // comes back to it.)
                let at = |t: f64| {
                    let p = point(t);
                    let on: Vec<usize> = (0..points.len())
                        .filter(|&j| geom::dist(p, points[j]) <= touch)
                        .collect();
                    (!on.is_empty()).then_some(on)
                };
                let (start, end) = (at(t0), at(t1));
                let near = |a: f64, b: f64| uv(clear_of_end(&point, a, b));
                let (after, before) = (
                    start.as_ref().and_then(|_| near(t0, t1)),
                    end.as_ref().and_then(|_| near(t1, t0)),
                );
                (start, end, after, before)
            })
            .collect();
        let sense = if fc.reversed { -1.0 } else { 1.0 };
        let n = edges.len();
        let steps: Vec<Option<(usize, PoleStep)>> = (0..n)
            .map(|k| {
                let prev = (k + n - 1) % n;
                let (before, after) = (ends[prev].3?, ends[k].2?);
                // The line both touch, nearest in parameters to where they come to it.
                let (arrive, leave) = (ends[prev].1.as_ref()?, ends[k].0.as_ref()?);
                let gap = |j: usize| {
                    let (along_u, c) = lines[j];
                    let y = |q: (f64, f64)| if along_u { q.1 } else { q.0 };
                    (y(before) - c).abs() + (y(after) - c).abs()
                };
                let line = arrive
                    .iter()
                    .copied()
                    .filter(|j| leave.contains(j))
                    .min_by(|&a, &b| gap(a).total_cmp(&gap(b)))?;
                let (along_u, c) = lines[line];
                let span = if along_u { spans.0 } else { spans.1 };
                if !span.is_finite() {
                    return None;
                }
                let pick = |q: (f64, f64)| if along_u { (q.0, q.1) } else { (q.1, q.0) };
                let ((x0, y0), (x1, y1)) = (pick(before), pick(after));
                let side = (y0 - c).signum();
                if y0 == c || y1 == c || (y1 - c).signum() != side {
                    return None;
                }
                // Both read clear of the line: the parallel through each is longer than the
                // points' precision blurs.
                let extent = if along_u { u1 - u0 } else { v1 - v0 };
                let clear = |q: (f64, f64)| {
                    let (su, sv) = surface.partials(q.0, q.1);
                    let speed = geom::norm(if along_u { su } else { sv });
                    speed * extent > 1e3 * blur
                };
                if !clear(before) || !clear(after) {
                    return None;
                }
                // Round a region anticlockwise, the loop runs toward lower u along its top and
                // toward higher v along its left side.
                let way = if along_u { side } else { -side };
                Some((
                    line,
                    PoleStep {
                        along_u,
                        sense: way * sense,
                        before: x0,
                        after: x1,
                        span,
                        sided: true,
                    },
                ))
            })
            .collect();
        // A loop that comes to the same line twice touches the pole in separate sectors (a
        // bow: two lunes of one face), and a step between them does not border the face: the
        // rule above does not hold for every step.
        let lines_stepped: Vec<usize> = steps.iter().flatten().map(|&(line, _)| line).collect();
        let twice =
            (1..lines_stepped.len()).any(|j| lines_stepped[..j].contains(&lines_stepped[j]));
        if alone {
            // (A bow's steps do not border the face either way: left to the walk, as before.)
            if twice {
                return Some(Vec::new());
            }
            // (Half a turn to 1e-7 of one is as short either way, and measures the same.)
            let long = |step: &PoleStep| {
                (step.sense * (step.after - step.before)).rem_euclid(step.span)
                    > (0.5 + 1e-7) * step.span
            };
            if steps.iter().flatten().any(|(_, step)| long(step)) {
                return None;
            }
        }
        let cut = if twice {
            PoleStep::bow_cut(&steps)
        } else {
            None
        };
        Some(
            steps
                .into_iter()
                .enumerate()
                .map(|(k, step)| {
                    step.map(|(_, step)| PoleStep {
                        sided: !twice || cut == Some(k),
                        ..step
                    })
                })
                .collect(),
        )
    }

    /// ∮ `term`(u, v, du/dt, dv/dt) dt round loop *i* of the face in parameter space (placed by
    /// `shift`): along each edge's exact curve, and straight across any gap between one edge's
    /// end and the next one's start (a collapsed B-spline side, a pole), less whole turns. The
    /// swept parameter area is ∮ (u − `u_ref`) dv, measured from the inner integral's reference
    /// as the terms are: where the foot point jumps along a collapsed side u = `u_ref` (its v
    /// undetermined there), neither counts the jump.
    /// `inner_v` says the inner integral runs along v, so that the terms vary piecewise with u;
    /// it starts at `inner_ref`.
    fn boundary_integral<const N: usize>(
        &self,
        (face, boundary, recentre): (usize, Option<&DeclaredBoundary>, Option<V3>),
        (i, shift): (usize, (f64, f64)),
        (lines, steps): (&[(bool, f64)], &[Option<PoleStep>]),
        term: &dyn Fn(f64, f64, f64, f64, f64) -> Option<[f64; N]>,
        (floor, rule, cut_cache): (Option<f64>, IntegralRule, Option<&RefCell<CutCache>>),
        (u_ref, inner_ref, inner_v): (f64, f64, bool),
    ) -> Option<(Panel<f64, N>, Estimate)> {
        debug_assert!(rule.observe_mass.is_none() || floor.is_none());
        let mut mass_estimate: Estimate = (0.0, 0.0);
        let fc = &self.faces[face];
        // Translated to `recentre`, the carrier keeps its parameters, so every parameter-space
        // reading below is unchanged; only the points inverted lose the offset's round-off.
        let recentred = match recentre {
            Some(origin) => Some(translated_surface(&fc.surface, origin)?),
            None => None,
        };
        let surface = recentred.as_ref().unwrap_or(&fc.surface);
        let (pu, pv) = surface.periodic();
        let lp = &self.loops_on(face, boundary)?[i];
        let spans = closed_spans(surface);
        let collapsed = collapsed_sides(surface);
        let has_pole = collapsed.0.is_some() || collapsed.1.is_some();
        // Foot points beside a kink are read with the edge's tangent ([`across_crease`]).
        let kinks = match surface {
            Surface::Freeform { surface: s, .. } => Some(Kinks::new(s)).filter(Kinks::any),
            _ => None,
        };
        let poles = match surface {
            Surface::Freeform { surface: s, .. } => {
                let (u0, _, v0, _) = s.domain();
                [
                    collapsed.0.map(|u| surface.value(u, v0)),
                    collapsed.1.map(|v| surface.value(u0, v)),
                ]
            }
            _ => [None, None],
        };
        // Every collapsed side's point, with whether the parameter left undetermined there is u
        // (a side of constant v) or v; and how near one a foot point is read as beside it.
        let (pole_ends, pole_reach) = match surface {
            Surface::Freeform { surface: s, .. } => {
                let (u0, _, v0, _) = s.domain();
                let at: Vec<(bool, V3)> = lines
                    .iter()
                    .map(|&(along_u, c)| {
                        let point = if along_u {
                            surface.value(u0, c)
                        } else {
                            surface.value(c, v0)
                        };
                        (along_u, point)
                    })
                    .collect();
                let (lo, hi) = s.control_bounds();
                (at, 1e-4 * geom::dist(lo, hi))
            }
            _ => (Vec::new(), 0.0),
        };
        // The loop's steps along such lines, lifted the face's way (`anchored` holds the first
        // edge's lift of the parameter along its line).
        let mut anchored: Option<f64> = None;
        // A parallel this long or shorter (a twentieth of a radian of it within the points'
        // precision, at most 1e-7) places a point along it to no better than that.
        let precision = self.pole_precision();
        let pole_blur = pole_blur(precision);
        let (u_extent, v_extent) = match surface.chart() {
            Some(s) => {
                let (u0, u1, v0, v1) = s.domain();
                (u1 - u0, v1 - v0)
            }
            _ => (0.0, 0.0),
        };
        // The lines inside the domain that collapse to a point, each with the extent of the
        // parameter across it.
        let interior: Vec<(bool, f64, f64)> = match surface {
            Surface::Freeform { surface: s, .. } => {
                let (u0, u1, v0, v1) = s.domain();
                lines
                    .iter()
                    .filter_map(|&(along_u, c)| {
                        let (lo, hi) = if along_u { (v0, v1) } else { (u0, u1) };
                        (c > lo && c < hi).then_some((along_u, c, hi - lo))
                    })
                    .collect()
            }
            _ => Vec::new(),
        };
        // The turn (or, round a closed B-spline surface, the whole span) nearest `near`.
        let unwrap = |(u, v): (f64, f64), near: (f64, f64)| {
            let span = |x: f64, near: f64, span: f64| {
                if span.is_finite() {
                    x - span * ((x - near) / span).round()
                } else {
                    x
                }
            };
            (
                if pu {
                    geom::nearest_turn(u, near.0)
                } else {
                    span(u, near.0, spans.0)
                },
                if pv {
                    geom::nearest_turn(v, near.1)
                } else {
                    span(v, near.1, spans.1)
                },
            )
        };
        let wrap = |p: (f64, f64)| wrap_closed(surface, spans, p);
        let placed = |p: &(f64, f64)| (p.0 + shift.0, p.1 + shift.1);
        let mut total: Panel<f64, N> = ([0.0; N], 0.0, 0.0, 0.0);
        let mut add = |(sum, excess, size, swept): Panel<f64, N>| {
            for (t, s) in total.0.iter_mut().zip(sum) {
                *t += s;
            }
            total.1 = total.1.max(excess);
            total.2 += size;
            total.3 += swept;
        };
        // The face's seams, on a closed B-spline surface: edges its loops walk both ways.
        let seams: std::collections::HashSet<usize> = if surface.kind()
            == geom::SurfaceType::Freeform
            && (spans.0.is_finite() || spans.1.is_finite())
        {
            let uses: std::collections::HashSet<(usize, bool)> = fc
                .loops
                .iter()
                .flat_map(|lp| lp.edges.iter().copied())
                .collect();
            uses.iter()
                .filter(|&&(e, forward)| forward && uses.contains(&(e, false)))
                .map(|&(e, _)| e)
                .collect()
        } else {
            std::collections::HashSet::new()
        };
        let mut ends: Vec<((f64, f64), (f64, f64))> = Vec::new();
        let mut last = placed(lp.points.first()?);
        for (k, &(e, forward)) in fc.loops[i].edges.iter().enumerate() {
            // Turns exist only on periodic surfaces; elsewhere the previous node is the better
            // inversion seed (an edge may start on a collapsed B-spline side). The edge starts on
            // the turn of its first regular sample and, past each pole or apex it crosses, takes
            // up the turn of the next.
            let anchors = match lp.anchors.get(k) {
                Some(a) if pu || pv => a.as_slice(),
                _ => &[],
            };
            if let Some(p) = anchors.first() {
                last = placed(p);
            }
            let ed = &self.edges[e];
            let local_curve = recentre.map(|origin| translated_curve(&ed.curve, origin));
            let curve = local_curve.as_ref().unwrap_or(&ed.curve);
            let trim = boundary.and_then(|b| b.edges.get(&e));
            let (mut t0, mut t1) = trim.map_or_else(
                || edge_interval(&ed.curve, ed.start, ed.end, ed.same_sense, ed.is_closed()),
                |c| c.interval,
            );
            if !forward {
                std::mem::swap(&mut t0, &mut t1);
            }
            // A seam of a surface closed in a parameter, walked out along one side of the face
            // and back along the other, lies on that parameter's line (u = u0 or v = v0), so the
            // parameter does not move along it. Inverted, its foot points stray from the line by
            // round-off (1e-13 of the span along brep-conformance 3.0's twisted sweeps), and the
            // stock form read that as motion across the inner integral's line: every node then
            // ran an inner integral across all of the surface's knot spans (1,388 there, #600),
            // which a line of the parameter adds nothing to. Along such an edge the parameter's
            // motion is zero.
            let still = match surface.chart() {
                Some(s) if trim.is_none() && seams.contains(&e) => {
                    let (u0, u1, v0, v1) = s.domain();
                    let off = |x: f64, lo: f64, hi: f64| {
                        (x - lo).abs().min((hi - x).abs()) > SEAM_ROUND_OFF * (hi - lo)
                    };
                    // The edge's own samples in the loop, already inverted.
                    let samples: Vec<(f64, f64)> = lp
                        .points
                        .iter()
                        .zip(&lp.sources)
                        .filter(|(_, source)| source.is_some_and(|(place, _)| place == k))
                        .map(|(&p, _)| wrap(p))
                        .collect();
                    let along = |pick: fn(&(f64, f64)) -> f64, lo: f64, hi: f64| {
                        samples.len() >= 2 && samples.iter().all(|p| !off(pick(p), lo, hi))
                    };
                    (
                        spans.0.is_finite() && along(|p| p.0, u0, u1),
                        spans.1.is_finite() && along(|p| p.1, v0, v1),
                    )
                }
                _ => (false, false),
            };
            // One node: its parameters, unwrapped against the walk's, and their velocity.
            let node = |walk: &mut Walk, t: f64| -> Option<((f64, f64), (f64, f64))> {
                if let Some(trim) = trim {
                    let (p, v) = trim.checked_uv_and_derivative(surface, t)?;
                    if !(p[0].is_finite()
                        && p[1].is_finite()
                        && v[0].is_finite()
                        && v[1].is_finite())
                    {
                        return None;
                    }
                    let q = unwrap((p[0], p[1]), walk.last);
                    let velocity = (v[0], v[1]);
                    walk.last = q;
                    walk.first.get_or_insert((t, q, velocity));
                    walk.latest = Some((t, q, velocity));
                    return Some((q, velocity));
                }
                let point = curve.value(t);
                // On a collapsed B-spline side, where the other parameter is undetermined,
                // Newton cannot leave the seed; it starts a little inside instead.
                let seed = match surface.chart() {
                    Some(s) => {
                        let (u0, u1, v0, v1) = s.domain();
                        let (u, v) = wrap(walk.last);
                        let (_, su, sv) = point_and_partials(surface, u, v);
                        let (a, b) = (geom::norm(su), geom::norm(sv));
                        let inward = |x: f64, lo: f64, hi: f64| {
                            x + 1e-3 * (hi - lo) * if x - lo < hi - x { 1.0 } else { -1.0 }
                        };
                        if b <= 1e-6 * a.max(b) {
                            (inward(u, u0, u1), v)
                        } else if a <= 1e-6 * a.max(b) {
                            (u, inward(v, v0, v1))
                        } else {
                            (u, v)
                        }
                    }
                    _ => walk.last,
                };
                let (mut u, mut v) = foot(
                    surface,
                    spans,
                    point,
                    Some(seed),
                    kinks.as_ref().map(|k| (curve.derivative(t), k)),
                )?;
                // Round a closed B-spline surface the point takes the parameters a whole span
                // round that lie beside the walk (on the surface's seam it has both, and a
                // boundary may cross that seam anywhere: a face's own seam need not lie on it).
                let (mut su, mut sv) = surface.partials(u, v);
                if surface.chart().is_some() {
                    let small_jacobian = geom::norm(su) <= 1e-12 * geom::norm(sv)
                        || geom::norm(sv) <= 1e-12 * geom::norm(su);
                    if small_jacobian || has_pole {
                        let residual = geom::dist(surface.value(u, v), point);
                        // Preserve the existing singular-Jacobian recovery. A last-ulp change in a
                        // control point can also stall Newton *beside* the pole with a small
                        // nonzero Jacobian, so rank alone must not gate the retry.
                        let rank_stalled = small_jacobian && residual > 1e-9;
                        // Each collapsed side supplies a known point on the surface. If the
                        // proposed foot is no closer than that pole (within 1e-9 mm), it may
                        // be a false local minimum. Accept this additional retry only for a
                        // geometric improvement exceeding 1e-9 mm, not a last-ulp residual tie.
                        let false_pole = !rank_stalled
                            && has_pole
                            && poles.iter().flatten().any(|&pole| {
                                let distance = geom::dist(point, pole);
                                distance > 1e-9 && residual >= distance - 1e-9
                            });
                        if rank_stalled || false_pole {
                            let retry = crate::uv::beside_collapsed(surface, point, collapsed)?;
                            if rank_stalled
                                || geom::dist(surface.value(retry.0, retry.1), point) + 1e-9
                                    < residual
                            {
                                (u, v) = retry;
                                (su, sv) = surface.partials(u, v);
                            }
                        }
                    }
                }
                // Past a line inside the domain that collapses to a point (a revolved profile
                // touching its axis at a knot) the walk's last node lies on the line's other side,
                // or on it, and an inversion seeded there can leave the walk's meridian: a node
                // just past the pole lands on another meridian beside the axis, 1e-4 away, and
                // every node after it, seeded from it, slides further along the axis to its own
                // wrong foot (#666: 4e-6 of a two-lemon stack's area, its volume exact). A foot
                // that far off the point is tried again from the walk's last node mirrored
                // across each such line, and from a thousandth of the domain either side of it,
                // and the nearest kept.
                if !interior.is_empty() {
                    let residual = geom::dist(surface.value(u, v), point);
                    if residual > 10.0 * precision {
                        let (lu, lv) = wrap(walk.last);
                        let mut best = ((u, v), residual);
                        for &(along_u, c, extent) in &interior {
                            let x = if along_u { lv } else { lu };
                            let gap = 1e-3 * extent;
                            for y in [2.0 * c - x, c + gap, c - gap] {
                                let seed = if along_u { (lu, y) } else { (y, lv) };
                                if let Some(q) = foot(surface, spans, point, Some(seed), None) {
                                    let off = geom::dist(surface.value(q.0, q.1), point);
                                    if off < 0.5 * best.1 {
                                        best = (q, off);
                                    }
                                }
                            }
                        }
                        // Where a profile spends a whole knot span within microns of the pole (a
                        // millionth of a radian of arc), Newton diverges from every seed there:
                        // the point is then sought along the walk's own meridian, by its distance
                        // alone, and kept only if it lies on the surface (#660).
                        if best.1 > 10.0 * precision {
                            for &(along_u, _, _) in &interior {
                                let Some(s) = surface.chart() else {
                                    continue;
                                };
                                let (u0, u1, v0, v1) = s.domain();
                                let (lo, hi) = if along_u { (v0, v1) } else { (u0, u1) };
                                let at = |y: f64| if along_u { (lu, y) } else { (y, lv) };
                                let off = |y: f64| {
                                    let q = at(y);
                                    geom::dist(surface.value(q.0, q.1), point)
                                };
                                const SAMPLES: usize = 512;
                                let step = (hi - lo) / SAMPLES as f64;
                                let sampled: Vec<f64> =
                                    (0..=SAMPLES).map(|k| off(lo + k as f64 * step)).collect();
                                // Refined about each local least of the samples: a stack's
                                // lemons all come near a point beside a pinch.
                                for k in (0..=SAMPLES).filter(|&k| {
                                    (k == 0 || sampled[k] <= sampled[k - 1])
                                        && (k == SAMPLES || sampled[k] <= sampled[k + 1])
                                }) {
                                    let (mut a, mut b) = (
                                        (lo + (k as f64 - 1.0) * step).max(lo),
                                        (lo + (k as f64 + 1.0) * step).min(hi),
                                    );
                                    for _ in 0..100 {
                                        let (x, y) = (a + (b - a) / 3.0, b - (b - a) / 3.0);
                                        if off(x) < off(y) {
                                            b = y;
                                        } else {
                                            a = x;
                                        }
                                    }
                                    let y = 0.5 * (a + b);
                                    if off(y) <= 10.0 * precision && off(y) < best.1 {
                                        best = (at(y), off(y));
                                    }
                                }
                            }
                        }
                        if best.1 < residual {
                            (u, v) = best.0;
                            (su, sv) = surface.partials(u, v);
                        }
                    }
                }
                // Beside a side that collapses to a point (a pole) the parameter along that side
                // is read only to the point's precision over its distance from the axis there,
                // and a point within that precision of the axis takes any value (#651: a horn
                // revolve's meridian runs tangent to its axis, its nodes 1e-6 from the pole lay
                // 1e-13 off the axis, and their angles, noise, carried the walk, following them
                // to the nearest turn, a whole turn round). Where the parallel through the foot is
                // too short to place it to a twentieth of a radian the parameter stays where the
                // walk is, as at a sphere's pole below.
                let mut held = (false, false);
                if !pole_ends.is_empty() {
                    for &(along_u, pole) in &pole_ends {
                        // Only where the loop steps along such a line (its step there lifted the
                        // face's way, or on a bow taken up on the next edge's own turn):
                        // elsewhere the parameter's jump there is the walk's to read, or refuse
                        // (a loop of one edge through both poles, #651's lune).
                        if !steps.iter().flatten().any(|step| step.along_u == along_u) {
                            continue;
                        }
                        let (speed, extent) = if along_u {
                            (geom::norm(su), u_extent)
                        } else {
                            (geom::norm(sv), v_extent)
                        };
                        if geom::dist(point, pole) <= pole_reach && speed * extent <= pole_blur {
                            if along_u {
                                u = walk.last.0;
                                held.0 = true;
                            } else {
                                v = walk.last.1;
                                held.1 = true;
                            }
                        }
                    }
                }
                if surface.singular_v(v).is_some() && geom::norm(su) <= 1e-6 * geom::norm(sv) {
                    // At the singular point itself u is round-off: it stays where the walk is,
                    // rather than setting the turn the rest of the edge unwraps against.
                    u = walk.last.0;
                } else if surface.singular_v(v).is_some() {
                    // Through the singular point u jumps (once per pass near it, as the loop's
                    // samples are split).
                    walk.in_band = walk.regular_seen;
                    let jump = (geom::nearest_turn(u, walk.last.0) - walk.last.0).abs();
                    if walk.in_band && !walk.crossed && jump > std::f64::consts::FRAC_PI_2 {
                        if let Some(p) = anchors.get(walk.next_anchor) {
                            walk.last = placed(p);
                            walk.next_anchor += 1;
                        }
                        walk.crossed = true;
                    }
                } else {
                    if walk.in_band
                        && !walk.crossed
                        && let Some(p) = anchors.get(walk.next_anchor)
                    {
                        walk.last = placed(p);
                        walk.next_anchor += 1;
                    }
                    (walk.regular_seen, walk.in_band, walk.crossed) = (true, false, false);
                }
                let mut velocity = uv_velocity(surface, spans, u, v, point, curve.derivative(t));
                // (Held, or along a seam, the parameter does not move either.)
                if held.0 || still.0 {
                    velocity.0 = 0.0;
                }
                if held.1 || still.1 {
                    velocity.1 = 0.0;
                }
                let (u, v) = unwrap((u, v), walk.last);
                walk.last = (u, v);
                walk.first.get_or_insert((t, (u, v), velocity));
                walk.latest = Some((t, (u, v), velocity));
                Some(((u, v), velocity))
            };
            // Where a foot point starts or stops being held on a B-spline surface's boundary
            // its path turns a corner, and where it crosses a knot line the integrand's
            // derivatives jump; a panel is split there, located by bisection on which piece of
            // the surface the foot point is in. The bisection reads the foot point as the nodes
            // do ([`foot`]): along a held side the inversion's own parameter is not the
            // foot point, and a split where it crosses the knot line misses the real crossing
            // by enough to leave the jump inside a panel (1e-8 of cgb242 face 546's area, and a
            // different answer with each placement).
            let knots = match surface.chart() {
                Some(surface) => (
                    breaks(surface.knots_u, surface.degree_u),
                    breaks(surface.knots_v, surface.degree_v),
                ),
                _ => (Vec::new(), Vec::new()),
            };
            // (A closed direction's sides are its seam, which the foot point crosses freely:
            // they hold nothing, and its pieces count on round the turns.)
            let held = |(u, v): (f64, f64)| match surface.chart() {
                Some(s) => {
                    let (u0, u1, v0, v1) = s.domain();
                    let (wu, wv) = wrap((u, v));
                    let piece = |x: f64, w: f64, span: f64, knots: &[f64]| {
                        let turns = if span.is_finite() {
                            ((x - w) / span).round() as i64
                        } else {
                            0
                        };
                        turns * knots.len() as i64 + knots.partition_point(|&k| k <= w) as i64
                    };
                    (
                        !spans.0.is_finite() && (u <= u0 || u >= u1),
                        !spans.1.is_finite() && (v <= v0 || v >= v1),
                        piece(u, wu, spans.0, &knots.0),
                        piece(v, wv, spans.1, &knots.1),
                    )
                }
                _ => (false, false, 0, 0),
            };
            let edge_uv = |t, near| {
                if let Some(trim) = trim {
                    let p = trim.curve.value(t);
                    Some(unwrap((p[0], p[1]), near))
                } else {
                    foot(
                        surface,
                        spans,
                        curve.value(t),
                        Some(wrap(near)),
                        kinks.as_ref().map(|k| (curve.derivative(t), k)),
                    )
                    .map(|q| unwrap(q, near))
                }
            };
            let corner = |(ta, pa): (f64, (f64, f64)), tb: f64| {
                let find = || {
                    let side = held(pa);
                    bisect_cut(ta, tb, |mid| {
                        edge_uv(mid, pa).is_some_and(|q| held(q) == side)
                    })
                };
                if let Some(cache) = cut_cache {
                    cache.borrow_mut().search(e, (ta, tb), pa, find)
                } else {
                    find()
                }
            };
            // Nodes are visited in walking order, so periodic parameters unwrap node by node.
            let mut edge_mass: Estimate = (0.0, 0.0);
            // Each panel's ends and its middle node, where the witness looks.
            let watched = trim.is_none()
                && walk_counts_for_mass()
                && WITNESS.with_borrow(|now| now.as_ref().is_some_and(|now| now.on));
            let middles = RefCell::new(Vec::new());
            let mut panels: Vec<net::WalkPanel> = Vec::new();
            let mut eval = |walk: Walk, a: f64, b: f64, locate_kinks: bool| {
                let mut met: Vec<(f64, (f64, f64))> =
                    Vec::with_capacity(if locate_kinks { 21 } else { 0 });
                let mut nodes = Vec::with_capacity(21);
                let (panel, mass) = kronrod_rule(
                    walk,
                    a,
                    b,
                    |walk, t, x, weight| {
                        let ((u, v), (du, dv)) = node(walk, t)?;
                        if watched && x == 0. {
                            middles.borrow_mut().push(((a, b), t, (u, v), (du, dv)));
                        }
                        nodes.push((t, (u, v), (du, dv)));
                        walk.swept += weight * (u - u_ref) * dv;
                        if locate_kinks {
                            met.push((t, (u, v)));
                        }
                        term(u, v, du, dv, weight)
                    },
                    rule,
                )?;
                // A split panel's first part starts where it did, and takes its place. The
                // rule's odd nodes are its Gauss nodes, which are the strip's.
                panels.pop_if(|p| p.ends.0 == a);
                panels.push(net::WalkPanel {
                    ends: (a, b),
                    nodes: nodes.into_iter().skip(1).step_by(2).collect(),
                });
                edge_mass.0 = edge_mass.0.max(mass.0);
                edge_mass.1 += mass.1;
                if !locate_kinks {
                    return Some((panel, None));
                }
                let kink = met
                    .windows(2)
                    .find(|w| held(w[0].1) != held(w[1].1))
                    .map(|w| (corner(w[0], w[1].0), false));
                // A turn between an end of the panel and the node beside it is beyond the rule's
                // reach: cgb217 face 34's edge 89 leaves the side v = 1 1.2e-5 before crossing the
                // knot line u = 0.25, where the walk splits, so the step off the side fell short of
                // the next panel's first node (2.2e-6 in v, 5e-5 of the face's area). The foot
                // point at each end is compared with the node beside it (a turn within round-off
                // of the end is the split's own).
                let unseen = || {
                    let (first, last) = (*met.first()?, *met.last()?);
                    [(first, a), (last, b)]
                        .into_iter()
                        .find_map(|((tn, pn), te)| {
                            let q = edge_uv(te, pn)?;
                            let t = (held(q) != held(pn)).then(|| corner((tn, pn), te))?;
                            ((t - te).abs() > 1e-9 * (b - a).abs()).then_some((t, true))
                        })
                };
                // (Only refinement splits, so a single pass need not look.)
                let kink = match surface.chart() {
                    Some(_) if kink.is_none() && floor.is_some() => unseen(),
                    _ => kink,
                };
                Some((panel, kink))
            };
            // Coming to the edge along a pole, the walk takes up the parameter along it on the
            // face's turn (the first edge, on the loop's), not the nearest.
            if let Some(step) = steps.get(k).copied().flatten() {
                let x = if step.along_u { last.0 } else { last.1 };
                let near = |y: f64| y - step.span * ((y - x) / step.span).round();
                let lifted = if !step.sided {
                    near(step.after)
                } else if k == 0 {
                    let lifted = near(step.after);
                    anchored = Some(lifted);
                    lifted
                } else {
                    step.lift(near(step.before))
                };
                if step.along_u {
                    last.0 = lifted;
                } else {
                    last.1 = lifted;
                }
            }
            let walk = Walk {
                last,
                next_anchor: 1,
                regular_seen: false,
                in_band: false,
                crossed: false,
                first: None,
                latest: None,
                swept: 0.0,
            };
            let mut cuts = if let Some(trim) = trim {
                let mut nodes = trim.nodes()?.to_vec();
                if !forward {
                    nodes.reverse();
                }
                nodes
            } else {
                curve_cuts(surface, curve, t0, t1)?
            };
            // A foot point that turns a corner between a cut and the node beside it (the rule's
            // nodes stop short of a panel's ends) leaves the turn inside that panel, unseen by
            // its error estimate (2.3e-4 of cgb203 face 3, whose edge leaves the surface's side
            // v = 1 within 1e-4 of its end): the edge is cut there too.
            if surface.chart().is_some() && cuts.len() >= 2 {
                let x = 0.5 * (1.0 + kronrod_nodes()[0].0);
                let at = |t: f64, near: (f64, f64)| edge_uv(t, near).map(|q| (t, q));
                let mut more = Vec::new();
                let mut feet = std::collections::HashMap::new();
                let mut near = last;
                for k in 0..cuts.len() {
                    let Some(here) = at(cuts[k], near) else {
                        continue;
                    };
                    feet.insert(cuts[k].to_bits(), here);
                    near = here.1;
                    let sides = [k.checked_sub(1), (k + 1 < cuts.len()).then_some(k + 1)];
                    for j in sides.into_iter().flatten() {
                        let inner = cuts[k] + x * (cuts[j] - cuts[k]);
                        let already_stalled = STALLED_FOOT.get();
                        let Some(i) = at(inner, here.1) else { continue };
                        if held(here.1) != held(i.1) {
                            let t = corner(i, cuts[k]);
                            // (A turn within round-off of the cut is the cut's own.)
                            if (t - cuts[k]).abs() > 1e-7 * (cuts[j] - cuts[k]).abs() {
                                more.push(t);
                            }
                        } else if !already_stalled
                            && STALLED_FOOT.get()
                            && trim.is_none()
                            && matches!(curve, Curve::Line { .. })
                            // The inversion can stay at the endpoint, or slide
                            // along its straight side during held-side refinement.
                            // In both cases prove clearance from the endpoint.
                            && match held(i.1) {
                                (false, false, _, _) => i.1 == here.1,
                                (true, false, _, _) => i.1.0 == here.1.0,
                                (false, true, _, _) => i.1.1 == here.1.1,
                                _ => false,
                            }
                            && clear_of_other_sides(
                                surface,
                                here.1,
                                curve.value(here.0),
                                curve.value(inner),
                            )
                        {
                            // Only this probe stalled. It supplied neither a node
                            // nor a cut, and the no-turn decision is robust.
                            STALLED_FOOT.set(false);
                        }
                    }
                }
                cuts.extend(more);
                cuts.sort_by(|a, b| {
                    if t1 < t0 {
                        b.total_cmp(a)
                    } else {
                        a.total_cmp(b)
                    }
                });
                cuts.dedup();
                // A panel whose ends lie more than degree + 1 knot spans apart in the parameter
                // the boundary integral runs over (v, with the inner integral along u) is halved
                // until none does (#622). One control point moves degree + 1 spans of the
                // surface, so a panel across many can sample none of a narrow feature of the
                // net: a pit one control point deep, four spans of a 57-span face wide, lay
                // between the 21 nodes of the panel left over once the refinement had split off
                // one span at a kink, and the solid was measured as if flat (64000 for 63983.38
                // mm³). Within degree + 1 spans the feature is wider than the panel's widest gap
                // between nodes (a sixth of it), and its error estimate sees it. (Cutting at
                // every knot line instead cost a gear's extruded flanks +50% of the part's
                // integration, along edges whose own knots fall between the surface's.) A knot
                // line of the other parameter only moves the inner integral's end.
                let reach = match surface.chart() {
                    Some(s) if inner_v => s.degree_u as u64 + 1,
                    Some(s) => s.degree_v as u64 + 1,
                    _ => u64::MAX,
                };
                // (A surface with no more spans than that along the parameter has nothing to
                // halve; the cuts' own foot points are those just found.)
                let (lines, closed) = if inner_v {
                    (knots.0.len(), spans.0.is_finite())
                } else {
                    (knots.1.len(), spans.1.is_finite())
                };
                let reach = if !closed && lines as u64 <= reach + 1 {
                    u64::MAX
                } else {
                    reach
                };
                let piece = |q: (f64, f64)| {
                    let h = held(q);
                    if inner_v { h.2 } else { h.3 }
                };
                let mut halves = Vec::new();
                let mut near = last;
                let mut prev: Option<(f64, (f64, f64))> = None;
                for &t in cuts.iter().filter(|_| reach < u64::MAX) {
                    let found = feet.get(&t.to_bits()).copied();
                    let Some(here) = found.or_else(|| at(t, prev.map_or(near, |p| p.1))) else {
                        prev = None;
                        continue;
                    };
                    near = here.1;
                    if let Some(start) = prev {
                        let mut stack = vec![(start, here, 0)];
                        while let Some((a, b, depth)) = stack.pop() {
                            if piece(a.1).abs_diff(piece(b.1)) > reach
                                && depth < 20
                                && halves.len() < MAX_PANELS
                            {
                                let mid = 0.5 * (a.0 + b.0);
                                if let Some(m) = at(mid, a.1) {
                                    halves.push(mid);
                                    stack.push((m, b, depth + 1));
                                    stack.push((a, m, depth + 1));
                                }
                            }
                        }
                    }
                    prev = Some(here);
                }
                if !halves.is_empty() {
                    cuts.extend(halves);
                    cuts.sort_by(|a, b| {
                        if t1 < t0 {
                            b.total_cmp(a)
                        } else {
                            a.total_cmp(b)
                        }
                    });
                    cuts.dedup();
                }
            }
            let (sum, excess, size, walk) = adaptive(&cuts, walk, floor, true, &mut eval)?;
            if watched {
                let origin = self.face_mass_origin(face)?;
                let origin = recentre.map_or(origin, |centre| geom::sub(origin, centre));
                let adds = |(u, v): (f64, f64), (du, dv): (f64, f64)| {
                    let (weight, span, end) = if inner_v {
                        (-du, spans.1, v)
                    } else {
                        (dv, spans.0, u)
                    };
                    if weight == 0. {
                        return Some([0.; 2]);
                    }
                    let line = surface_cuts(surface, span, inner_v, inner_ref, end)?;
                    let sum = integrate(&line, |s| {
                        let (u, v) = wrap(if inner_v { (u, s) } else { (s, v) });
                        let (p, su, sv) = point_and_partials(surface, u, v);
                        let n = geom::cross(su, sv);
                        Some([geom::norm(n), geom::dot(geom::sub(p, origin), n)])
                    })?;
                    Some(sum.map(|y| weight * y))
                };
                let middles = middles.borrow();
                let mut seen = [0.; 2];
                let mut loose = Vec::new();
                for (j, &((a, b), t, q, velocity)) in middles.iter().enumerate() {
                    // A panel halved afterwards is followed by its first piece, as
                    // [`adaptive`] visits them. In another order it would count as well, and
                    // refuse more.
                    if middles.get(j + 1).is_some_and(|next| next.0.0 == a) {
                        continue;
                    }
                    let point = (curve.value(t), curve.derivative(t));
                    let (u, v) = wrap(q);
                    let miss = geom::dist(surface.value(u, v), point.0);
                    if miss > LEAST_MISS {
                        loose.push(LooseFoot {
                            point: recentre.map_or(point.0, |by| geom::add(point.0, by)),
                            foot: (u, v),
                            miss,
                            run: geom::norm(point.1) * (b - a).abs(),
                        });
                    }
                    let found = self.witness(surface, spans, precision, point, ((u, v), miss));
                    let Some((other, moves)) = found else {
                        continue;
                    };
                    let both = adds(q, velocity).zip(adds(unwrap(other, q), moves));
                    for k in 0..2 {
                        let miss = both.map_or(f64::INFINITY, |(own, other)| {
                            ((other[k] - own[k]) * (b - a)).abs()
                        });
                        seen[k] += if miss.is_nan() { f64::INFINITY } else { miss };
                    }
                }
                WITNESS.with_borrow_mut(|now| {
                    if let Some(now) = now {
                        now.seen.insert((i, k), seen);
                        now.loose.insert((i, k), loose);
                    }
                });
            }
            // (A strip follows a trimmed edge's own curve.)
            if trim.is_none() {
                let inner = (inner_v, inner_ref);
                net::record_walk(face, (i, k), net::EdgeWalk { inner, panels });
            }
            mass_estimate.0 = mass_estimate.0.max(edge_mass.0);
            mass_estimate.1 += edge_mass.1;
            add((sum, excess, size, walk.swept));
            // Excess is a maximum over accepted leaves. The caller already refuses
            // this loop at the same fixed floor; no later edge can lower it.
            if floor.is_some_and(|floor| excess > floor) {
                return Some((total, mass_estimate));
            }
            last = walk.last;
            // The edge's exact ends, inverted from the nodes beside them; next to a collapsed
            // B-spline side an inversion can jump across it, so one far from where the node's
            // own motion leads is replaced by that extrapolation. An edge too short for its
            // interval to hold a node (its two ends invert to one curve parameter) stands where
            // the walk is.
            let still = (t0, last, (0.0, 0.0));
            let (t_first, p_first, v_first) = walk.first.unwrap_or(still);
            let (t_last, p_last, v_last) = walk.latest.unwrap_or(still);
            let end = |t: f64, from_t: f64, p: (f64, f64), vel: (f64, f64)| {
                let guess = (p.0 + (t - from_t) * vel.0, p.1 + (t - from_t) * vel.1);
                let step = (guess.0 - p.0).hypot(guess.1 - p.1);
                let exact = edge_uv(t, p);
                match exact {
                    Some(q) if (q.0 - guess.0).hypot(q.1 - guess.1) <= 10.0 * step + 1e-9 => q,
                    _ => guess,
                }
            };
            ends.push((
                end(t0, t_first, p_first, v_first),
                end(t1, t_last, p_last, v_last),
            ));
        }
        // The loop's last step, back to its first edge: lifted the face's way, it may end whole
        // turns from where that edge was taken up. That is a loop winding round the surface,
        // which only a boundary integral running over the parameter (not one taking it as the
        // inner integral's end) can read.
        let mut turns = 0.0;
        let sided = |step: &PoleStep| step.sided;
        if let (Some(step), Some(first)) =
            (steps.first().copied().flatten().filter(sided), anchored)
        {
            let x = if step.along_u { last.0 } else { last.1 };
            let from = step.before - step.span * ((step.before - x) / step.span).round();
            turns = ((step.lift(from) - first) / step.span).round();
            if turns != 0.0 && step.along_u != inner_v {
                return None;
            }
        } else if let Some(step) = steps.iter().flatten().find(|step| step.sided) {
            // Stepping elsewhere, the loop closes the nearest way back to its first edge, and
            // must not wind round the pole with the steps so lifted either.
            let x = |q: (f64, f64)| if step.along_u { q.0 } else { q.1 };
            let (first, last) = (x(ends.first()?.0), x(ends.last()?.1));
            let back = first - step.span * ((first - last) / step.span).round();
            if ((back - first) / step.span).round() != 0.0 && step.along_u != inner_v {
                return None;
            }
        }
        for k in 0..ends.len() {
            let from = ends[k].1;
            let to = unwrap(ends[(k + 1) % ends.len()].0, from);
            // Across a closed B-spline surface's seam the two ends are one point.
            let across = |x: f64, near: f64, span: f64| {
                if span.is_finite() {
                    x - span * ((x - near) / span).round()
                } else {
                    x
                }
            };
            let mut to = (across(to.0, from.0, spans.0), across(to.1, from.1, spans.1));
            // A step along a pole ends where the walk took the next edge up (whole turns on, back
            // to the first edge, for a winding loop).
            let next = (k + 1) % ends.len();
            if let Some(step) = steps.get(next).copied().flatten().filter(sided) {
                let at = ends[next].0;
                let turn = if next == 0 { turns * step.span } else { 0.0 };
                if step.along_u {
                    to.0 = at.0 + turn;
                } else {
                    to.1 = at.1 + turn;
                }
            }
            let (gu, gv) = (to.0 - from.0, to.1 - from.1);
            if gu.hypot(gv) < 1e-12 {
                continue;
            }
            if boundary.is_some() {
                let length = integrate(&[0., 1.], |t| {
                    let (u, v) = wrap((from.0 + gu * t, from.1 + gv * t));
                    spend_work()?;
                    let (su, sv) = surface.partials(u, v);
                    Some([geom::norm(geom::add(
                        geom::scale(su, gu),
                        geom::scale(sv, gv),
                    ))])
                })?[0];
                let precision = self.file_uncertainty().unwrap_or(0.) + geom::COORD_FLOOR;
                if !length.is_finite() || length > precision {
                    return None;
                }
            }
            let mut gap_mass: Estimate = (0.0, 0.0);
            let mut eval = |(): (), a: f64, b: f64, _: bool| {
                let (panel, mass) = kronrod_rule(
                    (),
                    a,
                    b,
                    |(), s, _, weight| term(from.0 + gu * s, from.1 + gv * s, gu, gv, weight),
                    rule,
                )?;
                gap_mass.0 = gap_mass.0.max(mass.0);
                gap_mass.1 += mass.1;
                Some((panel, None))
            };
            let pieces = (gu.hypot(gv).ceil() as usize).max(1);
            let (sum, excess, size, ()) =
                adaptive(&cuts(0.0, 1.0, pieces, &[])?, (), floor, true, &mut eval)?;
            mass_estimate.0 = mass_estimate.0.max(gap_mass.0);
            mass_estimate.1 += gap_mass.1;
            add((sum, excess, size, gv * (from.0 + 0.5 * gu - u_ref)));
            if floor.is_some_and(|floor| excess > floor) {
                return Some((total, mass_estimate));
            }
        }
        Some((total, mass_estimate))
    }

    /// +1 when the face lies to the left of loop *i* walked in its listed direction (so the
    /// walk runs anticlockwise round the face's parameter domain), −1 when to the right.
    ///
    /// A loop closed in parameter space has the face on its left when it runs anticlockwise
    /// round the outer boundary or clockwise round a hole; `swept` is the signed parameter area
    /// its walk encloses (the walk's own lift of the loop, so it agrees with the integrals). A
    /// loop running round a periodic direction (`None`) encloses nothing, so step either side
    /// of its longest edge used once by the face.
    pub(crate) fn loop_direction(&self, face: usize, i: usize, swept: Option<f64>) -> Option<f64> {
        self.direction_on(face, None, i, swept)
    }

    /// Whether loop *i* of *face* runs as its neighbours say: each of its edges is used, the
    /// other way round, by one loop of exactly one other face, and that face, not itself closed
    /// at both ends of a parameter, reads its own loop (by parity) running with its own sense.
    fn loop_corroborated(&self, face: usize, i: usize) -> bool {
        let edge_faces = self.edge_faces();
        // The face's poles: where its neighbours' domains may be pinched.
        let surface = &self.faces[face].surface;
        let poles: Vec<V3> = match surface {
            Surface::Freeform { surface: s, .. } => {
                let (u0, _, v0, _) = s.domain();
                collapsed_lines(surface)
                    .into_iter()
                    .map(|(along_u, c)| {
                        if along_u {
                            surface.value(u0, c)
                        } else {
                            surface.value(c, v0)
                        }
                    })
                    .collect()
            }
            _ => Vec::new(),
        };
        self.faces[face].loops[i].edges.iter().all(|&(e, forward)| {
            let others: Vec<usize> = edge_faces[e]
                .iter()
                .copied()
                .filter(|&f| f != face)
                .collect();
            let [other] = others[..] else {
                return false;
            };
            let uses: Vec<(usize, bool)> = self.faces[other]
                .loops
                .iter()
                .enumerate()
                .flat_map(|(k, lp)| lp.edges.iter().filter(|x| x.0 == e).map(move |x| (k, x.1)))
                .collect();
            let [(k, other_forward)] = uses[..] else {
                return false;
            };
            let (u, v) = collapsed_ends(&self.faces[other].surface);
            if other_forward == forward
                || u.iter().all(Option::is_some)
                || v.iter().all(Option::is_some)
            {
                return false;
            }
            let sense = if self.faces[other].reversed {
                -1.0
            } else {
                1.0
            };
            // Read along each edge, not only at its middle: a domain pinched where its edges'
            // middles meet (two lemons stacked on their axis, the side's two edges both halved
            // where the profile touches it) lies on both sides of an edge there (#660). The
            // pinches lie at the face's poles, so each edge is read far from them (read at a
            // quarter, half and three quarters of the whole edge, a stack of four lemons put
            // every reading on a pinch).
            self.direction_read(other, None, k, None, &[0.25, 0.5, 0.75], Some(&poles))
                == Some(sense)
        })
    }

    fn swept_direction(outer: bool, swept: f64) -> f64 {
        if outer == (swept > 0.) { 1. } else { -1. }
    }

    fn direction_on(
        &self,
        face: usize,
        boundary: Option<&DeclaredBoundary>,
        i: usize,
        swept: Option<f64>,
    ) -> Option<f64> {
        self.direction_read(face, boundary, i, swept, &[0.5], None)
    }

    /// [`Self::direction_on`], reading each edge (without `swept`) at each of the fractions `at`
    /// along it, or, given `avoid` (points where the domain may be pinched), at points chosen
    /// far from them: an edge tells only where every reading it gives agrees.
    fn direction_read(
        &self,
        face: usize,
        boundary: Option<&DeclaredBoundary>,
        i: usize,
        swept: Option<f64>,
        at: &[f64],
        avoid: Option<&[V3]>,
    ) -> Option<f64> {
        if let Some(swept) = swept {
            let (outer, _) = self.place_loops(face, boundary)?;
            return Some(Self::swept_direction(i == outer, swept));
        }
        let fc = &self.faces[face];
        let surface = &fc.surface;
        let spans = closed_spans(surface);
        let domain = self.domain_on(face, boundary)?;
        let uses = |e: usize| {
            fc.loops
                .iter()
                .flat_map(|l| &l.edges)
                .filter(|x| x.0 == e)
                .count()
        };
        let mut edges: Vec<(usize, bool)> = fc.loops[i]
            .edges
            .iter()
            .copied()
            .filter(|&(e, _)| uses(e) == 1)
            .collect();
        let length = |e: usize| {
            let edge = &self.edges[e];
            let points = boundary
                .and_then(|b| b.edges.get(&e))
                .and_then(|trim| trim.samples(surface, edge))
                .map_or(&edge.samples, |samples| &samples.points);
            points
                .windows(2)
                .map(|w| geom::dist(w[0], w[1]))
                .sum::<f64>()
        };
        edges.sort_by(|a, b| length(b.0).total_cmp(&length(a.0)));
        let (du_range, dv_range) = (domain.u_range(), domain.v_range());
        let scale = (du_range.1 - du_range.0)
            .max(dv_range.1 - dv_range.0)
            .max(1e-9);
        for &(e, forward) in &edges {
            let ed = &self.edges[e];
            let read = |at: f64| {
                let (u, v, mut du, mut dv, rising) = if let Some(trim) =
                    boundary.and_then(|b| b.edges.get(&e))
                {
                    let (a, b) = trim.interval;
                    let t = a + at * (b - a);
                    let (q, d) = trim.curve.value_and_derivative(t);
                    (q[0], q[1], d[0], d[1], b >= a)
                } else {
                    let (a, b) =
                        edge_interval(&ed.curve, ed.start, ed.end, ed.same_sense, ed.is_closed());
                    let t = a + at * (b - a);
                    let p = ed.curve.value(t);
                    let (u, v) = surface.parameters(p, None)?;
                    let (du, dv) = uv_velocity(surface, spans, u, v, p, ed.curve.derivative(t));
                    (u, v, du, dv, b >= a)
                };
                if rising != forward {
                    (du, dv) = (-du, -dv);
                }
                let norm = du.hypot(dv);
                if norm == 0.0 {
                    return None;
                }
                for step in [1e-6, 1e-4] {
                    let (nu, nv) = (-dv / norm * step * scale, du / norm * step * scale);
                    let left = domain.contains(u + nu, v + nv);
                    let right = domain.contains(u - nu, v - nv);
                    if left != right {
                        return Some(if left { 1.0 } else { -1.0 });
                    }
                }
                None
            };
            // Away from `avoid` (a surface's poles, where the domain may be pinched), the edge is
            // read where it lies far from them, chosen by geometry: at each 32nd of it and at a
            // quarter, half and three quarters of each knot span of a B-spline edge, kept where
            // the point lies at least a quarter as far from every pole as the farthest such point
            // does. (By parameter alone, a profile whose knot span near a pinch covers a
            // millionth of a radian put every reading of that span at the pinch, #660.)
            let fractions: Vec<f64> = match avoid {
                Some(poles) if boundary.is_none() && !poles.is_empty() => {
                    let (a, b) =
                        edge_interval(&ed.curve, ed.start, ed.end, ed.same_sense, ed.is_closed());
                    let (lo, hi) = (a.min(b), a.max(b));
                    let mut candidates: Vec<f64> = (1..32).map(|k| k as f64 / 32.0).collect();
                    if let Curve::Nurbs(n) = &ed.curve {
                        let mut points: Vec<f64> =
                            knots_on_interval(n.breaks(), ed.curve.period(), a, b)
                                .unwrap_or_default()
                                .into_iter()
                                .filter(|&k| k > lo && k < hi)
                                .collect();
                        points.extend([lo, hi]);
                        points.sort_by(f64::total_cmp);
                        points.dedup();
                        candidates.extend(
                            points
                                .windows(2)
                                .flat_map(|w| at.iter().map(move |&f| w[0] + f * (w[1] - w[0])))
                                .map(|t| (t - a) / (b - a)),
                        );
                    }
                    let clearance = |f: f64| {
                        let p = ed.curve.value(a + f * (b - a));
                        poles
                            .iter()
                            .map(|&q| geom::dist(p, q))
                            .fold(f64::INFINITY, f64::min)
                    };
                    let cleared: Vec<(f64, f64)> =
                        candidates.into_iter().map(|f| (f, clearance(f))).collect();
                    let far = cleared.iter().map(|c| c.1).fold(0.0, f64::max);
                    cleared
                        .into_iter()
                        .filter(|&(_, d)| d > 0.0 && d >= 0.25 * far)
                        .map(|c| c.0)
                        .collect()
                }
                _ => at.to_vec(),
            };
            let read: Vec<f64> = fractions.iter().filter_map(|&at| read(at)).collect();
            if let Some(&first) = read.first()
                && read.iter().all(|&d| d == first)
            {
                return Some(first);
            }
        }
        None
    }
}

fn centroid_density(p: V3, n: V3, length: f64) -> [f64; 26] {
    let q = geom::scale(p, length.recip());
    let qn = geom::dot(q, n);
    let mut out = [0.0; 26];
    out[0] = geom::norm(n);
    out[1..4].copy_from_slice(&n);
    out[13] = qn;
    for i in 0..3 {
        out[23 + i] = q[i] * qn;
        for j in 0..3 {
            out[14 + 3 * i + j] = q[i] * n[j];
        }
    }
    out
}

/// How far a solid's faces lie from the edges they share ([`Part::solid_gaps`]).
///
/// Each face ends on its own copy of an edge, which strays from the edge's 3D curve by up to the
/// file's tolerance. haecceity closes that gap by a thin strip on either side of the curve.
///
/// Small gaps on many faces can add up, and `largest_gap` alone does not show it. On a thin part
/// the volume can depend on the gaps far more than `surface_share` suggests: the strips of a plate
/// of 8 × 10 × 0.1 mm whose top lies 0.001 mm off its edges are 0.022% of its surface, but it has
/// 8.08 mm³ by its faces and 8.00 by its edges.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct SolidGaps {
    /// The furthest an edge's curve lies from one of its two faces, in mm, so the faces may lie
    /// apart by up to twice as much. It is 0 where nothing but round-off is found.
    ///
    /// It is no strict bound either way. It is taken at some points of each edge, and a narrow peak
    /// between them is missed, so it can be too small. On a sheet with a tight bend it can be much
    /// too small, because the widest place may lie at the bend between two points: on made-up
    /// hairpins it was as little as a ninth of the true gap.
    ///
    /// At each point it is the distance to the nearest place found on the face's surface: on a very
    /// thin bent sheet that can be the other side. Every place found is one of the surface, so if the
    /// search misses the nearest, the number is too large. Where the face has a curve of its own
    /// for the edge, given by the file, it is the distance from that to the edge. `None` where no
    /// edge joins two faces, as on a whole sphere.
    pub largest_gap: Option<f64>,
    /// The furthest a corner lies from an edge that ends at it, in mm: from the vertex's point to
    /// the nearest point of the edge's 3D curve. 0 does not say that the corners are closed. No
    /// limit is set on it by itself. But corners that are wide enough leave the solid open: then
    /// `surface_share` is `None` and there is no volume.
    ///
    /// A spline curve that stops short of its vertex shows here. A curve that runs on past it does
    /// not, nor does any line, circle or ellipse, which have no ends of their own: those show only
    /// how far beside them the vertex lies. Where another part of the curve passes closer to the
    /// vertex, the number is too small. Where a file has several vertices for one corner, the
    /// distance between them is not seen. `None` where the solid has no edge, or one that cannot be
    /// measured.
    pub largest_corner_gap: Option<f64>,
    /// The strips' share of the solid's area, as it is compared with the most that is allowed
    /// (1/500 at present): over that, the solid has no volume. Where the file declares voids the
    /// shells are also taken one by one, and this is the larger share.
    ///
    /// A closed solid has 0. `None` means that the share is not known, never that there is no gap:
    /// a face is missing, or the solid stays open with the strips or without, or the strips do not
    /// close it, or they do not run from the nearest places on its faces, or it cannot be measured,
    /// for a face has no area or an edge no strip. What lies along the edges that could not be
    /// measured is not in it. Whether strips close a solid is judged more strictly than its coordinates
    /// allow far from the origin, so a part can have a share near it and none metres away.
    /// On a very thin bent sheet the nearest place can be missed, and a share be told that should be
    /// `None`.
    ///
    /// A cavity's own volume ([`Part::shell_mass`]) has a tighter limit, 1/1,000 of the cavity's
    /// area. That is not in this number: it can be refused with this share below 1/500.
    pub surface_share: Option<f64>,
    /// How many edges could not be measured, and are missing from the largest gap and the share: an
    /// edge of one face only or of more than two, or of a face whose own copy of it is not known.
    /// An edge of one face only is beside a missing face, or drawn anew by the next one. A seam,
    /// an edge that one face uses twice, as every cylinder has, is left out and not counted here,
    /// so a gap along it is not seen.
    pub unmeasured_edges: usize,
}

/// A face's area, first and second moments.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct FaceMoments {
    pub area: f64,
    /// The area-weighted mean point of the face (on a curved face, generally off it).
    pub centroid: V3,
    /// ∬ n dA with n the outward unit normal: the face's projected area along each axis. Zero for
    /// a closed face (a whole sphere) and for a full cylinder band.
    pub area_vector: V3,
    /// Central second moments ∫ (pᵢ − centroidᵢ)(pⱼ − centroidⱼ) dA, in mm⁴.
    /// The inertia tensor is trace(second_moments) I − second_moments.
    pub second_moments: [[f64; 3]; 3],
}

impl Part {
    /// Signed orthogonal projected area and its centroid in space, along unit `direction`.
    /// This integrates `n·direction` rather than surface area. Overlapping sheets of a
    /// folded projection cancel. Used to measure a skin's adjoining edge-treatment strips.
    pub fn face_projected_moments(&self, face: usize, direction: V3) -> Option<(f64, V3)> {
        let projected = self.ungated_projected_moments(face, direction)?;
        // Of the mass, this walk is refined for the area vector's part along `direction` alone.
        let fits = self.cache[face].mass.get().is_none_or(|mass| {
            mass.terms.is_none_or(|[area, _, x, y, z]| {
                let along = geom::dot(direction, [x, y, z]).abs();
                self.keeps(face, area, projected.0.abs() - along)
            })
        });
        (fits && !self.withheld(face)).then_some(projected)
    }

    fn ungated_projected_moments(&self, face: usize, direction: V3) -> Option<(f64, V3)> {
        let fc = &self.faces[face];
        if matches!(fc.surface, Surface::Sphere { .. }) {
            return self
                .spherical_patch(face)?
                .projected(direction, fc.reversed);
        }
        let origin = self.face_mass_origin(face)?;
        let [area, x, y, z] = self.moment_integral(face, [4, 5, 6, 7, 8], false, |p, su, sv| {
            let n = geom::cross(su, sv);
            let w = geom::dot(n, direction);
            let q = geom::sub(p, origin);
            [
                w,
                w * q[0],
                w * q[1],
                w * q[2],
                geom::norm(n),
                geom::dot(p, n),
                n[0],
                n[1],
                n[2],
            ]
        })?;
        if !area.is_finite() || area.abs() <= f64::EPSILON {
            return None;
        }
        let centroid = geom::add(origin, [x / area, y / area, z / area]);
        centroid
            .iter()
            .all(|x| x.is_finite())
            .then_some((if fc.reversed { -area } else { area }, centroid))
    }

    /// The face's area, centroid, outward area vector and central second moments,
    /// by the same boundary quadrature as
    /// [`Part::face_mass`]; `None` where that cannot integrate the face, or finds them of
    /// another area than the face's mass.
    /// Cached, including `None`, for this immutable part's geometry and placement.
    pub fn face_moments(&self, face: usize) -> Option<FaceMoments> {
        let moments = self.face_moments_unpublished(face)?;
        let local = self.face_raw_moments(face).local?;
        self.fits_mass(face, &local).then_some(moments)
    }

    /// [`Part::face_moments`] also where they are of another area than the face's mass, which
    /// stands: for asking whether a face is measured and for a frame's origin, not for
    /// publication. `None` where the face has no mass, or a refused one.
    #[doc(hidden)]
    pub fn face_moments_unpublished(&self, face: usize) -> Option<FaceMoments> {
        // Integrated first: the moments publish the face's mass, whose sides the net reads.
        let moments = self.ungated_face_moments(face)?;
        (!self.withheld(face)).then_some(moments)
    }

    fn ungated_face_moments(&self, face: usize) -> Option<FaceMoments> {
        if self.integration_refused(face) {
            return None;
        }
        *self.cache[face]
            .moments
            .get_or_init(|| self.compute_face_moments(face))
    }

    /// A point on the face and a length scale for its offsets: a boundary vertex moves rigidly
    /// with the face, and existing edge samples give a cheap length scale without asking for
    /// extrema (which require surface inversion and can cost more than the integral itself on
    /// B-splines).
    fn moment_frame(&self, face: usize) -> Option<(V3, f64)> {
        let fc = &self.faces[face];
        if let Surface::Sphere { frame, radius } = fc.surface {
            return Some((frame.origin, radius));
        }
        let origin = fc.loops.iter().find_map(|lp| {
            lp.vertex
                .or_else(|| lp.edges.first().map(|&(e, _)| self.edges[e].start))
        });
        let Some(origin) = origin else {
            let (min, max) = self.closed_spline(face)?.control_bounds();
            return Some((geom::scale(geom::add(min, max), 0.5), geom::dist(min, max)));
        };
        let scale = fc
            .loops
            .iter()
            .flat_map(|lp| {
                lp.edges
                    .iter()
                    .flat_map(|&(e, _)| self.edges[e].samples.iter().copied())
                    .chain(lp.vertex)
            })
            .map(|p| {
                let d = geom::sub(p, origin);
                geom::dot(d, d)
            })
            .fold(0.0, f64::max)
            .sqrt();
        #[cfg(test)]
        let (origin, scale) = MOVED_FRAME.with(|m| match m.get() {
            Some((part, shift, factor)) if part == self as *const Part as usize => {
                (geom::add(origin, shift), scale * factor)
            }
            _ => (origin, scale),
        });
        (scale.is_finite() && scale > 0.0).then_some((origin, scale))
    }

    /// The face's one moment integration, shared by [`Part::face_moments`] and
    /// [`Part::volume_centroid`] (each used to run its own). Cached, including refusals.
    /// Components, all on the area scale for quadrature's error test:
    /// 0 area w; 1..4 n; 4..7 and 7..13 the first and second moments of w about the face's
    /// own `moment_frame` (dimensionless: offsets over its scale), the face-moment group;
    /// 13 q·n; 14..23 qᵢnⱼ; 23..26 qᵢ(q·n), with q the offset from the box centre over the
    /// part's length (see `volume_centroid`), the centroid group; 26 the flux p·n, integrated
    /// to select the mass boundary and not returned. Each consumer is refused only for its
    /// own group: when the joint integration is refused, each group is integrated alone
    /// (the other's components left zero, which no error test reads), as before they were
    /// shared. A group whose frame is unusable is left zero and its consumer refuses it.
    fn face_raw_moments(&self, face: usize) -> RawMoments {
        if self.integration_refused(face) {
            return RawMoments {
                local: None,
                centre: None,
            };
        }
        self.ensure_file_integrals(face);
        *self.cache[face]
            .raw_moments
            .get_or_init(|| self.compute_face_raw_moments(face))
    }

    fn compute_face_raw_moments(&self, face: usize) -> RawMoments {
        if matches!(self.faces[face].surface, Surface::Sphere { .. }) {
            let patch = self.spherical_patch(face);
            return RawMoments {
                local: patch.map(|p| p.local_moments()),
                centre: patch
                    .zip(self.integral_reference())
                    .and_then(|(p, (origin, length))| {
                        if p.needs_circular_centroid_check()
                            && self.material_boundary(face)?.iter().all(|&(edge, _)| {
                                matches!(self.edges[edge].curve, Curve::Circle { .. })
                            })
                        {
                            // Outside the closed-form tolerance, the UV flux
                            // integrates the local density directly, avoiding
                            // cancellation between large spherical moments.
                            // Its area must agree with the spatial patch so it
                            // cannot silently choose the complementary region.
                            self.raw_face_terms(face)?;
                            return self
                                .raw_group_integral(face, false, true)
                                .filter(|values| p.matches_area(values[0]));
                        }
                        Some(p.volume_moments(origin, length))
                    }),
            };
        }
        // Each group is integrated alone where the joint integral is refused, or is of another
        // area than the mass; where none is of the mass's, the first there was stays.
        let fits = |group: &[f64; 26]| self.fits_mass(face, group);
        let or_alone = |first: Option<[f64; 26]>, alone: &dyn Fn() -> Option<[f64; 26]>| {
            first.filter(fits).or_else(|| {
                let alone = alone();
                alone.filter(fits).or(first).or(alone)
            })
        };
        let joint = self.raw_group_integral(face, true, true);
        RawMoments {
            local: or_alone(joint, &|| {
                let alone = self.raw_group_integral(face, true, false);
                or_alone(alone, &|| self.local_spline_group(face))
            }),
            centre: or_alone(joint, &|| self.raw_group_integral(face, false, true)),
        }
    }

    /// The face-moment group (components 0..13 of [`Part::face_raw_moments`]) over the
    /// selected trim mass accepted, evaluated against the B-spline net translated to the
    /// group's own origin. A small trim far from the world origin can lose significant digits
    /// when the evaluator forms a world point and the density subtracts the origin; the
    /// translated net gives the offsets directly. The same UV boundary and error test apply.
    fn local_spline_group(&self, face: usize) -> Option<[f64; 26]> {
        let Surface::Freeform { surface, kind } = &self.faces[face].surface else {
            return None;
        };
        let (origin, scale) = self.moment_frame(face)?;
        let boundary = self.measured_boundary(face)?;
        let local = Surface::Freeform {
            surface: Box::new(surface.relative_to(origin)?),
            kind,
        };
        let values = self.integrate_boundary(
            face,
            Some(boundary),
            Some(&local),
            |offset, su, sv| {
                let n = geom::cross(su, sv);
                let w = geom::norm(n);
                let [x, y, z] = geom::scale(offset, 1.0 / scale);
                [
                    w,
                    n[0],
                    n[1],
                    n[2],
                    x * w,
                    y * w,
                    z * w,
                    x * x * w,
                    y * y * w,
                    z * z * w,
                    x * y * w,
                    x * z * w,
                    y * z * w,
                ]
            },
            IntegralRule {
                components: Components::Prefix(13),
                observe_mass: None,
            },
            &mut None,
            false,
        )?;
        let mut out = [0.0; 26];
        out[..13].copy_from_slice(&values);
        Some(out)
    }

    fn raw_group_integral(&self, face: usize, local: bool, centre: bool) -> Option<[f64; 26]> {
        let frame = self.moment_frame(face).filter(|_| local);
        let reference = if centre {
            self.integral_reference()
        } else {
            None
        };
        // Only the joint integration records a refusal: the per-group fallbacks, run after
        // it is refused, are other integrands under the same key.
        self.moment_integral::<27, 26>(face, [0, 26, 1, 2, 3], local && centre, |p, su, sv| {
            let n = geom::cross(su, sv);
            let w = geom::norm(n);
            let mut out = [0.0; 27];
            out[0] = w;
            out[1..4].copy_from_slice(&n);
            out[26] = geom::dot(p, n);
            if let Some((origin, scale)) = frame {
                let [x, y, z] = geom::scale(geom::sub(p, origin), 1.0 / scale);
                out[4..13].copy_from_slice(&[
                    x * w,
                    y * w,
                    z * w,
                    x * x * w,
                    y * y * w,
                    z * z * w,
                    x * y * w,
                    x * z * w,
                    y * z * w,
                ]);
            }
            if let Some((c0, length)) = reference {
                let q = geom::scale(geom::sub(p, c0), 1.0 / length);
                let qn = geom::dot(q, n);
                out[13] = qn;
                for i in 0..3 {
                    out[23 + i] = q[i] * qn;
                    for j in 0..3 {
                        out[14 + 3 * i + j] = q[i] * n[j];
                    }
                }
            }
            #[cfg(test)]
            POISONED_GROUP.with(|g| match g.get() {
                Some(true) if frame.is_some() => out[4] = f64::NAN,
                Some(false) if reference.is_some() => out[13] = f64::NAN,
                _ => {}
            });
            out
        })
    }

    fn compute_face_moments(&self, face: usize) -> Option<FaceMoments> {
        let fc = &self.faces[face];
        let (origin, scale) = self.moment_frame(face)?;
        let raw = self.face_raw_moments(face).local?;
        let [area, nx, ny, nz, mx, my, mz, xx, yy, zz, xy, xz, yz] =
            std::array::from_fn(|k| raw[k]);
        if area <= 0.0 || !area.is_finite() {
            return None;
        }
        let mean = [mx / area, my / area, mz / area];
        let second = [[xx, xy, xz], [xy, yy, yz], [xz, yz, zz]];
        let second_moments = std::array::from_fn(|i| {
            std::array::from_fn(|j| (second[i][j] - area * mean[i] * mean[j]) * scale * scale)
        });
        let centroid = geom::add(origin, geom::scale(mean, scale));
        let area_vector = [nx, ny, nz].map(|c| if fc.reversed { -c } else { c });
        if !centroid
            .iter()
            .chain(area_vector.iter())
            .chain(second_moments.iter().flatten())
            .all(|x| x.is_finite())
        {
            return None;
        }
        Some(FaceMoments {
            area,
            centroid,
            area_vector,
            second_moments,
        })
    }

    /// The volume and centre of mass of all the part's solids together (`BRepGProp::
    /// VolumeProperties` of the solids), or `None` as a whole where a face cannot be integrated,
    /// or its moments are withheld though its mass is not, or a solid is refused
    /// ([`Part::solid_volume_refused`]); a void's
    /// faces subtract, as in [`Part::solid_mass`]. Shallow spherical patches use the
    /// same local chart as [`Part::solid_inertia`] when accepted. If the chart declines,
    /// the volume and centroid fall back to the legacy integration.
    ///
    /// About a point c, the volume is ⅓∯ (p − c)·n dA and ∭ (p − c) dV is ¼∯ (p − c)((p − c)·n) dA
    /// (the divergence of (p − c)((p − c)·e) is 4(p − c)·e). Both fields turn with the part, so
    /// what the faces leave out where they do not quite close (cracks between B-spline faces)
    /// turns with it too, and depends on c only through c's place in the part: c is taken as
    /// the centroid itself, the fixed point of c ↦ c + moment(c)/volume(c), found from one pass
    /// over the faces (the moments about any c are a quadratic in c), and the volume is the one
    /// about it. The centroid then moves with the part: over the corpus and the fixtures, to 1e-9
    /// of the part's size under a generic rotation (`tests/frames.rs`), where measured about a
    /// fixed point it moved by up to 0.08 mm on parts with such cracks.
    ///
    /// On a solid left slightly open this volume can differ from [`Part::solid_mass`]'s, by up to
    /// 1.35e-4 of it on made-up thin sheets (measured on 23 December 2026).
    pub fn volume_centroid(&self) -> Option<(f64, V3)> {
        // The solids first: where one is refused there is nothing to integrate the moments for.
        if (0..self.solids.len()).any(|solid| self.solid_mass(solid).is_none()) {
            return None;
        }
        let centroid = self.volume_centroid_for_frame()?;
        (!self
            .solids
            .iter()
            .flat_map(|solid| &solid.faces)
            .any(|&face| self.withheld(face) || self.centre_in_doubt(face)))
        .then_some(centroid)
    }

    /// [`Part::volume_centroid`] to place the part's own frame by. It can be wrong where that
    /// one refuses: never publish it as a measurement.
    #[doc(hidden)]
    pub fn volume_centroid_for_frame(&self) -> Option<(f64, V3)> {
        // On refusal, recompute the whole result with the cached legacy moments.
        let centroid = self
            .chart_volume_centroid()
            .or_else(|| self.part_volume_centroid(false))?;
        (0..self.solids.len())
            .all(|solid| self.solid_mass_for_key(solid).is_some())
            .then_some(centroid)
    }

    fn chart_volume_centroid(&self) -> Option<(f64, V3)> {
        // A shallow single solid uses the same reference and file placement as
        // inertia. Aggregates use the part reference with per-solid chart limits.
        if let [solid] = &self.solids[..] {
            let faces = &solid.faces;
            if let Some(placement) = &self.integral_origin
                && self.boundary_policy != BoundaryPolicy::Recognition
                && placement.source.shallow_solid_reference(faces).is_some()
            {
                self.check_placed_centroid_faces(faces)?;
                let (volume, centre) = placement.source.chart_volume_centroid()?;
                return Some((volume, placement.place_point(centre)));
            }
            if let Some((origin, length)) = self.shallow_solid_reference(faces) {
                if Self::coarse_world_coordinates(origin, length) {
                    let local = self.rebase_solid_geometry(faces, origin)?;
                    let (volume, centre) = local.chart_volume_centroid()?;
                    return Some((volume, geom::add(origin, centre)));
                }
                let (volume, offset) = self.solid_centroid_flux(faces, (origin, length))?;
                return Some((volume, geom::add(origin, offset)));
            }
        }
        self.part_volume_centroid(true)
    }

    /// Fill the spline faces' caches of [`Part::face_raw_moments`] on several threads. Each
    /// face's integration is its own, so this changes when a face is measured, never its value.
    fn warm_spline_moments(&self) {
        // The work meter counts on its own thread, so metered work stays there.
        if work_meter_active() {
            return;
        }
        let mut faces: Vec<usize> = self
            .solids
            .iter()
            .flat_map(|solid| solid.faces.iter().copied())
            .filter(|&f| {
                matches!(self.faces[f].surface, Surface::Freeform { .. })
                    && self.cache[f].raw_moments.get().is_none()
            })
            .collect();
        faces.sort_unstable();
        faces.dedup();
        // On one thread the caller measures each face as it needs it, and stops at a refusal.
        if crate::hlr::threads_for(faces.len()) > 1 {
            crate::hlr::parallel(&faces, |face| {
                self.face_raw_moments(face);
            });
        }
    }

    fn part_volume_centroid(&self, use_chart: bool) -> Option<(f64, V3)> {
        let (c0, length) = self.integral_reference()?;
        self.warm_spline_moments();
        let (volume, offset) = self.centroid_flux(
            self.solids.iter().map(|solid| solid.faces.as_slice()),
            c0,
            length,
            |face, faces| {
                if use_chart && self.shallow_sphere(face, faces) {
                    self.shallow_sphere_centroid(face, (c0, length))
                } else {
                    self.face_raw_moments(face).centre
                }
            },
        )?;
        Some((volume, geom::add(c0, offset)))
    }

    fn coarse_world_coordinates(origin: V3, length: f64) -> bool {
        // Reserve a tenth of the 1e-9 integration tolerance for coordinate
        // resolution when evaluating projected boundary points in world space.
        origin.into_iter().map(f64::abs).fold(0.0, f64::max) * f64::EPSILON > 1e-10 * length
    }

    fn rebase_solid_geometry(&self, faces: &[usize], origin: V3) -> Option<Part> {
        // A complete single solid can be rebased once. Avoid copying an assembly
        // for each queried solid when its world coordinates are too coarse.
        if !self.is_part_reference(faces) {
            return None;
        }
        let mut placement = crate::step::IDENTITY;
        for (row, shift) in placement.iter_mut().zip(origin) {
            row[3] = -shift;
        }
        let local = self.transformed_geometry(&placement).ok()?;
        for &face in faces {
            self.raw_face_terms(face)?;
            let projected = self.cache[face].mass.get()?.method == BoundaryMethod::Projected;
            if projected {
                let _ = local.cache[face].declared.set(None);
            }
            // Re-resolve the same declarations in the local placement. Copying an
            // already resolved transfer would still evaluate its foreign carrier at
            // the original large coordinates before applying the translation.
            local.raw_face_terms(face)?;
            match (self.measured_boundary(face), local.measured_boundary(face)) {
                (None, None) => {}
                (Some(a), Some(b)) if a.edges.keys().eq(b.edges.keys()) => {}
                _ => return None,
            }
        }
        Some(local)
    }

    fn is_part_reference(&self, faces: &[usize]) -> bool {
        self.solids.len() == 1 && faces.len() == self.faces.len()
    }

    fn solid_integral_reference(&self, faces: &[usize]) -> Option<(V3, f64)> {
        if self.is_part_reference(faces) {
            return self.integral_reference();
        }
        // An unrelated body or sheet must not size a solid's chart.
        let mut bounds = geom::Bounds::empty();
        for &face in faces {
            let b = self.face_bounds(face);
            if b.diagonal().is_finite() {
                bounds.merge(&b);
            } else if let Surface::Sphere { frame, radius } = self.faces[face].surface {
                bounds.add(frame.origin.map(|x| x - radius));
                bounds.add(frame.origin.map(|x| x + radius));
            } else if let Some(surface) = self.closed_spline(face) {
                let (min, max) = surface.control_bounds();
                bounds.add(min);
                bounds.add(max);
            }
        }
        let length = bounds.diagonal();
        (length.is_finite() && length > 0.0).then_some((bounds.centre(), length))
    }

    fn shallow_sphere(&self, face: usize, faces: &[usize]) -> bool {
        let Surface::Sphere { radius, .. } = self.faces[face].surface else {
            return false;
        };
        // Test chords from a fixed boundary point instead of sizing the solid
        // in world axes. A single long chord rules out a shallow carrier.
        let mut points = faces.iter().flat_map(|&face| {
            self.faces[face].loops.iter().flat_map(|lp| {
                lp.edges
                    .iter()
                    .flat_map(|&(e, _)| {
                        let edge = &self.edges[e];
                        [edge.start, edge.end]
                            .into_iter()
                            .chain(edge.samples.iter().copied())
                    })
                    .chain(lp.vertex)
            })
        });
        let Some(anchor) = points.next() else {
            return false;
        };
        let limit = (radius * 0.25).powi(2);
        points.all(|p| {
            let d = geom::sub(p, anchor);
            geom::dot(d, d) < limit
        }) && self
            .material_boundary(face)
            .is_some_and(|rim| !rim.is_empty())
    }

    fn shallow_solid_reference(&self, faces: &[usize]) -> Option<(V3, f64)> {
        if faces.iter().any(|&f| self.shallow_sphere(f, faces))
            && self.spherical_cap_solid(faces).is_none()
        {
            return self.solid_integral_reference(faces);
        }
        None
    }

    fn shallow_sphere_centroid(
        &self,
        face: usize,
        (origin, length): (V3, f64),
    ) -> Option<[f64; 26]> {
        self.raw_face_terms(face)?;
        self.spherical_local_flux(face, (origin, [0.0; 3]), |p, n| {
            centroid_density(p, n, length)
        })
    }

    fn check_placed_centroid_faces(&self, faces: &[usize]) -> Option<()> {
        for &face in faces {
            if self.shallow_sphere(face, faces) {
                self.raw_face_terms(face)?;
            } else {
                self.sound_centre(face)?;
            }
        }
        Some(())
    }

    fn solid_centroid_flux(
        &self,
        faces: &[usize],
        (origin, length): (V3, f64),
    ) -> Option<(f64, V3)> {
        let only_solid = self.is_part_reference(faces);
        let remote = geom::norm(origin) > 32.0 * length;
        self.centroid_flux(std::iter::once(faces), origin, length, |face, faces| {
            if self.shallow_sphere(face, faces) {
                return self.shallow_sphere_centroid(face, (origin, length));
            }
            let raw = self.sound_centre(face)?;
            if only_solid && !remote {
                return Some(raw);
            }
            if matches!(self.faces[face].surface, Surface::Sphere { .. }) {
                return Some(self.spherical_patch(face)?.volume_moments(origin, length));
            }
            let local = remote.then(|| self.local_face_surface(face, origin));
            let reference = if remote { [0.0; 3] } else { origin };
            self.accepted_face_integral(face, local.as_ref(), |p, su, sv| {
                centroid_density(geom::sub(p, reference), geom::cross(su, sv), length)
            })
        })
    }

    /// `density` over the boundary the face's mass accepted; its first component is the area's,
    /// which must be the mass's here too ([`Self::fits_mass`]).
    fn accepted_face_integral<const N: usize>(
        &self,
        face: usize,
        local_surface: Option<&Surface>,
        density: impl Fn(V3, V3, V3) -> [f64; N],
    ) -> Option<[f64; N]> {
        let mass = *self.cache[face].mass.get()?;
        let kept = |sum: &[f64; N]| self.keeps_area(face, mass.terms, sum[0]);
        let components = Components::Prefix(N);
        if mass.method == BoundaryMethod::CertifiedPatch
            && let Some(sum) = refuse_on_stall(|| {
                self.integrate_preferred_face(face, &density, components, false, local_surface)
            })
        {
            return Some(sum).filter(kept);
        }
        self.integrate_boundary(
            face,
            self.measured_boundary(face),
            local_surface,
            density,
            IntegralRule {
                components,
                observe_mass: None,
            },
            &mut None,
            false,
        )
        .filter(kept)
    }

    // Integrated about c0 for conditioning: with q = p − c0,
    // s = ∯ q·n, m = ∯ n, a[i][j] = ∯ qᵢ nⱼ, b = ∯ q (q·n).
    fn centroid_flux<'a>(
        &self,
        shells: impl Iterator<Item = &'a [usize]>,
        c0: V3,
        length: f64,
        raw: impl Fn(usize, &[usize]) -> Option<[f64; 26]>,
    ) -> Option<(f64, V3)> {
        let (mut s, mut m, mut a, mut b) = (0.0, [0.0; 3], [[0.0; 3]; 3], [0.0; 3]);
        for faces in shells {
            if let Some((volume, centre)) = self.spherical_cap_solid(faces) {
                s += 3.0 * volume;
                for i in 0..3 {
                    a[i][i] += volume;
                    b[i] += 4.0 * volume * (centre[i] - c0[i]);
                }
                continue;
            }
            for &face in faces {
                let fc = &self.faces[face];
                let sense = if fc.reversed { -1.0 } else { 1.0 };
                // The flux and its moments are on the area scale. Restore physical units
                // after quadrature; the fixed point below uses mm.
                let f = raw(face, faces)?;
                s += sense * f[13] * length;
                for i in 0..3 {
                    m[i] += sense * f[1 + i];
                    b[i] += sense * f[23 + i] * length * length;
                    for j in 0..3 {
                        a[i][j] += sense * f[14 + 3 * i + j] * length;
                    }
                }
            }
            // The strips closing the shell (#670), already signed outward.
            // Their moments are in mm, as the faces' are once restored.
            for (sign, strip) in self.shell_closure(faces).into_iter().flatten() {
                let (flux, first, moment) = strip.centroid_moments(c0);
                s += sign * flux;
                for i in 0..3 {
                    m[i] += sign * strip.area()[i];
                    b[i] += sign * moment[i];
                    for j in 0..3 {
                        a[i][j] += sign * first[i][j];
                    }
                }
            }
        }
        // About c = c0 + d: volume (s − d·m)/3, moment (b − a d − s d + d (d·m))/4.
        let volume = |d: V3| (s - geom::dot(d, m)) / 3.0;
        let moment = |d: V3| {
            let (dm, ad) = (geom::dot(d, m), [0, 1, 2].map(|i| geom::dot(a[i], d)));
            [0, 1, 2].map(|i| (b[i] - ad[i] - s * d[i] + d[i] * dm) / 4.0)
        };
        let mut d = [0.0; 3];
        for _ in 0..50 {
            let step = moment(d).map(|x| x / volume(d));
            d = geom::add(d, step);
            if geom::norm(step) <= 1e-15 * (1.0 + geom::norm(d)) {
                break;
            }
        }
        Some((volume(d), d))
    }

    fn integral_reference(&self) -> Option<(V3, f64)> {
        *self.integral_reference.get_or_init(|| {
            let mut bounds = self.bounds();
            let length = geom::dist(bounds.min, bounds.max);
            if !(length.is_finite() && length > 0.0) {
                // A seam-free closed face can have no vertices from which to size
                // the moment integrals. Its carrier still supplies a scale.
                for (face, fc) in self.faces.iter().enumerate() {
                    if let Surface::Sphere { frame, radius } = fc.surface {
                        bounds.add(frame.origin.map(|x| x - radius));
                        bounds.add(frame.origin.map(|x| x + radius));
                    } else if let Some(surface) = self.closed_spline(face) {
                        let (min, max) = surface.control_bounds();
                        bounds.add(min);
                        bounds.add(max);
                    }
                }
            }
            let length = geom::dist(bounds.min, bounds.max);
            (length.is_finite() && length > 0.0).then_some((bounds.centre(), length))
        })
    }

    /// A borrowed transform keeps resolved source data and any completed integrations.
    /// In-flight and unqueried faces start cold in the new source, with independent caches.
    pub(super) fn copy_integral_source(&self) -> Part {
        let source = self.fresh_copy();
        let measured = self.boundary_policy == BoundaryPolicy::Recognition
            && self.integration_budget.is_some();
        for (from, to) in self.cache.iter().zip(&source.cache) {
            let carried = measured && from.file_integrals_carried.get().is_some();
            if let Some(raw) = from.raw_moments.get() {
                let _ = to.raw_moments.set(*raw);
            }
            if let Some(mass) = from.mass.get() {
                let _ = to.mass.set(*mass);
            }
            // A carried mass keeps the round-off it was measured with (#616).
            if let Some(&round_off) = from.recentred.get() {
                let _ = to.recentred.set(round_off);
            }
            if let Some(sides) = from.sides.get() {
                let _ = to.sides.set(sides.clone());
            }
            if let Some(patch) = from.sphere_patch.get() {
                let _ = to.sphere_patch.set(patch.clone());
            }
            if carried {
                let _ = to.file_integrals_carried.set(());
            }
            from.carry_refusals(to);
        }
        source
    }

    pub(super) fn placed_integral_origin(
        &self,
        placement: &crate::step::Placement,
    ) -> IntegralOrigin {
        // Once measured, later transforms keep the budget verdict and carry
        // those cached integrals from the placement in which they were metered.
        match &self.integral_origin {
            Some(origin)
                if self.boundary_policy != BoundaryPolicy::Recognition
                    || self.integration_budget.is_none()
                    || origin.source.integration_budget.is_some() =>
            {
                origin.placed(placement)
            }
            _ => IntegralOrigin::new(self.copy_integral_source(), *placement),
        }
    }

    fn ensure_file_integrals(&self, face: usize) {
        if let Some(origin) = &self.integral_origin {
            self.cache[face].file_integrals_carried.get_or_init(|| {
                let source = &origin.source;
                if source.integration_refused(face) {
                    return;
                }
                // Select the STEP trim in file coordinates. When recognition
                // selects projection, integrate in the caller's coordinates
                // even while the work meter runs. A later transform can carry
                // integrals that were already measured under a budget.
                if self.boundary_policy == BoundaryPolicy::Recognition
                    && source.integration_budget.is_none()
                    && source.declared_boundary(face).is_none()
                {
                    let _ = self.cache[face].declared.set(None);
                    return;
                }
                source.carry_face_integrals(self, face, &origin.placement, true);
            });
        }
    }

    /// Carry this part's face integrals into `moved`, the same part after the proper rigid
    /// motion `at` (p ↦ Rp + t; [`Part::transformed_carrying_integrals`]), so they are not
    /// integrated again. Every
    /// integrand is built from the position p and the natural normal n = sᵤ × sᵥ over the same
    /// parameter domain, and with R orthonormal and det R = +1, n ↦ Rn and |n| is unchanged, so
    /// each carried integral is an exact function of the old ones and the motion (round-off
    /// apart; quadrature visits the same parameter nodes):
    /// - area ∬|n| is invariant, the area vector ∬n turns by R, and the flux ∬p·n gains t·R∬n;
    /// - the face-moment group, about the face's `moment_frame` (o, s) and now (o′, s′), with
    ///   e = Ro + t − o′: M₁′ = (sRM₁ + eA)/s′ and M₂′ = (s²RM₂Rᵀ + s(RM₁eᵀ + eM₁ᵀRᵀ) + Aeeᵀ)/s′²
    ///   (the parallel-axis terms; e is round-off, as o is a boundary vertex);
    /// - the centroid group, about the box centre c₀ over the length L and now (c₀′, L′), with
    ///   d = Rc₀ + t − c₀′ (not small: an axis-aligned box changes as the part turns):
    ///   s′ = (Ls + d·Rm)/L′, a′ = (L RaRᵀ + d(Rm)ᵀ)/L′ and
    ///   b′ = (L²Rb + L RaRᵀd + Ls d + (d·Rm) d)/L′².
    ///
    /// Every face's shared integration is carried (integrated first where it is missing),
    /// except a face the integration budget refused; with it
    /// go the mass it selected (and its boundary authority) and the face's along-v refusals.
    /// Derived face moments are rebuilt from the carried group. A refused group, or one whose
    /// reference exists in only one of the two parts, carries nothing for that face: it
    /// integrates again. A placement that is not a proper rotation carries nothing.
    pub(super) fn carry_integrals(&self, moved: &Part, at: &crate::step::Placement) {
        if crate::step::validate_placement(at).is_err() || moved.faces.len() != self.faces.len() {
            return;
        }
        for face in 0..self.faces.len() {
            if !self.integration_refused(face) {
                self.carry_face_integrals(moved, face, at, false);
            }
        }
    }

    fn carry_face_integrals(
        &self,
        moved: &Part,
        face: usize,
        at: &crate::step::Placement,
        from_file: bool,
    ) {
        let turn = |v: V3| at.map(|r| r[0] * v[0] + r[1] * v[1] + r[2] * v[2]);
        let shift = at.map(|r| r[3]);
        let turn_matrix = |m: [[f64; 3]; 3]| -> [[f64; 3]; 3] {
            // R m Rᵀ
            let rm: [[f64; 3]; 3] = std::array::from_fn(|i| {
                std::array::from_fn(|j| (0..3).map(|k| at[i][k] * m[k][j]).sum())
            });
            std::array::from_fn(|i| {
                std::array::from_fn(|j| (0..3).map(|k| rm[i][k] * at[j][k]).sum::<f64>())
            })
        };
        let (from, to) = (&self.cache[face], &moved.cache[face]);
        if let Surface::Sphere { frame, .. } = moved.faces[face].surface {
            if let Some(patch) = self.spherical_patch(face) {
                self.carry_declared_boundary(face, to, at);
                let patch = patch.transformed(frame.origin, turn, turn_matrix);
                let _ = to.sphere_patch.set(Some(Box::new(patch)));
            }
            return;
        }
        let centres = self.integral_reference().zip(moved.integral_reference());
        let raw = self.face_raw_moments(face);
        self.carry_declared_boundary(face, to, at);
        let common = |raw: &[f64; 26]| {
            let mut out = [0.0; 26];
            out[0] = raw[0];
            out[1..4].copy_from_slice(&turn([raw[1], raw[2], raw[3]]));
            out
        };
        let local = raw.local.and_then(|local| {
            let mut new_local = common(&local);
            match (self.moment_frame(face), moved.moment_frame(face)) {
                (Some((o, s)), Some((o2, s2))) => {
                    let area = local[0];
                    let m1 = turn([local[4], local[5], local[6]]);
                    let [xx, yy, zz, xy, xz, yz] = std::array::from_fn(|k| local[7 + k]);
                    let m2 = turn_matrix([[xx, xy, xz], [xy, yy, yz], [xz, yz, zz]]);
                    let e = geom::sub(geom::add(turn(o), shift), o2);
                    let first: V3 = std::array::from_fn(|i| (s * m1[i] + e[i] * area) / s2);
                    let second = |i: usize, j: usize| {
                        (s * s * m2[i][j] + s * (m1[i] * e[j] + e[i] * m1[j]) + area * e[i] * e[j])
                            / (s2 * s2)
                    };
                    new_local[4..7].copy_from_slice(&first);
                    new_local[7..13].copy_from_slice(&[
                        second(0, 0),
                        second(1, 1),
                        second(2, 2),
                        second(0, 1),
                        second(0, 2),
                        second(1, 2),
                    ]);
                }
                // No frame in either: the group is unused (`compute_face_moments` refuses).
                (None, None) => {}
                _ => return None,
            }
            Some(new_local)
        });
        let centre = raw
            .centre
            .zip(centres)
            .map(|(centre, ((c0, length), (c1, length1)))| {
                let mut new_centre = common(&centre);
                let m = [new_centre[1], new_centre[2], new_centre[3]];
                let s = centre[13];
                let a = turn_matrix(std::array::from_fn(|i| {
                    std::array::from_fn(|j| centre[14 + 3 * i + j])
                }));
                let b = turn([centre[23], centre[24], centre[25]]);
                let d = geom::sub(geom::add(turn(c0), shift), c1);
                let dm = geom::dot(d, m);
                let ad = [0, 1, 2].map(|i| geom::dot(a[i], d));
                new_centre[13] = (length * s + dm) / length1;
                for i in 0..3 {
                    for j in 0..3 {
                        new_centre[14 + 3 * i + j] = (length * a[i][j] + d[i] * m[j]) / length1;
                    }
                    new_centre[23 + i] =
                        (length * length * b[i] + length * ad[i] + length * s * d[i] + dm * d[i])
                            / (length1 * length1);
                }
                new_centre
            });
        let complete = local.is_some() && centre.is_some();
        if complete || !self.measure_trims.is_empty() {
            if from_file || local.is_some() || centre.is_some() {
                let _ = to.raw_moments.set(RawMoments { local, centre });
            }
            if let Some(mass) = from.mass.get() {
                let terms = mass.terms.map(|[area, flux, nx, ny, nz]| {
                    let n = turn([nx, ny, nz]);
                    [area, flux + geom::dot(shift, n), n[0], n[1], n[2]]
                });
                let _ = to.mass.set(FaceMass {
                    terms,
                    method: mass.method,
                    refused: mass.refused,
                });
            }
            if let Some(&round_off) = from.recentred.get() {
                let _ = to.recentred.set(round_off);
            }
            if let Some(sides) = from.sides.get() {
                let _ = to.sides.set(sides.clone());
            }
        }
        if complete {
            from.carry_refusals(to);
        }
    }
}

/// A lower bound on the distance from *p* to a face on *surface* within *bounds*: the distance
/// to the whole analytic surface, or else to the box (`Part::void_misplaced`, #609).
fn clearance(surface: &Surface, bounds: &geom::Bounds, p: V3) -> f64 {
    use geom::{dot, norm, sub};
    let local = |frame: &geom::Frame| {
        let d = sub(p, frame.origin);
        let z = dot(d, frame.z);
        (norm(sub(d, geom::scale(frame.z, z))), z, norm(d))
    };
    let to_box = || {
        let d = [0, 1, 2].map(|k| (bounds.min[k] - p[k]).max(p[k] - bounds.max[k]).max(0.0));
        norm(d)
    };
    match surface {
        Surface::Plane { frame } => dot(sub(p, frame.origin), frame.z).abs(),
        Surface::Cylinder { frame, radius } => (local(frame).0 - radius).abs(),
        Surface::Sphere { frame, radius } => (local(frame).2 - radius).abs(),
        Surface::Cone {
            frame,
            radius,
            semi_angle,
        } => {
            let (rho, z, _) = local(frame);
            let (s, c) = semi_angle.sin_cos();
            // The two lines of the double cone in the half-plane through p.
            ((rho * c - z * s - radius * c).abs()).min((rho * c + z * s + radius * c).abs())
        }
        Surface::Torus {
            frame,
            major,
            minor,
        } => {
            let (rho, z, _) = local(frame);
            ((rho - major).hypot(z) - minor).abs()
        }
        _ => to_box(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stalled_cut_bisection_preserves_the_fixed_round_result() {
        use std::cell::Cell;

        for (start, end) in [(0.0, 1.0), (1.0, 0.0), (-0.0, 0.0), (1e8, 1e8 + 0.01)] {
            for split in [start, 0.37 * start + 0.63 * end, end] {
                // A failed projection at the split takes the existing false branch.
                let before = |t: f64| t != split && (t < split) == (start < end);
                let (mut lo, mut hi) = (start, end);
                for _ in 0..60 {
                    let mid = 0.5 * (lo + hi);
                    if before(mid) {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                let original = 0.5 * (lo + hi);
                let calls = Cell::new(0);
                let cut = bisect_cut(start, end, |t| {
                    calls.set(calls.get() + 1);
                    before(t)
                });
                assert_eq!(cut.to_bits(), original.to_bits());
                assert!(calls.get() <= 60);
                if start >= 1e8 {
                    assert!(calls.get() < 60);
                }
            }
        }
    }

    #[test]
    fn cut_search_cache_requires_the_same_edge_bracket_and_seed_bits() {
        let mut cache = CutCache::default();
        let first = cache.search(2, (0.0, 1.0), (1.0, 2.0), || -0.0);
        let again = cache.search(2, (0.0, 1.0), (1.0, 2.0), || unreachable!());
        assert_eq!(first.to_bits(), again.to_bits());
        for (edge, bracket, seed) in [
            (3, (0.0, 1.0), (1.0, 2.0)),
            (2, (1.0, 0.0), (1.0, 2.0)),
            (2, (-0.0, 1.0), (1.0, 2.0)),
            (2, (0.0, 1.0), (1.0, 2.0f64.next_up())),
        ] {
            assert_eq!(cache.search(edge, bracket, seed, || 0.5), 0.5);
        }
        for edge in 4..(MAX_CACHED_CUTS + 4) {
            cache.search(edge, (0.0, 1.0), (1.0, 2.0), || 0.0);
        }
        assert_eq!(cache.cuts.len(), MAX_CACHED_CUTS);
        assert_eq!(
            cache
                .search(2, (0.0, 1.0), (1.0, 2.0), || unreachable!())
                .to_bits(),
            first.to_bits()
        );
        assert_eq!(
            cache.search(usize::MAX, (0.0, 1.0), (1.0, 2.0), || 0.25),
            0.25
        );
        assert_eq!(
            cache.search(usize::MAX, (0.0, 1.0), (1.0, 2.0), || 0.75),
            0.75
        );
        assert_eq!(cache.cuts.len(), MAX_CACHED_CUTS);
    }

    #[test]
    fn mass_convergence_is_independent_of_moment_density() {
        // The requested moments are constant, but a mass flux oscillates. Checking only
        // the moments would accept this panel and lose the standalone mass refusal.
        let (panel, mass) = kronrod_rule(
            (),
            0.0,
            1.0,
            |(), t, _, _| Some([1.0, 1.0, (100.0 * t).sin(), 0.0, 0.0, 0.0]),
            IntegralRule {
                components: Components::Prefix(2),
                observe_mass: Some([0, 2, 3, 4, 5]),
            },
        )
        .unwrap();
        assert!(panel.1 < 1e-14);
        assert!(mass.0 > 1e-6);
        assert_eq!(mass.1, panel.2);
    }

    #[test]
    fn gauss_rule_is_exact_for_polynomials() {
        let pi = std::f64::consts::PI;
        let [x7, s] = integrate(&cuts(0.0, pi, 3, &[1.0]).unwrap(), |x| {
            Some([x.powi(7), x.sin()])
        })
        .unwrap();
        assert!((x7 - pi.powi(8) / 8.0).abs() < 1e-11);
        assert!((s - 2.0).abs() < 1e-15);
        assert_eq!(
            cuts(2.0, 0.0, 2, &[0.5, 3.0]),
            Some(vec![2.0, 1.0, 0.5, 0.0])
        );
        // Past the bound the integral is refused, not coarsened (#52).
        assert_eq!(cuts(0.0, 1e300, usize::MAX, &[]), None);
        assert!(cuts(0.0, 1.0, MAX_PANELS, &[]).is_some());
    }

    #[test]
    fn kronrod_rule_and_its_gauss_rule_are_exact_to_their_degrees() {
        // The 21-point Kronrod rule integrates degree 31 exactly, its 10-point Gauss rule 19.
        let (sum, error, _, ()) = kronrod((), -1.0, 1.0, |(), x| Some([x.powi(30)])).unwrap();
        assert!((sum[0] - 2.0 / 31.0).abs() < 1e-15);
        assert!(error > 1e-6);
        let (sum, error, _, ()) = kronrod((), 0.0, 2.0, |(), x| Some([x.powi(19)])).unwrap();
        assert!((sum[0] - 2f64.powi(20) / 20.0).abs() < 1e-9);
        assert!(error < 1e-9);
        // Halving where the integrand turns a corner: |x − 1/3| on [0, 1].
        let mut eval = |(): (), a: f64, b: f64, _: bool| {
            let panel = kronrod((), a, b, |(), x| Some([(x - 1.0 / 3.0).abs()]))?;
            Some((panel, None))
        };
        let (sum, ..) = adaptive(&[0.0, 1.0], (), Some(0.0), false, &mut eval).unwrap();
        assert!((sum[0] - 5.0 / 18.0).abs() < 1e-9);
        let mut split = |(): (), a: f64, b: f64, _: bool| {
            let panel = kronrod((), a, b, |(), x| Some([(x - 1.0 / 3.0).abs()]))?;
            Some((panel, Some((1.0 / 3.0, false))))
        };
        let (sum, ..) = adaptive(&[0.0, 1.0], (), Some(0.0), false, &mut split).unwrap();
        assert!((sum[0] - 5.0 / 18.0).abs() < 1e-15);
    }

    #[test]
    fn moments_can_need_refinement_when_area_is_constant() {
        let mut eval = |(): (), a: f64, b: f64, _: bool| {
            Some((
                kronrod((), a, b, |(), x| Some([1.0, (100.0 * x).cos()]))?,
                None,
            ))
        };
        let (_, error, _, ()) = eval((), -1.0, 1.0, false).unwrap().0;
        assert!(
            error > 1e-3,
            "the constant area must not hide the moment error"
        );
        let (sum, error, _, ()) =
            adaptive(&[-1.0, 1.0], (), Some(1e-12), false, &mut eval).unwrap();
        assert!((sum[0] - 2.0).abs() < 1e-14);
        assert!((sum[1] - 2.0 * 100f64.sin() / 100.0).abs() < 1e-12);
        assert!(error < 1e-12);
    }

    /// A kink named just inside every panel, never resolved (as an inversion jumping between
    /// branches along a boundary names one, MFInstSeg 20221123_142528_16681's face 15): the
    /// interval's kink budget bounds the panels, where a per-panel one let both halves of every
    /// split spend it again.
    #[test]
    fn a_kink_named_in_every_panel_spends_one_budget() {
        let mut evals = 0usize;
        let mut eval = |(): (), a: f64, b: f64, _: bool| {
            evals += 1;
            let w = (b - a).abs();
            Some((([b - a], w, w, ()), Some((a + 1e-3 * (b - a), false))))
        };
        adaptive(&[0.0, 1.0], (), Some(0.0), false, &mut eval).unwrap();
        assert!(
            evals <= (MAX_KINKS + 1) << (MAX_DEPTH + 1),
            "{evals} panels"
        );
    }
    #[test]
    fn unused_kink_locations_do_not_change_quadrature_or_walk_state() {
        let run = |floor, always_locate| {
            let (mut located, mut panels) = (0usize, 0usize);
            let mut eval = |state: usize, a: f64, b: f64, requested: bool| {
                panels += 1;
                let kink = (always_locate || requested).then(|| {
                    located += 1;
                    (a + 1e-3 * (b - a), false)
                });
                let width = (b - a).abs();
                Some((([b - a], width, width, state + 1), kink))
            };
            let answer = adaptive(&[0.0, 1.0], 0, floor, false, &mut eval).unwrap();
            (answer, located, panels)
        };
        for floor in [None, Some(0.0)] {
            let eager = run(floor, true);
            let requested = run(floor, false);
            assert_eq!(eager.0.0.map(f64::to_bits), requested.0.0.map(f64::to_bits));
            assert_eq!(eager.0.1.to_bits(), requested.0.1.to_bits());
            assert_eq!(eager.0.2.to_bits(), requested.0.2.to_bits());
            assert_eq!(eager.0.3, requested.0.3);
            assert_eq!(eager.2, requested.2, "same quadrature panels");
            assert!(requested.1 < eager.1);
            // A location rounded onto an endpoint spends no split budget, so the
            // number of requested locations need not be bounded by MAX_KINKS.
            if floor.is_none() {
                assert_eq!(requested.1, 0);
            } else {
                assert!(requested.1 > 0);
            }
        }
    }

    fn moment_bits(m: FaceMoments) -> Vec<u64> {
        std::iter::once(m.area)
            .chain(m.centroid)
            .chain(m.area_vector)
            .chain(m.second_moments.into_iter().flatten())
            .map(f64::to_bits)
            .collect()
    }

    #[test]
    fn moments_reuse_complete_results_and_invalidate_on_motion() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/rejected_cylinder.step");
        let part = crate::step::read_step_file(&path).unwrap();
        for face in 0..part.faces.len() {
            assert!(part.cache[face].moments.get().is_none());
            let direct = part.compute_face_moments(face).map(moment_bits);
            let first = part.face_moments(face).map(moment_bits);
            assert_eq!(first, direct);
            assert!(part.cache[face].moments.get().is_some());
            assert_eq!(part.face_moments(face).map(moment_bits), first);
        }
        let mut placement = crate::step::IDENTITY;
        placement[0][3] = 127.0;
        placement[1][3] = -43.0;
        let moved = part.transformed(&placement).unwrap();
        for face in 0..moved.faces.len() {
            assert!(moved.cache[face].moments.get().is_none());
            let direct = moved.compute_face_moments(face).map(moment_bits);
            assert_eq!(moved.face_moments(face).map(moment_bits), direct);
        }
    }

    #[test]
    fn unmeasurable_moments_are_cached_as_missing() {
        let part = Part::new(
            vec![crate::brep::Face {
                surface: Surface::Other { kind: "unresolved" },
                reversed: false,
                loops: Vec::new(),
                solid: None,
                pcurves: Vec::new(),
            }],
            Vec::new(),
            Vec::new(),
        );
        assert!(part.cache[0].moments.get().is_none());
        assert_eq!(part.face_moments(0), None);
        assert_eq!(part.cache[0].moments.get(), Some(&None));
        assert_eq!(part.face_moments(0), None);
    }
    #[test]
    fn inevitable_refusal_stops_without_changing_accepted_integrals() {
        let run = |floor, relative_error, reject_unresolved| {
            let mut panels = 0usize;
            let mut eval = |state: usize, a: f64, b: f64, _: bool| {
                panels += 1;
                let width = (b - a).abs();
                Some((([b - a], relative_error * width, width, state + 1), None))
            };
            let answer = adaptive(&[0.0, 1.0], 0, floor, reject_unresolved, &mut eval);
            (answer, panels)
        };
        for relative_error in [1.0, 1e-10] {
            for floor in [
                None,
                Some(0.0),
                Some(1e-4),
                Some(1e-3),
                Some(1.0),
                Some(f64::INFINITY),
                Some(f64::NAN),
            ] {
                let (exhaustive, all_panels) = run(floor, relative_error, false);
                let expected = exhaustive.filter(|p| !floor.is_some_and(|floor| p.1 > floor));
                let (early, early_panels) = run(floor, relative_error, true);
                let early = early.filter(|p| !floor.is_some_and(|floor| p.1 > floor));
                assert_eq!(early, expected, "floor={floor:?}, error={relative_error}");
                if expected.is_none() {
                    assert!(early_panels < all_panels);
                    assert_eq!(early_panels, MAX_DEPTH + 1);
                } else {
                    assert_eq!(early_panels, all_panels);
                    assert_eq!(
                        early.unwrap().0.map(f64::to_bits),
                        exhaustive.unwrap().0.map(f64::to_bits)
                    );
                }
            }
        }
    }
    #[test]
    fn a_bad_parent_is_refined_and_relative_acceptance_is_preserved() {
        for descending in [false, true] {
            for relative in [false, true] {
                let cuts = if descending {
                    [1.0, 0.0, -1.0]
                } else {
                    [-1.0, 0.0, 1.0]
                };
                let run = |early| {
                    let mut visited = Vec::new();
                    let mut eval = |state: usize, a: f64, b: f64, _: bool| {
                        visited.push((a.to_bits(), b.to_bits(), state));
                        let width = (b - a).abs();
                        // A large parent estimate disappears after a single split.
                        // In the other case the error exceeds the face floor but
                        // meets the relative criterion and must not be rejected.
                        let (error, size) = if relative {
                            (2.0, 3e9)
                        } else {
                            (if width > 0.75 { 2.0 } else { 0.0 }, width)
                        };
                        Some((
                            ([b - a, (b * b - a * a) * 0.5], error, size, state + 1),
                            None,
                        ))
                    };
                    (
                        adaptive(&cuts, 0, Some(1e-12), early, &mut eval).unwrap(),
                        visited,
                    )
                };
                let full = run(false);
                let early = run(true);
                assert_eq!(early, full);
                assert_eq!(early.0.0[0], if descending { -2.0 } else { 2.0 });
                assert_eq!(early.0.1, 0.0);
                assert_eq!(early.1.len(), if relative { 2 } else { 6 });
            }
        }
    }

    #[test]
    fn the_floor_comparison_is_strict_and_an_unresolved_prefix_cannot_be_published() {
        let floor = 1.0f64;
        for error in [
            f64::from_bits(floor.to_bits() - 1),
            floor,
            f64::from_bits(floor.to_bits() + 1),
        ] {
            let run = |early| {
                let mut panels = 0;
                let mut eval = |state: usize, a: f64, b: f64, _: bool| {
                    panels += 1;
                    Some((([b - a], error, 1.0, state + 1), None))
                };
                (
                    adaptive(&[0.0, 1.0, 2.0], 0, Some(floor), early, &mut eval).unwrap(),
                    panels,
                )
            };
            let (full, full_panels) = run(false);
            let (prefix, prefix_panels) = run(true);
            assert_eq!(prefix.1.to_bits(), full.1.to_bits());
            assert_eq!(prefix.1 > floor, error > floor);
            if error > floor {
                assert_eq!(prefix_panels, MAX_DEPTH + 1);
                assert!(prefix_panels < full_panels);
                assert_ne!(prefix.0, full.0, "the partial sum must never be published");
            } else {
                assert_eq!(prefix, full);
                assert_eq!(prefix_panels, full_panels);
            }
        }
    }

    /// A STEP file under construction: numbered entities, one per line.
    struct Entities {
        text: String,
        last: usize,
    }

    impl Entities {
        fn new() -> Self {
            Self {
                text: String::from(
                    "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('t'),'2;1');\nFILE_NAME('t','',(''),(''),'','','');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN { 1 0 10303 214 1 1 1 1 }'));\nENDSEC;\nDATA;\n",
                ),
                last: 0,
            }
        }

        fn add(&mut self, body: String) -> usize {
            self.last += 1;
            self.text.push_str(&format!("#{} = {body};\n", self.last));
            self.last
        }

        fn point(&mut self, p: [f64; 3]) -> usize {
            self.add(format!(
                "CARTESIAN_POINT('',({:?},{:?},{:?}))",
                p[0], p[1], p[2]
            ))
        }

        fn vertex(&mut self, p: [f64; 3]) -> usize {
            let point = self.point(p);
            self.add(format!("VERTEX_POINT('',#{point})"))
        }

        /// A unit-speed line through `from` along `direction`.
        fn line(&mut self, from: [f64; 3], d: [f64; 3]) -> usize {
            let origin = self.point(from);
            let direction = self.add(format!("DIRECTION('',({:?},{:?},{:?}))", d[0], d[1], d[2]));
            let vector = self.add(format!("VECTOR('',#{direction},1.)"));
            self.add(format!("LINE('',#{origin},#{vector})"))
        }

        /// A degree-1 B-spline curve through the points `ids`, with knots 0 to their count.
        fn polyline(&mut self, ids: &[usize]) -> usize {
            let n = ids.len() - 1;
            let knots: Vec<String> = (0..=n).map(|i| format!("{:?}", i as f64)).collect();
            self.polyline_on(ids, &knots)
        }

        /// The same, on `knots`.
        fn polyline_on(&mut self, ids: &[usize], knots: &[String]) -> usize {
            let n = ids.len() - 1;
            let mut mult = vec!["2".to_string()];
            mult.extend(vec!["1".to_string(); n - 1]);
            mult.push("2".into());
            let points: Vec<String> = ids.iter().map(|p| format!("#{p}")).collect();
            self.add(format!(
                "B_SPLINE_CURVE_WITH_KNOTS('',1,({}),.POLYLINE_FORM.,.F.,.F.,({}),({}),.UNSPECIFIED.)",
                points.join(","),
                mult.join(","),
                knots.join(",")
            ))
        }

        /// The file's closing entities: `face` in a solid, with its units.
        fn finish(mut self, face: usize) -> String {
            let shell = self.add(format!("CLOSED_SHELL('',(#{face}))"));
            let model = self.add(format!("MANIFOLD_SOLID_BREP('',#{shell})"));
            let units = self.last + 3;
            let context = self.add(format!(
                "( GEOMETRIC_REPRESENTATION_CONTEXT(3) GLOBAL_UNIT_ASSIGNED_CONTEXT((#{},#{},#{})) REPRESENTATION_CONTEXT('c','3D') )",
                units,
                units + 1,
                units + 2
            ));
            self.add(format!(
                "ADVANCED_BREP_SHAPE_REPRESENTATION('',(#{model}),#{context})"
            ));
            self.add("( LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.) )".into());
            self.add("( NAMED_UNIT(*) PLANE_ANGLE_UNIT() SI_UNIT($,.RADIAN.) )".into());
            self.add("( NAMED_UNIT(*) SI_UNIT($,.STERADIAN.) SOLID_ANGLE_UNIT() )".into());
            self.text.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
            self.text
        }

        /// The oriented edge a → b along curve `c`.
        fn edge(&mut self, a: usize, b: usize, c: usize, forward: bool) -> usize {
            let e = self.add(format!("EDGE_CURVE('',#{a},#{b},#{c},.T.)"));
            let sense = if forward { "T" } else { "F" };
            self.add(format!("ORIENTED_EDGE('',*,*,#{e},.{sense}.)"))
        }
    }

    fn plane_face(mut e: Entities, loops: &[usize]) -> Part {
        // Put the non-axial circle tangency at the chart origin.
        let p = e.point([1.8, 2.4, 5.]);
        let frame = e.add(format!("AXIS2_PLACEMENT_3D('',#{p},$,$)"));
        let plane = e.add(format!("PLANE('',#{frame})"));
        let bounds = loops
            .iter()
            .map(|l| {
                let b = e.add(format!("FACE_BOUND('',#{l},.T.)"));
                format!("#{b}")
            })
            .collect::<Vec<_>>()
            .join(",");
        let f = e.add(format!("ADVANCED_FACE('',({bounds}),#{plane},.T.)"));
        crate::step::read_step(e.finish(f).as_bytes()).unwrap()
    }

    /// A comb: a rectangle whose top is one spline edge with `teeth` straight pieces, the stored
    /// origin of its plane `away` along the plane; and its exact centroid.
    fn comb(teeth: usize, away: f64) -> (Part, V3) {
        let top: Vec<V3> = (0..=teeth)
            .map(|i| {
                let height = if i % 2 == 1 {
                    20. + 0.05 * i as f64
                } else {
                    20.
                };
                [80. * i as f64 / teeth as f64, height, 5.]
            })
            .collect();
        let corners = [[0., 0., 5.], [80., 0., 5.], top[teeth], top[0]];
        let (mut area, mut x, mut y) = (0., 0., 0.);
        for pair in top.windows(2) {
            let ([x0, y0, _], [x1, y1, _]) = (pair[0], pair[1]);
            let step = x1 - x0;
            area += step * (y0 + y1) / 2.;
            x += step * (x0 * (2. * y0 + y1) + x1 * (y0 + 2. * y1)) / 6.;
            y += step * (y0 * y0 + y0 * y1 + y1 * y1) / 6.;
        }
        let mut e = Entities::new();
        let v = corners.map(|p| e.vertex(p));
        let ids: Vec<usize> = top.iter().map(|&p| e.point(p)).collect();
        let spline = e.polyline(&ids);
        let sides = [
            e.line(corners[0], [1., 0., 0.]),
            e.line(corners[1], [0., 1., 0.]),
            e.line(corners[0], [0., 1., 0.]),
        ];
        let edges = [
            e.edge(v[0], v[1], sides[0], true),
            e.edge(v[1], v[2], sides[1], true),
            e.edge(v[3], v[2], spline, false),
            e.edge(v[0], v[3], sides[2], false),
        ];
        let edges = edges.map(|s| format!("#{s}")).join(",");
        let lp = e.add(format!("EDGE_LOOP('',({edges}))"));
        let bound = e.add(format!("FACE_OUTER_BOUND('',#{lp},.T.)"));
        let origin = e.point([0.6 * away, -0.8 * away, 5.]);
        let frame = e.add(format!("AXIS2_PLACEMENT_3D('',#{origin},$,$)"));
        let plane = e.add(format!("PLANE('',#{frame})"));
        let face = e.add(format!("ADVANCED_FACE('',(#{bound}),#{plane},.T.)"));
        let part = crate::step::read_step(e.finish(face).as_bytes()).unwrap();
        (part, [x / area, y / area, 5.])
    }

    /// 32 pieces an edge, whatever its knots, with moments about the plane's stored origin put
    /// this centre millimetres off, the farther the origin the more.
    #[test]
    fn a_flat_faces_centre_is_exact_wherever_its_planes_origin_lies() {
        for away in [0., 1e3, 1e4, 1e5] {
            let (part, exact) = comb(201, away);
            let centre = part.face_centre(0).unwrap();
            assert!(geom::dist(centre, exact) < 1e-9, "{away}: {centre:?}");
        }
    }

    /// The anchor is the exact centre too, and the points 0.7.3 gave for these four files, at the
    /// wrong centre or, where that fell outside, in a triangle of the mesh, still lie on the face.
    /// Where two holes overlap the face has no centre, and its anchor stays where 0.7.3 put it.
    #[test]
    fn an_anchor_saved_by_an_earlier_version_still_finds_its_face() {
        let saved = [
            (0., [47.870829652473624, 6.602169145084955, 5.]),
            (1e3, [39.93367513020837, 6.666795094807981, 5.]),
            (1e4, [39.93367513020803, 6.6667950948076395, 5.]),
            (1e5, [39.93367513021076, 6.666795094803092, 5.]),
        ];
        for (away, old) in saved {
            let (part, exact) = comb(201, away);
            let anchor = part.face_anchor(0).unwrap();
            assert!(geom::dist(anchor.point, exact) < 1e-9, "{away}: {anchor:?}");
            let (u, v) = part.faces[0].surface.parameters(old, None).unwrap();
            assert!(part.domain(0).unwrap().contains(u, v), "{away}: {old:?}");
        }

        let mut e = Entities::new();
        let corners = [[0., 0., 5.], [60., 0., 5.], [60., 30., 5.], [0., 30., 5.]];
        let v = corners.map(|p| e.vertex(p));
        let sides: Vec<String> = (0..4)
            .map(|i| {
                let ends = [corners[i], corners[(i + 1) % 4]].map(|p| e.point(p));
                let side = e.polyline(&ends);
                format!("#{}", e.edge(v[i], v[(i + 1) % 4], side, true))
            })
            .collect();
        let mut loops = vec![e.add(format!("EDGE_LOOP('',({}))", sides.join(",")))];
        for x in [8., 14.] {
            let p = e.point([x, 8., 5.]);
            let frame = e.add(format!("AXIS2_PLACEMENT_3D('',#{p},$,$)"));
            let circle = e.add(format!("CIRCLE('',#{frame},5.)"));
            let v = e.vertex([x + 5., 8., 5.]);
            let edge = e.edge(v, v, circle, false);
            loops.push(e.add(format!("EDGE_LOOP('',(#{edge}))")));
        }
        let part = plane_face(e, &loops);
        assert_eq!((part.face_mass(0), part.face_centre(0)), (None, None));
        // 0.7.3 took both holes off whole.
        let hole = 25. * std::f64::consts::PI;
        let left = |all: f64, holes: f64| (1800. * all - hole * holes) / (1800. - 2. * hole);
        let old = [left(30., 22.), left(15., 16.), 5.];
        let anchor = part.face_anchor(0).unwrap();
        assert!(geom::dist(anchor.point, old) < 1e-3, "{anchor:?}");
        let (site, _) = crate::pmi::sites::face_site(&part, 0).unwrap();
        assert!(geom::dist(site, old) < 1e-3, "{site:?}");
    }

    #[test]
    fn planar_point_loop_has_zero_mass() {
        for kind in ["spline", "line", "vertex", "out and back"] {
            let mut e = Entities::new();
            let p = [2., 1., 5.];
            let v = e.vertex(p);
            let lp = if kind == "vertex" {
                e.add(format!("VERTEX_LOOP('',#{v})"))
            } else {
                let c = if kind == "line" {
                    e.line(p, [1., 0., 0.])
                } else {
                    let a = e.point(p);
                    let b = if kind == "spline" {
                        a
                    } else {
                        e.point([3., 1., 5.])
                    };
                    e.add(format!("B_SPLINE_CURVE_WITH_KNOTS('',2,(#{a},#{b},#{a}),.UNSPECIFIED.,.T.,.F.,(3,3),(0.,1.),.UNSPECIFIED.)"))
                };
                let edge = e.edge(v, v, c, true);
                e.add(format!("EDGE_LOOP('',(#{edge}))"))
            };
            let part = plane_face(e, &[lp]);
            if kind == "out and back" {
                assert_eq!(part.face_mass(0), None);
            } else {
                assert_eq!(part.face_mass(0), Some([0., 0.]), "{kind}");
            }
        }
    }

    fn planar_bands(offset: [f64; 2], reverse: bool, rim_is_hole: bool) -> Part {
        let mut e = Entities::new();
        let mut square = |r: f64, hole: bool| {
            let mut points = [[-r, -r, 5.], [r, -r, 5.], [r, r, 5.], [-r, r, 5.]];
            if reverse != hole {
                points.reverse();
            }
            let vertices = points.map(|p| e.vertex(p));
            let edges = (0..4)
                .map(|i| {
                    let j = (i + 1) % 4;
                    let line = e.line(points[i], geom::sub(points[j], points[i]));
                    let edge = e.edge(vertices[i], vertices[j], line, true);
                    format!("#{edge}")
                })
                .collect::<Vec<_>>()
                .join(",");
            e.add(format!("EDGE_LOOP('',({edges}))"))
        };
        let outer = square(9., false);
        let inner = square(6., true);
        let mut circle = |[x, y]: [f64; 2], r: f64, hole: bool| {
            let p = e.point([x, y, 5.]);
            let frame = e.add(format!("AXIS2_PLACEMENT_3D('',#{p},$,$)"));
            let c = e.add(format!("CIRCLE('',#{frame},{r:?})"));
            let v = e.vertex([x + r, y, 5.]);
            let edge = e.edge(v, v, c, reverse == hole);
            e.add(format!("EDGE_LOOP('',(#{edge}))"))
        };
        let bore = circle(offset, 1., true);
        let rim = circle([0., 0.], 3., rim_is_hole);
        plane_face(e, &[bore, outer, rim, inner])
    }

    #[test]
    fn planar_loop_directions_distinguish_islands_from_holes() {
        use std::f64::consts::PI;
        for reverse_face in [false, true] {
            let area = |mut part: Part| {
                if reverse_face {
                    part.reverse_faces(&[0], true);
                }
                part.face_mass(0).map(|m| m[0])
            };
            // Only the radius-3 rim changes direction. It bounds either a
            // material island around the bore or another subtracted hole.
            let island = planar_bands([0., 0.], false, false);
            let hole = planar_bands([0., 0.], false, true);
            assert!((area(island).unwrap() - (180. + 8. * PI)).abs() < 1e-11);
            assert!(area(hole).is_none());

            // Neighbouring walls let the side net read the reversed outer
            // wire. The two caps have opposite face senses and wire directions.
            let flip_outer = |profile: Part| {
                let mut plate =
                    crate::sweep::extrude_face(&profile, 0, [0.; 3], [0., 0., 1.]).unwrap();
                let cap = usize::from(!reverse_face);
                let outer = plate.outer_loop(cap).unwrap();
                let edges = &mut plate.faces[cap].loops[outer].edges;
                edges.reverse();
                for (_, forward) in edges {
                    *forward = !*forward;
                }
                plate.fresh_copy().face_mass(cap).unwrap()[0]
            };
            let plate = circular_plate(5., &[[0., 0.], [3., 0.]]);
            assert!((flip_outer(plate) - 23. * PI).abs() < 1e-11);
            for first in [false, true] {
                assert!((flip_outer(review_square("corner", first)) - 288.).abs() < 1e-11);
            }
        }
    }

    #[test]
    fn planar_bands_use_nesting_parity() {
        let area = 18. * 18. - 12. * 12. + 8. * std::f64::consts::PI;
        for reverse in [false, true] {
            let part = planar_bands([0., 0.], reverse, false);
            if reverse {
                assert!((part.face_moments(0).unwrap().area - area).abs() < 1e-11);
            }
            let [a, flux] = part.face_mass(0).unwrap();
            assert!((a - area).abs() < 1e-11, "{a} vs {area}");
            assert!((flux - 5. * area).abs() < 1e-10);
        }
        // A gap much smaller than the sampling tolerance is still a gap.
        let near = planar_bands([1.2, 1.6 - 1e-7], false, false);
        assert!((near.face_mass(0).unwrap()[0] - area).abs() < 1e-11);
    }

    #[test]
    fn planar_bands_refuse_opposing_loop_senses_at_contact() {
        // The unit circle crosses or touches the rim or the inner square.
        for offset in [[2.5, 0.], [1.2, 1.6], [5., 0.], [5.5, 0.]] {
            assert_eq!(
                planar_bands(offset, false, false).face_mass(0),
                None,
                "{offset:?}"
            );
        }
    }

    #[test]
    fn planar_bands_refuse_overlapping_holes() {
        // With the rim subtracted too, even concentric circles double-count holes.
        let offsets = [[2.5, 0.], [1.2, 1.6], [5., 0.], [5.5, 0.], [0., 0.]];
        for reverse in [false, true] {
            assert_eq!(
                offsets.map(|offset| planar_bands(offset, reverse, true).face_mass(0)),
                [None; 5]
            );
        }
    }

    fn circular_plate(radius: f64, bores: &[[f64; 2]]) -> Part {
        let mut e = Entities::new();
        let mut circle = |[x, y]: [f64; 2], r: f64, outer| {
            let p = e.point([x, y, 5.]);
            let frame = e.add(format!("AXIS2_PLACEMENT_3D('',#{p},$,$)"));
            let c = e.add(format!("CIRCLE('',#{frame},{r:?})"));
            let v = e.vertex([x + r, y, 5.]);
            let edge = e.edge(v, v, c, outer);
            e.add(format!("EDGE_LOOP('',(#{edge}))"))
        };
        let mut loops = vec![circle([0., 0.], radius, true)];
        loops.extend(bores.iter().map(|&p| circle(p, 1., false)));
        plane_face(e, &loops)
    }

    #[test]
    fn planar_plate_keeps_tangent_holes() {
        let measure = |x, uncertainty| {
            let part = circular_plate(5., &[[0., 0.], [x, 0.]]).with_file_pcurves(
                Default::default(),
                Default::default(),
                (1., 1.),
                uncertainty,
            );
            let (mass, work) = count_integration_work(|| part.face_mass(0));
            assert!((mass.unwrap()[0] - 23. * std::f64::consts::PI).abs() < 1e-11);
            work
        };
        let separated = measure(3., None);
        // External tangency, internal tangency to the rim, then penetration
        // smaller than the declared uncertainty.
        for (x, uncertainty) in [(2., None), (4., None), (1.9995, Some(0.001))] {
            assert!(measure(x, uncertainty) <= separated + separated / 100);
        }
    }

    #[test]
    fn planar_overlap_only_separates_recognition_when_needed() {
        let island = planar_bands([0., 0.], false, false);
        assert_eq!(island.candidate_overlap(0, None), Some(true));
        assert!(!island.face_has_hole_overlap(0));
        assert!(!island.recognition_part().face_has_hole_overlap(0));
        let clear = circular_plate(5., &[[0., 0.], [3., 0.]]);
        assert!(std::ptr::eq(clear.recognition_part(), &clear));
        let part = circular_plate(5., &[[0., 0.], [1.5, 0.]]);
        assert!(part.measure_trims.is_empty());
        assert!(part.recognition_part().face_has_hole_overlap(0));
        assert!(part.face_has_hole_overlap(0));
        assert!(part.face_mass(0).is_none());
        let gauge = part.recognition_part().face_mass(0).unwrap()[0];
        assert!((gauge - 23. * std::f64::consts::PI).abs() < 1e-11);
        let owned = part.into_recognition_part();
        assert!(owned.face_has_hole_overlap(0));
        assert!(owned.face_mass(0).is_some());
        let limited = circular_plate(5., &[[0., 0.], [1.5, 0.]]).with_integration_budget(1);
        assert!(!limited.face_has_hole_overlap(0));
        assert!(!limited.recognition_part().face_has_hole_overlap(0));
    }

    #[test]
    fn planar_overlap_allowance_counts_spline_spans() {
        // The same 37 spline edges on two concentric square loops, 1e-6 apart.
        // The extra knots change only the work, not the shape.
        for spans in [2, 64] {
            let mut e = Entities::new();
            let mut square = |r: f64, counts: [usize; 4]| {
                let mut corners = [[-r, -r, 5.], [r, -r, 5.], [r, r, 5.], [-r, r, 5.]];
                if r < 256. {
                    corners.reverse();
                }
                let mut edges = Vec::new();
                let start = e.vertex(corners[0]);
                let mut from = start;
                for (i, count) in counts.into_iter().enumerate() {
                    let a = corners[i];
                    let b = corners[(i + 1) % 4];
                    let at = |k: usize| {
                        geom::add(
                            a,
                            geom::scale(geom::sub(b, a), k as f64 / (count * spans) as f64),
                        )
                    };
                    for j in 0..count {
                        let to = if i == 3 && j + 1 == count {
                            start
                        } else {
                            e.vertex(at((j + 1) * spans))
                        };
                        let poles: Vec<_> = (j * spans..=(j + 1) * spans)
                            .map(|k| e.point(at(k)))
                            .collect();
                        let curve = e.polyline(&poles);
                        edges.push(format!("#{}", e.edge(from, to, curve, true)));
                        from = to;
                    }
                }
                e.add(format!("EDGE_LOOP('',({}))", edges.join(",")))
            };
            let loops = [
                square(256., [5, 5, 5, 4]),
                square(256. - 1e-6, [5, 5, 4, 4]),
            ];
            let part = plane_face(e, &loops);
            assert_eq!(
                part.candidate_overlap(0, None),
                (spans == 2).then_some(false)
            );
            assert!(!part.face_has_hole_overlap(0));
            assert!(
                part.face_mass(0).is_some(),
                "{spans} {:?}",
                part.net_refusal(0)
            );
        }
    }

    // Known misses, in mm. These are observations on 91117a10, not expected areas.
    // * 64 splits per piece: cut a notch x=[.04,.06], y=[8,9] from the top
    //   of [-9,9]². A rectangular hole [-8,8] × [7,9] shifted down 1e-6
    //   crosses it. Near-contact along the top exhausts the splits before
    //   a probe lands in the notch. Main gives 291.98.
    // * Long coincident stretch: omit that shift. The shared edge hides the
    //   same crossing between probes. Main again gives 291.98.
    // * Overall allowance: concentric squares of sides 512 and 256, each
    //   split into 256 lines per side, spend all 2^20 visits on two loops
    //   alone (main 196608). Add [126,130] × [-2,2] last and its crossing
    //   of the inner square goes unchecked. Main gives 196592.
    //   Even 37 spline edges can run out: the close square loops above
    //   have 19 and 18 edges with 64 straight spans each.
    // * Thin coincidence: in [-9,9]² subtract two identical Ls along the
    //   left and bottom of [-3,3]², each 3e-6 wide. The box centre and
    //   offset probes miss their shared interior. Main gives 323.999928000018.
    #[test]
    fn planar_plate_refuses_narrow_crossing() {
        // Two unit bores overlap by 0.01 at 11.25 degrees, between the
        // quarter-arc samples. Main gives 23π (72.25663103256522).
        let (s, c) = (std::f64::consts::PI / 16.).sin_cos();
        let part = circular_plate(5., &[[0., 0.], [1.99 * c, 1.99 * s]]);
        assert_eq!(part.face_mass(0), None);
        for d in [2., 1.9995] {
            let near = circular_plate(5., &[[0., 0.], [d * c, d * s]]).with_file_pcurves(
                Default::default(),
                Default::default(),
                (1., 1.),
                Some(0.001),
            );
            assert!((near.face_mass(0).unwrap()[0] - 23. * std::f64::consts::PI).abs() < 1e-11);
        }
    }

    #[test]
    fn planar_square_refuses_coincident_notches() {
        // The centre of the two identical L-shaped holes' box is outside
        // both. Main subtracts both areas and gives 324 - 2 × 20 = 284.
        assert_eq!(review_square("double_l", false).face_mass(0), None);
    }

    #[test]
    fn planar_plate_refuses_overlapping_holes() {
        // The diagonal crossing misses all four quarter-arc endpoints.
        for centre in [[1.5, 0.], [1.4, 1.4], [0., 0.]] {
            assert_eq!(circular_plate(5., &[[0., 0.], centre]).face_mass(0), None);
        }
        assert_eq!(circular_plate(5., &[[7., 0.]]).face_mass(0), None);
    }

    #[test]
    fn planar_spool_holes_share_vertices_with_the_central_bore() {
        use std::f64::consts::{PI, TAU};
        let mut e = Entities::new();
        let polar = |r: f64, i: usize, n: usize| {
            let (s, c) = (TAU * i as f64 / n as f64).sin_cos();
            [r * c, r * s, 5.]
        };
        let ring = |e: &mut Entities, centre, r: f64, vertices: &[usize], outer| {
            let p = e.point(centre);
            let frame = e.add(format!("AXIS2_PLACEMENT_3D('',#{p},$,$)"));
            let circle = e.add(format!("CIRCLE('',#{frame},{r:?})"));
            let mut edges = Vec::new();
            for (i, &a) in vertices.iter().enumerate() {
                let b = vertices[(i + 1) % vertices.len()];
                let edge = e.edge(a, b, circle, outer);
                edges.push(format!("#{edge}"));
            }
            if !outer {
                edges.reverse();
            }
            e.add(format!("EDGE_LOOP('',({}))", edges.join(",")))
        };
        let rim: Vec<_> = (0..12).map(|i| e.vertex(polar(12., i, 12))).collect();
        let bore: Vec<_> = (0..6).map(|i| e.vertex(polar(6., i, 6))).collect();
        let mut loops = vec![ring(&mut e, [0., 0., 5.], 12., &rim, true)];
        for (i, &shared) in bore.iter().enumerate() {
            let mut ends = vec![shared];
            if i != 2 {
                ends.push(e.vertex(polar(8., i, 6)));
            }
            loops.push(ring(&mut e, polar(7., i, 6), 1., &ends, false));
        }
        loops.insert(5, ring(&mut e, [0., 0., 5.], 6., &bore, false));
        let part = plane_face(e, &loops);
        let moments = part.face_moments(0).expect("centroid at the common axis");
        assert!(geom::dist(moments.centroid, [0., 0., 5.]) < 1e-11);
        let [area, flux] = part.face_mass(0).unwrap();
        assert!((area - 102. * PI).abs() < 1e-11);
        assert!((flux - 510. * PI).abs() < 1e-10);
    }

    fn review_square(inner: &str, first: bool) -> Part {
        let mut e = Entities::new();
        let corner = [-9., -9., 5.];
        let v = e.vertex(corner);
        let mut polygon = |points: &[V3]| {
            let vertices: Vec<_> = points
                .iter()
                .map(|&p| if p == corner { v } else { e.vertex(p) })
                .collect();
            let edges = (0..points.len())
                .map(|i| {
                    let j = (i + 1) % points.len();
                    let line = e.line(points[i], geom::sub(points[j], points[i]));
                    let edge = e.edge(vertices[i], vertices[j], line, true);
                    format!("#{edge}")
                })
                .collect::<Vec<_>>()
                .join(",");
            e.add(format!("EDGE_LOOP('',({edges}))"))
        };
        let square = polygon(&[corner, [9., -9., 5.], [9., 9., 5.], [-9., 9., 5.]]);
        if inner == "double_l" {
            let outline = [
                [-3., -3., 5.],
                [-3., 3., 5.],
                [-1., 3., 5.],
                [-1., -1., 5.],
                [3., -1., 5.],
                [3., -3., 5.],
            ];
            let holes = [polygon(&outline), polygon(&outline)];
            return plane_face(e, &[square, holes[0], holes[1]]);
        }
        let other = match inner {
            "corner" => polygon(&[corner, [-6., 0., 5.], [0., -6., 5.]]),
            "cross" => polygon(&[corner, [-6., 0., 5.], [10., -6., 5.]]),
            "overlap" => polygon(&[corner, [-9., 0., 5.], [0., -6., 5.]]),
            _ => {
                let p = [2., 1., 5.];
                let v = e.vertex(p);
                let a = e.point(p);
                let b = if inner == "point" {
                    a
                } else {
                    e.point([3., 1., 5.])
                };
                let c = e.add(format!("(BOUNDED_CURVE() B_SPLINE_CURVE(2,(#{a},#{a},#{a},#{a},#{b},#{a},#{a},#{a},#{a}),.UNSPECIFIED.,.T.,.F.) B_SPLINE_CURVE_WITH_KNOTS((3,2,2,2,3),(0.,0.25,0.5,0.75,1.),.UNSPECIFIED.) CURVE() GEOMETRIC_REPRESENTATION_ITEM() RATIONAL_B_SPLINE_CURVE((1.,0.707106781186548,1.,0.707106781186548,1.,0.707106781186548,1.,0.707106781186548,1.)) REPRESENTATION_ITEM(''))"));
                let edge = e.edge(v, v, c, true);
                e.add(format!("EDGE_LOOP('',(#{edge}))"))
            }
        };
        let loops = if first {
            [other, square]
        } else {
            [square, other]
        };
        let p = e.point([0., 0., 5.]);
        let frame = e.add(format!("AXIS2_PLACEMENT_3D('',#{p},$,$)"));
        let plane = e.add(format!("PLANE('',#{frame})"));
        let [a, b] = loops.map(|lp| e.add(format!("FACE_BOUND('',#{lp},.T.)")));
        let f = e.add(format!("ADVANCED_FACE('',(#{a},#{b}),#{plane},.T.)"));
        crate::step::read_step(e.finish(f).as_bytes()).unwrap()
    }

    #[test]
    fn planar_review_square_ignores_only_proven_points() {
        for first in [true, false] {
            let part = review_square("point", first);
            let [area, flux] = part.face_mass(0).unwrap();
            assert!((area - 324.).abs() < 1e-11 && (flux - 1620.).abs() < 1e-10);
            assert!((part.face_moments(0).unwrap().area - 324.).abs() < 1e-11);
            // The out-and-back spline is not a point. Main integrates it
            // with zero net contribution alongside the real square.
            let retraced = review_square("return", first);
            assert!(!retraced.point_loop(&retraced.faces[0].loops[usize::from(!first)], None));
            assert!((retraced.face_mass(0).unwrap()[0] - 324.).abs() < 1e-11);
        }
    }

    #[test]
    fn planar_review_square_with_one_shared_corner() {
        for first in [false, true] {
            let [area, flux] = review_square("corner", first).face_mass(0).unwrap();
            assert!((area - 288.).abs() < 1e-11 && (flux - 1440.).abs() < 1e-10);
            // The shared edge has no area. The triangular notch removes 9 × 9 / 2.
            assert!(
                (review_square("overlap", first).face_mass(0).unwrap()[0] - 283.5).abs() < 1e-11
            );
            assert_eq!(review_square("cross", first).face_mass(0), None);
        }
    }

    /// STEP text of one open face S(u, v) = (u, v, u²) on the unit square: `spans` quadratic
    /// Bézier spans in u (a net of 2·`spans` + 1 rows), one linear span in v, as a writer that
    /// emits dense B-spline surfaces produces (#302). Its area is √5/2 + asinh(2)/4.
    fn dense_ruled_face(spans: usize) -> String {
        let x = |i: usize| i as f64 / (2 * spans) as f64;
        // Bézier control heights of u ↦ u² over each span: a², ab, b².
        let z = |i: usize| {
            if i.is_multiple_of(2) {
                x(i) * x(i)
            } else {
                x(i - 1) * x(i + 1)
            }
        };
        let list = |items: Vec<String>| items.join(",");
        let mut e = Entities::new();
        let (mut grid, mut low, mut high) = (Vec::new(), Vec::new(), Vec::new());
        for i in 0..=2 * spans {
            let a = e.point([x(i), 0.0, z(i)]);
            let b = e.point([x(i), 1.0, z(i)]);
            grid.push(format!("(#{a},#{b})"));
            low.push(format!("#{a}"));
            high.push(format!("#{b}"));
        }
        let v = [
            e.vertex([0.0, 0.0, 0.0]),
            e.vertex([1.0, 0.0, 1.0]),
            e.vertex([1.0, 1.0, 1.0]),
            e.vertex([0.0, 1.0, 0.0]),
        ];
        let mut mult = vec!["3".to_string()];
        mult.extend(vec!["2".to_string(); spans - 1]);
        mult.push("3".into());
        let mult = list(mult);
        let knots = list(
            (0..=spans)
                .map(|i| format!("{:?}", i as f64 / spans as f64))
                .collect(),
        );
        let surface = e.add(format!(
            "B_SPLINE_SURFACE_WITH_KNOTS('',2,1,({}),.UNSPECIFIED.,.F.,.F.,.F.,({mult}),(2,2),({knots}),(0.,1.),.UNSPECIFIED.)",
            list(grid)
        ));
        let curve = |e: &mut Entities, points: Vec<String>| {
            e.add(format!(
                "B_SPLINE_CURVE_WITH_KNOTS('',2,({}),.UNSPECIFIED.,.F.,.F.,({mult}),({knots}),.UNSPECIFIED.)",
                list(points)
            ))
        };
        let (c_low, c_high) = (curve(&mut e, low), curve(&mut e, high));
        let l_right = e.line([1.0, 0.0, 1.0], [0.0, 1.0, 0.0]);
        let l_left = e.line([0.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let sides = [
            e.edge(v[0], v[1], c_low, true),
            e.edge(v[1], v[2], l_right, true),
            e.edge(v[3], v[2], c_high, false),
            e.edge(v[0], v[3], l_left, false),
        ];
        let sides = list(sides.iter().map(|s| format!("#{s}")).collect());
        let lp = e.add(format!("EDGE_LOOP('',({sides}))"));
        let bound = e.add(format!("FACE_OUTER_BOUND('',#{lp},.T.)"));
        let face = e.add(format!("ADVANCED_FACE('',(#{bound}),#{surface},.T.)"));
        e.finish(face)
    }

    /// The face's area and the integrand evaluations its moments cost.
    fn dense_ruled_area(spans: usize) -> (f64, usize) {
        let part = crate::step::read_step(dense_ruled_face(spans).as_bytes()).unwrap();
        INTEGRAND_EVALUATIONS.with(|n| n.set(0));
        let area = part.face_moments(0).unwrap().area;
        (area, INTEGRAND_EVALUATIONS.with(|n| n.get()))
    }

    #[test]
    fn tilted_probe_mass_keeps_the_generic_nodes_and_sums() {
        let tool = crate::volume::tests::rounded_corner_tool();
        for angle in [0_f64, 23., 45.] {
            let (s, c) = angle.to_radians().sin_cos();
            let tilt = [[c, 0., s, 3.], [0., 1., 0., -1.], [-s, 0., c, 2.]];
            let run = |generic| {
                let moved = tool.transformed(&tilt).unwrap();
                GENERIC_NODES.set(generic);
                ANALYTIC_LINES.set(0);
                let result = evaluations_of(|| {
                    (0..moved.faces.len())
                        .map(|i| moved.face_terms(i).unwrap().map(f64::to_bits))
                        .collect::<Vec<_>>()
                });
                assert_eq!(ANALYTIC_LINES.get() > 0, !generic);
                GENERIC_NODES.set(false);
                result
            };
            assert_eq!(run(false), run(true), "{angle}");
        }
    }

    fn grooved_solid() -> Part {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/annular_face_groove.step");
        crate::step::read_step_file(&path).unwrap()
    }

    fn evaluations_of<T>(run: impl FnOnce() -> T) -> (T, usize) {
        INTEGRAND_EVALUATIONS.with(|n| n.set(0));
        let value = run();
        (value, INTEGRAND_EVALUATIONS.with(|n| n.get()))
    }

    thread_local! {
        pub(super) static GENERIC_NODES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        pub(super) static ANALYTIC_LINES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        pub(super) static FORCE_U: std::cell::Cell<Option<f64>> = const { std::cell::Cell::new(None) };
        pub(super) static DECISION: std::cell::Cell<Option<Result<f64,&'static str>>> = const { std::cell::Cell::new(None) };
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Review {
        Ramp,
        Slow,
        Ridge,
        Rational,
        Turn(i8),
        Gap,
        Distant,
        Compensating,
        Uneven,
        Sideways,
        Native(usize, f64),
        SlowLift,
    }

    // The two #744 reviews. The physical right edge is straight in every
    // case. Its knots, unlike those of the opposite line, resolve the band.
    fn review_part(case: Review, start: usize, hole: bool) -> Part {
        use crate::brep::{Edge, Face, Loop, RawCurve2d, TrimCarrier};
        use crate::nurbs::{NurbsCurve, NurbsSurface};
        use Review::*;
        let (d, c, b) = (1. / 2048., 49. / 128., 7. / 8.);
        let (g, w) = (2f64.powi(-24), 2f64.powi(-40));
        let z = f64::from(!matches!(case, Ramp | Slow | Ridge));
        let twist = match case {
            Native(_, t) => t,
            SlowLift => 2f64.powi(-15),
            _ => 0.,
        };
        let (a, r) = (17. * g / 64., 0.7666015625);
        let vks = match case {
            Uneven => vec![0., 17. / 64. - d, 17. / 64., 17. / 64. + d, 1.],
            Ramp => vec![0., 17. / 64. - d, 17. / 64. + d, 1.],
            Ridge => vec![0., 0.5 - d, 0.5, 0.5 + d, 1.],
            Turn(_) => vec![0., b - g, b + g, 1.],
            Gap => vec![0., a, a + g / 1024., 1.],
            Distant => vec![0., 1e-12, 1.],
            Compensating => vec![0., 2f64.powi(-54), r, r + 1. / 4096., 1.],
            _ => vec![0., 1.],
        };
        let mut uks: Vec<f64> = (0..=8).map(|i| i as f64 / 8.).collect();
        if matches!(case, Uneven | Sideways) {
            uks[1] = 1. / 32.;
        }
        if let Turn(sign) = case
            && sign != 0
        {
            uks.extend([c, c + sign as f64 / 4096.]);
            uks.sort_by(f64::total_cmp);
        }
        let (pu, pv) = match case {
            Rational => (2, 2),
            Slow | SlowLift | Uneven | Sideways => (1, 2),
            _ => (1, 1),
        };
        let ramp = |v: f64, i: usize| ((v - vks[i]) / (vks[i + 1] - vks[i])).clamp(0., 1.);
        let clamped = |p: usize, k: &[f64]| [vec![0.; p], k.to_vec(), vec![1.; p]].concat();
        let (ku, kv) = (clamped(pu, &uks), clamped(pv, &vks));
        // Evaluate the quadratic blossoms at successive knots. For Uneven,
        // a sideways bow spoils the chart, while three close knots support
        // a velocity peak without an isolated position basis.
        let pole = |i: usize, j: usize| {
            let u = patch::greville(&ku, pu, i);
            let v = patch::greville(&kv, pv, j);
            let a = u - ku[i + 1] * ku[i + 2];
            let y = match case {
                Ramp => v + u / 4. * (ramp(v, 1) - v),
                Slow if j == 1 => (1. + 127. * u) / 256.,
                // Slow quadratic up to u=1/2, then blend to constant speed.
                SlowLift if j == 1 => {
                    let f = (2. * u - 1.).max(0.);
                    (f + (1. - f) * 2f64.powi(-24)) * 0.5
                }
                Ridge if v == 0.5 => return [u, v, u.min(1. - u) / 512.],
                Rational if j == 1 => ((1. - a) * w + a) / (1. + w),
                Turn(_) => v + 0.25 * (2. * u - 1.).max(0.) * ramp(v, 1),
                Gap => v + 0.5 * u.min(1. - u) * (ramp(v, 1) - v),
                Distant => v + u / 4. * (ramp(v, 0) - v),
                Compensating => v + u.min(1. - u) / 4096. * (ramp(v, 0) - ramp(v, 2)),
                Sideways if i == 1 && j == 1 => return [u + 1. / 128., v, z],
                Uneven if i == 1 => return [u + (v - kv[j + 1] * kv[j + 2]) / 128., v, z],
                Uneven => {
                    let alpha = 0.25 * (u - 0.5).max(0.).min(1. - u);
                    (1. - alpha) * v + if j >= 3 { alpha } else { 0. }
                }
                _ => v,
            };
            [u, y, z + twist * u * v]
        };
        let rows: Vec<Vec<_>> = (0..ku.len() - pu - 1)
            .map(|i| (0..kv.len() - pv - 1).map(|j| pole(i, j)).collect())
            .collect();
        let weights = if case == Rational {
            vec![w, (1. + w) / 2., 1.]
        } else {
            vec![1.; rows[0].len()]
        };
        let weights = vec![weights; rows.len()];
        let s = NurbsSurface::new(pu, pv, rows, weights, ku, kv).unwrap();
        let surface = Surface::Freeform {
            surface: Box::new(s),
            kind: "BSPLINE",
        };
        let top = |u: f64| match case {
            Turn(_) => b - (u - c).powi(2),
            _ => 1.,
        };
        let n = match case {
            Rational | Gap => 64,
            SlowLift | Uneven | Sideways => 256,
            Turn(_) => 128,
            Distant | Compensating => 32,
            Native(n, _) => n,
            _ => 16,
        };
        let uniform = |n: usize, end| {
            (0..=n)
                .map(|i| end * i as f64 / n as f64)
                .collect::<Vec<_>>()
        };
        let mut vs = uniform(n, top(1.));
        vs.extend(vks.iter().copied().filter(|&v| v < top(1.)));
        if case == Rational {
            vs.extend((1..=44).map(|j| 2f64.powi(-j)));
        }
        vs.sort_by(f64::total_cmp);
        vs.dedup();
        let vertical = |u, degree, poles: &[f64], knots: Vec<f64>, weights| {
            let mut multiplicities = vec![1; knots.len()];
            multiplicities[0] = degree + 1;
            *multiplicities.last_mut().unwrap() = degree + 1;
            RawCurve2d::BSpline {
                degree,
                points: poles.iter().map(|&v| [u, v]).collect(),
                multiplicities,
                knots,
                weights,
            }
        };
        let xyz = |degree, pts: Vec<V3>, knots| {
            let weights = vec![1.; pts.len()];
            Curve::Nurbs(NurbsCurve::new(degree, pts, weights, knots).unwrap())
        };
        let mut edges = Vec::new();
        let mut trims = std::collections::BTreeMap::new();
        let mut rect = |x: f64, y: f64, right: f64, high: f64, inner: bool| {
            let base = edges.len();
            let left = if inner { high } else { top(x) };
            let corners = [[x, y], [right, y], [right, high], [x, left]]
                .map(|[u, v]| [u, v, z + twist * u * v]);
            let mut uses = Vec::new();
            for (k, (i, j)) in [(0, 1), (1, 2), (3, 2), (0, 3)].into_iter().enumerate() {
                let (p, q) = (corners[i], corners[j]);
                let [u, mut v, _] = p;
                let dir = if k % 2 == 0 { [1., 0.] } else { [0., 1.] };
                let (curve, uv) = if !inner && k == 1 {
                    let pts = vs.iter().map(|&v| surface.value(1., v)).collect();
                    let c = xyz(1, pts, [vec![0.], vs.clone(), vec![top(1.)]].concat());
                    // The reporter's straight cubic reproduces v at Greville poles.
                    let uv = if matches!(case, Native(..) | SlowLift) {
                        let knots = clamped(3, &vs);
                        let poles: Vec<_> =
                            (0..n + 3).map(|i| patch::greville(&knots, 3, i)).collect();
                        vertical(1., 3, &poles, vs.clone(), None)
                    } else if matches!(case, Rational | Distant | Gap | Compensating) {
                        // Give even very small UV spans finite parameter intervals.
                        vertical(1., 1, &vs, uniform(vs.len() - 1, 1.), None)
                    } else {
                        vertical(1., 1, &vs, vs.clone(), None)
                    };
                    (c, uv)
                } else if !inner && k == 2 && matches!(case, Turn(_)) {
                    let arc = xyz(2, vec![p, [0.5, top(0.) + c, z], q], clamped(2, &[0., 1.]));
                    // Split the exact parabola at the first crossing and its
                    // vertex. Same locus, different speeds on its three pieces.
                    let mut cp = vec![[0., top(0.)]];
                    for ab in [0., c - d * 0.5, c, 1.].windows(2) {
                        let (x, y) = (ab[0], ab[1]);
                        cp.extend([[(x + y) / 2., b - (x - c) * (y - c)], [y, top(y)]]);
                    }
                    let uv = RawCurve2d::BSpline {
                        degree: 2,
                        points: cp,
                        multiplicities: vec![3, 2, 2, 3],
                        knots: vec![0., 0.5, 0.9375, 1.],
                        weights: None,
                    };
                    (arc, uv)
                } else if !inner && k == 3 && case == Gap {
                    let left = xyz(1, vec![[0., g, z], q], clamped(1, &[0., 1.]));
                    (left, vertical(0., 1, &[g, 1.], vec![0., 1.], None))
                } else {
                    if !inner && k == 3 && case == Distant {
                        v = 10000.;
                    }
                    let line = Curve::Line {
                        origin: [u, v, z],
                        dir: geom::unit(geom::sub(q, p)).unwrap(),
                    };
                    let uv = match (inner, k, case) {
                        // Rational speed along the same straight left side:
                        // a native line would remove Slow's inverse stretch.
                        (false, 3, Slow | Ridge) => {
                            vertical(0., 1, &[0., 1.], vec![0., 1.], Some(vec![1e-4, 1.]))
                        }
                        (false, 3, Compensating) => {
                            // The sparse side resolves only the second ramp.
                            let cuts = [0., vks[2], vks[3], 1.];
                            vertical(0., 1, &cuts, cuts.to_vec(), None)
                        }
                        _ => RawCurve2d::Line {
                            point: [u, v],
                            direction: dir,
                            magnitude: 1.,
                        },
                    };
                    (line, uv)
                };
                let samples = match &curve {
                    Curve::Nurbs(c) => (0..=16)
                        .map(|i| c.value(c.domain().1 * i as f64 / 16.))
                        .collect(),
                    _ => vec![p, q],
                };
                uses.push((base + k, (k < 2) != inner));
                trims.insert(base + k, Some((TrimCarrier::Faces(vec![0]), uv)));
                edges.push(Edge::new(curve, p, q, (base + i, base + j), true, samples));
            }
            if inner {
                uses.reverse();
            } else {
                uses.rotate_left(start);
            }
            Loop::new(uses)
        };
        let mut loops = vec![rect(0., 0., 1., top(1.), false)];
        if hole {
            loops.push(rect(0.25, 0.625, 0.75, 0.875, true));
        }
        let mut part = Part::new(vec![Face::new(surface, loops)], edges, vec![]).with_file_pcurves(
            Default::default(),
            Default::default(),
            (1., 1.),
            Some(1e-7),
        );
        part.measure_trims = trims;
        part
    }

    // Exercise the Green selector even when the public path uses patch cells.
    fn walk(p: &Part, force: Option<f64>) -> (Option<[f64; 2]>, usize) {
        FORCE_U.with(|v| v.set(force));
        DECISION.with(|v| v.set(None));
        let b = p.declared_boundary(0);
        let (mass, count) = evaluations_of(|| {
            p.integrate_boundary_from(
                (0, b, None),
                Projection::Stock(&std::cell::Cell::new(false)),
                mass_density,
                IntegralRule {
                    components: Components::Prefix(5),
                    observe_mass: None,
                },
                &mut None,
                None,
            )
        });
        FORCE_U.with(|v| v.set(None));
        (mass.map(|m| [m[0], m[1]]), count)
    }
    fn check_review(case: Review, reason: &'static str, area: f64, flux: f64) {
        let exact = |[a, f]: [f64; 2]| (a - area).abs() < 1e-12 && (f - flux).abs() < 1e-15;
        for start in 0..2 {
            let mut projected = review_part(case, start, false);
            projected.measure_trims.clear();
            assert!(
                exact(projected.face_mass(0).unwrap()),
                "projected {case:?} {start}"
            );
            let p = review_part(case, start, false);
            let b = p.declared_boundary(0).unwrap();
            assert_eq!(b.edges.len(), 4);
            assert!(b.edges.values().all(|t| t.native_curve().is_some()));
            assert!(exact(p.face_mass(0).unwrap()), "{case:?}");
            if start == 0 {
                let guarded = walk(&p, None).0.unwrap_or_else(|| panic!("{case:?}"));
                assert_eq!(DECISION.with(|r| r.get()), Some(Err(reason)));
                assert!(exact(guarded), "{case:?} {guarded:?}");
                let forced = walk(&p, Some(1.)).0;
                eprintln!("{case:?} {reason} {guarded:?} -> {forced:?}");
                assert!(
                    forced
                        .is_none_or(|[a, f]| (a - guarded[0]).abs() > 1e-12
                            || (f - guarded[1]).abs() > 1e-12),
                    "{case:?} {forced:?}"
                );
            }
        }
    }

    #[test]
    fn reference_keeps_an_unverified_spatial_trim() {
        let mut part = review_part(Review::Uneven, 0, false);
        part.measure_trims.clear();
        assert!(part.trim_grid(0, None, false).is_none());
        walk(&part, None);
        assert_eq!(DECISION.with(|r| r.get()), Some(Err("spatial trim")));
        check_review(Review::Uneven, "knot spacing", 1., 1.);
    }

    #[test]
    fn reference_preserves_the_ramp() {
        check_review(Review::Ramp, "knot spacing", 1., 0.);
    }

    #[test]
    fn reference_preserves_the_nonlinear_inverse() {
        check_review(Review::Slow, "additional curved side", 1., 0.);
    }

    #[test]
    fn reference_preserves_the_ridge() {
        check_review(
            Review::Ridge,
            "knot spacing",
            1.0004677180824841,
            3. / 4194304.,
        );
    }

    #[test]
    fn reference_preserves_the_rational_square() {
        check_review(Review::Rational, "rational surface", 1., 1.);
    }

    #[test]
    fn reference_preserves_the_turning_edge() {
        for sign in [-1, 0, 1] {
            let area = 38237. / 49152.;
            check_review(Review::Turn(sign), "not rectangle", area, area);
        }
    }

    #[test]
    fn reference_preserves_the_closing_gap() {
        check_review(Review::Gap, "gap", 1., 1.);
    }

    #[test]
    fn reference_preserves_the_distant_line() {
        check_review(Review::Distant, "distant origin", 1., 1.);
    }

    #[test]
    fn reference_preserves_both_compensating_ramps() {
        check_review(Review::Compensating, "knot spacing", 1., 1.);
    }

    #[test]
    fn reference_preserves_the_spatial_reviews_and_budget() {
        use Review::*;
        // The original reviews include projected edges, a single pcurve and
        // physical rectangular holes. The holes are not rectangles in UV.
        for start in 0..2 {
            for (case, hole, pc) in [
                (Ramp, false, false),
                (Ramp, true, false),
                (Ramp, false, true),
                (Slow, false, false),
                (Slow, false, true),
                (Gap, true, false),
                (Sideways, true, false),
            ] {
                let mut p = review_part(case, start, hole);
                p.measure_trims.retain(|&i, _| pc && i == 1);
                let target = if hole { 0.875 } else { 1. };
                let [a, f] = p.face_mass(0).unwrap();
                let flux = if matches!(case, Ramp | Slow) {
                    0.
                } else {
                    target
                };
                assert!((a - target).abs() < 1e-12 && (f - flux).abs() < 1e-15);
                walk(&p, None);
                assert_eq!(DECISION.with(|r| r.get()), Some(Err("spatial trim")));
                if case == Slow && !pc {
                    let p = p.into_recognition_part();
                    for limit in [43008, 100000, 112895, 112896] {
                        let bounded = p.with_integration_budget(limit);
                        assert_eq!(bounded.face_mass(0), Some([a, f]));
                        assert!(bounded.integration_budget().unwrap().refused.is_empty());
                    }
                }
            }
        }
    }

    #[test]
    fn reference_moves_only_for_a_dominant_native_side() {
        let measure = |n, start, expected| {
            let p = review_part(Review::Native(n, 0.), start, true);
            let [a, f] = p.face_mass(0).unwrap();
            assert!((a - 0.875).abs() < 1e-12 && (f - 0.875).abs() < 1e-12);
            let (mass, calls) = walk(&p, None);
            assert!(mass.is_some());
            assert_eq!(DECISION.with(|r| r.get()), Some(expected));
            calls
        };
        measure(16, 0, Err("cost"));
        let near = measure(256, 1, Err("cost"));
        let far = measure(256, 0, Ok(1.));
        assert!(near > 0 && far <= near * 2);
    }

    #[test]
    fn reference_accepts_a_bounded_twist() {
        // z = 1 + uv/8. Integrate sqrt(1 + (u²+v²)/64) by its binomial
        // series on the unit square. The flux density is 1 - uv/8.
        let p = review_part(Review::Native(256, 0.125), 0, false);
        let [a, f] = walk(&p, None).0.unwrap();
        assert_eq!(DECISION.with(|r| r.get()), Some(Ok(1.)));
        assert!((a - 1.0051895061700595).abs() < 1e-12 && (f - 0.96875).abs() < 1e-12);

        let p = review_part(Review::Native(256, 0.5), 0, false);
        assert!(walk(&p, None).0.is_some());
        assert_eq!(DECISION.with(|r| r.get()), Some(Err("twist")));
    }

    #[test]
    fn reference_rejects_a_slow_nonbilinear_lift() {
        // The native left line misses a narrow area contribution near v=0.
        // Reference area from integrating |Su x Sv| on dyadically split
        // intervals at v=0 and u=1/2. Flux is 1 - (5 + 7 * 2^-24) / (48 * 2^15).
        let p = review_part(Review::SlowLift, 0, false);
        let [a, f] = walk(&p, None).0.unwrap();
        assert_eq!(DECISION.with(|r| r.get()), Some(Err("bilinear lift")));
        assert!((a - 1.000000000458052).abs() < 1e-12 && (f - 0.9999968210853467).abs() < 1e-12);
        let [forced, _] = walk(&p, Some(1.)).0.unwrap();
        assert!((forced - a).abs() > 1e-12);
    }

    fn fixture_part(name: &str) -> Part {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures")
            .join(name);
        crate::step::read_step_file(&path).unwrap()
    }

    #[test]
    fn placed_master_integrals_are_lazy_and_metered_in_file_coordinates() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/integration_budget_sheet.step.gz");
        let mut at = crate::step::IDENTITY;
        at[0][3] = 5.0;
        let source = crate::step::read_step_file(&path).unwrap();
        assert!(!source.measure_trims.is_empty());
        let face = 2;
        assert_eq!(source.face_source(face).unwrap().entity, 1315);

        let (moved, work) = evaluations_of(|| source.transformed(&at).unwrap());
        assert_eq!(work, 0, "a cold transform must not integrate");
        let (placed, work) =
            evaluations_of(|| crate::step::read_step_file_placed(&path, &at).unwrap());
        assert_eq!(work, 0, "a placed read must not integrate");
        assert!(placed.cache.iter().all(|cache| cache.mass.get().is_none()));

        // The first query does real work on this spline. Queries on the same part reuse it.
        let (moment, work) = evaluations_of(|| moved.face_moments(face).unwrap());
        assert!(work > 0, "the requested spline must actually integrate");
        assert_eq!(moment.area, source.face_moments(face).unwrap().area);
        assert_eq!(evaluations_of(|| moved.face_mass(face)).1, 0);

        // One evaluation permits entry into quadrature but cannot finish this face.
        // Start the per-face budget after the placed read, as the serve path does.
        let budget = 1;
        let bounded = placed.with_integration_budget(budget);
        let report = bounded.integration_budget().unwrap();
        assert_eq!(report.work[face], budget + 1);
        assert_eq!(
            report.work,
            source
                .with_integration_budget(budget)
                .integration_budget()
                .unwrap()
                .work
        );
        assert!(bounded.integration_refused(face));
        assert_eq!(evaluations_of(|| bounded.face_mass(face)), (None, 0));
    }

    /// A generic proper rigid motion: a turn of 0.7 rad about (1, 2, 3) and a shift.
    fn generic_motion() -> crate::step::Placement {
        let k = geom::unit([1.0, 2.0, 3.0]).unwrap();
        let (s, c) = 0.7f64.sin_cos();
        let shift = [123.4, -56.7, 89.1];
        std::array::from_fn(|i| {
            let mut row = [0.0; 4];
            for j in 0..3 {
                let skew = match (i, j) {
                    (0, 1) => -k[2],
                    (0, 2) => k[1],
                    (1, 0) => k[2],
                    (1, 2) => -k[0],
                    (2, 0) => -k[1],
                    (2, 1) => k[0],
                    _ => 0.0,
                };
                row[j] = if i == j { c } else { 0.0 } + s * skew + (1.0 - c) * k[i] * k[j];
            }
            row[3] = shift[i];
            row
        })
    }

    /// Every face integral the recognisers read, in order (all integrated on first use).
    fn integrate_all(part: &Part) -> Vec<Option<Vec<f64>>> {
        let mut out = Vec::new();
        for face in 0..part.faces.len() {
            out.push(part.face_terms(face).map(|m| m.to_vec()));
            let raw = part.face_raw_moments(face);
            out.push(raw.local.map(|m| m[..13].to_vec()));
            out.push(raw.centre.map(|m| [&m[..4], &m[13..]].concat()));
            out.push(part.face_moments(face).map(|m| {
                std::iter::once(m.area)
                    .chain(m.centroid)
                    .chain(m.area_vector)
                    .chain(m.second_moments.into_iter().flatten())
                    .collect()
            }));
        }
        out.push(
            part.volume_centroid()
                .map(|(v, c)| std::iter::once(v).chain(c).collect()),
        );
        out
    }

    /// Integrals carried through a rigid motion equal a fresh integration in the new frame
    /// to round-off, on plane, cylinder, open and closed-u B-spline faces, and cost no
    /// integrand evaluation. Each value is compared relative to the largest magnitude in
    /// its group (the moment groups are on the area scale), to 1e-11.
    #[test]
    fn rigid_motion_carries_face_integrals_to_round_off() {
        let at = generic_motion();
        let mut kinds = [false; 4];
        let mut selected = 0;
        for name in ["cast_bearing_unit.step.gz", "rotated_seam_band.step"] {
            let warm = fixture_part(name);
            for fc in &warm.faces {
                match &fc.surface {
                    Surface::Plane { .. } => kinds[0] = true,
                    Surface::Cylinder { .. } => kinds[1] = true,
                    s @ Surface::Freeform { .. } => {
                        kinds[if closed_spans(s).0.is_finite() { 3 } else { 2 }] = true
                    }
                    _ => {}
                }
            }
            let (_, cost) = evaluations_of(|| integrate_all(&warm));
            assert!(cost > 0);
            let moved = warm.transformed_carrying_integrals(&at).unwrap();
            let (carried, again) = evaluations_of(|| integrate_all(&moved));
            assert_eq!(again, 0, "{name}: a rigid motion integrates nothing again");
            // A cold quadrature over the same geometry independently checks the carried
            // moments. The public STEP transform now carries rather than reintegrating.
            let fresh = fixture_part(name).transformed_geometry(&at).unwrap();
            let (expected, cost) = evaluations_of(|| integrate_all(&fresh));
            assert!(cost > 0);
            assert_eq!(carried.len(), expected.len());
            // The boundary choice (the file's selected trim or the projected edges, #317) is
            // carried with the mass and is the one a cold integration of the moved part makes.
            let methods = |p: &Part| -> Vec<_> {
                (0..p.faces.len())
                    .map(|f| p.cache[f].mass.get().map(|m| m.method))
                    .collect()
            };
            assert_eq!(methods(&moved), methods(&fresh), "{name}: boundary choice");
            selected += methods(&moved)
                .iter()
                .filter(|m| matches!(m, Some(BoundaryMethod::Declared)))
                .count();
            let mut worst = 0.0f64;
            let mut compared = 0;
            for (k, (got, want)) in carried.iter().zip(&expected).enumerate() {
                let (Some(got), Some(want)) = (got, want) else {
                    assert_eq!(got.is_some(), want.is_some(), "{name} value {k}");
                    continue;
                };
                compared += 1;
                let size = want.iter().fold(0.0f64, |m, x| m.max(x.abs())).max(1e-300);
                for (g, w) in got.iter().zip(want) {
                    worst = worst.max((g - w).abs() / size);
                }
            }
            // Every face's mass, both groups and its moments were compared, not skipped.
            assert!(
                compared > 4 * warm.faces.len() - 4,
                "{name}: {compared} compared"
            );
            eprintln!("{name}: worst relative difference {worst:e}");
            // Both sides evaluate the same integrands at the same parameter nodes, so they
            // differ only by the round-off of a few dozen products and sums on each value
            // (about 1e-14 each, 2.4e-13 seen on the bearing unit): 1e-11 leaves that margin
            // while a wrong term (a missing parallel-axis or shift term) is of order 1.
            assert!(worst <= 1e-11, "{name}: {worst:e}");
        }
        assert_eq!(
            kinds, [true; 4],
            "plane, cylinder, B-spline, closed-u B-spline"
        );
        assert!(
            selected > 0,
            "a face measured on its selected trim was carried"
        );
    }

    /// A face the integration budget refused stays refused through a rigid motion and carries
    /// nothing, even a partial integration left in its cache; every other face carries its
    /// integrals and integrates nothing again.
    #[test]
    fn a_budget_refused_face_stays_refused_and_carries_nothing() {
        let part = grooved_solid();
        let work = part
            .with_integration_budget(u64::MAX)
            .integration_budget()
            .unwrap()
            .work
            .clone();
        let mut sorted = work.clone();
        sorted.sort_unstable();
        // Between the cheapest and the dearest face: some faces are refused, not all.
        let limit = sorted[sorted.len() / 2];
        let budgeted = part.with_integration_budget(limit);
        let refused = budgeted.integration_budget().unwrap().refused.clone();
        assert!(
            !refused.is_empty() && refused.len() < part.faces.len(),
            "{refused:?}"
        );
        // The budget's verdict on a copy whose every face holds an integration, the refused
        // faces' standing for a partial one (as a pass abandoned after its mass or one group
        // could leave): the motion must not carry those.
        let full = grooved_solid();
        let budgeted = budgeted.fresh_copy();
        for f in 0..full.faces.len() {
            let _ = full.face_moments(f);
            let cache = &budgeted.cache[f];
            if let Some(mass) = full.cache[f].mass.get() {
                let _ = cache.mass.set(FaceMass {
                    terms: mass.terms,
                    method: mass.method,
                    refused: mass.refused,
                });
            }
            if let Some(sides) = full.cache[f].sides.get() {
                let _ = cache.sides.set(sides.clone());
            }
            if let Some(raw) = full.cache[f].raw_moments.get() {
                let _ = cache.raw_moments.set(*raw);
            }
            if refused.contains(&f) {
                cache.refuse_trial((27, true, false));
            }
        }
        assert!(refused.iter().all(|&f| {
            budgeted.cache[f]
                .mass
                .get()
                .is_some_and(|m| m.terms.is_some())
                && budgeted.cache[f].raw_moments.get().is_some()
        }));
        let moved = budgeted
            .transformed_carrying_integrals(&generic_motion())
            .unwrap();
        for &f in &refused {
            assert!(moved.integration_refused(f), "face {f}");
            let cache = &moved.cache[f];
            assert!(
                cache.mass.get().is_none() && cache.raw_moments.get().is_none(),
                "face {f}"
            );
            assert!(!cache.trial_refused((27, true, false)), "face {f}");
        }
        let (moments, cost) = evaluations_of(|| {
            (0..moved.faces.len())
                .map(|f| moved.face_moments(f))
                .collect::<Vec<_>>()
        });
        assert_eq!(
            cost, 0,
            "kept faces carry their integrals; refused ones are not integrated"
        );
        for (f, m) in moments.iter().enumerate() {
            assert_eq!(m.is_none(), refused.contains(&f), "face {f}");
        }
    }

    /// `transformed` carries nothing: what a part was asked before never changes what its
    /// copy answers (only recognition's `transformed_carrying_integrals` carries).
    #[test]
    fn a_plain_transform_carries_no_integrals() {
        let at = generic_motion();
        let warm = grooved_solid();
        let _ = integrate_all(&warm);
        let moved = warm.transformed(&at).unwrap();
        assert!(moved.cache.iter().all(|c| c.mass.get().is_none()
            && c.raw_moments.get().is_none()
            && !c.trial_refused((27, true, false))));
        let (warmed, cost) = evaluations_of(|| integrate_all(&moved));
        assert!(cost > 0);
        let cold = integrate_all(&grooved_solid().transformed(&at).unwrap());
        let bits = |v: &[Option<Vec<f64>>]| {
            v.iter()
                .map(|x| {
                    x.as_ref()
                        .map(|x| x.iter().map(|y| y.to_bits()).collect::<Vec<_>>())
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(bits(&warmed), bits(&cold));
    }

    /// The face-moment group's change of reference (the shift e = Ro + t − o′ and the scale
    /// s′/s) carried exactly, where it is not round-off: the moved part's moment frames are
    /// displaced by (40, −25, 60) mm and scaled by 3 (a test hook), under a motion with a large
    /// translation, and the carried moments equal a fresh integration about those frames.
    #[test]
    fn the_local_reference_change_is_carried_exactly() {
        let mut at = generic_motion();
        at[0][3] = 25_000.0;
        at[1][3] = -40_000.0;
        let warm = grooved_solid();
        let _ = integrate_all(&warm);
        let moved = warm.transformed(&at).unwrap();
        let fresh = grooved_solid().transformed(&at).unwrap();
        let displaced = |part: &Part, run: &dyn Fn()| {
            MOVED_FRAME.with(|m| {
                m.set(Some((
                    part as *const Part as usize,
                    [40.0, -25.0, 60.0],
                    3.0,
                )))
            });
            run();
            MOVED_FRAME.with(|m| m.set(None));
        };
        displaced(&moved, &|| warm.carry_integrals(&moved, &at));
        let worst = std::cell::Cell::new(0.0f64);
        displaced(&fresh, &|| {
            for f in 0..fresh.faces.len() {
                let (Some(got), Some(want)) = (
                    moved.cache[f].raw_moments.get().and_then(|r| r.local),
                    fresh.face_raw_moments(f).local,
                ) else {
                    panic!("face {f}: no local group");
                };
                let size = want[..13].iter().fold(0.0f64, |m, x| m.max(x.abs()));
                for k in 0..13 {
                    worst.set(worst.get().max((got[k] - want[k]).abs() / size));
                }
            }
        });
        let worst = worst.get();
        eprintln!("worst relative difference {worst:e}");
        // As in `rigid_motion_carries_face_integrals_to_round_off`: round-off of a few dozen
        // products and sums; a dropped shift or scale term is of order 1 here.
        assert!(worst <= 1e-11, "{worst:e}");
    }

    /// Along-v refusals go only with a carried integration: a face whose shared integration is
    /// not carried (its face-moment group refused here) keeps none.
    #[test]
    fn refusals_are_carried_only_with_the_integration() {
        let part = grooved_solid();
        POISONED_GROUP.with(|g| g.set(Some(true)));
        let _ = part.face_raw_moments(0);
        POISONED_GROUP.with(|g| g.set(None));
        assert!(part.face_raw_moments(0).local.is_none());
        part.cache[0].refuse_trial((9, true, false));
        let moved = part
            .transformed_carrying_integrals(&generic_motion())
            .unwrap();
        assert!(moved.cache[0].raw_moments.get().is_none());
        assert!(!moved.cache[0].trial_refused((9, true, false)));
        // Another face, whose integration is carried, carries its refusals with it.
        part.cache[1].refuse_trial((9, true, false));
        let moved = part
            .transformed_carrying_integrals(&generic_motion())
            .unwrap();
        assert!(moved.cache[1].raw_moments.get().is_some());
        assert!(moved.cache[1].trial_refused((9, true, false)));
    }

    /// The along-v refusals and the mass boundary choice survive a rigid motion as they are.
    #[test]
    fn rigid_motion_carries_trial_refusals() {
        let part = crate::step::read_step(steep_in_v_face(4, 160.0).as_bytes()).unwrap();
        let _ = steep_area(&part);
        assert!(part.cache[0].trial_refused((1, false, false)));
        let moved = part
            .transformed_carrying_integrals(&generic_motion())
            .unwrap();
        assert!(moved.cache[0].trial_refused((1, false, false)));
        assert_eq!(
            moved.cache[0].mass.get().map(|m| m.method),
            part.cache[0].mass.get().map(|m| m.method)
        );
    }

    /// A scale, a mirror or a unit change is not a rigid motion: `transformed` refuses it,
    /// and nothing is carried by it, so each face integrates again.
    #[test]
    fn non_rigid_placements_carry_nothing() {
        let warm = grooved_solid();
        let _ = integrate_all(&warm);
        let diagonal = |d: [f64; 3]| -> crate::step::Placement {
            std::array::from_fn(|i| {
                let mut row = [0.0; 4];
                row[i] = d[i];
                row[3] = 5.0;
                row
            })
        };
        for (what, at) in [
            ("scale", diagonal([2.0, 2.0, 2.0])),
            ("mirror", diagonal([-1.0, 1.0, 1.0])),
            ("unit change", diagonal([25.4, 25.4, 25.4])),
        ] {
            assert!(warm.transformed_carrying_integrals(&at).is_err(), "{what}");
            let cold = grooved_solid();
            warm.carry_integrals(&cold, &at);
            for c in &cold.cache {
                assert!(
                    c.mass.get().is_none() && c.raw_moments.get().is_none(),
                    "{what}"
                );
                assert!(!c.trial_refused((27, true, false)), "{what}");
            }
            let (_, cost) = evaluations_of(|| integrate_all(&cold));
            assert!(cost > 0, "{what} recomputes");
        }
    }

    mod transferred_fold {
        include!("../tests/common/transferred_fold.rs");
    }

    #[test]
    fn a_rejected_transfer_does_not_stall_an_enclosing_watch() {
        let step = transferred_fold::step(-0.157, 1e-6);
        let part = crate::read_step(step.as_bytes()).unwrap();
        let outer = watch_feet(|| {
            assert!(part.declared_boundary(0).is_none());
            FaceMass::legacy(part.raw_face_terms(0))
        });
        assert_eq!(outer.terms.map(|m| m[0]), Some(0.08453333333333336));
        assert!(!STALLED_FOOT.get());
        assert_eq!(part.face_moments(0).unwrap().area, 0.08453333333333336);
        assert_eq!(
            part.measured_boundary_length(0, |e| 1000. * (e + 1) as f64),
            Some(3000.)
        );
        assert!(part.face_projected_moments(0, [0., 0., 1.]).is_some());

        // The discarded trial must also preserve an earlier, unrelated stall.
        let other = crate::read_step(step.as_bytes()).unwrap();
        let stalled = watch_feet(|| {
            STALLED_FOOT.set(true);
            assert!(other.declared_boundary(0).is_none());
            FaceMass::legacy(other.raw_face_terms(0))
        });
        assert!(stalled.terms.is_none());
        assert_eq!(other.face_mass(0).unwrap()[0], 0.08453333333333336);
    }

    #[test]
    fn an_accepted_transfer_replays_a_stall_on_every_read() {
        // The parabola touches the fold. A loose STEP uncertainty admits the
        // transfer despite the stalled foot. Check the read itself, since a
        // later integration can also encounter the stall independently.
        let step = transferred_fold::step(-0.16, 0.1);
        for warm in [false, true] {
            let part = crate::read_step(step.as_bytes()).unwrap();
            let mut at = crate::step::IDENTITY;
            at[0][3] = 5.;
            let moved = part.transformed(&at).unwrap();
            for p in [&part, &moved] {
                for mesh in [false, true] {
                    let read = || {
                        if mesh {
                            p.mesh_declared_boundary(0)
                        } else {
                            p.declared_boundary(0)
                        }
                    };
                    if warm {
                        assert!(read().is_some());
                        assert!(STALLED_FOOT.replace(false));
                    }
                    let result = watch_feet(|| {
                        assert!(read().is_some());
                        FaceMass::legacy(Some([1.; 5]))
                    });
                    assert_eq!(result.terms, None, "warm={warm}, mesh={mesh}");
                }
                assert_eq!(p.face_mass(0), None);
            }
        }
    }

    /// A sheet 20 mm wide bent back on itself 50 mm out, `gap` apart at the mouth, and its
    /// edges: v = 0, u = 1, v = 1 and u = 0, the last two directions against its loop.
    fn bent_sheet(gap: f64) -> (Surface, Vec<crate::brep::Edge>) {
        strip([[0., 0.], [100., gap / 2.], [0., gap]], 20., 0.)
    }

    /// A quadratic profile in x and z along y, 0 to `width`, and its edges, the first bowed out
    /// of the strip by `bow` at its middle.
    fn strip(profile: [[f64; 2]; 3], width: f64, bow: f64) -> (Surface, Vec<crate::brep::Edge>) {
        let at = |i: usize, y: f64| [profile[i][0], y, profile[i][1]];
        let knots = || vec![0., 0., 0., 1., 1., 1.];
        let net = (0..3).map(|i| vec![at(i, 0.), at(i, width)]).collect();
        let ones = vec![vec![1.; 2]; 3];
        let skin = crate::nurbs::NurbsSurface::new(2, 1, net, ones, knots(), vec![0., 0., 1., 1.]);
        let bend = |y: f64, bow: f64| {
            let mut points: Vec<_> = (0..3).map(|i| at(i, y)).collect();
            points[1][1] -= 2. * bow;
            Curve::Nurbs(crate::nurbs::NurbsCurve::new(2, points, vec![1.; 3], knots()).unwrap())
        };
        let across = |i: usize| Curve::Line {
            origin: at(i, 0.),
            dir: [0., width, 0.],
        };
        let edges = vec![
            (bend(0., bow), (0, 1)),
            (across(2), (1, 2)),
            (bend(width, 0.), (3, 2)),
            (across(0), (0, 3)),
        ]
        .into_iter()
        .map(|(curve, vertices)| {
            let samples: Vec<_> = (0..=16).map(|j| curve.value(j as f64 / 16.)).collect();
            crate::brep::Edge::new(curve, samples[0], samples[16], vertices, true, samples)
        })
        .collect();
        let surface = Surface::Freeform {
            kind: "BSPLINE",
            surface: Box::new(skin.unwrap()),
        };
        (surface, edges)
    }

    /// The sheet with the file's curves for its edges, its loop starting at edge `first`.
    fn sheet_with_curves(
        (surface, edges): (Surface, Vec<crate::brep::Edge>),
        first: usize,
        uncertainty: f64,
        curves: [Option<&[[f64; 2]]>; 4],
    ) -> Part {
        use crate::brep::{Face, Loop, RawCurve2d, TrimCarrier};
        let mut lp = vec![(0, true), (1, true), (2, false), (3, false)];
        lp.rotate_left(first);
        let given: Vec<_> = curves
            .into_iter()
            .enumerate()
            .filter_map(|(edge, points)| {
                let points = points?.to_vec();
                let spans = points.len() - 1;
                let mut multiplicities = vec![1; spans + 1];
                (multiplicities[0], multiplicities[spans]) = (2, 2);
                let raw = RawCurve2d::BSpline {
                    degree: 1,
                    points,
                    multiplicities,
                    knots: (0..=spans).map(|k| k as f64 / spans as f64).collect(),
                    weights: None,
                };
                Some((edge, raw))
            })
            .collect();
        let trims = given
            .iter()
            .map(|(e, raw)| (*e, Some((TrimCarrier::Faces(vec![0]), raw.clone()))))
            .collect();
        let slots = (0..given.len()).collect();
        let mut part = Part::new(vec![Face::new(surface, vec![Loop::new(lp)])], edges, vec![])
            .with_file_pcurves(
                std::collections::BTreeMap::from([(0, given)]),
                std::collections::BTreeMap::from([(0, slots)]),
                (1., 1.),
                Some(uncertainty),
            );
        part.measure_trims = trims;
        part
    }

    /// The bent sheet's sides in its own parameters, in the order of its edges.
    const SIDES: [&[[f64; 2]]; 4] = [
        &[[0., 0.], [1., 0.]],
        &[[1., 0.], [1., 1.]],
        &[[0., 1.], [1., 1.]],
        &[[0., 0.], [0., 1.]],
    ];

    /// Its area, by length of the parabola.
    fn bent_area(gap: f64) -> f64 {
        20. * (0.5 * 200f64.hypot(gap) + gap * gap / 400. * (200. / gap).asinh())
    }

    /// Curves the file gives in the sheet's own parameters need no feet, and are not judged by
    /// the 3D edges; one missing, one rejected for lying off its edge, or one given in a
    /// neighbour's surface does need them, and then the edges judge the walk (#815).
    #[test]
    fn a_hairpin_is_judged_unless_measured_on_its_own_curves() {
        use crate::brep::{RawCurve2d, TrimCarrier};
        let measured = |part: &Part, gap: f64, own: bool, case: &str| {
            let area = part.face_mass(0).map(|m| m[0]);
            assert!(
                area.is_some_and(|a| (a - bent_area(gap)).abs() <= 1e-9 * a),
                "{case}, gap {gap}: {area:?}"
            );
            let method = part.cache[0].mass.get().unwrap().method;
            assert_eq!(
                part.measured_on_file_curves(0, method),
                own,
                "{case}, gap {gap}"
            );
        };
        for gap in [0.05, 0.01] {
            for first in 0..4 {
                let sheet = |curves| sheet_with_curves(bent_sheet(gap), first, 1e-7, curves);
                measured(&sheet(SIDES.map(Some)), gap, true, "all given");
                for missing in 0..4 {
                    let mut curves = SIDES.map(Some);
                    curves[missing] = None;
                    measured(&sheet(curves), gap, false, "one missing");
                }
                // Drawn down the middle of the sheet, 10 mm from its edge.
                let mut curves = SIDES.map(Some);
                curves[0] = Some(&[[0., 0.5], [1., 0.5]]);
                measured(&sheet(curves), gap, false, "one rejected");
                // The same bend, given in the plane it lies in.
                let mut carried = sheet(SIDES.map(Some));
                let plane = Surface::Plane {
                    frame: geom::Frame::new([0.; 3], [1., 0., 0.], [0., 0., 1.], [0., -1., 0.]),
                };
                let bend = RawCurve2d::BSpline {
                    degree: 2,
                    points: vec![[0., 0.], [100., gap / 2.], [0., gap]],
                    multiplicities: vec![3, 3],
                    knots: vec![0., 1.],
                    weights: None,
                };
                carried
                    .measure_trims
                    .insert(0, Some((TrimCarrier::Detached(Box::new(plane)), bend)));
                measured(&carried, gap, false, "one carried over");
                assert!(
                    carried
                        .declared_boundary(0)
                        .is_some_and(|b| b.edges[&0].is_transferred())
                );
            }
        }
    }

    /// A curve drawn out and back on the wrong leg is the file's own error, and no walk on it
    /// gives the face. This asked for no area until #857; now a folded patch whose 3D edges are
    /// its own four sides is measured whole by them. Area, centre and second moments are from
    /// an integral of the parabola made outside haecceity.
    #[test]
    fn a_curve_drawn_on_the_wrong_leg_gives_way_to_edges_that_are_the_sides() {
        let mut curves = SIDES.map(Some);
        curves[0] = Some(&[[0., 0.], [0.5, 0.], [0., 0.]]);
        for first in 0..4 {
            let part = sheet_with_curves(bent_sheet(0.05), first, 0.1, curves);
            assert_eq!(part.declared_boundary(0).map(|b| b.edges.len()), Some(4));
            let near = |got: f64, want: f64, size: f64| {
                assert!((got - want).abs() <= 1e-9 * size, "{first}: {got} {want}");
            };
            near(part.face_mass(0).unwrap()[0], bent_area(0.05), 2000.);
            let got = part.face_moments(0).unwrap();
            near(got.area, 2000.0011858996024, 2000.);
            for (x, want) in got.centroid.iter().zip([25.000013261237516, 10., 0.025]) {
                near(*x, want, 100.);
            }
            let want = [416667.32972861215, 66666.70619665342, 0.6250000390624899];
            for (k, want) in want.into_iter().enumerate() {
                near(got.second_moments[k][k], want, 4e5);
            }
        }
    }

    /// The same curve on the sheet trimmed short of its far side: the edges aren't the four
    /// sides, so nothing says how much of the sheet is meant. The walk goes out and back on one
    /// leg, and its area, next to none, is not published.
    #[test]
    fn a_curve_drawn_on_the_wrong_leg_of_a_trimmed_sheet_is_not_measured() {
        let (surface, mut edges) = bent_sheet(0.05);
        let end = 0.98;
        let short = |y: f64| {
            let at = |s: f64, t: f64| [100. * (s + t) - 200. * s * t, y, 0.025 * (s + t)];
            let points = vec![at(0., 0.), at(0., end), at(end, end)];
            let knots = vec![0., 0., 0., end, end, end];
            Curve::Nurbs(crate::nurbs::NurbsCurve::new(2, points, vec![1.; 3], knots).unwrap())
        };
        let far = [200. * end * (1. - end), 0., 0.05 * end];
        let across = Curve::Line {
            origin: far,
            dir: [0., 20., 0.],
        };
        for (edge, curve, length) in [(0, short(0.), end), (1, across, 1.), (2, short(20.), end)] {
            let samples: Vec<_> = (0..=16)
                .map(|j| curve.value(length * f64::from(j) / 16.))
                .collect();
            let vertices = edges[edge].vertices;
            edges[edge] =
                crate::brep::Edge::new(curve, samples[0], samples[16], vertices, true, samples);
        }
        let curves: [Option<&[[f64; 2]]>; 4] = [
            Some(&[[0., 0.], [0.5, 0.], [0., 0.]]),
            Some(&[[0.98, 0.], [0.98, 1.]]),
            Some(&[[0., 1.], [0.98, 1.]]),
            Some(&[[0., 0.], [0., 1.]]),
        ];
        for first in 0..4 {
            let sheet = (surface.clone(), edges.clone());
            let part = sheet_with_curves(sheet, first, 0.1, curves);
            assert_eq!(part.declared_boundary(0).map(|b| b.edges.len()), Some(4));
            assert!(part.raw_face_terms(0).is_none_or(|t| t[0] < 1900.));
            assert_eq!(part.face_mass(0), None);
        }
    }

    /// Edges are matched to a patch's sides strictly, however loose the file: with one end of
    /// the sheet drawn on the other leg, 0.05 mm away where the file allows 0.1, and no curve
    /// given for it, its edges aren't the four sides, and it isn't measured whole.
    #[test]
    fn an_edge_on_the_other_leg_is_not_a_side() {
        let (surface, mut edges) = bent_sheet(0.05);
        edges[1].curve = Curve::Line {
            origin: [0.; 3],
            dir: [0., 20., 0.],
        };
        edges[1].samples = (0..=16).map(|j| [0., 1.25 * f64::from(j), 0.]).collect();
        let mut curves = SIDES.map(Some);
        curves[1] = None;
        for first in 0..4 {
            let sheet = (surface.clone(), edges.clone());
            let part = sheet_with_curves(sheet, first, 0.1, curves);
            assert_eq!(part.face_mass(0), None);
        }
    }

    /// The two bends and the far side drawn on the near leg, 0.05 mm off, which the file's 0.1
    /// allows, and no curve given for the near side: 0.5 mm² lie between them, of a sheet of 4000.
    /// The near side's feet are on the surface. No looseness explains the vector its edges bound,
    /// so they decide, though no foot is in doubt.
    #[test]
    fn edges_that_are_not_loose_decide() {
        let bend = [[0., 1.], [0.25, 1.], [0.5, 1.], [0.25, 0.999], [0., 1.]];
        let mut curves = SIDES.map(Some);
        curves[0] = Some(&[[0., 0.], [0.5, 0.], [0., 0.]]);
        curves[1] = Some(&[[0., 0.], [0., 1.]]);
        curves[2] = Some(&bend);
        curves[3] = None;
        for first in 0..4 {
            let part = sheet_with_curves(bent_sheet(0.05), first, 0.1, curves);
            assert_eq!(part.declared_boundary(0).map(|b| b.edges.len()), Some(3));
            let raw = part.raw_face_terms(0).unwrap()[0];
            assert!((raw - 0.5).abs() < 1e-6, "{raw}");
            assert_eq!(part.face_mass(0), None);
        }
    }

    /// The edges of the bent sheet bound 2 mm² across a mouth of 0.1 mm, whichever way they are
    /// listed. Any part of one leg left out of its integral leaves the other's area vector
    /// open: a quarter of a leg, 0.14 of what is left, which real files' loose edges reach;
    /// half a leg, 0.33.
    #[test]
    fn an_integral_short_of_half_a_leg_belies_its_edges() {
        use crate::brep::{Face, Loop};
        let (surface, edges) = bent_sheet(0.1);
        for turned in [false, true] {
            let mut loops = vec![(0, true), (1, true), (2, false), (3, false)];
            if turned {
                loops = loops.into_iter().rev().map(|(e, f)| (e, !f)).collect();
            }
            let face = Face::new(surface.clone(), vec![Loop::new(loops)]);
            let part = Part::new(vec![face], edges.clone(), vec![]);
            let whole = part.raw_face_terms(0).unwrap();
            assert!((whole[0] - 2000.).abs() < 0.01, "{whole:?}");
            assert!(!part.belies_its_edges(0, whole, &[1.]));
            // The lower leg faces +z, to 1 part in 1000.
            let without = |area: f64| {
                let mut terms = whole;
                terms[0] -= area;
                terms[4] -= area;
                terms
            };
            assert!(!part.belies_its_edges(0, without(250.), &[1.]));
            assert!(part.belies_its_edges(0, without(500.), &[1.]));
            // All but nothing left, as walked out and back on one leg.
            assert!(part.belies_its_edges(0, [2.5e-4, 0., 0., 0., 0.], &[1.]));
            assert!(part.belies_its_edges(0, [0.; 5], &[1.]));
            // An edge stopping 0.001 mm short leaves the wire open: nothing is said of it.
            let mut short = part.edges.clone();
            short[1].curve = Curve::Line {
                origin: [0., 0., 0.1],
                dir: [0., 19.999, 0.],
            };
            short[1].end = [0., 19.999, 0.1];
            let open = Part::new(part.faces.clone(), short, vec![]);
            assert!(!open.belies_its_edges(0, [2.5e-4, 0., 0., 0., 0.], &[1.]));
        }
    }

    /// Weights of 1000 inside an edge crowd a third of its length into each thousandth of its
    /// parameter at its ends: the wire's integral is refined there, or says nothing.
    #[test]
    fn a_heavily_weighted_edge_is_integrated_to_its_end() {
        use crate::brep::{Face, Loop};
        let (surface, mut edges) = bent_sheet(1.);
        let area = |edges: &[crate::brep::Edge], floor: f64| {
            let lp = vec![(0, true), (1, true), (2, false), (3, false)];
            let face = Face::new(surface.clone(), vec![Loop::new(lp)]);
            let part = Part::new(vec![face], edges.to_vec(), vec![]);
            part.edge_area_vector(0, &[1.], floor).map(|w| w.vector)
        };
        let plain = area(&edges, 1e-9).unwrap();
        let Curve::Line { origin, dir } = edges[1].curve else {
            unreachable!()
        };
        let points = (0..4).map(|i| geom::add(origin, geom::scale(dir, i as f64 / 3.)));
        let weights = vec![1., 1e3, 1e3, 1.];
        let knots = vec![0., 0., 0., 0., 1., 1., 1., 1.];
        let crowded = crate::nurbs::NurbsCurve::new(3, points.collect(), weights, knots);
        edges[1].curve = Curve::Nurbs(crowded.unwrap());
        assert!(geom::dist(area(&edges, 1e-9).unwrap(), plain) < 1e-8);
        assert!(area(&edges, 0.).is_none());
    }

    /// A known limit: a strip 0.02 mm wide, one long edge 0.009 mm off it, within the file's
    /// 0.01 mm. The edges bound a third more than the strip holds, and neither the walk's area
    /// nor the whole patch's, both right, is believed: the loose edge is walked on the file's own
    /// curve, and there are no feet to ask ([`Part::is_loosely_edged`]). The raw terms stay.
    #[test]
    fn a_strip_as_narrow_as_its_edges_are_loose_is_refused_both_ways() {
        let profile = [[0., 0.], [50., 20.], [100., 0.]];
        let mut curves = SIDES.map(Some);
        curves[2] = None;
        let part = sheet_with_curves(strip(profile, 0.02, 0.009), 0, 0.01, curves);
        assert!(part.fallback_patch_direction(0).is_some());
        let patch = Rectangle::FullPatch.integrate(&part.faces[0].surface, mass_density);
        let area = patch.unwrap()[0];
        assert!(part.belies_its_edges(0, patch.unwrap(), &[1.]));
        let raw = part.raw_face_terms(0).unwrap()[0];
        assert!((raw / area - 1.).abs() < 1e-9, "{raw} for {area}");
        assert_eq!(part.face_mass(0), None);
        assert_eq!(part.face_moments(0), None);
    }

    /// A part of one face whose four edges, each through a middle pole, run round it: the last two
    /// against its loop.
    fn sliver(surface: &Surface, poles: [[V3; 3]; 4], first: usize, uncertainty: f64) -> Part {
        let knots = || vec![0., 0., 0., 1., 1., 1.];
        let ends = [(0, 1), (1, 2), (3, 2), (0, 3)];
        let edges = poles.into_iter().zip(ends).map(|(poles, vertices)| {
            let curve = crate::nurbs::NurbsCurve::new(2, poles.to_vec(), vec![1.; 3], knots());
            let curve = Curve::Nurbs(curve.unwrap());
            let samples: Vec<_> = (0..=16).map(|j| curve.value(j as f64 / 16.)).collect();
            crate::brep::Edge::new(curve, samples[0], samples[16], vertices, true, samples)
        });
        let sheet = (surface.clone(), edges.collect());
        sheet_with_curves(sheet, first, uncertainty, [None; 4])
    }

    /// A sliver 25 mm long and 0.01 wide of a sheet of 60 by 40 mm that sags by 4 and 2, one long
    /// edge bowed 0.006 mm off it. Nothing else of the sheet is near, and its area is no less sure
    /// than with exact edges; but where the file claims edges truer than that, it is refused.
    #[test]
    fn a_sliver_with_a_loose_edge_keeps_its_area() {
        let knots = || vec![0., 0., 0., 1., 1., 1.];
        let (sag_x, sag_y) = ([0., 8., 0.], [0., 4., 0.]);
        let net = |i: usize, j: usize| [30. * i as f64, 20. * j as f64, sag_x[i] + sag_y[j]];
        let net = (0..3)
            .map(|i| (0..3).map(|j| net(i, j)).collect())
            .collect();
        let ones = vec![vec![1.; 3]; 3];
        let sheet = crate::nurbs::NurbsSurface::new(2, 2, net, ones, knots(), knots());
        let sheet = Surface::Freeform {
            kind: "BSPLINE",
            surface: Box::new(sheet.unwrap()),
        };
        // The sheet's parabola between two points on a line of it, its middle lifted.
        let bend = |a: [f64; 2], b: [f64; 2], lift: V3| {
            let [from, mid, to] = [0., 0.5, 1.].map(|t| {
                sheet.value(
                    (a[0] + t * (b[0] - a[0])) / 60.,
                    (a[1] + t * (b[1] - a[1])) / 40.,
                )
            });
            let pole = [0, 1, 2].map(|k| 2. * (mid[k] + lift[k]) - 0.5 * (from[k] + to[k]));
            [from, pole, to]
        };
        let ([x0, x1], [y0, y1]) = ([20., 45.], [15., 15.01]);
        let (_, su, sv) = point_and_partials(&sheet, 32.5 / 60., y1 / 40.);
        let normal = geom::unit(geom::cross(su, sv)).unwrap();
        let area = |off: f64, uncertainty: f64| {
            let edges = [
                bend([x0, y0], [x1, y0], [0.; 3]),
                bend([x1, y0], [x1, y1], [0.; 3]),
                bend([x0, y1], [x1, y1], geom::scale(normal, off)),
                bend([x0, y0], [x0, y1], [0.; 3]),
            ];
            let part = sliver(&sheet, edges, 0, uncertainty);
            assert_eq!(part.face_moments(0).is_some(), part.face_mass(0).is_some());
            part.face_mass(0).map(|m| m[0])
        };
        let exact = area(0., 0.02).unwrap();
        let loose = area(0.006, 0.02).unwrap();
        assert!((loose / exact - 1.).abs() < 1e-3, "{loose} for {exact}");
        assert_eq!(area(0.006, 1e-3), None);
    }

    /// A bent sheet with loose edges whose mass hung on being asked first. The moments' second
    /// walk took another leg, and left its loop's direction with the mass, which the side net then
    /// refused.
    #[test]
    fn a_mass_is_the_same_alone_and_with_the_moments() {
        // The bent profile at both ends of y, -20 and 40; the face takes 0 to 20 of it.
        let net =
            [[0., 0.], [120., 0.025], [0.6, 0.05]].map(|[x, z]| vec![[x, -20., z], [x, 40., z]]);
        let sheet = crate::nurbs::NurbsSurface::new(
            2,
            1,
            net.to_vec(),
            vec![vec![1.; 2]; 3],
            vec![0., 0., 0., 1., 1., 1.],
            vec![0., 0., 1., 1.],
        );
        let sheet = Surface::Freeform {
            kind: "BSPLINE",
            surface: Box::new(sheet.unwrap()),
        };
        let bend = |a: [f64; 2], b: [f64; 2], bow: V3| {
            let [from, mid, to] = [0., 0.5, 1.]
                .map(|t| sheet.value(a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])));
            [
                from,
                [0, 1, 2].map(|k| 2. * (mid[k] + bow[k]) - 0.5 * (from[k] + to[k])),
                to,
            ]
        };
        let ([ua, ub], [va, vb]) = ([0.254, 0.746], [20. / 60., 40. / 60.]);
        let edges = [
            bend([ua, va], [ub, va], [0., 0., 0.012]),
            bend([ub, va], [ub, vb], [0., 0., 1e-6]),
            bend([ua, vb], [ub, vb], [0., 0.03, 0.]),
            bend([ua, va], [ua, vb], [0.; 3]),
        ];
        let part = sliver(&sheet, edges, 0, 0.01);
        let alone = part.fresh_copy().face_mass(0);
        assert!(
            alone.is_some_and(|m| (m[0] / 580. - 1.).abs() < 5e-3),
            "{alone:?}"
        );
        let _ = part.face_moments(0);
        assert_eq!(part.face_mass(0), alone);
    }

    /// The bent end of a sheet folded to 0.002 mm, 1.34 mm² of it, one edge 0.03 mm off, in one
    /// solid with a cube of 1 mm. Its area is right, but the walk refined for its moments loses a
    /// quarter of it. The last walk, about the centroid those moments give, finds it whole again,
    /// so its check does not keep a centroid short of that quarter from the inertia: theirs does,
    /// where the solid is not refused as open.
    #[test]
    fn a_solids_inertia_needs_moments_of_the_whole_sheet() {
        use crate::brep::{Loop, Solid};
        use crate::volume::tests::{extruded_sheet, line_edge};
        let corners = [[-76.5, 9.5], [-75.5, 9.5], [-75.5, 10.5], [-76.5, 10.5]];
        let square = (0..4)
            .map(|i| {
                let j = (i + 1) % 4;
                let at = |[x, y]: [f64; 2]| [x, y, -0.5];
                line_edge(at(corners[i]), at(corners[j]), (i, j))
            })
            .collect();
        let axes = ([1., 0., 0.], [0., 1., 0.], [0., 0., 1.]);
        let lp = Loop::new((0..4).map(|i| (i, true)).collect());
        let cube = extruded_sheet(axes, square, vec![lp], [0., 0., 1.]);
        let (surface, _) = strip([[0., 0.], [2., 0.001], [0.3, 0.002]], 20., 0.);
        let bend = |a: [f64; 2], b: [f64; 2], off: V3| {
            let [from, mid, to] = [0., 0.5, 1.]
                .map(|t| surface.value(a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])));
            let pole = [0, 1, 2].map(|k| 2. * (mid[k] + off[k]) - 0.5 * (from[k] + to[k]));
            [from, pole, to]
        };
        let sheet = sliver(
            &surface,
            [
                bend([0.414, 0.], [0.586, 0.], [0., 0.001, 0.]),
                bend([0.586, 0.], [0.586, 1.], [0.; 3]),
                bend([0.414, 1.], [0.586, 1.], [0., 0., -0.03]),
                bend([0.414, 0.], [0.414, 1.], [0.; 3]),
            ],
            0,
            1e-7,
        );
        let (mut faces, mut edges) = (sheet.faces, sheet.edges);
        for mut edge in cube.edges {
            edge.vertices = (edge.vertices.0 + 4, edge.vertices.1 + 4);
            edges.push(edge);
        }
        for mut face in cube.faces {
            let lp = &mut face.loops[0].edges;
            lp.iter_mut().for_each(|(e, _)| *e += 4);
            faces.push(face);
        }
        let whole = Solid::new((0..faces.len()).collect());
        let part = Part::new(faces, edges, vec![whole]);
        let area = part.face_mass(0).unwrap()[0];
        assert!((area / 1.3379 - 1.).abs() < 1e-3, "{area}");
        let centre = part.face_raw_moments(0).centre.unwrap();
        assert!(centre[0] < 0.8 * area, "{} of {area}", centre[0]);
        let faces = &part.solids[0].faces;
        let reference = part.solid_integral_reference(faces).unwrap();
        assert_eq!(part.solid_centroid_flux(faces, reference), None);
        assert_eq!(part.solid_inertia(0), None);
    }

    /// Such a sliver of one leg of a bent sheet, 5 mm from the bend, its edge along the leg as loose
    /// as it is wide. With the legs 0.009 mm apart there the edge may as well be of the other: main
    /// gave the same 0.2 mm² to the sheet between the two, round the bend, of 200. No edge tells
    /// them apart, and both are refused. With the legs 0.06 apart the sliver stands.
    #[test]
    fn a_sliver_beside_another_leg_is_refused() {
        let area = |gap: f64, round_the_bend: bool| {
            let (sheet, _) = bent_sheet(gap);
            let leg = |far: f64| 0.5 - (far / 200.).sqrt();
            let (near, mut far) = (leg(5.), leg(5.01));
            if round_the_bend {
                far = 1. - far;
            }
            let line = |a: (f64, f64), b: (f64, f64), off: f64| {
                let (from, to) = (sheet.value(a.0, a.1), sheet.value(b.0, b.1));
                let mut pole = geom::scale(geom::add(from, to), 0.5);
                pole[2] += 2. * off;
                [from, pole, to]
            };
            let edges = [
                line((far, 0.), (near, 0.), 0.),
                line((near, 0.), (near, 1.), 0.),
                line((far, 1.), (near, 1.), 0.),
                line((far, 0.), (far, 1.), 0.01),
            ];
            sliver(&sheet, edges, 0, 0.02).face_mass(0).map(|m| m[0])
        };
        assert_eq!(area(0.03, false), None);
        assert_eq!(area(0.03, true), None);
        let stands = area(0.2, false).unwrap();
        assert!((stands / 0.2 - 1.).abs() < 5e-3, "{stands}");
    }

    /// Legs closer than the rounding of their coordinates bound no area to miss: 100 mm along
    /// 240 mm of edge leaves 5.3e-12 mm², and 1e-13 mm across a mouth of 20 mm is 2e-12.
    #[test]
    fn edges_say_nothing_below_their_rounding() {
        use crate::brep::{Face, Loop};
        for (gap, belied) in [(1e-13, false), (1e-12, true)] {
            let (surface, edges) = bent_sheet(gap);
            let lp = vec![(0, true), (1, true), (2, false), (3, false)];
            let part = Part::new(vec![Face::new(surface, vec![Loop::new(lp)])], edges, vec![]);
            assert_eq!(part.belies_its_edges(0, [0.; 5], &[1.]), belied, "{gap}");
        }
    }

    /// A moment integral that runs after the mass is cached is refused by a stall too,
    /// and the stall stays recorded for an enclosing publication (#815).
    #[test]
    fn a_stall_during_a_later_moment_integral_refuses_it_and_stays_recorded() {
        STALLED_FOOT.set(false);
        assert_eq!(refuse_on_stall(|| Some(3.0)), Some(3.0));
        assert!(!STALLED_FOOT.get());
        assert_eq!(
            refuse_on_stall(|| {
                STALLED_FOOT.set(true);
                Some(3.0)
            }),
            None
        );
        assert!(STALLED_FOOT.get(), "the enclosing publication must see it");
        // A stall already recorded outside is not erased by a clean call.
        assert_eq!(refuse_on_stall(|| Some(4.0)), Some(4.0));
        assert!(STALLED_FOOT.get());
        STALLED_FOOT.set(false);
        // Nested: an inner refusal reaches the outer one, which refuses too.
        let outer = refuse_on_stall(|| {
            let inner = refuse_on_stall(|| {
                STALLED_FOOT.set(true);
                Some(1.0)
            });
            assert_eq!(inner, None);
            Some(2.0)
        });
        assert_eq!(outer, None);
        STALLED_FOOT.set(false);
    }

    /// A foot that stalls once the mass is known costs the moments asked for, not the mass: asked
    /// first, the mass would not have met it. One that stalls before costs both.
    #[test]
    fn a_stall_after_the_mass_is_known_refuses_the_moments_alone() {
        // (Bowed, so that no whole patch stands in for the walk.)
        let sheet = strip([[0., 0.], [100., 2.5], [0., 5.]], 20., 1e-3);
        let part = sheet_with_curves(sheet, 0, 0.01, [None; 4]);
        assert!(part.fallback_patch_direction(0).is_none());
        let alone = part.fresh_copy().face_mass(0);
        assert!(alone.is_some());
        for (when_settled, want) in [(true, alone), (false, None)] {
            let part = part.fresh_copy();
            let met = std::cell::Cell::new(false);
            let moments = part.moment_integral::<6, 2>(0, [0, 2, 3, 4, 5], false, |p, su, sv| {
                if walk_counts_for_mass() != when_settled {
                    met.set(true);
                    STALLED_FOOT.set(true);
                }
                let n = geom::cross(su, sv);
                let w = geom::norm(n);
                // The second oscillates along the straight edges: they are walked again for it.
                [w, (9. * p[1]).sin() * w, geom::dot(p, n), n[0], n[1], n[2]]
            });
            assert!(met.get());
            assert_eq!(moments, None);
            assert_eq!(part.face_mass(0), want);
            assert!(!STALLED_FOOT.get());
        }
    }

    /// Face moments and the solid's centroid read one integration per face: whichever is
    /// asked second evaluates no integrand.
    #[test]
    fn face_moments_and_volume_centroid_integrate_each_face_once() {
        let part = grooved_solid();
        let (_, cost) = evaluations_of(|| {
            for f in 0..part.faces.len() {
                let _ = part.face_moments(f);
            }
        });
        assert!(cost > 0);
        let (centroid, again) = evaluations_of(|| part.volume_centroid());
        assert!(centroid.is_some());
        assert_eq!(again, 0, "volume_centroid after face_moments");

        let part = grooved_solid();
        let (centroid, _) = evaluations_of(|| part.volume_centroid());
        assert!(centroid.is_some());
        let (moments, again) = evaluations_of(|| {
            (0..part.faces.len())
                .map(|f| part.face_moments(f))
                .collect::<Vec<_>>()
        });
        assert!(moments.iter().all(Option::is_some));
        assert_eq!(again, 0, "face_moments after volume_centroid");
    }

    /// A part with twelve spline faces.
    fn spline_shaft() -> Part {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/truck_master_shaft_hole.step.gz");
        crate::step::read_step_file(&path).unwrap()
    }

    fn spline_faces(part: &Part) -> Vec<usize> {
        (0..part.faces.len())
            .filter(|&f| matches!(part.faces[f].surface, Surface::Freeform { .. }))
            .collect()
    }

    /// Spline faces measured on several threads hold, to the bit, what one thread measures.
    #[test]
    fn spline_faces_measure_the_same_on_several_threads() {
        let bits = |part: &Part, face: usize| {
            let raw = part.face_raw_moments(face);
            (
                raw.local.map(|v| v.map(f64::to_bits)),
                raw.centre.map(|v| v.map(f64::to_bits)),
                part.raw_face_terms(face).map(|v| v.map(f64::to_bits)),
            )
        };
        let serial = spline_shaft();
        let faces = spline_faces(&serial);
        assert!(faces.len() > 4);
        let expected: Vec<_> = faces.iter().map(|&f| bits(&serial, f)).collect();
        assert!(expected.iter().any(|(_, centre, _)| centre.is_some()));
        for _ in 0..4 {
            let part = spline_shaft();
            part.warm_spline_moments();
            let got: Vec<_> = faces.iter().map(|&f| bits(&part, f)).collect();
            assert_eq!(got, expected);
        }
    }

    /// The work meter counts on the calling thread, so metered work is not handed to others.
    #[test]
    fn metered_spline_faces_stay_on_the_metering_thread() {
        let part = spline_shaft();
        let (_, handed) = count_integration_work(|| part.warm_spline_moments());
        assert_eq!(handed, 0);
        let faces = spline_faces(&part);
        assert!(
            faces
                .iter()
                .all(|&f| part.cache[f].raw_moments.get().is_none())
        );
        let (_, own) = count_integration_work(|| {
            for &f in &faces {
                part.face_raw_moments(f);
            }
        });
        let part = spline_shaft();
        let (_, whole) = count_integration_work(|| part.volume_centroid());
        assert!(own > 0 && whole >= own, "{whole} of at least {own}");
    }

    /// A face whose face-moment components cannot be integrated refuses its face moments
    /// alone, and one whose centroid components cannot refuses the solid's centroid alone
    /// (forced by making one group's integrand non-finite).
    #[test]
    fn a_face_refuses_only_the_consumer_whose_group_is_unresolved() {
        for (poisoned, moments_refused) in [(true, true), (false, false)] {
            let part = grooved_solid();
            POISONED_GROUP.with(|g| g.set(Some(poisoned)));
            let moments = part.face_moments(0);
            let centroid = part.volume_centroid();
            POISONED_GROUP.with(|g| g.set(None));
            assert_eq!(moments.is_none(), moments_refused);
            assert_eq!(centroid.is_none(), !moments_refused);
            // The unpoisoned group equals what an unforced part gives.
            let clean = grooved_solid();
            if moments_refused {
                assert_eq!(centroid, clean.volume_centroid());
            } else {
                assert_eq!(moments, clean.face_moments(0));
            }
        }
    }

    /// A panic inside a budget pass leaves no meter behind: a later unbudgeted integration on
    /// the same thread gives the ordinary result.
    #[test]
    fn a_panic_while_metered_leaves_the_thread_unmetered() {
        let expected = grooved_solid().face_moments(0);
        assert!(expected.is_some());
        PANIC_WHILE_METERED.with(|p| p.set(true));
        // A limit of one: a stale meter would refuse the next integration after one evaluation.
        let caught = std::panic::catch_unwind(|| grooved_solid().with_integration_budget(1));
        PANIC_WHILE_METERED.with(|p| p.set(false));
        assert!(caught.is_err(), "the forced panic happened");
        assert_eq!(grooved_solid().face_moments(0), expected);
    }

    /// A face with a large B-spline net costs surface evaluations in proportion to its spans,
    /// not their square (#302: integrating along u crossed every u span at every boundary
    /// sample).
    #[test]
    fn a_dense_bspline_face_costs_evaluations_linear_in_its_spans() {
        let exact = 5f64.sqrt() / 2.0 + 2f64.asinh() / 4.0;
        let ((a128, n128), (a256, n256)) = (dense_ruled_area(128), dense_ruled_area(256));
        assert!((a128 - exact).abs() < 1e-12, "{a128} vs {exact}");
        assert!((a256 - exact).abs() < 1e-12, "{a256} vs {exact}");
        // Linear: about 1 000 evaluations a span. Measured at 128 spans: 131 040 here; 43 008
        // with the along-v form switched off (the stationary-node skip alone); 5 591 040 for the
        // stock integral, along u at every boundary sample (43 680 a span, and quadruple the
        // total at 256 spans; xu9299's fixture for the same case). The cap sits 2.3 times above
        // this form and 18 times below stock.
        assert!(n128 < 300_000, "{n128} evaluations");
        assert!(
            n256 * 10 < n128 * 25,
            "{n128} -> {n256} evaluations is not linear"
        );
    }

    /// STEP text of the ruled strip S(u, v) = (u(1 − 2v), v, 0.01u) on the unit square as a
    /// bilinear B-spline face with `spans` equal spans in u (#302, the counterexample xu9299
    /// found: its normal nearly reverses at v = ½, so its area density has a narrow dip).
    fn reversing_strip_face(spans: usize) -> String {
        let at = |i: usize, v: f64| {
            let u = i as f64 / spans as f64;
            [u * (1.0 - 2.0 * v), v, 0.01 * u]
        };
        let mut e = Entities::new();
        let (mut grid, mut low, mut high) = (Vec::new(), Vec::new(), Vec::new());
        for i in 0..=spans {
            let a = e.point(at(i, 0.0));
            let b = e.point(at(i, 1.0));
            grid.push(format!("(#{a},#{b})"));
            low.push(a);
            high.push(b);
        }
        let v = [
            e.vertex(at(0, 0.0)),
            e.vertex(at(spans, 0.0)),
            e.vertex(at(spans, 1.0)),
            e.vertex(at(0, 1.0)),
        ];
        let mut mult = vec!["2".to_string()];
        mult.extend(vec!["1".to_string(); spans - 1]);
        mult.push("2".into());
        let mult = mult.join(",");
        let knots: Vec<String> = (0..=spans)
            .map(|i| format!("{:?}", i as f64 / spans as f64))
            .collect();
        let surface = e.add(format!(
            "B_SPLINE_SURFACE_WITH_KNOTS('',1,1,({}),.UNSPECIFIED.,.F.,.F.,.F.,({mult}),(2,2),({}),(0.,1.),.UNSPECIFIED.)",
            grid.join(","),
            knots.join(",")
        ));
        let (c_low, c_high) = (e.polyline(&low), e.polyline(&high));
        let (p_right, p_left) = (
            [e.point(at(spans, 0.0)), e.point(at(spans, 1.0))],
            [e.point(at(0, 0.0)), e.point(at(0, 1.0))],
        );
        let (c_right, c_left) = (e.polyline(&p_right), e.polyline(&p_left));
        let sides = [
            e.edge(v[0], v[1], c_low, true),
            e.edge(v[1], v[2], c_right, true),
            e.edge(v[3], v[2], c_high, false),
            e.edge(v[0], v[3], c_left, false),
        ];
        let sides = sides.map(|s| format!("#{s}")).join(",");
        let lp = e.add(format!("EDGE_LOOP('',({sides}))"));
        let bound = e.add(format!("FACE_OUTER_BOUND('',#{lp},.T.)"));
        let face = e.add(format!("ADVANCED_FACE('',(#{bound}),#{surface},.T.)"));
        e.finish(face)
    }

    /// STEP text of S(u, v) = (u, v, `height`·v^`degree`) on the unit square as a B-spline face:
    /// degree 1 over 40 spans in u, one Bézier span of `degree` in v. Its area density
    /// √(1 + (height·degree·v^(degree−1))²) is not a polynomial in v, and the nearer its complex
    /// singularities lie to [0, 1] (the larger `height`), the more panels the cheaper form's
    /// inner rule needs in v.
    fn steep_in_v_face(degree: usize, height: f64) -> String {
        steep_face(degree, height, None, None)
    }

    /// [`steep_in_v_face`], or where `folded` ten times as wide and its second half in u laid back over
    /// the first, rising from it by `folded` a unit; with a hole over the parameters `u` and `v` of the first half,
    /// along the surface's own lines.
    fn steep_face(
        degree: usize,
        height: f64,
        folded: Option<f64>,
        hole: Option<([f64; 2], [f64; 2])>,
    ) -> String {
        let spans = 40;
        let knot = |i: usize| i as f64 / spans as f64;
        let at = |i: usize, j: usize| {
            let z = if j == degree { height } else { 0.0 };
            let (x, rise) = match folded {
                Some(slope) if knot(i) > 0.5 => {
                    (10.0 * (1.0 - knot(i)), 10.0 * slope * (knot(i) - 0.5))
                }
                Some(_) => (10.0 * knot(i), 0.0),
                None => (knot(i), 0.0),
            };
            [x, j as f64 / degree as f64, z + rise]
        };
        let mut e = Entities::new();
        let mut grid = Vec::new();
        for i in 0..=spans {
            let row: Vec<String> = (0..=degree)
                .map(|j| format!("#{}", e.point(at(i, j))))
                .collect();
            grid.push(format!("({})", row.join(",")));
        }
        let mut mult = vec!["2".to_string()];
        mult.extend(vec!["1".to_string(); spans - 1]);
        mult.push("2".into());
        let knots: Vec<String> = (0..=spans).map(|i| format!("{:?}", knot(i))).collect();
        let surface = e.add(format!(
            "B_SPLINE_SURFACE_WITH_KNOTS('',1,{degree},({}),.UNSPECIFIED.,.F.,.F.,.F.,({}),({degree1},{degree1}),({}),(0.,1.),.UNSPECIFIED.)",
            grid.join(","),
            mult.join(","),
            knots.join(","),
            degree1 = degree + 1
        ));
        // The sides along v are the surface's own curves there, with its control points.
        let side = |e: &mut Entities, i: usize| {
            let points: Vec<String> = (0..=degree)
                .map(|j| format!("#{}", e.point(at(i, j))))
                .collect();
            e.add(format!(
                "B_SPLINE_CURVE_WITH_KNOTS('',{degree},({}),.UNSPECIFIED.,.F.,.F.,({degree1},{degree1}),(0.,1.),.UNSPECIFIED.)",
                points.join(","),
                degree1 = degree + 1
            ))
        };
        let (c_left, c_right) = (side(&mut e, 0), side(&mut e, spans));
        let (low, high): (Vec<usize>, Vec<usize>) = (0..=spans)
            .map(|i| (e.point(at(i, 0)), e.point(at(i, degree))))
            .unzip();
        // On the surface's knots they are its own sides, by which a folded sheet is known whole.
        let (c_low, c_high) = match folded {
            Some(_) => [low, high].map(|side| e.polyline_on(&side, &knots)).into(),
            None => (e.polyline(&low), e.polyline(&high)),
        };
        let v = [
            e.vertex(at(0, 0)),
            e.vertex(at(spans, 0)),
            e.vertex(at(spans, degree)),
            e.vertex(at(0, degree)),
        ];
        let sides = [
            e.edge(v[0], v[1], c_low, true),
            e.edge(v[1], v[2], c_right, true),
            e.edge(v[3], v[2], c_high, false),
            e.edge(v[0], v[3], c_left, false),
        ];
        let sides = sides.map(|s| format!("#{s}")).join(",");
        let lp = e.add(format!("EDGE_LOOP('',({sides}))"));
        let mut bounds = format!("#{}", e.add(format!("FACE_OUTER_BOUND('',#{lp},.T.)")));
        if let Some(([u0, u1], [v0, v1])) = hole {
            let wide = if folded.is_some() { 10.0 } else { 1.0 };
            let on = |u: f64, v: f64| [wide * u, v, height * v.powi(degree as i32)];
            // Along v, z is a power of it: a Bézier curve through products of the ends.
            let mut up = |u: f64| {
                let points: Vec<String> = (0..=degree)
                    .map(|j| {
                        let share = j as f64 / degree as f64;
                        let z = height * v0.powi((degree - j) as i32) * v1.powi(j as i32);
                        format!("#{}", e.point([wide * u, v0 + share * (v1 - v0), z]))
                    })
                    .collect();
                e.add(format!(
                    "B_SPLINE_CURVE_WITH_KNOTS('',{degree},({}),.UNSPECIFIED.,.F.,.F.,({degree1},{degree1}),(0.,1.),.UNSPECIFIED.)",
                    points.join(","),
                    degree1 = degree + 1
                ))
            };
            let (left, right) = (up(u0), up(u1));
            let (low, high) = (
                e.line(on(u0, v0), [1., 0., 0.]),
                e.line(on(u0, v1), [1., 0., 0.]),
            );
            let w = [(u0, v0), (u1, v0), (u1, v1), (u0, v1)].map(|(u, v)| e.vertex(on(u, v)));
            let sides = [
                e.edge(w[0], w[3], left, true),
                e.edge(w[3], w[2], high, true),
                e.edge(w[1], w[2], right, false),
                e.edge(w[0], w[1], low, false),
            ];
            let sides = sides.map(|s| format!("#{s}")).join(",");
            let lp = e.add(format!("EDGE_LOOP('',({sides}))"));
            bounds += &format!(",#{}", e.add(format!("FACE_BOUND('',#{lp},.T.)")));
        }
        let face = e.add(format!("ADVANCED_FACE('',({bounds}),#{surface},.T.)"));
        e.finish(face)
    }

    /// The face's area by [`Part::integrate_face_legacy`] (the cheaper form's trials, then the
    /// stock form), with the integrand evaluations it costs.
    fn steep_area(part: &Part) -> (f64, usize) {
        let area = |_: V3, su: V3, sv: V3| [geom::norm(geom::cross(su, sv))];
        let rule = IntegralRule {
            components: Components::Prefix(1),
            observe_mass: None,
        };
        let (value, n) =
            evaluations_of(|| part.integrate_face_legacy(0, area, rule, &mut None, true));
        (value.unwrap()[0], n)
    }

    /// The face's area from the cheaper form cut `split` times finer, whether its check passed,
    /// and its cost; or by the stock form (`split` 0, which always passes).
    fn steep_trial(part: &Part, split: usize) -> (f64, bool, usize) {
        let area = |_: V3, su: V3, sv: V3| [geom::norm(geom::cross(su, sv))];
        let rule = IntegralRule {
            components: Components::Prefix(1),
            observe_mass: None,
        };
        let unresolved = std::cell::Cell::new(false);
        let (value, n) = evaluations_of(|| {
            let trial = (split > 0).then_some((&unresolved, split));
            part.integrate_boundary_in((0, None, None), area, rule, &mut None, trial)
        });
        (value.unwrap()[0], !unresolved.get(), n)
    }

    fn steep_exact(degree: usize, height: f64) -> f64 {
        let (d, h) = (degree as f64, height);
        let cuts = cuts(0.0, 1.0, 2048, &[]).unwrap();
        integrate(&cuts, |v| {
            Some([(1.0 + (h * d * v.powi(degree as i32 - 1)).powi(2)).sqrt()])
        })
        .unwrap()[0]
    }

    /// A face the cheaper form's one rule per v knot span cannot resolve (its area density is
    /// no polynomial in v) takes the form once more with each span in four, and keeps that
    /// result when it passes the same check: the exact area, by the finer trial alone.
    #[test]
    fn a_face_unresolved_per_knot_span_is_integrated_with_finer_panels_along_v() {
        let (degree, height) = (6, 20.0);
        let part = crate::step::read_step(steep_in_v_face(degree, height).as_bytes()).unwrap();
        assert!(part.cheaper_inner_form(0));
        let (_, coarse_ok, coarse_cost) = steep_trial(&part, 1);
        let (fine, fine_ok, fine_cost) = steep_trial(&part, REFINED_PANELS);
        assert!(!coarse_ok && fine_ok);
        let exact = steep_exact(degree, height);
        assert!((fine - exact).abs() < 1e-11 * exact, "{fine} vs {exact}");

        let (area, cost) = steep_area(&part);
        assert_eq!(area, fine, "the finer trial's result is the face's");
        assert_eq!(cost, coarse_cost + fine_cost, "both trials ran, no stock");
        assert!(!part.cache[0].trial_refused((1, false, false)));
        // Once the finer trial has passed, a repeat runs the same two trials (nothing refused).
        assert_eq!(steep_area(&part).1, cost);
    }

    /// After the joint integration is refused, the per-group fallbacks (other integrands of the
    /// same width) neither read nor record a refusal, so each still runs its own trials.
    #[test]
    fn group_fallbacks_after_a_joint_refusal_do_not_share_its_refusal() {
        let part = crate::step::read_step(steep_in_v_face(4, 160.0).as_bytes()).unwrap();
        POISONED_GROUP.with(|g| g.set(Some(true)));
        let _ = part.face_moments(0);
        POISONED_GROUP.with(|g| g.set(None));
        assert!(
            part.cache[0].trial_refused((27, true, false)),
            "the joint refusal"
        );
        // The fallbacks integrate at width 26 (the groups' own, unobserved).
        assert!(
            !part.cache[0].trial_refused((26, false, false)),
            "no group refusal"
        );
    }

    /// A refusal is not remembered for `face_projected_moments`, whose integrand depends on the
    /// direction: another direction still runs its own trials, bit for bit as with no refusal on record.
    #[test]
    fn a_refused_projected_direction_does_not_skip_the_trial_for_another() {
        let part = || crate::step::read_step(steep_in_v_face(4, 160.0).as_bytes()).unwrap();
        let (first, second) = ([0.0, 0.0, 1.0], [0.0, 0.6, 0.8]);
        let warm = part();
        assert!(warm.face_projected_moments(0, first).is_some());
        assert!(!warm.cache[0].trial_refused((9, true, false)));
        let (warm_result, warm_cost) = evaluations_of(|| warm.face_projected_moments(0, second));
        // The same call on a part that only integrated the face's moments, so that mass is
        // cached as in `warm` and no projected refusal exists: its trials run.
        let cold = part();
        assert!(cold.face_moments(0).is_some());
        let (cold_result, cold_cost) = evaluations_of(|| cold.face_projected_moments(0, second));
        assert!(cold_result.is_some());
        assert_eq!(
            warm_result.map(|(a, c)| (a.to_bits(), c.map(f64::to_bits))),
            cold_result.map(|(a, c)| (a.to_bits(), c.map(f64::to_bits)))
        );
        assert_eq!(warm_cost, cold_cost);
    }

    /// A face both trials refuse takes the stock form, and the refusal is remembered: a second
    /// integration of it runs no trial.
    #[test]
    fn a_face_refused_at_both_panel_counts_goes_straight_to_stock_afterwards() {
        let (degree, height) = (4, 160.0);
        let part = crate::step::read_step(steep_in_v_face(degree, height).as_bytes()).unwrap();
        assert!(part.cheaper_inner_form(0));
        let (_, coarse_ok, coarse_cost) = steep_trial(&part, 1);
        let (_, fine_ok, fine_cost) = steep_trial(&part, REFINED_PANELS);
        let (stock, _, stock_cost) = steep_trial(&part, 0);
        assert!(!coarse_ok && !fine_ok);
        assert!(!part.cache[0].trial_refused((1, false, false)));

        let (area, first) = steep_area(&part);
        assert_eq!(area, stock);
        assert_eq!(first, coarse_cost + fine_cost + stock_cost);
        assert!(part.cache[0].trial_refused((1, false, false)));
        let (area, second) = steep_area(&part);
        assert_eq!(area, stock);
        assert_eq!(second, stock_cost, "no trial on the second integration");
        // Another consumer's integrand (another width) has not been refused yet.
        assert!(!part.cache[0].trial_refused((5, false, false)));
        let exact = steep_exact(degree, height);
        assert!((stock - exact).abs() < 1e-9 * exact, "{stock} vs {exact}");
    }

    thread_local! {
        /// Whether a foot stalls in the next integral, before its trials in the cheaper form.
        pub(super) static STALLS_BEFORE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        /// The trial from here on, counted from 1, in which a foot stalls; none for 0 and less.
        pub(super) static STALLS_IN_TRIAL: std::cell::Cell<i64> = const { std::cell::Cell::new(0) };
        /// Whether the stock form is found unresolved, as the faces of #616 1.85e5 mm out are.
        pub(super) static STOCK_UNRESOLVED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        /// Whether the measurement about a vertex of the face is refused, as for a face whose round-off
        /// there is too large beside its area (#616).
        pub(super) static RETRY_REFUSED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        /// Whether an accepted trial without a mass observed has its area turned negative.
        pub(super) static NEGATED_TRIAL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        /// Whether the full pass records a witness that refuses the walk.
        pub(super) static WITNESS_STRAYS_IN_FULL: std::cell::Cell<bool> =
            const { std::cell::Cell::new(false) };
        /// Whether a foot stalls in the full pass, before the mass is settled.
        pub(super) static STALLS_IN_FULL: std::cell::Cell<bool> =
            const { std::cell::Cell::new(false) };
        /// How many masses seen among the moments were taken, not measured again.
        pub(super) static TAKEN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// All the face publishes with its mass: the terms bit for bit, how they were measured, whether
    /// they are refused, and the loops' sides and walks.
    fn published(part: &Part) -> String {
        let mass = part.cache[0].mass.get();
        let bits = mass
            .and_then(|mass| mass.terms)
            .map(|terms| terms.map(f64::to_bits));
        format!("{bits:?} {mass:?} {:?}", part.cache[0].sides.get())
    }

    /// The masses of two copies of a face, of one asked for its moments first (by `ask`) and of the
    /// other for its mass alone, are the same, bit for bit, and so is all published with them. The
    /// mass seen among the moments was `taken`, or measured alone.
    fn same_mass_asked_either_way(
        part: impl Fn() -> Part,
        taken: bool,
        ask: impl Fn(&Part),
    ) -> Option<[f64; 5]> {
        let (moments, mass) = (part(), part());
        assert!(moments.cheaper_inner_form(0));
        let before = TAKEN.get();
        ask(&moments);
        assert_eq!(TAKEN.get() - before, usize::from(taken), "taken");
        let alone = mass.raw_face_terms(0);
        let first = moments.raw_face_terms(0);
        assert_eq!(
            first.map(|terms| terms.map(f64::to_bits)),
            alone.map(|terms| terms.map(f64::to_bits))
        );
        assert_eq!(published(&moments), published(&mass));
        alone
    }

    /// [`same_mass_asked_either_way`], asking for the face's moments, whose trials were rejected.
    fn same_mass_in_either_order(part: impl Fn() -> Part, taken: bool) -> [f64; 5] {
        let ask = |part: &Part| {
            let _ = part.face_moments(0);
        };
        same_mass_asked_either_way(part, taken, ask).unwrap()
    }

    /// Where the stock form is refused (#616; this face 1 m out is not, hence the hook), the face is
    /// measured again about one of its own vertices, the mass before the moments: what is seen there
    /// is not the full form's, and the mass is measured alone.
    #[test]
    fn a_mass_measured_again_far_from_the_origin_is_not_taken_from_the_moments() {
        let text = steep_in_v_face(4, 160.0);
        let away = [[1., 0., 0., 1000.], [0., 1., 0., -700.], [0., 0., 1., 300.]];
        let part = || {
            let part = crate::step::read_step(text.as_bytes()).unwrap();
            part.transformed(&away).unwrap().fresh_copy()
        };
        STOCK_UNRESOLVED.set(true);
        let [area, ..] = same_mass_in_either_order(part, false);
        let moved = part();
        let _ = moved.face_moments(0);
        STOCK_UNRESOLVED.set(false);
        assert!(moved.cache[0].trial_refused((27, true, false)));
        assert!(moved.cache[0].recentred.get().is_some());
        let exact = steep_exact(4, 160.0);
        assert!((area - exact).abs() < 1e-9 * exact, "{area} vs {exact}");
    }

    /// A foot that stalls before the trials refuses what the moments' pass sees of the mass. Measured
    /// alone the mass need not meet it again: what was projected there is kept. (No part is known to
    /// stall there. A seam's distance from a sheet's edges is the only thing projected so early.)
    #[test]
    fn a_foot_that_stalls_before_the_trials_does_not_tell_on_the_mass() {
        let part = || crate::step::read_step(steep_in_v_face(4, 160.0).as_bytes()).unwrap();
        same_mass_in_either_order(
            || {
                STALLS_BEFORE.set(true);
                part()
            },
            false,
        );
    }

    /// A foot that stalls in a rejected trial tells on what the trial is for, and on nothing else: not
    /// on the mass in the moments' trials, the first two here, and on it in its own, the next two, as
    /// in the same trial of the mass asked for first. There the projected mass is refused, and the
    /// whole patch stands in for it.
    #[test]
    fn a_foot_that_stalls_in_a_trial_tells_on_what_is_asked_for() {
        let part = || crate::step::read_step(steep_in_v_face(4, 160.0).as_bytes()).unwrap();
        let stalled = |trial: i64, ask: &dyn Fn(&Part)| {
            let part = part();
            STALLS_IN_TRIAL.set(trial);
            ask(&part);
            STALLS_IN_TRIAL.set(0);
            part
        };
        let moments = |part: &Part| {
            let _ = part.face_moments(0);
        };
        let mass = |part: &Part| {
            let _ = part.face_mass(0);
        };
        let sound = part();
        let _ = sound.face_mass(0);
        assert_eq!(
            sound.cache[0].mass.get().unwrap().method,
            BoundaryMethod::Projected
        );
        for trial in [1, 2, 5] {
            assert_eq!(
                published(&stalled(trial, &moments)),
                published(&sound),
                "{trial}"
            );
        }
        for trial in [3, 4] {
            let first = stalled(trial, &moments);
            assert_eq!(
                published(&first),
                published(&stalled(trial - 2, &mass)),
                "{trial}"
            );
            let method = first.cache[0].mass.get().unwrap().method;
            assert_eq!(
                method,
                BoundaryMethod::Rectangle(Rectangle::FullPatch),
                "{trial}"
            );
        }
    }

    /// Asked for its moments first, a face with its trials rejected costs those trials, the one full
    /// pass and the mass's own trials, not another full pass for the mass. The mass is the one asked for
    /// first, bit for bit, and so is all that comes with it: the loops' directions and the walks.
    #[test]
    fn a_mass_seen_among_the_moments_is_not_measured_again() {
        let part = || crate::step::read_step(steep_in_v_face(4, 160.0).as_bytes()).unwrap();
        let bits = |part: &Part| part.raw_face_terms(0).unwrap().map(f64::to_bits);
        let (moments, mass) = (part(), part());
        let before = TAKEN.get();
        let (_, shared) = evaluations_of(|| moments.face_moments(0).unwrap());
        assert_eq!(TAKEN.get(), before + 1);
        let (_, alone) = evaluations_of(|| mass.face_mass(0).unwrap());
        assert!(moments.cache[0].trial_refused((27, true, false)));
        assert!(moments.cache[0].trial_refused((5, false, false)));
        assert_eq!(bits(&moments), bits(&mass));
        let sides = |part: &Part| format!("{:?}", part.cache[0].sides.get());
        assert_eq!(sides(&moments), sides(&mass));
        let trials: usize = [1, REFINED_PANELS]
            .map(|split| steep_trial(&part(), split).2)
            .iter()
            .sum();
        let full = steep_trial(&part(), 0).2;
        assert_eq!(alone, trials + full);
        // (The moments' own refinement can ask for more of the pass, never for a second one.)
        assert!(shared < 2 * trials + 2 * full, "{shared}: {trials}, {full}");
        // A budget is charged what is done: with just that much the face keeps its answer.
        let cost = part().with_integration_budget(u64::MAX);
        let cost = cost.integration_budget.as_ref().unwrap().work[0];
        assert!(
            cost < (2 * trials + 2 * full) as u64,
            "{cost}: {trials}, {full}"
        );
        let enough = part().with_integration_budget(cost);
        assert_eq!(bits(&enough), bits(&mass));
        // Wherever it runs out, also with the mass seen and in the mass's own trials, there is none.
        for share in 1..=20 {
            let short = part().with_integration_budget((cost - 1) * share / 20);
            assert!(short.integration_refused(0));
            let mass = short.cache[0].mass.get();
            assert!(mass.is_none_or(|mass| mass.terms.is_none()), "{share}");
        }
        // After the mass the moments are the same.
        let raw = |part: &Part| part.face_raw_moments(0).local.unwrap().map(f64::to_bits);
        assert_eq!(raw(&moments), raw(&mass));
    }

    /// Beside a hole, the outer loop of a sheet laid back over itself is measured by cells, which are
    /// split for the moments too: the mass seen among them is not the mass alone, and is not taken.
    /// Nor is one seen in a finer trial that was accepted, on the less steep sheet.
    #[test]
    fn a_mass_split_for_the_moments_is_measured_alone() {
        for (height, rejected) in [(160.0, true), (20.0, false)] {
            let slope = 0.6;
            let text = steep_face(4, height, Some(slope), Some(([0.11, 0.34], [0.35, 0.8])));
            let part = || crate::step::read_step(text.as_bytes()).unwrap();
            let alone = same_mass_in_either_order(part, false);
            let moments = part();
            let _ = moments.face_moments(0);
            let refused = moments.cache[0].trial_refused((27, true, false));
            assert_eq!(refused, rejected);
            let band = |from: f64, to: f64, slope: f64| {
                let steep = |v: f64| 4. * height * v.powi(3);
                let density = |v: f64| Some([(1. + slope * slope + steep(v).powi(2)).sqrt()]);
                integrate(&cuts(from, to, 2048, &[]).unwrap(), density).unwrap()[0]
            };
            let exact = 5. * (band(0., 1., 0.) + band(0., 1., slope)) - 2.3 * band(0.35, 0.8, 0.);
            assert!(
                (alone[0] - exact).abs() < 1e-8 * exact,
                "{} vs {exact}",
                alone[0]
            );
        }
    }

    /// Where the moments' finer trial is accepted after their first was rejected, there was no full
    /// pass: if the mass's own trials are rejected, the mass seen in that finer trial is not taken,
    /// and the mass is measured alone.
    #[test]
    fn a_mass_seen_in_a_finer_trial_is_not_taken_when_its_own_trials_fail() {
        let part = || crate::step::read_step(steep_in_v_face(4, 160.0).as_bytes()).unwrap();
        let ask = |part: &Part| {
            let _ = part.moment_integral::<6, 6>(0, [0, 1, 2, 3, 4], true, |p, su, sv| {
                let n = geom::cross(su, sv);
                let w = geom::norm(n);
                [w, geom::dot(p, n), n[0], n[1], n[2], 1e7]
            });
            assert!(!part.cache[0].trial_refused((6, true, false)));
            assert!(part.cache[0].trial_refused((5, false, false)));
        };
        same_mass_asked_either_way(part, false, ask).unwrap();
    }

    /// When a mass seen among the moments is taken, the shared pass's witness is put back with it:
    /// a walk whose witness refuses the full pass is refused just as when the mass is measured alone.
    #[test]
    fn a_witness_from_the_shared_pass_is_kept_with_the_mass() {
        let part = || crate::step::read_step(steep_in_v_face(4, 160.0).as_bytes()).unwrap();
        WITNESS_STRAYS_IN_FULL.set(true);
        let alone = same_mass_in_either_order(part, true);
        let check = part();
        let _ = check.face_moments(0);
        WITNESS_STRAYS_IN_FULL.set(false);
        assert_eq!(
            check.cache[0].mass.get().unwrap().method,
            BoundaryMethod::Rectangle(Rectangle::FullPatch)
        );
        assert!(alone[0] > 0.0);
    }

    /// Where the moments' pass ends before the mass is known (a moment's density is not finite, so
    /// their trials are rejected too), nothing was seen, and the mass is measured alone.
    #[test]
    fn a_mass_not_reached_among_the_moments_is_measured_alone() {
        let part = || crate::step::read_step(steep_in_v_face(4, 160.0).as_bytes()).unwrap();
        let ask = |part: &Part| {
            POISONED_GROUP.with(|g| g.set(Some(true)));
            let _ = part.face_moments(0);
            POISONED_GROUP.with(|g| g.set(None));
            assert!(part.cache[0].trial_refused((27, true, false)));
        };
        same_mass_asked_either_way(part, false, ask).unwrap();
    }

    /// An area seen to be none among the moments (here by their own density, made negative) is no
    /// end of the measurement there: the face may still be measured about a vertex, which alone it
    /// would not be. So the mass is measured alone, also where that measurement is refused.
    #[test]
    fn a_mass_seen_to_be_none_is_measured_alone() {
        let part = || crate::step::read_step(steep_in_v_face(4, 160.0).as_bytes()).unwrap();
        for refused in [false, true] {
            let ask = |part: &Part| {
                RETRY_REFUSED.set(refused);
                let _ = part.moment_integral::<6, 6>(0, [0, 1, 2, 3, 4], true, |p, su, sv| {
                    let n = geom::cross(su, sv);
                    let w = geom::norm(n);
                    [-w, geom::dot(p, n), n[0], n[1], n[2], w]
                });
                RETRY_REFUSED.set(false);
                assert!(part.cache[0].trial_refused((6, true, false)));
            };
            let alone = same_mass_asked_either_way(part, false, ask);
            assert!(alone.is_some(), "{refused}");
        }
    }

    /// A mass whose own trial is accepted after the moments' were rejected is that trial's, as asked
    /// first, and not the one seen; so is a trial's area that is none, after which the whole patch
    /// stands in. (A moment's density that steps across v rejects the moments' trials only.)
    #[test]
    fn a_mass_accepted_in_its_own_trial_is_not_the_one_seen() {
        let part = || crate::step::read_step(steep_in_v_face(6, 20.0).as_bytes()).unwrap();
        let ask = |part: &Part| {
            let _ = part.moment_integral::<6, 6>(0, [0, 1, 2, 3, 4], true, |p, su, sv| {
                let n = geom::cross(su, sv);
                let w = geom::norm(n);
                [
                    w,
                    geom::dot(p, n),
                    n[0],
                    n[1],
                    n[2],
                    if p[1] > 0.37 { w } else { 0. },
                ]
            });
            assert!(part.cache[0].trial_refused((6, true, false)));
            assert!(!part.cache[0].trial_refused((5, false, false)));
        };
        for negated in [false, true] {
            NEGATED_TRIAL.set(negated);
            let alone = same_mass_asked_either_way(part, false, ask);
            let first = part();
            let _ = first.face_mass(0);
            NEGATED_TRIAL.set(false);
            let method = first.cache[0].mass.get().unwrap().method;
            let whole = BoundaryMethod::Rectangle(Rectangle::FullPatch);
            assert_eq!(method == whole, negated);
            assert!(alone.is_some());
        }
    }

    /// A moved copy measures its face afresh: whatever the face was asked before moving, the copy's
    /// mass, moments and refusals are the same, bit for bit, whichever it is asked first, and the
    /// same as those of a copy moved before anything was asked. Under a budget, which measures the
    /// moments first, the copy keeps the budget's verdict.
    #[test]
    fn a_moved_copy_answers_the_same_whatever_was_asked_before_moving() {
        let part = crate::step::read_step(steep_in_v_face(4, 160.0).as_bytes()).unwrap();
        let at = [
            [0.6, -0.8, 0., 250.],
            [0.8, 0.6, 0., -40.],
            [0., 0., 1., 75.],
        ];
        let cost = part.with_integration_budget(u64::MAX);
        let cost = cost.integration_budget.as_ref().unwrap().work[0];
        let answers = |copy: &Part| {
            let bits = |terms: Option<[f64; 5]>| terms.map(|terms| terms.map(f64::to_bits));
            format!(
                "{:?} {:?} {:?} {:?} {} {} {}",
                bits(copy.raw_face_terms(0)),
                copy.face_mass(0).map(|mass| mass.map(f64::to_bits)),
                copy.face_moments(0),
                copy.face_raw_moments(0),
                published(copy),
                copy.integration_refused(0),
                copy.raw_face_terms(0).is_some() && copy.mass_refused(0),
            )
        };
        let mass = |part: &Part| {
            let _ = part.face_mass(0);
        };
        let moments = |part: &Part| {
            let _ = part.face_moments(0);
        };
        let both = |part: &Part| {
            mass(part);
            moments(part);
        };
        let reversed = |part: &Part| {
            moments(part);
            mass(part);
        };
        let befores: [&dyn Fn(&Part); 5] = [&|_| {}, &mass, &moments, &both, &reversed];
        for budget in [None, Some(cost - 1), Some(cost)] {
            let original = || match budget {
                Some(limit) => part.with_integration_budget(limit),
                None => part.fresh_copy(),
            };
            let mut all = Vec::new();
            for ask in [&mass as &dyn Fn(&Part), &moments] {
                let mut seen = Vec::new();
                for before in befores {
                    let original = original();
                    before(&original);
                    let copy = original.transformed(&at).unwrap();
                    ask(&copy);
                    let keys = [(27, true, false), (5, false, false), (27, false, false)];
                    seen.push((
                        answers(&copy),
                        keys.map(|key| copy.cache[0].trial_refused(key)),
                    ));
                    assert_eq!(copy.integration_refused(0), budget == Some(cost - 1));
                }
                assert!(seen.iter().all(|s| *s == seen[0]), "{budget:?}");
                if budget.is_none() {
                    assert!(seen[0].1[1], "the mass's trials were rejected");
                }
                all.push(seen[0].0.clone());
            }
            assert_eq!(all[0], all[1], "{budget:?}");
            if budget.is_none() {
                let fresh = part.fresh_copy().transformed(&at).unwrap();
                mass(&fresh);
                assert_eq!(answers(&fresh), all[0]);
            }
        }
    }

    /// When both trials are rejected and the full pass finds no mass (here the split estimate stays
    /// unresolved and the re-centred retry is refused, with no exception setting the pass apart),
    /// the seen `None` is taken over and published as when the mass is measured alone.
    #[test]
    fn a_legitimate_none_seen_in_the_full_pass_is_taken() {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                STOCK_UNRESOLVED.set(false);
                RETRY_REFUSED.set(false);
            }
        }
        let _reset = Reset;
        let with_hole = steep_face(4, 160.0, None, Some(([0.11, 0.34], [0.35, 0.8])));
        let whole = steep_in_v_face(4, 160.0);
        STOCK_UNRESOLVED.set(true);
        RETRY_REFUSED.set(true);
        for (text, has_fallback) in [(&with_hole, false), (&whole, true)] {
            let part = || crate::step::read_step(text.as_bytes()).unwrap();
            let ask = |part: &Part| {
                let _ = part.face_moments(0);
                assert!(part.cache[0].trial_refused((27, true, false)));
                assert!(part.cache[0].trial_refused((5, false, false)));
            };
            let alone = same_mass_asked_either_way(part, true, ask);
            assert_eq!(alone.is_some(), has_fallback);
        }
    }

    /// A foot that stalls in the full pass before the mass is settled (after both trials were
    /// rejected) is carried over when the seen mass is taken, so what is published matches asking
    /// for the mass first.
    #[test]
    fn a_foot_that_stalls_in_the_full_pass_is_kept_with_the_mass() {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                STALLS_IN_FULL.set(false);
            }
        }
        let _reset = Reset;
        let with_hole = steep_face(4, 160.0, None, Some(([0.11, 0.34], [0.35, 0.8])));
        let whole = steep_in_v_face(4, 160.0);
        STALLS_IN_FULL.set(true);
        for (text, has_fallback) in [(&whole, true), (&with_hole, false)] {
            let part = || crate::step::read_step(text.as_bytes()).unwrap();
            let ask = |part: &Part| {
                let _ = part.face_moments(0);
                assert!(part.cache[0].trial_refused((27, true, false)));
                assert!(part.cache[0].trial_refused((5, false, false)));
            };
            let alone = same_mass_asked_either_way(part, true, ask);
            assert_eq!(alone.is_some(), has_fallback);
            if has_fallback {
                let check = part();
                let _ = check.face_moments(0);
                assert_eq!(
                    check.cache[0].mass.get().unwrap().method,
                    BoundaryMethod::Rectangle(Rectangle::FullPatch)
                );
            }
        }
    }

    /// When a budget lasts until the mass is taken over in the joint moment pass, then runs out in
    /// a separate moments retry (forced here by a foot stalling in the moments' first trial), the
    /// budget names the face and every public measurement of the face and its solid is `None`.
    #[test]
    fn a_budget_that_runs_out_in_a_moments_retry_refuses_the_face() {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                STALLS_IN_TRIAL.set(0);
            }
        }
        let _reset = Reset;
        let part = crate::step::read_step(steep_in_v_face(4, 160.0).as_bytes()).unwrap();
        let fresh = part.fresh_copy();
        let before = TAKEN.get();
        STALLS_IN_TRIAL.set(1);
        let (joint, limit) = count_integration_work(|| fresh.raw_group_integral(0, true, true));
        STALLS_IN_TRIAL.set(0);
        assert!(joint.is_none());
        assert_eq!(TAKEN.get(), before + 1);

        let before = TAKEN.get();
        STALLS_IN_TRIAL.set(1);
        let short = part.with_integration_budget(limit);
        STALLS_IN_TRIAL.set(0);
        assert_eq!(TAKEN.get(), before + 1);

        let budget = short.integration_budget().unwrap();
        assert_eq!(budget.limit, limit);
        assert_eq!(budget.refused, vec![0]);
        assert!(short.integration_refused(0));
        assert!(short.face_mass(0).is_none());
        assert!(short.raw_face_terms(0).is_none());
        assert!(short.face_moments(0).is_none());
        assert!(short.solid_mass(0).is_none());
    }

    #[test]
    fn projected_cubic_area_survives_a_cancelled_gauss_tail() {
        let density = |u: f64| {
            let slope = 5.605642708936553 - 20. * (2. * u - 1.).powi(2);
            Some(([slope.hypot(1.)], [-slope, 0., 1.], 1.))
        };
        let ([area], error) = integrate_resolved(&[0., 1.], density, 0, 1., Some(3)).unwrap();
        assert!(error <= 1e-11 * area, "{error}");
        assert!((area - 5.193035280858131).abs() < 1e-11, "{area}");
    }

    /// A parabolic cylinder z = 1.5x², x in [−1, 1] and y in [0, 1], one Bézier span each way:
    /// a half of brep-conformance's sewn lens (#601). Its area density √(1 + 9x²) has
    /// singularities at x = ±i/3, near enough to the span that one 16-point rule along it left
    /// 2.8e-7 of the area; the stock form's inner panel is halved until the density's Legendre
    /// tail is resolved. The area is √10 + asinh(3)/3.
    #[test]
    fn a_parabolic_cylinder_face_has_its_exact_area() {
        let mut e = Entities::new();
        let at = |i: usize, j: usize| [i as f64 - 1.0, j as f64, [1.5, -1.5, 1.5][i]];
        let rows: Vec<String> = (0..3)
            .map(|i| format!("(#{},#{})", e.point(at(i, 0)), e.point(at(i, 1))))
            .collect();
        let surface = e.add(format!(
            "B_SPLINE_SURFACE_WITH_KNOTS('',2,1,({}),.UNSPECIFIED.,.F.,.F.,.F.,(3,3),(2,2),(0.,1.),(0.,1.),.UNSPECIFIED.)",
            rows.join(",")
        ));
        let parabola = |e: &mut Entities, j: usize| {
            let points: Vec<String> = (0..3).map(|i| format!("#{}", e.point(at(i, j)))).collect();
            e.add(format!(
                "B_SPLINE_CURVE_WITH_KNOTS('',2,({}),.UNSPECIFIED.,.F.,.F.,(3,3),(0.,1.),.UNSPECIFIED.)",
                points.join(",")
            ))
        };
        let (c_low, c_high) = (parabola(&mut e, 0), parabola(&mut e, 1));
        let left = [e.point(at(0, 0)), e.point(at(0, 1))];
        let right = [e.point(at(2, 0)), e.point(at(2, 1))];
        let (c_left, c_right) = (e.polyline(&left), e.polyline(&right));
        let v = [
            e.vertex(at(0, 0)),
            e.vertex(at(2, 0)),
            e.vertex(at(2, 1)),
            e.vertex(at(0, 1)),
        ];
        let sides = [
            e.edge(v[0], v[1], c_low, true),
            e.edge(v[1], v[2], c_right, true),
            e.edge(v[3], v[2], c_high, false),
            e.edge(v[0], v[3], c_left, false),
        ];
        let sides = sides.map(|s| format!("#{s}")).join(",");
        let lp = e.add(format!("EDGE_LOOP('',({sides}))"));
        let bound = e.add(format!("FACE_OUTER_BOUND('',#{lp},.T.)"));
        let face = e.add(format!("ADVANCED_FACE('',(#{bound}),#{surface},.T.)"));
        let part = crate::step::read_step(e.finish(face).as_bytes()).unwrap();
        assert!(!part.cheaper_inner_form(0));
        let exact = 10f64.sqrt() + 3f64.asinh() / 3.0;
        let area = part.face_mass(0).unwrap()[0];
        assert!((area - exact).abs() < 1e-13 * exact, "{area} vs {exact}");
    }

    /// The strip's area is right where the cheaper form's inner rule would be 0.263% high on
    /// its shape check alone (#302): ∫₀¹ ½(√(1+k) + k·asinh(1/√k)) du with k = 1e-4 + 4e-4u²,
    /// the v integral done in closed form and the u integral by Simpson at 2 000, 4 000 and
    /// 8 000 intervals (all agreeing to 1e-16).
    #[test]
    fn a_strip_whose_normal_nearly_reverses_has_its_exact_area() {
        let exact = 0.500_619_693_849_426_7;
        let part = crate::step::read_step(reversing_strip_face(40).as_bytes()).unwrap();
        INTEGRAND_EVALUATIONS.with(|n| n.set(0));
        let area = part.face_moments(0).unwrap().area;
        assert!((area - exact).abs() < 1e-9 * exact, "{area} vs {exact}");
    }

    /// STEP text of the plane S(u, v) = (u, v, 0) as a degree-(1, 1) B-spline surface of 40 × 8
    /// uniform spans on [0, 1]², trimmed to the triangle (0, 0), (1, 0), (1, 1).
    fn trimmed_triangle_on_a_net() -> String {
        let (nu, nv) = (40usize, 8usize);
        let at = |i: usize, j: usize| [i as f64 / nu as f64, j as f64 / nv as f64, 0.0];
        let mut e = Entities::new();
        let mut grid = Vec::new();
        for i in 0..=nu {
            let row: Vec<String> = (0..=nv)
                .map(|j| format!("#{}", e.point(at(i, j))))
                .collect();
            grid.push(format!("({})", row.join(",")));
        }
        let v = [
            e.vertex([0.0, 0.0, 0.0]),
            e.vertex([1.0, 0.0, 0.0]),
            e.vertex([1.0, 1.0, 0.0]),
        ];
        let mults = |n: usize| {
            let mut m = vec!["2".to_string()];
            m.extend(vec!["1".to_string(); n - 1]);
            m.push("2".into());
            m.join(",")
        };
        let knots = |n: usize| {
            let k: Vec<String> = (0..=n)
                .map(|i| format!("{:?}", i as f64 / n as f64))
                .collect();
            k.join(",")
        };
        let surface = e.add(format!(
            "B_SPLINE_SURFACE_WITH_KNOTS('',1,1,({}),.UNSPECIFIED.,.F.,.F.,.F.,({}),({}),({}),({}),.UNSPECIFIED.)",
            grid.join(","),
            mults(nu),
            mults(nv),
            knots(nu),
            knots(nv)
        ));
        let r = std::f64::consts::FRAC_1_SQRT_2;
        let bottom = e.line([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let right = e.line([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let diagonal = e.line([1.0, 1.0, 0.0], [-r, -r, 0.0]);
        let sides = [
            e.edge(v[0], v[1], bottom, true),
            e.edge(v[1], v[2], right, true),
            e.edge(v[2], v[0], diagonal, true),
        ];
        let sides = sides.map(|s| format!("#{s}")).join(",");
        let lp = e.add(format!("EDGE_LOOP('',({sides}))"));
        let bound = e.add(format!("FACE_OUTER_BOUND('',#{lp},.T.)"));
        let face = e.add(format!("ADVANCED_FACE('',(#{bound}),#{surface},.T.)"));
        e.finish(face)
    }

    /// A huge knot outside the active domain does not change the face (#308, found by xu9299):
    /// the stationary-node skip judges motions by the active parameter ranges, so the diagonal
    /// edge's nodes are integrated and the triangle keeps its area ½ and centroid (⅔, ⅓, 0).
    #[test]
    fn phantom_outer_knots_do_not_hide_the_diagonal_edge() {
        let mut part = crate::step::read_step(trimmed_triangle_on_a_net().as_bytes()).unwrap();
        let Surface::Freeform { surface, .. } = &mut part.faces[0].surface else {
            panic!("not a B-spline face");
        };
        let last = surface.knots_v.len() - 1;
        surface.knots_v[0] = -1e13;
        surface.knots_v[last] = 1e13;
        let m = part.face_moments(0).unwrap();
        assert!((m.area - 0.5).abs() < 1e-9, "area {}", m.area);
        let c = m.centroid;
        for (got, want) in c.iter().zip([2.0 / 3.0, 1.0 / 3.0, 0.0]) {
            assert!((got - want).abs() < 1e-9, "centroid {c:?}");
        }
    }

    /// The cheaper form's inner rule is used only where it agrees with itself on halves: a
    /// density with a narrow dip (a strip whose normal nearly reverses) sends the face back to
    /// the stock form (#302).
    #[test]
    fn the_checked_inner_rule_rejects_a_narrow_dip() {
        let smooth = |s: f64| Some([(1.0 + s * s).sqrt(), s]);
        let (sum, resolved) = integrate_checked(&[0.0, 1.0], smooth).unwrap();
        assert!(resolved);
        assert_eq!(Some(sum), integrate(&[0.0, 1.0], smooth));
        let dip = |s: f64| Some([(1e-6 + (s - 0.3) * (s - 0.3)).sqrt()]);
        assert!(!integrate_checked(&[0.0, 1.0], dip).unwrap().1);
    }

    /// The polynomial piece a parameter lies in, by search, is the pair `breaks` gave.
    #[test]
    fn the_piece_of_a_parameter_matches_the_distinct_knots_around_it() {
        for degree in [1, 2, 3, 7] {
            for inner in [
                vec![0.25],
                vec![0.25, 0.5, 0.5, 0.75],
                (1..40).map(|i| i as f64 / 40.0).collect(),
            ] {
                let mut knots = vec![0.0; degree + 1];
                knots.extend(&inner);
                knots.extend(vec![1.0; degree + 1]);
                let b = breaks(&knots, degree);
                let window = &knots[degree..knots.len() - degree];
                let mut xs = vec![-1.0, 0.0, 1.0, 2.0, f64::NAN];
                xs.extend(b.iter().flat_map(|&k| [k, k - 1e-9, k + 1e-9]));
                xs.extend((0..=100).map(|i| i as f64 / 100.0));
                for x in xs {
                    let i = b.partition_point(|&k| k <= x).clamp(1, b.len() - 1);
                    assert_eq!(piece_of(window, x), (b[i - 1], b[i]), "{degree} {x}");
                }
            }
        }
    }

    /// STEP text of a strip of cylinder (radius 5) between two helices an axial 1 apart, `turns`
    /// turns long: the face of a thread flank on a core, as a writer emits it (#302). Its area
    /// is 5 · 1 · (2π · turns).
    fn helical_strip(turns: usize) -> String {
        let (r, pitch, width) = (5.0f64, 0.2f64, 1.0f64);
        let segments = 128 * turns;
        let end = std::f64::consts::TAU * turns as f64;
        let mut e = Entities::new();
        let at = |u: f64, lift: f64| [r * u.cos(), r * u.sin(), pitch * u + lift];
        let (mut low, mut high) = (Vec::new(), Vec::new());
        for i in 0..=segments {
            let u = end * i as f64 / segments as f64;
            low.push(e.point(at(u, 0.0)));
            high.push(e.point(at(u, width)));
        }
        let v = [
            e.vertex(at(0.0, 0.0)),
            e.vertex(at(end, 0.0)),
            e.vertex(at(end, width)),
            e.vertex(at(0.0, width)),
        ];
        let (c_low, c_high) = (e.polyline(&low), e.polyline(&high));
        let l_end = e.line(at(end, 0.0), [0.0, 0.0, 1.0]);
        let l_start = e.line(at(0.0, 0.0), [0.0, 0.0, 1.0]);
        let sides = [
            e.edge(v[0], v[1], c_low, true),
            e.edge(v[1], v[2], l_end, true),
            e.edge(v[3], v[2], c_high, false),
            e.edge(v[0], v[3], l_start, false),
        ];
        let sides = sides.map(|s| format!("#{s}")).join(",");
        let origin = e.point([0.0; 3]);
        let z = e.add("DIRECTION('',(0.,0.,1.))".into());
        let x = e.add("DIRECTION('',(1.,0.,0.))".into());
        let frame = e.add(format!("AXIS2_PLACEMENT_3D('',#{origin},#{z},#{x})"));
        let surface = e.add(format!("CYLINDRICAL_SURFACE('',#{frame},{r:?})"));
        let lp = e.add(format!("EDGE_LOOP('',({sides}))"));
        let bound = e.add(format!("FACE_OUTER_BOUND('',#{lp},.T.)"));
        let face = e.add(format!("ADVANCED_FACE('',(#{bound}),#{surface},.T.)"));
        e.finish(face)
    }

    /// A cylinder face whose boundary winds through many turns costs integrand evaluations in
    /// proportion to its length, not its square (#302: the inner integral along u crossed a
    /// panel per radian at every boundary node).
    #[test]
    fn a_long_helical_strip_costs_evaluations_linear_in_its_turns() {
        let cost = |turns: usize| {
            let part = crate::step::read_step(helical_strip(turns).as_bytes()).unwrap();
            INTEGRAND_EVALUATIONS.with(|n| n.set(0));
            let area = part.face_moments(0).unwrap().area;
            let exact = 5.0 * std::f64::consts::TAU * turns as f64;
            assert!(
                (area - exact).abs() < 1e-3 * exact,
                "{turns} turns: {area} vs {exact}"
            );
            INTEGRAND_EVALUATIONS.with(|n| n.get())
        };
        let (n10, n20) = (cost(10), cost(20));
        assert!(
            n20 * 10 < n10 * 25,
            "{n10} -> {n20} evaluations is not linear"
        );
    }

    /// Per facet, how far the slanted strip of [`prism_face`] rises.
    const PRISM_SLOPE: f64 = 0.03;

    /// STEP text of part of the lateral surface of a regular `n`-gonal prism (circumradius 5,
    /// height 2) as a B-spline face closed in u, as a writer emits a cylinder it approximates:
    /// degree 1 in u over `n` spans, one span in v, its sides of constant u coinciding. The face
    /// is a strip a unit high rising [`PRISM_SLOPE`] a facet, from facet `from` to facet `to`
    /// (past `n`, across the surface's seam): a loop that winds round nowhere, whose edges
    /// along u move in v. Or, `whole`, it is all of the surface, between two loops that wind
    /// round u.
    fn prism_face(n: usize, from: usize, to: usize, whole: bool) -> String {
        let (r, h) = (5.0f64, 2.0f64);
        let at = |i: usize, z: f64| {
            let a = std::f64::consts::TAU * i as f64 / n as f64;
            [r * a.cos(), r * a.sin(), z]
        };
        let (from, to) = if whole { (0, n) } else { (from, to) };
        let rise = |i: usize| PRISM_SLOPE * (i - from) as f64;
        let list = |items: Vec<String>| items.join(",");
        let mut e = Entities::new();
        let grid: Vec<String> = (0..=n)
            .map(|i| {
                let (a, b) = (e.point(at(i, 0.0)), e.point(at(i, h)));
                format!("(#{a},#{b})")
            })
            .collect();
        let mut mult = vec!["2".to_string()];
        mult.extend(vec!["1".to_string(); n - 1]);
        mult.push("2".into());
        let knots = list((0..=n).map(|i| format!("{:?}", i as f64)).collect());
        let surface = e.add(format!(
            "B_SPLINE_SURFACE_WITH_KNOTS('',1,1,({}),.UNSPECIFIED.,.F.,.F.,.F.,({}),(2,2),({knots}),(0.,1.),.UNSPECIFIED.)",
            list(grid),
            list(mult)
        ));
        let row = |e: &mut Entities, from: usize, to: usize, z: &dyn Fn(usize) -> f64| {
            let points: Vec<usize> = (from..=to).map(|i| e.point(at(i, z(i)))).collect();
            e.polyline(&points)
        };
        let bounds = if whole {
            // Each ring in two edges, as a writer splits a closed curve; the band lies on the
            // left of both, so the upper ring's bound runs it backwards.
            let ring = |e: &mut Entities, z: f64, kind: &str, sense: &str| {
                let (a, b) = (e.vertex(at(0, z)), e.vertex(at(n / 2, z)));
                let (first, second) = (row(e, 0, n / 2, &|_| z), row(e, n / 2, n, &|_| z));
                let edges = [e.edge(a, b, first, true), e.edge(b, a, second, true)];
                let lp = e.add(format!("EDGE_LOOP('',(#{},#{}))", edges[0], edges[1]));
                e.add(format!("{kind}('',#{lp},{sense})"))
            };
            vec![
                ring(&mut e, 0.0, "FACE_OUTER_BOUND", ".T."),
                ring(&mut e, h, "FACE_BOUND", ".F."),
            ]
        } else {
            let band = 1.0;
            let (c_low, c_high) = (
                row(&mut e, from, to, &rise),
                row(&mut e, from, to, &|i| rise(i) + band),
            );
            let v = [
                e.vertex(at(from, rise(from))),
                e.vertex(at(to, rise(to))),
                e.vertex(at(to, rise(to) + band)),
                e.vertex(at(from, rise(from) + band)),
            ];
            let l_end = e.line(at(to, rise(to)), [0.0, 0.0, 1.0]);
            let l_start = e.line(at(from, rise(from)), [0.0, 0.0, 1.0]);
            let sides = [
                e.edge(v[0], v[1], c_low, true),
                e.edge(v[1], v[2], l_end, true),
                e.edge(v[3], v[2], c_high, false),
                e.edge(v[0], v[3], l_start, false),
            ];
            let sides = sides.map(|s| format!("#{s}")).join(",");
            let lp = e.add(format!("EDGE_LOOP('',({sides}))"));
            vec![e.add(format!("FACE_OUTER_BOUND('',#{lp},.T.)"))]
        };
        let bounds: Vec<String> = bounds.iter().map(|b| format!("#{b}")).collect();
        let face = e.add(format!(
            "ADVANCED_FACE('',({}),#{surface},.T.)",
            bounds.join(",")
        ));
        e.finish(face)
    }

    /// The exact area and centroid of the strip of [`prism_face`] over `facets`: each facet is
    /// a flat parallelogram of side 2·5·sin(π/n) and height 1, its centroid at the apothem
    /// along its mid-angle, half a unit above its mid-edge. (`whole`: height 2, level.)
    fn prism_exact(n: usize, facets: std::ops::Range<usize>, whole: bool) -> (f64, V3) {
        let r = 5.0f64;
        let (side, apothem) = (
            2.0 * r * (std::f64::consts::PI / n as f64).sin(),
            r * (std::f64::consts::PI / n as f64).cos(),
        );
        let (height, slope) = if whole {
            (2.0, 0.0)
        } else {
            (1.0, PRISM_SLOPE)
        };
        let mut sum = [0.0, 0.0, 0.0];
        for i in facets.clone() {
            let a = std::f64::consts::TAU * (i as f64 + 0.5) / n as f64;
            let z = slope * (i as f64 + 0.5 - facets.start as f64) + 0.5 * height;
            sum = geom::add(sum, [apothem * a.cos(), apothem * a.sin(), z]);
        }
        let facets = facets.len() as f64;
        (side * height * facets, geom::scale(sum, 1.0 / facets))
    }

    /// The face's area by the stock form (the integral along u) and by the form the face takes,
    /// with the integrand evaluations each costs.
    fn prism_areas(text: &str) -> ((f64, usize), (f64, usize)) {
        let area = |_: V3, su: V3, sv: V3| [geom::norm(geom::cross(su, sv))];
        let rule = IntegralRule {
            components: Components::Prefix(1),
            observe_mass: None,
        };
        let part = crate::step::read_step(text.as_bytes()).unwrap();
        INTEGRAND_EVALUATIONS.with(|n| n.set(0));
        let stock = part
            .integrate_boundary_in((0, None, None), area, rule, &mut None, None)
            .unwrap()[0];

        let stock = (stock, INTEGRAND_EVALUATIONS.with(|n| n.get()));
        INTEGRAND_EVALUATIONS.with(|n| n.set(0));
        let chosen = part.face_moments(0).unwrap().area;
        (stock, (chosen, INTEGRAND_EVALUATIONS.with(|n| n.get())))
    }

    /// A B-spline face closed in u whose loop does not wind round u, with a large net, takes the
    /// cheaper form (along v), whether or not it crosses the surface's seam, and keeps its area
    /// and centroid (a casing's closed faces spent most of the file's time along u).
    #[test]
    fn a_closed_in_u_face_not_winding_round_u_takes_the_cheaper_form() {
        let n = 96;
        for (from, to) in [(8, 40), (80, 112)] {
            let text = prism_face(n, from, to, false);
            let part = crate::step::read_step(text.as_bytes()).unwrap();
            assert!(
                closed_spans(&part.faces[0].surface).0.is_finite(),
                "the surface must be closed in u"
            );
            assert!(part.cheaper_inner_form(0));
            let ((stock, n_stock), (area, n_cheap)) = prism_areas(&text);
            let (exact, centroid) = prism_exact(n, from..to, false);
            let moments = part.face_moments(0).unwrap();
            assert!(
                (area - exact).abs() < 1e-12 * exact,
                "{from}..{to}: {area} vs {exact}"
            );
            assert!((stock - exact).abs() < 1e-12 * exact, "{stock} vs {exact}");
            for k in 0..3 {
                assert!(
                    (moments.centroid[k] - centroid[k]).abs() < 1e-12,
                    "{from}..{to}: {:?} vs {centroid:?}",
                    moments.centroid
                );
            }
            assert!(
                n_cheap * 4 < n_stock,
                "{from}..{to}: {n_cheap} evaluations against {n_stock} for the stock form"
            );
        }
    }

    /// A closed-in-u face whose loops wind round u is not read by the cheaper form (its
    /// parameters wrap at the seam, so such a loop looks closed): the form refuses it, and the
    /// face takes the stock form. That form counts a loop's turns by its summed steps on the
    /// nearest branch (#317), so it now reads the two rings as winding round u and measures the
    /// band exactly (before #317 it integrated nothing here).
    #[test]
    fn a_closed_in_u_face_winding_round_u_keeps_the_stock_form() {
        let n = 96;
        let part = crate::step::read_step(prism_face(n, 0, n, true).as_bytes()).unwrap();
        assert!(part.cheaper_inner_form(0), "the surface alone is eligible");
        let area = |_: V3, su: V3, sv: V3| [geom::norm(geom::cross(su, sv))];
        let rule = IntegralRule {
            components: Components::Prefix(1),
            observe_mass: None,
        };
        let unresolved = std::cell::Cell::new(false);
        assert!(
            part.integrate_boundary_in(
                (0, None, None),
                area,
                rule,
                &mut None,
                Some((&unresolved, 1))
            )
            .is_none(),
            "the cheaper form must refuse a winding loop"
        );
        let (exact, _) = prism_exact(n, 0..n, true);
        let stock = part.integrate_boundary_in((0, None, None), area, rule, &mut None, None);
        assert!(
            stock.is_some_and(|y| (y[0] - exact).abs() < 1e-12 * exact),
            "{stock:?} vs {exact}"
        );
        let moments = part.face_moments(0).map(|m| m.area);
        assert!(
            moments.is_some_and(|a| (a - exact).abs() < 1e-12 * exact),
            "{moments:?} vs {exact}"
        );
    }
    /// A sheet bent back on itself, its legs up to 0.1 mm apart and mostly of unequal length: a
    /// search from the nearest grid point can end on the other leg, and [`on_edge`] must not.
    #[test]
    fn an_edges_point_is_sought_on_every_leg() {
        let mut missed = 0;
        for (gap, short) in [0.02, 0.06, 0.1]
            .into_iter()
            .flat_map(|gap| [0., 0.02, 0.5, 2., 10.].map(|short| (gap, short)))
        {
            // (Weights 1, w, w^2 are the same sheet at another speed.)
            for w in [0.3_f64, 1., 10.] {
                let bend = [[0., 0.], [40., gap / 2.], [short, gap]];
                let rows = bend.map(|[x, z]| vec![[x, 0., z], [x, 20., z]]).to_vec();
                let weights = [1., w, w * w].map(|w| vec![w; 2]).to_vec();
                let (ku, kv) = (vec![0., 0., 0., 1., 1., 1.], vec![0., 0., 1., 1.]);
                let sheet = crate::nurbs::NurbsSurface::new(2, 1, rows, weights, ku, kv).unwrap();
                let surface = Surface::Freeform {
                    surface: Box::new(sheet),
                    kind: "BSPLINE",
                };
                let spans = closed_spans(&surface);
                for i in 0..100 {
                    let p = surface.value((f64::from(i) + 0.5) / 100., 0.);
                    let off = |q: (f64, f64)| geom::dist(surface.value(q.0, q.1), p);
                    let q = foot(&surface, spans, p, None, None).unwrap();
                    missed += u32::from(off(q) > 1e-9);
                    let found = off(on_edge(&surface, spans, p, q, 1e-9));
                    assert!(found <= 1e-9, "gap {gap} short {short} w {w} {i}: {found}");
                }
                // An edge that lies off the sheet keeps the foot it had.
                let p = geom::add(surface.value(0.2, 0.), [0., 0., -gap / 3.]);
                let q = foot(&surface, spans, p, None, None).unwrap();
                assert_eq!(on_edge(&surface, spans, p, q, 1e-9), q);
            }
        }
        assert!(missed > 100, "{missed}");
    }

    /// A point of the surface itself, and any foot of it on another part: `sole_foot` must not
    /// say that the point is nowhere on the surface.
    #[test]
    fn no_other_part_of_a_surface_is_taken_for_nothing() {
        let bezier = |n: usize| [vec![0.; n + 1], vec![1.; n + 1]].concat();
        let clamped = |points: usize, degree: usize| -> Vec<f64> {
            let inner = points - degree;
            let ends = |x: f64| vec![x; degree];
            let middle = (0..=inner).map(|k| k as f64 / inner as f64);
            [ends(0.), middle.collect(), ends(1.)].concat()
        };
        // Rulings from r = 0.5 to 3 at the angles and heights given.
        let ramp = |turns: &[(f64, f64)]| -> Vec<Vec<V3>> {
            let at = |r: f64, (a, z): (f64, f64)| [r * a.cos(), r * a.sin(), z];
            turns.iter().map(|&t| vec![at(0.5, t), at(3., t)]).collect()
        };
        let sweep = |points: &[[f64; 2]]| -> Vec<Vec<V3>> {
            points
                .iter()
                .map(|&[x, z]| vec![[x, 0., z], [x, 5., z]])
                .collect()
        };
        type Sheet = (&'static str, Vec<Vec<V3>>, Vec<f64>, usize, Vec<f64>);
        let mut shapes: Vec<Sheet> = Vec::new();
        for pitch in [0.004, 0.04] {
            // Five turns of a winding ramp, eight spans to a turn; and wound inside few spans.
            for (step, count, degree) in [(8., 42, 2), (3., 16, 2), (3., 16, 5), (2.5, 13, 12)] {
                let turn = std::f64::consts::TAU / step;
                let turns: Vec<_> = (0..count)
                    .map(|k| (f64::from(k) * turn, pitch * f64::from(k) / step))
                    .collect();
                let points = turns.len();
                shapes.push((
                    "ramp",
                    ramp(&turns),
                    vec![1.; points],
                    degree,
                    clamped(points, degree),
                ));
            }
        }
        for w in [1e-3_f64, 0.1, 1., 10., 1e3] {
            let bend = sweep(&[[0., 0.], [40., 0.03], [2., 0.06]]);
            shapes.push(("hairpin", bend, vec![1., w, w * w], 2, bezier(2)));
            let mut hook = vec![1.; 7];
            hook[3] = w;
            let points = [
                [0., 0.],
                [8., 0.],
                [8.02, 0.02],
                [7.9, 0.04],
                [8.02, 0.06],
                [8., 0.08],
                [16., 0.08],
            ];
            shapes.push(("hook in one cell", sweep(&points), hook, 6, bezier(6)));
        }
        // A patch whose side v = 1 is a point, folded over itself; a tube closed along u.
        let folded: Vec<Vec<V3>> = [[0., 0.], [40., 0.03], [2., 0.06]]
            .iter()
            .map(|&[x, z]| vec![[x, 0., z], [1., 5., 0.03]])
            .collect();
        shapes.push(("pinched", folded, vec![1.; 3], 2, bezier(2)));
        let flat = [
            [0., 0.],
            [5., -0.03],
            [10., 0.],
            [10., 0.05],
            [5., 0.08],
            [0., 0.05],
            [0., 0.],
        ];
        shapes.push(("flat tube", sweep(&flat), vec![1.; 7], 2, clamped(7, 2)));

        let (mut asked, mut said) = (0, 0);
        for (name, points, weights, degree, knots) in shapes {
            let weights = weights.iter().map(|&w| vec![w; 2]).collect();
            let sheet =
                crate::nurbs::NurbsSurface::new(degree, 1, points, weights, knots, bezier(1))
                    .unwrap();
            let surface = Surface::Freeform {
                surface: Box::new(sheet),
                kind: "BSPLINE",
            };
            let (spans, chart) = (closed_spans(&surface), surface.chart().unwrap());
            for i in 0..60 {
                let (u, v) = (
                    (f64::from(i) + 0.5) / 60.,
                    0.1 + 0.8 * (f64::from(i) * 0.618).fract(),
                );
                let p = surface.value(u, v);
                for hint in 0..40 {
                    let q =
                        foot(&surface, spans, p, Some((f64::from(hint) / 39., v)), None).unwrap();
                    let q = wrap_closed(&surface, spans, q);
                    if geom::dist(surface.value(q.0, q.1), p) > 1e-9 {
                        asked += 1;
                        assert!(!chart.sole_foot(p, q, 1e-9), "{name}: {p:?} from {q:?}");
                    }
                }
                // Off the surface by a little, along its normal, it mostly is nowhere on it.
                let (at, su, sv) = chart.value_and_partials(u, v);
                if let Some(n) = geom::unit(geom::cross(su, sv)) {
                    let p = geom::add(at, geom::scale(n, 1e-4));
                    said += usize::from(chart.sole_foot(p, (u, v), 1e-9));
                }
            }
        }
        assert!(asked > 1000 && said > 100, "{asked} {said}");
    }
}
