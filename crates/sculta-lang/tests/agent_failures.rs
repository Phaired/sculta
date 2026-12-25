//! Evals that agents failed in the Ember bench, each now either accepted or answered with the
//! exact fix.
use sculta_core::Scene;
use sculta_lang::{eval_script, Dialect};

fn eval(script: &str) -> Result<sculta_core::Observation, String> {
    let mut s = Scene::new();
    s.strict_manifold = true;
    eval_script(&mut s, Dialect::Pipe, script)
}

#[test]
fn a_smooth_tube_that_turns_tighter_than_its_radius_still_builds() {
    // a rolled armrest edge whose last point turns back down: the curve's samples were closer
    // than the miters of a 3.4 cm tube allow
    let obs = eval("x = tube([(0.285,-0.290,0.50),(0.280,-0.315,0.565),(0.280,-0.281,0.632),(0.343,-0.166,0.655),(0.365,-0.029,0.678),(0.354,0.070,0.698),(0.315,0.170,0.748),(0.250,0.247,0.792),(0.235,0.262,0.765)], r=0.034, smooth=true)")
        .expect("smooth tube builds");
    assert!(obs.ok, "{}", obs.text);
}

#[test]
fn a_bevel_too_wide_for_its_edges_names_a_width_that_fits() {
    let shell = "def band(rxo,ryo,cy,rxi,ryi)=[(rxo*cos(rad(-40+260*i/32)),cy+ryo*sin(rad(-40+260*i/32))) for i in range(33)]+[(rxi*cos(rad(220-260*i/32)),cy+ryi*sin(rad(220-260*i/32))) for i in range(33)]\n\
        s=loft([(0.10,band(0.44,0.45,-0.06,0.27,0.29)),(0.35,band(0.45,0.46,-0.055,0.28,0.30)),(0.60,band(0.45,0.46,-0.04,0.28,0.30)),(0.76,band(0.435,0.445,-0.025,0.29,0.305)),(0.805,band(0.405,0.415,-0.015,0.305,0.325))],segs=66) | bulge(0.012) | bevel(between(top, sides),W,segs=2)";
    // the bevel narrows itself where it can; otherwise the error names the width
    let err = match eval(&shell.replace('W', "0.035")) {
        Ok(obs) => return assert!(obs.ok, "{}", obs.text),
        Err(e) => e,
    };
    let w = err
        .split("use width=")
        .nth(1)
        .and_then(|r| r.split(' ').next())
        .unwrap_or_else(|| panic!("no width in: {err}"));
    let obs =
        eval(&shell.replace('W', w)).unwrap_or_else(|e| panic!("width={w} does not fit: {e}"));
    assert!(obs.ok, "{}", obs.text);
}

#[test]
fn allow_on_a_line_of_its_own_applies_to_the_parts_after_it() {
    let mut s = Scene::new();
    let obs = eval_script(
        &mut s,
        Dialect::Pipe,
        "a = box(1, 1, 1)\nallow(\"intersect\")\nb = box(1, 1, 1, at=(0.5, 0, 0))",
    )
    .expect("allow statement");
    assert!(obs.ok, "{}", obs.text);
    assert_eq!(s.get_part("a").expect("a").lint_allow, 0);
    assert_ne!(s.get_part("b").expect("b").lint_allow, 0);
    assert!(eval("allow(\"nonsense\")").is_err());
}

#[test]
fn inst_takes_a_part_by_name() {
    let mut s = Scene::new();
    eval_script(
        &mut s,
        Dialect::Pipe,
        "leg = cyl(0.03, 0.1)\nlegs = inst(\"leg\", at=[(0, 0, 0), (1, 0, 0)])",
    )
    .expect("inst by name");
    assert_eq!(s.total_instance_count(), 2);
    let err = eval("legs = inst(\"leg\", at=[(0, 0, 0)])").expect_err("no such part");
    assert!(err.contains("no part named \"leg\""), "{err}");
}

#[test]
fn a_cut_through_a_displaced_part_says_to_cut_first() {
    // a cake roughened by displace(), then a slice cut out: the boolean on the bumpy surface
    // fails; the message gives the order that works, and that order builds
    let err = eval("a = cyl(0.125, 0.06, segs=64) | displace(0.001) | cut(box(0.2,0.2,0.1, at=(0.1,0.1,0)))");
    match err {
        // the boolean may succeed on another platform's rounding: then there is nothing to say
        Ok(obs) if obs.ok => {}
        Ok(obs) => assert!(obs.text.contains("then displace the result"), "{}", obs.text),
        Err(e) => assert!(e.contains("then displace the result"), "{e}"),
    }
    let obs = eval("a = cyl(0.125, 0.06, segs=64) | cut(box(0.2,0.2,0.1, at=(0.1,0.1,0))) | displace(0.001)").expect("cut, then displace");
    assert!(obs.ok, "{}", obs.text);
}

