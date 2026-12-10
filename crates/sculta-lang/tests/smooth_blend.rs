//! `blend=r` on the boolean ops (add/union/cut/intersect, list and at= forms): a rounded joint via
//! `sculta_core::blend::smooth_boolean`; absent or 0 keeps the exact boolean, unchanged.
//!
//! The geometry tests run once the core implements `smooth_boolean`; until then they print a
//! note and return (see `core_ready`).
#[path = "../../../grammar/gbnf_check.rs"]
mod gbnf_check;
use gbnf_check::Gbnf;
use sculta_core::Scene;
use sculta_lang::{eval_script, spec_topic, Dialect, SPEC_COMPACT, SPEC_PIPE, SPEC_PIPE_GBNF};

fn run(script: &str) -> (Scene, sculta_core::Observation) {
    let mut s = Scene::new();
    s.strict_manifold = true;
    let obs = eval_script(&mut s, Dialect::Pipe, script).unwrap_or_else(|e| panic!("script failed:\n{script}\nerr: {e}"));
    assert!(obs.ok, "expected ok observation, got: {}", obs.text);
    (s, obs)
}

fn err(script: &str) -> String {
    let mut s = Scene::new();
    s.strict_manifold = true;
    eval_script(&mut s, Dialect::Pipe, script).expect_err(script)
}

/// (vertices, faces, volume) of a part.
fn shape(s: &Scene, name: &str) -> (usize, usize, f64) {
    let m = s.get_part(name).unwrap_or_else(|_| panic!("part {name}"));
    (m.verts.len(), m.faces.len(), m.signed_volume())
}

/// The core's smooth boolean is implemented (not the stub).
fn core_ready() -> bool {
    let a = sculta_core::primitives::make_box(1.0, 1.0, 1.0, 1);
    let b = sculta_core::primitives::make_box(0.5, 0.5, 2.0, 2);
    match sculta_core::blend::smooth_boolean(&a, &[(sculta_core::boolean::BoolOp::Union, &b, 0.1)], 0.0, 3) {
        Err(e) if e.contains("not implemented") => {
            eprintln!("skipped: sculta_core::blend::smooth_boolean is not implemented yet");
            false
        }
        _ => true,
    }
}

// ---- independent of the core implementation -------------------------------------------------

#[test]
fn blend_zero_is_the_exact_boolean_unchanged() {
    let pairs = [
        ("p = box(1, 1, 1) | add(sphere(0.6))", "p = box(1, 1, 1) | add(sphere(0.6), blend=0)"),
        ("p = box(1, 1, 1) | cut(cyl(0.2, 2))", "p = box(1, 1, 1) | cut(cyl(0.2, 2), blend=0)"),
        ("p = box(1, 1, 1) | sub(cyl(0.2, 2))", "p = box(1, 1, 1) | sub(cyl(0.2, 2), blend=0.0)"),
        ("p = box(1, 1, 1) | intersect(sphere(0.6))", "p = box(1, 1, 1) | intersect(sphere(0.6), blend=0)"),
        (
            "p = box(2, 1, 0.2) | cut(cyl(0.1, 1), at=[(-0.5, 0, 0), (0.5, 0, 0)])",
            "p = box(2, 1, 0.2) | cut(cyl(0.1, 1), at=[(-0.5, 0, 0), (0.5, 0, 0)], blend=0)",
        ),
        (
            "p = box(2, 1, 1) | add([sphere(0.3) | move(1, 0, 0), sphere(0.3) | move(-1, 0, 0)])",
            "p = box(2, 1, 1) | add([sphere(0.3) | move(1, 0, 0), sphere(0.3) | move(-1, 0, 0)], blend=0)",
        ),
        (
            "p = union([box(1, 1, 1), sphere(0.6) | move(0.5, 0, 0)])",
            "p = union([box(1, 1, 1), sphere(0.6) | move(0.5, 0, 0)], blend=0)",
        ),
        (
            "p = add([box(1, 1, 1), sphere(0.6) | move(0.5, 0, 0)])",
            "p = add([box(1, 1, 1), sphere(0.6) | move(0.5, 0, 0)], blend=0)",
        ),
        ("p = cut(box(1, 1, 1), cyl(0.2, 2))", "p = cut(box(1, 1, 1), cyl(0.2, 2), blend=0)"),
    ];
    for (plain, zero) in pairs {
        let (a, _) = run(plain);
        let (b, obs) = run(zero);
        assert_eq!(shape(&a, "p"), shape(&b, "p"), "{zero}");
        assert!(obs.warnings.is_empty(), "{zero}: {:?}", obs.warnings);
    }
}

