//! Pre-recognition conversion of clean triangle meshes (STL or faceted B-reps) into analytic
//! B-rep faces (planes, cylinders, cones) with exact topological loops, edges and vertices.
//!
//! The algorithm runs in O(T log T) time in the triangle count T:
//! 1. Quantised vertex welding and half-edge manifold adjacency.
//! 2. Sharp-crease segmentation into smooth patches, with whole-patch analytic fitting (plane,
//!    cylinder, cone) and composite sub-segmentation for tangent transitions (e.g. rounded slots)
//!    or shallow creases.
//! 3. Boundary chain extraction between adjacent fitted patches, Gauss-Newton corner vertex
//!    snapping onto exact surface intersections, analytic edge curve construction (lines,
//!    circles, ellipses, NURBS fallback), seam-edge assembly for closed cylinders/cones, and
//!    geometric validity verification.
//!
//! Meshes that are open, non-manifold, or contain freeform surfaces that cannot be cleanly
//! represented as analytic faces are refused gracefully (`MeshConversion::converted == false`)
//! rather than feeding thousands of raw triangular faces into B-rep recognition.

// Small dense matrix operations read clearest by index.
#![allow(clippy::needless_range_loop)]

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::f64::consts::TAU;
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
    /// Reconstructed analytic B-rep part (empty when `converted` is `false`).
    pub part: Part,
    /// Whether the mesh was cleanly converted into a valid analytic solid B-rep.
    pub converted: bool,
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
    // Check whether the byte length matches a valid binary STL exactly.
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
    // Rare coincidence where an ASCII file's length equals 84 + 50 * header_u32:
    // verify the content is printable ASCII containing "facet" and "vertex".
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
    let text = std::str::from_utf8(bytes)
        .map_err(|_| StlError::InvalidAscii("file is not valid UTF-8".into()))?;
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
                    StlError::InvalidAscii(format!("line {}: missing vertex coordinate", line_no + 1))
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

/// Detect whether *part* is a faceted triangle-mesh B-rep (e.g. a STEP file exported from an STL
/// solid) rather than an analytic CAD B-rep.
///
/// Exact planar polyhedra with few faces (tetrahedra, pyramids, octahedra, icosahedra) and any
/// B-rep containing non-triangle faces or non-planar surfaces return `false`.
pub fn is_faceted_mesh_part(part: &Part) -> bool {
    if part.faces.len() < 12 {
        return false;
    }
    let groups: Vec<Vec<usize>> = if part.solids.is_empty() {
        vec![(0..part.faces.len()).collect()]
    } else {
        part.solids.iter().map(|s| s.faces.clone()).collect()
    };
    let mut any_faceted_group = false;
    for group in &groups {
        if group.len() < 12 {
            return false;
        }
        let all_planar_tris = group.iter().all(|&f| {
            let face = &part.faces[f];
            matches!(face.surface, Surface::Plane { .. })
                && face.loops.len() == 1
                && face.loops[0].edges.len() == 3
                && face.loops[0]
                    .edges
                    .iter()
                    .all(|&(e, _)| matches!(part.edges[e].curve, Curve::Line { .. }))
        });
        if !all_planar_tris {
            return false;
        }
        let cos_coplanar = 0.5_f64.to_radians().cos();
        let cos_smooth = 30.0_f64.to_radians().cos();
        let mut coplanar_faces = 0usize;
        let mut smooth_pairs = 0usize;
        let edge_faces = part.edge_faces();
        for &f in group {
            let Some(nf) = part.face_normal(f, 0.0, 0.0) else {
                continue;
            };
            let mut has_coplanar = false;
            for &(e, _) in &part.faces[f].loops[0].edges {
                for &other in &edge_faces[e] {
                    if other == f {
                        continue;
                    }
                    if let Some(no) = part.face_normal(other, 0.0, 0.0) {
                        let d = geom::dot(nf, no);
                        if d >= cos_coplanar {
                            has_coplanar = true;
                        }
                        if d >= cos_smooth && d < cos_coplanar {
                            smooth_pairs += 1;
                        }
                    }
                }
            }
            if has_coplanar {
                coplanar_faces += 1;
            }
        }
        let is_faceted = (group.len() >= 24 && (coplanar_faces > 0 || smooth_pairs > 0))
            || (group.len() >= 12 && coplanar_faces * 2 >= group.len());
        if is_faceted {
            any_faceted_group = true;
        } else {
            return false;
        }
    }
    any_faceted_group
}

