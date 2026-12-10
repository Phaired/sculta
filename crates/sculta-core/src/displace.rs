//! `displace`: organic relief on any mesh. The surface is refined until its edges are shorter
//! than the noise feature, then every vertex moves along its (angle-weighted) normal by a
//! seeded 3D fractal noise. Shared vertices move once, so a watertight mesh stays watertight.
//! `jitter` skips the refinement and moves each vertex by its own random amount: the faceted
//! low-poly look (rocks, terrain, foliage).

use crate::math::Vec3;
use crate::mesh::PolyMesh;

/// Parameters of [`displace_mesh`].
#[derive(Debug, Clone, Copy)]
pub struct DisplaceOpts {
    /// Largest offset along the normal, in model units (the noise spans -amount..amount).
    pub amount: f64,
    /// Feature size of the noise, in model units (one bump is about this wide).
    pub size: f64,
    pub seed: u32,
    /// Fractal octaves (1 = smooth bumps, more = finer detail on top).
    pub oct: u32,
    /// One random offset per vertex, no refinement.
    pub jitter: bool,
    /// Move every vertex along this direction instead of its normal: both sides of a thin
    /// sheet move together (cloth, terrain).
    pub dir: Option<Vec3>,
}

fn hash3(x: i64, y: i64, z: i64, seed: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343)
        ^ (y as u32).wrapping_mul(0xd816_3841)
        ^ (z as u32).wrapping_mul(0xcb1a_b31f)
        ^ seed.wrapping_mul(0x9e37_79b9);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^ (h >> 15)
}

/// Gradient of a lattice corner: one of 12 cube-edge directions.
fn grad(h: u32, d: Vec3) -> f64 {
    const G: [(f64, f64, f64); 12] = [
        (1.0, 1.0, 0.0),
        (-1.0, 1.0, 0.0),
        (1.0, -1.0, 0.0),
        (-1.0, -1.0, 0.0),
        (1.0, 0.0, 1.0),
        (-1.0, 0.0, 1.0),
        (1.0, 0.0, -1.0),
        (-1.0, 0.0, -1.0),
        (0.0, 1.0, 1.0),
        (0.0, -1.0, 1.0),
        (0.0, 1.0, -1.0),
        (0.0, -1.0, -1.0),
    ];
    let g = G[(h % 12) as usize];
    g.0 * d.x + g.1 * d.y + g.2 * d.z
}

/// Perlin gradient noise, roughly -1..1.
pub fn gradient_noise(p: Vec3, seed: u32) -> f64 {
    let (fx, fy, fz) = (p.x.floor(), p.y.floor(), p.z.floor());
    let (ix, iy, iz) = (fx as i64, fy as i64, fz as i64);
    let f = Vec3::new(p.x - fx, p.y - fy, p.z - fz);
    let fade = |t: f64| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (u, v, w) = (fade(f.x), fade(f.y), fade(f.z));
    let lerp = |a: f64, b: f64, t: f64| a + (b - a) * t;
    let corner = |dx: i64, dy: i64, dz: i64| {
        let h = hash3(ix + dx, iy + dy, iz + dz, seed);
        grad(
            h,
            Vec3::new(f.x - dx as f64, f.y - dy as f64, f.z - dz as f64),
        )
    };
    let x00 = lerp(corner(0, 0, 0), corner(1, 0, 0), u);
    let x10 = lerp(corner(0, 1, 0), corner(1, 1, 0), u);
    let x01 = lerp(corner(0, 0, 1), corner(1, 0, 1), u);
    let x11 = lerp(corner(0, 1, 1), corner(1, 1, 1), u);
    lerp(lerp(x00, x10, v), lerp(x01, x11, v), w)
}

