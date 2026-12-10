//! sculta: Unix-composable headless 3D modeling CLI for AI agents.
//!
//! Usage:
//!   sculta eval [--dialect pipe|compact] [--unit m|cm|mm|um|in|ft] [--strict|--no-strict] [--no-fs] [--allow-import-dir DIR] [--json] [--scene] [--pivot origin|center|base] [--smooth DEG] [--out FILE] [--usd] [--mtlx] [--render PNG] [--draw SVG] [file|-]
//!   sculta render [--scene] [--no-fs] [--allow-import-dir DIR] [--size 512] [--view quad|front|back|right|left|top|iso | --camera FILE] --out preview.png [file|-]
//!   sculta draw [--scene] [--no-fs] [--allow-import-dir DIR] --out blueprint.svg [file|-]
//!   sculta inspect [--unit m|cm|mm|um|in|ft] [--yup|--no-yup] [--json] <file.(glb|obj|stl)>
//!   sculta spec [--dialect pipe|compact] [--topic TOPIC] [--gbnf]
//!   sculta version | --version | -V

use sculta_core::{LintOptions, LintProfile, MeshInvariants, Scene, Unit};
use sculta_lang::{
    eval_script_typed, spec_topic, Dialect, SPEC_COMPACT, SPEC_PIPE, SPEC_PIPE_GBNF,
};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process;

mod camera;

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Write one line to stdout, returning `false` cleanly when a downstream pipe (`head`, `grep -q`, etc.) closes early.
fn write_stdout_line(line: &str) -> bool {
    let mut out = io::stdout().lock();
    match writeln!(out, "{line}").and_then(|()| out.flush()) {
        Ok(()) => true,
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => false,
        Err(e) => {
            eprintln!("ERR: stdout write failed: {e}");
            process::exit(1);
        }
    }
}

fn print_help() {
    write_stdout_line(&format!(
        "sculta {VERSION} — pure-Rust headless 3D polyhedral modeling engine for AI agents\n\
         \n\
         USAGE:\n\
           sculta eval [--scene] [--out FILE] [--usd] [--mtlx] [--render PNG] [--view VIEW] [--camera FILE] [--size 512] [--draw SVG] [--unit UNIT] [--strict|--no-strict] [--no-fs] [--allow-import-dir DIR] [--critique] [--allow-floating] [--profile general|mechanical|print] [--raw-box] [--pivot origin|center|base] [--smooth DEG] [--json|--verdict] [--dialect pipe|compact] [file|-]\n\
           sculta lint [--unit UNIT] [--profile general|mechanical|print] [--strict|--no-strict] [--no-fs] [--allow-import-dir DIR] [--raw-box] [--contact-tolerance LEN] [--report-disjoint] [--json] [--dialect pipe|compact] [file|-]\n\
           sculta render [--scene] [--no-fs] [--allow-import-dir DIR] [--size 512] [--view quad|front|back|right|left|top|iso | --camera FILE] --out preview.png [file|-]\n\
           sculta draw [--scene] [--no-fs] [--allow-import-dir DIR] --out blueprint.svg [file|-]\n\
           sculta inspect [--unit m|cm|mm|um|in|ft] [--yup|--no-yup] [--json] <file.(glb|obj|stl)>\n\
           sculta spec [--dialect pipe|compact] [--topic start|deform|curves|uv|remesh|scene|tex|tex-more|tex-mesh|tex-nature|lang|organic] [--gbnf]"
    ));
    if cfg!(feature = "tex") {
        write_stdout_line("sculta tex <file.ftex> [--seeds 1..4] [--out DIR] [--size N] [--set k=v] [--check] | sculta tex --spec   (feature \"tex\")");
    }
    write_stdout_line(
        "sculta version | --version | -V\n\
           sculta --help\n\
         \n\
         KEY OPTIONS:\n\
           --scene               Export/render/draw ALL named parts together\n\
                                 (without --scene: ONLY the last-modified part, and a WARN names the rest)\n\
           --out, -o FILE        Export mesh (.glb, .obj, .stl, .3mf, .step, .blend)\n\
           --render PNG          Render studio preview PNG (combine with --scene for full assembly)\n\
           --view VIEW           Preview angle: quad|front|back|right|left|top|iso (default: quad)\n\
           --usd, --mtlx         With --out x.glb: also x.usda (whole scene, UsdPreviewSurface) and/or\n\
                                 x_maps/<material>.mtlx (OpenPBR), over the GLB's own baked images\n\
                                 (x_maps/); feature \"tex\"\n\
           --draft               Fast texture bake while iterating: images <=512 px, aa 1\n\
                                 (~10x faster on fur); drop it for the final GLB\n\
           --size PX             Preview PNG size in pixels (default: 512)\n\
           --camera FILE         Render one JSON camera frame (eye, target, up, width, height,\n\
                                 and ortho_height or fov_y_degrees)\n\
           --draw SVG            Emit 3-view orthographic blueprint SVG (combine with --scene for full assembly)\n\
           --unit, -u UNIT       Model unit: m|cm|mm|um|in|ft (default: m)\n\
           --strict/--no-strict  Enforce watertight manifold geometry (default: --strict)\n\
           --critique            Run deterministic craftsmanship lint & assembly contact checks\n\
           --contact-tolerance L Absolute NEAR_GAP window in model units (default: 5e-4 * scene diagonal)\n\
           --report-disjoint     Check every pair (budget 4096): lists parts touching nothing with\n\
                                 their nearest part; --json lists every DISJOINT pair\n\
           --allow-floating      Silence the WARN for parts touching neither the rest nor the ground\n\
                                 (checked on every --scene export/render; for exploded views)\n\
           --json                Emit machine-readable JSON observation to stdout\n\
           --verdict             One short JSON line: ok, line + fix on error, watertight, floating\n\
                                 parts, warnings, texture weight (for agents)\n\
           --pivot MODE          glTF node origin for every part: origin|center|base (default: origin)\n\
           --smooth DEG          Default auto-smooth angle for parts that never call smooth()/flat() (0 = flat)\n\
         \n\
         EXAMPLES:\n\
           sculta eval --scene --out scene.glb --render preview.png scene.sculta\n\
           sculta spec --topic deform     # also: curves, uv, remesh, scene, tex, tex-more, tex-mesh, tex-nature, lang, organic\n\
         \n\
         EXIT CODES:\n\
           0  Success\n\
           1  Script, I/O, or export error\n\
           2  Invalid CLI usage or flag\n\
           3  Strict manifold/invariant check failed",
    );
}

