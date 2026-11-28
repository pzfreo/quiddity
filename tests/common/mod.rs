//! Internal Rust regression adapters for legacy input call names and private recognition hooks.

#![allow(dead_code)]

mod references;
pub use references::*;

use std::path::PathBuf;

use quiddity::Part;
use quiddity::features::chamfers::recognise_chamfers;
use quiddity::features::countersinks::recognise_countersinks;
use quiddity::features::fillets::recognise_fillets;
use quiddity::features::hole_patterns::recognise_hole_patterns;
use quiddity::features::holes::{HoleRecord, recognise_holes};
use quiddity::kernel::geom::SurfaceType;
use serde_json::Value;

/// Inventory hints a Python call may pass (precomputed from the same part); the port computes
/// its own, so they are not options.
const HINTS: [&str; 2] = ["cyls", "face_edges"];

/// A recogniser's options from a captured call's keyword arguments; an argument the port does
/// not know is an error, never a silent default.
pub fn options<T: serde::de::DeserializeOwned>(kwargs: &Value) -> T {
    let mut kwargs = kwargs.clone();
    if let Some(map) = kwargs.as_object_mut() {
        map.retain(|k, _| !HINTS.contains(&k.as_str()));
    }
    serde_json::from_value(kwargs.clone()).unwrap_or_else(|e| panic!("options {kwargs}: {e}"))
}

