//! Breaks for sections of round faces. Use the axis as the height direction:
//! the two sides of a torus then give two circles, even in an oblique box.
//! Work on the supporting surfaces. An extra break outside a trim is harmless.
use super::*;
use geom::{add, cross, dot, norm, scale, sub, unit};

const PARALLEL: f64 = 1e-12;

fn faces<'a>(side: &'a Side<'_>) -> impl Iterator<Item = &'a Surface> {
    side.rays.into_iter().flat_map(|rays| {
        side.curved_faces
            .iter()
            .map(|&f| &rays.part.faces[f].surface)
    })
}

pub(super) fn axes(a: &Side<'_>, b: &Side<'_>, inset: f64) -> Option<Frame> {
    let mut choice = None;
    for s in faces(a).chain(faces(b)) {
        match s {
            Surface::Torus { frame, .. } => {
                // A transverse drill cuts each circular section in a strip.
                // Send rays along the drill so the strip sides are breaks.
                for wall in faces(a).chain(faces(b)) {
                    if let Surface::Cylinder { frame: drill, .. } = wall
                        && dot(frame.z, drill.z).abs() < PARALLEL
                    {
                        let x = unit(cross(drill.z, frame.z))?;
                        return Some(Frame {
                            x,
                            y: cross(frame.z, x),
                            ..*frame
                        });
                    }
                }
                return Some(*frame);
            }
            Surface::Cone { frame, .. } => return Some(*frame),
            Surface::Other { .. } => return None,
            Surface::Cylinder { frame, .. } => choice = Some(*frame),
            Surface::Sphere { frame, .. } => {
                choice.get_or_insert(*frame);
            }
            _ => {}
        }
    }
    let f = choice?;
    // In a swept profile with several parallel barrels, a line along
    // the run crosses the caps normally, even for a paper-thin probe
    // immediately outside a pocket. Use this for the presence test only.
    // For volume, slice across the run so the arcs can be integrated
    // directly instead of refining across near-coincident strip sides.
    if inset > 0.
        && b.curved_faces.len() > 1
        && faces(a).chain(faces(b)).all(
            |s| matches!(s,Surface::Cylinder{frame,..} if norm(cross(frame.z, f.z)) < PARALLEL),
        )
    {
        return Some(Frame {
            x: f.x,
            y: f.z,
            z: scale(f.y, -1.),
            ..f
        });
    }
    Some(f)
}

// A planar control net has no isolated interior support point. Its trim
// already supplies the extrema. A sampled maximum on a general spline (also
// used for surfaces of revolution) cannot certify a slab empty.
fn planar(s: &crate::nurbs::NurbsSurface) -> bool {
    let p = s.control_points[0][0];
    let points = || s.control_points.iter().flatten().map(|&q| sub(q, p));
    let Some(u) = points().find_map(unit) else {
        return false;
    };
    let Some(n) = points()
        .map(|v| cross(u, v))
        .find(|v| norm(*v) > PARALLEL)
        .and_then(unit)
    else {
        return false;
    };
    points().all(|v| dot(n, v).abs() <= PARALLEL * norm(v).max(1.))
}

// The extrema and plane crossings of p + u cos(t) + v sin(t). Using just
// the sampled chords can miss both intersections near a tangent.
fn conic(curve: &Curve) -> Option<(V3, V3, V3)> {
    let (c, a, b) = match *curve {
        Curve::Circle { frame, radius } => (frame, radius, radius),
        Curve::Ellipse {
            frame,
            major,
            minor,
        } => (frame, major, minor),
        _ => return None,
    };
    Some((c.origin, scale(c.x, a), scale(c.y, b)))
}

pub(super) fn intersections(curve: &Curve, n: V3, d: f64) -> Option<[V3; 2]> {
    let (p, u, v) = conic(curve)?;
    let (a, b) = (dot(u, n), dot(v, n));
    let r = a.hypot(b);
    if r < PARALLEL || (d - dot(n, p)).abs() > r {
        return None;
    }
    let angle = a.atan2(b);
    let delta = ((d - dot(n, p)) / r).acos();
    Some([angle - delta, angle + delta].map(|t| add(p, add(scale(u, t.sin()), scale(v, t.cos())))))
}

