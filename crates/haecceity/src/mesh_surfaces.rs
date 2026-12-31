//! Pre-recognition conversion of clean triangle meshes (STL or faceted B-reps) into analytic
//! B-rep faces (planes, cylinders, cones) with exact topological loops, edges and vertices.
//!
//! The algorithm runs in O(T log T) time in the triangle count T:
//! 1. Origin-rebased 8-cell nearest-octant vertex welding and half-edge manifold adjacency.
//! 2. Sharp-crease segmentation into smooth patches, with whole-patch analytic fitting (plane,
//!    cylinder, cone) and strip-chain curved-first composite sub-segmentation for tangent
//!    transitions (obround slots, corner fillets, radiused pockets, tangent bosses) or shallow
//!    creases.
//! 3. Boundary chain extraction between adjacent fitted patches, Gauss-Newton corner vertex
//!    snapping onto exact surface intersections, analytic edge curve construction (lines,
//!    circles, ellipses, coaxial cone-cone circles, NURBS fallback), seam-edge assembly for
//!    closed cylinders/cones, apex `VERTEX_LOOP` closure for pointed cones, interior void-shell
//!    attachment onto enclosing exterior solids, and geometric validity verification.
//!
//! Meshes that are open, non-manifold, or contain freeform surfaces that cannot be cleanly
//! represented as analytic faces are refused gracefully (`MeshConversion::converted == false`)
//! rather than feeding thousands of raw triangular faces into B-rep recognition.

// Small dense matrix operations read clearest by index.
#![allow(clippy::needless_range_loop)]

use std::collections::{BTreeMap, HashMap};
use std::f64::consts::{PI, TAU};
use std::fmt;

use crate::brep::{Edge, Face, Loop, Part, Solid};
use crate::geom::{self, Bounds, Curve, Frame, Surface, V3};
use crate::nurbs::NurbsCurve;
use crate::sampling::sample_edge;

/// Default maximum triangle count accepted by [`read_stl`].
pub const DEFAULT_MAX_TRIANGLES: usize = 5_000_000;

/// Failure reading binary or ASCII STL bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum StlError {
    /// Input is too short to be a valid STL file.
    TooShort,
    /// Binary STL length does not match its declared triangle count.
    Truncated { expected: usize, actual: usize },
    /// Triangle count exceeds the configured limit.
    TooManyTriangles { count: usize, limit: usize },
    /// STL contains zero triangles.
    Empty,
    /// A vertex coordinate is NaN or infinite.
    InvalidCoordinate,
    /// ASCII STL syntax is malformed.
    InvalidAscii(String),
}

impl fmt::Display for StlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooShort => write!(f, "STL input is too short"),
            Self::Truncated { expected, actual } => write!(
                f,
                "binary STL length mismatch: expected {expected} bytes, got {actual}"
            ),
            Self::TooManyTriangles { count, limit } => write!(
                f,
                "STL has {count} triangles, exceeding the maximum limit of {limit}"
            ),
            Self::Empty => write!(f, "STL contains no triangles"),
            Self::InvalidCoordinate => write!(f, "STL contains non-finite vertex coordinates"),
            Self::InvalidAscii(msg) => write!(f, "invalid ASCII STL: {msg}"),
        }
    }
}

impl std::error::Error for StlError {}

/// Outcome of converting a triangle mesh into analytic B-rep faces.
#[derive(Debug)]
#[non_exhaustive]
pub struct MeshConversion {
    /// The analytic part. Its faces have numbers of their own, not those of the input: see
    /// [`Self::sources`]. Solids that couldn't be converted are not in it ([`Self::left_out`]);
    /// empty when nothing is left.
    pub part: Part,
    /// Whether at least one mesh solid was converted.
    pub converted: bool,
    /// For each face of `part`, whether it was fitted to triangles (`false`: an exact face of the
    /// input, unchanged).
    pub estimated: Vec<bool>,
    /// For each face of `part`, what it came from: numbers of input triangles, or of the input
    /// part's faces, ascending.
    pub sources: Vec<Vec<usize>>,
    /// The solids of the input part that are meshes and couldn't be converted. `warnings` has the
    /// reason for each.
    pub left_out: Vec<usize>,
    /// Total non-degenerate input triangles processed.
    pub triangle_count: usize,
    /// Triangles assigned to an analytic plane, cylinder or cone.
    pub classified_triangles: usize,
    /// Triangles that could not be fitted to an analytic surface.
    pub unclassified_triangles: usize,
    /// Fitted planar face count in `part`.
    pub plane_count: usize,
    /// Fitted cylindrical face count in `part`.
    pub cylinder_count: usize,
    /// Fitted conical face count in `part`.
    pub cone_count: usize,
    /// Diagnostic warnings (including refusal reason when `converted` is `false`).
    pub warnings: Vec<String>,
}

impl MeshConversion {
    fn refused(
        triangle_count: usize,
        classified_triangles: usize,
        unclassified_triangles: usize,
        warning: impl Into<String>,
    ) -> Self {
        Self {
            part: Part::new(Vec::new(), Vec::new(), Vec::new()),
            converted: false,
            estimated: Vec::new(),
            sources: Vec::new(),
            left_out: Vec::new(),
            triangle_count,
            classified_triangles,
            unclassified_triangles,
            plane_count: 0,
            cylinder_count: 0,
            cone_count: 0,
            warnings: vec![warning.into()],
        }
    }
}

/// Parse binary or ASCII STL bytes using [`DEFAULT_MAX_TRIANGLES`].
pub fn read_stl(bytes: &[u8]) -> Result<Vec<[V3; 3]>, StlError> {
    read_stl_with_limit(bytes, DEFAULT_MAX_TRIANGLES)
}

/// Parse binary or ASCII STL bytes, enforcing a maximum triangle count.
pub fn read_stl_with_limit(bytes: &[u8], max_triangles: usize) -> Result<Vec<[V3; 3]>, StlError> {
    if bytes.len() < 15 {
        return Err(StlError::TooShort);
    }
    if looks_like_ascii_stl(bytes) {
        read_ascii_stl(bytes, max_triangles)
    } else {
        read_binary_stl(bytes, max_triangles)
    }
}

fn looks_like_ascii_stl(bytes: &[u8]) -> bool {
    let trimmed = bytes
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .map_or(&[][..], |i| &bytes[i..]);
    let starts_solid = trimmed.len() >= 5
        && trimmed[..5].eq_ignore_ascii_case(b"solid")
        && (trimmed.len() == 5 || trimmed[5].is_ascii_whitespace());
    if !starts_solid {
        return false;
    }
    let binary_exact = if let Some(count_bytes) = bytes.get(80..84) {
        let count = u32::from_le_bytes([
            count_bytes[0],
            count_bytes[1],
            count_bytes[2],
            count_bytes[3],
        ]) as usize;
        count
            .checked_mul(50)
            .and_then(|n| n.checked_add(84))
            .is_some_and(|expected| expected == bytes.len())
    } else {
        false
    };
    if !binary_exact {
        return true;
    }
    let sample = &bytes[..bytes.len().min(4096)];
    if sample.contains(&0) {
        return false;
    }
    std::str::from_utf8(sample).is_ok_and(|s| {
        let lower = s.to_ascii_lowercase();
        lower.contains("facet") && lower.contains("vertex")
    })
}

fn read_binary_stl(bytes: &[u8], max_triangles: usize) -> Result<Vec<[V3; 3]>, StlError> {
    let Some(count_bytes) = bytes.get(80..84) else {
        return Err(StlError::TooShort);
    };
    let count = u32::from_le_bytes([
        count_bytes[0],
        count_bytes[1],
        count_bytes[2],
        count_bytes[3],
    ]) as usize;
    if count == 0 {
        return Err(StlError::Empty);
    }
    if count > max_triangles {
        return Err(StlError::TooManyTriangles {
            count,
            limit: max_triangles,
        });
    }
    let expected = count
        .checked_mul(50)
        .and_then(|n| n.checked_add(84))
        .ok_or(StlError::TooManyTriangles {
            count,
            limit: max_triangles,
        })?;
    if bytes.len() != expected {
        return Err(StlError::Truncated {
            expected,
            actual: bytes.len(),
        });
    }
    let mut tris = Vec::with_capacity(count);
    let body = &bytes[84..];
    for chunk in body.as_chunks::<50>().0 {
        let mut tri = [[0.0; 3]; 3];
        for (vi, v) in tri.iter_mut().enumerate() {
            let base = 12 + vi * 12;
            for (ci, coord) in v.iter_mut().enumerate() {
                let off = base + ci * 4;
                let val = f32::from_le_bytes([
                    chunk[off],
                    chunk[off + 1],
                    chunk[off + 2],
                    chunk[off + 3],
                ]) as f64;
                if !val.is_finite() {
                    return Err(StlError::InvalidCoordinate);
                }
                *coord = val;
            }
        }
        tris.push(tri);
    }
    Ok(tris)
}

fn read_ascii_stl(bytes: &[u8], max_triangles: usize) -> Result<Vec<[V3; 3]>, StlError> {
    // The solid's name can be in any encoding.
    let text = String::from_utf8_lossy(bytes);
    let mut tris = Vec::new();
    let mut in_solid = false;
    let mut in_facet = false;
    let mut in_loop = false;
    let mut verts: [V3; 3] = [[0.0; 3]; 3];
    let mut vert_count = 0usize;

    for (line_no, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_ascii_whitespace();
        let Some(head) = parts.next() else {
            continue;
        };
        if head.eq_ignore_ascii_case("solid") {
            in_solid = true;
        } else if head.eq_ignore_ascii_case("endsolid") {
            if in_facet || in_loop {
                return Err(StlError::InvalidAscii(format!(
                    "line {}: unexpected endsolid inside facet",
                    line_no + 1
                )));
            }
            in_solid = false;
        } else if head.eq_ignore_ascii_case("facet") {
            if !in_solid {
                return Err(StlError::InvalidAscii(format!(
                    "line {}: facet outside solid",
                    line_no + 1
                )));
            }
            in_facet = true;
            vert_count = 0;
        } else if head.eq_ignore_ascii_case("outer") {
            if !in_facet {
                return Err(StlError::InvalidAscii(format!(
                    "line {}: outer loop outside facet",
                    line_no + 1
                )));
            }
            in_loop = true;
            vert_count = 0;
        } else if head.eq_ignore_ascii_case("vertex") {
            if !in_loop {
                return Err(StlError::InvalidAscii(format!(
                    "line {}: vertex outside loop",
                    line_no + 1
                )));
            }
            if vert_count >= 3 {
                return Err(StlError::InvalidAscii(format!(
                    "line {}: facet has more than 3 vertices",
                    line_no + 1
                )));
            }
            let parse_coord = |tok: Option<&str>| -> Result<f64, StlError> {
                let s = tok.ok_or_else(|| {
                    StlError::InvalidAscii(format!(
                        "line {}: missing vertex coordinate",
                        line_no + 1
                    ))
                })?;
                let v = s.parse::<f64>().map_err(|_| {
                    StlError::InvalidAscii(format!("line {}: invalid number {s:?}", line_no + 1))
                })?;
                if !v.is_finite() {
                    return Err(StlError::InvalidCoordinate);
                }
                Ok(v)
            };
            let x = parse_coord(parts.next())?;
            let y = parse_coord(parts.next())?;
            let z = parse_coord(parts.next())?;
            verts[vert_count] = [x, y, z];
            vert_count += 1;
        } else if head.eq_ignore_ascii_case("endloop") {
            if !in_loop || vert_count != 3 {
                return Err(StlError::InvalidAscii(format!(
                    "line {}: loop ended with {vert_count} vertices (expected 3)",
                    line_no + 1
                )));
            }
            in_loop = false;
        } else if head.eq_ignore_ascii_case("endfacet") {
            if !in_facet || in_loop || vert_count != 3 {
                return Err(StlError::InvalidAscii(format!(
                    "line {}: malformed endfacet",
                    line_no + 1
                )));
            }
            if tris.len() >= max_triangles {
                return Err(StlError::TooManyTriangles {
                    count: tris.len() + 1,
                    limit: max_triangles,
                });
            }
            tris.push(verts);
            in_facet = false;
            vert_count = 0;
        } else {
            return Err(StlError::InvalidAscii(format!(
                "line {}: unexpected token {head:?}",
                line_no + 1
            )));
        }
    }
    if in_facet || in_loop {
        return Err(StlError::InvalidAscii("unterminated facet".into()));
    }
    if tris.is_empty() {
        return Err(StlError::Empty);
    }
    Ok(tris)
}

/// Parse STL bytes and convert the triangle mesh into analytic B-rep faces.
pub fn stl_to_part(bytes: &[u8]) -> Result<MeshConversion, StlError> {
    let tris = read_stl(bytes)?;
    Ok(triangles_to_part(&tris))
}

fn is_faceted_solid_group(part: &Part, group: &[usize]) -> bool {
    if group.len() < 12 {
        return false;
    }
    let all_planar_tris = group.iter().all(|&f| {
        let Some(face) = part.faces.get(f) else {
            return false;
        };
        matches!(face.surface, Surface::Plane { .. })
            && face.loops.len() == 1
            && face.loops[0].edges.len() == 3
            && face.loops[0].edges.iter().all(|&(e, _)| {
                part.edges
                    .get(e)
                    .is_some_and(|ed| matches!(ed.curve, Curve::Line { .. }))
            })
    });
    if !all_planar_tris {
        return false;
    }
    let cos_coplanar = 0.5_f64.to_radians().cos();
    let cos_smooth = 30.0_f64.to_radians().cos();
    let mut coplanar_faces = 0usize;
    let mut smooth_faces = 0usize;
    let edge_faces = part.edge_faces();
    for &f in group {
        let Some(nf) = part.face_normal(f, 0.0, 0.0) else {
            continue;
        };
        let mut has_coplanar = false;
        let mut has_smooth = false;
        for &(e, _) in &part.faces[f].loops[0].edges {
            for &other in &edge_faces[e] {
                if other == f {
                    continue;
                }
                if let Some(no) = part.face_normal(other, 0.0, 0.0) {
                    let d = geom::dot(nf, no);
                    if d >= cos_coplanar {
                        has_coplanar = true;
                    } else if d >= cos_smooth {
                        has_smooth = true;
                    }
                }
            }
        }
        if has_coplanar {
            coplanar_faces += 1;
        }
        if has_smooth {
            smooth_faces += 1;
        }
    }
    if coplanar_faces == 0 {
        // Guard against exact planar polyhedra (e.g. a 24-face crystal with a few shallow edges):
        // without coplanar triangulated faces, require >= 32 triangles with at least half on
        // smooth curved bands.
        group.len() >= 32 && smooth_faces * 2 >= group.len()
    } else {
        group.len() >= 24 || (group.len() >= 12 && coplanar_faces * 2 >= group.len())
    }
}

/// Detect whether *part* contains at least one faceted triangle-mesh solid (e.g. a STEP file
/// exported from an STL solid, or a multi-solid assembly containing an imported STL solid).
///
/// Exact planar polyhedra with few faces (tetrahedra, pyramids, octahedra, icosahedra, faceted
/// crystals without coplanar triangles) and purely analytic STEP B-reps return `false`.
pub fn is_faceted_mesh_part(part: &Part) -> bool {
    if part.faces.len() < 12 {
        return false;
    }
    if part.solids.is_empty() {
        let all: Vec<usize> = (0..part.faces.len()).collect();
        return is_faceted_solid_group(part, &all);
    }
    part.solids
        .iter()
        .any(|s| is_faceted_solid_group(part, &s.faces))
}

/// Extract outward-oriented triangles from the listed faces of a faceted [`Part`].
fn extract_group_triangles(part: &Part, group: &[usize]) -> Option<Vec<[V3; 3]>> {
    let mut tris = Vec::with_capacity(group.len());
    for &fi in group {
        let face = part.faces.get(fi)?;
        if !matches!(face.surface, Surface::Plane { .. }) || face.loops.len() != 1 {
            return None;
        }
        let edges = &face.loops[0].edges;
        if edges.len() != 3 {
            return None;
        }
        let mut pts = [[0.0; 3]; 3];
        for (k, &(e, fwd)) in edges.iter().enumerate() {
            let ed = part.edges.get(e)?;
            pts[k] = if fwd { ed.start } else { ed.end };
        }
        let cross = geom::cross(geom::sub(pts[1], pts[0]), geom::sub(pts[2], pts[0]));
        if let Some(nf) = part.face_normal(fi, 0.0, 0.0)
            && geom::dot(cross, nf) < 0.0
        {
            pts.swap(1, 2);
        }
        tris.push(pts);
    }
    Some(tris)
}

/// Extract outward-oriented triangles from a faceted triangle-mesh [`Part`].
pub fn extract_part_triangles(part: &Part) -> Option<Vec<[V3; 3]>> {
    let all: Vec<usize> = (0..part.faces.len()).collect();
    extract_group_triangles(part, &all)
}

/// Convert the triangle-mesh solids of *part* to analytic surfaces, each by itself; exact solids are
/// taken over as they are. A mesh solid that can't be converted is left out, with a warning
/// ([`MeshConversion::left_out`]). `None` for a part without a mesh solid.
///
/// The result has face numbers of its own: [`MeshConversion::sources`] leads back to *part*'s.
pub fn faceted_part_to_surfaces(part: &Part) -> Option<MeshConversion> {
    if !is_faceted_mesh_part(part) {
        return None;
    }
    if part.solids.is_empty() {
        let tris = extract_part_triangles(part)?;
        return Some(triangles_to_part(&tris));
    }

    let mut all = MeshConversion::refused(0, 0, 0, String::new());
    all.warnings.clear();
    let mut faces: Vec<Face> = Vec::new();
    let mut edges: Vec<Edge> = Vec::new();
    let mut solids: Vec<Solid> = Vec::new();
    let mut voids: Vec<Vec<usize>> = Vec::new();
    let mut next_vid = 0usize;
    let mut unresolved = (Vec::new(), Vec::new());
    for (si, solid) in part.solids.iter().enumerate() {
        if !is_faceted_solid_group(part, &solid.faces) {
            let (bad_faces, bad_edges) = append_exact_solid(
                part,
                si,
                &mut faces,
                &mut edges,
                &mut solids,
                &mut voids,
                &mut next_vid,
            );
            unresolved.0.extend(bad_faces);
            unresolved.1.extend(bad_edges);
            all.estimated.resize(faces.len(), false);
            all.sources.extend(solid.faces.iter().map(|&f| vec![f]));
            continue;
        }
        let tris = extract_group_triangles(part, &solid.faces)?;
        let conv = triangles_to_part(&tris);
        all.triangle_count += conv.triangle_count;
        all.classified_triangles += conv.classified_triangles;
        all.unclassified_triangles += conv.unclassified_triangles;
        let named = conv.warnings.iter().map(|w| format!("solid {si}: {w}"));
        all.warnings.extend(named);
        if !conv.converted {
            all.left_out.push(si);
            continue;
        }
        all.converted = true;
        all.plane_count += conv.plane_count;
        all.cylinder_count += conv.cylinder_count;
        all.cone_count += conv.cone_count;
        append_part_solids(
            &conv.part,
            &mut faces,
            &mut edges,
            &mut solids,
            &mut voids,
            &mut next_vid,
        );
        all.estimated.resize(faces.len(), true);
        // In the order the faces were taken over: solid by solid.
        for &f in conv.part.solids.iter().flat_map(|s| &s.faces) {
            let from = conv.sources[f].iter().map(|&t| solid.faces[t]);
            let mut from: Vec<usize> = from.collect();
            from.sort_unstable();
            all.sources.push(from);
        }
    }
    let loose = part.faces.iter().filter(|f| f.solid.is_none()).count();
    if loose > 0 {
        all.warnings
            .push(format!("{loose} face(s) of no solid were left out"));
    }
    let mut merged = Part::new(faces, edges, solids).with_unresolved(unresolved.0, unresolved.1);
    if let Some(units) = part.file_units() {
        let uncertainty = part.file_uncertainty();
        merged =
            merged.with_file_pcurves(Default::default(), Default::default(), units, uncertainty);
    }
    if voids.iter().any(|v| !v.is_empty()) {
        merged = merged.with_declared_voids(voids);
    }
    all.part = merged;
    Some(all)
}

