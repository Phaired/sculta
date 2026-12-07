//! Aperçu 3D « headless » d'un GLB : rasteriseur logiciel (CPU, rayon) -> PNG.
//!
//! But : contrôler visuellement le texturage (orientation, échelle, raccords) sans moteur 3D.
//!
//! - caméra perspective (fov vertical 35°, ou libre avec `View::LookAt`), z-buffer plein
//!   cadre, suréchantillonnage `ss`×`ss` (2 par défaut) réduit par un filtre de Mitchell ;
//! - UV interpolés en perspective correcte, textures trilinéaires (mips en boîte) avec
//!   REPEAT / CLAMP_TO_EDGE / MIRRORED_REPEAT lus dans le sampler ;
//! - baseColorFactor × baseColorTexture (sRGB -> linéaire), ORM (G = rugosité, B = métal,
//!   R = occlusion sur l'ambiante), normal map en espace tangent (TANGENT.w = signe),
//!   rugosité élargie (Toksvig + courbure) contre le scintillement spéculaire ;
//! - éclairage PBR : lumière clé directionnelle (Lambert + GGX) avec carte d'ombre PCF,
//!   environnement « studio » procédural préfiltré (split-sum : radiance GGX par niveaux
//!   de rugosité, irradiance convoluée, env BRDF de Karis), AO écran + AO de texture ;
//! - sol attrape-ombres fondu dans le fond (sombre, clair ou environnement) ;
//! - tone mapping ACES (Hill) par échantillon, exposition en EV, sortie sRGB tramée ;
//! - matériaux BLEND : une seule couche transparente (la plus proche) fondue sur l'opaque ;
//! - toutes les instances de nœuds sont dessinées (un mesh référencé par N nœuds = N copies).
//!
//! Diagnostic : `FORMA_PREVIEW_TIMING=1` affiche la durée des passes, `FORMA_PREVIEW_DEBUG=shadow`
//! ou `=ao` remplace l'ombrage par la visibilité de la lumière clé ou par l'AO écran.
//!
//! Limites : TEXCOORD_0 seulement, pas de KHR_texture_transform, alphaMode MASK traité
//! comme OPAQUE, triangles uniquement, pas de réflexions entre objets (IBL seulement).
use crate::glb::{CLAMP_TO_EDGE, Glb, REPEAT};
use rayon::prelude::*;
use serde_json::Value;
use std::path::Path;

/// Point de vue. Le GLB est Y-haut, en mètres ; l'« avant » de la scène est +Z.
#[derive(Clone, Copy, Debug)]
pub enum View {
    /// Toute la scène cadrée (bbox) en 3/4 avant-droit : azimut +28°, élévation 12°.
    Overview,
    /// Gros plan : la caméra regarde `target` depuis `dist` mètres, légèrement de 3/4
    /// (azimut +18°, élévation 8°).
    Closeup { target: [f32; 3], dist: f32 },
    /// Toute la scène en 3/4 avant-gauche, plus plongeant : azimut −35°, élévation 25°.
    Auto34,
    /// Vue libre : angles en degrés (azimut 0 = face avant, positif = vers +X), `target`
    /// et `dist` facultatifs (None = centre de la bbox / cadrage automatique).
    Orbit {
        azimuth: f32,
        elevation: f32,
        target: Option<[f32; 3]>,
        dist: Option<f32>,
    },
    /// Caméra placée : œil et cible en mètres (monde Y-haut), fov vertical en degrés.
    LookAt { eye: [f32; 3], target: [f32; 3], fov: f32 },
}

const FOV_DEG: f32 = 35.0;

type V3 = [f32; 3];
fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn mul(a: V3, s: f32) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn vmul(a: V3, b: V3) -> V3 {
    [a[0] * b[0], a[1] * b[1], a[2] * b[2]]
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm(a: V3) -> V3 {
    let l = dot(a, a).sqrt();
    if l > 1e-20 {
        mul(a, 1.0 / l)
    } else {
        [0.0, 1.0, 0.0]
    }
}
fn mix(a: V3, b: V3, t: f32) -> V3 {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}
fn srgb_to_lin(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}
fn lin_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

// ---------------------------------------------------------------- textures

struct Tex {
    /// Chaîne de mips : (largeur, hauteur, texels RGBA f32).
    mips: Vec<(usize, usize, Vec<[f32; 4]>)>,
    wrap: [u32; 2],
}

fn wrap_i(i: i64, n: usize, mode: u32) -> usize {
    let n = n as i64;
    (match mode {
        CLAMP_TO_EDGE => i.clamp(0, n - 1),
        33648 => {
            let p = i.rem_euclid(2 * n);
            if p < n { p } else { 2 * n - 1 - p }
        }
        _ => i.rem_euclid(n),
    }) as usize
}

impl Tex {
    fn bilinear(&self, level: usize, u: f32, v: f32) -> [f32; 4] {
        let (w, h, px) = &self.mips[level];
        let x = u * *w as f32 - 0.5;
        let y = v * *h as f32 - 0.5;
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let (xa, xb) = (
            wrap_i(x0 as i64, *w, self.wrap[0]),
            wrap_i(x0 as i64 + 1, *w, self.wrap[0]),
        );
        let (ya, yb) = (
            wrap_i(y0 as i64, *h, self.wrap[1]),
            wrap_i(y0 as i64 + 1, *h, self.wrap[1]),
        );
        let (a, b, c, d) = (
            px[ya * w + xa],
            px[ya * w + xb],
            px[yb * w + xa],
            px[yb * w + xb],
        );
        let mut o = [0.0; 4];
        for k in 0..4 {
            o[k] =
                (a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (c[k] * (1.0 - fx) + d[k] * fx) * fy;
        }
        o
    }

    /// Trilinéaire. `du`, `dv` : dérivées d'UV par sous-pixel écran, en x et en y.
    fn sample(&self, uv: [f32; 2], dx: [f32; 2], dy: [f32; 2]) -> [f32; 4] {
        if !(uv[0].is_finite() && uv[1].is_finite()) {
            return [1.0, 0.0, 1.0, 1.0];
        }
        let (w, h) = (self.mips[0].0 as f32, self.mips[0].1 as f32);
        let lx = (dx[0] * w).hypot(dx[1] * h);
        let ly = (dy[0] * w).hypot(dy[1] * h);
        let (hi, lo) = (lx.max(ly).max(1e-8), lx.min(ly).max(1e-8));
        // anisotropie tolérée jusqu'à 4x (le suréchantillonnage 3x3 absorbe le reste)
        let lod = hi
            .min(lo * 4.0)
            .log2()
            .clamp(0.0, (self.mips.len() - 1) as f32);
        let l0 = lod.floor() as usize;
        let f = lod - l0 as f32;
        let a = self.bilinear(l0, uv[0], uv[1]);
        if f < 1e-3 || l0 + 1 >= self.mips.len() {
            return a;
        }
        let b = self.bilinear(l0 + 1, uv[0], uv[1]);
        [
            a[0] + (b[0] - a[0]) * f,
            a[1] + (b[1] - a[1]) * f,
            a[2] + (b[2] - a[2]) * f,
            a[3] + (b[3] - a[3]) * f,
        ]
    }
}

/// Décode PNG ou JPEG en RGBA8.
fn decode_image(bytes: &[u8]) -> Result<(usize, usize, Vec<[u8; 4]>), String> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        let mut d = png::Decoder::new(std::io::Cursor::new(bytes));
        d.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut r = d.read_info().map_err(|e| format!("png : {e}"))?;
        let mut buf = vec![0u8; r.output_buffer_size().ok_or("png : image trop grande")?];
        let info = r.next_frame(&mut buf).map_err(|e| format!("png : {e}"))?;
        let (w, h) = (info.width as usize, info.height as usize);
        let nc = match info.color_type {
            png::ColorType::Grayscale => 1,
            png::ColorType::GrayscaleAlpha => 2,
            png::ColorType::Rgb => 3,
            png::ColorType::Rgba => 4,
            c => return Err(format!("png : type de couleur {c:?} non géré")),
        };
        let px = buf[..w * h * nc]
            .chunks_exact(nc)
            .map(|c| match nc {
                1 => [c[0], c[0], c[0], 255],
                2 => [c[0], c[0], c[0], c[1]],
                3 => [c[0], c[1], c[2], 255],
                _ => [c[0], c[1], c[2], c[3]],
            })
            .collect();
        Ok((w, h, px))
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        let mut d = jpeg_decoder::Decoder::new(bytes);
        let buf = d.decode().map_err(|e| format!("jpeg : {e}"))?;
        let info = d.info().ok_or("jpeg : pas d'en-tête")?;
        let (w, h) = (info.width as usize, info.height as usize);
        use jpeg_decoder::PixelFormat as P;
        let px: Vec<[u8; 4]> = match info.pixel_format {
            P::L8 => buf.iter().map(|&l| [l, l, l, 255]).collect(),
            P::L16 => buf
                .chunks_exact(2)
                .map(|c| [c[0], c[0], c[0], 255])
                .collect(),
            P::RGB24 => buf
                .chunks_exact(3)
                .map(|c| [c[0], c[1], c[2], 255])
                .collect(),
            P::CMYK32 => buf
                .chunks_exact(4)
                .map(|c| {
                    let k = c[3] as u32;
                    [
                        (c[0] as u32 * k / 255) as u8,
                        (c[1] as u32 * k / 255) as u8,
                        (c[2] as u32 * k / 255) as u8,
                        255,
                    ]
                })
                .collect(),
        };
        Ok((w, h, px))
    } else {
        Err("image ni PNG ni JPEG".into())
    }
}

fn build_tex(w: usize, h: usize, px: &[[u8; 4]], srgb: bool, wrap: [u32; 2]) -> Tex {
    let lut: Vec<f32> = (0..256)
        .map(|i| {
            if srgb {
                srgb_to_lin(i as f32 / 255.0)
            } else {
                i as f32 / 255.0
            }
        })
        .collect();
    let l0: Vec<[f32; 4]> = px
        .iter()
        .map(|p| {
            [
                lut[p[0] as usize],
                lut[p[1] as usize],
                lut[p[2] as usize],
                p[3] as f32 / 255.0,
            ]
        })
        .collect();
    let mut mips = vec![(w, h, l0)];
    loop {
        let (w, h, src) = mips.last().unwrap();
        let (w, h) = (*w, *h);
        if w == 1 && h == 1 {
            break;
        }
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let mut dst = Vec::with_capacity(nw * nh);
        for y in 0..nh {
            for x in 0..nw {
                let (x0, y0) = ((2 * x).min(w - 1), (2 * y).min(h - 1));
                let (x1, y1) = ((2 * x + 1).min(w - 1), (2 * y + 1).min(h - 1));
                let (a, b, c, d) = (
                    src[y0 * w + x0],
                    src[y0 * w + x1],
                    src[y1 * w + x0],
                    src[y1 * w + x1],
                );
                dst.push([0, 1, 2, 3].map(|k| (a[k] + b[k] + c[k] + d[k]) * 0.25));
            }
        }
        mips.push((nw, nh, dst));
    }
    Tex { mips, wrap }
}

// ---------------------------------------------------------------- scène

struct Mat {
    name: String,
    base: [f32; 4],
    metal: f32,
    rough: f32,
    emissive: V3,
    base_tex: Option<usize>,
    orm_tex: Option<usize>,
    normal_tex: Option<usize>,
    occlusion: bool,
    normal_scale: f32,
    blend: bool,
    transmission: f32,
}

