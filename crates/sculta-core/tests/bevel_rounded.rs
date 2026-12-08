//! Rounded general bevel: `bevel(all|sharp, r, segs > 1)` on arbitrary polyhedra used to fall back
//! to a one-segment chamfer. Every selected edge now gets a `segs`-step arc and every corner a
//! rounded patch, sharing their vertices so the solid stays closed.
use sculta_core::boolean::{
    boolean_op, check_self_intersections, BoolOp, OverlapCheck, SELF_INTERSECTION_BUDGET,
};
use sculta_core::invariants::MeshInvariants;
use sculta_core::math::Vec3;
use sculta_core::mesh::PolyMesh;
use sculta_core::ops::bevel_edges_with_warning;
use sculta_core::primitives::{make_box, make_cone, make_cylinder, make_extrude_2d};
use sculta_core::selector::EdgeSelector;

fn rounded(mesh: &PolyMesh, sel: &EdgeSelector, r: f64, segs: usize) -> PolyMesh {
    let (out, warn) = bevel_edges_with_warning(mesh, sel, r, segs, 7).expect("rounded bevel");
    assert!(warn.is_none(), "unexpected warning: {warn:?}");
    let inv = MeshInvariants::compute(&out);
    assert!(
        inv.is_valid_solid(),
        "rounded bevel must be a valid solid: {inv:?}"
    );
    assert_eq!(
        check_self_intersections(&out, SELF_INTERSECTION_BUDGET),
        OverlapCheck::Clear,
        "rounded bevel must not self-intersect"
    );
    out
}

#[test]
fn box_all_edges_round_onto_the_offset_cube() {
    // A rounded cube is the 16-unit inner cube grown by r = 2: every vertex of the result (flat
    // faces, edge arcs, corner patches) lies exactly r away from that inner cube.
    let a: f64 = 20.0;
    let r: f64 = 2.0;
    let exact = (a - 2.0 * r).powi(3)
        + 6.0 * r * (a - 2.0 * r).powi(2)
        + 3.0 * std::f64::consts::PI * r * r * (a - 2.0 * r)
        + 4.0 / 3.0 * std::f64::consts::PI * r.powi(3);
    let chamfer = MeshInvariants::compute(
        &bevel_edges_with_warning(&make_box(a, a, a, 1), &EdgeSelector::All, r, 1, 7)
            .unwrap()
            .0,
    )
    .volume;
    let mut last_gap = f64::INFINITY;
    for segs in [2, 4, 8] {
        let out = rounded(&make_box(a, a, a, 1), &EdgeSelector::All, r, segs);
        let h = a * 0.5 - r;
        for &p in &out.verts {
            let q = Vec3::new(p.x.clamp(-h, h), p.y.clamp(-h, h), p.z.clamp(-h, h));
            assert!(
                ((p - q).len() - r).abs() < 1e-9,
                "segs={segs}: vertex {p:?} is {} from the inner cube",
                (p - q).len()
            );
        }
        let vol = MeshInvariants::compute(&out).volume;
        assert!(
            vol > chamfer + 1.0 && vol < exact,
            "segs={segs}: volume {vol} not between chamfer {chamfer} and round {exact}"
        );
        let gap = exact - vol;
        assert!(
            gap < last_gap,
            "segs={segs}: more segments must get closer to the true round"
        );
        last_gap = gap;
    }
    assert!(
        last_gap < 0.002 * exact,
        "segs=8 is still {last_gap} below the true round"
    );
}

