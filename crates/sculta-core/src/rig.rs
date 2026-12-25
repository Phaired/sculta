//! Rig-ready glTF export: pivoted group nodes, joint hints in node `extras`, socket (attachment)
//! nodes and a looping `spin_loop` clip, so a game engine (Godot, Unity, Unreal, Blender) or a rigging
//! tool can animate the asset without re-placing origins by hand.
//!
//! Everything here is applied after the scene writer, on the finished `.glb`: group nodes are
//! found by their slash path, moved to their pivot, and their direct children are offset back so
//! the world placement of every vertex is unchanged.

use crate::math::Vec3;
use std::collections::BTreeMap;

/// Articulation kind of a group, named like BoneDry/MJCF joints so a rigging step can map it 1:1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JointKind {
    Fixed,
    Hinge,
    Slider,
    Ball,
}

impl JointKind {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "fixed" => Self::Fixed,
            "hinge" | "revolute" => Self::Hinge,
            "slider" | "prismatic" => Self::Slider,
            "ball" => Self::Ball,
            _ => return None,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Fixed => "fixed",
            Self::Hinge => "hinge",
            Self::Slider => "slider",
            Self::Ball => "ball",
        }
    }
}

/// Animation metadata of one group path (model units, Z up, like the script).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GroupRig {
    /// Node origin of the group, in world model coordinates.
    pub pivot: Option<Vec3>,
    pub joint: Option<JointKind>,
    /// Joint axis in model coordinates (default +Z).
    pub axis: Option<Vec3>,
    /// Joint limits: degrees for a hinge/ball, model units for a slider.
    pub limits: Option<[f64; 2]>,
    /// Constant spin in turns per second, exported as the looping `spin_loop` clip.
    pub spin: Option<f64>,
}

/// An empty attachment node (socket / marker) at a world position, optionally inside a group.
#[derive(Debug, Clone, PartialEq)]
pub struct Socket {
    pub at: Vec3,
    pub group: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rig {
    pub groups: BTreeMap<String, GroupRig>,
    pub sockets: BTreeMap<String, Socket>,
}

/// Normalise a slash group path the way `Scene::set_part_group` does.
pub fn clean_path(p: &str) -> String {
    p.split('/')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("/")
}

impl Rig {
    pub fn is_empty(&self) -> bool {
        self.groups.is_empty() && self.sockets.is_empty()
    }

    pub fn group_mut(&mut self, path: &str) -> &mut GroupRig {
        self.groups.entry(clean_path(path)).or_default()
    }
}

/// Model point (Z up, model units) to glTF space (Y up when `yup`, metres).
fn to_gltf_point(p: Vec3, yup: bool, k: f64) -> [f64; 3] {
    if yup {
        [p.x * k, p.z * k, -p.y * k]
    } else {
        [p.x * k, p.y * k, p.z * k]
    }
}

fn to_gltf_dir(d: Vec3, yup: bool) -> [f64; 3] {
    let l = d.len();
    let d = if l > 1e-12 { d * (1.0 / l) } else { Vec3::Z };
    to_gltf_point(d, yup, 1.0)
}

fn sub3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

type Mat3 = [[f64; 3]; 3];
const IDENTITY3: Mat3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

fn mat_vec(m: Mat3, v: [f64; 3]) -> [f64; 3] {
    m.map(|r| r[0] * v[0] + r[1] * v[1] + r[2] * v[2])
}

fn mat_mul(a: Mat3, b: Mat3) -> Mat3 {
    a.map(|r| [0, 1, 2].map(|j| r[0] * b[0][j] + r[1] * b[1][j] + r[2] * b[2][j]))
}

fn mat_inverse(m: Mat3) -> Option<Mat3> {
    let c = |i: usize, j: usize| {
        let (a, b) = ((i + 1) % 3, (i + 2) % 3);
        let (d, e) = ((j + 1) % 3, (j + 2) % 3);
        m[a][d] * m[b][e] - m[a][e] * m[b][d]
    };
    let det = m[0][0] * c(0, 0) + m[0][1] * c(0, 1) + m[0][2] * c(0, 2);
    (det.abs() > 1e-15).then(|| [0, 1, 2].map(|i| [0, 1, 2].map(|j| c(j, i) / det)))
}

/// Rotation and scale of a glTF node (columns are its local axes).
fn read_linear(node: &serde_json::Value) -> Mat3 {
    let f = |key: &str, i: usize, d: f64| node[key][i].as_f64().unwrap_or(d);
    let [x, y, z, w] = [0, 1, 2, 3].map(|i| f("rotation", i, if i == 3 { 1.0 } else { 0.0 }));
    let s = [0, 1, 2].map(|i| f("scale", i, 1.0));
    let r = [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - w * z), 2.0 * (x * z + w * y)],
        [2.0 * (x * y + w * z), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - w * x)],
        [2.0 * (x * z - w * y), 2.0 * (y * z + w * x), 1.0 - 2.0 * (x * x + y * y)],
    ];
    r.map(|row| [row[0] * s[0], row[1] * s[1], row[2] * s[2]])
}

