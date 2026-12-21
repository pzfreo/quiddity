//! Non-standard geometry from BREPBench (kentron 0.24 and Aetheris), #789.

use haecceity::read_step;
use std::f64::consts::PI;

const SPHERE: &str = include_str!("fixtures/q789/sphere-hollowed.step");
const BOX: &str = include_str!("fixtures/q789/box-hollowed.step");

#[cfg(feature = "manifest")]
mod manifest {
    use super::BOX;
    use haecceity::step::{
        StepFile,
        manifest::{Manifest, ScanOptions, scan},
    };
    use std::io::Cursor;

    const TRANSLATED: &str = include_str!("../../../tests/fixtures/prismatic_translated.step");

    fn check_scan(source: &str) -> Manifest {
        let whole = StepFile::read(source.as_bytes()).unwrap();
        let options = ScanOptions::default()
            .with_chunk_size(7)
            .with_no_product_hashes(true);
        let m = scan(Cursor::new(source.as_bytes()), &options).unwrap();
        assert!(m.refusals.is_empty());
        assert_eq!(m.assemblies, whole.assemblies);
        assert_eq!(m.products.len(), whole.parts.len());
        for (p, d) in m.products.iter().zip(&whole.parts) {
            assert_eq!(p.product_definition, d.product_definition);
            assert_eq!(p.shape, d.shape);
            assert_eq!(p.name, d.name);
            assert_eq!(p.product_id, d.product_id);
            assert_eq!(p.faces, d.faces);
            assert_eq!(p.edge_count as usize, d.edges.len());
            let instances = m.instances.iter().filter(|i| i.product == p.id);
            assert_eq!(instances.clone().count(), d.placements.len());
            for (i, placement) in instances.zip(&d.placements) {
                for (got, want) in i
                    .placement
                    .into_iter()
                    .flatten()
                    .zip(placement.placement.into_iter().flatten())
                {
                    assert!((got - want).abs() <= 1e-12 * want.abs(), "{got} vs {want}");
                }
            }
        }
        m
    }

    // Duplicate this fixture's DATA records with disjoint IDs. Its only
    // '#' characters in DATA are instance numbers and references.
    fn cross_style(change: (&str, &str), reverse: bool, mdgpr: bool) {
        use std::fmt::Write;
        let (header, rest) = TRANSLATED.split_once("DATA;").unwrap();
        let (first, end) = rest.split_once("ENDSEC;").unwrap();
        let mut pieces = first.split('#');
        let mut second = pieces.next().unwrap().to_owned();
        for piece in pieces {
            let n = piece.bytes().take_while(u8::is_ascii_digit).count();
            let id = piece[..n].parse::<u32>().unwrap();
            write!(second, "#{}{}", id + 1000, &piece[n..]).unwrap();
        }
        let mut data = format!("{first}{second}");
        let (items, styled, face) = if reverse {
            ("(#1011,#1033)", "(#1011,#1033,#901)", 35)
        } else {
            ("(#11,#33)", "(#11,#33,#901)", 1035)
        };
        assert!(data.contains(items) && data.contains(change.0));
        data = data.replace(items, styled).replace(change.0, change.1);
        let drawing = if mdgpr {
            "#909 = MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION('',(#901),#699);"
        } else {
            ""
        };
        let m = check_scan(&format!(
            "{header}DATA;{data}
#901 = STYLED_ITEM('',(#902),#{face});
{drawing}
#902 = PRESENTATION_STYLE_ASSIGNMENT((#903));
#903 = SURFACE_STYLE_USAGE(.BOTH.,#904);
#904 = SURFACE_SIDE_STYLE('',(#905));
#905 = SURFACE_STYLE_FILL_AREA(#906);
#906 = FILL_AREA_STYLE('',(#907));
#907 = FILL_AREA_STYLE_COLOUR('',#908);
#908 = COLOUR_RGB('',0.5,0.5,0.5);
ENDSEC;{end}"
        ));
        assert_eq!(m.products.len(), 2);
        assert!(m.products.iter().all(|p| p.faces.len() == 10));
    }

