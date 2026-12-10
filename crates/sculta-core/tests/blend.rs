//! Smooth (blended) booleans on the shared sparse SDF grid.
use sculta_core::blend::{smooth_boolean, BlendOperand};
use sculta_core::boolean::BoolOp;
use sculta_core::invariants::MeshInvariants;
use sculta_core::math::Vec3;
use sculta_core::mesh::PolyMesh;
use sculta_core::primitives::{make_box, make_sphere};
use std::time::Instant;

fn sphere_at(r: f64, c: Vec3) -> PolyMesh {
    let mut s = make_sphere(r, 64, 32, 1);
    s.translate(c);
    s
}

fn box_at(sx: f64, sy: f64, sz: f64, c: Vec3) -> PolyMesh {
    let mut b = make_box(sx, sy, sz, 1);
    b.translate(c);
    b
}

/// Strict-mode validity: closed, consistently wound 2-manifold without degenerate faces.
fn assert_strict(m: &PolyMesh, what: &str) -> MeshInvariants {
    let inv = MeshInvariants::compute(m);
    assert!(inv.watertight, "{what}: not watertight ({inv:?})");
    assert!(inv.consistent_winding, "{what}: inconsistent winding");
    assert_eq!(inv.non_manifold_edges, 0, "{what}: non-manifold edges");
    assert_eq!(inv.non_manifold_verts, 0, "{what}: non-manifold verts");
    assert_eq!(inv.boundary_edges, 0, "{what}: boundary edges");
    assert_eq!(inv.degenerate_faces, 0, "{what}: degenerate faces");
    assert!(inv.signed_volume > 0.0, "{what}: inward winding");
    assert!(m.faces.iter().all(|f| f.has_tag("blend") && f.op_id == 9), "{what}: face tags");
    inv
}

/// Generalized winding number of `p` with respect to the (closed) mesh.
fn winding(m: &PolyMesh, p: Vec3) -> f64 {
    let mut sum = 0.0;
    for fi in 0..m.faces.len() {
        for [a, b, c] in m.triangulate_face(fi) {
            let (a, b, c) = (m.verts[a] - p, m.verts[b] - p, m.verts[c] - p);
            let (la, lb, lc) = (a.len(), b.len(), c.len());
            let det = a.dot(b.cross(c));
            let den = la * lb * lc + a.dot(b) * lc + b.dot(c) * la + c.dot(a) * lb;
            sum += 2.0 * det.atan2(den);
        }
    }
    sum / (4.0 * std::f64::consts::PI)
}

fn inside(m: &PolyMesh, p: Vec3) -> bool {
    winding(m, p) > 0.5
}

#[test]
fn two_spheres_union_blend_fills_the_neck() {
    let a = sphere_at(1.0, Vec3::new(-0.9, 0.0, 0.0));
    let b = sphere_at(1.0, Vec3::new(0.9, 0.0, 0.0));
    let (sharp, rs) = smooth_boolean(&a, &[(BoolOp::Union, &b, 0.0)], 0.04, 9).expect("sharp");
    let (soft, rb) = smooth_boolean(&a, &[(BoolOp::Union, &b, 0.4)], 0.04, 9).expect("blend");
    let is = assert_strict(&sharp, "sharp");
    let ib = assert_strict(&soft, "blend");
    assert_eq!(is.components, 1);
    assert_eq!(ib.components, 1);
    assert!(ib.volume > is.volume + 0.01, "blend {} vs sharp {}", ib.volume, is.volume);
    // The sharp seam circle has radius sqrt(1 - 0.81) = 0.436; the blend fills the neck past it.
    let seam = Vec3::new(0.0, 0.52, 0.0);
    assert!(!inside(&sharp, seam), "sharp union must keep the crease");
    assert!(inside(&soft, seam), "blended union must fill the neck");
    // Near-surface check: the blended neck surface on the x = 0 plane lies beyond the seam circle.
    let neck_r = soft
        .verts
        .iter()
        .filter(|v| v.x.abs() < 0.03)
        .map(|v| (v.y * v.y + v.z * v.z).sqrt())
        .fold(f64::INFINITY, f64::min);
    assert!(neck_r > 0.5, "neck radius {neck_r}");
    assert!(rs.samples > 0 && rb.samples > 0);
    assert!((rb.voxel - 0.04).abs() < 1e-12 && !rb.coarsened);
}

