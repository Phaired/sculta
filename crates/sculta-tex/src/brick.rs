//! Registry of the pattern builtins ("bricks"): each takes a coordinate, constant named
//! parameters and a seed, and returns a record whose fields are read with `.name`.
//!
//! Adding a pattern = one [`Brick`] entry in [`BRICKS`]: the compiler, the field access,
//! the evaluator, the error messages and the function lists all read this table.

use crate::eval::{Coord, Lin};
use crate::natural::{self, WeaveP, WoodP};
use crate::noise::{self, BrkP};

/// A constant named parameter: default, clamp range, rounded to an integer or not.
#[derive(Clone, Copy, Debug)]
pub struct Param {
    pub name: &'static str,
    /// 1 scalar, 2 vec2 (named only; a float sets both components).
    pub w: u8,
    pub def: f32,
    pub lo: f32,
    pub hi: f32,
    pub int: bool,
}

const fn p(name: &'static str, def: f32) -> Param {
    Param {
        name,
        w: 1,
        def,
        lo: f32::NEG_INFINITY,
        hi: f32::INFINITY,
        int: false,
    }
}
const fn r(name: &'static str, def: f32, lo: f32, hi: f32) -> Param {
    Param {
        name,
        w: 1,
        def,
        lo,
        hi,
        int: false,
    }
}
const fn i(name: &'static str, def: f32, lo: f32, hi: f32) -> Param {
    Param {
        name,
        w: 1,
        def,
        lo,
        hi,
        int: true,
    }
}

const fn v2(name: &'static str, def: f32, lo: f32, hi: f32) -> Param {
    Param {
        name,
        w: 2,
        def,
        lo,
        hi,
        int: false,
    }
}

impl Param {
    /// Value as the pattern sees it.
    pub fn apply(&self, v: f32) -> f32 {
        let v = if self.int { v.round() } else { v };
        v.clamp(self.lo, self.hi)
    }
}

/// Compile-time adjustment of a call (after the coordinate is built, before the seed).
pub struct Prep<'a> {
    /// Parameter values (already clamped), in [`Brick::params`] order.
    pub k: &'a mut [f32],
    pub c: &'a mut Coord,
    /// Scale of the coordinate relative to uv.
    pub l: &'a Lin,
    /// Linear info of the record (`.local` reads row 2); zero by default.
    pub out: Lin,
    pub tile: bool,
}

/// Point where a pattern is evaluated.
pub struct At<'a> {
    pub x: f32,
    pub y: f32,
    pub c: &'a Coord,
    pub seed: u32,
}

/// Compile-time hook of a pattern (error message on failure).
pub type PrepFn = fn(&mut Prep) -> Result<(), String>;

/// Field value known at compile time from the parameters (None: computed per pixel).
pub type FoldFn = fn(&str, &[f32]) -> Option<[f32; 3]>;

/// A pattern builtin.
pub struct Brick {
    pub name: &'static str,
    /// Named constant parameters (a trailing `seed` is implicit).
    pub params: &'static [Param],
    /// Record fields: (name, first lane, width).
    pub fields: &'static [(&'static str, u8, u8)],
    /// Coordinate: vec2 only (else float or vec2).
    pub vec2: bool,
    /// Reserved name (a `def` cannot replace it) or overridable like the shapes.
    pub reserved: bool,
    /// Takes a `seed` (last parameter) and draws its own seed.
    pub seeded: bool,
    /// Fields that are distances in units of p (their scale lets fill()/stroke() anti-alias).
    pub dist: &'static [&'static str],
    /// The coordinate is fitted to whole periods with `tile` (else used as is: a function of
    /// its value, like `irregular`).
    pub periodic: bool,
    pub prep: Option<PrepFn>,
    /// Value of a field known at compile time from the parameters (after `prep`), if any.
    pub fold: Option<FoldFn>,
    pub eval: fn(&At, &[f32], &mut [f32]),
}

impl Brick {
    /// A single float field: the call is that float (no `.field` needed).
    pub fn scalar(&self) -> bool {
        self.fields.len() == 1 && self.fields[0].2 == 1
    }

