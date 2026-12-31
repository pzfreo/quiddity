//! Point classification: the probe rays behind `classify::Classifier`'s answer agree on
//! parity at deterministic sample points spread over each corpus part (`common::sample_points`),
//! points clear of a part are out, and named points classify as they must in every placement.

mod common;

use haecceity::classify::{Classifier, State};
use haecceity::geom::{self, Bounds, Surface};
use haecceity::hlr::{View, project};
use haecceity::rays::RayCaster;
use haecceity::read_step_file;
use haecceity::step::read_step_file_placed;
use haecceity::volume::{Probe, common_volume, fills_at_most};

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

/// A spindle torus (|major| < minor) crosses itself; a face lies on its outer sheet, `(rho −
/// major)² + z² = minor²`. A ray's hits on the inner sheet must not count (#915): in the dome of
/// the issue the wrong hit lies 0.0009 mm from the right one, in the apple with major 1e-6 mm the
/// two can't be told apart. With major < 0 the face is the lemon between the poles.
/// `fixtures/spindles`: domes stand on a disk at z = 0 and end at z = minor in another, or in a
/// tip; apples and lemons are whole.
#[test]
fn hits_on_a_spindles_inner_sheet_do_not_count() {
    let turn = |p: [f64; 3]| {
        let ((s, c), (t, d)) = (0.7_f64.sin_cos(), 0.9_f64.sin_cos());
        let (x, y) = (p[0] * c - p[1] * s, p[0] * s + p[1] * c);
        [x + 7.0, y * d - p[2] * t - 3.0, y * t + p[2] * d + 11.0]
    };
    for (name, major, minor) in [
        ("dome_0.5_2", 0.5_f64, 2.0_f64),
        (
            "dome_0.0004_4.4",
            0.000_443_141_842_728_422_83,
            4.430_975_285_440_407,
        ),
        ("dome_cavity_0.1_4_turned", 0.1, 4.0),
        ("apple_3_10", 3.0, 10.0),
        ("apple_1e-6_4", 1e-6, 4.0),
        ("nose_-30_42", -30.0, 42.0),
        ("lemon_-30_42_turned", -30.0, 42.0),
    ] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/fixtures/spindles/{name}.step"));
        let part = read_step_file(&path).unwrap();
        assert!(part.input_repairs().is_empty(), "{name}");
        let solid = Classifier::for_solid(&part, 0);
        let whole = name.starts_with("apple") || name.starts_with("lemon");
        let inside = |p: [f64; 3]| {
            let rho = p[0].hypot(p[1]);
            if !whole && (p[2] < 0.0 || p[2] > minor) {
                return false;
            }
            // Under the disk that closes a dome.
            (rho - major).hypot(p[2]) < minor || !whole && rho < major
        };
        let round = major + minor;
        let place = |p| if name.ends_with("turned") { turn(p) } else { p };
        let mut told = 0;
        for i in 0..23 {
            for j in 0..9 {
                for k in 0..23 {
                    let at = |i: i32, n: f64| (f64::from(i) + 0.37) / n;
                    let p = [
                        1.1 * round * (2.0 * at(i, 23.0) - 1.0),
                        1.1 * round * (2.0 * at(j, 9.0) - 1.0),
                        1.1 * minor * (2.0 * at(k, 23.0) - 1.0),
                    ];
                    let air = name.contains("cavity") == inside(p);
                    let state = solid.classify(place(p));
                    assert!(
                        state == if air { State::Out } else { State::In }
                            || state == State::Unknown,
                        "{name} {p:?}: {state:?}"
                    );
                    told += usize::from(state != State::Unknown);
                }
            }
        }
        assert!(told > 4700, "{name}: {told} of 4761");
        // A block within the solid shares all of itself with it: some came out as 0.
        if !name.ends_with("turned") {
            let side = 0.2 * round;
            let low = [-0.6 * side, -0.4 * side, 0.3 * side];
            let probe = Probe::Box(Bounds {
                min: low,
                max: low.map(|x| x + side),
            });
            let volume = common_volume(&solid, &probe);
            assert!(
                volume.map_or(name == "apple_1e-6_4", |v| (v / side.powi(3) - 1.0).abs()
                    < 1e-9),
                "{name}: {volume:?}"
            );
        }
    }
    // The issue's ray: one way out, at major + sqrt(3) / 2 minor.
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/spindles/dome_0.0004_4.4.step");
    let part = read_step_file(&path).unwrap();
    let rays = haecceity::rays::RayCaster::for_solid(&part, 0);
    let hits = rays
        .clean_hits(
            [0.0, 0.0, 4.430_975_285_440_407 / 2.0],
            [0.6, 0.8, 0.0],
            100.0,
        )
        .unwrap();
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert!((hits[0].t - 3.837_780_302_575_125_4).abs() < 1e-9);
    // Close beside a pole and along the surface there, two roots come out as one: from outside
    // to outside such a ray isn't clean, or has an even number of hits.
    let part = read_step_file(&path.with_file_name("apple_3_10.step")).unwrap();
    let rays = haecceity::rays::RayCaster::for_solid(&part, 0);
    let hits = rays.clean_hits(
        [
            -8.644_867_238_542_478,
            -17.007_829_153_965_705,
            15.539_393_412_239_608,
        ],
        [
            0.432_243_356_542_234_34,
            0.850_391_462_082_606_7,
            -0.300_000_069_903_507_64,
        ],
        60.0,
    );
    assert!(hits.as_ref().is_none_or(|h| h.len() % 2 == 0), "{hits:?}");
    // A ray that starts on the face is no less clean: outwards it meets nothing more, inwards
    // the far side.
    for i in 0..40 {
        let u = 0.1 + 0.15 * f64::from(i);
        let rho = 3.0 + 75.0_f64.sqrt();
        let p = [rho * u.cos(), rho * u.sin(), 5.0];
        let out = [u.cos(), u.sin(), 0.0];
        let count = |d| {
            let hits = rays.clean_hits(p, d, 100.0)?;
            Some(hits.iter().filter(|h| h.t > 1e-9).count())
        };
        assert_eq!(count(out), Some(0), "{u}");
        assert_eq!(count(out.map(|x| -x)), Some(1), "{u}");
    }
}

