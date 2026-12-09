//! A glow over a bright base renders pastel: `mat()` warns once and names the recipe; a dark
//! base or a faint emissive tint stays silent.

use sculta_core::Scene;
use sculta_lang::{eval_script, Dialect};

fn warnings(src: &str) -> Vec<String> {
    let mut s = Scene::new();
    eval_script(&mut s, Dialect::Pipe, src).unwrap_or_else(|e| panic!("{src}\n=> {e}")).warnings
}

#[test]
fn bright_glow_warns_dark_glow_does_not() {
    let w = warnings("a = box(1, 1, 1) | mat(\"lave\", color=\"#ff6a00\", emissive=(2, 0.6, 0))");
    assert!(w.iter().any(|w| w.contains("glows over a bright base") && w.contains("roughness=1")), "{w:?}");
    let w = warnings("a = box(1, 1, 1) | mat(\"lave\", color=\"#301000\", emissive=(0.9, 0.3, 0), roughness=1)");
    assert!(w.iter().all(|w| !w.contains("glows")), "{w:?}");
    let w = warnings("a = box(1, 1, 1) | mat(\"chrome\", color=(0.9, 0.9, 0.95), emissive=(0.1, 0, 0))");
    assert!(w.iter().all(|w| !w.contains("glows")), "{w:?}");
}

#[test]
fn hex_colour_strings() {
    let mut s = Scene::new();
    let src = "a = box(1, 1, 1) | mat(\"r\", color=\"#ff0000\")\nb = box(1, 1, 1, at=(3, 0, 0)) | color(\"#00ff0080\")";
    eval_script(&mut s, Dialect::Pipe, src).unwrap_or_else(|e| panic!("{src}\n=> {e}"));
    let a = &s.get_part("a").unwrap().materials[0];
    assert_eq!(a.color, [1.0, 0.0, 0.0, 1.0]);
    let bad = eval_script(&mut Scene::new(), Dialect::Pipe, "a = box(1, 1, 1) | mat(\"x\", color=\"#zz\")");
    let msg = match bad {
        Err(e) => e,
        Ok(o) => o.text,
    };
    assert!(msg.contains("#rrggbb"), "{msg}");
}
