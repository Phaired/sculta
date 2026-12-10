//! `.ftex` expression AST -> MaterialX 1.39 nodegraph, for the subset with a standard
//! equivalent: constants, params, `uv`/`pos`, arithmetic and comparisons, swizzles, `vec`/`rgb`,
//! `mix`, `clamp`, `smoothstep`, `step`, `ramp`, `posterize`, the per-component maths
//! (`fract floor round abs sign sin cos sqrt exp pow mod min max atan2 length dot lum`), user
//! `def`s (inlined), `sum/prod/min/max` loops over constant ranges, `noise`/`perlin` ->
//! `noise3d`, `fbm` -> `fractal3d`, `voronoi(p).f1 .f2 .id` -> `worleynoise2d`.
//!
//! The translation is structural, not visual: the graph has the same shape as the `.ftex`
//! but MaterialX noises are other functions than the `.ftex` ones (another lattice, gradient
//! and hash, no seed, no snapping to whole periods under `tile`). The noises are remapped to
//! the `.ftex` range 0..1 and each call site gets its own `z` slice so two calls at the same
//! frequency differ, as two `.ftex` calls with different seeds do.
//!
//! Anything else (`bricks`, `creases`, `strata`, `text`, `warp`, `hash`, `rand`, mesh inputs...)
//! is reported by name in [`Missing`]; the caller bakes that output to an image instead.

use super::mtlx::{lit, Graph, Input, Src};
use crate::parse::{named_color, Def, Expr, Op, Program, Value};
use std::collections::{BTreeSet, HashMap};

/// Names of the functions / inputs that have no MaterialX equivalent here.
pub type Missing = BTreeSet<String>;

/// A translated value: a constant, a node output (with its value when it is a known constant,
/// as params are), or a pattern / record read through a field.
#[derive(Clone, Debug)]
pub enum Val {
    Lit(Vec<f32>),
    Node {
        name: String,
        w: u8,
        k: Option<Vec<f32>>,
    },
    Voronoi {
        p: Box<Val>,
        jitter: f32,
    },
    Rec(Vec<(String, R)>),
}

pub type R = Result<Val, Missing>;

fn miss<T>(s: impl Into<String>) -> Result<T, Missing> {
    Err(BTreeSet::from([s.into()]))
}

/// MaterialX type of a width (1 float, 2 vector2, 3 vector3).
pub fn ty(w: u8) -> &'static str {
    match w {
        1 => "float",
        2 => "vector2",
        _ => "vector3",
    }
}

impl Val {
    pub fn w(&self) -> u8 {
        match self {
            Val::Lit(v) => v.len() as u8,
            Val::Node { w, .. } => *w,
            _ => 0,
        }
    }
    fn known(&self) -> Option<Vec<f32>> {
        match self {
            Val::Lit(v) => Some(v.clone()),
            Val::Node { k, .. } => k.clone(),
            _ => None,
        }
    }
    pub fn src(&self) -> Src {
        match self {
            Val::Node { name, .. } => Src::Node(name.clone()),
            Val::Lit(v) => Src::Val(lit(v)),
            _ => Src::Val("0".into()),
        }
    }
}

fn inp(name: &'static str, v: &Val) -> Input {
    Input::new(name, ty(v.w()), v.src())
}

fn int(name: &'static str, i: i64) -> Input {
    Input::new(name, "integer", Src::Val(format!("{i}")))
}

fn flt(name: &'static str, x: f32) -> Input {
    Input::new(name, "float", Src::Val(lit(&[x])))
}

/// Component `i` of `v`, broadcasting a scalar.
fn comp(v: &[f32], i: usize) -> f32 {
    if v.len() == 1 {
        v[0]
    } else {
        v[i]
    }
}

fn fold2(a: &[f32], b: &[f32], f: impl Fn(f32, f32) -> f32) -> Val {
    let w = a.len().max(b.len());
    Val::Lit((0..w).map(|i| f(comp(a, i), comp(b, i))).collect())
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = if b == a {
        (x >= b) as u8 as f32
    } else {
        ((x - a) / (b - a)).clamp(0.0, 1.0)
    };
    t * t * (3.0 - 2.0 * t)
}

/// Translator over one program: statements in order, a scope per inlined `def`.
pub struct Tr<'a> {
    pub g: Graph,
    defs: HashMap<String, &'a Def>,
    scopes: Vec<HashMap<String, R>>,
    hint: String,
    noise_k: u32,
    depth: usize,
    scale: f32,
    uv: Option<Val>,
    pos: Option<Val>,
}

/// Outputs read from a program.
pub const OUTPUTS: [&str; 6] = ["base", "rough", "metal", "height", "alpha", "emit"];

impl<'a> Tr<'a> {
    /// Translates every statement of `prog` (`set`: param overrides as for `--set`). The
    /// values of [`OUTPUTS`] are then read with [`Tr::get`].
    pub fn run(prog: &'a Program, set: &[(String, Value)]) -> Self {
        Self::run_with(prog, set, 1.0)
    }

