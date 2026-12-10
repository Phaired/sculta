//! Sculta-Pipe: Declarative pipeline modeling dialect (`name = prim(...) | op(...)`).
//!
//! Grammar overview:
//!   stmt  := ID '=' expr | expr
//!   expr  := pipe_item ('|' pipe_item)*
//!   item  := call | ID | scalar_expr | tuple | list
//!   call  := ID '(' [arg (',' arg)*] ')'
//!   arg   := [ID '='] expr

use sculta_core::boolean::BoolOp;
use sculta_core::math::{Aabb, Vec3};
use sculta_core::selector::{EdgeSelector, FaceSelector};
use sculta_core::{PolyMesh, Scene, TexRef, TexVal};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::f64::consts::PI;

#[derive(Default)]
struct ArgNames {
    pos: Vec<Option<String>>,
    kw: HashMap<String, String>,
}

type ParsedCallArgs = (Vec<Val>, HashMap<String, Val>, ArgNames);

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Ident(String),
    Num(f64),
    Str(String),
    LParen,
    RParen,
    LBracket,
    /// `[` right after a value (`xs[i]`, `f(x)[0]`): an index, not a new list.
    Index,
    RBracket,
    Comma,
    Eq,
    Pipe,
    Plus,
    Minus,
    Star,
    Percent,
    Slash,
    Pow,
    Colon,
    EqEq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Newline,
    Eof,
}

impl Tok {
    fn describe(&self) -> String {
        match self {
            Tok::Ident(s) => format!("identifier '{s}'"),
            Tok::Num(v) => format!("number '{v}'"),
            Tok::Str(s) => format!("string \"{s}\""),
            Tok::LParen => "'('".into(),
            Tok::RParen => "')'".into(),
            Tok::LBracket | Tok::Index => "'['".into(),
            Tok::RBracket => "']'".into(),
            Tok::Comma => "','".into(),
            Tok::Eq => "'='".into(),
            Tok::Pipe => "'|'".into(),
            Tok::Plus => "'+'".into(),
            Tok::Minus => "'-'".into(),
            Tok::Star => "'*'".into(),
            Tok::Percent => "'%'".into(),
            Tok::Slash => "'/'".into(),
            Tok::Pow => "'**'".into(),
            Tok::Colon => "':'".into(),
            Tok::EqEq => "'=='".into(),
            Tok::Ne => "'!='".into(),
            Tok::Lt => "'<'".into(),
            Tok::Le => "'<='".into(),
            Tok::Gt => "'>'".into(),
            Tok::Ge => "'>='".into(),
            Tok::Newline => "end of line".into(),
            Tok::Eof => "end of input".into(),
        }
    }
}

fn tokenize(src: &str) -> Result<Vec<(Tok, usize)>, String> {
    let mut out = Vec::new();
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0;
    let mut line = 1usize;
    let mut depth = 0i32;

    while i < chars.len() {
        let c = chars[i];
        if c == ' ' || c == '\t' || c == '\r' {
            i += 1;
            continue;
        }
        if c == '\\' && i + 1 < chars.len() && chars[i + 1] == '\n' {
            i += 2;
            line += 1;
            continue;
        }
        // `#` comments; `//` is also a comment when it opens a line (C-like habit), never
        // an operator: mid-line it is an error that names both readings.
        let slashes = c == '/' && chars.get(i + 1) == Some(&'/');
        if slashes && chars[..i].iter().rev().take_while(|&&ch| ch != '\n').any(|ch| !ch.is_whitespace()) {
            return Err(format!(
                "line {line}: '//' is not an operator: use # for a comment, floor(a / b) for floor division"
            ));
        }
        if c == '#' || slashes {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '\n' {
            line += 1;
            i += 1;
            if depth == 0 {
                // Consume the entire contiguous run of whitespace/newlines/comments in O(N) total
                // time; if the next real character is '|', suppress the newline (multi-line pipe).
                while i < chars.len() {
                    if chars[i] == '\n' {
                        line += 1;
                        i += 1;
                    } else if chars[i] == ' ' || chars[i] == '\t' || chars[i] == '\r' {
                        i += 1;
                    } else if chars[i] == '#' || (chars[i] == '/' && chars.get(i + 1) == Some(&'/')) {
                        while i < chars.len() && chars[i] != '\n' {
                            i += 1;
                        }
                    } else {
                        break;
                    }
                }
                if i < chars.len() && chars[i] == '|' {
                    continue;
                }
                out.push((Tok::Newline, line));
            }
            continue;
        }
        match c {
            '(' => { depth += 1; out.push((Tok::LParen, line)); i += 1; }
            ')' => { depth -= 1; out.push((Tok::RParen, line)); i += 1; }
            '[' => {
                depth += 1;
                // stuck to a value it indexes it; after a space it starts a new expression
                let tight = i > 0 && (chars[i - 1].is_alphanumeric() || matches!(chars[i - 1], '_' | ')' | ']' | '"'));
                out.push((if tight { Tok::Index } else { Tok::LBracket }, line));
                i += 1;
            }
            ']' => { depth -= 1; out.push((Tok::RBracket, line)); i += 1; }
            ',' => { out.push((Tok::Comma, line)); i += 1; }
            '=' if chars.get(i + 1) == Some(&'=') => { out.push((Tok::EqEq, line)); i += 2; }
            '=' => { out.push((Tok::Eq, line)); i += 1; }
            '!' if chars.get(i + 1) == Some(&'=') => { out.push((Tok::Ne, line)); i += 2; }
            '<' if chars.get(i + 1) == Some(&'=') => { out.push((Tok::Le, line)); i += 2; }
            '<' => { out.push((Tok::Lt, line)); i += 1; }
            '>' if chars.get(i + 1) == Some(&'=') => { out.push((Tok::Ge, line)); i += 2; }
            '>' => { out.push((Tok::Gt, line)); i += 1; }
            '|' => { out.push((Tok::Pipe, line)); i += 1; }
            '+' => { out.push((Tok::Plus, line)); i += 1; }
            '-' => { out.push((Tok::Minus, line)); i += 1; }
            '*' if chars.get(i + 1) == Some(&'*') => { out.push((Tok::Pow, line)); i += 2; }
            '*' => { out.push((Tok::Star, line)); i += 1; }
            ':' => { out.push((Tok::Colon, line)); i += 1; }
            '/' => { out.push((Tok::Slash, line)); i += 1; }
            '%' => { out.push((Tok::Percent, line)); i += 1; }
            ';' => { out.push((Tok::Newline, line)); i += 1; }
            '"' | '\'' => {
                let q = c;
                i += 1;
                let mut s = String::new();
                while i < chars.len() && chars[i] != q {
                    s.push(chars[i]);
                    i += 1;
                }
                if i >= chars.len() {
                    return Err(format!("line {line}: unterminated string literal"));
                }
                i += 1;
                out.push((Tok::Str(s), line));
            }
            c if c.is_ascii_digit() || (c == '.' && i + 1 < chars.len() && chars[i + 1].is_ascii_digit()) => {
                let start = i;
                while i < chars.len()
                    && (chars[i].is_ascii_digit()
                        || chars[i] == '.'
                        || chars[i] == 'e'
                        || chars[i] == 'E'
                        || ((chars[i] == '+' || chars[i] == '-')
                            && i > start
                            && (chars[i - 1] == 'e' || chars[i - 1] == 'E')))
                {
                    i += 1;
                }
                let s: String = chars[start..i].iter().collect();
                let v: f64 = s.parse().map_err(|_| format!("line {line}: invalid number '{s}'"))?;
                // `1e999` parses fine but overflows to inf, which would leak into geometry and exports.
                if !v.is_finite() {
                    return Err(format!("line {line}: non-finite number '{s}' (out of range)"));
                }
                out.push((Tok::Num(v), line));
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
                let s: String = chars[start..i].iter().collect();
                out.push((Tok::Ident(s), line));
            }
            '.' if matches!(out.last(), Some((Tok::Ident(_), _)))
                && chars.get(i + 1).is_some_and(|n| n.is_ascii_alphabetic()) =>
            {
                let Some((Tok::Ident(base), _)) = out.last() else { unreachable!() };
                let field: String = chars[i + 1..].iter().take_while(|n| n.is_ascii_alphanumeric() || **n == '_').collect();
                let hint = match field.as_str() {
                    "x" | "r" => format!(" use {base}[0]"),
                    "y" | "g" => format!(" use {base}[1]"),
                    "z" | "b" => format!(" use {base}[2]"),
                    _ => format!(" index it: {base}[0], {base}[1], {base}[2]"),
                };
                return Err(format!("line {line}: '{base}.{field}': values have no fields;{hint}"));
            }
            _ => return Err(format!("line {line}: unexpected character '{c}'")),
        }
    }
    out.push((Tok::Eof, line));
    Ok(out)
}

/// `==` on numbers, strings, booleans and lists (element by element). Values of different
/// kinds are never equal, except that `true`/`false` equal 1/0. Meshes cannot be compared.
fn vals_equal(a: &Val, b: &Val, ctx: &str) -> Result<bool, String> {
    Ok(match (a, b) {
        (Val::Num(x), Val::Num(y)) => x == y,
        (Val::Str(x), Val::Str(y)) => x == y,
        (Val::Bool(x), Val::Bool(y)) => x == y,
        (Val::Bool(x), Val::Num(y)) | (Val::Num(y), Val::Bool(x)) => (if *x { 1.0 } else { 0.0 }) == *y,
        (Val::List(x), Val::List(y)) => {
            if x.len() != y.len() {
                return Ok(false);
            }
            for (p, q) in x.iter().zip(y) {
                if !vals_equal(p, q, ctx)? {
                    return Ok(false);
                }
            }
            true
        }
        (Val::Mesh(_), _) | (_, Val::Mesh(_)) => return Err(format!("{ctx}: meshes cannot be compared")),
        _ => false,
    })
}

/// One clause of a list comprehension; token positions index `Parser::toks`.
enum CompClause {
    For { vars: Vec<String>, unpack: bool, start: usize, end: usize },
    If { start: usize, end: usize },
}

#[derive(Debug, Clone)]
enum Val {
    Num(f64),
    Bool(bool),
    Str(String),
    List(Vec<Val>),
    /// Shared with the scene part and the variable it came from, so reading a part into a
    /// boolean costs no copy of its mesh.
    Mesh(Arc<PolyMesh>),
}

impl Val {
    fn as_num(&self, ctx: &str) -> Result<f64, String> {
        match self {
            Val::Num(n) => Ok(*n),
            _ => Err(format!("{ctx}: expected number")),
        }
    }
    fn as_bool(&self, ctx: &str) -> Result<bool, String> {
        match self {
            Val::Bool(b) => Ok(*b),
            Val::Num(n) => Ok(*n != 0.0),
            _ => Err(format!("{ctx}: expected bool")),
        }
    }
    fn as_str(&self, ctx: &str) -> Result<&str, String> {
        match self {
            Val::Str(s) => Ok(s.as_str()),
            _ => Err(format!("{ctx}: expected string")),
        }
    }
    fn as_vec3(&self, ctx: &str) -> Result<Vec3, String> {
        match self {
            Val::List(v) if v.len() == 3 => Ok(Vec3::new(
                v[0].as_num(ctx)?,
                v[1].as_num(ctx)?,
                v[2].as_num(ctx)?,
            )),
            _ => Err(format!("{ctx}: expected 3-tuple (x, y, z)")),
        }
    }
    fn as_rgba(&self, ctx: &str) -> Result<[f32; 4], String> {
        match self {
            Val::List(v) if v.len() == 3 => Ok([
                v[0].as_num(ctx)? as f32,
                v[1].as_num(ctx)? as f32,
                v[2].as_num(ctx)? as f32,
                1.0,
            ]),
            Val::List(v) if v.len() == 4 => Ok([
                v[0].as_num(ctx)? as f32,
                v[1].as_num(ctx)? as f32,
                v[2].as_num(ctx)? as f32,
                v[3].as_num(ctx)? as f32,
            ]),
            Val::Str(s) => hex_rgba(s).ok_or_else(|| format!("{ctx}: colour \"{s}\": use \"#rgb\", \"#rrggbb\", \"#rrggbbaa\" or (r, g, b)")),
            _ => Err(format!("{ctx}: expected RGB (r, g, b) or RGBA (r, g, b, a) tuple, or \"#rrggbb\"")),
        }
    }
    fn as_vec3_list(&self, ctx: &str) -> Result<Vec<Vec3>, String> {
        match self {
            Val::List(v) if v.len() == 3 && matches!(v[0], Val::Num(_)) => {
                Ok(vec![self.as_vec3(ctx)?])
            }
            Val::List(items) => {
                let mut out = Vec::with_capacity(items.len());
                for it in items {
                    out.push(it.as_vec3(ctx)?);
                }
                Ok(out)
            }
            _ => Err(format!("{ctx}: expected (x,y,z) or [(x,y,z), ...]")),
        }
    }
    fn as_vec2_list(&self, ctx: &str) -> Result<Vec<(f64, f64)>, String> {
        match self {
            Val::List(items) => {
                let mut out = Vec::with_capacity(items.len());
                for it in items {
                    match it {
                        Val::List(p) if p.len() == 2 => {
                            out.push((p[0].as_num(ctx)?, p[1].as_num(ctx)?));
                        }
                        _ => return Err(format!("{ctx}: expected list of (a, b) pairs")),
                    }
                }
                Ok(out)
            }
            _ => Err(format!("{ctx}: expected list of (a, b) pairs")),
        }
    }
    fn as_mesh(&self, ctx: &str) -> Result<PolyMesh, String> {
        match self {
            Val::Mesh(m) => Ok((**m).clone()),
            _ => Err(format!("{ctx}: expected mesh")),
        }
    }
}

const MAX_PARSE_DEPTH: usize = 128;
const MAX_BATCH_POINTS: usize = 512;

/// Every item of a non-empty list as a mesh (a list piped or passed where a mesh is expected).
/// First pair of non-adjacent outline edges (by their start points) that properly cross.
fn outline_crossing(pts: &[(f64, f64)]) -> Option<(usize, usize)> {
    let mut p = pts.to_vec();
    if p.len() > 3 && (p[0].0 - p[p.len() - 1].0).hypot(p[0].1 - p[p.len() - 1].1) < 1e-12 {
        p.pop();
    }
    let n = p.len();
    if !(4..=4096).contains(&n) {
        return None;
    }
    let side = |a: (f64, f64), b: (f64, f64), c: (f64, f64)| (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
    for i in 0..n {
        let (a, b) = (p[i], p[(i + 1) % n]);
        for j in i + 2..n {
            if (j + 1) % n == i {
                continue;
            }
            let (c, d) = (p[j], p[(j + 1) % n]);
            let (s1, s2, s3, s4) = (side(a, b, c), side(a, b, d), side(c, d, a), side(c, d, b));
            if s1 * s2 < 0.0 && s3 * s4 < 0.0 {
                return Some((i, j));
            }
        }
    }
    None
}

fn mesh_list(items: Vec<Val>, ctx: &str) -> Result<Vec<PolyMesh>, String> {
    if items.is_empty() {
        return Err(format!("{ctx}: expected mesh, got an empty list"));
    }
    if items.len() > MAX_BATCH_POINTS {
        return Err(format!("{ctx}: list of {} meshes exceeds limit ({MAX_BATCH_POINTS})", items.len()));
    }
    items
        .into_iter()
        .enumerate()
        .map(|(i, v)| match v {
            Val::Mesh(m) => Ok(Arc::unwrap_or_clone(m)),
            _ => Err(format!("{ctx}: expected mesh or list of meshes (item {i} is not a mesh)")),
        })
        .collect()
}
const MAX_COMP_ITERS: usize = 512;
const MAX_TOTAL_COMP_STEPS: usize = 65536;
const MAX_COMP_CLAUSES: usize = 16;
const MAX_MACRO_DEPTH: usize = 16;
const MAX_MACRO_CALLS: usize = 16384;

/// Numbers the meshes of an added list as one copy set, like `at=[...]` copies: item k gets
/// `tag_copy(k, stride)` with `stride = max(max_inst over items, 1)`. Ids are passive (no geometry change).
fn tag_list_copies(meshes: &mut [PolyMesh]) {
    let stride = meshes.iter().map(PolyMesh::max_inst).max().unwrap_or(0).max(1);
    for (k, m) in meshes.iter_mut().enumerate() {
        m.tag_copy(k as u32, stride);
    }
}

/// Count-like arguments (segs, levels, n, degree) must be whole non-negative integers.
fn whole_count(v: f64, ctx: &str) -> Result<usize, String> {
    if v.is_finite() && v >= 0.0 && v.fract() == 0.0 && v <= 1.0e9 {
        Ok(v as usize)
    } else {
        Err(format!("{ctx}: count arguments (segs, levels, n, degree) must be whole numbers >= 0 (got {v})"))
    }
}

/// Whole signed integer helper for `range(start, stop, step)` bounds.
fn whole_int(v: f64, ctx: &str) -> Result<i64, String> {
    if v.is_finite() && v.fract() == 0.0 && v.abs() <= 1.0e9 {
        Ok(v as i64)
    } else {
        Err(format!("{ctx}: range bounds/step must be finite whole integers (got {v})"))
    }
}

/// Orients a z-axis primitive (cyl/cone/pipe) along `axis=` x, y or z in any case (default z).
/// Any other value is an error, never a silent z.
fn orient_along_axis(m: &mut PolyMesh, axis: Option<&Val>, ctx: &str) -> Result<(), String> {
    match axis {
        None => {}
        Some(Val::Str(s)) => match s.to_lowercase().as_str() {
            "x" => m.rotate_deg(0.0, 90.0, 0.0),
            "y" => m.rotate_deg(90.0, 0.0, 0.0),
            "z" => {}
            _ => return Err(format!("{ctx}: invalid axis '{s}' (use x, y, z)")),
        },
        // A bare x, y or z that names a variable or part arrives here as that value.
        Some(v) => {
            let got = match v {
                Val::Num(n) => n.to_string(),
                Val::Bool(b) => b.to_string(),
                Val::List(_) => "a list".into(),
                _ => "a mesh".into(),
            };
            return Err(format!("{ctx}: invalid axis: got {got}, not x, y or z (write the letter: axis=y)"));
        }
    }
    Ok(())
}

fn check_finite(v: f64, ctx: &str) -> Result<f64, String> {
    if v.is_finite() {
        Ok(v)
    } else {
        Err(format!("{ctx}: non-finite numeric result ({v})"))
    }
}

/// The axis of radial and deform, given by keyword or position: z when absent, else the first
/// letter of a string, as mirror and align read it; the kernel refuses a letter other than x, y or
/// z. Any other value used to mean z.
fn axis_letter(v: Option<&Val>, ctx: &str) -> Result<char, String> {
    let got = match v {
        None => return Ok('z'),
        Some(Val::Str(s)) => return s.chars().next().ok_or_else(|| format!("{ctx}: invalid axis '' (use x, y, z)")),
        // A bare x, y or z that names a variable or part arrives here as that value.
        Some(Val::Num(n)) => n.to_string(),
        Some(Val::Bool(b)) => b.to_string(),
        Some(Val::List(_)) => "a list".to_string(),
        Some(Val::Mesh(_)) => "a mesh".to_string(),
    };
    Err(format!("{ctx}: invalid axis: got {got}, not x, y or z (write the letter: axis=y)"))
}

/// A result of `-0.0` becomes `0.0`, so it never prints or exports as `-0`.
fn no_negative_zero(v: f64) -> f64 {
    if v == 0.0 { 0.0 } else { v }
}

/// Result of a new maths function: an error if not finite (as `sqrt`), and `0.0` for `-0.0`.
fn finite_result(v: f64, ctx: &str) -> Result<Val, String> {
    Ok(Val::Num(no_negative_zero(check_finite(v, ctx)?)))
}

/// `a % b` as in Python: the remainder takes the sign of `b`, so `-1 % 3` is 2. `None` when `b` is 0.
fn floored_rem(a: f64, b: f64) -> Option<f64> {
    if b == 0.0 {
        return None;
    }
    let r = a % b;
    let r = if r != 0.0 && (r < 0.0) != (b < 0.0) { r + b } else { r };
    Some(no_negative_zero(r))
}

/// SplitMix64 finaliser: every input bit affects every output bit.
fn mix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// A `rand` argument must be a whole number within 2^32. Platform maths (`sin`, `cos`, `atan2`, `pow`)
/// can differ in the last bit between native and WASM; below 2^32 that cannot turn one whole number into
/// another, so such a value passed straight in fails on at least one target (from 2^52 up every double is
/// whole). A whole number computed from it (`round`, a subtraction) can still differ between targets.
/// The message leaves the value out: the targets print it with different digits.
fn rand_arg(v: f64, arg: &str, ctx: &str) -> Result<f64, String> {
    if v.fract() == 0.0 && v.abs() <= 4_294_967_296.0 {
        Ok(v)
    } else {
        Err(format!("{ctx}: {arg} must be a whole number from -2^32 to 2^32, such as a loop index or a literal seed"))
    }
}

/// `rand(i, seed)`: a number in `[0, 1)` fixed by its two arguments. There is no generator state,
/// so the same arguments give the same number on every run and platform, whatever the call order.
fn seeded_rand(i: f64, seed: f64) -> f64 {
    let h = mix64(no_negative_zero(i).to_bits() ^ mix64(no_negative_zero(seed).to_bits()));
    (h >> 11) as f64 / (1u64 << 53) as f64
}

fn edit_distance(a: &str, b: &str) -> usize {
    let ab: Vec<char> = a.chars().collect();
    let bb: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=bb.len()).collect();
    let mut curr = vec![0usize; bb.len() + 1];
    for (i, &ca) in ab.iter().enumerate() {
        curr[0] = i + 1;
        for (j, &cb) in bb.iter().enumerate() {
            let cost = usize::from(ca != cb);
            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[bb.len()]
}

fn check_allowed_kwargs(kw: &HashMap<String, Val>, allowed: &[&str], ctx: &str) -> Result<(), String> {
    if kw.is_empty() {
        return Ok(());
    }
    let mut unknown: Vec<&str> = kw
        .keys()
        .map(|k| k.as_str())
        .filter(|k| !allowed.contains(k))
        .collect();
    if unknown.is_empty() {
        return Ok(());
    }
    unknown.sort_unstable();
    let first = unknown[0];
    let suggestion = allowed
        .iter()
        .map(|&cand| (edit_distance(first, cand), cand))
        .filter(|&(d, _)| d <= 2)
        .min_by_key(|&(d, _)| d)
        .map(|(_, cand)| format!(" — did you mean '{cand}'?"))
        .unwrap_or_default();
    if allowed.is_empty() {
        Err(format!("{ctx}: unknown keyword argument '{first}' (accepts positional arguments only)"))
    } else {
        Err(format!(
            "{ctx}: unknown keyword argument '{first}'{suggestion} (valid: {})",
            allowed.join(", ")
        ))
    }
}

/// One texture param item: number, string, or an `(r,g,b)` tuple inside a list (→ `"#rrggbb"`).
fn tex_val(v: &Val, in_list: bool, key: &str, ctx: &str) -> Result<TexVal, String> {
    match v {
        Val::Num(n) => Ok(TexVal::Num(*n)),
        Val::Bool(b) => Ok(TexVal::Num(f64::from(u8::from(*b)))),
        Val::Str(s) => Ok(TexVal::Str(s.clone())),
        Val::List(c) if in_list && c.len() == 3 && c.iter().all(|x| matches!(x, Val::Num(_))) => {
            let mut hex = String::from("#");
            for x in c {
                let n = x.as_num(ctx)?;
                hex.push_str(&format!("{:02x}", (n.clamp(0.0, 1.0) * 255.0).round() as u8));
            }
            Ok(TexVal::Str(hex))
        }
        _ => Err(format!(
            "{ctx}: texture param '{key}' expects a number, a string (\"#rrggbb\", text) or a per-instance list of numbers/strings/(r,g,b)"
        )),
    }
}

/// `#rrggbb` of a display-sRGB colour (alpha dropped).
fn hex_rgb(c: &[f32; 4]) -> String {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(c[0]), b(c[1]), b(c[2]))
}

/// Texture kwargs of a `mat(..., tex=)`: `seed variants tile size order`, then every kwarg that is
/// not a regular mat() one becomes a texture param (scalar → `set`, list → `per`), sorted by name.
/// `colors` = the mat() `color=` when given (one, or one per instance): the .ftex input `color`.
fn parse_tex_ref(
    kw: &HashMap<String, Val>,
    regular: &[&str],
    tuples: &HashSet<String>,
    colors: Option<&[[f32; 4]]>,
    meters_per_unit: f64,
    ctx: &str,
) -> Result<TexRef, String> {
    let mut t = TexRef::default();
    let src = match kw.get("tex") {
        Some(Val::Str(s)) if !s.trim().is_empty() => s,
        _ => return Err(format!("{ctx}: tex= expects a .ftex path or inline source string (e.g. tex=\"oak.ftex\")")),
    };
    // Inline source (contains '='): `\n` written in the script string separates .ftex lines.
    t.src = if src.contains('=') { src.replace("\\n", "\n") } else { src.clone() };
    let int = |key: &str, lo: usize, hi: usize| -> Result<Option<u32>, String> {
        let Some(v) = kw.get(key) else { return Ok(None) };
        let c = format!("{ctx}: {key}=");
        let n = whole_count(v.as_num(&c)?, &c)?;
        if n < lo || n > hi {
            return Err(format!("{c}{n} out of range (use {lo}..{hi})"));
        }
        Ok(Some(n as u32))
    };
    if let Some(n) = int("seed", 0, u32::MAX as usize)? {
        t.seed = n;
    }
    if let Some(n) = int("variants", 1, 4096)? {
        t.variants = n;
    }
    if let Some(n) = int("size", 16, 8192)? {
        t.size = n;
    }
    if let Some(v) = kw.get("tile") {
        let c = format!("{ctx}: tile=");
        let tile = v.as_num(&c)?;
        if !tile.is_finite() || tile <= 0.0 {
            return Err(format!("{c}{tile} must be a positive length per texture tile, in script units (e.g. tile=0.5)"));
        }
        t.tile = (tile * meters_per_unit) as f32;
    }
    if let Some(v) = kw.get("order") {
        t.order = v
            .as_str(ctx)
            .map_err(|_| format!("{ctx}: order= expects a string (\"angle\", \"x\", \"-x\", \"y\", \"z\", \"xz\")"))?
            .to_string();
    }
    if let Some(v) = kw.get("layout") {
        let l = v.as_str(ctx).map_err(|_| format!("{ctx}: layout= expects a string (\"main\", \"all\", \"top\", \"sides\"...)"))?;
        let ok = matches!(l.trim(), "" | "auto" | "main" | "all")
            || l.split(',').all(|p| matches!(p.trim(), "top" | "bottom" | "sides"));
        if !ok {
            return Err(format!("{ctx}: layout=\"{l}\": use \"main\", \"all\", or a list of \"top\", \"bottom\", \"sides\" (e.g. \"top,bottom\")"));
        }
        t.layout = l.trim().to_string();
    }
    if let Some(v) = kw.get("along") {
        let g = v.as_str(ctx).map_err(|_| format!("{ctx}: along= expects \"x\", \"y\", \"z\" or \"long\""))?;
        if !matches!(g.trim(), "x" | "y" | "z" | "long") {
            return Err(format!("{ctx}: along=\"{g}\": use \"x\", \"y\", \"z\" or \"long\" (the texture's x follows that axis, or the part's longest side)"));
        }
        t.along = g.trim().to_string();
    }
    if let Some(v) = kw.get("detail") {
        let d = match v {
            Val::Str(d) if !d.trim().is_empty() => d,
            _ => return Err(format!("{ctx}: detail= expects a tileable .ftex path or inline source (e.g. detail=\"pores.ftex\")")),
        };
        t.detail = if d.contains('=') { d.replace("\\n", "\n") } else { d.clone() };
    }
    if let Some(v) = kw.get("detail_tile") {
        let c = format!("{ctx}: detail_tile=");
        let l = v.as_num(&c)?;
        if !l.is_finite() || l <= 0.0 {
            return Err(format!("{c}{l} must be a positive length per detail tile, in script units"));
        }
        if t.detail.is_empty() {
            return Err(format!("{c} needs detail=\"f.ftex\""));
        }
        t.detail_tile = (l * meters_per_unit) as f32;
    }
    if let Some(v) = kw.get("shift") {
        t.shift = v.as_num(&format!("{ctx}: shift="))? != 0.0;
    }
    if let Some(v) = kw.get("origin") {
        let o = v.as_vec3(&format!("{ctx}: origin= expects a point (x,y,z)"))?;
        t.origin = Some([o.x, o.y, o.z].map(|c| (c * meters_per_unit) as f32));
    }
    if let Some(v) = kw.get("edge") {
        // "#rrggbb", a colour name or (r,g,b); the colour itself is checked by the bake
        t.edge = match tex_val(v, true, "edge", ctx) {
            Ok(TexVal::Str(s)) => s.trim().to_string(),
            _ => return Err(format!("{ctx}: edge= expects a colour (\"#rrggbb\", a name or (r,g,b))")),
        };
    }
    let mut keys: Vec<&String> = kw
        .keys()
        .filter(|k| {
            !regular.contains(&k.as_str())
                && !matches!(k.as_str(), "seed" | "variants" | "tile" | "size" | "order" | "layout" | "edge" | "along" | "detail" | "detail_tile" | "shift" | "origin")
        })
        .collect();
    keys.sort_unstable();
    for key in keys {
        match &kw[key] {
            // A literal (r,g,b[,a]) tuple is one colour (`#rrggbb`); [..] lists stay per instance.
            Val::List(items) if tuples.contains(key.as_str()) => {
                let c = items.iter().map(|v| v.as_num(ctx)).collect::<Result<Vec<_>, _>>()?;
                t.set.push((key.clone(), TexVal::Str(hex_rgb(&[c[0] as f32, c[1] as f32, c[2] as f32, 1.0]))));
            }
            Val::List(items) if items.is_empty() => {
                return Err(format!("{ctx}: texture param '{key}' is an empty list (give one value per instance)"));
            }
            Val::List(items) => {
                let vals = items.iter().map(|v| tex_val(v, true, key, ctx)).collect::<Result<Vec<_>, _>>()?;
                t.per.push((key.clone(), vals));
            }
            v => t.set.push((key.clone(), tex_val(v, false, key, ctx)?)),
        }
    }
    match colors {
        Some([c]) => t.set.push(("color".into(), TexVal::Str(hex_rgb(c)))),
        Some(cs) => t.per.push(("color".into(), cs.iter().map(|c| TexVal::Str(hex_rgb(c))).collect())),
        None => {}
    }
    t.set.sort_by(|a, b| a.0.cmp(&b.0));
    t.per.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(t)
}

fn warn_if_clamped(scene: &mut Scene, op: &str, param: &str, requested: usize, lo: usize, hi: usize) {
    if requested < lo || requested > hi {
        let clamped = requested.clamp(lo, hi);
        scene.push_warning(format!(
            "{op}: {param}={requested} clamped to {clamped} (supported range {lo}..={hi})"
        ));
    }
}

/// Maximum number of positional arguments each function accepts.
fn max_call_positional(name: &str) -> Option<usize> {
    Some(match name {
        "sqrt" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "abs" | "deg" | "rad" | "str" => 1,
        "atan2" => 2,
        "floor" | "ceil" | "round" => 1,
        "pow" | "rand" => 2,
        "noise" => 3,
        "clamp" => 3,
        "bezier" => 2,
        "nurbs" | "bspline" => 3,
        "clearance" | "section" => 2,
        "zat" => 3,
        "features" | "facts" => 1,
        "checkpoint" | "rollback" | "del" | "remove" | "units" | "unit" => 1,
        "undo" => 0,
        "box" => 3,
        "cyl" | "cylinder" | "prism" => 4,
        "cone" | "frustum" => 4,
        "sphere" => 3,
        "torus" => 3,
        "revolve" => 2,
        "arc_tube" => 7,
        "tube" => 3,
        "extrude2d" => 3,
        "pipe" | "hollow_cyl" => 5,
        "loft" => 3,
        "sheet" => 3,
        "heightfield" => 2,
        "cushion" => 3,
        "thread" | "helix" => 5,
        "sweep" => 2,
        "text3d" | "text" => 3,
        "gear" => 5,
        "load_scene" | "load_solid" => 2,
        "load" | "import" => 2,
        "pivot" => 2,
        "smooth" => 3,
        "flat" => 1,
        _ => return None,
    })
}

/// Most positional arguments each pipeline op reads (not counting the piped mesh).
fn max_pipe_positional(op_name: &str) -> Option<usize> {
    Some(match op_name {
        "add" | "union" | "cut" | "sub" | "diff" | "intersect" => 1,
        "bevel" => 3,
        "shell" | "extrude" | "subsurf" | "subdiv" => 2,
        "inset" => 3,
        "move" | "translate" | "rot" | "rotate" | "scale" => 3,
        "color" => 4,
        "align_z0" => 1,
        "align" => 3,
        "on" | "place_on" => 2,
        "mat" | "material" => 5,
        "mirror" => 2,
        "pattern_linear" | "array" | "pattern_radial" | "radial" => 3,
        "decimate" | "lod" | "remesh" | "group" => 1,
        "flat" => 0,
        "allow" => 5,
        "displace" => 2,
        "bulge" => 1,
        "pinch" => 4,
        "pivot" => 1,
        "smooth" | "unwrap" | "uv" => 2,
        "vcolor" | "bake_color" => 1,
        "solidify" | "deform" | "bisect" => 3,
        _ => return None,
    })
}

fn check_positional_count(n: usize, max: Option<usize>, allowed_kw: Option<&[&str]>, ctx: &str) -> Result<(), String> {
    let Some(max) = max else { return Ok(()) };
    if n <= max {
        return Ok(());
    }
    let kws = match allowed_kw {
        Some(k) if !k.is_empty() => format!("; keywords: {}", k.join(", ")),
        _ => String::new(),
    };
    Err(format!("{ctx}: takes at most {max} positional argument(s), got {n}{kws}"))
}

/// `slots` names the parameter each positional argument fills, in order. Fails when there are more
/// positional arguments than slots, or when a filled slot's parameter is also given by keyword. Such
/// an argument used to be ignored: deform("curve", path=p, "x") warped along z.
fn check_positional_slots(n: usize, slots: &[&str], kw: &HashMap<String, Val>, ctx: &str) -> Result<(), String> {
    if n > slots.len() {
        return Err(format!("{ctx}: takes at most {} positional argument(s) ({}), got {n}", slots.len(), slots.join(", ")));
    }
    match slots[..n].iter().find(|s| kw.contains_key(**s)) {
        Some(s) => Err(format!("{ctx}: parameter '{s}' passed both positionally and by keyword (positional order: {})", slots.join(", "))),
        None => Ok(()),
    }
}

/// `| displace(...)`, kept out of `apply_pipe_op_inner` so its locals do not grow that frame.
#[inline(never)]
fn displace_op(mesh: &PolyMesh, pos: &[Val], kw: &HashMap<String, Val>, ctx: &str, op_id: u32) -> Result<(PolyMesh, Vec<String>), String> {
    let ctx = ctx.to_string();
    let amount = kw.get("amount").or_else(|| kw.get("amt")).or_else(|| pos.first())
        .ok_or(format!("{ctx}: missing amount (largest offset along the normal)"))?.as_num(&ctx)?;
    let diag = mesh.aabb().size().len();
    let size = kw.get("size").or_else(|| pos.get(1)).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(diag / 4.0);
    let seed = kw.get("seed").map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0);
    let oct = kw.get("oct").map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(3.0);
    let jitter = kw.get("jitter").map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(false);
    let dir = kw.get("dir").map(|v| v.as_vec3(&ctx)).transpose()?;
    let o = sculta_core::displace::DisplaceOpts { amount, size, seed: seed as u32, oct: oct.max(1.0) as u32, jitter, dir };
    // faces="top|sides": only those move, the rest of the surface stays put
    let faces = kw.get("faces").map(|v| v.as_str(&ctx)).transpose()?.map(|f| {
        f.split('|').map(|p| sculta_core::FaceSelector::parse_simple(p).map_err(|e| format!("{ctx}: faces: {e}"))).collect::<Result<Vec<_>, _>>()
    }).transpose()?;
    sculta_core::displace::displace_mesh_report(mesh, o, faces.as_deref(), op_id).map_err(|e| format!("{ctx}: {e}"))
}

pub(crate) const CALL_NAMES: &[&str] = &[
    "box", "cyl", "cylinder", "prism", "cone", "frustum", "sphere", "torus", "revolve", "arc_tube", "tube", "extrude2d",
    "pipe", "hollow_cyl", "loft", "sheet", "thread", "helix", "sweep", "text3d", "text", "gear", "load", "import", "load_scene", "load_solid", "bezier", "nurbs",
    "bspline", "clearance", "zat", "section", "features", "facts", "checkpoint", "rollback", "undo", "units", "unit", "del", "remove", "group", "joint", "socket", "inst", "instance", "sqrt", "sin",
    "cos", "tan", "asin", "acos", "atan", "atan2", "abs", "deg", "rad", "floor", "ceil", "round", "min", "max", "clamp", "pow", "rand", "noise", "heightfield", "cushion", "str",
];

/// Value functions of expressions (lists, text, maths), for the documentation coverage test.
#[cfg(test)]
pub(crate) const VALUE_FN_NAMES: &[&str] = &[
    "abs", "acos", "asin", "atan", "atan2", "ceil", "clamp", "concat", "cos", "deg", "enumerate", "exp", "floor", "hypot",
    "len", "lerp", "linspace", "log", "max", "min", "noise", "pow", "rad", "rand", "range", "rev", "reversed", "round", "sign",
    "sin", "smoothstep", "sqrt", "str", "sum", "tan", "zip",
];

pub(crate) const PIPE_OP_NAMES: &[&str] = &[
    "add", "union", "cut", "sub", "diff", "intersect", "bevel", "shell", "extrude", "inset", "subsurf",
    "subdiv", "move", "translate", "rot", "rotate", "scale", "align_z0", "align", "on", "place_on", "mat", "material",
    "color", "mirror", "pattern_linear", "array", "pattern_radial", "radial", "decimate", "lod", "smooth", "flat",
    "solidify", "deform", "unwrap", "uv", "vcolor", "bake_color", "remesh", "bisect", "pivot", "group", "allow", "displace", "pinch", "bulge",
];

/// Merges the shortest segment of a tube path: an end point of an open path stays put (its
/// neighbour is dropped), an inner pair becomes its midpoint.
/// A union that failed where swollen parts meet almost tangent: names the bulged operands whose
/// boxes hold the failure point and spells out the rewrite (`union([a, b]) | bulge(d)`).
fn tangent_pair_hint(reason: &str, reads: &[(String, sculta_core::math::Aabb)]) -> Option<String> {
    const GENERIC: &str = "; parts swollen by bulge() meet almost tangent: join the boxes first, then bulge the union (union([...]) | bulge(d))";
    if !reason.contains(GENERIC) {
        return None;
    }
    let at = reason.find(" at (").or_else(|| reason.find(" near ("))?;
    let rest = &reason[at..];
    let open = rest.find('(')?;
    let close = rest.find(')')?;
    let p: Vec<f64> = rest[open + 1..close].split(',').filter_map(|t| t.trim().parse().ok()).collect();
    let [x, y, z] = p[..] else { return None };
    // the two bulged operands whose boxes come closest to the point, both within a tenth of
    // their size (the point is on one bad edge of the seam, not always inside both boxes)
    let mut by_dist: Vec<(f64, &str, f64)> = reads
        .iter()
        .map(|(n, bb)| {
            let d = |v: f64, lo: f64, hi: f64| (lo - v).max(v - hi).max(0.0);
            let dist = d(x, bb.min.x, bb.max.x).hypot(d(y, bb.min.y, bb.max.y)).hypot(d(z, bb.min.z, bb.max.z));
            (dist, n.as_str(), (bb.max - bb.min).len())
        })
        .collect();
    by_dist.sort_by(|a, b| a.0.total_cmp(&b.0));
    let near: Vec<&str> = by_dist.iter().take(2).filter(|(d, _, size)| *d <= 0.1 * size).map(|(_, n, _)| *n).collect();
    if near.len() < 2 {
        return None;
    }
    let list = near.join(", ");
    Some(reason.replace(
        GENERIC,
        &format!("; {list} are each swollen by bulge() and meet almost tangent there: build them without `| bulge()`, then swell the union once: `union([{list}]) | bulge(d)`"),
    ))
}

/// Rounds the corners of a polyline with circular arcs of radius `r`, tangent to both
/// segments (`per90` points per quarter turn). A corner whose neighbours are too close takes
/// the largest radius that fits (half of a segment shared with another corner, all of a segment
/// to an open end). `keep(p)` leaves a corner
/// sharp; the end points of an open path always stay. Returns the path and how many corners
/// had to be shrunk.
fn round_corners(pts: &[Vec3], r: f64, per90: usize, closed: bool, keep: impl Fn(Vec3) -> bool) -> (Vec<Vec3>, usize) {
    let n = pts.len();
    let mut out = Vec::with_capacity(n * (per90 + 1));
    let mut shrunk = 0;
    for i in 0..n {
        let interior = closed || (i > 0 && i + 1 < n);
        let p = pts[i];
        if !interior || r <= 0.0 || keep(p) {
            out.push(p);
            continue;
        }
        let (a, b) = (pts[(i + n - 1) % n], pts[(i + 1) % n]);
        let (la, lb) = ((a - p).len(), (b - p).len());
        if la < 1e-12 || lb < 1e-12 {
            out.push(p);
            continue;
        }
        let (u, v) = ((a - p) * (1.0 / la), (b - p) * (1.0 / lb));
        let theta = u.dot(v).clamp(-1.0, 1.0).acos(); // interior angle at the corner
        if !(1e-6..=std::f64::consts::PI - 1e-6).contains(&theta) {
            out.push(p); // straight (or a hairpin: nothing to round)
            continue;
        }
        let half = (theta / 2.0).tan();
        let mut t = r / half;
        // a segment to an open end is not shared with another corner: the arc may use all of it
        let end_a = !closed && i == 1;
        let end_b = !closed && i + 2 == n;
        let tmax = (if end_a { la } else { 0.5 * la }).min(if end_b { lb } else { 0.5 * lb });
        if t > tmax {
            t = tmax;
            shrunk += 1;
        }
        let rr = t * half;
        let bis = (u + v).normalized();
        let c = p + bis * (rr / (theta / 2.0).sin());
        let (ea, eb) = (p + u * t - c, p + v * t - c);
        let phi = std::f64::consts::PI - theta; // turn of the arc
        let k = ((phi / std::f64::consts::FRAC_PI_2) * per90 as f64).ceil().max(1.0) as usize;
        for j in 0..=k {
            let s = j as f64 / k as f64;
            out.push(c + (ea * ((1.0 - s) * phi).sin() + eb * (s * phi).sin()) * (1.0 / phi.sin()));
        }
    }
    // an arc that runs to an open end lands on it: keep one of the two
    out.dedup_by(|q, p| (*q - *p).len() < 1e-9 * (1.0 + p.len()));
    // so do the last arc and the first one of a loop when the segment between them is used up
    while closed && out.len() > 3 && (out[out.len() - 1] - out[0]).len() < 1e-9 * (1.0 + out[0].len()) {
        out.pop();
    }
    (out, shrunk)
}

/// Arc-length position (0..1) of each point along the polyline.
fn path_fractions(pts: &[Vec3]) -> Vec<f64> {
    let mut acc = vec![0.0];
    for w in pts.windows(2) {
        acc.push(acc[acc.len() - 1] + (w[1] - w[0]).len());
    }
    let total = acc[acc.len() - 1].max(1e-12);
    acc.iter().map(|a| a / total).collect()
}

/// Linear interpolation of `ys` placed at the increasing positions `xs`, clamped at the ends.
fn piecewise(xs: &[f64], ys: &[f64], u: f64) -> f64 {
    let k = xs.iter().rposition(|&x| x <= u).unwrap_or(0).min(xs.len().saturating_sub(2));
    if xs.len() < 2 || xs[k + 1] - xs[k] <= 1e-12 {
        return ys[k.min(ys.len() - 1)];
    }
    let t = ((u - xs[k]) / (xs[k + 1] - xs[k])).clamp(0.0, 1.0);
    ys[k] + (ys[k + 1] - ys[k]) * t
}

/// Centripetal Catmull-Rom curve through `pts`, `per` steps per segment (total capped at 1024
/// points, the tube limit). Open ends are extended by reflection, so the curve starts and ends
/// on the first and last points.
fn catmull_rom(pts: &[Vec3], per: usize, closed: bool) -> Vec<Vec3> {
    let n = pts.len();
    if n < 3 {
        return pts.to_vec();
    }
    let segs = if closed { n } else { n - 1 };
    let per = per.min(1023 / segs).max(1);
    let at = |i: isize| -> Vec3 {
        if closed {
            pts[i.rem_euclid(n as isize) as usize]
        } else if i < 0 {
            pts[0] * 2.0 - pts[1]
        } else if i as usize >= n {
            pts[n - 1] * 2.0 - pts[n - 2]
        } else {
            pts[i as usize]
        }
    };
    let knot = |a: Vec3, b: Vec3| (b - a).len().sqrt().max(1e-9);
    let mut out = Vec::with_capacity(segs * per + 1);
    for s in 0..segs {
        let i = s as isize;
        let (p0, p1, p2, p3) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        let (t1, t2, t3) = (knot(p0, p1), knot(p1, p2), knot(p2, p3));
        let (t0, t1, t2, t3) = (0.0, t1, t1 + t2, t1 + t2 + t3);
        for k in 0..per {
            let t = t1 + (t2 - t1) * k as f64 / per as f64;
            let a1 = p0 * ((t1 - t) / (t1 - t0)) + p1 * ((t - t0) / (t1 - t0));
            let a2 = p1 * ((t2 - t) / (t2 - t1)) + p2 * ((t - t1) / (t2 - t1));
            let a3 = p2 * ((t3 - t) / (t3 - t2)) + p3 * ((t - t2) / (t3 - t2));
            let b1 = a1 * ((t2 - t) / (t2 - t0)) + a2 * ((t - t0) / (t2 - t0));
            let b2 = a2 * ((t3 - t) / (t3 - t1)) + a3 * ((t - t1) / (t3 - t1));
            out.push(b1 * ((t2 - t) / (t2 - t1)) + b2 * ((t - t1) / (t2 - t1)));
        }
    }
    if !closed {
        out.push(pts[n - 1]);
    }
    out
}

fn merge_shortest_segment(path: &mut Vec<sculta_core::math::Vec3>, closed: bool) {
    let n = path.len();
    let segs = if closed { n } else { n - 1 };
    let k = (0..segs)
        .min_by(|&a, &b| {
            let la = (path[(a + 1) % n] - path[a]).len();
            let lb = (path[(b + 1) % n] - path[b]).len();
            la.total_cmp(&lb)
        })
        .unwrap_or(0);
    let j = (k + 1) % n;
    if !closed && k == 0 {
        path.remove(1);
    } else if !closed && j == n - 1 {
        path.remove(k);
    } else {
        let mid = (path[k] + path[j]) * 0.5;
        path[k] = mid;
        path.remove(j);
    }
}

/// " — did you mean 'x'?" for the closest known name, plus the full list of accepted names.
fn unknown_name_hint(name: &str, known: &[&str]) -> String {
    let lower = name.to_lowercase();
    let best = known.iter().map(|k| (edit_distance(&lower, k), *k)).min();
    let suggestion = match best {
        Some((d, k)) if d <= 2.max(name.len() / 3) => format!(" (did you mean '{k}'?)"),
        _ => String::new(),
    };
    format!("{suggestion}; accepted: {}", known.join(", "))
}

/// Append a compact 1-line usage signature when a progressive-topic op fails so agents can self-correct without an extra `inspect(topic=...)` turn.
fn attach_topic_usage_hint(name: &str, err: String) -> String {
    if let Some(usage) = crate::op_usage_hint(name) {
        if !err.contains("usage:") {
            return format!("{err} (usage: {usage})");
        }
    }
    err
}

fn is_reserved_constant(name: &str) -> bool {
    matches!(name, "true" | "True" | "false" | "False" | "pi" | "PI")
}

fn is_bare_selector_kw(id: &str) -> bool {
    matches!(
        id,
        "vertical"
            | "horizontal"
            | "top_rim"
            | "bottom_rim"
            | "outer_rim"
            | "rim"
            | "sharp"
            | "boundary"
            | "all"
            | "top"
            | "bottom"
            | "front"
            | "back"
            | "left"
            | "right"
            | "sides"
            | "side"
            | "x"
            | "y"
            | "z"
            | "min"
            | "center"
            | "mid"
            | "max"
    )
}

fn is_builtin_name(name: &str) -> bool {
    CALL_NAMES.contains(&name)
        || PIPE_OP_NAMES.contains(&name)
        || matches!(name, "def" | "for" | "in" | "range")
        || is_reserved_constant(name)
}

fn allowed_call_kwargs(name: &str) -> Option<&'static [&'static str]> {
    Some(match name {
        "sqrt" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "abs" | "deg" | "rad" | "str" => &["x"],
        "atan2" => &["y", "x"],
        "floor" | "ceil" | "round" => &["x"],
        "min" | "max" => &[],
        "clamp" => &["x", "lo", "hi"],
        "pow" => &["base", "exp"],
        "rand" => &["i", "seed"],
        "noise" => &["x", "y", "z", "seed", "oct"],
        "heightfield" => &["h", "heights", "size", "base", "rot", "rotate", "at", "center", "z0"],
        "cushion" => &["w", "d", "h", "seam", "round", "tufts", "depth", "tuft_r", "pleats", "rot", "rotate", "at", "center", "z0"],
        "bezier" => &["points", "pts", "segs", "segments"],
        "nurbs" | "bspline" => &["points", "pts", "degree", "deg", "segs", "segments", "weights"],
        "clearance" => &["a", "b"],
        "zat" => &["part", "x", "y"],
        "section" => &["part", "p", "z"],
        "features" | "facts" => &["part", "p"],
        "checkpoint" | "rollback" | "del" | "remove" => &["name", "tag"],
        "group" => &["path", "name", "parts", "children", "pivot"],
        "joint" => &["group", "path", "type", "axis", "at", "pivot", "limits", "spin"],
        "socket" => &["name", "at", "group", "parent"],
        "inst" | "instance" => &["part", "mesh", "proto", "at", "pos", "rot", "rotate", "scale", "group", "parent", "name"],
        "units" | "unit" => &["name", "unit"],
        "undo" => &[],
        "box" => &["sx", "x", "w", "width", "sy", "y", "d", "depth", "sz", "z", "h", "height", "rot", "rotate", "at", "center", "z0"],
        "cyl" | "cylinder" | "prism" => &["r", "radius", "h", "height", "len", "length", "segs", "segments", "sides", "axis", "rot", "rotate", "at", "center", "z0"],
        "cone" | "frustum" => &["r0", "r_bot", "r_bottom", "r1", "r_top", "h", "height", "segs", "segments", "axis", "rot", "rotate", "at", "center", "z0"],
        "sphere" => &["r", "radius", "segs", "segments", "rings", "rot", "rotate", "at", "center", "z0"],
        "torus" => &["R", "major", "r", "minor", "segs", "segments", "rings", "rot", "rotate", "at", "center", "z0"],
        "revolve" => &["profile", "points", "pts", "segs", "segments", "rot", "rotate", "at", "center", "z0", "round", "smooth"],
        "arc_tube" => &["center", "at", "rx", "r_x", "rz", "r_z", "start", "start_deg", "a0", "end", "end_deg", "a1", "r", "tube_r", "radius", "segs", "segments", "arc_segs", "rot", "rotate", "z0"],
        "tube" => &["points", "pts", "r", "radius", "segs", "segments", "closed", "rot", "rotate", "at", "center", "z0", "bend", "smooth"],
        "extrude2d" => &["points", "pts", "z0", "z1", "holes", "round", "rot", "rotate", "at", "center"],
        "pipe" | "hollow_cyl" => &["r_out", "ro", "outer", "r", "r_in", "ri", "inner", "h", "height", "len", "length", "segs", "segments", "axis", "rot", "rotate", "at", "center", "z0"],
        "loft" => &["sections", "profiles", "segs", "segments", "thickness", "t", "wall", "align", "rot", "rotate", "at", "center", "z0"],
        "sheet" => &["rows", "grid", "points", "pts", "thickness", "t", "wall", "wrap_u", "closed", "rot", "rotate", "at", "center", "z0"],
        "thread" | "helix" => &["r_minor", "r_min", "r_in", "r0", "r", "r_major", "r_maj", "r_out", "r1", "pitch", "p", "turns", "n", "segs", "segments", "rot", "rotate", "at", "center", "z0"],
        "sweep" => &["profile", "path", "closed", "scale_end", "taper", "twist", "twist_deg", "rot", "rotate", "at", "center", "z0"],
        "text3d" | "text" => &["text", "size", "h", "height", "depth", "d", "t", "rot", "rotate", "at", "center", "z0"],
        "gear" => &["teeth", "z", "n", "module", "m", "h", "height", "pressure_angle", "pa", "bore", "bore_r", "rot", "rotate", "at", "center", "z0"],
        "load_scene" | "load_solid" => &["path", "yup"],
        "load" | "import" => &["path", "file", "yup", "rot", "rotate", "at", "center", "z0"],
        "pivot" => &["mode", "at"],
        "smooth" => &["angle", "weighted"],
        "flat" => &[],
        _ => return None,
    })
}

