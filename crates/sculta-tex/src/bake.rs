//! GLB baking: turns the textured materials of a Sculta GLB (`extras.sculta_tex`, metric
//! `TEXCOORD_0`, `_INST`) into embedded PBR images. Port of forma-tex `apply`.
use crate::glb::{Glb, PrimRef, CLAMP_TO_EDGE, REPEAT};
use crate::output::{self, Images};
use crate::parse::Value;
use crate::uvgen;
use rayon::prelude::*;
use sculta_core::{TexRef, TexVal};
use std::collections::HashMap;
use std::path::Path;
use std::time::Instant;

/// Instance order of a material (GLB Y-up):
/// - default: sort by x, then z, then y (within a tolerance);
/// - `"x"`, `"-z"`, `"xz"`...: signed axes; the LAST axis is the primary key
///   (`"xz"` = rows by increasing z, then increasing x within each row);
/// - `"angle"`: θ = atan2(-(z - cz), x - cx) wrapped to [0, 2π), (cx, cz) = mean of the
///   centres; 0 on +X, increasing counter-clockwise seen from above. `"-angle"`: clockwise.
#[derive(Clone, Debug, PartialEq)]
pub struct Order {
    pub text: String,
    kind: OrderKind,
}

impl Default for Order {
    fn default() -> Order {
        Order {
            text: "x,z,y (default)".into(),
            kind: OrderKind::Default,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
enum OrderKind {
    #[default]
    Default,
    Angle(bool),
    Axes(Vec<(usize, f64)>),
}

pub fn parse_order(s: &str) -> Result<Order, String> {
    let t = s.trim();
    let kind = match t {
        "" | "default" => OrderKind::Default,
        "angle" => OrderKind::Angle(false),
        "-angle" => OrderKind::Angle(true),
        _ => {
            let mut axes = vec![];
            let mut sign = 1.0;
            for ch in t.chars() {
                match ch {
                    '-' => sign = -1.0,
                    '+' => sign = 1.0,
                    'x' | 'y' | 'z' => {
                        axes.push(((ch as u8 - b'x') as usize, sign));
                        sign = 1.0;
                    }
                    _ => {
                        return Err(format!(
                            "unknown order '{s}' (angle, -angle, x, -x, y, z, xz, x-z...)"
                        ));
                    }
                }
            }
            if axes.is_empty() {
                return Err(format!("order '{s}': no axis"));
            }
            OrderKind::Axes(axes)
        }
    };
    Ok(Order {
        text: if kind == OrderKind::Default {
            "x,z,y (default)".into()
        } else {
            t.to_string()
        },
        kind,
    })
}

/// Integer rank of each value: sorted values closer than `tol` share the same rank
/// (stable sort key, robust to numerical noise).
fn axis_ranks(vals: &[f64], tol: f64) -> Vec<f64> {
    let mut idx: Vec<usize> = (0..vals.len()).collect();
    idx.sort_by(|&a, &b| vals[a].total_cmp(&vals[b]));
    let mut out = vec![0.0; vals.len()];
    let mut rank = 0.0;
    for w in 0..idx.len() {
        if w > 0 && vals[idx[w]] - vals[idx[w - 1]] > tol {
            rank += 1.0;
        }
        out[idx[w]] = rank;
    }
    out
}

/// Index of each instance by `order`, after grouping instances whose centres are closer than
/// `group` metres in XZ (single linkage). Returns (index per instance, number of groups);
/// without grouping, each instance is its own group.
pub fn instance_indices(centers: &[[f32; 3]], order: &Order, group: f32) -> (Vec<usize>, usize) {
    let n = centers.len();
    // --- groups (union-find)
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(p: &mut [usize], mut a: usize) -> usize {
        while p[a] != a {
            p[a] = p[p[a]];
            a = p[a];
        }
        a
    }
    if group > 0.0 {
        let g2 = (group as f64).powi(2);
        for i in 0..n {
            for j in 0..i {
                let (dx, dz) = (
                    (centers[i][0] - centers[j][0]) as f64,
                    (centers[i][2] - centers[j][2]) as f64,
                );
                if dx * dx + dz * dz <= g2 {
                    let (a, b) = (find(&mut parent, i), find(&mut parent, j));
                    parent[a.max(b)] = a.min(b);
                }
            }
        }
    }
    let mut gid = vec![usize::MAX; n];
    let mut gof = vec![0usize; n];
    let mut sums: Vec<([f64; 3], f64)> = vec![];
    for i in 0..n {
        let r = find(&mut parent, i);
        if gid[r] == usize::MAX {
            gid[r] = sums.len();
            sums.push(([0.0; 3], 0.0));
        }
        gof[i] = gid[r];
        let s = &mut sums[gid[r]];
        for (acc, c) in s.0.iter_mut().zip(centers[i]) {
            *acc += c as f64;
        }
        s.1 += 1.0;
    }
    let gc: Vec<[f64; 3]> = sums
        .iter()
        .map(|(s, c)| [s[0] / c, s[1] / c, s[2] / c])
        .collect();
    let ng = gc.len();
    // --- sort keys
    let mut diag = 0.0f64;
    for d in 0..3 {
        let (lo, hi) = gc
            .iter()
            .fold((f64::MAX, f64::MIN), |(l, h), c| (l.min(c[d]), h.max(c[d])));
        if ng > 0 {
            diag += (hi - lo).powi(2);
        }
    }
    let tol = (1e-3 * diag.sqrt()).max(1e-5);
    let ranks: Vec<Vec<f64>> = (0..3)
        .map(|d| axis_ranks(&gc.iter().map(|c| c[d]).collect::<Vec<_>>(), tol))
        .collect();
    let mut keys: Vec<Vec<f64>> = vec![vec![]; ng];
    match &order.kind {
        OrderKind::Default => {}
        OrderKind::Angle(cw) => {
            let (cx, cz) = gc.iter().fold((0.0, 0.0), |(x, z), c| {
                (x + c[0] / ng as f64, z + c[2] / ng as f64)
            });
            for (k, c) in keys.iter_mut().zip(&gc) {
                let dz = if *cw { c[2] - cz } else { cz - c[2] };
                // small margin: an instance exactly on +X keeps index 0
                k.push((dz.atan2(c[0] - cx) + 1e-4).rem_euclid(std::f64::consts::TAU));
            }
        }
        OrderKind::Axes(axes) => {
            for (g, k) in keys.iter_mut().enumerate() {
                k.extend(axes.iter().rev().map(|&(a, sg)| sg * ranks[a][g]));
            }
        }
    }
    for (g, k) in keys.iter_mut().enumerate() {
        k.extend([ranks[0][g], ranks[2][g], ranks[1][g]]);
    }
    let mut sorted: Vec<usize> = (0..ng).collect();
    sorted.sort_by(|&a, &b| {
        keys[a]
            .iter()
            .zip(&keys[b])
            .map(|(x, y)| x.total_cmp(y))
            .find(|o| o.is_ne())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut index = vec![0usize; ng];
    for (i, &g) in sorted.iter().enumerate() {
        index[g] = i;
    }
    (gof.iter().map(|&g| index[g]).collect(), ng)
}

fn mul_p(m: &[f32; 16], p: [f32; 3]) -> [f32; 3] {
    [
        m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
        m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
        m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
    ]
}
fn mul_n(m: &[f32; 16], n: [f32; 3]) -> [f32; 3] {
    let v = [
        m[0] * n[0] + m[4] * n[1] + m[8] * n[2],
        m[1] * n[0] + m[5] * n[1] + m[9] * n[2],
        m[2] * n[0] + m[6] * n[1] + m[10] * n[2],
    ];
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-12);
    [v[0] / l, v[1] / l, v[2] / l]
}

fn q8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

fn png_bytes(w: u32, h: u32, ch: u8, data: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, w, h);
        e.set_color(match ch {
            1 => png::ColorType::Grayscale,
            4 => png::ColorType::Rgba,
            _ => png::ColorType::Rgb,
        });
        e.set_depth(png::BitDepth::Eight);
        e.set_compression(png::Compression::Fast);
        let mut w = e.write_header().map_err(|e| e.to_string())?;
        w.write_image_data(data).map_err(|e| e.to_string())?;
    }
    Ok(out)
}

fn jpeg_bytes(w: u32, h: u32, rgb: &[u8], q: u8) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let enc = jpeg_encoder::Encoder::new(&mut out, q);
    enc.encode(rgb, w as u16, h as u16, jpeg_encoder::ColorType::Rgb)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

/// 8-bit maps of a material (atlas or single tile).
struct Maps {
    w: u32,
    h: u32,
    base: Vec<u8>,
    orm: Vec<u8>,
    nrm: Vec<u8>,
}

impl Maps {
    fn new(w: u32, h: u32) -> Maps {
        let n = (w * h) as usize * 3;
        let mut nrm = vec![128u8; n];
        for p in nrm.chunks_mut(3) {
            p[2] = 255;
        }
        Maps {
            w,
            h,
            base: vec![0; n],
            orm: vec![255; n],
            nrm,
        }
    }
    /// Pastes a rendered texture at (x, y) with a `pad` margin replicating its edges.
    fn paste(&mut self, img: &Images, nrm: &[[f32; 3]], x: u32, y: u32, pad: u32) {
        let r = img.res as i64;
        for yy in -(pad as i64)..(r + pad as i64) {
            for xx in -(pad as i64)..(r + pad as i64) {
                let (dx, dy) = (x as i64 + xx, y as i64 + yy);
                if dx < 0 || dy < 0 || dx >= self.w as i64 || dy >= self.h as i64 {
                    continue;
                }
                let s = (yy.clamp(0, r - 1) * r + xx.clamp(0, r - 1)) as usize;
                let d = (dy as usize * self.w as usize + dx as usize) * 3;
                let b = img.base[s];
                self.base[d..d + 3].copy_from_slice(&[q8(b[0]), q8(b[1]), q8(b[2])]);
                self.orm[d..d + 3].copy_from_slice(&[255, q8(img.rough[s]), q8(img.metal[s])]);
                let n = nrm[s];
                self.nrm[d..d + 3].copy_from_slice(&[
                    q8(n[0] * 0.5 + 0.5),
                    q8(n[1] * 0.5 + 0.5),
                    q8(n[2] * 0.5 + 0.5),
                ]);
            }
        }
    }
}

/// Options of [`bake_glb`].
#[derive(Clone, Debug)]
pub struct BakeOpts {
    /// JPEG quality of the base colour image (1..=100).
    pub jpeg_quality: u8,
    /// The GLB is Y-up (Sculta default export); overridden by `asset.extras.sculta_yup` when
    /// present. `order=` axes are script axes (Z-up).
    pub yup: bool,
    /// Allow `tex="file.ftex"` sources (read under `base_dir`); inline sources always work.
    pub allow_fs: bool,
    /// Upper bound of the per-variant texture size in pixels (previews, tests).
    pub max_size: u32,
    /// When set, `.ftex` files must resolve (after canonicalisation) inside this directory,
    /// like `load()` with `--allow-import-dir` (`Scene::fs_import_root`).
    pub fs_root: Option<std::path::PathBuf>,
    /// Raise the `.ftex` header size (never a `mat(size=)`) so that text is legible and small
    /// labelled objects get enough pixels, see [`auto_size`].
    pub auto_size: bool,
}

/// Cap height in texture pixels the automatic size aims for, and below which the bake warns.
pub const TEXT_PX_TARGET: f32 = 16.0;
pub const TEXT_PX_MIN: f32 = 12.0;
/// Largest per-cell size the automatic increase reaches.
pub const AUTO_SIZE_MAX: u32 = 2048;
/// Texture pixels per metre of the largest face a non-tile texture is stretched on (1 px/mm).
const PX_PER_M: f32 = 1000.0;

/// Size (power of two, `size..=limit`, never below `size`) such that the smallest text, drawn
/// `text` of the image side tall, is at least [`TEXT_PX_TARGET`] pixels, and such that a face
/// `extent` metres long gets [`PX_PER_M`] (within 256..=2048). `None` / 0 = not applicable.
pub fn auto_size(size: u32, text: Option<f32>, extent: f32, limit: u32) -> u32 {
    let mut need = 0.0f32;
    if let Some(f) = text.filter(|f| *f > 0.0) {
        // 0.5 px of slack: a text already at 15.9 px does not double the texture
        need = (TEXT_PX_TARGET - 0.5) / f;
    }
    if extent > 0.0 {
        need = need.max((extent * PX_PER_M).clamp(256.0, 2048.0));
    }
    let mut s = size;
    while (s as f32) < need && s * 2 <= limit {
        s *= 2;
    }
    s
}

/// Probes the smallest text of compiled variants (cap height / image side) with a small render.
pub(crate) fn text_fraction(cs: &[crate::Compiled]) -> Option<f32> {
    cs.par_iter()
        .filter(|c| c.has_text)
        .filter_map(|c| {
            crate::render(c, 96, 1);
            c.text_px(1)
        })
        .reduce_with(f32::min)
}

pub(crate) fn text_warning(name: &str, px: f32) -> Option<String> {
    (px < TEXT_PX_MIN).then(|| {
        format!(
            "text in '{name}' is {px:.0} px tall (min {TEXT_PX_MIN:.0}) — raise size= or text size"
        )
    })
}

impl Default for BakeOpts {
    fn default() -> Self {
        BakeOpts {
            jpeg_quality: 90,
            yup: true,
            allow_fs: true,
            max_size: 4096,
            fs_root: None,
            auto_size: true,
        }
    }
}

/// What [`bake_glb`] did: one line per textured material.
#[derive(Clone, Debug, Default)]
pub struct Report {
    /// Number of materials that received textures.
    pub materials: usize,
    /// Total size of the embedded images in bytes.
    pub image_bytes: usize,
    /// Wall time in seconds.
    pub seconds: f32,
    /// One human-readable line per material.
    pub lines: Vec<String>,
    /// One line per material whose smallest text stays under [`TEXT_PX_MIN`] pixels.
    pub warnings: Vec<String>,
}

impl Report {
    /// One-line summary (`tex: 2 materials baked, 310 KB, 0.42 s (oak: ...; felt: ...)`),
    /// followed by one `WARN tex: ...` line per warning.
    pub fn summary(&self) -> String {
        let mut s = format!(
            "tex: {} material{} baked, {} KB, {:.2} s ({})",
            self.materials,
            if self.materials == 1 { "" } else { "s" },
            self.image_bytes / 1024,
            self.seconds,
            self.lines.join("; ")
        );
        for w in &self.warnings {
            s.push_str("\nWARN tex: ");
            s.push_str(w);
        }
        s
    }
}

/// `.ftex` source of a [`TexRef`]: inline when `src` contains `=`, else a `.ftex` file
/// resolved against `base_dir`, subject to `opts.allow_fs` and `opts.fs_root`.
pub fn load_source(tex: &TexRef, base_dir: &Path, opts: &BakeOpts) -> Result<String, String> {
    if tex.src.contains('=') {
        return Ok(tex.src.clone());
    }
    if !opts.allow_fs {
        return Err(format!(
            "tex=\"{}\": file access is disabled, use an inline source",
            tex.src
        ));
    }
    if !tex.src.to_ascii_lowercase().ends_with(".ftex") {
        return Err(format!(
            "tex=\"{}\": expected a .ftex path or an inline source (containing '=')",
            tex.src
        ));
    }
    let mut path = base_dir.join(&tex.src);
    if let Some(root) = &opts.fs_root {
        let root_c = std::fs::canonicalize(root)
            .map_err(|e| format!("invalid filesystem import root '{}': {e}", root.display()))?;
        path = std::fs::canonicalize(&path).map_err(|e| {
            format!(
                "tex=\"{}\": cannot resolve '{}': {e}",
                tex.src,
                path.display()
            )
        })?;
        if !path.starts_with(&root_c) {
            return Err(format!(
                "tex=\"{}\": path escapes allowed directory '{}'",
                tex.src,
                root.display()
            ));
        }
    }
    std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))
}