fn append_part_solids(
    src: &Part,
    dst_faces: &mut Vec<Face>,
    dst_edges: &mut Vec<Edge>,
    dst_solids: &mut Vec<Solid>,
    dst_voids: &mut Vec<Vec<usize>>,
    next_vid: &mut usize,
) {
    let edge_base = dst_edges.len();
    let mut vid_map: HashMap<usize, usize> = HashMap::new();
    let mut map_v = |old_v: usize| -> usize {
        *vid_map.entry(old_v).or_insert_with(|| {
            let id = *next_vid;
            *next_vid += 1;
            id
        })
    };
    for ed in &src.edges {
        let mut cloned = ed.clone();
        cloned.vertices = (map_v(ed.vertices.0), map_v(ed.vertices.1));
        dst_edges.push(cloned);
    }
    for (si, solid) in src.solids.iter().enumerate() {
        let new_solid_idx = dst_solids.len();
        let mut new_faces = Vec::with_capacity(solid.faces.len());
        for &old_fi in &solid.faces {
            let mut face = src.faces[old_fi].clone();
            face.solid = Some(new_solid_idx);
            for lp in &mut face.loops {
                for (e, _) in &mut lp.edges {
                    *e += edge_base;
                }
            }
            for (e, _) in &mut face.pcurves {
                *e += edge_base;
            }
            let new_fi = dst_faces.len();
            dst_faces.push(face);
            new_faces.push(new_fi);
        }
        let void_counts: Vec<usize> = src
            .declared_void_faces(si)
            .into_iter()
            .map(<[usize]>::len)
            .collect();
        dst_solids.push(Solid::new(new_faces));
        dst_voids.push(void_counts);
    }
}

fn append_exact_solid(
    src: &Part,
    solid_idx: usize,
    dst_faces: &mut Vec<Face>,
    dst_edges: &mut Vec<Edge>,
    dst_solids: &mut Vec<Solid>,
    dst_voids: &mut Vec<Vec<usize>>,
    next_vid: &mut usize,
) -> (Vec<usize>, Vec<usize>) {
    // Its unresolved faces and edges, by their new numbers.
    let mut unresolved = (Vec::new(), Vec::new());
    let solid = &src.solids[solid_idx];
    let new_solid_idx = dst_solids.len();
    let mut edge_map: HashMap<usize, usize> = HashMap::new();
    let mut vid_map: HashMap<usize, usize> = HashMap::new();
    let mut map_v = |old_v: usize| -> usize {
        *vid_map.entry(old_v).or_insert_with(|| {
            let id = *next_vid;
            *next_vid += 1;
            id
        })
    };
    let mut new_faces = Vec::with_capacity(solid.faces.len());
    for &old_fi in &solid.faces {
        let mut face = src.faces[old_fi].clone();
        face.solid = Some(new_solid_idx);
        for lp in &mut face.loops {
            for (e, _) in &mut lp.edges {
                let new_e = *edge_map.entry(*e).or_insert_with(|| {
                    let mut ed = src.edges[*e].clone();
                    ed.vertices = (map_v(ed.vertices.0), map_v(ed.vertices.1));
                    let id = dst_edges.len();
                    dst_edges.push(ed);
                    if src.unresolved_edges().contains(e) {
                        unresolved.1.push(id);
                    }
                    id
                });
                *e = new_e;
            }
        }
        face.pcurves.retain_mut(|(e, _)| {
            if let Some(&ne) = edge_map.get(e) {
                *e = ne;
                true
            } else {
                false
            }
        });
        let new_fi = dst_faces.len();
        dst_faces.push(face);
        if src.unresolved_faces().contains(&old_fi) {
            unresolved.0.push(new_fi);
        }
        new_faces.push(new_fi);
    }
    let void_counts: Vec<usize> = src
        .declared_void_faces(solid_idx)
        .into_iter()
        .map(<[usize]>::len)
        .collect();
    dst_solids.push(Solid::new(new_faces));
    dst_voids.push(void_counts);
    unresolved
}

/// The largest coordinate taken, in mm: beyond it welding has no digits left.
const FURTHEST: f64 = 1e9;
/// The most separate shells taken in one mesh: which lies in which is asked of every pair.
const MAX_SHELLS: usize = 10_000;

/// Convert raw outward-oriented triangles into an analytic B-rep [`Part`].
pub fn triangles_to_part(triangles: &[[V3; 3]]) -> MeshConversion {
    if triangles.len() < 4 {
        return MeshConversion::refused(
            triangles.len(),
            0,
            triangles.len(),
            "triangle mesh has fewer than 4 triangles and cannot form a closed solid",
        );
    }

    // 1. Compute bounding box and check finiteness.
    let mut bounds = Bounds::empty();
    for tri in triangles {
        for &p in tri {
            if !p.iter().all(|c| c.is_finite()) {
                return MeshConversion::refused(
                    triangles.len(),
                    0,
                    triangles.len(),
                    "triangle mesh contains non-finite vertex coordinates",
                );
            }
            bounds.add(p);
        }
    }
    let diag = bounds.diagonal();
    if !diag.is_finite() || diag <= 1e-12 {
        return MeshConversion::refused(
            triangles.len(),
            0,
            triangles.len(),
            "triangle mesh has degenerate zero extent",
        );
    }

    let furthest = bounds.min.iter().chain(&bounds.max).map(|c| c.abs());
    if furthest.fold(0.0, f64::max) > FURTHEST {
        return MeshConversion::refused(
            triangles.len(),
            0,
            triangles.len(),
            "triangle mesh has coordinates further than 1000 km from the origin",
        );
    }

    // 2. Origin-rebased 8-cell nearest-octant O(1) vertex welding (prevents grid-boundary
    //    straddling on rounded ASCII STL or transformed STEP coordinates without i64 overflow).
    let q = (diag * 1e-6).clamp(1e-7, 1e-4);
    let merge_dist = 0.4 * q;
    let merge_dist_sq = merge_dist * merge_dist;
    let mut weld_map: HashMap<[i64; 3], Vec<u32>> = HashMap::with_capacity(triangles.len());
    let mut accum: Vec<(V3, u32)> = Vec::with_capacity(triangles.len() / 2 + 8);
    let mut raw_tris: Vec<[u32; 3]> = Vec::with_capacity(triangles.len());
    // The input triangle each of them is.
    let mut tri_source: Vec<usize> = Vec::with_capacity(triangles.len());
    let min_area = 1e-12 * diag * diag;

    let mut weld = |p: V3| -> u32 {
        let u = [
            (p[0] - bounds.min[0]) / q,
            (p[1] - bounds.min[1]) / q,
            (p[2] - bounds.min[2]) / q,
        ];
        let base = [
            u[0].floor() as i64,
            u[1].floor() as i64,
            u[2].floor() as i64,
        ];
        let alt = [
            if u[0] - (base[0] as f64) < 0.5 {
                base[0] - 1
            } else {
                base[0] + 1
            },
            if u[1] - (base[1] as f64) < 0.5 {
                base[1] - 1
            } else {
                base[1] + 1
            },
            if u[2] - (base[2] as f64) < 0.5 {
                base[2] - 1
            } else {
                base[2] + 1
            },
        ];
        let xs = [base[0], alt[0]];
        let ys = [base[1], alt[1]];
        let zs = [base[2], alt[2]];
        let mut found: Option<u32> = None;
        let mut best_sq = merge_dist_sq;
        for &ix in &xs {
            for &iy in &ys {
                for &iz in &zs {
                    if let Some(bucket) = weld_map.get(&[ix, iy, iz]) {
                        for &id in bucket {
                            let (sum, cnt) = accum[id as usize];
                            let inv = 1.0 / f64::from(cnt);
                            let dx = p[0] - sum[0] * inv;
                            let dy = p[1] - sum[1] * inv;
                            let dz = p[2] - sum[2] * inv;
                            let d2 = dx * dx + dy * dy + dz * dz;
                            if d2 <= best_sq {
                                best_sq = d2;
                                found = Some(id);
                            }
                        }
                    }
                }
            }
        }
        if let Some(id) = found {
            let slot = &mut accum[id as usize];
            slot.0 = geom::add(slot.0, p);
            slot.1 += 1;
            id
        } else {
            let id = accum.len() as u32;
            weld_map.entry(base).or_default().push(id);
            accum.push((p, 1));
            id
        }
    };

    let mut dropped: Vec<[u32; 3]> = Vec::new();
    for (source, tri) in triangles.iter().enumerate() {
        let i0 = weld(tri[0]);
        let i1 = weld(tri[1]);
        let i2 = weld(tri[2]);
        if i0 == i1 || i1 == i2 || i2 == i0 {
            dropped.push([i0, i1, i2]);
            continue;
        }
        let area2 = geom::norm(geom::cross(
            geom::sub(tri[1], tri[0]),
            geom::sub(tri[2], tri[0]),
        ));
        if 0.5 * area2 <= min_area {
            dropped.push([i0, i1, i2]);
            continue;
        }
        raw_tris.push([i0, i1, i2]);
        tri_source.push(source);
    }

    let verts: Vec<V3> = accum
        .into_iter()
        .map(|(sum, cnt)| geom::scale(sum, 1.0 / f64::from(cnt)))
        .collect();

    if raw_tris.len() < 4 {
        return MeshConversion::refused(
            raw_tris.len(),
            0,
            raw_tris.len(),
            "triangle mesh has fewer than 4 non-degenerate triangles",
        );
    }

    // What was dropped and touches nothing that is left was a body, or a speck, of its own.
    let mut used = vec![false; verts.len()];
    raw_tris
        .iter()
        .flatten()
        .for_each(|&v| used[v as usize] = true);
    let lost = dropped
        .iter()
        .filter(|tri| tri.iter().all(|&v| !used[v as usize]))
        .count();

    // 3. Build half-edge manifold adjacency in O(T log T).
    let (mut adj, open_edges, non_manifold_edges) = build_adjacency(&raw_tris);
    if open_edges > 0 || non_manifold_edges > 0 {
        return MeshConversion::refused(
            raw_tris.len(),
            0,
            raw_tris.len(),
            format!(
                "triangle mesh is not a closed manifold solid ({open_edges} open edge(s), \
                 {non_manifold_edges} non-manifold edge(s)); analytic conversion skipped"
            ),
        );
    }

    // 4. Connected components, outward winding repair, and enclosed interior void-shell assignment.
    let components = connected_components(raw_tris.len(), &adj);
    if components.len() > MAX_SHELLS {
        return MeshConversion::refused(
            raw_tris.len(),
            0,
            raw_tris.len(),
            format!(
                "triangle mesh has {} separate shells, more than {MAX_SHELLS}",
                components.len()
            ),
        );
    }
    let mut warnings = Vec::new();
    if lost > 0 {
        warnings.push(format!(
            "{lost} triangle(s) of something far smaller than the rest of the mesh were left out"
        ));
    }
    let mut flipped_any = false;

    let mut comp_boxes: Vec<Bounds> = Vec::with_capacity(components.len());
    let mut comp_vol6: Vec<f64> = Vec::with_capacity(components.len());
    for comp in &components {
        let mut b = Bounds::empty();
        for &t in comp {
            for &v in &raw_tris[t] {
                b.add(verts[v as usize]);
            }
        }
        comp_boxes.push(b);
        comp_vol6.push(signed_volume6(comp, &raw_tris, &verts, bounds.min));
    }

    // Which shells each lies in. One in none is a solid and looks outward; one directly in a solid is
    // a void of it, one directly in a void a solid again. A solid that is inside out has its whole
    // nest turned. Two that look the same way, one directly in the other, are neither.
    let mut around: Vec<Vec<usize>> = vec![Vec::new(); components.len()];
    for ci in 0..components.len() {
        // Some of its places all round: a body that only touches another, or stands in a fitting hole,
        // has one or the other outside.
        let some = components[ci].iter().step_by(1 + components[ci].len() / 24);
        let places: Vec<V3> = some
            .map(|&t| {
                let [a, b, c] = raw_tris[t].map(|i| verts[i as usize]);
                geom::scale(geom::add(geom::add(a, b), c), 1.0 / 3.0)
            })
            .collect();
        for oj in 0..components.len() {
            if oj != ci
                && comp_vol6[oj].abs() > comp_vol6[ci].abs()
                && comp_boxes[oj].contains(comp_boxes[ci].min, 0.0)
                && comp_boxes[oj].contains(comp_boxes[ci].max, 0.0)
                && places
                    .iter()
                    .all(|&p| point_inside_tri_component(p, &components[oj], &raw_tris, &verts))
            {
                around[ci].push(oj);
            }
        }
    }
    let mut void_parent: Vec<Option<usize>> = vec![None; components.len()];
    let as_read: Vec<bool> = comp_vol6.iter().map(|&v| v < 0.0).collect();
    for ci in 0..components.len() {
        let outermost = around[ci].iter().find(|&&oj| around[oj].is_empty());
        let turned = as_read[*outermost.unwrap_or(&ci)];
        let is_void = around[ci].len() % 2 == 1;
        if (as_read[ci] != turned) != is_void {
            return MeshConversion::refused(
                raw_tris.len(),
                0,
                raw_tris.len(),
                "one shell of the triangle mesh lies inside another and both look the same way, \
                 so it is neither a solid beside it nor a void in it",
            );
        }
        if turned {
            flip_component(&components[ci], &mut raw_tris, &mut adj);
            comp_vol6[ci] = -comp_vol6[ci];
            flipped_any = true;
        }
        if is_void {
            void_parent[ci] = around[ci]
                .iter()
                .copied()
                .min_by(|&x, &y| comp_vol6[x].abs().total_cmp(&comp_vol6[y].abs()));
        }
    }
    if flipped_any {
        warnings.push("triangle mesh winding was inverted and repaired outward".into());
    }

    // Precompute per-triangle geometry.
    let n_tris = raw_tris.len();
    let mut tri_normals = vec![[0.0; 3]; n_tris];
    let mut tri_areas = vec![0.0; n_tris];
    let mut tri_centroids = vec![[0.0; 3]; n_tris];
    let mut tri_sliver = vec![false; n_tris];
    for t in 0..n_tris {
        let [a, b, c] = raw_tris[t].map(|i| verts[i as usize]);
        let ab = geom::sub(b, a);
        let ac = geom::sub(c, a);
        let bc = geom::sub(c, b);
        let cr = geom::cross(ab, ac);
        let area2 = geom::norm(cr);
        tri_areas[t] = 0.5 * area2;
        tri_normals[t] = geom::unit(cr).unwrap_or([0.0, 0.0, 1.0]);
        tri_centroids[t] = geom::scale(geom::add(geom::add(a, b), c), 1.0 / 3.0);
        let max_edge = geom::norm(ab).max(geom::norm(ac)).max(geom::norm(bc));
        let altitude = if max_edge > 0.0 {
            area2 / max_edge
        } else {
            0.0
        };
        tri_sliver[t] = altitude < (diag * 1e-6).clamp(1e-6, 1e-4);
    }

    let mesh_geo = MeshGeo {
        verts: &verts,
        tris: &raw_tris,
        adj: &adj,
        normals: &tri_normals,
        areas: &tri_areas,
        centroids: &tri_centroids,
        sliver: &tri_sliver,
        diag,
    };

    // 5. Segment & fit exterior solids first, then attach enclosed interior void shells onto
    //    their enclosing exterior `Solid` (recording `declared_voids` so `InteriorVoid` and
    //    `BREP_WITH_VOIDS` work seamlessly).
    let mut all_faces: Vec<Face> = Vec::new();
    let mut all_edges: Vec<Edge> = Vec::new();
    let mut all_solids: Vec<Solid> = Vec::new();
    let mut declared_voids: Vec<Vec<usize>> = Vec::new();
    let mut sources: Vec<Vec<usize>> = Vec::new();
    let (mut coarse_faces, mut coarsest) = (0usize, 0.0_f64);
    let mut comp_to_solid: Vec<Option<usize>> = vec![None; components.len()];
    let mut next_vertex_id = 0usize;
    let mut total_classified = 0usize;
    let mut total_unclassified = 0usize;
    let mut plane_count = 0usize;
    let mut cylinder_count = 0usize;
    let mut cone_count = 0usize;

    // Exterior components first, then void components.
    let mut comp_order: Vec<usize> = (0..components.len())
        .filter(|&ci| void_parent[ci].is_none())
        .collect();
    comp_order.extend((0..components.len()).filter(|&ci| void_parent[ci].is_some()));

    // Shared by all components, which have no triangle in common.
    let mut smooth_id = vec![usize::MAX; n_tris];
    let mut tri_patch = vec![usize::MAX; n_tris];
    // For each solid the volume it must have, and how much of that is a guess.
    let mut expected: Vec<(f64, f64)> = Vec::new();
    for ci in comp_order {
        let comp = &components[ci];
        let seg = segment_and_fit_component(&mesh_geo, comp, &mut smooth_id, &mut tri_patch);
        total_classified += seg.classified_tris;
        total_unclassified += seg.unclassified_tris;
        if seg.unclassified_tris > 0 || seg.patches.is_empty() {
            let pct = 100.0 * seg.unclassified_tris as f64 / comp.len().max(1) as f64;
            return MeshConversion::refused(
                n_tris,
                total_classified,
                total_unclassified,
                format!(
                    "triangle mesh contains freeform or unrecognised facets that could not be \
                     converted to analytic surfaces ({} of {} triangles, {:.1}% unclassified)",
                    seg.unclassified_tris,
                    comp.len(),
                    pct
                ),
            );
        }
        let target_solid_idx = match void_parent[ci] {
            Some(parent_ci) => match comp_to_solid[parent_ci] {
                Some(si) => si,
                None => all_solids.len(),
            },
            None => all_solids.len(),
        };
        let Some((faces_added, planes, cyls, cones)) = build_solid_brep(
            &mesh_geo,
            comp,
            &seg,
            target_solid_idx,
            &mut all_faces,
            &mut all_edges,
            &mut next_vertex_id,
        ) else {
            return MeshConversion::refused(
                n_tris,
                total_classified,
                total_unclassified,
                "triangle mesh patches could not be assembled into a closed analytic B-rep solid",
            );
        };
        let (volume, unsure) = expected_volume(&mesh_geo, comp_vol6[ci] / 6.0, &seg.patches);
        for patch in &seg.patches {
            let mut from: Vec<usize> = patch.tris.iter().map(|&t| tri_source[t]).collect();
            from.sort_unstable();
            sources.push(from);
            let step = facet_step(&mesh_geo, seg.tri_patch, patch);
            if step > COARSE_FACETS
                || (step > 0.0
                    && round_facets(&mesh_geo, &patch.tris, &patch.surface).len() < FEW_FACETS)
            {
                coarse_faces += 1;
                coarsest = coarsest.max(step);
            }
        }
        if void_parent[ci].is_some() && target_solid_idx < all_solids.len() {
            let void_face_count = faces_added.len();
            all_solids[target_solid_idx].faces.extend(faces_added);
            declared_voids[target_solid_idx].push(void_face_count);
            expected[target_solid_idx].0 += volume;
            expected[target_solid_idx].1 += unsure;
        } else {
            comp_to_solid[ci] = Some(all_solids.len());
            all_solids.push(Solid::new(faces_added));
            declared_voids.push(Vec::new());
            expected.push((volume, unsure));
        }
        plane_count += planes;
        cylinder_count += cyls;
        cone_count += cones;
    }

    let mut part = Part::new(all_faces, all_edges, all_solids);
    if declared_voids.iter().any(|v| !v.is_empty()) {
        part = part.with_declared_voids(declared_voids);
    }
    let all_valid = !part.solids.is_empty()
        && (0..part.solids.len()).all(|s| part.solid_is_geometrically_valid(s));
    if !all_valid {
        return MeshConversion::refused(
            n_tris,
            total_classified,
            total_unclassified,
            "reconstructed analytic surfaces did not form a geometrically valid solid; \
             recognition skipped to avoid false features",
        );
    }

    for (s, &(volume, unsure)) in expected.iter().enumerate() {
        let found = part.solid_mass(s).map(|(v, _)| v);
        if !found.is_some_and(|v| (v - volume).abs() <= unsure) {
            return MeshConversion::refused(
                n_tris,
                total_classified,
                total_unclassified,
                "reconstructed analytic solid does not have the volume of the triangle mesh; \
                 recognition skipped to avoid false features",
            );
        }
    }

    if coarse_faces > 0 {
        warnings.push(format!(
            "{coarse_faces} round face(s) are made of few facets, up to {coarsest:.0} degrees apart, \
             so each could be a true polygon instead; the sizes are those through its corners"
        ));
    }
    MeshConversion {
        estimated: vec![true; part.faces.len()],
        sources,
        left_out: Vec::new(),
        part,
        converted: true,
        triangle_count: n_tris,
        classified_triangles: total_classified,
        unclassified_triangles: total_unclassified,
        plane_count,
        cylinder_count,
        cone_count,
        warnings,
    }
}

