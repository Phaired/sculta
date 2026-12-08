//! Fur base colour as a 256-colour PNG (palette + per-entry alpha).
//!
//! The alpha of a shelled material is a hair height read by `n` alpha-tested layers (cutoffs
//! (i - 0.5)/n). Snapping it to the centre of its layer step, i/n, keeps every texel in the
//! same layers, so it can be quantised without changing which hairs exist. Each step then
//! gets its own colours (k-means in RGB), in proportion to its texels and their spread.
use rayon::prelude::*;

/// Alpha byte -> layer step 0..=n (how many of the n layers keep the texel).
fn step(a: u8, n: u32) -> usize {
    let a = a as f32 / 255.0;
    (1..=n)
        .filter(|&i| a >= ((i as f32 - 0.5) / n as f32).max(0.02))
        .count()
}

/// k-means of `pts` into `k` colours: deterministic (quantile start, fixed passes).
fn kmeans(pts: &[[u8; 3]], k: usize) -> Vec<[f32; 3]> {
    const SAMPLE: usize = 20_000;
    let stride = pts.len().div_ceil(SAMPLE).max(1);
    let mut s: Vec<[f32; 3]> = pts
        .iter()
        .step_by(stride)
        .map(|p| p.map(f32::from))
        .collect();
    s.sort_by(|a, b| (a[0] + a[1] + a[2]).total_cmp(&(b[0] + b[1] + b[2])));
    let mut c: Vec<[f32; 3]> = (0..k).map(|j| s[(2 * j + 1) * s.len() / (2 * k)]).collect();
    let mut lab = vec![0usize; s.len()];
    for _ in 0..12 {
        for (p, l) in s.iter().zip(lab.iter_mut()) {
            *l = nearest(&c, *p);
        }
        let mut sum = vec![[0f64; 4]; k];
        for (p, &l) in s.iter().zip(&lab) {
            for i in 0..3 {
                sum[l][i] += p[i] as f64;
            }
            sum[l][3] += 1.0;
        }
        for (cj, sj) in c.iter_mut().zip(&sum) {
            if sj[3] > 0.0 {
                *cj = [0, 1, 2].map(|i| (sj[i] / sj[3]) as f32);
            }
        }
    }
    c
}

fn nearest(c: &[[f32; 3]], p: [f32; 3]) -> usize {
    let mut best = (f32::MAX, 0);
    for (j, q) in c.iter().enumerate() {
        let d = (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2);
        if d < best.0 {
            best = (d, j);
        }
    }
    best.1
}

