//! sculta-lang: Parsers and transactional evaluators for Sculta's modeling languages.
//!
//! - `pipeline` (`Sculta-Pipe`, default): Declarative pipe notation
//!   (`name = prim(...) | op(...)`) with named keyword arguments and semantic selectors.
//! - `compact` (`Sculta-DSL`): Positional line-oriented notation
//!   (`new f box 4 2 .4` / `sub f cyl .5 1 @ ...`).

mod bare_expr;
pub mod compact;
mod pipe_expr;
pub mod pipeline;
mod repair;

use sculta_core::{Observation, Scene, SceneError};
use std::fmt;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

/// Typed error returned by `eval_script_typed`, eliminating string-sniffing at CLI/server boundaries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LangError {
    InvariantViolation {
        context: String,
        part: String,
        reason: String,
    },
    Message(String),
}

impl LangError {
    pub fn from_scene(context: impl Into<String>, err: SceneError) -> Self {
        let context = context.into();
        match err {
            SceneError::InvariantViolation { part, reason } => Self::InvariantViolation {
                context,
                part,
                reason,
            },
            other => Self::Message(format!("{context}: {other}")),
        }
    }

    pub fn is_invariant_violation(&self) -> bool {
        matches!(self, Self::InvariantViolation { .. })
    }
}

