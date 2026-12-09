<p align="center">
  <img src="docs/showcase/banner.jpg" alt="sculta · tex: nine procedural materials on spheres and slabs, rendered in Blender Cycles" width="100%">
</p>

<p align="center">
  <a href="https://github.com/wrong-nebula/sculta/pull/335"><img src="https://img.shields.io/badge/upstream-PR%20%23335-8250df?style=flat-square" alt="Upstream PR #335"></a>
  <a href="https://github.com/wrong-nebula/sculta/issues/334"><img src="https://img.shields.io/badge/design-issue%20%23334-555?style=flat-square" alt="Design issue #334"></a>
  <img src="https://img.shields.io/badge/Rust-CPU%20only-b7410e?style=flat-square" alt="Rust, CPU only">
  <img src="https://img.shields.io/badge/output-glTF%202.0%20PBR-2f6f4f?style=flat-square" alt="glTF 2.0 PBR">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0-blue?style=flat-square" alt="GPL-3.0"></a>
</p>

<p align="center">
  <a href="#quick-start">Quick start</a> ·
  <a href="#the-palette">Palette</a> ·
  <a href="#from-ten-lines-to-a-material">Code ↔ render</a> ·
  <a href="#scenes">Scenes</a> ·
  <a href="#from-realistic-to-low-poly">Low poly</a> ·
  <a href="#fur">Fur</a> ·
  <a href="#writing-materials-with-an-llm">LLM loop</a> ·
  <a href="#limits">Limits</a>
</p>

