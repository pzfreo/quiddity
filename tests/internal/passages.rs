//! Passage cases: for each named part (under `tests/fixtures/parts/passages`, or `parts` for the
//! three shared with other tests), how many passages each passage query finds, and the side
//! counts of the plain passages.

use super::common;

use quiddity::kernel::step::read_step_file;

/// One line per case: part, query (`passages` or `section_passages`), how many it finds and, for
/// `passages`, the side count of each in order; the comment names the case.
const CASES: &str = "\
bda5cdaafd5da2cf.step.gz passages 1 sides 6  # a void open at both ends is a passage
2c0af3620487a54e.step.gz passages 1 sides 4  # a through slot is reported here too and the aggregate resolves it
f95fd8355fc85ad9.step.gz section_passages 1  # a through slot is reported here too and the aggregate resolves it
9aa0594fe5d58396.step.gz section_passages 2  # a passage crossing a slot only in projection survives
73232954e7c3c86d.step.gz passages 0  # the same void with a floor is a pocket and not a passage
11f54768bc1eb573.step.gz passages 0  # a column of material is not a passage
d3cd6da47d6060c7.step.gz section_passages 1  # the side count is the polygon and not a class
cb08119d21ac221b.step.gz section_passages 2  # two passages on one part are reported separately and in order
cb08119d21ac221b.step.gz passages 2 sides 6 6  # two passages on one part are reported separately and in order
bda5cdaafd5da2cf.step.gz passages 1 sides 6  # a passage is a passage at any scale
c95801f37029bad5.step.gz passages 1 sides 6  # a passage is a passage at any scale
2ee4d7dccfb95974.step.gz section_passages 0  # a part with no void has no passages
bda5cdaafd5da2cf.step.gz passages 1 sides 6  # a shared face edge memo does not change the result
73232954e7c3c86d.step.gz passages 0  # a blind void stays a pocket when its floor edge is blended
204731781798cd80.step.gz passages 0  # a blind void stays a pocket when its floor edge is blended
08b66b574052a386.step.gz passages 0  # a blind void stays a pocket when its floor edge is blended
d40c14c70c2184af.step.gz passages 1 sides 3  # the cross section is the corners a consumer can dimension from
33d96aeecda54939.step.gz section_passages 1  # a concave cross section is probed from a point inside it
33d96aeecda54939.step.gz passages 1 sides 8  # a concave cross section is probed from a point inside it
bda5cdaafd5da2cf.step.gz section_passages 1  # a passage records the ring it was built from
cbf157cddc40dff2.step.gz passages 1 sides 4  # a feature cut into a wall partway along does not cap the passage
bda5cdaafd5da2cf.step.gz passages 1 sides 6  # a ledger built from another part is refused rather than answered
72d0772ea60a4a65.step.gz section_passages 1  # six sided passage uses wall run and exact sloped termination planes
72d0772ea60a4a65.step.gz passages 0  # six sided passage uses wall run and exact sloped termination planes
17464a202a5b5fd7.step.gz section_passages 1  # parallel stock ends do not choose oblique passage run[1.0-3]
5346d507416788d6.step.gz section_passages 1  # parallel stock ends do not choose oblique passage run[1.0-4]
f51d82318b003639.step.gz section_passages 1  # parallel stock ends do not choose oblique passage run[1.0-6]
6afac44cb1e392eb.step.gz section_passages 1  # parallel stock ends do not choose oblique passage run[20.0-3]
f17257eeb4e0a698.step.gz section_passages 1  # parallel stock ends do not choose oblique passage run[20.0-4]
3d4668d1ec4e0f31.step.gz section_passages 1  # parallel stock ends do not choose oblique passage run[20.0-6]
85784507e6403f9f.step.gz section_passages 1  # parallel stock ends do not choose oblique passage run[35.0-3]
d5b20c022b0fa27c.step.gz section_passages 1  # parallel stock ends do not choose oblique passage run[35.0-4]
8954ae596563b190.step.gz section_passages 1  # parallel stock ends do not choose oblique passage run[35.0-6]
292f9f50aca6678d.step.gz section_passages 1  # parallel oblique ends survive placement and scale[0.1]
6844abaa9230cb8a.step.gz section_passages 1  # parallel oblique ends survive placement and scale[1.0]
32a9a7f89fea859f.step.gz section_passages 1  # parallel oblique ends survive placement and scale[10.0]
6e559140224f2ca8.step.gz section_passages 0  # oblique parallel end proof does not accept blind void
3d4668d1ec4e0f31.step.gz section_passages 1  # oblique parallel ends survive step round trip
1a4a7c095f4d573d.step.gz section_passages 1  # authored polygonal passages cover distinct planar terminations[wedge0-expected0-3]
09c54c18f4af128c.step.gz section_passages 1  # authored polygonal passages cover distinct planar terminations[wedge0-expected0-4]
c663e077f79429de.step.gz section_passages 1  # authored polygonal passages cover distinct planar terminations[wedge0-expected0-6]
8601b07cf2058a6b.step.gz section_passages 1  # authored polygonal passages cover distinct planar terminations[wedge1-expected1-3]
0da4a7dfde8122ed.step.gz section_passages 1  # authored polygonal passages cover distinct planar terminations[wedge1-expected1-4]
c11aac023c612183.step.gz section_passages 1  # authored polygonal passages cover distinct planar terminations[wedge1-expected1-6]
72d0772ea60a4a65.step.gz section_passages 1  # sloped passage is covariant and scale preserves end gradients
ef7511a156a123e8.step.gz section_passages 1  # sloped passage is covariant and scale preserves end gradients
a40951ea2d123a1e.step.gz section_passages 1  # sloped passage is covariant and scale preserves end gradients
d92a3e152e2f44a2.step.gz section_passages 1  # sloped passage is covariant and scale preserves end gradients
5de2f3d6ff944311.step.gz section_passages 2  # sloped passages preserve compound multiplicity and presentation order
2e36b4652255c381.step.gz section_passages 1  # sloped passage survives step round trip
f95fd8355fc85ad9.step.gz section_passages 1  # public nested schema and json shape
f95fd8355fc85ad9.step.gz passages 1 sides 4  # aggregate has one rich authority
7eeaa4d6569bae3e.step.gz passages 0  # oblique passage is rich only and keeps exact wall ownership
1b4ddf14bfc95d95.step.gz passages 0  # free axis line sections preserve complete wall cycles[triangle]
03ecb7557ac429a0.step.gz passages 0  # free axis line sections preserve complete wall cycles[hexagon]
6047e513036f5729.step.gz passages 0  # free axis line sections preserve complete wall cycles[concave-u]
a0189c7562f7141f.step.gz section_passages 2  # material classification reads each graph authorized solid not the compound
cd9bbcd2c10aaca0.step.gz section_passages 1  # full discovery accepts one junction split into collinear occurrences
e83a65c67ff61740.step.gz section_passages 1  # oblique passage step round trip preserves schema and wall count
6d8e03ddae99dbd0.step.gz section_passages 1  # whole occurrence serialization displacement refuses before evidence
323fd5bdd9e04049.step.gz section_passages 1  # free axis rectangle is an oriented slot[17.0]
71a73197cb9b96c4.step.gz section_passages 1  # free axis rectangle is an oriented slot[30.0]
6070bb69c069d0ea.step.gz section_passages 1  # free axis rectangle is an oriented slot[45.0]
fb3320ee419f033b.step.gz section_passages 1  # public record accepts serialized frame after arbitrary rigid transform[17-41]
ffbc505352a15100.step.gz section_passages 1  # public record accepts serialized frame after arbitrary rigid transform[49-23]
e74a28b592b0779c.step.gz section_passages 1  # public record accepts serialized frame after arbitrary rigid transform[73-67]
7802ff06fec22161.step.gz section_passages 3  # oriented slot semantic golden
bda5cdaafd5da2cf.step.gz passages 1 sides 6  # records are frozen and json serializable
bda5cdaafd5da2cf.step.gz passages 1 sides 6  # every record type is actually exercised
78cad3d7476afb70.step.gz section_passages 0  # writing claims changes nothing about the records
ce30ea612029f8ba.step.gz section_passages 0  # writing claims changes nothing about the records
63eb54cc99e74641.step.gz section_passages 0  # writing claims changes nothing about the records
333674e82da34d66.step.gz section_passages 0  # writing claims changes nothing about the records
825aec526c690833.step.gz section_passages 0  # writing claims changes nothing about the records
3aa3fee8a5ce2624.step.gz section_passages 0  # writing claims changes nothing about the records
c7ee6c53ea0011e7.step.gz section_passages 0  # writing claims changes nothing about the records
236ea4cc9bd6bfe4.step.gz section_passages 0  # writing claims changes nothing about the records
04aec2096ae6ebfa.step.gz section_passages 0  # writing claims changes nothing about the records
c31caa7ecbb2d309.step.gz section_passages 1  # writing claims changes nothing about the records
97c1f9960ddab64f.step.gz section_passages 0  # writing claims changes nothing about the records
9683f6213a4aa5bd.step.gz section_passages 0  # writing claims changes nothing about the records
63fe3fe242437c92.step.gz section_passages 0  # writing claims changes nothing about the records
ee52f5590e82077a.step.gz section_passages 0  # writing claims changes nothing about the records
7802ff06fec22161.step.gz section_passages 3  # writing claims changes nothing about the records
d8902ad04466ddf4.step.gz section_passages 0  # writing claims changes nothing about the records
ecafad7c9184d591.step.gz section_passages 0  # writing claims changes nothing about the records
54fe727555b63158.step.gz section_passages 0  # writing claims changes nothing about the records
6a7aea155806fc7c.step.gz section_passages 0  # writing claims changes nothing about the records
7edb959cec898e4b.step.gz section_passages 0  # writing claims changes nothing about the records
1ca728fa59ffe247.step.gz section_passages 0  # writing claims changes nothing about the records
b4955f88525ea716.step.gz section_passages 0  # writing claims changes nothing about the records
4e090fe361c883ac.step.gz section_passages 0  # writing claims changes nothing about the records
786005dcbc3b0bea.step.gz section_passages 0  # writing claims changes nothing about the records
12a159d1bdde516d.step.gz section_passages 0  # writing claims changes nothing about the records
644f8fd20345b417.step.gz section_passages 0  # writing claims changes nothing about the records
016c60d49a52fa18.step.gz section_passages 0  # writing claims changes nothing about the records
4ee8cff9e649797a.step.gz section_passages 4  # writing claims changes nothing about the records
db2a94e90c161b1c.step.gz section_passages 0  # writing claims changes nothing about the records
72dedc5a3f0d0458.step.gz section_passages 0  # writing claims changes nothing about the records
eb339e6d45fbdde0.step.gz section_passages 0  # writing claims changes nothing about the records
a5e326b90e286723.step.gz section_passages 3  # writing claims changes nothing about the records
52c28c694ef89625.step.gz section_passages 0  # writing claims changes nothing about the records
0a3141da4c6d054d.step.gz section_passages 0  # writing claims changes nothing about the records
bda5cdaafd5da2cf.step.gz passages 1 sides 6  # every recogniser taking face edges actually consults it
78cad3d7476afb70.step.gz passages 0  # all existing golden polygonal recess records round trip
ce30ea612029f8ba.step.gz passages 0  # all existing golden polygonal recess records round trip
63eb54cc99e74641.step.gz passages 0  # all existing golden polygonal recess records round trip
acc8819c5ab11f7a.step.gz passages 0  # all existing golden polygonal recess records round trip
825aec526c690833.step.gz passages 0  # all existing golden polygonal recess records round trip
3aa3fee8a5ce2624.step.gz passages 0  # all existing golden polygonal recess records round trip
c7ee6c53ea0011e7.step.gz passages 0  # all existing golden polygonal recess records round trip
236ea4cc9bd6bfe4.step.gz passages 0  # all existing golden polygonal recess records round trip
04aec2096ae6ebfa.step.gz passages 0  # all existing golden polygonal recess records round trip
c31caa7ecbb2d309.step.gz passages 1 sides 6  # all existing golden polygonal recess records round trip
97c1f9960ddab64f.step.gz passages 0  # all existing golden polygonal recess records round trip
9683f6213a4aa5bd.step.gz passages 0  # all existing golden polygonal recess records round trip
63fe3fe242437c92.step.gz passages 0  # all existing golden polygonal recess records round trip
ee52f5590e82077a.step.gz passages 0  # all existing golden polygonal recess records round trip
7802ff06fec22161.step.gz passages 3 sides 4 4 4  # all existing golden polygonal recess records round trip
d8902ad04466ddf4.step.gz passages 0  # all existing golden polygonal recess records round trip
ecafad7c9184d591.step.gz passages 0  # all existing golden polygonal recess records round trip
54fe727555b63158.step.gz passages 0  # all existing golden polygonal recess records round trip
8a89923d391185b3.step.gz passages 0  # all existing golden polygonal recess records round trip
7edb959cec898e4b.step.gz passages 0  # all existing golden polygonal recess records round trip
1ca728fa59ffe247.step.gz passages 0  # all existing golden polygonal recess records round trip
b4955f88525ea716.step.gz passages 0  # all existing golden polygonal recess records round trip
4e090fe361c883ac.step.gz passages 0  # all existing golden polygonal recess records round trip
786005dcbc3b0bea.step.gz passages 0  # all existing golden polygonal recess records round trip
12a159d1bdde516d.step.gz passages 0  # all existing golden polygonal recess records round trip
644f8fd20345b417.step.gz passages 0  # all existing golden polygonal recess records round trip
016c60d49a52fa18.step.gz passages 0  # all existing golden polygonal recess records round trip
4ee8cff9e649797a.step.gz passages 4 sides 4 4 4 4  # all existing golden polygonal recess records round trip
a9d8d5dc3cb3844a.step.gz passages 0  # all existing golden polygonal recess records round trip
72dedc5a3f0d0458.step.gz passages 0  # all existing golden polygonal recess records round trip
ce379caf6a4f0096.step.gz passages 0  # all existing golden polygonal recess records round trip
d1e7291a1ee81543.step.gz passages 3 sides 4 4 4  # all existing golden polygonal recess records round trip
52c28c694ef89625.step.gz passages 0  # all existing golden polygonal recess records round trip
0a3141da4c6d054d.step.gz passages 0  # all existing golden polygonal recess records round trip
";

