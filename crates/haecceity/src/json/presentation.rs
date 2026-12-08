//! Read file-owned callouts without regenerating their shape or dropping unlinked graphics.
use super::{Error, Result, Semantic};
use crate::{
    express, geom,
    p21::{Attribute as A, Document, RawEntity},
    pmi::{PartId, PmiRead},
};
use serde::Serialize;
#[cfg(feature = "json-import")]
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[path = "presentation_layout.rs"]
mod layout;
#[cfg(all(feature = "json-import", feature = "presentation"))]
pub(crate) use layout::alignment_lower;
pub use layout::{Plane, TextPlacement, View};

/// Geometry purpose; dimension includes arrowheads, extension includes witnesses.
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "json-import", derive(serde::Deserialize))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum PolylineRole {
    Text,
    Frame,
    Leader,
    Extension,
    Symbol,
    Dimension,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[cfg_attr(feature = "json-import", derive(serde::Deserialize))]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct Graphic {
    /// Document-local identity, shared by copies under multiple semantic keys.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plane_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub text_placements: Vec<TextPlacement>,
    /// Optional model-space leader tip, in millimetres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leader: Option<[f64; 3]>,
    pub source: Source,
    pub name: String,
    pub polylines: Vec<Vec<[f64; 3]>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub polyline_roles: Option<Vec<PolylineRole>>,
    pub triangles: Vec<[[f64; 3]; 3]>,
    pub text: Vec<String>,
    pub step_ids: Vec<u64>,
    pub unsupported: Vec<String>,
    /// The clear space kept beside the callout's text start, when the caller asked for one
    /// (`pmi::write::LayoutOptions::clear_space_beside_text`, #431). Output only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clear_space: Option<ClearSpace>,
}

/// A clear space beside a callout's text start (#431), in model millimetres: `origin` is its
/// corner on the text start edge (where the label's text box lower-left stands when the caller
/// draws in the space), and it spans `origin − u·x_axis + v·(normal × x_axis)`,
/// `0 ≤ u ≤ width`, `0 ≤ v ≤ height`. Generated, `clear` says the callout was placed at a spot
/// clear of the part and the other graphics; read back from a file, the same for a callout that
/// stands where the layout places it (#518), else that no read-back callout ink in its plane
/// lies inside it, a centred callout's own label and leader excepted.
/// `centred` says the label stands centred in its slot, the label and the space together
/// (`pmi::write::LayoutOptions::draws_in_clear_space` unset): its text box lower-left at
/// `origin − (width / 2)·x_axis`, its leader's end moved by the same. To draw in the space, move
/// the label and its leader's end by `(width / 2)·x_axis`.
#[derive(Clone, Debug, Serialize, PartialEq)]
#[cfg_attr(feature = "json-import", derive(serde::Deserialize))]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct ClearSpace {
    pub origin: [f64; 3],
    pub x_axis: [f64; 3],
    pub normal: [f64; 3],
    pub width: f64,
    pub height: f64,
    pub clear: bool,
    pub centred: bool,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "json-import", derive(serde::Deserialize))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Source {
    Generated,
    File,
}
#[derive(Clone, Debug, Serialize, PartialEq)]
#[cfg_attr(feature = "json-import", derive(serde::Deserialize))]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct Presentation {
    pub schema: String,
    pub length_unit: String,
    pub semantic_ids: Vec<String>,
    pub items: BTreeMap<String, Vec<Graphic>>,
    pub unlinked: Vec<Graphic>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub planes: Vec<Plane>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub views: Vec<View>,
}
impl Default for Presentation {
    fn default() -> Self {
        Self {
            schema: "haecceity.presentation/1".into(),
            length_unit: "millimetre".into(),
            semantic_ids: vec![],
            items: BTreeMap::new(),
            unlinked: vec![],
            planes: vec![],
            views: vec![],
        }
    }
}
/// Decode a companion while retaining the semantic owner in malformed-item errors.
#[cfg(feature = "json-import")]
pub fn from_value(mut value: Value) -> Result<Presentation> {
    let items = value
        .get_mut("items")
        .map(|items| std::mem::replace(items, serde_json::json!({})));
    let mut presentation: Presentation = serde_json::from_value(value)?;
    if let Some(items) = items {
        let Value::Object(items) = items else {
            return Err(Error("presentation items must be an object".into()));
        };
        for (id, graphics) in items {
            let graphics = serde_json::from_value(graphics)
                .map_err(|e| Error(format!("presentation item {id}: {e}")))?;
            presentation.items.insert(id, graphics);
        }
    }
    Ok(presentation)
}

impl Graphic {
    /// Start an empty graphic and fill its public geometry and metadata fields.
    pub fn new(source: Source, name: String) -> Self {
        Self {
            id: None,
            plane_id: None,
            text_placements: vec![],
            leader: None,
            source,
            name,
            polylines: vec![],
            polyline_roles: None,
            triangles: vec![],
            text: vec![],
            step_ids: vec![],
            unsupported: vec![],
            clear_space: None,
        }
    }
}

