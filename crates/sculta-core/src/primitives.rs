//! Watertight, manifold, semantically tagged primitive & procedural generators.
//! All primitives follow Z-up right-handed coordinates with exact outward winding.

use crate::analytic::{AnalyticSurface, SurfaceRef, MIN_ANALYTIC_CURVED_SEGS};
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use smallvec::smallvec;
use std::f64::consts::PI;

/// Axis-aligned box centered at the origin with dimensions (sx, sy, sz).
pub fn make_box(sx: f64, sy: f64, sz: f64, op_id: u32) -> PolyMesh {
    if !sx.is_finite() || !sy.is_finite() || !sz.is_finite() || sx <= 1e-9 || sy <= 1e-9 || sz <= 1e-9 {
        return PolyMesh::new();
    }
    let hx = sx * 0.5;
    let hy = sy * 0.5;
    let hz = sz * 0.5;
    let mut m = PolyMesh::new();
    let v = [
        m.add_vert(Vec3::new(-hx, -hy, -hz)), // 0
        m.add_vert(Vec3::new(hx, -hy, -hz)),  // 1
        m.add_vert(Vec3::new(hx, hy, -hz)),   // 2
        m.add_vert(Vec3::new(-hx, hy, -hz)),  // 3
        m.add_vert(Vec3::new(-hx, -hy, hz)),  // 4
        m.add_vert(Vec3::new(hx, -hy, hz)),   // 5
        m.add_vert(Vec3::new(hx, hy, hz)),    // 6
        m.add_vert(Vec3::new(-hx, hy, hz)),   // 7
    ];
    let s_top = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, 0.0, hz), Vec3::Z));
    let s_bot = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, 0.0, -hz), -Vec3::Z));
    let s_front = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, -hy, 0.0), -Vec3::Y));
    let s_back = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, hy, 0.0), Vec3::Y));
    let s_left = m.add_surface(AnalyticSurface::plane(Vec3::new(-hx, 0.0, 0.0), -Vec3::X));
    let s_right = m.add_surface(AnalyticSurface::plane(Vec3::new(hx, 0.0, 0.0), Vec3::X));
    let f_top = m.add_face(smallvec![v[4], v[5], v[6], v[7]], op_id, Some("top"));
    let f_bot = m.add_face(smallvec![v[0], v[3], v[2], v[1]], op_id, Some("bottom"));
    let f_front = m.add_face(smallvec![v[0], v[1], v[5], v[4]], op_id, Some("front"));
    let f_back = m.add_face(smallvec![v[2], v[3], v[7], v[6]], op_id, Some("back"));
    let f_left = m.add_face(smallvec![v[3], v[0], v[4], v[7]], op_id, Some("left"));
    let f_right = m.add_face(smallvec![v[1], v[2], v[6], v[5]], op_id, Some("right"));
    m.faces[f_top].surface = Some(SurfaceRef::new(s_top, true));
    m.faces[f_bot].surface = Some(SurfaceRef::new(s_bot, true));
    m.faces[f_front].surface = Some(SurfaceRef::new(s_front, true));
    m.faces[f_back].surface = Some(SurfaceRef::new(s_back, true));
    m.faces[f_left].surface = Some(SurfaceRef::new(s_left, true));
    m.faces[f_right].surface = Some(SurfaceRef::new(s_right, true));
    m
}

/// Regular N-sided prism (or cylinder when segs is large) aligned with Z, centered at origin.
/// Vertices start at angle 0 (+X), so a 6-sided prism has X in [-r, r] and Y in [-0.866r, 0.866r].
pub fn make_cylinder(radius: f64, height: f64, segs: usize, op_id: u32) -> PolyMesh {
    make_cone(radius, radius, height, segs, op_id)
}

/// Cone or frustum aligned with Z, centered at origin (z in [-h/2, +h/2]).
pub fn make_cone(r_bot: f64, r_top: f64, height: f64, segs: usize, op_id: u32) -> PolyMesh {
    let segs = segs.clamp(3, 128);
    let hz = height * 0.5;
    let mut m = PolyMesh::new();

    if !height.is_finite()
        || height <= 1e-9
        || !r_bot.is_finite()
        || !r_top.is_finite()
        || r_bot < 0.0
        || r_top < 0.0
        || (r_top <= 1e-9 && r_bot <= 1e-9)
    {
        return m;
    }

    let tag_planar_face = |mesh: &mut PolyMesh, fi: usize| {
        let n = mesh.face_normal(fi);
        if n.len_sq() > 0.5 {
            let p0 = mesh.verts[mesh.faces[fi].verts[0]];
            let sid = mesh.add_surface(AnalyticSurface::plane(p0, n));
            mesh.faces[fi].surface = Some(SurfaceRef::new(sid, true));
        }
    };

    if r_top <= 1e-9 {
        let apex = m.add_vert(Vec3::new(0.0, 0.0, hz));
        let mut bot_ring = Vec::with_capacity(segs);
        for i in 0..segs {
            let a = 2.0 * PI * (i as f64) / (segs as f64);
            bot_ring.push(m.add_vert(Vec3::new(r_bot * a.cos(), r_bot * a.sin(), -hz)));
        }
        let side_surf = if segs >= MIN_ANALYTIC_CURVED_SEGS {
            let semi = (r_bot / height).atan();
            Some(SurfaceRef::new(
                m.add_surface(AnalyticSurface::cone(Vec3::new(0.0, 0.0, hz), -Vec3::Z, 0.0, semi)),
                true,
            ))
        } else {
            None
        };
        for i in 0..segs {
            let j = (i + 1) % segs;
            let fi = m.add_face(smallvec![bot_ring[i], bot_ring[j], apex], op_id, Some("side"));
            if let Some(sr) = side_surf {
                m.faces[fi].surface = Some(sr);
            } else {
                tag_planar_face(&mut m, fi);
            }
        }
        let bot_rev: smallvec::SmallVec<[usize; 4]> = bot_ring.iter().rev().copied().collect();
        let fb = m.add_face(bot_rev, op_id, Some("bottom"));
        let sb = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, 0.0, -hz), -Vec3::Z));
        m.faces[fb].surface = Some(SurfaceRef::new(sb, true));
        if m.faces.len() >= 64 {
            m.add_certificates(true, true);
        }
        return m;
    }

    if r_bot <= 1e-9 {
        let apex = m.add_vert(Vec3::new(0.0, 0.0, -hz));
        let mut top_ring = Vec::with_capacity(segs);
        for i in 0..segs {
            let a = 2.0 * PI * (i as f64) / (segs as f64);
            top_ring.push(m.add_vert(Vec3::new(r_top * a.cos(), r_top * a.sin(), hz)));
        }
        let side_surf = if segs >= MIN_ANALYTIC_CURVED_SEGS {
            let semi = (r_top / height).atan();
            Some(SurfaceRef::new(
                m.add_surface(AnalyticSurface::cone(Vec3::new(0.0, 0.0, -hz), Vec3::Z, 0.0, semi)),
                true,
            ))
        } else {
            None
        };
        for i in 0..segs {
            let j = (i + 1) % segs;
            let fi = m.add_face(smallvec![apex, top_ring[j], top_ring[i]], op_id, Some("side"));
            if let Some(sr) = side_surf {
                m.faces[fi].surface = Some(sr);
            } else {
                tag_planar_face(&mut m, fi);
            }
        }
        let top_f: smallvec::SmallVec<[usize; 4]> = top_ring.iter().copied().collect();
        let ft = m.add_face(top_f, op_id, Some("top"));
        let st = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, 0.0, hz), Vec3::Z));
        m.faces[ft].surface = Some(SurfaceRef::new(st, true));
        if m.faces.len() >= 64 {
            m.add_certificates(true, true);
        }
        return m;
    }

    let mut bot_ring = Vec::with_capacity(segs);
    let mut top_ring = Vec::with_capacity(segs);
    for i in 0..segs {
        let a = 2.0 * PI * (i as f64) / (segs as f64);
        let (s, c) = a.sin_cos();
        bot_ring.push(m.add_vert(Vec3::new(r_bot * c, r_bot * s, -hz)));
        top_ring.push(m.add_vert(Vec3::new(r_top * c, r_top * s, hz)));
    }
    let side_surf = if segs >= MIN_ANALYTIC_CURVED_SEGS {
        if (r_top - r_bot).abs() <= 1e-12 {
            Some(SurfaceRef::new(
                m.add_surface(AnalyticSurface::cylinder(Vec3::ZERO, Vec3::Z, r_bot)),
                true,
            ))
        } else if r_top > r_bot {
            let semi = ((r_top - r_bot) / height).atan();
            Some(SurfaceRef::new(
                m.add_surface(AnalyticSurface::cone(Vec3::new(0.0, 0.0, -hz), Vec3::Z, r_bot, semi)),
                true,
            ))
        } else {
            let semi = ((r_bot - r_top) / height).atan();
            Some(SurfaceRef::new(
                m.add_surface(AnalyticSurface::cone(Vec3::new(0.0, 0.0, hz), -Vec3::Z, r_top, semi)),
                true,
            ))
        }
    } else {
        None
    };
    for i in 0..segs {
        let j = (i + 1) % segs;
        let fi = m.add_face(
            smallvec![bot_ring[i], bot_ring[j], top_ring[j], top_ring[i]],
            op_id,
            Some("side"),
        );
        if let Some(sr) = side_surf {
            m.faces[fi].surface = Some(sr);
        } else {
            tag_planar_face(&mut m, fi);
        }
    }
    let bot_rev: smallvec::SmallVec<[usize; 4]> = bot_ring.iter().rev().copied().collect();
    let fb = m.add_face(bot_rev, op_id, Some("bottom"));
    let sb = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, 0.0, -hz), -Vec3::Z));
    m.faces[fb].surface = Some(SurfaceRef::new(sb, true));
    let top_f: smallvec::SmallVec<[usize; 4]> = top_ring.iter().copied().collect();
    let ft = m.add_face(top_f, op_id, Some("top"));
    let st = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, 0.0, hz), Vec3::Z));
    m.faces[ft].surface = Some(SurfaceRef::new(st, true));
    if m.faces.len() >= 64 {
        m.add_certificates(true, true);
    }
    m
}

/// UV sphere centered at origin.
pub fn make_sphere(radius: f64, u_segs: usize, v_segs: usize, op_id: u32) -> PolyMesh {
    if !radius.is_finite() || radius <= 1e-9 {
        return PolyMesh::new();
    }
    let u_segs = u_segs.clamp(4, 96);
    let v_segs = v_segs.clamp(3, 48);
    let mut m = PolyMesh::new();
    let south = m.add_vert(Vec3::new(0.0, 0.0, -radius));
    let north = m.add_vert(Vec3::new(0.0, 0.0, radius));
    let mut rings = Vec::with_capacity(v_segs - 1);
    for iv in 1..v_segs {
        let phi = -PI * 0.5 + PI * (iv as f64) / (v_segs as f64);
        let (sp, cp) = phi.sin_cos();
        let mut ring = Vec::with_capacity(u_segs);
        for iu in 0..u_segs {
            let th = 2.0 * PI * (iu as f64) / (u_segs as f64);
            let (st, ct) = th.sin_cos();
            ring.push(m.add_vert(Vec3::new(radius * cp * ct, radius * cp * st, radius * sp)));
        }
        rings.push(ring);
    }
    // South cap
    for iu in 0..u_segs {
        let j = (iu + 1) % u_segs;
        m.add_face(smallvec![south, rings[0][j], rings[0][iu]], op_id, Some("surface"));
    }
    // Middle quads
    for ir in 0..(rings.len() - 1) {
        for iu in 0..u_segs {
            let j = (iu + 1) % u_segs;
            m.add_face(
                smallvec![rings[ir][iu], rings[ir][j], rings[ir + 1][j], rings[ir + 1][iu]],
                op_id,
                Some("surface"),
            );
        }
    }
    // North cap
    let last = rings.len() - 1;
    for iu in 0..u_segs {
        let j = (iu + 1) % u_segs;
        m.add_face(smallvec![north, rings[last][iu], rings[last][j]], op_id, Some("surface"));
    }
    if u_segs >= MIN_ANALYTIC_CURVED_SEGS && v_segs >= 8 {
        let sid = m.add_surface(AnalyticSurface::sphere(Vec3::ZERO, radius));
        let sr = SurfaceRef::new(sid, true);
        for f in &mut m.faces {
            f.surface = Some(sr);
        }
    }
    if m.faces.len() >= 64 {
        m.add_certificates(true, true);
    }
    m
}

