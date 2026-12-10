//! Smooth CSG on meshes (`add/cut/intersect/union(..., blend=r)`): every operand becomes a
//! signed distance field sampled on one sparse voxel grid, the fields are combined with polynomial
//! smooth min/max of radius `r`, and the zero level is contoured by the same manifold-safe
//! Surface Nets core as `remesh`. Works with any watertight part, so organic shapes (bodies, faces,
//! creatures) are built from the existing primitives with rounded joints instead of hard seams.
//!
//! How it stays cheap on large parts:
//! - each operand's signed distance is its exact distance to its triangles (BVH), clamped to a
//!   band `B = 1.25 * max_blend + 3h`, signed by the remesher's scanline parity voxelizer;
//! - the grid is cut into 8³ node bricks. Every brick gets a certified interval of the combined
//!   field from one distance query at its centre (distances are 1-Lipschitz and smooth min/max is
//!   monotone in each argument); bricks whose interval stays outside `(-2h, 2h)` cannot hold the
//!   surface and are never sampled. Only the remaining bricks store per-node values, so memory
//!   and time scale with surface area, not volume;
//! - the occupancy (field < 0) is one bit per node, repaired to manifold by the shared Surface
//!   Nets core, then each surface cell gets a vertex at the mean of its edge zero-crossings,
//!   refined by two Newton steps on the cell's trilinear field.

use crate::boolean::{check_overlapping_components, BoolOp, OverlapCheck};
use crate::bvh4::Bvh4;
use crate::contour::{
    cell_corners, cell_mask, emit_node_quads, project_tri_scanlines, repair_manifold_sparse,
    unkey, BitOcc, OccupancyGrid, CUBE_EDGES,
};
use crate::invariants::MeshInvariants;
use crate::math::{Aabb, Vec3};
use crate::mesh::PolyMesh;

/// One operand folded onto the running result, left to right: `(op, mesh, blend radius)`.
/// A radius of `0` keeps a sharp joint for that operand (still on the shared grid).
pub type BlendOperand<'a> = (BoolOp, &'a PolyMesh, f64);

/// What happened during a smooth boolean, for warnings and the observation line.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BlendReport {
    /// Voxel edge actually used (model units).
    pub voxel: f64,
    /// The requested voxel was coarsened to stay inside the sample budget.
    pub coarsened: bool,
    /// Distance samples evaluated (sparse grid).
    pub samples: usize,
    /// Human-readable warnings (coarsening, a blend radius under 2 voxels, ...).
    pub warnings: Vec<String>,
    /// Voxel the caller asked for, or the automatic choice before any coarsening.
    pub requested_voxel: f64,
    /// Nodes of the dense-equivalent grid (`nx * ny * nz`); only `samples` of them are evaluated.
    pub grid_nodes: usize,
}

/// Default voxel when the caller passes `voxel <= 0`: fine enough that the smallest blend radius
/// spans several cells, bounded by the sample budget.
pub const AUTO_VOXEL_PER_BLEND: f64 = 4.0;

/// Coarsest automatic voxel, as a fraction of the bounding-box diagonal of all operands.
pub const AUTO_VOXEL_MAX_DIAG_FRACTION: f64 = 1.0 / 64.0;

/// Most field samples (nodes of active bricks) one smooth boolean may evaluate (~4 bytes each).
pub const MAX_BLEND_SAMPLES: usize = 32_000_000;

/// Most nodes of the dense-equivalent grid (occupancy costs 1 bit per node).
pub const MAX_BLEND_GRID_NODES: usize = 600_000_000;

/// Faces an automatic voxel aims under (the scene rejects parts over 200000 faces): the auto
/// voxel is never finer than what the operands' surface area needs to stay below it.
pub const AUTO_MAX_FACES: f64 = 150_000.0;

/// Surface Nets quads per (area / h^2) on blended heads and bodies (~1.45 measured), with margin.
const FACES_PER_AREA_CELL: f64 = 1.6;

const BRICK: usize = 8;
const BRICK_NODES: usize = BRICK * BRICK * BRICK;
const SLOT_OUTSIDE: u32 = u32::MAX;
const SLOT_INSIDE: u32 = u32::MAX - 1;

// ---------------------------------------------------------------------------------------------
// Smooth min / max (Inigo Quilez, polynomial)
// ---------------------------------------------------------------------------------------------

#[inline]
fn smin(a: f64, b: f64, k: f64) -> f64 {
    if k <= 0.0 {
        return a.min(b);
    }
    let hh = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - hh * hh * k * 0.25
}

