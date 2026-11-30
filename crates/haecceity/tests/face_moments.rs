//! Face moments: the area, centroid and second moments of faces whose values are known
//! independently, in more than one placement, and every analytic face of named parts against an
//! integration independent of `mass.rs`'s boundary walk ([`green_moments`]).

mod common;

use haecceity::Part;
use haecceity::geom::{Frame, Surface};
use haecceity::sampling::edge_interval;
use haecceity::step::read_step_file;

/// The three S1 pcurves of #17 delimit a triangle on the file's degree-(1,6)
/// spline. Tensor Gauss integration of the surface Jacobian, position and
/// centred tensor on that triangle gives these references at orders 8, 16
/// and 32. Both placements must retain the selected area and all its moments.
#[test]
fn tiny_declared_spline_triangle_keeps_its_moments_away_from_the_origin() {
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let part = read_step_file(&dir.join("cadgenbench/threaded_connector_109.step")).unwrap();
    assert_eq!(part.face_source(0).unwrap().entity, 17);
    let origin = [51.56, 0.04771, 367.61423];
    let placed = part
        .transformed(&[
            [1., 0., 0., -origin[0]],
            [0., 1., 0., -origin[1]],
            [0., 0., 1., -origin[2]],
        ])
        .unwrap();
    let centre = [51.559984959625815, 0.04771000100467721, 367.61422777543277];
    let tensor = [
        [9.47942887e-19, -7.74988935e-17, -1.51942339e-18],
        [-7.74988935e-17, 1.8015568032873e-14, 3.53208562e-16],
        [-1.51942339e-18, 3.53208562e-16, 6.92491561e-18],
    ];
    for (p, offset) in [(&part, [0.; 3]), (&placed, origin)] {
        let m = p.face_moments(0).expect("selected triangle has moments");
        assert!((m.area / 3.307124882796035e-8 - 1.).abs() < 1e-8);
        assert!((m.area / p.face_mass(0).unwrap()[0] - 1.).abs() < 1e-8);
        for (i, row) in tensor.iter().enumerate() {
            assert!((m.centroid[i] - (centre[i] - offset[i])).abs() < 1e-9);
            for (got, want) in m.second_moments[i].iter().zip(row) {
                assert!((got / want - 1.).abs() < 1e-6, "{got} vs {want}");
            }
        }
    }
}

/// cgb217 face 29 (`#2586`, a B-spline surface carrying a band whose own seam is not its closed
/// surface's seam) had no moments at specify-core-rust's pin (a16d7af; the walk across the
/// surface's seam came with f0e2104). The kernel integrates the region the 3D edges bound, which
/// independent Green's-theorem and slice integrations both put at 49.92958114.
#[test]
fn cgb217_face_29_has_moments() {
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let part = read_step_file(&dir.join("cadgenbench_inputs/cgb217.step.gz")).unwrap();
    assert_eq!(part.face_source(29).map(|s| s.entity), Some(2586));
    let m = part.face_moments(29).expect("cgb217 face 29 has moments");
    assert!((m.area - 49.92958114).abs() <= 1e-7 * 49.93, "{}", m.area);
}

/// An analytic surface as p(u, v) = o + ρ(v)(cos u X + sin u Y) + h(v) Z with area density
/// w(v), or a plane (p = o + uX + vY, w = 1): what [`green_moments`] integrates in closed form
/// along u.
enum Revolved {
    Plane(Frame),
    Round {
        frame: Frame,
        rho: Box<dyn Fn(f64) -> f64>,
        h: Box<dyn Fn(f64) -> f64>,
        w: Box<dyn Fn(f64) -> f64>,
    },
}

fn revolved(surface: &Surface) -> Option<Revolved> {
    Some(match *surface {
        Surface::Plane { frame } => Revolved::Plane(frame),
        Surface::Cylinder { frame, radius } => Revolved::Round {
            frame,
            rho: Box::new(move |_| radius),
            h: Box::new(|v| v),
            w: Box::new(move |_| radius.abs()),
        },
        Surface::Cone {
            frame,
            radius,
            semi_angle,
        } => {
            let (s, c) = semi_angle.sin_cos();
            Revolved::Round {
                frame,
                rho: Box::new(move |v| radius + v * s),
                h: Box::new(move |v| v * c),
                w: Box::new(move |v| (radius + v * s).abs()),
            }
        }
        Surface::Sphere { frame, radius } => Revolved::Round {
            frame,
            rho: Box::new(move |v| radius * v.cos()),
            h: Box::new(move |v| radius * v.sin()),
            w: Box::new(move |v| radius * radius * v.cos().abs()),
        },
        Surface::Torus {
            frame,
            major,
            minor,
        } => Revolved::Round {
            frame,
            rho: Box::new(move |v| major + minor * v.cos()),
            h: Box::new(move |v| minor * v.sin()),
            w: Box::new(move |v| (minor * (major + minor * v.cos())).abs()),
        },
        _ => return None,
    })
}

