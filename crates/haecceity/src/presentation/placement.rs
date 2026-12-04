//! Feature-local model annotation placement and a deterministic stagger; no sheet layout.
use super::Callout;
use crate::geom::{self, Bounds, V3};
pub use crate::pmi::sites::{
    callout_site, callout_sites, face_site, feature_site, shaft_end, surface_sites, text_height,
};

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Placed {
    pub anchor: V3,
    pub origin: V3,
    pub normal: V3,
    pub along: V3,
    pub lines: Vec<Vec<V3>>,
    /// Actual transform used to stroke local callout coordinates into the model.
    pub text_origin: V3,
    pub text_scale: f64,
}

/// A clear space kept beside a callout's text start (#431; `pmi::write::LayoutOptions`): the
/// corner on the text start edge (the text box's lower-left), the text direction, the plane's
/// normal and the size, in the layout's unit. The space spans `origin − u·x_axis + v·up`,
/// `0 ≤ u ≤ width`, `0 ≤ v ≤ height`, `up` being `normal × x_axis`. `clear` is whether the
/// callout was placed at a spot clear of the part and the other graphics. `centred`, that the
/// label stands centred in its slot, half the width back from `origin` (the caller does not
/// draw in the space).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct ClearSpace {
    pub origin: V3,
    pub x_axis: V3,
    pub normal: V3,
    pub width: f64,
    pub height: f64,
    pub clear: bool,
    pub centred: bool,
}

/// One row of a stacked callout, in the stack's local coordinates (#431): its text box's
/// lower-left, its ink rectangle (where its leader attaches) and its scale and scope rings.
#[derive(Clone, Copy)]
pub(crate) struct Row {
    anchor: [f64; 2],
    rect: [[f64; 2]; 2],
    scale: f64,
    rings: u8,
}

/// The lower-left of a callout's text box (or frame) in its local coordinates: its cells' boxes'
/// lower-left (a datum's frame or a datum target's circle is laid out about its centre), else
/// the local origin (a label's padded box, a frame, a surface symbol).
pub(crate) fn text_box_lower_left(c: &Callout) -> [f64; 2] {
    if c.cell_boxes.is_empty() {
        return [0., 0.];
    }
    c.cell_boxes.iter().fold([f64::INFINITY; 2], |m, b| {
        [
            m[0].min(b[0][0]).min(b[1][0]),
            m[1].min(b[0][1]).min(b[1][1]),
        ]
    })
}

/// The clear space's corners beside text whose box's lower-left is `origin`.
fn space_corners(origin: V3, along: V3, normal: V3, [w, h]: [f64; 2]) -> Vec<V3> {
    let up = geom::cross(normal, along);
    let back = geom::add(origin, geom::scale(along, -w));
    vec![
        origin,
        back,
        geom::add(back, geom::scale(up, h)),
        geom::add(origin, geom::scale(up, h)),
    ]
}

/// Whether a point lies within half a text height of the plane through `at` of normal `normal`,
/// that plane being parallel to `n`.
fn coplanar(n: V3, normal: V3, p: V3, at: V3, h: f64) -> bool {
    geom::dot(n, normal).abs() > 1. - 1e-6 && geom::dot(geom::sub(p, at), normal).abs() <= 0.5 * h
}

/// Whether polyline `line` keeps `clearance` from convex polygon `space`, seen along `normal`,
/// counting only its segments within half a text height of the polygon's plane.
fn line_clears(line: &[V3], space: &[V3], normal: V3, h: f64, clearance: f64) -> bool {
    line.windows(2).all(|s| {
        !(coplanar(normal, normal, s[0], space[0], h)
            && coplanar(normal, normal, s[1], space[0], h))
            || super::linear::projected_clearance(space, s, normal) >= clearance
    })
}

#[derive(Clone, Copy, Default)]
struct Packing<'a> {
    columns: Option<&'a [f64]>,
    align_start: bool,
    ink_bounds: bool,
    /// Rows straddle the anchor (a hole's stack) instead of standing a gap outside it.
    feature_origin: bool,
    scale: Option<f64>,
    /// A stack's rows (#431): each keeps its own clear space and has its own leader.
    rows: Option<&'a [Row]>,
}