/// Extract outward-oriented triangles from a faceted triangle-mesh [`Part`].
pub fn extract_part_triangles(part: &Part) -> Option<Vec<[V3; 3]>> {
    let mut tris = Vec::with_capacity(part.faces.len());
    for (fi, face) in part.faces.iter().enumerate() {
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

/// If *part* is a faceted triangle-mesh B-rep, convert it to analytic surfaces; otherwise return
/// `None` so exact analytic STEP B-reps pass through untouched.
pub fn faceted_part_to_surfaces(part: &Part) -> Option<MeshConversion> {
    if !is_faceted_mesh_part(part) {
        return None;
    }
    let tris = extract_part_triangles(part)?;
    Some(triangles_to_part(&tris))
}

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

    // 2. Weld vertices on a shifted quantisation grid (avoids landing clean decimals on cell boundaries).
    let q = (diag * 1e-6).clamp(1e-7, 1e-5);
    let mut weld_map: HashMap<[i64; 3], u32> = HashMap::with_capacity(triangles.len());
    let mut accum: Vec<(V3, u32)> = Vec::with_capacity(triangles.len() / 2 + 8);
    let mut raw_tris: Vec<[u32; 3]> = Vec::with_capacity(triangles.len());
    let min_area = 1e-12 * diag * diag;

    let mut weld = |p: V3| -> u32 {
        let key = [
            (p[0] / q + 0.371_928_3).floor() as i64,
            (p[1] / q + 0.618_033_9).floor() as i64,
            (p[2] / q + 0.271_828_1).floor() as i64,
        ];
        if let Some(&id) = weld_map.get(&key) {
            let slot = &mut accum[id as usize];
            slot.0 = geom::add(slot.0, p);
            slot.1 += 1;
            id
        } else {
            let id = accum.len() as u32;
            weld_map.insert(key, id);
            accum.push((p, 1));
            id
        }
    };

    for tri in triangles {
        let i0 = weld(tri[0]);
        let i1 = weld(tri[1]);
        let i2 = weld(tri[2]);
        if i0 == i1 || i1 == i2 || i2 == i0 {
            continue;
        }
        let area2 = geom::norm(geom::cross(
            geom::sub(tri[1], tri[0]),
            geom::sub(tri[2], tri[0]),
        ));
        if 0.5 * area2 <= min_area {
            continue;
        }
        raw_tris.push([i0, i1, i2]);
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

    // 4. Connected components (solids) and outward winding check.
    let components = connected_components(raw_tris.len(), &adj);
    let mut warnings = Vec::new();
    let mut flipped_any = false;
    if components.len() == 1 {
        let vol6 = signed_volume6(&components[0], &raw_tris, &verts);
        if vol6 < 0.0 {
            flip_component(&components[0], &mut raw_tris, &mut adj);
            flipped_any = true;
        }
    } else {
        // Flip components whose signed volume is negative unless enclosed in a positive shell.
        let comp_boxes: Vec<(Bounds, f64)> = components
            .iter()
            .map(|comp| {
                let mut b = Bounds::empty();
                for &t in comp {
                    for &v in &raw_tris[t] {
                        b.add(verts[v as usize]);
                    }
                }
                (b, signed_volume6(comp, &raw_tris, &verts))
            })
            .collect();
        for (ci, comp) in components.iter().enumerate() {
            if comp_boxes[ci].1 < 0.0 {
                let centre = comp_boxes[ci].0.centre();
                let enclosed = comp_boxes.iter().enumerate().any(|(oj, (ob, ov))| {
                    oj != ci && *ov > 0.0 && ob.contains(centre, 0.0)
                });
                if !enclosed {
                    flip_component(comp, &mut raw_tris, &mut adj);
                    flipped_any = true;
                }
            }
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
        // Only genuinely degenerate needle slivers (comparable to f32 rounding) have unreliable
        // normals; finely tessellated curved strips (e.g. 0.004 mm wide) have accurate normals.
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

    // 5. Segment & fit each connected solid component, then reconstruct exact B-rep topology.
    let mut all_faces: Vec<Face> = Vec::new();
    let mut all_edges: Vec<Edge> = Vec::new();
    let mut all_solids: Vec<Solid> = Vec::new();
    let mut next_vertex_id = 0usize;
    let mut total_classified = 0usize;
    let mut total_unclassified = 0usize;
    let mut plane_count = 0usize;
    let mut cylinder_count = 0usize;
    let mut cone_count = 0usize;

    for comp in &components {
        let seg = segment_and_fit_component(&mesh_geo, comp);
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
        let solid_idx = all_solids.len();
        let Some((faces_added, planes, cyls, cones)) = build_solid_brep(
            &mesh_geo,
            comp,
            &seg,
            solid_idx,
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
        all_solids.push(Solid::new(faces_added));
        plane_count += planes;
        cylinder_count += cyls;
        cone_count += cones;
    }

    let part = Part::new(all_faces, all_edges, all_solids);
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

    MeshConversion {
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

fn signed_volume6(comp: &[usize], tris: &[[u32; 3]], verts: &[V3]) -> f64 {
    let mut vol6 = 0.0;
    for &t in comp {
        let [a, b, c] = tris[t].map(|i| verts[i as usize]);
        vol6 += geom::dot(a, geom::cross(b, c));
    }
    vol6
}

fn flip_component(comp: &[usize], tris: &mut [[u32; 3]], adj: &mut [[Option<usize>; 3]]) {
    for &t in comp {
        tris[t].swap(1, 2);
        // Local edge 0 was (0,1)->now (0,2), local edge 1 was (1,2)->now (2,1), local edge 2 was (2,0)->now (1,0).
        // Swap local edges 0 and 2 so adjacency stays aligned with (0,1), (1,2), (2,0).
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
    },
    Cone {
        frame: Frame,
        radius: f64,
        semi_angle: f64,
        reversed: bool,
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

struct ComponentSeg {
    patches: Vec<Patch>,
    /// Maps global triangle index -> local patch index (`usize::MAX` if unclassified or not in component).
    tri_patch: Vec<usize>,
    classified_tris: usize,
    unclassified_tris: usize,
}

fn segment_and_fit_component(geo: &MeshGeo<'_>, comp: &[usize]) -> ComponentSeg {
    let plane_tol = (geo.diag * 2e-5).clamp(1e-4, 5e-3);
    let cos_crease = 35.0_f64.to_radians().cos();

    // Mark component membership and segment at sharp creases (> 30 deg).
    let mut smooth_id = vec![usize::MAX; geo.tris.len()];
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
    let mut tri_patch = vec![usize::MAX; geo.tris.len()];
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
        merge_adjacent_identical_patches(geo, &mut patches, &mut tri_patch, plane_tol);
    }

    ComponentSeg {
        patches,
        tri_patch,
        classified_tris,
        unclassified_tris,
    }
}

fn is_smooth_pair(
    geo: &MeshGeo<'_>,
    a: usize,
    b: usize,
    cos_crease: f64,
    plane_tol: f64,
) -> bool {
    if !geo.sliver[a] && !geo.sliver[b] {
        return geom::dot(geo.normals[a], geo.normals[b]) >= cos_crease;
    }
    if geom::dot(geo.normals[a], geo.normals[b]) >= cos_crease {
        return true;
    }
    // If one triangle is a sliver on a planar face, check vertex-to-plane distance to the other.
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
    if let Some(cyl) = fit_cylinder_patch(geo, tris, &unique_verts) {
        return Some(cyl);
    }
    if let Some(cone) = fit_cone_patch(geo, tris, &unique_verts) {
        return Some(cone);
    }
    None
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

    // Refine plane normal from unique vertices via PCA (more accurate than noisy f32 triangles).
    let v_centroid = centroid(unique_verts);
    let (_, vecs) = eigen(scatter(unique_verts.iter().map(|&p| geom::sub(p, v_centroid))));
    let mut n = vecs[0];
    if geom::dot(n, n_avg) < 0.0 {
        n = geom::scale(n, -1.0);
    }
    // Check whether vertex-PCA normal agrees with triangle normals; fall back to n_avg if degenerate.
    if geom::dot(n, n_avg) < 0.99 {
        n = n_avg;
    }
    let origin = if geom::dot(n, n_avg) >= 0.99 {
        v_centroid
    } else {
        c_avg
    };

    // Every vertex must lie within plane_tol.
    for &p in unique_verts {
        if geom::dot(geom::sub(p, origin), n).abs() > plane_tol {
            return None;
        }
    }

    // Non-sliver triangles must have normals aligned with the fitted plane normal.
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
    // Cylinder signature: normals lie in a plane perpendicular to the axis (lambda_0 ~ 0,
    // lambda_1 significant relative to lambda_2).
    if vals[2] <= 0.0 || vals[1] <= 1e-4 * vals[2] || vals[0] >= 0.01 * vals[1] {
        return None;
    }
    let axis = canonical_axis(vecs[0]);

    let mut patch_bounds = Bounds::empty();
    for &p in unique_verts {
        patch_bounds.add(p);
    }
    let patch_diag = patch_bounds.diagonal();
    if patch_diag <= 1e-6 {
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
    if !radius.is_finite() || radius < 1e-3 || radius > 50.0 * patch_diag {
        return None;
    }

    let origin = geom::add(c, geom::add(geom::scale(f.x, cx), geom::scale(f.y, cy)));
    let cyl_frame = make_frame(origin, axis);

    // Check vertex radial residuals, axial span, and angular coverage.
    let tol_cyl = (radius * 0.005).clamp(2e-3, 0.05);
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
    if rms > 0.5 * tol_cyl || (v_hi - v_lo) < 1e-3 {
        return None;
    }
    if angular_span(&mut angles) < 20.0_f64.to_radians() {
        return None;
    }

    // Verify triangle normals are perpendicular to axis and agree on inward vs outward sense.
    let mean_area = area_sum / tris.len() as f64;
    let mut outward_area = 0.0;
    let mut inward_area = 0.0;
    let mut checked_area = 0.0;
    for &t in tris {
        if geo.sliver[t] || geo.areas[t] < 1e-4 * mean_area {
            continue;
        }
        let n = geo.normals[t];
        if geom::dot(n, axis).abs() > 0.06 {
            return None;
        }
        let q = geom::sub(geo.centroids[t], origin);
        let rad = geom::sub(q, geom::scale(axis, geom::dot(q, axis)));
        let Some(rad_u) = geom::unit(rad) else {
            continue;
        };
        let s = geom::dot(n, rad_u);
        checked_area += geo.areas[t];
        if s > 0.85 {
            outward_area += geo.areas[t];
        } else if s < -0.85 {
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

    // Place origin at axial midpoint so local v coordinates are small and centred.
    let mid_origin = geom::add(origin, geom::scale(axis, 0.5 * (v_lo + v_hi)));
    Some(FittedSurface::Cylinder {
        frame: make_frame(mid_origin, axis),
        radius,
        reversed,
    })
}

fn fit_cone_patch(
    geo: &MeshGeo<'_>,
    tris: &[usize],
    unique_verts: &[V3],
) -> Option<FittedSurface> {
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

    // Cone normals lie on a circle of constant latitude around the axis; centred normals are
    // perpendicular to the axis.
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

    // Check constant angle between triangle normals and cone axis.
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

    // Initial apex estimate from tangent planes of triangle centroids.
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

    // Refine (apex, semi_angle) directly against unique vertices via Gauss-Newton (eliminates
    // triangle-centroid chordal sag bias).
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
            // d(res)/d(apex) = -r_hat * cos(alpha) + axis * sin(alpha)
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
        // Mild damping for numerical safety near apex.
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

    // Verify all vertices lie on the positive nappe within tolerance.
    let (sa, ca) = (semi.sin(), semi.cos());
    let mut t_lo = f64::INFINITY;
    let mut t_hi = f64::NEG_INFINITY;
    let mut r_max = 0.0_f64;
    let f_apex = make_frame(apex, axis);
    let mut angles = Vec::with_capacity(unique_verts.len());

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
    if t_lo < -0.05 || (t_hi - t_lo) < 1e-3 || r_max < 1e-3 {
        return None;
    }
    let tol_cone = (r_max * 0.005).clamp(2e-3, 0.05);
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
    // Align cone x-axis with the canonical axis direction so coaxial cones and cylinders share u = 0.
    let cx = geom::default_x_axis(canonical_axis(axis));
    let frame = Frame::new(origin, cx, geom::cross(axis, cx), axis);
    let surf = Surface::Cone {
        frame,
        radius,
        semi_angle: semi,
    };

    // Determine reversed sense against Surface::Cone's natural outward normal.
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
        if s > 0.85 {
            outward_area += geo.areas[t];
        } else if s < -0.85 {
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

    Some(FittedSurface::Cone {
        frame,
        radius,
        semi_angle: semi,
        reversed,
    })
}

fn sub_segment_composite_patch(
    geo: &MeshGeo<'_>,
    group: &[usize],
    plane_tol: f64,
) -> (Vec<Patch>, usize) {
    // Map global tri -> local index within `group` for O(|group|) membership checks.
    let mut in_group: HashMap<usize, usize> = HashMap::with_capacity(group.len());
    for (idx, &t) in group.iter().enumerate() {
        in_group.insert(t, idx);
    }

    // Partition `group` ONCE in O(|group|) time into strict coplanar connected components
    // (pairwise dihedral <= 0.25 deg). Every triangle is visited at most once, so freeform
    // meshes never trigger quadratic retries.
    let cos_coplanar = 0.25_f64.to_radians().cos();
    let mut visited = vec![false; group.len()];
    let mut planar_assigned = vec![false; group.len()];
    let mut planar_candidates: Vec<(FittedSurface, Vec<usize>)> = Vec::new();
    let mut stack = Vec::new();

    for start_local in 0..group.len() {
        if visited[start_local] {
            continue;
        }
        let seed = group[start_local];
        if geo.sliver[seed] {
            continue;
        }
        visited[start_local] = true;
        let seed_n = geo.normals[seed];
        let seed_c = geo.centroids[seed];
        let mut region_local = vec![start_local];
        stack.push(start_local);

        while let Some(cur_local) = stack.pop() {
            let cur = group[cur_local];
            for nb in geo.adj[cur].into_iter().flatten() {
                let Some(&nb_local) = in_group.get(&nb) else {
                    continue;
                };
                if visited[nb_local] {
                    continue;
                }
                let verts_on_plane = geo.tris[nb].iter().all(|&vi| {
                    geom::dot(geom::sub(geo.verts[vi as usize], seed_c), seed_n).abs() <= plane_tol
                });
                let normal_ok = geo.sliver[nb]
                    || (geom::dot(geo.normals[nb], seed_n) >= cos_coplanar
                        && geom::dot(geo.normals[nb], geo.normals[cur]) >= cos_coplanar);
                if verts_on_plane && normal_ok {
                    visited[nb_local] = true;
                    region_local.push(nb_local);
                    stack.push(nb_local);
                }
            }
        }

        // Only keep multi-triangle flat regions; single curved triangles stay unassigned for
        // cylinder/cone fitting below.
        if region_local.len() >= 2 {
            let tris: Vec<usize> = region_local.iter().map(|&li| group[li]).collect();
            let uverts = collect_unique_vertices(geo, &tris);
            if let Some(plane) = fit_plane_patch(geo, &tris, &uverts, plane_tol) {
                for &li in &region_local {
                    planar_assigned[li] = true;
                }
                planar_candidates.push((plane, tris));
            }
        }
    }

    // Group remaining unassigned triangles into connected sub-components and try fitting
    // cylinders, cones, or planes.
    let mut curved_patches: Vec<Patch> = Vec::new();
    let mut curved_visited = planar_assigned;
    let mut unclassified = 0usize;

    for start_local in 0..group.len() {
        if curved_visited[start_local] {
            continue;
        }
        curved_visited[start_local] = true;
        stack.push(start_local);
        let mut comp_tris = Vec::new();
        while let Some(cur_local) = stack.pop() {
            let cur = group[cur_local];
            comp_tris.push(cur);
            for nb in geo.adj[cur].into_iter().flatten() {
                let Some(&nb_local) = in_group.get(&nb) else {
                    continue;
                };
                if !curved_visited[nb_local] {
                    curved_visited[nb_local] = true;
                    stack.push(nb_local);
                }
            }
        }
        if let Some(surface) = fit_whole_patch(geo, &comp_tris, plane_tol) {
            curved_patches.push(Patch {
                surface,
                tris: comp_tris,
            });
        } else {
            unclassified += comp_tris.len();
        }
    }

    // Freeform guard (O(1) check before any absorption): if a single smooth patch shattered
    // into many tiny planar quads (e.g. a tessellated sphere or spline surface whose quads are
    // individually planar) without matching curved patches, refuse immediately.
    let plane_frags = planar_candidates.len();
    let plane_tris: usize = planar_candidates.iter().map(|(_, t)| t.len()).sum();
    if plane_frags >= 12 && plane_tris <= plane_frags * 4 {
        return (Vec::new(), group.len());
    }

    // Build `tri_to_curved` ONCE in O(|group|) time so strip absorption is linear, not quadratic.
    let mut tri_to_curved: HashMap<usize, usize> = HashMap::new();
    for (ci, p) in curved_patches.iter().enumerate() {
        for &t in &p.tris {
            tri_to_curved.insert(t, ci);
        }
    }

    let mut result_patches = curved_patches;
    let mut absorbed_any = false;
    for (plane, tris) in planar_candidates {
        if tris.len() <= 4
            && let Some(target_idx) =
                find_absorbing_curved_patch(geo, &tris, &result_patches, &tri_to_curved)
        {
            for &t in &tris {
                tri_to_curved.insert(t, target_idx);
            }
            result_patches[target_idx].tris.extend(tris);
            absorbed_any = true;
            continue;
        }
        result_patches.push(Patch {
            surface: plane,
            tris,
        });
    }

    // Re-fit any curved patch that absorbed stray strips.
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

    (result_patches, unclassified)
}

fn find_absorbing_curved_patch(
    geo: &MeshGeo<'_>,
    tris: &[usize],
    curved: &[Patch],
    tri_to_curved: &HashMap<usize, usize>,
) -> Option<usize> {
    if tri_to_curved.is_empty() {
        return None;
    }
    let mut candidate_indices = BTreeSet::new();
    for &t in tris {
        for nb in geo.adj[t].into_iter().flatten() {
            if let Some(&ci) = tri_to_curved.get(&nb) {
                candidate_indices.insert(ci);
            }
        }
    }
    let uverts = collect_unique_vertices(geo, tris);
    for ci in candidate_indices {
        match curved[ci].surface {
            FittedSurface::Cylinder {
                frame,
                radius,
                reversed,
            } => {
                let tol = (radius * 0.005).clamp(2e-3, 0.05);
                let verts_ok = uverts.iter().all(|&p| {
                    let l = frame.to_local(p);
                    (l[0].hypot(l[1]) - radius).abs() <= tol
                });
                let sense = if reversed { -1.0 } else { 1.0 };
                let normals_ok = tris.iter().all(|&t| {
                    if geo.sliver[t] {
                        return true;
                    }
                    let q = geom::sub(geo.centroids[t], frame.origin);
                    let rad = geom::sub(q, geom::scale(frame.z, geom::dot(q, frame.z)));
                    geom::unit(rad)
                        .is_some_and(|ru| geom::dot(geo.normals[t], ru) * sense > 0.85)
                });
                if verts_ok && normals_ok {
                    return Some(ci);
                }
            }
            FittedSurface::Cone {
                frame,
                radius,
                semi_angle,
                reversed,
            } => {
                let tol = (radius * 0.005).clamp(2e-3, 0.05);
                let surf = Surface::Cone {
                    frame,
                    radius,
                    semi_angle,
                };
                let sense = if reversed { -1.0 } else { 1.0 };
                let verts_ok = uverts
                    .iter()
                    .all(|&p| surf.foot(p).is_some_and(|f| geom::dist(p, f) <= tol));
                let normals_ok = tris.iter().all(|&t| {
                    if geo.sliver[t] {
                        return true;
                    }
                    surf.parameters(geo.centroids[t], None)
                        .and_then(|(u, v)| surf.normal(u, v))
                        .is_some_and(|sn| geom::dot(geo.normals[t], sn) * sense > 0.85)
                });
                if verts_ok && normals_ok {
                    return Some(ci);
                }
            }
            FittedSurface::Plane { .. } => {}
        }
    }
    None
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
                    && surfaces_same(&patches[ra].surface, &patches[rb].surface, plane_tol)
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

fn surfaces_same(a: &FittedSurface, b: &FittedSurface, plane_tol: f64) -> bool {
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
            },
            FittedSurface::Cylinder {
                frame: fb,
                radius: rb,
                reversed: revb,
            },
        ) => {
            let tol = (ra.max(*rb) * 0.005).clamp(2e-3, 0.05);
            reva == revb
                && (ra - rb).abs() <= tol
                && geom::dot(fa.z, fb.z).abs() >= 1.0_f64.to_radians().cos()
                && point_to_line_dist(fb.origin, fa.origin, fa.z) <= tol
        }
        _ => false,
    }
}

/// Reconstruct exact B-rep faces, loops, edges and vertices for one solid component.
fn build_solid_brep(
    geo: &MeshGeo<'_>,
    comp: &[usize],
    seg: &ComponentSeg,
    solid_idx: usize,
    all_faces: &mut Vec<Face>,
    all_edges: &mut Vec<Edge>,
    next_vertex_id: &mut usize,
) -> Option<(Vec<usize>, usize, usize, usize)> {
    let num_patches = seg.patches.len();
    if num_patches < 2 {
        return None;
    }

    // 1. Collect all directed inter-patch boundary half-edges: (u -> v) on patch `p`, bordering `q`.
    #[derive(Clone, Copy)]
    struct BoundStep {
        u: u32,
        v: u32,
        p: usize,
        q: usize,
    }
    let mut primary_steps: Vec<BoundStep> = Vec::new();
    let mut incident_patches: HashMap<u32, Vec<usize>> = HashMap::new();
    let mut vert_degree: HashMap<u32, usize> = HashMap::new();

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
            // Record undirected boundary once under the lower patch index `p < q`.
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

    // 2. Identify topological corner vertices (where >= 3 patches meet or boundary degree != 2).
    let mut corner_ids: HashMap<u32, usize> = HashMap::new();
    let mut corner_positions: HashMap<u32, V3> = HashMap::new();
    for (&mv, &deg) in &vert_degree {
        let n_patches = incident_patches.get(&mv).map_or(0, Vec::len);
        if deg != 2 || n_patches >= 3 {
            let vid = *next_vertex_id;
            *next_vertex_id += 1;
            corner_ids.insert(mv, vid);
            let p_list = incident_patches.get(&mv).map(Vec::as_slice).unwrap_or(&[]);
            let snapped = snap_corner_vertex(geo.verts[mv as usize], p_list, &seg.patches, geo.diag);
            corner_positions.insert(mv, snapped);
        }
    }

    // 3. Group primary_steps by unordered pair (p, q) and trace maximal chains (open or closed).
    let mut pair_steps: BTreeMap<(usize, usize), Vec<(u32, u32)>> = BTreeMap::new();
    for s in primary_steps {
        pair_steps.entry((s.p, s.q)).or_default().push((s.u, s.v));
    }

    // Per-patch directed edge uses: (global_edge_idx, forward).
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
                &corner_ids,
                &corner_positions,
                next_vertex_id,
                &mut vertex_pos_by_id,
                all_edges,
            )?;
            // `chain` follows patch `p`'s boundary half-edges -> patch `p` uses `forward = true`,
            // patch `q` uses `forward = false`.
            patch_edge_uses[p].push((edge_idx, true));
            patch_edge_uses[q].push((edge_idx, false));
        }
    }

    // 4. Assemble closed loops on each face (adding seam edges for closed cylinders/cones).
    let mut solid_face_indices = Vec::with_capacity(num_patches);
    let mut plane_count = 0usize;
    let mut cylinder_count = 0usize;
    let mut cone_count = 0usize;

    for (pid, patch) in seg.patches.iter().enumerate() {
        let mut loops = assemble_face_loops(&patch_edge_uses[pid], all_edges)?;

        // For a full 360-degree cylinder or cone bounded by two closed circular loops, join the
        // two loops with a meridian seam edge along u = 0 so the face has one closed UV domain.
        if let FittedSurface::Cylinder { frame, .. } | FittedSurface::Cone { frame, .. } =
            patch.surface
        {
            maybe_join_periodic_seam(&mut loops, frame, all_edges);
        }

        // For a planar face, place the outer loop first (largest |signed_area|).
        if let FittedSurface::Plane { frame } = patch.surface {
            order_planar_loops(&mut loops, frame, all_edges);
        }

        let mut face = Face::new(patch.surface.to_surface(), loops);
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

struct Chain {
    verts: Vec<u32>,
    closed: bool,
}

fn trace_pair_chains(steps: &[(u32, u32)], corners: &HashMap<u32, usize>) -> Option<Vec<Chain>> {
    // Map start mesh vertex -> indices of outgoing steps.
    let mut out_map: HashMap<u32, Vec<usize>> = HashMap::with_capacity(steps.len());
    let mut in_count: HashMap<u32, usize> = HashMap::with_capacity(steps.len());
    for (idx, &(u, v)) in steps.iter().enumerate() {
        out_map.entry(u).or_default().push(idx);
        *in_count.entry(v).or_default() += 1;
    }

    let mut used = vec![false; steps.len()];
    let mut chains = Vec::new();

    // Helper: trace one chain starting from step `first_step`.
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

    // First trace all chains starting at a corner vertex (or non-balanced start vertex).
    for (idx, &(u, _)) in steps.iter().enumerate() {
        if used[idx] {
            continue;
        }
        let is_start = corners.contains_key(&u) || in_count.get(&u).copied().unwrap_or(0) == 0;
        if is_start {
            chains.push(trace_from(idx, &mut used)?);
        }
    }

    // Remaining unused steps must form pure closed loops with no corner vertices.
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

    // Sample chain midpoint & tangent for exact sense determination.
    let mid_idx = (chain.verts.len() / 2).saturating_sub(1);
    let m0 = mesh_verts[chain.verts[mid_idx] as usize];
    let m1 = mesh_verts[chain.verts[mid_idx + 1] as usize];
    let chain_mid = geom::scale(geom::add(m0, m1), 0.5);
    let chain_tan = geom::sub(m1, m0);

    // Helper for endpoint vertex id & snapped position on open chains.
    let open_endpoints = || -> Option<((usize, usize), V3, V3)> {
        let first_mv = *chain.verts.first()?;
        let last_mv = *chain.verts.last()?;
        let v0 = *corner_ids.get(&first_mv)?;
        let v1 = *corner_ids.get(&last_mv)?;
        let p0 = *corner_positions.get(&first_mv)?;
        let p1 = *corner_positions.get(&last_mv)?;
        Some(((v0, v1), p0, p1))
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
        (FittedSurface::Plane { frame: pf }, FittedSurface::Cylinder { frame: cf, radius, .. })
        | (FittedSurface::Cylinder { frame: cf, radius, .. }, FittedSurface::Plane { frame: pf }) => {
            Some((*pf, *cf, *radius))
        }
        _ => None,
    } {
        let dot_ax = geom::dot(plane_frame.z, cyl_frame.z);
        let abs_dot = dot_ax.abs();

        // 2a. Parallel plane & cylinder -> straight generator Line.
        if abs_dot <= 2.0_f64.to_radians().sin() {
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

        // Intersect cylinder axis with plane.
        let t = geom::dot(geom::sub(plane_frame.origin, cyl_frame.origin), plane_frame.z) / dot_ax;
        let center = geom::add(cyl_frame.origin, geom::scale(cyl_frame.z, t));

        // 2b. Perpendicular plane & cylinder -> exact Circle.
        if abs_dot >= 2.0_f64.to_radians().cos() {
            let cframe = Frame::new(center, cyl_frame.x, cyl_frame.y, cyl_frame.z);
            let curve = Curve::Circle {
                frame: cframe,
                radius,
            };
            let tang_ccw = geom::cross(cframe.z, geom::sub(chain_mid, center));
            let same_sense = geom::dot(chain_tan, tang_ccw) >= 0.0;

            let (verts_id, start, end, closed) = if chain.closed {
                // Canonical seam vertex at u = 0 on the cylinder frame.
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
        if dot_ax.abs() >= 2.0_f64.to_radians().cos() {
            let t =
                geom::dot(geom::sub(plane_frame.origin, cone_frame.origin), plane_frame.z) / dot_ax;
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

    // Case 4: Coaxial Cylinder ∩ Cone (e.g. countersink meeting bore -> exact Circle).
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
            <= (cyl_r * 0.02).clamp(0.01, 0.2)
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

    // Case 5: General intersection curve (e.g. cylinder ∩ cylinder, oblique cone): snap polyline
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
                snap_to_two_surfaces(mesh_verts[mv as usize], &s1, &s2)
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
    all_edges.push(Edge::new(Curve::Nurbs(nurbs), start, end, verts_id, true, pts));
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

    // Closed edges form 1-edge loops directly.
    for (i, &(e, fwd)) in uses.iter().enumerate() {
        if edges[e].is_closed() {
            used[i] = true;
            loops.push(Loop::new(vec![(e, fwd)]));
        }
    }

    // Chain open edges head-to-tail by vertex identity.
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
            let next_i = (0..uses.len()).find(|&j| {
                !used[j] && start_vid(uses[j].0, uses[j].1) == cur_end
            })?;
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
    // Find two 1-edge closed circular loops at distinct axial positions along `frame.z`.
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

    // Both closed circles must align at the same meridian angle u so the seam is a straight
    // generator line along the cylinder/cone.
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
    let max_move = (0.05 * diag).clamp(0.05, 0.5);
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

fn snap_to_two_surfaces(p0: V3, s1: &Surface, s2: &Surface) -> V3 {
    let mut p = p0;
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
        if !next.iter().all(|c| c.is_finite()) || geom::dist(next, p0) > 0.5 {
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
    let vectors =
        order.map(|i| geom::unit([v[0][i], v[1][i], v[2][i]]).unwrap_or([0.0, 0.0, 1.0]));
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
        let (hx, hy, z0, z1) = (30.0_f64, 20.0_f64, 0.0_f64, 10.0_f64);
        let r = 4.0_f64;
        let q = circle_segs / 4;
        assert!(q >= 3 && circle_segs == q * 4);

        // Two symmetric 30 x 40 halves meeting along x = 0, each with one centred Ø8 hole.
        // Every radial ray from the half's hole centre hits the half's outer rectangle cleanly,
        // producing strictly non-overlapping, outward-oriented quads on top/bottom and matching
        // vertices along the shared x = 0 seam and outer side walls.
        let half_w = 15.0_f64; // half-width of one 30 x 40 half
        let half_h = hy;
        let corner_ang = [
            f64::atan2(-half_h, -half_w),
            f64::atan2(-half_h, half_w),
            f64::atan2(half_h, half_w),
            f64::atan2(half_h, -half_w),
        ];

        // Symmetric angle samples around a half-rectangle centre so left (+x side) and right
        // (-x side) produce identical y coordinates along x = 0.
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
                half_h / s.abs()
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
                let i0 = ring[k];
                let i1 = ring[k1];
                let o0 = outer[k];
                let o1 = outer[k1];

                // Top face (z1, normal +z): quad (i0, o0, o1, i1) is CCW.
                tris.push([[i0[0], i0[1], z1], [o0[0], o0[1], z1], [o1[0], o1[1], z1]]);
                tris.push([[i0[0], i0[1], z1], [o1[0], o1[1], z1], [i1[0], i1[1], z1]]);

                // Bottom face (z0, normal -z): opposite winding.
                tris.push([[i0[0], i0[1], z0], [o1[0], o1[1], z0], [o0[0], o0[1], z0]]);
                tris.push([[i0[0], i0[1], z0], [i1[0], i1[1], z0], [o1[0], o1[1], z0]]);

                // Bore wall (inward normal toward hole axis).
                let bi0 = [i0[0], i0[1], z0];
                let bi1 = [i1[0], i1[1], z0];
                let ti1 = [i1[0], i1[1], z1];
                let ti0 = [i0[0], i0[1], z1];
                tris.push([bi0, ti1, bi1]);
                tris.push([bi0, ti0, ti1]);

                // Outer perimeter walls (skip the interior seam at x = 0 between the two halves).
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
        let _ = hx;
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
        // Volume = 60*40*10 - 2 * pi * 4^2 * 10 = 24000 - 1005.3096 = 22994.6904 mm^3
        let (vol, _) = conv.part.solid_mass(0).unwrap();
        let expected = 60.0 * 40.0 * 10.0 - 2.0 * PI * 16.0 * 10.0;
        assert!(
            (vol - expected).abs() < 1.0,
            "volume {vol} vs expected {expected}"
        );
    }

    #[test]
    fn converts_50k_triangle_plate_with_holes_fast() {
        // 6400 segments/hole * 4 tris/seg * 2 holes = 51,200+ triangles.
        let tris = plate_with_two_holes_tris(6400);
        assert!(tris.len() >= 50_000, "got {} tris", tris.len());
        let start = std::time::Instant::now();
        let conv = triangles_to_part(&tris);
        let elapsed = start.elapsed();
        assert!(conv.converted, "warnings: {:?}", conv.warnings);
        assert_eq!(conv.plane_count, 6);
        assert_eq!(conv.cylinder_count, 2);
        assert!(conv.part.solid_is_geometrically_valid(0));
        assert!(
            elapsed.as_secs_f64() < 3.0,
            "50k-triangle plate conversion took {elapsed:?}"
        );
    }

    #[test]
    fn refuses_freeform_uv_sphere_cleanly_and_fast_at_50k_triangles() {
        // 160 * 160 * 2 ≈ 50,880 triangles.
        let tris = uv_sphere_tris(160, 160, 20.0);
        assert!(tris.len() >= 50_000, "got {} tris", tris.len());
        let start = std::time::Instant::now();
        let conv = triangles_to_part(&tris);
        let elapsed = start.elapsed();
        assert!(!conv.converted);
        assert!(conv.part.faces.is_empty());
        assert!(!conv.warnings.is_empty());
        assert!(
            elapsed.as_secs_f64() < 3.0,
            "50k-triangle freeform refusal took {elapsed:?}"
        );
    }

    #[test]
    fn stl_binary_and_ascii_roundtrip_and_limit_enforcement() {
        let tris = plate_with_two_holes_tris(32);
        // Encode binary STL.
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

        // Enforce triangle limit cleanly with actual count & limit.
        let err = read_stl_with_limit(&bin, 10).unwrap_err();
        assert_eq!(
            err,
            StlError::TooManyTriangles {
                count: tris.len(),
                limit: 10
            }
        );

        // Encode ASCII STL.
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
}