/// ∫ from a to b of `f` (each component), by 20-point Gauss–Legendre on pieces at most 0.05
/// long.
fn line_integral<const N: usize>(a: f64, b: f64, f: impl Fn(f64) -> [f64; N]) -> [f64; N] {
    // Nodes and weights of the 20-point rule on [-1, 1], from the 10 positive ones.
    const X: [f64; 10] = [
        0.076_526_521_133_497_33,
        0.227_785_851_141_645_08,
        0.373_706_088_715_419_56,
        0.510_867_001_950_827_1,
        0.636_053_680_726_515,
        0.746_331_906_460_150_8,
        0.839_116_971_822_218_8,
        0.912_234_428_251_326,
        0.963_971_927_277_913_8,
        0.993_128_599_185_094_9,
    ];
    const W: [f64; 10] = [
        0.152_753_387_130_725_85,
        0.149_172_986_472_603_75,
        0.142_096_109_318_382_05,
        0.131_688_638_449_176_63,
        0.118_194_531_961_518_42,
        0.101_930_119_817_240_44,
        0.083_276_741_576_704_75,
        0.062_672_048_334_109_06,
        0.040_601_429_800_386_94,
        0.017_614_007_139_152_12,
    ];
    let pieces = (((b - a).abs() / 0.05).ceil() as usize).max(1);
    let mut sum = [0.0; N];
    for k in 0..pieces {
        let (lo, hi) = (
            a + (b - a) * k as f64 / pieces as f64,
            a + (b - a) * (k + 1) as f64 / pieces as f64,
        );
        let (mid, half) = (0.5 * (lo + hi), 0.5 * (hi - lo));
        for i in 0..10 {
            for s in [-1.0, 1.0] {
                let y = f(mid + s * half * X[i]);
                for n in 0..N {
                    sum[n] += W[i] * half * y[n];
                }
            }
        }
    }
    sum
}