#[derive(Clone, Copy)]
struct Vert {
    p: V3,
    n: V3,
    uv: [f32; 2],
    t: [f32; 4],
}

struct WTri {
    v: [Vert; 3],
    mat: u32,
    has_t: bool,
}

/// Scène chargée, prête à être rendue sous plusieurs vues.
pub struct Scene {
    tris: Vec<WTri>,
    mats: Vec<Mat>,
    texs: Vec<Tex>,
    /// Matériau interne du sol attrape-ombres.
    floor_mat: u32,
    /// Boîte englobante monde (min, max).
    pub bbox: (V3, V3),
}

fn fnum(v: &Value, d: f32) -> f32 {
    v.as_f64().map(|x| x as f32).unwrap_or(d)
}

type M4 = [f64; 16];
const IDENT: M4 = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];
fn mat_mul(a: &M4, b: &M4) -> M4 {
    let mut o = [0.0; 16];
    for c in 0..4 {
        for r in 0..4 {
            o[c * 4 + r] = (0..4).map(|k| a[k * 4 + r] * b[c * 4 + k]).sum();
        }
    }
    o
}
fn node_local(n: &Value) -> M4 {
    if let Some(m) = n
        .get("matrix")
        .and_then(Value::as_array)
        .filter(|m| m.len() == 16)
    {
        let mut o = IDENT;
        for (i, v) in m.iter().enumerate() {
            o[i] = v.as_f64().unwrap_or(IDENT[i]);
        }
        return o;
    }
    let get = |k: &str, d: &[f64]| -> Vec<f64> {
        match n.get(k).and_then(Value::as_array) {
            Some(a) if a.len() == d.len() => a
                .iter()
                .zip(d)
                .map(|(v, d)| v.as_f64().unwrap_or(*d))
                .collect(),
            _ => d.to_vec(),
        }
    };
    let t = get("translation", &[0.0, 0.0, 0.0]);
    let q = get("rotation", &[0.0, 0.0, 0.0, 1.0]);
    let s = get("scale", &[1.0, 1.0, 1.0]);
    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    [
        (1.0 - 2.0 * (y * y + z * z)) * s[0],
        (2.0 * (x * y + z * w)) * s[0],
        (2.0 * (x * z - y * w)) * s[0],
        0.0,
        (2.0 * (x * y - z * w)) * s[1],
        (1.0 - 2.0 * (x * x + z * z)) * s[1],
        (2.0 * (y * z + x * w)) * s[1],
        0.0,
        (2.0 * (x * z + y * w)) * s[2],
        (2.0 * (y * z - x * w)) * s[2],
        (1.0 - 2.0 * (x * x + y * y)) * s[2],
        0.0,
        t[0],
        t[1],
        t[2],
        1.0,
    ]
}

/// Toutes les instances (matrice monde, index de mesh) de la scène par défaut.
fn instances(json: &Value) -> Vec<(M4, usize)> {
    let empty = Vec::new();
    let nodes = json["nodes"].as_array().unwrap_or(&empty);
    let ids = |v: &Value| -> Vec<usize> {
        v.as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|c| c.as_u64().map(|c| c as usize))
                    .collect()
            })
            .unwrap_or_default()
    };
    let roots: Vec<usize> = match json["scenes"].as_array().filter(|s| !s.is_empty()) {
        Some(s) => ids(&s
            .get(json["scene"].as_u64().unwrap_or(0) as usize)
            .unwrap_or(&s[0])["nodes"]),
        None => {
            let kids: std::collections::BTreeSet<usize> =
                nodes.iter().flat_map(|n| ids(&n["children"])).collect();
            (0..nodes.len()).filter(|i| !kids.contains(i)).collect()
        }
    };
    let mut out = Vec::new();
    let mut stack: Vec<(usize, M4, usize)> = roots.into_iter().map(|r| (r, IDENT, 0)).collect();
    while let Some((i, parent, depth)) = stack.pop() {
        if i >= nodes.len() || depth > 64 {
            continue;
        }
        let w = mat_mul(&parent, &node_local(&nodes[i]));
        if let Some(m) = nodes[i]["mesh"].as_u64() {
            out.push((w, m as usize));
        }
        for c in ids(&nodes[i]["children"]) {
            stack.push((c, w, depth + 1));
        }
    }
    out
}

/// Chunk BIN brut du fichier (les images intégrées ne sont pas exposées par `Glb`).
fn bin_chunk(data: &[u8]) -> Option<&[u8]> {
    let mut o = 12;
    while o + 8 <= data.len() {
        let len = u32::from_le_bytes(data[o..o + 4].try_into().ok()?) as usize;
        let ty = u32::from_le_bytes(data[o + 4..o + 8].try_into().ok()?);
        let end = (o + 8).checked_add(len).filter(|&e| e <= data.len())?;
        if ty == 0x004E_4942 {
            return Some(&data[o + 8..end]);
        }
        o = end;
    }
    None
}

impl Scene {
    pub fn load(glb_path: &Path) -> Result<Scene, String> {
        let raw = std::fs::read(glb_path).map_err(|e| format!("{} : {e}", glb_path.display()))?;
        Scene::from_bytes(&raw)
    }

    /// Same as [`Scene::load`] from GLB bytes in memory.
    pub fn from_bytes(raw: &[u8]) -> Result<Scene, String> {
        let glb = Glb::from_bytes(raw)?;
        let bin = bin_chunk(raw).unwrap_or(&[]);
        let j = &glb.json;
        let empty = Vec::new();
        let arr = |k: &str| j[k].as_array().unwrap_or(&empty);

        // --- matériaux ; rôle (sRGB ou non) de chaque texture
        let mut tex_srgb: Vec<Option<bool>> = vec![None; arr("textures").len()];
        let mut mats = Vec::new();
        for m in arr("materials") {
            let pbr = &m["pbrMetallicRoughness"];
            let mut tex = |v: &Value, srgb: bool| -> Option<usize> {
                let i = v["index"].as_u64()? as usize;
                let slot = tex_srgb.get_mut(i)?;
                slot.get_or_insert(srgb);
                Some(i)
            };
            let f = |v: &Value, k: usize, d: f32| fnum(&v[k], d);
            let bf = &pbr["baseColorFactor"];
            let orm_tex = tex(&pbr["metallicRoughnessTexture"], false);
            mats.push(Mat {
                name: m["name"].as_str().unwrap_or("").to_string(),
                base: [f(bf, 0, 1.0), f(bf, 1, 1.0), f(bf, 2, 1.0), f(bf, 3, 1.0)],
                metal: fnum(&pbr["metallicFactor"], 1.0),
                rough: fnum(&pbr["roughnessFactor"], 1.0),
                emissive: [
                    f(&m["emissiveFactor"], 0, 0.0),
                    f(&m["emissiveFactor"], 1, 0.0),
                    f(&m["emissiveFactor"], 2, 0.0),
                ],
                base_tex: tex(&pbr["baseColorTexture"], true),
                occlusion: orm_tex.is_some()
                    && m["occlusionTexture"]["index"].as_u64().map(|i| i as usize) == orm_tex,
                orm_tex,
                normal_tex: tex(&m["normalTexture"], false),
                normal_scale: fnum(&m["normalTexture"]["scale"], 1.0),
                blend: m["alphaMode"].as_str() == Some("BLEND"),
                transmission: fnum(
                    &m["extensions"]["KHR_materials_transmission"]["transmissionFactor"],
                    0.0,
                ),
            });
        }
        let default_mat = mats.len() as u32;
        mats.push(Mat {
            name: String::new(),
            base: [0.8, 0.8, 0.8, 1.0],
            metal: 0.0,
            rough: 0.6,
            emissive: [0.0; 3],
            base_tex: None,
            orm_tex: None,
            normal_tex: None,
            occlusion: false,
            normal_scale: 1.0,
            blend: false,
            transmission: 0.0,
        });
        let floor_mat = mats.len() as u32;
        mats.push(Mat {
            name: "\u{0}sol".into(),
            base: [0.5, 0.5, 0.5, 1.0],
            metal: 0.0,
            rough: 1.0,
            emissive: [0.0; 3],
            base_tex: None,
            orm_tex: None,
            normal_tex: None,
            occlusion: false,
            normal_scale: 1.0,
            blend: false,
            transmission: 0.0,
        });

        // --- textures (décodage en parallèle)
        let texs: Vec<Tex> = arr("textures")
            .par_iter()
            .enumerate()
            .map(|(i, t)| -> Result<Tex, String> {
                let Some(srgb) = tex_srgb[i] else {
                    return Ok(build_tex(1, 1, &[[255; 4]], false, [REPEAT; 2])); // inutilisée
                };
                let img = &j["images"][t["source"].as_u64().unwrap_or(u64::MAX) as usize];
                let bv = &j["bufferViews"][img["bufferView"].as_u64().ok_or(format!(
                    "texture {i} : image sans bufferView (URI externe non gérée)"
                ))? as usize];
                let o = bv["byteOffset"].as_u64().unwrap_or(0) as usize;
                let l = bv["byteLength"].as_u64().unwrap_or(0) as usize;
                let bytes = bin
                    .get(o..o + l)
                    .ok_or(format!("texture {i} : bufferView hors du buffer"))?;
                let (w, h, px) = decode_image(bytes).map_err(|e| format!("texture {i} : {e}"))?;
                let s = &j["samplers"][t["sampler"].as_u64().unwrap_or(u64::MAX) as usize];
                let wrap = [
                    s["wrapS"].as_u64().unwrap_or(REPEAT as u64) as u32,
                    s["wrapT"].as_u64().unwrap_or(REPEAT as u64) as u32,
                ];
                Ok(build_tex(w, h, &px, srgb, wrap))
            })
            .collect::<Result<_, _>>()?;

        // --- géométrie, par instance de nœud
        let prims = glb.primitives();
        let mut tris = Vec::new();
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for (m, mesh) in instances(j) {
            let l = [m[0], m[1], m[2], m[4], m[5], m[6], m[8], m[9], m[10]].map(|x| x as f32);
            let xf = |p: V3| {
                [
                    l[0] * p[0] + l[3] * p[1] + l[6] * p[2],
                    l[1] * p[0] + l[4] * p[1] + l[7] * p[2],
                    l[2] * p[0] + l[5] * p[1] + l[8] * p[2],
                ]
            };
            // normales : cofacteurs (= inverse transposée à un facteur près)
            let (c0, c1, c2) = ([l[0], l[1], l[2]], [l[3], l[4], l[5]], [l[6], l[7], l[8]]);
            let (k0, k1, k2) = (cross(c1, c2), cross(c2, c0), cross(c0, c1));
            let det = dot(c0, k0);
            let xn = |n: V3| {
                norm(mul(
                    [
                        k0[0] * n[0] + k1[0] * n[1] + k2[0] * n[2],
                        k0[1] * n[0] + k1[1] * n[1] + k2[1] * n[2],
                        k0[2] * n[0] + k1[2] * n[1] + k2[2] * n[2],
                    ],
                    det.signum(),
                ))
            };
            let tr = [m[12] as f32, m[13] as f32, m[14] as f32];
            for p in prims.iter().filter(|p| p.mesh == mesh) {
                let Ok((pos, nrm, idx)) = glb.read_primitive(*p) else {
                    continue;
                };
                let at = &j["meshes"][p.mesh]["primitives"][p.prim]["attributes"];
                let attr = |k: &str, n: usize| {
                    at[k]
                        .as_u64()
                        .and_then(|a| glb.accessor_f32(a as usize))
                        .filter(|(v, c)| *c == n && v.len() == pos.len() * n)
                        .map(|(v, _)| v)
                };
                let uv = attr("TEXCOORD_0", 2);
                let tan = attr("TANGENT", 4);
                let pw: Vec<V3> = pos.iter().map(|&q| add(xf(q), tr)).collect();
                for q in &pw {
                    for k in 0..3 {
                        lo[k] = lo[k].min(q[k]);
                        hi[k] = hi[k].max(q[k]);
                    }
                }
                let mat = p
                    .material
                    .map(|x| x as u32)
                    .filter(|&x| x < default_mat)
                    .unwrap_or(default_mat);
                for t in idx.chunks_exact(3) {
                    let [a, b, c] = [t[0] as usize, t[1] as usize, t[2] as usize];
                    let face = norm(mul(cross(sub(pw[b], pw[a]), sub(pw[c], pw[a])), 1.0));
                    let vert = |i: usize| Vert {
                        p: pw[i],
                        n: nrm.as_ref().map(|n| xn(n[i])).unwrap_or(face),
                        uv: uv
                            .as_ref()
                            .map(|u| [u[2 * i], u[2 * i + 1]])
                            .unwrap_or([0.0; 2]),
                        t: tan
                            .as_ref()
                            .map(|t| {
                                let d = norm(xf([t[4 * i], t[4 * i + 1], t[4 * i + 2]]));
                                [d[0], d[1], d[2], t[4 * i + 3] * det.signum()]
                            })
                            .unwrap_or([1.0, 0.0, 0.0, 1.0]),
                    };
                    tris.push(WTri {
                        v: [vert(a), vert(b), vert(c)],
                        mat,
                        has_t: tan.is_some(),
                    });
                }
            }
        }
        if tris.is_empty() {
            return Err("aucun triangle à dessiner".into());
        }
        Ok(Scene {
            tris,
            mats,
            texs,
            floor_mat,
            bbox: (lo, hi),
        })
    }