#[test]
fn two_brackets_added_at_once_to_a_rod_with_finials_join_cleanly() {
    // a curtain rod: finials at both ends, then two brackets in one `add(..., at=[...])`. The
    // merged batch pinched a vertex where a bracket meets the rod; one at a time they join.
    let obs = eval("r = cyl(0.011, 2.3, axis=y) | add(sphere(0.022), at=[(0, -1.15, 0), (0, 1.15, 0)]) | add(cyl(0.007, 0.13, axis=x), at=[(-0.06, -1.0, 0), (-0.06, 1.0, 0)])")
        .expect("rod builds");
    assert!(obs.ok, "{}", obs.text);
}

#[test]
fn a_bush_of_low_poly_spheres_takes_its_relief() {
    // four coarse spheres joined, then a strong relief: it folds at each seam in turn; every
    // fold is lowered where it is, instead of giving up after 24 lowerings in all
    let obs = eval("r = union([sphere(0.8, segs=14, rings=8), sphere(0.6, segs=12, rings=7) | move(0.6, 0.2, -0.1), sphere(0.55, segs=12, rings=7) | move(-0.5, 0.35, -0.05), sphere(0.5, segs=12, rings=7) | move(0.1, -0.5, 0.3)]) | displace(0.12, size=0.7, seed=20, oct=3)")
        .expect("bush builds");
    assert!(obs.ok, "{}", obs.text);
}

#[test]
fn four_seams_joined_round_a_bag_keep_their_uvs_along_the_thread() {
    // four stitched seams, one per corner of a bag, joined in one list: the last one sits inside
    // the box of the first three but touches none of them; it was rebuilt by the boolean kernel
    // with every other seam, and the stitches drawn along `uv.x` ran around the thread instead
    let mut s = Scene::new();
    eval_script(
        &mut s,
        Dialect::Pipe,
        "def piq(sx, sy) = tube([(sx*0.17, sy*(0.03 + 0.07*sin(z*6)), z) for z in linspace(0.02, 0.24, 28)], r=0.0009)\n\
         a = union([piq(sx, sy) for sx in [-1, 1] for sy in [-1, 1]])",
    )
    .expect("seams build");
    let m = s.get_part("a").unwrap();
    let with_uvs = m.faces.iter().filter(|f| f.uvs.len() == f.verts.len()).count();
    assert!(with_uvs * 10 >= m.faces.len() * 9, "{with_uvs} of {} faces keep their UVs", m.faces.len());
}

#[test]
fn nested_unpacking_in_a_loop_says_how_to_write_it() {
    let err = eval("GP = [(0, 0, 0.1), (1, 0, 0.2)]\na = union([sphere(r, at=(x, y, 0)) for (k, (x, y, r)) in enumerate(GP)])").unwrap_err();
    assert!(err.contains("for (k, q) in enumerate(pts)"), "{err}");
}

#[test]
fn a_low_poly_sphere_takes_its_rings_third_like_the_spec_lists_them() {
    // `sphere(r, segs=32, rings=)`: three city scenes wrote `sphere(0.2, 8, 6)` for a bush
    let obs = eval("a = sphere(0.2, 8, 6)").expect("positional rings");
    assert!(obs.ok, "{}", obs.text);
    let mut s = Scene::new();
    eval_script(&mut s, Dialect::Pipe, "a = sphere(0.2, 8, 6)").unwrap();
    assert_eq!(s.get_part("a").unwrap().faces.len(), 48);
}

#[test]
fn an_outline_that_crosses_itself_names_the_crossing_edges() {
    // a car's side window with two points swapped: it reported only a self-intersecting surface
    let err = eval("a = extrude2d([(1.05, 1.62), (1.2, 1.62), (0.97, 1.84), (1.0, 1.84)], -0.5, 0.5)").unwrap_err();
    assert!(err.contains("the outline crosses itself") && err.contains("point 1"), "{err}");
    assert!(eval("a = extrude2d([(1.05, 1.62), (1.2, 1.62), (1.0, 1.84), (0.97, 1.84)], -0.5, 0.5)").unwrap().ok);
}

