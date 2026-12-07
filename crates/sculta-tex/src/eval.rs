//! Compilation AST -> arbre typé (types statiques, constantes repliées, périodes de tuilage)
//! puis évaluation par échantillon.
use crate::font;
use crate::noise::{self, BrkP};
use crate::parse::{Def, Error, Expr, Op, Program, Value, err, named_color};
use std::collections::HashMap;

pub type V = [f32; 8];
const Z: V = [0.0; 8];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ty {
    F,
    V2,
    V3,
    Vor,
    Brk,
    /// Grille : indice dans `Cx::grids` (taille de case, nombre de cases).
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
/// `.inside` (= i >= 0) et `.cell` (constante) sont dérivés à la compilation.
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

/// Grille `n` cases dans le rectangle d'origine `at`, cases de taille `cell` (unités de p).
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

/// Coordonnée de bruit : q = p * sc, période entière `per` (0 = aucune).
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
    /// sel(i, a0..an) : indice, choix (nœud, largeur), largeur du résultat.
    Sel(Box<N>, Vec<(N, u8)>, u8),
    Text(Box<TextN>),
}

/// Texte : chaîne fixe (glyphes déjà placés, largeur), nombre entier évalué par pixel,
/// ou chaîne choisie par pixel (indice comme sel(), chaînes déjà placées).
#[derive(Debug)]
pub enum TextSrc {
    Fixed(Vec<font::Placed>, f32),
    Num(N),
    Pick(N, Vec<(Vec<font::Placed>, f32)>),
}

#[derive(Debug)]
pub struct TextN {
    pub src: TextSrc,
    /// Coordonnée d'évaluation et position du texte (vec2, par pixel).
    pub p: N,
    pub at: N,
    /// Unités de police par unité de coordonnée (CAP / size) ; 0 = seul `fit` fixe la taille.
    pub k: f32,
    pub cs: [f32; 2],
    /// Rotation par pixel (degrés) ; sinon `cs`.
    pub rot: Option<N>,
    /// Boîte (largeur, hauteur en unités de p) où le texte doit tenir, et largeur du nœud.
    pub fit: Option<(N, u8)>,
    pub aspect: f32,
    /// Demi-épaisseur du trait et espacement, en unités de police.
    pub hw: f32,
    pub gap: f32,
    pub align: f32,
    pub slant: f32,
    /// Taille d'un pixel en unités de p, multipliée par la résolution.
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
    pub size: u32,
    pub tile: bool,
    pub aa: u32,
    pub bump: f32,
}

struct Var {
    slot: u16,
    ty: Ty,
    lin: Lin,
    k: Option<V>,
}

/// Valeur chaîne : fixe, ou choisie par pixel (slot de l'indice, choix).
#[derive(Clone)]
enum StrV {
    One(String),
    Pick(u16, Vec<String>),
}

/// Liaison d'un nom local (argument de def, indice de réduction).
enum Bound {
    V(Var),
    S(StrV),
}

/// Itérations de réductions développées au total par programme.
const MAX_UNROLL: u32 = 4096;

struct Cx {
    seed: u32,
    site: u32,
    scale: f32,
    tile: bool,
    line: usize,
    vars: HashMap<String, Var>,
    /// Variables chaînes (`param label = "17"`, `s = "EVEN"`), utilisables dans text().
    strs: HashMap<String, StrV>,
    nslots: u16,
    blurs: Vec<BlurPass>,
    /// Instructions compilées (y compris les slots cachés des arguments de def).
    out: Vec<(u16, N)>,
    defs: HashMap<String, Def>,
    /// Defs en cours de développement (détection de récursion).
    stack: Vec<String>,
    unrolled: u32,
    grids: Vec<GridP>,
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
        Some((d, c)) if d <= 2 => format!(" (voulais-tu '{c}' ?)"),
        _ => String::new(),
    }
}

fn konst(n: &N) -> Option<V> {
    if let N::Const(v) = n { Some(*v) } else { None }
}

fn row(l: &Lin, w: u8, i: usize) -> [f32; 2] {
    if w == 1 { l[0] } else { l[i.min(2)] }
}

pub fn compile(p: &Program, seed: u32) -> Result<Compiled, Error> {
    compile_with(p, seed, &[])
}