pub(super) fn heights(side: &Side<'_>, other: &Side<'_>, z: V3, hs: &mut Vec<f64>) -> Option<()> {
    for e in &side.edges {
        let Some(curve) = e.curve else { continue };
        let (p, u, v) = conic(curve)?;
        let r = dot(z, u).hypot(dot(z, v));
        hs.extend([dot(p, z) - r, dot(p, z) + r]);
        if r > PARALLEL {
            for &(n, d, ..) in &other.planes {
                if let Some(ps) = intersections(curve, n, d) {
                    hs.extend(ps.map(|p| dot(p, z)));
                }
            }
        }
    }
    for s in faces(side) {
        let (c, major, minor, slope) = match *s {
            Surface::Sphere { frame, radius } => (frame, 0., radius, 0.),
            Surface::Torus {
                frame,
                major,
                minor,
            } => (frame, major, minor, 0.),
            Surface::Cone {
                frame,
                radius,
                semi_angle,
            } => (frame, radius, 0., semi_angle.tan() * dot(frame.z, z)),
            Surface::Cylinder { frame, radius } => {
                let h = dot(frame.origin, z);
                if dot(frame.z, z).abs() < PARALLEL {
                    hs.extend([h - radius, h + radius]);
                }
                // Height extremes on a cylinder cut by an oblique plane
                // (#771), including a plane parallel to either slice axis.
                for &(n, d, ..) in &other.planes {
                    let den = dot(frame.z, n);
                    if den.abs() < PARALLEL {
                        continue;
                    }
                    let t = dot(frame.z, z) / den;
                    let centre = h + t * (d - dot(frame.origin, n));
                    let r = radius * norm(sub(z, scale(n, t)));
                    hs.extend([centre - r, centre + r]);
                }
                continue;
            }
            Surface::Freeform { ref surface, .. }
                if planar(surface)
                    && side.edges.iter().all(|e| e.straight || e.curve.is_some()) =>
            {
                continue;
            }
            _ => return None,
        };
        if !matches!(s, Surface::Sphere { .. }) && norm(cross(c.z, z)) > PARALLEL {
            return None;
        }
        let h = dot(c.origin, z);
        if minor > 0. {
            hs.extend([h - minor, h + minor]);
        }
        if slope != 0. {
            hs.push(h - major / slope);
        }
        // In the meridian through the cutting normal, contact reduces to
        // a line meeting the cone generator or either generating circle.
        for &(n, d, ..) in &other.planes {
            let a = dot(n, z);
            let radial = norm(cross(n, z));
            for b in [-radial, radial] {
                let k = d - dot(n, c.origin) - b * major;
                if minor > 0. {
                    if k.abs() <= minor {
                        let w = b * (minor * minor - k * k).sqrt();
                        hs.extend([h + a * k - w, h + a * k + w]);
                    }
                } else if (a + b * slope).abs() > PARALLEL {
                    hs.push(h + k / (a + b * slope));
                }
            }
        }
    }
    Some(())
}

pub(super) fn widths(
    side: &Side<'_>,
    frame: Frame,
    h: f64,
    start: f64,
    ss: &mut Vec<f64>,
    circles: &mut Vec<Circle>,
) -> bool {
    let mut circular = true;
    let Frame { x, y, z, .. } = frame;
    for s in faces(side) {
        let mut circle = |ss: &mut Vec<f64>, p: V3, r: f64| {
            ss.extend([dot(p, x) - r, dot(p, x) + r]);
            if r > 0. {
                circles.push(Circle {
                    x: dot(p, x),
                    y: dot(p, y) - start,
                    r,
                });
            }
        };
        match *s {
            Surface::Cylinder { frame: c, radius } => {
                // Project the two generators tangent along y onto the
                // (x,height) plane and intersect them with this slice.
                if norm(cross(c.z, z)) < PARALLEL {
                    circle(ss, c.origin, radius);
                    continue;
                }
                let n = cross(c.z, y);
                let a = dot(n, x);
                if a.abs() > PARALLEL {
                    circular = false;
                    let mid = dot(x, c.origin) + (dot(z, c.origin) - h) * dot(n, z) / a;
                    let w = radius * norm(n) / a;
                    ss.extend([mid - w, mid + w]);
                } else if norm(n) < PARALLEL {
                    let t = h - dot(z, c.origin);
                    if t.abs() <= radius {
                        let w = (radius * radius - t * t).sqrt();
                        ss.extend([dot(x, c.origin) - w, dot(x, c.origin) + w]);
                    }
                }
            }
            Surface::Cone {
                frame: c,
                radius,
                semi_angle,
            } => {
                circle(
                    ss,
                    c.origin,
                    radius + (h - dot(c.origin, z)) * dot(c.z, z) * semi_angle.tan(),
                );
            }
            Surface::Torus {
                frame: c, minor, ..
            }
            | Surface::Sphere {
                frame: c,
                radius: minor,
            } => {
                let major = if let Surface::Torus { major, .. } = *s {
                    major
                } else {
                    0.
                };
                let t = h - dot(z, c.origin);
                if t.abs() <= minor {
                    let r = (minor * minor - t * t).sqrt();
                    circle(ss, c.origin, major + r);
                    if major != 0. {
                        circle(ss, c.origin, major - r);
                    }
                }
            }
            _ => {}
        }
    }
    circular
}

