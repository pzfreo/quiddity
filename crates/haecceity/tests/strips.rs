//! The strips that close a shell (#670) on surfaces with a second sheet beside the first: each
//! must run from the sheet its face was integrated on. Every part is written here from its closed
//! form.
use haecceity::{Part, geom, read_step};

type P = [f64; 3];

/// STEP text, one entity a line, and each edge's uses by the faces.
#[derive(Default)]
struct Step(Vec<String>, Vec<(String, bool)>);

impl Step {
    fn add(&mut self, entity: String) -> String {
        self.0.push(entity);
        format!("#{}", self.0.len())
    }

    fn point(&mut self, p: P) -> String {
        self.add(format!("CARTESIAN_POINT('',{})", list(&p)))
    }

    fn vertex(&mut self, p: P) -> String {
        let p = self.point(p);
        self.add(format!("VERTEX_POINT('',{p})"))
    }

    fn direction(&mut self, d: P) -> String {
        self.add(format!("DIRECTION('',{})", list(&d)))
    }

    fn frame(&mut self, origin: P, z: P, x: P) -> String {
        let (o, z, x) = (self.point(origin), self.direction(z), self.direction(x));
        self.add(format!("AXIS2_PLACEMENT_3D('',{o},{z},{x})"))
    }

    fn plane(&mut self, origin: P, z: P, x: P) -> String {
        let frame = self.frame(origin, z, x);
        self.add(format!("PLANE('',{frame})"))
    }

    fn line(&mut self, a: P, b: P) -> String {
        let (o, d) = (self.point(a), self.direction(geom::sub(b, a)));
        let v = self.add(format!("VECTOR('',{d},1.0)"));
        self.add(format!("LINE('',{o},{v})"))
    }

    /// A rational B-spline curve; `knots` as (multiplicity, value).
    fn spline(&mut self, degree: usize, points: &[P], w: &[f64], knots: &[(usize, f64)]) -> String {
        let points: Vec<_> = points.iter().map(|&p| self.point(p)).collect();
        let (mults, values) = split(knots);
        self.add(format!(
            "(BOUNDED_CURVE() B_SPLINE_CURVE({degree},({}),.UNSPECIFIED.,.F.,.F.) \
             B_SPLINE_CURVE_WITH_KNOTS(({mults}),({values}),.UNSPECIFIED.) CURVE() \
             GEOMETRIC_REPRESENTATION_ITEM() RATIONAL_B_SPLINE_CURVE({}) REPRESENTATION_ITEM(''))",
            points.join(","),
            list(w)
        ))
    }

    /// The surface swept by a spline curve along `by`: its points in rows of two, degree 1 in v.
    fn swept(
        &mut self,
        degree: usize,
        points: &[P],
        w: &[f64],
        knots: &[(usize, f64)],
        by: P,
    ) -> String {
        let rows: Vec<_> = points
            .iter()
            .map(|&p| format!("({},{})", self.point(p), self.point(geom::add(p, by))))
            .collect();
        let weights: Vec<_> = w.iter().map(|&w| list(&[w, w])).collect();
        let (mults, values) = split(knots);
        self.add(format!(
            "(BOUNDED_SURFACE() B_SPLINE_SURFACE({degree},1,({}),.UNSPECIFIED.,.F.,.F.,.F.) \
             B_SPLINE_SURFACE_WITH_KNOTS(({mults}),(2,2),({values}),(0.0,1.0),.UNSPECIFIED.) \
             GEOMETRIC_REPRESENTATION_ITEM() RATIONAL_B_SPLINE_SURFACE(({})) \
             REPRESENTATION_ITEM('') SURFACE())",
            rows.join(","),
            weights.join(",")
        ))
    }

    fn edge(&mut self, a: &str, b: &str, curve: &str) -> String {
        self.add(format!("EDGE_CURVE('',{a},{b},{curve},.T.)"))
    }