/// Odd-parity Möller-Trumbore ray test against a closed triangulated shell component.
fn point_inside_tri_component(p: V3, comp: &[usize], tris: &[[u32; 3]], verts: &[V3]) -> bool {
    let dir = geom::unit([1.0, 0.371_928_3, 0.271_828_1]).unwrap_or([1.0, 0.0, 0.0]);
    let mut hits = 0usize;
    for &t in comp {
        let [v0, v1, v2] = tris[t].map(|i| verts[i as usize]);
        let e1 = geom::sub(v1, v0);
        let e2 = geom::sub(v2, v0);
        let h = geom::cross(dir, e2);
        let a = geom::dot(e1, h);
        if a.abs() < 1e-14 {
            continue;
        }
        let f = 1.0 / a;
        let s = geom::sub(p, v0);
        let u = f * geom::dot(s, h);
        if !(0.0..=1.0).contains(&u) {
            continue;
        }
        let q = geom::cross(s, e1);
        let v = f * geom::dot(dir, q);
        if v < 0.0 || u + v > 1.0 {
            continue;
        }
        let dist_t = f * geom::dot(e2, q);
        if dist_t > 1e-9 {
            hits += 1;
        }
    }
    hits % 2 == 1
}

struct MeshGeo<'a> {
    verts: &'a [V3],
    tris: &'a [[u32; 3]],
    adj: &'a [[Option<usize>; 3]],
    normals: &'a [V3],
    areas: &'a [f64],
    centroids: &'a [V3],
    sliver: &'a [bool],
    diag: f64,
}

fn build_adjacency(tris: &[[u32; 3]]) -> (Vec<[Option<usize>; 3]>, usize, usize) {
    #[derive(Clone, Copy)]
    struct HalfEdge {
        key: (u32, u32),
        u: u32,
        v: u32,
        tri: u32,
        local: u8,
    }
    let mut hes = Vec::with_capacity(tris.len() * 3);
    for (ti, &[a, b, c]) in tris.iter().enumerate() {
        let edges = [(a, b, 0u8), (b, c, 1u8), (c, a, 2u8)];
        for (u, v, local) in edges {
            hes.push(HalfEdge {
                key: if u < v { (u, v) } else { (v, u) },
                u,
                v,
                tri: ti as u32,
                local,
            });
        }
    }
    hes.sort_unstable_by_key(|h| h.key);

    let mut adj = vec![[None; 3]; tris.len()];
    let mut open_edges = 0usize;
    let mut non_manifold_edges = 0usize;

    let mut i = 0;
    while i < hes.len() {
        let key = hes[i].key;
        let mut j = i + 1;
        while j < hes.len() && hes[j].key == key {
            j += 1;
        }
        let count = j - i;
        if count == 2 {
            let a = hes[i];
            let b = hes[i + 1];
            if a.u == b.v && a.v == b.u && a.tri != b.tri {
                adj[a.tri as usize][a.local as usize] = Some(b.tri as usize);
                adj[b.tri as usize][b.local as usize] = Some(a.tri as usize);
            } else {
                non_manifold_edges += 1;
            }
        } else if count == 1 {
            open_edges += 1;
        } else {
            non_manifold_edges += 1;
        }
        i = j;
    }

    (adj, open_edges, non_manifold_edges)
}

fn connected_components(n_tris: usize, adj: &[[Option<usize>; 3]]) -> Vec<Vec<usize>> {
    let mut visited = vec![false; n_tris];
    let mut comps = Vec::new();
    let mut stack = Vec::new();
    for start in 0..n_tris {
        if visited[start] {
            continue;
        }
        visited[start] = true;
        stack.push(start);
        let mut comp = Vec::new();
        while let Some(t) = stack.pop() {
            comp.push(t);
            for nb in adj[t].into_iter().flatten() {
                if !visited[nb] {
                    visited[nb] = true;
                    stack.push(nb);
                }
            }
        }
        comps.push(comp);
    }
    comps
}

fn signed_volume6(comp: &[usize], tris: &[[u32; 3]], verts: &[V3], from: V3) -> f64 {
    let mut vol6 = 0.0;
    for &t in comp {
        let [a, b, c] = tris[t].map(|i| geom::sub(verts[i as usize], from));
        vol6 += geom::dot(a, geom::cross(b, c));
    }
    vol6
}

fn flip_component(comp: &[usize], tris: &mut [[u32; 3]], adj: &mut [[Option<usize>; 3]]) {
    for &t in comp {
        tris[t].swap(1, 2);
        adj[t].swap(0, 2);
    }
}

#[derive(Clone, Debug)]
enum FittedSurface {
    Plane {
        frame: Frame,
    },
    Cylinder {
        frame: Frame,
        radius: f64,
        reversed: bool,
        /// The usual width of its facets round the axis, in radians.
        facet: f64,
    },
    Cone {
        frame: Frame,
        radius: f64,
        semi_angle: f64,
        reversed: bool,
        /// As for a cylinder.
        facet: f64,
    },
}

impl FittedSurface {
    fn to_surface(&self) -> Surface {
        match *self {
            Self::Plane { frame } => Surface::Plane { frame },
            Self::Cylinder { frame, radius, .. } => Surface::Cylinder { frame, radius },
            Self::Cone {
                frame,
                radius,
                semi_angle,
                ..
            } => Surface::Cone {
                frame,
                radius,
                semi_angle,
            },
        }
    }

    fn reversed(&self) -> bool {
        match *self {
            Self::Plane { .. } => false,
            Self::Cylinder { reversed, .. } | Self::Cone { reversed, .. } => reversed,
        }
    }
}

struct Patch {
    surface: FittedSurface,
    tris: Vec<usize>,
}

struct ComponentSeg<'a> {
    patches: Vec<Patch>,
    /// The patch each triangle of the mesh is in; `usize::MAX` for one in none.
    tri_patch: &'a [usize],
    classified_tris: usize,
    unclassified_tris: usize,
}

/// *smooth_id* and *tri_patch* are by triangle of the whole mesh, unset (`usize::MAX`) for *comp*'s;
/// *tri_patch* gets the index of the patch each is in.
fn segment_and_fit_component<'a>(
    geo: &MeshGeo<'_>,
    comp: &[usize],
    smooth_id: &mut [usize],
    tri_patch: &'a mut [usize],
) -> ComponentSeg<'a> {
    let plane_tol = (geo.diag * 2e-5).max(1e-5);
    let cos_crease = 35.0_f64.to_radians().cos();

    // Mark component membership and segment at sharp creases (> 35 deg).
    let mut smooth_patches: Vec<Vec<usize>> = Vec::new();
    let mut stack = Vec::new();

    for &start in comp {
        if smooth_id[start] != usize::MAX {
            continue;
        }
        let pid = smooth_patches.len();
        smooth_id[start] = pid;
        stack.push(start);
        let mut group = Vec::new();
        while let Some(t) = stack.pop() {
            group.push(t);
            for nb in geo.adj[t].into_iter().flatten() {
                if smooth_id[nb] != usize::MAX {
                    continue;
                }
                if is_smooth_pair(geo, t, nb, cos_crease, plane_tol) {
                    smooth_id[nb] = pid;
                    stack.push(nb);
                }
            }
        }
        smooth_patches.push(group);
    }

    // Fit each smooth patch; sub-segment composite smooth patches if whole-patch fitting fails.
    let mut patches: Vec<Patch> = Vec::new();
    let mut classified_tris = 0usize;
    let mut unclassified_tris = 0usize;

    for group in smooth_patches {
        if let Some(surface) = fit_whole_patch(geo, &group, plane_tol) {
            let pid = patches.len();
            for &t in &group {
                tri_patch[t] = pid;
            }
            classified_tris += group.len();
            patches.push(Patch {
                surface,
                tris: group,
            });
        } else {
            let (sub_patches, unclass) = sub_segment_composite_patch(geo, &group, plane_tol);
            unclassified_tris += unclass;
            for sp in sub_patches {
                let pid = patches.len();
                for &t in &sp.tris {
                    tri_patch[t] = pid;
                }
                classified_tris += sp.tris.len();
                patches.push(sp);
            }
        }
    }

    if unclassified_tris == 0 && patches.len() > 1 {
        merge_adjacent_identical_patches(geo, &mut patches, tri_patch, plane_tol);
    }

    ComponentSeg {
        patches,
        tri_patch,
        classified_tris,
        unclassified_tris,
    }
}

/// Facets this many degrees apart or more are called coarse: a round face of eighteen or fewer to
/// the turn. CAD programs write such meshes of small holes, and nuts and knobs look alike.
const COARSE_FACETS: f64 = 19.5;

/// Round faces of fewer facets than this are named in the same warning, however fine: a few flats
/// side by side look like them.
const FEW_FACETS: usize = 6;

/// How much wider than usual a facet of a round face may be. Open CASCADE has them twice as wide inside
/// a face as along its edges, and all have narrower ones where the face is cut; one wider still is a
/// flat.
const WIDER: f64 = 2.1;

/// Where round the axis of *frame* the facets *tris* lie in face, and how wide they are, in radians:
/// those that face the same way are one.
fn facet_widths(
    geo: &MeshGeo<'_>,
    tris: &[usize],
    frame: &Frame,
    reversed: bool,
) -> Vec<(f64, f64)> {
    let sense = if reversed { -1.0 } else { 1.0 };
    let mut facing: Vec<(f64, usize)> = tris
        .iter()
        .filter(|&&t| !geo.sliver[t])
        .map(|&t| {
            let n = geom::scale(geo.normals[t], sense);
            let (x, y) = (geom::dot(n, frame.x), geom::dot(n, frame.y));
            (y.atan2(x), t)
        })
        .collect();
    facing.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    // Facets that face the same way but for rounding, by where the first of them faces: a run of
    // slightly turned ones is not one. The last may be the first again, a turn on.
    const SAME: f64 = 2e-3;
    let mut facets: Vec<(f64, Vec<usize>)> = Vec::new();
    for (at, t) in facing {
        match facets.last_mut() {
            Some((first, held)) if at - *first < SAME => held.push(t),
            _ => facets.push((at, vec![t])),
        }
    }
    if facets.len() > 1 && facets[0].0 + TAU - facets[facets.len() - 1].0 < SAME {
        let (_, last) = facets.pop().unwrap_or_default();
        facets[0].1.extend(last);
    }
    // Every corner of a facet lies on one of its two sides, so each of its triangles is as wide as it.
    let width = |(at, held): (f64, Vec<usize>)| {
        let widths = held.into_iter().map(|t| {
            let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
            for v in geo.tris[t] {
                let l = frame.to_local(geo.verts[v as usize]);
                if l[0].hypot(l[1]) > 1e-6 {
                    let off = (l[1].atan2(l[0]) - at + PI).rem_euclid(TAU) - PI;
                    (lo, hi) = (lo.min(off), hi.max(off));
                }
            }
            (hi - lo).max(0.0)
        });
        (at, widths.fold(0.0, f64::max))
    };
    facets.into_iter().map(width).collect()
}

/// The usual width of *facets*; `None` where one is far wider. The usual is that of the widest at half
/// of the places they cover round the axis: where edges cut a face it has many narrow ones beside
/// each other, which don't count for more than their place.
fn even_facets(facets: &[(f64, f64)]) -> Option<f64> {
    const PLACES: usize = 1440;
    let step = TAU / PLACES as f64;
    let mut widest = vec![0.0_f64; PLACES];
    for &(at, width) in facets {
        let first = ((at - 0.5 * width) / step).floor() as i64;
        let count = ((width / step).ceil() as i64).clamp(1, PLACES as i64);
        for k in first..first + count {
            let place = &mut widest[k.rem_euclid(PLACES as i64) as usize];
            *place = place.max(width);
        }
    }
    widest.retain(|&w| w > 0.0);
    widest.sort_by(f64::total_cmp);
    let usual = *widest.get(widest.len() / 2)?;
    (*widest.last()? <= WIDER * usual).then_some(usual)
}

/// The widths of a round patch's facets ([`facet_widths`]); none for a plane.
fn round_facets(geo: &MeshGeo<'_>, tris: &[usize], surface: &FittedSurface) -> Vec<(f64, f64)> {
    match surface {
        FittedSurface::Plane { .. } => Vec::new(),
        FittedSurface::Cylinder {
            frame, reversed, ..
        }
        | FittedSurface::Cone {
            frame, reversed, ..
        } => facet_widths(geo, tris, frame, *reversed),
    }
}

/// Whether a round *surface* has enough facets to be told from flats side by side: any two lie on a
/// cylinder, and three often do. Three wide even ones are how a quarter round is often meshed.
fn has_enough_facets(geo: &MeshGeo<'_>, tris: &[usize], surface: &FittedSurface) -> bool {
    let widths = round_facets(geo, tris, surface);
    let least = widths.iter().map(|w| w.1).fold(f64::INFINITY, f64::min);
    let most = widths.iter().map(|w| w.1).fold(0.0, f64::max);
    widths.len() > 3
        || (widths.len() == 3 && least.to_degrees() > COARSE_FACETS && most <= 1.3 * least)
}

/// The volume a shell of the mesh has once its triangles are replaced by *patches*, and how far off
/// that may be: *volume* and what lies between the triangles and the surfaces.
fn expected_volume(geo: &MeshGeo<'_>, volume: f64, patches: &[Patch]) -> (f64, f64) {
    let (mut between, mut size, mut slack) = (0.0, 0.0, 0.0);
    for patch in patches {
        // How far the surface lies outside a point of the mesh.
        let off = |p: V3| match patch.surface {
            FittedSurface::Plane { frame } => geom::dot(geom::sub(frame.origin, p), frame.z),
            FittedSurface::Cylinder {
                frame,
                radius,
                reversed,
                ..
            } => {
                let l = frame.to_local(p);
                (radius - l[0].hypot(l[1])) * if reversed { -1.0 } else { 1.0 }
            }
            FittedSurface::Cone {
                frame,
                radius,
                semi_angle,
                reversed,
                ..
            } => {
                let l = frame.to_local(p);
                (radius + l[2] * semi_angle.tan() - l[0].hypot(l[1]))
                    * semi_angle.cos()
                    * if reversed { -1.0 } else { 1.0 }
            }
        };
        let (mut area, mut worst) = (0.0, 1e-8 * geo.diag);
        for &t in &patch.tris {
            let [a, b, c] = geo.tris[t].map(|i| geo.verts[i as usize]);
            for p in [a, b, c] {
                worst = f64::max(worst, off(p).abs());
            }
            let middle = |p: V3, q: V3| off(geom::scale(geom::add(p, q), 0.5));
            // Exact for an offset that is quadratic over the triangle.
            let v = geo.areas[t] * (middle(a, b) + middle(b, c) + middle(c, a)) / 3.0;
            between += v;
            size += v.abs();
            area += geo.areas[t];
        }
        // The corners' own rounding.
        slack += area * worst;
    }
    (volume + between, 0.25 * size + slack + 1e-6 * volume.abs())
}

/// The largest angle between neighbouring facets of a round *patch*, in degrees; 0 for a plane.
fn facet_step(geo: &MeshGeo<'_>, tri_patch: &[usize], patch: &Patch) -> f64 {
    if matches!(patch.surface, FittedSurface::Plane { .. }) {
        return 0.0;
    }
    let mut least = 1.0_f64;
    for &t in patch.tris.iter().filter(|&&t| !geo.sliver[t]) {
        for nb in geo.adj[t].into_iter().flatten() {
            if tri_patch[nb] == tri_patch[t] && !geo.sliver[nb] {
                least = least.min(geom::dot(geo.normals[t], geo.normals[nb]));
            }
        }
    }
    least.clamp(-1.0, 1.0).acos().to_degrees()
}

fn is_smooth_pair(geo: &MeshGeo<'_>, a: usize, b: usize, cos_crease: f64, plane_tol: f64) -> bool {
    if !geo.sliver[a] && !geo.sliver[b] {
        return geom::dot(geo.normals[a], geo.normals[b]) >= cos_crease;
    }
    if geom::dot(geo.normals[a], geo.normals[b]) >= cos_crease {
        return true;
    }
    let (host, sliver) = if geo.sliver[b] && !geo.sliver[a] {
        (a, b)
    } else if geo.sliver[a] && !geo.sliver[b] {
        (b, a)
    } else {
        return false;
    };
    let n = geo.normals[host];
    let c = geo.centroids[host];
    geo.tris[sliver]
        .iter()
        .all(|&vi| geom::dot(geom::sub(geo.verts[vi as usize], c), n).abs() <= plane_tol)
}

fn fit_whole_patch(geo: &MeshGeo<'_>, tris: &[usize], plane_tol: f64) -> Option<FittedSurface> {
    if tris.is_empty() {
        return None;
    }
    let unique_verts = collect_unique_vertices(geo, tris);
    if let Some(plane) = fit_plane_patch(geo, tris, &unique_verts, plane_tol) {
        return Some(plane);
    }
    fit_cylinder_patch(geo, tris, &unique_verts)
        .or_else(|| fit_cone_patch(geo, tris, &unique_verts))
        .filter(|round| has_enough_facets(geo, tris, round))
}

fn collect_unique_vertices(geo: &MeshGeo<'_>, tris: &[usize]) -> Vec<V3> {
    let mut ids = Vec::with_capacity(tris.len() * 3);
    for &t in tris {
        ids.extend_from_slice(&geo.tris[t]);
    }
    ids.sort_unstable();
    ids.dedup();
    ids.into_iter().map(|i| geo.verts[i as usize]).collect()
}

fn fit_plane_patch(
    geo: &MeshGeo<'_>,
    tris: &[usize],
    unique_verts: &[V3],
    plane_tol: f64,
) -> Option<FittedSurface> {
    if unique_verts.len() < 3 {
        return None;
    }
    let mut area_sum = 0.0;
    let mut normal_sum = [0.0; 3];
    let mut centroid_sum = [0.0; 3];
    for &t in tris {
        let a = geo.areas[t];
        area_sum += a;
        normal_sum = geom::add(normal_sum, geom::scale(geo.normals[t], a));
        centroid_sum = geom::add(centroid_sum, geom::scale(geo.centroids[t], a));
    }
    if area_sum <= 0.0 {
        return None;
    }
    let n_avg = geom::unit(normal_sum)?;
    let c_avg = geom::scale(centroid_sum, 1.0 / area_sum);

    let v_centroid = centroid(unique_verts);
    let (_, vecs) = eigen(scatter(
        unique_verts.iter().map(|&p| geom::sub(p, v_centroid)),
    ));
    let mut n = vecs[0];
    if geom::dot(n, n_avg) < 0.0 {
        n = geom::scale(n, -1.0);
    }
    if geom::dot(n, n_avg) < 0.99 {
        n = n_avg;
    }
    let origin = if geom::dot(n, n_avg) >= 0.99 {
        v_centroid
    } else {
        c_avg
    };

    for &p in unique_verts {
        if geom::dot(geom::sub(p, origin), n).abs() > plane_tol {
            return None;
        }
    }

    let mean_area = area_sum / tris.len() as f64;
    let cos_tri = 2.5_f64.to_radians().cos();
    let cos_tight = 1.5_f64.to_radians().cos();
    let mut tight_area = 0.0;
    for &t in tris {
        let d = geom::dot(geo.normals[t], n);
        if d >= cos_tight {
            tight_area += geo.areas[t];
        }
        if !geo.sliver[t] && geo.areas[t] >= 1e-4 * mean_area && d < cos_tri {
            return None;
        }
    }
    if tight_area < 0.90 * area_sum {
        return None;
    }

    Some(FittedSurface::Plane {
        frame: make_frame(origin, n),
    })
}

