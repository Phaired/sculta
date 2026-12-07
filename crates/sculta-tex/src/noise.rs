//! Bruits et motifs procéduraux, tous tileables.
//!
//! CONTRAT (figé, utilisé par eval.rs) :
//! - Les coordonnées (x, y) sont déjà mises à l'échelle : 1 unité = 1 cellule du réseau.
//! - `per = [px, py]` : période entière du réseau sur chaque axe. 0 = pas de répétition.
//!   Quand per > 0, le résultat doit être EXACTEMENT périodique : f(x + px, y) == f(x, y).
//!   (Les indices de réseau sont repliés avec rem_euclid(per) avant le hachage.)
//! - `seed` : graine u32 ; deux graines différentes donnent des bruits décorrélés.
//! - Toutes les fonctions sont pures, sans allocation, rapides (appelées des millions de fois).

/// Hachage entier rapide de bonne qualité (type lowbias32 / pcg).
#[inline]
pub fn hash_u32(x: u32) -> u32 {
    // lowbias32 (Chris Wellons).
    let mut x = x;
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    x
}

/// Hachage de deux indices entiers + graine.
#[inline]
pub fn h2(ix: i32, iy: i32, seed: u32) -> u32 {
    hash_u32((ix as u32).wrapping_mul(0x9E37_79B1) ^ row_hash(iy, seed))
}

/// Hachage -> flottant uniforme dans [0, 1).
#[inline]
pub fn u01(h: u32) -> f32 {
    (h >> 8) as f32 * (1.0 / 16_777_216.0)
}

/// Bruit de valeur (interpolation quintique), sortie dans [0, 1].
pub fn value(x: f32, y: f32, per: [i32; 2], seed: u32) -> f32 {
    let x0 = x.floor();
    let y0 = y.floor();
    let fx = x - x0;
    let fy = y - y0;
    let ix = x0 as i32;
    let iy = y0 as i32;
    let ix0 = fold(ix, per[0]);
    let ix1 = fold(ix.wrapping_add(1), per[0]);
    let r0 = row_hash(fold(iy, per[1]), seed);
    let r1 = row_hash(fold(iy.wrapping_add(1), per[1]), seed);
    let a = u01(col_hash(ix0, r0));
    let b = u01(col_hash(ix1, r0));
    let c = u01(col_hash(ix0, r1));
    let d = u01(col_hash(ix1, r1));
    let u = fade(fx);
    let v = fade(fy);
    let top = a + (b - a) * u;
    let bot = c + (d - c) * u;
    (top + (bot - top) * v).clamp(0.0, 1.0)
}

/// Bruit de gradient (Perlin), sortie dans [0, 1] centrée sur 0.5, écart-type ~0.15-0.2.
pub fn perlin(x: f32, y: f32, per: [i32; 2], seed: u32) -> f32 {
    (0.5 + perlin_s(x, y, per, seed) * PERLIN_SCALE).clamp(0.0, 1.0)
}

/// fBm de Perlin. Octave i : fréquence ~ lac^i, amplitude gain^i.
/// Si per > 0, chaque octave a la période entière round(per * lac^i) et ses coordonnées
/// sont multipliées par round(per*lac^i)/per (par axe), pour rester exactement périodique.
/// Sortie dans [0, 1], centrée 0.5, renormalisée pour un écart-type ~0.17 quel que soit
/// le nombre d'octaves (contraste utilisable sans retouche), clampée à [0, 1].
pub fn fbm(x: f32, y: f32, per: [i32; 2], seed: u32, oct: u32, gain: f32, lac: f32) -> f32 {
    if oct == 0 {
        return 0.5;
    }
    let mut sum = 0.0f32;
    let mut norm2 = 0.0f32;
    let mut amp = 1.0f32;
    let mut freq = 1.0f32;
    for i in 0..oct {
        let (p, sx, sy) = octave(per, freq);
        let o = i as f32;
        let s = perlin_s(
            x * sx + o * OCT_OFF_X,
            y * sy + o * OCT_OFF_Y,
            p,
            seed.wrapping_add(i.wrapping_mul(0x9E37_79B9)),
        );
        sum += s * amp;
        norm2 += amp * amp;
        amp *= gain;
        freq *= lac;
    }
    (0.5 + sum * FBM_NORM / norm2.max(1e-12).sqrt()).clamp(0.0, 1.0)
}

/// fBm « ridged » (crêtes : 1 - |perlin signé|, au carré, pondéré). Sortie [0, 1],
/// valeurs hautes = crêtes fines. Même règle de périodicité que fbm.
pub fn ridged(x: f32, y: f32, per: [i32; 2], seed: u32, oct: u32, gain: f32, lac: f32) -> f32 {
    if oct == 0 {
        return 0.5;
    }
    let mut sum = 0.0f32;
    let mut norm2 = 0.0f32;
    let mut amp = 1.0f32;
    let mut freq = 1.0f32;
    let mut weight = 1.0f32;
    let mut prev_amp = 0.0f32;
    for i in 0..oct {
        let (p, sx, sy) = octave(per, freq);
        let o = i as f32;
        let s = perlin_s(
            x * sx + o * OCT_OFF_X,
            y * sy + o * OCT_OFF_Y,
            p,
            seed.wrapping_add(i.wrapping_mul(0x9E37_79B9)),
        );
        // Crête : 1 - |n| avec n dans [-1, 1], au carré.
        let mut n = 1.0 - (s * std::f32::consts::SQRT_2).abs().min(1.0);
        n *= n;
        // Pondération à la Musgrave : le détail n'apparaît que près des crêtes de l'octave précédente.
        let (mean, var) = if i == 0 {
            (RIDGE_M0, 1.0)
        } else {
            (RIDGE_M1, RIDGE_VR)
        };
        sum += (n * weight - mean) * amp;
        // Variance propre + covariance avec l'octave précédente (introduite par la pondération).
        norm2 += amp * amp * var + 2.0 * prev_amp * amp * RIDGE_COV;
        weight = (n * 2.0).min(1.0);
        prev_amp = amp;
        amp *= gain;
        freq *= lac;
    }
    (0.5 + sum * RIDGE_NORM / norm2.max(1e-12).sqrt()).clamp(0.0, 1.0)
}

