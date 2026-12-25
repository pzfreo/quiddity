//! Integrate a trimmed knot grid by vertical strips. In each cell Green's
//! primitive is the integral from the bottom to the boundary, clamped at
//! the top. Thus a boundary above a cell contributes its full height and
//! a boundary below it contributes zero. There is no first-edge reference.
//!
//! Split the actual curves, not a polyline through sampled feet. A positive
//! weight Bézier piece stays on one side of a knot line when all its
//! homogeneous controls do. This includes tangencies and coincident runs.
use super::*;

mod curve;
mod rim;
mod transfer;
use curve::{Line, Piece, pieces, point, split_at_lines};

#[derive(Clone, Copy)]
struct Projection {
    origin: V3,
    x: V3,
    y: V3,
    normal: V3,
}

impl Projection {
    fn new(o: V3, x: V3, y: V3, n: V3) -> Option<Self> {
        let normal = geom::unit(n)?;
        let a = geom::cross(y, normal);
        let b = geom::cross(normal, x);
        let det = geom::dot(x, a);
        if det.abs() < 1e-8 * geom::norm(x) * geom::norm(y) || det == 0. {
            return None;
        }
        Some(Self {
            origin: o,
            x: geom::scale(a, det.recip()),
            y: geom::scale(b, det.recip()),
            normal,
        })
    }
    fn project(self, p: V3) -> V3 {
        let p = geom::sub(p, self.origin);
        [
            geom::dot(self.x, p),
            geom::dot(self.y, p),
            geom::dot(self.normal, p),
        ]
    }
}

#[derive(Default)]
pub(in crate::mass) struct Grid {
    // A native trim is already in parameter space. Spatial curves require
    // a verified inverse chart on the carrier.
    projection: Option<Projection>,
    // An injective planar patch can use physical coordinates directly.
    plane: Option<[f64; 2]>,
    // Physical knot vertices for a bilinear graph with vertical columns.
    columns: Option<Vec<Vec<V3>>>,
    transpose: bool,
    rim: Option<rim::Rim>,
    // What the whole-turn gaps of the loops walked so far may leave out.
    hidden: std::cell::Cell<f64>,
}

pub(super) fn greville(k: &[f64], p: usize, i: usize) -> f64 {
    let extent = k[k.len() - p - 1] - k[p];
    k[i + 1..=i + p]
        .iter()
        .map(|x| (x - k[p]) / extent)
        .sum::<f64>()
        / p as f64
}

pub(super) fn spatial_grid(s: &NurbsSurface, spatial_only: bool) -> Option<Grid> {
    let rows = &s.control_points;
    let (n, m) = (rows.len() - 1, rows[0].len() - 1);
    let o = rows[0][0];
    let x = geom::sub(rows[n][0], o);
    let y = geom::sub(rows[0][m], o);
    let base = Projection::new(o, x, y, geom::cross(x, y))?;
    let scale = geom::norm(x).max(geom::norm(y));
    let mut axis = [0.; 3];
    let mut flat = true;
    let mut monotone = true;
    let mut straight_rims = true;
    let (mut floor, mut ceiling) = (f64::NEG_INFINITY, f64::INFINITY);
    let mut last_x = f64::NEG_INFINITY;
    for (i, row) in rows.iter().enumerate() {
        let u = greville(&s.knots_u, s.degree_u, i);
        let a = base.project(row[0]);
        floor = floor.max(a[1]);
        let top = base.project(row[m])[1];
        ceiling = ceiling.min(top);
        straight_rims &=
            a[1].abs() <= 128. * f64::EPSILON && (top - 1.).abs() <= 128. * f64::EPSILON;
        let mut last_y = f64::NEG_INFINITY;
        for (j, &q) in row.iter().enumerate() {
            let v = greville(&s.knots_v, s.degree_v, j);
            let [r, t, h] = base.project(q);
            flat &= h.abs() <= 128. * f64::EPSILON * scale;
            monotone &= a[0] > last_x && (r - a[0]).abs() <= 128. * f64::EPSILON && t > last_y;
            last_y = t;
            let d = geom::sub(
                geom::sub(geom::sub(q, o), geom::scale(x, u)),
                geom::scale(y, v),
            );
            if geom::dot(d, d) > geom::dot(axis, axis) {
                axis = d;
            }
        }
        last_x = a[0];
    }
    // Separable weights keep the first coordinate independent of v.
    // On a bilinear cell the two rational linear maps are independent
    // increasing changes of variable, so remove their weights entirely.
    let separable = spatial_only
        && s.weights.iter().all(|r| {
            r.iter().zip(&s.weights[0]).all(|(&a, &b)| {
                let product = a * s.weights[0][0];
                product.is_normal() && product == b * r[0]
            })
        });
    // Positive rational bilinear weights also preserve a planar cell.
    // At fixed v each row runs monotonically between the two vertical
    // sides. At fixed physical x the height is a fixed convex combination
    // of the two side heights, both strictly increasing in v. Hence the
    // same trapezoid is covered once, even for non-separable weights.
    let bilinear = s.degree_u == 1 && s.degree_v == 1;
    let unweighted = separable || spatial_only && flat && bilinear;
    // A trim can leave the common rectangle while staying inside the
    // patch. Keep the actual bottom and top segments of each bilinear
    // column whenever either rim deviates from the rectangle.
    if flat && monotone && floor < ceiling && unweighted && (!bilinear || straight_rims) {
        return Some(Grid {
            projection: Some(base),
            plane: Some([floor, ceiling]),
            ..Grid::default()
        });
    }
    if unweighted && bilinear {
        // Use whichever family of projected knot lines is parallel.
        // Within a column the other family interpolates linearly.
        for transpose in [false, true] {
            let mut chart = base;
            if transpose {
                std::mem::swap(&mut chart.x, &mut chart.y);
            }
            let (a, b) = if transpose { (m, n) } else { (n, m) };
            let columns: Vec<Vec<_>> = (0..=a)
                .map(|i| {
                    (0..=b)
                        .map(|j| chart.project(if transpose { rows[j][i] } else { rows[i][j] }))
                        .collect()
                })
                .collect();
            if columns.windows(2).all(|w| w[0][0][0] < w[1][0][0])
                && columns.iter().all(|col| {
                    col.windows(2).all(|w| w[0][1] < w[1][1])
                        && col
                            .iter()
                            .all(|q| (q[0] - col[0][0]).abs() <= 128. * f64::EPSILON)
                })
            {
                return Some(Grid {
                    projection: Some(chart),
                    plane: None,
                    columns: Some(columns),
                    transpose,
                    ..Grid::default()
                });
            }
        }
    }
    if !s.weights.iter().flatten().all(|&w| w == s.weights[0][0]) {
        return None;
    }
    // The Greville abscissae reproduce the identity functions. Every
    // departure from the affine corner net must be along one direction.
    let chart = if flat {
        base
    } else {
        Projection::new(o, x, y, axis)?
    };
    for (i, row) in rows.iter().enumerate() {
        for (j, &q) in row.iter().enumerate() {
            let [u, v, _] = chart.project(q);
            if !((u - greville(&s.knots_u, s.degree_u, i)).abs() <= 2e-13
                && (v - greville(&s.knots_v, s.degree_v, j)).abs() <= 2e-13)
            {
                return None;
            }
        }
    }
    Some(Grid {
        projection: Some(chart),
        ..Grid::default()
    })
}

