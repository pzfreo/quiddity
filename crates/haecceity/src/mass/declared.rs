//! STEP selects the master representation per edge. Each usable selection keeps its
//! own parameter interval. The 3D edge and a pcurve need not use the same parameter.
use super::*;
use crate::brep::{RawCurve2d, TrimCarrier};
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};
mod deviation;
mod intersections;
pub(crate) use deviation::{BoundaryPolicy, EdgeDeviations};
pub(crate) use intersections::TrimCrossings;
mod parameters;
use parameters::Axis;

#[derive(Clone, Debug)]
pub(crate) struct ParamCurve {
    source: Arc<Curve>,
    axes: [Axis; 2],
    transfer: Option<Box<Transfer>>,
}

/// A selected pcurve in one pair of parameter units. Incident faces can
/// share its immutable geometry and lazily built inversion table.
#[derive(Debug)]
pub(crate) struct SelectedCurve {
    scales: [u64; 2],
    source: Option<Arc<Curve>>,
}

/// Share only identical immutable NURBS operands within one part. The key
/// includes every stored scalar bit and the parameter units; topological
/// identities, intervals, carriers, transfers and samples remain per edge.
#[derive(Debug, Default)]
pub(crate) struct SelectedCurvePool(
    std::sync::Mutex<std::collections::HashMap<Vec<u64>, Arc<Curve>>>,
);

impl SelectedCurvePool {
    fn intern(&self, source: Arc<Curve>, scales: [u64; 2]) -> Arc<Curve> {
        let Curve::Nurbs(curve) = &*source else {
            return source;
        };
        let n = curve.control_points().len();
        let mut key = Vec::with_capacity(6 + 5 * n + curve.degree());
        key.extend(scales);
        key.extend([
            curve.degree() as u64,
            n as u64,
            u64::from(curve.is_closed()),
        ]);
        key.extend(curve.control_points().iter().flatten().map(|x| x.to_bits()));
        key.extend(curve.weights().iter().map(|x| x.to_bits()));
        key.extend(curve.knots().iter().map(|x| x.to_bits()));
        let Ok(mut curves) = self.0.lock() else {
            return source;
        };
        curves.entry(key).or_insert(source).clone()
    }
}

#[derive(Clone, Debug)]
struct Transfer {
    carrier: Arc<Surface>,
    face: Arc<Surface>,
    carrier_spans: (f64, f64),
    face_spans: (f64, f64),
    face_collapsed: (Option<f64>, Option<f64>),
    placement: crate::step::Placement,
}

impl Transfer {
    fn face_uv_near(&self, point: V3, hint: Option<(f64, f64)>) -> Option<(f64, f64)> {
        self.face_uv_with(point, hint, None)
    }

    fn face_uv_with(
        &self,
        point: V3,
        hint: Option<(f64, f64)>,
        inverse: Option<&super::SurfaceInversion<'_>>,
    ) -> Option<(f64, f64)> {
        let uv = match inverse {
            Some(inverse) => inverse.foot(self.face_spans, point, hint),
            None => foot(&self.face, self.face_spans, point, hint, None),
        }?;
        if self.face_collapsed.0 == Some(uv.0) || self.face_collapsed.1 == Some(uv.1) {
            // The inverse can land on a side whose tangent vanishes even for
            // an interior point. Compare the physical distances before using
            // that singular parameter for the transferred point or tangent.
            let residual = geom::dist(self.face.value(uv.0, uv.1), point);
            if residual > geom::COORD_FLOOR
                && let Some(q) = match inverse {
                    Some(inverse) => inverse.beside(point, self.face_collapsed),
                    None => crate::uv::beside_collapsed(&self.face, point, self.face_collapsed),
                }
                && geom::dist(self.face.value(q.0, q.1), point) < residual
            {
                return Some(q);
            }
        }
        Some(uv)
    }
}

/// The bounded evaluator clamps its inputs. A trim outside a carrier's native
/// patch has no point or tangent there. Crossing a genuinely closed seam is
/// different and is handled by wrapping before checking the domain.
fn on_carrier(surface: &Surface, spans: (f64, f64), q: V3) -> Option<(f64, f64)> {
    carrier_uv(surface, spans, q, || Some(()))
}

fn carrier_uv(
    surface: &Surface,
    spans: (f64, f64),
    q: V3,
    spend: impl Fn() -> Option<()>,
) -> Option<(f64, f64)> {
    if !q[0].is_finite() || !q[1].is_finite() {
        return None;
    }
    let (u, v) = wrap_closed(surface, spans, (q[0], q[1]));
    if let Surface::Freeform { surface, .. } = surface {
        let (u0, u1, v0, v1) = surface.domain();
        let (uc, vc) = (u.clamp(u0, u1), v.clamp(v0, v1));
        if (uc, vc) != (u, v) {
            // STEP can round a pcurve endpoint just beyond a finite knot.
            // Use the inverse's boundary precision over each parameter range
            // and bound the displacement in millimetres on this surface.
            let near = |x: f64, edge: f64, lo: f64, hi: f64| {
                let precision =
                    (1e-12 * (hi - lo)).max(64. * f64::EPSILON * lo.abs().max(hi.abs()));
                // Expand the knot before comparing rounded STEP coordinates.
                // At u = 1, the decimal 1.000000000001 rounds to 1. + 1e-12.
                // Subtracting 1 from that value first puts it outside the band.
                (edge - precision..=edge + precision).contains(&x)
            };
            if !near(u, uc, u0, u1) || !near(v, vc, v0, v1) {
                return None;
            }
            spend()?;
            let (_, su, sv) = surface.value_and_partials(uc, vc);
            let distance = (u - uc).abs() * geom::norm(su) + (v - vc).abs() * geom::norm(sv);
            if !distance.is_finite() || distance > geom::COORD_FLOOR {
                return None;
            }
        }
        return Some((uc, vc));
    }
    Some((u, v))
}

impl ParamCurve {
    fn carrier_uv(&self, t: f64) -> V3 {
        let p = self.source.value(t);
        [self.axes[0].at(p[0]).0, self.axes[1].at(p[1]).0, 0.]
    }
    fn lifted(&self, t: f64, tr: &Transfer) -> Option<((f64, f64), V3)> {
        let uv = on_carrier(&tr.carrier, tr.carrier_spans, self.carrier_uv(t))?;
        Some((uv, tr.carrier.value(uv.0, uv.1)))
    }
    pub(crate) fn value(&self, t: f64) -> V3 {
        self.value_near(t, None)
    }

    fn value_near(&self, t: f64, hint: Option<(f64, f64)>) -> V3 {
        if let Some(tr) = &self.transfer {
            self.lifted(t, tr)
                .and_then(|(_, p)| tr.face_uv_near(p, hint))
                .map_or([f64::NAN; 3], |(u, v)| [u, v, 0.])
        } else {
            self.carrier_uv(t)
        }
    }
    /// Evaluate the point and tangent from the same inverse on the receiving face.
    pub(crate) fn value_and_derivative(&self, t: f64) -> (V3, V3) {
        let p = self.source.value(t);
        let d = self.source.derivative(t);
        let (u, du) = self.axes[0].at(p[0]);
        let (v, dv) = self.axes[1].at(p[1]);
        let velocity = [du * d[0], dv * d[1], 0.];
        let Some(tr) = &self.transfer else {
            return ([u, v, 0.], velocity);
        };
        let Some((u, v)) = on_carrier(&tr.carrier, tr.carrier_spans, [u, v, 0.]) else {
            return ([f64::NAN; 3], [f64::NAN; 3]);
        };
        let xyz = tr.carrier.value(u, v);
        let (su, sv) = tr.carrier.partials(u, v);
        let tangent = geom::add(geom::scale(su, velocity[0]), geom::scale(sv, velocity[1]));
        let Some((u, v)) = tr.face_uv_near(xyz, None) else {
            return ([f64::NAN; 3], [f64::NAN; 3]);
        };
        let (du, dv) = uv_velocity(&tr.face, tr.face_spans, u, v, xyz, tangent);
        ([u, v, 0.], [du, dv, 0.])
    }
    fn parameter(&self, q: V3) -> f64 {
        let q = if let Some(tr) = &self.transfer {
            let (u, v) = wrap_closed(&tr.face, tr.face_spans, (q[0], q[1]));
            let p = tr.face.value(u, v);
            let Some((u, v)) = foot(&tr.carrier, tr.carrier_spans, p, None, None) else {
                return f64::NAN;
            };
            [u, v, 0.]
        } else {
            q
        };
        self.source
            .parameter([self.axes[0].inverse(q[0]), self.axes[1].inverse(q[1]), 0.])
    }
}

#[derive(Debug)]
pub(crate) struct EdgeTrim {
    pub(crate) curve: ParamCurve,
    spans: (f64, f64),
    pub(crate) interval: (f64, f64),
    mesh: bool,
    uniform_mesh_stations: bool,
    witnesses: Vec<ParamCurve>,
    samples: OnceLock<Option<TrimSamples>>,
    nodes: OnceLock<Option<Vec<f64>>>,
    length: OnceLock<Option<f64>>,
}

#[derive(Clone, Debug)]
pub(crate) struct TrimSamples {
    pub(crate) ts: Vec<f64>,
    pub(crate) points: Vec<V3>,
    pub(crate) native_uv: Option<Vec<(f64, f64)>>,
}