#[test]
fn near_touching_parts_join_into_one_shell_only_with_blend() {
    let r = 0.2;
    let gap = 0.3 * r;
    let a = box_at(1.0, 1.0, 1.0, Vec3::new(-0.5 - gap / 2.0, 0.0, 0.0));
    let b = box_at(1.0, 1.0, 1.0, Vec3::new(0.5 + gap / 2.0, 0.0, 0.0));
    let (sharp, _) = smooth_boolean(&a, &[(BoolOp::Union, &b, 0.0)], 0.02, 9).expect("sharp");
    let (soft, _) = smooth_boolean(&a, &[(BoolOp::Union, &b, r)], 0.02, 9).expect("blend");
    let is = assert_strict(&sharp, "sharp");
    let ib = assert_strict(&soft, "blend");
    assert_eq!(is.components, 2, "blend 0 keeps the two parts apart");
    assert_eq!(ib.components, 1, "blend bridges the gap into one shell");
    assert!(inside(&soft, Vec3::ZERO));
    assert!(!inside(&sharp, Vec3::ZERO));
}

#[test]
fn box_minus_sphere_gives_a_rounded_pit() {
    let bx = box_at(2.0, 2.0, 2.0, Vec3::ZERO);
    let s = sphere_at(0.8, Vec3::new(0.0, 0.0, 1.0));
    let (sharp, _) = smooth_boolean(&bx, &[(BoolOp::Difference, &s, 0.0)], 0.04, 9).expect("sharp");
    let (soft, _) = smooth_boolean(&bx, &[(BoolOp::Difference, &s, 0.25)], 0.04, 9).expect("blend");
    let is = assert_strict(&sharp, "sharp");
    let ib = assert_strict(&soft, "blend");
    assert_eq!(ib.components, 1);
    assert!(!inside(&soft, Vec3::new(0.0, 0.0, 0.5)), "pit is hollow");
    assert!(inside(&soft, Vec3::new(0.0, 0.0, -0.5)), "below the pit is solid");
    // Rounding the convex pit rim removes material.
    assert!(ib.volume < is.volume - 0.005, "blend {} vs sharp {}", ib.volume, is.volume);
    // At the rim the sharp cut leaves a corner at radius 0.8 on the top face; the blend pulls the
    // top face back: no vertex of the blended mesh sits on the top plane near the rim.
    let rim_top = soft
        .verts
        .iter()
        .filter(|v| v.z > 0.99)
        .map(|v| (v.x * v.x + v.y * v.y).sqrt())
        .fold(f64::INFINITY, f64::min);
    assert!(rim_top > 0.85, "rounded rim starts beyond the sharp one ({rim_top})");
}

#[test]
fn intersect_with_blend_is_valid() {
    let bx = box_at(1.6, 1.6, 1.6, Vec3::ZERO);
    let s = sphere_at(1.0, Vec3::ZERO);
    let (m, _) = smooth_boolean(&bx, &[(BoolOp::Intersect, &s, 0.2)], 0.04, 9).expect("intersect");
    let inv = assert_strict(&m, "intersect");
    assert_eq!(inv.components, 1);
    assert!(inv.volume < 1.6f64.powi(3) && inv.volume < 4.19);
}

#[test]
fn single_sphere_reproduces_its_radius() {
    let s = make_sphere(1.0, 96, 48, 1);
    let h = 0.05;
    let (m, rep) = smooth_boolean(&s, &[], h, 9).expect("sphere");
    assert_strict(&m, "sphere");
    let worst = m.verts.iter().map(|v| (v.len() - 1.0).abs()).fold(0.0, f64::max);
    println!("sphere radius error: max {worst:.5} (h = {h}), samples {} of {} nodes", rep.samples, rep.grid_nodes);
    assert!(worst < 0.5 * h, "radius error {worst} (h = {h})");
    assert!(rep.samples < rep.grid_nodes);

    // A far operand on the same grid leaves the sphere unchanged (to the same tolerance).
    let far = sphere_at(0.3, Vec3::new(5.0, 0.0, 0.0));
    let (m2, _) = smooth_boolean(&s, &[(BoolOp::Union, &far, 0.2)], h, 9).expect("far");
    let inv2 = assert_strict(&m2, "far");
    assert_eq!(inv2.components, 2);
    let worst2 = m2
        .verts
        .iter()
        .filter(|v| v.x < 2.0)
        .map(|v| (v.len() - 1.0).abs())
        .fold(0.0, f64::max);
    assert!(worst2 < 0.5 * h, "radius error with far operand {worst2}");
}

