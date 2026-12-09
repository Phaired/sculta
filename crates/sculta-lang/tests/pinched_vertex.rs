//! A non-manifold result made by two solids touching at one corner names where they touch.
use sculta_core::Scene;
use sculta_lang::{eval_script, Dialect};

#[test]
fn pinched_vertex_error_gives_its_position() {
    let mut s = Scene::new();
    s.strict_manifold = true;
    let err = eval_script(
        &mut s,
        Dialect::Pipe,
        "a = box(1, 1, 1) | add(box(1, 1, 1), at=(1, 1, 1))\n",
    )
    .expect_err("corner contact is not a solid");
    assert!(err.contains("NMV=1"), "{err}");
    assert!(
        err.contains("pinched vertex at (0.5000, 0.5000, 0.5000)"),
        "{err}"
    );
}
