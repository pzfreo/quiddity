//! Audit the corpus and the named fixture parts for unintended orientation repairs.
mod common;

use std::path::{Path, PathBuf};

fn step_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            step_files(&path, out);
        } else if path.to_str().is_some_and(|s| {
            [".step", ".stp", ".step.gz", ".stp.gz"]
                .iter()
                .any(|suffix| s.ends_with(suffix))
        }) {
            out.push(path);
        }
    }
}

#[test]
fn corpus_and_named_parts_have_no_inverted_shell_repairs() {
    let Some(dir) = common::corpus_dir() else {
        assert!(
            std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none(),
            "corpus required"
        );
        return;
    };
    let corpus: Vec<_> = common::load("corpus.json")["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| dir.join(entry["file"].as_str().unwrap()))
        .collect();
    let mut parts = Vec::new();
    step_files(&common::fixtures().join("parts"), &mut parts);
    parts.sort();
    for (name, paths) in [("corpus", corpus), ("parts", parts)] {
        assert!(!paths.is_empty(), "{name}: no inputs audited");
        let found = common::parallel::map(&paths, |path| {
            let part = haecceity::read_step_file(path)
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            // A solid with a face the side net refuses (#591) has no volume to audit.
            let refused = |s: usize| {
                part.solids[s]
                    .faces
                    .iter()
                    .any(|&f| part.net_refusal(f).is_some())
            };
            let overlaps: Vec<_> = (0..part.solids.len())
                .filter(|&s| {
                    part.solids[s]
                        .faces
                        .iter()
                        .any(|&f| part.face_has_hole_overlap(f))
                })
                .collect();
            // A shell left open has a flux, but no volume.
            let open: Vec<_> = (0..part.solids.len())
                .filter(|&s| part.solid_mass(s).is_none() && part.solid_mass_open_ok(s).is_some())
                .collect();
            let nonpositive: Vec<_> = (0..part.solids.len())
                .filter_map(|s| {
                    let volume = part.solid_mass(s).map(|m| m.0);
                    if overlaps.contains(&s) {
                        assert!(volume.is_none(), "{} solid {s}", path.display());
                        return None;
                    }
                    if open.contains(&s) {
                        return None;
                    }
                    (!refused(s) && !volume.is_some_and(|v| v.is_finite() && v > 0.0))
                        .then_some((s, volume))
                })
                .collect();
            let net: Vec<_> = (0..part.solids.len()).filter(|&s| refused(s)).collect();
            (
                part.solids.len(),
                part.input_repairs().to_vec(),
                nonpositive,
                net,
                overlaps,
                open,
            )
        });
        let solids: usize = found.iter().map(|r| r.0).sum();
        let repairs: Vec<_> = paths
            .iter()
            .zip(&found)
            .filter(|(_, r)| !r.1.is_empty())
            .map(|(p, r)| (p, &r.1))
            .collect();
        let nonpositive: Vec<_> = paths
            .iter()
            .zip(&found)
            .filter(|(_, r)| !r.2.is_empty())
            .map(|(p, r)| (p, &r.2))
            .collect();
        eprintln!(
            "{name}: {} files, {solids} solids, {} repaired inputs; nonpositive {nonpositive:?}",
            paths.len(),
            repairs.len()
        );
        let net: Vec<_> = paths
            .iter()
            .zip(&found)
            .filter(|(_, r)| !r.3.is_empty())
            .map(|(p, _)| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        // Only the inventory file kept for its broken boundary: its loops on one plane are
        // integrated with contradicting sides.
        let expected: &[&str] = if name == "corpus" {
            &["13975.step.gz"]
        } else {
            &[]
        };
        assert_eq!(net, expected, "{name}: solids the side net refuses");
        let overlaps: Vec<_> = paths
            .iter()
            .zip(&found)
            .flat_map(|(p, r)| r.4.iter().map(move |&s| (p.to_owned(), s)))
            .collect();
        let expected: Vec<_> = (name == "corpus")
            .then(|| (dir.join("inventory_refusal/14052.step.gz"), 0))
            .into_iter()
            .collect();
        assert_eq!(overlaps, expected, "{name}: solids refused for overlap");
        let open: Vec<_> = paths
            .iter()
            .zip(&found)
            .flat_map(|(p, r)| r.5.iter().map(move |&s| (p.to_owned(), s)))
            .collect();
        // This file leaves out the solid's whole base.
        let expected: Vec<_> = (name == "parts")
            .then(|| (common::fixtures().join("parts/cd34a5e4c9ce13b2.step.gz"), 0))
            .into_iter()
            .collect();
        assert_eq!(open, expected, "{name}: solids refused as open");
        assert!(repairs.is_empty(), "{name}: {repairs:?}");
        assert!(nonpositive.is_empty(), "{name}: {nonpositive:?}");
    }
}
