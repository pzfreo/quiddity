//! Point classification: the probe rays behind `classify::Classifier`'s answer agree on
//! parity at deterministic sample points spread over each corpus part (`common::sample_points`),
//! points clear of a part are out, and named points classify as they must in every placement.

mod common;

use haecceity::classify::{Classifier, State};
use haecceity::cloud::FaceProbe;
use haecceity::rays::RayCaster;
use haecceity::read_step_file;
use haecceity::step::read_step_file_placed;

/// The 2026-10-08 review's H7 point, outside the part: a B-spline thread flank (face 60)
/// whose crossing the seed grid missed made a rotated placement answer In.
#[test]
fn thread_flank_point_is_out_in_every_placement() {
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let path = dir.join("cadgenbench/threaded_connector_109.step");
    let p = [-54.258, -12.391, 397.522];
    let rotations = [
        [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
        [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]],
        [[-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]],
        [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        [[0.6, -0.8, 0.0], [0.8, 0.6, 0.0], [0.0, 0.0, 1.0]],
        [[0.36, 0.48, -0.8], [-0.8, 0.6, 0.0], [0.48, 0.64, 0.6]],
    ];
    for r in rotations {
        let placement = [0, 1, 2].map(|i| [r[i][0], r[i][1], r[i][2], 0.0]);
        let part = read_step_file_placed(&path, &placement).unwrap();
        let q = [0, 1, 2].map(|i| r[i][0] * p[0] + r[i][1] * p[1] + r[i][2] * p[2]);
        let state = Classifier::new(&part).classify(q);
        assert!(
            matches!(state, State::Out | State::Unknown),
            "{state:?} under {r:?}"
        );
    }
}

/// The sample points of the corpus part *file*: 300 over its bounds, seeded by the file alone so
/// that adding files to the corpus moves no other file's points. A file of the first corpus keeps
/// its seed there (its position plus one); any other is seeded by its name's FNV-1a hash.
fn sample(part: &haecceity::Part, file: &str, first: &[String]) -> Vec<[f64; 3]> {
    let seed = first.iter().position(|f| f == file).map_or_else(
        || {
            file.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
                (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
            })
        },
        |i| i as u64 + 1,
    );
    common::sample_points(&part.bounds(), 300, seed)
}

/// The sample points whose clean rays disagree on parity, with the crossings each ray counts:
/// both on 13975, a deliberately malformed part whose shell is not orientable, so a ray's
/// crossing count there depends on which sheets it meets.
const PARITY_EXCEPTIONS: [(&str, u64, &str); 2] = [
    ("inventory_refusal/13975.step.gz", 22, "1,4,1,1,1,1,1"),
    ("inventory_refusal/13975.step.gz", 193, "3,1,1,1,3,1,2"),
];

/// At every sample point of every corpus part, every clean ray sees the same parity of
/// crossings, whatever the vote decides, except at the listed points, whose counts are pinned;
/// and the corners of each part's bounds grown by a tenth, clear of every face, are out.
#[test]
fn clean_rays_agree_on_parity() {
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let parts = common::corpus_parts(&dir);
    let first = common::first_corpus();
    let results = common::parallel::map(&parts, |(_, (file, path))| {
        let part = read_step_file(path).unwrap();
        let classifier = Classifier::new(&part);
        let mut found = Vec::new();
        let mut problems = Vec::new();
        let points = sample(&part, file, &first);
        for (i, &p) in points.iter().enumerate() {
            let rays = classifier.explain(p);
            let parities: Vec<usize> = rays.iter().flatten().map(|n| n % 2).collect();
            if parities.windows(2).any(|w| w[0] != w[1]) {
                let counts: Vec<String> = rays
                    .iter()
                    .map(|r| r.map_or("-".to_string(), |n| n.to_string()))
                    .collect();
                found.push((file.to_string(), i as u64, counts.join(",")));
            }
        }
        let b = part.bounds();
        for corner in 0..8 {
            let q = [0, 1, 2].map(|i| {
                let pad = 0.1 * (b.max[i] - b.min[i]) + 1.0;
                if corner >> i & 1 == 1 {
                    b.max[i] + pad
                } else {
                    b.min[i] - pad
                }
            });
            let state = classifier.classify(q);
            if !matches!(state, State::Out) {
                problems.push(format!("{file}: {q:?} clear of the part is {state:?}"));
            }
        }
        (points.len(), found, problems)
    });
    let points: usize = results.iter().map(|r| r.0).sum();
    let problems: Vec<String> = results.iter().flat_map(|r| r.2.clone()).collect();
    let mut found: Vec<(String, u64, String)> = results.into_iter().flat_map(|r| r.1).collect();
    eprintln!(
        "{points} points; clean rays disagree on parity at {}",
        found.len()
    );
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    // An exception is expected only while its file is in the corpus.
    let mut listed: Vec<(String, u64, String)> = PARITY_EXCEPTIONS
        .iter()
        .filter(|&&(f, _, _)| parts.iter().any(|(_, (file, _))| file == f))
        .map(|&(f, i, o)| (f.to_string(), i, o.to_string()))
        .collect();
    found.sort();
    listed.sort();
    assert_eq!(found, listed);
}

