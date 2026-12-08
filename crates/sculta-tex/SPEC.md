# .ftex: procedural textures

One .ftex = ONE material, rendered on CPU: base colour (sRGB), ORM (R=AO 1, G=rough, B=metal), normal map (from `height`, glTF). Each seed = a variant.

## Syntax
- One statement per line (or `;`); `# comment`.
- Headers: `size 1024 tile` (resolution; `tile`: seamless), `aa 2` (2x2 supersampling), `scale 4` (pos runs 0..4), `bump 1` (relief strength).
- Params (constants; override: `mat(..., name=v)`, `--set name=v`): `param wear = 0.5 [0..1]`, `param tint = #c0392b` (colour), `param label = "17"` (string for `text`).
- `name = expression` (reassignable); `def f(a, b=1) = expression` (any types; may return a string for `text`; no recursion).
- Operators: `+ - * / ^` (power; negative base: integer exponent), `< > <= >=` (→ 0 or 1), `( )`, unary `-`.
- Types: `float`, `vec2`, `vec3`; a float combines with a vector per component. Swizzles: `.x .y .z`, `.r .g .b`, `.xy`, `.yx`, `.rgb`…
- Colours (vec3): `#rrggbb`, `#rgb`, names `red black white green blue yellow orange gold gray` (+French aliases).
- Inputs: `uv` (vec2 0..1 over the image, y down), `pos` (= uv*scale); constants (default 1, `--set face=0`): `face` (0 side, 1 top, 2 bottom), `aspect` (face width/height, not with `tile`); `color` (rgb) = `mat(color=)`, tints one .ftex.
- Named arguments (`fbm(pos*8, oct=6)`) must be constant (number, param, `rand`, `pick`), except `at`/`p`/`rot`/`fit` of `text`.

## Outputs (variables)
`base` (rgb or grey float, REQUIRED), `rough` (default 0.5), `metal` (0), `height` (0..1, default 0.5, → normal map), optional `alpha` and `emit` (rgb glow: emissive texture × `mat(emissive=)`, default 1).

## Functions
Math: `rgb(r,g,b)`/`rgb(grey)`, `vec(a,b[,c])`, `mix(a,b,t)`, `clamp(x[,lo,hi])`, `smoothstep(e0,e1,x)`, `step(e,x)`, `fract`, `floor`, `abs`, `sin`, `cos`, `sqrt`, `atan2(y,x)`, `min`, `max` (2+ args), `pow`, `mod(a,b)`, `length`, `dot`, `posterize(x, n)` (n flat levels: painted), `lum(rgb)`, `hash(x)` → stable random [0,1) per value (`hash(b.id)`), `sel(i, a0, …, an)` → a_k, k = floor(i) clamped (floats, colours, strings for `text`).

Loops: `sum(i, 0..3, expr)`, `prod`, `min`, `max` — `a..b` excludes b: i = 0, 1, 2, constant (≤ 256): `max(k, 0..3, text(sel(k,"A","B","C"), at=vec(0.2+0.3*k, 0.5)))`.

Noises (0..1, mean 0.5; frequency = coordinate multiplier):
- `noise(p)` value noise; `perlin(p)` gradient noise.
- `fbm(p, oct=5, gain=0.5, lac=2)` fractal clouds; `ridged(…)` same args, thin ridges (veins, cracks).
- `voronoi(p, jitter=1)` → `.f1` (dist. to centre), `.f2`, `.edge` (dist. to cell border), `.id` (0..1 per cell), `.cell` (vec2).
- `warp(p, amount=0.3, oct=3, freq=1)` → p distorted by fbm (vec2), organic.
- `gauss()` per-pixel gaussian noise; `blur(expr, r=0.01)` blurs over the image (r: fraction of width).
- Anisotropic: `fbm(pos*vec(2,300))` = horizontal streaks.

Patterns (p in pattern units):
- `bricks(p, w=2, h=1, mortar=0.06, offset=0.5, jitter=0, bevel=0.06)` → `.mask` (1 brick, 0 joint), `.id` (0..1 per brick), `.edge` (dist. to joint), `.local` (vec2 0..1), `.cell` (column, row). `jitter` shifts vertical joints.
- `tiles(p, w=1, h=1, mortar=0.06, offset=0, …)`: same, aligned slabs.
- `stripes(x, width=0.5, soft=0.05)` → 1 in the band, else 0, period 1.
- `grid(p, nx, ny, at=vec(x0,y0), size=vec(w,h))`: nx×ny cells in ONE rectangle → `.i` `.j` (-1 outside), `.id` (j*nx+i), `.inside`, `.local`, `.center`, `.cell` (cell size), `.line` (dist. to nearest line, frame included).