fn fit_cylinder_patch(
    geo: &MeshGeo<'_>,
    tris: &[usize],
    unique_verts: &[V3],
) -> Option<FittedSurface> {
    if tris.len() < 4 || unique_verts.len() < 6 {
        return None;
    }
    let mut area_sum = 0.0;
    let mut m = [[0.0; 3]; 3];
    for &t in tris {
        if geo.sliver[t] {
            continue;
        }
        let a = geo.areas[t];
        let n = geo.normals[t];
        area_sum += a;
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] += a * n[i] * n[j];
            }
        }
    }
    if area_sum <= 0.0 {
        return None;
    }
    let (vals, vecs) = eigen(m);
    // Allow mild normal-eigenvalue tilt (0.08 * vals[1]) so shallow staggered-triangulation
    // counterbores/spotfaces pass the prefilter and get verified by vertex radial residuals.
    if vals[2] <= 0.0 || vals[1] <= 1e-4 * vals[2] || vals[0] >= 0.08 * vals[1] {
        return None;
    }
    let axis = canonical_axis(vecs[0]);

    let mut patch_bounds = Bounds::empty();
    for &p in unique_verts {
        patch_bounds.add(p);
    }
    let patch_diag = patch_bounds.diagonal();
    let min_radius = (geo.diag * 1e-4).min(1e-3);
    if patch_diag <= min_radius {
        return None;
    }

    let c = centroid(unique_verts);
    let f = make_frame(c, axis);
    let flat: Vec<(f64, f64)> = unique_verts
        .iter()
        .map(|&p| {
            let q = geom::sub(p, c);
            (geom::dot(q, f.x), geom::dot(q, f.y))
        })
        .collect();
    let (cx, cy, radius) = fit_circle(&flat)?;
    if !radius.is_finite() || radius < min_radius || radius > 50.0 * patch_diag {
        return None;
    }

    let origin = geom::add(c, geom::add(geom::scale(f.x, cx), geom::scale(f.y, cy)));
    let cyl_frame = make_frame(origin, axis);

    let tol_cyl = (radius * 0.005).max(geo.diag * 2e-5).max(1e-5);
    let mut v_lo = f64::INFINITY;
    let mut v_hi = f64::NEG_INFINITY;
    let mut sum_sq = 0.0;
    let mut angles = Vec::with_capacity(unique_verts.len());

    for &p in unique_verts {
        let l = cyl_frame.to_local(p);
        let rho = l[0].hypot(l[1]);
        let err = (rho - radius).abs();
        if err > tol_cyl {
            return None;
        }
        sum_sq += err * err;
        v_lo = v_lo.min(l[2]);
        v_hi = v_hi.max(l[2]);
        angles.push(l[1].atan2(l[0]).rem_euclid(TAU));
    }
    let rms = (sum_sq / unique_verts.len() as f64).sqrt();
    if rms > 0.5 * tol_cyl || (v_hi - v_lo) < min_radius {
        return None;
    }
    if angular_span(&mut angles) < 20.0_f64.to_radians() {
        return None;
    }

    // Verify triangle normals align with radial direction and agree on inward vs outward sense.
    let mean_area = area_sum / tris.len() as f64;
    let mut outward_area = 0.0;
    let mut inward_area = 0.0;
    let mut checked_area = 0.0;
    for &t in tris {
        if geo.sliver[t] || geo.areas[t] < 1e-4 * mean_area {
            continue;
        }
        let n = geo.normals[t];
        if geom::dot(n, axis).abs() > 0.25 {
            return None;
        }
        let q = geom::sub(geo.centroids[t], origin);
        let rad = geom::sub(q, geom::scale(axis, geom::dot(q, axis)));
        let Some(rad_u) = geom::unit(rad) else {
            continue;
        };
        let s = geom::dot(n, rad_u);
        checked_area += geo.areas[t];
        if s > 0.80 {
            outward_area += geo.areas[t];
        } else if s < -0.80 {
            inward_area += geo.areas[t];
        } else {
            return None;
        }
    }
    if checked_area <= 0.0 {
        return None;
    }
    let reversed = if outward_area >= 0.99 * checked_area {
        false
    } else if inward_area >= 0.99 * checked_area {
        true
    } else {
        return None;
    };

    let mid_origin = geom::add(origin, geom::scale(axis, 0.5 * (v_lo + v_hi)));
    let frame = make_frame(mid_origin, axis);
    let facet = even_facets(&facet_widths(geo, tris, &frame, reversed))?;
    Some(FittedSurface::Cylinder {
        frame,
        radius,
        reversed,
        facet,
    })
}

fn fit_cone_patch(geo: &MeshGeo<'_>, tris: &[usize], unique_verts: &[V3]) -> Option<FittedSurface> {
    if tris.len() < 4 || unique_verts.len() < 6 {
        return None;
    }
    let mut area_sum = 0.0;
    let mut mean_n = [0.0; 3];
    for &t in tris {
        if geo.sliver[t] {
            continue;
        }
        let a = geo.areas[t];
        area_sum += a;
        mean_n = geom::add(mean_n, geom::scale(geo.normals[t], a));
    }
    if area_sum <= 0.0 {
        return None;
    }
    mean_n = geom::scale(mean_n, 1.0 / area_sum);

    let mut m = [[0.0; 3]; 3];
    for &t in tris {
        if geo.sliver[t] {
            continue;
        }
        let a = geo.areas[t];
        let dn = geom::sub(geo.normals[t], mean_n);
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] += a * dn[i] * dn[j];
            }
        }
    }
    let (vals, vecs) = eigen(m);
    if vals[2] <= 1e-6 * area_sum || vals[1] <= 1e-4 * vals[2] || vals[0] >= 0.01 * vals[1] {
        return None;
    }
    let mut axis = vecs[0];

    let mean_dot = geom::dot(mean_n, axis);
    let sin_alpha = mean_dot.abs();
    let alpha0 = sin_alpha.clamp(0.0, 1.0).asin();
    if !(3.0_f64.to_radians()..87.0_f64.to_radians()).contains(&alpha0) {
        return None;
    }
    let mean_area = area_sum / tris.len() as f64;
    for &t in tris {
        if geo.sliver[t] || geo.areas[t] < 1e-4 * mean_area {
            continue;
        }
        if (geom::dot(geo.normals[t], axis) - mean_dot).abs() > 0.06 {
            return None;
        }
    }

    let c = centroid(unique_verts);
    let mut nt_n = [[0.0; 3]; 3];
    let mut rhs = [0.0; 3];
    for &t in tris {
        if geo.sliver[t] {
            continue;
        }
        let a = geo.areas[t];
        let n = geo.normals[t];
        let d = geom::dot(n, geom::sub(geo.centroids[t], c));
        for i in 0..3 {
            for j in 0..3 {
                nt_n[i][j] += a * n[i] * n[j];
            }
            rhs[i] += a * n[i] * d;
        }
    }
    let mut apex = geom::add(c, solve3(nt_n, rhs)?);
    if geom::dot(geom::sub(c, apex), axis) < 0.0 {
        axis = geom::scale(axis, -1.0);
    }

    // Refine (apex, semi_angle) directly against unique vertices via Gauss-Newton.
    let mut semi = alpha0;
    for _ in 0..12 {
        let (sa, ca) = (semi.sin(), semi.cos());
        let mut jtj = [[0.0; 4]; 4];
        let mut jtr = [0.0; 4];
        for &p in unique_verts {
            let q = geom::sub(p, apex);
            let t = geom::dot(q, axis);
            let rad = geom::sub(q, geom::scale(axis, t));
            let rho = geom::norm(rad);
            if rho < 1e-9 {
                continue;
            }
            let r_hat = geom::scale(rad, 1.0 / rho);
            let res = rho * ca - t * sa;
            let d_apex = geom::add(geom::scale(r_hat, -ca), geom::scale(axis, sa));
            let d_alpha = -rho * sa - t * ca;
            let jac = [d_apex[0], d_apex[1], d_apex[2], d_alpha];
            for i in 0..4 {
                for j in 0..4 {
                    jtj[i][j] += jac[i] * jac[j];
                }
                jtr[i] += jac[i] * res;
            }
        }
        for i in 0..4 {
            jtj[i][i] += 1e-12;
        }
        let Some(step) = solve4(jtj, jtr) else {
            break;
        };
        apex = geom::sub(apex, [step[0], step[1], step[2]]);
        semi -= step[3];
        if !semi.is_finite() || !(2.0_f64.to_radians()..88.0_f64.to_radians()).contains(&semi) {
            return None;
        }
        if step[0]
            .abs()
            .max(step[1].abs())
            .max(step[2].abs())
            .max(step[3].abs())
            < 1e-11
        {
            break;
        }
    }

    let (sa, ca) = (semi.sin(), semi.cos());
    let mut t_lo = f64::INFINITY;
    let mut t_hi = f64::NEG_INFINITY;
    let mut r_max = 0.0_f64;
    let f_apex = make_frame(apex, axis);
    let mut angles = Vec::with_capacity(unique_verts.len());
    let min_radius = (geo.diag * 1e-4).min(1e-3);

    for &p in unique_verts {
        let l = f_apex.to_local(p);
        let rho = l[0].hypot(l[1]);
        t_lo = t_lo.min(l[2]);
        t_hi = t_hi.max(l[2]);
        r_max = r_max.max(rho);
        if rho > 1e-6 {
            angles.push(l[1].atan2(l[0]).rem_euclid(TAU));
        }
    }
    let tol_cone = (r_max * 0.005).max(geo.diag * 2e-5).max(1e-5);
    if t_lo < -2.0 * tol_cone / sa.max(0.05) || (t_hi - t_lo) < min_radius || r_max < min_radius {
        return None;
    }
    let mut sum_sq = 0.0;
    for &p in unique_verts {
        let l = f_apex.to_local(p);
        let rho = l[0].hypot(l[1]);
        let err = (rho * ca - l[2] * sa).abs();
        if err > tol_cone {
            return None;
        }
        sum_sq += err * err;
    }
    let rms = (sum_sq / unique_verts.len() as f64).sqrt();
    if rms > 0.5 * tol_cone || angular_span(&mut angles) < 20.0_f64.to_radians() {
        return None;
    }

    let t_mid = 0.5 * (t_lo.max(0.0) + t_hi);
    if t_mid <= 1e-6 {
        return None;
    }
    let origin = geom::add(apex, geom::scale(axis, t_mid));
    let radius = t_mid * semi.tan();
    let cx = geom::default_x_axis(canonical_axis(axis));
    let frame = Frame::new(origin, cx, geom::cross(axis, cx), axis);
    let surf = Surface::Cone {
        frame,
        radius,
        semi_angle: semi,
    };

    let mut outward_area = 0.0;
    let mut inward_area = 0.0;
    let mut checked_area = 0.0;
    for &t in tris {
        if geo.sliver[t] || geo.areas[t] < 1e-4 * mean_area {
            continue;
        }
        let Some((u, v)) = surf.parameters(geo.centroids[t], None) else {
            continue;
        };
        let Some(sn) = surf.normal(u, v) else {
            continue;
        };
        let s = geom::dot(geo.normals[t], sn);
        checked_area += geo.areas[t];
        if s > 0.80 {
            outward_area += geo.areas[t];
        } else if s < -0.80 {
            inward_area += geo.areas[t];
        } else {
            return None;
        }
    }
    if checked_area <= 0.0 {
        return None;
    }
    let reversed = if outward_area >= 0.99 * checked_area {
        false
    } else if inward_area >= 0.99 * checked_area {
        true
    } else {
        return None;
    };

    let facet = even_facets(&facet_widths(geo, tris, &frame, reversed))?;
    Some(FittedSurface::Cone {
        frame,
        radius,
        semi_angle: semi,
        reversed,
        facet,
    })
}

/// Sub-segment a composite smooth patch (e.g. an obround slot wall, a corner-filleted plate
/// perimeter, a tangent boss, or a shallow crease < 35 deg) in O(|group|) time:
///
/// 1. Partition into maximal coplanar components (`<= 0.25 deg`) and build component adjacency.
/// 2. Grow curved `Cylinder`/`Cone` patches across chains of `>= 3` narrow strip components FIRST
///    (stopping cleanly at tangent flat walls whose far vertices lie off the circle/cone, and
///    aborting early on freeform meshes that shatter into `> 12` curved sub-patches).
/// 3. Commit surviving unabsorbed coplanar components as `Plane`s (refusing freeform meshes
///    that fragment into many tiny planar quads).
fn sub_segment_composite_patch(
    geo: &MeshGeo<'_>,
    group: &[usize],
    plane_tol: f64,
) -> (Vec<Patch>, usize) {
    struct CoplanarComp {
        tris: Vec<usize>,
        normal: V3,
        adj: Vec<usize>,
    }

    // 1. Partition `group` once in O(|group|) time into maximal coplanar components.
    let mut in_group: HashMap<usize, usize> = HashMap::with_capacity(group.len());
    for (idx, &t) in group.iter().enumerate() {
        in_group.insert(t, idx);
    }

    let cos_coplanar = 0.25_f64.to_radians().cos();
    let mut local_comp = vec![usize::MAX; group.len()];
    let mut comps: Vec<CoplanarComp> = Vec::new();
    let mut stack = Vec::new();

    for start_local in 0..group.len() {
        if local_comp[start_local] != usize::MAX {
            continue;
        }
        let cid = comps.len();
        local_comp[start_local] = cid;
        let seed = group[start_local];
        let seed_n = geo.normals[seed];
        let seed_c = geo.centroids[seed];
        let mut tris = vec![seed];
        let mut n_sum = geom::scale(seed_n, geo.areas[seed]);
        stack.push(start_local);

        while let Some(cur_local) = stack.pop() {
            let cur = group[cur_local];
            for nb in geo.adj[cur].into_iter().flatten() {
                let Some(&nb_local) = in_group.get(&nb) else {
                    continue;
                };
                if local_comp[nb_local] != usize::MAX {
                    continue;
                }
                let verts_on_plane = geo.tris[nb].iter().all(|&vi| {
                    geom::dot(geom::sub(geo.verts[vi as usize], seed_c), seed_n).abs() <= plane_tol
                });
                let normal_ok = geo.sliver[nb]
                    || (geom::dot(geo.normals[nb], seed_n) >= cos_coplanar
                        && geom::dot(geo.normals[nb], geo.normals[cur]) >= cos_coplanar);
                if verts_on_plane && normal_ok {
                    local_comp[nb_local] = cid;
                    tris.push(nb);
                    n_sum = geom::add(n_sum, geom::scale(geo.normals[nb], geo.areas[nb]));
                    stack.push(nb_local);
                }
            }
        }
        let normal = geom::unit(n_sum).unwrap_or(seed_n);
        comps.push(CoplanarComp {
            tris,
            normal,
            adj: Vec::new(),
        });
    }

    // Build coplanar-component adjacency graph in O(|group|) time.
    for (local_i, &t) in group.iter().enumerate() {
        let ca = local_comp[local_i];
        for nb in geo.adj[t].into_iter().flatten() {
            if let Some(&nb_local) = in_group.get(&nb) {
                let cb = local_comp[nb_local];
                if ca != cb && !comps[ca].adj.contains(&cb) {
                    comps[ca].adj.push(cb);
                }
            }
        }
    }

    // 2. Fast O(|comps|) Gauss-map check: on any developable CAD composite (planes + tangent
    //    cylinders/cones), every component's smooth neighbours bend along a single 1D direction
    //    in normal space. On doubly-curved freeform surfaces (spheres, tori, wavy lofts), most
    //    interior quads have neighbours bending in two independent normal directions (K != 0).
    let mut doubly_curved_comps = 0usize;
    for comp in &comps {
        if comp.adj.len() < 3 {
            continue;
        }
        let mut dirs: Vec<V3> = Vec::with_capacity(comp.adj.len());
        for &nb in &comp.adj {
            let d = geom::sub(comps[nb].normal, comp.normal);
            let len = geom::norm(d);
            if len > 1e-3 {
                dirs.push(geom::scale(d, 1.0 / len));
            }
        }
        let mut has_orthogonal = false;
        'orth: for i in 0..dirs.len() {
            for j in i + 1..dirs.len() {
                if geom::dot(dirs[i], dirs[j]).abs() < 0.7 {
                    has_orthogonal = true;
                    break 'orth;
                }
            }
        }
        if has_orthogonal {
            doubly_curved_comps += 1;
        }
    }
    if doubly_curved_comps >= 12 && doubly_curved_comps * 4 >= comps.len() {
        return (Vec::new(), group.len());
    }

    // 3. Grow curved Cylinder/Cone patches across constant-axis chains of coplanar strips FIRST
    //    in O(|group|) time so tangent cylindrical fillets and obround slot ends are never
    //    shattered into tiny 2-triangle planar quads, regardless of segment count.
    const MAX_CURVED_SUBPATCHES: usize = 12;
    let mut comp_claimed = vec![false; comps.len()];
    let mut comp_visited_chain = vec![false; comps.len()];
    let mut curved_patches: Vec<(FittedSurface, Vec<usize>)> = Vec::new();
    let mut comp_owner_curved: Vec<Option<usize>> = vec![None; comps.len()];
    let mut bfs_queue = Vec::new();

    for ci in 0..comps.len() {
        if comp_claimed[ci] || comp_visited_chain[ci] {
            continue;
        }
        // Estimate a local curvature axis `ax` from `ci` and two neighbours `(a, ci, b)` whose
        // normals rotate monotonically around `ax` and whose strip widths perpendicular to `ax`
        // are comparable (preventing wide tangent flat walls from joining a curved seed).
        let strip_width = |cid: usize, axis: V3| -> f64 {
            let Some(tang) = geom::unit(geom::cross(axis, comps[cid].normal)) else {
                return 0.0;
            };
            let mut lo = f64::INFINITY;
            let mut hi = f64::NEG_INFINITY;
            for &t in &comps[cid].tris {
                for &vi in &geo.tris[t] {
                    let s = geom::dot(geo.verts[vi as usize], tang);
                    lo = lo.min(s);
                    hi = hi.max(s);
                }
            }
            (hi - lo).max(0.0)
        };

        let mut seed_axis: Option<(V3, [usize; 3], f64)> = None;
        let nbrs = &comps[ci].adj;
        'axis_search: for ia in 0..nbrs.len() {
            let a = nbrs[ia];
            if comp_claimed[a] {
                continue;
            }
            for &b in &nbrs[ia + 1..] {
                if comp_claimed[b] {
                    continue;
                }
                let d1 = geom::sub(comps[ci].normal, comps[a].normal);
                let d2 = geom::sub(comps[b].normal, comps[ci].normal);
                if geom::norm(d1) < 1e-4 || geom::norm(d2) < 1e-4 || geom::dot(d1, d2) <= 0.0 {
                    continue;
                }
                if let Some(ax) = geom::unit(geom::cross(d1, d2)) {
                    let wa = strip_width(a, ax);
                    let wc = strip_width(ci, ax);
                    let wb = strip_width(b, ax);
                    let w_min = wa.min(wc).min(wb);
                    let w_max = wa.max(wc).max(wb);
                    if w_min > 1e-6 && w_max <= WIDER * w_min {
                        seed_axis = Some((ax, [a, ci, b], (wa + wc + wb) / 3.0));
                        break 'axis_search;
                    }
                }
            }
        }
        let Some((ax, seed_ids, seed_w)) = seed_axis else {
            continue;
        };

        // Flood-fill the constant-axis strip chain, stopping cleanly at wide tangent flat walls
        // (`w_nb > 2.5 * seed_w`) and verifying exact cylinder/cone membership once fitted so
        // adjacent arcs with different centres/radii never merge.
        let mut chain_comps: Vec<usize> = seed_ids.to_vec();
        let mut in_chain = vec![false; comps.len()];
        for &id in &seed_ids {
            in_chain[id] = true;
            bfs_queue.push(id);
        }
        let mut live_surf: Option<FittedSurface> = {
            let t0: Vec<usize> = seed_ids
                .iter()
                .flat_map(|&k| comps[k].tris.iter().copied())
                .collect();
            let uv0 = collect_unique_vertices(geo, &t0);
            fit_cylinder_patch(geo, &t0, &uv0).or_else(|| fit_cone_patch(geo, &t0, &uv0))
        };
        let mut refined_at_6 = false;
        while let Some(cur_c) = bfs_queue.pop() {
            for &nb_c in &comps[cur_c].adj {
                if comp_claimed[nb_c] || in_chain[nb_c] {
                    continue;
                }
                let d = geom::sub(comps[nb_c].normal, comps[cur_c].normal);
                let len = geom::norm(d);
                if len <= 1e-4 || geom::dot(d, ax).abs() > 0.15 * len {
                    continue;
                }
                let fits = if let Some(ref surf) = live_surf {
                    comp_fits_curved(geo, &comps[nb_c].tris, surf)
                } else {
                    strip_width(nb_c, ax) <= 2.5 * seed_w
                };
                if !fits {
                    continue;
                }
                in_chain[nb_c] = true;
                chain_comps.push(nb_c);
                bfs_queue.push(nb_c);
                if live_surf.is_none() || (!refined_at_6 && chain_comps.len() >= 6) {
                    let all_t: Vec<usize> = chain_comps
                        .iter()
                        .flat_map(|&k| comps[k].tris.iter().copied())
                        .collect();
                    let uverts = collect_unique_vertices(geo, &all_t);
                    if let Some(s) = fit_cylinder_patch(geo, &all_t, &uverts)
                        .or_else(|| fit_cone_patch(geo, &all_t, &uverts))
                    {
                        if live_surf.is_some() {
                            refined_at_6 = true;
                        }
                        live_surf = Some(s);
                    }
                }
            }
        }
        for &id in &chain_comps {
            comp_visited_chain[id] = true;
        }
        if chain_comps.len() < 3 {
            continue;
        }

        let Some(init_surf) = live_surf.or_else(|| {
            let fit_tris: Vec<usize> = chain_comps
                .iter()
                .flat_map(|&k| comps[k].tris.iter().copied())
                .collect();
            let fit_uverts = collect_unique_vertices(geo, &fit_tris);
            fit_cylinder_patch(geo, &fit_tris, &fit_uverts)
                .or_else(|| fit_cone_patch(geo, &fit_tris, &fit_uverts))
        }) else {
            continue;
        };

        // Keep only components in `chain_comps` whose vertices and normals fit `init_surf`;
        // tangent flat walls fail and remain unclaimed for Plane fitting below.
        let mut kept_comps: Vec<usize> = chain_comps
            .iter()
            .copied()
            .filter(|&k| comp_fits_curved(geo, &comps[k].tris, &init_surf))
            .collect();
        if kept_comps.len() < 3 {
            continue;
        }
        let all_tris: Vec<usize> = kept_comps
            .iter()
            .flat_map(|&k| comps[k].tris.iter().copied())
            .collect();
        let uverts = collect_unique_vertices(geo, &all_tris);
        let final_surf = match init_surf {
            FittedSurface::Cylinder { .. } => fit_cylinder_patch(geo, &all_tris, &uverts),
            FittedSurface::Cone { .. } => fit_cone_patch(geo, &all_tris, &uverts),
            FittedSurface::Plane { .. } => None,
        };
        let Some(final_surf) = final_surf.filter(|s| has_enough_facets(geo, &all_tris, s)) else {
            continue;
        };

        // Final membership check against the refined surface so no stray tangent strip leaks in.
        kept_comps.retain(|&k| comp_fits_curved(geo, &comps[k].tris, &final_surf));
        if kept_comps.len() < 3 {
            continue;
        }

        let curved_idx = curved_patches.len();
        for &id in &kept_comps {
            comp_claimed[id] = true;
            comp_owner_curved[id] = Some(curved_idx);
        }
        curved_patches.push((final_surf, kept_comps));

        if curved_patches.len() > MAX_CURVED_SUBPATCHES {
            return (Vec::new(), group.len());
        }
    }

    // Freeform doubly-curved stack guard: if >= 4 curved sub-patches inside one smooth patch are
    // all directly adjacent to other curved sub-patches with no separating planar walls (e.g. a
    // coarse UV sphere or wavy barrel), reject as freeform.
    if curved_patches.len() >= 4 {
        let mut curved_with_curved_nbr = 0usize;
        for (ci_idx, (_, members)) in curved_patches.iter().enumerate() {
            let touches_other_curved = members.iter().any(|&c| {
                comps[c]
                    .adj
                    .iter()
                    .any(|&nb| comp_owner_curved[nb].is_some_and(|o| o != ci_idx))
            });
            if touches_other_curved {
                curved_with_curved_nbr += 1;
            }
        }
        if curved_with_curved_nbr == curved_patches.len() {
            return (Vec::new(), group.len());
        }
    }

    // 3. Commit surviving unabsorbed coplanar components as Planes (checking first whether a
    //    tiny 1-4 triangle leftover actually belongs to an adjacent curved patch).
    let mut result_patches: Vec<Patch> = curved_patches
        .into_iter()
        .map(|(surface, members)| Patch {
            surface,
            tris: members
                .into_iter()
                .flat_map(|k| comps[k].tris.iter().copied())
                .collect(),
        })
        .collect();

    let mut planar_frags = 0usize;
    let mut planar_tris = 0usize;
    let mut unclassified = 0usize;
    let mut absorbed_any = false;

    for (cid, comp) in comps.iter().enumerate() {
        if comp_claimed[cid] {
            continue;
        }
        // Check if this leftover strip belongs to an adjacent curved patch.
        if comp.tris.len() <= 4 {
            let mut absorbed_into: Option<usize> = None;
            for &nb in &comp.adj {
                if let Some(ci_idx) = comp_owner_curved[nb]
                    && comp_fits_curved(geo, &comp.tris, &result_patches[ci_idx].surface)
                {
                    absorbed_into = Some(ci_idx);
                    break;
                }
            }
            if let Some(ci_idx) = absorbed_into {
                result_patches[ci_idx].tris.extend_from_slice(&comp.tris);
                absorbed_any = true;
                continue;
            }
        }
        let uverts = collect_unique_vertices(geo, &comp.tris);
        if comp.tris.len() >= 2
            && let Some(plane) = fit_plane_patch(geo, &comp.tris, &uverts, plane_tol)
        {
            planar_frags += 1;
            planar_tris += comp.tris.len();
            result_patches.push(Patch {
                surface: plane,
                tris: comp.tris.clone(),
            });
        } else {
            unclassified += comp.tris.len();
        }
    }

    if absorbed_any {
        for p in &mut result_patches {
            if !matches!(p.surface, FittedSurface::Plane { .. }) {
                let uverts = collect_unique_vertices(geo, &p.tris);
                if let Some(refit) = match p.surface {
                    FittedSurface::Cylinder { .. } => fit_cylinder_patch(geo, &p.tris, &uverts),
                    FittedSurface::Cone { .. } => fit_cone_patch(geo, &p.tris, &uverts),
                    FittedSurface::Plane { .. } => None,
                } {
                    p.surface = refit;
                }
            }
        }
    }

    // Freeform fragmentation guard: reject if a smooth patch shattered into >= 12 tiny planar
    // fragments.
    if planar_frags >= 12 && planar_tris <= planar_frags * 4 {
        return (Vec::new(), group.len());
    }

    (result_patches, unclassified)
}

