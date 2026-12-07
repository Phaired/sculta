# sculta-tex — procedural textures (blueprint + interface contract)

Goal: `prompt → compact .ftex → textured GLB` with a few tokens per material, deterministic, fast,
consistent with Sculta geometry. Follows CONTRIBUTING rule 4: the texture engine lives in an
opt-in crate (`crates/sculta-tex`, excluded from `default-members`); the core only carries plain
data (+0 deps, a few hundred bytes). CLI/MCP link it behind a cargo feature `tex`.

## Language (sculta-lang)

```
units("mm")
case = box(30, 12, 4) | add(_seg, at=[(...) for i in range(37)])
  | mat("case", color=(0.6,0.1,0.1), tex="case.ftex", teinte=["#1a1a1a","#b3121b"], label=ORDRE)
plank = box(2, 0.2, 0.02) | mat("oak", tex="chene.ftex", seed=3, tile=0.6, usure=0.4)
felt  = box(1.6, 0.96, 0.003) | mat("tapis", tex="size 1024\nbase = rgb(0.05,0.35,0.12)")
```

`mat()` texture kwargs: `tex=` (path to `.ftex`, relative to the script directory, or inline
source when it contains `=`), `seed=` (int, default 1), `variants=` (seed variants spread over
instances), `tile=` (metres per tile, default 0.5), `size=` (px), `order=` (instance order when no
instance ids: `"angle"|"x"|"-x"|"y"|"z"|"xz"`). Any OTHER kwarg of a `mat()` that has `tex=` is a
texture param: scalar (number or string) → `TexRef.set`; list → `TexRef.per` (per instance).
Without `tex=`, unknown kwargs stay an error as today.

## Core data (sculta-core, committed)

- `Material.tex: Option<Box<TexRef>>` — `TexRef { src, seed, variants, tile, size, order, set, per }`,
  `TexVal::{Num(f64), Str(String)}` (strings: text params, `#rrggbb`, named colors; the core never
  interprets them).
- `Face.inst: u32` — 1-based instance id, 0 = none. Set on copies by `add(.., at=[..])`, array,
  radial patterns via `PolyMesh::tag_copy(k, stride)` with `stride = max(src.max_inst(), 1)`
  (row-major for nested copies). MUST be propagated exactly like `mat_id` through every op
  (booleans, triangulation, bevel, subsurf, transforms, merges, scene dedup).
  Per-instance list index = `inst - 1` (k % len). Faces with inst 0 of a textured material:
  connected components numbered by `order` (fallback done in sculta-tex).

## Texture coordinates (sculta-core `texuv`)

Metric UVs (metres, after unit scaling) computed at GLB export for faces of textured materials:
1. face has `surface` (analytic): Plane → projection on (ref_dir, normal×ref_dir); Cylinder →
   (angle·r, axial); Cone → (angle·r(z), slant); Sphere → (lon·R, lat·R); Torus → (u·R, v·r).
   Angles unwrapped per face (no seam jump inside a face).
2. else face has explicit `uvs` (from `unwrap()`) → kept, scaled to metres by the face's
   3D/UV area ratio.
3. else triplanar in metres on the dominant normal axis.
Export writes `TEXCOORD_0` = metric UV, custom attribute `_INST` (u32 as FLOAT/ UNSIGNED_INT
accessor) = face inst, and material `extras.sculta_tex` = JSON of
TexRef (src resolved to an absolute path or inline). Materials without `tex` are exported exactly
as before (byte-identical output for existing scripts).

## Baking (crates/sculta-tex, port of forma-tex)

`sculta_tex::bake_glb(glb: &[u8], opts) -> Result<Vec<u8>>`: for each material with
`extras.sculta_tex`: compile the .ftex (typed params, text(), noises…), group corners by `_INST`
(or connected components + `order`), render one variant per distinct (seed, per-instance params)
combination, pack an atlas (tileable textures: REPEAT when one variant, else per-instance cells
with metric scaling), rewrite TEXCOORD_0, embed base (JPEG) + ORM + normal (PNG), add TANGENT,
strip `_INST` (patches per instance are derived from normals, as in forma-tex). Also `average_color(&TexRef) -> [f32;4]` for STEP/3MF (flat color) and a
textured `preview()` (IBL + shadows + ACES) used by `--render` when the feature is on.

CLI `sculta` with `--features tex`: `eval --out x.glb` bakes automatically; `sculta tex f.ftex
[--seeds 1..4 --out dir --check --set k=v]` authoring loop. Without the feature: warning
`tex= ignored (built without feature "tex")`, flat colors. MCP: same, plus `inspect(topic:"tex")`
(.ftex spec, 0 base-prompt tokens).
