//! A mesh pinched to a single vertex names where; two solids touching at one corner stay two shells.
use sculta_core::Scene;
use sculta_lang::{eval_script, Dialect};

#[test]
fn pinched_vertex_error_gives_its_position() {
    let mut s = Scene::new();
    s.strict_manifold = true;
    let err = eval_script(
        &mut s,
        Dialect::Pipe,
        "a = facets([(0,0,0),(1,0,0),(1,1,0),(0,1,0),(0,0,1),(1,0,1),(1,1,1),(0,1,1),(-1,0,0),(-1,-1,0),(0,-1,0),(0,0,-1),(-1,0,-1),(-1,-1,-1),(0,-1,-1)], [(0,3,2,1),(4,5,6,7),(0,1,5,4),(1,2,6,5),(2,3,7,6),(3,0,4,7),(8,9,10,0),(14,13,12,11),(11,12,8,0),(12,13,9,8),(13,14,10,9),(14,11,0,10)])\n",
    )
    .expect_err("a shared apex is not a solid");
    assert!(err.contains("NMV=1"), "{err}");
    assert!(err.contains("(0.0000, 0.0000, 0.0000)"), "{err}");
}

#[test]
fn boxes_touching_at_one_corner_stay_two_shells() {
    let mut s = Scene::new();
    s.strict_manifold = true;
    let obs = eval_script(&mut s, Dialect::Pipe, "a = box(1, 1, 1) | add(box(1, 1, 1), at=(1, 1, 1))\n").expect("two valid shells");
    let inv = &obs.parts["a"];
    assert!(inv.watertight && inv.non_manifold_verts == 0 && inv.components == 2, "{inv:?}");
}