    const UNKNOWN_BOUND: (&str, &str) = ("FACE_BOUND('',#37,.F.)", "FACE_BOUND('',#37,.U.)");

    #[test]
    fn cross_style_u() {
        cross_style(UNKNOWN_BOUND, false, false);
    }

    #[test]
    fn cross_style_u_rev() {
        cross_style(
            ("FACE_BOUND('',#1037,.F.)", "FACE_BOUND('',#1037,.U.)"),
            true,
            false,
        );
    }

    #[test]
    fn cross_style_u_mdgpr() {
        cross_style(UNKNOWN_BOUND, false, true);
    }

    #[test]
    fn cross_style_blank() {
        cross_style(
            (
                "ORIENTED_EDGE('',*,*,#39,.F.)",
                "ORIENTED_EDGE('',,*,#39,.F.)",
            ),
            false,
            false,
        );
    }

    #[test]
    fn plain_void_manifest_matches_whole_file() {
        let m = check_scan(BOX);
        assert_eq!(m.products.len(), 1);
        assert_eq!(m.instances.len(), 1);
        assert_eq!(m.instances[0].product, m.products[0].id);
        assert!(m.instances[0].path.is_empty());
    }

    #[test]
    fn plain_void_wrapper_respects_omitted_ids() {
        // The placement document ends at #321 but still references #322.
        let source = BOX.replace(
            "#319 =",
            "#320 = SHAPE_DEFINITION_REPRESENTATION(#322,#321);
#321 = SHAPE_REPRESENTATION('',(#18),#14);
#322 = PROPERTY_DEFINITION('','',#323);
#323 = SHAPE_ASPECT('hole','',#9,.F.);
#319 =",
        );
        assert_ne!(source, BOX);
        assert_eq!(check_scan(&source).products[0].faces.len(), 12);
    }

    fn check_translation(source: &str) {
        assert_ne!(source, TRANSLATED);
        let m = check_scan(source);
        assert_eq!(m.instances.len(), 1);
        for (row, want) in m.instances[0].placement.iter().zip([13., -7., 5.]) {
            assert!((row[3] - want).abs() <= 1e-12 * want.abs());
        }
    }

    fn check_refusal(source: &str, cause: &str) {
        let bytes = source.as_bytes();
        let reason = StepFile::read(bytes).err().unwrap().to_string();
        assert!(reason.contains(cause), "{reason}");
        let error = scan(Cursor::new(bytes), &ScanOptions::default())
            .expect_err("scan accepted a lost shape dependency");
        assert_eq!(error.to_string(), reason);
    }

    #[test]
    fn dropped_face_point_matches_whole_read() {
        let point = "#41 = CARTESIAN_POINT('',(-20.,-13.,10.))";
        let broken = "#41 = CARTESIAN_POINT('',(-20.,'a',10.))";
        check_refusal(
            &TRANSLATED.replace(point, broken),
            "#41 CARTESIAN_POINT was dropped",
        );
        check_translation(&TRANSLATED.replace(point, "#41 = CARTESIAN_POINT('',(-20,-13,10))"));
        check_translation(&TRANSLATED.replace(
            "#709 =",
            &format!("{};\n#709 =", broken.replace("#41", "#710")),
        ));
    }

    mod record {
        use super::*;

        macro_rules! refused {
            ($test:ident, $old:expr, $new:expr, $cause:literal) => {
                #[test]
                fn $test() {
                    let source = TRANSLATED.replacen($old, $new, 1);
                    assert_ne!(source, TRANSLATED);
                    check_refusal(&source, $cause);
                }
            };
        }

