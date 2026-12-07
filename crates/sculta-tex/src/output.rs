//! Sorties : normal map, PNG, planche contact.
//!
//! CONTRAT (figé, utilisé par lib.rs/main.rs) :

use rayon::prelude::*;
use std::io;

/// Images d'une texture rendue, `res`x`res`, ligne 0 = haut de l'image (v = 0).
pub struct Images {
    pub res: u32,
    pub base: Vec<[f32; 3]>, // couleur sRGB 0..1
    pub alpha: Option<Vec<f32>>,
    pub rough: Vec<f32>,
    pub metal: Vec<f32>,
    pub height: Vec<f32>, // 0..1
    pub tile: bool,
    pub bump: f32, // intensité du relief (en-tête `bump`, défaut 1)
}

/// Normal map tangent-space convention glTF/OpenGL (+X droite, +Y haut de l'image, +Z sortant),
/// dérivée de `height` par différences centrées (wrap si tile, sinon clamp).
/// Échelle indépendante de la résolution : pente = dH/duv * bump * 0.03.
/// Renvoie des vecteurs normalisés dans [-1,1].
pub fn normals(img: &Images) -> Vec<[f32; 3]> {
    let res = img.res as usize;
    if res == 0 {
        return Vec::new();
    }
    let h = &img.height;
    let tile = img.tile;
    // (H[i+1] - H[i-1]) * res / 2 = dH/duv, puis facteur de relief.
    let k = res as f32 * 0.5 * img.bump * 0.03;
    let prev = |i: usize| {
        if i > 0 {
            i - 1
        } else if tile {
            res - 1
        } else {
            0
        }
    };
    let next = |i: usize| {
        if i + 1 < res {
            i + 1
        } else if tile {
            0
        } else {
            res - 1
        }
    };
    let mut out = vec![[0.0f32, 0.0, 1.0]; res * res];
    out.par_chunks_mut(res).enumerate().for_each(|(y, row)| {
        let (yu, yd) = (prev(y), next(y)); // yu = ligne au-dessus (v plus petit = +Y)
        for (x, n) in row.iter_mut().enumerate() {
            let sx = (h[y * res + next(x)] - h[y * res + prev(x)]) * k;
            // +Y = haut de l'image = indice de ligne décroissant.
            let sy = (h[yu * res + x] - h[yd * res + x]) * k;
            let inv = 1.0 / (sx * sx + sy * sy + 1.0).sqrt();
            *n = [-sx * inv, -sy * inv, inv];
        }
    });
    out
}

#[inline]
fn q8(v: f32) -> u8 {
    // NaN -> 0 (le cast sature), valeurs clampées dans 0..1.
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

fn invalid(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg.to_string())
}

/// Écrit base.png (RGB, ou RGBA si alpha), orm.png (R=1 AO, G=rough, B=metal) et
/// normal.png (n*0.5+0.5) dans `dir` (créé si besoin). 8 bits, valeurs clampées.
pub fn write_maps(img: &Images, normal: &[[f32; 3]], dir: &std::path::Path) -> std::io::Result<()> {
    let res = img.res;
    let n = res as usize * res as usize;
    if img.base.len() != n || img.rough.len() != n || img.metal.len() != n || normal.len() != n {
        return Err(invalid("write_maps: taille des plans incohérente avec res"));
    }
    if img.alpha.as_ref().is_some_and(|a| a.len() != n) {
        return Err(invalid(
            "write_maps: taille du plan alpha incohérente avec res",
        ));
    }
    std::fs::create_dir_all(dir)?;

    let (base, ch): (Vec<u8>, u8) = match &img.alpha {
        Some(a) => (
            img.base
                .par_iter()
                .zip(a.par_iter())
                .flat_map_iter(|(c, &a)| [q8(c[0]), q8(c[1]), q8(c[2]), q8(a)])
                .collect(),
            4,
        ),
        None => (
            img.base
                .par_iter()
                .flat_map_iter(|c| [q8(c[0]), q8(c[1]), q8(c[2])])
                .collect(),
            3,
        ),
    };
    let orm: Vec<u8> = img
        .rough
        .par_iter()
        .zip(img.metal.par_iter())
        .flat_map_iter(|(&r, &m)| [255u8, q8(r), q8(m)])
        .collect();
    let nrm: Vec<u8> = normal
        .par_iter()
        .flat_map_iter(|v| {
            [
                q8(v[0] * 0.5 + 0.5),
                q8(v[1] * 0.5 + 0.5),
                q8(v[2] * 0.5 + 0.5),
            ]
        })
        .collect();

    // Les trois encodages PNG sont indépendants : en parallèle.
    let (a, (b, c)) = rayon::join(
        || write_png(&dir.join("base.png"), res, res, ch, &base),
        || {
            rayon::join(
                || write_png(&dir.join("orm.png"), res, res, 3, &orm),
                || write_png(&dir.join("normal.png"), res, res, 3, &nrm),
            )
        },
    );
    a.and(b).and(c)
}

