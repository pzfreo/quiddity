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

pub(super) fn axes(a: &Side<'_>, b: &Side<'_>, probe: &Probe<'_>, inset: f64) -> Option<Frame> {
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
    // With perpendicular cylinders and a ball, look along one barrel.
    // It becomes a strip, cut transversely by the other circular sections.
    if faces(a)
        .chain(faces(b))
        .any(|s| matches!(s, Surface::Sphere { .. }))
    {
        for s in faces(a).chain(faces(b)) {
            if let Surface::Cylinder { frame: drill, .. } = s
                && dot(drill.z, f.z).abs() < PARALLEL
            {
                let x = unit(cross(drill.z, f.z))?;
                return Some(Frame {
                    x,
                    y: cross(f.z, x),
                    ..f
                });
            }
        }
    }
    // Spheres have no preferred axis. Slice a swept polygon normal to
    // its run so that each chord stays put through the entire sweep.
    // For two balls their contact circle is level along the centre line.
    if faces(a)
        .chain(faces(b))
        .all(|s| matches!(s, Surface::Sphere { .. }))
    {
        // A single plane (or parallel pair) leaves complete disk
        // sections. Slice normal to it so a shallow cap never requires
        // subtracting almost coincident arcs across its narrow width.
        let mut walls = faces(a).chain(faces(b));
        if let Some(Surface::Sphere { frame, radius }) = walls.next()
            && walls.next().is_none()
        {
            let mut normals = a.planes.iter().chain(&b.planes).filter_map(|&(n, d, ..)| {
                ((dot(n, frame.origin) - d).abs() < *radius).then_some(n)
            });
            if let Some(z) = normals.next()
                && normals.all(|n| norm(cross(n, z)) < PARALLEL)
            {
                let x = geom::default_x_axis(z);
                return Some(Frame::new(f.origin, x, cross(z, x), z));
            }
        }
        // On a clipped ball, align the sweep with its cutting planes.
        // In an oblique view rays can graze a rim and lose one endpoint.
        if !a.curved_faces.is_empty()
            && !b.curved_faces.is_empty()
            && let Some((z, ..)) = a.planes.iter().chain(&b.planes).next()
        {
            let x = a
                .planes
                .iter()
                .chain(&b.planes)
                .find_map(|&(n, ..)| unit(cross(*z, n)))
                .unwrap_or_else(|| geom::default_x_axis(*z));
            return Some(Frame::new(f.origin, x, cross(*z, x), *z));
        }
        let direction = match probe {
            Probe::Prism(p) => Some(std::array::from_fn(|k| if k == p.axis { 1. } else { 0. })),
            _ => faces(b).find_map(|s| match s {
                Surface::Sphere { frame, .. } => unit(sub(frame.origin, f.origin)),
                _ => None,
            }),
        };
        if let Some(z) = direction {
            let x = geom::default_x_axis(z);
            return Some(Frame::new(f.origin, x, cross(z, x), z));
        }
    }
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
pub(super) fn planar(s: &crate::nurbs::NurbsSurface) -> bool {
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

// The trim on two intersecting barrels can be a spline even though both
// faces are analytic. Isolate every turn of the projected control polygon
// before bisecting crossings. With positive weights a monotone polygon
// gives a monotone rational Bézier curve (variation diminishing).
struct SplineSpan<'a> {
    curve: &'a crate::nurbs::NurbsCurve,
    t: Span,
    heights: Span,
}

impl SplineSpan<'_> {
    fn crossing(&self, n: V3, d: f64) -> Option<V3> {
        let (a, b) = self.heights;
        if d < a.min(b) || d > a.max(b) || a == b {
            return None;
        }
        let (mut lo, mut hi) = self.t;
        for _ in 0..55 {
            let mid = 0.5 * (lo + hi);
            if (dot(self.curve.value(mid), n) < d) == (a < b) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        Some(self.curve.value(0.5 * (lo + hi)))
    }
}

fn monotone<'a>(
    curve: &'a crate::nurbs::NurbsCurve,
    ctrl: &crate::nurbs::Bezier,
    (a, b): Span,
    n: V3,
    spans: &mut Vec<SplineSpan<'a>>,
    depth: u32,
) -> Option<()> {
    let at = |p: &[f64; 4]| dot([p[0], p[1], p[2]], n) / p[3];
    let (h, k) = (at(&ctrl[0]), at(ctrl.last()?));
    let ordered = ctrl.windows(2).all(|p| {
        if h < k {
            at(&p[0]) <= at(&p[1])
        } else {
            at(&p[0]) >= at(&p[1])
        }
    });
    if ordered || ctrl.iter().all(|p| (at(p) - h).abs() < 1e-12) {
        spans.push(SplineSpan {
            curve,
            t: (a, b),
            heights: (h, k),
        });
        return Some(());
    }
    let mid = (a + b) * 0.5;
    if depth == 0 || mid == a || mid == b {
        return None;
    }
    let (left, right) = ctrl.halves();
    monotone(curve, &left, (a, mid), n, spans, depth - 1)?;
    monotone(curve, &right, (mid, b), n, spans, depth - 1)
}

#[derive(Default)]
pub(super) struct Splines<'a> {
    spans: Vec<SplineSpan<'a>>,
    pub(super) unresolved_contact: bool,
}