    fn face(&mut self, surface: &str, loops: &[&[(&str, bool)]], same_sense: bool) -> String {
        let flag = |yes: bool| if yes { ".T." } else { ".F." };
        let mut bounds = Vec::new();
        for (i, lp) in loops.iter().enumerate() {
            let uses: Vec<_> = lp
                .iter()
                .map(|&(e, forward)| {
                    self.1.push((e.into(), forward));
                    self.add(format!("ORIENTED_EDGE('',*,*,{e},{})", flag(forward)))
                })
                .collect();
            let lp = self.add(format!("EDGE_LOOP('',({}))", uses.join(",")));
            let kind = if i == 0 {
                "FACE_OUTER_BOUND"
            } else {
                "FACE_BOUND"
            };
            bounds.push(self.add(format!("{kind}('',{lp},.T.)")));
        }
        self.add(format!(
            "ADVANCED_FACE('',({}),{surface},{})",
            bounds.join(","),
            flag(same_sense)
        ))
    }

    fn solid(mut self, faces: &[String], uncertainty: f64) -> Part {
        // A closed shell uses each edge once each way.
        self.1.sort();
        for pair in self.1.chunks(2) {
            let way = |k: usize| pair.get(k).map(|(e, forward)| (e.as_str(), *forward));
            let edge = pair[0].0.as_str();
            assert_eq!([way(0), way(1)], [Some((edge, false)), Some((edge, true))]);
        }
        let shell = self.add(format!("CLOSED_SHELL('',({}))", faces.join(",")));
        let solid = self.add(format!("MANIFOLD_SOLID_BREP('',{shell})"));
        let mm = self.add("(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.))".into());
        let rad = self.add("(NAMED_UNIT(*) PLANE_ANGLE_UNIT() SI_UNIT($,.RADIAN.))".into());
        let sr = self.add("(NAMED_UNIT(*) SI_UNIT($,.STERADIAN.) SOLID_ANGLE_UNIT())".into());
        let uncertainty = real(uncertainty);
        let u = self.add(format!(
            "UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE({uncertainty}),{mm},\
             'distance_accuracy_value','')"
        ));
        let context = self.add(format!(
            "(GEOMETRIC_REPRESENTATION_CONTEXT(3) GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT(({u})) \
             GLOBAL_UNIT_ASSIGNED_CONTEXT(({mm},{rad},{sr})) REPRESENTATION_CONTEXT('','3D'))"
        ));
        self.add(format!(
            "ADVANCED_BREP_SHAPE_REPRESENTATION('',({solid}),{context})"
        ));
        let mut text = String::from(
            "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\n\
             FILE_NAME('','',(''),(''),'','','');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n",
        );
        for (i, entity) in self.0.iter().enumerate() {
            text += &format!("#{}={entity};\n", i + 1);
        }
        text += "ENDSEC;\nEND-ISO-10303-21;\n";
        read_step(text.as_bytes()).unwrap()
    }
}

/// A STEP real has a decimal point, which Rust leaves out of 1e-7.
fn real(x: f64) -> String {
    let text = format!("{x:?}");
    if text.contains('.') {
        text
    } else {
        text.replace('e', ".0E")
    }
}

fn list(x: &[f64]) -> String {
    let x: Vec<_> = x.iter().map(|&x| real(x)).collect();
    format!("({})", x.join(","))
}

fn split(knots: &[(usize, f64)]) -> (String, String) {
    let join = |x: Vec<String>| x.join(",");
    (
        join(knots.iter().map(|k| k.0.to_string()).collect()),
        join(knots.iter().map(|k| real(k.1)).collect()),
    )
}

/// Every wrong number of a test, so that one run shows them all.
#[derive(Default)]
struct Check(Vec<String>);

impl Check {
    fn relative(&mut self, what: &str, got: f64, want: f64, tolerance: f64) {
        let off = (got - want) / want;
        println!("{what}: {got:?} against {want:?}, {off:.3e} of it off");
        if off.is_nan() || off.abs() > tolerance {
            self.0
                .push(format!("{what}: {got:?}, not {want:?} ({off:.3e})"));
        }
    }

