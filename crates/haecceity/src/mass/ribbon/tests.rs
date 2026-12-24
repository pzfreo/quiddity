use super::super::shapes::*;
use super::*;
use crate::brep::{Edge, Face, RawCurve2d, Solid, TrimCarrier};
use crate::geom::Frame;
use crate::nurbs::{NurbsCurve, NurbsSurface};
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};

impl Shell {
    /// Round `z = height` at `radius`, from angle `a` to `b`.
    fn round(&mut self, radius: f64, height: f64, a: f64, b: f64) -> usize {
        let frame = upright([0., 0., height]);
        self.edge(Curve::Circle { frame, radius }, a, b)
    }
}

/// Clockwise about a patch whose sides are `[low, right, high, left]`.
fn hole([low, right, high, left]: [usize; 4]) -> Uses {
    vec![(left, true), (high, true), (right, false), (low, false)]
}

/// How [`cylinder`] departs from a plain one.
#[derive(Clone, Copy, Default)]
struct Fault<'a> {
    /// The bottom and top cap planes are this far beyond their rims.
    caps: [f64; 2],
    /// The bottom rim is this much wider than the side.
    flare: f64,
    /// (angle, size, times): squares cut from the side as many times as given, and covered by
    /// nothing. Cut twice, a square's edges are used twice, by one face, as a seam's are.
    windows: &'a [(f64, f64, usize)],
}

/// A cylinder of radius 5 and height 10 times `k`.
fn cylinder(k: f64, fault: Fault) -> Part {
    let (r, h) = (5. * k, 10. * k);
    let mut s = Shell::default();
    let low = s.round(r + fault.flare, 0., 0., TAU);
    let high = s.round(r, h, 0., TAU);
    let line = |x: f64, a: f64| Curve::Line {
        origin: [r * a.cos(), r * a.sin(), x],
        dir: [0., 0., 1.],
    };
    let seam = s.edge(line(0., 0.), 0., h);
    let side = [(low, true), (seam, true), (high, false), (seam, false)];
    let mut loops = vec![side.to_vec()];
    for &(angle, size, times) in fault.windows {
        let (a, b, z) = (angle, angle + size / 5., 0.4 * h);
        let w = [
            s.round(r, z, a, b),
            s.edge(line(z, b), 0., size * k),
            s.round(r, z + size * k, a, b),
            s.edge(line(z, a), 0., size * k),
        ];
        loops.extend(vec![hole(w); times]);
    }
    let frame = upright([0.; 3]);
    s.face(Surface::Cylinder { frame, radius: r }, loops);
    let frame = upright([0., 0., h + fault.caps[1]]);
    s.face(Surface::Plane { frame }, vec![vec![(high, true)]]);
    let down = [0., 0., -fault.caps[0]];
    let frame = Frame::new(down, [1., 0., 0.], [0., -1., 0.], [0., 0., -1.]);
    s.face(Surface::Plane { frame }, vec![vec![(low, false)]]);
    s.build()
}

/// [`cylinder`]'s volume and area at `k = 1`.
const VOLUME: f64 = 250. * PI;
const AREA: f64 = 150. * PI;

/// The side of a window that alone leaves a shell of `area` open by `share` of it.
fn window(share: f64, area: f64) -> f64 {
    (share * area).sqrt()
}

/// A torus split at its top and bottom circles: neither half's area vector shows which way
/// its loops were taken. A window is cut twice from the outer half.
fn torus(size: f64) -> Part {
    let (major, minor) = (10., 3.);
    let mut s = Shell::default();
    let across = |u: f64| Curve::Circle {
        frame: Frame::new(
            [major * u.cos(), major * u.sin(), 0.],
            [u.cos(), u.sin(), 0.],
            [0., 0., 1.],
            [u.sin(), -u.cos(), 0.],
        ),
        radius: minor,
    };
    let low = s.round(major, -minor, 0., TAU);
    let high = s.round(major, minor, 0., TAU);
    let outer = s.edge(across(0.), -FRAC_PI_2, FRAC_PI_2);
    let inner = s.edge(across(0.), FRAC_PI_2, 3. * FRAC_PI_2);
    let front = [(low, true), (outer, true), (high, false), (outer, false)];
    let mut loops = vec![front.to_vec()];
    if size > 0. {
        let (a, b, v) = (2., 2. + size / (major + minor), size / minor);
        let w = [
            s.round(major + minor, 0., a, b),
            s.edge(across(b), 0., v),
            s.round(major + minor * v.cos(), minor * v.sin(), a, b),
            s.edge(across(a), 0., v),
        ];
        loops.extend(vec![hole(w); 2]);
    }
    let surface = Surface::Torus {
        frame: upright([0.; 3]),
        major,
        minor,
    };
    s.face(surface.clone(), loops);
    let back = vec![(high, true), (inner, true), (low, false), (inner, false)];
    s.face(surface, vec![back]);
    s.build()
}

/// The face's area vector, out of the solid as its sense says.
fn outward(part: &Part, face: usize) -> V3 {
    let [_, _, x, y, z] = part.net_face_terms(face).unwrap();
    let sense = if part.faces[face].reversed { -1. } else { 1. };
    [x, y, z].map(|c| sense * c)
}

/// The area of a [`skin`] of width 1.
fn skin_area(length: f64, gap: f64) -> f64 {
    let a = 2. * length;
    (a * a.hypot(gap) + gap * gap * (a / gap).asinh()) / (2. * a)
}

/// A block 60 x 20 x 20 with a slot 50 deep, `gap` wide at its mouth and running to nothing.
/// The slot's one face starts its loop at edge `start`.
fn slotted(gap: f64, start: usize) -> Part {
    let (l, x, w, h) = (100., 60., 20., 20.);
    let base = 0.5 * (h - gap);
    let mut s = Shell::default();
    let [near, far] = [0., w].map(|y| s.edge(spline(2, fold([l, 0.], gap, base, y)), 0., 1.));
    let [a, b] = [0., w].map(|y| [[0., y, base], [0., y, base + gap]]);
    let p = |x: f64, y: f64, z: f64| [x, y, z];
    s.polygon(
        &[p(0., 0., 0.), p(0., w, 0.), p(x, w, 0.), p(x, 0., 0.)],
        0.,
    );
    s.polygon(&[p(0., 0., h), p(x, 0., h), p(x, w, h), p(0., w, h)], 0.);
    s.polygon(&[p(x, 0., 0.), p(x, w, 0.), p(x, w, h), p(x, 0., h)], 0.);
    s.polygon(&[p(0., 0., 0.), a[0], b[0], p(0., w, 0.)], 0.);
    s.polygon(&[a[1], p(0., 0., h), p(0., w, h), b[1]], 0.);
    let front = [p(0., 0., 0.), p(x, 0., 0.), p(x, 0., h), p(0., 0., h)];
    let mut uses: Uses = (0..3).map(|i| s.line(front[i], front[i + 1], 0.)).collect();
    uses.extend([s.line(front[3], a[1], 0.), (near, false)]);
    uses.push(s.line(a[0], front[0], 0.));
    s.flat([front[0], front[1], front[3]], uses);
    let back = [p(x, w, 0.), p(0., w, 0.), p(0., w, h), p(x, w, h)];
    let mut uses = vec![s.line(back[0], back[1], 0.), s.line(back[1], b[0], 0.)];
    uses.extend([(far, true), s.line(b[1], back[2], 0.)]);
    uses.extend([s.line(back[2], back[3], 0.), s.line(back[3], back[0], 0.)]);
    s.flat([back[0], back[1], back[3]], uses);
    let mut uses = vec![(near, true), s.line(a[1], b[1], 0.), (far, false)];
    uses.push(s.line(b[0], a[0], 0.));
    uses.rotate_left(start);
    s.face(skin([l, 0.], gap, base, [0., w]), vec![uses]);
    s.closed()
}