fn allowed_pipe_kwargs(op_name: &str) -> Option<&'static [&'static str]> {
    Some(match op_name {
        "add" | "union" | "cut" | "sub" | "diff" | "intersect" => &["other", "at", "blend", "voxel"],
        "bevel" => &["edges", "w", "width", "r", "radius", "segs", "segments"],
        "shell" => &["t", "thickness", "wall", "open_top"],
        "extrude" => &["faces", "dist", "d"],
        "inset" => &["faces", "amt", "amount", "depth"],
        "subsurf" | "subdiv" => &["levels", "level", "n", "crease"],
        "move" | "translate" | "rot" | "rotate" | "scale" | "align_z0" | "flat" => &[],
        "color" => &["alpha", "opacity", "a", "faces", "tag"],
        "align" => &["axis", "mode", "val", "to"],
        "on" | "place_on" => &["base", "gap"],
        "mat" | "material" => &[
            "name",
            "color",
            "metallic",
            "m",
            "roughness",
            "r",
            "alpha",
            "opacity",
            "a",
            "emissive",
            "emissive_strength",
            "transmission",
            "ior",
            "double_sided",
            "faces",
            "tag",
            "tex",
        ],
        "mirror" => &["axis", "union"],
        "pattern_linear" | "array" => &["count", "n", "step", "union"],
        "pattern_radial" | "radial" => &["count", "n", "r", "radius", "axis", "union"],
        "decimate" | "lod" => &["ratio", "faces", "target_faces"],
        "smooth" => &["angle", "weighted"],
        "pivot" => &["mode", "at"],
        "solidify" => &["t", "thickness", "offset", "open_top"],
        "deform" => &["mode", "axis", "path", "corners", "angle", "factor", "subdivs"],
        "unwrap" | "uv" => &["angle", "margin"],
        "vcolor" | "bake_color" => &["color", "low", "high", "axis", "sun", "shadow", "ambient", "steps", "ao", "faces", "multiply"],
        "remesh" => &["voxel_size", "size"],
        "bisect" => &["normal", "offset", "clear_inner"],
        "group" => &["path", "name"],
        "allow" => &[],
        "displace" => &["amount", "amt", "size", "seed", "oct", "jitter", "dir", "faces"],
        "bulge" => &["amount", "amt", "faces"],
        "pinch" => &["at", "r", "depth", "folds"],
        _ => return None,
    })
}

#[derive(Clone)]
struct MacroParam {
    name: String,
    default_range: Option<(usize, usize)>,
}

#[derive(Clone)]
struct MacroDef {
    params: Vec<MacroParam>,
    /// Block form (`def f(x):` ... `return e`): local `name = expr` lines, in order, as token
    /// ranges; evaluated at each call in the macro's scope, gone after it.
    locals: Vec<(String, usize, usize)>,
    body_start: usize,
    body_end: usize,
}

struct Parser<'a> {
    toks: Vec<(Tok, usize)>,
    pos: usize,
    depth: usize,
    stmts: usize,
    comp_steps: usize,
    macro_depth: usize,
    macro_calls: usize,
    scene: &'a mut Scene,
    vars: HashMap<String, Val>,
    macros: HashMap<String, MacroDef>,
    last_stmt_bare_selector: Option<(usize, String, String)>,
    pending_group: Option<String>,
    /// Name being assigned by the current statement (`pieds = inst(...)` -> `pieds`).
    stmt_target: Option<String>,
    /// `allow(...)` written as a statement: OR-ed into every part assigned after it.
    default_allow: u8,
    /// Instance sets named by default (no `name=`) so far, with their line.
    auto_inst: HashMap<String, usize>,
    bool_read_depth: usize,
    consumed_reads: Vec<String>,
    /// Swollen (`| bulge()`) parts and variables the current statement reads, with their boxes:
    /// a failed union then names the pair that met almost tangent.
    bulged_reads: Vec<(String, sculta_core::math::Aabb)>,
    refined_reads: Vec<String>,
    /// Named parts assigned by this script, in order, for the duplicate-part check.
    assigned_parts: Vec<String>,
    /// Variables bound by the list comprehensions being evaluated, with the value each had before
    /// the loop (outermost first). Macro bodies must not see them.
    comp_scopes: Vec<Vec<(String, Option<Val>)>>,
    invariant_err: Option<crate::LangError>,
    /// Keyword args of the call parsed last whose value is a literal tuple `(a, b, c[, d])` of
    /// numbers: a `mat(tex=)` param written that way is one colour, not a per-instance list.
    tuple_kw: HashSet<String>,
    /// Materials defined so far by a named `mat("name", ...)`, reused by a name-only `mat("name")`.
    named_mats: HashMap<String, sculta_core::Material>,
    /// Material names already warned about (undefined or redefined), so each warns once.
    mat_warned: HashSet<String>,
}

