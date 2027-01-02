//! Draftwright `dims/levels.rs` step-ladder and shoulder ownership, without views or labels.
//! Through-step sections that need their own leg grammar and plate thicknesses remain explicit
//! later-slice owners; they must not become anonymous Cartesian plane locations.
use super::*;
use crate::features::{Features, levels as evidence};
use std::collections::BTreeSet;

const NEAR: f64 = 0.5;
fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < NEAR
}
fn station(v: f64) -> i64 {
    (v * 1000.).round() as i64
}

/// Name the inferred orthogonal directions by their nearest file axes, signed towards those
/// axes. This is a geometric frame convention, not a drawing-view choice. For a strongly rolled
/// frame whose nearest directions would reflect it, retain the recogniser's proper frame.
///
/// The origin is the material centroid, a volume integral over curved faces whose
/// transcendentals differ in the last ulp between targets (native libm vs WASM's port). On a
/// part centred on a file axis that leaves ~1e-16 noise in a zero component, which the planning
/// input would otherwise carry; it is snapped to zero with publication's component rule.
pub(super) fn planning_frame(f: crate::frames::PartFrame) -> crate::frames::PartFrame {
    let f = crate::frames::PartFrame {
        origin: crate::frames::clean(f.origin),
        ..f
    };
    let axes = [f.x, f.y, f.z];
    let permutations = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    let p = permutations
        .into_iter()
        .max_by(|a, b| {
            let score = |p: &[usize; 3]| (0..3).map(|k| axes[p[k]][k].abs()).sum::<f64>();
            score(a).total_cmp(&score(b)).then(a.cmp(b))
        })
        .unwrap();
    let rows: [Point; 3] = std::array::from_fn(|k| axes[p[k]].map(|v| v * axes[p[k]][k].signum()));
    let [a, b, c] = rows;
    let det = a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
        + a[2] * (b[0] * c[1] - b[1] * c[0]);
    if det > 0. {
        crate::frames::PartFrame {
            x: a,
            y: b,
            z: c,
            ..f
        }
    } else {
        f
    }
}

