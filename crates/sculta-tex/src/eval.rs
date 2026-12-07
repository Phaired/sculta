//! Compiles the AST to a typed tree (static types, folded constants, tiling periods), then
//! evaluates it per sample.
use crate::font;
use crate::noise::{self, BrkP};
use crate::parse::{err, named_color, Def, Error, Expr, Op, Program, Value};
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

pub type V = [f32; 8];
const Z: V = [0.0; 8];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ty {
    F,
    V2,
    V3,
    Vor,
    Brk,
    /// Grid: index into `Cx::grids` (cell size, cell count).
    Grid(u16),
}
impl Ty {
    pub fn w(self) -> u8 {
        match self {
            Ty::F => 1,
            Ty::V2 => 2,
            Ty::V3 => 3,
            Ty::Vor => 6,
            Ty::Brk | Ty::Grid(_) => 8,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Ty::F => "float",
            Ty::V2 => "vec2",
            Ty::V3 => "vec3",
            Ty::Vor => "voronoi",
            Ty::Brk => "bricks",
            Ty::Grid(_) => "grid",
        }
    }
    fn num(self) -> bool {
        matches!(self, Ty::F | Ty::V2 | Ty::V3)
    }
    fn from_w(w: u8) -> Ty {
        match w {
            1 => Ty::F,
            2 => Ty::V2,
            _ => Ty::V3,
        }
    }
}

const VOR_FIELDS: &[(&str, u8, u8)] = &[
    ("f1", 0, 1),
    ("f2", 1, 1),
    ("edge", 2, 1),
    ("id", 3, 1),
    ("cell", 4, 2),
];
const BRK_FIELDS: &[(&str, u8, u8)] = &[
    ("mask", 0, 1),
    ("id", 1, 1),
    ("edge", 2, 1),
    ("local", 3, 2),
    ("cell", 5, 2),
];
/// `.inside` (= i >= 0) and `.cell` (constant) are derived at compile time.
const GRID_FIELDS: &[(&str, u8, u8)] = &[
    ("i", 0, 1),
    ("j", 1, 1),
    ("id", 2, 1),
    ("local", 3, 2),
    ("line", 5, 1),
    ("center", 6, 2),
    ("inside", 0, 1),
    ("cell", 0, 2),
];

/// Grid of `n` cells in the rectangle of origin `at`, cells of size `cell` (units of p).
#[derive(Clone, Copy, Debug)]
pub struct GridP {
    pub at: [f32; 2],
    pub cell: [f32; 2],
    pub n: [f32; 2],
}

#[derive(Clone, Copy, Debug)]
pub enum F1 {
    Fract,
    Floor,
    Abs,
    Sin,
    Cos,
    Sqrt,
    Neg,
}
#[derive(Clone, Copy, Debug)]
pub enum F2 {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Lt,
    Gt,
    Le,
    Ge,
    Min,
    Max,
    Step,
    Poster,
    Mod,
    Atan2,
}
#[derive(Clone, Copy, Debug)]
pub enum F3 {
    Mix,
    Clamp,
    Smooth,
}
#[derive(Clone, Copy, Debug)]
pub enum NK {
    Value,
    Perlin,
    Fbm,
    Ridged,
}

/// Noise coordinate: q = p * sc, integer period `per` (0 = none).
#[derive(Debug)]
pub struct Coord {
    pub p: N,
    pub pw: u8,
    pub sc: [f32; 2],
    pub per: [i32; 2],
}

#[derive(Debug)]
pub enum N {
    Const(V),
    Slot(u16),
    Uv,
    Pos(f32),
    Un(F1, Box<N>, u8),
    Bi(F2, Box<N>, Box<N>, u8, u8, u8),
    Tri(F3, Box<[N; 3]>, [u8; 3], u8),
    Gather(Vec<(N, u8)>),
    Swz(Box<N>, [u8; 3], u8),
    Length(Box<N>, u8),
    Dot(Box<N>, Box<N>, u8),
    Lum(Box<N>),
    Hash(Box<N>, u8, u32),
    Noise(Box<Coord>, NK, u32, f32, f32, u32),
    Vor(Box<Coord>, f32, u32),
    Brk(Box<Coord>, BrkP),
    Grid(Box<N>, GridP),
    Warp(Box<Coord>, f32, u32, f32, u32),
    Stripes(Box<N>, f32, f32),
    Gauss(u32),
    Blur(u16, u8),
    /// sel(i, a0..an): index, choices (node, width), result width.
    Sel(Box<N>, Vec<(N, u8)>, u8),
    Text(Box<TextN>),
}

/// Text: fixed string (glyphs already placed, width), integer evaluated per pixel, or
/// string chosen per pixel (index like sel(), strings already placed).
#[derive(Debug)]
pub enum TextSrc {
    Fixed(Vec<font::Placed>, f32),
    Num(N),
    Pick(N, Vec<(Vec<font::Placed>, f32)>),
}

#[derive(Debug)]
pub struct TextN {
    pub src: TextSrc,
    /// Evaluation coordinate and text position (vec2, per pixel).
    pub p: N,
    pub at: N,
    /// Font units per coordinate unit (CAP / size); 0 = only `fit` sets the size.
    pub k: f32,
    pub cs: [f32; 2],
    /// Per-pixel rotation (degrees); otherwise `cs`.
    pub rot: Option<N>,
    /// Box (width, height in units of p) the text must fit in, and node width.
    pub fit: Option<(N, u8)>,
    /// Width of the `fit_ref` string (font units): `fit` scales the wider of it and the text.
    pub fit_w: f32,
    pub aspect: f32,
    /// Stroke half-width and glyph spacing, in font units.
    pub hw: f32,
    pub gap: f32,
    pub align: f32,
    pub slant: f32,
    /// Size of one pixel in units of p, times the resolution.
    pub px: f32,
}

type Lin = [[f32; 2]; 3];
const LZ: Lin = [[0.0; 2]; 3];

pub struct BlurPass {
    pub stmt: usize,
    pub node: N,
    pub w: u8,
    pub radius: f32,
}

pub struct Compiled {
    pub stmts: Vec<(u16, N)>,
    pub nslots: usize,
    pub blurs: Vec<BlurPass>,
    pub base: (u16, Ty),
    pub rough: Option<u16>,
    pub metal: Option<u16>,
    pub height: Option<u16>,
    pub alpha: Option<u16>,
    /// `emit` output: emitted colour (rgb, or grey float), baked to an emissive texture.
    pub emit: Option<(u16, Ty)>,
    pub size: u32,
    pub tile: bool,
    pub aa: u32,
    pub bump: f32,
    /// The source reads the built-in input `face` / `aspect` (not shadowed by a variable).
    pub uses_face: bool,
    pub uses_aspect: bool,
    /// The source takes the `color` of the script's `mat()`: it reads the built-in input
    /// `color` or declares `param color`.
    pub uses_color: bool,
    /// The source calls `text()`.
    pub has_text: bool,
    /// Smallest cap height drawn so far by a `text()` whose ink reaches an output map, as a
    /// fraction of the image side (f32 bits, +inf until such ink is drawn): filled by
    /// rendering, independent of the resolution. Text masked out (multiplied by 0, the unused
    /// side of a `mix`, a variable no output reads) does not count, see [`Ctx::ink`].
    pub text_min: Arc<AtomicU32>,
    /// Per statement (and per blur pass): it may show text, so it is evaluated with text
    /// tracking (see [`Ctx::ink`]); the others skip it.
    pub stmt_text: Vec<bool>,
    pub blur_text: Vec<bool>,
    /// Per slot: computed on demand when read (see [`lazy_slots`]) rather than in statement
    /// order, and the statement that computes it.
    pub lazy: Vec<bool>,
    pub slot_stmt: Vec<u32>,
}

impl Compiled {
    /// Cap height in pixels of the smallest text drawn by the renders done so far, for an image
    /// `res` pixels wide; `None` when no text left ink.
    pub fn text_px(&self, res: u32) -> Option<f32> {
        let f = f32::from_bits(self.text_min.load(Ordering::Relaxed));
        f.is_finite().then_some(f * res as f32)
    }

    /// Records text of cap height `frac` (fraction of the image side) shown by an output map.
    pub fn record_text(&self, frac: f32) {
        // positive f32 bits order like the floats
        if frac.is_finite() && frac.to_bits() < self.text_min.load(Ordering::Relaxed) {
            self.text_min.fetch_min(frac.to_bits(), Ordering::Relaxed);
        }
    }
}

/// Built-in constant inputs, set like params (`--set face=0`, or by the bake per atlas cell):
/// `face` (0 side, 1 top, 2 bottom), `aspect` (width/height of the textured face) and `color`
/// (colour, default white: the `color=` of the script's `mat()`, per instance with a list).
pub const INPUTS: [&str; 3] = ["face", "aspect", "color"];

struct Var {
    slot: u16,
    ty: Ty,
    lin: Lin,
    k: Option<V>,
}

/// String value: fixed, or chosen per pixel (index slot, choices).
#[derive(Clone)]
enum StrV {
    One(String),
    Pick(u16, Vec<String>),
}

/// Binding of a local name (def argument, reduction index).
enum Bound {
    V(Var),
    S(StrV),
}

/// Total reduction iterations unrolled per program.
const MAX_UNROLL: u32 = 4096;
/// Maximum nesting of compiled expressions, def expansion included (same bound as the parser).
const MAX_DEPTH: usize = crate::parse::MAX_DEPTH;
/// Def calls nested inside each other (each level costs large compiler stack frames).
const MAX_DEF_NESTING: usize = 32;
/// Expressions compiled per program, def expansion and unrolling included.
const MAX_WORK: u32 = 200_000;
/// Slots per program (statements, def arguments, hidden values).
const MAX_SLOTS: u16 = 60_000;

struct Cx {
    seed: u32,
    site: u32,
    has_text: bool,
    scale: f32,
    tile: bool,
    line: usize,
    vars: HashMap<String, Var>,
    /// String variables (`param label = "17"`, `s = "EVEN"`), usable in text().
    strs: HashMap<String, StrV>,
    nslots: u16,
    blurs: Vec<BlurPass>,
    /// Compiled statements (including the hidden slots of def arguments).
    out: Vec<(u16, N)>,
    defs: HashMap<String, Def>,
    /// Defs being expanded (recursion detection).
    stack: Vec<String>,
    unrolled: u32,
    /// Current nesting of [`Cx::expr`] (def bodies expanded in place included).
    depth: usize,
    /// Expressions compiled so far (budget against exponential def expansion).
    work: u32,
    grids: Vec<GridP>,
    /// Values of [`INPUTS`] (`face`, `aspect`, then the `color` rgb) and whether each one is read.
    env: [f32; 2],
    color: [f32; 3],
    used: [bool; 3],
}

type R = Result<(N, Ty, Lin), Error>;

pub const FUNCS: &[&str] = &[
    "rgb",
    "vec",
    "mix",
    "clamp",
    "smoothstep",
    "step",
    "fract",
    "floor",
    "abs",
    "sin",
    "cos",
    "sqrt",
    "min",
    "max",
    "pow",
    "posterize",
    "length",
    "dot",
    "lum",
    "hash",
    "noise",
    "perlin",
    "fbm",
    "ridged",
    "voronoi",
    "warp",
    "bricks",
    "tiles",
    "stripes",
    "gauss",
    "blur",
    "rand",
    "pick",
    "mod",
    "sel",
    "text",
    "sum",
    "prod",
    "grid",
    "atan2",
];

fn lev(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            cur.push(
                (prev[j] + (ca != *cb) as usize)
                    .min(prev[j + 1] + 1)
                    .min(cur[j] + 1),
            );
        }
        prev = cur;
    }
    prev[b.len()]
}
fn suggest<'a>(w: &str, cands: impl Iterator<Item = &'a str>) -> String {
    let best = cands.map(|c| (lev(w, c), c)).min();
    match best {
        Some((d, c)) if d <= 2 => format!(" (did you mean '{c}'?)"),
        _ => String::new(),
    }
}

fn konst(n: &N) -> Option<V> {
    if let N::Const(v) = n {
        Some(*v)
    } else {
        None
    }
}

fn row(l: &Lin, w: u8, i: usize) -> [f32; 2] {
    if w == 1 {
        l[0]
    } else {
        l[i.min(2)]
    }
}

pub fn compile(p: &Program, seed: u32) -> Result<Compiled, Error> {
    compile_with(p, seed, &[])
}

/// Compiles with overridden `param` values (`--set name=value`).
/// Runs on a large dedicated stack (the compiler recurses up to `MAX_DEPTH` levels).
pub fn compile_with(p: &Program, seed: u32, set: &[(String, Value)]) -> Result<Compiled, Error> {
    crate::parse::on_deep_stack(|| compile_here(p, seed, set))
}