/// `blend=r` / `voxel=h` of a boolean op as `(blend, voxel)`: blend 0 (or absent) keeps the exact
/// sharp boolean, voxel 0 (or absent) lets the core pick one (blend/4).
fn blend_params(kw: &HashMap<String, Val>, ctx: &str) -> Result<(f64, f64), String> {
    let num = |k: &str| kw.get(k).map(|v| v.as_num(ctx)).transpose();
    let blend = num("blend")?.unwrap_or(0.0);
    let voxel = num("voxel")?.unwrap_or(0.0);
    if !blend.is_finite() || blend < 0.0 {
        return Err(format!(
            "{ctx}: blend must be a radius >= 0 (got {blend}): blend=r rounds the joint about r wide, blend=0 keeps the sharp boolean"
        ));
    }
    if !voxel.is_finite() || voxel < 0.0 {
        return Err(format!("{ctx}: voxel must be >= 0 (got {voxel}): voxel=0 or none = blend/4"));
    }
    Ok((blend, voxel))
}

/// Every tool copied to every placement (placement-major, the order of `at=[...]`): the operands
/// of a blended boolean, folded in one call on one grid.
fn placed_copies(tools: &[PolyMesh], placements: &[Vec3]) -> Vec<PolyMesh> {
    placements
        .iter()
        .flat_map(|&p| {
            tools.iter().map(move |t| {
                let mut c = t.clone();
                if p.len_sq() > 1e-12 {
                    c.translate(p);
                }
                c
            })
        })
        .collect()
}

#[inline]
fn is_boolean_op(name: &str) -> bool {
    matches!(name, "add" | "union" | "cut" | "sub" | "diff" | "intersect")
}

#[inline]
fn is_inplace_refinement_op(name: &str) -> bool {
    matches!(
        name,
        "bevel"
            | "shell"
            | "extrude"
            | "inset"
            | "subsurf"
            | "subdiv"
            | "mat"
            | "material"
            | "color"
            | "decimate"
            | "lod"
            | "smooth"
            | "flat"
            | "solidify"
            | "deform"
            | "unwrap"
            | "uv"
            | "remesh"
            | "bisect"
    )
}

impl<'a> Parser<'a> {
    fn enter(&mut self) -> Result<(), String> {
        self.depth += 1;
        if self.depth > MAX_PARSE_DEPTH {
            return Err(format!("line {}: expression nesting exceeds limit ({MAX_PARSE_DEPTH})", self.line()));
        }
        Ok(())
    }
    fn leave(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }
    fn peek(&self) -> &Tok {
        &self.toks[self.pos].0
    }
    fn line(&self) -> usize {
        self.toks[self.pos].1
    }
    fn bump(&mut self) -> Tok {
        let t = self.toks[self.pos].0.clone();
        if self.pos + 1 < self.toks.len() {
            self.pos += 1;
        }
        t
    }
    fn expect(&mut self, expected: &Tok) -> Result<(), String> {
        if self.peek() == expected {
            self.bump();
            Ok(())
        } else {
            Err(format!("line {}: expected {}, got {}", self.line(), expected.describe(), self.peek().describe()))
        }
    }

    fn run(&mut self) -> Result<(), String> {
        while !matches!(self.peek(), Tok::Eof) {
            while matches!(self.peek(), Tok::Newline) {
                self.bump();
            }
            if matches!(self.peek(), Tok::Eof) {
                break;
            }
            self.stmts += 1;
            let max_stmts = self.scene.max_statements;
            if max_stmts > 0 && self.stmts > max_stmts {
                return Err(format!("script exceeds maximum statement limit ({max_stmts})"));
            }
            self.parse_stmt()?;
            if !matches!(self.peek(), Tok::Newline | Tok::Eof) {
                return Err(format!(
                    "line {}: unexpected {} after end of statement (one statement per line, or separate with ';')",
                    self.line(),
                    self.peek().describe()
                ));
            }
            while matches!(self.peek(), Tok::Newline) {
                self.bump();
            }
        }
        self.warn_duplicate_parts();
        if let Some((line, name, sel)) = self.last_stmt_bare_selector.take() {
            let fallback = self.scene.last_part_name().unwrap_or("none").to_string();
            if self.scene.strict_manifold {
                return Err(format!(
                    "line {line}: '{name} = {sel}' evaluates to selector keyword '{sel}', not a part (no part '{name}' was created; export would fall back to '{fallback}')"
                ));
            }
            self.scene.push_warning(format!(
                "line {line}: '{name} = {sel}' evaluates to selector keyword '{sel}', not a part; exporting '{fallback}'"
            ));
        }
        Ok(())
    }

    /// Warn when a part this script assigned has the same geometry as another live named part:
    /// the scene (and every export) then holds it twice, usually because a building block was
    /// named without `_` (`wheel = ...` then `rim = wheel | mat(...)`).
    fn warn_duplicate_parts(&mut self) {
        let live: Vec<String> = self
            .scene
            .part_names()
            .into_iter()
            .filter(|n| !n.starts_with('_'))
            .collect();
        let mut warned: Vec<(String, String)> = Vec::new();
        for name in std::mem::take(&mut self.assigned_parts) {
            let Ok(a) = self.scene.get_part(&name) else { continue };
            if a.verts.is_empty() || !live.contains(&name) {
                continue;
            }
            for other in &live {
                if *other == name || warned.iter().any(|(x, y)| (x == other && *y == name) || (*x == name && y == other)) {
                    continue;
                }
                let Ok(b) = self.scene.get_part(other) else { continue };
                let same = a.verts.len() == b.verts.len()
                    && a.faces.len() == b.faces.len()
                    && a.verts.iter().zip(&b.verts).all(|(p, q)| (*p - *q).len_sq() <= 1e-18);
                if same {
                    warned.push((name.clone(), other.clone()));
                }
            }
        }
        for (a, b) in warned {
            let (first, second) = if a < b { (a, b) } else { (b, a) };
            self.scene.push_warning(format!(
                "DUPLICATE_PART: '{first}' and '{second}' have identical geometry, so the scene exports it twice; \
                 if one is only a building block, name it with a leading '_' (local) or del(\"name\") it"
            ));
        }
    }

    fn map_scene_err(&mut self, ctx: &str, err: sculta_core::SceneError) -> String {
        let mut typed = crate::LangError::from_scene(ctx, err);
        // A revolve hint pushed for this statement explains most self-intersections of thin
        // walls; warnings are dropped with the rolled-back statement, so carry it in the error.
        if let crate::LangError::InvariantViolation { reason, .. } = &mut typed {
            if let Some(h) = self.scene.eval_warnings.iter().rev().find(|w| w.contains("open profile, closed through the axis")) {
                let tail = h.split_once(": open profile").map(|(_, t)| t).unwrap_or(h);
                reason.push_str(&format!("; revolve: open profile{tail}"));
            }
        }
        if let crate::LangError::InvariantViolation { reason, .. } = &mut typed {
            if let Some(named) = tangent_pair_hint(reason, &self.bulged_reads) {
                *reason = named;
            }
        }
        let msg = typed.to_string();
        if typed.is_invariant_violation() {
            self.invariant_err = Some(typed);
        }
        msg
    }