// An entire position basis can be supported between two much wider
// spans. Neither samples of a projected edge nor agreement of its two
// quadrature rules exclude an excursion there. Check the whole cluster,
// counting repeated knots, against the spacing of a bisected 16-point
// panel. In a linear direction a single interior span can already carry
// an independent, constant velocity.
fn isolated_band(k: &[f64], degree: usize) -> bool {
    let end = k.len() - degree - 1;
    for i in degree + 1..end {
        let left = k[i] - k[i - 1];
        if left == 0. {
            continue;
        }
        let support = if degree == 1 { 1 } else { degree + 1 };
        for j in i + support..end {
            let width = k[j] - k[i];
            if 32. * width >= left {
                break;
            }
            if 32. * width < k[j + 1] - k[j] {
                return true;
            }
        }
    }
    false
}

fn short_run(start: f64, end: f64, next: f64) -> bool {
    end - start < (1. + kronrod_nodes()[0].0) * 0.5 * (next - end)
}

// At a clamped end even a single span can carry an independent pole.
// A terminal run shorter than the distance to the first Kronrod node
// can disappear from both rules. The run is harmless if its extra poles
// continue the line of the next two (the speed does not change), or
// continue the next span's own polynomial, however that curves: then its
// knots could be removed without moving the surface.
// The second does not hold on a carrier closed in this direction. There
// the run is no end: the surface goes on across the seam, where the other
// end follows a different polynomial.
fn terminal_band(s: &NurbsSurface, along_u: bool) -> bool {
    let (k, p, across) = if along_u {
        (&s.knots_u, s.degree_u, s.control_points[0].len())
    } else {
        (&s.knots_v, s.degree_v, s.control_points.len())
    };
    let n = k.len() - p - 1;
    let (lo, hi) = s.control_bounds();
    let size = geom::dist(lo, hi);
    let tol = 128. * f64::EPSILON * size;
    let closed = (0..across).all(|a| {
        let (first, last) = if along_u {
            (s.control_points[0][a], s.control_points[n - 1][a])
        } else {
            (s.control_points[a][0], s.control_points[a][n - 1])
        };
        geom::dist(first, last) <= 1e-9 * size
    });
    for reverse in [false, true] {
        let knot = |i: usize| if reverse { -k[k.len() - 1 - i] } else { k[i] };
        let g = |i: usize| (1..=p).map(|l| knot(i + l) - knot(p)).sum::<f64>() / p as f64;
        for j in p + 1..n {
            if !short_run(knot(p), knot(j), knot(j + 1)) {
                continue;
            }
            let h = j - p;
            for a in 0..across {
                let at = |l: usize| {
                    let b = if reverse { n - 1 - l } else { l };
                    let (i, j) = if along_u { (b, a) } else { (a, b) };
                    (s.control_points[i][j], s.weights[i][j])
                };
                let (q, w) = at(h);
                let (r, z) = at(h + 1);
                let line = |i: usize| {
                    let (point, weight) = at(i);
                    let t = (g(i) - g(h)) / (g(h + 1) - g(h));
                    let residual = geom::sub(geom::sub(point, q), geom::scale(geom::sub(r, q), t));
                    weight == w && w == z && geom::norm(residual) <= tol
                };
                // The pole the next span's polynomial has at i is its blossom
                // at knots i+1..=i+p, taken on (w (P-q), w). These knots all
                // lie in the run, so every blend extrapolates by less than
                // run/span < 0.0022: p steps lose about 2 (p + 1) ulps of the
                // net's size, well inside tol at any practical degree. A
                // weight error moves the surface by up to the net's size.
                let polynomial = |i: usize| {
                    let mut d: Vec<[f64; 4]> = (h..=j)
                        .map(|l| {
                            let (point, weight) = at(l);
                            let [x, y, z] = geom::scale(geom::sub(point, q), weight);
                            [x, y, z, weight]
                        })
                        .collect();
                    for step in 1..=p {
                        for l in (step..=p).rev() {
                            let (from, to) = (knot(h + l), knot(j + l + 1 - step));
                            let t = (knot(i + step) - from) / (to - from);
                            d[l] = std::array::from_fn(|c| (1. - t) * d[l - 1][c] + t * d[l][c]);
                        }
                    }
                    let [x, y, z, blend] = d[p];
                    let (point, weight) = at(i);
                    let residual = geom::sub([x, y, z], geom::scale(geom::sub(point, q), weight));
                    geom::norm(residual) + (blend - weight).abs() * size <= tol * weight
                };
                if !(0..h).all(line) && (closed || !(0..h).all(polynomial)) {
                    return true;
                }
            }
        }
    }
    false
}

