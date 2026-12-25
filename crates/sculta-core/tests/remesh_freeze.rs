//! Behaviour freeze for `remesh_voxel`: the Surface Nets core it shares with `smooth_boolean`
//! was extracted into `contour.rs`; the remesh output must stay bit-identical. The hashes below
//! were recorded on upstream v0.5.1, whose remesh has no such extraction.
use sculta_core::boolean::{boolean_op, BoolOp};
use sculta_core::math::Vec3;
use sculta_core::mesh::PolyMesh;
use sculta_core::primitives::{make_box, make_cylinder, make_sphere, make_torus};
use sculta_core::remesh::remesh_voxel;

/// FNV-1a over vertex bits, face vertex lists, op ids and tags.
fn mesh_hash(m: &PolyMesh) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut word = |w: u64| {
        for b in w.to_le_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    word(m.verts.len() as u64);
    for v in &m.verts {
        word(v.x.to_bits());
        word(v.y.to_bits());
        word(v.z.to_bits());
    }
    word(m.faces.len() as u64);
    for f in &m.faces {
        word(f.verts.len() as u64);
        for &vi in &f.verts {
            word(vi as u64);
        }
        word(u64::from(f.op_id));
        word(u64::from(f.mat_id));
        for t in &f.tags {
            for b in t.as_str().bytes() {
                word(u64::from(b));
            }
        }
    }
    h
}

fn thin_diag() -> PolyMesh {
    let mut a = make_box(2.0, 0.12, 1.0, 1);
    a.rotate_deg(0.0, 0.0, 37.0);
    let mut b = make_box(0.15, 1.5, 0.15, 2);
    b.rotate_deg(41.0, 0.0, 23.0);
    let mut c = make_box(0.5, 0.5, 0.5, 3);
    c.rotate_deg(45.0, 35.26, 0.0);
    c.translate(Vec3::new(0.8, 0.0, 0.0));
    let mut b2 = b.clone();
    b2.translate(Vec3::new(-0.6, 0.0, 0.3));
    a.append_mesh(&b2);
    a.append_mesh(&c);
    a
}

fn shapes() -> Vec<(&'static str, PolyMesh, f64)> {
    let sphere = make_sphere(1.0, 32, 16, 1);
    let bx = make_box(2.0, 1.0, 0.6, 1);
    let torus = make_torus(1.0, 0.3, 32, 16, 1);
    // Two boxes touching along an edge: exercises the manifold repair.
    let a = make_box(1.0, 1.0, 1.0, 1);
    let mut b = make_box(1.0, 1.0, 1.0, 2);
    b.translate(Vec3::new(1.0, 1.0, 0.0));
    let mut edge_pair = a;
    edge_pair.append_mesh(&b);
    let mut cyl = make_cylinder(0.4, 2.0, 24, 1);
    cyl.rotate_deg(30.0, 10.0, 0.0);
    let cut = boolean_op(&make_box(1.5, 1.5, 1.5, 1), &make_sphere(0.9, 24, 12, 2), BoolOp::Difference, None, 3)
        .expect("box minus sphere");
    vec![
        ("sphere", sphere, 0.1),
        ("box", bx, 0.07),
        ("torus", torus, 0.05),
        ("edge_pair", edge_pair, 0.1),
        ("cyl_tilted", cyl, 0.06),
        ("box_minus_sphere", cut, 0.05),
        ("sphere_auto", make_sphere(0.7, 24, 12, 1), 0.0),
        // Hits the 128-cells-per-axis cap.
        ("sphere_capped", make_sphere(1.0, 48, 24, 1), 0.005),
        // Thin sheet + sharp diagonal features: exercises the manifold repair.
        ("thin_diag", thin_diag(), 0.09),
    ]
}

#[test]
fn remesh_voxel_output_is_frozen() {
    let mut got = Vec::new();
    for (name, mesh, voxel) in shapes() {
        let out = remesh_voxel(&mesh, voxel, 7).expect("remesh");
        got.push((name, mesh_hash(&out)));
    }
    for (name, h) in &got {
        println!("(\"{name}\", 0x{h:016x}),");
    }
    let expected: &[(&str, u64)] = &[
        ("sphere", 0x8998_e059_a16d_bf04),
        ("box", 0x0942_e066_b21d_114e),
        ("torus", 0xd45c_ad13_fe82_f3ac),
        ("edge_pair", 0x969a_e3e1_4586_4549),
        ("cyl_tilted", 0xa73d_81dc_b50b_23d4),
        ("box_minus_sphere", 0xd23b_5e50_559a_7fe4),
        ("sphere_auto", 0xb344_64e6_8dd4_732f),
        ("sphere_capped", 0x4169_c06a_db0b_600c),
        ("thin_diag", 0xb471_affa_e2fe_cacd),
    ];
    assert_eq!(got.len(), expected.len());
    for ((n, h), (en, eh)) in got.iter().zip(expected) {
        assert_eq!(n, en);
        assert_eq!(h, eh, "remesh output changed for {n}");
    }
}