    /// [`Tr::run`] with the default `uv_tile` (UV units per repeat, see [`Graph::uv`]).
    pub fn run_with(prog: &'a Program, set: &[(String, Value)], uv_tile: f32) -> Self {
        let mut t = Tr {
            g: Graph::with_uv_tile(uv_tile),
            defs: prog.defs.iter().map(|d| (d.name.clone(), d)).collect(),
            scopes: vec![HashMap::new()],
            hint: String::new(),
            noise_k: 0,
            depth: 0,
            scale: prog.scale,
            uv: None,
            pos: None,
        };
        for s in &prog.stmts {
            t.hint = super::xml::ident(&s.name);
            let v = if s.param {
                t.param(prog, set, &s.name)
            } else {
                t.expr(&s.expr)
            };
            t.scopes[0].insert(s.name.clone(), v);
        }
        t
    }

    /// Translated value of the top-level variable `name` (`None`: never assigned).
    pub fn get(&self, name: &str) -> Option<R> {
        self.scopes[0].get(name).cloned()
    }

    fn param(&mut self, prog: &Program, set: &[(String, Value)], name: &str) -> R {
        let Some(q) = prog.params.iter().find(|q| q.name == name) else {
            return miss(format!("param {name}"));
        };
        let v = match set.iter().rev().find(|x| x.0 == name) {
            Some((_, v)) => q.def.coerce(v).unwrap_or_else(|_| q.def.clone()),
            None => q.def.clone(),
        };
        let (w, k, range) = match v {
            Value::Num(x) => (1, vec![x], (q.min < q.max).then_some((q.min, q.max))),
            Value::Color(c) => (3, c.to_vec(), None),
            Value::Str(_) => return miss("string param"),
        };
        let iname = self.g.fresh(&super::xml::ident(name));
        self.g.iface.push(super::mtlx::Iface {
            name: iname.clone(),
            ty: ty(w),
            value: lit(&k),
            range,
        });
        let n = self.g.add(
            &format!("p_{}", super::xml::ident(name)),
            "constant",
            ty(w),
            vec![Input::new("value", ty(w), Src::Iface(iname))],
        );
        Ok(Val::Node {
            name: n,
            w,
            k: Some(k),
        })
    }

    fn node(&mut self, cat: &'static str, w: u8, inputs: Vec<Input>) -> Val {
        let name = self
            .g
            .add(&format!("{}_{cat}", self.hint), cat, ty(w), inputs);
        Val::Node { name, w, k: None }
    }

    fn num(&self, v: Val, what: &str) -> R {
        if matches!(v.w(), 1..=3) {
            Ok(v)
        } else {
            miss(format!("{what} (record or pattern used as a number)"))
        }
    }

    /// `v` widened to `w` components (a scalar is repeated).
    fn promote(&mut self, v: Val, w: u8) -> R {
        let vw = v.w();
        if vw == w {
            return Ok(v);
        }
        if vw != 1 {
            return miss("vec2/vec3 mix");
        }
        Ok(match v {
            Val::Lit(x) => Val::Lit(vec![x[0]; w as usize]),
            v => {
                let i = inp("in", &v);
                self.node("convert", w, vec![i])
            }
        })
    }

    /// Binary per-component node `cat` (`in1`, `in2`), with the `.ftex` broadcasting.
    fn arith(
        &mut self,
        cat: &'static str,
        a: Val,
        b: Val,
        commutative: bool,
        f: impl Fn(f32, f32) -> f32,
    ) -> R {
        let (a, b) = (self.num(a, cat)?, self.num(b, cat)?);
        let (wa, wb) = (a.w(), b.w());
        if wa != wb && wa != 1 && wb != 1 {
            return miss("vec2/vec3 mix");
        }
        if let (Val::Lit(x), Val::Lit(y)) = (&a, &b) {
            return Ok(fold2(x, y, f));
        }
        let w = wa.max(wb);
        let (a, b) = if wa == 1 && wb > 1 {
            if commutative {
                (b, a)
            } else {
                (self.promote(a, w)?, b)
            }
        } else {
            (a, b)
        };
        // FA variants: vector `in1`, float `in2`
        Ok(self.node(cat, w, vec![inp("in1", &a), inp("in2", &b)]))
    }

    fn unary(&mut self, cat: &'static str, a: Val, f: impl Fn(f32) -> f32) -> R {
        let a = self.num(a, cat)?;
        if let Val::Lit(x) = &a {
            return Ok(Val::Lit(x.iter().map(|&v| f(v)).collect()));
        }
        let w = a.w();
        Ok(self.node(cat, w, vec![inp("in", &a)]))
    }

