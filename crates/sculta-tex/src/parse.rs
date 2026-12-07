//! Lexeur + parseur du langage .ftex : une affectation par ligne (ou séparées par `;`),
//! `#` commentaires, en-têtes `size N [tile]`, `aa N`, `scale X`, `bump X`.
use std::fmt;

#[derive(Debug, Clone)]
pub struct Error {
    pub line: usize,
    pub msg: String,
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if self.line > 0 {
            write!(f, "ligne {}: {}", self.line, self.msg)
        } else {
            write!(f, "{}", self.msg)
        }
    }
}
impl std::error::Error for Error {}

pub fn err<T>(line: usize, msg: impl Into<String>) -> Result<T, Error> {
    Err(Error {
        line,
        msg: msg.into(),
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Lt,
    Gt,
    Le,
    Ge,
}

#[derive(Debug, Clone)]
pub enum Expr {
    Num(f32),
    /// Couleur littérale (`#c0392b`), sRGB 0..1 comme rgb().
    Col([f32; 3]),
    /// Chaîne littérale (`"17"`), utilisable dans text().
    Str(String),
    Var(String),
    Bin(Op, Box<Expr>, Box<Expr>),
    Neg(Box<Expr>),
    Call(String, Vec<Expr>, Vec<(String, Expr)>),
    Field(Box<Expr>, String),
    /// Intervalle entier `a..b` (b exclu), 2e argument des réductions sum/prod/min/max.
    Range(Box<Expr>, Box<Expr>),
}

/// Fonction utilisateur `def nom(a, b=1) = expr`, développée à chaque appel.
#[derive(Debug, Clone)]
pub struct Def {
    pub line: usize,
    pub name: String,
    /// Paramètres (nom, valeur par défaut).
    pub params: Vec<(String, Option<Expr>)>,
    pub body: Expr,
    /// Nombre d'instructions qui précèdent : visible à partir de `stmts[at]`.
    pub at: usize,
}

#[derive(Debug, Clone)]
pub struct Stmt {
    pub line: usize,
    pub name: String,
    pub expr: Expr,
}

/// Valeur d'un `param` (défaut ou surcharge `--set` / TOML).
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Num(f32),
    Color([f32; 3]),
    Str(String),
}

impl Value {
    /// Texte de la valeur (hex pour une couleur), pour l'affichage et `watch`.
    pub fn text(&self) -> String {
        match self {
            Value::Num(v) => format!("{v}"),
            Value::Color(c) => {
                let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                format!("#{:02x}{:02x}{:02x}", q(c[0]), q(c[1]), q(c[2]))
            }
            Value::Str(s) => s.clone(),
        }
    }
    pub fn kind(&self) -> &'static str {
        match self {
            Value::Num(_) => "num",
            Value::Color(_) => "color",
            Value::Str(_) => "str",
        }
    }
    /// Convertit une surcharge vers le type du param (`self` = valeur par défaut).
    /// Un texte devient nombre ou couleur selon le param ; un nombre devient texte entier.
    pub fn coerce(&self, v: &Value) -> Result<Value, String> {
        match (self, v) {
            (Value::Num(_), Value::Num(_))
            | (Value::Color(_), Value::Color(_))
            | (Value::Str(_), Value::Str(_)) => Ok(v.clone()),
            (Value::Num(_), Value::Str(s)) => s
                .trim()
                .parse::<f32>()
                .ok()
                .filter(|x| x.is_finite())
                .map(Value::Num)
                .ok_or(format!("nombre attendu, reçu '{s}'")),
            (Value::Color(_), Value::Str(s)) => parse_color(s).map(Value::Color).ok_or(format!(
                "couleur attendue (#rrggbb, rgb(r,g,b) ou {}), reçu '{s}'",
                COLORS.iter().map(|c| c.0).collect::<Vec<_>>().join(", ")
            )),
            (Value::Color(_), Value::Num(x)) => Ok(Value::Color([*x; 3])),
            (Value::Str(_), Value::Num(x)) => Ok(Value::Str(if x.fract() == 0.0 {
                format!("{}", *x as i64)
            } else {
                format!("{x}")
            })),
            (Value::Str(_), Value::Color(_)) => Ok(Value::Str(v.text())),
            (Value::Num(_), Value::Color(_)) => Err("nombre attendu, reçu une couleur".into()),
        }
    }
}

