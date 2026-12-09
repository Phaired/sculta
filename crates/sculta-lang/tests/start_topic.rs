//! The `start` topic is the one page agents read: its worked example and every backticked
//! snippet in it must run, so each function it names exists with the arguments it shows.
use sculta_core::Scene;
use sculta_lang::{eval_script, spec_topic, Dialect};

#[test]
fn start_topic_example_and_snippets_run() {
    let page = spec_topic("start").expect("start topic");
    let script = page
        .split("table.sculta:\n")
        .nth(1)
        .and_then(|r| r.split("\nRun:").next())
        .expect("example script");
    // the .ftex is not on disk here: drop the texture and keep the geometry
    let script = script.replace(", tex=\"oak.ftex\", tile=0.6, along=\"long\"", "");
    let mut s = Scene::new();
    let obs =
        eval_script(&mut s, Dialect::Pipe, &script).unwrap_or_else(|e| panic!("{e}\n{script}"));
    assert!(obs.ok, "{}", obs.text);
    let snippets: Vec<&str> = page
        .split('`')
        .skip(1)
        .step_by(2)
        .filter(|c| c.contains("= ") && c.contains('(') && !c.starts_with("sculta"))
        .collect();
    assert!(
        snippets.iter().any(|c| c.contains("bulge(")),
        "start names bulge: {snippets:?}"
    );
    for c in snippets {
        let c = c.replace("[...]", "[(0,0,0),(0.1,0,0.2),(0.2,0,0.25)]");
        let c = if c.contains(" = ") {
            c
        } else {
            format!("x = {c}")
        };
        let mut s = Scene::new();
        let obs = eval_script(&mut s, Dialect::Pipe, &c).unwrap_or_else(|e| panic!("{e}\n{c}"));
        assert!(obs.ok, "{c}: {}", obs.text);
    }
}