    /// The solid's volume, by both routes, and its centre of gravity (to `reach` mm).
    fn solid(&mut self, what: &str, part: &Part, volume: f64, centre: P, tolerance: (f64, f64)) {
        let Some((v, _)) = part.solid_mass(0) else {
            self.0.push(format!("{what}: no volume"));
            return;
        };
        self.relative(&format!("{what}: volume"), v, volume, tolerance.0);
        let Some((v, c)) = part.volume_centroid() else {
            self.0.push(format!("{what}: no centre"));
            return;
        };
        self.relative(&format!("{what}: centroid volume"), v, volume, tolerance.0);
        let off = geom::dist(c, centre);
        println!("{what}: centre {off:.3e} mm off");
        if off.is_nan() || off > tolerance.1 {
            self.0
                .push(format!("{what}: centre {c:?}, not {centre:?} ({off:.3e})"));
        }
    }
}

impl Drop for Check {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            assert!(self.0.is_empty(), "\n{}", self.0.join("\n"));
        }
    }
}

const WIDTH: f64 = 20.0;

/// A closed blade: the hairpin x = 2`l`u(1 − u), z = `g`u swept by [`WIDTH`] along y, a flat
/// mouth at x = 0 and two flat caps. Its legs run l/2 out and back, `g` apart at the mouth. The
/// skin's loop starts at its `start`th edge. The caps' edges, at y = 0 and at y = WIDTH, bulge by
/// `gaps` in z halfway along the first leg, towards the second, and lie on the skin at both ends
/// of that leg.
///
/// They stray in the caps' own planes, so the solid the skin, the mouth and the planes bound is
/// the same with it as without: a cap's face reaches to its straying edge, and the strip back to
/// the skin's own side takes that off again.
fn blade(l: f64, g: f64, start: usize, gaps: [f64; 2], uncertainty: f64) -> Part {
    uneven_blade([l, 0.0], g, 1.0, start, gaps, uncertainty)
}

/// The same with its second leg `short` shorter, the mouth slanting from one end to the other,
/// and with the skin's weights 1, `w`, `w`²: the same surface at another speed.
fn uneven_blade(
    [l, short]: [f64; 2],
    g: f64,
    w: f64,
    start: usize,
    gaps: [f64; 2],
    uncertainty: f64,
) -> Part {
    let mut s = Step::default();
    let ends = [[0.0, 0.0, 0.0], [short, 0.0, g]];
    let profile = [ends[0], [l, 0.0, 0.5 * g], ends[1]];
    let knots = [(3, 0.0), (3, 1.0)];
    let across = [0.0, WIDTH, 0.0];
    let far = |p: P| geom::add(p, across);
    let skin = s.swept(2, &profile, &[1.0, w, w * w], &knots, across);
    let [a0, b0] = ends.map(|p| s.vertex(p));
    let [a1, b1] = ends.map(|p| s.vertex(far(p)));
    let mut edge_curve = |points: [P; 3], gap: f64| {
        if gap == 0.0 {
            return s.spline(2, &points, &[1.0; 3], &knots);
        }
        // Each leg as a quartic: of its Bernstein polynomials only the middle one, 6s²(1 − s)²
        // and 3/8 at s = 1/2, takes a bulge.
        let middle = |p: P, q: P| geom::scale(geom::add(p, q), 0.5);
        let (out, back) = (middle(points[0], points[1]), middle(points[1], points[2]));
        let tip = middle(out, back);
        let raise = |[p, q, r]: [P; 3]| {
            let mix =
                |a: f64, b: f64, c: f64| [0, 1, 2].map(|i| (a * p[i] + b * q[i] + c * r[i]) / 6.0);
            let inner = [(3.0, 3.0, 0.0), (1.0, 4.0, 1.0), (0.0, 3.0, 3.0)];
            let [a, b, c] = inner.map(|(a, b, c)| mix(a, b, c));
            [p, a, b, c, r]
        };
        let mut raised = raise([points[0], out, tip]).to_vec();
        raised.extend_from_slice(&raise([tip, back, points[2]])[1..]);
        raised[2][2] += gap * 8.0 / 3.0;
        s.spline(4, &raised, &[1.0; 9], &[(5, 0.0), (4, 0.5), (5, 1.0)])
    };
    let near_curve = edge_curve(profile, gaps[0]);
    let far_curve = edge_curve(profile.map(far), gaps[1]);
    let near = s.edge(&a0, &b0, &near_curve);
    let far_edge = s.edge(&a1, &b1, &far_curve);
    let straight = |s: &mut Step, a: P, b: P, va: &str, vb: &str| {
        let line = s.line(a, b);
        s.edge(va, vb, &line)
    };
    let low = straight(&mut s, ends[0], far(ends[0]), &a0, &a1);
    let high = straight(&mut s, ends[1], far(ends[1]), &b0, &b1);
    let mouth = straight(&mut s, ends[0], ends[1], &a0, &b0);
    let far_mouth = straight(&mut s, far(ends[0]), far(ends[1]), &a1, &b1);
    let mut round = [
        (near.as_str(), false),
        (low.as_str(), true),
        (far_edge.as_str(), true),
        (high.as_str(), false),
    ];
    round.rotate_left(start);
    let x = [1.0, 0.0, 0.0];
    let planes = [
        s.plane(ends[0], [-g, 0.0, short], [0.0, 1.0, 0.0]),
        s.plane(ends[0], [0.0, -1.0, 0.0], x),
        s.plane(far(ends[0]), [0.0, 1.0, 0.0], x),
    ];
    let faces = [
        s.face(&skin, &[&round], false),
        s.face(
            &planes[0],
            &[&[
                (&low, false),
                (&mouth, true),
                (&high, true),
                (&far_mouth, false),
            ]],
            true,
        ),
        s.face(&planes[1], &[&[(&near, true), (&mouth, false)]], true),
        s.face(
            &planes[2],
            &[&[(&far_edge, false), (&far_mouth, true)]],
            true,
        ),
    ];
    s.solid(&faces, uncertainty)
}

