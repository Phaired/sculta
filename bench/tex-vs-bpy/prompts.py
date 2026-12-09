"""Builds the generation prompt of one trial. The two tools get the same text but for
the paragraph that names the tool and its output contract."""
import json, pathlib, sys

HERE = pathlib.Path(__file__).resolve().parent
BLENDER = "5.3"  # the version the runs use; the 2026-12-09-blender3 run used 3.0
COMMON = """You are writing a procedural material for a 3D asset pipeline.

Material: {desc}
The sample object is a 1 m cube; sizes in the description are real-world.

{tool}

Write the file with the Write tool at {out}. Do not run any command, do not test it,
and read no file other than those named here. Then reply with the single word: done"""

TOOLS = {
    "ftex": """Tool: Sculta .ftex, a procedural texture language. Its reference is {spec}: read it first.
Write one .ftex file. It is applied with mat(tex="file.ftex", tile=1), so one texture tile
covers 1 m x 1 m of surface. Use the header `size 1024 tile`. The bake makes the base colour,
roughness/metal and a normal map from `height`.""",
    "bpy": """Tool: Blender {blender} Python API (bpy). Write a Python script that defines make_material(),
which returns a new bpy.types.Material whose node tree builds this material procedurally
(shader nodes only, no image files; a Principled BSDF into the Material Output, relief through
a Bump node into its Normal input). A harness assigns it to the cube, bakes base colour,
roughness, metallic and normal to 1024 px images and exports a glTF. Object texture
coordinates are in metres.""",
}


def prompt(material: str, tool: str, out: str) -> str:
    desc = json.loads((HERE / "materials.json").read_text())[material]
    t = TOOLS[tool].format(spec=HERE / "ftex_spec.md", blender=BLENDER)
    return COMMON.format(desc=desc, tool=t, out=out)


if __name__ == "__main__":
    print(prompt(*sys.argv[1:4]))