pub(super) fn has_narrow_band(s: &NurbsSurface) -> bool {
    isolated_band(&s.knots_u, s.degree_u)
        || isolated_band(&s.knots_v, s.degree_v)
        || terminal_band(s, true)
        || terminal_band(s, false)
}

// On a closed carrier a local trim may be wholly on the other side
// from the seam. Exclude every terminal run, including the seam itself,
// from the nearest-point problem. For each edge span a single surface
// point is a witness: the ball around it containing all active controls
// contains the whole curve. It must miss the box of both terminal nets.
fn remote_seam(part: &Part, face: usize, s: &NurbsSurface) -> Option<()> {
    let fc = &part.faces[face];
    let [lp] = fc.loops.as_slice() else {
        return None;
    };
    let spans = closed_spans(&fc.surface);
    if !spans.0.is_finite()
        || spans.1.is_finite()
        || isolated_band(&s.knots_u, s.degree_u)
        || isolated_band(&s.knots_v, s.degree_v)
        || terminal_band(s, false)
    {
        return None;
    }
    let (k, p) = (&s.knots_u, s.degree_u);
    let n = s.control_points.len();
    let end = |reverse: bool| {
        let knot = |i: usize| if reverse { -k[k.len() - 1 - i] } else { k[i] };
        let j = (p + 1..n)
            .rev()
            .find(|&j| short_run(knot(p), knot(j), knot(j + 1)))
            .unwrap_or(p + 1);
        (j, if reverse { -knot(j) } else { knot(j) })
    };
    let (left, a) = end(false);
    let (right, b) = end(true);
    let [uv] = part.uv_loops(face)? else {
        return None;
    };
    if uv.winds_u || uv.winds_v || !uv.points.iter().all(|&(u, _)| a < u && u < b) {
        return None;
    }
    let rows = &s.control_points;
    let mut lo = rows[0][0];
    let mut hi = lo;
    for q in rows[..left].iter().chain(&rows[n - right..]).flatten() {
        for i in 0..3 {
            lo[i] = lo[i].min(q[i]);
            hi[i] = hi[i].max(q[i]);
        }
    }
    for &(e, _) in &lp.edges {
        let Curve::Nurbs(c) = &part.edges[e].curve else {
            return None;
        };
        for span in c.control_points().windows(c.degree() + 1) {
            spend_work()?;
            let (u, v) = s.invert(span[0], None);
            let witness = s.value(u, v);
            let radius = span
                .iter()
                .map(|&q| geom::dist(q, witness))
                .fold(0., f64::max);
            let closest = std::array::from_fn(|i| witness[i].clamp(lo[i], hi[i]));
            if !(a < u && u < b && 2. * radius < geom::dist(witness, closest)) {
                return None;
            }
        }
    }
    Some(())
}

// The interior may move sideways even when every edge still has an
// affine projection onto its true UV curve. Use the corner tangents to
// propose that projection, with a separate lift check in add_strip.
// Require disjoint cones for the two families of control differences.
// Each partial is a positive combination in its cone. Two parameter
// points cannot coincide: moving along u and then v cannot cancel.
fn boundary_projection(s: &NurbsSurface) -> Option<Projection> {
    if !s.weights.iter().flatten().all(|&w| w == s.weights[0][0]) {
        return None;
    }
    let rows = &s.control_points;
    let o = rows[0][0];
    let x = geom::scale(
        geom::sub(rows[1][0], o),
        greville(&s.knots_u, s.degree_u, 1).recip(),
    );
    let y = geom::scale(
        geom::sub(rows[0][1], o),
        greville(&s.knots_v, s.degree_v, 1).recip(),
    );
    let chart = Projection::new(o, x, y, geom::cross(x, y))?;
    let mut slopes = [0_f64; 2];
    for (i, row) in rows.iter().enumerate() {
        for (j, &q) in row.iter().enumerate() {
            for (axis, prev) in [
                i.checked_sub(1).map(|k| rows[k][j]),
                j.checked_sub(1).map(|k| row[k]),
            ]
            .into_iter()
            .enumerate()
            {
                if let Some(prev) = prev {
                    let delta = geom::sub(q, prev);
                    let d = [geom::dot(chart.x, delta), geom::dot(chart.y, delta)];
                    if d[axis] <= 0. {
                        return None;
                    }
                    slopes[axis] = slopes[axis].max(d[1 - axis].abs() / d[axis]);
                }
            }
        }
    }
    (slopes[0] * slopes[1] < 1. - 1e-10).then_some(chart)
}