/// Fractal sum of [`gradient_noise`], normalised to roughly -1..1.
pub fn fbm3(p: Vec3, oct: u32, seed: u32) -> f64 {
    let (mut sum, mut amp, mut norm, mut freq) = (0.0, 1.0, 0.0, 1.0);
    for o in 0..oct.clamp(1, 8) {
        sum += amp * gradient_noise(p * freq, seed.wrapping_add(o * 1013));
        norm += amp;
        amp *= 0.5;
        freq *= 2.0;
    }
    // single-octave Perlin rarely leaves ±0.7; stretch so `amount` is nearly reached
    (sum / norm * 1.4).clamp(-1.0, 1.0)
}

/// Angle-weighted vertex normals over the triangulated faces.
fn vertex_normals(mesh: &PolyMesh) -> Vec<Vec3> {
    let mut n = vec![Vec3::new(0.0, 0.0, 0.0); mesh.verts.len()];
    for fi in 0..mesh.faces.len() {
        for [a, b, c] in mesh.triangulate_face(fi) {
            let (pa, pb, pc) = (mesh.verts[a], mesh.verts[b], mesh.verts[c]);
            let fnorm = (pb - pa).cross(pc - pa).normalized();
            if fnorm.len_sq() < 0.5 {
                continue;
            }
            for (v, p, q, r) in [(a, pa, pb, pc), (b, pb, pc, pa), (c, pc, pa, pb)] {
                let (e1, e2) = ((q - p).normalized(), (r - p).normalized());
                let ang = e1.dot(e2).clamp(-1.0, 1.0).acos();
                n[v] += fnorm * ang;
            }
        }
    }
    n.into_iter().map(|v| v.normalized()).collect()
}

/// Displace `mesh` (see the module doc). Errors when the parameters are not usable or the
/// relief folds the surface through itself (amount too large for the feature size).
pub fn displace_mesh(mesh: &PolyMesh, o: DisplaceOpts, op_id: u32) -> Result<PolyMesh, String> {
    displace_mesh_report(mesh, o, None, op_id).map(|r| r.0)
}

/// Per vertex of `m`: 1 inside the faces `sel` picks, easing to 0 over `width` towards the
/// rest of the surface (which stays put), so the relief has no step at the border.
fn face_weights(m: &PolyMesh, sel: &[crate::selector::FaceSelector], width: f64) -> Vec<f64> {
    let nv = m.verts.len();
    let mut picked = vec![false; m.faces.len()];
    for s in sel {
        for f in s.select(m) {
            picked[f] = true;
        }
    }
    // a vertex of an unpicked face is fixed; distances grow from those along the edges
    let mut fixed = vec![false; nv];
    let mut adj: Vec<Vec<usize>> = vec![vec![]; nv];
    for (fi, f) in m.faces.iter().enumerate() {
        let n = f.verts.len();
        for k in 0..n {
            let (a, b) = (f.verts[k], f.verts[(k + 1) % n]);
            if a < nv && b < nv {
                adj[a].push(b);
                adj[b].push(a);
            }
            if !picked[fi] && a < nv {
                fixed[a] = true;
            }
        }
    }
    let mut dist = vec![f64::INFINITY; nv];
    let mut heap = std::collections::BinaryHeap::new();
    for v in 0..nv {
        if fixed[v] {
            dist[v] = 0.0;
            heap.push((std::cmp::Reverse(0u64), v));
        }
    }
    while let Some((std::cmp::Reverse(dk), v)) = heap.pop() {
        let d = f64::from_bits(dk);
        if d > dist[v] {
            continue;
        }
        for &u in &adj[v] {
            let nd = d + (m.verts[u] - m.verts[v]).len();
            if nd < dist[u] {
                dist[u] = nd;
                heap.push((std::cmp::Reverse(nd.to_bits()), u));
            }
        }
    }
    dist.into_iter()
        .map(|d| {
            let t = (d / width.max(1e-9)).min(1.0);
            t * t * (3.0 - 2.0 * t)
        })
        .collect()
}