#[test]
fn voxel_without_blend_warns_and_keeps_the_exact_boolean() {
    let (a, _) = run("p = box(1, 1, 1) | add(sphere(0.6))");
    let (b, obs) = run("p = box(1, 1, 1) | add(sphere(0.6), voxel=0.05)");
    assert_eq!(shape(&a, "p"), shape(&b, "p"));
    assert!(obs.warnings.iter().any(|w| w.contains("line 1: | add(): voxel= has no effect without blend")), "{:?}", obs.warnings);
    let (_, obs) = run("p = union([box(1, 1, 1), sphere(0.6)], blend=0, voxel=0.05)");
    assert!(obs.warnings.iter().any(|w| w.contains("voxel= has no effect")), "{:?}", obs.warnings);
}

#[test]
fn bad_blend_and_voxel_values_are_clear_errors() {
    let e = err("p = box(1, 1, 1) | add(sphere(0.6), blend=-0.1)");
    assert!(e.contains("line 1: | add(): blend must be a radius >= 0 (got -0.1)"), "{e}");
    let e = err("p = box(1, 1, 1) | cut(sphere(0.6), blend=0.1, voxel=-1)");
    assert!(e.contains("voxel must be >= 0 (got -1)"), "{e}");
    let e = err("p = union([box(1, 1, 1), sphere(0.6)], blend=-1)");
    assert!(e.contains("line 1: union(): blend must be a radius >= 0"), "{e}");
    let e = err("p = box(1, 1, 1) | add(sphere(0.6), blend=\"soft\")");
    assert!(e.contains("line 1: | add()"), "{e}");
    // A typo is caught by the kwarg table like any other.
    let e = err("p = box(1, 1, 1) | add(sphere(0.6), blnd=0.1)");
    assert!(e.contains("did you mean 'blend'"), "{e}");
    let e = err("p = box(1, 1, 1) | intersect(sphere(0.6), voxle=0.1)");
    assert!(e.contains("did you mean 'voxel'"), "{e}");
    // blend is a keyword: a second positional is still too many.
    assert!(err("p = box(1, 1, 1) | add(sphere(0.6), 0.1)").contains("line 1"));
}

#[test]
fn blend_reaches_the_core_from_every_form() {
    // Before the core lands these fail with its stub message under the op's own context; after,
    // they evaluate. Either way the keyword reaches `smooth_boolean`.
    let ready = core_ready();
    for (script, ctx) in [
        ("p = box(1, 1, 1) | add(sphere(0.6), blend=0.1)", "line 1: | add()"),
        ("p = box(1, 1, 1) | union(sphere(0.6), blend=0.1)", "line 1: | union()"),
        ("p = box(1, 1, 1) | cut(sphere(0.6), blend=0.1)", "line 1: | cut()"),
        ("p = box(1, 1, 1) | diff(sphere(0.6), blend=0.1)", "line 1: | diff()"),
        ("p = box(1, 1, 1) | intersect(sphere(0.6), blend=0.1)", "line 1: | intersect()"),
        ("p = box(2, 1, 1) | add([sphere(0.3) | move(1, 0, 0), sphere(0.3) | move(-1, 0, 0)], blend=0.1)", "line 1: | add()"),
        ("p = box(2, 1, 1) | cut([cyl(0.1, 2) | move(0.5, 0, 0), cyl(0.1, 2) | move(-0.5, 0, 0)], blend=0.05)", "line 1: | cut()"),
        ("p = box(2, 1, 1) | cut(cyl(0.1, 2), at=[(0.5, 0, 0), (-0.5, 0, 0)], blend=0.05)", "line 1: | cut()"),
        ("p = union([box(1, 1, 1), sphere(0.6) | move(0.5, 0, 0)], blend=0.1)", "line 1: union()"),
        ("p = add([box(1, 1, 1), sphere(0.6) | move(0.5, 0, 0)], blend=0.1)", "line 1: add()"),
        ("p = cut(box(1, 1, 1), sphere(0.6), blend=0.1)", "line 1: | cut()"),
    ] {
        let mut s = Scene::new();
        match eval_script(&mut s, Dialect::Pipe, script) {
            Ok(_) => assert!(ready, "{script}: evaluated with the core stub?"),
            Err(e) => {
                assert!(!ready, "{script}: {e}");
                assert!(e.contains(ctx) && e.contains("smooth_boolean: not implemented"), "{script}: {e}");
            }
        }
    }
}

