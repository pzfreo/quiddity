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

/// The strip closing one edge use: quadrature nodes (point, area element dA·n), the area
/// element oriented as the strip closes the face's copy of the edge walked the way its loop
/// lists it.
#[derive(Debug)]
pub(crate) struct Strip {
    /// The point the nodes are measured from (the edge's start): the strip is the difference
    /// of two curves a tolerance apart, which world coordinates far out would round away.
    origin: V3,
    /// Its rulings: the copy's point B, the ruling D from it to the edge, and their motions
    /// times the quadrature weight along the edge. Empty for a negligible strip.
    rulings: Vec<[V3; 4]>,
    /// ½∫ B × dB along the face's copy B of the edge, about the world origin, the way the loop
    /// lists it: the copy's share of the face's area vector (Stokes).
    rim: V3,
    /// The strip's own area vector ∫ dA·n.
    area: V3,
    /// Whether the copy's greatest distance from the edge's 3D curve is within the round-off of
    /// the strip's world coordinates: the copy is the edge, and its strip is noise.
    negligible: bool,
}

/// One face's strips, per loop, per edge use in the loop's order; `None` where the copy the
/// face integrated cannot be rebuilt.
#[derive(Debug, Default)]
pub(crate) struct FaceStrips(pub(crate) Vec<Vec<Option<Strip>>>);

/// A shell's closing strips, each with the sign that orients it outward.
pub(super) type Closure<'a> = Vec<(f64, &'a Strip)>;

