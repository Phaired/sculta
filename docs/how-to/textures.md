# Procedural textures (`.ftex`)

Prompt, compact `.ftex` (a few lines), textured GLB. One material can drive many instances, each with its own variant. Opt-in: the default `sculta` binary has no texture engine.

## Build

```sh
cargo build --release -p sculta-cli --features tex     # sculta
cargo build --release -p sculta-mcp --features tex     # sculta-mcp (optional)
```

Without the feature, `tex=` is accepted but ignored: one warning (`tex= ignored: built without feature "tex"`) and the flat `color=` is exported. The npm/WASM package does not bake textures.

## Use in a script

```
units("mm")
plank = box(600, 90, 20) | mat("oak", tex="oak.ftex", seed=3, tile=600)
felt  = box(900, 500, 3) | mat("felt", tex="size 512 tile\nbase = rgb(0.05,0.35,0.12)*(0.8+0.4*fbm(pos*40))", tile=100)
```

```sh
sculta eval --strict --out scene.glb --render scene.png --scene script.sculta
```

- `tex=` is a path to a `.ftex` (relative to the script's directory, or the cwd for stdin) or an inline source. A string containing `=` is inline; `\n` or `;` separate lines.
- `tile=` is the length of one texture tile in **script units** (after `units()`), default 0.5 m. Only for `.ftex` with the `tile` header. A `.ftex` without `tile` (labels, decals) is stretched over each face of each instance.
- `seed=` (default 1), `variants=` (seed variants spread over instances), `size=` (px, 16..8192, overrides the `.ftex` header), `order=` (see below).
- UVs are automatic: metric, upright, never mirrored. Explicit `unwrap()` UVs are kept.
- Output: `.glb` gets baked base colour (JPEG), ORM and normal maps (PNG) plus tangents. `--render` and MCP `export` PNG previews are textured too. `--no-fs` forbids reading `.ftex` files (inline only).
- Other formats (`.step`, `.3mf`, `.stl`, `.obj`) carry the flat `color=` of the material: set it close to the texture's mean colour. (`sculta_tex::average_color` exists but is not wired to these exporters yet.)

## Per-instance parameters

Any `mat()` kwarg that is not a regular material kwarg (`color`, `roughness`, ...) sets a `.ftex` `param`. A scalar is constant; a list gives one value per instance (element `k % len`). Strings may be `"#rrggbb"`, a colour name, or text; `(r,g,b)` items in a list become colours.

```
cap = box(8, 8, 3) | add(box(8, 8, 3), at=[(i*10, 0, 0) for i in range(3)])
  | mat("cap", tex="cap.ftex", tile=8, teinte=["#1a1a1a", "#b3121b"], label=[0, 32, 15], usure=0.4)
```

(`cap.ftex` declares `param teinte = #888888`, `param label = "0"`, `param usure = 0.5 [0..1]`.) Instances with identical values share one rendered variant.

### How instance ids are assigned

Copies made by these ops get ids 1..n in their given order (instance k uses list element `(k-1) % len`):

- `add(shape, at=[...])` and `at=[...]` on primitives
- `array(n, step)` / `pattern_linear`
- `radial(n, ...)` / `pattern_radial`

Nested copies are numbered row-major (outer index major). Ids survive booleans, bevel, shell, subsurf, transforms and merges; cut/intersect tools do not leak their ids onto the result.

Faces with no id (a single solid, or several separate solids): connected components, numbered by `order=`: default x then y then z; `"x"`, `"-x"`, `"y"`, `"z"`, `"xz"` (last axis is the major key), or `"angle"` (counter-clockwise from +X seen from above, `"-angle"` clockwise). Axes are script axes (Z-up).

## Author a texture

```sh
sculta tex oak.ftex --check                          # compile only; errors carry the line
sculta tex oak.ftex --seeds 1..4 --out dir           # dir/s01/{base,orm,normal}.png + dir/contact.png
sculta tex oak.ftex --seeds 1,4,7 --size 512 --set usure=0.8
sculta tex --spec                                    # full .ftex language reference
```

`--seeds` takes `a..b` or a comma list (default `1`), `--out` defaults to `./out`, `--size` is 16..8192, `--set name=value` is repeatable. Language reference: [`crates/sculta-tex/SPEC.md`](../../crates/sculta-tex/SPEC.md).

## MCP and spec topics

`inspect({ topic: "tex" })` returns the `mat(tex=...)` syntax and, in a `tex` build, the full `.ftex` reference (0 base-prompt tokens). `export` to `.glb` bakes in place and reports `tex: N material baked`; `.png` is a textured preview. CLI: `sculta spec --topic tex`. `.ftex` paths in MCP resolve against the server's cwd.

## Related

- [Reference: Language, units, and formats](../reference/language-and-formats.md)
- [Design notes](../../contribute/sculta-tex.md)
