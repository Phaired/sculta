//! A non-manifold result made by two solids touching at one corner keeps both as closed shells.
use sculta_core::Scene;
use sculta_lang::{eval_script, Dialect};

#[test]
fn corner_contact_keeps_two_closed_shells() {
    let mut s = Scene::new();
    s.strict_manifold = true;
    let obs = eval_script(
        &mut s,
        Dialect::Pipe,
        "a = box(1, 1, 1) | add(box(1, 1, 1), at=(1, 1, 1))\n",
    )
    .expect("touching solids are split, not pinched");
    let inv = &obs.parts["a"];
    assert!(inv.watertight && inv.non_manifold_verts == 0 && inv.components == 2, "{inv:?}");
}