#[test]
fn relief_on_a_bevelled_cube_is_lowered_along_the_narrow_bevel_strips() {
    // a 1 m cube with 1 cm bevels under 2 cm of relief: it folds all along the strips, at more
    // places than 96 lowerings in all could reach; it gave up with "still folds"
    let obs = eval("w = box(1,1,1) | bevel(all,0.01) | displace(0.02, size=0.3)").expect("relief lowered");
    assert!(obs.ok, "{}", obs.text);
    assert!(obs.text.contains("relief lowered near"), "{}", obs.text);
}

#[test]
fn a_ground_slab_20_cm_thick_is_not_paper_thin() {
    // a 100 m ground slab 20 cm thick was "paper-thin": the wall was measured against the
    // part's diagonal, so it shrank with the footprint
    let lint = |script: &str| {
        let mut s = Scene::new();
        eval_script(&mut s, Dialect::Pipe, script).expect("builds");
        s.lint(sculta_core::invariants::LintOptions::default()).findings
    };
    let f = lint("sol_g = box(100,100,0.2, z0=-0.2)");
    assert!(!f.iter().any(|f| f.code == "THIN_WALL"), "{f:?}");
    // a 1 mm sheet and a box with 0.5 mm walls still are, and say how to allow them
    for script in ["sheet = box(1,1,0.001)", "hol = box(1,1,1) | shell(0.0005, open_top=false)"] {
        let f = lint(script);
        let thin = f.iter().find(|f| f.code == "THIN_WALL").unwrap_or_else(|| panic!("{script}: {f:?}"));
        assert!(thin.message.ends_with("`| allow(\"thin\")` silences it when meant"), "{}", thin.message);
    }
}

#[test]
fn text3d_takes_the_common_ascii_signs() {
    // a red-dot sight's ring read "1/4 MOA": text3d had no '/' (only - . _ :), so the eval failed
    for s in ["1/4 MOA", "A+B=C", "(X) [Y] <Z>", "50%, #3!", "R&D @ $5 | 'A' *?;"] {
        let obs = eval(&format!("t = text3d(\"{s}\", height=0.01, depth=0.002)")).unwrap_or_else(|e| panic!("{s}: {e}"));
        assert!(obs.ok, "{s}: {}", obs.text);
    }
    let err = eval("t = text3d(\"a~b\", height=0.01, depth=0.002)").unwrap_err();
    assert!(err.contains("'~'") && err.contains("/"), "{err}");
}

#[test]
fn a_folding_relief_on_a_thin_sheet_points_to_dir() {
    // drape and cloth agents displaced a 4 mm sheet along its normals, got "folds the surface"
    // and lowered the amount; moving every vertex along z is what the spec says for sheets
    let sheet = "b = sheet([[(0,0,0),(1,0,0)],[(0,1,0),(1,1,0)]], t=0.004)";
    let err = eval(&format!("{sheet} | displace(0.003, size=0.05)")).unwrap_err();
    assert!(err.contains("dir=(0,0,1)"), "{err}");
    let ok = eval(&format!("{sheet} | displace(0.003, size=0.05, dir=(0,0,1))")).unwrap();
    assert!(ok.ok, "{}", ok.text);
}

#[test]
fn a_pan_profile_back_to_the_floor_centre_says_where_it_pinches() {
    // a camping agent's saucepan ran its inner wall back to (0, 0), the outer floor's centre:
    // the floor had no thickness on the axis and the error spoke of pieces to overlap
    let pan = "[(0.0, 0.0), (0.10, 0.0), (0.12, 0.05), (0.12, 0.17), (0.10, 0.17), (0.10, 0.02)";
    let err = eval(&format!("c = revolve({pan}, (0.0, 0.0)], segs=14)")).unwrap_err();
    assert!(err.contains("touches the axis at (0, 0)") && err.contains("(0, 0.02)"), "{err}");
    let ok = eval(&format!("c = revolve({pan}, (0.0, 0.02)], segs=14, smooth=true)")).unwrap();
    assert!(ok.ok, "{}", ok.text);
    // a profile along the axis (a solid of revolution) and a closed ring are unchanged
    for p in ["[(0, 0), (0.1, 0), (0.1, 0.2), (0, 0.2)]", "[(0.1, 0), (0.2, 0), (0.2, 0.1), (0.1, 0.1), (0.1, 0)]"] {
        let ok = eval(&format!("c = revolve({p}, segs=12)")).unwrap();
        assert!(ok.ok, "{p}: {}", ok.text);
    }
}