fn read_translation(node: &serde_json::Value) -> [f64; 3] {
    let t = &node["translation"];
    [0, 1, 2].map(|i| t[i].as_f64().unwrap_or(0.0))
}

fn set_translation(node: &mut serde_json::Value, t: [f64; 3]) {
    if t.iter().all(|c| c.abs() < 1e-9) {
        if let Some(o) = node.as_object_mut() {
            o.remove("translation");
        }
    } else {
        node["translation"] = serde_json::json!([t[0] as f32, t[1] as f32, t[2] as f32]);
    }
}

/// Edit a `.glb`'s JSON and append to its BIN chunk in one pass.
fn patch_glb(
    glb: &[u8],
    edit: impl FnOnce(&mut serde_json::Value, &mut Vec<u8>) -> Result<(), String>,
) -> Result<Vec<u8>, String> {
    if glb.len() < 20 || &glb[0..4] != b"glTF" || &glb[16..20] != b"JSON" {
        return Err("not a binary glTF file".into());
    }
    let json_len = u32::from_le_bytes([glb[12], glb[13], glb[14], glb[15]]) as usize;
    let json_end = 20usize
        .checked_add(json_len)
        .filter(|e| *e <= glb.len())
        .ok_or("truncated glTF JSON chunk")?;
    let mut root: serde_json::Value =
        serde_json::from_slice(&glb[20..json_end]).map_err(|e| format!("glTF JSON: {e}"))?;
    let mut bin: Vec<u8> = Vec::new();
    if glb.len() >= json_end + 8 && &glb[json_end + 4..json_end + 8] == b"BIN\0" {
        let bl = u32::from_le_bytes([
            glb[json_end],
            glb[json_end + 1],
            glb[json_end + 2],
            glb[json_end + 3],
        ]) as usize;
        let start = json_end + 8;
        bin.extend_from_slice(
            glb.get(start..start + bl)
                .ok_or("truncated glTF BIN chunk")?,
        );
    }
    edit(&mut root, &mut bin)?;
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    if !bin.is_empty() {
        if root["buffers"].as_array().is_none_or(|b| b.is_empty()) {
            root["buffers"] = serde_json::json!([{}]);
        }
        root["buffers"][0]["byteLength"] = serde_json::json!(bin.len());
    }
    let mut json = serde_json::to_vec(&root).map_err(|e| format!("glTF JSON: {e}"))?;
    while json.len() % 4 != 0 {
        json.push(b' ');
    }
    let bin_chunk = if bin.is_empty() { 0 } else { 8 + bin.len() };
    let total = 12 + 8 + json.len() + bin_chunk;
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&glb[0..8]);
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json);
    if !bin.is_empty() {
        out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        out.extend_from_slice(b"BIN\0");
        out.extend_from_slice(&bin);
    }
    Ok(out)
}