/// Résultat de voronoi (distances en unités de cellule).
#[derive(Clone, Copy, Debug, Default)]
pub struct Vor {
    pub f1: f32,   // distance au point le plus proche
    pub f2: f32,   // distance au 2e point
    pub edge: f32, // distance VRAIE au bord de cellule (méthode IQ à deux passes), 0 sur le bord
    pub id: f32,   // identifiant aléatoire de la cellule dans [0,1) (indices repliés par per)
    pub cx: f32,   // centre (point caractéristique) de la cellule, mêmes coordonnées que x,y
    pub cy: f32,
}

/// Voronoi/Worley. jitter dans [0,1] : 0 = grille régulière, 1 = totalement aléatoire.
pub fn voronoi(x: f32, y: f32, per: [i32; 2], seed: u32, jitter: f32) -> Vor {
    let x0 = x.floor();
    let y0 = y.floor();
    let fx = x - x0;
    let fy = y - y0;
    let ix = x0 as i32;
    let iy = y0 as i32;
    let jit = jitter.clamp(0.0, 1.0);

    // Passe 1 : point le plus proche (3x3).
    let mut d1 = f32::MAX;
    let mut d2 = f32::MAX;
    let mut bi = 0i32;
    let mut bj = 0i32;
    let mut mrx = 0.0f32;
    let mut mry = 0.0f32;
    let mut bh = 0u32;
    for j in -1i32..=1 {
        let rh = row_hash(fold(iy.wrapping_add(j), per[1]), seed);
        for i in -1i32..=1 {
            let h = col_hash(fold(ix.wrapping_add(i), per[0]), rh);
            let rx = i as f32 + 0.5 + jit * (u01(h) - 0.5) - fx;
            let ry = j as f32 + 0.5 + jit * (u01(hash_u32(h)) - 0.5) - fy;
            let d = rx * rx + ry * ry;
            if d < d1 {
                d2 = d1;
                d1 = d;
                bi = i;
                bj = j;
                mrx = rx;
                mry = ry;
                bh = h;
            } else if d < d2 {
                d2 = d;
            }
        }
    }

    // Passe 2 : distance vraie au bord (5x5 autour de la cellule gagnante).
    let cix = ix.wrapping_add(bi);
    let ciy = iy.wrapping_add(bj);
    let mut edge = f32::MAX;
    for j in -2i32..=2 {
        let rh = row_hash(fold(ciy.wrapping_add(j), per[1]), seed);
        for i in -2i32..=2 {
            if i == 0 && j == 0 {
                continue;
            }
            let h = col_hash(fold(cix.wrapping_add(i), per[0]), rh);
            let rx = (bi + i) as f32 + 0.5 + jit * (u01(h) - 0.5) - fx;
            let ry = (bj + j) as f32 + 0.5 + jit * (u01(hash_u32(h)) - 0.5) - fy;
            let dx = rx - mrx;
            let dy = ry - mry;
            let l2 = dx * dx + dy * dy;
            if l2 > 1e-12 {
                let e = (0.5 * ((mrx + rx) * dx + (mry + ry) * dy)) / l2.sqrt();
                if e < edge {
                    edge = e;
                }
            }
        }
    }

    Vor {
        f1: d1.sqrt(),
        f2: d2.sqrt(),
        edge: edge.max(0.0),
        id: u01(hash_u32(bh ^ 0x68E3_1DA4)),
        cx: x + mrx,
        cy: y + mry,
    }
}

/// Bruit blanc gaussien N(0,1) déterministe pour un pixel (Box-Muller sur deux hachages).
pub fn gauss(px: u32, py: u32, seed: u32) -> f32 {
    let h1 = hash_u32(px.wrapping_mul(0x9E37_79B1) ^ hash_u32(py ^ seed.wrapping_mul(0x85EB_CA6B)));
    let h2 = hash_u32(h1 ^ 0xB529_7A4D);
    // u1 dans (0, 1] pour que le logarithme reste fini.
    let u1 = ((h1 >> 8) + 1) as f32 * (1.0 / 16_777_216.0);
    let u2 = u01(h2);
    (-2.0 * u1.ln()).sqrt() * (std::f32::consts::TAU * u2).cos()
}

