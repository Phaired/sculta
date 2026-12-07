# .ftex — procedural textures in a few lines

One .ftex describes ONE material, rendered on CPU to base colour (sRGB), ORM (R=AO 1, G=rough, B=metal) and a normal map (derived from `height`, glTF convention). Each seed gives a variant.

## Syntax
- One statement per line (or separated by `;`). `# comment` to end of line.
- Headers (optional): `size 1024 tile` (resolution; `tile` = seamless edges), `aa 2` (2x2 supersampling), `scale 4` (pos runs 0..4), `bump 1` (relief strength).
- Params (constants, overridable from `mat(..., name=v)` or `--set name=v`): `param wear = 0.5 [0..1]`, `param tint = #c0392b` (colour), `param label = "17"` (string for `text`).
- Assignment: `name = expression`. A name can be reassigned.
- Function: `def f(a, b=1) = expression` (arguments of any type, strings included; no recursion).
- Operators: `+ - * / ^` (power), comparisons `< > <= >=` (→ 0 or 1), parentheses, unary minus.
- Types: `float`, `vec2`, `vec3`. A float combines with a vector per component. Swizzles: `.x .y .z`, `.r .g .b`, `.xy`, `.yx`, `.rgb`…
- Colours (vec3 like `rgb()`): `#rrggbb`, `#rgb`, names `red black white green blue yellow orange gold gray` (French aliases accepted).
- Inputs: `uv` (vec2, 0..1 over the image, y down), `pos` (= uv*scale); constants (default 1, `--set face=0`): `face` (0 side, 1 top, 2 bottom), `aspect` (face width/height, not with `tile`); `color` (rgb) = `mat(color=)`, tints one .ftex.
- Optional named arguments: `fbm(pos*8, oct=6)`. They must be constant (number, param, `rand`, `pick`), except `at`/`p`/`rot`/`fit` of `text`.

## Outputs (variables to assign)
`base` (rgb or grey float, REQUIRED), `rough` (default 0.5), `metal` (default 0), `height` (0..1, default 0.5, becomes the normal map), `alpha` (optional).

## Functions
Math: `rgb(r,g,b)` or `rgb(grey)`, `vec(a,b[,c])`, `mix(a,b,t)`, `clamp(x[,lo,hi])`, `smoothstep(e0,e1,x)`, `step(e,x)`, `fract`, `floor`, `abs`, `sin`, `cos`, `sqrt`, `atan2(y,x)`, `min`, `max` (2+ arguments), `pow`, `mod(a,b)`, `length`, `dot`, `posterize(x, n)` (n flat levels, painted look), `lum(rgb)`, `hash(x)` → stable random in [0,1) for a value (e.g. `hash(b.id)`), `sel(i, a0, …, an)` → a_k, k = floor(i) clamped (floats, colours, or strings for `text`).

Loops: `sum(i, 0..3, expr)`, `prod`, `min`, `max` — i = 0, 1, 2, constant (≤ 256 iterations): `max(k, 0..3, text(sel(k,"A","B","C"), at=vec(0.2+0.3*k, 0.5)))`.

Noises (output 0..1, centred on 0.5; frequency = the coordinate multiplier):
- `noise(p)` value noise; `perlin(p)` gradient noise.
- `fbm(p, oct=5, gain=0.5, lac=2)` fractal clouds; `ridged(p, oct=5, gain=0.5, lac=2)` thin ridges (veins, cracks).
- `voronoi(p, jitter=1)` → fields `.f1` (distance to centre), `.f2`, `.edge` (distance to cell border, 0 on it), `.id` (0..1 per cell), `.cell` (vec2).
- `warp(p, amount=0.3, oct=3, freq=1)` → p distorted by fbm (vec2). Organic look.
- `gauss()` per-pixel gaussian white noise; `blur(expr, r=0.01)` blurs an expression over the image (r = fraction of the width).
- Anisotropic noise: scale x and y differently, e.g. `fbm(pos*vec(2,300))` = horizontal streaks.

Patterns (p in pattern units):
- `bricks(p, w=2, h=1, mortar=0.06, offset=0.5, jitter=0, bevel=0.06)` → `.mask` (1 brick, 0 joint), `.id` (0..1 per brick), `.edge` (distance to joint), `.local` (vec2 0..1 inside the brick), `.cell` (column, row). `jitter` shifts vertical joints.
- `tiles(p, w=1, h=1, mortar=0.06, offset=0, …)`: same, aligned slabs.
- `stripes(x, width=0.5, soft=0.05)` → 1 inside the band, 0 outside, period 1.
- `grid(p, nx, ny, at=vec(x0,y0), size=vec(w,h))`: nx×ny cells in ONE rectangle → `.i` `.j` (-1 outside), `.id` (j*nx+i), `.inside`, `.local`, `.center`, `.cell` (cell size), `.line` (distance to the nearest line, frame included).

