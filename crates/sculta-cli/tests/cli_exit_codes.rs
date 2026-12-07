use std::io::Write;
use std::process::{Command, Stdio};

fn run_sculta(args: &[&str], stdin_data: &str) -> (i32, String, String) {
    let bin = env!("CARGO_BIN_EXE_sculta");
    let mut child = Command::new(bin)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn sculta binary");
    child
        .stdin
        .as_mut()
        .expect("stdin piped")
        .write_all(stdin_data.as_bytes())
        .expect("write stdin to sculta");
    let out = child.wait_with_output().expect("wait for sculta process");
    let code = out.status.code().unwrap_or(-1);
    (
        code,
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn issue_84_strict_invariant_failure_exits_with_code_3() {
    // 1. Self-intersecting torus in --strict mode exits 3
    let (code, _, stderr) = run_sculta(&["eval", "--strict", "-"], "a = torus(0.5, 1)\n");
    assert_eq!(code, 3, "expected exit code 3 for strict self-intersection, stderr={stderr}");
    assert!(stderr.contains("invariant violation"), "stderr={stderr}");

    // 2. Overlapping multi-shell array in --strict mode exits 3
    let (code2, _, stderr2) = run_sculta(
        &["eval", "--strict", "-"],
        "a = box(1, 1, 1) | array(2, step=(0.5, 0, 0), union=false)\n",
    );
    assert_eq!(code2, 3, "expected exit code 3 for overlapping shells, stderr={stderr2}");

    // 3. JSON mode still exits 3 on strict invariant failure
    let (code3, stdout3, _) = run_sculta(&["eval", "--strict", "--json", "-"], "a = torus(0.5, 1)\n");
    assert_eq!(code3, 3, "expected exit code 3 in --json mode, stdout={stdout3}");
    assert!(stdout3.contains("\"ok\":false"), "stdout={stdout3}");

    // 4. Syntax/script error still exits 1
    let (code_syn, _, _) = run_sculta(&["eval", "--strict", "-"], "a = box(1,\n");
    assert_eq!(code_syn, 1, "syntax error must still exit 1");

    // 5. Unknown flag still exits 2
    let (code_flag, _, _) = run_sculta(&["eval", "--bogus-flag"], "a = box(1,1,1)\n");
    assert_eq!(code_flag, 2, "unknown flag must still exit 2");

    // 6. Valid solid exits 0
    let (code_ok, stdout_ok, _) = run_sculta(&["eval", "--strict", "-"], "a = box(1,1,1)\n");
    assert_eq!(code_ok, 0);
    assert!(stdout_ok.contains("WT=ok"));
}

#[test]
fn output_write_errors_preserve_earlier_files_and_use_the_requested_format() {
    let dir = std::env::temp_dir().join(format!("sculta_output_errors_{}", std::process::id()));
    std::fs::create_dir(&dir).expect("create test directory");
    let glb = dir.join("part.glb");
    let png = dir.join("preview.png");
    let missing = dir.join("missing");
    let src = "part=box(1,1,1)\n";

    for (flag, file, message, scene) in [
        ("--out", "part.glb", "export failed", false),
        ("--out", "scene.glb", "scene export failed", true),
        ("--render", "preview.png", "render failed", false),
        ("--draw", "drawing.svg", "draw failed", true),
    ] {
        let dest = missing.join(file);
        for json in [false, true] {
            let mut args = vec!["eval", "--size", "128"];
            if json {
                args.push("--json");
            }
            if scene {
                args.push("--scene");
            }
            if flag != "--out" {
                args.extend(["--out", glb.to_str().expect("GLB path")]);
            }
            if flag == "--draw" {
                args.extend(["--render", png.to_str().expect("PNG path")]);
            }
            args.extend([flag, dest.to_str().expect("output path"), "-"]);
            let (code, stdout, stderr) = run_sculta(&args, src);
            assert_eq!(code, 1);
            if json {
                let value: serde_json::Value = serde_json::from_str(&stdout).expect("one JSON object");
                assert_eq!(value["ok"], false);
                assert!(value["error"].as_str().expect("error string").starts_with(message));
                assert!(stderr.is_empty(), "{stderr}");
            } else {
                assert!(stdout.is_empty(), "{stdout}");
                assert!(stderr.starts_with(&format!("ERR: {message}:")), "{stderr}");
            }
            if flag != "--out" {
                assert!(std::fs::read(&glb).expect("earlier GLB").starts_with(b"glTF"));
                std::fs::remove_file(&glb).expect("reset GLB fixture");
            }
            if flag == "--draw" {
                assert!(std::fs::read(&png).expect("earlier PNG").starts_with(b"\x89PNG"));
                std::fs::remove_file(&png).expect("reset PNG fixture");
            }
        }
    }
    std::fs::remove_dir(dir).expect("remove empty test directory");
}

#[test]
fn out_without_scene_names_the_objects_left_out() {
    let dir = std::env::temp_dir().join(format!("sculta_dropped_parts_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create test directory");
    let glb = dir.join("a.glb");
    let glb = glb.to_str().expect("GLB path");
    let multi = "a = box(1,1,1)\nb = box(1,1,1, at=(3,0,0))\n\
                 inst(cyl(0.1, 1), at=[(0,3,0), (1,3,0)], name=\"peg\")\nc = sphere(0.5, at=(6,0,0))\n";
    let (code, stdout, stderr) = run_sculta(&["eval", "--out", glb, "-"], multi);
    assert_eq!(code, 0, "{stderr}");
    // last stderr line, after the observation; names what was left out and the fix
    let last = stderr.lines().last().unwrap_or_default();
    assert!(last.starts_with(&format!("WARN: {glb} holds only the last part 'c'")), "{stderr}");
    assert!(last.contains("2 other part(s) [a, b]"), "{last}");
    assert!(last.contains("2 instance(s) in 1 set(s) [peg]"), "{last}");
    assert!(last.ends_with(&format!("sculta eval --scene --out {glb} -")), "{last}");
    assert!(stdout.contains("OK"), "{stdout}");
    // nothing to say with --scene, for a single part, or when nothing is written
    for (args, src) in [
        (vec!["eval", "--scene", "--out", glb, "-"], multi),
        (vec!["eval", "--out", glb, "-"], "a = box(1,1,1)\n"),
        (vec!["eval", "-"], multi),
    ] {
        let (code, _, stderr) = run_sculta(&args, src);
        assert_eq!(code, 0, "{stderr}");
        assert!(!stderr.contains("holds only"), "{args:?}: {stderr}");
    }
    std::fs::remove_dir_all(&dir).ok();
}