#[derive(Clone)]
pub struct Layout {
    bounds: Bounds,
    axes: [usize; 3],
    height: f64,
    occupied: Vec<Bounds>,
    occupied_normals: Vec<Option<V3>>,
    notes_ink: Vec<Vec<V3>>,
    view_local: bool,
    callouts: Vec<Vec<V3>>,
    /// Datum targets' symbols, kept apart from each other in every view: set beside their
    /// points, two on faces meeting at a corner could overlap there.
    marks: Vec<Vec<V3>>,
    /// Placing a datum target's symbol.
    target: bool,
    /// Extension lines to come, with their plane's normal: kept clear in that plane (#403).
    corridors: Vec<(Vec<V3>, V3)>,
    /// The part's visible edges seen along each principal direction, in millimetres (#403):
    /// a callout keeps clear of them as its plane is read.
    edges: std::sync::Arc<Edges>,
    mm: f64,
    /// Whether the last placement found a clear spot.
    clear: bool,
    /// The side a shaft's end-on callouts read from (its free end), while placing them.
    facing: Option<V3>,
    /// The callouts placed at the best spot available because no spot was clear.
    unclear: Vec<String>,
    notes_bottom: Option<f64>,
    /// The clear space asked for beside each callout's text, in text heights (#431).
    clear_space: Option<[f64; 2]>,
    /// Clear spaces kept so far, with their plane's normal (#431).
    spaces: Vec<(Vec<V3>, V3)>,
    /// Leaders, extension and dimension lines drawn so far, with their plane's normal: kept out
    /// of clear spaces in that plane (#431).
    leaders: Vec<(Vec<V3>, V3)>,
}
impl Layout {
    pub fn new(bounds: Bounds) -> Self {
        Self::with_unit(bounds, 1.)
    }
    /// Pack parallel planes together, without moving text to clear unrelated camera planes.
    #[cfg(test)]
    pub(crate) fn for_views(bounds: Bounds) -> Self {
        Self {
            view_local: true,
            ..Self::new(bounds)
        }
    }
    pub fn with_unit(bounds: Bounds, mm_per_unit: f64) -> Self {
        let mut axes = [0, 1, 2];
        let step = 1e-6 * bounds.max_extent().max(1.);
        axes.sort_by_key(|&a| (-geom::quantized(bounds.max[a] - bounds.min[a], step), a));
        let largest = if bounds.max_extent().is_finite() {
            bounds.max_extent().max(1e-6)
        } else {
            1.
        };
        Self {
            bounds,
            axes,
            height: text_height(largest * mm_per_unit) / mm_per_unit,
            occupied: Vec::new(),
            occupied_normals: Vec::new(),
            notes_ink: Vec::new(),
            view_local: false,
            callouts: Vec::new(),
            marks: Vec::new(),
            target: false,
            corridors: Vec::new(),
            edges: std::sync::Arc::new(Edges::default()),
            mm: mm_per_unit,
            clear: true,
            facing: None,
            unclear: Vec::new(),
            notes_bottom: None,
            clear_space: None,
            spaces: Vec::new(),
            leaders: Vec::new(),
        }
    }
    /// Keep a clear space of `size` (width × height, in text heights) beside each callout's
    /// text start (#431).
    pub(crate) fn set_clear_space(&mut self, size: Option<[f64; 2]>) {
        self.clear_space = size;
    }
    /// The clear space's size in the layout's unit, when one is asked for.
    fn space_size(&self) -> Option<[f64; 2]> {
        self.clear_space
            .map(|[w, h]| [w * self.height, h * self.height])
    }
    /// The clear space beside a placed callout's text start, by the one rule (#431).
    pub(crate) fn clear_space_of(
        &self,
        c: &Callout,
        p: &Placed,
        clear: bool,
    ) -> Option<ClearSpace> {
        let [width, height] = self.space_size()?;
        let ll = text_box_lower_left(c);
        let up = geom::cross(p.normal, p.along);
        let origin = geom::add(
            p.text_origin,
            geom::add(
                geom::scale(p.along, ll[0] * p.text_scale),
                geom::scale(up, ll[1] * p.text_scale),
            ),
        );
        origin.iter().all(|x| x.is_finite()).then_some(ClearSpace {
            origin,
            x_axis: p.along,
            normal: p.normal,
            width,
            height,
            clear,
            centred: false,
        })
    }
    /// Keep a clear space (its corners, in a plane of `normal`) free of later callouts.
    pub(crate) fn keep_space(&mut self, space: Vec<V3>, normal: V3) {
        let mut b = Bounds::empty();
        for &p in &space {
            b.add(p);
        }
        self.occupied.push(b);
        self.occupied_normals.push(Some(normal));
        self.callouts.push(space.clone());
        self.spaces.push((space, normal));
    }
    /// Keep later clear spaces off a drawn leader, extension or dimension line.
    pub(crate) fn keep_line(&mut self, line: Vec<V3>, normal: V3) {
        if line.len() >= 2 {
            self.leaders.push((line, normal));
        }
    }
    /// The clear spaces kept so far, with their planes' normals.
    pub(crate) fn spaces(&self) -> &[(Vec<V3>, V3)] {
        &self.spaces
    }
    /// Another layout's clear spaces and lines, kept here too.
    pub(crate) fn inherit_spaces(&mut self, other: &Layout) {
        for (space, normal) in &other.spaces {
            self.keep_space(space.clone(), *normal);
        }
        self.leaders.extend(other.leaders.iter().cloned());
    }
    pub fn text_height(&self) -> f64 {
        self.height
    }
    /// A long one-line label (a knurl or thread callout, a note) broken into lines for drawing,
    /// so it is not drawn as one very wide line (#430, #497). Its text, notation and text cell
    /// state the one line; only the drawing is broken. Long is the paragraph cap's bound: wider
    /// at the text height than 32% of the part's extent. A long label is broken after each
    /// "; ", the semicolon ending its line; then any line still wider than [`wrap_width`] is
    /// wrapped greedily at its spaces, never inside a word (a word wider than that stands whole
    /// on its own line). Any other callout is returned as it is.
    pub(crate) fn break_long(&self, c: Callout) -> Callout {
        let [text] = c.letters.as_slice() else {
            return c;
        };
        let cap = width_cap(self.height, self.bounds.max_extent());
        let scale = c.scale_to(self.height);
        if !c.strokes.is_empty()
            || !c.arcs.is_empty()
            || text.text.contains('\n')
            || !text.text.contains(' ')
            || c.size[0] * scale <= cap
        {
            return c;
        }
        // The widest a line's ink may be, in the label's units: the wrap width less the label's
        // padding (its 3.6 against the 3 text height).
        let room = wrap_width(self.height) / scale
            - (c.size[0] - super::text_width(&text.text, text.size));
        let mut lines: Vec<String> = vec![];
        for part in text.text.split_inclusive("; ") {
            let part = part.strip_suffix(' ').unwrap_or(part);
            let mut line = String::new();
            for word in unbroken_runs(part) {
                let word = word.as_str();
                let longer = if line.is_empty() {
                    word.to_owned()
                } else {
                    format!("{line} {word}")
                };
                if !line.is_empty() && super::text_width(&longer, text.size) > room {
                    lines.push(std::mem::replace(&mut line, word.to_owned()));
                } else {
                    line = longer;
                }
            }
            if !line.is_empty() {
                lines.push(line);
            }
        }
        if lines.len() < 2 {
            return c;
        }
        let mut broken = super::label(&lines.join("\n"));
        broken.added_breaks = lines.len() - 1;
        // The box holds every line drawn (#469): a callout placed by its box (`place`) is
        // centred on it, so a one-line box let the other lines stand outside it. The margin is
        // the one-line label's (its 6 against the 3 text height). The letter's `at` stays: the
        // ink is centred on the box either way, and `at` sets the written text origin.
        let ink = super::font().text(&broken.letters[0].text, broken.letters[0].size);
        broken.size[1] = ink.max[1] - ink.min[1] + 3.0;
        // The text stated stays the one line (the graphic's text and name); its text cell is
        // the box of the lines drawn, padded as an unboxed cell is.
        let drawn = &broken.letters[0];
        broken.cell_boxes = vec![[
            [
                drawn.at[0] + ink.min[0] - 0.6,
                drawn.at[1] + ink.min[1] - 0.6,
            ],
            [
                drawn.at[0] + ink.max[0] + 0.6,
                drawn.at[1] + ink.max[1] + 0.6,
            ],
        ]];
        broken.runs = vec![super::Text {
            text: text.text.clone(),
            ..drawn.clone()
        }];
        broken.cells = c.cells;
        broken
    }
    /// Reserve completed graphics (including leaders) before placing the notes block.
    pub fn reserve(&mut self, lines: &[Vec<V3>]) {
        self.reserve_notes_ink(lines);
        let mut b = Bounds::empty();
        for &p in lines.iter().flatten() {
            b.add(p);
        }
        if b.max_extent().is_finite() {
            self.occupied.push(b);
            self.occupied_normals.push(None);
        }
    }
    /// Notes use final drawn strokes, independently of feature packing boxes.
    pub(crate) fn clear_notes_ink(&mut self) {
        self.notes_ink.clear();
    }
    pub(crate) fn reserve_notes_ink(&mut self, lines: &[Vec<V3>]) {
        self.notes_ink.extend_from_slice(lines);
    }
    /// Reserve completed annotation ink in both model space and projected views.
    /// Used when rebuilding only the feature stacks affected by new thread ink.
    pub(crate) fn reserve_ink(&mut self, lines: &[Vec<V3>], normal: V3, along: V3) {
        let Some(&first) = lines.iter().flatten().next() else {
            return;
        };
        self.reserve(lines);
        let up = geom::cross(normal, along);
        let mut b = Bounds::empty();
        for &p in lines.iter().flatten() {
            b.add([geom::dot(p, along), geom::dot(p, up), 0.]);
        }
        let depth = geom::dot(first, normal);
        self.callouts.push(
            [
                (b.min[0], b.min[1]),
                (b.max[0], b.min[1]),
                (b.max[0], b.max[1]),
                (b.min[0], b.max[1]),
            ]
            .map(|(x, y)| {
                geom::add(
                    geom::scale(normal, depth),
                    geom::add(geom::scale(along, x), geom::scale(up, y)),
                )
            })
            .to_vec(),
        );
    }
    /// The part's visible edges (hidden-line projections along the six principal directions,
    /// millimetres) that callouts keep clear of in their plane's view (#403).
    pub(crate) fn set_edges(&mut self, part: &crate::Part) {
        self.edges = std::sync::Arc::new(Edges {
            part: Some(crate::Part::new(
                part.faces.clone(),
                part.edges.clone(),
                part.solids.clone(),
            )),
            views: Default::default(),
        });
    }
    /// The part's edges another layout of the same part keeps clear of.
    pub(crate) fn share_edges(&mut self, other: &Layout) {
        self.edges = other.edges.clone();
    }
    /// Whether the part stands in front of a point seen from `toward` (one ray).
    fn hidden_from(&self, at: V3, toward: V3) -> bool {
        let Some(part) = self.edges.part.as_ref() else {
            return false;
        };
        crate::rays::RayCaster::for_faces(part, (0..part.faces.len()).collect()).any_hit(
            at.map(|x| x * self.mm),
            toward,
            1e-6,
            1e12,
        ) == Some(true)
    }
    /// The side end-on callouts of the feature being placed read from (a shaft's free end).
    pub(crate) fn set_facing(&mut self, facing: Option<V3>) {
        self.facing = facing;
    }
    /// The callouts placed so far at the best spot available because none was clear.
    pub(crate) fn unclear(&self) -> &[String] {
        &self.unclear
    }
    /// Whether reach `a` is nearer than `b` by more than rounding (a part in a million of the
    /// part, beyond the writer's micro-unit coordinates): two sides or planes a symmetric
    /// feature gives alike reach keep their listed order, in whatever unit the layout works and
    /// on whatever platform (#406; an inch file's write and its millimetre preview chose
    /// different planes for a pattern's frame).
    pub(crate) fn nearer(&self, a: f64, b: f64) -> bool {
        a < b - 1e-6 * self.bounds.max_extent().max(self.height)
    }
    /// Whether the last placement found a clear spot (else it took its last candidate).
    pub(crate) fn was_clear(&self) -> bool {
        self.clear
    }
    /// Whether a rectangle in a plane of `normal` keeps `clearance` from the part's visible
    /// edges as that plane is read.
    fn clears_edges(&self, rectangle: &[V3], normal: V3, clearance: f64) -> bool {
        let Some((view, seen)) = self.edges.seen(normal) else {
            return true;
        };
        let quad: Vec<[f64; 2]> = rectangle
            .iter()
            .map(|p| view.map(p.map(|x| x * self.mm)))
            .collect();
        let c = clearance * self.mm;
        let lo = [0, 1].map(|k| quad.iter().map(|p| p[k]).fold(f64::INFINITY, f64::min) - c);
        let hi = [0, 1].map(|k| quad.iter().map(|p| p[k]).fold(f64::NEG_INFINITY, f64::max) + c);
        seen.near(lo, hi).into_iter().all(|s| {
            (0..2).any(|k| s[0][k].max(s[1][k]) < lo[k] || s[0][k].min(s[1][k]) > hi[k])
                || separated(&quad, s, c)
        })
    }
    /// An extension line still to be drawn, in the plane of the given normal: a callout in that
    /// plane keeps clear of it there (#403: a pattern's size across its locating dimensions').
    pub(crate) fn reserve_corridor(&mut self, line: &[V3], normal: V3) {
        if line.len() >= 2 {
            self.corridors.push((line.to_vec(), normal));
        }
    }
    /// ISO 1302's actual tip touches an interior face site; its legs rise normally.
    /// A small fixed list of interior stations avoids existing annotation ink.
    pub fn surface(&mut self, sites: &[(V3, V3)], c: &Callout) -> Option<Placed> {
        let tip = c.strokes.first()?[1];
        let scale = text_scale(c, self.height, self.bounds.max_extent());
        let local = c.polylines();
        let mut best = None;
        for &(anchor, outward) in sites {
            let outward = geom::unit(outward)?;
            let mut along = self.along(outward);
            let mut normal = geom::unit(geom::cross(along, outward))?;
            if faces_away(normal) {
                normal = geom::scale(normal, -1.);
                along = geom::scale(along, -1.);
            }
            let at = |p: [f64; 2]| {
                geom::add(
                    anchor,
                    geom::add(
                        geom::scale(along, (p[0] - tip[0]) * scale),
                        geom::scale(outward, (p[1] - tip[1]) * scale),
                    ),
                )
                .map(|x| (x * 1e6).round() / 1e6 + 0.)
            };
            let lines: Vec<Vec<V3>> = local
                .iter()
                .map(|line| line.iter().copied().map(at).collect())
                .collect();
            let mut bounds = Bounds::empty();
            for &p in lines.iter().flatten() {
                bounds.add(p);
            }
            let collisions = self
                .occupied
                .iter()
                .zip(&self.occupied_normals)
                .filter(|(b, n)| {
                    (!self.view_local || n.is_none_or(|n| geom::dot(n, normal).abs() > 1. - 1e-8))
                        && boxes_overlap(bounds, **b, 0.2 * self.height)
                })
                .count();
            // #431: the symbol's clear space, beside its left, counts as the symbol does.
            let space = self
                .space_size()
                .map(|size| space_corners(at(text_box_lower_left(c)), along, normal, size));
            let collisions = collisions
                + space.as_ref().map_or(0, |space| {
                    let mut b = Bounds::empty();
                    for &p in space {
                        b.add(p);
                    }
                    self.occupied
                        .iter()
                        .zip(&self.occupied_normals)
                        .filter(|(r, n)| {
                            (!self.view_local
                                || n.is_none_or(|n| geom::dot(n, normal).abs() > 1. - 1e-8))
                                && boxes_overlap(b, **r, 0.2 * self.height)
                        })
                        .count()
                        + self
                            .leaders
                            .iter()
                            .filter(|(line, n)| {
                                geom::dot(*n, normal).abs() > 1. - 1e-6
                                    && !line_clears(
                                        line,
                                        space,
                                        normal,
                                        self.height,
                                        0.1 * self.height,
                                    )
                            })
                            .count()
                        // As a callout's space (`draw_columns`): its own ink (the symbol and its
                        // tip) stays out, as do the extension lines to come and, in the projected
                        // views, the other callouts; and its ink out of the other spaces.
                        + lines
                            .iter()
                            .filter(|line| !line_clears(line, space, normal, self.height, 0.))
                            .count()
                        + self
                            .corridors
                            .iter()
                            .filter(|(line, n)| {
                                geom::dot(*n, normal).abs() >= 1. - 1e-6
                                    && geom::dot(geom::sub(line[0], space[0]), normal).abs()
                                        <= 0.5 * self.height
                                    && line.windows(2).any(|seg| {
                                        super::linear::projected_clearance(space, seg, normal)
                                            < 0.2 * self.height
                                    })
                            })
                            .count()
                        + self
                            .callouts
                            .iter()
                            .filter(|other| {
                                let other_normal = geom::cross(
                                    geom::sub(other[1], other[0]),
                                    geom::sub(other[3], other[0]),
                                );
                                !super::linear::VIEWS.into_iter().all(|view| {
                                    (geom::dot(normal, view).abs() < 1e-8
                                        && geom::dot(other_normal, view).abs() < 1e-8)
                                        || polygon_clearance(space, other, view)
                                            >= 0.2 * self.height
                                })
                            })
                            .count()
                        + lines
                            .iter()
                            .filter(|line| {
                                self.spaces.iter().any(|(other, n)| {
                                    geom::dot(*n, normal).abs() > 1. - 1e-6
                                        && !line_clears(
                                            line,
                                            other,
                                            normal,
                                            self.height,
                                            0.1 * self.height,
                                        )
                                })
                            })
                            .count()
                });
            if best
                .as_ref()
                .is_none_or(|(score, _, _, _)| collisions < *score)
            {
                best = Some((
                    collisions,
                    Placed {
                        anchor: at(tip),
                        origin: at(tip),
                        normal,
                        along,
                        lines,
                        text_origin: at([0., 0.]),
                        text_scale: scale,
                    },
                    bounds,
                    space,
                ));
            }
            if collisions == 0 {
                break;
            }
        }
        let (collisions, placed, bounds, space) = best?;
        self.reserve_notes_ink(&placed.lines);
        self.occupied.push(bounds);
        self.occupied_normals.push(Some(placed.normal));
        if let Some(space) = space {
            self.keep_space(space, placed.normal);
            for line in &placed.lines {
                self.keep_line(line.clone(), placed.normal);
            }
            if collisions > 0 && !c.notation().is_empty() {
                self.unclear.push(c.notation());
            }
        }
        Some(placed)
    }
    /// Front-plane notes column beside the part's lower-right X/Z corner.
    /// Ink starts two capital heights right of max X and below min Z.
    /// Subsequent blocks stack down with the same gap. Slide below occupied
    /// ink in the existing readable projections, including kept file graphics.
    pub fn notes(&mut self, c: &Callout) -> Placed {
        let scale = c.scale_to(self.height);
        let local = c.polylines();
        let mut ink = Bounds::empty();
        for p in local.iter().flatten() {
            ink.add([p[0] * scale, 0., p[1] * scale]);
        }
        let gap = 2. * self.height;
        let top = self.notes_bottom.unwrap_or(self.bounds.min[2]) - gap;
        let base = [
            self.bounds.max[0] + gap - ink.min[0],
            self.bounds.centre()[1],
            top - ink.max[2],
        ];
        let at = |p: [f64; 2]| [base[0] + p[0] * scale, base[1], base[2] + p[1] * scale];
        // Each readable row reserves its own cell; spaces between rows and the
        // unused ends of short rows remain available. Other graphics contribute
        // their real segments, not rectangles spanning text and long leaders.
        let mut cells: Vec<Vec<V3>> = c
            .letters
            .iter()
            .flat_map(|text| {
                super::font()
                    .text_cells(&text.text, text.size)
                    .into_iter()
                    .map(move |[min, max]| {
                        [
                            [min[0], min[1]],
                            [max[0], min[1]],
                            [max[0], max[1]],
                            [min[0], max[1]],
                        ]
                        .map(|p| at([text.at[0] + p[0], text.at[1] + p[1]]))
                        .to_vec()
                    })
            })
            .collect();
        let explicit = Callout {
            strokes: c.strokes.clone(),
            arcs: c.arcs.clone(),
            ..Callout::default()
        };
        for line in explicit.polylines() {
            cells.extend(
                line.windows(2)
                    .map(|pair| pair.iter().copied().map(at).collect()),
            );
        }
        let spaces: Vec<Vec<V3>> = self.spaces.iter().map(|(s, _)| s.clone()).collect();
        let mut slide = notes_slide(&cells, &self.notes_ink, &spaces, 0.1 * self.height);
        // A block that has to slide past other ink keeps the same clearance from it as from the
        // part, so it does not stop a tenth of a text height from a note (#497). A block that
        // fits where it stands is not moved.
        if slide > 0. {
            slide = notes_slide(&cells, &self.notes_ink, &spaces, gap);
        }
        let origin = [
            self.bounds.max[0] + gap - ink.min[0],
            self.bounds.centre()[1],
            top - ink.max[2] - slide,
        ];
        if ink.max_extent().is_finite() {
            self.notes_bottom = Some(origin[2] + ink.min[2]);
        }
        let lines = local
            .iter()
            .map(|line| {
                line.iter()
                    .map(|p| {
                        [
                            origin[0] + p[0] * scale,
                            origin[1],
                            origin[2] + p[1] * scale,
                        ]
                    })
                    .collect()
            })
            .collect::<Vec<Vec<V3>>>();
        self.reserve(&lines);
        Placed {
            anchor: origin,
            origin,
            normal: [0., -1., 0.],
            along: [1., 0., 0.],
            lines,
            text_origin: origin,
            text_scale: scale,
        }
    }
    fn along(&self, normal: V3) -> V3 {
        self.axes
            .iter()
            .find_map(|&k| {
                let mut a = [0.; 3];
                a[k] = 1.;
                let p = geom::sub(a, geom::scale(normal, geom::dot(a, normal)));
                (geom::norm(p) > 0.5).then(|| geom::unit(p)).flatten()
            })
            .unwrap_or([1., 0., 0.])
    }
    /// A diameter/control frame seen end-on to its feature axis, beside its feature.
    pub fn place(&mut self, anchor: V3, axis: Option<V3>, c: &Callout) -> Placed {
        let mut view = axis.and_then(geom::unit).unwrap_or_else(|| {
            let mut n = [0.; 3];
            n[self.axes[2]] = 1.;
            n
        });
        let along = self.along(view);
        let mut outward = geom::unit(geom::cross(view, along)).unwrap_or([0., 1., 0.]);
        if geom::dot(geom::sub(anchor, self.bounds.centre()), outward) < 0. {
            outward = geom::scale(outward, -1.);
        }
        if faces_away(view) {
            view = geom::scale(view, -1.);
        }
        self.draw(anchor, [along, outward, view], c, false, None)
    }
    /// The datum's plane contains its face normal, and the leader leaves the face normally.
    pub fn on_face(&mut self, anchor: V3, outward: V3, c: &Callout) -> Placed {
        self.face_callout(anchor, outward, c, None)
    }
    /// A datum target's symbol on its face: beside its point (#403).
    pub(crate) fn on_target(&mut self, anchor: V3, outward: V3, c: &Callout) -> Placed {
        self.target = true;
        let p = self.face_callout(anchor, outward, c, None);
        self.target = false;
        p
    }
    pub fn on_feature(&mut self, anchor: V3, outward: V3, c: &Callout, extent: f64) -> Placed {
        self.feature_callout(anchor, outward, None, c, extent, Packing::default())
    }
    /// A text label reserves its actual ink, without the notation cell's padding.
    /// `end_on`: a hole's axis out of its mouth ([`callout_site`]); the label then lies in the
    /// hole's end-on plane, read from outside the mouth.
    pub(crate) fn on_label(
        &mut self,
        anchor: V3,
        outward: V3,
        end_on: Option<V3>,
        c: &Callout,
        extent: f64,
    ) -> Placed {
        self.feature_callout(
            anchor,
            outward,
            end_on,
            c,
            extent,
            Packing {
                ink_bounds: true,
                ..Packing::default()
            },
        )
    }
    /// Pack related ink together in one plane, the size first, each callout with its own
    /// leader from the feature. On a hole (`hole`; at its mouth, `end_on` as for
    /// [`Layout::on_label`]) the rows straddle the site, the hole lying in the first gap, so that no row drifts a stack
    /// height from a small bore; the rows below stand over the opening. Elsewhere all rows
    /// stand outside the feature, as a single callout does (#403: straddling put the lower
    /// rows inside a shaft), stepped so that the nearer a row is, the farther along it starts:
    /// each leader then passes clear of the nearer rows' ends instead of across them.
    pub(crate) fn stack(
        &mut self,
        anchor: V3,
        outward: V3,
        end_on: Option<V3>,
        hole: bool,
        callouts: &[&Callout],
        extent: f64,
    ) -> Vec<Placed> {
        let gap = 0.2 * self.height;
        let step = 0.5 * self.height;
        let n = callouts.len();
        // #431: each row's ink with its clear space beside its text start (local, scaled):
        // rows stack by both, and off a hole stand before the feature, ending a gap short of
        // it, so that every leader comes up past the nearer rows' ends, clear of their spaces.
        let space = self.space_size();
        let footprint = |c: &Callout, ink: Bounds, scale: f64| -> Bounds {
            let mut b = Bounds::empty();
            if ink.max_extent().is_finite() {
                b.add([ink.min[0] * scale, ink.min[1] * scale, 0.]);
                b.add([ink.max[0] * scale, ink.max[1] * scale, 0.]);
            }
            if let Some([w, h]) = space {
                let ll = text_box_lower_left(c);
                b.add([ll[0] * scale - w, ll[1] * scale, 0.]);
                b.add([ll[0] * scale, ll[1] * scale + h, 0.]);
            }
            b
        };
        // Rows in local coordinates; `reversed` when the placed plane's up runs toward the
        // feature, so that the nearest row is still the one starting farthest along.
        let build = |reversed: bool| {
            let mut combined = Callout::default();
            let mut transforms = vec![];
            let mut top = -gap / 2.;
            // Off a hole, rows from the last (the bottom) up: the size on top, above its
            // frames, as a drawing stacks them.
            let mut rows_y = vec![0.; n];
            let mut above = 0.;
            let mut rows = Vec::new();
            for i in (0..n).rev() {
                let mut ink = Bounds::empty();
                for p in callouts[i].polylines().iter().flatten() {
                    ink.add([p[0], p[1], 0.]);
                }
                let scale = text_scale(callouts[i], self.height, self.bounds.max_extent());
                if space.is_some() {
                    let e = footprint(callouts[i], ink, scale);
                    let y = if i == n - 1 { gap / 2. } else { above + gap } - e.min[1];
                    above = y + e.max[1];
                    rows_y[i] = y;
                    continue;
                }
                let y = if i == n - 1 { gap / 2. } else { above + gap } - ink.min[1] * scale;
                above = y + ink.max[1] * scale;
                rows_y[i] = y;
            }
            for (i, c) in callouts.iter().enumerate() {
                let mut ink = Bounds::empty();
                for p in c.polylines().iter().flatten() {
                    ink.add([p[0], p[1], 0.]);
                }
                let scale = text_scale(c, self.height, self.bounds.max_extent());
                let offset = if hole && space.is_some() {
                    let e = footprint(c, ink, scale);
                    let y = if i == 0 {
                        gap / 2. - e.min[1]
                    } else {
                        top - e.max[1]
                    };
                    if i > 0 {
                        top = y + e.min[1] - gap;
                    }
                    [-c.runs[0].at[0] * scale, y]
                } else if hole {
                    let y = if i == 0 {
                        gap / 2. - ink.min[1] * scale
                    } else {
                        top - ink.max[1] * scale
                    };
                    if i > 0 {
                        top = y + ink.min[1] * scale - gap;
                    }
                    [-c.runs[0].at[0] * scale, y]
                } else if space.is_some() {
                    [-gap - ink.max[0] * scale, rows_y[i]]
                } else {
                    let y = rows_y[i];
                    // Row k of n from the feature starts (n - 1 - k) steps along: the bottom
                    // row is nearest unless the plane's up runs toward the feature.
                    let k = if reversed { i } else { n - 1 - i };
                    let start = gap + (n - 1 - k) as f64 * step;
                    [start - ink.min[0] * scale, y]
                };
                transforms.push((offset, scale, ink));
                let ll = text_box_lower_left(c);
                rows.push(Row {
                    anchor: [ll[0] * scale + offset[0], ll[1] * scale + offset[1]],
                    rect: [
                        [
                            ink.min[0] * scale + offset[0],
                            ink.min[1] * scale + offset[1],
                        ],
                        [
                            ink.max[0] * scale + offset[0],
                            ink.max[1] * scale + offset[1],
                        ],
                    ],
                    scale,
                    rings: c.leader_rings,
                });
                for line in c.polylines() {
                    combined
                        .strokes
                        .extend(line.windows(2).map(|w| [w[0], w[1]]).map(
                            |edge: [[f64; 2]; 2]| {
                                edge.map(|p| [p[0] * scale + offset[0], p[1] * scale + offset[1]])
                            },
                        ));
                }
            }
            combined.runs.push(super::Text {
                text: String::new(),
                at: [0., 0.],
                size: 3.,
            });
            combined.cells.push(String::new());
            (combined, transforms, rows)
        };
        let packing = Packing {
            ink_bounds: true,
            align_start: true,
            // Beside the feature before farther out: a reserved extension line through the
            // feature's centre need not push the stack off the part (#403).
            columns: Some(if hole {
                // A hole's straddling stack shifts along in small steps first: its leaders
                // stay short (#403, a crowded hole beside a slot).
                &[0., 0.25, -0.25, 0.5, -0.5, 1., -1., 2., -2.][..]
            } else {
                &[0., 1., -1., 2., -2., 3., -3.][..]
            }),
            feature_origin: hole,
            scale: Some(1.),
            rows: None,
        };
        let (mut combined, mut transforms, mut rows) = build(false);
        if !hole && n > 1 {
            let mut trial = self.clone();
            let packing = Packing {
                rows: space.is_some().then_some(&rows[..]),
                ..packing
            };
            let p = trial.feature_callout(anchor, outward, end_on, &combined, extent, packing);
            if geom::dot(geom::cross(p.normal, p.along), outward) < 0. {
                (combined, transforms, rows) = build(true);
            }
        }
        let packing = Packing {
            rows: space.is_some().then_some(&rows[..]),
            ..packing
        };
        let p = self.feature_callout(anchor, outward, end_on, &combined, extent, packing);
        if !self.clear {
            self.unclear.extend(callouts.iter().map(|c| c.notation()));
        }
        let up = geom::cross(p.normal, p.along);
        callouts
            .iter()
            .zip(transforms)
            .map(|(c, (offset, scale, ink))| {
                let centre = geom::add(
                    p.text_origin,
                    geom::add(
                        geom::scale(p.along, offset[0] + ink.centre()[0] * scale),
                        geom::scale(up, offset[1] + ink.centre()[1] * scale),
                    ),
                );
                let size = [ink.max[0] - ink.min[0], ink.max[1] - ink.min[1]].map(|v| v * scale);
                stroke(
                    anchor,
                    [
                        p.along,
                        geom::scale(
                            up,
                            if geom::dot(geom::sub(centre, anchor), up) < 0. {
                                -1.
                            } else {
                                1.
                            },
                        ),
                        p.normal,
                    ],
                    c,
                    (scale, self.height),
                    centre,
                    size,
                    true,
                )
            })
            .collect()
    }
    fn feature_callout(
        &mut self,
        anchor: V3,
        outward: V3,
        end_on: Option<V3>,
        c: &Callout,
        extent: f64,
        packing: Packing<'_>,
    ) -> Placed {
        let outward = geom::unit(outward).unwrap_or([0., 0., 1.]);
        let mut best = None;
        // Try both readable tangents around the feature normal. A small bore need
        // not inherit a view in which its frame collides with a nearby datum. A hole
        // called out at its mouth takes only its end-on plane (#403).
        let mut tangents: Vec<V3> = self
            .axes
            .iter()
            .filter_map(|&k| {
                let mut a = [0.; 3];
                a[k] = 1.;
                // Not an axis along the normal: its rounding residue is no direction.
                let p = geom::sub(a, geom::scale(outward, geom::dot(a, outward)));
                (geom::norm(p) > 0.5).then(|| geom::unit(p)).flatten()
            })
            .collect();
        if let Some(axis) = end_on {
            tangents.retain(|&along| {
                geom::unit(geom::cross(along, outward))
                    .is_some_and(|n| geom::dot(n, axis).abs() > 1. - 1e-6)
            });
            if tangents.is_empty() {
                tangents.extend(geom::unit(geom::cross(axis, outward)));
            }
        }
        for mut along in tangents {
            let Some(mut normal) = geom::unit(geom::cross(along, outward)) else {
                continue;
            };
            // A hole's end-on callout reads from outside its mouth, and a shaft's from its free
            // end, upright there (#403).
            let toward = end_on.or(self
                .facing
                .filter(|d| geom::dot(normal, *d).abs() > 1. - 1e-6));
            if toward.map_or(faces_away(normal), |axis| geom::dot(normal, axis) < 0.) {
                normal = geom::scale(normal, -1.);
            }
            if toward.is_some() {
                let up = geom::cross(normal, along);
                if up[2] < -1e-9 || (up[2].abs() <= 1e-9 && up[1] < -1e-9) {
                    along = geom::scale(along, -1.);
                }
            }
            let mut candidate = self.clone();
            let p = candidate.draw_columns(
                anchor,
                [along, outward, normal],
                c,
                (true, Some(extent)),
                packing,
            );
            let reach = if packing.align_start {
                let run = &c.runs[0];
                geom::dist(
                    anchor,
                    geom::add(
                        p.text_origin,
                        geom::add(
                            geom::scale(p.along, run.at[0] * p.text_scale),
                            geom::scale(geom::cross(p.normal, p.along), run.at[1] * p.text_scale),
                        ),
                    ),
                )
            } else {
                p.lines
                    .last()
                    .into_iter()
                    .flatten()
                    .map(|q| geom::dist(anchor, *q))
                    .fold(0., f64::max)
            };
            // A clear spot first, then the nearest.
            let score = (!candidate.clear, reach);
            if best.as_ref().is_none_or(|(r, _, _): &((bool, f64), _, _)| {
                (!score.0 && r.0) || (score.0 == r.0 && self.nearer(score.1, r.1))
            }) {
                best = Some((score, p, candidate));
            }
        }
        if let Some((_, p, layout)) = best {
            *self = layout;
            p
        } else {
            self.face_callout(anchor, outward, c, Some(extent))
        }
    }
    /// End-on frames on axial features use either radial side and a corner
    /// attachment, keeping their leaders short and their projected ink separated.
    pub(crate) fn on_axis(&mut self, anchor: V3, axis: V3, c: &Callout, extent: f64) -> Placed {
        let mut best = None;
        // End-on is also a valid plane for an axial tolerance. It lets a frame
        // share the diameter's plane instead of crossing it in isometric views.
        let along = self.along(axis);
        let radial = geom::unit(geom::cross(axis, along)).unwrap_or([0., 1., 0.]);
        for outward in [radial, geom::scale(radial, -1.)] {
            let mut candidate = self.clone();
            let placed = candidate.draw_columns(
                anchor,
                [along, outward, axis],
                c,
                (true, Some(extent)),
                Packing {
                    columns: Some(&[-1., 1., -2., 2., -3., 3.]),
                    ..Packing::default()
                },
            );
            let reach = placed
                .lines
                .last()
                .into_iter()
                .flatten()
                .map(|p| geom::dist(anchor, *p))
                .fold(0., f64::max);
            if best.as_ref().is_none_or(|(r, _, _)| self.nearer(reach, *r)) {
                best = Some((reach, placed, candidate));
            }
        }
        if let Some((_, placed, layout)) = best {
            *self = layout;
            placed
        } else {
            self.on_feature(anchor, axis, c, extent)
        }
    }
    fn face_callout(
        &mut self,
        anchor: V3,
        outward: V3,
        c: &Callout,
        extent: Option<f64>,
    ) -> Placed {
        let outward = geom::unit(outward).unwrap_or([0., 0., 1.]);
        let mut along = self.along(outward);
        let mut view = geom::unit(geom::cross(along, outward)).unwrap_or([0., -1., 0.]);
        if faces_away(view) {
            view = geom::scale(view, -1.);
        }
        // Read from a side the part does not hide (a target on an inner wall, #403): turned
        // about the face normal, the text stays upright.
        let lift = geom::add(anchor, geom::scale(outward, self.height));
        if self.hidden_from(lift, view) {
            view = geom::scale(view, -1.);
            along = geom::scale(along, -1.);
            if self.hidden_from(lift, view) && !self.hidden_from(lift, outward) {
                // Hidden both ways (a target inside a pocket): the callout lies on its face,
                // read from in front of it, beside the point.
                let aside = self.along(outward);
                let across = geom::unit(geom::cross(aside, outward)).unwrap_or(along);
                return self.draw(anchor, [across, aside, outward], c, true, extent);
            }
        }
        self.draw(anchor, [along, outward, view], c, true, extent)
    }
    fn draw(
        &mut self,
        anchor: V3,
        basis: [V3; 3],
        c: &Callout,
        face: bool,
        feature_extent: Option<f64>,
    ) -> Placed {
        self.draw_columns(anchor, basis, c, (face, feature_extent), Packing::default())
    }
    fn draw_columns(
        &mut self,
        anchor: V3,
        basis: [V3; 3],
        c: &Callout,
        placement: (bool, Option<f64>),
        packing: Packing<'_>,
    ) -> Placed {
        let (face, feature_extent) = placement;
        let [along, outward, normal] = basis;
        let h = self.height;
        let scale = packing
            .scale
            .unwrap_or_else(|| text_scale(c, h, self.bounds.max_extent()));
        let local = c.polylines();
        let mut ink = Bounds::empty();
        for p in local.iter().flatten() {
            ink.add([p[0], p[1], 0.]);
        }
        let size = if packing.ink_bounds && ink.max_extent().is_finite() {
            [ink.max[0] - ink.min[0], ink.max[1] - ink.min[1]]
        } else {
            c.size
        };
        let alignment = if packing.align_start {
            (ink.centre()[0] - c.runs[0].at[0]) * scale
        } else {
            0.
        };
        let width = size[0] * scale;
        let height = size[1] * scale;
        let up = geom::cross(normal, along);
        let mut chosen = anchor;
        let mut chosen_box = Bounds::empty();
        // Bare labels must participate too: their parallel planes may have
        // different model depths while sharing the same readable projection.
        let projected = self.view_local || !face || c.cells.len() > 1;
        let rectangle = |centre| {
            [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)]
                .map(|(x, y)| {
                    geom::add(
                        centre,
                        geom::add(
                            geom::scale(along, x * width / 2.),
                            geom::scale(up, y * height / 2.),
                        ),
                    )
                })
                .to_vec()
        };
        let columns: &[f64] = packing
            .columns
            .unwrap_or(if self.target && c.cells.len() == 1 {
                // Straight out from its point, or beside that spot when another symbol has it.
                &[0., -1., 1.]
            } else if face && c.cells.len() == 1 {
                &[0.]
            } else {
                &[0., -1., 1., -2., 2., -3., 3.]
            });
        let gap = feature_extent.map_or(0.6 * h, |e| (0.6 * h).min(0.12 * e))
            + 2.4 * f64::from(c.leader_rings > 0) * h;
        let mut candidates: Vec<_> = (0..8)
            .flat_map(|row| {
                columns.iter().map(move |&column| {
                    let a = column * (width / 2. + feature_extent.map_or(2. * h, |_| gap));
                    let b = gap + row as f64 * (height + h);
                    (row, column, libm::hypot(a, b))
                })
            })
            .collect();
        // Nearest first; equal reaches (a column either side) keep their listed order, whatever
        // rounding separates them (#406).
        let step = 1e-9 * self.bounds.max_extent().max(1.);
        candidates.sort_by_key(|c| geom::quantized(c.2, step));
        // Saved-plane packing can keep growing outward: every row advances in
        // its readable projection. Preserve the bounded seven-view search,
        // where an outward step can be invisible in another camera.
        // Farther out when nothing near clears (the part's edges): a bounded search.
        let extra_rows = if self.view_local {
            8..usize::MAX
        } else {
            8..24
        };
        let mark = self.target && face;
        // #431: the clear spaces beside the text (each stacked row's), and the leaders, of the
        // callout centred at a candidate spot.
        let space = self.space_size();
        let mid = if ink.max_extent().is_finite() {
            ink.centre()
        } else {
            [0.; 3]
        };
        let to_model = |centre: V3, p: [f64; 2]| {
            geom::add(
                centre,
                geom::add(
                    geom::scale(along, (p[0] - mid[0]) * scale),
                    geom::scale(up, (p[1] - mid[1]) * scale),
                ),
            )
        };
        let space_anchors: Vec<[f64; 2]> = match packing.rows {
            Some(rows) => rows.iter().map(|r| r.anchor).collect(),
            None => vec![text_box_lower_left(c)],
        };
        let spaces_at = |centre: V3| -> Vec<Vec<V3>> {
            space.map_or_else(Vec::new, |size| {
                space_anchors
                    .iter()
                    .map(|&a| space_corners(to_model(centre, a), along, normal, size))
                    .collect()
            })
        };
        let leaders_at = |centre: V3| -> Vec<Vec<V3>> {
            match packing.rows {
                None => {
                    let end = leader_end(
                        anchor,
                        centre,
                        [along, outward],
                        [width, height],
                        feature_extent.is_some(),
                    );
                    leader_lines(
                        anchor,
                        end,
                        [along, outward, up],
                        c.leader_rings,
                        (scale, h),
                        |p| p,
                    )
                }
                Some(rows) => rows
                    .iter()
                    .flat_map(|r| {
                        let centre = to_model(
                            centre,
                            [
                                (r.rect[0][0] + r.rect[1][0]) / 2.,
                                (r.rect[0][1] + r.rect[1][1]) / 2.,
                            ],
                        );
                        let size = [
                            (r.rect[1][0] - r.rect[0][0]) * scale,
                            (r.rect[1][1] - r.rect[0][1]) * scale,
                        ];
                        let side = geom::scale(
                            up,
                            if geom::dot(geom::sub(centre, anchor), up) < 0. {
                                -1.
                            } else {
                                1.
                            },
                        );
                        let end = leader_end(anchor, centre, [along, side], size, true);
                        leader_lines(anchor, end, [along, side, up], r.rings, (r.scale, h), |p| p)
                    })
                    .collect(),
            }
        };
        // Whether the candidate's clear spaces keep clear of everything else, as its text does,
        // and of the leaders drawn so far; and its own leaders of every clear space in its plane.
        let spaced = |centre: V3| -> bool {
            if space.is_none() {
                return true;
            }
            let spaces = spaces_at(centre);
            let leaders = leaders_at(centre);
            spaces.iter().all(|space| {
                let mut b = Bounds::empty();
                for &p in space {
                    b.add(p);
                }
                !self
                    .occupied
                    .iter()
                    .zip(&self.occupied_normals)
                    .any(|(r, n)| {
                        (!self.view_local
                            || n.is_none_or(|n| geom::dot(n, normal).abs() > 1. - 1e-8))
                            && boxes_overlap(b, *r, 0.2 * h)
                    })
                    && self.corridors.iter().all(|(line, n)| {
                        geom::dot(*n, normal).abs() < 1. - 1e-6
                            || geom::dot(geom::sub(line[0], centre), normal).abs() > 0.5 * h
                            || line.windows(2).all(|seg| {
                                super::linear::projected_clearance(space, seg, normal) >= 0.2 * h
                            })
                    })
                    && (!projected
                        || self.callouts.iter().all(|other| {
                            let other_normal = geom::cross(
                                geom::sub(other[1], other[0]),
                                geom::sub(other[3], other[0]),
                            );
                            super::linear::VIEWS.into_iter().all(|view| {
                                (geom::dot(normal, view).abs() < 1e-8
                                    && geom::dot(other_normal, view).abs() < 1e-8)
                                    || polygon_clearance(space, other, view) >= 0.2 * h
                            })
                        }))
                    && self.leaders.iter().chain(&self.spaces).all(|(line, n)| {
                        geom::dot(*n, normal).abs() < 1. - 1e-6
                            || line_clears(line, space, normal, h, 0.1 * h)
                    })
                    && leaders
                        .iter()
                        .all(|line| line_clears(line, space, normal, h, 0.))
                    && (packing.feature_origin || self.clears_edges(space, normal, 0.2 * h))
            }) && leaders.iter().all(|line| {
                self.spaces.iter().all(|(space, n)| {
                    geom::dot(*n, normal).abs() < 1. - 1e-6
                        || line_clears(line, space, normal, h, 0.1 * h)
                })
            })
        };
        let mut found = false;
        // A datum target's symbol stands beside its point: past this reach, the
        // nearest spot clear of the other graphics is taken, over the part's outline if need be,
        // rather than one far off with a leader across the part (#403).
        let beside = gap + height + h + width / 2.;
        let mut near: Option<(V3, Bounds)> = None;
        for (row, column, _) in candidates
            .into_iter()
            .chain(extra_rows.flat_map(|row| columns.iter().map(move |&column| (row, column, 0.))))
        {
            let centre = geom::add(
                anchor,
                geom::add(
                    if packing.feature_origin {
                        geom::add(
                            geom::scale(up, ink.centre()[1] * scale),
                            geom::scale(outward, row as f64 * (height + h)),
                        )
                    } else {
                        geom::scale(outward, gap + height / 2. + row as f64 * (height + h))
                    },
                    geom::scale(
                        along,
                        alignment + column * (width / 2. + feature_extent.map_or(2. * h, |_| gap)),
                    ),
                ),
            );
            let mut b = Bounds::empty();
            for x in [-width / 2., width / 2.] {
                for y in [-height / 2., height / 2.] {
                    b.add(geom::add(
                        centre,
                        geom::add(geom::scale(along, x), geom::scale(up, y)),
                    ));
                }
            }
            if mark
                && geom::dist(centre, anchor) > beside
                && let Some((c, b)) = near
            {
                (chosen, chosen_box) = (c, b);
                found = true;
                break;
            }
            chosen = centre;
            chosen_box = b;
            let others = !self
                .occupied
                .iter()
                .zip(&self.occupied_normals)
                .any(|(r, n)| {
                    (!self.view_local || n.is_none_or(|n| geom::dot(n, normal).abs() > 1. - 1e-8))
                        && boxes_overlap(b, *r, 0.2 * h)
                })
                && self.corridors.iter().all(|(line, n)| {
                    geom::dot(*n, normal).abs() < 1. - 1e-6
                        || geom::dot(geom::sub(line[0], centre), normal).abs() > 0.5 * h
                        || line.windows(2).all(|seg| {
                            super::linear::projected_clearance(&rectangle(centre), seg, normal)
                                >= 0.2 * h
                                // Nor does its leader run along the line (a hole's callout
                                // straight out along its locating dimension's extension line):
                                // straight to the callout, or up to its middle and across.
                                && [
                                    nearest_on(&rectangle(centre), anchor),
                                    geom::add(
                                        anchor,
                                        geom::scale(up, geom::dot(geom::sub(centre, anchor), up)),
                                    ),
                                ]
                                .into_iter()
                                .all(|end| !runs_along([anchor, end], [seg[0], seg[1]], [along, up], h))
                        })
                })
                && (!projected
                    || self.callouts.iter().all(|other| {
                        let other_normal = geom::cross(
                            geom::sub(other[1], other[0]),
                            geom::sub(other[3], other[0]),
                        );
                        if self.view_local {
                            geom::unit(other_normal)
                                .is_none_or(|n| geom::dot(n, normal).abs() < 1. - 1e-8)
                                || polygon_clearance(&rectangle(centre), other, normal) >= 0.2 * h
                        } else if geom::unit(other_normal).is_some_and(|n| {
                            geom::dot(n, normal) < -1. + 1e-6
                                && geom::dot(geom::sub(other[0], centre), normal) < -0.5 * h
                        }) {
                            // Facing away from each other, with this one in front: each is read
                            // from its own side, past the part (a shaft's two ends, #403).
                            true
                        } else {
                            super::linear::VIEWS.into_iter().all(|view| {
                                (geom::dot(normal, view).abs() < 1e-8
                                    && geom::dot(other_normal, view).abs() < 1e-8)
                                    || polygon_clearance(&rectangle(centre), other, view) >= 0.2 * h
                            })
                        }
                    }));
            let others = others
                && (!mark
                    || self.marks.iter().all(|other| {
                        super::linear::VIEWS.into_iter().all(|view| {
                            polygon_clearance(&rectangle(centre), other, view) >= 0.2 * h
                        })
                    }));
            // A stack straddling a hole's face site (a coaxial hole) is inside the part
            // already: it cannot clear its edges (#403).
            let edges = packing.feature_origin
                || (others && self.clears_edges(&rectangle(centre), normal, 0.2 * h));
            let others = others && (space.is_none() || (edges || mark) && spaced(centre));
            if others && edges {
                found = true;
                break;
            }
            if others && near.is_none() {
                near = Some((centre, b));
            }
        }
        self.clear = found;
        if !found && !c.notation().is_empty() {
            self.unclear.push(c.notation());
        }
        self.occupied.push(chosen_box);
        self.occupied_normals.push(Some(normal));
        if projected {
            self.callouts.push(rectangle(chosen));
        }
        if mark {
            self.marks.push(rectangle(chosen));
        }
        if let Some(size) = space {
            for &a in &space_anchors {
                self.keep_space(
                    space_corners(to_model(chosen, a), along, normal, size),
                    normal,
                );
            }
            for line in leaders_at(chosen) {
                self.keep_line(line, normal);
            }
        }
        let placed = stroke(
            anchor,
            basis,
            c,
            (scale, h),
            chosen,
            [width, height],
            feature_extent.is_some(),
        );
        self.reserve_notes_ink(&placed.lines);
        placed
    }
}