#[derive(Debug, Default)]
pub(crate) struct DeclaredBoundary {
    stalled: bool,
    pub(crate) edges: BTreeMap<usize, EdgeTrim>,
    /// The two uses of each seam edge, on opposite sides of the domain.
    seams: BTreeMap<(usize, bool), EdgeTrim>,
    /// A seam's two uses could not be told apart, so no walk that keeps the
    /// periods may use these pcurves. Projecting the 3D edges instead is no
    /// safe way out: without any refusal it is 1e-3 to 75% off on some tubes
    /// and strips around a micrometre wide.
    pub(super) seam_unread: bool,
    pub(crate) loops: OnceLock<Option<Vec<UvLoop>>>,
    pub(crate) domain: OnceLock<Option<crate::uv::FaceDomain>>,
}

impl EdgeTrim {
    /// The selected curve before inversion on the receiving face.
    pub(super) fn transferred_spline(&self) -> Option<(&Surface, &crate::nurbs::NurbsCurve)> {
        let tr = self.curve.transfer.as_ref()?;
        let Curve::Nurbs(c) = self.curve.source.as_ref() else {
            return None;
        };
        (self.curve.axes == [Axis::ID; 2] && self.witnesses.is_empty()).then_some((&tr.carrier, c))
    }

    pub(super) fn native_curve(&self) -> Option<&Curve> {
        (self.curve.transfer.is_none()
            && self.curve.axes == [Axis::ID; 2]
            && self.witnesses.is_empty())
        .then_some(&self.curve.source)
    }

    /// A direct line which traverses one full u period at constant v.
    pub(super) fn full_u_latitude(&self, near: f64) -> Option<f64> {
        if self.curve.transfer.is_some()
            || !matches!(self.curve.source.as_ref(), Curve::Line { .. })
        {
            return None;
        }
        let (a, b) = self.interval;
        let [u0, v0, _] = self.curve.value(a);
        let [u1, v1, _] = self.curve.value(b);
        ((v1 - v0).abs() <= 128.0 * f64::EPSILON * v0.abs().max(1.0)
            && ((u1 - u0).abs() - std::f64::consts::TAU).abs() <= 1e-9)
            .then(|| geom::nearest_turn(v0, near))
    }

    pub(super) fn length(&self, surface: &Surface) -> Option<f64> {
        *self.length.get_or_init(|| {
            let nodes = self.nodes()?;
            let mut panel = |(), a, b, _| {
                let rule = kronrod((), a, b, |(), t| {
                    let (p, d) = self.checked_uv_and_derivative(surface, t)?;
                    let (u, v) = wrap_closed(surface, self.spans, (p[0], p[1]));
                    let (su, sv) = surface.partials(u, v);
                    let speed = geom::norm(geom::add(geom::scale(su, d[0]), geom::scale(sv, d[1])));
                    speed.is_finite().then_some([speed])
                })?;
                Some((rule, None))
            };
            let ([length], excess, _, ()) =
                adaptive(nodes, (), Some(geom::COORD_FLOOR), true, &mut panel)?;
            (excess <= geom::COORD_FLOOR).then_some(length.abs())
        })
    }

    /// A bound on the lifted curve's second derivative and on evaluation
    /// rounding over this interval. The interpolation error at a midpoint is
    /// at most M * (b - a)^2 / 8. Only analytic carriers and affine parameter
    /// axes are covered; unresolved or poorly scaled inputs keep the checks.
    fn midpoint_bound(
        curve: &ParamCurve,
        surface: &Surface,
        interval: (f64, f64),
    ) -> Option<(f64, f64)> {
        let bounded = |x: f64| x.is_finite() && x.abs() < 1e50;
        let frame_ok = |f: &geom::Frame| {
            f.origin
                .iter()
                .chain(&f.x)
                .chain(&f.y)
                .chain(&f.z)
                .all(|&x| bounded(x))
        };
        if !bounded(interval.0) || !bounded(interval.1) {
            return None;
        }
        let t = interval.0.abs().max(interval.1.abs());
        let (position, first, second) = match &*curve.source {
            Curve::Line { origin, dir } if origin.iter().chain(dir).all(|&x| bounded(x)) => (
                [0, 1].map(|k| origin[k].abs() + dir[k].abs() * t),
                [dir[0].abs(), dir[1].abs()],
                [0.; 2],
            ),
            Curve::Circle { frame, radius } if frame_ok(frame) && bounded(*radius) => {
                let extent = [0, 1].map(|k| (frame.x[k].abs() + frame.y[k].abs()) * radius.abs());
                (
                    [0, 1].map(|k| frame.origin[k].abs() + extent[k]),
                    extent,
                    extent,
                )
            }
            Curve::Ellipse {
                frame,
                major,
                minor,
            } if frame_ok(frame) && bounded(*major) && bounded(*minor) => {
                let extent =
                    [0, 1].map(|k| frame.x[k].abs() * major.abs() + frame.y[k].abs() * minor.abs());
                (
                    [0, 1].map(|k| frame.origin[k].abs() + extent[k]),
                    extent,
                    extent,
                )
            }
            _ => return None,
        };
        let (mut uv, mut d, mut dd) = ([0.; 2], [0.; 2], [0.; 2]);
        let mut scales = [0.; 2];
        for k in 0..2 {
            let Axis::Linear { scale, offset } = curve.axes[k] else {
                return None;
            };
            if !bounded(scale) || !bounded(offset) {
                return None;
            }
            scales[k] = scale;
            uv[k] = position[k] * scale.abs() + offset.abs();
            d[k] = first[k] * scale.abs();
            dd[k] = second[k] * scale.abs();
        }
        let carrier = curve.transfer.as_ref().map_or(surface, |tr| &tr.carrier);
        let (frame, local, partials) = match carrier {
            Surface::Plane { frame } => (frame, [uv[0], uv[1], 0.], [1., 1., 0., 0., 0.]),
            Surface::Cylinder { frame, radius } if bounded(*radius) => {
                let r = radius.abs();
                (frame, [r, r, uv[1]], [r, 1., r, 0., 0.])
            }
            Surface::Cone {
                frame,
                radius,
                semi_angle,
            } if bounded(*radius) && bounded(*semi_angle) => {
                let r = radius.abs() + uv[1];
                (frame, [r, r, uv[1]], [r, 1., r, 1., 0.])
            }
            Surface::Sphere { frame, radius } if bounded(*radius) => {
                let r = radius.abs();
                (frame, [r; 3], [r; 5])
            }
            Surface::Torus {
                frame,
                major,
                minor,
            } if bounded(*major) && bounded(*minor) => {
                let r = major.abs() + minor.abs();
                let m = minor.abs();
                (frame, [r, r, m], [r, m, r, m, m])
            }
            _ => return None,
        };
        if !frame_ok(frame) || !uv.iter().chain(&d).chain(&dd).all(|&x| bounded(x)) {
            return None;
        }
        // The sum of all frame-axis magnitudes bounds every local partial,
        // including distorted frames. Absolute intermediate sums retain large
        // placement and cancellation costs in the rounding allowance.
        let axes: f64 = frame
            .x
            .iter()
            .chain(&frame.y)
            .chain(&frame.z)
            .map(|x| x.abs())
            .sum();
        let world: f64 = (0..3)
            .map(|k| {
                frame.origin[k].abs()
                    + frame.x[k].abs() * local[0]
                    + frame.y[k].abs() * local[1]
                    + frame.z[k].abs() * local[2]
            })
            .sum();
        let [fu, fv, fuu, fuv, fvv] = partials.map(|p| p * axes);
        let speed = fu * d[0] + fv * d[1];
        let mut curvature = 2.
            * (fuu * d[0] * d[0]
                + 2. * fuv * d[0] * d[1]
                + fvv * d[1] * d[1]
                + fu * dd[0]
                + fv * dd[1]);
        let rounding =
            4096. * f64::EPSILON * (1. + world + fu * uv[0] + fv * uv[1] + speed * (1. + t));
        if !bounded(world) || !bounded(curvature) || !bounded(rounding) {
            return None;
        }
        // For a harmonic path, the largest eigenvalue of the two-vector
        // Gram matrix bounds |A cos(t) + B sin(t)|^2. Its largest absolute
        // row sum avoids an eigensolve and is exact for an orthogonal circle.
        let harmonic = |a, b| (geom::dot(a, a).max(geom::dot(b, b)) + geom::dot(a, b).abs()).sqrt();
        let tight = match (carrier, &*curve.source) {
            (Surface::Cylinder { frame, radius }, Curve::Line { .. }) => {
                Some(radius.abs() * d[0] * d[0] * harmonic(frame.x, frame.y))
            }
            (Surface::Plane { frame }, source) => {
                let conic = match source {
                    Curve::Circle { frame, radius } => Some((frame, *radius, *radius)),
                    Curve::Ellipse {
                        frame,
                        major,
                        minor,
                    } => Some((frame, *major, *minor)),
                    _ => None,
                };
                conic.map(|(source, major, minor)| {
                    let lift = |p: V3, radius| {
                        geom::add(
                            geom::scale(frame.x, p[0] * radius * scales[0]),
                            geom::scale(frame.y, p[1] * radius * scales[1]),
                        )
                    };
                    harmonic(lift(source.x, major), lift(source.y, minor))
                })
            }
            _ => None,
        };
        if let Some(tight) = tight.filter(|&m| bounded(m)) {
            curvature = curvature.min(tight + 4096. * f64::EPSILON * curvature);
        }
        Some((curvature, rounding))
    }