    fn parse_stmt(&mut self) -> Result<(), String> {
        let stmt_line = self.line();
        self.last_stmt_bare_selector = None;
        self.pending_group = None;
        self.consumed_reads.clear();
        self.bulged_reads.clear();
        self.refined_reads.clear();
        // Check `def name(p1, p2=default) = expr`
        if matches!(self.peek(), Tok::Ident(s) if s == "def")
            && !matches!(self.toks.get(self.pos + 1).map(|t| &t.0), Some(Tok::Eq))
        {
            return self.parse_def_stmt();
        }
        // `let ID = expr` is the plain assignment `ID = expr` (the keyword is optional).
        if matches!(self.peek(), Tok::Ident(s) if s == "let")
            && matches!(self.toks.get(self.pos + 1).map(|t| &t.0), Some(Tok::Ident(_)))
            && matches!(self.toks.get(self.pos + 2).map(|t| &t.0), Some(Tok::Eq))
        {
            self.bump();
        }
        // Check `ID = expr`
        if let Tok::Ident(name) = self.peek().clone() {
            if self.pos + 1 < self.toks.len() && matches!(self.toks[self.pos + 1].0, Tok::Eq) {
                if is_reserved_constant(&name) {
                    return Err(format!(
                        "line {stmt_line}: cannot assign to built-in constant '{name}'"
                    ));
                }
                self.bump(); // ident
                self.bump(); // '='
                let rhs_start = self.pos;
                self.stmt_target = Some(name.clone());
                let val = self.parse_pipe_certified();
                self.stmt_target = None;
                let (val, val_certs) = val?;
                let rhs_end = self.pos;
                if rhs_end == rhs_start + 1 {
                    if let Tok::Ident(ref rhs_id) = self.toks[rhs_start].0 {
                        if is_bare_selector_kw(rhs_id)
                            && matches!(&val, Val::Str(s) if s == rhs_id)
                        {
                            self.last_stmt_bare_selector =
                                Some((stmt_line, name.clone(), rhs_id.clone()));
                        }
                    }
                }
                let stored_val = match val {
                    Val::Mesh(mut m) => {
                        if self.default_allow != 0 {
                            Arc::make_mut(&mut m).lint_allow |= self.default_allow;
                        }
                        if !name.starts_with('_') {
                            let ctx = format!("line {stmt_line}");
                            self.scene
                                .set_part_certified(name.clone(), Arc::unwrap_or_clone(m), val_certs)
                                .map_err(|e| self.map_scene_err(&ctx, e))?;
                            if !self.assigned_parts.contains(&name) {
                                self.assigned_parts.push(name.clone());
                            }
                            if let Some(grp) = self.pending_group.take() {
                                self.scene
                                    .set_part_group(&name, grp)
                                    .map_err(|e| self.map_scene_err(&ctx, e))?;
                            }
                            for consumed in std::mem::take(&mut self.consumed_reads) {
                                if consumed != name {
                                    self.scene.mark_consumed_operand(&consumed);
                                }
                            }
                            let dst_bb = self.scene.get_part(&name).ok().map(|p| p.aabb());
                            for refined in std::mem::take(&mut self.refined_reads) {
                                if refined != name {
                                    if let (Some(dbb), Ok(src)) = (dst_bb, self.scene.get_part(&refined)) {
                                        if dbb.is_valid() && src.aabb().overlaps(&dbb, 0.0) {
                                            self.scene.mark_consumed_operand(&refined);
                                        }
                                    }
                                }
                            }
                            // Keep Parser::vars synced with the winding-corrected mesh stored in Scene.
                            Val::Mesh(Arc::clone(
                                self.scene
                                    .get_part(&name)
                                    .map_err(|e| format!("line {stmt_line}: {e}"))?,
                            ))
                        } else {
                            if let Some((si, mf)) = val_certs {
                                if let Some(inner) = Arc::get_mut(&mut m) {
                                    inner.add_certificates(si, mf);
                                }
                            }
                            Val::Mesh(m)
                        }
                    }
                    Val::Num(n) => {
                        if !name.starts_with('_') && n.is_finite() {
                            self.scene.set_scalar(name.clone(), n);
                        }
                        Val::Num(n)
                    }
                    other => other,
                };
                self.vars.insert(name, stored_val);
                return Ok(());
            }
        }
        let (val, val_certs) = self.parse_pipe_certified()?;
        let pending_consumed = std::mem::take(&mut self.consumed_reads);
        let pending_refined = std::mem::take(&mut self.refined_reads);
        // If a standalone expression evaluates to a mesh and scene has no parts yet, keep it as "result"
        if let Val::Mesh(m) = val {
            if self.scene.part_names().is_empty() {
                let ctx = format!("line {stmt_line}");
                self.scene
                    .set_part_certified("result", Arc::unwrap_or_clone(m), val_certs)
                    .map_err(|e| self.map_scene_err(&ctx, e))?;
                for consumed in pending_consumed {
                    if consumed != "result" {
                        self.scene.mark_consumed_operand(&consumed);
                    }
                }
                let dst_bb = self.scene.get_part("result").ok().map(|p| p.aabb());
                for refined in pending_refined {
                    if refined != "result" {
                        if let (Some(dbb), Ok(src)) = (dst_bb, self.scene.get_part(&refined)) {
                            if dbb.is_valid() && src.aabb().overlaps(&dbb, 0.0) {
                                self.scene.mark_consumed_operand(&refined);
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn parse_def_stmt(&mut self) -> Result<(), String> {
        let def_line = self.line();
        self.bump(); // 'def'
        let macro_name = match self.bump() {
            Tok::Ident(s) => s,
            other => {
                return Err(format!(
                    "line {def_line}: expected macro name after 'def', got {}",
                    other.describe()
                ))
            }
        };
        if is_builtin_name(&macro_name) {
            return Err(format!("line {def_line}: cannot redefine built-in '{macro_name}'"));
        }
        self.expect(&Tok::LParen)?;
        let mut params: Vec<MacroParam> = Vec::new();
        let mut seen_default = false;
        while !matches!(self.peek(), Tok::RParen | Tok::Eof) {
            let p_line = self.line();
            let pname = match self.bump() {
                Tok::Ident(s) => s,
                other => {
                    return Err(format!(
                        "line {p_line}: expected parameter name in macro '{macro_name}', got {}",
                        other.describe()
                    ))
                }
            };
            if params.iter().any(|p| p.name == pname) {
                return Err(format!(
                    "line {p_line}: duplicate parameter '{pname}' in macro '{macro_name}'"
                ));
            }
            let default_range = if matches!(self.peek(), Tok::Eq) {
                self.bump(); // '='
                let d_start = self.pos;
                let mut p_depth = 0usize;
                let mut b_depth = 0usize;
                while !matches!(self.peek(), Tok::Eof) {
                    if p_depth == 0 && b_depth == 0 && matches!(self.peek(), Tok::Comma | Tok::RParen) {
                        break;
                    }
                    match self.peek() {
                        Tok::LParen => p_depth += 1,
                        Tok::RParen => p_depth = p_depth.saturating_sub(1),
                        Tok::LBracket | Tok::Index => b_depth += 1,
                        Tok::RBracket => b_depth = b_depth.saturating_sub(1),
                        _ => {}
                    }
                    self.bump();
                }
                let d_end = self.pos;
                if d_start == d_end {
                    return Err(format!(
                        "line {p_line}: missing default expression for parameter '{pname}' in macro '{macro_name}'"
                    ));
                }
                seen_default = true;
                Some((d_start, d_end))
            } else {
                if seen_default {
                    return Err(format!(
                        "line {p_line}: non-default parameter '{pname}' follows default parameter in macro '{macro_name}'"
                    ));
                }
                None
            };
            params.push(MacroParam {
                name: pname,
                default_range,
            });
            if matches!(self.peek(), Tok::Comma) {
                self.bump();
            } else {
                break;
            }
        }
        self.expect(&Tok::RParen)?;
        let mut locals: Vec<(String, usize, usize)> = Vec::new();
        let (body_start, body_end) = if matches!(self.peek(), Tok::Colon) {
            // Block form: `def f(x):` then `name = expr` lines (`let` optional), then `return expr`.
            self.bump(); // ':'
            loop {
                while matches!(self.peek(), Tok::Newline) {
                    self.bump();
                }
                let l = self.line();
                match self.peek().clone() {
                    Tok::Eof => {
                        return Err(format!(
                            "line {def_line}: macro '{macro_name}' block has no `return expr` line (def {macro_name}(...): / name = expr lines / return expr)"
                        ));
                    }
                    Tok::Ident(k) if k == "return" => {
                        self.bump();
                        break self.scan_def_line(&macro_name, def_line)?;
                    }
                    Tok::Ident(k) if k == "def" => {
                        return Err(format!("line {l}: a def cannot be nested in macro '{macro_name}'; define it before"));
                    }
                    _ => {}
                }
                if matches!(self.peek(), Tok::Ident(k) if k == "let")
                    && matches!(self.toks.get(self.pos + 1).map(|t| &t.0), Some(Tok::Ident(_)))
                {
                    self.bump(); // optional 'let'
                }
                let lname = match self.bump() {
                    Tok::Ident(n) if !is_reserved_constant(&n) => n,
                    other => {
                        return Err(format!(
                            "line {l}: in macro '{macro_name}', expected `name = expr` or `return expr`, got {}",
                            other.describe()
                        ))
                    }
                };
                if !matches!(self.peek(), Tok::Eq) {
                    return Err(format!(
                        "line {l}: in macro '{macro_name}', expected '=' after '{lname}' (block lines are `name = expr`, the last one `return expr`)"
                    ));
                }
                self.bump(); // '='
                let (a, b) = self.scan_def_line(&macro_name, l)?;
                locals.push((lname, a, b));
            }
        } else {
            self.expect(&Tok::Eq)?;
            self.scan_def_line(&macro_name, def_line)?
        };
        self.macros.insert(
            macro_name,
            MacroDef {
                params,
                locals,
                body_start,
                body_end,
            },
        );
        Ok(())
    }

    /// Token range of one expression up to the end of its line (brackets checked).
    fn scan_def_line(&mut self, macro_name: &str, def_line: usize) -> Result<(usize, usize), String> {
        let body_start = self.pos;
        let mut p_depth = 0usize;
        let mut b_depth = 0usize;
        while !matches!(self.peek(), Tok::Newline | Tok::Eof) {
            match self.peek() {
                Tok::LParen => p_depth += 1,
                Tok::RParen => {
                    if p_depth == 0 {
                        return Err(format!("line {}: unmatched ')' in macro '{macro_name}'", self.line()));
                    }
                    p_depth -= 1;
                }
                Tok::LBracket | Tok::Index => b_depth += 1,
                Tok::RBracket => {
                    if b_depth == 0 {
                        return Err(format!("line {}: unmatched ']' in macro '{macro_name}'", self.line()));
                    }
                    b_depth -= 1;
                }
                _ => {}
            }
            self.bump();
        }
        if p_depth != 0 || b_depth != 0 {
            return Err(format!("line {def_line}: unclosed delimiter in macro '{macro_name}'"));
        }
        let body_end = self.pos;
        if body_start == body_end {
            return Err(format!("line {def_line}: macro '{macro_name}' requires a body expression after '=' (or after `return`)"));
        }
        Ok((body_start, body_end))
    }

    /// `A if C else B` around a pipe expression. Lazy: only the chosen branch is evaluated, so a
    /// recursive `def` can stop (`def f(n) = box(1,1,1) if n <= 1 else f(n - 1) | add(...)`).
    fn parse_pipe(&mut self) -> Result<Val, String> {
        let (mut val, certs) = self.parse_pipe_certified()?;
        if let (Val::Mesh(ref mut m), Some((si, mf))) = (&mut val, certs) {
            if let Some(inner) = Arc::get_mut(m) {
                inner.add_certificates(si, mf);
            }
        }
        Ok(val)
    }

    /// [`Self::parse_pipe`] with the certificates of a mesh result: `A if C else B` around a
    /// pipe expression, only the chosen branch evaluated.
    fn parse_pipe_certified(&mut self) -> Result<(Val, Option<(bool, bool)>), String> {
        let Some((if_pos, else_pos)) = self.find_conditional() else {
            return self.parse_pipe_certified_inner();
        };
        let a_start = self.pos;
        let line = self.line();
        self.pos = if_pos + 1;
        let c = self.parse_or()?;
        if self.pos != else_pos {
            return Err(format!("line {}: unexpected {} in 'if' condition (expected 'else')", self.line(), self.peek().describe()));
        }
        if c.as_bool(&format!("line {line}: 'if' condition"))? {
            self.pos = a_start;
            let v = self.parse_pipe_certified_inner()?;
            if self.pos != if_pos {
                return Err(format!("line {}: unexpected {} before 'if'", self.line(), self.peek().describe()));
            }
            self.pos = else_pos + 1;
            self.skip_expr();
            Ok(v)
        } else {
            self.pos = else_pos + 1;
            self.parse_pipe_certified()
        }
    }

    /// From the current position, find a depth-0 `if` and its matching `else` before the end of the
    /// expression (`,` `)` `]` end of line, `for`). An `if` with no `else` (a comprehension filter) is not one.
    fn find_conditional(&self) -> Option<(usize, usize)> {
        let mut k = self.pos;
        let mut depth = 0usize;
        let mut if_pos = None;
        let mut open_ifs = 0usize;
        while let Some((tok, _)) = self.toks.get(k) {
            match tok {
                Tok::Eof => return None,
                Tok::LParen | Tok::LBracket | Tok::Index => depth += 1,
                Tok::RParen | Tok::RBracket | Tok::Comma | Tok::Newline if depth == 0 => return None,
                Tok::RParen | Tok::RBracket => depth -= 1,
                Tok::Ident(s) if depth == 0 && s == "for" => return None,
                Tok::Ident(s) if depth == 0 && s == "if" => {
                    if if_pos.is_none() {
                        if_pos = Some(k);
                    }
                    open_ifs += 1;
                }
                Tok::Ident(s) if depth == 0 && s == "else" => {
                    if open_ifs == 0 {
                        return None;
                    }
                    open_ifs -= 1;
                    if open_ifs == 0 {
                        return if_pos.map(|i| (i, k));
                    }
                }
                _ => {}
            }
            k += 1;
        }
        None
    }

    /// Skip one expression without evaluating it: up to a depth-0 `,` `)` `]`, end of line or `for`.
    fn skip_expr(&mut self) {
        let mut depth = 0usize;
        loop {
            match self.peek() {
                Tok::Eof => return,
                Tok::LParen | Tok::LBracket | Tok::Index => depth += 1,
                Tok::RParen | Tok::RBracket | Tok::Comma | Tok::Newline if depth == 0 => return,
                Tok::RParen | Tok::RBracket => depth -= 1,
                Tok::Ident(s) if depth == 0 && s == "for" => return,
                _ => {}
            }
            self.bump();
        }
    }

    fn parse_pipe_certified_inner(&mut self) -> Result<(Val, Option<(bool, bool)>), String> {
        self.enter()?;
        let res = (|| {
            let head_start = self.pos;
            let mut cur = self.parse_or()?;
            let head_ident = if self.pos == head_start + 1 {
                if let Tok::Ident(ref id) = self.toks[head_start].0 {
                    Some(id.clone())
                } else {
                    None
                }
            } else {
                None
            };
            let mut used_bool_op = false;
            let mut used_refine_op = false;
            let mut pipe_certs: Option<(bool, bool)> = None;
            let mut first_pipe = true;
            while matches!(self.peek(), Tok::Pipe) {
                self.bump();
                let line = self.line();
                let op_name = match self.bump() {
                    Tok::Ident(s) => s,
                    other => return Err(format!("line {line}: expected op name after '|', got {}", other.describe())),
                };
                if let Some(mdef) = self.macros.get(&op_name).cloned() {
                    // `m | f(a, b)` calls the macro as `f(m, a, b)`.
                    let (mut pos_args, kw_args) = self.parse_call_args()?;
                    pos_args.insert(0, cur);
                    cur = self.eval_macro_call(&op_name, mdef, pos_args, kw_args, line)?;
                    continue;
                }
                let is_bool = is_boolean_op(&op_name);
                if is_inplace_refinement_op(&op_name) {
                    used_refine_op = true;
                }
                if is_bool {
                    self.bool_read_depth += 1;
                }
                // `| flat` with nothing after it reads as `| flat()`: any op, its own checks
                // then report a missing argument; anything else needs the parentheses
                let args_res = match self.peek() {
                    Tok::LParen => self.parse_call_args(),
                    Tok::Pipe | Tok::Newline | Tok::Eof | Tok::RParen => Ok((Vec::new(), HashMap::new())),
                    other => Err(format!(
                        "line {line}: '{op_name}' takes its arguments in parentheses: `| {op_name}(...)`, got {}",
                        other.describe()
                    )),
                };
                if is_bool {
                    self.bool_read_depth = self.bool_read_depth.saturating_sub(1);
                    used_bool_op = true;
                }
                let (pos_args, kw_args) = args_res?;
                let base = self.mesh_or_union(cur, &format!("line {line}: pipe into '{op_name}'"))?;
                let in_certs = if first_pipe {
                    head_ident
                        .as_deref()
                        .and_then(|id| self.scene.part_certificates_for_arc(id, &base))
                } else {
                    pipe_certs
                };
                first_pipe = false;
                let (next_mesh, next_certs) =
                    self.apply_pipe_op_certified(base, in_certs, &op_name, pos_args, kw_args, line)?;
                pipe_certs = next_certs;
                cur = Val::Mesh(Arc::new(next_mesh));
            }
            if let Some(id) = head_ident {
                if self.scene.get_part(&id).is_ok() {
                    if used_bool_op {
                        self.consumed_reads.push(id);
                    } else if used_refine_op {
                        self.refined_reads.push(id);
                    }
                }
            }
            Ok((cur, pipe_certs))
        })();
        self.leave();
        res
    }

    fn is_kw(&self, kw: &str) -> bool {
        matches!(self.peek(), Tok::Ident(s) if s == kw)
    }

    /// `a or b`: true if either side is true. Both sides are parsed (the evaluator runs while it
    /// parses); an error on the right is ignored when the left side already decides the result.
    fn parse_or(&mut self) -> Result<Val, String> {
        let mut lhs = self.parse_and()?;
        while self.is_kw("or") {
            let line = self.line();
            self.bump();
            let a = lhs.as_bool(&format!("line {line}: 'or'"))?;
            let rhs = self.parse_and_guarded(a)?;
            lhs = Val::Bool(a || rhs.map(|v| v.as_bool(&format!("line {line}: 'or'"))).transpose()?.unwrap_or(false));
        }
        Ok(lhs)
    }

    fn parse_and(&mut self) -> Result<Val, String> {
        let mut lhs = self.parse_not()?;
        while self.is_kw("and") {
            let line = self.line();
            self.bump();
            let a = lhs.as_bool(&format!("line {line}: 'and'"))?;
            let rhs = self.parse_not_guarded(!a)?;
            lhs = Val::Bool(a && rhs.map(|v| v.as_bool(&format!("line {line}: 'and'"))).transpose()?.unwrap_or(false));
        }
        Ok(lhs)
    }

    /// Parse the right side of `or`; when `decided`, a failing right side is skipped to its end.
    fn parse_and_guarded(&mut self, decided: bool) -> Result<Option<Val>, String> {
        if !decided {
            return self.parse_and().map(Some);
        }
        let start = self.pos;
        match self.parse_and() {
            Ok(_) => Ok(None),
            Err(_) => {
                self.pos = start;
                self.skip_operand(&["or"]);
                Ok(None)
            }
        }
    }

    fn parse_not_guarded(&mut self, decided: bool) -> Result<Option<Val>, String> {
        if !decided {
            return self.parse_not().map(Some);
        }
        let start = self.pos;
        match self.parse_not() {
            Ok(_) => Ok(None),
            Err(_) => {
                self.pos = start;
                self.skip_operand(&["and", "or"]);
                Ok(None)
            }
        }
    }

    /// Move past one operand: up to a depth-0 `,` `)` `]` `|`, end of line, `for`/`if`, or one of `stops`.
    fn skip_operand(&mut self, stops: &[&str]) {
        let mut depth = 0usize;
        loop {
            match self.peek() {
                Tok::Eof => return,
                Tok::LParen | Tok::LBracket | Tok::Index => depth += 1,
                Tok::RParen | Tok::RBracket | Tok::Comma | Tok::Pipe | Tok::Newline if depth == 0 => return,
                Tok::RParen | Tok::RBracket => depth -= 1,
                Tok::Ident(s) if depth == 0 && (s == "for" || s == "if" || stops.contains(&s.as_str())) => return,
                _ => {}
            }
            self.bump();
        }
    }

    fn parse_not(&mut self) -> Result<Val, String> {
        if self.is_kw("not") && !matches!(self.toks.get(self.pos + 1).map(|t| &t.0), Some(Tok::Eq)) {
            let line = self.line();
            self.bump();
            let v = self.parse_not()?;
            return Ok(Val::Bool(!v.as_bool(&format!("line {line}: 'not'"))?));
        }
        self.parse_cmp()
    }

    /// `a < b`, `a == b`, ...; chains like Python: `0 < x <= 1` means `0 < x and x <= 1`.
    fn parse_cmp(&mut self) -> Result<Val, String> {
        let first = self.parse_add()?;
        let not_in = self.is_kw("not") && matches!(self.toks.get(self.pos + 1).map(|t| &t.0), Some(Tok::Ident(s)) if s == "in");
        if self.is_kw("in") || not_in {
            let line = self.line();
            self.bump();
            if not_in {
                self.bump();
            }
            let ctx = format!("line {line}: 'in'");
            let hay = self.parse_add()?;
            let found = match &hay {
                Val::List(xs) => {
                    let mut f = false;
                    for x in xs {
                        if vals_equal(&first, x, &ctx)? {
                            f = true;
                            break;
                        }
                    }
                    f
                }
                Val::Str(s) => s.contains(first.as_str(&ctx)?),
                _ => return Err(format!("{ctx}: expected a list or string on the right")),
            };
            return Ok(Val::Bool(found != not_in));
        }
        if !matches!(self.peek(), Tok::EqEq | Tok::Ne | Tok::Lt | Tok::Le | Tok::Gt | Tok::Ge) {
            return Ok(first);
        }
        let mut lhs = first;
        let mut acc = true;
        while matches!(self.peek(), Tok::EqEq | Tok::Ne | Tok::Lt | Tok::Le | Tok::Gt | Tok::Ge) {
            let line = self.line();
            let op = self.bump();
            let rhs = self.parse_add()?;
            let ctx = format!("line {line}: comparison {}", op.describe());
            let r = match op {
                Tok::EqEq => vals_equal(&lhs, &rhs, &ctx)?,
                Tok::Ne => !vals_equal(&lhs, &rhs, &ctx)?,
                _ => {
                    let (a, b) = match (&lhs, &rhs) {
                        (Val::Num(a), Val::Num(b)) => (*a, *b),
                        _ => return Err(format!("{ctx}: '<' '<=' '>' '>=' compare numbers only")),
                    };
                    match op {
                        Tok::Lt => a < b,
                        Tok::Le => a <= b,
                        Tok::Gt => a > b,
                        _ => a >= b,
                    }
                }
            };
            acc = acc && r;
            lhs = rhs;
        }
        Ok(Val::Bool(acc))
    }

    fn parse_add(&mut self) -> Result<Val, String> {
        let mut lhs = self.parse_mul()?;
        while matches!(self.peek(), Tok::Plus | Tok::Minus) {
            let line = self.line();
            let op = self.bump();
            let rhs = self.parse_mul()?;
            let ctx = format!("line {line}: arithmetic");
            if op == Tok::Plus {
                match (&lhs, &rhs) {
                    // Lists of points, parts or strings join; two lists of numbers could mean a
                    // vector sum or a join, so they still need concat().
                    (Val::List(a), Val::List(b)) => {
                        if a.iter().chain(b.iter()).all(|v| matches!(v, Val::Num(_))) {
                            return Err(format!("{ctx}: '+' on two lists of numbers is ambiguous (vector sum or join): add the components for a sum, or use concat(a, b)"));
                        }
                        let mut joined = a.clone();
                        joined.extend(b.iter().cloned());
                        lhs = Val::List(joined);
                        continue;
                    }
                    (Val::Str(a), Val::Str(b)) => {
                        lhs = Val::Str(format!("{a}{b}"));
                        continue;
                    }
                    (Val::Str(_), Val::Num(_)) | (Val::Num(_), Val::Str(_)) => {
                        return Err(format!("{ctx}: cannot add text and a number; use str(n)"))
                    }
                    _ => {}
                }
            }
            let a = lhs.as_num(&ctx)?;
            let b = rhs.as_num(&ctx)?;
            let r = if op == Tok::Plus { a + b } else { a - b };
            lhs = Val::Num(check_finite(r, &ctx)?);
        }
        Ok(lhs)
    }

    fn parse_mul(&mut self) -> Result<Val, String> {
        let mut lhs = self.parse_unary()?;
        while matches!(self.peek(), Tok::Star | Tok::Slash | Tok::Percent) {
            let line = self.line();
            let op = self.bump();
            let rhs = self.parse_unary()?;
            let ctx = format!("line {line}: arithmetic");
            let a = lhs.as_num(&ctx)?;
            let b = rhs.as_num(&ctx)?;
            let r = match op {
                Tok::Star => a * b,
                Tok::Slash => a / b,
                _ => floored_rem(a, b).ok_or_else(|| format!("{ctx}: '%' by zero"))?,
            };
            lhs = Val::Num(check_finite(r, &ctx)?);
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<Val, String> {
        self.enter()?;
        let res = if matches!(self.peek(), Tok::Minus) {
            let line = self.line();
            self.bump();
            let v = self.parse_unary()?;
            Ok(Val::Num(-v.as_num(&format!("line {line}: unary '-'"))?))
        } else if matches!(self.peek(), Tok::Plus) {
            self.bump();
            self.parse_unary()
        } else {
            self.parse_power()
        };
        self.leave();
        res
    }

    /// `a ** b`, right-associative and tighter than unary minus: `-2 ** 2 == -4`, `2 ** 3 ** 2 == 512`.
    fn parse_power(&mut self) -> Result<Val, String> {
        let base = self.parse_postfix()?;
        if !matches!(self.peek(), Tok::Pow) {
            return Ok(base);
        }
        let line = self.line();
        self.bump();
        let exp = self.parse_unary()?;
        let ctx = format!("line {line}: '**'");
        let r = base.as_num(&ctx)?.powf(exp.as_num(&ctx)?);
        Ok(Val::Num(check_finite(r, &ctx)?))
    }

    /// `atom[i][j]...`: whole-number indexing into lists/tuples (and strings); negative counts from the end.
    fn parse_postfix(&mut self) -> Result<Val, String> {
        let mut v = self.parse_atom()?;
        while matches!(self.peek(), Tok::Index) {
            let line = self.line();
            self.bump();
            let ctx = format!("line {line}: index");
            let first = if matches!(self.peek(), Tok::Colon) { None } else { Some(self.parse_pipe()?) };
            if matches!(self.peek(), Tok::Colon) {
                v = self.parse_slice(v, first, &ctx)?;
                continue;
            }
            let Some(first) = first else { return Err(format!("{ctx}: empty index")) };
            let i = first.as_num(&ctx)?;
            self.expect(&Tok::RBracket)?;
            let i = whole_int(i, &ctx).map_err(|_| format!("{ctx}: index must be a whole number (got {i})"))?;
            let len = match &v {
                Val::List(items) => items.len(),
                Val::Str(s) => s.chars().count(),
                _ => return Err(format!("{ctx}: only lists, tuples and strings can be indexed")),
            } as i64;
            let k = if i < 0 { i + len } else { i };
            if k < 0 || k >= len {
                return Err(format!("{ctx}: index {i} out of range (length {len})"));
            }
            v = match v {
                Val::List(mut items) => items.swap_remove(k as usize),
                Val::Str(s) => Val::Str(s.chars().nth(k as usize).map(String::from).unwrap_or_default()),
                _ => unreachable!(),
            };
        }
        Ok(v)
    }

    /// `xs[a:b]`, `xs[a:b:step]`, `xs[::-1]`: Python slicing of lists and strings. The cursor is on the first `:`.
    fn parse_slice(&mut self, v: Val, start: Option<Val>, ctx: &str) -> Result<Val, String> {
        let mut parts = vec![start];
        while matches!(self.peek(), Tok::Colon) && parts.len() < 3 {
            self.bump();
            parts.push(if matches!(self.peek(), Tok::Colon | Tok::RBracket) { None } else { Some(self.parse_pipe()?) });
        }
        self.expect(&Tok::RBracket)?;
        let num = |x: &Option<Val>| -> Result<Option<i64>, String> {
            match x {
                None => Ok(None),
                Some(v) => whole_int(v.as_num(ctx)?, ctx).map(Some).map_err(|_| format!("{ctx}: slice bounds must be whole numbers")),
            }
        };
        let (a, b) = (num(&parts[0])?, num(&parts[1])?);
        let step = num(parts.get(2).unwrap_or(&None))?.unwrap_or(1);
        if step == 0 {
            return Err(format!("{ctx}: slice step must not be 0"));
        }
        let items: Vec<Val> = match &v {
            Val::List(xs) => xs.clone(),
            Val::Str(s) => s.chars().map(|c| Val::Str(c.to_string())).collect(),
            _ => return Err(format!("{ctx}: only lists, tuples and strings can be sliced")),
        };
        let len = items.len() as i64;
        let clamp_idx = |i: i64, lo: i64, hi: i64| -> i64 { (if i < 0 { i + len } else { i }).clamp(lo, hi) };
        let mut out = Vec::new();
        if step > 0 {
            let (mut i, end) = (a.map_or(0, |x| clamp_idx(x, 0, len)), b.map_or(len, |x| clamp_idx(x, 0, len)));
            while i < end {
                out.push(items[i as usize].clone());
                i += step;
            }
        } else {
            let (mut i, end) = (a.map_or(len - 1, |x| clamp_idx(x, -1, len - 1)), b.map_or(-1, |x| clamp_idx(x, -1, len - 1)));
            while i > end {
                out.push(items[i as usize].clone());
                i += step;
            }
        }
        Ok(match v {
            Val::Str(_) => Val::Str(out.into_iter().filter_map(|c| if let Val::Str(s) = c { Some(s) } else { None }).collect()),
            _ => Val::List(out),
        })
    }

    fn parse_atom(&mut self) -> Result<Val, String> {
        let line = self.line();
        match self.bump() {
            Tok::Num(n) => Ok(Val::Num(n)),
            Tok::Str(s) => Ok(Val::Str(s)),
            Tok::LParen => {
                if matches!(self.peek(), Tok::RParen) {
                    self.bump();
                    return Ok(Val::List(Vec::new()));
                }
                let first = self.parse_pipe()?;
                if matches!(self.peek(), Tok::Comma) {
                    let mut items = vec![first];
                    while matches!(self.peek(), Tok::Comma) {
                        self.bump();
                        if matches!(self.peek(), Tok::RParen) {
                            break;
                        }
                        items.push(self.parse_pipe()?);
                    }
                    self.expect(&Tok::RParen)?;
                    Ok(Val::List(items))
                } else {
                    self.expect(&Tok::RParen)?;
                    Ok(first)
                }
            }
            Tok::LBracket => {
                if let Some(for_pos) = self.find_list_comp_for() {
                    return self.parse_list_comp(self.pos, for_pos, line);
                }
                let mut items = Vec::new();
                while !matches!(self.peek(), Tok::RBracket | Tok::Eof) {
                    items.push(self.parse_pipe()?);
                    if matches!(self.peek(), Tok::Comma) {
                        self.bump();
                    } else {
                        break;
                    }
                }
                self.expect(&Tok::RBracket)?;
                Ok(Val::List(items))
            }
            Tok::Ident(id) => {
                if matches!(self.peek(), Tok::LParen) {
                    let is_bool = is_boolean_op(&id);
                    if is_bool {
                        self.bool_read_depth += 1;
                    }
                    let args_res = self.parse_call_args_named();
                    if is_bool {
                        self.bool_read_depth = self.bool_read_depth.saturating_sub(1);
                    }
                    let (pos_args, kw_args, arg_names) = args_res?;
                    if is_inplace_refinement_op(&id) {
                        if let Some(Some(src_name)) = arg_names.pos.first() {
                            if self.scene.get_part(src_name).is_ok() {
                                self.refined_reads.push(src_name.clone());
                            }
                        }
                    }
                    return self.eval_call(&id, pos_args, kw_args, &arg_names, line);
                }
                match id.as_str() {
                    "true" | "True" => Ok(Val::Bool(true)),
                    "false" | "False" => Ok(Val::Bool(false)),
                    "pi" | "PI" => Ok(Val::Num(PI)),
                    _ => {
                        if let Some(v) = self.vars.get(&id) {
                            if self.bool_read_depth > 0 && self.scene.get_part(&id).is_ok() {
                                self.consumed_reads.push(id.clone());
                            }
                            if let Val::Mesh(m) = v {
                                if m.faces.iter().any(|f| f.tags.iter().any(|t| t == "bulge")) && !self.bulged_reads.iter().any(|(n, _)| *n == id) {
                                    self.bulged_reads.push((id.clone(), m.aabb()));
                                }
                            }
                            Ok(v.clone())
                        } else if let Ok(m) = self.scene.get_part(&id) {
                            if self.bool_read_depth > 0 {
                                self.consumed_reads.push(id.clone());
                            }
                            Ok(Val::Mesh(Arc::clone(m)))
                        } else if is_bare_selector_kw(id.as_str()) {
                            Ok(Val::Str(id))
                        } else {
                            let mut candidates: Vec<String> = self.vars.keys().cloned().collect();
                            for p in self.scene.part_names() {
                                if !self.vars.contains_key(&p) {
                                    candidates.push(p);
                                }
                            }
                            let lower = id.to_lowercase();
                            let best = candidates
                                .iter()
                                .map(|k| (edit_distance(&lower, &k.to_lowercase()), k.as_str()))
                                .min();
                            let hint = match best {
                                Some((d, k)) if d <= 2.max(id.len() / 3) => format!(" (did you mean '{k}'?)"),
                                _ => String::new(),
                            };
                            Err(format!("line {line}: unknown identifier '{id}'{hint}"))
                        }
                    }
                }
            }
            other => Err(format!("line {line}: unexpected {}", other.describe())),
        }
    }

    /// Look ahead from just after `[` for a top-level `for` keyword before any depth-0 `,` or `]`.
    fn find_list_comp_for(&self) -> Option<usize> {
        let mut k = self.pos;
        let mut p_depth = 0usize;
        let mut b_depth = 0usize;
        while k < self.toks.len() {
            match &self.toks[k].0 {
                Tok::Eof => return None,
                Tok::LParen => p_depth += 1,
                Tok::RParen => p_depth = p_depth.saturating_sub(1),
                Tok::LBracket | Tok::Index => b_depth += 1,
                Tok::RBracket => {
                    if b_depth == 0 && p_depth == 0 {
                        return None;
                    }
                    b_depth = b_depth.saturating_sub(1);
                }
                Tok::Comma if p_depth == 0 && b_depth == 0 => return None,
                Tok::Ident(s) if p_depth == 0 && b_depth == 0 && s == "for" => return Some(k),
                _ => {}
            }
            k += 1;
        }
        None
    }

    /// `[body for v in SRC (for w in SRC2)* (if COND)*]`. Clauses run left to right like Python:
    /// later clauses are re-evaluated for every binding of earlier ones, so `range(x)` may use `x`.
    /// `SRC` is `range(...)` or any expression giving a list; `v` may be `(a, b, ...)` to unpack.
    fn parse_list_comp(&mut self, body_start: usize, for_pos: usize, line: usize) -> Result<Val, String> {
        let ctx = format!("line {line}: list comprehension");
        if body_start == for_pos {
            return Err(format!("{ctx}: missing expression before 'for'"));
        }
        let (clauses, close_pos) = self.scan_comp_clauses(for_pos, &ctx)?;
        let mut bound: Vec<String> = Vec::new();
        for c in &clauses {
            if let CompClause::For { vars, .. } = c {
                for v in vars {
                    if !bound.contains(v) {
                        bound.push(v.clone());
                    }
                }
            }
        }
        let saved: Vec<(String, Option<Val>)> = bound.iter().map(|v| (v.clone(), self.vars.get(v).cloned())).collect();
        let mut out = Vec::new();
        self.comp_scopes.push(saved.clone());
        let res = self.run_comp_clause(&clauses, 0, body_start, for_pos, &ctx, &mut out);
        self.comp_scopes.pop();
        for (name, prev) in saved {
            match prev {
                Some(v) => {
                    self.vars.insert(name, v);
                }
                None => {
                    self.vars.remove(&name);
                }
            }
        }
        res?;
        self.pos = close_pos + 1;
        Ok(Val::List(out))
    }

    /// Split `for ... ]` into clauses by a depth-aware scan, without evaluating anything, so a clause
    /// that never runs (outer count 0) is still checked and the closing `]` is always found.
    fn scan_comp_clauses(&self, for_pos: usize, ctx: &str) -> Result<(Vec<CompClause>, usize), String> {
        // Depth-0 keyword positions ('for' / 'if') and the closing ']'.
        let mut marks: Vec<usize> = vec![for_pos];
        let mut k = for_pos + 1;
        let mut depth = 0usize;
        let close = loop {
            match self.toks.get(k).map(|t| &t.0) {
                None | Some(Tok::Eof) => return Err(format!("{ctx}: missing ']'")),
                Some(Tok::LParen | Tok::LBracket | Tok::Index) => depth += 1,
                Some(Tok::RParen) => depth = depth.saturating_sub(1),
                Some(Tok::RBracket) => {
                    if depth == 0 {
                        break k;
                    }
                    depth -= 1;
                }
                Some(Tok::Ident(s)) if depth == 0 && (s == "for" || s == "if") => marks.push(k),
                // `x if c else y` inside a clause: that `if` is not a filter
                Some(Tok::Ident(s)) if depth == 0 && s == "else" => {
                    if marks.len() > 1 && matches!(&self.toks[*marks.last().unwrap_or(&0)].0, Tok::Ident(m) if m == "if") {
                        marks.pop();
                    }
                }
                _ => {}
            }
            k += 1;
        };
        if marks.len() > MAX_COMP_CLAUSES {
            return Err(format!("{ctx}: more than {MAX_COMP_CLAUSES} 'for'/'if' clauses"));
        }
        let mut clauses = Vec::with_capacity(marks.len());
        for (n, &m) in marks.iter().enumerate() {
            let end = marks.get(n + 1).copied().unwrap_or(close);
            if matches!(&self.toks[m].0, Tok::Ident(s) if s == "if") {
                if m + 1 == end {
                    return Err(format!("{ctx}: missing condition after 'if'"));
                }
                clauses.push(CompClause::If { start: m + 1, end });
                continue;
            }
            // for <var | (a, b, ...)> in <src>
            let mut p = m + 1;
            let mut vars = Vec::new();
            let name_at = |p: usize| -> Result<String, String> {
                match &self.toks[p].0 {
                    Tok::Ident(s) if !matches!(s.as_str(), "for" | "in" | "def" | "if") && !is_reserved_constant(s) => Ok(s.clone()),
                    // `for (k, (x, y)) in enumerate(pts)`: one level of unpacking only
                    Tok::LParen if p > m + 1 => Err(format!(
                        "{ctx}: nested unpacking is not supported: write `for (k, q) in enumerate(pts)` and read `q[0]`, `q[1]`"
                    )),
                    other => Err(format!("{ctx}: expected loop variable name after 'for', got {}", other.describe())),
                }
            };
            if matches!(self.toks[p].0, Tok::LParen) {
                p += 1;
                loop {
                    vars.push(name_at(p)?);
                    p += 1;
                    match &self.toks[p].0 {
                        Tok::Comma => p += 1,
                        Tok::RParen => {
                            p += 1;
                            break;
                        }
                        other => return Err(format!("{ctx}: expected ',' or ')' in loop variables, got {}", other.describe())),
                    }
                }
            } else {
                vars.push(name_at(p)?);
                p += 1;
                // `for a, z in pairs`, as in Python: the same as `for (a, z) in pairs`
                while matches!(self.toks[p].0, Tok::Comma) {
                    vars.push(name_at(p + 1)?);
                    p += 2;
                }
            }
            match &self.toks[p].0 {
                Tok::Ident(s) if s == "in" => {}
                other => return Err(format!("{ctx}: expected 'in' after loop variable, got {}", other.describe())),
            }
            p += 1;
            if p >= end {
                return Err(format!("{ctx}: missing list or range(...) after 'in'"));
            }
            let unpack = vars.len() > 1 || matches!(self.toks[m + 1].0, Tok::LParen);
            clauses.push(CompClause::For { vars, unpack, start: p, end });
        }
        Ok((clauses, close))
    }

    fn run_comp_clause(
        &mut self,
        clauses: &[CompClause],
        idx: usize,
        body_start: usize,
        body_end: usize,
        ctx: &str,
        out: &mut Vec<Val>,
    ) -> Result<(), String> {
        let Some(clause) = clauses.get(idx) else {
            self.pos = body_start;
            let item = self.parse_pipe()?;
            if self.pos != body_end {
                return Err(format!(
                    "line {}: unexpected {} before 'for' in list comprehension",
                    self.line(),
                    self.peek().describe()
                ));
            }
            out.push(item);
            return Ok(());
        };
        match clause {
            CompClause::If { start, end } => {
                self.pos = *start;
                let cond = self.parse_pipe()?;
                if self.pos != *end {
                    return Err(format!("{ctx}: unexpected {} in 'if' condition", self.peek().describe()));
                }
                if cond.as_bool(&format!("{ctx}: 'if' condition"))? {
                    self.run_comp_clause(clauses, idx + 1, body_start, body_end, ctx, out)?;
                }
                Ok(())
            }
            CompClause::For { vars, unpack, start, end } => {
                let items = self.eval_comp_source(*start, *end, ctx)?;
                if items.len() > MAX_COMP_ITERS {
                    return Err(format!("{ctx}: range count ({}) exceeds limit ({MAX_COMP_ITERS})", items.len()));
                }
                for item in items {
                    self.comp_steps += 1;
                    if self.comp_steps > MAX_TOTAL_COMP_STEPS {
                        return Err(format!(
                            "{ctx}: total list comprehension iterations exceed limit ({MAX_TOTAL_COMP_STEPS})"
                        ));
                    }
                    if *unpack {
                        match item {
                            Val::List(parts) if parts.len() == vars.len() => {
                                for (v, part) in vars.iter().zip(parts) {
                                    self.vars.insert(v.clone(), part);
                                }
                            }
                            _ => {
                                return Err(format!(
                                    "{ctx}: cannot unpack item into ({}): expected a {}-tuple",
                                    vars.join(", "),
                                    vars.len()
                                ))
                            }
                        }
                    } else {
                        self.vars.insert(vars[0].clone(), item);
                    }
                    self.run_comp_clause(clauses, idx + 1, body_start, body_end, ctx, out)?;
                }
                Ok(())
            }
        }
    }

    /// Evaluate a `for` source: `range(...)` (1/2/3 whole-number args) or any list-valued expression.
    fn eval_comp_source(&mut self, start: usize, end: usize, ctx: &str) -> Result<Vec<Val>, String> {
        self.pos = start;
        let is_range = matches!(&self.toks[start].0, Tok::Ident(s) if s == "range")
            && matches!(self.toks.get(start + 1).map(|t| &t.0), Some(Tok::LParen))
            && !self.macros.contains_key("range");
        let items = if is_range {
            self.bump();
            let (r_pos, r_kw) = self.parse_call_args()?;
            if !r_kw.is_empty() {
                return Err(format!("{ctx}: range() accepts positional arguments only"));
            }
            let (start_i, stop, step) = match r_pos.len() {
                1 => (0i64, whole_int(r_pos[0].as_num(ctx)?, ctx)?, 1i64),
                2 => (whole_int(r_pos[0].as_num(ctx)?, ctx)?, whole_int(r_pos[1].as_num(ctx)?, ctx)?, 1i64),
                3 => (
                    whole_int(r_pos[0].as_num(ctx)?, ctx)?,
                    whole_int(r_pos[1].as_num(ctx)?, ctx)?,
                    whole_int(r_pos[2].as_num(ctx)?, ctx)?,
                ),
                n => return Err(format!("{ctx}: range() takes 1 to 3 arguments, got {n}")),
            };
            if step == 0 {
                return Err(format!("{ctx}: range() step must not be 0"));
            }
            let count: i64 = if step > 0 {
                if stop <= start_i { 0 } else { (stop - start_i + step - 1) / step }
            } else if stop >= start_i {
                0
            } else {
                (start_i - stop + (-step) - 1) / (-step)
            };
            if count as usize > MAX_COMP_ITERS {
                return Err(format!("{ctx}: range count ({count}) exceeds limit ({MAX_COMP_ITERS})"));
            }
            (0..count).map(|i| Val::Num((start_i + i * step) as f64)).collect()
        } else {
            match self.parse_pipe()? {
                Val::List(items) => items,
                _ => return Err(format!("{ctx}: expected range(...) or a list after 'in'")),
            }
        };
        if self.pos != end {
            return Err(format!("{ctx}: unexpected {} after loop source", self.peek().describe()));
        }
        Ok(items)
    }

    fn eval_macro_call(
        &mut self,
        name: &str,
        mdef: MacroDef,
        pos: Vec<Val>,
        kw: HashMap<String, Val>,
        line: usize,
    ) -> Result<Val, String> {
        let ctx = format!("line {line}: {name}()");
        if self.macro_depth >= MAX_MACRO_DEPTH {
            return Err(format!("{ctx}: macro call depth exceeds limit ({MAX_MACRO_DEPTH})"));
        }
        self.macro_calls += 1;
        if self.macro_calls > MAX_MACRO_CALLS {
            return Err(format!("{ctx}: total macro calls exceed limit ({MAX_MACRO_CALLS})"));
        }
        if pos.len() > mdef.params.len() {
            return Err(format!(
                "{ctx}: takes at most {} positional argument(s), got {}",
                mdef.params.len(),
                pos.len()
            ));
        }
        let param_names: Vec<&str> = mdef.params.iter().map(|p| p.name.as_str()).collect();
        check_allowed_kwargs(&kw, &param_names, &ctx)?;
        for (i, p) in mdef.params.iter().enumerate() {
            if i < pos.len() && kw.contains_key(&p.name) {
                return Err(format!(
                    "{ctx}: parameter '{}' passed both positionally and by keyword",
                    p.name
                ));
            }
        }

        let saved_pos = self.pos;
        // Lexical scope for loops: inside the body, a variable bound by a comprehension of the
        // caller has the value it had before that loop (or is unbound), not the loop's value.
        let outer_scopes = std::mem::take(&mut self.comp_scopes);
        let mut hidden: Vec<(String, Option<Val>)> = Vec::new();
        for scope in &outer_scopes {
            for (name, before) in scope {
                if hidden.iter().any(|(n, _)| n == name) {
                    continue;
                }
                hidden.push((name.clone(), self.vars.get(name).cloned()));
                match before {
                    Some(v) => {
                        self.vars.insert(name.clone(), v.clone());
                    }
                    None => {
                        self.vars.remove(name);
                    }
                }
            }
        }
        self.macro_depth += 1;
        let mut shadowed: Vec<(String, Option<Val>)> = Vec::with_capacity(mdef.params.len());

        let result: Result<Val, String> = (|| {
            for (i, param) in mdef.params.iter().enumerate() {
                let val = if i < pos.len() {
                    pos[i].clone()
                } else if let Some(v) = kw.get(&param.name) {
                    v.clone()
                } else if let Some((d_start, d_end)) = param.default_range {
                    self.pos = d_start;
                    let v = self.parse_pipe()?;
                    if self.pos != d_end {
                        return Err(format!(
                            "line {}: unexpected {} in default value for parameter '{}'",
                            self.line(),
                            self.peek().describe(),
                            param.name
                        ));
                    }
                    v
                } else {
                    return Err(format!("{ctx}: missing required argument '{}'", param.name));
                };
                let old = self.vars.insert(param.name.clone(), val);
                shadowed.push((param.name.clone(), old));
            }
            for (lname, a, b) in &mdef.locals {
                self.pos = *a;
                let v = self.parse_pipe()?;
                if self.pos != *b {
                    return Err(format!(
                        "line {}: unexpected {} in '{lname} = ...' of macro '{name}'",
                        self.line(),
                        self.peek().describe()
                    ));
                }
                let old = self.vars.insert(lname.clone(), v);
                shadowed.push((lname.clone(), old));
            }
            self.pos = mdef.body_start;
            let val = self.parse_pipe()?;
            if self.pos != mdef.body_end {
                return Err(format!(
                    "line {}: unexpected {} in body of macro '{name}'",
                    self.line(),
                    self.peek().describe()
                ));
            }
            Ok(val)
        })();

        for (pname, old) in shadowed.into_iter().rev() {
            match old {
                Some(v) => {
                    self.vars.insert(pname, v);
                }
                None => {
                    self.vars.remove(&pname);
                }
            }
        }
        self.pos = saved_pos;
        self.macro_depth = self.macro_depth.saturating_sub(1);
        for (name, cur) in hidden {
            match cur {
                Some(v) => {
                    self.vars.insert(name, v);
                }
                None => {
                    self.vars.remove(&name);
                }
            }
        }
        self.comp_scopes = outer_scopes;
        result
    }

    fn parse_call_args(&mut self) -> Result<(Vec<Val>, HashMap<String, Val>), String> {
        let (pos, kw, _) = self.parse_call_args_named()?;
        Ok((pos, kw))
    }

    /// A bare `x`, `y` or `z` that is the whole argument (next token `,` or `)`): the axis letter.
    fn bare_axis_letter(&mut self) -> Option<Val> {
        let Tok::Ident(id) = self.peek().clone() else { return None };
        if !matches!(id.as_str(), "x" | "y" | "z") || !matches!(self.toks.get(self.pos + 1).map(|t| &t.0), Some(Tok::Comma | Tok::RParen)) {
            return None;
        }
        self.bump();
        Some(Val::Str(id))
    }

    fn parse_call_args_named(&mut self) -> Result<ParsedCallArgs, String> {
        // `axis=y` (and mirror(y), align(y, ...)) mean the letter even when a variable or part is
        // named y: a loop over (x, y) used to turn the axis into a number.
        let callee = match self.pos.checked_sub(1).and_then(|i| self.toks.get(i)) {
            Some((Tok::Ident(n), _)) => n.clone(),
            _ => String::new(),
        };
        let axis_first = matches!(callee.as_str(), "mirror" | "align");
        self.expect(&Tok::LParen)?;
        let mut pos_args = Vec::new();
        let mut kw_args = HashMap::new();
        let mut names = ArgNames::default();
        let mut tuple_kw = HashSet::new();
        while !matches!(self.peek(), Tok::RParen | Tok::Eof) {
            if let Tok::Ident(k) = self.peek().clone() {
                if self.pos + 1 < self.toks.len() && matches!(self.toks[self.pos + 1].0, Tok::Eq) {
                    if kw_args.contains_key(&k) {
                        return Err(format!(
                            "line {}: duplicate keyword argument '{k}'",
                            self.line()
                        ));
                    }
                    self.bump();
                    self.bump();
                    let arg_start = self.pos;
                    let letter = if k == "axis" { self.bare_axis_letter() } else { None };
                    let v = match letter {
                        Some(v) => v,
                        None => self.parse_pipe()?,
                    };
                    if self.pos == arg_start + 1 {
                        if let Tok::Ident(ref id) = self.toks[arg_start].0 {
                            names.kw.insert(k.clone(), id.clone());
                        }
                    }
                    let literal_tuple = matches!(self.toks.get(arg_start), Some((Tok::LParen, _)))
                        && matches!(self.toks.get(self.pos.wrapping_sub(1)), Some((Tok::RParen, _)))
                        && matches!(&v, Val::List(c) if (3..=4).contains(&c.len()) && c.iter().all(|x| matches!(x, Val::Num(_))));
                    if literal_tuple {
                        tuple_kw.insert(k.clone());
                    }
                    kw_args.insert(k, v);
                } else {
                    let arg_start = self.pos;
                    let letter = if axis_first && pos_args.is_empty() { self.bare_axis_letter() } else { None };
                    let v = match letter {
                        Some(v) => v,
                        None => self.parse_pipe()?,
                    };
                    let arg_name = if self.pos == arg_start + 1 {
                        if let Tok::Ident(ref id) = self.toks[arg_start].0 {
                            Some(id.clone())
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    pos_args.push(v);
                    names.pos.push(arg_name);
                }
            } else {
                let arg_start = self.pos;
                let v = self.parse_pipe()?;
                let arg_name = if self.pos == arg_start + 1 {
                    if let Tok::Ident(ref id) = self.toks[arg_start].0 {
                        Some(id.clone())
                    } else {
                        None
                    }
                } else {
                    None
                };
                pos_args.push(v);
                names.pos.push(arg_name);
            }
            if matches!(self.peek(), Tok::Comma) {
                self.bump();
            } else {
                break;
            }
        }
        self.expect(&Tok::RParen)?;
        self.tuple_kw = tuple_kw;
        Ok((pos_args, kw_args, names))
    }

    fn eval_call(
        &mut self,
        name: &str,
        pos: Vec<Val>,
        kw: HashMap<String, Val>,
        arg_names: &ArgNames,
        line: usize,
    ) -> Result<Val, String> {
        self.eval_call_inner(name, pos, kw, arg_names, line)
            .map_err(|err| attach_topic_usage_hint(name, err))
    }

    fn eval_call_inner(
        &mut self,
        name: &str,
        pos: Vec<Val>,
        kw: HashMap<String, Val>,
        arg_names: &ArgNames,
        line: usize,
    ) -> Result<Val, String> {
        if let Some(mdef) = self.macros.get(name).cloned() {
            return self.eval_macro_call(name, mdef, pos, kw, line);
        }
        let ctx = format!("line {line}: {name}()");
        if let Some(allowed) = allowed_call_kwargs(name) {
            check_allowed_kwargs(&kw, allowed, &ctx)?;
        }
        check_positional_count(pos.len(), max_call_positional(name), allowed_call_kwargs(name), &ctx)?;
        let get_num_any = |idx: usize, keys: &[&str], def: Option<f64>| -> Result<f64, String> {
            for &k in keys {
                if let Some(v) = kw.get(k) {
                    return v.as_num(&ctx);
                }
            }
            if idx < pos.len() {
                pos[idx].as_num(&ctx)
            } else if let Some(d) = def {
                Ok(d)
            } else {
                Err(format!("{ctx}: missing argument '{}' (pos {idx})", keys[0]))
            }
        };
        let get_num = |idx: usize, key: &str, def: Option<f64>| -> Result<f64, String> {
            get_num_any(idx, &[key], def)
        };

        // Math helpers & spatial inspection queries
        match name {
            "sqrt" => return Ok(Val::Num(check_finite(get_num(0, "x", None)?.sqrt(), "sqrt")?)),
            "sin" => return Ok(Val::Num(check_finite(get_num(0, "x", None)?.sin(), "sin")?)),
            "cos" => return Ok(Val::Num(check_finite(get_num(0, "x", None)?.cos(), "cos")?)),
            "tan" => return Ok(Val::Num(check_finite(get_num(0, "x", None)?.tan(), "tan")?)),
            "asin" => return Ok(Val::Num(check_finite(get_num(0, "x", None)?.asin(), "asin")?)),
            "acos" => return Ok(Val::Num(check_finite(get_num(0, "x", None)?.acos(), "acos")?)),
            "atan" => return Ok(Val::Num(check_finite(get_num(0, "x", None)?.atan(), "atan")?)),
            "atan2" => {
                let y = get_num(0, "y", None)?;
                let x = get_num(1, "x", None)?;
                return Ok(Val::Num(check_finite(y.atan2(x), "atan2")?));
            }
            "abs" => return Ok(Val::Num(get_num(0, "x", None)?.abs())),
            // `min(xs)` / `max(xs)` over one list (several numbers: the upstream form below)
            "min" | "max" if kw.is_empty() && matches!(pos.as_slice(), [Val::List(_)]) => {
                let Some(Val::List(items)) = pos.first() else { unreachable!() };
                let mut best: Option<f64> = None;
                for v in items {
                    let x = v.as_num(&ctx)?;
                    best = Some(match best {
                        None => x,
                        Some(b) if name == "min" => b.min(x),
                        Some(b) => b.max(x),
                    });
                }
                return best.map(Val::Num).ok_or(format!("{ctx}: empty list"));
            }
            "range" if kw.is_empty() && (1..=3).contains(&pos.len()) => {
                let n: Vec<i64> = pos.iter().map(|v| whole_int(v.as_num(&ctx)?, &ctx)).collect::<Result<_, _>>()?;
                let (a, b, s) = match n.as_slice() {
                    [b] => (0, *b, 1),
                    [a, b] => (*a, *b, 1),
                    [a, b, s] => (*a, *b, *s),
                    _ => unreachable!(),
                };
                if s == 0 {
                    return Err(format!("{ctx}: step must not be 0"));
                }
                let count = if s > 0 { (b - a + s - 1).max(0) / s } else { (a - b - s - 1).max(0) / -s };
                if count as usize > MAX_COMP_ITERS {
                    return Err(format!("{ctx}: range count ({count}) exceeds limit ({MAX_COMP_ITERS})"));
                }
                return Ok(Val::List((0..count).map(|i| Val::Num((a + i * s) as f64)).collect()));
            }
            "linspace" if kw.is_empty() && pos.len() == 3 => {
                let (a, b) = (pos[0].as_num(&ctx)?, pos[1].as_num(&ctx)?);
                let n = whole_count(pos[2].as_num(&ctx)?, &ctx)?;
                if n > MAX_COMP_ITERS {
                    return Err(format!("{ctx}: count {n} exceeds limit ({MAX_COMP_ITERS})"));
                }
                return Ok(Val::List(
                    (0..n).map(|i| Val::Num(if n == 1 { a } else { a + (b - a) * i as f64 / (n - 1) as f64 })).collect(),
                ));
            }
            "enumerate" if kw.is_empty() && pos.len() == 1 => {
                let Val::List(xs) = &pos[0] else { return Err(format!("{ctx}: expected a list")) };
                return Ok(Val::List(xs.iter().enumerate().map(|(i, x)| Val::List(vec![Val::Num(i as f64), x.clone()])).collect()));
            }
            "zip" if kw.is_empty() && !pos.is_empty() => {
                let mut lists = Vec::new();
                for v in &pos {
                    let Val::List(xs) = v else { return Err(format!("{ctx}: every argument must be a list")) };
                    lists.push(xs);
                }
                let n = lists.iter().map(|l| l.len()).min().unwrap_or(0);
                return Ok(Val::List((0..n).map(|i| Val::List(lists.iter().map(|l| l[i].clone()).collect())).collect()));
            }
            "sum" if kw.is_empty() && pos.len() == 1 => {
                let Val::List(xs) = &pos[0] else { return Err(format!("{ctx}: expected a list")) };
                let mut s = 0.0;
                for x in xs {
                    s += x.as_num(&ctx)?;
                }
                return Ok(Val::Num(check_finite(s, &ctx)?));
            }
            "rev" | "reversed" if kw.is_empty() && pos.len() == 1 => {
                return match &pos[0] {
                    Val::List(xs) => Ok(Val::List(xs.iter().rev().cloned().collect())),
                    Val::Str(s) => Ok(Val::Str(s.chars().rev().collect())),
                    _ => Err(format!("{ctx}: expected a list or string")),
                };
            }
            "smoothstep" if kw.is_empty() && pos.len() == 3 => {
                // as in shaders and .ftex: 0 below e0, 1 above e1, a smooth ramp between
                let (e0, e1, x) = (pos[0].as_num(&ctx)?, pos[1].as_num(&ctx)?, pos[2].as_num(&ctx)?);
                if e0 == e1 {
                    return Ok(Val::Num(if x < e0 { 0.0 } else { 1.0 }));
                }
                let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
                return finite_result(t * t * (3.0 - 2.0 * t), &ctx);
            }
            "lerp" if kw.is_empty() && pos.len() == 3 => {
                let tt = pos[2].as_num(&ctx)?;
                return match (&pos[0], &pos[1]) {
                    (Val::Num(a), Val::Num(b)) => Ok(Val::Num(a + (b - a) * tt)),
                    (Val::List(a), Val::List(b)) if a.len() == b.len() => {
                        let mut out = Vec::with_capacity(a.len());
                        for (p, q) in a.iter().zip(b) {
                            let (p, q) = (p.as_num(&ctx)?, q.as_num(&ctx)?);
                            out.push(Val::Num(p + (q - p) * tt));
                        }
                        Ok(Val::List(out))
                    }
                    _ => Err(format!("{ctx}: expected two numbers or two points of the same size")),
                };
            }
            "sign" if kw.is_empty() && pos.len() == 1 => {
                let x = pos[0].as_num(&ctx)?;
                return Ok(Val::Num(if x > 0.0 { 1.0 } else if x < 0.0 { -1.0 } else { 0.0 }));
            }
            "exp" | "log" | "hypot" if kw.is_empty() && !pos.is_empty() && pos.len() <= 2 => {
                let x = pos[0].as_num(&ctx)?;
                let y = pos.get(1).map(|v| v.as_num(&ctx)).transpose()?;
                let r = match (name, y) {
                    ("exp", None) => x.exp(),
                    ("log", None) => x.ln(),
                    ("log", Some(base)) => x.log(base),
                    ("hypot", Some(e)) => x.hypot(e),
                    _ => return Err(format!("{ctx}: wrong number of arguments")),
                };
                return Ok(Val::Num(check_finite(r, &ctx)?));
            }
            "len" if kw.is_empty() && pos.len() == 1 => {
                return match &pos[0] {
                    Val::List(xs) => Ok(Val::Num(xs.len() as f64)),
                    Val::Str(s) => Ok(Val::Num(s.chars().count() as f64)),
                    _ => Err(format!("{ctx}: expected a list or string")),
                };
            }
            "concat" if kw.is_empty() => {
                let mut out = Vec::new();
                for v in pos {
                    match v {
                        Val::List(xs) => out.extend(xs),
                        _ => return Err(format!("{ctx}: every argument must be a list")),
                    }
                }
                return Ok(Val::List(out));
            }
            "str" => {
                let v = kw.get("x").or_else(|| pos.first()).ok_or(format!("{ctx}: missing argument 'x'"))?;
                return Ok(Val::Str(match v {
                    Val::Str(s) => s.clone(),
                    Val::Num(n) if n.fract() == 0.0 && n.abs() < 1e15 => format!("{}", *n as i64),
                    Val::Num(n) => format!("{n}"),
                    _ => return Err(format!("{ctx}: expected number or string")),
                }));
            }
            "deg" => return Ok(Val::Num(check_finite(get_num(0, "x", None)?.to_degrees(), "deg")?)),
            "rad" => return Ok(Val::Num(get_num(0, "x", None)?.to_radians())),
            "floor" | "ceil" | "round" => {
                let x = get_num(0, "x", None)?;
                let r = match name {
                    "floor" => x.floor(),
                    "ceil" => x.ceil(),
                    _ => x.round(),
                };
                return finite_result(r, &ctx);
            }
            "min" | "max" => {
                if pos.len() < 2 {
                    return Err(format!("{ctx}: takes at least 2 positional arguments, got {}", pos.len()));
                }
                let mut acc = if name == "min" { f64::INFINITY } else { f64::NEG_INFINITY };
                for v in &pos {
                    let x = v.as_num(&ctx)?;
                    acc = if name == "min" { acc.min(x) } else { acc.max(x) };
                }
                return finite_result(acc, &ctx);
            }
            "clamp" => {
                let x = get_num(0, "x", None)?;
                let lo = get_num(1, "lo", None)?;
                let hi = get_num(2, "hi", None)?;
                if lo > hi {
                    return Err(format!("{ctx}: lo ({lo}) must not be greater than hi ({hi})"));
                }
                // max/min rather than f64::clamp, which panics on a NaN bound.
                return finite_result(x.max(lo).min(hi), &ctx);
            }
            "pow" => {
                let base = get_num(0, "base", None)?;
                let exp = get_num(1, "exp", None)?;
                return finite_result(base.powf(exp), &ctx);
            }
            "noise" => {
                let x = get_num(0, "x", None)?;
                let y = get_num(1, "y", Some(0.0))?;
                let z = get_num(2, "z", Some(0.0))?;
                let seed = get_num(3, "seed", Some(0.0))?;
                let oct = get_num(4, "oct", Some(1.0))?;
                let v = sculta_core::displace::fbm3(sculta_core::math::Vec3::new(x, y, z), oct.max(1.0) as u32, seed as u32);
                return Ok(Val::Num(check_finite(v, "noise")?));
            }
            "rand" => {
                let i = rand_arg(get_num(0, "i", None)?, "i", &ctx)?;
                let seed = rand_arg(get_num(1, "seed", Some(0.0))?, "seed", &ctx)?;
                return Ok(Val::Num(seeded_rand(i, seed)));
            }
            "bezier" => {
                let ctrl = kw.get("points").or_else(|| kw.get("pts")).or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing control points"))?.as_vec3_list(&ctx)?;
                let segs = whole_count(get_num_any(1, &["segs", "segments"], Some(24.0))?, &ctx)?;
                warn_if_clamped(self.scene, "bezier", "segs", segs, 4, 128);
                let pts = sculta_core::curves::eval_bezier_3d(&ctrl, segs).map_err(|e| format!("{ctx}: {e}"))?;
                return Ok(Val::List(pts.into_iter().map(|p| Val::List(vec![Val::Num(p.x), Val::Num(p.y), Val::Num(p.z)])).collect()));
            }
            "nurbs" | "bspline" => {
                let ctrl = kw.get("points").or_else(|| kw.get("pts")).or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing control points"))?.as_vec3_list(&ctx)?;
                let degree = whole_count(get_num_any(1, &["degree", "deg"], Some(3.0))?, &ctx)?;
                let segs = whole_count(get_num_any(2, &["segs", "segments"], Some(32.0))?, &ctx)?;
                warn_if_clamped(self.scene, "nurbs", "segs", segs, 4, 128);
                let weights: Option<Vec<f64>> = kw.get("weights").map(|v| match v {
                    Val::List(items) => items.iter().map(|it| it.as_num(&ctx)).collect::<Result<Vec<_>, _>>(),
                    _ => Err(format!("{ctx}: weights must be list of numbers")),
                }).transpose()?;
                let pts = sculta_core::curves::eval_nurbs_3d(&ctrl, weights.as_deref(), degree, segs)
                    .map_err(|e| format!("{ctx}: {e}"))?;
                return Ok(Val::List(pts.into_iter().map(|p| Val::List(vec![Val::Num(p.x), Val::Num(p.y), Val::Num(p.z)])).collect()));
            }
            "zat" => {
                // the top of a surface at (x, y): where to seat a button, a bead, a rivet on
                // a padded or displaced part (on() only knows the bounding box)
                let m = pos.first().or_else(|| kw.get("part")).ok_or(format!("{ctx}: missing part"))?.as_mesh(&ctx)?;
                let x = get_num(1, "x", None)?;
                let y = get_num(2, "y", None)?;
                return match sculta_core::spatial::top_z(&m, x, y) {
                    Some(z) => finite_result(z, &ctx),
                    None => Err(format!("{ctx}: no surface of the part above or below ({x}, {y})")),
                };
            }
            "clearance" => {
                let (ma, a_name) = if let Some(v) = pos.first() {
                    (v.as_mesh(&ctx)?, arg_names.pos.first().and_then(|o| o.as_deref()).unwrap_or("a"))
                } else if let Some(v) = kw.get("a") {
                    (v.as_mesh(&ctx)?, arg_names.kw.get("a").map(String::as_str).unwrap_or("a"))
                } else {
                    return Err(format!("{ctx}: missing part a"));
                };
                let (mb, b_name) = if let Some(v) = pos.get(1) {
                    (v.as_mesh(&ctx)?, arg_names.pos.get(1).and_then(|o| o.as_deref()).unwrap_or("b"))
                } else if let Some(v) = kw.get("b") {
                    (v.as_mesh(&ctx)?, arg_names.kw.get("b").map(String::as_str).unwrap_or("b"))
                } else {
                    return Err(format!("{ctx}: missing part b"));
                };
                let rep = sculta_core::spatial::clearance(&ma, &mb);
                self.scene.push_note(rep.summary(a_name, b_name));
                return Ok(Val::Num(rep.min_distance));
            }
            "section" => {
                let (m, part_name) = if let Some(v) = pos.first() {
                    (v.as_mesh(&ctx)?, arg_names.pos.first().and_then(|o| o.as_deref()).unwrap_or("part"))
                } else if let Some(v) = kw.get("part") {
                    (v.as_mesh(&ctx)?, arg_names.kw.get("part").map(String::as_str).unwrap_or("part"))
                } else if let Some(v) = kw.get("p") {
                    (v.as_mesh(&ctx)?, arg_names.kw.get("p").map(String::as_str).unwrap_or("part"))
                } else {
                    return Err(format!("{ctx}: missing part"));
                };
                let z = get_num(1, "z", Some(0.0))?;
                let rep = sculta_core::spatial::section_z(&m, z);
                self.scene.push_note(rep.summary(part_name));
                return Ok(Val::Num(rep.area));
            }
            "features" | "facts" => {
                let (val, part_name) = if let Some(v) = pos.first() {
                    (v, arg_names.pos.first().and_then(|o| o.as_deref()))
                } else if let Some(v) = kw.get("part") {
                    (v, arg_names.kw.get("part").map(String::as_str))
                } else if let Some(v) = kw.get("p") {
                    (v, arg_names.kw.get("p").map(String::as_str))
                } else {
                    return Err(format!("{ctx}: missing part"));
                };
                if let Some(name) = part_name {
                    if let Ok((_, rep)) = self.scene.features(Some(name)) {
                        let count = (rep.planes.len() + rep.cylinders.len()) as f64;
                        let summary = rep.summary(name, self.scene.unit);
                        self.scene.push_note(summary);
                        return Ok(Val::Num(count));
                    }
                }
                let m = val.as_mesh(&ctx)?;
                let rep = sculta_core::features::extract_features(&m);
                let count = (rep.planes.len() + rep.cylinders.len()) as f64;
                self.scene.push_note(rep.summary(part_name.unwrap_or("part"), self.scene.unit));
                return Ok(Val::Num(count));
            }
            "checkpoint" => {
                let tag = pos.first().or_else(|| kw.get("name")).or_else(|| kw.get("tag")).ok_or(format!("{ctx}: missing tag"))?.as_str(&ctx)?;
                self.scene.checkpoint(tag);
                return Ok(Val::Bool(true));
            }
            "rollback" => {
                let tag = pos.first().or_else(|| kw.get("name")).or_else(|| kw.get("tag")).ok_or(format!("{ctx}: missing tag"))?.as_str(&ctx)?;
                self.scene.rollback(tag).map_err(|e| format!("{ctx}: {e}"))?;
                self.vars.clear();
                for (k, &v) in self.scene.scalars() {
                    self.vars.insert(k.clone(), Val::Num(v));
                }
                return Ok(Val::Bool(true));
            }
            "units" | "unit" => {
                let name = pos.first().or_else(|| kw.get("unit")).or_else(|| kw.get("name")).ok_or(format!("{ctx}: missing unit name (m, cm, mm, um, in, ft)"))?.as_str(&ctx)?;
                self.scene.unit = sculta_core::Unit::parse(name).map_err(|e| format!("{ctx}: {e}"))?;
                return Ok(Val::Bool(true));
            }
            "undo" => {
                self.scene.undo().map_err(|e| format!("{ctx}: {e}"))?;
                self.vars.clear();
                for (k, &v) in self.scene.scalars() {
                    self.vars.insert(k.clone(), Val::Num(v));
                }
                return Ok(Val::Bool(true));
            }
            "del" | "remove" => {
                let target = pos
                    .first()
                    .or_else(|| kw.get("name"))
                    .or_else(|| kw.get("tag"))
                    .ok_or(format!("{ctx}: missing part name"))?
                    .as_str(&ctx)?;
                self.scene.remove_part(target).map_err(|e| format!("{ctx}: {e}"))?;
                self.vars.remove(target);
                return Ok(Val::Bool(true));
            }
            // Scene-wide glTF export defaults: `pivot("base")`, `smooth(50)`, `flat()` (no mesh argument).
            "pivot" | "smooth" | "flat" if !matches!(pos.first(), Some(Val::Mesh(_))) => {
                match name {
                    "pivot" => {
                        let v = pos
                            .first()
                            .or_else(|| kw.get("mode"))
                            .ok_or(format!("{ctx}: missing pivot mode (\"origin\", \"center\", \"base\")"))?;
                        if kw.contains_key("at") || matches!(v, Val::List(_)) {
                            return Err(format!("{ctx}: a point pivot applies to one part: `part | pivot((x, y, z))`"));
                        }
                        self.scene.export_settings.pivot =
                            sculta_core::Pivot::parse(v.as_str(&ctx)?).map_err(|e| format!("{ctx}: {e}"))?;
                    }
                    "smooth" => {
                        if kw.contains_key("weighted") || pos.len() > 1 {
                            return Err(format!("{ctx}: the scene default takes only an angle; use `part | smooth(angle, weighted)` per part"));
                        }
                        let angle = kw
                            .get("angle")
                            .or_else(|| pos.first())
                            .map(|v| v.as_num(&ctx))
                            .transpose()?
                            .unwrap_or(sculta_core::mesh::DEFAULT_SMOOTH_ANGLE_DEG);
                        self.scene.export_settings.smooth_deg = Some(angle.clamp(0.0, 180.0));
                    }
                    // Bare `flat()`: parts are flat-shaded unless they call `smooth()` themselves.
                    _ => self.scene.export_settings.smooth_deg = Some(0.0),
                }
                return Ok(Val::Bool(true));
            }
            // `group([m1, m2, ...])`: one mesh from a list, no base part needed (same as union([...])).
            "group" if kw.is_empty() && matches!(pos.as_slice(), [Val::List(xs)] if xs.first().is_some_and(|x| matches!(x, Val::Mesh(_)))) => {
                // Name the call the script wrote, and keep the path/parts usage of group() out of it.
                return self.eval_call("union", pos, kw, arg_names, line).map_err(|e| {
                    format!("{} (usage: group([m1, m2, ...]) unions its list, like union([...]))", e.replacen("union()", "group([...])", 1))
                });
            }
            "group" => {
                let path = pos
                    .first()
                    .or_else(|| kw.get("path"))
                    .or_else(|| kw.get("name"))
                    .ok_or(format!("{ctx}: missing group path (e.g. group(\"pavilion/drum\", [\"a\", \"b\"]))"))?
                    .as_str(&ctx)?
                    .to_string();
                if let Some(pv) = kw.get("pivot") {
                    let p = pv.as_vec3(&ctx)?;
                    self.scene.rig.group_mut(&path).pivot = Some(p);
                }
                let parts_val = kw.get("parts").or_else(|| kw.get("children")).or_else(|| pos.get(1));
                let Some(parts_val) = parts_val else {
                    if kw.contains_key("pivot") {
                        return Ok(Val::Num(0.0));
                    }
                    return Err(format!("{ctx}: missing parts list (e.g. [\"a\", \"b\"])"));
                };
                let mut count = 0usize;
                match parts_val {
                    Val::Str(s) => {
                        self.scene.set_part_group(s, &path).map_err(|e| format!("{ctx}: {e}"))?;
                        count += 1;
                    }
                    Val::List(items) => {
                        for it in items {
                            let pname = it.as_str(&ctx)?;
                            self.scene.set_part_group(pname, &path).map_err(|e| format!("{ctx}: {e}"))?;
                            count += 1;
                        }
                    }
                    _ => return Err(format!("{ctx}: parts must be a part name string or list of part name strings")),
                }
                return Ok(Val::Num(count as f64));
            }
            // `joint("wheel/rotor", "hinge", axis=(0,0,1), at=(x,y,z), limits=(lo,hi), spin=0.5)`:
            // articulation hints (glTF extras) on a group node; `at` is its pivot, `spin` a looping clip.
            "joint" => {
                let path = pos
                    .first()
                    .or_else(|| kw.get("group"))
                    .or_else(|| kw.get("path"))
                    .ok_or(format!("{ctx}: missing group path (e.g. joint(\"wheel/rotor\", \"hinge\", axis=(0,0,1)))"))?
                    .as_str(&ctx)?
                    .to_string();
                let kind = match kw.get("type").or_else(|| pos.get(1)) {
                    Some(v) => {
                        let s = v.as_str(&ctx)?;
                        Some(sculta_core::rig::JointKind::parse(s).ok_or(format!(
                            "{ctx}: unknown joint type '{s}' (fixed, hinge, slider, ball)"
                        ))?)
                    }
                    None => None,
                };
                let axis = kw.get("axis").map(|v| v.as_vec3(&ctx)).transpose()?;
                if axis.is_some_and(|a| a.len() < 1e-9) {
                    return Err(format!("{ctx}: axis must be non-zero"));
                }
                let at = kw.get("at").or_else(|| kw.get("pivot")).map(|v| v.as_vec3(&ctx)).transpose()?;
                let limits = match kw.get("limits") {
                    Some(Val::List(xs)) if xs.len() == 2 => {
                        let (a, b) = (xs[0].as_num(&ctx)?, xs[1].as_num(&ctx)?);
                        if a > b {
                            return Err(format!("{ctx}: limits must be (low, high)"));
                        }
                        Some([a, b])
                    }
                    Some(_) => return Err(format!("{ctx}: limits must be (low, high)")),
                    None => None,
                };
                let spin = kw.get("spin").map(|v| v.as_num(&ctx)).transpose()?;
                if spin.is_some_and(|r| !r.is_finite()) {
                    return Err(format!("{ctx}: spin must be a finite number of turns per second"));
                }
                let leaf = sculta_core::rig::clean_path(&path).rsplit('/').next().unwrap_or("").to_string();
                if self.scene.get_part(&leaf).is_ok() {
                    self.scene.eval_warnings.push(format!(
                        "{ctx}: group '{path}' ends with the part name '{leaf}'; engines then see two nodes '{leaf}' (rename the group, e.g. '{leaf}_assy')"
                    ));
                }
                let g = self.scene.rig.group_mut(&path);
                g.joint = kind.or(g.joint).or(Some(sculta_core::rig::JointKind::Hinge));
                if axis.is_some() {
                    g.axis = axis;
                }
                if at.is_some() {
                    g.pivot = at;
                }
                if limits.is_some() {
                    g.limits = limits;
                }
                if spin.is_some() {
                    g.spin = spin;
                }
                if g.pivot.is_none() {
                    self.scene.eval_warnings.push(format!(
                        "{ctx}: joint '{path}' has no pivot; it turns about the world origin (give at=(x, y, z))"
                    ));
                }
                return Ok(Val::Bool(true));
            }
            // `socket("ball_drop", at=(x,y,z), group="wheel/rotor")`: an empty attachment node.
            "socket" => {
                let name = pos
                    .first()
                    .or_else(|| kw.get("name"))
                    .ok_or(format!("{ctx}: missing socket name"))?
                    .as_str(&ctx)?
                    .to_string();
                let at = kw
                    .get("at")
                    .or_else(|| pos.get(1))
                    .ok_or(format!("{ctx}: missing at=(x, y, z)"))?
                    .as_vec3(&ctx)?;
                let group = kw
                    .get("group")
                    .or_else(|| kw.get("parent"))
                    .or_else(|| pos.get(2))
                    .map(|v| v.as_str(&ctx).map(sculta_core::rig::clean_path))
                    .transpose()?;
                self.scene.rig.sockets.insert(name, sculta_core::rig::Socket { at, group });
                return Ok(Val::Bool(true));
            }
            "inst" | "instance" => {
                let proto_v = kw
                    .get("part")
                    .or_else(|| kw.get("mesh"))
                    .or_else(|| kw.get("proto"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing prototype mesh"))?;
                // inst("leg", ...) names an earlier part, as inst(leg, ...) does
                let proto_name = match proto_v {
                    Val::Str(n) => Some(n.clone()),
                    _ => None,
                };
                let proto = match &proto_name {
                    Some(n) => match self.scene.get_part(n) {
                        Ok(m) => PolyMesh::clone(m),
                        Err(_) => {
                            let names = self.scene.part_names();
                            let hint = if names.is_empty() { " (define it on an earlier line)".to_string() } else { unknown_name_hint(n, &names.iter().map(String::as_str).collect::<Vec<_>>()) };
                            return Err(format!("{ctx}: no part named \"{n}\" to instance{hint}"));
                        }
                    },
                    None => proto_v.as_mesh(&ctx)?,
                };
                let at_val = kw
                    .get("at")
                    .or_else(|| kw.get("pos"))
                    .or_else(|| pos.get(1))
                    .ok_or(format!("{ctx}: missing at=(x,y,z) or at=[(x,y,z), ...]"))?;
                let positions: Vec<Vec3> = if let Ok(v) = at_val.as_vec3(&ctx) {
                    vec![v]
                } else {
                    at_val.as_vec3_list(&ctx)?
                };
                let n = positions.len();
                if n == 0 {
                    return Err(format!("{ctx}: at list must not be empty"));
                }
                let rots: Vec<Vec3> = if let Some(rv) = kw.get("rot").or_else(|| kw.get("rotate")).or_else(|| pos.get(2)) {
                    if let Ok(v) = rv.as_vec3(&ctx) {
                        vec![v; n]
                    } else {
                        let list = rv.as_vec3_list(&ctx)?;
                        if list.len() == 1 {
                            vec![list[0]; n]
                        } else if list.len() == n {
                            list
                        } else {
                            return Err(format!("{ctx}: rot list length ({}) must match at length ({n})", list.len()));
                        }
                    }
                } else {
                    vec![Vec3::ZERO; n]
                };
                let parse_scale_item = |v: &Val| -> Result<Vec3, String> {
                    if let Ok(s) = v.as_num(&ctx) {
                        if !s.is_finite() || s <= 1e-9 {
                            return Err(format!("{ctx}: scale must be positive (got {s})"));
                        }
                        Ok(Vec3::splat(s))
                    } else {
                        let sv = v.as_vec3(&ctx)?;
                        if sv.x <= 1e-9 || sv.y <= 1e-9 || sv.z <= 1e-9 {
                            return Err(format!("{ctx}: scale components must be positive"));
                        }
                        Ok(sv)
                    }
                };
                let scales: Vec<Vec3> = if let Some(sv) = kw.get("scale").or_else(|| pos.get(3)) {
                    if let Ok(one) = parse_scale_item(sv) {
                        vec![one; n]
                    } else if let Val::List(items) = sv {
                        let mut out = Vec::with_capacity(items.len());
                        for it in items {
                            out.push(parse_scale_item(it)?);
                        }
                        if out.len() == 1 {
                            vec![out[0]; n]
                        } else if out.len() == n {
                            out
                        } else {
                            return Err(format!("{ctx}: scale list length ({}) must match at length ({n})", out.len()));
                        }
                    } else {
                        return Err(format!("{ctx}: invalid scale value"));
                    }
                } else {
                    vec![Vec3::new(1.0, 1.0, 1.0); n]
                };
                let grp = kw
                    .get("group")
                    .or_else(|| kw.get("parent"))
                    .map(|v| v.as_str(&ctx).map(str::to_string))
                    .transpose()?;
                let default_name = proto_name
                    .as_deref()
                    .or_else(|| arg_names.pos.first().and_then(|o| o.as_deref()))
                    .or_else(|| arg_names.kw.get("part").map(String::as_str))
                    .or_else(|| arg_names.kw.get("proto").map(String::as_str))
                    .map(|s| s.trim_start_matches('_'))
                    .filter(|s| !s.is_empty());
                let target = self.stmt_target.as_deref().map(|s| s.trim_start_matches('_')).filter(|s| !s.is_empty());
                let inst_name = match kw.get("name") {
                    Some(v) => v.as_str(&ctx)?.to_string(),
                    None => {
                        // the prototype's variable, else the assigned name, else "inst"; a
                        // default name taken by an earlier line is never silently replaced
                        let earlier = |n: &str| self.auto_inst.get(n).filter(|&&l| l != line).copied();
                        let pick = [default_name, target, Some("inst")]
                            .into_iter()
                            .flatten()
                            .find(|n| earlier(n).is_none());
                        let Some(pick) = pick else {
                            let n = default_name.or(target).unwrap_or("inst");
                            return Err(format!(
                                "{ctx}: an earlier inst() on line {} is already named '{n}'; pass name=\"...\" to keep both",
                                earlier(n).unwrap_or(line)
                            ));
                        };
                        self.auto_inst.insert(pick.to_string(), line);
                        pick.to_string()
                    }
                };
                let transforms: Vec<sculta_core::instancing::Trs> = (0..n)
                    .map(|i| {
                        sculta_core::instancing::Trs::from_translation_rot_deg_scale(
                            positions[i],
                            rots[i],
                            scales[i],
                        )
                    })
                    .collect();
                let added = self
                    .scene
                    .add_instances(inst_name, proto, transforms, grp)
                    .map_err(|e| self.map_scene_err(&ctx, e))?;
                return Ok(Val::Num(added as f64));
            }
            // Functional call equivalents of pipeline ops: e.g. cut(base, cyl(...)), bevel(nut, top_rim, 0.1)
            "add" | "union" | "cut" | "sub" | "diff" | "intersect" | "bevel" | "shell"
            | "extrude" | "inset" | "subsurf" | "subdiv" | "move" | "translate" | "rot"
            | "rotate" | "scale" | "align_z0" | "align" | "on" | "place_on" | "mirror"
            | "pattern_linear" | "pattern_radial" | "array" | "radial"
            | "mat" | "material" | "color"
            | "decimate" | "lod" | "smooth" | "flat" | "solidify" | "deform"
            | "unwrap" | "uv" | "vcolor" | "bake_color" | "remesh" | "bisect" | "pivot" => {
                // `mat("name", ...)` on its own declares the material (reused later by
                // `| mat("name")`) and yields its name.
                if matches!(name, "mat" | "material") && !matches!(pos.first(), Some(Val::Mesh(_))) {
                    let out = self.apply_pipe_op(Arc::new(PolyMesh::default()), name, pos, kw, line)?;
                    let mname = out.materials.last().map_or_else(|| "mat".to_string(), |m| m.name.clone());
                    return Ok(Val::Str(mname));
                }
                if pos.is_empty() {
                    return Err(format!("{ctx}: requires target mesh as first argument (or use `mesh | {name}(...)`)"));
                }
                let mut rest = pos;
                let first = rest.remove(0);
                let was_list = matches!(first, Val::List(_));
                // `union([a, b, c], blend=r)`: the list is the whole operation, every item blended
                // onto the first in one call (blend=0: the exact union).
                if was_list
                    && rest.is_empty()
                    && !kw.is_empty()
                    && matches!(name, "add" | "union")
                    && kw.keys().all(|k| matches!(k.as_str(), "blend" | "voxel"))
                {
                    let (blend, voxel) = blend_params(&kw, &ctx)?;
                    if blend > 0.0 {
                        let Val::List(items) = first else { unreachable!("checked as a list") };
                        let mut meshes = mesh_list(items, &ctx)?;
                        let base = meshes.remove(0);
                        if meshes.is_empty() {
                            return Ok(Val::Mesh(Arc::new(base)));
                        }
                        let op_id = self.scene.next_op();
                        let out = self.smooth_boolean_op(&base, &meshes, BoolOp::Union, (blend, voxel), op_id, &ctx)?;
                        return Ok(Val::Mesh(Arc::new(out)));
                    }
                    if kw.contains_key("voxel") {
                        self.warn_voxel_without_blend(&ctx);
                    }
                    return Ok(Val::Mesh(self.mesh_or_union(first, &ctx)?));
                }
                let base = self.mesh_or_union(first, &ctx)?;
                // `union([a, b, c])` / `add([a, b, c])`: the list is the whole operation.
                if was_list && rest.is_empty() && kw.is_empty() && matches!(name, "add" | "union") {
                    return Ok(Val::Mesh(base));
                }
                let out = self.apply_pipe_op(base, name, rest, kw, line)?;
                return Ok(Val::Mesh(Arc::new(out)));
            }
            _ => {}
        }

        let op_id = self.scene.next_op();
        let mut mesh = match name {
            "box" => {
                let sx = get_num_any(0, &["sx", "x", "w", "width"], None)?;
                let sy = get_num_any(1, &["sy", "y", "d", "depth"], Some(sx))?;
                let sz = get_num_any(2, &["sz", "z", "h", "height"], Some(sy))?;
                if !sx.is_finite() || !sy.is_finite() || !sz.is_finite() || sx <= 1e-9 || sy <= 1e-9 || sz <= 1e-9 {
                    return Err(format!("{ctx}: box requires positive dimensions (sx={sx}, sy={sy}, sz={sz})"));
                }
                sculta_core::primitives::make_box(sx, sy, sz, op_id)
            }
            "cyl" | "cylinder" | "prism" => {
                let r = get_num_any(0, &["r", "radius"], None)?;
                let h = get_num_any(1, &["h", "height", "len", "length"], None)?;
                if !r.is_finite() || !h.is_finite() || r <= 1e-9 || h <= 1e-9 {
                    return Err(format!("{ctx}: cyl requires positive radius and height (r={r}, h={h})"));
                }
                let segs = whole_count(get_num_any(2, &["segs", "segments", "sides"], Some(32.0))?, &ctx)?;
                warn_if_clamped(self.scene, "cyl", "segs", segs, 3, 128);
                let mut m = sculta_core::primitives::make_cylinder(r, h, segs, op_id);
                orient_along_axis(&mut m, kw.get("axis").or_else(|| pos.get(3)), &ctx)?;
                m
            }
            "cone" | "frustum" => {
                let r0 = get_num_any(0, &["r0", "r_bot", "r_bottom"], None)?;
                let r1 = get_num_any(1, &["r1", "r_top"], None)?;
                let h = get_num_any(2, &["h", "height"], None)?;
                if !h.is_finite() || h <= 1e-9 || !r0.is_finite() || !r1.is_finite() || r0 < 0.0 || r1 < 0.0 || r0.max(r1) <= 1e-9 {
                    return Err(format!("{ctx}: cone requires positive height and at least one positive radius (r0={r0}, r1={r1}, h={h})"));
                }
                let segs = whole_count(get_num_any(3, &["segs", "segments"], Some(32.0))?, &ctx)?;
                warn_if_clamped(self.scene, "cone", "segs", segs, 3, 128);
                let mut m = sculta_core::primitives::make_cone(r0, r1, h, segs, op_id);
                orient_along_axis(&mut m, kw.get("axis"), &ctx)?;
                m
            }
            "sphere" => {
                let r = get_num_any(0, &["r", "radius"], None)?;
                if !r.is_finite() || r <= 1e-9 {
                    return Err(format!("{ctx}: sphere requires positive radius (r={r})"));
                }
                let segs = whole_count(get_num_any(1, &["segs", "segments"], Some(32.0))?, &ctx)?;
                warn_if_clamped(self.scene, "sphere", "segs", segs, 4, 96);
                // rings= sets the latitude bands explicitly, so a low-poly ball
                // (e.g. segs=6, rings=4) is possible; the default keeps at least 12.
                let rings = match kw.get("rings").or_else(|| pos.get(2)) {
                    Some(v) => {
                        let n = whole_count(v.as_num(&ctx)?, &ctx)?;
                        warn_if_clamped(self.scene, "sphere", "rings", n, 3, 48);
                        n
                    }
                    None => (segs / 2).max(12),
                };
                sculta_core::primitives::make_sphere(r, segs, rings, op_id)
            }
            "torus" => {
                let maj = get_num_any(0, &["R", "major"], None)?;
                let min = get_num_any(1, &["r", "minor"], None)?;
                if !maj.is_finite() || !min.is_finite() || maj <= 1e-9 || min <= 1e-9 {
                    return Err(format!("{ctx}: torus requires positive major and minor radii (R={maj}, r={min})"));
                }
                let segs = whole_count(get_num_any(2, &["segs", "segments"], Some(32.0))?, &ctx)?;
                warn_if_clamped(self.scene, "torus", "segs", segs, 3, 96);
                // rings= sets the tube's cross-section segments explicitly, so a
                // low-poly ring (e.g. segs=8, rings=4) is possible; the default keeps at least 12.
                let rings = match kw.get("rings") {
                    Some(v) => {
                        let n = whole_count(v.as_num(&ctx)?, &ctx)?;
                        warn_if_clamped(self.scene, "torus", "rings", n, 3, 48);
                        n
                    }
                    None => (segs / 2).max(12),
                };
                sculta_core::primitives::make_torus(maj, min, segs, rings, op_id)
            }
            "revolve" => {
                let prof_val = kw
                    .get("profile")
                    .or_else(|| kw.get("points"))
                    .or_else(|| kw.get("pts"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing profile list"))?;
                let mut prof = prof_val.as_vec2_list(&ctx)?;
                let segs = whole_count(get_num_any(1, &["segs", "segments"], Some(32.0))?, &ctx)?;
                // round=R: every profile corner off the axis becomes an arc of radius R.
                if let Some(rv) = kw.get("round") {
                    let rad = rv.as_num(&ctx)?;
                    if !(rad.is_finite() && rad >= 0.0) {
                        return Err(format!("{ctx}: round= must be a length >= 0"));
                    }
                    let closed = prof.len() > 2 && {
                        let (f, l) = (prof[0], prof[prof.len() - 1]);
                        (f.0 - l.0).hypot(f.1 - l.1) < 1e-9
                    };
                    let mut pts: Vec<Vec3> = prof.iter().map(|&(x, z)| Vec3::new(x, z, 0.0)).collect();
                    if closed {
                        pts.pop();
                    }
                    let (mut out, shrunk) = round_corners(&pts, rad, 4, closed, |q| q.x.abs() < 1e-9);
                    if closed {
                        out.push(out[0]);
                    }
                    if shrunk > 0 {
                        self.scene.push_warning(format!("{ctx}: round={rad} too large for {shrunk} corner(s); they take the largest radius that fits"));
                    }
                    prof = out.iter().map(|q| (q.x, q.y)).collect();
                }
                // smooth=true runs a curve through the profile points (8 steps per segment, or
                // smooth=N): a few points give a round body instead of visible bands.
                if let Some(sv) = kw.get("smooth").filter(|v| !matches!(v, Val::Bool(false))) {
                    if kw.contains_key("round") {
                        return Err(format!("{ctx}: smooth= and round= both reshape the profile: use one"));
                    }
                    let per = if let Val::Bool(true) = sv { 8 } else { whole_count(sv.as_num(&ctx)?, &ctx)? };
                    let closed = prof.len() > 3 && {
                        let (f, l) = (prof[0], prof[prof.len() - 1]);
                        (f.0 - l.0).hypot(f.1 - l.1) < 1e-9
                    };
                    let mut pts: Vec<Vec3> = prof.iter().map(|&(x, z)| Vec3::new(x, z, 0.0)).collect();
                    if closed {
                        pts.pop();
                    }
                    let mut out = catmull_rom(&pts, per.max(1), closed);
                    if closed {
                        out.push(out[0]);
                    }
                    // the curve may dip to or past the axis between two points near it: drop those samples
                    let n = out.len();
                    prof = out.iter().enumerate().filter(|(k, q)| *k == 0 || *k + 1 == n || q.x > 1e-9).map(|(_, q)| (q.x, q.y)).collect();
                }
                warn_if_clamped(self.scene, "revolve", "segs", segs, 3, 128);
                // An open profile is closed through the axis (r=0), which makes a solid. Agents
                // writing a thin wall (lampshade, cup, ring) expect a ring and get a solid or a
                // self-intersecting result: say how to close the profile instead.
                if let (Some(&(r0, z0)), Some(&(r1, z1))) = (prof.first(), prof.last()) {
                    let open = (r0 - r1).hypot(z0 - z1) >= 1e-7;
                    if open && prof.len() >= 3 && r0 > 1e-7 && r1 > 1e-7 {
                        self.scene.push_warning(format!(
                            "{ctx}: open profile, closed through the axis (r=0) into a solid; for a ring or thin wall (lampshade, cup) end the list with its first point ({r0}, {z0})"
                        ));
                    }
                }
                sculta_core::primitives::make_revolve(&prof, segs, op_id).map_err(|e| format!("{ctx}: {e}"))?
            }
            "arc_tube" => {
                let center = if let Some(v) = kw.get("center").or_else(|| kw.get("at")).or_else(|| pos.first()) {
                    v.as_vec3(&ctx)?
                } else {
                    Vec3::ZERO
                };
                let rx = get_num_any(1, &["rx", "r_x"], None)?;
                let rz = get_num_any(2, &["rz", "r_z"], Some(rx))?;
                let start = get_num_any(3, &["start", "start_deg", "a0"], Some(-90.0))?;
                let end = get_num_any(4, &["end", "end_deg", "a1"], Some(90.0))?;
                let r = get_num_any(5, &["r", "tube_r", "radius"], Some(0.08))?;
                let segs = whole_count(get_num_any(6, &["segs", "segments", "arc_segs"], Some(16.0))?, &ctx)?;
                warn_if_clamped(self.scene, "arc_tube", "segs", segs, 4, 128);
                sculta_core::primitives::make_arc_tube(center, rx, rz, start, end, r, segs, 12, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))?
            }
            "tube" => {
                let pts = kw
                    .get("points")
                    .or_else(|| kw.get("pts"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing points"))?
                    .as_vec3_list(&ctx)?;
                // r= is one radius, or a list of radii spread along the path (one per point when
                // the counts match): the tube tapers between them.
                let r_stops: Vec<f64> = match kw.get("r").or_else(|| kw.get("radius")).or_else(|| pos.get(1)) {
                    None => vec![0.08],
                    Some(Val::List(xs)) => xs.iter().map(|v| v.as_num(&ctx)).collect::<Result<_, _>>()?,
                    Some(v) => vec![v.as_num(&ctx)?],
                };
                if r_stops.is_empty() || r_stops.iter().any(|r| !(r.is_finite() && *r > 0.0)) {
                    return Err(format!("{ctx}: r= must be a radius > 0 or a list of them"));
                }
                let r = r_stops.iter().copied().fold(0.0, f64::max);
                let stop_at: Vec<f64> = if r_stops.len() == pts.len() { path_fractions(&pts) } else { (0..r_stops.len()).map(|k| k as f64 / (r_stops.len() - 1).max(1) as f64).collect() };
                // 24 around by default, as cyl(): 12 showed as a polygon on a thick roll or handle
                let segs = whole_count(get_num_any(2, &["segs", "segments"], Some(24.0))?, &ctx)?;
                warn_if_clamped(self.scene, "tube", "segs", segs, 6, 64);
                let closed = kw.get("closed").map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(false);
                // smooth=true runs a curve through the points (8 steps per segment, or smooth=N).
                let pts = match kw.get("smooth") {
                    None | Some(Val::Bool(false)) => pts,
                    Some(sv) => {
                        if kw.contains_key("bend") {
                            return Err(format!("{ctx}: smooth= and bend= both reshape the path: use one"));
                        }
                        let per = if let Val::Bool(true) = sv { 8 } else { whole_count(sv.as_num(&ctx)?, &ctx)? };
                        let curve = catmull_rom(&pts, per.max(1), closed);
                        // samples closer than half the radius only make miters the tube cannot
                        // turn on: keep the given points and drop the samples between them
                        let given = |q: Vec3| pts.iter().any(|p| (*p - q).len() < 1e-12);
                        let mut out: Vec<Vec3> = Vec::with_capacity(curve.len());
                        for (k, &q) in curve.iter().enumerate() {
                            let last = k + 1 == curve.len();
                            if out.last().is_none_or(|p: &Vec3| (q - *p).len() >= 0.5 * r) || given(q) || last {
                                out.push(q);
                            }
                        }
                        out
                    }
                };
                // bend=R rounds every corner of the path into an arc of radius R (bend=true: 3r).
                let pts = match kw.get("bend") {
                    None | Some(Val::Bool(false)) => pts,
                    Some(bv) => {
                        let rad = if let Val::Bool(true) = bv { 3.0 * r } else { bv.as_num(&ctx)? };
                        if !(rad.is_finite() && rad >= 0.0) {
                            return Err(format!("{ctx}: bend= must be a radius >= 0 (or true)"));
                        }
                        if rad > 0.0 && rad < r {
                            self.scene.push_warning(format!("{ctx}: bend={rad} is under the tube radius r={r}: the inner wall folds; use bend >= r"));
                        }
                        let (out, shrunk) = round_corners(&pts, rad, 6, closed, |_| false);
                        if shrunk > 0 {
                            self.scene.push_warning(format!("{ctx}: bend={rad} too large for {shrunk} corner(s); they take the largest radius that fits"));
                        }
                        out
                    }
                };
                // A segment too short for the miters at its ends (a tight turn drawn with dense
                // points) is merged into its neighbours, shortest first, with a warning, instead of
                // failing the eval: the drip or cable keeps its shape within the tube's radius.
                let mut path = pts.clone();
                let mut merged = 0usize;
                let mesh = loop {
                    let radii: Vec<f64> = if r_stops.len() == 1 { vec![r; path.len()] } else { path_fractions(&path).iter().map(|&u| piecewise(&stop_at, &r_stops, u)).collect() };
                    match sculta_core::primitives::make_tube_radii(&path, &radii, segs, closed, op_id) {
                        Ok(m) => break m,
                        Err(e) if e.contains("too short for the miter joints") && path.len() > 3 && merged < pts.len() / 2 => {
                            merge_shortest_segment(&mut path, closed);
                            merged += 1;
                        }
                        Err(e) => return Err(format!("{ctx}: {e}")),
                    }
                };
                if merged > 0 {
                    self.scene.eval_warnings.push(format!(
                        "{ctx}: {merged} segment(s) shorter than the miters need at r={r} merged ({} -> {} points); space the points out or shrink r to keep them",
                        pts.len(),
                        path.len()
                    ));
                }
                mesh
            }
            "extrude2d" => {
                let pts = kw
                    .get("points")
                    .or_else(|| kw.get("pts"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing points"))?
                    .as_vec2_list(&ctx)?;
                let z0 = get_num(1, "z0", Some(0.0))?;
                let z1 = get_num(2, "z1", Some(1.0))?;
                // round=R: every corner of the outline (and of the holes) an arc of radius R, so
                // the walls shade round instead of showing each hand-placed corner point
                let rad = kw.get("round").map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0);
                if !(rad.is_finite() && rad >= 0.0) {
                    return Err(format!("{ctx}: round= must be a length >= 0"));
                }
                let mut shrunk_all = 0;
                let mut round_loop = |l: Vec<(f64, f64)>| -> Vec<(f64, f64)> {
                    if rad <= 0.0 || l.len() < 3 {
                        return l;
                    }
                    let mut v: Vec<Vec3> = l.iter().map(|&(x, y)| Vec3::new(x, y, 0.0)).collect();
                    if v.len() > 3 && (v[0] - v[v.len() - 1]).len() < 1e-9 {
                        v.pop();
                    }
                    let (out, shrunk) = round_corners(&v, rad, 6, true, |_| false);
                    shrunk_all += shrunk;
                    out.iter().map(|q| (q.x, q.y)).collect()
                };
                let pts = round_loop(pts);
                if let Some((i, j)) = outline_crossing(&pts) {
                    let n = pts.len();
                    return Err(format!(
                        "{ctx}: the outline crosses itself: the edge from point {i} {:?} to point {} {:?} crosses the edge from point {j} {:?}; list the points in order around the shape",
                        pts[i],
                        (i + 1) % n,
                        pts[(i + 1) % n],
                        pts[j]
                    ));
                }
                let holes_in = match kw.get("holes") {
                    None => None,
                    Some(Val::List(items)) => Some(items.iter().map(|h| h.as_vec2_list(&ctx).map(&mut round_loop)).collect::<Result<Vec<_>, _>>()?),
                    Some(_) => return Err(format!("{ctx}: holes must be list of 2D polygons")),
                };
                if shrunk_all > 0 {
                    self.scene.push_warning(format!("{ctx}: round={rad} too large for {shrunk_all} corner(s); they take the largest radius that fits"));
                }
                if let Some(holes) = holes_in {
                    sculta_core::curves::make_extrude_2d_with_holes(&pts, &holes, z0, z1, op_id)
                        .map_err(|e| format!("{ctx}: {e}"))?
                } else {
                    sculta_core::primitives::make_extrude_2d(&pts, z0, z1, op_id)
                        .map_err(|e| format!("{ctx}: {e}"))?
                }
            }
            "pipe" | "hollow_cyl" => {
                let r_out = get_num_any(0, &["r_out", "ro", "outer", "r"], None)?;
                let r_in = get_num_any(1, &["r_in", "ri", "inner"], None)?;
                let h = get_num_any(2, &["h", "height", "len", "length"], None)?;
                let segs = whole_count(get_num_any(3, &["segs", "segments"], Some(32.0))?, &ctx)?;
                warn_if_clamped(self.scene, "pipe", "segs", segs, 3, 128);
                let mut m = sculta_core::primitives::make_pipe(r_out, r_in, h, segs, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))?;
                orient_along_axis(&mut m, kw.get("axis").or_else(|| pos.get(4)), &ctx)?;
                m
            }
            "loft" => {
                let secs_val = kw
                    .get("sections")
                    .or_else(|| kw.get("profiles"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing sections [(z, [(x,y),...]), ...]"))?;
                let mut sections: Vec<(f64, Vec<(f64, f64)>)> = Vec::new();
                if let Val::List(items) = secs_val {
                    for it in items {
                        if let Val::List(pair) = it {
                            if pair.len() == 2 {
                                let z = pair[0].as_num(&ctx)?;
                                let poly = pair[1].as_vec2_list(&ctx)?;
                                sections.push((z, poly));
                                continue;
                            }
                        }
                        return Err(format!("{ctx}: each loft section must be (z, [(x,y), ...])"));
                    }
                } else {
                    return Err(format!("{ctx}: sections must be a list"));
                }
                let segs = whole_count(get_num_any(1, &["segs", "segments"], Some(24.0))?, &ctx)?;
                let thickness = get_num_any(2, &["thickness", "t", "wall"], Some(0.0))?;
                let align = kw
                    .get("align")
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(true);
                warn_if_clamped(self.scene, "loft", "segs", segs, 8, 128);
                let segs_given = pos.get(1).is_some() || kw.contains_key("segs") || kw.contains_key("segments");
                let most = sections.iter().map(|s| s.1.len()).max().unwrap_or(0);
                if !segs_given && most > segs {
                    self.scene.push_warning(format!(
                        "{ctx}: every section is resampled to segs={segs} points, a section has {most} (its corners round off): pass segs={}",
                        most.min(128)
                    ));
                }
                sculta_core::primitives::make_loft_ext(&sections, segs, thickness, align, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))?
            }
            "cushion" => {
                let w = get_num_any(0, &["w"], None)?;
                let d = get_num_any(1, &["d"], Some(w))?;
                let h = get_num_any(2, &["h"], Some(w.min(d) * 0.25))?;
                let seam = kw.get("seam").map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.15);
                let tufts = match kw.get("tufts") {
                    None => (0, 0),
                    Some(Val::List(v)) if v.len() == 2 => (whole_count(v[0].as_num(&ctx)?, &ctx)?, whole_count(v[1].as_num(&ctx)?, &ctx)?),
                    Some(v) => {
                        let n = whole_count(v.as_num(&ctx)?, &ctx)?;
                        (n, n)
                    }
                };
                if tufts.0 * tufts.1 > 400 {
                    return Err(format!("{ctx}: at most 400 tufts (got {} x {})", tufts.0, tufts.1));
                }
                let tuft_depth = kw.get("depth").map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.4);
                let tuft_r = kw.get("tuft_r").map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.3);
                let round = kw.get("round").map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.5);
                let pleats = kw.get("pleats").map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(false);
                let o = sculta_core::cushion::CushionOpts { w, d, h, seam, round, tufts, tuft_depth, tuft_r, pleats };
                sculta_core::cushion::make_cushion(o, op_id).map_err(|e| format!("{ctx}: {e}"))?
            }
            "heightfield" => {
                let hv = kw.get("h").or_else(|| kw.get("heights")).or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing heights [[z, ...], ...] (rows along y, columns along x)"))?;
                let mut h: Vec<Vec<f64>> = Vec::new();
                match hv {
                    Val::List(rows) => {
                        for r in rows {
                            match r {
                                Val::List(cells) => h.push(cells.iter().map(|c| c.as_num(&ctx)).collect::<Result<_, _>>()?),
                                _ => return Err(format!("{ctx}: heights must be a list of rows (lists of numbers)")),
                            }
                        }
                    }
                    _ => return Err(format!("{ctx}: heights must be a list of rows (lists of numbers)")),
                }
                let (sx, sy) = match kw.get("size").or_else(|| pos.get(1)) {
                    Some(Val::List(v)) if v.len() == 2 => (v[0].as_num(&ctx)?, v[1].as_num(&ctx)?),
                    Some(v) => {
                        let s = v.as_num(&ctx)?;
                        (s, s)
                    }
                    None => ((h.first().map_or(2, |r| r.len()) - 1) as f64, (h.len().max(2) - 1) as f64),
                };
                let base = kw.get("base").map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0);
                sculta_core::primitives::make_heightfield(&h, sx, sy, base, op_id).map_err(|e| format!("{ctx}: {e}"))?
            }
            "sheet" => {
                let rows_val = kw
                    .get("rows")
                    .or_else(|| kw.get("grid"))
                    .or_else(|| kw.get("points"))
                    .or_else(|| kw.get("pts"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing 3D point grid [[(x,y,z),...], ...]"))?;
                let mut grid: Vec<Vec<Vec3>> = Vec::new();
                if let Val::List(row_vals) = rows_val {
                    for rv in row_vals {
                        grid.push(rv.as_vec3_list(&ctx)?);
                    }
                } else {
                    return Err(format!("{ctx}: rows must be a list of 3D point lists"));
                }
                let thickness = get_num_any(1, &["thickness", "t", "wall"], Some(0.02))?;
                let wrap_u = kw
                    .get("wrap_u")
                    .or_else(|| kw.get("closed"))
                    .or_else(|| pos.get(2))
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(false);
                sculta_core::primitives::make_sheet(&grid, thickness, wrap_u, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))?
            }
            "thread" | "helix" => {
                let r_min = get_num_any(0, &["r_minor", "r_min", "r_in", "r0", "r"], None)?;
                let r_maj = get_num_any(1, &["r_major", "r_maj", "r_out", "r1"], Some(r_min * 1.15))?;
                let pitch = get_num_any(2, &["pitch", "p"], Some(r_min * 0.3))?;
                let turns = get_num_any(3, &["turns", "n"], Some(4.0))?;
                let segs = whole_count(get_num_any(4, &["segs", "segments"], Some(28.0))?, &ctx)?;
                warn_if_clamped(self.scene, "thread", "segs", segs, 12, 96);
                if turns.is_finite() && turns * sculta_core::primitives::THREAD_RINGS_PER_PITCH as f64 > sculta_core::primitives::THREAD_MAX_RINGS as f64 {
                    let per = sculta_core::primitives::THREAD_MAX_RINGS as f64 / turns;
                    self.scene.push_warning(format!(
                        "thread: turns={turns} exceeds full resolution ({} turns); only {per:.1} rings per pitch, the profile is under-sampled: stack shorter thread() segments",
                        sculta_core::primitives::THREAD_MAX_RINGS / sculta_core::primitives::THREAD_RINGS_PER_PITCH
                    ));
                }
                sculta_core::primitives::make_thread(r_min, r_maj, pitch, turns, segs, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))?
            }
            "sweep" => {
                let prof = kw
                    .get("profile")
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing 2D profile"))?
                    .as_vec2_list(&ctx)?;
                let path = kw
                    .get("path")
                    .or_else(|| pos.get(1))
                    .ok_or(format!("{ctx}: missing 3D path"))?
                    .as_vec3_list(&ctx)?;
                let closed = kw.get("closed").map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(false);
                let scale_end = kw.get("scale_end").or_else(|| kw.get("taper")).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(1.0);
                let twist_deg = kw.get("twist").or_else(|| kw.get("twist_deg")).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0);
                if (scale_end - 1.0).abs() > 1e-6 || twist_deg.abs() > 1e-6 {
                    sculta_core::curves::make_sweep_advanced(&prof, &path, scale_end, twist_deg, closed, op_id)
                        .map_err(|e| format!("{ctx}: {e}"))?
                } else {
                    sculta_core::primitives::make_sweep(&prof, &path, closed, op_id)
                        .map_err(|e| format!("{ctx}: {e}"))?
                }
            }
            "text3d" | "text" => {
                let txt = kw
                    .get("text")
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing text string"))?
                    .as_str(&ctx)?;
                let h = get_num_any(1, &["size", "h", "height"], Some(0.5))?;
                let d = get_num_any(2, &["depth", "d", "t"], Some(0.1))?;
                sculta_core::primitives::make_text_3d(txt, h, d, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))?
            }
            "gear" => {
                let teeth = whole_count(get_num_any(0, &["teeth", "z", "n"], None)?, &ctx)?;
                let module = get_num_any(1, &["module", "m"], Some(1.0))?;
                let h = get_num_any(2, &["h", "height"], Some(1.0))?;
                let pa = get_num_any(3, &["pressure_angle", "pa"], Some(20.0))?;
                let bore = get_num_any(4, &["bore", "bore_r"], Some(0.0))?;
                sculta_core::primitives::make_gear(teeth, module, h, pa, bore, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))?
            }
            "load_scene" | "load_solid" => {
                let path = kw.get("path").or_else(|| pos.first())
                    .ok_or_else(|| format!("{ctx}: missing GLB path or asset"))?.as_str(&ctx)?;
                let yup = kw.get("yup").or_else(|| pos.get(1))
                    .map(|value| value.as_bool(&ctx)).transpose()?;
                let parts = self.scene.load_glb_parts(path, yup)
                    .map_err(|e| format!("{ctx}: {e}"))?;
                if name == "load_solid" {
                    sculta_core::import::union_glb_parts(parts).map_err(|e| format!("{ctx}: {e}"))?
                } else {
                    let tx = self.scene.begin_transaction();
                    for (part, mesh) in parts {
                        if let Err(err) = self.scene.set_part(part.clone(), mesh) {
                            self.scene.abort_transaction(tx);
                            return Err(self.map_scene_err(&ctx, err));
                        }
                        self.vars.remove(&part);
                    }
                    return Ok(Val::Bool(true));
                }
            }
            "load" | "import" => {
                let path_or_key = kw
                    .get("path")
                    .or_else(|| kw.get("file"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing path/asset string"))?
                    .as_str(&ctx)?;
                let yup = kw
                    .get("yup")
                    .or_else(|| pos.get(1))
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?;
                self.scene
                    .load_asset_mesh_with_opts(path_or_key, yup)
                    .map_err(|e| format!("{ctx}: {e}"))?
            }
            // `allow("intersect")` on a line of its own: what every later part allows
            "allow" if self.stmt_target.is_none() => {
                if pos.is_empty() {
                    return Err(format!("{ctx}: name what is intended: allow(\"intersect\", \"shells\", \"thin\", \"floating\", \"gap\")"));
                }
                for v in &pos {
                    self.default_allow |= sculta_core::invariants::lint_allow_bit(v.as_str(&ctx)?).map_err(|e| format!("{ctx}: {e}"))?;
                }
                return Ok(Val::Bool(true));
            }
            _ if PIPE_OP_NAMES.contains(&name) => {
                return Err(format!("{ctx}: {name}() is a pipe step, not a statement: write it after a part, `part = box(1, 1, 1) | {name}(...)`"));
            }
            _ => {
                let mut known: Vec<&str> = CALL_NAMES.to_vec();
                known.extend_from_slice(PIPE_OP_NAMES);
                return Err(format!("{ctx}: unknown function '{name}'{}", unknown_name_hint(name, &known)));
            }
        };

        // Optional placement kwargs common to all primitives: rot=, at= (single OR multi-point!), z0=
        if let Some(rot) = kw.get("rot").or_else(|| kw.get("rotate")) {
            let rv = rot.as_vec3(&ctx)?;
            mesh.rotate_deg(rv.x, rv.y, rv.z);
        }
        // z0 sets the base in the primitive's own frame, before at= moves it: each copy's base is
        // at at.z + z0 (z0 used to run last and override at.z, silently for one point).
        if name != "extrude2d" {
            if let Some(z0v) = kw.get("z0") {
                let z0 = z0v.as_num(&ctx)?;
                let bb = mesh.aabb();
                if bb.is_valid() {
                    mesh.translate(Vec3::new(0.0, 0.0, z0 - bb.min.z));
                }
            }
        }
        if name != "arc_tube" {
            if let Some(at) = kw.get("at").or_else(|| kw.get("center")) {
                let pts = at.as_vec3_list(&ctx)?;
                if pts.len() > MAX_BATCH_POINTS {
                    return Err(format!("{ctx}: at=[...] count {} exceeds limit ({MAX_BATCH_POINTS})", pts.len()));
                }
                if pts.len() == 1 {
                    mesh.translate(pts[0]);
                } else if pts.len() > 1 {
                    let base = mesh;
                    let base_bb = base.aabb();
                    let mut combined = PolyMesh::new();
                    let mut inst_bbs: Vec<Aabb> = Vec::with_capacity(pts.len());
                    let stride = base.max_inst().max(1);
                    for (k, p) in pts.into_iter().enumerate() {
                        let mut inst = base.clone();
                        inst.translate(p);
                        inst.tag_copy(k as u32, stride);
                        let ibb = if base_bb.is_valid() {
                            Aabb {
                                min: base_bb.min + p,
                                max: base_bb.max + p,
                            }
                        } else {
                            inst.aabb()
                        };
                        if combined.faces.is_empty() {
                            combined = inst;
                        } else if inst_bbs.iter().any(|b| b.overlaps(&ibb, 1e-5)) {
                            combined = sculta_core::boolean::boolean_op(&combined, &inst, BoolOp::Union, None, op_id)
                                .map_err(|e| format!("{ctx}: {e}"))?;
                        } else {
                            combined.append_mesh(&inst);
                        }
                        if self.scene.max_faces_per_part > 0 && combined.faces.len() > self.scene.max_faces_per_part {
                            return Err(format!(
                                "{ctx}: at=[...] exceeded face limit ({} > {})",
                                combined.faces.len(),
                                self.scene.max_faces_per_part
                            ));
                        }
                        inst_bbs.push(ibb);
                    }
                    mesh = combined;
                }
            }
        }
        Ok(Val::Mesh(Arc::new(mesh)))
    }

    /// A mesh, or a list of meshes taken as their boolean union, so
    /// `[cyl(...) for i in range(n)] | flat()` and `add([a, b])` work.
    fn mesh_or_union(&mut self, v: Val, ctx: &str) -> Result<Arc<PolyMesh>, String> {
        match v {
            Val::List(items) => {
                let mut meshes = mesh_list(items, ctx)?;
                // The items are a copy set like at=[...]: item k gets id k+1 (row-major when nested).
                if meshes.len() > 1 {
                    tag_list_copies(&mut meshes);
                }
                let first = meshes.remove(0);
                if meshes.is_empty() {
                    return Ok(Arc::new(first));
                }
                let op_id = self.scene.next_op();
                sculta_core::boolean::boolean_batch(&first, &meshes, BoolOp::Union, None, op_id)
                    .map(Arc::new)
                    .map_err(|e| format!("{ctx}: {e}"))
            }
            Val::Mesh(m) => Ok(m),
            other => other.as_mesh(ctx).map(Arc::new),
        }
    }

    fn apply_pipe_op(
        &mut self,
        mesh: Arc<PolyMesh>,
        op_name: &str,
        pos: Vec<Val>,
        kw: HashMap<String, Val>,
        line: usize,
    ) -> Result<PolyMesh, String> {
        let (mut out, certs) = self.apply_pipe_op_certified(mesh, None, op_name, pos, kw, line)?;
        if let Some((si, mf)) = certs {
            out.add_certificates(si, mf);
        }
        Ok(out)
    }

    fn apply_pipe_op_certified(
        &mut self,
        mesh: Arc<PolyMesh>,
        known_certs: Option<(bool, bool)>,
        op_name: &str,
        pos: Vec<Val>,
        kw: HashMap<String, Val>,
        line: usize,
    ) -> Result<(PolyMesh, Option<(bool, bool)>), String> {
        // `| allow(...)` declarations ride along through later ops on the part
        let allow = mesh.lint_allow;
        let res = if is_boolean_op(op_name) {
            self.apply_boolean_op_certified(mesh, known_certs, op_name, pos, kw, line)
                .map(|(m, certs)| (m, Some(certs)))
        } else {
            self.apply_pipe_op_inner(Arc::unwrap_or_clone(mesh), op_name, pos, kw, line)
                .map(|m| (m, None))
        };
        res.map(|(mut out, certs)| {
            out.lint_allow |= allow;
            (out, certs)
        })
        .map_err(|err| attach_topic_usage_hint(op_name, err))
    }

    fn apply_boolean_op_certified(
        &mut self,
        mesh: Arc<PolyMesh>,
        known_certs: Option<(bool, bool)>,
        op_name: &str,
        pos: Vec<Val>,
        kw: HashMap<String, Val>,
        line: usize,
    ) -> Result<(PolyMesh, (bool, bool)), String> {
        let ctx = format!("line {line}: | {op_name}()");
        if let Some(allowed) = allowed_pipe_kwargs(op_name) {
            check_allowed_kwargs(&kw, allowed, &ctx)?;
        }
        check_positional_count(pos.len(), max_pipe_positional(op_name), allowed_pipe_kwargs(op_name), &ctx)?;
        let (blend, voxel) = blend_params(&kw, &ctx)?;
        if blend == 0.0 && kw.contains_key("voxel") {
            self.warn_voxel_without_blend(&ctx);
        }
        let op_id = self.scene.next_op();
        let kind = match op_name {
            "add" | "union" => BoolOp::Union,
            "intersect" => BoolOp::Intersect,
            _ => BoolOp::Difference,
        };
        let operand = pos.first().or_else(|| kw.get("other")).ok_or(format!("{ctx}: missing operand"))?;
        // A list operand stands for its union: add/cut take every mesh as a tool;
        // intersect keeps what lies inside any of them.
        let mut others: Vec<PolyMesh> = match operand {
            Val::List(items) => mesh_list(items.clone(), &ctx)?,
            v => vec![v.as_mesh(&ctx)?],
        };
        // Added copies keep an instance id (order of at=[...], row-major when nested) for
        // per-instance texture params; cut/intersect tools must not leak theirs onto the result.
        let tag = matches!(kind, BoolOp::Union);
        // `m | add([a, b, ...])`: list items are a copy set, item k numbered after item k-1.
        if tag && others.len() > 1 && matches!(operand, Val::List(_)) {
            for o in &mut others {
                o.faces.iter_mut().for_each(|f| f.inst = f.inst.max(1));
            }
        }
        if !tag {
            for o in &mut others {
                o.faces.iter_mut().for_each(|f| f.inst = 0);
            }
        }
        if kind == BoolOp::Intersect && others.len() > 1 {
            let first = others.remove(0);
            let (u, _) = sculta_core::boolean::boolean_batch_owned_certified(
                first,
                None,
                &others,
                BoolOp::Union,
                None,
                op_id,
            )
            .map_err(|e| format!("{ctx}: {e}"))?;
            others = vec![u];
        }
        let placements = if let Some(at) = kw.get("at") {
            let pts = at.as_vec3_list(&ctx)?;
            if pts.len() > MAX_BATCH_POINTS {
                return Err(format!("{ctx}: at=[...] count {} exceeds limit ({MAX_BATCH_POINTS})", pts.len()));
            }
            pts
        } else {
            vec![Vec3::ZERO]
        };
        if placements.len() * others.len() > MAX_BATCH_POINTS {
            return Err(format!(
                "{ctx}: {} tools x {} placements exceeds limit ({MAX_BATCH_POINTS})",
                others.len(),
                placements.len()
            ));
        }
        // `blend=r`: every placed tool folds onto the part in one smooth boolean (one grid); a list
        // operand of intersect was united exactly above, so it stays "inside any of them".
        if blend > 0.0 {
            let tools = placed_copies(&others, &placements);
            let out = self.smooth_boolean_op(&mesh, &tools, kind, (blend, voxel), op_id, &ctx)?;
            return Ok((out, (false, false)));
        }
        // Added copies number after the target's own copies so ids never collide; the
        // meshes of a list share one copy and take consecutive id ranges within it.
        let tool_bb = others.first().map(|o| o.aabb());
        // A cut whose tools all miss the part removes nothing: measured before the part is consumed.
        let before = (kind == BoolOp::Difference).then(|| (mesh.signed_volume(), mesh.aabb()));
        let offset = if tag { mesh.max_inst() } else { 0 };
        let slots: Vec<u32> = others.iter().map(|o| o.max_inst().max(1)).collect();
        let stride: u32 = slots.iter().sum();
        // Walls a cut/intersect leaves behind belong to the target copy they bound.
        let target_copies = (!tag && mesh.max_inst() != 0).then(|| Arc::clone(&mesh));
        let res = if placements.len() * others.len() > 1 {
            let multi = placements.len() > 1;
            let tools: Vec<PolyMesh> = placements
                .iter()
                .enumerate()
                .flat_map(|(k, &p)| {
                    let slots = &slots;
                    others.iter().enumerate().map(move |(i, o)| {
                        let mut inst = o.clone();
                        if p.len_sq() > 1e-12 {
                            inst.translate(p);
                        }
                        if tag {
                            let base: u32 = slots[..i].iter().sum();
                            if multi {
                                let first = (k as u32).saturating_mul(stride).saturating_add(base);
                                inst.faces.iter_mut().for_each(|f| f.inst = first.saturating_add(f.inst.max(1)));
                            } else {
                                inst.offset_inst(base);
                            }
                            inst.offset_inst(offset);
                        }
                        inst
                    })
                })
                .collect();
            match Arc::try_unwrap(mesh) {
                Ok(owned) => sculta_core::boolean::boolean_batch_owned_certified(
                    owned,
                    known_certs,
                    &tools,
                    kind,
                    None,
                    op_id,
                )
                .map_err(|e| format!("{ctx}: {e}")),
                Err(shared) => sculta_core::boolean::boolean_batch_certified(
                    &shared,
                    known_certs,
                    &tools,
                    kind,
                    None,
                    op_id,
                )
                .map_err(|e| format!("{ctx}: {e}")),
            }
        } else if let (Some(&p), Some(o)) = (placements.first(), others.pop()) {
            let mut inst = o;
            if p.len_sq() > 1e-12 {
                inst.translate(p);
            }
            if inst.max_inst() != 0 {
                inst.offset_inst(offset);
            }
            match Arc::try_unwrap(mesh) {
                Ok(owned) => sculta_core::boolean::boolean_op_owned_certified(
                    owned,
                    known_certs,
                    &inst,
                    kind,
                    None,
                    op_id,
                )
                .map_err(|e| format!("{ctx}: {e}")),
                Err(shared) => sculta_core::boolean::boolean_op_certified(
                    &shared,
                    known_certs,
                    &inst,
                    kind,
                    None,
                    op_id,
                )
                .map_err(|e| format!("{ctx}: {e}")),
            }
        } else {
            let out = Arc::unwrap_or_clone(mesh);
            let certs = known_certs.unwrap_or((false, false));
            Ok((out, certs))
        };
        let res = match (res, target_copies) {
            (Ok((mut out, certs)), Some(target)) => {
                out.inherit_inst(&target);
                Ok((out, certs))
            }
            (res, _) => res,
        };
        // A cut whose tools all miss the part removes nothing: say where they went.
        if let (Ok((out, _)), Some((v0, pb))) = (&res, before) {
            let v1 = out.signed_volume();
            if v0.abs() > 1e-15 && (v0 - v1).abs() <= 1e-9 * v0.abs() {
                let first = placements.first().copied().unwrap_or(Vec3::ZERO);
                let tb = tool_bb.unwrap_or(pb);
                self.scene.eval_warnings.push(format!(
                    "{ctx}: removed nothing: the tool does not reach the part (first tool z {:.4}..{:.4} after at=, part z {:.4}..{:.4}); at= moves the tool's own origin, so a z0= on the tool adds to at.z",
                    tb.min.z + first.z,
                    tb.max.z + first.z,
                    pb.min.z,
                    pb.max.z
                ));
            }
        }
        res
    }

    /// `blend=r` boolean: `base` with every tool folded on with radius `blend` in one core call;
    /// the core's warnings (coarsened voxel, radius under 2 voxels, ...) become WARN lines.
    fn smooth_boolean_op(
        &mut self,
        base: &PolyMesh,
        tools: &[PolyMesh],
        kind: BoolOp,
        (blend, voxel): (f64, f64),
        op_id: u32,
        ctx: &str,
    ) -> Result<PolyMesh, String> {
        let operands: Vec<sculta_core::blend::BlendOperand<'_>> = tools.iter().map(|t| (kind, t, blend)).collect();
        let (out, report) =
            sculta_core::blend::smooth_boolean(base, &operands, voxel, op_id).map_err(|e| format!("{ctx}: {e}"))?;
        for w in report.warnings {
            self.scene.push_warning(format!("{ctx}: {w}"));
        }
        Ok(out)
    }

    fn warn_voxel_without_blend(&mut self, ctx: &str) {
        self.scene.push_warning(format!("{ctx}: voxel= has no effect without blend > 0 (sharp exact boolean)"));
    }

    fn apply_pipe_op_inner(
        &mut self,
        mut mesh: PolyMesh,
        op_name: &str,
        pos: Vec<Val>,
        mut kw: HashMap<String, Val>,
        line: usize,
    ) -> Result<PolyMesh, String> {
        let ctx = format!("line {line}: | {op_name}()");
        // `mat("name", param=...)` without tex=: reuses that textured material with other .ftex
        // params (only name/faces/tag besides the params).
        let reused: Option<sculta_core::Material> = if matches!(op_name, "mat" | "material") && !kw.contains_key("tex") {
            let regular = allowed_pipe_kwargs(op_name).unwrap_or(&[]);
            let name = kw.get("name").or_else(|| pos.first()).and_then(|v| if let Val::Str(s) = v { Some(s.clone()) } else { None });
            let only_params = pos.len() <= 1
                && kw.keys().any(|k| !regular.contains(&k.as_str()))
                && kw.keys().all(|k| matches!(k.as_str(), "name" | "faces" | "tag") || !regular.contains(&k.as_str()));
            name.filter(|_| only_params)
                .and_then(|n| self.named_mats.get(&n).cloned().or_else(|| self.scene.materials().filter(|m| m.name == n).last().cloned()))
                .filter(|m| m.tex.is_some())
        } else {
            None
        };
        if let Some(t) = reused.as_ref().and_then(|m| m.tex.as_ref()) {
            kw.insert("tex".into(), Val::Str(t.src.clone()));
        }
        // A mat() with tex= takes free-form texture params (TexRef.set / TexRef.per), validated in the op itself.
        let textured = matches!(op_name, "mat" | "material") && kw.contains_key("tex");
        if let Some(allowed) = allowed_pipe_kwargs(op_name) {
            if !textured {
                check_allowed_kwargs(&kw, allowed, &ctx)?;
            }
        }
        check_positional_count(pos.len(), max_pipe_positional(op_name), allowed_pipe_kwargs(op_name), &ctx)?;
        let op_id = self.scene.next_op();
        match op_name {
            "bevel" => {
                let sel_s = kw.get("edges").or_else(|| pos.first()).ok_or(format!("{ctx}: missing edges selector"))?.as_str(&ctx)?;
                let sel = EdgeSelector::parse_simple(sel_s).map_err(|e| format!("{ctx}: {e}"))?;
                let w = kw
                    .get("w")
                    .or_else(|| kw.get("width"))
                    .or_else(|| kw.get("r"))
                    .or_else(|| kw.get("radius"))
                    .or_else(|| pos.get(1))
                    .ok_or(format!("{ctx}: missing width"))?
                    .as_num(&ctx)?;
                let segs = whole_count(
                    kw.get("segs")
                        .or_else(|| kw.get("segments"))
                        .or_else(|| pos.get(2))
                        .map(|v| v.as_num(&ctx))
                        .transpose()?
                        .unwrap_or(1.0),
                    &ctx,
                )?;
                let (out, warn) = sculta_core::ops::bevel_edges_with_warning(&mesh, &sel, w, segs, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))?;
                if let Some(msg) = warn {
                    self.scene.push_warning(msg);
                }
                Ok(out)
            }
            "shell" => {
                let t = kw
                    .get("t")
                    .or_else(|| kw.get("thickness"))
                    .or_else(|| kw.get("wall"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing thickness"))?
                    .as_num(&ctx)?;
                let open_top = kw.get("open_top").or_else(|| pos.get(1)).map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(true);
                sculta_core::ops::shell_solid(&mesh, t, open_top, op_id).map_err(|e| format!("{ctx}: {e}"))
            }
            "extrude" => {
                let sel_s = kw.get("faces").or_else(|| pos.first()).ok_or(format!("{ctx}: missing faces selector"))?.as_str(&ctx)?;
                let sel = FaceSelector::parse_simple(sel_s).map_err(|e| format!("{ctx}: {e}"))?;
                let dist = kw.get("dist").or_else(|| kw.get("d")).or_else(|| pos.get(1)).ok_or(format!("{ctx}: missing dist"))?.as_num(&ctx)?;
                sculta_core::ops::extrude_faces(&mesh, &sel, dist, None, op_id).map_err(|e| format!("{ctx}: {e}"))
            }
            "inset" => {
                let sel_s = kw.get("faces").or_else(|| pos.first()).ok_or(format!("{ctx}: missing faces selector"))?.as_str(&ctx)?;
                let sel = FaceSelector::parse_simple(sel_s).map_err(|e| format!("{ctx}: {e}"))?;
                let amt = kw.get("amt").or_else(|| kw.get("amount")).or_else(|| pos.get(1)).ok_or(format!("{ctx}: missing amount"))?.as_num(&ctx)?;
                let depth = kw.get("depth").or_else(|| pos.get(2)).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0);
                sculta_core::ops::inset_faces(&mesh, &sel, amt, depth, op_id).map_err(|e| format!("{ctx}: {e}"))
            }
            "subsurf" | "subdiv" => {
                let lv = kw
                    .get("levels")
                    .or_else(|| kw.get("level"))
                    .or_else(|| kw.get("n"))
                    .or_else(|| pos.first())
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(1.0);
                let lv = whole_count(lv, &ctx)?;
                warn_if_clamped(self.scene, "subsurf", "levels", lv, 0, 4);
                let crease_deg = if let Some(cv) = kw.get("crease").or_else(|| pos.get(1)) {
                    match cv {
                        Val::Bool(true) => Some(55.0),
                        Val::Bool(false) => None,
                        Val::Num(deg) if deg.is_finite() && *deg > 0.0 => Some(*deg),
                        Val::Num(deg) if deg.is_finite() && *deg <= 0.0 => None,
                        _ => {
                            return Err(format!(
                                "{ctx}: invalid crease value (expected bool or finite angle in degrees)"
                            ))
                        }
                    }
                } else {
                    None
                };
                let eff_lv = lv.min(4);
                if self.scene.max_faces_per_part > 0 && eff_lv > 0 {
                    let corners: usize = mesh.faces.iter().map(|f| f.verts.len()).sum();
                    let est_faces = corners.saturating_mul(4usize.saturating_pow((eff_lv - 1) as u32));
                    if est_faces > self.scene.max_faces_per_part {
                        return Err(format!(
                            "{ctx}: subsurf({lv}) would produce ~{est_faces} faces, exceeding max_faces_per_part ({})",
                            self.scene.max_faces_per_part
                        ));
                    }
                }
                Ok(sculta_core::ops::subsurf_catmull_clark_creased(&mesh, lv, crease_deg, op_id))
            }
            "move" | "translate" => {
                let v = if pos.len() == 1 {
                    pos[0].as_vec3(&ctx)?
                } else {
                    Vec3::new(
                        pos.first().map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0),
                        pos.get(1).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0),
                        pos.get(2).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0),
                    )
                };
                mesh.translate(v);
                Ok(mesh)
            }
            "rot" | "rotate" => {
                let rx = pos.first().map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0);
                let ry = pos.get(1).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0);
                let rz = pos.get(2).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0);
                mesh.rotate_deg(rx, ry, rz);
                Ok(mesh)
            }
            "scale" => {
                let sx = pos.first().ok_or(format!("{ctx}: missing scale"))?.as_num(&ctx)?;
                let sy = pos.get(1).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(sx);
                let sz = pos.get(2).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(sy);
                if !sx.is_finite() || !sy.is_finite() || !sz.is_finite()
                    || sx.abs() <= 1e-9 || sy.abs() <= 1e-9 || sz.abs() <= 1e-9
                {
                    return Err(format!("{ctx}: scale requires non-zero finite axes (sx={sx}, sy={sy}, sz={sz})"));
                }
                mesh.scale(Vec3::new(sx, sy, sz));
                Ok(mesh)
            }
            "align_z0" => {
                let z = pos.first().map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0);
                let bb = mesh.aabb();
                if bb.is_valid() {
                    mesh.translate(Vec3::new(0.0, 0.0, z - bb.min.z));
                }
                Ok(mesh)
            }
            "align" => {
                let ax = kw.get("axis").or_else(|| pos.first()).ok_or(format!("{ctx}: missing axis"))?.as_str(&ctx)?
                    .chars().next().ok_or_else(|| format!("{ctx}: invalid axis '' (use x, y, z)"))?;
                let mode = kw.get("mode").or_else(|| pos.get(1)).map(|v| v.as_str(&ctx)).transpose()?.unwrap_or("min");
                let val = kw.get("val").or_else(|| kw.get("to")).or_else(|| pos.get(2)).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0);
                sculta_core::spatial::align_mesh(&mut mesh, ax, mode, val).map_err(|e| format!("{ctx}: {e}"))?;
                Ok(mesh)
            }
            "on" | "place_on" => {
                let base = pos.first().or_else(|| kw.get("base")).ok_or(format!("{ctx}: missing base part"))?.as_mesh(&ctx)?;
                let gap = kw.get("gap").or_else(|| pos.get(1)).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0);
                sculta_core::spatial::place_on_mesh(&mut mesh, &base, gap);
                Ok(mesh)
            }
            "mat" | "material" => {
                let explicit = kw.get("name").or_else(|| pos.first()).map(|v| v.as_str(&ctx)).transpose()?.map(str::to_string);
                let mname = explicit.clone().unwrap_or_else(|| "mat".to_string());
                // `mat("name")` alone (faces=/tag= allowed) reuses the definition of that name: the
                // last one of this script, else one already in the scene (earlier evals).
                let name_only = explicit.is_some()
                    && pos.len() <= 1
                    && kw.keys().all(|k| matches!(k.as_str(), "name" | "faces" | "tag"));
                if let Some(mut m) = reused {
                    let regular = allowed_pipe_kwargs(op_name).unwrap_or(&[]);
                    let tuples = std::mem::take(&mut self.tuple_kw);
                    let new = parse_tex_ref(&kw, regular, &tuples, None, self.scene.unit.meters_per_unit(), &ctx)?;
                    if let Some(t) = m.tex.as_mut() {
                        for k in new.set.iter().map(|x| &x.0).chain(new.per.iter().map(|x| &x.0)) {
                            t.set.retain(|x| &x.0 != k);
                            t.per.retain(|x| &x.0 != k);
                        }
                        t.set.extend(new.set);
                        t.per.extend(new.per);
                    }
                    let tag_filter = kw.get("faces").or_else(|| kw.get("tag")).map(|v| v.as_str(&ctx)).transpose()?;
                    mesh.assign_material(m, tag_filter);
                    return Ok(mesh);
                }
                if name_only {
                    let tag_filter = kw.get("faces").or_else(|| kw.get("tag")).map(|v| v.as_str(&ctx)).transpose()?;
                    let known = self.named_mats.get(&mname).or_else(|| self.scene.materials().filter(|m| m.name == mname).last()).cloned();
                    if let Some(m) = known {
                        mesh.assign_material(m, tag_filter);
                        return Ok(mesh);
                    }
                    if self.mat_warned.insert(mname.clone()) {
                        self.scene.push_warning(format!("{ctx}: mat '{mname}' has no definition; using default (define it once with mat(\"{mname}\", color=..., ...) before reusing it by name)"));
                    }
                }
                // With tex=, a list of colours gives one per instance (the .ftex input `color`);
                // the flat colour (builds without textures) is the first one.
                let colors: Option<Vec<[f32; 4]>> = match kw.get("color").or_else(|| pos.get(1)) {
                    Some(Val::List(items)) if textured && !items.is_empty() && items.iter().all(|x| matches!(x, Val::List(_))) => {
                        let c = format!("{ctx}: color=[...] (one colour per instance)");
                        Some(items.iter().map(|x| x.as_rgba(&c)).collect::<Result<_, _>>()?)
                    }
                    Some(cv) => Some(vec![cv.as_rgba(&ctx)?]),
                    None => None,
                };
                let mut rgba = colors.as_ref().map_or([0.78, 0.80, 0.84, 1.0], |c| c[0]);
                let metallic = kw.get("metallic").or_else(|| kw.get("m")).or_else(|| pos.get(2)).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0) as f32;
                let roughness = kw.get("roughness").or_else(|| kw.get("r")).or_else(|| pos.get(3)).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.5) as f32;
                if let Some(av) = kw.get("alpha").or_else(|| kw.get("opacity")).or_else(|| kw.get("a")).or_else(|| pos.get(4)) {
                    rgba[3] = av.as_num(&ctx)? as f32;
                }
                rgba = [
                    rgba[0].clamp(0.0, 1.0),
                    rgba[1].clamp(0.0, 1.0),
                    rgba[2].clamp(0.0, 1.0),
                    rgba[3].clamp(0.0, 1.0),
                ];
                // emissive above 1 (a light brighter than white): its largest channel becomes
                // the strength (KHR_materials_emissive_strength), the colour keeps its hue
                let mut emissive_boost = 1.0f32;
                let emissive = if let Some(ev) = kw.get("emissive") {
                    let v = ev.as_vec3(&ctx)?;
                    let e = [(v.x as f32).max(0.0), (v.y as f32).max(0.0), (v.z as f32).max(0.0)];
                    let top = e[0].max(e[1]).max(e[2]);
                    if top > 1.0 && top.is_finite() {
                        emissive_boost = top;
                        [e[0] / top, e[1] / top, e[2] / top]
                    } else {
                        [e[0].min(1.0), e[1].min(1.0), e[2].min(1.0)]
                    }
                } else {
                    [0.0, 0.0, 0.0]
                };
                let emissive_strength = kw
                    .get("emissive_strength")
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(1.0) as f32
                    * emissive_boost;
                let transmission = kw
                    .get("transmission")
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(0.0) as f32;
                let ior = kw
                    .get("ior")
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(1.5) as f32;
                let double_sided = kw
                    .get("double_sided")
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(false);
                let tag_filter = kw.get("faces").or_else(|| kw.get("tag")).map(|v| v.as_str(&ctx)).transpose()?;
                let tex = if textured {
                    let regular = allowed_pipe_kwargs(op_name).unwrap_or(&[]);
                    let tuples = std::mem::take(&mut self.tuple_kw);
                    Some(Box::new(parse_tex_ref(&kw, regular, &tuples, colors.as_deref(), self.scene.unit.meters_per_unit(), &ctx)?))
                } else {
                    None
                };
                // a glow over a bright base renders pastel: the lit base and its highlight
                // push the colour past white in the tone curve (lava reads salmon)
                let glow = emissive.iter().cloned().fold(0.0f32, f32::max) * emissive_strength;
                let base_lum = 0.2126 * rgba[0] + 0.7152 * rgba[1] + 0.0722 * rgba[2];
                if glow > 0.3 && base_lum > 0.25 && self.mat_warned.insert(format!("glow:{mname}")) {
                    self.scene.push_warning(format!("{ctx}: mat '{mname}' glows over a bright base: it renders washed out (salmon, pastel); for a vivid glow give it a dark color= (e.g. \"#301000\"), roughness=1 and emissive at most 1"));
                }
                let mat = sculta_core::Material {
                    name: mname,
                    color: rgba,
                    metallic: metallic.clamp(0.0, 1.0),
                    roughness: roughness.clamp(0.0, 1.0),
                    emissive,
                    emissive_strength: emissive_strength.max(0.0),
                    transmission: transmission.clamp(0.0, 1.0),
                    ior: ior.clamp(1.0, 3.0),
                    double_sided,
                    tex,
                };
                if explicit.is_some() && !name_only {
                    let mname = mat.name.clone();
                    if let Some(prev) = self.named_mats.get(&mname) {
                        // same .ftex with other params: the bake shares one atlas, no warning
                        let bare = |m: &sculta_core::Material| {
                            let mut m = m.clone();
                            if let Some(t) = m.tex.as_mut() {
                                t.set.clear();
                                t.per.clear();
                            }
                            m
                        };
                        if prev != &mat && bare(prev) != bare(&mat) && self.mat_warned.insert(mname.clone()) {
                            self.scene.push_warning(format!("{ctx}: mat '{mname}' redefined with different parameters; parts keep the definition they were given, a later mat(\"{mname}\") alone uses the newest (give each variant its own name)"));
                        }
                    }
                    self.named_mats.insert(mname, mat.clone());
                }
                mesh.assign_material(mat, tag_filter);
                Ok(mesh)
            }
            "color" => {
                let mut rgba = if pos.len() == 1 {
                    pos[0].as_rgba(&ctx)?
                } else {
                    let r = pos.first().ok_or(format!("{ctx}: missing r"))?.as_num(&ctx)? as f32;
                    let g = pos.get(1).ok_or(format!("{ctx}: missing g"))?.as_num(&ctx)? as f32;
                    let b = pos.get(2).ok_or(format!("{ctx}: missing b"))?.as_num(&ctx)? as f32;
                    let a = pos.get(3).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(1.0) as f32;
                    [r, g, b, a]
                };
                if let Some(av) = kw.get("alpha").or_else(|| kw.get("opacity")).or_else(|| kw.get("a")) {
                    rgba[3] = av.as_num(&ctx)? as f32;
                }
                rgba = [
                    rgba[0].clamp(0.0, 1.0),
                    rgba[1].clamp(0.0, 1.0),
                    rgba[2].clamp(0.0, 1.0),
                    rgba[3].clamp(0.0, 1.0),
                ];
                let tag_filter = kw.get("faces").or_else(|| kw.get("tag")).map(|v| v.as_str(&ctx)).transpose()?;
                let name = if rgba[3] < 1.0 - 1e-4 {
                    format!("rgba_{:.2}_{:.2}_{:.2}_{:.2}", rgba[0], rgba[1], rgba[2], rgba[3])
                } else {
                    format!("rgb_{:.2}_{:.2}_{:.2}", rgba[0], rgba[1], rgba[2])
                };
                let mat = sculta_core::Material {
                    name,
                    color: rgba,
                    metallic: 0.0,
                    roughness: 0.5,
                    ..Default::default()
                };
                mesh.assign_material(mat, tag_filter);
                Ok(mesh)
            }
            "mirror" => {
                let ax = pos.first().or_else(|| kw.get("axis")).ok_or(format!("{ctx}: missing axis"))?.as_str(&ctx)?
                    .chars().next().ok_or_else(|| format!("{ctx}: invalid axis '' (use x, y, z)"))?;
                let u = kw.get("union").or_else(|| pos.get(1)).map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(true);
                sculta_core::ops::mirror_mesh(&mesh, ax, u, op_id).map_err(|e| format!("{ctx}: {e}"))
            }
            "pattern_linear" | "array" => {
                let cnt = whole_count(kw.get("count").or_else(|| kw.get("n")).or_else(|| pos.first()).ok_or(format!("{ctx}: missing count"))?.as_num(&ctx)?, &ctx)?;
                let step = kw.get("step").or_else(|| pos.get(1)).ok_or(format!("{ctx}: missing step (dx,dy,dz)"))?.as_vec3(&ctx)?;
                let u = kw.get("union").or_else(|| pos.get(2)).map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(true);
                sculta_core::ops::array_linear_bounded(&mesh, cnt, step, u, self.scene.max_faces_per_part, op_id).map_err(|e| format!("{ctx}: {e}"))
            }
            "pattern_radial" | "radial" => {
                let cnt = whole_count(kw.get("count").or_else(|| kw.get("n")).or_else(|| pos.first()).ok_or(format!("{ctx}: missing count"))?.as_num(&ctx)?, &ctx)?;
                let (pos_r, pos_u) = match pos.get(1) {
                    Some(Val::Bool(_)) => (None, pos.get(1)),
                    Some(_) => (pos.get(1), pos.get(2)),
                    None => (None, None),
                };
                let radius = kw.get("r").or_else(|| kw.get("radius")).or(pos_r).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0);
                let axis = axis_letter(kw.get("axis"), &ctx)?;
                let u = kw.get("union").or(pos_u).map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(true);
                sculta_core::ops::array_radial_ex_bounded(&mesh, cnt, radius, axis, u, self.scene.max_faces_per_part, op_id).map_err(|e| format!("{ctx}: {e}"))
            }
            "decimate" | "lod" => {
                let ratio = kw.get("ratio").or_else(|| pos.first()).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.5);
                let target_faces = kw.get("faces").or_else(|| kw.get("target_faces")).map(|v| v.as_num(&ctx)).transpose()?.map(|x| x.max(4.0) as usize);
                sculta_core::ops::decimate_mesh(&mesh, ratio, target_faces, op_id).map_err(|e| format!("{ctx}: {e}"))
            }
            "smooth" => {
                let angle = kw.get("angle").or_else(|| pos.first()).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(35.0);
                let weighted = kw.get("weighted").or_else(|| pos.get(1)).map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(true);
                mesh.smooth_angle_deg = Some(angle.clamp(0.0, 180.0));
                mesh.weighted_normals = weighted;
                Ok(mesh)
            }
            "flat" => {
                mesh.smooth_angle_deg = None;
                mesh.weighted_normals = false;
                Ok(mesh)
            }
            "pinch" => {
                // pinch(at=[points], r, depth, folds=0): hollows pulled in by buttons, rivets, tacks
                let at_v = kw.get("at").or_else(|| pos.first()).ok_or(format!("{ctx}: missing at= (the attachment points)"))?;
                let at = at_v.as_vec3_list(&ctx).or_else(|_| at_v.as_vec3(&ctx).map(|p| vec![p]))?;
                let num = |k: &str, i: usize| kw.get(k).or_else(|| pos.get(i)).map(|v| v.as_num(&ctx)).transpose();
                let r = num("r", 1)?.ok_or(format!("{ctx}: missing r (radius of each hollow)"))?;
                let depth = num("depth", 2)?.ok_or(format!("{ctx}: missing depth"))?;
                let folds = num("folds", 3)?.unwrap_or(0.0).clamp(0.0, 32.0) as u32;
                sculta_core::displace::pinch_mesh(&mesh, &at, r, depth, folds, op_id).map_err(|e| format!("{ctx}: {e}"))
            }
            "displace" => {
                let (m, notes) = displace_op(&mesh, &pos, &kw, &ctx, op_id)?;
                for n in notes {
                    self.scene.push_warning(format!("line {line}: {n}"));
                }
                Ok(m)
            }
            "bulge" => {
                let amount = kw.get("amount").or_else(|| kw.get("amt")).or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing amount (how far the middle swells)"))?.as_num(&ctx)?;
                let faces = kw.get("faces").map(|v| v.as_str(&ctx)).transpose()?.map(|f| {
                    f.split('|').map(|p| sculta_core::FaceSelector::parse_simple(p).map_err(|e| format!("{ctx}: faces: {e}"))).collect::<Result<Vec<_>, _>>()
                }).transpose()?;
                sculta_core::displace::bulge_mesh(&mesh, amount, faces.as_deref(), op_id).map_err(|e| format!("{ctx}: {e}"))
            }
            "allow" => {
                if pos.is_empty() {
                    return Err(format!("{ctx}: name what is intended: allow(\"intersect\", \"shells\", \"thin\", \"floating\", \"gap\")"));
                }
                for v in &pos {
                    mesh.lint_allow |= sculta_core::invariants::lint_allow_bit(v.as_str(&ctx)?).map_err(|e| format!("{ctx}: {e}"))?;
                }
                Ok(mesh)
            }
            "pivot" => {
                let v = kw
                    .get("at")
                    .or_else(|| kw.get("mode"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing pivot (\"origin\", \"center\", \"base\" or (x, y, z))"))?;
                mesh.pivot = Some(match v {
                    Val::List(_) => {
                        let p = v.as_vec3(&ctx)?;
                        sculta_core::Pivot::Point([p.x, p.y, p.z])
                    }
                    _ => sculta_core::Pivot::parse(v.as_str(&ctx)?).map_err(|e| format!("{ctx}: {e}"))?,
                });
                Ok(mesh)
            }
            "solidify" => {
                let t = kw.get("t").or_else(|| kw.get("thickness")).or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing thickness"))?.as_num(&ctx)?;
                let offset = kw.get("offset").or_else(|| pos.get(1)).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(-1.0);
                let open_top = kw.get("open_top").or_else(|| pos.get(2)).map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(false);
                sculta_core::deform::solidify_mesh(&mesh, t, offset, open_top, op_id).map_err(|e| format!("{ctx}: {e}"))
            }
            "deform" => {
                let mode = kw.get("mode").or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing deform mode (bend|twist|taper|curve|lattice)"))?.as_str(&ctx)?;
                // The parameter each positional argument fills, as the arms below read them: the 3rd is
                // the angle for bend and twist and the factor for taper. Any other mode is left unchecked
                // so that deform_simple reports it as unknown.
                let slots: Option<&[&str]> = match mode.to_lowercase().as_str() {
                    "curve" => Some(&["mode", "path", "axis"]),
                    "lattice" => Some(&["mode", "corners"]),
                    "bend" | "twist" => Some(&["mode", "axis", "angle"]),
                    "taper" => Some(&["mode", "axis", "factor"]),
                    _ => None,
                };
                if let Some(slots) = slots {
                    check_positional_slots(pos.len(), slots, &kw, &ctx)?;
                }
                match mode.to_lowercase().as_str() {
                    "curve" => {
                        let path = kw.get("path").or_else(|| pos.get(1))
                            .ok_or(format!("{ctx}: deform('curve') missing path=[(x,y,z),...]"))?.as_vec3_list(&ctx)?;
                        let axis = axis_letter(kw.get("axis").or_else(|| pos.get(2)), &ctx)?;
                        sculta_core::deform::deform_curve(&mesh, &path, axis, op_id).map_err(|e| format!("{ctx}: {e}"))
                    }
                    "lattice" => {
                        let pts = kw.get("corners").or_else(|| pos.get(1))
                            .ok_or(format!("{ctx}: deform('lattice') missing corners=[8 points] or [27 points]"))?.as_vec3_list(&ctx)?;
                        // 8 corners: trilinear; 27 points (3x3x3, x fastest): quadratic, the middles pull
                        if pts.len() == 27 {
                            let p27: [Vec3; 27] = pts.try_into().expect("27 points");
                            return sculta_core::deform::deform_lattice27(&mesh, &p27, op_id).map_err(|e| format!("{ctx}: {e}"));
                        }
                        let corners: [Vec3; 8] = pts.try_into().map_err(|pts: Vec<Vec3>| {
                            format!("{ctx}: deform('lattice') takes 8 corner points or a 3x3x3 lattice of 27, got {}", pts.len())
                        })?;
                        sculta_core::deform::deform_lattice(&mesh, &corners, op_id).map_err(|e| format!("{ctx}: {e}"))
                    }
                    _ => {
                        let axis = axis_letter(kw.get("axis").or_else(|| pos.get(1)), &ctx)?;
                        let angle = kw.get("angle").or_else(|| pos.get(2)).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(45.0);
                        let factor = kw.get("factor").or_else(|| pos.get(2)).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.5);
                        let subdivs = whole_count(kw.get("subdivs").map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0), &ctx)?;
                        sculta_core::deform::deform_simple(&mesh, mode, axis, angle, factor, subdivs, op_id)
                            .map_err(|e| format!("{ctx}: {e}"))
                    }
                }
            }
            "unwrap" | "uv" => {
                let angle = kw.get("angle").or_else(|| pos.first()).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(45.0);
                let margin = kw.get("margin").or_else(|| pos.get(1)).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.01) as f32;
                let stats = sculta_core::uv::unwrap_lscm(&mut mesh, angle, margin).map_err(|e| format!("{ctx}: {e}"))?;
                self.scene.push_note(format!(
                    "uv: charts={} util={:.1}% stretch={:.3} inv={}",
                    stats.charts, stats.utilization * 100.0, stats.mean_stretch, stats.inverted_tris
                ));
                Ok(mesh)
            }
            "vcolor" | "bake_color" => {
                let mut params = sculta_core::ops::VColorParams::default();
                if let Some(cv) = kw.get("color").or_else(|| pos.first()) {
                    params.color = Some(cv.as_rgba(&ctx)?);
                }
                if let Some(lv) = kw.get("low") {
                    params.low = Some(lv.as_rgba(&ctx)?);
                }
                if let Some(hv) = kw.get("high") {
                    params.high = Some(hv.as_rgba(&ctx)?);
                }
                if params.low.is_some() != params.high.is_some() {
                    return Err(format!("{ctx}: gradient requires both low= and high= colors"));
                }
                if let Some(axv) = kw.get("axis") {
                    let s = axv.as_str(&ctx)?;
                    params.axis = match s.to_ascii_lowercase().as_str() {
                        "x" => 0,
                        "y" => 1,
                        "z" => 2,
                        _ => return Err(format!("{ctx}: axis must be x, y, or z (got '{s}')")),
                    };
                }
                if let Some(sv) = kw.get("sun") {
                    params.sun = Some(sv.as_vec3(&ctx)?);
                }
                if let Some(shv) = kw.get("shadow") {
                    params.shadow = Some(shv.as_rgba(&ctx)?);
                }
                if let Some(av) = kw.get("ambient") {
                    params.ambient = av.as_num(&ctx)? as f32;
                }
                if let Some(stv) = kw.get("steps") {
                    params.steps = whole_count(stv.as_num(&ctx)?, &ctx)? as u32;
                }
                if let Some(aov) = kw.get("ao") {
                    params.ao = aov.as_num(&ctx)? as f32;
                }
                if let Some(fv) = kw.get("faces") {
                    let sel_s = fv.as_str(&ctx)?;
                    params.selector = Some(FaceSelector::parse_simple(sel_s).map_err(|e| format!("{ctx}: {e}"))?);
                }
                if let Some(mv) = kw.get("multiply") {
                    params.multiply = mv.as_bool(&ctx)?;
                }
                sculta_core::ops::op_vcolor(&mesh, &params).map_err(|e| format!("{ctx}: {e}"))
            }
            "remesh" => {
                let vs = kw.get("voxel_size").or_else(|| kw.get("size")).or_else(|| pos.first())
                    .map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0);
                sculta_core::remesh::remesh_voxel(&mesh, vs, op_id).map_err(|e| format!("{ctx}: {e}"))
            }
            "bisect" => {
                let n = kw.get("normal").or_else(|| pos.first())
                    .map(|v| v.as_vec3(&ctx)).transpose()?.unwrap_or(Vec3::Z);
                let offset = kw.get("offset").or_else(|| pos.get(1)).map(|v| v.as_num(&ctx)).transpose()?.unwrap_or(0.0);
                let clear_inner = kw.get("clear_inner").or_else(|| pos.get(2)).map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(false);
                sculta_core::remesh::bisect_mesh(&mesh, n, offset, clear_inner, op_id).map_err(|e| format!("{ctx}: {e}"))
            }
            "group" => {
                let path = kw.get("path").or_else(|| kw.get("name")).or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing group path (e.g. | group(\"pavilion/drum\"))"))?.as_str(&ctx)?;
                self.pending_group = Some(path.to_string());
                Ok(mesh)
            }
            _ => Err(format!("{ctx}: unknown pipeline op '{op_name}'{}", unknown_name_hint(op_name, PIPE_OP_NAMES))),
        }
    }
}