/// A blade 50 long and `width` wide between the legs of one folded face, `gap` apart at its
/// open end. One long edge strays 0.03 from the fold towards the other leg, in the plane of the
/// blade's end, so it moves no volume.
fn blade(gap: f64, width: f64, start: usize) -> Part {
    let l = 100.;
    let mut s = Shell::default();
    // The fold as two quartics, one pole of the first lifted.
    let half = |q: [V3; 3]| {
        let mid = |a: V3, b: V3| geom::scale(geom::add(a, b), 0.5);
        let sum = geom::add(geom::add(q[0], q[2]), geom::scale(q[1], 4.));
        [
            q[0],
            mid(q[0], q[1]),
            geom::scale(sum, 1. / 6.),
            mid(q[1], q[2]),
            q[2],
        ]
    };
    let tip = [0.5 * l, 0., 0.5 * gap];
    let mut first = half([[0.; 3], [0.5 * l, 0., 0.25 * gap], tip]);
    first[2][2] += 0.03 / 0.375;
    let second = half([tip, [0.5 * l, 0., 0.75 * gap], [0., 0., gap]]);
    let knots = [vec![0.; 5], vec![0.5; 4], vec![1.; 5]].concat();
    let poles = [&first[..], &second[1..]].concat();
    let stray = NurbsCurve::new(4, poles, vec![1.; 9], knots).unwrap();
    let near = s.edge(Curve::Nurbs(stray), 0., 1.);
    let far = s.edge(spline(2, fold([l, 0.], gap, 0., width)), 0., 1.);
    let [a, b] = [0., width].map(|y| [[0., y, 0.], [0., y, gap]]);
    let mut uses = vec![s.line(a[0], b[0], 0.), (far, true)];
    uses.extend([s.line(b[1], a[1], 0.), (near, false)]);
    uses.rotate_left(start);
    s.face(skin([l, 0.], gap, 0., [width, 0.]), vec![uses]);
    s.polygon(&[a[0], a[1], b[1], b[0]], 0.);
    let uses = vec![(near, true), s.line(a[1], a[0], 0.)];
    s.flat([a[0], [1., 0., 0.], a[1]], uses);
    let uses = vec![(far, false), s.line(b[0], b[1], 0.)];
    s.flat([b[0], b[1], [1., width, 0.]], uses);
    s.closed()
}

fn all(part: &Part) -> Vec<usize> {
    (0..part.faces.len()).collect()
}

fn close(got: f64, want: f64, relative: f64) {
    assert!((got - want).abs() <= relative * want.abs(), "{got} {want}");
}

/// How the shell closes.
fn closing(part: &Part) -> Closing<'_> {
    part.closing(&all(part)).unwrap()
}

/// What the shell is left open by, and its strips' area if they close it, as shares of its area.
fn shares(part: &Part) -> (f64, Option<f64>) {
    let shell = closing(part);
    let extent: f64 = shell.strips.iter().map(|(_, s)| s.extent).sum();
    let strips = shell.closes.then_some(extent / shell.area);
    (shell.left / shell.area, strips)
}

/// Refused in public, and nowhere else.
fn refused(part: &Part) {
    assert_eq!(part.shell_mass(&all(part)), None);
    refused_solid(part);
    assert!(part.shell_mass_open_ok(&all(part)).is_some());
    assert!(part.solid_mass_open_ok(0).is_some());
    assert!(part.volume_centroid_for_frame().is_some());
}

fn refused_solid(part: &Part) {
    assert_eq!(part.solid_mass(0), None);
    assert_eq!(part.volume_centroid(), None);
    assert_eq!(part.solid_inertia(0), None);
    assert!(part.solid_volume_refused(0));
}

fn answered(part: &Part, volume: f64, relative: f64) {
    close(part.shell_mass(&all(part)).unwrap().0, volume, relative);
    close(part.solid_mass(0).unwrap().0, volume, relative);
    close(part.volume_centroid().unwrap().0, volume, relative);
    close(part.solid_inertia(0).unwrap().volume, volume, relative);
    assert!(!part.solid_volume_refused(0));
}

/// For parts another fix may cure: a right answer is as good as none.
fn right_or_refused(part: &Part, volume: f64, area: Option<f64>) {
    let mass = part.solid_mass(0);
    let centroid = part.volume_centroid().map(|c| c.0);
    let inertia = part.solid_inertia(0).map(|i| i.volume);
    let volumes = [mass.map(|m| m.0), centroid, inertia];
    assert!(volumes.iter().all(|v| v.is_some() == mass.is_some()));
    for got in volumes.into_iter().flatten() {
        close(got, volume, 1e-6);
    }
    if let (Some((_, got)), Some(area)) = (mass, area) {
        close(got, area, 1e-6);
    }
}

#[test]
fn an_open_shell_is_refused_on_every_path_without_strips() {
    answered(&cylinder(1., Fault::default()), VOLUME, 1e-9);
    answered(&torus(0.), 180. * PI * PI, 1e-9);
    let size = window(20. * OPEN_SHELL, AREA);
    let once = &[(3., size, 1)][..];
    let twice = &[(3., size, 2)][..];
    let cut = |caps: f64, windows| {
        let fault = Fault {
            caps: [caps; 2],
            windows,
            ..Default::default()
        };
        cylinder(1., fault)
    };
    for (path, part, strips) in [
        // The window's edges are used once.
        ("edge use", cut(0., once), 0),
        // Every edge is paired, and each copy is its edge.
        ("nothing to close", cut(0., twice), 0),
        // The rims' strips are real, but the shell stays open at the window.
        ("rejected", cut(1e-6, twice), 2),
        // Neither half shows a direction.
        (
            "undecided",
            torus(window(20. * OPEN_SHELL, 120. * PI * PI)),
            0,
        ),
    ] {
        let shell = closing(&part);
        assert!(!shell.closes, "{path}");
        assert_eq!(shell.strips.len(), strips, "{path}");
        assert!(shell.left > 10. * OPEN_SHELL * shell.area, "{path}");
        refused(&part);
        for face in all(&part) {
            assert!(part.face_mass(face).is_some(), "{path}");
            assert!(part.face_moments(face).is_some(), "{path}");
        }
    }
}

#[test]
fn the_openness_limit_is_free_of_scale_and_placement() {
    let (s, c) = 0.7f64.sin_cos();
    let far = [[c, -s, 0., 4e3], [0., 0., -1., -7e3], [s, c, 0., 2e3]];
    for k in [1e-2, 1., 1e2] {
        for (share, open) in [(0.9, false), (1.1, true)] {
            let share = share * OPEN_SHELL;
            let fault = Fault {
                windows: &[(3., window(0.5 * share, AREA), 2)],
                ..Default::default()
            };
            let part = cylinder(k, fault);
            let mut at = far;
            at.iter_mut().for_each(|row| row[3] *= k);
            for part in [part.transformed(&at).unwrap(), part] {
                close(shares(&part).0, share, 1e-2);
                if open {
                    refused(&part);
                } else {
                    answered(&part, VOLUME * k.powi(3), 10. * OPEN_SHELL);
                }
            }
        }
    }
}

/// The bottom rim's strip closes the gap to the side, but a window stays open.
fn flared(strips: f64, left: f64) -> Part {
    cylinder(
        1.,
        Fault {
            flare: strips * AREA / (10. * PI),
            windows: &[(3., window(0.5 * left, AREA), 2)],
            ..Default::default()
        },
    )
}

#[test]
fn applied_strips_may_not_leave_the_shell_open() {
    // They halve the opening and more, which is all that accepting them asks.
    let part = flared(20. * OPEN_SHELL, 5. * OPEN_SHELL);
    let (left, strips) = shares(&part);
    assert!(left > OPEN_SHELL && left < 0.5 * strips.unwrap());
    refused(&part);
}

/// What doubtful strips are worth of a [`flared`] cylinder's volume, by their share of its area and
/// what they leave of them. The rims lie at 0 and 10, about 5 from the axis.
fn worth(strips: f64, left: f64) -> f64 {
    let part = flared(1e-6, 1e-7);
    let centre = part.vertex_use_mean(&all(&part));
    let [x, y, _] = centre;
    let far = [0., 10.].map(|z| (5. + x.hypot(y)).hypot(z - centre[2]));
    strips * (centre[2] + left * far[0].max(far[1])) * AREA / (3. * VOLUME)
}

#[test]
fn applied_strips_that_leave_too_much_may_not_be_worth_much() {
    // Below one of the two limits, and above both. In the last two what the opening can move is a
    // sixth of what they are worth: without it the last would be published.
    for (left, share, refuse) in [
        (0.9, 1.5, false),
        (1.1, 0.9, false),
        (1.1, 1.1, true),
        (2.5, 0.9, false),
        (2.5, 1.1, true),
    ] {
        let left = left * LEFT_BY_STRIPS;
        let strips = share * REJECTED_STRIPS / worth(1., left);
        let part = flared(strips, left * strips);
        let (open, extent) = shares(&part);
        // The shell's own limits would let each through.
        assert!(open < OPEN_SHELL && extent.unwrap() < WIDE_STRIPS);
        close(open / extent.unwrap(), left, 1e-2);
        if refuse {
            refused(&part);
        } else {
            answered(&part, VOLUME, 10. * strips);
        }
    }
}