/// On cgb217 a cylinder's face starts at the axis's own direction. A looser rule for seams askew
/// on balls and tori moved such a start; it is for those alone.
#[test]
fn a_cylinder_keeps_where_its_range_starts() {
    let Some(dir) = common::corpus_dir() else {
        assert!(std::env::var_os("QUIDDITY_CORPUS_REQUIRED").is_none());
        return;
    };
    let part = read_step_file(&dir.join("cadgenbench_inputs/cgb217.step.gz")).unwrap();
    assert!(matches!(part.faces[37].surface, Surface::Cylinder { .. }));
    let (u0, u1, ..) = part.uv_bounds(37).unwrap();
    assert!(u0.abs() < 1e-9, "{u0} {u1}");
}

/// A closed face bounded only by its seam, from pole to pole and back, is all of its surface
/// however it is turned: at the pole the seam's angle about the axis means nothing. Without a
/// width a ball had no outline in a drawing, and an apple was taken to be nowhere near a block.
#[test]
fn a_face_between_its_poles_has_its_whole_range() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let (tau, half) = (std::f64::consts::TAU, std::f64::consts::FRAC_PI_2);
    let read = |name: &str| read_step_file(&dir.join(name)).unwrap();
    let balls = [
        read("tests/fixtures/seam_ball.step"),
        read("tests/fixtures/spindles/whole_ball_10_6_decimals.step"),
    ];
    let apple = read("tests/fixtures/spindles/whole_apple_3_10_turned.step");
    // In a file of six decimals the seam isn't quite a meridian, nor its ends the poles.
    let lemon = read("tests/fixtures/spindles/whole_lemon_-3_10_6_decimals.step");
    for (part, pole) in [
        (&balls[0], half),
        (&balls[1], half),
        (&apple, (-0.3_f64).acos()),
        (&lemon, 0.3_f64.acos()),
    ] {
        assert!(part.unresolved_faces().is_empty());
        let (u0, u1, v0, v1) = part.uv_bounds(0).unwrap();
        assert!((u1 - u0 - tau).abs() < 1e-9, "{u0} {u1}");
        assert!(
            (v0 + pole).abs() < 1e-9 && (v1 - pole).abs() < 1e-9,
            "{v0} {v1}"
        );
        let domain = part.domain(0).unwrap();
        for i in 0..100 {
            let at = |k: i32| (f64::from(i * k % 100) + 0.5) / 100.0;
            let (u, v) = (u0 + tau * at(1), v0 + (v1 - v0) * at(37));
            assert!(domain.contains(u, v), "{u} {v}");
        }
    }
    // Caps so thin that all of the seam lies beside the pole, one in a file of six decimals.
    for cap in [
        read("../../tests/fixtures/brep-conformance/thin_sphere_cap.step.gz"),
        read("tests/fixtures/spindles/thin_cap_6_decimals.step"),
    ] {
        let round = |f: &usize| matches!(cap.faces[*f].surface, Surface::Sphere { .. });
        for f in (0..cap.faces.len()).filter(round) {
            let (u0, u1, v0, v1) = cap.uv_bounds(f).unwrap();
            assert!((u1 - u0 - tau).abs() < 1e-9, "{u0} {u1}");
            assert!(v1 > v0 && v1 - v0 < 0.1, "{v0} {v1}");
        }
    }
    for ball in &balls {
        let radius = 0.5 * ball.bounds().max_extent();
        for toward in [[0.31, 0.52, 0.79], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]] {
            let view = View::new(toward, [0.1, 1.0, 0.2]).unwrap();
            let length: f64 = (project(ball, &view).unwrap().iter())
                .flat_map(|c| c.points.windows(2))
                .map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]))
                .sum();
            assert!((length / radius - tau).abs() < 0.01, "{toward:?}: {length}");
        }
    }
    // Blocks across the apple's face.
    let solid = Classifier::for_solid(&apple, 0);
    let (centre, mut asked) = (apple.solid_bounds(0).centre(), 0);
    for i in 0..60 {
        let (z, a) = (1.0 - (f64::from(i) + 0.5) / 30.0, 2.4 * f64::from(i));
        let flat = (1.0 - z * z).sqrt();
        let to = [flat * a.cos(), flat * a.sin(), z];
        let rays = solid.rays().clean_hits(centre, to, 100.0);
        let Some(t) = rays.and_then(|h| Some(h.first()?.t)) else {
            continue;
        };
        let min = [0, 1, 2].map(|k| centre[k] + t * to[k] - 1.0);
        let probe = Probe::Box(Bounds {
            min,
            max: min.map(|x| x + 2.0),
        });
        let mut inside = 0;
        for n in 0..1000 {
            let at = [n % 10, n / 10 % 10, n / 100].map(|i| 0.1 + 0.2 * f64::from(i));
            let p = [0, 1, 2].map(|k| min[k] + at[k]);
            inside += usize::from(solid.classify(p) == State::In);
        }
        if let Some(volume) = common_volume(&solid, &probe) {
            let near = 0.008 * inside as f64;
            assert!((volume - near).abs() < 0.4, "{i}: {volume}, about {near}");
        }
        asked += 1;
    }
    assert!(asked > 40, "{asked}");
}