fn names(doc: &Document, id: u64) -> Vec<String> {
    match doc.get(id) {
        Some(RawEntity::Simple { name, .. }) => vec![name.to_ascii_lowercase()],
        Some(RawEntity::Complex { parts, .. }) => {
            parts.iter().map(|p| p.name.to_ascii_lowercase()).collect()
        }
        None => vec![],
    }
}
pub(super) fn is(doc: &Document, id: u64, t: &str) -> bool {
    names(doc, id)
        .iter()
        .any(|n| express::TARGET.is_a(n, t) || express::AP242_ED1.is_a(n, t))
}
pub(super) fn attr<'a>(doc: &'a Document, id: u64, entity: &str, name: &str) -> Option<&'a A> {
    match doc.get(id)? {
        RawEntity::Simple {
            name: ty,
            attributes,
            ..
        } => {
            let slots = express::TARGET
                .explicit_attributes(ty)
                .or_else(|| express::AP242_ED1.explicit_attributes(ty))?;
            attributes.get(
                slots
                    .iter()
                    .position(|s| s.entity == entity && s.name == name)?,
            )
        }
        RawEntity::Complex { parts, .. } => {
            let p = parts.iter().find(|p| p.name.eq_ignore_ascii_case(entity))?;
            let decl = express::TARGET
                .entity(entity)
                .or_else(|| express::AP242_ED1.entity(entity))?;
            p.attributes
                .get(decl.attributes.iter().position(|a| a.name == name)?)
        }
    }
}
pub(super) fn reference(a: Option<&A>) -> Option<u64> {
    if let Some(A::EntityRef(id)) = a {
        Some(*id)
    } else {
        None
    }
}
fn list(a: Option<&A>) -> &[A] {
    if let Some(A::List(v)) = a { v } else { &[] }
}
fn refs(a: Option<&A>) -> Vec<u64> {
    list(a).iter().filter_map(|a| reference(Some(a))).collect()
}
fn text(a: Option<&A>) -> String {
    if let Some(A::String(s)) = a {
        s.clone()
    } else {
        String::new()
    }
}
fn number(a: &A) -> Option<f64> {
    match a {
        A::Real(n) => Some(*n),
        A::Integer(n) => Some(*n as f64),
        _ => None,
    }
}
fn xyz(a: Option<&A>) -> Option<[f64; 3]> {
    let v = list(a);
    if v.len() != 3 {
        return None;
    }
    Some([number(&v[0])?, number(&v[1])?, number(&v[2])?])
}
fn point(doc: &Document, id: u64) -> Option<[f64; 3]> {
    xyz(attr(doc, id, "cartesian_point", "coordinates"))
}
fn direction(doc: &Document, id: u64) -> Option<[f64; 3]> {
    geom::unit(xyz(attr(doc, id, "direction", "direction_ratios"))?)
}
#[derive(Clone, Copy)]
struct Transform {
    origin: [f64; 3],
    axes: [[f64; 3]; 3],
}
impl Transform {
    fn identity() -> Self {
        Self {
            origin: [0.; 3],
            axes: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
        }
    }
    fn at(self, p: [f64; 3]) -> [f64; 3] {
        std::array::from_fn(|i| {
            self.origin[i] + (0..3).map(|j| self.axes[j][i] * p[j]).sum::<f64>()
        })
    }
    fn then(self, child: Self) -> Self {
        Self {
            origin: self.at(child.origin),
            axes: child
                .axes
                .map(|a| std::array::from_fn(|i| (0..3).map(|j| self.axes[j][i] * a[j]).sum())),
        }
    }
}
fn placement(doc: &Document, id: u64) -> Option<Transform> {
    let location = reference(attr(doc, id, "placement", "location"))?;
    let origin = if is(doc, id, "axis2_placement_2d") {
        let coordinates = list(attr(doc, location, "cartesian_point", "coordinates"));
        [
            number(coordinates.first()?)?,
            number(coordinates.get(1)?)?,
            0.,
        ]
    } else if is(doc, id, "axis2_placement_3d") {
        point(doc, location)?
    } else {
        return None;
    };
    if is(doc, id, "axis2_placement_2d") {
        let x = reference(attr(doc, id, "axis2_placement_2d", "ref_direction"))
            .and_then(|r| {
                let ratios = list(attr(doc, r, "direction", "direction_ratios"));
                geom::unit([number(ratios.first()?)?, number(ratios.get(1)?)?, 0.])
            })
            .unwrap_or([1., 0., 0.]);
        return Some(Transform {
            origin,
            axes: [x, [-x[1], x[0], 0.], [0., 0., 1.]],
        });
    }
    let z = reference(attr(doc, id, "axis2_placement_3d", "axis"))
        .and_then(|r| direction(doc, r))
        .unwrap_or([0., 0., 1.]);
    let proposed = reference(attr(doc, id, "axis2_placement_3d", "ref_direction"))
        .and_then(|r| direction(doc, r))
        .unwrap_or([1., 0., 0.]);
    let x = geom::unit(geom::sub(proposed, geom::scale(z, geom::dot(proposed, z))))?;
    let y = geom::cross(z, x);
    Some(Transform {
        origin,
        axes: [x, y, z],
    })
}
fn children(doc: &Document, id: u64) -> Vec<u64> {
    if is(doc, id, "composite_text") {
        return refs(attr(doc, id, "composite_text", "collected_text"));
    }
    if is(doc, id, "mapped_item") {
        return reference(attr(doc, id, "mapped_item", "mapping_source"))
            .and_then(|r| reference(attr(doc, r, "representation_map", "mapped_representation")))
            .map(|r| refs(attr(doc, r, "representation", "items")))
            .unwrap_or_default();
    }
    if is(doc, id, "draughting_callout") {
        return refs(attr(doc, id, "draughting_callout", "contents"));
    }
    if is(doc, id, "annotation_plane") {
        return refs(attr(doc, id, "annotation_plane", "elements"));
    }
    if is(doc, id, "annotation_occurrence") {
        return reference(attr(doc, id, "styled_item", "item"))
            .into_iter()
            .collect();
    }
    if is(doc, id, "tessellated_geometric_set") {
        return refs(attr(doc, id, "tessellated_geometric_set", "children"));
    }
    if is(doc, id, "geometric_set") {
        return refs(attr(doc, id, "geometric_set", "elements"));
    }
    vec![]
}
fn coordinates(doc: &Document, id: u64, owner: &str) -> Vec<Option<[f64; 3]>> {
    reference(attr(doc, id, owner, "coordinates"))
        .map(|r| {
            list(attr(doc, r, "coordinates_list", "position_coords"))
                .iter()
                .map(|a| xyz(Some(a)))
                .collect()
        })
        .unwrap_or_default()
}
fn indices(a: &A) -> Vec<usize> {
    list(Some(a))
        .iter()
        .map(|v| {
            // Keep every position: deleting a bad index would join different points.
            if let A::Integer(n) = v {
                usize::try_from(*n)
                    .ok()
                    .and_then(|n| n.checked_sub(1))
                    .unwrap_or(usize::MAX)
            } else {
                usize::MAX
            }
        })
        .collect()
}
fn draw(
    doc: &Document,
    id: u64,
    transform: Transform,
    scale: f64,
    g: &mut Graphic,
    seen: &mut BTreeSet<u64>,
    context: layout::TextContext,
) {
    if context.depth > 64 {
        g.unsupported
            .push(format!("#{id}: presentation nesting exceeds 64"));
        return;
    }
    if !seen.insert(id) {
        g.unsupported
            .push(format!("#{id}: cyclic or shared content path"));
        return;
    }
    g.step_ids.push(id);
    let transform =
        if let Some(loc) = reference(attr(doc, id, "repositioned_tessellated_item", "location")) {
            match placement(doc, loc) {
                Some(p) => transform.then(p),
                None => {
                    g.unsupported
                        .push(format!("#{id}: unresolved repositioned placement"));
                    return;
                }
            }
        } else {
            transform
        };
    let transform = if is(doc, id, "mapped_item") {
        match layout::mapping(doc, id) {
            Some(mapping) => transform.then(mapping),
            None => {
                g.unsupported
                    .push(format!("#{id}: unresolved mapped presentation placement"));
                seen.remove(&id);
                return;
            }
        }
    } else {
        transform
    };
    let context = context.at(doc, id);
    if is(doc, id, "annotation_placeholder_occurrence") {
        layout::placeholder(doc, id, transform, scale, g);
        seen.remove(&id);
        return;
    }
    let at = |p| geom::scale(transform.at(p), scale);
    let kids = children(doc, id);
    if !kids.is_empty() {
        for r in kids {
            draw(doc, r, transform, scale, g, seen, context.descend());
        }
        seen.remove(&id);
        return;
    }
    if is(doc, id, "polyline") {
        let points = refs(attr(doc, id, "polyline", "points"));
        let line: Option<Vec<_>> = points.iter().map(|r| point(doc, *r).map(at)).collect();
        if let Some(line) = line {
            if text(attr(doc, id, "representation_item", "name")) == "haecceity leader" {
                g.leader = line.first().copied();
            }
            g.polylines.push(line);
        } else {
            g.unsupported
                .push(format!("#{id}: unresolved polyline point"));
        }
    } else if is(doc, id, "tessellated_curve_set") {
        let coords = coordinates(doc, id, "tessellated_curve_set");
        for strip in list(attr(doc, id, "tessellated_curve_set", "line_strips")) {
            let line: Option<Vec<_>> = indices(strip)
                .iter()
                .map(|i| coords.get(*i).copied().flatten().map(at))
                .collect();
            if let Some(line) = line {
                if text(attr(doc, id, "representation_item", "name")) == "haecceity leader" {
                    g.leader = line.first().copied();
                }
                g.polylines.push(line);
            } else {
                g.unsupported
                    .push(format!("#{id}: curve index out of range"));
            }
        }
    } else if is(doc, id, "tessellated_surface_set") || is(doc, id, "tessellated_face") {
        let owner = if is(doc, id, "tessellated_surface_set") {
            "tessellated_surface_set"
        } else {
            "tessellated_face"
        };
        let coords = coordinates(doc, id, owner);
        let complex = if is(doc, id, "complex_triangulated_surface_set") {
            "complex_triangulated_surface_set"
        } else {
            "complex_triangulated_face"
        };
        let simple = if owner == "tessellated_face" {
            "triangulated_face"
        } else {
            "triangulated_surface_set"
        };
        let mut triangles = Vec::new();
        let pn = indices(
            attr(doc, id, complex, "pnindex")
                .or_else(|| attr(doc, id, simple, "pnindex"))
                .unwrap_or(&A::Unset),
        );
        for (field, fan) in [("triangle_strips", false), ("triangle_fans", true)] {
            for row in list(attr(doc, id, complex, field)) {
                let row = indices(row);
                for i in 2..row.len() {
                    triangles.push(if fan {
                        [row[0], row[i - 1], row[i]]
                    } else if i % 2 == 0 {
                        [row[i - 2], row[i - 1], row[i]]
                    } else {
                        [row[i - 1], row[i - 2], row[i]]
                    });
                }
            }
        }
        for row in list(
            attr(doc, id, simple, "triangles").or_else(|| attr(doc, id, simple, "coord_index")),
        ) {
            let row = indices(row);
            if let [a, b, c] = row.as_slice() {
                triangles.push([*a, *b, *c]);
            }
        }
        for tri in triangles {
            let vertices: Option<Vec<_>> = tri
                .iter()
                .map(|i| {
                    let i = if pn.is_empty() {
                        Some(*i)
                    } else {
                        pn.get(*i).copied()
                    };
                    i.and_then(|i| coords.get(i)).copied().flatten().map(at)
                })
                .collect();
            if let Some(v) = vertices {
                g.triangles.push([v[0], v[1], v[2]]);
            } else {
                g.unsupported
                    .push(format!("#{id}: triangle index out of range"));
            }
        }
    } else if is(doc, id, "text_literal") {
        layout::literal(doc, id, transform, scale, context, g);
        g.unsupported.push(format!(
            "#{id}: editable literal retained; font glyph outlines unavailable"
        ));
    } else {
        g.unsupported.push(format!(
            "#{id}: unsupported graphic {}",
            names(doc, id).join("+")
        ));
    }
    seen.remove(&id);
}