const THUMB_MAX: usize = 256;
const GAP: usize = 8;
const COLS_MAX: usize = 5;
const BG: [u8; 3] = [34, 34, 34];
const FONT_SCALE: usize = 3;

/// Police 3x5, chiffres 0..9 ; chaque ligne = 3 bits, bit de poids fort à gauche.
const DIGITS: [[u8; 5]; 10] = [
    [0b111, 0b101, 0b101, 0b101, 0b111],
    [0b010, 0b110, 0b010, 0b010, 0b111],
    [0b111, 0b001, 0b111, 0b100, 0b111],
    [0b111, 0b001, 0b111, 0b001, 0b111],
    [0b101, 0b101, 0b111, 0b001, 0b001],
    [0b111, 0b100, 0b111, 0b001, 0b111],
    [0b111, 0b100, 0b111, 0b101, 0b111],
    [0b111, 0b001, 0b010, 0b010, 0b010],
    [0b111, 0b101, 0b111, 0b101, 0b111],
    [0b111, 0b101, 0b111, 0b001, 0b111],
];

/// Aperçu éclairé réduit : renvoie (côté, pixels RGB8).
fn lit_thumb(img: &Images, normal: &[[f32; 3]]) -> (usize, Vec<u8>) {
    let res = img.res as usize;
    let n = res * res;
    if res == 0 || img.base.len() != n || normal.len() != n || img.rough.len() != n {
        return (0, Vec::new());
    }
    // Lumière venant du haut-gauche, repère x droite / y haut / z sortant (celui des normales).
    let l = {
        let v = [-0.5f32, 0.6, 0.8];
        let inv = 1.0 / (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        [v[0] * inv, v[1] * inv, v[2] * inv]
    };
    // Demi-vecteur Blinn pour un observateur en +Z.
    let hv = {
        let v = [l[0], l[1], l[2] + 1.0];
        let inv = 1.0 / (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        [v[0] * inv, v[1] * inv, v[2] * inv]
    };
    let shade = |i: usize| -> [f32; 3] {
        let (nv, c) = (normal[i], img.base[i]);
        let ndl = (nv[0] * l[0] + nv[1] * l[1] + nv[2] * l[2]).max(0.0);
        let ndh = (nv[0] * hv[0] + nv[1] * hv[1] + nv[2] * hv[2]).max(0.0);
        let gloss = 1.0 - img.rough[i].clamp(0.0, 1.0);
        let spec = 0.25 * gloss * gloss * ndh.powi(32);
        let d = 0.3 + 0.8 * ndl;
        [c[0] * d + spec, c[1] * d + spec, c[2] * d + spec]
    };
    let t = res.min(THUMB_MAX);
    let mut out = vec![0u8; t * t * 3];
    out.par_chunks_mut(t * 3).enumerate().for_each(|(ty, row)| {
        let y0 = ty * res / t;
        let y1 = ((ty + 1) * res / t).max(y0 + 1);
        for tx in 0..t {
            let x0 = tx * res / t;
            let x1 = ((tx + 1) * res / t).max(x0 + 1);
            let mut acc = [0.0f32; 3];
            for y in y0..y1 {
                for x in x0..x1 {
                    let s = shade(y * res + x);
                    acc[0] += s[0].clamp(0.0, 1.0);
                    acc[1] += s[1].clamp(0.0, 1.0);
                    acc[2] += s[2].clamp(0.0, 1.0);
                }
            }
            let inv = 1.0 / ((y1 - y0) * (x1 - x0)) as f32;
            row[tx * 3] = q8(acc[0] * inv);
            row[tx * 3 + 1] = q8(acc[1] * inv);
            row[tx * 3 + 2] = q8(acc[2] * inv);
        }
    });
    (t, out)
}

/// Rectangle plein, rogné aux bords de la planche.
#[expect(clippy::too_many_arguments, reason = "ported from forma-tex")]
fn fill_rect(
    buf: &mut [u8],
    w: usize,
    h: usize,
    x: usize,
    y: usize,
    rw: usize,
    rh: usize,
    c: [u8; 3],
) {
    for yy in y..(y + rh).min(h) {
        for xx in x..(x + rw).min(w) {
            buf[(yy * w + xx) * 3..][..3].copy_from_slice(&c);
        }
    }
}

/// Largeur en pixels du pavé du numéro.
fn label_width(seed: u32) -> usize {
    let digits = seed.checked_ilog10().unwrap_or(0) as usize + 1;
    2 * FONT_SCALE + digits * 4 * FONT_SCALE - FONT_SCALE
}

/// Numéro blanc sur pavé noir, coin haut-gauche en (x, y).
fn draw_label(buf: &mut [u8], w: usize, h: usize, x: usize, y: usize, seed: u32) {
    let s = FONT_SCALE;
    let text = seed.to_string();
    let pad = s;
    let adv = 4 * s; // 3 colonnes + 1 d'espacement
    fill_rect(
        buf,
        w,
        h,
        x,
        y,
        label_width(seed),
        2 * pad + 5 * s,
        [0, 0, 0],
    );
    for (i, d) in text.bytes().enumerate() {
        let glyph = &DIGITS[(d - b'0') as usize];
        for (gy, bits) in glyph.iter().enumerate() {
            for gx in 0..3 {
                if bits & (0b100 >> gx) != 0 {
                    fill_rect(
                        buf,
                        w,
                        h,
                        x + pad + i * adv + gx * s,
                        y + pad + gy * s,
                        s,
                        s,
                        [255, 255, 255],
                    );
                }
            }
        }
    }
}

/// Planche contact : vignettes (max 256 px, réduction par moyenne de boîte) d'un aperçu ÉCLAIRÉ
/// (base * (0.3 + 0.8*max(0, n·L)), L venant du haut-gauche, normalisé, + petit spéculaire selon
/// 1-rough) pour voir couleur et relief ensemble. 5 colonnes max, marges de 8 px, fond gris foncé,
/// numéro de graine écrit en haut à gauche de chaque vignette avec une petite police bitmap 3x5
/// (chiffres seulement, agrandie x3, texte blanc sur pavé noir). Écrit un PNG RGB.
pub fn contact_sheet(
    items: &[(u32, &Images, &[[f32; 3]])],
    path: &std::path::Path,
) -> std::io::Result<()> {
    let thumbs: Vec<(usize, Vec<u8>)> = items
        .par_iter()
        .map(|(_, img, nrm)| lit_thumb(img, nrm))
        .collect();
    // Cellule = plus grande vignette (les résolutions peuvent différer), au moins aussi large
    // que le plus long numéro pour qu'il ne soit pas recouvert par la vignette voisine.
    let cell = thumbs.iter().map(|t| t.0).max().unwrap_or(0).max(1);
    let cell = items
        .iter()
        .map(|it| label_width(it.0))
        .fold(cell, usize::max);
    let cols = items.len().clamp(1, COLS_MAX);
    let rows = items.len().div_ceil(cols).max(1);
    let w = GAP + cols * (cell + GAP);
    let h = GAP + rows * (cell + GAP);
    let mut buf: Vec<u8> = BG.iter().copied().cycle().take(w * h * 3).collect();
    for (i, ((seed, _, _), (t, px))) in items.iter().zip(&thumbs).enumerate() {
        let x0 = GAP + (i % cols) * (cell + GAP);
        let y0 = GAP + (i / cols) * (cell + GAP);
        for ty in 0..*t {
            let dst = ((y0 + ty) * w + x0) * 3;
            buf[dst..dst + t * 3].copy_from_slice(&px[ty * t * 3..(ty + 1) * t * 3]);
        }
        draw_label(&mut buf, w, h, x0, y0, *seed);
    }
    write_png(path, w as u32, h as u32, 3, &buf)
}

/// Utilitaire : écrit un PNG 8 bits (`ch` = 1, 3 ou 4).
pub fn write_png(
    path: &std::path::Path,
    w: u32,
    h: u32,
    ch: u8,
    data: &[u8],
) -> std::io::Result<()> {
    let color = match ch {
        1 => png::ColorType::Grayscale,
        3 => png::ColorType::Rgb,
        4 => png::ColorType::Rgba,
        _ => return Err(invalid("write_png: ch doit valoir 1, 3 ou 4")),
    };
    if w == 0 || h == 0 || data.len() != w as usize * h as usize * ch as usize {
        return Err(invalid(
            "write_png: dimensions nulles ou taille de données incohérente",
        ));
    }
    let file = io::BufWriter::new(std::fs::File::create(path)?);
    let mut enc = png::Encoder::new(file, w, h);
    enc.set_color(color);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().map_err(io::Error::other)?;
    writer.write_image_data(data).map_err(io::Error::other)?;
    writer.finish().map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dôme (haut-gauche) + creux (bas-droite) sur fond plat.
    fn synth(res: u32, hue: f32) -> Images {
        let r = res as usize;
        let mut height = vec![0.5f32; r * r];
        let mut base = vec![[0.0f32; 3]; r * r];
        let mut rough = vec![0.0f32; r * r];
        for y in 0..r {
            for x in 0..r {
                let (u, v) = ((x as f32 + 0.5) / r as f32, (y as f32 + 0.5) / r as f32);
                let blob = |cx: f32, cy: f32| {
                    let d2 = ((u - cx).powi(2) + (v - cy).powi(2)) / 0.2f32.powi(2);
                    (1.0 - d2).max(0.0).powi(2)
                };
                height[y * r + x] = 0.5 + 0.5 * blob(0.3, 0.3) - 0.5 * blob(0.7, 0.7);
                base[y * r + x] = [0.55 + 0.3 * hue, 0.6, 0.85 - 0.3 * hue];
                rough[y * r + x] = u; // brillant à gauche, mat à droite
            }
        }
        Images {
            res,
            base,
            alpha: None,
            rough,
            metal: vec![0.0; r * r],
            height,
            tile: false,
            bump: 4.0,
        }
    }

    #[test]
    fn normal_convention() {
        let res = 16u32;
        let r = res as usize;
        let flat = |f: &dyn Fn(usize, usize) -> f32| Images {
            res,
            base: vec![[0.5; 3]; r * r],
            alpha: None,
            rough: vec![0.5; r * r],
            metal: vec![0.0; r * r],
            height: (0..r * r).map(|i| f(i % r, i / r)).collect(),
            tile: false,
            bump: 1.0,
        };
        // Monte vers la droite : la normale penche vers -X.
        let n = normals(&flat(&|x, _| x as f32 / r as f32));
        let c = n[8 * r + 8];
        assert!(c[0] < 0.0 && c[1].abs() < 1e-6 && c[2] > 0.0);
        // dH/du = 1 -> pente 0.03, quelle que soit la résolution.
        assert!((-c[0] / c[2] - 0.03).abs() < 1e-5);
        // Monte vers le haut de l'image (ligne 0) : la normale penche vers -Y.
        let n = normals(&flat(&|_, y| 1.0 - y as f32 / r as f32));
        let c = n[8 * r + 8];
        assert!(c[1] < 0.0 && c[0].abs() < 1e-6);
        assert!((-c[1] / c[2] - 0.03).abs() < 1e-5);
    }

    #[test]
    fn maps_and_sheet() {
        let dir = std::env::var_os("FORMA_TEX_TEST_OUT")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| {
                std::env::temp_dir().join(format!("forma-tex-output-test-{}", std::process::id()))
            });
        let seeds = [0u32, 7, 42, 1983, 65536, 123456789, 4294967295];
        let res = [128u32, 128, 300, 128, 64, 128, 128];
        let imgs: Vec<Images> = (0..7).map(|i| synth(res[i], i as f32 / 6.0)).collect();
        let nrms: Vec<Vec<[f32; 3]>> = imgs.iter().map(normals).collect();
        write_maps(&imgs[0], &nrms[0], &dir.join("maps")).unwrap();
        for f in ["base.png", "orm.png", "normal.png"] {
            assert!(dir.join("maps").join(f).metadata().unwrap().len() > 0);
        }
        // Chemin RGBA : relecture de base.png.
        let mut rgba = synth(32, 0.5);
        rgba.alpha = Some((0..32 * 32).map(|i| (i % 32) as f32 / 31.0).collect());
        let n32 = normals(&rgba);
        write_maps(&rgba, &n32, &dir.join("maps_rgba")).unwrap();
        let file =
            std::io::BufReader::new(std::fs::File::open(dir.join("maps_rgba/base.png")).unwrap());
        let mut rd = png::Decoder::new(file).read_info().unwrap();
        let mut px = vec![0u8; 32 * 32 * 4];
        let info = rd.next_frame(&mut px).unwrap();
        assert_eq!(
            (info.width, info.height, info.color_type),
            (32, 32, png::ColorType::Rgba)
        );
        let i = 5 * 32 + 9;
        let c = rgba.base[i];
        assert_eq!(
            px[i * 4..i * 4 + 4],
            [q8(c[0]), q8(c[1]), q8(c[2]), q8(9.0 / 31.0)]
        );
        // Niveaux de gris.
        write_png(&dir.join("gray.png"), 2, 2, 1, &[0, 85, 170, 255]).unwrap();
        assert!(write_png(&dir.join("bad.png"), 2, 2, 2, &[0; 8]).is_err());

        let items: Vec<(u32, &Images, &[[f32; 3]])> = (0..7)
            .map(|i| (seeds[i], &imgs[i], nrms[i].as_slice()))
            .collect();
        contact_sheet(&items, &dir.join("sheet.png")).unwrap();
        contact_sheet(&[], &dir.join("empty.png")).unwrap();

        // Le flanc haut-gauche du dôme est plus clair que son flanc bas-droit.
        let (t, px) = lit_thumb(&imgs[0], &nrms[0]);
        let lum =
            |u: f32, v: f32| px[((v * t as f32) as usize * t + (u * t as f32) as usize) * 3 + 1];
        assert!(lum(0.22, 0.22) > lum(0.38, 0.38));
        // ... et l'inverse pour le creux.
        assert!(lum(0.62, 0.62) < lum(0.78, 0.78));
    }
}