thread_local! {
    /// Outline projections layouts on this thread have made: a test's measure of their cost.
    static PROJECTIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many outline projections presentation layouts have made so far on this thread
/// (#403: at most one per annotation-plane direction per layout).
#[doc(hidden)]
pub fn projections_made() -> usize {
    PROJECTIONS.with(std::cell::Cell::get)
}

/// A part's outline seen in one view (millimetres, view coordinates), bucketed for queries.
struct Seen {
    segments: Vec<[[f64; 2]; 2]>,
    lo: [f64; 2],
    cell: f64,
    n: [usize; 2],
    cells: Vec<Vec<u32>>,
}

impl Seen {
    fn new(segments: Vec<[[f64; 2]; 2]>) -> Self {
        let mut lo = [f64::INFINITY; 2];
        let mut hi = [f64::NEG_INFINITY; 2];
        for s in &segments {
            for p in s {
                for k in 0..2 {
                    lo[k] = lo[k].min(p[k]);
                    hi[k] = hi[k].max(p[k]);
                }
            }
        }
        if segments.is_empty() {
            return Seen {
                segments,
                lo: [0.; 2],
                cell: 1.,
                n: [1, 1],
                cells: vec![Vec::new()],
            };
        }
        let cell = ((hi[0] - lo[0]).max(hi[1] - lo[1]) / 64.).max(1e-6);
        let n = [0, 1].map(|k| (((hi[k] - lo[k]) / cell) as usize + 1).min(256));
        let mut cells = vec![Vec::new(); n[0] * n[1]];
        let index = |v: f64, k: usize| (((v - lo[k]) / cell) as usize).min(n[k] - 1);
        for (i, s) in segments.iter().enumerate() {
            let (x0, x1) = (s[0][0].min(s[1][0]), s[0][0].max(s[1][0]));
            let (y0, y1) = (s[0][1].min(s[1][1]), s[0][1].max(s[1][1]));
            for x in index(x0, 0)..=index(x1, 0) {
                for y in index(y0, 1)..=index(y1, 1) {
                    cells[x * n[1] + y].push(i as u32);
                }
            }
        }
        Seen {
            segments,
            lo,
            cell,
            n,
            cells,
        }
    }
    /// The segments whose cells meet a box.
    fn near(&self, lo: [f64; 2], hi: [f64; 2]) -> Vec<&[[f64; 2]; 2]> {
        let index = |v: f64, k: usize| {
            (((v - self.lo[k]) / self.cell).floor().max(0.) as usize).min(self.n[k] - 1)
        };
        if (0..2).any(|k| hi[k] < self.lo[k] || lo[k] > self.lo[k] + self.cell * self.n[k] as f64) {
            return Vec::new();
        }
        let mut ids: Vec<u32> = Vec::new();
        for x in index(lo[0], 0)..=index(hi[0], 0) {
            for y in index(lo[1], 1)..=index(hi[1], 1) {
                ids.extend(&self.cells[x * self.n[1] + y]);
            }
        }
        ids.sort_unstable();
        ids.dedup();
        ids.into_iter()
            .map(|i| &self.segments[i as usize])
            .collect()
    }
}

/// A part's outline seen along each view direction, made when first asked for (#403): every
/// B-rep edge and every cylinder's, cone's and sphere's silhouette, projected, hidden or not
/// (a callout clear of them is clear of what is visible). No hidden-line projection: it is
/// far too slow for a live preview.
#[derive(Default)]
struct Edges {
    part: Option<crate::Part>,
    views: std::sync::Mutex<Vec<(V3, crate::hlr::View, std::sync::Arc<Seen>)>>,
}

impl Edges {
    fn seen(&self, normal: V3) -> Option<(crate::hlr::View, std::sync::Arc<Seen>)> {
        let part = self.part.as_ref()?;
        if let Some((_, view, seen)) = self
            .views
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .find(|(n, _, _)| geom::dot(*n, normal) > 1. - 1e-9)
        {
            return Some((*view, seen.clone()));
        }
        let up = if normal[2].abs() > 0.9 {
            [0., 1., 0.]
        } else {
            [0., 0., 1.]
        };
        let view = crate::hlr::View::new(normal, up)?;
        PROJECTIONS.with(|n| n.set(n.get() + 1));
        let mut segments: Vec<[[f64; 2]; 2]> = Vec::new();
        let mut polyline = |points: &[V3]| {
            segments.extend(points.windows(2).map(|w| [view.map(w[0]), view.map(w[1])]));
        };
        for e in &part.edges {
            if e.samples.len() >= 2 {
                polyline(&e.samples);
            } else {
                polyline(&[e.start, e.end]);
            }
        }
        for (f, face) in part.faces.iter().enumerate() {
            match face.surface {
                geom::Surface::Cylinder { frame, radius } => {
                    silhouette(
                        part,
                        f,
                        frame,
                        |v, side| {
                            geom::add(
                                frame.origin,
                                geom::add(geom::scale(frame.z, v), geom::scale(side, radius)),
                            )
                        },
                        normal,
                        &mut polyline,
                    );
                }
                geom::Surface::Cone {
                    frame,
                    radius,
                    semi_angle,
                } => {
                    silhouette(
                        part,
                        f,
                        frame,
                        |v, side| {
                            geom::add(
                                frame.origin,
                                geom::add(
                                    geom::scale(frame.z, v * libm::cos(semi_angle)),
                                    geom::scale(side, radius + v * libm::sin(semi_angle)),
                                ),
                            )
                        },
                        normal,
                        &mut polyline,
                    );
                }
                geom::Surface::Sphere { frame, radius } => {
                    let e1 = geom::default_x_axis(normal);
                    let e2 = geom::cross(normal, e1);
                    let circle: Vec<V3> = (0..=48)
                        .map(|i| {
                            let t = std::f64::consts::TAU * i as f64 / 48.;
                            geom::add(
                                frame.origin,
                                geom::add(
                                    geom::scale(e1, radius * libm::cos(t)),
                                    geom::scale(e2, radius * libm::sin(t)),
                                ),
                            )
                        })
                        .collect();
                    polyline(&circle);
                }
                _ => {}
            }
        }
        let seen = std::sync::Arc::new(Seen::new(segments));
        self.views
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((normal, view, seen.clone()));
        Some((view, seen))
    }
}

/// A surface of revolution's outline lines seen along `normal`: its generators on either side of
/// the axis across the view, over the face's axial range, where the face has them.
fn silhouette(
    part: &crate::Part,
    face: usize,
    frame: geom::Frame,
    at: impl Fn(f64, V3) -> V3,
    normal: V3,
    polyline: &mut dyn FnMut(&[V3]),
) {
    let Some(axis) = geom::unit(frame.z) else {
        return;
    };
    let Some(side) = geom::unit(geom::cross(axis, normal)) else {
        return;
    };
    let (Some((_, _, v0, v1)), Some(domain)) = (part.uv_bounds(face), part.domain(face)) else {
        return;
    };
    let surface = &part.faces[face].surface;
    for side in [side, geom::scale(side, -1.)] {
        let mid = at(0.5 * (v0 + v1), side);
        if surface
            .parameters(mid, None)
            .is_some_and(|(u, v)| domain.contains(u, v))
        {
            polyline(&[at(v0, side), at(v1, side)]);
        }
    }
}

/// Whether a 2D segment keeps `clearance` from a convex quadrilateral (separating axis).
fn separated(quad: &[[f64; 2]], segment: &[[f64; 2]; 2], clearance: f64) -> bool {
    let edges = quad
        .iter()
        .zip(quad.iter().cycle().skip(1))
        .map(|(a, b)| [b[0] - a[0], b[1] - a[1]])
        .chain(std::iter::once([
            segment[1][0] - segment[0][0],
            segment[1][1] - segment[0][1],
        ]));
    edges
        .filter_map(|d| {
            let l = libm::hypot(d[0], d[1]);
            (l > 1e-12).then(|| [-d[1] / l, d[0] / l])
        })
        .chain([[1., 0.], [0., 1.]])
        .any(|axis| {
            let span = |points: &mut dyn Iterator<Item = [f64; 2]>| {
                points.fold([f64::INFINITY, f64::NEG_INFINITY], |r, p| {
                    let t = p[0] * axis[0] + p[1] * axis[1];
                    [r[0].min(t), r[1].max(t)]
                })
            };
            let a = span(&mut quad.iter().copied());
            let b = span(&mut segment.iter().copied());
            (a[0] - b[1]).max(b[0] - a[1]) >= clearance
        })
}

/// Whether text in a plane of this normal reads from the wrong side: a callout reads from
/// −Y (front), +Z (top) or +X (side), by the normal's largest component in magnitude, as the
/// linear ladder's planes do (#403: a signed largest component never turned −X or −Z, so a
/// hole's callout on the top face read from below).
fn faces_away(normal: V3) -> bool {
    let k = geom::dominant_axis_preferring_z(normal);
    if k == 1 {
        normal[k] > 0.
    } else {
        normal[k] < 0.
    }
}

/// Forbidden downward translations for a convex cell against a real segment.
/// Projection axes give linear interval constraints in the slide distance.
fn slide_interval(cell: &[V3], segment: &[V3], view: V3, clearance: f64) -> Option<[f64; 2]> {
    let view = geom::unit(view)?;
    let mut interval = [f64::NEG_INFINITY, f64::INFINITY];
    let edges = cell
        .iter()
        .zip(cell.iter().cycle().skip(1))
        .take(cell.len())
        .chain(
            segment
                .iter()
                .zip(segment.iter().cycle().skip(1))
                .take(segment.len()),
        );
    for (a, b) in edges {
        let edge = geom::sub(*b, *a);
        // Parallel axes also handle zero-area explicit strokes and collinear
        // segments without treating their infinite supporting lines as ink.
        for axis in [
            geom::cross(view, edge),
            geom::sub(edge, geom::scale(view, geom::dot(edge, view))),
        ] {
            let Some(axis) = geom::unit(axis) else {
                continue;
            };
            let range = |points: &[V3]| {
                points
                    .iter()
                    .map(|p| geom::dot(*p, axis))
                    .fold([f64::INFINITY, f64::NEG_INFINITY], |r, v| {
                        [r[0].min(v), r[1].max(v)]
                    })
            };
            let a = range(cell);
            let b = range(segment);
            let lower = b[0] - a[1] - clearance;
            let upper = b[1] - a[0] + clearance;
            let velocity = -axis[2];
            if velocity.abs() < 1e-12 {
                if lower > 0. || upper < 0. {
                    return None;
                }
            } else {
                let t = [lower / velocity, upper / velocity];
                interval[0] = interval[0].max(t[0].min(t[1]));
                interval[1] = interval[1].min(t[0].max(t[1]));
                if interval[0] > interval[1] {
                    return None;
                }
            }
        }
    }
    (interval[1] >= 0. && interval[1].is_finite()).then_some(interval)
}

/// `solids` are convex areas kept clear whole (#431's clear spaces).
fn notes_slide(cells: &[Vec<V3>], ink: &[Vec<V3>], solids: &[Vec<V3>], clearance: f64) -> f64 {
    let mut intervals = Vec::new();
    for view in super::linear::VIEWS
        .into_iter()
        .filter(|v| v[1].abs() > 1e-8)
    {
        for cell in cells {
            for segment in ink
                .iter()
                .flat_map(|line| line.windows(2))
                .chain(solids.iter().map(Vec::as_slice))
            {
                if let Some(interval) = slide_interval(cell, segment, view, clearance) {
                    intervals.push(interval);
                }
            }
        }
    }
    intervals.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    let epsilon = clearance.max(1.) * 1e-9;
    let mut slide = 0.;
    for [start, end] in intervals {
        if start > slide {
            break;
        }
        if end >= slide {
            slide = end + epsilon;
        }
    }
    slide
}

/// Stroke a packed rectangle without changing the allocation. Shared by single
/// callouts and feature stacks, including scope rings and leader attachments.
fn stroke(
    anchor: V3,
    [along, outward, normal]: [V3; 3],
    c: &Callout,
    (scale, h): (f64, f64),
    chosen: V3,
    [width, height]: [f64; 2],
    feature: bool,
) -> Placed {
    let up = geom::cross(normal, along);
    let local = c.polylines();
    let mut ink = Bounds::empty();
    for q in local.iter().flatten() {
        ink.add([q[0], q[1], 0.]);
    }
    let mid = if ink.max_extent().is_finite() {
        ink.centre()
    } else {
        [0.; 3]
    };
    let round = |p: V3| p.map(|x| (x * 1e6).round() / 1e6 + 0.);
    let at = |p: [f64; 2]| {
        round(geom::add(
            chosen,
            geom::add(
                geom::scale(along, (p[0] - mid[0]) * scale),
                geom::scale(up, (p[1] - mid[1]) * scale),
            ),
        ))
    };
    let mut lines: Vec<_> = local
        .iter()
        .map(|l| l.iter().map(|&p| at(p)).collect())
        .collect();
    let end = leader_end(anchor, chosen, [along, outward], [width, height], feature);
    lines.extend(leader_lines(
        anchor,
        end,
        [along, outward, up],
        c.leader_rings,
        (scale, h),
        round,
    ));
    Placed {
        anchor: round(anchor),
        origin: at([ink.min[0], ink.min[1]]),
        text_origin: at([0., 0.]),
        text_scale: scale,
        normal,
        along,
        lines,
    }
}

/// Include coordinate axes for edge-on projections as well as polygon edge normals.
fn polygon_clearance(a: &[V3], b: &[V3], view: V3) -> f64 {
    let n = geom::unit(view).unwrap_or(view);
    [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]]
        .into_iter()
        .filter_map(|axis| geom::unit(geom::sub(axis, geom::scale(n, geom::dot(axis, n)))))
        .map(|axis| {
            let interval = |p: &[V3]| {
                p.iter()
                    .map(|p| geom::dot(*p, axis))
                    .fold([f64::INFINITY, f64::NEG_INFINITY], |r, t| {
                        [r[0].min(t), r[1].max(t)]
                    })
            };
            let x = interval(a);
            let y = interval(b);
            (x[0] - y[1]).max(y[0] - x[1])
        })
        .fold(super::linear::projected_clearance(a, b, view), f64::max)
}

