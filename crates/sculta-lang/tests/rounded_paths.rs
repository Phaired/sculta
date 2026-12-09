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

#[test]
fn tube_radius_list_tapers_along_the_path() {
    // A straight cone-like tube: r 0.1 at the base, 0.02 at the tip, height 1.
    let s = run("a = tube([(0,0,0),(0,0,1)], r=[0.1,0.02], segs=48)\nb = tube([(0,0,0),(0,0,0.5),(0,0,1)], r=[0.1,0.1,0.02], segs=48)");
    let a = s.get_part("a").unwrap();
    let cone = std::f64::consts::PI / 3.0 * (0.01 + 0.1 * 0.02 + 0.0004);
    assert!((a.signed_volume() - cone).abs() < 0.03 * cone, "frustum volume {} vs {cone}", a.signed_volume());
    let top = a.verts.iter().filter(|v| v.z > 0.999).map(|v| v.x.hypot(v.y)).fold(0.0, f64::max);
    assert!((top - 0.02).abs() < 1e-6, "tip radius {top}");
    // One radius per point: straight to the middle, then tapering.
    let b = s.get_part("b").unwrap();
    let mid = b.verts.iter().filter(|v| (v.z - 0.5).abs() < 1e-9).map(|v| v.x.hypot(v.y)).fold(0.0, f64::max);
    assert!((mid - 0.1).abs() < 1e-6, "middle radius {mid}");
    assert!(b.signed_volume() > a.signed_volume());
}

#[test]
fn tube_smooth_runs_a_curve_through_the_points() {
    let s = run(&format!("a = tube({PATH}, r=0.04)\nb = tube({PATH}, r=[0.05,0.01], smooth=true)\nc = tube({PATH}, r=0.04, smooth=3)"));
    let (a, b, c) = (s.get_part("a").unwrap(), s.get_part("b").unwrap(), s.get_part("c").unwrap());
    assert!(b.verts.len() > 6 * a.verts.len() && c.verts.len() > 2 * a.verts.len());
    // The curve starts and ends on the given points: the tapered tip sits at x = 0.8.
    let tip = b.verts.iter().map(|v| v.x).fold(f64::MIN, f64::max);
    assert!((tip - 0.8).abs() < 0.011, "tip at {tip}");
    let mut sc = Scene::new();
    let err = eval_script(&mut sc, Dialect::Pipe, &format!("t = tube({PATH}, r=0.04, smooth=true, bend=0.1)")).expect_err("both reshape the path");
    assert!(err.contains("use one"), "{err}");
    let err = eval_script(&mut sc, Dialect::Pipe, &format!("t = tube({PATH}, r=[0.04, 0])")).expect_err("zero radius");
    assert!(err.contains("r= must be"), "{err}");
}

#[test]
fn long_spring_paths_fit_and_pipe_steps_name_their_place() {
    // 20 turns at 24 points per turn: 481 points, past the old 256-point limit.
    let s = run("spring = tube([(0.05*cos(t*0.2618), 0.05*sin(t*0.2618), 0.006*t) for t in range(481)], r=0.004)");
    assert!(s.get_part("spring").unwrap().aabb().max.z > 2.87);
    let mut sc = Scene::new();
    // (`allow(...)` alone is accepted: it applies to the parts after it)
    let err = eval_script(&mut sc, Dialect::Pipe, "b = box(1, 1, 1)\nbulge(0.01)").expect_err("bulge is a pipe step");
    assert!(err.contains("is a pipe step") && err.contains("| bulge("), "{err}");
}