/// Torus centered at origin lying in the XY plane.
pub fn make_torus(major_r: f64, minor_r: f64, major_segs: usize, minor_segs: usize, op_id: u32) -> PolyMesh {
    if !major_r.is_finite() || !minor_r.is_finite() || major_r <= 1e-9 || minor_r <= 1e-9 {
        return PolyMesh::new();
    }
    let major_segs = major_segs.clamp(3, 96);
    let minor_segs = minor_segs.clamp(3, 48);
    let mut m = PolyMesh::new();
    let mut rings = Vec::with_capacity(major_segs);
    for i in 0..major_segs {
        let u = 2.0 * PI * (i as f64) / (major_segs as f64);
        let (su, cu) = u.sin_cos();
        let mut ring = Vec::with_capacity(minor_segs);
        for j in 0..minor_segs {
            let v = 2.0 * PI * (j as f64) / (minor_segs as f64);
            let (sv, cv) = v.sin_cos();
            let r = major_r + minor_r * cv;
            ring.push(m.add_vert(Vec3::new(r * cu, r * su, minor_r * sv)));
        }
        rings.push(ring);
    }
    for i in 0..major_segs {
        let ni = (i + 1) % major_segs;
        for j in 0..minor_segs {
            let nj = (j + 1) % minor_segs;
            m.add_face(
                smallvec![rings[i][j], rings[ni][j], rings[ni][nj], rings[i][nj]],
                op_id,
                Some("surface"),
            );
        }
    }
    m.ensure_outward_winding();
    if major_segs >= MIN_ANALYTIC_CURVED_SEGS && minor_segs >= 12 && major_r > minor_r + 1e-9 {
        let sid = m.add_surface(AnalyticSurface::torus(Vec3::ZERO, Vec3::Z, major_r, minor_r));
        let sr = SurfaceRef::new(sid, true);
        for f in &mut m.faces {
            f.surface = Some(sr);
        }
    }
    if m.faces.len() >= 64 {
        m.add_certificates(major_r > minor_r + 1e-9, true);
    }
    m
}

/// Revolve a 2D (radius, z) profile around the Z axis to form a watertight solid of revolution.
/// If the first or last point has radius > 0, it is automatically closed to the Z axis at that Z.
pub fn make_revolve(profile: &[(f64, f64)], segs: usize, op_id: u32) -> Result<PolyMesh, String> {
    if profile.len() < 2 {
        return Err("revolve profile requires at least 2 (r, z) points".into());
    }
    if let Some((i, &(r, z))) = profile.iter().enumerate().find(|(_, p)| !p.0.is_finite() || !p.1.is_finite()) {
        return Err(format!("revolve: profile point {i} ({r}, {z}) is not finite"));
    }
    if let Some((i, &(r, z))) = profile.iter().enumerate().find(|(_, p)| p.0 < 0.0) {
        return Err(format!(
            "revolve: profile point {i} ({r}, {z}) has a negative radius; radii must be >= 0 (the profile is (r, z) on one side of the axis)"
        ));
    }
    let segs = segs.clamp(3, 128);
    // Clean consecutive duplicates and build explicit list starting/ending at r=0 if needed
    let mut pts: Vec<(f64, f64)> = Vec::new();
    for &(r, z) in profile {
        let r = r.max(0.0);
        if let Some(&(pr, pz)) = pts.last() {
            if (pr - r).hypot(pz - z) < 1e-9 {
                continue;
            }
        }
        pts.push((r, z));
    }
    if pts.len() < 2 {
        return Err("revolve profile collapsed to fewer than 2 distinct points".into());
    }
    let last = *pts.last().expect("revolve profile has at least 2 points");
    let closed_loop = (pts[0].0 - last.0).hypot(pts[0].1 - last.1) < 1e-7;
    if closed_loop {
        pts.pop();
    }
    // A point on the axis between two points off it closes the wall to nothing there: the solid
    // pinches to one vertex (a pan whose inner floor runs back to the outer floor's centre).
    let n = pts.len();
    for i in 0..n {
        if !closed_loop && (i == 0 || i + 1 == n) {
            continue;
        }
        let (prev, next) = (pts[(i + n - 1) % n], pts[(i + 1) % n]);
        if pts[i].0 <= 1e-7 && prev.0 > 1e-7 && next.0 > 1e-7 {
            return Err(format!(
                "revolve: the profile touches the axis at ({}, {}) between two points off it, so the wall has no thickness there and the solid pinches to a point; end the other wall at the axis at its own height (e.g. (0, {})) or run the profile along the axis",
                pts[i].0,
                pts[i].1,
                if (prev.1 - pts[i].1).abs() > 1e-9 { prev.1 } else { next.1 }
            ));
        }
    }
    if !closed_loop {
        if pts[0].0 > 1e-7 {
            pts.insert(0, (0.0, pts[0].1));
        }
        if let Some(&(lr, lz)) = pts.last() {
            if lr > 1e-7 {
                pts.push((0.0, lz));
            }
        }
    }

    let mut m = PolyMesh::new();
    enum Ring {
        Pole(usize),
        Circle(Vec<usize>),
    }
    let mut rings = Vec::with_capacity(pts.len());
    for &(r, z) in &pts {
        if r <= 1e-7 {
            rings.push(Ring::Pole(m.add_vert(Vec3::new(0.0, 0.0, z))));
        } else {
            let mut ring = Vec::with_capacity(segs);
            for j in 0..segs {
                let a = 2.0 * PI * (j as f64) / (segs as f64);
                ring.push(m.add_vert(Vec3::new(r * a.cos(), r * a.sin(), z)));
            }
            rings.push(Ring::Circle(ring));
        }
    }

    let n = rings.len();
    let seg_count = if closed_loop { n } else { n - 1 };
    let mut band_faces: Vec<(usize, usize, Vec<usize>)> = Vec::with_capacity(seg_count);
    for i in 0..seg_count {
        let ni = (i + 1) % n;
        let mut faces_i = Vec::with_capacity(segs);
        match (&rings[i], &rings[ni]) {
            (Ring::Pole(_), Ring::Pole(_)) => {}
            (Ring::Pole(p), Ring::Circle(c)) => {
                for j in 0..segs {
                    let nj = (j + 1) % segs;
                    faces_i.push(m.add_face(smallvec![*p, c[nj], c[j]], op_id, Some("cap")));
                }
            }
            (Ring::Circle(c), Ring::Pole(p)) => {
                for j in 0..segs {
                    let nj = (j + 1) % segs;
                    faces_i.push(m.add_face(smallvec![c[j], c[nj], *p], op_id, Some("cap")));
                }
            }
            (Ring::Circle(c0), Ring::Circle(c1)) => {
                for j in 0..segs {
                    let nj = (j + 1) % segs;
                    faces_i.push(m.add_face(smallvec![c0[j], c0[nj], c1[nj], c1[j]], op_id, Some("profile")));
                }
            }
        }
        if !faces_i.is_empty() {
            band_faces.push((i, ni, faces_i));
        }
    }
    m.ensure_outward_winding();
    if segs >= MIN_ANALYTIC_CURVED_SEGS {
        revolve_wall_uvs(&mut m, &pts, closed_loop, segs, &band_faces);
        for (i, ni, fis) in band_faces {
            let (r0, z0) = pts[i];
            let (r1, z1) = pts[ni];
            let dz = z1 - z0;
            let dr = r1 - r0;
            let surf_opt = if dz.abs() <= 1e-9 {
                let n0 = m.face_normal(fis[0]);
                let nz = if n0.z >= 0.0 { Vec3::Z } else { -Vec3::Z };
                Some(AnalyticSurface::plane(Vec3::new(0.0, 0.0, z0), nz))
            } else if dr.abs() <= 1e-9 && r0 > 1e-7 {
                Some(AnalyticSurface::cylinder(Vec3::ZERO, Vec3::Z, r0))
            } else if dz.abs() > 1e-9 && dr.abs() > 1e-9 {
                let semi = (dr.abs() / dz.abs()).atan();
                if r1 > r0 {
                    let axis = if dz > 0.0 { Vec3::Z } else { -Vec3::Z };
                    Some(AnalyticSurface::cone(Vec3::new(0.0, 0.0, z0), axis, r0, semi))
                } else {
                    let axis = if dz > 0.0 { -Vec3::Z } else { Vec3::Z };
                    Some(AnalyticSurface::cone(Vec3::new(0.0, 0.0, z1), axis, r1, semi))
                }
            } else {
                None
            };
            if let Some(surf) = surf_opt {
                if surf.is_valid() {
                    let c0 = m.face_centroid(fis[0]);
                    let fn0 = m.face_normal(fis[0]);
                    let same_sense = fn0.dot(surf.unit_normal(c0)) >= 0.0;
                    let sid = m.add_surface(surf);
                    let sr = SurfaceRef::new(sid, same_sense);
                    for fi in fis {
                        m.faces[fi].surface = Some(sr);
                    }
                }
            }
        }
    }
    Ok(m)
}

/// Metric UVs of a revolve's sloped walls (every band but the flat rings): `u` the angle times
/// the largest radius (seam at -X, as for analytic surfaces), `v` the length along the profile,
/// counted from the first profile point so that a vertical wall gets `v = z`. One `v` for the
/// whole profile keeps a texture continuous from one band to the next; analytic cones restart
/// their slant at every band, which turned a dense or curved profile into thin repeated strips.
fn revolve_wall_uvs(m: &mut PolyMesh, pts: &[(f64, f64)], closed: bool, segs: usize, bands: &[(usize, usize, Vec<usize>)]) {
    let n = pts.len();
    let mut along = vec![0.0f64];
    for k in 0..n {
        let (a, b) = (pts[k], pts[(k + 1) % n]);
        along.push(along[k] + (b.0 - a.0).hypot(b.1 - a.1));
    }
    let sv = if !closed && pts[n - 1].1 < pts[0].1 { -1.0 } else { 1.0 };
    let z0 = pts[0].1;
    // one radius for `u`, as a sphere does: `angle * r` at every ring would shear the texture
    // wherever the radius changes along the profile; this squeezes it near the axis instead
    let r_ref = pts.iter().map(|p| p.0).fold(0.0, f64::max);
    // the profile point and the column of every vertex (poles have no column)
    let mut where_: Vec<(usize, Option<usize>)> = vec![(0, None); m.verts.len()];
    let mut vi = 0usize;
    for (k, &(r, _)) in pts.iter().enumerate() {
        if r <= 1e-7 {
            where_[vi] = (k, None);
            vi += 1;
        } else {
            for j in 0..segs {
                where_[vi] = (k, Some(j));
                vi += 1;
            }
        }
    }
    for (i, ni, fis) in bands {
        if (pts[*ni].1 - pts[*i].1).abs() <= 1e-9 {
            continue; // a flat ring keeps its planar frame
        }
        let wrap_band = closed && *ni == 0;
        let mut uvs: Vec<Vec<[f64; 2]>> = Vec::with_capacity(fis.len());
        for &fi in fis {
            let corners: Vec<(usize, Option<usize>)> = m.faces[fi].verts.iter().map(|&v| where_[v]).collect();
            // corner angles in [-pi, pi), unwrapped around the face so it never straddles the seam
            let ang = |j: usize| {
                let a = 2.0 * PI * j as f64 / segs as f64;
                if a >= PI { a - 2.0 * PI } else { a }
            };
            let cols: Vec<f64> = corners.iter().filter_map(|c| c.1.map(ang)).collect();
            let (lo, hi) = cols.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), &c| (l.min(c), h.max(c)));
            let straddles = hi - lo > PI;
            let face_uv: Vec<[f64; 2]> = corners
                .iter()
                .map(|&(k, col)| {
                    // a pole has no angle and r = 0, so its u is 0 whatever the angle
                    let a = col.map_or(0.0, |j| {
                        let a = ang(j);
                        if straddles && a < 0.0 { a + 2.0 * PI } else { a }
                    });
                    let k_len = if wrap_band && k == 0 { along[n] } else { along[k] };
                    [a * r_ref, z0 + sv * k_len]
                })
                .collect();
            uvs.push(face_uv);
        }
        // u x v must be the outward normal: the faces are wound outward, so their uv polygon
        // must turn counter-clockwise
        let area: f64 = uvs.iter().map(|uv| (0..uv.len()).map(|c| { let (p, q) = (uv[c], uv[(c + 1) % uv.len()]); p[0] * q[1] - q[0] * p[1] }).sum::<f64>()).sum();
        let su = if area < 0.0 { -1.0 } else { 1.0 };
        for (&fi, uv) in fis.iter().zip(uvs) {
            m.faces[fi].uvs = uv.iter().map(|c| [(c[0] * su) as f32, c[1] as f32]).collect();
        }
    }
}