/// Indexed PNG of `rgb` + `alpha` for a material with `n` shell layers, or None when there
/// is nothing to gain (fewer texels than palette entries).
pub(super) fn shell_png(
    w: u32,
    h: u32,
    rgb: &[u8],
    alpha: &[u8],
    n: u32,
) -> Result<Option<Vec<u8>>, String> {
    let n = n.clamp(1, 64);
    let steps: Vec<usize> = alpha.iter().map(|&a| step(a, n)).collect();
    let px: Vec<[u8; 3]> = rgb.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect();
    let mut by: Vec<Vec<[u8; 3]>> = vec![vec![]; n as usize + 1];
    for (p, &l) in px.iter().zip(&steps) {
        by[l].push(*p);
    }
    let used: Vec<usize> = (0..by.len()).filter(|&l| !by[l].is_empty()).collect();
    if px.len() <= 256 || used.len() > 256 {
        return Ok(None);
    }
    // colours per step: weight = sqrt(texels) * spread, at least three per used step (a sparse
    // step still mixes dark and pale hair) when the palette allows
    let weight: Vec<f64> = by
        .iter()
        .map(|v| {
            if v.is_empty() {
                return 0.0;
            }
            let m = v.len() as f64;
            let spread: f64 = (0..3)
                .map(|i| {
                    let mean = v.iter().map(|p| p[i] as f64).sum::<f64>() / m;
                    (v.iter().map(|p| (p[i] as f64 - mean).powi(2)).sum::<f64>() / m).sqrt()
                })
                .sum();
            m.sqrt() * (spread + 1.0)
        })
        .collect();
    let mut k = vec![0usize; by.len()];
    let floor = if used.len() * 3 <= 256 { 3 } else { 1 };
    for &l in &used {
        k[l] = floor.min(by[l].len());
    }
    for _ in k.iter().sum::<usize>()..256 {
        // the next colour goes to the step that needs it most (and has distinct texels left)
        let best = used
            .iter()
            .copied()
            .filter(|&l| k[l] < by[l].len())
            .max_by(|&a, &b| {
                (weight[a] / k[a] as f64)
                    .total_cmp(&(weight[b] / k[b] as f64))
                    .then(b.cmp(&a))
            });
        match best {
            Some(l) => k[l] += 1,
            None => break,
        }
    }
    let pals: Vec<Vec<[f32; 3]>> = (0..by.len())
        .into_par_iter()
        .map(|l| {
            if k[l] > 0 {
                kmeans(&by[l], k[l])
            } else {
                vec![]
            }
        })
        .collect();
    let mut first = vec![0usize; by.len()];
    let mut plte = Vec::with_capacity(768);
    let mut trns = Vec::with_capacity(256);
    // each step's alpha: the middle byte of those in that step (a byte that is, so the cutoff
    // floor at many layers cannot push it into another step)
    let in_step = |l: usize| (0..=255u8).filter(move |&b| step(b, n) == l);
    for l in 0..by.len() {
        first[l] = trns.len();
        let bytes: Vec<u8> = in_step(l).collect();
        let a = bytes.get(bytes.len() / 2).copied().unwrap_or(0);
        for c in &pals[l] {
            plte.extend(c.map(|v| v.round().clamp(0.0, 255.0) as u8));
            trns.push(a);
        }
    }
    let idx: Vec<u8> = px
        .par_iter()
        .zip(steps.par_iter())
        .map(|(p, &l)| (first[l] + nearest(&pals[l], p.map(f32::from))) as u8)
        .collect();
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, w, h);
        e.set_color(png::ColorType::Indexed);
        e.set_depth(png::BitDepth::Eight);
        e.set_palette(plte);
        e.set_trns(trns);
        let mut wr = e.write_header().map_err(|e| e.to_string())?;
        wr.write_image_data(&idx).map_err(|e| e.to_string())?;
        wr.finish().map_err(|e| e.to_string())?;
    }
    Ok(Some(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_palette_keeps_every_texel_in_its_layers() {
        for n in 1..=64 {
            keeps_layers(n);
        }
    }

    fn keeps_layers(n: u32) {
        let (w, h) = (64u32, 64u32);
        let mut rgb = vec![];
        let mut alpha = vec![];
        for i in 0..w * h {
            let (x, y) = (i % w, i / w);
            rgb.extend([(x * 4) as u8, (y * 4) as u8, ((x ^ y) * 3) as u8]);
            alpha.push(((x + y) * 2) as u8);
        }
        let png = shell_png(w, h, &rgb, &alpha, n).unwrap().unwrap();
        let mut d = png::Decoder::new(std::io::Cursor::new(&png));
        d.set_transformations(png::Transformations::EXPAND);
        let mut r = d.read_info().unwrap();
        let mut buf = vec![0; r.output_buffer_size().unwrap()];
        r.next_frame(&mut buf).unwrap();
        assert_eq!(buf.len(), (w * h * 4) as usize);
        let mut err = 0u32;
        for (i, p) in buf.chunks_exact(4).enumerate() {
            assert_eq!(
                step(p[3], n),
                step(alpha[i], n),
                "n={n}: texel {i} changed layers"
            );
            err += (0..3)
                .map(|c| (p[c] as i32 - rgb[i * 3 + c] as i32).unsigned_abs())
                .sum::<u32>();
        }
        // a full-RGB gradient split over up to 65 steps: only the mean error is bounded
        let mean = err as f32 / (w * h * 3) as f32;
        assert!(mean < 12.0, "n={n}: mean colour error {mean}");
        // deterministic
        assert_eq!(png, shell_png(w, h, &rgb, &alpha, n).unwrap().unwrap());
    }
}
