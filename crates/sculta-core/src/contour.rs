//! Shared Surface Nets core used by `remesh_voxel` and `smooth_boolean`: the exact X/Y/Z scanline
//! triangle rasterizer of the parity voxelizer, the per-cell manifold repair of the occupancy grid
//! (every cell's inside and outside corners 6-connected; driven by a dense sweep for remesh and a
//! sparse worklist for the blend), the cell corner mask and the quad emission. Vertex placement
//! stays with each caller (scanline snap for remesh, field crossings + Newton for the blend).
//!
//! The occupancy lives behind [`OccupancyGrid`] so the remesher keeps its dense `Vec<bool>` while
//! the smooth boolean uses a bitset over a much larger sparse grid. Node `(x, y, z)` has the
//! linear index `(z * ny + y) * nx + x`; cell `(x, y, z)` is the cube whose lowest corner is that
//! node, and is keyed by the same index.

use smallvec::{smallvec, SmallVec};

/// Inside/outside flags on the nodes of an `nx * ny * nz` grid.
pub(crate) trait OccupancyGrid {
    fn dims(&self) -> (usize, usize, usize);
    fn get(&self, i: usize) -> bool;
    fn set_inside(&mut self, i: usize);
}

/// Dense byte-per-node occupancy (the remesher's grid).
pub(crate) struct DenseOcc {
    pub nx: usize,
    pub ny: usize,
    pub nz: usize,
    pub inside: Vec<bool>,
}

impl OccupancyGrid for DenseOcc {
    #[inline]
    fn dims(&self) -> (usize, usize, usize) {
        (self.nx, self.ny, self.nz)
    }
    #[inline]
    fn get(&self, i: usize) -> bool {
        self.inside[i]
    }
    #[inline]
    fn set_inside(&mut self, i: usize) {
        self.inside[i] = true;
    }
}

/// Bit-per-node occupancy (the smooth boolean's grid: memory is 1 bit per dense node).
pub(crate) struct BitOcc {
    pub nx: usize,
    pub ny: usize,
    pub nz: usize,
    pub bits: Vec<u64>,
}

impl BitOcc {
    pub fn new(nx: usize, ny: usize, nz: usize) -> Self {
        let n = nx * ny * nz;
        Self { nx, ny, nz, bits: vec![0u64; n.div_ceil(64)] }
    }
}

impl OccupancyGrid for BitOcc {
    #[inline]
    fn dims(&self) -> (usize, usize, usize) {
        (self.nx, self.ny, self.nz)
    }
    #[inline]
    fn get(&self, i: usize) -> bool {
        (self.bits[i >> 6] >> (i & 63)) & 1 != 0
    }
    #[inline]
    fn set_inside(&mut self, i: usize) {
        self.bits[i >> 6] |= 1u64 << (i & 63);
    }
}