fn comp_fits_curved(geo: &MeshGeo<'_>, tris: &[usize], surface: &FittedSurface) -> bool {
    let uverts = collect_unique_vertices(geo, tris);
    if let FittedSurface::Cylinder {
        frame,
        reversed,
        facet,
        ..
    }
    | FittedSurface::Cone {
        frame,
        reversed,
        facet,
        ..
    } = surface
        && facet_widths(geo, tris, frame, *reversed)
            .iter()
            .any(|&(_, w)| w > WIDER * facet)
    {
        return false;
    }
    match *surface {
        FittedSurface::Cylinder {
            frame,
            radius,
            reversed,
            ..
        } => {
            let tol = (radius * 0.005).max(geo.diag * 2e-5).max(1e-5);
            let verts_ok = uverts.iter().all(|&p| {
                let l = frame.to_local(p);
                (l[0].hypot(l[1]) - radius).abs() <= tol
            });
            if !verts_ok {
                return false;
            }
            let sense = if reversed { -1.0 } else { 1.0 };
            tris.iter().all(|&t| {
                if geo.sliver[t] {
                    return true;
                }
                if geom::dot(geo.normals[t], frame.z).abs() > 0.25 {
                    return false;
                }
                let q = geom::sub(geo.centroids[t], frame.origin);
                let rad = geom::sub(q, geom::scale(frame.z, geom::dot(q, frame.z)));
                geom::unit(rad).is_some_and(|ru| geom::dot(geo.normals[t], ru) * sense > 0.80)
            })
        }
        FittedSurface::Cone {
            frame,
            radius,
            semi_angle,
            reversed,
            ..
        } => {
            let tol = (radius * 0.005).max(geo.diag * 2e-5).max(1e-5);
            let surf = Surface::Cone {
                frame,
                radius,
                semi_angle,
            };
            let verts_ok = uverts
                .iter()
                .all(|&p| surf.foot(p).is_some_and(|f| geom::dist(p, f) <= tol));
            if !verts_ok {
                return false;
            }
            let sense = if reversed { -1.0 } else { 1.0 };
            tris.iter().all(|&t| {
                if geo.sliver[t] {
                    return true;
                }
                surf.parameters(geo.centroids[t], None)
                    .and_then(|(u, v)| surf.normal(u, v))
                    .is_some_and(|sn| geom::dot(geo.normals[t], sn) * sense > 0.80)
            })
        }
        FittedSurface::Plane { .. } => false,
    }
}

fn merge_adjacent_identical_patches(
    geo: &MeshGeo<'_>,
    patches: &mut Vec<Patch>,
    tri_patch: &mut [usize],
    plane_tol: f64,
) {
    let n = patches.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    for pid in 0..n {
        for &t in &patches[pid].tris {
            for nb in geo.adj[t].into_iter().flatten() {
                let other = tri_patch[nb];
                if other == usize::MAX || other <= pid {
                    continue;
                }
                let ra = find(&mut parent, pid);
                let rb = find(&mut parent, other);
                if ra != rb
                    && surfaces_same(
                        &patches[ra].surface,
                        &patches[rb].surface,
                        plane_tol,
                        geo.diag,
                    )
                {
                    parent[rb] = ra;
                }
            }
        }
    }

    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..n {
        let r = find(&mut parent, i);
        groups.entry(r).or_default().push(i);
    }
    if groups.len() == n {
        return;
    }

    let mut new_patches = Vec::with_capacity(groups.len());
    for (_, members) in groups {
        let first = members[0];
        let mut combined_tris = Vec::new();
        for m in &members {
            combined_tris.extend_from_slice(&patches[*m].tris);
        }
        let surface = if members.len() == 1 {
            patches[first].surface.clone()
        } else {
            let uverts = collect_unique_vertices(geo, &combined_tris);
            match patches[first].surface {
                FittedSurface::Plane { .. } => {
                    fit_plane_patch(geo, &combined_tris, &uverts, plane_tol)
                        .unwrap_or_else(|| patches[first].surface.clone())
                }
                FittedSurface::Cylinder { .. } => fit_cylinder_patch(geo, &combined_tris, &uverts)
                    .unwrap_or_else(|| patches[first].surface.clone()),
                FittedSurface::Cone { .. } => fit_cone_patch(geo, &combined_tris, &uverts)
                    .unwrap_or_else(|| patches[first].surface.clone()),
            }
        };
        let new_id = new_patches.len();
        for &t in &combined_tris {
            tri_patch[t] = new_id;
        }
        new_patches.push(Patch {
            surface,
            tris: combined_tris,
        });
    }
    *patches = new_patches;
}

fn surfaces_same(a: &FittedSurface, b: &FittedSurface, plane_tol: f64, diag: f64) -> bool {
    match (a, b) {
        (FittedSurface::Plane { frame: fa }, FittedSurface::Plane { frame: fb }) => {
            geom::dot(fa.z, fb.z) >= 0.5_f64.to_radians().cos()
                && geom::dot(geom::sub(fb.origin, fa.origin), fa.z).abs() <= plane_tol
        }
        (
            FittedSurface::Cylinder {
                frame: fa,
                radius: ra,
                reversed: reva,
                ..
            },
            FittedSurface::Cylinder {
                frame: fb,
                radius: rb,
                reversed: revb,
                ..
            },
        ) => {
            let tol = (ra.max(*rb) * 0.005).max(diag * 2e-5).max(1e-5);
            reva == revb
                && (ra - rb).abs() <= tol
                && geom::dot(fa.z, fb.z).abs() >= 1.0_f64.to_radians().cos()
                && point_to_line_dist(fb.origin, fa.origin, fa.z) <= tol
        }
        (
            FittedSurface::Cone {
                frame: fa,
                radius: ra,
                semi_angle: sa,
                reversed: reva,
                ..
            },
            FittedSurface::Cone {
                frame: fb,
                radius: rb,
                semi_angle: sb,
                reversed: revb,
                ..
            },
        ) => {
            let tol = (ra.max(*rb) * 0.005).max(diag * 2e-5).max(1e-5);
            let sa_surf = Surface::Cone {
                frame: *fa,
                radius: *ra,
                semi_angle: *sa,
            };
            let sb_surf = Surface::Cone {
                frame: *fb,
                radius: *rb,
                semi_angle: *sb,
            };
            let (Some(apex_a), Some(apex_b)) = (sa_surf.cone_apex(), sb_surf.cone_apex()) else {
                return false;
            };
            reva == revb
                && geom::dot(fa.z, fb.z) >= 1.0_f64.to_radians().cos()
                && (sa - sb).abs() <= 1.0_f64.to_radians()
                && geom::dist(apex_a, apex_b) <= 4.0 * tol
        }
        _ => false,
    }
}

/// Reconstruct exact B-rep faces, loops, edges and vertices for one solid shell component.
fn build_solid_brep(
    geo: &MeshGeo<'_>,
    comp: &[usize],
    seg: &ComponentSeg<'_>,
    solid_idx: usize,
    all_faces: &mut Vec<Face>,
    all_edges: &mut Vec<Edge>,
    next_vertex_id: &mut usize,
) -> Option<(Vec<usize>, usize, usize, usize)> {
    let num_patches = seg.patches.len();
    if num_patches < 2 {
        return None;
    }

    #[derive(Clone, Copy)]
    struct BoundStep {
        u: u32,
        v: u32,
        p: usize,
        q: usize,
    }
    let mut primary_steps: Vec<BoundStep> = Vec::new();
    let mut incident_patches: HashMap<u32, Vec<usize>> = HashMap::new();
    // Ordered: the corners are numbered in this order, the same in every run.
    let mut vert_degree: BTreeMap<u32, usize> = BTreeMap::new();

    for &t in comp {
        let p = seg.tri_patch[t];
        let tri = geo.tris[t];
        for local in 0..3 {
            let nb = geo.adj[t][local]?;
            let q = seg.tri_patch[nb];
            if p == q {
                continue;
            }
            let u = tri[local];
            let v = tri[(local + 1) % 3];
            if p < q {
                primary_steps.push(BoundStep { u, v, p, q });
                *vert_degree.entry(u).or_default() += 1;
                *vert_degree.entry(v).or_default() += 1;
                let lu = incident_patches.entry(u).or_default();
                if !lu.contains(&p) {
                    lu.push(p);
                }
                if !lu.contains(&q) {
                    lu.push(q);
                }
                let lv = incident_patches.entry(v).or_default();
                if !lv.contains(&p) {
                    lv.push(p);
                }
                if !lv.contains(&q) {
                    lv.push(q);
                }
            }
        }
    }

    if primary_steps.is_empty() {
        return None;
    }

    // Identify topological corner vertices (where >= 3 patches meet or boundary degree != 2).
    let mut corner_ids: HashMap<u32, usize> = HashMap::new();
    let mut corner_positions: HashMap<u32, V3> = HashMap::new();
    for (&mv, &deg) in &vert_degree {
        let n_patches = incident_patches.get(&mv).map_or(0, Vec::len);
        if deg != 2 || n_patches >= 3 {
            let vid = *next_vertex_id;
            *next_vertex_id += 1;
            corner_ids.insert(mv, vid);
            let p_list = incident_patches.get(&mv).map(Vec::as_slice).unwrap_or(&[]);
            let snapped =
                snap_corner_vertex(geo.verts[mv as usize], p_list, &seg.patches, geo.diag);
            corner_positions.insert(mv, snapped);
        }
    }

    // Group primary_steps by unordered pair (p, q) and trace maximal chains (open or closed).
    let mut pair_steps: BTreeMap<(usize, usize), Vec<(u32, u32)>> = BTreeMap::new();
    for s in primary_steps {
        pair_steps.entry((s.p, s.q)).or_default().push((s.u, s.v));
    }

    let mut patch_edge_uses: Vec<Vec<(usize, bool)>> = vec![Vec::new(); num_patches];
    let mut vertex_pos_by_id: HashMap<usize, V3> = HashMap::new();
    for (&mv, &vid) in &corner_ids {
        if let Some(&pos) = corner_positions.get(&mv) {
            vertex_pos_by_id.insert(vid, pos);
        }
    }

    for ((p, q), steps) in pair_steps {
        let chains = trace_pair_chains(&steps, &corner_ids)?;
        for chain in chains {
            let edge_idx = build_topological_edge(
                p,
                q,
                &chain,
                &seg.patches,
                geo.verts,
                geo.diag,
                &corner_ids,
                &corner_positions,
                next_vertex_id,
                &mut vertex_pos_by_id,
                all_edges,
            )?;
            patch_edge_uses[p].push((edge_idx, true));
            patch_edge_uses[q].push((edge_idx, false));
        }
    }

    // Assemble closed loops on each face (adding seam edges for closed cylinders/cones and
    // apex VERTEX_LOOPs for pointed cones).
    let mut solid_face_indices = Vec::with_capacity(num_patches);
    let mut plane_count = 0usize;
    let mut cylinder_count = 0usize;
    let mut cone_count = 0usize;

    for (pid, patch) in seg.patches.iter().enumerate() {
        let mut loops = assemble_face_loops(&patch_edge_uses[pid], all_edges)?;
        let surface = patch.surface.to_surface();

        if let FittedSurface::Cylinder { frame, .. } | FittedSurface::Cone { frame, .. } =
            patch.surface
        {
            maybe_join_periodic_seam(&mut loops, frame, all_edges);
        }
        if matches!(patch.surface, FittedSurface::Cone { .. }) {
            close_cone_at_apex(&surface, &mut loops, all_edges);
        }
        if let FittedSurface::Plane { frame } = patch.surface {
            order_planar_loops(&mut loops, frame, all_edges);
        }

        let mut face = Face::new(surface, loops);
        face.reversed = patch.surface.reversed();
        face.solid = Some(solid_idx);
        let fid = all_faces.len();
        all_faces.push(face);
        solid_face_indices.push(fid);

        match patch.surface {
            FittedSurface::Plane { .. } => plane_count += 1,
            FittedSurface::Cylinder { .. } => cylinder_count += 1,
            FittedSurface::Cone { .. } => cone_count += 1,
        }
    }

    Some((solid_face_indices, plane_count, cylinder_count, cone_count))
}

/// Complete a pointed cone face (e.g. a 118-degree drill-point blind hole cone whose apex is an
/// interior mesh vertex) with its apex `VERTEX_LOOP`, matching `step::close_cone_at_apex`.
fn close_cone_at_apex(surface: &Surface, loops: &mut Vec<Loop>, edges: &[Edge]) {
    let (Surface::Cone { frame, .. }, Some(apex)) = (surface, surface.cone_apex()) else {
        return;
    };
    if loops
        .iter()
        .any(|lp| lp.vertex.is_some() || lp.edges.is_empty())
    {
        return;
    }
    let reach = frame.to_local(apex)[2].abs().max(1.0) * 1e-7;
    if loops.iter().flat_map(|lp| &lp.edges).any(|&(e, _)| {
        edges[e]
            .samples
            .iter()
            .any(|&p| geom::dist(p, apex) < reach)
    }) {
        return;
    }
    let turns = |lp: &Loop| {
        let angles: Vec<f64> = lp
            .edges
            .iter()
            .flat_map(|&(e, forward)| {
                let samples = &edges[e].samples;
                let ordered: Box<dyn Iterator<Item = &V3>> = if forward {
                    Box::new(samples.iter())
                } else {
                    Box::new(samples.iter().rev())
                };
                ordered.map(|&p| {
                    let l = frame.to_local(p);
                    l[1].atan2(l[0])
                })
            })
            .collect();
        let swept: f64 = angles
            .iter()
            .zip(angles.iter().cycle().skip(1))
            .map(|(a, b)| {
                let d = b - a;
                d - TAU * (d / TAU).round()
            })
            .sum();
        (swept / TAU).round() != 0.0
    };
    if loops.iter().filter(|lp| turns(lp)).count() == 1 {
        loops.push(Loop {
            edges: Vec::new(),
            vertex: Some(apex),
        });
    }
}

struct Chain {
    verts: Vec<u32>,
    closed: bool,
}