#[inline]
fn smax(a: f64, b: f64, k: f64) -> f64 {
    -smin(-a, -b, k)
}

/// Folds one operand value `b` onto the running value `a`.
#[inline]
fn combine(op: BoolOp, a: f64, b: f64, k: f64) -> f64 {
    match op {
        BoolOp::Union => smin(a, b, k),
        BoolOp::Difference => smax(a, -b, k),
        BoolOp::Intersect => smax(a, b, k),
    }
}

// ---------------------------------------------------------------------------------------------
// Operand geometry: triangles + BVH (exact unsigned distance) and X-scanline parity (sign)
// ---------------------------------------------------------------------------------------------

struct Shape {
    tris: Vec<[Vec3; 3]>,
    tri_bb: Vec<Aabb>,
    bvh: Bvh4,
    aabb: Aabb,
}

impl Shape {
    fn new(mesh: &PolyMesh) -> Self {
        let mut tris = Vec::with_capacity(mesh.faces.len() * 2);
        for fi in 0..mesh.faces.len() {
            for [a, b, c] in mesh.triangulate_face(fi) {
                tris.push([mesh.verts[a], mesh.verts[b], mesh.verts[c]]);
            }
        }
        let tri_bb: Vec<Aabb> = tris
            .iter()
            .map(|t| {
                let mut bb = Aabb::empty();
                bb.include(t[0]);
                bb.include(t[1]);
                bb.include(t[2]);
                bb
            })
            .collect();
        let bvh = Bvh4::build(tris.len(), |i| tri_bb[i], |i| tri_bb[i].min + tri_bb[i].max);
        Self { tris, tri_bb, bvh, aabb: mesh.aabb() }
    }

    /// Exact distance from `p` to the surface if it is strictly below `limit`.
    fn dist_below(&self, p: Vec3, limit: f64) -> Option<f64> {
        let q = Aabb { min: p, max: p };
        let mut best = limit * limit;
        let mut found = false;
        let tris = &self.tris;
        let tri_bb = &self.tri_bb;
        self.bvh.traverse_closest(&q, &mut best, false, |leaf, best_d2| {
            for &ti in leaf {
                let ti = ti as usize;
                if point_aabb_dist_sq(p, &tri_bb[ti]) >= *best_d2 {
                    continue;
                }
                let t = &tris[ti];
                let d2 = (closest_pt_on_tri(p, t[0], t[1], t[2]) - p).len_sq();
                if d2 < *best_d2 {
                    *best_d2 = d2;
                    found = true;
                }
            }
            false
        });
        found.then(|| best.sqrt())
    }
}

#[inline]
fn point_aabb_dist_sq(p: Vec3, b: &Aabb) -> f64 {
    let dx = (b.min.x - p.x).max(p.x - b.max.x).max(0.0);
    let dy = (b.min.y - p.y).max(p.y - b.max.y).max(0.0);
    let dz = (b.min.z - p.z).max(p.z - b.max.z).max(0.0);
    dx * dx + dy * dy + dz * dz
}

/// Closest point on triangle `abc` to `p` (Ericson, Real-Time Collision Detection 5.1.5).
fn closest_pt_on_tri(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return a + ab * v;
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return a + ac * w;
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return b + (c - b) * w;
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    a + ab * v + ac * w
}

/// The grid every operand is sampled on: node `(ix, iy, iz)` sits at `origin + (ix, iy, iz) * h`.
#[derive(Clone, Copy)]
struct Grid {
    origin: Vec3,
    h: f64,
    nx: usize,
    ny: usize,
    nz: usize,
}

impl Grid {
    #[inline]
    fn node(&self, x: usize, y: usize, z: usize) -> Vec3 {
        Vec3::new(
            self.origin.x + x as f64 * self.h,
            self.origin.y + y as f64 * self.h,
            self.origin.z + z as f64 * self.h,
        )
    }
    #[inline]
    fn idx(&self, x: usize, y: usize, z: usize) -> usize {
        (z * self.ny + y) * self.nx + x
    }
}

/// X-scanline crossings of one operand, rasterized with the remesher's exact jittered rays
/// (`project_tri_scanlines`) over the rows its bounding box covers. A node is inside when the
/// winding number of the crossings at or before it is non-zero — the remesher's fill rule.
struct Rows {
    y0: usize,
    z0: usize,
    ny: usize,
    nz: usize,
    /// CSR row offsets into `hits`.
    off: Vec<u32>,
    /// `(x of the crossing, winding after it)`, sorted by `x` within each row.
    hits: Vec<(f64, i32)>,
}