/// Exact scanline rasterization of one triangle onto a `(p, q)` lattice of rays running along `r`:
/// calls `push_hit(ip, iq, r_hit, delta)` for every ray `(op + eps_p + ip*h, oq + eps_q + iq*h)`
/// that pierces the triangle, `delta` being the crossing direction (+1 / -1) for the winding rule.
/// The tiny per-axis jitter `eps_*` keeps rays off exact vertices and edges.
#[expect(
    clippy::too_many_arguments,
    reason = "internal voxel-grid scanline rasterizer taking scalar triangle coordinates"
)]
#[inline]
pub(crate) fn project_tri_scanlines<F: FnMut(usize, usize, f64, i32)>(
    r0: f64, p0: f64, q0: f64,
    r1: f64, p1: f64, q1: f64,
    r2: f64, p2: f64, q2: f64,
    op: f64, oq: f64, np: usize, nq: usize,
    eps_p: f64, eps_q: f64, h: f64, inv_h: f64,
    mut push_hit: F,
) {
    let min_p = p0.min(p1).min(p2);
    let max_p = p0.max(p1).max(p2);
    let min_q = q0.min(q1).min(q2);
    let max_q = q0.max(q1).max(q2);
    let p_lo = (((min_p - op) * inv_h).floor() as isize).clamp(0, np as isize - 1) as usize;
    let p_hi = (((max_p - op) * inv_h).ceil() as isize).clamp(0, np as isize - 1) as usize;
    let q_lo = (((min_q - oq) * inv_h).floor() as isize).clamp(0, nq as isize - 1) as usize;
    let q_hi = (((max_q - oq) * inv_h).ceil() as isize).clamp(0, nq as isize - 1) as usize;

    let d1p = p1 - p0;
    let d1q = q1 - q0;
    let d2p = p2 - p0;
    let d2q = q2 - q0;
    let det = d1p * d2q - d1q * d2p;
    if det.abs() < 1e-18 {
        return;
    }
    let inv_det = 1.0 / det;
    let d1r = r1 - r0;
    let d2r = r2 - r0;
    let delta = if det < 0.0 { 1 } else { -1 };

    let a_u = d2q * inv_det;
    let b_u = -d2p * inv_det;
    let a_v = -d1q * inv_det;
    let b_v = d1p * inv_det;
    let du_dp = a_u * h;
    let dv_dp = a_v * h;
    let rp0 = (op + eps_p - p0) + (p_lo as f64) * h;
    let rq_base = oq + eps_q - q0;
    let u_base = rp0 * a_u;
    let v_base = rp0 * a_v;

    for iq in q_lo..=q_hi {
        let rq = rq_base + (iq as f64) * h;
        let mut u = u_base + rq * b_u;
        let mut v = v_base + rq * b_v;
        for ip in p_lo..=p_hi {
            if u >= 0.0 && v >= 0.0 && u + v <= 1.0 {
                let r_hit = r0 + u * d1r + v * d2r;
                push_hit(ip, iq, r_hit, delta);
            }
            u += du_dp;
            v += dv_dp;
        }
    }
}

// By planar graph duality on the cube Q_3, a Surface Nets cell produces a single manifold disk
// neighborhood (0 non-manifold edges, 0 pinch vertices) iff both the inside corners (`mask`) and
// outside corners (`!mask`) are 6-connected in Q_3.
const fn is_connected_q3(sub: u8) -> bool {
    if sub == 0 {
        return true;
    }
    let start = sub.trailing_zeros() as u8;
    let mut vis = 1u8 << start;
    let mut frontier = vis;
    while frontier != 0 {
        let mut next = 0u8;
        let mut f = frontier;
        while f != 0 {
            let c = f.trailing_zeros() as u8;
            f &= f - 1;
            next |= (1u8 << (c ^ 1)) | (1u8 << (c ^ 2)) | (1u8 << (c ^ 4));
        }
        frontier = next & sub & !vis;
        vis |= frontier;
    }
    vis == sub
}

pub(crate) const MANIFOLD_MASK: [bool; 256] = {
    let mut tbl = [false; 256];
    let mut m = 0usize;
    while m < 256 {
        let b = m as u8;
        tbl[m] = b == 0 || b == 255 || (is_connected_q3(b) && is_connected_q3(!b));
        m += 1;
    }
    tbl
};

/// The 12 cube edges as corner pairs (corner bit `1` = +x, `2` = +y, `4` = +z).
pub(crate) const CUBE_EDGES: [(usize, usize); 12] = [
    (0, 1), (2, 3), (4, 5), (6, 7),
    (0, 2), (1, 3), (4, 6), (5, 7),
    (0, 4), (1, 5), (2, 6), (3, 7),
];

/// Linear node indices of the 8 corners of cell `(x, y, z)`, in corner-bit order.
#[inline]
pub(crate) fn cell_corners(nx: usize, ny: usize, x: usize, y: usize, z: usize) -> [usize; 8] {
    let i0 = (z * ny + y) * nx + x;
    let sy = nx;
    let sz = nx * ny;
    [i0, i0 + 1, i0 + sy, i0 + sy + 1, i0 + sz, i0 + sz + 1, i0 + sz + sy, i0 + sz + sy + 1]
}

/// Inside-corner mask of cell `(x, y, z)` (bit `k` set when corner `k` is inside).
#[inline]
pub(crate) fn cell_mask<G: OccupancyGrid>(g: &G, x: usize, y: usize, z: usize) -> u8 {
    let (nx, ny, _) = g.dims();
    let c = cell_corners(nx, ny, x, y, z);
    let mut mask = 0u8;
    for (k, &i) in c.iter().enumerate() {
        if g.get(i) {
            mask |= 1 << k;
        }
    }
    mask
}