/// Compare annotations in parallel planes by their projected boxes too. Boxes `padding` apart
/// are clear, to a millionth of it: the layout sets boxes exactly there, and a box sized from
/// the text height can land exactly there too (#430: a datum flag 2h wide beside a dimension's
/// label), so rounding noise must not decide it (#406).
pub(crate) fn boxes_overlap(a: Bounds, b: Bounds, padding: f64) -> bool {
    let padding = padding - 1e-6 * padding.abs();
    (0..3)
        .filter(|&k| (a.max[k] - a.min[k]).abs() > 1e-9 || (b.max[k] - b.min[k]).abs() > 1e-9)
        .all(|k| a.min[k] < b.max[k] + padding && a.max[k] + padding > b.min[k])
}

/// Draw supplied placement geometry without packing or coordinate rounding.
#[cfg(feature = "json-import")]
pub(crate) fn source(
    c: &Callout,
    [origin, normal, along]: [V3; 3],
    scale: f64,
    text_anchor: [f64; 2],
    leader: Option<V3>,
) -> Vec<Vec<V3>> {
    let up = geom::cross(normal, along);
    let anchor = text_anchor;
    let at = |p: [f64; 2]| {
        geom::add(
            origin,
            geom::add(
                geom::scale(along, (p[0] - anchor[0]) * scale),
                geom::scale(up, (p[1] - anchor[1]) * scale),
            ),
        )
    };
    let local = c.polylines();
    let mut bounds = Bounds::empty();
    for &p in local.iter().flatten() {
        bounds.add([p[0], p[1], 0.]);
    }
    if !bounds.max_extent().is_finite() {
        bounds.add([0.; 3]);
        bounds.add([c.size[0], c.size[1], 0.]);
    }
    let mut lines: Vec<_> = local
        .into_iter()
        .map(|l| l.into_iter().map(at).collect())
        .collect();
    if let Some(anchor) = leader {
        let centre = bounds.centre();
        let size = [bounds.max[0] - bounds.min[0], bounds.max[1] - bounds.min[1]];
        let end = leader_end(
            anchor,
            at([centre[0], centre[1]]),
            [along, up],
            size.map(|v| v * scale),
            true,
        );
        lines.extend(leader_lines(
            anchor,
            end,
            [along, up, up],
            c.leader_rings,
            // The leader's proportions as before #430: three stroke-font units.
            (scale, scale * super::STROKE_TEXT_HEIGHT),
            |p| p,
        ));
    }
    lines
}

