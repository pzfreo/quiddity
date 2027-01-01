use super::*;
use crate::features::{hole_patterns::HolePattern, holes::Bottom};
use crate::kernel::geom::{Surface, add, dot, norm, scale, sub};
use crate::regions::face_id;

#[cfg(test)]
thread_local! {
    /// Move the part into the planning frame carrying every face's integrals, as before #553:
    /// tests compare the input with the one the uncarried move gives.
    pub(super) static CARRY_EVERY_INTEGRAL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

impl Input {
    /// Recognise once in the inferred part frame, preserving caller face numbers.
    /// Refuses absent/invalid frames instead of silently interpreting world axes as part axes.
    /// Datum faces use caller face indices. Their planes are measured in the inferred frame.
    pub fn from_recognition(
        part: &crate::Part,
        datums: Vec<Datum>,
        policy: Policy,
    ) -> Result<Self, String> {
        Self::of_regions(part, None, datums, policy)
    }

    /// [`Input::from_recognition`] for a caller that already holds *part*'s recognition, so
    /// the part is not recognised a second time. Pass the result of
    /// [`crate::correspondence::recognise`] on this same *part*: the input then equals
    /// `from_recognition`'s. Passing a recognition of a different part, or one made with other
    /// options ([`crate::correspondence::recognise_with`]), is the caller's error; the
    /// face accounting read from it would then not be this part's.
    pub fn from_recognition_with(
        part: &crate::Part,
        recognition: &crate::correspondence::Recognition,
        datums: Vec<Datum>,
        policy: Policy,
    ) -> Result<Self, String> {
        Self::of_regions(part, Some(recognition), datums, policy)
    }

    /// [`Input::build`], where a face that bounds several regions is planned as recognised.
    fn of_regions(
        part: &crate::Part,
        recognition: Option<&crate::correspondence::Recognition>,
        datums: Vec<Datum>,
        policy: Policy,
    ) -> Result<Self, String> {
        // What was recognised on the copy goes with a recognition; without one the copy is made.
        let carried = recognition.and_then(|r| r.copy.as_deref());
        let cut = match carried {
            Some(_) => None,
            None => crate::regions::Regions::of(part).cut,
        };
        let (input, owners) = match (carried, &cut) {
            (Some(copy), _) => {
                let read = Some(&copy.recognition);
                (Self::build(&copy.part, read, datums, policy)?, &copy.owners)
            }
            (None, Some((cut, owners))) => (Self::build(cut, None, datums, policy)?, owners),
            (None, None) => return Self::build(part, recognition, datums, policy),
        };
        let mut value = serde_json::to_value(&input).map_err(|e| e.to_string())?;
        owners.put_back_in(&mut value);
        serde_json::from_value(value).map_err(|e| e.to_string())
    }

    fn build(
        part: &crate::Part,
        recognition: Option<&crate::correspondence::Recognition>,
        datums: Vec<Datum>,
        policy: Policy,
    ) -> Result<Self, String> {
        let inferred = crate::frames::infer_part_frame(part)
            .map_err(|r| format!("dimensioning frame: {}", r.as_str()))?;
        let frame = super::levels::planning_frame(inferred);
        // A stated datum plane, measured in the planning frame like the faces.
        let mut datums = datums;
        for d in &mut datums {
            let solids: std::collections::BTreeSet<_> = d
                .faces
                .iter()
                .map(|&f| part.faces.get(f).and_then(|f| f.solid))
                .collect();
            if let Some(p) = &mut d.plane {
                p.body = match solids.into_iter().collect::<Vec<_>>()[..] {
                    [Some(b)] => Some(b),
                    _ => None,
                };
                p.at = frame.to_local(p.at);
                p.normal = [frame.x, frame.y, frame.z].map(|a| super::rules::station(p.normal, a));
            }
        }
        // Planning-frame integrals are not carried from the file frame: the inventory reads its
        // recognition view's, integrated afresh there, and the planner reads `local`'s face
        // masses but not its higher moments (#553).
        let placement = frame.normalisation();
        #[cfg(test)]
        let carried = CARRY_EVERY_INTEGRAL.get();
        #[cfg(not(test))]
        let carried = false;
        let local = if carried {
            part.transformed_carrying_integrals(&placement)
        } else {
            part.transformed_for_recognition_view(&placement)
        }
        .map_err(|e| format!("dimensioning frame transform: {e:?}"))?;
        // Keep the accepted run's constituent faces: pocket floors are consulted evidence,
        // not defining walls, so the public record projection alone cannot assign ownership.
        let (found, constituents, cylinders) =
            crate::features::take_inventory(&local, |ctx, inventory| {
                let constituents: std::collections::BTreeMap<_, _> = inventory
                    .physical
                    .defining
                    .iter()
                    .flat_map(|(family, records)| {
                        records
                            .iter()
                            .zip(&inventory.constituent[family])
                            .map(|(faces, all)| (face_id(family, faces), all.clone()))
                    })
                    .collect();
                (
                    crate::features::recognise_in(ctx, inventory),
                    constituents,
                    ctx.cylinders().to_vec(),
                )
            })
            .map_err(|e| format!("dimensioning recognition: {e}"))?;
        let bounds = local.bounds();
        let bounds = [bounds.min, bounds.max];
        // The bosses planned as a hole's lips: no longer deferred.
        let mut lip_bosses = std::collections::BTreeSet::new();
        let hole_faces = found.defining.get("holes").map_or(&[][..], Vec::as_slice);
        let threads = modelled_threads(&local, &found.modelled_threads, &found.holes, hole_faces);
        let holes: Vec<_> = found
            .holes
            .iter()
            .zip(hole_faces)
            .enumerate()
            .map(|(k, (h, faces))| {
                let depths = super::depth::Depths::new(&local, h, faces, &cylinders);
                let solid = faces.first().and_then(|&f| local.faces[f].solid);
                use super::depth::Mouth;
                let round = |v: f64| crate::features::policy::round_measurement(v, 6);
                let published = |v: f64| crate::features::policy::round_measurement(v, 2);
                // Every near depth is stated from the surface the hole opens on: its own length,
                // every recess outside it, and the mouth chamfer or countersink outside those
                // (Draftwright's settled rules, 24-25 Nov: the hole is drilled from the face;
                // counterbore steps count from the face; a spotface lies at the mouth).
                let cone = depths.opening_cone();
                let near = |r: &crate::features::holes::CounterBore| {
                    depths.enlargement(r.diameter, r.depth, Mouth::Near)
                };
                let spot = h.spotface.as_ref().map(near);
                let outer: Vec<_> = h.outer_steps.iter().map(near).collect();
                let cbore = h.cbore.as_ref().map(near);
                let (bore_own, bore_tilt) = depths.bore();
                let spot_depth = spot.map_or(0., |s| s.0);
                let outer_sum = |n: usize| outer[..n].iter().map(|o| o.0).sum::<f64>();
                // The surface: perpendicular to the axis outside the cone, else the tilted entry
                // plane the outermost step was measured from.
                let surface_at = dot(*h.location, h.axis) - cone;
                let tilted = spot
                    .iter()
                    .chain(&outer)
                    .chain(&cbore)
                    .map(|s| s.1)
                    .chain([bore_tilt])
                    .flatten()
                    .next();
                let square = depths.surface(surface_at, solid);
                // On a square surface each depth is the exact span from it to the floor; on a
                // tilted entry, the sum of the steps' axis-intersection readings.
                let exact = |step: Option<(f64, f64)>, sum: f64| {
                    if square.is_empty() {
                        sum
                    } else {
                        depths
                            .floor(step)
                            .map_or(sum, |floor| published(floor - surface_at))
                    }
                };
                let step = |r: &crate::features::holes::CounterBore| Some((r.diameter, r.depth));
                let start = if square.is_empty() {
                    tilted.map(|f| vec![f]).unwrap_or_default()
                } else {
                    square.clone()
                };
                let depth = |role: String, nominal: f64| {
                    let mut size = Size::new(role, round(nominal), SizeKind::Length);
                    size.start = start.clone();
                    size
                };
                let mut details = Vec::new();
                let mut push = |role: &str, r: &crate::features::holes::CounterBore, d: f64| {
                    details.push(Size::new(
                        format!("{role}.diameter"),
                        r.diameter,
                        SizeKind::Diameter,
                    ));
                    details.push(depth(format!("{role}.depth"), d));
                };
                if let (Some(r), Some((own, _))) = (&h.cbore, cbore) {
                    push(
                        "counterbore",
                        r,
                        exact(step(r), own + outer_sum(outer.len()) + spot_depth + cone),
                    );
                }
                if let (Some(r), Some((own, _))) = (&h.spotface, spot) {
                    push("spotface", r, exact(step(r), own + cone));
                }
                for (i, r) in h.outer_steps.iter().enumerate() {
                    push(
                        &format!("outer_steps.{i}"),
                        r,
                        exact(step(r), outer[i].0 + outer_sum(i) + spot_depth + cone),
                    );
                }
                // Far steps (outermost first) count from the far surface. Recognition reads
                // identical steps at both mouths of a through hole as one near step claiming
                // both (its presentation gauge); the second is machined too, so the planner
                // states it as a far step from its own stage (Specify #169).
                let far_steps: Vec<crate::features::holes::CounterBore> =
                    if h.bottom == Bottom::Through && h.far_steps.is_empty() {
                        let mut steps: Vec<_> = h
                            .cbore
                            .iter()
                            .chain(&h.spotface)
                            .chain(&h.outer_steps)
                            .filter_map(|r| {
                                let near = depths.stage_faces(r.diameter, r.depth, Mouth::Near);
                                let far = depths.stage_faces(r.diameter, r.depth, Mouth::Far);
                                (!far.is_empty() && far != near).then(|| {
                                    let mut step = r.clone();
                                    step.faces = far;
                                    step.faces.sort_unstable();
                                    step
                                })
                            })
                            .collect();
                        steps.sort_by(|a, b| b.diameter.total_cmp(&a.diameter));
                        steps
                    } else {
                        h.far_steps.clone()
                    };
                let far: Vec<_> = far_steps
                    .iter()
                    .map(|r| depths.enlargement(r.diameter, r.depth, Mouth::Far))
                    .collect();
                let far_cone = depths.far_cone();
                // The far surface: the tilted entry the outermost far step was measured from,
                // else the plane outside a far chamfer, else the square face at its far end.
                let far_start = far_steps.first().map_or_else(Vec::new, |outermost| {
                    if let Some(face) = far[0].1 {
                        return vec![face];
                    }
                    let station = h
                        .mouth_chamfers
                        .iter()
                        .find(|c| dot(c.axis, h.axis) < -1. + 1e-6)
                        .map(|c| dot(*c.location, h.axis))
                        .or_else(|| {
                            outermost
                                .faces
                                .iter()
                                .flat_map(|&w| local.neighbours(w))
                                .filter_map(|f| match &local.faces[f].surface {
                                    Surface::Plane { frame }
                                        if dot(frame.z, h.axis).abs() > 1. - 1e-9 =>
                                    {
                                        Some(dot(frame.origin, h.axis))
                                    }
                                    _ => None,
                                })
                                .reduce(f64::max)
                        });
                    station.map_or_else(Vec::new, |at| depths.surface(at, solid))
                });
                for (i, r) in far_steps.iter().enumerate() {
                    details.push(Size::new(
                        format!("far_steps.{i}.diameter"),
                        r.diameter,
                        SizeKind::Diameter,
                    ));
                    let mut size = Size::new(
                        format!("far_steps.{i}.depth"),
                        round(far[..=i].iter().map(|f| f.0).sum::<f64>() + far_cone),
                        SizeKind::Length,
                    );
                    size.start = far_start.clone();
                    details.push(size);
                }
                let bore_depth = round(exact(
                    None,
                    bore_own
                        + cbore.map_or(0., |c| c.0)
                        + outer_sum(outer.len())
                        + spot_depth
                        + cone,
                ));
                if let Some(c) = &h.csink {
                    details.push(Size::new(
                        "countersink.diameter".into(),
                        c.major_diameter,
                        SizeKind::Diameter,
                    ));
                    details.push(Size::new(
                        "countersink.angle".into(),
                        c.included_angle,
                        SizeKind::Angle,
                    ));
                }
                // A mouth chamfer (below the countersink ratio): its radial size and its angle
                // to the surface the hole opens on, on its cone faces; `far_mouth_chamfer` at
                // the far end of a through hole, as far steps are named (#464).
                for c in &h.mouth_chamfers {
                    let role = if dot(c.axis, h.axis) > 0. {
                        "mouth_chamfer"
                    } else {
                        "far_mouth_chamfer"
                    };
                    for (quantity, nominal, kind) in [
                        ("size", c.size, SizeKind::Length),
                        ("angle", c.angle, SizeKind::Angle),
                    ] {
                        let mut size = Size::new(format!("{role}.{quantity}"), nominal, kind);
                        size.stage.clone_from(&c.faces);
                        details.push(size);
                    }
                }
                // Each depth's stage and its two ends, anchored on the part (3.3): near depths
                // from the surface the hole opens on, far steps from the far surface.
                let axis = h.axis;
                let perpendicular = |f: usize| match &local.faces[f].surface {
                    Surface::Plane { frame } if dot(frame.z, axis).abs() > 1. - 1e-9 => {
                        Some(dot(frame.origin, axis))
                    }
                    _ => None,
                };
                let near_start = square
                    .first()
                    .and_then(|&f| perpendicular(f))
                    .or_else(|| tilted.and_then(|f| depths.axis_station(f)))
                    .unwrap_or(surface_at);
                let far_square = far_start.first().and_then(|&f| perpendicular(f));
                let far_station =
                    far_square.or_else(|| far_start.first().and_then(|&f| depths.axis_station(f)));
                // Each step's diameter and depth name that step's own cylinders as their stage.
                for size in &mut details {
                    let (role, is_depth) = match size.role.strip_suffix(".depth") {
                        Some(role) => (role, true),
                        None => match size.role.strip_suffix(".diameter") {
                            Some(role) => (role, false),
                            None => continue,
                        },
                    };
                    let step = match role {
                        "counterbore" => h.cbore.as_ref(),
                        "spotface" => h.spotface.as_ref(),
                        _ => role
                            .strip_prefix("outer_steps.")
                            .and_then(|i| h.outer_steps.get(i.parse::<usize>().ok()?))
                            .or_else(|| {
                                role.strip_prefix("far_steps.")
                                    .and_then(|i| far_steps.get(i.parse::<usize>().ok()?))
                            }),
                    };
                    let Some(step) = step else {
                        continue;
                    };
                    let far = role.starts_with("far_steps.");
                    let stage = depths.stage_faces(
                        step.diameter,
                        step.depth,
                        if far { Mouth::Far } else { Mouth::Near },
                    );
                    if !is_depth {
                        size.stage = stage;
                        continue;
                    }
                    let (start, faces, sign) = if far {
                        let Some(at) = far_station else {
                            continue;
                        };
                        let faces = if far_square.is_some() {
                            far_start.clone()
                        } else {
                            vec![]
                        };
                        (at, faces, -1.)
                    } else {
                        (near_start, square.clone(), 1.)
                    };
                    size.ends = depths.ends(&stage, start, &faces, size.nominal, sign);
                    size.stage = stage;
                }
                // A lip: a boss coaxial with the hole, standing on one of its step floors round
                // the bore, narrower than that step and its free end meeting the bore inside it
                // (lm10uu's ⌀11.2 rings inside each ⌀16.4 counterbore). Recognition reads it as
                // a boss; it is a further step of the hole: its diameter, and the level of its
                // free end by the hole-depth rules, from the surface the hole opens on
                // (`lips.<i>`), else from the far one (`far_lips.<i>`).
                let steps: Vec<(bool, f64, Vec<usize>, f64)> = details
                    .iter()
                    .filter(|d| !d.stage.is_empty())
                    .filter_map(|d| {
                        let step = d.role.strip_suffix(".depth")?;
                        let diameter = details
                            .iter()
                            .find(|s| s.role == format!("{step}.diameter"))?
                            .nominal;
                        Some((
                            step.starts_with("far_steps."),
                            diameter,
                            d.stage.clone(),
                            d.nominal,
                        ))
                    })
                    .collect();
                let stands_on = |cylinder: &[usize], stage: &[usize]| {
                    cylinder
                        .iter()
                        .flat_map(|&c| local.neighbours(c))
                        .filter(|&f| perpendicular(f).is_some())
                        .any(|f| local.neighbours(f).iter().any(|g| stage.contains(g)))
                };
                let mut lips: Vec<(bool, f64, Vec<usize>, f64)> = Vec::new();
                for (b, bfaces) in found
                    .bosses
                    .iter()
                    .zip(found.defining.get("bosses").map_or(&[][..], Vec::as_slice))
                {
                    let off = crate::kernel::geom::sub(b.location, *h.location);
                    let across = crate::kernel::geom::sub(
                        off,
                        crate::kernel::geom::scale(axis, dot(off, axis)),
                    );
                    if dot(b.axis, axis).abs() < 1. - 1e-9
                        || dot(across, across).sqrt() > 1e-4
                        || b.diameter <= h.diameter
                    {
                        continue;
                    }
                    let id = face_id("bosses", bfaces);
                    let Some(at) = constituents
                        .get(&id)
                        .into_iter()
                        .flatten()
                        .copied()
                        .filter(|f| {
                            !bfaces.contains(f)
                                && local.neighbours(*f).iter().any(|g| faces.contains(g))
                        })
                        .find_map(perpendicular)
                    else {
                        continue;
                    };
                    let Some(&(far, ..)) = steps.iter().find(|(far, diameter, stage, depth)| {
                        let from = if *far { far_station } else { Some(near_start) };
                        let sign = if *far { -1. } else { 1. };
                        b.diameter < *diameter
                            && stands_on(bfaces, stage)
                            && from.is_some_and(|from| {
                                let reading = sign * (at - from);
                                reading > 0. && reading < *depth
                            })
                    }) else {
                        continue;
                    };
                    lips.push((far, b.diameter, bfaces.clone(), at));
                    lip_bosses.insert(id);
                }
                lips.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)));
                let mut counts = [0usize; 2];
                for (far, diameter, cylinder, at) in lips {
                    let (role, start_at, start_faces, sign, published_at) = match far_station {
                        Some(from) if far => (
                            "far_lips",
                            from,
                            if far_square.is_some() {
                                far_start.clone()
                            } else {
                                vec![]
                            },
                            -1.,
                            far_start.clone(),
                        ),
                        _ => ("lips", near_start, square.clone(), 1., start.clone()),
                    };
                    let role = format!("{role}.{}", counts[usize::from(far)]);
                    counts[usize::from(far)] += 1;
                    let reading = sign * (at - start_at);
                    let nominal = round(if start_faces.is_empty() {
                        reading
                    } else {
                        published(reading)
                    });
                    let mut size =
                        Size::new(format!("{role}.diameter"), diameter, SizeKind::Diameter);
                    size.stage = cylinder.clone();
                    details.push(size);
                    let mut size = Size::new(format!("{role}.depth"), nominal, SizeKind::Length);
                    size.start = published_at;
                    size.ends = depths.ends(&cylinder, start_at, &start_faces, nominal, sign);
                    size.stage = cylinder;
                    details.push(size);
                }
                let (stage, ends) = if h.bottom == Bottom::Through {
                    (vec![], vec![])
                } else {
                    let stage = depths.bore_faces();
                    let ends = depths.ends(&stage, near_start, &square, bore_depth, 1.);
                    (stage, ends)
                };
                // Specify's bore_supports: a floor-bearing hole's carriers leave out its planes.
                let carriers: Vec<usize> = if faces
                    .iter()
                    .any(|&f| matches!(local.faces[f].surface, Surface::Plane { .. }))
                {
                    faces
                        .iter()
                        .copied()
                        .filter(|&f| !matches!(local.faces[f].surface, Surface::Plane { .. }))
                        .collect()
                } else {
                    vec![]
                };
                // The bore's drilling depth as a threaded hole states it (Draftwright's settled
                // rule, 25 Nov; draftwright `Hole::depth_from_mouth`): its own length plus the
                // mouth chamfer at the opening, without any recess or countersink. Published where
                // it can differ from `depth` (a recess or a countersink); `plan` states it for a
                // threaded hole.
                let entry = h
                    .mouth_chamfers
                    .iter()
                    .find(|c| dot(c.axis, h.axis) > 0.)
                    .map_or(0., |c| c.depth);
                let recessed =
                    h.cbore.is_some() || h.spotface.is_some() || !h.outer_steps.is_empty();
                let drill = (h.bottom != Bottom::Through && (recessed || h.csink.is_some()))
                    .then(|| depths.floor(None))
                    .flatten()
                    .map(|floor| {
                        let depth = round(bore_own + entry);
                        let at = floor - bore_own - entry;
                        let start = depths.surface(at, solid);
                        let ends = depths.ends(&stage, at, &start, depth, 1.);
                        Drill { depth, start, ends }
                    });
                let thread = threads[k].map(|(t, depth)| {
                    let t = &found.modelled_threads[t];
                    let mut faces: Vec<usize> = [
                        &t.flank_faces,
                        &t.crest_faces,
                        &t.root_faces,
                        &t.runout_faces,
                    ]
                    .into_iter()
                    .flatten()
                    .copied()
                    .collect();
                    faces.sort_unstable();
                    faces.dedup();
                    HoleThread {
                        faces,
                        major_diameter: round(t.major_diameter),
                        minor_diameter: round(t.minor_diameter),
                        pitch: round(t.pitch),
                        hand: t.hand.into(),
                        starts: t.starts,
                        length: round(t.length),
                        depth: round(depth),
                    }
                });
                Hole {
                    thread,
                    drill,
                    carriers,
                    stage,
                    ends,
                    support: Support {
                        feature: face_id("hole", faces),
                        faces: faces.clone(),
                        body: faces.first().and_then(|&f| local.faces[f].solid),
                        at: *h.location,
                        plane: false,
                        tangent: None,
                    },
                    direction: h.axis,
                    diameter: h.diameter,
                    depth: (h.bottom != Bottom::Through).then_some(bore_depth),
                    traversal: (h.bottom == Bottom::Through).then_some(h.depth),
                    bottom: h.bottom,
                    details,
                    start: if h.bottom == Bottom::Through {
                        vec![]
                    } else {
                        start
                    },
                }
            })
            .collect();
        let patterns = found
            .hole_patterns
            .iter()
            .filter_map(|p| {
                let (members, arrangement) = match p {
                    HolePattern::RectGrid { holes, .. }
                    | HolePattern::RectangularHoleSet { holes, .. } => (holes, Arrangement::Grid),
                    HolePattern::LinearArray { holes, .. } => (holes, Arrangement::Line),
                    HolePattern::BoltCircle {
                        holes,
                        center,
                        diameter,
                    } => (
                        holes,
                        Arrangement::BoltCircle {
                            centre: *center,
                            diameter: *diameter,
                        },
                    ),
                };
                let members = members
                    .iter()
                    .map(|m| {
                        found
                            .holes
                            .iter()
                            .position(|h| h == m)
                            .map(|i| holes[i].support.feature.clone())
                    })
                    .collect::<Option<Vec<_>>>()?;
                Some(Pattern {
                    members,
                    arrangement,
                })
            })
            .collect();
        let mut planes: Vec<Plane> = Vec::new();
        for (i, face) in local.faces.iter().enumerate() {
            let Surface::Plane { frame: plane } = &face.surface else {
                continue;
            };
            let Some(axis) = super::rules::principal(plane.z) else {
                continue;
            };
            let at = plane.origin[axis];
            let body = face.solid.unwrap_or(usize::MAX);
            if let Some(p) = planes.iter_mut().find(|p| {
                p.body == body && p.axis == axis && (p.support.at[axis] - at).abs() < 1e-6
            }) {
                p.support.faces.push(i);
            } else {
                let mut point = [0.; 3];
                point[axis] = at;
                planes.push(Plane {
                    support: Support {
                        feature: String::new(),
                        faces: vec![i],
                        body: face.solid,
                        at: point,
                        plane: true,
                        tangent: None,
                    },
                    axis,
                    body,
                });
            }
        }
        for p in &mut planes {
            p.support.feature = face_id("plane", &p.support.faces);
        }
        // A bound no principal plane lies on is reached by curved (or inclined) faces: measure
        // from them at the tangent station, per body. Principal planes of other axes only meet
        // the bound at an edge and are not end faces.
        let mut ends: Vec<Plane> = Vec::new();
        for axis in 0..3 {
            for (end, bound) in bounds.iter().map(|b| b[axis]).enumerate() {
                if planes
                    .iter()
                    .any(|p| p.axis == axis && (p.support.at[axis] - bound).abs() < RESOLUTION)
                {
                    continue;
                }
                let mut by_body: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
                for (f, face) in local.faces.iter().enumerate() {
                    if let Surface::Plane { frame: plane } = &face.surface
                        && super::rules::principal(plane.z).is_some()
                    {
                        continue;
                    }
                    let b = local.face_bounds(f);
                    let reach = if end == 0 { b.min[axis] } else { b.max[axis] };
                    if (reach - bound).abs() < 1e-4 {
                        by_body
                            .entry(face.solid.unwrap_or(usize::MAX))
                            .or_default()
                            .push(f);
                    }
                }
                for (body, faces) in by_body {
                    let mut at = [0.; 3];
                    at[axis] = bound;
                    // Where the bound touches a cylinder square to it: the tangent line's point
                    // level with the face's middle along the cylinder axis.
                    let sign = if end == 0 { -1. } else { 1. };
                    // Where the bound touches a cylinder: the surface line (or, for a cylinder
                    // tilted to the bound, a drafted one, the point) extreme along the axis.
                    // Square to the bound, the tangent line's point level with the face's
                    // middle; tilted, the line through the extreme generator meets the bound at
                    // one point, which must lie within the face's extent.
                    let tangent = faces.iter().find_map(|&f| {
                        let Surface::Cylinder { frame, radius } = &local.faces[f].surface else {
                            return None;
                        };
                        let z = frame.z;
                        // The radial direction extreme along the axis: e_axis without its z part.
                        let mut u = [0.; 3];
                        u[axis] = sign;
                        let along = dot(u, z);
                        let u: Point = std::array::from_fn(|k| u[k] - along * z[k]);
                        let len = dot(u, u).sqrt();
                        if len < 1e-9 {
                            return None;
                        }
                        let u = u.map(|x| x / len);
                        let b = local.face_bounds(f);
                        let t = if z[axis].abs() <= 1e-9 {
                            let middle: Point = std::array::from_fn(|k| (b.min[k] + b.max[k]) / 2.);
                            dot(sub(middle, frame.origin), z)
                        } else {
                            (bound - frame.origin[axis] - radius * u[axis]) / z[axis]
                        };
                        let point: Point = if z[axis].abs() <= 1e-9 {
                            let mut p: Point = std::array::from_fn(|k| frame.origin[k] + t * z[k]);
                            p[axis] += sign * radius;
                            p
                        } else {
                            std::array::from_fn(|k| frame.origin[k] + t * z[k] + radius * u[k])
                        };
                        // Tilted, the extreme generator meets the bound a little off the face's
                        // own contact, which lies on its boundary edge (CTC-02's bores: 0.023 mm
                        // across and 5e-4 mm above their top plane), so the point is inside the
                        // face's box within the drawing resolution, not the 1e-4 bound test.
                        let inside = (0..3).all(|k| {
                            point[k] >= b.min[k] - RESOLUTION && point[k] <= b.max[k] + RESOLUTION
                        });
                        ((point[axis] - bound).abs() < 1e-4 && inside).then_some(Tangent {
                            face: f,
                            point,
                            axis_point: frame.origin,
                            axis: z,
                            radius: *radius,
                        })
                    });
                    ends.push(Plane {
                        support: Support {
                            feature: format!(
                                "{}:axis:{axis}:{}",
                                face_id("end", &faces),
                                if end == 0 { "min" } else { "max" }
                            ),
                            body: faces.first().and_then(|&f| local.faces[f].solid),
                            faces,
                            at,
                            plane: false,
                            tangent: tangent.map(Box::new),
                        },
                        axis,
                        body,
                    });
                }
            }
        }
        // Face accounting's Supporting group, exactly as the published recognition reports it
        // (Specify reads the same): the planner's own frame can claim such a face as a step
        // level along its height axis where the recogniser's frame does not.
        let owned;
        let recognition = match recognition {
            Some(r) => r,
            None => {
                owned = crate::correspondence::recognise(part);
                &owned
            }
        };
        let supporting: std::collections::BTreeSet<usize> =
            crate::recognition::document(recognition, part.faces.len())
                .face_accounting
                .into_iter()
                .flatten()
                .enumerate()
                .filter(|(_, g)| matches!(g, crate::recognition::FaceAccounting::Supporting { .. }))
                .map(|(f, _)| f)
                .collect();
        // Each turned step's diameter, on its cylinder faces (Specify's general.rs:296-307).
        let mut sizes: Vec<FeatureSize> = found
            .turned_steps
            .iter()
            .zip(
                found
                    .defining
                    .get("turned_steps")
                    .map_or(&[][..], Vec::as_slice),
            )
            .filter_map(|(step, faces)| {
                let cylinders: Vec<usize> = faces
                    .iter()
                    .copied()
                    .filter(|&f| matches!(local.faces[f].surface, Surface::Cylinder { .. }))
                    .collect();
                let Surface::Cylinder { frame, .. } = &local.faces[*cylinders.first()?].surface
                else {
                    return None;
                };
                Some(FeatureSize::new(
                    Support {
                        feature: face_id("turned_steps", faces),
                        body: local.faces[cylinders[0]].solid,
                        faces: cylinders,
                        at: frame.origin,
                        plane: false,
                        tangent: None,
                    },
                    Size::new("diameter".into(), step.diameter, SizeKind::Diameter),
                ))
            })
            .collect();
        sizes.sort_by(|a, b| a.support.feature.cmp(&b.support.feature));
        let (steps, cartesian_envelope, mut deferred, inclined_levels) =
            super::levels::recognise(&local, &found, &planes, &constituents, &supporting);
        // A feature whose size is now planned is no longer deferred.
        deferred.retain(|d| {
            let id = d.id.strip_prefix("deferred:");
            !sizes.iter().any(|s| id == Some(s.support.feature.as_str()))
                && !id.is_some_and(|id| lip_bosses.contains(id))
        });
        let inclined = inclined_planes(&local, &found, &deferred);
        let round_axes = found.bosses.iter().map(|b| (b.location, b.axis)).collect();
        let mut input = Self {
            frame,
            bounds,
            holes,
            sizes,
            patterns,
            planes,
            ends,
            inclined,
            inclined_levels,
            steps,
            cartesian_envelope,
            deferred,
            datums,
            round_axes,
            specified: vec![],
            contracts: vec![],
            positioned: vec![],
            threaded: vec![],
            owned_elsewhere: vec![],
            policy,
        };
        super::levels::turned_envelope(&local, &mut input);
        super::levels::outline_diameters(&mut input);
        input.deferred.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(input)
    }
}

