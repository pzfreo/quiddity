//! Support coverage (`cover::covered`) on the corpus's planar faces, with answers known by
//! construction.

mod common;

use haecceity::cover::covered;
use haecceity::geom::Surface;
use haecceity::read_step_file;

/// On every valid solid of the corpus, each planar face of positive area is covered by itself,
/// not by nothing, and not by the other faces of its solid on its own plane (a valid solid's
/// faces do not overlap). Cylindrical faces are left out: on 93 corpus faces (whole or
/// seam-split bands) `covered` reads no loops, so it answers covered by nothing as well
/// (issue #379). Specific union, partial and cylindrical-seat cases are in
/// `tests/internal/support_patches.rs`.
#[test]
fn a_face_is_covered_by_itself_and_not_by_its_neighbours() {
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let parts = common::corpus_parts(&dir);
    let results = common::parallel::map(&parts, |(_, (file, path))| {
        let part = read_step_file(path).unwrap();
        let mut problems = Vec::new();
        let mut checked = 0usize;
        for s in 0..part.solids.len() {
            if !part.solid_is_geometrically_valid(s) {
                continue;
            }
            let faces = &part.solids[s].faces;
            for &f in faces {
                let surface = &part.faces[f].surface;
                if !matches!(surface, Surface::Plane { .. })
                    || part.face_mass(f).is_none_or(|m| m[0] <= 1e-6)
                {
                    continue;
                }
                checked += 1;
                if !covered((&part, f), &[(&part, f)]) {
                    problems.push(format!("{file} face {f}: not covered by itself"));
                }
                if covered((&part, f), &[]) {
                    problems.push(format!("{file} face {f}: covered by nothing"));
                }
                // `covered` reads only the supports on the patch's own surface.
                let others: Vec<_> = faces
                    .iter()
                    .filter(|&&g| g != f)
                    .map(|&g| (&part, g))
                    .collect();
                if covered((&part, f), &others) {
                    problems.push(format!("{file} face {f}: covered by its neighbours"));
                }
            }
        }
        (checked, problems)
    });
    let checked: usize = results.iter().map(|r| r.0).sum();
    let problems: Vec<String> = results.into_iter().flat_map(|r| r.1).collect();
    eprintln!("{checked} faces checked");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    assert!(checked > 0);
}
