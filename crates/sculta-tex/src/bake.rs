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

/// Lowest JPEG quality of normal maps (blocks in a normal map show as facets under light).
const NORMAL_JPEG_Q: u8 = 92;
/// Above this many image bytes per material the bake warns (mobile/web budgets).
const MAT_BYTES_WARN: usize = 2 << 20;

fn jpeg_bytes(w: u32, h: u32, rgb: &[u8], q: u8) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut enc = jpeg_encoder::Encoder::new(&mut out, q);
    // no chroma subsampling at any quality: the 8 px edge swatches stay one colour
    enc.set_sampling_factor(jpeg_encoder::SamplingFactor::F_1_1);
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
    /// Opacity (8 bits per pixel) when the `.ftex` sets `alpha`.
    alpha: Option<Vec<u8>>,
    /// Emitted colour (sRGB, 3 bytes per pixel) when the `.ftex` sets `emit`.
    emit: Option<Vec<u8>>,
}

impl Maps {
    fn new(w: u32, h: u32, alpha: bool, emit: bool) -> Maps {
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
            alpha: alpha.then(|| vec![255; n / 3]),
            emit: emit.then(|| vec![0; n]),
        }
    }
    /// Fills a `w` x `h` rectangle at (x, y) with a constant colour (sRGB), roughness and
    /// metalness, occlusion 1 and a flat normal (clipped to the image).
    fn fill(&mut self, x: u32, y: u32, w: u32, h: u32, (c, r, m): ([f32; 3], f32, f32)) {
        for yy in y..(y + h).min(self.h) {
            for xx in x..(x + w).min(self.w) {
                let d = (yy as usize * self.w as usize + xx as usize) * 3;
                self.base[d..d + 3].copy_from_slice(&[q8(c[0]), q8(c[1]), q8(c[2])]);
                self.orm[d..d + 3].copy_from_slice(&[255, q8(r), q8(m)]);
                self.nrm[d..d + 3].copy_from_slice(&[128, 128, 255]);
                if let Some(a) = &mut self.alpha {
                    a[d / 3] = 255;
                }
                if let Some(e) = &mut self.emit {
                    e[d..d + 3].fill(0);
                }
            }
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
                if let Some(a) = &mut self.alpha {
                    a[d / 3] = q8(img.alpha.as_ref().map_or(1.0, |p| p[s]));
                }
                if let Some(e) = &mut self.emit {
                    let c = img.emit.as_ref().map_or([0.0; 3], |p| p[s]);
                    e[d..d + 3].copy_from_slice(&[q8(c[0]), q8(c[1]), q8(c[2])]);
                }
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
/// Texture pixels per metre of the largest face showing a non-tile texture (1 px/mm).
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

/// Largest angle between the face normals of two triangles of one chart (cos 40 degrees): smooth
/// sides of 9+ segments stay one chart; a 45 degree bevel strip whose UVs happen to continue a
/// face's never joins it (it would widen that face's UV box and squeeze its image).
const CHART_COS: f32 = 0.766;

/// UV chart of each triangle: triangles of one instance that share a corner (same position and
/// UV) and whose face normals are less than 40 degrees apart. Returns (chart per triangle, count).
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
            if a[0] * b[0] + a[1] * b[1] + a[2] * b[2] > CHART_COS {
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

/// Per chart: metric UV bounding box `[u0, v0, u1, v1]`, face kind, the `.ftex` input `face`
/// (0 side, 1 top, 2 bottom: area-weighted world normal within 60 degrees of the axis `up`), and
/// `(Σ area-weighted normal, area)` in world units (twice the area, as both sums).
type ChartInfo = (Vec<[f32; 4]>, Vec<u8>, Vec<([f32; 3], f32)>);
fn chart_info(g: &Geo, chart: &[u32], nc: usize, up: usize) -> ChartInfo {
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
    let mut vec_area = vec![([0.0f32; 3], 0.0f32); nc];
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
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        let a = &mut acc[ch as usize];
        a.0 += sign * n[up];
        a.1 += len;
        let va = &mut vec_area[ch as usize];
        for (v, x) in va.0.iter_mut().zip(n) {
            *v += sign * x;
        }
        va.1 += len;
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
    (bb, kind, vec_area)
}

/// Faces of a non-tile texture that show its image (`mat(layout=)`); the others get the edge
/// colour.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Layout {
    /// Every chart (tileable textures, `.ftex` reading `face`, `layout="all"`).
    All,
    /// The main chart of each instance and the charts shaped like it, see [`layout_charts`].
    Main,
    /// Charts of the given face kinds (bit `1 << kind`: 0 side, 1 top, 2 bottom).
    Kinds(u8),
}

/// `layout=` value: `None` = automatic (`""` / `"auto"`).
fn parse_layout(s: &str) -> Result<Option<Layout>, String> {
    let s = s.trim();
    let mut mask = 0u8;
    match s {
        "" | "auto" => return Ok(None),
        "main" => return Ok(Some(Layout::Main)),
        "all" => return Ok(Some(Layout::All)),
        _ => {
            for p in s.split(',') {
                mask |= match p.trim() {
                    "sides" | "side" => 1,
                    "top" => 2,
                    "bottom" => 4,
                    _ => {
                        return Err(format!(
                            "layout=\"{s}\": use main, all, or a list of top, bottom, sides"
                        ))
                    }
                };
            }
        }
    }
    Ok(Some(Layout::Kinds(mask)))
}

/// One UV chart, for [`layout_charts`].
#[derive(Clone, Copy, Debug)]
struct ChartStat {
    inst: u32,
    /// Area (any unit) and the sum of its area-weighted unit normals (same unit).
    area: f32,
    n: [f32; 3],
    kind: u8,
    /// Metric UV width / height.
    aspect: f32,
}

/// A chart is flat when its normals agree: `|Σ a·n| / Σ a` above this (a cylinder side, a
/// sphere, a chip rim drawn as one chart are curved).
const FLAT: f32 = 0.9;
/// Parallel charts: normals within 30 degrees (either sense).
const PARALLEL_COS: f32 = 0.866;
/// Largest ratio between the UV aspect of a chart and the main chart's for both to show the
/// image: past it the same image would be squeezed differently.
const SAME_SHAPE: f32 = 1.5;

/// Whether each chart shows the image of a non-tile texture (`true`) or the edge colour.
///
/// `Main`: per instance, the main chart is the largest; among charts within 10 % of the largest
/// area, a top beats a side, which beats a bottom (then the first wins). A chart shows the image when it is the main chart or has the same shape: its UV
/// aspect within x1.5 of the main one, and both flat and parallel (normals within 30 degrees,
/// either sense: the top and the bottom of a slab) or both curved. A slab's thin sides, a chip's
/// rim facets, the caps of a can whose label wraps its side get the edge colour.
fn layout_charts(st: &[ChartStat], mode: Layout) -> Vec<bool> {
    match mode {
        Layout::All => return vec![true; st.len()],
        Layout::Kinds(mask) => return st.iter().map(|c| mask & (1 << c.kind) != 0).collect(),
        Layout::Main => {}
    }
    let rank = |k: u8| match k {
        1 => 0,
        0 => 1,
        _ => 2,
    };
    let mut largest: HashMap<u32, f32> = HashMap::new();
    for c in st {
        let a = largest.entry(c.inst).or_insert(0.0);
        *a = a.max(c.area);
    }
    let mut main: HashMap<u32, usize> = HashMap::new();
    for (i, c) in st.iter().enumerate() {
        if c.area < 0.9 * largest[&c.inst] {
            continue;
        }
        let m = main.entry(c.inst).or_insert(i);
        let b = &st[*m];
        if (rank(c.kind), -c.area) < (rank(b.kind), -b.area) {
            *m = i;
        }
    }
    let unit = |c: &ChartStat| {
        let l = (c.n[0] * c.n[0] + c.n[1] * c.n[1] + c.n[2] * c.n[2]).sqrt();
        let flat = c.area > 0.0 && l >= FLAT * c.area;
        (
            flat,
            [
                c.n[0] / l.max(1e-30),
                c.n[1] / l.max(1e-30),
                c.n[2] / l.max(1e-30),
            ],
        )
    };
    let aspect = |c: &ChartStat| {
        if c.aspect.is_finite() && c.aspect > 0.0 {
            c.aspect
        } else {
            1.0
        }
    };
    st.iter()
        .enumerate()
        .map(|(i, c)| {
            let m = main[&c.inst];
            if i == m {
                return true;
            }
            let b = &st[m];
            let r = aspect(c) / aspect(b);
            if r.max(1.0 / r) > SAME_SHAPE {
                return false;
            }
            let ((fc, nc), (fb, nb)) = (unit(c), unit(b));
            match (fc, fb) {
                (true, true) => {
                    (nc[0] * nb[0] + nc[1] * nb[1] + nc[2] * nb[2]).abs() >= PARALLEL_COS
                }
                (false, false) => true,
                _ => false,
            }
        })
        .collect()
}

/// Average of the outer ring of a rendered texture (1/64 of its side, at least 1 px): base colour
/// (sRGB, averaged in linear), roughness, metalness. The default colour of edge faces.
fn border_average(img: &Images) -> ([f32; 3], f32, f32) {
    let r = img.res as usize;
    let w = (r / 64).max(1);
    let (mut c, mut ro, mut me, mut n) = ([0.0f64; 3], 0.0f64, 0.0f64, 0.0f64);
    for y in 0..r {
        for x in 0..r {
            if x >= w && y >= w && x + w < r && y + w < r {
                continue;
            }
            let i = y * r + x;
            for (acc, x) in c.iter_mut().zip(img.base[i]) {
                *acc += srgb_to_linear(x) as f64;
            }
            ro += img.rough[i] as f64;
            me += img.metal[i] as f64;
            n += 1.0;
        }
    }
    let n = n.max(1.0);
    (
        [
            linear_to_srgb((c[0] / n) as f32),
            linear_to_srgb((c[1] / n) as f32),
            linear_to_srgb((c[2] / n) as f32),
        ],
        (ro / n) as f32,
        (me / n) as f32,
    )
}

fn srgb_to_linear(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// Largest image side of a baked material (Apple Quick Look / RealityKit and most mobile GPUs).
pub const MAX_IMAGE: u32 = 4096;

/// Atlas of `cols` x `rows` square cells for a requested cell size `size`: returns
/// `(content px, cell px, width, height)`, width and height powers of two at most `max`. Each cell
/// is its content plus a `pad` margin; when the cell can be exactly the power of two
/// (content = cell - 2 pad, from 128 px), the smaller atlas wins, ties to the larger content. The
/// cell size is halved until the atlas fits; `None` when even 16 px cells do not fit.
fn atlas_grid(cols: u32, rows: u32, size: u32, pad: u32, max: u32) -> Option<(u32, u32, u32, u32)> {
    let mut s = size.max(16).next_power_of_two();
    loop {
        let mut best: Option<(u64, u32, u32, u32, u32)> = None;
        for (content, cell) in [(s, s + 2 * pad), (s.saturating_sub(2 * pad), s)] {
            if content < 16 || (cell == s && s < 128) {
                continue;
            }
            let (w, h) = (
                (cols * cell).next_power_of_two(),
                (rows * cell).next_power_of_two(),
            );
            if w > max || h > max {
                continue;
            }
            let area = w as u64 * h as u64;
            if best.is_none_or(|b| area < b.0 || (area == b.0 && content > b.1)) {
                best = Some((area, content, cell, w, h));
            }
        }
        if let Some((_, content, cell, w, h)) = best {
            return Some((content, cell, w, h));
        }
        if s <= 16 {
            return None;
        }
        s /= 2;
    }
}

/// Grid `(cols, rows)` of an atlas of `n` cells: as square as possible.
fn grid_of(n: usize) -> (u32, u32) {
    let cols = (n as f32).sqrt().ceil().max(1.0) as u32;
    (cols, (n as u32).div_ceil(cols).max(1))
}

/// Cells of the charts that fit an atlas of sides at most `max` (cells of 16 px at least): plans
/// with [`plan_cells`]; when the cells do not fit, drops the split by aspect, then by face, then
/// folds the variants modulo the largest count that fits. Returns (cell per chart, cells,
/// by_face, by_aspect, variants kept when folded).
type FitPlan = (Vec<usize>, Vec<(usize, u8, f32)>, bool, bool, Option<usize>);
fn fit_cells(
    charts: &[(usize, u8, f32)],
    n_var: usize,
    mut by_face: bool,
    mut by_aspect: bool,
    pad: u32,
    max: u32,
) -> FitPlan {
    let fits = |n: usize| {
        let (c, r) = grid_of(n);
        atlas_grid(c, r, 16, pad, max).is_some()
    };
    loop {
        let (of, cells) = plan_cells(charts, n_var, by_face, by_aspect);
        if fits(cells.len()) {
            return (of, cells, by_face, by_aspect, None);
        }
        if by_aspect {
            by_aspect = false;
        } else if by_face {
            by_face = false;
        } else {
            break;
        }
    }
    let side = (max / (16 + 2 * pad)).max(1) as usize;
    let mut cap = (side * side).min(n_var.max(1));
    while cap > 1 && !fits(cap) {
        cap -= 1;
    }
    let folded: Vec<(usize, u8, f32)> = charts.iter().map(|&(v, k, a)| (v % cap, k, a)).collect();
    let (of, cells) = plan_cells(&folded, cap, false, false);
    (of, cells, false, false, Some(cap))
}

/// Power of two nearest above `size`, at most the largest power of two <= `max`.
fn pot_size(size: u32, max: u32) -> u32 {
    let cap = 1u32 << (31 - max.max(1).leading_zeros());
    size.max(1).next_power_of_two().min(cap)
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
/// `TEXCOORD_0`, adds `TANGENT`, embeds base (JPEG; RGBA PNG and `alphaMode: "BLEND"` when the
/// `.ftex` sets `alpha`) + ORM + normal (PNG) images, strips `_INST` and the extras. A GLB without textured material is returned unchanged (same bytes).
///
/// - tileable `.ftex`, one variant: `uv = metric uv / tile`, sampler `REPEAT`;
/// - several variants (`variants=`, per-instance params): atlas, one cell per variant; each UV
///   chart of an instance shows a random window of its cell at the metric scale (`tile` metres
///   per cell, shrunk uniformly when the chart is larger);
/// - non-tileable `.ftex`: the whole image fills each UV chart that shows it (`mat(layout=)`, see
///   [`layout_charts`]: by default the main chart of each instance and the charts shaped like it,
///   every chart when the `.ftex` reads `face`); the other charts sample a constant swatch in the
///   cell's padding: border average of the image (or `edge=`), flat normal;
/// - `.ftex` reading the inputs `face` / `aspect`: one atlas cell per (variant, face kind,
///   aspect cluster) in use, see `plan_cells`; each chart takes the cell of its kind and aspect.
/// - images: power-of-two sides, at most [`MAX_IMAGE`] (Quick Look / RealityKit), no extension.
///
/// Instances: `_INST` ids (param index = id - 1); faces without id are split in connected
/// components numbered by `order`.
pub fn bake_glb(
    glb_bytes: &[u8],
    base_dir: &Path,
    opts: &BakeOpts,
) -> Result<(Vec<u8>, Report), String> {
    // the renders of the bake run nested in its parallel loops: keep them all on the
    // large-stack render pool
    crate::on_render_pool(|| bake_glb_here(glb_bytes, base_dir, opts))
}

fn bake_glb_here(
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

/// Normal map of `mat(detail=)`: a tileable `.ftex` whose `height` is fine relief repeated every
/// `detail_tile` metres on `TEXCOORD_1`. It takes the seed and the params it declares of the
/// material. Returns (RGB bytes, side in pixels, metres per tile).
fn bake_detail(
    tex: &TexRef,
    base_dir: &Path,
    opts: &BakeOpts,
    set: &[(String, Value)],
    max_size: u32,
) -> Result<(Vec<u8>, u32, f32), String> {
    let r = TexRef {
        src: tex.detail.clone(),
        ..TexRef::default()
    };
    let src = load_source(&r, base_dir, opts).map_err(|e| format!("detail=: {e}"))?;
    let prog = crate::parse(&src).map_err(|e| format!("detail=: {e}"))?;
    let own: Vec<(String, Value)> = set
        .iter()
        .filter(|(k, _)| prog.params.iter().any(|q| &q.name == k))
        .cloned()
        .collect();
    let c = crate::compile_with(&prog, tex.seed, &own).map_err(|e| format!("detail=: {e}"))?;
    if !c.tile {
        return Err("detail=: the .ftex must tile (header `size N tile`)".into());
    }
    if c.height.is_none() {
        return Err("detail=: the .ftex sets no `height` (a detail is relief only)".into());
    }
    let size = pot_size(c.size.clamp(16, max_size), max_size);
    let img = crate::render(&c, size, c.aa);
    let rgb = output::normals(&img)
        .iter()
        .flat_map(|n| {
            [
                q8(n[0] * 0.5 + 0.5),
                q8(n[1] * 0.5 + 0.5),
                q8(n[2] * 0.5 + 0.5),
            ]
        })
        .collect();
    let tile = if tex.detail_tile > 0.0 {
        tex.detail_tile
    } else {
        0.1
    };
    Ok((rgb, size, tile))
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
) -> Result<(String, Vec<String>), String> {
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
    // Faces that show the image of a non-tile texture; the others get the edge colour.
    let layout = parse_layout(&tex.layout)?;
    let edge_rgb = if tex.edge.is_empty() {
        None
    } else {
        Some(crate::parse::parse_color(&tex.edge).ok_or_else(|| {
            format!(
                "edge=\"{}\": not a colour (use \"#rrggbb\" or a name)",
                tex.edge
            )
        })?)
    };
    let mut warn: Vec<String> = vec![];
    if tex.size > 0 && !tex.size.is_power_of_two() {
        warn.push(format!(
            "size={} of '{name}' rounds up to {} (images are powers of two)",
            tex.size,
            tex.size.next_power_of_two()
        ));
    }
    if !c0.uses_color && !free_input("color") {
        warn.push(format!(
            "color= of '{name}' ignored: the .ftex neither reads `color` nor declares `param color`"
        ));
    }
    if c0.tile && (layout.is_some() || edge_rgb.is_some()) {
        warn.push(format!(
            "layout=/edge= of '{name}' ignored: the texture tiles (they apply to non-tile textures)"
        ));
    }
    let one_tile = c0.tile && n_var <= 1 && !by_face;
    if tex.shift && !one_tile {
        warn.push(format!(
            "shift= of '{name}' ignored: it offsets a single repeating tile (a tiling texture, variants=1, no per-face input)"
        ));
    }
    let mode = if c0.tile {
        Layout::All
    } else {
        layout.unwrap_or(if by_face { Layout::All } else { Layout::Main })
    };

    type Baked = (Maps, Vec<Vec<[f32; 2]>>, u32, String, Option<f32>);
    let (maps, uvs, wrap, info, text_px): Baked = if one_tile {
        if auto {
            size = auto_size(
                size,
                text_fraction(std::slice::from_ref(&c0)),
                0.0,
                auto_limit,
            );
        }
        // power of two: REPEAT textures and Quick Look / RealityKit
        size = pot_size(size, max_size);
        let img = crate::render(&c0, size, c0.aa);
        let n = output::normals(&img);
        let mut m = Maps::new(size, size, c0.alpha.is_some(), c0.emit.is_some());
        m.paste(&img, &n, 0, 0, 0);
        // `shift=1`: each instance shows the tile from its own random offset, keyed like the
        // variants (tagged instances by their list index, free ones by position order)
        let off = |l: u32| -> [f32; 2] {
            if !tex.shift {
                return [0.0; 2];
            }
            let l = l as usize;
            let key = inst_idx[l] as u32 | u32::from(fixed[l].is_some()) << 31;
            let h = crate::noise::hash_u32(seed ^ key.wrapping_mul(0x9E37_79B1) ^ 0x5A1F);
            [
                crate::noise::u01(h),
                crate::noise::u01(crate::noise::hash_u32(h ^ 1)),
            ]
        };
        let uvs = geo
            .iter()
            .map(|g| {
                g.uvc
                    .iter()
                    .zip(&g.lab)
                    .map(|(uv, &l)| {
                        let o = off(l);
                        [uv[0] / tile_m + o[0], uv[1] / tile_m + o[1]]
                    })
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
        let mut stats: Vec<ChartStat> = vec![];
        for g in &geo {
            let (chart, nc) = charts(g);
            let (bb, kind, va) = chart_info(g, &chart, nc, up);
            let mut variant = vec![0usize; nc];
            let mut inst = vec![0u32; nc];
            for (t, &ch) in chart.iter().enumerate() {
                variant[ch as usize] = var[g.lab[t * 3] as usize];
                inst[ch as usize] = g.lab[t * 3];
            }
            let off = all.len();
            all.extend((0..nc).map(|k| {
                (
                    variant[k],
                    kind[k],
                    (bb[k][2] - bb[k][0]) / (bb[k][3] - bb[k][1]),
                )
            }));
            stats.extend((0..nc).map(|k| ChartStat {
                inst: inst[k],
                area: va[k].1,
                n: va[k].0,
                kind: kind[k],
                aspect: all[off + k].2,
            }));
            per_geo.push((chart, bb, off));
        }
        let n_charts = all.len();
        let shows = layout_charts(&stats, mode);
        let n_edge = shows.iter().filter(|s| !**s).count();
        // Cells are planned for the charts showing the image; the edge charts of an instance take
        // the swatch of the cell of its largest such chart (or of its largest chart).
        let mut anchor: HashMap<u32, usize> = HashMap::new();
        for (i, c) in stats.iter().enumerate() {
            let a = anchor.entry(c.inst).or_insert(i);
            let b = (shows[*a], stats[*a].area);
            if (shows[i], c.area) > b {
                *a = i;
            }
        }
        let planned: Vec<usize> = (0..n_charts)
            .filter(|&i| shows[i] || anchor[&stats[i].inst] == i)
            .collect();
        let sub: Vec<(usize, u8, f32)> = planned.iter().map(|&i| all[i]).collect();
        let pad = 8u32;
        let (want_face, want_aspect) = (by_face, by_aspect);
        let (sub_cell, cells, by_face, by_aspect, folded) =
            fit_cells(&sub, n_var, by_face, by_aspect, pad, MAX_IMAGE);
        if let Some(cap) = folded {
            warn.push(format!(
                "'{name}': {n_var} variants do not fit a {MAX_IMAGE}px atlas; \
                 {cap} kept (the others reuse them), no split by face/aspect"
            ));
        } else if (want_face, want_aspect) != (by_face, by_aspect) {
            warn.push(format!(
                "'{name}': {n_var} variants split by {} do not fit a {MAX_IMAGE}px atlas; \
                 no split by {}",
                if want_face && want_aspect {
                    "face/aspect"
                } else if want_face {
                    "face"
                } else {
                    "aspect"
                },
                if want_face && !by_face {
                    "face/aspect"
                } else {
                    "aspect"
                },
            ));
        }
        let mut cell_of = vec![usize::MAX; n_charts];
        for (&i, &c) in planned.iter().zip(&sub_cell) {
            cell_of[i] = c;
        }
        for i in 0..n_charts {
            if cell_of[i] == usize::MAX {
                cell_of[i] = cell_of[anchor[&stats[i].inst]];
            }
        }
        let n_cells = cells.len();
        // atlas: grid of square cells, one per cell, power-of-two sides
        let (cols, rows) = grid_of(n_cells);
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
            // a non-tile texture also follows the size of the largest face showing it
            let extent = if c0.tile {
                0.0
            } else {
                per_geo
                    .iter()
                    .flat_map(|g| g.1.iter().enumerate().map(move |(k, b)| (g.2 + k, b)))
                    .filter(|(i, _)| shows[*i])
                    .map(|(_, b)| (b[2] - b[0]).max(b[3] - b[1]))
                    .fold(0.0, f32::max)
            };
            let mut want = auto_size(size, text_fraction(&compiled), extent, auto_limit);
            // the automatic increase never makes the atlas exceed its limit
            while want > size && cols * want > MAX_IMAGE {
                want /= 2;
            }
            size = want;
        }
        let size0 = size;
        let (content, cell_px, aw, ah) = atlas_grid(cols, rows, size, pad, MAX_IMAGE)
            .ok_or_else(|| format!("'{name}': {n_cells} cells do not fit a {MAX_IMAGE}px atlas"))?;
        size = content;
        // cells whose programs fold to the same tree (an input or parameter they do not read)
        // are rendered once
        let mut first: HashMap<String, usize> = HashMap::new();
        let src: Vec<usize> = compiled
            .iter()
            .enumerate()
            .map(|(i, c)| *first.entry(c.render_key()).or_insert(i))
            .collect();
        let uniq: Vec<usize> = (0..compiled.len()).filter(|&i| src[i] == i).collect();
        let done: Vec<(Images, Vec<[f32; 3]>)> = uniq
            .par_iter()
            .map(|&i| {
                let c = &compiled[i];
                let img = crate::render(c, size, c.aa);
                let n = output::normals(&img);
                (img, n)
            })
            .collect();
        let at: HashMap<usize, usize> = uniq.iter().enumerate().map(|(k, &i)| (i, k)).collect();
        let imgs: Vec<&(Images, Vec<[f32; 3]>)> = src.iter().map(|i| &done[at[i]]).collect();
        let text_px = compiled
            .iter()
            .filter_map(|c| c.text_px(size))
            .reduce(f32::min);
        // Edge swatch of each cell: its border average (or `edge=`), flat normal, painted in the
        // top-left corner of the cell's padding.
        let swatch: Vec<([f32; 3], f32, f32)> = imgs
            .iter()
            .map(|(img, _)| {
                let (c, r, mt) = border_average(img);
                (edge_rgb.unwrap_or(c), r, mt)
            })
            .collect();
        let mut m = Maps::new(aw, ah, c0.alpha.is_some(), c0.emit.is_some());
        // unused atlas area: mean swatch (keeps distant mip levels neutral)
        let k = swatch.len().max(1) as f32;
        let mean = swatch.iter().fold(([0.0f32; 3], 0.0f32, 0.0f32), |a, s| {
            (
                [
                    a.0[0] + s.0[0] / k,
                    a.0[1] + s.0[1] / k,
                    a.0[2] + s.0[2] / k,
                ],
                a.1 + s.1 / k,
                a.2 + s.2 / k,
            )
        });
        m.fill(0, 0, aw, ah, mean);
        for (v, (img, n)) in imgs.into_iter().enumerate() {
            let (cx, cy) = (v as u32 % cols, v as u32 / cols);
            m.paste(img, n, cx * cell_px + pad, cy * cell_px + pad, pad);
            if n_edge > 0 {
                m.fill(cx * cell_px, cy * cell_px, pad, pad, swatch[v]);
            }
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
                        let cell = cell_of[off + ch as usize] as u32;
                        if !shows[off + ch as usize] {
                            // edge chart: isotropic, 2 px across, centred in the swatch
                            let k = 2.0 / w.max(h);
                            let (x0, y0) = (
                                (cell % cols * cell_px) as f32 + pad as f32 * 0.5,
                                (cell / cols * cell_px) as f32 + pad as f32 * 0.5,
                            );
                            return [
                                (x0 + (uv[0] - 0.5 * (b[0] + b[2])) * k) / aw as f32,
                                (y0 + (uv[1] - 0.5 * (b[1] + b[3])) * k) / ah as f32,
                            ];
                        }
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
                        let (x0, y0) = (
                            (cell % cols * cell_px + pad) as f32,
                            (cell / cols * cell_px + pad) as f32,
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
            // the content shrinks by the padding when the cell is the power of two
            if size + 2 * pad < size0 {
                format!(" (size {size0}->{size})")
            } else {
                String::new()
            },
            if c0.tile {
                format!("{tile_m} m per cell")
            } else if n_edge > 0 {
                format!(
                    "image on {} of {n_charts} faces, edge colour on {n_edge}",
                    n_charts - n_edge
                )
            } else {
                format!("image on {n_charts} faces")
            }
        );
        (m, uvs, CLAMP_TO_EDGE, info, text_px)
    };

    // --- detail: its normal map replaces the texture's own, on metric TEXCOORD_1
    let detail = if tex.detail.is_empty() {
        None
    } else {
        if c0.height.is_some() {
            warn.push(format!(
                "height of '{name}' dropped: detail= supplies the only normal map (glTF has one per material)"
            ));
        }
        Some(bake_detail(tex, base_dir, opts, &set, max_size)?)
    };
    // --- geometry: weld + tangents (drops `_INST`); tangents follow the normal map's UVs
    let mut nv1 = 0;
    for (g, uv) in geo.iter().zip(&uvs) {
        let uv1: Vec<[f32; 2]> = match &detail {
            Some((_, _, dt)) => g.uvc.iter().map(|u| [u[0] / dt, u[1] / dt]).collect(),
            None => vec![],
        };
        let (pos, nrm, uv, uv1, idx) = uvgen::compact2(&g.pc, &g.nc, uv, &uv1);
        let tan = uvgen::tangents(&pos, &nrm, if detail.is_some() { &uv1 } else { &uv }, &idx);
        nv1 += pos.len();
        glb.set_geometry(g.p, &pos, &nrm, &idx, Some(&uv), Some(&tan));
        if detail.is_some() {
            glb.set_uv1(g.p, &uv1);
        }
    }
    // --- images + material
    let q = opts.jpeg_quality.clamp(1, 100);
    // with `alpha`: RGBA PNG base colour (JPEG has no alpha), blended material
    let (b, (o, n)) = rayon::join(
        || match &maps.alpha {
            None => jpeg_bytes(maps.w, maps.h, &maps.base, q),
            Some(a) => {
                let rgba: Vec<u8> = maps
                    .base
                    .chunks_exact(3)
                    .zip(a)
                    .flat_map(|(c, &a)| [c[0], c[1], c[2], a])
                    .collect();
                png_bytes(maps.w, maps.h, 4, &rgba)
            }
        },
        // ORM and normals as JPEG too (4:4:4): a noisy normal map barely compresses as PNG
        // (3-4x the size); normals keep a higher quality floor
        || {
            rayon::join(
                || jpeg_bytes(maps.w, maps.h, &maps.orm, q),
                || match &detail {
                    Some((rgb, ds, _)) => jpeg_bytes(*ds, *ds, rgb, q.max(NORMAL_JPEG_Q)),
                    None => jpeg_bytes(maps.w, maps.h, &maps.nrm, q.max(NORMAL_JPEG_Q)),
                },
            )
        },
    );
    let (b, o, n) = (b?, o?, n?);
    // `emit`: emissive colour, encoded like the opaque base colour
    let e = match &maps.emit {
        Some(e) => Some(jpeg_bytes(maps.w, maps.h, e, q)?),
        None => None,
    };
    let bytes = b.len() + o.len() + n.len() + e.as_ref().map_or(0, Vec::len);
    *image_bytes += bytes;
    if bytes > MAT_BYTES_WARN {
        warn.push(format!(
            "textures of '{name}' are {} KB (> {} KB) — lower size= or share one mat() across parts",
            bytes / 1024,
            MAT_BYTES_WARN / 1024
        ));
    }
    let s = glb.add_sampler(wrap);
    let base_mime = if maps.alpha.is_some() {
        "image/png"
    } else {
        "image/jpeg"
    };
    let ib = glb.add_image(b, base_mime, &format!("{name}_base"));
    let io = glb.add_image(o, "image/jpeg", &format!("{name}_orm"));
    let inn = glb.add_image(n, "image/jpeg", &format!("{name}_normal"));
    let tb = glb.add_texture(ib, s, &format!("{name}_base"));
    let to = glb.add_texture(io, s, &format!("{name}_orm"));
    let (sn, tc) = if detail.is_some() {
        (glb.add_sampler(REPEAT), 1)
    } else {
        (s, 0)
    };
    let tn = glb.add_texture(inn, sn, &format!("{name}_normal"));
    glb.set_pbr_textures(mi, Some(tb), Some(to), Some((tn, tc)));
    if maps.alpha.is_some() {
        glb.set_alpha_blend(mi);
    }
    if let Some(e) = e {
        let ie = glb.add_image(e, "image/jpeg", &format!("{name}_emit"));
        let te = glb.add_texture(ie, s, &format!("{name}_emit"));
        glb.set_emissive_texture(mi, te);
    }
    let text = text_px
        .map(|p| format!(", text {p:.0} px"))
        .unwrap_or_default();
    Ok((
        format!(
            "{name}: {info}{text}{}, verts {nv0}->{nv1}, {} KB",
            detail
                .as_ref()
                .map(|(_, ds, dt)| format!(", detail {ds}px = {dt} m"))
                .unwrap_or_default(),
            bytes / 1024
        ),
        {
            warn.extend(text_px.and_then(|p| text_warning(name, p)));
            warn
        },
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

    #[test]
    fn bake_detail_normal_map_repeats_on_texcoord_1() {
        // 2 x 1 x 0.5 m box: tile 0.5 m for the colour (TEXCOORD_0 spans 4), detail every 0.1 m
        // for the relief (TEXCOORD_1 spans 20); the normal map is the detail's, read on UV 1.
        let detail = "size 32 tile\nbase = rgb(0.5)\nheight = fbm(pos*4)";
        for (src, layout) in [(TILE, ""), (LABEL, "main")] {
            let m = textured(
                make_box(2.0, 1.0, 0.5, 1),
                TexRef {
                    tile: 0.5,
                    detail: detail.into(),
                    detail_tile: 0.1,
                    layout: layout.into(),
                    ..tex(src)
                },
            );
            let (g, rep) = bake(&m);
            assert_clean(&g, 3);
            assert!(rep.warnings.is_empty(), "{:?}", rep.warnings);
            assert!(
                rep.lines[0].contains("detail 32px = 0.1 m"),
                "{}",
                rep.lines[0]
            );
            let nt = &g.json["materials"][0]["normalTexture"];
            assert_eq!(nt["texCoord"].as_u64(), Some(1));
            let t = &g.json["textures"][nt["index"].as_u64().unwrap() as usize];
            let smp = &g.json["samplers"][t["sampler"].as_u64().unwrap() as usize];
            assert_eq!(smp["wrapS"].as_u64(), Some(REPEAT as u64));
            let at = &g.json["meshes"][0]["primitives"][0]["attributes"];
            let (v, _) = g
                .accessor_f32(at["TEXCOORD_1"].as_u64().unwrap() as usize)
                .unwrap();
            let us: Vec<f32> = v.chunks_exact(2).map(|c| c[0]).collect();
            let span = us.iter().fold(f32::MIN, |a, &b| a.max(b))
                - us.iter().fold(f32::MAX, |a, &b| a.min(b));
            assert!((span - 20.0).abs() < 1e-3, "{span}");
            // the preview reads the normal map on TEXCOORD_1: forcing it onto TEXCOORD_0
            // changes the picture
            let view = crate::preview::parse_cam("1.5,1.2,1.8:0,0,0:40").unwrap();
            let shot = |g: &Glb| {
                crate::preview::Scene::from_bytes(&g.to_bytes().unwrap())
                    .unwrap()
                    .render(64, 48, view)
            };
            let mut g0 = Glb::from_bytes(&g.to_bytes().unwrap()).unwrap();
            g0.json["materials"][0]["normalTexture"]["texCoord"] = 0.into();
            assert_ne!(shot(&g), shot(&g0), "{layout}: TEXCOORD_1 ignored");
        }
        // the texture's own relief gives way to the detail, with a warning
        let bumpy = format!("{TILE}\nheight = fbm(pos*4)");
        let (_, rep) = bake(&textured(
            make_box(1.0, 1.0, 1.0, 1),
            TexRef {
                detail: detail.into(),
                ..tex(&bumpy)
            },
        ));
        assert!(
            rep.warnings.iter().any(|w| w.contains("dropped: detail=")),
            "{:?}",
            rep.warnings
        );
        // a detail must tile and carry relief
        for (d, msg) in [
            ("size 32\nbase = rgb(0.5)\nheight = fbm(pos*4)", "must tile"),
            ("size 32 tile\nbase = rgb(0.5)", "no `height`"),
        ] {
            let m = textured(
                make_box(1.0, 1.0, 1.0, 1),
                TexRef {
                    detail: d.into(),
                    ..tex(TILE)
                },
            );
            let glb = sculta_core::export::write_glb_bytes(&m, true).unwrap();
            let e = bake_glb(&glb, Path::new("."), &BakeOpts::default()).unwrap_err();
            assert!(e.contains(msg), "{e}");
        }
    }

    #[test]
    fn bake_shift_offsets_each_instance() {
        // two separate 0.5 m cubes, tile 0.5 m: without shift both tops start on a tile
        // boundary; with shift each instance has its own fractional offset
        let two = |shift: bool| {
            let mut a = make_box(0.5, 0.5, 0.5, 1);
            let mut b = make_box(0.5, 0.5, 0.5, 1);
            b.translate(Vec3::new(2.0, 0.0, 0.0));
            a.append_mesh(&b);
            let (g, _) = bake(&textured(
                a,
                TexRef {
                    tile: 0.5,
                    shift,
                    ..tex(TILE)
                },
            ));
            let fr: std::collections::BTreeSet<i32> = uvs(&g)
                .iter()
                .map(|p| ((p[0] - p[0].floor()) * 1000.0).round() as i32 % 1000)
                .collect();
            fr.len()
        };
        assert_eq!(two(false), 1);
        assert!(two(true) >= 2);
        // shift needs the single repeating tile: with variants it is reported as ignored
        let mut a = make_box(0.5, 0.5, 0.5, 1);
        let mut b = make_box(0.5, 0.5, 0.5, 1);
        b.translate(Vec3::new(2.0, 0.0, 0.0));
        a.append_mesh(&b);
        let (_, rep) = bake(&textured(
            a,
            TexRef {
                tile: 0.5,
                shift: true,
                variants: 2,
                ..tex(TILE)
            },
        ));
        assert!(
            rep.warnings.iter().any(|w| w.contains("shift= of")),
            "{:?}",
            rep.warnings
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
            rep.lines[0].contains("(auto size 64->1024)") && rep.lines[0].contains("text 22 px"),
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
            rep.lines[0].contains("atlas 256x256, ") && rep.lines[0].contains("text 120 px"),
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
            rep.lines[0].contains("atlas 256x256, ") && rep.lines[0].contains("text 5 px"),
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
    fn bake_ignores_text_masked_out_of_every_cell() {
        // labels drawn only on long faces (aspect >= 10): a cube shows none, so its tiny text
        // neither warns nor raises the size (the C-profile ends of a label rail)
        let masked = "size 256\nbase = rgb(text(\"AB\", size=0.02) * step(10, aspect))";
        let rep = bake_auto(&textured(make_box(0.1, 0.1, 0.1, 1), tex(masked)));
        assert!(rep.warnings.is_empty(), "{:?}", rep.warnings);
        assert!(!rep.lines[0].contains("text "), "{}", rep.lines[0]);
        // the same text shown on every face still warns at a forced size
        let shown = masked.replace("step(10, aspect)", "step(0.5, aspect)");
        let rep = bake_auto(&textured(
            make_box(0.1, 0.1, 0.1, 1),
            TexRef {
                size: 256,
                ..tex(&shown)
            },
        ));
        assert!(rep.lines[0].contains("text 5 px"), "{}", rep.lines[0]);
        assert_eq!(rep.warnings.len(), 1, "{:?}", rep.warnings);
        // masked by face kind (`step(e, x)` = x >= e): `step(0.5, face)*text(...)` (caps only) on a
        // sphere, whose single chart is a side, shows no text at a forced size; unmasked it warns
        let caps = "size 256\nbase = rgb(step(0.5, face)*text(\"AB\", size=0.02))";
        let sphere = || sculta_core::primitives::make_sphere(0.05, 24, 12, 1);
        for (src, warns) in [
            (caps.to_string(), 0),
            (caps.replace("step(0.5, face)*", ""), 1),
        ] {
            let rep = bake_auto(&textured(
                sphere(),
                TexRef {
                    size: 256,
                    ..tex(&src)
                },
            ));
            assert_eq!(rep.warnings.len(), warns, "{src}: {:?}", rep.warnings);
        }
        // a can label on the side only (`step(face, 0.5)`): legible, no warning from the caps
        let label = "size 256\nbase = rgb(step(face, 0.5)*text(\"AB\", size=0.3, aspect=aspect))";
        let can = make_cylinder(0.04, 0.12, 32, 1);
        let rep = bake_auto(&textured(can, tex(label)));
        assert!(
            rep.warnings.is_empty(),
            "{:?} {}",
            rep.warnings,
            rep.lines[0]
        );
    }

    #[test]
    fn bake_auto_size_follows_the_physical_size() {
        // non-tile texture: 1 px/mm of the largest face, at least 256 px; tiles keep their size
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
    fn bake_per_instance_equal_values_share_a_cell() {
        // values red, green, red (+ an equal number and a constant param): 2 cells, not 3
        let mut t = per_tints();
        t.per[0].1[2] = TexVal::Str("#ff0000".into());
        t.per.push(("k".into(), vec![TexVal::Num(1.0)]));
        t.src = "size 64\nparam teinte = #ffffff\nparam k = 0\nbase = teinte*k".into();
        let (g, rep) = bake(&textured(three_boxes(true), t));
        assert!(
            rep.lines[0].contains("3 instances, 2 variants"),
            "{}",
            rep.lines[0]
        );
        let (a, c) = (tint_at(&g, 0.0), tint_at(&g, 2.0));
        assert!(a[0] > 0.8 && c[0] > 0.8, "{a:?} {c:?}");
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
    fn bake_mat_color_feeds_the_color_input() {
        // `mat(color=[...])` reaches the .ftex as `color`, per instance (inst 3, 2, 1 along +X)
        let per = |src: &str| TexRef {
            per: vec![(
                "color".into(),
                vec![
                    TexVal::Str("#ff0000".into()),
                    TexVal::Str("#00ff00".into()),
                    TexVal::Str("#0000ff".into()),
                ],
            )],
            ..tex(src)
        };
        for src in [
            "size 64\nbase = color",
            "size 64\nparam color = #ffffff\nbase = color",
        ] {
            let (g, rep) = bake(&textured(three_boxes(true), per(src)));
            assert!(rep.warnings.is_empty(), "{:?}", rep.warnings);
            let (a, c) = (tint_at(&g, 0.0), tint_at(&g, 2.0));
            assert!(
                a[2] > 0.8 && a[0] < 0.2,
                "{src}: x=0 is instance 3 (blue): {a:?}"
            );
            assert!(
                c[0] > 0.8 && c[2] < 0.2,
                "{src}: x=2 is instance 1 (red): {c:?}"
            );
        }
        // a constant tints every instance; without color= the input is white
        let red = TexRef {
            set: vec![("color".into(), TexVal::Str("#ff0000".into()))],
            ..tex("size 64\nbase = color*0.5")
        };
        let (g, _) = bake(&textured(three_boxes(true), red));
        let a = tint_at(&g, 0.0);
        assert!((a[0] - 0.5).abs() < 0.02 && a[1] < 0.02, "{a:?}");
        let (g, _) = bake(&textured(
            three_boxes(true),
            tex("size 64\nbase = color*0.5"),
        ));
        let a = tint_at(&g, 0.0);
        assert!(
            (a[0] - 0.5).abs() < 0.02 && (a[0] - a[2]).abs() < 0.02,
            "{a:?}"
        );
        // a .ftex that does not take it: color= is ignored, with a warning
        let (_, rep) = bake(&textured(
            three_boxes(true),
            per("size 64\nbase = rgb(0.5)"),
        ));
        assert_eq!(rep.warnings.len(), 1, "{:?}", rep.warnings);
        assert!(
            rep.warnings[0].contains("color= of 'wood' ignored"),
            "{:?}",
            rep.warnings
        );
    }

    #[test]
    fn bake_layout_all_fills_each_face() {
        // `layout="all"`: every face of the box maps the whole image, its UVs span the full cell.
        let all = TexRef {
            layout: "all".into(),
            ..tex(LABEL)
        };
        let (g, rep) = bake(&textured(make_box(2.0, 1.0, 0.5, 1), all));
        assert_clean(&g, 3);
        assert!(
            rep.lines[0].contains("image on 6 faces"),
            "{}",
            rep.lines[0]
        );
        let uv = uvs(&g);
        let (lo, hi) = uv
            .iter()
            .fold((f32::MAX, f32::MIN), |(l, h), p| (l.min(p[0]), h.max(p[0])));
        // one 64 px cell with 8 px padding, in a 128 px atlas: [8.5, 71.5] / 128
        assert!(
            (lo - 8.5 / 128.0).abs() < 1e-4 && (hi - 71.5 / 128.0).abs() < 1e-4,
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
    fn bake_alpha_gives_rgba_png_and_blend() {
        // without alpha: JPEG base colour, no alphaMode
        let (g, _) = bake(&textured(bevelled_slab(), tex(LABEL)));
        let mat = &g.json["materials"][0];
        assert!(mat.get("alphaMode").is_none(), "{mat}");
        let bi = &g.json["images"][0];
        assert_eq!(bi["mimeType"], "image/jpeg");
        // with alpha: RGBA PNG carrying it, alphaMode BLEND (atlas and tile paths)
        for src in [
            "size 64\nbase = rgb(1,0,0)\nalpha = uv.x",
            "size 64 tile\nbase = rgb(1,0,0)\nalpha = 0.25",
        ] {
            let (g, _) = bake(&textured(bevelled_slab(), tex(src)));
            let mat = &g.json["materials"][0];
            assert_eq!(mat["alphaMode"], "BLEND", "{src}: {mat}");
            let t = mat["pbrMetallicRoughness"]["baseColorTexture"]["index"]
                .as_u64()
                .unwrap() as usize;
            let img = &g.json["images"][g.json["textures"][t]["source"].as_u64().unwrap() as usize];
            assert_eq!(img["mimeType"], "image/png", "{src}");
            let b = g
                .blob(img["bufferView"].as_u64().unwrap() as usize)
                .unwrap();
            let mut r = png::Decoder::new(std::io::Cursor::new(b))
                .read_info()
                .unwrap();
            assert_eq!(r.info().color_type, png::ColorType::Rgba, "{src}");
            let mut buf = vec![0; r.output_buffer_size().unwrap()];
            r.next_frame(&mut buf).unwrap();
            let alphas: Vec<u8> = buf.chunks_exact(4).map(|p| p[3]).collect();
            assert!(alphas.iter().any(|&a| a < 200), "{src}: alpha lost");
        }
    }

    #[test]
    fn bake_emit_gives_an_emissive_texture() {
        // without emit: no emissive texture, no factor
        let (g, _) = bake(&textured(bevelled_slab(), tex(LABEL)));
        let mat = &g.json["materials"][0];
        assert!(mat.get("emissiveTexture").is_none() && mat.get("emissiveFactor").is_none());
        assert_eq!(g.json["images"].as_array().unwrap().len(), 3);
        let src = "size 64\nbase = rgb(0.1)\nemit = rgb(1,0.8,0)*text(\"7\", size=0.6)";
        for (factor, want) in [
            ([0.0; 3], [1.0, 1.0, 1.0]),
            ([0.5, 0.25, 0.0], [0.5, 0.25, 0.0]),
        ] {
            let mut m = textured(bevelled_slab(), tex(src));
            m.materials[0].emissive = factor;
            for tile in [false, true] {
                let mut m = m.clone();
                if tile {
                    m.materials[0].tex =
                        Some(Box::new(tex(&src.replace("size 64", "size 64 tile"))));
                }
                let (g, _) = bake(&m);
                let mat = &g.json["materials"][0];
                let f: Vec<f64> = mat["emissiveFactor"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|x| x.as_f64().unwrap())
                    .collect();
                // the export stores mat(emissive=) in linear light
                for k in 0..3 {
                    let w = if factor == [0.0; 3] {
                        want[k]
                    } else {
                        srgb_to_linear(want[k])
                    };
                    assert!((f[k] - w as f64).abs() < 1e-4, "{mat}");
                }
                let t = mat["emissiveTexture"]["index"].as_u64().unwrap() as usize;
                let img =
                    &g.json["images"][g.json["textures"][t]["source"].as_u64().unwrap() as usize];
                assert_eq!(img["mimeType"], "image/jpeg");
                let b = g
                    .blob(img["bufferView"].as_u64().unwrap() as usize)
                    .unwrap();
                let px = jpeg_decoder::Decoder::new(std::io::Cursor::new(b))
                    .decode()
                    .unwrap();
                // glyph lit (yellow), background dark
                assert!(px
                    .chunks_exact(3)
                    .any(|p| p[0] > 200 && p[1] > 150 && p[2] < 80));
                assert!(px.chunks_exact(3).filter(|p| p[0] < 30).count() > px.len() / 6);
            }
        }
        // `emit` must be a colour or a grey level
        let e = crate::build("base = rgb(1)\nemit = vec(1,2)", 1)
            .err()
            .unwrap()
            .to_string();
        assert!(e.contains("'emit' must be rgb"), "{e}");
    }

    #[test]
    fn bake_many_variants_by_face_and_aspect_stays_within_max_image() {
        // the reported repro: 4096 bevelled boxes, variants=4096, a .ftex reading face and
        // aspect (12288+ cells, more than the 16384 cells of 16 px a 4096 px atlas holds)
        let one = sculta_core::ops::bevel_edges(
            &make_box(0.4, 0.2, 0.1, 1),
            &sculta_core::selector::EdgeSelector::OuterRim,
            0.01,
            1,
            2,
        )
        .unwrap();
        let mut m = PolyMesh::default();
        for k in 0..4096u32 {
            let mut b = one.clone();
            b.translate(Vec3::new((k % 64) as f64, (k / 64) as f64, 0.0));
            m.append_mesh(&b);
        }
        let src = "size 16\nbase = rgb(face*0.3, aspect*0.1, uv.x)";
        let (g, rep) = bake(&textured(
            m,
            TexRef {
                variants: 4096,
                ..tex(src)
            },
        ));
        for img in g.json["images"].as_array().unwrap() {
            let b = g
                .blob(img["bufferView"].as_u64().unwrap() as usize)
                .unwrap();
            let (w, h) = if img["mimeType"] == "image/png" {
                let r = png::Decoder::new(std::io::Cursor::new(b))
                    .read_info()
                    .unwrap();
                (r.info().width, r.info().height)
            } else {
                let mut d = jpeg_decoder::Decoder::new(b);
                d.read_info().unwrap();
                let i = d.info().unwrap();
                (i.width as u32, i.height as u32)
            };
            assert!(w <= MAX_IMAGE && h <= MAX_IMAGE, "{w}x{h}: {:?}", rep.lines);
        }
        assert!(
            rep.warnings
                .iter()
                .any(|w| w.contains("no split by aspect")),
            "{:?}",
            rep.warnings
        );
    }

    #[test]
    fn fit_cells_never_exceeds_the_atlas_limit() {
        // max 256 px with 8 px padding: at most 8 x 8 = 64 cells of 16 px
        let fits = |cells: &[(usize, u8, f32)]| {
            let (c, r) = grid_of(cells.len());
            atlas_grid(c, r, 16, 8, 256).is_some_and(|g| g.2 <= 256 && g.3 <= 256)
        };
        // 20 variants x 3 face kinds x 2 aspects = 120 cells: aspect dropped, 60 by face fit
        let ch: Vec<(usize, u8, f32)> = (0..20)
            .flat_map(|v| (0..3u8).flat_map(move |k| [(v, k, 1.0), (v, k, 4.0)]))
            .collect();
        let (of, cells, f, a, folded) = fit_cells(&ch, 20, true, true, 8, 256);
        assert_eq!((cells.len(), f, a, folded), (60, true, false, None));
        assert!(fits(&cells) && of.iter().all(|&c| c < cells.len()));
        // 30 variants x 3 face kinds = 90: face dropped too, 30 cells
        let ch: Vec<(usize, u8, f32)> = (0..30)
            .flat_map(|v| (0..3u8).map(move |k| (v, k, 1.0)))
            .collect();
        let (_, cells, f, a, folded) = fit_cells(&ch, 30, true, true, 8, 256);
        assert_eq!((cells.len(), f, a, folded), (30, false, false, None));
        // 4096 variants: folded to 64, each chart keeps its variant modulo 64
        let ch: Vec<(usize, u8, f32)> = (0..4096).map(|v| (v, 0, 1.0)).collect();
        let (of, cells, f, a, folded) = fit_cells(&ch, 4096, true, true, 8, 256);
        assert_eq!((cells.len(), f, a, folded), (64, false, false, Some(64)));
        assert!(fits(&cells));
        assert!(ch.iter().zip(&of).all(|(c, &o)| cells[o].0 == c.0 % 64));
        // the real limit: the 4096-box repro (3 face kinds x 2+ aspects) stays within 4096 px
        let ch: Vec<(usize, u8, f32)> = (0..4096)
            .flat_map(|v| (0..3u8).flat_map(move |k| [(v, k, 1.0), (v, k, 3.0)]))
            .collect();
        let (_, cells, _, _, _) = fit_cells(&ch, 4096, true, true, 8, MAX_IMAGE);
        let (c, r) = grid_of(cells.len());
        let g = atlas_grid(c, r, 1024, 8, MAX_IMAGE).unwrap();
        assert!(g.2 <= MAX_IMAGE && g.3 <= MAX_IMAGE, "{g:?}");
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
    fn bake_cylinder_uv_frame_per_axis() {
        // Pins the SPEC: for cyl(axis=a) (rotations as in sculta-lang), the script direction
        // at u = 0 (seam), 0.25, 0.5, and the end where the image top (v = 0) is.
        // Script (Z up, front -Y) -> glTF: (x, y, z) -> (x, z, -y).
        let gl = |v: [f32; 3]| [v[0], v[2], -v[1]];
        let dot = |a: &[f32], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        type Dir = [f32; 3];
        let (px, nx, py, ny, pz, nz): (Dir, Dir, Dir, Dir, Dir, Dir) = (
            [1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, -1.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.0, 0.0, -1.0],
        );
        // (axis, rotation, u = 0, u = 0.25, u = 0.5, image top)
        for (axis, r, u0, u25, u50, top) in [
            ("z", [0.0, 0.0, 0.0], nx, ny, px, pz),
            ("x", [0.0, 90.0, 0.0], pz, ny, nz, px),
            ("y", [90.0, 0.0, 0.0], nx, pz, px, py),
        ] {
            let mut m = make_cylinder(0.17, 0.15, 32, 1);
            m.rotate_deg(r[0], r[1], r[2]);
            let (g, _) = bake(&textured(m, tex("size 64\nbase = rgb(uv.x, uv.y, 0)")));
            let at = |d: Dir| tint_where(&g, |_, n| dot(n, gl(d)) > 0.97);
            let (a, b) = (at(u25), at(u50));
            assert!((a[0] - 0.25).abs() < 0.03, "axis {axis}: u {a:?}");
            assert!((b[0] - 0.5).abs() < 0.03, "axis {axis}: u {b:?}");
            // just past the seam: u near 0 on the side of u = 0.25
            let s = [
                u0[0] + 0.36 * u25[0],
                u0[1] + 0.36 * u25[1],
                u0[2] + 0.36 * u25[2],
            ];
            let l = dot(&s, s).sqrt();
            let c = tint_where(&g, |_, n| dot(n, gl(s)) / l > 0.99);
            assert!(c[0] < 0.1, "axis {axis}: seam {c:?}");
            // image top (v = 0) at the `top` end of the axis
            let v = tint_where(&g, |p, n| dot(n, gl(u25)) > 0.97 && dot(p, gl(top)) > 0.0);
            assert!(v[1] < 0.05, "axis {axis}: v {v:?}");
        }
    }

    #[test]
    fn bake_aspect_input_follows_each_face() {
        // 2 x 1 x 0.5 m box: front/back 4:1, left/right and top/bottom 2:1 -> two cells
        let src = TexRef {
            layout: "all".into(),
            ..tex("size 64\nbase = rgb(aspect/8, 0, 0)")
        };
        let (g, rep) = bake(&textured(make_box(2.0, 1.0, 0.5, 1), src));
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
        // 2 cells of 64 + 2 x 8 px: 160 px, in a 256 px wide atlas
        let (uv, w) = (uvs(&g), 256.0);
        let span = uv[..4].iter().map(|p| p[0]).fold(f32::MIN, f32::max)
            - uv[..4].iter().map(|p| p[0]).fold(f32::MAX, f32::min);
        assert!((span * w - 32.0).abs() < 0.6, "{}", span * w);
    }

    #[test]
    fn bake_smooth_side_is_one_chart() {
        // Cylinder side (analytic UVs, 32 facets): one continuous chart, caps apart.
        let (_, rep) = bake(&textured(make_cylinder(0.5, 1.0, 32, 1), tex(LABEL)));
        assert!(
            rep.lines[0].contains("of 3 faces") || rep.lines[0].contains("of 4 faces"),
            "{}",
            rep.lines[0]
        );
    }

    /// Per triangle of the baked mesh: (3D area, atlas footprint in px, singular values of the
    /// 3D -> atlas px map, largest then smallest, in px per metre).
    fn mapping(g: &Glb) -> Vec<(f64, f64, f64, f64)> {
        let p = g.primitives()[0];
        let (pos, _, idx) = g.read_primitive(p).unwrap();
        let uv = uvs(g);
        let img = &g.json["images"][0];
        let mut dec = jpeg_decoder::Decoder::new(
            g.blob(img["bufferView"].as_u64().unwrap() as usize)
                .unwrap(),
        );
        dec.decode().unwrap();
        let info = dec.info().unwrap();
        let (w, h) = (info.width as f64, info.height as f64);
        idx.chunks_exact(3)
            .map(|t| {
                let q = |i: u32| {
                    let v = pos[i as usize];
                    [v[0] as f64, v[1] as f64, v[2] as f64]
                };
                let px = |i: u32| [uv[i as usize][0] as f64 * w, uv[i as usize][1] as f64 * h];
                let (a, b, c) = (q(t[0]), q(t[1]), q(t[2]));
                let e1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                let e2 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
                let l1 = (e1[0] * e1[0] + e1[1] * e1[1] + e1[2] * e1[2]).sqrt();
                let x = [e1[0] / l1, e1[1] / l1, e1[2] / l1];
                let (x2, cr) = (
                    e2[0] * x[0] + e2[1] * x[1] + e2[2] * x[2],
                    [
                        e1[1] * e2[2] - e1[2] * e2[1],
                        e1[2] * e2[0] - e1[0] * e2[2],
                        e1[0] * e2[1] - e1[1] * e2[0],
                    ],
                );
                let area2 = (cr[0] * cr[0] + cr[1] * cr[1] + cr[2] * cr[2]).sqrt();
                let y2 = area2 / l1;
                let (ua, ub, uc) = (px(t[0]), px(t[1]), px(t[2]));
                let d1 = [ub[0] - ua[0], ub[1] - ua[1]];
                let d2 = [uc[0] - ua[0], uc[1] - ua[1]];
                // M * [(l1, 0), (x2, y2)] = [d1, d2]
                let m = [
                    [d1[0] / l1, (d2[0] - d1[0] / l1 * x2) / y2],
                    [d1[1] / l1, (d2[1] - d1[1] / l1 * x2) / y2],
                ];
                let (p0, p1) = (
                    m[0][0] * m[0][0] + m[1][0] * m[1][0],
                    m[0][1] * m[0][1] + m[1][1] * m[1][1],
                );
                let r = m[0][0] * m[0][1] + m[1][0] * m[1][1];
                let (tr, det) = (p0 + p1, p0 * p1 - r * r);
                let disc = (tr * tr / 4.0 - det).max(0.0).sqrt();
                let (s1, s2) = ((tr / 2.0 + disc).sqrt(), (tr / 2.0 - disc).max(0.0).sqrt());
                let fp = [ua, ub, uc].iter().fold(0.0f64, |m, u| {
                    m.max((u[0] - ua[0]).abs()).max((u[1] - ua[1]).abs())
                });
                (area2 / 2.0, fp, s1, s2)
            })
            .collect()
    }

    /// No face of a non-tile texture gets a degenerate or squeezed image: every triangle either
    /// samples the edge swatch (footprint under 2.5 px, isotropic) or maps the image with the
    /// anisotropy of the largest face within x1.5, and none collapses (smallest scale > 0).
    fn assert_no_smear(g: &Glb, what: &str) -> Result<(), String> {
        let tris = mapping(g);
        let layout: Vec<_> = tris.iter().filter(|t| t.1 > 2.5).collect();
        let main = layout
            .iter()
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .ok_or(format!("{what}: no face shows the image"))?;
        let ref_anis = main.2 / main.3;
        for t in &tris {
            if !(t.3 > 1e-6 * t.2 && t.3 > 0.0) {
                return Err(format!("{what}: degenerate mapping {t:?}"));
            }
            let anis = t.2 / t.3;
            if t.1 <= 2.5 {
                if anis > 1.01 {
                    return Err(format!("{what}: edge face not isotropic {t:?}"));
                }
            } else if !(ref_anis / 1.5..=ref_anis * 1.5).contains(&anis) {
                return Err(format!(
                    "{what}: image squeezed x{:.1} against the main face ({t:?})",
                    anis / ref_anis
                ));
            }
        }
        Ok(())
    }

    fn non_tile_shapes() -> Vec<(&'static str, PolyMesh)> {
        let wedge = sculta_core::primitives::make_extrude_2d(
            &[
                (0.150, -0.01),
                (0.212, -0.015),
                (0.212, 0.015),
                (0.150, 0.01),
            ],
            0.0,
            0.02,
            1,
        )
        .unwrap();
        vec![
            ("slab", make_box(1.8, 0.9, 0.02, 1)),
            ("board", make_box(0.6, 0.02, 0.4, 1)),
            ("cube", make_box(0.1, 0.1, 0.1, 1)),
            ("chip", make_cylinder(0.03, 0.01, 8, 1)),
            ("can", make_cylinder(0.037, 0.11, 28, 1)),
            (
                "cone",
                sculta_core::primitives::make_cone(0.036, 0.018, 0.08, 8, 1),
            ),
            ("wedge", wedge),
            ("bevelled slab", bevelled_slab()),
        ]
    }

    /// 1.8 x 0.9 x 0.04 slab, outer rim bevelled, turned upside down: one bevel strip continues
    /// the UVs of the face now on top.
    fn bevelled_slab() -> PolyMesh {
        let mut m = sculta_core::ops::bevel_edges(
            &make_box(1.8, 0.9, 0.04, 1),
            &sculta_core::selector::EdgeSelector::OuterRim,
            0.014,
            1,
            2,
        )
        .unwrap();
        m.rotate_deg(180.0, 0.0, 0.0);
        m
    }

    #[test]
    fn bake_non_tile_never_smears_the_image() {
        for (what, m) in non_tile_shapes() {
            let (g, rep) = bake(&textured(m, tex(LABEL)));
            assert_no_smear(&g, what).unwrap_or_else(|e| panic!("{e}\n{}", rep.lines[0]));
        }
        // `layout="all"` (the former behaviour) does squeeze it on a slab's sides and a chip's rim
        for what in ["slab", "chip"] {
            let m = non_tile_shapes()
                .into_iter()
                .find(|s| s.0 == what)
                .unwrap()
                .1;
            let all = TexRef {
                layout: "all".into(),
                ..tex(LABEL)
            };
            let (g, rep) = bake(&textured(m, all));
            assert!(
                assert_no_smear(&g, what).is_err(),
                "{what}: {}",
                rep.lines[0]
            );
            assert!(!rep.lines[0].contains("edge colour"), "{}", rep.lines[0]);
        }
    }

    #[test]
    fn layout_main_keeps_the_faces_shaped_like_the_main_one() {
        let (g, rep) = bake(&textured(make_box(1.8, 0.9, 0.02, 1), tex(LABEL)));
        assert!(
            rep.lines[0].contains("image on 2 of 6 faces, edge colour on 4"),
            "{}",
            rep.lines[0]
        );
        // red label with a white "A": the sides take the border average, red
        let side = tint_where(&g, |_, n| n[1].abs() < 0.1);
        assert!(side[0] > 0.9 && side[1] < 0.1 && side[2] < 0.1, "{side:?}");
        // chip: caps show the image, the 8 rim facets the edge colour
        let (_, rep) = bake(&textured(make_cylinder(0.03, 0.01, 8, 1), tex(LABEL)));
        assert!(rep.lines[0].contains("edge colour on"), "{}", rep.lines[0]);
        // can (curved side larger than the caps): the label stays on the side
        let (g, rep) = bake(&textured(
            make_cylinder(0.037, 0.11, 28, 1),
            tex("size 64\nbase = mix(#0000ff, #00ff00, step(0.5, uv.x))"),
        ));
        assert!(rep.lines[0].contains("image on 1 of 3"), "{}", rep.lines[0]);
        let cap = tint_where(&g, |_, n| n[1] > 0.9);
        assert!(
            cap[1] > 0.3 && cap[2] > 0.3,
            "cap = border average of blue and green: {cap:?}"
        );
        // pure decision on chart stats
        let c = |inst, area, n: [f32; 3], kind, aspect| ChartStat {
            inst,
            area,
            n: [n[0] * area, n[1] * area, n[2] * area],
            kind,
            aspect,
        };
        let st = [
            c(0, 1.0, [0.0, 1.0, 0.0], 1, 2.0),   // top (main)
            c(0, 1.05, [0.0, -1.0, 0.0], 2, 2.1), // bottom, a bit larger: the top still wins
            c(0, 0.02, [0.0, 0.0, 1.0], 0, 90.0), // thin side
            c(0, 0.3, [0.0, 1.0, 0.0], 1, 6.0),   // parallel but other shape
            c(1, 0.5, [1.0, 0.0, 0.0], 0, 1.0),   // other instance: its own main
        ];
        assert_eq!(
            layout_charts(&st, Layout::Main),
            [true, true, false, false, true]
        );
        assert_eq!(layout_charts(&st, Layout::All), [true; 5]);
        assert_eq!(
            layout_charts(&st, parse_layout("top,sides").unwrap().unwrap()),
            [true, false, true, true, true]
        );
        assert_eq!(parse_layout("").unwrap(), None);
        assert!(parse_layout("front")
            .unwrap_err()
            .contains("top, bottom, sides"));
    }

    #[test]
    fn layout_and_edge_options() {
        let slab = || make_box(1.8, 0.9, 0.02, 1);
        // edge= sets the colour of the faces left out
        let (g, _) = bake(&textured(
            slab(),
            TexRef {
                edge: "#00ff00".into(),
                ..tex(LABEL)
            },
        ));
        let side = tint_where(&g, |_, n| n[1].abs() < 0.1);
        assert!(side[1] > 0.9 && side[0] < 0.1, "{side:?}");
        // layout="sides": the top gets the edge colour, the 4 sides the image
        let (g, rep) = bake(&textured(
            slab(),
            TexRef {
                layout: "sides".into(),
                edge: "blue".into(),
                ..tex(LABEL)
            },
        ));
        assert!(rep.lines[0].contains("image on 4 of 6"), "{}", rep.lines[0]);
        let top = tint_where(&g, |_, n| n[1] > 0.9);
        assert!(top[2] > 0.7 && top[0] < 0.2, "{top:?} {}", rep.lines[0]);
        // a .ftex reading `face` draws every face itself
        let (_, rep) = bake(&textured(
            slab(),
            tex("size 64\nbase = sel(face, #ff0000, #00ff00, #0000ff)"),
        ));
        assert!(!rep.lines[0].contains("edge colour"), "{}", rep.lines[0]);
        // tileable: unchanged, layout/edge ignored with a warning
        let (_, rep) = bake(&textured(
            slab(),
            TexRef {
                tile: 0.5,
                layout: "top".into(),
                ..tex(TILE)
            },
        ));
        assert!(rep.lines[0].contains("tile 64px"), "{}", rep.lines[0]);
        assert!(rep.warnings[0].contains("ignored"), "{:?}", rep.warnings);
        // bad colour
        let m = textured(
            slab(),
            TexRef {
                edge: "#zz".into(),
                ..tex(LABEL)
            },
        );
        let glb = sculta_core::export::write_glb_bytes(&m, true).unwrap();
        let e = bake_glb(&glb, Path::new("."), &BakeOpts::default()).unwrap_err();
        assert!(e.contains("edge=\"#zz\""), "{e}");
    }

    #[test]
    fn baked_images_are_powers_of_two_with_valid_tangents() {
        for (what, m) in non_tile_shapes() {
            let (g, _) = bake(&textured(m, tex(LABEL)));
            assert!(g.json.get("extensionsRequired").is_none(), "{what}");
            for img in g.json["images"].as_array().unwrap() {
                let b = g
                    .blob(img["bufferView"].as_u64().unwrap() as usize)
                    .unwrap();
                let (w, h) = if img["mimeType"] == "image/png" {
                    let r = png::Decoder::new(std::io::Cursor::new(b))
                        .read_info()
                        .unwrap();
                    let i = r.info();
                    assert!(
                        i.source_gamma.is_none() && i.srgb.is_none() && i.icc_profile.is_none(),
                        "{what}: linear data maps carry no colour-space chunk"
                    );
                    (i.width, i.height)
                } else {
                    let mut d = jpeg_decoder::Decoder::new(b);
                    d.read_info().unwrap();
                    let i = d.info().unwrap();
                    (i.width as u32, i.height as u32)
                };
                assert!(
                    w.is_power_of_two() && h.is_power_of_two() && w <= MAX_IMAGE && h <= MAX_IMAGE,
                    "{what}: {w}x{h}"
                );
            }
            let at = &g.json["meshes"][0]["primitives"][0]["attributes"];
            let (t, _) = g
                .accessor_f32(at["TANGENT"].as_u64().unwrap() as usize)
                .unwrap();
            let (n, _) = g
                .accessor_f32(at["NORMAL"].as_u64().unwrap() as usize)
                .unwrap();
            for (t, n) in t.chunks_exact(4).zip(n.chunks_exact(3)) {
                let len = (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt();
                let d = t[0] * n[0] + t[1] * n[1] + t[2] * n[2];
                assert!(
                    (len - 1.0).abs() < 1e-3 && d.abs() < 1e-3 && t[3].abs() == 1.0,
                    "{what}: tangent {t:?} normal {n:?}"
                );
            }
        }
        // grid sizes
        assert_eq!(
            atlas_grid(1, 1, 2048, 8, 4096),
            Some((2032, 2048, 2048, 2048))
        );
        assert_eq!(atlas_grid(1, 1, 64, 8, 4096), Some((64, 80, 128, 128)));
        assert_eq!(atlas_grid(7, 6, 256, 8, 4096), Some((256, 272, 2048, 2048)));
        assert_eq!(
            atlas_grid(14, 14, 256, 8, 4096),
            Some((256, 272, 4096, 4096))
        );
        assert_eq!(
            atlas_grid(2, 2, 2048, 8, 4096),
            Some((2032, 2048, 4096, 4096))
        );
        assert_eq!(
            atlas_grid(8, 8, 2048, 8, 4096),
            Some((496, 512, 4096, 4096))
        );
        // 128 x 128 cells of 16 px + 2 x 8 px padding fill 4096 px; one more does not fit
        assert!(atlas_grid(128, 128, 2048, 8, 4096).is_some());
        assert_eq!(atlas_grid(129, 128, 2048, 8, 4096), None);
        assert_eq!(pot_size(1000, 4096), 1024);
        assert_eq!(pot_size(8192, 4096), 4096);
        assert_eq!(pot_size(512, 1000), 512);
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
