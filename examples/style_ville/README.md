# Small-town French set dressing, 1970s–80s (low-poly, rich surfaces)

57 game sets written by LLM agents with Sculta and a shared texture kit: rooms seen in cutaway,
shop fronts, streets, a station, a church, a canal, a campsite and more.
The style keeps simple, low-poly shapes and puts the depth in the surfaces: patterned
`.ftex` materials (wallpaper, tiles, parquet, roof tiles, cobbles), painted signs and
posters, wear and dirt decals, and contact shadows.

- `kit/` holds the shared materials and `KIT.md`, the style guide and build rules the agents
  were given (in French). `recette_*.sculta` are worked recipes (car, tree, bike, small round
  shapes).
- `decors/<name>/scene.sculta` is one set. It reads shared materials from `../../kit/`; a
  `.ftex` next to the scene is a variant made for that set only.

Build one set with the texture feature on:

```sh
cargo build --release --features tex -p sculta-cli
cd examples/style_ville/decors/salon
../../../../target/release/sculta eval --scene scene.sculta --out salon.glb
```

`--draft` bakes the textures at 512 px for a fast check.
