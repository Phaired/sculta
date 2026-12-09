# .ftex vs Blender shader nodes

Can a model write a procedural material that bakes to a valid, textured GLB, and how faithful
is the result? We asked the same model for the same material twice. One file was `.ftex` for
Sculta; the other was a bpy script that builds Blender shader nodes. Both were then run to a GLB.

These are our own measurements, not an independent audit.
Machine: Apple M1 Max, 32 GB, macOS 26.1. Blender 5.3.1 (`--factory-startup`, Cycles CPU).
The first run, with Blender 3.0.0 and the previous `.ftex` reference, is kept as it was in
[`2026-12-09-blender3/`](2026-12-09-blender3/).

## Protocol

- **Materials** ([`materials.json`](materials.json)): leather, brick, oak planks and rusted steel,
  each a one-line description with real-world sizes.
- **Prompt** ([`prompts.py`](prompts.py)): identical for both tools except the paragraph that
  names the tool and the output contract.
  - **`.ftex`:** the model reads [`ftex_spec.md`](ftex_spec.md) (`sculta tex --spec`,
    1,600 o200k tokens).
  - **bpy:** no documentation, only what the model knows. It must define `make_material()`
    returning a node material.
- **Generation:** one fresh subagent per trial, three trials per case. The subagents wrote the
  file and nothing else: they could not run or test it. Models: Claude Sonnet on the four
  materials, Claude Haiku on brick.
- **Run** ([`run.py`](run.py)):
  - `.ftex`: `sculta eval --strict` on a 1 m `box` with `mat(tex=…, tile=1)`, cache off.
  - bpy: [`harness_bpy.py`](harness_bpy.py) puts the material on a 1 m cube with Blender's
    default UVs. It bakes base colour, roughness, metallic (through an emission pass) and a
    tangent normal map to 1024 px images, then exports a GLB with tangents. The harness does
    the UVs, bake and export for the generated script, so bpy only has to describe the material.
- **Pass:** the run exits cleanly, writes a GLB, and the
  [Khronos glTF validator](https://github.com/KhronosGroup/glTF-Validator) reports 0 errors.
  - **1st try:** trial 1 passes.
  - **Pass@3:** at least one of the three trials passes.
- **Blind judge:** every passing GLB is rendered with the same camera and light
  (`sculta tex preview`). The renders are shuffled under letters per material
  ([`results/judge_key.json`](results/judge_key.json)). One judging agent, which did not know
  which tool made which image, scored each render 0–10 for fidelity to the text
  ([`results/judge.json`](results/judge.json)). Failed runs have no render and no score.

## Results

| Model | Tool | 1st try | Pass@3 | Runs passed | Code tokens | Agent tokens | Generation | Script → GLB | Blind judge /10 |
|---|---|---|---|---|---|---|---|---|---|
| Sonnet | .ftex (Sculta) | 100% | 100% | 12/12 | 472 | 57.2 k | 16 s | 0.83 s | 6.8 |
| Sonnet | bpy nodes (Blender 5.3) | 75% | 100% | 9/12 | 2022 | 53.9 k | 35 s | 1.92 s | 5.3 |
| Haiku | .ftex (Sculta) | 100% | 100% | 2/3 | 355 | 61.9 k | 33 s | 0.29 s | 8.5 |
| Haiku | bpy nodes (Blender 5.3) | 100% | 100% | 3/3 | 1669 | 61.0 k | 62 s | 1.54 s | 3.0 |

All values are medians over trials, except the judge column, which is the mean over passing runs.

**Blind judge, per material (Sonnet, one score per passing run)**

| Material | .ftex | bpy (Blender 5.3) |
|---|---|---|
| leather | **6, 6, 5** | 4, 4 (one run failed) |
| brick | **8, 8, 8** | 7, 8, 7 |
| oak | **8, 6, 6** | 5, 5, 3 |
| rust | **8, 7, 6** | 5 (two runs failed) |

**How to read it**
- **Failures:**
  - `.ftex`, Haiku (1 of 3): it mixed a `vec3` and a `vec2`, and the compiler named the line.
  - bpy, Sonnet (3 of 12): the scripts called the 5.3 API wrongly. One read `links` on a
    socket collection, one passed an integer to `use_clamp`, and one passed a float to
    `links.new`.
  - The three Haiku bpy scripts ran. On two faces of the cube, their bricks project into long
    stripes, and the judge scored them 3.
- **Code tokens:** the generated file in o200k tokens. Each `.ftex` is about 4× shorter than
  the bpy script.
- **Agent tokens:** everything the subagent consumed, about 50 k of it the agent's own fixed
  context. The `.ftex` agents also read the 1,600-token reference, which is why they cost
  slightly more in total.
- **Script → GLB:** process time from the generated file to the finished GLB, Blender
  start-up and Cycles bake included.
- **Install size:**
  - Sculta: the release binary built with `--features tex`, 6.0 MB.
  - Blender: `Blender.app` 5.3.1, 953 MB.
- **The judges differ between runs:** each run had its own judging agent. Compare tools within
  one run rather than scores across runs.

[`results/renders.jpg`](results/renders.jpg) shows every render. Its rows are model, material
and tool; its columns are trials 1–3.

### Before and after

The first run used Blender 3.0. The second used Blender 5.3.1, with one change to the
`.ftex` reference in between: scale `p` by one constant on both axes, since pattern sizes
(`w h mortar bevel`) are in `p` units. In the first run, brick walls had lost points for
joints wider one way than the other and for streaked noise.

| | Run 1 (Blender 3.0) | Run 2 (Blender 5.3.1) |
|---|---|---|
| Sonnet `.ftex`: passed / judge | 12/12 · 6.3 | 12/12 · 6.8 |
| Sonnet bpy: passed / judge | 11/12 · 5.8 | 9/12 · 5.3 |
| Sonnet `.ftex` brick | 6, 6, 6 | 8, 8, 8 |
| Sonnet bpy brick | 8, 8, 8 | 7, 8, 7 |
| Haiku `.ftex`: passed / judge | 3/3 · 7.3 | 2/3 · 8.5 |
| Haiku bpy: passed / judge | 0/3 · – | 3/3 · 3.0 |
| Blender script → GLB | 4.90 s | 1.92 s |

## Rerun

```bash
cargo build --release -p sculta-cli --features tex
npm install --prefix bench/tex-vs-bpy gltf-validator
pip install tiktoken
python3 bench/tex-vs-bpy/run.py          # BLENDER_BIN=... (default ~/Applications/Blender-5.3.app)
python3 bench/tex-vs-bpy/summarize.py    # after results/judge.json
```

The generated files are kept as they came, in `runs/<model>/<material>/`, and the agent token
counts and generation times are in [`usage.tsv`](usage.tsv). This run used about
1.77 M tokens: 1.71 M for the 30 generations and 64 k for the judge. The first run used 1.76 M.
