# .ftex: procedural textures

One .ftex = ONE material: base colour (sRGB), ORM (R=AO 1, G=rough, B=metal), normal map (from `height`, glTF). Each seed = a variant.

## Syntax
- One statement per line (or `;`); `# comment`.
- Headers: `size 1024 tile` (resolution; `tile`: seamless), `aa 2` (2x2 supersampling), `scale 4` (pos runs 0..4), `bump 1` (relief strength).
- Params (constants; override: `mat(..., name=v)`, `--set name=v`): `param wear = 0.5 [0..1]`, `param tint = #c0392b` (colour), `param label = "17"` (string for `text`).
- `name = expression` (reassignable); `def f(a, b=1) = expression` (any types, string too; no recursion).
- Operators: `+ - * / ^` (power; negative base: integer exponent), `< > <= >=` (→ 0 or 1), `( )`, unary `-`.
- Types: `float`, `vec2`, `vec3` (a float acts per component). Swizzles: `.x .y .z`, `.r .g .b`, `.xy`, `.yx`, `.rgb`…
- Colours: `#rrggbb`, `#rgb`, `red black white green blue yellow orange gold gray` (+French).
- Inputs: `uv` (vec2 0..1 over the image, y down), `pos` (= uv*scale); constants (default 1, `--set face=0`): `face` (0 side, 1 top, 2 bottom), `aspect` (face width/height, not with `tile`); `color` (rgb) = `mat(color=)`, tints one .ftex.
- Named arguments (`fbm(pos*8, oct=6)`) must be constant (number, param, `rand`, `pick`), except `at`/`p`/`rot`/`fit` of `text`.

## Outputs (variables)
`base` (rgb or grey float, REQUIRED), `rough` (default 0.5), `metal` (0), `height` (0..1, default 0.5, → normal map), optional `alpha` and `emit` (rgb glow: emissive texture × `mat(emissive=)`, default 1).

## Functions
Math: `rgb(r,g,b)`/`rgb(grey)`, `vec(a,b[,c])`, `mix(a,b,t)`, `clamp(x[,lo,hi])`, `smoothstep(e0,e1,x)`, `step(e,x)`, `fract`, `floor`, `abs`, `sign`, `sin`, `cos`, `sqrt`, `atan2(y,x)`, `min`, `max` (2+ args), `pow`, `mod(a,b)`, `length`, `dot`, `posterize(x, n)` (n levels), `lum(rgb)`, `hash(x)` → random [0,1) per value, `sel(i, a0, …, an)` → a_k, k = floor(i) clamped (any type).

Loops: `sum(i, 0..3, expr)`, `prod`, `min`, `max`; i = 0, 1, 2 (≤ 256): `max(k, 0..3, text(sel(k,"A","B","C"), at=vec(0.2+0.3*k, 0.5)))`.

Noises (0..1, mean 0.5; frequency = coordinate multiplier):
- `noise(p)` value noise; `perlin(p)` gradient noise.
- `fbm(p, oct=5, gain=0.5, lac=2)` clouds; `ridged(…)` same, thin ridges (veins, cracks).
- `voronoi(p, jitter=1)` → `.f1` (to centre), `.f2`, `.edge` (to border), `.id` (0..1), `.cell` (centre).
- `warp(p, amount=0.3, oct=3, freq=1)` → p distorted by fbm (vec2), organic.
- `gauss()` per-pixel noise; `blur(expr, r=0.01)` blurs over the image (r: fraction of width); `grad(x)` → vec2 per uv: `dot(grad(d), vec(-1,-1))` lights a bevel.

Patterns (p in pattern units):
- `bricks(p, w=2, h=1, mortar=0.06, offset=0.5, jitter=0, bevel=0.06)` → `.mask` (1 brick, 0 joint), `.id` (0..1 per brick), `.edge` (dist. to joint), `.local` (vec2 0..1), `.cell` (column, row). `jitter` shifts vertical joints.
- `tiles(p, w=1, h=1, mortar=0.06, offset=0, …)`: same, aligned slabs.
- `stripes(x, width=0.5, soft=0.05)` → 1 in the band, else 0, period 1.
- `grid(p, nx, ny, at=vec(x0,y0), size=vec(w,h))`: nx×ny cells in ONE rectangle → `.i` `.j` (-1 outside), `.id` (j*nx+i), `.inside`, `.local`, `.center`, `.cell` (cell size), `.line` (dist. to nearest line, frame included).

Natural (p vec2; constant args):
- `wood(p, rings=12, cut=0, depth=0.6, taper=0.3, irr=0.5, pores=0, rays=0)`: p in board widths, x = grain, a board per unit of y; `cut` 0 flat sawn, 1 quarter, 2 end; counts per board width → `.t` (years), `.ring` (0 early → 1 late wood), `.pore`, `.ray`, `.board` (id), `.edge`.
- `weave(p, pat=0, a=2, b=1, w=0.9, irr=0.3)`: a yarn per unit, warp along y; `pat` 0 plain, 1 twill a/b, 2 satin (a ends, step b); `irr` slubs → `.h`, `.warp` (1 on top), `.id`, `.fiber`, `.gap`.
- Recipes: leather, cracks `v.f2 - v.f1` (v = `voronoi(warp(p))`); cavity `h - blur(h)` → dirt, rough; scatter: shape at `v.cell`.

