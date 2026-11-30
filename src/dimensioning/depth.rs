//! Planned straight depths use the axis/entry-plane intersection, not the tilted rim's reach.
use crate::Part;
use crate::features::cylinders::CylinderEvidence;
use crate::features::holes::HoleRecord;
use crate::features::policy::round_measurement;
use crate::kernel::geom::{Surface, cross, dot, norm, sub};

/// Which end of the hole a step is entered from.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mouth {
    Near,
    Far,
}

pub(super) struct Depths<'a> {
    part: &'a Part,
    hole: &'a HoleRecord,
    cylinders: Vec<&'a CylinderEvidence>,
}

impl<'a> Depths<'a> {
    pub fn new(
        part: &'a Part,
        hole: &'a HoleRecord,
        faces: &[usize],
        cylinders: &'a [CylinderEvidence],
    ) -> Self {
        Self {
            part,
            hole,
            cylinders: cylinders
                .iter()
                .filter(|c| faces.contains(&c.face))
                .collect(),
        }
    }

    /// The bore's own length (from its top: a recess floor or the opening), and the tilted entry
    /// plane it was measured from, if any.
    pub fn bore(&self) -> (f64, Option<usize>) {
        let bore = self.at_diameter(self.hole.diameter);
        let Some((start, _)) = self.bounds(&bore) else {
            return (self.hole.depth, None);
        };
        // Recognition includes a blind hole's bottom relief in its deep station.
        let Some((_, end)) = self.bounds(&self.cylinders) else {
            return (self.hole.depth, None);
        };
        self.axial_depth(&bore, start, end, Mouth::Near)
            .map_or((self.hole.depth, None), |(d, f)| (d, Some(f)))
    }

    pub fn opening_cone(&self) -> f64 {
        opening_cone(self.hole)
    }

    /// The axial depth of a mouth chamfer at the far end of a through hole.
    pub fn far_cone(&self) -> f64 {
        self.hole
            .mouth_chamfers
            .iter()
            .find(|c| dot(c.axis, self.hole.axis) < -1. + 1e-6)
            .map_or(0., |c| c.depth)
    }