/// The wall between two shells holds little, and a cavity less than the solid it is in: doubtful
/// strips are held against that, not against what the shells hold.
#[test]
fn doubtful_strips_are_held_against_the_volume_that_is_published() {
    let left = 1.1 * LEFT_BY_STRIPS;
    let shell = |share: f64| {
        let strips = share * REJECTED_STRIPS / worth(1., left);
        flared(strips, left * strips)
    };
    // A hundredth off the outer cylinder all round leaves 2.97% of it.
    let wall = 1. - 0.99f64.powi(3);
    for (share, refuse) in [(0.9, false), (1.1, true)] {
        let lift = [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.05]];
        let mut void = cylinder(0.99, Fault::default()).transformed(&lift).unwrap();
        void.reverse_faces(&all(&void), true);
        let outer = shell(share * wall);
        answered(&outer, VOLUME, 1e-3);
        let hollow = with_void(outer, void);
        assert_eq!(hollow.solid_mass(0).is_none(), refuse, "{share}");
        assert_eq!(hollow.solid_volume_refused(0), refuse, "{share}");
        assert_eq!(hollow.volume_centroid().is_none(), refuse, "{share}");

        let mut void = shell(share);
        void.reverse_faces(&all(&void), true);
        let cavity: Vec<_> = (6..6 + void.faces.len()).collect();
        let part = with_void(polyhedron(&cube(50.), 0.), void);
        assert_eq!(part.shell_mass(&cavity).is_none(), refuse, "{share}");
        answered(&part, 1e6 - VOLUME, 1e-6);
    }
}

/// Two edges stop short of the corner they meet at, by less than a file may leave. No strip
/// closes that, and it is more than 3% of the strips there are, but it moves nothing.
#[test]
fn a_corner_left_open_keeps_its_volume() {
    let part = loose_tetrahedron(1e-7, 1e-5, 0.);
    let (left, strips) = shares(&part);
    assert!(left > LEFT_BY_STRIPS * strips.unwrap());
    answered(&part, 1., 1e-5);
}

/// The strip round a whole rim, between two parallel copies of it, has true area, but an area
/// vector of nearly zero. Measured by vectors, these strips would leave a third of themselves.
#[test]
fn a_whole_rims_strips_count_with_their_true_area() {
    let (flare, left, off) = (1.5e-7, 5e-8, 1e-3);
    let part = cylinder(
        1.,
        Fault {
            caps: [off; 2],
            flare: flare * AREA / (10. * PI),
            windows: &[(3., window(0.5 * left, AREA), 2)],
        },
    );
    let shell = closing(&part);
    assert!(shell.closes);
    let vectors: f64 = shell.strips.iter().map(|(_, s)| geom::norm(s.area)).sum();
    assert!(shell.left > 5. * LEFT_BY_STRIPS * vectors);
    // By their vectors these would be doubtful, and they are worth too much for that.
    assert!(2. * off * 10. * PI * 5. / 3. > REJECTED_STRIPS * VOLUME);
    answered(&part, VOLUME + 2. * off * 25. * PI, 1e-6);
}

/// The rims' strips would move the volume, but close nothing, so they are not applied. At one
/// cap out and the other in, they cancel, and must count all the same.
#[test]
fn rejected_strips_may_not_be_worth_much() {
    for (share, refuse) in [(0.9, false), (1.1, true)] {
        // Each strip's flux is 2 pi 5^2 times its width.
        let out = share * REJECTED_STRIPS * 3. * VOLUME / (100. * PI);
        for caps in [[out, out], [out, -out]] {
            let fault = Fault {
                caps,
                windows: &[(3., window(2e-9, AREA), 2)],
                ..Default::default()
            };
            let part = cylinder(1., fault);
            let shell = closing(&part);
            assert!(!shell.closes && shell.strips.len() == 2);
            assert!(shell.left < 1e-2 * OPEN_SHELL * shell.area);
            if refuse {
                refused(&part);
            } else {
                answered(&part, VOLUME, 10. * REJECTED_STRIPS);
            }
        }
    }
}

/// A face whose plane is off its edges is joined to them by strips that leave nothing open, but
/// they are as good a guess as any at where the solid ends.
#[test]
fn strips_may_not_be_wide() {
    let c = 20.;
    for (share, refuse) in [(0.9, false), (1.1, true)] {
        // The top's four strips, 2c long, against six sides of 4c^2.
        let off = share * WIDE_STRIPS * 3. * c;
        for off in [off, -off] {
            let part = shifted_top(c, off);
            let (left, strips) = shares(&part);
            assert!(left < 1e-12, "{left}");
            close(strips.unwrap(), share * WIDE_STRIPS, 1e-6);
            if refuse {
                refused(&part);
            } else {
                answered(&part, 4. * c * c * (2. * c + off), 1e-12);
            }
        }
    }
}

/// Known misses. Two windows facing opposite ways have area vectors that cancel, in one
/// connected shell, so the shell measures closed and keeps a volume that is wrong. (Cut once,
/// their edges are left with one face, and that is seen.)
///
/// Nor is a face seen that is off its edges by less than [`WIDE_STRIPS`] allows: the solid's area
/// may then be that share wrong.
#[test]
fn openings_that_cancel_are_not_seen() {
    let size = window(20. * OPEN_SHELL, AREA);
    let cut = |times| {
        let windows = &[(3., size, times), (3. + PI, size, times)];
        let plain = Fault::default();
        cylinder(1., Fault { windows, ..plain })
    };
    refused(&cut(1));
    let part = cut(2);
    assert!(shares(&part).0 < 1e-3 * OPEN_SHELL);
    let volume = part.solid_mass(0).unwrap().0;
    assert!((volume - VOLUME).abs() > OPEN_SHELL * volume);
}

fn part_of(faces: Vec<Face>, edges: Vec<Edge>) -> Part {
    let all = (0..faces.len()).collect();
    Part::new(faces, edges, vec![Solid::new(all)])
}

/// Its mouth is all that a slot's lost face leaves open, gap x width over the area of all other
/// faces. Its edges, left with one face, show it however narrow it is.
#[test]
fn a_narrow_slots_lost_face_is_seen() {
    for gap in [0.2, 0.02, 0.002] {
        let mut part = slotted(gap, 0);
        part.faces.pop();
        refused_solid(&part_of(part.faces, part.edges));
    }
}

/// A 30 x 20 x 40 block with a slot 10 wide, 5 long and 20 deep, its back wall the last face.
#[test]
fn a_block_missing_its_slots_back_wall_is_refused() {
    let y = |y: f64, l: &[[f64; 2]]| l.iter().map(|&[x, z]| [x, y, z]).collect();
    let x = |x: f64, l: &[[f64; 2]]| l.iter().map(|&[y, z]| [x, y, z]).collect();
    let z = |z: f64, l: &[[f64; 2]]| l.iter().map(|&[x, y]| [x, y, z]).collect();
    #[rustfmt::skip]
    let top = [[0., 0.], [10., 0.], [10., 5.], [20., 5.], [20., 0.], [30., 0.], [30., 20.], [0., 20.]];
    #[rustfmt::skip]
    let front = [[0., 0.], [30., 0.], [30., 40.], [20., 40.], [20., 20.], [10., 20.], [10., 40.], [0., 40.]];
    let mut faces: Vec<Vec<V3>> = vec![
        z(40., &top),
        z(0., &[[0., 0.], [0., 20.], [30., 20.], [30., 0.]]),
        y(0., &front),
        y(20., &[[0., 0.], [0., 40.], [30., 40.], [30., 0.]]),
        x(0., &[[0., 0.], [0., 40.], [20., 40.], [20., 0.]]),
        x(30., &[[0., 0.], [20., 0.], [20., 40.], [0., 40.]]),
        x(10., &[[0., 20.], [5., 20.], [5., 40.], [0., 40.]]),
        x(20., &[[0., 20.], [0., 40.], [5., 40.], [5., 20.]]),
        z(20., &[[10., 0.], [20., 0.], [20., 5.], [10., 5.]]),
        y(5., &[[10., 20.], [20., 20.], [20., 40.], [10., 40.]]),
    ];
    answered(&polyhedron(&faces, 0.), 23000., 1e-12);
    faces.pop();
    let part = polyhedron(&faces, 0.);
    refused(&part);
    close(part.face_mass(0).unwrap()[0], 550., 1e-12);
    // However the part is copied, moved (the second time far enough for inertia to rebase it),
    // budgeted, reordered or viewed.
    let by = |x: f64| [[1., 0., 0., x], [0., 1., 0., -7.], [0., 0., 1., 9.]];
    let order: Vec<_> = (0..part.faces.len()).rev().collect();
    for copy in [
        part.fresh_copy(),
        part.with_integration_budget(u64::MAX),
        part.with_faces_in_order(&order).unwrap(),
        part.transformed(&by(5.)).unwrap(),
        part.transformed(&by(3e7)).unwrap(),
        part.transformed_carrying_integrals(&by(5.)).unwrap(),
        part.into_recognition_part(),
    ] {
        refused(&copy);
        let open = copy.solid_mass_open_ok(0).unwrap().0;
        close(open, 22909.090909, 1e-6);
        refused(&copy.into_recognition_part());
    }
}

