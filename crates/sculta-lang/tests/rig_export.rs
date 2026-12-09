//! Rig-ready GLB export: `group(..., pivot=)`, `joint(...)`, `socket(...)` and the `spin` clip.
use sculta_core::Scene;
use sculta_lang::{eval_script, Dialect};
use serde_json::Value;

fn glb_json(glb: &[u8]) -> Value {
    let len = u32::from_le_bytes([glb[12], glb[13], glb[14], glb[15]]) as usize;
    serde_json::from_slice(&glb[20..20 + len]).expect("test setup")
}

fn run(src: &str) -> Scene {
    let mut s = Scene::new();
    eval_script(&mut s, Dialect::Pipe, src).expect("script evaluates");
    s
}

fn idx(json: &Value, name: &str) -> usize {
    json["nodes"].as_array().expect("nodes").iter().position(|n| n["name"] == name).expect("node exists")
}

fn t(n: &Value) -> [f64; 3] {
    let v = &n["translation"];
    [0, 1, 2].map(|i| v[i].as_f64().unwrap_or(0.0))
}

/// World translation of every mesh node (groups carry translation only).
fn world_of(json: &Value) -> std::collections::BTreeMap<String, [f64; 3]> {
    fn visit(json: &Value, i: usize, acc: [f64; 3], out: &mut std::collections::BTreeMap<String, [f64; 3]>) {
        let n = &json["nodes"][i];
        let p = t(n);
        let w = [acc[0] + p[0], acc[1] + p[1], acc[2] + p[2]];
        if n.get("mesh").is_some() || n["extras"]["sculta"]["socket"] == true {
            out.insert(n["name"].as_str().unwrap_or("").to_string(), w);
        }
        for c in n["children"].as_array().into_iter().flatten() {
            visit(json, c.as_u64().expect("child") as usize, w, out);
        }
    }
    let mut out = Default::default();
    for r in json["scenes"][0]["nodes"].as_array().expect("roots") {
        visit(json, r.as_u64().expect("root") as usize, [0.0; 3], &mut out);
    }
    out
}

const BASE: &str = "units(\"mm\")\nbase = box(1000, 600, 50, z0=0)\nwheel = cyl(200, 40, z0=50) | move(300, 100, 0)\n\
_pin = cyl(10, 30)\npins = inst(_pin, at=[(450, 100, 90), (150, 100, 90)], group=\"wheel/rotor\")\n\
group(\"wheel/rotor\", [\"wheel\"])\n";

#[test]
fn group_pivot_moves_node_but_not_geometry() {
    let plain = glb_json(&run(BASE).export_scene_glb_bytes(true).expect("export"));
    let rigged_src = format!("{BASE}group(\"wheel/rotor\", pivot=(300, 100, 50))\n");
    let rigged = glb_json(&run(&rigged_src).export_scene_glb_bytes(true).expect("export"));
    let rotor = &rigged["nodes"][idx(&rigged, "rotor")];
    // (300, 100, 50) mm, Z up -> (0.3, 0.05, -0.1) m, Y up.
    let rt = t(rotor);
    assert!((rt[0] - 0.3).abs() < 1e-6 && (rt[1] - 0.05).abs() < 1e-6 && (rt[2] + 0.1).abs() < 1e-6, "{rt:?}");
    let (a, b) = (world_of(&plain), world_of(&rigged));
    assert_eq!(a.len(), b.len());
    for (k, wa) in &a {
        let wb = b[k];
        assert!((0..3).all(|i| (wa[i] - wb[i]).abs() < 1e-6), "{k}: {wa:?} vs {wb:?}");
    }
}

#[test]
fn joint_writes_extras_socket_and_looping_spin_clip() {
    let src = format!(
        "{BASE}joint(\"wheel/rotor\", \"hinge\", at=(300, 100, 50), axis=(0, 0, 1), limits=(-30, 30), spin=0.5)\n\
         joint(\"wheel/ball\", at=(300, 100, 50), spin=-1)\n\
         socket(\"drop\", at=(480, 100, 130), group=\"wheel/rotor\")\n"
    );
    let s = run(&src);
    let json = glb_json(&s.export_scene_glb_bytes(true).expect("export"));
    let rotor = idx(&json, "rotor");
    let j = &json["nodes"][rotor]["extras"]["sculta"]["joint"];
    assert_eq!(j["type"], "hinge");
    // Z up in the script is +Y in the glTF node frame.
    assert_eq!(j["axis"][1].as_f64(), Some(1.0));
    assert_eq!(j["limits_deg"][1].as_f64(), Some(30.0));
    // The pivot is in the same glTF frame as the axis (mm script: (300, 100, 50) -> metres,
    // Y-up), with the script's own coordinates kept beside it.
    let sc = &json["nodes"][rotor]["extras"]["sculta"];
    let p: Vec<f64> = sc["pivot"].as_array().expect("pivot").iter().map(|v| v.as_f64().unwrap()).collect();
    assert!((p[0] - 0.3).abs() < 1e-6 && (p[1] - 0.05).abs() < 1e-6 && (p[2] + 0.1).abs() < 1e-6, "{p:?}");
    assert_eq!(sc["pivot_script"][0].as_f64(), Some(300.0));
    assert_eq!(j["axis_script"][2].as_f64(), Some(1.0));
    // The empty group `wheel/ball` is created so it can be animated.
    let ball = idx(&json, "ball");
    // The socket sits under the rotor, at its world point.
    let drop = idx(&json, "drop");
    assert!(json["nodes"][rotor]["children"].as_array().expect("children").iter().any(|c| c.as_u64() == Some(drop as u64)));
    let w = world_of(&json)["drop"];
    assert!((w[0] - 0.48).abs() < 1e-6 && (w[1] - 0.13).abs() < 1e-6 && (w[2] + 0.1).abs() < 1e-6, "{w:?}");
    // One clip, 2 s (the slower spin), both tracks closing whole turns.
    let anim = &json["animations"][0];
    assert_eq!(anim["name"], "spin_loop");
    assert_eq!(anim["extras"]["sculta"]["loop"], true);
    let targets: Vec<u64> = anim["channels"].as_array().expect("channels").iter().map(|c| c["target"]["node"].as_u64().expect("node")).collect();
    assert!(targets.contains(&(rotor as u64)) && targets.contains(&(ball as u64)));
    for smp in anim["samplers"].as_array().expect("samplers") {
        let input = &json["accessors"][smp["input"].as_u64().expect("input") as usize];
        assert!((input["max"][0].as_f64().expect("max") - 2.0).abs() < 1e-6);
    }
}

#[test]
fn joint_rejects_unknown_type() {
    let mut s = Scene::new();
    let err = eval_script(&mut s, Dialect::Pipe, "j = joint(\"a\", \"wobble\")\n").expect_err("rejected");
    assert!(err.contains("unknown joint type"), "{err}");
}