#[test]
fn concave_and_mixed_corners_round_watertight() {
    let cube = make_box(20.0, 20.0, 20.0, 1);
    // Notch through the whole height (concave vertical edge, mixed 3-edge corners) and a corner
    // pocket (a fully concave corner and three mixed ones).
    let notch = boolean_op(
        &cube,
        &{
            let mut t = make_box(10.0, 10.0, 30.0, 2);
            t.translate(Vec3::new(5.0, 5.0, 0.0));
            t
        },
        BoolOp::Difference,
        None,
        3,
    )
    .unwrap();
    let pocket = boolean_op(
        &cube,
        &{
            let mut t = make_box(10.0, 10.0, 10.0, 2);
            t.translate(Vec3::new(5.0, 5.0, 5.0));
            t
        },
        BoolOp::Difference,
        None,
        3,
    )
    .unwrap();
    // A boss on a plate: concave fillets all around its foot.
    let boss = boolean_op(
        &make_box(30.0, 20.0, 10.0, 1),
        &{
            let mut t = make_box(10.0, 10.0, 10.0, 2);
            t.translate(Vec3::new(0.0, 0.0, 10.0));
            t
        },
        BoolOp::Union,
        None,
        3,
    )
    .unwrap();
    for (name, m) in [("notch", &notch), ("pocket", &pocket), ("boss", &boss)] {
        for sel in [EdgeSelector::All, EdgeSelector::Sharp { min_deg: 35.0 }] {
            let before = MeshInvariants::compute(m).volume;
            let out = rounded(m, &sel, 1.5, 4);
            let after = MeshInvariants::compute(&out).volume;
            assert!(
                (after - before).abs() > 1.0,
                "{name}: rounding changed nothing ({before} -> {after})"
            );
            assert!(
                out.faces.len() > 4 * m.faces.len(),
                "{name}: no arc faces were made"
            );
        }
    }
}

#[test]
fn extruded_profiles_cylinders_and_apexes_round_watertight() {
    // L profile: convex and concave vertical edges, 3-edge corners at both caps.
    let l = make_extrude_2d(
        &[
            (0.0, 0.0),
            (20.0, 0.0),
            (20.0, 5.0),
            (5.0, 5.0),
            (5.0, 15.0),
            (0.0, 15.0),
        ],
        0.0,
        8.0,
        1,
    )
    .unwrap();
    rounded(&l, &EdgeSelector::All, 1.0, 4);
    // Cylinder rims: each rim vertex joins two selected edges (mitred arcs shared by both strips).
    rounded(
        &make_cylinder(10.0, 20.0, 32, 1),
        &EdgeSelector::Sharp { min_deg: 35.0 },
        1.0,
        4,
    );
    // Hexagonal prism, all edges: 3-edge corners whose fillets do not share a centre.
    rounded(&make_cylinder(10.0, 20.0, 6, 1), &EdgeSelector::All, 2.0, 4);
    // Plate with a round through-hole: triangulated caps, rim vertices joining two selected edges
    // beside a multi-triangle coplanar sector (the width is clamped by the cap triangulation).
    let plate = boolean_op(
        &make_box(40.0, 30.0, 10.0, 1),
        &make_cylinder(5.0, 20.0, 32, 2),
        BoolOp::Difference,
        None,
        3,
    )
    .unwrap();
    for sel in [EdgeSelector::Sharp { min_deg: 35.0 }, EdgeSelector::All] {
        let (out, _clamped) =
            bevel_edges_with_warning(&plate, &sel, 1.0, 4, 7).expect("rounded plate");
        assert!(
            MeshInvariants::compute(&out).is_valid_solid(),
            "rounded plate must be a valid solid"
        );
        assert!(
            out.faces.len() > 2 * plate.faces.len(),
            "no arc faces were made on the plate"
        );
    }
    // Square pyramid: four edges meet at the apex (fan corner).
    rounded(
        &make_cone(10.0, 0.0, 10.0, 4, 1),
        &EdgeSelector::All,
        1.0,
        3,
    );
}

#[test]
fn rounded_bevel_is_deterministic() {
    let build = || {
        let m = make_extrude_2d(
            &[
                (0.0, 0.0),
                (20.0, 0.0),
                (20.0, 5.0),
                (5.0, 5.0),
                (5.0, 15.0),
                (0.0, 15.0),
            ],
            0.0,
            8.0,
            1,
        )
        .unwrap();
        let out = rounded(&m, &EdgeSelector::All, 1.0, 4);
        (
            out.verts
                .iter()
                .map(|v| [v.x.to_bits(), v.y.to_bits(), v.z.to_bits()])
                .collect::<Vec<_>>(),
            out.faces
                .iter()
                .map(|f| f.verts.to_vec())
                .collect::<Vec<_>>(),
        )
    };
    let first = build();
    for _ in 0..4 {
        assert_eq!(
            build(),
            first,
            "rounded bevel must be byte-for-byte reproducible"
        );
    }
}
