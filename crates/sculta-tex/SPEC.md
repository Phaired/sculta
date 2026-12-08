# .ftex: procedural textures
One .ftex = one material: base (sRGB), ORM (R=AO, G=rough, B=metal), normal map from `height` (glTF). Each seed = a variant.

## Syntax
- One statement per line or `;`, `# comment`. Headers: `size 1024 tile` (px; `tile` = seamless), `aa 2` (2×2 samples), `scale 4` (pos 0..4), `bump 1` (relief).
- `param wear = 0.5 [0..1]`, `param tint = #c0392b`, `param label = "17"`: constants set by `mat(..., name=v)` / `--set name=v`.
- `name = expr` (reassignable); `def f(a, b=1) = expr` (any type, no recursion).
- Ops `+ - * / ^` (power; negative base: integer exponent), `< > <= >=` (→ 0/1), unary `-`. Types float, vec2, vec3 (float applies per component); swizzles `.x .y .z .r .g .b .xy .yx .rgb`…
- Colours `#rrggbb`, `#rgb`, `red black white green blue yellow orange gold gray` (+French).
- Inputs: `uv` (0..1, y down), `pos` = uv*scale; `face` (0 side, 1 top, 2 bottom), `aspect` (face w/h, not with `tile`), `color` = `mat(color=)`; default 1, `--set face=0`.
- Named args are constants (number, param, `rand`, `pick`), except `text`'s `at` `p` `rot` `fit`.

## Outputs
`base` (rgb or grey, required), `rough` (0.5), `metal` (0), `height` (0..1, 0.5), `alpha`, `emit` (rgb glow × `mat(emissive=)`).

## Functions
`rgb(r,g,b)`/`rgb(grey)`, `vec(a,b[,c])`, `mix(a,b,t)`, `clamp(x[,lo,hi])`, `smoothstep(e0,e1,x)`, `step(e,x)`, `fract floor abs sign sin cos sqrt`, `atan2(y,x)`, `min`/`max` (2+), `pow`, `mod(a,b)`, `length`, `dot`, `posterize(x,n)`, `lum(rgb)`, `hash(x)` (random 0..1 per value), `sel(i, a0, …)` → a_floor(i) (clamped, any type). Loops `sum|prod|min|max(i, 0..3, expr)` (≤ 256): `min(k, 0..3, circle(p - vec(k, 0), 0.3))`. Per seed: `rand(a,b)`, `pick(a,b,…)`.

Noise (0..1, mean 0.5, frequency = coordinate multiplier): `noise(p)`, `perlin(p)`, `fbm(p, oct=5, gain=0.5, lac=2)` (clouds), `ridged(…)` (veins), `warp(p, amount=0.3, oct=3, freq=1)` → distorted vec2, `gauss()` per pixel, `blur(e, r=0.01)` (r × width), `grad(x)` → vec2 (`dot(grad(d), vec(-1,-1))` lights a bevel).

Patterns → fields (`.name`):
- `voronoi(p, jitter=1)` → `.f1` `.f2` (to centres), `.edge` (to border), `.id` (0..1), `.cell` (centre).
- `bricks(p, w=2, h=1, mortar=0.06, offset=0.5, jitter=0, bevel=0.06)` → `.mask` (1 brick), `.id`, `.edge` (to joint), `.local` (0..1), `.cell` (col, row); `jitter` shifts vertical joints.
- `tiles(p, w=1, h=1, mortar=0.06, offset=0, …)`: same, aligned.
- `grid(p, nx, ny, at=vec(x0,y0), size=vec(w,h))`: one rectangle → `.i` `.j` (-1 outside), `.id` (j*nx+i), `.inside`, `.local`, `.center`, `.cell` (size), `.line` (to lines, frame included).
- `cells(p)`: unit cells → `.id` (0..1), `.local`, `.cell` (index), `.edge`.
- `stripes(x, width=0.5, soft=0.05)`: band of period 1.
- `irregular(x, amount=0.5)`: x unevenly spaced (rings `fract(irregular(length(p)*9))`, strata).
- `scatter(p, density=0.3, size=0.3)`: sparse spots → `.mask`, `.d` (/radius), `.id`, `.center`.
- `wood(p, rings=12, cut=0, depth=0.6, taper=0.3, irr=0.5, pores=0, rays=0, knots=0, early=0.25, diffuse=0)`: p in board widths, x = grain, a board per y unit; `cut` 0 flat, 1 quarter, 2 end; counts per board; `diffuse=1` even pores → `.t` (years), `.ring` (0 early → 1 late), `.pore`, `.ray`, `.board`, `.edge`, `.knot`.
- `weave(p, pat=0, a=2, b=1, w=0.9, irr=0.3)`: a yarn per unit, warp along y; `pat` 0 plain, 1 twill a/b, 2 satin (a ends, step b) → `.h`, `.warp` (1 on top), `.id`, `.fiber`, `.gap`.
- Recipes: leather, cracks `v.f2 - v.f1` (v = `voronoi(warp(p))`); cavity `h - blur(h)` → dirt.