/// Apply `rig` to a scene `.glb` written with `yup` and `k` metres per model unit.
/// Returns the patched file and human-readable warnings.
pub fn apply_rig(
    glb: &[u8],
    rig: &Rig,
    yup: bool,
    k: f64,
) -> Result<(Vec<u8>, Vec<String>), String> {
    let mut warnings = Vec::new();
    if rig.is_empty() {
        return Ok((glb.to_vec(), warnings));
    }
    let out = patch_glb(glb, |root, bin| {
        if root["nodes"].as_array().is_none() {
            root["nodes"] = serde_json::json!([]);
        }
        let scene_idx = root["scene"].as_u64().unwrap_or(0) as usize;
        if root["scenes"][scene_idx]["nodes"].as_array().is_none() {
            root["scenes"][scene_idx]["nodes"] = serde_json::json!([]);
        }

        // 1. Map group paths to node indices (a group node carries no mesh) and record parents.
        let mut group_of: BTreeMap<String, usize> = BTreeMap::new();
        let mut parent: BTreeMap<usize, usize> = BTreeMap::new();
        let roots: Vec<usize> = root["scenes"][scene_idx]["nodes"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_u64().map(|x| x as usize))
                    .collect()
            })
            .unwrap_or_default();
        {
            let nodes = root["nodes"].as_array().ok_or("glTF has no nodes")?;
            let mut stack: Vec<(usize, String)> =
                roots.iter().map(|&i| (i, String::new())).collect();
            while let Some((i, prefix)) = stack.pop() {
                let n = nodes.get(i).ok_or("bad node index")?;
                let is_group = n.get("mesh").is_none();
                let path = if is_group {
                    let name = n["name"].as_str().unwrap_or("");
                    let p = if prefix.is_empty() {
                        name.to_string()
                    } else {
                        format!("{prefix}/{name}")
                    };
                    group_of.entry(p.clone()).or_insert(i);
                    p
                } else {
                    prefix
                };
                if let Some(ch) = n["children"].as_array() {
                    for c in ch.iter().filter_map(|v| v.as_u64()) {
                        parent.insert(c as usize, i);
                        if is_group {
                            stack.push((c as usize, path.clone()));
                        }
                    }
                }
            }
        }

        // 2. Create any group named by the rig or a socket that has no member yet.
        let wanted: Vec<String> = rig
            .groups
            .keys()
            .cloned()
            .chain(
                rig.sockets
                    .values()
                    .filter_map(|s| s.group.as_deref().map(clean_path)),
            )
            .collect();
        for path in wanted {
            let mut cur = String::new();
            let mut par: Option<usize> = None;
            for seg in path.split('/') {
                if !cur.is_empty() {
                    cur.push('/');
                }
                cur.push_str(seg);
                let idx = if let Some(&i) = group_of.get(&cur) {
                    i
                } else {
                    let nodes = root["nodes"].as_array_mut().ok_or("glTF has no nodes")?;
                    let i = nodes.len();
                    nodes.push(serde_json::json!({"name": seg}));
                    group_of.insert(cur.clone(), i);
                    match par {
                        Some(p) => {
                            push_child(root, p, i);
                            parent.insert(i, p);
                        }
                        None => root["scenes"][scene_idx]["nodes"]
                            .as_array_mut()
                            .ok_or("bad scene")?
                            .push(serde_json::json!(i)),
                    }
                    i
                };
                par = Some(idx);
            }
        }

        // 3. World frame of every group as exported: `group(..., parts, pivot=)` and imported group
        // frames already place some nodes.
        let mut old: BTreeMap<String, ([f64; 3], Mat3)> = BTreeMap::new();
        for (path, &i) in &group_of {
            // BTreeMap order visits a parent path before its children ("a" < "a/b").
            let (pt, pm) = path
                .rsplit_once('/')
                .and_then(|(pp, _)| old.get(pp).copied())
                .unwrap_or(([0.0; 3], IDENTITY3));
            let node = &root["nodes"][i];
            let t = mat_vec(pm, read_translation(node));
            let w = [pt[0] + t[0], pt[1] + t[1], pt[2] + t[2]];
            old.insert(path.clone(), (w, mat_mul(pm, read_linear(node))));
        }
        // World pivot (glTF space): the rig's own, else the exported one, else the parent group's.
        let mut world: BTreeMap<String, [f64; 3]> = BTreeMap::new();
        for path in group_of.keys() {
            let own = rig
                .groups
                .get(path)
                .and_then(|g| g.pivot)
                .map(|p| to_gltf_point(p, yup, k));
            let up = path.rsplit_once('/').map(|(pp, _)| (world[pp], old[pp].0));
            let (inherited, up_old) = up.unwrap_or(([0.0; 3], [0.0; 3]));
            let placed = sub3(old[path].0, up_old).iter().any(|c| c.abs() > 1e-9);
            world.insert(path.clone(), own.unwrap_or(if placed { old[path].0 } else { inherited }));
        }
        let path_of: BTreeMap<usize, String> =
            group_of.iter().map(|(p, &i)| (i, p.clone())).collect();

        // 4. Move each group to its pivot and offset its direct children back (world unchanged).
        let n_nodes = root["nodes"].as_array().map_or(0, Vec::len);
        for i in 0..n_nodes {
            let own = path_of.get(&i).map(|p| world[p]);
            let Some(&p) = parent.get(&i) else {
                if let Some(w) = own {
                    set_translation(&mut root["nodes"][i], w);
                }
                continue;
            };
            let Some(ppath) = path_of.get(&p) else {
                continue;
            };
            let (wp, (op, m)) = (world[ppath], old[ppath]);
            let at = own.unwrap_or_else(|| {
                let t = mat_vec(m, read_translation(&root["nodes"][i]));
                [op[0] + t[0], op[1] + t[1], op[2] + t[2]]
            });
            let Some(inv) = mat_inverse(m) else { continue };
            set_translation(&mut root["nodes"][i], mat_vec(inv, sub3(at, wp)));
        }

        // 5. Joint hints on group nodes.
        for (path, g) in &rig.groups {
            let i = group_of[path];
            let mut s = serde_json::json!({ "group": path });
            // Every vector here is in glTF space (Y-up, metres), like the node itself and the
            // joint axis; the `*_script` copies keep the script's own frame (Z-up, script units).
            let r6 = |v: [f64; 3]| v.map(|c| (c * 1e6).round() / 1e6);
            if let Some(pv) = g.pivot {
                s["pivot"] = serde_json::json!(r6(world[path]));
                s["pivot_script"] = serde_json::json!([pv.x, pv.y, pv.z]);
            }
            if g.joint.is_some() || g.spin.is_some() {
                let kind = g.joint.unwrap_or(JointKind::Hinge);
                let a = g.axis.unwrap_or(Vec3::Z);
                let l = a.len().max(1e-12);
                let axis_script = r6([a.x / l, a.y / l, a.z / l]);
                let mut j = serde_json::json!({
                    "type": kind.label(),
                    // In the node's own glTF frame; the anchor is the node origin.
                    "axis": r6(to_gltf_dir(g.axis.unwrap_or(Vec3::Z), yup)),
                    "axis_script": axis_script,
                    "anchor": "origin",
                });
                if let Some([a, b]) = g.limits {
                    let key = if kind == JointKind::Slider {
                        "limits_m"
                    } else {
                        "limits_deg"
                    };
                    let sc = if kind == JointKind::Slider { k } else { 1.0 };
                    j[key] = serde_json::json!([a * sc, b * sc]);
                }
                if let Some(r) = g.spin {
                    j["spin_rps"] = serde_json::json!(r);
                }
                s["joint"] = j;
            }
            let node = &mut root["nodes"][i];
            if !node["extras"].is_object() {
                node["extras"] = serde_json::json!({});
            }
            node["extras"]["sculta"] = s;
        }

        // 6. Sockets: empty nodes at a world point, under their group.
        for (name, sock) in &rig.sockets {
            let g = sock
                .group
                .as_deref()
                .map(clean_path)
                .filter(|g| !g.is_empty());
            let wp = g.as_ref().map_or([0.0; 3], |g| world[g]);
            let nodes = root["nodes"].as_array_mut().ok_or("glTF has no nodes")?;
            let i = nodes.len();
            let mut n = serde_json::json!({"name": name, "extras": {"sculta": {"socket": true}}});
            set_translation(&mut n, sub3(to_gltf_point(sock.at, yup, k), wp));
            nodes.push(n);
            match g {
                Some(g) => push_child(root, group_of[&g], i),
                None => root["scenes"][scene_idx]["nodes"]
                    .as_array_mut()
                    .ok_or("bad scene")?
                    .push(serde_json::json!(i)),
            }
        }

        // 7. One looping `spin_loop` clip for every group with a spin rate.
        let spins: Vec<(&String, f64, [f64; 3])> = rig
            .groups
            .iter()
            .filter_map(|(p, g)| {
                g.spin
                    .filter(|r| r.abs() > 1e-9)
                    .map(|r| (p, r, to_gltf_dir(g.axis.unwrap_or(Vec3::Z), yup)))
            })
            .collect();
        if !spins.is_empty() {
            let slowest = spins
                .iter()
                .map(|s| s.1.abs())
                .fold(f64::INFINITY, f64::min);
            let len = 1.0 / slowest;
            let mut samplers = Vec::new();
            let mut channels = Vec::new();
            for (path, rps, axis) in spins {
                let exact = rps * len;
                let turns = exact.round();
                if (exact - turns).abs() > 1e-3 {
                    warnings.push(format!(
                        "spin on '{path}': {rps} turns/s does not loop in {len:.3} s; exported as {turns} turns per loop"
                    ));
                }
                // At most 90 degrees between keys so linear (slerp) interpolation keeps the direction.
                let segs = ((turns.abs() * 4.0).ceil() as usize).max(4);
                let times: Vec<f32> = (0..=segs)
                    .map(|i| (len * i as f64 / segs as f64) as f32)
                    .collect();
                let mut quats: Vec<f32> = Vec::with_capacity((segs + 1) * 4);
                for i in 0..=segs {
                    let a = std::f64::consts::TAU * turns * i as f64 / segs as f64;
                    let (s, c) = (a / 2.0).sin_cos();
                    quats.extend([axis[0] * s, axis[1] * s, axis[2] * s, c].map(|v| v as f32));
                }
                let t_acc =
                    push_accessor(root, bin, &times, "SCALAR", Some((times[0], times[segs])));
                let q_acc = push_accessor(root, bin, &quats, "VEC4", None);
                channels.push(serde_json::json!({"sampler": samplers.len(), "target": {"node": group_of[path], "path": "rotation"}}));
                samplers.push(
                    serde_json::json!({"input": t_acc, "output": q_acc, "interpolation": "LINEAR"}),
                );
            }
            if root["animations"].as_array().is_none() {
                root["animations"] = serde_json::json!([]);
            }
            root["animations"]
                .as_array_mut()
                .ok_or("bad animations")?
                .push(serde_json::json!({
                    // glTF has no loop flag: Godot loops clips whose name ends in "loop", and
                    // the extras say so for other importers.
                    "name": "spin_loop", "samplers": samplers, "channels": channels,
                    "extras": {"sculta": {"loop": true, "length_s": len}}
                }));
        }
        Ok(())
    })?;
    Ok((out, warnings))
}