/// An integration of the face independent of `mass.rs`'s boundary walk, for the analytic
/// surfaces: [area, cx, cy, cz] by Green's theorem along each loop's edge curves sampled at
/// `n` + 1 points each (curve parameters evenly spaced, each sample's parameters by the
/// surface's closed-form inversion, consecutive samples joined straight in parameter space),
/// the inner integral in closed form along u (∮ G dv, G = ∫ from 0 to u of w·(1, p) du) or,
/// where a loop runs round u, numerically along v from a pole or apex if the face meets one
/// (−∮ H du, H = ∫ w·(1, p) dv), each straight piece by Simpson's rule. `None` on freeform
/// surfaces, where loops run round both parameters, where a loop does not close in parameter
/// space after unwrapping (a pole the walk cannot cross), where the face closes at a pole or apex
/// it does not name, where it has no edge loop, or where its loops run against its sense on an
/// open surface.
fn green_moments(part: &Part, face: usize, n: usize) -> Option<[f64; 4]> {
    let surface = &part.faces[face].surface;
    let kind = revolved(surface)?;
    let (pu, pv) = surface.periodic();
    let turn = std::f64::consts::TAU;
    let mut loops: Vec<Vec<(f64, f64)>> = Vec::new();
    let (mut winds_u, mut winds_v) = (false, false);
    // Loops that run round u, and the v of a pole or apex the face declares as a vertex loop.
    let (mut round_u, mut pole) = (0, None);
    for lp in &part.faces[face].loops {
        if lp.edges.is_empty() {
            if let Some(p) = lp.vertex {
                pole = Some(surface.parameters(p, None)?.1);
            }
            continue;
        }
        let mut points: Vec<(f64, f64)> = Vec::new();
        for &(e, forward) in &lp.edges {
            let ed = &part.edges[e];
            let (mut t0, mut t1) =
                edge_interval(&ed.curve, ed.start, ed.end, ed.same_sense, ed.is_closed());
            if !forward {
                std::mem::swap(&mut t0, &mut t1);
            }
            for i in 0..=n {
                let t = t0 + (t1 - t0) * i as f64 / n as f64;
                let (mut u, mut v) = surface.parameters(ed.curve.value(t), None)?;
                if let Some(&(lu, lv)) = points.last() {
                    if pu {
                        u = haecceity::geom::nearest_turn(u, lu);
                    }
                    if pv {
                        v = haecceity::geom::nearest_turn(v, lv);
                    }
                }
                points.push((u, v));
            }
        }
        let (first, last) = (points[0], points[points.len() - 1]);
        let (du, dv) = (last.0 - first.0, last.1 - first.1);
        let whole = |d: f64, periodic: bool| {
            if d.abs() < 1e-6 {
                Some(false)
            } else if periodic && (d.abs() - turn).abs() < 1e-6 {
                Some(true)
            } else {
                None
            }
        };
        let round = whole(du, pu)?;
        round_u += usize::from(round);
        winds_u |= round;
        winds_v |= whole(dv, pv)?;
        loops.push(points);
    }
    // No edge loop (a whole sphere bounded by a vertex loop alone) leaves nothing to integrate.
    if loops.is_empty() || winds_u && winds_v {
        return None;
    }
    // The integrand's components: w and w·p, from p's parts along o, X and Y (or cos u X +
    // sin u Y), and Z.
    let mut sum = [0.0; 4];
    match &kind {
        Revolved::Plane(f) => {
            // w = 1, p = o + uX + vY: G = (u, u·o + u²/2 X + uv Y).
            let g = |u: f64, v: f64| -> [f64; 4] {
                std::array::from_fn(|k| {
                    if k == 0 {
                        u
                    } else {
                        u * f.origin[k - 1] + 0.5 * u * u * f.x[k - 1] + u * v * f.y[k - 1]
                    }
                })
            };
            for points in &loops {
                for w in points.windows(2) {
                    let (a, b) = (w[0], w[1]);
                    let m = (0.5 * (a.0 + b.0), 0.5 * (a.1 + b.1));
                    let (ga, gm, gb) = (g(a.0, a.1), g(m.0, m.1), g(b.0, b.1));
                    for k in 0..4 {
                        sum[k] += (ga[k] + 4.0 * gm[k] + gb[k]) / 6.0 * (b.1 - a.1);
                    }
                }
            }
        }
        Revolved::Round { frame, rho, h, w } => {
            let point = |u: f64, v: f64| -> [f64; 3] {
                std::array::from_fn(|k| {
                    frame.origin[k]
                        + rho(v) * (u.cos() * frame.x[k] + u.sin() * frame.y[k])
                        + h(v) * frame.z[k]
                })
            };
            // The formula's point must be the surface's.
            let (u0, v0) = loops[0][0];
            let (q, s) = (point(u0, v0), surface.value(u0, v0));
            if (0..3).any(|k| (q[k] - s[k]).abs() > 1e-9 * (1.0 + s[k].abs())) {
                return None;
            }
            if winds_u {
                // H(u, v) = A(v) o + B(v)(cos u X + sin u Y) + C(v) Z with A = ∫ w, B = ∫ wρ,
                // C = ∫ wh from v_ref: a pole or apex the face meets, where H must vanish, else
                // the lowest v.
                let vs = loops.iter().flatten().map(|p| p.1);
                let low = vs.clone().fold(f64::INFINITY, f64::min);
                let reference = pole.or_else(|| {
                    loops
                        .iter()
                        .flatten()
                        .find(|p| rho(p.1).abs() < 1e-9)
                        .map(|p| p.1)
                });
                // An odd number of loops round u leaves the face closing at a pole or apex; when
                // the face names none, which side it lies on is not known here.
                if round_u % 2 == 1 && reference.is_none() {
                    return None;
                }
                let reference = reference.unwrap_or(low);
                let hv = |u: f64, v: f64| -> [f64; 4] {
                    let [a, b, c] =
                        line_integral(reference, v, |t| [w(t), w(t) * rho(t), w(t) * h(t)]);
                    std::array::from_fn(|k| {
                        if k == 0 {
                            a
                        } else {
                            let k = k - 1;
                            a * frame.origin[k]
                                + b * (u.cos() * frame.x[k] + u.sin() * frame.y[k])
                                + c * frame.z[k]
                        }
                    })
                };
                for points in &loops {
                    for p in points.windows(2) {
                        let (a, b) = (p[0], p[1]);
                        let m = (0.5 * (a.0 + b.0), 0.5 * (a.1 + b.1));
                        let (ha, hm, hb) = (hv(a.0, a.1), hv(m.0, m.1), hv(b.0, b.1));
                        for k in 0..4 {
                            sum[k] -= (ha[k] + 4.0 * hm[k] + hb[k]) / 6.0 * (b.0 - a.0);
                        }
                    }
                }
            } else {
                // G(u, v) = w(v)·(u, u o + ρ(v)(sin u X + (1 − cos u) Y) + u h(v) Z).
                let gv = |u: f64, v: f64| -> [f64; 4] {
                    let (wv, r, hh) = (w(v), rho(v), h(v));
                    std::array::from_fn(|k| {
                        if k == 0 {
                            wv * u
                        } else {
                            let k = k - 1;
                            wv * (u * frame.origin[k]
                                + r * (u.sin() * frame.x[k] + (1.0 - u.cos()) * frame.y[k])
                                + u * hh * frame.z[k])
                        }
                    })
                };
                for points in &loops {
                    for p in points.windows(2) {
                        let (a, b) = (p[0], p[1]);
                        let m = (0.5 * (a.0 + b.0), 0.5 * (a.1 + b.1));
                        let (ga, gm, gb) = (gv(a.0, a.1), gv(m.0, m.1), gv(b.0, b.1));
                        for k in 0..4 {
                            sum[k] += (ga[k] + 4.0 * gm[k] + gb[k]) / 6.0 * (b.1 - a.1);
                        }
                    }
                }
            }
        }
    }
    // Each loop is walked as the file orients it (holes against the outer loop), so the total
    // is the area with the sign of the face's sense against the surface's: positive unless the
    // face is reversed. On a closed surface (a sphere or torus) a total of the other sign means
    // the loops, unwrapped, enclosed the rest of the surface (a lune or band whose parameter
    // range could be read either way round), and the face is the whole surface less that.
    // Elsewhere it means misoriented loops, which this integration cannot read.
    let sense = if part.faces[face].reversed { -1.0 } else { 1.0 };
    let mut total: [f64; 4] = std::array::from_fn(|k| sum[k] * sense);
    if total[0] < 0.0 {
        let (frame, whole) = match *surface {
            Surface::Sphere { frame, radius } => (frame, 2.0 * turn * radius * radius),
            Surface::Torus {
                frame,
                major,
                minor,
            } => (frame, (turn * turn * major * minor).abs()),
            _ => return None,
        };
        total[0] += whole;
        for k in 0..3 {
            total[k + 1] += whole * frame.origin[k];
        }
    }
    let area = total[0];
    (area > 0.0).then(|| [area, total[1] / area, total[2] / area, total[3] / area])
}