fn compile_here(p: &Program, seed: u32, set: &[(String, Value)]) -> Result<Compiled, Error> {
    let mut env = [1.0f32; 2];
    let mut color = [1.0f32; 3];
    for (n, v) in set {
        if p.params.iter().any(|q| &q.name == n) {
            continue;
        }
        if n == "color" {
            color = match Value::Color(color).coerce(v) {
                Ok(Value::Color(c)) => c,
                Ok(_) => unreachable!("coerce keeps the colour type"),
                Err(e) => return err(0, format!("input 'color': {e}")),
            };
            continue;
        }
        if let Some(i) = INPUTS.iter().position(|x| x == n) {
            env[i] = match Value::Num(0.0).coerce(v) {
                Ok(Value::Num(x)) if i == 0 || x > 0.0 => x,
                _ => return err(0, format!("input '{n}' expects a number")),
            };
            continue;
        }
        let names: Vec<&str> = p.params.iter().map(|q| q.name.as_str()).collect();
        return err(
            0,
            format!(
                "param '{n}': not in the .ftex (params: {})",
                if names.is_empty() {
                    "none".to_string()
                } else {
                    names.join(", ")
                }
            ),
        );
    }
    let mut cx = Cx {
        seed: noise::hash_u32(seed.wrapping_mul(0x9E37_79B9) ^ 0x5bd1_e995),
        site: 0,
        has_text: false,
        scale: p.scale,
        tile: p.tile,
        line: 0,
        vars: HashMap::new(),
        strs: HashMap::new(),
        nslots: 0,
        blurs: vec![],
        out: vec![],
        defs: HashMap::new(),
        stack: vec![],
        unrolled: 0,
        depth: 0,
        work: 0,
        grids: vec![],
        env,
        color,
        used: [false; 3],
    };
    for d in &p.defs {
        if matches!(d.name.as_str(), "uv" | "pos") || FUNCS.contains(&d.name.as_str()) {
            return err(
                d.line,
                format!("'{}' is reserved, pick another name", d.name),
            );
        }
    }
    let mut nd = 0;
    for (i, s) in p.stmts.iter().enumerate() {
        cx.line = s.line;
        while nd < p.defs.len() && p.defs[nd].at <= i {
            cx.defs.insert(p.defs[nd].name.clone(), p.defs[nd].clone());
            nd += 1;
        }
        if matches!(s.name.as_str(), "uv" | "pos") || FUNCS.contains(&s.name.as_str()) {
            return err(
                s.line,
                format!("'{}' is reserved, pick another name", s.name),
            );
        }
        // param override: converted to the declared type (number, colour or string)
        let ov = match p.params.iter().find(|q| s.param && q.name == s.name) {
            Some(q) => match set.iter().rev().find(|x| x.0 == s.name) {
                Some((_, v)) => Some(match q.def.coerce(v) {
                    Ok(Value::Num(x)) => Expr::Num(x),
                    Ok(Value::Color(c)) => Expr::Col(c),
                    Ok(Value::Str(t)) => Expr::Str(t),
                    Err(e) => return err(0, format!("param {}: {e}", s.name)),
                }),
                None => None,
            },
            None => None,
        };
        let e = ov.as_ref().unwrap_or(&s.expr);
        if cx.nslots >= MAX_SLOTS {
            return cx.e("program too large (too many statements and slots)");
        }
        let slot = cx.nslots;
        cx.nslots += 1;
        if let Some(t) = cx.str_val(e)? {
            // a string needs no real slot
            cx.vars.remove(&s.name);
            cx.strs.insert(s.name.clone(), t);
            cx.out.push((slot, N::Const(Z)));
            continue;
        }
        let (n, ty, lin) = cx.expr(e)?;
        let k = konst(&n);
        cx.out.push((slot, n));
        cx.strs.remove(&s.name);
        cx.vars.insert(s.name.clone(), Var { slot, ty, lin, k });
    }
    let get = |name: &str, want_f: bool| -> Result<Option<u16>, Error> {
        match cx.vars.get(name) {
            None => Ok(None),
            Some(v) if want_f && v.ty != Ty::F => err(
                0,
                format!("output '{name}' must be a float, it is a {}", v.ty.name()),
            ),
            Some(v) => Ok(Some(v.slot)),
        }
    };
    let base = match cx.vars.get("base") {
        None => return err(0, "missing output 'base' (e.g. base = rgb(0.8,0.7,0.5))"),
        Some(v) if !matches!(v.ty, Ty::F | Ty::V3) => {
            return err(
                0,
                format!(
                    "'base' must be rgb (vec3) or float, it is a {}",
                    v.ty.name()
                ),
            );
        }
        Some(v) => (v.slot, v.ty),
    };
    let emit = match cx.vars.get("emit") {
        None => None,
        Some(v) if !matches!(v.ty, Ty::F | Ty::V3) => {
            return err(
                0,
                format!(
                    "'emit' must be rgb (vec3) or float, it is a {}",
                    v.ty.name()
                ),
            );
        }
        Some(v) => Some((v.slot, v.ty)),
    };
    let (stmt_text, blur_text) = text_flow(&cx.out, &cx.blurs, cx.nslots as usize);
    let (rough, metal, height, alpha) = (
        get("rough", true)?,
        get("metal", true)?,
        get("height", true)?,
        get("alpha", true)?,
    );
    let roots: Vec<u16> = [Some(base.0), rough, metal, height, alpha, emit.map(|e| e.0)]
        .into_iter()
        .flatten()
        .collect();
    let lazy = lazy_slots(&cx.out, &cx.blurs, &roots, cx.nslots as usize);
    let mut slot_stmt = vec![u32::MAX; cx.nslots as usize];
    for (k, (s, _)) in cx.out.iter().enumerate() {
        slot_stmt[*s as usize] = k as u32;
    }
    Ok(Compiled {
        rough,
        metal,
        height,
        alpha,
        emit,
        lazy,
        slot_stmt,
        base,
        stmts: cx.out,
        nslots: cx.nslots as usize,
        blurs: cx.blurs,
        size: p.size,
        tile: p.tile,
        aa: p.aa,
        bump: p.bump,
        uses_face: cx.used[0],
        uses_aspect: cx.used[1],
        uses_color: cx.used[2] || p.params.iter().any(|q| q.name == "color"),
        has_text: cx.has_text,
        text_min: Arc::new(AtomicU32::new(f32::INFINITY.to_bits())),
        stmt_text,
        blur_text,
    })
}

/// Longest chain of on-demand slots computed inside one another (bounds the recursion).
const LAZY_DEPTH: u16 = 32;

/// Slots computed on demand: those no output, blur pass or other on-demand-free statement
/// reads outside a `sel` choice. A `sel` evaluates only the choice each pixel picks, so the
/// statements feeding the other choices (a symbol per reel cell, say) are skipped there
/// instead of being computed for every sample. Unread statements are never computed.
fn lazy_slots(stmts: &[(u16, N)], blurs: &[BlurPass], roots: &[u16], nslots: usize) -> Vec<bool> {
    let mut eager = vec![false; nslots];
    for &s in roots {
        eager[s as usize] = true;
    }
    let mark = |eager: &mut Vec<bool>, n: &N| {
        each_slot(n, false, &mut |r, cond| {
            if !cond {
                eager[r as usize] = true;
            }
        })
    };
    for bp in blurs {
        mark(&mut eager, &bp.node);
    }
    // a statement reads only earlier slots: one backward pass settles every reader first
    for (s, n) in stmts.iter().rev() {
        if eager[*s as usize] {
            mark(&mut eager, n);
        }
    }
    let mut depth = vec![0u16; nslots];
    for (s, n) in stmts {
        let s = *s as usize;
        if eager[s] {
            continue;
        }
        let mut d = 0;
        each_slot(n, false, &mut |r, _| d = d.max(depth[r as usize]));
        if d >= LAZY_DEPTH {
            eager[s] = true;
        } else {
            depth[s] = d + 1;
        }
    }
    eager.into_iter().map(|e| !e).collect()
}

/// Calls `f(slot, in_choice)` for every slot `n` reads; `in_choice` when the read sits in a
/// `sel` choice, evaluated only at the pixels that pick it.
fn each_slot<F: FnMut(u16, bool)>(n: &N, cond: bool, f: &mut F) {
    match n {
        N::Slot(s) => f(*s, cond),
        N::Const(_) | N::Uv | N::Pos(_) | N::Gauss(_) | N::Blur(..) => {}
        N::Noise(c, ..) | N::Vor(c, ..) | N::Brk(c, _) | N::Warp(c, ..) => each_slot(&c.p, cond, f),
        N::Sel(i, o, _) => {
            each_slot(i, cond, f);
            for x in o {
                each_slot(&x.0, true, f);
            }
        }
        N::Un(_, a, _)
        | N::Swz(a, ..)
        | N::Length(a, _)
        | N::Lum(a)
        | N::Hash(a, ..)
        | N::Grid(a, _)
        | N::Stripes(a, ..) => each_slot(a, cond, f),
        N::Bi(_, a, b, ..) | N::Dot(a, b, _) => {
            each_slot(a, cond, f);
            each_slot(b, cond, f);
        }
        N::Tri(_, a, ..) => {
            for x in a.iter() {
                each_slot(x, cond, f);
            }
        }
        N::Gather(v) => {
            for x in v {
                each_slot(&x.0, cond, f);
            }
        }
        N::Text(t) => {
            match &t.src {
                TextSrc::Fixed(..) => {}
                TextSrc::Num(n) | TextSrc::Pick(n, _) => each_slot(n, cond, f),
            }
            each_slot(&t.p, cond, f);
            each_slot(&t.at, cond, f);
            if let Some(r) = &t.rot {
                each_slot(r, cond, f);
            }
            if let Some((n, _)) = &t.fit {
                each_slot(n, cond, f);
            }
        }
    }
}