fn tex_value(v: &TexVal) -> Value {
    match v {
        TexVal::Num(x) => Value::Num(*x as f32),
        TexVal::Str(s) => Value::Str(s.clone()),
    }
}

/// Constant overrides (`TexRef.set`) as `.ftex` param values.
pub fn tex_set(tex: &TexRef) -> Vec<(String, Value)> {
    tex.set
        .iter()
        .map(|(k, v)| (k.clone(), tex_value(v)))
        .collect()
}

/// `order=` of a script (Z-up axes) as an [`Order`] in the Y-up frame used by [`instance_indices`]:
/// script `y` is glTF `-z`, script `z` is glTF `y`. `angle` is counter-clockwise seen from above.
pub fn script_order(s: &str) -> Result<Order, String> {
    let t = s.trim();
    if matches!(t, "" | "angle" | "-angle" | "default") {
        return parse_order(t);
    }
    let mut out = String::new();
    let mut neg = false;
    for ch in t.chars() {
        match ch {
            '-' => neg = true,
            '+' => neg = false,
            'x' | 'y' | 'z' => {
                let (axis, flip) = match ch {
                    'x' => ('x', false),
                    'y' => ('z', true),
                    _ => ('y', false),
                };
                if neg != flip {
                    out.push('-');
                }
                out.push(axis);
                neg = false;
            }
            _ => {
                return Err(format!(
                    "order=\"{s}\": unknown (use angle, -angle, x, -x, y, z, xz, x-y...)"
                ))
            }
        }
    }
    let mut o = parse_order(&out).map_err(|_| format!("order=\"{s}\": no axis"))?;
    o.text = t.to_string();
    Ok(o)
}

/// Corner geometry of one primitive of a textured material.
struct Geo {
    p: PrimRef,
    /// Local positions / normals per corner (3 per triangle).
    pc: Vec<[f32; 3]>,
    nc: Vec<[f32; 3]>,
    /// World positions / normals per corner.
    pcw: Vec<[f32; 3]>,
    ncw: Vec<[f32; 3]>,
    /// Metric UVs per corner, glTF convention (v down).
    uvc: Vec<[f32; 2]>,
    /// Global instance label per corner.
    lab: Vec<u32>,
    nv: usize,
}

/// (corner geometry, vertex positions, indices, instance id per vertex)
type RawGeo = (Geo, Vec<[f32; 3]>, Vec<u32>, Vec<u32>);

