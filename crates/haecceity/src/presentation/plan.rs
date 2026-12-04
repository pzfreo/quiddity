//! The one placement of a part's PMI presentation (#403/#348): the writer writes it and
//! `json::presentation::generated` shows it, so a preview is what Save writes. Positions are in
//! the file's length unit (`factor` millimetres each); geometry comes from the B-rep alone.
use super::{
    linear::Measurement,
    notes,
    placement::{Layout, Placed},
};
use crate::Part;
use crate::geom::{Bounds, V3};
use crate::pmi::*;
use std::collections::{BTreeMap, BTreeSet};

/// What a graphic presents: a PMI item of the part by its index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Key {
    /// The `i`th datum feature symbol of [`Input::symbols`].
    Symbol(usize),
    Dimension(usize),
    Tolerance(usize),
    Thread(usize),
    Knurl(usize),
    Property(notes::Source),
    Target(usize),
}

/// One graphic: the items it presents, its Table 18 type, its name, its plane (origin, normal,
/// x axis) and its polylines, the leader last.
pub(crate) type Graphic = (Vec<Key>, &'static str, String, [V3; 3], Vec<Vec<V3>>);

pub(crate) struct Input<'a> {
    pub part: Option<&'a Part>,
    pub pmi: &'a PartPmi,
    /// Millimetres per file length unit.
    pub factor: f64,
    /// For messages.
    pub part_index: usize,
    /// Datum feature symbols to draw: their datums' labels and the feature.
    pub symbols: Vec<(Vec<String>, usize)>,
    /// Each symbol's fallback tip, in file units.
    pub tips: Vec<V3>,
    /// The part's points, in file units, sizing the layout when there is no B-rep.
    pub points: Vec<V3>,
    pub feature_point: &'a dyn Fn(usize) -> Option<V3>,
    pub feature_axis: &'a dyn Fn(usize) -> Option<V3>,
    pub planes: Option<super::linear::Planes>,
    pub measurements: Option<Vec<Option<Measurement>>>,
    pub retained: &'a BTreeSet<usize>,
    /// Graphics placed by the caller (a source presentation), kept as given.
    pub placed: Vec<Graphic>,
    /// Kept foreign callouts' ink, in file units: obstacles.
    pub kept: Vec<Vec<Vec<V3>>>,
    /// Graphics already placed, fixed obstacles for everything laid out here (file units):
    /// their ink, plane normal and x axis, and their extension and dimension lines.
    pub obstacles: Vec<Obstacle>,
    /// The clear space asked for beside each callout's text start, in text heights (#431).
    pub clear_space: Option<[f64; 2]>,
    /// Whether the caller draws in each clear space; else each label stands centred in its
    /// slot (`pmi::write::LayoutOptions::draws_in_clear_space`).
    pub draws_in_clear_space: bool,
}

/// A fixed graphic the layout keeps clear of (`json::presentation::generated_around`).
pub(crate) struct Obstacle {
    pub ink: Vec<Vec<V3>>,
    pub lines: Vec<Vec<V3>>,
    pub normal: V3,
    pub along: V3,
}

pub(crate) struct Output {
    pub graphics: Vec<Graphic>,
    /// A callout's further coplanar occurrence (a datum target drawn on its surface).
    pub surface_ink: BTreeMap<Key, Vec<Vec<V3>>>,
    /// Each general note's rows within the notes block.
    /// Each general note's rows within the notes block, in row order (several notes may
    /// share one written property).
    pub note_pieces: Vec<(Key, Vec<Vec<V3>>)>,
    pub warnings: Vec<String>,
    pub text_height: f64,
    /// Each laid-out graphic's notation and placement, by its index in `graphics`.
    #[cfg_attr(not(feature = "json"), allow(dead_code))]
    pub drawn: BTreeMap<usize, (super::Callout, Placed)>,
    /// Each laid-out callout's clear space (#431), by its index in `graphics`, when one was
    /// asked for. The notes block has none: it is no callout.
    #[cfg_attr(not(feature = "json"), allow(dead_code))]
    pub clear_spaces: BTreeMap<usize, super::placement::ClearSpace>,
    /// With a clear space asked for, each callout's text box lower-left, where its annotation
    /// placeholder stands (a datum's frame and a datum target's circle are laid out about their
    /// centres), by its index in `graphics`.
    pub text_corners: BTreeMap<usize, V3>,
    /// With a clear space asked for, each measured dimension's line end on its text start side,
    /// written beside its placeholder's axis placement.
    pub dimension_ends: BTreeMap<usize, V3>,
}

