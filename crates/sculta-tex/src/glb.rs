//! Lecture / écriture GLB (glTF 2.0 binaire). Port de texturage/texlib/glb.py.
//!
//! CONTRAT (figé, utilisé par apply.rs) :
//! - load : décode chaque accessor en tableau f32 (N x ncomp, normalisation appliquée si
//!   `normalized`, indices entiers convertis en f32 exact ≤ 2^24 — les indices passent par
//!   `indices()` en u32) ; conserve les bufferViews non référencés par un accessor (images…)
//!   en octets bruts ; tout le reste du JSON est conservé tel quel.
//! - to_bytes : reconstruit entièrement le buffer binaire : un bufferView par accessor
//!   utilisé, aligné sur 4 octets, min/max recalculés pour POSITION ; supprime les
//!   accessors devenus inutilisés et renumérote ; images en bufferViews alignés.
//!
//! Limites : un seul buffer intégré, pas de sparse, pas de draco/meshopt (erreur claire sinon).
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// Géométrie d'une primitive : (positions, normales si présentes, indices).
pub type PrimGeom = (Vec<[f32; 3]>, Option<Vec<[f32; 3]>>, Vec<u32>);

pub const REPEAT: u32 = 10497;
pub const CLAMP_TO_EDGE: u32 = 33071;

const LINEAR: u32 = 9729;
const LINEAR_MIPMAP_LINEAR: u32 = 9987;
const ARRAY_BUFFER: u32 = 34962;
const ELEMENT_ARRAY_BUFFER: u32 = 34963;
const CHUNK_JSON: u32 = 0x4E4F_534A;
const CHUNK_BIN: u32 = 0x004E_4942;
const F32: u32 = 5126;

/// Une primitive de mesh (indices dans le JSON).
#[derive(Clone, Copy, Debug)]
pub struct PrimRef {
    pub mesh: usize,
    pub prim: usize,
    pub material: Option<usize>,
}

/// Données d'un accessor : composantes d'origine, little-endian, compactes (sans stride).
/// Conserver le type d'origine rend l'aller-retour exact (u32 > 2^24, entiers normalisés).
#[derive(Clone)]
struct Acc {
    ctype: u32,
    ncomp: usize,
    data: Vec<u8>,
    /// POSITION créée par set_geometry : min/max à écrire.
    minmax: bool,
}

pub struct Glb {
    pub json: Value,
    /// Parallèle à json["accessors"].
    accs: Vec<Acc>,
    /// bufferView (index dans json["bufferViews"]) non référencé par un accessor -> octets.
    blobs: BTreeMap<usize, Vec<u8>>,
}

fn comp_size(ctype: u32) -> Option<usize> {
    match ctype {
        5120 | 5121 => Some(1),
        5122 | 5123 => Some(2),
        5125 | 5126 => Some(4),
        _ => None,
    }
}

fn type_ncomp(t: &str) -> Option<usize> {
    match t {
        "SCALAR" => Some(1),
        "VEC2" => Some(2),
        "VEC3" => Some(3),
        "VEC4" | "MAT2" => Some(4),
        "MAT3" => Some(9),
        "MAT4" => Some(16),
        _ => None,
    }
}

/// Valeur brute d'une composante (b a exactement la taille du type).
fn read_comp(ctype: u32, b: &[u8]) -> f64 {
    match ctype {
        5120 => b[0] as i8 as f64,
        5121 => b[0] as f64,
        5122 => i16::from_le_bytes([b[0], b[1]]) as f64,
        5123 => u16::from_le_bytes([b[0], b[1]]) as f64,
        5125 => u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64,
        _ => f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64,
    }
}

fn rd32(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

fn gu(v: &Value, k: &str) -> Option<usize> {
    v.get(k).and_then(Value::as_u64).map(|x| x as usize)
}

fn arr<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v.get(k)
        .and_then(Value::as_array)
        .map(|a| a.as_slice())
        .unwrap_or(&[])
}

fn arr_mut<'a>(v: &'a mut Value, k: &str) -> &'a mut Vec<Value> {
    let o = v.as_object_mut().expect("glTF : objet JSON attendu");
    let e = o.entry(k.to_string()).or_insert_with(|| json!([]));
    if !e.is_array() {
        *e = json!([]);
    }
    e.as_array_mut().unwrap()
}

/// Visite chaque emplacement JSON qui référence un accessor (source unique pour la
/// collecte des accessors utilisés et pour leur renumérotation).
fn visit_accessor_refs(g: &mut Value, f: &mut dyn FnMut(&mut Value)) {
    fn each(v: Option<&mut Value>, f: &mut dyn FnMut(&mut Value)) {
        if let Some(a) = v.and_then(Value::as_array_mut) {
            a.iter_mut().for_each(f);
        }
    }
    fn obj_vals(v: Option<&mut Value>, f: &mut dyn FnMut(&mut Value)) {
        if let Some(o) = v.and_then(Value::as_object_mut) {
            o.values_mut().for_each(f);
        }
    }
    each(g.get_mut("meshes"), &mut |m| {
        each(m.get_mut("primitives"), &mut |p| {
            obj_vals(p.get_mut("attributes"), f);
            if let Some(i) = p.get_mut("indices") {
                f(i);
            }
            each(p.get_mut("targets"), &mut |t| obj_vals(Some(t), f));
        });
    });
    each(g.get_mut("skins"), &mut |s| {
        if let Some(i) = s.get_mut("inverseBindMatrices") {
            f(i);
        }
    });
    each(g.get_mut("animations"), &mut |an| {
        each(an.get_mut("samplers"), &mut |s| {
            for k in ["input", "output"] {
                if let Some(i) = s.get_mut(k) {
                    f(i);
                }
            }
        });
    });
    each(g.get_mut("nodes"), &mut |n| {
        let inst = n
            .get_mut("extensions")
            .and_then(|e| e.get_mut("EXT_mesh_gpu_instancing"));
        obj_vals(inst.and_then(|e| e.get_mut("attributes")), f);
    });
}

const IDENT: [f64; 16] = [
    1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
];

/// a * b, colonne-major.
fn mat_mul(a: &[f64; 16], b: &[f64; 16]) -> [f64; 16] {
    let mut c = [0.0; 16];
    for col in 0..4 {
        for row in 0..4 {
            c[col * 4 + row] = (0..4).map(|k| a[k * 4 + row] * b[col * 4 + k]).sum();
        }
    }
    c
}

fn floats(v: Option<&Value>, n: usize) -> Option<Vec<f64>> {
    let a = v?.as_array()?;
    if a.len() != n {
        return None;
    }
    a.iter().map(Value::as_f64).collect()
}

/// Matrice locale d'un nœud (matrix, sinon T * R * S), colonne-major.
fn node_local(n: &Value) -> [f64; 16] {
    if let Some(m) = floats(n.get("matrix"), 16) {
        let mut o = [0.0; 16];
        o.copy_from_slice(&m);
        return o;
    }
    let s = floats(n.get("scale"), 3).unwrap_or(vec![1.0; 3]);
    let q = floats(n.get("rotation"), 4).unwrap_or(vec![0.0, 0.0, 0.0, 1.0]);
    let t = floats(n.get("translation"), 3).unwrap_or(vec![0.0; 3]);
    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    let r = [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y + z * w),
            2.0 * (x * z - y * w),
        ],
        [
            2.0 * (x * y - z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z + x * w),
        ],
        [
            2.0 * (x * z + y * w),
            2.0 * (y * z - x * w),
            1.0 - 2.0 * (x * x + y * y),
        ],
    ];
    let mut m = IDENT;
    for c in 0..3 {
        for row in 0..3 {
            m[c * 4 + row] = r[c][row] * s[c];
        }
        m[12 + c] = t[c];
    }
    m
}

impl Glb {
    pub fn load(path: &std::path::Path) -> Result<Glb, String> {
        let data = std::fs::read(path).map_err(|e| format!("{} : {e}", path.display()))?;
        Glb::from_bytes(&data)
    }

