//! Instance splitting, UV generation, tangents, atlas. Port of
//! texturage/texlib/uv.py and atlas.py (same logic, validated on the shelf).
//!
//! CONTRACT (frozen, used by apply.rs):
//! Per-corner geometry: pc = triangle corner positions (3 per triangle, world,
//! meters, Y-up), nc = corner normals. After UV generation, `compact` re-welds
//! identical vertices (pos+nrm+uv) into an indexed mesh.

use std::collections::HashMap;

type V3 = [f64; 3];
/// Result of `uv_box_instance`: (cell per corner, local uv per corner, sizes per instance).
pub type BoxUv = (Vec<u8>, Vec<[f32; 2]>, Vec<[[f32; 2]; 6]>);
/// Result of `uv_cylinder`: (cell per corner, local uv per corner, (radius, height) per instance).
pub type CylinderUv = (Vec<u8>, Vec<[f32; 2]>, Vec<(f32, f32)>);
/// Result of `compact`: (pos, nrm, uv, idx).
pub type CompactMesh = (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<[f32; 2]>, Vec<u32>);
/// Result of `compact2`: (pos, nrm, uv, uv1, idx).
pub type CompactMesh2 = (
    Vec<[f32; 3]>,
    Vec<[f32; 3]>,
    Vec<[f32; 2]>,
    Vec<[f32; 2]>,
    Vec<u32>,
);
/// Best atlas layout found: ((criterion, criterion), positions, width, height).
#[cfg(test)]
type Packing = ((u64, u64), Vec<(u32, u32)>, u64, u64);

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn norm(a: V3) -> f64 {
    dot(a, a).sqrt()
}
fn v64(p: [f32; 3]) -> V3 {
    [p[0] as f64, p[1] as f64, p[2] as f64]
}

/// Unit geometric normal of a triangle; falls back to the mean of the corner normals
/// if the triangle is degenerate (zero vector as a last resort).
fn tri_normal(tri: &[[f32; 3]], nc: Option<&[[f32; 3]]>) -> V3 {
    let (a, b, c) = (v64(tri[0]), v64(tri[1]), v64(tri[2]));
    let n = cross(sub(b, a), sub(c, a));
    let ln = norm(n);
    if ln > 1e-14 {
        return [n[0] / ln, n[1] / ln, n[2] / ln];
    }
    match nc {
        Some(nc) => {
            let mut m = [0.0; 3];
            for v in nc {
                for k in 0..3 {
                    m[k] += v[k] as f64 / 3.0;
                }
            }
            m
        }
        None => [0.0; 3],
    }
}

/// Dominant axis (first maximum of |n|, like numpy argmax) and positive side (n > 0).
fn dominant(n: V3) -> (usize, bool) {
    let mut ax = 0;
    for k in 1..3 {
        if n[k].abs() > n[ax].abs() {
            ax = k;
        }
    }
    (ax, n[ax] > 0.0)
}

#[cfg(test)]
/// Bounding box (lo, hi) of each instance, from the per-corner labels.
fn instance_bounds(pc: &[[f32; 3]], labels_c: &[u32], n_inst: usize) -> (Vec<V3>, Vec<V3>) {
    let mut lo = vec![[f64::INFINITY; 3]; n_inst];
    let mut hi = vec![[f64::NEG_INFINITY; 3]; n_inst];
    for (p, &k) in pc.iter().zip(labels_c) {
        let k = k as usize;
        if k >= n_inst {
            continue;
        }
        for a in 0..3 {
            lo[k][a] = lo[k][a].min(p[a] as f64);
            hi[k][a] = hi[k][a].max(p[a] as f64);
        }
    }
    (lo, hi)
}

/// Instance label per vertex (connected components over vertices coincident within `tol`,
/// union-find) -> (labels per original vertex, instance count). Instance order is
/// stable (by smallest vertex index).
pub fn split_instances(pos: &[[f32; 3]], idx: &[u32], tol: f32) -> (Vec<u32>, usize) {
    // Weld by quantized position (round(pos / tol)), like the Python.
    let tol = if tol > 0.0 { tol as f64 } else { 1e-5 };
    let mut weld: HashMap<[i64; 3], u32> = HashMap::with_capacity(pos.len());
    let mut wid = Vec::with_capacity(pos.len());
    for p in pos {
        let key = [
            (p[0] as f64 / tol).round() as i64,
            (p[1] as f64 / tol).round() as i64,
            (p[2] as f64 / tol).round() as i64,
        ];
        let next = weld.len() as u32;
        wid.push(*weld.entry(key).or_insert(next));
    }
    let mut parent: Vec<u32> = (0..weld.len() as u32).collect();
    fn find(parent: &mut [u32], mut a: u32) -> u32 {
        let mut root = a;
        while parent[root as usize] != root {
            root = parent[root as usize];
        }
        while parent[a as usize] != root {
            let next = parent[a as usize];
            parent[a as usize] = root;
            a = next;
        }
        root
    }
    let mut used = vec![false; weld.len()];
    for t in idx.chunks_exact(3) {
        let a = wid[t[0] as usize];
        let ra = find(&mut parent, a);
        for &v in &t[1..] {
            let rb = find(&mut parent, wid[v as usize]);
            if rb != ra {
                parent[rb as usize] = ra;
            }
        }
        used[a as usize] = true;
    }
    // Only components with at least one triangle are instances.
    let mut root_used = vec![false; weld.len()];
    for (w, &u) in used.iter().enumerate() {
        if u {
            let r = find(&mut parent, w as u32);
            root_used[r as usize] = true;
        }
    }
    let mut label_of_root: Vec<u32> = vec![u32::MAX; weld.len()];
    let mut n = 0u32;
    let mut labels = Vec::with_capacity(pos.len());
    for &w in &wid {
        let r = find(&mut parent, w) as usize;
        if root_used[r] && label_of_root[r] == u32::MAX {
            label_of_root[r] = n;
            n += 1;
        }
        // Orphan vertex (no triangle in its component): u32::MAX.
        labels.push(label_of_root[r]);
    }
    (labels, n as usize)
}

