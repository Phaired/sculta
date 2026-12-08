//! A user `def` as a pipe step: `m | f(a)` calls `f(m, a)`.
use sculta_core::Scene;
use sculta_lang::{eval_script, Dialect};

fn run(src: &str) -> Result<Scene, String> {
    let mut s = Scene::new();
    eval_script(&mut s, Dialect::Pipe, src)?;
    Ok(s)
}

#[test]
fn macro_as_pipe_step_on_values() {
    // positional, default and keyword arguments, chained
    let s = run("def mul(x, k=2) = x*k\nv = 3 | mul() | mul(k=5)").unwrap();
    assert_eq!(s.get_scalar("v"), Some(30.0));
}

#[test]
fn macro_as_pipe_step_on_meshes() {
    let def = "def lift(m, d=1) = m | move(0, 0, d)\n";
    let piped = run(&format!("{def}b = box(1, 1, 1) | lift(2) | move(1, 0, 0)")).unwrap();
    let called = run(&format!("{def}b = lift(box(1, 1, 1), 2) | move(1, 0, 0)")).unwrap();
    let (a, b) = (piped.get_part("b").unwrap(), called.get_part("b").unwrap());
    let (ba, bb) = (a.aabb(), b.aabb());
    assert_eq!((ba.min, ba.max), (bb.min, bb.max));
    assert!(
        (ba.min.z - 2.0).abs() < 1e-9 || (ba.min.z - 1.5).abs() < 1e-9,
        "{:?}",
        ba.min
    );
}

#[test]
fn unknown_pipe_step_still_errors() {
    let Err(e) = run("b = box(1, 1, 1) | nope(2)") else {
        panic!("expected an error");
    };
    assert!(e.contains("nope"), "{e}");
}