/// Lays out every graphic of the part, in a fixed order: the measured dimensions' extension
/// lines reserved, datum symbols, dimensions and tolerances not on a feature, each feature's
/// stack (its sizes, thread, knurl and controls; at a hole's mouth), the measured ladder,
/// feature notes, surface textures, the notes block and datum targets.
pub(crate) fn layout(inp: Input<'_>) -> Result<Output, String> {
    let factor = inp.factor;
    let mut warnings = Vec::new();
    // Callouts no clear spot was found for, from layouts replaced along the way.
    let mut unclear: Vec<String> = Vec::new();
    let mut local_layout = {
        let mut bounds = Bounds::empty();
        // The B-rep includes circular-arc and surface extrema, not just seam vertices.
        if let Some(part) = inp.part {
            let b = part.bounds();
            bounds.add(b.min.map(|x| x / factor));
            bounds.add(b.max.map(|x| x / factor));
        }
        if !bounds.max_extent().is_finite() {
            for &p in &inp.points {
                bounds.add(p);
            }
        }
        let mut layout = Layout::with_unit(bounds, factor);
        layout.set_clear_space(inp.clear_space);
        layout
    };
    let planes = inp.planes.as_ref();
    let measurements = inp.measurements.as_ref();
    let points = &inp.points;
    let placed = inp.placed.clone();
    let is_placed = |key: Key| placed.iter().any(|g| g.0.contains(&key));
    if let Some(part) = inp.part {
        local_layout.set_edges(part);
    }
    for (_, _, _, plane, lines) in &placed {
        local_layout.reserve_ink(lines, plane[1], plane[2]);
    }
    let fixed = |layout: &mut Layout| {
        for o in &inp.obstacles {
            if !o.ink.is_empty() {
                layout.reserve_ink(&o.ink, o.normal, o.along);
            }
            for line in &o.lines {
                layout.reserve_corridor(line, o.normal);
            }
        }
    };
    fixed(&mut local_layout);
    // #403: the measured dimensions' extension lines, reserved before any callout, so that
    // none stands where they will run (a pattern's size across its locating dimensions').
    let mut corridors = Vec::new();
    if let (Some(part), Some(ms)) = (inp.part, measurements) {
        let ladder = super::linear::Ladder::compact(part.bounds());
        for (i, m) in ms.iter().enumerate() {
            if let Some(m) = m
                && !is_placed(Key::Dimension(i))
            {
                let (normal, along, lines) = ladder.corridors(m);
                for line in lines {
                    let line: Vec<V3> = line.into_iter().map(|p| p.map(|x| x / factor)).collect();
                    corridors.push((vec![line], normal, along));
                }
            }
        }
    }
    for (lines, normal, _) in &corridors {
        local_layout.reserve_corridor(&lines[0], *normal);
    }
    let mut graphics = Vec::new();
    // Ink of a callout's definition in a further coplanar occurrence (§8.3.1).
    let mut surface_ink: BTreeMap<Key, Vec<Vec<[f64; 3]>>> = BTreeMap::new();
    let mut note_pieces: Vec<(Key, Vec<Vec<[f64; 3]>>)> = Vec::new();
    // Each laid-out graphic's notation and placement, by its index in `graphics`.
    let mut drawn: BTreeMap<usize, (super::Callout, Placed)> = BTreeMap::new();
    // #431: a measured dimension's clear space, outside its extension lines (file units).
    let mut dimension_ends: BTreeMap<usize, V3> = BTreeMap::new();
    for (si, ((labels, _feature_index), tip)) in inp.symbols.iter().zip(&inp.tips).enumerate() {
        let feature = &Key::Symbol(si);
        let label = labels.join(",");
        if let Some(g) = placed.iter().find(|g| g.0.contains(feature)) {
            graphics.push(g.clone());
            continue;
        }
        let (plane, lines) = {
            let c = crate::presentation::datum(&label);
            let p = if let Some((point, normal, _)) = inp.part.and_then(|part| {
                crate::presentation::placement::feature_site(
                    part,
                    inp.pmi,
                    FeatureId(*_feature_index),
                )
            }) {
                local_layout.on_face(point.map(|x| x / factor), normal, &c)
            } else {
                local_layout.place(*tip, (inp.feature_axis)(*_feature_index), &c)
            };
            drawn.insert(graphics.len(), (c, p.clone()));
            ([p.origin, p.normal, p.along], p.lines)
        };
        graphics.push((
            vec![*feature],
            "datum",
            format!("Datum {label}"),
            plane,
            lines,
        ));
    }
    // #403: holes on one axis line (a shaft's two ends, coaxial bores) would stand end-on over
    // each other in the end view, so they are not called out at their mouths: they keep their
    // face sites.
    let faces_of = |f: FeatureId| crate::pmi::sites::feature_faces(inp.pmi, f);
    let coaxial = {
        use crate::geom;
        let mut groups: BTreeMap<Vec<usize>, FeatureId> = BTreeMap::new();
        let mut note = |f: FeatureId| {
            groups.entry(faces_of(f)).or_insert(f);
        };
        for d in &inp.pmi.dimensions {
            if let DimensionKind::Size { feature, .. } = d.kind {
                note(feature);
            }
        }
        for t in &inp.pmi.tolerances {
            match t.target {
                ToleranceTarget::Feature(f) | ToleranceTarget::Relation { relating: f, .. } => {
                    note(f)
                }
                ToleranceTarget::Dimension(d) => {
                    if let DimensionKind::Size { feature, .. } = inp.pmi.dimensions[d.0].kind {
                        note(feature);
                    }
                }
                ToleranceTarget::WholePart => {}
            }
        }
        for t in &inp.pmi.threads {
            note(t.feature);
        }
        for k in &inp.pmi.knurls {
            note(k.feature);
        }
        groups.remove(&Vec::new());
        let line = |f: FeatureId| -> Option<(V3, V3)> {
            let part = inp.part?;
            let sites = super::placement::callout_sites(part, inp.pmi, f);
            let (_, _, face, Some(_)) = *sites.first()? else {
                return None;
            };
            match part.faces[face].surface {
                geom::Surface::Cylinder { frame, .. } => Some((frame.origin, geom::unit(frame.z)?)),
                _ => None,
            }
        };
        let lines: Vec<_> = groups.iter().map(|(k, f)| (k.clone(), line(*f))).collect();
        let tolerance = 1e-6 * inp.part.map_or(1., |p| p.bounds().max_extent().max(1.));
        let mut coaxial = BTreeSet::new();
        for (i, (k, a)) in lines.iter().enumerate() {
            let Some((o, d)) = *a else { continue };
            let shared = lines.iter().enumerate().any(|(j, (_, b))| {
                j != i
                    && b.is_some_and(|(p, e)| {
                        let off = geom::sub(p, o);
                        geom::norm(geom::cross(d, e)) < 1e-6
                            && geom::norm(geom::sub(off, geom::scale(d, geom::dot(off, d))))
                                < tolerance
                    })
            });
            if shared {
                coaxial.insert(k.clone());
            }
        }
        coaxial
    };
    {
        use crate::presentation;
        let feature_of_dimension = |d: &Dimension| match d.kind {
            DimensionKind::Size { feature, .. } => feature,
            DimensionKind::Location { from, .. } => from,
        };
        for (i, d) in inp.pmi.dimensions.iter().enumerate() {
            if let Some(g) = placed.iter().find(|g| g.0.contains(&Key::Dimension(i))) {
                graphics.push(g.clone());
                continue;
            }
            if inp.retained.contains(&i) {
                graphics.push((
                    vec![Key::Dimension(i)],
                    presentation::dimension_type(d),
                    String::new(),
                    [[0.; 3], [0., 0., 1.], [1., 0., 0.]],
                    Vec::new(),
                ));
                continue;
            }
            let f = feature_of_dimension(d);
            if measurements.as_ref().is_some_and(|ms| ms[i].is_none())
                && planes.as_ref().is_some_and(|planes| {
                    presentation::linear::from_datum_plane(planes, inp.pmi, d)
                })
            {
                warnings.push(format!(
                    "dimension {i}: its nominal is not the distance from the datum's plane \
                     along the plane's normal; no measured callout (only its value is shown)"
                ));
            }
            // A size is stacked with its feature's other callouts below: no first placement.
            if matches!(d.kind, DimensionKind::Size { .. })
                && measurements.as_ref().is_none_or(|ms| ms[i].is_none())
                && !presentation::dimension_in(d, inp.pmi)
                    .polylines()
                    .is_empty()
            {
                graphics.push((
                    vec![Key::Dimension(i)],
                    presentation::dimension_type(d),
                    presentation::dimension_in(d, inp.pmi).notation(),
                    [[0.; 3]; 3],
                    Vec::new(),
                ));
                continue;
            }
            let tip =
                (inp.feature_point)(f.0).unwrap_or(points.first().copied().unwrap_or([0.; 3]));
            let c = presentation::dimension_in(d, inp.pmi);
            let name = c.notation();
            let p = if c.polylines().is_empty()
                || measurements.as_ref().is_some_and(|ms| ms[i].is_some())
            {
                // The measured ladder below places it. Do not reserve a discarded
                // bare-number slot that would push the control frames away.
                crate::presentation::placement::Placed {
                    anchor: tip,
                    text_origin: tip,
                    text_scale: 1.,
                    origin: tip,
                    normal: [0., 0., 1.],
                    along: [1., 0., 0.],
                    lines: Vec::new(),
                }
            } else {
                local_layout.place(tip, (inp.feature_axis)(f.0), &c)
            };
            drawn.insert(graphics.len(), (c.clone(), p.clone()));
            let (plane, lines) = ([p.origin, p.normal, p.along], p.lines);
            graphics.push((
                vec![Key::Dimension(i)],
                presentation::dimension_type(d),
                name,
                plane,
                lines,
            ));
        }
        for (i, t) in inp.pmi.tolerances.iter().enumerate() {
            if let Some(g) = placed.iter().find(|g| g.0.contains(&Key::Tolerance(i))) {
                graphics.push(g.clone());
                continue;
            }
            let f = match &t.target {
                ToleranceTarget::Feature(f) => Some(*f),
                ToleranceTarget::Dimension(d) => {
                    Some(feature_of_dimension(&inp.pmi.dimensions[d.0]))
                }
                ToleranceTarget::Relation { relating, .. } => Some(*relating),
                ToleranceTarget::WholePart => None,
            };
            // A feature's control is stacked with its other callouts below.
            let stacked = match t.target {
                ToleranceTarget::Feature(_) | ToleranceTarget::Relation { .. } => true,
                ToleranceTarget::Dimension(d) => {
                    matches!(inp.pmi.dimensions[d.0].kind, DimensionKind::Size { .. })
                }
                ToleranceTarget::WholePart => false,
            };
            if stacked {
                graphics.push((
                    vec![Key::Tolerance(i)],
                    presentation::tolerance_type(t),
                    presentation::tolerance(t, inp.pmi).notation(),
                    [[0.; 3]; 3],
                    Vec::new(),
                ));
                continue;
            }
            let tip = f
                .and_then(|f| (inp.feature_point)(f.0))
                .unwrap_or(points.first().copied().unwrap_or([0.; 3]));
            let c = presentation::tolerance(t, inp.pmi);
            let name = c.notation();
            let site = f.and_then(|f| {
                inp.part
                    .and_then(|part| crate::presentation::placement::feature_site(part, inp.pmi, f))
            });
            let p = if let Some((point, normal, face)) = site {
                let part = inp
                    .part
                    .ok_or_else(|| "missing annotation geometry".to_string())?;
                let extent = part.face_bounds(face).max_extent() / factor;
                if matches!(part.faces[face].surface, crate::geom::Surface::Plane { .. }) {
                    local_layout.on_feature(point.map(|x| x / factor), normal, &c, extent)
                } else if let Some(axis) = f
                    .and_then(|f| (inp.feature_axis)(f.0))
                    .and_then(crate::geom::unit)
                {
                    let centre = part.bounds().centre().map(|x| x / factor);
                    let axis = crate::geom::scale(
                        axis,
                        if crate::geom::dot(crate::geom::sub(tip, centre), axis) < 0. {
                            -1.
                        } else {
                            1.
                        },
                    );
                    local_layout.on_axis(tip, axis, &c, extent)
                } else {
                    local_layout.place(tip, None, &c)
                }
            } else {
                local_layout.place(tip, f.and_then(|f| (inp.feature_axis)(f.0)), &c)
            };
            drawn.insert(graphics.len(), (c.clone(), p.clone()));
            let (plane, lines) = ([p.origin, p.normal, p.along], p.lines);
            graphics.push((
                vec![Key::Tolerance(i)],
                presentation::tolerance_type(t),
                name,
                plane,
                lines,
            ));
        }
    }
    {
        use crate::{geom, presentation};
        // #403: a feature's size, thread, knurl and controls are one stack, placed together;
        // features are one when they stand for the same faces (a pattern's size may name the
        // group of holes and its frame the holes' faces). Keyed by those faces, not by the
        // items' places in the PartPmi, so the layout does not depend on their order.
        let key = |f: FeatureId| -> Option<(Vec<usize>, FeatureId)> {
            let faces = crate::pmi::sites::feature_faces(inp.pmi, f);
            Some((
                if faces.is_empty() {
                    vec![usize::MAX, f.0]
                } else {
                    faces
                },
                f,
            ))
        };
        let mut stacks =
            BTreeMap::<Vec<usize>, (FeatureId, Vec<(usize, presentation::Callout)>)>::new();
        for (i, d) in inp.pmi.dimensions.iter().enumerate() {
            if inp.retained.contains(&i)
                || presentation::dimension_in(d, inp.pmi)
                    .polylines()
                    .is_empty()
                || is_placed(Key::Dimension(i))
                || measurements.as_ref().is_some_and(|m| m[i].is_some())
            {
                continue;
            }
            if let DimensionKind::Size { feature, .. } = d.kind
                && let Some(f) = key(feature)
            {
                stacks
                    .entry(f.0)
                    .or_insert_with(|| (f.1, Vec::new()))
                    .1
                    .push((
                        inp.symbols.len() + i,
                        presentation::dimension_in(d, inp.pmi),
                    ));
            }
        }
        for (i, t) in inp.pmi.threads.iter().enumerate() {
            if let Some(g) = placed.iter().find(|g| g.0.contains(&Key::Thread(i))) {
                graphics.push(g.clone());
                continue;
            }
            let c = local_layout.break_long(presentation::thread(t, inp.pmi));
            let index = graphics.len();
            graphics.push((
                vec![Key::Thread(i)],
                "thread",
                c.notation(),
                [[0.; 3]; 3],
                Vec::new(),
            ));
            let f = key(t.feature).ok_or_else(|| "thread stack feature missing".to_string())?;
            stacks
                .entry(f.0)
                .or_insert_with(|| (f.1, Vec::new()))
                .1
                .push((index, c));
        }
        // #401: a knurl's callout, linked to its turned_knurl's shape (as a thread's is
        // to its thread's): RP §7.3 lists no knurl, and the feature the knurl is on is not
        // a semantic PMI item.
        for (i, k) in inp.pmi.knurls.iter().enumerate() {
            if let Some(g) = placed.iter().find(|g| g.0.contains(&Key::Knurl(i))) {
                graphics.push(g.clone());
                continue;
            }
            let c = local_layout.break_long(presentation::knurl(k));
            let index = graphics.len();
            graphics.push((
                vec![Key::Knurl(i)],
                "knurl",
                c.notation(),
                [[0.; 3]; 3],
                Vec::new(),
            ));
            let f = key(k.feature).ok_or_else(|| "knurl stack feature missing".to_string())?;
            stacks
                .entry(f.0)
                .or_insert_with(|| (f.1, Vec::new()))
                .1
                .push((index, c));
        }
        for (i, t) in inp.pmi.tolerances.iter().enumerate() {
            if is_placed(Key::Tolerance(i)) {
                continue;
            }
            let feature = match t.target {
                ToleranceTarget::Feature(f) | ToleranceTarget::Relation { relating: f, .. } => {
                    Some(f)
                }
                ToleranceTarget::Dimension(d) => match inp.pmi.dimensions[d.0].kind {
                    DimensionKind::Size { feature, .. } => Some(feature),
                    _ => None,
                },
                ToleranceTarget::WholePart => None,
            };
            if let Some(f) = feature.and_then(key) {
                stacks
                    .entry(f.0)
                    .or_insert_with(|| (f.1, Vec::new()))
                    .1
                    .push((
                        inp.symbols.len() + inp.pmi.dimensions.len() + i,
                        presentation::tolerance(t, inp.pmi),
                    ));
            }
        }
        // Within a stack: sizes, then threads and knurls, then controls, each by its text.
        let ndims = inp.symbols.len() + inp.pmi.dimensions.len();
        let nctrl = ndims + inp.pmi.tolerances.len();
        let rank = |i: usize| {
            if i < ndims {
                0
            } else if i < nctrl {
                2
            } else {
                1
            }
        };
        for (_, stack) in stacks.values_mut() {
            stack.sort_by_cached_key(|(i, c)| (rank(*i), c.notation(), *i));
        }
        let stacked: BTreeSet<_> = stacks
            .values()
            .flat_map(|(_, s)| s.iter().map(|(i, _)| *i))
            .collect();
        let mut bounds = geom::Bounds::empty();
        if let Some(part) = inp.part {
            let b = part.bounds();
            bounds.add(b.min.map(|x| x / factor));
            bounds.add(b.max.map(|x| x / factor));
        } else {
            for &p in points {
                bounds.add(p);
            }
        }
        let mut packed = presentation::placement::Layout::with_unit(bounds, factor);
        packed.share_edges(&local_layout);
        packed.set_clear_space(inp.clear_space);
        packed.inherit_spaces(&local_layout);
        for (_, _, _, plane, lines) in &placed {
            packed.reserve_ink(lines, plane[1], plane[2]);
        }
        for (lines, normal, _) in &corridors {
            packed.reserve_corridor(&lines[0], *normal);
        }
        fixed(&mut packed);
        unclear.extend(local_layout.unclear().iter().cloned());
        for (i, (_, _, _, plane, lines)) in graphics.iter().enumerate() {
            if !stacked.contains(&i) {
                packed.reserve_ink(&lines[..lines.len().saturating_sub(1)], plane[1], plane[2]);
            }
        }
        for (faces, (feature, stack)) in stacks {
            let feature = feature.0;
            let on_axis_with_another = coaxial.contains(&faces);
            let mut sites = inp.part.map_or_else(Vec::new, |part| {
                presentation::placement::callout_sites(part, inp.pmi, FeatureId(feature))
                    .into_iter()
                    .map(|(point, normal, face, end_on)| {
                        (
                            point,
                            normal,
                            end_on,
                            part.face_bounds(face).max_extent(),
                            end_on.is_some(),
                        )
                    })
                    .collect::<Vec<_>>()
            });
            if on_axis_with_another {
                sites.retain(|s| s.2.is_none());
            }
            // A hole on one axis with another keeps its face site, as before #403.
            let fallback = inp.part.and_then(|part| {
                let (point, normal, face) =
                    presentation::placement::feature_site(part, inp.pmi, FeatureId(feature))?;
                on_axis_with_another.then(|| {
                    (
                        point,
                        normal,
                        None,
                        part.face_bounds(face).max_extent(),
                        true,
                    )
                })
            });
            let positions = if !sites.is_empty() || fallback.is_some() {
                let callouts: Vec<_> = stack.iter().map(|(_, c)| c).collect();
                // #403: of a hole's rim points, the one whose leaders are shortest.
                let mut best: Option<(f64, Vec<Placed>, Layout)> = None;
                let local = sites.first().map_or(0., |s| 0.25 * s.3 / factor);
                let mut fallen: Option<(f64, Vec<Placed>, Layout)> = None;
                let facing = inp.part.and_then(|part| {
                    presentation::placement::shaft_end(part, inp.pmi, FeatureId(feature))
                });
                for (point, normal, end_on, extent, hole) in sites.into_iter().chain(fallback) {
                    let mut candidate = packed.clone();
                    candidate.set_facing(facing);
                    let anchor = point.map(|x| x / factor);
                    let positions = if stack.len() == 1 {
                        vec![candidate.on_label(
                            anchor,
                            normal,
                            end_on,
                            callouts[0],
                            extent / factor,
                        )]
                    } else {
                        // At the mouth the stack stands off the rim, beside the opening, not
                        // across it; at a face site it straddles as before.
                        candidate.stack(
                            anchor,
                            normal,
                            end_on,
                            hole && end_on.is_none(),
                            &callouts,
                            extent / factor,
                        )
                    };
                    let reach = positions
                        .iter()
                        .flat_map(|p| p.lines.last().into_iter().flatten())
                        .map(|q| geom::dist(anchor, *q))
                        .fold(0., f64::max);
                    let slot = if end_on.is_none() && hole {
                        &mut fallen
                    } else {
                        &mut best
                    };
                    // A clear placement first; then the first (preferred: text across the
                    // part's length) rim within the local bound; else the nearest.
                    let clear = candidate.was_clear();
                    if slot.as_ref().is_none_or(|(r, _, old)| {
                        (clear && !old.was_clear())
                            || (clear == old.was_clear() && *r > local && packed.nearer(reach, *r))
                    }) {
                        *slot = Some((reach, positions, candidate));
                    }
                }
                // The mouth unless it is crowded: its leaders longer than a quarter of the
                // hole (the local-callout bound) where the face site's are not.
                if let Some(f) = fallen
                    && best.as_ref().is_none_or(|(r, _, b)| {
                        (f.2.was_clear() && !b.was_clear())
                            || (f.2.was_clear() == b.was_clear() && *r > local && f.0 <= local)
                    })
                {
                    best = Some(f);
                }
                let (_, positions, mut chosen) =
                    best.ok_or_else(|| "no callout site".to_string())?;
                chosen.set_facing(None);
                packed = chosen;
                // Later callouts keep off these leaders too.
                for p in &positions {
                    if let Some(leader) = p.lines.last() {
                        packed.reserve_ink(std::slice::from_ref(leader), p.normal, p.along);
                    }
                }
                positions
            } else {
                stack
                    .iter()
                    .map(|(_, c)| {
                        packed.place(
                            (inp.feature_point)(feature).unwrap_or([0.; 3]),
                            (inp.feature_axis)(feature),
                            c,
                        )
                    })
                    .collect()
            };
            for ((i, c), p) in stack.into_iter().zip(positions) {
                drawn.insert(i, (c, p.clone()));
                graphics[i].3 = [p.origin, p.normal, p.along];
                graphics[i].4 = p.lines;
            }
        }
        local_layout = packed;
    }
    // The measured ladder already avoids annotations. Include placed notes
    // and finishes before that pass, even though generated ones follow it.
    for g in &placed {
        if !graphics.iter().any(|old| old.0 == g.0) {
            graphics.push(g.clone());
        }
    }
    if let Some(part) = inp.part {
        use crate::presentation::{self, linear};
        let measurements = measurements
            .as_ref()
            .ok_or_else(|| "missing linear measurements".to_string())?;
        let mut ladder = linear::Ladder::compact(part.bounds());
        // #431: the callouts' clear spaces are kept clear of the dimensions, and theirs of
        // what follows.
        ladder.set_clear_space(inp.clear_space);
        for (space, normal) in local_layout.spaces() {
            ladder.keep_space(
                space.iter().map(|p| p.map(|x| x * factor)).collect(),
                *normal,
            );
        }
        for o in &inp.obstacles {
            let mut b = crate::geom::Bounds::empty();
            for p in o.ink.iter().chain(&o.lines).flatten() {
                b.add(p.map(|x| x * factor));
            }
            ladder.reserve_dimension(b, o.normal, o.along);
        }
        for (i, (_, _, _, plane, lines)) in graphics.iter().enumerate() {
            if i < inp.symbols.len()
                || i >= inp.symbols.len() + inp.pmi.dimensions.len()
                || is_placed(graphics[i].0[0])
                || measurements[i - inp.symbols.len()].is_none()
            {
                let mut b = crate::geom::Bounds::empty();
                for p in lines.iter().take(lines.len().saturating_sub(1)).flatten() {
                    b.add(p.map(|x| x * factor));
                }
                if i >= inp.symbols.len() && i < inp.symbols.len() + inp.pmi.dimensions.len() {
                    ladder.reserve_dimension(b, plane[1], plane[2]);
                } else {
                    ladder.reserve_annotation(b, plane[1]);
                }
            }
        }
        let mut order: Vec<_> = measurements
            .iter()
            .enumerate()
            .filter(|(i, _)| !is_placed(Key::Dimension(*i)))
            .filter_map(|(i, m)| m.as_ref().map(|m| (i, m)))
            .collect();
        // Shortest first; equal lengths by index, whatever rounding noise separates them.
        let step = 1e-6 * inp.part.map_or(1., |p| p.bounds().max_extent().max(1.));
        order.sort_by_key(|(i, m)| (crate::geom::quantized(m.length(), step), *i));
        for (i, m) in order {
            let c = presentation::dimension_in(&inp.pmi.dimensions[i], inp.pmi);
            let p = ladder.draw(m, &c).placed;
            if inp.clear_space.is_some() && !ladder.was_spaced() {
                unclear.push(c.notation());
            }
            // The ladder works in millimetres; everything else here is in file units.
            let file = |q: V3| q.map(|x| x / factor);
            let p = Placed {
                anchor: file(p.anchor),
                origin: file(p.origin),
                text_origin: file(p.text_origin),
                text_scale: p.text_scale / factor,
                lines: p
                    .lines
                    .into_iter()
                    .map(|l| l.into_iter().map(file).collect())
                    .collect(),
                ..p
            };
            if let Some(space) = ladder.last_space().filter(|_| inp.clear_space.is_some()) {
                let corners: Vec<V3> = space.iter().map(|q| q.map(|x| x / factor)).collect();
                if let Some(end) = ladder.last_end() {
                    dimension_ends.insert(inp.symbols.len() + i, end.map(|x| x / factor));
                }
                local_layout.keep_space(corners, p.normal);
                for line in &p.lines {
                    local_layout.keep_line(line.clone(), p.normal);
                }
            }
            drawn.insert(inp.symbols.len() + i, (c, p.clone()));
            let g = &mut graphics[inp.symbols.len() + i];
            g.3 = [p.origin, p.normal, p.along];
            g.4 = p.lines;
        }
    }
    {
        use crate::presentation::{self, notes};
        // Discard preliminary packing strokes: only the final graphics occupy
        // the notes search, including extension lines and source placements.
        local_layout.clear_notes_ink();
        for (_, _, _, _, lines) in &graphics {
            local_layout.reserve(lines);
        }
        // Kept foreign callouts are obstacles too; reserve each separately so
        // empty space between distant annotations remains available.
        for lines in &inp.kept {
            local_layout.reserve(lines);
        }
        for o in &inp.obstacles {
            for lines in [&o.ink, &o.lines] {
                if !lines.is_empty() {
                    local_layout.reserve(lines);
                }
            }
        }
        for (row, feature) in notes::feature_notes(inp.pmi) {
            let property = Key::Property(row.source);
            if is_placed(property) {
                continue;
            }
            if let Some(missing) = row
                .text
                .chars()
                .find(|&c| !presentation::font().supports(c))
            {
                warnings.push(format!("part {} feature note {:?}: no generated callout for unsupported glyph {missing:?}; semantic text retained", inp.part_index, row.source));
                continue;
            }
            let c = local_layout.break_long(presentation::label(&row.text));
            if c.polylines().is_empty() {
                warnings.push(format!(
                    "part {} feature note {:?}: no visible text ink; semantic text retained",
                    inp.part_index, row.source
                ));
                continue;
            }
            let p = if let Some((point, normal, extent)) = inp.part.and_then(|part| {
                presentation::placement::feature_site(part, inp.pmi, feature).map(
                    |(point, normal, face)| {
                        (point, normal, part.face_bounds(face).max_extent() / factor)
                    },
                )
            }) {
                local_layout.on_label(point.map(|x| x / factor), normal, None, &c, extent)
            } else {
                local_layout.place(
                    (inp.feature_point)(feature.0).unwrap_or([0.; 3]),
                    (inp.feature_axis)(feature.0),
                    &c,
                )
            };
            drawn.insert(graphics.len(), (c.clone(), p.clone()));
            graphics.push((
                vec![property],
                "feature note",
                c.notation(),
                [p.origin, p.normal, p.along],
                p.lines,
            ));
        }
        for (i, t) in inp
            .pmi
            .surface_textures
            .iter()
            .enumerate()
            .filter(|(_, t)| t.on.is_some())
        {
            if is_placed(Key::Property(notes::Source::Texture(i))) {
                continue;
            }
            let f = t.on.ok_or_else(|| "missing texture feature".to_string())?;
            let part = inp
                .part
                .as_ref()
                .ok_or_else(|| "texture geometry unavailable".to_string())?;
            let (_, _, face) = presentation::placement::feature_site(part, inp.pmi, f)
                .ok_or_else(|| "surface texture has no interior face site".to_string())?;
            let sites = presentation::placement::surface_sites(part, face)
                .into_iter()
                .map(|(point, normal)| (point.map(|x| x / factor), normal))
                .collect::<Vec<_>>();
            let c = notes::surface_texture(t);
            let p = local_layout
                .surface(&sites, &c)
                .ok_or_else(|| "surface texture has no interior tip site".to_string())?;
            drawn.insert(graphics.len(), (c.clone(), p.clone()));
            graphics.push((
                vec![Key::Property(notes::Source::Texture(i))],
                "surface roughness",
                c.notation(),
                [p.origin, p.normal, p.along],
                p.lines,
            ));
        }
        let rows: Vec<_> = notes::general_notes(inp.pmi)
            .into_iter()
            .filter(|r| !is_placed(Key::Property(r.source)))
            .collect();
        if !rows.is_empty() {
            let c = notes::notes_block(&rows);
            let p = local_layout.notes(&c);
            let scale = c.scale_to(local_layout.text_height());
            for (i, text) in c.letters.iter().enumerate() {
                let row = &rows[i.saturating_sub(1)];
                let lines = presentation::font().text(&text.text, text.size).lines;
                note_pieces.push((
                    Key::Property(row.source),
                    lines
                        .into_iter()
                        .map(|line| {
                            line.into_iter()
                                .map(|q| {
                                    [
                                        p.origin[0] + (q[0] + text.at[0]) * scale,
                                        p.origin[1],
                                        p.origin[2] + (q[1] + text.at[1]) * scale,
                                    ]
                                })
                                .collect()
                        })
                        .collect(),
                ));
            }
            let definitions: BTreeSet<_> = rows.iter().map(|r| Key::Property(r.source)).collect();
            drawn.insert(graphics.len(), (c.clone(), p.clone()));
            graphics.push((
                definitions.into_iter().collect(),
                "note",
                c.cells.join("\n"),
                [p.origin, p.normal, p.along],
                p.lines,
            ));
        }
    }
    // #395: a datum target symbol per target (ISO 5459 §6.3; PMI practice §8.4 Table 18
    // 'datum target'), linked to the target (§7.3). Placed last, so that the callouts
    // above keep their places. A point target's cross is drawn at the target, in the
    // callout's plane so that the callout stays one coplanar occurrence (§8.3.1).
    {
        use crate::geom;
        for (_, kind, _, _, lines) in &graphics {
            if *kind == "note" {
                local_layout.reserve(lines);
            }
        }
        for (i, t) in inp.pmi.datum_targets.iter().enumerate() {
            let target = Key::Target(i);
            if is_placed(target) {
                continue;
            }
            let letter = inp
                .pmi
                .datums
                .iter()
                .find(|d| d.targets().contains(&DatumTargetId(i)))
                .map_or("", |d| d.label().as_str());
            let label = format!("{letter}{}", t.number());
            let c = crate::presentation::datum_target(&label, t.shape());
            let p = if let Some(placement) = t.placement() {
                // The placement in the layout's unit, whatever the PMI's (#348: an inch part
                // previewed in millimetres).
                let anchor = placement.origin.each_ref().map(|l| l.mm() / factor);
                let axis = placement
                    .axis
                    .as_ref()
                    .map(|d| d.0.each_ref().map(Decimal::to_f64));
                match axis {
                    Some(outward) => local_layout.on_target(anchor, outward, &c),
                    None => local_layout.place(anchor, None, &c),
                }
            } else {
                let (TargetShape::Area(f) | TargetShape::Curve(f)) = *t.shape() else {
                    return Err(format!("datum target {label} has no placement"));
                };
                let tip = (inp.feature_point)(f.0).ok_or_else(|| {
                    format!("datum target {label}: its feature has no point for its symbol")
                })?;
                match inp
                    .part
                    .and_then(|part| crate::presentation::placement::feature_site(part, inp.pmi, f))
                {
                    Some((point, normal, _)) => {
                        local_layout.on_target(point.map(|x| x / factor), normal, &c)
                    }
                    None => local_layout.place(tip, (inp.feature_axis)(f.0), &c),
                }
            };
            let mut lines = p.lines.clone();
            // The target drawn on its surface (ASME Y14.5M-1994 §4.6.1, ISO 5459 §6.3),
            // in the placement's XY plane: a point's cross; a circle's or rectangle's
            // outline, hatched as an area; a circular curve's outline. A separate
            // coplanar occurrence of the callout (PMI practice §8.3.1).
            let surface = t
                .placement()
                .and_then(|pl| {
                    let o = pl.origin.each_ref().map(|l| l.mm() / factor);
                    let z = geom::unit(pl.axis.as_ref()?.0.each_ref().map(Decimal::to_f64))?;
                    let x = pl
                        .ref_direction
                        .as_ref()
                        .map(|d| d.0.each_ref().map(Decimal::to_f64))
                        .and_then(|d| geom::unit(geom::sub(d, geom::scale(z, geom::dot(d, z)))))
                        .unwrap_or_else(|| geom::default_x_axis(z));
                    let y = geom::cross(z, x);
                    let at = |u: f64, v: f64| {
                        geom::add(o, geom::add(geom::scale(x, u), geom::scale(y, v)))
                    };
                    Some(target_surface_ink(
                        t.shape(),
                        factor,
                        0.5 * local_layout.text_height(),
                        &at,
                    ))
                })
                .unwrap_or_default();
            if surface.is_empty() && matches!(t.shape(), TargetShape::Point) {
                // No surface normal: the cross in the callout's plane.
                use crate::geom::{add, cross, scale, sub};
                let s = 0.5 * local_layout.text_height();
                let up = cross(p.normal, p.along);
                let leader = lines.pop();
                for d in [add(p.along, up), sub(p.along, up)] {
                    let d = scale(d, s / 2f64.sqrt());
                    lines.push(vec![sub(p.anchor, d), add(p.anchor, d)]);
                }
                lines.extend(leader);
            }
            if !surface.is_empty() {
                surface_ink.insert(target, surface);
            }
            drawn.insert(
                graphics.len(),
                (
                    c.clone(),
                    Placed {
                        lines: lines.clone(),
                        ..p.clone()
                    },
                ),
            );
            graphics.push((
                vec![target],
                "datum target",
                format!("Datum target {label}"),
                [p.origin, p.normal, p.along],
                lines,
            ));
        }
    }
    // A dimension with no stated text has no new ink to place. Its source
    // presentation can still be retained and linked to the written dimension.

    unclear.extend(local_layout.unclear().iter().cloned());
    unclear.dedup();
    // #431: each callout's clear space by the one rule, from its placement.
    let mut clear_spaces = BTreeMap::new();
    let mut text_corners = BTreeMap::new();
    let options = crate::pmi::write::LayoutOptions {
        clear_space_beside_text: inp.clear_space,
        draws_in_clear_space: inp.draws_in_clear_space,
    };
    if inp.clear_space.is_some() {
        // Unless the caller draws in the spaces, each label stands centred in its slot (its
        // label and its space), half the space's width back toward the space: laid out as
        // before, only the label and its leader's end move. A measured dimension's space is
        // beyond its extension line and a surface symbol stands on its surface: neither moves.
        let shift = options.centring_shift(local_layout.text_height());
        let centred: BTreeSet<usize> = drawn
            .keys()
            .copied()
            .filter(|&i| {
                shift > 0.
                    && !dimension_ends.contains_key(&i)
                    && !matches!(graphics[i].1, "note" | "surface roughness")
                    && !graphics[i].4.is_empty()
            })
            .collect();
        for (&i, (c, p)) in drawn.iter_mut() {
            if !centred.contains(&i) {
                continue;
            }
            let delta = crate::geom::scale(p.along, -shift);
            let text = c.polylines().len();
            centre_in_slot(&mut graphics[i].4, text, delta, p.along);
            centre_in_slot(&mut p.lines, text, delta, p.along);
            p.origin = crate::geom::add(p.origin, delta);
            p.text_origin = crate::geom::add(p.text_origin, delta);
            graphics[i].3[0] = p.origin;
        }
        for (&i, (c, p)) in &drawn {
            if graphics[i].1 == "note" || graphics[i].4.is_empty() {
                continue;
            }
            let clear = !unclear.contains(&c.notation());
            if let Some(mut space) = local_layout.clear_space_of(c, p, clear) {
                text_corners.insert(i, space.origin);
                if centred.contains(&i) {
                    space.origin =
                        crate::geom::add(space.origin, crate::geom::scale(space.x_axis, shift));
                    space.centred = true;
                }
                // A measured dimension's, beyond its line end, by the rule read-back uses.
                if let Some(end) = dimension_ends.get(&i)
                    && let Some(corners) = options.clear_space_corners_beyond(
                        space.origin,
                        space.x_axis,
                        space.normal,
                        local_layout.text_height(),
                        *end,
                    )
                {
                    space.origin = corners[0];
                }
                clear_spaces.insert(i, space);
            }
        }
    }
    warnings.extend(unclear.into_iter().map(|name| {
        format!(
            "{name}: no spot clear of the part and the other graphics; placed at the best available"
        )
    }));
    Ok(Output {
        graphics,
        surface_ink,
        note_pieces,
        warnings,
        text_height: local_layout.text_height(),
        drawn,
        clear_spaces,
        text_corners,
        dimension_ends,
    })
}