    /// Boîte englobante monde (min, max) des triangles portant le matériau `name`.
    pub fn material_bbox(&self, name: &str) -> Option<(V3, V3)> {
        let (mut lo, mut hi, mut any) = ([f32::MAX; 3], [f32::MIN; 3], false);
        for t in self
            .tris
            .iter()
            .filter(|t| self.mats[t.mat as usize].name == name)
        {
            any = true;
            for v in &t.v {
                for k in 0..3 {
                    lo[k] = lo[k].min(v.p[k]);
                    hi[k] = hi[k].max(v.p[k]);
                }
            }
        }
        any.then_some((lo, hi))
    }

    pub fn triangle_count(&self) -> usize {
        self.tris.len()
    }

    /// Rend la vue en RGB8 (w*h*3 octets, lignes de haut en bas), options par défaut.
    pub fn render(&self, w: u32, h: u32, view: View) -> Vec<u8> {
        self.render_with(w, h, view, &RenderOpts::default())
    }

    /// Rend la vue en RGB8 avec les options données. Étapes (toutes plein cadre, en parallèle) :
    /// 1. visibilité à la résolution suréchantillonnée (id de triangle + 1/z, couche opaque et
    ///    couche BLEND) ; 2. carte d'ombre de la lumière clé, cadrée sur les points visibles ;
    /// 3. occlusion ambiante en espace écran ; 4. ombrage + tone mapping par échantillon ;
    /// 5. réduction (filtre de Mitchell) puis sRGB tramé.
    pub fn render_with(&self, w: u32, h: u32, view: View, o: &RenderOpts) -> Vec<u8> {
        let timing = std::env::var_os("FORMA_PREVIEW_TIMING").is_some();
        let t0 = std::time::Instant::now();
        let lap = |what: &str| {
            if timing {
                eprintln!("  {what:<14} {:>7.1} ms", t0.elapsed().as_secs_f64() * 1e3);
            }
        };
        let ss = o.ss.clamp(1, 4);
        let (w, h) = (w.max(1) as usize, h.max(1) as usize);
        let (ws, hs) = (w * ss, h * ss);
        let cam = Camera::new(self.bbox, view, w as f32 / h as f32);
        let env = Env::new(cam.hr, cam.hb);
        lap("environnement");
        let (lo, hi) = self.bbox;
        let diag = dot(sub(hi, lo), sub(hi, lo)).sqrt().max(1e-3);

        // --- sol « attrape-ombres » : grand carré sous la scène, fondu dans le fond
        let floor: Vec<WTri> = if o.floor {
            let c = mul(add(lo, hi), 0.5);
            let e = (hi[0] - lo[0]).max(hi[2] - lo[2]).max(diag * 0.5) * 4.0;
            let y = lo[1];
            let p = [
                [c[0] - e, y, c[2] - e],
                [c[0] + e, y, c[2] - e],
                [c[0] + e, y, c[2] + e],
                [c[0] - e, y, c[2] + e],
            ];
            let v = |p: V3| Vert {
                p,
                n: [0.0, 1.0, 0.0],
                uv: [0.0; 2],
                t: [1.0, 0.0, 0.0, 1.0],
            };
            vec![
                WTri {
                    v: [v(p[0]), v(p[2]), v(p[1])],
                    mat: self.floor_mat,
                    has_t: false,
                },
                WTri {
                    v: [v(p[0]), v(p[3]), v(p[2])],
                    mat: self.floor_mat,
                    has_t: false,
                },
            ]
        } else {
            Vec::new()
        };

        // --- projection + découpe au plan proche
        let (sw, sh) = (ws as f64, hs as f64);
        let projected: Vec<(RTri, STri)> = self
            .tris
            .par_iter()
            .chain(floor.par_iter())
            .flat_map_iter(|t| {
                let cv: Vec<(V3, Vert)> = t.v.iter().map(|v| (cam.to_cam(v.p), *v)).collect();
                let mut poly: Vec<(V3, Vert)> = Vec::with_capacity(4);
                for i in 0..3 {
                    let (a, b) = (&cv[i], &cv[(i + 1) % 3]);
                    let (ia, ib) = (a.0[2] >= cam.near, b.0[2] >= cam.near);
                    if ia {
                        poly.push(*a);
                    }
                    if ia != ib {
                        let s = (cam.near - a.0[2]) / (b.0[2] - a.0[2]);
                        let l = |x: f32, y: f32| x + (y - x) * s;
                        let l3 = |x: V3, y: V3| mix(x, y, s);
                        let v = Vert {
                            p: l3(a.1.p, b.1.p),
                            n: l3(a.1.n, b.1.n),
                            uv: [l(a.1.uv[0], b.1.uv[0]), l(a.1.uv[1], b.1.uv[1])],
                            t: [
                                l(a.1.t[0], b.1.t[0]),
                                l(a.1.t[1], b.1.t[1]),
                                l(a.1.t[2], b.1.t[2]),
                                a.1.t[3],
                            ],
                        };
                        poly.push((l3(a.0, b.0), v));
                    }
                }
                let mut out = Vec::new();
                for k in 1..poly.len().saturating_sub(1) {
                    let c = [poly[0], poly[k], poly[k + 1]];
                    let s = c.map(|(p, _)| {
                        let iz = 1.0 / p[2] as f64;
                        [
                            (0.5 + 0.5 * p[0] as f64 * iz / (cam.tan * cam.aspect) as f64) * sw,
                            (0.5 - 0.5 * p[1] as f64 * iz / cam.tan as f64) * sh,
                        ]
                    });
                    let Some(r) = RTri::new(s, c.map(|(p, _)| 1.0 / p[2])) else {
                        continue;
                    };
                    // normale de face en repère caméra, tournée vers l'observateur (pour l'AO)
                    let mut nc = norm(cross(sub(c[1].0, c[0].0), sub(c[2].0, c[0].0)));
                    if dot(nc, c[0].0) > 0.0 {
                        nc = mul(nc, -1.0);
                    }
                    out.push((
                        r,
                        STri {
                            v: c.map(|(_, v)| v),
                            mat: t.mat,
                            has_t: t.has_t,
                            nc,
                        },
                    ));
                }
                out
            })
            .collect();
        let (rtris, stris): (Vec<RTri>, Vec<STri>) = projected.into_iter().unzip();
        lap("projection");

        // --- visibilité : couche opaque + couche transparente la plus proche
        let n = ws * hs;
        let mut zo = vec![0.0f32; n];
        let mut to = vec![NONE; n];
        let is_blend = |i: usize| self.mats[stris[i].mat as usize].blend;
        raster(&rtris, &|i| !is_blend(i), ws, hs, &mut zo, &mut to);
        let any_blend = (0..stris.len()).any(is_blend);
        let (mut zt, mut tt) = if any_blend {
            (vec![0.0f32; n], vec![NONE; n])
        } else {
            (Vec::new(), Vec::new())
        };
        if any_blend {
            raster(&rtris, &is_blend, ws, hs, &mut zt, &mut tt);
        }
        lap("visibilité");

        // --- carte d'ombre de la lumière clé, cadrée sur ce qui est visible
        let pen = (0.0025 * diag).max(1e-4); // rayon de pénombre (m)
        let shadow = Shadow::build(&self.tris, self.bbox, cam.key, &cam, &zo, ws, hs, pen);
        lap("ombre");

        // --- occlusion ambiante écran
        let ao = ssao(&zo, &to, &stris, &cam, ws, hs, (0.05 * diag).min(cam.dist * 0.2));
        lap("ao");

        // --- ombrage par échantillon (couleur après tone mapping, espace linéaire affichage)
        let expo = BASE_EXPOSURE * 2f32.powf(o.exposure);
        let ctx = Ctx {
            cam: &cam,
            env: &env,
            shadow: shadow.as_ref(),
        };
        let fc = mul(add(lo, hi), 0.5);
        let fext = 0.5 * (hi[0] - lo[0]).hypot(hi[2] - lo[2]).max(1e-3);
        let dbg = match std::env::var("FORMA_PREVIEW_DEBUG").as_deref() {
            Ok("shadow") => 1,
            Ok("ao") => 2,
            _ => 0,
        };
        let mut col = vec![[0.0f32; 3]; n];
        col.par_chunks_mut(ws).enumerate().for_each(|(y, row)| {
            for (x, out) in row.iter_mut().enumerate() {
                let k = y * ws + x;
                let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
                let noise = ign(x as f32, y as f32);
                let bgc = || background(o.bg, &cam, &env, expo, px / sw, py / sh);
                let mut c;
                let ti = to[k];
                if ti == NONE {
                    c = bgc();
                } else if stris[ti as usize].mat == self.floor_mat {
                    // sol : le fond assombri par l'ombre portée et l'occlusion
                    let p = cam.unproject(px / sw, py / sh, 1.0 / zo[k]);
                    let up = [0.0, 1.0, 0.0];
                    let vis = shadow.as_ref().map_or(1.0, |s| s.lit(p, up, noise));
                    let a = ao[k];
                    let mut f = (1.0 - 0.6 * (1.0 - vis)) * a * a;
                    let r = (p[0] - fc[0]).hypot(p[2] - fc[2]) / fext;
                    f = f + (1.0 - f) * smooth(1.0, 2.6, r);
                    c = mul(bgc(), f);
                } else {
                    let (hc, _) = self.shade(
                        &stris[ti as usize],
                        &rtris[ti as usize],
                        px,
                        py,
                        &ctx,
                        ao[k],
                        noise,
                    );
                    c = aces(mul(hc, expo));
                    if dbg == 1 {
                        let p = cam.unproject(px / sw, py / sh, 1.0 / zo[k]);
                        let ng = stris[ti as usize].v[0].n;
                        c = [srgb_to_lin(shadow.as_ref().map_or(1.0, |s| s.lit(p, ng, noise))); 3];
                    } else if dbg == 2 {
                        c = [srgb_to_lin(ao[k]); 3];
                    }
                }
                if any_blend && tt[k] != NONE && zt[k] > zo[k] {
                    // couche transparente fondue après tone mapping (approx.)
                    let t = tt[k] as usize;
                    let (hc, a) = self.shade(&stris[t], &rtris[t], px, py, &ctx, 1.0, noise);
                    c = add(mul(c, 1.0 - a), aces(mul(hc, expo)));
                }
                *out = c;
            }
        });
        drop((zo, to, zt, tt, ao));
        lap("ombrage");

        // --- réduction : filtre de Mitchell séparable (rayon 2 pixels de sortie), sRGB tramé
        let out = resolve(&col, ws, hs, w, h, ss);
        lap("réduction");
        out
    }

