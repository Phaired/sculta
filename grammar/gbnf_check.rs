//! Minimal GBNF interpreter for tests (literals, char classes, groups, ? * +, alternation, rule
//! refs, backtracking): enough to check that scripts are derivable from the grammars in this
//! folder. Shared by the sculta-lang and sculta-tex tests through `#[path]`.
#![allow(dead_code, reason = "each test crate uses part of the helper")]
use std::collections::HashMap;

#[derive(Debug, Clone)]
enum G {
    Lit(Vec<char>),
    Class(bool, Vec<(char, char)>),
    Ref(String),
    Seq(Vec<G>),
    Alt(Vec<G>),
    Rep(Box<G>, usize, usize),
}

struct GbnfParser {
    c: Vec<char>,
    i: usize,
}

impl GbnfParser {
    fn ws(&mut self) {
        while self.i < self.c.len() && self.c[self.i].is_whitespace() {
            self.i += 1;
        }
    }
    fn esc(&mut self) -> char {
        let ch = self.c[self.i];
        self.i += 1;
        if ch != '\\' {
            return ch;
        }
        let e = self.c[self.i];
        self.i += 1;
        match e {
            'n' => '\n',
            't' => '\t',
            'r' => '\r',
            other => other,
        }
    }
    fn alt(&mut self) -> G {
        let mut alts = vec![self.seq()];
        loop {
            self.ws();
            if self.i < self.c.len() && self.c[self.i] == '|' {
                self.i += 1;
                alts.push(self.seq());
            } else {
                break;
            }
        }
        if alts.len() == 1 { alts.remove(0) } else { G::Alt(alts) }
    }
    fn seq(&mut self) -> G {
        let mut items = Vec::new();
        loop {
            self.ws();
            if self.i >= self.c.len() || matches!(self.c[self.i], '|' | ')') {
                break;
            }
            let mut item = match self.c[self.i] {
                '"' => {
                    self.i += 1;
                    let mut lit = Vec::new();
                    while self.c[self.i] != '"' {
                        lit.push(self.esc());
                    }
                    self.i += 1;
                    G::Lit(lit)
                }
                '[' => {
                    self.i += 1;
                    let neg = self.c[self.i] == '^';
                    if neg {
                        self.i += 1;
                    }
                    let mut ranges = Vec::new();
                    while self.c[self.i] != ']' {
                        let lo = self.esc();
                        if self.c[self.i] == '-' && self.c[self.i + 1] != ']' {
                            self.i += 1;
                            let hi = self.esc();
                            ranges.push((lo, hi));
                        } else {
                            ranges.push((lo, lo));
                        }
                    }
                    self.i += 1;
                    G::Class(neg, ranges)
                }
                '(' => {
                    self.i += 1;
                    let g = self.alt();
                    self.ws();
                    assert_eq!(self.c[self.i], ')');
                    self.i += 1;
                    g
                }
                _ => {
                    let start = self.i;
                    while self.i < self.c.len() && (self.c[self.i].is_ascii_alphanumeric() || self.c[self.i] == '-' || self.c[self.i] == '_') {
                        self.i += 1;
                    }
                    assert!(self.i > start, "unexpected GBNF char {:?}", self.c[self.i]);
                    G::Ref(self.c[start..self.i].iter().collect())
                }
            };
            while self.i < self.c.len() && matches!(self.c[self.i], '?' | '*' | '+') {
                let (lo, hi) = match self.c[self.i] {
                    '?' => (0, 1),
                    '*' => (0, usize::MAX),
                    _ => (1, usize::MAX),
                };
                self.i += 1;
                item = G::Rep(Box::new(item), lo, hi);
            }
            items.push(item);
        }
        if items.len() == 1 { items.remove(0) } else { G::Seq(items) }
    }
}

pub struct Gbnf {
    rules: HashMap<String, G>,
}

impl Gbnf {
    pub fn parse(src: &str) -> Self {
        // Join continuation lines (rule bodies spanning several lines), drop comment lines.
        let mut defs: Vec<String> = Vec::new();
        for line in src.lines() {
            if line.trim().is_empty() || line.starts_with('#') {
                continue;
            }
            if line.contains("::=") {
                defs.push(line.to_string());
            } else {
                defs.last_mut().expect("rule before continuation").push_str(line);
            }
        }
        let mut rules = HashMap::new();
        for d in defs {
            let (name, body) = d.split_once("::=").expect("rule");
            let mut p = GbnfParser { c: body.chars().collect(), i: 0 };
            let g = p.alt();
            p.ws();
            assert_eq!(p.i, p.c.len(), "trailing GBNF in rule {name}");
            rules.insert(name.trim().to_string(), g);
        }
        Self { rules }
    }

    fn m(&self, g: &G, s: &[char], i: usize, k: &mut dyn FnMut(usize) -> bool) -> bool {
        match g {
            G::Lit(l) => s[i..].starts_with(l) && k(i + l.len()),
            G::Class(neg, ranges) => {
                i < s.len() && (ranges.iter().any(|&(lo, hi)| lo <= s[i] && s[i] <= hi) != *neg) && k(i + 1)
            }
            G::Ref(name) => self.m(&self.rules[name], s, i, k),
            G::Alt(alts) => alts.iter().any(|a| self.m(a, s, i, k)),
            G::Seq(items) => self.seq(items, s, i, k),
            G::Rep(inner, lo, hi) => self.rep(inner, *lo, *hi, s, i, k),
        }
    }
    fn seq(&self, items: &[G], s: &[char], i: usize, k: &mut dyn FnMut(usize) -> bool) -> bool {
        match items.split_first() {
            None => k(i),
            Some((first, rest)) => self.m(first, s, i, &mut |j| self.seq(rest, s, j, k)),
        }
    }
    fn rep(&self, inner: &G, lo: usize, hi: usize, s: &[char], i: usize, k: &mut dyn FnMut(usize) -> bool) -> bool {
        // Greedy with backtracking; an iteration must consume input (no empty loops).
        if hi > 0 && self.m(inner, s, i, &mut |j| j > i && self.rep(inner, lo.saturating_sub(1), hi.saturating_sub(1), s, j, k)) {
            return true;
        }
        lo == 0 && k(i)
    }
    pub fn accepts(&self, src: &str) -> bool {
        let s: Vec<char> = src.chars().collect();
        self.m(&self.rules["root"], &s, 0, &mut |j| j == s.len())
    }

    /// `accepts` on a thread with a large stack: the matcher recurses once per character, so a
    /// whole script needs far more than the default 2 MB test stack.
    pub fn accepts_big(&self, src: &str) -> bool {
        std::thread::scope(|sc| {
            std::thread::Builder::new()
                .stack_size(1 << 30)
                .spawn_scoped(sc, || self.accepts(src))
                .expect("spawn the matcher thread")
                .join()
                .expect("matcher thread panicked")
        })
    }
}