impl Rows {
    fn build(shape: &Shape, g: &Grid) -> Self {
        let inv_h = 1.0 / g.h;
        let lo = |v: f64, o: f64, n: usize| (((v - o) * inv_h).floor().max(0.0) as usize).min(n - 1);
        let hi = |v: f64, o: f64, n: usize| (((v - o) * inv_h).ceil().max(0.0) as usize).min(n - 1);
        let y0 = lo(shape.aabb.min.y, g.origin.y, g.ny);
        let y1 = hi(shape.aabb.max.y, g.origin.y, g.ny);
        let z0 = lo(shape.aabb.min.z, g.origin.z, g.nz);
        let z1 = hi(shape.aabb.max.z, g.origin.z, g.nz);
        let (rny, rnz) = (y1 - y0 + 1, z1 - z0 + 1);
        let eps_y = 1.137e-7 * g.h;
        let eps_z = 2.713e-7 * g.h;
        let mut raw: Vec<(u32, f64, i32)> = Vec::new();
        for t in &shape.tris {
            let [v0, v1, v2] = *t;
            project_tri_scanlines(
                v0.x, v0.y, v0.z, v1.x, v1.y, v1.z, v2.x, v2.y, v2.z,
                g.origin.y, g.origin.z, g.ny, g.nz, eps_y, eps_z, g.h, inv_h,
                |iy, iz, x_hit, delta| {
                    if iy >= y0 && iy <= y1 && iz >= z0 && iz <= z1 {
                        raw.push((((iz - z0) * rny + (iy - y0)) as u32, x_hit, delta));
                    }
                },
            );
        }
        let n_rows = rny * rnz;
        let mut off = vec![0u32; n_rows + 1];
        for &(r, _, _) in &raw {
            off[r as usize + 1] += 1;
        }
        for i in 0..n_rows {
            off[i + 1] += off[i];
        }
        let mut fill = off.clone();
        let mut hits = vec![(0.0f64, 0i32); raw.len()];
        for &(r, x, d) in &raw {
            let slot = &mut fill[r as usize];
            hits[*slot as usize] = (x, d);
            *slot += 1;
        }
        for r in 0..n_rows {
            let row = &mut hits[off[r] as usize..off[r + 1] as usize];
            row.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            let mut w = 0i32;
            for hit in row.iter_mut() {
                w += hit.1;
                hit.1 = w;
            }
        }
        Self { y0, z0, ny: rny, nz: rnz, off, hits }
    }

    #[inline]
    fn inside(&self, g: &Grid, x: usize, y: usize, z: usize) -> bool {
        if y < self.y0 || z < self.z0 || y - self.y0 >= self.ny || z - self.z0 >= self.nz {
            return false;
        }
        let r = (z - self.z0) * self.ny + (y - self.y0);
        let row = &self.hits[self.off[r] as usize..self.off[r + 1] as usize];
        if row.len() < 2 {
            return false;
        }
        let inv_h = 1.0 / g.h;
        let xf = x as f64;
        let k = row.partition_point(|hit| (hit.0 - g.origin.x) * inv_h <= xf);
        k > 0 && k < row.len() && row[k - 1].1 != 0
    }
}

// ---------------------------------------------------------------------------------------------
// Deterministic parallel map (scoped threads on native, sequential on wasm32)
// ---------------------------------------------------------------------------------------------

/// `(0..n).map(f).collect()`, computed on several threads in fixed-size chunks; the output order
/// (and every value) is independent of the thread count.
fn par_map<T: Send, F: Fn(usize) -> T + Sync>(n: usize, f: F) -> Vec<T> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        const CHUNK: usize = 16;
        let threads = std::thread::available_parallelism().map_or(1, |t| t.get()).min(32);
        if threads > 1 && n >= 2 * CHUNK {
            let n_chunks = n.div_ceil(CHUNK);
            let next = std::sync::atomic::AtomicUsize::new(0);
            let mut parts: Vec<(usize, Vec<T>)> = std::thread::scope(|s| {
                let handles: Vec<_> = (0..threads.min(n_chunks))
                    .map(|_| {
                        s.spawn(|| {
                            let mut local: Vec<(usize, Vec<T>)> = Vec::new();
                            loop {
                                let c = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                if c >= n_chunks {
                                    break;
                                }
                                let end = ((c + 1) * CHUNK).min(n);
                                local.push((c, (c * CHUNK..end).map(&f).collect()));
                            }
                            local
                        })
                    })
                    .collect();
                handles
                    .into_iter()
                    .flat_map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
                    .collect()
            });
            parts.sort_unstable_by_key(|p| p.0);
            return parts.into_iter().flat_map(|p| p.1).collect();
        }
    }
    (0..n).map(f).collect()
}