    /// Couleur linéaire HDR (pré-multipliée par alpha pour BLEND) et alpha.
    #[expect(clippy::too_many_arguments, reason = "ported from forma-tex")]
    fn shade(
        &self,
        t: &STri,
        rt: &RTri,
        px: f64,
        py: f64,
        ctx: &Ctx,
        ssao: f32,
        noise: f32,
    ) -> (V3, f32) {
        let m = &self.mats[t.mat as usize];
        let cam = ctx.cam;
        // poids perspective-corrects en (px,py) ; aussi en (px+1,py) et (px,py+1) pour le LOD
        let weights = |x: f64, y: f64| -> [f32; 3] {
            let b0 = rt.e[0][0] * x + rt.e[0][1] * y + rt.e[0][2];
            let b1 = rt.e[1][0] * x + rt.e[1][1] * y + rt.e[1][2];
            let b2 = 1.0 - b0 - b1;
            let q = [
                b0 * rt.k[0] as f64,
                b1 * rt.k[1] as f64,
                b2 * rt.k[2] as f64,
            ];
            let s = q[0] + q[1] + q[2];
            let s = if s.abs() < 1e-30 { 1e-30 } else { s };
            [(q[0] / s) as f32, (q[1] / s) as f32, (q[2] / s) as f32]
        };
        let uv_at = |q: [f32; 3]| {
            [
                q[0] * t.v[0].uv[0] + q[1] * t.v[1].uv[0] + q[2] * t.v[2].uv[0],
                q[0] * t.v[0].uv[1] + q[1] * t.v[1].uv[1] + q[2] * t.v[2].uv[1],
            ]
        };
        let i3 = |q: [f32; 3], f: &dyn Fn(&Vert) -> V3| {
            add(
                add(mul(f(&t.v[0]), q[0]), mul(f(&t.v[1]), q[1])),
                mul(f(&t.v[2]), q[2]),
            )
        };
        let q = weights(px, py);
        let (qx, qy) = (weights(px + 1.0, py), weights(px, py + 1.0));
        let uv = uv_at(q);
        let (ux, uy) = (uv_at(qx), uv_at(qy));
        let (dx, dy) = (
            [ux[0] - uv[0], ux[1] - uv[1]],
            [uy[0] - uv[0], uy[1] - uv[1]],
        );
        let pos = i3(q, &|v| v.p);
        let mut ng = norm(i3(q, &|v| v.n));
        let vdir = norm(sub(cam.eye, pos));
        // anti-crénelage spéculaire : variation de la normale interpolée d'un échantillon au voisin
        let (nx, ny) = (norm(i3(qx, &|v| v.n)), norm(i3(qy, &|v| v.n)));
        let curv = dot(sub(nx, ng), sub(nx, ng)) + dot(sub(ny, ng), sub(ny, ng));

        let mut base = [m.base[0], m.base[1], m.base[2]];
        let mut alpha = m.base[3];
        if let Some(i) = m.base_tex {
            let c = self.texs[i].sample(uv, dx, dy);
            base = vmul(base, [c[0], c[1], c[2]]);
            alpha *= c[3];
        }
        let (mut rough, mut metal, mut ao) = (m.rough, m.metal, 1.0);
        if let Some(i) = m.orm_tex {
            let c = self.texs[i].sample(uv, dx, dy);
            rough *= c[1];
            metal *= c[2];
            if m.occlusion {
                ao = c[0];
            }
        }
        // double face : normale vers l'observateur
        if dot(ng, vdir) < 0.0 {
            ng = mul(ng, -1.0);
        }
        let mut n = ng;
        let mut var = (0.5 * curv).min(0.18);
        if let (Some(i), true) = (m.normal_tex, t.has_t) {
            let c = self.texs[i].sample(uv, dx, dy);
            let raw = [c[0] * 2.0 - 1.0, c[1] * 2.0 - 1.0, c[2] * 2.0 - 1.0];
            // Toksvig : une normale moyennée (mip) raccourcie = relief non résolu -> plus rugueux
            // (tolérance : une normale plate stockée en 8 bits ne fait que ~0,992 de long)
            let len = dot(raw, raw).sqrt().clamp(1e-3, 1.0);
            var += ((1.0 - len) / len - 0.012).clamp(0.0, 0.25);
            let tn = [raw[0] * m.normal_scale, raw[1] * m.normal_scale, raw[2]];
            let tg = i3(q, &|v| [v.t[0], v.t[1], v.t[2]]);
            let tg = norm(sub(tg, mul(ng, dot(ng, tg))));
            let bt = mul(cross(ng, tg), t.v[0].t[3]);
            n = norm(add(add(mul(tg, tn[0]), mul(bt, tn[1])), mul(ng, tn[2])));
            if dot(n, vdir) < 0.0 {
                // normale perturbée dos à l'œil : on la ramène vers le plan tangent visible
                n = norm(add(n, mul(vdir, -dot(n, vdir) + 0.01)));
            }
        }
        let rough = rough.clamp(0.03, 1.0);
        let metal = metal.clamp(0.0, 1.0);
        let a2 = (rough.powi(4) + var).min(1.0);
        let rough = a2.sqrt().sqrt(); // rugosité « perceptuelle » élargie
        let nv = dot(n, vdir).clamp(1e-3, 1.0);
        let f0 = mix([0.04; 3], base, metal);
        let diff = mul(base, 1.0 - metal);

        let mut col = m.emissive;
        // lumière clé directionnelle : Lambert + GGX, ombre portée
        let l = cam.key;
        let nl = dot(n, l);
        if nl > 0.0 && dot(ng, l) > -0.05 {
            let vis = ctx.shadow.map_or(1.0, |s| s.lit(pos, ng, noise));
            if vis > 0.0 {
                let hv = norm(add(l, vdir));
                let (nh, vh) = (dot(n, hv).max(0.0), dot(vdir, hv).max(0.0));
                let d = a2 / (std::f32::consts::PI * ((nh * nh) * (a2 - 1.0) + 1.0).powi(2));
                let k = (rough + 1.0) * (rough + 1.0) / 8.0;
                let g = (nl / (nl * (1.0 - k) + k)) * (nv / (nv * (1.0 - k) + k));
                let f = add(f0, mul(sub([1.0; 3], f0), (1.0 - vh).powi(5)));
                let s = (d * g / (4.0 * nl * nv)).min(40.0) * KEY_SPEC;
                let brdf = add(mul(diff, std::f32::consts::FRAC_1_PI), mul(f, s));
                col = add(col, mul(vmul(brdf, KEY_COL), nl * vis));
            }
        }
        // éclairage d'environnement (split-sum) : irradiance + radiance préfiltrée × env BRDF
        let ao_t = (ao * ssao).clamp(0.0, 1.0);
        let r = sub(mul(n, 2.0 * dot(n, vdir)), vdir);
        let rr = [
            -rough + 1.0,
            -0.0275 * rough + 0.0425,
            -0.572 * rough + 1.04,
            0.022 * rough - 0.04,
        ];
        let a004 = (rr[0] * rr[0]).min((2.0f32).powf(-9.28 * nv)) * rr[0] + rr[1];
        let (ea, eb) = (-1.04 * a004 + rr[2], 1.04 * a004 + rr[3]);
        // occlusion spéculaire (Lagarde) et horizon (reflet sous la surface géométrique)
        let so = ((nv + ao_t).powf((-16.0 * a2.sqrt() - 1.0).exp2()) - 1.0 + ao_t).clamp(0.0, 1.0);
        let hz = (1.0 + 1.3 * dot(r, ng)).clamp(0.0, 1.0);
        let spec = mul(
            vmul(add(mul(f0, ea), [eb; 3]), ctx.env.spec(r, rough)),
            so * hz * hz,
        );
        let dif = mul(vmul(diff, ctx.env.irr(n)), ao_t);
        col = add(col, add(dif, spec));

        if m.blend {
            let a = (alpha * (1.0 - 0.5 * m.transmission)).clamp(0.0, 1.0);
            // diffus atténué par alpha, spéculaire conservé (reflets du verre)
            return (mul(col, a.max(0.35)), a);
        }
        (col, 1.0)
    }
}

/// Options de rendu de l'aperçu.
#[derive(Clone, Copy, Debug)]
pub struct RenderOpts {
    /// Suréchantillonnage par axe (1 à 4).
    pub ss: usize,
    /// Exposition en EV (0 = neutre).
    pub exposure: f32,
    pub bg: Background,
    /// Sol attrape-ombres sous la scène.
    pub floor: bool,
}

impl Default for RenderOpts {
    fn default() -> Self {
        RenderOpts {
            ss: 2,
            exposure: 0.0,
            bg: Background::Dark,
            floor: true,
        }
    }
}

/// Fond de l'image.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Background {
    /// Dégradé sombre doux (salle de casino).
    Dark,
    /// Gris chaud clair (studio).
    Light,
    /// L'environnement d'éclairage lui-même, légèrement flou.
    Env,
}

impl Background {
    pub fn parse(s: &str) -> Option<Background> {
        match s {
            "dark" => Some(Background::Dark),
            "light" => Some(Background::Light),
            "env" => Some(Background::Env),
            _ => None,
        }
    }
}

const NONE: u32 = u32::MAX;
const BASE_EXPOSURE: f32 = 1.35;
/// Lumière clé (radiance × π, linéaire) et poids de son spéculaire analytique
/// (le reflet net de la boîte à lumière vient déjà de l'environnement).
const KEY_COL: V3 = [3.1, 2.92, 2.62];
const KEY_SPEC: f32 = 0.6;
/// Directions des sources dans le repère « studio » (x = droite caméra, y = haut,
/// z = vers la caméra), tourné avec l'azimut de la vue.
const KEY_L: V3 = [-0.8, 0.72, 0.32];
const FILL_L: V3 = [0.85, 0.65, 0.45];
const RIM_L: V3 = [0.35, 1.1, -0.85];

struct Ctx<'a> {
    cam: &'a Camera,
    env: &'a Env,
    shadow: Option<&'a Shadow>,
}