/// [`displace_mesh`], and where the relief had to be lowered: where it folds the surface
/// through itself (a thin rim, a lip, a narrow gap), the amplitude is lowered locally around
/// the fold, round after round, before giving up. Returns a warning naming those places.
pub fn displace_mesh_report(
    mesh: &PolyMesh,
    o: DisplaceOpts,
    faces: Option<&[crate::selector::FaceSelector]>,
    op_id: u32,
) -> Result<(PolyMesh, Vec<String>), String> {
    let mut notes = vec![];
    if !o.amount.is_finite() || o.amount <= 0.0 {
        return Err(format!("amount must be > 0 (got {})", o.amount));
    }
    if !o.size.is_finite() || o.size <= 0.0 {
        return Err(format!("size must be > 0 (got {})", o.size));
    }
    let mut out = if o.jitter {
        mesh.clone()
    } else {
        // edges about a quarter of the finest octave's feature, so each bump gets a few
        // vertices (the refinement stops at 40k triangles)
        let finest = (o.size * 0.25 / f64::from(1u32 << (o.oct.clamp(1, 4) - 1))).max(1e-4);
        let r = crate::deform::subdivide_to_length(mesh, finest, 6, op_id);
        // the refinement stops at 40k triangles: say so when the bumps get fewer vertices
        let longest = r
            .faces
            .iter()
            .flat_map(|f| {
                let n = f.verts.len();
                (0..n).map(move |k| (f.verts[k], f.verts[(k + 1) % n]))
            })
            .map(|(a, b)| (r.verts[a] - r.verts[b]).len())
            .fold(0.0f64, f64::max);
        if longest > finest * 3.0 {
            notes.push(format!(
                "displace: refinement stopped at {} faces (one more pass would pass 40k), edges up to {:.4} for bumps of {:.4}: the finest octaves are lost; displace a smaller part, use faces=, or raise size",
                r.faces.len(),
                longest,
                o.size
            ));
        }
        r
    };
    let weight = faces.map(|sel| face_weights(&out, sel, o.size * 0.5));
    let normals = match o.dir {
        Some(d) if d.len_sq() > 1e-18 => vec![d.normalized(); out.verts.len()],
        Some(_) => return Err("dir must not be zero".into()),
        None => vertex_normals(&out),
    };
    let base = out.verts.clone();
    let mut offset = vec![Vec3::ZERO; base.len()];
    for (i, v) in base.iter().enumerate() {
        let n = normals[i];
        if n.len_sq() < 0.5 {
            continue;
        }
        let v = *v;
        let k = if o.jitter {
            // one value per vertex position (not index), so coincident copies agree
            let q = v * (1.0 / o.size.max(1e-9)) * 997.0;
            let h = hash3(
                q.x.round() as i64,
                q.y.round() as i64,
                q.z.round() as i64,
                o.seed,
            );
            (h as f64 / u32::MAX as f64) * 2.0 - 1.0
        } else {
            fbm3(v * (1.0 / o.size), o.oct, o.seed)
        };
        let w = weight.as_ref().map_or(1.0, |w| w[i]);
        offset[i] = n * (o.amount * k * w);
    }
    for (i, v) in out.verts.iter_mut().enumerate() {
        *v = base[i] + offset[i];
    }
    // the exact surfaces no longer describe the faces
    for f in &mut out.faces {
        f.surface = None;
        // named in a later boolean's failure: a roughened surface does not cut cleanly
        if !f.tags.iter().any(|t| t == "displace") {
            f.tags.push("displace".into());
        }
    }
    out.surfaces.clear();
    out.lint_allow = mesh.lint_allow;
    // a fold: lower the relief around it (half at the fold, nothing beyond `size`/2 or a few
    // amounts, whichever is wider) and look again
    let radius = (o.size * 0.5).max(o.amount * 4.0);
    // each fold is lowered up to 24 times; a few creases each take their turn (a union of
    // spheres folds at every seam, a bevel narrower than the relief all along its strips), so
    // the whole pass allows a few lowerings for every spot the surface has room for
    let mut lowered: Vec<Vec3> = vec![];
    let mut times: Vec<u32> = vec![];
    // lowered over much of the surface: the relief is likely deeper than a wall is thick
    let area: f64 = out
        .faces
        .iter()
        .map(|f| {
            let p: Vec<Vec3> = f.verts.iter().map(|&i| out.verts[i]).collect();
            (1..p.len().saturating_sub(1)).map(|k| (p[k] - p[0]).cross(p[k + 1] - p[0]).len() * 0.5).sum::<f64>()
        })
        .sum();
    let spots = area / (std::f64::consts::PI * radius * radius);
    let passes = ((6.0 * spots) as usize).clamp(96, 1000);
    for _ in 0..passes {
        let (check, at) = crate::boolean::check_self_intersections_with_witness(
            &out,
            crate::boolean::SELF_INTERSECTION_BUDGET,
        );
        let Some(w) = at.filter(|_| check == crate::boolean::OverlapCheck::Overlap) else {
            break;
        };
        for (i, v) in out.verts.iter_mut().enumerate() {
            let d = (base[i] - w).len() / radius;
            if d < 1.0 {
                let s = d * d * (3.0 - 2.0 * d);
                offset[i] = offset[i] * (0.5 + 0.5 * s);
                *v = base[i] + offset[i];
            }
        }
        match lowered.iter().position(|p| (*p - w).len() < radius) {
            Some(k) => {
                times[k] += 1;
                if times[k] >= 24 {
                    break;
                }
            }
            None => {
                lowered.push(w);
                times.push(1);
            }
        }
    }
    let most = lowered.len() as f64 * std::f64::consts::PI * radius * radius > 0.5 * area;
    notes.extend(match lowered.as_slice() {
        [] => vec![],
        [p, rest @ ..] => {
            let more = if rest.is_empty() {
                String::new()
            } else {
                format!(" and {} other place(s)", rest.len())
            };
            let hint = if most {
                ": over much of the part; on a sheet or thin wall displace along one direction, e.g. dir=(0,0,1)"
            } else {
                ""
            };
            vec![format!(
                "displace: relief lowered near ({:.3}, {:.3}, {:.3}){more}: amount {} folded the surface there (thin wall or narrow gap){hint}",
                p.x, p.y, p.z, o.amount
            )]
        }
    });
    let (check, at) = crate::boolean::check_self_intersections_with_witness(
        &out,
        crate::boolean::SELF_INTERSECTION_BUDGET,
    );
    if check == crate::boolean::OverlapCheck::Overlap {
        let at = at.map_or(String::new(), |p| {
            format!(" at ({:.3}, {:.3}, {:.3})", p.x, p.y, p.z)
        });
        let dir = if o.dir.is_none() {
            ", or on a sheet or thin wall move every vertex one way with dir=(0,0,1)"
        } else {
            ""
        };
        return Err(format!(
            "the relief still folds the surface through itself{at} after lowering it there (two faces closer than the relief, or already touching): restrict it with faces=, raise size{dir}"
        ));
    }
    Ok((out, notes))
}