/// Two neighbours bridge the corner the edges leave out each in its own plane, so a right
/// solid measures open by the square of the gap, as its volume is out.
#[test]
fn edges_stopping_short_of_their_vertices_keep_their_volume() {
    for gap in [1e-9, 1e-7, 1e-5, 1e-3] {
        let part = polyhedron(&tetrahedron(), gap);
        assert!(shares(&part).0 <= 0.2 * gap * gap + 1e-14, "{gap}");
        answered(&part, 1., gap * gap + 1e-12);
    }
}

/// A cube whose top is trimmed by the file's parameter curve, bowed off the edge that its
/// front, projecting it, keeps. The two faces really are open, and the strips close them, so
/// even far over the limit before them the volume stays.
#[test]
fn a_stored_trim_beside_a_projected_edge_is_closed_by_its_strips() {
    let bow = 50. * OPEN_SHELL;
    let mut faces = cube(0.5);
    // The top's first edge runs along x.
    faces.swap(0, 4);
    let mut part = polyhedron(&faces, 0.).with_file_pcurves(
        Default::default(),
        Default::default(),
        (1., 1.),
        Some(2. * bow),
    );
    let row = |x: f64| vec![[x, -0.5, 0.5], [x, 0.5, 0.5]];
    let knots = vec![0., 0., 1., 1.];
    let poles = vec![row(-0.5), row(0.5)];
    let top = NurbsSurface::new(1, 1, poles, vec![vec![1.; 2]; 2], knots.clone(), knots);
    part.faces[0].surface = Surface::Freeform {
        kind: "BSPLINE",
        surface: Box::new(top.unwrap()),
    };
    let trim = RawCurve2d::BSpline {
        degree: 2,
        points: vec![[0., 0.], [0.5, bow], [1., 0.]],
        multiplicities: vec![3, 3],
        knots: vec![0., 1.],
        weights: None,
    };
    part.measure_trims
        .insert(0, Some((TrimCarrier::Faces(vec![0]), trim)));
    close(part.face_mass(0).unwrap()[0], 1. - bow / 3., 1e-9);
    // The cube has area 6.
    assert!(bow / 18. > 2. * OPEN_SHELL && shares(&part).1.is_some());
    answered(&part, 1., 1e-9);
}

/// The import turns an inside-out solid, or a void, round by the sign of its volume. An open
/// one still has that.
#[test]
fn open_shells_are_still_repaired() {
    // Each is refused by one rule: the shell's opening, its strips' leftover, its rejected
    // strips' worth.
    let little = 0.5 * OPEN_SHELL;
    for (rule, sound) in [
        ("open", open_tetrahedron(10. * OPEN_SHELL)),
        (
            "leftover",
            loose_tetrahedron(1.6 * little, 160. * little, 0.),
        ),
        (
            "rejected",
            loose_tetrahedron(0.2 * little, 0., 10. * REJECTED_STRIPS),
        ),
    ] {
        let (left, strips) = shares(&sound);
        assert_eq!(left > OPEN_SHELL, rule == "open", "{rule}: {left}");
        assert_eq!(strips.is_some(), rule == "leftover", "{rule}");
        assert_eq!(closing(&sound).strips.is_empty(), rule == "open", "{rule}");
        refused(&sound);
        for wires in [true, false] {
            let mut part = sound.fresh_copy();
            part.reverse_faces(&all(&sound), wires);
            assert!(part.solid_mass_open_ok(0).unwrap().0 < 0., "{rule}");
            let part = part.repair_inverted_shells();
            assert_eq!(
                part.input_repairs(),
                ["solid 0: inverted closed shell repaired"],
                "{rule} {wires}"
            );
            for face in all(&part) {
                let (got, want) = (outward(&part, face), outward(&sound, face));
                assert!(geom::dist(got, want) < 1e-9, "{rule} {wires} face {face}");
            }
            assert!(part.solid_mass_open_ok(0).unwrap().0 > 0., "{rule}");
            refused(&part);
        }
    }

    let block = polyhedron(&cube(40.), 0.);
    let inner: Vec<_> = (6..10).collect();
    let part = with_void(block, open_tetrahedron(10. * OPEN_SHELL));
    assert!(part.shell_mass_open_ok(&inner).unwrap().0 > 0.);
    let part = part.repair_inverted_shells();
    let repaired = ["solid 0: wrongly oriented void shell reversed"];
    assert_eq!(part.input_repairs(), repaired);
    assert!(part.shell_mass_open_ok(&inner).unwrap().0 < 0.);
    // The void is open and has no volume of its own, but the solid it is in hardly is.
    assert!(shares(&part).0 < OPEN_SHELL);
    assert_eq!(part.shell_mass(&inner), None);
    answered(&part, 80f64.powi(3) - 1., 1e-7);
}

/// Two voids open opposite ways leave the solid, taken as one shell, closed.
#[test]
fn what_a_solids_shells_leave_open_does_not_cancel() {
    for (share, refuse) in [(0.5, false), (2., true)] {
        // Two of area 9 in a block of 2400.
        let open = share * OPEN_SHELL * 2418. / 18.;
        let gap = (10. * open).sqrt();
        let void = |way: f64| {
            let place = |p: &V3| geom::scale(geom::add(*p, [1.; 3]), way);
            let faces = tetrahedron().map(|corners| {
                let mut corners: Vec<_> = corners.iter().map(place).collect();
                // Turned through the origin it looks inwards already.
                if way > 0. {
                    corners.reverse();
                }
                corners
            });
            polyhedron(&faces, gap)
        };
        let block = polyhedron(&cube(10.), 0.);
        let part = with_void(with_void(block, void(1.)), void(-1.));
        let part = part.with_declared_voids(vec![vec![4, 4]]);
        let closing = |faces: std::ops::Range<usize>| {
            let shell = part.closing(&faces.collect::<Vec<_>>()).unwrap();
            shell.left / shell.area
        };
        assert!(closing(0..14) < 1e-12);
        let each = 0.5 * share * OPEN_SHELL * 2418. / 9.;
        for void in [closing(6..10), closing(10..14)] {
            close(void, each, 0.3);
        }
        assert_eq!(part.solid_volume_refused(0), refuse);
        assert_eq!(part.solid_mass(0).is_some(), !refuse);
        assert_eq!(part.volume_centroid().is_some(), !refuse);
    }
}

/// An edge with one face costs the solid its own strips, not those of all its other edges.
#[test]
fn an_edge_with_one_face_leaves_the_others_their_strips() {
    let volume = |windows| {
        let part = cylinder(
            1.,
            Fault {
                flare: 1e-3,
                windows,
                ..Default::default()
            },
        );
        assert!(closing(&part).closes);
        part.solid_mass_open_ok(0).unwrap().0
    };
    close(volume(&[(3., window(1e-9, AREA), 1)]), volume(&[]), 1e-8);
}