fn trace_pair_chains(steps: &[(u32, u32)], corners: &HashMap<u32, usize>) -> Option<Vec<Chain>> {
    let mut out_map: HashMap<u32, Vec<usize>> = HashMap::with_capacity(steps.len());
    let mut in_count: HashMap<u32, usize> = HashMap::with_capacity(steps.len());
    for (idx, &(u, v)) in steps.iter().enumerate() {
        out_map.entry(u).or_default().push(idx);
        *in_count.entry(v).or_default() += 1;
    }

    let mut used = vec![false; steps.len()];
    let mut chains = Vec::new();

    let trace_from = |first_step: usize, used: &mut [bool]| -> Option<Chain> {
        let (start_v, mut cur_v) = steps[first_step];
        used[first_step] = true;
        let mut verts = vec![start_v, cur_v];
        while !corners.contains_key(&cur_v) && cur_v != start_v {
            let next_list = out_map.get(&cur_v)?;
            let next_step = next_list.iter().copied().find(|&idx| !used[idx])?;
            used[next_step] = true;
            cur_v = steps[next_step].1;
            verts.push(cur_v);
        }
        let closed = cur_v == start_v && !corners.contains_key(&start_v);
        Some(Chain { verts, closed })
    };

    for (idx, &(u, _)) in steps.iter().enumerate() {
        if used[idx] {
            continue;
        }
        let is_start = corners.contains_key(&u) || in_count.get(&u).copied().unwrap_or(0) == 0;
        if is_start {
            chains.push(trace_from(idx, &mut used)?);
        }
    }

    for idx in 0..steps.len() {
        if !used[idx] {
            chains.push(trace_from(idx, &mut used)?);
        }
    }

    Some(chains)
}

#[allow(clippy::too_many_arguments)]
fn build_topological_edge(
    p: usize,
    q: usize,
    chain: &Chain,
    patches: &[Patch],
    mesh_verts: &[V3],
    diag: f64,
    corner_ids: &HashMap<u32, usize>,
    corner_positions: &HashMap<u32, V3>,
    next_vertex_id: &mut usize,
    vertex_pos_by_id: &mut HashMap<usize, V3>,
    all_edges: &mut Vec<Edge>,
) -> Option<usize> {
    let sp = &patches[p].surface;
    let sq = &patches[q].surface;
    if chain.verts.len() < 2 {
        return None;
    }

    let mid_idx = (chain.verts.len() / 2).saturating_sub(1);
    let m0 = mesh_verts[chain.verts[mid_idx] as usize];
    let m1 = mesh_verts[chain.verts[mid_idx + 1] as usize];
    let chain_mid = geom::scale(geom::add(m0, m1), 0.5);
    let chain_tan = geom::sub(m1, m0);

    let open_endpoints = || -> Option<((usize, usize), V3, V3)> {
        let first_mv = *chain.verts.first()?;
        let last_mv = *chain.verts.last()?;
        let v0 = *corner_ids.get(&first_mv)?;
        let v1 = *corner_ids.get(&last_mv)?;
        let p0 = *corner_positions.get(&first_mv)?;
        let p1 = *corner_positions.get(&last_mv)?;
        Some(((v0, v1), p0, p1))
    };

    // A plane cuts a round face in a closed line only right round its axis. One that comes back without
    // is the rim of a ledge, whose flat was too shallow to be seen.
    if chain.closed
        && let (FittedSurface::Plane { .. }, round) | (round, FittedSurface::Plane { .. }) =
            (sp, sq)
        && let FittedSurface::Cylinder { frame, .. } | FittedSurface::Cone { frame, .. } = round
    {
        let angle = |v: u32| {
            let l = frame.to_local(mesh_verts[v as usize]);
            l[1].atan2(l[0])
        };
        let steps = chain.verts.windows(2).map(|w| {
            let step = angle(w[1]) - angle(w[0]);
            step - TAU * (step / TAU).round()
        });
        if steps.sum::<f64>().abs() < PI {
            return None;
        }
    }

    // Whether planes across the axis of a round face may count as square to it: the edge then lies this
    // near its plane.
    let near = 4.0 * (diag * 2e-5).max(1e-5);
    let square = |dot: f64, radius: f64| {
        radius * (1.0 - dot * dot).max(0.0).sqrt() <= near.max(1e-3 * radius)
    };
    // Whether the chain is straight, for a plane along the axis.
    let straight = || {
        let ends = [chain.verts[0], chain.verts[chain.verts.len() - 1]];
        let [p0, p1] = ends.map(|v| mesh_verts[v as usize]);
        geom::unit(geom::sub(p1, p0)).is_some_and(|along| {
            chain
                .verts
                .iter()
                .all(|&v| point_to_line_dist(mesh_verts[v as usize], p0, along) <= near)
        })
    };

    // Case 1: Plane ∩ Plane -> straight Line.
    if matches!(sp, FittedSurface::Plane { .. }) && matches!(sq, FittedSurface::Plane { .. }) {
        if chain.closed {
            return None;
        }
        let (verts_id, p0, p1) = open_endpoints()?;
        let dir = geom::unit(geom::sub(p1, p0))?;
        let curve = Curve::Line { origin: p0, dir };
        let edge_idx = all_edges.len();
        all_edges.push(Edge::new(curve, p0, p1, verts_id, true, vec![p0, p1]));
        return Some(edge_idx);
    }

    // Case 2: Plane ∩ Cylinder (perpendicular circle, oblique ellipse, or parallel generator line).
    if let Some((plane_frame, cyl_frame, radius)) = match (sp, sq) {
        (
            FittedSurface::Plane { frame: pf },
            FittedSurface::Cylinder {
                frame: cf, radius, ..
            },
        )
        | (
            FittedSurface::Cylinder {
                frame: cf, radius, ..
            },
            FittedSurface::Plane { frame: pf },
        ) => Some((*pf, *cf, *radius)),
        _ => None,
    } {
        let dot_ax = geom::dot(plane_frame.z, cyl_frame.z);
        let abs_dot = dot_ax.abs();

        // 2a. Parallel plane & cylinder -> straight generator Line.
        if abs_dot <= 2.0_f64.to_radians().sin() && (abs_dot < 1e-6 || straight()) {
            if chain.closed {
                return None;
            }
            let (verts_id, p0, p1) = open_endpoints()?;
            let dir = geom::unit(geom::sub(p1, p0))?;
            let curve = Curve::Line { origin: p0, dir };
            let edge_idx = all_edges.len();
            all_edges.push(Edge::new(curve, p0, p1, verts_id, true, vec![p0, p1]));
            return Some(edge_idx);
        }

        let t = geom::dot(
            geom::sub(plane_frame.origin, cyl_frame.origin),
            plane_frame.z,
        ) / dot_ax;
        let center = geom::add(cyl_frame.origin, geom::scale(cyl_frame.z, t));

        // 2b. Perpendicular plane & cylinder -> exact Circle.
        if square(abs_dot, radius) {
            let cframe = Frame::new(center, cyl_frame.x, cyl_frame.y, cyl_frame.z);
            let curve = Curve::Circle {
                frame: cframe,
                radius,
            };
            let tang_ccw = geom::cross(cframe.z, geom::sub(chain_mid, center));
            let same_sense = geom::dot(chain_tan, tang_ccw) >= 0.0;

            let (verts_id, start, end, closed) = if chain.closed {
                let v_seam = cframe.to_world([radius, 0.0, 0.0]);
                let vid = *next_vertex_id;
                *next_vertex_id += 1;
                vertex_pos_by_id.insert(vid, v_seam);
                ((vid, vid), v_seam, v_seam, true)
            } else {
                let (verts_id, p0, p1) = open_endpoints()?;
                (verts_id, p0, p1, verts_id.0 == verts_id.1)
            };
            let samples = sample_edge(&curve, start, end, same_sense, closed);
            let edge_idx = all_edges.len();
            all_edges.push(Edge::new(curve, start, end, verts_id, same_sense, samples));
            return Some(edge_idx);
        }

        // 2c. Oblique plane & cylinder -> exact Ellipse.
        let z_e = if dot_ax >= 0.0 {
            plane_frame.z
        } else {
            geom::scale(plane_frame.z, -1.0)
        };
        let y_e = geom::unit(geom::cross(z_e, cyl_frame.z))?;
        let x_e = geom::cross(y_e, z_e);
        let major = radius / abs_dot;
        let minor = radius;
        let eframe = Frame::new(center, x_e, y_e, z_e);
        let curve = Curve::Ellipse {
            frame: eframe,
            major,
            minor,
        };
        let tang_ccw = geom::cross(z_e, geom::sub(chain_mid, center));
        let same_sense = geom::dot(chain_tan, tang_ccw) >= 0.0;
        let (verts_id, start, end, closed) = if chain.closed {
            let v_seam = eframe.to_world([major, 0.0, 0.0]);
            let vid = *next_vertex_id;
            *next_vertex_id += 1;
            vertex_pos_by_id.insert(vid, v_seam);
            ((vid, vid), v_seam, v_seam, true)
        } else {
            let (verts_id, p0, p1) = open_endpoints()?;
            (verts_id, p0, p1, verts_id.0 == verts_id.1)
        };
        let samples = sample_edge(&curve, start, end, same_sense, closed);
        let edge_idx = all_edges.len();
        all_edges.push(Edge::new(curve, start, end, verts_id, same_sense, samples));
        return Some(edge_idx);
    }

    // Case 3: Plane ∩ Cone (perpendicular -> Circle).
    if let Some((plane_frame, cone_frame, cone_radius, semi_angle)) = match (sp, sq) {
        (
            FittedSurface::Plane { frame: pf },
            FittedSurface::Cone {
                frame: cf,
                radius,
                semi_angle,
                ..
            },
        )
        | (
            FittedSurface::Cone {
                frame: cf,
                radius,
                semi_angle,
                ..
            },
            FittedSurface::Plane { frame: pf },
        ) => Some((*pf, *cf, *radius, *semi_angle)),
        _ => None,
    } {
        let dot_ax = geom::dot(plane_frame.z, cone_frame.z);
        let mid = geom::sub(chain_mid, cone_frame.origin);
        let there = cone_radius + geom::dot(mid, cone_frame.z) * semi_angle.tan();
        if square(dot_ax, there.abs()) {
            let t = geom::dot(
                geom::sub(plane_frame.origin, cone_frame.origin),
                plane_frame.z,
            ) / dot_ax;
            let center = geom::add(cone_frame.origin, geom::scale(cone_frame.z, t));
            let radius = cone_radius + t * semi_angle.tan();
            if radius > 1e-5 {
                let cframe = Frame::new(center, cone_frame.x, cone_frame.y, cone_frame.z);
                let curve = Curve::Circle {
                    frame: cframe,
                    radius,
                };
                let tang_ccw = geom::cross(cframe.z, geom::sub(chain_mid, center));
                let same_sense = geom::dot(chain_tan, tang_ccw) >= 0.0;
                let (verts_id, start, end, closed) = if chain.closed {
                    let v_seam = cframe.to_world([radius, 0.0, 0.0]);
                    let vid = *next_vertex_id;
                    *next_vertex_id += 1;
                    vertex_pos_by_id.insert(vid, v_seam);
                    ((vid, vid), v_seam, v_seam, true)
                } else {
                    let (verts_id, p0, p1) = open_endpoints()?;
                    (verts_id, p0, p1, verts_id.0 == verts_id.1)
                };
                let samples = sample_edge(&curve, start, end, same_sense, closed);
                let edge_idx = all_edges.len();
                all_edges.push(Edge::new(curve, start, end, verts_id, same_sense, samples));
                return Some(edge_idx);
            }
        }
    }

    // Case 4: Coaxial Cylinder ∩ Cone (e.g. countersink or drill-point meeting bore -> Circle).
    if let Some((cyl_frame, cyl_r, cone_frame, cone_r, semi_angle)) = match (sp, sq) {
        (
            FittedSurface::Cylinder {
                frame: cf,
                radius: cr,
                ..
            },
            FittedSurface::Cone {
                frame: kf,
                radius: kr,
                semi_angle,
                ..
            },
        )
        | (
            FittedSurface::Cone {
                frame: kf,
                radius: kr,
                semi_angle,
                ..
            },
            FittedSurface::Cylinder {
                frame: cf,
                radius: cr,
                ..
            },
        ) => Some((*cf, *cr, *kf, *kr, *semi_angle)),
        _ => None,
    } && geom::dot(cyl_frame.z, cone_frame.z).abs() >= 2.0_f64.to_radians().cos()
        && point_to_line_dist(cone_frame.origin, cyl_frame.origin, cyl_frame.z)
            <= (cyl_r * 0.02).max(diag * 2e-4).max(1e-4)
    {
        let z_cone = (cyl_r - cone_r) / semi_angle.tan();
        let center_cone = geom::add(cone_frame.origin, geom::scale(cone_frame.z, z_cone));
        let t_cyl = geom::dot(geom::sub(center_cone, cyl_frame.origin), cyl_frame.z);
        let center = geom::add(cyl_frame.origin, geom::scale(cyl_frame.z, t_cyl));
        let cframe = Frame::new(center, cyl_frame.x, cyl_frame.y, cyl_frame.z);
        let curve = Curve::Circle {
            frame: cframe,
            radius: cyl_r,
        };
        let tang_ccw = geom::cross(cframe.z, geom::sub(chain_mid, center));
        let same_sense = geom::dot(chain_tan, tang_ccw) >= 0.0;
        let (verts_id, start, end, closed) = if chain.closed {
            let v_seam = cframe.to_world([cyl_r, 0.0, 0.0]);
            let vid = *next_vertex_id;
            *next_vertex_id += 1;
            vertex_pos_by_id.insert(vid, v_seam);
            ((vid, vid), v_seam, v_seam, true)
        } else {
            let (verts_id, p0, p1) = open_endpoints()?;
            (verts_id, p0, p1, verts_id.0 == verts_id.1)
        };
        let samples = sample_edge(&curve, start, end, same_sense, closed);
        let edge_idx = all_edges.len();
        all_edges.push(Edge::new(curve, start, end, verts_id, same_sense, samples));
        return Some(edge_idx);
    }

    // Case 5: Coaxial Cone ∩ Cone -> exact Circle.
    if let (
        FittedSurface::Cone {
            frame: fa,
            radius: ra,
            semi_angle: sa,
            ..
        },
        FittedSurface::Cone {
            frame: fb,
            radius: rb,
            semi_angle: sb,
            ..
        },
    ) = (sp, sq)
        && geom::dot(fa.z, fb.z).abs() >= 2.0_f64.to_radians().cos()
        && point_to_line_dist(fb.origin, fa.origin, fa.z)
            <= (ra.max(*rb) * 0.02).max(diag * 2e-4).max(1e-4)
    {
        let sign = if geom::dot(fa.z, fb.z) >= 0.0 {
            1.0
        } else {
            -1.0
        };
        let dz0 = geom::dot(geom::sub(fb.origin, fa.origin), fa.z);
        // Solve ra + z * tan(sa) = rb + sign * (z - dz0) * tan(sb).
        let ta = sa.tan();
        let tb = sign * sb.tan();
        let denom = ta - tb;
        if denom.abs() > 1e-6 {
            let z = (rb - ra - tb * dz0) / denom;
            let radius = ra + z * ta;
            if radius > 1e-5 {
                let center = geom::add(fa.origin, geom::scale(fa.z, z));
                let cframe = Frame::new(center, fa.x, fa.y, fa.z);
                let curve = Curve::Circle {
                    frame: cframe,
                    radius,
                };
                let tang_ccw = geom::cross(cframe.z, geom::sub(chain_mid, center));
                let same_sense = geom::dot(chain_tan, tang_ccw) >= 0.0;
                let (verts_id, start, end, closed) = if chain.closed {
                    let v_seam = cframe.to_world([radius, 0.0, 0.0]);
                    let vid = *next_vertex_id;
                    *next_vertex_id += 1;
                    vertex_pos_by_id.insert(vid, v_seam);
                    ((vid, vid), v_seam, v_seam, true)
                } else {
                    let (verts_id, p0, p1) = open_endpoints()?;
                    (verts_id, p0, p1, verts_id.0 == verts_id.1)
                };
                let samples = sample_edge(&curve, start, end, same_sense, closed);
                let edge_idx = all_edges.len();
                all_edges.push(Edge::new(curve, start, end, verts_id, same_sense, samples));
                return Some(edge_idx);
            }
        }
    }

    // Case 6: General intersection curve (e.g. cylinder ∩ cylinder, oblique cone): snap polyline
    // onto both surfaces and wrap as a degree-1 NURBS curve.
    let s1 = sp.to_surface();
    let s2 = sq.to_surface();
    let mut pts: Vec<V3> = chain
        .verts
        .iter()
        .map(|&mv| {
            if let Some(&pos) = corner_positions.get(&mv) {
                pos
            } else {
                snap_to_two_surfaces(mesh_verts[mv as usize], &s1, &s2, diag)
            }
        })
        .collect();
    if pts.len() < 2 {
        return None;
    }
    let (verts_id, start, end) = if chain.closed {
        let p0 = pts[0];
        if let Some(last) = pts.last_mut() {
            *last = p0;
        }
        let vid = *next_vertex_id;
        *next_vertex_id += 1;
        vertex_pos_by_id.insert(vid, p0);
        ((vid, vid), p0, p0)
    } else {
        let (verts_id, p0, p1) = open_endpoints()?;
        pts[0] = p0;
        if let Some(last) = pts.last_mut() {
            *last = p1;
        }
        (verts_id, p0, p1)
    };
    let n_pts = pts.len();
    let mut params = Vec::with_capacity(n_pts);
    params.push(0.0);
    let mut total_len = 0.0;
    for w in pts.windows(2) {
        total_len += geom::dist(w[0], w[1]).max(1e-9);
        params.push(total_len);
    }
    let inv = 1.0 / total_len.max(1e-9);
    let mut knots = Vec::with_capacity(n_pts + 2);
    knots.push(0.0);
    for t in &params {
        knots.push(*t * inv);
    }
    knots.push(1.0);
    let weights = vec![1.0; n_pts];
    let nurbs = NurbsCurve::new(1, pts.clone(), weights, knots)?;
    let edge_idx = all_edges.len();
    all_edges.push(Edge::new(
        Curve::Nurbs(nurbs),
        start,
        end,
        verts_id,
        true,
        pts,
    ));
    Some(edge_idx)
}

fn assemble_face_loops(uses: &[(usize, bool)], edges: &[Edge]) -> Option<Vec<Loop>> {
    if uses.is_empty() {
        return None;
    }
    let start_vid = |e: usize, fwd: bool| {
        if fwd {
            edges[e].vertices.0
        } else {
            edges[e].vertices.1
        }
    };
    let end_vid = |e: usize, fwd: bool| {
        if fwd {
            edges[e].vertices.1
        } else {
            edges[e].vertices.0
        }
    };

    let mut used = vec![false; uses.len()];
    let mut loops = Vec::new();

    for (i, &(e, fwd)) in uses.iter().enumerate() {
        if edges[e].is_closed() {
            used[i] = true;
            loops.push(Loop::new(vec![(e, fwd)]));
        }
    }

    for start_i in 0..uses.len() {
        if used[start_i] {
            continue;
        }
        let (e0, fwd0) = uses[start_i];
        let loop_start = start_vid(e0, fwd0);
        let mut cur_end = end_vid(e0, fwd0);
        used[start_i] = true;
        let mut chain = vec![(e0, fwd0)];

        while cur_end != loop_start {
            let next_i = (0..uses.len())
                .find(|&j| !used[j] && start_vid(uses[j].0, uses[j].1) == cur_end)?;
            used[next_i] = true;
            let (en, fwdn) = uses[next_i];
            chain.push((en, fwdn));
            cur_end = end_vid(en, fwdn);
        }
        loops.push(Loop::new(chain));
    }

    Some(loops)
}

fn maybe_join_periodic_seam(loops: &mut Vec<Loop>, frame: Frame, edges: &mut Vec<Edge>) {
    let mut closed_circles: Vec<(usize, f64)> = Vec::new();
    for (li, lp) in loops.iter().enumerate() {
        if lp.edges.len() == 1 {
            let (e, _) = lp.edges[0];
            if edges[e].is_closed()
                && let Curve::Circle { frame: cf, .. } = edges[e].curve
                && geom::dot(cf.z, frame.z).abs() >= 2.0_f64.to_radians().cos()
            {
                let z = geom::dot(geom::sub(cf.origin, frame.origin), frame.z);
                closed_circles.push((li, z));
            }
        }
    }
    if closed_circles.len() != 2 {
        return;
    }
    closed_circles.sort_by(|a, b| a.1.total_cmp(&b.1));
    let (li_bot, z_bot) = closed_circles[0];
    let (li_top, z_top) = closed_circles[1];
    if (z_top - z_bot).abs() <= 1e-6 {
        return;
    }
    let (e_bot, d_bot) = loops[li_bot].edges[0];
    let (e_top, d_top) = loops[li_top].edges[0];

    let p_bot = edges[e_bot].start;
    let p_top = edges[e_top].start;
    let lb = frame.to_local(p_bot);
    let lt = frame.to_local(p_top);
    let ub = lb[1].atan2(lb[0]).rem_euclid(TAU);
    let ut = lt[1].atan2(lt[0]).rem_euclid(TAU);
    let du = (ub - ut).rem_euclid(TAU);
    if du > 1e-3 && (TAU - du) > 1e-3 {
        return;
    }
    let Some(seam_dir) = geom::unit(geom::sub(p_top, p_bot)) else {
        return;
    };
    let seam_idx = edges.len();
    edges.push(Edge::new(
        Curve::Line {
            origin: p_bot,
            dir: seam_dir,
        },
        p_bot,
        p_top,
        (edges[e_bot].vertices.0, edges[e_top].vertices.0),
        true,
        vec![p_bot, p_top],
    ));

    let combined = Loop::new(vec![
        (e_bot, d_bot),
        (seam_idx, true),
        (e_top, d_top),
        (seam_idx, false),
    ]);
    let hi = li_bot.max(li_top);
    let lo = li_bot.min(li_top);
    loops.remove(hi);
    loops.remove(lo);
    loops.insert(0, combined);
}

