//! #880: a plane level with the end of a wider band is judged against that band, however the
//! last digits of the two levels fall.
use super::common;
use quiddity::features;
use quiddity::kernel::brep::Part;

/// Diameter and length, or height.
type Size = (f64, f64);

/// The turned steps, from the lowest up, and the 60 mm bosses, for the part in its own
/// frame moved by up to 1e-7 mm and with its loops started elsewhere.
fn readings(part: &Part) -> Vec<(Vec<Size>, Vec<Size>)> {
    let frame = quiddity::frames::infer_part_frame(part).unwrap();
    let mut seed = 0.417_f64;
    let mut random = || {
        seed = (seed * 997.13 + 0.317).fract();
        2. * seed - 1.
    };
    let mut out = Vec::new();
    for start in 0..4 {
        let mut faces = part.faces.clone();
        for lp in faces.iter_mut().flat_map(|f| &mut f.loops) {
            let n = lp.edges.len().max(1);
            lp.edges.rotate_left(start % n);
        }
        let part = Part::new(faces, part.edges.clone(), part.solids.clone());
        for size in [0., 1e-9, 1e-9, 1e-9, 1e-8, 1e-8, 1e-7, 1e-7] {
            let mut to = frame.normalisation();
            for row in &mut to {
                row[3] += size * random();
            }
            let f = features::recognise(&part.transformed(&to).unwrap());
            let round = |v: f64| (v * 100.).round() / 100.;
            let steps = f.turned_steps.iter();
            out.push((
                steps.map(|s| (s.diameter, round(s.length()))).collect(),
                f.bosses
                    .iter()
                    .filter(|b| b.diameter == 60.)
                    .map(|b| (b.diameter, round(b.height)))
                    .collect(),
            ));
        }
    }
    out
}

#[test]
fn a_recess_level_with_the_rims_end_is_no_shoulder() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/recessed_rim.step");
    let part = quiddity::read_step_file(&path).unwrap();
    for (steps, bosses) in readings(&part) {
        // The rim is 5 mm long up to its chamfered end; the hub inside it is a boss.
        assert_eq!(steps, [(95., 5.), (120., 8.), (60., 45.)]);
        assert_eq!(bosses, [(60., 1.)]);
    }
}

#[test]
fn cgb217s_rim_is_one_step_and_its_hub_a_boss() {
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let part = quiddity::read_step_file(&dir.join("cadgenbench_inputs/cgb217.step.gz")).unwrap();
    for (steps, bosses) in readings(&part) {
        assert_eq!(steps, [(95., 5.), (120., 8.), (80., 2.), (60., 45.)]);
        assert_eq!(bosses, [(60., 5.)]);
    }
}