/// A paragraph note: a callout whose text runs to [`PARAGRAPH_LINES`] lines or more.
const PARAGRAPH_LINES: usize = 3;

/// The widest a paragraph note may be drawn: 32% of the part's extent. A one-line callout
/// wider than this at the text height is long, and is broken into lines no wider than this
/// ([`Layout::break_long`]).
fn width_cap(h: f64, extent: f64) -> f64 {
    0.32 * extent.max(h)
}

/// The words of *text* in the runs a line may not be broken inside (#497): a number and the
/// unit after it ("2.5 mm", "15 °"), and a dimension "x" with the words on both sides of it
/// ("M5 x 0.8-6g", "1.6 x 3.8 mm"). A run may be wider than the wrap width; it stands whole on
/// its own line, as a long word does.
fn unbroken_runs(text: &str) -> Vec<String> {
    const UNITS: [&str; 10] = ["mm", "cm", "m", "µm", "um", "in", "°", "deg", "rad", "%"];
    let is_times = |w: &str| matches!(w, "x" | "X" | "×");
    let is_number = |w: &str| {
        let w = w.trim_start_matches(['⌀', '+', '-', '±', 'R', 'M']);
        w.starts_with(|c: char| c.is_ascii_digit())
            && w.trim_end_matches([',', ';', ':', '.'])
                .ends_with(|c: char| c.is_ascii_digit())
    };
    let is_unit = |w: &str| UNITS.contains(&w.trim_end_matches([',', ';', ':', '.', ')']));
    let mut runs: Vec<(String, &str)> = Vec::new();
    for word in text.split(' ').filter(|w| !w.is_empty()) {
        let joins = runs.last().is_some_and(|(_, last)| {
            is_times(word) || is_times(last) || (is_unit(word) && is_number(last))
        });
        match runs.last_mut() {
            Some((run, last)) if joins => {
                run.push(' ');
                run.push_str(word);
                *last = word;
            }
            _ => runs.push((word.to_owned(), word)),
        }
    }
    runs.into_iter().map(|(run, _)| run).collect()
}

