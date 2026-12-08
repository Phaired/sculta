# Sculta + procedural textures

**Materials an AI agent writes in ten lines.** This fork of [Sculta](https://github.com/wrong-nebula/sculta) adds `.ftex`, a small language for procedural PBR textures. A model writes a material as a few lines of maths, Sculta bakes it into the `.glb` next to the geometry: base colour, roughness, metalness and a normal map, tiled without seams, laid on the parts automatically.

<p align="center"><img src="docs/showcase/hero.jpg" alt="Sixteen procedural materials on spheres and planes" width="100%"></p>

The texture work is proposed upstream in [wrong-nebula/sculta#335](https://github.com/wrong-nebula/sculta/pull/335) (design discussion: [#334](https://github.com/wrong-nebula/sculta/issues/334)). It is **opt-in**: the `tex` Cargo feature. Without it Sculta builds and behaves exactly as upstream, and `mat(tex=…)` falls back to a flat colour.

- 25 materials in the [palette](#the-palette), **152 tokens** each at the median (96 to 264, o200k).
- The whole language reference ([`SPEC.md`](crates/sculta-tex/SPEC.md)) is **1,595 tokens**, small enough to sit in a system prompt.
- Baking is CPU-only and deterministic: 0.03 to 0.16 s per material at 512–1024 px.

## Quick start

```bash
git clone https://github.com/Phaired/sculta && cd sculta
cargo build --release -p sculta-cli --features tex

# one material: base / orm / normal PNGs + a contact sheet
target/release/sculta tex examples/textures/recipes/wood.ftex --seeds 1..4 --out out

# a textured scene: geometry + baked images in one GLB
cd examples/textures && ../../target/release/sculta eval --scene --out roulette.glb roulette.sculta
```

On a part, a texture is one more argument to `mat()`:

```text
top = box(1.2, 0.6, 0.03) | mat("oak", tex="oak.ftex", tile=0.6, along="long")
```

## What it looks like

<table>
<tr>
<td colspan="2"><img src="docs/showcase/roulette.jpg" alt="Roulette table: felt layout, varnished wood, leather, brass"><br><b>Roulette table</b>: printed felt layout, varnished wood, quilted leather, brass, numbered pockets (one variant per instance).</td>
</tr>
<tr>
<td width="50%"><img src="docs/showcase/roulette_wheel.jpg" alt="Roulette wheel close-up"><br>37 numbered pockets from one <code>.ftex</code> and a list of labels.</td>
<td width="50%"><img src="docs/showcase/roulette_lowpoly.jpg" alt="Low-poly roulette table"><br>The same table, low poly: the textures carry the detail.</td>
</tr>
<tr>
<td width="50%"><img src="docs/showcase/slot_machine.jpg" alt="Slot machine"><br><b>Slot machine</b>: quilted cabinet, reels, pay table, lit sign.</td>
<td width="50%"><img src="docs/showcase/shelf.jpg" alt="Store shelf"><br><b>Store shelf</b>: painted steel, labels with per-instance brands and prices.</td>
</tr>
<tr>
<td colspan="2"><img src="docs/showcase/room.jpg" alt="Bedroom: oak furniture, parquet, rug, curtains"><br><b>Bedroom</b>: oak furniture (flat-sawn boards, cathedral grain), parquet with a pore detail map, a wool rug, linen curtains, a quilted mattress.</td>
</tr>
<tr>
<td width="50%"><img src="docs/showcase/room_bed.jpg" alt="Bed close-up"></td>
<td width="50%"><img src="docs/showcase/room_desk.jpg" alt="Desk close-up"></td>
</tr>
</table>

All images are Sculta GLBs rendered in macOS Preview (Quick Look); nothing was painted or retouched. The roulette and shelf scripts are in [`examples/textures/`](examples/textures/).

## The palette

<p align="center"><img src="docs/showcase/palette.jpg" alt="25 materials on lit spheres and planes" width="100%"></p>

Oak, walnut, maple, pine bark, granite, Carrara marble, concrete, brushed steel, rust, leather, linen, denim, glazed tiles, terracotta, cracked earth, sand, brick, slate, cork, hammered copper, wool knit, cobblestones, painted plaster, terrazzo, parquet. Every source is in [`docs/showcase/palette/`](docs/showcase/palette/), 7 to 11 lines each.

<table>
<tr>
<td width="46%"><img src="docs/showcase/mat_marble.jpg" alt="Carrara marble: sphere and plane" width="100%"><br><b>Carrara marble</b> · 138 tokens</td>
<td><pre lang="ftex"># Carrara marble: grey veins from warped ridged noise, polished
size 512 tile
scale 2
q = warp(pos*2, amount=0.7, oct=4)
v = ridged(q*vec(1, 2.5), oct=5)
fine = ridged(q*6, oct=3)
base = mix(#f2f0ec, #6f747b, smoothstep(0.62, 0.95, v))*(1 - 0.18*smoothstep(0.7, 0.95, fine))
rough = 0.1
height = 0.5</pre></td>
</tr>
<tr>
<td width="46%"><img src="docs/showcase/mat_brick.jpg" alt="Red brick: sphere and plane" width="100%"><br><b>Red brick</b> · 163 tokens</td>
<td><pre lang="ftex"># Red brick wall: running bond, chipped edges, varied bricks
size 512 tile
scale 4
b = bricks(pos*vec(1, 2), w=2, h=1, mortar=0.08, jitter=0.1)
n = fbm(pos*8)
c = mix(#7c2f1f, #b5543a, b.id)*(0.8 + 0.4*n)
base = mix(#b8b0a2*(0.8 + 0.3*n), c, b.mask)
rough = 0.85
height = 0.25 + 0.6*smoothstep(0, 0.08, b.edge + 0.05*(n - 0.5))</pre></td>
</tr>
<tr>
<td width="46%"><img src="docs/showcase/mat_rust.jpg" alt="Rusted steel: sphere and plane" width="100%"><br><b>Rusted steel</b> · 210 tokens</td>
<td><pre lang="ftex"># Rusted steel: orange scale spreading over grey steel, pitting
size 512 tile
scale 3
r = fbm(warp(pos*2, amount=0.5), oct=6)
mask = smoothstep(0.38, 0.55, r)
pit = 1 - smoothstep(0.05, 0.15, voronoi(pos*30).f1)
rc = mix(#6e2a12, #b5602e, fbm(pos*18))*(0.8 + 0.3*fbm(pos*60))
base = mix(#7d7f84*(0.85 + 0.2*fbm(pos*8)), rc, mask)*(1 - 0.35*pit*mask)
metal = 1 - mask
rough = mix(0.4, 0.95, mask)
height = 0.5 + 0.15*mask - 0.1*pit*mask</pre></td>
</tr>
<tr>
<td width="46%"><img src="docs/showcase/mat_denim.jpg" alt="Denim twill: sphere and plane" width="100%"><br><b>Denim twill</b> · 141 tokens</td>
<td><pre lang="ftex"># Denim: 3/1 twill, indigo warp over white weft, faded
size 512 tile
scale 64
t = weave(pos, pat=1, a=3, b=1, w=0.92, irr=0.4)
fade = fbm(pos*0.05, oct=3)
c = mix(#e8e4da, mix(#1f2f57, #4a6496, fade), t.warp)
base = c*(0.65 + 0.4*t.h)*(0.9 + 0.15*t.fiber)
rough = 0.85
height = t.h</pre></td>
</tr>
</table>

## The building blocks

| Family | Built-ins |
|---|---|
| Noise | `noise`, `perlin`, `fbm`, `ridged`, `warp`, `gauss`, `blur`, `grad` |
| Cells & scatter | `voronoi` (`.f1 .f2 .edge .id .cell`), `cells`, `scatter` (sparse spots), `irregular` (uneven spacing: rings, strata) |
| Layouts | `bricks`, `tiles`, `grid` (labels in cells), `stripes` |
| Natural structures | `wood` (boards cut from a log: rings, cathedrals, pores, rays, knots; flat, quarter or end grain), `weave` (plain, twill, satin, with crimp and slubs) |
| Vector drawing | signed distances `circle rect ellipse star poly seg bez`, `smin`, `rot`, `radial`, masks `fill stroke bevel glow`, `text` / `textd` |
| Language | params, `def` functions, loops `sum/min/max(i, 0..n, …)`, per-seed `rand`/`pick`, swizzles, colours |

In a scene:

- **Seamless tiles.** `size 512 tile` rounds every frequency to a whole number of periods. Patterns turned by multiples of 45° still tile.
- **Automatic UVs.** UVs are metric, upright and never mirrored. `along="long"` runs the grain along a part's long side.
- **One material, many variants.** `variants=N` or lists: `mat("pocket", tex="pocket.ftex", tint=["#b3121b","#141414"], label=[1,2,3])` gives each instance its own colour or text, packed into one atlas.
- **Labels.** Without `tile`, the image goes on each instance's main face, and `layout=` picks the faces.
- **Detail maps.** `detail="pores.ftex", detail_tile=0.08` adds a second, finer normal map, for example on the parquet.
- **Randomised tiles.** `shift=1` offsets the tile per instance.

`wood()` and `weave()` are shortcuts. [`examples/textures/recipes/`](examples/textures/recipes/) rebuilds both from the primitives above, to show the language can express them.

## Writing materials with an LLM

The loop that produced the palette:

1. Put the reference in the system prompt: `sculta tex --spec` (1,595 tokens), or over MCP `inspect({topic: "tex"})`. Rare details (text layout, UV seams on round parts) live in `--spec more` / topic `tex-more` (1,261 tokens), read only when needed.
2. Ask for a material: *"Carrara marble, soft grey veins, polished"*. The model answers with about 150 tokens of `.ftex`.
3. Check it: `sculta tex m.ftex --check` gives the line of each error and a fix (`did you mean 'fbm'?`). Render it with `--seeds 1..4`, or bake it on a part with `sculta eval --out scene.glb`.
4. Look and iterate: `sculta tex preview scene.glb out.png --cam …` renders the baked GLB from a camera, PBR-lit, with no GPU.

Token counts on this page are measured with the o200k tokenizer.

## Limits

- Procedural, not scanned. Wood, stone and cloth read well at furniture scale, but they do not match a photographed PBR set up close.
- Baked images make GLBs heavy: the roulette scene is about 13 MB. Sculta warns above 2 MB per material, and images are capped at 4096 px for Quick Look and mobile GPUs.
- Baking runs on the CPU (multi-threaded). Large atlases with many variants take seconds, not milliseconds.
- A tiled pattern must repeat on the tile. Rotations that are not multiples of 45°, and non-integer ratios, are refused with an error that suggests the fix.
- `.ftex` has no imports yet: a recipe is a whole file, not a library function.

## About this fork

This branch (`showcase`) is [`feat/textures`](https://github.com/Phaired/sculta/tree/feat/textures) plus this page and its images. For everything else Sculta does (modeling language, MCP server, CAD export, benchmarks), see the [upstream README](https://github.com/wrong-nebula/sculta#readme) and [`AGENTS.md`](AGENTS.md).

License: GPL-3.0, same as Sculta ([`LICENSE`](LICENSE)).
