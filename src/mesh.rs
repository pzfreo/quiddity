//! Recognition from triangle meshes: raw triangles, STL bytes, or a STEP part whose solids were
//! imported from a mesh. The mesh is first turned into analytic faces
//! ([`crate::kernel::mesh_surfaces`]), then recognised like any part.
//!
//! **Only on request.** [`crate::correspondence::recognise`], the evidence and the plan read a part as it is, also
//! one made of triangles. Whoever wants a mesh converted calls this module.
//!
//! **Face numbers are the converted part's,** [`MeshRecognition::conversion`]`.part`, in the records and
//! everywhere else. [`MeshConversion::sources`] leads from each of its faces to the triangles, or the
//! faces of the part, that it came from.
//!
//! **Sizes and positions are estimated.** A record on a fitted face is at most
//! [`crate::recognition::EvidenceStatus::EstimatedFromMesh`], never `Verified`; one that lies on exact
//! faces alone, beside a mesh in the same file, keeps its own status. A round face is the one through
//! the corners of its facets.

use crate::correspondence::{self, Recognition, RecognitionOptions};
use crate::kernel::brep::Part;
use crate::kernel::geom::V3;
use crate::kernel::mesh_surfaces::{self, MeshConversion, StlError};
use crate::recognition::{self, RecognitionDocument};

/// A mesh turned into analytic faces, and what was recognised on them.
#[derive(Debug)]
#[non_exhaustive]
pub struct MeshRecognition {
    /// The analytic part, where its faces come from, and what couldn't be converted.
    pub conversion: MeshConversion,
    /// What was recognised on [`MeshConversion::part`]; nothing where that is empty.
    pub recognition: Recognition,
    /// The document of `recognition`.
    pub document: RecognitionDocument,
    /// The conversion's warnings, and that sizes are estimated.
    pub warnings: Vec<String>,
}

fn recognise_conversion(
    mut conversion: MeshConversion,
    options: &RecognitionOptions,
) -> MeshRecognition {
    if let Some(limit) = options.integration_budget {
        conversion.part = conversion.part.with_integration_budget(limit);
    }
    let mut recognition = correspondence::recognise_with(&conversion.part, options);
    recognition
        .estimated_faces
        .clone_from(&conversion.estimated);
    let document = recognition::document(&recognition, conversion.part.faces.len());
    let mut warnings = conversion.warnings.clone();
    warnings.extend(recognition.face_notes.iter().cloned());
    if conversion.converted {
        warnings.push("sizes and positions on converted faces are estimated from a mesh".into());
    }
    MeshRecognition {
        conversion,
        recognition,
        document,
        warnings,
    }
}

/// Convert outward-oriented triangles, in millimetres, to analytic faces and recognise their
/// features.
pub fn recognise_triangles(triangles: &[[V3; 3]]) -> MeshRecognition {
    recognise_triangles_with(triangles, &RecognitionOptions::default())
}

/// [`recognise_triangles`] under *options*.
pub fn recognise_triangles_with(
    triangles: &[[V3; 3]],
    options: &RecognitionOptions,
) -> MeshRecognition {
    recognise_conversion(mesh_surfaces::triangles_to_part(triangles), options)
}

/// Convert the mesh solids of *part*, such as a STEP file written from an STL, each by itself, and
/// recognise the features of the result, exact solids included. A mesh solid that can't be converted
/// is left out, with a warning. `None` for a part without a mesh solid: recognise that as it is.
pub fn recognise_faceted_part(part: &Part) -> Option<MeshRecognition> {
    recognise_faceted_part_with(part, &RecognitionOptions::default())
}

/// [`recognise_faceted_part`] under *options*.
pub fn recognise_faceted_part_with(
    part: &Part,
    options: &RecognitionOptions,
) -> Option<MeshRecognition> {
    let conversion = mesh_surfaces::faceted_part_to_surfaces(part)?;
    Some(recognise_conversion(conversion, options))
}

/// Read binary or ASCII STL bytes of up to [`mesh_surfaces::DEFAULT_MAX_TRIANGLES`], taken as
/// millimetres, convert them to analytic faces, and recognise their features.
pub fn recognise_stl_bytes(bytes: &[u8]) -> Result<MeshRecognition, StlError> {
    recognise_stl_bytes_with(bytes, &RecognitionOptions::default())
}