/// cgb242 at (49.26782, 40.43407, -15.0979): B-spline face 715's side u = 1 collapses to a
/// point, the corner where its edges 968 and 494 meet. The corner's v is arbitrary there, and
/// its loop took the v it arrived with (1), so the boundary cut straight from (1, 1) to edge 494's far end (0, 0) and the
/// trimming domain lost the face's lower half: ray 6's crossing at uv (0.384, 0.052) was dropped
/// (4 crossings, not 5). Run along the collapsed side, every clean ray agrees.
#[test]
fn a_loop_runs_along_a_collapsed_side() {
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let file = "cadgenbench_inputs/cgb242.step.gz";
    let part = read_step_file(&dir.join(file)).unwrap();
    assert!(part.domain(715).unwrap().contains(0.384, 0.052));
    let p = [49.26782, 40.43407, -15.0979];
    let rays = Classifier::new(&part).explain(p);
    assert_eq!(rays, [1, 1, 3, 1, 1, 3, 5].map(Some), "{rays:?}");
}

/// cgb203, where faces 45 and 46 (and the faces about 71) do not close the shell exactly: at
/// these two points the clean rays disagree on parity, with these crossing counts.
#[test]
fn cgb203_open_shell_points_keep_their_crossings() {
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let part = read_step_file(&dir.join("cadgenbench_inputs/cgb203.step")).unwrap();
    let classifier = Classifier::new(&part);
    for (p, want) in [
        ([28.96776, 35.77809, -14.2293], [4, 4, 2, 3, 0, 0, 4]),
        ([30.16748, 36.54123, -12.72588], [5, 5, 4, 2, 1, 2, 4]),
    ] {
        assert_eq!(classifier.explain(p), want.map(Some), "{p:?}");
    }
}

/// A surface model carried beside a solid (nist_ctc_02's AP242 `Fill.1` and `Split.1`) bounds
/// no material: the sphere's centre is in the solid, though every ray from it crosses the
/// surface model's smaller sphere too.
#[test]
fn a_surface_model_beside_the_solid_bounds_no_material() {
    let solid =
        std::fs::read_to_string(common::fixtures().join("parts/frames/sphere.step")).unwrap();
    let step = solid
        .replace("(#11,#15),#27);", "(#11,#15,#46),#27);")
        .replace(
            "ENDSEC;\nEND-ISO",
            "#40 = ADVANCED_FACE('',(#41),#44,.T.);\n\
             #41 = FACE_BOUND('',#42,.T.);\n\
             #42 = VERTEX_LOOP('',#43);\n\
             #43 = VERTEX_POINT('',#47);\n\
             #44 = SPHERICAL_SURFACE('',#23,5.);\n\
             #45 = OPEN_SHELL('',(#40));\n\
             #46 = SHELL_BASED_SURFACE_MODEL('',(#45));\n\
             #47 = CARTESIAN_POINT('',(0.,0.,-5.));\n\
             ENDSEC;\nEND-ISO",
        );
    let part = haecceity::read_step(step.as_bytes()).unwrap();
    assert_eq!(part.faces.len(), 2);
    assert_eq!(part.faces.iter().filter(|f| f.solid.is_none()).count(), 1);
    assert_eq!(Classifier::new(&part).classify([0.0, 0.0, 0.0]), State::In);
}