// On an extrusion S(u,v) = C(u) + vD, orthogonal parameter trims
// already give a cell integral in the ordinary Green walk. Edges
// at fixed v contribute nothing to F dv. At fixed u the inner limits
// are constant and surface_cuts visits every u span. The outer density
// is polynomial on each trim span. Keep that evaluation (and its
// rounding) for low-degree polynomials with well-resolved abscissae.
fn extrusion(s: &NurbsSurface) -> bool {
    let rows = &s.control_points;
    if s.degree_v != 1 || rows[0].len() != 2 || s.degree_u > 3 {
        return false;
    }
    let step = geom::sub(rows[0][1], rows[0][0]);
    rows.iter().all(|r| geom::sub(r[1], r[0]) == step)
        && s.weights.iter().flatten().all(|&w| w == s.weights[0][0])
        && s.knots_u.windows(2).all(|w| {
            w[0] == w[1] || f64::EPSILON * w[0].abs().max(w[1].abs()) <= 1e-12 * (w[1] - w[0])
        })
}

fn isoparametric(c: &Curve) -> bool {
    match c {
        Curve::Line { dir, .. } => dir[0] == 0. || dir[1] == 0.,
        Curve::Nurbs(n) => {
            let points = n.control_points();
            n.degree() <= 3
                && n.weights().iter().all(|&w| w == n.weights()[0])
                && (0..2).any(|axis| points.iter().all(|q| q[axis] == points[0][axis]))
        }
        _ => false,
    }
}

impl Part {
    /// A copy whose frame stands in for the part's where only the knot cells keep spline faces from
    /// being measured (#862), by a narrow span or by edges that don't quite meet: there the copy
    /// walks the face all the same, but refuses it where a foot stalls at a fold. Its area can be
    /// wrong there and can depend on the edge a loop starts at, so nothing but the frame may be
    /// taken from it. Only planes and cylinders vote for a frame's axes: such a face moves its
    /// origin, and at a near tie the sense of an axis. `None` where every face has a mass, or where
    /// a face of the solids that is no spline has none.
    /// An integration budget holds for each face of the copy too, but the part's
    /// [`Part::integration_budget`] does not count the copy's work.
    #[doc(hidden)]
    pub fn for_frame(&self) -> Option<Part> {
        let mut faces: Vec<usize> = self.solids.iter().flat_map(|s| &s.faces).copied().collect();
        faces.sort_unstable();
        faces.dedup();
        faces.retain(|&face| self.raw_face_terms(face).is_none());
        let spline = |&face: &usize| self.faces[face].surface.chart().is_some();
        if faces.is_empty() || !faces.iter().all(spline) {
            return None;
        }
        let mut copy = self.copy_integral_source();
        for &face in &faces {
            copy.cache[face] = Default::default();
        }
        copy.walked_as_before = faces;
        Some(match self.integration_budget() {
            Some(budget) => copy.with_integration_budget(budget.limit),
            None => copy,
        })
    }

    pub(in crate::mass) fn walks_as_before(&self, face: usize) -> bool {
        self.walked_as_before.binary_search(&face).is_ok()
    }

    pub(in crate::mass) fn trim_grid(
        &self,
        face: usize,
        boundary: Option<&DeclaredBoundary>,
        preferred: bool,
    ) -> Option<Grid> {
        let fc = &self.faces[face];
        let Surface::Freeform {
            surface: s,
            kind: "BSPLINE",
        } = &fc.surface
        else {
            return None;
        };
        if self.walks_as_before(face)
            || !eligible(s)
            || fc.loops.is_empty()
            || fc.loops.iter().any(|lp| lp.edges.is_empty())
        {
            return None;
        }
        let guarded = || {
            has_narrow_band(s).then(|| Grid {
                rim: if boundary.is_none() {
                    rim::Rim::checked(self, face, s)
                } else {
                    None
                },
                projection: boundary_projection(s),
                ..Grid::default()
            })
        };
        let mut any = false;
        let mut all = true;
        let mut aligned = true;
        for &(e, _) in fc.loops.iter().flat_map(|lp| &lp.edges) {
            if let Some(t) = boundary.and_then(|b| b.edges.get(&e)) {
                let Some(c) = t.native_curve() else {
                    return guarded();
                };
                aligned &= isoparametric(c);
                any = true;
            } else {
                all = false;
            }
        }
        if all
            && aligned
            && extrusion(s)
            && !self.cheaper_inner_form(face)
            && closed_spans(&fc.surface) == (f64::INFINITY, f64::INFINITY)
        {
            return None;
        }
        if preferred || all {
            return Some(Grid::default());
        }
        // With no verified inverse chart, an isolated band needs an
        // explicit trim. Grid::boundary will refuse missing UV curves.
        spatial_grid(s, !any).or_else(|| {
            let grid = guarded()?;
            if boundary.is_none()
                && grid.rim.is_none()
                && grid.projection.is_none()
                && remote_seam(self, face, s).is_some()
            {
                return None;
            }
            Some(grid)
        })
    }
}

struct Span {
    index: usize,
    start: f64,
    end: f64,
    offset: f64,
    scale: f64,
}