/// Résultat d'un motif de briques / dalles.
#[derive(Clone, Copy, Debug, Default)]
pub struct Brk {
    pub mask: f32, // 1 sur la brique, 0 dans le joint, rampe de largeur `bevel` entre les deux
    pub id: f32,   // aléatoire par brique dans [0,1) (indices repliés par per)
    pub edge: f32, // distance au bord de la brique (unités de x,y), 0 au bord, négatif impossible
    pub lx: f32,   // coordonnées locales dans la brique, [0,1]
    pub ly: f32,
    pub col: f32, // indice de colonne (après décalage) et de rangée
    pub row: f32,
}

/// Paramètres d'appareillage. Tout en unités de (x, y).
#[derive(Clone, Copy, Debug)]
pub struct BrkP {
    pub w: f32,        // largeur d'une brique
    pub h: f32,        // hauteur d'une rangée
    pub mortar: f32,   // largeur totale du joint
    pub offset: f32, // décalage d'une rangée à l'autre, en fraction de w (0.5 = appareil classique)
    pub jitter: f32, // 0..1 : déplace aléatoirement chaque joint vertical (± 0.4*w*jitter max)
    pub bevel: f32,  // largeur de la rampe du masque après le joint
    pub per: [i32; 2], // nombre de colonnes / rangées par période (0 = pas de repli)
    pub seed: u32,
}

/// Appareil de briques. Rangée r = floor(y/h). Décalage de rangée = fract(r*offset)*w.
/// Avec jitter, la position du joint vertical k de la rangée r est déplacée de
/// 0.4*jitter*w*(u01(h2(k mod per_x, r mod per_y, seed)) - 0.5)*2, ce qui reste périodique.
/// edge = min(distance aux joints verticaux, distance aux joints horizontaux) ;
/// mask = smoothstep(mortar/2, mortar/2 + bevel, edge) (si bevel = 0 : marche nette).
pub fn bricks(x: f32, y: f32, p: &BrkP) -> Brk {
    let w = p.w.max(1e-6);
    let h = p.h.max(1e-6);
    let v = y / h;
    let r0 = v.floor();
    let r = r0 as i32;
    // Rangée repliée AVANT le calcul du décalage : garantit la périodicité exacte en y.
    let rf = fold(r, p.per[1]);
    let shift = {
        let s = rf as f32 * p.offset;
        s - s.floor()
    };
    let u = x / w - shift;
    let k0 = u.floor();
    let mut k = k0 as i32;
    let fu = u - k0; // position dans [0,1) relative au joint nominal k
    let jit = 0.8 * p.jitter.clamp(0.0, 1.0);
    let rh = row_hash(rf, p.seed);
    let joint = |kk: i32| -> f32 {
        if jit > 0.0 {
            jit * (u01(col_hash(fold(kk, p.per[0]), rh)) - 0.5)
        } else {
            0.0
        }
    };
    // Joints gauche/droit réels, relatifs à l'indice entier k0 (précision conservée loin de l'origine).
    // Un joint peut bouger de ±0.4 w : la brique réelle est k-1, k ou k+1.
    let mut left = joint(k);
    let mut right;
    if fu < left {
        right = left;
        k = k.wrapping_sub(1);
        left = joint(k) - 1.0;
    } else {
        right = 1.0 + joint(k.wrapping_add(1));
        if fu >= right {
            left = right;
            k = k.wrapping_add(1);
            right = 2.0 + joint(k.wrapping_add(1));
        }
    }
    let bw = (right - left).max(1e-6);
    let dl = fu - left;
    let dr = right - fu;
    let ly = v - r0;
    let ev = dl.min(dr) * w;
    let eh = ly.min(1.0 - ly) * h;
    let edge = ev.min(eh).max(0.0);
    let half = 0.5 * p.mortar;
    let mask = if p.bevel > 0.0 {
        smoothstep(half, half + p.bevel, edge)
    } else if edge >= half {
        1.0
    } else {
        0.0
    };
    let kf = fold(k, p.per[0]);
    Brk {
        mask,
        id: u01(hash_u32(col_hash(kf, rh) ^ 0x3C6E_F372)),
        edge,
        lx: (dl / bw).clamp(0.0, 1.0),
        ly: ly.clamp(0.0, 1.0),
        col: kf as f32,
        row: rf as f32,
    }
}

/// Bandes : 1 dans la bande, 0 ailleurs, sur fract(x) ; largeur `width` (0..1), transitions douces `soft`.
pub fn stripes(x: f32, width: f32, soft: f32) -> f32 {
    let f = x - x.floor();
    let half = 0.5 * width.clamp(0.0, 1.0);
    // Distance (périodique) au centre de la bande, placée sur [0, width).
    let d = (f - half).abs();
    let d = d.min(1.0 - d);
    if soft > 0.0 {
        1.0 - smoothstep(half - 0.5 * soft, half + 0.5 * soft, d)
    } else if d <= half {
        1.0
    } else {
        0.0
    }
}

