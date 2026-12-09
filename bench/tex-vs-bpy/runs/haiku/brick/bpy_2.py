"""Procedural red brick wall, running bond, for Blender 5.3 (bpy).

Real-world sizes (metres):
  brick  0.215 x 0.065
  joint  0.010 (light grey, recessed)
Texture coordinates: Object space (metres; the sample object is a 1 m cube).
The wall plane is taken as X (horizontal) / Z (vertical).

make_material() returns a bpy.types.Material whose node tree is fully
procedural (no image files): Principled BSDF -> Material Output, with the
relief driven through a Bump node into the Normal input.
"""

import bpy

BRICK_W = 0.215
BRICK_H = 0.065
JOINT = 0.010
PITCH_U = BRICK_W + JOINT   # 0.225 m: one brick plus one joint, horizontally
PITCH_V = BRICK_H + JOINT   # 0.075 m: one course including its joint

MORTAR_COLOUR = (0.56, 0.55, 0.53, 1.0)   # light grey mortar
BRICK_DARK = (0.34, 0.085, 0.055, 1.0)    # per-brick colour range, dark end
BRICK_LIGHT = (0.60, 0.20, 0.13, 1.0)     # per-brick colour range, light end

ROUGH_BRICK = 0.72
ROUGH_MORTAR = 0.92

NOISE_SCALE = 60.0       # surface grain, roughly 1.7 cm features
BUMP_STRENGTH = 0.35     # tune against the 1024 px normal bake
BUMP_DISTANCE = 0.005


def _math(nodes, links, op, a, b=None):
    """Add a Math node; a and b are sockets or float constants."""
    n = nodes.new("ShaderNodeMath")
    n.operation = op
    for i, v in enumerate((a, b)):
        if v is None:
            continue
        if isinstance(v, bpy.types.NodeSocket):
            links.new(v, n.inputs[i])
        else:
            n.inputs[i].default_value = float(v)
    return n.outputs[0]


def _mix(nodes, links, fac, a, b, kind):
    """Add a Mix node (kind 'FLOAT' or 'RGBA'); a and b are sockets or constants."""
    m = nodes.new("ShaderNodeMix")
    m.data_type = kind
    fac_in = [s for s in m.inputs if s.name == "Factor" and s.type == "VALUE"][0]
    links.new(fac, fac_in)
    if kind == "RGBA":
        in_a = [s for s in m.inputs if s.name == "A" and s.type == "RGBA"][0]
        in_b = [s for s in m.inputs if s.name == "B" and s.type == "RGBA"][0]
        out = [s for s in m.outputs if s.type == "RGBA"][0]
    else:
        in_a = [s for s in m.inputs if s.name == "A" and s.type == "VALUE"][0]
        in_b = [s for s in m.inputs if s.name == "B" and s.type == "VALUE"][0]
        out = [s for s in m.outputs if s.type == "VALUE"][0]
    for sock, val in ((in_a, a), (in_b, b)):
        if isinstance(val, bpy.types.NodeSocket):
            links.new(val, sock)
        else:
            sock.default_value = val
    return out


def make_material(name="Brick_Red_Running_Bond"):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    nodes = mat.node_tree.nodes
    links = mat.node_tree.links
    for n in list(nodes):
        nodes.remove(n)

    out = nodes.new("ShaderNodeOutputMaterial")
    bsdf = nodes.new("ShaderNodeBsdfPrincipled")
    bsdf.inputs["Metallic"].default_value = 0.0
    links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])

    # Wall-plane coordinates in metres, shifted to be positive.
    tc = nodes.new("ShaderNodeTexCoord")
    sep = nodes.new("ShaderNodeSeparateXYZ")
    links.new(tc.outputs["Object"], sep.inputs["Vector"])
    u = _math(nodes, links, "ADD", sep.outputs["X"], 0.5)
    v = _math(nodes, links, "ADD", sep.outputs["Z"], 0.5)

    # Course index and running-bond offset (half a brick on odd courses).
    row_f = _math(nodes, links, "DIVIDE", v, PITCH_V)
    row = _math(nodes, links, "FLOOR", row_f)
    odd = _math(nodes, links, "FRACT", _math(nodes, links, "MULTIPLY", row, 0.5))
    offset = _math(nodes, links, "MULTIPLY", odd, PITCH_U)   # 0 or 0.1125 m
    ua = _math(nodes, links, "ADD", u, offset)

    # Cell coordinates and position inside the cell.
    cu = _math(nodes, links, "DIVIDE", ua, PITCH_U)
    col = _math(nodes, links, "FLOOR", cu)
    fu = _math(nodes, links, "FRACT", cu)
    fv = _math(nodes, links, "FRACT", row_f)

    # Joint mask: 1 inside the 1 cm mortar strip on the right/top of each brick.
    mortar_u = _math(nodes, links, "GREATER_THAN", fu, BRICK_W / PITCH_U)
    mortar_v = _math(nodes, links, "GREATER_THAN", fv, BRICK_H / PITCH_V)
    mortar = _math(nodes, links, "MAXIMUM", mortar_u, mortar_v)

    # Per-brick random value from a hash of the cell id.
    s = _math(
        nodes, links, "ADD",
        _math(nodes, links, "MULTIPLY", col, 12.9898),
        _math(nodes, links, "MULTIPLY", row, 78.233),
    )
    rnd = _math(
        nodes, links, "FRACT",
        _math(nodes, links, "MULTIPLY", _math(nodes, links, "SINE", s), 43758.5453),
    )

    # Brick colour varies from brick to brick.
    ramp = nodes.new("ShaderNodeValToRGB")
    ramp.color_ramp.elements[0].position = 0.0
    ramp.color_ramp.elements[0].color = BRICK_DARK
    ramp.color_ramp.elements[1].position = 1.0
    ramp.color_ramp.elements[1].color = BRICK_LIGHT
    links.new(rnd, ramp.inputs["Fac"])
    brick_col = ramp.outputs["Color"]

    # Fine surface grain, used for roughness-independent relief only.
    noise = nodes.new("ShaderNodeTexNoise")
    noise.inputs["Scale"].default_value = NOISE_SCALE
    noise.inputs["Detail"].default_value = 4.0
    links.new(tc.outputs["Object"], noise.inputs["Vector"])
    noise_fac = noise.outputs["Fac"]

    # Surface inputs of the Principled BSDF.
    base = _mix(nodes, links, mortar, brick_col, MORTAR_COLOUR, "RGBA")
    rough = _mix(nodes, links, mortar, ROUGH_BRICK, ROUGH_MORTAR, "FLOAT")
    links.new(base, bsdf.inputs["Base Color"])
    links.new(rough, bsdf.inputs["Roughness"])

    # Relief: joints are recessed below the brick faces, plus light grain.
    height = _math(
        nodes, links, "ADD",
        _math(nodes, links, "SUBTRACT", 1.0, mortar),
        _math(nodes, links, "MULTIPLY", noise_fac, 0.03),
    )
    bump = nodes.new("ShaderNodeBump")
    bump.inputs["Strength"].default_value = BUMP_STRENGTH
    bump.inputs["Distance"].default_value = BUMP_DISTANCE
    links.new(height, bump.inputs["Height"])
    links.new(bump.outputs["Normal"], bsdf.inputs["Normal"])

    return mat