        const FACE: &str = "#35 = ADVANCED_FACE('',(#36),#50,.F.);";
        const EDGE: &str = "#39 = EDGE_CURVE('',#40,#42,#44,.T.);";
        refused!(
            w_face_extra_dangle,
            FACE,
            "#35 = ADVANCED_FACE('',(#36),#50,.F.,#99999);",
            "#99999 is referenced but not in the file"
        );
        refused!(
            w_face_extra_unknown,
            FACE,
            "#35 = ADVANCED_FACE('',(#36),#50,.F.,#90000);\n#90000 = FOO_BAR('x');",
            "dropped"
        );
        refused!(
            w_face_extra_broken,
            FACE,
            "#35 = ADVANCED_FACE('',(#36),#50,.F.,#90001);\n#90001 = CARTESIAN_POINT('',(1.,'x',2.));",
            "dropped"
        );
        refused!(
            w_edge_bool_dangle,
            EDGE,
            "#39 = EDGE_CURVE('',#40,#42,#44,#99999);",
            "#99999 is referenced but not in the file"
        );
        refused!(
            w_edge_bool_unknown,
            EDGE,
            "#39 = EDGE_CURVE('',#40,#42,#44,#90000);\n#90000 = FOO_BAR('x');",
            "dropped"
        );
        refused!(
            w_bound_extra_dangle_list,
            "#36 = FACE_BOUND('',#37,.F.);",
            "#36 = FACE_BOUND('',#37,.F.,(#99999));",
            "#99999 is referenced but not in the file"
        );

        refused!(
            face_extra_cascades_through_presentation,
            FACE,
            "#35 = ADVANCED_FACE('',(#36),#50,.F.,#90000);\n#90000 = STYLED_ITEM('',(),#99999);",
            "#99999 is referenced but not in the file"
        );

        refused!(
            edge_bool_live_reference,
            EDGE,
            "#39 = EDGE_CURVE('',#40,#42,#44,#12);",
            "same_sense"
        );
        refused!(
            edge_bool_blank,
            EDGE,
            "#39 = EDGE_CURVE('',#40,#42,#44,,.T.);",
            "same_sense"
        );
        refused!(
            edge_bool_binary,
            EDGE,
            "#39 = EDGE_CURVE('',#40,#42,#44,\"0AB\");",
            "same_sense"
        );

        #[test]
        fn w_face_extra_valid() {
            check_translation(
                &TRANSLATED.replace(FACE, "#35 = ADVANCED_FACE('',(#36),#50,.F.,#12);"),
            );
        }

        fn styled_defect(value: &str) {
            let valid = include_str!("../../../tests/fixtures/ap242/rules/valid.stp");
            let source = valid.replace(
                "#963=STYLED_ITEM('',(#962),#961);",
                &format!("#963=STYLED_ITEM('',(#962),{value});"),
            );
            assert_ne!(source, valid);
            let reason = scan(Cursor::new(source.as_bytes()), &ScanOptions::default())
                .unwrap_err()
                .to_string();
            assert!(reason.contains("#963 STYLED_ITEM"), "{reason}");
        }

        #[test]
        fn y_nop_styled_extra_dangle() {
            styled_defect("#961,#99999");
        }

        #[test]
        fn y_nop_styled_set_rep() {
            styled_defect("SET_REPRESENTATION_ITEM((#12))");
        }

        #[test]
        fn zero_products() {
            let header = TRANSLATED.split_once("DATA;").unwrap().0;
            let source =
                format!("{header}DATA;#1=CARTESIAN_POINT('',(0.,0.,0.));ENDSEC;END-ISO-10303-21;");
            let bytes = source.as_bytes();
            assert!(
                StepFile::read(bytes)
                    .err()
                    .unwrap()
                    .to_string()
                    .contains("no solid or shell with faces")
            );
            let m = scan(Cursor::new(bytes), &ScanOptions::default()).unwrap();
            assert!(m.products.is_empty() && m.instances.is_empty() && m.refusals.is_empty());
        }