#[cfg(feature = "tex")]
mod tex;

/// Warning of a write without `--scene` on a scene of several objects: what was written, the
/// parts and instance sets left out (first 8 of each), and the same command with `--scene`.
fn dropped_objects_note(scene: &Scene, written: &str, args: &[String]) -> String {
    let last = scene.last_part_name().unwrap_or("last");
    let list = |names: Vec<&str>| {
        let n = names.len();
        let mut s = names.into_iter().take(8).collect::<Vec<_>>().join(", ");
        if n > 8 {
            s.push_str(&format!(", ... {} more", n - 8));
        }
        s
    };
    let parts: Vec<String> = scene.part_names();
    let other: Vec<&str> =
        parts.iter().map(String::as_str).filter(|n| *n != last).collect();
    let sets = scene.instance_set_names();
    let mut left = vec![];
    if !other.is_empty() {
        left.push(format!("{} other part(s) [{}]", other.len(), list(other)));
    }
    if !sets.is_empty() {
        left.push(format!(
            "{} instance(s) in {} set(s) [{}]",
            scene.total_instance_count(),
            sets.len(),
            list(sets)
        ));
    }
    let quote = |a: &String| {
        let plain = |c: char| c.is_ascii_alphanumeric() || "-_./:=,+@%".contains(c);
        if !a.is_empty() && a.chars().all(plain) {
            a.clone()
        } else {
            format!("'{}'", a.replace('\'', "'\\''"))
        }
    };
    let cmd: Vec<String> = args
        .first()
        .map(quote)
        .into_iter()
        .chain(["--scene".to_string()])
        .chain(args.iter().skip(1).map(quote))
        .collect();
    format!(
        "WARN: {written} holds only the last part '{last}' (no --scene); left out: {}. To write the whole scene: sculta {}",
        left.join(" and "),
        cmd.join(" ")
    )
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" || args[0] == "help" {
        print_help();
        return;
    }
    // `sculta spec --help`, `sculta eval --help`: the help, not an unknown-flag error (`tex`
    // has its own)
    if args[0] != "tex" && args[1..].iter().any(|a| a == "--help" || a == "-h") {
        print_help();
        return;
    }

    match args[0].as_str() {
        "version" | "--version" | "-V" => {
            write_stdout_line(&format!("sculta {VERSION}"));
            return;
        }
        "spec" => {
            let mut dialect = Dialect::Pipe;
            let mut gbnf = false;
            let mut topic: Option<String> = None;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--dialect" | "-d" => {
                        if i + 1 >= args.len() {
                            eprintln!("ERR: --dialect requires value (pipe|compact)");
                            process::exit(2);
                        }
                        dialect = Dialect::parse_name(&args[i + 1]).unwrap_or_else(|e| {
                            eprintln!("ERR: {e}");
                            process::exit(2);
                        });
                        i += 2;
                    }
                    "--topic" | "-t" => {
                        if i + 1 >= args.len() {
                            eprintln!("ERR: --topic requires value (start|deform|curves|uv|remesh|scene|tex|tex-more|tex-mesh|tex-nature|lang|organic)");
                            process::exit(2);
                        }
                        topic = Some(args[i + 1].clone());
                        i += 2;
                    }
                    "--gbnf" => {
                        gbnf = true;
                        i += 1;
                    }
                    arg if arg.starts_with('-') => {
                        eprintln!("ERR: unknown flag '{arg}' for `sculta spec`. Run `sculta --help`.");
                        process::exit(2);
                    }
                    arg if topic.is_none() => {
                        topic = Some(arg.to_string());
                        i += 1;
                    }
                    arg => {
                        eprintln!("ERR: unexpected argument '{arg}' for `sculta spec`. Run `sculta --help`.");
                        process::exit(2);
                    }
                }
            }
            if let Some(t) = topic {
                #[cfg(feature = "tex")]
                if t.trim() == "tex-more" {
                    write_stdout_line(sculta_tex::SPEC_MORE);
                    return;
                }
                #[cfg(feature = "tex")]
                if t.trim() == "tex-mesh" {
                    write_stdout_line(sculta_tex::SPEC_MESH);
                    return;
                }
                #[cfg(feature = "tex")]
                if t.trim() == "tex-nature" {
                    write_stdout_line(sculta_tex::SPEC_NATURE);
                    return;
                }
                match spec_topic(&t) {
                    Ok(s) => {
                        write_stdout_line(s);
                    }
                    Err(e) => {
                        eprintln!("ERR: {e}");
                        process::exit(2);
                    }
                }
            } else if gbnf {
                write_stdout_line(SPEC_PIPE_GBNF);
            } else {
                write_stdout_line(match dialect {
                    Dialect::Pipe => SPEC_PIPE,
                    Dialect::Compact => SPEC_COMPACT,
                });
            }
            return;
        }
        "inspect" => {
            let mut unit = Unit::default();
            let mut as_json = false;
            let mut yup: Option<bool> = None;
            let mut mesh_file: Option<String> = None;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--unit" | "-u" => {
                        if i + 1 >= args.len() {
                            eprintln!("ERR: --unit requires value (m|cm|mm|um|in|ft)");
                            process::exit(2);
                        }
                        unit = Unit::parse(&args[i + 1]).unwrap_or_else(|e| {
                            eprintln!("ERR: {e}");
                            process::exit(2);
                        });
                        i += 2;
                    }
                    "--json" => {
                        as_json = true;
                        i += 1;
                    }
                    "--yup" => {
                        yup = Some(true);
                        i += 1;
                    }
                    "--no-yup" => {
                        yup = Some(false);
                        i += 1;
                    }
                    arg if arg.starts_with('-') => {
                        eprintln!("ERR: unknown flag '{arg}' for `sculta inspect`. Run `sculta --help`.");
                        process::exit(2);
                    }
                    arg if mesh_file.is_none() => {
                        mesh_file = Some(arg.to_string());
                        i += 1;
                    }
                    arg => {
                        eprintln!("ERR: unexpected extra argument '{arg}' for `sculta inspect`");
                        process::exit(2);
                    }
                }
            }
            let Some(path_str) = mesh_file else {
                eprintln!("ERR: `sculta inspect` requires a mesh file (.glb, .obj, or .stl)");
                process::exit(2);
            };
            let path = PathBuf::from(&path_str);
            let t0 = std::time::Instant::now();
            let mut scene = Scene::new();
            scene.unit = unit;
            match scene.load_asset_mesh_with_opts(&path_str, yup) {
                Ok(mesh) => {
                    let inv = MeshInvariants::compute(&mesh);
                    let feats = sculta_core::features::extract_features(&mesh);
                    let ms = t0.elapsed().as_secs_f64() * 1000.0;
                    let name = path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("mesh");
                    let text = format!(
                        "OK [{ms:.2}ms]\n{}\n{}",
                        inv.summary_line(name),
                        feats.summary(name, unit)
                    );
                    if as_json {
                        write_stdout_line(
                            &serde_json::json!({
                                "ok": true,
                                "elapsed_ms": ms,
                                "part": name,
                                "unit": unit.symbol(),
                                "invariants": inv,
                                "features": feats,
                                "text": text,
                            })
                            .to_string(),
                        );
                    } else {
                        write_stdout_line(&text);
                    }
                }
                Err(e) => {
                    if as_json {
                        write_stdout_line(&serde_json::json!({ "ok": false, "error": e }).to_string());
                    } else {
                        eprintln!("ERR: {e}");
                    }
                    process::exit(1);
                }
            }
            return;
        }
        #[cfg(feature = "tex")]
        "tex" => process::exit(tex::subcommand(&args[1..])),
        "eval" | "lint" | "render" | "draw" => {}
        other => {
            eprintln!("ERR: unknown subcommand '{other}'. Run `sculta --help`.");
            process::exit(2);
        }
    }

    let is_lint_cmd = args[0] == "lint";
    let is_render_cmd = args[0] == "render";
    let is_draw_cmd = args[0] == "draw";
    let mut dialect = Dialect::Pipe;
    let mut unit: Option<Unit> = None;
    let mut export_settings = sculta_core::ExportSettings::default();
    let mut strict = true;
    let mut draft = false;
    // `--usd` / `--mtlx`: the scene (USD) and its materials (MaterialX) next to the baked GLB.
    let (mut scene_usd, mut scene_mtlx) = (false, false);
    let mut allow_fs_import = true;
    let mut fs_import_root: Option<PathBuf> = None;
    let mut critique = is_lint_cmd;
    let mut lint_profile = LintProfile::General;
    let mut include_raw_box = false;
    let mut contact_tolerance: Option<f64> = None;
    let mut report_disjoint = false;
    let mut as_json = false;
    let mut verdict = false;
    let mut export_scene = false;
    let mut allow_floating = false;
    let mut out_path: Option<PathBuf> = None;
    let mut render_path: Option<PathBuf> = None;
    let mut draw_path: Option<PathBuf> = None;
    let mut render_size: usize = 512;
    let mut render_view: String = "quad".into();
    let mut camera_path = None;
    let mut preset_option = false;
    let mut in_file: Option<String> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--dialect" | "-d" => {
                if i + 1 >= args.len() {
                    eprintln!("ERR: --dialect requires value (pipe|compact)");
                    process::exit(2);
                }
                dialect = Dialect::parse_name(&args[i + 1]).unwrap_or_else(|e| {
                    eprintln!("ERR: {e}");
                    process::exit(2);
                });
                i += 2;
            }
            "--unit" | "-u" => {
                if i + 1 >= args.len() {
                    eprintln!("ERR: --unit requires value (m|cm|mm|um|in|ft)");
                    process::exit(2);
                }
                unit = Some(Unit::parse(&args[i + 1]).unwrap_or_else(|e| {
                    eprintln!("ERR: {e}");
                    process::exit(2);
                }));
                i += 2;
            }
            "--out" | "-o" => {
                if i + 1 >= args.len() {
                    eprintln!("ERR: --out requires path");
                    process::exit(2);
                }
                if is_render_cmd {
                    render_path = Some(PathBuf::from(&args[i + 1]));
                } else if is_draw_cmd {
                    draw_path = Some(PathBuf::from(&args[i + 1]));
                } else {
                    out_path = Some(PathBuf::from(&args[i + 1]));
                }
                i += 2;
            }
            "--render" => {
                if i + 1 >= args.len() {
                    eprintln!("ERR: --render requires PNG path");
                    process::exit(2);
                }
                render_path = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--draw" => {
                if i + 1 >= args.len() {
                    eprintln!("ERR: --draw requires SVG path");
                    process::exit(2);
                }
                draw_path = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            // `render --camera` or `eval --render PNG --camera` (same JSON frame)
            "--camera" if !is_lint_cmd && !is_draw_cmd => {
                camera_path = Some(PathBuf::from(args.get(i + 1).unwrap_or_else(|| {
                    eprintln!("ERR: --camera requires a JSON file");
                    process::exit(2)
                })));
                i += 2;
            }
            "--size" => {
                preset_option = true;
                if i + 1 >= args.len() {
                    eprintln!("ERR: --size requires pixel integer");
                    process::exit(2);
                }
                render_size = args[i + 1].parse().unwrap_or_else(|_| {
                    eprintln!("ERR: invalid --size '{}': expected positive integer", args[i + 1]);
                    process::exit(2);
                });
                if render_size == 0 {
                    eprintln!("ERR: invalid --size '0': expected positive integer");
                    process::exit(2);
                }
                i += 2;
            }
            "--view" => {
                preset_option = true;
                if i + 1 >= args.len() {
                    eprintln!("ERR: --view requires value (quad|front|back|right|left|top|iso)");
                    process::exit(2);
                }
                render_view = args[i + 1].clone();
                i += 2;
            }
            "--strict" => {
                strict = true;
                i += 1;
            }
            "--draft" => {
                draft = true;
                i += 1;
            }
            "--no-strict" => {
                strict = false;
                i += 1;
            }
            "--no-fs" => {
                allow_fs_import = false;
                i += 1;
            }
            "--allow-import-dir" | "--fs-root" => {
                if i + 1 >= args.len() {
                    eprintln!("ERR: {} requires a directory path", args[i]);
                    process::exit(2);
                }
                fs_import_root = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--critique" => {
                critique = true;
                i += 1;
            }
            "--profile" => {
                if i + 1 >= args.len() {
                    eprintln!("ERR: --profile requires value (general|mechanical|print)");
                    process::exit(2);
                }
                lint_profile = LintProfile::parse(&args[i + 1]).unwrap_or_else(|e| {
                    eprintln!("ERR: {e}");
                    process::exit(2);
                });
                critique = true;
                i += 2;
            }
            "--raw-box" => {
                include_raw_box = true;
                i += 1;
            }
            "--contact-tolerance" => {
                if i + 1 >= args.len() {
                    eprintln!("ERR: --contact-tolerance requires a length in model units");
                    process::exit(2);
                }
                match args[i + 1].parse::<f64>() {
                    Ok(t) if t.is_finite() && t > 0.0 => contact_tolerance = Some(t),
                    _ => {
                        eprintln!(
                            "ERR: --contact-tolerance must be a positive finite length (got '{}')",
                            args[i + 1]
                        );
                        process::exit(2);
                    }
                }
                i += 2;
            }
            "--report-disjoint" => {
                report_disjoint = true;
                i += 1;
            }
            "--allow-floating" => {
                allow_floating = true;
                i += 1;
            }
            "--json" => {
                as_json = true;
                i += 1;
            }
            "--verdict" => {
                verdict = true;
                i += 1;
            }
            "--scene" => {
                export_scene = true;
                i += 1;
            }
            "--pivot" => {
                if i + 1 >= args.len() {
                    eprintln!("ERR: --pivot requires value (origin|center|base)");
                    process::exit(2);
                }
                export_settings.pivot = sculta_core::Pivot::parse(&args[i + 1]).unwrap_or_else(|e| {
                    eprintln!("ERR: {e}");
                    process::exit(2);
                });
                i += 2;
            }
            "--smooth" => {
                let deg = args.get(i + 1).and_then(|v| v.parse::<f64>().ok()).filter(|d| d.is_finite() && *d >= 0.0);
                let Some(deg) = deg else {
                    eprintln!("ERR: --smooth requires an angle in degrees (e.g. 35; 0 = flat)");
                    process::exit(2);
                };
                export_settings.smooth_deg = Some(deg.min(180.0));
                i += 2;
            }
            "--usd" | "--mtlx" if !is_render_cmd && !is_draw_cmd => {
                if !cfg!(feature = "tex") {
                    eprintln!("ERR: {} needs a build with feature \"tex\"", args[i]);
                    process::exit(2);
                }
                if args[i] == "--usd" {
                    scene_usd = true;
                } else {
                    scene_mtlx = true;
                }
                i += 1;
            }
            arg if arg.starts_with('-') && arg != "-" => {
                eprintln!("ERR: unknown flag '{arg}'. Run `sculta --help`.");
                process::exit(2);
            }
            arg => {
                if in_file.is_some() {
                    eprintln!("ERR: unexpected extra input file '{arg}' (only one script file is accepted)");
                    process::exit(2);
                }
                in_file = Some(arg.to_string());
                i += 1;
            }
        }
    }

    if (scene_usd || scene_mtlx) && !out_path.as_ref().is_some_and(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("glb"))) {
        eprintln!("ERR: --usd / --mtlx are written from the baked GLB: add --out model.glb (writes model.usda and model_maps/ next to it)");
        process::exit(2);
    }
    #[cfg(not(feature = "tex"))]
    let _ = (scene_usd, scene_mtlx);
    if is_render_cmd && render_path.is_none() {
        eprintln!("ERR: `sculta render` requires `--out preview.png`");
        process::exit(2);
    }
    if camera_path.is_some() && render_path.is_none() {
        eprintln!("ERR: --camera frames a render: add --render preview.png");
        process::exit(2);
    }
    if preset_option && camera_path.is_some() {
        eprintln!("ERR: --camera supplies both view and image dimensions");
        process::exit(2)
    }
    if is_draw_cmd && draw_path.is_none() {
        eprintln!("ERR: `sculta draw` requires `--out blueprint.svg`");
        process::exit(2);
    }
    if let Some(ref png) = render_path {
        require_extension(if is_render_cmd { "--out" } else { "--render" }, png, "png");
    }
    if let Some(ref svg) = draw_path {
        require_extension(if is_draw_cmd { "--out" } else { "--draw" }, svg, "svg");
    }

    let fail_io = |msg: String| -> ! {
        if as_json || verdict {
            write_stdout_line(&err_json(&msg, verdict));
        } else {
            eprintln!("ERR: {msg}");
        }
        process::exit(1);
    };

    let src = match in_file.as_deref() {
        None | Some("-") => {
            let mut buf = String::new();
            if let Err(e) = io::stdin().read_to_string(&mut buf) {
                fail_io(format!("stdin read failed: {e}"));
            }
            buf
        }
        Some(path) => match std::fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) => fail_io(format!("cannot read '{path}': {e}")),
        },
    };
    if verdict {
        if let Some(path) = in_file.as_deref().filter(|p| *p != "-") {
            memo_check(&args, path, &src);
        }
    }

    let mut scene = Scene::new();
    scene.strict_manifold = strict;
    scene.allow_fs_import = allow_fs_import;
    scene.fs_import_root = fs_import_root;
    // Script statements `pivot(...)` / `smooth(...)` override these command-line defaults.
    scene.export_settings = export_settings;
    if let Some(u) = unit {
        scene.unit = u;
    }

    // Directory of the script: `.ftex` paths of `mat(tex=...)` are relative to it.
    #[cfg(feature = "tex")]
    let tex_dir: PathBuf = match in_file.as_deref() {
        None | Some("-") => PathBuf::from("."),
        Some(p) => std::path::Path::new(p).parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(std::path::Path::new(".")).to_path_buf(),
    };

    match eval_script_typed(&mut scene, dialect, &src) {
        Ok(obs) => {
            let textured = scene.has_tex_materials();
            if textured && !cfg!(feature = "tex") {
                eprintln!("tex= ignored: built without feature \"tex\"");
            }
            let total_objs = scene.part_names().len() + scene.total_instance_count();
            let wrote_any = out_path.is_some() || render_path.is_some() || draw_path.is_some();
            // Without --scene only the last part is written: say which objects were left out, last
            // (after the observation, where it is seen), with the command that writes them all.
            let dropped_note = (!export_scene && wrote_any && total_objs > 1).then(|| {
                let written: Vec<String> = [&out_path, &render_path, &draw_path]
                    .into_iter()
                    .flatten()
                    .map(|p| p.display().to_string())
                    .collect();
                dropped_objects_note(&scene, &written.join(", "), &args)
            });
            if export_scene && wrote_any {
                let helpers = scene.consumed_helper_names();
                if !helpers.is_empty() {
                    eprintln!(
                        "NOTE: --scene includes {} consumed helper part(s) [{}]; prefix helpers with '_' or call del() to omit them from multi-part exports.",
                        helpers.len(),
                        helpers.join(", ")
                    );
                }
            }
            let mut floating: Vec<String> = Vec::new();
            if (export_scene && wrote_any || verdict) && !allow_floating {
                let groups = scene.floating_groups(contact_tolerance);
                floating = groups.iter().flat_map(|g| g.parts.iter().cloned()).collect();
                for line in scene.floating_text(&groups).into_iter().filter(|_| !verdict) {
                    eprintln!(
                        "WARN: floating: {line}. Seat it with on()/align(); --allow-floating if the scene is meant exploded."
                    );
                }
            }
            #[cfg_attr(not(feature = "tex"), expect(unused_mut, reason = "only the tex bake sets it"))]
            let mut tex_kb: Option<u64> = None;
            let fail_output = |msg: String| -> ! {
                if as_json || verdict {
                    let line = err_json(&msg, verdict);
                    if verdict {
                        memo_record(&line, 1);
                    }
                    write_stdout_line(&line);
                } else {
                    eprintln!("ERR: {msg}");
                }
                process::exit(1);
            };
            #[cfg(feature = "tex")]
            let tex_root = scene.fs_import_root.clone();
            #[cfg(not(feature = "tex"))]
            let _ = draft; // --draft only changes texture bakes
            #[cfg(feature = "tex")]
            let tex_fs = tex::Fs { allow: allow_fs_import, root: tex_root.as_deref(), draft };
            #[cfg(feature = "tex")]
            if textured && allow_fs_import && tex_root.is_none() && (out_path.is_some() || render_path.is_some() || verdict) {
                if let Err(e) = tex::check_sources(&scene, &tex_dir) {
                    fail_output(format!("tex: {e}"));
                }
                if verdict && out_path.is_none() && render_path.is_none() {
                    if let Err(e) = tex::check_compile(&scene, &tex_dir) {
                        fail_output(format!("tex: {e}"));
                    }
                }
            }
            if let Some(ref out) = out_path {
                #[cfg(feature = "tex")]
                let is_glb = out.extension().is_some_and(|e| e.eq_ignore_ascii_case("glb"));
                // Formats without images get the average colour of each texture (feature `tex`).
                #[cfg(feature = "tex")]
                let flat = if textured && !is_glb {
                    Some(tex::flat_scene(&scene, &tex_dir, tex_fs).unwrap_or_else(|e| fail_output(format!("tex: {e}"))))
                } else {
                    None
                };
                #[cfg(feature = "tex")]
                let src_scene = flat.as_ref().unwrap_or(&scene);
                #[cfg(not(feature = "tex"))]
                let src_scene = &scene;
                if export_scene {
                    if let Err(e) = src_scene.export_scene_path(out) {
                        fail_output(format!("scene export failed: {e}"));
                    }
                } else if let Err(e) = src_scene.export(out, None) {
                    fail_output(format!("export failed: {e}"));
                }
                #[cfg(feature = "tex")]
                if textured && is_glb {
                    match tex::bake_file(out, &tex_dir, tex_fs) {
                        Ok(Some(line)) if verdict => tex_kb = tex_line_kb(&line),
                        Ok(Some(line)) => eprintln!("{line}"),
                        Ok(None) => {}
                        Err(e) => {
                            // Never leave the unbaked GLB behind as if the export had worked.
                            let _ = std::fs::remove_file(out);
                            fail_output(format!("tex: {e}"))
                        }
                    }
                }
                #[cfg(feature = "tex")]
                if scene_usd || scene_mtlx {
                    match tex::scene_files(out, scene_usd, scene_mtlx) {
                        Ok(lines) => lines.iter().for_each(|l| eprintln!("{l}")),
                        Err(e) => fail_output(format!("usd/mtlx: {e}")),
                    }
                }
            }
            #[cfg(feature = "tex")]
            if let Some(png) = render_path.take_if(|_| textured) {
                if let Err(e) = tex::render(&scene, export_scene, &png, render_size, &render_view, camera_path.as_deref(), &tex_dir, tex_fs) {
                    fail_output(format!("render failed: tex: {e}"));
                }
            }
            if let Some(ref png) = render_path {
                let res = if let Some(ref path) = camera_path {
                    camera::render(&scene, export_scene, path, png)
                } else if export_scene {
                    scene.render_preview_scene_view(png, render_size, &render_view)
                } else {
                    scene.render_preview_view(png, None, render_size, &render_view)
                };
                if let Err(e) = res {
                    fail_output(format!("render failed: {e}"));
                }
            }
            if let Some(ref svg) = draw_path {
                let res = if export_scene {
                    scene.export_blueprint_svg_scene(svg)
                } else {
                    scene.export_blueprint_svg(svg, None)
                };
                if let Err(e) = res {
                    fail_output(format!("draw failed: {e}"));
                }
            }
            let lint_report = if critique {
                let mut opts = LintOptions::for_profile(lint_profile);
                opts.include_raw_box = include_raw_box;
                opts.contact_tolerance = contact_tolerance;
                opts.report_disjoint = report_disjoint;
                Some(scene.lint(opts))
            } else {
                None
            };
            if is_lint_cmd {
                let rep = lint_report.expect("is_lint_cmd forces critique = true");
                if as_json {
                    write_stdout_line(
                        &serde_json::to_string(&rep)
                            .expect("LintReport serialization is infallible"),
                    );
                } else {
                    write_stdout_line(&rep.full_text());
                }
            } else if verdict {
                let helpers: Vec<String> = if export_scene && wrote_any {
                    scene.consumed_helper_names().into_iter().map(String::from).collect()
                } else {
                    Vec::new()
                };
                let line = verdict_json(&obs, &floating, &helpers, textured, tex_kb);
                if line.starts_with("{\"ok\":false") || line.contains("\"ok\":false") {
                    memo_record(&line, if strict && !obs.ok { 3 } else { 0 });
                }
                write_stdout_line(&line);
            } else if as_json {
                if let Some(rep) = lint_report {
                    let mut val = serde_json::to_value(&obs)
                        .expect("Observation serialization is infallible");
                    if let Some(obj) = val.as_object_mut() {
                        obj.insert(
                            "lint".into(),
                            serde_json::to_value(&rep)
                                .expect("LintReport serialization is infallible"),
                        );
                    }
                    write_stdout_line(&val.to_string());
                } else {
                    write_stdout_line(
                        &serde_json::to_string(&obs)
                            .expect("Observation serialization is infallible"),
                    );
                }
            } else if write_stdout_line(&obs.text) {
                if let Some(rep) = lint_report {
                    if let Some(crit) = rep.critique_text() {
                        write_stdout_line(&crit);
                    }
                }
            }
            if let Some(note) = dropped_note {
                eprintln!("{note}");
            }
            if strict && !obs.ok {
                process::exit(3);
            }
        }
        Err(e) => {
            let msg = e.to_string();
            if as_json || verdict {
                let line = err_json(&msg, verdict);
                if verdict {
                    memo_record(&line, if strict && e.is_invariant_violation() { 3 } else { 1 });
                }
                write_stdout_line(&line);
            } else {
                eprintln!("ERR: {msg}");
            }
            if strict && e.is_invariant_violation() {
                process::exit(3);
            }
            process::exit(1);
        }
    }
}