fn spans(knots: &[f64], degree: usize, grades: &[f64]) -> Option<Vec<Span>> {
    let k = &knots[degree..knots.len() - degree];
    let norm = |x: f64| (x - k[0]) / (k[k.len() - 1] - k[0]);
    let mut spans = Vec::new();
    for (index, w) in k.windows(2).enumerate().filter(|(_, w)| w[0] < w[1]) {
        let (a, b) = (norm(w[0]), norm(w[1]));
        let at = |x: f64| if x == 1. { b } else { (b - a).mul_add(x, a) };
        for g in grades.windows(2) {
            let (start, end) = (at(g[0]), at(g[1]));
            if start >= end || spans.len() >= MAX_PANELS {
                return None;
            }
            spans.push(Span {
                index,
                start,
                end,
                offset: g[0],
                scale: g[1] - g[0],
            });
        }
    }
    Some(spans)
}

fn lines(spans: &[Span]) -> Vec<Line> {
    spans
        .iter()
        .map(|s| Line::constant(s.start))
        .chain([Line::constant(1.)])
        .collect()
}

impl Part {
    fn planar_grid(&self, face: usize, boundary: Option<&DeclaredBoundary>) -> Option<(Grid, f64)> {
        let fc = &self.faces[face];
        let Surface::Plane { frame: f } = fc.surface else {
            return None;
        };
        let grid = Grid {
            projection: Projection::new(f.origin, f.x, f.y, f.z),
            ..Grid::default()
        };
        // Keep the round-off allowance at the original scale even when
        // repeated subdivision approaches a contact at the chart origin.
        let domain = self.domain_on(face, boundary)?;
        let ((u, v), (s, t)) = (domain.u_range(), domain.v_range());
        let tol =
            64. * f64::EPSILON * (u.abs() + v.abs() + s.abs() + t.abs() + geom::norm(f.origin));
        Some((grid, tol))
    }

    // A possible island or an inconclusive check may require a separate
    // recognition view. Only the actual subtraction can refuse public mass.
    pub(crate) fn candidate_overlap(
        &self,
        face: usize,
        boundary: Option<&DeclaredBoundary>,
    ) -> Option<bool> {
        *self.cache[face].candidate_overlap[usize::from(boundary.is_some())].get_or_init(|| {
            let outer = self.place_loops(face, boundary)?.0;
            let holes: Vec<_> = (0..self.faces[face].loops.len())
                .filter(|&i| i != outer)
                .collect();
            self.planar_overlap(face, boundary, outer, &holes)
        })
    }

    pub(in crate::mass) fn planar_overlap(
        &self,
        face: usize,
        boundary: Option<&DeclaredBoundary>,
        outer: usize,
        holes: &[usize],
    ) -> Option<bool> {
        let (grid, roundoff) = self.planar_grid(face, boundary)?;
        let tol = roundoff + geom::COORD_FLOOR + self.file_uncertainty().unwrap_or(0.).max(0.);
        // This optional proof has its own allowance, independent of the face meter.
        let fuel = std::cell::Cell::new(MAX_PANELS);
        let charge = || {
            fuel.set(fuel.get().checked_sub(1)?);
            Some(())
        };
        type Path = Vec<(Piece, bool)>;
        let inside = |p: &Piece, path: &Path| {
            path.iter().try_fold(false, |odd, (q, _)| {
                Some(odd ^ p.parity(q, tol, 0, charge)?.0)
            })
        };
        let shared = |x, a: &Path, b: &Path| {
            let probe = Piece::line(x, x);
            inside(&probe, b) == Some(true) && inside(&probe, a) == Some(true)
        };
        let witness = |a: &Path, b: &Path, side: bool| {
            a.iter().any(|(p, _)| {
                if let Some(hit) = inside(p, b) {
                    return hit == side;
                }
                // Coincident boundaries have no strict boundary witness. Try
                // both sides of the midpoint and require two interior proofs.
                let [u, v, _] = geom::sub(p.last(), p.first());
                if side && let Some(n) = geom::unit([-v, u, 0.]) {
                    let m = p.sample(0.5).0;
                    if [-4., 4.]
                        .into_iter()
                        .any(|d| shared(geom::add(m, geom::scale(n, d * tol)), a, b))
                    {
                        return true;
                    }
                }
                let on_side = |x| inside(&Piece::line(x, x), b) == Some(side);
                if on_side(p.first()) {
                    return true;
                }
                // Bisect only spans still containing possible contacts. Test the
                // split point between them. Bound the search on shared edges.
                let all: Vec<_> = b.iter().map(|(q, _)| q).collect();
                let mut spans = std::collections::VecDeque::from([(p.split(0.5), all)]);
                for _ in 0..64 {
                    let Some(((left, right), candidates)) = spans.pop_front() else {
                        break;
                    };
                    // Both half starts are now tested against the WHOLE loop.
                    // A separated piece can still change its ray contribution
                    // at the new start. Only contact tests inherit the pruning.
                    if on_side(left.last()) {
                        return true;
                    }
                    for half in [left, right] {
                        let mut near = Vec::new();
                        for &q in &candidates {
                            if half.parity(q, tol, 0, charge).is_none() {
                                if fuel.get() == 0 {
                                    return false;
                                }
                                near.push(q);
                            }
                        }
                        if !near.is_empty() {
                            spans.push_back((half.split(0.5), near));
                        }
                    }
                }
                false
            })
        };
        let rim = grid.boundary(self, (face, outer), boundary, None)?;
        rim.first()?;
        let mut paths: Vec<(geom::Bounds, Path)> = Vec::new();
        for &i in holes {
            charge()?;
            let path = grid.boundary(self, (face, i), boundary, None)?;
            if witness(&path, &rim, false) {
                return Some(true);
            }
            let mut bounds = geom::Bounds::empty();
            for &h in path.iter().flat_map(|(p, _)| &p.0) {
                bounds.add(point(h));
            }
            for (b, other) in &paths {
                if (0..2).any(|k| bounds.max[k] < b.min[k] || b.max[k] < bounds.min[k]) {
                    continue;
                }
                charge()?;
                if shared(bounds.centre(), &path, other)
                    || witness(&path, other, true)
                    || witness(other, &path, true)
                {
                    return Some(true);
                }
            }
            paths.push((bounds, path));
        }
        charge()?;
        Some(false)
    }