/// Robust per-corner face normals (cross product, falls back to nc if degenerate).
pub fn face_normals(pc: &[[f32; 3]], nc: &[[f32; 3]]) -> Vec<[f32; 3]> {
    let mut out = Vec::with_capacity(pc.len());
    for (t, tri) in pc.chunks_exact(3).enumerate() {
        let n = tri_normal(tri, nc.get(t * 3..t * 3 + 3));
        let n = [n[0] as f32, n[1] as f32, n[2] as f32];
        out.extend_from_slice(&[n, n, n]);
    }
    out
}

/// World box UV: projection onto the plane of the face normal's dominant axis,
/// 1 UV unit = tile_m meters (continuous across parts, tileable texture expected).
pub fn uv_box_world(pc: &[[f32; 3]], nc: &[[f32; 3]], tile_m: f32) -> Vec<[f32; 2]> {
    let tile = if tile_m.abs() > 0.0 {
        tile_m as f64
    } else {
        1.0
    };
    let mut out = Vec::with_capacity(pc.len());
    for (t, tri) in pc.chunks_exact(3).enumerate() {
        let n = tri_normal(tri, nc.get(t * 3..t * 3 + 3));
        let (ax, _) = dominant(n);
        let s = if n[ax] < 0.0 { -1.0 } else { 1.0 };
        for p in tri {
            let (x, y, z) = (p[0] as f64, p[1] as f64, p[2] as f64);
            let (u, up) = match ax {
                0 => (-s * z, y),
                1 => (x, -s * z),
                _ => (s * x, y),
            };
            out.push([(u / tile) as f32, (-up / tile) as f32]);
        }
    }
    out
}

#[cfg(test)]
/// Per-instance box UV: each face of each instance fills [0,1]² of a named
/// cell (0=+X,1=-X,2=+Y,3=-Y,4=+Z,5=-Z) in readable orientation (image top
/// = world +Y for side faces). Returns (cell per corner, local uv per corner,
/// physical size (width, height) in meters of each cell for each instance:
/// sizes[inst][cell]). labels_c = instance per corner.
pub fn uv_box_instance(pc: &[[f32; 3]], nc: &[[f32; 3]], labels_c: &[u32], n_inst: usize) -> BoxUv {
    let nt = pc.len() / 3;
    let (lo, hi) = instance_bounds(pc, labels_c, n_inst);
    let mut sizes = vec![[[0.0f32; 2]; 6]; n_inst];
    for k in 0..n_inst {
        if lo[k][0] > hi[k][0] {
            continue; // empty instance
        }
        let d = [
            hi[k][0] - lo[k][0],
            hi[k][1] - lo[k][1],
            hi[k][2] - lo[k][2],
        ];
        let (dx, dy, dz) = (d[0] as f32, d[1] as f32, d[2] as f32);
        sizes[k] = [[dz, dy], [dz, dy], [dx, dz], [dx, dz], [dx, dy], [dx, dy]];
    }
    let mut cell = Vec::with_capacity(nt * 3);
    let mut uv = Vec::with_capacity(nt * 3);
    for t in 0..nt {
        let tri = &pc[t * 3..t * 3 + 3];
        let n = tri_normal(tri, nc.get(t * 3..t * 3 + 3));
        let (ax, pos_side) = dominant(n);
        let c = (ax * 2 + usize::from(!pos_side)) as u8;
        for (j, p) in tri.iter().enumerate() {
            let k = labels_c.get(t * 3 + j).copied().unwrap_or(u32::MAX) as usize;
            cell.push(c);
            if k >= n_inst {
                uv.push([0.0, 0.0]);
                continue;
            }
            let (l, h) = (lo[k], hi[k]);
            let fx = (p[0] as f64 - l[0]) / (h[0] - l[0]).max(1e-9); // 0 = -X
            let fy = (h[1] - p[1] as f64) / (h[1] - l[1]).max(1e-9); // 0 = top
            let fz = (p[2] as f64 - l[2]) / (h[2] - l[2]).max(1e-9); // 0 = back (-Z)
            let (u, v) = match c {
                0 => (1.0 - fz, fy), // +X (right)
                1 => (fz, fy),       // -X (left)
                2 | 3 => (fx, fz),   // top / bottom: row 0 = back
                4 => (fx, fy),       // +Z (front)
                _ => (1.0 - fx, fy), // -Z (back)
            };
            uv.push([u.clamp(0.0, 1.0) as f32, v.clamp(0.0, 1.0) as f32]);
        }
    }
    (cell, uv, sizes)
}

