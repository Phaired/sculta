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

#[test]
fn a_rebuilt_binary_evaluates_again() {
    let dir = std::env::temp_dir().join(format!("sculta_same_as_last_bin_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let exe = dir.join("sculta_copy");
    std::fs::copy(env!("CARGO_BIN_EXE_sculta"), &exe).expect("copy");
    std::fs::write(dir.join("a.sculta"), "x = foo(").expect("write");
    let run = || {
        let o = Command::new(&exe)
            .current_dir(&dir)
            .args(["eval", "a.sculta", "--strict", "--verdict"])
            .output()
            .expect("run");
        serde_json::from_slice::<serde_json::Value>(&o.stdout)
            .unwrap_or_else(|e| panic!("{e}: {:?} {}", o.status, String::from_utf8_lossy(&o.stderr)))
    };
    assert!(run().get("same_as_last").is_none());
    assert_eq!(run()["same_as_last"], true);
    // same version number, another build: not answered from memory
    // opened read-only: writing to a signed binary gets it killed on macOS
    let f = std::fs::File::open(&exe).expect("open");
    f.set_modified(std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000))
        .expect("touch");
    drop(f);
    assert!(run().get("same_as_last").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}