/// Flou gaussien séparable in-place d'une image `res`x`res` à `ch` canaux entrelacés.
/// sigma en pixels. tile=true : bords repliés (wrap), sinon clamp. Approximation par 3 flous
/// boîte successifs (fenêtre glissante O(n)) acceptée. Paralléliser les lignes avec rayon.
pub fn blur(data: &mut [f32], res: usize, ch: usize, sigma: f32, tile: bool) {
    use rayon::prelude::*;
    if res == 0 || ch == 0 || sigma.is_nan() || sigma <= 0.0 {
        return;
    }
    let n = res * res * ch;
    assert!(data.len() >= n, "blur: tampon trop petit");
    let data = &mut data[..n];
    let radii = box_radii(sigma);
    if radii.iter().all(|&r| r == 0) {
        return;
    }
    let stride = res * ch;

    let rows = |buf: &mut [f32]| {
        buf.par_chunks_mut(stride)
            .for_each_init(Vec::new, |pad: &mut Vec<f32>, row| {
                for &r in &radii {
                    if r > 0 {
                        box_pass(row, pad, res, ch, r, tile);
                    }
                }
            });
    };

    // Lignes.
    rows(data);

    // Colonnes : transposition, flou des lignes, transposition inverse.
    let mut tmp = vec![0.0f32; n];
    transpose(data, &mut tmp, res, ch);
    rows(&mut tmp);
    transpose(&tmp, data, res, ch);
}

// ---------------------------------------------------------------------------
// Aides internes
// ---------------------------------------------------------------------------

/// Perlin signé : amplitude max sqrt(2)/2, multiplié par PERLIN_SCALE pour tenir dans ±0.5.
const PERLIN_SCALE: f32 = std::f32::consts::FRAC_1_SQRT_2;
/// Constante de renormalisation du fBm (mesurée : écart-type de sortie ~0.17).
const FBM_NORM: f32 = 0.80;
/// Statistiques mesurées des octaves « ridged » (voir tests::calib).
const RIDGE_M0: f32 = 0.5926;
const RIDGE_M1: f32 = 0.5164;
const RIDGE_VR: f32 = 1.0944;
const RIDGE_COV: f32 = 0.449;
const RIDGE_NORM: f32 = 0.71;
/// Décalage constant par octave : évite que toutes les octaves s'annulent aux mêmes noeuds.
const OCT_OFF_X: f32 = 0.754_877_7;
const OCT_OFF_Y: f32 = 0.569_840_3;

/// 16 gradients unitaires, décalés de 11.25° pour ne pas s'aligner sur les axes.
const GRAD: [[f32; 2]; 16] = [
    [0.9807853, 0.1950903],
    [0.8314696, 0.5555702],
    [0.5555702, 0.8314696],
    [0.1950903, 0.9807853],
    [-0.1950903, 0.9807853],
    [-0.5555702, 0.8314696],
    [-0.8314696, 0.5555702],
    [-0.9807853, 0.1950903],
    [-0.9807853, -0.1950903],
    [-0.8314696, -0.5555702],
    [-0.5555702, -0.8314696],
    [-0.1950903, -0.9807853],
    [0.1950903, -0.9807853],
    [0.5555702, -0.8314696],
    [0.8314696, -0.5555702],
    [0.9807853, -0.1950903],
];

/// Repli d'un indice de réseau (per <= 0 : pas de repli).
#[inline(always)]
fn fold(i: i32, per: i32) -> i32 {
    if per > 0 { i.rem_euclid(per) } else { i }
}

/// Partie « rangée » de h2, factorisée pour ne la calculer qu'une fois par rangée.
#[inline(always)]
fn row_hash(iy: i32, seed: u32) -> u32 {
    hash_u32((iy as u32) ^ seed.wrapping_mul(0x85EB_CA6B).wrapping_add(0xC2B2_AE35))
}

/// h2(ix, iy, seed) == col_hash(ix, row_hash(iy, seed)).
#[inline(always)]
fn col_hash(ix: i32, rh: u32) -> u32 {
    hash_u32((ix as u32).wrapping_mul(0x9E37_79B1) ^ rh)
}

#[inline(always)]
fn fade(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

#[inline(always)]
fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline(always)]
fn grad_dot(h: u32, dx: f32, dy: f32) -> f32 {
    let g = GRAD[(h >> 28) as usize];
    g[0] * dx + g[1] * dy
}

/// Perlin signé, dans [-sqrt(2)/2, sqrt(2)/2].
#[inline]
fn perlin_s(x: f32, y: f32, per: [i32; 2], seed: u32) -> f32 {
    let x0 = x.floor();
    let y0 = y.floor();
    let fx = x - x0;
    let fy = y - y0;
    let ix = x0 as i32;
    let iy = y0 as i32;
    let ix0 = fold(ix, per[0]);
    let ix1 = fold(ix.wrapping_add(1), per[0]);
    let r0 = row_hash(fold(iy, per[1]), seed);
    let r1 = row_hash(fold(iy.wrapping_add(1), per[1]), seed);
    let a = grad_dot(col_hash(ix0, r0), fx, fy);
    let b = grad_dot(col_hash(ix1, r0), fx - 1.0, fy);
    let c = grad_dot(col_hash(ix0, r1), fx, fy - 1.0);
    let d = grad_dot(col_hash(ix1, r1), fx - 1.0, fy - 1.0);
    let u = fade(fx);
    let v = fade(fy);
    let top = a + (b - a) * u;
    let bot = c + (d - c) * u;
    top + (bot - top) * v
}

/// Période et facteurs d'échelle d'une octave de fréquence `freq`.
#[inline(always)]
fn octave(per: [i32; 2], freq: f32) -> ([i32; 2], f32, f32) {
    #[inline(always)]
    fn axis(p: i32, freq: f32) -> (i32, f32) {
        if p > 0 {
            let q = ((p as f32 * freq).round() as i32).max(1);
            (q, q as f32 / p as f32)
        } else {
            (0, freq)
        }
    }
    let (px, sx) = axis(per[0], freq);
    let (py, sy) = axis(per[1], freq);
    ([px, py], sx, sy)
}