#[cfg(test)]
/// Cylinder UV (axis = instance local Y): side u = angle/2π, v = height 0..1;
/// caps (|n·axis| > cap_cos) use a centered planar projection 0..1. Returns
/// (cell per corner: 0 = side, 1 = cap, local uv, (radius, height) per instance).
/// Handles the side seam (no straddling triangle: u fixed per triangle).
pub fn uv_cylinder(
    pc: &[[f32; 3]],
    nc: &[[f32; 3]],
    labels_c: &[u32],
    n_inst: usize,
    cap_cos: f32,
) -> CylinderUv {
    use std::f64::consts::PI;
    let nt = pc.len() / 3;
    let (lo, hi) = instance_bounds(pc, labels_c, n_inst);
    let mut cell = vec![0u8; nt * 3];
    let mut uv = vec![[0.0f32; 2]; nt * 3];
    // Triangles per instance (first corner's label), face normal Y.
    let mut tris: Vec<Vec<usize>> = vec![Vec::new(); n_inst];
    let mut ny = vec![0.0f64; nt];
    for t in 0..nt {
        ny[t] = tri_normal(&pc[t * 3..t * 3 + 3], nc.get(t * 3..t * 3 + 3))[1];
        let k = labels_c.get(t * 3).copied().unwrap_or(u32::MAX) as usize;
        if k < n_inst {
            tris[k].push(t);
        }
    }
    let cap_cos = cap_cos as f64;
    let mut infos = vec![(0.0f32, 0.0f32); n_inst];
    for k in 0..n_inst {
        if tris[k].is_empty() {
            continue;
        }
        let (l, h) = (lo[k], hi[k]);
        let (cx, cz) = ((l[0] + h[0]) / 2.0, (l[2] + h[2]) / 2.0);
        let height = h[1] - l[1];
        let d = |c: usize| (pc[c][0] as f64 - cx, pc[c][2] as f64 - cz);
        let mut r = 0.0f64;
        // Per-cap radius (top, bottom): handles chamfers.
        let mut rc = [0.0f64; 2];
        // Seam: side edge closest to the back (angle π).
        let mut seam = PI;
        let mut best = f64::INFINITY;
        for &t in &tris[k] {
            let is_cap = ny[t].abs() > cap_cos;
            for c in t * 3..t * 3 + 3 {
                let (dx, dz) = d(c);
                let rad = dx.hypot(dz);
                r = r.max(rad);
                if is_cap {
                    let w = usize::from(ny[t] <= 0.0);
                    rc[w] = rc[w].max(rad);
                } else {
                    let th = dx.atan2(dz); // 0 = front (+Z), + toward +X
                    let dd = (th - PI).sin().atan2((th - PI).cos()).abs();
                    if dd < best {
                        best = dd;
                        seam = th;
                    }
                }
            }
        }
        infos[k] = (r as f32, height as f32);
        for &t in &tris[k] {
            let cs = t * 3..t * 3 + 3;
            if ny[t].abs() > cap_cos {
                let top = ny[t] > 0.0;
                let rcap = rc[usize::from(!top)].max(1e-9);
                let s = if top { 1.0 } else { -1.0 }; // bottom: seen from below, not mirrored
                for c in cs {
                    let (dx, dz) = d(c);
                    cell[c] = 1;
                    uv[c] = [
                        (0.5 + s * dx / (2.0 * rcap)) as f32,
                        (0.5 + dz / (2.0 * rcap)) as f32,
                    ];
                }
            } else {
                let (mut mx, mut mz) = (0.0, 0.0);
                for c in cs.clone() {
                    let (dx, dz) = d(c);
                    mx += dx / 3.0;
                    mz += dz / 3.0;
                }
                let uc = ((mx.atan2(mz) - seam) / (2.0 * PI)).rem_euclid(1.0);
                for c in cs {
                    let (dx, dz) = d(c);
                    let mut u = ((dx.atan2(dz) - seam) / (2.0 * PI)).rem_euclid(1.0);
                    if !(1e-6..=1.0 - 1e-6).contains(&u) {
                        u = 0.0;
                    }
                    // bring each corner within half a period of the centroid
                    if u - uc > 0.5 {
                        u -= 1.0;
                    } else if u - uc < -0.5 {
                        u += 1.0;
                    }
                    let v = (h[1] - pc[c][1] as f64) / height.max(1e-9);
                    cell[c] = 0;
                    uv[c] = [u.clamp(0.0, 1.0) as f32, v.clamp(0.0, 1.0) as f32];
                }
            }
        }
    }
    (cell, uv, infos)
}

/// Re-welds identical corners (pos, nrm, uv within 1e-6) -> (pos, nrm, uv, idx).
pub fn compact(pc: &[[f32; 3]], nc: &[[f32; 3]], uvc: &[[f32; 2]]) -> CompactMesh {
    let (pos, nrm, uv, _, idx) = compact2(pc, nc, uvc, &[]);
    (pos, nrm, uv, idx)
}

/// [`compact`] with a second UV set `uv1` per corner (empty: none) that also splits vertices;
/// returns (pos, nrm, uv, uv1, idx).
pub fn compact2(
    pc: &[[f32; 3]],
    nc: &[[f32; 3]],
    uvc: &[[f32; 2]],
    uv1: &[[f32; 2]],
) -> CompactMesh2 {
    let n = pc.len().min(nc.len()).min(uvc.len());
    let q = |v: f32| (v as f64 * 1e6).round() as i64;
    let mut seen: HashMap<[i64; 10], u32> = HashMap::with_capacity(n);
    let (mut pos, mut nrm, mut uv, mut uvb) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut idx = Vec::with_capacity(n);
    for i in 0..n {
        let (p, nn, t) = (pc[i], nc[i], uvc[i]);
        let t1 = uv1.get(i).copied();
        let w = t1.unwrap_or([0.0; 2]);
        let key = [
            q(p[0]),
            q(p[1]),
            q(p[2]),
            q(nn[0]),
            q(nn[1]),
            q(nn[2]),
            q(t[0]),
            q(t[1]),
            q(w[0]),
            q(w[1]),
        ];
        // first-appearance order (better index locality)
        let next = pos.len() as u32;
        let id = *seen.entry(key).or_insert_with(|| {
            pos.push(p);
            nrm.push(nn);
            uv.push(t);
            if let Some(t1) = t1 {
                uvb.push(t1);
            }
            next
        });
        idx.push(id);
    }
    (pos, nrm, uv, uvb, idx)
}

