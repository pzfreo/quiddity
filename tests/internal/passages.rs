//! Passage cases: for each named part (under `tests/fixtures/parts/passages`), how many passages each
//! passage query finds, and the side counts of the plain passages.

use super::common;

use quiddity::kernel::step::read_step_file;

/// One line per case: part, query (`passages` or `section_passages`), how many it finds and, for
/// `passages`, the side count of each in order; the comment names the case.
const CASES: &str = "\
bda5cdaafd5da2cf.step.gz passages 1 sides 6  # test_a_void_open_at_both_ends_is_a_passage
2c0af3620487a54e.step.gz passages 1 sides 4  # test_a_through_slot_is_reported_here_too_and_the_aggregate_resolves_it
f95fd8355fc85ad9.step.gz section_passages 1  # test_a_through_slot_is_reported_here_too_and_the_aggregate_resolves_it
9aa0594fe5d58396.step.gz section_passages 2  # test_a_passage_crossing_a_slot_only_in_projection_survives
73232954e7c3c86d.step.gz passages 0  # test_the_same_void_with_a_floor_is_a_pocket_and_not_a_passage
11f54768bc1eb573.step.gz passages 0  # test_a_column_of_material_is_not_a_passage
d3cd6da47d6060c7.step.gz section_passages 1  # test_the_side_count_is_the_polygon_and_not_a_class
cb08119d21ac221b.step.gz section_passages 2  # test_two_passages_on_one_part_are_reported_separately_and_in_order
cb08119d21ac221b.step.gz passages 2 sides 6 6  # test_two_passages_on_one_part_are_reported_separately_and_in_order
bda5cdaafd5da2cf.step.gz passages 1 sides 6  # test_a_passage_is_a_passage_at_any_scale
c95801f37029bad5.step.gz passages 1 sides 6  # test_a_passage_is_a_passage_at_any_scale
2ee4d7dccfb95974.step.gz section_passages 0  # test_a_part_with_no_void_has_no_passages
bda5cdaafd5da2cf.step.gz passages 1 sides 6  # test_a_shared_face_edge_memo_does_not_change_the_result
73232954e7c3c86d.step.gz passages 0  # test_a_blind_void_stays_a_pocket_when_its_floor_edge_is_blended
204731781798cd80.step.gz passages 0  # test_a_blind_void_stays_a_pocket_when_its_floor_edge_is_blended
08b66b574052a386.step.gz passages 0  # test_a_blind_void_stays_a_pocket_when_its_floor_edge_is_blended
d40c14c70c2184af.step.gz passages 1 sides 3  # test_the_cross_section_is_the_corners_a_consumer_can_dimension_from
33d96aeecda54939.step.gz section_passages 1  # test_a_concave_cross_section_is_probed_from_a_point_inside_it
33d96aeecda54939.step.gz passages 1 sides 8  # test_a_concave_cross_section_is_probed_from_a_point_inside_it
bda5cdaafd5da2cf.step.gz section_passages 1  # test_a_passage_records_the_ring_it_was_built_from
cbf157cddc40dff2.step.gz passages 1 sides 4  # test_a_feature_cut_into_a_wall_partway_along_does_not_cap_the_passage
bda5cdaafd5da2cf.step.gz passages 1 sides 6  # test_a_ledger_built_from_another_part_is_refused_rather_than_answered
72d0772ea60a4a65.step.gz section_passages 1  # test_six_sided_passage_uses_wall_run_and_exact_sloped_termination_planes
72d0772ea60a4a65.step.gz passages 0  # test_six_sided_passage_uses_wall_run_and_exact_sloped_termination_planes
17464a202a5b5fd7.step.gz section_passages 1  # test_parallel_stock_ends_do_not_choose_oblique_passage_run[1.0-3]
5346d507416788d6.step.gz section_passages 1  # test_parallel_stock_ends_do_not_choose_oblique_passage_run[1.0-4]
f51d82318b003639.step.gz section_passages 1  # test_parallel_stock_ends_do_not_choose_oblique_passage_run[1.0-6]
6afac44cb1e392eb.step.gz section_passages 1  # test_parallel_stock_ends_do_not_choose_oblique_passage_run[20.0-3]
f17257eeb4e0a698.step.gz section_passages 1  # test_parallel_stock_ends_do_not_choose_oblique_passage_run[20.0-4]
3d4668d1ec4e0f31.step.gz section_passages 1  # test_parallel_stock_ends_do_not_choose_oblique_passage_run[20.0-6]
85784507e6403f9f.step.gz section_passages 1  # test_parallel_stock_ends_do_not_choose_oblique_passage_run[35.0-3]
d5b20c022b0fa27c.step.gz section_passages 1  # test_parallel_stock_ends_do_not_choose_oblique_passage_run[35.0-4]
8954ae596563b190.step.gz section_passages 1  # test_parallel_stock_ends_do_not_choose_oblique_passage_run[35.0-6]
292f9f50aca6678d.step.gz section_passages 1  # test_parallel_oblique_ends_survive_placement_and_scale[0.1]
6844abaa9230cb8a.step.gz section_passages 1  # test_parallel_oblique_ends_survive_placement_and_scale[1.0]
32a9a7f89fea859f.step.gz section_passages 1  # test_parallel_oblique_ends_survive_placement_and_scale[10.0]
6e559140224f2ca8.step.gz section_passages 0  # test_oblique_parallel_end_proof_does_not_accept_blind_void
3d4668d1ec4e0f31.step.gz section_passages 1  # test_oblique_parallel_ends_survive_step_round_trip
1a4a7c095f4d573d.step.gz section_passages 1  # test_authored_polygonal_passages_cover_distinct_planar_terminations[wedge0-expected0-3]
09c54c18f4af128c.step.gz section_passages 1  # test_authored_polygonal_passages_cover_distinct_planar_terminations[wedge0-expected0-4]
c663e077f79429de.step.gz section_passages 1  # test_authored_polygonal_passages_cover_distinct_planar_terminations[wedge0-expected0-6]
8601b07cf2058a6b.step.gz section_passages 1  # test_authored_polygonal_passages_cover_distinct_planar_terminations[wedge1-expected1-3]
0da4a7dfde8122ed.step.gz section_passages 1  # test_authored_polygonal_passages_cover_distinct_planar_terminations[wedge1-expected1-4]
c11aac023c612183.step.gz section_passages 1  # test_authored_polygonal_passages_cover_distinct_planar_terminations[wedge1-expected1-6]
72d0772ea60a4a65.step.gz section_passages 1  # test_sloped_passage_is_covariant_and_scale_preserves_end_gradients
ef7511a156a123e8.step.gz section_passages 1  # test_sloped_passage_is_covariant_and_scale_preserves_end_gradients
a40951ea2d123a1e.step.gz section_passages 1  # test_sloped_passage_is_covariant_and_scale_preserves_end_gradients
d92a3e152e2f44a2.step.gz section_passages 1  # test_sloped_passage_is_covariant_and_scale_preserves_end_gradients
5de2f3d6ff944311.step.gz section_passages 2  # test_sloped_passages_preserve_compound_multiplicity_and_presentation_order
2e36b4652255c381.step.gz section_passages 1  # test_sloped_passage_survives_step_round_trip
f95fd8355fc85ad9.step.gz section_passages 1  # test_public_nested_schema_and_json_shape
f95fd8355fc85ad9.step.gz passages 1 sides 4  # test_aggregate_has_one_rich_authority
7eeaa4d6569bae3e.step.gz passages 0  # test_oblique_passage_is_rich_only_and_keeps_exact_wall_ownership
1b4ddf14bfc95d95.step.gz passages 0  # test_free_axis_line_sections_preserve_complete_wall_cycles[triangle]
03ecb7557ac429a0.step.gz passages 0  # test_free_axis_line_sections_preserve_complete_wall_cycles[hexagon]
6047e513036f5729.step.gz passages 0  # test_free_axis_line_sections_preserve_complete_wall_cycles[concave-u]
a0189c7562f7141f.step.gz section_passages 2  # test_material_classification_reads_each_graph_authorized_solid_not_the_compound
cd9bbcd2c10aaca0.step.gz section_passages 1  # test_full_discovery_accepts_one_junction_split_into_collinear_occurrences
e83a65c67ff61740.step.gz section_passages 1  # test_oblique_passage_step_round_trip_preserves_schema_and_wall_count
6d8e03ddae99dbd0.step.gz section_passages 1  # test_whole_occurrence_serialization_displacement_refuses_before_evidence
323fd5bdd9e04049.step.gz section_passages 1  # test_free_axis_rectangle_is_an_oriented_slot[17.0]
71a73197cb9b96c4.step.gz section_passages 1  # test_free_axis_rectangle_is_an_oriented_slot[30.0]
6070bb69c069d0ea.step.gz section_passages 1  # test_free_axis_rectangle_is_an_oriented_slot[45.0]
fb3320ee419f033b.step.gz section_passages 1  # test_public_record_accepts_serialized_frame_after_arbitrary_rigid_transform[17-41]
ffbc505352a15100.step.gz section_passages 1  # test_public_record_accepts_serialized_frame_after_arbitrary_rigid_transform[49-23]
e74a28b592b0779c.step.gz section_passages 1  # test_public_record_accepts_serialized_frame_after_arbitrary_rigid_transform[73-67]
7802ff06fec22161.step.gz section_passages 3  # test_oriented_slot_semantic_golden
bda5cdaafd5da2cf.step.gz passages 1 sides 6  # test_records_are_frozen_and_json_serializable
bda5cdaafd5da2cf.step.gz passages 1 sides 6  # test_every_record_type_is_actually_exercised
78cad3d7476afb70.step.gz section_passages 0  # test_writing_claims_changes_nothing_about_the_records
ce30ea612029f8ba.step.gz section_passages 0  # test_writing_claims_changes_nothing_about_the_records
63eb54cc99e74641.step.gz section_passages 0  # test_writing_claims_changes_nothing_about_the_records
333674e82da34d66.step.gz section_passages 0  # test_writing_claims_changes_nothing_about_the_records
825aec526c690833.step.gz section_passages 0  # test_writing_claims_changes_nothing_about_the_records
3aa3fee8a5ce2624.step.gz section_passages 0  # test_writing_claims_changes_nothing_about_the_records
c7ee6c53ea0011e7.step.gz section_passages 0  # test_writing_claims_changes_nothing_about_the_records
236ea4cc9bd6bfe4.step.gz section_passages 0  # test_writing_claims_changes_nothing_about_the_records
04aec2096ae6ebfa.step.gz section_passages 0  # test_writing_claims_changes_nothing_about_the_records
c31caa7ecbb2d309.step.gz section_passages 1  # test_writing_claims_changes_nothing_about_the_records
97c1f9960ddab64f.step.gz section_passages 0  # test_writing_claims_changes_nothing_about_the_records
9683f6213a4aa5bd.step.gz section_passages 0  # test_writing_claims_changes_nothing_about_the_records
63fe3fe242437c92.step.gz section_passages 0  # test_writing_claims_changes_nothing_about_the_records
ee52f5590e82077a.step.gz section_passages 0  # test_writing_claims_changes_nothing_about_the_records
7802ff06fec22161.step.gz section_passages 3  # test_writing_claims_changes_nothing_about_the_records
d8902ad04466ddf4.step.gz section_passages 0  # test_writing_claims_changes_nothing_about_the_records
ecafad7c9184d591.step.gz section_passages 0  # test_writing_claims_changes_nothing_about_the_records
54fe727555b63158.step.gz section_passages 0  # test_writing_claims_changes_nothing_about_the_records
6a7aea155806fc7c.step.gz section_passages 0  # test_writing_claims_changes_nothing_about_the_records
7edb959cec898e4b.step.gz section_passages 0  # test_writing_claims_changes_nothing_about_the_records
1ca728fa59ffe247.step.gz section_passages 0  # test_writing_claims_changes_nothing_about_the_records
b4955f88525ea716.step.gz section_passages 0  # test_writing_claims_changes_nothing_about_the_records
4e090fe361c883ac.step.gz section_passages 0  # test_writing_claims_changes_nothing_about_the_records
786005dcbc3b0bea.step.gz section_passages 0  # test_writing_claims_changes_nothing_about_the_records
12a159d1bdde516d.step.gz section_passages 0  # test_writing_claims_changes_nothing_about_the_records
644f8fd20345b417.step.gz section_passages 0  # test_writing_claims_changes_nothing_about_the_records
016c60d49a52fa18.step.gz section_passages 0  # test_writing_claims_changes_nothing_about_the_records
4ee8cff9e649797a.step.gz section_passages 4  # test_writing_claims_changes_nothing_about_the_records
db2a94e90c161b1c.step.gz section_passages 0  # test_writing_claims_changes_nothing_about_the_records
72dedc5a3f0d0458.step.gz section_passages 0  # test_writing_claims_changes_nothing_about_the_records
eb339e6d45fbdde0.step.gz section_passages 0  # test_writing_claims_changes_nothing_about_the_records
a5e326b90e286723.step.gz section_passages 3  # test_writing_claims_changes_nothing_about_the_records
52c28c694ef89625.step.gz section_passages 0  # test_writing_claims_changes_nothing_about_the_records
0a3141da4c6d054d.step.gz section_passages 0  # test_writing_claims_changes_nothing_about_the_records
bda5cdaafd5da2cf.step.gz passages 1 sides 6  # test_every_recogniser_taking_face_edges_actually_consults_it
78cad3d7476afb70.step.gz passages 0  # test_all_existing_golden_polygonal_recess_records_round_trip
ce30ea612029f8ba.step.gz passages 0  # test_all_existing_golden_polygonal_recess_records_round_trip
63eb54cc99e74641.step.gz passages 0  # test_all_existing_golden_polygonal_recess_records_round_trip
acc8819c5ab11f7a.step.gz passages 0  # test_all_existing_golden_polygonal_recess_records_round_trip
825aec526c690833.step.gz passages 0  # test_all_existing_golden_polygonal_recess_records_round_trip
3aa3fee8a5ce2624.step.gz passages 0  # test_all_existing_golden_polygonal_recess_records_round_trip
c7ee6c53ea0011e7.step.gz passages 0  # test_all_existing_golden_polygonal_recess_records_round_trip
236ea4cc9bd6bfe4.step.gz passages 0  # test_all_existing_golden_polygonal_recess_records_round_trip
04aec2096ae6ebfa.step.gz passages 0  # test_all_existing_golden_polygonal_recess_records_round_trip
c31caa7ecbb2d309.step.gz passages 1 sides 6  # test_all_existing_golden_polygonal_recess_records_round_trip
97c1f9960ddab64f.step.gz passages 0  # test_all_existing_golden_polygonal_recess_records_round_trip
9683f6213a4aa5bd.step.gz passages 0  # test_all_existing_golden_polygonal_recess_records_round_trip
63fe3fe242437c92.step.gz passages 0  # test_all_existing_golden_polygonal_recess_records_round_trip
ee52f5590e82077a.step.gz passages 0  # test_all_existing_golden_polygonal_recess_records_round_trip
7802ff06fec22161.step.gz passages 3 sides 4 4 4  # test_all_existing_golden_polygonal_recess_records_round_trip
d8902ad04466ddf4.step.gz passages 0  # test_all_existing_golden_polygonal_recess_records_round_trip
ecafad7c9184d591.step.gz passages 0  # test_all_existing_golden_polygonal_recess_records_round_trip
54fe727555b63158.step.gz passages 0  # test_all_existing_golden_polygonal_recess_records_round_trip
8a89923d391185b3.step.gz passages 0  # test_all_existing_golden_polygonal_recess_records_round_trip
7edb959cec898e4b.step.gz passages 0  # test_all_existing_golden_polygonal_recess_records_round_trip
1ca728fa59ffe247.step.gz passages 0  # test_all_existing_golden_polygonal_recess_records_round_trip
b4955f88525ea716.step.gz passages 0  # test_all_existing_golden_polygonal_recess_records_round_trip
4e090fe361c883ac.step.gz passages 0  # test_all_existing_golden_polygonal_recess_records_round_trip
786005dcbc3b0bea.step.gz passages 0  # test_all_existing_golden_polygonal_recess_records_round_trip
12a159d1bdde516d.step.gz passages 0  # test_all_existing_golden_polygonal_recess_records_round_trip
644f8fd20345b417.step.gz passages 0  # test_all_existing_golden_polygonal_recess_records_round_trip
016c60d49a52fa18.step.gz passages 0  # test_all_existing_golden_polygonal_recess_records_round_trip
4ee8cff9e649797a.step.gz passages 4 sides 4 4 4 4  # test_all_existing_golden_polygonal_recess_records_round_trip
a9d8d5dc3cb3844a.step.gz passages 0  # test_all_existing_golden_polygonal_recess_records_round_trip
72dedc5a3f0d0458.step.gz passages 0  # test_all_existing_golden_polygonal_recess_records_round_trip
ce379caf6a4f0096.step.gz passages 0  # test_all_existing_golden_polygonal_recess_records_round_trip
d1e7291a1ee81543.step.gz passages 3 sides 4 4 4  # test_all_existing_golden_polygonal_recess_records_round_trip
52c28c694ef89625.step.gz passages 0  # test_all_existing_golden_polygonal_recess_records_round_trip
0a3141da4c6d054d.step.gz passages 0  # test_all_existing_golden_polygonal_recess_records_round_trip
";

#[test]
fn passage_cases() {
    let cases: Vec<&str> = CASES.lines().filter(|l| !l.trim().is_empty()).collect();
    let problems = common::parallel::map(&cases, |line| {
        let (fields, case) = line.split_once("  # ").unwrap();
        let fields: Vec<&str> = fields.split_whitespace().collect();
        let part =
            read_step_file(&common::fixtures().join("parts/passages").join(fields[0])).unwrap();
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
