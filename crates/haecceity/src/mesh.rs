//! Faces as triangle meshes, as OpenCascade's `BRepMesh_IncrementalMesh` gives them, for
//! specify-core's mesh command and 3-D face picker: each face triangulated to
//! a chordal and an angular deflection, its vertices on the exact surface, its triangles wound
//! by the face's outward normal.
//!
//! 1. Boundary. Each edge is discretised once, for every face that uses it: its samples thinned
//!    so a chord stands for the samples it skips in space and, on each face's surface, its
//!    straight line in that face's parameters stands for them too, and the normals along it
//!    turn by no more than the angular deflection; then divided where a face's surface needs a
//!    closer spacing along it than the chord gives. Samples a face routes along a pole's line,
//!    or that stray within the deflection past a parameter line its boundary follows (an edge
//!    meeting a torus's top circle tangentially, see `straying`), are kept by neither face, and
//!    an edge running through a pole takes the pole as a point.
//!    Both faces of an edge take the same points ([`BoundaryPoint`]), at the edge's own
//!    positions in space, so a closed shell's mesh is meant to be watertight; [`open_edges`]
//!    counts each face's sides that are not paired.
//! 2. Polygons. A face's boundary loops ([`Part::uv_loops`]: unwrapped across periodic
//!    parameters, with poles and apexes routed along their parameter lines) carry the edges'
//!    points into its parameter space, unwrapped again across the seam of a closed freeform
//!    surface (which the reader marks non-periodic). A periodic face with no seam edge has two
//!    loops that each run once round (a seamless band, a cone up to its apex, a whole sphere
//!    between its poles): it is cut along a straight parameter line between a point of each, one
//!    that misses every hole, and both sides of the cut are the same points. Holes are moved by
//!    whole periods into the region they belong to. A side along a parameter line whose image
//!    strays from its chord (haecceity's closing of a loop along a pole) is sampled; any other
//!    side that strays is a jump across the surface and the face is refused.
//! 3. A constrained Delaunay triangulation (spade) of the polygons runs in parameter
//!    coordinates scaled to the spacing the surface needs in each direction (its normal's
//!    turning and its bending), so triangles lie along a cylinder's rulings rather than across
//!    them. It is refined by inserting edge midpoints until the surface strays from no triangle
//!    by more than the chordal deflection, the normals at an edge's ends differ by at most the
//!    angular deflection, and no triangle leans from the surface by more than it. Boundary sides
//!    are never split, so a triangle on one leaning only by that side's sag is not split for
//!    its lean, and a triangle across a fold of a freeform parameterisation is settled. The
//!    triangles are judged by the surface's points at their corners' parameters, not by a
//!    boundary point's edge position. A plane is meshed from its boundary alone.
//! 4. The triangles inside the polygons (by crossing parity, flooding the triangulation) are
//!    mapped onto the exact surface and wound so their normal is the face's outward one:
//!    counter-clockwise in (u, v) is along the surface's natural normal `Su × Sv`, which a
//!    reversed face points against. Points that are one point in space (a pole's parameter
//!    line, the two sides of a cut) are one vertex. A sliver, or any triangle larger than a
//!    speck, folded against the surface swaps its common side with a neighbour where that mends
//!    it, and is else left out and counted ([`FaceMesh::folded_dropped`]), which can leave a hole;
//!    a triangle too thin to see that is not folded is kept. A face whose triangles still fold over its own boundary chords (a ribbon narrower than
//!    their sag across it) has its edges unthinned, down to their samples, and every face on
//!    them meshed again.
//!
//! Honest failure: a face whose surface did not resolve, whose loops do not close or collapse,
//! whose boundary crosses itself in parameter space even unthinned, whose boundary jumps across
//! the surface, whose triangles fold over its boundary chords even unthinned (a sliver narrower
//! than its edges' samples' chords sag across it), whose refinement the vertex cap stops while
//! the surface is still more than ten deflections off, whose refinement stops short with its
//! mesh folded over a material share of it (triangles left out folded over 2% of it, or those
//! kept covering 1% beyond its exact area), whose converged mesh still leaves out triangles
//! folded over more than 2% of it once its folded chords are divided, or whose periodic loops
//! cannot be cut is
//! refused with the reason
//! ([`MeshRefusal`]). No patch is guessed, and no face is dropped silently.
//!
//! The method is specify-core-rust's stand-in (its `triangulate.rs`, upstream need U4), with
//! the boundary discretised per edge instead of per face.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::f64::consts::TAU;

use spade::handles::{FixedUndirectedEdgeHandle, FixedVertexHandle};
use spade::{ConstrainedDelaunayTriangulation, HasPosition, InsertionError, Point2, Triangulation};

use super::brep::Part;
use super::geom::{self, Surface, V3};
use super::uv::UvLoop;

mod deviation;
pub use deviation::MeshDeviation;

/// Refinement stops after this many rounds of insertions, however far from the tolerance.
const MAX_ROUNDS: usize = 40;
/// A face's triangulation never grows past this many vertices: it bounds the time and memory a
/// single face can take (a large freeform face at a fine deflection). A face stopped by it is
/// still meshed, coarser than asked, and says so ([`FaceMesh::converged`]).
const MAX_VERTICES: usize = 60_000;
/// Why a face is refused when [`MAX_VERTICES`] stops its refinement while the surface still
/// lies more than [`FAR_OFF`] deflections from its mesh: no mesh of it is kept (see
/// `Mesher::refine`).
const TOO_FINE: &str = "its refinement stalls far off the surface at this deflection";
/// How many deflections from its mesh the surface may still lie, as last measured, when
/// [`MAX_VERTICES`] stops a face's refinement, for its mesh to be kept rather than refused.
const FAR_OFF: f64 = 10.0;
/// Why a face is refused when its refinement stops short of the deflections (a cap, or a round
/// inserting nothing) with its mesh folded over a material share of it: the triangles left out
/// folded cover more than [`FOLDED_SHARE`] of the face's meshed area, or those kept cover more
/// than [`OVER_COVER`] beyond the face's exact area (folds left in: a mesh through the
/// surface's points covers no more than the surface unless its triangles stand askew or fold
/// back over it). A face whose exact area cannot be integrated is held to the first test alone.
/// A mesh short of the exact area is kept: chords cut inside the surface, and folds left out
/// are counted by the first test. Neither depends on the deflection: a twisted sweep stops below the vertex
/// cap, or near the surface in deflections when they are coarse, and was kept 29–90% off its
/// area (#671).
const FOLDS_OVER: &str = "its refinement stalls with its mesh folded over a material share of it";
/// The share of a face's meshed area (kept and left out) its triangles left out folded may
/// cover for its mesh to be kept: an unconverged rim fillet's two folds cover 1.04%.
const FOLDED_SHARE: f64 = 0.02;
/// Why a face whose refinement met the deflections is refused when, after its edge chords were
/// divided where triangles folded on them, its triangles left out folded still cover more than
/// [`FOLDED_SHARE`] of its meshed area: what is kept has holes where they were, and stands
/// askew over the rest (a B-spline slab top 31% folded was kept, #717).
const FOLDED: &str = "its mesh folds back over a material share of it";
/// How far an unconverged face's kept triangles may cover beyond its exact area, as a share of
/// it, for its mesh to be kept.
const OVER_COVER: f64 = 0.01;
/// Whether a face's refinement stopped it in a way its edges' spatial samples would not change
/// (`Part::mesh` does not mesh it again with them).
fn stalled(why: &str) -> bool {
    why == TOO_FINE || why == FOLDS_OVER || why == FOLDED
}

/// `result` refused ([`FOLDED`]) if its triangles left out folded cover more than
/// [`FOLDED_SHARE`] of the face's meshed area. A face that did not converge was held to this
/// test already, where its refinement stopped ([`FOLDS_OVER`]); a converged face is held to it
/// on its final mesh, once its folded chords have been divided.
fn folded_over(result: Meshed) -> Meshed {
    if let Ok((mesh, _, chords)) = &result {
        let (folded, kept) = chords.judged(mesh);
        if mesh.converged && folded > 0.0 && folded > FOLDED_SHARE * (kept + folded) {
            return Err(FOLDED.into());
        }
    }
    result
}
/// A face's mesh, with the edge samples (edge, sample) it asks its edges to keep (see
/// `PartMesher::force_splits`), or why it was refused.
type Meshed = Result<(FaceMesh, Vec<(usize, usize)>, Chords), String>;

/// How a face's refinement stopped (see `Mesher::refine`).
enum Refined {
    /// Every inside triangle meets the deflections.
    Converged,
    /// A cap or a round inserting nothing stopped it; the mesh is kept, coarser than asked,
    /// unless it folds over a material share of the face ([`FOLDS_OVER`]).
    Short,
    /// The vertex cap stopped it far from the surface: the face is refused.
    Far,
}

/// How a face's triangles stand to its boundary chords (see `Mesher::finish`).
#[derive(Clone, Copy, Debug, Default)]
struct Chords {
    /// Some triangle on three edge points folded over the face's own boundary chords.
    folded: bool,
    /// The area of all its triangles, those left out too, at their corners' surface points (a
    /// boundary point at its parameters rather than its edge position).
    on_surface: f64,
    /// Where triangles are left out folded: the area of those there were before any swapped its side
    /// (see `Mesher::swap_folds`), and how much more the others cover since. A face is refused by what
    /// was before: closing some of its folds does not make one with holes out of a face that is refused.
    before: Option<(f64, f64)>,
}

impl Chords {
    /// The area folded and the area kept that a mesh is judged by.
    fn judged(&self, mesh: &FaceMesh) -> (f64, f64) {
        let (folded, more) = self.before.unwrap_or((mesh.folded_dropped.1, 0.0));
        (folded, mesh.area() - more)
    }
}
/// Rounds of meshing again after keeping an edge sample inside each boundary chord a folded
/// triangle stood on (see `PartMesher::force_splits`).
const SPLIT_ROUNDS: usize = 6;
/// A triangle on a boundary side is thin beside it, in parameter space, when its height above
/// the side is less than this share of the side's length.
const THIN_BESIDE: f64 = 0.0625;
/// A triangle flat in parameter space stands on edge when the cosine between its normal and
/// the surface's at each corner is at most this (within about half a degree of upright).
const ON_EDGE: f64 = 0.01;
/// Samples along a parameter line added to a face's boundary (a cut, a pole's line), before
/// thinning.
const CUT_SAMPLES: usize = 128;
/// Boundary thinning, as shares of the chordal deflection: thinning can make two close
/// stretches of a boundary cross in parameter space (a narrow neck of the face), so a face that
/// crosses is tried again with its edges thinned less, down to the samples themselves.
const BOUNDARY_LEVELS: [f64; 4] = [1.0, 0.25, 1.0 / 16.0, 1e-6];

/// An in-circle test within this share of its terms' magnitude is a tie (four points on one
/// circle: every cell of a regular parameter grid). Delaunay leaves a tie's diagonal to the
/// positions' last bits, which differ between targets (wasm32 and native libm, through the
/// parameter scale and inverted boundary parameters); [`Mesher::triangles`] decides it by the
/// vertices' insertion order instead. Between wasm32 and native the share differs by at most
/// 4e-13 on the editor's samples, and ties sit at or below about 1e-11; on the corpus fewer
/// shares fall within a decade of 1e-7 than of its neighbours, and a point that near the
/// circle (a ten-millionth of its radius) is a tie for any drawing.
const COCIRCULAR: f64 = 1e-7;
/// An inside triangle's corners, counter-clockwise from the earliest inserted, whether each
/// side (from corner k to k + 1) is a constraint (the face's boundary), and the index of the
/// triangulation face it occupies (for per-round caches checked by the corners).
type Triangle = ([FixedVertexHandle; 3], [bool; 3], usize);

/// A side's tie test: the four vertices tested (see `Mesher::triangles`) and whether they tied.
type TieTest = ([u32; 4], bool);

/// A fast deterministic hasher (FxHash's mixing) for the refinement's per-round lookups.
#[derive(Default)]
struct Fx(u64);

impl std::hash::Hasher for Fx {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(u64::from(b));
        }
    }
    fn write_u64(&mut self, x: u64) {
        self.0 = (self.0.rotate_left(5) ^ x).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
    fn write_usize(&mut self, x: usize) {
        self.write_u64(x as u64);
    }
}

type FxBuild = std::hash::BuildHasherDefault<Fx>;

/// A triangle's side: its vertex pair (lower first), whether a constraint, its ends and the
/// opposite corner.
type Side<'a> = ((usize, usize), bool, &'a Node, &'a Node, &'a Node);

/// Why a face's boundary cannot be triangulated as it is thinned.
const CROSSES: &str = "its boundary crosses itself in parameter space";

/// A mesh vertex on the part's edges, the same in every face that uses that edge: a vertex of
/// the part (the least-numbered one at its point), or a point of an edge's discretisation (its
/// index along the edge, from the start).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum BoundaryPoint {
    Vertex(usize),
    Edge { edge: usize, index: usize },
}

/// One face's triangles, wound outward.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct FaceMesh {
    /// Vertices on the exact surface (boundary vertices at their edge's positions).
    pub points: Vec<V3>,
    /// Each vertex's surface parameters (for a vertex the face meets twice, a cut or a seam,
    /// the first).
    pub uv: Vec<(f64, f64)>,
    /// Vertex indices, counter-clockwise seen from outside the solid.
    pub triangles: Vec<[usize; 3]>,
    /// Per vertex, where it lies on the part's edges; `None` inside the face.
    pub boundary: Vec<Option<BoundaryPoint>>,
    /// Whether refinement met the deflections everywhere; false when [`MAX_VERTICES`] or
    /// [`MAX_ROUNDS`] stopped it first.
    pub converged: bool,
    /// Triangles left out because they faced against the surface (a sliver or speck folded at a
    /// degenerate side or corner, a ribbon face narrower than its boundary chords' sag, a fold
    /// of a freeform parameterisation; see `finish`), and their total area. Each of them can leave
    /// a hole in the mesh: [`open_edges`] counts the open sides.
    pub folded_dropped: (usize, f64),
}

impl FaceMesh {
    /// The triangle's area in space.
    pub fn triangle_area(&self, t: usize) -> f64 {
        let [a, b, c] = self.triangles[t].map(|i| self.points[i]);
        0.5 * geom::norm(geom::cross(geom::sub(b, a), geom::sub(c, a)))
    }

    /// The total area of the triangles.
    pub fn area(&self) -> f64 {
        (0..self.triangles.len())
            .map(|t| self.triangle_area(t))
            .sum()
    }
}

/// Why a face was not triangulated.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct MeshRefusal {
    pub reason: String,
}

impl std::fmt::Display for MeshRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.reason)
    }
}

impl std::error::Error for MeshRefusal {}

impl Part {
    /// `face` triangulated to the chordal `deflection` (mm) and `angular` deflection (radians),
    /// or why it cannot be. specify-core meshes at a deflection of 0.001 of the part's diagonal
    /// and 0.3 rad.
    ///
    /// The face is meshed on its own: its edges are thinned as finely as it needs. In
    /// [`Part::mesh`] an edge is thinned as finely as either of its faces needs, so where a
    /// neighbour needed its shared edge thinned less (a narrow neck of that face) this face's
    /// mesh differs from its mesh there. If its selected boundary cannot be triangulated,
    /// this call retries with spatial edges locally. Use [`Part::mesh`] to share that choice
    /// across faces. An edge chord a folded triangle stood on is divided here too (see
    /// [`Part::mesh`]), for this face alone.
    pub fn triangulate(
        &self,
        face: usize,
        deflection: f64,
        angular: f64,
    ) -> Result<FaceMesh, MeshRefusal> {
        let mut mesher = PartMesher::new(self, deflection, angular)?;
        let mut result = mesher.triangulate(face);
        // A face whose refinement stalled (see `stalled`) is refused whatever its edges.
        if result.as_ref().is_err_and(|why| !stalled(why)) && mesher.use_spatial_edges([face]) {
            result = mesher.triangulate(face);
        }
        result.map_err(|reason| MeshRefusal { reason })
    }

    /// Every face triangulated to the chordal `deflection` (mm) and `angular` deflection
    /// (radians), by face index; a face that cannot be is refused with the reason.
    ///
    /// The mesh can have a hole even where every face is meshed. To know, pass the whole result to
    /// [`open_edges`]: it is closed if every face is meshed and the counts are all zero.
    ///
    /// Neighbouring faces share their edges' points, so the mesh of a closed shell is meant to be
    /// watertight. What leaves a gap all the same: a refused face, a triangle left out folded against
    /// the surface ([`FaceMesh::folded_dropped`]), or two faces whose meshes do not meet point for
    /// point along an edge, which shows in no other count. A chord of an edge that a folded triangle
    /// stood on is first divided at an edge sample inside it, in both its faces, and the faces
    /// meshed again (unless that makes either face's boundary cross itself).
    pub fn mesh(&self, deflection: f64, angular: f64) -> Vec<Result<FaceMesh, MeshRefusal>> {
        let mut mesher = match PartMesher::new(self, deflection, angular) {
            Ok(m) => m,
            Err(refusal) => return vec![Err(refusal); self.faces.len()],
        };
        loop {
            let meshes = mesher.mesh();
            // A face whose refinement stalled (see `stalled`) is refused whatever its edges.
            let refused = meshes.iter().enumerate().filter_map(|(face, mesh)| {
                matches!(mesh, Err(why) if !stalled(&why.reason)).then_some(face)
            });
            // Switching a shared edge can make a previously successful neighbour fail.
            // Each retry permanently switches at least one more edge for this mesh.
            if !mesher.use_spatial_edges(refused) {
                return meshes;
            }
        }
    }
}

/// For each face of a part's mesh ([`Part::mesh`], by face index), how many of its triangle
/// sides lie on a mesh edge that the part's triangles do not use exactly twice: a side used
/// once (a gap) or by three or more triangles each counts. A side's ends are matched across
/// faces by [`FaceMesh::boundary`] (a vertex on the part's edges is its [`BoundaryPoint`] in
/// every face; any other is its face's own). The counts sum to zero exactly when every mesh
/// edge is shared by two triangles; with every face meshed, the mesh is then closed.
/// Zero promises only that pairing: not that the triangles are consistently oriented, that
/// every vertex is manifold (two solids touching at a vertex count 0), that the mesh does not
/// cross itself, or that coincident points (a pole's fan) share one vertex.
///
/// A refused face has no triangles and counts 0, so each side a neighbour shares with it is
/// open and counted on the neighbour. A triangle left out folded ([`FaceMesh::folded_dropped`])
/// opens the sides around it the same way, an open shell's free edges are open, and so are
/// two faces' sides along an edge whose points do not match. Pass the whole part's mesh: the
/// meshes of [`Part::triangulate`] and [`Part::triangulate_for_deviation`] are each of one
/// face alone, and its sides along its edges would all count.
///
/// The work is linear in the sides: every vertex is numbered densely (the part's vertices,
/// then each edge's points, then each face's inner vertices) and each side filed under its
/// lower-numbered end, so a bucket holds only the few sides at one vertex.
pub fn open_edges(meshes: &[Result<FaceMesh, MeshRefusal>]) -> Vec<usize> {
    let points = || {
        meshes
            .iter()
            .flatten()
            .flat_map(|m| m.boundary.iter().flatten())
    };
    let vertices = (points().filter_map(|b| match *b {
        BoundaryPoint::Vertex(v) => Some(v + 1),
        BoundaryPoint::Edge { .. } => None,
    }))
    .max()
    .unwrap_or(0);
    // `start[e]` numbers edge `e`'s first point, `start[e + 1]` one past its last.
    let mut start = Vec::new();
    for b in points() {
        if let BoundaryPoint::Edge { edge, index } = *b {
            if start.len() < edge + 2 {
                start.resize(edge + 2, 0);
            }
            start[edge + 1] = start[edge + 1].max(index + 1);
        }
    }
    if start.is_empty() {
        start.push(0);
    }
    start[0] = vertices;
    for e in 1..start.len() {
        start[e] += start[e - 1];
    }
    let mut count = start[start.len() - 1];
    let numbers: Vec<Vec<usize>> = (meshes.iter())
        .map(|mesh| {
            let Ok(mesh) = mesh else { return Vec::new() };
            (mesh.boundary.iter())
                .map(|b| match *b {
                    Some(BoundaryPoint::Vertex(v)) => v,
                    Some(BoundaryPoint::Edge { edge, index }) => start[edge] + index,
                    None => {
                        count += 1;
                        count - 1
                    }
                })
                .collect()
        })
        .collect();
    // Each side as (lower end, upper end, face).
    let mut sides = Vec::new();
    for (face, (mesh, number)) in meshes.iter().zip(&numbers).enumerate() {
        let Ok(mesh) = mesh else { continue };
        for t in &mesh.triangles {
            let [a, b, c] = t.map(|k| number[k]);
            for (p, q) in [(a, b), (b, c), (c, a)] {
                sides.push((p.min(q), p.max(q), face));
            }
        }
    }
    // `at[v]..at[v + 1]` are the sides whose lower end is `v`, as (upper end, face).
    let mut at = vec![0; count + 1];
    for &(a, _, _) in &sides {
        at[a + 1] += 1;
    }
    for v in 0..count {
        at[v + 1] += at[v];
    }
    let mut filed = vec![(0, 0); sides.len()];
    let mut next = at.clone();
    for &(a, b, face) in &sides {
        filed[next[a]] = (b, face);
        next[a] += 1;
    }
    let mut open = vec![0; meshes.len()];
    for v in 0..count {
        let bucket = &mut filed[at[v]..at[v + 1]];
        bucket.sort_unstable();
        for run in bucket.chunk_by(|x, y| x.0 == y.0) {
            if run.len() != 2 {
                for &(_, face) in run {
                    open[face] += 1;
                }
            }
        }
    }
    open
}

impl Part {
    /// The periods of `face`'s surface parameters (u, v), as the mesher unwraps them: 2π in a
    /// periodic direction of an analytic surface (a cylinder's u, a torus's u and v), and the
    /// parameter range of a freeform surface in a direction whose two sides meet (a closed
    /// B-spline surface, which the reader marks non-periodic); `None` in a direction that does
    /// not close. A mesh's [`FaceMesh::uv`] may be unwrapped by whole periods past the
    /// surface's range (a loop across a seam): reduce them by these to compare across a seam.
    /// `None` when there is no such face.
    pub fn face_periods(&self, face: usize) -> Option<(Option<f64>, Option<f64>)> {
        let sheet = Sheet::new(&self.faces.get(face)?.surface);
        Some((sheet.period[0], sheet.period[1]))
    }

    /// `face` triangulated for measuring how far a mesh strays from the surface (the
    /// deviation a mesh achieves), rather than for display: like [`Part::triangulate`], but a
    /// whole sphere bounded only by its poles' vertex loops is a latitude–longitude grid, and
    /// a whole torus (both directions closed, every edge a seam) or a whole cylindrical band
    /// (closed round, bounded by its end circles) is a regular grid, each spaced to the
    /// `deflection` and half the `angular` deflection from its radii. Those grids avoid the
    /// singular parameter-space triangulation of a pole and the slivers of a seamless band.
    ///
    /// A grid's points are the surface's at the grid's parameters, not its edges' points:
    /// [`FaceMesh::boundary`] is `None` throughout and the face's mesh does not share its
    /// neighbours' boundary points. Use [`Part::mesh`] for a watertight mesh.
    pub fn triangulate_for_deviation(
        &self,
        face: usize,
        deflection: f64,
        angular: f64,
    ) -> Result<FaceMesh, MeshRefusal> {
        let refuse = |reason: String| MeshRefusal { reason };
        let f = self
            .faces
            .get(face)
            .ok_or_else(|| refuse(format!("no face {face} in the part")))?;
        if !(deflection > 0.0 && deflection.is_finite()) {
            return Err(refuse(format!(
                "deflection {deflection} is not a positive length"
            )));
        }
        if !(angular > 0.0 && angular.is_finite()) {
            return Err(refuse(format!(
                "angular deflection {angular} is not a positive angle"
            )));
        }
        if let Surface::Sphere { radius, .. } = f.surface
            && !f.loops.is_empty()
            && f.loops.iter().all(|lp| lp.vertex.is_some())
        {
            let (_, _, lo, hi) = self
                .uv_bounds(face)
                .ok_or_else(|| refuse("the sphere has no parameter bounds".into()))?;
            return sphere_grid(f, radius, lo, hi, deflection, angular).map_err(refuse);
        }
        if let Some(mesh) = periodic_grid(self, face, deflection, angular) {
            return mesh.map_err(refuse);
        }
        self.triangulate(face, deflection, angular)
    }
}

/// A grid's triangles wound outward, its points the surface's at `uv`.
fn grid_mesh(
    f: &crate::brep::Face,
    uv: Vec<(f64, f64)>,
    mut triangles: Vec<[usize; 3]>,
) -> FaceMesh {
    if f.reversed {
        for triangle in &mut triangles {
            triangle.swap(1, 2);
        }
    }
    FaceMesh {
        points: uv.iter().map(|&(u, v)| f.surface.value(u, v)).collect(),
        boundary: vec![None; uv.len()],
        uv,
        triangles,
        converged: true,
        folded_dropped: (0, 0.0),
    }
}

/// A whole sphere between latitudes `lo` and `hi` (its poles) as a latitude–longitude grid,
/// rows and columns spaced so a chord across a cell sags no more than the deflection.
fn sphere_grid(
    f: &crate::brep::Face,
    radius: f64,
    lo: f64,
    hi: f64,
    deflection: f64,
    angular: f64,
) -> Result<FaceMesh, String> {
    let angle = (3.0 * deflection / radius).sqrt().min(0.5 * angular);
    let rows = ((hi - lo) / angle).ceil().max(2.0) as usize;
    let columns = (TAU / angle).ceil().max(3.0) as usize;
    if rows.saturating_mul(columns.saturating_add(1)) > MAX_VERTICES {
        return Err(format!(
            "the whole sphere's grid exceeds the {MAX_VERTICES}-vertex limit"
        ));
    }
    let mut uv = vec![(0.0, lo)];
    for row in 1..rows {
        let v = lo + (hi - lo) * row as f64 / rows as f64;
        for column in 0..=columns {
            uv.push((TAU * column as f64 / columns as f64, v));
        }
    }
    let north = uv.len();
    uv.push((0.0, hi));
    let mut triangles = Vec::new();
    for column in 0..columns {
        triangles.push([0, 2 + column, 1 + column]);
        let last = 1 + (rows - 2) * (columns + 1) + column;
        triangles.push([last, last + 1, north]);
    }
    for row in 0..rows - 2 {
        for column in 0..columns {
            let a = 1 + row * (columns + 1) + column;
            let d = a + columns + 1;
            triangles.extend([[a, a + 1, d + 1], [a, d + 1, d]]);
        }
    }
    Ok(grid_mesh(f, uv, triangles))
}

/// A whole torus (both directions closed round, every edge used twice: seams) or a whole
/// cylindrical band (closed round, its other edges circles of the cylinder at its ends) as a
/// regular grid in its parameters, each curved direction spaced by its own radius (a
/// cylinder's rulings are straight: one row); `None` for any other face.
fn periodic_grid(
    part: &Part,
    face: usize,
    deflection: f64,
    angular: f64,
) -> Option<Result<FaceMesh, String>> {
    let f = &part.faces[face];
    let (u0, u1, v0, v1) = part.uv_bounds(face)?;
    if ((u1 - u0) - TAU).abs() > 1e-6 {
        return None;
    }
    let mut uses = BTreeMap::new();
    for &(edge, _) in f.loops.iter().flat_map(|lp| &lp.edges) {
        *uses.entry(edge).or_insert(0_usize) += 1;
    }
    let spacing = |radius: f64| (2.0 * deflection / radius).sqrt().min(0.5 * angular);
    let (columns, rows, closed_v) = match &f.surface {
        Surface::Torus { major, minor, .. }
            if major > minor
                && *minor > 0.0
                && ((v1 - v0) - TAU).abs() <= 1e-6
                && !uses.is_empty()
                && uses.values().all(|&n| n == 2) =>
        {
            (
                ((u1 - u0) / spacing(major + minor)).ceil() as usize,
                ((v1 - v0) / spacing(*minor)).ceil() as usize,
                true,
            )
        }
        Surface::Cylinder { frame, radius }
            if !uses.is_empty()
                && uses.iter().all(|(&edge, &n)| {
                    if n == 2 {
                        return true;
                    }
                    let tolerance = 1e-6 * radius.abs().max(1.0);
                    match &part.edges[edge].curve {
                        geom::Curve::Circle {
                            frame: circle,
                            radius: r,
                        } => {
                            let centre = frame.to_local(circle.origin);
                            (r - radius).abs() < tolerance
                                && centre[0].hypot(centre[1]) < tolerance
                                && (centre[2] - v0).abs().min((centre[2] - v1).abs()) < tolerance
                                && geom::dot(frame.z, circle.z).abs() > 1.0 - 1e-8
                        }
                        _ => false,
                    }
                }) =>
        {
            (((u1 - u0) / spacing(*radius)).ceil() as usize, 1, false)
        }
        _ => return None,
    };
    let columns = columns.max(3);
    let rows = if closed_v { rows.max(3) } else { rows };
    let rings = if closed_v { rows } else { rows + 1 };
    if columns.saturating_mul(rings) > MAX_VERTICES {
        return Some(Err(format!(
            "the periodic grid exceeds the {MAX_VERTICES}-vertex limit"
        )));
    }
    let mut uv = Vec::with_capacity(columns * rings);
    for row in 0..rings {
        let v = v0 + (v1 - v0) * row as f64 / rows as f64;
        for column in 0..columns {
            uv.push((u0 + (u1 - u0) * column as f64 / columns as f64, v));
        }
    }
    let mut triangles = Vec::with_capacity(2 * rows * columns);
    for row in 0..rows {
        for column in 0..columns {
            let a = row * columns + column;
            let b = row * columns + (column + 1) % columns;
            let c = ((row + 1) % rings) * columns + (column + 1) % columns;
            let d = ((row + 1) % rings) * columns + column;
            triangles.extend([[a, b, c], [a, c, d]]);
        }
    }
    Some(Ok(grid_mesh(f, uv, triangles)))
}