/// Sweep a circular tube along a 3D polyline using twist-free parallel transport frames and miter
/// joints (see `add_sweep_rings`).
/// Cumulative length along `pts` at each point, plus the closing length when `closed`
/// (index n): the `u` of a swept wall in metres.
pub(crate) fn path_lengths(pts: &[Vec3], closed: bool) -> Vec<f64> {
    let mut s = vec![0.0];
    for w in pts.windows(2) {
        s.push(s[s.len() - 1] + (w[1] - w[0]).len());
    }
    if closed {
        s.push(s[s.len() - 1] + (pts[0] - pts[pts.len() - 1]).len());
    }
    s
}

/// Cumulative perimeter around a closed 2D loop at each point, plus the full perimeter (index
/// n): the `v` of a swept wall in metres.
pub(crate) fn loop_lengths(pts: &[(f64, f64)]) -> Vec<f64> {
    let mut s = vec![0.0];
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        s.push(s[i] + ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt());
    }
    s
}

/// UVs (metres) of the wall quad between rings i, i+1 and profile points j, j+1: `u` the
/// length along the path, `v` the perimeter around the section (stitches, stripes, dashes).
pub(crate) fn wall_uvs(along: &[f64], around: &[f64], i: usize, j: usize) -> Vec<[f32; 2]> {
    let (u0, u1, v0, v1) = (along[i] as f32, along[i + 1] as f32, around[j] as f32, around[j + 1] as f32);
    vec![[u0, v0], [u1, v0], [u1, v1], [u0, v1]]
}

pub fn make_tube(points: &[Vec3], radius: f64, ring_segs: usize, closed: bool, op_id: u32) -> Result<PolyMesh, String> {
    make_tube_radii(points, &vec![radius; points.len()], ring_segs, closed, op_id)
}

/// `make_tube` with one radius per path point: the section scales linearly between points
/// (tapered stems, roots, spouts, horns).
pub fn make_tube_radii(points: &[Vec3], radii: &[f64], ring_segs: usize, closed: bool, op_id: u32) -> Result<PolyMesh, String> {
    if radii.len() != points.len() {
        return Err(format!("tube: {} radii for {} path points", radii.len(), points.len()));
    }
    if let Some(&bad) = radii.iter().find(|r| !r.is_finite() || **r <= 1e-9) {
        return Err(format!("tube requires radius > 0 (got {bad})"));
    }
    let radius = radii.iter().copied().fold(0.0, f64::max);
    let uniform = radii.iter().all(|&r| (r - radius).abs() <= radius * 1e-9);
    if points.len() < 2 {
        return Err("tube requires at least 2 path points".into());
    }
    if points.len() > 1024 {
        return Err("tube path exceeds maximum of 1024 points".into());
    }
    if let Some(bad) = points.iter().position(|p| !p.is_finite()) {
        return Err(format!("tube: path point {bad} is not finite"));
    }
    // Repeated consecutive points carry no direction and would stack two rings on one spot;
    // a path that returns to its first point is a closed loop (no caps), not two overlapping ends.
    let same_tol_sq = (radius * 1e-6).powi(2);
    let mut cleaned: Vec<Vec3> = Vec::with_capacity(points.len());
    let mut radii_c: Vec<f64> = Vec::with_capacity(points.len());
    for (&p, &r) in points.iter().zip(radii) {
        if cleaned.last().is_none_or(|q| (p - *q).len_sq() > same_tol_sq) {
            cleaned.push(p);
            radii_c.push(r);
        }
    }
    let mut closed = closed;
    if cleaned.len() >= 3 && (cleaned[0] - cleaned[cleaned.len() - 1]).len_sq() <= same_tol_sq {
        cleaned.pop();
        radii_c.pop();
        closed = true;
    }
    if cleaned.len() < 2 || (closed && cleaned.len() < 3) {
        return Err(format!(
            "tube: path has only {} distinct point(s) after removing repeats (need 2, or 3 for a closed loop)",
            cleaned.len()
        ));
    }
    let points: &[Vec3] = &cleaned;
    let ring_segs = ring_segs.clamp(6, 64);
    let n = points.len();
    let unit: Vec<(f64, f64)> = (0..ring_segs)
        .map(|j| {
            let a = 2.0 * PI * (j as f64) / (ring_segs as f64);
            let (s, c) = a.sin_cos();
            (c, s)
        })
        .collect();
    let circle: Vec<(f64, f64)> = unit.iter().map(|&(c, s)| (radius * c, radius * s)).collect();
    let mut m = PolyMesh::new();
    let rings = add_sweep_rings(&mut m, points, closed, Vec3::Y, "tube", &|i| {
        let r = radii_c[i.min(radii_c.len() - 1)];
        unit.iter().map(|&(c, s)| (r * c, r * s)).collect()
    })?;
    let (along, around) = (path_lengths(points, closed), loop_lengths(&circle));

    let seg_count = if closed { n } else { n - 1 };
    let mut seg_face_ranges: Vec<(usize, usize, Vec3, Vec3)> = Vec::with_capacity(seg_count);
    for i in 0..seg_count {
        let ni = (i + 1) % n;
        let f_start = m.faces.len();
        for j in 0..ring_segs {
            let nj = (j + 1) % ring_segs;
            let fi = m.add_face(
                smallvec![rings[i][j], rings[ni][j], rings[ni][nj], rings[i][nj]],
                op_id,
                Some("tube"),
            );
            m.faces[fi].uvs = wall_uvs(&along, &around, i, j);
        }
        let axis = (points[ni] - points[i]).normalized();
        seg_face_ranges.push((f_start, m.faces.len(), points[i], axis));
    }
    let cap_start_fi = if !closed {
        // Wall faces traverse rings[0] in reverse (nj -> j) and rings[n-1] forward (j -> nj),
        // so start_cap must traverse forward (j -> nj) and end_cap reverse (nj -> j) for consistent manifold winding.
        let start_cap: smallvec::SmallVec<[usize; 4]> = rings[0].iter().copied().collect();
        let fs = m.add_face(start_cap, op_id, Some("cap_start"));
        let end_cap: smallvec::SmallVec<[usize; 4]> = rings[n - 1].iter().rev().copied().collect();
        let fe = m.add_face(end_cap, op_id, Some("cap_end"));
        Some((fs, fe))
    } else {
        None
    };
    m.ensure_outward_winding();
    if crate::boolean::has_self_intersections(&m) {
        return Err(format!(
            "tube: sweep self-intersects ({}; widen the turn, space the path or reduce r)",
            tube_clash(points, closed, radius)
        ));
    }
    // Tag each straight cylindrical tube segment (exact even across mitered elbow joints!) and planar caps.
    // `tube()` defaults to `segs=12` in Sculta-Pipe, so lift any circular ring with >= 12 sides.
    if ring_segs >= 12 && uniform {
        for (f_start, f_end, orig, axis) in seg_face_ranges {
            if axis.len_sq() > 0.5 {
                let sid = m.add_surface(AnalyticSurface::cylinder(orig, axis, radius));
                let sr = SurfaceRef::new(sid, true);
                for face in &mut m.faces[f_start..f_end] {
                    face.surface = Some(sr);
                }
            }
        }
    }
    if let Some((fs, fe)) = cap_start_fi {
        for fi in [fs, fe] {
            let fnrm = m.face_normal(fi);
            if fnrm.len_sq() > 0.5 {
                let p0 = m.verts[m.faces[fi].verts[0]];
                let sid = m.add_surface(AnalyticSurface::plane(p0, fnrm));
                m.faces[fi].surface = Some(SurfaceRef::new(sid, true));
            }
        }
    }
    Ok(m)
}

/// Elliptical arc tube in the XZ plane (ideal for handles, arches, hooks).
#[expect(
    clippy::too_many_arguments,
    reason = "public primitive constructor API"
)]
pub fn make_arc_tube(
    center: Vec3,
    rx: f64,
    rz: f64,
    start_deg: f64,
    end_deg: f64,
    tube_r: f64,
    arc_segs: usize,
    ring_segs: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !tube_r.is_finite() || tube_r <= 1e-9 {
        return Err(format!("arc_tube requires r > 0 (got {tube_r})"));
    }
    if !rx.is_finite() || !rz.is_finite() || (rx.abs() <= 1e-9 && rz.abs() <= 1e-9) {
        return Err(format!("arc_tube requires non-zero rx or rz (got rx={rx}, rz={rz})"));
    }
    if !(end_deg - start_deg).is_finite() || (end_deg - start_deg).abs() <= 1e-6 {
        return Err("arc_tube requires non-zero angular span".into());
    }
    let arc_segs = arc_segs.clamp(4, 128);
    let ring_segs = ring_segs.clamp(6, 64);

    // Exact circular arc in XZ plane -> build directly on the true torus surface so vertices sit
    // on `TOROIDAL_SURFACE(center, +Y, rx, tube_r)` with exact circular planar end caps.
    let major_r = rx.abs();
    let span_deg = (end_deg - start_deg).abs();
    if (rx - rz).abs() <= 1e-6 * major_r.max(1.0)
        && major_r > tube_r * 1.001
        && span_deg < 360.0 - 1e-3
    {
        let mut m = PolyMesh::new();
        let mut rings: Vec<Vec<usize>> = Vec::with_capacity(arc_segs + 1);
        for i in 0..=arc_segs {
            let u = (start_deg + (end_deg - start_deg) * (i as f64) / (arc_segs as f64)).to_radians();
            let (su, cu) = u.sin_cos();
            let rad_dir = Vec3::new(cu, 0.0, su);
            let ring_c = center + rad_dir * major_r;
            let mut ring = Vec::with_capacity(ring_segs);
            for j in 0..ring_segs {
                let v = 2.0 * PI * (j as f64) / (ring_segs as f64);
                let (sv, cv) = v.sin_cos();
                let p = ring_c + rad_dir * (tube_r * cv) + Vec3::Y * (tube_r * sv);
                ring.push(m.add_vert(p));
            }
            rings.push(ring);
        }
        let wall_start = m.faces.len();
        for i in 0..arc_segs {
            for j in 0..ring_segs {
                let nj = (j + 1) % ring_segs;
                m.add_face(
                    smallvec![rings[i][j], rings[i + 1][j], rings[i + 1][nj], rings[i][nj]],
                    op_id,
                    Some("tube"),
                );
            }
        }
        let wall_end = m.faces.len();
        let start_cap: smallvec::SmallVec<[usize; 4]> = rings[0].iter().copied().collect();
        let fs = m.add_face(start_cap, op_id, Some("cap_start"));
        let end_cap: smallvec::SmallVec<[usize; 4]> = rings[arc_segs].iter().rev().copied().collect();
        let fe = m.add_face(end_cap, op_id, Some("cap_end"));
        m.ensure_outward_winding();
        if arc_segs >= 12 && ring_segs >= 12 {
            let sid = m.add_surface(AnalyticSurface::torus(center, Vec3::Y, major_r, tube_r));
            let sr = SurfaceRef::new(sid, true);
            for face in &mut m.faces[wall_start..wall_end] {
                face.surface = Some(sr);
            }
        }
        for fi in [fs, fe] {
            let fnrm = m.face_normal(fi);
            if fnrm.len_sq() > 0.5 {
                let p0 = m.verts[m.faces[fi].verts[0]];
                let sid = m.add_surface(AnalyticSurface::plane(p0, fnrm));
                m.faces[fi].surface = Some(SurfaceRef::new(sid, true));
            }
        }
        return Ok(m);
    }

    let mut pts = Vec::with_capacity(arc_segs + 1);
    for i in 0..=arc_segs {
        let t = (start_deg + (end_deg - start_deg) * (i as f64) / (arc_segs as f64)).to_radians();
        pts.push(Vec3::new(center.x + rx * t.cos(), center.y, center.z + rz * t.sin()));
    }
    make_tube(&pts, tube_r, ring_segs, false, op_id)
}

