# .ftex on the mesh: inputs, low poly, stylised patterns, look, layers

## Mesh inputs
Reading one paints the part's own surface (one atlas, uniform px/m), not a tile:
- `wpos` world position (script frame, Z up, metres), `n` surface normal (vec3).
- `fid`, `iid`: random 0..1 per facet (flat region) / per instance; `fpos` the facet's centre: one value per facet.
- `edge`: metres to the facet's nearest sharp edge (> 10° bend); `curv`: that edge's bend (1 = 90° convex, -1 concave).
Not with `tile`, `blur`, `grad`, `dist`. `uv` still runs over each region in metres / `tile`.

Low poly (on a `| flat()` part `n` is constant per facet: one flat colour each, light from above):
```
size 512
filter nearest
k = smoothstep(0.2, 0.9, n.z)
base = mix(#6b4a2b, #6fae3c, k) * (0.85 + 0.3*fid)
rough = 0.9
```
Per facet: `step(0.5, fpos.z)` (borders on facet edges). Worn edges: `mix(paint, metal_c, (1 - smoothstep(0.002, 0.006, edge))*(curv > 0.3))`. Snow on tops: `mix(rock, white, smoothstep(0.6, 0.8, n.z + 0.2*noise(wpos.xy*3)))`. Strata: `stripes(wpos.z*8)`.
Solid noise: `noise perlin fbm ridged` take a vec3 (`fbm(wpos*6)`): no seams, no UVs needed (not with `tile`). Triplanar for 2D patterns:
```
def slab(q) = bricks(q*5, w=1, h=1).mask
w = pow(abs(n), vec(4, 4, 4)); w = w/(w.x + w.y + w.z)
t = slab(wpos.yz)*w.x + slab(wpos.xz)*w.y + slab(wpos.xy)*w.z
```

## Stylised patterns
- `ramp(t, c0, c1, …)`: colour ramp, stops evenly spaced over t 0..1 (clamped). Toon bands: `ramp(posterize(t, 4), …)`.
- `hex(p, gap=0, bevel=0.05)`: regular hexagons one unit across → `.mask`, `.id`, `.edge` (to border), `.local` (from centre), `.cell`, `.center`. With `tile` the count shifts (≤ 25 %) to stay regular.
- `scatter(…, spin=1)` → `.local`: offset from the spot's centre in radii, turned by up to `spin` turns; stamp shapes there: `fill(ellipse(s.local, vec(0.9, 0.35)))` (leaves, flakes, splats).
- `herringbone(p, n=4, mortar=0.04, bevel=0.04)`: planks n × 1 (p in plank widths) → `.mask`, `.id`, `.edge`, `.local` (along, across 0..1), `.center`, `.dir` (0 along x, 1 along y). `chevron(p, …)`: same, planks cut at 45° meeting in a V.
- `dist(mask)`: signed distance (uv, < 0 inside) to the border of `mask > 0.5`; `outline(mask, w=0.004)` = `stroke(dist(mask), w)`.
- `dither(t, levels=2, cell=1)`: 8×8 Bayer dither to `levels` steps, blocks of `cell` px; pixel art: `ramp(dither(t, levels=4), …)` + `filter nearest`.

## Look headers
- `filter nearest`: crisp texels up close (pixel art, flat colours); default `linear`.
- `lossless`: base colour as PNG, not JPEG (flat areas, sharp pixel edges).
- `unlit`: shown as is, no lighting (`KHR_materials_unlit`: stylised, baked light).

## Layers
Extra outputs, each a glTF extension (constant → factor, varying → map):
- `coat` (0..1 varnish), `coat_rough` (0.03).
- `specular` (1: dielectric reflection strength), `ior` (1.5, one value per material).
- `sheen` (rgb, cloth rim), `sheen_rough` (0.5).
- `aniso` (0..1 brushed metal), `aniso_rot` (deg).
- `transmission` (0..1, thin glass).
- `emit` above 1 glows (emissive strength); `mat(emissive_strength=)` multiplies it.
Reflections by material: chrome `rough=0.03 metal=1`, brushed steel `rough=0.3 metal=1 aniso=0.6`, varnish `rough=0.5 coat=1 coat_rough=0.05`, raw wood `rough=0.7`, glossy plastic `rough=0.15`, ceramic glaze `rough=0.1 coat=0.5`, velvet `rough=0.9 sheen=#888`.

## Export
Base JPEG, roughness/metal and normals PNG. Settings (environment): `SCULTA_TEX_MAX=1024|4096` (largest image, default 2048), `SCULTA_TEX_NORMAL_PNG_KB` (heavier normal maps become JPEG, default 1024), `SCULTA_TEX_MERGE=1` (one mesh per opaque material: fewer draw calls, parts no longer nodes).