/// Couleurs nommées (sRGB 0..1). Une variable du même nom l'emporte.
pub const COLORS: &[(&str, [f32; 3])] = &[
    ("rouge", [0.78, 0.07, 0.1]),
    ("noir", [0.0, 0.0, 0.0]),
    ("blanc", [1.0, 1.0, 1.0]),
    ("vert", [0.05, 0.48, 0.18]),
    ("bleu", [0.1, 0.3, 0.75]),
    ("jaune", [0.95, 0.8, 0.1]),
    ("orange", [0.93, 0.5, 0.1]),
    ("or", [0.83, 0.66, 0.22]),
    ("gris", [0.5, 0.5, 0.5]),
    ("red", [0.78, 0.07, 0.1]),
    ("black", [0.0, 0.0, 0.0]),
    ("white", [1.0, 1.0, 1.0]),
    ("green", [0.05, 0.48, 0.18]),
    ("blue", [0.1, 0.3, 0.75]),
    ("yellow", [0.95, 0.8, 0.1]),
    ("gold", [0.83, 0.66, 0.22]),
    ("gray", [0.5, 0.5, 0.5]),
];

pub fn named_color(s: &str) -> Option<[f32; 3]> {
    COLORS.iter().find(|c| c.0 == s).map(|c| c.1)
}

/// `#rgb` ou `#rrggbb` -> sRGB 0..1 (octet/255, même convention que rgb()).
pub fn parse_hex(s: &str) -> Option<[f32; 3]> {
    let h = s.strip_prefix('#')?;
    if !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let d = |i: usize, n: usize| u8::from_str_radix(&h[i..i + n], 16).ok();
    match h.len() {
        3 => Some([
            d(0, 1)? as f32 * 17.0 / 255.0,
            d(1, 1)? as f32 * 17.0 / 255.0,
            d(2, 1)? as f32 * 17.0 / 255.0,
        ]),
        6 => Some([
            d(0, 2)? as f32 / 255.0,
            d(2, 2)? as f32 / 255.0,
            d(4, 2)? as f32 / 255.0,
        ]),
        _ => None,
    }
}

/// Couleur écrite en texte : `#hex`, nom (`rouge`, `red`…), `rgb(r,g,b)` ou `rgb(gris)`.
pub fn parse_color(s: &str) -> Option<[f32; 3]> {
    let s = s.trim();
    if let Some(c) = parse_hex(s).or_else(|| named_color(s)) {
        return Some(c);
    }
    let inner = s.strip_prefix("rgb(")?.strip_suffix(')')?;
    let v: Vec<f32> = inner
        .split(',')
        .map(|x| x.trim().parse::<f32>().ok())
        .collect::<Option<_>>()?;
    match v[..] {
        [g] => Some([g; 3]),
        [r, g, b] => Some([r, g, b]),
        _ => None,
    }
}

#[derive(Debug, Clone)]
pub struct Param {
    pub name: String,
    /// Valeur par défaut typée (nombre, couleur ou chaîne).
    pub def: Value,
    /// Nombre : valeur et bornes du curseur (0 pour les autres types).
    pub value: f32,
    pub min: f32,
    pub max: f32,
}

#[derive(Debug, Clone)]
pub struct Program {
    pub params: Vec<Param>,
    pub size: u32,
    pub tile: bool,
    pub aa: u32,
    pub scale: f32,
    pub bump: f32,
    pub stmts: Vec<Stmt>,
    pub defs: Vec<Def>,
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f32),
    Col([f32; 3]),
    Str(String),
    Id(String),
    LP,
    RP,
    Comma,
    Eq,
    Plus,
    Minus,
    Star,
    Slash,
    Caret,
    Lt,
    Gt,
    Le,
    Ge,
    Dot,
    DotDot,
}