fn order_planar_loops(loops: &mut [Loop], frame: Frame, edges: &[Edge]) {
    if loops.len() <= 1 {
        return;
    }
    let loop_area = |lp: &Loop| -> f64 {
        let mut pts = Vec::new();
        for &(e, fwd) in &lp.edges {
            let s = &edges[e].samples;
            if fwd {
                for &p in s.iter().take(s.len().saturating_sub(1)) {
                    let l = frame.to_local(p);
                    pts.push((l[0], l[1]));
                }
            } else {
                for &p in s.iter().skip(1).rev() {
                    let l = frame.to_local(p);
                    pts.push((l[0], l[1]));
                }
            }
        }
        if pts.len() < 3 {
            return 0.0;
        }
        let (u0, v0) = pts[0];
        let mut area2 = 0.0;
        for i in 0..pts.len() {
            let a = pts[i];
            let b = pts[(i + 1) % pts.len()];
            area2 += (a.0 - u0) * (b.1 - v0) - (b.0 - u0) * (a.1 - v0);
        }
        0.5 * area2.abs()
    };
    let mut best_i = 0;
    let mut best_area = -1.0;
    for (i, lp) in loops.iter().enumerate() {
        let a = loop_area(lp);
        if a > best_area {
            best_area = a;
            best_i = i;
        }
    }
    if best_i != 0 {
        loops.swap(0, best_i);
    }
}

fn snap_corner_vertex(p0: V3, patch_indices: &[usize], patches: &[Patch], diag: f64) -> V3 {
    let surfaces: Vec<Surface> = patch_indices
        .iter()
        .map(|&i| patches[i].surface.to_surface())
        .collect();
    if surfaces.is_empty() {
        return p0;
    }
    let mut p = p0;
    let max_move = (0.02 * diag).max(1e-4);
    let init_err = max_surface_err(p0, &surfaces);
    for _ in 0..10 {
        let mut jtj = [[0.0; 3]; 3];
        let mut jtr = [0.0; 3];
        for s in &surfaces {
            let Some((u, v)) = s.parameters(p, None) else {
                continue;
            };
            let foot = s.value(u, v);
            let Some(n) = s.normal(u, v) else {
                continue;
            };
            let r = geom::dot(n, geom::sub(foot, p));
            for i in 0..3 {
                for j in 0..3 {
                    jtj[i][j] += n[i] * n[j];
                }
                jtr[i] += n[i] * r;
            }
        }
        for i in 0..3 {
            jtj[i][i] += 1e-12;
        }
        let Some(dp) = solve3(jtj, jtr) else {
            break;
        };
        let next = geom::add(p, dp);
        if !next.iter().all(|c| c.is_finite()) || geom::dist(next, p0) > max_move {
            break;
        }
        p = next;
        if geom::norm(dp) < 1e-12 {
            break;
        }
    }
    if max_surface_err(p, &surfaces) <= init_err + 1e-9 {
        p
    } else {
        p0
    }
}

fn snap_to_two_surfaces(p0: V3, s1: &Surface, s2: &Surface, diag: f64) -> V3 {
    let mut p = p0;
    let max_move = (0.02 * diag).max(1e-4);
    for _ in 0..8 {
        let mut jtj = [[0.0; 3]; 3];
        let mut jtr = [0.0; 3];
        for s in [s1, s2] {
            let Some((u, v)) = s.parameters(p, None) else {
                continue;
            };
            let foot = s.value(u, v);
            let Some(n) = s.normal(u, v) else {
                continue;
            };
            let r = geom::dot(n, geom::sub(foot, p));
            for i in 0..3 {
                for j in 0..3 {
                    jtj[i][j] += n[i] * n[j];
                }
                jtr[i] += n[i] * r;
            }
        }
        for i in 0..3 {
            jtj[i][i] += 1e-9;
        }
        let Some(dp) = solve3(jtj, jtr) else {
            break;
        };
        let next = geom::add(p, dp);
        if !next.iter().all(|c| c.is_finite()) || geom::dist(next, p0) > max_move {
            break;
        }
        p = next;
        if geom::norm(dp) < 1e-11 {
            break;
        }
    }
    p
}

fn max_surface_err(p: V3, surfaces: &[Surface]) -> f64 {
    surfaces
        .iter()
        .filter_map(|s| s.foot(p).map(|f| geom::dist(p, f)))
        .fold(0.0_f64, f64::max)
}

fn point_to_line_dist(p: V3, origin: V3, dir: V3) -> f64 {
    let q = geom::sub(p, origin);
    geom::norm(geom::sub(q, geom::scale(dir, geom::dot(q, dir))))
}

fn angular_span(angles: &mut [f64]) -> f64 {
    if angles.len() < 2 {
        return 0.0;
    }
    angles.sort_by(f64::total_cmp);
    let mut max_gap = 0.0_f64;
    for w in angles.windows(2) {
        max_gap = max_gap.max(w[1] - w[0]);
    }
    if let (Some(&first), Some(&last)) = (angles.first(), angles.last()) {
        max_gap = max_gap.max(first + TAU - last);
    }
    (TAU - max_gap).max(0.0)
}

fn canonical_axis(v: V3) -> V3 {
    let idx = geom::dominant_axis_preferring_z(v);
    if v[idx] < 0.0 {
        geom::scale(v, -1.0)
    } else {
        v
    }
}

fn make_frame(origin: V3, z: V3) -> Frame {
    let x = geom::default_x_axis(z);
    Frame::new(origin, x, geom::cross(z, x), z)
}

fn centroid(points: &[V3]) -> V3 {
    let n = points.len().max(1) as f64;
    points
        .iter()
        .fold([0.0; 3], |acc, &p| geom::add(acc, p))
        .map(|c| c / n)
}

fn scatter(vectors: impl Iterator<Item = V3>) -> [[f64; 3]; 3] {
    let mut m = [[0.0; 3]; 3];
    for v in vectors {
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] += v[i] * v[j];
            }
        }
    }
    m
}

/// Eigenvalues (ascending) and unit eigenvectors of a symmetric 3x3 matrix via Jacobi rotations.
fn eigen(mut a: [[f64; 3]; 3]) -> ([f64; 3], [V3; 3]) {
    let mut v = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..50 {
        let (mut p, mut q, mut big) = (0, 1, 0.0);
        for i in 0..3 {
            for j in i + 1..3 {
                if a[i][j].abs() > big {
                    (p, q, big) = (i, j, a[i][j].abs());
                }
            }
        }
        if big <= 1e-300 {
            break;
        }
        let theta = 0.5 * (a[q][q] - a[p][p]) / a[p][q];
        let t = if theta == 0.0 {
            1.0
        } else {
            theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt())
        };
        let (c, s) = (1.0 / (t * t + 1.0).sqrt(), t / (t * t + 1.0).sqrt());
        for k in 0..3 {
            let (akp, akq) = (a[k][p], a[k][q]);
            a[k][p] = c * akp - s * akq;
            a[k][q] = s * akp + c * akq;
        }
        for k in 0..3 {
            let (apk, aqk) = (a[p][k], a[q][k]);
            a[p][k] = c * apk - s * aqk;
            a[q][k] = s * apk + c * aqk;
        }
        for row in &mut v {
            let (vp, vq) = (row[p], row[q]);
            row[p] = c * vp - s * vq;
            row[q] = s * vp + c * vq;
        }
    }
    let mut order = [0, 1, 2];
    order.sort_by(|&i, &j| a[i][i].total_cmp(&a[j][j]));
    let values = order.map(|i| a[i][i]);
    let vectors = order.map(|i| geom::unit([v[0][i], v[1][i], v[2][i]]).unwrap_or([0.0, 0.0, 1.0]));
    (values, vectors)
}

fn fit_circle(points: &[(f64, f64)]) -> Option<(f64, f64, f64)> {
    let mut a = [[0.0; 3]; 3];
    let mut b = [0.0; 3];
    for &(x, y) in points {
        let row = [x, y, 1.0];
        let z = -(x * x + y * y);
        for i in 0..3 {
            for j in 0..3 {
                a[i][j] += row[i] * row[j];
            }
            b[i] += row[i] * z;
        }
    }
    let [d, e, f] = solve3(a, b)?;
    let (mut cx, mut cy) = (-0.5 * d, -0.5 * e);
    let mut r = (cx * cx + cy * cy - f).max(0.0).sqrt();
    for _ in 0..20 {
        let mut jtj = [[0.0; 3]; 3];
        let mut jtr = [0.0; 3];
        for &(x, y) in points {
            let (dx, dy) = (x - cx, y - cy);
            let rho = dx.hypot(dy).max(f64::MIN_POSITIVE);
            let res = rho - r;
            let jac = [-dx / rho, -dy / rho, -1.0];
            for i in 0..3 {
                for j in 0..3 {
                    jtj[i][j] += jac[i] * jac[j];
                }
                jtr[i] += jac[i] * res;
            }
        }
        let Some([sx, sy, sr]) = solve3(jtj, jtr) else {
            break;
        };
        (cx, cy, r) = (cx - sx, cy - sy, r - sr);
        if sx.abs().max(sy.abs()).max(sr.abs()) <= 1e-13 * r.abs().max(1.0) {
            break;
        }
    }
    (r.is_finite() && r > 0.0 && cx.is_finite() && cy.is_finite()).then_some((cx, cy, r))
}

fn solve3(a: [[f64; 3]; 3], b: [f64; 3]) -> Option<[f64; 3]> {
    let det = |m: [[f64; 3]; 3]| geom::dot(m[0], geom::cross(m[1], m[2]));
    let d = det(a);
    if !d.is_finite() || d.abs() <= 1e-300 {
        return None;
    }
    Some([0, 1, 2].map(|k| {
        let mut m = a;
        for i in 0..3 {
            m[i][k] = b[i];
        }
        det(m) / d
    }))
}

