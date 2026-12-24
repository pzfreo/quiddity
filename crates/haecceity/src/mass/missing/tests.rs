use super::super::shapes::*;
use super::*;
use crate::geom::Frame;
use std::f64::consts::{PI, TAU};

fn withheld(part: &Part, name: &str) {
    assert_eq!(part.solid_mass(0), None, "{name}");
    assert_eq!(part.volume_centroid(), None, "{name}");
    assert_eq!(part.solid_inertia(0), None, "{name}");
    assert!(part.solid_volume_refused(0), "{name}");
    // Repair, frames and recognition still have it.
    assert!(part.solid_mass_open_ok(0).is_some(), "{name}");
    assert!(part.volume_centroid_for_frame().is_some(), "{name}");
}

fn right(part: &Part, volume: f64, name: &str) {
    let got = [
        part.solid_mass(0).map(|m| m.0),
        part.volume_centroid().map(|c| c.0),
        part.solid_inertia(0).map(|i| i.volume),
    ];
    for got in got {
        let got = got.unwrap_or_else(|| panic!("{name}"));
        assert!((got - volume).abs() <= 1e-9 * volume, "{name} {got}");
    }
}

/// Faces that share no edge: each draws its own.
fn drawn_apart(faces: &[Vec<V3>]) -> Part {
    let mut s = Shell::default();
    for corners in faces {
        s.polygon(corners, 0.);
        s.lines.clear();
    }
    s.build()
}

/// A box between two corners: x low, x high, y low, y high, z low, z high.
fn block(a: V3, b: V3) -> Vec<Vec<V3>> {
    let side = |i: usize, high: bool| {
        let (j, k) = ((i + 1) % 3, (i + 2) % 3);
        let mut turn = vec![(0, 0), (1, 0), (1, 1), (0, 1)];
        if !high {
            turn.reverse();
        }
        let corner = |(u, v)| {
            let mut p = [0.; 3];
            p[i] = if high { b[i] } else { a[i] };
            p[j] = [a[j], b[j]][u];
            p[k] = [a[k], b[k]][v];
            p
        };
        turn.into_iter().map(corner).collect()
    };
    (0..3)
        .flat_map(|i| [side(i, false), side(i, true)])
        .collect()
}

fn without(faces: &[Vec<V3>], lost: &[usize]) -> Vec<Vec<V3>> {
    let kept = (0..faces.len()).filter(|i| !lost.contains(i));
    kept.map(|i| faces[i].clone()).collect()
}

/// A plate 2`w` square and `h` thick about the origin, with a bore of radius `r` through it, or
/// down to half its depth.
fn bored(w: f64, h: f64, r: f64, blind: bool, wall: bool, bottom: bool) -> Part {
    bored_in(1, w, h, r, blind, wall, bottom)
}

/// [`bored`], the rims in as many pieces.
fn bored_in(pieces: usize, w: f64, h: f64, r: f64, blind: bool, wall: bool, bottom: bool) -> Part {
    let mut s = Shell::default();
    let sides = block([-w, -w, 0.], [w, w, h]);
    let low = if blind { h / 2. } else { 0. };
    let frame = |z| Frame::new([0., 0., z], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]);
    let rim = |z| Curve::Circle {
        frame: frame(z),
        radius: r,
    };
    let mut round = |z| -> Vec<usize> {
        let at = |i: usize| TAU * i as f64 / pieces as f64;
        (0..pieces)
            .map(|i| s.edge(rim(z), at(i), at(i + 1)))
            .collect()
    };
    let (under, over) = (round(low), round(h));
    let walked = |rim: &[usize], forward: bool| -> Uses {
        let mut uses: Vec<_> = rim.iter().map(|&e| (e, forward)).collect();
        if !forward {
            uses.reverse();
        }
        uses
    };
    for corners in &sides {
        s.polygon(corners, 0.);
    }
    let mut open = |face: usize, uses| {
        s.faces[face].loops.push(crate::brep::Loop::new(uses));
    };
    open(5, walked(&over, false));
    if !blind {
        open(4, walked(&under, true));
    }
    if wall {
        let line = Curve::Line {
            origin: [r, 0., low],
            dir: [0., 0., 1.],
        };
        let seam = s.edge(line, 0., h - low);
        let mut uses = vec![(seam, true)];
        uses.extend(walked(&over, true));
        uses.push((seam, false));
        uses.extend(walked(&under, false));
        s.face(
            Surface::Cylinder {
                frame: frame(0.),
                radius: r,
            },
            vec![uses],
        );
        s.faces.last_mut().unwrap().reversed = true;
    }
    if blind && bottom {
        s.face(
            Surface::Plane { frame: frame(low) },
            vec![walked(&under, true)],
        );
    }
    s.build()
}