/// Move a callout's label, its first `text` lines, by `delta` along its text direction `along`
/// (#431: centred in its slot), and its leader's end, the last line's last point, with it: the
/// leader then ends at the same point of the label, its shoulder along `along` lengthened or a
/// shoulder added.
#[cfg(feature = "presentation")]
fn centre_in_slot(lines: &mut [Vec<V3>], text: usize, delta: V3, along: V3) {
    use crate::geom;
    let round = |p: V3| p.map(|x| (x * 1e6).round() / 1e6 + 0.);
    for line in lines.iter_mut().take(text) {
        for q in line.iter_mut() {
            *q = round(geom::add(*q, delta));
        }
    }
    if lines.len() <= text {
        return;
    }
    let Some(leader) = lines.last_mut() else {
        return;
    };
    let n = leader.len();
    if n < 2 {
        return;
    }
    let end = round(geom::add(leader[n - 1], delta));
    let last = geom::sub(leader[n - 1], leader[n - 2]);
    let shoulder = geom::norm(geom::cross(last, along)) <= 1e-9 * geom::norm(last).max(1e-300);
    if shoulder {
        leader[n - 1] = end;
    } else {
        leader.push(end);
    }
}

/// A target's ink on its surface, `at(u, v)` mapping the placement's XY plane (§6.6.1
/// Table 10): a point's cross of half-size `cross`; a circle's or rectangle's outline with
/// 45° section lines, ten across (an area target, ASME Y14.5M-1994 Fig. 4-41); a circular
/// curve's outline. Lines and explicit targets have none.
#[cfg(feature = "presentation")]
fn target_surface_ink(
    shape: &TargetShape,
    factor: f64,
    cross: f64,
    at: &dyn Fn(f64, f64) -> [f64; 3],
) -> Vec<Vec<[f64; 3]>> {
    let round = |p: [f64; 3]| p.map(|x| (x * 1e6).round() / 1e6 + 0.);
    let circle = |r: f64| -> Vec<[f64; 3]> {
        (0..=64)
            .map(|i| {
                let t = f64::from(i) * std::f64::consts::TAU / 64.;
                round(at(r * libm::cos(t), r * libm::sin(t)))
            })
            .collect()
    };
    // Section lines along (1, 1), at offsets t across them, each clipped to [lo, hi] in u.
    let hatch = |size: f64, clip: &dyn Fn(f64) -> Option<(f64, f64)>| -> Vec<Vec<[f64; 3]>> {
        let step = size / 10.;
        let mut out = Vec::new();
        let n = (size / step).ceil() as i64;
        for k in -n..=n {
            let t = k as f64 * step;
            if let Some((lo, hi)) = clip(t).filter(|(lo, hi)| hi - lo > 1e-9) {
                let h = std::f64::consts::FRAC_1_SQRT_2;
                let p = |u: f64| round(at((t + u) * h, (u - t) * h));
                out.push(vec![p(lo), p(hi)]);
            }
        }
        out
    };
    match shape {
        TargetShape::Point => {
            let d = cross * std::f64::consts::FRAC_1_SQRT_2;
            vec![
                vec![round(at(-d, -d)), round(at(d, d))],
                vec![round(at(-d, d)), round(at(d, -d))],
            ]
        }
        TargetShape::Circle { diameter } => {
            let r = diameter.mm() / factor / 2.;
            let mut ink = vec![circle(r)];
            ink.extend(hatch(2. * r, &|t: f64| {
                (t.abs() < r).then(|| {
                    let h = (r * r - t * t).sqrt();
                    (-h, h)
                })
            }));
            ink
        }
        TargetShape::CircularCurve { diameter } => vec![circle(diameter.mm() / factor / 2.)],
        TargetShape::Rectangle { length, width } => {
            let (a, b) = (length.mm() / factor / 2., width.mm() / factor / 2.);
            let mut ink = vec![vec![
                round(at(-a, -b)),
                round(at(a, -b)),
                round(at(a, b)),
                round(at(-a, b)),
                round(at(-a, -b)),
            ]];
            // |(t + u)/√2| ≤ a and |(u − t)/√2| ≤ b.
            let s = std::f64::consts::SQRT_2;
            ink.extend(hatch(2. * a.max(b), &|t: f64| {
                let lo = (-a * s - t).max(-b * s + t);
                let hi = (a * s - t).min(b * s + t);
                (lo < hi).then_some((lo, hi))
            }));
            ink
        }
        _ => Vec::new(),
    }
}