/// Strips that were not applied may be worth 1e-4 of the volume, but only 1e-5 where an edge has
/// one face, though another is drawn just where it is.
#[test]
fn rejected_strips_count_as_cracks_beside_an_edge_with_one_face() {
    for (share, refuse) in [(0.9, false), (1.1, true), (5., true)] {
        // The bottom cap's strip alone: its flux is 2 pi 5^2 times its width.
        let out = share * missing::CRACKS * 3. * VOLUME / (50. * PI);
        let mut part = cylinder(
            1.,
            Fault {
                caps: [out, 0.],
                windows: &[(3., window(2e-9, AREA), 2)],
                ..Default::default()
            },
        );
        assert!(!closing(&part).closes);
        answered(&part, VOLUME, REJECTED_STRIPS);
        // The top cap draws its own rim.
        let rim = &mut part.faces[1].loops[0].edges[0].0;
        let own = part.edges[*rim].clone();
        *rim = part.edges.len();
        part.edges.push(own);
        let part = part_of(part.faces, part.edges);
        assert_eq!(part.solid_volume_refused(0), refuse, "{share}");
    }
}

/// Only exactly a solid's faces get its verdict, in whatever order they are listed.
#[test]
fn faces_of_two_solids_are_judged_as_listed() {
    let (closed, open) = (
        polyhedron(&cube(10.), 0.),
        open_tetrahedron(1000. * OPEN_SHELL),
    );
    let mut both = with_void(closed, open);
    both.faces[6..].iter_mut().for_each(|f| f.solid = Some(1));
    let solids = vec![Solid::new((0..6).collect()), Solid::new((6..10).collect())];
    let part = Part::new(both.faces, both.edges, solids);
    assert!(part.solid_mass(0).is_some());
    assert_eq!(part.solid_mass(1), None);
    let reversed = |faces: &[usize]| faces.iter().rev().copied().collect::<Vec<_>>();
    let published = |faces: &[usize]| {
        assert!(part.shell_mass_open_ok(faces).is_some());
        [faces.to_vec(), reversed(faces)].map(|faces| part.shell_mass(&faces).is_some())
    };
    assert_eq!(published(&[0, 1, 2, 3, 4, 5]), [true; 2]);
    assert_eq!(published(&[6, 7, 8, 9]), [false; 2]);
    // All of both; a face more than either; as many as the closed one, but not its own.
    assert_eq!(published(&(0..10).collect::<Vec<_>>()), [false; 2]);
    assert_eq!(published(&[0, 6, 7, 8, 9]), [false; 2]);
    assert_eq!(published(&[0, 1, 2, 3, 4, 5, 6]), [false; 2]);
    assert_eq!(published(&[0, 1, 6, 7, 8, 9]), [false; 2]);
    assert_eq!(published(&[0, 0, 1, 2, 3, 4]), [false; 2]);
    // Each of the closed one's, and one of them twice.
    assert_eq!(published(&[0, 1, 2, 3, 4, 5, 5]), [false; 2]);
    assert_eq!(published(&[0, 0, 1, 2, 3, 4, 5]), [false; 2]);
}

/// A cavity's own volume is held to its own area, and the solid's to the whole.
#[test]
fn a_cavitys_wide_strips_withhold_its_volume_and_not_the_solids() {
    for (share, refuse) in [(0.9, false), (1.1, true)] {
        let off = share * WIDE_STRIPS_OF_A_SHELL * 3.;
        let mut void = shifted_top(1., off);
        void.reverse_faces(&all(&void), true);
        let part = with_void(polyhedron(&cube(10.), 0.), void);
        let inner: Vec<_> = (6..12).collect();
        assert_eq!(part.shell_mass(&inner).is_none(), refuse);
        answered(&part, 8000. - 4. * (2. + off), 1e-9);
    }
}

/// The strips of a face `off` beyond its rim are worth two thirds of what is between the two, and
/// take next to none of the area: of a plate 0.1 thick, of the wall between a box and the void in
/// it, and of a void as thin by itself, while the solid it is in keeps its volume.
#[test]
fn applied_strips_may_not_move_the_volume_much() {
    let mut faces = cube(10.);
    let corners = faces.iter_mut().flatten();
    corners.for_each(|corner| corner[0] *= 0.005);
    for (share, refuse) in [(0.9, false), (1.1, true)] {
        // That of `area` over `volume` when it moves the whole by `share`.
        let off = |volume: f64, area: f64| {
            let share = share * MOVED_BY_STRIPS;
            share * volume / (area * (2. / 3. - share))
        };
        let thin = off(40., 400.);
        let plate = shifted(&faces, thin);
        let (left, strips) = shares(&plate);
        assert!(left < 1e-12 && strips.unwrap() < WIDE_STRIPS);
        let wall = 8000. * (1. - 0.99f64.powi(3));
        let wide = off(wall, 400.);
        let mut void = polyhedron(&cube(9.9), 0.);
        void.reverse_faces(&all(&void), true);
        let hollow = with_void(shifted_top(10., wide), void);
        for (part, volume) in [(&plate, 40. + 400. * thin), (&hollow, wall + 400. * wide)] {
            if refuse {
                refused(part);
            } else {
                answered(part, volume, 1e-9);
            }
        }

        let mut void = shifted(&faces, thin);
        void.reverse_faces(&all(&void), true);
        let part = with_void(polyhedron(&cube(50.), 0.), void);
        let inner: Vec<_> = (6..12).collect();
        assert_eq!(part.shell_mass(&inner).is_none(), refuse);
        answered(&part, 1e6 - 40. - 400. * thin, 1e-9);
    }
}

/// A fold 0.0124 thick with slanting ends, its edges 1.5e-7 off it, as far as its file may leave.
/// By the nearest points its strips are worth 1e-5 of the volume, but the walk of the skin found
/// the other leg, and the skin itself is wrong: 9.5e-4 of the volume was missing.
#[test]
fn a_thin_fold_with_slanting_ends_is_right_or_refused() {
    let step = include_bytes!("../../../tests/fixtures/thin_fold_slanting_ends.step");
    let part = crate::step::read_step(step).unwrap();
    // The integral of the ends' distance over the fold's section.
    right_or_refused(&part, 0.1942348699, None);
}

/// Two made-up thin sheets whose strips close them from the other leg, and leave nothing open: one
/// 0.1 thick with its edges within 1.2e-7 of it, 1.4% short, and one with an edge that strays by
/// up to 0.17, 2.5% short. Both strips are worth less than 1/50.
#[test]
fn thin_sheets_closed_from_the_other_leg_are_right_or_refused() {
    let sheets = [
        (
            include_bytes!("../../../tests/fixtures/thin_sheet_true_edges.step").as_slice(),
            307.1792,
        ),
        (
            include_bytes!("../../../tests/fixtures/thin_fold_stray_edge.step").as_slice(),
            93.18160015,
        ),
    ];
    for (step, volume) in sheets {
        right_or_refused(&crate::step::read_step(step).unwrap(), volume, None);
    }
}

/// A made-up thin wave, right as it is. With the nearest points its strips would hold 3.4e-4 of the
/// volume less, and its faces 3.2e-4 more: they share the false feet, and nothing would move.
#[test]
fn false_feet_that_a_face_and_its_strip_share_refuse_nothing() {
    let step = include_bytes!("../../../tests/fixtures/thin_wave_shared_feet.step");
    let part = crate::step::read_step(step).unwrap();
    // The integral over the wave's section, times its width.
    answered(&part, 54.8808925304, 1e-5);
}

#[test]
fn a_solids_verdict_is_worked_out_once() {
    let step = include_bytes!("../../../tests/fixtures/thin_sheet_true_edges.step");
    let sought = |ask: &dyn Fn()| {
        let before = NEAREST_FEET.get();
        ask();
        NEAREST_FEET.get() - before
    };
    // Whichever is asked first.
    for first in 0..3 {
        let part = crate::step::read_step(step).unwrap();
        let asks: [&dyn Fn(); 3] = [
            &|| assert_eq!(part.solid_mass(0), None),
            &|| assert_eq!(part.volume_centroid(), None),
            &|| assert!(part.solid_inertia(0).is_none()),
        ];
        assert!(sought(asks[first]) > 0);
        assert_eq!(asks.map(sought), [0; 3]);
        // Another part is judged for itself.
        let copy = part.fresh_copy();
        assert!(sought(&|| assert_eq!(copy.solid_mass(0), None)) > 0);
    }
}

