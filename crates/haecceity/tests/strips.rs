//! The strips that close a shell (#670) on surfaces with a second sheet beside the first: each
//! must run from the sheet its face was integrated on. Every part is written here from its closed
//! form.
use haecceity::{Part, geom, read_step, step::Placement};

type P = [f64; 3];

/// STEP text, one entity a line, each edge's uses by the faces, and where the part's origin lies,
/// if it is moved; then it is also [`turned`]. Or any placement of all of it.
#[derive(Default)]
struct Step(
    Vec<String>,
    Vec<(String, bool)>,
    Option<P>,
    Option<Placement>,
);

impl Step {
    fn add(&mut self, entity: String) -> String {
        self.0.push(entity);
        format!("#{}", self.0.len())
    }

    /// `d` turned as its placement says.
    fn placed(&self, d: P) -> P {
        self.3
            .map_or(d, |rows| rows.map(|[a, b, c, _]| geom::dot([a, b, c], d)))
    }

    fn point(&mut self, p: P) -> String {
        let p = self.2.map_or(p, |origin| geom::add(turned(p), origin));
        let shift = self.3.map_or([0.0; 3], |rows| rows.map(|row| row[3]));
        let p = geom::add(self.placed(p), shift);
        self.add(format!("CARTESIAN_POINT('',{})", list(&p)))
    }

    fn vertex(&mut self, p: P) -> String {
        let p = self.point(p);
        self.add(format!("VERTEX_POINT('',{p})"))
    }

