//! `sculta spec --help` (as an agent first tries) prints the help instead of failing.
use std::process::Command;

#[test]
fn subcommand_help_prints_the_help() {
    for sub in ["spec", "eval"] {
        let o = Command::new(env!("CARGO_BIN_EXE_sculta"))
            .args([sub, "--help"])
            .output()
            .expect("run sculta");
        assert!(
            o.status.success(),
            "{sub} --help: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        assert!(
            String::from_utf8_lossy(&o.stdout).contains("sculta"),
            "{sub} --help printed nothing"
        );
    }
}