    pub fn from_bytes(data: &[u8]) -> Result<Glb, String> {
        if data.len() < 12 || &data[..4] != b"glTF" {
            return Err("pas un fichier GLB (magic)".into());
        }
        let version = rd32(data, 4);
        if version != 2 {
            return Err(format!("version GLB {version} non gérée"));
        }
        let total = (rd32(data, 8) as usize).min(data.len());
        let (mut off, mut gltf, mut binary): (usize, Option<Value>, Option<&[u8]>) =
            (12, None, None);
        while off + 8 <= total {
            let clen = rd32(data, off) as usize;
            let ctype = rd32(data, off + 4);
            let end = off + 8 + clen;
            if end > data.len() {
                return Err("chunk GLB tronqué".into());
            }
            let chunk = &data[off + 8..end];
            if ctype == CHUNK_JSON && gltf.is_none() {
                gltf = Some(
                    serde_json::from_slice(chunk)
                        .map_err(|e| format!("JSON glTF invalide : {e}"))?,
                );
            } else if ctype == CHUNK_BIN && binary.is_none() {
                binary = Some(chunk);
            }
            off = end + (4 - clen % 4) % 4;
        }
        let gltf = gltf.ok_or("chunk JSON absent")?;
        if !gltf.is_object() {
            return Err("JSON glTF : objet attendu à la racine".into());
        }
        let binary = binary.unwrap_or(&[]);
        let buffers = arr(&gltf, "buffers");
        if buffers.len() > 1 {
            return Err("plusieurs buffers non gérés".into());
        }
        if buffers.iter().any(|b| b.get("uri").is_some()) {
            return Err("buffer externe non géré (GLB autonome attendu)".into());
        }
        const COMPRESSED: [&str; 2] = ["KHR_draco_mesh_compression", "EXT_meshopt_compression"];
        for ext in COMPRESSED {
            let on = |v: &Value| v.get("extensions").is_some_and(|e| e.get(ext).is_some());
            if arr(&gltf, "extensionsRequired")
                .iter()
                .any(|e| e.as_str() == Some(ext))
                || arr(&gltf, "bufferViews").iter().any(on)
                || arr(&gltf, "meshes")
                    .iter()
                    .any(|m| arr(m, "primitives").iter().any(on))
            {
                return Err(format!("géométrie compressée ({ext}) non gérée"));
            }
        }

        let views = arr(&gltf, "bufferViews");
        let mut used_views = BTreeSet::new();
        let mut accs = Vec::new();
        for (i, a) in arr(&gltf, "accessors").iter().enumerate() {
            if a.get("sparse").is_some() {
                return Err(format!("accessor {i} : sparse non géré"));
            }
            let ctype = gu(a, "componentType").unwrap_or(0) as u32;
            let cs =
                comp_size(ctype).ok_or(format!("accessor {i} : componentType {ctype} inconnu"))?;
            let ncomp = a
                .get("type")
                .and_then(Value::as_str)
                .and_then(type_ncomp)
                .ok_or(format!("accessor {i} : type inconnu"))?;
            let count = gu(a, "count").ok_or(format!("accessor {i} : count absent"))?;
            let item = cs * ncomp;
            let size = count
                .checked_mul(item)
                .ok_or(format!("accessor {i} : count démesuré"))?;
            let mut out = vec![0u8; 0];
            match gu(a, "bufferView") {
                None => out = vec![0u8; size],
                Some(bvi) => {
                    let bv = views
                        .get(bvi)
                        .ok_or(format!("accessor {i} : bufferView {bvi} inexistant"))?;
                    used_views.insert(bvi);
                    let start =
                        gu(bv, "byteOffset").unwrap_or(0) + gu(a, "byteOffset").unwrap_or(0);
                    let stride = gu(bv, "byteStride").filter(|&s| s != 0).unwrap_or(item);
                    if count > 0 {
                        let need = (count - 1)
                            .checked_mul(stride)
                            .and_then(|x| x.checked_add(item))
                            .and_then(|x| x.checked_add(start))
                            .ok_or(format!("accessor {i} : dépassement"))?;
                        if need > binary.len() || stride < item {
                            return Err(format!("accessor {i} : hors du buffer binaire"));
                        }
                        if stride == item {
                            out = binary[start..start + size].to_vec();
                        } else {
                            out.reserve(size);
                            for k in 0..count {
                                out.extend_from_slice(
                                    &binary[start + k * stride..start + k * stride + item],
                                );
                            }
                        }
                    }
                }
            }
            accs.push(Acc {
                ctype,
                ncomp,
                data: out,
                minmax: false,
            });
        }
        let mut blobs = BTreeMap::new();
        for (i, bv) in views.iter().enumerate() {
            if !used_views.contains(&i) {
                let o = gu(bv, "byteOffset").unwrap_or(0);
                let l = gu(bv, "byteLength").unwrap_or(0);
                let end = o.checked_add(l).filter(|&e| e <= binary.len());
                let end = end.ok_or(format!("bufferView {i} : hors du buffer binaire"))?;
                blobs.insert(i, binary[o..end].to_vec());
            }
        }
        Ok(Glb {
            json: gltf,
            accs,
            blobs,
        })
    }

    /// Accessor décodé en f32 (à plat, `ncomp` valeurs par élément ; normalisation appliquée).
    pub fn accessor_f32(&self, acc: usize) -> Option<(Vec<f32>, usize)> {
        let a = self.accs.get(acc)?;
        let norm = self.json["accessors"][acc]["normalized"]
            .as_bool()
            .unwrap_or(false);
        let cs = comp_size(a.ctype)?;
        let it = a.data.chunks_exact(cs).map(|b| {
            let v = read_comp(a.ctype, b);
            let v = match (norm, a.ctype) {
                (true, 5120) => (v / 127.0).max(-1.0),
                (true, 5121) => v / 255.0,
                (true, 5122) => (v / 32767.0).max(-1.0),
                (true, 5123) => v / 65535.0,
                _ => v,
            };
            v as f32
        });
        Some((it.collect(), a.ncomp))
    }

    /// Accessor entier (indices) décodé en u32, sans perte.
    pub fn indices(&self, acc: usize) -> Option<Vec<u32>> {
        let a = self.accs.get(acc)?;
        let cs = comp_size(a.ctype)?;
        Some(
            a.data
                .chunks_exact(cs)
                .map(|b| read_comp(a.ctype, b) as u32)
                .collect(),
        )
    }

    /// Bytes of a buffer view that no accessor uses (embedded image).
    pub fn blob(&self, view: usize) -> Option<&[u8]> {
        self.blobs.get(&view).map(Vec::as_slice)
    }

    /// Index du matériau portant ce nom.
    pub fn material_index(&self, name: &str) -> Option<usize> {
        arr(&self.json, "materials")
            .iter()
            .position(|m| m.get("name").and_then(Value::as_str) == Some(name))
    }