pub fn eval_pipe(scene: &mut Scene, src: &str) -> Result<(), String> {
    eval_pipe_typed(scene, src).map_err(|e| e.to_string())
}

pub fn eval_pipe_typed(scene: &mut Scene, src: &str) -> Result<(), crate::LangError> {
    let toks = tokenize(src).map_err(crate::LangError::Message)?;
    let mut vars = HashMap::new();
    for (k, &v) in scene.scalars() {
        vars.insert(k.clone(), Val::Num(v));
    }
    let mut p = Parser {
        toks,
        pos: 0,
        depth: 0,
        stmts: 0,
        comp_steps: 0,
        macro_depth: 0,
        macro_calls: 0,
        scene,
        vars,
        macros: HashMap::new(),
        last_stmt_bare_selector: None,
        pending_group: None,
        stmt_target: None,
        default_allow: 0,
        auto_inst: HashMap::new(),
        bool_read_depth: 0,
        consumed_reads: Vec::new(),
        bulged_reads: Vec::new(),
        refined_reads: Vec::new(),
        assigned_parts: Vec::new(),
        comp_scopes: Vec::new(),
        invariant_err: None,
        tuple_kw: HashSet::new(),
        named_mats: HashMap::new(),
        mat_warned: HashSet::new(),
    };
    p.run().map_err(|msg| p.invariant_err.take().unwrap_or(crate::LangError::Message(msg)))
}