// A complete cone has a singular parameterisation at its apex. Close to
// it the trim tolerance can swallow one side of the seam. For a verified
// circular cone or frustum take the two ends directly on the section disk.
pub(super) struct Cone {
    centre: V3,
    ends: Span,
    radius: f64,
    slope: f64,
}

impl Cone {
    pub(super) fn of(side: &Side<'_>, frame: Frame) -> Option<Self> {
        let &[id] = side.curved_faces.as_slice() else {
            return None;
        };
        let rays = side.rays?;
        let part = rays.part;
        let Surface::Cone {
            frame: c,
            radius,
            semi_angle,
        } = part.faces[id].surface
        else {
            return None;
        };
        if norm(cross(frame.z, c.z)) > PARALLEL || !(2..=3).contains(&rays.faces.len()) {
            return None;
        }
        let slope = semi_angle.tan() * dot(c.z, frame.z);
        let centre = frame.dir_to_local(c.origin);
        let mut ends = Vec::new();
        let mut rims = part.face_edges(id);
        for &f in &rays.faces {
            if f == id {
                continue;
            }
            let Surface::Plane { frame: cap } = part.faces[f].surface else {
                return None;
            };
            let &[rim] = part.face_edges(f).as_slice() else {
                return None;
            };
            let e = &part.edges[rim];
            let Curve::Circle {
                frame: r,
                radius: rr,
            } = e.curve
            else {
                return None;
            };
            let h = dot(frame.z, r.origin);
            if !e.is_closed()
                || norm(cross(cap.z, c.z)) > PARALLEL
                || norm(cross(r.z, c.z)) > PARALLEL
                || norm(cross(sub(c.origin, r.origin), c.z)) > 1e-9
                || dot(sub(cap.origin, r.origin), c.z).abs() > 1e-9
                || (radius + (h - centre[2]) * slope - rr).abs() > 1e-9
            {
                return None;
            }
            rims.swap_remove(rims.iter().position(|&i| i == rim)?);
            ends.push(h);
        }
        if ends.len() == 1 {
            ends.push(centre[2] - radius / slope);
        }
        let &[seam] = rims.as_slice() else {
            return None;
        };
        let e = &part.edges[seam];
        if !matches!(e.curve, Curve::Line { .. }) {
            return None;
        }
        ends.sort_by(f64::total_cmp);
        let mut seam_ends = [e.start, e.end].map(|p| dot(p, frame.z));
        seam_ends.sort_by(f64::total_cmp);
        if !(0..2).all(|i| (seam_ends[i] - ends[i]).abs() < 1e-9) {
            return None;
        }
        Some(Self {
            centre,
            ends: (ends[0], ends[1]),
            radius,
            slope,
        })
    }

    pub(super) fn intervals(&self, h: f64, x: f64, start: f64) -> Vec<Span> {
        let [cx, cy, cz] = self.centre;
        let r = self.radius + (h - cz) * self.slope;
        let dx = (x - cx).abs();
        if h < self.ends.0 || h > self.ends.1 || dx >= r {
            return Vec::new();
        }
        let w = ((r - dx) * (r + dx)).sqrt();
        vec![(cy - start - w, cy - start + w)]
    }
}

// In a transverse slice an endpoint is linear or runs on a circle.
// Integrate the latter by the trapezoid under the chord plus the circular
// segment above it. This avoids chasing a square root down to where a
// tangent ray is indistinguishable from a double hit.
#[derive(Clone, Copy)]
pub(super) struct Circle {
    x: f64,
    y: f64,
    r: f64,
}

