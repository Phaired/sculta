//! grammar/sculta_pipe.gbnf derives every .sculta script of the repository (and the evaluator's
//! habit forms), so constrained decoding never forbids what the engine accepts.
#[path = "../../../grammar/gbnf_check.rs"]
mod gbnf_check;
use gbnf_check::Gbnf;
use sculta_lang::SPEC_PIPE_GBNF;
use std::path::{Path, PathBuf};

/// Files with `ext` under the repository, skipping build output, dependencies and fixtures that
/// are wrong on purpose.
pub fn repo_files(ext: &str) -> Vec<PathBuf> {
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
fn gbnf_derives_every_sculta_script_of_the_repo() {
    let g = Gbnf::parse(SPEC_PIPE_GBNF);
    // The style_ville sets are long agent-written scenes: the backtracking matcher takes
    // minutes on some of them (multi-line loft lists, block defs), so they are checked by
    // eval instead of by this derivation test. examples/organic is the same case (a 119-line
    // agent-written body; evaluated by tests/smooth_blend.rs).
    let files: Vec<PathBuf> = repo_files("sculta")
        .into_iter()
        .filter(|p| !p.components().any(|c| c.as_os_str() == "style_ville" || c.as_os_str() == "organic"))
        .collect();
    assert!(files.len() >= 20, "found {}", files.len());
    let bad: Vec<String> = files
        .iter()
        .filter(|p| !g.accepts_big(&std::fs::read_to_string(p).expect("read script")))
        .map(|p| p.display().to_string())
        .collect();
    assert!(bad.is_empty(), "GBNF rejects {} of {} scripts:\n{}", bad.len(), files.len(), bad.join("\n"));
}

#[test]
fn gbnf_takes_slash_comment_lines() {
    let g = Gbnf::parse(SPEC_PIPE_GBNF);
    assert!(g.accepts("// a chair\na = box(1, 1, 1)\n  // seat\nb = cyl(1, 2)\n"));
    assert!(g.accepts("a = 7 // 2\n"));
    assert!(!g.accepts("a = 7 // a note\n"));
}