    /// `cond ? 1 : 0` with `value1 > value2` (or `>=`), floats only.
    fn cmp(&mut self, ge: bool, v1: Val, v2: Val) -> R {
        let (v1, v2) = (self.num(v1, "comparison")?, self.num(v2, "comparison")?);
        if v1.w() != 1 || v2.w() != 1 {
            return miss("vector comparison");
        }
        if let (Val::Lit(x), Val::Lit(y)) = (&v1, &v2) {
            let r = if ge { x[0] >= y[0] } else { x[0] > y[0] };
            return Ok(Val::Lit(vec![r as u8 as f32]));
        }
        let cat = if ge { "ifgreatereq" } else { "ifgreater" };
        Ok(self.node(
            cat,
            1,
            vec![
                inp("value1", &v1),
                inp("value2", &v2),
                flt("in1", 1.0),
                flt("in2", 0.0),
            ],
        ))
    }

    fn all(&mut self, es: &[Expr]) -> Result<Vec<Val>, Missing> {
        let mut out = vec![];
        let mut m = Missing::new();
        for e in es {
            match self.expr(e) {
                Ok(v) => out.push(v),
                Err(x) => m.extend(x),
            }
        }
        if m.is_empty() {
            Ok(out)
        } else {
            Err(m)
        }
    }

    /// Constant named argument `key` of `f` (default `d`).
    fn named(
        &mut self,
        f: &str,
        named: &[(String, Expr)],
        key: &str,
        d: f32,
    ) -> Result<f32, Missing> {
        match named.iter().rev().find(|x| x.0 == key) {
            None => Ok(d),
            Some((_, e)) => match self.expr(e)?.known() {
                Some(k) => Ok(k[0]),
                None => miss(format!("{f}({key}=...)")),
            },
        }
    }

    fn uv(&mut self) -> Val {
        if let Some(v) = &self.uv {
            return v.clone();
        }
        // `.ftex` uv runs down the image (v = 0 on top), MaterialX texcoord runs up; the flip
        // comes after `place2d` so the graph keeps the phase of the images under `uv_tile`
        let h = std::mem::replace(&mut self.hint, "uv".into());
        let tc = Val::Node {
            name: self.g.uv(),
            w: 2,
            k: None,
        };
        let m = self.node(
            "multiply",
            2,
            vec![inp("in1", &tc), inp("in2", &Val::Lit(vec![1.0, -1.0]))],
        );
        let uv = self.node(
            "add",
            2,
            vec![inp("in1", &m), inp("in2", &Val::Lit(vec![0.0, 1.0]))],
        );
        self.hint = h;
        self.uv = Some(uv.clone());
        uv
    }

    fn pos(&mut self) -> Val {
        if let Some(v) = &self.pos {
            return v.clone();
        }
        let uv = self.uv();
        let p = if self.scale == 1.0 {
            uv
        } else {
            let h = std::mem::replace(&mut self.hint, "pos".into());
            let p = self.node(
                "multiply",
                2,
                vec![inp("in1", &uv), inp("in2", &Val::Lit(vec![self.scale]))],
            );
            self.hint = h;
            p
        };
        self.pos = Some(p.clone());
        p
    }

    fn var(&mut self, n: &str) -> R {
        for s in self.scopes.iter().rev() {
            if let Some(v) = s.get(n) {
                return v.clone();
            }
        }
        match n {
            "uv" => Ok(self.uv()),
            "pos" => Ok(self.pos()),
            _ => match named_color(n) {
                Some(c) => Ok(Val::Lit(c.to_vec())),
                None => miss(n),
            },
        }
    }

    pub fn expr(&mut self, e: &Expr) -> R {
        match e {
            Expr::Num(v) => Ok(Val::Lit(vec![*v])),
            Expr::Col(c) => Ok(Val::Lit(c.to_vec())),
            Expr::Str(_) => miss("string"),
            Expr::Range(..) => miss("range"),
            Expr::Var(n) => self.var(n),
            Expr::Neg(a) => {
                let a = self.expr(a)?;
                self.arith("multiply", a, Val::Lit(vec![-1.0]), true, |x, y| x * y)
            }
            Expr::Bin(op, a, b) => {
                let (a, b) = match (self.expr(a), self.expr(b)) {
                    (Ok(a), Ok(b)) => (a, b),
                    (Err(mut x), Err(y)) => {
                        x.extend(y);
                        return Err(x);
                    }
                    (Err(x), _) | (_, Err(x)) => return Err(x),
                };
                match op {
                    Op::Add => self.arith("add", a, b, true, |x, y| x + y),
                    Op::Sub => self.arith("subtract", a, b, false, |x, y| x - y),
                    Op::Mul => self.arith("multiply", a, b, true, |x, y| x * y),
                    Op::Div => self.arith("divide", a, b, false, |x, y| x / y),
                    Op::Pow => self.arith("power", a, b, false, f32::powf),
                    Op::Gt => self.cmp(false, a, b),
                    Op::Lt => self.cmp(false, b, a),
                    Op::Ge => self.cmp(true, a, b),
                    Op::Le => self.cmp(true, b, a),
                }
            }
            Expr::Rec(fields) => {
                let mut out = vec![];
                for (k, e) in fields {
                    out.push((k.clone(), self.expr(e)));
                }
                Ok(Val::Rec(out))
            }
            Expr::Field(e, f) => {
                let v = self.expr(e)?;
                self.field(v, f)
            }
            Expr::Call(name, pos, named) => self.call(name, pos, named),
        }
    }