    /// Whether the selected spatial curve is affine in its own parameter.
    /// A straight pcurve on a curved carrier is not generally a spatial line.
    fn affine_spatial_size(
        curve: &ParamCurve,
        surface: &Surface,
        interval: (f64, f64),
    ) -> Option<f64> {
        let Curve::Line { origin, dir } = &*curve.source else {
            return None;
        };
        if !origin.iter().chain(dir).all(|x| x.is_finite())
            || !curve.axes.iter().all(|axis| {
                matches!(axis,
                Axis::Linear { scale, offset } if scale.is_finite() && offset.is_finite())
            })
        {
            return None;
        }
        let carrier = curve.transfer.as_ref().map_or(surface, |tr| &tr.carrier);
        let t = interval.0.abs().max(interval.1.abs());
        let mut uv = [0.; 2];
        for k in 0..2 {
            let Axis::Linear { scale, offset } = curve.axes[k] else {
                return None;
            };
            uv[k] = (origin[k].abs() + dir[k].abs() * t) * scale.abs() + offset.abs();
        }
        let (frame, local) = match carrier {
            Surface::Plane { frame } => (frame, [uv[0], uv[1], 0.]),
            Surface::Cylinder { frame, radius } if dir[0] == 0. => {
                (frame, [radius.abs(), radius.abs(), uv[1]])
            }
            Surface::Cone {
                frame,
                radius,
                semi_angle,
            } if dir[0] == 0. && semi_angle.is_finite() => {
                let rho = radius.abs() + uv[1];
                (frame, [rho, rho, uv[1]])
            }
            _ => return None,
        };
        // Bound intermediate sums as well as final coordinates: cancellation
        // at a large placement must not hide a large evaluation error.
        let bounds = std::array::from_fn::<_, 3, _>(|k| {
            frame.origin[k].abs()
                + frame.x[k].abs() * local[0]
                + frame.y[k].abs() * local[1]
                + frame.z[k].abs() * local[2]
        });
        (bounds.iter().chain(&uv).all(|x| x.is_finite()))
            .then(|| bounds.into_iter().fold(1_f64, f64::max))
    }

    /// Whether the two ends lie apart in a direction in which the carrier closes.
    pub(super) fn goes_round(&self) -> bool {
        let (p, q) = (
            self.curve.value(self.interval.0),
            self.curve.value(self.interval.1),
        );
        (p[0] - q[0]).abs() > 1e-9 * self.spans.0 || (p[1] - q[1]).abs() > 1e-9 * self.spans.1
    }

    /// A straight pcurve has no end of its own, so an angle that rounds to
    /// just under a turn at its start puts a whole rim one turn past the
    /// carrier's domain. Move such a line back by whole turns.
    fn shift_into_domain(&mut self, surface: &Surface) {
        let (Some(Curve::Line { origin, dir }), Some(s)) = (self.native_curve(), surface.chart())
        else {
            return;
        };
        let (u0, u1, v0, v1) = s.domain();
        let middle = self.curve.value(self.interval.0.midpoint(self.interval.1));
        let mut moved = *origin;
        for (k, lo, hi, span) in [(0, u0, u1, self.spans.0), (1, v0, v1, self.spans.1)] {
            let beyond = (middle[k] - middle[k].clamp(lo, hi)) / span;
            // A line along the seam can lie a rounding error outside.
            if beyond.abs() > 1e-9 {
                moved[k] -= span * beyond.signum() * beyond.abs().ceil();
            }
        }
        if moved != *origin {
            self.curve.source = Arc::new(Curve::Line {
                origin: moved,
                dir: *dir,
            });
        }
    }

    pub(crate) fn is_transferred(&self) -> bool {
        self.curve.transfer.is_some()
    }

    pub(crate) fn point(&self, s: &Surface, t: f64) -> V3 {
        if let Some(tr) = &self.curve.transfer {
            return self.curve.lifted(t, tr).map_or([f64::NAN; 3], |(_, p)| {
                if tr.placement == crate::step::IDENTITY {
                    p
                } else {
                    tr.placement
                        .map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3])
                }
            });
        }
        let (u, v) = self.surface_uv(s, t);
        s.value(u, v)
    }

    pub(crate) fn samples(&self, s: &Surface, edge: &crate::brep::Edge) -> Option<&TrimSamples> {
        self.samples
            .get_or_init(|| self.sample(s, edge, crate::sampling::CHORD_TOLERANCE))
            .as_ref()
    }

    pub(crate) fn mesh_samples(
        &self,
        s: &Surface,
        edge: &crate::brep::Edge,
        deflection: f64,
    ) -> Option<std::borrow::Cow<'_, TrimSamples>> {
        use std::borrow::Cow;
        let tolerance = (0.5 * deflection).min(crate::sampling::CHORD_TOLERANCE);
        if tolerance < crate::sampling::CHORD_TOLERANCE {
            self.sample(s, edge, tolerance).map(Cow::Owned)
        } else {
            self.samples(s, edge).map(Cow::Borrowed)
        }
    }

    fn sample(&self, s: &Surface, edge: &crate::brep::Edge, tolerance: f64) -> Option<TrimSamples> {
        if self.mesh
            && !self.uniform_mesh_stations
            && let Some(size) = Self::affine_spatial_size(&self.curve, s, self.interval)
        {
            let (a, b) = self.interval;
            let ends = [self.point(s, a), self.point(s, b)];
            // The exact lifted line stays in the convex hull of its ends.
            // A small offset at the shared vertices can dominate a thin
            // face's area. Keep interior samples when pinning moves an end.
            let margin = 0.25 * tolerance;
            if 256. * f64::EPSILON * size < margin && ends == [edge.start, edge.end] {
                return Some(TrimSamples {
                    ts: vec![a, b],
                    points: vec![edge.start, edge.end],
                    native_uv: (!self.is_transferred())
                        .then(|| vec![self.surface_uv(s, a), self.surface_uv(s, b)]),
                });
            }
        }
        let native_nodes;
        let nodes = if self.mesh && !self.is_transferred() && matches!(s, Surface::Freeform { .. })
        {
            native_nodes = self.compute_nodes(Some((s, self.spans)))?;
            native_nodes.as_slice()
        } else {
            self.nodes()?
        };
        let stations;
        let (ts, breaks): (&[f64], &[f64]) = if self.uniform_mesh_stations {
            let (a, b) = self.interval;
            stations = cuts(a, b, 256, &[])?;
            (&stations, nodes)
        } else {
            (nodes, &[])
        };
        let native = self.mesh && !self.is_transferred();
        let surface_value = super::SurfaceValue::new(s, self.mesh);
        let eval = |t| {
            if native {
                let uv = self.surface_uv(s, t);
                (surface_value.value(uv.0, uv.1), uv)
            } else {
                (self.point(s, t), (f64::NAN, f64::NAN))
            }
        };
        let mut samples = TrimSamples {
            ts: Vec::with_capacity(ts.len()),
            points: Vec::with_capacity(ts.len()),
            native_uv: native.then(|| Vec::with_capacity(ts.len())),
        };
        samples.ts.push(*ts.first()?);
        samples.points.push(edge.start);
        if let Some(uvs) = &mut samples.native_uv {
            uvs.push(self.surface_uv(s, ts[0]));
        }
        let mut stack = Vec::with_capacity(1);
        let mut previous = eval(ts[0]);
        let bound = (self.mesh && breaks.is_empty())
            .then(|| Self::midpoint_bound(&self.curve, s, self.interval))
            .flatten();
        for w in ts.windows(2) {
            // Only midpoint splits halve the parameter width. When a knot
            // witness can move the split, check the actual child spans.
            let mut depth_limit = 14;
            if let Some((curvature, rounding)) = bound
                && rounding < 0.99 * tolerance
            {
                depth_limit = 0;
                let mut width = (w[1] - w[0]).abs();
                let padding = 16. * f64::EPSILON * (w[0].abs() + w[1].abs());
                while depth_limit < 14 {
                    let padded = width + padding;
                    if curvature * padded * padded / 8. + rounding < 0.99 * tolerance {
                        break;
                    }
                    depth_limit += 1;
                    width *= 0.5;
                }
            }
            let next = eval(w[1]);
            stack.push((w[0], previous, w[1], next, 0));
            previous = next;
            while let Some((a, p, b, q, depth)) = stack.pop() {
                if samples.points.len() >= MAX_PANELS {
                    return None;
                }
                let t = 0.5 * (a + b);
                let split = if depth < depth_limit {
                    let m = eval(t);
                    if geom::dist(m.0, geom::scale(geom::add(p.0, q.0), 0.5)) > tolerance {
                        Some((t, m))
                    } else {
                        // A spline excursion can lie between a station and its midpoint.
                        knot_witness(breaks, a, b, |u| {
                            let v = eval(u);
                            (crate::mesh::segment_distance(v.0, p.0, q.0) > tolerance)
                                .then_some((u, v))
                        })
                    }
                } else {
                    None
                };
                if let Some((t, m)) = split {
                    stack.push((t, m, b, q, depth + 1));
                    stack.push((a, p, t, m, depth + 1));
                } else {
                    samples.ts.push(b);
                    samples.points.push(q.0);
                    if let Some(uvs) = &mut samples.native_uv {
                        uvs.push(q.1);
                    }
                }
            }
        }
        *samples.points.last_mut()? = edge.end;
        Some(samples)
    }

    pub(crate) fn surface_uv(&self, s: &Surface, t: f64) -> (f64, f64) {
        let p = self.curve.value(t);
        wrap_closed(s, self.spans, (p[0], p[1]))
    }
    pub(super) fn checked_uv_and_derivative(&self, s: &Surface, t: f64) -> Option<(V3, V3)> {
        let (p, d) = self.curve.value_and_derivative(t);
        on_carrier(s, self.spans, p)?;
        Some((p, d))
    }
    pub(crate) fn nodes(&self) -> Option<&[f64]> {
        self.nodes
            .get_or_init(|| {
                self.compute_nodes(
                    self.curve
                        .transfer
                        .as_ref()
                        .map(|tr| (&*tr.carrier, tr.carrier_spans)),
                )
            })
            .as_deref()
    }

    fn compute_nodes(&self, carrier: Option<(&Surface, (f64, f64))>) -> Option<Vec<f64>> {
        let (a, b) = self.interval;
        let breaks = match &*self.curve.source {
            Curve::Nurbs(c) => knots_on_interval(c.breaks(), self.curve.source.period(), a, b)?,
            _ => Vec::new(),
        };
        let mut ts = cuts(a, b, 16, &breaks)?;
        // A foreign spline's partials can jump at a knot even when this
        // pcurve and the receiving face are smooth. Split the path there
        // before budgeting the higher-moment integrals on the receiving face.
        if let Some((Surface::Freeform { surface, .. }, spans)) = carrier {
            let spans = [spans.0, spans.1];
            let knots = [
                crate::nurbs::breaks(&surface.knots_u, surface.degree_u),
                crate::nurbs::breaks(&surface.knots_v, surface.degree_v),
            ];
            let grid = ts.clone();
            for w in grid.windows(2) {
                let from = self.curve.carrier_uv(w[0]);
                let to = self.curve.carrier_uv(w[1]);
                for axis in 0..2 {
                    let (lo, hi) = (from[axis].min(to[axis]), from[axis].max(to[axis]));
                    if hi <= lo {
                        continue;
                    }
                    for &knot in &knots[axis] {
                        let span = spans[axis];
                        let mut crossing = if span.is_finite() {
                            knot + ((lo - knot) / span).ceil() * span
                        } else {
                            knot
                        };
                        while crossing < hi {
                            if crossing > lo {
                                let (mut left, mut right) = (w[0], w[1]);
                                for _ in 0..52 {
                                    let mid = 0.5 * (left + right);
                                    if (self.curve.carrier_uv(mid)[axis] < crossing)
                                        == (from[axis] < crossing)
                                    {
                                        left = mid;
                                    } else {
                                        right = mid;
                                    }
                                }
                                ts.push(0.5 * (left + right));
                                if ts.len() >= MAX_PANELS {
                                    return None;
                                }
                            }
                            if !span.is_finite() {
                                break;
                            }
                            let next = crossing + span;
                            if next <= crossing {
                                return None;
                            }
                            crossing = next;
                        }
                    }
                }
            }
            ts.sort_by(|x, y| {
                if a <= b {
                    x.total_cmp(y)
                } else {
                    y.total_cmp(x)
                }
            });
            ts.dedup();
        }
        Some(ts)
    }
}