/// A face the reader couldn't resolve is known by its edges alone, and a round one bulges past
/// them: a block wholly inside a dome gave 0, and one across a ball void more than twice what it
/// shares, without a warning. With such a face nothing is measured, also where the number would be
/// right (beside an unread flat face), and whichever solid has it.
#[test]
fn no_volume_is_measured_beside_an_unread_face() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let block = |min: [f64; 3], side: f64| {
        let max = min.map(|x| x + side);
        Probe::Box(Bounds { min, max })
    };
    for (name, probe, want) in [
        (
            "spindles/ball_with_flats_6_decimals.step",
            block([-19.7, -3.8, 5.1], 1.4),
            2.195_474,
        ),
        (
            "side_net/ball_cross.step",
            block([-8.575, 13.8625, -3.575], 2.15),
            4.759_67,
        ),
    ] {
        let read = || read_step_file(&dir.join(name)).unwrap();
        let whole = read();
        let volume = common_volume(&Classifier::for_solid(&whole, 0), &probe).unwrap();
        assert!((volume - want).abs() < 1e-4, "{name}: {volume}");
        for unread in 0..whole.faces.len() {
            let mut part = read();
            part.faces[unread].surface = Surface::Other { kind: "TEST" };
            let solid = Classifier::for_solid(&part, 0);
            assert_eq!(common_volume(&solid, &probe), None, "{name} {unread}");
            assert!(!fills_at_most(&solid, &probe, 1.0), "{name} {unread}");
            let other = Probe::Solid(RayCaster::for_solid(&part, 0));
            let solid = Classifier::for_solid(&whole, 0);
            assert_eq!(common_volume(&solid, &other), None, "{name} {unread}");
            assert!(!fills_at_most(&solid, &other, 1.0), "{name} {unread}");
        }
    }
}

