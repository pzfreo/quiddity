//! Position checks for the run direction of a section. The section coordinates multiply u
//! and v, but the station multiplying run can be many metres from zero. Always round from
//! the measured direction, including when publishing in another coordinate system.

use super::sections::{LocalFrame, V2, round_clean};
use crate::framed_records::Rigid;
use crate::kernel::{
    geom::{self, V3},
    py,
};

pub(crate) const MAX_DIGITS: usize = 12;
const LIMIT: f64 = 0.002;

pub(crate) fn runs(raw: V3) -> impl Iterator<Item = V3> {
    (6..=MAX_DIGITS).map(move |digits| raw.map(|x| round_clean(x, digits)))
}

/// The two ends of a profile vertex. Offsets are the published end gradients
/// evaluated at the published point, relative to the two interval stations.
#[derive(Debug, PartialEq)]
pub(crate) struct Corner {
    pub source: [V3; 2],
    pub point: V2,
    pub offsets: [f64; 2],
}

impl Corner {
    pub(super) fn new(
        f: &LocalFrame,
        [x, y]: V2,
        stations: [f64; 2],
        point: V2,
        offsets: [f64; 2],
    ) -> Self {
        Self {
            source: stations
                .map(|t| [0, 1, 2].map(|i| f.origin[i] + t * f.run[i] + x * f.u[i] + y * f.v[i])),
            point,
            offsets,
        }
    }
}

#[derive(Debug, PartialEq)]
pub(crate) enum Domain {
    /// On straight edges and planar ends the error is affine between vertices.
    Polygon(Vec<Corner>),
    /// Bounds over the entire profile, including arcs, creases and cylindrical patches.
    Sweep {
        span: (f64, f64),
        transverse: f64,
        /// For a non-planar termination, the bound on height error before moving it.
        surface_error: Option<f64>,
    },
}

#[derive(Debug, PartialEq)]
pub(crate) struct RunCheck {
    pub raw: LocalFrame,
    pub interval: (f64, f64),
    pub domain: Domain,
}

/// The merged slot also uses unit measuring axes and a three-place width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SlotAxes {
    pub width: f64,
    pub across: V3,
    pub along: V3,
}

impl RunCheck {
    pub(crate) fn slot_holds(
        &self,
        f: &LocalFrame,
        interval: (f64, f64),
        motion: Option<&Rigid>,
        axes: SlotAxes,
    ) -> bool {
        let Domain::Polygon(vertices) = &self.domain else {
            return false;
        };
        let unit = |d| geom::unit(d).expect("nonzero measuring axis");
        let (w, l, d) = (unit(axes.across), unit(axes.along), unit(f.run));
        let offset =
            |c: &Corner| geom::add(geom::scale(f.u, c.point[0]), geom::scale(f.v, c.point[1]));
        let span = |dir| {
            vertices
                .iter()
                .map(|c| geom::dot(offset(c), dir))
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| {
                    (a.min(x), b.max(x))
                })
        };
        let (a, b) = span(w);
        let middle = (a + b) / 2.;
        let (lo, hi) = span(l);
        vertices.iter().all(|c| {
            let p = offset(c);
            let width = middle + (axes.width / 2.).copysign(geom::dot(p, w) - middle);
            let long = if geom::dot(p, l) < (lo + hi) / 2. {
                lo
            } else {
                hi
            };
            let base = geom::add(
                f.origin,
                geom::add(geom::scale(w, width), geom::scale(l, long)),
            );
            [interval.0, interval.1]
                .into_iter()
                .enumerate()
                .all(|(i, t)| {
                    // Sloping terminations use the source gradients at this vertex.
                    let target = motion.map_or(c.source[i], |m| m.point(c.source[i]));
                    geom::dist(geom::add(base, geom::scale(d, t + c.offsets[i])), target) <= LIMIT
                })
        })
    }

    /// Test the actual written origin, directions and stations. In file coordinates compare
    /// with the rigid image of the original geometry, never the rounded working record.
    pub(crate) fn holds(
        &self,
        f: &LocalFrame,
        interval: (f64, f64),
        motion: Option<&Rigid>,
        shift: f64,
    ) -> bool {
        let point = |p| motion.map_or(p, |m| m.point(p));
        match &self.domain {
            Domain::Polygon(vertices) => vertices.iter().all(|c| {
                let [x, y] = c.point;
                [interval.0, interval.1]
                    .into_iter()
                    .enumerate()
                    .all(|(i, t)| {
                        let written: V3 = [0, 1, 2].map(|j| {
                            f.origin[j] + (t + c.offsets[i]) * f.run[j] + x * f.u[j] + y * f.v[j]
                        });
                        py::dist(&point(c.source[i]), &written) <= LIMIT
                    })
            }),
            Domain::Sweep {
                span,
                transverse,
                surface_error,
            } => {
                // The norm of the centre-line error is convex in station, so its maximum
                // is at one end. For flat ends pair the actual stations, including rounding.
                let error = |t: f64, written: f64| {
                    let from = point([0, 1, 2].map(|i| self.raw.origin[i] + t * self.raw.run[i]));
                    let to: V3 = [0, 1, 2].map(|i| f.origin[i] + written * f.run[i]);
                    py::dist(&from, &to)
                };
                let axial = if let Some(height) = surface_error {
                    // The plane terms / cylinder centre move on a six-place grid. Moving
                    // from the original value changes their rounding error by at most one step.
                    let extra = if motion.is_some() { 1.0e-6 } else { 0. };
                    let station_error = (self.interval.0 + shift - interval.0)
                        .abs()
                        .max((self.interval.1 + shift - interval.1).abs());
                    error(span.0, span.0 + shift).max(error(span.1, span.1 + shift))
                        + (height + extra).max(station_error) * py::hypot(&f.run)
                } else {
                    error(span.0, interval.0).max(error(span.1, interval.1))
                };
                axial + transverse <= LIMIT
            }
        }
    }
}