#[test]
fn a_solid_with_a_face_missing_has_no_volume() {
    let sides = block([0.; 3], [40., 30., 10.]);
    right(&polyhedron(&sides, 0.), 12000., "complete");
    // Top and bottom, and two sides, leave no openness: their area vectors cancel.
    for lost in [&[1][..], &[4, 5], &[0, 1], &[0, 1, 2, 3]] {
        withheld(
            &polyhedron(&without(&sides, lost), 0.),
            &format!("{lost:?}"),
        );
        withheld(
            &drawn_apart(&without(&sides, lost)),
            &format!("apart {lost:?}"),
        );
    }
    let (plate, bore) = (4. * 20. * 20. * 10., PI * 25.);
    right(
        &bored(20., 10., 5., false, true, true),
        plate - bore * 10.,
        "bore",
    );
    withheld(
        &bored(20., 10., 5., false, false, true),
        "bore without its wall",
    );
    right(
        &bored(20., 10., 5., true, true, true),
        plate - bore * 5.,
        "blind",
    );
    withheld(
        &bored(20., 10., 5., true, true, false),
        "blind without its bottom",
    );
}

/// Rims in short pieces: each has another piece close by, but not beside it.
#[test]
fn a_rims_next_piece_does_not_stand_in_for_the_missing_face() {
    let volume = 16000. - PI * 250.;
    right(
        &bored_in(64, 20., 10., 5., false, true, true),
        volume,
        "bore in pieces",
    );
    withheld(
        &bored_in(64, 20., 10., 5., false, false, true),
        "its wall missing",
    );
}

/// Both ends of a block are missing, and strips 3e-5 wide run along all of their rims: the strips'
/// far edges are closer to the rims than edges drawn anew may be, but have their two faces.
#[test]
fn edges_with_two_faces_do_not_stand_in_for_the_missing_one() {
    let (near, far) = (3e-5, 40. - 3e-5);
    let slab = |from, to| block([from, 0., 0.], [to, 30., 10.]);
    let sides = [slab(0., near), slab(near, far), slab(far, 40.)].map(|s| without(&s, &[0, 1]));
    let open = sides.concat();
    let ends = [slab(0., near)[0].clone(), slab(far, 40.)[1].clone()];
    let whole = [&open[..], &ends[..]].concat();
    right(&polyhedron(&whole, 0.), 12000., "whole");
    withheld(&polyhedron(&open, 0.), "without its ends");
}