/// `"#rgb"`, `"#rrggbb"` or `"#rrggbbaa"` (sRGB, as written in the .ftex and CSS) to RGBA 0..1.
fn hex_rgba(s: &str) -> Option<[f32; 4]> {
    let h = s.trim().strip_prefix('#')?;
    if !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let d: Vec<u8> = h.chars().filter_map(|c| c.to_digit(16)).map(|x| x as u8).collect();
    let v: Vec<f32> = match d.len() {
        3 => d.iter().map(|&x| (x * 17) as f32 / 255.0).collect(),
        6 | 8 => d.chunks(2).map(|c| (c[0] * 16 + c[1]) as f32 / 255.0).collect(),
        _ => return None,
    };
    Some([v[0], v[1], v[2], v.get(3).copied().unwrap_or(1.0)])
}

#[cfg(test)]
mod tangent_hint_tests {
    use super::tangent_pair_hint;
    use sculta_core::math::{Aabb, Vec3};

    #[test]
    fn names_the_two_bulged_operands_nearest_the_failure() {
        let bb = |a: [f64; 3], b: [f64; 3]| Aabb { min: Vec3::new(a[0], a[1], a[2]), max: Vec3::new(b[0], b[1], b[2]) };
        let reads = vec![
            ("seat".to_string(), bb([-0.4, -0.4, 0.0], [0.4, 0.4, 0.3])),
            ("arm".to_string(), bb([-0.5, -0.4, 0.0], [-0.3, 0.4, 0.6])),
            ("lamp".to_string(), bb([3.0, 3.0, 0.0], [3.2, 3.2, 1.0])),
        ];
        let r = "non-manifold result; at (-0.350, 0.100, 0.300) [3 bad edges]; nudge seam slightly; parts swollen by bulge() meet almost tangent: join the boxes first, then bulge the union (union([...]) | bulge(d))";
        let h = tangent_pair_hint(r, &reads).expect("named");
        assert!(h.contains("union([seat, arm]) | bulge(d)") || h.contains("union([arm, seat]) | bulge(d)"), "{h}");
        assert!(!h.contains("lamp"));
        // one bulged operand only, or no generic hint: left as it is
        assert!(tangent_pair_hint(r, &reads[..1]).is_none());
        assert!(tangent_pair_hint("non-manifold result; at (0, 0, 0)", &reads).is_none());
    }
}