/// Extrude a 2D simple polygon along Z from z0 to z1.
pub fn make_extrude_2d(pts_2d: &[(f64, f64)], z0: f64, z1: f64, op_id: u32) -> Result<PolyMesh, String> {
    if pts_2d.len() < 3 {
        return Err("extrude_2d requires at least 3 2D points".into());
    }
    if !z0.is_finite() || !z1.is_finite() || (z1 - z0).abs() <= 1e-9 {
        return Err(format!("extrude_2d requires |z1 - z0| > 0 (got z0={z0}, z1={z1})"));
    }
    // Ensure CCW winding in XY
    let mut area2 = 0.0;
    let n = pts_2d.len();
    for i in 0..n {
        let (x0, y0) = pts_2d[i];
        let (x1, y1) = pts_2d[(i + 1) % n];
        area2 += x0 * y1 - x1 * y0;
    }
    if !area2.is_finite() || area2.abs() <= 1e-12 {
        return Err("extrude_2d requires non-degenerate 2D polygon with positive area".into());
    }
    let pts: Vec<(f64, f64)> = if area2 < 0.0 {
        pts_2d.iter().rev().copied().collect()
    } else {
        pts_2d.to_vec()
    };

    let mut m = PolyMesh::new();
    let mut bot = Vec::with_capacity(n);
    let mut top = Vec::with_capacity(n);
    for &(x, y) in &pts {
        bot.push(m.add_vert(Vec3::new(x, y, z0)));
        top.push(m.add_vert(Vec3::new(x, y, z1)));
    }
    for i in 0..n {
        let j = (i + 1) % n;
        m.add_face(smallvec![bot[i], bot[j], top[j], top[i]], op_id, Some("side"));
    }
    let bot_rev: smallvec::SmallVec<[usize; 4]> = bot.iter().rev().copied().collect();
    m.add_face(bot_rev, op_id, Some("bottom"));
    let top_f: smallvec::SmallVec<[usize; 4]> = top.iter().copied().collect();
    m.add_face(top_f, op_id, Some("top"));
    m.ensure_outward_winding();
    for fi in 0..m.faces.len() {
        let fnrm = m.face_normal(fi);
        if fnrm.len_sq() > 0.5 {
            let p0 = m.verts[m.faces[fi].verts[0]];
            let sid = m.add_surface(AnalyticSurface::plane(p0, fnrm));
            m.faces[fi].surface = Some(SurfaceRef::new(sid, true));
        }
    }
    Ok(m)
}

/// Hollow cylinder / pipe aligned with Z, centered at origin (`z in [-h/2, +h/2]`).
/// Exact genus=1 manifold topology with zero booleans required.
pub fn make_pipe(r_out: f64, r_in: f64, height: f64, segs: usize, op_id: u32) -> Result<PolyMesh, String> {
    if r_out <= 1e-6 || r_in <= 1e-6 || r_in >= r_out - 1e-6 {
        return Err(format!("pipe requires 0 < r_in ({r_in}) < r_out ({r_out})"));
    }
    if height <= 1e-6 {
        return Err("pipe height must be positive".into());
    }
    let segs = segs.clamp(3, 128);
    let hz = height * 0.5;
    let mut m = PolyMesh::new();
    let mut ob = Vec::with_capacity(segs);
    let mut ot = Vec::with_capacity(segs);
    let mut ib = Vec::with_capacity(segs);
    let mut it = Vec::with_capacity(segs);
    for i in 0..segs {
        let a = 2.0 * PI * (i as f64) / (segs as f64);
        let (s, c) = a.sin_cos();
        ob.push(m.add_vert(Vec3::new(r_out * c, r_out * s, -hz)));
        ot.push(m.add_vert(Vec3::new(r_out * c, r_out * s, hz)));
        ib.push(m.add_vert(Vec3::new(r_in * c, r_in * s, -hz)));
        it.push(m.add_vert(Vec3::new(r_in * c, r_in * s, hz)));
    }
    let s_top = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, 0.0, hz), Vec3::Z));
    let s_bot = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, 0.0, -hz), -Vec3::Z));
    let (outer_sr, inner_sr) = if segs >= MIN_ANALYTIC_CURVED_SEGS {
        let so = m.add_surface(AnalyticSurface::cylinder(Vec3::ZERO, Vec3::Z, r_out));
        let si = m.add_surface(AnalyticSurface::cylinder(Vec3::ZERO, Vec3::Z, r_in));
        (Some(SurfaceRef::new(so, true)), Some(SurfaceRef::new(si, false)))
    } else {
        (None, None)
    };
    for i in 0..segs {
        let j = (i + 1) % segs;
        // Outer wall (outward normal)
        let fo = m.add_face(smallvec![ob[i], ob[j], ot[j], ot[i]], op_id, Some("side"));
        if let Some(sr) = outer_sr {
            m.faces[fo].surface = Some(sr);
        } else {
            let n = m.face_normal(fo);
            if n.len_sq() > 0.5 {
                let sid = m.add_surface(AnalyticSurface::plane(m.verts[ob[i]], n));
                m.faces[fo].surface = Some(SurfaceRef::new(sid, true));
            }
        }
        // Inner bore (inward normal toward Z axis)
        let fi = m.add_face(smallvec![ib[j], ib[i], it[i], it[j]], op_id, Some("bore"));
        if let Some(sr) = inner_sr {
            m.faces[fi].surface = Some(sr);
        } else {
            let n = m.face_normal(fi);
            if n.len_sq() > 0.5 {
                let sid = m.add_surface(AnalyticSurface::plane(m.verts[ib[j]], n));
                m.faces[fi].surface = Some(SurfaceRef::new(sid, true));
            }
        }
        // Top annulus (+Z normal)
        let ft = m.add_face(smallvec![ot[i], ot[j], it[j], it[i]], op_id, Some("top"));
        m.faces[ft].surface = Some(SurfaceRef::new(s_top, true));
        // Bottom annulus (-Z normal)
        let fb = m.add_face(smallvec![ob[j], ob[i], ib[i], ib[j]], op_id, Some("bottom"));
        m.faces[fb].surface = Some(SurfaceRef::new(s_bot, true));
    }
    m.ensure_outward_winding();
    Ok(m)
}

/// Resample a closed 2D CCW polygon uniformly by perimeter arc-length to `n` vertices,
/// phase-aligned so vertex 0 sits closest to angle 0 (+X from centroid) to prevent loft twist.
fn resample_closed_2d(pts_raw: &[(f64, f64)], n: usize) -> Result<Vec<(f64, f64)>, String> {
    if pts_raw.len() < 3 {
        return Err("loft profile requires at least 3 2D points".into());
    }
    for &(x, y) in pts_raw {
        if !x.is_finite() || !y.is_finite() {
            return Err("loft profile contains non-finite coordinates".into());
        }
    }
    // Ensure CCW winding while keeping pts_raw[0] at index 0
    let mut area2 = 0.0;
    let m = pts_raw.len();
    for i in 0..m {
        let (x0, y0) = pts_raw[i];
        let (x1, y1) = pts_raw[(i + 1) % m];
        area2 += x0 * y1 - x1 * y0;
    }
    let pts: Vec<(f64, f64)> = if area2 < 0.0 {
        let mut rev: Vec<(f64, f64)> = pts_raw.iter().rev().copied().collect();
        rev.rotate_right(1);
        rev
    } else {
        pts_raw.to_vec()
    };
    let mut cum = Vec::with_capacity(m + 1);
    let mut total = 0.0f64;
    cum.push(total);
    for i in 0..m {
        let a = pts[i];
        let b = pts[(i + 1) % m];
        total += (b.0 - a.0).hypot(b.1 - a.1);
        cum.push(total);
    }
    if total < 1e-9 {
        return Err("loft profile has zero perimeter".into());
    }
    let mut sampled = Vec::with_capacity(n);
    let mut seg = 0usize;
    for k in 0..n {
        let target = total * (k as f64) / (n as f64);
        while seg + 1 < m && cum[seg + 1] < target {
            seg += 1;
        }
        let s0 = cum[seg];
        let s1 = cum[seg + 1];
        let t = if s1 - s0 > 1e-12 { (target - s0) / (s1 - s0) } else { 0.0 };
        let a = pts[seg];
        let b = pts[(seg + 1) % m];
        sampled.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
    }
    Ok(sampled)
}

/// Cyclically rotate `curr` to minimize centered squared correspondence distance to `prev`.
/// Translation-invariant and twist-free on arbitrary concave, C-shaped, or pleated profiles.
fn align_ring_to_prev(prev: &[(f64, f64)], curr: &mut [(f64, f64)]) {
    let n = prev.len();
    if n == 0 || curr.len() != n {
        return;
    }
    let inv_n = 1.0 / (n as f64);
    let (mut px, mut py) = (0.0, 0.0);
    let (mut cx, mut cy) = (0.0, 0.0);
    for i in 0..n {
        px += prev[i].0;
        py += prev[i].1;
        cx += curr[i].0;
        cy += curr[i].1;
    }
    px *= inv_n;
    py *= inv_n;
    cx *= inv_n;
    cy *= inv_n;

    let mut best_shift = 0usize;
    let mut best_cost = f64::INFINITY;
    for shift in 0..n {
        let mut cost = 0.0;
        for (i, &(prev_x, prev_y)) in prev.iter().enumerate().take(n) {
            let j = (i + shift) % n;
            let dx = (curr[j].0 - cx) - (prev_x - px);
            let dy = (curr[j].1 - cy) - (prev_y - py);
            cost += dx * dx + dy * dy;
            if cost >= best_cost {
                break;
            }
        }
        if cost < best_cost - 1e-12 {
            best_cost = cost;
            best_shift = shift;
        }
    }
    curr.rotate_left(best_shift);
}

/// Watertight loft interpolating arbitrary 2D cross-section polygons across elevations `(z, poly_2d)`.
pub fn make_loft(sections: &[(f64, Vec<(f64, f64)>)], segs: usize, op_id: u32) -> Result<PolyMesh, String> {
    make_loft_ext(sections, segs, 0.0, true, op_id)
}