/// Inspect each interior knot and the midpoint of each piece it separates, in parameter order.
fn knot_witness<T>(
    breaks: &[f64],
    a: f64,
    b: f64,
    mut check: impl FnMut(f64) -> Option<T>,
) -> Option<T> {
    if breaks.is_empty() || a == b {
        return None;
    }
    let start = breaks.partition_point(|&k| if a < b { k <= a } else { k >= a });
    let end = breaks.partition_point(|&k| if a < b { k < b } else { k > b });
    let inside = &breaks[start..end];
    if inside.is_empty() {
        return None;
    }
    let mut last = a;
    for &k in inside {
        if let Some(hit) = check(last.midpoint(k)).or_else(|| check(k)) {
            return Some(hit);
        }
        last = k;
    }
    check(last.midpoint(b))
}

impl DeclaredBoundary {
    /// The trim of one use of an edge. Walks that don't unwrap periods need
    /// this one; the others can take either side of a seam from `edges`.
    pub(super) fn of_use(&self, edge: usize, forward: bool) -> Option<&EdgeTrim> {
        self.seams
            .get(&(edge, forward))
            .or_else(|| self.edges.get(&edge))
    }

    /// Keep the source-frame intervals and UV transfer. Caller-space samples and loops
    /// are rebuilt on demand.
    fn placed(&self, placement: &crate::step::Placement) -> Self {
        let place = |trim: &EdgeTrim| {
            let mut curve = trim.curve.clone();
            if let Some(transfer) = &mut curve.transfer {
                transfer.placement = crate::step::compose(placement, &transfer.placement);
            }
            EdgeTrim {
                curve,
                spans: trim.spans,
                interval: trim.interval,
                samples: OnceLock::new(),
                mesh: trim.mesh,
                uniform_mesh_stations: trim.uniform_mesh_stations,
                witnesses: Vec::new(),
                nodes: trim.nodes.clone(),
                length: trim.length.clone(),
            }
        };
        Self {
            edges: self.edges.iter().map(|(&e, t)| (e, place(t))).collect(),
            seams: self.seams.iter().map(|(&u, t)| (u, place(t))).collect(),
            stalled: self.stalled,
            seam_unread: self.seam_unread,
            ..DeclaredBoundary::default()
        }
    }
}

impl Part {
    pub(crate) fn carry_declared_boundary(
        &self,
        face: usize,
        to: &crate::brep::FaceCache,
        placement: &crate::step::Placement,
    ) {
        if let Some(boundary) = self.cache[face].declared.get() {
            to.declared
                .get_or_init(|| boundary.as_ref().map(|b| Box::new(b.placed(placement))));
        }
    }

    /// A local scale for the integration error budget, independent of the selected trim.
    pub(super) fn trim_reference_length(&self, face: usize) -> f64 {
        let mut bounds = geom::Bounds::empty();
        for lp in &self.faces[face].loops {
            for &(e, _) in &lp.edges {
                for &p in &self.edges[e].samples {
                    bounds.add(p);
                }
            }
            if let Some(p) = lp.vertex {
                bounds.add(p);
            }
        }
        bounds.diagonal()
    }

    pub(crate) fn declared_boundary(&self, face: usize) -> Option<&DeclaredBoundary> {
        self.boundary_in_file_frame(face, false)
    }

    pub(crate) fn mesh_declared_boundary(&self, face: usize) -> Option<&DeclaredBoundary> {
        self.boundary_in_file_frame(face, true)
    }

    fn boundary_in_file_frame(&self, face: usize, mesh: bool) -> Option<&DeclaredBoundary> {
        let cache = &self.cache[face];
        let selected = if mesh {
            &cache.mesh_declared
        } else {
            &cache.declared
        };
        let boundary = selected
            .get_or_init(|| {
                // Both modes qualify in file coordinates, including near the uncertainty limit.
                let boundary = if let Some(origin) = &self.integral_origin {
                    origin
                        .source
                        .boundary_in_file_frame(face, mesh)?
                        .placed(&origin.placement)
                } else {
                    // A failed validation leaves projection to check its own feet.
                    let (trial, stalled) = track_feet(|| self.read_declared_boundary(face, mesh));
                    let mut boundary = trial?;
                    boundary.stalled = stalled;
                    boundary
                };
                Some(Box::new(boundary))
            })
            .as_deref()?;
        // The first reader may have been outside the publication's watch.
        if boundary.stalled {
            STALLED_FOOT.set(true);
        }
        Some(boundary)
    }

    /// A full circle revolved about a diameter covers the sphere twice.
    /// Inverting a meridian can switch sheets anywhere, even with zero
    /// residual. Require both local pcurves to name the same half-profile
    /// and check their semicircles against the spatial and selected curves.
    pub(super) fn meridian_sector(&self, face: usize) -> Option<([u8; 2], f64)> {
        use crate::brep::{RawProfile, SweptSource};
        use std::f64::consts::PI;

        let fc = &self.faces[face];
        let Surface::Freeform {
            kind: "REVOLUTION",
            surface: s,
        } = &fc.surface
        else {
            return None;
        };
        let SweptSource::Revolution {
            profile: RawProfile::Circle { .. },
            ..
        } = self.face_swept(face)?
        else {
            return None;
        };
        let [lp] = fc.loops.as_slice() else {
            return None;
        };
        let &[(e, forward), (other, back)] = lp.edges.as_slice() else {
            return None;
        };
        if e == other
            || forward == back
            || s.domain() != (0., 4., 0., 4.)
            || !self.loop_corroborated(face, 0)
        {
            return None;
        }
        let axes = parameters::swept_axes(self, face)?;
        let boundary = self.declared_boundary(face);
        let meridian = |e: usize| {
            let edge = &self.edges[e];
            let Curve::Circle { radius, .. } = edge.curve else {
                return None;
            };
            let mut own = self.file_pcurves(face).iter().filter(|(id, _)| *id == e);
            let (_, raw) = own.next()?;
            let Curve::Nurbs(c) = scaled_pcurve(raw, 1., 1.)? else {
                return None;
            };
            let &[a, b] = c.control_points() else {
                return None;
            };
            let u = axes[0].at(a[0]).0;
            let (start, end) = self.edge_interval(e);
            // Limit this proof to meridians at quadrant boundaries. The
            // angular STEP coordinates can be rounded in the last decimal.
            if own.next().is_some()
                || c.degree() != 1
                || a[0] != b[0]
                || !((u - u.round()).abs() <= 1e-12
                    && (0.0..=4.0).contains(&u.round())
                    && axes[1].at(a[1]).0.abs() <= 1e-12
                    && (axes[1].at(b[1]).0 - 2.).abs() <= 1e-12
                    && ((end - start).abs() - PI).abs() <= 1e-12)
            {
                return None;
            }
            let u = u.round();
            let trim = boundary.and_then(|d| d.edges.get(&e));
            if let Some(trim) = trim {
                let transfer = trim.curve.transfer.as_ref()?;
                let Curve::Line { dir, .. } = &*trim.curve.source else {
                    return None;
                };
                let (x, y) = trim.interval;
                if !matches!(&*transfer.carrier, Surface::Cylinder { .. })
                    || dir[1] != 0.
                    || (((y - x) * dir[0]).abs() - PI).abs() > 1e-12
                {
                    return None;
                }
            }
            // Endpoints and midpoint determine an oriented semicircle.
            // Both poles must be fixed by a quarter rotation.
            let near = |p, q| geom::dist(p, q) <= 1e-12 * radius;
            for v in [0., 1., 2.] {
                spend_work()?;
                let p = s.value(u, v);
                let at = |(a, b): (f64, f64)| a + (b - a) * v * 0.5;
                if !near(p, edge.curve.value(at((start, end))))
                    || (v != 1. && !near(p, s.value((u + 1.) % 4., v)))
                    || trim.is_some_and(|t| !near(p, t.point(&fc.surface, at(t.interval))))
                {
                    return None;
                }
            }
            Some(u as u8)
        };
        let (a, b) = (meridian(e)?, meridian(other)?);
        // Increasing v is anticlockwise on the right. Reject the complement
        // across the seam unless the written sense selects this interval.
        let dir = if forward == (a > b) { 1. } else { -1. };
        (a != b && a.abs_diff(b) < 4 && (dir < 0.) == fc.reversed)
            .then_some(([a.min(b), a.max(b)], dir))
    }