/// The widest a line of a long label broken by [`Layout::break_long`] is drawn: 20 text heights,
/// about 25 capitals, whatever the part's size (#497). That is a short drafted line, about as
/// wide as the narrowest general-notes blocks (their widest rows run 22 to 44 text heights on
/// most test parts). It is always wider
/// than [`width_cap`]: the text height is 0.5 mm + 1.8% of the extent, so 32% of the extent is
/// under 17.8 text heights on any part. A label is long, and broken, past `width_cap`; the
/// lines it is broken into may run to this width.
fn wrap_width(h: f64) -> f64 {
    20. * h
}

/// The scale that draws *c*'s text at the part's text height *h* (#430: one text height per
/// part, whatever a callout's length). The one exception is a paragraph note (three or more
/// lines, such as a long list of requirements): it still shrinks so its width stays within
/// [`width_cap`], so a long note does not dwarf the part it describes. Lines made by breaking a
/// long line ([`Layout::break_long`]) do not count: the break alone does not make a paragraph.
fn text_scale(c: &Callout, h: f64, extent: f64) -> f64 {
    let lines: usize = c
        .letters
        .iter()
        .map(|t| t.text.lines().count().max(1))
        .sum::<usize>()
        - c.added_breaks;
    let scale = c.scale_to(h);
    if lines >= PARAGRAPH_LINES {
        scale.min(width_cap(h, extent) / c.size[0].max(1.))
    } else {
        scale
    }
}