/// `pinch`: the surface pulled in around attachment points (a button, a rivet, a tack, a
/// cloth peg): within `r` of each point it sinks along the normal by up to `depth` (all of it
/// at the point, nothing at `r`), and `folds` > 0 raises that many gathers radiating from it,
/// strongest half way out. The mesh is refined so the hollow gets a few vertices across.
pub fn pinch_mesh(
    mesh: &PolyMesh,
    at: &[Vec3],
    r: f64,
    depth: f64,
    folds: u32,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if at.is_empty() {
        return Err("at= needs at least one point".into());
    }
    if !r.is_finite() || r <= 0.0 || !depth.is_finite() || depth <= 0.0 {
        return Err(format!("r and depth must be > 0 (got {r}, {depth})"));
    }
    let mut out = crate::deform::subdivide_to_length(mesh, r / 6.0, 6, op_id);
    let normals = vertex_normals(&out);
    // one frame per point: the mean normal of the surface around it
    let frames: Vec<(Vec3, Vec3, Vec3)> = at
        .iter()
        .map(|p| {
            let mut n = Vec3::ZERO;
            for (i, v) in out.verts.iter().enumerate() {
                let d = (*v - *p).len();
                if d < r {
                    n += normals[i] * (1.0 - d / r);
                }
            }
            let n = if n.len_sq() > 1e-24 {
                n.normalized()
            } else {
                Vec3::new(0.0, 0.0, 1.0)
            };
            let a = if n.x.abs() < 0.9 {
                Vec3::new(1.0, 0.0, 0.0)
            } else {
                Vec3::new(0.0, 1.0, 0.0)
            };
            let u = n.cross(a).normalized();
            (n, u, n.cross(u))
        })
        .collect();
    let base = out.verts.clone();
    for (i, v) in out.verts.iter_mut().enumerate() {
        let n = normals[i];
        if n.len_sq() < 0.5 {
            continue;
        }
        let mut off = 0.0f64;
        for (p, (pn, u, w)) in at.iter().zip(&frames) {
            let d = base[i] - *p;
            // the side of the surface facing the point's normal only (not a thin part's back)
            if n.dot(*pn) < 0.3 {
                continue;
            }
            let t = d.len() / r;
            if t >= 1.0 {
                continue;
            }
            let s = 1.0 - t * t * (3.0 - 2.0 * t);
            let mut k = s;
            if folds > 0 {
                let th = d.dot(*w).atan2(d.dot(*u));
                let ring = (std::f64::consts::PI * t).sin();
                k += 0.35 * ring * ring * (f64::from(folds) * th).cos();
            }
            off = off.max(k);
        }
        *v = base[i] - n * (depth * off);
    }
    for f in &mut out.faces {
        f.surface = None;
    }
    out.surfaces.clear();
    out.lint_allow = mesh.lint_allow;
    let (check, at) = crate::boolean::check_self_intersections_with_witness(
        &out,
        crate::boolean::SELF_INTERSECTION_BUDGET,
    );
    if check == crate::boolean::OverlapCheck::Overlap {
        let at = at.map_or(String::new(), |p| {
            format!(" at ({:.3}, {:.3}, {:.3})", p.x, p.y, p.z)
        });
        return Err(format!(
            "the hollow folds the surface through itself{at}: lower depth or raise r"
        ));
    }
    Ok(out)
}

