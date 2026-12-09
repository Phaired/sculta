//! Edge insertion along straight lines: a triangle mesh gets an unbroken chain of edges on
//! each given segment, so a later deformation can bend it into a sharp crease there instead
//! of a sawtooth across the grid.
//!
//! The cut works on one flat layer at a time (the faces lying in the plane z = `layer_z`),
//! in xy. Per segment: its end points become vertices, the vertices closer than `tol` to the
//! line are slid onto it (unless that would fold or flatten a triangle), then every edge
//! whose ends lie strictly on both sides is split, the split shared by the two triangles of
//! the edge. Every new point is thus at least `tol` from the corners of its edge: no sliver.

use std::collections::{HashMap, HashSet};

use crate::math::Vec3;
use crate::mesh::{Face, PolyMesh};

/// Inserts edges along each xy segment on the faces of the layer z = `layer_z` (faces whose
/// three corners are within 1e-9 of it; other faces are left alone and their vertices never
/// move). Triangles only; a face with more corners is kept as is. Segments are processed in
/// order: a vertex already on an earlier segment's line does not move again.
pub fn insert_segments_xy(m: &mut PolyMesh, segs: &[[(f64, f64); 2]], layer_z: f64, tol: f64) {
    let mut locked: HashSet<usize> = HashSet::new();
    for &[a, b] in segs {
        insert_one(m, a, b, layer_z, tol, &mut locked);
    }
}

fn on_layer(m: &PolyMesh, f: &Face, z: f64) -> bool {
    f.verts.len() == 3 && f.verts.iter().all(|&v| (m.verts[v].z - z).abs() < 1e-9)
}

/// Twice the signed xy area of a triangle.
fn area2(p: Vec3, q: Vec3, r: Vec3) -> f64 {
    (q.x - p.x) * (r.y - p.y) - (q.y - p.y) * (r.x - p.x)
}

fn new_face(src: &Face, verts: [usize; 3]) -> Face {
    let mut f = src.clone();
    f.verts = verts.iter().copied().collect();
    f.uvs.clear();
    f.colors.clear();
    f
}

/// Slides vertex `v` to `p` (xy) if every layer triangle around it keeps its orientation and
/// at least a tenth of its area; returns whether it moved.
fn try_move(m: &mut PolyMesh, around: &[usize], v: usize, p: (f64, f64)) -> bool {
    let old = m.verts[v];
    let new = Vec3::new(p.0, p.1, old.z);
    for &fi in around {
        let f = &m.faces[fi].verts;
        let pt = |k: usize| if f[k] == v { new } else { m.verts[f[k]] };
        let pt0 = |k: usize| m.verts[f[k]];
        let (a0, a1) = (area2(pt0(0), pt0(1), pt0(2)), area2(pt(0), pt(1), pt(2)));
        if a0 == 0.0 || a1 / a0 < 0.1 {
            return false;
        }
    }
    m.verts[v] = new;
    true
}

/// Layer faces, vertices that must not move (they touch a face off the layer), and the layer
/// faces around each vertex.
type Neigh = (Vec<bool>, HashSet<usize>, HashMap<usize, Vec<usize>>);

fn neighbourhood(m: &PolyMesh, z: f64) -> Neigh {
    let layer: Vec<bool> = m.faces.iter().map(|f| on_layer(m, f, z)).collect();
    let mut fixed: HashSet<usize> = HashSet::new();
    let mut around: HashMap<usize, Vec<usize>> = HashMap::new();
    for (fi, f) in m.faces.iter().enumerate() {
        for &v in &f.verts {
            if layer[fi] {
                around.entry(v).or_default().push(fi);
            } else {
                fixed.insert(v);
            }
        }
    }
    (layer, fixed, around)
}