/// Rayons de 3 flous boîte approchant une gaussienne d'écart-type sigma.
fn box_radii(sigma: f32) -> [usize; 3] {
    let n = 3.0f32;
    let s2 = 12.0 * sigma * sigma;
    let wi = (s2 / n + 1.0).sqrt();
    let mut wl = wi.floor() as i64;
    if wl % 2 == 0 {
        wl -= 1;
    }
    let wl = wl.max(1);
    let wlf = wl as f32;
    let m = ((s2 - n * wlf * wlf - 4.0 * n * wlf - 3.0 * n) / (-4.0 * wlf - 4.0)).round() as i64;
    let mut out = [0usize; 3];
    for (i, o) in out.iter_mut().enumerate() {
        let size = if (i as i64) < m { wl } else { wl + 2 };
        *o = ((size - 1) / 2) as usize;
    }
    out
}

/// Un flou boîte de rayon r sur une ligne de n pixels à ch canaux (fenêtre glissante).
fn box_pass(row: &mut [f32], pad: &mut Vec<f32>, n: usize, ch: usize, r: usize, tile: bool) {
    let m = n + 2 * r;
    pad.clear();
    pad.resize(m * ch, 0.0);
    let ni = n as isize;
    for k in 0..m {
        let s = k as isize - r as isize;
        let s = if (0..ni).contains(&s) {
            s
        } else if tile {
            s.rem_euclid(ni)
        } else {
            s.clamp(0, ni - 1)
        } as usize;
        pad[k * ch..(k + 1) * ch].copy_from_slice(&row[s * ch..(s + 1) * ch]);
    }
    let win = 2 * r + 1;
    let inv = 1.0 / win as f64;
    for c in 0..ch {
        let mut sum = 0.0f64;
        for k in 0..win {
            sum += pad[k * ch + c] as f64;
        }
        row[c] = (sum * inv) as f32;
        for i in 1..n {
            sum += pad[(i + win - 1) * ch + c] as f64 - pad[(i - 1) * ch + c] as f64;
            row[i * ch + c] = (sum * inv) as f32;
        }
    }
}

