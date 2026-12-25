//! Forms LLMs write by habit: accepted when unambiguous, otherwise an error that names the fix.
use sculta_core::Scene;
use sculta_lang::{eval_script, Dialect};

fn run(script: &str) -> Scene {
    let mut s = Scene::new();
    s.strict_manifold = true;
    let obs = eval_script(&mut s, Dialect::Pipe, script).unwrap_or_else(|e| panic!("script failed:\n{script}\nerr: {e}"));
    assert!(obs.ok, "expected ok observation, got: {}", obs.text);
    s
}

fn err(script: &str) -> String {
    let mut s = Scene::new();
    eval_script(&mut s, Dialect::Pipe, script).expect_err("script should fail")
}

#[test]
fn slash_comment_lines_are_comments() {
    // A `//` line, also indented, inside a multi-line call, and before a continued pipe.
    let s = run("// Club chair, ~0.6 m wide (l'avant +X)\n\
                 a = box(1, 1, 1)\n  // indented\n\
                 b = box(1, 1, 1,\n    // inside parentheses\n    z0=2)\n\
                 c = box(1, 1, 1, z0=5)\n// between pipe lines\n  | move(3, 0, 0)\n");
    assert!(s.get_part("a").is_ok() && s.get_part("b").is_ok());
    let c = s.get_part("c").unwrap();
    assert!((c.aabb().min.x - 2.5).abs() < 1e-9, "the pipe after the comment line still applies");
}

#[test]
fn slash_slash_mid_line_names_both_readings() {
    let e = err("a = box(1, 1, 1) // note");
    assert!(e.contains("line 1") && e.contains("fix: a = box(1, 1, 1) # note"), "{e}");
    let mut sc = Scene::new();
    eval_script(&mut sc, Dialect::Pipe, "n = 7 // 2").expect("floor division");
    assert_eq!(sc.get_scalar("n"), Some(3.0));
}

#[test]
fn plus_on_lists_joins_them() {
    let mut sc = Scene::new();
    eval_script(&mut sc, Dialect::Pipe, "xs = [1, 2] + [3]\nn = len(xs)").expect("+ joins lists");
    assert_eq!(sc.get_scalar("n"), Some(3.0));
    eval_script(&mut sc, Dialect::Pipe, "pts = [(0, 0, 0)] + [(1, 0, 0), (1, 1, 0)]\nt = tube(pts, r=0.05)\nb = union([box(1, 1, 1)] + [sphere(0.6, at=(1, 0, 0))])").expect("+ joins lists of points and parts");
    assert!(sc.get_part("t").is_ok() && sc.get_part("b").is_ok());
}
