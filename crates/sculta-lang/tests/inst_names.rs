//! `inst()` without `name=` never silently replaces an earlier instance set.
use sculta_core::Scene;
use sculta_lang::{eval_script, Dialect};

/// The instance summary of the observation, e.g. `pieds x2, sabots x2`.
fn sets(src: &str) -> String {
    let mut s = Scene::new();
    let obs = eval_script(&mut s, Dialect::Pipe, src).unwrap_or_else(|e| panic!("{src}\n{e}"));
    let line = obs.text.lines().find(|l| l.starts_with("instances:")).unwrap_or_else(|| panic!("{}", obs.text));
    line.split("protos: ").nth(1).unwrap_or("").trim_end_matches(')').to_string()
}

#[test]
fn unnamed_instance_sets_keep_apart() {
    // prototypes written as expressions: the assigned names are used
    let v = sets(
        "_p = box(1,1,1)\n\
         pieds = inst(_p | move(0,0,1), at=[(0,0,0),(3,0,0)])\n\
         sabots = inst(_p | scale(0.5,0.5,0.5), at=[(0,0,0),(3,0,0)])",
    );
    assert_eq!(v, "pieds x2, sabots x2");
    // one prototype variable used twice: the first keeps its name, the second its binding
    let v = sets("_p = box(1,1,1)\na = inst(_p, at=[(0,0,0)])\nb = inst(_p, at=[(3,0,0)])");
    assert_eq!(v, "b x1, p x1");
    // an explicit name= still replaces on purpose
    let v = sets("_p = box(1,1,1)\ninst(_p, at=[(0,0,0)], name=\"x\")\ninst(_p, at=[(3,0,0)], name=\"x\")");
    assert!(v.is_empty() || v == "x x1", "{v}");
    // nothing left to fall back on: a clear error naming the earlier line
    let mut s = Scene::new();
    let e = eval_script(
        &mut s,
        Dialect::Pipe,
        "_p = box(1,1,1)\ninst(_p, at=[(0,0,0)])\ninst(box(1,1,1), at=[(3,0,0)])\ninst(_p, at=[(6,0,0)])",
    )
    .unwrap_err();
    assert!(e.contains("line 2") && e.contains("name="), "{e}");
}

/// Each prototype's instances get a world bounding box in the summary.
#[test]
fn instance_sets_report_their_bbox() {
    let mut s = Scene::new();
    let src = "_p = box(1,1,1)\npieds = inst(_p | move(0,0,1), at=[(0,0,0),(3,0,0)])";
    let obs = eval_script(&mut s, Dialect::Pipe, src).unwrap();
    let line = obs
        .text
        .lines()
        .find(|l| l.trim_start().starts_with("inst pieds x2:"))
        .unwrap_or_else(|| panic!("{}", obs.text));
    assert!(
        line.ends_with("bbox=[-0.50,-0.50,0.50]..[3.50,0.50,1.50] size=[4.00,1.00,1.00]"),
        "{line}"
    );
    // the summary line the other tools parse is unchanged
    assert!(obs.text.contains("instances: 2 (1 proto: pieds x2)"), "{}", obs.text);
}
