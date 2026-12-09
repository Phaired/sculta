"""Blender side of the benchmark: runs a generated script, bakes its material to images and
exports a textured GLB, the same outputs `sculta eval` gives for a .ftex.

    blender -b --factory-startup --python harness_bpy.py -- material.py out.glb

The material must come from make_material(); everything after (UVs, bake, export) is ours,
so the generated script only has to describe the material."""
import sys
import runpy

import bpy

src, out = sys.argv[sys.argv.index("--") + 1:][:2]
SIZE = 1024

# a 1 m cube with Blender's default UV layout
for o in list(bpy.data.objects):
    bpy.data.objects.remove(o, do_unlink=True)
bpy.ops.mesh.primitive_cube_add(size=1.0)
cube = bpy.context.active_object

mat = runpy.run_path(src)["make_material"]()
if not isinstance(mat, bpy.types.Material) or not mat.use_nodes:
    raise SystemExit("make_material() did not return a node material")
cube.data.materials.clear()
cube.data.materials.append(mat)

scene = bpy.context.scene
scene.render.engine = "CYCLES"
scene.cycles.device = "CPU"
scene.cycles.samples = 4
scene.render.bake.margin = 4

nodes, links = mat.node_tree.nodes, mat.node_tree.links
bsdf = next((n for n in nodes if n.type == "BSDF_PRINCIPLED"), None)
output = next((n for n in nodes if n.type == "OUTPUT_MATERIAL" and n.is_active_output), None)
if bsdf is None or output is None:
    raise SystemExit("no Principled BSDF or no active Material Output")
surface_from = output.inputs["Surface"].links[0].from_socket if output.inputs["Surface"].links else None


def image(name, non_color):
    img = bpy.data.images.new(name, SIZE, SIZE, alpha=False)
    img.colorspace_settings.name = "Non-Color" if non_color else "sRGB"
    return img


def bake_target(img):
    node = nodes.new("ShaderNodeTexImage")
    node.image = img
    for n in nodes:
        n.select = False
    node.select = True
    nodes.active = node
    return node


def bake_input(socket_name, img):
    """Bakes what feeds one Principled input, through a temporary emission shader."""
    sock = bsdf.inputs[socket_name]
    emit = nodes.new("ShaderNodeEmission")
    if sock.links:
        links.new(sock.links[0].from_socket, emit.inputs["Color"])
    else:
        v = sock.default_value
        emit.inputs["Color"].default_value = tuple(v) if hasattr(v, "__len__") else (v, v, v, 1.0)
    links.new(emit.outputs["Emission"], output.inputs["Surface"])
    target = bake_target(img)
    bpy.ops.object.bake(type="EMIT")
    nodes.remove(target)
    nodes.remove(emit)


maps = {
    "base": image("base", False),
    "rough": image("rough", True),
    "metal": image("metal", True),
    "normal": image("normal", True),
}
bake_input("Base Color", maps["base"])
bake_input("Roughness", maps["rough"])
bake_input("Metallic", maps["metal"])
if surface_from is not None:
    links.new(surface_from, output.inputs["Surface"])
target = bake_target(maps["normal"])
bpy.ops.object.bake(type="NORMAL", normal_space="TANGENT")
nodes.remove(target)

# export material: the baked images on a plain Principled BSDF
baked = bpy.data.materials.new(mat.name + "_baked")
baked.use_nodes = True
bn, bl = baked.node_tree.nodes, baked.node_tree.links
p = next(n for n in bn if n.type == "BSDF_PRINCIPLED")


def tex(img):
    n = bn.new("ShaderNodeTexImage")
    n.image = img
    return n


bl.new(tex(maps["base"]).outputs["Color"], p.inputs["Base Color"])
for key, sock in (("rough", "Roughness"), ("metal", "Metallic")):
    # Separate Color since Blender 3.3, Separate RGB before
    sep = bn.new("ShaderNodeSeparateColor" if hasattr(bpy.types, "ShaderNodeSeparateColor") else "ShaderNodeSeparateRGB")
    bl.new(tex(maps[key]).outputs["Color"], sep.inputs[0])
    bl.new(sep.outputs[0], p.inputs[sock])
nm = bn.new("ShaderNodeNormalMap")
bl.new(tex(maps["normal"]).outputs["Color"], nm.inputs["Color"])
bl.new(nm.outputs["Normal"], p.inputs["Normal"])
cube.data.materials.clear()
cube.data.materials.append(baked)

bpy.ops.export_scene.gltf(filepath=out, export_format="GLB", export_tangents=True)