/// Repairs one cell if its occupancy pattern is non-manifold, by switching the fewest interior
/// corners (never the outer padding layer) from outside to inside; ties go to the smallest corner
/// subset. Returns the corner bits that were switched (0 when nothing changed).
#[inline]
pub(crate) fn repair_cell<G: OccupancyGrid>(g: &mut G, x: usize, y: usize, z: usize) -> u8 {
    let (nx, ny, nz) = g.dims();
    let mask = cell_mask(g, x, y, z);
    if MANIFOLD_MASK[mask as usize] {
        return 0;
    }
    let z0_in = z >= 1 && z <= nz - 2;
    let z1_in = z < nz - 2;
    let y0_in = y >= 1 && y <= ny - 2;
    let y1_in = y < ny - 2;
    let x0_in = x >= 1 && x <= nx - 2;
    let x1_in = x < nx - 2;
    let mut interior = 0u8;
    if x0_in && y0_in && z0_in { interior |= 1; }
    if x1_in && y0_in && z0_in { interior |= 2; }
    if x0_in && y1_in && z0_in { interior |= 4; }
    if x1_in && y1_in && z0_in { interior |= 8; }
    if x0_in && y0_in && z1_in { interior |= 16; }
    if x1_in && y0_in && z1_in { interior |= 32; }
    if x0_in && y1_in && z1_in { interior |= 64; }
    if x1_in && y1_in && z1_in { interior |= 128; }
    let avail = interior & !mask;
    let mut best_add = avail;
    let mut best_cnt = avail.count_ones() + 1;
    let mut sub = avail;
    while sub != 0 {
        let cnt = sub.count_ones();
        if cnt <= best_cnt
            && MANIFOLD_MASK[(mask | sub) as usize]
            && (cnt < best_cnt || sub < best_add)
        {
            best_cnt = cnt;
            best_add = sub;
        }
        sub = (sub - 1) & avail;
    }
    if best_add != 0 {
        let c = cell_corners(nx, ny, x, y, z);
        for (k, &i) in c.iter().enumerate() {
            if best_add & (1 << k) != 0 {
                g.set_inside(i);
            }
        }
    }
    best_add
}