    /// A folded patch can give two feet with opposite normals, even
    /// with zero residual (#791). Only change sheets as a whole. Require
    /// a unique local pcurve for every edge, with its lift following the
    /// STEP master at the same parameters within file uncertainty.
    ///
    /// Any revolved circle is admitted too, whatever surface it sweeps. The
    /// case that needs it is a circle covering a zone of a sphere twice, with
    /// opposite normals. A circle's angles map exactly to the rational
    /// quadrants, so the lift is smooth across them. Hold it to the coordinate
    /// floor, however loose the file: the neighbours still integrate along
    /// the master.
    fn folded_boundary(
        &self,
        face: usize,
        master: impl Fn(usize) -> Option<ParamCurve>,
        tolerance: f64,
    ) -> Option<DeclaredBoundary> {
        use crate::brep::{RawProfile, SweptSource};

        let surface = &self.faces[face].surface;
        let Surface::Freeform { surface: s, kind } = surface else {
            return None;
        };
        let (axes, limit) = match *kind {
            // Restrict the lift comparison to a single polynomial patch.
            // Multiple cells would require cuts at their preimages too.
            "BSPLINE"
                if s.control_points.len() == s.degree_u + 1
                    && s.control_points[0].len() == s.degree_v + 1
                    && s.weights.iter().flatten().all(|&w| w == s.weights[0][0])
                    && !(s.degree_u == 1 && s.degree_v == 1) =>
            {
                ([Axis::ID; 2], tolerance)
            }
            "REVOLUTION"
                if s.domain() == (0., 4., 0., 4.)
                    && matches!(
                        self.face_swept(face),
                        Some(SweptSource::Revolution {
                            profile: RawProfile::Circle { .. },
                            ..
                        })
                    ) =>
            {
                (parameters::swept_axes(self, face)?, geom::COORD_FLOOR)
            }
            _ => return None,
        };
        let spans = self.face_closed_spans(face);
        let mut local = DeclaredBoundary::default();
        let mut opposite = false;
        for &(e, _) in self.faces[face].loops.iter().flat_map(|lp| &lp.edges) {
            let selected = master(e)?;
            let mut choices = self
                .file_pcurves(face)
                .iter()
                .filter(|(edge, _)| *edge == e);
            let (_, raw) = choices.next()?;
            if choices.next().is_some() || local.edges.contains_key(&e) {
                return None;
            }
            let curve = ParamCurve {
                source: Arc::new(scaled_pcurve(raw, 1., 1.)?),
                axes,
                transfer: None,
            };
            let trim = resolve(
                (surface, spans),
                (&self.edges[e], self.edge_interval(e)),
                curve,
                tolerance,
                false,
                Vec::new(),
            )?;
            // A master written on this face is already its local pcurve.
            let Some(transfer) = selected.transfer.as_ref() else {
                local.edges.insert(e, trim);
                continue;
            };
            let (a, b) = trim.interval;
            let mut breaks = Vec::new();
            for c in [&trim.curve.source, &selected.source] {
                if let Curve::Nurbs(n) = c.as_ref() {
                    let (lo, hi) = n.domain();
                    if a.min(b) < lo || a.max(b) > hi {
                        return None;
                    }
                    breaks.extend(n.breaks());
                }
            }
            // Match resolve's validation on every span of *both* curves.
            for w in cuts(a, b, 1, &breaks)?.windows(2) {
                for i in 0..=32 {
                    spend_work()?;
                    let t = w[0] + (w[1] - w[0]) * (i as f64 / 32.);
                    let (_, p) = selected.lifted(t, transfer)?;
                    let (u, v) = trim.surface_uv(surface, t);
                    let residual = geom::dist(p, surface.value(u, v));
                    if !residual.is_finite() || residual > limit {
                        return None;
                    }
                    if !opposite
                        && i == 16
                        && let Some((x, y)) = transfer.face_uv_near(p, None)
                        && let (Some(n), Some(m)) = (surface.normal(u, v), surface.normal(x, y))
                    {
                        opposite = geom::dot(n, m) < 0.;
                    }
                }
            }
            local.edges.insert(e, trim);
        }
        opposite.then_some(())?;
        self.loops_on(face, Some(&local))?;
        Some(local)
    }

    /// A closed spline's seam is an edge used once each way, with two pcurves a
    /// period apart, one of them the master. The file does not say which use
    /// follows which. Of the choices that leave no gap in any loop, take the
    /// one with the fewest whole turns made up at a pole, if it is the only
    /// one. `Some(None)` where there is a seam and no such choice.
    ///
    /// The face runs on across its seam, so where it is cut open there makes
    /// no difference, but a strip between two unequal cuts would be lost. The
    /// uses therefore run along the two sides of the domain itself, once both
    /// pcurves are found to follow them.
    fn seam_uses(
        &self,
        face: usize,
        boundary: &DeclaredBoundary,
        curve: impl Fn(&RawCurve2d) -> Option<ParamCurve>,
    ) -> Option<Option<BTreeMap<(usize, bool), EdgeTrim>>> {
        let fc = &self.faces[face];
        if !matches!(
            fc.surface,
            Surface::Freeform {
                kind: "BSPLINE",
                ..
            }
        ) {
            return None;
        }
        let (su, sv) = self.face_closed_spans(face);
        if (su, sv) == (f64::INFINITY, f64::INFINITY) {
            return None;
        }
        let uses: Vec<_> = fc.loops.iter().flat_map(|lp| &lp.edges).collect();
        let mut seams = Vec::new();
        for &&(e, forward) in &uses {
            let master = boundary.edges.get(&e)?;
            master.native_curve()?;
            if !forward || uses.iter().filter(|u| u.0 == e).count() == 1 {
                continue;
            }
            let (a, b) = master.interval;
            let middle = master.curve.value(a.midpoint(b));
            let mut others = self.file_pcurves(face).iter().filter(|(x, _)| *x == e);
            let twin = others.find_map(|(_, raw)| {
                let other = curve(raw)?;
                let q = other.value(a.midpoint(b));
                let axis = usize::from((q[0] - middle[0]).abs() <= 0.5 * su);
                let turn = [su, sv][axis];
                ((q[axis] - middle[axis]).abs() > 0.5 * turn).then_some((axis, other))
            });
            seams.push((e, twin));
        }
        (!seams.is_empty()).then(|| self.pair_seams(face, boundary, &seams))
    }