/// A ball's face without a seam, bounded by circles and a point at a pole at most, was read as the
/// piece of the ball that is cut away (#933). The balls are of radius 5 mm at the origin, with a bore
/// of radius 2 mm, a flat 3 mm above the centre, or both. Where exactly half is left the two pieces
/// have the same area: half a ball was right and stays so, what lies between two flats was wrong.
#[test]
fn a_ball_without_a_seam_is_not_the_piece_cut_away() {
    let bore = |[x, y, _]: [f64; 3]| 2.0 - x.hypot(y);
    let flat = |[_, _, z]: [f64; 3]| z - 3.0;
    type Beyond<'a> = &'a dyn Fn([f64; 3]) -> f64;
    let files: [(&str, Beyond, f64); 5] = [
        ("bead_of_circles", &bore, 21_f64.sqrt()),
        ("flat_of_a_circle", &flat, 3.0),
        ("flat_and_bore", &|p| bore(p).max(flat(p)), 3.0),
        ("half_ball_of_a_circle", &|p| p[2], 0.0),
        ("half_a_ball_between_flats", &|p| p[2].abs() - 2.5, 2.5),
    ];
    for (name, beyond, top) in files {
        let file = format!("tests/fixtures/{name}.step");
        let part = haecceity::read_step_file(std::path::Path::new(&file)).unwrap();
        let ball = |f: &haecceity::brep::Face| matches!(f.surface, Surface::Sphere { .. });
        let face = part.faces.iter().position(ball).unwrap();
        let bounds = part.face_bounds(face);
        assert!((bounds.max[2] - top).abs() < 1e-6, "{name}: {bounds:?}");
        let points = Classifier::new(&part);
        for k in 0..13 * 13 * 13 {
            let p = [k % 13, k / 13 % 13, k / 169].map(|i| 0.9 * f64::from(i) - 5.41);
            // How far outside the body, negative inside.
            let out = (geom::norm(p) - 5.0).max(beyond(p));
            let right = if out < 0.0 { State::In } else { State::Out };
            if out.abs() > 1e-3 {
                assert_eq!(points.classify(p), right, "{name}: {p:?}");
            }
        }
    }
}

/// The area that tells which piece a ball's face is leads through the faces beside it, and a turned
/// spline that ends on its axis asks for the ball's region in turn: asked face by face, the answer
/// waited for itself (#933).
#[test]
fn a_ball_beside_a_turned_pit_gets_an_answer() {
    let part = read_step_file(std::path::Path::new("tests/fixtures/ball_with_a_pit.step")).unwrap();
    // A copy keeps what was settled on reading. There is no mirrored one.
    let turned = [
        [0.0, -1.0, 0.0, 7.0],
        [0.6, 0.0, -0.8, -3.0],
        [0.8, 0.0, 0.6, 11.0],
    ];
    let mirrored = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, -1.0, 0.0],
    ];
    assert!(part.transformed(&mirrored).is_err());
    let copy = part.transformed(&turned).unwrap();
    let identity = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ];
    for (part, at) in [
        (&part, &identity),
        (&copy, &turned),
        (copy.recognition_part(), &turned),
    ] {
        let points = Classifier::new(part);
        for (p, right) in [
            ([0.0, 0.0, -4.0], State::Out),
            ([0.0, 0.0, -2.9], State::In),
            ([0.0, 0.0, 0.0], State::In),
            ([0.0, 0.0, 2.0], State::Out),
            ([4.5, 0.0, 0.0], State::In),
        ] {
            let placed = at.map(|row| row[0] * p[0] + row[1] * p[1] + row[2] * p[2] + row[3]);
            assert_eq!(points.classify(placed), right, "{p:?} at {at:?}");
        }
    }
}
