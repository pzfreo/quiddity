//! #880: whether a flat face level with a cylinder's end starts a step is judged just beyond it, on
//! the side it faces, so the last digits of the two levels do not decide.
use super::common;
use quiddity::features::{self, Features};
use quiddity::kernel::brep::Part;

/// Diameter and length, or height.
type Size = (f64, f64);

/// The part's features in its own frame, moved by up to 1e-7 mm and with its loops started
/// elsewhere.
fn readings(part: &Part) -> Vec<Features> {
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
            out.push(features::recognise(&part.transformed(&to).unwrap()));
        }
    }
    out
}

fn round(v: f64) -> f64 {
    (v * 100.).round() / 100.
}

/// Each body's steps along its axis, in the order of the bodies' lowest face.
fn steps(f: &Features) -> Vec<Vec<Size>> {
    let mut bodies: Vec<(Vec<f64>, Vec<Size>)> = Vec::new();
    for s in &f.turned_steps {
        let at = s.profile.as_ref().unwrap().axis_origin;
        let at: Vec<f64> = at.iter().map(|v| v.round()).collect();
        let size = (s.diameter, round(s.length()));
        match bodies.iter_mut().find(|b| b.0 == at) {
            Some(b) => b.1.push(size),
            None => bodies.push((at, vec![size])),
        }
    }
    bodies.into_iter().map(|b| b.1).collect()
}

#[test]
fn faces_level_with_a_cylinders_end_read_the_same_in_every_position() {
    let path = common::fixtures().join("turned_outlines.step.gz");
    let part = quiddity::read_step_file(&path).unwrap();
    // As built (tests/fixtures/turned_outlines.README.md), each from its lowest step up.
    let rim = vec![(95., 5.), (120., 8.), (60., 45.)];
    let mut expected = vec![
        rim.clone(),
        rim.clone(),
        rim.clone(),
        rim,
        vec![(40., 20.), (80., 6.), (20., 34.)],
        vec![(100., 10.), (30., 0.5)],
        vec![(100., 10.), (40., 40.)],
        vec![(100., 10.), (60., 38.)],
        vec![(20., 24.), (80., 6.)],
        vec![(40., 30.), (100., 20.)],
    ];
    expected.sort_by(|a, b| a.partial_cmp(b).unwrap());
    for f in readings(&part) {
        let mut found = steps(&f);
        // The part's own frame may point either way along the axes.
        for body in &mut found {
            if !expected.contains(body) {
                body.reverse();
            }
        }
        found.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert_eq!(found, expected);
    }
}

#[test]
fn cgb217s_rim_is_one_step_and_its_hub_a_boss() {
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let part = quiddity::read_step_file(&dir.join("cadgenbench_inputs/cgb217.step.gz")).unwrap();
    for f in readings(&part) {
        assert_eq!(steps(&f), [[(95., 5.), (120., 8.), (80., 2.), (60., 45.)]]);
        let hubs = f.bosses.iter().filter(|b| b.diameter == 60.);
        let hubs: Vec<Size> = hubs.map(|b| (b.diameter, round(b.height))).collect();
        assert_eq!(hubs, [(60., 5.)]);
    }
}