/// `input` under its policy's draft limit, as `plan` reads it: the inclined planes and step-level
/// faces within `Policy::draft_angle_max_deg` are deferred as draft faces (`inclined plane`, one
/// deferral per 0.1 degree), the rest stay inclined lines, and each line's origin plane is
/// deferred as `inclined origin`. A deferral already present (an `Input` serialised with these
/// applied) is not repeated.
pub(super) fn with_draft_limit(input: &Input) -> Input {
    let draft_max = input.policy.draft_angle_max_deg;
    // Inclusive, to the 1e-6 degree a face's normal is stored to.
    let draft = |tilt: f64| tilt <= draft_max + 1e-6;
    let mut out = input.clone();
    let reason = |tenths: i64| {
        format!(
            "a plane inclined {:.1}\u{b0} to the axis (a draft face) has no principal station",
            tenths as f64 / 10.
        )
    };
    let push = |deferred: &mut Vec<Deferred>, family: &str, faces: Vec<usize>, why: String| {
        let mut faces = faces;
        faces.sort_unstable();
        faces.dedup();
        let id = format!("deferred:{}", face_id(family, &faces));
        if !deferred.iter().any(|d| d.id == id) {
            deferred.push(Deferred {
                id,
                faces,
                family: family.into(),
                reason: Some(why),
            });
        }
    };
    // Step-level draft faces, one deferral per level and inclination (0.1 degree); they are no
    // inclined plane's.
    let mut levelled = std::collections::BTreeSet::new();
    for level in &input.inclined_levels {
        let mut by_angle: std::collections::BTreeMap<i64, Vec<usize>> = Default::default();
        for &(f, tilt) in level.faces.iter().filter(|(_, t)| draft(*t)) {
            by_angle
                .entry((tilt * 10.).round() as i64)
                .or_default()
                .push(f);
            levelled.insert(f);
        }
        for (tenths, faces) in by_angle {
            push(&mut out.deferred, "inclined plane", faces, reason(tenths));
        }
    }
    // Every other draft face, one deferral per inclination (0.1 degree).
    let mut drafts: std::collections::BTreeMap<i64, Vec<usize>> = Default::default();
    out.inclined.clear();
    for p in &input.inclined {
        let faces: Vec<usize> = p
            .support
            .faces
            .iter()
            .copied()
            .filter(|f| !levelled.contains(f))
            .collect();
        match p.inclination_deg {
            Some(tilt) if draft(tilt) => drafts
                .entry((tilt * 10.).round() as i64)
                .or_default()
                .extend(faces),
            _ if faces.is_empty() => {}
            _ => {
                let mut p = p.clone();
                if faces.len() != p.support.faces.len() {
                    p.support.faces = faces;
                    p.support.feature = face_id("plane", &p.support.faces);
                }
                out.inclined.push(p);
            }
        }
    }
    for (tenths, faces) in drafts {
        if !faces.is_empty() {
            push(&mut out.deferred, "inclined plane", faces, reason(tenths));
        }
    }
    // An inclined line's origin plane locates the others; its own position (an angle and an
    // offset from the principal frame) is not planned yet: deferred with that reason.
    // A stated datum plane's position is the datum's, not planned: no deferral.
    for (_, origin) in super::rules::inclined_origins(&out) {
        if out
            .datums
            .iter()
            .any(|d| d.plane.is_some() && d.plane_feature() == origin.feature)
        {
            continue;
        }
        push(
            &mut out.deferred,
            "inclined origin",
            origin.faces.clone(),
            "an inclined plane's own position (its angle and offset from the principal frame) is not planned; its line's other planes are located from it".into(),
        );
    }
    out.deferred.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// Each hole's internal modelled thread (its index in *threads*) and the thread's deep end's
/// distance from the hole's mouth along its axis. A thread matches a hole on the same solid that
/// it is coaxial with (within the thread's diameter tolerance), whose bore is its minor
/// diameter, and whose span it overlaps. Each thread goes to the hole it overlaps most, then the
/// lowest hole index; each hole keeps its most-overlapping thread, then the lowest thread index.
fn modelled_threads(
    part: &crate::Part,
    threads: &[crate::features::modelled_threads::ModelledThread],
    holes: &[crate::features::holes::HoleRecord],
    hole_faces: &[Vec<usize>],
) -> Vec<Option<(usize, f64)>> {
    let solid = |faces: &[usize]| faces.first().and_then(|&f| part.faces.get(f)?.solid);
    // (hole, thread, overlap, deep end)
    let mut candidates = Vec::new();
    for (k, h) in holes.iter().enumerate() {
        let hole_solid = solid(hole_faces.get(k).map_or(&[][..], Vec::as_slice));
        let mouth = *h.location;
        for (n, t) in threads.iter().enumerate() {
            let tol = t.tolerances.diameter.max(1e-3);
            if t.side != "internal"
                || solid(&t.flank_faces) != hole_solid
                || dot(t.axis.direction, h.axis).abs() < 1. - 1e-6
                || (t.minor_diameter - h.diameter).abs() > tol
            {
                continue;
            }
            let off = sub(mouth, t.axis.point);
            let radial = sub(off, scale(t.axis.direction, dot(off, t.axis.direction)));
            if norm(radial) > tol {
                continue;
            }
            let station = |s: f64| {
                let p = add(t.axis.point, scale(t.axis.direction, s));
                dot(sub(p, mouth), h.axis)
            };
            let (a, b) = (station(t.start), station(t.end));
            let (near, far) = (a.min(b).max(0.), a.max(b).min(h.depth));
            if near < far - tol {
                candidates.push((k, n, far - near, far));
            }
        }
    }
    let best = |x: &(usize, usize, f64, f64), y: &(usize, usize, f64, f64)| {
        y.2.total_cmp(&x.2).then(x.0.cmp(&y.0)).then(x.1.cmp(&y.1))
    };
    candidates.sort_by(best);
    let mut claimed = std::collections::BTreeSet::new();
    let mut out = vec![None; holes.len()];
    for (k, n, _, far) in candidates {
        if out[k].is_none() && claimed.insert(n) {
            out[k] = Some((n, far));
        }
    }
    out
}

/// The planes on no principal axis a location may measure (Specify's general.rs lines/levels,
/// at exact plane stations): grouped into lines by parallel normal, each line's planes sharing
/// its first plane's canonical direction, and into one plane per body and station, each with its
/// inclination to its nearest principal direction. Chamfers, fillets, blends and a hole's own
/// faces are not. Draft faces are kept: `plan` defers them (`with_draft_limit`).
fn inclined_planes(
    part: &crate::Part,
    found: &crate::features::Features,
    deferred: &[Deferred],
) -> Vec<Inclined> {
    let excluded: std::collections::BTreeSet<usize> = deferred
        .iter()
        .filter(|d| d.family == "inclined plane")
        .flat_map(|d| d.faces.iter().copied())
        .chain(
            found
                .defining
                .iter()
                .filter(|(family, _)| {
                    family.contains("chamfer")
                        || family.contains("fillet")
                        || **family == "blends"
                        || **family == "holes"
                        || **family == "countersinks"
                })
                .flat_map(|(_, records)| records.iter().flatten().copied()),
        )
        .collect();
    let mut lines: Vec<Point> = Vec::new();
    let mut out: Vec<Inclined> = Vec::new();
    for (f, face) in part.faces.iter().enumerate() {
        let Surface::Plane { frame } = &face.surface else {
            continue;
        };
        if super::rules::principal(frame.z).is_some() || excluded.contains(&f) {
            continue;
        }
        let n = frame.z;
        let len = dot(n, n).sqrt();
        if !len.is_finite() || len <= 0. {
            continue;
        }
        let sign = n.iter().find(|x| x.abs() > 1e-9).map_or(1., |x| x.signum());
        let n = n.map(|x| sign * x / len);
        // Read on the fingerprint grid: `acos` can differ by an ulp between platforms' libms.
        let tilt = crate::kernel::py::round_to(
            n.iter()
                .fold(0f64, |m, x| m.max(x.abs()))
                .min(1.)
                .acos()
                .to_degrees(),
            8,
        );
        let direction = match lines.iter().find(|d| (dot(**d, n).abs() - 1.).abs() < 1e-9) {
            Some(d) => *d,
            None => {
                lines.push(n);
                n
            }
        };
        let at = dot(frame.origin, direction);
        let body = face.solid.unwrap_or(usize::MAX);
        if let Some(p) = out.iter_mut().find(|p| {
            p.body == body
                && p.direction == direction
                && (dot(p.support.at, direction) - at).abs() < 1e-6
        }) {
            p.support.faces.push(f);
        } else {
            out.push(Inclined {
                support: Support {
                    feature: String::new(),
                    faces: vec![f],
                    body: face.solid,
                    at: direction.map(|x| x * at),
                    plane: true,
                    tangent: None,
                },
                direction,
                body,
                inclination_deg: Some(tilt),
            });
        }
    }
    for p in &mut out {
        p.support.feature = face_id("plane", &p.support.faces);
    }
    out
}