/// Extended watertight loft supporting concave-safe cyclic ring alignment (`align`) and
/// open-ended thin-walled hollow shells (`thickness > 0`, ideal for draped mantles, skirts,
/// sleeves, collars, and curved architectural drums without booleans).
pub fn make_loft_ext(
    sections: &[(f64, Vec<(f64, f64)>)],
    segs: usize,
    thickness: f64,
    align: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if sections.len() < 2 {
        return Err("loft requires at least 2 (z, profile) sections".into());
    }
    if !thickness.is_finite() || thickness < 0.0 {
        return Err(format!("loft thickness must be finite and >= 0 (got {thickness})"));
    }
    for (z, _) in sections {
        if !z.is_finite() {
            return Err("loft section z elevation must be finite".into());
        }
    }
    let segs = segs.clamp(8, 128);
    let mut ordered = sections.to_vec();
    ordered.sort_by(|a, b| a.0.total_cmp(&b.0));
    if let Some(pair) = ordered.windows(2).find(|pair| pair[0].0 == pair[1].0) {
        return Err(format!(
            "loft requires distinct section elevations (z={} is repeated)",
            pair[0].0
        ));
    }

    let mut rings_2d: Vec<(f64, Vec<(f64, f64)>)> = Vec::with_capacity(ordered.len());
    for (z, prof) in &ordered {
        let mut resampled = resample_closed_2d(prof, segs)?;
        if align {
            if let Some((_, prev)) = rings_2d.last() {
                align_ring_to_prev(prev, &mut resampled);
            }
        }
        rings_2d.push((*z, resampled));
    }

    if thickness > 1e-9 {
        let n_rings = rings_2d.len();
        let outer_pts: Vec<Vec<Vec3>> = rings_2d
            .iter()
            .map(|(z, ring)| ring.iter().map(|&(x, y)| Vec3::new(x, y, *z)).collect())
            .collect();

        // Accumulate smooth outward vertex normals from all incident outer quads
        let mut normals = vec![vec![Vec3::ZERO; segs]; n_rings];
        for s in 0..(n_rings - 1) {
            for i in 0..segs {
                let j = (i + 1) % segs;
                let p00 = outer_pts[s][i];
                let p01 = outer_pts[s][j];
                let p11 = outer_pts[s + 1][j];
                let p10 = outer_pts[s + 1][i];
                let n_tri1 = (p01 - p00).cross(p11 - p00);
                let n_tri2 = (p11 - p00).cross(p10 - p00);
                let qn = n_tri1 + n_tri2;
                if qn.len_sq() > 1e-24 {
                    normals[s][i] += qn;
                    normals[s][j] += qn;
                    normals[s + 1][j] += qn;
                    normals[s + 1][i] += qn;
                }
            }
        }

        let mut m = PolyMesh::new();
        let mut outer_idx = Vec::with_capacity(n_rings);
        let mut inner_idx = Vec::with_capacity(n_rings);
        for s in 0..n_rings {
            let (mut cx, mut cy) = (0.0, 0.0);
            for p in &outer_pts[s] {
                cx += p.x;
                cy += p.y;
            }
            cx /= segs as f64;
            cy /= segs as f64;
            let mut o_ring = Vec::with_capacity(segs);
            let mut i_ring = Vec::with_capacity(segs);
            for i in 0..segs {
                let p = outer_pts[s][i];
                let mut n = normals[s][i];
                if n.len_sq() <= 1e-24 {
                    n = Vec3::new(p.x - cx, p.y - cy, 0.0);
                }
                let unit_n = if n.len_sq() > 1e-24 { n.normalized() } else { Vec3::X };
                o_ring.push(m.add_vert(p));
                i_ring.push(m.add_vert(p - unit_n * thickness));
            }
            outer_idx.push(o_ring);
            inner_idx.push(i_ring);
        }

        for s in 0..(n_rings - 1) {
            for i in 0..segs {
                let j = (i + 1) % segs;
                m.add_face(
                    smallvec![outer_idx[s][i], outer_idx[s][j], outer_idx[s + 1][j], outer_idx[s + 1][i]],
                    op_id,
                    Some("loft"),
                );
                m.add_face(
                    smallvec![inner_idx[s][i], inner_idx[s + 1][i], inner_idx[s + 1][j], inner_idx[s][j]],
                    op_id,
                    Some("inner"),
                );
            }
        }
        let last = n_rings - 1;
        for i in 0..segs {
            let j = (i + 1) % segs;
            m.add_face(
                smallvec![outer_idx[0][i], inner_idx[0][i], inner_idx[0][j], outer_idx[0][j]],
                op_id,
                Some("bottom"),
            );
            m.add_face(
                smallvec![outer_idx[last][i], outer_idx[last][j], inner_idx[last][j], inner_idx[last][i]],
                op_id,
                Some("top"),
            );
        }
        m.ensure_outward_winding();
        return Ok(m);
    }

    let mut m = PolyMesh::new();
    let mut rings = Vec::with_capacity(rings_2d.len());
    for (z, resampled) in &rings_2d {
        let mut ring = Vec::with_capacity(segs);
        for &(x, y) in resampled {
            ring.push(m.add_vert(Vec3::new(x, y, *z)));
        }
        rings.push(ring);
    }
    for s in 0..(rings.len() - 1) {
        for i in 0..segs {
            let j = (i + 1) % segs;
            m.add_face(
                smallvec![rings[s][i], rings[s][j], rings[s + 1][j], rings[s + 1][i]],
                op_id,
                Some("loft"),
            );
        }
    }
    let bot_rev: smallvec::SmallVec<[usize; 4]> = rings[0].iter().rev().copied().collect();
    m.add_face(bot_rev, op_id, Some("bottom"));
    let top_f: smallvec::SmallVec<[usize; 4]> = rings
        .last()
        .expect("loft produces at least two rings")
        .iter()
        .copied()
        .collect();
    m.add_face(top_f, op_id, Some("top"));
    m.ensure_outward_winding();
    Ok(m)
}

/// Watertight terrain block from a grid of heights: `h[j][i]` is the top at column `i` (along x)
/// of row `j` (along y), the grid spans `sx` x `sy` centred on the origin, and the block is
/// closed by vertical walls down to a flat bottom at `base`.
pub fn make_heightfield(h: &[Vec<f64>], sx: f64, sy: f64, base: f64, op_id: u32) -> Result<PolyMesh, String> {
    let ny = h.len();
    if ny < 2 {
        return Err("heightfield needs at least 2 rows of heights".into());
    }
    let nx = h[0].len();
    if nx < 2 {
        return Err("heightfield needs at least 2 heights per row".into());
    }
    if let Some(j) = h.iter().position(|r| r.len() != nx) {
        return Err(format!("heightfield rows must all have {nx} heights (row {j} has {})", h[j].len()));
    }
    if nx * ny > 65_536 {
        return Err(format!("heightfield grid too large ({nx}x{ny} > 65536 heights)"));
    }
    if !(sx > 0.0 && sy > 0.0 && sx.is_finite() && sy.is_finite()) {
        return Err(format!("heightfield size must be positive (got {sx} x {sy})"));
    }
    let lo = h.iter().flatten().fold(f64::INFINITY, |m, &v| m.min(v));
    if !h.iter().flatten().all(|v| v.is_finite()) {
        return Err("heightfield heights must be finite numbers".into());
    }
    if lo <= base {
        return Err(format!("heightfield: the lowest height {lo} is not above base={base} (lower base)"));
    }
    let mut m = PolyMesh::new();
    let x = |i: usize| -sx / 2.0 + sx * i as f64 / (nx - 1) as f64;
    let y = |j: usize| -sy / 2.0 + sy * j as f64 / (ny - 1) as f64;
    let mut top = vec![vec![0usize; nx]; ny];
    for j in 0..ny {
        for i in 0..nx {
            m.verts.push(Vec3::new(x(i), y(j), h[j][i]));
            top[j][i] = m.verts.len() - 1;
        }
    }
    // each cell split along the diagonal that keeps it closer to flat
    for j in 0..ny - 1 {
        for i in 0..nx - 1 {
            let (a, b, c, d) = (top[j][i], top[j][i + 1], top[j + 1][i + 1], top[j + 1][i]);
            let (ha, hb, hc, hd) = (h[j][i], h[j][i + 1], h[j + 1][i + 1], h[j + 1][i]);
            if (ha - hc).abs() <= (hb - hd).abs() {
                m.add_face(smallvec![a, b, c], op_id, Some("top"));
                m.add_face(smallvec![a, c, d], op_id, Some("top"));
            } else {
                m.add_face(smallvec![a, b, d], op_id, Some("top"));
                m.add_face(smallvec![b, c, d], op_id, Some("top"));
            }
        }
    }
    // the rim, counter-clockwise seen from above, and its bottom copy
    let mut rim: Vec<usize> = Vec::new();
    rim.extend((0..nx).map(|i| top[0][i]));
    rim.extend((1..ny).map(|j| top[j][nx - 1]));
    rim.extend((0..nx - 1).rev().map(|i| top[ny - 1][i]));
    rim.extend((1..ny - 1).rev().map(|j| top[j][0]));
    let bottom: Vec<usize> = rim
        .iter()
        .map(|&v| {
            let p = m.verts[v];
            m.verts.push(Vec3::new(p.x, p.y, base));
            m.verts.len() - 1
        })
        .collect();
    let n = rim.len();
    for k in 0..n {
        let k1 = (k + 1) % n;
        m.add_face(smallvec![bottom[k], bottom[k1], rim[k1], rim[k]], op_id, Some("side"));
    }
    // the bottom as a fan from its centre: the rim has collinear runs along each side
    m.verts.push(Vec3::new(0.0, 0.0, base));
    let centre = m.verts.len() - 1;
    let sid = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, 0.0, base), -Vec3::Z));
    for k in 0..n {
        let fi = m.add_face(smallvec![centre, bottom[(k + 1) % n], bottom[k]], op_id, Some("bottom"));
        m.faces[fi].surface = Some(SurfaceRef::new(sid, true));
    }
    m.ensure_outward_winding();
    Ok(m)
}

/// Watertight thickened 3D parametric surface sheet built from a `rows x cols` grid of 3D points.
/// When `wrap_u == false`, emits an open-edged curved cloth/panel/cape/canopy patch (genus 0)
/// sealed cleanly along all four rims. When `wrap_u == true`, wraps seamlessly around the U
/// columns to form a draped 3D mantle/poncho/skirt (genus 1) with arbitrary non-planar rims.
pub fn make_sheet(
    grid: &[Vec<Vec3>],
    thickness: f64,
    wrap_u: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let rows = grid.len();
    if rows < 2 {
        return Err("sheet requires at least 2 rows of 3D points".into());
    }
    let cols = grid[0].len();
    let min_cols = if wrap_u { 3 } else { 2 };
    if cols < min_cols {
        return Err(format!("sheet requires at least {min_cols} columns per row (got {cols})"));
    }
    if rows * cols > 65_536 {
        return Err(format!("sheet grid too large ({rows}x{cols} > 65536 vertices)"));
    }
    for (r, row) in grid.iter().enumerate() {
        if row.len() != cols {
            return Err(format!(
                "sheet row {r} has {} points, expected uniform {cols}",
                row.len()
            ));
        }
        for p in row {
            if !p.x.is_finite() || !p.y.is_finite() || !p.z.is_finite() {
                return Err("sheet grid contains non-finite coordinates".into());
            }
        }
    }
    if !thickness.is_finite() || thickness <= 1e-6 {
        return Err(format!("sheet thickness must be finite and > 0 (got {thickness})"));
    }

    let n_u = if wrap_u { cols } else { cols - 1 };
    let mut normals = vec![vec![Vec3::ZERO; cols]; rows];
    for r in 0..(rows - 1) {
        for c in 0..n_u {
            let cn = (c + 1) % cols;
            let p00 = grid[r][c];
            let p01 = grid[r][cn];
            let p11 = grid[r + 1][cn];
            let p10 = grid[r + 1][c];
            let qn = (p01 - p00).cross(p11 - p00) + (p11 - p00).cross(p10 - p00);
            if qn.len_sq() > 1e-24 {
                normals[r][c] += qn;
                normals[r][cn] += qn;
                normals[r + 1][cn] += qn;
                normals[r + 1][c] += qn;
            }
        }
    }

    let mut any_valid_n = Vec3::Z;
    'find_valid: for row in normals.iter().take(rows) {
        for n in row.iter().take(cols) {
            if n.len_sq() > 1e-24 {
                any_valid_n = n.normalized();
                break 'find_valid;
            }
        }
    }

    let half_t = 0.5 * thickness;
    let mut m = PolyMesh::new();
    let mut front = vec![vec![0usize; cols]; rows];
    let mut back = vec![vec![0usize; cols]; rows];
    for r in 0..rows {
        for c in 0..cols {
            let n = if normals[r][c].len_sq() > 1e-24 {
                normals[r][c].normalized()
            } else {
                let mut fb = Vec3::ZERO;
                for (dr, dc) in [(-1isize, 0isize), (1, 0), (0, -1), (0, 1)] {
                    let nr = r as isize + dr;
                    let nc = c as isize + dc;
                    if nr >= 0 && nr < rows as isize && nc >= 0 && nc < cols as isize {
                        let cand = normals[nr as usize][nc as usize];
                        if cand.len_sq() > 1e-24 {
                            fb += cand.normalized();
                        }
                    }
                }
                if fb.len_sq() > 1e-24 { fb.normalized() } else { any_valid_n }
            };
            let p = grid[r][c];
            front[r][c] = m.add_vert(p + n * half_t);
            back[r][c] = m.add_vert(p - n * half_t);
        }
    }

    for r in 0..(rows - 1) {
        for c in 0..n_u {
            let cn = (c + 1) % cols;
            m.add_face(
                smallvec![front[r][c], front[r][cn], front[r + 1][cn], front[r + 1][c]],
                op_id,
                Some("front"),
            );
            m.add_face(
                smallvec![back[r][c], back[r + 1][c], back[r + 1][cn], back[r][cn]],
                op_id,
                Some("back"),
            );
        }
    }

    let last_r = rows - 1;
    for c in 0..n_u {
        let cn = (c + 1) % cols;
        m.add_face(
            smallvec![front[0][c], back[0][c], back[0][cn], front[0][cn]],
            op_id,
            Some("rim"),
        );
        m.add_face(
            smallvec![front[last_r][c], front[last_r][cn], back[last_r][cn], back[last_r][c]],
            op_id,
            Some("rim"),
        );
    }

    if !wrap_u {
        let last_c = cols - 1;
        for r in 0..(rows - 1) {
            m.add_face(
                smallvec![front[r][0], front[r + 1][0], back[r + 1][0], back[r][0]],
                op_id,
                Some("rim"),
            );
            m.add_face(
                smallvec![front[r][last_c], back[r][last_c], back[r + 1][last_c], front[r + 1][last_c]],
                op_id,
                Some("rim"),
            );
        }
    }

    m.ensure_outward_winding();
    Ok(m)
}