impl Circle {
    fn correction(self, (lo, hi): Span, x: f64, y: f64) -> Option<f64> {
        let y = y - self.y;
        if ((x - self.x).hypot(y) - self.r).abs() > 1e-9 {
            return None;
        }
        let (a, b) = (lo - self.x, hi - self.x);
        if a < -self.r - 1e-9 || b > self.r + 1e-9 {
            return None;
        }
        let root = |t: f64| ((self.r - t) * (self.r + t)).max(0.).sqrt();
        let (u, v) = (root(a), root(b));
        let theta = 2. * (b - a).hypot(v - u).atan2((b + a).hypot(v + u));
        let segment = self.r * self.r * (theta - theta.sin());
        let mean = 0.5 * (u + v + segment / (hi - lo));
        Some(mean.copysign(y) - y)
    }
}

pub(super) fn section(
    f: &dyn Fn(f64, Option<&mut Vec<Span>>) -> Pair,
    range: Span,
    breaks: Vec<f64>,
    tol: f64,
    failed: &Cell<bool>,
    circles: &[Circle],
) -> Pair {
    let breaks = integration_breaks(range, breaks);
    let count = breaks.len() - 1;
    let mut total = 0.;
    let mut spans = Vec::new();
    for w in breaks.windows(2) {
        if failed.get() {
            break;
        }
        let (lo, hi) = (w[0], w[1]);
        let mid = 0.5 * (lo + hi);
        let half = 0.5 * (hi - lo);
        // Replace the curved part of each clipped endpoint by its mean.
        // The remainder must be affine: two fresh symmetric pairs check
        // both the choice of arc and the partition before we use it.
        let mut at = |x| {
            spans.clear();
            let v = f(x, Some(&mut spans))[0];
            let delta = |y| {
                circles
                    .iter()
                    .find_map(|c| c.correction((lo, hi), x, y))
                    .unwrap_or(0.)
            };
            (v + spans.iter().map(|&(a, b)| delta(b) - delta(a)).sum::<f64>()) * half
        };
        let mean = 2. * at(mid);
        let verified = mean >= 0.
            && [0.5, 0.9375].into_iter().all(|u| {
                let pair = at(mid - u * half) + at(mid + u * half);
                (pair - mean).abs() <= tol / count as f64 + 1e-9 * mean
            });
        total += if verified {
            mean
        } else {
            // All contributions are nonnegative. The running area is a
            // lower bound on the final sum, so even charging this share
            // on every panel costs at most one relative allowance.
            Rule::Adaptive(tol + 2e-8 * total, failed).interval(&|x| f(x, None), lo, hi, count)[0]
        };
    }
    [total, 0.]
}

// A drill parallel to the rays is a strip between two known widths. If
// the strip stays strictly inside the diameter, it crosses both sides of
// every circle and no extra contact height can appear between the tips.
fn crosses_diameter(strip: &Surface, round: &Surface, frame: Frame) -> bool {
    let Surface::Cylinder {
        frame: drill,
        radius,
    } = *strip
    else {
        return false;
    };
    let (axis, minimum) = match *round {
        Surface::Cylinder { frame, radius } => (frame, radius),
        Surface::Torus {
            frame,
            major,
            minor,
        } => (frame, major - minor),
        _ => return false,
    };
    norm(cross(drill.z, frame.y)) < PARALLEL
        && norm(cross(axis.z, frame.z)) < PARALLEL
        && dot(sub(axis.origin, drill.origin), frame.x).abs() + radius < minimum
}