/// [`read`], reporting each callout's clear space when `layout` asks for one (#431): computed
/// only from the callout's annotation placeholder (its axis placement: the text box's
/// lower-left, the text direction and the plane's normal; its line spacing the text height) by
/// the rule the layout keeps it by (`pmi::write::LayoutOptions::clear_space_corners`). A
/// callout without a placeholder reports none. `clear` is the layout's (#518): with the file's
/// B-rep, a callout standing where the layout for the same options places it (by form, as
/// [`read_with_form_and_layout`] matches it) reports whether that layout found it a spot clear
/// of the part and the other graphics. Any other callout's `clear` is whether no read-back
/// callout ink in the space's plane lies inside it. Every file is read the same, as standard
/// AP242.
pub fn read_with_layout(
    doc: &Document,
    read: &PmiRead,
    part: PartId,
    semantic: &Semantic,
    layout: &crate::pmi::write::LayoutOptions,
) -> Result<Presentation> {
    #[allow(unused_mut)]
    let mut out = read_spaced(doc, read, part, semantic, layout)?;
    // The layout's flag (#518): with the file's B-rep, a callout standing where the layout
    // places it takes its space's `clear` from that layout.
    #[cfg(feature = "presentation")]
    if layout.clear_space_beside_text.is_some()
        && let Some(shape) = crate::step::read_part_definitions(doc.bytes())
            .ok()
            .and_then(|defs| crate::step::read_part(doc.bytes(), defs.get(part.0)?).ok())
        && let Ok(laid) = generated_with_layout(semantic, &shape, &Presentation::default(), layout)
    {
        let found = by_form(doc, &out, &laid.presentation);
        adopt_layout_flags(&mut out, &found);
    }
    Ok(out)
}