        #[test]
        fn zero_products_bad_reference() {
            let header = TRANSLATED.split_once("DATA;").unwrap().0;
            let source = format!(
                "{header}DATA;#1=VERTEX_POINT('',#2);#2=DIRECTION('',(1.,0.,0.));ENDSEC;END-ISO-10303-21;"
            );
            let reason = scan(Cursor::new(source.as_bytes()), &ScanOptions::default())
                .unwrap_err()
                .to_string();
            assert!(
                reason.contains("#1 VERTEX_POINT") && reason.contains("DIRECTION"),
                "{reason}"
            );
        }

        refused!(
            w_asm_frame_pt_dir,
            "#15 = AXIS2_PLACEMENT_3D('',#16,#17,#18);",
            "#15 = AXIS2_PLACEMENT_3D('',#17,#17,#18);",
            "was dropped"
        );
        refused!(
            w_axis_dir_point,
            "#51 = AXIS2_PLACEMENT_3D('',#52,#53,#54);",
            "#51 = AXIS2_PLACEMENT_3D('',#52,#52,#54);",
            "was dropped"
        );
        refused!(
            w_axis_loc_dir,
            "#51 = AXIS2_PLACEMENT_3D('',#52,#53,#54);",
            "#51 = AXIS2_PLACEMENT_3D('',#53,#53,#54);",
            "was dropped"
        );
        refused!(
            w_brep_face,
            "#33 = MANIFOLD_SOLID_BREP('',#34);",
            "#33 = MANIFOLD_SOLID_BREP('',#35);",
            "was dropped"
        );
        refused!(
            w_cyl_frame_point,
            "#90 = CYLINDRICAL_SURFACE('',#91,2.);",
            "#90 = CYLINDRICAL_SURFACE('',#92,2.);",
            "was dropped"
        );
        refused!(
            w_edge_curve_vertex,
            "#39 = EDGE_CURVE('',#40,#42,#44,.T.);",
            "#39 = EDGE_CURVE('',#40,#42,#40,.T.);",
            "was dropped"
        );
        refused!(
            w_edge_vertex_point,
            "#39 = EDGE_CURVE('',#40,#42,#44,.T.);",
            "#39 = EDGE_CURVE('',#41,#42,#44,.T.);",
            "was dropped"
        );
        refused!(
            w_face_bound_edge,
            "#36 = FACE_BOUND('',#37,.F.);",
            "#36 = FACE_BOUND('',#38,.F.);",
            "was dropped"
        );
        refused!(
            w_face_surface_curve,
            "#35 = ADVANCED_FACE('',(#36),#50,.F.);",
            "#35 = ADVANCED_FACE('',(#36),#45,.F.);",
            "was dropped"
        );
        refused!(
            w_line_dir_point,
            "#45 = LINE('',#46,#47);",
            "#45 = LINE('',#46,#46);",
            "was dropped"
        );
        refused!(
            w_line_dir_unit,
            "#45 = LINE('',#46,#47);",
            "#45 = LINE('',#46,#20);",
            "was dropped"
        );
        refused!(
            w_line_pnt_dir,
            "#45 = LINE('',#46,#47);",
            "#45 = LINE('',#48,#47);",
            "was dropped"
        );
        refused!(
            w_oriented_edge_loop,
            "#38 = ORIENTED_EDGE('',*,*,#39,.F.);",
            "#38 = ORIENTED_EDGE('',*,*,#37,.F.);",
            "was dropped"
        );
        refused!(
            w_pcurve_rep_surface,
            "#49 = PCURVE('',#50,#55);",
            "#49 = PCURVE('',#50,#50);",
            "was dropped"
        );
        refused!(
            w_plane_point,
            "#50 = PLANE('',#51);",
            "#50 = PLANE('',#52);",
            "was dropped"
        );
        refused!(
            w_rep_item_ctx,
            "#32 = ADVANCED_BREP_SHAPE_REPRESENTATION('',(#11,#33),#699);",
            "#32 = ADVANCED_BREP_SHAPE_REPRESENTATION('',(#11,#33),#20);",
            "was dropped"
        );
        refused!(
            w_shell_face_bound,
            "#34 = CLOSED_SHELL('',(#35,#155,#355,#405,#459,#584,#611,#638,#665,#692)",
            "#34 = CLOSED_SHELL('',(#36,#155,#355,#405,#459,#584,#611,#638,#665,#692)",
            "was dropped"
        );
        refused!(
            w_surfcurve_pcurve_line,
            "#44 = SURFACE_CURVE('',#45,(#49,#61),.PCURVE_S1.);",
            "#44 = SURFACE_CURVE('',#45,(#45,#61),.PCURVE_S1.);",
            "was dropped"
        );
        refused!(
            w_vector_dir_point,
            "#47 = VECTOR('',#48,1.);",
            "#47 = VECTOR('',#46,1.);",
            "was dropped"
        );
        refused!(
            w_vertex_ctx,
            "#40 = VERTEX_POINT('',#41);",
            "#40 = VERTEX_POINT('',#19);",
            "was dropped"
        );
        refused!(
            w_vertex_dir,
            "#40 = VERTEX_POINT('',#41);",
            "#40 = VERTEX_POINT('',#48);",
            "was dropped"
        );
        refused!(
            w_vertex_frame,
            "#40 = VERTEX_POINT('',#41);",
            "#40 = VERTEX_POINT('',#51);",
            "was dropped"
        );
        refused!(
            w_vertex_product_def,
            "#40 = VERTEX_POINT('',#41);",
            "#40 = VERTEX_POINT('',#5);",
            "was dropped"
        );
        refused!(
            n_axis_to_ctx,
            "#51 = AXIS2_PLACEMENT_3D('',#52,#53,#54);",
            "#51 = AXIS2_PLACEMENT_3D('',#52,#19,#54);",
            "was dropped"
        );
        refused!(
            n_line_to_ctx,
            "#45 = LINE('',#46,#47);",
            "#45 = LINE('',#46,#19);",
            "was dropped"
        );
        refused!(
            n_pcurve_ctx_unit,
            "#55 = DEFINITIONAL_REPRESENTATION('',(#56),#60);",
            "#55 = DEFINITIONAL_REPRESENTATION('',(#56),#20);",
            "was dropped"
        );
        refused!(
            n_vertex_to_product,
            "#40 = VERTEX_POINT('',#41);",
            "#40 = VERTEX_POINT('',#7);",
            "was dropped"
        );