fn solve4(mut a: [[f64; 4]; 4], mut b: [f64; 4]) -> Option<[f64; 4]> {
    for col in 0..4 {
        let pivot = (col..4).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))?;
        if !a[pivot][col].is_finite() || a[pivot][col].abs() <= 1e-300 {
            return None;
        }
        a.swap(col, pivot);
        b.swap(col, pivot);
        for row in col + 1..4 {
            let k = a[row][col] / a[col][col];
            for c in col..4 {
                a[row][c] -= k * a[col][c];
            }
            b[row] -= k * b[col];
        }
    }
    let mut x = [0.0; 4];
    for row in (0..4).rev() {
        let s: f64 = (row + 1..4).map(|c| a[row][c] * x[c]).sum();
        x[row] = (b[row] - s) / a[row][row];
    }
    x.iter().all(|v| v.is_finite()).then_some(x)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{FRAC_PI_2, PI};

    /// Build a watertight triangulated 60 x 40 x 10 mm plate with two Ø8 mm through-holes.
    fn plate_with_two_holes_tris(circle_segs: usize) -> Vec<[V3; 3]> {
        let (hy, z0, z1) = (20.0_f64, 0.0_f64, 10.0_f64);
        let r = 4.0_f64;
        let q = circle_segs / 4;
        assert!(q >= 3 && circle_segs == q * 4);
        let half_w = 15.0_f64;
        let corner_ang = [
            f64::atan2(-hy, -half_w),
            f64::atan2(-hy, half_w),
            f64::atan2(hy, half_w),
            f64::atan2(hy, -half_w),
        ];
        let mut angles = Vec::with_capacity(circle_segs);
        for quad in 0..4 {
            let a0 = corner_ang[quad];
            let mut a1 = corner_ang[(quad + 1) % 4];
            if a1 <= a0 {
                a1 += TAU;
            }
            for s in 0..q {
                angles.push(a0 + (a1 - a0) * s as f64 / q as f64);
            }
        }
        let ray_to_box = |ang: f64| -> [f64; 2] {
            let (c, s) = (ang.cos(), ang.sin());
            let tx = if c.abs() > 1e-12 {
                half_w / c.abs()
            } else {
                f64::INFINITY
            };
            let ty = if s.abs() > 1e-12 {
                hy / s.abs()
            } else {
                f64::INFINITY
            };
            let t = tx.min(ty);
            [c * t, s * t]
        };
        let mut tris = Vec::with_capacity(circle_segs * 12);
        for &cx in &[-15.0_f64, 15.0_f64] {
            let ring: Vec<[f64; 2]> = angles
                .iter()
                .map(|&a| [cx + r * a.cos(), r * a.sin()])
                .collect();
            let outer: Vec<[f64; 2]> = angles
                .iter()
                .map(|&a| {
                    let b = ray_to_box(a);
                    [cx + b[0], b[1]]
                })
                .collect();
            for k in 0..circle_segs {
                let k1 = (k + 1) % circle_segs;
                let (i0, i1, o0, o1) = (ring[k], ring[k1], outer[k], outer[k1]);
                tris.push([[i0[0], i0[1], z1], [o0[0], o0[1], z1], [o1[0], o1[1], z1]]);
                tris.push([[i0[0], i0[1], z1], [o1[0], o1[1], z1], [i1[0], i1[1], z1]]);
                tris.push([[i0[0], i0[1], z0], [o1[0], o1[1], z0], [o0[0], o0[1], z0]]);
                tris.push([[i0[0], i0[1], z0], [i1[0], i1[1], z0], [o1[0], o1[1], z0]]);
                let bi0 = [i0[0], i0[1], z0];
                let bi1 = [i1[0], i1[1], z0];
                let ti1 = [i1[0], i1[1], z1];
                let ti0 = [i0[0], i0[1], z1];
                tris.push([bi0, ti1, bi1]);
                tris.push([bi0, ti0, ti1]);
                let on_seam = o0[0].abs() < 1e-9 && o1[0].abs() < 1e-9;
                if !on_seam {
                    let bo0 = [o0[0], o0[1], z0];
                    let bo1 = [o1[0], o1[1], z0];
                    let to1 = [o1[0], o1[1], z1];
                    let to0 = [o0[0], o0[1], z1];
                    tris.push([bo0, bo1, to1]);
                    tris.push([bo0, to1, to0]);
                }
            }
        }
        tris
    }

    /// Extrude a 2D closed CCW polygon `outer` (optional single CCW `inner` hole loop) along z0..z1.
    /// When `inner` is `None`, caps are fans from `[0, 0]` (suitable for star-shaped profiles);
    /// when `inner` is `Some`, `outer` and `inner` must have matching length and radial correspondence.
    fn extrude_ring(
        outer: &[[f64; 2]],
        inner: Option<&[[f64; 2]]>,
        z0: f64,
        z1: f64,
    ) -> Vec<[V3; 3]> {
        let n = outer.len();
        let mut tris = Vec::new();
        for k in 0..n {
            let k1 = (k + 1) % n;
            let (o0, o1) = (outer[k], outer[k1]);
            // Outer wall (outward)
            tris.push([[o0[0], o0[1], z0], [o1[0], o1[1], z0], [o1[0], o1[1], z1]]);
            tris.push([[o0[0], o0[1], z0], [o1[0], o1[1], z1], [o0[0], o0[1], z1]]);
            if let Some(inn) = inner {
                let (i0, i1) = (inn[k], inn[k1]);
                // Top (+z)
                tris.push([[i0[0], i0[1], z1], [o0[0], o0[1], z1], [o1[0], o1[1], z1]]);
                tris.push([[i0[0], i0[1], z1], [o1[0], o1[1], z1], [i1[0], i1[1], z1]]);
                // Bottom (-z)
                tris.push([[i0[0], i0[1], z0], [o1[0], o1[1], z0], [o0[0], o0[1], z0]]);
                tris.push([[i0[0], i0[1], z0], [i1[0], i1[1], z0], [o1[0], o1[1], z0]]);
                // Inner bore wall (pointing inward)
                tris.push([[i0[0], i0[1], z0], [i1[0], i1[1], z1], [i1[0], i1[1], z0]]);
                tris.push([[i0[0], i0[1], z0], [i0[0], i0[1], z1], [i1[0], i1[1], z1]]);
            } else {
                tris.push([[0.0, 0.0, z1], [o0[0], o0[1], z1], [o1[0], o1[1], z1]]);
                tris.push([[0.0, 0.0, z0], [o1[0], o1[1], z0], [o0[0], o0[1], z0]]);
            }
        }
        tris
    }

    fn box_tris(lo: V3, hi: V3, inward: bool) -> Vec<[V3; 3]> {
        let p = [
            [lo[0], lo[1], lo[2]],
            [hi[0], lo[1], lo[2]],
            [hi[0], hi[1], lo[2]],
            [lo[0], hi[1], lo[2]],
            [lo[0], lo[1], hi[2]],
            [hi[0], lo[1], hi[2]],
            [hi[0], hi[1], hi[2]],
            [lo[0], hi[1], hi[2]],
        ];
        let quads = [
            [0, 3, 2, 1], // -z
            [4, 5, 6, 7], // +z
            [0, 1, 5, 4], // -y
            [2, 3, 7, 6], // +y
            [0, 4, 7, 3], // -x
            [1, 2, 6, 5], // +x
        ];
        let mut tris = Vec::with_capacity(12);
        for [a, b, c, d] in quads {
            if inward {
                tris.push([p[a], p[c], p[b]]);
                tris.push([p[a], p[d], p[c]]);
            } else {
                tris.push([p[a], p[b], p[c]]);
                tris.push([p[a], p[c], p[d]]);
            }
        }
        tris
    }

    fn uv_sphere_tris(lat: usize, lon: usize, radius: f64) -> Vec<[V3; 3]> {
        let pt = |i: usize, j: usize| -> V3 {
            let phi = -FRAC_PI_2 + PI * i as f64 / lat as f64;
            let theta = TAU * (j % lon) as f64 / lon as f64;
            [
                radius * phi.cos() * theta.cos(),
                radius * phi.cos() * theta.sin(),
                radius * phi.sin(),
            ]
        };
        let mut tris = Vec::with_capacity(lat * lon * 2);
        for i in 0..lat {
            for j in 0..lon {
                let p00 = pt(i, j);
                let p01 = pt(i, j + 1);
                let p10 = pt(i + 1, j);
                let p11 = pt(i + 1, j + 1);
                if i > 0 {
                    tris.push([p00, p01, p11]);
                }
                if i + 1 < lat {
                    tris.push([p00, p11, p10]);
                }
            }
        }
        tris
    }

    #[test]
    fn converts_plate_with_two_through_holes_to_valid_analytic_brep() {
        let tris = plate_with_two_holes_tris(64);
        let conv = triangles_to_part(&tris);
        assert!(conv.converted, "warnings: {:?}", conv.warnings);
        assert_eq!(conv.plane_count, 6);
        assert_eq!(conv.cylinder_count, 2);
        assert_eq!(conv.cone_count, 0);
        assert_eq!(conv.part.faces.len(), 8);
        assert_eq!(conv.part.solids.len(), 1);
        assert!(conv.part.solid_is_geometrically_valid(0));
        let (vol, _) = conv.part.solid_mass(0).unwrap();
        let expected = 60.0 * 40.0 * 10.0 - 2.0 * PI * 16.0 * 10.0;
        assert!(
            (vol - expected).abs() < 1.0,
            "volume {vol} vs expected {expected}"
        );
    }

    #[test]
    fn converts_corner_filleted_plate_and_obround_slot_with_tangent_transitions() {
        // 1) Corner-filleted rectangular plate (60 x 40 x 10, R = 6 corner fillets).
        let (hx, hy, rf, segs) = (30.0_f64, 20.0_f64, 6.0_f64, 12usize);
        let centers = [
            (hx - rf, -hy + rf, -FRAC_PI_2, 0.0),
            (hx - rf, hy - rf, 0.0, FRAC_PI_2),
            (-hx + rf, hy - rf, FRAC_PI_2, PI),
            (-hx + rf, -hy + rf, PI, 1.5 * PI),
        ];
        let mut poly = Vec::new();
        for (cx, cy, a0, a1) in centers {
            for s in 0..=segs {
                let a = a0 + (a1 - a0) * s as f64 / segs as f64;
                poly.push([cx + rf * a.cos(), cy + rf * a.sin()]);
            }
        }
        let tris = extrude_ring(&poly, None, 0.0, 10.0);
        let conv = triangles_to_part(&tris);
        assert!(
            conv.converted,
            "filleted plate warnings: {:?}",
            conv.warnings
        );
        assert_eq!(conv.plane_count, 6, "top, bottom + 4 flat outer walls");
        assert_eq!(conv.cylinder_count, 4, "4 tangent corner fillet cylinders");
        assert!(conv.part.solid_is_geometrically_valid(0));

        // 2) Rectangular plate with a centred obround through-slot (length 24, width 8 -> R = 4).
        let (sr, sh) = (4.0_f64, 8.0_f64); // slot centres at x = ±8
        let mut slot = Vec::new();
        // Right semicircle (-pi/2 .. +pi/2)
        for s in 0..=16 {
            let a = -FRAC_PI_2 + PI * s as f64 / 16.0;
            slot.push([sh + sr * a.cos(), sr * a.sin()]);
        }
        // Left semicircle (+pi/2 .. 3pi/2)
        for s in 0..=16 {
            let a = FRAC_PI_2 + PI * s as f64 / 16.0;
            slot.push([-sh + sr * a.cos(), sr * a.sin()]);
        }
        // Project each slot point radially onto outer 60 x 40 rectangle.
        let outer: Vec<[f64; 2]> = slot
            .iter()
            .map(|&[x, y]| {
                let tx = if x.abs() > 1e-12 {
                    hx / x.abs()
                } else {
                    f64::INFINITY
                };
                let ty = if y.abs() > 1e-12 {
                    hy / y.abs()
                } else {
                    f64::INFINITY
                };
                let t = tx.min(ty);
                [x * t, y * t]
            })
            .collect();
        let slot_tris = extrude_ring(&outer, Some(&slot), 0.0, 10.0);
        let conv_slot = triangles_to_part(&slot_tris);
        assert!(
            conv_slot.converted,
            "obround slot warnings: {:?}",
            conv_slot.warnings
        );
        assert_eq!(conv_slot.plane_count, 8, "6 box planes + 2 flat slot walls");
        assert_eq!(
            conv_slot.cylinder_count, 2,
            "2 tangent semicircular slot ends"
        );
        assert!(conv_slot.part.solid_is_geometrically_valid(0));
    }

    #[test]
    fn converts_pointed_drill_cone_with_apex_vertex_loop_and_enclosed_void_on_parent_solid() {
        // 1) Cylinder with a 118-degree pointed cone bottom (drill-point blind hole cavity).
        let (r, segs, z_top, z_cyl_bot) = (4.0_f64, 32usize, 10.0_f64, 4.0_f64);
        let half_angle = 59.0_f64.to_radians();
        let z_apex = z_cyl_bot - r / half_angle.tan();
        let (hx, hy, z0) = (15.0_f64, 15.0_f64, 0.0_f64);
        let mut tris = Vec::new();
        let angles: Vec<f64> = (0..segs).map(|k| TAU * k as f64 / segs as f64).collect();
        let ring: Vec<[f64; 2]> = angles.iter().map(|&a| [r * a.cos(), r * a.sin()]).collect();
        let outer: Vec<[f64; 2]> = angles
            .iter()
            .map(|&a| {
                let (c, s) = (a.cos(), a.sin());
                let t = (if c.abs() > 1e-12 {
                    hx / c.abs()
                } else {
                    f64::INFINITY
                })
                .min(if s.abs() > 1e-12 {
                    hy / s.abs()
                } else {
                    f64::INFINITY
                });
                [c * t, s * t]
            })
            .collect();
        for k in 0..segs {
            let k1 = (k + 1) % segs;
            let (i0, i1, o0, o1) = (ring[k], ring[k1], outer[k], outer[k1]);
            // Top with hole
            tris.push([
                [i0[0], i0[1], z_top],
                [o0[0], o0[1], z_top],
                [o1[0], o1[1], z_top],
            ]);
            tris.push([
                [i0[0], i0[1], z_top],
                [o1[0], o1[1], z_top],
                [i1[0], i1[1], z_top],
            ]);
            // Solid flat bottom at z0
            tris.push([[0.0, 0.0, z0], [o1[0], o1[1], z0], [o0[0], o0[1], z0]]);
            // Outer side wall
            tris.push([
                [o0[0], o0[1], z0],
                [o1[0], o1[1], z0],
                [o1[0], o1[1], z_top],
            ]);
            tris.push([
                [o0[0], o0[1], z0],
                [o1[0], o1[1], z_top],
                [o0[0], o0[1], z_top],
            ]);
            // Bore wall (inward)
            tris.push([
                [i0[0], i0[1], z_cyl_bot],
                [i1[0], i1[1], z_top],
                [i1[0], i1[1], z_cyl_bot],
            ]);
            tris.push([
                [i0[0], i0[1], z_cyl_bot],
                [i0[0], i0[1], z_top],
                [i1[0], i1[1], z_top],
            ]);
            // 118-degree pointed cone bottom (outward of solid points UP into hole, matching
            // opposite directed edge i0 -> i1 against the bore's i1 -> i0).
            tris.push([
                [0.0, 0.0, z_apex],
                [i0[0], i0[1], z_cyl_bot],
                [i1[0], i1[1], z_cyl_bot],
            ]);
        }
        let conv = triangles_to_part(&tris);
        assert!(conv.converted, "drill-point warnings: {:?}", conv.warnings);
        assert_eq!(conv.cone_count, 1);
        assert_eq!(conv.cylinder_count, 1);
        assert!(conv.part.solid_is_geometrically_valid(0));
        let cone_face = conv
            .part
            .faces
            .iter()
            .find(|f| matches!(f.surface, Surface::Cone { .. }))
            .expect("cone face");
        assert!(
            cone_face.loops.iter().any(|lp| lp.vertex.is_some()),
            "pointed cone must carry apex VERTEX_LOOP"
        );

        // 2) Hollow box with enclosed interior void cavity -> 1 solid with 1 declared void shell.
        let mut hollow = box_tris([-20.0, -20.0, 0.0], [20.0, 20.0, 20.0], false);
        hollow.extend(box_tris([-8.0, -8.0, 5.0], [8.0, 8.0, 15.0], true));
        let conv_void = triangles_to_part(&hollow);
        assert!(
            conv_void.converted,
            "hollow void warnings: {:?}",
            conv_void.warnings
        );
        assert_eq!(conv_void.part.solids.len(), 1);
        assert_eq!(conv_void.part.declared_void_shells(0), 1);
        assert_eq!(conv_void.part.shell_count(0), 2);
        assert!(conv_void.part.solid_is_geometrically_valid(0));
        let (vol, _) = conv_void.part.solid_mass(0).unwrap();
        let expected_vol = 40.0 * 40.0 * 20.0 - 16.0 * 16.0 * 10.0;
        assert!(
            (vol - expected_vol).abs() < 1.0,
            "vol={vol} vs {expected_vol}"
        );
    }

    #[test]
    fn converts_a_plate_of_50k_triangles() {
        let tris = plate_with_two_holes_tris(6400);
        assert!(tris.len() >= 50_000, "got {} tris", tris.len());
        let conv = triangles_to_part(&tris);
        assert!(conv.converted, "warnings: {:?}", conv.warnings);
        assert_eq!(conv.plane_count, 6);
        assert_eq!(conv.cylinder_count, 2);
        assert!(conv.part.solid_is_geometrically_valid(0));
    }

    #[test]
    fn refuses_a_freeform_ball_of_50k_triangles() {
        let tris = uv_sphere_tris(160, 160, 20.0);
        assert!(tris.len() >= 50_000, "got {} tris", tris.len());
        let conv = triangles_to_part(&tris);
        assert!(!conv.converted);
        assert!(conv.part.faces.is_empty());
        assert!(!conv.warnings.is_empty());
    }

    #[test]
    fn stl_binary_and_ascii_roundtrip_and_limit_enforcement() {
        let tris = plate_with_two_holes_tris(32);
        let mut bin = vec![0u8; 84 + tris.len() * 50];
        bin[..10].copy_from_slice(b"binary stl");
        bin[80..84].copy_from_slice(&(tris.len() as u32).to_le_bytes());
        for (i, tri) in tris.iter().enumerate() {
            let base = 84 + i * 50;
            for (vi, v) in tri.iter().enumerate() {
                for (ci, &c) in v.iter().enumerate() {
                    let off = base + 12 + vi * 12 + ci * 4;
                    bin[off..off + 4].copy_from_slice(&(c as f32).to_le_bytes());
                }
            }
        }
        let parsed_bin = read_stl(&bin).unwrap();
        assert_eq!(parsed_bin.len(), tris.len());

        let err = read_stl_with_limit(&bin, 10).unwrap_err();
        assert_eq!(
            err,
            StlError::TooManyTriangles {
                count: tris.len(),
                limit: 10
            }
        );

        let mut ascii = String::from("solid plate\n");
        for tri in &tris {
            ascii.push_str("  facet normal 0 0 1\n    outer loop\n");
            for v in tri {
                ascii.push_str(&format!("      vertex {} {} {}\n", v[0], v[1], v[2]));
            }
            ascii.push_str("    endloop\n  endfacet\n");
        }
        ascii.push_str("endsolid plate\n");
        let parsed_ascii = read_stl(ascii.as_bytes()).unwrap();
        assert_eq!(parsed_ascii.len(), tris.len());
        let conv = stl_to_part(ascii.as_bytes()).unwrap();
        assert!(conv.converted);
        assert_eq!(conv.cylinder_count, 2);
    }

    /// A convex outline in the xy plane, counter-clockwise, drawn out to z = *to* and turned about x.
    fn drawn_out(outline: &[[f64; 2]], to: f64) -> Vec<[V3; 3]> {
        let n = outline.len();
        let (s, c) = 0.3_f64.sin_cos();
        let at = |i: usize, z: f64| {
            let [x, y] = outline[i % n];
            [x, y * c - z * s, y * s + z * c]
        };
        let mut tris = Vec::new();
        for i in 0..n {
            tris.push([at(i, 0.0), at(i + 1, 0.0), at(i + 1, to)]);
            tris.push([at(i, 0.0), at(i + 1, to), at(i, to)]);
        }
        for i in 1..n - 1 {
            tris.push([at(0, 0.0), at(i + 1, 0.0), at(i, 0.0)]);
            tris.push([at(0, to), at(i, to), at(i + 1, to)]);
        }
        tris
    }

    fn volume(tris: &[[V3; 3]]) -> f64 {
        let six = |t: &[V3; 3]| geom::dot(t[0], geom::cross(t[1], t[2]));
        tris.iter().map(six).sum::<f64>() / 6.0
    }

    /// Two or three flats at a shallow angle lie on a cylinder too, and stay flats.
    #[test]
    fn shallow_slopes_stay_flat() {
        for degrees in [8.0_f64, 12.0, 15.0, 18.0, 25.0, 34.0] {
            let drop = 10.0 * degrees.to_radians().tan();
            let base = [[0.0, 0.0], [50.0, 0.0]];
            let slope = [[50.0, 20.0 - drop], [40.0, 20.0], [0.0, 20.0]];
            let bevels = [
                [50.0, 20.0 - drop],
                [40.0, 20.0],
                [10.0, 20.0],
                [0.0, 20.0 - drop],
            ];
            for top in [&slope[..], &bevels[..]] {
                let tris = drawn_out(&[&base[..], top].concat(), 50.0);
                let read = triangles_to_part(&tris);
                assert!(read.converted, "{degrees}: {:?}", read.warnings);
                assert_eq!(read.cylinder_count, 0, "{degrees}");
                let (found, _) = read.part.solid_mass(0).unwrap();
                assert!((found - volume(&tris)).abs() < 1e-6 * found, "{degrees}");
            }
        }
    }

    /// A flat on a shaft has its corners on the shaft, and is a face of its own.
    #[test]
    fn a_flat_on_a_shaft_stays() {
        for depth in [0.2_f64, 0.4, 1.0, 2.0] {
            let half = (1.0 - depth / 10.0).acos();
            let sides = 90;
            let step = (TAU - 2.0 * half) / sides as f64;
            let round = |k: usize| (half + k as f64 * step).sin_cos();
            let outline: Vec<[f64; 2]> = (0..=sides)
                .map(|k| [10.0 * round(k).1, 10.0 * round(k).0])
                .collect();
            let read = triangles_to_part(&drawn_out(&outline, 40.0));
            assert!(read.converted, "{depth}: {:?}", read.warnings);
            assert_eq!((read.plane_count, read.cylinder_count), (3, 1), "{depth}");
            let segment = 100.0 * (half - half.sin() * half.cos());
            let right = 40.0 * (100.0 * PI - segment);
            let (found, _) = read.part.solid_mass(0).unwrap();
            assert!(
                (found - right).abs() < 1e-4 * right,
                "{depth}: {found} {right}"
            );
        }
    }

    /// A shell in a shell is a void if it looks inward, whichever way the whole mesh was written, and
    /// nothing if it looks outward.
    #[test]
    fn a_shell_in_a_shell() {
        let cube = |lo: f64, hi: f64, inward: bool| {
            let square = [[lo, lo], [hi, lo], [hi, hi], [lo, hi]];
            let mut tris = drawn_out(&square, hi - lo);
            let (s, c) = 0.3_f64.sin_cos();
            for p in tris.iter_mut().flatten() {
                *p = geom::add(*p, [0.0, -lo * s, lo * c]);
            }
            if inward {
                tris.iter_mut().for_each(|t| t.swap(1, 2));
            }
            tris
        };
        for turned in [false, true] {
            let tris = [cube(0.0, 20.0, turned), cube(5.0, 10.0, !turned)].concat();
            let read = triangles_to_part(&tris);
            assert!(read.converted, "{:?}", read.warnings);
            assert_eq!(read.part.solids.len(), 1);
            assert_eq!(read.part.declared_void_shells(0), 1);
            let (found, _) = read.part.solid_mass(0).unwrap();
            assert!((found - 7875.0).abs() < 1e-6);
            let tris = [cube(0.0, 20.0, turned), cube(5.0, 10.0, turned)].concat();
            assert!(!triangles_to_part(&tris).converted);
        }
    }

    /// An edge the reader couldn't make out stays marked on an exact solid beside a mesh.
    #[test]
    fn unresolved_edges_of_exact_solids_stay_marked() {
        let square = [[0.0, 0.0], [20.0, 0.0], [20.0, 20.0], [0.0, 20.0]];
        let exact = triangles_to_part(&drawn_out(&square, 20.0)).part;
        // The mesh: each triangle a face, with edges of its own.
        let tris = plate_with_two_holes_tris(48);
        let (mut faces, mut edges) = (exact.faces.clone(), exact.edges.clone());
        let mut corners: HashMap<[u64; 3], usize> = HashMap::new();
        let mut drawn: HashMap<(usize, usize), usize> = HashMap::new();
        for tri in &tris {
            let tri = tri.map(|p| [p[0] + 100.0, p[1], p[2]]);
            let ids = tri.map(|p| {
                let next = 1000 + corners.len();
                *corners.entry(p.map(f64::to_bits)).or_insert(next)
            });
            let uses = (0..3).map(|i| {
                let (a, b) = (ids[i], ids[(i + 1) % 3]);
                let key = (a.min(b), a.max(b));
                let next = *drawn.entry(key).or_insert_with(|| {
                    let (p, q) = (tri[i], tri[(i + 1) % 3]);
                    let dir = geom::unit(geom::sub(q, p)).unwrap();
                    let line = Curve::Line { origin: p, dir };
                    edges.push(Edge::new(line, p, q, (a, b), true, vec![p, q]));
                    edges.len() - 1
                });
                (next, edges[next].vertices == (a, b))
            });
            let lp = Loop::new(uses.collect());
            let across = geom::cross(geom::sub(tri[1], tri[0]), geom::sub(tri[2], tri[0]));
            let frame = make_frame(tri[0], geom::unit(across).unwrap());
            let mut face = Face::new(Surface::Plane { frame }, vec![lp]);
            face.solid = Some(1);
            faces.push(face);
        }
        let first = exact.faces.len();
        let solids = vec![
            Solid::new((0..first).collect()),
            Solid::new((first..faces.len()).collect()),
        ];
        let part = Part::new(faces, edges, solids).with_unresolved(Vec::new(), vec![3]);
        let read = faceted_part_to_surfaces(&part).unwrap();
        assert!(read.converted, "{:?}", read.warnings);
        assert_eq!(read.estimated.iter().filter(|&&e| !e).count(), first);
        let [edge] = read.part.unresolved_edges()[..] else {
            panic!("one edge is unresolved");
        };
        assert_eq!(read.part.edges[edge].samples, part.edges[3].samples);
        assert!(!read.part.solid_is_valid(0) && read.part.solid_is_valid(1));
    }

    /// Of a flat too shallow to be told from a facet, in the middle of a shaft, only the ledges at its
    /// ends are seen. They don't cut the shaft right round, however large the part beside it is.
    #[test]
    fn a_ledge_is_not_a_cut() {
        let sides = 24;
        // One side of the shaft is moved in by a hair from z = 20 to 40.
        let at = |k: usize, z: f64| {
            let (s, c) = (TAU * (k % sides) as f64 / sides as f64).sin_cos();
            [10.0 * c, 10.0 * s, z]
        };
        let across = geom::unit(geom::add(at(0, 0.0), at(1, 0.0))).unwrap();
        let moved = |p: V3| geom::add(p, geom::scale(across, -0.04));
        let mut tris: Vec<[V3; 3]> = Vec::new();
        let mut quad = |a: V3, b: V3, c: V3, d: V3| tris.extend([[a, b, c], [a, c, d]]);
        let levels = [0.0, 20.0, 40.0, 60.0];
        for z in levels.windows(2) {
            let (lo, hi) = (z[0], z[1]);
            for k in 1..sides {
                quad(at(k, lo), at(k + 1, lo), at(k + 1, hi), at(k, hi));
            }
            let side = [at(0, lo), at(1, lo), at(1, hi), at(0, hi)];
            if lo == 20.0 {
                let [a, b, c, d] = side.map(moved);
                quad(a, b, c, d);
                quad(side[0], side[1], b, a);
                quad(d, c, side[2], side[3]);
                quad(side[0], a, d, side[3]);
                quad(b, side[1], side[2], c);
            } else {
                quad(side[0], side[1], side[2], side[3]);
            }
        }
        for k in 0..sides {
            tris.push([[0.0; 3], at(k + 1, 0.0), at(k, 0.0)]);
            tris.push([[0.0, 0.0, 60.0], at(k, 60.0), at(k + 1, 60.0)]);
        }
        let large = drawn_out(
            &[
                [500.0, 0.0],
                [3500.0, 0.0],
                [3500.0, 2000.0],
                [500.0, 2000.0],
            ],
            10.0,
        );
        for mesh in [tris.clone(), [tris, large].concat()] {
            let read = triangles_to_part(&mesh);
            if read.converted {
                let found: f64 = (0..read.part.solids.len())
                    .map(|s| read.part.solid_mass(s).unwrap().0)
                    .sum();
                assert!((found - volume(&mesh)).abs() < 0.02 * 18_850.0, "{found}");
            }
        }
    }

    /// A cube against another, or a pin in a fitting hole, is a body of its own, whichever of its
    /// triangles comes first.
    #[test]
    fn touching_bodies_are_separate() {
        let square = |lo: f64, hi: f64| [[lo, lo], [hi, lo], [hi, hi], [lo, hi]];
        let large = drawn_out(&square(0.0, 40.0), 40.0);
        let mut small = drawn_out(&square(0.0, 10.0), 10.0);
        for _ in 0..small.len() {
            small.rotate_left(1);
            let (s, c) = 0.3_f64.sin_cos();
            // Outside, on the large one's end.
            let beside = small
                .iter()
                .map(|t| t.map(|p| geom::add(p, [15.0, 15.0 * c - 40.0 * s, 15.0 * s + 40.0 * c])));
            let mesh: Vec<[V3; 3]> = large.iter().copied().chain(beside).collect();
            let read = triangles_to_part(&mesh);
            assert!(read.converted, "{:?}", read.warnings);
            assert_eq!(read.part.solids.len(), 2);
        }
    }
}