/// [`green_moments`] with 2000 and 4000 samples per edge, extrapolated (the chords' error falls
/// with the square of the spacing): the estimate and, as its error, the largest change the
/// extrapolation made, scaled as an area or centroid is compared.
fn green_evidence(part: &Part, face: usize) -> Option<([f64; 4], f64)> {
    let coarse = green_moments(part, face, 2000)?;
    let fine = green_moments(part, face, 4000)?;
    let best: [f64; 4] = std::array::from_fn(|k| fine[k] + (fine[k] - coarse[k]) / 3.0);
    let error = (0..4)
        .map(|k| {
            let scale = if k == 0 {
                best[0].abs()
            } else {
                best[k].abs().max(1.0)
            };
            (best[k] - fine[k]).abs() / scale
        })
        .fold(0.0, f64::max);
    Some((best, error))
}

/// Specify-core's agreement: the area within 1e-6 relative, each centroid coordinate within 1e-6
/// of the larger of its magnitude and 1 mm.
const RELATIVE: f64 = 1e-6;
/// The largest change [`green_evidence`]'s extrapolation may make: to leading order the error of
/// the 4000-sample integration itself, so even unextrapolated it would meet [`RELATIVE`].
const CONVERGED: f64 = RELATIVE;

/// The largest difference between `got` and `want` = [area, cx, cy, cz], scaled as [`RELATIVE`]
/// compares them.
fn difference(got: &[f64; 4], want: &[f64; 4]) -> f64 {
    let area = (got[0] - want[0]).abs() / want[0].abs();
    (1..4)
        .map(|k| (got[k] - want[k]).abs() / want[k].abs().max(1.0))
        .fold(area, f64::max)
}