    /// Noms des matériaux (dans l'ordre).
    pub fn material_names(&self) -> Vec<String> {
        let name = |m: &Value| {
            m.get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        arr(&self.json, "materials").iter().map(name).collect()
    }

    /// Toutes les primitives de tous les meshes.
    pub fn primitives(&self) -> Vec<PrimRef> {
        let mut out = Vec::new();
        for (mesh, m) in arr(&self.json, "meshes").iter().enumerate() {
            for (prim, p) in arr(m, "primitives").iter().enumerate() {
                out.push(PrimRef {
                    mesh,
                    prim,
                    material: gu(p, "material"),
                });
            }
        }
        out
    }

    fn vec3(&self, acc: usize, what: &str) -> Result<Vec<[f32; 3]>, String> {
        let (v, n) = self
            .accessor_f32(acc)
            .ok_or(format!("{what} : accessor {acc} inexistant"))?;
        if n != 3 {
            return Err(format!("{what} : VEC3 attendu"));
        }
        Ok(v.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect())
    }

    /// Géométrie d'une primitive : positions, normales (None si absentes), indices
    /// (générés 0..n si non indexée). Coordonnées locales du mesh.
    pub fn read_primitive(&self, p: PrimRef) -> Result<PrimGeom, String> {
        let prim = arr(&self.json, "meshes")
            .get(p.mesh)
            .and_then(|m| arr(m, "primitives").get(p.prim))
            .ok_or(format!("primitive {}/{} inexistante", p.mesh, p.prim))?;
        if gu(prim, "mode").unwrap_or(4) != 4 {
            return Err("seules les primitives TRIANGLES sont gérées".into());
        }
        let at = &prim["attributes"];
        let pos = self.vec3(
            gu(at, "POSITION").ok_or("primitive sans POSITION")?,
            "POSITION",
        )?;
        let nrm = match gu(at, "NORMAL") {
            Some(i) => Some(self.vec3(i, "NORMAL")?),
            None => None,
        };
        let idx = match gu(prim, "indices") {
            Some(i) => self
                .indices(i)
                .ok_or(format!("indices : accessor {i} inexistant"))?,
            None => (0..pos.len() as u32).collect(),
        };
        if idx.len() % 3 != 0 {
            return Err("nombre d'indices non multiple de 3".into());
        }
        if idx.iter().any(|&i| i as usize >= pos.len()) {
            return Err("indice hors bornes".into());
        }
        Ok((pos, nrm, idx))
    }

    /// Matrice monde 4x4 (colonne-major, comme glTF) de chaque mesh, composée depuis les
    /// scènes/nœuds (TRS ou matrix). Si un mesh est référencé par plusieurs nœuds, le premier.
    /// Identité si non référencé.
    pub fn mesh_world_matrices(&self) -> Vec<[f32; 16]> {
        let nodes = arr(&self.json, "nodes");
        let mut out: Vec<Option<[f64; 16]>> = vec![None; arr(&self.json, "meshes").len()];
        let scenes = arr(&self.json, "scenes");
        let roots: Vec<usize> = if scenes.is_empty() {
            // sans scène : les nœuds qui ne sont enfants de personne
            let kids: BTreeSet<usize> = nodes
                .iter()
                .flat_map(|n| {
                    arr(n, "children")
                        .iter()
                        .filter_map(|c| c.as_u64().map(|c| c as usize))
                })
                .collect();
            (0..nodes.len()).filter(|i| !kids.contains(i)).collect()
        } else {
            let s = scenes
                .get(gu(&self.json, "scene").unwrap_or(0))
                .unwrap_or(&scenes[0]);
            arr(s, "nodes")
                .iter()
                .filter_map(|c| c.as_u64().map(|c| c as usize))
                .collect()
        };
        // parcours en profondeur, ordre du document ; `seen` protège des cycles
        let mut seen = vec![false; nodes.len()];
        let mut stack: Vec<(usize, [f64; 16])> =
            roots.into_iter().rev().map(|r| (r, IDENT)).collect();
        while let Some((i, parent)) = stack.pop() {
            if i >= nodes.len() || seen[i] {
                continue;
            }
            seen[i] = true;
            let n = &nodes[i];
            let w = mat_mul(&parent, &node_local(n));
            if let Some(slot) = gu(n, "mesh").and_then(|m| out.get_mut(m)) {
                slot.get_or_insert(w);
            }
            for c in arr(n, "children").iter().rev() {
                if let Some(c) = c.as_u64() {
                    stack.push((c as usize, w));
                }
            }
        }
        out.iter()
            .map(|m| m.unwrap_or(IDENT).map(|x| x as f32))
            .collect()
    }

    fn add_accessor(
        &mut self,
        ctype: u32,
        ty: &str,
        ncomp: usize,
        data: Vec<u8>,
        minmax: bool,
    ) -> usize {
        // garde la table privée alignée sur le JSON même s'il a été modifié de l'extérieur
        let n = arr(&self.json, "accessors").len();
        self.accs.resize(
            n,
            Acc {
                ctype: F32,
                ncomp: 1,
                data: Vec::new(),
                minmax: false,
            },
        );
        let count = data.len() / (comp_size(ctype).unwrap() * ncomp);
        arr_mut(&mut self.json, "accessors")
            .push(json!({"componentType": ctype, "count": count, "type": ty}));
        self.accs.push(Acc {
            ctype,
            ncomp,
            data,
            minmax,
        });
        n
    }

    fn add_f32<const N: usize>(&mut self, v: &[[f32; N]], ty: &str, minmax: bool) -> usize {
        let data = v.iter().flatten().flat_map(|x| x.to_le_bytes()).collect();
        self.add_accessor(F32, ty, N, data, minmax)
    }

    /// Remplace la géométrie de la primitive (nouveaux accessors POSITION, NORMAL,
    /// TEXCOORD_0, TANGENT (vec4), indices u32 ou u16 si possible).
    ///
    /// Les autres attributs de la primitive (COLOR_n, TEXCOORD_1, JOINTS…) et ses morph
    /// targets sont retirés : ils portaient l'ancien nombre de sommets. Panique si la
    /// primitive n'existe pas.
    pub fn set_geometry(
        &mut self,
        p: PrimRef,
        pos: &[[f32; 3]],
        nrm: &[[f32; 3]],
        idx: &[u32],
        uv: Option<&[[f32; 2]]>,
        tangent: Option<&[[f32; 4]]>,
    ) {
        let mut at = serde_json::Map::new();
        at.insert("POSITION".into(), json!(self.add_f32(pos, "VEC3", true)));
        at.insert("NORMAL".into(), json!(self.add_f32(nrm, "VEC3", false)));
        if let Some(uv) = uv {
            at.insert("TEXCOORD_0".into(), json!(self.add_f32(uv, "VEC2", false)));
        }
        if let Some(t) = tangent {
            at.insert("TANGENT".into(), json!(self.add_f32(t, "VEC4", false)));
        }
        // 65535 est la valeur de « primitive restart » en u16 : indice max autorisé 65534.
        // Un indice hors bornes reste en u32 (pas de troncature) pour que `validate` le voie.
        let ia = if pos.len() <= 65535 && idx.iter().all(|&i| i < 65535) {
            self.add_accessor(
                5123,
                "SCALAR",
                1,
                idx.iter().flat_map(|&i| (i as u16).to_le_bytes()).collect(),
                false,
            )
        } else {
            self.add_accessor(
                5125,
                "SCALAR",
                1,
                idx.iter().flat_map(|&i| i.to_le_bytes()).collect(),
                false,
            )
        };
        let prim = self
            .json
            .get_mut("meshes")
            .and_then(|m| m.get_mut(p.mesh))
            .and_then(|m| m.get_mut("primitives"))
            .and_then(|ps| ps.get_mut(p.prim))
            .and_then(Value::as_object_mut)
            .unwrap_or_else(|| {
                panic!("set_geometry : primitive {}/{} inexistante", p.mesh, p.prim)
            });
        prim.insert("attributes".into(), Value::Object(at));
        prim.insert("indices".into(), json!(ia));
        prim.insert("mode".into(), json!(4));
        prim.remove("targets");
    }

    /// Ajoute une image intégrée (mime "image/png" ou "image/jpeg") -> index d'image.
    pub fn add_image(&mut self, data: Vec<u8>, mime: &str, name: &str) -> usize {
        let views = arr_mut(&mut self.json, "bufferViews");
        views.push(json!({"buffer": 0, "byteLength": data.len()}));
        let bv = views.len() - 1;
        self.blobs.insert(bv, data);
        let mut img = json!({"bufferView": bv, "mimeType": mime});
        if !name.is_empty() {
            img["name"] = json!(name);
        }
        let imgs = arr_mut(&mut self.json, "images");
        imgs.push(img);
        imgs.len() - 1
    }

    /// Ajoute un sampler (wrap S/T identiques, mag LINEAR, min LINEAR_MIPMAP_LINEAR) -> index.
    /// Réutilise un sampler identique déjà présent.
    pub fn add_sampler(&mut self, wrap: u32) -> usize {
        let s = json!({"magFilter": LINEAR, "minFilter": LINEAR_MIPMAP_LINEAR, "wrapS": wrap, "wrapT": wrap});
        let samplers = arr_mut(&mut self.json, "samplers");
        if let Some(i) = samplers.iter().position(|x| *x == s) {
            return i;
        }
        samplers.push(s);
        samplers.len() - 1
    }

    pub fn add_texture(&mut self, image: usize, sampler: usize, name: &str) -> usize {
        let mut t = json!({"source": image, "sampler": sampler});
        if !name.is_empty() {
            t["name"] = json!(name);
        }
        let texs = arr_mut(&mut self.json, "textures");
        texs.push(t);
        texs.len() - 1
    }

    /// Branche les textures sur le matériau : baseColorTexture, metallicRoughnessTexture
    /// (ORM : G=rough, B=metal), occlusionTexture (même ORM, R), normalTexture ;
    /// met baseColorFactor à [1,1,1,a] (garde l'alpha), metallicFactor=1, roughnessFactor=1.
    ///
    /// Seuls les facteurs portés par une texture effectivement fournie sont remis à 1.
    /// Panique si le matériau n'existe pas.
    pub fn set_pbr_textures(
        &mut self,
        mat: usize,
        base: Option<usize>,
        orm: Option<usize>,
        normal: Option<usize>,
    ) {
        let m = self
            .json
            .get_mut("materials")
            .and_then(|m| m.get_mut(mat))
            .and_then(Value::as_object_mut)
            .unwrap_or_else(|| panic!("set_pbr_textures : matériau {mat} inexistant"));
        let pbr = m.entry("pbrMetallicRoughness").or_insert_with(|| json!({}));
        if !pbr.is_object() {
            *pbr = json!({});
        }
        if let Some(b) = base {
            let alpha = pbr["baseColorFactor"][3].as_f64().unwrap_or(1.0);
            pbr["baseColorTexture"] = json!({"index": b});
            pbr["baseColorFactor"] = json!([1.0, 1.0, 1.0, alpha]);
        }
        if let Some(o) = orm {
            pbr["metallicRoughnessTexture"] = json!({"index": o});
            pbr["metallicFactor"] = json!(1.0);
            pbr["roughnessFactor"] = json!(1.0);
            m.insert("occlusionTexture".into(), json!({"index": o}));
        }
        if let Some(n) = normal {
            m.insert("normalTexture".into(), json!({"index": n}));
        }
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>, String> {
        let mut g = self.json.clone();
        // 1) purge / renumérotation des accessors
        let (mut used, mut bad) = (BTreeSet::new(), false);
        visit_accessor_refs(&mut g, &mut |v| match v.as_u64() {
            Some(i) => {
                used.insert(i as usize);
            }
            None => bad = true,
        });
        if bad {
            return Err("référence d'accessor non entière".into());
        }
        let old_accs = arr(&self.json, "accessors");
        if let Some(&i) = used
            .iter()
            .find(|&&i| i >= self.accs.len() || i >= old_accs.len())
        {
            return Err(format!("accessor {i} référencé mais sans données"));
        }
        let remap: BTreeMap<usize, usize> = used
            .iter()
            .enumerate()
            .map(|(new, &old)| (old, new))
            .collect();
        visit_accessor_refs(&mut g, &mut |v| {
            *v = json!(remap[&(v.as_u64().unwrap() as usize)])
        });
        let (mut idx_acc, mut attr_acc, mut pos_acc) =
            (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
        for m in arr(&g, "meshes") {
            for p in arr(m, "primitives") {
                idx_acc.extend(gu(p, "indices"));
                pos_acc.extend(gu(&p["attributes"], "POSITION"));
                let objs = std::iter::once(&p["attributes"]).chain(arr(p, "targets"));
                for o in objs.filter_map(Value::as_object) {
                    attr_acc.extend(o.values().filter_map(|v| v.as_u64().map(|x| x as usize)));
                }
            }
        }

        // 2) reconstruction du buffer : un bufferView par accessor, aligné sur 4 octets
        let mut binary: Vec<u8> = Vec::new();
        let mut views: Vec<Value> = Vec::new();
        let mut push = |raw: &[u8], target: Option<u32>| -> usize {
            binary.resize(binary.len().next_multiple_of(4), 0);
            let mut v = json!({"buffer": 0, "byteOffset": binary.len(), "byteLength": raw.len()});
            if let Some(t) = target {
                v["target"] = json!(t);
            }
            binary.extend_from_slice(raw);
            views.push(v);
            views.len() - 1
        };
        let mut new_accs = Vec::new();
        for (new, &old) in used.iter().enumerate() {
            let acc = &self.accs[old];
            let mut a = old_accs[old]
                .as_object()
                .cloned()
                .ok_or(format!("accessor {old} : objet attendu"))?;
            let had_minmax = a.contains_key("min") || a.contains_key("max") || acc.minmax;
            for k in ["bufferView", "byteOffset", "min", "max"] {
                a.remove(k);
            }
            let cs =
                comp_size(acc.ctype).ok_or(format!("accessor {old} : componentType inconnu"))?;
            let count = acc.data.len() / (cs * acc.ncomp);
            if count == 0 {
                return Err(format!(
                    "accessor {old} : vide (count = 0 interdit en glTF)"
                ));
            }
            a.insert("count".into(), json!(count));
            let target = if idx_acc.contains(&new) {
                Some(ELEMENT_ARRAY_BUFFER)
            } else if attr_acc.contains(&new) {
                Some(ARRAY_BUFFER)
            } else {
                None
            };
            a.insert("bufferView".into(), json!(push(&acc.data, target)));
            let is_float = acc.ctype == F32;
            if is_float
                && acc
                    .data
                    .chunks_exact(4)
                    .any(|b| !read_comp(F32, b).is_finite())
            {
                return Err(format!("accessor {old} : contient NaN/inf"));
            }
            if had_minmax || pos_acc.contains(&new) {
                // min/max exacts : les f32 passent en f64 sans perte, les entiers restent entiers
                let (mut lo, mut hi) = (
                    vec![f64::INFINITY; acc.ncomp],
                    vec![f64::NEG_INFINITY; acc.ncomp],
                );
                for (k, b) in acc.data.chunks_exact(cs).enumerate() {
                    let v = read_comp(acc.ctype, b);
                    lo[k % acc.ncomp] = lo[k % acc.ncomp].min(v);
                    hi[k % acc.ncomp] = hi[k % acc.ncomp].max(v);
                }
                let num = |v: &f64| {
                    if is_float {
                        json!(*v)
                    } else {
                        json!(*v as i64)
                    }
                };
                a.insert("min".into(), Value::Array(lo.iter().map(num).collect()));
                a.insert("max".into(), Value::Array(hi.iter().map(num).collect()));
            }
            new_accs.push(Value::Object(a));
        }
        // 3) blobs (images…) : bufferViews alignés, renumérotés
        let mut bv_remap = BTreeMap::new();
        for (&old, blob) in &self.blobs {
            if blob.is_empty() {
                return Err(format!("bufferView {old} : vide"));
            }
            bv_remap.insert(old, push(blob, None));
        }
        binary.resize(binary.len().next_multiple_of(4), 0);
        for (i, img) in arr_mut(&mut g, "images").iter_mut().enumerate() {
            if let Some(bv) = gu(img, "bufferView") {
                let new = bv_remap
                    .get(&bv)
                    .ok_or(format!("image {i} : bufferView {bv} sans données"))?;
                img["bufferView"] = json!(new);
            }
        }
        let root = g
            .as_object_mut()
            .ok_or("JSON glTF : objet attendu à la racine")?;
        // glTF interdit les tableaux vides : on retire les clés devenues sans objet
        let mut set = |k: &str, v: Vec<Value>| {
            if v.is_empty() {
                root.remove(k);
            } else {
                root.insert(k.into(), Value::Array(v));
            }
        };
        set("accessors", new_accs);
        set("bufferViews", views);
        set(
            "buffers",
            if binary.is_empty() {
                vec![]
            } else {
                vec![json!({"byteLength": binary.len()})]
            },
        );
        if root
            .get("images")
            .and_then(Value::as_array)
            .is_some_and(|a| a.is_empty())
        {
            root.remove("images");
        }

        let mut js = serde_json::to_vec(&g).map_err(|e| e.to_string())?;
        js.resize(js.len().next_multiple_of(4), b' ');
        let total = 12
            + 8
            + js.len()
            + if binary.is_empty() {
                0
            } else {
                8 + binary.len()
            };
        let total32 = u32::try_from(total).map_err(|_| "GLB > 4 Gio")?;
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(b"glTF");
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&total32.to_le_bytes());
        out.extend_from_slice(&(js.len() as u32).to_le_bytes());
        out.extend_from_slice(&CHUNK_JSON.to_le_bytes());
        out.extend_from_slice(&js);
        if !binary.is_empty() {
            out.extend_from_slice(&(binary.len() as u32).to_le_bytes());
            out.extend_from_slice(&CHUNK_BIN.to_le_bytes());
            out.extend_from_slice(&binary);
        }
        Ok(out)
    }

    pub fn save(&self, path: &std::path::Path) -> Result<(), String> {
        let data = self.to_bytes()?;
        std::fs::write(path, data).map_err(|e| format!("{} : {e}", path.display()))
    }
}

/// Validation structurelle d'un fichier GLB écrit : en-têtes, longueurs de chunks,
/// alignements (4 o), bufferViews dans le buffer, accessors dans leur bufferView, count
/// cohérent, min/max présents pour POSITION et exacts, indices < nombre de sommets,
/// TEXCOORD/NORMAL/TANGENT de même count que POSITION, textures/images/samplers référencés
/// existants. Renvoie la liste des problèmes (vide = OK).
pub fn validate(path: &std::path::Path) -> Vec<String> {
    match std::fs::read(path) {
        Ok(d) => validate_bytes(&d),
        Err(e) => vec![format!("lecture impossible : {e}")],
    }
}

/// Accessor vu par le validateur (relu depuis le fichier, indépendamment de `Glb`).
struct VAcc {
    ctype: u32,
    ty: String,
    ncomp: usize,
    count: usize,
    normalized: bool,
    view: Option<usize>,
    has_min: bool,
    /// valeurs brutes à plat ; None si illisible
    vals: Option<Vec<f64>>,
}

pub fn validate_bytes(data: &[u8]) -> Vec<String> {
    let mut errs: Vec<String> = Vec::new();
    macro_rules! e {
        ($($t:tt)*) => { errs.push(format!($($t)*)) };
    }
    // ---- conteneur
    if data.len() < 12 || &data[..4] != b"glTF" {
        return vec!["magic : pas un fichier GLB".into()];
    }
    if rd32(data, 4) != 2 {
        e!("version GLB {} != 2", rd32(data, 4));
    }
    let total = rd32(data, 8) as usize;
    if total != data.len() {
        e!(
            "longueur d'en-tête {total} != taille du fichier {}",
            data.len()
        );
    }
    if !total.is_multiple_of(4) {
        e!("longueur totale non multiple de 4");
    }
    let (mut off, mut n, mut jchunk, mut bin): (usize, usize, Option<&[u8]>, Option<&[u8]>) =
        (12, 0, None, None);
    while off < data.len() {
        if off + 8 > data.len() {
            e!("en-tête de chunk tronqué à l'octet {off}");
            break;
        }
        let (clen, ctype) = (rd32(data, off) as usize, rd32(data, off + 4));
        let end = off + 8 + clen;
        if clen % 4 != 0 {
            e!("chunk {n} : longueur {clen} non multiple de 4");
        }
        if end > data.len() {
            e!("chunk {n} : dépasse la fin du fichier");
            break;
        }
        let body = &data[off + 8..end];
        match (n, ctype) {
            (0, CHUNK_JSON) => jchunk = Some(body),
            (0, _) => e!("le premier chunk n'est pas JSON"),
            (1, CHUNK_BIN) => bin = Some(body),
            (_, CHUNK_JSON) | (_, CHUNK_BIN) => e!("chunk {n} : JSON/BIN dupliqué ou mal placé"),
            _ => {}
        }
        n += 1;
        off = end + (4 - clen % 4) % 4;
    }
    let Some(jchunk) = jchunk else {
        e!("chunk JSON absent");
        return errs;
    };
    if jchunk.is_empty() {
        e!("chunk JSON vide");
    }
    let trimmed = jchunk.iter().rposition(|&b| b != b' ').map_or(0, |p| p + 1);
    if jchunk[..trimmed]
        .last()
        .is_some_and(|b| b.is_ascii_whitespace() || *b == 0)
    {
        e!("chunk JSON : bourrage autre que des espaces");
    }
    let g: Value = match serde_json::from_slice(jchunk) {
        Ok(v) => v,
        Err(err) => {
            e!("JSON invalide : {err}");
            return errs;
        }
    };
    if !g.is_object() {
        e!("JSON : objet attendu à la racine");
        return errs;
    }
    if g["asset"]["version"].as_str() != Some("2.0") {
        e!("asset.version != \"2.0\"");
    }
    for k in [
        "accessors",
        "bufferViews",
        "buffers",
        "images",
        "materials",
        "meshes",
        "nodes",
        "samplers",
        "scenes",
        "textures",
    ] {
        if let Some(v) = g.get(k) {
            match v.as_array() {
                None => e!("{k} : tableau attendu"),
                Some(a) if a.is_empty() => e!("{k} : tableau vide interdit"),
                Some(a) if a.iter().any(|x| !x.is_object()) => e!("{k} : élément non objet"),
                _ => {}
            }
        }
    }
    // ---- extensions
    let ext_used: BTreeSet<&str> = arr(&g, "extensionsUsed")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    for x in arr(&g, "extensionsRequired")
        .iter()
        .filter_map(Value::as_str)
    {
        if !ext_used.contains(x) {
            e!("extension requise {x} absente de extensionsUsed");
        }
    }
    let mut found = BTreeSet::new();
    fn scan<'a>(v: &'a Value, found: &mut BTreeSet<&'a str>) {
        match v {
            Value::Object(o) => {
                for (k, x) in o {
                    match x.as_object() {
                        Some(e) if k == "extensions" => {
                            found.extend(e.keys().map(String::as_str));
                            e.values().for_each(|y| scan(y, found));
                        }
                        _ if k == "extras" => {}
                        _ => scan(x, found),
                    }
                }
            }
            Value::Array(a) => a.iter().for_each(|x| scan(x, found)),
            _ => {}
        }
    }
    scan(&g, &mut found);
    for x in found {
        if !ext_used.contains(x) {
            e!("extension {x} utilisée mais absente de extensionsUsed");
        }
        if x == "KHR_draco_mesh_compression" || x == "EXT_meshopt_compression" {
            e!("extension {x} : géométrie compressée non vérifiable");
        }
    }
    // ---- buffer
    let buffers = arr(&g, "buffers");
    if buffers.len() > 1 {
        e!("plusieurs buffers (un seul buffer intégré attendu)");
    }
    let blen = bin.map_or(0, |b| b.len());
    let mut buf_len = 0usize;
    if let Some(b) = buffers.first() {
        if b.get("uri").is_some() {
            e!("buffers[0] : uri externe (GLB autonome attendu)");
        }
        match gu(b, "byteLength") {
            None | Some(0) => e!("buffers[0].byteLength absent ou nul"),
            Some(l) => {
                buf_len = l;
                if bin.is_none() {
                    e!("buffers[0] sans chunk BIN");
                } else if l > blen || blen - l > 3 {
                    e!("buffers[0].byteLength {l} incohérent avec le chunk BIN ({blen})");
                }
            }
        }
    } else if bin.is_some() {
        e!("chunk BIN sans buffers[0]");
    }
    let binary = &bin.unwrap_or(&[])[..buf_len.min(blen)];
    if bin.is_some_and(|b| b[binary.len()..].iter().any(|&x| x != 0)) {
        e!("chunk BIN : bourrage non nul");
    }
    // ---- bufferViews
    let views = arr(&g, "bufferViews");
    let mut view_ok = vec![true; views.len()];
    for (i, v) in views.iter().enumerate() {
        if gu(v, "buffer") != Some(0) || buffers.is_empty() {
            e!("bufferView {i} : buffer inexistant");
            view_ok[i] = false;
        }
        let (o, l) = (
            gu(v, "byteOffset").unwrap_or(0),
            gu(v, "byteLength").unwrap_or(0),
        );
        if l == 0 {
            e!("bufferView {i} : byteLength absent ou nul");
            view_ok[i] = false;
        }
        if o.checked_add(l).is_none_or(|end| end > binary.len()) {
            e!("bufferView {i} dépasse le buffer");
            view_ok[i] = false;
        }
        if let Some(s) = v.get("byteStride")
            && !s
                .as_u64()
                .is_some_and(|s| (4..=252).contains(&s) && s % 4 == 0)
        {
            e!("bufferView {i} : byteStride invalide");
        }
        if let Some(t) = v.get("target")
            && !matches!(t.as_u64(), Some(34962 | 34963))
        {
            e!("bufferView {i} : target invalide");
        }
    }
    // ---- accessors
    let jaccs = arr(&g, "accessors");
    let mut accs: Vec<VAcc> = Vec::with_capacity(jaccs.len());
    for (i, a) in jaccs.iter().enumerate() {
        let ctype = gu(a, "componentType").unwrap_or(0) as u32;
        let ty = a["type"].as_str().unwrap_or("").to_string();
        let count = gu(a, "count").unwrap_or(0);
        let normalized = a["normalized"].as_bool().unwrap_or(false);
        let view = gu(a, "bufferView");
        let mut va = VAcc {
            ctype,
            ncomp: 0,
            count,
            normalized,
            view,
            has_min: false,
            vals: None,
            ty,
        };
        let (cs, nc) = (comp_size(ctype), type_ncomp(&va.ty));
        if cs.is_none() {
            e!("accessor {i} : componentType {ctype} invalide");
        }
        if nc.is_none() {
            e!("accessor {i} : type {:?} invalide", va.ty);
        }
        if count == 0 {
            e!("accessor {i} : count absent ou nul");
        }
        if normalized && matches!(ctype, 5125 | 5126) {
            e!("accessor {i} : normalized sur un type non normalisable");
        }
        if a.get("sparse").is_some() {
            e!("accessor {i} : sparse non vérifié par ce validateur");
        }
        let (Some(cs), Some(nc)) = (cs, nc) else {
            accs.push(va);
            continue;
        };
        va.ncomp = nc;
        let item = cs * nc;
        let aoff = gu(a, "byteOffset").unwrap_or(0);
        match view {
            None => {
                if a.get("byteOffset").is_some() {
                    e!("accessor {i} : byteOffset sans bufferView");
                }
                if a.get("sparse").is_none() {
                    va.vals = Some(vec![0.0; count.saturating_mul(nc).min(1 << 28)]);
                }
            }
            Some(bvi) => match views.get(bvi) {
                None => e!("accessor {i} : bufferView {bvi} inexistant"),
                Some(_) if !view_ok[bvi] => e!("accessor {i} : bufferView {bvi} invalide"),
                Some(v) => {
                    let (voff, vlen) = (
                        gu(v, "byteOffset").unwrap_or(0),
                        gu(v, "byteLength").unwrap_or(0),
                    );
                    let stride = gu(v, "byteStride").unwrap_or(item);
                    if !aoff.is_multiple_of(cs) || !(voff + aoff).is_multiple_of(cs) {
                        e!("accessor {i} non aligné sur {cs} octets");
                    }
                    if voff % 4 != 0 {
                        e!("accessor {i} : bufferView {bvi} non aligné sur 4 octets");
                    }
                    if stride < item || !stride.is_multiple_of(cs) {
                        e!(
                            "accessor {i} : byteStride {stride} incompatible avec l'élément ({item} o)"
                        );
                    } else if count > 0 {
                        let need = (count - 1)
                            .checked_mul(stride)
                            .and_then(|x| x.checked_add(item))
                            .and_then(|x| x.checked_add(aoff));
                        if need.is_none_or(|n| n > vlen) {
                            e!("accessor {i} dépasse son bufferView");
                        } else {
                            let start = voff + aoff;
                            let mut vals = Vec::with_capacity(count * nc);
                            for k in 0..count {
                                let row = &binary[start + k * stride..start + k * stride + item];
                                vals.extend(row.chunks_exact(cs).map(|b| read_comp(ctype, b)));
                            }
                            va.vals = Some(vals);
                        }
                    }
                }
            },
        }
        if let Some(vals) = &va.vals
            && vals.iter().any(|v| !v.is_finite())
        {
            e!("accessor {i} contient NaN/inf");
        }
        // min/max : par paire, de longueur ncomp, exacts
        let (mn, mx) = (a.get("min"), a.get("max"));
        va.has_min = mn.is_some() && mx.is_some();
        if mn.is_some() != mx.is_some() {
            e!("accessor {i} : min et max doivent aller ensemble");
        }
        for (name, bound, is_min) in [("min", mn, true), ("max", mx, false)] {
            let Some(bound) = bound else { continue };
            let Some(b) = floats(Some(bound), nc) else {
                e!("accessor {i} : {name} n'a pas {nc} nombres");
                continue;
            };
            let Some(vals) = va.vals.as_ref().filter(|v| !v.is_empty()) else {
                continue;
            };
            for (c, &declared) in b.iter().enumerate() {
                let col = vals.iter().skip(c).step_by(nc).copied();
                let real = if is_min {
                    col.fold(f64::INFINITY, f64::min)
                } else {
                    col.fold(f64::NEG_INFINITY, f64::max)
                };
                let declared = if ctype == F32 {
                    declared as f32 as f64
                } else {
                    declared
                };
                if declared != real {
                    e!("accessor {i} : {name}[{c}] faux (déclaré {declared}, réel {real})");
                }
            }
        }
        accs.push(va);
    }
    // ---- matériaux / textures / images / samplers
    let (mats, texs, imgs, samps) = (
        arr(&g, "materials"),
        arr(&g, "textures"),
        arr(&g, "images"),
        arr(&g, "samplers"),
    );
    // (matériau, jeu de coordonnées UV requis)
    let mut mat_texcoords: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); mats.len()];
    for (i, m) in mats.iter().enumerate() {
        let name = m["name"].as_str().unwrap_or("?");
        let pbr = &m["pbrMetallicRoughness"];
        let infos = [
            ("baseColorTexture", pbr.get("baseColorTexture")),
            (
                "metallicRoughnessTexture",
                pbr.get("metallicRoughnessTexture"),
            ),
            ("normalTexture", m.get("normalTexture")),
            ("occlusionTexture", m.get("occlusionTexture")),
            ("emissiveTexture", m.get("emissiveTexture")),
        ];
        for (k, info) in infos {
            let Some(info) = info else { continue };
            match gu(info, "index") {
                Some(t) if t < texs.len() => {}
                _ => e!("matériau {i} ({name}) : {k} -> texture inexistante"),
            }
            mat_texcoords[i].insert(gu(info, "texCoord").unwrap_or(0));
        }
        let unit = |v: f64| (0.0..=1.0).contains(&v);
        if let Some(f) = pbr.get("baseColorFactor")
            && !floats(Some(f), 4).is_some_and(|f| f.iter().all(|&x| unit(x)))
        {
            e!("matériau {i} ({name}) : baseColorFactor invalide");
        }
        for k in ["metallicFactor", "roughnessFactor"] {
            if let Some(f) = pbr.get(k)
                && !f.as_f64().is_some_and(unit)
            {
                e!("matériau {i} ({name}) : {k} hors [0,1]");
            }
        }
        if let Some(f) = m.get("emissiveFactor")
            && !floats(Some(f), 3).is_some_and(|f| f.iter().all(|&x| unit(x)))
        {
            e!("matériau {i} ({name}) : emissiveFactor invalide");
        }
        if let Some(a) = m.get("alphaMode")
            && !matches!(a.as_str(), Some("OPAQUE" | "MASK" | "BLEND"))
        {
            e!("matériau {i} ({name}) : alphaMode invalide");
        }
    }
    for (i, t) in texs.iter().enumerate() {
        if let Some(s) = t.get("source")
            && s.as_u64().is_none_or(|s| (s as usize) >= imgs.len())
        {
            e!("texture {i} : image source inexistante");
        }
        if let Some(s) = t.get("sampler")
            && s.as_u64().is_none_or(|s| (s as usize) >= samps.len())
        {
            e!("texture {i} : sampler inexistant");
        }
    }
    for (i, s) in samps.iter().enumerate() {
        let bad = |k: &str, ok: &[u64]| {
            s.get(k)
                .is_some_and(|v| !v.as_u64().is_some_and(|v| ok.contains(&v)))
        };
        if bad("magFilter", &[9728, 9729])
            || bad("minFilter", &[9728, 9729, 9984, 9985, 9986, 9987])
        {
            e!("sampler {i} : filtre invalide");
        }
        if bad("wrapS", &[33071, 33648, 10497]) || bad("wrapT", &[33071, 33648, 10497]) {
            e!("sampler {i} : wrap invalide");
        }
    }
    let mut image_views = BTreeSet::new();
    for (i, img) in imgs.iter().enumerate() {
        match (img.get("uri"), gu(img, "bufferView")) {
            (Some(_), Some(_)) => e!("image {i} : uri et bufferView à la fois"),
            (None, None) => e!("image {i} : ni uri ni bufferView"),
            (Some(_), None) => {}
            (None, Some(bv)) => {
                let Some(v) = views.get(bv).filter(|_| view_ok[bv]) else {
                    e!("image {i} : bufferView {bv} inexistant ou invalide");
                    continue;
                };
                image_views.insert(bv);
                if v.get("target").is_some() || v.get("byteStride").is_some() {
                    e!("image {i} : bufferView avec target/byteStride");
                }
                let o = gu(v, "byteOffset").unwrap_or(0);
                let bytes = &binary[o..o + gu(v, "byteLength").unwrap_or(0)];
                match img["mimeType"].as_str() {
                    Some("image/png") => {
                        if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                            e!("image {i} : signature != image/png");
                        } else if let Err(err) =
                            png::Decoder::new(std::io::Cursor::new(bytes)).read_info()
                        {
                            e!("image {i} : PNG illisible ({err})");
                        }
                    }
                    Some("image/jpeg") => {
                        if !bytes.starts_with(b"\xff\xd8\xff") {
                            e!("image {i} : signature != image/jpeg");
                        } else if !bytes.ends_with(b"\xff\xd9") {
                            e!("image {i} : JPEG sans marqueur de fin");
                        }
                    }
                    Some(other) => e!("image {i} : mimeType {other} non géré"),
                    None => e!("image {i} : mimeType absent (requis avec bufferView)"),
                }
            }
        }
    }
    // ---- meshes
    let meshes = arr(&g, "meshes");
    // usage de chaque bufferView : (indices, accessors d'attributs)
    let mut view_idx = vec![false; views.len()];
    let mut view_vtx: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); views.len()];
    for (mi, m) in meshes.iter().enumerate() {
        let prims = arr(m, "primitives");
        if prims.is_empty() {
            e!("mesh {mi} : sans primitive");
        }
        for (pi, p) in prims.iter().enumerate() {
            let w = format!("mesh {mi} prim {pi}");
            let mode = match p.get("mode") {
                None => 4,
                Some(v) => v.as_u64().filter(|&x| x <= 6).unwrap_or_else(|| {
                    e!("{w} : mode invalide");
                    4
                }),
            };
            let Some(at) = p
                .get("attributes")
                .and_then(Value::as_object)
                .filter(|o| !o.is_empty())
            else {
                e!("{w} : attributes absent ou vide");
                continue;
            };
            let mut nvert: Option<usize> = None;
            for (sem, v) in at {
                let Some(a) = v.as_u64().and_then(|x| accs.get(x as usize)) else {
                    e!("{w} : {sem} -> accessor inexistant");
                    continue;
                };
                let ai = v.as_u64().unwrap() as usize;
                match a.view {
                    Some(bv) if bv < views.len() => {
                        view_vtx[bv].insert(ai);
                    }
                    _ => {}
                }
                match nvert {
                    None => nvert = Some(a.count),
                    Some(n) if n != a.count => {
                        e!("{w} : {sem} a {} éléments, attendu {n}", a.count)
                    }
                    _ => {}
                }
                let f = a.ctype == F32;
                let un = a.normalized && matches!(a.ctype, 5121 | 5123);
                let base = sem.split('_').next().unwrap_or("");
                let indexed = sem
                    .split_once('_')
                    .is_some_and(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
                let ok = match (sem.as_str(), base) {
                    ("POSITION" | "NORMAL", _) => a.ty == "VEC3" && f,
                    ("TANGENT", _) => a.ty == "VEC4" && f,
                    (_, "TEXCOORD") if indexed => a.ty == "VEC2" && (f || un),
                    (_, "COLOR") if indexed => (a.ty == "VEC3" || a.ty == "VEC4") && (f || un),
                    (_, "JOINTS") if indexed => {
                        a.ty == "VEC4" && !a.normalized && matches!(a.ctype, 5121 | 5123)
                    }
                    (_, "WEIGHTS") if indexed => a.ty == "VEC4" && (f || un),
                    _ if sem.starts_with('_') => true,
                    _ => {
                        e!("{w} : sémantique d'attribut {sem} inconnue");
                        true
                    }
                };
                if !ok {
                    e!("{w} : {sem} de type invalide ({} / {})", a.ty, a.ctype);
                }
                if sem == "POSITION" && !a.has_min {
                    e!("{w} : POSITION sans min/max");
                }
                if (sem == "NORMAL" || sem == "TANGENT")
                    && ok
                    && let Some(vals) = &a.vals
                {
                    let mut worst = 0.0f64;
                    let mut bad_w = false;
                    for r in vals.chunks_exact(a.ncomp) {
                        let d = ((r[0] * r[0] + r[1] * r[1] + r[2] * r[2]).sqrt() - 1.0).abs();
                        // d NaN (déjà signalé) : max() l'ignore
                        worst = worst.max(d);
                        bad_w |= sem == "TANGENT" && r[3] != 1.0 && r[3] != -1.0;
                    }
                    if worst > 5e-3 {
                        e!("{w} : {sem} non unitaire (écart {worst:.4})");
                    }
                    if bad_w {
                        e!("{w} : TANGENT.w != ±1");
                    }
                }
            }
            let Some(nvert) = at
                .get("POSITION")
                .and_then(Value::as_u64)
                .and_then(|x| accs.get(x as usize))
                .map(|a| a.count)
            else {
                e!("{w} : POSITION absente");
                continue;
            };
            let mut nelem = nvert;
            if let Some(iv) = p.get("indices") {
                match iv.as_u64().and_then(|x| accs.get(x as usize)) {
                    None => e!("{w} : indices -> accessor inexistant"),
                    Some(ia) => {
                        nelem = ia.count;
                        match ia.view {
                            Some(bv) if bv < views.len() => {
                                view_idx[bv] = true;
                                if views[bv].get("byteStride").is_some() {
                                    e!("{w} : bufferView d'indices avec byteStride");
                                }
                            }
                            Some(_) => {}
                            None => e!("{w} : indices sans bufferView"),
                        }
                        if ia.ty != "SCALAR"
                            || !matches!(ia.ctype, 5121 | 5123 | 5125)
                            || ia.normalized
                        {
                            e!("{w} : indices de type invalide ({} / {})", ia.ty, ia.ctype);
                        } else if let Some(vals) = &ia.vals {
                            let mx = vals.iter().copied().fold(0.0, f64::max);
                            if mx >= nvert as f64 {
                                e!("{w} : indice hors bornes ({mx} >= {nvert})");
                            }
                            let restart = match ia.ctype {
                                5121 => 255.0,
                                5123 => 65535.0,
                                _ => 4294967295.0,
                            };
                            if vals.contains(&restart) {
                                e!("{w} : indice = valeur de restart");
                            }
                        }
                    }
                }
            }
            let count_ok = match mode {
                1 => nelem % 2 == 0,
                2 | 3 => nelem >= 2,
                4 => nelem % 3 == 0,
                5 | 6 => nelem >= 3,
                _ => true,
            };
            if !count_ok || nelem == 0 {
                e!("{w} : nombre d'éléments {nelem} incompatible avec le mode {mode}");
            }
            for (ti, t) in arr(p, "targets").iter().enumerate() {
                for (sem, v) in t.as_object().into_iter().flatten() {
                    match v.as_u64().and_then(|x| accs.get(x as usize)) {
                        None => e!("{w} : target {ti} {sem} -> accessor inexistant"),
                        Some(a) if a.count != nvert => {
                            e!("{w} : target {ti} {sem} de taille différente")
                        }
                        _ => {}
                    }
                }
            }
            if let Some(mv) = p.get("material") {
                match mv.as_u64().map(|x| x as usize).filter(|&x| x < mats.len()) {
                    None => e!("{w} : matériau inexistant"),
                    Some(mat) => {
                        for tc in &mat_texcoords[mat] {
                            if !at.contains_key(&format!("TEXCOORD_{tc}")) {
                                e!(
                                    "{w} : matériau texturé ({}) sans TEXCOORD_{tc}",
                                    mats[mat]["name"].as_str().unwrap_or("?")
                                );
                            }
                        }
                        if mats[mat].get("normalTexture").is_some() && !at.contains_key("NORMAL") {
                            e!("{w} : normalTexture sans NORMAL");
                        }
                    }
                }
            }
        }
    }
    for (bv, v) in views.iter().enumerate() {
        let (is_idx, nvtx) = (view_idx[bv], view_vtx[bv].len());
        if is_idx && nvtx > 0 {
            e!("bufferView {bv} : utilisé à la fois pour des indices et des attributs");
        }
        if image_views.contains(&bv) && (is_idx || nvtx > 0) {
            e!("bufferView {bv} : partagé entre une image et de la géométrie");
        }
        match gu(v, "target") {
            Some(34963) if nvtx > 0 => {
                e!("bufferView {bv} : target ELEMENT_ARRAY_BUFFER sur des attributs")
            }
            Some(34962) if is_idx => e!("bufferView {bv} : target ARRAY_BUFFER sur des indices"),
            _ => {}
        }
        if nvtx > 1 && v.get("byteStride").is_none() {
            e!("bufferView {bv} : byteStride requis (plusieurs accessors d'attributs)");
        }
    }
    // ---- nœuds / scènes / skins / animations
    let nodes = arr(&g, "nodes");
    let mut parent: Vec<Option<usize>> = vec![None; nodes.len()];
    for (i, nd) in nodes.iter().enumerate() {
        for (k, len) in [
            ("mesh", meshes.len()),
            ("skin", arr(&g, "skins").len()),
            ("camera", arr(&g, "cameras").len()),
        ] {
            if nd
                .get(k)
                .is_some_and(|v| v.as_u64().is_none_or(|v| (v as usize) >= len))
            {
                e!("nœud {i} : {k} inexistant");
            }
        }
        for c in arr(nd, "children") {
            match c
                .as_u64()
                .map(|c| c as usize)
                .filter(|&c| c < nodes.len() && c != i)
            {
                None => e!("nœud {i} : enfant invalide"),
                Some(c) if parent[c].is_some() => e!("nœud {c} : plusieurs parents"),
                Some(c) => parent[c] = Some(i),
            }
        }
        if let Some(m) = nd.get("matrix") {
            if floats(Some(m), 16).is_none() {
                e!("nœud {i} : matrix invalide");
            }
            if ["translation", "rotation", "scale"]
                .iter()
                .any(|k| nd.get(*k).is_some())
            {
                e!("nœud {i} : matrix et TRS à la fois");
            }
        }
        for (k, len) in [("translation", 3), ("scale", 3), ("rotation", 4)] {
            if let Some(v) = nd.get(k) {
                match floats(Some(v), len) {
                    None => e!("nœud {i} : {k} invalide"),
                    Some(q)
                        if k == "rotation"
                            && (q.iter().map(|x| x * x).sum::<f64>().sqrt() - 1.0).abs() > 5e-3 =>
                    {
                        e!("nœud {i} : rotation non unitaire")
                    }
                    _ => {}
                }
            }
        }
    }
    for i in 0..nodes.len() {
        let (mut cur, mut steps) = (parent[i], 0);
        while let Some(pn) = cur {
            steps += 1;
            if steps > nodes.len() {
                e!("nœud {i} : cycle dans la hiérarchie");
                break;
            }
            cur = parent[pn];
        }
    }
    let scenes = arr(&g, "scenes");
    for (i, s) in scenes.iter().enumerate() {
        for r in arr(s, "nodes") {
            match r.as_u64().map(|r| r as usize).filter(|&r| r < nodes.len()) {
                None => e!("scène {i} : nœud inexistant"),
                Some(r) if parent[r].is_some() => e!("scène {i} : nœud {r} n'est pas une racine"),
                _ => {}
            }
        }
    }
    if g.get("scene")
        .is_some_and(|s| s.as_u64().is_none_or(|s| (s as usize) >= scenes.len()))
    {
        e!("scene : scène inexistante");
    }
    let acc_ok =
        |v: Option<&Value>| v.is_none_or(|v| v.as_u64().is_some_and(|x| (x as usize) < accs.len()));
    for (i, s) in arr(&g, "skins").iter().enumerate() {
        if !acc_ok(s.get("inverseBindMatrices")) {
            e!("skin {i} : inverseBindMatrices inexistant");
        }
        if arr(s, "joints")
            .iter()
            .any(|j| j.as_u64().is_none_or(|j| (j as usize) >= nodes.len()))
        {
            e!("skin {i} : joint inexistant");
        }
    }
    for (i, an) in arr(&g, "animations").iter().enumerate() {
        for s in arr(an, "samplers") {
            if s.get("input").is_none()
                || s.get("output").is_none()
                || !acc_ok(s.get("input"))
                || !acc_ok(s.get("output"))
            {
                e!("animation {i} : accessor de sampler inexistant");
            }
        }
    }
    errs
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    const SRC: &str = "/Users/remybarranco/Developer/forma/etagere.glb";

    fn out(name: &str) -> PathBuf {
        let dir = Path::new("/private/tmp/claude-501/s/459795951288/scratchpad/glbcheck");
        std::fs::create_dir_all(dir).unwrap();
        dir.join(name)
    }

    fn vertex_counts(g: &Glb) -> Vec<(usize, usize)> {
        g.primitives()
            .iter()
            .map(|&p| {
                g.read_primitive(p)
                    .map(|(pos, _, idx)| (pos.len(), idx.len()))
                    .unwrap()
            })
            .collect()
    }

    #[test]
    fn glb_load_lists() {
        let g = Glb::load(Path::new(SRC)).unwrap();
        let names = g.material_names();
        assert_eq!(names.len(), 11);
        assert_eq!(names[0], "acier_laque");
        assert_eq!(g.material_index("bouteille"), Some(1));
        assert_eq!(g.material_index("inexistant"), None);
        let prims = g.primitives();
        assert_eq!(prims.len(), 14);
        assert_eq!(prims[2].material, Some(1));
        let (pos, nrm, idx) = g.read_primitive(prims[0]).unwrap();
        assert_eq!((pos.len(), idx.len()), (21144, 52836));
        assert_eq!(nrm.unwrap().len(), pos.len());
        // le fichier d'origine passe le validateur tel quel
        assert_eq!(validate(Path::new(SRC)), Vec::<String>::new());
    }

    #[test]
    fn glb_world_matrices() {
        let g = Glb::load(Path::new(SRC)).unwrap();
        let m = g.mesh_world_matrices();
        assert_eq!(m.len(), 14);
        // mesh 1 : instancié (base_shelf sans transformation, puis shelf_n translatés) -> le premier
        assert_eq!(m[1], IDENT.map(|x| x as f32));
        // TRS : translation en 12..14, rotation de 90° autour de Z envoie X sur Y
        let h = (0.5f64).sqrt();
        let l = node_local(
            &json!({"translation": [1.0, 2.0, 3.0], "rotation": [0.0, 0.0, h, h], "scale": [2.0, 1.0, 1.0]}),
        );
        assert_eq!(&l[12..15], &[1.0, 2.0, 3.0]);
        assert!(l[0].abs() < 1e-12 && (l[1] - 2.0).abs() < 1e-12);
        let t = node_local(&json!({"translation": [5.0, 0.0, 0.0]}));
        assert_eq!(mat_mul(&t, &l)[12], 6.0);
    }

    #[test]
    fn glb_roundtrip() {
        let g = Glb::load(Path::new(SRC)).unwrap();
        let bytes = g.to_bytes().unwrap();
        let g2 = Glb::from_bytes(&bytes).unwrap();
        assert_eq!(g.material_names(), g2.material_names());
        assert_eq!(vertex_counts(&g), vertex_counts(&g2));
        for (a, b) in g.primitives().into_iter().zip(g2.primitives()) {
            let (pa, na, ia) = g.read_primitive(a).unwrap();
            let (pb, nb, ib) = g2.read_primitive(b).unwrap();
            let bits = |v: &[[f32; 3]]| v.iter().flatten().map(|x| x.to_bits()).collect::<Vec<_>>();
            assert_eq!(bits(&pa), bits(&pb));
            assert_eq!(bits(&na.unwrap()), bits(&nb.unwrap()));
            assert_eq!(ia, ib);
        }
        assert_eq!(g.json["nodes"], g2.json["nodes"]);
        assert_eq!(g.json["materials"], g2.json["materials"]);
        // idempotence : un second aller-retour donne les mêmes octets
        assert_eq!(g2.to_bytes().unwrap(), bytes);
        let path = out("roundtrip.glb");
        g2.save(&path).unwrap();
        assert_eq!(validate(&path), Vec::<String>::new());
    }

    fn tiny_png() -> Vec<u8> {
        let mut buf = Vec::new();
        let mut enc = png::Encoder::new(&mut buf, 4, 4);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().unwrap();
        let px: Vec<u8> = (0..48).map(|i| (i * 5) as u8).collect();
        w.write_image_data(&px).unwrap();
        w.finish().unwrap();
        buf
    }

    fn textured() -> Glb {
        let mut g = Glb::load(Path::new(SRC)).unwrap();
        let p = g.primitives()[0];
        // le matériau est partagé : toutes ses primitives reçoivent UV + tangentes
        for q in g
            .primitives()
            .into_iter()
            .filter(|q| q.material == p.material)
        {
            let (pos, nrm, idx) = g.read_primitive(q).unwrap();
            let uv: Vec<[f32; 2]> = pos.iter().map(|v| [v[0], v[1]]).collect();
            // tangente factice mais unitaire, w = +1
            let tan = vec![[1.0f32, 0.0, 0.0, 1.0]; pos.len()];
            g.set_geometry(q, &pos, nrm.as_ref().unwrap(), &idx, Some(&uv), Some(&tan));
        }
        let s = g.add_sampler(REPEAT);
        assert_eq!(g.add_sampler(REPEAT), s);
        assert_ne!(g.add_sampler(CLAMP_TO_EDGE), s);
        let img = g.add_image(tiny_png(), "image/png", "base");
        let img2 = g.add_image(tiny_png(), "image/png", "orm");
        let base = g.add_texture(img, s, "base");
        let orm = g.add_texture(img2, s, "orm");
        g.json["materials"][1]["pbrMetallicRoughness"]["baseColorFactor"][3] = json!(0.5);
        g.set_pbr_textures(1, Some(base), None, None);
        assert_eq!(
            g.json["materials"][1]["pbrMetallicRoughness"]["baseColorFactor"],
            json!([1.0, 1.0, 1.0, 0.5])
        );
        g.json["materials"][1] = Glb::load(Path::new(SRC)).unwrap().json["materials"][1].clone();
        g.set_pbr_textures(p.material.unwrap(), Some(base), Some(orm), Some(base));
        g
    }

    #[test]
    fn glb_textured() {
        let g = textured();
        let path = out("textured.glb");
        g.save(&path).unwrap();
        assert_eq!(validate(&path), Vec::<String>::new());
        let g2 = Glb::load(&path).unwrap();
        // par primitive retouchée : 3 anciens accessors purgés, 5 nouveaux
        let k = g
            .primitives()
            .iter()
            .filter(|q| q.material == Some(0))
            .count();
        assert!(k > 1);
        assert_eq!(
            g2.json["accessors"].as_array().unwrap().len(),
            42 - 3 * k + 5 * k
        );
        assert_eq!(g2.json["images"].as_array().unwrap().len(), 2);
        assert_eq!(g2.blobs.values().next().unwrap(), &tiny_png());
        let m = &g2.json["materials"][0];
        assert_eq!(m["pbrMetallicRoughness"]["metallicFactor"], json!(1.0));
        assert_eq!(
            m["occlusionTexture"]["index"],
            m["pbrMetallicRoughness"]["metallicRoughnessTexture"]["index"]
        );
        assert!(m["normalTexture"]["index"].is_u64());
        let prim = &g2.json["meshes"][0]["primitives"][0];
        let acc = |k: &str| &g2.json["accessors"][prim["attributes"][k].as_u64().unwrap() as usize];
        assert_eq!(acc("TEXCOORD_0")["type"], "VEC2");
        assert_eq!(acc("TANGENT")["type"], "VEC4");
        assert!(acc("POSITION")["min"].is_array());
        assert_eq!(
            g2.json["accessors"][prim["indices"].as_u64().unwrap() as usize]["componentType"],
            5123
        );
        assert_eq!(vertex_counts(&g), vertex_counts(&g2));
        // idempotence après modification
        assert_eq!(g2.to_bytes().unwrap(), std::fs::read(&path).unwrap());
    }

    /// Le validateur doit réellement détecter les fichiers cassés.
    #[test]
    fn glb_validate_detects() {
        let good = textured().to_bytes().unwrap();
        assert!(validate_bytes(&good).is_empty());
        let has = |d: &[u8], what: &str| {
            let errs = validate_bytes(d);
            assert!(
                errs.iter().any(|x| x.contains(what)),
                "attendu {what:?}, obtenu {errs:?}"
            );
        };
        let bin0 = 20 + rd32(&good, 12) as usize + 8;
        let g = Glb::from_bytes(&good).unwrap();
        let view_off = |acc: usize| {
            let bv = g.json["accessors"][acc]["bufferView"].as_u64().unwrap() as usize;
            bin0 + g.json["bufferViews"][bv]["byteOffset"].as_u64().unwrap() as usize
        };
        let prim = &g.json["meshes"][0]["primitives"][0];
        let at = |k: &str| prim["attributes"][k].as_u64().unwrap() as usize;
        // position modifiée -> max faux
        let mut d = good.clone();
        let o = view_off(at("POSITION"));
        d[o..o + 4].copy_from_slice(&1000f32.to_le_bytes());
        has(&d, "max[0] faux");
        // NaN
        d[o..o + 4].copy_from_slice(&f32::NAN.to_le_bytes());
        has(&d, "NaN/inf");
        // indice hors bornes, puis valeur de restart
        let mut d = good.clone();
        let o = view_off(prim["indices"].as_u64().unwrap() as usize);
        d[o..o + 2].copy_from_slice(&60000u16.to_le_bytes());
        has(&d, "indice hors bornes");
        d[o..o + 2].copy_from_slice(&65535u16.to_le_bytes());
        has(&d, "restart");
        // normale non unitaire, tangente w = 0
        let mut d = good.clone();
        let o = view_off(at("NORMAL"));
        d[o..o + 12].copy_from_slice(&[0u8; 12]);
        has(&d, "NORMAL non unitaire");
        let o = view_off(at("TANGENT"));
        d[o + 12..o + 16].copy_from_slice(&0f32.to_le_bytes());
        has(&d, "TANGENT.w");
        // image corrompue
        let mut d = good.clone();
        let bv = g.json["images"][0]["bufferView"].as_u64().unwrap() as usize;
        let o = bin0 + g.json["bufferViews"][bv]["byteOffset"].as_u64().unwrap() as usize;
        d[o] = 0;
        has(&d, "signature != image/png");
        // conteneur : fichier tronqué, longueur d'en-tête fausse
        has(&good[..good.len() - 4], "taille du fichier");
        let mut d = good.clone();
        d[8..12].copy_from_slice(&((good.len() + 4) as u32).to_le_bytes());
        has(&d, "longueur d'en-tête");
        // JSON altéré : références cassées, attributs incohérents
        let rebuild = |edit: &dyn Fn(&mut Value)| {
            let mut j = g.json.clone();
            edit(&mut j);
            let mut js = serde_json::to_vec(&j).unwrap();
            js.resize(js.len().next_multiple_of(4), b' ');
            let bin = &good[bin0 - 8..];
            let mut d = b"glTF".to_vec();
            d.extend_from_slice(&2u32.to_le_bytes());
            d.extend_from_slice(&((20 + js.len() + bin.len()) as u32).to_le_bytes());
            d.extend_from_slice(&(js.len() as u32).to_le_bytes());
            d.extend_from_slice(&CHUNK_JSON.to_le_bytes());
            d.extend_from_slice(&js);
            d.extend_from_slice(bin);
            d
        };
        assert!(validate_bytes(&rebuild(&|_| {})).is_empty());
        has(
            &rebuild(&|j| j["textures"][0]["source"] = json!(9)),
            "image source inexistante",
        );
        has(
            &rebuild(&|j| j["textures"][0]["sampler"] = json!(9)),
            "sampler inexistant",
        );
        has(
            &rebuild(&|j| j["materials"][0]["normalTexture"]["index"] = json!(9)),
            "texture inexistante",
        );
        has(
            &rebuild(&|j| j["meshes"][0]["primitives"][0]["material"] = json!(99)),
            "matériau inexistant",
        );
        has(
            &rebuild(&|j| {
                drop(
                    j["meshes"][0]["primitives"][0]["attributes"]
                        .as_object_mut()
                        .unwrap()
                        .remove("TEXCOORD_0"),
                )
            }),
            "sans TEXCOORD_0",
        );
        has(
            &rebuild(&|j| j["meshes"][0]["primitives"][0]["attributes"]["NORMAL"] = json!(3)),
            "éléments, attendu",
        );
        has(
            &rebuild(&|j| {
                drop(
                    j["accessors"][at("POSITION")]
                        .as_object_mut()
                        .unwrap()
                        .remove("min"),
                )
            }),
            "POSITION sans min/max",
        );
        has(
            &rebuild(&|j| j["accessors"][0]["count"] = json!(100_000_000)),
            "dépasse son bufferView",
        );
        has(
            &rebuild(&|j| j["bufferViews"][0]["byteLength"] = json!(1_000_000_000)),
            "dépasse le buffer",
        );
        has(
            &rebuild(&|j| {
                j["bufferViews"][3]["byteOffset"] =
                    json!(j["bufferViews"][3]["byteOffset"].as_u64().unwrap() + 1)
            }),
            "non aligné",
        );
        has(
            &rebuild(&|j| j["samplers"][0]["wrapS"] = json!(1)),
            "wrap invalide",
        );
        has(
            &rebuild(&|j| j["nodes"][0]["mesh"] = json!(99)),
            "mesh inexistant",
        );
        has(
            &rebuild(&|j| j["buffers"][0]["byteLength"] = json!(8)),
            "incohérent avec le chunk BIN",
        );
        // chargement : erreurs propres, pas de panique
        assert!(Glb::from_bytes(b"nope").is_err());
        assert!(Glb::from_bytes(&good[..good.len() / 2]).is_err());
        assert!(
            Glb::from_bytes(&rebuild(
                &|j| j["accessors"][0]["count"] = json!(100_000_000)
            ))
            .is_err()
        );
        assert!(
            Glb::from_bytes(&rebuild(
                &|j| j["extensionsRequired"] = json!(["KHR_draco_mesh_compression"])
            ))
            .is_err()
        );
    }
}