/// Rings per pitch that `make_thread` keeps for the trapezoid profile.
pub const THREAD_RINGS_PER_PITCH: usize = 8;
/// Upper bound on thread rings (256 turns at full resolution; 2048 x 96 segs < 200k verts).
pub const THREAD_MAX_RINGS: usize = 2048;

/// Number of z rings `make_thread` uses: 8 per pitch, at least 8, at most `THREAD_MAX_RINGS`.
pub fn thread_ring_count(turns: f64) -> usize {
    ((turns * THREAD_RINGS_PER_PITCH as f64).ceil() as usize).clamp(8, THREAD_MAX_RINGS)
}

/// Watertight 3D-printable helical screw thread shaft aligned with Z (z in [0, pitch * turns]).
/// Uses smooth trapezoidal V-thread radial displacement with clean entry/exit runout tapers.
pub fn make_thread(
    r_minor: f64,
    r_major: f64,
    pitch: f64,
    turns: f64,
    segs_per_turn: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !r_minor.is_finite()
        || !r_major.is_finite()
        || r_minor <= 1e-5
        || r_major <= r_minor + 1e-5
    {
        return Err("thread requires finite 0 < r_minor < r_major".into());
    }
    if !pitch.is_finite() || !turns.is_finite() || pitch <= 1e-5 || turns <= 0.25 {
        return Err("thread requires finite pitch > 0 and turns > 0.25".into());
    }
    if !(pitch * turns).is_finite() || pitch * turns > 1e9 || r_major > 1e9 {
        return Err("thread dimensions exceed finite geometric bounds".into());
    }
    let segs = segs_per_turn.clamp(12, 96);
    let height = pitch * turns;
    // Keep 8 rings per pitch for any length (the old cap of 128 rings aliased the helix past 16 turns).
    let n_rings = thread_ring_count(turns);
    let depth = r_major - r_minor;

    let mut m = PolyMesh::new();
    let mut rings = Vec::with_capacity(n_rings + 1);
    for ir in 0..=n_rings {
        let u = (ir as f64) / (n_rings as f64);
        let z = u * height;
        // Smooth entry/exit thread fade over first & last 0.35 pitch so end caps stay exact circles
        let fade_lo = (z / (0.35 * pitch)).clamp(0.0, 1.0);
        let fade_hi = ((height - z) / (0.35 * pitch)).clamp(0.0, 1.0);
        let fade = fade_lo.min(fade_hi);

        let mut ring = Vec::with_capacity(segs);
        for j in 0..segs {
            let frac = (j as f64) / (segs as f64);
            let a = 2.0 * PI * frac;
            let phase = ((z / pitch) - frac).rem_euclid(1.0);
            // Crisp ISO-style trapezoidal thread profile: root flat -> flank -> crest flat -> flank
            let wave = if phase < 0.12 {
                0.0
            } else if phase < 0.44 {
                (phase - 0.12) / 0.32
            } else if phase < 0.56 {
                1.0
            } else if phase < 0.88 {
                1.0 - (phase - 0.56) / 0.32
            } else {
                0.0
            };
            let r = r_minor + depth * wave * fade;
            let (s, c) = a.sin_cos();
            ring.push(m.add_vert(Vec3::new(r * c, r * s, z)));
        }
        rings.push(ring);
    }

    for ir in 0..n_rings {
        for j in 0..segs {
            let nj = (j + 1) % segs;
            m.add_face(
                smallvec![rings[ir][j], rings[ir][nj], rings[ir + 1][nj], rings[ir + 1][j]],
                op_id,
                Some("thread"),
            );
        }
    }
    let bot_rev: smallvec::SmallVec<[usize; 4]> = rings[0].iter().rev().copied().collect();
    m.add_face(bot_rev, op_id, Some("bottom"));
    let top_f: smallvec::SmallVec<[usize; 4]> = rings
        .last()
        .expect("loft produces at least two rings")
        .iter()
        .copied()
        .collect();
    m.add_face(top_f, op_id, Some("top"));
    m.ensure_outward_winding();
    Ok(m)
}

/// Sweep an arbitrary closed 2D cross-section polygon along a 3D polyline using twist-free
/// parallel transport frames and miter joints (ideal for I-beams, channels, gaskets, rails, handles).
pub fn make_sweep(
    profile_2d: &[(f64, f64)],
    path: &[Vec3],
    closed: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if profile_2d.len() < 3 {
        return Err("sweep requires a 2D profile with at least 3 points".into());
    }
    if path.len() < 2 {
        return Err("sweep requires a 3D path with at least 2 points".into());
    }
    if profile_2d
        .iter()
        .any(|&(x, y)| !x.is_finite() || !y.is_finite())
    {
        return Err("sweep profile contains non-finite coordinates".into());
    }
    if path.iter().any(|p| !p.is_finite()) {
        return Err("sweep path contains non-finite coordinates".into());
    }
    // Ensure CCW profile in 2D
    let mut area2 = 0.0;
    let np = profile_2d.len();
    for i in 0..np {
        let (x0, y0) = profile_2d[i];
        let (x1, y1) = profile_2d[(i + 1) % np];
        area2 += x0 * y1 - x1 * y0;
    }
    if !area2.is_finite() || area2.abs() <= 1e-12 {
        return Err("sweep requires a non-degenerate 2D profile with non-zero area".into());
    }
    let prof: Vec<(f64, f64)> = if area2 < 0.0 {
        profile_2d.iter().rev().copied().collect()
    } else {
        profile_2d.to_vec()
    };

    let n = path.len();
    let mut m = PolyMesh::new();
    let rings = add_sweep_rings(&mut m, path, closed, Vec3::Z, "sweep", &|_| prof.clone())?;
    let (along, around) = (path_lengths(path, closed), loop_lengths(&prof));

    let seg_count = if closed { n } else { n - 1 };
    for i in 0..seg_count {
        let ni = (i + 1) % n;
        for j in 0..np {
            let nj = (j + 1) % np;
            let fi = m.add_face(
                smallvec![rings[i][j], rings[ni][j], rings[ni][nj], rings[i][nj]],
                op_id,
                Some("sweep"),
            );
            m.faces[fi].uvs = wall_uvs(&along, &around, i, j);
        }
    }
    if !closed {
        let start_cap: smallvec::SmallVec<[usize; 4]> = rings[0].iter().copied().collect();
        m.add_face(start_cap, op_id, Some("cap_start"));
        let end_cap: smallvec::SmallVec<[usize; 4]> = rings[n - 1].iter().rev().copied().collect();
        m.add_face(end_cap, op_id, Some("cap_end"));
    }
    m.ensure_outward_winding();
    Ok(m)
}

/// Watertight 3D extruded block-stroke typography centered in XY, resting on z in [0, depth].
/// Supports A-Z, 0-9, '-', '.', '_', ':' and spaces for embossed/debossed CAD labels.
/// A closed 2D outline.
type Loop2 = Vec<(f64, f64)>;

/// Smooth outlines of a 5x7 glyph in cell units (pixel (col, row) covers [col, col+1] x
/// [6-row, 7-row]): each filled pixel adds a gaussian blob, the outline is the 0.5 level found by
/// marching squares (4 samples per cell). Returns (outer loop, holes) per connected piece.
fn glyph_outlines(rows: [u8; 7]) -> Vec<(Loop2, Vec<Loop2>)> {
    use std::collections::HashMap;
    const S: usize = 4;
    let h = 1.0 / S as f64;
    let (nx, ny) = (7 * S, 9 * S); // samples cover [-1, 6] x [-1, 8]
    let centres: Vec<(f64, f64)> = (0..7)
        .flat_map(|ry| (0..5).filter(move |c| (rows[ry] >> (4 - c)) & 1 == 1).map(move |c| (c as f64 + 0.5, (6 - ry) as f64 + 0.5)))
        .collect();
    let at = |i: usize, j: usize| (-1.0 + i as f64 * h, -1.0 + j as f64 * h);
    let field = |(x, y): (f64, f64)| centres.iter().map(|c| (-((x - c.0).powi(2) + (y - c.1).powi(2)) / 0.405).exp()).sum::<f64>() - 0.5;
    let f: Vec<Vec<f64>> = (0..=nx).map(|i| (0..=ny).map(|j| field(at(i, j))).collect()).collect();
    // edge key: (i, j, 0) from (i, j) to (i+1, j), (i, j, 1) from (i, j) to (i, j+1)
    let cross = |e: (usize, usize, usize)| {
        let (a, b) = if e.2 == 0 { ((e.0, e.1), (e.0 + 1, e.1)) } else { ((e.0, e.1), (e.0, e.1 + 1)) };
        let (fa, fb) = (f[a.0][a.1], f[b.0][b.1]);
        let t = fa / (fa - fb);
        let (pa, pb) = (at(a.0, a.1), at(b.0, b.1));
        (pa.0 + t * (pb.0 - pa.0), pa.1 + t * (pb.1 - pa.1))
    };
    type Edge = (usize, usize, usize);
    let mut nb: HashMap<Edge, Vec<Edge>> = HashMap::new();
    for i in 0..nx {
        for j in 0..ny {
            let inside = [f[i][j] > 0.0, f[i + 1][j] > 0.0, f[i + 1][j + 1] > 0.0, f[i][j + 1] > 0.0];
            // edges in corner order: bottom, right, top, left; corner c sits between edges c-1 and c
            let edges = [(i, j, 0), (i + 1, j, 1), (i, j + 1, 0), (i, j, 1)];
            let crossed: Vec<usize> = (0..4).filter(|&e| inside[e] != inside[(e + 1) % 4]).collect();
            let mut pairs: Vec<(usize, usize)> = Vec::new();
            if crossed.len() == 2 {
                pairs.push((crossed[0], crossed[1]));
            } else if crossed.len() == 4 {
                // saddle: cut off the two corners whose side differs from the square's centre
                let centre = (f[i][j] + f[i + 1][j] + f[i + 1][j + 1] + f[i][j + 1]) / 4.0 > 0.0;
                for (c, &ins) in inside.iter().enumerate() {
                    if ins != centre {
                        pairs.push(((c + 3) % 4, c));
                    }
                }
            }
            for (a, b) in pairs {
                nb.entry(edges[a]).or_default().push(edges[b]);
                nb.entry(edges[b]).or_default().push(edges[a]);
            }
        }
    }
    let mut keys: Vec<_> = nb.keys().copied().collect();
    keys.sort_unstable();
    let mut seen = std::collections::HashSet::new();
    let mut loops: Vec<Vec<(f64, f64)>> = Vec::new();
    for start in keys {
        if !seen.insert(start) {
            continue;
        }
        let (mut prev, mut cur) = (start, start);
        let mut lp = vec![cross(start)];
        loop {
            let next = nb[&cur].iter().copied().find(|&n| n != prev && (n == start || !seen.contains(&n)));
            match next {
                Some(n) if n == start => break,
                Some(n) => {
                    seen.insert(n);
                    lp.push(cross(n));
                    prev = cur;
                    cur = n;
                }
                None => break,
            }
        }
        if lp.len() >= 3 {
            loops.push(lp);
        }
    }
    let inside = |p: (f64, f64), l: &[(f64, f64)]| {
        let mut c = false;
        for k in 0..l.len() {
            let (a, b) = (l[k], l[(k + 1) % l.len()]);
            if (a.1 > p.1) != (b.1 > p.1) && p.0 < a.0 + (p.1 - a.1) * (b.0 - a.0) / (b.1 - a.1) {
                c = !c;
            }
        }
        c
    };
    let parents: Vec<Vec<usize>> = (0..loops.len()).map(|a| (0..loops.len()).filter(|&b| b != a && inside(loops[a][0], &loops[b])).collect()).collect();
    let mut pieces = Vec::new();
    for (a, pa) in parents.iter().enumerate() {
        if pa.len() % 2 == 0 {
            let holes = (0..loops.len()).filter(|&b| parents[b].len() == pa.len() + 1 && parents[b].contains(&a)).map(|b| loops[b].clone()).collect();
            pieces.push((loops[a].clone(), holes));
        }
    }
    pieces
}