/// The strip and what its face would change by run over the same nodes of the face's walk.
#[test]
fn a_nearest_foot_is_sought_once() {
    let step = include_bytes!("../../../tests/fixtures/thin_sheet_true_edges.step");
    let part = crate::step::read_step(step).unwrap();
    let faces = &part.solids[0].faces;
    let closing = part.closing(faces).unwrap();
    let centre = part.vertex_use_mean(faces);
    let mut searched = 0;
    for (_, strip) in &closing.strips {
        let before = NEAREST_FEET.get();
        if part.nearest_flux(strip, centre).is_none() {
            continue;
        }
        let (face, i, k) = strip.place;
        let sides = part.cache[face].sides.get().unwrap();
        let panels = &sides.walk((i, k)).unwrap().panels;
        let nodes: usize = panels.iter().map(|panel| panel.nodes.len()).sum();
        assert_eq!(NEAREST_FEET.get() - before, nodes);
        searched += 1;
    }
    assert!(searched > 0);
}

/// Every `step`th point of a solid's edges whose nearest foot is another than the walk's own, on a
/// surface that does not close: whether [`same_foot`] takes the two for one, and how far apart they
/// are in mm.
fn moved_feet(part: &Part, step: usize) -> Vec<(bool, f64)> {
    let mut moved = Vec::new();
    for (face, fc) in part.faces.iter().enumerate() {
        let surface = &fc.surface;
        let (Some(chart), Some(_)) = (surface.chart(), part.raw_face_terms(face)) else {
            continue;
        };
        let (domain, spans) = (chart.domain(), closed_spans(surface));
        let tolerance = stall_tolerance(chart.control_bounds());
        let edges = |i: usize| (0..fc.loops[i].edges.len()).map(move |k| (i, k));
        let sides = part.cache[face].sides.get().unwrap();
        for (i, k) in (0..fc.loops.len()).flat_map(edges) {
            let curve = &part.edges[fc.loops[i].edges[k].0].curve;
            let panels = sides.walk((i, k)).map_or(&[][..], |walk| &walk.panels);
            let nodes = panels.iter().flat_map(|panel| &panel.nodes);
            for &(t, own, _) in nodes.step_by(step) {
                let foot = nearest_foot(surface, spans, curve.value(t), own, tolerance);
                // (Whole turns apart is the same place.)
                let at = beside(spans, foot, own);
                if at != own {
                    let place = |(u, v)| {
                        let (u, v) = wrap_closed(surface, spans, (u, v));
                        surface.value(u, v)
                    };
                    moved.push((
                        same_foot(domain, spans, at, own),
                        geom::dist(place(at), place(own)),
                    ));
                }
            }
        }
    }
    moved
}

/// Either parameter tells two feet apart, each by its own range, and a turn of a closed surface
/// tells nothing.
#[test]
fn two_feet_are_one_only_to_round_off() {
    let open = (f64::INFINITY, f64::INFINITY);
    // (10 and 4 are the ranges.)
    let domain = (2., 12., -1., 3.);
    let own = (7., 0.5);
    let same = |spans, u: f64, v: f64| same_foot(domain, spans, (own.0 + u, own.1 + v), own);
    for side in [1., -1.] {
        assert!(same(open, side * 1e-12, side * 4e-13));
        assert!(!same(open, side * 1e-10, 0.));
        assert!(!same(open, 0., side * 4e-11));
        assert!(!same(open, side * 10., 0.) && !same(open, 0., side * 4.));
        for turns in [1., 2.] {
            let turn = side * turns;
            assert!(same((10., f64::INFINITY), turn * 10., 0.));
            assert!(same((f64::INFINITY, 4.), 0., turn * 4.));
            assert!(!same((10., f64::INFINITY), turn * 10. + 1e-10, 0.));
            assert!(!same((f64::INFINITY, 4.), 0., turn * 4. + 4e-11));
        }
    }
}

/// Sought from elsewhere the same foot is found but for round-off. What the face adds there, two
/// integrals across it for each, is not summed again.
#[test]
fn a_foot_moved_by_round_off_has_not_moved() {
    let step = include_bytes!("../../../tests/fixtures/thin_sheet_true_edges.step");
    let part = crate::step::read_step(step).unwrap();
    let faces = &part.solids[0].faces;
    let centre = part.vertex_use_mean(faces);
    let strips = faces.iter().flat_map(|&f| &part.face_strips(f).0);
    let before = MOVED_FEET.get();
    for strip in strips.flatten().flatten() {
        part.nearest_flux(strip, centre);
    }
    let anew = MOVED_FEET.get() - before;
    let moved = moved_feet(&part, 1);
    let round_off = moved.iter().filter(|(same, _)| *same).count();
    assert!(anew > 0 && round_off > 0);
    assert_eq!(anew, moved.len() - round_off);
}

/// A made-up sliver between two round edges. The nearest feet of hundreds of its edges' points are
/// 1e-9 mm or less from the walk's and up to a tenth of the surface's domain: they are not the same.
#[test]
fn a_foot_can_move_across_the_surface_and_not_in_space() {
    let step = include_bytes!("../../../tests/fixtures/thin_moon_near_feet.step");
    let moved = moved_feet(&crate::step::read_step(step).unwrap(), 20);
    let near = |&&(same, apart): &&(bool, f64)| !same && apart < 1e-9;
    let near = moved.iter().filter(near).count();
    assert!(
        near > 10 && 2 * near > moved.len(),
        "{near} of {}",
        moved.len()
    );
}

/// The swept faces cross their axis inside a knot span, and an edge beside it is projected
/// onto the wrong sheet: the volume was 3.7e-5 too small, with every strip negligible.
#[test]
fn a_ball_swung_across_its_axis_is_right_or_refused() {
    let step = include_bytes!("../../../tests/fixtures/ball_swung_across_axis.step");
    let part = crate::step::read_step(step).unwrap();
    // From ball_swung_across_axis.py's `exact`, independent of this kernel.
    right_or_refused(&part, 119.4566835363, None);
    assert!((0..5).all(|face| part.face_mass(face).is_some()));
}

/// The slot's face measured nearly nothing: its edges' second legs were projected onto the
/// first, 0.05 or less away. The volume was up to 6.5e-4 too large, the area a quarter short.
#[test]
fn a_folded_slot_is_right_or_refused() {
    for gap in [0.05, 0.02, 0.005] {
        for start in [0, 1] {
            let part = slotted(gap, start);
            let skin = 20. * skin_area(100., gap);
            let area = 2400. + 2. * (1200. - 100. * gap / 3.) + 400. + 20. * (20. - gap) + skin;
            right_or_refused(&part, 24000. - 2000. * gap / 3., Some(area));
        }
    }
}

/// Every face is right, but the stray edge's strips were built onto the wrong leg and applied:
/// the volumes were 16% and 21% wrong. At 1,000 wide the shell is left only 3e-6 open.
#[test]
fn a_blade_with_a_stray_edge_is_right_or_refused() {
    for gap in [0.06, 0.07] {
        for width in [20., 1000.] {
            for start in [0, 2] {
                right_or_refused(&blade(gap, width, start), width * gap * 100. / 3., None);
            }
        }
    }
}

#[test]
fn a_refused_solid_says_why() {
    let windows = &[(3., window(10. * OPEN_SHELL, AREA), 2)][..];
    let plain = Fault::default();
    let leaky = cylinder(1., Fault { windows, ..plain });
    // 0.1 thick, its top off its edges by what moves 40 of volume by 4.6%.
    let mut thin = cube(10.);
    thin.iter_mut()
        .flatten()
        .for_each(|corner| corner[0] *= 0.005);
    let plate = shifted(&thin, 0.046 * 0.1 / (2. / 3. - 0.046));
    let sheet = include_bytes!("../../../tests/fixtures/thin_sheet_true_edges.step");
    let sheet = crate::step::read_step(sheet).unwrap();
    #[rustfmt::skip]
    let cases = [
        (leaky, "its faces don't close"),
        (polyhedron(&cube(10.)[..5], 0.), "edges 0, 7, 9, 10 have only one face"),
        (polyhedron(&cube(10.)[..2], 0.), "edges 0, 1, 2, 3, 4 and 3 more have only one face"),
        (shifted_top(20., 1.25 * WIDE_STRIPS * 60.), "gaps too large, 1 in 400 of its surface"),
        (plate, "closing the gaps changes the volume by 4.6%"),
        (sheet, "its closing strips don't run to the nearest points of its faces"),
    ];
    for (part, why) in cases {
        let line = format!("solid 0 has no volume: {why}");
        assert_eq!(part.solid_refusal(0), Some(line));
    }
    assert_eq!(cylinder(1., plain).solid_refusal(0), None);
}