/// [`read_with_layout`] from the file's annotations alone: each space's `clear` from the ink
/// read back.
fn read_spaced(
    doc: &Document,
    read: &PmiRead,
    part: PartId,
    semantic: &Semantic,
    layout: &crate::pmi::write::LayoutOptions,
) -> Result<Presentation> {
    layout.check().map_err(Error)?;
    let mut out = self::read(doc, read, part, semantic)?;
    if layout.clear_space_beside_text.is_none() {
        return Ok(out);
    }
    let normals: BTreeMap<String, [f64; 3]> = out
        .planes
        .iter()
        .map(|p| (p.id.clone(), p.normal))
        .collect();
    // Every read-back callout's ink, with its plane's normal where known and its graphic.
    type Key = (Option<String>, String, Vec<u64>);
    type Ink = (Option<[f64; 3]>, Vec<[f64; 3]>, Key);
    let key = |g: &Graphic| (g.id.clone(), g.name.clone(), g.step_ids.clone());
    let mut ink: Vec<Ink> = Vec::new();
    let mut seen = BTreeSet::new();
    for g in out.items.values().flatten().chain(&out.unlinked) {
        if !seen.insert(key(g)) {
            continue;
        }
        let normal = g.plane_id.as_ref().and_then(|id| normals.get(id).copied());
        for line in &g.polylines {
            ink.push((normal, line.clone(), key(g)));
        }
    }
    let space_of = |g: &Graphic| -> Option<ClearSpace> {
        let p = g.text_placements.iter().find(|t| {
            t.text_index.is_none() && t.alignment.is_none() && t.line_spacing.is_some()
        })?;
        let h = p.line_spacing.filter(|h| *h > 0.)?;
        // Written centred in its slot (no caller drawing in the space), the placeholder is the
        // centred label's lower-left and the space's corner half its width along; a surface
        // symbol, standing on its surface, is never centred.
        let shift = if placeholder_set_name(doc, g).as_deref() != Some("surface roughness") {
            layout.centring_shift(h)
        } else {
            0.
        };
        let centred = shift > 0.;
        let corners = layout.clear_space_corners(
            geom::add(p.origin, geom::scale(geom::unit(p.x_axis)?, shift)),
            p.x_axis,
            p.normal,
            h,
        )?;
        let size = layout.clear_space_beside_text?.map(|v| v * h);
        let normal = geom::unit(p.normal)?;
        let near = |q: [f64; 3]| geom::dot(geom::sub(q, corners[0]), normal).abs() <= 0.5 * h;
        let own = key(g);
        let clear = ink.iter().all(|(n, line, of)| {
            (centred && *of == own)
                || n.is_some_and(|n| geom::dot(n, normal).abs() < 1. - 1e-6)
                || line.windows(2).all(|s| {
                    !(near(s[0]) && near(s[1]))
                        || crate::geom::segment_clears_quad(
                            &corners,
                            [s[0], s[1]],
                            normal,
                            1e-6 * h,
                        )
                })
        });
        Some(ClearSpace {
            origin: corners[0],
            x_axis: p.x_axis,
            normal: p.normal,
            width: size[0],
            height: size[1],
            clear,
            centred,
        })
    };
    for g in out
        .items
        .values_mut()
        .flatten()
        .chain(out.unlinked.iter_mut())
    {
        g.clear_space = space_of(g);
    }
    Ok(out)
}

/// The name of a callout's annotation placeholder's `geometric_set` (#431): the presented
/// annotation type, `surface roughness` for a surface symbol.
fn placeholder_set_name(doc: &Document, g: &Graphic) -> Option<String> {
    g.step_ids.iter().find_map(|&axis| {
        if !is(doc, axis, "axis2_placement_3d") {
            return None;
        }
        let set = doc.referrers(axis).iter().copied().find(|&r| {
            is(doc, r, "geometric_set")
                && doc
                    .referrers(r)
                    .iter()
                    .any(|&o| is(doc, o, "annotation_placeholder_occurrence"))
        })?;
        Some(text(attr(doc, set, "representation_item", "name")).to_string())
    })
}