// ---------------------------------------------------------------------------------------------
// Bricks
// ---------------------------------------------------------------------------------------------

/// Per-operand state of one brick: the operand is far (constant `±B` with this sign) or near
/// (exact distance at every node).
#[derive(Clone, Copy, PartialEq, Eq)]
enum OpState {
    FarOut,
    FarIn,
    Near,
}

struct Bricks {
    nbx: usize,
    nby: usize,
    nbz: usize,
}

impl Bricks {
    fn new(g: &Grid) -> Self {
        Self { nbx: g.nx.div_ceil(BRICK), nby: g.ny.div_ceil(BRICK), nbz: g.nz.div_ceil(BRICK) }
    }
    fn count(&self) -> usize {
        self.nbx * self.nby * self.nbz
    }
    #[inline]
    fn coords(&self, b: usize) -> (usize, usize, usize) {
        (b % self.nbx, (b / self.nbx) % self.nby, b / (self.nbx * self.nby))
    }
    /// Node ranges `[lo, hi)` of brick `b` on each axis.
    #[inline]
    fn range(&self, g: &Grid, b: usize) -> [(usize, usize); 3] {
        let (bx, by, bz) = self.coords(b);
        [
            (bx * BRICK, (bx * BRICK + BRICK).min(g.nx)),
            (by * BRICK, (by * BRICK + BRICK).min(g.ny)),
            (bz * BRICK, (bz * BRICK + BRICK).min(g.nz)),
        ]
    }
}

struct Ctx<'a> {
    shapes: &'a [Shape],
    ops: &'a [(BoolOp, f64)],
    rows: Vec<Rows>,
    grid: Grid,
    band: f64,
}