/// `--verdict` on a script file remembers its last failure, keyed by the binary, the arguments,
/// the script and the input files beside it (`.sculta`, `.ftex`, `.obj`, `.stl`): the same run
/// again answers at once with that failure and `"same_as_last": true` instead of evaluating it.
struct VerdictMemo {
    path: PathBuf,
    key: u64,
}

static VERDICT_MEMO: std::sync::OnceLock<VerdictMemo> = std::sync::OnceLock::new();

fn memo_key(args: &[String], script: &Path, src: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (VERSION, args, src).hash(&mut h);
    // a rebuilt binary with the same version number is another engine: its answer may differ
    if let Some(m) = std::env::current_exe().ok().and_then(|p| std::fs::metadata(p).ok()) {
        (m.len(), m.modified().ok()).hash(&mut h);
    }
    let dir = script.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut inputs: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| rd.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    inputs.retain(|p| p.extension().and_then(|e| e.to_str()).is_some_and(|e| matches!(e, "sculta" | "ftex" | "obj" | "stl")));
    inputs.sort();
    for p in inputs {
        (p.file_name(), std::fs::read(&p).unwrap_or_default()).hash(&mut h);
    }
    h.finish()
}

/// Replays the remembered failure when nothing changed since it (and exits), else forgets it.
fn memo_check(args: &[String], script: &str, src: &str) {
    use std::hash::{Hash, Hasher};
    let path = Path::new(script);
    let full = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut h = std::collections::hash_map::DefaultHasher::new();
    full.hash(&mut h);
    let memo = std::env::temp_dir().join(format!("sculta_verdict_{:016x}.txt", h.finish()));
    let key = memo_key(args, path, src);
    if let Ok(text) = std::fs::read_to_string(&memo) {
        let mut lines = text.splitn(3, '\n');
        let (k, code, line) = (lines.next(), lines.next(), lines.next());
        if k == Some(key.to_string().as_str()) {
            if let (Some(code), Some(Ok(mut v))) = (code.and_then(|c| c.parse::<i32>().ok()), line.map(serde_json::from_str::<serde_json::Value>)) {
                v["same_as_last"] = true.into();
                v["note"] = "same script and input files as the last failed run: change something before running it again".into();
                write_stdout_line(&v.to_string());
                process::exit(code);
            }
        }
        let _ = std::fs::remove_file(&memo);
    }
    let _ = VERDICT_MEMO.set(VerdictMemo { path: memo, key });
}