/// Read the file's own annotations. The semantic item map is for one part; file
/// graphics without a link to that part are retained in `unlinked`.
pub fn read(
    doc: &Document,
    read: &PmiRead,
    part: PartId,
    semantic: &Semantic,
) -> Result<Presentation> {
    if part.0 >= read.parts.len() {
        return Err(Error(format!("unknown part {}", part.0)));
    }
    let mut roots: BTreeSet<_> = doc
        .ids()
        .filter(|id| is(doc, *id, "draughting_callout"))
        .collect();
    let mut contained = BTreeSet::new();
    for &root in &roots {
        let mut stack = children(doc, root);
        while let Some(id) = stack.pop() {
            if contained.insert(id) {
                stack.extend(children(doc, id));
            }
        }
    }
    roots.extend(doc.ids().filter(|id| {
        is(doc, *id, "annotation_occurrence")
            && !is(doc, *id, "annotation_plane")
            && !contained.contains(id)
    }));
    let mut carriers = BTreeMap::<u64, BTreeSet<String>>::new();
    for ((p, c, i), entity) in &read.json_carriers {
        if *p == part
            && let Some(id) = semantic.ids.get(c).and_then(|ids| ids.get(*i))
        {
            carriers.entry(*entity).or_default().insert(id.clone());
        }
    }
    let mut datum_support: BTreeMap<u64, BTreeSet<String>> = BTreeMap::new();
    for (i, datum) in semantic.pmi.datums.iter().enumerate() {
        if let Some(feature) = datum.feature()
            && let Some(carrier) = read
                .json_carriers
                .get(&(part, "features".into(), feature.0))
            && let Some(id) = semantic.ids.get("datums").and_then(|ids| ids.get(i))
        {
            datum_support
                .entry(*carrier)
                .or_default()
                .insert(id.clone());
        }
    }
    // Some features project onto a different native carrier. Resolve the actual
    // datum-feature -> datum relationship rather than guessing by equal faces.
    for relationship in doc.ids().filter(|&id| {
        is(doc, id, "shape_aspect_relationship") && !is(doc, id, "dimensional_location")
    }) {
        let feature = reference(attr(
            doc,
            relationship,
            "shape_aspect_relationship",
            "relating_shape_aspect",
        ));
        let datum = reference(attr(
            doc,
            relationship,
            "shape_aspect_relationship",
            "related_shape_aspect",
        ));
        if let (Some(feature), Some(datum)) = (feature, datum)
            && is(doc, feature, "datum_feature")
            && is(doc, datum, "datum")
            && let Some(keys) = carriers.get(&datum)
        {
            datum_support
                .entry(feature)
                .or_default()
                .extend(keys.iter().cloned());
        }
    }
    let mut support_links: BTreeMap<u64, BTreeSet<String>> = BTreeMap::new();
    let mut links: BTreeMap<u64, BTreeSet<String>> = BTreeMap::new();
    for id in doc
        .ids()
        .filter(|id| is(doc, *id, "draughting_model_item_association"))
    {
        let definition = reference(attr(
            doc,
            id,
            "item_identified_representation_usage",
            "definition",
        ));
        let item = reference(attr(
            doc,
            id,
            "item_identified_representation_usage",
            "identified_item",
        ));
        if let (Some(definition), Some(item)) = (definition, item) {
            if let Some(keys) = carriers.get(&definition) {
                links.entry(item).or_default().extend(keys.iter().cloned());
            }
            if let Some(keys) = datum_support.get(&definition) {
                support_links
                    .entry(item)
                    .or_default()
                    .extend(keys.iter().cloned());
            }
        }
    }
    for (i, callouts) in read.provenance.parts[part.0]
        .note_callouts
        .iter()
        .enumerate()
    {
        if let Some(key) = semantic.ids.get("notes").and_then(|ids| ids.get(i)) {
            for &root in callouts {
                links.entry(root).or_default().insert(key.clone());
            }
        }
    }
    let mut out = Presentation {
        semantic_ids: id_set(semantic)?,
        ..Presentation::default()
    };
    let generated: BTreeSet<_> = doc
        .ids()
        .filter(|&id| {
            is(doc, id, "draughting_model_item_association")
                && text(attr(
                    doc,
                    id,
                    "item_identified_representation_usage",
                    "description",
                )) == "haecceity.generated/1"
        })
        .filter_map(|id| {
            reference(attr(
                doc,
                id,
                "item_identified_representation_usage",
                "identified_item",
            ))
        })
        .collect();
    let plane_index = layout::PlaneIndex::read(doc);
    out.planes = plane_index.planes.clone();
    for root in roots {
        let mut graphic = Graphic::new(
            if generated.contains(&root)
                || children(doc, root)
                    .iter()
                    .any(|child| generated.contains(child))
            {
                Source::Generated
            } else {
                Source::File
            },
            text(attr(doc, root, "representation_item", "name")),
        );
        graphic.id = Some(format!("step:{root}"));
        let context = plane_index.context(root, &mut graphic);
        let scale = scale_for(doc, root);
        draw(
            doc,
            root,
            Transform::identity(),
            scale.unwrap_or(1.),
            &mut graphic,
            &mut BTreeSet::new(),
            context,
        );
        if scale.is_none() {
            graphic.polylines.clear();
            graphic.triangles.clear();
            graphic.text_placements.clear();
            graphic.plane_id = None;
            graphic.unsupported.push(format!(
                "#{root}: length unit unresolved; source retained without guessed coordinates"
            ));
        }
        let mut keys: BTreeSet<_> = graphic
            .step_ids
            .iter()
            .filter_map(|id| links.get(id))
            .flatten()
            .cloned()
            .collect();
        {
            keys.extend(
                graphic
                    .step_ids
                    .iter()
                    .filter_map(|id| support_links.get(id))
                    .flatten()
                    .cloned(),
            );
        }
        graphic.step_ids.sort_unstable();
        graphic.step_ids.dedup();
        graphic.unsupported.sort();
        graphic.unsupported.dedup();
        if keys.is_empty() {
            out.unlinked.push(graphic);
        } else {
            for key in keys {
                out.items.entry(key).or_default().push(graphic.clone());
            }
        }
    }
    out.views = layout::views(doc, &out);
    #[cfg(feature = "json-import")]
    validate(&serde_json::to_value(&out)?)?;
    Ok(out)
}

/// [`read`], then the by-form fallback for what a file does not state about its graphics.
///
/// The file's own annotation placeholders (written since 0.7.0, #416) come first: a graphic
/// that has them keeps its text placements from them. Polyline roles are never in a file. For
/// the rest, the file's own semantic PMI is laid out with [`generated`] on `shape`, and a file
/// graphic linked to an item whose strokes are the same as one of that item's generated
/// graphics — every polyline, in the same order, each point within 1e-6 of the file's length
/// unit (1e-6 mm in a millimetre file) — takes that graphic's polyline roles, and its text
/// placements (with its text, which they index, when the file graphic has none) where the
/// file gave none. The file's strokes are never moved or changed; a graphic with no match
/// stays as [`read`] gives it.
///
/// This matches by form, not by author: any file whose strokes are what this layout draws for
/// the file's own PMI qualifies, whoever wrote it. It therefore only matches output of the
/// same layout version and options: a file written before a layout change (a new frame size,
/// say) no longer matches the graphics that change touched. Costs one [`generated`] per call;
/// when that layout fails, the result is [`read`]'s.
#[cfg(feature = "presentation")]
pub fn read_with_form(
    doc: &Document,
    read: &PmiRead,
    part: PartId,
    semantic: &Semantic,
    shape: &crate::brep::Part,
) -> Result<Presentation> {
    read_with_form_and_layout(
        doc,
        read,
        part,
        semantic,
        shape,
        &crate::pmi::write::LayoutOptions::default(),
    )
}