impl Ctx<'_> {
    /// Classifies brick `b`: `None` when it is certified free of the surface (with its sign:
    /// `Some(true)` inside), else the per-operand states for node evaluation.
    fn classify(&self, bricks: &Bricks, b: usize) -> Result<Vec<OpState>, bool> {
        let g = &self.grid;
        let r = bricks.range(g, b);
        // Brick centre on a grid node (so the parity lookup applies) and the farthest node from it.
        let c = [(r[0].0 + r[0].1 - 1) / 2, (r[1].0 + r[1].1 - 1) / 2, (r[2].0 + r[2].1 - 1) / 2];
        let ext = |k: usize| (c[k] - r[k].0).max(r[k].1 - 1 - c[k]) as f64;
        let rho = g.h * (ext(0) * ext(0) + ext(1) * ext(1) + ext(2) * ext(2)).sqrt();
        let pc = g.node(c[0], c[1], c[2]);
        let band = self.band;
        let mut states = Vec::with_capacity(self.shapes.len());
        let mut lo = 0.0;
        let mut hi = 0.0;
        for (i, shape) in self.shapes.iter().enumerate() {
            let (state, dlo, dhi) = if point_aabb_dist_sq(pc, &shape.aabb) >= (band + rho) * (band + rho) {
                (OpState::FarOut, band, band)
            } else {
                match shape.dist_below(pc, band + rho) {
                    None => {
                        if self.rows[i].inside(g, c[0], c[1], c[2]) {
                            (OpState::FarIn, -band, -band)
                        } else {
                            (OpState::FarOut, band, band)
                        }
                    }
                    Some(d) => {
                        let lb = (d - rho).max(0.0).min(band);
                        let ub = (d + rho).min(band);
                        let state = OpState::Near;
                        if d > rho {
                            if self.rows[i].inside(g, c[0], c[1], c[2]) {
                                (state, -ub, -lb)
                            } else {
                                (state, lb, ub)
                            }
                        } else {
                            (state, -ub, ub)
                        }
                    }
                }
            };
            states.push(state);
            if i == 0 {
                lo = dlo;
                hi = dhi;
            } else {
                let (op, k) = self.ops[i - 1];
                match op {
                    BoolOp::Union => {
                        lo = smin(lo, dlo, k);
                        hi = smin(hi, dhi, k);
                    }
                    BoolOp::Difference => {
                        let (nlo, nhi) = (smax(lo, -dhi, k), smax(hi, -dlo, k));
                        lo = nlo;
                        hi = nhi;
                    }
                    BoolOp::Intersect => {
                        lo = smax(lo, dlo, k);
                        hi = smax(hi, dhi, k);
                    }
                }
            }
        }
        let m = 2.0 * g.h;
        if lo > m {
            Err(false)
        } else if hi < -m {
            Err(true)
        } else {
            Ok(states)
        }
    }

    /// Exact field values at the nodes of brick `b` (x fastest, then y, then z, `BRICK` per axis;
    /// nodes past the grid edge are left at `+band`).
    fn evaluate(&self, bricks: &Bricks, b: usize, states: &[OpState]) -> Vec<f32> {
        let g = &self.grid;
        let r = bricks.range(g, b);
        let band = self.band;
        let mut out = vec![band as f32; BRICK_NODES];
        // Per operand: previous exact sample (warm start of the bounded query: d is 1-Lipschitz).
        let mut prev: Vec<Option<(Vec3, f64)>> = vec![None; self.shapes.len()];
        let mut vals = vec![0.0f64; self.shapes.len()];
        for z in r[2].0..r[2].1 {
            for y in r[1].0..r[1].1 {
                for x in r[0].0..r[0].1 {
                    let p = g.node(x, y, z);
                    for (i, shape) in self.shapes.iter().enumerate() {
                        vals[i] = match states[i] {
                            OpState::FarOut => band,
                            OpState::FarIn => -band,
                            OpState::Near => {
                                let mut d = None;
                                if let Some((pp, dp)) = prev[i] {
                                    let lim = (dp + (p - pp).len()) * (1.0 + 1e-9) + 1e-12 * (1.0 + band);
                                    if lim < band {
                                        d = shape.dist_below(p, lim);
                                    }
                                }
                                if d.is_none() {
                                    d = shape.dist_below(p, band);
                                }
                                let d = d.unwrap_or(band);
                                prev[i] = Some((p, d));
                                if self.rows[i].inside(g, x, y, z) {
                                    -d
                                } else {
                                    d
                                }
                            }
                        };
                    }
                    let mut f = vals[0];
                    for (j, &(op, k)) in self.ops.iter().enumerate() {
                        f = combine(op, f, vals[j + 1], k);
                    }
                    let li = ((z - r[2].0) * BRICK + (y - r[1].0)) * BRICK + (x - r[0].0);
                    out[li] = f as f32;
                }
            }
        }
        out
    }
}

/// Sparse field: active bricks hold node values, the others only their certified sign.
struct Field {
    bricks: Bricks,
    /// Per brick: index into `values` (in bricks), or `SLOT_INSIDE` / `SLOT_OUTSIDE`.
    slot: Vec<u32>,
    values: Vec<f32>,
    /// Magnitude reported for nodes of inactive bricks (`|F| > 2h` is certified there).
    far: f64,
}

