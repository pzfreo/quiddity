//! Breaks for sections of round faces. Use the axis as the height direction:
//! the two sides of a torus then give two circles, even in an oblique box.
//! Work on the supporting surfaces. An extra break outside a trim is harmless.
use super::*;
use geom::{add, cross, dot, norm, scale, sub, unit};

const PARALLEL: f64 = 1e-12;

fn faces<'a>(side: &'a Side<'_>) -> impl Iterator<Item = &'a Surface> {
    side.curved_faces
        .iter()
        .map(|&f| &side.rays.unwrap().part.faces[f].surface)
}

pub(super) fn axes(a: &Side<'_>, b: &Side<'_>) -> Option<Frame> {
    let mut choice = None;
    for s in faces(a).chain(faces(b)) {
        match s {
            Surface::Torus { frame, .. } => return Some(*frame),
            Surface::Cone { frame, .. } => return Some(*frame),
            Surface::Other { .. } => return None,
            Surface::Cylinder { frame, .. } => choice = Some(*frame),
            Surface::Sphere { frame, .. } => {
                choice.get_or_insert(*frame);
            }
            _ => {}
        }
    }
    choice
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
            Surface::Freeform { ref surface, .. } if planar(surface) => continue,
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

pub(super) fn widths(side: &Side<'_>, frame: Frame, h: f64, ss: &mut Vec<f64>) {
    let Frame { x, y, z, .. } = frame;
    for s in faces(side) {
        let circle = |ss: &mut Vec<f64>, p: V3, r: f64| ss.extend([dot(p, x) - r, dot(p, x) + r]);
        match *s {
            Surface::Cylinder { frame: c, radius } => {
                // Project the two generators tangent along y onto the
                // (x,height) plane and intersect them with this slice.
                let n = cross(c.z, y);
                let a = dot(n, x);
                if a.abs() > PARALLEL {
                    let mid = dot(x, c.origin) + (dot(z, c.origin) - h) * dot(n, z) / a;
                    let w = radius * norm(n) / a;
                    ss.extend([mid - w, mid + w]);
                } else if norm(n) < PARALLEL {
                    let t = h - dot(z, c.origin);
                    if t.abs() <= radius {
                        circle(ss, c.origin, (radius * radius - t * t).sqrt());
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