    fn field(&mut self, v: Val, f: &str) -> R {
        match v {
            Val::Rec(fields) => match fields.into_iter().find(|x| x.0 == f) {
                Some((_, r)) => r,
                None => miss(format!(".{f}")),
            },
            Val::Voronoi { p, jitter } => self.voronoi(*p, jitter, f),
            v => {
                let idx: Option<Vec<usize>> = f
                    .chars()
                    .map(|c| match c {
                        'x' | 'r' => Some(0),
                        'y' | 'g' => Some(1),
                        'z' | 'b' => Some(2),
                        _ => None,
                    })
                    .collect();
                let w = v.w() as usize;
                let Some(idx) =
                    idx.filter(|i| !i.is_empty() && i.len() <= 3 && i.iter().all(|&k| k < w))
                else {
                    return miss(format!(".{f}"));
                };
                let parts: Vec<Val> = idx.iter().map(|&i| self.extract(&v, i)).collect();
                self.combine(parts)
            }
        }
    }

    fn extract(&mut self, v: &Val, i: usize) -> Val {
        match v {
            Val::Lit(x) => Val::Lit(vec![x[i]]),
            v if v.w() == 1 => v.clone(),
            v => self.node("extract", 1, vec![inp("in", v), int("index", i as i64)]),
        }
    }

    /// Scalars -> one value (`combine2` / `combine3`, or a literal).
    fn combine(&mut self, parts: Vec<Val>) -> R {
        if parts.len() == 1 {
            return Ok(parts.into_iter().next().unwrap_or(Val::Lit(vec![0.0])));
        }
        if parts.iter().all(|p| matches!(p, Val::Lit(_))) {
            return Ok(Val::Lit(
                parts
                    .iter()
                    .filter_map(|p| p.known())
                    .map(|k| k[0])
                    .collect(),
            ));
        }
        let names = ["in1", "in2", "in3"];
        let inputs = parts.iter().zip(names).map(|(p, n)| inp(n, p)).collect();
        Ok(match parts.len() {
            2 => self.node("combine2", 2, inputs),
            3 => self.node("combine3", 3, inputs),
            _ => return miss("vector of more than 3 components"),
        })
    }

    /// Scalar components of the arguments of `vec` / `rgb`.
    fn flatten(&mut self, args: Vec<Val>, f: &str) -> Result<Vec<Val>, Missing> {
        let mut out = vec![];
        for a in args {
            let a = self.num(a, f)?;
            for i in 0..a.w() as usize {
                out.push(self.extract(&a, i));
            }
        }
        Ok(out)
    }

    fn mix(&mut self, a: Val, b: Val, t: Val) -> R {
        let (a, b, t) = (
            self.num(a, "mix")?,
            self.num(b, "mix")?,
            self.num(t, "mix")?,
        );
        if let (Val::Lit(x), Val::Lit(y), Val::Lit(z)) = (&a, &b, &t) {
            let w = x.len().max(y.len()).max(z.len());
            return Ok(Val::Lit(
                (0..w)
                    .map(|i| {
                        let s = comp(z, i);
                        comp(x, i) * (1.0 - s) + comp(y, i) * s
                    })
                    .collect(),
            ));
        }
        let w = a.w().max(b.w()).max(t.w());
        let a = self.promote(a, w)?;
        let b = self.promote(b, w)?;
        let t = if t.w() == 1 { t } else { self.promote(t, w)? };
        // MaterialX mix = bg*(1-mix) + fg*mix
        Ok(self.node("mix", w, vec![inp("fg", &b), inp("bg", &a), inp("mix", &t)]))
    }

    fn clamp(&mut self, x: Val, lo: Val, hi: Val) -> R {
        let (x, lo, hi) = (
            self.num(x, "clamp")?,
            self.num(lo, "clamp")?,
            self.num(hi, "clamp")?,
        );
        if let (Val::Lit(a), Val::Lit(l), Val::Lit(h)) = (&x, &lo, &hi) {
            let w = a.len().max(l.len()).max(h.len());
            return Ok(Val::Lit(
                (0..w)
                    .map(|i| comp(a, i).max(comp(l, i)).min(comp(h, i)))
                    .collect(),
            ));
        }
        let w = x.w().max(lo.w()).max(hi.w());
        let x = self.promote(x, w)?;
        let (lo, hi) = if lo.w() == 1 && hi.w() == 1 {
            (lo, hi)
        } else {
            (self.promote(lo, w)?, self.promote(hi, w)?)
        };
        Ok(self.node(
            "clamp",
            w,
            vec![inp("in", &x), inp("low", &lo), inp("high", &hi)],
        ))
    }

