//! Booleans on a part reshaped by a non-affine deform.
//!
//! A sphere cut flat underneath has one long-edged fan cap. Its pre-deform refinement used to
//! split every triangle 4-way as soon as one edge was too long, so the whole dome became fans of
//! four coplanar triangles which the lattice then bent by 1e-5..1e-3 rad. Cutting thin grooves
//! into that surface left non-manifold seams whatever the groove offset (the mouse of the
//! computer-desk test). Only the long edges are split now, so the dome keeps its own facets.
use sculta_core::invariants::MeshInvariants;
use sculta_core::Scene;
use sculta_lang::{eval_script, Dialect};

const BODY: &str = "sphere(1, segs=64, rings=32) | scale(31, 58, 40) | move(0, 0, -9) \
    | cut(box(100, 140, 60), at=(0, 0, -30)) \
    | deform(\"lattice\", corners=[(-31,-58,0),(31,-58,0),(-31,58,0),(31,58,0),\
(-27,-58,21),(27,-58,21),(-31,58,36),(31,58,36)])";

fn eval_part(src: &str) -> Result<MeshInvariants, String> {
    let mut s = Scene::new();
    s.strict_manifold = true;
    eval_script(&mut s, Dialect::Pipe, &format!("units(\"mm\")\n{src}"))?;
    Ok(MeshInvariants::compute(s.get_part("p").expect("part p")))
}

#[test]
fn thin_grooves_cut_after_a_lattice_deform_stay_watertight() {
    let body = eval_part(&format!("p = {BODY}")).expect("deformed body");
    assert!(body.is_valid_solid(), "deformed body must be a valid solid");
    // Lengthwise grooves through the whole height (coplanar with the flat bottom) and crosswise
    // grooves into the dome, at several offsets and widths: each removes material and leaves a
    // closed manifold solid.
    let grooves = [
        "box(0.8, 52, 60), at=(0, -36, 30)",
        "box(0.8, 52, 60), at=(0.13, -36, 30)",
        "box(2.0, 52, 60), at=(-3.9, -36, 30)",
        "box(0.8, 52, 20), at=(5.3, -36, 30)",
        "box(5, 30, 20), at=(5.3, -10, 30)",
        "box(70, 0.8, 60), at=(0, -10.3, 40)",
        "box(70, 2.0, 60), at=(0, 1.1, 40)",
    ];
    for g in grooves {
        let inv = eval_part(&format!("p = {BODY} | cut({g})"))
            .unwrap_or_else(|e| panic!("cut({g}): {e}"));
        assert!(inv.is_valid_solid(), "cut({g}) must leave a valid solid");
        assert!(
            inv.volume < body.volume - 1.0,
            "cut({g}) removed no material: {} vs {}",
            inv.volume,
            body.volume
        );
    }
}

#[test]
fn deforms_keep_short_facets_and_still_cut_cleanly() {
    // The cap is the only part with edges past the refinement target: the 64x32 dome must not be
    // refined 4-way along with it (the old pass gave 28640 faces here).
    let mut s = Scene::new();
    s.strict_manifold = true;
    eval_script(&mut s, Dialect::Pipe, &format!("units(\"mm\")\np = {BODY}"))
        .expect("deformed body");
    let faces = s.get_part("p").expect("part p").faces.len();
    assert!(faces < 8_000, "dome was refined uniformly: {faces} faces");

    // Twist and taper bend the same refined surface; a pocket cut into it must stay manifold.
    for deform in [
        "deform(\"twist\", axis=z, angle=10)",
        "deform(\"taper\", axis=z, factor=0.3)",
    ] {
        let src = format!(
            "p = sphere(1, segs=64, rings=32) | scale(31, 58, 40) | move(0, 0, -9) \
             | cut(box(100, 140, 60), at=(0, 0, -30)) | {deform} | cut(box(5, 30, 20), at=(5.3, -10, 30))"
        );
        let inv = eval_part(&src).unwrap_or_else(|e| panic!("{deform}: {e}"));
        assert!(
            inv.is_valid_solid(),
            "{deform} then cut must leave a valid solid"
        );
    }
}

#[test]
fn deform_refinement_splits_only_long_edges_without_t_junctions() {
    use sculta_core::deform::subdivide_for_deform;
    use sculta_core::primitives::make_box;
    // A 12 x 1 x 1 bar refined to 6 steps along x: the long edges reach the 2-unit target, the
    // unit-long cross edges are never split, and the result stays a closed manifold of the same volume.
    let bar = make_box(12.0, 1.0, 1.0, 1);
    let out = subdivide_for_deform(&bar, 'x', 6, 1);
    let inv = MeshInvariants::compute(&out);
    assert!(inv.is_valid_solid(), "refined bar must stay a valid solid");
    assert!(
        (inv.volume - 12.0).abs() < 1e-9,
        "volume changed: {}",
        inv.volume
    );
    let mut max_e = 0.0f64;
    for f in &out.faces {
        for i in 0..f.verts.len() {
            let (a, b) = (
                out.verts[f.verts[i]],
                out.verts[f.verts[(i + 1) % f.verts.len()]],
            );
            let d = b - a;
            max_e = max_e.max(d.len());
            // An end cap (x = +-6) keeps its unit edges: only its diagonal may be split.
            if a.x.abs() > 5.999 && b.x.abs() > 5.999 {
                assert!(d.len() > 0.99, "short cap edge was split: {a:?} -> {b:?}");
            }
        }
    }
    assert!(
        max_e <= 2.0 * 1.15 + 1e-9,
        "longest edge {max_e} above the target"
    );
}