Shapes → signed distance (p units, < 0 inside, up = -y): `circle(p, r)`, `rect(p, size, r=0)`, `ellipse(p, size)` (centred, full size), `star(p, r, n=5, inner=0.5)` (point up), `poly(p, v1, …)` (3..64 const vec2), `seg(p, a, b)`, `bez(p, a, b, c)` (control b, unsigned), `textd(…)` (text args, to ink); n inner k soft constant. `min`/`max` union/inter., `smin(a, b, k=0.05)`, `rot(p, deg)` (CCW), `radial(p, n)` (repeats a shape drawn up n×). Masks: `fill(d, soft=auto)`, `stroke(d, w)` (band w wide), `bevel(d, w)` (0 edge → 1 at w), `glow(d, r)` (1 inside → 0 at r); auto = 1 px when p, d scale by constants.

`text(s, at=vec(0.5,0.5), size=0.2, rot=0, align=0, aspect=1, weight=0.12, p=uv)` → mask; `s` string, param or int; `at` centre (may vary per pixel); `size` cap height; `rot` deg CCW; `align` -1/1; `aspect` face (or cell) w/h; `weight` stroke/size; `fit=vec(w,h)` shrinks into the box (fills it without `size`); `fit_ref="00"` scales as that string. `text(sel(g.i,"A","B"), at=g.center, fit=g.cell*0.8)`. Glyphs ASCII, `° € é è ê à ù ç`.

## Style
Colour = tint × variations (`c * (0.8 + 0.3*n)`), `mix` to a 2nd tint by a `smoothstep` mask. With `tile`, scale pos/uv by constants. Non-square face: `q = uv*vec(aspect,1)`, `grid(q, …)`, `text(…, p=q)`.

## Example
```
# Oak boards; mat(tile=600, along="long")
size 1024 tile
w = wood(pos*4, rings=30, pores=110, rays=60)
l = smoothstep(0.35, 0.95, w.ring)
base = mix(#b3875a, #805730, 0.75*l) * (0.9 + 0.12*hash(floor(w.t))) * (1 - 0.35*w.pore)
```

## In Sculta
`mat(name, color=(r,g,b) | [..], tex="f.ftex" | source, seed=1, variants=1, tile=0.5, size=px, order="angle", layout="main", edge="#hex", along="long", <param>=v | [per instance])`, baked by `tex` builds; UVs metric, upright, never mirrored. `mat(...)` alone declares, `mat("name")` reuses.
- `detail="d.ftex", detail_tile=0.1`: tiling .ftex whose `height` alone is the normal map, every `detail_tile` units. `along="x|y|z|long"`: image x along that axis on sides (`long`: longest side). `shift=1`: random tile offset per instance.
- `size` header is a minimum, raised until visible text ≥ 16 px and its largest face 1 px/mm; `mat(size=)` forces. Warns: text < 12 px, > 2 MB per material. JPEG, deduplicated.
- `tile`: repeats every `tile` units (`layout`, `edge` ignored). `variants=N` or lists: a variant per instance (`add(at=[…])` copy, array, radial; else separate solid).
- No `tile` (labels): image on each instance's main face (largest, a top wins within 10%) and faces like it (parallel, aspect ×1.5); tops u → +X, v → +Y; round faces: u CCW from above from a seam at -X, front (-Y) at 0.25, top up; `cyl(axis=x)`: seam +Z, 0.25 front, 0.5 bottom, top → +X; `axis=y`: seam -X, 0.25 top, top → +Y. Other faces: `edge="#hex"` (default image border mean). `layout="all|top|bottom|sides"` (comma list); reading `face` → `all`.
- Lists: instance k (copy order, else `order`: default x, depth, height; `"x"`, `"-y"`, `"xy"` last axis major, `"angle"` CCW from +X) takes item k % len.

## Errors
Line + fix (`did you mean 'fbm'?`). `sculta tex f.ftex --check`; `--seeds 1..4 --out dir`.
