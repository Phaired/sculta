//! `--pivot` / `--smooth` export defaults on `sculta eval`.
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

fn run_sculta(args: &[&str], stdin_data: &str) -> (i32, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_sculta"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn sculta binary");
    // On a usage error sculta exits before it reads the script, and the write then meets a closed pipe.
    if let Err(e) = child.stdin.as_mut().expect("test setup").write_all(stdin_data.as_bytes()) {
        assert_eq!(e.kind(), std::io::ErrorKind::BrokenPipe, "{e}");
    }
    let out = child.wait_with_output().expect("test setup");
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stderr).into_owned())
}

fn tmp_glb(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("sculta_cli_flags_{tag}_{}.glb", std::process::id()))
}

fn glb_json(path: &PathBuf) -> serde_json::Value {
    let glb = std::fs::read(path).expect("test setup");
    let _ = std::fs::remove_file(path);
    let len = u32::from_le_bytes([glb[12], glb[13], glb[14], glb[15]]) as usize;
    serde_json::from_slice(&glb[20..20 + len]).expect("test setup")
}

#[test]
fn pivot_flag_sets_the_default_and_scripts_can_override_it() {
    let out = tmp_glb("base");
    let (code, err) = run_sculta(
        &["eval", "--strict", "--scene", "--pivot", "base", "--smooth", "35", "--out", out.to_str().unwrap(), "-"],
        "crate = box(2, 2, 1) | move(0, 0, 3)\n",
    );
    assert_eq!(code, 0, "{err}");
    let json = glb_json(&out);
    assert_eq!(json["nodes"][0]["translation"], serde_json::json!([0.0, 2.5, 0.0]));
    assert_eq!(json["nodes"][0]["extras"]["sculta"]["pivot"], "base");
    assert_eq!(json["asset"]["extras"]["sculta_version"], env!("CARGO_PKG_VERSION"));

    let out = tmp_glb("override");
    let (code, err) = run_sculta(
        &["eval", "--scene", "--pivot", "base", "--out", out.to_str().unwrap(), "-"],
        "pivot(\"origin\")\ncrate = box(2, 2, 1) | move(0, 0, 3)\n",
    );
    assert_eq!(code, 0, "{err}");
    assert!(glb_json(&out)["nodes"][0].get("translation").is_none(), "script pivot(\"origin\") wins over --pivot");
}

#[test]
fn invalid_export_flag_values_exit_2() {
    for args in [
        &["eval", "--pivot", "sideways", "-"][..],
        &["eval", "--pivot"][..],
        &["eval", "--smooth", "-5", "-"][..],
        &["eval", "--smooth", "soft", "-"][..],
    ] {
        let (code, err) = run_sculta(args, "a = box(1, 1, 1)\n");
        assert_eq!(code, 2, "{args:?} should be a usage error: {err}");
    }
}

#[test]
fn scene_export_warns_about_floating_parts_unless_allowed() {
    // the seat floats 5 cm above its legs; the lamp beside rests on the ground and is fine
    let src = "seat = box(0.8, 0.8, 0.2) | move(0, 0, 0.25)\n\
               leg = box(0.05, 0.05, 0.1) | move(0, 0, 0.05)\n\
               lamp = box(0.2, 0.2, 0.5) | move(2, 0, 0.25)\n";
    let out = tmp_glb("floating");
    let (code, err) = run_sculta(&["eval", "--scene", "--out", out.to_str().unwrap(), "-"], src);
    assert_eq!(code, 0, "{err}");
    assert!(
        err.contains("WARN: floating: seat rests on nothing") && err.contains("seat is 50 mm above leg"),
        "{err}"
    );
    assert!(!err.contains("lamp"), "a part on the ground is not floating: {err}");
    let (code, err) =
        run_sculta(&["eval", "--scene", "--allow-floating", "--out", out.to_str().unwrap(), "-"], src);
    assert_eq!(code, 0, "{err}");
    assert!(!err.contains("floating"), "{err}");
    let fixed = src.replace("move(0, 0, 0.25)", "move(0, 0, 0.2)");
    let (code, err) = run_sculta(&["eval", "--scene", "--out", out.to_str().unwrap(), "-"], &fixed);
    assert_eq!(code, 0, "{err}");
    assert!(!err.contains("floating"), "seated on its leg: {err}");
    let _ = std::fs::remove_file(&out);
    let (_, lint) = {
        let o = Command::new(env!("CARGO_BIN_EXE_sculta"))
            .args(["lint", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("spawn");
        let mut o = o;
        o.stdin.take().expect("stdin").write_all(src.as_bytes()).expect("write");
        let r = o.wait_with_output().expect("wait");
        (r.status.code(), String::from_utf8_lossy(&r.stdout).into_owned())
    };
    assert!(lint.contains("[WARN|FLOATING_PART] seat:"), "{lint}");
}

#[test]
fn eval_renders_through_a_camera_frame() {
    let dir = std::env::temp_dir().join(format!("sculta_cli_cam_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("test setup");
    let cam = dir.join("cam.json");
    std::fs::write(&cam, r#"{"eye":[3,-4,2],"target":[0,0,0],"up":[0,0,1],"width":80,"height":60,"fov_y_degrees":40}"#)
        .expect("test setup");
    let png = dir.join("e.png");
    let (code, err) =
        run_sculta(&["eval", "--render", png.to_str().unwrap(), "--camera", cam.to_str().unwrap(), "-"], "b = box(1, 1, 1)\n");
    assert_eq!(code, 0, "{err}");
    let b = std::fs::read(&png).expect("png");
    let be = |o: usize| u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
    assert_eq!((be(16), be(20)), (80, 60), "the camera's frame size");
    let (code, err) = run_sculta(&["eval", "--camera", cam.to_str().unwrap(), "-"], "b = box(1, 1, 1)\n");
    assert_eq!(code, 2);
    assert!(err.contains("--render"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `lint --report-disjoint` prints one contact per line and names each part that touches
/// nothing with its nearest part, instead of one line of every pair.
#[test]
fn report_disjoint_lists_isolated_parts_one_line_each() {
    let src = "sol = box(2, 2, 0.02, z0=-0.02)\na = box(0.4, 0.4, 0.4, z0=0)\nb = box(0.4, 0.4, 0.4, z0=0) | move(0.4, 0, 0)\nc = box(0.2, 0.2, 0.2, z0=0.5) | move(-0.6, 0, 0)\n";
    let mut o = Command::new(env!("CARGO_BIN_EXE_sculta"))
        .args(["lint", "--report-disjoint", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn");
    o.stdin.take().expect("stdin").write_all(src.as_bytes()).expect("write");
    let out = String::from_utf8_lossy(&o.wait_with_output().expect("wait").stdout).to_string();
    assert!(out.contains("contacts: 3 pair(s) + 3 DISJOINT"), "{out}");
    assert!(out.contains("\n  a <-> b: CONTACT"), "{out}");
    assert!(out.contains("isolated: 1 part(s) touch nothing: c (nearest a, 0.3162)"), "{out}");
}