/// Committed NIST parts (`tests/fixtures/ap242/nist`) with, per part, the floor on the faces
/// [`green_evidence`] checks (all it checks today, so the check cannot quietly shrink):
///
/// - CTC-01, 117 faces: 56 planes (7 with hole loops), 57 cylinders (seamed bores), 4 cones;
///   all 117 checked.
/// - FTC-06, 187 faces: 71 planes (24 with hole loops), 88 cylinders, 8 cones, 8 spheres (face
///   12 a lune running pole to pole whose u range reads either way round), 12 tori; all 187
///   checked.
/// - FTC-11, 42 faces: 26 planes, 12 cylinders, 4 tori (face 3 a band round u whose v range
///   reads either way round); 22 checked. The 10 planes and 10 cylinders skipped are the small
///   raised features' walls, whose loops do not close in parameter space: their top edges'
///   curves miss the edges' vertices by about 3 µm (face 10's line runs at z 0.43, its end
///   vertex at 0.42625), a gap the Green walk joins by nothing.
/// - STC-06, 144 faces: 71 planes, 58 cylinders, 4 cones (2 closing at an apex the file names as
///   a vertex loop), 5 spheres, 6 tori; 141 checked. The 3 spheres skipped are caps closing at a
///   pole the file does not name, so which side of their loop they lie on is not read here.
const PARTS: [(&str, usize); 4] = [
    ("ap242/nist/nist_ctc_01_asme1_ap242-e1.stp.gz", 117),
    ("ap242/nist/nist_ftc_06_asme1_ap242-e2.stp.gz", 187),
    ("ap242/nist/nist_ftc_11_asme1_ap242-e3.stp.gz", 22),
    ("ap242/nist/nist_stc_06_asme1_ap242-e3.stp.gz", 141),
];

/// [`Part::face_moments`] area and centroid against [`green_evidence`] on every face of
/// [`PARTS`] it can integrate, within [`RELATIVE`]. Faces it cannot (freeform, loops round both
/// parameters, loops that do not close, a pole the face does not name) are counted as skipped.
/// The tolerance: Simpson's rule on each straight piece is exact, or nearly, for the integrands
/// (cubic in the piece's parameter on planes, cylinders and cones; smooth over pieces of
/// 2π/4000 elsewhere), and the inner line integrals are 20-point Gauss–Legendre on 0.05 pieces,
/// so the error is the chords' departure from the edge curves in parameter space, O(1/n²): at
/// most 4.2e-7 (scaled as compared) at 4000 samples on these parts, the extrapolation's largest
/// change, which [`CONVERGED`] holds within the tolerance. Extrapolated, the largest difference
/// from the kernel is 5.6e-8, so specify-core's 1e-6 holds with an order of magnitude to spare.
#[test]
fn face_moments_match_an_independent_green_integration() {
    let dir = common::fixtures();
    let parts: Vec<Part> =
        common::parallel::map(&PARTS, |(file, _)| read_step_file(&dir.join(file)).unwrap());
    let jobs: Vec<(usize, usize)> = parts
        .iter()
        .enumerate()
        .flat_map(|(i, p)| (0..p.faces.len()).map(move |f| (i, f)))
        .collect();
    let outcomes = common::parallel::map(&jobs, |&(i, f)| {
        let part = &parts[i];
        let (best, error) = green_evidence(part, f)?;
        let got = part
            .face_moments(f)
            .map(|m| [m.area, m.centroid[0], m.centroid[1], m.centroid[2]]);
        Some((got, best, error))
    });
    let mut problems = Vec::new();
    let mut checked = vec![0; PARTS.len()];
    let (mut worst, mut worst_error) = (0.0_f64, 0.0_f64);
    for (&(i, f), outcome) in jobs.iter().zip(outcomes) {
        let Some((got, best, error)) = outcome else {
            continue;
        };
        checked[i] += 1;
        let file = PARTS[i].0;
        let kind = parts[i].faces[f].surface.kind();
        worst_error = worst_error.max(error);
        if error > CONVERGED {
            problems.push(format!(
                "{file} face {f} ({kind:?}): green unconverged, {error:e}"
            ));
        }
        let Some(got) = got else {
            problems.push(format!(
                "{file} face {f} ({kind:?}): no moments, green {best:?}"
            ));
            continue;
        };
        let d = difference(&got, &best);
        worst = worst.max(d);
        if d > RELATIVE {
            problems.push(format!(
                "{file} face {f} ({kind:?}): {got:?} vs green {best:?}, {d:e}"
            ));
        }
    }
    for (i, &(file, floor)) in PARTS.iter().enumerate() {
        let faces = parts[i].faces.len();
        eprintln!("{file}: {} of {faces} faces checked", checked[i]);
        if checked[i] < floor {
            problems.push(format!(
                "{file}: {} faces checked, floor {floor}",
                checked[i]
            ));
        }
    }
    eprintln!("largest difference {worst:e}, largest extrapolation {worst_error:e}");
    assert!(
        problems.is_empty(),
        "{} problems:\n{}",
        problems.len(),
        problems.join("\n")
    );
}