struct STri {
    v: [Vert; 3],
    mat: u32,
    has_t: bool,
    /// Normale de face en repère caméra (vers l'observateur).
    nc: V3,
}

/// Triangle prêt à rasteriser : plans barycentriques écran `b_i = e[i]·(x, y, 1)` et
/// clé de profondeur `k` interpolée linéairement à l'écran (la plus grande l'emporte).
#[derive(Clone, Copy)]
struct RTri {
    e: [[f64; 3]; 3],
    k: [f32; 3],
    x0: f64,
    x1: f64,
    y0: f64,
    y1: f64,
}

impl RTri {
    fn new(s: [[f64; 2]; 3], k: [f32; 3]) -> Option<RTri> {
        let area = (s[1][0] - s[0][0]) * (s[2][1] - s[0][1]) - (s[1][1] - s[0][1]) * (s[2][0] - s[0][0]);
        if area.abs() < 1e-12 || !area.is_finite() {
            return None;
        }
        let mut e = [[0.0f64; 3]; 3];
        for (i, ei) in e.iter_mut().enumerate() {
            let (p, q) = (s[(i + 1) % 3], s[(i + 2) % 3]);
            *ei = [
                (p[1] - q[1]) / area,
                (q[0] - p[0]) / area,
                (p[0] * q[1] - q[0] * p[1]) / area,
            ];
        }
        let (xs, ys) = (s.map(|p| p[0]), s.map(|p| p[1]));
        Some(RTri {
            e,
            k,
            x0: xs.iter().cloned().fold(f64::MAX, f64::min),
            x1: xs.iter().cloned().fold(f64::MIN, f64::max),
            y0: ys.iter().cloned().fold(f64::MAX, f64::min),
            y1: ys.iter().cloned().fold(f64::MIN, f64::max),
        })
    }
}

const BAND_ROWS: usize = 16;

/// Z-buffer plein cadre `w`×`h` (clé max), en parallèle par bandes de lignes.
/// `sel` choisit les triangles à dessiner.
fn raster(
    tris: &[RTri],
    sel: &(dyn Fn(usize) -> bool + Sync),
    w: usize,
    h: usize,
    zb: &mut [f32],
    ib: &mut [u32],
) {
    let nb = h.div_ceil(BAND_ROWS);
    let mut bins: Vec<Vec<u32>> = vec![Vec::new(); nb];
    for (i, t) in tris.iter().enumerate() {
        if t.x1 < 0.0 || t.x0 > w as f64 || t.y1 < 0.0 || t.y0 > h as f64 || !sel(i) {
            continue;
        }
        let b0 = (t.y0.max(0.0) as usize) / BAND_ROWS;
        let b1 = (t.y1.min(h as f64 - 1.0).max(0.0) as usize) / BAND_ROWS;
        for bin in bins.iter_mut().take(b1.min(nb - 1) + 1).skip(b0) {
            bin.push(i as u32);
        }
    }
    zb.par_chunks_mut(w * BAND_ROWS)
        .zip(ib.par_chunks_mut(w * BAND_ROWS))
        .zip(bins.par_iter())
        .enumerate()
        .for_each(|(bi, ((z, id), bin))| {
            let ybase = bi * BAND_ROWS;
            let rows = z.len() / w;
            for &ti in bin {
                let t = &tris[ti as usize];
                let xa = t.x0.floor().max(0.0) as usize;
                let xb = t.x1.ceil().min(w as f64 - 1.0).max(0.0) as usize;
                let ya = (t.y0.floor().max(0.0) as usize).max(ybase);
                let yb = (t.y1.ceil().max(0.0) as usize).min(ybase + rows - 1);
                for y in ya..=yb {
                    let py = y as f64 + 0.5;
                    let row = (y - ybase) * w;
                    // bornes en x de la ligne : intersection des trois demi-plans
                    let (mut lo, mut hi) = (xa as f64, xb as f64 + 1.0);
                    for e in &t.e {
                        let (a, c) = (e[0], e[1] * py + e[2]);
                        if a.abs() < 1e-15 {
                            if c < -1e-9 {
                                hi = lo - 1.0;
                            }
                        } else {
                            let x = (-1e-9 - c) / a - 0.5; // b >= -1e-9 au centre x+0.5
                            if a > 0.0 {
                                lo = lo.max(x.floor());
                            } else {
                                hi = hi.min(x.ceil() + 1.0);
                            }
                        }
                    }
                    let (lo, hi) = (lo.max(xa as f64) as usize, hi.min(xb as f64 + 1.0));
                    if hi <= lo as f64 {
                        continue;
                    }
                    for x in lo..hi as usize {
                        let px = x as f64 + 0.5;
                        let b0 = t.e[0][0] * px + t.e[0][1] * py + t.e[0][2];
                        let b1 = t.e[1][0] * px + t.e[1][1] * py + t.e[1][2];
                        let b2 = 1.0 - b0 - b1;
                        if b0 < -1e-9 || b1 < -1e-9 || b2 < -1e-9 {
                            continue;
                        }
                        let key = (b0 * t.k[0] as f64 + b1 * t.k[1] as f64 + b2 * t.k[2] as f64)
                            as f32;
                        let k = row + x;
                        if key > z[k] {
                            z[k] = key;
                            id[k] = ti;
                        }
                    }
                }
            }
        });
}

/// Bruit à gradient entrelacé (Jimenez) : rotation par échantillon, effacée par la réduction.
fn ign(x: f32, y: f32) -> f32 {
    let f = 0.067_110_56 * x + 0.005_837_15 * y;
    let f = 52.982_918 * (f - f.floor());
    f - f.floor()
}

fn smooth(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

// ---------------------------------------------------------------- occlusion ambiante

/// AO en espace écran (type SAO) : spirale d'échantillons dans un disque de rayon `radius`
/// (mètres) autour de chaque échantillon, puis flou bilatéral 4×4 qui efface le motif.
fn ssao(
    zo: &[f32],
    to: &[u32],
    stris: &[STri],
    cam: &Camera,
    w: usize,
    h: usize,
    radius: f32,
) -> Vec<f32> {
    const NS: usize = 16;
    const BAYER: [f32; 16] = [
        0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0, 3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0,
    ];
    let fpx = h as f32 / (2.0 * cam.tan); // focale en pixels
    let r2 = radius * radius;
    let cpos = |x: f32, y: f32, z: f32| {
        [
            ((x / w as f32) * 2.0 - 1.0) * cam.tan * cam.aspect * z,
            (1.0 - (y / h as f32) * 2.0) * cam.tan * z,
            z,
        ]
    };
    let mut raw = vec![1.0f32; w * h];
    raw.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for (x, o) in row.iter_mut().enumerate() {
            let k = y * w + x;
            if to[k] == NONE {
                continue;
            }
            let z = 1.0 / zo[k];
            let rpx = (radius * fpx / z).min(h as f32 * 0.2);
            if rpx < 1.5 {
                continue;
            }
            let p = cpos(x as f32 + 0.5, y as f32 + 0.5, z);
            let nrm = stris[to[k] as usize].nc;
            let j = BAYER[(y & 3) * 4 + (x & 3)] / 16.0;
            let phi = j * std::f32::consts::TAU;
            let mut occ = 0.0;
            for i in 0..NS {
                let a = (i as f32 + 0.5 + j * 0.5) / NS as f32;
                let ang = phi + i as f32 * 2.4; // angle d'or
                let rr = a * a * rpx; // plus dense près du centre : contacts fins + grands creux
                let sx = x as f32 + 0.5 + ang.cos() * rr;
                let sy = y as f32 + 0.5 + ang.sin() * rr;
                if sx < 0.0 || sy < 0.0 || sx >= w as f32 || sy >= h as f32 {
                    continue;
                }
                let kk = sy as usize * w + sx as usize;
                if to[kk] == NONE {
                    continue;
                }
                let q = cpos(sx, sy, 1.0 / zo[kk]);
                let v = sub(q, p);
                let vv = dot(v, v);
                if vv > r2 || vv < 1e-12 {
                    continue;
                }
                occ += (dot(v, nrm) / vv.sqrt() - 0.08).max(0.0) * (1.0 - vv / r2);
            }
            *o = (1.0 - 4.5 * occ / NS as f32).clamp(0.0, 1.0);
        }
    });
    // flou bilatéral 4×4 (poids selon l'écart de profondeur relatif)
    let mut out = vec![1.0f32; w * h];
    out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for (x, o) in row.iter_mut().enumerate() {
            let k = y * w + x;
            if to[k] == NONE {
                continue;
            }
            let z = zo[k];
            let (mut s, mut ws) = (0.0, 0.0);
            for dy in -2i32..2 {
                let yy = y as i32 + dy;
                if yy < 0 || yy >= h as i32 {
                    continue;
                }
                for dx in -2i32..2 {
                    let xx = x as i32 + dx;
                    if xx < 0 || xx >= w as i32 {
                        continue;
                    }
                    let kk = yy as usize * w + xx as usize;
                    if to[kk] == NONE {
                        continue;
                    }
                    let d = (zo[kk] - z).abs() / z;
                    let wt = (1.0 - d * 40.0).max(0.0);
                    s += raw[kk] * wt;
                    ws += wt;
                }
            }
            *o = if ws > 0.0 { s / ws } else { raw[k] };
        }
    });
    out
}

// ---------------------------------------------------------------- ombres

/// Carte d'ombre orthographique de la lumière clé, PCF à disque de Poisson tourné.
struct Shadow {
    /// Vers la lumière ; axes du plan de projection.
    l: V3,
    ax: V3,
    ay: V3,
    u0: f32,
    v0: f32,
    /// Texels par mètre.
    scale: f32,
    w: usize,
    h: usize,
    dmin: f32,
    z: Vec<f32>,
    /// Rayon du noyau PCF en texels.
    rad: f32,
}

const POISSON: [[f32; 2]; 12] = [
    [-0.326, -0.406],
    [-0.840, -0.074],
    [-0.696, 0.457],
    [-0.203, 0.621],
    [0.962, -0.195],
    [0.473, -0.480],
    [0.519, 0.767],
    [0.185, -0.893],
    [0.507, 0.064],
    [0.896, 0.412],
    [-0.322, -0.933],
    [-0.792, -0.598],
];

