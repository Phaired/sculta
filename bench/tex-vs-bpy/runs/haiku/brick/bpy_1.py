"""Procedural red brick wall, running bond, for Blender 5.3 (bpy).

Real-world dimensions (metres):
  brick  0.215 x 0.065
  mortar joint 0.010 (light grey, recessed)
  period  x = 0.225, y = 0.075
Running bond: every course is offset by half a brick.

Coordinates: the pattern is computed from the object-space position in metres.
The sample cube is 1 m, so its object coordinates run from -0.5 to 0.5 and are
shifted by +0.5 to 0..1 m. X is used for the horizontal axis and Z for the
vertical axis (planar projection).

Each brick gets its own colour from a hash of its (column, row) cell index,
so colour varies from brick to brick.

Output: Principled BSDF -> Material Output, with a Bump node (height from the
brick mask plus fine grain) driving the BSDF Normal input.
"""

import bpy

BRICK_W = 0.215
BRICK_H = 0.065
MORTAR = 0.010
PERIOD_X = BRICK_W + MORTAR      # 0.225 m
PERIOD_Y = BRICK_H + MORTAR      # 0.075 m
HALF_OFFSET = PERIOD_X * 0.5     # running bond offset per course

MORTAR_RGBA = (0.60, 0.60, 0.57, 1.0)   # light grey mortar

# Brick colour ramp, indexed by a per-brick random value in [0, 1].
BRICK_STOPS = [
    (0.00, (0.40, 0.07, 0.04, 1.0)),
    (0.50, (0.58, 0.15, 0.08, 1.0)),
    (1.00, (0.48, 0.10, 0.05, 1.0)),
]


def make_material(name="Brick_RunningBond_Red"):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    nt = mat.node_tree
    nodes = nt.nodes
    links = nt.links
    nodes.clear()

    out = nodes.new("ShaderNodeOutputMaterial")
    out.location = (1200, 0)
    bsdf = nodes.new("ShaderNodeBsdfPrincipled")
    bsdf.location = (900, 0)
    links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])
    bsdf.inputs["Metallic"].default_value = 0.0

    def link_or_set(node, idx, val):
        if isinstance(val, bpy.types.NodeSocket):
            links.new(val, node.inputs[idx])
        elif val is not None:
            node.inputs[idx].default_value = val

    def math(op, a=None, b=None, c=None, clamp=False):
        n = nodes.new("ShaderNodeMath")
        n.operation = op
        n.use_clamp = clamp
        link_or_set(n, 0, a)
        link_or_set(n, 1, b)
        link_or_set(n, 2, c)
        return n.outputs[0]

    # Object-space position in metres, shifted to 0..1 m.
    tc = nodes.new("ShaderNodeTexCoord")
    tc.location = (-1400, 0)
    sep = nodes.new("ShaderNodeSeparateXYZ")
    sep.location = (-1200, 0)
    links.new(tc.outputs["Object"], sep.inputs[0])
    x = math("ADD", sep.outputs["X"], 0.5)
    v = math("ADD", sep.outputs["Z"], 0.5)

    # Course (row) index and running-bond offset.
    row_f = math("DIVIDE", v, PERIOD_Y)
    row = math("FLOOR", row_f)
    x_off = math("ADD", x, math("MULTIPLY", row, HALF_OFFSET))

    # Brick column index and position inside the cell.
    q = math("DIVIDE", x_off, PERIOD_X)
    col = math("FLOOR", q)
    fx = math("FRACT", q)
    fy = math("FRACT", row_f)

    # Mortar where the local position falls in the joint strip.
    gx = math("GREATER_THAN", fx, BRICK_W / PERIOD_X)
    gy = math("GREATER_THAN", fy, BRICK_H / PERIOD_Y)
    mortar = math("MAXIMUM", gx, gy)
    brick = math("SUBTRACT", 1.0, mortar)   # 1 on brick, 0 on mortar

    def rand(ka, kb):
        # Hash fract(sin(a*col + b*row) * 43758.5453) built from Math nodes.
        s = math("SINE", math("ADD", math("MULTIPLY", col, ka),
                              math("MULTIPLY", row, kb)))
        return math("FRACT", math("MULTIPLY", s, 43758.5453))

    # Per-brick colour.
    ramp = nodes.new("ShaderNodeValToRGB")
    ramp.location = (-300, 200)
    elems = ramp.color_ramp.elements
    while len(elems) < len(BRICK_STOPS):
        elems.new(0.0)
    for elem, (pos, rgba) in zip(elems, BRICK_STOPS):
        elem.position = pos
        elem.color = rgba
    link_or_set(ramp, 0, rand(12.9898, 78.233))

    # Colour: mortar where brick mask is 0, brick colour where it is 1.
    mix = nodes.new("ShaderNodeMix")
    mix.location = (300, 200)
    mix.data_type = "RGBA"
    rgba_in = [s for s in mix.inputs if s.type == "RGBA"]
    rgba_out = [s for s in mix.outputs if s.type == "RGBA"][0]
    rgba_in[0].default_value = MORTAR_RGBA
    links.new(ramp.outputs["Color"], rgba_in[1])
    link_or_set(mix, 0, brick)
    links.new(rgba_out, bsdf.inputs["Base Color"])

    # Fine grain noise (about 2.5 cm features).
    noise = nodes.new("ShaderNodeTexNoise")
    noise.location = (-300, -400)
    noise.inputs["Scale"].default_value = 40.0
    noise.inputs["Detail"].default_value = 6.0
    links.new(tc.outputs["Object"], noise.inputs["Vector"])
    grain = noise.outputs["Fac"]

    # Roughness: brick about 0.87, mortar about 0.95, plus grain.
    rough = math("ADD", math("MULTIPLY", brick, -0.08), 0.95)
    rough = math("ADD", rough, math("MULTIPLY", grain, 0.04), clamp=True)
    link_or_set(bsdf, 0, None)
    bsdf.inputs["Roughness"].default_value = 0.9
    links.new(rough, bsdf.inputs["Roughness"])

    # Relief: joints are recessed; grain adds fine surface detail.
    height = math("ADD", brick, math("MULTIPLY", grain, 0.05))
    bump = nodes.new("ShaderNodeBump")
    bump.location = (600, -300)
    bump.inputs["Strength"].default_value = 0.6
    bump.inputs["Distance"].default_value = 0.002
    links.new(height, bump.inputs["Height"])
    links.new(bump.outputs["Normal"], bsdf.inputs["Normal"])

    return mat