/// The port's answer, as JSON, to a Python recogniser called on a part with these options.
/// Hole patterns over a part mean "patterns of the part's holes with countersinks composed".
pub fn recognise(function: &str, part: &Part, kwargs: &Value) -> Value {
    match function {
        "recognise_fillets" => json(recognise_fillets(part, &options(kwargs))),
        "recognise_chamfers" => json(recognise_chamfers(part, &options(kwargs))),
        "recognise_countersinks" => json(recognise_countersinks(part)),
        "recognise_bosses" => json(quiddity::recognise_bosses(part)),
        "recognise_paired_ramp_steps" => json(quiddity::recognise_paired_ramp_steps(part)),
        "recognise_flats" => json(quiddity::recognise_flats(part)),
        "recognise_angled_steps" => json(quiddity::recognise_angled_steps(part)),
        "recognise_oriented_chamfers" => json(quiddity::recognise_oriented_chamfers(
            part,
            &options(kwargs),
        )),
        "recognise_circular_face_patterns" => {
            json(quiddity::recognise_circular_face_patterns(part))
        }
        "recognise_face_levels" => json(quiddity::recognise_face_levels(part, &options(kwargs))),
        "recognise_risers" => json(quiddity::recognise_risers(part, &options(kwargs))),
        "recognise_holes" => json(recognise_holes(part, &options(kwargs))),
        "recognise_thin_wall_bodies" => json(quiddity::recognise_thin_wall_bodies(part)),
        "recognise_interior_voids" => json(quiddity::recognise_interior_voids(part)),
        "recognise_through_steps" => json(quiddity::recognise_through_steps(part)),
        "recognise_oblique_through_steps" => json(quiddity::recognise_oblique_through_steps(part)),
        "recognise_circular_blind_steps" => json(quiddity::recognise_circular_blind_steps(part)),
        "recognise_turned_steps" => json(quiddity::recognise_turned_steps(part)),
        "recognise_round_bottom_blind_slots" => {
            json(quiddity::recognise_round_bottom_blind_slots(part))
        }
        "recognise_rectangular_blind_slots" => {
            json(quiddity::recognise_rectangular_blind_slots(part))
        }
        "recognise_gusset_ribs" => json(quiddity::recognise_gusset_ribs(part)),
        "recognise_grooves" => json(quiddity::recognise_grooves(part)),
        "recognise_plates" => json(quiddity::recognise_plates(part, &options(kwargs))),
        "recognise_double_d_bores" => {
            json(quiddity::recognise_double_d_bores(part, &options(kwargs)))
        }
        "recognise_edge_open_circular_pockets" => {
            json(quiddity::recognise_edge_open_circular_pockets(part))
        }
        "recognise_edge_open_prismatic_recesses" => {
            json(quiddity::recognise_edge_open_prismatic_recesses(part))
        }
        "recognise_blends" => json(quiddity::recognise_blends(part)),
        "recognise_sheet_metal_bodies" => json(
            quiddity::recognise_sheet_metal_bodies(part, &options(kwargs))
                .unwrap_or_else(|e| panic!("{e}")),
        ),
        "recognise_slots" => json(quiddity::recognise_slots(part)),
        "recognise_pockets" => json(quiddity::recognise_pockets(part)),
        "recognise_channels" => json(quiddity::recognise_channels(part)),
        // Over a part: the patterns among the part's slots or pockets.
        "recognise_slot_patterns" => json(quiddity::recognise_slot_patterns(
            &quiddity::recognise_slots(part),
        )),
        "recognise_pocket_patterns" => json(quiddity::recognise_pocket_patterns(
            &quiddity::recognise_pockets(part),
        )),
        "recognise_repeating_radial_profiles" => json(
            quiddity::recognise_repeating_radial_profiles(part, &options(kwargs)),
        ),
        "recognise_freeform_surfaces" => json(quiddity::recognise_freeform_surfaces(part)),
        "recognise_polygonal_bosses" => {
            json(quiddity::recognise_polygonal_bosses(part, &options(kwargs)))
        }
        "recognise_polygonal_stock" => {
            json(quiddity::recognise_polygonal_stock(part, &options(kwargs)))
        }
        "recognise_passages" => json(quiddity::recognise_passages(part)),
        // A refusal is an answer Python never gives, so it shows as a difference.
        "recognise_section_passages" => match quiddity::recognise_section_passages(part) {
            Ok(found) => json(found),
            Err(e) => serde_json::json!({ "refused": e.to_string() }),
        },
        "recognise_prismatic_pockets" => json(quiddity::recognise_prismatic_pockets(part)),
        "recognise_oriented_slots" => match quiddity::recognise_oriented_slots(part) {
            Ok(found) => json(found),
            Err(e) => serde_json::json!({ "refused": e.to_string() }),
        },
        // Over a part: the patterns among the part's oriented slots.
        "recognise_oriented_slot_patterns" => match quiddity::recognise_oriented_slots(part) {
            Ok(slots) => json(quiddity::recognise_oriented_slot_patterns(&slots)),
            Err(e) => serde_json::json!({ "refused": e.to_string() }),
        },
        "recognise_rectangular_pads" => {
            match quiddity::recognise_rectangular_pads(part, &options(kwargs)) {
                Ok(found) => json(found),
                Err(e) => serde_json::json!({ "refused": e.to_string() }),
            }
        }
        // Over a part: the patterns among the part's gusset ribs.
        "recognise_gusset_rib_patterns" => json(quiddity::recognise_gusset_rib_patterns(
            &quiddity::recognise_gusset_ribs(part),
        )),
        // Over a part: the patterns among the part's holes found with these hole options.
        "recognise_hole_patterns" => json(recognise_hole_patterns(&recognise_holes(
            part,
            &options(kwargs),
        ))),
        other => panic!("{other} is not ported"),
    }
}