#[test]
fn compact_dialect_takes_blend() {
    let ev = |src: &str| {
        let mut s = Scene::new();
        eval_script(&mut s, Dialect::Compact, src).map(|_| s)
    };
    // blend 0: the exact boolean, the same as without it (also before an `@` list)
    let a = ev("new f box 1 1 1\nadd f sph 0.6").unwrap();
    let b = ev("new f box 1 1 1\nadd f sph 0.6 blend 0").unwrap();
    assert_eq!(shape(&a, "f"), shape(&b, "f"));
    let a = ev("new f box 2 1 0.2\nsub f cyl 0.1 1 @ 0.5 0 0 , -0.5 0 0").unwrap();
    let b = ev("new f box 2 1 0.2\nsub f cyl 0.1 1 blend 0 @ 0.5 0 0 , -0.5 0 0").unwrap();
    assert_eq!(shape(&a, "f"), shape(&b, "f"));
    let e = ev("new f box 1 1 1\nadd f sph 0.6 blend -1").map(|_| ()).unwrap_err();
    assert!(e.contains("blend must be >= 0"), "{e}");
    let e = ev("new f box 1 1 1\nadd f sph 0.6 blend").map(|_| ()).unwrap_err();
    assert!(e.contains("blend requires a value"), "{e}");
    assert!(SPEC_COMPACT.contains("['blend' r ['voxel' h]]"));
    let ready = core_ready();
    for src in ["new f box 1 1 1\nadd f sph 0.6 blend 0.1", "new f box 1 1 1\nnew g sph 0.6 @ 0.5 0 0\nadd f g blend 0.1 voxel 0.03"] {
        match ev(src) {
            Ok(s) => {
                assert!(ready);
                assert!(s.get_part("g").is_err(), "a part operand is consumed as without blend");
            }
            Err(e) => assert!(!ready && e.contains("smooth_boolean: not implemented"), "{e}"),
        }
    }
}

#[test]
fn spec_points_to_the_organic_topic_near_the_top() {
    let pointer = SPEC_PIPE.lines().position(|l| l.contains("topic organic")).expect("pointer line");
    assert!(pointer <= 3, "pointer must sit near the top (line {pointer})");
    assert!(SPEC_PIPE.contains("add/cut take at=, blend=r"));
    assert!(SPEC_PIPE.lines().last().unwrap().contains("organic(blend=)"), "topics line lists organic");
    let t = spec_topic("organic").expect("topic");
    assert_eq!(spec_topic("blend").unwrap(), t);
    for needle in ["blend=r", "voxel=h", "blend/4", "200000", "watertight", "sockets", "smooth=true", "sphere(r) | scale"] {
        assert!(t.contains(needle), "topic organic lacks {needle}");
    }
    assert!(t.len() < 2600, "topic organic must stay compact, got {} bytes", t.len());
    assert!(spec_topic("nope").unwrap_err().contains("organic"));
}

/// The worked example of the topic, as a script.
fn organic_example() -> String {
    let t = spec_topic("organic").expect("topic organic");
    let start = t.find("_skull =").expect("example");
    t[start..].lines().map(str::trim_start).map(|l| if l.starts_with('|') { format!("  {l}") } else { l.to_string() }).collect::<Vec<_>>().join("\n")
}

#[test]
fn gbnf_derives_the_blend_forms_and_the_topic_example() {
    let g = Gbnf::parse(SPEC_PIPE_GBNF);
    for src in [
        "p = box(1, 1, 1) | add(sphere(0.6), blend=0.1)\n",
        "p = box(1, 1, 1) | cut(cyl(0.1, 2), at=[(0.2, 0, 0), (-0.2, 0, 0)], blend=0.02, voxel=0.005)\n",
        "p = union([box(1, 1, 1), sphere(0.6)], blend=0.1)\n",
        "p = box(1, 1, 1) | intersect(sphere(0.6), blend=0.05)\n",
    ] {
        assert!(g.accepts(src), "{src}");
    }
    let ex = organic_example();
    assert!(g.accepts_big(&format!("{ex}\n")), "GBNF rejects the organic example:\n{ex}");
}

// ---- need the core implementation (skip until it lands) -------------------------------------