        refused!(shell_string, "(#35,#155,", "('f',#155,", "#34 CLOSED_SHELL");
        refused!(
            circle_radius,
            "CIRCLE('',#165,2.)",
            "CIRCLE('',#165,'r')",
            "#164 CIRCLE"
        );
        refused!(
            cyl_radius,
            "CYLINDRICAL_SURFACE('',#91,2.)",
            "CYLINDRICAL_SURFACE('',#91,'r')",
            "#90 CYLINDRICAL_SURFACE"
        );
        refused!(
            vector_mag,
            "VECTOR('',#48,1.)",
            "VECTOR('',#48,'m')",
            "#47 VECTOR"
        );
        const LINE: &str = "LINE('',#46,#47)";
        const SPLINE: &str = "B_SPLINE_CURVE_WITH_KNOTS('',1,(#41,#43),.UNSPECIFIED.,.F.,.F.,(2,2),(0.,1.),.UNSPECIFIED.)";
        refused!(
            bspline_knots,
            LINE,
            &SPLINE.replace("(2,2)", "(2,'a')"),
            "#45 B_SPLINE_CURVE_WITH_KNOTS"
        );
        #[test]
        fn bspline_ok() {
            check_translation(&TRANSLATED.replace(LINE, SPLINE));
        }
        refused!(line_arity, LINE, "LINE('',#46)", "#45 LINE");
        refused!(
            plane_axis_arity,
            "#52,#53,#54",
            "#52,#53",
            "#51 AXIS2_PLACEMENT_3D"
        );
        refused!(
            vertex_string,
            "VERTEX_POINT('',#41)",
            "VERTEX_POINT('','x')",
            "#40 VERTEX_POINT"
        );
        refused!(
            edge_string,
            "#40,#42,#44,",
            "#40,#42,'c',",
            "#39 EDGE_CURVE"
        );
        refused!(face_string, "(#36),#50,", "(#36),'s',", "#35 ADVANCED_FACE");
        refused!(
            face_context,
            "(#36),#50,",
            "(#36),#60,",
            "#35 ADVANCED_FACE"
        );
        refused!(
            surfcurve_string,
            "(#49,#61)",
            "(#49,'p')",
            "#44 SURFACE_CURVE"
        );
        refused!(
            plane_axis_string,
            "#52,#53,#54",
            "#52,'d',#54",
            "#51 AXIS2_PLACEMENT_3D"
        );
        refused!(
            pcurve_ctx_string,
            "(#56),#60)",
            "(#56),'c')",
            "#55 DEFINITIONAL_REPRESENTATION"
        );
        refused!(
            unknown_entity_surface,
            "CYLINDRICAL_SURFACE('',#91",
            "FOO_SURFACE('',#91",
            "#90 FOO_SURFACE"
        );
        refused!(lex_enum, ".PCURVE_S1.", ".PCURVE_S1", "lex error");
        refused!(
            lex_unrelated,
            "ENDSEC;\nEND-ISO",
            "#720 = PROPERTY_DEFINITION('x','',.BAD);\nENDSEC;\nEND-ISO",
            "lex error"
        );
        refused!(
            dangle_sdr,
            "ENDSEC;\nEND-ISO",
            "#720 = SHAPE_DEFINITION_REPRESENTATION(#26,#795);\nENDSEC;\nEND-ISO",
            "#795"
        );
    }