pub fn make_text_3d(text: &str, height: f64, depth: f64, op_id: u32) -> Result<PolyMesh, String> {
    if text.trim().is_empty() {
        return Err("text3d requires non-empty text".into());
    }
    if text.chars().count() > 64 {
        return Err("text3d exceeds maximum of 64 characters".into());
    }
    if !height.is_finite() || !depth.is_finite() || height <= 1e-5 || depth <= 1e-5 {
        return Err("text3d height and depth must be positive".into());
    }
    let glyph = |ch: char| -> [u8; 7] {
        match ch.to_ascii_uppercase() {
            'A' => [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
            'B' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
            'C' => [0b01111, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b01111],
            'D' => [0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11110],
            'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
            'F' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
            'G' => [0b01111, 0b10000, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110],
            'H' => [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
            'I' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b11111],
            'J' => [0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100],
            'K' => [0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001],
            'L' => [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
            'M' => [0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001],
            'N' => [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001],
            'O' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
            'P' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000],
            'Q' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101],
            'R' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
            'S' => [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
            'T' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
            'U' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
            'V' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
            'W' => [0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001],
            'X' => [0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001],
            'Y' => [0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100],
            'Z' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111],
            '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
            '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
            '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
            '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
            '4' => [0b10010, 0b10010, 0b10010, 0b11111, 0b00010, 0b00010, 0b00010],
            '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
            '6' => [0b01110, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b01110],
            '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
            '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
            '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110],
            '-' => [0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
            '.' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b01100],
            '_' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b11111],
            ':' => [0b00000, 0b00100, 0b00100, 0b00000, 0b00100, 0b00100, 0b00000],
            '/' => [0b00001, 0b00010, 0b00010, 0b00100, 0b01000, 0b01000, 0b10000],
            '\\' => [0b10000, 0b01000, 0b01000, 0b00100, 0b00010, 0b00010, 0b00001],
            '+' => [0b00000, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00000],
            '=' => [0b00000, 0b00000, 0b11111, 0b00000, 0b11111, 0b00000, 0b00000],
            '(' => [0b00010, 0b00100, 0b01000, 0b01000, 0b01000, 0b00100, 0b00010],
            ')' => [0b01000, 0b00100, 0b00010, 0b00010, 0b00010, 0b00100, 0b01000],
            '[' => [0b01110, 0b01000, 0b01000, 0b01000, 0b01000, 0b01000, 0b01110],
            ']' => [0b01110, 0b00010, 0b00010, 0b00010, 0b00010, 0b00010, 0b01110],
            '<' => [0b00010, 0b00100, 0b01000, 0b10000, 0b01000, 0b00100, 0b00010],
            '>' => [0b01000, 0b00100, 0b00010, 0b00001, 0b00010, 0b00100, 0b01000],
            ',' => [0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b00100, 0b01000],
            ';' => [0b00000, 0b01100, 0b01100, 0b00000, 0b01100, 0b00100, 0b01000],
            '!' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00000, 0b00100],
            '?' => [0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b00000, 0b00100],
            '%' => [0b11001, 0b11010, 0b00010, 0b00100, 0b01000, 0b01011, 0b10011],
            '#' => [0b01010, 0b01010, 0b11111, 0b01010, 0b11111, 0b01010, 0b01010],
            '*' => [0b00000, 0b00100, 0b10101, 0b01110, 0b10101, 0b00100, 0b00000],
            '&' => [0b01100, 0b10010, 0b10100, 0b01000, 0b10101, 0b10010, 0b01101],
            '@' => [0b01110, 0b10001, 0b10111, 0b10101, 0b10111, 0b10000, 0b01110],
            '$' => [0b00100, 0b01111, 0b10100, 0b01110, 0b00101, 0b11110, 0b00100],
            '|' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
            '\'' => [0b00100, 0b00100, 0b01000, 0b00000, 0b00000, 0b00000, 0b00000],
            '"' => [0b01010, 0b01010, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000],
            _ => [0; 7],
        }
    };

    let chars: Vec<char> = text.chars().collect();
    // A character outside the built-in 5x7 font would render as a blank cell: refuse it by name
    // instead of silently dropping part of the text.
    let mut unsupported: Vec<char> = Vec::new();
    for &ch in &chars {
        if ch != ' ' && glyph(ch) == [0; 7] && !unsupported.contains(&ch) {
            unsupported.push(ch);
        }
    }
    if !unsupported.is_empty() {
        let list: Vec<String> = unsupported
            .iter()
            .map(|c| {
                if c.is_control() {
                    format!("'{}'", c.escape_default())
                } else {
                    format!("'{c}'")
                }
            })
            .collect();
        return Err(format!(
            "text3d: unsupported character(s) {} (the built-in font has A-Z, 0-9, space and the ASCII signs - . _ : / \\ + = ( ) [ ] < > , ; ! ? % # * & @ $ | ' \" only)",
            list.join(" ")
        ));
    }
    let cell = height / 7.0;
    let pitch_x = cell * 6.0;
    let total_w = (chars.len() as f64) * pitch_x - cell;
    let x_off = -0.5 * total_w;
    let y_off = -0.5 * height;

    // Each glyph is the smooth outline around its 5x7 pixels (a soft blob per pixel, contoured),
    // extruded with its counters as holes: strokes and diagonals read as letters at any size
    // instead of stair-stepped bars. Scaled so a full-height glyph spans exactly `height`.
    let (ext_lo, ext_hi) = glyph_outlines(glyph('I'))
        .iter()
        .flat_map(|(o, _)| o.iter().map(|p| p.1))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), y| (l.min(y), h.max(y)));
    let k = height / (ext_hi - ext_lo);
    let mut out = PolyMesh::new();
    for (ci, &ch) in chars.iter().enumerate() {
        let gx = x_off + (ci as f64) * pitch_x;
        let to_world = |l: &[(f64, f64)]| -> Vec<(f64, f64)> {
            l.iter().map(|&(x, y)| (gx + 2.5 * cell + (x - 2.5) * k, y_off + (y - ext_lo) * k)).collect()
        };
        for (outer, holes) in glyph_outlines(glyph(ch)) {
            let holes: Vec<Vec<(f64, f64)>> = holes.iter().map(|h| to_world(h)).collect();
            out.append_mesh(&crate::curves::make_extrude_2d_with_holes(&to_world(&outer), &holes, 0.0, depth, op_id)?);
        }
    }
    if out.faces.is_empty() {
        return Err("text3d produced no visible glyphs".into());
    }
    out.tag_all_faces("text");
    Ok(out)
}