/// Dense manifold repair: full `(z, y, x)` sweeps over every cell until a sweep changes nothing.
/// Monotone interior-only (`false -> true`) repair guarantees termination and keeps the outer
/// padding layer (`0` and `n-1`) strictly outside.
pub(crate) fn repair_manifold_dense<G: OccupancyGrid>(g: &mut G) {
    let (nx, ny, nz) = g.dims();
    let max_passes = (nx + ny + nz).max(64);
    for _pass in 0..max_passes {
        let mut changed = false;
        for z in 0..(nz - 1) {
            for y in 0..(ny - 1) {
                for x in 0..(nx - 1) {
                    if repair_cell(g, x, y, z) != 0 {
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
}

/// Cell key -> `(x, y, z)`.
#[inline]
pub(crate) fn unkey(key: u64, nx: usize, ny: usize) -> (usize, usize, usize) {
    let k = key as usize;
    let x = k % nx;
    let r = k / nx;
    (x, r % ny, r / ny)
}

/// Sparse manifold repair for large grids: starts from the given candidate cells (any order) and
/// re-examines only the cells around switched nodes, in sorted key order, until nothing changes.
/// Returns every cell that has both inside and outside corners afterwards, sorted by key.
pub(crate) fn repair_manifold_sparse<G: OccupancyGrid>(g: &mut G, mut cells: Vec<u64>) -> Vec<u64> {
    let (nx, ny, nz) = g.dims();
    cells.sort_unstable();
    cells.dedup();
    let mut touched: Vec<u64> = Vec::new();
    let mut pending = cells.clone();
    while !pending.is_empty() {
        let mut next: Vec<u64> = Vec::new();
        for &key in &pending {
            let (x, y, z) = unkey(key, nx, ny);
            let flipped = repair_cell(g, x, y, z);
            if flipped == 0 {
                continue;
            }
            for k in 0..8usize {
                if flipped & (1 << k) == 0 {
                    continue;
                }
                let (cx, cy, cz) = (x + (k & 1), y + ((k >> 1) & 1), z + ((k >> 2) & 1));
                // The 8 cells sharing node (cx, cy, cz).
                for dz in 0..2usize {
                    for dy in 0..2usize {
                        for dx in 0..2usize {
                            if cx < dx || cy < dy || cz < dz {
                                continue;
                            }
                            let (qx, qy, qz) = (cx - dx, cy - dy, cz - dz);
                            if qx + 1 >= nx || qy + 1 >= ny || qz + 1 >= nz {
                                continue;
                            }
                            next.push(((qz * ny + qy) * nx + qx) as u64);
                        }
                    }
                }
            }
        }
        next.sort_unstable();
        next.dedup();
        touched.extend_from_slice(&next);
        pending = next;
    }
    cells.extend_from_slice(&touched);
    cells.sort_unstable();
    cells.dedup();
    cells.retain(|&key| {
        let (x, y, z) = unkey(key, nx, ny);
        let m = cell_mask(g, x, y, z);
        m != 0 && m != 255
    });
    cells
}

/// Emits the Surface Nets quads of the up-to-three sign-changing grid edges leaving node
/// `(x, y, z)` in `+x`, `+y`, `+z` (each quad joins the vertices of the 4 cells around the edge),
/// wound so that the inside lies behind the quad. `vert_of(x, y, z)` returns the vertex of a cell
/// or `u32::MAX`. The node must satisfy `1 <= x, y, z <= n - 2`.
#[inline]
pub(crate) fn emit_node_quads<G: OccupancyGrid>(
    g: &G,
    x: usize,
    y: usize,
    z: usize,
    vert_of: impl Fn(usize, usize, usize) -> u32,
    mut push: impl FnMut(SmallVec<[usize; 4]>),
) {
    let (nx, ny, nz) = g.dims();
    let idx3 = |x: usize, y: usize, z: usize| -> usize { (z * ny + y) * nx + x };
    let s0 = g.get(idx3(x, y, z));
    if x + 1 < nx && s0 != g.get(idx3(x + 1, y, z)) {
        let v00 = vert_of(x, y - 1, z - 1);
        let v10 = vert_of(x, y, z - 1);
        let v11 = vert_of(x, y, z);
        let v01 = vert_of(x, y - 1, z);
        if v00 != u32::MAX && v10 != u32::MAX && v11 != u32::MAX && v01 != u32::MAX {
            push(if s0 {
                smallvec![v00 as usize, v10 as usize, v11 as usize, v01 as usize]
            } else {
                smallvec![v00 as usize, v01 as usize, v11 as usize, v10 as usize]
            });
        }
    }
    if y + 1 < ny && s0 != g.get(idx3(x, y + 1, z)) {
        let v00 = vert_of(x - 1, y, z - 1);
        let v01 = vert_of(x - 1, y, z);
        let v11 = vert_of(x, y, z);
        let v10 = vert_of(x, y, z - 1);
        if v00 != u32::MAX && v10 != u32::MAX && v11 != u32::MAX && v01 != u32::MAX {
            push(if s0 {
                smallvec![v00 as usize, v01 as usize, v11 as usize, v10 as usize]
            } else {
                smallvec![v00 as usize, v10 as usize, v11 as usize, v01 as usize]
            });
        }
    }
    if z + 1 < nz && s0 != g.get(idx3(x, y, z + 1)) {
        let v00 = vert_of(x - 1, y - 1, z);
        let v10 = vert_of(x, y - 1, z);
        let v11 = vert_of(x, y, z);
        let v01 = vert_of(x - 1, y, z);
        if v00 != u32::MAX && v10 != u32::MAX && v11 != u32::MAX && v01 != u32::MAX {
            push(if s0 {
                smallvec![v00 as usize, v10 as usize, v11 as usize, v01 as usize]
            } else {
                smallvec![v00 as usize, v01 as usize, v11 as usize, v10 as usize]
            });
        }
    }
}