    fn pair_seams(
        &self,
        face: usize,
        boundary: &DeclaredBoundary,
        seams: &[(usize, Option<(usize, ParamCurve)>)],
    ) -> Option<BTreeMap<(usize, bool), EdgeTrim>> {
        let fc = &self.faces[face];
        let spans = self.face_closed_spans(face);
        let Surface::Freeform { surface: s, .. } = &fc.surface else {
            return None;
        };
        // One or two seams, each perhaps split once. A slit has no twins, and
        // leaves nothing to choose.
        if seams.iter().filter(|seam| seam.1.is_some()).count() > 4 {
            return None;
        }
        // A file that allows more than this contradicts itself here.
        let tolerance = self.file_uncertainty().unwrap_or(0.).clamp(0., 0.01) + geom::COORD_FLOOR;
        let (u0, u1, v0, v1) = s.domain();
        let mut sides = Vec::new();
        for (e, twin) in seams {
            let uses = fc.loops.iter().flat_map(|lp| &lp.edges);
            if uses.clone().filter(|u| u.0 == *e).count() != 2
                || !uses.clone().any(|u| *u == (*e, false))
            {
                return None;
            }
            // Without a twin it can be a slit, which leaves no gap to make up.
            let Some((k, other)) = twin else {
                continue;
            };
            let (k, master) = (*k, &boundary.edges[e]);
            let (a, b) = master.interval;
            let (lo, hi) = [(u0, u1), (v0, v1)][k];
            let on = |mut p: V3, side: f64| {
                p[k] = side;
                p
            };
            let below = master.curve.value(a.midpoint(b))[k] < lo.midpoint(hi);
            let (near, far) = if below { (lo, hi) } else { (hi, lo) };
            let mut breaks = Vec::new();
            for c in [&other.source, &master.curve.source] {
                if let Curve::Nurbs(n) = c.as_ref() {
                    breaks.extend(knots_on_interval(n.breaks(), c.period(), a, b)?);
                }
            }
            for w in cuts(a, b, 1, &breaks)?.windows(2) {
                for i in 0..=32 {
                    let t = w[0] + (w[1] - w[0]) * (i as f64 / 32.);
                    let (p, q) = (master.curve.value(t), other.value(t));
                    let cut = on(p, near);
                    for (r, side) in [(p, near), (q, far)] {
                        // Measured on the surface, along the period.
                        spend_work()?;
                        let (point, du, dv) = s.value_and_partials(cut[0], cut[1]);
                        let off = (r[k] - side).abs() * geom::norm([du, dv][k]);
                        let apart = geom::dist(
                            point,
                            fc.surface.value(r[0].clamp(u0, u1), r[1].clamp(v0, v1)),
                        );
                        if !(off + apart).is_finite() || off.max(apart) > tolerance {
                            return None;
                        }
                    }
                }
            }
            let along = |side: f64| {
                let (p, q) = (
                    on(master.curve.value(a), side),
                    on(master.curve.value(b), side),
                );
                let line = Curve::Line {
                    origin: p,
                    dir: geom::sub(q, p),
                };
                EdgeTrim {
                    curve: ParamCurve {
                        source: Arc::new(line),
                        axes: [Axis::ID; 2],
                        transfer: None,
                    },
                    spans,
                    interval: (0., 1.),
                    mesh: false,
                    uniform_mesh_stations: false,
                    witnesses: Vec::new(),
                    samples: OnceLock::new(),
                    nodes: OnceLock::new(),
                    length: OnceLock::new(),
                }
            };
            sides.push((*e, along(lo), along(hi)));
        }
        // In choice k, bit i puts the forward use of seam i on the upper side.
        let choices: Vec<_> = (0..1 << sides.len())
            .filter_map(|k| {
                let gaps = self.whole_turn_gaps(face, |e, forward| {
                    match sides.iter().position(|x| x.0 == e) {
                        Some(i) if forward == (k >> i & 1 == 1) => Some(&sides[i].2),
                        Some(i) => Some(&sides[i].1),
                        None => boundary.edges.get(&e),
                    }
                })?;
                Some((gaps.len(), k))
            })
            .collect();
        let &(fewest, k) = choices.iter().min()?;
        let slit = seams.iter().any(|x| x.1.is_none());
        if choices.iter().filter(|c| c.0 == fewest).count() > 1 || slit && fewest > 0 {
            return None;
        }
        let mut uses = BTreeMap::new();
        for (i, (e, lower, upper)) in sides.into_iter().enumerate() {
            let up = k >> i & 1 == 1;
            uses.insert((e, up), upper);
            uses.insert((e, !up), lower);
        }
        Some(uses)
    }

    /// The gaps of a whole turn that `trim` leaves in the face's loops, each
    /// from where, how far, and what it may hide; `None` if a gap stays open.
    fn whole_turn_gaps<'a>(
        &self,
        face: usize,
        trim: impl Fn(usize, bool) -> Option<&'a EdgeTrim>,
    ) -> Option<Vec<(V3, V3, f64)>> {
        let fc = &self.faces[face];
        let Surface::Freeform { surface: s, .. } = &fc.surface else {
            return None;
        };
        let spans = self.face_closed_spans(face);
        let mut gaps = Vec::new();
        for lp in &fc.loops {
            let ends = |&(e, forward): &(usize, bool)| {
                let trim = trim(e, forward)?;
                let (a, b) = trim.interval;
                let (a, b) = (trim.native_curve()?.value(a), trim.curve.value(b));
                let (a, b) = if forward { (a, b) } else { (b, a) };
                Some((a, b, trim.goes_round()))
            };
            for (i, now) in lp.edges.iter().enumerate() {
                let (_, from, before) = ends(now)?;
                let (to, _, after) = ends(&lp.edges[(i + 1) % lp.edges.len()])?;
                if from != to {
                    let gap = geom::sub(to, from);
                    let hidden = self.check_trim_gap(s, spans, from, gap, before || after)?;
                    if gap[0].abs() > 0.5 * spans.0 || gap[1].abs() > 0.5 * spans.1 {
                        gaps.push((from, gap, hidden));
                    }
                }
            }
        }
        Some(gaps)
    }

    /// At most about how much of three times the volume about `centre` is lost
    /// at the face's open tips: what each may hide, times its distance along
    /// the normal of its hole.
    pub(super) fn flux_at_tips(&self, face: usize, centre: V3) -> f64 {
        let Surface::Freeform {
            surface: s,
            kind: "BSPLINE",
        } = &self.faces[face].surface
        else {
            return 0.;
        };
        if self.face_closed_spans(face) == (f64::INFINITY, f64::INFINITY) {
            return 0.;
        }
        let gaps = self
            .measured_boundary(face)
            .and_then(|b| self.whole_turn_gaps(face, |e, forward| b.of_use(e, forward)));
        let flux = |(from, gap, hidden): (V3, V3, f64)| {
            let arms: [V3; 65] = std::array::from_fn(|i| {
                let q = geom::add(from, geom::scale(gap, i as f64 / 64.));
                geom::sub(s.value(q[0], q[1]), centre)
            });
            let spokes = arms.map(|p| geom::sub(p, arms[0]));
            let normal = spokes
                .windows(2)
                .fold([0.; 3], |sum, w| geom::add(sum, geom::cross(w[0], w[1])));
            let arm = match geom::unit(normal) {
                Some(n) => geom::dot(arms[0], n).abs(),
                None => geom::norm(arms[0]),
            };
            hidden * arm
        };
        gaps.into_iter().flatten().map(flux).sum()
    }

    fn read_declared_boundary(&self, face: usize, mesh: bool) -> Option<DeclaredBoundary> {
        match self.boundary_policy {
            BoundaryPolicy::Master => {}
            BoundaryPolicy::Projected => return None,
            BoundaryPolicy::Recognition if !self.declares_disagreeing_edge(face)? => return None,
            BoundaryPolicy::Recognition => {}
        }
        // A face none of whose edges' masters strays from its 3D edge beyond the face's
        // uncertainty keeps the boundary above. Where one strays (#726, #730):
        // (a) If every 3D edge lies on the face's own surface, the 3D edges bound the face as
        //     written and projection is exact; the stray pcurve, whichever face it belongs to, is
        //     the outlier (tc109 q3: a cylinder's helix 5.3e-6 mm from a straight chord on the
        //     B-spline face to 5e-9; cgb207 face 80: a sphere's pcurve 0.048 mm from arcs on the
        //     fillet's cylinder to 2e-11; cgb243 face 381: a straight (u, v) pcurve 5.9e-2 mm from
        //     a great circle on its sphere).
        // (b) Otherwise, a stray master on a neighbour is never integrated. Where this face's own
        //     pcurve follows that master's image within the face's uncertainty, the file's two
        //     pcurves agree and the 3D edge, off the surface, is the outlier, so the own pcurve
        //     bounds the face (cgb242 face 555: within 2e-10 of OpenCascade, which reads it too).
        //     The limit is the face's uncertainty: with the gate in, cgb202 1344/849 and cgb207
        //     134/175 equal main and cgb207 78 is closer to OpenCascade; a tighter limit sends
        //     cgb242 555 to projection, 1.35e-3 off OpenCascade.
        // (c) Otherwise, with a neighbour's stray master and no own pcurve agreeing, projection is
        //     the most defensible reading (cgb242 554: own pcurves +2.1e-2, projection 1e-9).
        // (d) A stray master of the face's own with 3D edges off the surface: neither reading is
        //     exact, and the face keeps its declared boundary.
        let strays = !mesh
            && (self.boundary_policy == BoundaryPolicy::Recognition
                || self.declares_disagreeing_edge(face)?);
        if strays && self.edges_on_face_surface(face)? {
            return None;
        }
        let coedges = || self.faces[face].loops.iter().flat_map(|lp| &lp.edges);
        if self.measure_trims.is_empty()
            || !coedges().any(|(e, _)| self.measure_trims.contains_key(e))
        {
            return None;
        }
        let surface = &self.faces[face].surface;
        let units = self.file_units()?;
        let make_curve =
            |raw: &RawCurve2d, carrier: &Surface, owner: Option<usize>, edge: Option<usize>| {
                let (scales, axes) = match carrier.file_parameter_scales(units) {
                    Some(scales) => (scales, [Axis::ID; 2]),
                    None => ((1., 1.), parameters::swept_axes(self, owner?)?),
                };
                let source = || scaled_pcurve(raw, scales.0, scales.1).map(Arc::new);
                let source = if let Some(edge) = edge {
                    let curves = self
                        .selected_curves
                        .get_or_init(|| self.edges.iter().map(|_| OnceLock::new()).collect());
                    let key = [scales.0.to_bits(), scales.1.to_bits()];
                    let cached = curves[edge].get_or_init(|| SelectedCurve {
                        scales: key,
                        source: source().map(|curve| self.selected_curve_pool.intern(curve, key)),
                    });
                    if cached.scales == key {
                        cached.source.clone()
                    } else {
                        // Native occurrences can use different parameter units.
                        // Their curves must not reuse the first occurrence's scale.
                        source().map(|curve| self.selected_curve_pool.intern(curve, key))
                    }
                } else {
                    source()
                }?;
                Some(ParamCurve {
                    source,
                    axes,
                    transfer: None,
                })
            };
        let tolerance = self.file_uncertainty().unwrap_or(0.).max(0.) + geom::COORD_FLOOR;
        let mut result = DeclaredBoundary::default();
        let shared = |f: usize| {
            self.cache[f]
                .carrier
                .get_or_init(|| Arc::new(self.faces[f].surface.clone()))
                .clone()
        };
        let spans = self.face_closed_spans(face);
        let master = |e: usize| {
            let (carrier, raw) = self.measure_trims.get(&e)?.as_ref()?;
            let curve = match carrier {
                TrimCarrier::Faces(owners) if owners.contains(&face) => {
                    make_curve(raw, surface, Some(face), Some(e))?
                }
                _ => {
                    let (carrier, owner) = match carrier {
                        TrimCarrier::Faces(owners) => {
                            (shared(*owners.first()?), owners.first().copied())
                        }
                        TrimCarrier::Detached(s) => {
                            (Arc::new(s.placed(&self.edge_placement(e))), None)
                        }
                    };
                    let mut curve = make_curve(raw, &carrier, owner, Some(e))?;
                    curve.transfer = Some(Box::new(Transfer {
                        carrier_spans: owner.map_or_else(
                            || closed_spans(&carrier),
                            |owner| self.face_closed_spans(owner),
                        ),
                        face_spans: spans,
                        face_collapsed: self.face_collapsed_sides(face),
                        carrier,
                        face: shared(face),
                        placement: crate::step::IDENTITY,
                    }));
                    curve
                }
            };
            Some(curve)
        };
        if !mesh
            && !strays
            && let Some(local) = self.folded_boundary(face, master, tolerance)
        {
            return Some(local);
        }
        for &(e, _) in self.faces[face].loops.iter().flat_map(|lp| &lp.edges) {
            if result.edges.contains_key(&e) {
                continue;
            }
            let Some(selection) = self.measure_trims.get(&e) else {
                continue;
            };
            let (carrier, _) = selection.as_ref()?;
            let neighbour = strays
                && matches!(carrier, TrimCarrier::Faces(owners) if !owners.contains(&face))
                && self.master_strays_on(face, e)?;
            let curve = master(e)?;
            let witnesses: Vec<_> = if mesh && curve.transfer.is_some() {
                self.file_pcurves(face)
                    .iter()
                    .filter(|(edge, _)| *edge == e)
                    .filter_map(|(_, raw)| make_curve(raw, surface, Some(face), None))
                    .collect()
            } else {
                Vec::new()
            };
            let mut trim = resolve(
                (surface, spans),
                (&self.edges[e], self.edge_interval(e)),
                curve,
                tolerance,
                mesh,
                witnesses,
            )?;
            if neighbour {
                let limit = self.measure_uncertainty.get(&face).copied()?;
                let own = self
                    .file_pcurves(face)
                    .iter()
                    .filter(|(edge, _)| *edge == e)
                    .filter_map(|(_, raw)| make_curve(raw, surface, Some(face), None))
                    .filter_map(|curve| {
                        resolve(
                            (surface, spans),
                            (&self.edges[e], self.edge_interval(e)),
                            curve,
                            tolerance,
                            false,
                            Vec::new(),
                        )
                    })
                    .map(|own| Some(follows(surface, &own, &trim, limit)?.then_some(own)))
                    .find(|own| !matches!(own, Some(None)))
                    .flatten();
                trim = own??;
            }
            if mesh {
                // Keep the opposite sides of a narrow freeform strip aligned.
                // A freeform-owned trim transferred to an analytic neighbour
                // retains its knot stations to preserve that neighbour's winding.
                let carrier = trim
                    .curve
                    .transfer
                    .as_ref()
                    .map_or(surface, |tr| &tr.carrier);
                let incident = &self.edge_faces()[e];
                let freeform =
                    |&i: &usize| matches!(self.faces[i].surface, Surface::Freeform { .. });
                trim.uniform_mesh_stations = incident.iter().any(freeform)
                    && (!matches!(carrier, Surface::Freeform { .. })
                        || incident.iter().all(freeform));
            }
            if !mesh {
                trim.shift_into_domain(surface);
            }
            result.edges.insert(e, trim);
        }
        // The mesher checks the shared boundary in the chart it triangulates.
        if !mesh {
            if let Some(seams) = self.seam_uses(face, &result, |raw| {
                make_curve(raw, surface, Some(face), None)
            }) {
                result.seam_unread = seams.is_none();
                result.seams = seams.unwrap_or_default();
            }
            self.loops_on(face, Some(&result))?;
        }
        Some(result)
    }
}