Text: `text(s, at=vec(0.5,0.5), size=0.2, rot=0, align=0, aspect=1, weight=0.12, p=uv)` → mask 0..1. `s`: `"string"`, string param or number (integer, may vary per pixel). `at`: centre (vec2, may vary per pixel); `size`: cap height; `rot`: degrees counter-clockwise; `align`: -1 left, 1 right; `aspect`: real width/height of the face (or cell); `weight`: stroke/size. `fit=vec(w,h)`: shrinks the text to fit that box centred on `at` (without `size`: fills it); `fit_ref="00"`: scale as for that string (7 and 36 same size). Labelled cells: `text(sel(g.i,"ODD","EVEN"), at=g.center, fit=g.cell*0.8)`. Glyphs: ASCII, `° € é è ê à ù ç`.

Per-seed variation (resolved once per seed, hence constant): `rand(a,b)` random number, `pick(a,b,c,…)` picks one argument.

## Style rules
- Colour = tint × multiplicative variations (`c * (0.8 + 0.3*n)`), then `mix` to a second tint by a `smoothstep` mask.
- With `tile`, multiply `pos` or `uv` by constants (integers best); frequencies are adjusted to keep the seam perfect.
- `height`: large shapes (brick mask) + fine low-amplitude detail.
- Stay under ~15 lines: `def`, `grid`, loops rather than repeated lines. Non-square face: `q = uv*vec(aspect,1)`, `grid(q, …)`, `text(…, p=q)`.

## Example
```
# Pyramid sandstone: big irregular blocks, strata, worn edges, sand in the joints
size 1024 tile
aa 2
scale 3
c = rgb(rand(0.74,0.9), rand(0.6,0.73), rand(0.4,0.53))        # sandstone tint, per seed
b = bricks(warp(pos*rand(0.7,1.4), amount=0.04, freq=3), w=rand(1.3,2.6), h=rand(0.55,0.9), mortar=0.04, jitter=rand(0.3,1), bevel=0.01)
e = fbm(pos*4, oct=6)                                          # erosion
l = fbm(pos*vec(1,12) + b.id*9, oct=5)                         # horizontal strata
g = fbm(pos*70, oct=2)                                         # sand grain
m = smoothstep(0.02, rand(0.06,0.14), b.edge - 0.1*e + 0.04)   # rounded, eaten edges
base = mix(c*(0.86 + 0.08*g), c*(0.98 + 0.3*(b.id-0.5) + 0.16*(l-0.5) + 0.25*(e-0.5) + 0.12*(g-0.5)), m)
rough = 0.86 + 0.08*(1-m) - 0.06*g
height = 0.5*m + 0.25*e*m + 0.06*l*m + 0.1*g
```

## In a Sculta script
`mat(name, color=(r,g,b) | [..], tex="f.ftex" | inline source, seed=1, variants=1, tile=0.5, size=px, order="angle", layout="main", edge="#hex", <param>=value | [one per instance])`, baked into the GLB by builds with feature `tex`; UVs are automatic (metric, upright, never mirrored).
- Resolution: the header `size` is a minimum, raised automatically (up to 2048 px per variant) until the smallest text is 16 px tall and the largest face showing it gets 1 px/mm; `mat(size=)` forces it. The bake prints `text N px` per material and `WARN tex: text in 'm' is 6 px tall (min 12)` when text stays illegible: raise `size=` or the text size. Masked text (`text(...)*step(face, 0.5)`, unused side of `mix`, unused variable) does not count.
- `tile` .ftex: repeats every `tile` script units. With `variants=N` or per-instance lists, each instance (copy made by `add(at=[…])`, array, radial; else each separate solid) gets its own variant.
- .ftex without `tile` (labels, decals, layouts): the whole image fills the main face of each instance (the largest; a top wins within 10 %) and the faces shaped like it (parallel, aspect within ×1.5: a slab's bottom); top faces: u → +X, v → +Y; round faces (cyl, cone, sphere, torus): u turns CCW seen from above from the seam at -X, front (-Y) at u=0.25; image top up. Other faces (a slab's thin sides, a chip's rim, a can's caps) are plain: `edge="#hex"`, default the average of the image border. `layout="all"` puts the image on every face, `"top"`, `"bottom"`, `"sides"` (comma list) on those kinds. A .ftex reading `face` draws every face itself (default `all`). Ignored with `tile`.
- Per-instance list: instance k (order of the copies; else `order`: default x then depth then height, `"x"`, `"-y"`, `"xy"` (last axis = major key), `"angle"` = counter-clockwise from +X seen from above) takes element k % len.

## Errors
Errors give the line and a fix: `line 6: unknown function 'fmb' (did you mean 'fbm'?)`. Check without rendering: `sculta tex f.ftex --check`; render seeds: `sculta tex f.ftex --seeds 1..4 --out dir`.
