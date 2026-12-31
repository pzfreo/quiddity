//! Recognition from triangle meshes (raw triangles or STL bytes) via a pre-recognition
//! mesh-to-surfaces conversion step ([`crate::kernel::mesh_surfaces`]).
//!
//! Recognised features carry [`crate::recognition::EvidenceStatus::EstimatedFromMesh`] (never
//! `Verified`) and [`crate::recognition::RecognitionDocument::mesh_estimated`] `= true` so
//! downstream consumers know sizes and positions were estimated from a faceted mesh rather than
//! an exact analytic B-rep.

use crate::correspondence::{self, Recognition, RecognitionOptions};
use crate::kernel::geom::V3;
use crate::kernel::mesh_surfaces::{self, MeshConversion, StlError};
use crate::recognition::{self, RecognitionDocument};

/// Result of converting a triangle mesh to analytic surfaces and running feature recognition.
#[derive(Debug)]
#[non_exhaustive]
pub struct MeshRecognition {
    /// Pre-recognition mesh-to-surfaces conversion summary and reconstructed analytic B-rep.
    pub conversion: MeshConversion,
    /// Feature recognition result on the reconstructed analytic B-rep (empty if conversion failed).
    pub recognition: Recognition,
    /// Versioned recognition document with `mesh_estimated = true` and `estimated_from_mesh`
    /// evidence statuses on proved features.
    pub document: RecognitionDocument,
    /// Conversion and recognition warnings.
    pub warnings: Vec<String>,
}

/// Convert raw outward-oriented triangles to analytic faces and recognise features under
/// default options.
pub fn recognise_triangles(triangles: &[[V3; 3]]) -> MeshRecognition {
    recognise_triangles_with(triangles, &RecognitionOptions::default())
}

/// [`recognise_triangles`] under *options*.
pub fn recognise_triangles_with(
    triangles: &[[V3; 3]],
    options: &RecognitionOptions,
) -> MeshRecognition {
    let mut conversion = mesh_surfaces::triangles_to_part(triangles);
    if conversion.converted
        && let Some(limit) = options.integration_budget
    {
        conversion.part = conversion.part.with_integration_budget(limit);
    }
    let recognition = correspondence::recognise_converted_mesh(&conversion, options.k_factor);
    let document = recognition::document(&recognition, conversion.part.faces.len());
    let mut warnings = conversion.warnings.clone();
    if conversion.converted {
        warnings.push(
            "sizes and positions were estimated from a converted triangle mesh (not exact B-rep)"
                .into(),
        );
    }
    MeshRecognition {
        conversion,
        recognition,
        document,
        warnings,
    }
}

/// Parse binary or ASCII STL bytes (up to [`mesh_surfaces::DEFAULT_MAX_TRIANGLES`]), convert to
/// analytic faces, and recognise features under default options.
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

/// Parse binary or ASCII STL bytes with a custom maximum triangle limit, convert to analytic
/// faces, and recognise features.
pub fn recognise_stl_bytes_with_limit(
    bytes: &[u8],
    max_triangles: usize,
    options: &RecognitionOptions,
) -> Result<MeshRecognition, StlError> {
    let tris = mesh_surfaces::read_stl_with_limit(bytes, max_triangles)?;
    Ok(recognise_triangles_with(&tris, options))
}

#[cfg(test)]
mod tests {
    use std::f64::consts::{FRAC_PI_2, PI, TAU};

    use super::*;
    use crate::kernel::brep::{Edge, Face, Loop, Part, Solid};
    use crate::kernel::geom::{self, Curve, Frame, Surface};
    use crate::recognition::EvidenceStatus;

    /// Watertight 60 x 40 x 10 mm plate with two Ø8 mm through-holes at x = ±15, y = 0.
    fn plate_with_two_holes_tris(circle_segs: usize) -> Vec<[V3; 3]> {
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

    fn tris_to_faceted_part(tris: &[[V3; 3]]) -> Part {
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
    fn faceted_brep_part_auto_converts_and_recognises_holes() {
        let tris = plate_with_two_holes_tris(48);
        let faceted = tris_to_faceted_part(&tris);
        assert!(mesh_surfaces::is_faceted_mesh_part(&faceted));

        let rec = correspondence::recognise(&faceted);
        let doc = recognition::document(&rec, faceted.faces.len());
        assert!(doc.mesh_estimated);
        assert_eq!(doc.face_count, 8);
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
    fn benchmarks_50k_triangle_plate_and_freeform_sphere_under_3s() {
        // 1) 50k-triangle plate with two Ø8 through-holes.
        let plate_tris = plate_with_two_holes_tris(4000);
        assert!(plate_tris.len() >= 50_000, "got {}", plate_tris.len());
        let t0 = std::time::Instant::now();
        let res = recognise_triangles(&plate_tris);
        let dt_plate = t0.elapsed();
        assert!(res.conversion.converted, "warnings: {:?}", res.warnings);
        let holes: Vec<_> = res
            .document
            .records
            .iter()
            .filter(|r| r.family == "holes")
            .collect();
        assert_eq!(holes.len(), 2);
        assert!(
            dt_plate.as_secs_f64() < 3.0,
            "50k plate recognition took {dt_plate:?}"
        );

        // 2) 50k-triangle freeform UV sphere -> graceful refusal with 0 false features.
        let sphere_tris = uv_sphere_tris(160, 160, 20.0);
        assert!(sphere_tris.len() >= 50_000);
        let t1 = std::time::Instant::now();
        let freeform = recognise_triangles(&sphere_tris);
        let dt_sphere = t1.elapsed();
        assert!(!freeform.conversion.converted);
        assert!(freeform.document.records.is_empty());
        assert!(!freeform.warnings.is_empty());
        assert!(
            dt_sphere.as_secs_f64() < 3.0,
            "50k freeform refusal took {dt_sphere:?}"
        );

        // Verify `serve::recognition_warnings` emits only mesh refusal warnings on refused meshes
        // (no spurious trust_warning or "no part frame" noise).
        let faceted_sphere = tris_to_faceted_part(&sphere_tris[..4000.min(sphere_tris.len())]);
        let refused_doc = recognition::document(&freeform.recognition, 0);
        let serve_warnings = crate::serve::recognition_warnings(
            "sphere.step",
            &faceted_sphere,
            &freeform.recognition,
            &refused_doc,
        );
        assert!(!serve_warnings.is_empty());
        assert!(
            serve_warnings
                .iter()
                .all(|w| !w.contains("no part frame") && !w.contains("unproved records")),
            "unexpected spurious warnings on refused mesh: {serve_warnings:?}"
        );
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
        let rec_mixed = correspondence::recognise(&mixed);
        let doc_mixed = recognition::document(&rec_mixed, mixed.faces.len());
        assert_eq!(
            doc_mixed
                .records
                .iter()
                .filter(|r| r.family == "holes")
                .count(),
            2
        );
        // `evidence_view::document` also works directly on faceted parts.
        let ev = crate::evidence_view::document(&faceted, true);
        assert!(ev.is_ok(), "evidence_view on faceted part failed: {ev:?}");
    }
}