/// Remembers a `--verdict` failure line and the exit code it ends with.
fn memo_record(line: &str, code: i32) {
    if let Some(m) = VERDICT_MEMO.get() {
        let _ = std::fs::write(&m.path, format!("{}\n{code}\n{line}", m.key));
    }
}

/// `--verdict` failure: one short JSON line with the line number and, when the message names
/// one, the fix (`use ...`).
fn err_json(msg: &str, verdict: bool) -> String {
    if !verdict {
        return serde_json::json!({ "ok": false, "error": msg }).to_string();
    }
    let line = msg.strip_prefix("line ").and_then(|r| r.split(':').next()).and_then(|n| n.parse::<u64>().ok());
    let fix = msg.find("use ").map(|i| {
        let f = &msg[i..];
        // drop a closing parenthesis that belongs to the message, not to the fix
        let open = f.matches('(').count();
        if f.ends_with(')') && f.matches(')').count() > open { f[..f.len() - 1].to_string() } else { f.to_string() }
    });
    let mut v = serde_json::json!({ "ok": false, "error": msg });
    if let Some(l) = line {
        v["line"] = l.into();
    }
    if let Some(f) = fix {
        v["fix"] = f.into();
    }
    v.to_string()
}

/// `--verdict` success: one short JSON line instead of the per-part observation: ok, part
/// count, parts that are not watertight, floating parts, operands --scene writes twice, warnings,
/// and the baked texture weight.
fn verdict_json(
    obs: &sculta_core::Observation,
    floating: &[String],
    helpers: &[String],
    textured: bool,
    tex_kb: Option<u64>,
) -> String {
    let leaky: Vec<&str> = obs.parts.iter().filter(|(_, p)| !p.watertight).map(|(n, _)| n.as_str()).collect();
    let warn: Vec<String> = obs.warnings.iter().take(3).map(|w| w.chars().take(160).collect()).collect();
    let mut v = serde_json::json!({
        "ok": obs.ok && leaky.is_empty(),
        "parts": obs.parts.len(),
        "watertight": leaky.is_empty(),
    });
    if !leaky.is_empty() {
        v["leaky"] = leaky.into();
    }
    if !floating.is_empty() {
        v["floating"] = floating.into();
    }
    // parts already inside another (a boolean's operands) that --scene writes a second time
    if !helpers.is_empty() {
        v["exported_twice"] = helpers.into();
        v["exported_twice_fix"] = "name them with a leading '_' or del() them".into();
    }
    if !warn.is_empty() {
        v["warn"] = warn.into();
        if obs.warnings.len() > 3 {
            v["warn_more"] = (obs.warnings.len() - 3).into();
        }
    }
    if textured {
        v["tex"] = match tex_kb {
            Some(kb) => serde_json::json!({ "ok": true, "kb": kb }),
            None => serde_json::json!({ "ok": true }),
        };
    }
    v.to_string()
}

/// Weight in KB from the bake summary line (`tex: N materials baked, 1049 KB, ...`).
#[cfg(feature = "tex")]
fn tex_line_kb(line: &str) -> Option<u64> {
    line.split(", ").find_map(|f| f.strip_suffix(" KB").and_then(|n| n.trim().parse().ok()))
}

/// Exit with a usage error unless `path` ends in `.{ext}` (any case): the render path always
/// gets PNG bytes and the draw path always gets SVG, whatever the file is called.
fn require_extension(flag: &str, path: &Path, ext: &str) {
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) {
        eprintln!("ERR: {flag} expects a .{ext} path (got '{}')", path.display());
        process::exit(2);
    }
}