/// [`read_with_form`] for a file written with layout options (#431): the read is
/// [`read_with_layout`]'s (each callout's clear space from its placeholder, when `layout` asks
/// for one), and the by-form match compares with what [`generated_with_layout`] lays out for the
/// same options, so a file written with a clear space still matches. Pass the options the file
/// was written with; with the default options this is [`read_with_form`].
#[cfg(feature = "presentation")]
pub fn read_with_form_and_layout(
    doc: &Document,
    read: &PmiRead,
    part: PartId,
    semantic: &Semantic,
    shape: &crate::brep::Part,
    layout: &crate::pmi::write::LayoutOptions,
) -> Result<Presentation> {
    let mut out = read_spaced(doc, read, part, semantic, layout)?;
    let Ok(laid) = generated_with_layout(semantic, shape, &Presentation::default(), layout)
        .map(|arranged| arranged.presentation)
    else {
        return Ok(out);
    };
    let found = by_form(doc, &out, &laid);
    for g in out.items.values_mut().flatten() {
        let Some(c) = g.id.as_ref().and_then(|id| found.get(id)) else {
            continue;
        };
        if g.polyline_roles.is_none() {
            g.polyline_roles = c.polyline_roles.clone();
        }
        if g.text_placements.is_empty() && (g.text.is_empty() || g.text == c.text) {
            g.text_placements = c.text_placements.clone();
            g.text = c.text.clone();
        }
    }
    adopt_layout_flags(&mut out, &found);
    #[cfg(feature = "json-import")]
    validate(&serde_json::to_value(&out)?)?;
    Ok(out)
}

/// Each file graphic of `out` (by id) with the graphic `laid` generates of the same strokes.
/// A file graphic linked to several items is one graphic: decided once, from the first of its
/// items with such a generated graphic, so every copy is completed alike.
#[cfg(feature = "presentation")]
fn by_form(doc: &Document, out: &Presentation, laid: &Presentation) -> BTreeMap<String, Graphic> {
    let mut found: BTreeMap<String, Graphic> = BTreeMap::new();
    for (key, graphics) in &out.items {
        let Some(candidates) = laid.items.get(key) else {
            continue;
        };
        for g in graphics {
            let Some(id) = g.id.as_ref() else {
                continue;
            };
            if g.polylines.is_empty() || found.contains_key(id) {
                continue;
            }
            let unit = id
                .strip_prefix("step:")
                .and_then(|id| id.parse().ok())
                .and_then(|root| scale_for(doc, root))
                .unwrap_or(1.);
            let tolerance = 1e-6 * unit;
            let same = |c: &&Graphic| {
                c.polylines.len() == g.polylines.len()
                    && c.polylines.iter().zip(&g.polylines).all(|(a, b)| {
                        a.len() == b.len()
                            && a.iter()
                                .zip(b)
                                .all(|(p, q)| (0..3).all(|k| (p[k] - q[k]).abs() <= tolerance))
                    })
            };
            if let Some(c) = candidates.iter().find(same) {
                found.insert(id.clone(), c.clone());
            }
        }
    }
    found
}

/// A callout matched by form stands where the layout placed it: its space is clear only if the
/// layout found a spot clear of the part and the other graphics (#518), which the file's ink
/// alone cannot tell, and the file's ink read back leaves it clear too (the read-time layout
/// does not see foreign graphics the file may carry).
#[cfg(feature = "presentation")]
fn adopt_layout_flags(out: &mut Presentation, found: &BTreeMap<String, Graphic>) {
    for g in out.items.values_mut().flatten() {
        let Some(c) = g.id.as_ref().and_then(|id| found.get(id)) else {
            continue;
        };
        if let (Some(s), Some(l)) = (g.clear_space.as_mut(), c.clear_space.as_ref()) {
            s.clear &= l.clear;
        }
    }
}

fn scale_for(doc: &Document, id: u64) -> Option<f64> {
    let mut stack = vec![id];
    let mut seen = BTreeSet::new();
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        if is(doc, id, "representation") {
            let context = reference(attr(doc, id, "representation", "context_of_items"))?;
            for unit in refs(attr(doc, context, "global_unit_assigned_context", "units")) {
                if let Some(s) = unit_scale(doc, unit, 0) {
                    return Some(s);
                }
            }
        }
        for &parent in doc.referrers(id) {
            if is(doc, parent, "representation") || !children(doc, parent).is_empty() {
                stack.push(parent);
            }
        }
    }
    None
}
fn unit_scale(doc: &Document, id: u64, depth: usize) -> Option<f64> {
    if depth > 8 || !is(doc, id, "length_unit") {
        return None;
    }
    if is(doc, id, "si_unit") {
        let prefix = match attr(doc, id, "si_unit", "prefix") {
            Some(A::Enum(p)) => p.to_ascii_lowercase(),
            _ => String::new(),
        };
        return match prefix.as_str() {
            "" => Some(1000.),
            "milli" => Some(1.),
            "centi" => Some(10.),
            "micro" => Some(0.001),
            "deci" => Some(100.),
            "kilo" => Some(1e6),
            _ => None,
        };
    }
    let conversion = reference(attr(doc, id, "conversion_based_unit", "conversion_factor"))?;
    let value = attr(doc, conversion, "measure_with_unit", "value_component")?;
    let value = if let A::Typed { value, .. } = value {
        number(value)?
    } else {
        number(value)?
    };
    Some(
        value
            * unit_scale(
                doc,
                reference(attr(doc, conversion, "measure_with_unit", "unit_component"))?,
                depth + 1,
            )?,
    )
}

/// Validate the companion with the shipped schema.
#[cfg(feature = "json-import")]
pub fn validate(v: &Value) -> Result<()> {
    let schema: Value = serde_json::from_str(super::PRESENTATION_SCHEMA)?;
    super::schema::check(v, &schema, &schema, "")?;
    layout::validate(v)
}

/// Generate current notation placed on the part's geometry in model millimetres: the
/// writer's own placement (`presentation::plan`, #348), so what this shows is what
/// `pmi::write` writes for the same items into a file in millimetres with no other PMI.
#[cfg(feature = "presentation")]
pub fn generated(semantic: &Semantic, part: &crate::brep::Part) -> Result<Presentation> {
    Ok(generated_around(semantic, part, &Presentation::default())?.presentation)
}

