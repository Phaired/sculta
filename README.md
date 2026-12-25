<p align="center">
  <img src="docs/showcase/banner.jpg" alt="sculta · tex: nine procedural materials on spheres and slabs, rendered in Blender Cycles" width="100%">
</p>

<p align="center">
  <a href="https://github.com/wrong-nebula/sculta/pull/335"><img src="https://img.shields.io/badge/upstream-PR%20%23335-8250df?style=flat-square" alt="Upstream PR #335"></a>
  <a href="https://github.com/wrong-nebula/sculta/issues/334"><img src="https://img.shields.io/badge/design-issue%20%23334-555?style=flat-square" alt="Design issue #334"></a>
  <img src="https://img.shields.io/badge/Rust-CPU%20only-b7410e?style=flat-square" alt="Rust, CPU only">
  <img src="https://img.shields.io/badge/compiles%20to-glTF%20%C2%B7%20MaterialX%20%C2%B7%20OpenUSD-2f6f4f?style=flat-square" alt="Compiles to glTF, MaterialX, OpenUSD">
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
  <a href="#interop-materialx--openpbr--usd">Interop</a> ·
  <a href="#limits">Limits</a>
</p>

This fork of [Sculta](https://github.com/wrong-nebula/sculta) adds **`.ftex`**, a small language for procedural PBR textures. A model writes a material as a few lines of maths. Sculta bakes it straight into the `.glb`, next to the geometry: base colour, roughness, metalness and a normal map, seamless, with UVs laid out on every part. The same `.ftex` also **compiles to standards**: MaterialX (OpenPBR, with a procedural nodegraph where one exists) and OpenUSD, so the material leaves Sculta in formats other tools already read.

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

The feature is **opt-in** (Cargo feature `tex`). Without it, Sculta builds and behaves exactly as upstream, and `mat(tex=…)` falls back to a flat colour. It adds no external crate: the PNG, JPEG and deflate codecs and the thread pool live in `sculta-tex`, which depends on `sculta-core` and `serde_json` only, like the upstream crates.

### Image textures too

Upstream's image textures (v0.5.1) work next to `.ftex`: `mat("label", texture="label.png", emissive_texture="glow.png")` embeds the PNG or JPEG in the GLB. One scene can mix both; a single material takes either `tex=` or `texture=`, not both.

This fork follows upstream [v0.5.1](https://github.com/wrong-nebula/sculta): the 20-format converter (`sculta convert`), `assert` contracts, 2D sketches, `repair()`, diagnostic render modes and the rest are described in the [CLI reference](docs/reference/cli.md) and the [language reference](docs/reference/language-and-formats.md).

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

## Materials

Sixteen materials, each with the code that makes it (below the grid) and what that code costs an LLM to write (o200k tokens for the whole file). Most are rendered with [Jolteon](https://github.com/wrong-nebula/jolteon), a GPU path tracer; the shell fur and the glass come from Blender Cycles.

<table>
<tr>
<td width="25%" align="center"><img src="docs/showcase/materials/leather_bag.jpg" alt="Leather tote, rendered with Jolteon" width="100%"><br><b>Leather tote</b><br><sub>612 tokens · Jolteon</sub></td>
<td width="25%" align="center"><img src="docs/showcase/materials/chesterfield.jpg" alt="Chesterfield tufting, rendered with Jolteon" width="100%"><br><b>Chesterfield tufting</b><br><sub>75 tokens · Jolteon</sub></td>
<td width="25%" align="center"><img src="docs/showcase/materials/leopard.jpg" alt="3D leopard, rendered with Jolteon" width="100%"><br><b>3D leopard</b><br><sub>120 tokens · Jolteon</sub></td>
<td width="25%" align="center"><img src="docs/showcase/materials/fur_shells.jpg" alt="Shell fur, rendered with Cycles" width="100%"><br><b>Shell fur</b><br><sub>245 tokens · Cycles</sub></td>
</tr>
<tr>
<td width="25%" align="center"><img src="docs/showcase/materials/glass.jpg" alt="Tinted glass, rendered with Cycles" width="100%"><br><b>Tinted glass</b><br><sub>184 tokens · Cycles</sub></td>
<td width="25%" align="center"><img src="docs/showcase/materials/oak.jpg" alt="Oak, rendered with Jolteon" width="100%"><br><b>Oak</b><br><sub>209 tokens · Jolteon</sub></td>
<td width="25%" align="center"><img src="docs/showcase/materials/parquet.jpg" alt="Oak parquet, rendered with Jolteon" width="100%"><br><b>Oak parquet</b><br><sub>264 tokens · Jolteon</sub></td>
<td width="25%" align="center"><img src="docs/showcase/materials/chrome.jpg" alt="Chrome, rendered with Jolteon" width="100%"><br><b>Chrome</b><br><sub>59 tokens · Jolteon</sub></td>
</tr>
<tr>
<td width="25%" align="center"><img src="docs/showcase/materials/brass.jpg" alt="Brushed brass, rendered with Jolteon" width="100%"><br><b>Brushed brass</b><br><sub>107 tokens · Jolteon</sub></td>
<td width="25%" align="center"><img src="docs/showcase/materials/rust.jpg" alt="Rusted steel, rendered with Jolteon" width="100%"><br><b>Rusted steel</b><br><sub>210 tokens · Jolteon</sub></td>
<td width="25%" align="center"><img src="docs/showcase/materials/granite.jpg" alt="Granite, rendered with Jolteon" width="100%"><br><b>Granite</b><br><sub>161 tokens · Jolteon</sub></td>
<td width="25%" align="center"><img src="docs/showcase/materials/brick.jpg" alt="Red brick, rendered with Jolteon" width="100%"><br><b>Red brick</b><br><sub>163 tokens · Jolteon</sub></td>
</tr>
<tr>
<td width="25%" align="center"><img src="docs/showcase/materials/denim.jpg" alt="Denim, rendered with Jolteon" width="100%"><br><b>Denim</b><br><sub>148 tokens · Jolteon</sub></td>
<td width="25%" align="center"><img src="docs/showcase/materials/ceramic.jpg" alt="Glazed ceramic, rendered with Jolteon" width="100%"><br><b>Glazed ceramic</b><br><sub>135 tokens · Jolteon</sub></td>
<td width="25%" align="center"><img src="docs/showcase/materials/concrete.jpg" alt="Cast concrete, rendered with Jolteon" width="100%"><br><b>Cast concrete</b><br><sub>147 tokens · Jolteon</sub></td>
<td width="25%" align="center"><img src="docs/showcase/materials/lowpoly.jpg" alt="Low-poly terrain, rendered with Jolteon" width="100%"><br><b>Low-poly terrain</b><br><sub>158 tokens · Jolteon</sub></td>
</tr>
</table>

### The code behind each one

**Leather tote** · 612 tokens · <a href="docs/showcase/materials/leather_dye.ftex">source</a>. Two layers: an object-scale dye that wears where the leather bends (<code>bend</code>) and darkens in hollows (<code>ao</code>), plus a 6 cm pebble-grain tile laid over it with <code>detail=</code>. Excerpt of the dye; tokens count both whole files.

```ftex
param usure = 1 [0..1]
tone = fbm(wpos*5, oct=5)
edge_w = smoothstep(10, 30, bend)
seat_w = smoothstep(0.55, 0.95, n.z) * smoothstep(0.45, 0.75, fbm(wpos*2.5 + 3, oct=3))
wear = usure*clamp(edge_w + 0.6*seat_w, 0, 1) * smoothstep(0.25, 0.65, fbm(wpos*22, oct=4) + 0.15)
dirt = 0.7*smoothstep(0.8, 0.35, ao) * (0.55 + 0.45*fbm(wpos*9 + 2, oct=3))
c = mix(c, c*1.2 + vec(0.08, 0.055, 0.035), 0.85*wear)
c = mix(c, c*0.5, 0.7*dirt)
rough = 0.7 + 0.08*tone - 0.3*wear - 0.15*seat_w + 0.08*dirt
```

**Chesterfield tufting** · 75 tokens · <a href="docs/showcase/materials/leather_dye.ftex">dye</a>, <a href="docs/showcase/materials/leather_grain.ftex">grain</a>. Shape, not texture: <code>cushion(tufts=, pleats=true)</code> pulls the buttons in and folds the diamonds between them; the two leather layers dress it. Run it next to the two <code>.ftex</code> files.

```sculta
back = cushion(0.56, 0.56, 0.1, seam=0.5, tufts=(5, 4), tuft_r=0.22, pleats=true)
  | mat("leather", tex="leather_dye.ftex", detail="leather_grain.ftex", detail_tile=0.06)
```

**3D leopard** · 120 tokens · <a href="examples/textures/leopard.ftex">source</a>. <code>rosettes()</code> gives one broken ring per cell, read in 3D so the spots run across seams.

```ftex
size 1024 tile
r = rosettes(pos*6)
fond = mix(#c89a4e, #e8cf98, 0.5 + 0.5*fbm(pos*10))
coeur = mix(fond, #a56a2a, 0.7)
base = mix(mix(fond, coeur, r.inner), #2a1a10, r.ring)
rough = 0.8
```

**Shell fur** · 245 tokens · <a href="examples/textures/fur.ftex">source</a>. <code>shells 24</code> exports 24 alpha-masked layers; <code>strands()</code> draws the hair and <code>comb</code> leans it.

```ftex
size 1024 tile
shells 24 0.025 0.4
s = strands(pos*60, len=3, width=0.5, angle=90, flow=0.3, freq=3, n=2, field=1)
tab = smoothstep(0.45, 0.6, fbm(warp(pos*vec(2, 5), amount=0.3), oct=3))
hair = mix(#c47a35, #3a2414, tab) * (0.85 + 0.3*hash(s.id))
base = mix(rgb(0.08, 0.05, 0.03), mix(hair, #e8c08a, 0.3*s.t), s.mask)
alpha = (0.55 + 0.45*hash(s.id + 0.3)) * s.mask * (1 - 0.5*s.t)
comb = 0.8*s.dir
rough = 0.75
sheen = #5a3a20
```

**Tinted glass** · 184 tokens. No texture: <code>transmission</code>, <code>ior</code> and a coloured, partly opaque body. The render is the wine-glass scene; below are its three glass materials and a bottle to try them on.

```sculta
mat("glass", color=(1,1,1), roughness=0.0, transmission=1, ior=1.5, alpha=0.35)
mat("green_glass", color=(0.36,0.66,0.28), roughness=0.02, transmission=1, ior=1.52, alpha=0.7)
mat("wine", color=(0.60,0.03,0.07), roughness=0.0, transmission=1, ior=1.34, alpha=0.92)
bottle = revolve([(0,0), (0.037,0), (0.037,0.2), (0.012,0.25), (0.012,0.3), (0,0.3)], segs=48) | mat("green_glass")
```

**Oak** · 209 tokens · <a href="docs/showcase/palette/01_oak.ftex">source</a>. <code>wood()</code>: rings, pores, rays and knots of a flat-sawn board.

```ftex
size 512 tile
scale 3
w = wood(pos, rings=22, depth=0.3, irr=0.6, pores=120, rays=40, knots=0.05)
e = 1 - smoothstep(0, 0.3, w.ring)
c = #b88d60*(0.9 + 0.15*hash(w.board*5.3))
base = mix(c, c*vec(0.72, 0.62, 0.52), 0.7*e)*(1 - 0.3*w.pore)*(1 + 0.06*w.ray)
base = mix(base, c*0.45, w.knot)
rough = 0.5 + 0.1*w.pore
height = 0.5 - 0.04*w.pore - 0.02*e
```

**Oak parquet** · 264 tokens · <a href="docs/showcase/palette/25_parquet.ftex">source</a>. <code>bricks()</code> lays the planks, each cut from its own board (<code>b.id</code>).

```ftex
size 1024 tile
scale 1
b = bricks(pos*vec(3, 5), w=3, h=1, mortar=0.012, offset=0.37, bevel=0.015)
w = wood(vec(pos.x*5 + 7*b.id, pos.y*5), rings=12, depth=0.3, irr=0.7, pores=110)
e = 1 - smoothstep(0, 0.3, w.ring)
c = mix(#c39a68, #8f6a42, hash(b.id*9.1))*(0.92 + 0.1*hash(w.board))
base = mix(#3b2a1c, mix(c, c*vec(0.74, 0.64, 0.54), 0.65*e)*(1 - 0.25*w.pore), b.mask)
rough = 0.32 + 0.1*w.pore
height = 0.2 + 0.7*smoothstep(0, 0.02, b.edge) - 0.03*w.pore
```

**Chrome** · 59 tokens · <a href="examples/textures/chrome.ftex">source</a>. Six lines: a mirror metal with faint polishing streaks.

```ftex
size 256 tile
s = fbm(pos*vec(2,200), oct=3)
base = rgb(0.95 + 0.03*s)
metal = 1
rough = 0.04 + 0.03*s
```

**Brushed brass** · 107 tokens · <a href="examples/textures/brass.ftex">source</a>. Warm metal, brushed along one axis (<code>pos*vec(2,200)</code>).

```ftex
size 512 tile
s = fbm(pos*vec(2,200), oct=3)
t = fbm(pos*3, oct=4)
base = #e0b05a*(0.92 + 0.08*s + 0.08*t)
metal = 1
rough = 0.16 + 0.06*s + 0.04*t
height = 0.5 + 0.01*s
```

**Rusted steel** · 210 tokens · <a href="docs/showcase/palette/09_rust.ftex">source</a>. Metal where the steel shows, matte where the rust grows (<code>metal = 1 - mask</code>).

```ftex
size 512 tile
scale 3
r = fbm(warp(pos*2, amount=0.5), oct=6)
mask = smoothstep(0.38, 0.55, r)
pit = 1 - smoothstep(0.05, 0.15, voronoi(pos*30).f1)
rc = mix(#6e2a12, #b5602e, fbm(pos*18))*(0.8 + 0.3*fbm(pos*60))
base = mix(#7d7f84*(0.85 + 0.2*fbm(pos*8)), rc, mask)*(1 - 0.35*pit*mask)
metal = 1 - mask
rough = mix(0.4, 0.95, mask)
height = 0.5 + 0.15*mask - 0.1*pit*mask
```

**Granite** · 161 tokens · <a href="docs/showcase/palette/05_granite.ftex">source</a>. Two <code>voronoi()</code> scales for feldspar and dark mica grains, polished.

```ftex
size 512 tile
scale 6
a = voronoi(pos*8)
b = voronoi(pos*19)
c = mix(#b9aea4, #e8e1d8, smoothstep(0.4, 0.6, a.id))
c = mix(c, #2b2626, step(0.82, b.id))
base = mix(c, #a0675a, step(0.9, a.id)*0.7)*(0.9 + 0.2*noise(pos*40))
rough = 0.18 + 0.2*step(0.82, b.id)
height = 0.5
```

**Red brick** · 163 tokens · <a href="docs/showcase/palette/17_brick.ftex">source</a>. Running bond with varied bricks and chipped edges.

```ftex
size 512 tile
scale 4
b = bricks(pos*vec(1, 2), w=2, h=1, mortar=0.08, jitter=0.1)
n = fbm(pos*8)
c = mix(#7c2f1f, #b5543a, b.id)*(0.8 + 0.4*n)
base = mix(#b8b0a2*(0.8 + 0.3*n), c, b.mask)
rough = 0.85
height = 0.25 + 0.6*smoothstep(0, 0.08, b.edge + 0.05*(n - 0.5))
```

**Denim** · 148 tokens · <a href="docs/showcase/palette/12_denim.ftex">source</a>. <code>weave()</code>: a 3/1 twill, indigo warp over white weft, faded.

```ftex
size 512 tile
bump 0.5
scale 64
t = weave(pos, pat=1, a=3, b=1, w=0.92, irr=0.4)
fade = fbm(pos*0.05, oct=3)
c = mix(#e8e4da, mix(#1f2f57, #4a6496, fade), t.warp)
base = c*(0.65 + 0.4*t.h)*(0.9 + 0.15*t.fiber)
rough = 0.85
height = t.h
```

**Glazed ceramic** · 135 tokens · <a href="docs/showcase/palette/13_ceramic_tiles.ftex">source</a>. Glossy glaze on the tiles, matte grout (<code>rough = mix(0.8, 0.08, t.mask)</code>).

```ftex
size 512 tile
scale 4
t = tiles(pos, w=1, h=1, mortar=0.05)
c = mix(#2f6f8f, #3f86a6, t.id)*(0.95 + 0.08*fbm(pos*3))
base = mix(#d8d4cc, c, t.mask)
rough = mix(0.8, 0.08, t.mask)
height = 0.3 + 0.6*smoothstep(0, 0.04, t.edge)
```

**Cast concrete** · 147 tokens · <a href="docs/showcase/palette/07_concrete.ftex">source</a>. Mottled grey, <code>scatter()</code> air holes, faint formwork joints.

```ftex
size 512 tile
scale 4
m = fbm(pos*2, oct=6)
holes = scatter(pos*12, density=0.15, size=0.25)
j = stripes(pos.y*1, width=0.02, soft=0.01)
base = #9a9893*(0.8 + 0.4*m)*(1 - 0.5*holes.mask)*(1 - 0.08*j)
rough = 0.85
height = 0.5 + 0.1*(m - 0.5) - 0.3*holes.mask
```

**Low-poly terrain** · 158 tokens · <a href="examples/textures/lowpoly/terrain.ftex">source</a>. One colour per face (<code>fid</code>, <code>filter nearest</code>): grass, rock by slope, snow by height.

```ftex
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
```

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

## Interop: MaterialX / OpenPBR / USD

`.ftex` is the short form an agent writes. It compiles to standard formats:

```
                 ┌─> baked glTF 2.0 (.glb, in the model)
                 ├─> material.mtlx             MaterialX 1.39: open_pbr_surface + standard_surface fallback
  wood.ftex ─────┼─> material_procedural.mtlx  MaterialX nodegraph (noise2d/3d, cellnoise2d, worleynoise2d…)
                 └─> material.usda             OpenUSD: UsdPreviewSurface

  model.sculta ──> model.glb + model.usda + model_maps/*.mtlx   the whole scene, maps baked on the real mesh
```

```
sculta tex felt.ftex --mtlx --usd --out felt/
sculta eval --out model.glb --usd --mtlx model.sculta
```

The maps follow the names and layout of hypbr's `materialx` and `usd` targets (`albedo_delit.png`, `normal.png` OpenGL +Y, `roughness.png`, `metallic.png`, `ao.png`, `height16.png`), so a material from either tool goes through the same pipeline.

The felt material, 88 tokens with its comment line:

```
size 1024 tile
scale 4
m = fbm(pos*3, oct=4)
n = noise(pos*200)
base = #0d6a32*(0.86 + 0.28*m)*(0.94 + 0.12*n)
rough = 0.95
height = 0.5 + 0.1*n
```

becomes a MaterialX nodegraph of 276 lines (4,227 tokens). It starts with the scale, in metres per repeat, then the first octave of `fbm`, its seed turned into a coordinate offset:

```xml
<input name="uv_tile" type="vector2" value="0.5, 0.5" />
<place2d name="uv_place2d" type="vector2">
  <input name="texcoord" type="vector2" nodename="uv_texcoord" />
  <input name="scale" type="vector2" interfacename="uv_tile" />
</place2d>
…
<noise2d name="m_noise2d" type="float">
  <input name="texcoord" type="vector2" nodename="m_add" />
  <input name="amplitude" type="float" value="0.47117293" />
  <input name="pivot" type="float" value="0.5" />
</noise2d>
```

Outputs whose expression uses a function with no standard node (bricks, text, strata, creases…) keep their baked image, and one warning names the functions.

<p align="center">
  <img src="docs/showcase/interop.jpg" alt="Leather, brass, felt and brick: the glTF in Jolteon, the OpenUSD import in Blender 5.3, and the MaterialX graph baked by MaterialX's own GLSL baker (or the baked map)" width="80%">
</p>

**Checked on all 81 materials** of the repository, the city kit and the spec recipes:

| Check | Result |
|---|---|
| MaterialX 1.39.4 `validate()` (116 `.mtlx`) | 81 / 81 |
| GLSL generation | 81 / 81 |
| `usdchecker` | 81 / 81 |
| USD import into Blender 5.3, all maps | 81 / 81 |
| glTF render | 81 / 81 |
| Scene export from the model (`usdchecker`) | 81 / 81 |
| Reference cube for mesh-input textures (`usdchecker` + Blender) | 7 / 7 |

- **Same scale on both sides.** The exported material expects UVs in metres, as the GLB's are: a `place2d` (MaterialX) or `UsdTransform2d` (USD) applies the repeat, 0.5 m by default like `mat()`, `--tile M` to match `mat(tile=M)`. A 1 m tiled floor shows 4×4 tiles in the GLB and in Blender.
- **Noise calibrated on the `.ftex`.** `noise` is value noise built from `cellnoise2d`, `perlin` and `fbm` use `noise2d`/`noise3d` with the `.ftex` spread and octave law, and each call's seed becomes a coordinate offset. On the 25 procedural graphs of the repository and the city kit, compared to the `.ftex` bake: spread ratio 0.54 → 1.00 (median), mean error 0.0049 → 0.0005, frequency error 7.9 % → 1.7 %.
- **Mesh inputs.** A texture that reads the mesh (`edge`, `wpos`, `fid`, `n`, `curv`…) can only be exact on its model: `sculta eval --usd --mtlx` writes the scene with the GLB's own baked maps. Exported alone, it is also baked on a 40 cm reference cube with bevelled edges, and says so.

Procedural coverage: 31 full graphs, 4 partial, 46 baked only. Size in o200k tokens against 15,343 for the `.ftex`: 5.0× for the baked `.mtlx`, 5.1× for the `.usda`, 23× for the procedural graphs (98,379 against 4,361). That gap is why agents write `.ftex` and the standard files are generated.

Limits:

- **Look, not pixels.** MaterialX noises use other hashes, so the same seed draws another random field: the statistics match, the pixels never will.
- **No seamless repeat.** MaterialX noise is not periodic: under `uv_tile` the graph noise continues across repeats instead of tiling. The baked maps tile.
- **Not exported yet.** Sheen, coat, fur shells and unlit looks; AO is white in a lone texture's files.

## Benchmark: .ftex vs Blender nodes

The same model wrote four materials (leather, brick, oak and rust) twice each: once as `.ftex`, and once as a bpy script that builds Blender shader nodes. Every case had three independent trials with identical prompts. Each file was run to a GLB and checked with the Khronos validator, then a blind judge scored the renders. These are our own measurements, not an independent audit: M1 Max, Blender 5.3.1. Protocol, scripts, every generated file and the raw JSON: [`bench/tex-vs-bpy`](bench/tex-vs-bpy). The first run, made with Blender 3.0, is kept there too.

| Model | Tool | Pass@3 | Runs passed | Code tokens | Script → GLB | Blind judge /10 |
|---|---|---|---|---|---|---|
| Sonnet | .ftex | 100% | 12/12 | 472 | 0.83 s | 6.8 |
| Sonnet | bpy nodes | 100% | 9/12 | 2022 | 1.92 s | 5.3 |
| Haiku (brick) | .ftex | 100% | 2/3 | 355 | 0.29 s | 8.5 |
| Haiku (brick) | bpy nodes | 100% | 3/3 | 1669 | 1.54 s | 3.0 |

- **Scores per material (Sonnet), `.ftex` vs bpy:** `.ftex` scored higher on all four. Leather 5.7 vs 4.0, brick 8.0 vs 7.3, oak 6.7 vs 4.3, rust 7.0 vs 5.0.
  - In the Blender 3.0 run, Blender won leather and brick (brick 8 vs 6).
  - Between the two runs, the `.ftex` reference gained one rule: scale `p` by one constant on both axes.
- **Failures:**
  - Three of Sonnet's bpy scripts misused the Blender 5.3 API.
  - One of Haiku's `.ftex` files mixed a `vec3` with a `vec2`. The compiler reported the line.
  - Haiku's bpy bricks did run, but they stretch into stripes on two faces of the cube.
- **Size:** a `.ftex` file is about 4× shorter than the bpy script that does the same job.

## Benchmark: models on Sculta

One agent per object models it from scratch with the `sculta` CLI, renders it and looks at the render, then exports a GLB. Ten objects: three from a reference photo, four from a text description, three invented. One run per object and setup, scored by a cheap vision judge (two gradings per object). Our own measurements, small sample: treat differences under a point as noise. Briefs, per-object tokens and scores, and every final render: [`bench/ember`](bench/ember).

| Agent | Brief | Tokens (10 objects) | Fidelity /10 | Quality /10 | Cost |
|---|---|---|---|---|---|
| Muse Ember 1.1 (free) | step-by-step | 16.6 M | 8.1 | 6.9 | $0 |
| Claude Opus | step-by-step | 12.8 M | 7.7 | 6.8 | $9.39 |
| Muse Ember 1.1 (free) | goal + done criteria | 12.6 M | 8.1 | 7.3 | $0 |
| Muse Ember 1.1 (free) | goal + done criteria + `--verdict` | 10.8 M | 8.0 | 7.3 | $0 |

- **The free model is level with Opus** on this set. Opus is about twice as fast per object.
- **Give the goal, not the steps.** The same model used 35% fewer tokens with a brief that states the goal and when it is done, plus the one-line `eval --verdict` loop, for the same scores. That brief is the default in [`AGENTS.md`](AGENTS.md#3-agent-brief-and-loop) and [`SKILL.md`](skills/sculta/SKILL.md).
- **How far to trust the judge:** re-scoring the same 10 final renders moved its notes by 0.35 (fidelity) and 0.20 (quality) on average, at most 1 point. Adding an automatic close-up of the most detailed area (`juge3`) moved some objects beyond that: the slot machine 6.3 → 9 (its text becomes readable), the teapot's quality 7.8 → 6 (facets visible up close). Means 7.9/7.3 → 8.2/7.3. Later replays use `juge3`.
- **`bulge` and `+` on lists, replayed with `juge3`** (5 objects, too few to conclude): no agent wrote `bulge(` although it was in the spec and the brief, and the armchair dropped 6.5/5.5 → 5/5 ("a faceted cube instead of a rounded club chair"). The spec line now says what it is for (club chair, cushion, barrel) with a one-line example. The `+` replay cut tokens by 42% on the roulette and slot machine; the roulette rose 7/7 → 8/8 with no failed eval (5 before), the slot machine fell 9/8 → 7.5/4.5: its agent drew a 16 cm "777" in `text3d`, whose 5×7 pixel font showed its steps at that size; glyphs are now smooth outlines of that font.
- **`bulge` once agents actually see it** (the bench briefs had embedded a stale copy of the spec; it is now the live `sculta spec`): the armchair agent used `bulge` in 10 of its 13 drafts, scored 7.5/8 (6.5/5.5 before; one object, judge ±1) and 1.88M tokens (1.53M). Its last body dropped `bulge` after two engine failures: a union of separately bulged boxes pinched, and `union([...]) | bulge()` folded through 1 cm steps that subdivision had filled densely. The swell is now solved per unit length, not per vertex, and that script runs. The stump agent never used `bulge` (8/6, 8.5/7 before).
- **After the `bulge` fix** (armchair alone, one run): `bulge` stays in the final body and appears in 12 of 14 drafts; 8/6, 2.8M tokens, 6 of 12 evals failed. Sorting every failed eval of the last replays (14): unions of separately bulged parts (5, now answered with "bulge the union"), a bevel too wide for its edges (2, the error now gives a width that fits), a smooth tube turning tighter than its radius (1, now builds), the old `bulge` fold (1, fixed), `allow()` written as a statement (2, already answered with the fix), `spec --help` (1, now prints the help), a `tile` texture reading `wpos` (1, already answered). Several failures were the same file run twice unchanged.
- **Single runs mislead.** bulge5 (no failed eval, 1.34M tokens, 7.5/6) and bulge6 (5/4.5, the lowest of the series) ran the same task on two close binaries; the gap was the agent's draw, not the engine. Two checks replace those one-run conclusions:
  - *Same scripts, old engine against new* (the final scripts of bulge4, 5 and 6, each rendered by both binaries and judged blind in pairs, both orders): 5 ties and 1 win for the newer engine (the front-panel zigzag of bulge5, seen in one order only). The faceting and `bulge` changes help little at the judge's eye: what the agent builds weighs far more.
  - *Three runs and the median* (armchair, binary b6e9c15): 7.5/6, 1.83M tokens, 5 failed evals (0, 5 and 6 per run). The run without failures does not repeat.
  - *Again with the one-body rule and the named tangent-union hint* (binary a95c945): 8.5/7, 1.43M tokens (-22%), still 5 failed evals (6, 5 and 1 per run). Three draws, so a one-point gain is within reach of chance; the failure count did not move.
  - *Then with "bevel boxes only" and the bulge seam fix* (binary 2f394b8): 7/6, 1.41M tokens, 2 failed evals. Fewer failures; the score moved down by as much as it had moved up, inside the judge's noise. The run that used no `bulge` scored lowest.
- **Failed evals of those three runs** (11, replayed): unions of rounded or swollen parts that touch almost tangent (5) and a loft whose walls cross (1), both answered with the place and the fix but not something the engine can avoid; a `bulge` that folds the surface where parts meet (3, answered); `allow(...)` on a line of its own (1, now accepted: it applies to the parts after it); `inst("leg", ...)` naming a part by string (1, now accepted). The repeat guard also forgets a failure when the binary is rebuilt.
- **Failed evals of the second three runs** (12, replayed): no tangent union left, the agents built one body as told. `bulge` folding the body (5): one cause was the engine's, proven by a correct hand-written block armchair (bevel, two cuts, `bulge`) that folded since the bevel change; vertices a hair from a held seam now move at most half their distance to it, which also saves one of the five. The other 4 and the rest have no correct script that fails, so they count as agent geometry: `bevel(all)` over a union of cylinders and spheres (3), unions with coincident or tangent pieces such as a sphere on a tube end of the same radius (3), and a bevel too wide for the gaps between edges (1).
- **Tapered, smooth tubes** (`tube(r=[...], smooth=true)`), replayed on the 4 objects with stems, roots, a spout and springs (4 objects, judge ±1): fidelity 8.5 → 9.1, quality 7.5 → 7.9, tokens +25% (longer, more detailed scripts; no new error).
- **Five draws per object, start of day against end of day** (Muse Ember 1.1, binaries 52e5da3 and ca75055, median of the five draws, all 30 runs scored). Fidelity/quality, tokens, failed evals:

  | Object | 52e5da3 | ca75055 |
  |---|---|---|
  | armchair | 8/6, 1.48M, 1 | 7.5/6.5, 1.58M, 2 |
  | slot machine | 8/7, 0.95M, 2 | 8/7, 1.03M, 0 |
  | roulette | 8/7, 2.06M, 4 | 7.5/7, 1.43M, 0 |

  The scores do not separate the two engines (within half a point either way). The gain is in failed evals: none on the roulette and the slot machine (4 and 2 before), 2 on the armchair (1 before), and the roulette took 31% fewer tokens. Per-draw numbers: `results/ember_nuit_*.median.json`.
- **Recipes for round objects, measured and dropped** (Claude Sonnet sub-agents as both agents and judge, not Ember: 3 objects × 3 draws × 2 specs, judged blind from renders made the same way). A spec with a worked car body (two rounded `extrude2d` side profiles) and `revolve(round=)` for basins scored lower than the spec without them: car form 5 against 7, pedestal sink 6 against 8, bottle 7 against 6 (noise), at the same tokens. Without the recipe the agents lofted rounded plan sections and smoothed them, which reads rounder than the recipe; with it they copied the flat profiles. The recipe stayed out.
- **Metal and worn-surface recipes on a whole object** (a red-dot sight, Claude Sonnet sub-agents as agents and judge, 3 draws per spec, judged blind on three views): materials 6 against 6, fidelity 6 against 5, quality 7 against 6, tokens +6%. Inside the noise: the best edge wear of the six and the worst ("grainy, hammered") both came with the recipes. The recipes stay, measured on their own photo bench; no gain is claimed on whole objects.

## Limits

- **Procedural, not scanned.** Wood, stone and cloth hold up at furniture scale, not next to a photographed PBR set in a close-up.
- **Baked images weigh.** The roulette GLB is about 18 MB. Sculta warns above 2 MB per material and caps images at 4096 px.
- **CPU baking.** Multi-threaded; big atlases with many variants take seconds, not milliseconds.
- **Tiling is strict.** Rotations that are not multiples of 45° and non-integer ratios are refused, with an error that suggests the fix.

<sub>All images on this page are Sculta output. The Materials gallery is rendered with Jolteon (GPU path tracer, studio light), except the shell fur and the glass. Everything else is rendered in Blender Cycles (CPU): the palette from the PNGs that <code>sculta tex</code> bakes (at 1024 px), the scenes from the exported GLBs with their materials untouched (alpha masks keep their glTF cutoff). Only the lights, camera and backdrop were added; the banner text, labels and code cards were composited afterwards. Token counts use the o200k tokenizer.</sub>

## About this fork

This branch (`main` of the fork, kept identical to `showcase`) is a snapshot of [`feat/textures`](https://github.com/Phaired/sculta/tree/feat/textures) plus this page and its images; the PR branch has moved on since. It also contains upstream v0.5.1. The work was proposed upstream in [wrong-nebula/sculta#335](https://github.com/wrong-nebula/sculta/pull/335) (design: [#334](https://github.com/wrong-nebula/sculta/issues/334)). For everything else Sculta does (modelling language, MCP server, CAD export, benchmarks), see the [upstream README](https://github.com/wrong-nebula/sculta#readme) and [`AGENTS.md`](AGENTS.md).

### Also on this fork

From branch [`feat/geom-fixes`](https://github.com/Phaired/sculta/tree/feat/geom-fixes), merged here but not proposed upstream:

- **Cuts after `deform("lattice")` stay watertight.** Before deforming, only the edges that are too long are split, so a groove cut into a lattice-shaped body passes `--strict`. A mouse body drops from 28,640 to about 4,600 faces.
- **`bevel("all", r, segs=8)` rounds.** Any edge set gets a real fillet with spherical corners where the three fillets share a centre, instead of falling back to a one-segment chamfer. `segs=1` is unchanged.
- **Floating parts are flagged.** A `--scene` export or render warns when a group of parts touches neither the rest of the scene nor the ground, and names the nearest part and the gap (lint `FLOATING_PART`; `--allow-floating` for exploded views).
- **`inst()` names cannot collide silently.** Without `name=`, a second `inst()` that would reuse an earlier default name is an error asking for `name=`.
- **`eval --camera FILE`** frames `--render` like `sculta render --camera`.

Language additions kept to this fork (several `for` clauses, `if` filters, `xs[i]` and slices, comparisons and `and`/`or`/`not`, `x in xs`, lazy `a if c else b`, `**`, `str(n)`, `linspace enumerate zip sum rev lerp`, `group([...])`, and a `def` as a pipe step: `box(1, 1, 1) | lift(2)` calls `lift(box(1, 1, 1), 2)`). The full list is `sculta spec --topic lang`.

License: GPL-3.0, same as Sculta ([`LICENSE`](LICENSE)).