thread_local! {
    static FACE_MESHINGS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static TIE_WORK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many times the mesher has meshed a face on this thread, each attempt counted (refused
/// ones too): a deterministic measure of the work [`Part::mesh`] and [`Part::triangulate`]
/// did, for tests to bound.
#[doc(hidden)]
pub fn face_meshings() -> usize {
    FACE_MESHINGS.with(std::cell::Cell::get)
}

/// How much tie-breaking work the mesher has done on this thread (see `Mesher::triangles`):
/// four-vertex tie tests made plus neighbours looked up across a side. A side keeps its answer
/// while its four vertices do, and a neighbour is looked up only for a flip, so this grows with
/// the sides refinement changed, not with every side every round. A deterministic measure of
/// that work, for tests to bound (#409).
#[doc(hidden)]
pub fn tie_work() -> usize {
    TIE_WORK.with(std::cell::Cell::get)
}

/// Whether a face's edges are thinned less (see [`BOUNDARY_LEVELS`]) and it is meshed again:
/// `Some(false)` where its boundary crosses itself in parameter space (one level less),
/// `Some(true)` where a triangle folded over its own boundary chords (down to the samples
/// themselves: the face is narrower than its chords' sag across it, a thread's run-out ribbon
/// a few micrometres wide beside chords that sag a hundredth of a millimetre, #639, and only
/// the samples' own spacing comes near its width).
fn thin_less(result: &Meshed) -> Option<bool> {
    match result {
        Err(why) => (why == CROSSES).then_some(false),
        Ok((_, _, chords)) => chords.folded.then_some(true),
    }
}

/// Why a face whose edges were unthinned for its folds (see [`thin_less`]) is refused: its
/// triangles still fold over its boundary chords, and those left out cover a tenth of what is
/// kept or more; or its triangles' area, at their edge points' positions, differs by more than
/// half from their area at those points' surface parameters (points on its chords stand off
/// the surface by more than the face is wide). The face is narrower than even its edges'
/// samples' chords sag across it (a thread's run-out sliver a hundredth of a micrometre wide
/// beside samples a tenth of a millimetre apart, #639): no triangulation of those points stands
/// for it.
fn narrower_than_chords(result: &Meshed) -> Option<String> {
    let Ok((mesh, _, chords)) = result else {
        return None;
    };
    let (folded, kept) = chords.judged(mesh);
    let why = if chords.folded && folded >= 0.1 * kept {
        format!("triangles folded over them cover {folded:.3e}, beside {kept:.3e} kept")
    } else if (kept + folded - chords.on_surface).abs() > 0.5 * chords.on_surface {
        format!(
            "its triangles cover {:.3e}, {:.3e} at their corners' surface points",
            kept + folded,
            chords.on_surface
        )
    } else {
        return None;
    };
    Some(format!(
        "it is narrower than its boundary chords' sag across it ({why})"
    ))
}

impl PartMesher<'_> {
    fn triangulate(&mut self, face: usize) -> Result<FaceMesh, String> {
        let mut result = Err(CROSSES.to_owned());
        let mut level = 0;
        // The face's mesh before its edges were unthinned for its folds (see `thin_less`).
        let mut thinned = None;
        while level < BOUNDARY_LEVELS.len() {
            result = self.face(face, &|_| level);
            for _ in 0..SPLIT_ROUNDS {
                let added = self.force_splits(&result);
                if added.is_empty() {
                    break;
                }
                let split = self.face(face, &|_| level);
                if split.is_err() {
                    // The kept samples made the boundary cross: they are given up.
                    self.unforce(&added);
                    result = self.face(face, &|_| level);
                    break;
                }
                result = split;
            }
            match thin_less(&result) {
                None => break,
                Some(false) => level += 1,
                Some(true) if thinned.is_none() && level + 1 < BOUNDARY_LEVELS.len() => {
                    level = BOUNDARY_LEVELS.len() - 1;
                    thinned = Some(result.clone());
                }
                Some(true) => break,
            }
        }
        if let Some(thinned) = thinned {
            // Unthinned, as in `mesh`, unless that leaves the face unmeshed.
            if result.is_err() {
                result = thinned;
            } else if let Some(why) = narrower_than_chords(&result) {
                return Err(why);
            }
        }
        folded_over(result).map(|(mesh, _, _)| mesh)
    }

    /// Keeps, in each edge's plan, the samples the meshed faces asked for: one inside each
    /// boundary chord a triangle facing against the surface stood on (see `finish`). Returns
    /// the samples newly kept; the plans of those edges are made again.
    fn force_splits(&mut self, result: &Meshed) -> Vec<(usize, usize)> {
        let Ok((_, splits, _)) = result else {
            return Vec::new();
        };
        let mut added = Vec::new();
        for &(edge, sample) in splits {
            if !self.given_up.contains(&(edge, sample))
                && self.forced.entry(edge).or_default().insert(sample)
            {
                self.plans.retain(|&(e, _), _| e != edge);
                added.push((edge, sample));
            }
        }
        added
    }

    /// Gives up kept samples (they made a face's boundary cross itself): they are not kept
    /// again, and the plans of their edges are made again.
    fn unforce(&mut self, samples: &[(usize, usize)]) {
        for &(edge, sample) in samples {
            if let Some(kept) = self.forced.get_mut(&edge) {
                kept.remove(&sample);
            }
            self.given_up.insert((edge, sample));
            self.plans.retain(|&(e, _), _| e != edge);
        }
    }

    fn mesh(&mut self) -> Vec<Result<FaceMesh, MeshRefusal>> {
        // Samples kept in an earlier pass start over: the levels do.
        let forced = std::mem::take(&mut self.forced);
        self.plans.retain(|(e, _), _| !forced.contains_key(e));
        let part = self.part;
        let n = part.faces.len();
        let mut level = vec![0usize; part.edges.len()];
        let mut out: Vec<Option<Meshed>> = vec![None; n];
        let mut dirty = vec![true; n];
        let edge_faces = part.edge_faces();
        loop {
            for f in 0..n {
                if dirty[f] {
                    out[f] = Some(self.face(f, &|e| level[e]));
                    dirty[f] = false;
                }
            }
            // A face whose boundary crosses itself: its edges at its finest-thinned level are
            // thinned one level less, and every face on them meshed again.
            let mut raised = false;
            for (f, result) in out.iter().enumerate() {
                if !matches!(result, Some(Err(why)) if why == CROSSES) {
                    continue;
                }
                let edges = part.face_edges(f);
                let Some(least) = edges.iter().map(|&e| level[e]).min() else {
                    continue;
                };
                if least + 1 >= BOUNDARY_LEVELS.len() {
                    continue;
                }
                for &e in &edges {
                    if level[e] == least {
                        level[e] = least + 1;
                        for &g in &edge_faces[e] {
                            dirty[g] = true;
                        }
                    }
                }
                raised = true;
            }
            if !raised {
                break;
            }
        }
        // Each chord a folded triangle stood on keeps a sample inside it, in both its faces;
        // a sample that makes a meshed face's boundary cross is given up again.
        let settled_level = level.clone();
        for _ in 0..SPLIT_ROUNDS {
            let meshed: Vec<bool> = out.iter().map(|r| matches!(r, Some(Ok(_)))).collect();
            let mut added = Vec::new();
            for result in out.iter().flatten() {
                added.extend(self.force_splits(result));
            }
            if added.is_empty() {
                break;
            }
            let mut touched: Vec<usize> = added.iter().map(|&(e, _)| e).collect();
            loop {
                // Each face on a touched edge is meshed again once, however many of its edges'
                // samples were kept (one per sample was quadratic on a face with many folds).
                let faces: std::collections::BTreeSet<usize> = touched
                    .iter()
                    .flat_map(|&e| edge_faces[e].iter().copied())
                    .collect();
                for g in faces {
                    out[g] = Some(self.face(g, &|e| level[e]));
                }
                let broken_faces: Vec<usize> = (0..n)
                    .filter(|&g| meshed[g] && !matches!(out[g], Some(Ok(_))))
                    .collect();
                // A face the kept samples made cross has its edges thinned one level less
                // first, as before; only where that is spent are its kept samples given up.
                let mut raised = Vec::new();
                for &g in &broken_faces {
                    if !matches!(&out[g], Some(Err(why)) if why == CROSSES) {
                        continue;
                    }
                    let edges = part.face_edges(g);
                    let Some(least) = edges.iter().map(|&e| level[e]).min() else {
                        continue;
                    };
                    if least + 1 < BOUNDARY_LEVELS.len() {
                        for &e in &edges {
                            if level[e] == least {
                                level[e] = least + 1;
                                self.plans.retain(|&(f, _), _| f != e);
                                raised.push(e);
                            }
                        }
                    }
                }
                if !raised.is_empty() {
                    touched = raised;
                    continue;
                }
                let broken: std::collections::BTreeSet<usize> = broken_faces
                    .iter()
                    .flat_map(|&g| part.face_edges(g))
                    .collect();
                let undo: Vec<(usize, usize)> = broken
                    .iter()
                    .flat_map(|&e| {
                        self.forced
                            .get(&e)
                            .into_iter()
                            .flatten()
                            .map(move |&k| (e, k))
                    })
                    .collect();
                if undo.is_empty() {
                    break;
                }
                self.unforce(&undo);
                added.retain(|s| !undo.contains(s));
                touched = undo.iter().map(|&(e, _)| e).collect();
                // Its edges go back to the thinning they met without the samples.
                for &e in &broken {
                    if level[e] != settled_level[e] {
                        level[e] = settled_level[e];
                        self.plans.retain(|&(f, _), _| f != e);
                        touched.push(e);
                    }
                }
            }
        }
        // A face still folded over its own boundary chords is narrower than their sag across it:
        // its edges are unthinned (see `thin_less`) and every face on them meshed again, unless
        // that leaves a meshed face unmeshed.
        let finest = BOUNDARY_LEVELS.len() - 1;
        let folded: Vec<usize> = (0..n)
            .filter(|&f| out[f].as_ref().and_then(thin_less) == Some(true))
            .filter(|&f| part.face_edges(f).iter().any(|&e| level[e] < finest))
            .collect();
        let narrow: std::collections::BTreeSet<usize> = folded
            .iter()
            .flat_map(|&f| part.face_edges(f))
            .filter(|&e| level[e] < finest)
            .collect();
        if !narrow.is_empty() {
            for &e in &narrow {
                level[e] = finest;
            }
            let faces: std::collections::BTreeSet<usize> = narrow
                .iter()
                .flat_map(|&e| edge_faces[e].iter().copied())
                .collect();
            let before: Vec<(usize, Option<Meshed>)> = faces
                .iter()
                .map(|&g| (g, std::mem::take(&mut out[g])))
                .collect();
            for &g in &faces {
                out[g] = Some(self.face(g, &|e| level[e]));
            }
            if before
                .iter()
                .any(|(g, r)| matches!(r, Some(Ok(_))) && !matches!(out[*g], Some(Ok(_))))
            {
                for (g, r) in before {
                    out[g] = r;
                }
            } else {
                for f in folded {
                    if let Some(why) = out[f].as_ref().and_then(narrower_than_chords) {
                        out[f] = Some(Err(why));
                    }
                }
            }
        }
        out.into_iter()
            .map(|r| {
                folded_over(r.unwrap_or_else(|| Err("the face was not meshed".into())))
                    .map(|(mesh, _, _)| mesh)
                    .map_err(|reason| MeshRefusal { reason })
            })
            .collect()
    }
}

/// A face's surface with its periods: 2π in the periodic directions of the analytic kinds, and
/// the parameter range of a freeform surface in a direction where its two sides meet (a closed
/// B-spline surface, which haecceity marks non-periodic). A closed freeform direction is
/// evaluated wrapped back into the surface's range, so a loop unwrapped across its seam, and a
/// band cut open along it, can be triangulated like a cylinder's.
#[derive(Clone, Copy)]
struct Sheet<'a> {
    surface: &'a Surface,
    period: [Option<f64>; 2],
    /// Per direction, the start of the range a closed freeform direction wraps into.
    wrap: [Option<f64>; 2],
}

impl<'a> Sheet<'a> {
    fn new(surface: &'a Surface) -> Self {
        let (pu, pv) = surface.periodic();
        let mut sheet = Sheet {
            surface,
            period: [pu.then_some(TAU), pv.then_some(TAU)],
            wrap: [None, None],
        };
        if let Some(nurbs) = surface.chart() {
            let (u0, u1, v0, v1) = nurbs.domain();
            // The two sides of the range meet if they are the same points in space.
            let meets = |side: &dyn Fn(f64) -> (V3, V3)| {
                (0..=8).all(|i| {
                    let (a, b) = side(i as f64 / 8.0);
                    geom::dist(a, b) <= 1e-6 * (1.0 + geom::norm(a))
                })
            };
            if u1 > u0
                && meets(&|t| {
                    (
                        surface.value(u0, v0 + t * (v1 - v0)),
                        surface.value(u1, v0 + t * (v1 - v0)),
                    )
                })
            {
                sheet.period[0] = Some(u1 - u0);
                sheet.wrap[0] = Some(u0);
            }
            if v1 > v0
                && meets(&|t| {
                    (
                        surface.value(u0 + t * (u1 - u0), v0),
                        surface.value(u0 + t * (u1 - u0), v1),
                    )
                })
            {
                sheet.period[1] = Some(v1 - v0);
                sheet.wrap[1] = Some(v0);
            }
        }
        sheet
    }

    /// (u, v) wrapped into a closed freeform surface's range.
    fn wrapped(&self, u: f64, v: f64) -> (f64, f64) {
        let fold = |x: f64, axis: usize| match (self.wrap[axis], self.period[axis]) {
            (Some(start), Some(period)) => start + (x - start).rem_euclid(period),
            _ => x,
        };
        (fold(u, 0), fold(v, 1))
    }

    fn value(&self, u: f64, v: f64) -> V3 {
        let (u, v) = self.wrapped(u, v);
        self.surface.value(u, v)
    }

    fn normal(&self, u: f64, v: f64) -> Option<V3> {
        let (u, v) = self.wrapped(u, v);
        self.surface.normal(u, v)
    }

    /// `x` moved by whole periods of direction `axis` to lie nearest `reference`.
    fn nearest(&self, x: f64, reference: f64, axis: usize) -> f64 {
        match self.period[axis] {
            Some(period) => x + period * ((reference - x) / period).round(),
            None => x,
        }
    }
}

/// What every edge discretisation and face polygon reads of a face: its sheet, its loops
/// unwrapped, each edge sample's parameters, and the parameter scale its triangulation uses.
struct Setup<'a> {
    sheet: Sheet<'a>,
    raw: std::borrow::Cow<'a, [UvLoop]>,
    selected: bool,
    /// Per loop, its points unwrapped across a closed freeform surface's seam too.
    loops: Vec<Vec<(f64, f64)>>,
    /// (edge, sample index) → the sample's parameters in this face (its first use).
    uv: SampleUvs,
    normals: std::cell::RefCell<BTreeMap<usize, NormalSamples>>,
    scale: (f64, f64),
}

#[derive(Default)]
struct SampleUvs {
    runs: BTreeMap<usize, Vec<Option<(f64, f64)>>>,
}

impl SampleUvs {
    fn insert_loop(
        &mut self,
        edges: &[(usize, bool)],
        sources: &[Option<(usize, usize)>],
        points: &[(f64, f64)],
    ) {
        let mut first = 0;
        let sources = &sources[..sources.len().min(points.len())];
        for group in sources.chunk_by(|a, b| a.map(|p| p.0) == b.map(|p| p.0)) {
            if let Some((place, _)) = group.first().copied().flatten() {
                let run = self.runs.entry(edges[place].0).or_default();
                let needed = group.iter().flatten().map(|p| p.1 + 1).max().unwrap_or(0);
                if run.len() < needed {
                    run.resize(needed, None);
                }
                for (source, &point) in group.iter().zip(&points[first..]) {
                    if let Some((_, sample)) = source {
                        run[*sample].get_or_insert(point);
                    }
                }
            }
            first += group.len();
        }
    }

    fn remove(&mut self, edge: usize, sample: usize) {
        if let Some(value) = self.runs.get_mut(&edge).and_then(|r| r.get_mut(sample)) {
            *value = None;
        }
    }

    fn edge(&self, edge: usize, n: usize) -> std::borrow::Cow<'_, [Option<(f64, f64)>]> {
        let run = self.runs.get(&edge);
        if let Some(run) = run
            && run.len() >= n
        {
            return std::borrow::Cow::Borrowed(&run[..n]);
        }
        std::borrow::Cow::Owned(
            (0..n)
                .map(|k| run.and_then(|r| r.get(k)).copied().flatten())
                .collect(),
        )
    }
}

/// A face's view of an edge's samples: its setup, and each sample's parameters and normal
/// there (`None` where it routes the sample along a pole's line).
type View<'s, 'a> = (
    &'s Setup<'a>,
    std::borrow::Cow<'s, [Option<(f64, f64)>]>,
    std::cell::Ref<'s, NormalSamples>,
    Option<&'s [(f64, f64)]>,
);

/// An edge's points, shared by the faces that use it, in order from the start.
#[derive(Clone, Debug, PartialEq)]
struct Plan {
    points: Vec<V3>,
    /// Per sample, its index in `points` if kept.
    at_sample: Vec<Option<usize>>,
    /// Per segment (sample `i` to `i + 1`), the points inside it and their fractions along it,
    /// in order.
    between: Vec<Vec<(usize, f64)>>,
}

/// A mesh vertex's identity across the faces and within one: a point on the part's edges, a
/// singular parameter line (one point in space: the part's vertex there, if it has one), a
/// point of a cut (both sides), or a point sampled on a side along a parameter line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Shared(BoundaryPoint),
    Pole(u8, Option<BoundaryPoint>),
    Cut(usize),
    Side(usize),
}

/// A boundary polygon's point.
#[derive(Clone, Copy, Debug)]
struct BNode {
    uv: (f64, f64),
    point: V3,
    key: Option<Key>,
}

/// The selected spatial discretisation of a topological edge, in STEP vertex order.
pub(super) struct MeshEdge<'a> {
    pub(super) face: usize,
    pub(super) trim: &'a crate::mass::EdgeTrim,
    pub(super) samples: std::borrow::Cow<'a, crate::mass::TrimSamples>,
}

struct PartMesher<'a> {
    part: &'a Part,
    deflection: f64,
    /// The boundary's angular deflection: half the triangles'.
    angular: f64,
    setups: Vec<Option<Result<Setup<'a>, String>>>,
    selected: Vec<std::cell::OnceCell<Option<MeshEdge<'a>>>>,
    plans: BTreeMap<(usize, usize), Plan>,
    /// Per edge, samples its plan keeps whatever the thinning: one inside each chord a face's
    /// triangle folded against the surface over (see `force_splits`).
    forced: BTreeMap<usize, std::collections::BTreeSet<usize>>,
    /// Edge samples kept once and given up: keeping them made a face's boundary cross.
    given_up: std::collections::BTreeSet<(usize, usize)>,
    /// Per vertex of the part, the first vertex at the same point: two loops touching at a
    /// point each with its own vertex there meet at one mesh vertex.
    alias: Vec<usize>,
}

impl<'a> PartMesher<'a> {
    fn new(part: &'a Part, deflection: f64, angular: f64) -> Result<Self, MeshRefusal> {
        if !(deflection > 0.0 && deflection.is_finite()) {
            return Err(MeshRefusal {
                reason: format!("deflection {deflection} is not a positive length"),
            });
        }
        if !(angular > 0.0 && angular.is_finite()) {
            return Err(MeshRefusal {
                reason: format!("angular deflection {angular} is not a positive angle"),
            });
        }
        Ok(PartMesher {
            part,
            deflection,
            // OpenCascade's BRepMesh, given an angular deflection, divides a full circle into
            // segments spanning about half of it (42 per circle at 0.3 rad, whatever the
            // radius): the boundary is thinned to half the angular deflection, the triangles
            // held to the whole of it.
            angular: 0.5 * angular,
            setups: (0..part.faces.len()).map(|_| None).collect(),
            selected: (0..part.edges.len())
                .map(|_| std::cell::OnceCell::new())
                .collect(),
            plans: BTreeMap::new(),
            forced: BTreeMap::new(),
            given_up: std::collections::BTreeSet::new(),
            alias: vertex_alias(part),
        })
    }

    fn setup(&mut self, face: usize) {
        if self.setups[face].is_none() {
            self.setups[face] = Some(self.make_setup(face));
        }
    }

    fn selected_edge(&self, edge: usize) -> Option<&MeshEdge<'a>> {
        self.selected[edge]
            .get_or_init(|| {
                use crate::brep::TrimCarrier;
                let part = self.part;
                let (carrier, _) = part.measure_trims.get(&edge)?.as_ref()?;
                let incident = &part.edge_faces()[edge];
                // A shared trim must be valid in every receiving chart. A
                // selected curve well off its neighbour would make a folded strip.
                if incident.iter().any(|&f| {
                    !matches!(part.faces[f].surface, Surface::Other { .. })
                        && part
                            .mesh_declared_boundary(f)
                            .is_none_or(|b| !b.edges.contains_key(&edge))
                }) {
                    return None;
                }
                let owners = match carrier {
                    TrimCarrier::Faces(owners) => owners.as_slice(),
                    TrimCarrier::Detached(_) => &[],
                };
                // Prefer sampling on the carrier itself. If its face fell back, another
                // incident face can still provide the same selected spatial curve.
                owners
                    .iter()
                    .chain(incident.iter().filter(|f| !owners.contains(f)))
                    .copied()
                    .find_map(|face| {
                        // Boundary selection needs geometric qualification, not the
                        // successful completion of area and flux integration.
                        let trim = part.mesh_declared_boundary(face)?.edges.get(&edge)?;
                        let samples = trim.mesh_samples(
                            &part.faces[face].surface,
                            &part.edges[edge],
                            self.deflection,
                        )?;
                        samples
                            .points
                            .iter()
                            .flatten()
                            .all(|v| v.is_finite())
                            .then_some(MeshEdge {
                                face,
                                trim,
                                samples,
                            })
                    })
            })
            .as_ref()
    }

    fn use_spatial_edges(&mut self, faces: impl IntoIterator<Item = usize>) -> bool {
        let mut changed = false;
        for face in faces {
            for edge in self.part.face_edges(face) {
                if self.selected_edge(edge).is_some() {
                    self.selected[edge] = std::cell::OnceCell::from(None);
                    changed = true;
                }
            }
        }
        if changed {
            self.setups.iter_mut().for_each(|setup| *setup = None);
            self.plans.clear();
            // Kept samples index the edges' samples, which have changed.
            self.forced.clear();
            self.given_up.clear();
        }
        changed
    }

    fn edge_samples(&self, edge: usize) -> &[V3] {
        self.selected_edge(edge)
            .map_or(&self.part.edges[edge].samples, |e| &e.samples.points)
    }

    /// A closed freeform direction's samples inverted onto the end of the surface's range
    /// though they lie just past it (the inversion stops at the range's end rather than run
    /// across the seam: cgb217 face 29's samples 1057 to 1059 of edge 70 at u = 0, up to
    /// 0.18 mm off their points) are inverted again from the other end, and take those
    /// parameters where they are nearer.
    fn unclamp(
        &self,
        face: usize,
        sheet: &Sheet<'_>,
        li: usize,
        lp: &UvLoop,
        points: &mut [(f64, f64)],
    ) {
        let Some(nurbs) = sheet.surface.chart() else {
            return;
        };
        if sheet.wrap.iter().all(Option::is_none) {
            return;
        }
        let (u0, u1, v0, v1) = nurbs.domain();
        let ends = [(u0, u1), (v0, v1)];
        let edges = &self.part.faces[face].loops[li].edges;
        // Per point, its edge sample and distance from it where it is still off the surface.
        let mut off_at: Vec<Option<(V3, f64)>> = vec![None; points.len()];
        for (k, point) in points.iter_mut().enumerate() {
            let Some((place, sample)) = lp.sources.get(k).copied().flatten() else {
                continue;
            };
            let at_end = |axis: usize, x: f64| {
                sheet.wrap[axis].is_some() && (x <= ends[axis].0 || x >= ends[axis].1)
            };
            let (u, v) = *point;
            if !(at_end(0, u) || at_end(1, v)) {
                continue;
            }
            let Some(&p) = edges
                .get(place)
                .and_then(|&(e, _)| self.edge_samples(e).get(sample))
            else {
                continue;
            };
            let off = |(u, v): (f64, f64)| geom::dist(p, sheet.surface.value(u, v));
            let here = off((u, v));
            if here <= 1e-6 * self.deflection {
                continue;
            }
            // The other end of each closed direction the point sits at, just inside it.
            let across = |axis: usize, x: f64| {
                let (lo, hi) = ends[axis];
                let inside = 1e-6 * (hi - lo);
                if !at_end(axis, x) {
                    x
                } else if x <= lo {
                    hi - inside
                } else {
                    lo + inside
                }
            };
            let hint = (across(0, u), across(1, v));
            let mut here = here;
            if let Some(again) = sheet.surface.parameters(p, Some(hint))
                && off(again) < here
            {
                *point = again;
                here = off(again);
            }
            if here > 1e-6 * self.deflection {
                off_at[k] = Some((p, here));
            }
        }
        // A sample beside a side collapsed to a point can stay off the surface from both ends
        // of the domain (the inversion crawls along the seam towards the point, a tiny cap's
        // rim landing at u = 0 or on the point's line, #643, #644). Each is inverted again from
        // its neighbour's parameters along the loop, forwards and then backwards, so a run of
        // them follows on from the samples either side that landed.
        let n = points.len();
        for forward in [true, false] {
            for step in 0..n {
                let k = if forward { step } else { n - 1 - step };
                let Some((p, here)) = off_at[k] else {
                    continue;
                };
                let j = if forward {
                    k.checked_sub(1)
                } else {
                    (k + 1 < n).then_some(k + 1)
                };
                let Some(j) = j.filter(|&j| off_at[j].is_none()) else {
                    continue;
                };
                if let Some(again) = sheet.surface.parameters(p, Some(points[j])) {
                    let d = geom::dist(p, sheet.surface.value(again.0, again.1));
                    if d < here {
                        points[k] = again;
                        off_at[k] = (d > 1e-6 * self.deflection).then_some((p, d));
                    }
                }
            }
        }
    }

    fn make_setup(&self, face: usize) -> Result<Setup<'a>, String> {
        let part = self.part;
        let f = &part.faces[face];
        if let Surface::Other { kind } = &f.surface {
            return Err(format!("its surface ({kind}) did not resolve"));
        }
        let sheet = Sheet::new(&f.surface);
        let selected = |edge| self.selected_edge(edge);
        let has_selected = f
            .loops
            .iter()
            .flat_map(|lp| &lp.edges)
            .any(|&(e, _)| selected(e).is_some());
        let raw = if has_selected {
            part.mesh_uv_loops(face, &selected)
        } else {
            part.uv_loops(face).map(std::borrow::Cow::Borrowed)
        }
        .ok_or("its boundary has no parameter-space loops")?;
        let mut loops = Vec::with_capacity(raw.len());
        let mut uv = SampleUvs::default();
        let mut winding_u = 0;
        // Plane scaling is constant and never reads this point buffer.
        let needs_scale_points = !matches!(sheet.surface, Surface::Plane { .. });
        let mut box_points: Vec<(f64, f64)> = Vec::with_capacity(if needs_scale_points {
            raw.iter().map(|lp| lp.points.len()).sum()
        } else {
            0
        });
        let unwrap = sheet.period.iter().any(Option::is_some);
        let turns = band_turns(part, face, &raw);
        for (li, lp) in raw.iter().enumerate() {
            let mut points = lp.points.clone();
            self.unclamp(face, &sheet, li, lp, &mut points);
            route_collapsed(&sheet, &mut points);
            // Both nearest calls return their input when neither axis is periodic.
            if unwrap {
                let mut turns = collapsed_turns(&sheet, &points, f.reversed);
                for (t, p) in turns
                    .iter_mut()
                    .zip(pole_line_turns(&sheet, &mut points, f.reversed))
                {
                    *t += p;
                }
                for k in 1..points.len() {
                    let (last, here) = (points[k - 1], points[k]);
                    points[k] = (
                        sheet.nearest(here.0, last.0, 0) + turns[k],
                        sheet.nearest(here.1, last.1, 1),
                    );
                }
            }
            if turns[li] != (0.0, 0.0) {
                for p in &mut points {
                    *p = (p.0 + turns[li].0, p.1 + turns[li].1);
                }
            }
            uv.insert_loop(&f.loops[li].edges, &lp.sources, &points);
            if let (Some(a), Some(b)) = (points.first(), points.last())
                && sheet.period[0].is_some_and(|p| (b.0 - a.0).abs() > 0.5 * p)
            {
                winding_u += 1;
            }
            for (e, sample) in straying(self, face, li, &sheet, lp, &points) {
                uv.remove(e, sample);
            }
            if needs_scale_points {
                box_points.extend(&points);
            }
            loops.push(points);
        }
        // A cone face bounded by one circle runs to its apex, which may have no vertex loop.
        if winding_u == 1
            && let Surface::Cone {
                radius, semi_angle, ..
            } = f.surface
        {
            box_points.push((0.0, -radius / semi_angle.sin()));
        }
        // A B-spline cap's one loop running round u closes along a collapsed side
        // (`triangulate_face`), which the face reaches.
        if winding_u == 1
            && let [points] = loops.as_slice()
            && let Some(v) = collapsed_closing(&sheet, points, f.reversed)
        {
            box_points.push((points[0].0, v));
        }
        // A whole sphere bounded by one vertex loop at a pole reaches the other pole too.
        if let Some(v) = other_pole(f, &loops) {
            box_points.push((0.0, v));
        }
        let scale = parameter_scale(&sheet, &box_points, self.deflection, self.angular)?;
        Ok(Setup {
            sheet,
            raw,
            selected: has_selected,
            loops,
            uv,
            normals: std::cell::RefCell::new(BTreeMap::new()),
            scale,
        })
    }

    fn plan(&mut self, edge: usize, level: usize) {
        if self.plans.contains_key(&(edge, level)) {
            return;
        }
        for &f in &self.part.edge_faces()[edge] {
            self.setup(f);
        }
        let plan = self.make_plan(edge, level);
        self.plans.insert((edge, level), plan);
    }

    /// Edge `edge`'s points at thinning level `level` (see [`BOUNDARY_LEVELS`]).
    fn make_plan(&self, edge: usize, level: usize) -> Plan {
        let part = self.part;
        let geom = &part.edges[edge];
        let samples = self.edge_samples(edge);
        let selected = self.selected_edge(edge);
        let n = samples.len();
        let boundary = BOUNDARY_LEVELS[level] * self.deflection;
        // The faces' views of the samples.
        let mut views: Vec<View<'_, 'a>> = Vec::new();
        for &f in &part.edge_faces()[edge] {
            let Some(Ok(setup)) = &self.setups[f] else {
                continue;
            };
            if views.iter().any(|v| std::ptr::eq(v.0, setup)) {
                continue;
            }
            let uv = setup.uv.edge(edge, n);
            let evaluate = || {
                let surface = setup.sheet.surface;
                if matches!(surface, Surface::Plane { .. }) {
                    return NormalSamples::Constant(surface.normal(0., 0.));
                }
                let mut evaluator = match surface {
                    Surface::Freeform { surface, .. } => {
                        Some(crate::nurbs::SurfaceEvaluation::new(surface))
                    }
                    _ => None,
                };
                let cylinder = matches!(surface, Surface::Cylinder { .. });
                let mut last = None;
                let values = uv
                    .iter()
                    .map(|p| {
                        p.and_then(|(u, v)| {
                            let (u, v) = setup.sheet.wrapped(u, v);
                            if let Some(evaluator) = &mut evaluator {
                                let (_, du, dv) = evaluator.value_and_partials(u, v);
                                return geom::unit(geom::cross(du, dv));
                            }
                            if cylinder
                                && let Some((previous, normal)) = last
                                && previous == u.to_bits()
                            {
                                return normal;
                            }
                            let normal = surface.normal(u, v);
                            if cylinder {
                                last = Some((u.to_bits(), normal));
                            }
                            normal
                        })
                    })
                    .collect();
                NormalSamples::Sampled(values)
            };
            setup
                .normals
                .borrow_mut()
                .entry(edge)
                .or_insert_with(evaluate);
            let normals = std::cell::Ref::map(setup.normals.borrow(), |cache| &cache[&edge]);
            // Only this face generated the shared points at native_uv.
            // Other incident charts keep their actual lift residuals.
            let native_uv = selected
                .filter(|chosen| chosen.face == f)
                .and_then(|chosen| chosen.samples.native_uv.as_deref());
            views.push((setup, uv, normals, native_uv));
        }
        // A sample some face has no parameters for lies within a degree of a pole there, where
        // that face routes its boundary along the pole's line instead: neither face keeps it.
        let skip: Vec<bool> = (0..n)
            .map(|k| views.iter().any(|v| v.1[k].is_none()))
            .collect();
        let on: Vec<OnSurface<'_>> = views
            .iter()
            .map(|(setup, uv, normals, native_uv)| OnSurface {
                native_uv: *native_uv,
                sheet: setup.sheet,
                uv,
                normals,
            })
            .collect();
        let keep: Vec<bool> = match self.forced.get(&edge) {
            Some(forced) => (0..n).map(|k| forced.contains(&k) && !skip[k]).collect(),
            None => Vec::new(),
        };
        let kept = thin(samples, &keep, &skip, &on, boundary, Some(self.angular));
        // The points by place: each kept sample, and divisions where a kept chord is longer
        // than a curved face's spacing across it.
        let mut at: BTreeMap<(usize, u64), V3> = BTreeMap::new();
        let lerp = |s: usize, t: f64| {
            if t == 0.0 {
                samples[s]
            } else {
                geom::add(
                    samples[s],
                    geom::scale(geom::sub(samples[s + 1], samples[s]), t),
                )
            }
        };
        let add = |at: &mut BTreeMap<(usize, u64), V3>, s: usize, t: f64, p: V3| {
            at.entry((s, t.to_bits())).or_insert(p);
        };
        for (w, &i) in kept.iter().enumerate() {
            add(&mut at, i, 0.0, samples[i]);
            let Some(&j) = kept.get(w + 1) else { break };
            let pieces = views
                .iter()
                .filter(|v| !matches!(v.0.sheet.surface, Surface::Plane { .. }))
                .filter_map(|(setup, uv, _, _)| {
                    let (a, b) = (uv[i]?, uv[j]?);
                    let (su, sv) = setup.scale;
                    let length = ((b.0 - a.0) * su).hypot((b.1 - a.1) * sv);
                    Some(length.round().clamp(1.0, 1e4) as usize)
                })
                .max()
                .unwrap_or(1);
            // Across a pole's window a face's parameters say nothing of the spacing, and the
            // samples there are skipped: no division. A face routes its boundary there through
            // the pole itself, so where the edge runs through a pole (to the deflection) the
            // pole is the edge's point too.
            if skip[i + 1..j].iter().any(|&s| s) {
                // A face whose pole is the part's vertex there (see `Poles::new`) routes its
                // boundary through that vertex, not a point of this edge's own.
                let pole = part.edge_faces()[edge]
                    .iter()
                    .filter_map(|&f| match &self.setups[f] {
                        Some(Ok(setup)) => Some((f, setup.sheet)),
                        _ => None,
                    })
                    .filter_map(|(f, sheet)| {
                        // The face's pole the skipped samples lie by: at a deflection as large
                        // as a small sphere, its other pole is within the deflection of them
                        // too, and taking it put the edge's point across the sphere (#684).
                        let (k, d, p) = singular_points(&sheet)
                            .into_iter()
                            .filter_map(|(_, p)| {
                                (i + 1..j)
                                    .map(|k| (k, geom::dist(samples[k], p), p))
                                    .min_by(|a, b| a.1.total_cmp(&b.1))
                            })
                            .min_by(|a, b| a.1.total_cmp(&b.1))?;
                        pole_vertex(part, f, sheet.surface, &self.alias, self.deflection, p)
                            .is_none()
                            .then_some((k, d, p))
                    })
                    .filter_map(|(k, d, p)| {
                        // Not a pole at the chord's ends.
                        let apart = |q: V3| geom::dist(q, p) > 1e-3 * self.deflection;
                        (d <= boundary && apart(samples[i]) && apart(samples[j])).then_some((k, p))
                    })
                    .next();
                if let Some((k, p)) = pole {
                    add(&mut at, k.min(j - 1), 0.5, p);
                }
                // The samples either side of the window, which every face has parameters for,
                // are kept: the chord into the pole is then the window's width. Left as one
                // chord from farther out, the face filled the gap between it and the surface
                // with fins standing on the side, each folded against the surface (#635).
                let mut window = (i + 1..j).filter(|&k| skip[k]);
                // Only where the edge runs through a sphere's pole (to the chord tolerance) and
                // the window (a degree, see `Surface::singular_v`) is wider than that tolerance.
                // Kept also where the edge passes beside the pole inside the window, or by a
                // horn torus's apex, the samples refused faces or folded others that had meshed
                // clean; on a sphere within a few deflections across, the sample kept beside the
                // pole turned triangles of its fan inside out (cgb202 faces 596, 600 and 1111).
                let through = views
                    .iter()
                    .any(|(setup, _, _, _)| match *setup.sheet.surface {
                        Surface::Sphere { radius, .. } => {
                            boundary < 0.02 * radius
                                && singular_points(&setup.sheet).iter().any(|&(_, p)| {
                                    (i..=j).any(|k| geom::dist(samples[k], p) <= boundary)
                                })
                        }
                        _ => false,
                    });
                if through
                    && let (Some(first), Some(last)) = (window.clone().next(), window.next_back())
                {
                    if first - 1 > i {
                        add(&mut at, first - 1, 0.0, samples[first - 1]);
                    }
                    if last + 1 < j {
                        add(&mut at, last + 1, 0.0, samples[last + 1]);
                    }
                }
                continue;
            }
            if pieces <= 1 {
                continue;
            }
            if j - i >= pieces {
                // Enough samples between: keep evenly spaced ones.
                for m in 1..pieces {
                    let k = i + (m * (j - i) + pieces / 2) / pieces;
                    if k > i && k < j {
                        add(&mut at, k, 0.0, samples[k]);
                    }
                }
            } else {
                // Each sample between, and each segment divided evenly along its chord (exact
                // on a line; within the samples' chord tolerance of a curve).
                let per = pieces.div_ceil(j - i);
                for s in i..j {
                    add(&mut at, s, 0.0, lerp(s, 0.0));
                    for m in 1..per {
                        let t = m as f64 / per as f64;
                        add(&mut at, s, t, lerp(s, t));
                    }
                }
            }
        }
        if let Some(e) = self.selected_edge(edge) {
            // A knot just inside an endpoint can yield a second mesh key at
            // the same vertex. Remove only the unresolved run at either end.
            let surface = &part.faces[e.face].surface;
            let (a, b) = e.trim.interval;
            let (start, end) = (e.trim.point(surface, a), e.trim.point(surface, b));
            let resolution = (1e-6 * boundary).min(geom::COORD_FLOOR);
            let distinct = |p, vertex, curve_end| {
                geom::dist(p, vertex) > resolution || geom::dist(p, curve_end) > resolution
            };
            let first = at.iter().find(|(_, p)| distinct(**p, geom.start, start));
            let last = at.iter().rev().find(|(_, p)| distinct(**p, geom.end, end));
            if let (Some((&first, _)), Some((&last, _))) = (first, last)
                && first <= last
            {
                at.retain(|&key, _| {
                    key == (0, 0) || key == (n - 1, 0) || (first..=last).contains(&key)
                });
            }
        }
        let mut plan = Plan {
            points: Vec::with_capacity(at.len()),
            at_sample: vec![None; n],
            between: vec![Vec::new(); n.saturating_sub(1)],
        };
        for ((s, t), p) in at {
            let (index, t) = (plan.points.len(), f64::from_bits(t));
            plan.points.push(p);
            if t == 0.0 {
                plan.at_sample[s] = Some(index);
            } else {
                plan.between[s].push((index, t));
            }
        }
        plan
    }

    /// The face meshed, each edge `e` at thinning level `level(e)`.
    fn face(&mut self, face: usize, level: &dyn Fn(usize) -> usize) -> Meshed {
        FACE_MESHINGS.with(|n| n.set(n.get() + 1));
        let part = self.part;
        let edges = part.face_edges(face);
        self.setup(face);
        for &e in &edges {
            self.plan(e, level(e));
        }
        let setup = match &self.setups[face] {
            Some(Ok(s)) => s,
            Some(Err(why)) => return Err(why.clone()),
            None => return Err("the face was not set up".into()),
        };
        let plans: BTreeMap<usize, &Plan> = edges
            .iter()
            .map(|&e| (e, &self.plans[&(e, level(e))]))
            .collect();
        let (mesh, sides, chords) = triangulate_face(
            part,
            face,
            setup,
            &plans,
            &self.alias,
            self.deflection,
            self.angular,
        )?;
        let splits = sides
            .into_iter()
            .filter_map(|side| split_sample(part, &self.alias, &plans, &edges, side))
            .collect();
        Ok((mesh, splits, chords))
    }
}

