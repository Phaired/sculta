# .ftex on the mesh

## Mesh inputs
Reading one paints the part's own surface (one atlas), not a tile:
- `wpos` world position at bake (Z up, m: a moved part shows another patch), `n` normal (vec3); `fid`, `iid`: random 0..1 per facet / instance; `fpos` facet centre.
- `edge`: m to the facet's nearest sharp edge (> 10°); `curv`: its bend (1 = 90° convex, -1 concave). `bend`: smoothed curvature, 1/m (+ convex, any tessellation): worn rounded edges `smoothstep(20, 60, bend)`.
Not with `tile`, `blur`, `grad`, `dist`, `shadow`. `uv` still runs over each region in metres / `tile`.

Low poly: `filter nearest`, `mix(dirt, grass, smoothstep(0.2, 0.9, n.z))*(0.85 + 0.3*fid)`. Worn edges: `mix(paint, steel, (1 - smoothstep(0.002, 0.006, edge))*(curv > 0.3))`.
Solid noise: `noise perlin fbm ridged` take a vec3 (`fbm(wpos*6)`), no seams. Triplanar: weights `pow(abs(n), vec(4,4,4))` on `f(wpos.yz)`, `f(wpos.xz)`, `f(wpos.xy)`.
Matcap: `ramp(posterize(0.6 + 0.04*dot(grad(h), vec(1,1)), 3), …)`.
Ball seams `1 - smoothstep(0.01, 0.02, min(abs(n.x), abs(n.z)))`. Glazed ceramic: `rough = 0.1`, `coat = 1`, glaze edge `smoothstep(0.1, 0.11, wpos.z + 0.005*fbm(wpos*40))`.

## Stylised patterns
- `ramp(t, c0, c1, …)`: even colour stops; toon `ramp(posterize(t, 4), …)`.
- `hex(p, gap=0, bevel=0.05)`: hexagons one unit across → `.mask`, `.id`, `.edge`, `.local`, `.cell`, `.center`.
- `scatter(…)`: stamp `fill(ellipse(s.local, vec(0.9, 0.35)))`; `size` ≤ 2, `cluster` 0..1 patches, `aspect` < 1 long spots.
- `strands(p, len=3, width=0.12, angle=90, flow=0.35, freq=2, taper=0.8, n=2, field=0)`: fibres along `angle` (deg), bent by a flow noise (`freq` per image; same `field`, same flow) → `.h`, `.t` (root 0 → tip 1), `.id`, `.mask`, `.root`, `.dir`.
- `panels(p, depth=4, min=0.12, gap=0.02, bevel=0.02)`: plating, cells halved `depth` times → `.mask`, `.id`, `.edge`, `.local`, `.center`, `.size`, `.level`.
- `rosettes(p, n=5, size=0.3, width=0.55, open=0.4, dots=0, gap=0.08, vary=0.4, warp=0.3, solo=0.1, flecks=0.5)`: leopard `.ring`, `.inner`, `.spot`; jaguar `dots`; giraffe `.patch`; `.id`, `.d`, `.center`. `rosettes(wpos*14)`: on the surface, no repeat.
- `pebble(p, vary=0.6, round=0.2)`: varied grains (leather) → `.h` dome, `.edge`, `.id`, `.size`, `.center`.
- `herringbone(p, n=4, mortar=0.04, bevel=0.04)`: planks n × 1 → `.mask`, `.id`, `.edge`, `.local`, `.center`, `.dir`. `chevron(p, …)`: same, in a V.
- `dist(mask)`: signed distance (uv) to `mask > 0.5`; `outline(mask, w=0.004)`.
- `shadow(h, dir=vec(1,1), len=0.1, soft=0.02)`: cast along `dir`, height 1 → `len` uv.
- `dither(t, levels=2, cell=1)`: Bayer 8×8 (pixel art).

## Look headers
`filter nearest` (crisp texels), `lossless` (base PNG), `unlit` (no lighting).
`shells 24 0.02 0.4`: fur, 24 alpha-tested layers 0.02 m out, droop 0.4; `alpha` = hair height (`s.mask*(1 - 0.5*s.t)`), `comb = 0.8*s.dir`.

## Layers
glTF extensions: `coat` (0..1; header `coat bumpy`: follows relief), `coat_rough`, `specular`, `ior` (1.5), `sheen` (rgb cloth), `sheen_rough`, `aniso` (0..1), `aniso_rot` (deg), `transmission` (glass), `subsurface` (rgb: skin, wax, leaves), `emit` > 1 glows.
Velvet `rough=0.9 sheen=#888`.

## Export
Env: `SCULTA_TEX_MAX=1024|4096` (2048), `SCULTA_TEX_MERGE=1` (one mesh per material).
