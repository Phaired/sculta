//! `cushion`: a stuffed pillow or seat cushion. A box refined into a fine grid has its edges
//! and corners rounded (`round`), then is puffed: full height in the middle, pinched to `seam`
//! of the height along the rim, and optionally pulled in at a grid of buttons (`tufts`,
//! capitonné; `pleats`: staggered rows joined by folds, chesterfield).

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
    /// Chesterfield: odd rows of buttons shifted by half a spacing (one fewer button) and
    /// each button joined to its diagonal neighbours by a fold of the leather.
    pub pleats: bool,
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
    let (nx, ny) = o.tufts;
    let pleated = o.pleats && nx > 0 && ny > 0;
    // folds are narrow: a finer grid resolves them
    let mut step = o.w.min(o.d) / if pleated { 64.0 } else { 24.0 };
    if rr > 0.0 {
        step = step.min(rr / 3.0);
    }
    // folds need a dense top: a larger triangle budget than the default 40k
    let (passes, budget) = if pleated { (8, 160_000) } else { (6, 40_000) };
    // button (x, y) of column i (half-integer steps in odd rows when pleated), row j
    let at = |i: f64, j: usize| {
        (
            -hw + o.w * (i + 0.5) / nx as f64,
            -hd + o.d * (j as f64 + 0.5) / ny as f64,
        )
    };
    let mut buttons: Vec<(f64, f64)> = vec![];
    let mut folds: Vec<[(f64, f64); 2]> = vec![];
    if nx > 0 && ny > 0 {
        for j in 0..ny {
            let shifted = pleated && j % 2 == 1;
            let n = if shifted { nx.saturating_sub(1) } else { nx };
            for i in 0..n {
                let fi = i as f64 + if shifted { 0.5 } else { 0.0 };
                buttons.push(at(fi, j));
                if pleated && j + 1 < ny {
                    // diagonal neighbours in the next row
                    for di in [-0.5, 0.5] {
                        let ni = fi + di;
                        let next_shifted = (j + 1) % 2 == 1;
                        let lo = if next_shifted { 0.5 } else { 0.0 };
                        let hi = lo + (if next_shifted { nx - 1 } else { nx }) as f64 - 1.0;
                        if ni >= lo - 1e-9 && ni <= hi + 1e-9 {
                            folds.push([at(fi, j), at(ni, j + 1)]);
                        }
                    }
                }
            }
        }
    }
    let mut m =
        crate::deform::subdivide_to_length_capped(&base, step.max(1e-4), passes, budget, op_id);
    if pleated {
        // the folds become edge chains on the flat top and bottom, so they bend into sharp
        // creases instead of a sawtooth across the grid
        for z in [hh, -hh] {
            crate::crease::insert_segments_xy(&mut m, &folds, z, 0.25 * step);
        }
    }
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
    let spacing = (o.w / nx.max(1) as f64).min(o.d / ny.max(1) as f64);
    let r = (o.tuft_r.clamp(0.05, 1.0) * spacing).max(1e-9);
    // half width of a fold
    let fw = (0.13 * spacing).max(1e-9);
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
        for &[(ax, ay), (bx, by)] in &folds {
            // distance to the segment between two buttons; the fold is deepest near the
            // buttons and shallower midway, where the leather puffs between them
            let (dx, dy) = (bx - ax, by - ay);
            let t = (((v.x - ax) * dx + (v.y - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
            let d2 = ((v.x - ax - t * dx).powi(2) + (v.y - ay - t * dy).powi(2)) / (fw * fw);
            let along = 0.55 + 0.45 * (2.0 * t - 1.0).powi(2);
            // soft union: no slope break where a fold meets a dimple or another fold
            // a crease, not a trough: the profile falls off linearly from the fold line, which
            // is an edge chain of the mesh, so it bends there into a sharp edge
            let k = if pleated {
                (-1.6 * d2.sqrt()).exp()
            } else {
                (-d2).exp()
            };
            dent = 1.0 - (1.0 - dent) * (1.0 - along * k);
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
    // pleated: the creases are edges sharper than 25 degrees, shaded as edges, while the
    // puffs between them stay smooth
    m.smooth_angle_deg = Some(if pleated { 25.0 } else { 60.0 });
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
            pleats: false,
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
        // pleats: staggered buttons (3 + 2 + 3) and folds sunk between diagonal neighbours,
        // while the middle of a diamond stays puffed
        let p = make_cushion(
            CushionOpts {
                tufts: (3, 3),
                pleats: true,
                tuft_depth: 0.5,
                ..o
            },
            1,
        )
        .unwrap();
        assert!(MeshInvariants::compute(&p).is_valid_solid());
        let (sx, sy) = (0.2, 0.5 / 3.0);
        let b0 = (-0.3 + 0.5 * sx, -0.25 + 0.5 * sy);
        let b1 = (b0.0 + 0.5 * sx, b0.1 + sy);
        let mid = ((b0.0 + b1.0) / 2.0, (b0.1 + b1.1) / 2.0);
        let plain = make_cushion(
            CushionOpts {
                tufts: (3, 3),
                tuft_depth: 0.5,
                ..o
            },
            1,
        )
        .unwrap();
        // lowest point of the top surface close to (x, y): the bottom of a fold
        let low = |m: &PolyMesh, x: f64, y: f64| {
            m.verts
                .iter()
                .filter(|v| v.z > 0.0 && (v.x - x).abs() < 0.006 && (v.y - y).abs() < 0.006)
                .map(|v| v.z)
                .fold(f64::MAX, f64::min)
        };
        assert!(low(&p, mid.0, mid.1) < low(&plain, mid.0, mid.1) - 0.005);
        let diamond = (b0.0 + sx / 2.0, b0.1 + 0.0);
        assert!(at(&p, diamond.0, diamond.1 + sy / 2.0) > low(&p, mid.0, mid.1) + 0.005);
    }
}