#[test]
fn chained_operands_and_auto_voxel() {
    let a = sphere_at(0.6, Vec3::new(-0.7, 0.0, 0.0));
    let b = sphere_at(0.6, Vec3::new(0.7, 0.0, 0.0));
    let c = sphere_at(0.5, Vec3::new(0.0, 0.0, 0.6));
    let d = box_at(0.4, 0.4, 2.0, Vec3::new(0.0, 0.0, 0.0));
    let ops: [BlendOperand<'_>; 3] =
        [(BoolOp::Union, &b, 0.3), (BoolOp::Union, &c, 0.2), (BoolOp::Difference, &d, 0.1)];
    let (m, rep) = smooth_boolean(&a, &ops, 0.0, 9).expect("chain");
    assert_strict(&m, "chain");
    // Auto voxel: smallest positive blend radius / 4, here 0.1 / 4.
    assert!((rep.voxel - 0.025).abs() < 1e-12, "auto voxel {}", rep.voxel);
    assert!(!inside(&m, Vec3::new(0.0, 0.0, 0.3)), "the box was cut away");
}

#[test]
fn same_input_gives_identical_output() {
    let a = sphere_at(1.0, Vec3::new(-0.8, 0.1, 0.0));
    let b = box_at(1.2, 0.8, 0.9, Vec3::new(0.7, 0.0, 0.2));
    let run = || smooth_boolean(&a, &[(BoolOp::Union, &b, 0.3)], 0.035, 9).expect("run").0;
    let (m1, m2) = (run(), run());
    assert_eq!(m1.verts.len(), m2.verts.len());
    assert!(m1.verts.iter().zip(&m2.verts).all(|(p, q)| {
        p.x.to_bits() == q.x.to_bits() && p.y.to_bits() == q.y.to_bits() && p.z.to_bits() == q.z.to_bits()
    }));
    assert_eq!(m1.faces.len(), m2.faces.len());
    assert!(m1.faces.iter().zip(&m2.faces).all(|(f, g)| f.verts == g.verts));
}

#[test]
fn hollow_base_with_inner_cavity_is_accepted() {
    let mut shell = make_sphere(1.0, 48, 24, 1);
    let mut cavity = make_sphere(0.6, 48, 24, 1);
    cavity.flip_winding();
    shell.append_mesh(&cavity);
    let bump = sphere_at(0.4, Vec3::new(1.0, 0.0, 0.0));
    let (m, _) = smooth_boolean(&shell, &[(BoolOp::Union, &bump, 0.15)], 0.04, 9).expect("hollow base");
    let inv = assert_strict(&m, "hollow");
    assert_eq!(inv.components, 2, "outer skin + cavity wall");
    assert!(!inside(&m, Vec3::ZERO), "cavity stays empty");
    assert!(inside(&m, Vec3::new(0.0, 0.0, 0.8)), "wall stays solid");
}

#[test]
fn rejects_open_and_overlapping_operands() {
    let mut open = make_box(1.0, 1.0, 1.0, 1);
    open.faces.pop();
    let err = smooth_boolean(&open, &[], 0.05, 9).expect_err("open base");
    assert!(err.contains("remesh()"), "{err}");

    let mut pair = sphere_at(0.6, Vec3::new(-0.3, 0.0, 0.0));
    pair.append_mesh(&sphere_at(0.6, Vec3::new(0.3, 0.0, 0.0)));
    let cutter = sphere_at(0.3, Vec3::new(0.0, 0.0, 0.6));
    let err = smooth_boolean(&pair, &[(BoolOp::Difference, &cutter, 0.1)], 0.05, 9).expect_err("overlap");
    assert!(err.contains("overlapping"), "{err}");
}

#[test]
fn coarsening_is_reported() {
    let a = sphere_at(1.0, Vec3::ZERO);
    let far = sphere_at(1.0, Vec3::new(40.0, 40.0, 40.0));
    let (m, rep) = smooth_boolean(&a, &[(BoolOp::Union, &far, 0.0)], 0.01, 9).expect("coarsened");
    assert_strict(&m, "coarsened");
    assert!(rep.coarsened && rep.voxel > 0.01);
    assert!(rep.warnings.iter().any(|w| w.contains("coarsened") && w.contains("0.01")), "{:?}", rep.warnings);
}

/// ~20 overlapping ellipsoids forming a 1.8 m standing figure.
fn body_parts() -> Vec<PolyMesh> {
    // (centre, radii, rotation about x, y in degrees)
    let parts: &[([f64; 3], [f64; 3], f64, f64)] = &[
        ([0.0, 0.0, 1.66], [0.085, 0.10, 0.12], 0.0, 0.0),   // head
        ([0.0, 0.0, 1.50], [0.055, 0.055, 0.08], 0.0, 0.0),  // neck
        ([0.0, 0.0, 1.30], [0.19, 0.12, 0.17], 0.0, 0.0),    // chest
        ([0.0, 0.0, 1.10], [0.16, 0.10, 0.14], 0.0, 0.0),    // belly
        ([0.0, 0.0, 0.93], [0.18, 0.11, 0.11], 0.0, 0.0),    // pelvis
        ([-0.21, 0.0, 1.38], [0.08, 0.08, 0.07], 0.0, 0.0),  // shoulder L
        ([0.21, 0.0, 1.38], [0.08, 0.08, 0.07], 0.0, 0.0),   // shoulder R
        ([-0.25, 0.0, 1.20], [0.05, 0.05, 0.17], 0.0, 8.0),  // upper arm L
        ([0.25, 0.0, 1.20], [0.05, 0.05, 0.17], 0.0, -8.0),  // upper arm R
        ([-0.28, 0.0, 0.94], [0.04, 0.04, 0.14], 0.0, 4.0),  // forearm L
        ([0.28, 0.0, 0.94], [0.04, 0.04, 0.14], 0.0, -4.0),  // forearm R
        ([-0.29, 0.0, 0.76], [0.025, 0.05, 0.08], 0.0, 0.0), // hand L
        ([0.29, 0.0, 0.76], [0.025, 0.05, 0.08], 0.0, 0.0),  // hand R
        ([-0.10, 0.0, 0.68], [0.08, 0.08, 0.22], 0.0, 0.0),  // thigh L
        ([0.10, 0.0, 0.68], [0.08, 0.08, 0.22], 0.0, 0.0),   // thigh R
        ([-0.10, 0.0, 0.47], [0.055, 0.055, 0.05], 0.0, 0.0), // knee L
        ([0.10, 0.0, 0.47], [0.055, 0.055, 0.05], 0.0, 0.0), // knee R
        ([-0.10, 0.0, 0.26], [0.05, 0.05, 0.20], 0.0, 0.0),  // shin L
        ([0.10, 0.0, 0.26], [0.05, 0.05, 0.20], 0.0, 0.0),   // shin R
        ([-0.10, -0.06, 0.03], [0.045, 0.12, 0.035], 0.0, 0.0), // foot L
        ([0.10, -0.06, 0.03], [0.045, 0.12, 0.035], 0.0, 0.0), // foot R
    ];
    parts
        .iter()
        .map(|&(c, r, rx, ry)| {
            let mut m = make_sphere(1.0, 48, 24, 1);
            m.scale(Vec3::new(r[0], r[1], r[2]));
            m.rotate_deg(rx, ry, 0.0);
            m.translate(Vec3::new(c[0], c[1], c[2]));
            m
        })
        .collect()
}

fn run_body(h: f64) {
    let parts = body_parts();
    let ops: Vec<BlendOperand<'_>> = parts[1..].iter().map(|m| (BoolOp::Union, m, 0.02)).collect();
    let t = Instant::now();
    let (m, rep) = smooth_boolean(&parts[0], &ops, h, 9).expect("body");
    let dt = t.elapsed();
    let inv = assert_strict(&m, "body");
    println!(
        "body h={:.1}mm: {:.2}s samples={:.2}M grid={:.1}M nodes ({:.1}%) faces={} verts={} components={} vol={:.4} coarsened={} warnings={:?}",
        rep.voxel * 1e3,
        dt.as_secs_f64(),
        rep.samples as f64 / 1e6,
        rep.grid_nodes as f64 / 1e6,
        100.0 * rep.samples as f64 / rep.grid_nodes as f64,
        m.faces.len(),
        m.verts.len(),
        inv.components,
        inv.volume,
        rep.coarsened,
        rep.warnings
    );
    assert_eq!(inv.components, 1);
    assert!(rep.samples * 2 < rep.grid_nodes, "sparse grid stays a fraction of the dense one");
}

#[test]
#[ignore = "perf: run with --release -- --ignored --nocapture"]
fn body_sized_blend_3mm() {
    run_body(0.003);
}

#[test]
#[ignore = "perf: run with --release -- --ignored --nocapture"]
fn body_sized_blend_auto_voxel() {
    run_body(0.0);
}

#[test]
#[ignore = "perf: run with --release -- --ignored --nocapture"]
fn body_sized_blend_1mm_hits_sample_budget() {
    run_body(0.001);
}

#[test]
#[ignore = "perf: run with --release -- --ignored --nocapture"]
fn body_sized_blend_2mm() {
    run_body(0.002);
}

/// A small blend radius on a large part: the auto voxel is raised (with a warning) so the result
/// stays under the scene's 200000-face budget instead of failing it.
#[test]
fn auto_voxel_respects_the_face_budget() {
    let parts = body_parts();
    let ops: Vec<BlendOperand<'_>> = parts[1..].iter().map(|m| (BoolOp::Union, m, 0.004)).collect();
    let (m, rep) = smooth_boolean(&parts[0], &ops, 0.0, 9).expect("body");
    assert_strict(&m, "body");
    assert!(m.faces.len() < 200_000, "faces {} over the part budget", m.faces.len());
    assert!(rep.voxel > 0.004 / 4.0, "auto voxel was raised");
    assert!(rep.warnings.iter().any(|w| w.contains("faces")), "warning names the face budget: {:?}", rep.warnings);
    // An explicit voxel is the caller's choice: no raise.
    let (_, rep2) = smooth_boolean(&parts[0], &ops[..1], 0.004, 9).expect("explicit");
    assert!((rep2.voxel - 0.004).abs() < 1e-12);
}