    /// The planar faces perpendicular to the axis at axial station `at` (`dot(point, axis)`),
    /// coplanar in the hole's body: where a depth stated from that surface starts.
    pub fn surface(&self, at: f64, solid: Option<usize>) -> Vec<usize> {
        let axis = self.hole.axis;
        self.part
            .faces
            .iter()
            .enumerate()
            .filter(|(_, f)| {
                f.solid == solid
                    && matches!(&f.surface, Surface::Plane { frame }
                        if dot(frame.z, axis).abs() > 1. - 1e-9
                            && (dot(frame.origin, axis) - at).abs() <= 1e-4)
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// The depth of a step entered from `mouth`: the near (drilled) end, or the far end of a
    /// through hole (`far_steps`), whose entry is the stage's deep station along the axis.
    pub fn enlargement(&self, diameter: f64, nominal: f64, mouth: Mouth) -> (f64, Option<usize>) {
        let Some((start, end, stage)) = self.stage(diameter, nominal, mouth) else {
            return (nominal, None);
        };
        self.axial_depth(&stage, start, end, mouth).map_or_else(
            || {
                (
                    round_measurement(nominal + self.floor_round(&stage, mouth).1, 6),
                    None,
                )
            },
            |(d, f)| (d, Some(f)),
        )
    }

    /// The deep station (`dot(point, axis)`) of a near step's floor, or of the bore's bottom
    /// (`diameter` None), exactly as the walls reach it.
    pub fn floor(&self, step: Option<(f64, f64)>) -> Option<f64> {
        match step {
            None => self.bounds(&self.cylinders).map(|b| b.1),
            Some((diameter, nominal)) => self.stage(diameter, nominal, Mouth::Near).map(|s| s.1),
        }
    }

    /// The bore-diameter cylinder faces.
    pub fn bore_faces(&self) -> Vec<usize> {
        self.at_diameter(self.hole.diameter)
            .iter()
            .map(|c| c.face)
            .collect()
    }

    /// The cylinder faces of the step of `diameter` and recognised `nominal` depth at `mouth`.
    pub fn stage_faces(&self, diameter: f64, nominal: f64, mouth: Mouth) -> Vec<usize> {
        self.stage(diameter, nominal, mouth)
            .map(|s| s.2.iter().map(|c| c.face).collect())
            .unwrap_or_default()
    }

    /// The station where the hole axis meets the plane of `face` (a sloping entry).
    pub fn axis_station(&self, face: usize) -> Option<f64> {
        let Surface::Plane { frame } = &self.part.faces[face].surface else {
            return None;
        };
        let axis = self.hole.axis;
        let point = *self.hole.location;
        let cos = dot(frame.z, axis);
        (cos.abs() > 1e-9).then(|| dot(point, axis) + dot(sub(frame.origin, point), frame.z) / cos)
    }

    /// A depth's ends from `start` (an exact station) over `nominal` along the axis (`sign` +1
    /// into the material from the near surface, -1 from the far one), anchored on `stage`'s
    /// geometry: the start on `start_faces` where given; each end otherwise on the perpendicular
    /// planes bounding the stage there, else its circular rims there, else a point on the axis.
    /// The far end is the stage's real station within the published 0.01 mm of the nominal.
    pub fn ends(
        &self,
        stage: &[usize],
        start: f64,
        start_faces: &[usize],
        nominal: f64,
        sign: f64,
    ) -> Vec<super::DepthEnd> {
        use super::{Anchor, DepthEnd};
        let axis = self.hole.axis;
        let edges: std::collections::BTreeSet<usize> = stage
            .iter()
            .flat_map(|&f| self.part.face_edges(f))
            .collect();
        // The far end may also lie on the floor plane past a round or chamfer at the walls' end.
        let blended: std::collections::BTreeSet<usize> = stage
            .iter()
            .flat_map(|&f| self.floor_blends(f))
            .flat_map(|b| self.part.face_edges(b.0))
            .chain(edges.iter().copied())
            .collect();
        let planes = |station: f64,
                      within: f64,
                      edges: &std::collections::BTreeSet<usize>|
         -> Vec<(usize, f64)> {
            self.part
                .faces
                .iter()
                .enumerate()
                .filter_map(|(i, face)| {
                    let Surface::Plane { frame } = &face.surface else {
                        return None;
                    };
                    let at = dot(frame.origin, axis);
                    (dot(frame.z, axis).abs() > 1. - 1e-9
                        && (at - station).abs() <= within
                        && self.part.face_edges(i).iter().any(|e| edges.contains(e)))
                    .then_some((i, at))
                })
                .collect()
        };
        let rims = |station: f64, within: f64| -> Vec<(usize, f64)> {
            edges
                .iter()
                .filter_map(|&e| match &self.part.edges[e].curve {
                    crate::kernel::geom::Curve::Circle { frame, .. }
                        if dot(frame.z, axis).abs() > 1. - 1e-9
                            && (dot(frame.origin, axis) - station).abs() <= within =>
                    {
                        Some((e, dot(frame.origin, axis)))
                    }
                    _ => None,
                })
                .collect()
        };
        let point = |station: f64| {
            let p = *self.hole.location;
            let t = station - dot(p, axis);
            Anchor::AxisPoint {
                point: std::array::from_fn(|k| p[k] + t * axis[k]),
                faces: stage.to_vec(),
            }
        };
        let anchor = |station: f64, floor: bool| -> (f64, Anchor) {
            // The nearest real station within the published quantisation, never invented.
            let nearest = |found: Vec<(usize, f64)>| {
                let best = found
                    .iter()
                    .map(|f| f.1)
                    .min_by(|a, b| (a - station).abs().total_cmp(&(b - station).abs()))?;
                let mut ids: Vec<_> = found
                    .iter()
                    .filter(|f| (f.1 - best).abs() < 1e-9)
                    .map(|f| f.0)
                    .collect();
                ids.sort_unstable();
                Some((best, ids))
            };
            if let Some((at, faces)) = nearest(planes(
                station,
                0.0051,
                if floor { &blended } else { &edges },
            )) {
                (at, Anchor::Faces(faces))
            } else if let Some((at, rims)) = nearest(rims(station, 0.0051)) {
                (at, Anchor::Edges(rims))
            } else {
                (station, point(station))
            }
        };
        if stage.is_empty() {
            return vec![];
        }
        // With no planar surface to start from, the start falls back as the far end does: a
        // perpendicular plane, else a circular rim (cgb217's bore entry), else an axis point.
        let from = if start_faces.is_empty() {
            let (station, anchor) = anchor(start, false);
            DepthEnd { station, anchor }
        } else {
            let mut faces = start_faces.to_vec();
            faces.sort_unstable();
            DepthEnd {
                station: start,
                anchor: Anchor::Faces(faces),
            }
        };
        let (station, anchor) = anchor(start + sign * nominal, true);
        vec![from, DepthEnd { station, anchor }]
    }

    fn stage(
        &self,
        diameter: f64,
        nominal: f64,
        mouth: Mouth,
    ) -> Option<(f64, f64, Vec<&'a CylinderEvidence>)> {
        let mut remaining = self.at_diameter(diameter);
        let mut stages = Vec::new();
        // Identical enlargements can occur at opposite mouths. Keep their actual
        // connected walls separate before choosing the stage at the presented entry.
        while let Some(seed) = remaining.pop() {
            let mut stage = vec![seed];
            let mut edges = self.part.face_edges(seed.face);
            loop {
                let n = stage.len();
                remaining.retain(|c| {
                    let next = self.part.face_edges(c.face);
                    if next.iter().any(|e| edges.contains(e)) {
                        edges.extend(next);
                        stage.push(*c);
                        false
                    } else {
                        true
                    }
                });
                if stage.len() == n {
                    break;
                }
            }
            if let Some((start, end)) = self.bounds(&stage)
                && round_measurement(end - start, 2) == nominal
            {
                stages.push((start, end, stage));
            }
        }
        stages.sort_by(|a, b| a.0.total_cmp(&b.0));
        let stage = match mouth {
            Mouth::Near => stages.first(),
            Mouth::Far => stages.last(),
        };
        // A step's floor is the plane past a round between its wall and floor: the wall's
        // trimmed extent stops where the round starts (a filleted counterbore floor).
        stage.cloned().map(|(start, end, stage)| {
            let (_, past) = self.floor_round(&stage, mouth);
            match mouth {
                Mouth::Near => (start, end + past, stage),
                Mouth::Far => (start - past, end, stage),
            }
        })
    }

    /// The floor blends adjacent to `face`: a round (torus) or chamfer (cone) coaxial with the
    /// hole, each with the stations of its two circular rims along the axis.
    fn floor_blends(&self, face: usize) -> Vec<(usize, Vec<f64>)> {
        let axis = self.hole.axis;
        self.part
            .face_edges(face)
            .iter()
            .flat_map(|&e| self.part.edge_faces()[e].iter().copied())
            .filter(|&f| f != face)
            .filter(|&f| {
                matches!(&self.part.faces[f].surface,
                    Surface::Torus { frame, .. } | Surface::Cone { frame, .. }
                        if dot(frame.z, axis).abs() > 1. - 1e-9)
            })
            .map(|f| {
                let rims = self
                    .part
                    .face_edges(f)
                    .iter()
                    .filter_map(|&e| match &self.part.edges[e].curve {
                        crate::kernel::geom::Curve::Circle { frame, .. }
                            if dot(frame.z, axis).abs() > 1. - 1e-9 =>
                        {
                            Some(dot(frame.origin, axis))
                        }
                        _ => None,
                    })
                    .collect();
                (f, rims)
            })
            .collect()
    }

    /// How far past a stage's deep end (its walls' end station) the floor plane lies when a round
    /// or chamfer joins wall to floor: the blend starts at the walls' end and its other rim lies
    /// on a plane across the axis that it meets. Zero where the walls meet their floor.
    fn floor_round(&self, stage: &[&CylinderEvidence], mouth: Mouth) -> (Vec<usize>, f64) {
        let Some((start, end)) = self.bounds(stage) else {
            return (vec![], 0.);
        };
        let axis = self.hole.axis;
        let (deep, sign) = match mouth {
            Mouth::Near => (end, 1.),
            Mouth::Far => (start, -1.),
        };
        for c in stage {
            for (blend, rims) in self.floor_blends(c.face) {
                if !rims.iter().any(|r| (r - deep).abs() < 1e-6) {
                    continue;
                }
                let Some(floor) = rims
                    .iter()
                    .copied()
                    .filter(|r| sign * (r - deep) > 1e-6)
                    .reduce(|a, b| if sign * (b - a) > 0. { b } else { a })
                else {
                    continue;
                };
                let meets = self.part.face_edges(blend).iter().any(|&e| {
                    self.part.edge_faces()[e].iter().any(|&f| {
                        matches!(&self.part.faces[f].surface, Surface::Plane { frame }
                            if dot(frame.z, axis).abs() > 1. - 1e-9
                                && (dot(frame.origin, axis) - floor).abs() < 1e-6)
                    })
                });
                if meets {
                    return (vec![blend], sign * (floor - deep));
                }
            }
        }
        (vec![], 0.)
    }

    fn at_diameter(&self, diameter: f64) -> Vec<&'a CylinderEvidence> {
        self.cylinders
            .iter()
            .copied()
            // A step's recorded diameter is published to 0.01 mm (an inch part's 20.6375 reads
            // 20.64): its cylinders are those whose own diameter publishes as it.
            .filter(|c| {
                (c.diameter - diameter).abs() <= 1e-4 * diameter
                    || round_measurement(c.diameter, 2) == round_measurement(diameter, 2)
            })
            .collect()
    }

    fn bounds(&self, cylinders: &[&CylinderEvidence]) -> Option<(f64, f64)> {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for c in cylinders {
            let sign = dot(c.direction, self.hole.axis);
            let (a, b) = (sign * c.s_lo, sign * c.s_hi);
            lo = lo.min(a.min(b));
            hi = hi.max(a.max(b));
        }
        (lo <= hi).then_some((lo, hi))
    }

    fn axial_depth(
        &self,
        cylinders: &[&CylinderEvidence],
        start: f64,
        end: f64,
        mouth: Mouth,
    ) -> Option<(f64, usize)> {
        let axis = self.hole.axis;
        let mut entries = Vec::new();
        for c in cylinders {
            // Use the geometric radius rather than the cylinder inventory's
            // quantised diameter when identifying a tilted rim's extreme.
            let radius = match &self.part.faces[c.face].surface {
                Surface::Cylinder { radius, .. } => *radius,
                _ => c.diameter / 2.,
            };
            let edges = self.part.face_edges(c.face);
            let adjacent: std::collections::BTreeSet<_> = edges
                .iter()
                .flat_map(|&e| self.part.edge_faces()[e].iter().copied())
                .collect();
            for f in adjacent {
                let face = &self.part.faces[f];
                let Surface::Plane { frame } = &face.surface else {
                    continue;
                };
                let cos = dot(frame.z, axis);
                let sin = norm(cross(frame.z, axis));
                // Perpendicular entries already have the right reading. A parallel
                // plane cannot intersect the axis at a unique entry station.
                if cos.abs() < 1e-9 || sin < 1e-9 {
                    continue;
                }
                let travel = dot(sub(frame.origin, c.axis_point), frame.z) / cos;
                let station = dot(c.axis_point, axis) + travel;
                let swing = radius * sin / cos.abs();
                // Only the plane trimming the entry extreme qualifies; a shared
                // internal shoulder or the opposite end is not the entry face. A near
                // entry trims the stage's shallow end, a far entry its deep end.
                let trims = match mouth {
                    Mouth::Near => (station - swing - start).abs() < 1e-6 && station < end,
                    Mouth::Far => (station + swing - end).abs() < 1e-6 && station > start,
                };
                if trims {
                    entries.push((station, f));
                }
            }
        }
        // A nonplanar entry has no single entry plane defining this intersection.
        // Keep its recognised trimmed-cylinder extent rather than inventing a datum.
        let (entry, floor) = match mouth {
            Mouth::Near => (start, end),
            Mouth::Far => (end, start),
        };
        let (station, face) = entries
            .into_iter()
            .min_by(|a, b| (a.0 - entry).abs().total_cmp(&(b.0 - entry).abs()))?;
        Some((round_measurement((floor - station).abs(), 6), face))
    }
}

/// The axial depth of the cone outside the hole's recorded opening (the top of its outermost
/// cylinder): a mouth chamfer or a countersink seat there. Depths are stated from the surface
/// the hole opens on, outside it (Draftwright #568: the hole is drilled first, then the
/// countersink or chamfer).
pub(super) fn opening_cone(h: &HoleRecord) -> f64 {
    let opening = dot(*h.location, h.axis);
    let at_opening = |axis: crate::kernel::geom::V3, wide: crate::kernel::geom::V3, depth: f64| {
        dot(axis, h.axis) > 1. - 1e-6
            && (opening - dot(wide, h.axis) - depth).abs() <= 1e-3 + depth * 1e-4
    };
    h.mouth_chamfers
        .iter()
        .find(|c| at_opening(c.axis, *c.location, c.depth))
        .map(|c| c.depth)
        .or_else(|| {
            h.csink
                .as_ref()
                .filter(|c| at_opening(c.axis, *c.location, c.depth))
                .map(|c| c.depth)
        })
        .unwrap_or(0.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blind_bore_uses_the_axis_intersection_but_a_nonplanar_entry_keeps_its_extent() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/ap242/nist/nist_ctc_02_asme1_ap242-e2.stp.gz");
        let mut part = crate::read_step_file(&path).unwrap();
        let found = crate::features::recognise(&part);
        let mut hole = found
            .holes
            .iter()
            .zip(&found.defining["holes"])
            .find(|(_, faces)| faces.contains(&98))
            .unwrap()
            .0
            .clone();
        // Isolate CTC-02's cylindrical enlargement as a blind bore ending at
        // its shoulder, to exercise the same entry convention on bore.depth.
        hole.diameter = 115.;
        hole.depth = 23.49;
        hole.bottom = crate::features::holes::Bottom::Flat;
        let cylinders = crate::features::Context::new(&part).cylinders().to_vec();
        assert_eq!(
            Depths::new(&part, &hole, &[98, 99], &cylinders).bore().0,
            21.484724
        );
        let Surface::Plane { frame } = part.faces[619].surface else {
            panic!("entry plane")
        };
        // Only the entry's surface classification changes; the recognised wall
        // evidence and its original depth stay fixed for the fallback check.
        part.faces[619].surface = Surface::Sphere { frame, radius: 1. };
        let depths = Depths::new(&part, &hole, &[98, 99], &cylinders);
        assert_eq!(depths.bore().0, 23.49);
        assert_eq!(depths.enlargement(115., 23.49, Mouth::Near).0, 23.49);
    }
}