    fn smoothstep(&mut self, e0: Val, e1: Val, x: Val) -> R {
        let (e0, e1, x) = (
            self.num(e0, "smoothstep")?,
            self.num(e1, "smoothstep")?,
            self.num(x, "smoothstep")?,
        );
        if let (Val::Lit(a), Val::Lit(b), Val::Lit(v)) = (&e0, &e1, &x) {
            let w = a.len().max(b.len()).max(v.len());
            return Ok(Val::Lit(
                (0..w)
                    .map(|i| smooth(comp(a, i), comp(b, i), comp(v, i)))
                    .collect(),
            ));
        }
        let w = x.w().max(e0.w()).max(e1.w());
        let x = self.promote(x, w)?;
        if let (Some(a), Some(b)) = (e0.known(), e1.known()) {
            let up = a.iter().zip(&b).all(|(p, q)| p < q)
                || (a.len() == 1 && b.len() == 1 && a[0] < b[0]);
            let down = (a.len() == 1 && b.len() == 1 && a[0] > b[0])
                || a.iter().zip(&b).all(|(p, q)| p > q);
            if up || down {
                let (lo, hi) = if up { (e0, e1) } else { (e1, e0) };
                let (lo, hi) = if lo.w() == 1 && hi.w() == 1 {
                    (lo, hi)
                } else {
                    (self.promote(lo, w)?, self.promote(hi, w)?)
                };
                let s = self.node(
                    "smoothstep",
                    w,
                    vec![inp("in", &x), inp("low", &lo), inp("high", &hi)],
                );
                // MaterialX wants low < high: a falling step is 1 - the rising one
                return if up {
                    Ok(s)
                } else {
                    self.arith("subtract", Val::Lit(vec![1.0]), s, false, |p, q| p - q)
                };
            }
        }
        // general edges: t = clamp((x - e0) / (e1 - e0)), t*t*(3 - 2t)
        let d = self.arith("subtract", x, e0.clone(), false, |p, q| p - q)?;
        let r = self.arith("subtract", e1, e0, false, |p, q| p - q)?;
        let q = self.arith("divide", d, r, false, |p, q| p / q)?;
        let t = self.clamp(q, Val::Lit(vec![0.0]), Val::Lit(vec![1.0]))?;
        let tt = self.arith("multiply", t.clone(), t.clone(), true, |p, q| p * q)?;
        let k = self.arith("multiply", t, Val::Lit(vec![-2.0]), true, |p, q| p * q)?;
        let k = self.arith("add", k, Val::Lit(vec![3.0]), true, |p, q| p + q)?;
        self.arith("multiply", tt, k, true, |p, q| p * q)
    }

    /// `noise3d` / `fractal3d` at (p, k): a `z` slice per call site; remapped to 0..1.
    fn noise(&mut self, fbm: bool, p: Val, oct: u32, gain: f32, lac: f32) -> R {
        let p = self.num(p, "noise")?;
        self.noise_k += 1;
        let k = 17.0 * self.noise_k as f32 + 0.5;
        let pos = match (p.w(), &p) {
            (_, Val::Lit(x)) => Val::Lit(vec![
                x[0],
                *x.get(1).unwrap_or(&0.0),
                x.get(2).map_or(k, |z| z + k),
            ]),
            (1, _) => self.combine(vec![p, Val::Lit(vec![0.0]), Val::Lit(vec![k])])?,
            (2, _) => {
                let c = self.node("convert", 3, vec![inp("in", &p)]);
                self.arith("add", c, Val::Lit(vec![0.0, 0.0, k]), true, |a, b| a + b)?
            }
            _ => self.arith("add", p, Val::Lit(vec![0.0, 0.0, k]), true, |a, b| a + b)?,
        };
        let pin = Input::new("position", "vector3", pos.src());
        if !fbm {
            return Ok(self.node(
                "noise3d",
                1,
                vec![flt("amplitude", 0.5), flt("pivot", 0.5), pin],
            ));
        }
        // fractal3d sums `oct` signed octaves of amplitude gain^i: normalise, centre on 0.5
        let sum: f32 = (0..oct).map(|i| gain.powi(i as i32)).sum::<f32>().max(1e-3);
        let n = self.node(
            "fractal3d",
            1,
            vec![
                flt("amplitude", 0.5 / sum),
                int("octaves", oct as i64),
                flt("lacunarity", lac),
                flt("diminish", gain),
                pin,
            ],
        );
        self.arith("add", n, Val::Lit(vec![0.5]), true, |a, b| a + b)
    }