/// A spline side closed in v is trimmed across u (#858 B): material past the face's ends, or in
/// a hole through it, is not on the face. Each solid is checked against its formula, as is its
/// control with u and v exchanged.
#[test]
fn spline_side_closed_in_v_ends_at_its_edges() {
    type Inside = fn([f64; 3]) -> bool;
    let bar: Inside = |[x, y, z]| {
        let pocket = x > 8.0 && y.abs() < 3.0 && z > 15.0 && z < 25.0;
        (x / 20.0).powi(2) + (y / 12.0).powi(2) < 1.0 && z > 0.0 && z < 40.0 && !pocket
    };
    let dome: Inside = |[x, y, z]| {
        z > 0.0 && z < 30.0 * (1.0 - (x * x + y * y) / 225.0) && (x - 6.0).hypot(y) > 4.0
    };
    // Each solid's box, and points off its side with their distances from it: the pocket's side
    // edges x = 20 sqrt(1 - 9/144) are 3 to each side of the mouth's middle.
    let gap = 20.0 * (1.0 - (1.0_f64 - 0.0625).sqrt());
    let bar_far = [
        ([20.0, 0.0, 45.0], 5.0),
        ([20.0, 0.0, -7.0], 7.0),
        ([20.0, 0.0, 20.0], gap.hypot(3.0)),
    ];
    let dome_far = [([0.0, 15.0, -4.0], 4.0)];
    for (name, inside, lo, hi, far) in [
        (
            "elliptic_bar",
            bar,
            [-20.0, -12.0, 0.0],
            [20.0, 12.0, 40.0],
            &bar_far[..],
        ),
        (
            "bored_dome",
            dome,
            [-15.0, -15.0, 0.0],
            [15.0, 15.0, 30.0],
            &dome_far[..],
        ),
    ] {
        for closed in ["v", "u"] {
            let file = format!("tests/fixtures/{name}_closed_{closed}.step");
            let part = read_step_file(std::path::Path::new(&file)).unwrap();
            let b = part.bounds();
            for k in 0..3 {
                assert!(
                    (b.min[k] - lo[k]).abs() < 1e-6 && (b.max[k] - hi[k]).abs() < 1e-6,
                    "{file}: {b:?}"
                );
            }
            let probe = FaceProbe::new(&part, 0);
            for &(p, d) in far {
                let found = probe.distance(p);
                assert!(
                    (found - d).abs() < 1e-6,
                    "{file}: {found} from {p:?}, not {d}"
                );
            }
            let classifier = Classifier::for_solid(&part, 0);
            let rays = RayCaster::for_solid(&part, 0);
            let along = haecceity::geom::unit([0.6, -0.5, 0.62]).unwrap();
            let around = haecceity::geom::Bounds {
                min: [lo[0] - 5.0, lo[1] - 5.0, -12.0],
                max: [hi[0] + 5.0, hi[1] + 5.0, hi[2] + 12.0],
            };
            for p in common::sample_points(&around, 400, 858) {
                let state = classifier.classify(p);
                let wrong = if inside(p) { State::Out } else { State::In };
                assert!(state != wrong, "{file}: {p:?} is {state:?}");
                let crossings = rays.crossing_count(p, along, 200.0);
                assert!(
                    crossings.is_none_or(|n| (n % 2 == 1) == inside(p)),
                    "{file}: {crossings:?} crossings from {p:?}"
                );
            }
        }
    }
}

/// A torus face cut along its two seams spans a whole turn both ways, and a pocket in it is a
/// hole (#858).
#[test]
fn torus_with_two_seams_and_a_pocket() {
    let around = haecceity::geom::Bounds {
        min: [-42.0, -42.0, -12.0],
        max: [42.0, 42.0, 12.0],
    };
    let mut points = common::sample_points(&around, 400, 858);
    let at = |u: f64, v: f64, r: f64| {
        let l = 30.0 + r * v.cos();
        [l * u.cos(), l * u.sin(), r * v.sin()]
    };
    for k in 0..200 {
        let t = (f64::from(k) + 0.5) / 200.0;
        points.push(at(1.0 + 0.7 * t, 0.65 + 0.8 * (7.3 * t).fract(), 9.0));
        points.push(at(6.2 * t, 6.2 * (7.3 * t).fract(), 9.0));
    }
    let inside = |[x, y, z]: [f64; 3]| {
        let (u, l) = (y.atan2(x), x.hypot(y) - 30.0);
        let (v, r) = (z.atan2(l), l.hypot(z));
        r < 10.0 && !(r > 6.0 && u > 1.0 && u < 1.7 && v > 0.6 && v < 1.5)
    };
    let part = read_step_file(std::path::Path::new(
        "tests/fixtures/torus_pocket_seams.step",
    ))
    .unwrap();
    let classifier = Classifier::for_solid(&part, 0);
    let along = haecceity::geom::unit([0.6, -0.5, 0.62]).unwrap();
    for &p in &points {
        let right = if inside(p) { State::In } else { State::Out };
        assert_eq!(classifier.classify(p), right, "{p:?}");
        let crossings = classifier.rays().crossing_count(p, along, 200.0);
        assert!(
            crossings.is_none_or(|n| (n % 2 == 1) == inside(p)),
            "{crossings:?} crossings from {p:?}"
        );
    }
    // Over the skin (face 0), and over the middle of the pocket's mouth: the nearest point of the
    // mouth there is on its edges at v = 0.6 and 1.5, 0.45 rad away on a circle of radius 10.
    let probe = FaceProbe::new(&part, 0);
    let over = probe.distance(at(4.0, 4.0, 12.0));
    assert!((over - 2.0).abs() < 1e-9, "{over}");
    let mouth = probe.distance(at(1.35, 1.05, 10.0));
    let want = 20.0 * 0.225f64.sin();
    assert!((mouth - want).abs() < 1e-6, "{mouth}, not {want}");
}
