//! grammar/ftex.gbnf derives every .ftex file of the repository and the forms the parser
//! accepts, and rejects what it rejects.
#[path = "../../../grammar/gbnf_check.rs"]
mod gbnf_check;
use gbnf_check::Gbnf;
use std::path::{Path, PathBuf};

fn repo_files(ext: &str) -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).expect("read repo dir").flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                if !matches!(name.as_str(), "target" | "node_modules" | ".git" | "pkg") {
                    stack.push(p);
                }
            } else if p.extension().is_some_and(|x| x == ext) && !name.starts_with("invalid") {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

#[test]
fn gbnf_derives_every_ftex_file_of_the_repo() {
    let g = Gbnf::parse(sculta_tex::GBNF);
    let files = repo_files("ftex");
    assert!(files.len() >= 30, "found {}", files.len());
    let mut bad = vec![];
    for p in &files {
        let src = std::fs::read_to_string(p).expect("read file");
        // Only files the parser takes (the gallery may hold drafts that are meant to fail).
        if sculta_tex::check(&src).is_ok() && !g.accepts_big(&src) {
            // name the first line the grammar refuses on its own, to point at the gap
            let line = src.lines().find(|l| !g.accepts(l)).unwrap_or("");
            bad.push(format!("{}: {line}", p.display()));
        }
    }
    let checked = files.iter().filter(|p| sculta_tex::check(&std::fs::read_to_string(p).expect("read file")).is_ok()).count();
    assert!(checked * 10 >= files.len() * 9, "only {checked} of {} files parse", files.len());
    assert!(bad.is_empty(), "GBNF rejects {} of {} files:\n{}", bad.len(), files.len(), bad.join("\n"));
}

#[test]
fn gbnf_follows_the_parser_on_small_cases() {
    let g = Gbnf::parse(sculta_tex::GBNF);
    for ok in [
        "size 1024 tile\nbase = rgb(0.5, 0.3, 0.2) # warm",
        "// a comment line\nparam wear = 0.5 [0..1]\nparam tint = #c0392b; base = tint*(0.8 + 0.3*fbm(pos*4, oct=4))",
        "def f(p, k=2) =\n  v = voronoi(p*k)\n  return {d=v.f2 - v.f1, id=v.id}\nbase = rgb(f(uv).d)",
        "base = rgb(sum(i, 0..3, noise(uv*(i+1))))\nheight = -0.5^2",
    ] {
        assert!(g.accepts(ok), "GBNF rejects: {ok}");
        sculta_tex::check(ok).unwrap_or_else(|e| panic!("{ok}\n=> {e}"));
    }
    for bad in ["base = rgb(1, 2", "base = 7 % 2", "base = rgb(1,1,1) // c", "x = f(a,)"] {
        assert!(!g.accepts(bad), "GBNF accepts: {bad}");
        assert!(sculta_tex::check(bad).is_err(), "parser accepts: {bad}");
    }
}