    fn voronoi(&mut self, p: Val, jitter: f32, f: &str) -> R {
        let w = p.w();
        if w != 2 && w != 3 {
            return miss("voronoi of a float");
        }
        let (cat, pin) = if w == 2 {
            ("worleynoise2d", inp("texcoord", &p))
        } else {
            ("worleynoise3d", inp("position", &p))
        };
        match f {
            "f1" => Ok(self.node(cat, 1, vec![pin, flt("jitter", jitter)])),
            "f2" => {
                let n = self.node(cat, 2, vec![pin, flt("jitter", jitter)]);
                Ok(self.extract(&n, 1))
            }
            "id" => Ok(self.node(cat, 1, vec![pin, flt("jitter", jitter), int("style", 1)])),
            _ => miss(format!("voronoi.{f}")),
        }
    }

    fn inline(&mut self, d: &Def, pos: &[Expr], named: &[(String, Expr)]) -> R {
        if self.depth > 32 {
            return miss(format!("{} (nesting)", d.name));
        }
        let mut scope = HashMap::new();
        for (i, (p, def)) in d.params.iter().enumerate() {
            let e = pos
                .get(i)
                .or_else(|| named.iter().rev().find(|x| &x.0 == p).map(|x| &x.1))
                .or(def.as_ref());
            let Some(e) = e else {
                return miss(format!("{}: missing argument", d.name));
            };
            let v = self.expr(e);
            scope.insert(p.clone(), v);
        }
        self.depth += 1;
        self.scopes.push(scope);
        for (_, name, e) in &d.locals {
            let v = self.expr(e);
            if let Some(s) = self.scopes.last_mut() {
                s.insert(name.clone(), v);
            }
        }
        let r = self.expr(&d.body);
        self.scopes.pop();
        self.depth -= 1;
        r
    }

    /// `sum|prod|min|max(i, a..b, expr)` over a constant range, unrolled.
    fn reduce(&mut self, f: &str, pos: &[Expr]) -> R {
        let (Expr::Var(i), Expr::Range(a, b)) = (&pos[0], &pos[1]) else {
            return miss(f);
        };
        let (a, b) = (self.expr(a)?.known(), self.expr(b)?.known());
        let (Some(a), Some(b)) = (a, b) else {
            return miss(format!("{f} over a non-constant range"));
        };
        let (a, b) = (a[0] as i64, b[0] as i64);
        if b <= a || b - a > 256 {
            return miss(format!("{f} over {a}..{b}"));
        }
        let mut acc: Option<Val> = None;
        for k in a..b {
            self.scopes
                .push(HashMap::from([(i.clone(), Ok(Val::Lit(vec![k as f32])))]));
            let v = self.expr(&pos[2]);
            self.scopes.pop();
            let v = v?;
            acc = Some(match acc {
                None => v,
                Some(s) => match f {
                    "sum" => self.arith("add", s, v, true, |x, y| x + y)?,
                    "prod" => self.arith("multiply", s, v, true, |x, y| x * y)?,
                    "min" => self.arith("min", s, v, true, f32::min)?,
                    _ => self.arith("max", s, v, true, f32::max)?,
                },
            });
        }
        acc.map_or_else(|| miss(f), Ok)
    }

    fn call(&mut self, name: &str, pos: &[Expr], named: &[(String, Expr)]) -> R {
        if let Some(d) = self.defs.get(name).copied() {
            return self.inline(d, pos, named);
        }
        if matches!(name, "sum" | "prod" | "min" | "max")
            && pos.len() == 3
            && matches!(pos[1], Expr::Range(..))
        {
            return self.reduce(name, pos);
        }
        let known = [
            "rgb",
            "vec",
            "mix",
            "clamp",
            "smoothstep",
            "step",
            "fract",
            "floor",
            "round",
            "abs",
            "sign",
            "sin",
            "cos",
            "sqrt",
            "exp",
            "min",
            "max",
            "pow",
            "mod",
            "atan2",
            "posterize",
            "length",
            "dot",
            "lum",
            "noise",
            "perlin",
            "fbm",
            "voronoi",
            "ramp",
        ];
        if !known.contains(&name) {
            return miss(name);
        }
        let n = pos.len();
        let bad = || miss(format!("{name} ({n} arguments)"));
        match name {
            "noise" | "perlin" | "fbm" => {
                let fbm = name == "fbm";
                let oct = if fbm {
                    self.named(name, named, "oct", 5.0)?
                } else {
                    1.0
                };
                let gain = if fbm {
                    self.named(name, named, "gain", 0.5)?
                } else {
                    0.5
                };
                let lac = if fbm {
                    self.named(name, named, "lac", 2.0)?
                } else {
                    2.0
                };
                // positional parameters after p, as the compiler reads them
                let mut extra = [oct, gain, lac];
                for (i, e) in pos.iter().enumerate().skip(1).take(3) {
                    match self.expr(e)?.known() {
                        Some(k) => extra[i - 1] = k[0],
                        None => return miss(format!("{name}(non-constant argument)")),
                    }
                }
                let Some(p) = pos.first() else { return bad() };
                let p = self.expr(p)?;
                self.noise(fbm, p, (extra[0] as u32).clamp(1, 10), extra[1], extra[2])
            }
            "voronoi" => {
                let Some(p) = pos.first() else { return bad() };
                let jitter = match pos.get(1) {
                    Some(e) => self.expr(e)?.known().map(|k| k[0]),
                    None => Some(self.named(name, named, "jitter", 1.0)?),
                };
                let Some(jitter) = jitter else {
                    return miss("voronoi(jitter=...)");
                };
                let p = self.expr(p)?;
                Ok(Val::Voronoi {
                    p: Box::new(p),
                    jitter,
                })
            }
            "clamp" => {
                if !(1..=3).contains(&n) {
                    return bad();
                }
                let mut a = self.all(pos)?;
                a.extend((a.len()..3).map(|i| Val::Lit(vec![if i == 1 { 0.0 } else { 1.0 }])));
                for (k, e) in named {
                    let i = match k.as_str() {
                        "lo" => 1,
                        "hi" => 2,
                        _ => continue,
                    };
                    a[i] = self.expr(e)?;
                }
                let [x, lo, hi]: [Val; 3] = a
                    .try_into()
                    .map_err(|_| Missing::from(["clamp".to_string()]))?;
                self.clamp(x, lo, hi)
            }
            _ => {
                let a = self.all(pos)?;
                self.simple(name, a)
            }
        }
    }