/// Per loop, the whole turns that put a seamless torus band's loops on the face's side of its
/// outer loop (`Part::loop_placement`): a band can cover more than half a turn, so the nearest
/// turn may enclose the complementary band. Zero for every other face.
fn band_turns(part: &Part, face: usize, raw: &[UvLoop]) -> Vec<(f64, f64)> {
    let none = vec![(0.0, 0.0); raw.len()];
    if part.faces[face].surface.periodic() != (true, true)
        || !raw.iter().any(|lp| lp.winds_u || lp.winds_v)
    {
        return none;
    }
    let (Some((outer, shifts)), Some(base)) = (part.loop_placement(face), part.uv_loops(face))
    else {
        return none;
    };
    if base.len() != raw.len() || outer >= raw.len() {
        return none;
    }
    let centre = |points: &[(f64, f64)]| {
        let b = points.iter().fold(
            [
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
            ],
            |b, &(u, v)| [b[0].min(u), b[1].max(u), b[2].min(v), b[3].max(v)],
        );
        (0.5 * (b[0] + b[1]), 0.5 * (b[2] + b[3]))
    };
    let (mesh_outer, base_outer) = (centre(&raw[outer].points), centre(&base[outer].points));
    (0..raw.len())
        .map(|i| {
            let (have, placed) = (centre(&raw[i].points), centre(&base[i].points));
            let turn = |axis: usize| {
                let pick = |p: (f64, f64)| if axis == 0 { p.0 } else { p.1 };
                let want = pick(placed) + pick(shifts[i]) - pick(base_outer) - pick(shifts[outer]);
                let have = pick(have) - pick(mesh_outer);
                let k = ((want - have) / TAU).round();
                if k.is_finite() { k * TAU } else { 0.0 }
            };
            (turn(0), turn(1))
        })
        .collect()
}

/// The samples (edge, index) of a loop that stray past a parameter line its boundary follows,
/// within the deflection of it, where they meet it: neither face of their edge keeps them (see
/// [`PartMesher::make_plan`]), so the loop is a simple polygon.
///
/// An edge of the loop all of whose points share one parameter value (a torus face's side
/// along v = π/2) is a line the face lies on one side of. An edge meeting it at a vertex
/// tangentially may run along beyond the line, off the face, within the file's tolerance
/// before it leaves on the face's side (cgb207 face 50's edge 63 reaches v = 1.5719 near
/// vertex 48, 0.1 µm off the torus's top circle), and its samples there cross the line's.
/// Walking each neighbouring edge from the shared vertex, the samples within the deflection of
/// the line (in space) up to the first one clearly off it are the meeting; those of them beside
/// the line (within its span in the other parameter, where they can cross it) on its far side
/// from that one are the strays. Dropped, the edge's chord from the vertex stands for them:
/// they lie within the deflection of the line, and of the face. A stray farther off is kept,
/// and the face is then refused if its boundary crosses.
fn straying(
    mesher: &PartMesher<'_>,
    face: usize,
    li: usize,
    sheet: &Sheet<'_>,
    lp: &UvLoop,
    points: &[(f64, f64)],
) -> Vec<(usize, usize)> {
    let f = &mesher.part.faces[face];
    let edges = &f.loops[li].edges;
    let n = edges.len();
    // Per edge of the loop, its points' indices in loop order.
    let mut at: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (k, source) in lp.sources.iter().enumerate() {
        if let Some((place, _)) = source {
            at[*place].push(k);
        }
    }
    // How many times the face's loops use each edge, counted once rather than per stray.
    let mut used: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
    for &(g, _) in f.loops.iter().flat_map(|l| &l.edges) {
        *used.entry(g).or_insert(0) += 1;
    }
    let uses = |e: usize| used.get(&e).copied().unwrap_or(0);
    let mut out = Vec::new();
    for line in 0..n {
        let ks = &at[line];
        if ks.len() < 2 {
            continue;
        }
        for axis in 0..2 {
            let pick = |p: (f64, f64)| if axis == 0 { p.0 } else { p.1 };
            let c = pick(points[ks[0]]);
            let tiny = 1e-9 * (1.0 + c.abs());
            if ks.iter().any(|&k| (pick(points[k]) - c).abs() > tiny) {
                continue;
            }
            // The line's span in the other parameter: only a stray beside it can cross it.
            let across = |p: (f64, f64)| if axis == 0 { p.1 } else { p.0 };
            let (lo, hi) = ks
                .iter()
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &k| {
                    (lo.min(across(points[k])), hi.max(across(points[k])))
                });
            // The edge before the line, walked back from its end, and the edge after it,
            // walked on from its start.
            for (neighbour, reverse) in [((line + n - 1) % n, true), ((line + 1) % n, false)] {
                let walk = &at[neighbour];
                let mut meeting: Vec<(usize, f64)> = Vec::new();
                let mut inside = None;
                for step in 0..walk.len() {
                    let k = walk[if reverse { walk.len() - 1 - step } else { step }];
                    let p = points[k];
                    let d = pick(p) - c;
                    let on = if axis == 0 { (c, p.1) } else { (p.0, c) };
                    let Some((place, sample)) = lp.sources[k] else {
                        break;
                    };
                    let e = edges[place].0;
                    let off = geom::dist(sheet.value(on.0, on.1), mesher.edge_samples(e)[sample]);
                    if off > mesher.deflection {
                        inside = Some(d.signum());
                        break;
                    }
                    if d.abs() > tiny && across(p) > lo && across(p) < hi {
                        meeting.push((k, d));
                    }
                }
                let Some(side) = inside else { continue };
                for (k, d) in meeting {
                    // Only sourced samples meet the edge (above).
                    let Some((place, sample)) = lp.sources[k] else {
                        continue;
                    };
                    let e = edges[place].0;
                    if d.signum() != side && uses(e) == 1 {
                        out.push((e, sample));
                    }
                }
            }
        }
    }
    out
}

/// Per vertex of the part, the least-numbered vertex at exactly the same point.
fn vertex_alias(part: &Part) -> Vec<usize> {
    let mut at: Vec<(usize, V3)> = Vec::new();
    for edge in &part.edges {
        at.push((edge.vertices.0, edge.start));
        at.push((edge.vertices.1, edge.end));
    }
    let count = at.iter().map(|v| v.0 + 1).max().unwrap_or(0);
    let mut first: BTreeMap<[u64; 3], usize> = BTreeMap::new();
    let mut alias: Vec<usize> = (0..count).collect();
    at.sort_by_key(|v| v.0);
    for (v, p) in at {
        let id = *first.entry(p.map(f64::to_bits)).or_insert(v);
        alias[v] = alias[v].min(id);
    }
    alias
}

/// The face's polygons from its loops and its edges' plans, triangulated.
fn triangulate_face(
    part: &Part,
    face: usize,
    setup: &Setup<'_>,
    plans: &BTreeMap<usize, &Plan>,
    alias: &[usize],
    deflection: f64,
    angular: f64,
) -> Result<(FaceMesh, Vec<[BoundaryPoint; 2]>, Chords), String> {
    let f = &part.faces[face];
    let sheet = setup.sheet;
    let surface = sheet.surface;
    let period = sheet.period;
    let raw = &setup.raw;
    let poles = Poles::new(part, face, &sheet, plans, alias, deflection);
    let collapsed = crate::mass::collapsed_ends(surface);
    // Whether the straight side from *a* to *c* in parameter space would jump across the
    // surface, as the polygon's sides are judged below.
    let strays = |a: &BNode, c: &BNode| {
        let mid = sheet.value(0.5 * (a.uv.0 + c.uv.0), 0.5 * (a.uv.1 + c.uv.1));
        let gap = [a, c]
            .map(|n| geom::dist(n.point, sheet.value(n.uv.0, n.uv.1)))
            .into_iter()
            .fold(0.0, f64::max);
        segment_distance(mid, a.point, c.point) > 4.0 * deflection + gap
    };

    // Each loop as polygon points, sorted into closed loops and loops that run once round.
    let mut closed: Vec<Vec<BNode>> = Vec::new();
    let mut winding_u: Vec<Vec<BNode>> = Vec::new();
    let mut winding_v: Vec<Vec<BNode>> = Vec::new();
    let pole_lines = pole_lines(&sheet);
    let on_line = |n: &BNode, v: f64| (sheet.nearest(n.uv.1, v, 1) - v).abs() <= 1e-9;
    // Two points at one place along a side collapsed to a point, or along a pole line of a
    // surface closed both ways (an interior one too, `pole_line_turns`).
    let along = |a: &BNode, b: &BNode| {
        along_collapsed(&collapsed, a, b)
            || (a.uv.0 != b.uv.0 && pole_lines.iter().any(|&v| on_line(a, v) && on_line(b, v)))
    };
    for (li, lp) in raw.iter().enumerate() {
        let points = &setup.loops[li];
        if points.len() < 2 {
            // A vertex loop on a surface with no periodic direction: a single point, no
            // boundary to triangulate against.
            continue;
        }
        let nodes = loop_nodes(
            part,
            face,
            li,
            &lp.sources,
            &lp.points,
            points,
            plans,
            alias,
            &poles,
        );
        // A surface covering itself twice (a whole profile revolved, symmetric about its axis:
        // each point on both sides of a pole line, half a turn apart) has two sheets of opposite
        // normals, so the face's side round a pole, the left of its loop seen from su × sv, is
        // the face on one sheet and its complement on the other. The file's parameter curves name
        // the sheet; with none of them accepted, inverted from its edges' points alone the loop lands on either, and a 90°
        // spheroid meshed its 270° complement (#689). Without them the side is not decided.
        if !setup.selected
            && nodes
                .iter()
                .any(|n| pole_lines.iter().any(|&v| on_line(n, v)))
            && doubly_covered(&sheet, &pole_lines)
        {
            return Err(
                "its surface covers itself twice and its boundary has no usable \
                 parameter curves, so the side of its pole it lies on is not decided"
                    .into(),
            );
        }
        let nodes = route_pole_nodes(
            nodes,
            &|n| pole_lines.iter().any(|&v| on_line(n, v)),
            &|a, b| period[0].is_some_and(|p| (b - a).abs() > 0.5 * p),
        );
        let (first, last) = (nodes[0], nodes[nodes.len() - 1]);
        let (du, dv) = (last.uv.0 - first.uv.0, last.uv.1 - first.uv.1);
        // Runs once round a periodic direction: ends about a period from where it began.
        let round = |d: f64, axis: usize| period[axis].is_some_and(|p| d.abs() > 0.5 * p);
        // A loop on a surface closed both ways that starts and ends at one vertex on a pole line
        // (`pole_line_turns`) closes along that line, however far round: it does not wind.
        let pole_closed = period[1].is_some()
            && first.key.is_some()
            && first.key == last.key
            && pole_lines
                .iter()
                .any(|&v| on_line(&first, v) && on_line(&last, v));
        if round(du, 0) && !round(dv, 1) && !pole_closed {
            if raw.len() == 1
                && let Some(v) = collapsed_closing(&sheet, points, f.reversed)
            {
                // A B-spline cap's one loop running once round u is closed along the side
                // collapsed to its point, as a sphere's is through its pole (#633). The run ends
                // at the first point's u exactly: `a + (b - a)` can round off a u of 1e-31 there,
                // leaving a spike from that u to 0 that turns the polygon inside out at the
                // corner, and the cap a hole there (#647).
                let mut nodes = nodes;
                let (a, b) = (last.uv.0, first.uv.0);
                nodes.extend((0..=64).map(|i| {
                    let u = if i == 64 {
                        b
                    } else {
                        a + (b - a) * i as f64 / 64.0
                    };
                    poles.node((u, v))
                }));
                closed.push(nodes);
                continue;
            }
            winding_u.push(nodes);
        } else if round(dv, 1) && !round(du, 0) {
            winding_v.push(nodes);
        } else {
            if (round(du, 0) && !pole_closed) || round(dv, 1) {
                return Err("a boundary loop runs round both directions".into());
            }
            let mut nodes = nodes;
            if !(first.key.is_some() && first.key == last.key) {
                let gap = geom::dist(first.point, last.point);
                if gap > deflection {
                    return Err(format!(
                        "a boundary loop does not close in parameter space (gap {gap:.3e} mm)"
                    ));
                }
            }
            // The last point is the first again, unless the loop starts and ends at a vertex on
            // a collapsed side, reached and left at two places along it, and the side from the
            // point before to the first would jump across the face, or the two are more than half
            // a turn apart round a pole line (`pole_line_turns`).
            let n = nodes.len();
            let wide = period[0].is_some_and(|p| (last.uv.0 - first.uv.0).abs() > 0.5 * p);
            if !(n > 2 && along(&first, &last) && (strays(&nodes[n - 2], &first) || wide)) {
                nodes.pop();
            }
            if nodes.len() < 3 {
                return Err("a boundary loop has fewer than three points".into());
            }
            closed.push(nodes);
        }
    }
    // A cone face bounded by one circle runs to its apex, which may have no vertex loop.
    if winding_u.len() == 1
        && winding_v.is_empty()
        && let Surface::Cone {
            radius, semi_angle, ..
        } = *surface
    {
        let v = -radius / semi_angle.sin();
        winding_u.push(
            (0..=64)
                .map(|i| poles.node((TAU * i as f64 / 64.0, v)))
                .collect(),
        );
    }
    // A whole sphere bounded by one vertex loop at a pole: the strip between that pole's line
    // and the other's (#636), as a sphere with a vertex loop at each pole is.
    if winding_u.len() == 1
        && winding_v.is_empty()
        && closed.is_empty()
        && let Some(v) = other_pole(f, &setup.loops)
    {
        winding_u.push(
            (0..=64)
                .map(|i| poles.node((TAU * i as f64 / 64.0, v)))
                .collect(),
        );
    }

    // Each hole stretch along a pole line opened into the outer polygon: the hole's points
    // before and after it, and the pole.
    let mut pole_runs: Vec<[BNode; 3]> = Vec::new();
    let mut polygons = match (winding_u.len(), winding_v.len()) {
        (0, 0) => {
            let polygons = outer_and_holes(closed, period)?;
            // A hole running along a pole line its outer loop also runs along shares that
            // stretch with it (a post's foot passing within a degree of a seam-only ball's
            // pole, its boundary routed through the pole, #623, #637): the hole opens into the
            // outer polygon there. Any other hole on such a line is no polygon with holes.
            let polygons = merge_pole_holes(surface, polygons, &mut pole_runs);
            let pole = |n: &BNode| surface.singular_v(n.uv.1);
            if polygons[1..]
                .iter()
                .flatten()
                .filter_map(pole)
                .any(|v| polygons[0].iter().filter_map(pole).any(|w| w == v))
            {
                return Err("an inner loop runs along a pole line of its outer loop".into());
            }
            polygons
        }
        (2, 0) => strip(
            &sheet,
            setup.scale,
            winding_u,
            closed,
            deflection,
            angular,
            false,
        )?,
        (0, 2) => strip(
            &sheet,
            setup.scale,
            winding_v,
            closed,
            deflection,
            angular,
            true,
        )?,
        (u, v) => {
            return Err(format!(
                "{u} loop(s) run round u and {v} round v: no single cut makes it a polygon"
            ));
        }
    };
    // Points sampled on sides along parameter lines, each one vertex wherever it recurs.
    let mut side_points: Vec<V3> = Vec::new();
    // A B-spline surface's parameter spans, each its period where it closes.
    let spans = match surface.chart() {
        Some(nurbs) => {
            let (u0, u1, v0, v1) = nurbs.domain();
            Some((
                [period[0].unwrap_or(u1 - u0), period[1].unwrap_or(v1 - v0)],
                (u0, u1, v0, v1),
            ))
        }
        _ => None,
    };
    for polygon in &mut polygons {
        // A vertex's two uses along a collapsed side are one point but where the side left
        // would jump across the face (#634), or they are a whole turn apart round it (#632):
        // elsewhere, as before, the second is dropped.
        let n = polygon.len();
        let turn =
            |a: &BNode, b: &BNode| period[0].is_some_and(|p| (b.uv.0 - a.uv.0).abs() > 0.5 * p);
        for i in 0..n {
            let (a, b, c) = (polygon[i], polygon[(i + 1) % n], polygon[(i + 2) % n]);
            if n > 3
                && matches!(a.key, Some(Key::Shared(_)))
                && a.key == b.key
                && along(&a, &b)
                && !turn(&a, &b)
                && !strays(&a, &c)
            {
                polygon[(i + 1) % n].uv = a.uv;
            }
        }
        dedup_consecutive(polygon, &along);
        if polygon.len() < 3 {
            return Err("a boundary polygon collapses to fewer than three points".into());
        }
        // Each side, a straight line in parameter space, must lie along the boundary in space.
        // A side along a parameter line that strays from its chord is a line of the parameter
        // region itself (haecceity closes a loop round a sphere along its pole's line and the
        // meridian to it, with no samples between): it is sampled like an edge. Any other side
        // that strays jumps across the surface (a seam of a closed surface the loop's
        // parameters were not unwrapped across): no triangulation of that polygon is the face.
        let mut sampled = Vec::with_capacity(polygon.len());
        for i in 0..polygon.len() {
            let (a, b) = (polygon[i], polygon[(i + 1) % polygon.len()]);
            sampled.push(a);
            if let Some((spans, domain)) = spans
                && a.key.is_some()
                && a.key == b.key
                && let Some(Key::Shared(point)) = a.key
                && along(&a, &b)
                && let axis = usize::from(a.uv.0 == b.uv.0)
                && let length = if axis == 0 {
                    (b.uv.0 - a.uv.0).abs()
                } else {
                    (b.uv.1 - a.uv.1).abs()
                }
                && (length < 0.99 * spans[axis] || {
                    // A whole turn round the point: only an apex, where the normal's limit
                    // turns along the side (a smooth pole meshes best from its one point).
                    let normal = |t: f64| {
                        let at = (
                            a.uv.0 + t * (b.uv.0 - a.uv.0),
                            a.uv.1 + t * (b.uv.1 - a.uv.1),
                        );
                        let at = sheet.wrapped(at.0, at.1);
                        let at = inside_collapsed(&collapsed, domain, at).unwrap_or(at);
                        surface.normal(at.0, at.1)
                    };
                    [0.25, 0.5, 0.75]
                        .iter()
                        .any(|&t| match (normal(0.0), normal(t)) {
                            (Some(x), Some(y)) => geom::dot(x, y) < angular.cos(),
                            _ => true,
                        })
                })
            {
                // A side along a side collapsed to a point, between two uses of the vertex
                // there (#632, #634), short of a whole turn or round an apex: divided as a
                // pole's line is (64 points a turn, see `periodic_line`), so the triangles
                // fanning from the point each meet it near their own place along it, every
                // division that one vertex.
                let m = (64.0 * length / spans[axis]).ceil().min(1024.0) as usize;
                for k in 1..m {
                    let t = k as f64 / m as f64;
                    sampled.push(BNode {
                        uv: (
                            a.uv.0 + t * (b.uv.0 - a.uv.0),
                            a.uv.1 + t * (b.uv.1 - a.uv.1),
                        ),
                        point: a.point,
                        key: Some(Key::Pole(u8::MAX, Some(point))),
                    });
                }
                continue;
            }
            let middle = (0.5 * (a.uv.0 + b.uv.0), 0.5 * (a.uv.1 + b.uv.1));
            let mid = sheet.value(middle.0, middle.1);
            let off = segment_distance(mid, a.point, b.point);
            // A side between two points of one edge is that edge's chord, thinned to the
            // deflection at its samples (the exact curve may stray a hair further between them):
            // both faces of the edge keep it. So is a side from a pole at the part's vertex to
            // the next point of an edge ending there (a quarter sphere's meridian edge from its
            // pole): divided here alone, the face beside it kept the chord and the mesh was open
            // there (#686).
            let on_edge = match (a.key, b.key) {
                (Some(Key::Shared(_)), Some(Key::Shared(_))) => true,
                (Some(Key::Pole(_, Some(p))), Some(Key::Shared(q)))
                | (Some(Key::Shared(q)), Some(Key::Pole(_, Some(p)))) => {
                    edge_chord(part, alias, plans, p, q)
                }
                _ => false,
            };
            let scale = 1.0 + a.uv.0.abs().max(a.uv.1.abs());
            let iso =
                (a.uv.0 - b.uv.0).abs() <= 1e-9 * scale || (a.uv.1 - b.uv.1).abs() <= 1e-9 * scale;
            // A sphere's side along a parameter line is sampled to the angular deflection too,
            // as an edge is. A meridian closing a hemisphere through its pole sags less than a
            // coarse deflection: left one chord, refinement crowded points against it, each
            // triangle there a fin in the meridian's plane over the arc's segment, on both sides
            // of the seam (NIST stc_06's hemisphere 8.6% over at 0.01 of the diagonal, #679).
            let turns = matches!(surface, Surface::Sphere { .. })
                && iso
                && !on_edge
                && off <= deflection
                && [a.uv, middle, b.uv]
                    .map(|(u, v)| sheet.normal(u, v))
                    .windows(2)
                    .any(|w| match (w[0], w[1]) {
                        (Some(x), Some(y)) => geom::dot(x, y) < angular.cos(),
                        _ => false,
                    });
            if off <= deflection && !turns {
                continue;
            }
            // How far the side's ends stand off the surface at their parameters (an edge's gap
            // to the face): the side's image strays from its chord by that much more.
            let gap = [a, b]
                .map(|n| geom::dist(n.point, sheet.value(n.uv.0, n.uv.1)))
                .into_iter()
                .fold(0.0, f64::max);
            let (a, b) = (a.uv, b.uv);
            if iso && !on_edge {
                // Sampled from its lower end, so a meridian the polygon runs up on one side and
                // down on the other (a loop closed round a sphere through its pole) is sampled
                // alike both ways, and its points are one vertex each.
                let rising = (a.1, a.0) <= (b.1, b.0);
                let mut points = if rising {
                    straight_side(&sheet, None, a, b, deflection, angular)
                } else {
                    straight_side(&sheet, None, b, a, deflection, angular)
                };
                if !rising {
                    points.reverse();
                }
                for uv in points {
                    let mut node = poles.node(uv);
                    if node.key.is_none() {
                        let id = match side_points
                            .iter()
                            .position(|&p| geom::dist(p, node.point) <= 1e-6 * deflection)
                        {
                            Some(id) => id,
                            None => {
                                side_points.push(node.point);
                                side_points.len() - 1
                            }
                        };
                        node.point = side_points[id];
                        node.key = Some(Key::Side(id));
                    }
                    sampled.push(node);
                }
            } else if !iso && off > 4.0 * deflection + gap {
                return Err(format!(
                    "a boundary side jumps across the surface in parameter space ({a:?} to {b:?})"
                ));
            }
        }
        *polygon = sampled;
    }

    let refine = !matches!(surface, Surface::Plane { .. });
    let sphere = setup
        .selected
        .then(|| SphereChart::new(part, face, &polygons))
        .flatten();
    let cone = ConeChart::new(part, face, &polygons);
    let mut mesher =
        Mesher::new(sheet, setup.scale, &polygons, deflection, sphere, cone).or_else(|why| {
            if sphere.is_some() || cone.is_some() {
                Mesher::new(sheet, setup.scale, &polygons, deflection, None, None)
            } else {
                Err(why)
            }
        })?;
    let converged = if refine {
        match mesher.refine(deflection, 2.0 * angular) {
            Refined::Converged => true,
            Refined::Short => false,
            Refined::Far => return Err(TOO_FINE.into()),
        }
    } else {
        true
    };
    let (mut mesh, mut sides, mut chords) = mesher.finish(f.reversed, deflection);
    for run in &pole_runs {
        close_pole_run(part, face, plans, alias, run, &mut mesh)
            .map_err(|why| format!("a hole's stretch along a pole line cannot be closed: {why}"))?;
    }
    mesh.converged = converged;
    if !converged {
        let (folded, kept) = chords.judged(&mesh);
        // The exact area is integrated only for a face that did not converge (few do).
        if folded > FOLDED_SHARE * (kept + folded)
            || part
                .net_face_terms(face)
                .is_some_and(|[exact, ..]| exact > 0.0 && kept > (1.0 + OVER_COVER) * exact)
        {
            return Err(FOLDS_OVER.into());
        }
    }
    // A face refinement stopped short of the deflections folds where it stopped, not on its
    // boundary chords: dividing them does not help, and each try meshes the face again.
    if !converged {
        sides.clear();
    }
    chords.folded &= converged;
    Ok((mesh, sides, chords))
}