Shapes → signed distance d (p units, <0 inside, up = -y): `circle(p, r)`, `rect(p, size, r=0)` (centred, r corner), `star(p, r, n=5, inner=0.5)` (point up), `poly(p, v1, v2, v3, …)` (3..64 constant vec2), `seg(p, a, b)`, `bez(p, a, b, c)` (control b; both unsigned); n inner k soft constant. `min`/`max` union/intersection, `smin(a, b, k=0.05)` smooth union; `rot(p, deg)` turns a shape CCW; `radial(p, n)` repeats a shape drawn on the up axis n times. Masks: `fill(d, soft=auto)`, `stroke(d, w, soft=auto)` (band w wide), `bevel(d, w)` (0 at edge → 1 at depth w), `glow(d, r)` (1 inside → 0 at r out); auto soft: 1 px if p, d scaled by constants, else set it (half-width in d).
```
d = smin(circle(uv - vec(0.38,0.6), 0.16), circle(uv - vec(0.64,0.62), 0.15), 0.04)
base = mix(mix(white, black, fill(d - 0.02)), red, fill(d))
height = 0.5 + 0.3*bevel(d, 0.05)
```

Text: `text(s, at=vec(0.5,0.5), size=0.2, rot=0, align=0, aspect=1, weight=0.12, p=uv)` → mask. `s`: `"string"`, string param or integer; `at`: centre (both may vary per pixel); `size`: cap height; `rot`: degrees CCW; `align`: -1 left, 1 right; `aspect`: real width/height of face (or cell); `weight`: stroke/size. `fit=vec(w,h)`: shrinks text into that box at `at` (no `size`: fills it); `fit_ref="00"`: scale as for that string (7 and 36 same size). Labelled cells: `text(sel(g.i,"ODD","EVEN"), at=g.center, fit=g.cell*0.8)`. Glyphs: ASCII, `° € é è ê à ù ç`.

Per seed (constant): `rand(a,b)`, `pick(a,b,c,…)` (picks one).

## Style
- Colour = tint × multiplicative variations (`c * (0.8 + 0.3*n)`), then `mix` to a 2nd tint by a `smoothstep` mask.
- With `tile`, multiply `pos`/`uv` by constants (integers best); frequencies adjust, seams stay perfect.
- `height`: large shapes (brick mask) + fine low-amplitude detail.
- Under ~15 lines: `def`, `grid`, loops, not repeated lines. Non-square face: `q = uv*vec(aspect,1)`, `grid(q, …)`, `text(…, p=q)`.

## Example
```
# Sandstone blocks
size 1024 tile
aa 2
scale 3
c = rgb(rand(0.74,0.9), rand(0.6,0.73), rand(0.4,0.53))
b = bricks(warp(pos*rand(0.7,1.4), amount=0.04, freq=3), w=rand(1.3,2.6), h=rand(0.55,0.9), mortar=0.04, jitter=rand(0.3,1), bevel=0.01)
e = fbm(pos*4, oct=6)
l = fbm(pos*vec(1,12) + b.id*9, oct=5)
g = fbm(pos*70, oct=2)
m = smoothstep(0.02, rand(0.06,0.14), b.edge - 0.1*e + 0.04)
base = mix(c*(0.86 + 0.08*g), c*(0.98 + 0.3*(b.id-0.5) + 0.16*(l-0.5) + 0.25*(e-0.5) + 0.12*(g-0.5)), m)
rough = 0.86 + 0.08*(1-m) - 0.06*g
height = 0.5*m + 0.25*e*m + 0.06*l*m + 0.1*g
```

## In Sculta
`mat(name, color=(r,g,b) | [..], tex="f.ftex" | inline source, seed=1, variants=1, tile=0.5, size=px, order="angle", layout="main", edge="#hex", <param>=value | [one per instance])`, baked into the GLB by `tex` builds; UVs automatic (metric, upright, never mirrored).
- Resolution: header `size` is a minimum, raised (≤ 2048 px per variant) until the smallest text is 16 px and the largest face showing it gets 1 px/mm; `mat(size=)` forces it. The bake prints `text N px` per material; `WARN tex: text in 'm' is 6 px tall (min 12)`: raise `size=` or text size. Masked text (`text(...)*step(face, 0.5)`, unused side of `mix`, unused variable) doesn't count.
- `tile` .ftex: repeats every `tile` script units (`layout`, `edge` ignored). With `variants=N` or per-instance lists, each instance (copy by `add(at=[…])`, array, radial; else each separate solid) has its own variant.
- No `tile` (labels, decals): the image covers each instance's main face (largest; a top wins within 10%) and faces like it (parallel, aspect within ×1.5: a slab's bottom); tops: u → +X, v → +Y; round faces (cyl, cone, sphere, torus): u CCW seen from above from a seam at -X, front (-Y) at u=0.25, image top up; `cyl(axis=x)`: seam on top (+Z), u=0.25 front, 0.5 bottom, image top → +X; `axis=y`: seam -X, u=0.25 top, image top → +Y. Other faces (slab sides, chip rim, can caps): plain `edge="#hex"` (default: image border average). `layout="all"` (every face), `"top"`, `"bottom"`, `"sides"` (comma list). A .ftex reading `face` draws every face (default `all`).
- Per-instance list: instance k (copy order; else `order`: default x then depth then height, `"x"`, `"-y"`, `"xy"` (last axis = major key), `"angle"` = CCW from +X seen from above) takes element k % len.

## Errors
With line and fix: `line 6: unknown function 'fmb' (did you mean 'fbm'?)`. Check: `sculta tex f.ftex --check`; render seeds: `sculta tex f.ftex --seeds 1..4 --out dir`.
