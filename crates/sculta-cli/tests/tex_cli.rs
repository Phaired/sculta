//! Procedural textures through the CLI: baked with feature `tex`, one warning line without.
use std::path::{Path, PathBuf};
use std::process::Command;

const SCRIPT: &str = r#"plank = box(2, 0.2, 0.02) | mat("wood", tex="size 64 tile\nbase = rgb(0.5,0.3,0.1)*(0.8+0.4*fbm(pos*4))")"#;

fn tmp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sculta_tex_cli_{}_{name}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn sculta(dir: &Path, args: &[&str]) -> (bool, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_sculta")).current_dir(dir).args(args).output().expect("run sculta");
    (out.status.success(), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

#[cfg(feature = "tex")]
fn glb_json(path: &Path) -> serde_json::Value {
    let glb = std::fs::read(path).expect("read glb");
    assert_eq!(&glb[0..4], b"glTF");
    let n = u32::from_le_bytes([glb[12], glb[13], glb[14], glb[15]]) as usize;
    serde_json::from_slice(&glb[20..20 + n]).expect("GLB JSON chunk")
}

#[cfg(feature = "tex")]
#[test]
fn eval_bakes_textures_into_the_glb() {
    let dir = tmp("bake");
    std::fs::write(dir.join("plank.sculta"), SCRIPT).expect("write script");
    let (ok, _, err) = sculta(&dir, &["eval", "--out", "plank.glb", "--render", "plank.png", "plank.sculta"]);
    assert!(ok, "{err}");
    assert!(err.contains("tex: 1 material baked"), "{err}");
    let j = glb_json(&dir.join("plank.glb"));
    assert_eq!(j["images"].as_array().map(Vec::len), Some(3), "{j}");
    let at = &j["meshes"][0]["primitives"][0]["attributes"];
    assert!(at["TEXCOORD_0"].is_u64() && at["TANGENT"].is_u64(), "{at}");
    assert!(at.get("_INST").is_none() && !j.to_string().contains("sculta_tex"), "{j}");
    assert_eq!(j["samplers"][0]["wrapS"].as_u64(), Some(10497), "tileable texture repeats");
    assert!(j["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"]["index"].is_u64());
    let png = std::fs::read(dir.join("plank.png")).expect("textured render");
    assert_eq!(&png[1..4], b"PNG");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(feature = "tex")]
#[test]
fn eval_resolves_ftex_files_and_per_instance_params() {
    let dir = tmp("files");
    std::fs::create_dir_all(dir.join("sub")).expect("sub dir");
    std::fs::write(dir.join("sub/case.ftex"), "size 64\nparam teinte = #888888\nparam label = \"0\"\nbase = mix(teinte, rgb(1), text(label, size=0.5))\n").expect("write ftex");
    std::fs::write(
        dir.join("sub/row.sculta"),
        "units(\"mm\")\n_seg = box(10, 10, 4)\nrow = box(40, 12, 2) | add(_seg, at=[(-12, 0, 3), (0, 0, 3), (12, 0, 3)])\n  | mat(\"case\", tex=\"case.ftex\", teinte=[\"#1a1a1a\", \"#b3121b\"], label=[0, 32, 15])\n",
    )
    .expect("write script");
    // Run from another directory: the .ftex path is relative to the script.
    let (ok, _, err) = sculta(&dir, &["eval", "--out", "row.glb", "sub/row.sculta"]);
    assert!(ok, "{err}");
    assert!(err.contains("3 variants"), "one variant per (teinte, label) combination: {err}");
    let j = glb_json(&dir.join("row.glb"));
    assert_eq!(j["images"].as_array().map(Vec::len), Some(3));
    // --no-fs forbids .ftex files, with a clear error and exit code 1.
    let (ok, _, err) = sculta(&dir, &["eval", "--no-fs", "--out", "row2.glb", "sub/row.sculta"]);
    assert!(!ok && err.contains("file access is disabled"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(feature = "tex")]
#[test]
fn tex_subcommand_checks_renders_and_prints_the_spec() {
    let dir = tmp("sub");
    std::fs::write(dir.join("a.ftex"), "size 32 tile\nparam usure = 0.5 [0..1]\nbase = rgb(0.5)*(1-usure*fbm(pos*4))\n").expect("write ftex");
    let (ok, out, err) = sculta(&dir, &["tex", "a.ftex", "--check"]);
    assert!(ok && out.contains("OK a.ftex") && out.contains("param usure"), "{out}{err}");
    let (ok, out, err) = sculta(&dir, &["tex", "a.ftex", "--seeds", "1..2", "--out", "o", "--set", "usure=0.9", "--size", "16"]);
    assert!(ok, "{out}{err}");
    assert!(dir.join("o/s01/base.png").exists() && dir.join("o/s02/normal.png").exists() && dir.join("o/contact.png").exists());
    std::fs::write(dir.join("bad.ftex"), "base = fmb(pos)\n").expect("write ftex");
    let (ok, _, err) = sculta(&dir, &["tex", "bad.ftex", "--check"]);
    assert!(!ok && err.contains("fbm"), "{err}");
    let (ok, out, _) = sculta(&dir, &["tex", "--spec"]);
    assert!(ok && out.contains(".ftex") && out.contains("voronoi"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(not(feature = "tex"))]
#[test]
fn eval_warns_once_without_the_feature() {
    let dir = tmp("nofeat");
    std::fs::write(dir.join("plank.sculta"), SCRIPT).expect("write script");
    let (ok, _, err) = sculta(&dir, &["eval", "--out", "plank.glb", "plank.sculta"]);
    assert!(ok, "{err}");
    assert_eq!(err.matches("tex= ignored: built without feature \"tex\"").count(), 1, "{err}");
    assert!(dir.join("plank.glb").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(feature = "tex")]
#[test]
fn image_less_exports_use_the_average_texture_colour() {
    let dir = tmp("flat");
    let colour = |script: &str, name: &str| {
        std::fs::write(dir.join(format!("{name}.sculta")), script).expect("write script");
        let (ok, _, err) = sculta(&dir, &["eval", "--out", &format!("{name}.step"), &format!("{name}.sculta")]);
        assert!(ok, "{err}");
        let step = std::fs::read_to_string(dir.join(format!("{name}.step"))).expect("read step");
        step.lines().find(|l| l.contains("COLOUR_RGB")).map(|l| l.split_once('=').map_or("", |(_, r)| r).to_string()).expect("COLOUR_RGB")
    };
    let tex = colour(r#"p = box(2, 0.2, 0.02) | mat("wood", color=(1,0,0), tex="size 16\nbase = rgb(0.2,0.4,0.6)")"#, "tex");
    let flat = colour(r#"p = box(2, 0.2, 0.02) | mat("wood", color=(0.2,0.4,0.6))"#, "flat");
    let rgb = |s: &str| s.trim_end_matches(");").split(',').skip(1).map(|v| v.parse::<f64>().expect("float")).collect::<Vec<_>>();
    assert!(rgb(&tex).iter().zip(rgb(&flat)).all(|(a, b)| (a - b).abs() < 0.01), "{tex} vs {flat}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(feature = "tex")]
#[test]
fn ftex_files_honour_allow_import_dir() {
    let dir = tmp("root");
    std::fs::create_dir_all(dir.join("proj")).expect("proj dir");
    std::fs::write(dir.join("shared.ftex"), "size 16\nbase = rgb(0.5)\n").expect("write ftex");
    std::fs::write(dir.join("proj/p.sculta"), r#"p = box(1, 1, 1) | mat("m", tex="../shared.ftex")"#).expect("write script");
    let proj = dir.join("proj");
    let (ok, _, err) = sculta(&dir, &["eval", "--allow-import-dir", proj.to_str().expect("utf8"), "--out", "a.glb", "proj/p.sculta"]);
    assert!(!ok && err.contains("escapes allowed directory"), "{err}");
    let (ok, _, err) = sculta(&dir, &["eval", "--allow-import-dir", dir.to_str().expect("utf8"), "--out", "b.glb", "proj/p.sculta"]);
    assert!(ok, "{err}");
    // Inline sources need no file access.
    std::fs::write(dir.join("inline.sculta"), SCRIPT).expect("write script");
    let (ok, _, err) = sculta(&dir, &["eval", "--no-fs", "--out", "c.step", "inline.sculta"]);
    assert!(ok, "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(feature = "tex")]
#[test]
fn preview_cam_takes_script_coordinates() {
    // mm script: --cam in script coordinates (Z up, mm) = --cam-gltf (Y up, m) with (x, z, -y)/1000
    let dir = tmp("cam");
    let script = format!("units(\"mm\")\n{}", SCRIPT.replace("box(2, 0.2, 0.02)", "box(2000, 200, 20)"));
    std::fs::write(dir.join("p.sculta"), script).expect("write script");
    let (ok, _, err) = sculta(&dir, &["eval", "--out", "p.glb", "p.sculta"]);
    assert!(ok, "{err}");
    assert_eq!(glb_json(&dir.join("p.glb"))["asset"]["extras"]["sculta_unit"], "mm");
    let shot = |cam: &[&str], png: &str| {
        let mut a = vec!["tex", "preview", "p.glb", png, "--size", "64x48"];
        a.extend(cam);
        let (ok, _, err) = sculta(&dir, &a);
        assert!(ok, "{err}");
        std::fs::read(dir.join(png)).expect("png")
    };
    let script_cam = shot(&["--cam", "500,-1500,800:0,0,0:40"], "a.png");
    assert_eq!(script_cam, shot(&["--cam-gltf", "0.5,0.8,1.5:0,0,0:40"], "b.png"));
    // the same numbers in metres would put the camera 1000x farther: another image
    assert_ne!(script_cam, shot(&["--cam", "500,-1500,800:0,0,0:40", "--unit", "m"], "c.png"));
    let (ok, _, err) = sculta(&dir, &["eval", "--render", "d.png", "--size", "64", "--view", "cam:500,-1500,800:0,0,0", "p.sculta"]);
    assert!(ok, "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}