impl Shadow {
    #[expect(clippy::too_many_arguments, reason = "ported from forma-tex")]
    fn build(
        tris: &[WTri],
        bbox: (V3, V3),
        l: V3,
        cam: &Camera,
        zo: &[f32],
        ws: usize,
        hs: usize,
        pen: f32,
    ) -> Option<Shadow> {
        const RES: f32 = 3072.0;
        let up = if l[1].abs() > 0.95 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let ax = norm(cross(up, l));
        let ay = cross(l, ax);
        // fenêtre des projetants (bbox de la scène)
        let (mut cu0, mut cu1, mut cv0, mut cv1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
        let mut dmin = f32::MAX;
        for i in 0..8 {
            let c = [
                if i & 1 == 0 { bbox.0[0] } else { bbox.1[0] },
                if i & 2 == 0 { bbox.0[1] } else { bbox.1[1] },
                if i & 4 == 0 { bbox.0[2] } else { bbox.1[2] },
            ];
            let (u, v, d) = (dot(c, ax), dot(c, ay), dot(c, l));
            (cu0, cu1, cv0, cv1) = (cu0.min(u), cu1.max(u), cv0.min(v), cv1.max(v));
            dmin = dmin.min(d);
        }
        // fenêtre des points visibles (un échantillon sur 4 par axe suffit)
        let step = 4;
        let vis = (0..hs.div_ceil(step))
            .into_par_iter()
            .map(|yi| {
                let y = yi * step;
                let mut b = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
                for x in (0..ws).step_by(step) {
                    let iz = zo[y * ws + x];
                    if iz <= 0.0 {
                        continue;
                    }
                    let p = cam.unproject(
                        (x as f64 + 0.5) / ws as f64,
                        (y as f64 + 0.5) / hs as f64,
                        1.0 / iz,
                    );
                    let (u, v) = (dot(p, ax), dot(p, ay));
                    b = (b.0.min(u), b.1.max(u), b.2.min(v), b.3.max(v));
                }
                b
            })
            .reduce(
                || (f32::MAX, f32::MIN, f32::MAX, f32::MIN),
                |a, b| (a.0.min(b.0), a.1.max(b.1), a.2.min(b.2), a.3.max(b.3)),
            );
        let m = pen * 2.0;
        let u0 = (vis.0 - m).max(cu0 - m);
        let u1 = (vis.1 + m).min(cu1 + m);
        let v0 = (vis.2 - m).max(cv0 - m);
        let v1 = (vis.3 + m).min(cv1 + m);
        if !(u1 > u0 && v1 > v0) {
            return None;
        }
        let scale = (RES / (u1 - u0).max(v1 - v0)).min(40_000.0);
        let (w, h) = (
            ((u1 - u0) * scale).ceil() as usize + 1,
            ((v1 - v0) * scale).ceil() as usize + 1,
        );
        let dmin = dmin - 1.0;
        let rt: Vec<RTri> = tris
            .par_iter()
            .filter_map(|t| {
                let s = t.v.map(|v| {
                    [
                        ((dot(v.p, ax) - u0) * scale) as f64,
                        ((v1 - dot(v.p, ay)) * scale) as f64,
                    ]
                });
                RTri::new(s, t.v.map(|v| dot(v.p, l) - dmin))
            })
            .collect();
        let mut z = vec![0.0f32; w * h];
        let mut ids = vec![NONE; w * h];
        raster(&rt, &|_| true, w, h, &mut z, &mut ids);
        Some(Shadow {
            l,
            ax,
            ay,
            u0,
            v0: v1,
            scale,
            w,
            h,
            dmin,
            z,
            rad: (pen * scale).max(1.5),
        })
    }

    /// Fraction éclairée (0..1) au point `p` de normale géométrique `n`.
    fn lit(&self, p: V3, n: V3, noise: f32) -> f32 {
        let texel = 1.0 / self.scale;
        // biais : décalage selon la normale (proportionnel à la pente) + vers la lumière
        let nl = dot(n, self.l).clamp(0.0, 1.0);
        let off = texel * (0.6 + self.rad * 0.5) * (1.0 - nl * nl).sqrt().max(0.25);
        let q = add(add(p, mul(n, off)), mul(self.l, texel * 1.0));
        let (x, y) = (
            (dot(q, self.ax) - self.u0) * self.scale,
            (self.v0 - dot(q, self.ay)) * self.scale,
        );
        let d = dot(q, self.l) - self.dmin;
        let (sa, ca) = (noise * std::f32::consts::TAU).sin_cos();
        let mut lit = 0.0;
        for o in &POISSON {
            let ox = (o[0] * ca - o[1] * sa) * self.rad;
            let oy = (o[0] * sa + o[1] * ca) * self.rad;
            let (sx, sy) = (x + ox, y + oy);
            if sx < 0.0 || sy < 0.0 || sx >= self.w as f32 || sy >= self.h as f32 {
                lit += 1.0;
                continue;
            }
            let zz = self.z[sy as usize * self.w + sx as usize];
            if zz <= d {
                lit += 1.0;
            }
        }
        lit / POISSON.len() as f32
    }
}

// ---------------------------------------------------------------- environnement

/// Carte latitude-longitude (repère studio) : u = azimut, v = angle depuis le zénith.
struct LatLong {
    w: usize,
    h: usize,
    px: Vec<V3>,
}

fn dir_uv(d: V3) -> (f32, f32) {
    let u = d[0].atan2(d[2]) / std::f32::consts::TAU + 0.5;
    let v = d[1].clamp(-1.0, 1.0).acos() / std::f32::consts::PI;
    (u, v)
}

fn uv_dir(u: f32, v: f32) -> V3 {
    let (sp, cp) = ((u - 0.5) * std::f32::consts::TAU).sin_cos();
    let (st, ct) = (v * std::f32::consts::PI).sin_cos();
    [st * sp, ct, st * cp]
}

impl LatLong {
    /// Évalue `f` au centre des texels, suréchantillonné `s`×`s`.
    fn new(w: usize, h: usize, s: usize, f: &(dyn Fn(V3) -> V3 + Sync)) -> LatLong {
        let px = (0..w * h)
            .into_par_iter()
            .map(|i| {
                let (x, y) = (i % w, i / w);
                let mut c = [0.0; 3];
                for sy in 0..s {
                    for sx in 0..s {
                        let u = (x as f32 + (sx as f32 + 0.5) / s as f32) / w as f32;
                        let v = (y as f32 + (sy as f32 + 0.5) / s as f32) / h as f32;
                        c = add(c, f(uv_dir(u, v)));
                    }
                }
                mul(c, 1.0 / (s * s) as f32)
            })
            .collect();
        LatLong { w, h, px }
    }

    fn half(&self) -> LatLong {
        let (w, h) = ((self.w / 2).max(1), (self.h / 2).max(1));
        let mut px = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let (x0, y0) = ((2 * x).min(self.w - 1), (2 * y).min(self.h - 1));
                let (x1, y1) = ((2 * x + 1).min(self.w - 1), (2 * y + 1).min(self.h - 1));
                let s = add(
                    add(self.px[y0 * self.w + x0], self.px[y0 * self.w + x1]),
                    add(self.px[y1 * self.w + x0], self.px[y1 * self.w + x1]),
                );
                px.push(mul(s, 0.25));
            }
        }
        LatLong { w, h, px }
    }

    fn sample(&self, d: V3) -> V3 {
        let (u, v) = dir_uv(d);
        let x = u * self.w as f32 - 0.5;
        let y = (v * self.h as f32 - 0.5).clamp(0.0, (self.h - 1) as f32);
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let xa = (x0 as i64).rem_euclid(self.w as i64) as usize;
        let xb = (xa + 1) % self.w;
        let ya = y0 as usize;
        let yb = (ya + 1).min(self.h - 1);
        let p = |x: usize, y: usize| self.px[y * self.w + x];
        mix(
            mix(p(xa, ya), p(xb, ya), fx),
            mix(p(xa, yb), p(xb, yb), fx),
            fy,
        )
    }
}

/// Panneau lumineux rectangulaire centré sur la direction `c` (demi-tailles en tangente).
fn panel(l: V3, c: V3, hu: f32, hv: f32, soft: f32) -> f32 {
    let c = norm(c);
    let cd = dot(l, c);
    if cd <= 0.05 {
        return 0.0;
    }
    let up = if c[1].abs() > 0.95 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let cu = norm(cross(up, c));
    let cv = cross(c, cu);
    let (u, v) = (dot(l, cu) / cd, dot(l, cv) / cd);
    let m = (1.0 - smooth(hu - soft, hu + soft, u.abs())) * (1.0 - smooth(hv - soft, hv + soft, v.abs()));
    // léger dégradé vers les bords, comme une vraie boîte à lumière
    m * (1.0 - 0.3 * (u / hu).powi(2) - 0.15 * (v / hv).powi(2)).max(0.3)
}

/// Studio procédural (radiance linéaire HDR) dans le repère studio. `key` = false : version
/// pour l'irradiance diffuse, sans la boîte principale (la lumière clé analytique, ombrée,
/// s'en charge) et avec des panneaux d'appoint atténués, pour garder des ombres lisibles.
fn sky(l: V3, key: bool) -> V3 {
    let y = l[1];
    let zen = [0.022, 0.023, 0.028];
    let hor = [0.11, 0.10, 0.09];
    let gnd = [0.012, 0.011, 0.010];
    let gh = [0.045, 0.040, 0.034];
    let up = mix(hor, zen, smooth(0.0, 0.5, y));
    let dn = mix(gh, gnd, smooth(0.0, 0.3, -y));
    let mut c = mix(dn, up, smooth(-0.025, 0.025, y));
    let k = if key { 1.0 } else { 0.3 };
    let mut add_p = |m: f32, col: V3| {
        if m > 0.0 {
            c = add(c, mul(col, m * k));
        }
    };
    if key {
        add_p(panel(l, KEY_L, 0.42, 0.30, 0.03), [20.0, 18.5, 16.0]);
    }
    add_p(panel(l, FILL_L, 0.45, 0.30, 0.06), [1.3, 1.5, 1.9]);
    add_p(panel(l, RIM_L, 0.30, 0.22, 0.03), [2.0, 2.1, 2.3]);
    // bande zénithale longue et fine (reflet filant sur le chrome)
    add_p(panel(l, [0.0, 1.0, -0.12], 0.06, 0.9, 0.012), [7.0, 7.0, 7.3]);
    // deux tubes verticaux sur les côtés, au-dessus de l'horizon
    add_p(panel(l, [-0.95, 0.45, -0.3], 0.035, 0.3, 0.01), [4.0, 3.8, 3.5]);
    add_p(panel(l, [0.9, 0.45, -0.45], 0.035, 0.3, 0.01), [3.2, 3.4, 3.8]);
    c
}

/// Rugosités des niveaux préfiltrés.
const ENV_RS: [f32; 7] = [0.0, 0.1, 0.2, 0.35, 0.5, 0.7, 1.0];

/// Éclairage d'environnement préfiltré (split-sum).
struct Env {
    /// Repère studio horizontal : droite caméra, vers la caméra.
    hr: V3,
    hb: V3,
    spec: Vec<LatLong>,
    /// Irradiance / π (multiplier par l'albédo).
    irr: LatLong,
}

fn radical_inverse(mut b: u32) -> f32 {
    b = b.reverse_bits();
    b as f32 * 2.328_306_4e-10
}