#[test]
fn a_closed_box_has_no_gaps() {
    let gaps = polyhedron(&cube(20.), 0.).solid_gaps(0).unwrap();
    assert_eq!(gaps.unmeasured_edges, 0);
    for size in [
        gaps.largest_gap,
        gaps.largest_corner_gap,
        gaps.surface_share,
    ] {
        assert!(size.unwrap().abs() < 1e-12, "{gaps:?}");
    }
}

/// The top's plane is off its four edges, each 2c long. The sides are on theirs.
#[test]
fn a_shifted_faces_gaps_are_as_wide_as_the_shift() {
    let c = 20.;
    for off in [0.05, -0.05, 1e-6] {
        let gaps = shifted_top(c, off).solid_gaps(0).unwrap();
        let strips = 8. * c * f64::abs(off);
        close(gaps.largest_gap.unwrap(), off.abs(), 1e-6);
        close(gaps.surface_share.unwrap(), strips / (24. * c * c), 1e-6);
        assert_eq!(gaps.unmeasured_edges, 0);
    }
}

/// The plate of [`SolidGaps`]: 8 by 10 and 0.1 thick, its top 0.001 off its edges. A small share,
/// and a hundredth of the volume.
#[test]
fn a_small_share_can_be_much_of_a_thin_plates_volume() {
    let mut faces = cube(1.);
    for p in faces.iter_mut().flatten() {
        *p = [0.05 * p[0], 4. * p[1], 5. * p[2]];
    }
    let part = shifted(&faces, 0.001);
    close(part.solid_mass(0).unwrap().0, 8.08, 1e-9);
    let share = part.solid_gaps(0).unwrap().surface_share.unwrap();
    close(share, 0.036 / 163.6, 1e-3);
}

/// Three thin sheets whose strips run from the other leg, a sheet's thickness away. The gap is the
/// edges' own distance: 1.5e-7, 1.2e-7 and 0.17 at most, as they were made. The strips' share is of
/// false strips, and is not told.
#[test]
fn a_gap_is_measured_to_the_nearest_place_and_not_to_the_other_leg() {
    let sheets = [
        (
            include_bytes!("../../../tests/fixtures/thin_fold_slanting_ends.step").as_slice(),
            1.5e-7,
        ),
        (
            include_bytes!("../../../tests/fixtures/thin_sheet_true_edges.step").as_slice(),
            1.2e-7,
        ),
        (
            include_bytes!("../../../tests/fixtures/thin_fold_stray_edge.step").as_slice(),
            0.17,
        ),
    ];
    for (step, most) in sheets {
        let gaps = crate::step::read_step(step).unwrap().solid_gaps(0).unwrap();
        assert!(gaps.largest_gap.unwrap() <= 1.05 * most, "{gaps:?}");
        assert_eq!(gaps.surface_share, None, "{gaps:?}");
    }
}

/// Two thin skins, a profile drawn out square to its plane. Their caps' edges run on a copy of the
/// profile whose control points are moved by 0.00033 and 0.0136. How far that lies from the profile
/// is a problem in the plane, solved apart from haecceity. [`nearest_foot`] finds 0.167 on the one of
/// five flat pieces and 0.0174 on the smooth one.
#[test]
fn a_gap_is_measured_to_the_nearest_place_past_a_sharp_fold() {
    let skins = [
        (
            include_bytes!("../../../tests/fixtures/thin_fold_five_flats.step").as_slice(),
            3.3e-4,
        ),
        (
            include_bytes!("../../../tests/fixtures/thin_skin_smooth_bends.step").as_slice(),
            1.3078e-2,
        ),
    ];
    for (step, off) in skins {
        let part = crate::step::read_step(step).unwrap();
        assert!(part.solid_mass(0).is_some());
        close(part.solid_gaps(0).unwrap().largest_gap.unwrap(), off, 0.02);
    }
}

/// A hairpin whose skin is a single knot span with the bend inside it, made and solved the same way.
/// The search by knot span alone finds the other leg, 0.0723 away.
#[test]
fn a_gap_is_measured_to_the_nearest_place_past_a_bend_within_a_span() {
    let hairpin = include_bytes!("../../../tests/fixtures/thin_hairpin_in_one_span.step");
    let part = crate::step::read_step(hairpin).unwrap();
    let told = part.solid_gaps(0).unwrap().largest_gap.unwrap();
    close(told, 1.4155e-3, 0.02);
}

/// The same 3 m from the origin and turned. (The strips close this box in their first sums. Where a
/// solid only just closes, the share can be gone at such a distance.)
#[test]
fn the_gaps_go_with_the_part() {
    let part = shifted_top(20., 0.05);
    let ((s, c), (t, d)) = (0.7f64.sin_cos(), 0.4f64.sin_cos());
    let far = [
        [c, -s * d, s * t, 2100.],
        [s, c * d, -c * t, -1800.],
        [0., t, d, 1100.],
    ];
    let gaps = [part.transformed(&far).unwrap().fresh_copy(), part];
    let [there, here] = gaps.map(|part| part.solid_gaps(0).unwrap());
    close(there.largest_gap.unwrap(), 0.05, 1e-6);
    close(
        there.surface_share.unwrap(),
        here.surface_share.unwrap(),
        1e-6,
    );
    let corners = [there, here].map(|gaps| gaps.largest_corner_gap.unwrap());
    assert!(corners.iter().all(|&gap| gap < 1e-9), "{corners:?}");
    assert_eq!(there.unmeasured_edges, 0);
}

/// The share is the one the volume is refused by, and is still told then.
#[test]
fn the_share_told_is_the_share_judged() {
    let c = 20.;
    for share in [0.99, 1.01] {
        let part = shifted_top(c, share * WIDE_STRIPS * 3. * c);
        let told = part.solid_gaps(0).unwrap().surface_share.unwrap();
        close(told, share * WIDE_STRIPS, 1e-6);
        close(told, shares(&part).1.unwrap(), 1e-12);
        assert_eq!(told > WIDE_STRIPS, share > 1.);
        assert_eq!(part.solid_mass(0).is_none(), told > WIDE_STRIPS);
    }
}

/// A box without its lid: the lid's four edges are of one face only, and no strip is applied, so
/// there is no share. A box whose strips do not close it has none either, but they have an area.
/// And of a lone face not one edge can be measured.
#[test]
fn a_solid_refused_for_another_reason_tells_its_gaps() {
    let open = polyhedron(&cube(20.)[1..], 0.);
    refused(&open);
    let gaps = open.solid_gaps(0).unwrap();
    assert_eq!(gaps.unmeasured_edges, 4);
    assert!(gaps.largest_gap.unwrap() < 1e-12);
    assert_eq!(gaps.surface_share, None);

    let lift = 10. * REJECTED_STRIPS;
    let loose = loose_tetrahedron(0.1 * OPEN_SHELL, 0., lift);
    assert!(!closing(&loose).closes);
    refused(&loose);
    let gaps = loose.solid_gaps(0).unwrap();
    assert!(gaps.largest_gap.unwrap() > 0.5 * lift);
    assert_eq!((gaps.surface_share, gaps.unmeasured_edges), (None, 0));

    assert_eq!(polyhedron(&cube(20.)[..1], 0.).solid_gaps(0), None);
}

/// An eight-sided prism without two opposite sides, whose openings cancel. The strips of a shifted
/// side close the rest, but there is no share where a face is missing: the volume is refused before
/// it is compared. (That side keeps all its edges. On a box none would, and no strip be applied.)
#[test]
fn a_solid_that_lacks_a_face_has_no_share() {
    let off = 0.05;
    let at = |k: usize, z: f64| {
        let (s, c) = ((k % 8) as f64 * FRAC_PI_4).sin_cos();
        [20. * c, 20. * s, z]
    };
    let side = |k| vec![at(k, 0.), at(k + 1, 0.), at(k + 1, 30.), at(k, 30.)];
    let mut faces: Vec<Vec<V3>> = [2, 1, 3, 5, 6, 7].map(side).to_vec();
    faces.push((0..8).map(|k| at(k, 30.)).collect());
    faces.push((0..8).rev().map(|k| at(k, 0.)).collect());
    let part = shifted(&faces, off);
    refused(&part);
    let shell = closing(&part);
    assert!(shell.closes && shell.left < 1e-9);
    let gaps = part.solid_gaps(0).unwrap();
    close(gaps.largest_gap.unwrap(), off, 1e-6);
    assert_eq!((gaps.surface_share, gaps.unmeasured_edges), (None, 8));
}