    /// Lanes used by the record.
    pub fn width(&self) -> u8 {
        self.fields.iter().map(|f| f.1 + f.2).max().unwrap_or(1)
    }
}

/// All pattern builtins. Index = `Ty::Rec` / `N::Brick` id.
pub const BRICKS: &[Brick] = &[
    Brick {
        name: "voronoi",
        params: &[r("jitter", 1.0, 0.0, 1.0)],
        fields: &[
            ("f1", 0, 1),
            ("f2", 1, 1),
            ("edge", 2, 1),
            ("id", 3, 1),
            ("cell", 4, 2),
        ],
        vec2: false,
        reserved: true,
        periodic: true,
        seeded: true,
        dist: &[],
        prep: None,
        fold: None,
        eval: |a, k, o| {
            let v = noise::voronoi(a.x, a.y, a.c.per, a.seed, k[0]);
            o[..6].copy_from_slice(&[v.f1, v.f2, v.edge, v.id, v.cx / a.c.sc[0], v.cy / a.c.sc[1]]);
        },
    },
    Brick {
        name: "bricks",
        params: BOND,
        fields: BOND_FIELDS,
        vec2: true,
        reserved: true,
        periodic: true,
        seeded: true,
        dist: &[],
        prep: Some(bond_prep),
        fold: None,
        eval: bond,
    },
    Brick {
        name: "tiles",
        params: TILES,
        fields: BOND_FIELDS,
        vec2: true,
        reserved: true,
        periodic: true,
        seeded: true,
        dist: &[],
        prep: Some(bond_prep),
        fold: None,
        eval: bond,
    },
    Brick {
        name: "wood",
        params: &[
            r("rings", 12.0, 0.1, 4096.0),
            i("cut", 0.0, 0.0, 2.0),
            r("depth", 0.6, 0.0, 1e3),
            r("taper", 0.3, -64.0, 64.0),
            r("irr", 0.5, 0.0, 16.0),
            r("pores", 0.0, 0.0, 1e4),
            r("rays", 0.0, 0.0, 1e4),
            r("knots", 0.0, 0.0, 1.0),
            r("early", 0.25, 0.0, 1.0),
            r("diffuse", 0.0, 0.0, 1.0),
        ],
        fields: &[
            ("t", 0, 1),
            ("ring", 1, 1),
            ("pore", 2, 1),
            ("ray", 3, 1),
            ("board", 4, 1),
            ("edge", 5, 1),
            ("knot", 6, 1),
        ],
        vec2: true,
        reserved: false,
        periodic: true,
        seeded: true,
        dist: &[],
        prep: None,
        fold: None,
        eval: |a, k, o| {
            let wp = WoodP {
                rings: k[0],
                cut: k[1] as u8,
                depth: k[2],
                taper: k[3],
                irr: k[4],
                pores: k[5],
                rays: k[6],
                knots: k[7],
                early: k[8],
                diffuse: k[9],
            };
            let w = natural::wood(a.x, a.y, a.c.per, a.seed, &wp);
            o[..7].copy_from_slice(&[w.t, w.ring, w.pore, w.ray, w.board, w.edge, w.knot]);
        },
    },
    Brick {
        name: "weave",
        params: &[
            i("pat", 0.0, 0.0, 2.0),
            i("a", 2.0, 1.0, 64.0),
            i("b", 1.0, 1.0, 64.0),
            r("w", 0.9, 0.05, 1.0),
            r("irr", 0.3, 0.0, 16.0),
        ],
        fields: &[
            ("h", 0, 1),
            ("warp", 1, 1),
            ("id", 2, 1),
            ("fiber", 3, 1),
            ("gap", 4, 1),
        ],
        vec2: true,
        reserved: false,
        periodic: true,
        seeded: true,
        dist: &[],
        prep: Some(|x| {
            if x.k[0] == 2.0 {
                x.k[1] = x.k[1].max(3.0); // satin needs at least 3 ends
                let (a, b) = (x.k[1] as u32, x.k[2] as u32);
                if gcd(a, b) != 1 {
                    return Err(format!(
                        "weave: satin needs a step b coprime with a (a={a}, b={b}), else rows lose their warp float"
                    ));
                }
            }
            if x.tile {
                let rep = natural::weave_repeat(&weave_p(x.k));
                if x.c.per.iter().any(|&q| q > 0 && q % rep != 0) {
                    return Err(format!(
                        "weave: with `tile`, the yarn count per image ({:?}) must be a multiple of the pattern repeat {rep}",
                        x.c.per
                    ));
                }
            }
            Ok(())
        }),
        fold: None,
        eval: |a, k, o| {
            let w = natural::weave(a.x, a.y, a.c.per, a.seed, &weave_p(k));
            o[..5].copy_from_slice(&[w.h, w.warp, w.id, w.fiber, w.gap]);
        },
    },
    Brick {
        name: "irregular",
        params: &[r("amount", 0.5, 0.0, 16.0)],
        fields: &[("t", 0, 1)],
        vec2: false,
        reserved: false,
        periodic: false,
        seeded: true,
        dist: &[],
        prep: None,
        fold: None,
        eval: |a, k, o| o[0] = noise::irregular(a.x, k[0], a.seed),
    },
    Brick {
        name: "scatter",
        params: &[r("density", 0.3, 0.0, 1.0), r("size", 0.3, 0.01, 0.5)],
        fields: &[("mask", 0, 1), ("d", 1, 1), ("id", 2, 1), ("center", 3, 2)],
        vec2: true,
        reserved: false,
        periodic: true,
        seeded: true,
        dist: &[],
        prep: None,
        fold: None,
        eval: |a, k, o| {
            let s = noise::scatter(a.x, a.y, a.c.per, a.seed, k[0], k[1]);
            let m = 1.0 - ((s.d - 0.85) / 0.15).clamp(0.0, 1.0);
            o[..5].copy_from_slice(&[
                m * m * (3.0 - 2.0 * m),
                s.d,
                s.id,
                s.cx / a.c.sc[0],
                s.cy / a.c.sc[1],
            ]);
        },
    },
    Brick {
        name: "cells",
        params: &[],
        fields: &[
            ("id", 0, 1),
            ("local", 1, 2),
            ("cell", 3, 2),
            ("edge", 5, 1),
        ],
        vec2: false,
        reserved: false,
        periodic: true,
        seeded: true,
        dist: &[],
        prep: Some(|x| {
            // `.local` runs 0..1 per cell: its scale relative to uv
            x.out[2] = [
                x.l[0][0].hypot(x.l[0][1]) * x.c.sc[0],
                x.l[1][0].hypot(x.l[1][1]) * x.c.sc[1],
            ];
            Ok(())
        }),
        fold: None,
        // unit cells (a float coordinate: 1D cells); .cell wraps with the tile period
        eval: |a, _, o| {
            let (i, j) = (a.x.floor(), a.y.floor());
            let (fx, fy) = (a.x - i, a.y - j);
            let w = |v: f32, p: i32| if p > 0 { v.rem_euclid(p as f32) } else { v };
            let (ci, cj) = (w(i, a.c.per[0]), w(j, a.c.per[1]));
            let id = noise::u01(noise::h2(ci as i32, cj as i32, a.seed ^ 0xCE11));
            let edge = if a.c.pw == 1 {
                fx.min(1.0 - fx) / a.c.sc[0]
            } else {
                (fx.min(1.0 - fx) / a.c.sc[0]).min(fy.min(1.0 - fy) / a.c.sc[1])
            };
            o[..6].copy_from_slice(&[id, fx, fy, ci, cj, edge]);
        },
    },
    Brick {
        name: "grid",
        params: &[
            i("nx", 1.0, 1.0, 4096.0),
            i("ny", 1.0, 1.0, 4096.0),
            v2("at", 0.0, f32::NEG_INFINITY, f32::INFINITY),
            v2("size", 1.0, f32::NEG_INFINITY, f32::INFINITY),
        ],
        fields: &[
            ("i", 0, 1),
            ("j", 1, 1),
            ("id", 2, 1),
            ("local", 3, 2),
            ("line", 5, 1),
            ("center", 6, 2),
            ("inside", 8, 1),
            ("cell", 9, 2),
        ],
        vec2: true,
        reserved: true,
        periodic: false,
        seeded: false,
        dist: &["line"],
        // k = [nx, ny, at.x, at.y, size.x, size.y]: size becomes the cell size
        prep: Some(|x| {
            x.k[4] = (x.k[4] / x.k[0]).abs().max(1e-9);
            x.k[5] = (x.k[5] / x.k[1]).abs().max(1e-9);
            // scale of `.local` relative to uv (3rd row, read by text())
            x.out = *x.l;
            x.out[2] = [x.l[0][0].abs() / x.k[4], x.l[1][1].abs() / x.k[5]];
            Ok(())
        }),
        fold: Some(|f, k| (f == "cell").then_some([k[4], k[5], 0.0])),
        eval: grid,
    },
];