/// The holes of `polygons` (outer first) that run along a pole line in one stretch where the
/// outer polygon runs the other way along it, each opened into the outer polygon: the outer
/// polygon to where the stretch begins, round the hole's other sides, and on from where the
/// stretch ends (the stretch both ran along, one point in space, dropped). Each such stretch's
/// points before and after it and its pole are added to `runs`. Other holes are left.
fn merge_pole_holes(
    surface: &Surface,
    mut polygons: Vec<Vec<BNode>>,
    runs: &mut Vec<[BNode; 3]>,
) -> Vec<Vec<BNode>> {
    let mut h = 1;
    while h < polygons.len() {
        match merged_pole_hole(surface, &polygons[0], &polygons[h]) {
            Some((outer, run)) => {
                polygons[0] = outer;
                polygons.remove(h);
                runs.push(run);
            }
            None => h += 1,
        }
    }
    polygons
}

/// `outer` with `hole` opened into it along their shared pole-line stretch, if they have one
/// (see `merge_pole_holes`), and the hole's points before and after the stretch and its pole.
fn merged_pole_hole(
    surface: &Surface,
    outer: &[BNode],
    hole: &[BNode],
) -> Option<(Vec<BNode>, [BNode; 3])> {
    let (n, m) = (hole.len(), outer.len());
    let line = hole
        .iter()
        .find(|p| matches!(p.key, Some(Key::Pole(..))))
        .and_then(|p| surface.singular_v(p.uv.1))?;
    let on = |p: &BNode| {
        matches!(p.key, Some(Key::Pole(..))) && (p.uv.1 - line).abs() <= 1e-6 * (1.0 + line.abs())
    };
    // The hole's one stretch along the line, from `start` to `end` (cyclically), and its
    // points before and after it.
    let starts: Vec<usize> = (0..n)
        .filter(|&i| on(&hole[i]) && !on(&hole[(i + n - 1) % n]))
        .collect();
    let [start] = starts[..] else {
        return None;
    };
    let mut end = start;
    while on(&hole[(end + 1) % n]) {
        end = (end + 1) % n;
    }
    let (before, after) = (hole[(start + n - 1) % n], hole[(end + 1) % n]);
    let (ua, ub) = (hole[start].uv.0, hole[end].uv.0);
    let sense = (ub - ua).signum();
    if sense == 0.0 {
        return None;
    }
    // Along the outer polygon, against the hole's sense: the last point on the line at or
    // beyond `ub` before it passes `ub`, then on along the line, the first point past `ua`.
    let past = |i: usize, u: f64| (outer[i].uv.0 - u) * sense;
    let j = (0..m).find(|&i| {
        let k = (i + 1) % m;
        on(&outer[i]) && on(&outer[k]) && past(i, ub) >= 0.0 && past(k, ub) < 0.0
    })?;
    let mut k = (j + 1) % m;
    while past(k, ua) > 0.0 {
        let next = (k + 1) % m;
        if !on(&outer[next]) || past(next, ub) >= past(k, ub) || next == j {
            return None;
        }
        k = next;
    }
    let mut merged = Vec::with_capacity(m + n);
    merged.extend((0..m).map(|i| outer[(k + i) % m]).take((j + m - k) % m + 1));
    let first = merged.len();
    merged.extend(
        (0..n)
            .map(|i| hole[(end + i) % n])
            .take((start + n - end) % n + 1),
    );
    // The stretch is reached and left along the meridians of the hole's points before and after
    // it, where that keeps the line's order: any u on the line is the pole, and a side slanting
    // into it in (u, v) spirals in space, folding where the face beside it is narrow.
    let last = merged.len() - 1;
    let within = |u: f64, from: f64, to: f64| (u - from) * sense >= 0.0 && (to - u) * sense > 0.0;
    if within(before.uv.0, outer[k].uv.0, hole[(start + 1) % n].uv.0) {
        merged[last].uv.0 = before.uv.0;
    }
    if within(-after.uv.0, -outer[j].uv.0, -hole[(end + n - 1) % n].uv.0) {
        merged[first].uv.0 = after.uv.0;
    }
    Some((merged, [before, hole[start], after]))
}

/// Closes the gap a hole's stretch along a pole line leaves (see `merge_pole_holes`): the
/// face's boundary there runs from the point before the stretch to the pole and on to the point
/// after it, where the faces beside it keep the loop's own chords between those points (an
/// edge passing within a degree of the pole is routed through it, see `Surface::singular_v`).
/// A fan from the pole over those chords joins them. Where it cannot (each of its triangles
/// must face as the surface does there), the reason is returned and the face is refused: its
/// mesh would be open, or cover part of the hole.
fn close_pole_run(
    part: &Part,
    face: usize,
    plans: &BTreeMap<usize, &Plan>,
    alias: &[usize],
    [before, pole, after]: &[BNode; 3],
    mesh: &mut FaceMesh,
) -> Result<(), &'static str> {
    let (Some(Key::Shared(a)), Some(Key::Pole(_, Some(p))), Some(Key::Shared(b))) =
        (before.key, pole.key, after.key)
    else {
        return Err("no edge points or vertex beside the pole");
    };
    if a == b {
        // The routing left only one point of the loop off the pole: the stretch runs from it
        // round to it, and the face's polygon covers the hole.
        return Err("all of the hole but one point lies within a degree of the pole");
    }
    let find = |q: BoundaryPoint| mesh.boundary.iter().position(|&x| x == Some(q));
    let (Some(ia), Some(ip), Some(ib)) = (find(a), find(p), find(b)) else {
        return Err("its points beside the pole are not in its mesh");
    };
    // The loop's chords from `a` to `b`: its edges' plan points in loop order, the way round
    // whose points between them the stretch left out (none of them in the face's mesh).
    let Some(chain) = part.faces[face].loops.iter().find_map(|lp| {
        let mut points: Vec<(BoundaryPoint, V3)> = Vec::new();
        for &(e, forward) in &lp.edges {
            let plan = plans.get(&e)?;
            let mut edge: Vec<(BoundaryPoint, V3)> = (0..plan.points.len())
                .map(|i| (boundary_point(part, alias, e, i, plan), plan.points[i]))
                .collect();
            if !forward {
                edge.reverse();
            }
            for q in edge {
                if points.last().is_none_or(|l| l.0 != q.0) {
                    points.push(q);
                }
            }
        }
        if points.len() > 1 && points[0].0 == points[points.len() - 1].0 {
            points.pop();
        }
        let n = points.len();
        let i = points.iter().position(|q| q.0 == a)?;
        let j = points.iter().position(|q| q.0 == b)?;
        let ahead = (j + n - i) % n;
        let forward: Vec<_> = (0..=ahead).map(|s| points[(i + s) % n]).collect();
        let backward: Vec<_> = (0..=n - ahead).map(|s| points[(i + n - s) % n]).collect();
        let left_out =
            |c: &Vec<(BoundaryPoint, V3)>| c[1..c.len() - 1].iter().all(|q| find(q.0).is_none());
        match (left_out(&forward), left_out(&backward)) {
            (true, true) if backward.len() < forward.len() => Some(backward),
            (true, _) => Some(forward),
            (false, true) => Some(backward),
            (false, false) => None,
        }
    }) else {
        return Err("no way round its loop between its points beside the pole was left out");
    };
    let inner = &chain[1..chain.len() - 1];
    // The side between `a` and the pole's direction in the face's triangle on it; the fan
    // faces as the surface does there (outward, as the triangles are wound).
    let Some(a_to_pole) = mesh.triangles.iter().find_map(|&t| {
        (0..3).find_map(|k| {
            let (x, y) = (t[k], t[(k + 1) % 3]);
            ((x, y) == (ia, ip) || (x, y) == (ip, ia)).then_some(x == ia)
        })
    }) else {
        return Err("no triangle meets the pole beside it");
    };
    let f = &part.faces[face];
    let facing = [before, pole, after]
        .iter()
        .filter_map(|n| f.surface.normal(n.uv.0, n.uv.1))
        .fold([0.0; 3], geom::add);
    let facing = if f.reversed {
        geom::scale(facing, -1.0)
    } else {
        facing
    };
    // The left-out points are numbered on from the face's.
    let count = mesh.points.len();
    let at = |i: usize| {
        if i < count {
            mesh.points[i]
        } else {
            inner[i - count].1
        }
    };
    let ids: Vec<usize> = std::iter::once(ia)
        .chain(count..count + inner.len())
        .chain([ib])
        .collect();
    let fan: Vec<[usize; 3]> = ids
        .windows(2)
        .map(|w| {
            if a_to_pole {
                [ip, w[0], w[1]]
            } else {
                [ip, w[1], w[0]]
            }
        })
        .collect();
    let faces = |t: &[usize; 3]| {
        let [x, y, z] = t.map(at);
        geom::dot(geom::cross(geom::sub(y, x), geom::sub(z, x)), facing) > 0.0
    };
    if !fan.iter().all(faces) {
        // The loop's chords there are not all seen from the pole across the face: the stretch
        // cuts across the hole, which no fan from the pole mends.
        return Err("the hole's chords beside the pole do not all face the pole");
    }
    for &(q, point) in inner {
        mesh.points.push(point);
        mesh.uv
            .push(f.surface.parameters(point, None).unwrap_or(mesh.uv[ip]));
        mesh.boundary.push(Some(q));
    }
    mesh.triangles.extend(fan);
    Ok(())
}

/// The other pole of a sphere face bounded by a single vertex loop at one pole (the whole
/// sphere, see `Part::whole_sphere`): the loop's parameters are only that pole's line, so the
/// face's other side is the other pole's (#636).
fn other_pole(f: &crate::brep::Face, loops: &[Vec<(f64, f64)>]) -> Option<f64> {
    let (Surface::Sphere { .. }, [lp], [points]) = (&f.surface, f.loops.as_slice(), loops) else {
        return None;
    };
    lp.vertex?;
    let pole = f.surface.singular_v(points.first()?.1)?;
    points
        .iter()
        .all(|p| f.surface.singular_v(p.1) == Some(pole))
        .then_some(-pole)
}

/// Whether `p` and `q` are consecutive points of one of the face's edges' plans: a chord of
/// that edge, which every face on it keeps.
fn edge_chord(
    part: &Part,
    alias: &[usize],
    plans: &BTreeMap<usize, &Plan>,
    p: BoundaryPoint,
    q: BoundaryPoint,
) -> bool {
    plans.iter().any(|(&e, plan)| {
        let n = plan.points.len();
        (1..n).any(|i| {
            let (x, y) = (
                boundary_point(part, alias, e, i - 1, plan),
                boundary_point(part, alias, e, i, plan),
            );
            (x, y) == (p, q) || (x, y) == (q, p)
        })
    })
}

/// The edge sample to keep inside the chord `side` of a face's boundary (two consecutive
/// points of one edge's plan), if there is one between them: the one nearest the middle.
fn split_sample(
    part: &Part,
    alias: &[usize],
    plans: &BTreeMap<usize, &Plan>,
    edges: &[usize],
    side: [BoundaryPoint; 2],
) -> Option<(usize, usize)> {
    let ends = |e: usize| {
        let (a, b) = part.edges[e].vertices;
        (alias[a], alias[b])
    };
    // The edge and the lower of the chord's two plan indices.
    let (edge, low) = match side {
        [
            BoundaryPoint::Edge { edge: e, index: i },
            BoundaryPoint::Edge { edge: f, index: j },
        ] if e == f && i.abs_diff(j) == 1 => (e, i.min(j)),
        [
            BoundaryPoint::Vertex(v),
            BoundaryPoint::Edge { edge: e, index: i },
        ]
        | [
            BoundaryPoint::Edge { edge: e, index: i },
            BoundaryPoint::Vertex(v),
        ] => {
            let last = plans.get(&e)?.points.len() - 1;
            if i == 1 && ends(e).0 == v {
                (e, 0)
            } else if i + 1 == last && ends(e).1 == v {
                (e, i)
            } else {
                return None;
            }
        }
        [BoundaryPoint::Vertex(v), BoundaryPoint::Vertex(w)] => {
            let e = *edges.iter().find(|&&e| {
                plans.get(&e).is_some_and(|p| p.points.len() == 2)
                    && (ends(e) == (v, w) || ends(e) == (w, v))
            })?;
            (e, 0)
        }
        _ => return None,
    };
    let plan = plans.get(&edge)?;
    // Each plan point's place along the samples.
    let mut place = vec![f64::NAN; plan.points.len()];
    for (s, &at) in plan.at_sample.iter().enumerate() {
        if let Some(i) = at {
            place[i] = s as f64;
        }
    }
    for (s, between) in plan.between.iter().enumerate() {
        for &(i, t) in between {
            place[i] = s as f64 + t;
        }
    }
    let (a, b) = (*place.get(low)?, *place.get(low + 1)?);
    let (first, last) = (a.floor() + 1.0, b.ceil() - 1.0);
    if first > last || first.is_nan() || last.is_nan() {
        return None;
    }
    let k = (0.5 * (a + b)).round().clamp(first, last);
    (k > a && k < b).then_some((edge, k as usize))
}

/// The face's singular parameter lines (a sphere's poles, a cone's apex): a point on one is the
/// pole, the part's vertex there if its edges have one.
struct Poles<'a> {
    sheet: Sheet<'a>,
    /// Per singular line found: its v, its key and its point.
    lines: Vec<(f64, Key, V3)>,
}

/// The part's vertex (its alias) the face takes as its pole at `pole`, and its point: of the
/// face's edges' ends, the nearest within a degree of the pole on a sphere (where the face's
/// boundary routes along the pole's line, see `Surface::singular_v`), or within a thousandth of
/// the deflection, the first at the least distance.
fn pole_vertex(
    part: &Part,
    face: usize,
    surface: &Surface,
    alias: &[usize],
    deflection: f64,
    pole: V3,
) -> Option<(usize, V3)> {
    let mut best = match *surface {
        Surface::Sphere { radius, .. } => 0.021 * radius,
        _ => 0.0,
    }
    .max(1e-3 * deflection);
    let mut found = None;
    for e in part.face_edges(face) {
        let edge = &part.edges[e];
        for (end, vertex) in [(edge.start, edge.vertices.0), (edge.end, edge.vertices.1)] {
            let d = geom::dist(end, pole);
            if d <= best && !(d == best && found.is_some()) {
                best = d;
                found = Some((alias[vertex], end));
            }
        }
    }
    found
}

/// The sides of constant v of a B-spline surface closed in u alone (a spline sphere or cone)
/// that collapse to a point, and their points: a face's loop is closed along one as a sphere's
/// is along its pole's line (#633), and the points along it are the one point.
fn collapsed_lines(sheet: &Sheet<'_>) -> Vec<(f64, V3)> {
    let Surface::Freeform { surface, .. } = sheet.surface else {
        return Vec::new();
    };
    if sheet.period[0].is_none() || sheet.period[1].is_some() {
        return Vec::new();
    }
    let (u0, ..) = surface.domain();
    crate::mass::collapsed_ends(sheet.surface)
        .1
        .into_iter()
        .flatten()
        .map(|v| (v, sheet.value(u0, v)))
        .collect()
}

/// Route a loop's points on a side of a B-spline surface closed in u that collapses to a point
/// (`collapsed_lines`) as `route_collapsed_sides` does, the first of each run at the arriving
/// point's u and the rest at the leaving one's: that routing also asks a sample to match the
/// side's point within 1e-6 mm, which a small face's can miss, leaving its u wherever inversion
/// stopped (a lemon's pole at u = 1.4 between seam uses at 0 and 4, #632).
fn route_collapsed(sheet: &Sheet<'_>, points: &mut [(f64, f64)]) {
    let n = points.len();
    for (v, _) in collapsed_lines(sheet) {
        let on: Vec<bool> = points.iter().map(|p| (p.1 - v).abs() <= 1e-9).collect();
        if on.iter().all(|&o| o) {
            continue;
        }
        for start in (0..n).filter(|&k| on[k] && !on[(k + n - 1) % n]) {
            let run = (start..start + n).take_while(|&k| on[k % n]).count();
            let (before, after) = (points[(start + n - 1) % n], points[(start + run) % n]);
            for m in 0..run {
                points[(start + m) % n].0 = if m == 0 { before.0 } else { after.0 };
            }
        }
    }
}

/// Per point of a loop on a B-spline surface closed in u, the whole turn its u takes on top of
/// following on from the point before: the freeform twin of `route_singular_points`' seam-only
/// visit to a pole (#632). A loop that reaches a side collapsed to a point and leaves it along
/// the same seam line (a spline sphere's seam used both ways, from pole to pole), its only visit
/// to that side, has its two uses of the point at one u (`route_collapsed`): the face covers the
/// point, so the side runs the whole turn between them, -u rising to the top side on a forward
/// face. A visit half a turn along the side (a half-turn sector's apex) is a tie for the
/// unwrapping, settled the same way round. A visit spanning the loop's ends is closed by
/// `triangulate_face` instead.
fn collapsed_turns(sheet: &Sheet<'_>, points: &[(f64, f64)], reversed: bool) -> Vec<f64> {
    let n = points.len();
    let mut turns = vec![0.0; n];
    let Some(period) = sheet.period[0] else {
        return turns;
    };
    for (v, _) in collapsed_lines(sheet) {
        let on: Vec<bool> = points.iter().map(|p| (p.1 - v).abs() <= 1e-9).collect();
        let starts: Vec<usize> = (0..n).filter(|&k| on[k] && !on[(k + n - 1) % n]).collect();
        let &[start] = starts.as_slice() else {
            continue;
        };
        let run = (start..start + n).take_while(|&k| on[k % n]).count();
        if start == 0 || start + run >= n {
            continue;
        }
        let (before, after) = (points[start - 1], points[start + run]);
        // The way the face's side of the line runs: the left of a forward face's loop.
        let rising = v > before.1;
        let sign = if rising != reversed { -1.0 } else { 1.0 };
        if run >= 2 && (sheet.nearest(after.0, before.0, 0) - before.0).abs() <= 1e-6 * period {
            turns[start + 1] = sign * period;
            continue;
        }
        // Half a turn along the line (tangent-to-axis-17d1 f2, a half-turn sector): the
        // nearest unwrapping is a tie, so it takes the face's side's way round, as above.
        let half = |d: f64| (d.abs() - 0.5 * period).abs() <= 1e-6 * period;
        let mut u = before.0;
        let mut tie = None;
        for (k, p) in points.iter().enumerate().skip(start).take(run + 1) {
            let next = sheet.nearest(p.0, u, 0);
            if half(next - u) {
                tie = Some(k);
            }
            u = next;
        }
        let d = u - before.0;
        if let Some(k) = tie
            && half(d)
            && d * sign < 0.0
        {
            turns[k] = sign * period;
        }
    }
    turns
}

/// Per point of a loop on a B-spline surface closed both ways (a whole ellipse revolved, a
/// spheroid), the whole turn its u takes on top of following on from the point before, where the
/// loop crosses a line of constant v collapsed to a point (a pole, at the domain's side or at an
/// interior knot): the face lies on the loop's left, so round the pole it runs -u rising to the
/// line on a forward face, as `route_singular_points` runs a sphere's. The nearest unwrapping
/// takes the short way round, and a sector of more than half a turn meshed its complement (a
/// 270° spheroid 66.7% short, #689). A run going the wrong way has its first point at the
/// arriving point's u and the rest a turn on from the leaving one's. A run spanning the loop's
/// ends is left (it closes the polygon, so it follows from the others), and so is a run arriving
/// and leaving at one u.
fn pole_line_turns(sheet: &Sheet<'_>, points: &mut [(f64, f64)], reversed: bool) -> Vec<f64> {
    let n = points.len();
    let mut turns = vec![0.0; n];
    let Some(period) = sheet.period[0] else {
        return turns;
    };
    for v in pole_lines(sheet) {
        let on: Vec<bool> = points
            .iter()
            .map(|p| (sheet.nearest(p.1, v, 1) - v).abs() <= 1e-9)
            .collect();
        for start in (1..n).filter(|&k| on[k] && !on[k - 1]) {
            let run = (start..n).take_while(|&k| on[k]).count();
            if start + run >= n {
                continue;
            }
            let (before, after) = (points[start - 1], points[start + run]);
            let rising = v > sheet.nearest(before.1, v, 1);
            let sign = if rising != reversed { -1.0 } else { 1.0 };
            let d = sheet.nearest(after.0, before.0, 0) - before.0;
            if d.abs() > 1e-6 * period && d * sign < 0.0 {
                for m in 0..run {
                    points[start + m].0 = if m == 0 { before.0 } else { after.0 };
                }
                turns[start + 1] = sign * period;
            }
        }
    }
    turns
}

/// A B-spline surface closed both ways: its lines of constant v collapsed to a point
/// (`pole_line_turns`), a line at both ends of the closed v range once. Empty for any other.
fn pole_lines(sheet: &Sheet<'_>) -> Vec<f64> {
    let (Some(_), Some(v_period)) = (sheet.period[0], sheet.period[1]) else {
        return Vec::new();
    };
    let mut lines: Vec<f64> = Vec::new();
    for (along_u, v) in crate::mass::collapsed_lines(sheet.surface) {
        if along_u
            && !lines
                .iter()
                .any(|&w| (sheet.nearest(v, w, 1) - w).abs() <= 1e-9 * v_period)
        {
            lines.push(v);
        }
    }
    lines
}

/// Whether a B-spline surface closed both ways covers itself twice across a pole line inside its
/// v range (`pole_lines`): each point away from the poles is also the point half a turn round u
/// and mirrored across that line (a whole ellipse or circle revolved about its own axis), the
/// two sheets' normals opposite. Checked at 3 × 8 points off the lines, each inverted from its
/// mirror image's parameters.
fn doubly_covered(sheet: &Sheet<'_>, lines: &[f64]) -> bool {
    let (Surface::Freeform { surface: nurbs, .. }, Some(period)) = (sheet.surface, sheet.period[0])
    else {
        return false;
    };
    let (u0, _, v0, v1) = nurbs.domain();
    let (lo, hi) = nurbs.control_bounds();
    let tol = 1e-9 * geom::dist(lo, hi).max(1e-300);
    lines.iter().any(|&c| {
        if c <= v0 || c >= v1 {
            return false;
        }
        let vs: Vec<f64> = (0..8)
            .map(|k| v0 + (k as f64 + 0.37) / 8.0 * (v1 - v0))
            .filter(|&v| lines.iter().all(|&w| (v - w).abs() > 1e-3 * (v1 - v0)))
            .collect();
        !vs.is_empty()
            && (0..3).all(|i| {
                let u = u0 + (i as f64 + 0.21) / 3.0 * period;
                vs.iter().all(|&v| {
                    let p = sheet.value(u, v);
                    let mirror = sheet.wrapped(u + 0.5 * period, 2.0 * c - v);
                    sheet.surface.parameters(p, Some(mirror)).is_some_and(|q| {
                        geom::dist(sheet.value(q.0, q.1), p) <= tol
                            && (sheet.nearest(q.1, v, 1) - v).abs() > 1e-6 * (v1 - v0)
                    })
                })
            })
    })
}

/// A loop's nodes with each visit to a pole line (`pole_lines`, *on*) that turns more than half
/// a turn round it (*wide*, as `pole_line_turns` makes the face's way round) running along it
/// from where the loop arrives to where it leaves, as `route_collapsed` routes a collapsed
/// side's: a lone node there is two, at the arriving and leaving nodes' u, and in a longer run
/// the first takes the arriving u and the rest the leaving one's. A run spanning the loop's ends
/// has its last node at the arriving u and the rest the leaving one's. The pole's point and key
/// are kept. Left to the polygon's sides, the turn was a diagonal cutting across the whole
/// sector between them (#689). A narrower visit is left as it was.
fn route_pole_nodes(
    mut nodes: Vec<BNode>,
    on: &dyn Fn(&BNode) -> bool,
    wide: &dyn Fn(f64, f64) -> bool,
) -> Vec<BNode> {
    let n = nodes.len();
    if n < 3 || !nodes.iter().any(on) || nodes.iter().all(on) {
        return nodes;
    }
    // The run spanning the loop's ends.
    if on(&nodes[0]) && on(&nodes[n - 1]) {
        let head = (0..n).take_while(|&k| on(&nodes[k])).count();
        let tail = (0..n).rev().take_while(|&k| on(&nodes[k])).count();
        let (arriving, leaving) = (nodes[n - 1 - tail].uv.0, nodes[head].uv.0);
        if wide(arriving, leaving) {
            for (k, node) in nodes.iter_mut().enumerate() {
                if k < head || k > n - tail {
                    node.uv.0 = leaving;
                } else if k == n - tail {
                    node.uv.0 = arriving;
                }
            }
        }
    }
    let mut out = Vec::with_capacity(n + 4);
    let mut k = 0;
    while k < n {
        if !on(&nodes[k]) || k == 0 {
            out.push(nodes[k]);
            k += 1;
            continue;
        }
        let run = (k..n).take_while(|&j| on(&nodes[j])).count();
        if k + run >= n {
            out.extend_from_slice(&nodes[k..]);
            break;
        }
        let (arriving, leaving) = (nodes[k - 1].uv.0, nodes[k + run].uv.0);
        if wide(arriving, leaving) {
            let at = |node: BNode, u: f64| BNode {
                uv: (u, node.uv.1),
                ..node
            };
            out.push(at(nodes[k], arriving));
            if run == 1 {
                out.push(at(nodes[k], leaving));
            }
            for &node in &nodes[k + 1..k + run] {
                out.push(at(node, leaving));
            }
        } else {
            out.extend_from_slice(&nodes[k..k + run]);
        }
        k += run;
    }
    out
}

/// The collapsed side (`collapsed_lines`) along which a loop running once round u closes: the
/// one it starts and ends on, or else the one it reaches, or else the one on the face's side
/// of it (the left of a loop running +u on a forward face is +v), as `close_through_pole` and
/// `close_through_collapsed_side` choose.
fn collapsed_closing(sheet: &Sheet<'_>, nodes: &[(f64, f64)], reversed: bool) -> Option<f64> {
    let Surface::Freeform { surface, .. } = sheet.surface else {
        return None;
    };
    let (first, last) = (nodes.first()?, nodes.last()?);
    let lines = collapsed_lines(sheet);
    let on = |n: &(f64, f64), v: f64| (n.1 - v).abs() <= 1e-9;
    if let Some(&(v, _)) = lines.iter().find(|&&(v, _)| on(first, v) && on(last, v)) {
        return Some(v);
    }
    let touched: Vec<f64> = lines
        .iter()
        .map(|&(v, _)| v)
        .filter(|&v| nodes.iter().any(|n| on(n, v)))
        .collect();
    match touched.as_slice() {
        &[v] => Some(v),
        [] => {
            let (_, _, v0, v1) = surface.domain();
            let v = if (last.0 > first.0) != reversed {
                v1
            } else {
                v0
            };
            lines.iter().any(|&(w, _)| w == v).then_some(v)
        }
        _ => None,
    }
}

/// The surface's singular parameter lines (a sphere's poles, a cone's apex) and their points.
fn singular_points(sheet: &Sheet<'_>) -> Vec<(f64, V3)> {
    let lines = match *sheet.surface {
        Surface::Sphere { .. } => vec![-0.5 * std::f64::consts::PI, 0.5 * std::f64::consts::PI],
        Surface::Cone {
            radius, semi_angle, ..
        } => vec![-radius / semi_angle.sin()],
        // A horn or spindle torus meets its axis where major + minor·cos v = 0 (#603).
        Surface::Torus { major, minor, .. } if minor > 0.0 && major.abs() <= minor => {
            let v = (-major / minor).acos();
            if (TAU - v - v).abs() > 1e-12 {
                vec![v, TAU - v]
            } else {
                vec![v]
            }
        }
        _ => Vec::new(),
    };
    lines
        .into_iter()
        .map(|v| (v, sheet.value(0.0, v)))
        .collect()
}

impl<'a> Poles<'a> {
    /// The face's poles, each the part's vertex there, or else an edge's point there (see
    /// [`PartMesher::make_plan`]), if its edges have one.
    fn new(
        part: &Part,
        face: usize,
        sheet: &Sheet<'a>,
        plans: &BTreeMap<usize, &Plan>,
        alias: &[usize],
        deflection: f64,
    ) -> Self {
        let mut lines = Vec::new();
        for (i, (v, pole)) in singular_points(sheet)
            .into_iter()
            .chain(collapsed_lines(sheet))
            .enumerate()
        {
            let mut key = Key::Pole(i as u8, None);
            let mut point = pole;
            let near = |p: V3| geom::dist(p, pole) <= 1e-3 * deflection;
            if let Some((vertex, at)) =
                pole_vertex(part, face, sheet.surface, alias, deflection, pole)
            {
                key = Key::Pole(i as u8, Some(BoundaryPoint::Vertex(vertex)));
                point = at;
            }
            if key == Key::Pole(i as u8, None) {
                'plans: for (&e, plan) in plans {
                    for (index, &p) in plan.points.iter().enumerate() {
                        if near(p) && index > 0 && index + 1 < plan.points.len() {
                            key = Key::Pole(i as u8, Some(BoundaryPoint::Edge { edge: e, index }));
                            point = p;
                            break 'plans;
                        }
                    }
                }
            }
            lines.push((v, key, point));
        }
        Poles {
            sheet: *sheet,
            lines,
        }
    }

    /// A polygon point at `uv` that is not on an edge: the pole if it lies on a singular line.
    fn node(&self, uv: (f64, f64)) -> BNode {
        for &(v, key, point) in &self.lines {
            if (uv.1 - v).abs() <= 1e-6 * (1.0 + v.abs()) {
                return BNode {
                    uv,
                    point,
                    key: Some(key),
                };
            }
        }
        BNode {
            uv,
            point: self.sheet.value(uv.0, uv.1),
            key: None,
        }
    }
}