fn read_geo(glb: &Glb, p: PrimRef, world: &[[f32; 16]]) -> Result<RawGeo, String> {
    let (pos, nrm, idx) = glb.read_primitive(p)?;
    let at = &glb.json["meshes"][p.mesh]["primitives"][p.prim]["attributes"];
    let acc = |name: &str, ncomp: usize| -> Option<Vec<f32>> {
        let i = at.get(name)?.as_u64()? as usize;
        let (v, n) = glb.accessor_f32(i)?;
        (n == ncomp && v.len() == pos.len() * ncomp).then_some(v)
    };
    let pc: Vec<[f32; 3]> = idx.iter().map(|&i| pos[i as usize]).collect();
    let nc: Vec<[f32; 3]> = match &nrm {
        Some(n) => idx.iter().map(|&i| n[i as usize]).collect(),
        None => uvgen::face_normals(&pc, &vec![[0.0, 1.0, 0.0]; pc.len()]),
    };
    let m = world.get(p.mesh).copied().unwrap_or([
        1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
    ]);
    let pcw: Vec<[f32; 3]> = pc.iter().map(|&q| mul_p(&m, q)).collect();
    let ncw: Vec<[f32; 3]> = nc.iter().map(|&q| mul_n(&m, q)).collect();
    let uvc: Vec<[f32; 2]> = match acc("TEXCOORD_0", 2) {
        Some(uv) => idx
            .iter()
            .map(|&i| [uv[i as usize * 2], uv[i as usize * 2 + 1]])
            .collect(),
        // Not a Sculta export: world box projection, 1 UV unit = 1 m.
        None => uvgen::uv_box_world(&pcw, &ncw, 1.0),
    };
    let inst: Vec<u32> = match acc("_INST", 1) {
        Some(v) => v.iter().map(|x| x.max(0.0).round() as u32).collect(),
        None => vec![0; pos.len()],
    };
    Ok((
        Geo {
            p,
            pc,
            nc,
            pcw,
            ncw,
            uvc,
            lab: vec![],
            nv: pos.len(),
        },
        pos,
        idx,
        inst,
    ))
}

/// UV chart of each triangle: triangles of one instance that share a corner (same position and
/// UV) and whose face normals are less than 60 degrees apart. Returns (chart per triangle, count).
fn charts(g: &Geo) -> (Vec<u32>, usize) {
    let nt = g.pc.len() / 3;
    let fnrm: Vec<[f32; 3]> = uvgen::face_normals(&g.pc, &g.nc)
        .chunks_exact(3)
        .map(|c| c[0])
        .collect();
    let mut parent: Vec<u32> = (0..nt as u32).collect();
    fn find(p: &mut [u32], mut a: u32) -> u32 {
        while p[a as usize] != a {
            p[a as usize] = p[p[a as usize] as usize];
            a = p[a as usize];
        }
        a
    }
    let q = |v: f32| (v as f64 * 1e5).round() as i64;
    let mut seen: HashMap<([i64; 5], u32), Vec<u32>> = HashMap::with_capacity(g.pc.len());
    for c in 0..nt * 3 {
        let (p, uv, t) = (g.pc[c], g.uvc[c], (c / 3) as u32);
        let bucket = seen
            .entry(([q(p[0]), q(p[1]), q(p[2]), q(uv[0]), q(uv[1])], g.lab[c]))
            .or_default();
        for &o in bucket.iter() {
            let (a, b) = (fnrm[t as usize], fnrm[o as usize]);
            if a[0] * b[0] + a[1] * b[1] + a[2] * b[2] > 0.5 {
                let (ra, rb) = (find(&mut parent, t), find(&mut parent, o));
                parent[ra.max(rb) as usize] = ra.min(rb);
            }
        }
        if !bucket.contains(&t) {
            bucket.push(t);
        }
    }
    let mut id = vec![u32::MAX; nt];
    let mut n = 0u32;
    let out = (0..nt as u32)
        .map(|t| {
            let r = find(&mut parent, t) as usize;
            if id[r] == u32::MAX {
                id[r] = n;
                n += 1;
            }
            id[r]
        })
        .collect();
    (out, n as usize)
}