    fn direction(&mut self, d: P) -> String {
        let d = self.2.map_or(d, |_| turned(d));
        let d = self.placed(d);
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

    /// The Bézier arc through `points` swept `by`, its first parameter along the sweep.
    fn swept_first(&mut self, points: &[P], by: P) -> String {
        let rows = [[0.0; 3], by].map(|by| {
            let row: Vec<_> = points
                .iter()
                .map(|&p| self.point(geom::add(p, by)))
                .collect();
            format!("({})", row.join(","))
        });
        let (degree, ones) = (points.len() - 1, list(&vec![1.0; points.len()]));
        let ends = degree + 1;
        self.add(format!(
            "(BOUNDED_SURFACE() B_SPLINE_SURFACE(1,{degree},({}),.UNSPECIFIED.,.F.,.F.,.F.) \
             B_SPLINE_SURFACE_WITH_KNOTS((2,2),({ends},{ends}),(0.0,1.0),(0.0,1.0),.UNSPECIFIED.) \
             GEOMETRIC_REPRESENTATION_ITEM() RATIONAL_B_SPLINE_SURFACE(({ones},{ones})) \
             REPRESENTATION_ITEM('') SURFACE())",
            rows.join(","),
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

/// `p` turned by 2 radians about (1, 2, 2).
fn turned(p: P) -> P {
    let axis = [1.0 / 3.0, 2.0 / 3.0, 2.0 / 3.0];
    let (sin, cos) = 2.0f64.sin_cos();
    let along = geom::scale(axis, geom::dot(axis, p) * (1.0 - cos));
    let across = geom::scale(geom::cross(axis, p), sin);
    geom::add(geom::add(geom::scale(p, cos), across), along)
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

    /// [`Self::solid`] where it is not `refused`; where it is, the volume it would have.
    fn solid_or_refused(
        &mut self,
        what: &str,
        part: &Part,
        volume: f64,
        centre: P,
        tolerance: (f64, f64),
        refused: bool,
    ) {
        let (open, _) = part.solid_mass_open_ok(0).expect("a volume");
        self.relative(&format!("{what}: inside"), open, volume, tolerance.0);
        if !refused {
            self.solid(what, part, volume, centre, tolerance);
        } else if part.solid_mass(0).is_some() || part.volume_centroid().is_some() {
            self.0.push(format!("{what}: published"));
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
/// gap back to the edge's own leg each time, whatever tolerance the file states. It is worth 2/15 of
/// the gap over `g`: only the third is little enough to be published.
#[test]
fn a_real_gap_is_closed_on_its_own_leg() {
    let gap = 0.03;
    let mut check = Check::default();
    for (g, second, refused) in [
        (0.08, "nearer", true),
        (0.12, "as near", true),
        (0.4, "further", false),
    ] {
        for uncertainty in [1e-7, 0.02, 0.05] {
            for start in 0..4 {
                let part = blade(10.0, g, start, [gap, 0.0], uncertainty);
                let what = format!("second leg {second}, tolerance {uncertainty}, start {start}");
                let (volume, centre) = blade_volume(10.0, g);
                check.solid_or_refused(&what, &part, volume, centre, (1e-8, 1e-7), refused);
            }
        }
    }
}

/// Legs 0.02 mm apart at the mouth, one curved edge loose by just under and just over the
/// tolerance the file states. The answer may not step where it passes the tolerance. Looser, the
/// solid is refused for what its strips are worth, 2/15 of the gap over 0.02 and at most 1/50, and
/// not for the tolerance. (Three times the tolerance is just that much, and is not asked for.)
#[test]
fn a_loose_edge_beside_a_second_leg_moves_no_volume() {
    let tolerance = 1e-3;
    let mut check = Check::default();
    for (share, refused) in [(0.9, false), (1.1, false), (2.5, false), (3.5, true)] {
        for start in 0..4 {
            let part = blade(10.0, 0.02, start, [share * tolerance, 0.0], tolerance);
            let what = format!("loose by {share} of the tolerance, start {start}");
            let (volume, centre) = blade_volume(10.0, 0.02);
            check.solid_or_refused(&what, &part, volume, centre, (1e-6, 1e-5), refused);
        }
    }
}

/// Both caps' edges loose by the same. No point of the skin lies on them, so a strip may still run
/// from the other leg, and then the strips do not close the shell and are left out; before, the
/// two caps' were equal and opposite, passed for its closure, and took up to a quarter of the
/// volume. Without strips the volume lacks a third of the width times the 4/15·gap·l by which a
/// cap's edge strays: 4/15 of the gap over `g`, and no more. That is what the strips from the
/// nearest points of the skin are worth, whatever those from the other leg are, so the volume is
/// published while it is little.
#[test]
fn a_blade_loose_at_both_ends_is_published_while_that_moves_little() {
    let mut check = Check::default();
    for (l, g) in [(100.0, 0.055), (200.0, 0.1)] {
        for gap in [1e-7, 1e-6, -1e-6, 5e-6, 1e-3] {
            let part = blade(l, g, 0, [gap; 2], 1e-7);
            let what = format!("blade {l} × {g} loose by {gap} at both ends");
            let (exact, bound) = (blade_volume(l, g).0, 0.27 * gap.abs() / g);
            let (volume, _) = part.solid_mass_open_ok(0).expect("a volume");
            check.relative(&what, volume, exact, bound);
            let published = part.solid_mass(0).map(|m| m.0);
            if gap > 1e-6 {
                assert_eq!(published, None, "{what}");
            } else {
                check.relative(&what, published.unwrap_or(f64::NAN), exact, bound);
            }
        }
    }
}

/// A closed profile in (x, z), a cubic spline out and one back with a straight line after each,
/// swept by `width` along y, its origin at `place`. The edges of one cap leave the splines by up
/// to `gap`. With weights 1, `w`, `w`², ... the surfaces are the same at another speed where a
/// spline is a single cubic.
fn prism([out, back]: [&[[f64; 2]]; 2], w: f64, width: f64, gap: f64, place: P) -> Part {
    let mut s = Step(Vec::new(), Vec::new(), Some(place), None);
    let at = |[x, z]: [f64; 2], y: f64| [x, y, z];
    let corners = [out[0], *out.last().unwrap(), back[0], *back.last().unwrap()];
    let knots = |points: &[[f64; 2]]| {
        let spans = points.len() - 3;
        let mult = |k: usize| if k == 0 || k == spans { 4 } else { 1 };
        let knots = (0..=spans).map(|k| (mult(k), k as f64 / spans as f64));
        knots.collect::<Vec<_>>()
    };
    let ends = [0.0, width].map(|y| corners.map(|c| s.vertex(at(c, y))));
    let rails: Vec<_> = (0..4)
        .map(|i| {
            let line = s.line(at(corners[i], 0.0), at(corners[i], width));
            s.edge(&ends[0][i], &ends[1][i], &line)
        })
        .collect();
    let mut rims = [Vec::new(), Vec::new()];
    for (side, y) in [0.0, width].into_iter().enumerate() {
        for i in 0..4 {
            let j = (i + 1) % 4;
            let curve = if i % 2 == 0 {
                let points = if i == 0 { out } else { back };
                let last = points.len() - 1;
                let off = |k: usize| {
                    if side == 1 || k == 0 || k == last {
                        0.0
                    } else {
                        gap
                    }
                };
                let curve = points.iter().enumerate();
                let curve: Vec<P> = curve.map(|(k, &[x, z])| at([x, z + off(k)], y)).collect();
                s.spline(3, &curve, &vec![1.0; last + 1], &knots(points))
            } else {
                s.line(at(corners[i], y), at(corners[j], y))
            };
            let edge = s.edge(&ends[side][i], &ends[side][j], &curve);
            rims[side].push(edge);
        }
    }
    let mut faces = Vec::new();
    for i in 0..4 {
        let j = (i + 1) % 4;
        // The profile runs with the material on its left in (x, z).
        let round = [
            (rims[0][i].as_str(), false),
            (rails[i].as_str(), true),
            (rims[1][i].as_str(), true),
            (rails[j].as_str(), false),
        ];
        let (a, b) = (corners[i], corners[j]);
        let (surface, same_sense) = if i % 2 == 0 {
            let points = if i == 0 { out } else { back };
            let weights: Vec<_> = (0..points.len()).map(|k| w.powi(k as i32)).collect();
            let net: Vec<P> = points.iter().map(|&p| at(p, 0.0)).collect();
            let across = [0.0, width, 0.0];
            (s.swept(3, &net, &weights, &knots(points), across), false)
        } else {
            let normal = [b[1] - a[1], 0.0, a[0] - b[0]];
            (s.plane(at(a, 0.0), normal, [0.0, 1.0, 0.0]), true)
        };
        faces.push(s.face(&surface, &[&round], same_sense));
    }
    for (side, y) in [0.0, width].into_iter().enumerate() {
        let far = side == 1;
        let mut round: Vec<_> = rims[side].iter().map(|e| (e.as_str(), !far)).collect();
        if far {
            round.reverse();
        }
        let normal = [0.0, if far { 1.0 } else { -1.0 }, 0.0];
        let plane = s.plane([0.0, y, 0.0], normal, [1.0, 0.0, 0.0]);
        faces.push(s.face(&plane, &[&round], true));
    }
    s.solid(&faces, 1e-5)
}

/// What a part answers does not depend on what it was asked first. Moments ask for a finer walk
/// of a face's edges after its mass is settled, and far from the origin that walk may be given
/// up halfway: the strips read it, and lost up to 6% of the volume.
#[test]
fn a_volume_does_not_depend_on_what_was_asked_first() {
    let mut check = Check::default();
    let mut noise = Noise(0x9e37_79b9_7f4a_7c15);
    let mut between = |lo: f64, hi: f64| lo * (hi / lo).powf(0.5 * (noise.next() + 1.0));
    let volume = |part: &Part| part.solid_mass(0).map_or(0.0, |(v, _)| v);
    for k in 0..80 {
        let l = between(15.0, 60.0);
        let (g, width) = (l * between(0.005, 0.02), between(0.15, 0.5));
        let gap = g * between(0.003, 0.05);
        let place = [0; 3].map(|_| between(1e3, 6e3));
        // A sheet folded like an S. Every fourth is a flat bar with a long wavy top instead, and
        // every other sheet has uneven weights: both are integrated the other way round.
        let mut out = vec![
            [0.0, 0.0],
            [1.6 * l, 0.2 * g],
            [-0.6 * l, 1.2 * g],
            [l, 1.4 * g],
        ];
        let mut back = [
            [l + 0.3 * g, 1.8 * g],
            [-0.6 * l, 1.9 * g],
            [1.6 * l, 0.6 * g],
            [-0.5 * g, 0.35 * g],
        ];
        if k % 4 == 3 {
            let wave = |i: u32| [l * f64::from(i) / 79.0, 0.1 * g * f64::from(i % 3)];
            out = (0..80).map(wave).collect();
            back = [l, 0.7 * l, 0.3 * l, 0.0].map(|x| [x, 2.0 * g]);
        }
        let w = if k % 4 == 1 { 3.0 } else { 1.0 };
        let build = || prism([&out, &back], w, width, gap, place);
        let first = volume(&build());
        let part = build();
        part.volume_centroid();
        for face in 0..part.faces.len() {
            part.face_moments(face);
        }
        let then = volume(&part);
        if first != 0.0 || then != 0.0 {
            let what = format!("{k}: {l} long, {g} thick, {width} wide, {gap} loose, at {place:?}");
            check.relative(&what, then, first, 1e-10);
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
            // (Without strips the error is 3e-5.)
            check.solid(&what, &part, volume, centre, (2e-11, 1e-10));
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
/// runs from one to the rim and on to the other. At a gap of 0.05 the strips are 5e-3 of the
/// solid's area: they close it as exactly, but are too wide for its volume to be published.
#[test]
fn a_rim_off_a_cylinder_and_a_sphere_is_closed_to_both() {
    let (r, h, ball) = (5.0f64, 10.0, 8.0f64);
    let below = (ball * ball - r * r).sqrt();
    let centre = h - below;
    let pi = std::f64::consts::PI;
    let mut check = Check::default();
    for gap in [1e-6, 1e-3, 4e-3, -4e-3, 0.05, -0.05] {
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
        let (got, _) = part.solid_mass_open_ok(0).expect("a volume");
        assert_eq!(part.solid_mass(0).is_none(), gap.abs() > 0.01, "rim {gap}");
        check.relative(
            &format!("rim {gap} wide of a peg and its ball"),
            got,
            volume,
            1e-12,
        );
    }
}

/// A Bézier arc of a profile in (x, z), each pole times its weight and then the weight.
type Arc = Vec<P>;

fn arc(poles: &[[f64; 2]], w: f64) -> Arc {
    let weigh = |(i, [x, z]): (usize, &[f64; 2])| {
        let w = w.powi(i as i32);
        [x * w, z * w, w]
    };
    poles.iter().enumerate().map(weigh).collect()
}

fn mix(a: P, b: P, t: f64) -> P {
    geom::add(geom::scale(a, 1.0 - t), geom::scale(b, t))
}

/// The same curve one degree higher and with a knot at each of `cuts`, its inner poles `off` to
/// the left of the way it runs, times each of `wave` in turn.
fn stray(arc: &Arc, cuts: &[f64], off: f64, wave: &[f64]) -> (Vec<[f64; 2]>, Vec<f64>) {
    let n = arc.len();
    let mut poles = vec![arc[0]];
    poles.extend((1..n).map(|i| mix(arc[i], arc[i - 1], i as f64 / n as f64)));
    poles.push(arc[n - 1]);
    let mut knots = [vec![0.0; n + 1], vec![1.0; n + 1]].concat();
    for &t in cuts {
        let k = knots.iter().rposition(|&u| u <= t).unwrap();
        let mut next = poles[..=k - n].to_vec();
        for i in k - n + 1..=k {
            let share = (t - knots[i]) / (knots[i + n] - knots[i]);
            next.push(mix(poles[i - 1], poles[i], share));
        }
        next.extend_from_slice(&poles[k..]);
        poles = next;
        knots.insert(k + 1, t);
    }
    let weights = poles.iter().map(|p| p[2]).collect();
    let mut points: Vec<_> = poles.iter().map(|p| [p[0] / p[2], p[1] / p[2]]).collect();
    for k in 1..points.len() - 1 {
        // Each from its moved neighbour to the next.
        let (a, b) = (points[k - 1], points[k + 1]);
        let (x, z) = (b[0] - a[0], b[1] - a[1]);
        let length = x.hypot(z);
        let off = off * wave[(k - 1) % wave.len()];
        points[k][0] -= z / length * off;
        points[k][1] += x / length * off;
    }
    (points, weights)
}

/// The closed `profile`, clockwise from −y, swept by `width` along y. The two caps' edges of the
/// arc `i` stray from the swept faces by `off[i]` in the caps' planes, so that the volume of the
/// solid is its profile's times `width` all the same.
fn strayed(profile: &[Arc], width: f64, off: &[[f64; 2]], uncertainty: f64) -> Part {
    loosened(profile, width, off, [[0.0; 2]; 2], uncertainty)
}

/// The same with the edges' first corner `loose` by so much in x and z, at either end: the edges
/// meet there, and the first and the last arc's surfaces where the profile starts.
fn loosened(
    profile: &[Arc],
    width: f64,
    off: &[[f64; 2]],
    loose: [[f64; 2]; 2],
    uncertainty: f64,
) -> Part {
    built(profile, width, off, loose, &[1.0], None, uncertainty)
}

/// [`strayed`] with its edges in waves, and put `at` another place.
fn waved(
    profile: &[Arc],
    width: f64,
    off: &[[f64; 2]],
    wave: &[f64],
    at: Option<Placement>,
    uncertainty: f64,
) -> Part {
    built(profile, width, off, [[0.0; 2]; 2], wave, at, uncertainty)
}

/// Without a `wave` the edges are the profile's arcs, moved to the loose corner, and `off[i]` moves
/// the inner poles of the arc `i`'s in x and z, alike in both caps. Such an arc has
/// no weights, and its face runs along y first.
fn built(
    profile: &[Arc],
    width: f64,
    off: &[[f64; 2]],
    loose: [[f64; 2]; 2],
    wave: &[f64],
    at: Option<Placement>,
    uncertainty: f64,
) -> Part {
    const CUTS: [f64; 4] = [0.2, 0.4, 0.6, 0.8];
    let mut s = Step(Vec::new(), Vec::new(), None, at);
    let n = profile.len();
    let sides = [0.0, width];
    let corner = |i: usize, y: f64| {
        let [x, z, w] = profile[i % n][0];
        [x / w, y, z / w]
    };
    let vertex = |i: usize, side: usize| {
        let [x, y, z] = corner(i, sides[side]);
        let [dx, dz] = if i.is_multiple_of(n) {
            loose[side]
        } else {
            [0.0; 2]
        };
        [x + dx, y, z + dz]
    };
    let vertices = [0, 1].map(|side| {
        (0..n)
            .map(|i| s.vertex(vertex(i, side)))
            .collect::<Vec<_>>()
    });
    let rails: Vec<_> = (0..n)
        .map(|i| {
            let line = s.line(vertex(i, 0), vertex(i, 1));
            s.edge(&vertices[0][i], &vertices[1][i], &line)
        })
        .collect();
    let mut caps = [Vec::new(), Vec::new()];
    let mut faces = Vec::new();
    for (i, arc) in profile.iter().enumerate() {
        let (degree, j) = (arc.len() - 1, (i + 1) % n);
        for (side, y) in sides.into_iter().enumerate() {
            let curve = if degree == 1 {
                s.line(vertex(i, side), vertex(j, side))
            } else {
                let mut arc = arc.clone();
                for (pole, i) in [(0, i), (degree, j)] {
                    let ([x, _, z], w) = (vertex(i, side), arc[pole][2]);
                    (arc[pole][0], arc[pole][1]) = (x * w, z * w);
                }
                if wave.is_empty() {
                    let mut points: Vec<_> =
                        arc.iter().map(|p| [p[0] / p[2], y, p[1] / p[2]]).collect();
                    for p in &mut points[1..degree] {
                        *p = geom::add(*p, [off[i][0], 0.0, off[i][1]]);
                    }
                    let weights: Vec<_> = arc.iter().map(|p| p[2]).collect();
                    let knots = [(degree + 1, 0.0), (degree + 1, 1.0)];
                    let curve = s.spline(degree, &points, &weights, &knots);
                    caps[side].push(s.edge(&vertices[side][i], &vertices[side][j], &curve));
                    continue;
                }
                let (points, weights) = stray(&arc, &CUTS, off[i][side], wave);
                let points: Vec<_> = points.into_iter().map(|[x, z]| [x, y, z]).collect();
                let mut knots = vec![(degree + 2, 0.0)];
                knots.extend(CUTS.map(|t| (1, t)));
                knots.push((degree + 2, 1.0));
                s.spline(degree + 1, &points, &weights, &knots)
            };
            caps[side].push(s.edge(&vertices[side][i], &vertices[side][j], &curve));
        }
        let y_first = wave.is_empty() && off[i] != [0.0; 2];
        let surface = if degree == 1 {
            // Through the edges' own corners, between those of the two ends.
            let [a, b] = [i, j].map(|i| mix(vertex(i, 0), vertex(i, 1), 0.5));
            let out = [b[2] - a[2], 0.0, a[0] - b[0]];
            s.plane(a, out, [0.0, 1.0, 0.0])
        } else if y_first {
            let points: Vec<_> = arc.iter().map(|p| [p[0], 0.0, p[1]]).collect();
            s.swept_first(&points, [0.0, width, 0.0])
        } else {
            let points: Vec<_> = arc
                .iter()
                .map(|p| [p[0] / p[2], 0.0, p[1] / p[2]])
                .collect();
            let weights: Vec<_> = arc.iter().map(|p| p[2]).collect();
            let knots = [(degree + 1, 0.0), (degree + 1, 1.0)];
            s.swept(degree, &points, &weights, &knots, [0.0, width, 0.0])
        };
        let round = [
            (rails[i].as_str(), true),
            (caps[1][i].as_str(), true),
            (rails[j].as_str(), false),
            (caps[0][i].as_str(), false),
        ];
        // Along the arc and then along y is into the solid.
        faces.push(s.face(&surface, &[&round], degree == 1 || y_first));
    }
    for (side, y) in sides.into_iter().enumerate() {
        let out = [0.0, 2.0 * side as f64 - 1.0, 0.0];
        let plane = s.plane([0.0, y, 0.0], out, [1.0, 0.0, 0.0]);
        let mut round: Vec<_> = caps[side].iter().map(|e| (e.as_str(), side == 0)).collect();
        if side == 1 {
            round.reverse();
        }
        faces.push(s.face(&plane, &[&round], true));
    }
    s.solid(&faces, uncertainty)
}

/// ∮ x dz round the profile.
fn profile_area(profile: &[Arc]) -> f64 {
    let at = |arc: &Arc, t: f64| {
        let mut poles = arc.clone();
        while poles.len() > 1 {
            poles = poles.windows(2).map(|p| mix(p[0], p[1], t)).collect();
        }
        [poles[0][0] / poles[0][2], poles[0][1] / poles[0][2]]
    };
    let mut area = 0.0;
    for arc in profile {
        for i in 0..20_000 {
            let ([x0, z0], [x1, z1]) = (at(arc, i as f64 / 2e4), at(arc, (i + 1) as f64 / 2e4));
            area += 0.5 * (x0 + x1) * (z1 - z0);
        }
    }
    area
}

/// A sheet bent once, its legs `l` and `l - short` long and `g` apart at their ends.
fn hairpin(l: f64, g: f64, short: f64, w: f64) -> Vec<Arc> {
    let ends = [[0.0, 0.0], [short, g]];
    let bend = arc(&[ends[0], [l, 0.5 * g], ends[1]], w);
    vec![bend, arc(&[ends[1], ends[0]], 1.0)]
}

/// A sheet bent twice, its legs `l` long and about `g` apart.
fn double_fold(l: f64, g: f64) -> Vec<Arc> {
    let tips = [[l, 1.4 * g], [l + 0.3 * g, 1.8 * g], [-0.5 * g, 0.35 * g]];
    vec![
        arc(
            &[[0.0, 0.0], [1.6 * l, 0.2 * g], [-0.6 * l, 1.2 * g], tips[0]],
            1.0,
        ),
        arc(&[tips[0], tips[1]], 1.0),
        arc(
            &[tips[1], [-0.6 * l, 1.9 * g], [1.6 * l, 0.6 * g], tips[2]],
            1.0,
        ),
        arc(&[tips[2], [0.0, 0.0]], 1.0),
    ]
}

/// Three folds whose edges stray nearly as far as their legs are apart, after three of a review's
/// thousands (x00474, x01654 and x00800). On such an edge a point of the other leg is as good, the
/// strips do not close the shell, and the volume without them is 59%, 53% and 16% off: refused
/// when this was written.
///
/// The fourth (after f00984) strays less, and its strips are applied: they leave 7e-6 of the
/// solid's area open, no more than a sound solid may, but a tenth of their own. They nearly cancel
/// in that, and the volume is 0.8% off.
#[test]
fn folds_whose_edges_stray_as_far_as_their_legs_are_right_or_refused() {
    let double = double_fold(9.03, 0.0455);
    let still = [0.0; 2];
    for (name, profile, width, off, uncertainty) in [
        (
            "x00474",
            hairpin(88.1, 5.41, 18.9, 0.3),
            0.529,
            vec![[-4.3; 2], still],
            1e-3,
        ),
        (
            "x01654",
            hairpin(11.1, 0.204, 3.19, 3.0),
            18.1,
            vec![[-0.16; 2], still],
            0.02,
        ),
        (
            "x00800",
            double,
            4.12,
            vec![[0.023, -0.0115], still, [-0.0069, 0.0161], still],
            0.02,
        ),
        (
            "f00984",
            double_fold(10.0, 0.1),
            100.0,
            vec![[-0.015, 0.0], still, still, still],
            1e-3,
        ),
    ] {
        let part = strayed(&profile, width, &off, uncertainty);
        let volume = profile_area(&profile) * width;
        let (open, _) = part.solid_mass_open_ok(0).expect("a volume");
        println!(
            "{name}: {open} against {volume}, {:.3e} off",
            open / volume - 1.0
        );
        let mut check = Check::default();
        let inertia = part.solid_inertia(0).map(|i| i.volume);
        let centroid = part.volume_centroid().map(|c| c.0);
        let mass = part.solid_mass(0).map(|m| m.0);
        for published in [mass, centroid, inertia].into_iter().flatten() {
            check.relative(name, published, volume, 1e-6);
        }

        // The same fold with its edges on it is measured.
        let sound = strayed(&profile, width, &vec![still; profile.len()], uncertainty);
        let (got, _) = sound.solid_mass(0).expect("a volume");
        check.relative(name, got, volume, 1e-6);
    }
}

/// The feet of these edges, a nanometre off a surface 0.03 mm from its other leg, are partly
/// found on that leg. Their strips do not close the shell, and by those feet are worth a seventh
/// of the volume, which is right all the same: at the two ends they stray opposite ways.
#[test]
fn a_thin_fold_with_true_edges_is_its_exact_volume() {
    let mut check = Check::default();
    for (short, w) in [(0.5, 3.0), (0.5, 0.3), (4.0, 3.0)] {
        for size in [1e-6, 1e-7] {
            let profile = hairpin(10.0, 0.03, short, w);
            let part = strayed(&profile, 20.0, &[[size, -size], [0.0; 2]], 1e-6);
            let what = format!("{short} {w} {size}");
            let volume = profile_area(&profile) * 20.0;
            let mass = part.solid_mass(0).map_or(f64::NAN, |m| m.0);
            check.relative(&what, mass, volume, 1e-8);
            let centroid = part.volume_centroid().map_or(f64::NAN, |c| c.0);
            check.relative(&what, centroid, volume, 1e-6);
        }
    }
}

/// The edges' corner lies off the skin's: 0.001 mm at both ends, and 0.007 mm, on one side at one
/// end and on the other at the other. The strips close the shell, and leave next to nothing open,
/// but on its wrong side: they take 3 to 6% of the volume.
#[test]
fn strips_that_close_a_blade_on_its_wrong_side_refuse_it() {
    let twisted = |z: f64| (100.0, 0.1, 200.0, [[0.0, -z], [0.0, z]]);
    for (l, g, width, loose) in [
        (140.0, 0.12, 20.0, [[0.0, -0.001]; 2]),
        twisted(0.007),
        twisted(-0.007),
    ] {
        let profile = hairpin(l, g, 10.0, 1.0);
        let part = loosened(&profile, width, &[[0.0; 2]; 2], loose, 1e-3);
        let (open, _) = part.solid_mass_open_ok(0).expect("a volume");
        let off = open / (profile_area(&profile) * width) - 1.0;
        assert!(off < -0.02, "{l} × {g} loose by {loose:?}: {off:.3e} off");
        assert!(part.solid_mass(0).is_none() && part.volume_centroid().is_none());
    }
}

/// A thin foil whose edges leave its skin at one corner, 0.01 mm to the side, and the mouth's
/// plane with them: its strips are worth 1.1% of the volume, and right.
#[test]
fn a_foil_with_a_loose_corner_is_published() {
    let mut check = Check::default();
    let end = [-1.0, 0.075];
    let skin = arc(&[[0.0, 0.0], [40.0, -0.3], [40.0, 0.375], end], 1.0);
    let foil = [skin, arc(&[end, [0.0; 2]], 1.0)];
    for z in [0.01, -0.01] {
        let part = loosened(&foil, 200.0, &[[0.0; 2]; 2], [[0.0, z]; 2], 1e-7);
        // The plane cuts a triangle off the profile, or adds one.
        let area = profile_area(&foil) - 0.5 * z;
        let volume = part.solid_mass(0).map_or(f64::NAN, |m| m.0);
        check.relative(&format!("{z}"), volume, area * 200.0, 1e-6);
        let volume = part.volume_centroid().map_or(f64::NAN, |c| c.0);
        check.relative(&format!("{z}, centroid"), volume, area * 200.0, 1e-6);
    }
}

/// Thin foils with a round trailing edge, their edges' corner 0.005 mm off the skin's: the same at
/// both ends, where what is open cancels, and only at one, or by less at the other, where it does
/// not. The foot stops at the skin's corner between two points of the face's walk, and the walk is
/// not the same at both ends: the strips closed the first foil to 6e-11 of its area, not to 1e-11,
/// and it was refused.
#[test]
fn a_foil_with_a_loose_corner_on_a_round_edge_is_published() {
    let mut check = Check::default();
    for g in [0.1, 0.2, 1.0] {
        let end = [-1.0, g];
        let skin = [[0.0, 0.0], [40.0, -1.2], [40.0, 1.2 + g], end];
        let k = g / 1.5 / 1f64.hypot(g);
        let round = [end, [-1.0 - k * g, g - k], [-k * g, -k], [0.0; 2]];
        let foil = [arc(&skin, 1.0), arc(&round, 1.0)];
        let area = profile_area(&foil);
        for loose in [[0.005; 2], [0.005, 0.0], [0.005, 0.003]] {
            let what = format!("{g} thick, {loose:?} loose");
            let loose = loose.map(|z| [0.0, z]);
            let part = loosened(&foil, 100.0, &[[0.0; 2]; 2], loose, 1e-7);
            let volume = part.solid_mass(0).map_or(f64::NAN, |m| m.0);
            check.relative(&what, volume, area * 100.0, 1e-6);
            let volume = part.volume_centroid().map_or(f64::NAN, |c| c.0);
            check.relative(&what, volume, area * 100.0, 1e-6);
        }
    }
}

/// Two parabolic skins, 5 by 300, whose edges meet 0.01 mm short of the skins' corner. Their feet stop
/// there next to a cut of the walk, where neither a part of the strip nor its halves have a point: an
/// exact sum that is not cut down to that place settles on a wrong value, and the solid was refused.
#[test]
fn a_lens_whose_feet_stop_beside_a_cut_is_published() {
    let mut check = Check::default();
    let half = |z: f64, x: [f64; 2]| arc(&[[x[0], 0.0], [2.5, z], [x[1], 0.0]], 1.0);
    let lens = [half(-0.5, [0.0, 5.0]), half(0.5, [5.0, 0.0])];
    // The edges are the arcs themselves, with no knots of their own.
    let loose = [[-0.01, 0.0]; 2];
    let part = built(&lens, 300.0, &[[0.0; 2]; 2], loose, &[], None, 1e-7);
    let volume = part.solid_mass(0).map_or(f64::NAN, |m| m.0);
    check.relative("volume", volume, 500.0, 1e-6);
    let (volume, centre) = part.volume_centroid().unwrap_or((f64::NAN, [f64::NAN; 3]));
    check.relative("centroid's", volume, 500.0, 1e-6);
    assert!(geom::dist(centre, [2.5, 150.0, 0.0]) < 1e-3, "{centre:?}");
}

/// The foil with a round edge turned about z almost all the way round, 6 mm from the axis, its skins'
/// seam opposite the slit. The edges' corner is 0.005 mm off the skins' alike at both sides of the slit,
/// so what is open cancels. At the far side the walk has counted the angle on past the seam: a foot
/// sought from there, and not from the same place within the surface's range, was found on the other
/// leg, and the ring was refused.
#[test]
fn a_slit_ring_with_its_seam_across_is_published() {
    let mut check = Check::default();
    let (r, k) = (6.0, 0.2 / 1.5 / 1f64.hypot(0.2));
    let (a, b) = ([r, 0.0], [r - 1.0, 0.2]);
    let skin = vec![a, [r + 40.0, -1.2], [r + 40.0, 1.4], b];
    let back = vec![b, [b[0] - 0.2 * k, b[1] - k], [r - 0.2 * k, -k], a];
    let round = std::f64::consts::TAU - 2e-7;
    let turned = |[x, z]: [f64; 2], u: f64| [x * u.cos(), x * u.sin(), z];
    let mut s = Step::default();
    let knots = [(4, 0.0), (4, 1.0)];
    let curve = |s: &mut Step, poles: &[[f64; 2]], u: f64| {
        let poles: Vec<_> = poles.iter().map(|&p| turned(p, u)).collect();
        s.spline(3, &poles, &[1.0; 4], &knots)
    };
    let corners = [[r, 0.005], b];
    let ends = [0.0, round].map(|u| {
        let [p, q] = corners.map(|c| s.vertex(turned(c, u)));
        let mut lifted = [skin.clone(), back.clone()];
        (lifted[0][0], lifted[1][3]) = (corners[0], corners[0]);
        let [out, home] = lifted.map(|poles| curve(&mut s, &poles, u));
        let edges = [s.edge(&p, &q, &out), s.edge(&q, &p, &home)];
        ([p, q], edges)
    });
    let rails = [0, 1].map(|i| {
        let [x, z] = corners[i];
        let frame = s.frame([0.0, 0.0, z], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
        let circle = s.add(format!("CIRCLE('',{frame},{x:?})"));
        s.edge(&ends[0].0[i], &ends[1].0[i], &circle)
    });
    let (origin, axis) = (s.point([0.0; 3]), s.direction([0.0, 0.0, 1.0]));
    let axis = s.add(format!("AXIS1_PLACEMENT('',{origin},{axis})"));
    let mut faces: Vec<_> = [&skin, &back]
        .into_iter()
        .enumerate()
        .map(|(i, poles)| {
            let swept = curve(&mut s, poles, 0.5 * round);
            let skin = s.add(format!("SURFACE_OF_REVOLUTION('',{swept},{axis})"));
            let uses = [
                (rails[i].as_str(), true),
                (ends[1].1[i].as_str(), true),
                (rails[1 - i].as_str(), false),
                (ends[0].1[i].as_str(), false),
            ];
            s.face(&skin, &[&uses], true)
        })
        .collect();
    let [near, far] = [&ends[0].1, &ends[1].1];
    let plane = s.plane([0.0; 3], [0.0, -1.0, 0.0], [1.0, 0.0, 0.0]);
    faces.push(s.face(&plane, &[&[(&near[0], true), (&near[1], true)]], true));
    let (sin, cos) = round.sin_cos();
    let plane = s.plane([0.0; 3], [-sin, cos, 0.0], [cos, sin, 0.0]);
    faces.push(s.face(&plane, &[&[(&far[1], false), (&far[0], false)]], true));
    let part = s.solid(&faces, 1e-5);
    // Pappus: ½∮ x² dz over the profile, times the angle.
    let half = |poles: &[[f64; 2]]| {
        let at = |t: f64| {
            let [a, b, c, d] = [0, 1, 2, 3].map(|i| [poles[i][0], poles[i][1], 0.0]);
            let (p, q, r) = (mix(a, b, t), mix(b, c, t), mix(c, d, t));
            mix(mix(p, q, t), mix(q, r, t), t)
        };
        let step = |i: usize| (at(i as f64 / 2e4), at((i + 1) as f64 / 2e4));
        let squares = |a: P, b: P| (a[0] * a[0] + a[0] * b[0] + b[0] * b[0]) / 3.0;
        let ring = |(a, b): (P, P)| 0.5 * squares(a, b) * (b[1] - a[1]);
        (0..20_000).map(|i| ring(step(i))).sum::<f64>()
    };
    let exact = round * (half(&skin) + half(&back));
    let volume = part.solid_mass(0).map_or(f64::NAN, |m| m.0);
    check.relative("slit ring", volume, exact, 1e-6);
}

/// A foil that only the exact sums close, turned and up to 10 m away: the same volume and centre in the
/// part, to what the first sums are right to. They can close it elsewhere, for the walk is cut otherwise.
#[test]
fn exact_strips_go_with_the_part() {
    let end = [-1.0, 0.1];
    let skin = [[0.0, 0.0], [40.0, -1.2], [40.0, 1.3], end];
    let k = 0.1 / 1.5 / 1f64.hypot(0.1);
    let round = [end, [-1.0 - 0.1 * k, 0.1 - k], [-0.1 * k, -k], [0.0; 2]];
    let foil = [arc(&skin, 1.0), arc(&round, 1.0)];
    let at = |place: Option<Placement>| {
        let loose = [[0.0, 0.005]; 2];
        built(&foil, 100.0, &[[0.0; 2]; 2], loose, &[1.0], place, 1e-7)
    };
    let (volume, centre) = at(None).volume_centroid().expect("closed by exact sums");
    let (s, c) = 0.7f64.sin_cos();
    let (t, d) = 0.4f64.sin_cos();
    for far in [0.0, 1e3, 1e4] {
        let place: Placement = [
            [c, -s * d, s * t, far],
            [s, c * d, -c * t, -0.3 * far],
            [0.0, t, d, 0.2 * far],
        ];
        let (v, p) = at(Some(place)).volume_centroid().expect("the same, moved");
        assert!((v / volume - 1.0).abs() < 1e-7, "{far}: {v} {volume}");
        let want = place.map(|[a, b, c, o]| geom::dot([a, b, c], centre) + o);
        assert!(geom::dist(p, want) < 1e-6, "{far}: {p:?} {want:?}");
    }
}

/// A blade closed over its edges, not its skin's sides: the skin, 300 by 0.02, runs a millimetre
/// past both caps, and one of its edges sags by up to 0.4 µm in the skin.
fn overhung_blade() -> Part {
    let mut s = Step::default();
    let (g, w) = (0.021_473_411_428_357_778, 0.4);
    let profile = [
        [0.0; 3],
        [300.0, 0.0, 0.005_136_901_291_835_974],
        [0.0, 0.0, g],
    ];
    // The same conic with a knot at 0.3.
    let weights = [1.0, w, w * w];
    let weighed: Vec<_> = (0..3)
        .map(|i| geom::scale(profile[i], weights[i]))
        .collect();
    let cut = |i: usize, t: f64| {
        let w = (1.0 - t) * weights[i] + t * weights[i + 1];
        (geom::scale(mix(weighed[i], weighed[i + 1], t), 1.0 / w), w)
    };
    let ((a, wa), (b, wb)) = (cut(0, 0.3), cut(1, 0.3));
    let skin = s.swept(
        2,
        &[profile[0], a, b, profile[2]],
        &[1.0, wa, wb, w * w],
        &[(3, 0.0), (1, 0.3), (3, 1.0)],
        [0.0, 22.0, 0.0],
    );
    let sides = [1.0, 21.0];
    let corners = sides.map(|y| [[0.0, y, 0.0], [0.0, y, g]]);
    let vertices = corners.map(|c| c.map(|p| s.vertex(p)));
    let rims: Vec<_> = (0..2)
        .map(|side| {
            let sag = [0.001, 0.0][side];
            let bend = [300.0, sides[side] - sag, profile[1][2]];
            let points = [corners[side][0], bend, corners[side][1]];
            let curve = s.spline(2, &points, &weights, &[(3, 0.0), (3, 1.0)]);
            s.edge(&vertices[side][0], &vertices[side][1], &curve)
        })
        .collect();
    let mut straight = |(i, j): (usize, usize), (k, l): (usize, usize)| {
        let line = s.line(corners[i][j], corners[k][l]);
        s.edge(&vertices[i][j], &vertices[k][l], &line)
    };
    let along = [0, 1].map(|j| straight((0, j), (1, j)));
    let up = [0, 1].map(|i| straight((i, 0), (i, 1)));
    let (x, y) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
    let planes = [
        s.plane(corners[0][0], [-1.0, 0.0, 0.0], y),
        s.plane(corners[0][0], [0.0, -1.0, 0.0], x),
        s.plane(corners[1][0], y, x),
    ];
    let faces = [
        s.face(
            &skin,
            &[&[
                (&along[0], true),
                (&rims[1], true),
                (&along[1], false),
                (&rims[0], false),
            ]],
            false,
        ),
        s.face(
            &planes[0],
            &[&[
                (&along[0], false),
                (&up[0], true),
                (&along[1], true),
                (&up[1], false),
            ]],
            true,
        ),
        s.face(&planes[1], &[&[(&rims[0], true), (&up[0], false)]], true),
        s.face(&planes[2], &[&[(&rims[1], false), (&up[1], true)]], true),
    ];
    s.solid(&faces, 1e-7)
}

type Question = (&'static str, fn(&Part) -> Vec<Option<Vec<f64>>>);

/// What a part is asked, each answer `None` where it is refused.
const QUESTIONS: [Question; 8] = [
    ("face mass", |p| {
        let faces = 0..p.faces.len();
        faces.map(|f| p.face_mass(f).map(|m| m.to_vec())).collect()
    }),
    ("face moments", |p| {
        let of = |f| {
            let m = p.face_moments(f)?;
            Some([&[m.area][..], &m.centroid, &m.area_vector].concat())
        };
        (0..p.faces.len()).map(of).collect()
    }),
    ("projected moments", |p| {
        let of = |f| {
            let (area, centre) = p.face_projected_moments(f, [0.6, 0.0, 0.8])?;
            Some([&[area][..], &centre].concat())
        };
        (0..p.faces.len()).map(of).collect()
    }),
    ("shell mass", |p| {
        vec![p.shell_mass(&p.solids[0].faces).map(|(v, a)| vec![v, a])]
    }),
    ("solid mass", |p| {
        vec![p.solid_mass(0).map(|(v, a)| vec![v, a])]
    }),
    ("volume centroid", |p| {
        let centre = p.volume_centroid();
        vec![centre.map(|(v, c)| [&[v][..], &c].concat())]
    }),
    ("inertia", |p| {
        let inertia = p.solid_inertia(0);
        vec![inertia.map(|i| [&[i.volume][..], &i.centroid].concat())]
    }),
    ("which way out", |p| {
        vec![Some(vec![f64::from(p.solid_looks_outward(0))])]
    }),
];

/// Moments walk a face's edges again, on other panels, and on a thin fold may find other feet. No
/// answer may depend on what was asked before it, and none may be wrong. The thin sheets are
/// answered in full.
#[test]
fn no_answer_depends_on_what_was_asked_first() {
    let mut check = Check::default();
    let still = [0.0; 2];
    let fold = double_fold(38.7, 0.418);
    let volume = profile_area(&fold) * 0.253;
    let far = [
        [1.0, 0.0, 0.0, 6780.0],
        [0.0, 1.0, 0.0, 7232.0],
        [0.0, 0.0, 1.0, 5424.0],
    ];
    let waves = |wave: &[f64]| {
        let off = [[0.02, 0.0], still, still, still];
        waved(&fold, 0.253, &off, wave, Some(far), 1e-7)
    };
    // Exact edges, 0.03 apart and a metre from the origin: another file's x00671. The centroid,
    // asked after the volume, came with half the volume, its centre 3 mm off.
    let sheet = hairpin(60.0, 0.03, 5.0, 1.0 / 3.0);
    let thin = profile_area(&sheet) * 20.0;
    let turned = |tilt: f64| {
        let ((s, c), (t, d)) = (0.5f64.sin_cos(), tilt.sin_cos());
        let at = [
            [c, -s * d, s * t, 1000.0],
            [s, c * d, -c * t, 500.0],
            [0.0, t, d, -700.0],
        ];
        waved(&sheet, 20.0, &[still; 2], &[1.0], Some(at), 1e-6)
    };
    for (name, build, volume) in [
        (
            "long waves",
            &(|| waves(&[1.0, 1.0, -1.0, -1.0])) as &dyn Fn() -> Part,
            Some(volume),
        ),
        (
            "uneven waves",
            &|| waves(&[0.6, -1.0, 0.3, 0.9, -0.5]),
            Some(volume),
        ),
        ("overhung blade", &overhung_blade, None),
        ("thin sheet", &|| turned(0.9), Some(thin)),
        ("thin sheet tilted", &|| turned(1.9), Some(thin)),
    ] {
        let alike = |a: &Option<Vec<f64>>, b: &Option<Vec<f64>>| match (a, b) {
            (Some(a), Some(b)) => {
                let near = |(a, b): (&f64, &f64)| (a - b).abs() <= 1e-9 * a.abs().max(1.0);
                a.iter().zip(b).all(near)
            }
            (None, None) => true,
            _ => false,
        };
        let alone = QUESTIONS.map(|(_, ask)| ask(&build()));
        for (first, ask) in QUESTIONS {
            let part = build();
            ask(&part);
            for round in ["once", "again"] {
                for ((question, ask), want) in QUESTIONS.iter().zip(&alone) {
                    let got = ask(&part);
                    if !got.iter().zip(want).all(|(a, b)| alike(a, b)) {
                        check.0.push(format!(
                            "{name}: {question} {round} after {first}: {got:?}, not {want:?}"
                        ));
                    }
                }
            }
        }
        for (k, (question, _)) in QUESTIONS.iter().enumerate().skip(3).take(4) {
            if let (Some(volume), Some(got)) = (volume, &alone[k][0]) {
                check.relative(&format!("{name}: {question}"), got[0], volume, 1e-6);
            }
            if name.starts_with("thin") {
                assert!(alone[k][0].is_some(), "{name}: {question}");
            }
        }
    }
}

/// A second walk that does not find what the mass was measured on takes the moments with it, and
/// what is made of them, but neither the area nor the volume. The projected moments are compared
/// by their area alone: they may be withheld too, or are exact.
///
/// Only as it is written: this skin's own area depends on where it stands, 6000.0751 here and
/// 6000.0001 moved by (3, −2, 5), and so does what is refused.
#[test]
fn moments_alone_may_be_withheld() {
    // Along (0.6, 0, 0.8) the legs' projections cancel but for the mouth's. Over the profile
    // ∫ x dz = 100g, ∫ z dx = −100g and ∫ x dx = 0, so the centre lies far beside the blade.
    let g = 0.021_473_411_428_357_778;
    let area = 20.0 * 0.6 * g;
    let centre = [100.0, 11.0, 400.0 / 3.0 + 0.5 * g];
    for (first, ask) in QUESTIONS {
        let part = overhung_blade();
        ask(&part);
        assert!(part.face_mass(0).is_some(), "{first}");
        assert!(part.shell_mass(&part.solids[0].faces).is_some(), "{first}");
        assert!(part.solid_mass(0).is_some(), "{first}");
        assert!(part.solid_looks_outward(0), "{first}");
        assert!(part.face_moments(0).is_none(), "{first}");
        assert_eq!(part.volume_centroid(), None, "{first}");
        assert!(part.solid_inertia(0).is_none(), "{first}");
        if let Some((got, at)) = part.face_projected_moments(0, [0.6, 0.0, 0.8]) {
            // One edge sags by up to 0.4 µm.
            assert!((got - area).abs() <= 1e-6 * area, "{first}: {got}");
            assert!(geom::dist(at, centre) <= 1e-4, "{first}: {at:?}");
        }
    }
}

/// The edges' corner lies 0.0001 mm off the skin's, at both ends of a blade 0.2 mm thick. The walk
/// closes the shell from the second leg, and 0.6% of the volume is lost.
/// By the nearest points they are worth next to nothing.
#[test]
fn a_blade_closed_from_its_second_leg_is_right_or_refused() {
    let mut check = Check::default();
    for (l, z) in [(140.0, -1e-4), (140.0, 1e-4), (100.0, -1e-4)] {
        let profile = hairpin(l, 0.2, 10.0, 1.0);
        let part = loosened(&profile, 200.0, &[[0.0; 2]; 2], [[0.0, z]; 2], 1e-7);
        // The mouth's plane goes with the corner, and adds a triangle 10 high.
        let volume = (profile_area(&profile) + 5.0 * z) * 200.0;
        let mass = part.solid_mass(0).map(|m| m.0);
        let centroid = part.volume_centroid().map(|c| c.0);
        for published in [mass, centroid].into_iter().flatten() {
            check.relative(&format!("{l} loose by {z}"), published, volume, 1e-4);
        }
    }
}

/// The edges of a small blade leave its corner, 0.005 mm to the side. Its strips hold what those
/// from the nearest points would. The face does not: 5.3e-4 of the volume is missing.
#[test]
fn a_blade_whose_face_alone_is_wrong_is_right_or_refused() {
    let (l, g, short) = (15.54173245427132, 0.1464103259696916, 0.6616009265404552);
    let [x, z] = [0.0036191487282856705, -0.0032201165440304005];
    let width = 2.1543438395182553;
    let profile = hairpin(l, g, short, 3.0);
    let part = loosened(&profile, width, &[[0.0; 2]; 2], [[x, z]; 2], 1e-7);
    // The mouth's plane goes with the corner, and takes a triangle off.
    let volume = (profile_area(&profile) + 0.5 * (short * z - g * x)) * width;
    let (inside, _) = part.solid_mass_open_ok(0).expect("a volume");
    println!("{:.3e} off", inside / volume - 1.0);
    let mut check = Check::default();
    let mass = part.solid_mass(0).map(|m| m.0);
    let centroid = part.volume_centroid().map(|c| c.0);
    for published in [mass, centroid].into_iter().flatten() {
        check.relative("small blade", published, volume, 1e-4);
    }
}

/// A bent sheet 0.02 mm thick, 1.6 m from the origin, one end's edges 0.009 mm off its face. There the
/// walk of that end is cut into hundreds of panels by its feet's round-off: started from them, the
/// exact sum ran out of parts, and the volume was 7e-5 off.
#[test]
fn exact_strips_do_not_start_from_the_panels_of_the_walk() {
    let mut check = Check::default();
    let (length, thick) = (20.0, 0.02);
    let skin = |z: f64, x: [f64; 2]| arc(&[[x[0], z], [0.5 * length, z + 2.0], [x[1], z]], 1.0);
    let end = |x: f64, z: [f64; 2]| arc(&[[x, z[0]], [x, 0.5 * thick], [x, z[1]]], 1.0);
    let bow = [
        skin(0.0, [0.0, length]),
        end(length, [0.0, thick]),
        skin(thick, [length, 0.0]),
        end(0.0, [thick, 0.0]),
    ];
    let off = [[0.0; 2], [0.0; 2], [0.0; 2], [0.0127; 2]];
    for far in [0.0, 1.0] {
        let place: Placement = [
            [1.0, 0.0, 0.0, 1300.0 * far],
            [0.0, 1.0, 0.0, -910.0 * far],
            [0.0, 0.0, 1.0, 390.0 * far],
        ];
        let part = built(&bow, 5.0, &off, [[0.0; 2]; 2], &[], Some(place), 1e-7);
        let volume = part.solid_mass(0).map_or(f64::NAN, |m| m.0);
        check.relative(&format!("{far}"), volume, 2.0, 1e-7);
    }
}