/// The generated and supplied placements use the same bottom-edge attachment.
fn leader_end(
    anchor: V3,
    centre: V3,
    [along, outward]: [V3; 2],
    [width, height]: [f64; 2],
    feature: bool,
) -> V3 {
    let mut end = geom::sub(centre, geom::scale(outward, height / 2.));
    if feature {
        // Attach to the nearest point on the frame edge, not its midpoint.
        let a = geom::dot(geom::sub(anchor, end), along).clamp(-width / 2., width / 2.);
        end = geom::add(end, geom::scale(along, a));
    }
    end
}

fn leader_lines(
    anchor: V3,
    end: V3,
    [along, outward, up]: [V3; 3],
    rings: u8,
    (scale, h): (f64, f64),
    round: impl Fn(V3) -> V3,
) -> Vec<Vec<V3>> {
    let mut lines = Vec::new();
    let elbow = geom::add(
        anchor,
        geom::scale(outward, geom::dot(geom::sub(end, anchor), outward)),
    );
    for ring in 0..rings {
        let r = 0.7 * 2.7 * scale * if ring == 0 { 1. } else { 1.7 };
        let centre = geom::sub(elbow, geom::scale(outward, 2.4 * h));
        lines.push(
            (0..=32)
                .map(|i| {
                    let t = (i as f64 * 360. / 32.).to_radians();
                    round(geom::add(
                        centre,
                        geom::add(
                            geom::scale(along, r * libm::cos(t)),
                            geom::scale(up, r * libm::sin(t)),
                        ),
                    ))
                })
                .collect(),
        );
    }
    if rings > 0 {
        let ring_centre = geom::sub(elbow, geom::scale(outward, 2.4 * h));
        lines.push(vec![round(anchor), round(ring_centre), round(end)]);
    } else if geom::dist(elbow, end) > 1e-6 * h {
        // (In the layout's unit: an inch write and its millimetre preview draw the same elbow.)
        lines.push(vec![round(anchor), round(elbow), round(end)]);
    } else {
        lines.push(vec![round(anchor), round(end)]);
    }
    lines
}

/// The point of a convex polygon's outline nearest `p`, its projection into the polygon's plane.
fn nearest_on(polygon: &[V3], p: V3) -> V3 {
    let mut best = polygon[0];
    let mut distance = f64::INFINITY;
    for (i, &a) in polygon.iter().enumerate() {
        let b = polygon[(i + 1) % polygon.len()];
        let ab = geom::sub(b, a);
        let t = (geom::dot(geom::sub(p, a), ab) / geom::dot(ab, ab).max(1e-300)).clamp(0., 1.);
        let q = geom::add(a, geom::scale(ab, t));
        let d = geom::dist(p, q);
        if d < distance {
            (best, distance) = (q, d);
        }
    }
    best
}

/// Whether a leader runs along a line in the plane (`basis`): parallel within 10°, closer than
/// a text height `h`, side by side for more than half of it.
fn runs_along(leader: [V3; 2], line: [V3; 2], basis: [V3; 2], h: f64) -> bool {
    let flat = |p: V3| [geom::dot(p, basis[0]), geom::dot(p, basis[1])];
    let (a, b, c, d) = (
        flat(leader[0]),
        flat(leader[1]),
        flat(line[0]),
        flat(line[1]),
    );
    let u = [d[0] - c[0], d[1] - c[1]];
    let len = libm::hypot(u[0], u[1]);
    let v = [b[0] - a[0], b[1] - a[1]];
    let lv = libm::hypot(v[0], v[1]);
    if len < 1e-12 || lv < 1e-12 {
        return false;
    }
    let u = [u[0] / len, u[1] / len];
    if ((v[0] * u[0] + v[1] * u[1]) / lv).abs() < libm::cos(10f64.to_radians()) {
        return false;
    }
    let along = |p: [f64; 2]| (p[0] - c[0]) * u[0] + (p[1] - c[1]) * u[1];
    let across = |p: [f64; 2]| ((p[0] - c[0]) * u[1] - (p[1] - c[1]) * u[0]).abs();
    let (ta, tb) = (along(a), along(b));
    let lo = ta.min(tb).max(0.);
    let hi = ta.max(tb).min(len);
    if hi - lo <= h / 2. {
        return false;
    }
    let at = |t: f64| {
        let s = (t - ta) / (tb - ta);
        [a[0] + s * v[0], a[1] + s * v[1]]
    };
    across(at(lo)).max(across(at(hi))) < h
}