/// dst(x, y) = src(y, x), pixel par pixel (ch flottants).
fn transpose(src: &[f32], dst: &mut [f32], res: usize, ch: usize) {
    use rayon::prelude::*;
    dst.par_chunks_mut(res * ch)
        .enumerate()
        .for_each(|(y, row)| {
            for x in 0..res {
                let s = (x * res + y) * ch;
                row[x * ch..(x + 1) * ch].copy_from_slice(&src[s..s + ch]);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    const PER: [i32; 2] = [4, 3];
    const PTS: [(f32, f32); 8] = [
        (0.13, 0.27),
        (1.71, 2.33),
        (3.92, 0.05),
        (2.5, 1.5),
        (-0.37, -1.21),
        (0.01, 2.99),
        (3.33, 1.77),
        (-5.61, 7.42),
    ];

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    fn stats(mut f: impl FnMut(f32, f32) -> f32) -> (f32, f32, f32, f32) {
        let (mut s, mut s2, mut lo, mut hi) = (0.0f64, 0.0f64, f32::MAX, f32::MIN);
        let n = 400;
        for j in 0..n {
            for i in 0..n {
                let v = f(i as f32 * 0.1731 + 0.011, j as f32 * 0.1913 + 0.007);
                s += v as f64;
                s2 += (v as f64) * (v as f64);
                lo = lo.min(v);
                hi = hi.max(v);
            }
        }
        let c = (n * n) as f64;
        let m = s / c;
        (m as f32, ((s2 / c - m * m).max(0.0)).sqrt() as f32, lo, hi)
    }

    #[test]
    fn hash_basics() {
        assert_eq!(h2(3, -7, 9), col_hash(3, row_hash(-7, 9)));
        assert_ne!(h2(1, 2, 0), h2(2, 1, 0));
        assert_ne!(h2(1, 2, 0), h2(1, 2, 1));
        assert!(u01(u32::MAX) < 1.0);
        assert_eq!(u01(0), 0.0);
    }

    #[test]
    fn periodic_noises() {
        for seed in [0u32, 7, 12345] {
            for &(x, y) in &PTS {
                for (dx, dy) in [(4.0f32, 0.0f32), (0.0, 3.0), (-4.0, 3.0), (8.0, -6.0)] {
                    let (x2, y2) = (x + dx, y + dy);
                    assert!(
                        close(value(x, y, PER, seed), value(x2, y2, PER, seed)),
                        "value"
                    );
                    assert!(
                        close(perlin(x, y, PER, seed), perlin(x2, y2, PER, seed)),
                        "perlin"
                    );
                    for (g, l) in [(0.5f32, 2.0f32), (0.6, 2.17), (0.5, 3.0)] {
                        assert!(
                            close(
                                fbm(x, y, PER, seed, 6, g, l),
                                fbm(x2, y2, PER, seed, 6, g, l)
                            ),
                            "fbm {x} {y} {g} {l}"
                        );
                        assert!(
                            close(
                                ridged(x, y, PER, seed, 6, g, l),
                                ridged(x2, y2, PER, seed, 6, g, l)
                            ),
                            "ridged {x} {y} {g} {l}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn periodic_one_axis_only() {
        let per = [4, 0];
        assert!(close(perlin(0.3, 0.7, per, 1), perlin(4.3, 0.7, per, 1)));
        assert!(!close(perlin(0.3, 0.7, per, 1), perlin(0.3, 3.7, per, 1)));
        assert!(!close(
            perlin(0.3, 0.7, [0, 0], 1),
            perlin(4.3, 0.7, [0, 0], 1)
        ));
    }

    #[test]
    fn periodic_voronoi() {
        for seed in [0u32, 3, 99] {
            for jit in [0.0f32, 0.5, 1.0] {
                for &(x, y) in &PTS {
                    for (dx, dy) in [(4.0f32, 0.0f32), (0.0, 3.0), (-4.0, -3.0)] {
                        let a = voronoi(x, y, PER, seed, jit);
                        let b = voronoi(x + dx, y + dy, PER, seed, jit);
                        assert!(close(a.f1, b.f1), "f1");
                        assert!(close(a.f2, b.f2), "f2");
                        assert!(close(a.edge, b.edge), "edge");
                        if a.edge > 1e-3 {
                            assert_eq!(a.id, b.id, "id");
                            assert!(close(a.cx + dx, b.cx) && close(a.cy + dy, b.cy), "centre");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn voronoi_sanity() {
        let mut ids = std::collections::HashSet::new();
        for j in 0..200 {
            for i in 0..200 {
                let (x, y) = (i as f32 * 0.0537 - 3.0, j as f32 * 0.0611 - 2.0);
                let v = voronoi(x, y, [0, 0], 5, 1.0);
                assert!(v.f1 >= 0.0 && v.f1 <= v.f2 + 1e-6);
                assert!(v.edge >= 0.0 && v.edge <= v.f1.max(v.f2) + 1e-4);
                assert!((0.0..1.0).contains(&v.id));
                // le centre est bien à la distance f1
                let d = ((v.cx - x).powi(2) + (v.cy - y).powi(2)).sqrt();
                assert!((d - v.f1).abs() < 1e-3);
                // la distance au bord est bornée par la demi-différence f2 - f1 ... et l'inverse
                assert!(
                    v.edge <= 0.5 * (v.f2 * v.f2 - v.f1 * v.f1) / (v.f2 - v.f1).max(1e-6) + 1e-3
                );
                ids.insert(v.id.to_bits());
            }
        }
        assert!(ids.len() > 50);
        // grille régulière : jitter 0, centre de cellule
        let v = voronoi(2.5, 7.5, [0, 0], 1, 0.0);
        assert!(v.f1 < 1e-6 && close(v.f2, 1.0) && close(v.edge, 0.5));
        // période 1 : ne doit pas dégénérer
        let v = voronoi(0.3, 0.6, [1, 1], 1, 1.0);
        assert!(v.edge.is_finite() && v.edge <= 0.5 + 1e-4 && v.f2 >= v.f1);
    }

    fn brk(per: [i32; 2], jitter: f32, bevel: f32) -> BrkP {
        BrkP {
            w: 0.5,
            h: 0.25,
            mortar: 0.03,
            offset: 0.5,
            jitter,
            bevel,
            per,
            seed: 11,
        }
    }

    #[test]
    fn periodic_bricks() {
        for jitter in [0.0f32, 0.6, 1.0] {
            for offset in [0.5f32, 0.3, 0.0] {
                let mut p = brk(PER, jitter, 0.02);
                p.offset = offset;
                let (px, py) = (PER[0] as f32 * p.w, PER[1] as f32 * p.h);
                for j in 0..40 {
                    for i in 0..40 {
                        let (x, y) = (i as f32 * 0.0537 - 0.4, j as f32 * 0.0211 - 0.3);
                        let a = bricks(x, y, &p);
                        for (dx, dy) in [(px, 0.0f32), (0.0, py), (-px, 2.0 * py)] {
                            let b = bricks(x + dx, y + dy, &p);
                            if a.edge < 1e-3 {
                                continue; // sur un joint : l'identité de la brique peut basculer
                            }
                            assert_eq!(a.id, b.id, "id {x} {y} {jitter} {offset}");
                            assert!(close(a.mask, b.mask), "mask");
                            assert!(close(a.edge, b.edge), "edge");
                            assert!(close(a.lx, b.lx) && close(a.ly, b.ly), "local");
                            assert!(a.col == b.col && a.row == b.row);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn bricks_shape() {
        // sans jitter : brique [0, w) x [0, h) sur la rangée 0
        let p = brk([0, 0], 0.0, 0.0);
        let b = bricks(0.25, 0.125, &p);
        assert!(close(b.lx, 0.5) && close(b.ly, 0.5) && close(b.edge, 0.125) && b.mask == 1.0);
        assert_eq!((b.col, b.row), (0.0, 0.0));
        assert_eq!(bricks(0.005, 0.125, &p).mask, 0.0);
        assert_eq!(bricks(0.25, 0.245, &p).mask, 0.0);
        // rangée 1 décalée d'une demi-brique : joint vertical en x = 0.25
        assert_eq!(bricks(0.2501, 0.375, &p).mask, 0.0);
        assert_eq!(bricks(0.0, 0.375, &p).mask, 1.0);
        // avec jitter : largeur de brique >= 0.2 w, valeurs bornées, ids variés
        let p = brk([0, 0], 1.0, 0.05);
        let mut ids = std::collections::HashSet::new();
        for j in 0..150 {
            for i in 0..150 {
                let b = bricks(i as f32 * 0.0331 - 2.0, j as f32 * 0.0177 - 1.0, &p);
                assert!((0.0..=1.0).contains(&b.mask) && (0.0..1.0).contains(&b.id));
                assert!((0.0..=1.0).contains(&b.lx) && (0.0..=1.0).contains(&b.ly));
                assert!(b.edge >= 0.0 && b.edge <= 0.125 + 1e-5);
                ids.insert(b.id.to_bits());
            }
        }
        assert!(ids.len() > 30);
        // comparaison à une recherche exhaustive des joints (rangée 0, pas de décalage)
        let p = BrkP {
            w: 1.0,
            h: 100.0,
            mortar: 0.0,
            offset: 0.0,
            jitter: 1.0,
            bevel: 0.0,
            per: [0, 0],
            seed: 5,
        };
        let jpos = |k: i32| k as f32 + 0.8 * (u01(h2(k, 0, 5)) - 0.5);
        let mut zero = 0;
        for i in 0..4000 {
            let x = i as f32 * 0.00731 - 9.0;
            let b = bricks(x, 50.0, &p);
            let k0 = x.floor() as i32;
            let mut best = f32::MAX;
            for k in k0 - 2..=k0 + 3 {
                best = best.min((x - jpos(k)).abs());
            }
            assert!(
                (b.edge - best).abs() < 1e-4,
                "edge {x}: {} vs {best}",
                b.edge
            );
            assert!(
                jpos(b.col as i32) <= x + 1e-4 && x <= jpos(b.col as i32 + 1) + 1e-4,
                "col {x}"
            );
            if b.edge == 0.0 {
                zero += 1;
            }
        }
        assert!(zero < 5);
    }

    #[test]
    fn ranges() {
        for seed in 0..3u32 {
            let (m, sd, lo, hi) = stats(|x, y| value(x, y, [0, 0], seed));
            assert!(
                lo >= 0.0 && hi <= 1.0 && (m - 0.5).abs() < 0.03 && sd > 0.1,
                "value {m} {sd}"
            );
            let (m, sd, lo, hi) = stats(|x, y| perlin(x, y, [0, 0], seed));
            assert!(
                lo >= 0.0 && hi <= 1.0 && (m - 0.5).abs() < 0.02,
                "perlin {m}"
            );
            assert!((0.13..0.22).contains(&sd), "perlin sd {sd}");
            assert!(lo < 0.15 && hi > 0.85, "perlin étendue {lo} {hi}");
            for oct in [0u32, 1, 3, 8] {
                let (_, _, lo, hi) = stats(|x, y| fbm(x, y, [0, 0], seed, oct, 0.5, 2.0));
                assert!(lo >= 0.0 && hi <= 1.0);
                let (_, _, lo, hi) = stats(|x, y| ridged(x, y, [0, 0], seed, oct, 0.5, 2.0));
                assert!(lo >= 0.0 && hi <= 1.0);
            }
        }
        // noeuds du réseau : perlin vaut exactement 0.5
        assert_eq!(perlin(3.0, -2.0, [0, 0], 4), 0.5);
        for s in [0.0f32, 0.1, 0.35, 0.5, 0.99] {
            for w in [0.0f32, 0.3, 1.0] {
                for soft in [0.0f32, 0.1] {
                    let v = stripes(s, w, soft);
                    assert!((0.0..=1.0).contains(&v));
                    assert!(close(v, stripes(s + 3.0, w, soft)));
                }
            }
        }
        assert_eq!(stripes(0.1, 0.3, 0.0), 1.0);
        assert_eq!(stripes(0.5, 0.3, 0.0), 0.0);
    }

    #[test]
    fn fbm_std() {
        for (gain, lac) in [(0.5f32, 2.0f32), (0.65, 2.0), (0.4, 2.5)] {
            for oct in [1u32, 2, 4, 6, 8] {
                let (m, sd, _, _) = stats(|x, y| fbm(x, y, [0, 0], 42, oct, gain, lac));
                println!("fbm oct={oct} gain={gain} lac={lac}: mean={m:.4} std={sd:.4}");
                assert!((m - 0.5).abs() < 0.03, "fbm mean {m}");
                assert!((0.13..0.22).contains(&sd), "fbm std {sd} (oct {oct})");
                let (m, sd, _, _) = stats(|x, y| ridged(x, y, [0, 0], 42, oct, gain, lac));
                println!("ridged oct={oct} gain={gain} lac={lac}: mean={m:.4} std={sd:.4}");
                assert!((m - 0.5).abs() < 0.06, "ridged mean {m}");
                assert!((0.12..0.23).contains(&sd), "ridged std {sd} (oct {oct})");
            }
        }
        // périodique : mêmes statistiques
        let (_, sd, _, _) = stats(|x, y| fbm(x, y, [16, 16], 3, 5, 0.5, 2.0));
        assert!((0.13..0.22).contains(&sd), "fbm périodique std {sd}");
    }

    /// Mesures servant à choisir les constantes (cargo test calib -- --nocapture).
    #[test]
    fn calib() {
        let (m, sd, lo, hi) = stats(|x, y| perlin_s(x, y, [0, 0], 1));
        println!("perlin_s: mean={m:.4} std={sd:.4} min={lo:.4} max={hi:.4}");
        let rn = |x: f32, y: f32, s: u32| {
            let n = 1.0 - (perlin_s(x, y, [0, 0], s) * std::f32::consts::SQRT_2).abs();
            n * n
        };
        let (m0, s0, _, _) = stats(|x, y| rn(x, y, 1));
        let (m1, s1, _, _) =
            stats(|x, y| rn(x * 2.0 + 0.75, y * 2.0 + 0.57, 2) * (rn(x, y, 1) * 2.0).min(1.0));
        println!(
            "ridge: M0={m0:.4} S0={s0:.4} M1={m1:.4} S1={s1:.4} VR={:.4}",
            (s1 / s0) * (s1 / s0)
        );
    }

    #[test]
    fn gauss_moments() {
        let (mut s, mut s2) = (0.0f64, 0.0f64);
        let n = 300u32;
        for y in 0..n {
            for x in 0..n {
                let g = gauss(x, y, 77) as f64;
                assert!(g.is_finite());
                s += g;
                s2 += g * g;
            }
        }
        let c = (n * n) as f64;
        let m = s / c;
        let sd = (s2 / c - m * m).sqrt();
        assert!(m.abs() < 0.02 && (sd - 1.0).abs() < 0.02, "gauss {m} {sd}");
        assert_ne!(gauss(1, 2, 3), gauss(2, 1, 3));
        assert_ne!(gauss(1, 2, 3), gauss(1, 2, 4));
    }

    fn mean(d: &[f32]) -> f64 {
        d.iter().map(|&v| v as f64).sum::<f64>() / d.len() as f64
    }

    #[test]
    fn blur_mean_and_wrap() {
        let (res, ch) = (64usize, 3usize);
        let mut img = vec![0.0f32; res * res * ch];
        for (i, v) in img.iter_mut().enumerate() {
            *v = u01(hash_u32(i as u32));
        }
        let m0: Vec<f64> = (0..ch)
            .map(|c| mean(&img.iter().skip(c).step_by(ch).copied().collect::<Vec<_>>()))
            .collect();
        let mut b = img.clone();
        blur(&mut b, res, ch, 2.5, true);
        for (c, &m0c) in m0.iter().enumerate() {
            let m = mean(&b.iter().skip(c).step_by(ch).copied().collect::<Vec<_>>());
            assert!((m - m0c).abs() < 1e-4, "moyenne canal {c}: {m} vs {}", m0c);
        }
        let var = |d: &[f32]| {
            let m = mean(d);
            d.iter().map(|&v| (v as f64 - m).powi(2)).sum::<f64>() / d.len() as f64
        };
        assert!(var(&b) < 0.1 * var(&img));

        // impulsion dans le coin : avec wrap elle déborde symétriquement de l'autre côté
        let res = 32usize;
        let at = |d: &[f32], x: usize, y: usize| d[y * res + x];
        let mut imp = vec![0.0f32; res * res];
        imp[0] = 1.0;
        let mut t = imp.clone();
        blur(&mut t, res, 1, 2.0, true);
        assert!((t.iter().sum::<f32>() - 1.0).abs() < 1e-4);
        assert!(
            at(&t, res - 1, 0) > 1e-3
                && at(&t, 0, res - 1) > 1e-3
                && at(&t, res - 1, res - 1) > 1e-4
        );
        assert!(close(at(&t, res - 1, 0), at(&t, 1, 0)) && close(at(&t, 0, res - 1), at(&t, 0, 1)));
        assert!(
            close(at(&t, 2, 0), at(&t, 0, 2)),
            "isotropie lignes/colonnes"
        );
        // forme gaussienne : écart-type mesuré ~ sigma
        let mut v2 = 0.0f64;
        for y in 0..res {
            for x in 0..res {
                let dx = if x > res / 2 {
                    x as f64 - res as f64
                } else {
                    x as f64
                };
                v2 += dx * dx * at(&t, x, y) as f64;
            }
        }
        assert!((v2.sqrt() - 2.0).abs() < 0.25, "sigma mesuré {}", v2.sqrt());

        // clamp : rien ne traverse, une image constante reste constante
        let mut c = imp.clone();
        blur(&mut c, res, 1, 2.0, false);
        assert_eq!(at(&c, res - 1, 0), 0.0);
        assert_eq!(at(&c, 0, res - 1), 0.0);
        assert!(at(&c, 0, 0) > at(&t, 0, 0));
        let mut k = vec![0.37f32; res * res * 2];
        blur(&mut k, res, 2, 5.0, false);
        assert!(k.iter().all(|&v| (v - 0.37).abs() < 1e-5));

        // rayon plus grand que l'image, sigma nul : pas de panique
        let mut big = img.clone();
        blur(&mut big, 64, 3, 200.0, true);
        assert!((mean(&big) - mean(&img)).abs() < 1e-4);
        let mut z = img.clone();
        blur(&mut z, 64, 3, 0.0, true);
        assert_eq!(z, img);
    }
}