    pub(in crate::mass) fn planar_holes(
        &self,
        face: usize,
        boundary: Option<&DeclaredBoundary>,
        loops: &[usize],
    ) -> Option<Vec<bool>> {
        let (grid, tol) = self.planar_grid(face, boundary)?;
        let mut holes = vec![false; self.faces[face].loops.len()];
        let mut paths: Vec<(usize, Vec<(Piece, bool)>)> = Vec::new();
        for &i in loops {
            let path = grid.boundary(self, (face, i), boundary, None)?;
            path.first()?;
            for (j, other) in &paths {
                // Check every pair for separation. One ray per loop
                // then suffices to count the loops enclosing its start.
                for (a, (p, _)) in path.iter().enumerate() {
                    for (b, (q, _)) in other.iter().enumerate() {
                        let (in_j, in_i) = p.parity(q, tol, 0, spend_work)?;
                        if a == 0 {
                            holes[i] ^= in_j;
                        }
                        if b == 0 {
                            holes[*j] ^= in_i;
                        }
                    }
                }
            }
            paths.push((i, path));
        }
        Some(holes)
    }
}

impl Grid {
    fn boundary(
        &self,
        part: &Part,
        spec: (usize, usize),
        boundary: Option<&DeclaredBoundary>,
        paths: Option<&[(Curve, f64, f64)]>,
    ) -> Option<Vec<(Piece, bool)>> {
        let (face, i) = spec;
        let fc = &part.faces[face];
        let (u0, u1, v0, v1) = match &fc.surface {
            Surface::Freeform { surface, .. } => surface.domain(),
            Surface::Plane { .. } => (0., 1., 0., 1.),
            _ => return None,
        };
        let uv = |q: V3| [(q[0] - u0) / (u1 - u0), (q[1] - v0) / (v1 - v0), 0.];
        let mut result = Vec::new();
        if let Some(paths) = paths.or_else(|| self.rim.as_ref().map(|r| r.paths.as_slice())) {
            // A checked rim closes exactly. For selected trims,
            // prepare_preferred_paths already checked the physical length
            // of each gap and appended its closing segment. Integrate all
            // of them, even when a short segment spans a large UV distance.
            for (c, a, b) in paths {
                result.extend(pieces(c, *a, *b, uv)?.into_iter().map(|p| (p, false)));
            }
            return Some(result);
        }
        if boundary.is_some_and(|b| b.seam_unread) {
            return None;
        }
        let mut previous = None;
        let mut first = None;
        let spans = part.face_closed_spans(face);
        let connect = |start: V3, end: V3, round: bool| {
            let d = (end[0] - start[0]).hypot(end[1] - start[1]);
            if d > 1e-6
                && let Surface::Freeform { surface: s, .. } = &fc.surface
            {
                // Multiple loops do not go through prepare_preferred_paths.
                // Apply its physical check to gaps between native pcurves.
                if self.projection.is_some() || boundary.is_none() {
                    return None;
                }
                let native = |q: V3| [u0 + (u1 - u0) * q[0], v0 + (v1 - v0) * q[1], 0.];
                let from = native(start);
                let hidden =
                    part.check_trim_gap(s, spans, from, geom::sub(native(end), from), round)?;
                self.hidden.set(self.hidden.get() + hidden);
            }
            d.is_finite().then(|| Piece::line(start, end))
        };
        for &(e, fwd) in &fc.loops[i].edges {
            let order = |(a, b)| if fwd { (a, b) } else { (b, a) };
            let (segments, spatial, round) =
                if let Some(trim) = boundary.and_then(|d| d.of_use(e, fwd)) {
                    let (a, b) = order(trim.interval);
                    let round = trim.goes_round();
                    (pieces(trim.native_curve()?, a, b, uv)?, false, round)
                } else {
                    let chart = self.projection?;
                    let edge = &part.edges[e];
                    let (a, b) = order(edge_interval(
                        &edge.curve,
                        edge.start,
                        edge.end,
                        edge.same_sense,
                        edge.is_closed(),
                    ));
                    (pieces(&edge.curve, a, b, |q| chart.project(q))?, true, true)
                };
            for seg in segments {
                let start = seg.first();
                first.get_or_insert((start, round));
                if let Some((p, before)) = previous
                    && p != start
                {
                    result.push((connect(p, start, before || round)?, false));
                }
                previous = Some((seg.last(), round));
                result.push((seg, spatial));
            }
        }
        let ((end, before), (start, after)) = (previous?, first?);
        if end != start {
            result.push((connect(end, start, before || after)?, false));
        }
        Some(result)
    }