/// [`recognise_stl_bytes`] under *options*.
pub fn recognise_stl_bytes_with(
    bytes: &[u8],
    options: &RecognitionOptions,
) -> Result<MeshRecognition, StlError> {
    let tris = mesh_surfaces::read_stl(bytes)?;
    Ok(recognise_triangles_with(&tris, options))
}

/// [`recognise_stl_bytes_with`] for a file of up to *max_triangles*.
pub fn recognise_stl_bytes_with_limit(
    bytes: &[u8],
    max_triangles: usize,
    options: &RecognitionOptions,
) -> Result<MeshRecognition, StlError> {
    let tris = mesh_surfaces::read_stl_with_limit(bytes, max_triangles)?;
    Ok(recognise_triangles_with(&tris, options))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::f64::consts::{FRAC_PI_2, PI, TAU};

    use super::*;
    use crate::kernel::brep::{Edge, Face, Loop, Part, Solid};
    use crate::kernel::geom::{self, Curve, Frame, Surface};
    use crate::recognition::EvidenceStatus;

    /// Watertight 60 x 40 x 10 mm plate with two Ø8 mm through-holes at x = ±15, y = 0.
    pub(crate) fn plate_with_two_holes_tris(circle_segs: usize) -> Vec<[V3; 3]> {
        let (hy, z0, z1) = (20.0_f64, 0.0_f64, 10.0_f64);
        let r = 4.0_f64;
        let q = circle_segs / 4;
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

    pub(crate) fn tris_to_faceted_part(tris: &[[V3; 3]]) -> Part {
        use std::collections::HashMap;
        let q = 1e-5;
        let mut vmap: HashMap<[i64; 3], usize> = HashMap::new();
        let mut verts: Vec<V3> = Vec::new();
        let tri_ids: Vec<[usize; 3]> = tris
            .iter()
            .map(|tri| {
                tri.map(|p| {
                    let key = [
                        (p[0] / q + 0.371_928_3).floor() as i64,
                        (p[1] / q + 0.618_033_9).floor() as i64,
                        (p[2] / q + 0.271_828_1).floor() as i64,
                    ];
                    *vmap.entry(key).or_insert_with(|| {
                        let id = verts.len();
                        verts.push(p);
                        id
                    })
                })
            })
            .collect();
        let mut edge_map: HashMap<(usize, usize), usize> = HashMap::new();
        let mut edges: Vec<Edge> = Vec::new();
        let mut faces: Vec<Face> = Vec::new();
        for ids in tri_ids {
            let p = ids.map(|i| verts[i]);
            let n = geom::unit(geom::cross(geom::sub(p[1], p[0]), geom::sub(p[2], p[0]))).unwrap();
            let x = geom::default_x_axis(n);
            let frame = Frame::new(p[0], x, geom::cross(n, x), n);
            let mut uses = Vec::with_capacity(3);
            for k in 0..3 {
                let a = ids[k];
                let b = ids[(k + 1) % 3];
                let (key, fwd) = if a < b {
                    ((a, b), true)
                } else {
                    ((b, a), false)
                };
                let eid = *edge_map.entry(key).or_insert_with(|| {
                    let id = edges.len();
                    let pa = verts[key.0];
                    let pb = verts[key.1];
                    let dir = geom::unit(geom::sub(pb, pa)).unwrap();
                    edges.push(Edge::new(
                        Curve::Line { origin: pa, dir },
                        pa,
                        pb,
                        key,
                        true,
                        vec![pa, pb],
                    ));
                    id
                });
                uses.push((eid, fwd));
            }
            let mut face = Face::new(Surface::Plane { frame }, vec![Loop::new(uses)]);
            face.solid = Some(0);
            faces.push(face);
        }
        let all = (0..faces.len()).collect();
        Part::new(faces, edges, vec![Solid::new(all)])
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
    fn recognises_two_8mm_through_holes_from_mesh_and_marks_estimated_from_mesh() {
        let tris = plate_with_two_holes_tris(64);
        let res = recognise_triangles(&tris);
        assert!(res.conversion.converted, "warnings: {:?}", res.warnings);
        assert!(res.document.mesh_estimated);
        assert_eq!(res.document.face_count, 8);

        let holes: Vec<_> = res
            .document
            .records
            .iter()
            .filter(|r| r.family == "holes")
            .collect();
        assert_eq!(holes.len(), 2, "expected 2 holes, got {holes:?}");
        for h in &holes {
            assert_eq!(h.evidence_status, EvidenceStatus::EstimatedFromMesh);
            let dia = h.parameters["diameter"].as_f64().unwrap();
            assert!((dia - 8.0).abs() < 0.05, "unexpected diameter {dia}");
            assert_eq!(h.parameters["bottom"], "through");
            let depth = h.parameters["depth"].as_f64().unwrap();
            assert!((depth - 10.0).abs() < 0.05, "unexpected depth {depth}");
        }
        // Check JSON serialisation uses exact `"estimated_from_mesh"`.
        let val = serde_json::to_value(&res.document).unwrap();
        assert_eq!(val["mesh_estimated"], true);
        let first_hole = val["records"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["family"] == "holes")
            .unwrap();
        assert_eq!(first_hole["evidence_status"], "estimated_from_mesh");
    }

    #[test]
    fn a_faceted_part_is_converted_on_request_only() {
        let tris = plate_with_two_holes_tris(48);
        let faceted = tris_to_faceted_part(&tris);
        assert!(mesh_surfaces::is_faceted_mesh_part(&faceted));

        // Recognised as it is read: its own face numbers, nothing estimated.
        let rec = correspondence::recognise(&faceted);
        let doc = recognition::document(&rec, faceted.faces.len());
        assert!(!doc.mesh_estimated);
        assert_eq!(doc.face_count, faceted.faces.len());
        assert!(doc.records.iter().all(|r| r.family != "holes"));

        let res = recognise_faceted_part(&faceted).unwrap();
        let doc = &res.document;
        assert!(doc.mesh_estimated);
        assert_eq!(doc.face_count, 8);
        // Every triangle belongs to one of the faces, and a hole's to its wall.
        let mut all: Vec<usize> = res.conversion.sources.concat();
        all.sort_unstable();
        assert_eq!(all, (0..faceted.faces.len()).collect::<Vec<_>>());
        let wall = doc.records.iter().find(|r| r.family == "holes").unwrap();
        for &t in &res.conversion.sources[wall.faces[0]] {
            assert!(faceted.face_normal(t, 0.0, 0.0).unwrap()[2].abs() < 1e-9);
        }
        let holes: Vec<_> = doc.records.iter().filter(|r| r.family == "holes").collect();
        assert_eq!(holes.len(), 2);
        assert!(
            holes
                .iter()
                .all(|h| h.evidence_status == EvidenceStatus::EstimatedFromMesh)
        );
    }

    #[test]
    fn simple_tetrahedron_is_not_misclassified_as_faceted_mesh() {
        let tet_tris = [
            [[0.0, 0.0, 0.0], [0.0, 10.0, 0.0], [10.0, 0.0, 0.0]],
            [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 0.0, 10.0]],
            [[10.0, 0.0, 0.0], [0.0, 10.0, 0.0], [0.0, 0.0, 10.0]],
            [[0.0, 10.0, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0, 10.0]],
        ];
        let tet = tris_to_faceted_part(&tet_tris);
        assert!(!mesh_surfaces::is_faceted_mesh_part(&tet));
    }

    #[test]
    fn large_meshes_convert_or_are_refused() {
        // 1) 50k-triangle plate with two Ø8 through-holes.
        let plate_tris = plate_with_two_holes_tris(4000);
        assert!(plate_tris.len() >= 50_000, "got {}", plate_tris.len());
        let res = recognise_triangles(&plate_tris);
        assert!(res.conversion.converted, "warnings: {:?}", res.warnings);
        let holes: Vec<_> = res
            .document
            .records
            .iter()
            .filter(|r| r.family == "holes")
            .collect();
        assert_eq!(holes.len(), 2);

        // 2) 50k-triangle freeform UV sphere -> graceful refusal with 0 false features.
        let sphere_tris = uv_sphere_tris(160, 160, 20.0);
        assert!(sphere_tris.len() >= 50_000);
        let freeform = recognise_triangles(&sphere_tris);
        assert!(!freeform.conversion.converted);
        assert!(freeform.document.records.is_empty());
        assert!(!freeform.warnings.is_empty());
    }

    fn radial_ring_plate(outer: &[[f64; 2]], inner: &[[f64; 2]], z0: f64, z1: f64) -> Vec<[V3; 3]> {
        let n = outer.len();
        let mut tris = Vec::new();
        for k in 0..n {
            let k1 = (k + 1) % n;
            let (o0, o1, i0, i1) = (outer[k], outer[k1], inner[k], inner[k1]);
            tris.push([[o0[0], o0[1], z0], [o1[0], o1[1], z0], [o1[0], o1[1], z1]]);
            tris.push([[o0[0], o0[1], z0], [o1[0], o1[1], z1], [o0[0], o0[1], z1]]);
            tris.push([[i0[0], i0[1], z1], [o0[0], o0[1], z1], [o1[0], o1[1], z1]]);
            tris.push([[i0[0], i0[1], z1], [o1[0], o1[1], z1], [i1[0], i1[1], z1]]);
            tris.push([[i0[0], i0[1], z0], [o1[0], o1[1], z0], [o0[0], o0[1], z0]]);
            tris.push([[i0[0], i0[1], z0], [i1[0], i1[1], z0], [o1[0], o1[1], z0]]);
            tris.push([[i0[0], i0[1], z0], [i1[0], i1[1], z1], [i1[0], i1[1], z0]]);
            tris.push([[i0[0], i0[1], z0], [i0[0], i0[1], z1], [i1[0], i1[1], z1]]);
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
            [0, 3, 2, 1],
            [4, 5, 6, 7],
            [0, 1, 5, 4],
            [2, 3, 7, 6],
            [0, 4, 7, 3],
            [1, 2, 6, 5],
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

    /// Build a square plate ([-hx,hx] x [-hy,hy] x [0,z_top]) with an axisymmetric top-entry
    /// cavity or boss defined by radial profile rings `(r, z)` from top outer rim inward.
    fn plate_with_axial_profile(
        hx: f64,
        hy: f64,
        z_top: f64,
        segs: usize,
        // Consecutive rings `(r, z)` starting at `z_top` down to the cavity floor or up to boss top.
        // If the last ring has `r == 0.0`, it closes at a point (drill-point apex or flat center).
        profile: &[(f64, f64)],
    ) -> Vec<[V3; 3]> {
        let angles: Vec<f64> = (0..segs).map(|k| TAU * k as f64 / segs as f64).collect();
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
        let ring_pts = |r: f64, z: f64| -> Vec<V3> {
            angles
                .iter()
                .map(|&a| [r * a.cos(), r * a.sin(), z])
                .collect()
        };
        let mut tris = Vec::new();
        let first_ring = ring_pts(profile[0].0, z_top);
        let bottom_through = profile
            .last()
            .is_some_and(|&(r, z)| r > 0.0 && z.abs() < 1e-9);
        let last_ring = if bottom_through {
            ring_pts(profile.last().unwrap().0, 0.0)
        } else {
            Vec::new()
        };
        for k in 0..segs {
            let k1 = (k + 1) % segs;
            let (o0, o1) = (outer[k], outer[k1]);
            // Outer box walls
            tris.push([
                [o0[0], o0[1], 0.0],
                [o1[0], o1[1], 0.0],
                [o1[0], o1[1], z_top],
            ]);
            tris.push([
                [o0[0], o0[1], 0.0],
                [o1[0], o1[1], z_top],
                [o0[0], o0[1], z_top],
            ]);
            // Top annular cap from first_ring to outer
            tris.push([first_ring[k], [o0[0], o0[1], z_top], [o1[0], o1[1], z_top]]);
            tris.push([first_ring[k], [o1[0], o1[1], z_top], first_ring[k1]]);
            // Bottom cap
            if bottom_through {
                tris.push([last_ring[k], [o1[0], o1[1], 0.0], [o0[0], o0[1], 0.0]]);
                tris.push([last_ring[k], last_ring[k1], [o1[0], o1[1], 0.0]]);
            } else {
                tris.push([[0.0, 0.0, 0.0], [o1[0], o1[1], 0.0], [o0[0], o0[1], 0.0]]);
            }
        }
        for w in profile.windows(2) {
            let (r0, z0) = w[0];
            let (r1, z1) = w[1];
            let a = ring_pts(r0, z0);
            if r1 == 0.0 {
                let apex = [0.0, 0.0, z1];
                for k in 0..segs {
                    let k1 = (k + 1) % segs;
                    tris.push([apex, a[k], a[k1]]);
                }
            } else {
                let b = ring_pts(r1, z1);
                for k in 0..segs {
                    let k1 = (k + 1) % segs;
                    // Top cap has edge first_ring[k1] -> first_ring[k], so profile walls run
                    // a[k] -> a[k1] at the top and b[k1] -> b[k] at the bottom.
                    tris.push([a[k], a[k1], b[k1]]);
                    tris.push([a[k], b[k1], b[k]]);
                }
            }
        }
        tris
    }

    #[test]
    fn recognises_blind_drill_point_cbore_csink_boss_obround_slot_fillets_void_and_mixed_solids() {
        // 1. Flat-bottom blind hole (Ø8 x 6 mm deep in 30 x 30 x 12 plate).
        let blind_flat =
            plate_with_axial_profile(15.0, 15.0, 12.0, 32, &[(4.0, 12.0), (4.0, 6.0), (0.0, 6.0)]);
        let r_flat = recognise_triangles(&blind_flat);
        assert!(
            r_flat.conversion.converted,
            "flat blind: {:?}",
            r_flat.warnings
        );
        let h_flat: Vec<_> = r_flat
            .document
            .records
            .iter()
            .filter(|r| r.family == "holes")
            .collect();
        assert_eq!(h_flat.len(), 1);
        assert_eq!(h_flat[0].parameters["bottom"], "flat");
        assert_eq!(h_flat[0].evidence_status, EvidenceStatus::EstimatedFromMesh);

        // 2. 118-degree drill-point blind hole (Ø8, 6 mm cylindrical + 118° cone tip).
        let z_apex = 6.0 - 4.0 / 59.0_f64.to_radians().tan();
        let blind_drill = plate_with_axial_profile(
            15.0,
            15.0,
            12.0,
            32,
            &[(4.0, 12.0), (4.0, 6.0), (0.0, z_apex)],
        );
        let r_drill = recognise_triangles(&blind_drill);
        assert!(
            r_drill.conversion.converted,
            "drill point: {:?}",
            r_drill.warnings
        );
        let h_drill: Vec<_> = r_drill
            .document
            .records
            .iter()
            .filter(|r| r.family == "holes")
            .collect();
        assert_eq!(h_drill.len(), 1);
        assert_eq!(h_drill[0].parameters["bottom"], "drill_point");
        assert_eq!(
            h_drill[0].evidence_status,
            EvidenceStatus::EstimatedFromMesh
        );

        // 3. Counterbored through-hole (Ø14 x 4 mm cbore over Ø8 through bore).
        let cbore = plate_with_axial_profile(
            20.0,
            20.0,
            12.0,
            32,
            &[(7.0, 12.0), (7.0, 8.0), (4.0, 8.0), (4.0, 0.0)],
        );
        let r_cbore = recognise_triangles(&cbore);
        assert!(
            r_cbore.conversion.converted,
            "cbore: {:?}",
            r_cbore.warnings
        );
        let h_cbore: Vec<_> = r_cbore
            .document
            .records
            .iter()
            .filter(|r| r.family == "holes")
            .collect();
        assert_eq!(h_cbore.len(), 1);
        assert!(
            h_cbore[0].parameters["cbore"].is_object(),
            "expected counterbore on hole: {:?}",
            h_cbore[0].parameters
        );

        // 4. Countersunk through-hole (90-degree Ø14 csink into Ø8 through bore).
        let csink =
            plate_with_axial_profile(20.0, 20.0, 12.0, 32, &[(7.0, 12.0), (4.0, 9.0), (4.0, 0.0)]);
        let r_csink = recognise_triangles(&csink);
        assert!(
            r_csink.conversion.converted,
            "csink: {:?}",
            r_csink.warnings
        );
        let h_csink: Vec<_> = r_csink
            .document
            .records
            .iter()
            .filter(|r| r.family == "holes")
            .collect();
        assert_eq!(h_csink.len(), 1);
        assert!(
            h_csink[0].parameters["csink"].is_object(),
            "expected countersink on hole: {:?}",
            h_csink[0].parameters
        );

        // 5. Cylindrical boss on a plate (Ø14 x 8 mm tall boss on 40 x 40 x 10 plate).
        let boss = plate_with_axial_profile(
            20.0,
            20.0,
            10.0,
            32,
            &[(7.0, 10.0), (7.0, 18.0), (0.0, 18.0)],
        );
        let r_boss = recognise_triangles(&boss);
        assert!(r_boss.conversion.converted, "boss: {:?}", r_boss.warnings);
        assert!(
            r_boss
                .document
                .records
                .iter()
                .any(|r| r.family == "bosses"
                    && r.evidence_status == EvidenceStatus::EstimatedFromMesh),
            "expected boss record, got {:?}",
            r_boss.document.records
        );

        // 6. Obround rounded through-slot in 60 x 40 x 10 plate.
        let (hx, hy, sr, sh) = (30.0_f64, 20.0_f64, 4.0_f64, 8.0_f64);
        let mut slot = Vec::new();
        for s in 0..=16 {
            let a = -FRAC_PI_2 + PI * s as f64 / 16.0;
            slot.push([sh + sr * a.cos(), sr * a.sin()]);
        }
        for s in 0..=16 {
            let a = FRAC_PI_2 + PI * s as f64 / 16.0;
            slot.push([-sh + sr * a.cos(), sr * a.sin()]);
        }
        let outer: Vec<[f64; 2]> = slot
            .iter()
            .map(|&[x, y]| {
                let t = (if x.abs() > 1e-12 {
                    hx / x.abs()
                } else {
                    f64::INFINITY
                })
                .min(if y.abs() > 1e-12 {
                    hy / y.abs()
                } else {
                    f64::INFINITY
                });
                [x * t, y * t]
            })
            .collect();
        let slot_tris = radial_ring_plate(&outer, &slot, 0.0, 10.0);
        let r_slot = recognise_triangles(&slot_tris);
        assert!(
            r_slot.conversion.converted,
            "obround slot: {:?}",
            r_slot.warnings
        );
        assert!(
            r_slot
                .document
                .records
                .iter()
                .any(|r| (r.family == "slots" || r.family == "oriented_slots")
                    && r.evidence_status == EvidenceStatus::EstimatedFromMesh),
            "expected slot record, got {:?}",
            r_slot.document.records
        );

        // 7. Hollow box with enclosed interior void -> 1 solid + InteriorVoid record.
        let mut hollow = box_tris([-20.0, -20.0, 0.0], [20.0, 20.0, 20.0], false);
        hollow.extend(box_tris([-8.0, -8.0, 5.0], [8.0, 8.0, 15.0], true));
        let r_void = recognise_triangles(&hollow);
        assert!(r_void.conversion.converted, "void: {:?}", r_void.warnings);
        assert_eq!(r_void.conversion.part.solids.len(), 1);
        assert!(
            r_void
                .document
                .records
                .iter()
                .any(|r| r.family == "interior_voids"),
            "expected interior_voids record, got {:?}",
            r_void.document.records
        );

        // 8. Mixed 2-solid Part (1 faceted STL plate-with-holes + 1 exact analytic box) +
        //    evidence_view projection on faceted part.
        let faceted = tris_to_faceted_part(&plate_with_two_holes_tris(32));
        // Build an exact 6-face analytic box solid shifted far away at x in [100, 120].
        let analytic_box = {
            let conv_box = mesh_surfaces::triangles_to_part(&box_tris(
                [100.0, 0.0, 0.0],
                [120.0, 20.0, 10.0],
                false,
            ));
            assert!(conv_box.converted);
            conv_box.part
        };
        assert!(!mesh_surfaces::is_faceted_mesh_part(&analytic_box));
        // Combine faceted solid 0 and analytic solid 1 into one multi-solid Part.
        let edge_off = faceted.edges.len();
        let mut faces = faceted.faces.clone();
        let mut edges = faceted.edges.clone();
        let mut v_off = 0usize;
        for ed in &edges {
            v_off = v_off.max(ed.vertices.0 + 1).max(ed.vertices.1 + 1);
        }
        for ed in &analytic_box.edges {
            let mut c = ed.clone();
            c.vertices = (c.vertices.0 + v_off, c.vertices.1 + v_off);
            edges.push(c);
        }
        let mut s1_faces = Vec::new();
        for f in &analytic_box.faces {
            let mut cf = f.clone();
            cf.solid = Some(1);
            for lp in &mut cf.loops {
                for (e, _) in &mut lp.edges {
                    *e += edge_off;
                }
            }
            s1_faces.push(faces.len());
            faces.push(cf);
        }
        let mixed = Part::new(
            faces,
            edges,
            vec![faceted.solids[0].clone(), Solid::new(s1_faces)],
        );
        assert!(mesh_surfaces::is_faceted_mesh_part(&mixed));
        let conv_mixed = mesh_surfaces::faceted_part_to_surfaces(&mixed).unwrap();
        assert!(
            conv_mixed.converted,
            "mixed warnings: {:?}",
            conv_mixed.warnings
        );
        assert_eq!(conv_mixed.part.solids.len(), 2);
        let res = recognise_faceted_part(&mixed).unwrap();
        let holes = res.document.records.iter().filter(|r| r.family == "holes");
        assert_eq!(holes.count(), 2);
    }

    /// Two parts in one, with vertices and edges of their own.
    pub(crate) fn both(a: &Part, b: &Part) -> Part {
        let (mut faces, mut edges) = (a.faces.clone(), a.edges.clone());
        let past = edges.iter().map(|e| e.vertices.0.max(e.vertices.1) + 1);
        let (past, edge_off) = (past.max().unwrap_or(0), edges.len());
        for e in &b.edges {
            let mut e = e.clone();
            e.vertices = (e.vertices.0 + past, e.vertices.1 + past);
            edges.push(e);
        }
        let first = faces.len();
        for f in &b.faces {
            let mut f = f.clone();
            f.solid = Some(1);
            for use_ in f.loops.iter_mut().flat_map(|lp| &mut lp.edges) {
                use_.0 += edge_off;
            }
            faces.push(f);
        }
        let solids = vec![
            Solid::new((0..first).collect()),
            Solid::new((first..faces.len()).collect()),
        ];
        Part::new(faces, edges, solids)
    }

    /// An exact plate with two holes beside a mesh: its holes stay found and verified, whether the
    /// mesh can be converted or not, and lead back to the faces they were read from.
    #[test]
    fn exact_solids_beside_a_mesh_keep_their_features() {
        let exact = mesh_surfaces::triangles_to_part(&plate_with_two_holes_tris(64)).part;
        let far = |tris: Vec<[V3; 3]>| -> Vec<[V3; 3]> {
            let by = |p: V3| [p[0], p[1], p[2] + 100.0];
            tris.into_iter().map(|t| t.map(by)).collect()
        };
        for (mesh, left_out, estimated) in [
            (uv_sphere_tris(12, 24, 20.0), vec![1], 0),
            (plate_with_two_holes_tris(48), vec![], 2),
        ] {
            let mixed = both(&exact, &tris_to_faceted_part(&far(mesh)));
            let res = recognise_faceted_part(&mixed).unwrap();
            assert_eq!(res.conversion.left_out, left_out);
            assert_eq!(res.conversion.converted, left_out.is_empty());
            assert_eq!(res.document.mesh_estimated, estimated > 0);
            assert!(!res.warnings.is_empty());
            let holes = || res.document.records.iter().filter(|r| r.family == "holes");
            let with = |status| holes().filter(|r| r.evidence_status == status).count();
            assert_eq!(with(EvidenceStatus::Verified), 2);
            assert_eq!(with(EvidenceStatus::EstimatedFromMesh), estimated);
            for hole in holes().filter(|r| r.evidence_status == EvidenceStatus::Verified) {
                let wall = hole.faces[0];
                let [read] = res.conversion.sources[wall][..] else {
                    panic!("an exact face comes from one face");
                };
                let radius = |s: &Surface| match s {
                    Surface::Cylinder { radius, .. } => *radius,
                    _ => panic!("a hole's wall"),
                };
                let found = radius(&res.conversion.part.faces[wall].surface);
                assert_eq!(found, radius(&mixed.faces[read].surface));
            }
        }
    }

    /// A bar of twelve sides and a round one meshed coarsely are the same mesh: it is read as round,
    /// with a warning. With thirty-six facets it is round.
    #[test]
    fn coarse_facets_are_named() {
        let bar = |sides: usize| {
            let at = |k: usize, z: f64| {
                let (s, c) = (TAU * (k % sides) as f64 / sides as f64).sin_cos();
                [10.0 * c, 10.0 * s, z]
            };
            let mut tris = Vec::new();
            for k in 0..sides {
                let (a, b) = (at(k, 0.0), at(k + 1, 0.0));
                let (c, d) = (at(k, 10.0), at(k + 1, 10.0));
                tris.extend([[a, b, d], [a, d, c]]);
                tris.extend([[[0.0; 3], b, a], [[0.0, 0.0, 10.0], c, d]]);
            }
            recognise_triangles(&tris)
        };
        for (sides, coarse) in [(12, true), (36, false)] {
            let res = bar(sides);
            assert_eq!(res.conversion.cylinder_count, 1);
            let named = res.warnings.iter().any(|w| w.contains("true polygon"));
            assert_eq!(named, coarse, "{sides}: {:?}", res.warnings);
        }
    }
}