/// MikkTSpace-like tangents (accumulated, orthogonalized, w = ±1) for normal maps.
pub fn tangents(pos: &[[f32; 3]], nrm: &[[f32; 3]], uv: &[[f32; 2]], idx: &[u32]) -> Vec<[f32; 4]> {
    let nv = pos.len();
    let mut ta = vec![[0.0f64; 3]; nv];
    let mut ba = vec![[0.0f64; 3]; nv];
    let p64 = |i: u32| {
        let p = pos[i as usize];
        [p[0] as f64, p[1] as f64, p[2] as f64]
    };
    let w64 = |i: u32| {
        let w = uv[i as usize];
        [w[0] as f64, w[1] as f64]
    };
    for t in idx.chunks_exact(3) {
        if t.iter()
            .any(|&i| i as usize >= nv || i as usize >= uv.len())
        {
            continue;
        }
        let (p0, p1, p2) = (p64(t[0]), p64(t[1]), p64(t[2]));
        let (w0, w1, w2) = (w64(t[0]), w64(t[1]), w64(t[2]));
        let (e1, e2) = (sub(p1, p0), sub(p2, p0));
        let d1 = [w1[0] - w0[0], w1[1] - w0[1]];
        let d2 = [w2[0] - w0[0], w2[1] - w0[1]];
        let det = d1[0] * d2[1] - d2[0] * d1[1];
        let r = if det.abs() > 1e-20 { 1.0 / det } else { 0.0 };
        let mut tt = [0.0; 3]; // dP/du
        let mut bb = [0.0; 3]; // dP/dv (v pointing down)
        for a in 0..3 {
            tt[a] = (e1[a] * d2[1] - e2[a] * d1[1]) * r;
            bb[a] = (e2[a] * d1[0] - e1[a] * d2[0]) * r;
        }
        // area weighting: large triangles dominate
        let area = norm(cross(e1, e2));
        let (tn, bn) = (norm(tt), norm(bb));
        for &i in t {
            for a in 0..3 {
                if tn > 0.0 {
                    ta[i as usize][a] += tt[a] / tn * area;
                }
                if bn > 0.0 {
                    ba[i as usize][a] += bb[a] / bn * area;
                }
            }
        }
    }
    let mut out = Vec::with_capacity(nv);
    for i in 0..nv {
        let n = nrm.get(i).copied().unwrap_or([0.0, 0.0, 1.0]);
        let n = [n[0] as f64, n[1] as f64, n[2] as f64];
        let ln = norm(n).max(1e-30);
        let n = [n[0] / ln, n[1] / ln, n[2] / ln];
        let dt = dot(ta[i], n);
        let t = [
            ta[i][0] - n[0] * dt,
            ta[i][1] - n[1] * dt,
            ta[i][2] - n[2] * dt,
        ];
        let lt = norm(t);
        let t = if lt > 1e-12 {
            [t[0] / lt, t[1] / lt, t[2] / lt]
        } else {
            // fallback: any vector perpendicular to the normal
            let alt = cross(
                n,
                if n[0].abs() < 0.9 {
                    [1.0, 0.0, 0.0]
                } else {
                    [0.0, 1.0, 0.0]
                },
            );
            let la = norm(alt).max(1e-30);
            [alt[0] / la, alt[1] / la, alt[2] / la]
        };
        // cross(N, T) * w points to the image top (-v glTF)
        let hand = if -dot(cross(n, t), ba[i]) < 0.0 {
            -1.0
        } else {
            1.0
        };
        out.push([t[0] as f32, t[1] as f32, t[2] as f32, hand]);
    }
    out
}

#[cfg(test)]
/// Shelf packing of (w,h) px rectangles with margin `pad`, max width
/// `max_w`, alignment `align` -> ((x,y) position per rect, atlas width, height).
pub fn pack(sizes: &[(u32, u32)], pad: u32, max_w: u32, align: u32) -> (Vec<(u32, u32)>, u32, u32) {
    if sizes.is_empty() {
        return (Vec::new(), 0, 0);
    }
    let align = align.max(1) as u64;
    let pad = pad as u64;
    let up = |v: u64| v.div_ceil(align) * align;
    // sort: tallest first, then widest, then input order
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by_key(|&i| {
        (
            std::cmp::Reverse(sizes[i].1),
            std::cmp::Reverse(sizes[i].0),
            i,
        )
    });
    let widest = sizes
        .iter()
        .map(|&(w, _)| up(w as u64 + 2 * pad))
        .max()
        .unwrap_or(0);
    let last = (max_w as u64).max(widest);
    let mut best: Option<Packing> = None;
    let mut width = widest;
    while width <= last {
        let (mut x, mut y, mut row_h, mut used_w) = (0u64, 0u64, 0u64, 0u64);
        let mut rects = vec![(0u32, 0u32); sizes.len()];
        for &i in &order {
            let (w, h) = sizes[i];
            let (cw, ch) = (up(w as u64 + 2 * pad), up(h as u64 + 2 * pad));
            if x + cw > width {
                x = 0;
                y += row_h;
                row_h = 0;
            }
            rects[i] = ((x + pad) as u32, (y + pad) as u32);
            x += cw;
            used_w = used_w.max(x);
            row_h = row_h.max(ch);
        }
        let height = y + row_h;
        let score = (used_w.max(height), used_w * height);
        if best.as_ref().is_none_or(|b| score < b.0) {
            best = Some((score, rects, used_w, height));
        }
        width += 64;
    }
    let (_, rects, w, h) = best.unwrap();
    (rects, w as u32, h as u32)
}