fn lex(line: usize, s: &str) -> Result<Vec<Tok>, Error> {
    let c: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut out = vec![];
    while i < c.len() {
        let ch = c[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if ch.is_ascii_digit() || (ch == '.' && i + 1 < c.len() && c[i + 1].is_ascii_digit()) {
            let st = i;
            // `0..12` : le nombre s'arrête avant `..`
            while i < c.len()
                && (c[i].is_ascii_digit() || (c[i] == '.' && c.get(i + 1) != Some(&'.')))
            {
                i += 1;
            }
            let t: String = c[st..i].iter().collect();
            let v = t.parse::<f32>().map_err(|_| Error {
                line,
                msg: format!("nombre invalide '{t}'"),
            })?;
            out.push(Tok::Num(v));
            continue;
        }
        if ch.is_alphabetic() || ch == '_' {
            let st = i;
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_') {
                i += 1;
            }
            out.push(Tok::Id(c[st..i].iter().collect()));
            continue;
        }
        if ch == '"' {
            let st = i + 1;
            i = st;
            while i < c.len() && c[i] != '"' {
                i += 1;
            }
            if i >= c.len() {
                return err(line, "guillemet fermant '\"' manquant");
            }
            out.push(Tok::Str(c[st..i].iter().collect()));
            i += 1;
            continue;
        }
        if ch == '#' {
            let st = i;
            i += 1;
            while i < c.len() && c[i].is_ascii_hexdigit() {
                i += 1;
            }
            let t: String = c[st..i].iter().collect();
            match parse_hex(&t) {
                Some(col) => out.push(Tok::Col(col)),
                None => return err(line, format!("couleur invalide '{t}' (#rgb ou #rrggbb)")),
            }
            continue;
        }
        let next = c.get(i + 1).copied();
        let t = match ch {
            '(' => Tok::LP,
            ')' => Tok::RP,
            ',' => Tok::Comma,
            '+' => Tok::Plus,
            '-' => Tok::Minus,
            '*' => Tok::Star,
            '/' => Tok::Slash,
            '^' => Tok::Caret,
            '.' if next == Some('.') => {
                i += 1;
                Tok::DotDot
            }
            '.' => Tok::Dot,
            '=' => Tok::Eq,
            '<' if next == Some('=') => {
                i += 1;
                Tok::Le
            }
            '>' if next == Some('=') => {
                i += 1;
                Tok::Ge
            }
            '<' => Tok::Lt,
            '>' => Tok::Gt,
            _ => return err(line, format!("caractère inattendu '{ch}'")),
        };
        out.push(t);
        i += 1;
    }
    Ok(out)
}

struct P {
    t: Vec<Tok>,
    i: usize,
    line: usize,
}