    #[test]
    fn unrelated_dangling_reference_matches_whole_read() {
        let source = TRANSLATED.replace(
            "ENDSEC;\nEND-ISO",
            "#710 = PROPERTY_DEFINITION('x','',#711);\nENDSEC;\nEND-ISO",
        );
        check_translation(&source);
        // The same absent id reached through an actual face must still be refused.
        check_refusal(
            &source.replace("VERTEX_POINT('',#41)", "VERTEX_POINT('',#711)"),
            "#711 is referenced but not in the file",
        );
        check_refusal(
            &source.replace("(#11,#33)", "(#11,#33,#711)"),
            "#711 is referenced but not in the file",
        );
        // Assembly-only representations are also roots of the whole reader's check.
        check_refusal(
            &source.replace("(#11,#15)", "(#11,#15,#712)").replace(
                "#710 =",
                "#712 = AXIS2_PLACEMENT_3D('',#711,#13,#14);\n#710 =",
            ),
            "#711 is referenced but not in the file",
        );
    }

    #[test]
    fn dangling_assembly_references_match_whole_read() {
        let add = |records: &str| {
            TRANSLATED.replace("ENDSEC;\nEND-ISO", &format!("{records}\nENDSEC;\nEND-ISO"))
        };
        let occurrence = "#720 = NEXT_ASSEMBLY_USAGE_OCCURRENCE('4','x','',#5,#27,$);";
        assert_eq!(check_scan(&add(occurrence)).instances.len(), 2);

        let child = occurrence.replace("#27", "#795");
        let parent = occurrence.replace("#5", "#795");
        let placement = "#721 = PRODUCT_DEFINITION_SHAPE('Placement','',#720);
#722 = CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#705,#721);";
        let mut accepted = Vec::new();
        for (case, records) in [
            ("child with CDSR", format!("{child}\n{placement}")),
            ("missing occurrence", placement.replace("#720", "#795")),
            ("bare child", child),
            ("bare parent", parent),
            (
                "shape definition",
                "#721 = PRODUCT_DEFINITION_SHAPE('Placement','',#795);".into(),
            ),
            (
                "representation link",
                "#721 = SHAPE_REPRESENTATION_RELATIONSHIP('','',#32,#795);".into(),
            ),
        ] {
            let source = add(&records);
            let bytes = source.as_bytes();
            let whole = StepFile::read(bytes).err();
            let scanned = scan(Cursor::new(bytes), &ScanOptions::default()).err();
            if let (Some(a), Some(b)) = (&whole, &scanned) {
                assert!(a.to_string().contains("#795"), "{case}: {a}");
                assert_eq!(a.to_string(), b.to_string(), "{case}");
            } else {
                accepted.push((case, whole.is_none(), scanned.is_none()));
            }
        }
        assert!(
            accepted.is_empty(),
            "(case, whole accepted, scan accepted): {accepted:?}"
        );
    }