/// Assigns a variant to each instance (0..n_var), avoiding the same one on close neighbors
/// (`neighbors` nearest centers); deterministic for a given seed.
pub fn assign_variants(
    centers: &[[f32; 3]],
    n_var: usize,
    seed: u32,
    neighbors: usize,
) -> Vec<usize> {
    let n = centers.len();
    let n_var = n_var.max(1);
    if n_var == 1 {
        return vec![0; n];
    }
    // Deterministic generator (splitmix64) seeded by (seed, n, n_var).
    let mut state =
        (seed as u64) ^ ((n as u64) << 32) ^ (n_var as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mut next = move || {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    let dist2 = |a: usize, b: usize| -> f64 {
        (0..3)
            .map(|k| (centers[a][k] as f64 - centers[b][k] as f64).powi(2))
            .sum()
    };
    let mut out: Vec<usize> = Vec::with_capacity(n);
    let mut count = vec![0usize; n_var];
    for i in 0..n {
        // nearest already-assigned neighbors (stable sort by distance)
        // (distance, index) keys: same order as a stable sort, but only the first ones sorted
        let mut done: Vec<(f64, usize)> = (0..i).map(|j| (dist2(i, j), j)).collect();
        let key = |a: &(f64, usize), b: &(f64, usize)| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1));
        if neighbors < done.len() {
            done.select_nth_unstable_by(neighbors, key);
            done.truncate(neighbors);
        }
        done.sort_unstable_by(key);
        let done: Vec<usize> = done.into_iter().map(|d| d.1).collect();
        let mut banned = vec![false; n_var];
        for &j in done.iter().take(neighbors) {
            banned[out[j]] = true;
        }
        let mut cands: Vec<usize> = (0..n_var).filter(|&v| !banned[v]).collect();
        if cands.is_empty() {
            cands = (0..n_var).collect();
        }
        let least = cands.iter().map(|&v| count[v]).min().unwrap();
        cands.retain(|&v| count[v] == least);
        let pick = cands[(next() % cands.len() as u64) as usize];
        out.push(pick);
        count[pick] += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    type Mesh = (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<u32>);

    /// 24-vertex box (4 per face, flat normals), CCW winding seen from outside.
    fn make_box(lo: [f32; 3], d: [f32; 3]) -> Mesh {
        let (mut pos, mut nrm, mut idx) = (Vec::new(), Vec::new(), Vec::new());
        for a in 0..3 {
            let (b, c) = ((a + 1) % 3, (a + 2) % 3);
            for s in [1.0f32, -1.0] {
                let base = pos.len() as u32;
                let mut quad = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
                if s < 0.0 {
                    quad.reverse();
                }
                for (fb, fc) in quad {
                    let mut p = lo;
                    p[a] += if s > 0.0 { d[a] } else { 0.0 };
                    p[b] += fb * d[b];
                    p[c] += fc * d[c];
                    let mut n = [0.0; 3];
                    n[a] = s;
                    pos.push(p);
                    nrm.push(n);
                }
                idx.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
            }
        }
        (pos, nrm, idx)
    }

    /// Y-axis cylinder: smooth side + two fan caps.
    fn make_cyl(c: [f32; 3], r: f32, h: f32, seg: usize, phase: f32) -> Mesh {
        let (mut pos, mut nrm, mut idx) = (Vec::new(), Vec::new(), Vec::new());
        let ang = |i: usize| phase + std::f32::consts::TAU * (i % seg) as f32 / seg as f32;
        for i in 0..seg {
            let (s, co) = ang(i).sin_cos();
            pos.push([c[0] + r * s, c[1], c[2] + r * co]);
            nrm.push([s, 0.0, co]);
            pos.push([c[0] + r * s, c[1] + h, c[2] + r * co]);
            nrm.push([s, 0.0, co]);
        }
        for i in 0..seg {
            let (b0, t0) = (2 * i as u32, 2 * i as u32 + 1);
            let (b1, t1) = (2 * ((i + 1) % seg) as u32, 2 * ((i + 1) % seg) as u32 + 1);
            idx.extend_from_slice(&[b0, b1, t1, b0, t1, t0]);
        }
        for (y, ny) in [(c[1] + h, 1.0f32), (c[1], -1.0)] {
            let base = pos.len() as u32;
            pos.push([c[0], y, c[2]]);
            nrm.push([0.0, ny, 0.0]);
            for i in 0..seg {
                let (s, co) = ang(i).sin_cos();
                pos.push([c[0] + r * s, y, c[2] + r * co]);
                nrm.push([0.0, ny, 0.0]);
            }
            for i in 0..seg as u32 {
                let (a, b) = (base + 1 + i, base + 1 + (i + 1) % seg as u32);
                if ny > 0.0 {
                    idx.extend_from_slice(&[base, a, b]);
                } else {
                    idx.extend_from_slice(&[base, b, a]);
                }
            }
        }
        (pos, nrm, idx)
    }

    fn merge(parts: &[Mesh]) -> Mesh {
        let (mut pos, mut nrm, mut idx) = (Vec::new(), Vec::new(), Vec::new());
        for (p, n, i) in parts {
            let base = pos.len() as u32;
            pos.extend_from_slice(p);
            nrm.extend_from_slice(n);
            idx.extend(i.iter().map(|v| v + base));
        }
        (pos, nrm, idx)
    }

    fn corners(pos: &[[f32; 3]], nrm: &[[f32; 3]], idx: &[u32], labels: &[u32]) -> Mesh {
        (
            idx.iter().map(|&i| pos[i as usize]).collect(),
            idx.iter().map(|&i| nrm[i as usize]).collect(),
            idx.iter().map(|&i| labels[i as usize]).collect(),
        )
    }

    const LO: [[f32; 3]; 2] = [[0.5, 0.25, -1.0], [3.0, 0.0, 2.0]];
    const DIM: [[f32; 3]; 2] = [[1.0, 2.0, 3.0], [0.4, 0.7, 0.2]];

    fn two_boxes() -> Mesh {
        merge(&[make_box(LO[0], DIM[0]), make_box(LO[1], DIM[1])])
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    #[test]
    fn uvgen_split_instances() {
        let (pos, _, idx) = make_box([0.0; 3], [1.0; 3]);
        let (lab, n) = split_instances(&pos, &idx, 1e-5);
        assert_eq!(n, 1);
        assert!(lab.iter().all(|&l| l == 0));
        let (pos, _, idx) = two_boxes();
        let (lab, n) = split_instances(&pos, &idx, 1e-5);
        assert_eq!(n, 2);
        assert!(lab[..24].iter().all(|&l| l == 0) && lab[24..].iter().all(|&l| l == 1));
        // two boxes sharing a face = a single instance
        let (pos, _, idx) = merge(&[
            make_box([0.0; 3], [1.0; 3]),
            make_box([1.0, 0.0, 0.0], [1.0; 3]),
        ]);
        assert_eq!(split_instances(&pos, &idx, 1e-5).1, 1);
    }

    #[test]
    fn uvgen_face_normals() {
        let (pos, nrm, idx) = make_box([0.0; 3], [1.0, 2.0, 3.0]);
        let lab = vec![0; pos.len()];
        let (pc, nc, _) = corners(&pos, &nrm, &idx, &lab);
        let fnm = face_normals(&pc, &nc);
        assert_eq!(fnm.len(), pc.len());
        for (a, b) in fnm.iter().zip(&nc) {
            assert!((0..3).all(|k| close(a[k], b[k])), "{a:?} vs {b:?}");
        }
        // degenerate -> falls back to nc
        let p = [[0.0f32; 3]; 3];
        let n = [[0.0f32, 1.0, 0.0]; 3];
        assert_eq!(face_normals(&p, &n)[0], [0.0, 1.0, 0.0]);
    }

    #[test]
    fn uvgen_box_instance() {
        let (pos, nrm, idx) = two_boxes();
        let (lab, n) = split_instances(&pos, &idx, 1e-5);
        let (pc, nc, lc) = corners(&pos, &nrm, &idx, &lab);
        let (cell, uv, sizes) = uv_box_instance(&pc, &nc, &lc, n);
        assert_eq!((cell.len(), uv.len(), sizes.len()), (pc.len(), pc.len(), 2));
        for k in 0..2 {
            let [dx, dy, dz] = DIM[k];
            let want = [[dz, dy], [dz, dy], [dx, dz], [dx, dz], [dx, dy], [dx, dy]];
            for c in 0..6 {
                assert!(
                    close(sizes[k][c][0], want[c][0]) && close(sizes[k][c][1], want[c][1]),
                    "{k} {c}"
                );
            }
        }
        for k in 0..2u32 {
            for c in 0..6u8 {
                let sel: Vec<usize> = (0..pc.len())
                    .filter(|&i| lc[i] == k && cell[i] == c)
                    .collect();
                assert_eq!(sel.len(), 6, "one face = 2 triangles");
                // the cell matches the normal, and the face fills [0,1]²
                let n = nc[sel[0]];
                let ax = (c / 2) as usize;
                assert_eq!(n[ax], if c % 2 == 0 { 1.0 } else { -1.0 });
                for a in [0usize, 1] {
                    let mn = sel.iter().map(|&i| uv[i][a]).fold(f32::MAX, f32::min);
                    let mx = sel.iter().map(|&i| uv[i][a]).fold(f32::MIN, f32::max);
                    assert!(close(mn, 0.0) && close(mx, 1.0));
                }
                let (lo, d) = (LO[k as usize], DIM[k as usize]);
                for &i in &sel {
                    let f = [
                        (pc[i][0] - lo[0]) / d[0],
                        (pc[i][1] - lo[1]) / d[1],
                        (pc[i][2] - lo[2]) / d[2],
                    ];
                    let (u, v) = (uv[i][0], uv[i][1]);
                    if ax != 1 {
                        // side faces: world +Y = image top (v = 0 at top, glTF)
                        assert!(close(v, 1.0 - f[1]));
                    } else {
                        assert!(close(u, f[0]) && close(v, f[2]));
                    }
                    // not mirrored from outside: u increases toward the viewer's right
                    match c {
                        0 => assert!(close(u, 1.0 - f[2])),
                        1 => assert!(close(u, f[2])),
                        4 => assert!(close(u, f[0])),
                        5 => assert!(close(u, 1.0 - f[0])),
                        _ => {}
                    }
                }
            }
        }
    }

    #[test]
    fn uvgen_box_world() {
        let (pos, nrm, idx) = make_box([0.0; 3], [1.0, 2.0, 3.0]);
        let (pc, nc, _) = corners(&pos, &nrm, &idx, &vec![0; pos.len()]);
        let uv = uv_box_world(&pc, &nc, 0.5);
        for i in 0..pc.len() {
            let (p, n) = (pc[i], nc[i]);
            let want = if n[0] != 0.0 {
                [-n[0] * p[2] / 0.5, -p[1] / 0.5]
            } else if n[1] != 0.0 {
                [p[0] / 0.5, n[1] * p[2] / 0.5]
            } else {
                [n[2] * p[0] / 0.5, -p[1] / 0.5]
            };
            assert!(
                close(uv[i][0], want[0]) && close(uv[i][1], want[1]),
                "{p:?} {n:?}"
            );
        }
    }

    #[test]
    fn uvgen_cylinder() {
        // different phases: with and without a vertex exactly at the back
        let (pos, nrm, idx) = merge(&[
            make_cyl([0.0, 0.0, 0.0], 0.05, 0.11, 32, 0.0),
            make_cyl([1.0, 0.5, -2.0], 0.3, 0.2, 32, 0.07),
        ]);
        let (lab, n) = split_instances(&pos, &idx, 1e-5);
        assert_eq!(n, 2);
        let (pc, nc, lc) = corners(&pos, &nrm, &idx, &lab);
        let (cell, uv, info) = uv_cylinder(&pc, &nc, &lc, n, 0.9);
        assert!((info[0].0 - 0.05).abs() < 1e-5 && (info[0].1 - 0.11).abs() < 1e-5);
        assert!((info[1].0 - 0.3).abs() < 1e-5 && (info[1].1 - 0.2).abs() < 1e-5);
        let (mut n_side, mut n_cap) = (0, 0);
        let mut u_cover = [[1.0f32, 0.0]; 2];
        for t in 0..pc.len() / 3 {
            let c = t * 3..t * 3 + 3;
            assert!(cell[c.clone()].iter().all(|&x| x == cell[t * 3]));
            let us: Vec<f32> = c.clone().map(|i| uv[i][0]).collect();
            for i in c.clone() {
                assert!((0.0..=1.0).contains(&uv[i][0]) && (0.0..=1.0).contains(&uv[i][1]));
            }
            if cell[t * 3] == 0 {
                n_side += 1;
                let span = us.iter().cloned().fold(f32::MIN, f32::max)
                    - us.iter().cloned().fold(f32::MAX, f32::min);
                assert!(span <= 0.5, "triangle straddles the seam: {us:?}");
                assert!(span < 1.5 / 32.0, "one segment = 1/32 turn: {us:?}");
                let k = lc[t * 3] as usize;
                for i in c {
                    u_cover[k][0] = u_cover[k][0].min(uv[i][0]);
                    u_cover[k][1] = u_cover[k][1].max(uv[i][0]);
                    // v = 0 at top
                    let (y0, h) = if k == 0 { (0.0, 0.11) } else { (0.5, 0.2) };
                    assert!((uv[i][1] - (1.0 - (pc[i][1] - y0) / h)).abs() < 1e-4);
                }
            } else {
                n_cap += 1;
                // centered inscribed disk: radius 0.5 around (0.5, 0.5)
                for i in c {
                    let r = (uv[i][0] - 0.5).hypot(uv[i][1] - 0.5);
                    assert!(r < 1e-5 || (r - 0.5).abs() < 1e-4);
                }
            }
        }
        assert_eq!((n_side, n_cap), (2 * 64, 2 * 64));
        for uc in &u_cover[..2] {
            assert!(close(uc[0], 0.0) && close(uc[1], 1.0), "{:?}", uc);
        }
        // u = 0.5 at the front (+Z) for the unphased cylinder
        let front = (0..pc.len())
            .find(|&i| lc[i] == 0 && cell[i] == 0 && pc[i][0].abs() < 1e-6 && pc[i][2] > 0.0)
            .unwrap();
        assert!((uv[front][0] - 0.5).abs() < 1e-5);
        // u increases toward +X from the front (left -> right seen from outside)
        let right = (0..pc.len())
            .find(|&i| lc[i] == 0 && cell[i] == 0 && pc[i][0] > 0.0499)
            .unwrap();
        assert!((uv[right][0] - 0.75).abs() < 1e-5);
    }

    #[test]
    fn uvgen_compact() {
        let (pos, nrm, idx) = two_boxes();
        let (lab, n) = split_instances(&pos, &idx, 1e-5);
        let (pc, nc, lc) = corners(&pos, &nrm, &idx, &lab);
        let (_, uvc, _) = uv_box_instance(&pc, &nc, &lc, n);
        let (p, nn, uv, ix) = compact(&pc, &nc, &uvc);
        assert_eq!(pc.len(), 72);
        assert_eq!((p.len(), nn.len(), uv.len(), ix.len()), (48, 48, 48, 72));
        for (c, &i) in ix.iter().enumerate() {
            let i = i as usize;
            assert_eq!((p[i], nn[i]), (pc[c], nc[c]));
            assert!(close(uv[i][0], uvc[c][0]) && close(uv[i][1], uvc[c][1]));
        }
        // first-appearance order
        assert_eq!(&ix[..6], &[0, 1, 2, 0, 2, 3]);
    }

    #[test]
    fn uvgen_tangents() {
        let (pos, nrm, idx) = merge(&[
            make_box(LO[0], DIM[0]),
            make_cyl([5.0, 0.0, 0.0], 0.3, 0.2, 32, 0.07),
        ]);
        let (lab, n) = split_instances(&pos, &idx, 1e-5);
        let (pc, nc, lc) = corners(&pos, &nrm, &idx, &lab);
        let (_, mut uvc, _) = uv_box_instance(&pc, &nc, &lc, n);
        let (_, uv_cyl, _) = uv_cylinder(&pc, &nc, &lc, n, 0.9);
        for i in 0..pc.len() {
            if lc[i] == 1 {
                uvc[i] = uv_cyl[i];
            }
        }
        let (p, nn, uv, ix) = compact(&pc, &nc, &uvc);
        let tg = tangents(&p, &nn, &uv, &ix);
        assert_eq!(tg.len(), p.len());
        for (t, n) in tg.iter().zip(&nn) {
            let d = t[0] * n[0] + t[1] * n[1] + t[2] * n[2];
            let l = (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt();
            assert!(d.abs() < 1e-4, "non-orthogonal tangent: {d}");
            assert!((l - 1.0).abs() < 1e-4);
            assert_eq!(t[3].abs(), 1.0);
        }
        // box +Z face: T = +X, cross(N, T) * w = +Y (image top) -> w = +1
        for i in 0..p.len() {
            if nn[i] == [0.0, 0.0, 1.0] {
                assert!(close(tg[i][0], 1.0) && tg[i][3] == 1.0, "{:?}", tg[i]);
            }
        }
        // only the box bottom is mirrored (like the Python: u = fx, v = fz seen from below)
        for i in 0..p.len() {
            let box_bottom = nn[i] == [0.0, -1.0, 0.0] && p[i][0] < 4.0;
            assert_eq!(
                tg[i][3],
                if box_bottom { -1.0 } else { 1.0 },
                "{:?} {:?}",
                p[i],
                nn[i]
            );
        }
    }

    #[test]
    fn uvgen_pack() {
        let sizes: Vec<(u32, u32)> = (0..37u32)
            .map(|i| (40 + (i * 37) % 200, 30 + (i * 53) % 170))
            .collect();
        for (pad, max_w, align) in [(16, 1024, 8), (4, 600, 4), (0, 4096, 1), (16, 512, 8)] {
            let (rects, w, h) = pack(&sizes, pad, max_w, align);
            assert_eq!(rects.len(), sizes.len());
            assert!(w <= max_w && w > 0 && h > 0, "width {w} > {max_w}");
            for (i, (&(x, y), &(rw, rh))) in rects.iter().zip(&sizes).enumerate() {
                assert!(x >= pad && y >= pad && x + rw + pad <= w && y + rh + pad <= h);
                assert_eq!(((x - pad) % align, (y - pad) % align), (0, 0));
                for (j, (&(x2, y2), &(w2, h2))) in rects.iter().zip(&sizes).enumerate().skip(i + 1)
                {
                    // `pad`-inflated rectangles are disjoint
                    let sep = x + rw + pad <= x2 - pad
                        || x2 + w2 + pad <= x - pad
                        || y + rh + pad <= y2 - pad
                        || y2 + h2 + pad <= y - pad;
                    assert!(sep, "overlap {i} / {j}");
                }
            }
        }
        assert_eq!(pack(&[], 16, 1024, 8), (vec![], 0, 0));
        assert_eq!(pack(&[(100, 50)], 16, 4096, 8), (vec![(16, 16)], 136, 88));
    }

    #[test]
    fn uvgen_assign_variants() {
        // 11 x 4 grid (like the 44 cans)
        let centers: Vec<[f32; 3]> = (0..44)
            .map(|i| [(i % 11) as f32 * 0.1, 0.0, (i / 11) as f32 * 0.1])
            .collect();
        let a = assign_variants(&centers, 6, 3, 2);
        assert_eq!(a, assign_variants(&centers, 6, 3, 2));
        assert_ne!(a, assign_variants(&centers, 6, 4, 2));
        assert!(a.iter().all(|&v| v < 6));
        // row: with n_var >= 3 and 2 neighbors, two adjacent instances always differ
        for n_var in 3..6 {
            for seed in 0..20 {
                let row: Vec<[f32; 3]> = (0..30).map(|i| [i as f32 * 0.1, 0.0, 0.0]).collect();
                let v = assign_variants(&row, n_var, seed, 2);
                assert!(v.windows(2).all(|w| w[0] != w[1]), "{v:?}");
                assert!(v.windows(3).all(|w| w[0] != w[2]), "{v:?}");
                let mut count = vec![0; n_var];
                v.iter().for_each(|&x| count[x] += 1);
                assert!(count.iter().all(|&c| c > 0));
            }
        }
        assert_eq!(assign_variants(&centers, 1, 0, 6), vec![0; 44]);
        // large instance counts: a single variant is immediate
        let many: Vec<[f32; 3]> = (0..25_600).map(|i| [i as f32, 0.0, 0.0]).collect();
        let t = std::time::Instant::now();
        assert_eq!(assign_variants(&many, 1, 0, 6), vec![0; 25_600]);
        assert!(t.elapsed().as_secs_f32() < 0.5);
        assert!(assign_variants(&[], 4, 0, 6).is_empty());
    }

    /// Writes geometry + results for comparison with texturage/texlib/uv.py
    /// (SCULTA_UVGEN_DUMP=<file> cargo test --release uvgen_dump -- --ignored).
    #[test]
    #[ignore]
    fn uvgen_dump() {
        use std::fmt::Write;
        let Ok(path) = std::env::var("SCULTA_UVGEN_DUMP") else {
            return;
        };
        let mut s = String::new();
        let mut line = |name: &str, v: Vec<f64>| {
            write!(s, "{name}").unwrap();
            v.iter().for_each(|x| write!(s, " {x}").unwrap());
            s.push('\n');
        };
        let f3 = |v: &[[f32; 3]]| v.iter().flatten().map(|&x| x as f64).collect::<Vec<_>>();
        let f2 = |v: &[[f32; 2]]| v.iter().flatten().map(|&x| x as f64).collect::<Vec<_>>();
        for (name, (pos, nrm, idx)) in [
            ("box", two_boxes()),
            (
                "cyl",
                merge(&[
                    make_cyl([0.0; 3], 0.05, 0.11, 32, 0.0),
                    make_cyl([1.0, 0.5, -2.0], 0.3, 0.2, 32, 0.07),
                ]),
            ),
        ] {
            let (lab, n) = split_instances(&pos, &idx, 1e-5);
            let (pc, nc, lc) = corners(&pos, &nrm, &idx, &lab);
            line(&format!("{name}_pc"), f3(&pc));
            line(&format!("{name}_nc"), f3(&nc));
            line(
                &format!("{name}_lab"),
                lc.iter().map(|&x| x as f64).collect(),
            );
            let (cell, uvc) = if name == "box" {
                let (c, u, _) = uv_box_instance(&pc, &nc, &lc, n);
                (c, u)
            } else {
                let (c, u, _) = uv_cylinder(&pc, &nc, &lc, n, 0.9);
                (c, u)
            };
            line(
                &format!("{name}_cell"),
                cell.iter().map(|&x| x as f64).collect(),
            );
            line(&format!("{name}_uv"), f2(&uvc));
            line(&format!("{name}_world"), f2(&uv_box_world(&pc, &nc, 0.37)));
            let (p, nn, uv, ix) = compact(&pc, &nc, &uvc);
            line(&format!("{name}_cpos"), f3(&p));
            line(&format!("{name}_cnrm"), f3(&nn));
            line(&format!("{name}_cuv"), f2(&uv));
            line(
                &format!("{name}_cidx"),
                ix.iter().map(|&x| x as f64).collect(),
            );
            line(
                &format!("{name}_tan"),
                tangents(&p, &nn, &uv, &ix)
                    .iter()
                    .flatten()
                    .map(|&x| x as f64)
                    .collect(),
            );
        }
        std::fs::write(path, s).unwrap();
    }
}