/// ∫ x dz over the profile is g·l/3, and ∫ x²/2 dz over that is l/5.
fn blade_volume(l: f64, g: f64) -> (f64, P) {
    (WIDTH * g * l / 3.0, [0.2 * l, 0.5 * WIDTH, 0.5 * g])
}

/// Skin, mouth and caps; the hairpin's length is ∫ √(4l²(1 − 2u)² + g²) du.
fn blade_area(l: f64, g: f64) -> f64 {
    let half = 2.0 * l;
    let length = 0.5 * half.hypot(g) + g * g * (half / g).asinh() / (2.0 * half);
    WIDTH * (length + g) + 2.0 * g * l / 3.0
}

fn blades(l: f64, thicknesses: &[f64]) {
    let mut check = Check::default();
    for &g in thicknesses {
        for start in 0..4 {
            let part = blade(l, g, start, [0.0; 2], 1e-7);
            let what = format!("blade {l} × {g}, start {start}");
            let (volume, centre) = blade_volume(l, g);
            check.solid(&what, &part, volume, centre, (1e-9, 1e-9 * l));
            if let Some((_, area)) = part.solid_mass(0) {
                check.relative(&format!("{what}: area"), area, blade_area(l, g), 1e-9);
            }
        }
    }
}

/// The strips jumped from one leg to the other: the faces were right and alone closed the shell,
/// and the false strips of the two caps cancelled in the test of whether strips close it.
#[test]
fn a_blade_with_short_legs_is_its_exact_volume() {
    blades(10.0, &[1.0, 0.2, 0.1, 0.02, 0.01]);
}

#[test]
fn a_blade_with_long_legs_is_its_exact_volume() {
    blades(100.0, &[1.0, 0.2, 0.1]);
}

/// Legs that come within twice the distance a hinted search is let off by, near the tip: the
/// skin's walk ran along the other leg for part of each curved edge, where its area does not
/// see it, and the strips with it.
#[test]
fn a_blade_whose_walk_changes_legs_is_its_exact_volume() {
    blades(100.0, &[0.055, 0.06, 0.07, 0.075]);
    blades(200.0, &[0.06, 0.1, 0.15]);
}

/// Thinner still, the skin's own integral stepped to the wrong leg as well.
#[test]
fn a_blade_too_thin_for_its_own_walk_is_its_exact_volume() {
    blades(10.0, &[0.05, 0.002]);
    blades(100.0, &[0.05, 0.02, 0.01, 0.002]);
}