    #[test]
    fn integer_placement_point() {
        let source = TRANSLATED.replace(
            "#16 = CARTESIAN_POINT('',(13.,-7.,5.))",
            "#16 = CARTESIAN_POINT('',(13,-7,5))",
        );
        check_translation(&source);
    }

    #[test]
    fn integer_placement_direction() {
        let source = TRANSLATED.replace(
            "#17 = DIRECTION('',(0.,0.,1.))",
            "#17 = DIRECTION('',(0,0,1))",
        );
        check_translation(&source);
    }

    #[test]
    fn plain_void_and_translated_assembly() {
        let m = check_scan(include_str!("fixtures/plain-void-assembly.step"));
        assert_eq!(m.products.len(), 2);
        assert_eq!(m.assemblies.len(), 1);
        assert_eq!(m.instances.len(), 2);
    }

    #[test]
    fn open_plain_void_manifest_keeps_the_read_error() {
        let open = BOX.replace(",#315)", ")");
        let bytes = open.as_bytes();
        let reason = StepFile::read(bytes).err().unwrap().to_string();
        assert!(
            reason.contains("open") && reason.contains("#316"),
            "{reason}"
        );
        let error = scan(Cursor::new(bytes), &ScanOptions::default()).unwrap_err();
        assert_eq!(error.to_string(), reason);
    }
}

fn mass(part: &haecceity::brep::Part, solid: usize, volume: f64, area: f64) {
    let (v, a) = part.solid_mass(solid).unwrap();
    for (got, want) in [(v, volume), (a, area)] {
        assert!((got - want).abs() <= 1e-9 * want.abs(), "{got} vs {want}");
    }
}

#[test]
fn inward_plain_void_keeps_its_sense() {
    let part = read_step(SPHERE.as_bytes()).unwrap();
    assert_eq!(part.declared_void_shells(0), 1);
    assert!(part.faces[1].reversed);
    assert_eq!(part.face_source(1).unwrap().entity, 59);
    mass(&part, 0, 244.0 * PI / 3.0, 164.0 * PI);
}

#[test]
fn outward_plain_void_reverses_faces_and_bounds_once() {
    let outward = SPHERE
        .replace("#57,.F.", "#57,.T.")
        .replace("#44,.F.", "#44,.T.");
    let part = read_step(outward.as_bytes()).unwrap();
    assert!(part.faces[1].reversed);
    mass(&part, 0, 244.0 * PI / 3.0, 164.0 * PI);
    let inward = read_step(SPHERE.as_bytes()).unwrap();
    assert_eq!(part.faces[1].loops[0].edges, inward.faces[1].loops[0].edges);
}

#[test]
fn nested_voids_belong_to_their_own_solids() {
    let part = read_step(include_bytes!("fixtures/q789/nested-shells.step")).unwrap();
    assert_eq!(part.solids.len(), 3);
    for (s, r, inner) in [(0, 10_f64, 8_f64), (1, 6., 4.), (2, 2., 0.)] {
        mass(
            &part,
            s,
            4. * PI * (r.powi(3) - inner.powi(3)) / 3.,
            4. * PI * (r * r + inner * inner),
        );
    }
}