/// A millionth of a 2 m part is 0.003 mm, as wide as some faces.
#[test]
fn what_is_small_beside_the_part_is_missed_all_the_same() {
    let volume = 4. * 1e6 * 10. - PI * 0.01 * 10.;
    right(
        &bored(1000., 10., 0.1, false, true, true),
        volume,
        "small bore",
    );
    withheld(
        &bored(1000., 10., 0.1, false, false, true),
        "small bore's wall",
    );
    // A step 2 m long loses its riser. The riser's plane runs through the mean of the vertices, so
    // the volume does not move at all: only the area is wrong.
    for (riser, thick) in [(100., 100.), (0.1, 10.), (0.002, 10.), (0.002, 100.)] {
        let y = |y: f64, l: &[[f64; 2]]| l.iter().map(|&[x, z]| [x, y, z]).collect();
        let (w, m, t, top) = (2000., 1000., thick, thick + riser);
        let section = [[0., 0.], [w, 0.], [w, t], [m, t], [m, top], [0., top]];
        let mut faces: Vec<Vec<V3>> = vec![y(0., &section)];
        let mut back = section;
        back.reverse();
        faces.push(y(w, &back));
        for i in 0..6 {
            let ([x, z], [u, v]) = (section[i], section[(i + 1) % 6]);
            faces.push(vec![[x, 0., z], [x, w, z], [u, w, v], [u, 0., v]]);
        }
        let volume = w * (w * t + m * riser);
        let name = format!("riser {riser} on {thick}");
        right(&polyhedron(&faces, 0.), volume, &name);
        let lost = polyhedron(&without(&faces, &[5]), 0.);
        let (open, _) = lost.solid_mass_open_ok(0).unwrap();
        assert!((open - volume).abs() <= 1e-9 * volume, "{name} {open}");
        // One narrower than a millionth of the part can pass. The area it takes along is as small.
        if riser > 0.002 || thick < 100. {
            withheld(&lost, &name);
        } else {
            let (_, area) = polyhedron(&faces, 0.).solid_mass(0).unwrap();
            let (_, got) = lost.solid_mass(0).unwrap();
            assert!((area - got).abs() < 1e-6 * area, "{name} {got}");
        }
    }
}

#[test]
fn a_cavitys_missing_face_withholds_its_volume_and_the_solids() {
    let mut faces = block([0.; 3], [40., 30., 10.]);
    let mut cavity = block([10., 10., 3.], [20., 20., 7.]);
    cavity.iter_mut().for_each(|corners| corners.reverse());
    faces.extend(cavity);
    let part = polyhedron(&faces, 0.);
    right(&part, 11600., "cavity");
    assert!(part.shell_mass(&[6, 7, 8, 9, 10, 11]).is_some());
    let part = polyhedron(&without(&faces, &[10, 11]), 0.);
    withheld(&part, "cavity without two faces");
    assert_eq!(part.shell_mass(&[6, 7, 8, 9]), None);
    let (outer, _) = part.shell_mass(&[0, 1, 2, 3, 4, 5]).unwrap();
    assert!((outer - 12000.).abs() < 1e-9 * outer);
}

#[test]
fn faces_that_share_no_edge_keep_their_volume() {
    let sides = block([0.; 3], [40., 30., 10.]);
    right(&drawn_apart(&sides), 12000., "drawn apart");
    // The top's edges are drawn whole, those of the sides below them in three pieces.
    let mut s = Shell::default();
    for (i, corners) in sides.iter().enumerate() {
        let mut drawn = Vec::new();
        for (k, &a) in corners.iter().enumerate() {
            let b = corners[(k + 1) % 4];
            let at = |t| geom::add(a, geom::scale(geom::sub(b, a), t));
            drawn.push(a);
            if i != 5 && a[2] == 10. && b[2] == 10. {
                drawn.extend([at(0.2), at(0.7)]);
            }
        }
        let n = drawn.len();
        let uses = (0..n).map(|k| s.line(drawn[k], drawn[(k + 1) % n], 0.));
        let uses = uses.collect();
        s.flat([corners[0], corners[1], corners[3]], uses);
        s.lines.clear();
    }
    assert_eq!(s.edges.len(), 24 + 8);
    right(&s.build(), 12000., "one side in pieces");
}