impl P {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }
    fn eof<T>(&self) -> Result<T, Error> {
        err(self.line, "expression incomplète")
    }
    fn expr(&mut self) -> Result<Expr, Error> {
        let a = self.add()?;
        if self.peek() == Some(&Tok::DotDot) {
            self.i += 1;
            let b = self.add()?;
            return Ok(Expr::Range(Box::new(a), Box::new(b)));
        }
        let op = match self.peek() {
            Some(Tok::Lt) => Op::Lt,
            Some(Tok::Gt) => Op::Gt,
            Some(Tok::Le) => Op::Le,
            Some(Tok::Ge) => Op::Ge,
            _ => return Ok(a),
        };
        self.i += 1;
        let b = self.add()?;
        Ok(Expr::Bin(op, Box::new(a), Box::new(b)))
    }
    fn add(&mut self) -> Result<Expr, Error> {
        let mut a = self.mul()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Plus) => Op::Add,
                Some(Tok::Minus) => Op::Sub,
                _ => return Ok(a),
            };
            self.i += 1;
            let b = self.mul()?;
            a = Expr::Bin(op, Box::new(a), Box::new(b));
        }
    }
    fn mul(&mut self) -> Result<Expr, Error> {
        let mut a = self.unary()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Star) => Op::Mul,
                Some(Tok::Slash) => Op::Div,
                _ => return Ok(a),
            };
            self.i += 1;
            let b = self.unary()?;
            a = Expr::Bin(op, Box::new(a), Box::new(b));
        }
    }
    fn unary(&mut self) -> Result<Expr, Error> {
        if self.peek() == Some(&Tok::Minus) {
            self.i += 1;
            return Ok(Expr::Neg(Box::new(self.unary()?)));
        }
        let b = self.postfix()?;
        if self.peek() == Some(&Tok::Caret) {
            self.i += 1;
            let e = self.unary()?;
            return Ok(Expr::Bin(Op::Pow, Box::new(b), Box::new(e)));
        }
        Ok(b)
    }
    fn postfix(&mut self) -> Result<Expr, Error> {
        let mut e = self.primary()?;
        while self.peek() == Some(&Tok::Dot) {
            self.i += 1;
            match self.t.get(self.i).cloned() {
                Some(Tok::Id(f)) => {
                    self.i += 1;
                    e = Expr::Field(Box::new(e), f);
                }
                _ => return err(self.line, "nom de champ attendu après '.'"),
            }
        }
        Ok(e)
    }
    fn primary(&mut self) -> Result<Expr, Error> {
        let Some(t) = self.t.get(self.i).cloned() else {
            return self.eof();
        };
        self.i += 1;
        match t {
            Tok::Num(v) => Ok(Expr::Num(v)),
            Tok::Col(c) => Ok(Expr::Col(c)),
            Tok::Str(s) => Ok(Expr::Str(s)),
            Tok::Id(n) => {
                if self.peek() == Some(&Tok::LP) {
                    self.i += 1;
                    self.call(n)
                } else {
                    Ok(Expr::Var(n))
                }
            }
            Tok::LP => {
                let e = self.expr()?;
                if self.peek() != Some(&Tok::RP) {
                    return err(self.line, "')' manquante");
                }
                self.i += 1;
                Ok(e)
            }
            t => err(self.line, format!("symbole inattendu {}", show(&t))),
        }
    }
    fn call(&mut self, name: String) -> Result<Expr, Error> {
        let mut pos = vec![];
        let mut named = vec![];
        if self.peek() == Some(&Tok::RP) {
            self.i += 1;
            return Ok(Expr::Call(name, pos, named));
        }
        loop {
            if let (Some(Tok::Id(n)), Some(Tok::Eq)) =
                (self.t.get(self.i).cloned(), self.t.get(self.i + 1))
            {
                self.i += 2;
                named.push((n, self.expr()?));
            } else {
                pos.push(self.expr()?);
            }
            match self.peek() {
                Some(Tok::Comma) => self.i += 1,
                Some(Tok::RP) => {
                    self.i += 1;
                    return Ok(Expr::Call(name, pos, named));
                }
                None => return err(self.line, format!("')' manquante dans l'appel à {name}")),
                Some(t) => {
                    return err(
                        self.line,
                        format!("',' ou ')' attendu dans {name}(...), trouvé {}", show(t)),
                    );
                }
            }
        }
    }
}

fn show(t: &Tok) -> String {
    match t {
        Tok::Num(v) => format!("{v}"),
        Tok::Col(_) => "une couleur".into(),
        Tok::Str(s) => format!("\"{s}\""),
        Tok::Id(s) => format!("'{s}'"),
        Tok::LP => "'('".into(),
        Tok::RP => "')'".into(),
        Tok::Comma => "','".into(),
        Tok::Eq => "'='".into(),
        Tok::Plus => "'+'".into(),
        Tok::Minus => "'-'".into(),
        Tok::Star => "'*'".into(),
        Tok::Slash => "'/'".into(),
        Tok::Caret => "'^'".into(),
        Tok::Lt => "'<'".into(),
        Tok::Gt => "'>'".into(),
        Tok::Le => "'<='".into(),
        Tok::Ge => "'>='".into(),
        Tok::Dot => "'.'".into(),
        Tok::DotDot => "'..'".into(),
    }
}

