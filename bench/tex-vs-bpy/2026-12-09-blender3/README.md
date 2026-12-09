# .ftex vs Blender shader nodes

> Archived first run: Blender 3.0.0 and the `.ftex` reference as it was at showcase 7f806ed. The prompt then said "Blender 3.0"; the scripts in `..` now target 5.3.1. The current run is in [`..`](..).

Can a model write a procedural material that bakes to a valid, textured GLB, and how faithful
is the result? We asked the same model for the same material twice. One file was `.ftex` for
Sculta; the other was a bpy script that builds Blender shader nodes. Both were then run to a GLB.

These are our own measurements, not an independent audit.
Machine: Apple M1 Max, 32 GB, macOS 26.1. Blender 3.0.0 (`--factory-startup`, Cycles CPU).

## Protocol

- **Materials** ([`materials.json`](../materials.json)): leather, brick, oak planks and rusted steel,
  each a one-line description with real-world sizes.
- **Prompt** ([`prompts.py`](../prompts.py)): identical for both tools except the paragraph that
  names the tool and the output contract.
  - **`.ftex`:** the model reads [`ftex_spec.md`](ftex_spec.md) (`sculta tex --spec`,
    1,600 o200k tokens).
  - **bpy:** no documentation, only what the model knows. It must define `make_material()`
    returning a node material.
- **Generation:** one fresh subagent per trial, three trials per case. The subagents wrote the
  file and nothing else: they could not run or test it. Models: Claude Sonnet on the four
  materials, Claude Haiku on brick.
- **Run** ([`run.py`](../run.py)):
  - `.ftex`: `sculta eval --strict` on a 1 m `box` with `mat(tex=…, tile=1)`, cache off.
  - bpy: [`harness_bpy.py`](../harness_bpy.py) puts the material on a 1 m cube with Blender's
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
| Sonnet | .ftex (Sculta) | 100% | 100% | 12/12 | 471 | 56.9 k | 11 s | 0.61 s | 6.3 |
| Sonnet | bpy nodes (Blender) | 100% | 100% | 11/12 | 2012 | 53.4 k | 29 s | 4.90 s | 5.8 |
| Haiku | .ftex (Sculta) | 100% | 100% | 3/3 | 397 | 61.3 k | 29 s | 0.27 s | 7.3 |
| Haiku | bpy nodes (Blender) | 0% | 0% | 0/3 | 1777 | 59.0 k | 52 s | – | – |

All values are medians over trials, except the judge column, which is the mean over passing runs.

**Blind judge, per material (Sonnet, one score per passing run)**

| Material | .ftex | bpy |
|---|---|---|
| leather | 4, 5, 5 | **7, 7, 5** |
| brick | 6, 6, 6 | **8, 8, 8** |
| oak | **8, 8, 7** | 3, 4 (third run failed) |
| rust | **6, 7, 8** | 4, 5, 5 |

**How to read it**
- **Where Blender wins:** leather and brick. Blender's Brick Texture node made the best walls
  of the benchmark.
- **Where `.ftex` wins:** oak and rust.
- **Code tokens:** the generated file in o200k tokens. Each `.ftex` is about 4× shorter than
  the bpy script, and the model writes it 2–3× faster.
- **Agent tokens:** everything the subagent consumed, about 50 k of it the agent's own fixed
  context. The `.ftex` agents also read the 1,600-token reference, which is why they cost
  slightly more in total.
- **Failures:**
  - Sonnet failed once with bpy: it treated a tuple as a node.
  - Haiku failed all three bpy scripts with the same mistake: a Math node operation called
    `FRACTION`, which does not exist; the real one is `FRACT`.
- **Script → GLB:** process time from the generated file to the finished GLB. For Blender
  that is 0.4 s of start-up plus the Cycles bake.
- **Install size:**
  - Sculta: the release binary built with `--features tex`, 6.0 MB.
  - Blender: `Blender.app`, 427 MB.

[`results/renders.jpg`](results/renders.jpg) shows every render. Its rows are model, material
and tool; its columns are trials 1–3.

## Rerun

```bash
cargo build --release -p sculta-cli --features tex
npm install --prefix bench/tex-vs-bpy gltf-validator
pip install tiktoken
python3 bench/tex-vs-bpy/run.py          # BLENDER_BIN=... if Blender is elsewhere
python3 bench/tex-vs-bpy/summarize.py    # after results/judge.json
```

The generated files are kept as they came, in `runs/<model>/<material>/`, and the agent token
counts and generation times are in [`usage.tsv`](usage.tsv). The whole benchmark used about
1.76 M tokens: 1.70 M for the 30 generations and 64 k for the judge.