impl Env {
    fn new(hr: V3, hb: V3) -> Env {
        let base = LatLong::new(512, 256, 2, &|d| sky(d, true));
        let mut mips = vec![base];
        while mips.last().unwrap().h > 4 {
            let m = mips.last().unwrap().half();
            mips.push(m);
        }
        let texel0 = 4.0 * std::f32::consts::PI / (512.0 * 256.0);
        let mut spec = Vec::with_capacity(ENV_RS.len());
        for &r in &ENV_RS[1..] {
            let (w, h) = if r <= 0.1 {
                (256, 128)
            } else if r <= 0.2 {
                (128, 64)
            } else {
                (64, 32)
            };
            let a2 = (r * r) * (r * r);
            const NS: u32 = 128;
            let lvl = LatLong::new(w, h, 1, &|nrm| {
                // échantillonnage d'importance GGX, N = V = R, mips filtrés selon la pdf
                let up = if nrm[1].abs() > 0.99 {
                    [1.0, 0.0, 0.0]
                } else {
                    [0.0, 1.0, 0.0]
                };
                let tx = norm(cross(up, nrm));
                let ty = cross(nrm, tx);
                let (mut acc, mut wsum) = ([0.0; 3], 0.0);
                for i in 0..NS {
                    let (e1, e2) = ((i as f32 + 0.5) / NS as f32, radical_inverse(i));
                    let ct = ((1.0 - e2) / (1.0 + (a2 - 1.0) * e2)).sqrt();
                    let st = (1.0 - ct * ct).max(0.0).sqrt();
                    let (sp, cp) = (e1 * std::f32::consts::TAU).sin_cos();
                    let hh = add(add(mul(tx, st * cp), mul(ty, st * sp)), mul(nrm, ct));
                    let ld = sub(mul(hh, 2.0 * dot(nrm, hh)), nrm);
                    let nl = dot(nrm, ld);
                    if nl <= 0.0 {
                        continue;
                    }
                    let d = a2 / (std::f32::consts::PI * (ct * ct * (a2 - 1.0) + 1.0).powi(2));
                    let pdf = d / 4.0;
                    let lod = (0.5 * (1.0 / (NS as f32 * pdf * texel0)).log2() + 1.0)
                        .clamp(0.0, (mips.len() - 1) as f32);
                    let l0 = lod.floor() as usize;
                    let f = lod - l0 as f32;
                    let mut c = mips[l0].sample(ld);
                    if f > 0.0 && l0 + 1 < mips.len() {
                        c = mix(c, mips[l0 + 1].sample(ld), f);
                    }
                    acc = add(acc, mul(c, nl));
                    wsum += nl;
                }
                mul(acc, 1.0 / wsum.max(1e-6))
            });
            spec.push(lvl);
        }
        spec.insert(0, mips.swap_remove(0));
        // irradiance : intégration directe d'une petite carte sans la boîte principale
        let src = LatLong::new(64, 32, 4, &|d| sky(d, false));
        let dirs: Vec<(V3, f32)> = (0..src.w * src.h)
            .map(|i| {
                let (x, y) = (i % src.w, i / src.w);
                let v = (y as f32 + 0.5) / src.h as f32;
                let d = uv_dir((x as f32 + 0.5) / src.w as f32, v);
                let dw = (std::f32::consts::TAU / src.w as f32)
                    * (std::f32::consts::PI / src.h as f32)
                    * (v * std::f32::consts::PI).sin();
                (d, dw)
            })
            .collect();
        let irr = LatLong::new(32, 16, 1, &|nrm| {
            let mut e = [0.0; 3];
            for (i, (d, dw)) in dirs.iter().enumerate() {
                let c = dot(nrm, *d);
                if c > 0.0 {
                    e = add(e, mul(src.px[i], c * dw));
                }
            }
            mul(e, std::f32::consts::FRAC_1_PI)
        });
        Env { hr, hb, spec, irr }
    }

    fn local(&self, d: V3) -> V3 {
        [dot(d, self.hr), d[1], dot(d, self.hb)]
    }

    /// Radiance préfiltrée dans la direction `d` (monde) pour la rugosité `r`.
    fn spec(&self, d: V3, r: f32) -> V3 {
        let l = self.local(d);
        let r = r.clamp(0.0, 1.0);
        let i = ENV_RS.iter().rposition(|&x| x <= r).unwrap_or(0).min(ENV_RS.len() - 2);
        let f = ((r - ENV_RS[i]) / (ENV_RS[i + 1] - ENV_RS[i])).clamp(0.0, 1.0);
        let a = self.spec[i].sample(l);
        if f < 1e-3 {
            return a;
        }
        mix(a, self.spec[i + 1].sample(l), f)
    }

    fn irr(&self, n: V3) -> V3 {
        self.irr.sample(self.local(n))
    }
}

/// Couleur de fond (linéaire, après tone mapping) en (x, y) normalisés.
fn background(bg: Background, cam: &Camera, env: &Env, expo: f32, x: f64, y: f64) -> V3 {
    let (x, y) = (x as f32, y as f32);
    match bg {
        Background::Dark => {
            // dégradé vertical sombre + vignette douce
            let top = [0.016, 0.018, 0.026];
            let bot = [0.004, 0.0042, 0.0055];
            let c = mix(top, bot, smooth(0.0, 1.0, y));
            let (dx, dy) = (x - 0.5, y - 0.45);
            let v = 1.0 + 0.35 * (1.0 - smooth(0.0, 0.6, (dx * dx + dy * dy).sqrt()));
            mul(c, v)
        }
        Background::Light => {
            let c = mix([0.80, 0.79, 0.76], [0.62, 0.61, 0.59], smooth(0.0, 1.0, y));
            c.map(srgb_to_lin)
        }
        Background::Env => {
            let d = cam.ray(x as f64, y as f64);
            aces(mul(env.spec(d, 0.2), expo))
        }
    }
}

/// Filtre de Mitchell-Netravali (B = C = 1/3), support [-2, 2].
fn mitchell(x: f32) -> f32 {
    let x = x.abs();
    let (b, c) = (1.0 / 3.0, 1.0 / 3.0);
    if x < 1.0 {
        ((12.0 - 9.0 * b - 6.0 * c) * x * x * x + (-18.0 + 12.0 * b + 6.0 * c) * x * x
            + (6.0 - 2.0 * b))
            / 6.0
    } else if x < 2.0 {
        ((-b - 6.0 * c) * x * x * x
            + (6.0 * b + 30.0 * c) * x * x
            + (-12.0 * b - 48.0 * c) * x
            + (8.0 * b + 24.0 * c))
            / 6.0
    } else {
        0.0
    }
}

/// Réduit l'image suréchantillonnée (linéaire) en RGB8 sRGB, tramage triangulaire.
fn resolve(col: &[[f32; 3]], ws: usize, hs: usize, w: usize, h: usize, ss: usize) -> Vec<u8> {
    // poids : (décalage en échantillons depuis o*ss, poids), normalisés
    let taps: Vec<(i64, f32)> = if ss == 1 {
        vec![(0, 1.0)]
    } else {
        let r = 2 * ss as i64;
        let t: Vec<(i64, f32)> = (-r..r + ss as i64)
            .map(|k| (k, mitchell((k as f32 + 0.5) / ss as f32 - 0.5)))
            .filter(|(_, w)| w.abs() > 1e-6)
            .collect();
        let s: f32 = t.iter().map(|t| t.1).sum();
        t.into_iter().map(|(k, w)| (k, w / s)).collect()
    };
    // passe horizontale : ws×hs -> w×hs
    let mut tmp = vec![[0.0f32; 3]; w * hs];
    tmp.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let src = &col[y * ws..(y + 1) * ws];
        for (x, o) in row.iter_mut().enumerate() {
            let mut a = [0.0; 3];
            for &(k, wt) in &taps {
                let sx = (x as i64 * ss as i64 + k).clamp(0, ws as i64 - 1) as usize;
                a = add(a, mul(src[sx], wt));
            }
            *o = a;
        }
    });
    // passe verticale + encodage
    let mut out = vec![0u8; w * h * 3];
    out.par_chunks_mut(w * 3).enumerate().for_each(|(y, row)| {
        for x in 0..w {
            let mut a = [0.0; 3];
            for &(k, wt) in &taps {
                let sy = (y as i64 * ss as i64 + k).clamp(0, hs as i64 - 1) as usize;
                a = add(a, mul(tmp[sy * w + x], wt));
            }
            // tramage triangulaire ±1 LSB contre les bandes du dégradé sombre
            let n = ign(x as f32, y as f32) + ign(x as f32 + 37.0, y as f32 + 11.0) - 1.0;
            for k in 0..3 {
                row[x * 3 + k] = (lin_to_srgb(a[k]) * 255.0 + 0.5 + n).clamp(0.0, 255.0) as u8;
            }
        }
    });
    out
}

struct Camera {
    eye: V3,
    r: V3,
    u: V3,
    f: V3,
    tan: f32,
    aspect: f32,
    near: f32,
    dist: f32,
    /// Direction vers la lumière clé (monde).
    key: V3,
    /// Repère studio horizontal (droite, vers la caméra).
    hr: V3,
    hb: V3,
}

impl Camera {
    fn new(bbox: (V3, V3), view: View, aspect: f32) -> Camera {
        let center = mul(add(bbox.0, bbox.1), 0.5);
        let (back, target, dist, fov) = match view {
            View::LookAt { eye, target, fov } => {
                let d = sub(eye, target);
                let l = dot(d, d).sqrt().max(1e-4);
                (mul(d, 1.0 / l), target, Some(l), fov)
            }
            _ => {
                let (az, el, target, dist) = match view {
                    View::Overview => (28.0, 12.0, None, None),
                    View::Auto34 => (-35.0, 25.0, None, None),
                    View::Closeup { target, dist } => (18.0, 8.0, Some(target), Some(dist)),
                    View::Orbit {
                        azimuth,
                        elevation,
                        target,
                        dist,
                    } => (azimuth, elevation, target, dist),
                    View::LookAt { .. } => unreachable!(),
                };
                let (az, el) = (f32::to_radians(az), f32::to_radians(el));
                let back = [az.sin() * el.cos(), el.sin(), az.cos() * el.cos()]; // cible -> caméra
                (back, target.unwrap_or(center), dist, FOV_DEG)
            }
        };
        let tan = (fov.clamp(1.0, 170.0).to_radians() * 0.5).tan();
        let f = mul(back, -1.0);
        let r = if f[1].abs() > 0.999 {
            [1.0, 0.0, 0.0]
        } else {
            norm(cross(f, [0.0, 1.0, 0.0]))
        };
        let u = cross(r, f);
        let dist = dist.unwrap_or_else(|| {
            // plus petite distance qui garde les 8 coins de la bbox dans le champ (+6 % de marge)
            let mut d = 0.0f32;
            for i in 0..8 {
                let c = [
                    if i & 1 == 0 { bbox.0[0] } else { bbox.1[0] },
                    if i & 2 == 0 { bbox.0[1] } else { bbox.1[1] },
                    if i & 4 == 0 { bbox.0[2] } else { bbox.1[2] },
                ];
                let p = sub(c, target);
                let toward = dot(p, back);
                d = d
                    .max(dot(p, r).abs() / (tan * aspect) + toward)
                    .max(dot(p, u).abs() / tan + toward);
            }
            d * 1.06
        });
        let dist = dist.max(1e-3);
        let eye = add(target, mul(back, dist));
        // repère studio : tourne avec l'azimut de la vue, pour garder la lumière
        // « haut-gauche-avant » quelle que soit la vue
        let hb = {
            let b = [back[0], 0.0, back[2]];
            if dot(b, b) > 1e-6 { norm(b) } else { norm(cross([0.0, 1.0, 0.0], r)) }
        };
        let hr = norm(cross([0.0, 1.0, 0.0], hb));
        let hr = if dot(hr, r) < 0.0 { mul(hr, -1.0) } else { hr };
        let key = norm(add(
            add(mul(hr, KEY_L[0]), [0.0, KEY_L[1], 0.0]),
            mul(hb, KEY_L[2]),
        ));
        Camera {
            eye,
            r,
            u,
            f,
            tan,
            aspect,
            near: (dist * 0.01).clamp(1e-4, 0.05),
            dist,
            key,
            hr,
            hb,
        }
    }
    fn to_cam(&self, p: V3) -> V3 {
        let d = sub(p, self.eye);
        [dot(d, self.r), dot(d, self.u), dot(d, self.f)]
    }
    /// Point monde à la position écran normalisée (x, y) et profondeur caméra `z`.
    fn unproject(&self, x: f64, y: f64, z: f32) -> V3 {
        let cx = (x as f32 * 2.0 - 1.0) * self.tan * self.aspect * z;
        let cy = (1.0 - y as f32 * 2.0) * self.tan * z;
        add(
            add(self.eye, mul(self.r, cx)),
            add(mul(self.u, cy), mul(self.f, z)),
        )
    }
    /// Direction du rayon de vue en (x, y) normalisés.
    fn ray(&self, x: f64, y: f64) -> V3 {
        norm(sub(self.unproject(x, y, 1.0), self.eye))
    }
}