impl fmt::Display for LangError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvariantViolation {
                context,
                part,
                reason,
            } => write!(
                f,
                "{context}: invariant violation on '{part}': {reason} (auto-rolled back)"
            ),
            Self::Message(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for LangError {}

impl From<String> for LangError {
    fn from(s: String) -> Self {
        Self::Message(s)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    Pipe,
    Compact,
}

impl Dialect {
    pub fn parse_name(s: &str) -> Result<Self, String> {
        match s.to_lowercase().as_str() {
            "pipe" | "sculta-pipe" | "a" | "default" => Ok(Self::Pipe),
            "compact" | "dsl" | "sculta-dsl" | "b" => Ok(Self::Compact),
            _ => Err(format!("unknown dialect '{s}' (use 'pipe' or 'compact')")),
        }
    }
}

/// Evaluate a script in the chosen dialect against a Scene, returning a compact Observation.
/// On any error, the Scene is automatically rolled back to its pre-eval state (transactional!).
pub fn eval_script(scene: &mut Scene, dialect: Dialect, src: &str) -> Result<Observation, String> {
    eval_script_typed(scene, dialect, src).map_err(|e| e.to_string())
}

/// Typed variant of [`eval_script`] returning [`LangError`] so callers can distinguish
/// strict invariant violations without substring sniffing.
pub fn eval_script_typed(
    scene: &mut Scene,
    dialect: Dialect,
    src: &str,
) -> Result<Observation, LangError> {
    eval_script_with_unit_typed(scene, dialect, src, None)
}

/// Apply an optional starting unit inside the same undo/rollback boundary as the script.
pub fn eval_script_with_unit(
    scene: &mut Scene,
    dialect: Dialect,
    src: &str,
    unit: Option<sculta_core::Unit>,
) -> Result<Observation, String> {
    eval_script_with_unit_typed(scene, dialect, src, unit).map_err(|e| e.to_string())
}

/// Typed variant of [`eval_script_with_unit`] using `Scene::with_transaction`.
///
/// When a Sculta-Pipe script fails, the error gains a verified `; fix: <corrected line>`
/// (see `repair`). Scripts that evaluate today are unaffected: repair runs only on failure.
pub fn eval_script_with_unit_typed(
    scene: &mut Scene,
    dialect: Dialect,
    src: &str,
    unit: Option<sculta_core::Unit>,
) -> Result<Observation, LangError> {
    // Ignore a single UTF-8 BOM at the start of either dialect.
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    match eval_script_core(scene, dialect, src, unit) {
        Err(LangError::Message(msg)) if dialect == Dialect::Pipe => {
            // The failed transaction already rolled `scene` back to its pre-eval state.
            // Disable filesystem imports on the scratch copy so speculative hint verification
            // can never read local files that the failing script never reached (#902).
            let mut base = scene.clone();
            base.allow_fs_import = false;
            #[cfg(not(target_arch = "wasm32"))]
            let started = Instant::now();
            Err(LangError::Message(repair::annotate(src, msg, |patched| {
                // Verification re-runs the script; heavy scripts keep the plain error.
                #[cfg(not(target_arch = "wasm32"))]
                if started.elapsed() > REPAIR_TIME_BUDGET {
                    return Err("repair budget spent".to_string());
                }
                let mut scratch = base.clone();
                eval_script_core(&mut scratch, dialect, patched, unit)
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            })))
        }
        other => other,
    }
}

/// Wall-clock cap on verifying fixes for one failed eval.
#[cfg(not(target_arch = "wasm32"))]
const REPAIR_TIME_BUDGET: std::time::Duration = std::time::Duration::from_millis(400);

fn eval_script_core(
    scene: &mut Scene,
    dialect: Dialect,
    src: &str,
    unit: Option<sculta_core::Unit>,
) -> Result<Observation, LangError> {
    #[cfg(not(target_arch = "wasm32"))]
    let t0 = Instant::now();
    let (_, prev) = scene.with_transaction_observe(|sc| {
        if let Some(unit) = unit {
            sc.unit = unit;
        }
        sc.require_unperturbed_session()
            .map_err(|e| LangError::from_scene("eval", e))?;
        sc.take_notes();
        sc.take_warnings();
        sc.subsurf_seam_warnings.clear();
        let (_, events) = sculta_core::boolean::with_tool_nudge_report(|| match dialect {
            Dialect::Pipe => pipeline::eval_pipe_inner(sc, src),
            Dialect::Compact => compact::eval_compact_inner(sc, src).map_err(|e| {
                if is_invariant_violation_err(&e) {
                    LangError::InvariantViolation {
                        context: String::new(),
                        part: String::new(),
                        reason: e,
                    }
                } else {
                    LangError::Message(e)
                }
            }),
        })?;
        sc.accept_boolean_nudges("eval: nested Boolean", "scene", &events)
            .map_err(|e| LangError::from_scene("eval", e))?;
        Ok::<(), LangError>(())
    })?;
    #[cfg(not(target_arch = "wasm32"))]
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    #[cfg(target_arch = "wasm32")]
    let ms = 0.0;
    let obs = scene.observe_with_pre_snapshot(ms, &prev);
    scene.take_notes();
    scene.take_warnings();
    Ok(obs)
}

/// Returns true when an `eval_script` error string originated from a strict manifold/invariant
/// violation (`SceneError::InvariantViolation`), so CLIs can exit with the documented code `3`.
pub fn is_invariant_violation_err(err: &str) -> bool {
    err.contains("invariant violation on '")
}

/// Formal GBNF grammar for zero-syntax-error constrained decoding (llama.cpp / XGrammar / vLLM).
pub const SPEC_PIPE_GBNF: &str = include_str!("../../../grammar/sculta_pipe.gbnf");

/// Concise reference for Sculta-Pipe (~485 o200k tokens).
/// Keeps core MCP tool schemas strictly under 800 tokens; advanced topics load on demand via `spec_topic`.
pub const SPEC_PIPE: &str = r##"Sculta-Pipe (Z-up, watertight, default m; scalars persist; # comment, // floor-div):
name = expr | op (multi-line |; _tmp local; del("name"); def f(a=1)=expr; a if c else b; [e for i in range(n) if c], [e for i in xs], [e for (x,z) in pairs]; [..]+[..] (a mesh list pipes as its union; add/cut/union([..])); math +-*/ // % ** < <= > >= == != and or not sqrt sin cos atan2 abs pi; "+" joins text and lists; more math/loops/logic: topic lang; last exports; pass --scene (CLI) or scene=true (MCP) to export/render ALL parts).
Organic (body, face, creature)? blend=r on add/cut rounds the joint: topic organic.
Prims, centred on the origin (at=(x,y,z)|[...], z0=Z puts the base at Z, at at.z+Z with at=, rot=(rx,ry,rz)):
box(sx,sy,sz) cyl(r,h,segs=32,axis=z) [6:k*60deg] cone(r0,r1,h,segs=32) sphere(r,segs=32,rings=) icosphere(r,subdiv=1) torus(R,r,segs=32,rings=) pipe(ro,ri,h)
revolve([(r,z),...],segs=32,round=0,smooth=false) (round=R: arcs at profile corners; smooth: as tube; open profile closes via axis = solid; ring/thin wall: repeat 1st point last) extrude2d([(x,y),...],z0,z1,holes=,round=0,plane="xy"|"xz"|"yz") loft([(z,[(x,y),...]),...],t=0,segs=24) (every section is resampled to segs points, 8..128; straight between sections: add sections for a curved side; t>0 = open hollow wall that thick) sheet([[(x,y,z),...],...],t=0.02 centred on the surface,closed=false) gear(z,m=,h=,bore=)
arc_tube(center=,rx=,rz=,start=-90,end=90,r=) (XZ arc, deg: 0=+X 90=+Z; default = handle on +X) tube([(x,y,z),...],r=,closed=false,bend=0,smooth=false) (closed=true: a ring; bend=R|true rounds the corners; smooth=true curves through the points; r=[r0,..,r1] tapers) thread(r0,r1,pitch,turns) text3d("T",height=,depth=) (A-Z 0-9 and ASCII signs) heightfield([[z,..],..],size=(w,d),base=0) (terrain block: rows along y, z = noise(x,y=0,z=0,seed=,oct=1) -1..1) cushion(w,d,h,seam=0.15,round=0.5,tufts=(nx,ny),depth=0.4,pleats=false) (pillow/capitonné, pleats: chesterfield folds; centred)
Ops (| or op(m,...); add/cut take at=, blend=r):
add(b,at=) cut(b,at=) (at=(x,y,z)|[...] moves b's own origin to each world point, not relative to the base; a z0= on b adds to at.z; a cut that removes nothing warns) intersect(b) mirror(x|y|z) (keeps the part and adds its copy mirrored across the world plane x=0 for x, y=0 for y..., joined; union=false keeps only the copy) array(n,step) radial(n,r=,axis=z) shell(t,open_top=true) subsurf(levels=1,crease=false)
bevel(edges,w,segs=1) [vertical|top_rim|bottom_rim|outer_rim|sharp|seam|between(a,b)|all] bulge(d,faces=) (soft: club chair, cushion, barrel) extrude(faces,d) inset(faces,amt,depth=0) [top|bottom|sides|all]
move(x,y,z) rot(rx,ry,rz) (degrees, right-hand: rot(0,0,90) takes +X to +Y; X then Y then Z, about the world origin; prim rot= turns about its own centre; sin/cos take radians: sin(rad(30))) scale(sx,sy,sz) align(x|y|z,min|center|max,val) on(base) align_z0(z)
mat(name,color=(r,g,b[,a]) (sRGB 0..1) or "#hex",metallic=0,roughness=0.5,alpha=1,emissive=(r,g,b),emissive_strength=1 (emissive >1 sets it),transmission=0,double_sided=false) color(r,g,b[,a]) smooth(angle=35) flat() allow("intersect"|"shells"|"thin"|"floating"|"gap") (lint: intended) group(path) inst(p,at=,rot=,group=) units("mm") [m|cm|mm|um|in|ft] clearance(a,b) zat(part,x,y) (top of the surface: seat a button on a cushion) section(part,z) features(part)
Part + material: seat = box(0.4,0.4,0.03, z0=0.43) | bevel(top_rim,0.004) | mat("oak", tex="oak.ftex", tile=0.6); later parts: | mat("oak"). Soft arm: box(0.15,0.8,0.4) | bevel(all,0.03,segs=2) | bulge(0.03); one body: union boxes, then bevel+bulge once; bevel boxes only. Round things (bottle, basin, WC, pot) are revolve(half-profile, round=), not cyl; car body: extrude2d side profile, round= | bevel(outer_rim) before rot (topic start). First model: topic start.
Curves: p = bezier([(x,y,z),...]) then tube(p,r=) or sweep([(x,y),...],p) (a section along a path).
Limits: 4096 stmts, 200k faces/part, 512 at/batch; more in topic limits; inst() for copies.
Topics (inspect): start(worked example) patterns(multi-part hero props,visual refinement) deform(solidify,deform,displace,pinch,map_surface,smooth_add/cut) curves(bezier,nurbs,sweep,rect2d/fillet2d/cut2d) uv(unwrap,tangents,decimate,vcolor) remesh(remesh,repair,bisect,load) scene(group,inst,pivot,assert,swing_clear) stdlib(cbore,heatset,snap,gusset,hinge) limits rig(joint,socket) tex(mat tex=) organic(blend=)"##;

/// Compact 1-line usage signature for progressive-topic ops, attached inline on errors to save an `inspect(topic=...)` turn.
pub fn op_usage_hint(name: &str) -> Option<&'static str> {
    match name {
        "solidify" => Some("solidify(t, offset=-1.0, open_top=false)"),
        "deform" => Some("deform(\"bend\"|\"twist\"|\"taper\"|\"shear\", axis=x|y|z, angle=45, factor=0.5, dir=x|y|z, subdivs=0) | deform(\"curve\", path=[(x,y,z),...], axis=x|y|z) | deform(\"lattice\", corners=[8 pts]) | deform(\"noise\", amount=0.2, scale=1.0, octaves=4, seed=0)"),
        "map_surface" => Some("map_surface(target, mode=\"project\"|\"wrap\"|\"radial\", dir=\"top\"|(x,y,z), axis=z, offset=0.0, anchor=\"base\"|\"center\"|\"top\", angle=0, span=0, subdivs=0)"),
        "pinch" => Some("pinch(at=[(x,y,z),...], r, depth, folds=0)"),
        "displace" => Some("displace(amount, size=diag/4, seed=0, oct=3, jitter=false, dir=(x,y,z))"),
        "bezier" => Some("bezier([(x,y,z),...], segs=24)"),
        "nurbs" | "bspline" => Some("nurbs([(x,y,z),...], degree=3, segs=32, weights=)"),
        "sweep" => Some("sweep(profile2d, path3d, scale_end=1.0, scales=, cap=\"flat\"|\"round\"|\"round_tip\", twist=0.0, closed=false, up=)"),
        "unwrap" | "uv" => Some("unwrap(angle=45, margin=0.01)"),
        "tangents" => Some("tangents(mode=\"mikk\"|\"radial\", origin=(x,y,z), axis=z)"),
        "decal_anchor" | "anchor" => Some("decal_anchor(name, size=(w,h[,d]), at=(x,y,z), normal=(0,0,1), up=(0,1,0), mode=)"),
        "vcolor" | "bake_color" => Some("vcolor(color=(r,g,b), low=, high=, ramp=[(pos,(r,g,b)),...], axis=z, sun=(x,y,z), shadow=, ambient=0.35, steps=0, ao=0, faces=, multiply=false)"),
        "decimate" | "lod" => Some("decimate(ratio=0.5, faces=)"),
        "remesh" => Some("remesh(voxel_size=0.0)"),
        "repair" => Some("repair(weld_tol=0.0, fill_holes=true, fix_winding=true)"),
        "smooth_add" | "sadd" => Some("smooth_add(other, r, voxel_size=0.0, at=)"),
        "smooth_cut" | "scut" => Some("smooth_cut(other, r, voxel_size=0.0, at=)"),
        "smooth_intersect" | "sintersect" => Some("smooth_intersect(other, r, voxel_size=0.0, at=)"),
        "rect2d" => Some("rect2d(w, h, at=(0,0), r=0, segs=8)"),
        "circle2d" => Some("circle2d(r, at=(0,0), segs=32)"),
        "ellipse2d" => Some("ellipse2d(rx, ry, at=(0,0), segs=32)"),
        "slot2d" => Some("slot2d(length, width, at=(0,0), segs=16)"),
        "regpoly2d" => Some("regpoly2d(n, r, at=(0,0), rot=0)"),
        "fillet2d" => Some("fillet2d(r, segs=6) or fillet2d([(x,y[,r]),...], r=0, segs=4, closed=true)"),
        "chamfer2d" => Some("chamfer2d(d)"),
        "offset2d" => Some("offset2d(d, join=\"miter\"|\"round\", segs=6)"),
        "union2d" | "cut2d" | "intersect2d" => Some("cut2d(other_2d_profile)"),
        "swing_clear" => Some("swing_clear(moving, obstacle, origin=(0,0,0), axis=z, deg=90, steps=24, tol=0)"),
        "slide_clear" => Some("slide_clear(moving, obstacle, dir=x, dist=1.0, steps=24, tol=0)"),
        "grounded" => Some("grounded(part, z=0, tol=1e-4)"),
        "connected" => Some("connected([part], tol=1e-4)"),
        "bisect" => Some("bisect(normal=(0,0,1), offset=0.0, clear_inner=false)"),
        "load_scene" => Some("load_scene(\"path.glb\", yup=, frames=)"),
        "load_solid" => Some("load_solid(\"path.glb\", yup=)"),
        "load" | "import" => Some("load(\"path.glb|obj|stl\", yup=, union=false)"),
        "intent" => Some("intent(\"seated\"|\"reveal\"|\"display\"|\"sheet\")"),
        "noise" => Some("noise(x, y=0, z=0, seed=0)"),
        "scatter" => Some("scatter(part, count, seed=0, faces=)"),
        "group" => Some("group(\"parent/child\") or group(\"parent/child\", [\"a\", \"b\"])"),
        "inst" | "instance" => Some("inst(proto, at=[(x,y,z),...], rot=[(rx,ry,rz),...], scale=, group=, name=)"),
        _ => None,
    }
}

/// Progressive on-demand domain specs (loaded only when requested).
pub fn spec_topic(topic: &str) -> Result<&'static str, String> {
    match topic.trim().to_lowercase().as_str() {
        "patterns" => Ok(
            "Sculta-Pipe // Modeling Patterns for Complex Multi-Part & Organic/Mechanical Props:\n\
             1. Silhouette-first contoured bodies: build side/plan profiles with `fillet2d([(x,z,r),...], segs=6)` + `extrude2d(..., -w/2, w/2, plane=\"xz\")` (and `plane=\"yz\"` for end profiles, or `intersect()` two orthogonal profiles for sculpted grips/cases/ergonomic shells) instead of stacking raw boxes.\n\
             2. Conformal curved-surface detailing: wrap/project flat detail meshes (knurling, checkering, ribs, bezels, `text3d`, vents) onto curved bodies with `detail | map_surface(target, mode=\"project\"|\"wrap\"|\"radial\", offset=-0.2)` (negative `offset` embeds cleanly for `add`/`cut`).\n\
             3. Functional decomposition & material separation: split real-world assemblies into named sub-parts (body, moving/trim hardware, translucent glass/lenses, fasteners) with distinct `mat(name, color=, metallic=, roughness=)` finishes and `group(\"sub/part\")` hierarchy; use `inst(proto, at=[...], rot=[...])` for repeated screws/pins/ticks.\n\
             4. Clean parametric reuse: define reusable `def` macros, use inline `a if cond else b` and nested/filtered comprehensions `[e for i in range(nx) for j in range(ny) if cond]` for checker grids, serrations, and radial patterns; keep helpers prefixed with `_`.\n\
             5. 2–3 pass visual refinement (targeted patches): render `--strict --critique --profile visual --scene --view quad --size 1024`, inspect the PNG visually, and patch only the lines that need better proportions, bevels, contacts, or secondary/tertiary detail (do not rewrite the whole file). If `--critique` prints no `lint[...]` lines, lint is already clean (`0` findings) — skip any separate `sculta lint` pass."
        ),
        "organic" | "blend" => Ok(
            "Sculta-Pipe // Organic shapes (blend=, rounded joints):\n\
             - `a | add(b, blend=r)`, `cut(b, blend=r)`, `intersect(b, blend=r)`, `union([a, b, c], blend=r)`: the joint is rounded about r wide (a fillet where parts meet, a soft-edged hollow for a cut) instead of a sharp seam: bodies, faces, creatures, soft furniture. Works on any watertight parts. at= copies are placed first, then a list or all at=[...] copies blend in one pass. No blend or blend=0: the exact sharp boolean.\n\
             - Parts: `sphere(r) | scale(sx,sy,sz)` (skull, torso, belly), `tube([...], r=[r0,..,r1], smooth=true)` (limbs, tail, brows, fingers), `loft(...)`, `revolve(..., smooth=true)`. Cut with blend for sockets (eye sockets, nostrils, mouth corners).\n\
             - Every blend re-voxelizes the WHOLE result at its voxel (base part's material): `voxel=h` sets the cell (default blend/4, raised to fit ~150000 faces); detail finer than the voxel is lost, sharp edges round off at about one voxel. Faces ~1.5*area/h^2 (body 1.75 m: h=0.004 ~160000). List items blend with each other too. Parts must be watertight.\n\
             - Fine detail on a big part (face on a body, fingers on an arm): blend it on its own small part at a fine voxel, `| decimate(0.5)` both, then join with a plain `add()` (no blend: keeps the detail; an exact boolean triangulates, so faces double). Budget 200000 faces per part.\n\
             Ex (head, front = -y):\n\
             _skull = sphere(0.1, segs=48) | scale(0.85, 1, 1.1) | move(0, 0, 0.12)\n\
             _jaw = sphere(0.07, segs=32) | scale(0.9, 0.85, 0.7) | move(0, -0.03, 0.06)\n\
             _brow = tube([(-0.05, -0.074, 0.145), (0, -0.088, 0.15), (0.05, -0.074, 0.145)], r=0.012, smooth=true)\n\
             _face = _brow | add(tube([(0, -0.09, 0.145), (0, -0.1, 0.12), (0, -0.108, 0.1)], r=[0.008, 0.014], smooth=true), blend=0.006)\n\
             _ears = [sphere(0.03, segs=24) | scale(0.35, 0.7, 1) | move(s * 0.085, 0, 0.12) for s in [-1, 1]]\n\
             head = _skull | add([_jaw, _face], blend=0.025) | add(_ears, blend=0.01)\n\
               | cut(sphere(0.02, segs=24), at=[(-0.035, -0.09, 0.125), (0.035, -0.09, 0.125)], blend=0.008) | mat(\"skin\", color=\"#d9a07e\", roughness=0.6)"
        ),
        "deform" => Ok(
            "Sculta-Pipe // Deform, Solidify, Surface Mapping & Smooth SDF Blending:\n\
             - `solidify(t, offset=-1.0, open_top=false)` — true vertex-normal offset shell (safe on concave/curved shapes)\n\
             - `deform(\"bend\"|\"twist\"|\"taper\", axis=x|y|z, angle=45, factor=0.5, subdivs=0)` — auto-subdivides & deforms\n\
             - `deform(\"shear\", axis=z, factor=0.5 | angle=15, dir=x|-x|y|-y|z|-z, subdivs=0)` — volume-preserving affine slant/lean anchored at min(axis)\n\
             - `deform(\"curve\", path=[(x,y,z),...], axis=x|y|z)` — parallel-transport curve warp (accepts `bezier()`/`nurbs()`, ≤256 points): the part's span along `axis` is stretched over the whole path (min end at the first point), its cross-section centred on the path whatever its position\n\
             - `deform(\"lattice\", corners=[8 Vec3 points in (x,y,z) bit order: 000,100,010,110,001,101,011,111])` — trilinear 3D FFD cage; 27 points (3x3x3, x fastest) = quadratic, move a middle one to sag or bulge\n\
             - `displace(amount, size=diag/4, seed=0, oct=3, jitter=false, dir=, faces=)` — organic relief (rock, dents, cloth): refines the mesh, then moves each vertex along its normal by 3D fractal noise in -amount..amount (`size` = bump width, more `oct` = finer detail). `jitter=true`: one random offset per vertex, no refinement (low poly, then `flat()`). `dir=(0,0,1)`: all move along z (a thin sheet waves instead of folding). `faces=\"top|sides\"`: only those move (eased at the border). Where it would fold a thin rim the relief is lowered locally (WARN).\n\
             - `pinch(at=[(x,y,z),...], r, depth, folds=0)` — the surface pulled in around attachment points (button, rivet, tack): a hollow of radius `r`, `depth` deep at the point; `folds=6` adds gathers radiating from it. Seat the button with `zat()`.\n\
             - `deform(\"noise\", amount=0.2, scale=1.0, octaves=4, seed=0)` — deterministic fBM normal displacement (accepts `amp=` alias); pair with `noise(x, y=0, z=0, seed=0)` in expressions and `scatter(part, count, seed=0, faces=)` for terrain/rock scatter\n\
             - `map_surface(target, mode=\"project\"|\"wrap\"|\"radial\", dir=\"top\"|\"front\"|\"back\"|(x,y,z), axis=z, offset=0.0, anchor=\"base\"|\"center\"|\"top\", angle=0, span=0, subdivs=0)` — conformally wrap/project flat 3D detail meshes (knurling, checkering, ribs, `text3d`, vents) onto curved target surfaces along smooth outward normals (`wrap` preserves 1:1 arc length when `span=0`, or spans `span` deg; negative `offset` embeds cleanly for `add`/`cut`)\n\
             - `smooth_add(other, r, voxel_size=0)` (`sadd`), `smooth_cut(other, r, voxel_size=0)` (`scut`), `smooth_intersect(other, r, voxel_size=0)` (`sintersect`) — C¹ polynomial SDF smooth-filleted booleans (guaranteed WT=ok NM=0 B=0; preserves materials)"
        ),
        "curves" => Ok(
            "Sculta-Pipe // 2D Sketching, 2D Booleans & Curves:\n\
             - 2D primitives (return CCW loop): `rect2d(w, h, at=(0,0), r=0, segs=8)`, `circle2d(r, at=(0,0), segs=32)`, `ellipse2d(rx, ry, at=(0,0), segs=32)`, `slot2d(length, width, at=(0,0), segs=16)`, `regpoly2d(n, r, at=(0,0), rot=0)`\n\
             - 2D ops (pipeable or functional): `fillet2d(r, segs=6)` (or per-corner `fillet2d([(x,y[,r]),...], r=0, segs=4, closed=true)`), `chamfer2d(d)`, `offset2d(d, join=\"miter\"|\"round\", segs=6)`, `union2d(b)`, `cut2d(b)`, `intersect2d(b)` — e.g. `rect2d(60, 40) | fillet2d(6) | cut2d(slot2d(20, 8)) | extrude2d(0, 5)`\n\
             - `bezier([(x,y,z),...], segs=24)` -> returns 3D path list for `tube()`, `sweep()`, `deform(\"curve\")`\n\
             - `nurbs([(x,y,z),...], degree=3, segs=32, weights=)` -> clamped Cox-de Boor NURBS 3D path\n\
             - `extrude2d(profile_or_region, d0, d1, holes=[[(x,y),...], ...], round=0, plane=\"xy\"|\"xz\"|\"yz\")` -> watertight extrusion on any coordinate plane with automatic multi-loop hole/island nesting (no booleans; round=R: arcs at every corner; default XY plane, extruded along Z)\n\
             - `sweep(profile2d, path3d, scale_end=1.0, scales=, cap=\"flat\"|\"round\"|\"round_tip\", twist=0.0, closed=false, up=)` -> tapered/twisted 3D rail sweep (`scale_end=0` or PCHIP `scales=[...]` forms a watertight apex; `up=(0,0,1)` keeps upright). The profile's (x, y) lie across the path in a frame that turns with it (path +Z: x->+Y, y->-X; +X: x->-Y, y->-Z; +Y: x->+X, y->-Z): centre the profile on (0,0) so the sweep stays centred on the path. `tube()`/`sweep()` paths: ≤1024 points, `deform(\"curve\")` ≤256. Sharp corners are mitred; closed=true rings a footprint (cornice). tube()/sweep() walls carry uv in metres (u along the path, v around the section): textures run along them (stitches `fract(uv.x/0.004)`).\n\
             - `facets(points, faces, t=, offset=0, tags=)` builds a faceted solid or shell from corners; `conform(profile, onto=, t=0.15, dir=(0,0,-1), offset=0)` wraps a flat profile on a surface; `bevel_gear(z, module=1, cone=45, face_width=, bore=)`, `worm(module=1, starts=1, length=)`\n\
             - Helix path: `[(r*cos(t*0.2618), r*sin(t*0.2618), pitch*t/24) for t in range(24*turns+1)]` (24 points per turn) for tube()/sweep(); coils closer than the tube's diameter are reported with the segments."
        ),
        "uv" | "normals" => Ok(
            "Sculta-Pipe // Smooth Normals, Tangents & LSCM UVs:\n\
             - `smooth(angle=35, weighted=true)` / `flat()` — auto-smooth & area/angle-weighted normals in GLB\n\
             - Bare `smooth(50)` or bare `flat()` (no part) changes the default for every part that never calls `smooth()`/`flat()`\n\
             - `unwrap(angle=45, margin=0.01)` — pure-Rust LSCM conformal UV unwrap + MaxRects atlas pack into [0,1]^2 (auto-emits MikkTSpace glTF `TANGENT`)\n\
             - `tangents(mode=\"mikk\"|\"radial\", origin=, axis=)` — emit glTF `TANGENT` (`VEC4`); `\"radial\"` infers revolution axis for spun-metal anisotropy\n\
             - `vcolor(color=, low=, high=, ramp=[(pos, color), ...], axis=z, sun=, shadow=, ambient=0.35, steps=0, ao=0, faces=, multiply=false)` — bake per-corner vertex colors (model-unit height ramps, gradients, directional/toon ramps, base/underside AO) exported as glTF 2.0 `COLOR_0`\n\
             - `decimate(ratio=0.5, faces=)` — Link-Condition QEM LOD reduction keeping WT=ok NM=0"
        ),
        "remesh" => Ok(
            "Sculta-Pipe // Remesh, Repair, Bisect & Import:\n\
             - `repair(weld_tol=0.0, fill_holes=true, fix_winding=true)` — topology-preserving mesh healing (welds vertices, removes degenerate/duplicate faces, splits boundary T-junctions, prunes non-manifold fins, fixes winding, caps holes while keeping original sharp CAD edges)\n\
             - `remesh(voxel_size=0.0)` — Surface Nets voxel remesh (0 = auto diag/28; heals dirty/multi-shell meshes to watertight)\n\
             - `bisect(normal=(0,0,1), offset=0.0, clear_inner=false)` — plane cut with a planar cap unless an existing opening survives\n\
             - `load(\"path.glb|obj|stl\", union=false)` — import external 3D asset (or uploaded key in sculta-server); `load_scene(\"x.glb\")` keeps its parts by name, `load_solid(\"x.glb\")` unions them into one\n\
             - `load_csv(\"dims.csv\", header=true, sep=)` -> rows as lists; `load_json(\"cfg.json\", key=\"enclosure.w\")` -> number, text or list (same folder rules as `load`)\n\
             - `features(part)` — compile & cache compact CAD facts (planes, bores/bosses, symmetry, wall thickness)"
        ),
        "scene" => Ok(
            "Sculta-Pipe // Multi-Object Scene Graph, Contracts & Instancing:\n\
             - `assert <expr> [, \"msg\"]` — declarative spatial & kinematic contract (supports `== != < <= > >=`; fails with invariant violation + rollback): `grounded(part, z=0, tol=1e-4)`, `connected([part], tol=1e-4)`, `clearance(a, b)`, `swing_clear(moving, obstacle, origin=, axis=, deg=, steps=24, tol=0)`, `slide_clear(moving, obstacle, dir=, dist=, steps=24, tol=0)`, `section_loops(part, z)`, `section_area(part, z)`, `volume(part)`, `size_x/y/z(part)`.\n\
             - `part = expr | group(\"pavilion/drum\")` or `group(\"pavilion/drum\", [\"a\", \"b\"])` — build nested glTF parents. Both forms accept pivot=\"origin\" (default), \"base\", \"center\" or (x,y,z) in world units. Bounds include all descendants.\n\
             - `inst(proto, at=[(x,y,z),...], rot=[(rx,ry,rz),...], scale=..., group=\"pavilion/grille\", name=\"bar\")` — spawn lightweight instances sharing 1 `Arc<PolyMesh>` prototype (O(1) RAM, 1-line observe summary, shared glTF mesh).\n\
             - `part | decal_anchor(\"label\", size=(w,h[,d]), at=(x,y,z), normal=(0,0,1), up=(0,1,0), mode=\"foil_sticker\")` — attach an OBB decal projection frame (auto-transforms with part & exports in glTF `extras` / `asset.extras.sculta_decals`).\n\
             - For three instances, use `scale=[(sx,sy,sz)]` for a shared scale or `scale=[(s,s,s), ...]` for individual sizes. A flat triple of unequal numbers is ambiguous.\n\
             - Automatic O(V) GLB deduplication also collapses identical/translated/rotated/scaled parts into 1 shared glTF mesh automatically.\n\
             - Engine-ready GLB nodes: bare `pivot(\"base\"|\"center\"|\"origin\")` sets every part's origin (geometry is stored relative to it; world placement unchanged); per part `| pivot(\"base\")` or a hinge point `| pivot((x,y,z))` (set last). A scene that uses part pivots keeps one mesh per part (no deduplication).\n\
             - Pass `scene: true` to MCP `export` (or `--scene` in `sculta eval` / `sculta render` / `sculta draw`) to export ALL named parts & instances together (`.glb`/`.blend` hierarchy, `.obj` `o <name>` groups, multi-`<object>` `.3mf`, multi-solid `.step`, combined `.stl`, and full-scene `.png`/`.svg` previews). Without `--scene`, only the last-modified part exports.\n\
             - `part | intent(\"seated\"|\"reveal\"|\"display\"|\"sheet\")` — declare intentional assembly contacts/reveals/thin backdrops so `lint` logs matching findings as `Info` while keeping `clean: true`.\n\
             - `mat(\"cliff\", color=, faces=slope(40, 90))` picks faces by tilt in degrees; `imprint(curve|text, faces=top)` cuts a drawing into a face so `faces=imprint` can colour it; `grid_on(front, du=1.5, dv=2.5, w=0.07, d=0.2, origin=)` lays bars on a facade; `chord_tol(0.01)` sets round `segs` from a maximum chord error; `size_x(p)` / `size_y(p)` / `size_z(p)` read a part's size\n\
             - Prefix temporary/helper meshes with `_` (e.g. `_bar = ...`) so they stay local and do not appear in `scene.parts` or `scene: true` exports; remove an existing named part or instance set with `del(\"name\")`."
        ),
        "rig" | "joint" | "joints" => Ok(
            "Sculta-Pipe // Rig-ready GLB (groups that move, for Godot/Unity/Unreal/Blender):\n\
             - A moving assembly is a group: `arm = box(...) | group(\"base/boom/arm\")` nests nodes base > boom > arm; every part of a group moves with it.\n\
             - `joint(\"base/boom\", \"hinge\", axis=(0,1,0), at=(x,y,z), limits=(-30, 60))` — types fixed, hinge (default), slider, ball; axis and at in the script frame (Z up, world, not relative to the parent); limits in degrees (slider: script units); `spin=0.5` adds a looping `spin_loop` clip (turns per second). Without at= the joint turns about the world origin (warned).\n\
             - The group node's origin is moved to its pivot (world placement unchanged), so rotating the node in an engine turns it about the hinge. `joint(path, \"fixed\", at=(x,y,z))` sets a pivot that does not move.\n\
             - `socket(\"bucket_tip\", at=(x,y,z), group=\"base/boom/arm\")` — an empty attachment node that follows the group.\n\
             - The GLB node extras `sculta` carry it: `joint.type`, `joint.axis` (glTF frame, Y up), `joint.axis_script`, `pivot` (glTF), `pivot_script`, `limits_deg`/`limits_m`, `spin_rps`.\n\
             - Check a pose before exporting: rotate copies by hand (`| rot(...)` about the pivot: `| move(-px,-py,-pz) | rot(0,ang,0) | move(px,py,pz)`) in a scratch script; the CLI has no pose command yet.\n\
             - Give a group a name that is not a part's name (`boom_assy`), or engines see two nodes with one name (warned)."
        ),
        "tex" | "texture" | "textures" => Ok(
            "Sculta-Pipe // Procedural textures (.ftex, baked into GLB by `tex` builds, auto UVs):\n\
             - `mat(name, tex=\"f.ftex\", seed=1, variants=1, tile=0.5, size=px, order=, <param>=v|[per-instance])` — tex: path (script's dir) or inline source (has `=`) (lines split by `;`/`\\n`). tile: one tile's length in script units. along=\"long\"|x|y|z: image x along that axis. detail=\"d.ftex\": relief tile every detail_tile=0.1. origin=(x,y,z): tile start.\n\
             - `mat(\"name\")` alone reuses the last mat of that name (tex=, params...), warns if undefined/redefined; `mat(name, ...)` without a part declares it.\n\
             - No `tile` header: image on each instance's main face and faces shaped like it, other faces plain `edge=\"#hex\"`; `layout=\"all\"|\"top,sides\"`; .ftex reading `face` = all faces.\n\
             - Other kwargs set .ftex params: number/string (\"#rrggbb\", text)/literal (r,g,b) = constant; [list] = per instance ((r,g,b) items = colors): `tint=[\"#111\",\"#b00\"], label=[0,32,15]`. `color=(r,g,b)|[...]` = .ftex input `color`. Reserved: r m a faces tag.\n\
             - Instance k (id k+1) takes list[k % len]; ids = order of at=[...] points, array()/radial() copies, `add/union([...])` items (row-major). Else: connected parts sorted by order= (\"angle\"|\"x\"|\"-y\"|\"xz\"…).\n\
             .ftex (full: `sculta tex --spec`): `size 1024 tile`; `param wear = 0.5 [0..1]`; `param tint = #c0392b`; `v = expr`; inputs uv pos face aspect color; outputs base rough metal height; fns rgb mix smoothstep noise fbm voronoi warp wood weave bricks stripes rand pick text sel grad; shapes circle rect ellipse poly star seg bez textd smin rot radial -> fill stroke bevel glow.\n\
             Ex: `mat(\"oak\", tex=\"size 512 tile; base = rgb(0.5,0.33,0.16)*(0.7+0.6*fbm(pos*vec(2,40)))\", tile=0.6)`"
        ),
        // Served in full by `tex` builds (sculta-mcp, `sculta spec`), which hold the .ftex reference.
        "tex-more" => Ok("Sculta-Pipe // .ftex details (shapes, text, placement on parts): needs a build with feature `tex`."),
        "tex-mesh" => Ok("Sculta-Pipe // .ftex on the mesh (mesh inputs, low poly, look headers, layers, export settings): needs a build with feature `tex`."),
        "tex-nature" => Ok("Sculta-Pipe // .ftex recipes for natural materials (leather, rock, bark, marble, sand, grass): needs a build with feature `tex`."),
        "start" | "example" => Ok(
            "Sculta-Pipe // Worked example (table + bowl with handle), runs as is:\n\
             oak.ftex:  size 512 tile ; param tint = #a8784a ; w = wood(pos*4, rings=24, pores=80) ; base = mix(tint, tint*0.6, 0.7*smoothstep(0.35, 0.95, w.ring)) * (1 - 0.3*w.pore) ; rough = 0.55   (one statement per line)\n\
             table.sculta:\n\
             H = 0.45\n\
             top = box(0.6, 0.4, 0.03, z0=H-0.03) | bevel(top_rim, 0.004) | mat(\"oak\", tex=\"oak.ftex\", tile=0.6, along=\"long\")\n\
             legs = box(0.04, 0.04, H-0.03, z0=0, at=[(0.26,0.16,0), (-0.26,0.16,0), (0.26,-0.16,0), (-0.26,-0.16,0)]) | mat(\"oak\")\n\
             bowl = revolve([(0.06,0), (0.09,0.07), (0.085,0.07), (0.055,0.006), (0,0.006), (0,0), (0.06,0)], segs=48) | move(0,0,H) | mat(\"glaze\", color=(0.9,0.9,0.86), roughness=0.2)\n\
             handle = arc_tube(center=(0,0,0), rx=0.03, rz=0.03, start=-90, end=90, r=0.006) | move(0.085,0,H+0.035) | mat(\"glaze\")\n\
             Run: `sculta tex oak.ftex --check` then `sculta eval --strict --scene --out table.glb --render v.png --view iso table.sculta` (one call: export + preview; WARN floating = a part rests on nothing; `--verdict` = one JSON line). While iterating add `--draft` (textures <=512 px, ~10x faster bake); drop it for the final GLB.\n\
             Soft shapes (cushion, club chair body, barrel): `seat = box(0.5,0.5,0.12, z0=0.4) | bevel(all,0.03,segs=2) | bulge(0.03)`; tapered branch or root: `tube([...], r=[0.06,0.03], smooth=true)`.\n\
             Round objects: revolve a half-profile, not cyl: bottle `revolve([(0,0),(0.037,0),(0.037,0.18),(0.022,0.24),(0.017,0.26),(0.017,0.305),(0,0.305)], segs=16, round=0.008)` (round= keeps straight sides, smooth=true makes a blob); WC bowl `revolve([(0,0),(0.12,0),(0.11,0.18),(0.19,0.36),(0.19,0.4),(0.15,0.4),(0.07,0.24),(0,0.23)], segs=24, round=0.02) | scale(1,1.3,1)` (profile dips back to the axis = bowl), seat `torus(0.17,0.018) | scale(1,1.3,1) | move(0,0,0.415)`; bath `box(1.6,0.72,0.55, z0=0) | bevel(vertical,0.28,segs=4) | shell(0.06)`.\n\
             Car body (side profiles in x,z, extruded across y): `body = union([extrude2d([(-2.1,0.3),(2.1,0.3),(2.15,0.55),(2.05,0.88),(-2.1,0.92),(-2.15,0.6)], -0.85, 0.85, round=0.12) | bevel(outer_rim,0.1,segs=3), extrude2d([(1.0,0.8),(0.45,1.38),(-1.15,1.4),(-1.65,0.8)], -0.72, 0.72, round=0.12) | bevel(outer_rim,0.07,segs=3)]) | rot(90,0,0) | cut(cyl(0.4,2,axis=y,segs=16), at=[(1.35,0,0.32),(-1.35,0,0.32)])` (cabin narrower; bevel rims before rot: rim selectors follow world z).\n\
             Pitfalls: prims are centred (use z0= to stand on a height); revolve wall = closed list (last point = first); `_name` = helper, not exported; texture colour params are `#rrggbb` without a [range]; wpos in .ftex is world metres."
        ),
        "lang" => Ok(
            "Sculta-Pipe // Language (values, loops, logic):\n\
             - Loops: `[e for x in range(a, b, step) for (u, v) in pts if c]` — clauses nest left to right (later ones may use earlier variables); iterate `range(...)` or any list; `(a, b)` or `a, b` unpacks tuples (one level); `if` filters. Limits: 2048 items per clause, 65536 iterations per script, 16 clauses.\n\
             - Other limits (errors past them): 16384 def calls per script, def recursion 16, 512 meshes per `union/add/group([...])` and per `at=[...]`, 1024 points per `tube`/`sweep` path (256 for `deform(\"curve\")`), sphere rings ≤48 (clamped), 4096 statements, 200000 faces per part, 64 characters per `text3d`, expression nesting 128. `lint --report-disjoint` checks at most 32768 part pairs (other lints 4096).\n\
             - Logic: `== != < <= > >=` (chain: `0 < x <= 1`), `x in xs`, `x not in xs`, `and or not` (right side skipped when the left decides), `a if c else b` (lazy: only the chosen branch runs, so a recursive def can stop).\n\
             - Macros: `def f(m, d=1) = m | move(0, 0, d)`; call `f(box(1,1,1), 2)` or pipe `box(1,1,1) | f(2)` (piped value is the first argument). Recursion depth 16. Block form with locals: `def pied(x, h=0.4):` then lines `r = 0.02` (`let` optional) and a last `return cyl(r, h, z0=0) | move(x, 0, 0)` (or on one line: `def f(w): t = 0.03; return box(w, w, t)`); locals vanish after the call, the block runs until its `return` line. `let x = 1` at top level is `x = 1`.\n\
             - Lists: `xs[i]` (no space before `[`; negative from the end), `xs[a:b:step]`, `len concat(a, b) sum rev range(n) linspace(a, b, n) enumerate(xs) zip(a, b) min max` (`+` joins lists too).\n\
             - Text: `\"N\" + str(7)`, `len(s)`, `s[0]`.\n\
             - Session: `checkpoint(\"a\")` / `rollback(\"a\")` save and restore the scene, `undo()` drops the last change.\n\
             - Math: `+ - * / // % **` (`//` floors; at the start of a line it opens a comment) (`%` takes the divisor's sign as in Python, `-2**2 == -4`), `sqrt sin cos tan asin acos atan atan2 abs deg rad floor ceil round min max clamp(x, lo, hi) pow(b, e) rand(i, seed) lerp(a, b, t) smoothstep(e0, e1, x) sign exp log(x[, base]) hypot pi`; a def cannot reuse these names (it can reuse `len`, `sum`, …), `min(xs)` takes a list.\n\
             - Meshes from lists: `union([m1, m2])` / `add([...])` / `group([...])` (no base part), `m | add([...])`, `m | cut([...])`.\n\
             - Example: `ROUGE = [1, 3, 5]` then `rouge = union([box(1,1,1) | move(2 * i, 0, 0) for i in range(37) if i in ROUGE])`.",
        ),
        "stdlib" | "lib" | "library" | "hardware" | "macros" | "idioms" => Ok(
            "Sculta-Pipe // Lazy Industrial-Design Standard Library (copy-paste `def` macros; all strict-watertight):\n\
             # 1. Counterbored fastener cutter (extends +/-eps to avoid coplanar caps):\n\
             def cbore_hole(r_thru, r_head, depth_head, h_total, eps=0.5) = cyl(r_thru, h_total + 2*eps, z0=-eps) | add(cyl(r_head, depth_head + 2*eps, z0=h_total - depth_head))\n\
             # 2. Heat-set threaded insert boss (e.g. M3: r_od=4.0, r_insert=2.0, h=8, depth_insert=5.5):\n\
             def heatset_boss(r_od, r_insert, h, depth_insert) = cyl(r_od, h, z0=0) | cut(cyl(r_insert, depth_insert + 1, z0=h - depth_insert))\n\
             # 3. Cantilever snap-fit latch (beam along +X, width w along Y, thickness+barb along +Z):\n\
             def snap_hook(len, w, t, barb, lip=1.5) = extrude2d([(0, 0), (len + lip, 0), (len + lip, t), (len, t + barb), (len, t), (0, t)], -w/2, w/2) | rot(90, 0, 0)\n\
             # 4. Right-triangular structural gusset rib (X=0..len, Z=0..h, thickness t on Y):\n\
             def gusset(len, h, t) = extrude2d([(0, 0), (len, 0), (0, h)], -t/2, t/2) | rot(90, 0, 0)\n\
             # 5. Print-in-place hinge knuckle + leaf (hinge axis along X, radial clearance `gap`):\n\
             def pip_hinge_leaf(r_pin, gap, wall, w_knuckle, l_leaf, t_leaf) = circle2d(r_pin + gap + wall) | union2d(rect2d(l_leaf, t_leaf, at=(r_pin + gap + wall*0.5 + l_leaf/2, 0))) | cut2d(circle2d(r_pin + gap)) | extrude2d(-w_knuckle/2, w_knuckle/2) | rot(0, 90, 0)\n\
             # 6. Living-hinge staggered kerf relief cut array (pass directly to `panel | cut(...)`):\n\
             def living_hinge_cuts(n_cols, pitch, slot_l, slot_w, h) = [box(slot_w, slot_l, h + 2, at=((i - (n_cols - 1)/2) * pitch, ((i % 2) - 0.5) * slot_l * 0.5, h/2)) for i in range(n_cols)]\n\
             # 7. Anti-rotation D-shaft (or D-bore cutter; flat of `flat_depth` cut off +X):\n\
             def d_shaft(r, flat_depth, h) = circle2d(r) | cut2d(rect2d(2*r, 2*r, at=(2*r - flat_depth, 0))) | extrude2d(0, h)\n\
             # 8. O-ring face/radial gland groove cutter (`z0=h - depth` with `depth + eps` for face gland):\n\
             def oring_groove(r_id, width, depth, z0=0) = pipe(r_id + width, r_id, depth, z0=z0)"
        ),
        "limits" => Ok(
            "Sculta-Pipe // Script, Geometry & Import Limits:\n\
             - Statements per eval: 4,096 default (1,024 in sculta-server); split across eval calls or use comprehensions/at=[]/inst()\n\
             - Faces per part / prototype: 200,000 max (`subsurf` levels capped at 4; `icosphere` subdiv 0..5 = 20..20,480 faces)\n\
             - Lists, `at=[...]`, and boolean batches: 512 items max per call; `range()` 2,048 (multi-tool boolean: `tools * placements <= 512`); 65,536 total comprehension steps/eval\n\
             - Patterns: `array()` / `radial()` max 256 copies (64 overlapping CSG unions); use `inst(proto, at=[...])` for larger counts\n\
             - Macros & nesting: 16 call depth, 16,384 macro calls/eval, 128 parser levels (~63 nested parens/brackets), 16 MiB string joins/eval\n\
             - Segment ranges: `bevel` segs 1..8; `revolve`/`pipe` segs 3..128; `loft` segs 8..128; `torus` segs 3..96, rings 3..48; `sphere` rings 3..48\n\
             - Imports (`load`/`load_scene`): 32 MB file size, 200,000 faces, 4,096 instances, 16,384 node visits; MCP frame limit 16 MiB"
        ),
        other => Err(format!("unknown spec topic '{other}' (valid: patterns, start, deform, curves, uv, remesh, scene, rig, stdlib, limits, organic, tex, tex-more, tex-mesh, tex-nature, lang)")),
    }
}

/// Concise reference and EBNF for Sculta-DSL (compact positional notation).
pub const SPEC_COMPACT: &str = r#"Sculta-DSL (Z-up, default meters, watertight 3D line DSL; last modified part exports):
# starts a comment.
EBNF:
  stmt := 'new' ID prim | ('add'|'sub'|'int') ID (ID|prim) ['blend' r ['voxel' h]] ['@' x y z (',' x y z)*] | mod | tx
  prim := 'box' sx sy sz [opts] | 'cyl' r h [segs] [ax] [opts] | 'cone' r0 r1 h [segs] [ax] [opts]
        | 'sph' r [opts] | 'ico' r [subdiv] [opts] | 'tor' R r [opts] | 'rev' segs r0,z0 r1,z1 ...
        | 'arc' cx cy cz rx rz a0 a1 r [segs] | 'tube' r x0,y0,z0 ... | 'ext2' z0 z1 x0,y0 ...
  opts := ('@' x y z | 'z0' z | 'ax' x|y|z | 'rot' rx ry rz)*
  mod  := 'bev' ID vertical|top_rim|bottom_rim|outer_rim|sharp|all w [segs]
        | 'shl' ID t [open|closed] | 'ext' ID top|bottom|sides d | 'ins' ID top|bottom a [d]
        | 'subdiv' ID n | 'mov'|'rot'|'scl' ID a b c | 'z0' ID z | 'mir' ID x|y|z
  tx   := 'ckpt' ID | 'rb' ID | 'undo' | 'units' m|cm|mm|um|in|ft
Notes: centered unless `@ x y z` or `z0 z`. `cyl` 6 segs vertices at k*60deg. Open `rev` profiles close to r=0. Repeat the first r,z pair for a ring. `arc` is XZ ellipse (deg)."#;

#[cfg(test)]
mod tests {
    use super::*;

    /// Every call, pipe step and value function is documented in the spec or one of its topics,
    /// apart from aliases of a documented name; the shape and edit functions agents need are at
    /// least named in the base spec (agents rarely open a topic).
    #[test]
    fn every_function_is_documented_and_the_main_ones_are_named_in_the_base_spec() {
        use pipeline::{CALL_NAMES, PIPE_OP_NAMES, VALUE_FN_NAMES};
        const ALIASES: &[&str] = &[
            "cylinder", "prism", "frustum", "hollow_cyl", "helix", "text", "import", "bspline", "facts", "unit", "remove",
            "instance", "sub", "diff", "subdiv", "translate", "rotate", "place_on", "material", "pattern_linear", "pattern_radial",
            "lod", "uv", "bake_color", "reversed",
        ];
        // maths and session helpers (topic lang) and the scene loaders (topic remesh, next to load)
        const TOPIC_ONLY: &[&str] = &[
            "load_scene", "load_solid", "load_csv", "load_json",
            // specialised builders and selectors (topics curves and scene)
            "include", "circle2d", "ellipse2d", "slot2d", "regpoly2d", "chamfer2d", "offset2d", "union2d", "intersect2d", "slide_clear",
            "grounded", "connected", "section_loops", "section_area", "volume", "decal_anchor", "anchor", "scatter", "sadd", "smooth_cut",
            "scut", "smooth_intersect", "sintersect", "offset", "intent",
            "facets", "conform", "bevel_gear", "worm", "slope", "imprint", "grid_on", "chord_tol", "size_x", "size_y", "size_z",
            "tan", "asin", "acos", "atan", "floor", "ceil", "round", "clamp", "pow", "rand", "str", "exp", "log", "hypot", "lerp",
            "sign", "smoothstep", "concat", "enumerate", "len", "linspace", "rev", "sum", "zip", "checkpoint", "rollback", "undo",
            "noise", "max", "min", "deg", "rad",
        ];
        let named = |text: &str, n: &str| {
            text.match_indices(n).any(|(i, _)| {
                let before = text[..i].chars().next_back();
                let after = text[i + n.len()..].chars().next();
                !before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.') && !after.is_some_and(|c| c.is_alphanumeric() || c == '_')
            })
        };
        let topics = ["start", "patterns", "stdlib", "limits", "deform", "curves", "uv", "remesh", "scene", "rig", "tex", "lang", "organic"];
        let all: String = std::iter::once(SPEC_PIPE.to_string()).chain(topics.iter().map(|t| spec_topic(t).expect("topic").to_string())).collect();
        let names: Vec<&str> = CALL_NAMES.iter().chain(PIPE_OP_NAMES).chain(VALUE_FN_NAMES).copied().collect();
        let undocumented: Vec<&str> = names.iter().copied().filter(|n| !ALIASES.contains(n) && !named(&all, n)).collect();
        assert!(undocumented.is_empty(), "not in the spec nor any topic: {undocumented:?}");
        let base_missing: Vec<&str> = names.iter().copied().filter(|n| !ALIASES.contains(n) && !TOPIC_ONLY.contains(n) && !named(SPEC_PIPE, n)).collect();
        assert!(base_missing.is_empty(), "not named in the base spec: {base_missing:?}");
        // the whitelist names only things that exist
        for a in ALIASES.iter().chain(TOPIC_ONLY) {
            assert!(names.contains(a), "{a} is not a function");
        }
    }

    #[test]
    fn test_bare_pipe_op_reads_as_empty_call() {
        // `| flat` alone = `| flat()`; with something after it, a clear error
        let mut a = Scene::new();
        eval_script(&mut a, Dialect::Pipe, "p = sphere(1, segs=7) | flat | move(1, 0, 0)").unwrap();
        let mut b = Scene::new();
        eval_script(&mut b, Dialect::Pipe, "p = sphere(1, segs=7) | flat() | move(1, 0, 0)").unwrap();
        let (ma, mb) = (a.get_part("p").unwrap(), b.get_part("p").unwrap());
        assert_eq!((ma.smooth_angle_deg, ma.verts.len()), (mb.smooth_angle_deg, mb.verts.len()));
        let mut c = Scene::new();
        let err = eval_script(&mut c, Dialect::Pipe, "p = box(1, 1, 1) | move 3").unwrap_err();
        assert!(err.contains("`| move(...)`"), "{err}");
        let err = eval_script(&mut c, Dialect::Pipe, "p = box(1, 1, 1) | bevel").unwrap_err();
        assert!(err.contains("missing edges"), "{err}");
    }

    #[test]
    fn test_unknown_kwargs_and_clamp_warnings() {
        let mut s = Scene::new();
        s.strict_manifold = true;
        // Unknown kwarg rejected
        let err = eval_script(&mut s, Dialect::Pipe, "p = box(1, 1, 1, foo=3)").unwrap_err();
        assert!(err.contains("unknown keyword argument 'foo'"), "err={err}");

        // Typo triggers "did you mean" suggestion
        let err2 = eval_script(&mut s, Dialect::Pipe, "p = box(1, 1, 1, widht=2)").unwrap_err();
        assert!(err2.contains("did you mean 'width'"), "err2={err2}");

        let err3 = eval_script(
            &mut s,
            Dialect::Pipe,
            "p = box(1, 1, 1) | bevel(vertical, 0.1, wdth=0.2)",
        )
        .unwrap_err();
        assert!(err3.contains("did you mean 'width'"), "err3={err3}");

        // Equal counts connect directly, so there is no resampling clamp.
        let obs = eval_script(
            &mut s,
            Dialect::Pipe,
            "p = loft([(0, [(-1,-1),(1,-1),(1,1),(-1,1)]), (2, [(-0.5,-0.5),(0.5,-0.5),(0.5,0.5),(-0.5,0.5)])], segs=200)",
        )
        .unwrap();
        assert!(obs.ok);
        assert!(obs.warnings.is_empty(), "{:?}", obs.warnings);

        // Mixed counts require resampling and must warn about the clamp.
        let obs = eval_script(
            &mut s,
            Dialect::Pipe,
            "p = loft([(0, [(-1,-1),(1,-1),(1,1),(-1,1)]), (2, [(-0.5,-0.5),(0.5,-0.5),(0,0.5)])], segs=200)",
        )
        .unwrap();
        assert!(obs.ok);
        assert!(
            obs.warnings
                .iter()
                .any(|w| w.contains("loft: segs=200 clamped to 128")),
            "expected clamp warning, got {:?}",
            obs.warnings
        );
        assert!(obs.text.contains("WARN:"));
    }

    #[test]
    fn test_units_statement_sets_scene_unit_and_exports() {
        for (dialect, script) in [
            (Dialect::Pipe, "units(\"mm\")\ncase = box(100, 50, 20)"),
            (Dialect::Pipe, "case = box(100, 50, 20)\nunits(unit=\"MM\")"),
            (Dialect::Compact, "units mm\nnew case box 100 50 20"),
        ] {
            let mut s = Scene::new();
            s.strict_manifold = true;
            let obs = eval_script(&mut s, dialect, script).unwrap();
            assert_eq!(s.unit, sculta_core::Unit::Millimeter, "script: {script}");
            assert!(obs.text.contains("unit=mm"), "obs={}", obs.text);
            let mesh = s.merged_mesh(None).unwrap();
            let step = String::from_utf8(s.export_mesh_bytes(&mesh, "step").unwrap()).unwrap();
            assert!(step.contains("SI_UNIT(.MILLI.,.METRE.)"));
            let zip = s.export_mesh_bytes(&mesh, "3mf").unwrap();
            assert!(String::from_utf8_lossy(&zip).contains("<model unit=\"millimeter\""));
        }
    }

    #[test]
    fn test_units_default_and_errors_roll_back() {
        let mut s = Scene::new();
        let obs = eval_script(&mut s, Dialect::Pipe, "p = box(1, 1, 1)").unwrap();
        assert_eq!(s.unit, sculta_core::Unit::Meter);
        assert!(
            !obs.text.contains("unit="),
            "default metre scenes omit the unit= suffix"
        );

        let err = eval_script(&mut s, Dialect::Pipe, "units(\"parsec\")").unwrap_err();
        assert!(err.contains("unknown unit 'parsec'"), "err={err}");
        assert!(eval_script(&mut s, Dialect::Pipe, "units()").is_err());
        assert!(eval_script(&mut s, Dialect::Compact, "units").is_err());

        // A later failure in the same script undoes the unit change too.
        assert!(eval_script(
            &mut s,
            Dialect::Pipe,
            "units(\"in\")\nq = box(1, 1, nope=2)"
        )
        .is_err());
        assert_eq!(s.unit, sculta_core::Unit::Meter);
    }

    #[test]
    fn test_multi_segment_general_and_seam_bevel() {
        let mut s = Scene::new();
        s.strict_manifold = true;
        let obs1 = eval_script(
            &mut s,
            Dialect::Pipe,
            "a = box(2, 2, 2) | bevel(all, 0.3, segs=1)",
        )
        .unwrap();
        assert!(obs1.ok);
        let f1 = s.get_part("a").unwrap().faces.len();

        let obs4 = eval_script(
            &mut s,
            Dialect::Pipe,
            "b = box(2, 2, 2) | bevel(all, 0.3, segs=4)\n\
             d = box(3, 3, 2) | bevel(between(top, sides), 0.2, segs=3)",
        )
        .unwrap();
        assert!(obs4.ok, "{}", obs4.text);
        assert!(
            obs4.warnings.is_empty(),
            "unexpected warnings: {:?}",
            obs4.warnings
        );
        assert!(s.get_part("b").unwrap().faces.len() > f1 * 4);

        let obs_seam = eval_script(
            &mut s,
            Dialect::Pipe,
            "c = box(4, 4, 1) | cut(cyl(0.8, 3)) | bevel(seam, 0.12, segs=3)",
        )
        .unwrap();
        assert!(obs_seam.ok, "{}", obs_seam.text);
        assert!(
            !obs_seam
                .warnings
                .iter()
                .any(|w| w.contains("fell back to 1-segment")),
            "seam bevel should emit multi-segment fillet, got {:?}",
            obs_seam.warnings
        );

        // segs > 8 still emits clamp warning cleanly
        let obs_clamp = eval_script(
            &mut s,
            Dialect::Pipe,
            "e = box(2, 2, 2) | bevel(all, 0.3, segs=12)",
        )
        .unwrap();
        assert!(
            obs_clamp
                .warnings
                .iter()
                .any(|w| w.contains("clamped to 8")),
            "expected segs clamp warning, got {:?}",
            obs_clamp.warnings
        );
        // Rounding keeps more material than the 1-segment chamfer of the same width.
        eval_script(&mut s, Dialect::Pipe, "c = box(2, 2, 2) | bevel(all, 0.3)").unwrap();
        let vol = |n: &str| sculta_core::invariants::MeshInvariants::compute(s.get_part(n).unwrap()).volume;
        assert!(vol("b") > vol("c") + 0.01, "segs=4 did not round: {} vs chamfer {}", vol("b"), vol("c"));
    }

    #[test]
    fn test_deform_curve_positional_axis() {
        let mut s = Scene::new();
        s.strict_manifold = true;
        let obs = eval_script(
            &mut s,
            Dialect::Pipe,
            "p = box(2, 0.4, 0.4) | deform(\"curve\", [(0,0,0), (1,0.3,0), (2,0,0)], \"x\")",
        )
        .unwrap();
        assert!(obs.ok, "{}", obs.text);
        let p = s.get_part("p").unwrap();
        let bb = p.aabb();
        assert!(
            bb.max.y > 0.35,
            "expected X-axis curve warp to displace in Y, got bbox={bb:?}"
        );
    }

    #[test]
    fn test_features_query_in_pipe() {
        let mut s = Scene::new();
        s.strict_manifold = true;
        let obs = eval_script(
            &mut s,
            Dialect::Pipe,
            "units(\"mm\")\n\
             plate = box(40, 20, 4) | cut(cyl(5, 10))\n\
             n = features(plate)\n",
        )
        .unwrap();
        assert!(obs.ok, "{}", obs.text);
        assert!(obs.text.contains("features(plate):"), "{}", obs.text);
        assert!(obs.text.contains("planes(6):"), "{}", obs.text);
        assert!(obs.text.contains("cylinders(1):"), "{}", obs.text);
        assert!(obs.text.contains("bore axis=+z r=5.000"), "{}", obs.text);
        assert!(obs.text.contains("unit=mm"), "{}", obs.text);
        assert_eq!(s.get_scalar("n"), Some(7.0));
    }

    #[test]
    fn test_topic_usage_hints_on_error_and_spec_discovery() {
        for op in [
            "solidify", "deform", "displace", "bezier", "nurbs", "sweep", "unwrap", "decimate", "remesh",
            "bisect", "load",
        ] {
            assert!(
                SPEC_PIPE.contains(op),
                "SPEC_PIPE should advertise topic op '{op}'"
            );
        }
        let mut s = Scene::new();
        s.strict_manifold = true;

        let e_solidify =
            eval_script(&mut s, Dialect::Pipe, "a = box(1,1,1) | solidify()").unwrap_err();
        assert!(
            e_solidify.contains("(usage: solidify(t, offset=-1.0, open_top=false))"),
            "{e_solidify}"
        );

        let e_deform = eval_script(&mut s, Dialect::Pipe, "a = box(1,1,1) | deform()").unwrap_err();
        assert!(e_deform.contains("(usage: deform("), "{e_deform}");

        let e_sweep = eval_script(&mut s, Dialect::Pipe, "a = sweep()").unwrap_err();
        assert!(
            e_sweep.contains("(usage: sweep(profile2d, path3d"),
            "{e_sweep}"
        );

        let e_bisect =
            eval_script(&mut s, Dialect::Pipe, "a = box(1,1,1) | bisect(normal=123)").unwrap_err();
        assert!(
            e_bisect.contains("(usage: bisect(normal=(0,0,1), offset=0.0, clear_inner=false))"),
            "{e_bisect}"
        );

        let e_load = eval_script(&mut s, Dialect::Pipe, "a = load()").unwrap_err();
        assert!(
            e_load.contains("(usage: load(\"path.glb|obj|stl\", yup=, union=false))"),
            "{e_load}"
        );
    }

    #[test]
    fn test_documented_limits_and_actionable_limit_errors() {
        assert!(SPEC_PIPE.contains("Limits:"), "{SPEC_PIPE}");
        let lim = spec_topic("limits").expect("limits topic");
        assert!(lim.contains("4,096") && lim.contains("200,000") && lim.contains("512"), "{lim}");

        let mut s = Scene::new();
        s.max_statements = 2;
        let e_stmt = eval_script(&mut s, Dialect::Pipe, "a=1\nb=2\nc=3").unwrap_err();
        assert!(
            e_stmt.contains("maximum statement limit (2)") && e_stmt.contains("split across multiple eval calls"),
            "{e_stmt}"
        );

        let mut s2 = Scene::new();
        let e_arr = eval_script(&mut s2, Dialect::Pipe, "p = box(1,1,1) | array(257, step=(2,0,0))").unwrap_err();
        assert!(
            e_arr.contains("exceeds limit (256)") && e_arr.contains("inst(proto, at=[...])"),
            "{e_arr}"
        );

        let e_rad = eval_script(&mut s2, Dialect::Pipe, "p = box(1,1,1) | radial(257, r=5)").unwrap_err();
        assert!(
            e_rad.contains("exceeds limit (256)") && e_rad.contains("inst(proto, at=[...], rot=[...])"),
            "{e_rad}"
        );

        s2.max_faces_per_part = 500;
        let e_sub = eval_script(&mut s2, Dialect::Pipe, "p = sphere(1, segs=16, rings=12) | subsurf(2)")
            .unwrap_err();
        assert!(
            e_sub.contains("max_faces_per_part") && e_sub.contains("Lower levels"),
            "{e_sub}"
        );
    }
}