pub fn parse(src: &str) -> Result<Program, Error> {
    let mut p = Program {
        params: vec![],
        size: 512,
        tile: false,
        aa: 1,
        scale: 1.0,
        bump: 1.0,
        stmts: vec![],
        defs: vec![],
    };
    for (ln, raw) in src.lines().enumerate() {
        let line = ln + 1;
        for part in split_code(raw) {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            if let Some(rest) = part.strip_prefix("param ") {
                let v = param_line(line, rest)?;
                p.stmts.push(Stmt {
                    line,
                    name: v.name.clone(),
                    expr: match &v.def {
                        Value::Num(x) => Expr::Num(*x),
                        Value::Color(c) => Expr::Col(*c),
                        Value::Str(s) => Expr::Str(s.clone()),
                    },
                });
                p.params.push(v);
                continue;
            }
            let toks = lex(line, part)?;
            if let Some(Tok::Id(k)) = toks.first()
                && matches!(k.as_str(), "size" | "aa" | "scale" | "bump" | "tile")
                && toks.get(1) != Some(&Tok::Eq)
            {
                header(&mut p, k, &toks[1..], line)?;
                continue;
            }
            if let (Some(Tok::Id(k)), Some(Tok::Id(_))) = (toks.first(), toks.get(1))
                && k == "def"
            {
                let at = p.stmts.len();
                p.defs.push(def_line(toks, line, at)?);
                continue;
            }
            match (toks.first(), toks.get(1)) {
                (Some(Tok::Id(n)), Some(Tok::Eq)) => {
                    let name = n.clone();
                    let mut ps = P {
                        t: toks,
                        i: 2,
                        line,
                    };
                    let expr = ps.expr()?;
                    if ps.i < ps.t.len() {
                        return err(
                            line,
                            format!("texte en trop après l'expression : {}", show(&ps.t[ps.i])),
                        );
                    }
                    p.stmts.push(Stmt { line, name, expr });
                }
                _ => {
                    return err(
                        line,
                        "attendu `nom = expression` ou un en-tête (size, aa, scale, bump)",
                    );
                }
            }
        }
    }
    Ok(p)
}

/// `def nom(a, b=1) = expression`
fn def_line(toks: Vec<Tok>, line: usize, at: usize) -> Result<Def, Error> {
    let usage = "attendu `def nom(a, b=1) = expression`";
    let Some(Tok::Id(name)) = toks.get(1).cloned() else {
        return err(line, usage);
    };
    if toks.get(2) != Some(&Tok::LP) {
        return err(line, usage);
    }
    let mut ps = P {
        t: toks,
        i: 3,
        line,
    };
    let mut params: Vec<(String, Option<Expr>)> = vec![];
    while ps.peek() != Some(&Tok::RP) {
        let Some(Tok::Id(n)) = ps.peek().cloned() else {
            return err(line, usage);
        };
        ps.i += 1;
        if params.iter().any(|q| q.0 == n) {
            return err(line, format!("def {name} : paramètre '{n}' en double"));
        }
        let d = if ps.peek() == Some(&Tok::Eq) {
            ps.i += 1;
            Some(ps.expr()?)
        } else if params.last().is_some_and(|q| q.1.is_some()) {
            return err(
                line,
                format!("def {name} : '{n}' sans défaut après un paramètre à défaut"),
            );
        } else {
            None
        };
        params.push((n, d));
        match ps.peek() {
            Some(Tok::Comma) => ps.i += 1,
            Some(Tok::RP) => {}
            _ => return err(line, usage),
        }
    }
    ps.i += 1;
    if ps.peek() != Some(&Tok::Eq) {
        return err(line, usage);
    }
    ps.i += 1;
    let body = ps.expr()?;
    if ps.i < ps.t.len() {
        return err(
            line,
            format!("texte en trop après l'expression : {}", show(&ps.t[ps.i])),
        );
    }
    Ok(Def {
        line,
        name,
        params,
        body,
        at,
    })
}