/// Per chart: metric UV bounding box `[u0, v0, u1, v1]` and face kind, the `.ftex` input `face`
/// (0 side, 1 top, 2 bottom: area-weighted world normal within 60 degrees of the axis `up`).
fn chart_info(g: &Geo, chart: &[u32], nc: usize, up: usize) -> (Vec<[f32; 4]>, Vec<u8>) {
    let mut bb = vec![
        [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY
        ];
        nc
    ];
    let mut acc = vec![(0.0f32, 0.0f32); nc];
    for (t, &ch) in chart.iter().enumerate() {
        let b = &mut bb[ch as usize];
        for uv in &g.uvc[t * 3..t * 3 + 3] {
            *b = [
                b[0].min(uv[0]),
                b[1].min(uv[1]),
                b[2].max(uv[0]),
                b[3].max(uv[1]),
            ];
        }
        let (p, q, r) = (g.pcw[t * 3], g.pcw[t * 3 + 1], g.pcw[t * 3 + 2]);
        let (e, f) = (
            [q[0] - p[0], q[1] - p[1], q[2] - p[2]],
            [r[0] - p[0], r[1] - p[1], r[2] - p[2]],
        );
        // geometric normal (length = 2 x area), oriented like the vertex normal
        let n = [
            e[1] * f[2] - e[2] * f[1],
            e[2] * f[0] - e[0] * f[2],
            e[0] * f[1] - e[1] * f[0],
        ];
        let v = g.ncw[t * 3];
        let sign = if n[0] * v[0] + n[1] * v[1] + n[2] * v[2] < 0.0 {
            -1.0
        } else {
            1.0
        };
        let a = &mut acc[ch as usize];
        a.0 += sign * n[up];
        a.1 += (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    }
    let kind = acc
        .iter()
        .map(|&(u, a)| {
            if u > 0.5 * a {
                1
            } else if u < -0.5 * a {
                2
            } else {
                0
            }
        })
        .collect();
    (bb, kind)
}

/// Atlas cell `(variant, face kind, aspect)` of each chart, given `(variant, face kind, aspect)`
/// per chart. Plain `.ftex`: one cell per variant. With `by_face` the charts of a variant are
/// split by face kind; with `by_aspect`, by aspect too: clusters of aspects within 15 % take
/// their median (so the front, side and top of a box each get theirs); more than 4 clusters
/// share the median of all. Only cells that occur are listed. Returns (cell per chart, cells).
type CellPlan = (Vec<usize>, Vec<(usize, u8, f32)>);
fn plan_cells(
    charts: &[(usize, u8, f32)],
    n_var: usize,
    by_face: bool,
    by_aspect: bool,
) -> CellPlan {
    if !by_face && !by_aspect {
        return (
            charts.iter().map(|c| c.0).collect(),
            (0..n_var).map(|v| (v, 1, 1.0)).collect(),
        );
    }
    let mut groups: std::collections::BTreeMap<(usize, u8), Vec<(f32, usize)>> = Default::default();
    for (i, &(v, kind, a)) in charts.iter().enumerate() {
        let a = if a.is_finite() && a > 0.0 { a } else { 1.0 };
        groups
            .entry((v, if by_face { kind } else { 1 }))
            .or_default()
            .push((a, i));
    }
    let (mut cell_of, mut cells) = (vec![0; charts.len()], vec![]);
    for ((v, kind), mut g) in groups {
        g.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut starts = vec![0];
        if by_aspect {
            for i in 1..g.len() {
                if g[i].0 > g[starts[starts.len() - 1]].0 * 1.15 {
                    starts.push(i);
                }
            }
            if starts.len() > 4 {
                starts.truncate(1);
            }
        }
        for (k, &lo) in starts.iter().enumerate() {
            let hi = starts.get(k + 1).copied().unwrap_or(g.len());
            for &(_, i) in &g[lo..hi] {
                cell_of[i] = cells.len();
            }
            cells.push((v, kind, if by_aspect { g[(lo + hi) / 2].0 } else { 1.0 }));
        }
    }
    (cell_of, cells)
}

/// Bakes every material carrying `extras.sculta_tex` (a [`TexRef`]) of a Sculta GLB:
/// compiles its `.ftex` (file under `base_dir` or inline), renders the variants, rewrites
/// `TEXCOORD_0`, adds `TANGENT`, embeds base (JPEG) + ORM + normal (PNG) images, strips `_INST`
/// and the extras. A GLB without textured material is returned unchanged (same bytes).
///
/// - tileable `.ftex`, one variant: `uv = metric uv / tile`, sampler `REPEAT`;
/// - several variants (`variants=`, per-instance params): atlas, one cell per variant; each UV
///   chart of an instance shows a random window of its cell at the metric scale (`tile` metres
///   per cell, shrunk uniformly when the chart is larger);
/// - non-tileable `.ftex`: the whole texture is stretched on each UV chart of each instance;
/// - `.ftex` reading the inputs `face` / `aspect`: one atlas cell per (variant, face kind,
///   aspect cluster) in use, see `plan_cells`; each chart takes the cell of its kind and aspect.
///
/// Instances: `_INST` ids (param index = id - 1); faces without id are split in connected
/// components numbered by `order`.
pub fn bake_glb(
    glb_bytes: &[u8],
    base_dir: &Path,
    opts: &BakeOpts,
) -> Result<(Vec<u8>, Report), String> {
    let t0 = Instant::now();
    let mut glb = Glb::from_bytes(glb_bytes)?;
    let mut todo: Vec<(usize, String, TexRef)> = vec![];
    for (mi, m) in glb.json["materials"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[])
        .iter()
        .enumerate()
    {
        let Some(t) = m.get("extras").and_then(|e| e.get("sculta_tex")) else {
            continue;
        };
        let name = m["name"].as_str().unwrap_or("material").to_string();
        let tex: TexRef = serde_json::from_value(t.clone())
            .map_err(|e| format!("material '{name}': invalid extras.sculta_tex ({e})"))?;
        todo.push((mi, name, tex));
    }
    if todo.is_empty() {
        return Ok((glb_bytes.to_vec(), Report::default()));
    }
    let world = glb.mesh_world_matrices();
    let mut report = Report::default();
    for (mi, name, tex) in todo {
        if let Some(m) = glb.json["materials"][mi].as_object_mut() {
            let empty = m
                .get_mut("extras")
                .and_then(|e| e.as_object_mut())
                .is_some_and(|e| {
                    e.remove("sculta_tex");
                    e.is_empty()
                });
            if empty {
                m.remove("extras");
            }
        }
        let prims: Vec<PrimRef> = glb
            .primitives()
            .into_iter()
            .filter(|p| p.material == Some(mi))
            .collect();
        if prims.is_empty() {
            continue;
        }
        let (line, warn) = bake_material(
            &mut glb,
            &world,
            mi,
            &name,
            &tex,
            &prims,
            base_dir,
            opts,
            &mut report.image_bytes,
        )
        .map_err(|e| format!("material '{name}': {e}"))?;
        report.materials += 1;
        report.lines.push(line);
        report.warnings.extend(warn);
    }
    let out = glb.to_bytes()?;
    report.seconds = t0.elapsed().as_secs_f32();
    Ok((out, report))
}

#[expect(clippy::too_many_arguments, reason = "internal step of bake_glb")]
fn bake_material(
    glb: &mut Glb,
    world: &[[f32; 16]],
    mi: usize,
    name: &str,
    tex: &TexRef,
    prims: &[PrimRef],
    base_dir: &Path,
    opts: &BakeOpts,
    image_bytes: &mut usize,
) -> Result<(String, Option<String>), String> {
    let src = load_source(tex, base_dir, opts)?;
    let order = script_order(&tex.order)?;
    let set = tex_set(tex);
    let per: Vec<(String, Vec<Value>)> = tex
        .per
        .iter()
        .map(|(k, l)| (k.clone(), l.iter().map(tex_value).collect()))
        .collect();
    let seed = tex.seed;
    let build_set = |s: u32, set: &[(String, Value)]| {
        crate::build_with(&src, s, set).map_err(|e| e.to_string())
    };
    let c0 = build_set(seed, &set)?;
    let max_size = opts.max_size.clamp(16, 4096);
    let mut size = (if tex.size > 0 { tex.size } else { c0.size }).clamp(16, max_size);
    // `mat(size=)` is a forced choice; the `.ftex` header is a minimum.
    let auto = opts.auto_size && tex.size == 0;
    let auto_limit = AUTO_SIZE_MAX.min(max_size);
    let header = size;
    let grown = |size: u32| {
        if size != header {
            format!(" (auto size {header}->{size})")
        } else {
            String::new()
        }
    };
    let tile_m = if tex.tile > 0.0 { tex.tile } else { 0.5 };

    // --- geometry and instances (labels are global to the material)
    let mut geo: Vec<Geo> = vec![];
    let mut centers: Vec<[f32; 3]> = vec![];
    // Param index of tagged instances (`inst - 1`); None = untagged component, numbered by `order`.
    let mut fixed: Vec<Option<usize>> = vec![];
    for &p in prims {
        let (mut g, pos, idx, inst) = read_geo(glb, p, world)?;
        let nt = idx.len() / 3;
        let tri_inst: Vec<u32> = (0..nt).map(|t| inst[idx[t * 3] as usize]).collect();
        let free: Vec<u32> = (0..nt)
            .filter(|&t| tri_inst[t] == 0)
            .flat_map(|t| [idx[t * 3], idx[t * 3 + 1], idx[t * 3 + 2]])
            .collect();
        let (comp, _) = uvgen::split_instances(&pos, &free, 1e-5);
        let mut tagged: HashMap<u32, u32> = HashMap::new();
        let mut comps: HashMap<u32, u32> = HashMap::new();
        let mut acc: Vec<([f64; 3], f64)> = vec![];
        let base = centers.len() as u32;
        for t in 0..nt {
            let next = base + acc.len() as u32;
            let l = if tri_inst[t] > 0 {
                *tagged.entry(tri_inst[t]).or_insert_with(|| {
                    fixed.push(Some(tri_inst[t] as usize - 1));
                    next
                })
            } else {
                *comps.entry(comp[idx[t * 3] as usize]).or_insert_with(|| {
                    fixed.push(None);
                    next
                })
            };
            if l == next {
                acc.push(([0.0; 3], 0.0));
            }
            let a = &mut acc[(l - base) as usize];
            for c in t * 3..t * 3 + 3 {
                g.lab.push(l);
                for d in 0..3 {
                    a.0[d] += g.pcw[c][d] as f64;
                }
                a.1 += 1.0;
            }
        }
        centers.extend(
            acc.iter()
                .map(|(s, c)| [(s[0] / c) as f32, (s[1] / c) as f32, (s[2] / c) as f32]),
        );
        geo.push(g);
    }
    let nv0: usize = geo.iter().map(|g| g.nv).sum();
    let n_inst = centers.len();
    // `instance_indices` and `order` work in the Y-up glTF frame.
    let is_yup = glb.json["asset"]["extras"]["sculta_yup"]
        .as_bool()
        .unwrap_or(opts.yup);
    let yup = |c: &[f32; 3]| if is_yup { *c } else { [c[0], c[2], -c[1]] };
    let centers: Vec<[f32; 3]> = centers.iter().map(yup).collect();
    let free: Vec<usize> = (0..n_inst).filter(|&i| fixed[i].is_none()).collect();
    let free_centers: Vec<[f32; 3]> = free.iter().map(|&i| centers[i]).collect();
    let (free_idx, _) = instance_indices(&free_centers, &order, 0.0);
    let mut inst_idx: Vec<usize> = fixed.iter().map(|f| f.unwrap_or(0)).collect();
    for (&i, &k) in free.iter().zip(&free_idx) {
        inst_idx[i] = k;
    }
    let n_seed = (tex.variants.max(1) as usize).clamp(1, n_inst.max(1));
    let seed_var = uvgen::assign_variants(&centers, n_seed, seed, 6);
    let (var, variants) = plan_variants(&per, &inst_idx, &seed_var, n_seed);
    let n_var = variants.len();

    // Inputs `face` / `aspect` the .ftex reads and the material does not set itself.
    let free_input =
        |n: &str| !tex.set.iter().any(|x| x.0 == n) && !tex.per.iter().any(|x| x.0 == n);
    let by_face = c0.uses_face && free_input("face");
    let by_aspect = c0.uses_aspect && !c0.tile && free_input("aspect");

    type Baked = (Maps, Vec<Vec<[f32; 2]>>, u32, String, Option<f32>);
    let (maps, uvs, wrap, info, text_px): Baked = if c0.tile && n_var <= 1 && !by_face {
        if auto {
            size = auto_size(
                size,
                text_fraction(std::slice::from_ref(&c0)),
                0.0,
                auto_limit,
            );
        }
        let img = crate::render(&c0, size, c0.aa);
        let n = output::normals(&img);
        let mut m = Maps::new(size, size);
        m.paste(&img, &n, 0, 0, 0);
        let uvs = geo
            .iter()
            .map(|g| {
                g.uvc
                    .iter()
                    .map(|uv| [uv[0] / tile_m, uv[1] / tile_m])
                    .collect()
            })
            .collect();
        (
            m,
            uvs,
            REPEAT,
            format!("tile {size}px = {tile_m} m{}", grown(size)),
            c0.text_px(size),
        )
    } else {
        // charts of every primitive: (chart per triangle, metric UV box per chart, first chart index)
        let up = if is_yup { 1 } else { 2 };
        let mut per_geo: Vec<(Vec<u32>, Vec<[f32; 4]>, usize)> = vec![];
        let mut all: Vec<(usize, u8, f32)> = vec![];
        for g in &geo {
            let (chart, nc) = charts(g);
            let (bb, kind) = chart_info(g, &chart, nc, up);
            let mut variant = vec![0usize; nc];
            for (t, &ch) in chart.iter().enumerate() {
                variant[ch as usize] = var[g.lab[t * 3] as usize];
            }
            let off = all.len();
            all.extend((0..nc).map(|k| {
                (
                    variant[k],
                    kind[k],
                    (bb[k][2] - bb[k][0]) / (bb[k][3] - bb[k][1]),
                )
            }));
            per_geo.push((chart, bb, off));
        }
        let n_charts = all.len();
        let (cell_of, cells) = plan_cells(&all, n_var, by_face, by_aspect);
        let n_cells = cells.len();
        // atlas: grid of `size` squares, one per cell
        let pad = 8u32;
        let cols = (n_cells as f32).sqrt().ceil().max(1.0) as u32;
        let rows = (n_cells as u32).div_ceil(cols).max(1);
        let compiled: Result<Vec<crate::Compiled>, String> = cells
            .par_iter()
            .map(|&(v, kind, aspect)| {
                let (over, sv) = &variants[v];
                let mut s = set.clone();
                s.extend(over.iter().cloned());
                if by_face {
                    s.push(("face".into(), Value::Num(kind as f32)));
                }
                if by_aspect {
                    s.push(("aspect".into(), Value::Num(aspect)));
                }
                build_set(seed.wrapping_add(*sv), &s)
            })
            .collect();
        let compiled = compiled?;
        if auto {
            // a stretched texture also follows the size of the largest face it covers
            let extent = if c0.tile {
                0.0
            } else {
                per_geo
                    .iter()
                    .flat_map(|g| &g.1)
                    .map(|b| (b[2] - b[0]).max(b[3] - b[1]))
                    .fold(0.0, f32::max)
            };
            let mut want = auto_size(size, text_fraction(&compiled), extent, auto_limit);
            // the automatic increase never makes the atlas exceed its limit
            while want > size && cols * (want + 2 * pad) > 8192 {
                want /= 2;
            }
            size = want;
        }
        let size0 = size;
        while cols * (size + 2 * pad) > 8192 && size > 64 {
            size /= 2;
        }
        let cell_px = size + 2 * pad;
        let (aw, ah) = (cols * cell_px, rows * cell_px);
        let imgs: Vec<(Images, Vec<[f32; 3]>)> = compiled
            .par_iter()
            .map(|c| {
                let img = crate::render(c, size, c.aa);
                let n = output::normals(&img);
                (img, n)
            })
            .collect();
        let text_px = compiled
            .iter()
            .filter_map(|c| c.text_px(size))
            .reduce(f32::min);
        let mut m = Maps::new(aw, ah);
        for (v, (img, n)) in imgs.into_iter().enumerate() {
            let (cx, cy) = (v as u32 % cols, v as u32 / cols);
            m.paste(&img, &n, cx * cell_px + pad, cy * cell_px + pad, pad);
        }
        let half = 0.5 / size as f32;
        let uvs = geo
            .iter()
            .zip(&per_geo)
            .map(|(g, (chart, bb, off))| {
                g.uvc
                    .iter()
                    .enumerate()
                    .map(|(c, uv)| {
                        let (l, ch) = (g.lab[c], chart[c / 3]);
                        let b = bb[ch as usize];
                        let (w, h) = ((b[2] - b[0]).max(1e-9), (b[3] - b[1]).max(1e-9));
                        let mut u = [(uv[0] - b[0]) / w, (uv[1] - b[1]) / h];
                        if c0.tile {
                            // window proportional to the real size, stable random offset per chart
                            let span = tile_m.max(w).max(h);
                            let (fx, fy) = (w / span, h / span);
                            let hsh = crate::noise::hash_u32(
                                l.wrapping_mul(7919) ^ ch.wrapping_mul(104_729) ^ seed,
                            );
                            let (ox, oy) = (
                                crate::noise::u01(hsh) * (1.0 - fx),
                                crate::noise::u01(crate::noise::hash_u32(hsh)) * (1.0 - fy),
                            );
                            u = [ox + u[0] * fx, oy + u[1] * fy];
                        }
                        let v = cell_of[off + ch as usize] as u32;
                        let (x0, y0) = (
                            (v % cols * cell_px + pad) as f32,
                            (v / cols * cell_px + pad) as f32,
                        );
                        let (uu, vv) = (u[0].clamp(half, 1.0 - half), u[1].clamp(half, 1.0 - half));
                        [
                            (x0 + uu * size as f32) / aw as f32,
                            (y0 + vv * size as f32) / ah as f32,
                        ]
                    })
                    .collect()
            })
            .collect();
        let info = format!(
            "{n_inst} instance{}, {n_var} variant{}{}, atlas {aw}x{ah}{}{}, {}",
            if n_inst == 1 { "" } else { "s" },
            if n_var == 1 { "" } else { "s" },
            if by_face || by_aspect {
                format!(" ({n_cells} cells by face/aspect)")
            } else {
                String::new()
            },
            grown(size0),
            if size != size0 {
                format!(" (size {size0}->{size})")
            } else {
                String::new()
            },
            if c0.tile {
                format!("{tile_m} m per cell")
            } else {
                format!("stretched on {n_charts} faces")
            }
        );
        (m, uvs, CLAMP_TO_EDGE, info, text_px)
    };

    // --- geometry: weld + tangents (drops `_INST`)
    let mut nv1 = 0;
    for (g, uv) in geo.iter().zip(&uvs) {
        let (pos, nrm, uv, idx) = uvgen::compact(&g.pc, &g.nc, uv);
        let tan = uvgen::tangents(&pos, &nrm, &uv, &idx);
        nv1 += pos.len();
        glb.set_geometry(g.p, &pos, &nrm, &idx, Some(&uv), Some(&tan));
    }
    // --- images + material
    let q = opts.jpeg_quality.clamp(1, 100);
    let (b, (o, n)) = rayon::join(
        || jpeg_bytes(maps.w, maps.h, &maps.base, q),
        || {
            rayon::join(
                || png_bytes(maps.w, maps.h, 3, &maps.orm),
                || png_bytes(maps.w, maps.h, 3, &maps.nrm),
            )
        },
    );
    let (b, o, n) = (b?, o?, n?);
    let bytes = b.len() + o.len() + n.len();
    *image_bytes += bytes;
    let s = glb.add_sampler(wrap);
    let ib = glb.add_image(b, "image/jpeg", &format!("{name}_base"));
    let io = glb.add_image(o, "image/png", &format!("{name}_orm"));
    let inn = glb.add_image(n, "image/png", &format!("{name}_normal"));
    let tb = glb.add_texture(ib, s, &format!("{name}_base"));
    let to = glb.add_texture(io, s, &format!("{name}_orm"));
    let tn = glb.add_texture(inn, s, &format!("{name}_normal"));
    glb.set_pbr_textures(mi, Some(tb), Some(to), Some(tn));
    let text = text_px
        .map(|p| format!(", text {p:.0} px"))
        .unwrap_or_default();
    Ok((
        format!(
            "{name}: {info}{text}, verts {nv0}->{nv1}, {} KB",
            bytes / 1024
        ),
        text_px.and_then(|p| text_warning(name, p)),
    ))
}

/// Assigns instances to variants. Without `per_instance`: one variant per seed. With it: one
/// variant per distinct combination of values (× seed when `variants` > 1). Returns (variant
/// per instance, list of variants).
type VariantPlan = (Vec<usize>, Vec<(Vec<(String, Value)>, u32)>);
fn plan_variants(
    per: &[(String, Vec<Value>)],
    inst_idx: &[usize],
    seed_var: &[usize],
    n_seed: usize,
) -> VariantPlan {
    let per: Vec<&(String, Vec<Value>)> = per.iter().filter(|p| !p.1.is_empty()).collect();
    if per.is_empty() {
        return (
            seed_var.to_vec(),
            (0..n_seed as u32).map(|v| (vec![], v)).collect(),
        );
    }
    let mut by_index: Vec<usize> = (0..inst_idx.len()).collect();
    by_index.sort_by_key(|&i| inst_idx[i]);
    let mut variants: Vec<(Vec<(String, Value)>, u32)> = vec![];
    let mut var = vec![0usize; inst_idx.len()];
    for i in by_index {
        let over: Vec<(String, Value)> = per
            .iter()
            .map(|(k, l)| (k.clone(), l[inst_idx[i] % l.len()].clone()))
            .collect();
        let key = (over, seed_var[i] as u32);
        var[i] = variants.iter().position(|v| *v == key).unwrap_or_else(|| {
            variants.push(key);
            variants.len() - 1
        });
    }
    (var, variants)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ring(n: usize, r: f32, phase: f32) -> Vec<[f32; 3]> {
        // centres on a circle, stored in an arbitrary (non-angular) order
        (0..n)
            .map(|i| {
                let k = (i * 7) % n;
                let a = phase + k as f32 * std::f32::consts::TAU / n as f32;
                [3.0 + r * a.cos(), 0.8, -2.0 - r * a.sin()]
            })
            .collect()
    }

    #[test]
    fn apply_order_angle() {
        // 37 slots around (3, -2): the index follows the counter-clockwise angle seen from above, 0 on +X
        let c = ring(37, 0.4, 0.0);
        let (idx, ng) = instance_indices(&c, &parse_order("angle").unwrap(), 0.0);
        assert_eq!(ng, 37);
        for (i, &k) in idx.iter().enumerate() {
            assert_eq!(k, (i * 7) % 37);
        }
        // -Z (back of the scene) is at 90°, +Z at 270°
        let c = vec![
            [1.0, 0.0, 0.0],
            [0.0, 0.0, -1.0],
            [-1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
        ];
        assert_eq!(
            instance_indices(&c, &parse_order("angle").unwrap(), 0.0).0,
            [0, 1, 2, 3]
        );
        assert_eq!(
            instance_indices(&c, &parse_order("-angle").unwrap(), 0.0).0,
            [0, 3, 2, 1]
        );
    }

    #[test]
    fn apply_order_axes_and_default() {
        // grid of 3 columns (x) × 2 rows (z), with numerical noise
        let mut c = vec![];
        for (z, x) in [
            (1.0, 2.0),
            (0.0, 0.0),
            (1.0, 0.0),
            (0.0, 2.0),
            (0.0, 1.0),
            (1.0, 1.0),
        ] {
            c.push([x + 1e-6 * z, 0.5, z - 1e-6 * x]);
        }
        let o = |s: &str| instance_indices(&c, &parse_order(s).unwrap(), 0.0).0;
        assert_eq!(o("xz"), [5, 0, 3, 2, 1, 4]); // rows by z, then x
        assert_eq!(o(""), [5, 0, 1, 4, 2, 3]); // x, then z
        assert_eq!(o("-x"), [1, 4, 5, 0, 2, 3]); // decreasing x, ties by z
        assert_eq!(o("x-z"), [2, 3, 0, 5, 4, 1]); // rows by decreasing z
        assert!(parse_order("w").is_err());
    }

    #[test]
    fn apply_group_clustering() {
        // 3 stacks of tokens (same XZ within 5 mm, different heights) + 1 lone token
        let mut c = vec![];
        for (px, n) in [(0.30f32, 4usize), (0.10, 3), (0.20, 5)] {
            for k in 0..n {
                c.push([px + 0.002 * (k % 2) as f32, 0.01 * k as f32, 0.5]);
            }
        }
        c.push([0.0, 0.0, 0.5]);
        let (idx, ng) = instance_indices(&c, &parse_order("x").unwrap(), 0.02);
        assert_eq!(ng, 4);
        assert_eq!(&idx[..4], [3; 4]);
        assert_eq!(&idx[4..7], [1; 3]);
        assert_eq!(&idx[7..12], [2; 5]);
        assert_eq!(idx[12], 0);
        // no grouping: as many groups as instances
        assert_eq!(instance_indices(&c, &parse_order("x").unwrap(), 0.0).1, 13);
    }

    #[test]
    fn apply_plan_variants() {
        let s = |v: &str| Value::Str(v.to_string());
        let per = vec![
            ("teinte".to_string(), vec![s("#111"), s("#b00")]),
            ("label".to_string(), vec![s("0"), s("32"), s("0"), s("32")]),
        ];
        // 6 instances with indices 0..5: only combinations (#111,0) and (#b00,32)
        let idx = [3, 0, 1, 2, 5, 4];
        let (var, vs) = plan_variants(&per, &idx, &[0; 6], 1);
        assert_eq!(vs.len(), 2);
        assert_eq!(var, [1, 0, 1, 0, 1, 0]);
        assert_eq!(vs[0].0[0], ("teinte".to_string(), s("#111")));
        // with 2 seeds: combinations multiply by the seeds in use
        let (var, vs) = plan_variants(&per, &idx, &[0, 0, 1, 1, 0, 0], 2);
        assert_eq!(vs.len(), 4);
        assert_eq!(
            var.iter().collect::<std::collections::HashSet<_>>().len(),
            4
        );
        // without per_instance: one variant per seed
        let (var, vs) = plan_variants(&[], &idx, &[0, 1, 2, 0, 1, 2], 3);
        assert_eq!((var, vs.len()), (vec![0, 1, 2, 0, 1, 2], 3));
    }

    // ---- bake_glb against real Sculta exports

    use sculta_core::math::Vec3;
    use sculta_core::mesh::{Material, PolyMesh};
    use sculta_core::primitives::{make_box, make_cylinder};

    fn textured(mut m: PolyMesh, tex: TexRef) -> PolyMesh {
        m.materials = vec![Material {
            name: "wood".into(),
            tex: Some(Box::new(tex)),
            ..Material::default()
        }];
        for f in &mut m.faces {
            f.mat_id = 0;
        }
        m
    }

    fn tex(src: &str) -> TexRef {
        TexRef {
            src: src.into(),
            ..TexRef::default()
        }
    }

    const TILE: &str = "size 64 tile\nbase = rgb(0.5,0.3,0.1)*(0.8+0.4*fbm(pos*4))";
    const LABEL: &str = "size 64\nparam teinte = #ff0000\nparam label = \"A\"\nbase = mix(teinte, rgb(1), text(label, size=0.5))";

    fn bake(m: &PolyMesh) -> (Glb, Report) {
        let glb = sculta_core::export::write_glb_bytes(m, true).unwrap();
        assert!(
            String::from_utf8_lossy(&glb).contains("sculta_tex"),
            "core export carries the TexRef"
        );
        // exact header sizes: the automatic size has its own tests
        let (out, rep) = bake_glb(
            &glb,
            Path::new("."),
            &BakeOpts {
                auto_size: false,
                ..BakeOpts::default()
            },
        )
        .unwrap();
        let problems = crate::glb::validate_bytes(&out);
        assert!(problems.is_empty(), "{problems:?}");
        (Glb::from_bytes(&out).unwrap(), rep)
    }

    fn uvs(g: &Glb) -> Vec<[f32; 2]> {
        let at = &g.json["meshes"][0]["primitives"][0]["attributes"];
        let (v, n) = g
            .accessor_f32(at["TEXCOORD_0"].as_u64().unwrap() as usize)
            .unwrap();
        assert_eq!(n, 2);
        v.chunks_exact(2).map(|c| [c[0], c[1]]).collect()
    }

    fn assert_clean(g: &Glb, images: usize) {
        let j = g.json.to_string();
        assert!(
            !j.contains("_INST")
                && !j.contains("sculta_tex")
                && g.json["materials"][0].get("extras").is_none(),
            "{j}"
        );
        assert_eq!(g.json["images"].as_array().unwrap().len(), images);
        let at = &g.json["meshes"][0]["primitives"][0]["attributes"];
        assert!(at.get("TANGENT").is_some() && at.get("TEXCOORD_0").is_some());
        let m = &g.json["materials"][0];
        assert_eq!(
            m["pbrMetallicRoughness"]["baseColorFactor"][0].as_f64(),
            Some(1.0)
        );
        assert!(
            m["normalTexture"]["index"].is_u64()
                && m["pbrMetallicRoughness"]["baseColorTexture"]["index"].is_u64()
        );
    }

    #[test]
    fn bake_tile_repeats_in_metres() {
        // 2 x 1 x 0.5 m box, tile = 0.5 m: the top face spans 4 x 2 tiles.
        let m = textured(
            make_box(2.0, 1.0, 0.5, 1),
            TexRef {
                tile: 0.5,
                ..tex(TILE)
            },
        );
        let (g, rep) = bake(&m);
        assert_clean(&g, 3);
        assert_eq!(rep.materials, 1);
        assert_eq!(g.json["samplers"][0]["wrapS"].as_u64(), Some(REPEAT as u64));
        let uv = uvs(&g);
        let span = |k: usize| {
            uv.iter().map(|p| p[k]).fold(f32::MIN, f32::max)
                - uv.iter().map(|p| p[k]).fold(f32::MAX, f32::min)
        };
        assert!((span(0) - 4.0).abs() < 1e-4, "{}", span(0));
        assert!(
            rep.summary().starts_with("tex: 1 material baked"),
            "{}",
            rep.summary()
        );
    }

    fn bake_auto(m: &PolyMesh) -> Report {
        let glb = sculta_core::export::write_glb_bytes(m, true).unwrap();
        bake_glb(&glb, Path::new("."), &BakeOpts::default())
            .unwrap()
            .1
    }

    const SMALL_TEXT: &str = "size 256\nbase = rgb(text(\"AB\", size=0.02))";

    #[test]
    fn bake_auto_size_makes_small_text_legible() {
        // cap height 0.02 x 256 = 5 px: the header size is raised until it reaches 16 px
        let rep = bake_auto(&textured(make_box(0.1, 0.1, 0.1, 1), tex(SMALL_TEXT)));
        assert!(
            rep.lines[0].contains("(auto size 256->1024)") && rep.lines[0].contains("text 20 px"),
            "{}",
            rep.lines[0]
        );
        assert!(rep.warnings.is_empty(), "{:?}", rep.warnings);
        // text sized by `fit`, per pixel: 0.4 x 0.05 of the cell minus the stroke
        let fit = "size 64\ng = grid(uv, 2, 2)\nbase = rgb(text(g.id + 1, at=g.center, fit=g.cell*vec(0.4, 0.05)))";
        let rep = bake_auto(&textured(make_box(0.1, 0.1, 0.1, 1), tex(fit)));
        assert!(
            rep.lines[0].contains("(auto size 64->1024)") && rep.lines[0].contains("text 23 px"),
            "{}",
            rep.lines[0]
        );
        // a tile texture follows its text too; large legible text changes nothing
        let rep = bake_auto(&textured(
            make_box(0.1, 0.1, 0.1, 1),
            tex(&SMALL_TEXT.replace("256", "256 tile")),
        ));
        assert!(
            rep.lines[0].contains("tile 1024px") && rep.warnings.is_empty(),
            "{}",
            rep.lines[0]
        );
        let rep = bake_auto(&textured(
            make_box(0.1, 0.1, 0.1, 1),
            tex(&SMALL_TEXT.replace("0.02", "0.5")),
        ));
        assert!(
            rep.lines[0].contains("atlas 272x272, ") && rep.lines[0].contains("text 128 px"),
            "{}",
            rep.lines[0]
        );
    }

    #[test]
    fn bake_warns_when_text_stays_too_small() {
        // `mat(size=)` is a forced choice: no increase, one warning for the material
        let rep = bake_auto(&textured(
            make_box(0.1, 0.1, 0.1, 1),
            TexRef {
                size: 256,
                ..tex(SMALL_TEXT)
            },
        ));
        assert!(
            rep.lines[0].contains("atlas 272x272, ") && rep.lines[0].contains("text 5 px"),
            "{}",
            rep.lines[0]
        );
        assert_eq!(
            rep.warnings,
            ["text in 'wood' is 5 px tall (min 12) — raise size= or text size"]
        );
        assert!(
            rep.summary().ends_with(
                "\nWARN tex: text in 'wood' is 5 px tall (min 12) — raise size= or text size"
            ),
            "{}",
            rep.summary()
        );
        // beyond the automatic limit (2048 px per cell) the warning remains
        let rep = bake_auto(&textured(
            make_box(0.1, 0.1, 0.1, 1),
            tex(&SMALL_TEXT.replace("0.02", "0.004")),
        ));
        assert!(
            rep.lines[0].contains("(auto size 256->2048)"),
            "{}",
            rep.lines[0]
        );
        assert_eq!(rep.warnings.len(), 1, "{:?}", rep.warnings);
    }

    #[test]
    fn bake_auto_size_follows_the_physical_size() {
        // stretched texture: 1 px/mm of the largest face, at least 256 px; tiles keep their size
        let line = |w: f64, src: &str| {
            bake_auto(&textured(make_box(w, 0.1, 0.1, 1), tex(src))).lines[0].clone()
        };
        assert!(
            line(0.07, LABEL).contains("(auto size 64->256)"),
            "{}",
            line(0.07, LABEL)
        );
        assert!(
            line(0.5, LABEL).contains("(auto size 64->512)"),
            "{}",
            line(0.5, LABEL)
        );
        assert!(
            line(0.5, TILE).contains("tile 64px = 0.5 m,"),
            "{}",
            line(0.5, TILE)
        );
        assert_eq!(auto_size(256, Some(0.02), 0.0, 2048), 1024);
        assert_eq!(auto_size(256, Some(0.02), 0.0, 512), 512);
        assert_eq!(auto_size(256, None, 3.0, 4096), 2048);
        assert_eq!(auto_size(1024, Some(0.5), 0.07, 2048), 1024);
    }

    #[test]
    fn bake_untextured_glb_is_untouched() {
        let glb = sculta_core::export::write_glb_bytes(&make_box(1.0, 1.0, 1.0, 1), true).unwrap();
        let (out, rep) = bake_glb(&glb, Path::new("."), &BakeOpts::default()).unwrap();
        assert_eq!(out, glb);
        assert_eq!(rep.materials, 0);
    }

    /// Three separate boxes along X, optionally tagged as instances 3, 2, 1 (reverse order).
    fn three_boxes(tagged: bool) -> PolyMesh {
        let mut all = PolyMesh::default();
        for k in 0..3u32 {
            let mut b = make_box(0.2, 0.2, 0.2, 1);
            b.translate(Vec3::new(k as f64, 0.0, 0.0));
            if tagged {
                b.faces.iter_mut().for_each(|f| f.inst = 3 - k);
            }
            all.append_mesh(&b);
        }
        all
    }

    /// Mean base colour (0..1) seen by the vertices near x = `x`.
    fn tint_at(g: &Glb, x: f32) -> [f32; 3] {
        tint_where(g, |p, _| (p[0] - x).abs() < 0.2)
    }

    /// Mean base colour (0..1) seen by the vertices whose (position, normal) pass `keep`.
    fn tint_where(g: &Glb, keep: impl Fn(&[f32], &[f32]) -> bool) -> [f32; 3] {
        let at = &g.json["meshes"][0]["primitives"][0]["attributes"];
        let (p, _) = g
            .accessor_f32(at["POSITION"].as_u64().unwrap() as usize)
            .unwrap();
        let (nrm, _) = g
            .accessor_f32(at["NORMAL"].as_u64().unwrap() as usize)
            .unwrap();
        let uv = uvs(g);
        let img = &g.json["images"][0];
        let bytes = g
            .blob(img["bufferView"].as_u64().unwrap() as usize)
            .unwrap();
        let mut dec = jpeg_decoder::Decoder::new(bytes);
        let px = dec.decode().unwrap();
        let info = dec.info().unwrap();
        let (w, h) = (info.width as usize, info.height as usize);
        let (mut acc, mut n) = ([0.0f32; 3], 0.0f32);
        for (i, t) in uv.iter().enumerate() {
            if keep(&p[i * 3..i * 3 + 3], &nrm[i * 3..i * 3 + 3]) {
                let (px_x, px_y) = (
                    ((t[0] * w as f32) as usize).min(w - 1),
                    ((t[1] * h as f32) as usize).min(h - 1),
                );
                for k in 0..3 {
                    acc[k] += px[(px_y * w + px_x) * 3 + k] as f32 / 255.0;
                }
                n += 1.0;
            }
        }
        [acc[0] / n, acc[1] / n, acc[2] / n]
    }

    fn per_tints() -> TexRef {
        TexRef {
            per: vec![(
                "teinte".into(),
                vec![
                    TexVal::Str("#ff0000".into()),
                    TexVal::Str("#00ff00".into()),
                    TexVal::Str("#0000ff".into()),
                ],
            )],
            ..tex("size 64\nparam teinte = #ffffff\nbase = teinte")
        }
    }

    #[test]
    fn bake_per_instance_follows_inst_ids() {
        // inst 3, 2, 1 along +X: the box at x=0 is instance 3 -> blue, x=2 -> red.
        let (g, rep) = bake(&textured(three_boxes(true), per_tints()));
        assert_clean(&g, 3);
        assert!(
            rep.lines[0].contains("3 instances, 3 variants"),
            "{}",
            rep.lines[0]
        );
        assert_eq!(
            g.json["samplers"][0]["wrapS"].as_u64(),
            Some(CLAMP_TO_EDGE as u64)
        );
        let (a, c) = (tint_at(&g, 0.0), tint_at(&g, 2.0));
        assert!(a[2] > 0.8 && a[0] < 0.2, "x=0 is instance 3 (blue): {a:?}");
        assert!(c[0] > 0.8 && c[2] < 0.2, "x=2 is instance 1 (red): {c:?}");
    }

    #[test]
    fn bake_untagged_components_follow_order() {
        // No ids: connected components, default order = x ascending; order "-x" reverses.
        let (g, _) = bake(&textured(three_boxes(false), per_tints()));
        let a = tint_at(&g, 0.0);
        assert!(a[0] > 0.8 && a[2] < 0.2, "x=0 is component 0 (red): {a:?}");
        let (g, _) = bake(&textured(
            three_boxes(false),
            TexRef {
                order: "-x".into(),
                ..per_tints()
            },
        ));
        let a = tint_at(&g, 0.0);
        assert!(
            a[2] > 0.8 && a[0] < 0.2,
            "x=0 is the last component (blue): {a:?}"
        );
    }

    #[test]
    fn bake_non_tile_fills_each_face() {
        // Every face of the box maps the whole image: its UVs span the full cell.
        let (g, rep) = bake(&textured(make_box(2.0, 1.0, 0.5, 1), tex(LABEL)));
        assert_clean(&g, 3);
        assert!(
            rep.lines[0].contains("stretched on 6 faces"),
            "{}",
            rep.lines[0]
        );
        let uv = uvs(&g);
        let (lo, hi) = uv
            .iter()
            .fold((f32::MAX, f32::MIN), |(l, h), p| (l.min(p[0]), h.max(p[0])));
        // one 64 px cell with 8 px padding: [8.5, 71.5] / 80
        assert!(
            (lo - 8.5 / 80.0).abs() < 1e-4 && (hi - 71.5 / 80.0).abs() < 1e-4,
            "{lo} {hi}"
        );
        assert_eq!(uv.len(), 24, "4 corners per face, all at cell corners");
    }

    #[test]
    fn plan_cells_groups_by_face_and_aspect() {
        // one box: front/back 4:1, sides 2:1, top/bottom 2:1 (kinds 0 side, 1 top, 2 bottom)
        let ch = [
            (0, 0, 4.0),
            (0, 0, 2.0),
            (0, 0, 4.02),
            (0, 0, 1.98),
            (0, 1, 2.0),
            (0, 2, 2.0),
        ];
        let (of, cells) = plan_cells(&ch, 1, false, false);
        assert_eq!((of, cells), (vec![0; 6], vec![(0, 1, 1.0)]));
        let (of, cells) = plan_cells(&ch, 1, true, false);
        assert_eq!(
            (of, cells),
            (
                vec![0, 0, 0, 0, 1, 2],
                vec![(0, 0, 1.0), (0, 1, 1.0), (0, 2, 1.0)]
            )
        );
        let (of, cells) = plan_cells(&ch, 1, false, true);
        assert_eq!(of, [1, 0, 1, 0, 0, 0]);
        assert_eq!(cells, [(0, 1, 2.0), (0, 1, 4.02)]);
        let (of, cells) = plan_cells(&ch, 1, true, true);
        assert_eq!(of, [1, 0, 1, 0, 2, 3]);
        assert_eq!(cells.len(), 4);
        // two variants never share a cell; more than 4 aspect clusters fall back to the median
        let many: Vec<(usize, u8, f32)> = (0..7)
            .map(|k| (k / 6, 0, 1.5f32.powi(k as i32 % 6)))
            .collect();
        let (of, cells) = plan_cells(&many, 2, false, true);
        assert_eq!(of, [0, 0, 0, 0, 0, 0, 1]);
        assert_eq!(cells, [(0, 1, 1.5f32.powi(3)), (1, 1, 1.0)]);
    }

    #[test]
    fn bake_face_input_picks_a_cell_per_face_kind() {
        // side red, top green, bottom blue (glTF Y-up: top normal = +Y)
        let src = "size 64\nbase = sel(face, #ff0000, #00ff00, #0000ff)";
        let (g, rep) = bake(&textured(make_box(2.0, 1.0, 0.5, 1), tex(src)));
        assert_clean(&g, 3);
        assert!(
            rep.lines[0].contains("1 variant (3 cells") && rep.lines[0].contains("on 6 faces"),
            "{}",
            rep.lines[0]
        );
        let (top, bottom, side) = (
            tint_where(&g, |_, n| n[1] > 0.9),
            tint_where(&g, |_, n| n[1] < -0.9),
            tint_where(&g, |_, n| n[1].abs() < 0.1),
        );
        assert!(top[1] > 0.8 && top[0] < 0.2, "{top:?}");
        assert!(bottom[2] > 0.8 && bottom[1] < 0.2, "{bottom:?}");
        assert!(side[0] > 0.8 && side[1] < 0.2, "{side:?}");
        // tileable: the three kinds still get their own cell (atlas instead of REPEAT)
        let (g, rep) = bake(&textured(
            make_box(2.0, 1.0, 0.5, 1),
            tex(&src.replace("64", "64 tile")),
        ));
        assert!(rep.lines[0].contains("3 cells"), "{}", rep.lines[0]);
        assert_eq!(
            g.json["samplers"][0]["wrapS"].as_u64(),
            Some(CLAMP_TO_EDGE as u64)
        );
        assert!(tint_where(&g, |_, n| n[1] > 0.9)[1] > 0.8);
        // cylinder (chip): the cap is not the side
        let (g, _) = bake(&textured(make_cylinder(0.5, 0.2, 32, 1), tex(src)));
        let (top, side) = (
            tint_where(&g, |_, n| n[1] > 0.9),
            tint_where(&g, |_, n| n[1].abs() < 0.1),
        );
        assert!(
            top[1] > 0.8 && top[0] < 0.2 && side[0] > 0.8 && side[1] < 0.2,
            "{top:?} {side:?}"
        );
        // `face=` given on the material: one constant cell
        let fixed = TexRef {
            set: vec![("face".into(), TexVal::Num(2.0))],
            ..tex(src)
        };
        let (g, rep) = bake(&textured(make_box(2.0, 1.0, 0.5, 1), fixed));
        assert!(!rep.lines[0].contains("cells"), "{}", rep.lines[0]);
        assert!(tint_where(&g, |_, n| n[1] > 0.9)[2] > 0.8);
    }

    #[test]
    fn bake_aspect_input_follows_each_face() {
        // 2 x 1 x 0.5 m box: front/back 4:1, left/right and top/bottom 2:1 -> two cells
        let src = "size 64\nbase = rgb(aspect/8, 0, 0)";
        let (g, rep) = bake(&textured(make_box(2.0, 1.0, 0.5, 1), tex(src)));
        assert!(rep.lines[0].contains("(2 cells"), "{}", rep.lines[0]);
        let (front, side, top) = (
            tint_where(&g, |_, n| n[2].abs() > 0.9)[0],
            tint_where(&g, |_, n| n[0].abs() > 0.9)[0],
            tint_where(&g, |_, n| n[1] > 0.9)[0],
        );
        assert!(
            (front - 0.5).abs() < 0.03 && (side - 0.25).abs() < 0.03 && (top - 0.25).abs() < 0.03,
            "{front} {side} {top}"
        );
        // a `param aspect` of the .ftex stays an ordinary param
        let (_, rep) = bake(&textured(
            make_box(2.0, 1.0, 0.5, 1),
            tex("size 64\nparam aspect = 2\nbase = rgb(aspect/8)"),
        ));
        assert!(!rep.lines[0].contains("cells"), "{}", rep.lines[0]);
    }

    #[test]
    fn bake_tile_variants_keep_metric_scale() {
        // 2 seed variants of a tileable texture on 3 boxes of 0.2 m, tile 0.4 m: each face shows
        // half a cell (32 of 64 px) per axis.
        let (g, rep) = bake(&textured(
            three_boxes(true),
            TexRef {
                variants: 2,
                tile: 0.4,
                ..tex(TILE)
            },
        ));
        assert_clean(&g, 3);
        assert!(
            rep.lines[0].contains("2 variants") && rep.lines[0].contains("0.4 m per cell"),
            "{}",
            rep.lines[0]
        );
        let (uv, w) = (uvs(&g), 160.0);
        let span = uv[..4].iter().map(|p| p[0]).fold(f32::MIN, f32::max)
            - uv[..4].iter().map(|p| p[0]).fold(f32::MAX, f32::min);
        assert!((span * w - 32.0).abs() < 0.6, "{}", span * w);
    }

    #[test]
    fn bake_smooth_side_is_one_chart() {
        // Cylinder side (analytic UVs, 32 facets): one continuous chart, caps apart.
        let (_, rep) = bake(&textured(make_cylinder(0.5, 1.0, 32, 1), tex(LABEL)));
        assert!(
            rep.lines[0].contains("stretched on 3 faces")
                || rep.lines[0].contains("stretched on 4 faces"),
            "{}",
            rep.lines[0]
        );
    }

    #[test]
    fn bake_reports_ftex_errors_and_file_policy() {
        let m = textured(make_box(1.0, 1.0, 1.0, 1), tex("base = fmb(pos)"));
        let glb = sculta_core::export::write_glb_bytes(&m, true).unwrap();
        let e = bake_glb(&glb, Path::new("."), &BakeOpts::default()).unwrap_err();
        assert!(e.contains("wood") && e.contains("fbm"), "{e}");
        let m = textured(make_box(1.0, 1.0, 1.0, 1), tex("missing.ftex"));
        let glb = sculta_core::export::write_glb_bytes(&m, true).unwrap();
        let e = bake_glb(
            &glb,
            Path::new("."),
            &BakeOpts {
                allow_fs: false,
                ..BakeOpts::default()
            },
        )
        .unwrap_err();
        assert!(e.contains("file access is disabled"), "{e}");
        assert!(bake_glb(&glb, Path::new("."), &BakeOpts::default())
            .unwrap_err()
            .contains("missing.ftex"));
    }

    #[test]
    fn ftex_files_honour_the_fs_root() {
        let dir = std::env::temp_dir().join(format!("sculta_tex_root_{}", std::process::id()));
        std::fs::create_dir_all(dir.join("proj")).unwrap();
        std::fs::write(dir.join("a.ftex"), "size 16\nbase = rgb(0.5)").unwrap();
        let t = TexRef {
            src: "../a.ftex".into(),
            ..TexRef::default()
        };
        let opts = |root: &str| BakeOpts {
            fs_root: Some(dir.join(root)),
            ..BakeOpts::default()
        };
        let e = load_source(&t, &dir.join("proj"), &opts("proj")).unwrap_err();
        assert!(e.contains("escapes allowed directory"), "{e}");
        assert!(load_source(&t, &dir.join("proj"), &opts("")).is_ok());
        // Inline sources need no file access.
        let inline = TexRef {
            src: "base = rgb(1)".into(),
            ..TexRef::default()
        };
        assert!(load_source(
            &inline,
            &dir,
            &BakeOpts {
                allow_fs: false,
                ..opts("proj")
            }
        )
        .is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn texref_json_shape_matches_core() {
        let t = TexRef {
            src: "a.ftex".into(),
            seed: 3,
            tile: 0.6,
            set: vec![("usure".into(), TexVal::Num(0.4))],
            per: vec![("teinte".into(), vec![TexVal::Str("#1a1a1a".into())])],
            ..TexRef::default()
        };
        let j = serde_json::json!({"src":"a.ftex","seed":3,"variants":1,"tile":0.6,"size":0,"order":"",
            "set":[["usure",{"Num":0.4}]],"per":[["teinte",[{"Str":"#1a1a1a"}]]]});
        assert_eq!(serde_json::from_value::<TexRef>(j).unwrap(), t);
    }

    #[test]
    fn script_order_maps_z_up_axes() {
        // script y = glTF -z ; script z = glTF y
        let c = vec![[0.0, 0.0, -2.0], [0.0, 0.0, -1.0], [0.0, 0.0, 0.0]]; // script y = 2, 1, 0
        assert_eq!(
            instance_indices(&c, &script_order("y").unwrap(), 0.0).0,
            [2, 1, 0]
        );
        assert_eq!(
            instance_indices(&c, &script_order("-y").unwrap(), 0.0).0,
            [0, 1, 2]
        );
        assert!(script_order("w").is_err());
    }
}
