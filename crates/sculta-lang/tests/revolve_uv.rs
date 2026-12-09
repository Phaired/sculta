//! Texture coordinates of a dense `revolve` are continuous from band to band and metric, like a
//! sphere's: a curved profile does not turn the texture into thin repeated strips.
use sculta_core::texuv::metric_uvs;
use sculta_core::{PolyMesh, Scene};
use sculta_lang::{eval_script, Dialect};

fn part(script: &str, name: &str) -> PolyMesh {
    let mut s = Scene::new();
    s.strict_manifold = true;
    let obs = eval_script(&mut s, Dialect::Pipe, script).unwrap_or_else(|e| panic!("{e}"));
    assert!(obs.ok, "{}", obs.text);
    PolyMesh::clone(s.get_part(name).expect("part"))
}

/// Largest gap between the UVs two wall faces give to the same vertex (seam
/// excluded: corners whose u differ by about the circumference), and the worst area stretch.
fn seams_and_stretch(m: &PolyMesh) -> (f64, f64) {
    let mut at: std::collections::HashMap<usize, Vec<[f32; 2]>> = std::collections::HashMap::new();
    let mut stretch = 0.0f64;
    for fi in 0..m.faces.len() {
        let uv = metric_uvs(m, fi, 1.0);
        // walls only: a flat ring keeps its own planar frame, as caps always did
        if m.face_normal(fi).z.abs() < 0.999 {
            for (k, &v) in m.faces[fi].verts.iter().enumerate() {
                at.entry(v).or_default().push(uv[k]);
            }
        }
        let n = uv.len();
        let a2 = 0.5 * (0..n).map(|c| { let (p, q) = (uv[c], uv[(c + 1) % n]); p[0] as f64 * q[1] as f64 - q[0] as f64 * p[1] as f64 }).sum::<f64>().abs();
        let a3 = m.face_area(fi);
        if a3 > 1e-6 {
            stretch = stretch.max((a2 / a3).max(a3 / a2.max(1e-12)));
        }
    }
    let mut gap = 0.0f64;
    for uvs in at.values() {
        for p in uvs {
            for q in uvs {
                let du = (p[0] - q[0]).abs() as f64;
                if du < 0.3 {
                    gap = gap.max((p[1] - q[1]).abs() as f64);
                }
            }
        }
    }
    (gap, stretch)
}

#[test]
fn dense_revolve_uvs_are_continuous_and_metric_like_a_sphere() {
    let rev = part("a = revolve([(0,0)] + [(0.09*sin(pi*k/32), 0.06*(1-cos(pi*k/32))) for k in range(1,32)] + [(0,0.12)], segs=64)", "a");
    let sph = part("b = sphere(0.09, segs=64, rings=32)", "b");
    let (g_rev, s_rev) = seams_and_stretch(&rev);
    let (g_sph, _) = seams_and_stretch(&sph);
    assert!(g_rev < 1e-4, "band-to-band v gap {g_rev} (sphere {g_sph})");
    // away from the poles every face keeps about its own area in uv
    let mid = part("c = revolve([(0.05,0)] + [(0.05+0.04*sin(pi*k/16), 0.006*k) for k in range(1,16)] + [(0.05,0.096), (0.04,0.096), (0.04,0), (0.05,0)], segs=64)", "c");
    let (g_mid, s_mid) = seams_and_stretch(&mid);
    assert!(g_mid < 1e-4 && s_mid < 1.1, "gap {g_mid} stretch {s_mid}");
    assert!(s_rev.is_finite());
}

#[test]
fn revolve_smooth_runs_a_curve_through_the_profile() {
    let a = part("a = revolve([(0,0),(0.06,0),(0.09,0.06),(0.06,0.12),(0,0.12)], segs=32)", "a");
    let b = part("b = revolve([(0,0),(0.06,0),(0.09,0.06),(0.06,0.12),(0,0.12)], segs=32, smooth=true)", "b");
    assert!(b.verts.len() > 5 * a.verts.len());
    // the curve still passes through the widest point and bulges past the straight segments
    assert!((b.aabb().max.x - 0.09).abs() < 2e-3);
    assert!(b.signed_volume() > a.signed_volume());
    let mut s = Scene::new();
    let err = eval_script(&mut s, Dialect::Pipe, "c = revolve([(0,0),(0.1,0),(0,0.1)], smooth=true, round=0.01)").expect_err("both");
    assert!(err.contains("use one"), "{err}");
}
