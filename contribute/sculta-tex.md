# sculta-tex — procedural textures (design + as-built notes)

Status: implemented on `feat/textures`. User guide: [`docs/how-to/textures.md`](../docs/how-to/textures.md). Language: [`crates/sculta-tex/SPEC.md`](../crates/sculta-tex/SPEC.md).
Lines marked **Deviation** differ from the initial contract.

Goal: `prompt → compact .ftex → textured GLB` with a few tokens per material, deterministic, fast,
consistent with Sculta geometry. Follows CONTRIBUTING rule 4: the texture engine lives in an
opt-in crate (`crates/sculta-tex`, a workspace member excluded from `default-members`); the core only
carries plain data. CLI/MCP link it behind the cargo feature `tex` (off by default).

## Language (sculta-lang)

```
units("mm")
case = box(30, 12, 4) | add(_seg, at=[(...) for i in range(37)])
  | mat("case", color=(0.6,0.1,0.1), tex="case.ftex", teinte=["#1a1a1a","#b3121b"], label=ORDRE)
plank = box(600, 60, 20) | mat("oak", tex="oak.ftex", seed=3, tile=600, usure=0.4)
felt  = box(1000, 600, 3) | mat("tapis", tex="size 1024\nbase = rgb(0.05,0.35,0.12)")
```

`mat()` texture kwargs: `tex=` (path to `.ftex`, relative to the script directory, or inline
source when it contains `=`; inline `\n` is a line break), `seed=` (int, default 1), `variants=`
(1..4096, seed variants spread over instances), `tile=` (length of one tile), `size=` (px, 16..8192),
`order=` (instance order when no instance ids: `"angle"|"-angle"|"x"|"-x"|"y"|"z"|"xz"…`).
Any OTHER kwarg of a `mat()` that has `tex=` is a texture param: scalar (number, string, bool→0/1)
→ `TexRef.set`; list → `TexRef.per` (per instance; `(r,g,b)` items become `"#rrggbb"`). Names sorted.
Without `tex=`, unknown kwargs stay an error as before.

- **Deviation:** `tile=` is in **script units** (after `units()`), not metres; the lang layer
  converts to metres (`TexRef.tile`, `0` = default 0.5 m). `tile <= 0` is an error.

## Core data (sculta-core)

- `Material.tex: Option<Box<TexRef>>`, `TexRef { src, seed, variants, tile (m), size, order, set, per }`,
  `TexVal::{Num(f64), Str(String)}`. The core never interprets them (serde only).
- `Face.inst: u32` (1-based, 0 = none). Copies are tagged with `PolyMesh::tag_copy(k, stride)`:
  `inst = k*stride + max(inst,1)`, `stride = max(src.max_inst(),1)` → ids `1..n`, row-major when
  nested. A single copy stays untagged. Helpers: `max_inst`, `inherit_inst`.
  Tagged by: `add(.., at=[..])`, `at=[..]` on primitives, `array`/`pattern_linear`, `radial`/`pattern_radial`.
- Propagation: like `mat_id` through booleans, triangulation, bevel, shell/solidify, subsurf, remesh,
  deform, import, transforms, merges. **Deviation:** rebuilt faces (bevel strips, shell rims, caps)
  take the id of the nearest source face (`inherit_inst`); cut/intersect tools have their ids cleared
  so they never leak onto walls; textured parts are never structurally deduplicated in scene export
  (instancing.rs), since UVs and params are per part.

## Texture coordinates (`sculta-core/src/texuv.rs`)

Metric UVs, computed at GLB export for faces of textured materials only:
1. face has `surface` and its corners still lie on it → Plane (frame from `ref_dir`), Cylinder
   `(angle·r, axial)`, Cone, Sphere, Torus; angles unwrapped around the face centroid.
2. else explicit `uvs` → scaled to model units. **Deviation:** one mesh-wide factor
   `sqrt(Σ3D area / ΣUV area)` (keeps UV islands continuous), not per face.
3. else triplanar on the dominant normal axis.

**Deviation / addition:** orientation is fixed so textures are never mirrored: `u × v` = outward
normal, `v` points up (+Z, else +Y, else +X). A +Z face has `u=+X, v=+Y`; a front (−Y) face `u=+X, v=+Z`.
Coordinates follow the part through rigid transforms.

Export (`export.rs`): `TEXCOORD_0 = (u, -v)` in metres (`-v` because glTF images are top-down),
custom `_INST` attribute (FLOAT, per vertex; vertices split on instance boundaries), material
`extras.sculta_tex` = serialized `TexRef`. The material dedup key includes `tex`. Materials without
`tex` export byte-identically to before.

## Baking (`crates/sculta-tex`, port of forma-tex)

**Deviation:** signature is `bake_glb(glb: &[u8], base_dir: &Path, &BakeOpts) -> Result<(Vec<u8>, Report), String>`
(`BakeOpts { jpeg_quality=90, yup=true, allow_fs=true, max_size=4096 }`); `has_tex(&glb)` is the cheap pre-check.
Per material with `extras.sculta_tex`: compile the `.ftex` (file under `base_dir` or inline), group
corners by `_INST` (untagged faces → connected components numbered by `order`; default x, then depth,
then height), render one variant per distinct (seed, per-instance values) combination, rewrite
`TEXCOORD_0`, add `TANGENT`, embed base (JPEG) + ORM + normal (PNG), strip `_INST` and `extras`.
- tileable `.ftex`, one variant: `uv = metric/tile`, sampler REPEAT, no atlas.
- several variants: atlas, one cell per variant; each UV chart (instance faces sharing corners, normals
  < 60° apart) shows a random window of its cell at metric scale (`tile` per cell; shrunk if larger).
- non-tileable `.ftex`: whole image stretched on each chart of each instance.
- Without `tex` in the GLB the bytes are returned unchanged.

Other API: `check`/`check_with`, `write_textures` (the `sculta tex` loop), `preview_view_png`
(textured software preview: IBL + shadows + ACES), `SPEC` (language text), `average_color(&TexRef, base_dir, &BakeOpts)`,
`flatten_colors(&mut Scene, base_dir, &BakeOpts)`. `BakeOpts { allow_fs, fs_root }` is the `.ftex`
file policy (`--no-fs`, `--allow-import-dir`); inline sources never touch the filesystem.

## CLI / MCP

`sculta` built with `--features tex`: `eval --out x.glb` bakes the file after export; `--render` is
textured (preview capped at 1024 px textures); `--no-fs` disables reading `.ftex` files.
`sculta tex <f.ftex> [--seeds 1..4|1,4,7] [--out DIR] [--size N] [--set k=v] [--check]` and
`sculta tex --spec`. Every other export format (STEP, 3MF, OBJ, STL...) gets, for each textured
material, the average base colour of its texture in place of `color=` (always, even when `color=` was
given; alpha is kept; a bad `.ftex` fails the export like a GLB bake). `.ftex` files honour
`--allow-import-dir` like `load()`. Without the feature: stderr `tex= ignored: built without feature "tex"`, flat colours
(a hint line is also in `sculta --help` only when the feature is on).
MCP: same for `export` (`.glb` baked in place, `.png` textured, other formats flat-averaged on a copy of
the session scene; sources relative to the server cwd). `sculta-server` and `sculta-wasm` do not link
`sculta-tex`: scripts with `tex=` evaluate normally, add the warning to `warnings`, and export `color=`.
`inspect({topic:"tex"})`: short syntax (always) + full `.ftex` spec (feature on). **Deviation:** the
topic enum adds `tex` to the base schema, costing +7 `o200k` tokens (not 0). The npm/WASM package does
not link `sculta-tex`.