impl Field {
    #[inline]
    fn raw(&self, x: usize, y: usize, z: usize) -> f64 {
        let b = ((z / BRICK) * self.bricks.nby + y / BRICK) * self.bricks.nbx + x / BRICK;
        match self.slot[b] {
            SLOT_OUTSIDE => self.far,
            SLOT_INSIDE => -self.far,
            s => {
                let li = ((z % BRICK) * BRICK + (y % BRICK)) * BRICK + (x % BRICK);
                f64::from(self.values[s as usize * BRICK_NODES + li])
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------------------------

/// Smooth boolean: starts from `base` and folds every operand left to right with its own blend
/// radius. `voxel <= 0` picks one automatically. The output is watertight and 2-manifold, carries
/// the base mesh's first material, and its faces are tagged `blend` with `op_id`.
pub fn smooth_boolean(
    base: &PolyMesh,
    operands: &[BlendOperand<'_>],
    voxel: f64,
    op_id: u32,
) -> Result<(PolyMesh, BlendReport), String> {
    if base.faces.is_empty() || base.verts.is_empty() {
        return Err("smooth boolean: the base part is empty".into());
    }
    check_solid(base, "the base part")?;
    let mut meshes: Vec<&PolyMesh> = vec![base];
    let mut ops: Vec<(BoolOp, f64)> = Vec::new();
    for (i, &(op, mesh, k)) in operands.iter().enumerate() {
        if !k.is_finite() || k < 0.0 {
            return Err(format!("smooth boolean: blend radius of operand {} must be >= 0 (got {k})", i + 1));
        }
        if mesh.faces.is_empty() {
            if op == BoolOp::Intersect {
                return Err("smooth boolean: intersect with an empty part leaves nothing".into());
            }
            continue;
        }
        check_solid(mesh, &format!("operand {}", i + 1))?;
        meshes.push(mesh);
        ops.push((op, k));
    }

    let shapes: Vec<Shape> = meshes.iter().map(|m| Shape::new(m)).collect();
    let mut bb = Aabb::empty();
    for s in &shapes {
        bb.include(s.aabb.min);
        bb.include(s.aabb.max);
    }
    let diag = bb.size().len().max(1e-9);
    let k_max = ops.iter().map(|o| o.1).fold(0.0f64, f64::max);
    let k_min_pos = ops.iter().map(|o| o.1).filter(|&k| k > 0.0).fold(f64::INFINITY, f64::min);

    let mut report = BlendReport::default();
    let auto = diag * AUTO_VOXEL_MAX_DIAG_FRACTION;
    let requested = if voxel.is_finite() && voxel > 0.0 {
        voxel
    } else if k_min_pos.is_finite() {
        (k_min_pos / AUTO_VOXEL_PER_BLEND).min(auto)
    } else {
        auto
    };
    report.requested_voxel = requested;
    let mut h = requested;
    if !(voxel.is_finite() && voxel > 0.0) {
        // Auto voxel: stay under the per-part face budget (faces grow like area / h^2).
        let area: f64 = shapes
            .iter()
            .flat_map(|s| s.tris.iter())
            .map(|t| 0.5 * (t[1] - t[0]).cross(t[2] - t[0]).len())
            .sum();
        let h_faces = (FACES_PER_AREA_CELL * area / AUTO_MAX_FACES).sqrt();
        if h_faces > h {
            report.warnings.push(format!(
                "blend: auto voxel {} raised to {} to stay under ~{} faces; for finer joints blend the small parts on their own first (or pass voxel=)",
                fmt_len(h),
                fmt_len(h_faces),
                AUTO_MAX_FACES as usize
            ));
            h = h_faces;
            report.requested_voxel = h;
        }
    }

    // Size the grid; coarsen (never silently) until both budgets hold.
    let mut reasons: Vec<String> = Vec::new();
    let (ctx, bricks, classes) = loop {
        let pad = k_max + 3.0 * h;
        let origin = bb.min - Vec3::new(pad, pad, pad);
        let size = bb.size() + Vec3::new(2.0 * pad, 2.0 * pad, 2.0 * pad);
        let n_axis = |s: f64| (s / h).ceil() as usize + 2;
        let (nx, ny, nz) = (n_axis(size.x), n_axis(size.y), n_axis(size.z));
        let dense = (nx as f64) * (ny as f64) * (nz as f64);
        if dense > MAX_BLEND_GRID_NODES as f64 {
            // Fixed-factor steps (no libm cbrt) so native and WASM pick the same voxel.
            reasons.push(format!(
                "grid of {:.0}M nodes over the {}M node budget",
                dense / 1e6,
                MAX_BLEND_GRID_NODES / 1_000_000
            ));
            report.coarsened = true;
            h *= 1.25;
            continue;
        }
        let grid = Grid { origin, h, nx, ny, nz };
        let band = 1.25 * k_max + 3.0 * h;
        let rows: Vec<Rows> = par_map(shapes.len(), |i| Rows::build(&shapes[i], &grid));
        let ctx = Ctx { shapes: &shapes, ops: &ops, rows, grid, band };
        let bricks = Bricks::new(&grid);
        let classes: Vec<Result<Vec<OpState>, bool>> = par_map(bricks.count(), |b| ctx.classify(&bricks, b));
        let active = classes.iter().filter(|c| c.is_ok()).count();
        let samples = active * BRICK_NODES;
        if samples > MAX_BLEND_SAMPLES {
            // Active bricks follow the surface: samples scale like 1 / h^2.
            let nh = h * (samples as f64 / MAX_BLEND_SAMPLES as f64).sqrt() * 1.05;
            reasons.push(format!(
                "{:.1}M field samples over the {}M sample budget",
                samples as f64 / 1e6,
                MAX_BLEND_SAMPLES / 1_000_000
            ));
            report.coarsened = true;
            h = nh;
            continue;
        }
        break (ctx, bricks, classes);
    };
    let g = ctx.grid;
    report.voxel = h;
    if report.coarsened {
        reasons.dedup();
        report.warnings.push(format!(
            "blend: voxel {} coarsened to {} ({})",
            fmt_len(requested),
            fmt_len(h),
            reasons.join("; ")
        ));
    }
    report.grid_nodes = g.nx * g.ny * g.nz;
    for (i, &(_, k)) in ops.iter().enumerate() {
        if k > 0.0 && k < 2.0 * h {
            report.warnings.push(format!(
                "blend: radius {} of operand {} is under 2 voxels ({}), so the joint stays nearly sharp; pass a smaller voxel",
                fmt_len(k),
                i + 1,
                fmt_len(h)
            ));
        }
    }

    // Evaluate the active bricks.
    let mut slot = vec![SLOT_OUTSIDE; bricks.count()];
    let mut active: Vec<usize> = Vec::new();
    for (b, c) in classes.iter().enumerate() {
        match c {
            Ok(_) => {
                slot[b] = active.len() as u32;
                active.push(b);
            }
            Err(true) => slot[b] = SLOT_INSIDE,
            Err(false) => {}
        }
    }
    let chunks: Vec<Vec<f32>> = par_map(active.len(), |a| {
        let b = active[a];
        match &classes[b] {
            Ok(states) => ctx.evaluate(&bricks, b, states),
            Err(_) => Vec::new(),
        }
    });
    report.samples = active.len() * BRICK_NODES;
    let mut values = Vec::with_capacity(active.len() * BRICK_NODES);
    for c in chunks {
        values.extend_from_slice(&c);
    }
    drop(classes);
    let field = Field { bricks, slot, values, far: 4.0 * h };

    // Occupancy (field < 0), one bit per node; the outer layer stays outside.
    let mut occ = BitOcc::new(g.nx, g.ny, g.nz);
    for b in 0..field.bricks.count() {
        let s = field.slot[b];
        if s == SLOT_OUTSIDE {
            continue;
        }
        let r = field.bricks.range(&g, b);
        for z in r[2].0..r[2].1 {
            for y in r[1].0..r[1].1 {
                for x in r[0].0..r[0].1 {
                    if x == 0 || y == 0 || z == 0 || x + 1 == g.nx || y + 1 == g.ny || z + 1 == g.nz {
                        continue;
                    }
                    if s == SLOT_INSIDE || field.raw(x, y, z) < 0.0 {
                        occ.set_inside(g.idx(x, y, z));
                    }
                }
            }
        }
    }

    // Surface cells: a cell holding a sign change has only active-brick corners (|F| <= sqrt(3) h
    // there while inactive nodes have |F| > 2h), so scanning cells anchored in active bricks finds
    // them all.
    let mut cells: Vec<u64> = Vec::new();
    for &b in &active {
        let r = field.bricks.range(&g, b);
        for z in r[2].0..r[2].1.min(g.nz - 1) {
            for y in r[1].0..r[1].1.min(g.ny - 1) {
                for x in r[0].0..r[0].1.min(g.nx - 1) {
                    let m = cell_mask(&occ, x, y, z);
                    if m != 0 && m != 255 {
                        cells.push(g.idx(x, y, z) as u64);
                    }
                }
            }
        }
    }
    let cells = repair_manifold_sparse(&mut occ, cells);
    if cells.is_empty() {
        return Err("smooth boolean: the result is empty (the operands leave no solid)".into());
    }

    // One vertex per surface cell.
    let flip_val = 0.1 * h;
    let node_val = |i: usize, x: usize, y: usize, z: usize| -> f64 {
        let f = field.raw(x, y, z);
        let inside = occ.get(i);
        if inside && f >= 0.0 {
            -flip_val
        } else if !inside && f < 0.0 {
            flip_val
        } else {
            f
        }
    };
    let verts: Vec<Vec3> = par_map(cells.len(), |ci| {
        let (x, y, z) = unkey(cells[ci], g.nx, g.ny);
        let corners = cell_corners(g.nx, g.ny, x, y, z);
        let mut v = [0.0f64; 8];
        for (k, &i) in corners.iter().enumerate() {
            v[k] = node_val(i, x + (k & 1), y + ((k >> 1) & 1), z + ((k >> 2) & 1));
        }
        place_vertex(&v, g.node(x, y, z), h)
    });

    let mut out = PolyMesh::new();
    out.materials = base.materials.clone();
    out.smooth_angle_deg = base.smooth_angle_deg;
    out.weighted_normals = base.weighted_normals;
    out.verts = verts;
    let mat_id = base.faces[0].mat_id;
    let vert_of = |x: usize, y: usize, z: usize| -> u32 {
        let key = g.idx(x, y, z) as u64;
        cells.binary_search(&key).map_or(u32::MAX, |i| i as u32)
    };
    for &key in &cells {
        let (x, y, z) = unkey(key, g.nx, g.ny);
        if x == 0 || y == 0 || z == 0 || x + 1 >= g.nx || y + 1 >= g.ny || z + 1 >= g.nz {
            continue;
        }
        emit_node_quads(&occ, x, y, z, vert_of, |q| {
            let fi = out.add_face(q, op_id, Some("blend"));
            out.faces[fi].mat_id = mat_id;
        });
    }
    if out.faces.is_empty() {
        return Err("smooth boolean: the result is empty (the operands leave no solid)".into());
    }
    out.ensure_outward_winding();
    Ok((out, report))
}

/// Cell vertex: mean of the edge zero-crossings of the corner values, then two Newton steps
/// onto the zero level of the cell's trilinear interpolant, kept inside the cell.
fn place_vertex(v: &[f64; 8], p0: Vec3, h: f64) -> Vec3 {
    let mut sum = [0.0f64; 3];
    let mut cnt = 0usize;
    for &(a, b) in &CUBE_EDGES {
        let (fa, fb) = (v[a], v[b]);
        if (fa < 0.0) != (fb < 0.0) {
            let t = (fa / (fa - fb)).clamp(0.0, 1.0);
            for (ax, s) in sum.iter_mut().enumerate() {
                let ca = ((a >> ax) & 1) as f64;
                let cb = ((b >> ax) & 1) as f64;
                *s += ca + (cb - ca) * t;
            }
            cnt += 1;
        }
    }
    let mut u = if cnt > 0 {
        [sum[0] / cnt as f64, sum[1] / cnt as f64, sum[2] / cnt as f64]
    } else {
        [0.5; 3]
    };
    // Keep a small margin inside the cell so neighbouring vertices never coincide.
    const MARGIN: f64 = 0.02;
    for _ in 0..2 {
        let (f, gr) = trilinear(v, u);
        let g2 = gr[0] * gr[0] + gr[1] * gr[1] + gr[2] * gr[2];
        if g2 <= 1e-30 {
            break;
        }
        let s = f / g2;
        for ax in 0..3 {
            u[ax] = (u[ax] - s * gr[ax]).clamp(MARGIN, 1.0 - MARGIN);
        }
    }
    p0 + Vec3::new(u[0] * h, u[1] * h, u[2] * h)
}

/// Trilinear value and gradient (per unit of local cell coordinate) at `u` in `[0, 1]^3`.
#[inline]
fn trilinear(v: &[f64; 8], u: [f64; 3]) -> (f64, [f64; 3]) {
    let mut f = 0.0;
    let mut g = [0.0f64; 3];
    for (k, &vk) in v.iter().enumerate() {
        let bits = [k & 1, (k >> 1) & 1, (k >> 2) & 1];
        let w: [f64; 3] = std::array::from_fn(|ax| if bits[ax] == 1 { u[ax] } else { 1.0 - u[ax] });
        let dw: [f64; 3] = std::array::from_fn(|ax| if bits[ax] == 1 { 1.0 } else { -1.0 });
        f += vk * w[0] * w[1] * w[2];
        g[0] += vk * dw[0] * w[1] * w[2];
        g[1] += vk * w[0] * dw[1] * w[2];
        g[2] += vk * w[0] * w[1] * dw[2];
    }
    (f, g)
}

/// Watertight, manifold, and no overlapping shells (whose internal faces would read as surface).
fn check_solid(mesh: &PolyMesh, what: &str) -> Result<(), String> {
    let inv = MeshInvariants::compute(mesh);
    if !inv.watertight {
        return Err(format!(
            "smooth boolean: {what} is not a closed solid (boundary edges {}, non-manifold edges {}); \
             run remesh() on it first",
            inv.boundary_edges, inv.non_manifold_edges
        ));
    }
    if inv.components > 1 && check_overlapping_components(mesh) == OverlapCheck::Overlap {
        return Err(format!(
            "smooth boolean: {what} has overlapping shells (its internal faces would become surface); \
             union them or run remesh() on it first"
        ));
    }
    Ok(())
}

fn fmt_len(v: f64) -> String {
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-" {
        "0".into()
    } else {
        s.to_string()
    }
}