    fn simple(&mut self, name: &str, a: Vec<Val>) -> R {
        let n = a.len();
        let bad = || miss(format!("{name} ({n} arguments)"));
        let mut it = a.into_iter();
        let mut next = || {
            it.next()
                .ok_or_else(|| Missing::from([format!("{name} ({n} arguments)")]))
        };
        match name {
            "rgb" | "vec" => {
                let args: Vec<Val> = std::iter::from_fn(|| next().ok()).collect();
                let mut parts = self.flatten(args, name)?;
                if name == "rgb" && parts.len() == 1 {
                    parts = vec![parts[0].clone(); 3];
                }
                if !(2..=3).contains(&parts.len()) || (name == "rgb" && parts.len() != 3) {
                    return bad();
                }
                self.combine(parts)
            }
            "mix" if n == 3 => {
                let (a, b, t) = (next()?, next()?, next()?);
                self.mix(a, b, t)
            }
            "smoothstep" if n == 3 => {
                let (a, b, x) = (next()?, next()?, next()?);
                self.smoothstep(a, b, x)
            }
            // step(e, x) = x >= e
            "step" if n == 2 => {
                let (e, x) = (next()?, next()?);
                self.cmp(true, x, e)
            }
            "fract" if n == 1 => self.unary("fract", next()?, |x| x - x.floor()),
            "floor" if n == 1 => self.unary("floor", next()?, f32::floor),
            "round" if n == 1 => self.unary("round", next()?, f32::round),
            "abs" if n == 1 => self.unary("absval", next()?, f32::abs),
            "sign" if n == 1 => {
                self.unary("sign", next()?, |x| if x == 0.0 { 0.0 } else { x.signum() })
            }
            "sin" if n == 1 => self.unary("sin", next()?, f32::sin),
            "cos" if n == 1 => self.unary("cos", next()?, f32::cos),
            "sqrt" if n == 1 => self.unary("sqrt", next()?, |x| x.max(0.0).sqrt()),
            "exp" if n == 1 => self.unary("exp", next()?, f32::exp),
            "min" | "max" if n >= 2 => {
                let mut acc = next()?;
                for _ in 1..n {
                    let b = next()?;
                    acc = if name == "min" {
                        self.arith("min", acc, b, true, f32::min)?
                    } else {
                        self.arith("max", acc, b, true, f32::max)?
                    };
                }
                Ok(acc)
            }
            "pow" if n == 2 => {
                let (a, b) = (next()?, next()?);
                self.arith("power", a, b, false, f32::powf)
            }
            "mod" if n == 2 => {
                let (a, b) = (next()?, next()?);
                self.arith("modulo", a, b, false, |p, q| {
                    if q == 0.0 {
                        0.0
                    } else {
                        p - q * (p / q).floor()
                    }
                })
            }
            "atan2" if n == 2 => {
                let (y, x) = (self.num(next()?, name)?, self.num(next()?, name)?);
                if let (Val::Lit(p), Val::Lit(q)) = (&y, &x) {
                    return Ok(fold2(p, q, f32::atan2));
                }
                let w = y.w().max(x.w());
                let (y, x) = (self.promote(y, w)?, self.promote(x, w)?);
                Ok(self.node("atan2", w, vec![inp("iny", &y), inp("inx", &x)]))
            }
            // round(clamp(x) * (n-1)) / (n-1)
            "posterize" if n == 2 => {
                let (x, k) = (next()?, next()?);
                let Some(k) = k.known() else {
                    return miss("posterize(x, non-constant n)");
                };
                let m = k[0].max(2.0) - 1.0;
                let c = self.clamp(x, Val::Lit(vec![0.0]), Val::Lit(vec![1.0]))?;
                let s = self.arith("multiply", c, Val::Lit(vec![m]), true, |p, q| p * q)?;
                let r = self.unary("round", s, f32::round)?;
                self.arith("divide", r, Val::Lit(vec![m]), false, |p, q| p / q)
            }
            "length" if n == 1 => {
                let v = self.num(next()?, name)?;
                if let Val::Lit(x) = &v {
                    return Ok(Val::Lit(vec![x.iter().map(|c| c * c).sum::<f32>().sqrt()]));
                }
                if v.w() == 1 {
                    return self.unary("absval", v, f32::abs);
                }
                Ok(self.node("magnitude", 1, vec![inp("in", &v)]))
            }
            "dot" if n == 2 => {
                let (a, b) = (self.num(next()?, name)?, self.num(next()?, name)?);
                self.dot(a, b)
            }
            "lum" if n == 1 => {
                let c = self.num(next()?, name)?;
                if c.w() != 3 {
                    return miss("lum of a non-colour");
                }
                self.dot(c, Val::Lit(vec![0.2126, 0.7152, 0.0722]))
            }
            // ramp(t, c0..cn): evenly spaced stops, linear in between
            "ramp" if n >= 3 => {
                let t = next()?;
                let stops: Vec<Val> = std::iter::from_fn(|| next().ok()).collect();
                let segs = (stops.len() - 1) as f32;
                let c = self.clamp(t, Val::Lit(vec![0.0]), Val::Lit(vec![1.0]))?;
                let s = self.arith("multiply", c, Val::Lit(vec![segs]), true, |p, q| p * q)?;
                let mut it = stops.into_iter();
                let mut acc = it.next().unwrap_or(Val::Lit(vec![0.0]));
                for (i, ci) in it.enumerate() {
                    let d = self.arith(
                        "subtract",
                        s.clone(),
                        Val::Lit(vec![i as f32]),
                        false,
                        |p, q| p - q,
                    )?;
                    let f = self.clamp(d, Val::Lit(vec![0.0]), Val::Lit(vec![1.0]))?;
                    acc = self.mix(acc, ci, f)?;
                }
                Ok(acc)
            }
            _ => bad(),
        }
    }

