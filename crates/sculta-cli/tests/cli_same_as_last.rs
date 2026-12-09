//! `--verdict` answers a run identical to the last failed one at once, with that failure and
//! `same_as_last`, and evaluates again as soon as the script or a file beside it changes.
use std::process::Command;

fn verdict(dir: &std::path::Path) -> (i32, serde_json::Value) {
    let o = Command::new(env!("CARGO_BIN_EXE_sculta"))
        .current_dir(dir)
        .args(["eval", "a.sculta", "--strict", "--verdict"])
        .output()
        .expect("run sculta");
    let v = serde_json::from_slice(&o.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&o.stdout)));
    (o.status.code().unwrap_or(-1), v)
}

#[test]
fn an_unchanged_failed_run_is_answered_from_memory() {
    let dir = std::env::temp_dir().join(format!("sculta_same_as_last_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(dir.join("a.sculta"), "x = foo(").expect("write");
    let (c1, v1) = verdict(&dir);
    assert_eq!(v1["ok"], false);
    assert!(v1.get("same_as_last").is_none());
    let (c2, v2) = verdict(&dir);
    assert_eq!(
        (c2, v2["same_as_last"].clone(), v2["error"].clone()),
        (c1, true.into(), v1["error"].clone())
    );
    // a file beside the script changes: evaluated again
    std::fs::write(dir.join("t.ftex"), "base = rgb(1,0,0)").expect("write");
    assert!(verdict(&dir).1.get("same_as_last").is_none());
    // fixed: ok, and a later failure is new again
    std::fs::write(dir.join("a.sculta"), "x = box(1, 1, 1)").expect("write");
    assert_eq!(verdict(&dir).1["ok"], true);
    std::fs::write(dir.join("a.sculta"), "x = foo(").expect("write");
    assert!(verdict(&dir).1.get("same_as_last").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}
