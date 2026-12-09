//! `bulge(d)` swells flat panels in their middle, keeps sharp edges in place, and stays watertight.
use sculta_core::Scene;
use sculta_lang::{eval_script, Dialect};

fn run(script: &str) -> Scene {
    let mut s = Scene::new();
    s.strict_manifold = true;
    let obs = eval_script(&mut s, Dialect::Pipe, script).unwrap_or_else(|e| panic!("script failed:\n{script}\nerr: {e}"));
    assert!(obs.ok, "expected ok observation, got: {}", obs.text);
    s
}

#[test]
fn bulge_swells_panel_middles_and_keeps_edges() {
    let s = run("a = box(1, 1, 1) | bulge(0.1)\nb = cyl(0.3, 1, segs=32) | bulge(0.05, faces=\"sides\")");
    let a = s.get_part("a").expect("a");
    let bb = a.aabb();
    // Each face's centre moved out by the full amount; the corners did not move.
    assert!((bb.max.x - 0.6).abs() < 1e-3 && (bb.min.z + 0.6).abs() < 1e-3, "{:?}", bb);
    assert!(a.verts.iter().any(|v| (v.x.abs() - 0.5).abs() < 1e-9 && (v.y.abs() - 0.5).abs() < 1e-9 && (v.z.abs() - 0.5).abs() < 1e-9));
    assert!(a.signed_volume() > 1.2);
    // A barrel: the side swells, the caps stay flat at z = +-0.5 and keep their radius.
    let b = s.get_part("b").expect("b");
    let bb = b.aabb();
    assert!((bb.max.z - 0.5).abs() < 1e-9 && (bb.min.z + 0.5).abs() < 1e-9);
    assert!(bb.max.x > 0.34 && bb.max.x < 0.351, "{:?}", bb);
    let cap = b.verts.iter().filter(|v| (v.z - 0.5).abs() < 1e-9).map(|v| v.x.hypot(v.y)).fold(0.0, f64::max);
    assert!((cap - 0.3).abs() < 1e-6, "cap radius {cap}");
    // A negative amount pulls the middles in.
    let s = run("c = box(1, 1, 1) | bulge(-0.1)");
    assert!(s.get_part("c").expect("c").signed_volume() < 0.9);
    let mut sc = Scene::new();
    let err = eval_script(&mut sc, Dialect::Pipe, "d = box(1, 1, 1) | bulge(0)").expect_err("zero");
    assert!(err.contains("non-zero"), "{err}");
}

#[test]
fn bulge_on_a_union_with_thin_steps_does_not_fold() {
    // An armchair body: the back is 1 cm deeper and wider than the seat, which leaves 1 cm
    // strips that the subdivision fills densely. Their swell follows their size, not their
    // vertex count, so they stay flat instead of poking through the seat.
    let s = run("c = union([box(0.92,0.80,0.38, at=(0,0,0.28)), box(0.21,0.81,0.52, at=(-0.36,-0.002,0.42)), box(0.94,0.23,0.60, at=(0,0.295,0.50))]) | bulge(0.018)");
    let c = s.get_part("c").expect("c");
    // the back panel's middle still swells by about the full amount
    let back = c.aabb().max.y;
    assert!(back > 0.41 + 0.012 && back < 0.41 + 0.019, "back at {back}");
}

#[test]
fn a_union_of_bulged_parts_that_pinches_says_to_bulge_the_union() {
    let script = "c = union([box(0.6,0.6,0.3) | bulge(0.02), box(0.2,0.6,0.5, at=(-0.2,0,0.1)) | bulge(0.02)])";
    let mut s = Scene::new();
    s.strict_manifold = true;
    match eval_script(&mut s, Dialect::Pipe, script) {
        // the boolean may succeed on another platform's rounding: then there is nothing to say
        Ok(obs) if obs.ok => {}
        Ok(obs) => assert!(obs.text.contains("bulge the union"), "{}", obs.text),
        Err(e) => assert!(e.contains("bulge the union"), "{e}"),
    }
    // the advised form works
    run("c = union([box(0.6,0.6,0.3), box(0.2,0.6,0.5, at=(-0.2,0,0.1))]) | bulge(0.02)");
}

#[test]
fn a_tangent_union_of_named_bulged_parts_names_them() {
    let script = "seat = box(0.6,0.6,0.3) | bulge(0.02)\narm = box(0.2,0.6,0.5, at=(-0.2,0,0.1)) | bulge(0.02)\nc = union([seat, arm])";
    let mut s = Scene::new();
    s.strict_manifold = true;
    let named = |t: &str| t.contains("union([") && t.contains("seat") && t.contains("arm") && t.contains("| bulge(d)");
    match eval_script(&mut s, Dialect::Pipe, script) {
        // the boolean may succeed on another platform's rounding: then there is nothing to say
        Ok(obs) if obs.ok => {}
        Ok(obs) => assert!(named(&obs.text), "{}", obs.text),
        Err(e) => assert!(named(&e), "{e}"),
    }
}

#[test]
fn bulge_after_a_bevel_and_a_cut_does_not_fold_at_the_concave_corner() {
    // a block armchair: bevel the block, carve the arms' slope and the seat, swell it. The cut
    // leaves vertices a hair from the held concave seam; they must not cross the other face.
    run("c = box(0.90, 0.85, 0.72, at=(0, 0, 0.44)) | bevel(all, 0.06, segs=3) | cut(box(1.05, 0.67, 0.50, at=(0, -0.15, 0.877), rot=(7, 0, 0))) | cut(box(0.48, 0.72, 0.55, at=(0, -0.15, 0.605))) | bulge(0.012)");
}

#[test]
fn bulge_after_a_vertical_bevel_that_ends_on_the_seat_does_not_fold() {
    // the arm's bevel ends on the seat front, leaving three corners in a line on that face: its
    // triangulation must not keep the zero-area triangle, which any swell then folds
    run("c = union([box(0.90, 0.80, 0.27, at=(0, 0, 0.245)), box(0.18, 0.80, 0.50, at=(-0.36, 0, 0.36)), box(0.18, 0.80, 0.50, at=(0.36, 0, 0.36)), box(0.90, 0.20, 0.57, at=(0, 0.30, 0.395))]) | bevel(vertical, 0.055, segs=3) | bulge(0.006)");
}

#[test]
fn a_swollen_union_of_boxes_has_no_sliver_streaks() {
    // the steps of a union leave flat faces with many corners in a line; their triangles must be
    // re-cut evenly before the swell, or long slivers streak the shading across the face
    let s = run("c = union([box(0.90, 0.80, 0.27, at=(0, 0, 0.245)), box(0.18, 0.80, 0.50, at=(-0.36, 0, 0.36)), box(0.18, 0.80, 0.50, at=(0.36, 0, 0.36)), box(0.90, 0.20, 0.57, at=(0, 0.30, 0.395))]) | bevel(all, 0.03, segs=2) | bulge(0.022)");
    let c = s.get_part("c").expect("c");
    let slivers = c
        .faces
        .iter()
        .filter(|f| f.verts.len() == 3)
        .filter(|f| {
            let [a, b, d] = [c.verts[f.verts[0]], c.verts[f.verts[1]], c.verts[f.verts[2]]];
            let area = (b - a).cross(d - a).len() / 2.0;
            let l2 = (b - a).len_sq() + (d - b).len_sq() + (a - d).len_sq();
            4.0 * 3f64.sqrt() * area / l2 < 0.02
        })
        .count();
    assert_eq!(slivers, 0);
}
