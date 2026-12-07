//! `tex` feature: procedural textures (`mat(tex=...)`) through the opt-in `sculta-tex` crate.
use sculta_core::Scene;
use std::path::{Path, PathBuf};

fn opts(allow_fs: bool) -> sculta_tex::BakeOpts {
    sculta_tex::BakeOpts { allow_fs, ..sculta_tex::BakeOpts::default() }
}

/// Bakes the textured materials of the GLB at `path` in place. `Ok(None)` when it has none.
pub fn bake_file(path: &Path, base_dir: &Path, allow_fs: bool) -> Result<Option<String>, String> {
    let glb = std::fs::read(path).map_err(|e| format!("cannot read '{}': {e}", path.display()))?;
    if !sculta_tex::has_tex(&glb) {
        return Ok(None);
    }
    let (baked, report) = sculta_tex::bake_glb(&glb, base_dir, &opts(allow_fs))?;
    std::fs::write(path, baked).map_err(|e| format!("cannot write '{}': {e}", path.display()))?;
    Ok(Some(report.summary()))
}

/// Textured preview of the scene (or its last part) written to `png`.
pub fn render(scene: &Scene, whole_scene: bool, png: &Path, size: usize, view: &str, base_dir: &Path, allow_fs: bool) -> Result<(), String> {
    let glb = if whole_scene { scene.export_scene_glb_bytes(true) } else { scene.export_part_glb_bytes(None) }.map_err(|e| e.to_string())?;
    let mut o = opts(allow_fs);
    o.max_size = 1024;
    let (baked, _) = sculta_tex::bake_glb(&glb, base_dir, &o)?;
    let bytes = sculta_tex::preview_view_png(&baked, size as u32, view)?;
    std::fs::write(png, bytes).map_err(|e| format!("cannot write '{}': {e}", png.display()))
}

const USAGE: &str = "sculta tex <file.ftex> [--seeds 1..4 | 1,4,7] [--out DIR] [--size N] [--set name=value]... [--check]\n\
                     sculta tex --spec          print the .ftex language reference\n\
                     \x20 --check   compile only (errors carry the line number), write nothing\n\
                     \x20 output    <out>/sNN/{base,orm,normal}.png + <out>/contact.png (default out: ./out)";

fn seeds(s: &str) -> Option<Vec<u32>> {
    if let Some((a, b)) = s.split_once("..") {
        let (a, b): (u32, u32) = (a.parse().ok()?, b.parse().ok()?);
        return (a <= b && b - a < 1000).then(|| (a..=b).collect());
    }
    s.split(',').map(|x| x.trim().parse().ok()).collect()
}

/// `sculta tex ...`; `args` = arguments after `tex`. Returns the process exit code.
pub fn subcommand(args: &[String]) -> i32 {
    match run(args) {
        Ok(()) => 0,
        Err((code, msg)) => {
            eprintln!("ERR: {msg}");
            code
        }
    }
}

fn run(args: &[String]) -> Result<(), (i32, String)> {
    let usage = |m: &str| (2, format!("{m}\n{USAGE}"));
    let (mut file, mut sd, mut out, mut size, mut check) = (None, vec![1u32], PathBuf::from("out"), 0u32, false);
    let mut set: Vec<(String, sculta_tex::Value)> = vec![];
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        let mut val = || {
            i += 1;
            args.get(i).cloned().ok_or_else(|| usage(&format!("{a} requires a value")))
        };
        match a {
            "--spec" => {
                println!("{}", sculta_tex::SPEC);
                return Ok(());
            }
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(());
            }
            "--seeds" | "--seed" => sd = seeds(&val()?).filter(|s| !s.is_empty()).ok_or_else(|| usage("--seeds expects e.g. 1..10 or 1,4,7"))?,
            "--out" | "-o" => out = PathBuf::from(val()?),
            "--size" => size = val()?.parse().ok().filter(|n| (16..=8192).contains(n)).ok_or_else(|| usage("--size expects 16..8192"))?,
            "--set" => {
                let v = val()?;
                let (k, x) = v.split_once('=').ok_or_else(|| usage("--set expects name=value"))?;
                set.push((k.trim().to_string(), sculta_tex::Value::Str(x.trim().to_string())));
            }
            "--check" => check = true,
            _ if a.starts_with('-') => return Err(usage(&format!("unknown flag '{a}'"))),
            _ => file = Some(a.to_string()),
        }
        i += 1;
    }
    let file = file.ok_or_else(|| usage("missing .ftex file"))?;
    let src = std::fs::read_to_string(&file).map_err(|e| (1, format!("cannot read '{file}': {e}")))?;
    let info = sculta_tex::check_with(&src, sd[0], &set).map_err(|e| (1, format!("{file}: {e}")))?;
    if check {
        println!("OK {file}: {info}");
        return Ok(());
    }
    for l in sculta_tex::write_textures(&src, &sd, &set, size, &out).map_err(|e| (1, format!("{file}: {e}")))? {
        println!("{l}");
    }
    Ok(())
}