This fork of [Sculta](https://github.com/wrong-nebula/sculta) adds **`.ftex`**, a small language for procedural PBR textures. A model writes a material as a few lines of maths. Sculta bakes it straight into the `.glb`, next to the geometry: base colour, roughness, metalness and a normal map, seamless, with UVs laid out on every part.

<p align="center">
  <img src="docs/showcase/turntable.gif" alt="Oak, Carrara marble, rusted steel and brick spheres turning under studio light" width="100%">
</p>

<table>
<tr>
<td align="center" width="25%"><h2>152</h2><sub>tokens for a material<br>(median of 25, o200k)</sub></td>
<td align="center" width="25%"><h2>1,600</h2><sub>tokens for the whole<br>language reference</sub></td>
<td align="center" width="25%"><h2>0.07 s</h2><sub>to bake one material<br>(median, 512 px, CPU)</sub></td>
<td align="center" width="25%"><h2>0</h2><sub>GPUs, image files<br>or texture downloads</sub></td>
</tr>
</table>

## Quick start

```bash
git clone https://github.com/Phaired/sculta && cd sculta
cargo build --release -p sculta-cli --features tex

# one material → base / orm / normal PNGs + a contact sheet
target/release/sculta tex docs/showcase/palette/06_marble.ftex --seeds 1..4 --out out

# a textured scene → geometry and baked images in one GLB
cd examples/textures && ../../target/release/sculta eval --scene --out roulette.glb roulette.sculta
```

On a part, a texture is one more argument to `mat()`:

```text
top = box(1.2, 0.6, 0.03) | mat("oak", tex="oak.ftex", tile=0.6, along="long")
```

The feature is **opt-in** (Cargo feature `tex`). Without it, Sculta builds and behaves exactly as upstream, and `mat(tex=…)` falls back to a flat colour.

## The palette

<p align="center">
  <img src="docs/showcase/palette.jpg" alt="25 procedural materials, each on a sphere resting on a slab of the same material, with its token count" width="100%">
</p>

Twenty-five materials, **8 to 11 lines each**, from woods and stone to metal, cloth and masonry. Every source is in [`docs/showcase/palette/`](docs/showcase/palette/).

Beyond the flat swatch: materials that need more than a colour map.

<table>
<tr>
<td width="33%"><img src="docs/showcase/leather_armrest.jpg" alt="Close-up of a leather armrest: fine grain, rolled piping with a regular beige topstitch"></td>
<td width="33%"><img src="docs/showcase/leopard_fur.jpg" alt="Close-up of a leopard-print fur armchair, hair standing in shells"></td>
<td width="33%"><img src="docs/showcase/glass_wine.jpg" alt="Wine glass, decanter and bottle on a wooden table"></td>
</tr>
<tr>
<td><b>Leather</b>: a 6 cm grain tile (<code>detail=</code>) over the object's atlas, wear that follows curvature (<code>bend</code>), stitches along a tube's metre UVs.</td>
<td><b>3D leopard</b>: <code>rosettes(wpos)</code> spots read in 3D, so they run across seams, on 28 fur shells.</td>
<td><b>Glass</b>: <code>transmission</code>, <code>ior</code>, and <code>thickness</code> / <code>attenuation_color</code> for a tinted body (KHR_materials_volume).</td>
</tr>
</table>

## From ten lines to a material

Each card is the whole source of the material next to its Cycles render. The swatches stand for the colour literals.

<p align="center">
  <a href="docs/showcase/palette/06_marble.ftex"><img src="docs/showcase/card_marble.jpg" alt="Carrara marble, 9 lines of .ftex, next to its render" width="100%"></a>
  <a href="docs/showcase/palette/09_rust.ftex"><img src="docs/showcase/card_rust.jpg" alt="Rusted steel, 11 lines of .ftex: metal where the steel shows, matte where the rust grows" width="100%"></a>
  <a href="docs/showcase/palette/17_brick.ftex"><img src="docs/showcase/card_brick.jpg" alt="Red brick, 9 lines of .ftex, next to its render" width="100%"></a>
  <a href="docs/showcase/palette/25_parquet.ftex"><img src="docs/showcase/card_parquet.jpg" alt="Oak parquet, 10 lines of .ftex: each plank cut from its own board" width="100%"></a>
</p>

<table>
<tr>
<td width="360" align="center"><img src="docs/showcase/seeds.gif" alt="The oak recipe baked with seeds 1 to 6, crossfaded" width="360"></td>
<td>

### One recipe, endless boards

`--seeds 1..6` bakes the same oak recipe six times. Every seed is a new log: other rings, other knots, other figure. In a scene, `variants=N` gives each instance its own seed, packed into one atlas.

*(The GIF crossfades between six separate bakes.)*

</td>
</tr>
</table>

## Scenes

Whole assets, geometry and textures, written as Sculta scripts and exported as one GLB each.

<table>
<tr>
<td colspan="2"><img src="docs/showcase/scene_roulette.jpg" alt="Roulette table with printed felt layout, varnished wood, quilted leather, brass and chips"><br><b>Roulette table</b>: printed felt layout, varnished wood, quilted leather, brass rail. Script: <a href="examples/textures/roulette.sculta"><code>roulette.sculta</code></a>.</td>
</tr>
<tr>
<td width="50%"><img src="docs/showcase/scene_wheel.jpg" alt="Close-up of the roulette wheel"><br>37 numbered pockets from one <code>.ftex</code> and a list of labels.</td>
<td width="50%"><img src="docs/showcase/scene_lowpoly.jpg" alt="Low-poly version of the roulette table"><br>A low-poly variant: the textures carry the detail.</td>
</tr>
<tr>
<td width="50%"><img src="docs/showcase/scene_slot.jpg" alt="Slot machine with quilted red cabinet, reels and lit marquee"><br><b>Slot machine</b>: quilted cabinet, reels, pay table, marquee.</td>
<td width="50%"><img src="docs/showcase/scene_shelf.jpg" alt="Grocery shelf with bottles, cans and cereal boxes"><br><b>Store shelf</b>: painted steel, per-instance brands and price tags. Script: <a href="examples/textures/shelf.sculta"><code>shelf.sculta</code></a>.</td>
</tr>
<tr>
<td colspan="2"><img src="docs/showcase/scene_room.jpg" alt="Bedroom with oak furniture, parquet, wool rug and linen curtains"><br><b>Bedroom</b>: oak furniture with flat-sawn boards, parquet with a pore detail map, wool rug, linen curtains.</td>
</tr>
</table>

## From realistic to low poly

The same language does stylised work. A part piped through `flat()` keeps one normal per facet, and the mesh inputs (`n`, `fpos`, `fid`, `wpos`) let a material pick one flat colour per facet. Header lines switch the look: `filter nearest` for crisp pixels, `lossless` for exact palettes, `unlit` for flat shading.

<p align="center">
  <img src="docs/showcase/lowpoly.jpg" alt="Low-poly island: faceted grass, rock and snow, a pine tree, a mossy boulder, a crate and a blocky character" width="100%">
</p>

<table>
<tr>
<td width="55%"><img src="docs/showcase/lowpoly_close.jpg" alt="Close-up of the low-poly character next to a pixel-art crate"></td>
<td>

The whole island is [ten lines of Sculta](examples/textures/lowpoly/lowpoly.sculta). Its terrain is one material that reads the slope and height of each facet:

```glsl
size 1024
filter nearest
slope = 1 - n.z
h = fpos.z
grass = ramp(fid, #4f8a2e, #6aa83a, #84bd4a)
rock = ramp(fid, #6d655c, #857b70, #9b9184)
snow = mix(#e8eef2, #ffffff, fid)
c = mix(grass, rock, step(0.28, slope))
c = mix(c, #c9b27a, step(h, -0.12))
base = mix(c, snow, step(0.55, h + 0.15*fid)*step(slope, 0.5))
rough = 0.9
```

</td>
</tr>
</table>

<p align="center">
  <img src="docs/showcase/stylised.jpg" alt="Eight stylised patterns: honeycomb, herringbone, chevron, scattered leaves, outlined blobs, toon water, posterized map, pixel-art sky" width="100%">
</p>

<table>
<tr>
<td width="50%"><img src="docs/showcase/solid_noise.jpg" alt="A sphere and a cube in the same stone, with no seams, on a honeycomb floor"></td>
<td>

### No UVs needed

Noise also takes a 3D point. `fbm(wpos*6)` samples the solid at each surface point, so the stone runs across the sphere and around the cube's corners without a seam. 2D patterns such as the blocks go through a triplanar blend on `n`. Source: [`stone3d.ftex`](examples/textures/stylised/stone3d.ftex), [`solid.sculta`](examples/textures/stylised/solid.sculta).

</td>
</tr>
</table>

Every pattern above is in [`examples/textures/stylised/`](examples/textures/stylised/), 3 to 10 lines each.

## Fur

One header line turns a material into fur. `shells 24 0.025 0.4` exports 24 extra layers of the part, stacked 2.5 cm out and drooping as they go; `alpha` says where a hair stands on each layer and `comb` leans the layers along the hair flow. The shells are plain glTF meshes with alpha masks, so any viewer shows them. The rug and the plush below share one material in a 2 MB GLB.

<p align="center">
  <img src="docs/showcase/fur.jpg" alt="A fur rug and a faceted plush covered in striped tabby fur" width="100%">
</p>

<p align="center">
  <a href="examples/textures/fur.ftex"><img src="docs/showcase/card_fur.jpg" alt="Fur shells, 11 lines of .ftex, next to a close-up of the plush" width="100%"></a>
</p>

Script: [`fur.sculta`](examples/textures/fur.sculta), two parts and one `mat()` each.

## What's in the language

| Family | Built-ins |
|---|---|
| Noise | `noise` `perlin` `fbm` `ridged` `warp` `gauss` `blur` `grad` |
| Cells & scatter | `voronoi` (`.f1 .f2 .edge .id .cell`), `cells`, `scatter`, `irregular` |
| Layouts | `bricks` `tiles` `grid` `stripes` |
| Natural structures | `wood` (rings, cathedrals, pores, rays, knots; flat, quarter or end grain), `weave` (plain, twill, satin) |
| Vector drawing | SDFs `circle rect ellipse star poly seg bez`, `smin` `rot` `radial`, masks `fill stroke bevel glow`, `text` |
| Stylised | `ramp` `posterize` `hex` `herringbone` `chevron` `strands` `dist` `outline` `dither` |
| Fur | `shells N LEN DROOP` header, `alpha` and `comb` outputs |
| Mesh inputs | `wpos` `n` `fpos` `fid` `iid` `edge` `curv` (3D noise, one colour per facet, worn edges) |
| Language | params, `use "…"` imports, `def` functions, loops `sum/min/max(i, 0..n, …)`, per-seed `rand`/`pick`, swizzles, colours |

And in a scene:

- **Seamless tiles.** `size 512 tile` rounds every frequency to a whole number of periods, so the tile repeats without a seam.
- **Automatic UVs.** Metric, upright, never mirrored. `along="long"` runs the grain along a part's long side.
- **Variants.** `tint=[…]`, `label=[…]` or `variants=N` give each instance its own colour, text or seed, in one atlas.
- **Labels and detail maps.** Untiled images land on each instance's main face; `detail=` adds a finer second normal map.

`wood()` and `weave()` are shortcuts: [`examples/textures/recipes/`](examples/textures/recipes/) rebuilds both from the primitives above.

## Writing materials with an LLM

The loop that produced the palette:

1. **Load the reference.** `sculta tex --spec` (1,600 tokens) in the system prompt, or `inspect({topic: "tex"})` over MCP. Rare details sit in `--spec more` (1,292 tokens), read only when needed.
2. **Ask.** *"Carrara marble, soft grey veins, polished."* The model answers with about 150 tokens of `.ftex`.
3. **Check.** `sculta tex m.ftex --check` names the line of each error and suggests a fix (`did you mean 'fbm'?`).
4. **Look.** `--seeds 1..4` writes a contact sheet; `sculta tex preview scene.glb out.png` renders a baked GLB, PBR-lit, without a GPU.

## Limits

- **Procedural, not scanned.** Wood, stone and cloth hold up at furniture scale, not next to a photographed PBR set in a close-up.
- **Baked images weigh.** The roulette GLB is about 18 MB. Sculta warns above 2 MB per material and caps images at 4096 px.
- **CPU baking.** Multi-threaded; big atlases with many variants take seconds, not milliseconds.
- **Tiling is strict.** Rotations that are not multiples of 45° and non-integer ratios are refused, with an error that suggests the fix.

<sub>All images on this page are Sculta output rendered in Blender Cycles (CPU): the palette from the PNGs that <code>sculta tex</code> bakes (at 1024 px), the scenes from the exported GLBs with their materials untouched (alpha masks keep their glTF cutoff). Only the lights, camera and backdrop were added; the banner text, labels and code cards were composited afterwards. Token counts use the o200k tokenizer.</sub>

## About this fork

This branch (`showcase`) is a snapshot of [`feat/textures`](https://github.com/Phaired/sculta/tree/feat/textures) plus this page and its images; the PR branch has moved on since. The work is proposed upstream in [wrong-nebula/sculta#335](https://github.com/wrong-nebula/sculta/pull/335) (design: [#334](https://github.com/wrong-nebula/sculta/issues/334)). For everything else Sculta does (modelling language, MCP server, CAD export, benchmarks), see the [upstream README](https://github.com/wrong-nebula/sculta#readme) and [`AGENTS.md`](AGENTS.md).

### Also on this fork

From branch [`feat/geom-fixes`](https://github.com/Phaired/sculta/tree/feat/geom-fixes), merged here but not proposed upstream:

- **Cuts after `deform("lattice")` stay watertight.** Before deforming, only the edges that are too long are split, so a groove cut into a lattice-shaped body passes `--strict`. A mouse body drops from 28,640 to about 4,600 faces.
- **`bevel("all", r, segs=8)` rounds.** Any edge set gets a real fillet with spherical corners where the three fillets share a centre, instead of falling back to a one-segment chamfer. `segs=1` is unchanged.
- **Floating parts are flagged.** A `--scene` export or render warns when a group of parts touches neither the rest of the scene nor the ground, and names the nearest part and the gap (lint `FLOATING_PART`; `--allow-floating` for exploded views).
- **`inst()` names cannot collide silently.** Without `name=`, a second `inst()` that would reuse an earlier default name is an error asking for `name=`.
- **`eval --camera FILE`** frames `--render` like `sculta render --camera`.

Language additions kept to this fork (several `for` clauses, `if` filters, `xs[i]` and slices, comparisons and `and`/`or`/`not`, `x in xs`, lazy `a if c else b`, `**`, `str(n)`, `linspace enumerate zip sum rev lerp`, `group([...])`, and a `def` as a pipe step: `box(1, 1, 1) | lift(2)` calls `lift(box(1, 1, 1), 2)`). The full list is `sculta spec --topic lang`.

License: GPL-3.0, same as Sculta ([`LICENSE`](LICENSE)).