/// [`generated_around`] with the caller's layout options (#431): with a clear space asked for,
/// each callout keeps and reports one beside its text start, as `pmi::write::write_with_layout`
/// and `json::write_with_layout` lay it out for the same request. With the default options it is
/// [`generated_around`].
#[cfg(feature = "presentation")]
pub fn generated_with_layout(
    semantic: &Semantic,
    part: &crate::brep::Part,
    placed: &Presentation,
    layout: &crate::pmi::write::LayoutOptions,
) -> Result<Arranged> {
    layout.check().map_err(Error)?;
    arrange(semantic, part, placed, layout)
}

/// What [`generated_around`] gives: the new items' presentation, and a warning for each callout
/// no spot clear of the part and the fixed graphics was found for (placed at the best spot
/// available, reported, never silently over them).
#[cfg(feature = "presentation")]
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Arranged {
    pub presentation: Presentation,
    pub warnings: Vec<String>,
}

/// [`generated`] for `semantic`'s items laid out around graphics already placed: `placed`'s
/// callouts, dimension and extension lines and notes (another presentation of the part, in
/// millimetres) are fixed obstacles that never move. Only the new items' presentation is
/// returned; `generated(s, p)` is `generated_around(s, p, &Presentation::default())`'s. For a
/// preview that shows unsaved suggestions around what Save will write.
#[cfg(feature = "presentation")]
pub fn generated_around(
    semantic: &Semantic,
    part: &crate::brep::Part,
    placed: &Presentation,
) -> Result<Arranged> {
    arrange(
        semantic,
        part,
        placed,
        &crate::pmi::write::LayoutOptions::default(),
    )
}