fn header(p: &mut Program, k: &str, rest: &[Tok], line: usize) -> Result<(), Error> {
    let num = |i: usize| -> Result<f32, Error> {
        match rest.get(i) {
            Some(Tok::Num(v)) => Ok(*v),
            _ => err(line, format!("`{k}` attend un nombre")),
        }
    };
    match k {
        "size" => {
            let v = num(0)?;
            if !(16.0..=8192.0).contains(&v) {
                return err(line, "size doit être entre 16 et 8192");
            }
            p.size = v as u32;
            match rest.get(1) {
                None => {}
                Some(Tok::Id(t)) if t == "tile" => p.tile = true,
                Some(t) => {
                    return err(
                        line,
                        format!("après size N, seul `tile` est permis, trouvé {}", show(t)),
                    );
                }
            }
        }
        "tile" => p.tile = true,
        "aa" => p.aa = (num(0)? as u32).clamp(1, 4),
        "scale" => p.scale = num(0)?,
        "bump" => p.bump = num(0)?,
        _ => unreachable!(),
    }
    Ok(())
}

/// Découpe une ligne en instructions (`;`) sans son commentaire, en respectant les chaînes.
/// `#` ouvre une couleur seulement s'il suit un opérateur, `(`, `,` ou `=` et qu'il est
/// suivi d'exactement 3 ou 6 chiffres hexadécimaux ; sinon c'est un commentaire.
fn split_code(raw: &str) -> Vec<String> {
    let c: Vec<char> = raw.chars().collect();
    let mut out = vec![];
    let mut cur = String::new();
    let mut in_str = false;
    let mut prev = ' '; // dernier caractère non blanc hors chaîne
    for (i, &ch) in c.iter().enumerate() {
        if in_str {
            cur.push(ch);
            in_str = ch != '"';
            continue;
        }
        match ch {
            '"' => in_str = true,
            ';' => {
                out.push(std::mem::take(&mut cur));
                prev = ' ';
                continue;
            }
            '#' => {
                let n = c[i + 1..]
                    .iter()
                    .take_while(|x| x.is_ascii_hexdigit())
                    .count();
                let end = c.get(i + 1 + n).copied().unwrap_or(' ');
                let hex = (n == 3 || n == 6)
                    && !(end.is_alphanumeric() || end == '_')
                    && "=(,+-*/^<>".contains(prev);
                if !hex {
                    break;
                }
            }
            _ => {}
        }
        cur.push(ch);
        if !ch.is_whitespace() {
            prev = ch;
        }
    }
    out.push(cur);
    out
}

