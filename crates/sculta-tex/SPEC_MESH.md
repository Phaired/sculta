# .ftex on the mesh

## Mesh inputs
Reading one paints the part's own surface (one atlas), not a tile:
- `wpos` world position (Z up, m), `n` normal (vec3); `fid`, `iid`: random 0..1 per facet / instance; `fpos` facet centre.
- `edge`: m to the facet's nearest sharp edge (> 10°); `curv`: its bend (1 = 90° convex, -1 concave).
Not with `tile`, `blur`, `grad`, `dist`, `shadow`. `uv` still runs over each region in metres / `tile`.

Low poly (`| flat()` part: `n` constant per facet): `filter nearest`, `base = mix(#6b4a2b, #6fae3c, smoothstep(0.2, 0.9, n.z))*(0.85 + 0.3*fid)`. Worn edges: `mix(paint, steel, (1 - smoothstep(0.002, 0.006, edge))*(curv > 0.3))`.
Solid noise: `noise perlin fbm ridged` take a vec3 (`fbm(wpos*6)`), no seams. Triplanar: weights `pow(abs(n), vec(4,4,4))` (sum 1) on `f(wpos.yz)`, `f(wpos.xz)`, `f(wpos.xy)`.
In a `tile` (no normal) light relief by its slope, per uv unit: `l = clamp(0.6 + 0.04*dot(grad(h), vec(1,1)))` (h 0..1 over ~0.05 uv; distance: `-1,-1`), facets from `h = panels(p).edge` or `voronoi(p).f1`, matcap: `ramp(posterize(l, 3), …)`.

## Stylised patterns
- `ramp(t, c0, c1, …)`: colour stops evenly over t 0..1; toon: `ramp(posterize(t, 4), …)`.
- `hex(p, gap=0, bevel=0.05)`: hexagons one unit across → `.mask .id .edge .local .cell .center`.
- `scatter(…)`: stamp `fill(ellipse(s.local, vec(0.9, 0.35)))`; `n` per cell, `size` ≤ 2 (overlaps stay whole), `cluster` 0..1 patches, `aspect` < 1 long spots.
- `strands(p, len=3, width=0.12, angle=90, flow=0.35, freq=2, taper=0.8, n=2, field=0)`: fibres `len` long along `angle` (deg), bent by a flow noise (`flow` 0..1, `freq` per image; same `field`, same flow), `taper` to the tip → `.h`, `.t` (root 0 → tip 1), `.id .mask`, `.root` (p units), `.dir` (flow).
- `panels(p, depth=4, min=0.12, gap=0.02, bevel=0.02)`: cells halved up to `depth` times, ≥ `min` (plating) → `.mask .id .edge .local .center .size` (p units) `.level`.
- `rosettes(p, n=5, size=0.3, open=0.4, dots=0)`: leopard `.ring`, `.inner`; jaguar `.spot`; cheetah `.inner`; giraffe `.patch`; `.id`, `.center`.
- `herringbone(p, n=4, mortar=0.04, bevel=0.04)`: planks n × 1 → `.mask .id .edge .local .center .dir`. `chevron(p, …)`: same, in a V.
- `dist(mask)`: signed distance (uv) to `mask > 0.5`; `outline(mask, w=0.004)`.
- `shadow(h, dir=vec(1,1), len=0.1, soft=0.02)`: 0..1 shadow along `dir`, height 1 → `len` uv; cracks: `c*(1 - 0.6*shadow(h))`.
- `dither(t, levels=2, cell=1)`: Bayer 8×8, `cell` px (pixel art).

## Look headers
`filter nearest` (crisp texels), `lossless` (base PNG), `unlit` (no lighting).
`shells 24 0.02 0.4`: fur, 24 alpha-tested layers 0.02 m out, droop 0.4; `alpha` = hair height (`s.mask*(1 - 0.5*s.t)`), `comb = 0.8*s.dir` leans.

## Layers
glTF extensions (constant → factor, else map): `coat` (0..1), `coat_rough`, `specular`, `ior` (1.5), `sheen` (rgb cloth), `sheen_rough`, `aniso` (0..1), `aniso_rot` (deg), `transmission` (glass), `subsurface` (rgb: skin, wax, leaves; elsewhere add a warm `sheen`), `emit` > 1 glows.
Chrome `rough=0.03 metal=1`, brushed steel `+ aniso=0.6`, varnish `coat=1 coat_rough=0.05`, velvet `rough=0.9 sheen=#888`.

## Export
Base JPEG, ORM and normals PNG. Env: `SCULTA_TEX_MAX=1024|4096` (2048), `SCULTA_TEX_MERGE=1` (one mesh per material).
