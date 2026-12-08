//! `tex` feature: procedural textures (`mat(tex=...)`) through the opt-in `sculta-tex` crate.
use sculta_core::Scene;
use std::path::{Path, PathBuf};

/// File policy of `.ftex` sources: `--no-fs` / `--allow-import-dir`, as for `load()`.
#[derive(Clone, Copy)]
pub struct Fs<'a> {
    pub allow: bool,
    pub root: Option<&'a Path>,
}

fn opts(fs: Fs) -> sculta_tex::BakeOpts {
    sculta_tex::BakeOpts { allow_fs: fs.allow, fs_root: fs.root.map(Path::to_path_buf), ..sculta_tex::BakeOpts::default().with_env_max() }
}

/// Every `.ftex` file named by a `mat(tex=)` must exist, `base_dir` being the script's directory
/// (cwd for stdin): the error gives the path as written and the one looked for.
pub fn check_sources(scene: &Scene, base_dir: &Path) -> Result<(), String> {
    for t in scene.materials().filter_map(|m| m.tex.as_deref()) {
        if t.src.contains('=') || !t.src.to_ascii_lowercase().ends_with(".ftex") {
            continue;
        }
        let path = base_dir.join(&t.src);
        if !path.is_file() {
            return Err(format!(
                "tex=\"{}\": file not found at '{}' (.ftex paths are relative to the script's directory, the current one for stdin)",
                t.src,
                path.display()
            ));
        }
    }
    Ok(())
}

/// Bakes the textured materials of the GLB at `path` in place. `Ok(None)` when it has none.
pub fn bake_file(path: &Path, base_dir: &Path, fs: Fs) -> Result<Option<String>, String> {
    let glb = std::fs::read(path).map_err(|e| format!("cannot read '{}': {e}", path.display()))?;
    if !sculta_tex::has_tex(&glb) {
        return Ok(None);
    }
    let (baked, report) = sculta_tex::bake_glb(&glb, base_dir, &opts(fs))?;
    std::fs::write(path, baked).map_err(|e| format!("cannot write '{}': {e}", path.display()))?;
    Ok(Some(report.summary()))
}

/// Textured preview of the scene (or its last part) written to `png`.
pub fn render(scene: &Scene, whole_scene: bool, png: &Path, size: usize, view: &str, base_dir: &Path, fs: Fs) -> Result<(), String> {
    let glb = if whole_scene { scene.export_scene_glb_bytes(true) } else { scene.export_part_glb_bytes(None) }.map_err(|e| e.to_string())?;
    let mut o = opts(fs);
    o.max_size = 1024;
    let (baked, _) = sculta_tex::bake_glb(&glb, base_dir, &o)?;
    // Free camera of the textured preview: `--view cam:ex,ey,ez:tx,ty,tz[:fov]` in script
    // coordinates (Z up, script units), `--view cam-gltf:...` in glTF ones (Y up, metres).
    let cam = if let Some(c) = view.strip_prefix("cam:") {
        Some(sculta_tex::preview::parse_cam_script(c, scene.unit.meters_per_unit() as f32, true)?)
    } else if let Some(c) = view.strip_prefix("cam-gltf:") {
        Some(sculta_tex::preview::parse_cam(c)?)
    } else {
        None
    };
    if let Some(v) = cam {
        let s = size as u32;
        return sculta_tex::preview_png(&baked, png, s, s, v, &sculta_tex::preview::RenderOpts::default());
    }
    let bytes = sculta_tex::preview_view_png(&baked, size as u32, view)?;
    std::fs::write(png, bytes).map_err(|e| format!("cannot write '{}': {e}", png.display()))
}

/// Copy of the scene for image-less formats (STEP, 3MF, OBJ, STL...): every textured material
/// takes the average base colour of its texture instead of its `color=` placeholder.
pub fn flat_scene(scene: &Scene, base_dir: &Path, fs: Fs) -> Result<Scene, String> {
    let mut flat = scene.clone();
    sculta_tex::flatten_colors(&mut flat, base_dir, &opts(fs))?;
    Ok(flat)
}

const USAGE: &str = "sculta tex <file.ftex> [--seeds 1..4 | 1,4,7] [--out DIR] [--size N] [--set name=value]... [--check]\n\
                     sculta tex --spec [more|mesh]   print the .ftex language reference (more: shapes, text, placement; mesh: mesh inputs, looks, layers)\n\
                     sculta tex preview <baked.glb> <out.png> [--size WxH] [--cam ex,ey,ez:tx,ty,tz[:fov] [--unit mm] | --cam-gltf ...] [--ss N] [--exposure EV] [--bg dark|light|env] [--floor on|off]\n\
                     \x20 --cam      eye:target[:fov] in script coordinates (Z up, script units as in the .sculta; unit read from the GLB)\n\
                     \x20 --cam-gltf eye:target[:fov] in glTF coordinates (Y up, metres)\n\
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
    if args.first().map(String::as_str) == Some("preview") {
        return sculta_tex::preview::cli(&args[1..]).map_err(|e| (1, e));
    }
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
                let spec = match args.get(i + 1).map(String::as_str) {
                    Some("more") => sculta_tex::SPEC_MORE,
                    Some("mesh") => sculta_tex::SPEC_MESH,
                    _ => sculta_tex::SPEC,
                };
                println!("{spec}");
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