#[test]
fn add_blend_rounds_the_joint_into_one_watertight_part() {
    if !core_ready() {
        return;
    }
    let (sharp, _) = run("p = box(1, 1, 1) | add(cyl(0.2, 2))");
    let (s, obs) = run("p = box(1, 1, 1) | add(cyl(0.2, 2), blend=0.15)");
    let m = s.get_part("p").unwrap();
    let inv = sculta_core::invariants::MeshInvariants::compute(m);
    assert!(inv.watertight && inv.non_manifold_edges == 0, "{}", obs.text);
    // the fillet adds material in the corner between the box top and the pin
    assert!(m.signed_volume() > shape(&sharp, "p").2 + 1e-4, "{} vs {}", m.signed_volume(), shape(&sharp, "p").2);
    let bb = m.aabb();
    assert!((bb.max.z - 1.0).abs() < 0.05 && (bb.max.x - 0.5).abs() < 0.05, "{bb:?}");
    assert!(obs.text.contains("blend("), "blend faces show in the tags line: {}", obs.text);
}

#[test]
fn cut_blend_with_at_places_copies_then_blends_them() {
    if !core_ready() {
        return;
    }
    let (s, obs) = run("p = box(2, 1, 0.4) | cut(sphere(0.2), at=[(-0.5, 0, 0.2), (0.5, 0, 0.2)], blend=0.05)");
    let m = s.get_part("p").unwrap();
    assert!(m.signed_volume() < 2.0 * 1.0 * 0.4 - 0.01, "{}", obs.text);
    // both sockets were cut: the part stays symmetric about x = 0
    let bb = m.aabb();
    assert!((bb.min.x + bb.max.x).abs() < 0.02, "{bb:?}");
    let left = m.verts.iter().filter(|v| v.x < 0.0 && v.z > 0.05 && (v.x + 0.5).abs() < 0.15).count();
    let right = m.verts.iter().filter(|v| v.x > 0.0 && v.z > 0.05 && (v.x - 0.5).abs() < 0.15).count();
    assert!(left > 0 && right > 0, "sockets: {left} / {right}");
}

#[test]
fn union_list_blend_makes_one_body_and_intersect_blend_stays_inside() {
    if !core_ready() {
        return;
    }
    let (s, _) = run("p = union([sphere(0.5), sphere(0.4) | move(0.7, 0, 0), sphere(0.3) | move(1.2, 0, 0)], blend=0.15)");
    let bb = s.get_part("p").unwrap().aabb();
    assert!(bb.min.x < -0.45 && bb.max.x > 1.45, "{bb:?}");
    let (s, _) = run("p = box(1, 1, 1) | intersect(sphere(0.65), blend=0.1)");
    let bb = s.get_part("p").unwrap().aabb();
    assert!(bb.max.x <= 0.5 + 0.03 && bb.max.z <= 0.5 + 0.03, "{bb:?}");
}

#[test]
fn core_warnings_surface_as_warn_lines_of_the_op() {
    if !core_ready() {
        return;
    }
    // A voxel as wide as the radius leaves the blend under 2 voxels: the core says so.
    let (_, obs) = run("p = box(1, 1, 1) | add(sphere(0.6), blend=0.05, voxel=0.05)");
    assert!(obs.warnings.iter().any(|w| w.starts_with("line 1: | add(): ")), "{:?}", obs.warnings);
    assert!(obs.text.contains("WARN:"), "{}", obs.text);
}

#[test]
fn organic_topic_example_builds_a_watertight_head() {
    if !core_ready() {
        return;
    }
    let ex = organic_example();
    let (s, obs) = run(&ex);
    let head = s.get_part("head").unwrap_or_else(|_| panic!("{}", obs.text));
    let inv = sculta_core::invariants::MeshInvariants::compute(head);
    assert!(inv.watertight && inv.non_manifold_edges == 0, "{}", obs.text);
    assert!(head.faces.len() <= 200_000, "{} faces", head.faces.len());
    let bb = head.aabb();
    assert!(bb.min.y < -0.1 && bb.max.z > 0.22 && bb.min.z < 0.03, "{bb:?}");
}

/// examples/organic/human.sculta (too long for the GBNF derivation test's backtracking
/// matcher) is checked here by evaluation: one strict, watertight part.
#[test]
fn organic_human_example_evaluates_to_one_watertight_part() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/organic/human.sculta");
    let script = std::fs::read_to_string(&path).expect("read example");
    let (s, obs) = run(&script);
    assert!(obs.text.contains("WT=ok"), "{}", obs.text);
    let (_, f, vol) = shape(&s, "corps");
    assert!(f < 200_000 && vol > 0.05, "faces {f}, volume {vol}");
}