fn push_child(root: &mut serde_json::Value, parent: usize, child: usize) {
    let p = &mut root["nodes"][parent];
    if p["children"].as_array().is_none() {
        p["children"] = serde_json::json!([]);
    }
    if let Some(c) = p["children"].as_array_mut() {
        c.push(serde_json::json!(child));
    }
}

fn push_accessor(
    root: &mut serde_json::Value,
    bin: &mut Vec<u8>,
    data: &[f32],
    ty: &str,
    minmax: Option<(f32, f32)>,
) -> usize {
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let off = bin.len();
    for v in data {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    if root["bufferViews"].as_array().is_none() {
        root["bufferViews"] = serde_json::json!([]);
    }
    if root["accessors"].as_array().is_none() {
        root["accessors"] = serde_json::json!([]);
    }
    let bvs = root["bufferViews"]
        .as_array_mut()
        .expect("bufferViews array");
    let bv = bvs.len();
    bvs.push(serde_json::json!({"buffer": 0, "byteOffset": off, "byteLength": data.len() * 4}));
    let comps = if ty == "VEC4" { 4 } else { 1 };
    let mut acc = serde_json::json!({"bufferView": bv, "componentType": 5126, "count": data.len() / comps, "type": ty});
    if let Some((a, b)) = minmax {
        acc["min"] = serde_json::json!([a]);
        acc["max"] = serde_json::json!([b]);
    }
    let accs = root["accessors"].as_array_mut().expect("accessors array");
    accs.push(acc);
    accs.len() - 1
}