/// Which statements and blur passes may show text (conservative: a variable may show text if
/// any of its assignments may).
fn text_flow(stmts: &[(u16, N)], blurs: &[BlurPass], nslots: usize) -> (Vec<bool>, Vec<bool>) {
    let mut slot = vec![false; nslots];
    let mut blur = vec![false; blurs.len()];
    loop {
        let mut changed = false;
        for (s, n) in stmts {
            if !slot[*s as usize] && may_show_text(n, &slot, &blur) {
                slot[*s as usize] = true;
                changed = true;
            }
        }
        for (k, bp) in blurs.iter().enumerate() {
            if !blur[k] && may_show_text(&bp.node, &slot, &blur) {
                blur[k] = true;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let stmt = stmts
        .iter()
        .map(|(_, n)| may_show_text(n, &slot, &blur))
        .collect();
    (stmt, blur)
}

/// `n` may show text: it contains `text()`, or reads a variable or blur that may (noise
/// coordinates excluded: they displace, they do not draw).
fn may_show_text(n: &N, slot: &[bool], blur: &[bool]) -> bool {
    let m = |n: &N| may_show_text(n, slot, blur);
    match n {
        N::Text(_) => true,
        N::Slot(s) => slot[*s as usize],
        N::Blur(k, _) => blur[*k as usize],
        N::Const(_)
        | N::Uv
        | N::Pos(_)
        | N::Noise(..)
        | N::Vor(..)
        | N::Brk(..)
        | N::Warp(..)
        | N::Gauss(_) => false,
        N::Sel(i, o, _) => m(i) || o.iter().any(|x| m(&x.0)),
        N::Un(_, a, _)
        | N::Swz(a, ..)
        | N::Length(a, _)
        | N::Lum(a)
        | N::Hash(a, ..)
        | N::Grid(a, _)
        | N::Stripes(a, ..) => m(a),
        N::Bi(_, a, b, ..) | N::Dot(a, b, _) => m(a) || m(b),
        N::Tri(_, a, ..) => a.iter().any(m),
        N::Gather(v) => v.iter().any(|x| m(&x.0)),
    }
}

impl Cx {
    fn e<T>(&self, m: impl Into<String>) -> Result<T, Error> {
        err(self.line, m)
    }

    fn next_seed(&mut self, user: u32) -> u32 {
        self.site += 1;
        noise::hash_u32(
            self.seed ^ self.site.wrapping_mul(0x85eb_ca6b) ^ user.wrapping_mul(0xc2b2_ae35),
        )
    }

    fn num(&mut self, e: &Expr, what: &str) -> R {
        let r = self.expr(e)?;
        if !r.1.num() {
            return self.e(format!(
                "{what}: expected a number or vector, got {}",
                r.1.name()
            ));
        }
        Ok(r)
    }

    fn fold(&self, n: N, ty: Ty, lin: Lin) -> R {
        // Constant folding: a tree that depends on neither the pixel nor a slot is evaluated now.
        if pure_const(&n) && !matches!(n, N::Const(_)) {
            let c = Ctx {
                uv: [0.0; 2],
                px: [0; 2],
                slots: &[],
                blurs: &[],
                res: 1,
                tile: false,
                ink: &Cell::new(f32::INFINITY),
                taint: &[],
                lazy: None,
            };
            let v = ev(&n, &c);
            return Ok((N::Const(v), ty, LZ));
        }
        Ok((n, ty, lin))
    }

    fn expr(&mut self, e: &Expr) -> R {
        self.work += 1;
        if self.work > MAX_WORK {
            return self.e(format!(
                "program too large after def expansion (more than {MAX_WORK} expressions)"
            ));
        }
        if self.depth >= MAX_DEPTH {
            return self.e(format!(
                "expression too deeply nested after def expansion (more than {MAX_DEPTH} levels)"
            ));
        }
        self.depth += 1;
        let r = self.expr_in(e);
        self.depth -= 1;
        r
    }

    fn expr_in(&mut self, e: &Expr) -> R {
        match e {
            Expr::Num(v) => {
                let mut c = Z;
                c[0] = *v;
                Ok((N::Const(c), Ty::F, LZ))
            }
            Expr::Col(c) => Ok((
                N::Const([c[0], c[1], c[2], 0.0, 0.0, 0.0, 0.0, 0.0]),
                Ty::V3,
                LZ,
            )),
            Expr::Str(_) => self.e("a string is only valid as the 1st argument of text()"),
            Expr::Range(..) => {
                self.e("a..b is only valid in sum/prod/min/max(i, a..b, expression)")
            }
            Expr::Var(n) => match n.as_str() {
                "uv" => Ok((N::Uv, Ty::V2, [[1.0, 0.0], [0.0, 1.0], [0.0; 2]])),
                "pos" => Ok((
                    N::Pos(self.scale),
                    Ty::V2,
                    [[self.scale, 0.0], [0.0, self.scale], [0.0; 2]],
                )),
                _ => match self.vars.get(n) {
                    Some(v) => match v.k {
                        Some(k) => Ok((N::Const(k), v.ty, LZ)),
                        None => Ok((N::Slot(v.slot), v.ty, v.lin)),
                    },
                    None if self.strs.contains_key(n) => self.e(format!(
                        "'{n}' is a string: it is only valid in text({n}, ...)"
                    )),
                    None if n == "color" => {
                        self.used[2] = true;
                        let c = self.color;
                        Ok((
                            N::Const([c[0], c[1], c[2], 0.0, 0.0, 0.0, 0.0, 0.0]),
                            Ty::V3,
                            LZ,
                        ))
                    }
                    None if INPUTS.contains(&n.as_str()) => {
                        let i = (n == "aspect") as usize;
                        self.used[i] = true;
                        let mut c = Z;
                        c[0] = self.env[i];
                        Ok((N::Const(c), Ty::F, LZ))
                    }
                    None if named_color(n).is_some() => {
                        let c = named_color(n).unwrap();
                        Ok((
                            N::Const([c[0], c[1], c[2], 0.0, 0.0, 0.0, 0.0, 0.0]),
                            Ty::V3,
                            LZ,
                        ))
                    }
                    None => {
                        let mut names: Vec<&str> = self.vars.keys().map(|s| s.as_str()).collect();
                        names.extend(["uv", "pos"]);
                        let hint = if FUNCS.contains(&n.as_str()) {
                            format!(" ({n} is a function: write {n}(...))")
                        } else {
                            suggest(n, names.into_iter())
                        };
                        self.e(format!("unknown variable '{n}'{hint}"))
                    }
                },
            },
            Expr::Neg(a) => {
                let (a, t, l) = self.num(a, "'-'")?;
                let w = t.w();
                let mut nl = LZ;
                for i in 0..3 {
                    nl[i] = [-l[i][0], -l[i][1]];
                }
                self.fold(N::Un(F1::Neg, Box::new(a), w), t, nl)
            }
            Expr::Bin(op, a, b) => {
                let f = match op {
                    Op::Add => F2::Add,
                    Op::Sub => F2::Sub,
                    Op::Mul => F2::Mul,
                    Op::Div => F2::Div,
                    Op::Pow => F2::Pow,
                    Op::Lt => F2::Lt,
                    Op::Gt => F2::Gt,
                    Op::Le => F2::Le,
                    Op::Ge => F2::Ge,
                };
                let ra = self.num(a, "operator")?;
                let rb = self.num(b, "operator")?;
                self.bin(f, ra, rb)
            }
            Expr::Field(a, f) => {
                let (n, t, l) = self.expr(a)?;
                let fields = match t {
                    Ty::Vor => Some(VOR_FIELDS),
                    Ty::Brk => Some(BRK_FIELDS),
                    Ty::Grid(_) => Some(GRID_FIELDS),
                    _ => None,
                };
                if let Ty::Grid(gi) = t {
                    let g = self.grids[gi as usize];
                    if f == "cell" {
                        let mut c = Z;
                        c[..2].copy_from_slice(&g.cell);
                        return Ok((N::Const(c), Ty::V2, LZ));
                    }
                    if f == "inside" {
                        let i = N::Swz(Box::new(n), [0, 1, 2], 1);
                        let ge = N::Bi(F2::Ge, Box::new(i), Box::new(N::Const(Z)), 1, 1, 1);
                        return self.fold(ge, Ty::F, LZ);
                    }
                }
                if let Some(fs) = fields {
                    let Some(&(_, off, w)) = fs.iter().find(|x| x.0 == f) else {
                        let list: Vec<&str> = fs.iter().map(|x| x.0).collect();
                        return self.e(format!(
                            "unknown field '{f}' for {} (fields: {})",
                            t.name(),
                            list.join(", ")
                        ));
                    };
                    let idx = [off, off + 1, off + 2];
                    let nt = Ty::from_w(w);
                    // `.local`: the 3rd row keeps the scale (d local / d uv) for the anti-aliasing of text()
                    let lin = match (t, f.as_str()) {
                        (Ty::Brk | Ty::Grid(_), "local") => [[0.0; 2], [0.0; 2], l[2]],
                        _ => LZ,
                    };
                    return self.fold(N::Swz(Box::new(n), idx, w), nt, lin);
                }
                let w = t.w();
                if f.len() > 3 {
                    return self.e(format!("swizzle '.{f}' too long (3 components max)"));
                }
                let mut idx = [0u8; 3];
                let mut nl = LZ;
                for (i, ch) in f.chars().enumerate() {
                    let k = match ch {
                        'x' | 'r' => 0,
                        'y' | 'g' => 1,
                        'z' | 'b' => 2,
                        _ => {
                            return self.e(format!("invalid component '.{ch}' (x y z or r g b)"));
                        }
                    };
                    if k >= w {
                        return self.e(format!("'.{f}': a {} has no component '{ch}'", t.name()));
                    }
                    idx[i] = k;
                    nl[i] = row(&l, w, k as usize);
                }
                let nw = f.len() as u8;
                self.fold(N::Swz(Box::new(n), idx, nw), Ty::from_w(nw), nl)
            }
            Expr::Call(name, pos, named) => self.call(name, pos, named),
        }
    }

    fn bin(&mut self, f: F2, (a, ta, la): (N, Ty, Lin), (b, tb, lb): (N, Ty, Lin)) -> R {
        let (wa, wb) = (ta.w(), tb.w());
        if wa != wb && wa != 1 && wb != 1 {
            return self.e(format!(
                "incompatible types: {} and {}",
                ta.name(),
                tb.name()
            ));
        }
        let w = wa.max(wb);
        let mut nl = LZ;
        let (ka, kb) = (konst(&a), konst(&b));
        for i in 0..w as usize {
            let (ra, rb) = (row(&la, wa, i), row(&lb, wb, i));
            let ca = |k: &V| k[if wa == 1 { 0 } else { i }];
            let cb = |k: &V| k[if wb == 1 { 0 } else { i }];
            nl[i] = match f {
                F2::Add => [ra[0] + rb[0], ra[1] + rb[1]],
                F2::Sub => [ra[0] - rb[0], ra[1] - rb[1]],
                F2::Mul => match (&ka, &kb) {
                    (_, Some(k)) => [ra[0] * cb(k), ra[1] * cb(k)],
                    (Some(k), _) => [rb[0] * ca(k), rb[1] * ca(k)],
                    _ => [0.0; 2],
                },
                F2::Div => match &kb {
                    Some(k) if cb(k) != 0.0 => [ra[0] / cb(k), ra[1] / cb(k)],
                    _ => [0.0; 2],
                },
                _ => [0.0; 2],
            };
        }
        if w == 2 {
            // indicative scale (see `.local`): follows + - and * / by a constant
            let (ha, hb) = (
                if wa == 2 { la[2] } else { [0.0; 2] },
                if wb == 2 { lb[2] } else { [0.0; 2] },
            );
            let k =
                |c: &Option<V>, wc: u8, i: usize| c.map(|k| k[if wc == 1 { 0 } else { i }].abs());
            nl[2] = match f {
                F2::Add | F2::Sub => [ha[0].max(hb[0]), ha[1].max(hb[1])],
                F2::Mul => match (k(&kb, wb, 0), k(&kb, wb, 1), k(&ka, wa, 0), k(&ka, wa, 1)) {
                    (Some(x), Some(y), ..) => [ha[0] * x, ha[1] * y],
                    (_, _, Some(x), Some(y)) => [hb[0] * x, hb[1] * y],
                    _ => [0.0; 2],
                },
                F2::Div => match (k(&kb, wb, 0), k(&kb, wb, 1)) {
                    (Some(x), Some(y)) if x > 0.0 && y > 0.0 => [ha[0] / x, ha[1] / y],
                    _ => [0.0; 2],
                },
                _ => [0.0; 2],
            };
        }
        self.fold(
            N::Bi(f, Box::new(a), Box::new(b), wa, wb, w),
            Ty::from_w(w),
            nl,
        )
    }

    fn coord(&self, p: N, t: Ty, l: &Lin, fname: &str) -> Result<Coord, Error> {
        if !matches!(t, Ty::F | Ty::V2) {
            return self.e(format!(
                "{fname} expects a float or vec2 coordinate, got {}",
                t.name()
            ));
        }
        let (px, py) = if t == Ty::F {
            let r = l[0];
            (if r[0].abs() > 1e-6 { r[0] } else { r[1] }, 0.0)
        } else {
            (l[0][0], l[1][1])
        };
        let mut sc = [1.0; 2];
        let mut per = [0; 2];
        for (i, pp) in [px, py].into_iter().enumerate() {
            if self.tile && pp.abs() > 1e-4 {
                let lr = pp.abs().round().max(1.0);
                sc[i] = lr / pp.abs();
                per[i] = lr as i32;
            }
        }
        Ok(Coord {
            p,
            pw: t.w(),
            sc,
            per,
        })
    }

    /// Constant named parameters. `spec` = (name, default). Positional arguments after the
    /// first `skip` fill the parameters in order.
    fn params(
        &mut self,
        fname: &str,
        pos: &[Expr],
        skip: usize,
        named: &[(String, Expr)],
        spec: &[(&str, f32)],
    ) -> Result<Vec<f32>, Error> {
        let mut out: Vec<f32> = spec.iter().map(|s| s.1).collect();
        if pos.len() > skip + spec.len() {
            return self.e(format!(
                "{fname}: too many arguments ({} max)",
                skip + spec.len()
            ));
        }
        let mut set = |cx: &mut Cx, i: usize, e: &Expr| -> Result<(), Error> {
            let (n, t, _) = cx.expr(e)?;
            match (konst(&n), t) {
                (Some(k), Ty::F) => {
                    out[i] = k[0];
                    Ok(())
                }
                _ => cx.e(format!(
                    "{fname}: '{}' must be a constant (number, rand(), pick())",
                    spec[i].0
                )),
            }
        };
        for (i, e) in pos.iter().enumerate().skip(skip) {
            set(self, i - skip, e)?;
        }
        for (n, e) in named {
            let Some(i) = spec.iter().position(|s| s.0 == n) else {
                let list: Vec<&str> = spec.iter().map(|s| s.0).collect();
                return self.e(format!(
                    "{fname}: unknown argument '{n}' (valid: {})",
                    list.join(", ")
                ));
            };
            set(self, i, e)?;
        }
        Ok(out)
    }

    fn argc(&self, fname: &str, pos: &[Expr], lo: usize, hi: usize) -> Result<(), Error> {
        if pos.len() < lo || pos.len() > hi {
            let n = if lo == hi {
                format!("{lo}")
            } else {
                format!("{lo} to {hi}")
            };
            return self.e(format!(
                "{fname} expects {n} argument(s), got {}",
                pos.len()
            ));
        }
        Ok(())
    }

    fn call(&mut self, name: &str, pos: &[Expr], named: &[(String, Expr)]) -> R {
        let simple = |cx: &Cx| -> Result<(), Error> {
            if let Some((n, _)) = named.first() {
                return cx.e(format!("{name} has no named argument '{n}'"));
            }
            Ok(())
        };
        match name {
            "rgb" | "vec" => {
                simple(self)?;
                if name == "rgb" && pos.len() == 1 {
                    let (a, t, l) = self.num(&pos[0], "rgb")?;
                    if t != Ty::F {
                        return self.e("rgb(x) expects a float (grey); use a vec3 directly");
                    }
                    return self.fold(
                        N::Swz(Box::new(a), [0, 0, 0], 3),
                        Ty::V3,
                        [l[0], l[0], l[0]],
                    );
                }
                let mut parts = vec![];
                let mut nl = LZ;
                let mut w = 0u8;
                for e in pos {
                    let (a, t, l) = self.num(e, name)?;
                    for i in 0..t.w() as usize {
                        if (w as usize + i) < 3 {
                            nl[w as usize + i] = l[i];
                        }
                    }
                    w += t.w();
                    parts.push((a, t.w()));
                }
                let ok = if name == "rgb" {
                    w == 3
                } else {
                    w == 2 || w == 3
                };
                if !ok {
                    return self.e(format!(
                        "{name}(...): {} components in total, expected {}",
                        w,
                        if name == "rgb" {
                            "3 (or 1 for a grey)"
                        } else {
                            "2 or 3"
                        }
                    ));
                }
                self.fold(N::Gather(parts), Ty::from_w(w), nl)
            }
            "fract" | "floor" | "abs" | "sin" | "cos" | "sqrt" => {
                simple(self)?;
                self.argc(name, pos, 1, 1)?;
                let (a, t, l) = self.num(&pos[0], name)?;
                let f = match name {
                    "fract" => F1::Fract,
                    "floor" => F1::Floor,
                    "abs" => F1::Abs,
                    "sin" => F1::Sin,
                    "cos" => F1::Cos,
                    _ => F1::Sqrt,
                };
                let nl = if name == "floor" { l } else { LZ };
                self.fold(N::Un(f, Box::new(a), t.w()), t, nl)
            }
            "sum" | "prod" | "min" | "max"
                if pos.len() == 3 && matches!(pos[1], Expr::Range(..)) =>
            {
                simple(self)?;
                self.reduce(name, pos)
            }
            "sum" | "prod" => self.e(format!(
                "{name}(i, a..b, expression): expects an index, a range and an expression"
            )),
            "min" | "max" if pos.len() > 2 => {
                simple(self)?;
                let f = if name == "min" { F2::Min } else { F2::Max };
                let mut acc = self.num(&pos[0], name)?;
                for e in &pos[1..] {
                    let b = self.num(e, name)?;
                    acc = self.bin(f, acc, b)?;
                    acc.2 = LZ;
                }
                Ok(acc)
            }
            "min" | "max" | "pow" | "step" | "posterize" | "mod" | "atan2" => {
                simple(self)?;
                self.argc(name, pos, 2, 2)?;
                let a = self.num(&pos[0], name)?;
                let b = self.num(&pos[1], name)?;
                let f = match name {
                    "min" => F2::Min,
                    "max" => F2::Max,
                    "pow" => F2::Pow,
                    "posterize" => F2::Poster,
                    "mod" => F2::Mod,
                    "atan2" => F2::Atan2,
                    _ => F2::Step,
                };
                let mut r = self.bin(f, a, b)?;
                r.2 = LZ;
                Ok(r)
            }
            "mix" | "clamp" | "smoothstep" => {
                let f = match name {
                    "mix" => F3::Mix,
                    "clamp" => F3::Clamp,
                    _ => F3::Smooth,
                };
                let mut args: Vec<(N, Ty, Lin)> = vec![];
                if name == "clamp" {
                    self.argc(name, pos, 1, 3)?;
                    for e in pos {
                        args.push(self.num(e, name)?);
                    }
                    let one = |v: f32| {
                        let mut c = Z;
                        c[0] = v;
                        (N::Const(c), Ty::F, LZ)
                    };
                    if args.len() < 2 {
                        args.push(one(0.0));
                    }
                    if args.len() < 3 {
                        args.push(one(1.0));
                    }
                    for (n, e) in named {
                        let i = match n.as_str() {
                            "lo" => 1,
                            "hi" => 2,
                            _ => return self.e(format!("clamp: unknown argument '{n}' (lo, hi)")),
                        };
                        args[i] = self.num(e, name)?;
                    }
                } else {
                    simple(self)?;
                    self.argc(name, pos, 3, 3)?;
                    for e in pos {
                        args.push(self.num(e, name)?);
                    }
                }
                let ws = [args[0].1.w(), args[1].1.w(), args[2].1.w()];
                let w = *ws.iter().max().unwrap();
                if ws.iter().any(|&x| x != 1 && x != w) {
                    let names: Vec<&str> = args.iter().map(|a| a.1.name()).collect();
                    return self.e(format!("{name}: incompatible types ({})", names.join(", ")));
                }
                let mut nl = LZ;
                if let (F3::Mix, Some(t)) = (f, konst(&args[2].0)) {
                    for i in 0..w as usize {
                        let tt = t[if ws[2] == 1 { 0 } else { i }];
                        let (a, b) = (row(&args[0].2, ws[0], i), row(&args[1].2, ws[1], i));
                        nl[i] = [a[0] * (1.0 - tt) + b[0] * tt, a[1] * (1.0 - tt) + b[1] * tt];
                    }
                }
                let mut it = args.into_iter().map(|a| a.0);
                let arr = [it.next().unwrap(), it.next().unwrap(), it.next().unwrap()];
                self.fold(N::Tri(f, Box::new(arr), ws, w), Ty::from_w(w), nl)
            }
            "length" | "lum" => {
                simple(self)?;
                self.argc(name, pos, 1, 1)?;
                let (a, t, _) = self.num(&pos[0], name)?;
                if name == "lum" {
                    if t != Ty::V3 {
                        return self.e("lum expects an rgb colour");
                    }
                    return self.fold(N::Lum(Box::new(a)), Ty::F, LZ);
                }
                self.fold(N::Length(Box::new(a), t.w()), Ty::F, LZ)
            }
            "dot" => {
                simple(self)?;
                self.argc(name, pos, 2, 2)?;
                let (a, ta, _) = self.num(&pos[0], name)?;
                let (b, tb, _) = self.num(&pos[1], name)?;
                if ta != tb {
                    return self.e(format!(
                        "dot: different types ({}, {})",
                        ta.name(),
                        tb.name()
                    ));
                }
                self.fold(N::Dot(Box::new(a), Box::new(b), ta.w()), Ty::F, LZ)
            }
            "hash" => {
                self.argc(name, pos, 1, 1)?;
                let pr = self.params(name, pos, 1, named, &[("seed", 0.0)])?;
                let (a, t, _) = self.num(&pos[0], name)?;
                let s = self.next_seed(pr[0] as u32);
                self.fold(N::Hash(Box::new(a), t.w(), s), Ty::F, LZ)
            }
            "noise" | "perlin" | "fbm" | "ridged" => {
                self.argc(name, pos, 1, 4)?;
                let kind = match name {
                    "noise" => NK::Value,
                    "perlin" => NK::Perlin,
                    "fbm" => NK::Fbm,
                    _ => NK::Ridged,
                };
                let pr = if matches!(kind, NK::Fbm | NK::Ridged) {
                    self.params(
                        name,
                        pos,
                        1,
                        named,
                        &[("oct", 5.0), ("gain", 0.5), ("lac", 2.0), ("seed", 0.0)],
                    )?
                } else {
                    let p = self.params(name, pos, 1, named, &[("seed", 0.0)])?;
                    vec![1.0, 0.5, 2.0, p[0]]
                };
                let (p, t, l) = self.expr(&pos[0])?;
                let c = self.coord(p, t, &l, name)?;
                let s = self.next_seed(pr[3] as u32);
                Ok((
                    N::Noise(
                        Box::new(c),
                        kind,
                        (pr[0] as u32).clamp(1, 10),
                        pr[1],
                        pr[2],
                        s,
                    ),
                    Ty::F,
                    LZ,
                ))
            }
            "voronoi" => {
                self.argc(name, pos, 1, 3)?;
                let pr = self.params(name, pos, 1, named, &[("jitter", 1.0), ("seed", 0.0)])?;
                let (p, t, l) = self.expr(&pos[0])?;
                let c = self.coord(p, t, &l, name)?;
                let s = self.next_seed(pr[1] as u32);
                Ok((N::Vor(Box::new(c), pr[0].clamp(0.0, 1.0), s), Ty::Vor, LZ))
            }
            "warp" => {
                self.argc(name, pos, 1, 5)?;
                let pr = self.params(
                    name,
                    pos,
                    1,
                    named,
                    &[("amount", 0.3), ("oct", 3.0), ("freq", 1.0), ("seed", 0.0)],
                )?;
                let (p, t, l) = self.expr(&pos[0])?;
                if t != Ty::V2 {
                    return self.e(format!("warp expects a vec2 coordinate, got {}", t.name()));
                }
                let c = self.coord(p, t, &l, name)?;
                let s = self.next_seed(pr[3] as u32);
                // integer freq to stay periodic
                let fq = if self.tile {
                    pr[2].round().max(1.0)
                } else {
                    pr[2]
                };
                Ok((
                    N::Warp(Box::new(c), pr[0], (pr[1] as u32).clamp(1, 8), fq, s),
                    Ty::V2,
                    l,
                ))
            }
            "bricks" | "tiles" => {
                self.argc(name, pos, 1, 8)?;
                let spec: &[(&str, f32)] = if name == "bricks" {
                    &[
                        ("w", 2.0),
                        ("h", 1.0),
                        ("mortar", 0.06),
                        ("offset", 0.5),
                        ("jitter", 0.0),
                        ("bevel", 0.06),
                        ("seed", 0.0),
                    ]
                } else {
                    &[
                        ("w", 1.0),
                        ("h", 1.0),
                        ("mortar", 0.06),
                        ("offset", 0.0),
                        ("jitter", 0.0),
                        ("bevel", 0.06),
                        ("seed", 0.0),
                    ]
                };
                let pr = self.params(name, pos, 1, named, spec)?;
                let (p, t, l) = self.expr(&pos[0])?;
                if t != Ty::V2 {
                    return self.e(format!(
                        "{name} expects a vec2 coordinate, got {}",
                        t.name()
                    ));
                }
                let (w, h, off) = (pr[0].max(1e-3), pr[1].max(1e-3), pr[3]);
                let mut c = self.coord(p, t, &l, name)?;
                let mut per = [0i32; 2];
                if self.tile {
                    let (px, py) = (l[0][0].abs(), l[1][1].abs());
                    if px > 1e-4 {
                        let n = (px / w).round().max(1.0);
                        c.sc[0] = n * w / px;
                        per[0] = n as i32;
                    }
                    if py > 1e-4 {
                        let mut m = 1.0;
                        while m < 8.0 && ((off * m).fract() > 0.02 && (off * m).fract() < 0.98) {
                            m += 1.0;
                        }
                        let n = ((py / h / m).round().max(1.0)) * m;
                        c.sc[1] = n * h / py;
                        per[1] = n as i32;
                    }
                } else {
                    c.sc = [1.0, 1.0];
                }
                c.per = per;
                // scale of `.local` relative to uv (3rd row, read by text())
                let mut l = l;
                l[2] = [l[0][0].abs() * c.sc[0] / w, l[1][1].abs() * c.sc[1] / h];
                let s = self.next_seed(pr[6] as u32);
                let bp = BrkP {
                    w,
                    h,
                    mortar: pr[2],
                    offset: off,
                    jitter: pr[4].clamp(0.0, 1.0),
                    bevel: pr[5].max(0.0),
                    per,
                    seed: s,
                };
                Ok((N::Brk(Box::new(c), bp), Ty::Brk, l))
            }
            "grid" => {
                self.argc(name, pos, 1, 3)?;
                let mut consts = vec![];
                let (mut at, mut size) = ([0.0f32; 2], [1.0f32; 2]);
                for (n, e) in named {
                    if !matches!(n.as_str(), "at" | "size") {
                        consts.push((n.clone(), e.clone()));
                        continue;
                    }
                    let (a, t, _) = self.num(e, name)?;
                    let v = match (konst(&a), t) {
                        (Some(k), Ty::V2) => [k[0], k[1]],
                        (Some(k), Ty::F) if n == "size" => [k[0], k[0]],
                        _ => return self.e(format!("grid: '{n}' must be a constant vec2")),
                    };
                    if n == "at" {
                        at = v
                    } else {
                        size = v
                    }
                }
                let pr = self.params(name, pos, 1, &consts, &[("nx", 1.0), ("ny", 1.0)])?;
                let (p, t, mut l) = self.expr(&pos[0])?;
                if t != Ty::V2 {
                    return self.e(format!("grid expects a vec2 coordinate, got {}", t.name()));
                }
                let n = [
                    pr[0].round().clamp(1.0, 4096.0),
                    pr[1].round().clamp(1.0, 4096.0),
                ];
                let cell = [
                    (size[0] / n[0]).abs().max(1e-9),
                    (size[1] / n[1]).abs().max(1e-9),
                ];
                let g = GridP { at, cell, n };
                self.grids.push(g);
                // scale of `.local` relative to uv (3rd row, read by text())
                l[2] = [l[0][0].abs() / cell[0], l[1][1].abs() / cell[1]];
                Ok((
                    N::Grid(Box::new(p), g),
                    Ty::Grid(self.grids.len() as u16 - 1),
                    l,
                ))
            }
            "stripes" => {
                self.argc(name, pos, 1, 3)?;
                let pr = self.params(name, pos, 1, named, &[("width", 0.5), ("soft", 0.05)])?;
                let (a, t, _) = self.num(&pos[0], name)?;
                if t != Ty::F {
                    return self.e("stripes expects a float (e.g. stripes(pos.x*8))");
                }
                self.fold(N::Stripes(Box::new(a), pr[0], pr[1]), Ty::F, LZ)
            }
            "gauss" => {
                self.argc(name, pos, 0, 0)?;
                let pr = self.params(name, pos, 0, named, &[("seed", 0.0)])?;
                let s = self.next_seed(pr[0] as u32);
                Ok((N::Gauss(s), Ty::F, LZ))
            }
            "blur" => {
                self.argc(name, pos, 1, 2)?;
                let pr = self.params(name, pos, 1, named, &[("r", 0.01)])?;
                let (a, t, _) = self.num(&pos[0], name)?;
                let w = t.w();
                let k = self.blurs.len() as u16;
                self.blurs.push(BlurPass {
                    stmt: self.out.len(),
                    node: a,
                    w,
                    // fraction of the texture: beyond 1 nothing changes, only the cost grows
                    radius: if pr[0].is_nan() {
                        0.0
                    } else {
                        pr[0].clamp(0.0, 1.0)
                    },
                });
                Ok((N::Blur(k, w), t, LZ))
            }
            "sel" => {
                simple(self)?;
                if pos.len() < 2 {
                    return self.e("sel(i, a0, a1, ...) expects an index and at least one choice");
                }
                let (i, ti, _) = self.num(&pos[0], name)?;
                if ti != Ty::F {
                    return self.e(format!("sel: the index must be a float, got {}", ti.name()));
                }
                let mut opts = vec![];
                let mut w = 1u8;
                for e in &pos[1..] {
                    let (a, t, _) = self.num(e, name)?;
                    if t.w() != 1 && w != 1 && t.w() != w {
                        return self.e("sel: choices must have the same type (or be floats)");
                    }
                    w = w.max(t.w());
                    opts.push((a, t.w()));
                }
                self.fold(N::Sel(Box::new(i), opts, w), Ty::from_w(w), LZ)
            }
            "text" => self.text(pos, named),
            "rand" => {
                self.argc(name, pos, 0, 2)?;
                let pr = self.params(name, pos, 0, named, &[("a", 0.0), ("b", 1.0)])?;
                let s = self.next_seed(0);
                let mut c = Z;
                c[0] = pr[0] + (pr[1] - pr[0]) * noise::u01(s);
                Ok((N::Const(c), Ty::F, LZ))
            }
            "pick" => {
                simple(self)?;
                if pos.is_empty() {
                    return self.e("pick expects at least one argument");
                }
                let s = self.next_seed(0);
                let i = ((noise::u01(s) * pos.len() as f32) as usize).min(pos.len() - 1);
                // every choice is compiled to keep the seed sequence stable
                let mut chosen = None;
                for (j, e) in pos.iter().enumerate() {
                    let r = self.expr(e)?;
                    if j == i {
                        chosen = Some(r);
                    }
                }
                Ok(chosen.unwrap())
            }
            _ => {
                if let Some(d) = self.defs.get(name).cloned() {
                    return self.call_def(&d, pos, named);
                }
                let cands = FUNCS
                    .iter()
                    .copied()
                    .chain(self.defs.keys().map(|s| s.as_str()));
                let hint = suggest(name, cands);
                self.e(format!("unknown function '{name}'{hint}"))
            }
        }
    }
}

fn sel_idx(i: f32, n: usize) -> usize {
    if i.is_finite() {
        (i.floor().max(0.0) as usize).min(n - 1)
    } else {
        0
    }
}

fn int_text(v: f32) -> String {
    format!("{}", v.round() as i64)
}

impl Cx {
    /// Stores a per-pixel value in a hidden slot (evaluated once, read afterwards).
    fn let_slot(&mut self, n: N) -> Result<u16, Error> {
        if let N::Slot(s) = n {
            return Ok(s);
        }
        if self.nslots >= MAX_SLOTS {
            return self.e("program too large after expansion (too many slots)");
        }
        let slot = self.nslots;
        self.nslots += 1;
        self.out.push((slot, n));
        Ok(slot)
    }

    fn is_str(&self, e: &Expr) -> bool {
        self.is_str_d(e, 0)
    }

    /// `e` is a string: literal, string variable, `sel` with a string choice, or a call of a
    /// def whose body is one (a parameter counting as a string when its argument is).
    fn is_str_d(&self, e: &Expr, depth: usize) -> bool {
        match e {
            Expr::Str(_) => true,
            Expr::Var(v) => self.strs.contains_key(v),
            Expr::Call(f, pos, _) if f == "sel" => {
                pos.iter().skip(1).any(|a| self.is_str_d(a, depth))
            }
            Expr::Call(f, pos, named) if depth < MAX_DEF_NESTING => {
                let Some(d) = self.defs.get(f) else {
                    return false;
                };
                let arg_str = |p: &str| {
                    let i = d.params.iter().position(|q| q.0 == p);
                    let a = i.and_then(|i| {
                        pos.get(i)
                            .or_else(|| named.iter().find(|n| n.0 == p).map(|n| &n.1))
                            .or(d.params[i].1.as_ref())
                    });
                    a.is_some_and(|a| self.is_str_d(a, depth + 1))
                };
                fn body_str(
                    cx: &Cx,
                    b: &Expr,
                    arg_str: &dyn Fn(&str) -> bool,
                    depth: usize,
                ) -> bool {
                    match b {
                        Expr::Var(v) if arg_str(v) => true,
                        Expr::Call(f, pos, _) if f == "sel" => {
                            pos.iter().skip(1).any(|a| body_str(cx, a, arg_str, depth))
                        }
                        _ => cx.is_str_d(b, depth + 1),
                    }
                }
                body_str(self, &d.body, &arg_str, depth)
            }
            _ => false,
        }
    }

    /// String expression: literal, string variable, or `sel(i, "a", "b", ...)` (constant
    /// index: chosen now; otherwise chosen per pixel in text()).
    fn str_val(&mut self, e: &Expr) -> Result<Option<StrV>, Error> {
        match e {
            Expr::Str(s) => Ok(Some(StrV::One(s.clone()))),
            Expr::Var(v) => Ok(self.strs.get(v).cloned()),
            Expr::Call(f, pos, named) if f != "sel" && self.is_str(e) => {
                let Some(d) = self.defs.get(f).cloned() else {
                    return Ok(None);
                };
                self.call_def_with(&d, pos, named, |cx, b| cx.str_val(b))
            }
            Expr::Call(f, pos, named) if f == "sel" && named.is_empty() && self.is_str(e) => {
                let mut opts = vec![];
                for a in &pos[1..] {
                    match self.str_val(a)? {
                        Some(StrV::One(s)) => opts.push(s),
                        Some(StrV::Pick(..)) => {
                            return self.e("sel: a choice cannot be a per-pixel string");
                        }
                        None => {
                            let (n, t, _) = self.expr(a)?;
                            match (konst(&n), t) {
                                (Some(k), Ty::F) => opts.push(int_text(k[0])),
                                _ => {
                                    return self.e(
                                        "sel: with strings, the other choices must be strings or numeric constants",
                                    );
                                }
                            }
                        }
                    }
                }
                let (i, ti, _) = self.num(&pos[0], "sel")?;
                if ti != Ty::F {
                    return self.e(format!("sel: the index must be a float, got {}", ti.name()));
                }
                if let Some(k) = konst(&i) {
                    let k = sel_idx(k[0], opts.len());
                    return Ok(Some(StrV::One(opts.swap_remove(k))));
                }
                Ok(Some(StrV::Pick(self.let_slot(i)?, opts)))
            }
            _ => Ok(None),
        }
    }

    fn bind(&mut self, name: &str, b: Bound) -> (Option<Var>, Option<StrV>) {
        let old = (self.vars.remove(name), self.strs.remove(name));
        match b {
            Bound::V(v) => {
                self.vars.insert(name.to_string(), v);
            }
            Bound::S(s) => {
                self.strs.insert(name.to_string(), s);
            }
        }
        old
    }

    fn unbind(&mut self, name: &str, old: (Option<Var>, Option<StrV>)) {
        self.vars.remove(name);
        self.strs.remove(name);
        if let Some(v) = old.0 {
            self.vars.insert(name.to_string(), v);
        }
        if let Some(s) = old.1 {
            self.strs.insert(name.to_string(), s);
        }
    }

    /// Def argument, compiled once: constant, string, or hidden slot.
    fn arg(&mut self, e: &Expr) -> Result<Bound, Error> {
        if let Some(s) = self.str_val(e)? {
            return Ok(Bound::S(s));
        }
        let (n, ty, lin) = self.expr(e)?;
        let k = konst(&n);
        let slot = if k.is_some() { 0 } else { self.let_slot(n)? };
        Ok(Bound::V(Var { slot, ty, lin, k }))
    }

    /// Call of a user function: arguments bound, then the body compiled in place.
    fn call_def(&mut self, d: &Def, pos: &[Expr], named: &[(String, Expr)]) -> R {
        self.call_def_with(d, pos, named, |cx, b| cx.expr(b))
    }

    /// Binds the arguments of `d`, then compiles its body with `body`.
    fn call_def_with<T>(
        &mut self,
        d: &Def,
        pos: &[Expr],
        named: &[(String, Expr)],
        body: impl FnOnce(&mut Self, &Expr) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let name = &d.name;
        if self.stack.iter().any(|n| n == name) {
            return self.e(format!("def {name}: recursion is not allowed"));
        }
        if self.stack.len() >= MAX_DEF_NESTING {
            return self.e(format!(
                "def {name}: calls nested too deeply (more than {MAX_DEF_NESTING} defs)"
            ));
        }
        if pos.len() > d.params.len() {
            return self.e(format!(
                "{name}(): too many arguments ({} max)",
                d.params.len()
            ));
        }
        let mut vals: Vec<Option<Bound>> = d.params.iter().map(|_| None).collect();
        for (i, e) in pos.iter().enumerate() {
            vals[i] = Some(self.arg(e)?);
        }
        for (n, e) in named {
            let Some(i) = d.params.iter().position(|q| &q.0 == n) else {
                let list: Vec<&str> = d.params.iter().map(|q| q.0.as_str()).collect();
                return self.e(format!(
                    "{name}(): unknown argument '{n}' (valid: {})",
                    list.join(", ")
                ));
            };
            if vals[i].is_some() {
                return self.e(format!("{name}(): argument '{n}' given twice"));
            }
            vals[i] = Some(self.arg(e)?);
        }
        let line = self.line;
        self.stack.push(name.clone());
        let mut saved = vec![];
        let mut r: Result<(), Error> = Ok(());
        // defaults are evaluated after the previous parameters are bound
        for ((pn, dflt), v) in d.params.iter().zip(vals) {
            let b = match (v, dflt) {
                (Some(b), _) => Ok(b),
                (None, Some(e)) => self.arg(e),
                (None, None) => self.e(format!("{name}(): missing argument '{pn}'")),
            };
            match b {
                Ok(b) => saved.push((pn, self.bind(pn, b))),
                Err(e) => {
                    r = Err(e);
                    break;
                }
            }
        }
        let r = r.and_then(|_| {
            self.line = d.line;
            body(self, &d.body)
        });
        self.line = line;
        self.stack.pop();
        for (pn, old) in saved.into_iter().rev() {
            self.unbind(pn, old);
        }
        r.map_err(|mut e| {
            if e.line == d.line && d.line != line {
                e.msg = format!("{} (in {name}(), called at line {line})", e.msg);
            }
            e
        })
    }

    /// sum/prod/min/max(i, a..b, expr): unrolled at compile time, i constant per iteration.
    fn reduce(&mut self, name: &str, pos: &[Expr]) -> R {
        let (Expr::Var(v), Expr::Range(a, b)) = (&pos[0], &pos[1]) else {
            return self.e(format!(
                "{name}(i, a..b, expression): the 1st argument is the index name"
            ));
        };
        if matches!(v.as_str(), "uv" | "pos") {
            return self.e(format!("'{v}' is reserved, pick another index name"));
        }
        let bound = |cx: &mut Cx, e: &Expr| -> Result<i64, Error> {
            let (n, t, _) = cx.expr(e)?;
            match (konst(&n), t) {
                (Some(k), Ty::F) if k[0].is_finite() => Ok(k[0].round() as i64),
                _ => cx.e(format!("{name}: the bounds a..b must be constants")),
            }
        };
        let (lo, hi) = (bound(self, a)?, bound(self, b)?);
        if hi <= lo {
            return self.e(format!("{name}: empty range {lo}..{hi} (b excluded)"));
        }
        self.unrolled = self.unrolled.saturating_add((hi - lo).min(1 << 20) as u32);
        if hi - lo > 256 || self.unrolled > MAX_UNROLL {
            return self.e(format!(
                "{name}: too many iterations (256 max per reduction, {MAX_UNROLL} in total)"
            ));
        }
        let f = match name {
            "sum" => F2::Add,
            "prod" => F2::Mul,
            "max" => F2::Max,
            _ => F2::Min,
        };
        let mut acc: Option<(N, Ty, Lin)> = None;
        for i in lo..hi {
            let mut c = Z;
            c[0] = i as f32;
            let var = Var {
                slot: 0,
                ty: Ty::F,
                lin: LZ,
                k: Some(c),
            };
            let old = self.bind(v, Bound::V(var));
            let r = self.num(&pos[2], name);
            self.unbind(v, old);
            let r = r?;
            acc = Some(match acc {
                None => r,
                Some(a) => {
                    let mut x = self.bin(f, a, r)?;
                    x.2 = LZ;
                    x
                }
            });
        }
        Ok(acc.unwrap())
    }
}

impl Cx {
    /// text(s, at=vec(0.5,0.5), size=0.2, rot=0, align=0, aspect=1, weight=0.12, font=0, p=uv,
    /// fit=vec(w,h), fit_ref="00")
    fn text(&mut self, pos: &[Expr], named: &[(String, Expr)]) -> R {
        self.argc("text", pos, 1, 1)?;
        let mut consts = vec![];
        let (mut p, mut at) = (None, None);
        let (mut fit, mut rot, mut rot_k) = (None, None, 0.0f32);
        let mut fit_ref = None;
        for (n, e) in named {
            match n.as_str() {
                "fit_ref" => {
                    fit_ref = Some(match self.str_val(e)? {
                        Some(StrV::One(s)) => s,
                        Some(StrV::Pick(..)) => {
                            return self.e("text: 'fit_ref' must be a constant string");
                        }
                        None => {
                            let (a, t, _) = self.num(e, "text")?;
                            match (konst(&a), t) {
                                (Some(k), Ty::F) => int_text(k[0]),
                                _ => return self.e("text: 'fit_ref' must be a constant string"),
                            }
                        }
                    });
                }
                "fit" | "rot" => {
                    let (a, t, _) = self.num(e, "text")?;
                    if t == Ty::V3 || (n == "rot" && t != Ty::F) {
                        return self.e(format!(
                            "text: '{n}' must be a {}, got {}",
                            if n == "rot" { "float" } else { "vec2 or float" },
                            t.name()
                        ));
                    }
                    match (n.as_str(), konst(&a)) {
                        ("fit", _) => fit = Some((a, t.w())),
                        (_, Some(k)) => rot_k = k[0],
                        _ => rot = Some(a),
                    }
                }
                "p" | "at" => {
                    let (a, t, l) = self.num(e, "text")?;
                    if t != Ty::V2 {
                        return self.e(format!("text: '{n}' must be a vec2, got {}", t.name()));
                    }
                    if n == "p" {
                        p = Some((a, l))
                    } else {
                        at = Some(a)
                    }
                }
                _ => consts.push((n.clone(), e.clone())),
            }
        }
        let pr = self.params(
            "text",
            &[],
            0,
            &consts,
            &[
                ("size", 0.2),
                ("rot", 0.0),
                ("align", 0.0),
                ("aspect", 1.0),
                ("weight", 0.12),
                ("font", 0.0),
            ],
        )?;
        let (size, weight) = (pr[0].abs().max(1e-5), pr[4].clamp(0.01, 0.6));
        let gap = font::GAP + weight * font::CAP;
        let f = font::font();
        let fixed = |s: &str| {
            let (items, w) = f.layout(s, gap);
            TextSrc::Fixed(items, w)
        };
        let src = match (self.str_val(&pos[0])?, &pos[0]) {
            (Some(StrV::One(s)), _) => fixed(&s),
            (Some(StrV::Pick(slot, opts)), _) => TextSrc::Pick(
                N::Slot(slot),
                opts.iter().map(|s| f.layout(s, gap)).collect(),
            ),
            (None, e) => {
                let (n, t, _) = self.num(e, "text")?;
                if t != Ty::F {
                    return self.e(format!(
                        "text: the 1st argument is a string or a number, got {}",
                        t.name()
                    ));
                }
                match konst(&n) {
                    Some(k) => fixed(&int_text(k[0])),
                    None => TextSrc::Num(n),
                }
            }
        };
        let half = {
            let mut c = Z;
            c[0] = 0.5;
            c[1] = 0.5;
            N::Const(c)
        };
        let (p, lp) = p.unwrap_or((N::Uv, [[1.0, 0.0], [0.0, 1.0], [0.0; 2]]));
        // footprint of a pixel in the space of `p`: known derivative (uv, pos*k), else the
        // scale of `.local`, else assume p = uv
        let mut foot = [lp[0][0].hypot(lp[0][1]), lp[1][0].hypot(lp[1][1])];
        if foot[0] <= 0.0 || foot[1] <= 0.0 {
            foot = lp[2];
        }
        if foot[0] <= 0.0 || foot[1] <= 0.0 {
            foot = [1.0, 1.0];
        }
        // with `fit` and no `size`, only the box sets the size
        let k = if fit.is_some() && !consts.iter().any(|c| c.0 == "size") {
            0.0
        } else {
            font::CAP / size
        };
        let aspect = if pr[3] > 0.0 { pr[3] } else { 1.0 };
        let r = (pr[1] + rot_k).to_radians();
        self.has_text = true;
        Ok((
            N::Text(Box::new(TextN {
                src,
                p,
                at: at.unwrap_or(half),
                k,
                cs: [r.cos(), r.sin()],
                rot,
                fit,
                fit_w: fit_ref.map_or(0.0, |s| f.layout(&s, gap).1),
                aspect,
                hw: 0.5 * weight * font::CAP,
                gap,
                align: pr[2].clamp(-1.0, 1.0),
                slant: if pr[5] >= 0.5 { 0.2 } else { 0.0 },
                px: (foot[0] * aspect).max(foot[1]),
            })),
            Ty::F,
            LZ,
        ))
    }
}

fn pure_const(n: &N) -> bool {
    match n {
        N::Const(_) => true,
        N::Slot(_)
        | N::Uv
        | N::Pos(_)
        | N::Noise(..)
        | N::Vor(..)
        | N::Brk(..)
        | N::Warp(..)
        | N::Gauss(_)
        | N::Text(_)
        | N::Blur(..) => false,
        N::Sel(i, o, _) => pure_const(i) && o.iter().all(|x| pure_const(&x.0)),
        N::Un(_, a, _)
        | N::Swz(a, ..)
        | N::Length(a, _)
        | N::Lum(a)
        | N::Hash(a, ..)
        | N::Grid(a, _)
        | N::Stripes(a, ..) => pure_const(a),
        N::Bi(_, a, b, ..) | N::Dot(a, b, _) => pure_const(a) && pure_const(b),
        N::Tri(_, a, ..) => a.iter().all(pure_const),
        N::Gather(v) => v.iter().all(|x| pure_const(&x.0)),
    }
}

// ---------------------------------------------------------------- evaluation

pub struct Buf {
    pub res: usize,
    pub ch: usize,
    pub data: Vec<f32>,
    /// Smallest text cap height (fraction of the image side) blurred into the buffer, +inf if
    /// none: reading the buffer carries it like a variable (see [`Ctx::ink`]).
    pub text: f32,
}

impl Buf {
    fn sample(&self, uv: [f32; 2], tile: bool) -> V {
        let r = self.res as f32;
        let (fx, fy) = (uv[0] * r - 0.5, uv[1] * r - 0.5);
        let (x0, y0) = (fx.floor(), fy.floor());
        let (tx, ty) = (fx - x0, fy - y0);
        let n = self.res as i32;
        let idx = |x: i32, y: i32| -> usize {
            let (x, y) = if tile {
                (x.rem_euclid(n), y.rem_euclid(n))
            } else {
                (x.clamp(0, n - 1), y.clamp(0, n - 1))
            };
            (y as usize * self.res + x as usize) * self.ch
        };
        let (x0, y0) = (x0 as i32, y0 as i32);
        let (a, b, c, d) = (
            idx(x0, y0),
            idx(x0 + 1, y0),
            idx(x0, y0 + 1),
            idx(x0 + 1, y0 + 1),
        );
        let mut o = Z;
        for (k, ok) in o[..self.ch].iter_mut().enumerate() {
            let top = self.data[a + k] * (1.0 - tx) + self.data[b + k] * tx;
            let bot = self.data[c + k] * (1.0 - tx) + self.data[d + k] * tx;
            *ok = top * (1.0 - ty) + bot * ty;
        }
        o
    }
}

pub struct Ctx<'a> {
    pub uv: [f32; 2],
    pub px: [u32; 2],
    pub slots: &'a [Cell<V>],
    pub blurs: &'a [Buf],
    pub res: u32,
    pub tile: bool,
    /// Smallest cap height (fraction of the image side) of the text whose ink the expression
    /// being evaluated can show, +inf if none. Text multiplied by 0, or on the unused side of
    /// a `mix`, is dropped, so a masked-out label does not trip the legibility guard.
    pub ink: &'a Cell<f32>,
    /// Same, per slot, for the value each variable holds (read like the slot).
    pub taint: &'a [Cell<f32>],
    /// On-demand slots (see [`Compiled::lazy`]); `None` while folding constants.
    pub lazy: Option<Lazy<'a>>,
}

/// State of the on-demand slots of one sample: a slot is computed when `done` holds the
/// current `pass` (each evaluation pass over a sample has its own number).
#[derive(Clone, Copy)]
pub struct Lazy<'a> {
    pub c: &'a Compiled,
    pub done: &'a [Cell<u32>],
    pub pass: u32,
}

/// Computes on-demand slot `i` for the current pass, like its statement would in order.
#[cold]
fn force<const T: bool>(i: usize, l: Lazy, x: &Ctx) {
    let k = l.c.slot_stmt[i] as usize;
    let node = &l.c.stmts[k].1;
    if T && l.c.stmt_text[k] {
        let (v, t) = ev_ink(node, x);
        x.slots[i].set(v);
        x.taint[i].set(t);
    } else {
        x.slots[i].set(ev(node, x));
        x.taint[i].set(f32::INFINITY);
    }
    l.done[i].set(l.pass);
}

/// Evaluates `n` and returns its value with the smallest text it shows (see [`Ctx::ink`]),
/// leaving `x.ink` as it was.
fn ev_ink(n: &N, x: &Ctx) -> (V, f32) {
    let outer = x.ink.replace(f32::INFINITY);
    let v = ev_t::<true>(n, x);
    (v, x.ink.replace(outer))
}

/// Adds `t` to the text shown by the expression being evaluated.
fn show(x: &Ctx, t: f32) {
    if t < x.ink.get() {
        x.ink.set(t);
    }
}

/// Components `0..w` of `v` (broadcast width `wv`) are all exactly `k`.
fn all_eq(v: &V, wv: u8, w: u8, k: f32) -> bool {
    (0..w as usize).all(|i| bc(v, wv, i) == k)
}

#[inline]
fn bc(v: &V, w: u8, i: usize) -> f32 {
    v[if w == 1 { 0 } else { i }]
}

fn coord(c: &Coord, x: &Ctx) -> (f32, f32) {
    let p = ev(&c.p, x);
    let y = if c.pw == 1 { 0.0 } else { p[1] };
    (p[0] * c.sc[0], y * c.sc[1])
}

/// Value of `n` at the pixel.
pub fn ev(n: &N, x: &Ctx) -> V {
    ev_t::<false>(n, x)
}

/// Value of `n` at the pixel, adding the text it shows to `x.ink` (see [`Ctx::ink`]).
pub fn ev_text(n: &N, x: &Ctx) -> V {
    ev_t::<true>(n, x)
}

/// Value of `n`; with `T`, tracks the text it shows in `x.ink` (see [`Ctx::ink`]). Without,
/// `x.ink` only notes the text drawn, visible or not: the render then knows whether a sample
/// needs the tracking pass. Only statements that may show text are tracked
/// (see [`Compiled::stmt_text`]).
fn ev_t<const T: bool>(n: &N, x: &Ctx) -> V {
    match n {
        N::Const(v) => *v,
        N::Slot(s) => {
            let i = *s as usize;
            if let Some(l) = x.lazy {
                if l.c.lazy[i] && l.done[i].get() != l.pass {
                    force::<T>(i, l, x);
                }
            }
            if T {
                show(x, x.taint[i].get());
            }
            x.slots[i].get()
        }
        N::Uv => {
            let mut o = Z;
            o[0] = x.uv[0];
            o[1] = x.uv[1];
            o
        }
        N::Pos(s) => {
            let mut o = Z;
            o[0] = x.uv[0] * s;
            o[1] = x.uv[1] * s;
            o
        }
        N::Un(f, a, w) => {
            let a = ev_t::<T>(a, x);
            let mut o = Z;
            for i in 0..*w as usize {
                let v = a[i];
                o[i] = match f {
                    F1::Fract => v - v.floor(),
                    F1::Floor => v.floor(),
                    F1::Abs => v.abs(),
                    F1::Sin => v.sin(),
                    F1::Cos => v.cos(),
                    F1::Sqrt => v.max(0.0).sqrt(),
                    F1::Neg => -v,
                };
            }
            o
        }
        N::Bi(F2::Mul, a, b, wa, wb, w) if T => {
            // a factor that is 0 hides the text drawn by the other one
            let ((a, ta), (b, tb)) = (ev_ink(a, x), ev_ink(b, x));
            if !all_eq(&b, *wb, *w, 0.0) {
                show(x, ta);
            }
            if !all_eq(&a, *wa, *w, 0.0) {
                show(x, tb);
            }
            let mut o = Z;
            for (i, oi) in o[..*w as usize].iter_mut().enumerate() {
                *oi = bc(&a, *wa, i) * bc(&b, *wb, i);
            }
            o
        }
        N::Bi(f, a, b, wa, wb, w) => {
            let (a, b) = (ev_t::<T>(a, x), ev_t::<T>(b, x));
            let mut o = Z;
            for (i, oi) in o[..*w as usize].iter_mut().enumerate() {
                let (p, q) = (bc(&a, *wa, i), bc(&b, *wb, i));
                *oi = match f {
                    F2::Add => p + q,
                    F2::Sub => p - q,
                    F2::Mul => p * q,
                    F2::Div => {
                        if q == 0.0 {
                            0.0
                        } else {
                            p / q
                        }
                    }
                    // integer exponent: exact sign ((-2)^3 = -8); otherwise base clamped to 0
                    F2::Pow if q.fract() == 0.0 && q.abs() <= 64.0 => p.powi(q as i32),
                    F2::Pow => p.max(0.0).powf(q),
                    F2::Lt => (p < q) as u8 as f32,
                    F2::Gt => (p > q) as u8 as f32,
                    F2::Le => (p <= q) as u8 as f32,
                    F2::Ge => (p >= q) as u8 as f32,
                    F2::Min => p.min(q),
                    F2::Max => p.max(q),
                    F2::Step => (q >= p) as u8 as f32,
                    F2::Atan2 => p.atan2(q),
                    F2::Mod => {
                        if q == 0.0 {
                            0.0
                        } else {
                            p - q * (p / q).floor()
                        }
                    }
                    F2::Poster => {
                        let n = q.max(2.0) - 1.0;
                        (p.clamp(0.0, 1.0) * n).round() / n
                    }
                };
            }
            o
        }
        N::Tri(F3::Mix, args, ws, w) if T => {
            // mix(a, b, t): t = 0 hides b, t = 1 hides a, a = b hides t
            let ((a, ta), (b, tb), (t, tt)) = (
                ev_ink(&args[0], x),
                ev_ink(&args[1], x),
                ev_ink(&args[2], x),
            );
            let mut o = Z;
            let mut same = true;
            for (i, oi) in o[..*w as usize].iter_mut().enumerate() {
                let (p, q, r) = (bc(&a, ws[0], i), bc(&b, ws[1], i), bc(&t, ws[2], i));
                same &= p == q;
                *oi = p + (q - p) * r;
            }
            if !all_eq(&t, ws[2], *w, 1.0) {
                show(x, ta);
            }
            if !all_eq(&t, ws[2], *w, 0.0) {
                show(x, tb);
            }
            if !same {
                show(x, tt);
            }
            o
        }
        N::Tri(f, args, ws, w) => {
            let (a, b, c) = (
                ev_t::<T>(&args[0], x),
                ev_t::<T>(&args[1], x),
                ev_t::<T>(&args[2], x),
            );
            let mut o = Z;
            for (i, oi) in o[..*w as usize].iter_mut().enumerate() {
                let (p, q, r) = (bc(&a, ws[0], i), bc(&b, ws[1], i), bc(&c, ws[2], i));
                *oi = match f {
                    F3::Mix => p + (q - p) * r,
                    F3::Clamp => p.max(q).min(r),
                    F3::Smooth => {
                        let t = if r == q {
                            (r >= q) as u8 as f32
                        } else {
                            ((r - p) / (q - p)).clamp(0.0, 1.0)
                        };
                        let t = if q == p { (r >= p) as u8 as f32 } else { t };
                        t * t * (3.0 - 2.0 * t)
                    }
                };
            }
            o
        }
        N::Gather(parts) => {
            let mut o = Z;
            let mut k = 0;
            for (p, w) in parts {
                let v = ev_t::<T>(p, x);
                for &vi in &v[..*w as usize] {
                    if k < 8 {
                        o[k] = vi;
                    }
                    k += 1;
                }
            }
            o
        }
        N::Swz(a, idx, w) => {
            let a = ev_t::<T>(a, x);
            let mut o = Z;
            for i in 0..*w as usize {
                o[i] = a[idx[i] as usize];
            }
            o
        }
        N::Length(a, w) => {
            let a = ev_t::<T>(a, x);
            let mut o = Z;
            o[0] = (0..*w as usize).map(|i| a[i] * a[i]).sum::<f32>().sqrt();
            o
        }
        N::Dot(a, b, w) => {
            let (a, b) = (ev_t::<T>(a, x), ev_t::<T>(b, x));
            let mut o = Z;
            o[0] = (0..*w as usize).map(|i| a[i] * b[i]).sum();
            o
        }
        N::Lum(a) => {
            let a = ev_t::<T>(a, x);
            let mut o = Z;
            o[0] = 0.2126 * a[0] + 0.7152 * a[1] + 0.0722 * a[2];
            o
        }
        N::Hash(a, w, s) => {
            let a = ev_t::<T>(a, x);
            let mut h = *s;
            for ai in &a[..*w as usize] {
                h = noise::hash_u32(h ^ ai.to_bits());
            }
            let mut o = Z;
            o[0] = noise::u01(h);
            o
        }
        N::Noise(c, k, oct, gain, lac, s) => {
            let (px, py) = coord(c, x);
            let mut o = Z;
            o[0] = match k {
                NK::Value => noise::value(px, py, c.per, *s),
                NK::Perlin => noise::perlin(px, py, c.per, *s),
                NK::Fbm => noise::fbm(px, py, c.per, *s, *oct, *gain, *lac),
                NK::Ridged => noise::ridged(px, py, c.per, *s, *oct, *gain, *lac),
            };
            o
        }
        N::Vor(c, jit, s) => {
            let (px, py) = coord(c, x);
            let v = noise::voronoi(px, py, c.per, *s, *jit);
            [
                v.f1,
                v.f2,
                v.edge,
                v.id,
                v.cx / c.sc[0],
                v.cy / c.sc[1],
                0.0,
                0.0,
            ]
        }
        N::Brk(c, bp) => {
            let (px, py) = coord(c, x);
            let b = noise::bricks(px, py, bp);
            [b.mask, b.id, b.edge, b.lx, b.ly, b.col, b.row, 0.0]
        }
        N::Grid(p, g) => {
            let p = ev_t::<T>(p, x);
            let (u, v) = ((p[0] - g.at[0]) / g.cell[0], (p[1] - g.at[1]) / g.cell[1]);
            let (i, j) = (u.floor(), v.floor());
            if i >= 0.0 && i < g.n[0] && j >= 0.0 && j < g.n[1] {
                let (lx, ly) = (u - i, v - j);
                let line = (lx.min(1.0 - lx) * g.cell[0]).min(ly.min(1.0 - ly) * g.cell[1]);
                let (cx, cy) = (
                    g.at[0] + (i + 0.5) * g.cell[0],
                    g.at[1] + (j + 0.5) * g.cell[1],
                );
                [i, j, j * g.n[0] + i, lx, ly, line, cx, cy]
            } else {
                // outside: distance to the rectangle (the frame keeps its full thickness),
                // `.local` and `.center` far away so that a text() draws nothing there
                let dx = (-u).max(u - g.n[0]).max(0.0) * g.cell[0];
                let dy = (-v).max(v - g.n[1]).max(0.0) * g.cell[1];
                [-1.0, -1.0, -1.0, -9.0, -9.0, dx.hypot(dy), 1e9, 1e9]
            }
        }
        N::Warp(c, amount, oct, fq, s) => {
            let p = ev_t::<T>(&c.p, x);
            let (qx, qy) = (p[0] * c.sc[0] * fq, p[1] * c.sc[1] * fq);
            let per = [c.per[0] * *fq as i32, c.per[1] * *fq as i32];
            let dx = noise::fbm(qx, qy, per, *s, *oct, 0.5, 2.0) - 0.5;
            let dy = noise::fbm(qx, qy, per, s.wrapping_add(0x9e37), *oct, 0.5, 2.0) - 0.5;
            let mut o = Z;
            o[0] = p[0] + dx * 2.0 * amount;
            o[1] = p[1] + dy * 2.0 * amount;
            o
        }
        N::Stripes(a, w, soft) => {
            let a = ev_t::<T>(a, x);
            let mut o = Z;
            o[0] = noise::stripes(a[0], *w, *soft);
            o
        }
        N::Gauss(s) => {
            let mut o = Z;
            o[0] = noise::gauss(x.px[0], x.px[1], *s);
            o
        }
        N::Blur(k, _) => {
            let b = &x.blurs[*k as usize];
            if T {
                show(x, b.text);
            }
            b.sample(x.uv, x.tile)
        }
        N::Sel(i, opts, w) => {
            let (n, wn) = &opts[sel_idx(ev_t::<T>(i, x)[0], opts.len())];
            let v = ev_t::<T>(n, x);
            if *wn == 1 && *w > 1 {
                let mut o = Z;
                o[..*w as usize].fill(v[0]);
                o
            } else {
                v
            }
        }
        N::Text(t) => {
            let mut o = Z;
            let (m, frac) = text_mask(t, x);
            show(x, frac);
            o[0] = m;
            o
        }
    }
}

/// 0..1 mask of a text: distance to the nearest stroke, smoothed over ~1 pixel.
/// Ink coverage of text `t` at the pixel, and its cap height as a fraction of the image side
/// (+inf without ink).
fn text_mask(t: &TextN, x: &Ctx) -> (f32, f32) {
    let f = font::font();
    let mut num = [(0u16, 0.0f32); 9];
    let (items, w): (&[font::Placed], f32) = match &t.src {
        TextSrc::Fixed(items, w) => (items, *w),
        TextSrc::Pick(i, opts) => {
            let o = &opts[sel_idx(ev(i, x)[0], opts.len())];
            (&o.0, o.1)
        }
        TextSrc::Num(n) => {
            // rounded integer, digits placed on the stack
            let v = ev(n, x)[0];
            if !v.is_finite() {
                return (0.0, f32::INFINITY);
            }
            let i = (v.round() as i64).clamp(-9_999_999, 99_999_999);
            let mut digs = [0u16; 9];
            let mut nd = 0;
            let mut m = i.unsigned_abs();
            loop {
                digs[nd] = f.digits[(m % 10) as usize];
                nd += 1;
                m /= 10;
                if m == 0 {
                    break;
                }
            }
            if i < 0 {
                digs[nd] = f.minus;
                nd += 1;
            }
            let mut w = 0.0;
            for (k, it) in num[..nd].iter_mut().enumerate() {
                let g = digs[nd - 1 - k];
                *it = (g, w);
                w += f.glyphs[g as usize].w + t.gap;
            }
            (&num[..nd], w - t.gap)
        }
    };
    if items.is_empty() {
        return (0.0, f32::INFINITY);
    }
    let cs = match &t.rot {
        Some(r) => {
            let r = ev(r, x)[0].to_radians();
            [r.cos(), r.sin()]
        }
        None => t.cs,
    };
    let mut k = t.k;
    if let Some((fit, fw)) = &t.fit {
        // bounding box of the rotated text (strokes included) scaled into the `fit` box
        let v = ev(fit, x);
        let (bw, bh) = (v[0].abs() * t.aspect, bc(&v, *fw, 1).abs());
        let (tw, th) = (w.max(t.fit_w) + 2.0 * t.hw, font::CAP + 2.0 * t.hw);
        let (c, s) = (cs[0].abs(), cs[1].abs());
        let kf = ((tw * c + th * s) / bw).max((tw * s + th * c) / bh);
        if !kf.is_finite() {
            return (0.0, f32::INFINITY);
        }
        k = k.max(kf);
    }
    let (p, a) = (ev(&t.p, x), ev(&t.at, x));
    // text frame: aspect, then inverse rotation, y up, font units
    let (dx, dy) = ((p[0] - a[0]) * t.aspect, a[1] - p[1]);
    let gy = (cs[0] * dy - cs[1] * dx) * k + 0.5 * font::CAP;
    let px = k * t.px / x.res as f32;
    let reach = t.hw + px;
    if !(font::Y_MIN - reach..=font::Y_MAX + reach).contains(&gy) {
        return (0.0, f32::INFINITY);
    }
    let gx = (cs[0] * dx + cs[1] * dy) * k - t.slant * (gy - 0.5 * font::CAP)
        + 0.5 * w * (t.align + 1.0);
    if gx < -reach - 2.0 || gx > w + reach + 2.0 {
        return (0.0, f32::INFINITY);
    }
    let d = f.dist(items, gx, gy, reach);
    let m = (0.5 + (t.hw - d) / px).clamp(0.0, 1.0);
    // cap height / image side
    let frac = if m > 0.0 {
        font::CAP / (k * t.px)
    } else {
        f32::INFINITY
    };
    (m, frac)
}

#[cfg(test)]
mod tests {
    use crate::parse::{parse, Value};
    use crate::{build, compile_with, render};

    fn px(img: &crate::output::Images, u: f32, v: f32) -> [f32; 3] {
        let r = img.res as usize;
        img.base[((v * r as f32) as usize).min(r - 1) * r + ((u * r as f32) as usize).min(r - 1)]
    }

    #[test]
    fn eval_hex_named_colors() {
        // hex = byte/255, no gamma, like rgb()
        let img = render(&build("base = #808080", 1).unwrap(), 16, 1);
        assert!((px(&img, 0.5, 0.5)[0] * 255.0 - 128.0).abs() < 1e-3);
        let img = render(&build("base = mix(#000, rouge, 1)", 1).unwrap(), 16, 1);
        assert!(px(&img, 0.5, 0.5)[0] > 0.7 && px(&img, 0.5, 0.5)[1] < 0.1);
        // a variable of the same name wins over the named colour
        let img = render(&build("blanc = 0.25\nbase = rgb(blanc)", 1).unwrap(), 16, 1);
        assert!((px(&img, 0.5, 0.5)[0] - 0.25).abs() < 1e-6);
    }

    #[test]
    fn eval_typed_param_overrides() {
        let p = parse("param t = #000000\nparam l = \"8\"\nparam u = 0.5\nbase = t * u").unwrap();
        let s = |v: &str| Value::Str(v.to_string());
        let set = vec![("t".to_string(), s("#ff0000")), ("u".to_string(), s("1"))];
        let img = render(&compile_with(&p, 1, &set).unwrap(), 16, 1);
        assert_eq!(px(&img, 0.5, 0.5), [1.0, 0.0, 0.0]);
        let set = vec![
            ("t".to_string(), s("vert")),
            ("l".to_string(), Value::Num(17.0)),
        ];
        assert!(compile_with(&p, 1, &set).is_ok());
        let e = compile_with(&p, 1, &[("t".to_string(), s("pomme"))])
            .err()
            .unwrap();
        assert!(e.msg.contains("expected a colour"), "{e}");
        assert!(compile_with(&p, 1, &[("x".to_string(), s("1"))]).is_err());
        // a string outside text() is rejected with a clear message
        let e = build("param l = \"8\"\nbase = rgb(l)", 1).err().unwrap();
        assert!(e.msg.contains("is a string"), "{e}");
    }

    #[test]
    fn eval_sel_mod() {
        let c = build("base = sel(uv.x*3, #ff0000, #00ff00, #0000ff)", 1).unwrap();
        let img = render(&c, 30, 1);
        assert_eq!(px(&img, 0.1, 0.5), [1.0, 0.0, 0.0]);
        assert_eq!(px(&img, 0.5, 0.5), [0.0, 1.0, 0.0]);
        assert_eq!(px(&img, 0.9, 0.5), [0.0, 0.0, 1.0]);
        // out-of-range index: clamped to 0..n; float broadcast to a colour
        let img = render(&build("base = sel(7, #ff0000, 0.25)", 1).unwrap(), 8, 1);
        assert_eq!(px(&img, 0.5, 0.5), [0.25; 3]);
        let img = render(&build("base = sel(-2, 0.75, 0.25)", 1).unwrap(), 8, 1);
        assert_eq!(px(&img, 0.5, 0.5), [0.75; 3]);
        let img = render(
            &build("base = rgb(mod(7, 3) / 4 + mod(-1, 4) / 8)", 1).unwrap(),
            8,
            1,
        );
        assert!((px(&img, 0.5, 0.5)[0] - 0.625).abs() < 1e-6);
    }

    #[test]
    fn eval_text_mask() {
        // centred "1": stem at x = 3.2 on an advance of 4, cap = 0.6 uv
        let c = build("base = rgb(text(\"1\", size=0.6))", 1).unwrap();
        let img = render(&c, 128, 1);
        let stem = 0.5 + (3.2 - 2.0) / 12.0 * 0.6;
        assert!(px(&img, stem, 0.5)[0] > 0.99);
        assert!(px(&img, stem, 0.3)[0] > 0.99);
        assert_eq!(px(&img, 0.9, 0.5)[0], 0.0);
        assert_eq!(px(&img, 0.5, 0.05)[0], 0.0);
        assert_eq!(px(&img, stem + 0.1, 0.5)[0], 0.0);
        // string param and constant number give the same mask as the literal string
        let a = render(
            &build("param l = \"17\"\nbase = rgb(text(l, size=0.4))", 1).unwrap(),
            64,
            1,
        );
        let b = render(&build("base = rgb(text(17, size=0.4))", 1).unwrap(), 64, 1);
        // per-pixel (non-constant) number: same render
        let d = render(
            &build("base = rgb(text(17 + floor(uv.x), size=0.4))", 1).unwrap(),
            64,
            1,
        );
        assert_eq!(a.base, b.base);
        assert_eq!(a.base, d.base);
        assert!(a.base.iter().any(|p| p[0] > 0.99));
        // rot=90: the text is rotated, the image changes but keeps the same amount of ink
        let r = render(
            &build("base = rgb(text(17, size=0.4, rot=90))", 1).unwrap(),
            64,
            1,
        );
        let ink = |i: &crate::output::Images| i.base.iter().map(|p| p[0]).sum::<f32>();
        assert!(r.base != a.base && (ink(&r) - ink(&a)).abs() < 0.05 * ink(&a));
    }

    #[test]
    fn eval_text_size_counts_only_visible_text() {
        // cap height 0.05 of the image side; a mask that is 0 everywhere hides it
        let px_of = |src: &str| {
            let c = build(src, 1).unwrap();
            render(&c, 64, 1);
            c.text_px(1000)
        };
        let t = "text(\"AB\", size=0.05)";
        let shown = px_of(&format!("base = rgb({t})")).unwrap();
        assert!((shown - 50.0).abs() < 1.0, "{shown}");
        let none = "step(2, uv.x)";
        for src in [
            format!("base = rgb({t} * {none})"),
            format!("base = rgb({none} * {t})"),
            format!("m = {t} * {none}\nbase = mix(rgb(1), rgb(0), m)"),
            format!("base = mix(rgb(0.2), rgb({t}), {none})"),
            format!("base = mix(rgb({t}), rgb(0.2), 1 - {none})"),
            format!("unused = {t}\nbase = rgb(0.5)"),
        ] {
            assert_eq!(px_of(&src), None, "{src}");
        }
        // through a variable, a partial mask, or a roughness map: still counted
        for src in [
            format!("m = {t}\nbase = rgb(m * step(0.5, uv.x))"),
            format!("base = mix(rgb(0.2), rgb(1), {t})"),
            format!("base = rgb(0.5)\nrough = 0.5 + 0.3 * {t}"),
        ] {
            assert_eq!(px_of(&src), Some(shown), "{src}");
        }
        // read only through a blur: still counted; a blur of masked text is not
        assert_eq!(
            px_of(&format!("base = rgb(blur({t}, r=0.01))")),
            Some(shown)
        );
        assert_eq!(
            px_of(&format!("base = rgb(blur({t} * {none}, r=0.01))")),
            None
        );
    }

    #[test]
    fn eval_text_in_tiles() {
        // numbering the cells of a 3x2 grid: every cell carries ink, the joint does not
        let c = build(
            "t = tiles(uv*vec(3,2), mortar=0)\nbase = rgb(text(t.cell.x + 3*t.cell.y + 1, p=t.local, size=0.5))",
            1,
        )
        .unwrap();
        let img = render(&c, 96, 1);
        for cy in 0..2 {
            for cx in 0..3 {
                let mut ink = 0.0;
                for y in 0..48 {
                    for x in 0..32 {
                        ink += img.base[(cy * 48 + y) * 96 + cx * 32 + x][0];
                    }
                }
                assert!(ink > 20.0, "cell {cx},{cy} is empty");
            }
        }
    }

    #[test]
    fn eval_limits_untrusted() {
        // long chains and deep nesting: a clean error, never a stack overflow
        let chain = format!("base = rgb({})", vec!["uv.x"; 5000].join("+"));
        assert!(fails(&chain).contains("too deeply nested"));
        let parens = format!("base = rgb({}uv.x{})", "(".repeat(5000), ")".repeat(5000));
        assert!(fails(&parens).contains("too deeply nested"));
        let negs = format!("base = rgb({}uv.x)", "-".repeat(5000));
        assert!(fails(&negs).contains("too deeply nested"));
        let big = format!("base = rgb({})", vec!["(uv.x+1)"; 40_000].join("*0+"));
        assert!(fails(&big).contains("file too large") || fails(&big).contains("nested"));
        // a long but reasonable sum still works
        let ok = format!("base = rgb({})", vec!["uv.x*0.001"; 120].join("+"));
        assert!((px(&gray(&ok, 8), 0.5, 0.5)[0] - 0.06).abs() < 0.01);
        // nesting just under the limit parses, compiles and renders from a test thread's 2 MB
        // stack, in debug and release builds alike
        let deep = format!("base = rgb({}uv.x{})", "abs(".repeat(185), ")".repeat(185));
        assert!((px(&gray(&deep, 4), 0.625, 0.5)[0] - 0.625).abs() < 1e-5);
        let deep = format!("base = rgb({}uv.x{})", "(".repeat(185), ")".repeat(185));
        assert!((px(&gray(&deep, 4), 0.625, 0.5)[0] - 0.625).abs() < 1e-5);
        assert!(crate::check(&deep).is_ok());
        // multi-argument calls, blur passes and def expansion near the limit
        let deep = format!(
            "base = rgb({}uv.x{})",
            "mix(0, ".repeat(90),
            ", 1)".repeat(90)
        );
        let _ = gray(&deep, 4);
        let deep = format!(
            "base = rgb(blur({}uv.x{}, r=2))",
            "abs(".repeat(180),
            ")".repeat(180)
        );
        let _ = gray(&deep, 8);
        let mut src = "def c0(x) = abs(abs(abs(abs(x))))\n".to_string();
        for i in 1..30 {
            src += &format!("def c{i}(x) = abs(abs(abs(abs(c{}(x)))))\n", i - 1);
        }
        src += "base = rgb(c29(uv.x))";
        let e = build(&src, 1)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        assert!(e.is_empty() || e.contains("nested"), "{e}");
        if e.is_empty() {
            let _ = gray(&src, 4);
        }
        // exponential def expansion: stops on the budget, quickly
        let mut src = "def d0(x) = x*1.01+0.1\n".to_string();
        for i in 1..30 {
            src += &format!("def d{i}(x) = d{}(x) + d{}(x)\n", i - 1, i - 1);
        }
        src += "base = rgb(d29(uv.x))";
        let t = std::time::Instant::now();
        assert!(fails(&src).contains("program too large"), "{}", fails(&src));
        assert!(t.elapsed().as_secs_f32() < 5.0);
        // a def chain nesting deeper than the limit
        let mut src = "def c0(x) = x\n".to_string();
        for i in 1..300 {
            src += &format!("def c{i}(x) = c{}(x)+1\n", i - 1);
        }
        src += "base = rgb(c299(uv.x))";
        assert!(fails(&src).contains("nested too deeply"));
        // too many statements: no u16 slot wrap-around
        let mut p = parse("base = rgb(0.5)").unwrap();
        let s0 = p.stmts[0].clone();
        p.stmts = (0..70_000)
            .map(|i| crate::parse::Stmt {
                name: format!("a{i}"),
                ..s0.clone()
            })
            .collect();
        p.stmts.push(s0);
        let e = compile_with(&p, 1, &[]).err().unwrap();
        assert!(e.msg.contains("too many statements"), "{e}");
        // non-finite numbers are rejected, huge blur radii stay cheap
        let huge = format!("base = rgb(1{})", "0".repeat(50));
        assert!(fails(&huge).contains("invalid number"));
        assert!(fails("param x = inf\nbase = rgb(x)").contains("invalid number"));
        assert!(fails("param x = nan\nbase = rgb(x)").contains("invalid number"));
        assert!(fails("param x = 1 [0..inf]\nbase = rgb(x)").contains("invalid number"));
        let img = gray("size 64\nbase = rgb(blur(uv.x, r=10000000))", 32);
        assert!((px(&img, 0.1, 0.5)[0] - px(&img, 0.9, 0.5)[0]).abs() < 0.2);
    }

    #[test]
    fn eval_pow_param_and_messages() {
        // integer exponent keeps the sign of a negative base
        let img = gray("base = rgb((uv.x-0.5)^2*4)", 32);
        assert!(px(&img, 0.02, 0.5)[0] > 0.8);
        let img = gray("base = rgb(-(uv.x-0.5)^3*8)", 32);
        assert!(px(&img, 0.02, 0.5)[0] > 0.7);
        // fractional exponent: negative base clamped to 0
        let img = gray("base = rgb((uv.x-0.5)^0.5)", 32);
        assert_eq!(px(&img, 0.02, 0.5)[0], 0.0);
        // --set overrides the param line only, not later reassignments
        let p = parse("param t = 0.2\nt = t + 0.5\nbase = rgb(t)").unwrap();
        let set = [("t".to_string(), Value::Num(0.1))];
        let img = render(&compile_with(&p, 1, &set).unwrap(), 8, 1);
        assert!((px(&img, 0.5, 0.5)[0] - 0.6).abs() < 1e-5);
        // malformed hex colour after an operator: reported, not a comment
        assert!(fails("base = #12345").contains("invalid colour"));
        assert!(fails("base = rgb(0.5) + #12345").contains("invalid colour"));
        // unknown argument of text(): readable message
        let e = fails("base = rgb(text(\"A\", foo=1))");
        assert!(e.contains("text: unknown argument 'foo'"), "{e}");
    }

    fn gray(src: &str, res: u32) -> crate::output::Images {
        render(&build(src, 1).unwrap(), res, 1)
    }
    fn fails(src: &str) -> String {
        build(src, 1).err().expect(src).to_string()
    }
    /// Bounding box of the ink (> 0.5) in uv: [x0, y0, x1, y1].
    fn ink_box(img: &crate::output::Images) -> [f32; 4] {
        let r = img.res as usize;
        let mut b = [1.0f32, 1.0, 0.0, 0.0];
        for (i, p) in img.base.iter().enumerate() {
            if p[0] > 0.5 {
                let (u, v) = ((i % r) as f32 / r as f32, (i / r) as f32 / r as f32);
                b = [b[0].min(u), b[1].min(v), b[2].max(u), b[3].max(v)];
            }
        }
        b
    }

    #[test]
    fn eval_def() {
        // defaults, named arguments, globals read at call time, default depending on a parameter
        let img = gray(
            "g = 0.1\ndef f(a, b=2, c=a*b) = a*g + b/100 + c/1000\nbase = rgb(f(3) + f(1, c=0, b=5))",
            8,
        );
        assert!((px(&img, 0.5, 0.5)[0] - (0.3 + 0.02 + 0.006 + 0.1 + 0.05)).abs() < 1e-6);
        // the argument is evaluated once: sq(fbm) is the square of the same noise
        let a = gray("def sq(x) = x*x\nbase = rgb(sq(fbm(uv*4)))", 32);
        let b = gray("n = fbm(uv*4)\nbase = rgb(n*n)", 32);
        assert_eq!(a.base, b.base);
        // string parameter, def calling a def, grid-typed argument, blur inside a def
        let a = gray(
            "def t(s, h) = text(s, size=h)\ndef u(s) = t(s, 0.3)\nbase = rgb(u(\"A7\"))",
            48,
        );
        let b = gray("base = rgb(text(\"A7\", size=0.3))", 48);
        assert_eq!(a.base, b.base);
        let img = gray(
            "def id(g) = g.id\ng = grid(uv, 2, 2)\nbase = rgb(id(g)/3)",
            8,
        );
        assert!((px(&img, 0.9, 0.9)[0] - 1.0).abs() < 1e-6);
        let img = gray(
            "def b(x) = blur(x*1, r=0.05)\nbase = rgb(b(step(0.5, uv.x)))",
            64,
        );
        assert!(px(&img, 0.1, 0.5)[0] < 0.01 && px(&img, 0.9, 0.5)[0] > 0.99);
        assert!((px(&img, 0.5, 0.5)[0] - 0.5).abs() < 0.1);
        // errors: recursion, missing / unknown / extra argument, reserved name, faulty body
        assert!(fails("def f(x) = f(x)\nbase = rgb(f(1))").contains("recursion"));
        assert!(fails("def f(x) = g(x)\ndef g(x) = f(x)\nbase = rgb(f(1))").contains("recursion"));
        assert!(fails("def f(x, y) = x\nbase = rgb(f(1))").contains("missing argument 'y'"));
        assert!(fails("def f(x) = x\nbase = rgb(f(1, z=2))").contains("unknown argument 'z'"));
        assert!(fails("def f(x) = x\nbase = rgb(f(1, 2))").contains("too many"));
        assert!(fails("def mix(x) = x\nbase = rgb(1)").contains("reserved"));
        let e = fails("def f(x) = x + nope\n\nbase = rgb(f(1))");
        assert!(
            e.starts_with("line 1:") && e.contains("in f(), called at line 3"),
            "{e}"
        );
        // a def is only visible after its line
        assert!(fails("base = rgb(f(1))\ndef f(x) = x").contains("unknown function"));
    }

    #[test]
    fn eval_reductions() {
        let v = |src: &str| px(&gray(src, 8), 0.5, 0.5)[0];
        assert!((v("base = rgb(sum(i, 0..5, i)/100)") - 0.1).abs() < 1e-6);
        assert!((v("base = rgb(prod(i, 1..4, i)/10)") - 0.6).abs() < 1e-6);
        assert!((v("base = rgb(max(i, 2..5, i/10))") - 0.4).abs() < 1e-6);
        assert!((v("base = rgb(min(i, 2..5, i/10))") - 0.2).abs() < 1e-6);
        // computed constant bounds, nested reductions, index restored afterwards
        assert!(
            (v("param n = 3\ni = 0.5\nbase = rgb(sum(i, 0..n, sum(j, 0..2, i*j))/100 + i)") - 0.53)
                .abs()
                < 1e-6
        );
        // min/max with more than two arguments
        assert!((v("base = rgb(max(0.1, 0.7, 0.3) - min(0.5, 0.2, 0.4))") - 0.5).abs() < 1e-6);
        // unrolled = written by hand; sel of strings with a constant index after unrolling
        let a = gray(
            "base = rgb(max(k, 0..3, text(sel(k, \"A\", \"\", \"C\"), at=vec(0.2 + 0.3*k, 0.5), size=0.2)))",
            64,
        );
        let b = gray(
            "base = rgb(max(text(\"A\", at=vec(0.2, 0.5), size=0.2), text(\"C\", at=vec(0.8, 0.5), size=0.2)))",
            64,
        );
        assert_eq!(a.base, b.base);
        assert!(fails("base = rgb(sum(i, 0..300, i))").contains("too many iterations"));
        assert!(fails("base = rgb(sum(i, 0..200, sum(j, 0..200, 1)))").contains("too many"));
        assert!(fails("base = rgb(sum(i, 0..uv.x, i))").contains("constants"));
        assert!(fails("base = rgb(sum(i, 3..3, i))").contains("empty range"));
        assert!(fails("base = rgb(0..3)").contains("a..b"));
        assert!(fails("base = rgb(sum(1, 2))").contains("a range"));
    }

    #[test]
    fn eval_grid() {
        // 4x2 cells in the rectangle (0.2,0.2)-(0.8,0.6)
        let src = "g = grid(uv, 4, 2, at=vec(0.2, 0.2), size=vec(0.6, 0.4))\n";
        let f = |e: &str, u: f32, v: f32| px(&gray(&format!("{src}base = {e}"), 100), u, v);
        let p = f("vec(g.i, g.j, g.id)/10", 0.55, 0.45);
        assert!(
            (p[0] - 0.2).abs() < 1e-6 && (p[1] - 0.1).abs() < 1e-6 && (p[2] - 0.6).abs() < 1e-6
        );
        // outside: indices -1, inside 0, line = distance to the rectangle
        let p = f("vec(g.i + 2, g.inside, g.line)", 0.105, 0.455);
        assert!((p[0] - 1.0).abs() < 1e-6 && p[1] == 0.0 && (p[2] - 0.095).abs() < 1e-3);
        let p = f("vec(g.inside, g.line, g.local.x)", 0.205, 0.305);
        assert!(p[0] == 1.0 && (p[1] - 0.005).abs() < 1e-3 && (p[2] - 0.005 / 0.15).abs() < 1e-2);
        let p = f("vec(g.cell, 0) + vec(g.center, 0)", 0.705, 0.505);
        assert!((p[0] - (0.15 + 0.725)).abs() < 1e-5 && (p[1] - (0.2 + 0.5)).abs() < 1e-5);
        // number per cell centred with at=g.center: ink in every cell, none outside
        let img = gray(
            &format!("{src}base = rgb(text(g.id + 1, at=g.center, fit=g.cell*0.7))"),
            200,
        );
        for j in 0..2 {
            for i in 0..4 {
                let mut ink = 0.0;
                for y in 0..40 {
                    for x in 0..30 {
                        ink += img.base[(40 + j * 40 + y) * 200 + 40 + i * 30 + x][0];
                    }
                }
                assert!(ink > 20.0, "cell {i},{j} is empty");
            }
        }
        assert_eq!(px(&img, 0.1, 0.5)[0] + px(&img, 0.5, 0.8)[0], 0.0);
        assert!(fails("g = grid(uv, 2, 2)\nbase = rgb(g.foo)").contains("fields: i, j, id"));
        assert!(fails("g = grid(uv, 2, 2, at=uv)\nbase = rgb(1)").contains("constant vec2"));
    }

    #[test]
    fn eval_text_fit() {
        // the ink bounding box fits in fit, centred on at, and fills it along one axis
        let fit_box = |s: &str, rot: f32| {
            ink_box(&gray(
                &format!("base = rgb(text({s}, at=vec(0.5, 0.4), fit=vec(0.6, 0.3), rot={rot}))"),
                256,
            ))
        };
        for (s, rot) in [
            ("\"36\"", 0.0),
            ("\"19-36 EVEN\"", 0.0),
            ("\"36\"", 90.0),
            ("\"1st 12\"", 30.0),
        ] {
            let b = fit_box(s, rot);
            let e = 0.006;
            assert!(
                b[0] >= 0.2 - e && b[2] <= 0.8 + e && b[1] >= 0.25 - e && b[3] <= 0.55 + e,
                "{s} {b:?}"
            );
            // (slanted text: the corners of the rotated rectangle carry no ink)
            let t = if rot == 30.0 { 0.05 } else { 0.02 };
            assert!(b[2] - b[0] > 0.6 - t || b[3] - b[1] > 0.3 - t, "{s} {b:?}");
            assert!(
                (b[0] + b[2] - 1.0).abs() < t && (b[1] + b[3] - 0.8).abs() < t,
                "{s} {b:?}"
            );
        }
        // never enlarged beyond size; float fit = square box; fit follows `aspect`
        let a = gray("base = rgb(text(\"7\", size=0.1, fit=vec(0.9, 0.9)))", 64);
        let b = gray("base = rgb(text(\"7\", size=0.1))", 64);
        assert_eq!(a.base, b.base);
        let a = gray("base = rgb(text(\"1234567\", fit=0.5))", 64);
        let b = gray("base = rgb(text(\"1234567\", fit=vec(0.5, 0.5)))", 64);
        assert_eq!(a.base, b.base);
        let b = ink_box(&gray(
            "base = rgb(text(\"1234567\", fit=vec(0.5, 0.5), aspect=2))",
            256,
        ));
        assert!(
            (b[2] - b[0] - 0.5).abs() < 0.02
                && (b[3] - b[1] - 0.5 * 12.0 / 61.0 * 2.0).abs() < 0.05,
            "{b:?}"
        );
        // per-pixel fit and per-pixel number: same render as constants
        let a = gray(
            "base = rgb(text(17 + floor(uv.x), fit=vec(0.5 + floor(uv.y), 0.5)))",
            64,
        );
        let b = gray("base = rgb(text(\"17\", fit=vec(0.5, 0.5)))", 64);
        assert_eq!(a.base, b.base);
    }

    #[test]
    fn eval_input_color() {
        let p = parse("base = color*0.5").unwrap();
        let c = compile_with(&p, 1, &[]).unwrap();
        assert!(c.uses_color);
        assert_eq!(px(&render(&c, 8, 1), 0.5, 0.5), [0.5, 0.5, 0.5]); // default white
        let set = [("color".to_string(), Value::Str("#ff0000".into()))];
        let c = compile_with(&p, 1, &set).unwrap();
        assert_eq!(px(&render(&c, 8, 1), 0.5, 0.5), [0.5, 0.0, 0.0]);
        // `param color` receives it; a variable shadows it; unread it is accepted
        let p = parse("param color = #00ff00\nbase = color").unwrap();
        let c = compile_with(&p, 1, &[]).unwrap();
        assert!(c.uses_color);
        assert_eq!(px(&render(&c, 8, 1), 0.5, 0.5), [0.0, 1.0, 0.0]);
        let c = compile_with(&p, 1, &set).unwrap();
        assert_eq!(px(&render(&c, 8, 1), 0.5, 0.5), [1.0, 0.0, 0.0]);
        let p = parse("color = rgb(0.2)\nbase = color").unwrap();
        assert!(!compile_with(&p, 1, &set).unwrap().uses_color);
        let p = parse("base = rgb(0.5)").unwrap();
        assert!(!compile_with(&p, 1, &set).unwrap().uses_color);
        let bad = [("color".to_string(), Value::Str("nope".into()))];
        assert!(compile_with(&parse("base = color").unwrap(), 1, &bad).is_err());
    }

    #[test]
    fn eval_inputs_face_aspect() {
        let p = parse("base = rgb(face/4, aspect/4, 0)").unwrap();
        let n = |v: f32| Value::Num(v);
        let c = compile_with(&p, 1, &[]).unwrap();
        assert!(c.uses_face && c.uses_aspect);
        assert_eq!(px(&render(&c, 8, 1), 0.5, 0.5), [0.25, 0.25, 0.0]); // face 1, aspect 1
        let set = vec![
            ("face".to_string(), Value::Str("2".into())),
            ("aspect".to_string(), n(3.0)),
        ];
        let c = compile_with(&p, 1, &set).unwrap();
        assert_eq!(px(&render(&c, 8, 1), 0.5, 0.5), [0.5, 0.75, 0.0]);
        // constant: valid as a named argument; a variable or param of the same name shadows it
        assert!(build("base = rgb(text(\"A\", aspect=aspect))", 1).is_ok());
        let p = parse("param aspect = 2\nface = 0.5\nbase = rgb(face, aspect/4, 0)").unwrap();
        let c = compile_with(&p, 1, &[("aspect".to_string(), n(3.0))]).unwrap();
        assert!(!c.uses_face && !c.uses_aspect);
        assert_eq!(px(&render(&c, 8, 1), 0.5, 0.5), [0.5, 0.75, 0.0]);
        // unused inputs are accepted (and unread); bad values are not
        let p = parse("base = rgb(0.5)").unwrap();
        let c = compile_with(&p, 1, &[("face".to_string(), n(0.0))]).unwrap();
        assert!(!c.uses_face && !c.uses_aspect);
        assert!(compile_with(&p, 1, &[("aspect".to_string(), Value::Str("x".into()))]).is_err());
    }

    #[test]
    fn eval_text_fit_ref() {
        // fit alone: "7" is drawn taller than "36"; with fit_ref both use the scale of "00"
        let h = |s: &str, r: &str| {
            let b = ink_box(&gray(
                &format!("base = rgb(text({s}, fit=vec(0.5, 0.8){r}))"),
                128,
            ));
            b[3] - b[1]
        };
        assert!(h("\"7\"", "") > 1.5 * h("\"36\"", ""));
        let r = ", fit_ref=\"00\"";
        let (a, b, c) = (h("\"7\"", r), h("\"36\"", r), h("\"00\"", ""));
        assert!((a - b).abs() < 0.02 && (a - c).abs() < 0.02, "{a} {b} {c}");
        // a string wider than the reference still fits its box; a number is a valid reference
        assert!((h("\"1234\"", r) - h("\"1234\"", "")).abs() < 1e-6);
        assert!((h("7", ", fit_ref=88") - h("\"88\"", "")).abs() < 0.02);
        assert!(fails("base = rgb(text(\"7\", fit=0.5, fit_ref=uv.x))").contains("fit_ref"));
    }

    #[test]
    fn eval_text_per_pixel() {
        // per-pixel rot = constant rot
        let a = gray(
            "base = rgb(text(\"AB\", size=0.3, rot=40 + floor(uv.x)))",
            64,
        );
        let b = gray("base = rgb(text(\"AB\", size=0.3, rot=40))", 64);
        assert_eq!(a.base, b.base);
        assert!(a.base != gray("base = rgb(text(\"AB\", size=0.3))", 64).base);
        // rot depending on the cell: left half upright, right half rotated by 90 degrees
        let a = gray(
            "g = grid(uv, 2, 1)\nbase = rgb(text(\"AB\", at=g.center, size=0.2, rot=90*g.i))",
            64,
        );
        let l = gray("base = rgb(text(\"AB\", at=vec(0.25, 0.5), size=0.2))", 64);
        let r = gray(
            "base = rgb(text(\"AB\", at=vec(0.75, 0.5), size=0.2, rot=90))",
            64,
        );
        for (i, p) in a.base.iter().enumerate() {
            assert_eq!(*p, if i % 64 < 32 { l.base[i] } else { r.base[i] });
        }
        // string chosen per pixel (sel of strings, constant numbers allowed), via variable or def
        let pick = "g = grid(uv, 3, 1)\ns = sel(g.i, \"EVEN\", 12, \"\")\ndef t(s) = text(s, at=g.center, fit=g.cell*0.8)\nbase = rgb(t(s))";
        let a = gray(pick, 96);
        let b = gray(
            "base = rgb(text(\"EVEN\", at=vec(1/6, 0.5), fit=vec(0.8/3, 0.8)) + text(\"12\", at=vec(0.5, 0.5), fit=vec(0.8/3, 0.8)))",
            96,
        );
        for (p, q) in a.base.iter().zip(&b.base) {
            assert!((p[0] - q[0]).abs() < 1e-3);
        }
        assert!(a.base.iter().any(|p| p[0] > 0.99));
        assert!(fails("base = rgb(sel(uv.x, \"a\", \"b\"))").contains("string"));
        assert!(fails("base = rgb(text(sel(uv.x, \"a\", uv.y)))").contains("constants"));
        // atan2: quarter turn
        let img = gray("base = rgb(atan2(uv.y - 0.5, uv.x - 0.5)/3.14159265)", 64);
        assert!((px(&img, 0.5, 0.9)[0] - 0.5).abs() < 0.02);
    }

    #[test]
    fn sel_computes_only_the_picked_choice() {
        // choices are statements of their own: computed on demand, only where picked
        let a = "rgb(noise(uv*9), 0.2, text(\"7\", at=vec(0.25,0.5), size=0.3))";
        let b = "rgb(0.1, voronoi(uv*7).f1, text(\"BAR\", at=vec(0.75,0.5), size=0.2))";
        let src = format!(
            "a = {a}\nb = {b}\nunused = noise(uv*3)\nk = floor(uv.x*2)\nbase = sel(k, a, b)"
        );
        let c = build(&src, 1).unwrap();
        let slot = |n: usize| c.stmts[n].0 as usize;
        assert!(
            c.lazy[slot(0)] && c.lazy[slot(1)] && c.lazy[slot(2)],
            "a, b, unused on demand"
        );
        assert!(
            !c.lazy[slot(3)] && !c.lazy[c.base.0 as usize],
            "index and output in order"
        );
        // same statements (same noise seeds), both choices computed everywhere
        let both = src.replace("sel(k, a, b)", "a*(1-k) + b*k");
        assert!(!build(&both, 1).unwrap().lazy[slot(0)]);
        let (sel, both) = (render(&c, 64, 2), render(&build(&both, 1).unwrap(), 64, 2));
        assert!(sel.base == both.base && sel.height == both.height);
        // a chain of on-demand statements longer than the depth bound still renders the same
        let mut chain = String::from("v0 = noise(uv*5)\n");
        for i in 1..200 {
            chain += &format!("v{i} = v{} * 0.99 + 0.01\n", i - 1);
        }
        let lazy = gray(
            &format!("{chain}base = rgb(sel(floor(uv.x*2), v199, 0.5))"),
            32,
        );
        let plain = gray(&format!("{chain}base = rgb(v199)"), 32);
        for (i, p) in lazy.base.iter().enumerate() {
            if i % 32 < 16 {
                assert_eq!(*p, plain.base[i], "pixel {i}");
            }
        }
    }

    #[test]
    fn def_returns_text() {
        let same = |a: &str, b: &str| {
            let (x, y) = (gray(a, 48), gray(b, 48));
            assert!(x.base == y.base, "{a}\n  differs from\n{b}");
            assert!(x.base.iter().any(|p| p[0] > 0.5), "{a}: no ink");
        };
        let syms = "def sym(i) = sel(i, \"BAR\", \"7\", \"BELL\")\n";
        // constant index, per-pixel index, through a variable, a string argument passed through
        same(
            &format!("{syms}base = rgb(text(sym(1), size=0.5))"),
            "base = rgb(text(\"7\", size=0.5))",
        );
        same(
            &format!("{syms}k = floor(uv.x*3)\nbase = rgb(text(sym(k), at=vec(0.5,0.5), size=0.2))"),
            "k = floor(uv.x*3)\nbase = rgb(text(sel(k, \"BAR\", \"7\", \"BELL\"), at=vec(0.5,0.5), size=0.2))",
        );
        same(
            &format!("{syms}s = sym(2)\nbase = rgb(text(s, size=0.3))"),
            "base = rgb(text(\"BELL\", size=0.3))",
        );
        same(
            "def lbl(s, n=\"9\") = sel(n, s, \"X\")\nbase = rgb(text(lbl(\"AB\", 0), size=0.3))",
            "base = rgb(text(\"AB\", size=0.3))",
        );
        same(
            &format!("{syms}base = rgb(max(k, 0..3, text(sym(k), at=vec(0.2+0.3*k, 0.5), size=0.1)))"),
            "base = rgb(max(k, 0..3, text(sel(k, \"BAR\", \"7\", \"BELL\"), at=vec(0.2+0.3*k, 0.5), size=0.1)))",
        );
        // a string used as a number: clear error
        let e = fails(&format!("{syms}base = rgb(sym(1))"));
        assert!(e.contains("line 2"), "{e}");
    }
}