impl Strip {
    /// The quadrature nodes (point less `reference`, area element), three across each ruling.
    pub(super) fn nodes(&self, reference: V3) -> impl Iterator<Item = (V3, V3)> + '_ {
        let shift = geom::sub(self.origin, reference);
        self.rulings.iter().flat_map(move |&[b, d, db, dd]| {
            let b = geom::add(b, shift);
            ACROSS.iter().map(move |&(s, ws)| {
                let along = geom::add(db, geom::scale(dd, s));
                (
                    geom::add(b, geom::scale(d, s)),
                    geom::scale(geom::cross(d, along), ws),
                )
            })
        })
    }

    /// The strip ruled from the copy B to the edge C, over the parameter cuts `ts` in the order
    /// the loop walks them; `at(t)` gives (B, B', C, C') about `origin`.
    fn ruled(
        origin: V3,
        ts: &[f64],
        mut at: impl FnMut(f64) -> Option<(V3, V3, V3, V3)>,
    ) -> Option<Strip> {
        let (mut rulings, mut rim, mut chord, mut width) = (Vec::new(), [0.0; 3], [0.0; 3], 0.0f64);
        let mut area = [0.0; 3];
        let mut reach = origin.iter().map(|x| x.abs()).fold(0.0, f64::max);
        for w in ts.windows(2) {
            let (half, centre) = (0.5 * (w[1] - w[0]), 0.5 * (w[1] + w[0]));
            // The embedded 10-point Gauss rule: the strip's flux is wanted to a few digits.
            for &(x, _, wg) in kronrod_nodes().iter().filter(|n| n.2 != 0.0) {
                let (b, db, c, dc) = at(centre + half * x)?;
                let weight = wg * half;
                let (d, dd) = (geom::sub(c, b), geom::sub(dc, db));
                width = width.max(geom::norm(d));
                reach = reach.max(geom::norm(geom::add(origin, b)));
                rim = geom::add(rim, geom::scale(geom::cross(b, db), 0.5 * weight));
                chord = geom::add(chord, geom::scale(db, weight));
                let (db, dd) = (geom::scale(db, weight), geom::scale(dd, weight));
                area = geom::add(area, geom::cross(d, geom::add(db, geom::scale(dd, 0.5))));
                rulings.push([b, d, db, dd]);
            }
        }
        let rim = geom::add(rim, geom::scale(geom::cross(origin, chord), 0.5));
        let finite = rulings.iter().flatten().flatten().all(|x| x.is_finite());
        let negligible = width <= ROUND_OFF * reach;
        if negligible {
            rulings = Vec::new();
        }
        (finite && width.is_finite() && rim.iter().all(|x| x.is_finite())).then_some(Strip {
            origin,
            rulings,
            rim,
            area,
            negligible,
        })
    }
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
            .get_or_init(|| Box::new(self.compute_face_strips(face)))
    }

    fn compute_face_strips(&self, face: usize) -> FaceStrips {
        let fc = &self.faces[face];
        // The copies are the ones the published mass integrated.
        if self.raw_face_terms(face).is_none() {
            return FaceStrips::default();
        }
        let method = self.cache[face].mass.get().map(|m| m.method);
        let boundary = match method {
            Some(BoundaryMethod::Declared) => self.declared_boundary(face),
            _ => None,
        };
        let certified = match method {
            Some(BoundaryMethod::CertifiedPatch) => self.certified_paths(face),
            _ => None,
        };
        FaceStrips(
            fc.loops
                .iter()
                .enumerate()
                .map(|(i, lp)| {
                    lp.edges
                        .iter()
                        .enumerate()
                        .map(|(k, &(e, forward))| {
                            if let Some(paths) = certified {
                                // The certified patch walks its one loop's pcurves in order.
                                let (pc, a, b) = paths.get(k).filter(|_| i == 0)?;
                                return self.certified_strip(face, e, pc, (*a, *b));
                            }
                            let trim = boundary.and_then(|b| b.edges.get(&e));
                            self.strip(face, e, forward, trim)
                        })
                        .collect()
                })
                .collect(),
        )
    }

    /// The strip of edge `e`, walked `forward` by `face`, whose copy is `trim` lifted onto the
    /// face's surface, or the edge's foot points on it.
    fn strip(
        &self,
        face: usize,
        e: usize,
        forward: bool,
        trim: Option<&EdgeTrim>,
    ) -> Option<Strip> {
        let ed = &self.edges[e];
        let (ea, eb) = edge_interval(&ed.curve, ed.start, ed.end, ed.same_sense, ed.is_closed());
        let (ta, tb) = trim.map_or((ea, eb), |c| c.interval);
        let (t0, t1) = if forward { (ta, tb) } else { (tb, ta) };
        let origin = ed.start;
        let world = &self.faces[face].surface;
        let surface = translated_surface(world, origin)?;
        let curve = translated_curve(&ed.curve, origin);
        let spans = closed_spans(&surface);
        let ts = match trim {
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
        let mut hint = None;
        Strip::ruled(origin, &ts, |t| {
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
            let (u, v) = foot(&surface, spans, c, hint, None)?;
            hint = Some((u, v));
            let (u, v) = wrap_closed(&surface, spans, (u, v));
            let (b, su, sv) = point_and_partials(&surface, u, v);
            let normal = geom::cross(su, sv);
            let nn = geom::dot(normal, normal);
            if nn.is_nan() || nn <= 0.0 {
                return None;
            }
            // The foot's motion is the edge's, less its part along the normal (to first order in
            // the strip's width).
            let db = geom::sub(dc, geom::scale(normal, geom::dot(dc, normal) / nn));
            Some((b, db, c, dc))
        })
    }

    /// The strip of edge `e` whose copy is the certified patch's pcurve `pc` over `(a, b)`, the
    /// way its loop walks it, on the face's spline. The pcurve shares the edge's parameter
    /// (its ends were matched to the edge's).
    fn certified_strip(
        &self,
        face: usize,
        e: usize,
        pc: &Curve,
        (a, b): (f64, f64),
    ) -> Option<Strip> {
        let origin = self.edges[e].start;
        let surface = translated_surface(&self.faces[face].surface, origin)?;
        let curve = translated_curve(&self.edges[e].curve, origin);
        let ts = curve_cuts(&surface, pc, a, b)?;
        Strip::ruled(origin, &ts, |t| {
            let q = pc.value(t);
            let dq = pc.derivative(t);
            let (bp, su, sv) = point_and_partials(&surface, q[0], q[1]);
            let db = geom::add(geom::scale(su, dq[0]), geom::scale(sv, dq[1]));
            nearest_on(&curve, t, bp, db)
        })
    }

    /// The strips closing the shell `faces`, each signed outward; `None` where the shell cannot
    /// be closed, and its faces' flux stands alone as before #670:
    /// - an edge not used exactly twice by its faces (an open or non-manifold shell; a seam,
    ///   used twice by one face, needs no strip: its two copies are one curve);
    /// - a loop whose reading in the shell is ambiguous, or an edge whose two uses do not run
    ///   opposite ways as read;
    /// - a copy that cannot be rebuilt;
    /// - no face whose area vector shows which way its integration took its loops, or two
    ///   that disagree;
    /// - every strip is round-off: the shell is closed as written.
    pub(super) fn shell_closure(&self, faces: &[usize]) -> Option<Closure<'_>> {
        let readings = self.loop_readings();
        // Ordered by edge, so the closure sums in the same order every time.
        let mut uses: std::collections::BTreeMap<usize, Vec<(usize, usize, usize, bool)>> =
            std::collections::BTreeMap::new();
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
        let reading = |f: usize, i: usize| match readings.get(f)?.get(i)? {
            LoopReading::AsWritten => Some(1.0),
            LoopReading::Reversed => Some(-1.0),
            LoopReading::Ambiguous => None,
        };
        // The shell's structure first, so a shell that cannot be closed builds no strips.
        let mut pairs = Vec::new();
        for list in uses.values() {
            match list.as_slice() {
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
        let mut strips = Vec::new();
        for &(f, i, k, _) in pairs.into_iter().flatten() {
            let strip = self.face_strips(f).0.get(i)?.get(k)?.as_ref()?;
            strips.push((f, reading(f, i)?, strip));
        }
        if strips.is_empty() {
            return None;
        }
        // Which way the integrations took the loops the shell reads: the faces' area vectors
        // against their copies' rims (Stokes), from each face whose area vector decides it.
        let mut rims: std::collections::BTreeMap<usize, V3> = Default::default();
        for &(f, sign, strip) in &strips {
            let rim = rims.entry(f).or_insert([0.0; 3]);
            *rim = geom::add(*rim, geom::scale(strip.rim, sign));
        }
        let mut way = None;
        for (&f, &rim) in &rims {
            let [area, _, nx, ny, nz] = self.face_terms(f)?;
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
        let closure: Closure<'_> = strips
            .into_iter()
            .filter(|(_, _, strip)| !strip.negligible)
            .map(|(_, sign, strip)| (way * sign, strip))
            .collect();
        // The strips must close the shell: its area vector, which a closed surface has zero,
        // falls at least tenfold, or, where the faces' own round-off is as large as the strips,
        // stays within a billionth of its area and no more than tenfold what it was. Where the
        // strips leave it open, the shell is open elsewhere too (a face's own wire open between
        // its edges); where they open it, a copy was not rebuilt as its face integrated it (a
        // revolve's walk beside its poles): either way they are not its closure.
        let (mut open, mut total) = ([0.0; 3], 0.0);
        for &f in faces {
            let [area, _, nx, ny, nz] = self.face_terms(f)?;
            let sense = if self.faces[f].reversed { -1.0 } else { 1.0 };
            open = geom::add(open, geom::scale([nx, ny, nz], sense));
            total += area.abs();
        }
        let closed = closure.iter().fold(open, |sum, &(sign, strip)| {
            geom::add(sum, geom::scale(strip.area, sign))
        });
        let (open, closed) = (geom::norm(open), geom::norm(closed));
        let closes = closed <= 0.1 * open || (closed <= 1e-9 * total && closed <= 10.0 * open);
        (!closure.is_empty() && closes).then_some(closure)
    }
}
