//! `sculta eval --verdict`: one short JSON line for agents.
use std::io::Write;
use std::process::{Command, Stdio};

fn run(args: &[&str], stdin_data: &str) -> (i32, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_sculta"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn sculta");
    child.stdin.take().expect("stdin").write_all(stdin_data.as_bytes()).expect("write stdin");
    let out = child.wait_with_output().expect("wait for sculta");
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned())
}

fn json(s: &str) -> serde_json::Value {
    assert_eq!(s.trim().lines().count(), 1, "one line: {s}");
    serde_json::from_str(s.trim()).unwrap_or_else(|e| panic!("{e}: {s}"))
}

#[test]
fn verdict_ok_names_floating_parts() {
    let (code, out) = run(&["eval", "--verdict", "--scene", "-"], "a = box(1,1,1, z0=0)\nb = box(1,1,1) | move(0,0,3)\n");
    assert_eq!(code, 0);
    let v = json(&out);
    assert_eq!(v["ok"], true);
    assert_eq!(v["parts"], 2);
    assert_eq!(v["watertight"], true);
    assert_eq!(v["floating"], serde_json::json!(["b"]));
    assert!(out.len() < 400, "short: {out}");
}

#[test]
fn verdict_error_carries_line_and_fix() {
    let (code, out) = run(&["eval", "--verdict", "-"], "a = box(1,1,1)\nb = a | bevell(all, 0.1)\n");
    assert_eq!(code, 1);
    let v = json(&out);
    assert_eq!(v["ok"], false);
    assert_eq!(v["line"], 2);
    assert_eq!(v["fix"], "b = a | bevel(all, 0.1)");
}

#[test]
fn verdict_names_operands_the_scene_export_writes_twice() {
    // a car's cabin and a garage's cabin were unioned into the body and still exported on their
    // own: the NOTE went to stderr, which the --verdict loop does not show
    let out_glb = std::env::temp_dir().join(format!("sculta_verdict_twice_{}.glb", std::process::id()));
    let glb = out_glb.to_str().expect("utf-8 temp path");
    let src = "a = box(1,1,1)\nb = box(1,1,1) | move(0.5,0,0)\ns = union([a, b])\n";
    let (code, out) = run(&["eval", "--verdict", "--scene", "--out", glb, "-"], src);
    assert_eq!(code, 0);
    let v = json(&out);
    assert_eq!(v["exported_twice"], serde_json::json!(["a", "b"]));
    let local = "_a = box(1,1,1)\n_b = box(1,1,1) | move(0.5,0,0)\ns = union([_a, _b])\n";
    let (_, out) = run(&["eval", "--verdict", "--scene", "--out", glb, "-"], local);
    let _ = std::fs::remove_file(&out_glb);
    assert!(json(&out).get("exported_twice").is_none(), "{out}");
}