/// The defining faces (sorted) of each occurrence the port's evidence path publishes, or `Err`
/// when it refuses, for a Python recogniser called on a part with these options.
pub fn defining(function: &str, part: &Part, kwargs: &Value) -> Result<Vec<Vec<usize>>, String> {
    use quiddity::features::{Context, Occurrence, chamfers, countersinks, fillets, holes};
    fn faces<R>(found: Vec<Occurrence<R>>) -> Vec<Vec<usize>> {
        found
            .into_iter()
            .map(|o| {
                let mut d = o.defining;
                d.sort_unstable();
                d
            })
            .collect()
    }
    let ctx = Context::new(part);
    let result = match function {
        "recognise_fillets" => fillets::discover_verified(&ctx, &options(kwargs)).map(faces),
        "recognise_chamfers" => chamfers::discover_verified(&ctx, &options(kwargs)).map(faces),
        "recognise_countersinks" => countersinks::discover_verified(&ctx).map(faces),
        "recognise_bosses" => quiddity::features::bosses::discover_verified(&ctx).map(faces),
        "recognise_paired_ramp_steps" => {
            quiddity::features::paired_ramp_steps::discover_verified(&ctx).map(faces)
        }
        "recognise_flats" => quiddity::features::flats::discover_verified(&ctx).map(faces),
        "recognise_angled_steps" => {
            quiddity::features::angled_steps::discover_verified(&ctx).map(faces)
        }
        "recognise_oriented_chamfers" => {
            quiddity::features::oriented_chamfers::discover_verified(&ctx, &options(kwargs))
                .map(faces)
        }
        "recognise_circular_face_patterns" => {
            quiddity::features::circular_face_patterns::discover_verified(&ctx).map(faces)
        }
        "recognise_holes" => {
            let opts: quiddity::HoleOptions = options(kwargs);
            let seats = if opts.with_countersinks {
                countersinks::discover(&ctx)
            } else {
                vec![]
            };
            holes::discover_verified(&ctx, &seats).map(faces)
        }
        "recognise_thin_wall_bodies" => {
            quiddity::features::thin_walls::discover_verified(&ctx).map(faces)
        }
        "recognise_interior_voids" => {
            quiddity::features::interior_voids::discover_verified(&ctx).map(faces)
        }
        "recognise_through_steps" => {
            quiddity::features::through_steps::discover_verified(&ctx).map(faces)
        }
        "recognise_oblique_through_steps" => {
            quiddity::features::oblique_through_steps::discover_verified(&ctx).map(faces)
        }
        "recognise_circular_blind_steps" => {
            quiddity::features::circular_blind_steps::discover_verified(&ctx).map(faces)
        }
        "recognise_turned_steps" => {
            quiddity::features::turned_steps::discover_verified(&ctx).map(faces)
        }
        "recognise_round_bottom_blind_slots" => {
            quiddity::features::round_bottom_slots::discover_verified(&ctx).map(faces)
        }
        "recognise_rectangular_blind_slots" => {
            quiddity::features::rectangular_blind_slots::discover_verified(&ctx).map(faces)
        }
        "recognise_gusset_ribs" => quiddity::features::gussets::discover_verified(&ctx).map(faces),
        "recognise_grooves" => quiddity::features::grooves::discover_verified(&ctx).map(faces),
        "recognise_plates" => {
            quiddity::features::plates::discover_verified(&ctx, &options(kwargs)).map(faces)
        }
        "recognise_double_d_bores" => {
            quiddity::features::profiled_bores::discover_verified(&ctx).map(faces)
        }
        "recognise_edge_open_circular_pockets" => {
            quiddity::features::edge_open_circular::discover_verified(&ctx).map(faces)
        }
        "recognise_edge_open_prismatic_recesses" => {
            quiddity::features::edge_open_prismatic::discover_verified(&ctx).map(faces)
        }
        "recognise_blends" => quiddity::features::blends::discover_verified(&ctx).map(faces),
        "recognise_sheet_metal_bodies" => {
            quiddity::features::sheet_metal::discover_verified(&ctx).map(faces)
        }
        "recognise_slots" => quiddity::features::slots::discover_verified(&ctx).map(faces),
        "recognise_pockets" => quiddity::features::pockets::discover_verified(&ctx).map(faces),
        "recognise_channels" => quiddity::features::channels::discover_verified(&ctx).map(faces),
        "recognise_repeating_radial_profiles" => {
            quiddity::features::repeating_profiles::discover_verified(&ctx).map(faces)
        }
        "recognise_freeform_surfaces" => {
            let walls = quiddity::features::records(quiddity::features::thin_walls::discover(&ctx));
            quiddity::features::freeform_surfaces::discover_verified(&ctx, &walls).map(faces)
        }
        "recognise_polygonal_bosses" => {
            quiddity::features::polygonal_bosses::discover_verified(&ctx, &options(kwargs))
                .map(faces)
        }
        "recognise_polygonal_stock" => {
            quiddity::features::polygonal_bosses::discover_stock_verified(&ctx, &options(kwargs))
                .map(faces)
        }
        "recognise_prismatic_pockets" => {
            quiddity::features::prismatic_pockets::discover_verified(&ctx).map(faces)
        }
        // Refused for its own reasons as well as evidence ones, so its error is already text.
        "recognise_section_passages" => {
            return quiddity::features::passages::discover_verified(&ctx).map(faces);
        }
        "recognise_oriented_slots" => {
            return quiddity::features::oriented_slots::discover_verified(&ctx).map(faces);
        }
        "recognise_rectangular_pads" => {
            return quiddity::features::pads::discover(&ctx, &options(kwargs))
                .map(faces)
                .map_err(|e| e.to_string());
        }
        other => panic!("{other} has no evidence path"),
    };
    result.map_err(|e| e.to_string())
}