#[test]
fn a_bend_may_use_all_of_a_short_end_leg() {
    // a desk phone's handset: 3 cm legs at the ends of a 24 cm grip, r=18 mm, bend=20 mm. The
    // corners took at most half of each leg (15 mm, under the tube's radius) and the tube folded
    let ok = eval("t = tube([(0,0,0),(0,0,0.03),(0,0.24,0.03),(0,0.24,0)], r=0.018, bend=0.02)").unwrap();
    assert!(ok.ok && ok.text.contains("WT=ok"), "{}", ok.text);
    // a middle segment shared by two corners still splits between them
    let ok = eval("t = tube([(0,0,0),(0,0,1),(0,0.1,1),(0,0.1,0)], r=0.01, bend=0.2)").unwrap();
    assert!(ok.ok && ok.text.contains("too large for 2 corner(s)"), "{}", ok.text);
}

#[test]
fn a_comprehension_unpacks_without_parentheses() {
    // 12 city and bench scripts wrote `for a, z in [...]` (Python's form) and failed on the comma
    let ok = eval("f = union([sphere(0.2, at=(cos(a), sin(a), z)) for a, z in [(0, 1.15), (1.3, 1.3), (2.6, 1.1)]])").unwrap();
    assert!(ok.ok && ok.text.contains("parts=1"), "{}", ok.text);
    let same = eval("f = union([sphere(0.2, at=(cos(a), sin(a), z)) for (a, z) in [(0, 1.15), (1.3, 1.3), (2.6, 1.1)]])").unwrap();
    let body = |t: &str| t.lines().skip(1).collect::<Vec<_>>().join("\n");
    assert_eq!(body(&ok.text), body(&same.text));
    let err = eval("f = [a for a, z in [(1, 2, 3)]]").unwrap_err();
    assert!(err.contains("2-tuple"), "{err}");
}

#[test]
fn a_tuple_field_says_to_index_it() {
    // a rig agent wrote `p.y` for a pivot's height and got "unexpected character '.'"
    let err = eval("p = (1, 2, 3)\nb = box(1, 1, 1) | move(0, p.y, 0)").unwrap_err();
    assert!(err.contains("'p.y'") && err.contains("p[1]"), "{err}");
    let ok = eval("p = (1, 2, 3)\nb = box(1, 1, 1) | move(p[0] * .5, 0, 0)").unwrap();
    assert!(ok.ok, "{}", ok.text);
}

#[test]
fn a_road_and_a_gutter_are_long_parts_not_needles() {
    // city scenes got EXTREME_ASPECT on a 40 m road 10 cm thick and a 12 m gutter, and agents
    // added allow("thin") to quiet them; only a part under 5 mm across is a needle
    let lint = |script: &str| {
        let mut s = Scene::new();
        eval_script(&mut s, Dialect::Pipe, script).expect("builds");
        s.lint(sculta_core::invariants::LintOptions::default()).findings
    };
    for script in [
        "road = box(40,12,0.1, z0=-0.1)",
        "sol_g = box(100,100,0.2, z0=-0.2)",
        "gutter = tube([(0,-6,3),(0,6,3)], r=0.05)",
    ] {
        let f = lint(script);
        assert!(!f.iter().any(|f| f.code == "EXTREME_ASPECT"), "{script}: {f:?}");
    }
    let f = lint("units(\"mm\")\nwire = cyl(0.4, 60)");
    let a = f.iter().find(|f| f.code == "EXTREME_ASPECT").unwrap_or_else(|| panic!("{f:?}"));
    assert!(a.message.contains("mm across"), "{}", a.message);
}

#[test]
fn a_hole_cut_through_a_tapered_beveled_block_stays_watertight() {
    // a beveled block narrowed by a taper, then a round hole cut through its foot: the taper's
    // refinement split the bevel's flat strips along their diagonals, bending them by 1e-5..1e-3
    // rad, and the cut pinched the solid at 8 points wherever the hole went (twist did the same)
    for deform in ["deform(\"taper\", axis=z, factor=0.3)", "deform(\"twist\", axis=z, angle=10)"] {
        for segs in [1, 3] {
            let src = format!(
                "a = box(4,1.7,1, z0=0.3) | bevel(all,0.09,segs={segs}) | {deform} \
                 | cut(cyl(0.4,2,axis=y,segs=16), at=[(1.35,0,0.32)])"
            );
            let obs = eval(&src).unwrap_or_else(|e| panic!("{src}: {e}"));
            assert!(obs.ok, "{src}: {}", obs.text);
            assert!(obs.parts["a"].watertight, "{src}: {}", obs.text);
        }
    }
}