/// Legs of unequal length: the grid point nearest a node may be on the other leg wherever the
/// legs run less than half a step apart, and a search from there never comes back. The skin's
/// walk and the strips' own search both went wrong so, for up to two thirds of the volume (the
/// first five; the others were right). Uneven weights set the grid's points apart by the bend.
/// From one start of one blade the skin itself is lost, 200 mm² for 714, and its face refused.
#[test]
fn a_blade_with_unequal_legs_is_its_exact_volume_or_refused() {
    let mut check = Check::default();
    let mut refused = Vec::new();
    for (l, g, short, w) in [
        (100.0, 0.04, 0.1, 1.0),
        (100.0, 0.1, 40.0, 1.0),
        (100.0, 0.06, 10.0, 0.3),
        (40.0, 0.05, 10.0, 0.3),
        (200.0, 0.1, 0.1, 3.0),
        (100.0, 0.06, 10.0, 1.0),
        (100.0, 0.06, 0.02, 1.0),
    ] {
        for start in 0..4 {
            let part = uneven_blade([l, short], g, w, start, [0.0; 2], 1e-7);
            let what = format!("legs {l} and {short} less, {g} apart, weight {w}, start {start}");
            let Some((volume, _)) = part.solid_mass(0) else {
                refused.push(what);
                continue;
            };
            check.relative(&what, volume, WIDTH * g * (l / 3.0 - short / 6.0), 1e-9);
        }
    }
    assert!(refused.len() <= 1, "no volume: {refused:?}");
}

/// A real gap of 0.03 mm between an edge and the leg it bounds. Halfway along the leg, where the
/// gap is widest, the legs are g/2 apart and the edge lies between them: the second leg is
/// nearer to it than its own (g = 0.08), as near (0.12) and further (0.4). The strip closes the
/// gap back to the edge's own leg each time, whatever tolerance the file states.
#[test]
fn a_real_gap_is_closed_on_its_own_leg() {
    let gap = 0.03;
    let mut check = Check::default();
    for (g, second) in [(0.08, "nearer"), (0.12, "as near"), (0.4, "further")] {
        for uncertainty in [1e-7, 0.02, 0.05] {
            for start in 0..4 {
                let part = blade(10.0, g, start, [gap, 0.0], uncertainty);
                let what = format!("second leg {second}, tolerance {uncertainty}, start {start}");
                let (volume, centre) = blade_volume(10.0, g);
                check.solid(&what, &part, volume, centre, (1e-8, 1e-7));
            }
        }
    }
}

/// Legs 0.02 mm apart at the mouth, one curved edge loose by just under and just over the
/// tolerance the file states. The answer may not step where it passes the tolerance.
#[test]
fn a_loose_edge_beside_a_second_leg_moves_no_volume() {
    let tolerance = 1e-3;
    let mut check = Check::default();
    for share in [0.9, 1.1, 3.0] {
        for start in 0..4 {
            let part = blade(10.0, 0.02, start, [share * tolerance, 0.0], tolerance);
            let what = format!("loose by {share} of the tolerance, start {start}");
            let (volume, centre) = blade_volume(10.0, 0.02);
            check.solid(&what, &part, volume, centre, (1e-6, 1e-5));
        }
    }
}

/// Both caps' edges loose by the same. No point of the skin lies on them, so a strip may still run
/// from the other leg, and then the strips do not close the shell and are left out; before, the
/// two caps' were equal and opposite, passed for its closure, and took up to a quarter of the
/// volume. Without strips the volume lacks a third of the width times the
/// 4/15·gap·l by which a cap's edge strays: 4/15 of the gap over `g`, and no more.
#[test]
fn a_blade_loose_at_both_ends_is_wrong_by_what_its_edges_stray() {
    let mut check = Check::default();
    for (l, g) in [(100.0, 0.055), (200.0, 0.1)] {
        for gap in [1e-7, 1e-6, -1e-6] {
            let part = blade(l, g, 0, [gap; 2], 1e-7);
            let what = format!("blade {l} × {g} loose by {gap} at both ends");
            let (volume, _) = part.solid_mass(0).expect("a volume");
            check.relative(&what, volume, blade_volume(l, g).0, 0.27 * gap.abs() / g);
        }
    }
}