fn json<T: serde::Serialize>(value: T) -> Value {
    serde_json::to_value(value).unwrap()
}

/// The port's answer to a recogniser called on records rather than a part.
pub fn recognise_records(function: &str, arguments: &Value) -> Value {
    match function {
        "recognise_hole_patterns" => {
            let holes: Vec<HoleRecord> = serde_json::from_value(arguments[0].clone()).unwrap();
            json(recognise_hole_patterns(&holes))
        }
        "recognise_gusset_rib_patterns" => {
            let ribs: Vec<quiddity::GussetRib> =
                serde_json::from_value(arguments[0].clone()).unwrap();
            json(quiddity::recognise_gusset_rib_patterns(&ribs))
        }
        "recognise_slot_patterns" => {
            let slots: Vec<quiddity::Slot> = serde_json::from_value(arguments[0].clone()).unwrap();
            json(quiddity::recognise_slot_patterns(&slots))
        }
        "recognise_pocket_patterns" => {
            let pockets: Vec<quiddity::Pocket> =
                serde_json::from_value(arguments[0].clone()).unwrap();
            json(quiddity::recognise_pocket_patterns(&pockets))
        }
        "recognise_oriented_slot_patterns" => {
            let slots: Vec<quiddity::OrientedSlot> =
                serde_json::from_value(arguments[0].clone()).unwrap();
            json(quiddity::recognise_oriented_slot_patterns(&slots))
        }
        other => panic!("{other} takes a part"),
    }
}

fn type_name(t: SurfaceType) -> &'static str {
    match t {
        SurfaceType::Plane => "PLANE",
        SurfaceType::Cylinder => "CYLINDER",
        SurfaceType::Cone => "CONE",
        SurfaceType::Sphere => "SPHERE",
        SurfaceType::Torus => "TORUS",
        SurfaceType::Freeform | SurfaceType::Other => "OTHER",
        _ => "OTHER",
    }
}

