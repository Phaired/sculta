//! Soft shapes: a bulged beveled box swells between its rounded edges whatever the bevel's
//! segments, its bevel shades as one rounded surface, and a tube is round by default.
use sculta_core::{PolyMesh, Scene};
use sculta_lang::{eval_script, Dialect};

fn part(script: &str, name: &str) -> PolyMesh {
    let mut s = Scene::new();
    s.strict_manifold = true;
    let obs = eval_script(&mut s, Dialect::Pipe, script).expect("eval");
    assert!(obs.ok, "{}", obs.text);
    PolyMesh::clone(s.get_part(name).expect("part"))
}

#[test]
fn a_bulged_beveled_box_swells_between_its_rounded_edges() {
    for segs in [1, 2, 4] {
        let m = part(
            &format!("a = box(0.9, 0.84, 0.27) | bevel(all, 0.025, segs={segs}) | bulge(0.012)"),
            "a",
        );
        let bb = m.aabb();
        // each panel swells up to the amount (the top one, the largest, reaches it)
        assert!(
            (bb.max.z - (0.135 + 0.012)).abs() < 1e-3,
            "segs={segs}: top {}",
            bb.max.z
        );
        assert!(
            bb.max.y > 0.42 + 0.002 && bb.max.y < 0.42 + 0.0125,
            "segs={segs}: front {}",
            bb.max.y
        );
        // the rounded edges stay where the bevel put them: the corner is not pushed out
        let corner = m
            .verts
            .iter()
            .map(|v| v.x + v.y + v.z)
            .fold(f64::MIN, f64::max);
        let plain = part(
            &format!("a = box(0.9, 0.84, 0.27) | bevel(all, 0.025, segs={segs})"),
            "a",
        );
        let corner0 = plain
            .verts
            .iter()
            .map(|v| v.x + v.y + v.z)
            .fold(f64::MIN, f64::max);
        assert!(
            (corner - corner0).abs() < 1e-9,
            "segs={segs}: corner moved {}",
            corner - corner0
        );
    }
}

#[test]
fn a_two_segment_bevel_shades_round_and_a_box_corner_stays_sharp() {
    let normals_at = |m: &PolyMesh, keep: &dyn Fn(&sculta_core::math::Vec3) -> bool| {
        let cn = m.compute_corner_normals();
        let mut by_vert: std::collections::HashMap<usize, Vec<sculta_core::math::Vec3>> =
            Default::default();
        for (fi, f) in m.faces.iter().enumerate() {
            for (ci, &v) in f.verts.iter().enumerate() {
                if keep(&m.verts[v]) {
                    by_vert.entry(v).or_default().push(cn[fi][ci]);
                }
            }
        }
        by_vert
    };
    // the middle of a 2-segment bevel strip turns 45 degrees: one normal there, no crease
    let m = part("a = box(1, 1, 1) | bevel(all, 0.1, segs=2)", "a");
    let mid = normals_at(&m, &|v| v.x.abs() < 0.41 && v.y > 0.46 && v.z > 0.46);
    assert!(!mid.is_empty());
    for ns in mid.values() {
        assert!(
            ns.iter().all(|n| (*n - ns[0]).len() < 1e-9),
            "crease inside the bevel: {ns:?}"
        );
    }
    // a box without bevel keeps its 90 degree edges
    let b = part("a = box(1, 1, 1)", "a");
    let edge = normals_at(&b, &|v| v.y > 0.49 && v.z > 0.49);
    assert!(edge
        .values()
        .all(|ns| ns.iter().any(|n| (*n - ns[0]).len() > 0.5)));
}

#[test]
fn a_tube_is_round_by_default() {
    let m = part("a = tube([(0, 0, 0), (0, 0, 1)], r=0.1)", "a");
    let ring = m
        .verts
        .iter()
        .filter(|v| v.z.abs() < 1e-9 && (v.x * v.x + v.y * v.y).sqrt() > 0.05)
        .count();
    assert_eq!(ring, 24);
}

#[test]
fn extrude2d_round_puts_an_arc_at_every_corner() {
    let sharp = part(
        "a = extrude2d([(0, 0), (1, 0), (1, 1), (0, 1)], 0, 0.2)",
        "a",
    );
    let round = part("a = extrude2d([(0, 0), (1, 0), (1, 1), (0, 1)], 0, 0.2, round=0.1, holes=[[(0.3, 0.3), (0.7, 0.3), (0.7, 0.7), (0.3, 0.7)]])", "a");
    assert_eq!(sharp.verts.len(), 8);
    let bb = round.aabb();
    assert!(
        bb.min.x.abs() < 1e-9 && (bb.max.y - 1.0).abs() < 1e-9,
        "the outline keeps its extent"
    );
    // the corner (0,0) is cut by the arc: no vertex within the arc's sagitta
    let corner = round
        .verts
        .iter()
        .map(|v| (v.x * v.x + v.y * v.y).sqrt())
        .fold(f64::MAX, f64::min);
    assert!(
        (corner - (0.1 * 2f64.sqrt() - 0.1)).abs() < 1e-3,
        "{corner}"
    );
    // the hole is rounded too: its corner (0.3,0.3) is no longer a vertex
    assert!(round
        .verts
        .iter()
        .all(|v| (v.x - 0.3).hypot(v.y - 0.3) > 0.02));
    assert!(sculta_core::MeshInvariants::compute(&round).watertight);
}