/// Compile avec des valeurs de `param` surchargées (`--set nom=val`).
pub fn compile_with(p: &Program, seed: u32, set: &[(String, Value)]) -> Result<Compiled, Error> {
    for (n, _) in set {
        if !p.params.iter().any(|q| &q.name == n) {
            let names: Vec<&str> = p.params.iter().map(|q| q.name.as_str()).collect();
            return err(
                0,
                format!(
                    "param '{n}' : absent du .ftex (params : {})",
                    if names.is_empty() {
                        "aucun".to_string()
                    } else {
                        names.join(", ")
                    }
                ),
            );
        }
    }
    let mut cx = Cx {
        seed: noise::hash_u32(seed.wrapping_mul(0x9E37_79B9) ^ 0x5bd1_e995),
        site: 0,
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
        grids: vec![],
    };
    for d in &p.defs {
        if matches!(d.name.as_str(), "uv" | "pos") || FUNCS.contains(&d.name.as_str()) {
            return err(
                d.line,
                format!("'{}' est réservé, choisis un autre nom", d.name),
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
                format!("'{}' est réservé, choisis un autre nom", s.name),
            );
        }
        // surcharge d'un param : convertie vers le type déclaré (nombre, couleur ou chaîne)
        let ov = match p.params.iter().find(|q| q.name == s.name) {
            Some(q) => match set.iter().rev().find(|x| x.0 == s.name) {
                Some((_, v)) => Some(match q.def.coerce(v) {
                    Ok(Value::Num(x)) => Expr::Num(x),
                    Ok(Value::Color(c)) => Expr::Col(c),
                    Ok(Value::Str(t)) => Expr::Str(t),
                    Err(e) => return err(0, format!("param {} : {e}", s.name)),
                }),
                None => None,
            },
            None => None,
        };
        let e = ov.as_ref().unwrap_or(&s.expr);
        let slot = cx.nslots;
        cx.nslots += 1;
        if let Some(t) = cx.str_val(e)? {
            // une chaîne n'occupe pas de slot utile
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
                format!(
                    "la sortie '{name}' doit être un float, c'est un {}",
                    v.ty.name()
                ),
            ),
            Some(v) => Ok(Some(v.slot)),
        }
    };
    let base = match cx.vars.get("base") {
        None => return err(0, "sortie 'base' manquante (ex. base = rgb(0.8,0.7,0.5))"),
        Some(v) if !matches!(v.ty, Ty::F | Ty::V3) => {
            return err(
                0,
                format!(
                    "'base' doit être rgb (vec3) ou float, c'est un {}",
                    v.ty.name()
                ),
            );
        }
        Some(v) => (v.slot, v.ty),
    };
    Ok(Compiled {
        rough: get("rough", true)?,
        metal: get("metal", true)?,
        height: get("height", true)?,
        alpha: get("alpha", true)?,
        base,
        stmts: cx.out,
        nslots: cx.nslots as usize,
        blurs: cx.blurs,
        size: p.size,
        tile: p.tile,
        aa: p.aa,
        bump: p.bump,
    })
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
                "{what} : nombre ou vecteur attendu, reçu {}",
                r.1.name()
            ));
        }
        Ok(r)
    }

    fn fold(&self, n: N, ty: Ty, lin: Lin) -> R {
        // Repli des constantes : si l'arbre ne dépend ni du pixel ni d'un slot, on l'évalue maintenant.
        if pure_const(&n) && !matches!(n, N::Const(_)) {
            let mut slots: [V; 0] = [];
            let c = Ctx {
                uv: [0.0; 2],
                px: [0; 2],
                slots: &mut slots,
                blurs: &[],
                res: 1,
                tile: false,
            };
            let v = ev(&n, &c);
            return Ok((N::Const(v), ty, LZ));
        }
        Ok((n, ty, lin))
    }

    fn expr(&mut self, e: &Expr) -> R {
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
            Expr::Str(_) => self.e("une chaîne ne s'utilise que comme 1er argument de text()"),
            Expr::Range(..) => {
                self.e("a..b ne s'utilise que dans sum/prod/min/max(i, a..b, expression)")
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
                        "'{n}' est une chaîne : elle ne s'utilise que dans text({n}, ...)"
                    )),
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
                            format!(" ({n} est une fonction : écris {n}(...))")
                        } else {
                            suggest(n, names.into_iter())
                        };
                        self.e(format!("variable inconnue '{n}'{hint}"))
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
                let ra = self.num(a, "opérateur")?;
                let rb = self.num(b, "opérateur")?;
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
                            "champ '{f}' inconnu pour {} (champs : {})",
                            t.name(),
                            list.join(", ")
                        ));
                    };
                    let idx = [off, off + 1, off + 2];
                    let nt = Ty::from_w(w);
                    // `.local` : la 3e ligne garde l'échelle (d local / d uv) pour l'anti-crénelage de text()
                    let lin = match (t, f.as_str()) {
                        (Ty::Brk | Ty::Grid(_), "local") => [[0.0; 2], [0.0; 2], l[2]],
                        (_, "cell") => cell_lin(&l),
                        _ => LZ,
                    };
                    return self.fold(N::Swz(Box::new(n), idx, w), nt, lin);
                }
                let w = t.w();
                if f.len() > 3 {
                    return self.e(format!("swizzle '.{f}' trop long (max 3 composantes)"));
                }
                let mut idx = [0u8; 3];
                let mut nl = LZ;
                for (i, ch) in f.chars().enumerate() {
                    let k = match ch {
                        'x' | 'r' => 0,
                        'y' | 'g' => 1,
                        'z' | 'b' => 2,
                        _ => {
                            return self.e(format!("composante '.{ch}' invalide (x y z ou r g b)"));
                        }
                    };
                    if k >= w {
                        return self.e(format!(
                            "'.{f}' : un {} n'a pas de composante '{ch}'",
                            t.name()
                        ));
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
                "types incompatibles : {} et {}",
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
            // échelle indicative (voir `.local`) : suit + - et * / par une constante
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
                "{fname} attend une coordonnée float ou vec2, reçu {}",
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

    /// Paramètres nommés constants. `spec` = (nom, défaut). Les positionnels après les
    /// `skip` premiers remplissent les paramètres dans l'ordre.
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
                "{fname} : trop d'arguments ({} max)",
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
                    "{fname} : '{}' doit être une constante (nombre, rand(), pick())",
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
                    "{fname} : argument '{n}' inconnu (possibles : {})",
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
                format!("{lo} à {hi}")
            };
            return self.e(format!(
                "{fname} attend {n} argument(s), reçu {}",
                pos.len()
            ));
        }
        Ok(())
    }

    fn call(&mut self, name: &str, pos: &[Expr], named: &[(String, Expr)]) -> R {
        let simple = |cx: &Cx| -> Result<(), Error> {
            if let Some((n, _)) = named.first() {
                return cx.e(format!("{name} n'a pas d'argument nommé '{n}'"));
            }
            Ok(())
        };
        match name {
            "rgb" | "vec" => {
                simple(self)?;
                if name == "rgb" && pos.len() == 1 {
                    let (a, t, l) = self.num(&pos[0], "rgb")?;
                    if t != Ty::F {
                        return self.e(
                            "rgb(x) attend un float (gris) ; pour un vec3 utilise-le directement",
                        );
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
                        "{name}(...) : {} composantes au total, attendu {}",
                        w,
                        if name == "rgb" {
                            "3 (ou 1 pour un gris)"
                        } else {
                            "2 ou 3"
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
                "{name}(i, a..b, expression) : attend un indice, un intervalle et une expression"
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
                            _ => return self.e(format!("clamp : argument '{n}' inconnu (lo, hi)")),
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
                    return self.e(format!(
                        "{name} : types incompatibles ({})",
                        names.join(", ")
                    ));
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
                        return self.e("lum attend une couleur rgb");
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
                        "dot : types différents ({}, {})",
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
                    return self.e(format!(
                        "warp attend une coordonnée vec2, reçu {}",
                        t.name()
                    ));
                }
                let c = self.coord(p, t, &l, name)?;
                let s = self.next_seed(pr[3] as u32);
                // freq entière pour rester périodique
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
                        "{name} attend une coordonnée vec2, reçu {}",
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
                // échelle de `.local` par rapport à uv (3e ligne, lue par text())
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
                        _ => return self.e(format!("grid : '{n}' doit être un vec2 constant")),
                    };
                    if n == "at" { at = v } else { size = v }
                }
                let pr = self.params(name, pos, 1, &consts, &[("nx", 1.0), ("ny", 1.0)])?;
                let (p, t, mut l) = self.expr(&pos[0])?;
                if t != Ty::V2 {
                    return self.e(format!(
                        "grid attend une coordonnée vec2, reçu {}",
                        t.name()
                    ));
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
                // échelle de `.local` par rapport à uv (3e ligne, lue par text())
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
                    return self.e("stripes attend un float (ex. stripes(pos.x*8))");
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
                    radius: pr[0].max(0.0),
                });
                Ok((N::Blur(k, w), t, LZ))
            }
            "sel" => {
                simple(self)?;
                if pos.len() < 2 {
                    return self.e("sel(i, a0, a1, ...) attend un indice et au moins un choix");
                }
                let (i, ti, _) = self.num(&pos[0], name)?;
                if ti != Ty::F {
                    return self.e(format!(
                        "sel : l'indice doit être un float, reçu {}",
                        ti.name()
                    ));
                }
                let mut opts = vec![];
                let mut w = 1u8;
                for e in &pos[1..] {
                    let (a, t, _) = self.num(e, name)?;
                    if t.w() != 1 && w != 1 && t.w() != w {
                        return self
                            .e("sel : les choix doivent avoir le même type (ou être des floats)");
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
                    return self.e("pick attend au moins un argument");
                }
                let s = self.next_seed(0);
                let i = ((noise::u01(s) * pos.len() as f32) as usize).min(pos.len() - 1);
                // on compile tous les choix pour garder une suite de graines stable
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
                self.e(format!("fonction inconnue '{name}'{hint}"))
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
    /// Range une valeur par pixel dans un slot caché (évaluée une fois, relue ensuite).
    fn let_slot(&mut self, n: N) -> Result<u16, Error> {
        if let N::Slot(s) = n {
            return Ok(s);
        }
        if self.nslots >= 60000 {
            return self.e("programme trop gros après développement (trop de slots)");
        }
        let slot = self.nslots;
        self.nslots += 1;
        self.out.push((slot, n));
        Ok(slot)
    }

    fn is_str(&self, e: &Expr) -> bool {
        match e {
            Expr::Str(_) => true,
            Expr::Var(v) => self.strs.contains_key(v),
            Expr::Call(f, pos, _) => f == "sel" && pos.iter().skip(1).any(|a| self.is_str(a)),
            _ => false,
        }
    }

    /// Expression chaîne : littéral, variable chaîne, ou `sel(i, "a", "b", …)` (indice
    /// constant : choisi maintenant ; sinon choisi par pixel dans text()).
    fn str_val(&mut self, e: &Expr) -> Result<Option<StrV>, Error> {
        match e {
            Expr::Str(s) => Ok(Some(StrV::One(s.clone()))),
            Expr::Var(v) => Ok(self.strs.get(v).cloned()),
            Expr::Call(f, pos, named) if f == "sel" && named.is_empty() && self.is_str(e) => {
                let mut opts = vec![];
                for a in &pos[1..] {
                    match self.str_val(a)? {
                        Some(StrV::One(s)) => opts.push(s),
                        Some(StrV::Pick(..)) => {
                            return self.e("sel : un choix ne peut pas être une chaîne par pixel");
                        }
                        None => {
                            let (n, t, _) = self.expr(a)?;
                            match (konst(&n), t) {
                                (Some(k), Ty::F) => opts.push(int_text(k[0])),
                                _ => {
                                    return self.e(
                                        "sel : avec des chaînes, les autres choix sont des chaînes ou des nombres constants",
                                    );
                                }
                            }
                        }
                    }
                }
                let (i, ti, _) = self.num(&pos[0], "sel")?;
                if ti != Ty::F {
                    return self.e(format!(
                        "sel : l'indice doit être un float, reçu {}",
                        ti.name()
                    ));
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

    /// Argument de def, compilé une seule fois : constante, chaîne, ou slot caché.
    fn arg(&mut self, e: &Expr) -> Result<Bound, Error> {
        if let Some(s) = self.str_val(e)? {
            return Ok(Bound::S(s));
        }
        let (n, ty, lin) = self.expr(e)?;
        let k = konst(&n);
        let slot = if k.is_some() { 0 } else { self.let_slot(n)? };
        Ok(Bound::V(Var { slot, ty, lin, k }))
    }

    /// Appel d'une fonction utilisateur : arguments liés, puis corps compilé sur place.
    fn call_def(&mut self, d: &Def, pos: &[Expr], named: &[(String, Expr)]) -> R {
        let name = &d.name;
        if self.stack.iter().any(|n| n == name) {
            return self.e(format!("def {name} : récursion interdite"));
        }
        if pos.len() > d.params.len() {
            return self.e(format!(
                "{name}() : trop d'arguments ({} max)",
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
                    "{name}() : argument '{n}' inconnu (possibles : {})",
                    list.join(", ")
                ));
            };
            if vals[i].is_some() {
                return self.e(format!("{name}() : argument '{n}' donné deux fois"));
            }
            vals[i] = Some(self.arg(e)?);
        }
        let line = self.line;
        self.stack.push(name.clone());
        let mut saved = vec![];
        let mut r: Result<(), Error> = Ok(());
        // les défauts sont évalués après liaison des paramètres précédents
        for ((pn, dflt), v) in d.params.iter().zip(vals) {
            let b = match (v, dflt) {
                (Some(b), _) => Ok(b),
                (None, Some(e)) => self.arg(e),
                (None, None) => self.e(format!("{name}() : argument '{pn}' manquant")),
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
            self.expr(&d.body)
        });
        self.line = line;
        self.stack.pop();
        for (pn, old) in saved.into_iter().rev() {
            self.unbind(pn, old);
        }
        r.map_err(|mut e| {
            if e.line == d.line && d.line != line {
                e.msg = format!("{} (dans {name}(), appelée ligne {line})", e.msg);
            }
            e
        })
    }

    /// sum/prod/min/max(i, a..b, expr) : développé à la compilation, i constant par tour.
    fn reduce(&mut self, name: &str, pos: &[Expr]) -> R {
        let (Expr::Var(v), Expr::Range(a, b)) = (&pos[0], &pos[1]) else {
            return self.e(format!(
                "{name}(i, a..b, expression) : le 1er argument est le nom de l'indice"
            ));
        };
        if matches!(v.as_str(), "uv" | "pos") {
            return self.e(format!("'{v}' est réservé, choisis un autre nom d'indice"));
        }
        let bound = |cx: &mut Cx, e: &Expr| -> Result<i64, Error> {
            let (n, t, _) = cx.expr(e)?;
            match (konst(&n), t) {
                (Some(k), Ty::F) if k[0].is_finite() => Ok(k[0].round() as i64),
                _ => cx.e(format!(
                    "{name} : les bornes a..b doivent être des constantes"
                )),
            }
        };
        let (lo, hi) = (bound(self, a)?, bound(self, b)?);
        if hi <= lo {
            return self.e(format!("{name} : intervalle {lo}..{hi} vide (b exclu)"));
        }
        self.unrolled = self.unrolled.saturating_add((hi - lo).min(1 << 20) as u32);
        if hi - lo > 256 || self.unrolled > MAX_UNROLL {
            return self.e(format!(
                "{name} : trop d'itérations (256 max par réduction, {MAX_UNROLL} au total)"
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
    /// text(s, at=vec(0.5,0.5), size=0.2, rot=0, align=0, aspect=1, weight=0.12, font=0, p=uv)
    fn text(&mut self, pos: &[Expr], named: &[(String, Expr)]) -> R {
        self.argc("text", pos, 1, 1)?;
        let mut consts = vec![];
        let (mut p, mut at) = (None, None);
        let (mut fit, mut rot, mut rot_k) = (None, None, 0.0f32);
        for (n, e) in named {
            match n.as_str() {
                "fit" | "rot" => {
                    let (a, t, _) = self.num(e, "text")?;
                    if t == Ty::V3 || (n == "rot" && t != Ty::F) {
                        return self.e(format!(
                            "text : '{n}' doit être un {}, reçu {}",
                            if n == "rot" { "float" } else { "vec2 ou float" },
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
                        return self
                            .e(format!("text : '{n}' doit être un vec2, reçu {}", t.name()));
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
            "text(s, at=, p=,",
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
                        "text : le 1er argument est une chaîne ou un nombre, reçu {}",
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
        // empreinte d'un pixel dans l'espace de `p` : dérivée connue (uv, pos*k), sinon
        // échelle de `.local`, sinon on suppose p = uv
        let mut foot = [lp[0][0].hypot(lp[0][1]), lp[1][0].hypot(lp[1][1])];
        if foot[0] <= 0.0 || foot[1] <= 0.0 {
            foot = lp[2];
        }
        if foot[0] <= 0.0 || foot[1] <= 0.0 {
            foot = [1.0, 1.0];
        }
        // avec `fit` et sans `size`, seule la boîte fixe la taille
        let k = if fit.is_some() && !consts.iter().any(|c| c.0 == "size") {
            0.0
        } else {
            font::CAP / size
        };
        let aspect = if pr[3] > 0.0 { pr[3] } else { 1.0 };
        let r = (pr[1] + rot_k).to_radians();
        Ok((
            N::Text(Box::new(TextN {
                src,
                p,
                at: at.unwrap_or(half),
                k,
                cs: [r.cos(), r.sin()],
                rot,
                fit,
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

fn cell_lin(_l: &Lin) -> Lin {
    LZ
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

// ---------------------------------------------------------------- évaluation

pub struct Buf {
    pub res: usize,
    pub ch: usize,
    pub data: Vec<f32>,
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
    pub slots: &'a [V],
    pub blurs: &'a [Buf],
    pub res: u32,
    pub tile: bool,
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

pub fn ev(n: &N, x: &Ctx) -> V {
    match n {
        N::Const(v) => *v,
        N::Slot(s) => x.slots[*s as usize],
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
            let a = ev(a, x);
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
        N::Bi(f, a, b, wa, wb, w) => {
            let (a, b) = (ev(a, x), ev(b, x));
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
        N::Tri(f, args, ws, w) => {
            let (a, b, c) = (ev(&args[0], x), ev(&args[1], x), ev(&args[2], x));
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
                let v = ev(p, x);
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
            let a = ev(a, x);
            let mut o = Z;
            for i in 0..*w as usize {
                o[i] = a[idx[i] as usize];
            }
            o
        }
        N::Length(a, w) => {
            let a = ev(a, x);
            let mut o = Z;
            o[0] = (0..*w as usize).map(|i| a[i] * a[i]).sum::<f32>().sqrt();
            o
        }
        N::Dot(a, b, w) => {
            let (a, b) = (ev(a, x), ev(b, x));
            let mut o = Z;
            o[0] = (0..*w as usize).map(|i| a[i] * b[i]).sum();
            o
        }
        N::Lum(a) => {
            let a = ev(a, x);
            let mut o = Z;
            o[0] = 0.2126 * a[0] + 0.7152 * a[1] + 0.0722 * a[2];
            o
        }
        N::Hash(a, w, s) => {
            let a = ev(a, x);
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
            let p = ev(p, x);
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
                // dehors : distance au rectangle (le cadre garde toute son épaisseur),
                // `.local` et `.center` très loin pour qu'un text() n'y dessine rien
                let dx = (-u).max(u - g.n[0]).max(0.0) * g.cell[0];
                let dy = (-v).max(v - g.n[1]).max(0.0) * g.cell[1];
                [-1.0, -1.0, -1.0, -9.0, -9.0, dx.hypot(dy), 1e9, 1e9]
            }
        }
        N::Warp(c, amount, oct, fq, s) => {
            let p = ev(&c.p, x);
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
            let a = ev(a, x);
            let mut o = Z;
            o[0] = noise::stripes(a[0], *w, *soft);
            o
        }
        N::Gauss(s) => {
            let mut o = Z;
            o[0] = noise::gauss(x.px[0], x.px[1], *s);
            o
        }
        N::Blur(k, _) => x.blurs[*k as usize].sample(x.uv, x.tile),
        N::Sel(i, opts, w) => {
            let (n, wn) = &opts[sel_idx(ev(i, x)[0], opts.len())];
            let v = ev(n, x);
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
            o[0] = text_mask(t, x);
            o
        }
    }
}

/// Masque 0..1 d'un texte : distance au trait le plus proche, lissée sur ~1 pixel.
fn text_mask(t: &TextN, x: &Ctx) -> f32 {
    let f = font::font();
    let mut num = [(0u16, 0.0f32); 9];
    let (items, w): (&[font::Placed], f32) = match &t.src {
        TextSrc::Fixed(items, w) => (items, *w),
        TextSrc::Pick(i, opts) => {
            let o = &opts[sel_idx(ev(i, x)[0], opts.len())];
            (&o.0, o.1)
        }
        TextSrc::Num(n) => {
            // entier arrondi, chiffres placés sur la pile
            let v = ev(n, x)[0];
            if !v.is_finite() {
                return 0.0;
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
        return 0.0;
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
        // boîte englobante du texte tourné (traits compris) ramenée dans la boîte `fit`
        let v = ev(fit, x);
        let (bw, bh) = (v[0].abs() * t.aspect, bc(&v, *fw, 1).abs());
        let (tw, th) = (w + 2.0 * t.hw, font::CAP + 2.0 * t.hw);
        let (c, s) = (cs[0].abs(), cs[1].abs());
        let kf = ((tw * c + th * s) / bw).max((tw * s + th * c) / bh);
        if !kf.is_finite() {
            return 0.0;
        }
        k = k.max(kf);
    }
    let (p, a) = (ev(&t.p, x), ev(&t.at, x));
    // repère du texte : aspect, puis rotation inverse, y vers le haut, unités de police
    let (dx, dy) = ((p[0] - a[0]) * t.aspect, a[1] - p[1]);
    let gy = (cs[0] * dy - cs[1] * dx) * k + 0.5 * font::CAP;
    let px = k * t.px / x.res as f32;
    let reach = t.hw + px;
    if !(font::Y_MIN - reach..=font::Y_MAX + reach).contains(&gy) {
        return 0.0;
    }
    let gx = (cs[0] * dx + cs[1] * dy) * k - t.slant * (gy - 0.5 * font::CAP)
        + 0.5 * w * (t.align + 1.0);
    if gx < -reach - 2.0 || gx > w + reach + 2.0 {
        return 0.0;
    }
    let d = f.dist(items, gx, gy, reach);
    (0.5 + (t.hw - d) / px).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use crate::parse::{Value, parse};
    use crate::{build, compile_with, render};

    fn px(img: &crate::output::Images, u: f32, v: f32) -> [f32; 3] {
        let r = img.res as usize;
        img.base[((v * r as f32) as usize).min(r - 1) * r + ((u * r as f32) as usize).min(r - 1)]
    }

    #[test]
    fn eval_hex_named_colors() {
        // hex = octet/255, sans gamma, comme rgb()
        let img = render(&build("base = #808080", 1).unwrap(), 16, 1);
        assert!((px(&img, 0.5, 0.5)[0] * 255.0 - 128.0).abs() < 1e-3);
        let img = render(&build("base = mix(#000, rouge, 1)", 1).unwrap(), 16, 1);
        assert!(px(&img, 0.5, 0.5)[0] > 0.7 && px(&img, 0.5, 0.5)[1] < 0.1);
        // une variable du même nom l'emporte sur la couleur nommée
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
        assert!(e.msg.contains("couleur attendue"), "{e}");
        assert!(compile_with(&p, 1, &[("x".to_string(), s("1"))]).is_err());
        // une chaîne hors de text() est refusée avec un message clair
        let e = build("param l = \"8\"\nbase = rgb(l)", 1).err().unwrap();
        assert!(e.msg.contains("chaîne"), "{e}");
    }

    #[test]
    fn eval_sel_mod() {
        let c = build("base = sel(uv.x*3, #ff0000, #00ff00, #0000ff)", 1).unwrap();
        let img = render(&c, 30, 1);
        assert_eq!(px(&img, 0.1, 0.5), [1.0, 0.0, 0.0]);
        assert_eq!(px(&img, 0.5, 0.5), [0.0, 1.0, 0.0]);
        assert_eq!(px(&img, 0.9, 0.5), [0.0, 0.0, 1.0]);
        // indice hors bornes : ramené à 0..n ; float diffusé en couleur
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
        // « 1 » centré : hampe à x = 3.2 sur une chasse de 4, cap = 0.6 uv
        let c = build("base = rgb(text(\"1\", size=0.6))", 1).unwrap();
        let img = render(&c, 128, 1);
        let stem = 0.5 + (3.2 - 2.0) / 12.0 * 0.6;
        assert!(px(&img, stem, 0.5)[0] > 0.99);
        assert!(px(&img, stem, 0.3)[0] > 0.99);
        assert_eq!(px(&img, 0.9, 0.5)[0], 0.0);
        assert_eq!(px(&img, 0.5, 0.05)[0], 0.0);
        assert_eq!(px(&img, stem + 0.1, 0.5)[0], 0.0);
        // param chaîne et nombre constant donnent le même masque que la chaîne littérale
        let a = render(
            &build("param l = \"17\"\nbase = rgb(text(l, size=0.4))", 1).unwrap(),
            64,
            1,
        );
        let b = render(&build("base = rgb(text(17, size=0.4))", 1).unwrap(), 64, 1);
        // nombre par pixel (non constant) : même rendu
        let d = render(
            &build("base = rgb(text(17 + floor(uv.x), size=0.4))", 1).unwrap(),
            64,
            1,
        );
        assert_eq!(a.base, b.base);
        assert_eq!(a.base, d.base);
        assert!(a.base.iter().any(|p| p[0] > 0.99));
        // rot=90 : le texte est tourné, l'image change mais garde la même quantité d'encre
        let r = render(
            &build("base = rgb(text(17, size=0.4, rot=90))", 1).unwrap(),
            64,
            1,
        );
        let ink = |i: &crate::output::Images| i.base.iter().map(|p| p[0]).sum::<f32>();
        assert!(r.base != a.base && (ink(&r) - ink(&a)).abs() < 0.05 * ink(&a));
    }

    #[test]
    fn eval_text_in_tiles() {
        // numérotation des cases d'une grille 3x2 : chaque case porte de l'encre, pas le joint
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
                assert!(ink > 20.0, "case {cx},{cy} vide");
            }
        }
    }

    fn gray(src: &str, res: u32) -> crate::output::Images {
        render(&build(src, 1).unwrap(), res, 1)
    }
    fn fails(src: &str) -> String {
        build(src, 1).err().expect(src).to_string()
    }
    /// Boîte englobante de l'encre (> 0.5) en uv : [x0, y0, x1, y1].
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
        // défauts, arguments nommés, globales lues à l'appel, défaut dépendant d'un paramètre
        let img = gray(
            "g = 0.1\ndef f(a, b=2, c=a*b) = a*g + b/100 + c/1000\nbase = rgb(f(3) + f(1, c=0, b=5))",
            8,
        );
        assert!((px(&img, 0.5, 0.5)[0] - (0.3 + 0.02 + 0.006 + 0.1 + 0.05)).abs() < 1e-6);
        // l'argument est évalué une seule fois : sq(fbm) est bien le carré du même bruit
        let a = gray("def sq(x) = x*x\nbase = rgb(sq(fbm(uv*4)))", 32);
        let b = gray("n = fbm(uv*4)\nbase = rgb(n*n)", 32);
        assert_eq!(a.base, b.base);
        // paramètre chaîne, def qui appelle une def, argument de type grille, blur dans une def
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
        // erreurs : récursion, argument manquant / inconnu / en trop, nom réservé, corps fautif
        assert!(fails("def f(x) = f(x)\nbase = rgb(f(1))").contains("récursion"));
        assert!(fails("def f(x) = g(x)\ndef g(x) = f(x)\nbase = rgb(f(1))").contains("récursion"));
        assert!(fails("def f(x, y) = x\nbase = rgb(f(1))").contains("'y' manquant"));
        assert!(fails("def f(x) = x\nbase = rgb(f(1, z=2))").contains("'z' inconnu"));
        assert!(fails("def f(x) = x\nbase = rgb(f(1, 2))").contains("trop"));
        assert!(fails("def mix(x) = x\nbase = rgb(1)").contains("réservé"));
        let e = fails("def f(x) = x + nope\n\nbase = rgb(f(1))");
        assert!(
            e.starts_with("ligne 1:") && e.contains("dans f(), appelée ligne 3"),
            "{e}"
        );
        // une def n'est visible qu'après sa ligne
        assert!(fails("base = rgb(f(1))\ndef f(x) = x").contains("fonction inconnue"));
    }

    #[test]
    fn eval_reductions() {
        let v = |src: &str| px(&gray(src, 8), 0.5, 0.5)[0];
        assert!((v("base = rgb(sum(i, 0..5, i)/100)") - 0.1).abs() < 1e-6);
        assert!((v("base = rgb(prod(i, 1..4, i)/10)") - 0.6).abs() < 1e-6);
        assert!((v("base = rgb(max(i, 2..5, i/10))") - 0.4).abs() < 1e-6);
        assert!((v("base = rgb(min(i, 2..5, i/10))") - 0.2).abs() < 1e-6);
        // bornes constantes calculées, réductions imbriquées, indice restauré après coup
        assert!(
            (v("param n = 3\ni = 0.5\nbase = rgb(sum(i, 0..n, sum(j, 0..2, i*j))/100 + i)") - 0.53)
                .abs()
                < 1e-6
        );
        // min/max à plus de deux arguments
        assert!((v("base = rgb(max(0.1, 0.7, 0.3) - min(0.5, 0.2, 0.4))") - 0.5).abs() < 1e-6);
        // développé = écrit à la main ; sel de chaînes à indice constant après développement
        let a = gray(
            "base = rgb(max(k, 0..3, text(sel(k, \"A\", \"\", \"C\"), at=vec(0.2 + 0.3*k, 0.5), size=0.2)))",
            64,
        );
        let b = gray(
            "base = rgb(max(text(\"A\", at=vec(0.2, 0.5), size=0.2), text(\"C\", at=vec(0.8, 0.5), size=0.2)))",
            64,
        );
        assert_eq!(a.base, b.base);
        assert!(fails("base = rgb(sum(i, 0..300, i))").contains("trop d'itérations"));
        assert!(fails("base = rgb(sum(i, 0..200, sum(j, 0..200, 1)))").contains("trop"));
        assert!(fails("base = rgb(sum(i, 0..uv.x, i))").contains("constantes"));
        assert!(fails("base = rgb(sum(i, 3..3, i))").contains("vide"));
        assert!(fails("base = rgb(0..3)").contains("a..b"));
        assert!(fails("base = rgb(sum(1, 2))").contains("intervalle"));
    }

    #[test]
    fn eval_grid() {
        // 4x2 cases dans le rectangle (0.2,0.2)-(0.8,0.6) ; r = id/8, g = dedans, b = distance au bord
        let src = "g = grid(uv, 4, 2, at=vec(0.2, 0.2), size=vec(0.6, 0.4))\n";
        let f = |e: &str, u: f32, v: f32| px(&gray(&format!("{src}base = {e}"), 100), u, v);
        let p = f("vec(g.i, g.j, g.id)/10", 0.55, 0.45);
        assert!(
            (p[0] - 0.2).abs() < 1e-6 && (p[1] - 0.1).abs() < 1e-6 && (p[2] - 0.6).abs() < 1e-6
        );
        // dehors : indices -1, inside 0, line = distance au rectangle
        let p = f("vec(g.i + 2, g.inside, g.line)", 0.105, 0.455);
        assert!((p[0] - 1.0).abs() < 1e-6 && p[1] == 0.0 && (p[2] - 0.095).abs() < 1e-3);
        let p = f("vec(g.inside, g.line, g.local.x)", 0.205, 0.305);
        assert!(p[0] == 1.0 && (p[1] - 0.005).abs() < 1e-3 && (p[2] - 0.005 / 0.15).abs() < 1e-2);
        let p = f("vec(g.cell, 0) + vec(g.center, 0)", 0.705, 0.505);
        assert!((p[0] - (0.15 + 0.725)).abs() < 1e-5 && (p[1] - (0.2 + 0.5)).abs() < 1e-5);
        // numéro par case centré avec at=g.center : de l'encre dans chaque case, rien dehors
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
                assert!(ink > 20.0, "case {i},{j} vide");
            }
        }
        assert_eq!(px(&img, 0.1, 0.5)[0] + px(&img, 0.5, 0.8)[0], 0.0);
        assert!(fails("g = grid(uv, 2, 2)\nbase = rgb(g.foo)").contains("champs : i, j, id"));
        assert!(fails("g = grid(uv, 2, 2, at=uv)\nbase = rgb(1)").contains("vec2 constant"));
    }

    #[test]
    fn eval_text_fit() {
        // la boîte englobante de l'encre tient dans fit, centrée sur at, et la remplit sur un axe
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
            // (texte incliné : les coins du rectangle tourné ne portent pas d'encre)
            let t = if rot == 30.0 { 0.05 } else { 0.02 };
            assert!(b[2] - b[0] > 0.6 - t || b[3] - b[1] > 0.3 - t, "{s} {b:?}");
            assert!(
                (b[0] + b[2] - 1.0).abs() < t && (b[1] + b[3] - 0.8).abs() < t,
                "{s} {b:?}"
            );
        }
        // jamais agrandi au-delà de size ; fit float = boîte carrée ; fit suit `aspect`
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
        // fit par pixel et nombre par pixel : même rendu que les constantes
        let a = gray(
            "base = rgb(text(17 + floor(uv.x), fit=vec(0.5 + floor(uv.y), 0.5)))",
            64,
        );
        let b = gray("base = rgb(text(\"17\", fit=vec(0.5, 0.5)))", 64);
        assert_eq!(a.base, b.base);
    }

    #[test]
    fn eval_text_per_pixel() {
        // rot par pixel = rot constant
        let a = gray(
            "base = rgb(text(\"AB\", size=0.3, rot=40 + floor(uv.x)))",
            64,
        );
        let b = gray("base = rgb(text(\"AB\", size=0.3, rot=40))", 64);
        assert_eq!(a.base, b.base);
        assert!(a.base != gray("base = rgb(text(\"AB\", size=0.3))", 64).base);
        // rot qui dépend de la case : moitié gauche droite, moitié droite tournée de 90°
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
        // chaîne choisie par pixel (sel de chaînes, nombres constants admis), via variable ou def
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
        assert!(fails("base = rgb(sel(uv.x, \"a\", \"b\"))").contains("chaîne"));
        assert!(fails("base = rgb(text(sel(uv.x, \"a\", uv.y)))").contains("constants"));
        // atan2 : quart de tour
        let img = gray("base = rgb(atan2(uv.y - 0.5, uv.x - 0.5)/3.14159265)", 64);
        assert!((px(&img, 0.5, 0.9)[0] - 0.5).abs() < 0.02);
    }
}