    pub(in crate::mass) fn integrate<const N: usize>(
        &self,
        part: &Part,
        face: usize,
        boundary: Option<&DeclaredBoundary>,
        paths: Option<&[(Curve, f64, f64)]>,
        local: Option<&Surface>,
        f: &dyn Fn(V3, V3, V3) -> [f64; N],
    ) -> Option<[f64; N]> {
        net::restart_directions(face);
        let fc = &part.faces[face];
        let Surface::Freeform { surface: s, .. } = local.unwrap_or(&fc.surface) else {
            return None;
        };
        if let Some(boundary) = boundary
            && boundary.edges.values().any(|t| t.native_curve().is_none())
        {
            return transfer::integrate(part, face, boundary, local.unwrap_or(&fc.surface), f);
        }
        let mapped;
        let surface = if self.plane.is_some() {
            let rows = &s.control_points;
            let p = rows[0][0];
            let x = rows[rows.len() - 1][0];
            let y = *rows[0].last()?;
            let k = vec![0., 0., 1., 1.];
            mapped = NurbsSurface::new(
                1,
                1,
                vec![vec![p, y], vec![x, geom::add(x, geom::sub(y, p))]],
                vec![vec![1.; 2]; 2],
                k.clone(),
                k,
            )?;
            &mapped
        } else if self.columns.is_some()
            && (self.transpose || s.weights.iter().flatten().any(|&w| w != 1.))
        {
            let rows = &s.control_points;
            let (net, ku, kv) = if self.transpose {
                let net = (0..rows[0].len())
                    .map(|j| rows.iter().map(|row| row[j]).collect())
                    .collect();
                (net, &s.knots_v, &s.knots_u)
            } else {
                (rows.clone(), &s.knots_u, &s.knots_v)
            };
            let weights = vec![vec![1.; net[0].len()]; net.len()];
            mapped = NurbsSurface::new(1, 1, net, weights, ku.clone(), kv.clone())?;
            &mapped
        } else {
            s.as_ref()
        };
        let (lo, hi) = s.control_bounds();
        let scale = geom::dist(lo, hi);
        let (us, vs) = (
            spans(
                &surface.knots_u,
                surface.degree_u,
                &graded(&surface.weights, true)?,
            )?,
            spans(
                &surface.knots_v,
                surface.degree_v,
                &graded(&surface.weights, false)?,
            )?,
        );
        let mut vertical = lines(&us);
        let horizontal = lines(&vs);
        if let Some(columns) = &self.columns {
            for (line, col) in vertical.iter_mut().zip(columns) {
                *line = Line::constant(col[0][0]);
            }
        }
        let mut strips = Strips {
            grid: self,
            surface,
            us,
            vs,
            vertical,
            horizontal,
            work: Work::NEW,
            error: 0.,
            swept_area: 0.,
            scale,
            f,
        };
        self.hidden.set(0.);
        let mut loops = Vec::new();
        for i in 0..fc.loops.len() {
            let mut sum = LoopSum {
                total: [0.; N],
                correction: [0.; N],
                sweep: 0.,
            };
            for (curve, spatial) in self.boundary(part, (face, i), boundary, paths)? {
                let mut conditioned = Vec::new();
                curve.condition(Line::constant(1.), 0, &mut conditioned)?;
                for piece in conditioned {
                    strips.add_piece(piece, spatial, &mut sum)?;
                }
            }
            if sum.sweep == 0. || !sum.sweep.is_finite() {
                return None;
            }
            loops.push((sum.sweep, sum.total));
        }
        let outer = loops
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.0.abs().total_cmp(&b.0.abs()))?
            .0;
        let mut total = [0.; N];
        for (i, (sweep, terms)) in loops.into_iter().enumerate() {
            let dir = if i == outer {
                sweep.signum()
            } else {
                -sweep.signum()
            };
            net::record_direction(face, i, if self.transpose { -dir } else { dir });
            for k in 0..N {
                total[k] += dir * terms[k];
            }
        }
        (self.rim.as_ref().is_none_or(|r| r.agrees(total[0]))
            && total.iter().all(|v| v.is_finite())
            && self.hidden.get() <= 1e-7 * total[0].abs()
            && strips.error + f64::EPSILON * strips.swept_area <= 1e-11 * total[0].abs())
        .then_some(total)
    }
}

struct LoopSum<const N: usize> {
    total: [f64; N],
    correction: [f64; N],
    sweep: f64,
}

struct Strips<'a, const N: usize> {
    grid: &'a Grid,
    surface: &'a NurbsSurface,
    us: Vec<Span>,
    vs: Vec<Span>,
    vertical: Vec<Line>,
    horizontal: Vec<Line>,
    work: Work,
    error: f64,
    swept_area: f64,
    scale: f64,
    f: &'a dyn Fn(V3, V3, V3) -> [f64; N],
}