    fn dot(&mut self, a: Val, b: Val) -> R {
        if a.w() != b.w() {
            return miss("dot of different widths");
        }
        if let (Val::Lit(x), Val::Lit(y)) = (&a, &b) {
            return Ok(Val::Lit(vec![x.iter().zip(y).map(|(p, q)| p * q).sum()]));
        }
        if a.w() == 1 {
            return self.arith("multiply", a, b, true, |p, q| p * q);
        }
        Ok(self.node("dotproduct", 1, vec![inp("in1", &a), inp("in2", &b)]))
    }

    /// Node of the final value of an output, named `hint`, converted to `w_out` components:
    /// `srgb` colours go through `srgb_texture_to_lin_rec709` (the `.ftex` computes on sRGB
    /// values), `unit` values are clamped to 0..1 like the baked maps, `offset` is added.
    pub fn finish(
        &mut self,
        v: Val,
        hint: &str,
        srgb: bool,
        unit: bool,
        offset: f32,
    ) -> Result<Val, Missing> {
        self.hint = hint.to_string();
        let v = self.num(v, hint)?;
        if srgb {
            if v.w() == 2 {
                return miss(format!("{hint} is a vec2"));
            }
            let v = self.promote(v, 3)?;
            let v = if unit {
                self.clamp(v, Val::Lit(vec![0.0]), Val::Lit(vec![1.0]))?
            } else {
                v
            };
            if let Val::Lit(c) = &v {
                return Ok(Val::Lit(
                    c.iter().map(|&x| srgb_to_linear(x.max(0.0))).collect(),
                ));
            }
            let name = self.g.add(
                &format!("{hint}_color3"),
                "convert",
                "color3",
                vec![inp("in", &v)],
            );
            let c = Input::new("in", "color3", Src::Node(name));
            let name = self.g.add(
                &format!("{hint}_linear"),
                "srgb_texture_to_lin_rec709",
                "color3",
                vec![c],
            );
            return Ok(Val::Node {
                name,
                w: 3,
                k: None,
            });
        }
        if v.w() != 1 {
            return miss(format!("{hint} is a vector"));
        }
        let v = if unit {
            self.clamp(v, Val::Lit(vec![0.0]), Val::Lit(vec![1.0]))?
        } else {
            v
        };
        if offset != 0.0 {
            return self.arith("add", v, Val::Lit(vec![offset]), true, |a, b| a + b);
        }
        Ok(v)
    }
}

/// sRGB transfer function, decoded (0..1 encoded -> linear; above 1 continues the power).
pub fn srgb_to_linear(x: f32) -> f32 {
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}