/// Tone mapping ACES (ajustement de S. Hill : RRT + ODT, matrices d'entrée/sortie).
fn aces(c: V3) -> V3 {
    let i = [
        0.59719 * c[0] + 0.35458 * c[1] + 0.04823 * c[2],
        0.07600 * c[0] + 0.90834 * c[1] + 0.01566 * c[2],
        0.02840 * c[0] + 0.13383 * c[1] + 0.83777 * c[2],
    ]
    .map(|v| {
        let v = v.max(0.0);
        (v * (v + 0.024_578_6) - 0.000_090_537) / (v * (0.983_729 * v + 0.432_951) + 0.238_081)
    });
    [
        1.60475 * i[0] - 0.53108 * i[1] - 0.07367 * i[2],
        -0.10208 * i[0] + 1.10813 * i[1] - 0.00605 * i[2],
        -0.00327 * i[0] - 0.07276 * i[1] + 1.07602 * i[2],
    ]
    .map(|v| v.clamp(0.0, 1.0))
}

/// Écrit un PNG RGB8.
pub fn write_png(path: &Path, w: u32, h: u32, rgb: &[u8]) -> Result<(), String> {
    if let Some(d) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(d).map_err(|e| format!("{} : {e}", d.display()))?;
    }
    let f = std::fs::File::create(path).map_err(|e| format!("{} : {e}", path.display()))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), w, h);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let mut wr = enc.write_header().map_err(|e| format!("png : {e}"))?;
    wr.write_image_data(rgb).map_err(|e| format!("png : {e}"))?;
    wr.finish().map_err(|e| format!("png : {e}"))
}

/// Syntaxe de `forma-tex preview` (options après les deux chemins).
pub const CLI_USAGE: &str = "forma-tex preview <scene.glb> <rendu.png> [--size 1200x900] [--view overview|34] [--mat nom [--dist m]] [--cam ex,ey,ez:tx,ty,tz[:fov]] [--ss 1|2|3] [--exposure EV] [--bg dark|light|env] [--floor on|off]";

fn parse_v3(s: &str) -> Option<V3> {
    let v: Vec<f32> = s
        .split(',')
        .map(|x| x.trim().parse().ok())
        .collect::<Option<_>>()?;
    (v.len() == 3 && v.iter().all(|x| x.is_finite())).then(|| [v[0], v[1], v[2]])
}

/// `--cam ex,ey,ez:tx,ty,tz[:fov]` -> `View::LookAt` (fov 40° par défaut).
pub fn parse_cam(s: &str) -> Result<View, String> {
    let err = || format!("--cam {s} : attendu ex,ey,ez:tx,ty,tz[:fov] (mètres, degrés)");
    let p: Vec<&str> = s.split(':').collect();
    if !(2..=3).contains(&p.len()) {
        return Err(err());
    }
    let eye = parse_v3(p[0]).ok_or_else(err)?;
    let target = parse_v3(p[1]).ok_or_else(err)?;
    let fov = match p.get(2) {
        Some(f) => f
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|f| *f > 1.0 && *f < 170.0)
            .ok_or_else(err)?,
        None => 40.0,
    };
    if dot(sub(eye, target), sub(eye, target)) < 1e-8 {
        return Err(err());
    }
    Ok(View::LookAt { eye, target, fov })
}

/// Sous-commande `preview` : `args` = arguments après « preview ».
/// Priorité des vues : `--cam` > `--mat` > `--view`.
pub fn cli(args: &[String]) -> Result<(), String> {
    let flag = |name: &str| -> Option<&str> {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .map(String::as_str)
    };
    let mut pos = vec![];
    let mut i = 0;
    while i < args.len() {
        if args[i].starts_with("--") {
            i += 2;
        } else {
            pos.push(args[i].as_str());
            i += 1;
        }
    }
    let usage = || format!("usage : {CLI_USAGE}");
    let (inp, outp) = (*pos.first().ok_or_else(usage)?, *pos.get(1).ok_or_else(usage)?);
    let (w, h) = match flag("--size") {
        Some(s) => s
            .split_once('x')
            .and_then(|(a, b)| Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?)))
            .filter(|&(a, b)| a > 0 && b > 0 && a <= 16384 && b <= 16384)
            .ok_or(format!("--size {s} : attendu LxH, ex. 1600x1000"))?,
        None => (1200, 900),
    };
    let mut o = RenderOpts::default();
    if let Some(s) = flag("--ss") {
        o.ss = s
            .parse()
            .ok()
            .filter(|n| (1..=4).contains(n))
            .ok_or(format!("--ss {s} : 1, 2, 3 ou 4"))?;
    }
    if let Some(s) = flag("--exposure") {
        o.exposure = s
            .parse()
            .ok()
            .filter(|x: &f32| x.is_finite())
            .ok_or(format!("--exposure {s} : nombre (EV) attendu"))?;
    }
    if let Some(s) = flag("--bg") {
        o.bg = Background::parse(s).ok_or(format!("--bg {s} : dark, light ou env"))?;
    }
    if let Some(s) = flag("--floor") {
        o.floor = match s {
            "on" | "1" | "oui" => true,
            "off" | "0" | "non" => false,
            _ => return Err(format!("--floor {s} : on ou off")),
        };
    }
    let t = std::time::Instant::now();
    let sc = Scene::load(Path::new(inp))?;
    let t_load = t.elapsed();
    let view = if let Some(c) = flag("--cam") {
        parse_cam(c)?
    } else if let Some(m) = flag("--mat") {
        let (a, b) = sc
            .material_bbox(m)
            .ok_or(format!("preview : matériau '{m}' absent"))?;
        let c = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0, b[2]];
        let d: f32 = match flag("--dist") {
            Some(x) => x
                .parse()
                .ok()
                .filter(|d: &f32| *d > 0.0)
                .ok_or(format!("--dist {x} : distance en mètres attendue"))?,
            None => 0.45,
        };
        View::Closeup { target: c, dist: d }
    } else {
        match flag("--view") {
            Some("34") | Some("auto34") => View::Auto34,
            Some("overview") | None => View::Overview,
            Some(v) => return Err(format!("--view {v} : overview ou 34")),
        }
    };
    let t = std::time::Instant::now();
    let img = sc.render_with(w, h, view, &o);
    let t_render = t.elapsed();
    write_png(Path::new(outp), w, h, &img)?;
    println!(
        "{outp} : {w}x{h} ss{} ({} triangles) chargement {:.2} s, rendu {:.2} s",
        o.ss,
        sc.triangle_count(),
        t_load.as_secs_f32(),
        t_render.as_secs_f32()
    );
    Ok(())
}

/// Charge `glb_path`, rend la vue `view` en `w`×`h` et l'écrit en PNG dans `out_png`
/// (le dossier parent est créé). Pour plusieurs vues du même fichier, préférer
/// `Scene::load` puis `Scene::render` (les textures ne sont décodées qu'une fois).
pub fn render_glb(
    glb_path: &Path,
    out_png: &Path,
    w: u32,
    h: u32,
    view: View,
) -> Result<(), String> {
    let scene = Scene::load(glb_path)?;
    let rgb = scene.render(w, h, view);
    write_png(out_png, w, h, &rgb)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// Rendus de contrôle de l'étagère : `cargo test --release rendu_etagere -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn rendu_etagere() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let out = root.join("out/rendu_3d");
        let t = Instant::now();
        let sc = Scene::load(&root.join("out/etagere_ftex.glb")).unwrap();
        println!(
            "chargement texturé : {:?} ({} triangles), bbox {:?}",
            t.elapsed(),
            sc.triangle_count(),
            sc.bbox
        );
        let shot = |sc: &Scene, name: &str, w: u32, h: u32, v: View| {
            let t = Instant::now();
            let rgb = sc.render(w, h, v);
            let dt = t.elapsed();
            write_png(&out.join(name), w, h, &rgb).unwrap();
            println!("{name} : {w}x{h} rendu en {dt:?}");
        };
        shot(&sc, "overview.png", 1000, 1500, View::Overview);
        for (mat, name) in [
            ("cereales", "gros_plan_cereales.png"),
            ("conserve", "gros_plan_conserves.png"),
        ] {
            let (lo, hi) = sc.material_bbox(mat).unwrap();
            println!("{mat} : bbox {lo:?} .. {hi:?}");
            let target = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5, hi[2]];
            shot(&sc, name, 1200, 900, View::Closeup { target, dist: 0.75 });
        }
        shot(&sc, "vue_34_gauche.png", 1000, 1500, View::Auto34);
        let (lo, hi) = sc.material_bbox("conserve").unwrap();
        let c = [(lo[0] + hi[0]) * 0.5 - 0.3, hi[1], (lo[2] + hi[2]) * 0.5];
        shot(
            &sc,
            "conserves_dessus.png",
            1200,
            900,
            View::Orbit {
                azimuth: 15.0,
                elevation: 32.0,
                target: Some(c),
                dist: Some(0.3),
            },
        );
        shot(
            &sc,
            "conserves_cote_arriere.png",
            1200,
            900,
            View::Orbit {
                azimuth: -120.0,
                elevation: 15.0,
                target: Some([lo[0], (lo[1] + hi[1]) * 0.5, lo[2] + 0.05]),
                dist: Some(0.4),
            },
        );
        let (lo, hi) = sc.material_bbox("cereales").unwrap();
        shot(
            &sc,
            "cereales_une_boite.png",
            1200,
            900,
            View::Orbit {
                azimuth: 35.0,
                elevation: 20.0,
                target: Some([lo[0] + 0.12, (lo[1] + hi[1]) * 0.5, hi[2]]),
                dist: Some(0.5),
            },
        );
        shot(
            &sc,
            "montant_equerre.png",
            1200,
            900,
            View::Orbit {
                azimuth: -40.0,
                elevation: 5.0,
                target: Some([-0.47, 1.6, 0.0]),
                dist: Some(0.8),
            },
        );
        shot(
            &sc,
            "relief_cereales.png",
            900,
            900,
            View::Orbit {
                azimuth: 0.0,
                elevation: 0.0,
                target: Some([lo[0] + 0.095, (lo[1] + hi[1]) * 0.5 + 0.05, hi[2]]),
                dist: Some(0.2),
            },
        );
        shot(
            &sc,
            "relief_acier.png",
            900,
            900,
            View::Orbit {
                azimuth: 0.0,
                elevation: 0.0,
                target: Some([0.0, 1.75, -0.19]),
                dist: Some(0.35),
            },
        );
        let t = Instant::now();
        render_glb(
            &root.join("../etagere.glb"),
            &out.join("avant_overview.png"),
            1000,
            1500,
            View::Overview,
        )
        .unwrap();
        println!(
            "avant_overview.png : chargement + rendu + écriture en {:?}",
            t.elapsed()
        );
    }
}