// A layout is plain data that can move between threads (an API promise since 0.6).
const _: () = {
    const fn auto<T: Send + Sync + std::panic::UnwindSafe + std::panic::RefUnwindSafe>() {}
    auto::<Layout>();
};

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bare_label_ink_clears_parallel_depths_and_more_than_eight_slots() {
        let mut layout = Layout::for_views(Bounds {
            min: [0., 0., 0.],
            max: [40., 4., 4.],
        });
        let c = super::super::label("SIZE");
        let mut prior = vec![];
        for depth in 0..10 {
            let p = layout.on_face([20., f64::from(depth) * 10., 0.], [0., 0., 1.], &c);
            let mut ink = Bounds::empty();
            for &q in p.lines[..p.lines.len() - 1].iter().flatten() {
                ink.add([q[0], 0., q[2]]);
            }
            for &other in &prior {
                assert!(
                    !boxes_overlap(ink, other, -2e-6),
                    "{ink:?} overlaps {other:?}"
                );
            }
            prior.push(ink);
        }
    }

    #[test]
    fn notes_ignore_empty_space_inside_occupied_boxes_and_between_cells() {
        let cell = vec![[0., 0., 0.], [10., 0., 0.], [10., 0., 1.], [0., 0., 1.]];
        let outline = vec![vec![[-1., 0., -1.], [-1., 0., 2.], [11., 0., 2.]]];
        assert_eq!(notes_slide(&[cell], &outline, &[], 0.05), 0.);
        let short = vec![[0., 0., 0.], [2., 0., 0.], [2., 0., 1.], [0., 0., 1.]];
        let long = vec![[0., 0., -3.], [10., 0., -3.], [10., 0., -2.], [0., 0., -2.]];
        assert_eq!(
            notes_slide(
                &[short, long],
                &[vec![[8., 0., 0.2], [8., 0., 0.8]]],
                &[],
                0.05
            ),
            0.
        );
    }

    #[test]
    fn long_callouts_break_after_semicolons_and_keep_the_text_height() {
        let layout = Layout::new(Bounds {
            min: [0.; 3],
            max: [30., 10., 10.],
        });
        let h = layout.text_height();
        let short = super::super::label("⌀10 AFTER KNURL; STRAIGHT KNURL P1");
        assert!(
            short.size[0] * short.scale_to(h) > width_cap(h, 30.),
            "the sample is long on a 30 mm part"
        );
        let c = layout.break_long(short.clone());
        assert_eq!(c.letters[0].text, "⌀10 AFTER KNURL;\nSTRAIGHT KNURL P1");
        assert_eq!(
            c.notation(),
            short.notation(),
            "the notation stays one line"
        );
        assert_eq!(c.cells, short.cells, "the text stated stays one line");
        let [[_, low], [_, high]] = c.cell_boxes[0];
        assert!(high - low > 2. * 3., "the text cell holds both lines drawn");
        // Broken after its semicolons first, then the last part, still wider than the wrap
        // width, at a space (#497). Four lines, but the break alone does not make a paragraph:
        // the text keeps the part's text height.
        let two = layout.break_long(super::super::label(
            "⌀10 AFTER KNURL; STRAIGHT KNURL P1; ROLLED AFTER HARDENING",
        ));
        assert_eq!(
            two.letters[0].text,
            "⌀10 AFTER KNURL;\nSTRAIGHT KNURL P1;\nROLLED AFTER\nHARDENING"
        );
        assert_eq!(text_scale(&two, h, 30.), two.scale_to(h));
        // A number keeps its unit, and a dimension "x" the words on both sides (#497).
        assert_eq!(
            unbroken_runs("M2 x 0.4-6H RH, 2.5 mm minimum; DIA 1.6 tapping drill x 3.8 mm deep"),
            [
                "M2 x 0.4-6H",
                "RH,",
                "2.5 mm",
                "minimum;",
                "DIA",
                "1.6",
                "tapping",
                "drill x 3.8 mm",
                "deep",
            ]
        );
        let thread = layout.break_long(super::super::label(
            "M2 x 0.4-6H RH, 2.5 mm minimum full thread; DIA 1.6 tapping drill x 3.8 mm full-diameter depth",
        ));
        for kept in ["M2 x 0.4-6H", "2.5 mm", "drill x 3.8 mm"] {
            assert!(
                thread.letters[0].text.lines().any(|l| l.contains(kept)),
                "{kept:?} broken: {:?}",
                thread.letters[0].text
            );
        }
        // A short line is left as it is.
        let brief = super::super::label("P1; RH");
        assert!(!layout.break_long(brief).letters[0].text.contains('\n'));
        // A long line without a semicolon is wrapped at its spaces (#497): every line within
        // the bound, no word split, the text stated still the one line, and the added lines not
        // making it a paragraph.
        let words = "MASK THESE FEATURES BEFORE COATING WITH PRIMER";
        let plain = layout.break_long(super::super::label(words));
        let drawn = &plain.letters[0].text;
        assert!(drawn.lines().count() >= 2, "{drawn:?}");
        assert_eq!(drawn.replace('\n', " "), words, "broken only at spaces");
        for line in drawn.lines() {
            assert!(
                (super::super::text_width(line, 3.) + 3.6) * plain.scale_to(h) <= wrap_width(h),
                "{line:?} runs past the bound"
            );
        }
        assert_eq!(plain.cells, vec![words.to_owned()]);
        assert_eq!(text_scale(&plain, h, 30.), plain.scale_to(h));
        // A word wider than the bound stands whole on its own line.
        let word = "SUPERCALIFRAGILISTICEXPIALIDOCIOUSLY";
        let one = layout.break_long(super::super::label(&format!("A {word} B")));
        assert_eq!(one.letters[0].text, format!("A\n{word}\nB"));
    }

    #[test]
    fn a_broken_note_placed_without_a_site_stands_beyond_its_leader_end() {
        // A feature note with no face site is placed by its box (#469): every line of the
        // broken note stands beyond the leader's end, none across it.
        let mut layout = Layout::new(Bounds {
            min: [0.; 3],
            max: [30., 10., 10.],
        });
        let c = layout.break_long(super::super::label(
            "⌀10 AFTER KNURL; STRAIGHT KNURL P1; ROLLED AFTER HARDENING",
        ));
        assert_eq!(c.letters[0].text.lines().count(), 4, "the note is broken");
        let p = layout.place([0.; 3], None, &c);
        let (leader, text) = p.lines.split_last().unwrap();
        let end = *leader.last().unwrap();
        let mut up = geom::cross(p.normal, p.along);
        if geom::dot(geom::sub(end, p.anchor), up) < 0. {
            up = geom::scale(up, -1.);
        }
        let lowest = text
            .iter()
            .flatten()
            .map(|&q| geom::dot(geom::sub(q, end), up))
            .fold(f64::INFINITY, f64::min);
        assert!(
            lowest > 0.,
            "the text crosses its leader's end by {}",
            -lowest
        );
    }

    #[test]
    fn multiline_note_cells_leave_short_line_ends_clear() {
        let mut layout = Layout::new(Bounds {
            min: [0.; 3],
            max: [40., 4., 4.],
        });
        let c = super::super::label("LONG LONG LONG\nA");
        let first = layout.clone().notes(&c);
        let cells = super::super::font().text_cells(&c.letters[0].text, 3.);
        assert_eq!(cells.len(), 2);
        let local = [
            (cells[0][1][0] + cells[1][1][0]) / 2. + c.letters[0].at[0],
            (cells[1][0][1] + cells[1][1][1]) / 2. + c.letters[0].at[1],
        ];
        let point = [
            first.origin[0] + local[0] * first.text_scale,
            first.origin[1],
            first.origin[2] + local[1] * first.text_scale,
        ];
        layout.reserve(&[vec![point, geom::add(point, [0.01, 0., 0.])]]);
        assert_eq!(
            layout.notes(&c).lines,
            first.lines,
            "the unused end of the short line is not ink"
        );
    }

    #[test]
    fn notes_take_the_first_clear_downward_gap() {
        let cell = vec![[0., 0., 0.], [10., 0., 0.], [10., 0., 1.], [0., 0., 1.]];
        let crossing = vec![[0., 0., 0.5], [10., 0., 0.5]];
        let interval = slide_interval(&cell, &crossing, [0., 1., 0.], 0.05).unwrap();
        assert!((interval[0] + 0.55).abs() < 1e-12 && (interval[1] - 0.55).abs() < 1e-12);
        let ink = vec![crossing, vec![[0., 0., -2.], [10., 0., -2.]]];
        let slide = notes_slide(&[cell], &ink, &[], 0.);
        assert!(
            (slide - 0.5).abs() < 1e-8,
            "smallest gap, not a whole-block step: {slide}"
        );
    }

    #[test]
    fn notes_column_clears_reserved_ink_and_stacks_without_overlap() {
        for mm_per_unit in [1., 25.4] {
            let bounds = Bounds {
                min: [0., -4., -4.],
                max: [37.6, 4., 4.],
            };
            let mut layout = Layout::with_unit(bounds, mm_per_unit);
            let c = super::super::label("GENERAL NOTES\nMATERIAL: Steel C45");
            let first = layout.clone().notes(&c);
            // Existing feature ink must not recursively expand the notes area.
            layout.reserve(&[vec![[4000., 0., 4000.], [4001., 0., 4001.]]]);
            let placed = layout.notes(&c);
            assert_eq!(
                first.lines, placed.lines,
                "deterministic, part-relative placement"
            );
            // Depth does not hide ink in the notes block's front projection.
            let mut blocked = Layout::with_unit(bounds, mm_per_unit);
            blocked.reserve(&[first
                .lines
                .iter()
                .flatten()
                .map(|p| [p[0], 100., p[2]])
                .collect()]);
            let moved = blocked.notes(&c);
            // Real ink can leave clear gaps inside an annotation's total
            // bounds; clearing it no longer requires passing the whole box.
            assert!(moved.origin[2] < first.origin[2]);
            assert_eq!(placed.normal, [0., -1., 0.]);
            assert_eq!(placed.along, [1., 0., 0.]);
            let first_box = *layout.occupied.last().unwrap();
            let gap = 2. * layout.text_height();
            assert!((first_box.min[0] - bounds.max[0] - gap).abs() < 1e-12);
            assert!((first_box.max[2] - bounds.min[2] + gap).abs() < 1e-12);
            assert_eq!(first_box.min[1], bounds.centre()[1]);
            layout.notes(&c);
            let second_box = *layout.occupied.last().unwrap();
            assert!((second_box.min[0] - first_box.min[0]).abs() < 1e-12);
            assert!((first_box.min[2] - second_box.max[2] - gap).abs() < 1e-12);
        }
    }
}