#[expect(
    clippy::needless_range_loop,
    reason = "the face loops index both the faces and the layer flags computed before the cut"
)]
fn insert_one(
    m: &mut PolyMesh,
    a: (f64, f64),
    b: (f64, f64),
    z: f64,
    tol: f64,
    locked: &mut HashSet<usize>,
) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1e-12 {
        return;
    }
    let (ux, uy) = (dx / len, dy / len);
    // signed distance to the line and position along the segment (0 at a, 1 at b)
    let dist = |p: Vec3| (p.x - a.0) * -uy + (p.y - a.1) * ux;
    let along = |p: Vec3| ((p.x - a.0) * ux + (p.y - a.1) * uy) / len;

    // 1. end points become vertices: the nearest free vertex within tol slides onto it, else
    //    the triangle containing it is split in three
    for e in [a, b] {
        let (layer, fixed, around) = neighbourhood(m, z);
        let near = around
            .keys()
            .copied()
            .map(|v| (v, (m.verts[v].x - e.0).hypot(m.verts[v].y - e.1)))
            .min_by(|x, y| x.1.total_cmp(&y.1));
        if let Some((v, d)) = near {
            if d < 1e-12 {
                locked.insert(v);
                continue;
            }
            if d < tol
                && !fixed.contains(&v)
                && !locked.contains(&v)
                && try_move(m, &around[&v], v, e)
            {
                locked.insert(v);
                continue;
            }
        }
        let p = Vec3::new(e.0, e.1, z);
        let Some(fi) = (0..m.faces.len()).find(|&fi| {
            if !layer[fi] {
                return false;
            }
            let f = &m.faces[fi].verts;
            let (p0, p1, p2) = (m.verts[f[0]], m.verts[f[1]], m.verts[f[2]]);
            let s = area2(p0, p1, p2).signum();
            area2(p0, p1, p) * s >= 0.0
                && area2(p1, p2, p) * s >= 0.0
                && area2(p2, p0, p) * s >= 0.0
        }) else {
            continue;
        };
        let nv = m.verts.len();
        m.verts.push(p);
        let src = m.faces[fi].clone();
        let f = [src.verts[0], src.verts[1], src.verts[2]];
        m.faces[fi] = new_face(&src, [f[0], f[1], nv]);
        m.faces.push(new_face(&src, [f[1], f[2], nv]));
        m.faces.push(new_face(&src, [f[2], f[0], nv]));
        locked.insert(nv);
    }
    let (layer, fixed, around) = neighbourhood(m, z);

    // 2. vertices within tol of the line (and within the span) slide onto it
    let eps_t = tol / len;
    let mut on_line: HashSet<usize> = HashSet::new();
    let mut cand: Vec<usize> = around.keys().copied().collect();
    cand.sort_unstable();
    for v in cand {
        let p = m.verts[v];
        let (d, t) = (dist(p), along(p));
        if !(-eps_t..=1.0 + eps_t).contains(&t) {
            continue;
        }
        if d.abs() < 1e-12 {
            on_line.insert(v);
            continue;
        }
        if d.abs() < tol && !fixed.contains(&v) && !locked.contains(&v) {
            let q = (p.x + d * uy, p.y - d * ux);
            if try_move(m, &around[&v], v, q) {
                on_line.insert(v);
            }
        }
    }
    // a vertex that stayed close to the line counts as on it for the split (no edge is split
    // a hair from its end)
    let side = |m: &PolyMesh, v: usize| -> f64 {
        let d = dist(m.verts[v]);
        if on_line.contains(&v) || d.abs() < 1e-3 * tol {
            0.0
        } else {
            d
        }
    };

    // 3. split every layer edge whose ends lie strictly on both sides, within the span
    let mut split: HashMap<(usize, usize), usize> = HashMap::new();
    let nf = m.faces.len();
    for fi in 0..nf {
        if !layer[fi] {
            continue;
        }
        let f = [
            m.faces[fi].verts[0],
            m.faces[fi].verts[1],
            m.faces[fi].verts[2],
        ];
        for k in 0..3 {
            let (u, v) = (f[k], f[(k + 1) % 3]);
            let key = (u.min(v), u.max(v));
            if split.contains_key(&key) {
                continue;
            }
            let (du, dv) = (side(m, u), side(m, v));
            if du * dv >= 0.0 {
                continue;
            }
            let s = du / (du - dv);
            let p = m.verts[u] + (m.verts[v] - m.verts[u]) * s;
            if !(0.0..=1.0).contains(&along(p)) {
                continue;
            }
            let nv = m.verts.len();
            m.verts.push(Vec3::new(p.x, p.y, z));
            locked.insert(nv);
            split.insert(key, nv);
        }
    }
    for &v in &on_line {
        locked.insert(v);
    }
    if split.is_empty() {
        return;
    }
    let mut out: Vec<Face> = Vec::with_capacity(nf + 2 * split.len());
    for fi in 0..nf {
        let src = &m.faces[fi];
        if !layer[fi] {
            out.push(src.clone());
            continue;
        }
        let f = [src.verts[0], src.verts[1], src.verts[2]];
        // polygon with the split points in order, and where they sit in it
        let mut poly: Vec<usize> = vec![];
        let mut pts: Vec<usize> = vec![];
        for k in 0..3 {
            poly.push(f[k]);
            let (u, v) = (f[k], f[(k + 1) % 3]);
            if let Some(&p) = split.get(&(u.min(v), u.max(v))) {
                pts.push(poly.len());
                poly.push(p);
            }
        }
        let n = poly.len();
        let q = |i: usize| poly[i % n];
        match pts.len() {
            0 => out.push(src.clone()),
            1 => {
                // the line enters by one edge and leaves by the opposite corner (or stops):
                // u p v w round the polygon, cut along p-w
                let i = pts[0];
                out.push(new_face(src, [q(i + 3), q(i), q(i + 2)]));
                out.push(new_face(src, [q(i), q(i + 1), q(i + 2)]));
            }
            _ => {
                // two points: the corner between them is cut off, the quad left is split by its
                // shorter diagonal
                let (i, j) = (pts[0], pts[1]);
                // the isolated corner is the one polygon vertex strictly between the points
                // going from j round to i (or from i to j)
                let (p1, p2) = if (j + n - i) % n == 2 { (i, j) } else { (j, i) };
                // p1, iso, p2 consecutive
                let iso = q(p1 + 1);
                out.push(new_face(src, [q(p1), iso, q(p2)]));
                // remaining quad: p2, x, y, p1
                let (x, y) = (q(p2 + 1), q(p2 + 2));
                let d1 = (m.verts[q(p2)] - m.verts[y]).len();
                let d2 = (m.verts[x] - m.verts[q(p1)]).len();
                if d1 <= d2 {
                    out.push(new_face(src, [q(p2), x, y]));
                    out.push(new_face(src, [q(p2), y, q(p1)]));
                } else {
                    out.push(new_face(src, [q(p2), x, q(p1)]));
                    out.push(new_face(src, [x, y, q(p1)]));
                }
            }
        }
    }
    m.faces = out;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::invariants::MeshInvariants;

    #[test]
    fn edges_follow_the_segments_without_slivers() {
        let base = crate::primitives::make_box(1.0, 1.0, 0.2, 1);
        let mut m = crate::deform::subdivide_to_length_capped(&base, 0.05, 8, 100_000, 1);
        let segs = [[(-0.3, -0.27), (0.11, 0.33)], [(0.11, 0.33), (0.38, -0.2)]];
        for z in [0.1, -0.1] {
            insert_segments_xy(&mut m, &segs, z, 0.0125);
        }
        assert!(MeshInvariants::compute(&m).is_valid_solid());
        for &[a, b] in &segs {
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let len = (dx * dx + dy * dy).sqrt();
            let dist = |p: Vec3| ((p.x - a.0) * -dy + (p.y - a.1) * dx) / len;
            let along = |p: Vec3| ((p.x - a.0) * dx + (p.y - a.1) * dy) / (len * len);
            for f in &m.faces {
                for k in 0..3 {
                    let (p, q) = (m.verts[f.verts[k]], m.verts[f.verts[(k + 1) % 3]]);
                    if (p.z - 0.1).abs() > 1e-9 || (q.z - 0.1).abs() > 1e-9 {
                        continue;
                    }
                    // no top edge crosses a segment within its span
                    let (dp, dq) = (dist(p), dist(q));
                    if dp * dq < 0.0 && dp.abs() > 1e-9 && dq.abs() > 1e-9 {
                        let x = p + (q - p) * (dp / (dp - dq));
                        let t = along(x);
                        assert!(!(1e-6..=1.0 - 1e-6).contains(&t), "edge crosses at t={t}");
                    }
                }
            }
        }
        // no sliver on the cut layer: every top triangle keeps a sane area
        let min = m
            .faces
            .iter()
            .filter(|f| f.verts.iter().all(|&v| (m.verts[v].z - 0.1).abs() < 1e-9))
            .map(|f| {
                area2(
                    m.verts[f.verts[0]],
                    m.verts[f.verts[1]],
                    m.verts[f.verts[2]],
                )
                .abs()
            })
            .fold(f64::MAX, f64::min);
        assert!(min > 0.05 * 0.05 * 0.02, "smallest top triangle {min}");
    }
}