/// Uniform on [−1, 1): xorshift64*.
struct Noise(u64);

impl Noise {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 11) as f64 / (1u64 << 52) as f64 - 1.0
    }

    fn off(&mut self, p: P, size: f64) -> P {
        p.map(|x| x + size * self.next())
    }
}

/// The two arcs of a crescent from pole to pole, (0, ∓4) in the (x, z) half plane, each a circle
/// about a centre `a` from the axis: out along a = 3 and back along `back`.
fn crescent(back: f64, noise: f64, seed: u64, uncertainty: f64) -> Part {
    let mut noise_at = Noise(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut s = Step::default();
    let (mut profile, mut weights) = (vec![[0.0, 0.0, -4.0]], vec![1.0]);
    for (a, way) in [(3.0f64, 1.0), (back, -1.0)] {
        // Half the arc spans less than a quarter turn: two rational quadratics.
        let rho = a.hypot(4.0);
        let half = 0.5 * (4.0 / rho).asin();
        for (angle, w) in [
            (-half, half.cos()),
            (0.0, 1.0),
            (half, half.cos()),
            (2.0 * half, 1.0),
        ] {
            let (r, t) = (rho / w, way * angle);
            profile.push([r * t.cos() - a, 0.0, r * t.sin()]);
            weights.push(w);
        }
        // The arc's end is the pole itself.
        *profile.last_mut().unwrap() = [0.0, 0.0, 4.0 * way];
    }
    let knots = [(3, 0.0), (2, 0.25), (2, 0.5), (2, 0.75), (3, 1.0)];
    let turn = |p: P, u: f64| [p[0] * u.cos(), p[0] * u.sin(), p[2]];
    let wedge = std::f64::consts::PI / 180.0;
    let pole = s.vertex(noise_at.off(profile[0], noise));
    let [first, last] = [0.0, wedge].map(|u| {
        let points: Vec<P> = profile
            .iter()
            .map(|&p| noise_at.off(turn(p, u), noise))
            .collect();
        let curve = s.spline(2, &points, &weights, &knots);
        s.edge(&pole, &pole, &curve)
    });
    let swept = s.spline(2, &profile, &weights, &knots);
    let (origin, axis) = (s.point([0.0; 3]), s.direction([0.0, 0.0, 1.0]));
    let axis = s.add(format!("AXIS1_PLACEMENT('',{origin},{axis})"));
    let skin = s.add(format!("SURFACE_OF_REVOLUTION('',{swept},{axis})"));
    let start = s.plane([0.0; 3], [0.0, -1.0, 0.0], [1.0, 0.0, 0.0]);
    let (sin, cos) = wedge.sin_cos();
    let end = s.plane([0.0; 3], [-sin, cos, 0.0], [cos, sin, 0.0]);
    let faces = [
        s.face(&skin, &[&[(&last, true), (&first, false)]], true),
        s.face(&start, &[&[(&first, true)]], true),
        s.face(&end, &[&[(&last, false)]], true),
    ];
    s.solid(&faces, uncertainty)
}

/// A crescent 0.004 mm thick, one degree of it, its edges' control points up to 1e-9 mm off its
/// exact skin: strips that ran to the other sheet did not close the shell and were dropped, and
/// the open shell was 3e-6 off for want of the gaps' own 1e-9 mm strips. The gaps lie on the
/// skin's own sections to first order, so the exact crescent's volume is the solid's.
#[test]
fn a_noisy_thin_crescent_is_its_exact_volume() {
    // ∮ x²/2 dz and ∮ x³/3 dz over the profile by 40-digit quadrature, turned one degree.
    let volume = 0.000_674_181_446_244_434_1;
    let centre = [1.706_656_591_825_017, 0.014_893_766_441_083_91, 0.0];
    let mut check = Check::default();
    for seed in 1..=8 {
        let part = crescent(3.01, 1e-9, seed, 1e-7);
        check.solid(&format!("seed {seed}"), &part, volume, centre, (1e-9, 1e-9));
    }
}

/// A 20 × 20 × 10 block with a bore of radius 5 whose rims were drawn `gap` wider. The block's
/// flat faces reach only to the rims, and the strips are the flat rings between rim and bore. The
/// two rings cancel in the shell's area vector, which the faces alone already close, and without
/// them the volume is a third of the rings' prism off.
fn widened_bore(gap: f64, spline: bool) -> Part {
    let (r, h, side) = (5.0, 10.0, 10.0);
    let mut s = Step::default();
    let corners = [[-side, -side], [side, -side], [side, side], [-side, side]];
    let at = |c: [f64; 2], z: f64| [c[0], c[1], z];
    let x = [1.0, 0.0, 0.0];
    let up = [0.0, 0.0, 1.0];
    let level = |s: &mut Step, z: f64| {
        let v: Vec<_> = corners.iter().map(|&c| s.vertex(at(c, z))).collect();
        let e: Vec<_> = (0..4)
            .map(|i| {
                let j = (i + 1) % 4;
                let line = s.line(at(corners[i], z), at(corners[j], z));
                s.edge(&v[i], &v[j], &line)
            })
            .collect();
        let frame = s.frame([0.0, 0.0, z], up, x);
        let circle = s.add(format!("CIRCLE('',{frame},{:?})", r + gap));
        let start = s.vertex([r + gap, 0.0, z]);
        let rim = s.edge(&start, &start, &circle);
        (v, e, start, rim)
    };
    let (v0, e0, s0, rim0) = level(&mut s, 0.0);
    let (v1, e1, s1, rim1) = level(&mut s, h);
    let posts: Vec<_> = (0..4)
        .map(|i| {
            let line = s.line(at(corners[i], 0.0), at(corners[i], h));
            s.edge(&v0[i], &v1[i], &line)
        })
        .collect();
    let line = s.line([r, 0.0, 0.0], [r, 0.0, h]);
    let seam = s.edge(&s0, &s1, &line);
    let bore = if spline {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let ring = [
            [1.0, 0.0],
            [1.0, 1.0],
            [0.0, 1.0],
            [-1.0, 1.0],
            [-1.0, 0.0],
            [-1.0, -1.0],
            [0.0, -1.0],
            [1.0, -1.0],
            [1.0, 0.0],
        ]
        .map(|[c, d]| [r * c, r * d, 0.0]);
        let weights = [1.0, w, 1.0, w, 1.0, w, 1.0, w, 1.0];
        let knots = [(3, 0.0), (2, 0.25), (2, 0.5), (2, 0.75), (3, 1.0)];
        s.swept(2, &ring, &weights, &knots, [0.0, 0.0, h])
    } else {
        let frame = s.frame([0.0; 3], up, x);
        s.add(format!("CYLINDRICAL_SURFACE('',{frame},{r:?})"))
    };
    let mut faces = Vec::new();
    let bottom = s.plane([0.0; 3], [0.0, 0.0, -1.0], x);
    let outline: Vec<_> = e0.iter().rev().map(|e| (e.as_str(), false)).collect();
    faces.push(s.face(&bottom, &[&outline, &[(&rim0, true)]], true));
    let top = s.plane([0.0, 0.0, h], up, x);
    let outline: Vec<_> = e1.iter().map(|e| (e.as_str(), true)).collect();
    faces.push(s.face(&top, &[&outline, &[(&rim1, false)]], true));
    for i in 0..4 {
        let j = (i + 1) % 4;
        let (a, b) = (corners[i], corners[j]);
        let along = [(b[0] - a[0]) / 20.0, (b[1] - a[1]) / 20.0, 0.0];
        let wall = s.plane(at(a, 0.0), [along[1], -along[0], 0.0], along);
        faces.push(s.face(
            &wall,
            &[&[
                (&e0[i], true),
                (&posts[j], true),
                (&e1[i], false),
                (&posts[i], false),
            ]],
            true,
        ));
    }
    faces.push(s.face(
        &bore,
        &[&[(&rim1, true), (&seam, false), (&rim0, false), (&seam, true)]],
        false,
    ));
    s.solid(&faces, 0.01)
}

/// Real gaps whose strips cancel in the area vector, as the blades' false ones did: no test on
/// the area vector alone may drop them.
#[test]
fn a_bore_with_wider_rims_keeps_its_strips() {
    let volume = 4000.0 - std::f64::consts::PI * 250.0;
    let centre = [0.0, 0.0, 5.0];
    let mut check = Check::default();
    for spline in [false, true] {
        for gap in [1e-5, 1e-3] {
            let part = widened_bore(gap, spline);
            let what = format!("spline {spline}, gap {gap}");
            // (A strip takes the bore's own rim to run as fast as the edge, so its ring is π·gap²
            // too large: a relative 3e-9 of this volume at the wider gap. Without strips the
            // error is 3e-5.)
            check.solid(
                &what,
                &part,
                volume,
                centre,
                (1e-12 + 5e-3 * gap * gap, 1e-10),
            );
        }
    }
}

/// Strips that are right today: one leg, or two far apart, and noisy edges. These must stay.
#[test]
fn strips_with_no_second_sheet_nearby_do_not_move() {
    let mut check = Check::default();
    for start in 0..4 {
        let part = blade(10.0, 10.0, start, [1e-6, 0.0], 1e-5);
        let (volume, centre) = blade_volume(10.0, 10.0);
        let what = format!("open hairpin, start {start}");
        check.solid(&what, &part, volume, centre, (1e-12, 1e-11));
    }
}

/// A peg of radius `r` from z = 0 to `h` under a cap of a sphere about the origin's axis, their
/// common rim drawn `gap` wider. The cylinder's copy of the rim is its own circle at z = h, the
/// sphere's the circle in line with the rim from the sphere's centre, and the solid's profile
/// runs from one to the rim and on to the other.
#[test]
fn a_rim_off_a_cylinder_and_a_sphere_is_closed_to_both() {
    let (r, h, ball) = (5.0f64, 10.0, 8.0f64);
    let below = (ball * ball - r * r).sqrt();
    let centre = h - below;
    let pi = std::f64::consts::PI;
    let mut check = Check::default();
    for gap in [1e-6, 1e-3, 0.05, -0.05] {
        let mut s = Step::default();
        let (x, up) = ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        let circle = |s: &mut Step, radius: f64, z: f64| {
            let frame = s.frame([0.0, 0.0, z], up, x);
            let curve = s.add(format!("CIRCLE('',{frame},{radius:?})"));
            let start = s.vertex([radius, 0.0, z]);
            (s.edge(&start, &start, &curve), start)
        };
        let (foot, a) = circle(&mut s, r, 0.0);
        let (rim, b) = circle(&mut s, r + gap, h);
        let line = s.line([r, 0.0, 0.0], [r + gap, 0.0, h]);
        let seam = s.edge(&a, &b, &line);
        let frame = s.frame([0.0; 3], up, x);
        let side = s.add(format!("CYLINDRICAL_SURFACE('',{frame},{r:?})"));
        let frame = s.frame([0.0, 0.0, centre], up, x);
        let cap = s.add(format!("SPHERICAL_SURFACE('',{frame},{ball:?})"));
        let bottom = s.plane([0.0; 3], [0.0, 0.0, -1.0], x);
        let faces = [
            s.face(&bottom, &[&[(&foot, false)]], true),
            s.face(
                &side,
                &[&[(&foot, true), (&seam, true), (&rim, false), (&seam, false)]],
                true,
            ),
            s.face(&cap, &[&[(&rim, true)]], true),
        ];
        let part = s.solid(&faces, 1e-7);
        // The rim's foot on the sphere, and the profile's volume: a cylinder, a frustum up to
        // the rim's height again, and the sphere's cap.
        let reach = (r + gap).hypot(below);
        let (rho, z) = (ball * (r + gap) / reach, centre + ball * below / reach);
        let frustum = pi * (z - h) * ((r + gap).powi(2) + (r + gap) * rho + rho * rho) / 3.0;
        let top = centre + ball - z;
        let volume = pi * r * r * h + frustum + pi * top * top * (3.0 * ball - top) / 3.0;
        let (got, _) = part.solid_mass(0).expect("a volume");
        check.relative(
            &format!("rim {gap} wide of a peg and its ball"),
            got,
            volume,
            1e-12,
        );
    }
}