/// A whole box whose top is off its edges, one other edge drawn anew by either of its faces. It has
/// a volume, and the share that was compared for it. The two edges with one face are only counted.
/// Where every face draws its own edges, no gap is measured, and the volume is there all the same.
#[test]
fn edges_drawn_twice_are_counted_and_not_measured() {
    let (sides, c, off) = (cube(20.), 20., 0.05);
    let mut shell = Shell::default();
    for (i, corners) in sides.iter().enumerate() {
        if i == 4 {
            let own = |v: usize| {
                let p = shell.points[v];
                sides[2].contains(&p) && corners.contains(&p)
            };
            let lines = shell.lines.iter().copied();
            shell.lines = lines.filter(|&(a, b, _)| !(own(a) && own(b))).collect();
        }
        shell.polygon(corners, 0.);
    }
    let mut part = shell.build();
    if let Surface::Plane { frame } = &mut part.faces[0].surface {
        frame.origin[0] += off;
    }
    let part = part.fresh_copy();
    assert!(part.solid_mass(0).is_some());
    let gaps = part.solid_gaps(0).unwrap();
    close(gaps.largest_gap.unwrap(), off, 1e-6);
    let share = 8. * c * off / (24. * c * c);
    close(gaps.surface_share.unwrap(), share, 1e-6);
    assert_eq!(gaps.unmeasured_edges, 2);

    let mut apart = Shell::default();
    for corners in &sides {
        apart.polygon(corners, 0.);
        apart.lines.clear();
    }
    let part = apart.build();
    assert!(part.solid_mass(0).is_some());
    assert_eq!(part.solid_gaps(0), None);
}

/// Every edge is on its faces, or its strips are small, but a window in the side stays open: that
/// is not told as closed.
#[test]
fn a_solid_left_open_has_no_share() {
    let cut = Fault {
        windows: &[(3., window(20. * OPEN_SHELL, AREA), 2)],
        ..Default::default()
    };
    let flared = flared(20. * OPEN_SHELL, 5. * OPEN_SHELL);
    for (part, wide) in [(cylinder(1., cut), false), (flared, true)] {
        refused(&part);
        let gaps = part.solid_gaps(0).unwrap();
        assert_eq!(gaps.surface_share, None, "{gaps:?}");
        assert_eq!(gaps.largest_gap.unwrap() > 1e-6, wide, "{gaps:?}");
    }
}

/// The edges stop 0.001 short of the corners, on their faces: only the corners' gap tells.
#[test]
fn a_gap_at_the_corners_is_told_apart() {
    let part = polyhedron(&tetrahedron(), 1e-3);
    assert!(part.solid_mass(0).is_some());
    let gaps = part.solid_gaps(0).unwrap();
    close(gaps.largest_corner_gap.unwrap(), 1e-3, 1e-9);
    assert!(gaps.largest_gap.unwrap() < 1e-12);
    assert!(gaps.surface_share.unwrap() < 1e-12 && gaps.unmeasured_edges == 0);
}

/// Corners open enough to refuse the volume.
#[test]
fn wide_corners_leave_a_solid_open() {
    let part = open_tetrahedron(10. * OPEN_SHELL);
    refused(&part);
    let gaps = part.solid_gaps(0).unwrap();
    assert!(gaps.largest_corner_gap.unwrap() > 1e-3, "{gaps:?}");
    assert_eq!(gaps.surface_share, None, "{gaps:?}");
}

/// Neither has a gap at its corners, and neither is told, or measured, as closed. The first is
/// refused for what it leaves open: a window in its side, every edge on its faces. Of the second the
/// top rim is one spline of one vertex and stops 0.001 short of it, with both ends found at the
/// vertex. It bounds no lid, so that has no area, and it is not the solid that is refused.
#[test]
fn a_solid_with_no_gap_at_its_corners_can_be_open() {
    let cut = Fault {
        windows: &[(3., window(20. * OPEN_SHELL, AREA), 2)],
        ..Default::default()
    };
    let part = cylinder(1., cut);
    refused(&part);
    let gaps = part.solid_gaps(0).unwrap();
    assert!(gaps.largest_corner_gap.unwrap() < 1e-9, "{gaps:?}");
    assert_eq!(gaps.surface_share, None, "{gaps:?}");

    let mut part = cylinder(1., Fault::default());
    let ring = [
        [1., 0.],
        [1., 1.],
        [0., 1.],
        [-1., 1.],
        [-1., 0.],
        [-1., -1.],
        [0., -1.],
        [1., -1.],
        [1., -0.0002],
    ];
    let poles = ring.map(|[x, y]| [5. * x, 5. * y, 10.]).to_vec();
    let weights = (0..9).map(|i| [1., FRAC_PI_4.cos()][i % 2]).collect();
    let knots = [0., 0., 0., 1., 1., 2., 2., 3., 3., 4., 4., 4.].to_vec();
    let rim = Curve::Nurbs(NurbsCurve::new(2, poles, weights, knots).unwrap());
    let edge = &mut part.edges[1];
    edge.samples = (0..=32).map(|i| rim.value(i as f64 / 8.)).collect();
    edge.curve = rim;
    assert!(edge.is_closed() && edge.curve.period().is_none());
    let part = part.fresh_copy();
    assert_eq!(part.face_mass(1), None);
    assert_eq!(part.solid_mass(0), None);
    assert_eq!(part.volume_centroid(), None);
    assert_eq!(part.solid_inertia(0), None);
    assert!(!part.solid_volume_refused(0));
    let gaps = part.solid_gaps(0).unwrap();
    assert!(gaps.largest_corner_gap.unwrap() < 1e-9, "{gaps:?}");
    assert_eq!(gaps.surface_share, None, "{gaps:?}");
}

/// A cavity in a box, both with a face off its edges: together they are judged by the area of
/// both, and each shell by itself has the same strips and faces.
#[test]
fn a_cavitys_gaps_count_with_its_solids() {
    let (outer, inner, off) = (20., 5., 0.01);
    let mut void = shifted_top(inner, off);
    void.reverse_faces(&all(&void), true);
    let part = with_void(shifted_top(outer, off), void);
    let gaps = part.solid_gaps(0).unwrap();
    let strips = 8. * (outer + inner) * off;
    let area = 24. * (outer * outer + inner * inner);
    close(gaps.surface_share.unwrap(), strips / area, 1e-3);
}

/// Whichever is asked first, the volume and the gaps are the same.
#[test]
fn asking_for_the_gaps_changes_no_volume() {
    let parts = [
        polyhedron(&cube(20.), 0.),
        shifted_top(20., 0.05),
        shifted_top(20., 2. * WIDE_STRIPS * 60.),
        polyhedron(&cube(20.)[1..], 0.),
        torus(0.),
        slotted(0.02, 0),
        blade(0.1, 20., 0),
    ];
    for (i, part) in parts.iter().enumerate() {
        let (first, then) = (part.fresh_copy(), part.fresh_copy());
        let mass = first.solid_mass(0);
        let after = first.solid_gaps(0);
        let before = then.solid_gaps(0);
        let same = then.solid_mass(0);
        assert_eq!(mass.is_some(), same.is_some(), "{i}");
        if let (Some((v, a)), Some((w, b))) = (mass, same) {
            close(w, v, 1e-12);
            close(b, a, 1e-12);
        }
        let (before, after) = (before.unwrap(), after.unwrap());
        assert_eq!(before.unmeasured_edges, after.unmeasured_edges, "{i}");
        for (b, a) in [
            (before.largest_gap, after.largest_gap),
            (before.largest_corner_gap, after.largest_corner_gap),
            (before.surface_share, after.surface_share),
        ] {
            assert_eq!(b.is_some(), a.is_some(), "{i}");
            assert!((b.unwrap_or(0.) - a.unwrap_or(0.)).abs() < 1e-12, "{i}");
        }
        assert_eq!(first.solid_mass(0).is_some(), mass.is_some(), "{i}");
    }
}
