//! #788. STEP offsets, including two representations of the same trough.
use haecceity::geom::{Surface, SurfaceType};
use haecceity::step::read_step;

const SHRUNK: &str = include_str!("fixtures/offset/elliptic-cylinder-shrunk.step");
const TROUGH: &str = include_str!("fixtures/offset/parabolic-trough.step");

fn close(got: f64, want: f64) {
    assert!((got - want).abs() <= 1e-9 * want.abs(), "{got} vs {want}");
}

fn check(file: &str, volume: f64, area: f64) -> haecceity::Part {
    let part = read_step(file.as_bytes()).unwrap();
    let (v, a) = part.solid_mass(0).expect("regular offset must have mass");
    close(v, volume);
    close(a, area);
    part
}

// These files' 3D edge curves miss the offset by more than the reader's
// precision allows. Require the exact parallel face and refuse the open shell.
fn check_gap(file: &str, i: usize, face_area: f64) {
    let part = read_step(file.as_bytes()).unwrap();
    assert!(part.unresolved_faces().is_empty());
    assert_eq!(part.faces[i].surface.kind(), SurfaceType::Freeform);
    assert!(matches!(part.faces[i].surface, Surface::Offset(_)));
    close(part.face_mass(i).unwrap()[0], face_area);
    assert!(part.solid_mass(0).is_none());
    assert!(part.solid_inertia(0).is_none());
}

#[test]
fn elliptic_cylinder_grown() {
    // Height times (ellipse perimeter + 2πd).
    check_gap(
        include_str!("fixtures/offset/elliptic-cylinder-grown.step"),
        1,
        10. * (25.526_998_863_398_1 + std::f64::consts::TAU),
    );
}

#[test]
fn elliptic_cylinder_shrunk() {
    let part = check(SHRUNK, 197.907_868_752_308_5, 203.427_475_637_825_46);
    let inertia = part.solid_inertia(0).unwrap();
    close(inertia.centroid[2], 5.);
    close(inertia.volume, 197.907_868_752_308_5);
}

#[test]
fn shrunk_face_mass_uses_parallel_curve() {
    let part = read_step(SHRUNK.as_bytes()).unwrap();
    assert!(matches!(part.faces[1].surface, Surface::Offset(_)));
    // Face 1 is the offset wall. Its height is 8 and shrinking the
    // ellipse by 1 reduces its perimeter by the total turning angle, 2π.
    let [area, _] = part.face_mass(1).expect("regular offset wall");
    close(area, 8. * (25.526_998_863_398_1 - std::f64::consts::TAU));
}

#[test]
fn slanted_trim_reaches_above_the_seam() {
    // Shear the top rim onto z = 9 + y. Use the 3D spline directly,
    // dropping the old horizontal pcurves. The seam stays at y = 0.
    let mut file = SHRUNK.replace("#22,#22,#24", "#22,#22,#25");
    for (from, to) in [
        ("#24 =", "#25 ="),
        ("#217 =", "#218 ="),
        ("#223 =", "#418 ="),
        ("#427 =", "#1252 ="),
    ] {
        file.replace_range(file.find(from).unwrap()..file.find(to).unwrap(), "");
    }
    file = file.replace(
        "#221 = DIRECTION('',(0.,0.,1.))",
        "#221 = DIRECTION('',(0.,-1.,1.))",
    );
    let rim = file.find("#26 =").unwrap()..file.find("#218 =").unwrap();
    let mut tilted = String::new();
    for line in file[rim.clone()].lines() {
        let xy = line.strip_suffix(",9.));").unwrap();
        let y: f64 = xy.rsplit_once(',').unwrap().1.parse().unwrap();
        tilted.push_str(&format!("{xy},{:?}));\n", 9. + y));
    }
    file.replace_range(rim, &tilted);
    let part = read_step(file.as_bytes()).unwrap();
    assert!(matches!(part.faces[1].surface, Surface::Offset(_)));
    // By reflection the y term in ∮(8 + y) ds cancels.
    let exact = 8. * (25.526_998_863_398_1 - std::f64::consts::TAU);
    close(part.face_mass(1).expect("slanted wall")[0], exact);
    let moments = part.face_moments(1).unwrap();
    close(moments.area, exact);
    // Each vertical generator is centred at z = 5 + y/2.
    close(moments.centroid[2], 5. + 0.5 * moments.centroid[1]);
}

#[test]
fn flat_elliptic_cylinder_grown() {
    check_gap(
        include_str!("fixtures/offset/flat-elliptic-cylinder-grown.step"),
        1,
        10. * (42.020_089_079_378 + std::f64::consts::TAU),
    );
}

#[test]
fn parabolic_trough() {
    check(TROUGH, 83.969_504_341_731_04, 204.732_909_551_808_3);
}

#[test]
fn kentron_parabolic_trough() {
    // Parabola arc length less its total turning angle times d.
    check_gap(
        include_str!("fixtures/offset/kentron-parabolic-trough.step"),
        1,
        10. * (4. * (2_f64.sqrt() + 1_f64.asinh()) - std::f64::consts::FRAC_PI_2),
    );
}

#[test]
fn degenerate_basis_normal() {
    // Collapse the initial u tangent across the entire end of the basis.
    let collapsed = TROUGH.replace("(#181,#182)", "(#179,#180)");
    for (file, regular) in [(TROUGH, true), (collapsed.as_str(), false)] {
        let part = read_step(file.as_bytes()).unwrap();
        assert_eq!(part.unresolved_faces().is_empty(), regular);
        assert_eq!(part.solid_mass(0).is_some(), regular);
    }
}

#[test]
fn rounded_floor() {
    check(
        include_str!("fixtures/offset/l-tray-with-a-rounded-floor.step"),
        9_191.538_755_721_554,
        9_561.597_745_124_458,
    );
}

#[test]
fn shrink_refuses_at_and_past_minimum_radius() {
    // The same basis must resolve below b²/a. Reject the surface itself at
    // the cusp and beyond, independently of the unchanged trimming edges.
    for (distance, regular) in [("1.", true), ("1.8", false), ("2.", false)] {
        let file = SHRUNK.replace(
            "OFFSET_SURFACE('',#419,1.,",
            &format!("OFFSET_SURFACE('',#419,{distance},"),
        );
        let part = read_step(file.as_bytes()).unwrap();
        assert_eq!(
            part.unresolved_faces().is_empty(),
            regular,
            "d = {distance}"
        );
        assert_eq!(part.solid_mass(0).is_some(), regular, "d = {distance}");
    }
}