/// The reader must walk faces in OpenCascade's order with the same surfaces and extents. The
/// extents are a fingerprint, not a parity target: OpenCascade's optimal boxes overshoot curved
/// B-spline boundaries by a few microns, hence the 5e-3 band.
///
/// Every problem is reported, one per face, as `(key, detail)`; the key (`face count`,
/// `face type`, `edge count`, `face bounds`) is what a known divergence names. The flag says
/// whether the faces align (same count, same types), so that answers kept per face index can be
/// compared.
pub fn inventory_problems(part: &Part, inventory: &[Value]) -> (bool, Vec<(&'static str, String)>) {
    if part.faces.len() != inventory.len() {
        let detail = format!("{} faces, Python has {}", part.faces.len(), inventory.len());
        return (false, vec![("face count", detail)]);
    }
    let (mut aligned, mut problems) = (true, Vec::new());
    for (i, expected) in inventory.iter().enumerate() {
        let want = expected["type"].as_str().unwrap();
        let got = type_name(part.faces[i].surface.kind());
        if got != want
            && !(got == "OTHER"
                && !["PLANE", "CYLINDER", "CONE", "SPHERE", "TORUS"].contains(&want))
        {
            problems.push(("face type", format!("face {i} is {got}, Python has {want}")));
            aligned = false;
            continue;
        }
        let edges = part.face_edges(i).len() as u64;
        if Some(edges) != expected["edges"].as_u64() {
            problems.push((
                "edge count",
                format!(
                    "face {i} has {edges} edges, Python has {}",
                    expected["edges"]
                ),
            ));
        }
        let b = part.face_bounds(i);
        let close = |got: [f64; 3], want: &Value| {
            (0..3).all(|k| (got[k] - want[k].as_f64().unwrap()).abs() <= 5e-3 + 1e-6 * got[k].abs())
        };
        // Sphere patches through a pole get approximate interior extremes (see README).
        let fingerprinted = got != "OTHER" && got != "SPHERE";
        if fingerprinted && (!close(b.min, &expected["min"]) || !close(b.max, &expected["max"])) {
            problems.push((
                "face bounds",
                format!(
                    "face {i} ({got}) bounds {:?}..{:?}, Python {}..{}",
                    b.min, b.max, expected["min"], expected["max"]
                ),
            ));
        }
    }
    (aligned, problems)
}

/// [`inventory_problems`] as messages naming the part.
pub fn check_inventory(name: &str, part: &Part, inventory: &[Value], problems: &mut Vec<String>) {
    let (_, found) = inventory_problems(part, inventory);
    problems.extend(
        found
            .into_iter()
            .map(|(_, detail)| format!("{name}: {detail}")),
    );
}

/// The records only one side has, and — when both sides have the same count — the fields that
/// differ between records in the same position, for failure messages precise enough to pin a
/// known divergence to.
pub fn diff(got: &Value, want: &Value) -> String {
    let (Some(g), Some(w)) = (got.as_array(), want.as_array()) else {
        return format!("\n  rust   {got}\n  python {want}");
    };
    let only = |a: &Vec<Value>, b: &Vec<Value>| -> Vec<String> {
        a.iter()
            .filter(|x| !b.iter().any(|y| same(x, y)))
            .map(|x| x.to_string())
            .collect()
    };
    format!(
        "{}\n  only rust   {}\n  only python {}",
        diff_summary(got, want),
        only(g, w).join("\n              "),
        only(w, g).join("\n              ")
    )
}

/// The head of [`diff`]: the record counts and, when they are equal, the fields that differ
/// (`3 vs 3 records, fields {"location"}`).
pub fn diff_summary(got: &Value, want: &Value) -> String {
    let (Some(g), Some(w)) = (got.as_array(), want.as_array()) else {
        return "not record lists".to_owned();
    };
    let mut fields = std::collections::BTreeSet::new();
    if g.len() == w.len() {
        for (x, y) in g.iter().zip(w) {
            if let (Some(x), Some(y)) = (x.as_object(), y.as_object()) {
                fields.extend(
                    x.keys()
                        .filter(|k| !y.get(*k).is_some_and(|v| same(&x[*k], v)))
                        .cloned(),
                );
            }
        }
    }
    format!("{} vs {} records, fields {fields:?}", g.len(), w.len())
}

/// Integration tests ensure Cargo builds this binary; unit tests locate it beside deps/.
pub fn quiddity_binary() -> PathBuf {
    std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join(format!("quiddity{}", std::env::consts::EXE_SUFFIX))
}

/// Current Rust kernel outputs in the same fields the corpus's OCCT ledger measures.
pub fn rust_kernel(part: &Part) -> Value {
    let inventory: Vec<Value> = (0..part.faces.len()).map(|face| {
        let bounds = part.face_bounds(face);
        serde_json::json!({"type":type_name(part.faces[face].surface.kind()),"edges":part.face_edges(face).len(),"min":bounds.min,"max":bounds.max})
    }).collect();
    let solids: Vec<_> = (0..part.solids.len()).map(|s| part.solid_mass(s)).collect();
    let uv: Vec<_> = (0..part.faces.len())
        .map(|face| part.uv_bounds(face).map(|(a, b, c, d)| [a, b, c, d]))
        .collect();
    let arcs: Vec<Value> = (0..part.faces.len())
        .flat_map(|a| {
            let mut neighbours = part.neighbours(a);
            neighbours.sort_unstable();
            neighbours.into_iter().map(move |b| {
                serde_json::json!([
                    a,
                    b,
                    part.arc(a, b).map(|v| format!("{v:?}").to_lowercase())
                ])
            })
        })
        .collect();
    serde_json::json!({"inventory":inventory,"solids":solids,"uv_bounds":uv,"arcs":arcs})
}

/// Preserve the corpus comparison bands: mass 1e-9 relative, UV 1e-6, analytic face boxes
/// 5e-3 + 1e-6*abs(got), with the existing OTHER/SPHERE bounding-box exemptions.
pub fn same_kernel_snapshot(a: &Value, b: &Value) -> bool {
    let (Some(ai), Some(bi), Some(am), Some(bm)) = (
        a["inventory"].as_array(),
        b["inventory"].as_array(),
        a["solids"].as_array(),
        b["solids"].as_array(),
    ) else {
        return false;
    };
    ai.len() == bi.len()
        && am.len() == bm.len()
        && same(&a["uv_bounds"], &b["uv_bounds"])
        && a["arcs"] == b["arcs"]
        && ai.iter().zip(bi).all(|(a, b)| {
            a["type"] == b["type"]
                && a["edges"] == b["edges"]
                && (["OTHER", "SPHERE"].contains(&a["type"].as_str().unwrap())
                    || ["min", "max"].iter().all(|k| {
                        (0..3).all(|i| {
                            let (g, w) = (a[k][i].as_f64().unwrap(), b[k][i].as_f64().unwrap());
                            (g - w).abs() <= 5e-3 + 1e-6 * g.abs()
                        })
                    }))
        })
        && am
            .iter()
            .zip(bm)
            .all(|(a, b)| match (a.as_array(), b.as_array()) {
                (Some(a), Some(b)) if a.len() == 2 && b.len() == 2 => {
                    a.iter().zip(b).all(|(a, b)| {
                        let (g, w) = (a.as_f64().unwrap(), b.as_f64().unwrap());
                        if w == 0.0 {
                            g == 0.0
                        } else {
                            (g - w).abs() <= 1e-9 * w.abs()
                        }
                    })
                }
                _ => a == b,
            })
}

/// Masks what names the build, not the recognition, so a release (or a release candidate) does
/// not change a snapshot: every `package.version` (checked to be this crate's) and every
/// fingerprint `producer` (checked to be `PRODUCER`). The corpus snapshot does the same.
pub fn mask_build(value: &mut Value) {
    match value {
        Value::Object(map) => {
            if let Some(Value::Object(package)) = map.get_mut("package")
                && let Some(version) = package.get_mut("version")
            {
                assert_eq!(version.as_str(), Some(env!("CARGO_PKG_VERSION")));
                *version = Value::from("(package version)");
            }
            if let Some(producer) = map.get_mut("producer")
                && producer.is_string()
            {
                assert_eq!(producer.as_str(), Some(quiddity::correspondence::PRODUCER));
                *producer = Value::from("(producer)");
            }
            map.values_mut().for_each(mask_build);
        }
        Value::Array(items) => items.iter_mut().for_each(mask_build),
        _ => {}
    }
}
