//! `tube(..., bend=)` rounds path corners; `revolve(..., round=)` rounds profile corners.
use sculta_core::Scene;
use sculta_lang::{eval_script, Dialect};

fn run(script: &str) -> Scene {
    let mut s = Scene::new();
    s.strict_manifold = true;
    let obs = eval_script(&mut s, Dialect::Pipe, script).unwrap_or_else(|e| panic!("script failed:\n{script}\nerr: {e}"));
    assert!(obs.ok, "expected ok observation, got: {}", obs.text);
    s
}

const PATH: &str = "[(0,0,0), (0.4,0,0), (0.4,0.4,0), (0.4,0.4,0.4), (0.8,0.4,0.4)]";

#[test]
fn tube_bend_rounds_corners_and_stays_watertight() {
    let s = run(&format!("a = tube({PATH}, r=0.04)\nb = tube({PATH}, r=0.04, bend=0.1)\nc = tube({PATH}, r=0.04, bend=true)"));
    let (a, b) = (s.get_part("a").unwrap(), s.get_part("b").unwrap());
    assert!(b.verts.len() > 3 * a.verts.len(), "arcs add rings: {} vs {}", b.verts.len(), a.verts.len());
    // The ends stay where they were; a rounded corner cuts inside, so the path is shorter.
    let (ba, bb) = (a.aabb(), b.aabb());
    assert!((ba.min - bb.min).len() < 1e-9 && (ba.max - bb.max).len() < 1e-9);
    assert!(b.signed_volume() < a.signed_volume());
    assert!(s.get_part("c").unwrap().signed_volume() < a.signed_volume());
    // bend=0 / bend=false: the sharp tube, unchanged.
    let s = run(&format!("a = tube({PATH}, r=0.04)\nb = tube({PATH}, r=0.04, bend=0)\nc = tube({PATH}, r=0.04, bend=false)"));
    let n = s.get_part("a").unwrap().verts.len();
    assert_eq!(s.get_part("b").unwrap().verts.len(), n);
    assert_eq!(s.get_part("c").unwrap().verts.len(), n);
}

#[test]
fn closed_tube_bend_rounds_every_corner() {
    let s = run("ring = tube([(0.3,0,0),(0,0.3,0),(-0.3,0,0),(0,-0.3,0)], r=0.03, closed=true, bend=0.05)");
    let m = s.get_part("ring").unwrap();
    let bb = m.aabb();
    assert!(bb.max.x < 0.3 + 0.03 - 1e-3, "the corner at +x is rounded: {}", bb.max.x);
}

#[test]
fn revolve_round_rounds_profile_corners_off_the_axis() {
    let prof = "[(0.15,0), (0.18,0.25), (0.165,0.25), (0.135,0.015), (0,0.015), (0,0), (0.15,0)]";
    let s = run(&format!("a = revolve({prof}, segs=48)\nb = revolve({prof}, segs=48, round=0.005)"));
    let (a, b) = (s.get_part("a").unwrap(), s.get_part("b").unwrap());
    assert!(b.verts.len() > a.verts.len());
    let (va, vb) = (a.signed_volume(), b.signed_volume());
    assert!(vb < va && vb > 0.97 * va, "{vb} vs {va}");
    // Same height and footprint: the axis points stay on the axis, the bottom stays at z=0.
    let (ba, bb) = (a.aabb(), b.aabb());
    assert!((ba.min.z - bb.min.z).abs() < 1e-9 && (ba.max.z - bb.max.z).abs() < 1e-3);
}