#[cfg(feature = "presentation")]
fn arrange(
    semantic: &Semantic,
    part: &crate::brep::Part,
    placed: &Presentation,
    layout: &crate::pmi::write::LayoutOptions,
) -> Result<Arranged> {
    use crate::presentation::{
        linear, notes,
        plan::{self, Key},
    };
    let mut obstacles = Vec::new();
    let mut seen = BTreeSet::new();
    for g in placed.items.values().flatten().chain(&placed.unlinked) {
        let key = format!("{:?}", (&g.id, &g.name, g.polylines.first()));
        if g.polylines.is_empty() || !seen.insert(key) {
            continue;
        }
        let plane = g
            .plane_id
            .as_ref()
            .and_then(|id| placed.planes.iter().find(|p| &p.id == id));
        let (normal, along) = match plane {
            Some(p) => (p.normal, p.x_axis),
            None => ([0., 0., 1.], [1., 0., 0.]),
        };
        let roles = g.polyline_roles.clone().unwrap_or_default();
        let (mut ink, mut lines) = (Vec::new(), Vec::new());
        for (i, l) in g.polylines.iter().enumerate() {
            match roles.get(i) {
                Some(PolylineRole::Extension | PolylineRole::Dimension) => lines.push(l.clone()),
                _ => ink.push(l.clone()),
            }
        }
        obstacles.push(plan::Obstacle {
            ink,
            lines,
            normal,
            along,
        });
    }
    let pmi = &semantic.pmi;
    let mut out = Presentation {
        semantic_ids: id_set(semantic)?,
        ..Presentation::default()
    };
    // One symbol per datum feature, datums on one feature sharing it, as the writer's.
    let mut symbols: Vec<(Vec<String>, usize)> = Vec::new();
    for d in &pmi.datums {
        if let Some(f) = d.feature() {
            let label = d.label().as_str().to_string();
            // One per written feature: features of equal content are one (the writer's
            // shared shape aspect).
            match symbols.iter_mut().find(|(_, g)| {
                *g == f.0
                    || pmi.same_target(
                        &crate::pmi::ToleranceTarget::Feature(crate::pmi::FeatureId(*g)),
                        &crate::pmi::ToleranceTarget::Feature(f),
                    )
            }) {
                Some((labels, _)) => labels.push(label),
                None => symbols.push((vec![label], f.0)),
            }
        }
    }
    let tips = symbols
        .iter()
        .map(|(labels, f)| {
            plan::feature_point(part, pmi, *f).ok_or_else(|| {
                Error(format!(
                    "datum {}: its feature has no point for its symbol",
                    labels.join(",")
                ))
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let point = |f: usize| plan::feature_point(part, pmi, f);
    let axis = |f: usize| plan::feature_axis(part, pmi, f);
    let retained = BTreeSet::new();
    let laid = plan::layout(plan::Input {
        part: Some(part),
        pmi,
        factor: 1.,
        part_index: 0,
        symbols: symbols.clone(),
        tips,
        points: Vec::new(),
        feature_point: &point,
        feature_axis: &axis,
        planes: Some(linear::datum_planes(part, pmi)),
        measurements: Some(linear::measurements_for_part(part, pmi)),
        retained: &retained,
        placed: Vec::new(),
        kept: Vec::new(),
        merged: BTreeSet::new(),
        remaining: std::collections::BTreeMap::new(),
        obstacles,
        clear_space: layout.clear_space_beside_text,
        draws_in_clear_space: layout.draws_in_clear_space,
    })
    .map_err(Error)?;
    let warnings = laid.warnings.clone();
    let ids = |key: &Key| -> Result<Vec<(&'static str, String)>> {
        let id = |collection: &'static str, i: usize| {
            semantic
                .ids
                .get(collection)
                .and_then(|ids| ids.get(i))
                .map(|id| (collection, id.clone()))
                .ok_or_else(|| Error(format!("missing id {collection}/{i}")))
        };
        Ok(match *key {
            Key::Symbol(i) => symbols[i]
                .0
                .iter()
                .filter_map(|label| pmi.datums.iter().position(|d| d.label().as_str() == label))
                .map(|j| id("datums", j))
                .collect::<Result<_>>()?,
            Key::Dimension(i) => vec![id("dimensions", i)?],
            Key::Tolerance(i) => vec![id("tolerances", i)?],
            Key::Thread(i) => vec![id("threads", i)?],
            Key::Knurl(i) => vec![id("knurls", i)?],
            Key::Target(i) => vec![id("datum_targets", i)?],
            Key::Property(notes::Source::General(i)) => vec![id("general", i)?],
            Key::Property(notes::Source::Texture(i)) => vec![id("surface_textures", i)?],
            Key::Property(notes::Source::Attribute(i)) => vec![id("attributes", i)?],
            Key::Property(notes::Source::Note(i)) => vec![id("notes", i)?],
            Key::Property(_) => Vec::new(),
        })
    };
    let mut drawn = laid.drawn;
    for (index, (keys, kind, name, _, lines)) in laid.graphics.iter().cloned().enumerate() {
        // A dimension with no stated text keeps an (inkless) graphic, as before; the writer
        // writes nothing for it.
        let _ = lines;
        let Some((callout, placed)) = drawn.remove(&index) else {
            continue;
        };
        // As before the one layout: a graphic is named by its notation ("C", not the written
        // callout's "Datum C"), the notes block "General notes".
        let _ = name;
        let title = if kind == "note" {
            "General notes".to_string()
        } else {
            callout.notation()
        };
        let mut owners = Vec::new();
        for key in &keys {
            owners.extend(ids(key)?);
        }
        let first = owners
            .first()
            .map_or_else(|| "unlinked".to_string(), |(c, id)| format!("{c}:{id}"));
        // The notes block keeps one stable id whatever requirements it holds.
        let id = if kind == "note" {
            "generated:general-notes".to_string()
        } else {
            format!("generated:{first}")
        };
        let (mut g, plane) = generated_graphic(id, title, callout, placed);
        g.clear_space = laid.clear_spaces.get(&index).map(|s| ClearSpace {
            origin: s.origin,
            x_axis: s.x_axis,
            normal: s.normal,
            width: s.width,
            height: s.height,
            clear: s.clear,
            centred: s.centred,
        });
        out.planes.push(plane);
        // A datum target drawn on its surface: that occurrence follows, as written and read.
        for key in &keys {
            if let Some(ink) = laid.surface_ink.get(key) {
                g.polylines.extend(ink.iter().cloned());
                if let Some(roles) = g.polyline_roles.as_mut() {
                    roles.extend(vec![PolylineRole::Symbol; ink.len()]);
                }
            }
        }
        if kind == "note" {
            // As written and read back: the block is its notes' rows, note by note, each note
            // one occurrence of it (RP §8.3).
            let mut block = g.clone();
            block.polylines = keys
                .iter()
                .flat_map(|key| {
                    laid.note_pieces
                        .iter()
                        .filter(move |(k, _)| k == key)
                        .flat_map(|(_, lines)| lines.iter().cloned())
                })
                .collect();
            block.polyline_roles = Some(vec![PolylineRole::Text; block.polylines.len()]);
            for (_, id) in owners {
                out.items.entry(id).or_default().push(block.clone());
            }
            continue;
        }
        if owners.is_empty() {
            out.unlinked.push(g);
        } else {
            for (_, id) in owners {
                out.items.entry(id).or_default().push(g.clone());
            }
        }
    }
    // The existing view model stores orientation and membership, not a camera
    // position or scale. Clients fit the part and these graphics themselves.
    for plane in &out.planes {
        let graphics = out
            .items
            .values()
            .flatten()
            .chain(&out.unlinked)
            .filter(|g| g.plane_id.as_ref() == Some(&plane.id))
            .filter_map(|g| g.id.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        out.views.push(View {
            id: format!("{}/view", plane.id),
            name: plane.name.clone(),
            direction: Some(geom::scale(plane.normal, -1.)),
            up: Some(geom::cross(plane.normal, plane.x_axis)),
            graphics,
        });
    }
    #[cfg(feature = "json-import")]
    validate(&serde_json::to_value(&out)?)?;
    Ok(Arranged {
        presentation: out,
        warnings,
    })
}

#[cfg(feature = "presentation")]
fn generated_graphic(
    id: String,
    name: String,
    callout: crate::presentation::Callout,
    placed: crate::presentation::placement::Placed,
) -> (Graphic, Plane) {
    let mut g = Graphic::new(Source::Generated, name);
    g.id = Some(id);
    layout::generated(&mut g, &callout, &placed);
    let plane = Plane::generated(&g, &placed);
    g.plane_id = Some(plane.id.clone());
    let local = callout.polylines();
    // Linear placement prefixes two witness and eight dimension/arrow lines;
    // feature placement appends scope rings and its leader instead.
    let prefix = placed.lines.len() == local.len() + 10;
    let mut roles = Vec::new();
    if prefix {
        roles.extend([PolylineRole::Extension; 2]);
        roles.extend([PolylineRole::Dimension; 8]);
    }
    roles.extend((0..callout.strokes.len()).map(|i| {
        if i < callout.frame_strokes {
            PolylineRole::Frame
        } else if callout.text_symbols {
            PolylineRole::Text
        } else {
            PolylineRole::Symbol
        }
    }));
    roles.extend(vec![
        if callout.text_symbols {
            PolylineRole::Text
        } else {
            PolylineRole::Symbol
        };
        callout.arcs.len()
    ]);
    roles.extend(vec![
        PolylineRole::Text;
        local.len() - callout.strokes.len() - callout.arcs.len()
    ]);
    if !prefix {
        roles.extend(vec![
            PolylineRole::Symbol;
            placed.lines.len().saturating_sub(local.len() + 1)
        ]);
        if placed.lines.len() > local.len() {
            roles.push(PolylineRole::Leader);
        }
    }
    g.polyline_roles = Some(roles);
    g.polylines = placed.lines;
    g.text = callout.cells;
    (g, plane)
}

pub(crate) fn id_set(semantic: &Semantic) -> Result<Vec<String>> {
    let mut ids: Vec<_> = semantic.ids.values().flatten().cloned().collect();
    let encoded = super::to_value(semantic)?;
    for table in ["length", "angle", "density", "other"] {
        ids.extend(
            encoded["units"][table]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|unit| unit["id"].as_str().map(str::to_string)),
        );
    }
    ids.sort();
    Ok(ids)
}
/// Refuse stale presentation links before use.
pub fn validate_links(presentation: &Presentation, semantic: &Semantic) -> Result<()> {
    if presentation.semantic_ids != id_set(semantic)? {
        return Err(Error(
            "presentation belongs to a different PMI id set".into(),
        ));
    }
    if presentation
        .items
        .keys()
        .any(|id| !presentation.semantic_ids.contains(id))
    {
        return Err(Error("presentation contains an unknown semantic id".into()));
    }
    Ok(())
}