#[test]
fn curved_plain_voids_match_brepbench() {
    // Volume and area from the corresponding BREPBench case definitions.
    for (name, volume, area) in [
        ("post-up-to-dome", 7559.30988769618, 7352.665293339964),
        ("torus-hollowed", 21. * PI * PI, 84. * PI * PI),
        ("sphere-skin", 364. * PI / 3., 244. * PI),
        (
            "cube-spun-on-its-diagonal-inside-a-block",
            201.48960508612626,
            248.29761691689097,
        ),
        ("drum-leaning-across-a-turn", 798.14204226, 806.412078241),
    ] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/fixtures/q789/{name}.step"));
        let part = haecceity::read_step_file(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(part.solids.len(), 1, "{name}");
        mass(&part, 0, volume, area);
    }
}

#[test]
fn open_plain_void_is_refused_even_with_negative_flux() {
    let part = read_step(BOX.as_bytes()).unwrap();
    mass(&part, 0, 288., 584.);
    let open = BOX.replace(",#315)", ")");
    let reason = read_step(open.as_bytes()).unwrap_err().to_string();
    assert!(
        reason.contains("open") && reason.contains("#316"),
        "{reason}"
    );
}

#[test]
fn disconnected_plain_void_has_no_common_sense() {
    // Both spheres are individually closed. Their sum has a definite sign
    // even though the smaller sphere faces the other way.
    let mixed = include_str!("fixtures/q789/nested-shells.step").replace(
        "#60 = CLOSED_SHELL('',(#59))",
        "#60 = CLOSED_SHELL('',(#59,#81))",
    );
    let reason = read_step(mixed.as_bytes()).unwrap_err().to_string();
    assert!(
        reason.contains("disconnected") && reason.contains("#60"),
        "{reason}"
    );
}

#[test]
fn closed_plain_void_with_zero_flux_is_refused() {
    // A single plane used on both sides. Every edge is paired but it encloses nothing.
    let flat = BOX.replace(
        "#316 = CLOSED_SHELL('',(#207,#247,#269,#291,#303,#315));",
        "#320 = FACE_OUTER_BOUND('',#205,.T.);
         #321 = ADVANCED_FACE('',(#320),#172,.T.);
         #316 = CLOSED_SHELL('',(#207,#321));",
    );
    let reason = read_step(flat.as_bytes()).unwrap_err().to_string();
    assert!(
        reason.contains("volume") && reason.contains("#316"),
        "{reason}"
    );
}

#[test]
fn enclosure_integer_reals_and_unset_labels() {
    let part = read_step(include_bytes!("fixtures/q789/ctc-03-metric-enclosure.step")).unwrap();
    assert_eq!(part.solids.len(), 1);
    assert!(part.solid_is_valid(0));
    // BREPBench integration/ctc-03-metric-enclosure, reference STEP.
    mass(&part, 0, 347016.39911249146, 353931.29562615184);
}

#[test]
fn only_real_list_members_are_promoted() {
    // Leave the context dimension (INTEGER), optional axis and unit prefix ($)
    // alone. Neither a bare integer reference nor an inexact f64 is a repair.
    let file = SPHERE
        .replace(
            "#60));",
            "#64));\n#64 = ORIENTED_CLOSED_SHELL('',*,#60,.T.);",
        )
        .replace(
            "#22 = AXIS2_PLACEMENT_3D('',#19,#20,#21)",
            "#22 = AXIS2_PLACEMENT_3D('',#19,#20,$)",
        )
        .replace(
            "#19 = CARTESIAN_POINT('',(0.,0.,0.))",
            "#19 = CARTESIAN_POINT($,(0,0.,0))",
        )
        .replace(
            "#20 = DIRECTION('',(0.,0.,1.))",
            "#20 = DIRECTION($,(0,0,1))",
        );
    let part = read_step(file.as_bytes()).unwrap();
    mass(&part, 0, 244.0 * PI / 3.0, 164.0 * PI);
    for bad in [
        file.replace("#19,#20,$", "#19,20,$"),
        file.replace("(0,0,1)", "(0,0,9007199254740993)"),
    ] {
        assert!(read_step(bad.as_bytes()).is_err());
    }
}