impl<'a> Splines<'a> {
    pub(super) fn add(
        &mut self,
        side: &Side<'a>,
        other: &Side<'_>,
        z: V3,
        hs: &mut Vec<f64>,
        section: Option<&Section>,
        region: &Bounds,
    ) -> Option<()> {
        let base = self.spans.len();
        for edge in &side.edges {
            let Some(Curve::Nurbs(curve)) = edge.curve else {
                continue;
            };
            // Each knot span lies in the hull of its degree + 1 active
            // control points. A nearby face can have distant trims whose
            // projected breaks send rays through unrelated tangencies.
            if curve
                .control_points()
                .windows(curve.degree() + 1)
                .all(|ps| {
                    (0..3).any(|k| {
                        ps.iter().all(|p| p[k] < region.min[k] - COORD_FLOOR)
                            || ps.iter().all(|p| p[k] > region.max[k] + COORD_FLOOR)
                    })
                })
            {
                continue;
            }
            let start = self.spans.len();
            let knots = curve.breaks();
            let mut cuts = Vec::new();
            for pair in knots.windows(2) {
                let t = (pair[0], pair[1]);
                let ctrl = curve.bezier_on(t.0, t.1);
                monotone(curve, &ctrl, t, z, &mut self.spans, 52)?;
                for &(n, d, ..) in &other.planes {
                    cuts.clear();
                    monotone(curve, &ctrl, t, n, &mut cuts, 52)?;
                    for cut in &cuts {
                        if let Some(p) = cut.crossing(n, d) {
                            hs.push(dot(p, z));
                        }
                    }
                }
            }
            // Retain a break at each reversal, including knot boundaries.
            let spans = &self.spans[start..];
            hs.extend([spans.first()?.heights.0, spans.last()?.heights.1]);
            for w in spans.windows(2) {
                let (a, b) = w[0].heights;
                let (c, d) = w[1].heights;
                if (b - a) * (d - c) <= 0. || (b - c).abs() > 1e-12 {
                    hs.extend([b, c]);
                }
            }
        }
        // A spline/curved-face crossing is not a plane piercing. Until
        // it is isolated, empty samples cannot establish absence.
        self.unresolved_contact |= self.spans.len() > base && !other.curved_faces.is_empty();
        // On a verified pair of barrels the true intersection in each
        // slice comes from equating the two chords. Keeping a second,
        // approximate trim there would create a spurious narrow panel.
        if matches!(
            section,
            Some(Section::Cross { .. } | Section::Strips { .. })
        ) {
            self.spans.truncate(base);
        }
        Some(())
    }