/// Watertight involute-approximated metric spur gear aligned with Z, centered at origin
/// (`z in [-height/2, +height/2]`), with tooth 0 centered on the +X axis (angle 0).
///
/// Two meshing gears of the same `module` with tooth counts `z1` and `z2` placed at center
/// distance `module * (z1 + z2) / 2` (with gear 2 rotated by `180 / z2` deg for even `z2`)
/// mesh cleanly with positive clearance.
pub fn make_gear(
    teeth: usize,
    module: f64,
    height: f64,
    pressure_angle_deg: f64,
    bore: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !(4..=200).contains(&teeth) {
        return Err(format!("gear: teeth must be in 4..=200 (got {teeth})"));
    }
    if !module.is_finite() || module <= 1e-6 {
        return Err(format!("gear: module must be finite and > 0 (got {module})"));
    }
    if !height.is_finite() || height <= 1e-6 {
        return Err(format!("gear: height must be finite and > 0 (got {height})"));
    }
    if !pressure_angle_deg.is_finite() || !(5.0..=45.0).contains(&pressure_angle_deg) {
        return Err(format!(
            "gear: pressure_angle must be in 5..=45 degrees (got {pressure_angle_deg})"
        ));
    }
    if !bore.is_finite() || bore < 0.0 {
        return Err(format!("gear: bore radius must be finite and >= 0 (got {bore})"));
    }

    let z = teeth as f64;
    let rp = module * z * 0.5;
    let addendum = module;
    let dedendum = 1.25 * module;
    let ra = rp + addendum;
    let rf = (rp - dedendum).max(0.1 * rp);
    let alpha = pressure_angle_deg.to_radians();
    let rb = rp * alpha.cos();

    if bore > 0.0 && bore >= rf - 1e-4 {
        return Err(format!(
            "gear: bore radius ({bore:.4}) must be smaller than root radius ({rf:.4})"
        ));
    }

    let inv_p = alpha.tan() - alpha;
    // Standard circumferential backlash per gear (~0.04 * module) ensures meshing teeth clear cleanly.
    let backlash_half_ang = (0.04 * module) / (2.0 * rp);
    let half_tooth_ang = (PI / (2.0 * z)) - backlash_half_ang;
    let half_pitch = PI / z;
    let max_half_ang = half_pitch * 0.92;
    let min_tip_ang = (half_pitch * 0.06).min(0.01);

    let inv_at_r = |r: f64| -> f64 {
        if r <= rb {
            0.0
        } else {
            let phi = (rb / r).clamp(-1.0, 1.0).acos();
            phi.tan() - phi
        }
    };
    let raw_half_ang = |r: f64| -> f64 { half_tooth_ang + inv_p - inv_at_r(r) };

    let r_start = rb.max(rf);
    // Truncate tip radius if flanks would otherwise cross (extreme low-tooth / high-pressure-angle gears).
    let r_tip = if raw_half_ang(ra) >= min_tip_ang {
        ra
    } else {
        let mut lo = r_start;
        let mut hi = ra;
        for _ in 0..24 {
            let mid = 0.5 * (lo + hi);
            if raw_half_ang(mid) >= min_tip_ang {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        lo
    };

    let has_root_step = rf < rb - 1e-6 * module;
    let n_flank: usize = if teeth <= 64 { 4 } else { 3 };
    let mut flank_samples: Vec<(f64, f64)> = Vec::with_capacity(n_flank);
    for j in 0..n_flank {
        let t = (j as f64) / ((n_flank - 1) as f64);
        let r = r_start + t * (r_tip - r_start);
        let ang = raw_half_ang(r).clamp(min_tip_ang, max_half_ang);
        flank_samples.push((r, ang));
    }
    let root_ang = flank_samples[0].1;
    let tip_ang = flank_samples[n_flank - 1].1;
    // Only emit arc midpoints when arc curvature clearly exceeds self-intersection plane_eps (1e-7 * scale).
    let emit_valley_mid = (half_pitch - root_ang) > 0.015;
    let emit_tip_mid = tip_ang > 0.015;
    let pts_per_tooth = (if emit_valley_mid { 1 } else { 0 })
        + (if has_root_step { 2 } else { 0 })
        + 2 * n_flank
        + (if emit_tip_mid { 1 } else { 0 });
    let mut profile: Vec<(f64, f64)> = Vec::with_capacity(teeth * pts_per_tooth);

    for k in 0..teeth {
        let theta_c = 2.0 * PI * (k as f64) / z;
        // Valley midpoint on root circle (when wide enough to avoid near-collinear slivers)
        if emit_valley_mid {
            let (sv, cv) = (theta_c - half_pitch).sin_cos();
            profile.push((rf * cv, rf * sv));
        }

        // Lower root corner (when root circle lies below base circle)
        if has_root_step {
            let (sr, cr) = (theta_c - root_ang).sin_cos();
            profile.push((rf * cr, rf * sr));
        }

        // Lower involute flank (from r_start up to r_tip)
        for &(r, ang) in &flank_samples {
            let (s, c) = (theta_c - ang).sin_cos();
            profile.push((r * c, r * s));
        }

        // Tip midpoint (places tooth 0 tip cleanly at (r_tip, 0) on +X when arc is wide enough)
        if emit_tip_mid {
            let (st, ct) = theta_c.sin_cos();
            profile.push((r_tip * ct, r_tip * st));
        }

        // Upper involute flank (from r_tip down to r_start)
        for &(r, ang) in flank_samples.iter().rev() {
            let (s, c) = (theta_c + ang).sin_cos();
            profile.push((r * c, r * s));
        }

        // Upper root corner
        if has_root_step {
            let (sr, cr) = (theta_c + root_ang).sin_cos();
            profile.push((rf * cr, rf * sr));
        }
    }

    let hz = height * 0.5;
    if bore > 0.0 {
        let bore_segs = 32usize;
        let mut hole = Vec::with_capacity(bore_segs);
        for i in 0..bore_segs {
            let a = 2.0 * PI * (i as f64) / (bore_segs as f64);
            let (s, c) = a.sin_cos();
            hole.push((bore * c, bore * s));
        }
        crate::curves::make_extrude_2d_with_holes(&profile, &[hole], -hz, hz, op_id)
    } else {
        make_extrude_2d(&profile, -hz, hz, op_id)
    }
}

/// A turn with cos(turn / 2) below this doubles back on itself: its miter would be over a million
/// times the cross-section, too long for the self-intersection test (tolerance 1e-7 of the part's
/// size) to still resolve the cross-section.
const MIN_MITER_COS: f64 = 1e-6;

/// Adds the cross-section rings of a polyline sweep with miter joints to `m` and returns their
/// vertex indices, one ring per path point (shared by `make_tube`, `make_sweep` and
/// `curves::make_sweep_advanced`). `section(i)` is the 2D cross-section at path point `i`; `path`
/// has at least 2 points.
///
/// Each segment carries a frame, turned from the previous segment's by the minimal rotation between
/// their directions, so a straight run never twists, even on a non-planar path. The first frame is
/// built for the direction at point 0 (the first segment of an open path, `p[1] - p[n-1]` on a
/// closed one): its normal is `direction x up`, or `direction x X` within about 26 degrees of the
/// `up` axis. At a turn the ring lies on the miter plane, through the point and normal to the
/// bisector of the two segment directions: each cross-section point is placed in its segment's
/// frame and slid along the segment onto that plane. Both runs then keep their exact cross-section
/// up to the joint and meet in the same ring, which is stretched by 1 / cos(turn / 2) across the
/// bend.
///
/// Errors name what cannot be built instead of returning a folded solid: a duplicate point, a turn
/// that doubles back (it has no miter plane), and a segment too short for the miters at its ends.
/// Where a tube of `radius` along `points` most likely meets itself: the two non-adjacent
/// segments closest together when they pass within the diameter (coils of a helix), else the
/// sharpest turn.
fn tube_clash(points: &[Vec3], closed: bool, radius: f64) -> String {
    let n = points.len();
    let seg_count = if closed { n } else { n.saturating_sub(1) };
    let seg = |i: usize| (points[i], points[(i + 1) % n]);
    let mut best: Option<(f64, usize, usize)> = None;
    for i in 0..seg_count {
        for k in i + 2..seg_count {
            if closed && i == 0 && k + 1 == seg_count {
                continue; // neighbours across the closing point
            }
            let ((a0, a1), (b0, b1)) = (seg(i), seg(k));
            let d = segment_distance(a0, a1, b0, b1);
            if best.is_none_or(|b| d < b.0) {
                best = Some((d, i, k));
            }
        }
    }
    if let Some((d, i, k)) = best.filter(|b| b.0 < 2.0 * radius) {
        let p = points[k];
        return format!(
            "segments {i} and {k} (near ({:.3}, {:.3}, {:.3})) pass {d:.3} apart, less than the diameter {:.3}",
            p.x,
            p.y,
            p.z,
            2.0 * radius
        );
    }
    // the sharpest turn: its inner side folds when the bend is tighter than the radius
    let mut sharp: Option<(f64, usize)> = None;
    for i in 1..n.saturating_sub(1) {
        let (a, b) = ((points[i] - points[i - 1]).normalized(), (points[i + 1] - points[i]).normalized());
        let turn = a.dot(b).clamp(-1.0, 1.0).acos().to_degrees();
        if sharp.is_none_or(|s| turn > s.0) {
            sharp = Some((turn, i));
        }
    }
    match sharp {
        Some((t, i)) => {
            let p = points[i];
            format!(
                "sharpest turn {t:.0} degrees at point {i} ({:.3}, {:.3}, {:.3}), tighter than radius {radius} allows",
                p.x, p.y, p.z
            )
        }
        None => format!("the path folds back or turns tighter than radius {radius} allows"),
    }
}

/// Shortest distance between segments `a0 a1` and `b0 b1`.
fn segment_distance(a0: Vec3, a1: Vec3, b0: Vec3, b1: Vec3) -> f64 {
    let (u, v, w) = (a1 - a0, b1 - b0, a0 - b0);
    let (a, b, c, d, e) = (u.dot(u), u.dot(v), v.dot(v), u.dot(w), v.dot(w));
    let den = a * c - b * b;
    let mut s = if den > 1e-18 { ((b * e - c * d) / den).clamp(0.0, 1.0) } else { 0.0 };
    let mut t = if c > 1e-18 { (b * s + e) / c } else { 0.0 };
    if t < 0.0 {
        t = 0.0;
        s = if a > 1e-18 { (-d / a).clamp(0.0, 1.0) } else { 0.0 };
    } else if t > 1.0 {
        t = 1.0;
        s = if a > 1e-18 { ((b - d) / a).clamp(0.0, 1.0) } else { 0.0 };
    }
    ((a0 + u * s) - (b0 + v * t)).len()
}

pub(crate) fn add_sweep_rings(
    m: &mut PolyMesh,
    path: &[Vec3],
    closed: bool,
    up: Vec3,
    what: &str,
    section: &dyn Fn(usize) -> Vec<(f64, f64)>,
) -> Result<Vec<Vec<usize>>, String> {
    let n = path.len();
    let seg_count = if closed { n } else { n - 1 };
    let mut dirs = Vec::with_capacity(seg_count);
    for k in 0..seg_count {
        let d = (path[(k + 1) % n] - path[k]).normalized();
        if d.len_sq() < 1e-12 {
            return Err(format!("{what} path contains duplicate adjacent points"));
        }
        dirs.push(d);
    }
    // `normal` turned by the minimal rotation from direction `from` to `to` (None if parallel).
    let turn = |normal: Vec3, from: Vec3, to: Vec3| {
        let axis = from.cross(to);
        let sin_a = axis.len();
        let angle = sin_a.atan2(from.dot(to).clamp(-1.0, 1.0));
        (sin_a > 1e-9).then(|| rodrigues(normal, axis / sin_a, angle).normalized())
    };
    // The first frame is built for the direction at point 0 and turned onto the first segment. On a
    // closed path that direction is `p[1] - p[n-1]`, which keeps the profile's roll against the loop.
    let seed = if closed { (path[1] - path[n - 1]).normalized() } else { dirs[0] };
    let seed = if seed.len_sq() < 1e-12 { dirs[0] } else { seed };
    let mut normal = if seed.dot(up).abs() < 0.9 {
        seed.cross(up).normalized()
    } else {
        seed.cross(Vec3::X).normalized()
    };
    normal = turn(normal, seed, dirs[0]).unwrap_or(normal);
    let mut binormal = dirs[0].cross(normal).normalized();
    let mut frames = Vec::with_capacity(seg_count);
    frames.push((normal, binormal));
    for k in 1..seg_count {
        if let Some(turned) = turn(normal, dirs[k - 1], dirs[k]) {
            normal = turned;
            binormal = dirs[k].cross(normal).normalized();
        }
        frames.push((normal, binormal));
    }

    let mut rings: Vec<Vec<Vec3>> = Vec::with_capacity(n);
    for (i, &origin) in path.iter().enumerate() {
        // The ring comes from the segment leaving the point; an open path's last point has none.
        let k = if closed || i + 1 < n { i } else { i - 1 };
        let incoming = if closed {
            Some(dirs[(i + n - 1) % n])
        } else if i > 0 && i + 1 < n {
            Some(dirs[i - 1])
        } else {
            None
        };
        let mut miter = None;
        if let Some(d_in) = incoming {
            let bisector = d_in + dirs[k];
            if 0.5 * bisector.len() < MIN_MITER_COS {
                return Err(format!(
                    "{what}: path turns back on itself at ({}, {}, {}): a 180-degree turn has no miter joint (widen the U-turn with an extra point)",
                    origin.x, origin.y, origin.z
                ));
            }
            if d_in.cross(dirs[k]).len() > 1e-9 {
                miter = Some(bisector.normalized());
            }
        }
        let (normal, binormal, dir) = (frames[k].0, frames[k].1, dirs[k]);
        let ring = section(i).into_iter().map(|(x, y)| match miter {
            None => origin + normal * x + binormal * y,
            Some(plane) => {
                let o = normal * x + binormal * y;
                origin + o - dir * (o.dot(plane) / dir.dot(plane))
            }
        });
        rings.push(ring.collect());
    }

    // A miter that reaches past the far end of its segment makes some cross-section point run
    // backwards along the segment, folding the solid over itself between two rings. The
    // triangle-pair self-intersection test can miss such a fold, so it is refused here.
    for k in 0..seg_count {
        let (a, b) = (path[k], path[(k + 1) % n]);
        let min_run = 1e-9 * (b - a).len();
        if rings[k].iter().zip(&rings[(k + 1) % n]).any(|(p, q)| (*q - *p).dot(dirs[k]) <= min_run) {
            return Err(format!(
                "{what}: the segment from ({}, {}, {}) to ({}, {}, {}) is too short for the miter joints at its ends, so the sweep self-intersects (lengthen it, soften the turn or shrink the cross-section)",
                a.x, a.y, a.z, b.x, b.y, b.z
            ));
        }
    }
    Ok(rings.into_iter().map(|ring| ring.into_iter().map(|p| m.add_vert(p)).collect()).collect())
}

fn rodrigues(v: Vec3, axis: Vec3, angle: f64) -> Vec3 {
    let (s, c) = angle.sin_cos();
    v * c + axis.cross(v) * s + axis * (axis.dot(v) * (1.0 - c))
}