/// Whether `own`'s image on `surface` lies within `limit` of `master`'s: 33 stations along
/// `own`, each against the 64 chords between 65 stations along `master`, every evaluation
/// charged to the work budget. A chord cuts a curve's bow by its sagitta, at most about 1.2e-3
/// of the radius for a full circle at these counts. An overestimate only fails the check, and
/// a failed check falls back to projection. `None` where the work budget runs out.
fn follows(surface: &Surface, own: &EdgeTrim, master: &EdgeTrim, limit: f64) -> Option<bool> {
    let at = |(a, b): (f64, f64), i: usize, n: usize| a + (b - a) * i as f64 / n as f64;
    let mut chords = Vec::with_capacity(65);
    for i in 0..=64 {
        spend_work()?;
        chords.push(master.point(surface, at(master.interval, i, 64)));
    }
    if !chords.iter().flatten().all(|x| x.is_finite()) {
        return Some(false);
    }
    for i in 0..=32 {
        spend_work()?;
        let p = own.point(surface, at(own.interval, i, 32));
        if !p.iter().all(|x| x.is_finite()) {
            return Some(false);
        }
        let near = chords
            .windows(2)
            .map(|w| segment_distance(p, w[0], w[1]))
            .fold(f64::INFINITY, f64::min);
        if near.is_nan() || near > limit {
            return Some(false);
        }
    }
    Some(true)
}

fn segment_distance(p: V3, a: V3, b: V3) -> f64 {
    let ab = geom::sub(b, a);
    let length = geom::dot(ab, ab);
    let t = if length > 0. {
        (geom::dot(geom::sub(p, a), ab) / length).clamp(0., 1.)
    } else {
        0.
    };
    geom::dist(p, geom::add(a, geom::scale(ab, t)))
}

fn scaled_pcurve(raw: &RawCurve2d, su: f64, sv: f64) -> Option<Curve> {
    // A plane scales both axes equally. Preserve the circle or ellipse and
    // its angular parameter so its integration interval remains angular.
    if let RawCurve2d::Conic {
        origin,
        reference,
        major,
        minor,
    } = raw
        && su == sv
        && su.is_finite()
        && su > 0.
    {
        let [x, y] = reference.unwrap_or([1., 0.]);
        let x = geom::unit([x, y, 0.])?;
        let z = [0., 0., 1.];
        let frame = geom::Frame {
            origin: [origin[0] * su, origin[1] * sv, 0.],
            x,
            y: geom::cross(z, x),
            z,
        };
        let a = major * su;
        let b = minor.unwrap_or(*major) * sv;
        if !(a.is_finite() && b.is_finite() && a > 0. && b > 0.) {
            return None;
        }
        return Some(if a == b {
            Curve::Circle { frame, radius: a }
        } else {
            Curve::Ellipse {
                frame,
                major: a,
                minor: b,
            }
        });
    }
    preferred::raw_param_curve(&raw.scaled(su, sv)?)
}