impl<const N: usize> Strips<'_, N> {
    fn add_piece(&mut self, curve: Piece, spatial: bool, sum: &mut LoopSum<N>) -> Option<()> {
        for (column, mut part) in split_at_lines(curve, 0, &self.vertical)? {
            let left = self.vertical[column].intercept;
            let width = self.vertical[column + 1].intercept - left;
            for p in &mut part.0 {
                p[0] = (p[0] - left * p[3]) / width;
            }
            if let Some(columns) = &self.grid.columns {
                for (j, l) in self.horizontal.iter_mut().enumerate() {
                    let y = columns[column][j][1];
                    *l = Line {
                        intercept: y,
                        slope: columns[column + 1][j][1] - y,
                    };
                }
            }
            for (last, mut piece) in split_at_lines(part, 1, &self.horizontal)? {
                let bottom = self.horizontal[last];
                let top = self.horizontal[last + 1];
                let height = Line {
                    intercept: top.intercept - bottom.intercept,
                    slope: top.slope - bottom.slope,
                };
                if let Some([low, high]) = self.grid.plane {
                    // Only the common rectangle is proved covered.
                    if piece
                        .0
                        .iter()
                        .any(|p| point(*p)[1] < low - 2e-12 || point(*p)[1] > high + 2e-12)
                    {
                        return None;
                    }
                }
                for p in &mut piece.0 {
                    p[1] = bottom.distance(1, *p);
                }

                let mut conditioned = Vec::new();
                piece.condition(height, 0, &mut conditioned)?;
                for segment in conditioned {
                    self.add_strip((column, last), &segment, height, spatial, sum)?;
                }
            }
        }
        Some(())
    }

    fn add_strip(
        &mut self,
        (column, last): (usize, usize),
        piece: &Piece,
        height: Line,
        spatial: bool,
        sum: &mut LoopSum<N>,
    ) -> Option<()> {
        let u = &self.us[column];
        let scale = self.scale;
        let surface = self.surface;
        let trace = |t: f64| {
            let ([x, y, h], dx) = piece.sample(t);
            (x, y / height.at(x, 1.), h, dx)
        };
        let order = (2 * (piece.0.len() - 1)).max(10);
        for (j, v) in self.vs[..=last].iter().enumerate() {
            let (origin, cell) = local_cell(surface, u.index, v.index)?;
            let mut eval = SurfaceEvaluation::for_integral(&cell, true);
            // Below the crossing cell the primitive is independent of
            // the boundary height. Its integral only needs the two end
            // abscissae, even if the boundary doubles back.
            let full = j < last;
            if !full && spatial {
                let chart = self.grid.projection?;
                let base = surface.control_points[0][0];
                // The lifted curve and spatial edge must agree on
                // every piece, including both sides of a turn.
                let degree = (piece.0.len() - 1) * (cell.degree_u + cell.degree_v + 1);
                for k in 0..=degree {
                    spend_work()?;
                    // Chebyshev extrema bound amplification between tests
                    // of the degree-bounded polynomial after denominators
                    // have been cleared.
                    let t = 0.5 * (1. - (std::f64::consts::PI * k as f64 / degree as f64).cos());
                    let (a, b, h, _) = trace(t);
                    let pt = geom::add(geom::sub(origin, base), eval.value_and_partials(a, b).0);
                    if self.grid.columns.is_none()
                        && self.grid.plane.is_none()
                        && ((geom::dot(pt, chart.x) - (u.start + a * (u.end - u.start))).abs()
                            > 2e-11
                            || (geom::dot(pt, chart.y) - (v.start + b * (v.end - v.start))).abs()
                                > 2e-11)
                    {
                        return None;
                    }
                    if !h.is_finite()
                        || !pt.iter().all(|v| v.is_finite())
                        || (geom::dot(pt, chart.normal) - h).abs() > 2e-11 * scale
                    {
                        return None;
                    }
                }
            }
            let (a, b) = (piece.first()[0], piece.last()[0]);
            let width = if full {
                (b - a).abs()
            } else {
                piece
                    .0
                    .windows(2)
                    .map(|w| (point(w[1])[0] - point(w[0])[0]).abs())
                    .sum::<f64>()
            };
            if width == 0. {
                continue;
            }
            let path = |t: f64| {
                if full {
                    (a + t * (b - a), 1., b - a)
                } else {
                    let (u, v, _, du) = trace(t);
                    (u, v, du)
                }
            };
            let mut sample = |t, r| {
                spend_work()?;
                #[cfg(test)]
                INTEGRAND_EVALUATIONS.with(|n| n.set(n.get() + 1));
                let (x, h, dx) = path(t);
                if !(-2e-10..=1. + 2e-10).contains(&x) || !(-2e-10..=1. + 2e-10).contains(&h) {
                    return None;
                }
                let (pt, du, dv) =
                    eval.value_and_partials(u.offset + u.scale * x, v.offset + v.scale * r * h);
                let du = geom::scale(du, u.scale);
                let dv = geom::scale(dv, v.scale);
                let (du, dv) = if self.grid.transpose {
                    (dv, du)
                } else {
                    (du, dv)
                };
                let value = (self.f)(geom::add(pt, origin), du, dv);
                Some((
                    value.map(|z| -dx * h * z),
                    width * h * geom::norm(geom::cross(du, dv)),
                ))
            };
            let n = order.max(2 * cell.degree_u.max(cell.degree_v));
            let (value, residual, size) = refine(
                &mut sample,
                [0., 0., 1., 1.],
                None,
                n,
                0,
                &mut self.work,
                scale * scale,
            )?;
            self.error += residual;
            self.swept_area += size;
            for (k, component) in value.into_iter().enumerate() {
                let term = component - sum.correction[k];
                let next = sum.total[k] + term;
                sum.correction[k] = (next - sum.total[k]) - term;
                sum.total[k] = next;
            }
            for &(t, w) in nodes(n) {
                let (_, h, dx) = path(0.5 * (t + 1.));
                sum.sweep -= 0.5 * w * dx * h * (u.end - u.start) * (v.end - v.start);
            }
        }

        Some(())
    }
}