// Where two parallel barrels meet, their common generators are corners
// of every transverse section. Split at both, including where either one
// meets a cap. A pair whose common curve we cannot bound must not give an
// empty answer simply because both silhouettes were sampled separately.
pub(super) fn contacts(
    a: &Side<'_>,
    b: &Side<'_>,
    frame: Frame,
    hs: &mut Vec<f64>,
    ss: &mut Vec<f64>,
) -> Option<()> {
    let (Some(left), Some(right)) = (a.rays, b.rays) else {
        return Some(());
    };
    for &i in &a.curved_faces {
        for &j in &b.curved_faces {
            let Some(region) = overlap(&left.face_boxes[i], &right.face_boxes[j]) else {
                continue;
            };
            // A common rim is already a break on both sides. Changing
            // frames can put the two copies a few ulps apart. Do not
            // mistake that for a crossing of the face interiors.
            let roundoff = 64. * f64::EPSILON * norm(region.centre()).max(1.);
            if (0..3).any(|k| region.max[k] - region.min[k] <= roundoff.min(1e-9)) {
                continue;
            }
            let (one, two) = (&left.part.faces[i].surface, &right.part.faces[j].surface);
            if crosses_diameter(one, two, frame) || crosses_diameter(two, one, frame) {
                continue;
            }
            let (c, r, other) = match (one, two) {
                (
                    Surface::Cylinder {
                        frame: c,
                        radius: r,
                    },
                    s,
                )
                | (
                    s,
                    Surface::Cylinder {
                        frame: c,
                        radius: r,
                    },
                ) => (*c, *r, s),
                _ => return None,
            };
            let coaxial = |q: Frame| {
                norm(cross(q.z, c.z)) < PARALLEL && norm(cross(sub(q.origin, c.origin), c.z)) < 1e-9
            };
            let (q, r2) = match *other {
                Surface::Cylinder {
                    frame: q,
                    radius: r2,
                } if norm(cross(q.z, c.z)) < PARALLEL => (q.origin, r2),
                Surface::Cone {
                    frame: q,
                    radius,
                    semi_angle,
                } if coaxial(q) => {
                    // A straight bore meets a coaxial countersink at one
                    // level, even if neither face has a rim there.
                    let t = (r - radius) / semi_angle.tan();
                    hs.push(dot(frame.z, q.origin) + t * dot(frame.z, q.z));
                    continue;
                }
                Surface::Torus {
                    frame: q,
                    major,
                    minor,
                } if coaxial(q) => {
                    // A coaxial wall meets the swept circle on at most
                    // two parallels. Both are level in the torus frame.
                    let d = (r - major).abs();
                    if d <= minor {
                        let h = dot(frame.z, q.origin);
                        let w = ((minor - d) * (minor + d)).sqrt();
                        hs.extend([h - w, h + w]);
                    }
                    continue;
                }
                _ => return None,
            };
            let v = sub(q, c.origin);
            let v = sub(v, scale(c.z, dot(v, c.z)));
            let d = norm(v);
            if d < 1e-9 || d > r + r2 || d < (r - r2).abs() {
                continue;
            }
            let u = scale(v, 1. / d);
            let x = 0.5 * (d + (r - r2) * (r + r2) / d);
            let y = ((r - x) * (r + x)).max(0.).sqrt();
            for k in [-y, y] {
                let p = add(c.origin, add(scale(u, x), scale(cross(c.z, u), k)));
                if dot(frame.z, c.z).abs() < PARALLEL {
                    hs.push(dot(p, frame.z));
                } else if norm(cross(frame.z, c.z)) < PARALLEL {
                    ss.push(dot(p, frame.x));
                } else {
                    return None;
                }
                for &(n, d, ..) in a.planes.iter().chain(&b.planes) {
                    let den = dot(n, c.z);
                    if den.abs() > PARALLEL {
                        hs.push(dot(p, frame.z) + dot(frame.z, c.z) * (d - dot(n, p)) / den);
                    }
                }
            }
        }
    }
    Some(())
}

// Axis-aligned boxes can include the empty space inside a twisted blade.
// A positive-weight NURBS lies in its control hull. Try separating planes
// along the sides of the net in each coordinate projection. Failure to
// separate leaves the face in the query and requires exact extrema.
pub(super) fn misses(s: &crate::nurbs::NurbsSurface, region: &Bounds) -> bool {
    let rows = &s.control_points;
    let last = rows.len() - 1;
    let end = rows[0].len() - 1;
    let corners = [rows[0][0], rows[0][end], rows[last][end], rows[last][0]];
    for i in 0..4 {
        for j in 0..i {
            let d = sub(corners[i], corners[j]);
            for axis in [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]] {
                let Some(n) = unit(cross(d, axis)) else {
                    continue;
                };
                let (lo, hi) = span(&[*region], n);
                let mut ps = rows.iter().flatten().map(|&p| dot(p, n));
                if ps.clone().all(|v| v < lo - COORD_FLOOR) || ps.all(|v| v > hi + COORD_FLOOR) {
                    return true;
                }
            }
        }
    }
    false
}