/// A side in many pieces that lie a little beside it: each piece's next is closer to it than the
/// whole side is.
#[test]
fn a_side_in_many_pieces_keeps_the_volume() {
    let mut sides = block([0.; 3], [40., 30., 10.]);
    // The top, its edges drawn whole, lies this far above the sides.
    let off = 1e-7;
    sides[5].iter_mut().for_each(|p| p[2] += off);
    for pieces in [16, 64] {
        let mut s = Shell::default();
        for (i, corners) in sides.iter().enumerate() {
            let mut drawn = Vec::new();
            for (k, &a) in corners.iter().enumerate() {
                let b = corners[(k + 1) % 4];
                let n = if i < 4 && a[2] == 10. && b[2] == 10. {
                    pieces
                } else {
                    1
                };
                let at = |j: i32| geom::scale(geom::sub(b, a), f64::from(j) / f64::from(n));
                drawn.extend((0..n).map(|j| geom::add(a, at(j))));
            }
            let n = drawn.len();
            let uses = (0..n).map(|k| s.line(drawn[k], drawn[(k + 1) % n], 0.));
            let uses = uses.collect();
            s.flat([corners[0], corners[1], corners[3]], uses);
            s.lines.clear();
        }
        let part = s.build();
        let (volume, _) = part
            .solid_mass(0)
            .unwrap_or_else(|| panic!("{pieces} pieces"));
        assert!(
            (volume - 12000.).abs() < 1e-7 * volume,
            "{pieces}: {volume}"
        );
    }
}

/// Cracks between such edges are not a missing face, until they are worth something, whichever way
/// the part is turned.
#[test]
fn cracks_between_edges_drawn_apart_may_not_be_worth_much() {
    let (s, c) = 0.7f64.sin_cos();
    let turned = [[c, -s, 0., 4e2], [0., 0., -1., -7e2], [s, c, 0., 2e2]];
    for (d, refuse) in [(1e-6, false), (8e-5, false), (2e-4, true), (1e-3, true)] {
        let mut faces = block([0.; 3], [40., 30., 10.]);
        faces[5].iter_mut().for_each(|p| p[2] += d);
        let part = drawn_apart(&faces);
        for part in [part.transformed(&turned).unwrap(), part] {
            assert_eq!(part.solid_volume_refused(0), refuse, "{d}");
            if let Some((volume, _)) = part.solid_mass(0) {
                assert!((volume - 12000.).abs() < CRACKS * volume, "{d}");
            }
        }
    }
}

/// A band of a thin bore's wall moves next to no volume, its area vector is nothing, and it is
/// narrow beside its rims.
#[test]
fn a_band_of_a_thin_bore_is_missed_by_its_area() {
    let part = |lost: bool| {
        let (c, radius, half) = (50., 1.5, 0.45);
        let mut s = Shell::default();
        for corners in cube(c) {
            s.polygon(&corners, 0.);
        }
        let levels = [-c, -half, half, c];
        let rims = levels.map(|z| {
            let frame = upright([0., 0., z]);
            s.edge(Curve::Circle { frame, radius }, 0., TAU)
        });
        for i in (0..3).filter(|&i| i != 1 || !lost) {
            let (origin, dir) = ([radius, 0., levels[i]], [0., 0., 1.]);
            let seam = s.edge(Curve::Line { origin, dir }, 0., levels[i + 1] - levels[i]);
            let uses = [
                (seam, true),
                (rims[i + 1], true),
                (seam, false),
                (rims[i], false),
            ];
            let frame = upright([0.; 3]);
            s.face(Surface::Cylinder { frame, radius }, vec![uses.to_vec()]);
            s.faces.last_mut().unwrap().reversed = true;
        }
        // The cube's fifth face is its top, and its last the bottom.
        s.faces[4]
            .loops
            .push(crate::brep::Loop::new(vec![(rims[3], false)]));
        s.faces[5]
            .loops
            .push(crate::brep::Loop::new(vec![(rims[0], true)]));
        s.build()
    };
    right(&part(false), 1e6 - 225. * PI, "bore in three bands");
    withheld(&part(true), "its middle band missing");
}