/// `bulge`: soft, pillowy volume. The mesh is refined, then every vertex moves along its normal
/// by `amount` times a membrane shape that is 0 on every sharp edge and open border and 1 at the
/// point farthest inside: flat panels swell in their middle like a cushion, a cylinder's side becomes a barrel, sharp edges stay put. With
/// `faces`, only those faces move. A negative amount pulls the middles in. A mesh with no sharp
/// edge swells evenly. Shared vertices move once, so a watertight mesh stays watertight.
pub fn bulge_mesh(
    mesh: &PolyMesh,
    amount: f64,
    faces: Option<&[crate::selector::FaceSelector]>,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !amount.is_finite() || amount == 0.0 {
        return Err(format!("amount must be a non-zero length (got {amount})"));
    }
    let bb = mesh.aabb();
    let diag = (bb.max - bb.min).len();
    if diag <= 1e-12 {
        return Err("the part is empty".into());
    }
    let mut out = crate::deform::subdivide_to_length(mesh, diag / 40.0, 6, op_id);
    let nv = out.verts.len();
    // sharp edges (over 30 degrees), open borders and the rounded edges a bevel made hold their
    // vertices in place: the panels between them swell, the way a cushion does between its
    // seams (without the bevel, a beveled box had no sharp edge left and only grew all over)
    let normals_f: Vec<Vec3> = (0..out.faces.len()).map(|fi| out.face_normal(fi)).collect();
    let mut edges: std::collections::HashMap<(usize, usize), Vec<usize>> = std::collections::HashMap::new();
    let mut adj: Vec<Vec<usize>> = vec![vec![]; nv];
    for (fi, f) in out.faces.iter().enumerate() {
        let n = f.verts.len();
        for k in 0..n {
            let (a, b) = (f.verts[k], f.verts[(k + 1) % n]);
            edges.entry((a.min(b), a.max(b))).or_default().push(fi);
            adj[a].push(b);
        }
    }
    let mut fixed = vec![false; nv];
    let cos_sharp = 30f64.to_radians().cos();
    let is_bevel: Vec<bool> = out.faces.iter().map(|f| f.tags.iter().any(|t| t.starts_with("bevel"))).collect();
    if is_bevel.iter().any(|&b| !b) {
        for (fi, f) in out.faces.iter().enumerate() {
            if is_bevel[fi] {
                for &v in &f.verts {
                    fixed[v] = true;
                }
            }
        }
    }
    for (&(a, b), fs) in &edges {
        let sharp = match fs.as_slice() {
            [f, g] => normals_f[*f].dot(normals_f[*g]) < cos_sharp,
            _ => true,
        };
        if sharp {
            fixed[a] = true;
            fixed[b] = true;
        }
    }
    if let Some(sel) = faces {
        let mut picked = vec![false; out.faces.len()];
        for s in sel {
            for f in s.select(&out) {
                picked[f] = true;
            }
        }
        for (fi, f) in out.faces.iter().enumerate() {
            if !picked[fi] {
                for &v in &f.verts {
                    fixed[v] = true;
                }
            }
        }
    }
    // The swell is the shape of a membrane under pressure held at those vertices: solve
    // `w_i = mean(w_neighbours) + load_i` (a discrete Poisson equation, over-relaxed Gauss-Seidel),
    // then scale its peak to 1. Smooth everywhere, no crease along the diagonals of a panel.
    for a in &mut adj {
        a.sort_unstable();
        a.dedup();
    }
    // the load per vertex is its squared mean edge length (`laplacian(w) = -1` on any mesh): a
    // region the subdivision left denser (a thin strip, a sliver) does not swell more than its
    // size allows
    let load: Vec<f64> = (0..nv)
        .map(|i| {
            if adj[i].is_empty() {
                return 0.0;
            }
            let m = adj[i].iter().map(|&j| (out.verts[j] - out.verts[i]).len()).sum::<f64>() / adj[i].len() as f64;
            m * m
        })
        .collect();
    let mut w = vec![0.0f64; nv];
    let any_fixed = fixed.iter().any(|&f| f);
    if any_fixed {
        for _ in 0..4000 {
            let mut change = 0.0f64;
            for i in 0..nv {
                if fixed[i] || adj[i].is_empty() {
                    continue;
                }
                let target = adj[i].iter().map(|&j| w[j]).sum::<f64>() / adj[i].len() as f64 + load[i];
                let next = w[i] + 1.8 * (target - w[i]);
                change = change.max((next - w[i]).abs());
                w[i] = next;
            }
            let peak = w.iter().copied().fold(0.0, f64::max);
            if change <= 1e-4 * peak.max(1e-300) {
                break;
            }
        }
        let peak = w.iter().copied().fold(0.0, f64::max);
        if peak > 1e-12 {
            for x in &mut w {
                *x = (*x / peak).max(0.0);
            }
        }
    } else {
        w.fill(1.0);
    }
    // a vertex the cut or the subdivision left a hair from a held seam moves no more than half
    // its distance to it: at a concave corner it would otherwise cross the other face
    let mut room = vec![f64::INFINITY; nv];
    for f in &out.faces {
        let n = f.verts.len();
        for k in 0..n {
            let (a, b) = (f.verts[k], f.verts[(k + 1) % n]);
            if !(fixed[a] && fixed[b]) {
                continue;
            }
            let (pa, ab) = (out.verts[a], out.verts[b] - out.verts[a]);
            for &v in &f.verts {
                if fixed[v] {
                    continue;
                }
                let t = ((out.verts[v] - pa).dot(ab) / ab.len_sq().max(1e-300)).clamp(0.0, 1.0);
                room[v] = room[v].min((out.verts[v] - (pa + ab * t)).len());
            }
        }
    }
    let normals = vertex_normals(&out);
    for (i, v) in out.verts.iter_mut().enumerate() {
        if normals[i].len_sq() > 0.5 {
            let d = (amount * w[i]).clamp(-0.5 * room[i], 0.5 * room[i]);
            *v += normals[i] * d;
        }
    }
    for f in &mut out.faces {
        f.surface = None;
        // named in a later boolean's failure: swollen parts that meet almost tangent pinch
        if !f.tags.iter().any(|t| t == "bulge") {
            f.tags.push("bulge".into());
        }
    }
    out.surfaces.clear();
    out.lint_allow = mesh.lint_allow;
    if let (crate::boolean::OverlapCheck::Overlap, hit) = crate::boolean::check_self_intersections_detail(&out, u64::MAX) {
        let at = hit.map(|h| format!(" at ({:.3}, {:.3}, {:.3})", h.at.x, h.at.y, h.at.z)).unwrap_or_default();
        return Err(format!(
            "bulge: amount {amount} folds the surface through itself{at} (a thin part or a concave corner): lower it or pick faces="
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::invariants::MeshInvariants;

    fn opts(jitter: bool) -> DisplaceOpts {
        DisplaceOpts {
            amount: 0.05,
            size: 0.3,
            seed: 3,
            oct: 3,
            jitter,
            dir: None,
        }
    }

    #[test]
    fn pinch_sinks_the_surface_around_each_point_and_stays_closed() {
        let b = crate::primitives::make_box(1.0, 1.0, 0.2, 1);
        let top = b.aabb().max.z;
        let at = [Vec3::new(0.2, 0.0, top), Vec3::new(-0.2, 0.0, top)];
        let p = pinch_mesh(&b, &at, 0.15, 0.03, 6, 2).unwrap();
        let inv = MeshInvariants::compute(&p);
        assert!(inv.watertight, "{inv:?}");
        // the lowest point of each hollow is close to depth below the top
        let near = |q: Vec3| {
            p.verts
                .iter()
                .filter(|v| (**v - q).len() < 0.04)
                .map(|v| v.z)
                .fold(f64::INFINITY, f64::min)
        };
        assert!((near(at[0]) - (top - 0.03)).abs() < 3e-3, "{}", near(at[0]));
        assert!((near(at[1]) - (top - 0.03)).abs() < 3e-3, "{}", near(at[1]));
        // far from the points, and on the bottom, nothing moves
        let far: Vec<&Vec3> = p
            .verts
            .iter()
            .filter(|v| v.y.abs() > 0.4 && v.z > top - 1e-3)
            .collect();
        assert!(!far.is_empty() && far.iter().all(|v| (v.z - top).abs() < 1e-9));
        assert!((p.aabb().min.z - b.aabb().min.z).abs() < 1e-9);
        assert!(pinch_mesh(&b, &[], 0.1, 0.01, 0, 2).is_err());
    }

    #[test]
    fn displaced_sphere_stays_watertight_and_bumpy() {
        let s = crate::primitives::make_sphere(1.0, 32, 16, 1);
        let d = displace_mesh(&s, opts(false), 2).unwrap();
        let inv = MeshInvariants::compute(&d);
        assert!(inv.is_valid_solid(), "{inv:?}");
        let r: Vec<f64> = d.verts.iter().map(|v| v.len()).collect();
        let (lo, hi) = r
            .iter()
            .fold((f64::MAX, 0.0f64), |m, &x| (m.0.min(x), m.1.max(x)));
        assert!(
            lo < 0.985 && hi > 1.015 && lo > 0.94 && hi < 1.06,
            "{lo} {hi}"
        );
        // same seed, same result; another seed differs
        let again = displace_mesh(&s, opts(false), 2).unwrap();
        assert_eq!(d.verts, again.verts);
        let other = displace_mesh(
            &s,
            DisplaceOpts {
                seed: 4,
                ..opts(false)
            },
            2,
        )
        .unwrap();
        assert_ne!(d.verts, other.verts);
    }

    #[test]
    fn relief_on_a_thin_wall_is_lowered_where_it_folds() {
        // a 6 mm plate under 10 mm of relief: both faces would cross
        let b = crate::primitives::make_box(0.3, 0.3, 0.006, 1);
        let o = DisplaceOpts {
            amount: 0.01,
            size: 0.3,
            seed: 1,
            oct: 2,
            jitter: false,
            dir: None,
        };
        let (d, notes) = displace_mesh_report(&b, o, None, 2).unwrap();
        assert!(MeshInvariants::compute(&d).is_valid_solid());
        assert!(!crate::boolean::has_self_intersections(&d));
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("relief lowered near"), "{notes:?}");
        // faces=: only the top moves, the bottom and the sides stay where they were
        let top = [crate::selector::FaceSelector::Top];
        let slab = crate::primitives::make_box(1.0, 1.0, 0.3, 1);
        let (d, _) =
            displace_mesh_report(&slab, DisplaceOpts { amount: 0.03, ..o }, Some(&top), 2).unwrap();
        let bb = d.aabb();
        assert!(
            (bb.min.z + 0.15).abs() < 1e-9 && (bb.max.x - 0.5).abs() < 1e-9,
            "{bb:?}"
        );
        assert!(bb.max.z > 0.16, "{bb:?}");
        // a thick part keeps its full relief
        let s = crate::primitives::make_sphere(1.0, 32, 16, 1);
        let notes = displace_mesh_report(&s, opts(false), None, 2).unwrap().1;
        assert!(!notes.iter().any(|n| n.contains("lowered")), "{notes:?}");
        // ... but a sphere of 12 m² cannot get 19 mm edges within 40k faces: said
        assert!(
            notes.iter().any(|n| n.contains("refinement stopped")),
            "{notes:?}"
        );
    }

    #[test]
    fn jitter_keeps_the_face_count_and_box_stays_closed() {
        let b = crate::primitives::make_box(1.0, 1.0, 1.0, 1);
        let s = crate::deform::subdivide_for_deform(&b, 'x', 4, 1);
        let j = displace_mesh(&s, opts(true), 2).unwrap();
        assert_eq!(j.faces.len(), s.faces.len());
        assert!(MeshInvariants::compute(&j).is_valid_solid());
        assert!(displace_mesh(
            &b,
            DisplaceOpts {
                amount: 0.0,
                ..opts(false)
            },
            2
        )
        .is_err());
        // a sheet thinner than the relief: along its normals it folds, along z it waves
        let sheet = crate::primitives::make_box(1.2, 0.9, 0.04, 1);
        let o = DisplaceOpts {
            size: 0.4,
            oct: 2,
            ..opts(false)
        };
        // lowered nearly everywhere, the note says to displace along one direction
        match displace_mesh_report(&sheet, o, None, 2) {
            Err(_) => {}
            Ok((_, notes)) => assert!(notes.iter().any(|n| n.contains("dir=(0,0,1)")), "{notes:?}"),
        }
        let w = displace_mesh(
            &sheet,
            DisplaceOpts {
                dir: Some(Vec3::new(0.0, 0.0, 1.0)),
                ..o
            },
            2,
        )
        .unwrap();
        assert!(MeshInvariants::compute(&w).is_valid_solid());
    }
}