#[test]
fn a_rounded_outline_does_not_depend_on_its_first_point() {
    // a 0.1 wide slot rounded with round=0.05 (a pill): when the outline started on a corner of
    // a short side, the two arcs meeting at the middle of the closing segment left the same point
    // twice, a micro-sliver that a later bevel(top_rim) folded through the top face
    let pill = |pts: &str| format!("a = extrude2d({pts},0,0.05,round=0.05) | bevel(top_rim,0.005)");
    let first = eval(&pill("[(0,0),(0.1,0),(0.1,0.3),(0,0.3)]")).unwrap_or_else(|e| panic!("{e}"));
    for pts in ["[(0,0.3),(0,0),(0.1,0),(0.1,0.3)]", "[(0,0),(0.3,0),(0.3,0.2),(0.1,0.2),(0.1,0.1),(0,0.1)]"] {
        let src = pill(pts);
        let obs = eval(&src).unwrap_or_else(|e| panic!("{src}: {e}"));
        assert!(obs.ok, "{src}: {}", obs.text);
        assert!(obs.parts["a"].watertight, "{src}: {}", obs.text);
        assert_eq!(obs.parts["a"].degenerate_faces, 0, "{src}: {}", obs.text);
    }
    let again = eval(&pill("[(0,0.3),(0,0),(0.1,0),(0.1,0.3)]")).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(first.parts["a"].verts, again.parts["a"].verts, "{}", again.text);
}

#[test]
fn a_gently_bent_cylinder_beveled_all_round_does_not_fold() {
    // bevel(all) on a cylinder also bevels its facet edges into narrow strips; a 30 degree bend
    // (radius 1.15 for a 0.2 radius) left some of their long edges whole as "bent by a hair"
    // (the sag is in their plane), and the straight chord crossed the strip next to it
    for src in [
        "a = cyl(0.2,0.6,segs=48) | bevel(all,0.005) | deform(\"bend\", axis=z, angle=30)",
        "a = cyl(0.2,0.6,segs=48) | bevel(all,0.02,segs=3) | deform(\"bend\", axis=z, angle=60)",
        "a = pipe(0.2,0.15,0.5) | bevel(all,0.01,segs=2) | deform(\"bend\", axis=z, angle=40)",
    ] {
        let obs = eval(src).unwrap_or_else(|e| panic!("{src}: {e}"));
        assert!(obs.ok, "{src}: {}", obs.text);
        assert!(obs.parts["a"].watertight, "{src}: {}", obs.text);
    }
}

#[test]
fn a_chamfer_all_round_on_united_boxes_keeps_its_width() {
    // a cross of two flush boxes, united then chamfered once (the recommended order): the
    // boolean's cap triangulation counted its flat diagonals as edges to chamfer, and their
    // short neighbours squeezed a 3 mm chamfer down to 0.2 mm
    let src = "a = box(0.02,0.1,0.02) | union(box(0.2,0.02,0.02)) | bevel(all,0.003)";
    let obs = eval(src).unwrap_or_else(|e| panic!("{src}: {e}"));
    assert!(obs.ok, "{src}: {}", obs.text);
    assert!(obs.parts["a"].watertight, "{src}: {}", obs.text);
    assert!(!obs.text.contains("clamped"), "{src}: {}", obs.text);
}

#[test]
fn a_letter_sunk_halfway_into_a_plate_unites_closed() {
    // the letter stands half out of the plate's top face: one of that face's two triangles held
    // more crossing points than the exact split took, fell back to the plane splitter, and its
    // T-junctions against the exactly split other half left a pinched vertex at the A's apex
    let vol = |src: &str| {
        let mut s = Scene::new();
        s.strict_manifold = true;
        let obs = eval_script(&mut s, Dialect::Pipe, src).unwrap_or_else(|e| panic!("{src}: {e}"));
        assert!(obs.ok, "{src}: {}", obs.text);
        assert!(obs.parts["a"].watertight, "{src}: {}", obs.text);
        s.get_part("a").expect("a").signed_volume()
    };
    for (letter, x) in [("A", -0.01), ("A", -0.025), ("K", 0.02)] {
        let letter_vol = vol(&format!("a = text3d(\"{letter}\", height=0.05, depth=0.01)"));
        let src = format!("a = box(0.3,0.1,0.02) | add(text3d(\"{letter}\", height=0.05, depth=0.01), at=({x},0,0.005))");
        let want = 0.3 * 0.1 * 0.02 + 0.5 * letter_vol;
        let got = vol(&src);
        assert!((got - want).abs() < 1e-9 * want, "{src}: volume {got}, want {want}");
    }
}