    pub(super) fn widths(&self, frame: Frame, h: f64, ss: &mut Vec<f64>) {
        ss.extend(
            self.spans
                .iter()
                .filter_map(|s| s.crossing(frame.z, h).map(|p| dot(p, frame.x))),
        );
    }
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

// A face contact can start or end on a trim before the two supporting
// surfaces become tangent. Parameterise the two halves of the conic by
// t = tan(angle / 2), so that |t| <= 1. With denominator 1 + t², the
// implicit equations are polynomials of degree at most four (eight for
// a torus). Isolate all their roots, including double contacts.
fn rim_contacts((p, u, v): (V3, V3, V3), face: &Surface, z: V3, hs: &mut Vec<f64>) -> Option<()> {
    let (c, radius, slope, major) = match *face {
        Surface::Sphere { frame, radius } | Surface::Cylinder { frame, radius } => {
            (frame, radius, 0., 0.)
        }
        Surface::Cone {
            frame,
            radius,
            semi_angle,
        } => (frame, radius, semi_angle.tan(), 0.),
        Surface::Torus {
            frame,
            major,
            minor,
        } => (frame, minor, 0., major),
        _ => return None,
    };
    let d = sub(p, c.origin);
    let denom = [1., 0., 1.];
    for a in [u, scale(u, -1.)] {
        let xyz = [add(d, a), scale(v, 2.), sub(d, a)];
        let h = xyz.map(|q| dot(q, c.z));
        let mut q = [0.; 5];
        for i in 0..3 {
            for j in 0..3 {
                q[i + j] += dot(xyz[i], xyz[j])
                    - (radius * denom[i] + slope * h[i]) * (radius * denom[j] + slope * h[j]);
                if major > 0. {
                    q[i + j] -= major * major * denom[i] * denom[j];
                } else if !matches!(face, Surface::Sphere { .. }) {
                    q[i + j] -= h[i] * h[j];
                }
            }
        }
        let roots = if major == 0. {
            crate::poly::roots(&q, -1., 1.)
        } else {
            // (|p|² - R² - r²)² + 4 R² (height² - r²) = 0.
            let mut eq = [0.; 9];
            for i in 0..5 {
                for j in 0..5 {
                    eq[i + j] += q[i] * q[j];
                }
            }
            for i in 0..3 {
                for j in 0..3 {
                    let t =
                        4. * major * major * (h[i] * h[j] - radius * radius * denom[i] * denom[j]);
                    for (k, w) in [(0, 1.), (2, 2.), (4, 1.)] {
                        eq[i + j + k] += t * w;
                    }
                }
            }
            crate::poly::roots(&eq, -1., 1.)
        };
        for root in roots {
            let t = root.x;
            hs.push(dot(p, z) + (dot(a, z) * (1. - t * t) + 2. * t * dot(v, z)) / (1. + t * t));
        }
    }
    Some(())
}

/// Adds the heights along *z* where a section of the side's curved faces can turn. False when
/// some face's are not known: a curved spline, or a cone or torus across *z*.
pub(super) fn heights(side: &Side<'_>, other: &Side<'_>, z: V3, hs: &mut Vec<f64>) -> bool {
    let mut known = true;
    for e in &side.edges {
        let Some(curve) = e.curve else { continue };
        if matches!(curve, Curve::Nurbs(_)) {
            continue;
        }
        let Some((p, u, v)) = conic(curve) else {
            known = false;
            continue;
        };
        let r = dot(z, u).hypot(dot(z, v));
        hs.extend([dot(p, z) - r, dot(p, z) + r]);
        if r > PARALLEL {
            for face in faces(other) {
                known &= rim_contacts((p, u, v), face, z, hs).is_some();
            }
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
            _ => {
                known = false;
                continue;
            }
        };
        if !matches!(s, Surface::Sphere { .. }) && norm(cross(c.z, z)) > PARALLEL {
            known = false;
            continue;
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
    known
}

/// The thin layers beside each height along *z* where a round wall near the region turns (L1): a
/// cylinder's with its axis across *z*.
pub(super) fn turns(side: &Side<'_>, region: &Bounds, z: V3) -> Vec<(f64, f64)> {
    let Some(rays) = side.rays else {
        return Vec::new();
    };
    let mut layers = Vec::new();
    for &f in &side.curved_faces {
        let Surface::Cylinder { frame, radius } = rays.part.faces[f].surface else {
            continue;
        };
        let Some(near) = overlap(&rays.face_boxes[f], region) else {
            continue;
        };
        if dot(frame.z, z).abs() >= PARALLEL {
            continue;
        }
        let (lo, hi) = span(&[near], z);
        let axis = dot(frame.origin, z);
        for (h, (below, above)) in [
            (axis - radius, (LAYER.1, LAYER.0)),
            (axis + radius, (LAYER.0, LAYER.1)),
        ] {
            if lo - COORD_FLOOR <= h && h <= hi + COORD_FLOOR {
                layers.push((h - below, h + above));
            }
        }
    }
    layers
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
                    let r = ((minor - t) * (minor + t)).sqrt();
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

// At a pipe junction the spline in the file approximates the intersection.
// A ray inside that tolerance band may have odd parity. When two outward
// barrels have four full disks clear of the crossing,
// the material is their union. Measure each barrel in coordinates along
// its axis, along the common normal, and in the remaining radial direction.
pub(super) struct Barrel {
    mid: f64,
    y: f64,
    radius: f64,
    ends: Span,
}

fn crossed(rays: &RayCaster<'_>, axes: [V3; 2], normal: V3, strips: bool) -> Option<[Barrel; 2]> {
    let cosine = dot(axes[0], axes[1]);
    let sine = norm(cross(axes[0], axes[1]));
    // In the plane of the axes, each radial points towards the other axis.
    let n = unit(cross(axes[0], axes[1]))?;
    let radial = [cross(n, axes[0]), cross(axes[1], n)];
    let part = rays.part;
    let owner = part.faces[*rays.faces.first()?].solid?;
    if part.solids.get(owner)?.faces.len() != rays.faces.len() {
        return None;
    }
    let tol = if strips {
        (1e-11 * rays.bounds().diagonal()).max(1e-12)
    } else {
        1e-9
    };
    let mut caps: [Vec<(f64, bool)>; 2] = [Vec::new(), Vec::new()];
    let mut owners = Vec::new();
    let mut partial = false;
    let mut barrels = [false; 2];
    let mut walls: [Option<(f64, f64, f64)>; 2] = [None, None];
    for &f in &rays.faces {
        let face = &part.faces[f];
        if face.solid != Some(owner) {
            return None;
        }
        let (c, r, cap) = match face.surface {
            Surface::Cylinder { frame: c, radius } if !face.reversed => (c, radius, false),
            Surface::Plane { frame: p } => {
                let edges = part.face_edges(f);
                let (c, radius) = edges.iter().find_map(|&e| {
                    let edge = &part.edges[e];
                    let Curve::Circle { frame: c, radius } = edge.curve else {
                        return None;
                    };
                    (norm(cross(p.z, c.z)) < PARALLEL
                        && dot(sub(c.origin, p.origin), p.z).abs() < tol)
                        .then_some((c, radius))
                })?;
                partial |= edges.len() != 1 || !part.edges[edges[0]].is_closed();
                if partial && !strips {
                    return None;
                }
                (c, radius, true)
            }
            _ => return None,
        };
        let k = axes.iter().position(|&n| norm(cross(c.z, n)) < PARALLEL)?;
        owners.push((f, k));
        let profile = (dot(c.origin, radial[k]), dot(c.origin, normal), r);
        if let Some((m, y, radius)) = walls[k] {
            if (m - profile.0).abs() > tol
                || (y - profile.1).abs() > tol
                || (radius - r).abs() > tol
            {
                return None;
            }
        } else {
            walls[k] = Some(profile);
        }
        if cap {
            let axis = axes[k];
            let Surface::Plane { frame: p } = face.surface else {
                return None;
            };
            let positive = (dot(p.z, axis) > 0.) != face.reversed;
            let t = dot(c.origin, axis);
            if !strips
                || !caps[k]
                    .iter()
                    .any(|&(v, up)| up == positive && (v - t).abs() < tol)
            {
                caps[k].push((t, positive));
            }
        } else {
            barrels[k] = true;
        }
    }
    let mut clear = !partial;
    let mut make = |k: usize| {
        let (mid, y, radius) = walls[k]?;
        let (centre, _, other) = walls[1 - k]?;
        let &[(a, plus), (b, other_plus)] = caps[k].as_slice() else {
            return None;
        };
        let ends = if plus { (b, a) } else { (a, b) };
        // On the other radial, the disk at axial coordinate t projects
        // to t sin(theta) - mid cos(theta), with half-width r |cos(theta)|.
        let crossing = centre + mid * cosine;
        let extent = other + radius * cosine.abs();
        clear &= ends.0 * sine < crossing - extent && ends.1 * sine > crossing + extent;
        if !barrels[k] || plus == other_plus || ends.0 >= ends.1 {
            return None;
        }
        Some(Barrel {
            mid,
            y,
            radius,
            ends,
        })
    };
    let pair = [make(0)?, make(1)?];
    if !clear {
        // Only the rectangular sections clip against both axial ends.
        // When an end can meet the other barrel, require every change
        // of owner (including on the disks) to be a re-entrant edge.
        if !strips {
            return None;
        }
        let mut joined = false;
        for &(f, i) in &owners {
            for &(g, j) in &owners {
                if i < j
                    && let Some(turn) = part.arc(f, g)
                {
                    if turn != crate::brep::Arc::Concave {
                        return None;
                    }
                    joined = true;
                }
            }
        }
        if !joined {
            return None;
        }
    }
    Some(pair)
}

impl Barrel {
    fn chord_squared(&self, axis: f64, across: f64) -> f64 {
        if axis < self.ends.0 || axis > self.ends.1 {
            return 0.;
        }
        let d = across - self.mid;
        ((self.radius - d) * (self.radius + d)).max(0.)
    }
}

// On a complete ball or circular cone evaluate chords directly in
// section coordinates. A world-space ray close to the pole can round
// to a double hit, and near the apex the seam can swallow a crossing.
pub(super) enum Section {
    Strips {
        walls: [Barrel; 2],
        cos: f64,
        sin: f64,
    },
    Cross {
        along_x: Barrel,
        along_z: Barrel,
    },
    Round {
        major: f64,
        planes: Vec<(V3, f64)>,
        centre: V3,
        radius: f64,
    },
    Cone {
        centre: V3,
        ends: Span,
        radius: f64,
        slope: f64,
    },
}

// A supporting plane need not cut off the rest of the ball: a dome
// can continue down straight walls well past the opposite pole. A disk
// is convex, so it suffices to bound every edge of each planar face.
fn inside_ball(edge: &crate::brep::Edge, centre: V3, radius: f64) -> bool {
    let limit = radius + 1e-9;
    if [edge.start, edge.end]
        .iter()
        .any(|&p| norm(sub(p, centre)) > limit)
    {
        return false;
    }
    match edge.curve {
        Curve::Line { .. } => true,
        Curve::Circle { frame, radius: r } => {
            let v = sub(frame.origin, centre);
            dot(v, frame.z).hypot(norm(cross(v, frame.z)) + r) <= limit
        }
        _ => false,
    }
}

// A small ball meeting a ring sector can leave a lens thinner than the
// coordinate inset. Integrate in meridian planes through the ring axis.
// The whole sector also has a closed-form volume: disk area times arc length.
pub(super) struct BallSector {
    major: f64,
    minor: f64,
    ball: f64,
    rho: f64,
    height: f64,
    angles: Span,
    pub(super) probe_volume: f64,
}

impl BallSector {
    pub(super) fn of(solid: &Classifier<'_>, probe: &Probe<'_>) -> Option<Self> {
        let Probe::Solid(tool) = probe else {
            return None;
        };
        if !solid.members.as_deref()?.is_empty() {
            return None;
        }
        let body = solid.rays();
        let (bend, sphere) = match (body.faces.len(), tool.faces.len()) {
            (3, 1) => (body, tool),
            (1, 3) => (tool, body),
            _ => return None,
        };
        let frame = bend
            .faces
            .iter()
            .find_map(|&i| match bend.part.faces[i].surface {
                Surface::Torus { frame, .. } => Some(frame),
                _ => None,
            })?;
        let section =
            |r: &RayCaster<'_>| Section::of(&Side::of_solid(r, &r.bounds(), None, &[]), frame);
        let Section::Round {
            major,
            radius: minor,
            planes,
            centre,
        } = section(bend)?
        else {
            return None;
        };
        let &[(a, _), (b, _)] = planes.as_slice() else {
            return None;
        };
        let Section::Round {
            radius: ball,
            centre: p,
            major: 0.,
            ..
        } = section(sphere)?
        else {
            return None;
        };
        let [x, y, height] = sub(p, centre);
        let rho = x.hypot(y);
        if ball >= minor || ball >= rho || major <= minor {
            return None;
        }
        let sweep = norm(cross(a, b)).atan2(-dot(a, b));
        if sweep == 0. {
            return None;
        }
        let probe_volume = if tool.faces.len() == 1 {
            4. * PI * ball.powi(3) / 3.
        } else {
            PI * minor * minor * major * sweep
        };
        // Angle zero points at the ball centre. All visible meridians
        // have positive cosine, so each end plane clips tan(theta)
        // by one linear inequality.
        let limit = (ball / rho).asin();
        let (mut lo, mut hi) = (-limit, limit);
        for [u, v, _] in [a, b] {
            let c = u * x + v * y;
            let s = v * x - u * y;
            if s > 0. {
                hi = hi.min((-c / s).atan());
            } else if s < 0. {
                lo = lo.max((-c / s).atan());
            } else if c > 0. {
                hi = lo;
            }
        }
        Some(Self {
            major,
            minor,
            ball,
            rho,
            height,
            angles: (lo, hi),
            probe_volume,
        })
    }

    fn disks(&self, theta: f64) -> (f64, f64, f64) {
        let (s, c) = theta.sin_cos();
        let x = self.rho * c;
        let offset = self.rho * s;
        let r = ((self.ball - offset) * (self.ball + offset)).max(0.).sqrt();
        (x, r, (self.major - x).hypot(self.height))
    }

    pub(super) fn volume(&self) -> Option<f64> {
        let (lo, hi) = self.angles;
        if hi <= lo {
            return Some(0.);
        }
        let m = self.minor;
        // As |theta| increases, the ball's disk shrinks faster than
        // its centre moves (rho > ball). Hence the disks are nested.
        // There is at most one transition on each side, to disjoint
        // disks or to complete containment in the meridian disk.
        let mut left = 0.;
        let mut right = (self.ball / self.rho).asin();
        if lo == -right && hi == right && self.disks(0.).2 + self.ball <= m {
            return Some(4. * PI * self.ball.powi(3) / 3.);
        }
        for _ in 0..54 {
            let mid = (left + right) * 0.5;
            let (_, r, d) = self.disks(mid);
            if (d - m).abs() < r {
                left = mid;
            } else {
                right = mid;
            }
        }
        let moment = |theta| {
            let (x, r, d) = self.disks(theta);
            let depth = (m - d) + r;
            let value = if depth <= 0. {
                0.
            } else if d + r <= m {
                PI * r * r * x
            } else {
                // First radial moment of two opposing circular caps.
                // The offsets of their centroids from their respective
                // centres cancel because the common chord is the same.
                let h = depth / (2. * d);
                self.major * segment(m, h * (d + r - m)) + x * segment(r, h * (d + m - r))
            };
            [value, 0.]
        };
        let failed = Cell::new(false);
        // Keep even a very short contact interval. Coalescing angles
        // on the scale of the full sweep could erase the entire lens.
        let rule = Rule::Adaptive(0., &failed);
        let mut value = 0.;
        let mut start = lo;
        for end in [-left, 0., left, hi] {
            let end = end.min(hi);
            if end > start {
                value += rule.interval(&moment, start, end, 1)[0];
                start = end;
            }
        }
        // The closest meridian has the largest disk. A positive overlap
        // there must occupy an open interval of angles.
        let (_, r, d) = self.disks(0_f64.clamp(lo, hi));
        if value == 0. && d - m < r {
            return None;
        }
        (!failed.get() && value.is_finite()).then_some(value)
    }
}

fn segment(r: f64, h: f64) -> f64 {
    let a = (r - h).clamp(-r, r);
    let b = (h * (2. * r - h)).max(0.).sqrt();
    let t = b.atan2(a);
    // t - sin(2t)/2 loses the lens at a shallow tangency.
    let area = if t < 0.01 {
        t.powi(3) * (2. / 3. + t * t * (-2. / 15. + t * t * (4. / 315.)))
    } else {
        t - t.sin() * t.cos()
    };
    r * r * area
}

// Choose the slice independently of the section shortcut. Every
// cylinder parallel to the slice gives straight sides, even if a trim
// or an extra face means the ray caster must decide which ones are real.
pub(super) fn strips(
    retry: bool,
    side: &Side<'_>,
    flat: &Side<'_>,
) -> Option<(Frame, Option<Section>)> {
    if side.curved_faces.is_empty() || !side.cylinder_outlines_suffice() {
        return None;
    }
    let mut axes = faces(side).filter_map(|s| match s {
        Surface::Cylinder { frame, .. } => Some(frame.z),
        _ => None,
    });
    let u = axes.next()?;
    // A thin probe at a tip may meet just one of the two walls.
    // Retain the same frame there if the full pair can be verified.
    let rays = side.rays?;
    let local = axes.find(|&v| norm(cross(u, v)) > PARALLEL);
    let v = local.or_else(|| {
        rays.faces
            .iter()
            .find_map(|&i| match rays.part.faces[i].surface {
                Surface::Cylinder { frame, .. } if norm(cross(u, frame.z)) > PARALLEL => {
                    Some(frame.z)
                }
                _ => None,
            })
    })?;
    let cosine = dot(u, v);
    let v = scale(v, cosine.signum());
    let normal = unit(cross(u, v))?;
    if faces(side).any(
        |s| !matches!(s, Surface::Cylinder { frame, .. } if dot(frame.z, normal).abs() < 1e-10),
    ) {
        return None;
    }
    // Prefer the slab normal when parallel within STEP direction
    // precision. Bisect in that plane so rays cross both sets of sides.
    let slab = flat
        .planes
        .iter()
        .find(|(n, ..)| norm(cross(*n, normal)) < 1e-10);

    // Start perpendicular barrels in oblique probes on the original
    // circular sections. On a retry use verified rectangles instead.
    let perpendicular = cosine.abs() < PARALLEL && slab.is_none();
    if perpendicular && !retry {
        return None;
    }
    let z = slab.map_or(normal, |(n, ..)| scale(*n, dot(normal, *n).signum()));
    let y = unit(cross(z, add(u, v)))?;
    let x = cross(y, z);
    if dot(v, y) <= PARALLEL {
        return None;
    }
    let section = crossed(rays, [u, v], z, true).map(|walls| Section::Strips {
        walls,
        cos: dot(v, x),
        sin: dot(v, y),
    });
    if (local.is_none() || perpendicular) && section.is_none() {
        return None;
    }
    // For a general trim keep the same height breaks but take rays
    // parallel to the first end disk rather than across its rim.
    if retry && section.is_none() {
        let y = unit(cross(z, u))?;
        return Some((Frame::new([0.; 3], cross(y, z), y, z), None));
    }
    Some((Frame::new([0.; 3], x, y, z), section))
}

// The plane of a common-normal slice cuts every cylinder in two
// lines. Split wherever the order along a ray can change, including
// intersections with oblique clipping planes and partial end caps.
// The trims still decide material. Extra intersections are harmless.
pub(super) fn line_breaks(a: &Side<'_>, b: &Side<'_>, frame: Frame, h: f64, ss: &mut Vec<f64>) {
    let mut lines = Vec::new();
    for &(n, d, ..) in a.planes.iter().chain(&b.planes) {
        let [x, y, z] = frame.dir_to_local(n);
        if x.hypot(y) > PARALLEL {
            lines.push((x, y, d - z * h));
        }
    }
    for surface in faces(a).chain(faces(b)) {
        let Surface::Cylinder {
            frame: c,
            radius: r,
        } = *surface
        else {
            continue;
        };
        let d = h - dot(c.origin, frame.z);
        if d.abs() > r {
            continue;
        }
        let w = ((r - d) * (r + d)).sqrt();
        let n = cross(frame.z, c.z);
        for k in [-w, w] {
            lines.push((dot(n, frame.x), dot(n, frame.y), dot(n, c.origin) + k));
        }
    }
    for (i, &(a, b, c)) in lines.iter().enumerate() {
        if b.abs() < PARALLEL && a.abs() > PARALLEL {
            ss.push(c / a);
        }
        for &(d, e, f) in &lines[..i] {
            let det = a * e - b * d;
            if det.abs() > PARALLEL {
                ss.push((c * e - b * f) / det);
            }
        }
    }
}

fn merged(mut a: Span, mut b: Span) -> Vec<Span> {
    if a.0 > b.0 {
        std::mem::swap(&mut a, &mut b);
    }
    if a.1 >= b.0 {
        a.1 = a.1.max(b.1);
        b.1 = b.0;
    }
    [a, b].into_iter().filter(|(l, r)| l < r).collect()
}

impl Section {
    pub(super) fn cross(side: &Side<'_>, frame: Frame) -> Option<Self> {
        // Equal-radius barrels meet on ellipses. The complete wall and
        // end-disk checks below establish the union for either trim type.
        if side.curved_faces.is_empty()
            || !side
                .edges
                .iter()
                .any(|e| matches!(e.curve, Some(Curve::Nurbs(_) | Curve::Ellipse { .. })))
        {
            return None;
        }
        let [along_x, along_z] = crossed(side.rays?, [frame.x, frame.z], frame.y, false)?;
        Some(Self::Cross { along_x, along_z })
    }

    pub(super) fn of(side: &Side<'_>, frame: Frame) -> Option<Self> {
        if let Some(pair) = Self::cross(side, frame) {
            return Some(pair);
        }
        let &[id] = side.curved_faces.as_slice() else {
            return None;
        };
        let rays = side.rays?;
        let part = rays.part;
        let face = &part.faces[id];
        let owner = face.solid?;
        if face.reversed
            || part.solids.get(owner)?.faces.len() != rays.faces.len()
            || rays
                .faces
                .iter()
                .any(|&i| part.faces[i].solid != Some(owner))
        {
            return None;
        }
        let round = match face.surface {
            Surface::Sphere { frame: c, radius } => Some((c, 0., radius)),
            Surface::Torus {
                frame: c,
                major,
                minor,
            } if major > minor && norm(cross(c.z, frame.z)) < PARALLEL => Some((c, major, minor)),
            _ => None,
        };
        if let Some((c, major, radius)) = round {
            // A sphere clipped by supporting planes, or a ring torus
            // between radial end disks. Check the entire solid, not just
            // the faces near the probe. A recess isn't a halfspace.
            let mut planes = Vec::new();
            for &f in &rays.faces {
                if f == id {
                    continue;
                }
                let cap = &part.faces[f];
                let Surface::Plane { frame: plane } = cap.surface else {
                    return None;
                };
                let n = if cap.reversed {
                    scale(plane.z, -1.)
                } else {
                    plane.z
                };
                let d = dot(n, plane.origin);
                let edges = part.face_edges(f);
                if major == 0. {
                    if edges.is_empty()
                        || edges
                            .iter()
                            .any(|&e| !inside_ball(&part.edges[e], c.origin, radius))
                    {
                        return None;
                    }
                } else {
                    // A radial cut must be a full meridian disk, shared
                    // with the torus, not just a plane through its axis.
                    let &[rim] = edges.as_slice() else {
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
                    let offset = sub(r.origin, c.origin);
                    if !e.is_closed()
                        || !part.face_edges(id).contains(&rim)
                        || dot(n, c.z).abs() > PARALLEL
                        || (dot(n, c.origin) - d).abs() > 1e-9
                        || norm(cross(n, r.z)) > PARALLEL
                        || dot(n, offset).abs() > 1e-9
                        || dot(c.z, offset).abs() > 1e-9
                        || (norm(offset) - major).abs() > 1e-9
                        || (rr - radius).abs() > 1e-9
                    {
                        return None;
                    }
                }
                for &j in &rays.faces {
                    if part.face_projection_bounds(j, n)?.1 > d + 1e-9 {
                        return None;
                    }
                }
                planes.push((frame.dir_to_local(n), d));
            }
            if major > 0. && !planes.is_empty() && planes.len() != 2 {
                return None;
            }
            if planes.is_empty() {
                for ring in &face.loops {
                    for &(e, dir) in &ring.edges {
                        if !ring.edges.contains(&(e, !dir)) {
                            return None;
                        }
                    }
                }
            }
            return Some(Self::Round {
                major,
                centre: frame.dir_to_local(c.origin),
                radius,
                planes,
            });
        }
        let (c, radius, semi_angle) = match part.faces[id].surface {
            Surface::Cone {
                frame,
                radius,
                semi_angle,
            } => (frame, radius, semi_angle),
            Surface::Cylinder { frame, radius } if rays.faces.len() == 3 => (frame, radius, 0.),
            _ => return None,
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
        // Rounding the written semi-angle moves the implied apex
        // proportionally to the axial length. Use the surface for the
        // actual height, the seam only to verify the topology.
        let seam_tol = if rays.faces.len() == 2 {
            1e-9_f64.max(2e-12 * (ends[1] - ends[0]))
        } else {
            1e-9
        };
        if !(0..2).all(|i| (seam_ends[i] - ends[i]).abs() < seam_tol) {
            return None;
        }
        Some(Self::Cone {
            centre,
            ends: (ends[0], ends[1]),
            radius,
            slope,
        })
    }

    pub(super) fn junction(&self, h: f64, ss: &mut Vec<f64>) {
        if let Self::Cross {
            along_x, along_z, ..
        } = self
        {
            // Each of the transverse barrel's two chord endpoints can
            // meet the upright circle at a different pair of widths.
            let w = along_x.chord_squared(along_z.mid, h).sqrt();
            for dy in [-w, w] {
                let d = along_x.y - along_z.y + dy;
                let q = (along_z.radius - d) * (along_z.radius + d);
                if q >= 0. {
                    ss.extend([along_z.mid - q.sqrt(), along_z.mid + q.sqrt()]);
                }
            }
        }
    }

    pub(super) fn intervals(&self, h: f64, x: f64, start: f64) -> Vec<Span> {
        let ([cx, cy, _], r, inner) = match *self {
            Self::Cross {
                ref along_x,
                ref along_z,
            } => {
                let interval = |b: &Barrel, axis, across| {
                    let w = b.chord_squared(axis, across).sqrt();
                    (b.y - start - w, b.y - start + w)
                };
                return merged(interval(along_x, x, h), interval(along_z, h, x));
            }
            Self::Strips {
                ref walls,
                cos,
                sin,
            } => {
                // In each rectangle the axial and radial coordinates of
                // (x, ±t) are x cos + t sin and x sin - t cos.
                let interval = |b: &Barrel| {
                    let d = h - b.y;
                    let w = ((b.radius - d) * (b.radius + d)).max(0.).sqrt();
                    let mid = x * sin - b.mid;
                    (
                        ((b.ends.0 - x * cos) / sin).max((mid - w) / cos),
                        ((b.ends.1 - x * cos) / sin).min((mid + w) / cos),
                    )
                };
                let (a, b) = interval(&walls[0]);
                let (c, d) = interval(&walls[1]);
                return merged((-b - start, -a - start), (c - start, d - start));
            }
            Self::Round {
                centre,
                radius,
                major,
                ..
            } => {
                let t = h - centre[2];
                if t.abs() >= radius {
                    return Vec::new();
                }
                let w = ((radius - t) * (radius + t)).sqrt();
                (centre, major + w, major - w)
            }
            Self::Cone {
                centre,
                ends,
                radius,
                slope,
            } => {
                if h < ends.0 || h > ends.1 {
                    return Vec::new();
                }
                (centre, radius + (h - centre[2]) * slope, 0.)
            }
        };
        let dx = (x - cx).abs();
        if dx >= r {
            return Vec::new();
        }
        let w = ((r - dx) * (r + dx)).sqrt();
        let (mut lo, mut hi) = (cy - w, cy + w);
        if let Self::Round { planes, .. } = self {
            for &([a, b, c], d) in planes {
                let k = d - a * x - c * h;
                if b.abs() < PARALLEL {
                    if k < 0. {
                        return Vec::new();
                    }
                } else if b < 0. {
                    lo = lo.max(k / b);
                } else {
                    hi = hi.min(k / b);
                }
            }
        }
        if dx < inner {
            let u = ((inner - dx) * (inner + dx)).sqrt();
            return [(lo, hi.min(cy - u)), (lo.max(cy + u), hi)]
                .into_iter()
                .filter(|(a, b)| a < b)
                .map(|(a, b)| (a - start, b - start))
                .collect();
        }
        if lo < hi {
            vec![(lo - start, hi - start)]
        } else {
            Vec::new()
        }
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
    // Used both in the vertical meridian and in horizontal sections.
    // Concentric circles introduce no isolated crossing.
    fn meets(self, b: Self) -> Option<[(f64, f64); 2]> {
        let (dx, dy) = (b.x - self.x, b.y - self.y);
        let d = dx.hypot(dy);
        if d == 0. || d > self.r + b.r || d < (self.r - b.r).abs() {
            return None;
        }
        let t = 0.5 * (d + (self.r - b.r) * (self.r + b.r) / d);
        let w = ((self.r - t) * (self.r + t)).max(0.).sqrt();
        Some([-w, w].map(|v| {
            (
                self.x + (t * dx - v * dy) / d,
                self.y + (t * dy + v * dx) / d,
            )
        }))
    }

    pub(super) fn split_at_contacts(circles: &[Self], split: usize, ss: &mut Vec<f64>) {
        let (a, b) = circles.split_at(split);
        for &p in a {
            for &q in b {
                if let Some(pts) = p.meets(q) {
                    ss.extend(pts.map(|(x, _)| x));
                }
            }
        }
    }

    fn correction(self, (lo, hi): Span, x: f64, y: f64, short_chords: bool) -> Option<f64> {
        let y = y - self.y;
        // Two nearly tangent circles may be less than a nanometre
        // apart. Only attribute an endpoint to this circle within the
        // rounding error of the coordinate subtraction.
        let roundoff = if short_chords {
            64. * f64::EPSILON * (self.y.abs() + self.x.abs() + self.r).max(1.)
        } else {
            // General trimmed ray hits carry the kernel's geometric tolerance.
            1e-9
        };
        if ((x - self.x).hypot(y) - self.r).abs() > roundoff {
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
    short_chords: bool,
) -> Pair {
    // Merging by a fraction of the whole sweep can erase a disk
    // near a cone apex. Keep every distinct circular endpoint.
    let breaks = if short_chords {
        sorted_breaks(range, breaks, 0.)
    } else {
        integration_breaks(range, breaks)
    };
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
                    .find_map(|c| c.correction((lo, hi), x, y, short_chords))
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

// A tangency between two circular sections lies on their line of
// centres. In that vertical plane every meridian is a line or a
// circle. Keep both sides of each axis, even outside the face trim.
#[derive(Clone, Copy)]
enum Meridian {
    Arc(Circle),
    Line { x: f64, h: f64, slope: f64 },
}

impl Meridian {
    fn of(s: &Surface, z: V3, sign: f64) -> Option<(V3, Self)> {
        let (f, radius, slope) = match *s {
            Surface::Sphere { frame, radius } => {
                return Some((
                    frame.origin,
                    Self::Arc(Circle {
                        x: 0.,
                        y: dot(frame.origin, z),
                        r: radius,
                    }),
                ));
            }
            Surface::Torus {
                frame,
                major,
                minor,
            } if norm(cross(z, frame.z)) < PARALLEL => {
                return Some((
                    frame.origin,
                    Self::Arc(Circle {
                        x: sign * major,
                        y: dot(frame.origin, z),
                        r: minor,
                    }),
                ));
            }
            Surface::Cone {
                frame,
                radius,
                semi_angle,
            } => (frame, radius, semi_angle.tan()),
            Surface::Cylinder { frame, radius } => (frame, radius, 0.),
            _ => return None,
        };
        (norm(cross(z, f.z)) < PARALLEL).then_some((
            f.origin,
            Self::Line {
                x: sign * radius,
                h: dot(f.origin, z),
                slope: sign * slope * dot(z, f.z),
            },
        ))
    }

    fn shifted(self, d: f64) -> Self {
        match self {
            Self::Arc(c) => Self::Arc(Circle { x: c.x + d, ..c }),
            Self::Line { x, h, slope } => Self::Line { x: x + d, h, slope },
        }
    }

    fn contacts(self, other: Self, hs: &mut Vec<f64>) {
        match (self, other) {
            (Self::Arc(a), Self::Arc(b)) => {
                if let Some(pts) = a.meets(b) {
                    hs.extend(pts.map(|(_, h)| h));
                }
            }
            (Self::Arc(c), Self::Line { x, h, slope })
            | (Self::Line { x, h, slope }, Self::Arc(c)) => {
                let len = slope.hypot(1.);
                let dist = (x - c.x + slope * (c.y - h)) / len;
                if dist.abs() <= c.r {
                    let mid = c.y - dist * slope / len;
                    let half = ((c.r - dist) * (c.r + dist)).sqrt() / len;
                    hs.extend([mid - half, mid + half]);
                }
            }
            (
                Self::Line { x, h, slope },
                Self::Line {
                    x: u,
                    h: v,
                    slope: t,
                },
            ) => {
                if slope != t {
                    hs.push(h + (u - x + t * (h - v)) / (slope - t));
                }
            }
        }
    }
}

fn meridian_contacts(one: &Surface, two: &Surface, z: V3, hs: &mut Vec<f64>) -> Option<()> {
    for i in [-1., 1.] {
        let (p, a) = Meridian::of(one, z, i)?;
        for j in [-1., 1.] {
            let (q, b) = Meridian::of(two, z, j)?;
            a.contacts(b.shifted(norm(cross(sub(q, p), z))), hs);
        }
    }
    Some(())
}

/// Adds the heights where outlines meet, seen along the lines: circles of the cylinders that run
/// that way, and the sides of the strips the others show as.
pub(super) fn outline_meets(a: &Side<'_>, b: &Side<'_>, frame: Frame, hs: &mut Vec<f64>) {
    let Frame { x, y, z, .. } = frame;
    let (mut circles, mut lines) = (Vec::new(), Vec::new());
    for s in faces(a).chain(faces(b)) {
        let Surface::Cylinder { frame: c, radius } = *s else {
            continue;
        };
        if let Some(n) = unit(cross(c.z, y)).filter(|_| norm(cross(c.z, y)) > PARALLEL) {
            let at = dot(c.origin, n);
            lines.extend([-radius, radius].map(|r| (dot(n, x), dot(n, z), at + r)));
        } else {
            circles.push(Circle {
                x: dot(c.origin, x),
                y: dot(c.origin, z),
                r: radius,
            });
        }
    }
    for (i, &(p, q, d)) in lines.iter().enumerate() {
        for c in &circles {
            let off = d - p * c.x - q * c.y;
            if off.abs() < c.r {
                let half = ((c.r - off) * (c.r + off)).sqrt();
                hs.extend([-half, half].map(|t| c.y + q * off + p * t));
            }
        }
        for &(u, v, e) in &lines[..i] {
            let det = p * v - q * u;
            if det.abs() > PARALLEL {
                hs.push((p * e - u * d) / det);
            }
        }
    }
    for (i, a) in circles.iter().enumerate() {
        for b in &circles[..i] {
            if let Some(points) = a.meets(*b) {
                hs.extend(points.map(|(_, h)| h));
            }
        }
    }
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
            // Along the drill, the ball projects to a disk. The two
            // circles meet exactly where a strip edge reaches the disk.
            if let (
                Surface::Cylinder {
                    frame: c,
                    radius: r,
                },
                Surface::Sphere {
                    frame: b,
                    radius: s,
                },
            )
            | (
                Surface::Sphere {
                    frame: b,
                    radius: s,
                },
                Surface::Cylinder {
                    frame: c,
                    radius: r,
                },
            ) = (one, two)
                && norm(cross(c.z, frame.y)) < PARALLEL
            {
                let disk = |p, r| Circle {
                    x: dot(frame.x, p),
                    y: dot(frame.z, p),
                    r,
                };
                if let Some(pts) = disk(c.origin, *r).meets(disk(b.origin, *s)) {
                    hs.extend(pts.map(|(_, h)| h));
                }
                continue;
            }
            let (
                Surface::Cylinder {
                    frame: c,
                    radius: r,
                },
                Surface::Cylinder {
                    frame: q,
                    radius: r2,
                },
            ) = (one, two)
            else {
                meridian_contacts(one, two, frame.z, hs)?;
                continue;
            };
            if norm(cross(q.z, c.z)) >= PARALLEL {
                return None;
            }
            let (r, r2, q) = (*r, *r2, q.origin);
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