struct Through {
    faces: Vec<usize>,
    run: usize,
    section: [Point; 3],
    solid: bool,
}
impl Through {
    fn legs(&self) -> Vec<(usize, f64, f64)> {
        self.section
            .windows(2)
            .filter_map(|w| {
                let changed: Vec<_> = (0..3)
                    .filter(|&k| (w[0][k] - w[1][k]).abs() > 1e-6)
                    .collect();
                (changed.len() == 1).then(|| {
                    let k = changed[0];
                    (k, w[0][k].min(w[1][k]), w[0][k].max(w[1][k]))
                })
            })
            .collect()
    }
}
struct Plate {
    axis: usize,
    lo: f64,
    hi: f64,
    faces: Vec<usize>,
}
fn project(
    risers: &[(evidence::RiserEvidence, Vec<usize>)],
    zs: &[f64],
) -> Vec<(usize, f64, Vec<usize>)> {
    let mut out = vec![];
    for (r, faces) in risers {
        let on = |z: f64| {
            r.body_levels
                .iter()
                .any(|l| (z - l.z).abs() < r.tol && zs.iter().any(|s| (s - l.z).abs() < r.tol))
        };
        let tied = if r.vertical {
            on(r.z_lo)
        } else {
            (r.lo_at_envelope || on(r.z_lo)) && (r.hi_at_envelope || on(r.z_hi))
        };
        if tied {
            for (letter, positions) in [(r.axis, &r.positions), (r.other_axis, &r.other_positions)]
            {
                if let Some(k) = ['x', 'y'].iter().position(|&a| a == letter) {
                    out.extend(positions.iter().map(|p| (k, *p.raw(), faces.clone())));
                }
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
    out
}
fn owners(
    s: &Through,
    lo: Point,
    hi: Point,
    zs: &[f64],
    shoulders: &[(usize, f64, Vec<usize>)],
    plates: &[&Plate],
) -> bool {
    let mut spans: Vec<_> = zs
        .iter()
        .flat_map(|&z| [(2, lo[2], z), (2, z, hi[2])])
        .collect();
    spans.extend(
        shoulders
            .iter()
            .flat_map(|&(k, at, _)| [(k, lo[k], at), (k, at, hi[k])]),
    );
    let own: Vec<_> = plates
        .iter()
        .filter(|p| p.faces.iter().any(|f| s.faces.contains(f)))
        .collect();
    for p in &own {
        spans.push((p.axis, p.lo, p.hi));
        if near(p.lo, lo[p.axis]) {
            spans.push((p.axis, p.hi, hi[p.axis]));
        }
        if near(p.hi, hi[p.axis]) {
            spans.push((p.axis, lo[p.axis], p.lo));
        }
    }
    s.legs().iter().all(|&(k, a, b)| {
        let fitting = own
            .iter()
            .filter(|p| {
                p.axis == k
                    && ((near(a, p.lo) && near(b, p.hi))
                        || (near(p.lo, lo[k]) && near(a, p.hi) && near(b, hi[k]))
                        || (near(p.hi, hi[k]) && near(a, lo[k]) && near(b, p.lo)))
            })
            .count();
        fitting <= 1
            && spans
                .iter()
                .any(|&(ik, ia, ib)| ik == k && near(ia, a) && near(ib, b))
    })
}
fn own_levels(steps: &[&Through], base: f64) -> Vec<f64> {
    steps
        .iter()
        .filter(|s| s.run != 2)
        .filter_map(|s| {
            let z = s.section[1][2];
            (s.solid
                || s.legs()
                    .iter()
                    .any(|&(k, a, b)| k == 2 && ((a - base).abs() < 1e-6 && (b - z).abs() < 1e-6)))
            .then_some(z)
        })
        .collect()
}
fn own_sites(steps: &[&Through], lo: Point, hi: Point) -> Vec<(usize, f64)> {
    steps
        .iter()
        .flat_map(|s| s.legs())
        .filter_map(|(k, a, b)| {
            if k == 2 {
                None
            } else if near(a, lo[k]) {
                Some((k, b))
            } else if near(b, hi[k]) {
                Some((k, a))
            } else {
                None
            }
        })
        .collect()
}
fn deferred(family: &str, faces: &[usize]) -> Deferred {
    let mut faces = faces.to_vec();
    faces.sort_unstable();
    faces.dedup();
    Deferred {
        id: format!("deferred:{}", crate::regions::face_id(family, &faces)),
        faces,
        family: family.into(),
        reason: None,
    }
}

pub(super) fn recognise(
    part: &crate::Part,
    found: &Features,
    planes: &[Plane],
    constituents: &std::collections::BTreeMap<String, Vec<usize>>,
    supporting: &BTreeSet<usize>,
) -> (StepLevels, bool, Vec<Deferred>, Vec<InclinedLevel>) {
    let b = part.bounds();
    let (lo, hi) = (b.min, b.max);
    // Every accepted later-slice family keeps an explicit face-anchored deferral. The aggregate
    // may expose several descriptions of one face; preserve these claims rather than guess.
    let in_scope = |family: &str| {
        matches!(
            family,
            "holes" | "countersinks" | "step_levels" | "risers" | "through_steps" | "plates"
        )
    };
    let mut deferreds: Vec<_> = found
        .defining
        .iter()
        .filter(|(family, _)| !in_scope(family))
        .flat_map(|(family, records)| records.iter().map(|faces| deferred(family, faces)))
        .collect();
    for d in &mut deferreds {
        if (d.family.contains("pocket") || d.family.contains("recess") || d.family == "bosses")
            && let Some(faces) = constituents.get(d.id.trim_start_matches("deferred:"))
        {
            d.faces = faces.clone();
        }
    }
    for r in &found.section_recesses {
        let id = deferred("section_recesses", r.evidence().defining_faces()).id;
        if let Some(d) = deferreds.iter_mut().find(|d| d.id == id) {
            d.faces = r.evidence().constituent_faces().to_vec();
        }
    }
    // A square notch has no dimensions of its own yet. Until it has, its floor and walls keep theirs
    // in the step ladder, under the names they had before it was a feature (#970).
    let notches: BTreeSet<Vec<usize>> = found
        .edge_open_prismatic_recesses
        .iter()
        .zip(&found.defining["edge_open_prismatic_recesses"])
        .filter(|(r, _)| r.section.square)
        .filter_map(|(_, faces)| {
            let id = crate::regions::face_id("edge_open_prismatic_recesses", faces);
            constituents.get(&id).cloned()
        })
        .collect();
    let mut owned: BTreeSet<_> = deferreds
        .iter()
        .filter(|d| !notches.contains(&d.faces))
        .flat_map(|d| d.faces.iter().copied())
        .chain(["holes", "countersinks"].into_iter().flat_map(|family| {
            found.defining[family].iter().flat_map(|faces| {
                let id = crate::regions::face_id(family, faces);
                faces
                    .iter()
                    .copied()
                    .chain(constituents.get(&id).into_iter().flatten().copied())
                    .collect::<Vec<_>>()
            })
        }))
        .collect();
    // Annular machining shoulders can be neither defining walls nor terminal evidence.
    // A bounded axial plane adjacent to a hole wall belongs to that hole's size/depth,
    // whereas a larger entry/support face remains available to the part's step ladder.
    // Each such plane with its hole's entry station (axis, station): the surface its depth is
    // stated from, outside any mouth chamfer or countersink.
    let mut hole_planes: std::collections::BTreeMap<usize, Vec<(usize, f64, FeatureId)>> =
        Default::default();
    for (h, faces) in found.holes.iter().zip(&found.defining["holes"]) {
        let Some(axis) = super::rules::principal(h.axis) else {
            continue;
        };
        let radius = std::iter::once(h.diameter)
            .chain(
                h.cbore
                    .iter()
                    .chain(&h.spotface)
                    .chain(&h.outer_steps)
                    .chain(&h.far_steps)
                    .map(|s| s.diameter),
            )
            .chain(h.csink.iter().map(|s| s.major_diameter))
            .fold(0., f64::max)
            / 2.;
        for f in faces.iter().flat_map(|&f| part.neighbours(f)) {
            let crate::kernel::geom::Surface::Plane { frame } = &part.faces[f].surface else {
                continue;
            };
            if super::rules::principal(frame.z) != Some(axis) {
                continue;
            }
            let b = part.face_bounds(f);
            if (0..3).filter(|&k| k != axis).all(|k| {
                b.min[k] >= h.location[k] - radius - 1e-4
                    && b.max[k] <= h.location[k] + radius + 1e-4
            }) {
                owned.insert(f);
                hole_planes.entry(f).or_default().push((
                    axis,
                    h.location[axis] - h.axis[axis] * super::depth::opening_cone(h),
                    crate::regions::face_id("hole", faces),
                ));
            }
        }
    }
    let eligible = |faces: &[usize]| faces.iter().any(|f| !owned.contains(f));
    let plates: Vec<_> = found
        .plates
        .iter()
        .zip(&found.defining["plates"])
        .filter_map(|(p, faces)| {
            Some(Plate {
                axis: ['x', 'y', 'z'].iter().position(|&a| a == p.axis)?,
                lo: *p.lo,
                hi: *p.hi,
                faces: faces.clone(),
            })
        })
        .collect();
    let profiles = !found.turned_steps.is_empty();
    // A complete round outline may have no turned-step record (e.g. a threaded or
    // freeform axial body). Corroborate an envelope cylinder by a recognised coaxial
    // hole/boss, and require its two radial diameters to fill the box exactly.
    let round = part.faces.iter().enumerate().any(|(face_index, face)| {
        let crate::kernel::geom::Surface::Cylinder { frame, radius } = &face.surface else {
            return false;
        };
        let Some(k) = super::rules::principal(frame.z) else {
            return false;
        };
        let across: Vec<_> = (0..3).filter(|&j| j != k).collect();
        let fills = part.frame_points_outward(face_index) == Some(true)
            && across.iter().all(|&j| {
                (frame.origin[j] - radius - lo[j]).abs() < 1e-4
                    && (frame.origin[j] + radius - hi[j]).abs() < 1e-4
                    && !planes.iter().any(|p| {
                        p.axis == j
                            && ((p.support.at[j] - lo[j]).abs() < 1e-4
                                || (p.support.at[j] - hi[j]).abs() < 1e-4)
                    })
            });
        let on = |at: Point, dir: Point| {
            super::rules::principal(dir) == Some(k)
                && across
                    .iter()
                    .all(|&j| (at[j] - frame.origin[j]).abs() < 0.01)
        };
        fills
            && (found.holes.iter().any(|h| on(*h.location, h.axis))
                || found.bosses.iter().any(|b| on(b.location, b.axis)))
    });
    let turned = round || !found.turned_bodies.is_empty() || {
        let mut bands = found.turned_steps.iter();
        bands.next().is_some_and(|first| {
            let axis = ['x', 'y', 'z'].iter().position(|&a| a == first.axis);
            axis.is_some_and(|k| {
                let common = found.turned_steps.iter().all(|s| {
                    s.axis == first.axis
                        && s.profile
                            .as_ref()
                            .zip(first.profile.as_ref())
                            .is_some_and(|(a, b)| {
                                (0..3).all(|j| {
                                    j == k || (a.axis_origin[j] - b.axis_origin[j]).abs() < 1e-3
                                })
                            })
                });
                let od = found
                    .turned_steps
                    .iter()
                    .map(|s| s.diameter)
                    .fold(0., f64::max);
                common
                    && (0..3)
                        .filter(|&j| j != k)
                        .all(|j| ((hi[j] - lo[j]) - od).abs() < 1e-3 * od.max(1.))
            })
        })
    };
    let stock = !found.polygonal_stock.is_empty();
    let cartesian = !turned && !stock;
    if !cartesian {
        for axis in 0..3 {
            deferreds.push(Deferred {
                id: format!("deferred:envelope:{axis}"),
                faces: vec![],
                family: if stock {
                    "polygonal_stock"
                } else {
                    "turned envelope"
                }
                .into(),
                reason: None,
            });
        }
    }
    let active_plates: Vec<_> = if !profiles
        && !turned
        && plates.iter().map(|p| p.axis).collect::<BTreeSet<_>>().len() >= 2
    {
        plates.iter().collect()
    } else {
        vec![]
    };
    let base_tops: Vec<_> = active_plates
        .iter()
        .filter(|p| p.axis == 2 && near(p.lo, lo[2]))
        .map(|p| p.hi)
        .collect();
    let opts = crate::FaceLevelOptions {
        tol: Some(0.5),
        min_area_frac: 0.01,
        drafted_levels_max_deg: None,
    };
    let levels = evidence::face_levels_with_faces(part, &opts);
    let mut zs: Vec<_> = levels
        .iter()
        .filter(|(l, faces)| {
            let b = faces
                .first()
                .and_then(|&f| part.faces[f].solid)
                .map_or_else(|| part.bounds(), |s| part.solid_bounds(s));
            let margin = evidence::bounded_end_margin(b.max[2] - b.min[2]);
            !profiles
                && !turned
                && !stock
                && l.z > b.min[2] + margin
                && l.z < b.max[2] - margin
                && eligible(faces)
                && !base_tops.iter().any(|&z| near(z, l.z))
        })
        .map(|(l, _)| l.z)
        .collect();
    zs.sort_by(f64::total_cmp);
    zs.dedup_by_key(|z| station(*z - lo[2]));
    let risers: Vec<_> = evidence::riser_pairs(part, &evidence::RiserOptions::default())
        .into_iter()
        .filter(|(_, faces)| eligible(faces))
        .collect();
    let through: Vec<_> = found
        .through_steps
        .iter()
        .zip(&found.defining["through_steps"])
        .filter_map(|(s, faces)| {
            let run = ['x', 'y', 'z'].iter().position(|&a| a == s.axis)?;
            let across: Vec<_> = (0..3).filter(|&k| k != run).collect();
            let section = s.section.map(|p| {
                let mut at = *s.at.raw();
                let p = p.raw();
                at[across[0]] = p[0];
                at[across[1]] = p[1];
                at
            });
            Some(Through {
                run,
                section,
                solid: s.endpoint_scopes == ["solid", "solid"],
                faces: faces.clone(),
            })
        })
        .collect();
    let shoulders = project(&risers, &zs);
    let (mut lowered, mut rest): (Vec<_>, Vec<_>) = through
        .iter()
        .partition(|s| s.run == 2 || !owners(s, lo, hi, &zs, &shoulders, &active_plates));
    loop {
        let owned_zs = own_levels(&lowered, lo[2]);
        let sites = own_sites(&lowered, lo, hi);
        let remaining: Vec<_> = zs
            .iter()
            .copied()
            .filter(|z| !owned_zs.iter().any(|&o| near(o, *z)))
            .collect();
        let shoulders: Vec<_> = project(&risers, &remaining)
            .into_iter()
            .filter(|(k, p, _)| !sites.iter().any(|(sk, s)| k == sk && near(*p, *s)))
            .collect();
        let kept: Vec<_> = active_plates
            .iter()
            .copied()
            .filter(|p| {
                !lowered.iter().flat_map(|s| s.legs()).any(|(k, a, b)| {
                    k == p.axis && (a - p.lo).abs() < 1e-6 && (b - p.hi).abs() < 1e-6
                })
            })
            .collect();
        let (promoted, still): (Vec<_>, Vec<_>) = rest
            .into_iter()
            .partition(|s| !owners(s, lo, hi, &remaining, &shoulders, &kept));
        rest = still;
        if promoted.is_empty() {
            zs = remaining;
            break;
        }
        lowered.extend(promoted);
    }
    for s in &lowered {
        deferreds.push(deferred("through_step section", &s.faces));
    }
    for p in &active_plates {
        deferreds.push(deferred("plate thickness", &p.faces));
    }
    // A clustered level (faces within 0.5 of each other) is evidence, not a station: each
    // height is one exact principal plane (per body), so a cluster spanning several planes
    // splits into one height per plane. A face on no z plane (inclined: a draft face) has no
    // station: it gives no height. Each is recorded with its inclination; `plan` defers those
    // within the draft limit (`with_draft_limit`), and the steeper ones are located along
    // their normals as `Input.inclined` planes.
    let mut heights: Vec<Support> = Vec::new();
    let mut inclined_levels: Vec<InclinedLevel> = Vec::new();
    for &z in &zs {
        let mut inclined = Vec::new();
        for (_, faces) in levels
            .iter()
            .filter(|(l, faces)| station(l.z) == station(z) && eligible(faces))
        {
            for &f in faces.iter().filter(|f| !owned.contains(f)) {
                let Some(plane) = planes
                    .iter()
                    .find(|p| p.axis == 2 && p.support.faces.contains(&f))
                else {
                    inclined.push(f);
                    continue;
                };
                let at = plane.support.at[2];
                if let Some(s) = heights
                    .iter_mut()
                    .find(|s| s.body == plane.support.body && s.at[2] == at)
                {
                    s.faces.push(f);
                } else {
                    heights.push(Support {
                        feature: String::new(),
                        faces: vec![f],
                        body: plane.support.body,
                        at: [0., 0., at],
                        plane: true,
                        tangent: None,
                    });
                }
            }
        }
        // A face on no plane has no inclination: deferred whatever the draft limit.
        let mut level = InclinedLevel { faces: vec![] };
        let mut planeless = Vec::new();
        for &f in &inclined {
            let tilt = match &part.faces[f].surface {
                crate::kernel::geom::Surface::Plane { frame } => {
                    let n = frame.z;
                    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                    crate::kernel::py::round_to((n[2].abs() / len).min(1.).acos().to_degrees(), 8)
                }
                _ => f64::NAN,
            };
            if tilt.is_finite() {
                level.faces.push((f, tilt));
            } else {
                planeless.push(f);
            }
        }
        if !planeless.is_empty() {
            let mut d = deferred("inclined plane", &planeless);
            d.reason = Some("a level face on no plane has no principal station".into());
            deferreds.push(d);
        }
        if !level.faces.is_empty() {
            inclined_levels.push(level);
        }
    }
    for s in &mut heights {
        s.faces.sort_unstable();
        s.faces.dedup();
        s.feature = crate::regions::face_id("step", &s.faces);
    }
    let sites = own_sites(&lowered, lo, hi);
    let mut shoulders: Vec<Plane> = vec![];
    for (axis, at, faces) in project(&risers, &zs) {
        if sites.iter().any(|&(k, s)| k == axis && near(s, at)) || (at - lo[axis]).abs() < 1e-6 {
            continue;
        }
        if let Some(p) = shoulders
            .iter_mut()
            .find(|p| p.axis == axis && station(p.support.at[axis]) == station(at))
        {
            p.support.faces.extend(faces);
            continue;
        }
        let body = faces.first().and_then(|&f| part.faces[f].solid);
        let mut point = [0.; 3];
        point[axis] = at;
        shoulders.push(Plane {
            support: Support {
                feature: String::new(),
                faces,
                body,
                at: point,
                plane: true,
                tangent: None,
            },
            axis,
            body: body.unwrap_or(usize::MAX),
        });
    }
    for p in &mut shoulders {
        p.support.faces.sort_unstable();
        p.support.faces.dedup();
        let plane = planes
            .iter()
            .filter(|s| {
                s.axis == p.axis
                    && (s.support.at[s.axis] - p.support.at[p.axis]).abs() < 1e-4
                    && s.support.faces.iter().any(|f| p.support.faces.contains(f))
            })
            .min_by(|a, b| {
                let d = |s: &Plane| (s.support.at[s.axis] - p.support.at[p.axis]).abs();
                d(a).total_cmp(&d(b))
                    .then(a.support.feature.cmp(&b.support.feature))
            });
        p.support.plane = plane.is_some();
        if let Some(plane) = plane {
            p.support.at[p.axis] = plane.support.at[p.axis];
        }
        p.support.feature = format!(
            "{}:axis:{}:station:{}",
            crate::regions::face_id("shoulder", &p.support.faces),
            p.axis,
            station(p.support.at[p.axis])
        );
        // A bounded shoulder station on no plane (a ramp's end) is where its riser meets the
        // faces it bounds: add the neighbouring faces that end exactly at that station, so each
        // station has its own physical faces to anchor (CTC-04's ramp 393 at x 60 and 130).
        if !p.support.plane {
            let at = p.support.at[p.axis];
            let meeting: Vec<(usize, f64)> = p
                .support
                .faces
                .iter()
                .flat_map(|&f| part.neighbours(f))
                .filter_map(|f| {
                    let b = part.face_bounds(f);
                    [b.min[p.axis], b.max[p.axis]]
                        .into_iter()
                        .find(|x| (x - at).abs() <= 5e-4)
                        .map(|x| (f, x))
                })
                .collect();
            if let Some(&(_, exact)) = meeting
                .iter()
                .min_by(|a, b| (a.1 - at).abs().total_cmp(&(b.1 - at).abs()))
            {
                p.support.at[p.axis] = exact;
                p.support.faces.extend(
                    meeting
                        .iter()
                        .filter(|m| (m.1 - exact).abs() < 1e-9)
                        .map(|m| m.0),
                );
                // A plane of the body at that exact station is the shoulder's physical face.
                if let Some(q) = planes.iter().find(|q| {
                    q.axis == p.axis
                        && q.support.body == p.support.body
                        && (q.support.at[q.axis] - exact).abs() < 1e-6
                }) {
                    p.support.faces.extend(q.support.faces.iter().copied());
                    p.support.plane = true;
                }
                p.support.faces.sort_unstable();
                p.support.faces.dedup();
            }
        }
    }
    // The floors of the holes' recognised steps, near or far: planes across the hole's axis
    // that meet a step's wall and lie inside its diameter (not the larger entry face). The
    // step's depth already measures each one.
    let mut step_floors = BTreeSet::new();
    for h in &found.holes {
        let Some(axis) = super::rules::principal(h.axis) else {
            continue;
        };
        let steps = h.cbore.iter().chain(&h.spotface).chain(&h.outer_steps);
        for s in steps.chain(&h.far_steps) {
            for f in s.faces.iter().flat_map(|&w| part.neighbours(w)) {
                let crate::kernel::geom::Surface::Plane { frame } = &part.faces[f].surface else {
                    continue;
                };
                let b = part.face_bounds(f);
                let r = s.diameter / 2. + 1e-4;
                if super::rules::principal(frame.z) == Some(axis)
                    && (0..3)
                        .filter(|&k| k != axis)
                        .all(|k| b.min[k] >= h.location[k] - r && b.max[k] <= h.location[k] + r)
                {
                    step_floors.insert(f);
                }
            }
        }
    }
    // Every principal plane level not stated otherwise is located from its axis's origin
    // (Specify's general.rs levels, at exact plane stations): the recognised step levels and the
    // planes of the turned, pocket, slot, section-recess, channel and flat families, plate
    // thicknesses and through-step sections (whose own grammar stays deferred), and planes no
    // family claims. It is not, when it lies on a bound of the part (the envelope states it),
    // its station is already a height or a shoulder, or every face is a hole's own:
    // a hole step's or bore's floor (its depths measure it), or a face accounting calls Supporting (a boss's free-end cap no record claims: the boss owns it).
    // A bore floor's depth locates it only from a located entry: a bound plane, a height, a
    // shoulder, or another located plane at the entry station. From an unlocated entry (cgb217's
    // 24.5 bores) the floor keeps its location.
    let own = |f: &usize| {
        step_floors.contains(f) || supporting.contains(f) || hole_planes.contains_key(f)
    };
    let level_stations: Vec<(usize, f64)> = planes
        .iter()
        .filter(|p| !p.support.faces.iter().all(own))
        .map(|p| (p.axis, p.support.at[p.axis]))
        .collect();
    let shoulder_stations: Vec<(usize, f64)> = shoulders
        .iter()
        .map(|p| (p.axis, p.support.at[p.axis]))
        .collect();
    let entry_located = |axis: usize, at: f64| {
        let on = |x: f64| (x - at).abs() < 1e-4;
        on(lo[axis])
            || on(hi[axis])
            || (axis == 2 && heights.iter().any(|s| on(s.at[2])))
            || shoulder_stations
                .iter()
                .chain(&level_stations)
                .any(|&(k, x)| k == axis && on(x))
    };
    let measured_floor = |f: &usize| {
        hole_planes
            .get(f)
            .is_some_and(|entries| entries.iter().all(|&(k, at, _)| entry_located(k, at)))
    };
    let mut ordered: Vec<&Plane> = planes.iter().collect();
    ordered.sort_by(|a, b| {
        a.axis
            .cmp(&b.axis)
            .then(a.support.at[a.axis].total_cmp(&b.support.at[b.axis]))
            .then(a.support.feature.cmp(&b.support.feature))
    });
    let mut floors: Vec<MeasuredFloor> = Vec::new();
    for plane in ordered {
        let axis = plane.axis;
        let at = plane.support.at[axis];
        let same = |s: &Support| s.body == plane.support.body && (s.at[axis] - at).abs() < 1e-4;
        if (at - lo[axis]).abs() < RESOLUTION
            || (at - hi[axis]).abs() < RESOLUTION
            || (axis == 2 && heights.iter().any(same))
            || shoulders.iter().any(|p| p.axis == axis && same(&p.support))
        {
            continue;
        }
        if plane
            .support
            .faces
            .iter()
            .all(|f| step_floors.contains(f) || measured_floor(f) || supporting.contains(f))
        {
            // A bore floor its depth measures from a located entry: reported, not dropped.
            let mut holes: Vec<FeatureId> = plane
                .support
                .faces
                .iter()
                .filter(|f| measured_floor(f))
                .flat_map(|f| hole_planes[f].iter().map(|e| e.2.clone()))
                .collect();
            holes.sort();
            holes.dedup();
            if !holes.is_empty() {
                floors.push(MeasuredFloor {
                    plane: plane.clone(),
                    holes,
                });
            }
            continue;
        }
        shoulders.push(plane.clone());
    }
    let steps = StepLevels {
        axis: 2,
        heights,
        shoulders,
        floors,
    };
    let reported: BTreeSet<_> = deferreds
        .iter()
        .flat_map(|d| d.faces.iter().copied())
        .chain(owned.iter().copied())
        .collect();
    // Interior principal planes that are neither a height nor a tied shoulder do not acquire a
    // raw interval. Report their later-slice ownership even when no named family recognised it.
    for p in planes {
        let at = p.support.at[p.axis];
        if near(at, lo[p.axis])
            || near(at, hi[p.axis])
            || p.support.faces.iter().all(|f| reported.contains(f))
        {
            continue;
        }
        if steps
            .heights
            .iter()
            .any(|s| p.axis == 2 && station(s.at[2]) == station(at))
            || steps
                .shoulders
                .iter()
                .any(|s| s.axis == p.axis && station(s.support.at[p.axis]) == station(at))
        {
            continue;
        }
        let family = if profiles || turned {
            "turned profile"
        } else if p
            .support
            .faces
            .iter()
            .any(|f| active_plates.iter().any(|p| p.faces.contains(f)))
        {
            "plate thickness"
        } else if p
            .support
            .faces
            .iter()
            .any(|f| lowered.iter().any(|s| s.faces.contains(f)))
        {
            "through_step section"
        } else {
            "non-step plane"
        };
        deferreds.push(deferred(family, &p.support.faces));
    }
    deferreds.sort_by(|a, b| a.id.cmp(&b.id));
    deferreds.dedup_by(|a, b| a.id == b.id);
    (steps, cartesian, deferreds, inclined_levels)
}

/// The principal plane on `axis` at the part's `end` bound (0 minimum, 1 maximum), if any.
pub(super) fn bound_plane(input: &Input, axis: usize, end: usize) -> Option<Support> {
    input
        .planes
        .iter()
        .filter(|p| {
            p.axis == axis && (p.support.at[axis] - input.bounds[end][axis]).abs() < RESOLUTION
        })
        .min_by(|a, b| {
            let off = |p: &Plane| (p.support.at[axis] - input.bounds[end][axis]).abs();
            off(a)
                .total_cmp(&off(b))
                .then(a.support.feature.cmp(&b.support.feature))
        })
        .map(|p| p.support.clone())
}
/// The curved face(s) on `axis`'s `end` bound where no plane lies there, at the tangent station.
fn bound_end(input: &Input, axis: usize, end: usize) -> Option<Support> {
    input
        .ends
        .iter()
        .filter(|p| p.axis == axis && (p.support.at[axis] - input.bounds[end][axis]).abs() < 1e-4)
        .min_by(|a, b| a.support.feature.cmp(&b.support.feature))
        .map(|p| p.support.clone())
}
/// The physical origin at `axis`'s `end`: the plane on the bound, else the curved end face(s)
/// touching it (measured at the tangent). With no face on the bound, a faceless `envelope:*`
/// placeholder that `plan` never states as a location: it conveys the location instead.
pub(super) fn envelope(input: &Input, axis: usize, end: usize) -> Support {
    bound_plane(input, axis, end)
        .or_else(|| bound_end(input, axis, end))
        .unwrap_or_else(|| Support {
            feature: format!("envelope:{axis}:{}", if end == 0 { "min" } else { "max" }),
            faces: vec![],
            body: None,
            at: input.bounds[end],
            plane: true,
            tangent: None,
        })
}
/// The overall extent along `axis`, between real faces on both bounds: planes or curved end
/// faces at their tangent stations. On a turned or stock envelope only an axis with a plane on a
/// bound has one (its length, or a stock's principal across-flats); its round outline is a
/// diameter instead.
pub(super) fn overall(input: &Input, axis: usize) -> Option<(Support, Support)> {
    if input.bounds[1][axis] - input.bounds[0][axis] <= 1e-6 {
        return None;
    }
    if !input.cartesian_envelope
        && bound_plane(input, axis, 0).is_none()
        && bound_plane(input, axis, 1).is_none()
    {
        return None;
    }
    let face = |end| bound_plane(input, axis, end).or_else(|| bound_end(input, axis, end));
    Some((face(0)?, face(1)?))
}

/// A turned or stock part's envelope (Specify's general.rs states it through its plane levels and
/// turned diameters): its overall length on every axis with a plane on a bound, and, across an
/// axis whose two bounds are curved, its outer diameter, stated by the turned step on that
/// cylinder or else on the envelope cylinder's own faces. The `deferred:envelope:<axis>` claims
/// these state are dropped; an axis with neither stays deferred.
pub(super) fn turned_envelope(part: &crate::Part, input: &mut Input) {
    if input.cartesian_envelope {
        return;
    }
    let (lo, hi) = (input.bounds[0], input.bounds[1]);
    let mut stated: [bool; 3] = std::array::from_fn(|axis| overall(input, axis).is_some());
    // Outward cylinders whose diameter fills the box across their (principal) axis.
    let mut outlines: std::collections::BTreeMap<(usize, i64), (Vec<usize>, Point, f64)> =
        Default::default();
    for (f, face) in part.faces.iter().enumerate() {
        let crate::kernel::geom::Surface::Cylinder { frame, radius } = &face.surface else {
            continue;
        };
        let Some(k) = super::rules::principal(frame.z) else {
            continue;
        };
        let fills = (0..3).filter(|&j| j != k).all(|j| {
            (frame.origin[j] - radius - lo[j]).abs() < 1e-4
                && (frame.origin[j] + radius - hi[j]).abs() < 1e-4
        });
        if fills && part.frame_points_outward(f) == Some(true) {
            let entry = outlines
                .entry((k, station(*radius)))
                .or_insert_with(|| (vec![], frame.origin, 2. * radius));
            entry.0.push(f);
        }
    }
    for ((k, _), (faces, at, diameter)) in outlines {
        let across: Vec<_> = (0..3).filter(|&j| j != k).collect();
        if across.iter().any(|&j| stated[j]) {
            continue;
        }
        let covered = input
            .sizes
            .iter()
            .any(|s| s.support.faces.iter().any(|f| faces.contains(f)));
        if !covered {
            input.sizes.push(FeatureSize::new(
                Support {
                    feature: crate::regions::face_id("envelope", &faces),
                    body: faces.first().and_then(|&f| part.faces[f].solid),
                    faces,
                    at,
                    plane: false,
                    tangent: None,
                },
                Size::new("diameter".into(), diameter, SizeKind::Diameter),
            ));
        }
        for j in across {
            stated[j] = true;
        }
    }
    input
        .sizes
        .sort_by(|a, b| a.support.feature.cmp(&b.support.feature));
    input.deferred.retain(|d| {
        !(0..3).any(|axis| stated[axis] && d.id == format!("deferred:envelope:{axis}"))
    });
}

/// The cylinder both of whose tangents bound `axis`, when it fills that extent: one curved end
/// set on both bounds (a round bar's outline across its axis).
fn outline(input: &Input, axis: usize) -> Option<(Support, Support)> {
    let (a, b) = (bound_end(input, axis, 0)?, bound_end(input, axis, 1)?);
    let t = a.tangent.as_ref()?;
    let extent = input.bounds[1][axis] - input.bounds[0][axis];
    (a.faces == b.faces && (2. * t.radius - extent).abs() <= 1e-6 * extent.max(1.))
        .then_some((a, b))
}

/// Where an axis's two bounds are one cylinder's tangents (Q2: a round bar across its axis), its
/// diameter is the size, not a location from the face to itself: a turned step on that cylinder
/// states it, else the cylinder's own faces (`envelope:<faces>` in `sizes`).
pub(super) fn outline_diameters(input: &mut Input) {
    for axis in 0..3 {
        let Some((a, _)) = outline(input, axis) else {
            continue;
        };
        if input
            .sizes
            .iter()
            .any(|s| s.support.faces.iter().any(|f| a.faces.contains(f)))
        {
            continue;
        }
        let t = a.tangent.clone().unwrap();
        let mut support = Support::new(
            crate::regions::face_id("envelope", &a.faces),
            a.faces.clone(),
            t.axis_point,
            false,
        );
        support.body = a.body;
        input.sizes.push(FeatureSize::new(
            support,
            Size::new("diameter".into(), 2. * t.radius, SizeKind::Diameter),
        ));
    }
    input
        .sizes
        .sort_by(|a, b| a.support.feature.cmp(&b.support.feature));
}

/// The depths ending on a measured floor: each of its holes' depths (bore or step, near or far)
/// whose far end lies on the floor's plane, else all of its near depths.
fn floor_depths(input: &Input, f: &MeasuredFloor) -> Vec<Id> {
    let mut by = Vec::new();
    for h in input
        .holes
        .iter()
        .filter(|h| f.holes.contains(&h.support.feature))
    {
        let station = super::rules::station(f.plane.support.at, h.direction);
        let bore_ends = input.bore_depth(h).map_or(&h.ends[..], |d| d.2);
        let bore = (!bore_ends.is_empty()).then_some(("bore.depth", bore_ends));
        let far =
            |s: &&super::Size| s.role.starts_with("far_steps.") || s.role.starts_with("far_lips.");
        let steps = h
            .details
            .iter()
            .filter(|s| s.role.ends_with(".depth"))
            .map(|s| (far(&s), (s.role.as_str(), &s.ends[..])));
        let every: Vec<_> = bore.map(|b| (false, b)).into_iter().chain(steps).collect();
        let all: Vec<_> = every.iter().filter(|s| !s.0).map(|s| s.1).collect();
        let ending: Vec<_> = every
            .iter()
            .map(|s| &s.1)
            .filter(|(_, ends)| {
                ends.get(1)
                    .is_some_and(|e| (e.station - station).abs() < 0.0051)
            })
            .collect();
        let chosen: Vec<_> = if ending.is_empty() {
            all.iter().collect()
        } else {
            ending
        };
        by.extend(
            chosen
                .into_iter()
                .map(|(role, _)| format!("dim:{}/{role}", h.support.feature)),
        );
    }
    by.sort();
    by.dedup();
    by
}

pub(super) fn requirements(input: &Input, conveyed: &mut Vec<Conveyed>) -> Vec<Required> {
    let mut out = vec![];
    for axis in 0..3 {
        if let Some((a, b)) = overall(input, axis) {
            let mut r = super::rules::location(&a, &b, axis, None, input);
            r.covers = vec![a.feature.clone(), b.feature.clone()];
            let sized = outline(input, axis).and_then(|_| {
                input
                    .sizes
                    .iter()
                    .find(|s| s.support.faces.iter().any(|f| a.faces.contains(f)))
            });
            if let Some(s) = sized {
                conveyed.push(Conveyed {
                    id: r.id,
                    by: vec![format!("dim:{}/{}", s.support.feature, s.size.role)],
                    why: "a diameter states it: both bounds are one cylinder's tangents".into(),
                });
                continue;
            }
            out.push(r);
        } else if input.cartesian_envelope && input.bounds[1][axis] - input.bounds[0][axis] > 1e-6 {
            let (a, b) = (envelope(input, axis, 0), envelope(input, axis, 1));
            conveyed.push(Conveyed {
                id: format!("dim:envelope:{axis}:overall"),
                by: vec![],
                why: format!(
                    "no physical support: an end of the overall extent has no face on the bound (from {} to {})",
                    a.feature, b.feature
                ),
            });
        }
    }
    // Every other plane on an inclined line, from that line's origin.
    for (direction, from) in super::rules::inclined_origins(input) {
        for p in input
            .inclined
            .iter()
            .filter(|p| p.direction == direction && p.support.feature != from.feature)
        {
            out.push(super::rules::location_along(
                &from, &p.support, direction, None, input,
            ));
        }
    }
    let axis = input.steps.axis;
    let mut heights = input.steps.heights.clone();
    heights.sort_by(|a, b| {
        a.at[axis]
            .total_cmp(&b.at[axis])
            .then(a.feature.cmp(&b.feature))
    });
    let base = super::rules::origin(input, axis);
    // Traverse a maximum-origin ladder downwards. An interior origin cannot make
    // the full ladder a single run, so use individual baseline locations there.
    let descending = (base.at[axis] - input.bounds[1][axis]).abs() < 1e-4;
    if descending {
        heights.reverse();
    }
    let sign = if descending { -1. } else { 1. };
    let rises: Vec<_> = heights
        .iter()
        .scan(base.at[axis], |last, s| {
            let d = sign * (s.at[axis] - *last);
            *last = s.at[axis];
            Some(d)
        })
        .collect();
    let mean = rises.iter().sum::<f64>() / rises.len().max(1) as f64;
    let repeat = heights.len() >= 3
        && ((base.at[axis] - input.bounds[0][axis]).abs() < 1e-4 || descending)
        && mean > 0.
        && rises.iter().all(|r| ((r - mean) / mean).abs() <= 0.10);
    if repeat {
        let mut r = super::rules::location(&base, &heights[0], axis, None, input);
        r.nominal = mean;
        r.count = heights.len()
            + usize::from(
                ((sign
                    * (input.bounds[usize::from(!descending)][axis]
                        - heights.last().unwrap().at[axis])
                    - mean)
                    / mean)
                    .abs()
                    <= 0.10,
            );
        r.covers = heights.iter().map(|s| s.feature.clone()).collect();
        out.push(r);
    } else {
        for s in &heights {
            out.push(super::rules::location(&base, s, axis, None, input));
        }
    }
    for p in &input.steps.shoulders {
        let mut r = super::rules::location(
            &super::rules::origin(input, p.axis),
            &p.support,
            p.axis,
            None,
            input,
        );
        // A plane whose faces the shoulder took (at its exact station) is stated by it.
        r.covers.extend(
            input
                .planes
                .iter()
                .filter(|q| {
                    q.axis == p.axis
                        && q.support.feature != p.support.feature
                        && q.support.faces.iter().all(|f| p.support.faces.contains(f))
                })
                .map(|q| q.support.feature.clone()),
        );
        // A plane the caller's own planner locates (`Input::owned_elsewhere`): the shoulder and
        // every plane it covers are reported, not located.
        if p.support
            .faces
            .iter()
            .any(|f| input.owned_elsewhere.contains(f))
        {
            let origin = super::rules::origin(input, p.axis);
            let covered = input.planes.iter().filter(|q| {
                q.axis == p.axis
                    && q.support.feature != p.support.feature
                    && r.covers.contains(&q.support.feature)
            });
            let ids = std::iter::once(r.id).chain(
                covered
                    .map(|q| super::rules::location(&origin, &q.support, q.axis, None, input).id),
            );
            conveyed.extend(ids.map(|id| Conveyed {
                id,
                by: vec![],
                why: "deferred: owned by the caller's planner".into(),
            }));
            continue;
        }
        out.push(r);
    }
    for f in &input.steps.floors {
        let r = super::rules::location(
            &super::rules::origin(input, f.plane.axis),
            &f.plane.support,
            f.plane.axis,
            None,
            input,
        );
        conveyed.push(Conveyed {
            id: r.id,
            by: floor_depths(input, f),
            why: "a depth measures it: a floor of the hole, entered from a located face".into(),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::placed::Placed;
    #[test]
    fn shoulders_require_a_tied_foot_or_both_ramp_ends() {
        let mut r = evidence::RiserEvidence {
            vertical: true,
            axis: 'x',
            positions: vec![Placed::exact(20.)],
            other_axis: 'y',
            other_positions: vec![],
            z_lo: 4.,
            z_hi: 10.,
            lo_at_envelope: false,
            hi_at_envelope: true,
            tol: 0.5,
            body_levels: vec![evidence::FaceLevel {
                z: 4.,
                x_span: None,
                y_span: None,
                body_key: None,
                height_axis: 'z',
                draft: None,
            }],
            body_key: None,
            height_axis: 'z',
        };
        let project_one = |r| project(&[(r, vec![12])], &[4.]);
        assert_eq!(project_one(r.clone()), vec![(0, 20., vec![12])]);
        r.z_lo = 2.;
        assert!(project_one(r.clone()).is_empty());
        r.vertical = false;
        assert!(project_one(r.clone()).is_empty());
        r.lo_at_envelope = true;
        assert_eq!(project_one(r.clone()).len(), 1);
        r.hi_at_envelope = false;
        assert!(project_one(r.clone()).is_empty());
        r.z_hi = 4.;
        assert_eq!(project_one(r).len(), 1);
    }
    #[test]
    fn height_direction_is_geometric_despite_inferred_axis_permutation() {
        let f = crate::frames::PartFrame {
            origin: [1., 2., 3.],
            x: [0., 0., 1.],
            y: [0., 1., 0.],
            z: [-1., 0., 0.],
            gauge: crate::frames::FrameGauge::Full,
        };
        let p = planning_frame(f);
        assert_eq!(p.x, [1., 0., 0.]);
        assert_eq!(p.y, [0., 1., 0.]);
        assert_eq!(p.z, [0., 0., 1.]);
        assert_eq!(p.origin, f.origin);
    }
    #[test]
    fn a_round_envelope_needs_no_turned_step_record() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/turned_body_disc.step");
        let part = crate::read_step_file(&path).unwrap();
        let frame = planning_frame(crate::frames::infer_part_frame(&part).unwrap());
        let part = part.transformed(&frame.normalisation()).unwrap();
        let mut found = crate::features::recognise(&part);
        assert!(!found.holes.is_empty());
        found.turned_bodies.clear();
        found.turned_steps.clear();
        let (steps, cartesian, deferred, _) =
            recognise(&part, &found, &[], &Default::default(), &BTreeSet::new());
        assert!(!cartesian);
        assert!(steps.heights.is_empty());
        assert_eq!(
            deferred
                .iter()
                .filter(|d| d.id.starts_with("deferred:envelope:"))
                .count(),
            3
        );
    }
}