#[cfg(test)]
mod blend_tests {
    use super::{blend_params, placed_copies, Val};
    use sculta_core::math::Vec3;
    use std::collections::HashMap;

    #[test]
    fn every_tool_is_copied_to_every_placement_in_at_order() {
        let a = sculta_core::primitives::make_box(1.0, 1.0, 1.0, 1);
        let b = sculta_core::primitives::make_box(0.5, 0.5, 0.5, 1);
        let pts = [Vec3::new(2.0, 0.0, 0.0), Vec3::new(-3.0, 0.0, 1.0)];
        let out = placed_copies(&[a, b], &pts);
        assert_eq!(out.len(), 4);
        let cx: Vec<f64> = out.iter().map(|m| (m.aabb().min.x + m.aabb().max.x) / 2.0).collect();
        assert_eq!(cx, vec![2.0, 2.0, -3.0, -3.0]);
        assert!((out[1].aabb().size().x - 0.5).abs() < 1e-12, "list order kept within a placement");
        assert!((out[3].aabb().min.z - 0.75).abs() < 1e-12);
        // no at=: one copy of each tool, unmoved
        let one = placed_copies(&out[..1], &[Vec3::ZERO]);
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].aabb().min.x, out[0].aabb().min.x);
    }

    #[test]
    fn blend_params_default_to_the_exact_boolean_and_reject_negatives() {
        let kw = |pairs: &[(&str, f64)]| pairs.iter().map(|(k, v)| (k.to_string(), Val::Num(*v))).collect::<HashMap<_, _>>();
        assert_eq!(blend_params(&kw(&[]), "c").unwrap(), (0.0, 0.0));
        assert_eq!(blend_params(&kw(&[("blend", 0.1), ("voxel", 0.02)]), "c").unwrap(), (0.1, 0.02));
        assert!(blend_params(&kw(&[("blend", -0.1)]), "c").unwrap_err().contains("blend must be a radius >= 0"));
        assert!(blend_params(&kw(&[("blend", f64::NAN)]), "c").is_err());
        assert!(blend_params(&kw(&[("blend", 0.1), ("voxel", -1.0)]), "c").unwrap_err().contains("voxel must be >= 0"));
    }
}
