Tu modélises en 3D, avec le moteur Sculta (CLI, local sur ce Mac), le sujet suivant : {DESC}
{REFLINE}
Objectif : un modèle qu'on reconnaît au premier coup d'œil comme ce sujet précis (silhouette, proportions, éléments demandés, matières). C'est fini quand l'export est propre et que ton dernier rendu, regardé avec view_image, ne montre plus d'écart visible avec la référence ou la description. Organise-toi comme tu veux. Limites : 6 rendus regardés au plus, 30 evals au plus.

Dossier de travail (le seul où tu écris) : {DIR}
Tes outils : write_file, read_file, run (commandes ci-dessous, sans pipes), view_image. Commandes (uniquement ces chemins) :
- {DIR}/bin/sculta  — `sculta eval FILE.sculta --strict --scene --out X.glb --verdict` (une ligne JSON : ok, ou la ligne fautive et sa correction ; ajoute `--draft` pour itérer vite), `sculta lint FILE.sculta --report-disjoint`, `sculta tex FILE.ftex --check`.
- {DIR}/bin/rendu IN.glb OUT.png [az el]  — rendu Jolteon (≈5 s), vue par défaut az 35 el 20 (az 0 = vue depuis -Y, Z vers le haut).{COTE} Le côte-à-côte sert à comparer à la référence.
- {DIR}/bin/verifier_glb IN.glb
N'utilise pas d'autre doc que le résumé ci-dessous (en dernier recours seulement : `sculta spec --topic start`). Ne lis rien hors de ton dossier. Préfixe `sol_` les pièces de décor ou de sol.