/// One rectangle of nx x ny cells: index, local position, distance to the lines; outside, the
/// distance to the rectangle (the frame keeps its full thickness), `.local` and `.center` far
/// away so that a text() draws nothing there.
fn grid(a: &At, k: &[f32], o: &mut [f32]) {
    let (n, at, cell) = ([k[0], k[1]], [k[2], k[3]], [k[4], k[5]]);
    let (u, v) = ((a.x - at[0]) / cell[0], (a.y - at[1]) / cell[1]);
    let (i, j) = (u.floor(), v.floor());
    if i >= 0.0 && i < n[0] && j >= 0.0 && j < n[1] {
        let (lx, ly) = (u - i, v - j);
        let line = (lx.min(1.0 - lx) * cell[0]).min(ly.min(1.0 - ly) * cell[1]);
        let (cx, cy) = (at[0] + (i + 0.5) * cell[0], at[1] + (j + 0.5) * cell[1]);
        o[..11].copy_from_slice(&[
            i,
            j,
            j * n[0] + i,
            lx,
            ly,
            line,
            cx,
            cy,
            1.0,
            cell[0],
            cell[1],
        ]);
    } else {
        let dx = (-u).max(u - n[0]).max(0.0) * cell[0];
        let dy = (-v).max(v - n[1]).max(0.0) * cell[1];
        o[..11].copy_from_slice(&[
            -1.0,
            -1.0,
            -1.0,
            -9.0,
            -9.0,
            dx.hypot(dy),
            1e9,
            1e9,
            0.0,
            cell[0],
            cell[1],
        ]);
    }
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

fn weave_p(k: &[f32]) -> WeaveP {
    WeaveP {
        pat: k[0] as u8,
        a: k[1] as i32,
        b: k[2] as i32,
        w: k[3],
        irr: k[4],
    }
}

const BOND: &[Param] = &[
    r("w", 2.0, 1e-3, f32::INFINITY),
    r("h", 1.0, 1e-3, f32::INFINITY),
    p("mortar", 0.06),
    p("offset", 0.5),
    r("jitter", 0.0, 0.0, 1.0),
    r("bevel", 0.06, 0.0, f32::INFINITY),
];
const TILES: &[Param] = &[
    r("w", 1.0, 1e-3, f32::INFINITY),
    r("h", 1.0, 1e-3, f32::INFINITY),
    p("mortar", 0.06),
    p("offset", 0.0),
    r("jitter", 0.0, 0.0, 1.0),
    r("bevel", 0.06, 0.0, f32::INFINITY),
];
const BOND_FIELDS: &[(&str, u8, u8)] = &[
    ("mask", 0, 1),
    ("id", 1, 1),
    ("edge", 2, 1),
    ("local", 3, 2),
    ("cell", 5, 2),
];

/// Bond period: whole bricks per image (rows a multiple of the offset repeat) with `tile`,
/// otherwise p is used as is. `.local` keeps its scale relative to uv (read by text()).
fn bond_prep(x: &mut Prep) -> Result<(), String> {
    let (w, h, off) = (x.k[0], x.k[1], x.k[3]);
    let l = x.l;
    let mut per = [0i32; 2];
    let (px, py) = (
        crate::eval::axis_scale(l[0]).unwrap_or(0.0),
        crate::eval::axis_scale(l[1]).unwrap_or(0.0),
    );
    if x.tile {
        if px > 1e-4 {
            let n = (px / w).round().max(1.0);
            x.c.sc[0] = n * w / px;
            per[0] = n as i32;
        }
        if py > 1e-4 {
            let mut m = 1.0;
            while m < 8.0 && ((off * m).fract() > 0.02 && (off * m).fract() < 0.98) {
                m += 1.0;
            }
            let n = ((py / h / m).round().max(1.0)) * m;
            x.c.sc[1] = n * h / py;
            per[1] = n as i32;
        }
    } else {
        x.c.sc = [1.0, 1.0];
    }
    x.c.per = per;
    x.out = *l;
    x.out[2] = [px * x.c.sc[0] / w, py * x.c.sc[1] / h];
    Ok(())
}

fn bond(a: &At, k: &[f32], o: &mut [f32]) {
    let bp = BrkP {
        w: k[0],
        h: k[1],
        mortar: k[2],
        offset: k[3],
        jitter: k[4],
        bevel: k[5],
        per: a.c.per,
        seed: a.seed,
    };
    let b = noise::bricks(a.x, a.y, &bp);
    o[..7].copy_from_slice(&[b.mask, b.id, b.edge, b.lx, b.ly, b.col, b.row]);
}

/// Lanes of an evaluated value: wide enough for a vec3 and for every record.
pub const LANES: usize = {
    let mut w = 3;
    let mut i = 0;
    while i < BRICKS.len() {
        let f = BRICKS[i].fields;
        let mut j = 0;
        while j < f.len() {
            let e = (f[j].1 + f[j].2) as usize;
            if e > w {
                w = e;
            }
            j += 1;
        }
        i += 1;
    }
    w
};

/// Registry id of a pattern name.
pub fn find(name: &str) -> Option<u8> {
    BRICKS.iter().position(|b| b.name == name).map(|i| i as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pattern_is_documented() {
        // SPEC.md is what authors (and models) read: each entry, parameter and field appears
        for b in BRICKS {
            let at = crate::SPEC
                .find(&format!("`{}(", b.name))
                .unwrap_or_else(|| panic!("SPEC lacks `{}(", b.name));
            let line = crate::SPEC[at..].lines().next().unwrap();
            // a variant documented as "same" as the previous entry lists only its defaults
            let same = line.contains(": same");
            for q in b.params {
                // `name=default`, `name=` for a vec2, or a plain positional `, name,`
                let d = if q.w == 2 {
                    format!("{}=", q.name)
                } else {
                    format!("{}={}", q.name, q.def)
                };
                let positional = line.contains(&format!(", {},", q.name));
                assert!(
                    line.contains(&d) || positional || same,
                    "{}: SPEC lacks {d}",
                    b.name
                );
            }
            for f in b.fields.iter().filter(|_| !b.scalar() && !same) {
                assert!(line.contains(&format!("`.{}`", f.0)), "{}.{}", b.name, f.0);
            }
        }
    }

    #[test]
    fn registry_is_consistent() {
        for (n, b) in BRICKS.iter().enumerate() {
            assert_eq!(find(b.name), Some(n as u8));
            assert!(b.width() as usize <= LANES, "{}", b.name);
            for (j, f) in b.fields.iter().enumerate() {
                assert!(f.2 >= 1 && f.2 <= 3, "{}.{}", b.name, f.0);
                assert!(
                    !b.fields[..j].iter().any(|g| g.0 == f.0),
                    "{}.{}",
                    b.name,
                    f.0
                );
            }
            for q in b.params {
                assert!(
                    q.name != "seed" && q.apply(q.def) == q.def,
                    "{}.{}",
                    b.name,
                    q.name
                );
            }
        }
    }
}