#[test]
fn passage_cases() {
    let cases: Vec<&str> = CASES.lines().filter(|l| !l.trim().is_empty()).collect();
    let problems = common::parallel::map(&cases, |line| {
        let (fields, case) = line.split_once("  # ").unwrap();
        let fields: Vec<&str> = fields.split_whitespace().collect();
        let parts = common::fixtures().join("parts");
        let path = parts.join("passages").join(fields[0]);
        let path = if path.exists() {
            path
        } else {
            parts.join(fields[0])
        };
        let part = read_step_file(&path).unwrap();
        let count: usize = fields[2].parse().unwrap();
        let got = match fields[1] {
            "passages" => {
                let found = quiddity::recognise_passages(&part);
                let sides: Vec<String> = found.iter().map(|p| p.sides.to_string()).collect();
                let want: Vec<&str> = fields.get(4..).unwrap_or_default().to_vec();
                if sides != want {
                    return Some(format!(
                        "{case} ({}): sides {sides:?}, want {want:?}",
                        fields[0]
                    ));
                }
                found.len()
            }
            "section_passages" => quiddity::recognise_section_passages(&part)
                .unwrap_or_else(|e| panic!("{case}: {e}"))
                .len(),
            other => panic!("unknown query {other}"),
        };
        (got != count).then(|| format!("{case} ({}): {} {got}, want {count}", fields[0], fields[1]))
    });
    let problems: Vec<String> = problems.into_iter().flatten().collect();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn a_ring_whose_walls_face_out_never_reaches_the_void_probe() {
    use quiddity::features::Context;
    use quiddity::features::section_passages::{VOID_PROBES, section_ring_proposals};
    // tools/make_inclined_pocket_fixtures.py: an inclined blind pocket in a block, and the same
    // part with four bores through the block along x. The block's outer faces form two rings,
    // one around z and one around y, whose walls all face out of them. Probing either integrates
    // the whole block, and on the bored part along lines that run down the bores (#474).
    let dir = common::fixtures().join("inclined_pocket");
    let mut found = Vec::new();
    for file in [
        "inclined_polygon_pocket.step.gz",
        "inclined_polygon_pocket_four_bores.step.gz",
    ] {
        let part = read_step_file(&dir.join(file)).unwrap();
        VOID_PROBES.with(|count| count.set(0));
        let proposals = section_ring_proposals(&Context::new(&part)).unwrap();
        found.push((
            file,
            proposals.len(),
            VOID_PROBES.with(std::cell::Cell::get),
        ));
    }
    // Neither part has a through ring. Both outer rings used to reach the probe on each part (2
    // probes, no proposal); the walls' senses now refuse them first, with the same answer.
    for &(file, proposals, probes) in &found {
        assert_eq!((proposals, probes), (0, 0), "{file}: {found:?}");
    }
}