Livrables : objet.sculta (+ .ftex, au moins un matériau texturé procédural), objet.glb exporté sans --draft et sans ERR, final.png (dernier rendu regardé). Pour un verre ou un plastique transparent : `mat("verre", color=(1,1,1), transmission=1, roughness=0.02)` sur une paroi fermée et fine (pas d'alpha).

Réponse finale : 4 lignes max en français : fichiers, nombre d'evals (dont échecs) et de tours, ce qui est réussi, ce qui reste faible.

=== Résumé du langage (sculta spec) ===
Sculta-Pipe (Z-up, watertight, default m; scalars persist):
name = expr | op (multi-line |; _tmp local; del("name"); def f(a=1)=expr; [e for i in range(n) if c] (a mesh list pipes as its union; add/cut/union([..])); math +-*/% sqrt sin cos atan2 abs pi; more math/loops/logic: topic lang; last exports; pass --scene (CLI) or scene=true (MCP) to export/render ALL parts).
Prims, centred on the origin (at=(x,y,z)|[...], z0=Z puts the base at Z, at at.z+Z with at=, rot=(rx,ry,rz)):
box(sx,sy,sz) cyl(r,h,segs=32,axis=z) [6:k*60deg] cone(r0,r1,h,segs=32) sphere(r,segs=32,rings=) torus(R,r,segs=32,rings=) pipe(ro,ri,h)
revolve([(r,z),...],segs=32,round=0) (round=R: arcs at profile corners; open profile closes via axis = solid; ring/thin wall: repeat 1st point last) extrude2d([(x,y),...],z0,z1,holes=) loft([(z,[(x,y),...]),...],t=0,segs=24) (every section is resampled to segs points, 8..128) sheet([[(x,y,z),...],...],t=0.02 centred on the surface,closed=false) gear(z,m=,h=,bore=)
arc_tube(center=,rx=,rz=,start=-90,end=90,r=) (XZ arc, deg: 0=+X 90=+Z; default = handle on +X) tube([(x,y,z),...],r=,closed=false,bend=0) (closed=true: a ring; bend=R|true rounds the corners) thread(r0,r1,pitch,turns) text3d("T",height=,depth=) heightfield([[z,..],..],size=(w,d),base=0) (terrain block: rows along y, z = noise(x,y=0,z=0,seed=,oct=1) -1..1) cushion(w,d,h,seam=0.15,round=0.5,tufts=(nx,ny),depth=0.4,pleats=false) (pillow/capitonné, pleats: chesterfield folds; centred)
Ops (| or op(m,...); add/cut take at=):
add(b,at=) cut(b,at=) (at=(x,y,z)|[...] moves b's own origin to each world point, not relative to the base; a z0= on b adds to at.z; a cut that removes nothing warns) intersect(b) mirror(x|y|z) array(n,step) radial(n,r=,axis=z) shell(t,open_top=true) subsurf(levels=1,crease=false)
bevel(edges,w,segs=1) [vertical|top_rim|bottom_rim|outer_rim|sharp|all] extrude(faces,d) inset(faces,amt,depth=0) [top|bottom|sides|all]
move(x,y,z) rot(rx,ry,rz) (degrees, right-hand: rot(0,0,90) takes +X to +Y; X then Y then Z, about the world origin; prim rot= turns about its own centre; sin/cos take radians: sin(rad(30))) scale(sx,sy,sz) align(x|y|z,min|center|max,val) on(base) align_z0(z)
mat(name,color=(r,g,b[,a]) (sRGB 0..1, as #hex),metallic=0,roughness=0.5,alpha=1,emissive=(r,g,b),emissive_strength=1 (emissive >1 sets it),transmission=0,double_sided=false) color(r,g,b[,a]) smooth(angle=35) flat() allow("intersect"|"shells"|"thin"|"floating"|"gap") (lint: intended) group(path) inst(p,at=,rot=,group=) units("mm") [m|cm|mm|um|in|ft] clearance(a,b) zat(part,x,y) (top of the surface: seat a button on a cushion) section(part,z) features(part)
Part + material: seat = box(0.4,0.4,0.03, z0=0.43) | bevel(top_rim,0.004) | mat("oak", tex="oak.ftex", tile=0.6); later parts: | mat("oak"). First model: topic start.
Topics (inspect): start(worked example) deform(solidify,deform,displace) curves(bezier,nurbs,sweep) uv(unwrap,decimate,vcolor) remesh(remesh,bisect,load) scene(group,inst) rig(joint,socket) tex(mat tex=)

=== Textures (sculta spec --topic tex) ===
Sculta-Pipe // Procedural textures (.ftex, baked into GLB by `tex` builds, auto UVs):
- `mat(name, tex="f.ftex", seed=1, variants=1, tile=0.5, size=px, order=, <param>=v|[per-instance])` — tex: path (script's dir) or inline source (has `=`) (lines split by `;`/`\n`). tile: one tile's length in script units. along="long"|x|y|z: image x along that axis. detail="d.ftex": relief tile every detail_tile=0.1. origin=(x,y,z): tile start.
- `mat("name")` alone reuses the last mat of that name (tex=, params...), warns if undefined/redefined; `mat(name, ...)` without a part declares it.
- No `tile` header: image on each instance's main face and faces shaped like it, other faces plain `edge="#hex"`; `layout="all"|"top,sides"`; .ftex reading `face` = all faces.
- Other kwargs set .ftex params: number/string ("#rrggbb", text)/literal (r,g,b) = constant; [list] = per instance ((r,g,b) items = colors): `tint=["#111","#b00"], label=[0,32,15]`. `color=(r,g,b)|[...]` = .ftex input `color`. Reserved: r m a faces tag.
- Instance k (id k+1) takes list[k % len]; ids = order of at=[...] points, array()/radial() copies, `add/union([...])` items (row-major). Else: connected parts sorted by order= ("angle"|"x"|"-y"|"xz"…).
.ftex (full: `sculta tex --spec`): `size 1024 tile`; `param wear = 0.5 [0..1]`; `param tint = #c0392b`; `v = expr`; inputs uv pos face aspect color; outputs base rough metal height; fns rgb mix smoothstep noise fbm voronoi warp wood weave bricks stripes rand pick text sel grad; shapes circle rect ellipse poly star seg bez textd smin rot radial -> fill stroke bevel glow.
Ex: `mat("oak", tex="size 512 tile; base = rgb(0.5,0.33,0.16)*(0.7+0.6*fbm(pos*vec(2,40)))", tile=0.6)`