/// `param nom = valeur [min..max]` (bornes optionnelles, défaut 0..2*valeur ou 0..1),
/// `param nom = #c0392b | rgb(r,g,b) | rouge` (couleur) ou `param nom = "texte"` (chaîne).
fn param_line(line: usize, rest: &str) -> Result<Param, Error> {
    let usage =
        "attendu `param nom = valeur [min..max]`, `param nom = #rrggbb` ou `param nom = \"texte\"`";
    let (name, val) = rest.split_once('=').ok_or(Error {
        line,
        msg: usage.into(),
    })?;
    let name = name.trim().to_string();
    if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
        return err(line, usage);
    }
    let val = val.trim();
    let other = |def: Value| Param {
        name: name.clone(),
        def,
        value: 0.0,
        min: 0.0,
        max: 1.0,
    };
    if let Some(q) = val.strip_prefix('"') {
        return match q.strip_suffix('"') {
            Some(s) if !s.contains('"') => Ok(other(Value::Str(s.to_string()))),
            _ => err(line, format!("param {name} : chaîne mal fermée")),
        };
    }
    if let Some(c) = parse_color(val) {
        return Ok(other(Value::Color(c)));
    }
    if val.starts_with('#') {
        return err(
            line,
            format!("param {name} : couleur invalide '{val}' (#rgb ou #rrggbb)"),
        );
    }
    let (v, range) = match val.split_once('[') {
        Some((v, r)) => (v.trim(), Some(r.trim().trim_end_matches(']'))),
        None => (val, None),
    };
    let num = |t: &str| {
        t.trim().parse::<f32>().map_err(|_| Error {
            line,
            msg: format!("param {name} : nombre invalide '{}'", t.trim()),
        })
    };
    let value = num(v)?;
    let (min, max) = match range {
        Some(r) => {
            let (a, b) = r.split_once("..").ok_or(Error {
                line,
                msg: format!("param {name} : intervalle attendu [min..max]"),
            })?;
            (num(a)?, num(b)?)
        }
        None if value == 0.0 => (0.0, 1.0),
        None => (value.min(0.0) * 2.0, value.max(0.0) * 2.0),
    };
    Ok(Param {
        name,
        def: Value::Num(value),
        value,
        min,
        max,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_colors() {
        assert_eq!(parse_hex("#808080"), Some([128.0 / 255.0; 3]));
        assert_eq!(parse_hex("#f00"), Some([1.0, 0.0, 0.0]));
        assert_eq!(parse_hex("#12345"), None);
        assert_eq!(parse_color("rouge"), parse_color("red"));
        assert_eq!(parse_color("rgb(0.7, 0.1,0.1)"), Some([0.7, 0.1, 0.1]));
        assert_eq!(parse_color("17"), None);
    }

    #[test]
    fn parse_typed_params() {
        let p = parse(
            "param t = #c0392b  # teinte\nparam n = rouge\nparam l = \"1-18 ; #\"\nparam u = 0.3 [0..1]\nbase = mix(#fff, t, u) # fin",
        )
        .unwrap();
        assert_eq!(p.params.len(), 4);
        assert!(matches!(p.params[0].def, Value::Color(c) if (c[0] - 192.0 / 255.0).abs() < 1e-6));
        assert!(matches!(p.params[1].def, Value::Color(_)));
        assert_eq!(p.params[2].def, Value::Str("1-18 ; #".into()));
        assert_eq!(p.params[3].def, Value::Num(0.3));
        assert_eq!(p.stmts.len(), 5);
    }

    #[test]
    fn parse_def_range() {
        let p =
            parse("x = 1\ndef f(a, b=2, c=a*b) = a + b*c\nbase = rgb(sum(i, 0..3, f(i)))").unwrap();
        assert_eq!(p.stmts.len(), 2);
        let d = &p.defs[0];
        assert_eq!((d.name.as_str(), d.at, d.params.len()), ("f", 1, 3));
        assert!(d.params[0].1.is_none() && d.params[2].1.is_some());
        let Expr::Call(_, a, _) = &p.stmts[1].expr else {
            panic!()
        };
        let Expr::Call(n, a, _) = &a[0] else { panic!() };
        assert!(
            n == "sum"
                && matches!(&a[1], Expr::Range(lo, hi)
            if matches!(**lo, Expr::Num(v) if v == 0.0) && matches!(**hi, Expr::Num(v) if v == 3.0))
        );
        // `def` reste un nom de variable possible ; nombres décimaux autour de `..`
        assert!(parse("def = 0.5\nbase = rgb(def + sum(i, 0..2, .5))").is_ok());
        assert!(parse("def f(a, a) = a").is_err());
        assert!(parse("def f(a=1, b) = a").is_err());
        assert!(parse("def f(a) a").is_err());
    }

    #[test]
    fn parse_comments_vs_hex() {
        // `#abc` après une valeur ou en début de ligne reste un commentaire
        let p = parse("#fff commentaire\nbase = rgb(0.5) #abc\nrough = 0.5 # x").unwrap();
        assert_eq!(p.stmts.len(), 2);
    }

    #[test]
    fn value_coerce() {
        let s = Value::Str(String::new());
        assert_eq!(s.coerce(&Value::Num(17.0)), Ok(Value::Str("17".into())));
        assert_eq!(
            s.coerce(&Value::Str("007".into())),
            Ok(Value::Str("007".into()))
        );
        let c = Value::Color([0.0; 3]);
        assert_eq!(
            c.coerce(&Value::Str("#ff0000".into())),
            Ok(Value::Color([1.0, 0.0, 0.0]))
        );
        assert!(c.coerce(&Value::Str("pomme".into())).is_err());
        let n = Value::Num(0.0);
        assert_eq!(n.coerce(&Value::Str("0.25".into())), Ok(Value::Num(0.25)));
        assert!(n.coerce(&Value::Str("abc".into())).is_err());
    }
}