Shapes → signed distance d (p units, <0 inside, up = -y): `circle(p, r)`, `rect(p, size, r=0)`, `ellipse(p, size)` (centred, full size), `star(p, r, n=5, inner=0.5)` (point up), `poly(p, v1, v2, …)` (3..64 const vec2), `seg(p, a, b)`, `bez(p, a, b, c)` (control b; unsigned), `textd(…)` (text args: dist. to ink); n inner k soft constant. `min`/`max` union/inter., `smin(a, b, k=0.05)` smooth union; `rot(p, deg)` turns CCW; `radial(p, n)` repeats a shape drawn on the up axis n×. Masks: `fill(d, soft=auto)`, `stroke(d, w, soft=auto)` (band w wide), `bevel(d, w)` (0 at edge → 1 at depth w), `glow(d, r)` (1 inside → 0 at r out); auto soft = 1 px if p, d scaled by constants.

Text: `text(s, at=vec(0.5,0.5), size=0.2, rot=0, align=0, aspect=1, weight=0.12, p=uv)` → mask. `s`: string, string param or int; `at` centre (may vary per pixel); `size` cap height; `rot` deg CCW; `align` -1 left, 1 right; `aspect` face (or cell) width/height; `weight` stroke/size. `fit=vec(w,h)`: shrinks text into that box at `at` (no `size`: fills it); `fit_ref="00"`: scale as for that string. Labelled cells: `text(sel(g.i,"ODD","EVEN"), at=g.center, fit=g.cell*0.8)`. Glyphs: ASCII, `° € é è ê à ù ç`.

Per seed (constant): `rand(a,b)`, `pick(a,b,c,…)` (picks one).

## Style
- Colour = tint × multiplicative variations (`c * (0.8 + 0.3*n)`), then `mix` to a 2nd tint by a `smoothstep` mask.
- With `tile`, scale `pos`/`uv` by constants (integers best): seams stay perfect.
- Non-square face: `q = uv*vec(aspect,1)`, `grid(q, …)`, `text(…, p=q)`.

## Example
```
# Oak, 150 mm boards; mat(tile=600, along="long")
size 1024 tile
scale 4
w = wood(pos, rings=30, pores=110, rays=60, irr=0.4, taper=0.12)
l = smoothstep(0.35, 0.95, w.ring)
base = mix(#b3875a, #805730, 0.75*l) * (0.9 + 0.12*hash(floor(w.t)) + 0.1*w.board) * (1 - 0.35*w.pore)
rough = 0.5 + 0.2*w.pore - 0.12*l
height = 0.5 - 0.25*w.pore
```

## In Sculta
`mat(name, color=(r,g,b) | [..], tex="f.ftex" | inline source, seed=1, variants=1, tile=0.5, size=px, order="angle", layout="main", edge="#hex", along="long", <param>=value | [one per instance])`, baked into the GLB by `tex` builds; UVs automatic (metric, upright, never mirrored). `mat(...)` alone declares a material for later `mat("name")`.
- `detail="d.ftex", detail_tile=0.1`: tiling .ftex whose `height` alone makes the normal map, every `detail_tile` units (fine grain).
- `along="x"|"y"|"z"|"long"`: the image x follows that axis on side faces (wood grain; `long` = each part's longest side).
- Resolution: header `size` is a minimum, raised (≤ 2048 px per variant) until the smallest visible text is 16 px and the largest face showing it gets 1 px/mm; `mat(size=)` forces it. The bake warns on text < 12 px and on > 2 MB of images per material. Maps: JPEG, identical ones stored once.
- `tile` .ftex: repeats every `tile` script units (`layout`, `edge` ignored). With `variants=N` or per-instance lists, each instance (copy by `add(at=[…])`, array, radial; else each separate solid) has its own variant.
- No `tile` (labels, decals): the image covers each instance's main face (largest; a top wins within 10%) and faces like it (parallel, aspect ×1.5); tops: u → +X, v → +Y; round faces (cyl, cone, sphere, torus): u CCW seen from above from a seam at -X, front (-Y) at u=0.25, image top up; `cyl(axis=x)`: seam on top (+Z), u=0.25 front, 0.5 bottom, image top → +X; `axis=y`: seam -X, u=0.25 top, image top → +Y. Other faces: plain `edge="#hex"` (default: image border mean). `layout="all"` (every face), `"top"`, `"bottom"`, `"sides"` (comma list). A .ftex reading `face` draws every face (default `all`).
- Per-instance list: instance k (copy order; else `order`: default x, depth, height; `"x"`, `"-y"`, `"xy"` (last axis major), `"angle"` CCW from +X seen from above) takes element k % len.

## Errors
With line and fix: `line 6: unknown function 'fmb' (did you mean 'fbm'?)`. Check: `sculta tex f.ftex --check`; render seeds: `sculta tex f.ftex --seeds 1..4 --out dir`.