/// A feature's first point, as the writer's `first_point` of its first anchor finds it in the
/// file: a face's first bound's first edge's start (or its vertex loop's vertex), an edge's
/// start, a geometry item's point; through groups, derivations and datums. Millimetres.
pub(crate) fn feature_point(part: &Part, p: &PartPmi, f: usize) -> Option<V3> {
    feature_point_at(part, p, f, 0)
}
fn feature_point_at(part: &Part, p: &PartPmi, f: usize, depth: usize) -> Option<V3> {
    if depth > p.features.len() {
        return None;
    }
    match p.features.get(f)? {
        Feature::Items(items) => items.iter().find_map(|a| match *a {
            Anchor::Face(x) => {
                let face = part.faces.get(x.0)?;
                let first = face.loops.first()?;
                let start = first
                    .edges
                    .first()
                    .and_then(|&(e, _)| part.edges.get(e).map(|e| e.start))
                    .or(first.vertex)?;
                // On a surface of revolution, the end of the face farther along its axis from
                // the part's centre: a hole's or shaft's outer end, whatever the loops' order.
                let axis = match face.surface {
                    crate::geom::Surface::Cylinder { frame, .. }
                    | crate::geom::Surface::Cone { frame, .. } => crate::geom::unit(frame.z),
                    _ => None,
                };
                Some(axis.map_or(start, |axis| {
                    let centre = part.bounds().centre();
                    let far = |q: V3| crate::geom::dot(crate::geom::sub(q, centre), axis).abs();
                    face.loops
                        .iter()
                        .flat_map(|l| l.edges.iter())
                        .filter_map(|&(e, _)| part.edges.get(e).map(|e| e.start))
                        .fold(
                            start,
                            |best, q| if far(q) > far(best) + 1e-9 { q } else { best },
                        )
                }))
            }
            Anchor::Edge(x) => part.edges.get(x.0).map(|e| e.start),
            // A geometry item's own point, in its stated length unit (#348: an inch file's
            // derived points, previewed in millimetres).
            Anchor::Geometry(g) => p.geometry.get(g.0).and_then(|g| {
                let mm = g.length_unit.as_ref().map_or(1., |u| u.millimetres());
                crate::pmi::write::geometry_point(&g.item).map(|q| q.map(|x| x * mm))
            }),
        }),
        Feature::Group { members, .. } | Feature::Derived { from: members, .. } => members
            .iter()
            .find_map(|m| feature_point_at(part, p, m.0, depth + 1)),
        Feature::Datum(d) => p
            .datum_supports(*d)
            .iter()
            .find_map(|m| feature_point_at(part, p, m.0, depth + 1)),
    }
}
/// The axis of a feature's first cylinder, cone or torus face.
pub(crate) fn feature_axis(part: &Part, p: &PartPmi, f: usize) -> Option<V3> {
    feature_axis_at(part, p, f, 0)
}
fn feature_axis_at(part: &Part, p: &PartPmi, f: usize, depth: usize) -> Option<V3> {
    if depth > p.features.len() {
        return None;
    }
    match p.features.get(f)? {
        Feature::Items(items) => items.iter().find_map(|a| {
            let Anchor::Face(x) = a else { return None };
            match part.faces.get(x.0)?.surface {
                crate::geom::Surface::Cylinder { frame, .. }
                | crate::geom::Surface::Cone { frame, .. }
                | crate::geom::Surface::Torus { frame, .. } => Some(frame.z),
                _ => None,
            }
        }),
        Feature::Group { members, .. } | Feature::Derived { from: members, .. } => members
            .iter()
            .find_map(|m| feature_axis_at(part, p, m.0, depth + 1)),
        Feature::Datum(_) => None,
    }
}