fn resolve(
    (surface, spans): (&Surface, (f64, f64)),
    (edge, spatial): (&crate::brep::Edge, (f64, f64)),
    curve: ParamCurve,
    tolerance: f64,
    mesh: bool,
    witnesses: Vec<ParamCurve>,
) -> Option<EdgeTrim> {
    let period = curve.source.period();
    let interval = resolve_interval(
        (surface, spans),
        (edge, spatial),
        &curve,
        tolerance,
        mesh,
        || Some(()),
    )?;
    let trim = EdgeTrim {
        curve,
        spans,
        interval,
        mesh,
        uniform_mesh_stations: false,
        witnesses,
        samples: OnceLock::new(),
        nodes: OnceLock::new(),
        length: OnceLock::new(),
    };
    if mesh
        && !trim.is_transferred()
        && EdgeTrim::midpoint_bound(&trim.curve, surface, interval).is_some()
    {
        // These bounded analytic evaluations cannot leave a finite carrier
        // domain or become nonfinite. Foreign curves still need the residual
        // checks below against the receiving face.
        return Some(trim);
    }
    if mesh
        && let Some(size) = EdgeTrim::affine_spatial_size(&trim.curve, surface, interval)
        && size < 1e100
        && interval.0.abs().max(interval.1.abs()) < 1e100
    {
        if !trim.is_transferred() {
            // This analytic line has no finite carrier domain to leave, and
            // the bounded affine arithmetic stays finite on the whole interval.
            return Some(trim);
        }
        let selected = [
            trim.point(surface, interval.0),
            trim.point(surface, interval.1),
        ];
        for witness in &trim.witnesses {
            let Some(local_size) = EdgeTrim::affine_spatial_size(witness, surface, interval) else {
                continue;
            };
            let error = 256. * f64::EPSILON * (size + local_size);
            if !error.is_finite() || error >= 0.25 * tolerance {
                continue;
            }
            let lift = |t| {
                let q = witness.value(t);
                let uv = on_carrier(surface, spans, q)?;
                Some(surface.value(uv.0, uv.1))
            };
            let [Some(a), Some(b)] = [lift(interval.0), lift(interval.1)] else {
                continue;
            };
            // Both spatial curves are affine under this affine parameter map.
            // Their difference lies in the convex hull of its endpoint
            // differences. Leave half the existing STEP tolerance unused,
            // including a bound based on intermediate magnitudes for rounding.
            let residuals = [geom::dist(selected[0], a), geom::dist(selected[1], b)];
            if residuals.iter().all(|x| x.is_finite())
                && residuals[0].max(residuals[1]) + error < 0.5 * tolerance
            {
                return Some(trim);
            }
        }
    }
    let (a, b) = interval;
    // Check the selected curve on the finite parameter range it actually uses.
    // A foreign pcurve has to describe points on this face within STEP's
    // uncertainty. The alternate 3D curve does not define this region.
    let knots = match &*trim.curve.source {
        Curve::Nurbs(c) => knots_on_interval(c.breaks(), period, a, b)?,
        _ => Vec::new(),
    };
    let validation_spans = cuts(a, b, 1, &knots)?;
    let mut hint = None;
    let inverse = super::SurfaceInversion::new(surface, mesh);
    let surface_value = super::SurfaceValue::new(surface, mesh);
    let carrier_value = trim
        .curve
        .transfer
        .as_ref()
        .map(|tr| super::SurfaceValue::new(&tr.carrier, mesh));
    for span in validation_spans.windows(2) {
        for j in 0..=32 {
            let t = span[0] + (span[1] - span[0]) * (j as f64 / 32.);
            let target = if mesh {
                trim.curve.transfer.as_ref().and_then(|tr| {
                    let uv = on_carrier(&tr.carrier, tr.carrier_spans, trim.curve.carrier_uv(t))?;
                    Some(carrier_value.as_ref()?.value(uv.0, uv.1))
                })
            } else {
                None
            };
            let checked = |hint| {
                let q = if let (Some(tr), Some(p)) = (&trim.curve.transfer, target) {
                    let (u, v) = tr.face_uv_with(p, hint, Some(&inverse))?;
                    [u, v, 0.]
                } else {
                    trim.curve.value_near(t, hint)
                };
                let uv = on_carrier(surface, spans, q)?;
                let p = surface_value.value(uv.0, uv.1);
                if !p.iter().all(|x| x.is_finite()) {
                    return None;
                }
                if let Some(tr) = &trim.curve.transfer {
                    let xyz = match target {
                        Some(p) => p,
                        None => trim.curve.lifted(t, tr)?.1,
                    };
                    let residual = geom::dist(p, xyz);
                    if !residual.is_finite() || residual > tolerance {
                        return None;
                    }
                }
                Some(uv)
            };
            // The local pcurve is only a witness that the selected point lies
            // on this carrier. It never supplies the shared spatial boundary.
            let mut closer = None;
            let mut witnessed = || {
                let tr = trim.curve.transfer.as_ref()?;
                if trim.witnesses.is_empty() {
                    return None;
                }
                let xyz = match target {
                    Some(p) => p,
                    None => trim.curve.lifted(t, tr)?.1,
                };
                trim.witnesses.iter().find_map(|witness| {
                    let uv = on_carrier(surface, spans, witness.value(t))?;
                    let residual = geom::dist(surface_value.value(uv.0, uv.1), xyz);
                    if mesh
                        && residual.is_finite()
                        && closer.is_none_or(|(_, previous)| residual < previous)
                    {
                        closer = Some((uv, residual));
                    }
                    (residual.is_finite() && residual <= tolerance).then_some(uv)
                })
            };
            if let Some(uv) = witnessed() {
                // An accepted witness already supplies this iteration's hint;
                // the inverse-seed comparison below would not be used.
                hint = Some(uv);
                continue;
            }
            let initial = if mesh { hint } else { None };
            let proposed = match (closer, target) {
                (Some((uv, residual)), Some(p))
                    if initial.is_none_or(|q| {
                        residual < geom::dist(surface_value.value(q.0, q.1), p)
                    }) =>
                {
                    Some(uv)
                }
                _ => initial,
            };
            let bits = |q: Option<(f64, f64)>| q.map(|q| (q.0.to_bits(), q.1.to_bits()));
            hint = Some(
                checked(proposed)
                    .or_else(|| {
                        (bits(proposed) != bits(initial))
                            .then(|| checked(initial))
                            .flatten()
                    })
                    .or_else(|| mesh.then(|| checked(None)).flatten())?,
            );
        }
    }
    Some(trim)
}

fn resolve_interval(
    (surface, spans): (&Surface, (f64, f64)),
    (edge, spatial): (&crate::brep::Edge, (f64, f64)),
    curve: &ParamCurve,
    tolerance: f64,
    mesh: bool,
    spend: impl Fn() -> Option<()>,
) -> Option<(f64, f64)> {
    let lift = |t| {
        let q = curve.value(t);
        let (u, v) = wrap_closed(surface, spans, (q[0], q[1]));
        spend()?;
        Some(surface.value(u, v))
    };
    let natural = match &*curve.source {
        Curve::Nurbs(c) => Some(c.domain()),
        _ => None,
    };
    let period = curve.source.period();
    let valid = |(a, b): (f64, f64)| {
        if !a.is_finite() || !b.is_finite() || a == b {
            return false;
        }
        let in_domain = natural.is_none_or(|(lo, hi)| {
            let eps = 64. * f64::EPSILON * lo.abs().max(hi.abs()).max(hi - lo);
            if period.is_some() {
                (b - a).abs() <= hi - lo + eps
            } else {
                a.min(b) >= lo - eps && a.max(b) <= hi + eps
            }
        });
        // A sphere's latitude is not periodic, though its evaluator is: an interval a turn
        // along a periodic edge's line pcurve still meets the vertices, from the wrong latitude.
        let latitude = |t| {
            !matches!(surface, Surface::Sphere { .. })
                || curve.value(t)[1].abs() <= std::f64::consts::FRAC_PI_2 + 1e-9
        };
        if !(latitude(a) && latitude(b)) {
            return false;
        }
        // A bounded NURBS evaluator clamps outside parameters to its endpoint.
        // Such a match must not suppress inversion of the pcurve's own endpoints.
        let on_surface = |t| carrier_uv(surface, spans, curve.value(t), &spend).is_some();
        if mesh {
            let endpoint = |t, expected| {
                let q = curve.value(t);
                if carrier_uv(surface, spans, q, &spend).is_none() || spend().is_none() {
                    return false;
                }
                let uv = wrap_closed(surface, spans, (q[0], q[1]));
                geom::dist(surface.value(uv.0, uv.1), expected) <= tolerance
            };
            return in_domain && endpoint(a, edge.start) && endpoint(b, edge.end);
        }
        in_domain
            && on_surface(a)
            && on_surface(b)
            && lift(a).is_some_and(|p| geom::dist(p, edge.start) <= tolerance)
            && lift(b).is_some_and(|p| geom::dist(p, edge.end) <= tolerance)
    };
    let (pu, pv) = surface.periodic();
    let periods = [
        if pu { std::f64::consts::TAU } else { spans.0 },
        if pv { std::f64::consts::TAU } else { spans.1 },
    ];
    let guess = |p, near: V3| {
        let (u, v) = surface.parameters(p, Some((near[0], near[1])))?;
        let mut q = [u, v, 0.];
        for k in 0..2 {
            if periods[k].is_finite() {
                q[k] += periods[k] * ((near[k] - q[k]) / periods[k]).round();
            }
        }
        Some(curve.parameter(q))
    };
    let guessed = || {
        let a = guess(edge.start, curve.value(natural.map_or(0., |ab| ab.0)))?;
        let mut b = guess(edge.end, curve.value(a))?;
        if let Some(period) = period {
            if edge.is_closed() {
                b = a + if edge.same_sense { period } else { -period };
            } else if (b > a) != edge.same_sense {
                b += if edge.same_sense { period } else { -period };
            }
        }
        Some((a, b))
    };
    let follows_spatial_branch = |(a, b): (f64, f64)| {
        if edge.is_closed() {
            return Some(true);
        }
        if let Some(turn) = edge.curve.period() {
            // Both endpoints also fit the complementary arc. The midpoint's
            // foot on the full spatial curve identifies the branch even if the
            // pcurve is offset or uses a different parameter direction.
            let p = lift(a.midpoint(b))?;
            let t = edge.curve.parameter(p);
            let t = t + turn * ((spatial.0.midpoint(spatial.1) - t) / turn).round();
            return Some((spatial.0.min(spatial.1)..=spatial.0.max(spatial.1)).contains(&t));
        }
        if !matches!(edge.curve, Curve::Nurbs(_)) {
            return Some(true);
        }
        // A spatial spline can contain just the finite arc and have no period.
        // If both endpoint tangents point in opposite directions along the same
        // tangent lines, the inferred path leaves and enters on the wrong sides.
        let orientation = if (b > a) == (spatial.1 > spatial.0) {
            1.
        } else {
            -1.
        };
        for (t, s) in [(a, spatial.0), (b, spatial.1)] {
            spend()?;
            let (uv, d) = curve.value_and_derivative(t);
            let (u, v) = wrap_closed(surface, spans, (uv[0], uv[1]));
            let (su, sv) = surface.partials(u, v);
            let tangent = geom::add(geom::scale(su, d[0]), geom::scale(sv, d[1]));
            let opposite = geom::unit(tangent)
                .zip(geom::unit(edge.curve.derivative(s)))
                .is_some_and(|(x, y)| orientation * geom::dot(x, y) < -1. + 1e-8);
            if !opposite {
                return Some(true);
            }
        }
        Some(false)
    };
    [
        Some(spatial),
        natural.filter(|_| edge.same_sense),
        natural.map(|(a, b)| (b, a)).filter(|_| !edge.same_sense),
    ]
    .into_iter()
    .flatten()
    .find(|&ab| valid(ab))
    .or_else(|| {
        let ab = guessed()?;
        (valid(ab) && follows_spatial_branch(ab)?).then_some(ab)
    })
}

#[cfg(test)]
mod tests;