/// Point `index` of edge `e`'s plan as a mesh vertex across the part.
fn boundary_point(
    part: &Part,
    alias: &[usize],
    e: usize,
    index: usize,
    plan: &Plan,
) -> BoundaryPoint {
    let edge = &part.edges[e];
    if index == 0 {
        BoundaryPoint::Vertex(alias[edge.vertices.0])
    } else if index + 1 == plan.points.len() {
        BoundaryPoint::Vertex(alias[edge.vertices.1])
    } else {
        BoundaryPoint::Edge { edge: e, index }
    }
}

/// One loop's polygon points: each edge sample its edge's plan keeps, with the plan's points
/// between samples, at their shared positions; points routed along a singular line are the
/// pole. The closing copy of the first point is left out.
#[allow(clippy::too_many_arguments)]
fn loop_nodes(
    part: &Part,
    face: usize,
    li: usize,
    sources: &[Option<(usize, usize)>],
    raw: &[(f64, f64)],
    points: &[(f64, f64)],
    plans: &BTreeMap<usize, &Plan>,
    alias: &[usize],
    poles: &Poles<'_>,
) -> Vec<BNode> {
    let lp = &part.faces[face].loops[li];
    let lp_surface = &part.faces[face].surface;
    let shared = |e: usize, index: usize, plan: &Plan| boundary_point(part, alias, e, index, plan);
    let mut out: Vec<BNode> = Vec::with_capacity(points.len());
    // The previous point's edge sample: (edge, sample, its parameters).
    let mut previous: Option<(usize, usize, (f64, f64))> = None;
    let mut cached_plan = None;
    for (k, &uv) in points.iter().enumerate() {
        let Some(Some((place, sample))) = sources.get(k).copied() else {
            previous = None;
            // The loop closed explicitly on its first point (after a singular run).
            if k > 0 && k + 1 == points.len() && raw[k] == raw[0] && !out.is_empty() {
                out.push(BNode { uv, ..out[0] });
                continue;
            }
            out.push(poles.node(uv));
            continue;
        };
        let e = lp.edges[place].0;
        let plan = if let Some((edge, plan)) = cached_plan
            && edge == e
        {
            plan
        } else {
            let plan = plans[&e];
            cached_plan = Some((e, plan));
            plan
        };
        if let Some((pe, ps, puv)) = previous
            && pe == e
            && ps.abs_diff(sample) == 1
        {
            // A point on the chord between two samples sits at its place along their parameter
            // chord (inverting it instead could land anywhere on a collapsed side or a seam),
            // moved on a freeform surface to where it is (see `between_uvs`).
            let segment = ps.min(sample);
            let (from, to) = if sample > ps { (puv, uv) } else { (uv, puv) };
            let inside = &plan.between[segment];
            let places: Vec<(V3, f64)> = inside.iter().map(|&(i, t)| (plan.points[i], t)).collect();
            let uvs = between_uvs(lp_surface, from, to, &places);
            for step in 0..inside.len() {
                let position = if sample < ps {
                    inside.len() - 1 - step
                } else {
                    step
                };
                let index = inside[position].0;
                out.push(BNode {
                    uv: uvs[position],
                    point: plan.points[index],
                    key: Some(Key::Shared(shared(e, index, plan))),
                });
            }
        }
        if let Some(index) = plan.at_sample[sample] {
            out.push(BNode {
                uv,
                point: plan.points[index],
                key: Some(Key::Shared(shared(e, index, plan))),
            });
        }
        previous = Some((e, sample, uv));
    }
    out
}

/// The parameters of the points `inside` a chord between two edge samples at `from` and `to`
/// (each a point and its fraction along the chord, in order): their places along the parameter
/// chord, or on a freeform surface, where every one of them lies on the surface (to 1e-9 of its
/// distance from the origin, plus 1e-9) at parameters inverted from that place, inside the
/// chord's parameter box and in order along it, those parameters. A line edge between two
/// samples on a B-spline whose parameter runs unevenly along it (a repeated control row, u² from
/// its end) put its points at even u, up to 5 mm from where they are; triangles from them to
/// the surface's own points folded over a third of the face (#717). A chord standing off the
/// surface (its edge curves away between the samples, across a crease or a fold) keeps the
/// parameter chord's places: inverting a point off the surface can land anywhere, on a
/// collapsed side, across a seam or on the other sheet of a fold.
fn between_uvs(
    surface: &Surface,
    from: (f64, f64),
    to: (f64, f64),
    inside: &[(V3, f64)],
) -> Vec<(f64, f64)> {
    let seeds: Vec<(f64, f64)> = inside
        .iter()
        .map(|&(_, t)| (from.0 + t * (to.0 - from.0), from.1 + t * (to.1 - from.1)))
        .collect();
    let Some(nurbs) = surface.chart() else {
        return seeds;
    };
    let on = |uv: (f64, f64), p: V3| {
        geom::dist(nurbs.value(uv.0, uv.1), p) <= 1e-9 * (1.0 + geom::norm(p))
    };
    if inside.iter().zip(&seeds).all(|(&(p, _), &uv)| on(uv, p)) {
        return seeds;
    }
    let (lo, hi) = (
        (from.0.min(to.0), from.1.min(to.1)),
        (from.0.max(to.0), from.1.max(to.1)),
    );
    let margin = 1e-9 * (1.0 + lo.0.abs().max(lo.1.abs()).max(hi.0.abs()).max(hi.1.abs()));
    let along =
        |uv: (f64, f64)| (uv.0 - from.0) * (to.0 - from.0) + (uv.1 - from.1) * (to.1 - from.1);
    let mut found = Vec::with_capacity(inside.len());
    let mut last = along(from);
    for (&(p, _), &seed) in inside.iter().zip(&seeds) {
        let (u, v) = nurbs.invert(p, Some(seed));
        if u < lo.0 - margin || u > hi.0 + margin || v < lo.1 - margin || v > hi.1 + margin {
            return seeds;
        }
        let uv = (u.clamp(lo.0, hi.0), v.clamp(lo.1, hi.1));
        let place = along(uv);
        if !on(uv, p) || place <= last {
            return seeds;
        }
        last = place;
        found.push(uv);
    }
    if last < along(to) { found } else { seeds }
}

/// A boundary polyline's place on a surface, for [`thin`]: each point's parameters and normal
/// (`None` where it has none, on a singular line).
struct OnSurface<'a> {
    /// Parameters used to generate these same points on this same carrier.
    /// Set only for the selected sample owner's face; pinned endpoints never
    /// qualify, nor do parameters subsequently changed by chart routing.
    native_uv: Option<&'a [(f64, f64)]>,
    sheet: Sheet<'a>,
    uv: &'a [Option<(f64, f64)>],
    normals: &'a NormalSamples,
}

impl OnSurface<'_> {
    fn native_sample(&self, index: usize, uv: (f64, f64), count: usize) -> bool {
        // The producer pins both endpoints to STEP vertices. Only unchanged
        // interior parameters on that same analytic carrier can reuse a point.
        index > 0
            && index + 1 < count
            && self.native_uv.is_some_and(|native| {
                native.len() == count
                    && native[index].0.to_bits() == uv.0.to_bits()
                    && native[index].1.to_bits() == uv.1.to_bits()
            })
    }
}

/// A plane has one normal, but a sample without parameters still has none.
enum NormalSamples {
    Constant(Option<V3>),
    Sampled(Vec<Option<V3>>),
}

impl NormalSamples {
    fn at(&self, index: usize, uv: &[Option<(f64, f64)>]) -> Option<V3> {
        match self {
            Self::Constant(normal) => uv[index].and(*normal),
            Self::Sampled(normals) => normals[index],
        }
    }
}

/// Bound every parameter chord by a narrow, nearly monotone strip.
/// For an ordered major coordinate with maximum backward excursion b and
/// minor-coordinate range r, a point between two samples is within hypot(b,r)
/// of their parameter segment. An analytic surface's derivative bounds lift
/// that distance into space. Sample residuals and floating-point margins are separate.
fn parameter_strip_bound(view: &OnSurface<'_>, points: &[V3], deflection: f64) -> bool {
    if !(deflection > 0. && deflection.is_finite())
        || view.sheet.wrap != [None, None]
        || matches!(
            view.sheet.surface,
            Surface::Freeform { .. } | Surface::Offset(_) | Surface::Other { .. }
        )
    {
        return false;
    }
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    let mut backward = [0_f64; 2];
    let mut forward = [0_f64; 2];
    for &(u, v) in view.uv.iter().flatten() {
        for (k, x) in [u, v].into_iter().enumerate() {
            if !x.is_finite() || x.abs() >= 1e100 {
                return false;
            }
            backward[k] = backward[k].max(hi[k] - x);
            forward[k] = forward[k].max(x - lo[k]);
            lo[k] = lo[k].min(x);
            hi[k] = hi[k].max(x);
        }
    }
    let size = [lo[0].abs().max(hi[0].abs()), lo[1].abs().max(hi[1].abs())];
    if !size.iter().all(|x| x.is_finite()) {
        return false;
    }
    let width = backward[0]
        .min(forward[0])
        .hypot(hi[1] - lo[1])
        .min(backward[1].min(forward[1]).hypot(hi[0] - lo[0]));
    let (frame, local, derivative) = match view.sheet.surface {
        Surface::Plane { frame } => (frame, [size[0], size[1], 0.], [1., 1., 0.]),
        Surface::Cylinder { frame, radius } => {
            let r = radius.abs();
            (frame, [r, r, size[1]], [r, r, 1.])
        }
        Surface::Cone {
            frame,
            radius,
            semi_angle,
        } if semi_angle.is_finite() => {
            let r = radius.abs() + size[1];
            (frame, [r, r, size[1]], [r + 1., r + 1., 1.])
        }
        Surface::Sphere { frame, radius } => {
            let r = radius.abs();
            (frame, [r; 3], [2. * r, 2. * r, r])
        }
        Surface::Torus {
            frame,
            major,
            minor,
        } => {
            let r = major.abs() + minor.abs();
            (
                frame,
                [r, r, minor.abs()],
                [r + minor.abs(), r + minor.abs(), minor.abs()],
            )
        }
        _ => return false,
    };
    if !frame
        .origin
        .iter()
        .chain(&frame.x)
        .chain(&frame.y)
        .chain(&frame.z)
        .all(|x| x.is_finite() && x.abs() < 1e100)
    {
        return false;
    }
    // Sum of bounds for the two first partial derivatives; the frame need
    // not be orthogonal. Both parameter components are bounded by width.
    let lipschitz = geom::norm(frame.x) * derivative[0]
        + geom::norm(frame.y) * derivative[1]
        + geom::norm(frame.z) * derivative[2];
    let world = geom::norm(frame.origin)
        + geom::norm(frame.x) * local[0]
        + geom::norm(frame.y) * local[1]
        + geom::norm(frame.z) * local[2];
    let arithmetic = 4096. * f64::EPSILON * (1. + world + lipschitz * (1. + size[0] + size[1]));
    if !(lipschitz.is_finite()
        && world.is_finite()
        // Keep the original squared-distance evaluation below overflow too.
        && world < 1e100
        && lipschitz * width + arithmetic < 0.25 * deflection)
    {
        return false;
    }
    for (index, (&uv, &point)) in view.uv.iter().zip(points).enumerate() {
        let Some((u, v)) = uv else { continue };
        let residual = if view.native_sample(index, (u, v), points.len()) {
            0.
        } else {
            geom::dist(view.sheet.value(u, v), point)
        };
        if !point.iter().all(|x| x.is_finite() && x.abs() < 1e100)
            || !residual.is_finite()
            || residual >= 0.25 * deflection
        {
            return false;
        }
    }
    true
}

/// A plane's parameter projection can be bounded by the already tested
/// spatial distance. For a near-isometry A and sample residuals at most e,
/// its distance is at most k * off + (1 + 2k) * e, k = cond(A).
/// Require ample margins for the frame, sample residuals and floating-point
/// evaluation. Unproved charts retain the original lifted-point test.
fn plane_projection_bound(view: &OnSurface<'_>, points: &[V3], deflection: f64) -> bool {
    let Surface::Plane { frame } = view.sheet.surface else {
        return false;
    };
    if !(deflection > 0. && deflection.is_finite()) || view.sheet.wrap != [None, None] {
        return false;
    }
    if !frame
        .origin
        .iter()
        .chain(&frame.x)
        .chain(&frame.y)
        .chain(&frame.z)
        .all(|x| x.is_finite() && x.abs() < 1e100)
    {
        return false;
    }
    let cross = geom::dot(frame.x, frame.y).abs();
    let distortion = (geom::dot(frame.x, frame.x) - 1.)
        .abs()
        .max((geom::dot(frame.y, frame.y) - 1.).abs())
        + cross;
    if !distortion.is_finite() || distortion >= 1e-6 {
        return false;
    }
    let mut size = 1_f64;
    for (index, (&uv, &point)) in view.uv.iter().zip(points).enumerate() {
        let Some((u, v)) = uv else { continue };
        if !u.is_finite()
            || !v.is_finite()
            || u.abs().max(v.abs()) >= 1e100
            || !point.iter().all(|x| x.is_finite() && x.abs() < 1e100)
        {
            return false;
        }
        let residual = if view.native_sample(index, (u, v), points.len()) {
            0.
        } else {
            geom::dist(frame.to_world([u, v, 0.]), point)
        };
        if !residual.is_finite() || residual >= 1e-4 * deflection {
            return false;
        }
        for (k, &coordinate) in point.iter().enumerate() {
            size = size.max(coordinate.abs()).max(
                frame.origin[k].abs() + frame.x[k].abs() * u.abs() + frame.y[k].abs() * v.abs(),
            );
        }
    }
    // This also bounds subtraction, projection and distance rounding at
    // large placements. Combined residual and rounding budget is less than
    // 0.001 * deflection, while cond(A) is below 1.001.
    4096. * f64::EPSILON * size < 1e-5 * deflection
}

