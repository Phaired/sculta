# .ftex: procedural textures
One .ftex = one material: base (sRGB), ORM (R=AO, G=rough, B=metal), normal map from `height` (glTF). Each seed = a variant.

## Syntax
- One statement per line or `;`, `# comment`. Headers: `size 1024 tile` (px; `tile` = seamless), `aa 2` (2×2 samples), `scale 4` (pos 0..4), `bump 1` (relief).
- `param wear = 0.5 [0..1]`, `param tint = #c0392b`, `param label = "17"`: set by `mat(..., name=v)` / `--set name=v`.
- `name = expr` (reassignable); `def f(a, b=1) = expr` (any type, no recursion).
- Ops `+ - * / ^`, `< > <= >=` (→ 0/1), unary `-`. Types float, vec2, vec3 (float applies per component); swizzles `.x .y .z .r .g .b .xy .yx .rgb`…
- Colours `#rrggbb`, `#rgb`, `red black white green blue yellow orange gold gray`.
- Inputs: `uv` (0..1, y down), `pos` = uv*scale; `face` (0 side, 1 top, 2 bottom), `aspect` (face w/h, not with `tile`), `color` = `mat(color=)`.
- Named args are constants (number, param, `rand`, `pick`), except `text`'s `at` `p` `rot` `fit`.

## Outputs
`base` (rgb or grey, required), `rough` (0.5), `metal` (0), `height` (0..1, 0.5), `alpha`, `emit` (rgb glow).

## Functions
`rgb(r,g,b)`/`rgb(grey)`, `vec(a,b[,c])`, `mix(a,b,t)`, `clamp`, `smoothstep(e0,e1,x)`, `step(e,x)`, `fract floor round abs sign sin cos sqrt pow mod length dot atan2(y,x)`, `min`/`max` (2+), `posterize(x,n)`, `lum(rgb)`, `hash(x)` (0..1 per value), `sel(i, a0, …)` → a_floor(i). Loops `sum|prod|min|max(i, 0..3, expr)` (≤ 256). Per seed: `rand(a,b)`, `pick(a,b,…)`.

Noise (0..1, mean 0.5, frequency = coordinate multiplier): `noise(p)`, `perlin(p)`, `fbm(p, oct=5, gain=0.5, lac=2)`, `ridged(…)` (veins), `warp(p, amount=0.3, oct=3, freq=1)` → distorted vec2, `gauss()` per pixel, `blur(e, r=0.01)`, `grad(x)` → vec2.

Patterns → fields (`.name`):
- `voronoi(p, jitter=1)` → `.f1` `.f2` (to centres), `.edge` (to border), `.id` (0..1), `.cell` (centre).
- `bricks(p, w=2, h=1, mortar=0.06, offset=0.5, jitter=0, bevel=0.06)` → `.mask`, `.id`, `.edge` (to joint), `.local` (0..1), `.cell` (col, row).
- `tiles(p, w=1, h=1, mortar=0.06, offset=0, …)`: same, aligned.
- `grid(p, nx, ny, at=vec(x0,y0), size=vec(w,h))` → `.i` `.j` (-1 outside), `.id`, `.inside`, `.local`, `.center`, `.cell` (size), `.line`.
- `cells(p)`: unit cells → `.id` (0..1), `.local`, `.cell` (index), `.edge`.
- `stripes(x, width=0.5, soft=0.05)`: band of period 1.
- `irregular(x, amount=0.5)`: x unevenly spaced (rings, strata).
- `scatter(p, density=0.3, size=0.3)`: sparse spots → `.mask`, `.d` (/radius), `.id`, `.center`.
- `wood(p, rings=12, cut=0, depth=0.6, taper=0.3, irr=0.5, pores=0, rays=0, knots=0, early=0.25, diffuse=0)`: x = grain, a board per y unit; `cut` 0 flat, 1 quarter, 2 end → `.t` (years), `.ring` (0 early → 1 late), `.pore`, `.ray`, `.board`, `.edge`, `.knot`.
- `weave(p, pat=0, a=2, b=1, w=0.9, irr=0.3)`: a yarn per unit; `pat` 0 plain, 1 twill a/b, 2 satin → `.h`, `.warp`, `.id`, `.fiber`, `.gap`.

Shapes → signed distance (< 0 inside, up = -y): `circle(p, r)`, `rect(p, size, r=0)`, `ellipse(p, size)`, `star(p, r, n=5, inner=0.5)`, `poly(p, v1, …)`, `seg(p, a, b)`, `bez(p, a, b, c)`, `textd(…)`; `smin(a, b, k=0.05)`, `rot(p, deg)`, `radial(p, n)`. Masks: `fill(d)`, `stroke(d, w)`, `bevel(d, w)`, `glow(d, r)`.
`text(s, at=vec(0.5,0.5), size=0.2, rot=0, align=0, p=uv)` → mask (`fit=vec(w,h)` fits a box).

## Style
Colour = tint × variations (`c * (0.8 + 0.3*n)`), `mix` to a 2nd tint by a `smoothstep` mask. With `tile`, scale pos/uv by constants (rounded to whole periods). Cracks `v.f2 - v.f1`; cavity `h - blur(h)` → dirt. `wood`/`weave` from primitives: examples/textures/recipes.

## Example
```
size 1024 tile
w = wood(pos*4, rings=30, pores=110, rays=60)
base = mix(#b3875a, #805730, 0.75*smoothstep(0.35, 0.95, w.ring)) * (1 - 0.35*w.pore)
```
More (text, shapes, placement on parts): topic `tex-more` (`sculta tex --spec more`). Check: `sculta tex f.ftex --check`.
