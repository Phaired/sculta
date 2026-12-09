//! `cushion`: a stuffed pillow or seat cushion. A box refined into a fine grid has its edges
//! and corners rounded (`round`), then is puffed: full height in the middle, pinched to `seam`
//! of the height along the rim, and optionally pulled in at a grid of buttons (`tufts`,
//! capitonné).

use crate::math::Vec3;
use crate::mesh::PolyMesh;

/// Parameters of [`make_cushion`].
#[derive(Debug, Clone, Copy)]
pub struct CushionOpts {
    pub w: f64,
    pub d: f64,
    pub h: f64,
    /// Height kept at the rim, as a fraction of `h` (0.2 a plump pillow, 1 a flat block).
    pub seam: f64,
    /// Radius of the rounded edges, as a fraction of the smallest half size (0 sharp, 1 fully
    /// round).
    pub round: f64,
    /// Buttons across x and y (0 = none), sunk by `tuft_depth` × h/2 with a dimple of
    /// radius `tuft_r` (fraction of the button spacing).
    pub tufts: (usize, usize),
    pub tuft_depth: f64,
    pub tuft_r: f64,
}

/// A cushion centred on the origin, bottom at z = -h/2 before puffing (the top and bottom
/// both puff, like a pillow). Errors on non-positive sizes.
pub fn make_cushion(o: CushionOpts, op_id: u32) -> Result<PolyMesh, String> {
    if !(o.w > 0.0
        && o.d > 0.0
        && o.h > 0.0
        && o.w.is_finite()
        && o.d.is_finite()
        && o.h.is_finite())
    {
        return Err(format!(
            "cushion size must be positive (got {} x {} x {})",
            o.w, o.d, o.h
        ));
    }
    if !(0.0..=1.0).contains(&o.seam) {
        return Err(format!("seam must be within 0..1 (got {})", o.seam));
    }
    let (hw, hd, hh) = (o.w / 2.0, o.d / 2.0, o.h / 2.0);
    let rr = o.round.clamp(0.0, 1.0) * hw.min(hd).min(hh);
    let base = crate::primitives::make_box(o.w, o.d, o.h, op_id);
    let mut step = o.w.min(o.d) / 24.0;
    if rr > 0.0 {
        step = step.min(rr / 3.0);
    }
    let mut m = crate::deform::subdivide_to_length(&base, step.max(1e-4), 6, op_id);
    if rr > 0.0 {
        // rounded box: each point moves onto the sphere of radius rr about its nearest
        // point of the inner box
        let inner = [hw - rr, hd - rr, hh - rr];
        for v in &mut m.verts {
            let p = [v.x, v.y, v.z];
            let c = [0, 1, 2].map(|k| p[k].clamp(-inner[k], inner[k]));
            let d = [p[0] - c[0], p[1] - c[1], p[2] - c[2]];
            let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            if l > 1e-12 {
                *v = Vec3::new(
                    c[0] + d[0] / l * rr,
                    c[1] + d[1] / l * rr,
                    c[2] + d[2] / l * rr,
                );
            }
        }
    }
    let (nx, ny) = o.tufts;
    let buttons: Vec<(f64, f64)> = if nx > 0 && ny > 0 {
        (0..ny)
            .flat_map(|j| {
                (0..nx).map(move |i| {
                    (
                        -hw + o.w * (i as f64 + 0.5) / nx as f64,
                        -hd + o.d * (j as f64 + 0.5) / ny as f64,
                    )
                })
            })
            .collect()
    } else {
        vec![]
    };
    let spacing = (o.w / nx.max(1) as f64).min(o.d / ny.max(1) as f64);
    let r = (o.tuft_r.clamp(0.05, 1.0) * spacing).max(1e-9);
    for v in &mut m.verts {
        // vertical position of the vertex as a fraction of the half height (-1 bottom, 1 top)
        let zf = (v.z / hh).clamp(-1.0, 1.0);
        let (u, t) = ((v.x / hw).clamp(-1.0, 1.0), (v.y / hd).clamp(-1.0, 1.0));
        let s = ((1.0 - u * u) * (1.0 - t * t)).max(0.0).sqrt();
        let mut z = zf * hh * (o.seam + (1.0 - o.seam) * s);
        let mut dent = 0.0f64;
        for &(bx, by) in &buttons {
            let d2 = ((v.x - bx).powi(2) + (v.y - by).powi(2)) / (r * r);
            dent = dent.max((-d2 * 2.0).exp());
        }
        if dent > 0.0 {
            // the dimple pulls the face in toward the middle; the rim (zf ~ 0) barely moves
            z -= zf * hh * o.tuft_depth.clamp(0.0, 0.9) * dent * s;
        }
        *v = Vec3::new(v.x, v.y, z);
    }
    for f in &mut m.faces {
        f.surface = None;
    }
    m.surfaces.clear();
    m.smooth_angle_deg = Some(60.0);
    if crate::boolean::has_self_intersections(&m) {
        return Err("cushion folds through itself (lower tuft_depth or raise seam)".into());
    }
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::invariants::MeshInvariants;

    #[test]
    fn cushion_is_plump_in_the_middle_and_closed() {
        let o = CushionOpts {
            w: 0.6,
            d: 0.5,
            h: 0.16,
            seam: 0.3,
            round: 0.5,
            tufts: (0, 0),
            tuft_depth: 0.4,
            tuft_r: 0.3,
        };
        let m = make_cushion(o, 1).unwrap();
        let inv = MeshInvariants::compute(&m);
        assert!(inv.is_valid_solid(), "{inv:?}");
        let top_mid = m
            .verts
            .iter()
            .filter(|v| v.x.abs() < 0.03 && v.y.abs() < 0.03)
            .map(|v| v.z)
            .fold(f64::MIN, f64::max);
        let top_rim = m
            .verts
            .iter()
            .filter(|v| v.x > 0.2999)
            .map(|v| v.z)
            .fold(f64::MIN, f64::max);
        assert!(top_mid > 0.075 && top_rim < 0.03, "{top_mid} {top_rim}");
        // buttons sink the top at their centres
        let t = make_cushion(CushionOpts { tufts: (3, 2), ..o }, 1).unwrap();
        assert!(MeshInvariants::compute(&t).is_valid_solid());
        let at = |m: &PolyMesh, x: f64, y: f64| {
            m.verts
                .iter()
                .filter(|v| (v.x - x).abs() < 0.015 && (v.y - y).abs() < 0.015)
                .map(|v| v.z)
                .fold(f64::MIN, f64::max)
        };
        assert!(at(&t, -0.2, -0.125) < at(&m, -0.2, -0.125) - 0.01);
        assert!(make_cushion(CushionOpts { w: 0.0, ..o }, 1).is_err());
    }
}