/// A polyline thinned to the chordal `deflection` and, if given, the angular deflection: the
/// indices of the points kept, always the first and last and every point `keep` marks, never
/// one `skip` marks (unless it is first or last; a chord over such points stands for them even
/// if they stray). A chord
/// stands for the points it skips while none lies farther than `deflection` from it and no
/// skipped segment turns more than half the angular deflection from it (so the polyline turns by
/// at most the angular deflection at each kept point).
///
/// On each surface the polyline bounds (`on`), the chord is a straight line in parameter space,
/// so it must also stand for the points there: the surface point at each skipped point's place
/// along the parameter chord lies within `deflection` of it (a straight line in parameters is a
/// curve on most surfaces). And a chord longer than the deflection stands only for points whose
/// normals are within the angular deflection of its ends' normals, so the triangles along the
/// boundary meet the angular deflection too.
fn thin(
    points: &[V3],
    keep: &[bool],
    skip: &[bool],
    on: &[OnSurface<'_>],
    deflection: f64,
    angular: Option<f64>,
) -> Vec<usize> {
    let angles = angular.map(|limit| {
        (
            AngularTest::new(limit, true),
            AngularTest::new(0.5 * limit, true),
        )
    });
    let n = points.len();
    if n <= 2 {
        return (0..n).collect();
    }
    let mut kept = vec![false; n];
    kept[0] = true;
    kept[n - 1] = true;
    for (k, &forced) in keep.iter().enumerate().take(n) {
        kept[k] |= forced;
    }
    let steps = angular.is_some().then(|| {
        points
            .windows(2)
            .map(|p| {
                if geom::dist(p[0], p[1]) < 1e-6 * deflection {
                    None
                } else {
                    geom::unit(geom::sub(p[1], p[0]))
                }
            })
            .collect::<Vec<_>>()
    });
    let direction = |index: usize| {
        if let Some(steps) = &steps {
            return steps[index];
        }
        let (p, q) = (points[index], points[index + 1]);
        if geom::dist(p, q) < 1e-6 * deflection {
            None
        } else {
            geom::unit(geom::sub(q, p))
        }
    };
    let lifted: Vec<_> = on
        .iter()
        .filter(|view| !parameter_strip_bound(view, points, deflection))
        .map(|view| (view, plane_projection_bound(view, points, deflection)))
        .collect();
    // A constant normal's self-comparison is the original test, including
    // tiny angles and roundoff in its length. Missing parameters remain None.
    let normal_views: Vec<_> = on
        .iter()
        .filter(|view| {
            let Some((limit, _)) = &angles else {
                return false;
            };
            match view.normals {
                NormalSamples::Constant(normal) => normal.is_some_and(|n| limit.exceeded(n, n)),
                NormalSamples::Sampled(_) => true,
            }
        })
        .collect();
    let lifted_off = |i: usize, j: usize, k: usize, mut off: f64| {
        for &(on, bounded) in &lifted {
            // 1.001 * off + 0.001 * deflection is below the threshold here.
            if bounded && off < 0.998 * deflection {
                continue;
            }

            let (Some(ua), Some(ub), Some(uk)) = (on.uv[i], on.uv[j], on.uv[k]) else {
                continue;
            };
            let d = (ub.0 - ua.0, ub.1 - ua.1);
            let len2 = d.0 * d.0 + d.1 * d.1;
            let t = if len2 > 0.0 {
                (((uk.0 - ua.0) * d.0 + (uk.1 - ua.1) * d.1) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let image = on.sheet.value(ua.0 + t * d.0, ua.1 + t * d.1);
            off = off.max(geom::dist(image, points[k]));
            if off > deflection {
                break;
            }
        }
        off
    };
    // Whether the chord from point i to point j stands for the points between.
    let stands = |i: usize, j: usize| -> bool {
        let (a, b) = (points[i], points[j]);
        let ab = geom::sub(b, a);
        let len2 = geom::dot(ab, ab);
        let chord = geom::unit(ab);
        let long = geom::dist(a, b) > deflection;
        for (k, &point) in points.iter().enumerate().take(j).skip(i + 1) {
            let off = distance_on_segment(point, a, ab, len2);
            if off > deflection {
                return false;
            }
            if let (Some((_, half)), Some(chord)) = (&angles, chord) {
                // The preceding iteration already checked the shared segment
                // against this same chord. Only the first point needs both.
                let first = if k == i + 1 { k - 1 } else { k };
                for segment in first..=k {
                    // A sub-segment far shorter than the deflection has no direction to speak
                    // of (sample noise at an edge's ends).
                    if direction(segment).is_some_and(|d| half.exceeded(d, chord)) {
                        return false;
                    }
                }
            }
            if let Some((limit, _)) = &angles
                && long
            {
                for on in &normal_views {
                    if let (Some(nk), Some(ni), Some(nj)) = (
                        on.normals.at(k, on.uv),
                        on.normals.at(i, on.uv),
                        on.normals.at(j, on.uv),
                    ) && (limit.exceeded(ni, nk) || limit.exceeded(nk, nj))
                    {
                        return false;
                    }
                }
            }
            if lifted_off(i, j, k, off) > deflection {
                return false;
            }
        }
        true
    };
    // Greedily, each chord as long as it can be (found by doubling, then halving the step):
    // halving a failed chord instead could keep up to twice the points needed.
    // The chord ends are positions in the candidates between two kept points.
    let breaks: Vec<usize> = (0..n).filter(|&k| kept[k]).collect();
    for w in breaks.windows(2) {
        let candidates: Vec<usize> = (w[0]..=w[1])
            .filter(|&k| k == w[0] || k == w[1] || !skip.get(k).copied().unwrap_or(false))
            .collect();
        let at = |p: usize| candidates[p];
        let (mut i, end) = (0, candidates.len() - 1);
        while i < end {
            let (mut good, mut step) = (i + 1, 1);
            while good < end && stands(at(i), at((i + 2 * step).min(end))) {
                good = (i + 2 * step).min(end);
                step *= 2;
            }
            let mut bad = (i + 2 * step).min(end);
            if good < end {
                // stands(i, good) and not stands(i, bad): narrow the gap.
                while bad > good + 1 {
                    let mid = (good + bad) / 2;
                    if stands(at(i), at(mid)) {
                        good = mid;
                    } else {
                        bad = mid;
                    }
                }
            }
            kept[at(good)] = true;
            i = good;
        }
    }
    (0..n).filter(|&k| kept[k]).collect()
}

/// Whether three triangulation vertices lie on one line in parameter space, to rounding (a
/// point inserted on a straight boundary side that the triangulation took as just beside it):
/// such a triangle covers no part of the face, and its plane in space is noise.
fn parameter_sliver(a: &Node, b: &Node, c: &Node) -> bool {
    let (pa, pb, pc) = (a.position, b.position, c.position);
    let cross = (pb.x - pa.x) * (pc.y - pa.y) - (pb.y - pa.y) * (pc.x - pa.x);
    let longest = [(pa, pb), (pb, pc), (pc, pa)]
        .iter()
        .map(|(p, q)| (q.x - p.x).hypot(q.y - p.y))
        .fold(0.0, f64::max);
    cross.abs() <= 1e-6 * longest * longest
}

/// The angle between two unit vectors.
#[cfg(test)]
fn angle(a: V3, b: V3) -> f64 {
    geom::dot(a, b).clamp(-1.0, 1.0).acos()
}

struct AngularTest {
    limit: f64,
    easy: f64,
    hard: f64,
}

impl AngularTest {
    fn new(limit: f64, shortcut: bool) -> Self {
        // acos is monotone on [-1, 1]. Keep the original comparison within
        // an absolute rounding margin around cos(limit), including at the
        // poorly conditioned ends of that interval.
        let (easy, hard) = if shortcut && (1e-6..=std::f64::consts::PI).contains(&limit) {
            let cosine = limit.cos();
            (cosine + 16. * f64::EPSILON, cosine - 16. * f64::EPSILON)
        } else {
            (f64::INFINITY, f64::NEG_INFINITY)
        };
        Self { limit, easy, hard }
    }

    fn exceeded(&self, a: V3, b: V3) -> bool {
        let dot = geom::dot(a, b).clamp(-1., 1.);
        if dot > self.easy {
            return false;
        }
        if dot < self.hard {
            return true;
        }
        dot.acos() > self.limit
    }
}

/// The distance from `p` to the segment `a`–`b`.
pub(crate) fn segment_distance(p: V3, a: V3, b: V3) -> f64 {
    let ab = geom::sub(b, a);
    let len2 = geom::dot(ab, ab);
    distance_on_segment(p, a, ab, len2)
}

#[inline]
fn distance_on_segment(p: V3, a: V3, ab: V3, len2: f64) -> f64 {
    let t = if len2 > 0.0 {
        (geom::dot(geom::sub(p, a), ab) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    geom::dist(p, geom::add(a, geom::scale(ab, t)))
}

/// The distance from `p` to the triangle `a b c` (to the plane where `p` projects inside it,
/// else to the nearest side): how far the surface strays from the triangle near its centroid.
/// Not the plane's distance alone, which a sliver's unsteady plane would inflate.
pub(crate) fn triangle_distance(p: V3, a: V3, b: V3, c: V3) -> f64 {
    let sides = || {
        segment_distance(p, a, b)
            .min(segment_distance(p, b, c))
            .min(segment_distance(p, c, a))
    };
    let Some(n) = geom::unit(geom::cross(geom::sub(b, a), geom::sub(c, a))) else {
        return sides();
    };
    let height = geom::dot(geom::sub(p, a), n);
    let q = geom::sub(p, geom::scale(n, height));
    let inside = [(a, b), (b, c), (c, a)]
        .iter()
        .all(|&(x, y)| geom::dot(geom::cross(geom::sub(y, x), geom::sub(q, x)), n) >= 0.0);
    if inside { height.abs() } else { sides() }
}

/// Whether *a* and *b* are two places along one B-spline side *collapsed* to a point
/// (`collapsed_ends`): a vertex there is reached at one place along the side and left at
/// another (`route_collapsed_sides`), and merged, its two uses would make the ruling into the
/// point a diagonal across the face (#634).
fn along_collapsed(collapsed: &Collapsed, a: &BNode, b: &BNode) -> bool {
    let on = |c: &[Option<f64>; 2], x: f64, y: f64| {
        c.iter()
            .flatten()
            .any(|c| (x - c).abs() <= 1e-9 && (y - c).abs() <= 1e-9)
    };
    (on(&collapsed.0, a.uv.0, b.uv.0) && a.uv.1 != b.uv.1)
        || (on(&collapsed.1, a.uv.1, b.uv.1) && a.uv.0 != b.uv.0)
}

/// A surface's sides collapsed to a point, at each end of u and of v (`collapsed_ends`).
type Collapsed = ([Option<f64>; 2], [Option<f64>; 2]);

/// *uv* moved a millionth of the parameter range inside the surface off each side collapsed to
/// a point that it lies on, if any: where the normal there is taken, the limit along the
/// parameter line arriving (on the side one partial vanishes but for round-off, and their cross
/// product points anywhere, #632).
fn inside_collapsed(
    collapsed: &Collapsed,
    (u0, u1, v0, v1): (f64, f64, f64, f64),
    (u, v): (f64, f64),
) -> Option<(f64, f64)> {
    let step = |c: &[Option<f64>; 2], x: f64, lo: f64, hi: f64| {
        c.iter()
            .flatten()
            .find(|&&c| (x - c).abs() <= 1e-9)
            .map(|&c| {
                let h = 1e-6 * (hi - lo);
                if c <= lo { x + h } else { x - h }
            })
    };
    match (step(&collapsed.0, u, u0, u1), step(&collapsed.1, v, v0, v1)) {
        (None, None) => None,
        (a, b) => Some((a.unwrap_or(u), b.unwrap_or(v))),
    }
}

/// Consecutive points that are one (the same edge point, or the same parameters) are kept once,
/// round the closed polygon too; a vertex's two uses at two places along a collapsed side are
/// both kept (`along_collapsed`).
fn dedup_consecutive(polygon: &mut Vec<BNode>, along: &dyn Fn(&BNode, &BNode) -> bool) {
    let same = |a: &BNode, b: &BNode| {
        a.uv == b.uv || (matches!(a.key, Some(Key::Shared(_))) && a.key == b.key && !along(a, b))
    };
    polygon.dedup_by(|b, a| same(a, b));
    while polygon.len() > 1 && same(&polygon[0], &polygon[polygon.len() - 1]) {
        polygon.pop();
    }
}

/// Twice the signed area of a closed polygon.
fn signed_area(polygon: &[BNode]) -> f64 {
    let Some((anchor, tail)) = polygon.split_first() else {
        return 0.;
    };
    let (u0, v0) = anchor.uv;
    let Some((first, rest)) = tail.split_first() else {
        return 0.;
    };
    // A fan about the first vertex: the closing term and first term are
    // zero. Translate and reuse each point, without a modulo per edge.
    let (mut x, mut y) = (first.uv.0 - u0, first.uv.1 - v0);
    let mut twice = 0.;
    for node in rest {
        let (u, v) = (node.uv.0 - u0, node.uv.1 - v0);
        twice += x * v - u * y;
        (x, y) = (u, v);
    }
    twice
}

/// Whether `p` lies inside the closed polygon, by crossing parity.
fn inside(polygon: &[BNode], p: (f64, f64)) -> bool {
    let n = polygon.len();
    let mut odd = false;
    for i in 0..n {
        let (a, b) = (polygon[i].uv, polygon[(i + 1) % n].uv);
        if (a.1 > p.1) != (b.1 > p.1) {
            let x = a.0 + (p.1 - a.1) / (b.1 - a.1) * (b.0 - a.0);
            if x > p.0 {
                odd = !odd;
            }
        }
    }
    odd
}

/// Closed loops only: the largest is the outer boundary, the rest holes, each moved by whole
/// periods so it lies in the outer boundary.
fn outer_and_holes(
    mut closed: Vec<Vec<BNode>>,
    period: [Option<f64>; 2],
) -> Result<Vec<Vec<BNode>>, String> {
    if closed.is_empty() {
        return Err("it has no boundary loop".into());
    }
    // The largest by area in parameter space; the first of equals.
    let mut outer = 0;
    if closed.len() > 1 {
        let mut largest = signed_area(&closed[0]).abs();
        for (i, lp) in closed.iter().enumerate().skip(1) {
            let area = signed_area(lp).abs();
            if area > largest {
                largest = area;
                outer = i;
            }
        }
    }
    let outer_loop = closed.remove(outer);
    let mut polygons = vec![outer_loop];
    for hole in closed {
        polygons.push(place_hole(&polygons[0], hole, period)?);
    }
    Ok(polygons)
}

/// `hole` moved by whole periods (in the periodic directions) until its first point lies in
/// `region`. Where none does, until any of its points does: the hole then crosses the region's
/// side as thinned (a face narrower than its boundary chords' sag), which the triangulation
/// refuses as a crossing, so the face is tried again with its edges thinned less.
fn place_hole(
    region: &[BNode],
    mut hole: Vec<BNode>,
    period: [Option<f64>; 2],
) -> Result<Vec<BNode>, String> {
    let turns = |p: Option<f64>| if p.is_some() { -2..=2 } else { 0..=0 };
    let (pu, pv) = (period[0].unwrap_or(0.0), period[1].unwrap_or(0.0));
    let place = |start: (f64, f64)| {
        for ku in turns(period[0]) {
            for kv in turns(period[1]) {
                let shift = (ku as f64 * pu, kv as f64 * pv);
                if inside(region, (start.0 + shift.0, start.1 + shift.1)) {
                    return Some(shift);
                }
            }
        }
        None
    };
    let found = place(hole[0].uv).or_else(|| hole[1..].iter().find_map(|n| place(n.uv)));
    let (su, sv) = found.ok_or("an inner loop lies outside the face's outer loop")?;
    for p in &mut hole {
        p.uv.0 += su;
        p.uv.1 += sv;
    }
    Ok(hole)
}

/// A face bounded by two loops that each run once round a periodic direction (u, or v when
/// `swapped`): cut along a straight parameter line from a point of one loop to a point of the
/// other, one that misses every hole, giving one polygon (the band between the loops, both
/// sides of the cut the same points) plus its holes.
fn strip(
    sheet: &Sheet<'_>,
    scale: (f64, f64),
    winding: Vec<Vec<BNode>>,
    holes: Vec<Vec<BNode>>,
    deflection: f64,
    angular: f64,
    swapped: bool,
) -> Result<Vec<Vec<BNode>>, String> {
    let (axis, other) = if swapped { (1, 0) } else { (0, 1) };
    let turn = sheet.period[axis].ok_or("a loop runs round a direction that is not periodic")?;
    // Work as if the winding direction were u.
    let swap = |p: (f64, f64)| if swapped { (p.1, p.0) } else { p };
    let swap_nodes = |lp: Vec<BNode>| -> Vec<BNode> {
        lp.into_iter()
            .map(|n| BNode {
                uv: swap(n.uv),
                ..n
            })
            .collect()
    };
    let mut loops: Vec<Vec<BNode>> = Vec::with_capacity(2);
    for lp in winding {
        let mut lp = swap_nodes(lp);
        if lp[lp.len() - 1].uv.0 < lp[0].uv.0 {
            lp.reverse();
        }
        // Once round and back to its start: the last point is the first a turn on.
        let (first, last) = (lp[0], lp[lp.len() - 1]);
        if !(first.key.is_some() && first.key == last.key) {
            return Err("a loop running round the surface does not return to its start".into());
        }
        lp.pop();
        dedup_consecutive(&mut lp, &|a, b| {
            along_collapsed(&([None; 2], [None; 2]), a, b)
        });
        if lp.len() < 2 {
            return Err("a loop running round the surface collapses".into());
        }
        loops.push(lp);
    }
    let holes: Vec<Vec<BNode>> = holes.into_iter().map(swap_nodes).collect();
    let span = |lp: &[BNode]| {
        lp.iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| {
                (lo.min(p.uv.0), hi.max(p.uv.0))
            })
    };
    // The point of a loop nearest the line u = c, by whole turns.
    let nearest_point = |lp: &[BNode], c: f64| {
        let mut best = (f64::INFINITY, 0, 0.0);
        for (k, p) in lp.iter().enumerate() {
            let shift = turn * ((c - p.uv.0) / turn).round();
            let d = (p.uv.0 + shift - c).abs();
            if d < best.0 {
                best = (d, k, shift);
            }
        }
        (best.1, best.2)
    };
    // Candidate cuts, spread over the turn at an angle no modelled symmetry is likely to share.
    let margin = 1e-6 * turn;
    let cut = (0..37)
        .map(|j| 0.123_456_789 * turn / TAU + turn * j as f64 / 37.0)
        .find_map(|c| {
            let ends = [nearest_point(&loops[0], c), nearest_point(&loops[1], c)];
            let us = [0, 1].map(|i| loops[i][ends[i].0].uv.0 + ends[i].1);
            let (lo, hi) = (us[0].min(us[1]), us[0].max(us[1]));
            if hi - lo > 0.25 * turn {
                return None;
            }
            // Each loop crosses the cut's span once (no fold back across it).
            let once = loops.iter().all(|lp| {
                let n = lp.len();
                let mut count = 0;
                for i in 0..n {
                    let a = lp[i].uv.0;
                    let b = if i + 1 < n {
                        lp[i + 1].uv.0
                    } else {
                        lp[0].uv.0 + turn
                    };
                    for line in [lo - margin, hi + margin] {
                        count += turn_index(a, line, turn).abs_diff(turn_index(b, line, turn));
                    }
                }
                count == 2
            });
            let clear = holes.iter().all(|h| {
                let (hlo, hhi) = span(h);
                // The hole moved to start just after the cut must end before its next turn.
                let k = ((hi + margin - hlo) / turn).floor() + 1.0;
                hhi + k * turn < lo + turn - margin
            });
            (once && clear).then_some(ends)
        })
        .ok_or("no parameter line crosses each of its periodic loops once and misses its holes")?;

    // Each loop from its cut point once round, the end a turn on from the start.
    let rotated: Vec<Vec<BNode>> = [0, 1]
        .map(|i| {
            let (lp, (k, shift)) = (&loops[i], cut[i]);
            let n = lp.len();
            (0..=n)
                .map(|m| {
                    let p = lp[(k + m) % n];
                    let wraps = if k + m >= n { turn } else { 0.0 };
                    BNode {
                        uv: (p.uv.0 + shift + wraps, p.uv.1),
                        ..p
                    }
                })
                .collect()
        })
        .into_iter()
        .collect();
    let (a, b) = (&rotated[0], &rotated[1]);
    // The cut, from a's start to b's start, and the same a turn on. Both sides are one curve
    // in space: each point is one vertex.
    let line: Vec<BNode> = straight_side(
        sheet,
        Some(scale),
        swap(a[0].uv),
        swap(b[0].uv),
        deflection,
        angular,
    )
    .into_iter()
    .enumerate()
    .map(|(k, uv)| {
        let uv = swap(uv);
        let point = sheet.value(swap(uv).0, swap(uv).1);
        BNode {
            uv,
            point,
            key: Some(Key::Cut(k)),
        }
    })
    .collect();
    let on = |n: &BNode| BNode {
        uv: (n.uv.0 + turn, n.uv.1),
        ..*n
    };
    let mut band: Vec<BNode> = a.clone();
    // a ends a turn on from its start: along the cut to b's end, then back along b.
    band.extend(line.iter().map(on));
    band.extend(b.iter().rev());
    // b starts on the cut: back along it to a's start.
    band.extend(line.iter().rev());

    let mut polygons = vec![band];
    for hole in holes {
        // Into the band by whole turns round, then by whole periods across if that is periodic
        // too.
        let (lo, _) = span(&hole);
        let k = ((a[0].uv.0 - lo) / turn).ceil();
        let shifted: Vec<BNode> = hole
            .into_iter()
            .map(|n| BNode {
                uv: (n.uv.0 + k * turn, n.uv.1),
                ..n
            })
            .collect();
        polygons.push(place_hole(
            &polygons[0],
            shifted,
            [None, sheet.period[other]],
        )?);
    }
    Ok(polygons
        .into_iter()
        .map(|p| {
            p.into_iter()
                .map(|n| BNode {
                    uv: swap(n.uv),
                    ..n
                })
                .collect()
        })
        .collect())
}

/// The points strictly between `a` and `b` along the straight parameter line joining them (a
/// cut, or a pole's closing line), sampled and thinned on the surface like a boundary edge and,
/// given the triangulation's `scale`, divided no coarser than its spacing.
fn straight_side(
    sheet: &Sheet<'_>,
    scale: Option<(f64, f64)>,
    a: (f64, f64),
    b: (f64, f64),
    deflection: f64,
    angular: f64,
) -> Vec<(f64, f64)> {
    let uv: Vec<Option<(f64, f64)>> = (0..=CUT_SAMPLES)
        .map(|i| {
            let t = i as f64 / CUT_SAMPLES as f64;
            Some((a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1)))
        })
        .collect();
    let space: Vec<V3> = uv
        .iter()
        .flatten()
        .map(|&(u, v)| sheet.value(u, v))
        .collect();
    let normals = NormalSamples::Sampled(
        uv.iter()
            .flatten()
            .map(|&(u, v)| sheet.normal(u, v))
            .collect(),
    );
    let on = [OnSurface {
        native_uv: None,
        sheet: *sheet,
        uv: &uv,
        normals: &normals,
    }];
    let mut kept = thin(&space, &[], &[], &on, deflection, Some(angular));
    if let Some((su, sv)) = scale
        && !matches!(sheet.surface, Surface::Plane { .. })
    {
        let length = ((b.0 - a.0) * su).hypot((b.1 - a.1) * sv);
        let pieces = (length.round() as usize).clamp(1, CUT_SAMPLES);
        kept.extend((1..pieces).map(|m| (m * CUT_SAMPLES + pieces / 2) / pieces));
        kept.sort_unstable();
        kept.dedup();
    }
    kept[1..kept.len() - 1]
        .iter()
        // Every sample of the line has parameters (built above).
        .filter_map(|&k| uv[k])
        .collect()
}

/// Which turn `u` is on, counting turns of length `turn` from `cut`: `u` lies in
/// `[cut + k turn, cut + (k + 1) turn)`.
fn turn_index(u: f64, cut: f64, turn: f64) -> i64 {
    ((u - cut) / turn).floor() as i64
}

/// Per-parameter scale factors for the triangulation's coordinates: the reciprocal of the
/// spacing each parameter needs to meet the deflections, so a needed triangle is about one unit
/// across either way and the Delaunay triangulation lays its edges along the directions the
/// surface does not bend in (a cylinder's rulings) instead of across them.
///
/// The spacing along a parameter is the least of what the angular deflection allows (the
/// normal's turning rate), what the chordal deflection allows (the second derivative), and the
/// face's extent in it; rates are root-mean-square over a grid on the box of `points` (the
/// face's boundary), measured by finite differences. A plane is left unscaled.
fn parameter_scale(
    sheet: &Sheet<'_>,
    points: &[(f64, f64)],
    deflection: f64,
    angular: f64,
) -> Result<(f64, f64), String> {
    if matches!(sheet.surface, Surface::Plane { .. }) {
        return Ok((1.0, 1.0));
    }
    let (mut u0, mut u1, mut v0, mut v1) = (
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
    );
    for &(u, v) in points {
        (u0, u1, v0, v1) = (u0.min(u), u1.max(u), v0.min(v), v1.max(v));
    }
    let (eu, ev) = (u1 - u0, v1 - v0);
    if !(eu > 0.0 && ev > 0.0 && eu.is_finite() && ev.is_finite()) {
        return Err("its boundary spans no area in parameter space".into());
    }
    // Squared speed, turning rate of the normal and second derivative, per parameter.
    let n = 5;
    let (mut speed, mut turn, mut bend) = ([0.0_f64; 2], [0.0_f64; 2], [0.0_f64; 2]);
    let mut samples = 0;
    // Cylinder normals and radial coordinates depend only on the angle.
    // Keep exceptional arithmetic and explicitly wrapped charts on the old path.
    let cylinder = match sheet.surface {
        Surface::Cylinder { frame, radius }
            if sheet.wrap == [None, None]
                && [u0, u1, v0, v1, *radius]
                    .iter()
                    .chain(&frame.origin)
                    .chain(&frame.x)
                    .chain(&frame.y)
                    .chain(&frame.z)
                    .all(|x| x.abs() < 1e25) =>
        {
            Some((frame, *radius))
        }
        _ => None,
    };
    for i in 0..n {
        let u = u0 + eu * (i as f64 + 0.5) / n as f64;
        let h = 1e-4 * eu;
        let us = [u + -h, u, u + h];
        let row = cylinder.map(|(frame, radius)| {
            let radial = us.map(|u| [radius * u.cos(), radius * u.sin()]);
            let normals = us.map(|u| sheet.normal(u, 0.));
            (frame, radial, normals)
        });
        let value = |slot: usize, v| match &row {
            Some((frame, radial, _)) => frame.to_world([radial[slot][0], radial[slot][1], v]),
            None => sheet.value(us[slot], v),
        };
        let normal = |slot: usize, v| match &row {
            Some((_, _, normals)) => normals[slot],
            None => sheet.normal(us[slot], v),
        };
        for j in 0..n {
            let v = v0 + ev * (j as f64 + 0.5) / n as f64;
            let centre = value(1, v);
            if normal(1, v).is_none() {
                continue;
            }
            samples += 1;
            for (axis, h) in [(0, 1e-4 * eu), (1, 1e-4 * ev)] {
                let at = |t: f64| if axis == 0 { (u + t, v) } else { (u, v + t) };
                let (a, b) = (at(-h), at(h));
                let (left, right) = if axis == 0 { (0, 2) } else { (1, 1) };
                let (pa, pb) = (value(left, a.1), value(right, b.1));
                let first = geom::dist(pa, pb) / (2.0 * h);
                speed[axis] += first * first;
                let second = geom::scale(
                    geom::sub(geom::add(pa, pb), geom::scale(centre, 2.0)),
                    1.0 / (h * h),
                );
                bend[axis] += geom::dot(second, second);
                if let (Some(na), Some(nb)) = (normal(left, a.1), normal(right, b.1)) {
                    let rate = geom::norm(geom::sub(nb, na)) / (2.0 * h);
                    turn[axis] += rate * rate;
                }
            }
        }
    }
    if samples == 0 {
        return Err("its surface has no normal over the face".into());
    }
    let rms = |x: [f64; 2], axis: usize| (x[axis] / samples as f64).sqrt();
    let spacing = |axis: usize, extent: f64| {
        let (turn, bend) = (rms(turn, axis), rms(bend, axis));
        let mut h = extent;
        if turn > 0.0 {
            h = h.min(angular / turn);
        }
        if bend > 0.0 {
            h = h.min((8.0 * deflection / bend).sqrt());
        }
        h
    };
    let (mut hu, mut hv) = (spacing(0, eu), spacing(1, ev));
    // A triangle long along a curved direction and short across it stands askew of the surface
    // (its long side's sag tilts it by about sag / height): the long side is held to a sag of
    // half the angular deflection times the short side.
    let (su, sv) = (rms(speed, 0), rms(speed, 1));
    if su > 0.0 && sv > 0.0 {
        let (lu, lv) = (hu * su, hv * sv);
        let (ku, kv) = (rms(turn, 0) / su, rms(turn, 1) / sv);
        if lu > lv && ku > 0.0 {
            hu = hu.min((4.0 * angular * lv / ku).sqrt() / su);
        } else if lv > lu && kv > 0.0 {
            hv = hv.min((4.0 * angular * lu / kv).sqrt() / sv);
        }
    }
    if hu > 0.0 && hv > 0.0 && hu.is_finite() && hv.is_finite() {
        Ok((1.0 / hu, 1.0 / hv))
    } else {
        Err("its surface has no usable parameter speed over the face".into())
    }
}

/// A triangulation vertex: its scaled position, parameters, point and normal on the surface,
/// and its identity if it is a boundary point.
#[derive(Clone, Copy, Debug)]
struct Node {
    position: Point2<f64>,
    uv: (f64, f64),
    /// The surface's point at `uv`: what refinement judges the triangles by.
    point: V3,
    /// Where the mesh puts the vertex: `point`, but a boundary point's edge position (off the
    /// surface by the edge's gap to it, which refinement must not chase: a triangle beside a
    /// side whose points stand off the surface leans however near the side its third point
    /// comes, and splitting it toward the side only folds it).
    out: V3,
    normal: Option<V3>,
    key: Option<Key>,
}

impl HasPosition for Node {
    type Scalar = f64;
    fn position(&self) -> Point2<f64> {
        self.position
    }
}

/// A central projection of a spherical cap. The signed area of a projected
/// triangle has the same sign as its spatial orientation about the sphere.
/// This keeps narrow triangles along a curved trim from folding in UV.
#[derive(Clone, Copy)]
struct SphereChart {
    frame: geom::Frame,
    radius: f64,
}

impl SphereChart {
    fn new(part: &Part, face: usize, polygons: &[Vec<BNode>]) -> Option<Self> {
        let Surface::Sphere { frame, radius } = part.faces[face].surface else {
            return None;
        };
        // The same boundary can enclose the complementary region of a sphere.
        if part.face_mass(face)?[0] >= TAU * radius * radius {
            return None;
        }
        let points = || polygons.iter().flatten();
        if points().any(|n| matches!(n.key, Some(Key::Cut(_) | Key::Side(_)))) {
            return None;
        }
        let radial = |n: &BNode| geom::sub(n.point, frame.origin);
        let z = geom::unit(points().map(radial).fold([0.; 3], geom::add))?;
        if points().any(|n| geom::dot(radial(n), z) <= 0.25 * radius) {
            return None;
        }
        let across = if z[0].abs() < 0.9 {
            [1., 0., 0.]
        } else {
            [0., 1., 0.]
        };
        let x = geom::unit(geom::cross(across, z))?;
        let y = if frame.direct() {
            geom::cross(z, x)
        } else {
            geom::cross(x, z)
        };
        Some(Self {
            frame: geom::Frame {
                origin: frame.origin,
                x,
                y,
                z,
            },
            radius,
        })
    }

    fn project(self, point: V3) -> Point2<f64> {
        let [x, y, z] = self.frame.to_local(point);
        Point2::new(self.radius * x / z, self.radius * y / z)
    }
}

/// A cone face that reaches its apex, unrolled into the plane about the apex: a point `d` along
/// its generator from the apex at angle `u` round the axis lies at distance `d`, angle
/// `u sin(semi-angle)`. The unrolling is an isometry, so the triangulation is Delaunay in the
/// cone's own lengths. Scaled parameters stretch the apex, where the parameter line `v` = apex
/// is one point, into a line: triangles fanning from near it ran a millimetre or more up a
/// generator and folded in space (NIST stc_06 and stc_10's drill-point cones, #510).
/// Counter-clockwise here is counter-clockwise in (u, v).
#[derive(Clone, Copy)]
struct ConeChart {
    apex: f64,
    /// The face's side of the apex in `v`: 1 or -1.
    side: f64,
    sine: f64,
    /// Whether `y` is negated to keep counter-clockwise in (u, v).
    mirror: bool,
}

impl ConeChart {
    fn new(part: &Part, face: usize, polygons: &[Vec<BNode>]) -> Option<Self> {
        let Surface::Cone {
            radius, semi_angle, ..
        } = part.faces[face].surface
        else {
            return None;
        };
        let sine = semi_angle.sin();
        if !(sine.abs() > 1e-6 && sine.abs() < 1.0 - 1e-6) {
            return None;
        }
        let apex = -radius / sine;
        let points = || polygons.iter().flatten();
        // Only a face whose boundary runs to the apex.
        if !points().any(|n| matches!(n.key, Some(Key::Pole(..)))) {
            return None;
        }
        let side = points().map(|n| n.uv.1 - apex).sum::<f64>().signum();
        // The face must lie on one side of the apex.
        if side == 0.0 || points().any(|n| (n.uv.1 - apex) * side < -1e-9 * (1.0 + apex.abs())) {
            return None;
        }
        // (d cos θ, d sin θ), d = side (v - apex), θ = sine u, turns (u, v) by the sign of
        // -side sine: mirrored where that is negative.
        Some(Self {
            apex,
            side,
            sine,
            mirror: side * sine > 0.0,
        })
    }

    fn project(self, (u, v): (f64, f64)) -> Point2<f64> {
        let d = (self.side * (v - self.apex)).max(0.0);
        let (sin, cos) = (self.sine * u).sin_cos();
        let y = d * sin;
        Point2::new(d * cos, if self.mirror { -y } else { y })
    }

    /// The parameters at `p`, `u` on the turn nearest `hint`.
    fn parameters(self, p: Point2<f64>, hint: f64) -> (f64, f64) {
        let y = if self.mirror { -p.y } else { p.y };
        let d = p.x.hypot(y);
        let theta = y.atan2(p.x);
        let turn = TAU / self.sine.abs();
        let u = theta / self.sine;
        let u = u + ((hint - u) / turn).round() * turn;
        (u, self.apex + self.side * d)
    }
}

/// Twice the signed area of (a, b, c): positive counter-clockwise.
fn orient(a: Point2<f64>, b: Point2<f64>, c: Point2<f64>) -> f64 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

/// Whether four points lie on one circle, to [`COCIRCULAR`] of the in-circle determinant's
/// terms.
fn cocircular(p: [Point2<f64>; 4]) -> bool {
    let d = p[3];
    let [(ax, ay), (bx, by), (cx, cy)] = [p[0], p[1], p[2]].map(|q| (q.x - d.x, q.y - d.y));
    let lift = |x: f64, y: f64| x * x + y * y;
    let (al, bl, cl) = (lift(ax, ay), lift(bx, by), lift(cx, cy));
    let det = al * (bx * cy - cx * by) + bl * (cx * ay - ax * cy) + cl * (ax * by - bx * ay);
    let terms = al * ((bx * cy).abs() + (cx * by).abs())
        + bl * ((cx * ay).abs() + (ax * cy).abs())
        + cl * ((ax * by).abs() + (bx * ay).abs());
    det.abs() <= COCIRCULAR * terms
}

type MeshSample = ((u64, u64), V3);

/// The surface's point at `uv`, cached per triangulation face (checked by its parameters).
fn mesh_sample(
    cache: &mut [Option<MeshSample>],
    index: usize,
    sheet: Sheet<'_>,
    uv: (f64, f64),
) -> V3 {
    let key = (uv.0.to_bits(), uv.1.to_bits());
    let Some(slot) = cache.get_mut(index) else {
        return sheet.value(uv.0, uv.1);
    };
    if let Some((previous, point)) = *slot
        && previous == key
    {
        return point;
    }
    let point = sheet.value(uv.0, uv.1);
    *slot = Some((key, point));
    point
}

struct Mesher<'a> {
    surface: Sheet<'a>,
    scale: (f64, f64),
    sphere: Option<SphereChart>,
    cone: Option<ConeChart>,
    cdt: ConstrainedDelaunayTriangulation<Node>,
    /// The constraints an odd number of polygon sides lie on: crossing one changes between
    /// inside and outside. Two sides on one line (a cap's seam in `SphereChart`) change nothing,
    /// though the line is still a boundary (#735).
    odd_constraints: HashSet<FixedUndirectedEdgeHandle, FxBuild>,
    node_evaluation: Option<Box<std::cell::RefCell<crate::nurbs::SurfaceEvaluation<'a>>>>,
    /// The sides of constant v of a B-spline surface closed in u that collapse to a point
    /// (`collapsed_lines`), with its parameter ranges: the normal there is taken just inside.
    collapsed: Option<(Collapsed, (f64, f64, f64, f64))>,
    /// On a B-spline surface closed both ways, its pole lines (`pole_lines`), the mean v of the
    /// face's boundary points, and a millionth of the v range: on a line the normal is taken that
    /// far toward the face's side of it (the side of that mean), as `collapsed`'s is (#689).
    pole_step: Option<(Vec<f64>, f64, f64)>,
    /// Per triangulation face and side, the last tie test `triangles` made there: the four
    /// vertices it tested and whether they tied. Refinement asks for the triangles every round
    /// and most sides keep their four vertices from one round to the next (#409).
    ties: std::cell::RefCell<Vec<[TieTest; 3]>>,
}

impl<'a> Mesher<'a> {
    /// The constrained triangulation of the polygons' points and sides; `Err` when a side
    /// crosses another (the boundary crosses itself in parameter space) or two boundary points
    /// fall on one place in parameter space.
    fn new(
        surface: Sheet<'a>,
        scale: (f64, f64),
        polygons: &[Vec<BNode>],
        deflection: f64,
        sphere: Option<SphereChart>,
        cone: Option<ConeChart>,
    ) -> Result<Self, String> {
        let mut mesher = Mesher {
            surface,
            scale,
            sphere,
            cone,
            cdt: ConstrainedDelaunayTriangulation::new(),
            odd_constraints: HashSet::default(),
            node_evaluation: match surface.surface {
                Surface::Freeform { surface, .. } => Some(Box::new(std::cell::RefCell::new(
                    crate::nurbs::SurfaceEvaluation::new(surface),
                ))),
                _ => None,
            },
            collapsed: match surface.surface {
                Surface::Freeform { surface: nurbs, .. } => {
                    let lines = collapsed_lines(&surface);
                    let mut ends = [None; 2];
                    let (_, _, v0, _) = nurbs.domain();
                    for (v, _) in lines {
                        ends[usize::from(v != v0)] = Some(v);
                    }
                    (ends != [None; 2]).then(|| (([None; 2], ends), nurbs.domain()))
                }
                _ => None,
            },
            pole_step: match surface.surface {
                Surface::Freeform { surface: nurbs, .. } => {
                    let lines = pole_lines(&surface);
                    let count = polygons.iter().map(Vec::len).sum::<usize>();
                    let mean =
                        polygons.iter().flatten().map(|n| n.uv.1).sum::<f64>() / count as f64;
                    let (_, _, v0, v1) = nurbs.domain();
                    (!lines.is_empty() && count > 0).then_some((lines, mean, 1e-6 * (v1 - v0)))
                }
                _ => None,
            },
            ties: Default::default(),
        };
        // Constraint insertion does not create vertices here: crossings are
        // refused, and all boundary vertices are inserted explicitly. Keep
        // their exact positions to avoid a second triangulation walk before
        // each insertion. Signed zeros denote the same triangulation point.
        let mut inserted =
            std::collections::HashMap::with_capacity(polygons.iter().map(Vec::len).sum());
        // A plane's partials are the same frame axes for every parameter.
        // Boundary points are pinned below; their discarded surface value is
        // not needed to construct a planar triangulation position.
        let plane_normal =
            matches!(surface.surface, Surface::Plane { .. }).then(|| surface.normal(0.0, 0.0));
        for polygon in polygons {
            let mut handles = Vec::with_capacity(polygon.len());
            for b in polygon {
                let mut node = if let Some(normal) = plane_normal {
                    let flush = |x: f64| if x.abs() < 1e-30 { 0.0 } else { x };
                    Node {
                        position: Point2::new(flush(b.uv.0 * scale.0), flush(b.uv.1 * scale.1)),
                        uv: b.uv,
                        point: b.point,
                        out: b.point,
                        normal,
                        key: b.key,
                    }
                } else {
                    Node {
                        out: b.point,
                        key: b.key,
                        ..mesher.node(b.uv)
                    }
                };
                if let Some(sphere) = sphere {
                    node.position = sphere.project(b.point);
                }
                if let Some(cone) = cone {
                    node.position = cone.project(b.uv);
                }
                let position = [node.position.x, node.position.y];
                let key = position.map(|x| if x == 0. { 0 } else { x.to_bits() });
                let existing = if position.iter().all(|x| x.is_finite()) {
                    inserted.get(&key).copied()
                } else {
                    mesher.cdt.locate_vertex(node.position).map(|v| v.fix())
                };
                if let Some(existing) = existing {
                    let existing = mesher.cdt.vertex(existing);
                    let data = existing.data();
                    // Two loops touching at a point (each with its own vertex there) meet at
                    // one triangulation vertex; any other two points in one place cross.
                    let touching = data.key.is_some()
                        && node.key.is_some()
                        && geom::dist(data.out, node.out) <= 1e-6 * deflection;
                    if data.key != node.key && !touching {
                        return Err(CROSSES.into());
                    }
                    handles.push(existing.fix());
                    continue;
                }
                let handle = mesher
                    .insert(node)
                    .map_err(|e| format!("a boundary point cannot be triangulated ({e:?})"))?;
                inserted.insert(key, handle);
                handles.push(handle);
            }
            for i in 0..handles.len() {
                let (a, b) = (handles[i], handles[(i + 1) % handles.len()]);
                if a == b {
                    continue;
                }
                let edges = mesher.cdt.try_add_constraint(a, b);
                if edges.is_empty() {
                    return Err(CROSSES.into());
                }
                for edge in edges {
                    let edge = edge.as_undirected();
                    if !mesher.odd_constraints.remove(&edge) {
                        mesher.odd_constraints.insert(edge);
                    }
                }
            }
        }
        Ok(mesher)
    }

    /// `node` inserted at a place without a vertex. On a constraint, it splits the constraint
    /// (the only way a new vertex has constraints), and both halves count the sides the whole
    /// did. One half keeps the whole's handle.
    fn insert(&mut self, node: Node) -> Result<FixedVertexHandle, InsertionError> {
        let vertex = self.cdt.insert(node)?;
        let halves = || {
            let edges = self.cdt.vertex(vertex).out_edges();
            edges
                .map(|e| e.as_undirected())
                .filter(|e| e.is_constraint_edge())
                .map(|e| e.fix())
        };
        if halves().any(|half| self.odd_constraints.contains(&half)) {
            let halves: Vec<_> = halves().collect();
            self.odd_constraints.extend(halves);
        }
        Ok(vertex)
    }

    fn node(&self, uv: (f64, f64)) -> Node {
        // spade refuses coordinates nearer zero than about 1e-38 (but not zero itself).
        let flush = |x: f64| if x.abs() < 1e-30 { 0.0 } else { x };
        let (point, normal) = if let Some(evaluator) = &self.node_evaluation {
            let (u, v) = self.surface.wrapped(uv.0, uv.1);
            let (point, du, dv) = evaluator.borrow_mut().mesh_point_and_partials(u, v);
            let inside = self
                .collapsed
                .and_then(|(collapsed, domain)| inside_collapsed(&collapsed, domain, (u, v)));
            let inside = inside.or_else(|| {
                let (lines, mean, h) = self.pole_step.as_ref()?;
                lines
                    .iter()
                    .any(|&c| (self.surface.nearest(uv.1, c, 1) - c).abs() <= 1e-9)
                    .then(|| self.surface.wrapped(uv.0, uv.1 + h.copysign(mean - uv.1)))
            });
            let (du, dv) = match inside {
                Some((a, b)) => {
                    let (_, du, dv) = evaluator.borrow_mut().mesh_point_and_partials(a, b);
                    (du, dv)
                }
                None => (du, dv),
            };
            (point, geom::unit(geom::cross(du, dv)))
        } else {
            (
                self.surface.value(uv.0, uv.1),
                self.surface.normal(uv.0, uv.1),
            )
        };
        let position = match (self.sphere, self.cone) {
            (Some(s), _) => s.project(point),
            (None, Some(c)) => c.project(uv),
            (None, None) => Point2::new(uv.0 * self.scale.0, uv.1 * self.scale.1),
        };
        Node {
            position: Point2::new(flush(position.x), flush(position.y)),
            uv,
            point,
            out: point,
            normal,
            key: None,
        }
    }

    fn mean_uv(&self, nodes: &[Node]) -> (f64, f64) {
        let n = nodes.len() as f64;
        let hint = (
            nodes.iter().map(|p| p.uv.0).sum::<f64>() / n,
            nodes.iter().map(|p| p.uv.1).sum::<f64>() / n,
        );
        self.sphere
            .and_then(|s| {
                let x = nodes.iter().map(|p| p.position.x).sum::<f64>() / n;
                let y = nodes.iter().map(|p| p.position.y).sum::<f64>() / n;
                let p = s.frame.to_world([x, y, s.radius]);
                let (u, v) = self.surface.surface.parameters(p, None)?;
                Some((geom::nearest_turn(u, hint.0), v))
            })
            .or_else(|| {
                let c = self.cone?;
                let x = nodes.iter().map(|p| p.position.x).sum::<f64>() / n;
                let y = nodes.iter().map(|p| p.position.y).sum::<f64>() / n;
                Some(c.parameters(Point2::new(x, y), hint.0))
            })
            .unwrap_or(hint)
    }

    /// The inside triangles, each counter-clockwise from its earliest-inserted vertex. Delaunay
    /// with ties decided by insertion order, not by the positions' last bits: a non-constraint
    /// edge between two inside triangles whose four points are cocircular (to [`COCIRCULAR`]) is
    /// the diagonal that avoids the earliest of the four (as if that point were lifted a hair
    /// off the circle, which keeps the choice consistent where more than four points share a
    /// circle). Insertion order follows the boundary polygons and then refinement's sorted
    /// points, so it is the same on every target.
    ///
    /// One pass over the triangulation: the faces inside the polygons are flooded from the
    /// convex hull (crossing a constraint an odd number of polygon sides lie on toggles inside
    /// and outside; an even number, such as a seam walked both ways, does not), and each
    /// inside face's corners and tied sides are read as it is reached. Refinement calls this
    /// every round on faces of tens of thousands of triangles (#409): a side whose four
    /// vertices were tested before keeps its answer, and the neighbour across a side is looked
    /// up only where a tie is flipped.
    ///
    /// A triangle whose slot `settled` holds its corners (counter-clockwise from the earliest)
    /// is left out: refinement settled it in an earlier round and it has not changed since.
    fn triangles(&self, settled: &[Option<[usize; 3]>]) -> Vec<Triangle> {
        let n = self.cdt.num_all_faces();
        // Per face: 0 not yet reached, 1 outside, 2 inside.
        const OUTSIDE: u8 = 1;
        const INSIDE: u8 = 2;
        let mut state = vec![0u8; n];
        let none = FixedVertexHandle::from_index(0);
        let mut corners = vec![[none; 3]; n];
        let mut boundary = vec![[false; 3]; n];
        let position = |v: FixedVertexHandle| self.cdt.vertex(v).data().position;
        // Whether the side from a to b, with c beyond it in its triangle and d in the other,
        // is a tie whose diagonal must move off the earliest of the four.
        let flips = |a: FixedVertexHandle,
                     b: FixedVertexHandle,
                     c: FixedVertexHandle,
                     d: FixedVertexHandle| {
            a.index().min(b.index()) < c.index().min(d.index())
                && cocircular([a, b, c, d].map(position))
                && orient(position(c), position(a), position(d)) > 0.0
                && orient(position(d), position(b), position(c)) > 0.0
        };
        let toggled =
            |here: bool, constraint: bool| if here != constraint { INSIDE } else { OUTSIDE };
        let mut queue = VecDeque::new();
        for edge in self.cdt.convex_hull() {
            let toggles = self.odd_constraints.contains(&edge.as_undirected().fix());
            for side in [edge, edge.rev()] {
                if let Some(face) = side.face().as_inner() {
                    let index = face.fix().index();
                    if state[index] == 0 {
                        state[index] = toggled(false, toggles);
                        queue.push_back(face.fix());
                    }
                }
            }
        }
        let mut ties = self.ties.borrow_mut();
        ties.resize(n, [([u32::MAX; 4], false); 3]);
        let mut work = Vec::new();
        while let Some(fixed) = queue.pop_front() {
            let face = self.cdt.face(fixed);
            let t = fixed.index();
            let here = state[t] == INSIDE;
            let edges = face.adjacent_edges();
            let mut across = [None; 3];
            for (k, edge) in edges.into_iter().enumerate() {
                let undirected = edge.as_undirected();
                let constraint = undirected.is_constraint_edge();
                let next = edge.rev().face().as_inner();
                if let Some(next) = next {
                    let index = next.fix().index();
                    if state[index] == 0 {
                        let toggles =
                            constraint && self.odd_constraints.contains(&undirected.fix());
                        state[index] = toggled(here, toggles);
                        queue.push_back(next.fix());
                    }
                    across[k] = Some(index);
                }
                if here {
                    corners[t][k] = edge.from().fix();
                    boundary[t][k] = constraint;
                }
            }
            if !here {
                continue;
            }
            for k in 0..3 {
                // Each side once, from the lower-numbered of its two triangles.
                let [a, b, c] = [0, 1, 2].map(|i| corners[t][(k + i) % 3]);
                if !boundary[t][k]
                    // The tie test's first condition, before the far corner is looked up.
                    && a.index().min(b.index()) < c.index()
                    && across[k].is_some_and(|g| g > t && state[g] == INSIDE)
                    && let Some(d) = edges[k].rev().opposite_vertex()
                    && {
                        let four = [a, b, c, d.fix()].map(|v| v.index() as u32);
                        let (tested, tied) = &mut ties[t][k];
                        if *tested != four {
                            TIE_WORK.with(|n| n.set(n.get() + 1));
                            *tested = four;
                            *tied = flips(a, b, c, d.fix());
                        }
                        *tied
                    }
                {
                    work.push((t, k));
                }
            }
        }
        // In the order a scan by face index finds them.
        work.sort_unstable();
        // Across each side (from corner k to k + 1): the inside triangle and its side there.
        // A side no flip has moved is read from the triangulation (its corners are still the
        // triangulation's); one a flip has moved is kept here.
        let mut moved: HashMap<(usize, usize), Option<(usize, usize)>, FxBuild> =
            HashMap::default();
        let across = |moved: &HashMap<(usize, usize), Option<(usize, usize)>, FxBuild>,
                      corners: &[[FixedVertexHandle; 3]],
                      t: usize,
                      k: usize| {
            if let Some(&other) = moved.get(&(t, k)) {
                return other;
            }
            TIE_WORK.with(|n| n.set(n.get() + 1));
            let rev = self
                .cdt
                .get_edge_from_neighbors(corners[t][k], corners[t][(k + 1) % 3])?
                .rev();
            let g = rev.face().as_inner()?;
            if state[g.fix().index()] != INSIDE {
                return None;
            }
            let slot = g
                .adjacent_edges()
                .iter()
                .position(|e| e.fix() == rev.fix())?;
            Some((g.fix().index(), slot))
        };
        // Flips towards the triangulation of the points with the earliest lifted a hair: it
        // is unique, so the order they are tried in does not matter. The cap guards against
        // tolerance edge cases.
        let mut budget = 4 * work.len() + 16;
        while let Some((t1, k1)) = work.pop() {
            let Some((t2, k2)) = across(&moved, &corners, t1, k1) else {
                continue;
            };
            if boundary[t1][k1] || budget == 0 {
                continue;
            }
            let [a, b, c] = [0, 1, 2].map(|i| corners[t1][(k1 + i) % 3]);
            let d = corners[t2][(k2 + 2) % 3];
            if !flips(a, b, c, d) {
                continue;
            }
            budget -= 1;
            // (a, b, c) and (b, a, d) become (c, a, d) and (d, b, c).
            let outer =
                |t: usize, k: usize| (across(&moved, &corners, t, k % 3), boundary[t][k % 3]);
            let sides = [
                (t1, 0, outer(t1, k1 + 2)), // c -> a
                (t1, 1, outer(t2, k2 + 1)), // a -> d
                (t2, 0, outer(t2, k2 + 2)), // d -> b
                (t2, 1, outer(t1, k1 + 1)), // b -> c
            ];
            corners[t1] = [c, a, d];
            corners[t2] = [d, b, c];
            for (t, k, (other, edge)) in sides {
                moved.insert((t, k), other);
                boundary[t][k] = edge;
                if let Some((u, j)) = other {
                    moved.insert((u, j), Some((t, k)));
                }
                work.push((t, k));
            }
            moved.insert((t1, 2), Some((t2, 2)));
            moved.insert((t2, 2), Some((t1, 2)));
            boundary[t1][2] = false;
            boundary[t2][2] = false;
        }
        let mut triangles = Vec::new();
        for t in 0..n {
            if state[t] != INSIDE {
                continue;
            }
            let (v, e) = (corners[t], boundary[t]);
            let first = (0..3).min_by_key(|&k| v[k].index()).unwrap_or(0);
            let turn = |k: usize| (first + k) % 3;
            let v = [v[turn(0)], v[turn(1)], v[turn(2)]];
            if settled.get(t).copied().flatten() == Some(v.map(|v| v.index())) {
                continue;
            }
            triangles.push((v, [e[turn(0)], e[turn(1)], e[turn(2)]], t));
        }
        triangles
    }

    /// A triangle's sides (from corner k to k + 1), given its corners' nodes: their vertex
    /// pair, whether a constraint (the boundary), their ends and the opposite corner.
    fn sides<'n>((tri, boundary, _): &Triangle, nodes: &'n [Node; 3]) -> [Side<'n>; 3] {
        std::array::from_fn(|k| {
            let (a, b) = (tri[k].index(), tri[(k + 1) % 3].index());
            (
                (a.min(b), a.max(b)),
                boundary[k],
                &nodes[k],
                &nodes[(k + 1) % 3],
                &nodes[(k + 2) % 3],
            )
        })
    }

    /// Inserts edge midpoints and centroids until every inside triangle meets the deflections,
    /// or a cap stops it, or a round inserts nothing. Returns how it stopped: [`Refined::Far`]
    /// when [`MAX_VERTICES`] stopped it while that round's judging still found the surface more
    /// than [`FAR_OFF`] deflections from an edge or triangle (a twisted sweep that would need
    /// millions of points: its capped mesh folds over up to half its area, #638).
    ///
    /// An edge is split at its parameter midpoint when the surface there strays from it by more
    /// than the chordal deflection, or when the normals at its ends differ by more than the
    /// angular deflection (only for an edge longer than the chordal deflection: near a singular
    /// point the normal turns fast however short the edge). A triangle none of whose edges is
    /// split is refined when the surface near its centroid strays from it by more than the
    /// chordal deflection, or when its own normal leans from the surface's at a corner by more
    /// than the angular deflection (a thin triangle across a curve can meet the chordal test
    /// and still stand askew, overstating the area: the Schwarz lantern); it is split along its
    /// longest inner edge, or at its centroid when every edge is the boundary. Boundary edges
    /// are never split, so a triangle on one that leans by more than the angular deflection
    /// through that side's sag alone is not split for its lean. Triangles are judged by the
    /// surface's points at their corners' parameters, not by a boundary point's edge position.
    fn refine(&mut self, deflection: f64, angular: f64) -> Refined {
        let angle_test = AngularTest::new(angular, true);
        let lean_limit = angular.min(1.5).tan();
        let freeform = self.surface.surface.chart().is_some();
        let mut edge_values: HashMap<_, _, FxBuild> = HashMap::default();
        let mut face_values = Vec::new();
        let mut settled = Vec::new();
        for _ in 0..MAX_ROUNDS {
            face_values.resize(self.cdt.num_all_faces(), None);
            settled.resize(self.cdt.num_all_faces(), None);
            // Only the triangles not settled in an earlier round, as they now stand.
            let triangles = self.triangles(&settled);
            // Each point to insert, by the vertices it is made from: inserted in that order, so
            // insertion order (which breaks ties, see `triangles`) is the same on every target.
            // An edge both its triangles split is listed twice, with the same point: the copies
            // are dropped once sorted.
            let mut wanted: Vec<([usize; 3], (f64, f64))> = Vec::new();
            // The farthest the surface lies from an edge or triangle judged this round.
            let mut farthest = 0.0f64;
            let want_edge = |key: (usize, usize), a: &Node, b: &Node, wanted: &mut Vec<_>| {
                wanted.push(([key.0, key.1, usize::MAX], self.mean_uv(&[*a, *b])));
            };
            for triangle in &triangles {
                let corners = triangle.0;
                let identity = corners.map(|v| v.index());
                let slot = triangle.2;
                let nodes = corners.map(|v| *self.cdt.vertex(v).data());
                let sides = Self::sides(triangle, &nodes);
                let mut split = false;
                // The longest inner edge, for a triangle refined as a whole.
                let mut longest: Option<(f64, (usize, usize), &Node, &Node)> = None;
                for &(key, constraint, a, b, _) in &sides {
                    if constraint {
                        continue;
                    }
                    let length = geom::dist(a.point, b.point);
                    if longest.is_none_or(|l| length > l.0) {
                        longest = Some((length, key, a, b));
                    }
                    let mid = self.mean_uv(&[*a, *b]);
                    let bent = match (a.normal, b.normal) {
                        (Some(na), Some(nb)) => angle_test.exceeded(na, nb) && length > deflection,
                        _ => false,
                    };
                    // The surface's distance from the edge (not from its midpoint: where the
                    // parameterisation is uneven the parameter midpoint lies well along it).
                    let off = if bent {
                        0.
                    } else {
                        let point = *edge_values
                            .entry(key)
                            .or_insert_with(|| self.surface.value(mid.0, mid.1));
                        segment_distance(point, a.point, b.point)
                    };
                    farthest = farthest.max(off);
                    if bent || off > deflection {
                        split = true;
                        want_edge(key, a, b, &mut wanted);
                    }
                }
                if split {
                    continue;
                }
                let [a, b, c] = nodes;
                if parameter_sliver(&a, &b, &c) {
                    settled[slot] = Some(identity);
                    continue;
                }
                let uv = self.mean_uv(&[a, b, c]);
                let size = geom::dist(a.point, b.point)
                    .max(geom::dist(b.point, c.point))
                    .max(geom::dist(c.point, a.point));
                // A sliver (its height a thousandth of its length, three points nearly on one
                // line) has no steady plane to lean: it is not judged by its lean (one folded
                // against the surface is left out of the mesh, see `finish`).
                let doubled = geom::cross(geom::sub(b.point, a.point), geom::sub(c.point, a.point));
                // A triangle of a freeform surface facing against the surface at every corner
                // while the corners' normals agree with each other lies across a fold of the
                // parameterisation (parameter lines that double back; an analytic surface has
                // none: there such a triangle stands by a pole and is split): the surface is flat
                // there, and any triangle straddling the fold is inverted however small, so
                // splitting it only cascades. It is settled; `finish` leaves it out, counted.
                let normals = [a.normal, b.normal, c.normal];
                if let [Some(na), Some(nb), Some(nc)] = normals
                    && self.surface.surface.chart().is_some()
                    && size <= deflection
                    && [na, nb, nc].iter().all(|&n| geom::dot(doubled, n) < 0.0)
                    && !angle_test.exceeded(na, nb)
                    && !angle_test.exceeded(nb, nc)
                    && !angle_test.exceeded(nc, na)
                {
                    settled[slot] = Some(identity);
                    continue;
                }
                let askew = size > 1e-3 * deflection
                    && geom::norm(doubled) > 1e-3 * size * size
                    && geom::unit(doubled).is_some_and(|n| {
                        [a.normal, b.normal, c.normal]
                            .into_iter()
                            .flatten()
                            .any(|m| angle_test.exceeded(n, m))
                    })
                    // A triangle on a boundary side leans by that side's sag (the surface's
                    // distance from the chord at its middle) over the triangle's height above
                    // it. Once that lean alone exceeds the angular deflection, splitting an
                    // inner edge only brings the third point nearer the side, which may not be
                    // split, and leans the child further, down to slivers folded over the side:
                    // it is not judged by its lean. (A third point beyond the side's ends in
                    // parameter space, as a pole's at the end of a meridian side, is not beside
                    // it: splitting does help there.)
                    && !sides.iter().any(|&(key, constraint, p, q, r)| {
                        constraint && {
                            let r = r.position;
                            let (p2, q2) = (p.position, q.position);
                            let side = (q2.x - p2.x, q2.y - p2.y);
                            let along = (side.0 * (r.x - p2.x) + side.1 * (r.y - p2.y))
                                / (side.0 * side.0 + side.1 * side.1);
                            let length = geom::dist(p.point, q.point);
                            // Its height above the side in (scaled) parameters: on an analytic
                            // surface only a triangle refinement has already brought thin
                            // beside the side is left (a freeform surface's sides also stand
                            // off it by the edges' gaps, which no split mends).
                            let across = (side.0 * (r.y - p2.y) - side.1 * (r.x - p2.x)).abs()
                                / (side.0 * side.0 + side.1 * side.1);
                            (0.0..1.0).contains(&along)
                                && (freeform || across < THIN_BESIDE)
                                && length > 0.0
                                && {
                                    // The surface at the side's middle, kept with the inner
                                    // edges' (by the side's vertices): a side is judged every
                                    // round its triangle is not settled (#409).
                                    let point = *edge_values.entry(key).or_insert_with(|| {
                                        let mid = self.mean_uv(&[*p, *q]);
                                        self.surface.value(mid.0, mid.1)
                                    });
                                    let sag = segment_distance(point, p.point, q.point);
                                    geom::norm(doubled) / length * lean_limit < sag
                                }
                        }
                    });
                let off = if askew {
                    0.
                } else {
                    let point = mesh_sample(&mut face_values, slot, self.surface, uv);
                    triangle_distance(point, a.point, b.point, c.point)
                };
                farthest = farthest.max(off);
                if off > deflection || askew {
                    match longest {
                        Some((_, key, a, b)) => want_edge(key, a, b, &mut wanted),
                        None => wanted.push((identity, uv)),
                    }
                } else {
                    settled[slot] = Some(identity);
                }
            }
            if wanted.is_empty() {
                return Refined::Converged;
            }
            wanted.sort_unstable_by_key(|w| w.0);
            // Both copies of a shared edge carry the same uv to the bit (`mean_uv` of two nodes
            // is symmetric), so which one the unstable sort keeps does not change the mesh.
            wanted.dedup_by_key(|w| w.0);
            let mut inserted = 0;
            for (_, uv) in wanted {
                if self.cdt.num_vertices() >= MAX_VERTICES {
                    return if farthest > FAR_OFF * deflection {
                        Refined::Far
                    } else {
                        Refined::Short
                    };
                }
                // A point the triangulation already has is skipped; the round after judges the
                // result again.
                let node = self.node(uv);
                if self.cdt.locate_vertex(node.position).is_none() {
                    let _ = self.insert(node);
                    inserted += 1;
                }
            }
            // A round that inserted nothing leaves the triangulation as it was: every later
            // round would judge the same triangles and want the same points (each already a
            // vertex: an edge beside a pole or a collapsed line whose midpoint is one of its
            // neighbours' vertices, #638). It is a fixed point, not converged.
            if inserted == 0 {
                return Refined::Short;
            }
        }
        Refined::Short
    }

    /// Whether a triangle (its doubled area vector, along `Su × Sv` when it faces the right
    /// way) faces against the surface at the surface's point nearest its centroid, found from
    /// each corner's parameters. A triangle whose corners' and middle's normals all agree with
    /// it is not inverted.
    fn faces_against(&self, doubled: V3, corners: [Node; 3]) -> bool {
        let mid = (
            corners.iter().map(|n| n.uv.0).sum::<f64>() / 3.0,
            corners.iter().map(|n| n.uv.1).sum::<f64>() / 3.0,
        );
        let agrees = |n: Option<V3>| n.is_none_or(|n| geom::dot(doubled, n) > 0.0);
        if corners.iter().all(|c| agrees(c.normal)) && agrees(self.surface.normal(mid.0, mid.1)) {
            return false;
        }
        let centre = geom::scale(
            geom::add(geom::add(corners[0].out, corners[1].out), corners[2].out),
            1.0 / 3.0,
        );
        let surface = self.surface.surface;
        corners
            .iter()
            .filter_map(|c| {
                let hint = self.surface.wrapped(c.uv.0, c.uv.1);
                let (u, v) = surface.parameters(centre, Some(hint))?;
                let normal = surface.normal(u, v)?;
                Some((geom::dist(surface.value(u, v), centre), normal))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .is_some_and(|(_, n)| geom::dot(doubled, n) <= 0.0)
    }

    /// Flips the diagonal under each ear of the boundary too low to see: a triangle on two
    /// consecutive boundary sides (a to m, m to b) whose corner m stands from the chord a b by
    /// no more than a thousandth of the deflection in space. Its neighbour across that chord
    /// becomes two triangles on m. The face beyond an edge can take the same ear (a kink in its
    /// samples, an edge's end off its curve, bulges out of both faces in parameter space): both
    /// faces would then use the chord a b, each in both directions, and the shell would not be
    /// watertight. Without the chord, each uses only its boundary sides. Only where the
    /// quadrilateral is convex in parameter space, both new triangles face the neighbour's way
    /// in space and neither is left out as folded (which would open the mesh where the ear
    /// closed it); each new triangle's corners start from the earliest inserted.
    fn flip_low_ears(&self, inside: &mut [Triangle], deflection: f64) {
        let low = 1e-3 * deflection;
        let node = |v: FixedVertexHandle| *self.cdt.vertex(v).data();
        // Built at the first low ear: most faces have none.
        let mut sides: Option<HashMap<(usize, usize), usize, FxBuild>> = None;
        let earliest = |(tri, boundary, face): Triangle| -> Triangle {
            let k = (0..3).min_by_key(|&k| tri[k].index()).unwrap_or(0);
            (
                std::array::from_fn(|i| tri[(k + i) % 3]),
                std::array::from_fn(|i| boundary[(k + i) % 3]),
                face,
            )
        };
        for t in 0..inside.len() {
            let (tri, boundary, face) = inside[t];
            if boundary.iter().filter(|&&b| b).count() != 2 {
                continue;
            }
            let Some(k) = (0..3).find(|&k| !boundary[k]) else {
                continue;
            };
            let (a, b, m) = (tri[k], tri[(k + 1) % 3], tri[(k + 2) % 3]);
            let [na, nb, nm] = [a, b, m].map(node);
            if segment_distance(nm.out, na.out, nb.out) > low {
                continue;
            }
            let by_side = sides.get_or_insert_with(|| {
                let mut by_side = HashMap::default();
                for (t, (tri, _, _)) in inside.iter().enumerate() {
                    for k in 0..3 {
                        by_side.insert((tri[k].index(), tri[(k + 1) % 3].index()), t);
                    }
                }
                by_side
            });
            let Some(&u) = by_side.get(&(b.index(), a.index())) else {
                continue;
            };
            let (other, other_boundary, other_face) = inside[u];
            let Some(j) = (0..3).find(|&j| other[j] == b && other[(j + 1) % 3] == a) else {
                continue;
            };
            let x = other[(j + 2) % 3];
            let nx = node(x);
            if orient(na.position, nx.position, nm.position) <= 0.0
                || orient(nx.position, nb.position, nm.position) <= 0.0
            {
                continue;
            }
            let doubled = |p: V3, q: V3, r: V3| geom::cross(geom::sub(q, p), geom::sub(r, p));
            let was = doubled(nb.out, na.out, nx.out);
            let sound = |corners: [Node; 3]| {
                let [p, q, r] = corners.map(|n| n.out);
                geom::dot(doubled(p, q, r), was) > 0.0
                    && self.left_out(corners, deflection).is_none()
            };
            if !(sound([na, nx, nm]) && sound([nx, nb, nm])) {
                continue;
            }
            // (a, b, m) and (b, a, x) become (a, x, m) and (x, b, m).
            let (ax, xb) = (other_boundary[(j + 1) % 3], other_boundary[(j + 2) % 3]);
            let (bm, ma) = (boundary[(k + 1) % 3], boundary[(k + 2) % 3]);
            let first = earliest(([a, x, m], [ax, false, ma], face));
            let second = earliest(([x, b, m], [xb, bm, false], other_face));
            by_side.remove(&(a.index(), b.index()));
            by_side.remove(&(b.index(), a.index()));
            for (index, (tri, _, _)) in [(t, first), (u, second)] {
                for k in 0..3 {
                    by_side.insert((tri[k].index(), tri[(k + 1) % 3].index()), index);
                }
            }
            inside[t] = first;
            inside[u] = second;
        }
    }

    /// Closes the mesh over triangles that would be left out as folded (*folds*, by triangle): one swaps
    /// its common side with the neighbour across it, longest side first, and the two cover the same four
    /// corners without the fold. So where two spokes of the fan round a pole are half a turn apart:
    /// their triangle stands on edge across the pole and can face either way.
    ///
    /// Only where the new side is not in the mesh already, both new triangles face the neighbour's way
    /// and the surface's own where they lie, neither would be left out, and the surface lies within the
    /// deflection of them. A fold on the face's boundary is left to the division of its chords. Each
    /// triangle is swapped at most once, in the order of their corners; what stays is left out and counted.
    fn swap_folds(
        &self,
        inside: &mut [Triangle],
        folds: &mut [Option<(f64, bool)>],
        deflection: f64,
    ) {
        let todo: Vec<usize> = (0..inside.len())
            .filter(|&t| folds[t].is_some() && !inside[t].1.contains(&true))
            .collect();
        if todo.is_empty() {
            return;
        }
        let node = |v: FixedVertexHandle| *self.cdt.vertex(v).data();
        let doubled = |[p, q, r]: [V3; 3]| geom::cross(geom::sub(q, p), geom::sub(r, p));
        // Vertices that are one point in space are one here, so that the neighbour of a side at a pole is
        // the next triangle that covers anything.
        let mut first: BTreeMap<Key, usize> = BTreeMap::new();
        let mut ids: HashMap<usize, usize, FxBuild> = HashMap::default();
        for v in inside.iter().flat_map(|t| t.0) {
            let own = v.index();
            let id = match node(v).key {
                Some(Key::Pole(_, Some(p))) => *first.entry(Key::Shared(p)).or_insert(own),
                Some(key) => *first.entry(key).or_insert(own),
                None => own,
            };
            ids.insert(own, id);
        }
        let id = |v: FixedVertexHandle| ids[&v.index()];
        // The triangle on each side but the boundary's; none where two claim it.
        let mut by_side: HashMap<(usize, usize), Option<usize>, FxBuild> = HashMap::default();
        let mut taken: HashSet<(usize, usize), FxBuild> = HashSet::default();
        for (t, (tri, boundary, _)) in inside.iter().enumerate() {
            let corners = tri.map(id);
            if corners[0] == corners[1] || corners[1] == corners[2] || corners[2] == corners[0] {
                continue;
            }
            for k in 0..3 {
                let side = (corners[k], corners[(k + 1) % 3]);
                taken.insert((side.0.min(side.1), side.0.max(side.1)));
                if boundary[k] {
                    continue;
                }
                by_side
                    .entry(side)
                    .and_modify(|t| *t = None)
                    .or_insert(Some(t));
            }
        }
        let mut swapped = vec![false; inside.len()];
        for t in todo {
            let (tri, _, face) = inside[t];
            let long = |k: usize| geom::dist(node(tri[k]).out, node(tri[(k + 1) % 3]).out);
            let mut order = [0, 1, 2];
            order.sort_by(|&a, &b| long(b).total_cmp(&long(a)));
            for k in order {
                let (a, b, m) = (tri[k], tri[(k + 1) % 3], tri[(k + 2) % 3]);
                let Some(&Some(u)) = by_side.get(&(id(b), id(a))) else {
                    continue;
                };
                let (other, other_boundary, other_face) = inside[u];
                let Some(j) = (0..3).find(|&j| id(other[j]) == id(b)) else {
                    continue;
                };
                if swapped[t] || swapped[u] || folds[u].is_some() {
                    continue;
                }
                let x = other[(j + 2) % 3];
                // A side that is there already would be used by four triangles, two lying back to back.
                let new = (id(x).min(id(m)), id(x).max(id(m)));
                if new.0 == new.1 || taken.contains(&new) {
                    continue;
                }
                let [na, nb, nm, nx] = [a, b, m, x].map(node);
                let was = doubled([nb.out, na.out, nx.out]);
                let pair = [[na, nx, nm], [nx, nb, nm]];
                // The cheapest question first: whether a triangle is folded can take a search.
                let faces =
                    |corners: &[Node; 3]| geom::dot(doubled(corners.map(|n| n.out)), was) > 0.0;
                let sound = |corners| {
                    self.left_out(corners, deflection).is_none()
                        && self.faces_outward(corners, deflection)
                };
                if !(pair.iter().all(faces)
                    && self.lie_near(pair, deflection)
                    && pair.into_iter().all(sound))
                {
                    continue;
                }
                // (a, b, m) and (b, a, x) become (a, x, m) and (x, b, m).
                let (ax, xb) = (other_boundary[(j + 1) % 3], other_boundary[(j + 2) % 3]);
                inside[t] = ([a, x, m], [ax, false, false], face);
                inside[u] = ([x, b, m], [xb, false, false], other_face);
                taken.insert(new);
                by_side.remove(&(id(a), id(b)));
                by_side.remove(&(id(b), id(a)));
                for index in [t, u] {
                    let (tri, boundary, _) = inside[index];
                    for k in (0..3).filter(|&k| !boundary[k]) {
                        by_side.insert((id(tri[k]), id(tri[(k + 1) % 3])), Some(index));
                    }
                    folds[index] = None;
                    swapped[index] = true;
                }
                break;
            }
        }
    }

    /// The parameters of the middle of some corners. One where a parameter does not move the point (a
    /// pole) is taken at the others' parameter.
    fn middle_uv(&self, corners: &[Node], deflection: f64) -> (f64, f64) {
        let count = corners.len() as f64;
        let uv = corners.iter().enumerate().map(|(k, n)| {
            let others = || corners.iter().enumerate().filter(move |(i, _)| *i != k);
            let u = others().map(|(_, o)| o.uv.0).sum::<f64>() / (count - 1.0);
            let v = others().map(|(_, o)| o.uv.1).sum::<f64>() / (count - 1.0);
            let still = |&(u, v): &(f64, f64)| {
                geom::dist(self.surface.value(u, v), n.point) <= 1e-3 * deflection
            };
            let moved = [(u, n.uv.1), (n.uv.0, v)];
            moved.into_iter().find(still).unwrap_or(n.uv)
        });
        let sum = uv.fold((0.0, 0.0), |s, p| (s.0 + p.0, s.1 + p.1));
        (sum.0 / count, sum.1 / count)
    }

    /// Whether a triangle faces the surface's way wherever it is asked: at each corner; at its own middle
    /// parameters, for the surface can lie on itself and a nearest point be on the other sheet; and at the
    /// point nearest its middle from there, for the two are not one place where the surface bends. One
    /// that stands on edge ([`ON_EDGE`]) faces neither way, whatever its rounding says; one less than a
    /// millionth of the deflection high has no direction.
    fn faces_outward(&self, corners: [Node; 3], deflection: f64) -> bool {
        let [a, b, c] = corners.map(|n| n.out);
        let doubled = geom::cross(geom::sub(b, a), geom::sub(c, a));
        let longest = geom::dist(a, b).max(geom::dist(b, c)).max(geom::dist(c, a));
        if geom::norm(doubled) <= 1e-6 * deflection * longest {
            return true;
        }
        let (u, v) = self.middle_uv(&corners, deflection);
        let own = self.surface.wrapped(u, v);
        let centre = geom::scale(geom::add(geom::add(a, b), c), 1.0 / 3.0);
        let surface = self.surface.surface;
        let near = surface.parameters(centre, Some(own));
        let inside = [Some(own), near].map(|at| at.and_then(|(u, v)| surface.normal(u, v)));
        let faces = |n: V3| geom::dot(doubled, n) > ON_EDGE * geom::norm(doubled);
        corners.iter().all(|c| c.normal.is_none_or(faces))
            && inside.into_iter().all(|n| n.is_some_and(faces))
    }

    /// Whether the surface lies within the deflection of two triangles that share their side from the
    /// first's second corner to its third: at the middle of that side and of each triangle. Measured to
    /// whichever of the two is nearer, because the middle of the parameters can lie beside the side.
    fn lie_near(&self, pair: [[Node; 3]; 2], deflection: f64) -> bool {
        let middle = |corners: &[Node]| {
            let (u, v) = self.middle_uv(corners, deflection);
            self.surface.value(u, v)
        };
        let [_, x, m] = pair[0];
        let middles = [middle(&[x, m]), middle(&pair[0]), middle(&pair[1])];
        middles.into_iter().all(|at| {
            pair.iter()
                .any(|[a, b, c]| triangle_distance(at, a.point, b.point, c.point) <= deflection)
        })
    }

    /// Whether a triangle's corners lie along one line of constant u in space: one corner a
    /// pole or apex (one point at every u of its line) and the other two on one u line, flat
    /// in parameter space but for the pole's u.
    fn along_meridian(&self, nodes: [Node; 3]) -> bool {
        if self.sphere.is_some() || self.cone.is_some() {
            return false;
        }
        (0..3).any(|k| {
            let (p, q) = (nodes[(k + 1) % 3].position, nodes[(k + 2) % 3].position);
            matches!(nodes[k].key, Some(Key::Pole(..)))
                && (p.x - q.x).abs() <= 1e-6 * (p.y - q.y).abs()
        })
    }

    /// Whether `finish` leaves the triangle out as folded: its area, and whether it faces
    /// against the surface at its centroid (its boundary chords are then divided).
    ///
    /// A sliver (a thousandth as high as it is long), or a speck (less than a millionth of a
    /// deflection square), folded against the surface is left out: next to a degenerate side
    /// or corner, where a parameter barely moves the point, the triangle's plane is set by
    /// rounding and curvature, not by the surface it stands for. A triangle less than a
    /// millionth of the deflection high, or flat in parameter space (three points on one
    /// boundary line, or a point inserted beside it), covers nothing to see and its normal is
    /// noise, but it is kept: its sides are its neighbours' sides, and leaving it out would open
    /// the mesh. Any other triangle larger than a speck that faces against the surface (at the
    /// surface's point nearest its centroid) is folded too, however thin: a face narrower than
    /// its boundary chords' sag (a thread's run-out ribbon), or a point nearer a boundary side
    /// than that side's points stand off the surface. It is left out, not shown inside out.
    fn left_out(&self, [na, nb, nc]: [Node; 3], deflection: f64) -> Option<(f64, bool)> {
        let [a, b, c] = [na.out, nb.out, nc.out];
        let longest = geom::dist(a, b).max(geom::dist(b, c)).max(geom::dist(c, a));
        let doubled = geom::cross(geom::sub(b, a), geom::sub(c, a));
        let area = 0.5 * geom::norm(doubled);
        let normals = [na.normal, nb.normal, nc.normal];
        let folded = normals.iter().flatten().count() > 0
            && normals
                .iter()
                .flatten()
                .all(|&m| geom::dot(doubled, m) < 0.0);
        let sliver = geom::norm(doubled) <= 1e-3 * longest * longest;
        let speck = geom::norm(doubled) <= 2.0 * (1e-3 * deflection).powi(2);
        let flat = parameter_sliver(&na, &nb, &nc);
        // Flat in parameter space (or along one meridian from a pole), its three points lie
        // along one curve of the surface: one standing on edge, refinement's points crowded
        // against a side beside a pole or apex (#635), faces neither way, whatever the sign its
        // normal's rounding gives it, and is kept. One on an edge's points is still folded: a
        // fin over that edge's chord, which dividing the chord mends (`PartMesher::force_splits`).
        // One with a single boundary point (an edge's point, and no pole at a vertex) has no
        // side on a chord: refinement's points crowded against a seam beside a collapsed side,
        // each a hair off the seam line, fan from a seam point along it, and leaving that sliver
        // out cracked the mesh along the seam (#645).
        let on_boundary = |pole: bool| {
            [na, nb, nc]
                .iter()
                .filter(|n| match n.key {
                    Some(Key::Shared(_)) => true,
                    Some(Key::Pole(_, Some(_))) => pole,
                    _ => false,
                })
                .count()
        };
        let on_edge = (flat || self.along_meridian([na, nb, nc]))
            && (on_boundary(false) == 0 || on_boundary(true) == 1)
            && geom::unit(doubled).is_some_and(|n| {
                normals
                    .iter()
                    .flatten()
                    .all(|&m| geom::dot(n, m).abs() <= ON_EDGE)
            });
        if geom::norm(doubled) > 1e-6 * deflection * longest
            && !flat
            && !on_edge
            && ((sliver && folded)
                || (speck && {
                    // A speck at a degenerate corner can have one corner's normal anything: it
                    // is judged by the surface's normal at its middle.
                    let mid = (
                        (na.uv.0 + nb.uv.0 + nc.uv.0) / 3.0,
                        (na.uv.1 + nb.uv.1 + nc.uv.1) / 3.0,
                    );
                    self.surface
                        .normal(mid.0, mid.1)
                        .is_some_and(|m| geom::dot(doubled, m) < 0.0)
                }))
        {
            return Some((area, false));
        }
        (!speck && !on_edge && self.faces_against(doubled, [na, nb, nc])).then_some((area, true))
    }

    /// The inside triangles on the surface, wound outward, with degenerate ones (no area in
    /// space: two corners one point, as on a pole) left out.
    fn finish(
        self,
        reversed: bool,
        deflection: f64,
    ) -> (FaceMesh, Vec<[BoundaryPoint; 2]>, Chords) {
        let mut index = vec![usize::MAX; self.cdt.num_vertices()];
        let mut by_key: BTreeMap<Key, usize> = BTreeMap::new();
        let mut points = Vec::new();
        let mut uv = Vec::new();
        let mut boundary = Vec::new();
        let mut triangles = Vec::new();
        // A triangle folded against the surface is left out and counted (see `left_out`).
        let mut folded_dropped = (0, 0.0);
        // Whether a triangle on three edge points was left out as folded, not facing against
        // the surface (a sliver over the face's own boundary chords, see `thin_less`), and the
        // triangles' area at their corners' surface points.
        let mut chords = Chords::default();
        let mut sides = Vec::new();
        let mut inside = self.triangles(&[]);
        self.flip_low_ears(&mut inside, deflection);
        inside.sort_unstable_by_key(|(v, _, _)| v.map(|v| v.index()));
        let nodes_of = |t: &Triangle| t.0.map(|v| *self.cdt.vertex(v).data());
        let mut folds: Vec<Option<(f64, bool)>> = (inside.iter())
            .map(|t| self.left_out(nodes_of(t), deflection))
            .collect();
        // One that would be left out folded swaps its side where that mends it.
        let kept = |inside: &[Triangle], folds: &[Option<(f64, bool)>]| {
            let sound = inside.iter().zip(folds).filter(|(_, fold)| fold.is_none());
            let area = sound.map(|(t, _)| {
                let [a, b, c] = nodes_of(t).map(|n| n.out);
                0.5 * geom::norm(geom::cross(geom::sub(b, a), geom::sub(c, a)))
            });
            area.sum::<f64>()
        };
        let before = (folds.iter().any(Option::is_some)).then(|| {
            let folded = folds.iter().flatten().fold(0.0, |sum, fold| sum + fold.0);
            (folded, kept(&inside, &folds))
        });
        self.swap_folds(&mut inside, &mut folds, deflection);
        chords.before = (before.filter(|_| folds.iter().any(Option::is_some)))
            .map(|(folded, was)| (folded, kept(&inside, &folds) - was));
        for (triangle, fold) in inside.into_iter().zip(folds) {
            let corners = triangle.0.map(|v| self.cdt.vertex(v));
            let nodes = corners.map(|v| *v.data());
            let [a, b, c] = nodes.map(|n| n.point);
            chords.on_surface += 0.5 * geom::norm(geom::cross(geom::sub(b, a), geom::sub(c, a)));
            if let Some((area, against)) = fold {
                folded_dropped.0 += 1;
                folded_dropped.1 += area;
                chords.folded |=
                    !against && nodes.iter().all(|n| matches!(n.key, Some(Key::Shared(_))));
                if against {
                    // Its boundary chords on an edge are divided, if the edge has a sample
                    // inside them, and the face meshed again (see `PartMesher::force_splits`).
                    for (_, constraint, p, q, _) in Self::sides(&triangle, &nodes) {
                        if constraint {
                            let shared = |v: &Node| match v.key {
                                Some(Key::Shared(p)) => Some(p),
                                _ => None,
                            };
                            if let (Some(p), Some(q)) = (shared(p), shared(q)) {
                                sides.push([p, q]);
                            }
                        }
                    }
                }
                continue;
            }
            let mut tri = corners.map(|v| {
                let k = v.fix().index();
                if index[k] == usize::MAX {
                    let data = v.data();
                    let mut add = || {
                        points.push(data.out);
                        uv.push(data.uv);
                        boundary.push(match data.key {
                            Some(Key::Shared(p) | Key::Pole(_, Some(p))) => Some(p),
                            _ => None,
                        });
                        points.len() - 1
                    };
                    index[k] = match data.key {
                        // A pole at the part's vertex is that vertex.
                        Some(Key::Pole(_, Some(p))) => {
                            *by_key.entry(Key::Shared(p)).or_insert_with(add)
                        }
                        Some(key) => *by_key.entry(key).or_insert_with(add),
                        None => add(),
                    };
                }
                index[k]
            });
            if tri[0] == tri[1] || tri[1] == tri[2] || tri[2] == tri[0] {
                continue;
            }
            // Counter-clockwise in (u, v) is along Su × Sv; a reversed face's outside is not.
            if reversed {
                tri.swap(1, 2);
            }
            triangles.push(tri);
        }
        (
            FaceMesh {
                points,
                uv,
                triangles,
                boundary,
                converged: true,
                folded_dropped,
            },
            sides,
            chords,
        )
    }
}

#[cfg(test)]
mod boundary_tests {
    use super::*;

    fn plane() -> Surface {
        Surface::Plane {
            frame: geom::Frame {
                origin: [0.; 3],
                x: [1., 0., 0.],
                y: [0., 1., 0.],
                z: [0., 0., 1.],
            },
        }
    }

    fn polygon(points: &[(f64, f64)], first_key: usize) -> Vec<BNode> {
        points
            .iter()
            .enumerate()
            .map(|(i, &(u, v))| BNode {
                uv: (u, v),
                point: [u, v, 0.],
                key: Some(Key::Cut(first_key + i)),
            })
            .collect()
    }

    #[test]
    fn touching_boundaries_reuse_the_first_vertex_without_replacing_its_data() {
        let surface = plane();
        let first = polygon(&[(0., 0.), (2., 0.), (2., 2.), (0., 2.)], 0);
        let second = polygon(&[(-0., -0.), (-1., 0.), (0., -1.)], 4);
        let mesher = Mesher::new(
            Sheet::new(&surface),
            (1., 1.),
            &[first.clone(), second.clone()],
            0.01,
            None,
            None,
        )
        .unwrap();
        assert_eq!(mesher.cdt.num_vertices(), 6);
        assert_eq!(mesher.cdt.num_constraints(), 7);
        let vertex = mesher.cdt.locate_vertex(Point2::new(-0., 0.)).unwrap();
        assert_eq!(vertex.data().key, Some(Key::Cut(0)));
        assert_eq!(vertex.data().uv.0.to_bits(), 0_f64.to_bits());
        assert_eq!(vertex.data().uv.1.to_bits(), 0_f64.to_bits());

        let mut separated = second;
        separated[0].point[2] = 1e-6;
        assert!(
            matches!(Mesher::new(Sheet::new(&surface), (1., 1.), &[first, separated], 0.01, None, None), Err(why) if why == CROSSES)
        );
    }

    #[test]
    fn boundary_constraints_split_at_existing_vertices_and_refuse_crossings() {
        let surface = plane();
        let triangle = polygon(&[(0., 0.), (2., 0.), (0., 2.)], 0);
        let split = polygon(&[(0., 0.), (1., 0.), (2., 0.), (0., 2.)], 3);
        let mesher = Mesher::new(
            Sheet::new(&surface),
            (1., 1.),
            &[triangle, split],
            0.01,
            None,
            None,
        )
        .unwrap();
        assert_eq!(mesher.cdt.num_vertices(), 4);
        assert_eq!(mesher.cdt.num_constraints(), 4);

        let crossing = polygon(&[(0., 0.), (2., 2.), (0., 2.), (2., 0.)], 0);
        assert!(
            matches!(Mesher::new(Sheet::new(&surface), (1., 1.), &[crossing], 0.01, None, None), Err(why) if why == CROSSES)
        );
    }

    #[test]
    fn a_slit_walked_both_ways_has_the_face_on_both_sides_even_when_split() {
        let surface = plane();
        // A 2 × 2 square with a slit from its right side to beyond its middle.
        let points = [
            (0., -1.),
            (2., -1.),
            (2., 0.),
            (0.5, 0.),
            (2., 0.),
            (2., 1.),
            (0., 1.),
        ];
        let square = points
            .iter()
            .map(|&(u, v)| BNode {
                uv: (u, v),
                point: [u, v, 0.],
                key: Some(Key::Cut(points.iter().position(|&q| q == (u, v)).unwrap())),
            })
            .collect::<Vec<_>>();
        // A point on the slit or on an outer side splits it. Five sides are walked once. The
        // point off the slit makes the flood reach its two sides in different numbers of steps.
        for (points, odd) in [
            (&[][..], 5),
            (&[(1.25, 0.)], 5),
            (&[(1.5, -0.3), (1.25, 0.)], 5),
            (&[(1., -1.)], 6),
        ] {
            let mut mesher = Mesher::new(
                Sheet::new(&surface),
                (1., 1.),
                std::slice::from_ref(&square),
                0.01,
                None,
                None,
            )
            .unwrap();
            for &uv in points {
                mesher.insert(mesher.node(uv)).unwrap();
            }
            assert_eq!(mesher.odd_constraints.len(), odd, "{points:?}");
            let (mesh, _, _) = mesher.finish(false, 0.01);
            assert!(
                (mesh.area() - 4.0).abs() <= 1e-12,
                "{points:?}: {}",
                mesh.area()
            );
        }
    }

    /// `x` moved by `n` units in the last place.
    fn nudge(x: f64, n: i64) -> f64 {
        if x == 0.0 {
            return x;
        }
        f64::from_bits((x.to_bits() as i64 + n) as u64)
    }

    /// A ladder of squares (every cell four points on a circle) triangulates the same, to the
    /// vertex, however its points' last bits are moved, though Delaunay alone does not.
    #[test]
    fn cocircular_cells_triangulate_the_same_under_last_bit_changes() {
        let surface = plane();
        let mut points: Vec<(f64, f64)> = (0..6).map(|i| (0.3 * i as f64, 0.0)).collect();
        points.extend((0..6).rev().map(|i| (0.3 * i as f64, 0.7)));
        let mesh = |shift: &dyn Fn(usize) -> i64| {
            let moved: Vec<(f64, f64)> = points
                .iter()
                .enumerate()
                .map(|(i, &(u, v))| (nudge(u, shift(2 * i)), nudge(v, shift(2 * i + 1))))
                .collect();
            let mesher = Mesher::new(
                Sheet::new(&surface),
                (1., 1.),
                &[polygon(&moved, 0)],
                0.01,
                None,
                None,
            )
            .unwrap();
            let raw: Vec<[usize; 3]> = mesher
                .cdt
                .inner_faces()
                .map(|f| {
                    let mut v = f.vertices().map(|v| v.fix().index());
                    v.sort_unstable();
                    v
                })
                .collect();
            let mut raw = raw;
            raw.sort_unstable();
            (raw, mesher.finish(false, 0.01).0.triangles)
        };
        let (first_raw, first) = mesh(&|_| 0);
        assert_eq!(first.len(), 10);
        let mut raw_differs = false;
        for seed in 1..40_i64 {
            let (raw, triangles) = mesh(&|i| (seed * 7 + i as i64 * 13) % 5 - 2);
            raw_differs |= raw != first_raw;
            assert_eq!(triangles, first, "shift pattern {seed}");
        }
        assert!(raw_differs, "the shifts never moved a Delaunay diagonal");
    }

    /// A quarter torus (the mounting plate's fillet: a regular grid after refinement) meshes
    /// the same when its parameter scale and boundary parameters move by a few units in the
    /// last place, as they do between wasm32 and native libm.
    #[test]
    fn a_refined_torus_grid_is_the_same_under_last_bit_changes() {
        let surface = Surface::Torus {
            frame: geom::Frame {
                origin: [32.0, -11.0, 7.3],
                x: [1., 0., 0.],
                y: [0., 1., 0.],
                z: [0., 0., 1.],
            },
            major: 4.0,
            minor: 0.8,
        };
        let sheet = Sheet::new(&surface);
        let (u0, u1, v0, v1) = (
            0.0,
            std::f64::consts::PI,
            std::f64::consts::FRAC_PI_2,
            std::f64::consts::PI,
        );
        let mut uv: Vec<(f64, f64)> = (0..=20)
            .map(|i| (u0 + (u1 - u0) * i as f64 / 20.0, v0))
            .collect();
        uv.extend((1..=10).map(|j| (u1, v0 + (v1 - v0) * j as f64 / 10.0)));
        uv.extend(
            (0..20)
                .rev()
                .map(|i| (u0 + (u1 - u0) * i as f64 / 20.0, v1)),
        );
        uv.extend(
            (1..10)
                .rev()
                .map(|j| (u0, v0 + (v1 - v0) * j as f64 / 10.0)),
        );
        let mesh = |shift: i64| {
            let boundary: Vec<BNode> = uv
                .iter()
                .enumerate()
                .map(|(i, &(u, v))| {
                    let k = (shift * (i as i64 % 7 - 3)) % 9;
                    BNode {
                        uv: (nudge(u, k), nudge(v, -k)),
                        point: surface.value(u, v),
                        key: Some(Key::Cut(i)),
                    }
                })
                .collect();
            let scale = (
                nudge(6.494995360224404, -89 * shift),
                nudge(6.666666639244177, 41 * shift),
            );
            let mut mesher = Mesher::new(sheet, scale, &[boundary], 0.12, None, None).unwrap();
            assert!(matches!(mesher.refine(0.12, 0.3), Refined::Converged));
            mesher.finish(false, 0.12).0
        };
        let first = mesh(0);
        assert!(first.points.len() > 200, "{} points", first.points.len());
        for shift in [-2, -1, 1, 2] {
            let other = mesh(shift);
            assert_eq!(other.triangles, first.triangles, "shift {shift}");
            for (p, q) in other.points.iter().zip(&first.points) {
                assert!(geom::dist(*p, *q) < 1e-9, "{p:?} against {q:?}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_mesh_boundary_does_not_require_mass_integration() {
        let input = include_bytes!("../tests/fixtures/master-trim-square.step");
        let part = crate::read_step(input).unwrap();
        // Recognition owns different boundary decisions and must not select the mesh region.
        let _ = part.recognition_part().face_mass(0);
        let mesh = part.triangulate(0, 1e-5, 0.3).unwrap();
        assert!((mesh.area() - 0.999_866_666_7).abs() < 1e-5);
        assert!(part.cache.iter().all(|cache| cache.mass.get().is_none()));
        assert!(part.cache.iter().all(|cache| cache.moments.get().is_none()));
        let fresh = crate::read_step(input).unwrap();
        assert_eq!(part.face_mass(0), fresh.face_mass(0));
        assert_eq!(part.triangulate(0, 1e-5, 0.3).unwrap(), mesh);
    }

    #[test]
    fn native_residuals_preserve_bounds_with_pinned_ends_and_changed_parameters() {
        use geom::Frame;
        let mut checked = 0usize;
        for placement in [0., 1e6, 1e90] {
            let (s, c) = 0.37_f64.sin_cos();
            let frame = Frame {
                origin: [placement + 2., -placement - 3., 1.],
                x: [c, s, 0.],
                y: [-s, c, 0.],
                z: [0., 0., 1.],
            };
            let surfaces = [
                Surface::Plane { frame },
                Surface::Cylinder { frame, radius: 2. },
                Surface::Cone {
                    frame,
                    radius: 2.,
                    semi_angle: 0.4,
                },
                Surface::Sphere { frame, radius: 2. },
                Surface::Torus {
                    frame,
                    major: 3.,
                    minor: 0.5,
                },
            ];
            for surface in &surfaces {
                for curved in [false, true] {
                    let native: Vec<_> = (0..17)
                        .map(|i| {
                            let u = -0.6 + 0.075 * i as f64;
                            if curved { (u.cos(), u.sin()) } else { (u, 0.) }
                        })
                        .collect();
                    for deflection in [1e-5, 0.01, 2.] {
                        for pin in [0., 1e-5, 0.25, 2.] {
                            let mut points: Vec<_> =
                                native.iter().map(|&(u, v)| surface.value(u, v)).collect();
                            points[0][0] += pin * deflection;
                            points[16][2] -= pin * deflection;
                            for changed in 0..6 {
                                let mut uv: Vec<_> = native.iter().copied().map(Some).collect();
                                match changed {
                                    1 => {
                                        uv[8] =
                                            Some((native[8].0 + std::f64::consts::TAU, native[8].1))
                                    }
                                    2 => uv[8] = Some((native[8].0 + 100., native[8].1)),
                                    3 => uv[8] = None,
                                    4 => uv[8] = Some((native[8].0, -0.)),
                                    5 => uv[8] = Some((f64::NAN, native[8].1)),
                                    _ => {}
                                }
                                for availability in 0..3 {
                                    let proof = match availability {
                                        0 => None,
                                        1 => Some(native.clone()),
                                        _ => Some(native[..16].to_vec()),
                                    };
                                    let normals = NormalSamples::Constant(None);
                                    let evaluate = |native_uv| {
                                        let on = [OnSurface {
                                            sheet: Sheet::new(surface),
                                            uv: &uv,
                                            normals: &normals,
                                            native_uv,
                                        }];
                                        (
                                            parameter_strip_bound(&on[0], &points, deflection),
                                            plane_projection_bound(&on[0], &points, deflection),
                                            thin(&points, &[], &[], &on, deflection, None),
                                        )
                                    };
                                    assert_eq!(
                                        evaluate(None),
                                        evaluate(proof.as_deref()),
                                        "surface={:?} placement={placement} curved={curved} d={deflection} pin={pin} changed={changed} availability={availability}",
                                        surface.kind()
                                    );
                                    checked += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(checked, 6480);
    }
    #[test]
    fn lifted_bounds_cover_perturbed_charts_and_every_subchord() {
        use geom::Frame;
        let mut proved = [0usize; 2];
        let mut declined = 0usize;
        for placement in [0., 1e4, 1e12] {
            for distortion in [0., 4e-7, 0.2] {
                let (s, c) = 0.37_f64.sin_cos();
                let frame = Frame {
                    origin: [placement + 2., -placement - 3., 1.],
                    x: [c, s, 0.],
                    y: [-s + distortion * c, c + distortion * s, 0.],
                    z: [0., 0., 1.],
                };
                let surfaces = [
                    Surface::Plane { frame },
                    Surface::Cylinder { frame, radius: 2. },
                    Surface::Cone {
                        frame,
                        radius: 2.,
                        semi_angle: 0.4,
                    },
                    Surface::Sphere { frame, radius: 2. },
                    Surface::Torus {
                        frame,
                        major: 3.,
                        minor: 0.5,
                    },
                ];
                for surface in &surfaces {
                    for deflection in [1e-5, 0.01, 2.] {
                        for noise in [0., 2.5e-5, 0.2, 0.3] {
                            for curved in [false, true] {
                                let uv: Vec<_> = (0..13)
                                    .map(|i| {
                                        let u = -0.6 + 0.1 * i as f64;
                                        if curved {
                                            Some((u.cos(), u.sin()))
                                        } else {
                                            Some((u, 0.4 + 1e-8 * deflection * (i as f64).sin()))
                                        }
                                    })
                                    .collect();
                                let points: Vec<_> = uv
                                    .iter()
                                    .enumerate()
                                    .map(|(i, q)| {
                                        let (u, v) = q.unwrap();
                                        let mut p = surface.value(u, v);
                                        p[0] += noise * deflection * (i as f64).cos();
                                        p
                                    })
                                    .collect();
                                let normals = NormalSamples::Sampled(vec![None; uv.len()]);
                                let view = OnSurface {
                                    native_uv: None,
                                    sheet: Sheet::new(surface),
                                    uv: &uv,
                                    normals: &normals,
                                };
                                let strip = parameter_strip_bound(&view, &points, deflection);
                                let plane = plane_projection_bound(&view, &points, deflection);
                                proved[0] += usize::from(strip);
                                proved[1] += usize::from(plane);
                                declined += usize::from(!strip && !plane);
                                for i in 0..points.len() {
                                    for j in i + 2..points.len() {
                                        let (a, b) = (uv[i].unwrap(), uv[j].unwrap());
                                        let d = (b.0 - a.0, b.1 - a.1);
                                        let len2 = d.0 * d.0 + d.1 * d.1;
                                        for k in i + 1..j {
                                            let off =
                                                segment_distance(points[k], points[i], points[j]);
                                            if !(strip || plane && off < 0.998 * deflection) {
                                                continue;
                                            }
                                            let q = uv[k].unwrap();
                                            let t = if len2 > 0. {
                                                (((q.0 - a.0) * d.0 + (q.1 - a.1) * d.1) / len2)
                                                    .clamp(0., 1.)
                                            } else {
                                                0.
                                            };
                                            let image =
                                                view.sheet.value(a.0 + t * d.0, a.1 + t * d.1);
                                            let actual = geom::dist(image, points[k]);
                                            assert!(
                                                actual <= deflection,
                                                "{:?} placement={placement} distortion={distortion} noise={noise} d={deflection} i={i} j={j} k={k} actual={actual}",
                                                surface.kind()
                                            );
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        assert!(
            proved[0] > 10 && proved[1] > 10 && declined > 100,
            "{proved:?} {declined}"
        );
    }

    #[test]
    fn lifted_bounds_decline_nonfinite_or_unresolved_inputs() {
        use geom::Frame;
        let frame = Frame {
            origin: [0.; 3],
            x: [1., 0., 0.],
            y: [0., 1., 0.],
            z: [0., 0., 1.],
        };
        let plane = Surface::Plane { frame };
        let mut uv = vec![Some((0., 0.)), Some((0.5, 0.)), Some((1., 0.))];
        let points = vec![[0., 0., 0.], [0.5, 0., 0.], [1., 0., 0.]];
        let normals = NormalSamples::Sampled(vec![None; 3]);
        for limit in [0., -1., f64::NAN, f64::INFINITY, f64::MIN_POSITIVE] {
            let view = OnSurface {
                native_uv: None,
                sheet: Sheet::new(&plane),
                uv: &uv,
                normals: &normals,
            };
            assert!(!parameter_strip_bound(&view, &points, limit));
            assert!(!plane_projection_bound(&view, &points, limit));
        }
        uv[1] = Some((f64::NAN, 0.));
        let view = OnSurface {
            native_uv: None,
            sheet: Sheet::new(&plane),
            uv: &uv,
            normals: &normals,
        };
        assert!(!parameter_strip_bound(&view, &points, 0.01));
        assert!(!plane_projection_bound(&view, &points, 0.01));
        // Exact cancellation at the samples must not hide intermediate
        // magnitudes whose squared spatial distances could overflow.
        let huge = Surface::Plane {
            frame: Frame {
                x: [1e90, 0., 0.],
                y: [-1e90, 0., 0.],
                ..frame
            },
        };
        let huge_uv = vec![
            Some((1e90, 1e90)),
            Some((1.5e90, 1.5e90)),
            Some((2e90, 2e90)),
        ];
        let zero = vec![[0.; 3]; 3];
        let view = OnSurface {
            native_uv: None,
            sheet: Sheet::new(&huge),
            uv: &huge_uv,
            normals: &normals,
        };
        assert!(!parameter_strip_bound(&view, &zero, 1e300));
        assert!(!plane_projection_bound(&view, &zero, 1e300));
        let other = Surface::Other { kind: "unresolved" };
        let view = OnSurface {
            native_uv: None,
            sheet: Sheet::new(&other),
            uv: &uv,
            normals: &normals,
        };
        assert!(!parameter_strip_bound(&view, &points, 0.01));
        assert!(!plane_projection_bound(&view, &points, 0.01));
    }

    #[test]
    fn angular_shortcut_retains_the_boundary_and_nonfinite_verdicts() {
        for limit in [
            -1.,
            -0.,
            0.,
            1e-30,
            1e-7,
            1e-6,
            0.075,
            0.15,
            0.3,
            std::f64::consts::PI,
            4.,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NAN,
        ] {
            let quick = AngularTest::new(limit, true);
            let mut probes = vec![
                -2.,
                -1.,
                -0.,
                0.,
                1.,
                2.,
                f64::NAN,
                f64::INFINITY,
                f64::NEG_INFINITY,
            ];
            for centre in [limit.cos(), (0.5 * limit).cos()] {
                let (mut lo, mut hi) = (centre, centre);
                for _ in 0..128 {
                    probes.extend([lo, hi]);
                    lo = lo.next_down();
                    hi = hi.next_up();
                }
            }
            probes.extend((0..=4096).map(|k| -1. + 2. * k as f64 / 4096.));
            for dot in probes {
                let a = [dot, 0., 0.];
                let b = [1., 0., 0.];
                assert_eq!(quick.exceeded(a, b), angle(a, b) > limit, "{dot}, {limit}");
            }
        }
    }

    #[test]
    fn constant_normals_keep_missing_samples_and_the_original_angular_verdict() {
        let plane = Surface::Plane {
            frame: geom::Frame {
                origin: [0.; 3],
                x: [1., 0., 0.],
                y: [0., 1., 0.],
                z: [0., 0., 1.],
            },
        };
        let mut cases = 0;
        for normal in [
            None,
            Some([0., 0., 1.]),
            Some([0., 0., 1_f64.next_down()]),
            Some([0., 0., 0.5]),
            Some([0., 0., 0.]),
            Some([f64::NAN, 0., 1.]),
            Some([f64::INFINITY, 0., 1.]),
        ] {
            for angular in [
                None,
                Some(0.),
                Some(-0.1),
                Some(1e-12),
                Some(1e-8),
                Some(0.3),
                Some(std::f64::consts::PI),
                Some(f64::NAN),
                Some(f64::INFINITY),
            ] {
                for mask in 0..4 {
                    for shape in 0..3 {
                        let points: Vec<_> = (0..35)
                            .map(|i| {
                                let x = i as f64 * 0.125;
                                [
                                    x,
                                    if shape == 0 {
                                        0.
                                    } else {
                                        (x * shape as f64).sin()
                                    },
                                    0.,
                                ]
                            })
                            .collect();
                        let uv: Vec<_> = points
                            .iter()
                            .enumerate()
                            .map(|(i, p)| {
                                (!(mask == 1 && i % 4 == 0 || mask == 2 && i == 12 || mask == 3))
                                    .then_some((p[0], p[1]))
                            })
                            .collect();
                        let sampled =
                            NormalSamples::Sampled(uv.iter().map(|p| p.and(normal)).collect());
                        let constant = NormalSamples::Constant(normal);
                        for i in 0..uv.len() {
                            assert_eq!(
                                sampled.at(i, &uv).map(|n| n.map(f64::to_bits)),
                                constant.at(i, &uv).map(|n| n.map(f64::to_bits))
                            );
                        }
                        let view = |normals| OnSurface {
                            native_uv: None,
                            sheet: Sheet::new(&plane),
                            uv: &uv,
                            normals,
                        };
                        let mut keep = vec![false; points.len()];
                        keep[12] = true;
                        let skip: Vec<_> =
                            (0..points.len()).map(|i| mask == 2 && i % 5 == 0).collect();
                        assert_eq!(
                            thin(&points, &keep, &skip, &[view(&sampled)], 0.01, angular),
                            thin(&points, &keep, &skip, &[view(&constant)], 0.01, angular),
                            "normal {normal:?}, angle {angular:?}, mask {mask}, shape {shape}"
                        );
                        cases += 1;
                    }
                }
            }
        }
        assert_eq!(cases, 756);
    }

    #[test]
    fn thinning_keeps_the_ends_and_drops_collinear_points() {
        let points: Vec<V3> = (0..=10).map(|i| [i as f64, 0.0, 0.0]).collect();
        assert_eq!(thin(&points, &[], &[], &[], 0.01, Some(0.3)), vec![0, 10]);
    }

    #[test]
    fn thinning_a_circle_meets_both_deflections() {
        let r = 10.0;
        let points: Vec<V3> = (0..=1000)
            .map(|i| {
                let t = TAU * i as f64 / 1000.0;
                [r * t.cos(), r * t.sin(), 0.0]
            })
            .collect();
        // Coarse chordal deflection: the angular one (0.3 rad per segment) decides.
        let kept = thin(&points, &[], &[], &[], 1.0, Some(0.3));
        assert!(kept.len() > (TAU / 0.3).ceil() as usize, "{}", kept.len());
        // The samples' directions stand for the tangent, so a segment may span the angular
        // deflection plus one sample step, and no more; greedy chords use most of it.
        let step = TAU / 1000.0;
        for w in kept.windows(2) {
            let turn = step * (w[1] - w[0]) as f64;
            assert!(turn <= 0.3 + step + 1e-9, "a segment spans {turn} rad");
        }
        assert!(
            kept.len() <= (TAU / 0.3).ceil() as usize + 3,
            "{}",
            kept.len()
        );
        // Chordal alone.
        let kept = thin(&points, &[], &[], &[], 0.01, None);
        for w in kept.windows(2) {
            let turn = TAU * (w[1] - w[0]) as f64 / 1000.0;
            assert!(r * (1.0 - (turn / 2.0).cos()) <= 0.01 + 1e-9);
        }
    }

    #[test]
    fn a_forced_point_is_kept() {
        let points: Vec<V3> = (0..=10).map(|i| [i as f64, 0.0, 0.0]).collect();
        let mut keep = vec![false; 11];
        keep[4] = true;
        assert_eq!(thin(&points, &keep, &[], &[], 0.01, None), vec![0, 4, 10]);
    }
}
