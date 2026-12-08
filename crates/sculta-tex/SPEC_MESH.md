# .ftex on the mesh: inputs, low poly, stylised patterns, look, layers

## Mesh inputs
Reading one paints the part's own surface (one atlas, uniform px/m), not a tile:
- `wpos` world position (Z up, m), `n` normal (vec3); `fid`, `iid`: random 0..1 per facet / instance; `fpos` facet centre.
- `edge`: m to the facet's nearest sharp edge (> 10°); `curv`: its bend (1 = 90° convex, -1 concave).
Not with `tile`, `blur`, `grad`, `dist`. `uv` still runs over each region in metres / `tile`.

Low poly (`| flat()` part: `n` constant per facet): `filter nearest`, `base = mix(#6b4a2b, #6fae3c, smoothstep(0.2, 0.9, n.z))*(0.85 + 0.3*fid)`; borders on facet edges: `step(0.5, fpos.z)`. Worn edges: `mix(paint, steel, (1 - smoothstep(0.002, 0.006, edge))*(curv > 0.3))`. Strata: `stripes(wpos.z*8)`. Snow: `smoothstep(0.6, 0.8, n.z + 0.2*noise(wpos.xy*3))`.
Solid noise: `noise perlin fbm ridged` take a vec3 (`fbm(wpos*6)`), no seams. Triplanar: `w = pow(abs(n), vec(4,4,4))`, `w = w/(w.x+w.y+w.z)`, `f(wpos.yz)*w.x + f(wpos.xz)*w.y + f(wpos.xy)*w.z`.
In a `tile` (no normal) light relief by its slope: `l = clamp(0.6 + 4*dot(grad(h), vec(1,1)))` (a height; `-1,-1` for a distance), facets from `h = panels(p).edge` or `voronoi(p).f1`, matcap: `ramp(posterize(l, 3), …)`.

## Stylised patterns
- `ramp(t, c0, c1, …)`: colour stops evenly over t 0..1; toon: `ramp(posterize(t, 4), …)`.
- `hex(p, gap=0, bevel=0.05)`: hexagons one unit across → `.mask`, `.id`, `.edge`, `.local`, `.cell`, `.center`; with `tile` the count shifts (≤ 25 %) to stay regular.
- `scatter(…)`: `.local` in radii turned by up to `spin` turns, stamp there `fill(ellipse(s.local, vec(0.9, 0.35)))`; `n` per cell, `size` ≤ 2 (overlaps stay whole), `cluster` 0..1 patches, `aspect` < 1 long spots.
- `strands(p, len=3, width=0.12, angle=90, flow=0.35, freq=2, taper=0.8, n=2, field=0)`: fur, grass, fibres `len` units long along `angle` (deg), bent by a flow noise (`flow` 0..1, `freq` waves per image) that calls with the same `field` share, thinner to the tip (`taper`) → `.h`, `.t` (root 0 → tip 1), `.id`, `.mask`, `.root` (p units).
- `panels(p, depth=4, min=0.12, gap=0.02, bevel=0.02)`: unit cells cut in two up to `depth` times, never below `min` (hull plating) → `.mask`, `.id`, `.edge`, `.local`, `.center`, `.size` (p units), `.level`.
- `herringbone(p, n=4, mortar=0.04, bevel=0.04)`: planks n × 1 → `.mask`, `.id`, `.edge`, `.local`, `.center`, `.dir`. `chevron(p, …)`: same, in a V.
- `dist(mask)`: signed distance (uv) to `mask > 0.5`; `outline(mask, w=0.004)`.
- `dither(t, levels=2, cell=1)`: Bayer 8×8, `cell` px; pixel art + `filter nearest`.

## Look headers
`filter nearest` (crisp texels), `lossless` (base PNG), `unlit` (no lighting).

## Layers
glTF extensions (constant → factor, else map): `coat` (0..1), `coat_rough` (0.03), `specular` (1), `ior` (1.5), `sheen` (rgb cloth), `sheen_rough` (0.5), `aniso` (0..1), `aniso_rot` (deg), `transmission` (glass), `subsurface` (rgb through skin, wax, leaves; viewers without it: add a warm `sheen`), `emit` > 1 glows.
Chrome `rough=0.03 metal=1`, brushed steel `rough=0.3 metal=1 aniso=0.6`, varnish `coat=1 coat_rough=0.05`, wood `rough=0.7`, plastic `rough=0.15`, velvet `rough=0.9 sheen=#888`.

## Export
Base JPEG, ORM and normals PNG. Env: `SCULTA_TEX_MAX=1024|4096` (2048), `SCULTA_TEX_NORMAL_PNG_KB` (1024), `SCULTA_TEX_MERGE=1` (one mesh per material).
