//! Internal regression and independent reference tests; caller-space algorithms stay private.
#[path = "../common/mod.rs"]
mod common;
#[macro_use]
#[path = "../support/slices.rs"]
mod slices;
#[path = "bores_into_tunnel.rs"]
mod bores_into_tunnel;
#[path = "chamfer_values.rs"]
mod chamfer_values;
#[path = "corpus.rs"]
mod corpus;
#[path = "correspondence.rs"]
mod correspondence;
#[path = "cylindrical_profiles.rs"]
mod cylindrical_profiles;
#[path = "effective_surfaces.rs"]
mod effective_surfaces;
#[path = "evidence.rs"]
mod evidence;
#[path = "face_regions.rs"]
mod face_regions;
#[path = "fillet_convexity.rs"]
mod fillet_convexity;
#[path = "frames.rs"]
mod frames;
#[path = "helical_springs.rs"]
mod helical_springs;
#[path = "inside_rounds.rs"]
mod inside_rounds;
#[path = "invariance.rs"]
mod invariance;
#[path = "inventory_floor.rs"]
mod inventory_floor;
#[path = "local_degradation.rs"]
mod local_degradation;
#[path = "local_steps.rs"]
mod local_steps;
#[path = "mfinstseg.rs"]
mod mfinstseg;
#[path = "modelled_threads.rs"]
mod modelled_threads;
#[path = "multi_axis_levels.rs"]
mod multi_axis_levels;
#[path = "open_notches.rs"]
mod open_notches;
#[path = "outer_profiles.rs"]
mod outer_profiles;
#[path = "pads.rs"]
mod pads;
#[path = "partial_hole_exits.rs"]
mod partial_hole_exits;
#[path = "passages.rs"]
mod passages;
#[path = "prismatic_pockets.rs"]
mod prismatic_pockets;
#[path = "publication.rs"]
mod publication;
#[path = "radial_fins.rs"]
mod radial_fins;
#[path = "recognition.rs"]
mod recognition;
#[path = "recognition_evidence.rs"]
mod recognition_evidence;
#[path = "reconcile.rs"]
mod reconcile;
#[path = "record_facts.rs"]
mod record_facts;
#[path = "sealed_voids.rs"]
mod sealed_voids;
#[path = "section_geometry.rs"]
mod section_geometry;
#[path = "section_recess_cache.rs"]
mod section_recess_cache;
#[path = "section_recess_geometry.rs"]
mod section_recess_geometry;
#[path = "section_recess_helpers.rs"]
mod section_recess_helpers;
#[path = "section_recess_publication.rs"]
mod section_recess_publication;
#[path = "section_recesses.rs"]
mod section_recesses;
#[path = "shared_analysis.rs"]
mod shared_analysis;
#[path = "split_arcs.rs"]
mod split_arcs;
#[path = "spoked_rim.rs"]
mod spoked_rim;
#[path = "support_patches.rs"]
mod support_patches;
#[path = "tie_breaks.rs"]
mod tie_breaks;
#[path = "trust_contract.rs"]
mod trust_contract;
#[path = "unowned_recesses.rs"]
mod unowned_recesses;
#[path = "volume_probe.rs"]
mod volume_probe;
#[path = "wire_seed.rs"]
mod wire_seed;
#[path = "wiring.rs"]
mod wiring;

#[path = "vector_publication.rs"]
mod vector_publication;

#[path = "face_grooves.rs"]
pub(crate) mod face_grooves;
#[path = "round_grooves.rs"]
mod round_grooves;
#[path = "turned_bodies.rs"]
mod turned_bodies;
#[path = "turned_steps.rs"]
mod turned_steps;

#[path = "edge_trimming.rs"]
mod edge_trimming;

#[path = "flat_floors.rs"]
mod flat_floors;

#[path = "flats.rs"]
mod flats;

#[path = "planner_parity.rs"]
mod planner_parity;
#[path = "polygonal_oblique_through_steps.rs"]
mod polygonal_oblique_through_steps;

#[path = "internal_bevels.rs"]
mod internal_bevels;

#[path = "pocket_floor_fillets.rs"]
mod pocket_floor_fillets;

#[path = "prismatic_through_cuts.rs"]
mod prismatic_through_cuts;

#[path = "grooved_bores.rs"]
mod grooved_bores;
#[path = "taper_groove_records.rs"]
mod taper_groove_records;
