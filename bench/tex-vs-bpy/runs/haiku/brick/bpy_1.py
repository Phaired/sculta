"""
Procedural red brick wall, running bond, for Blender 3.0 (bpy).

Real-world dimensions (metres):
  brick        0.215 x 0.065 (length x height)
  mortar joint 0.010
  cell pitch   0.225 (x) x 0.075 (y)
  running bond: every other course shifted by half a brick length

Texture coordinates: the Texture Coordinate node's "Object" output is used,
so units are metres. A 1 m cube spans -0.5..0.5, shifted here to 0..1.
The pattern is projected along Z (front/back faces read the XY pattern).

make_material() returns a new bpy.types.Material. Shader nodes only, no images.
Principled BSDF -> Material Output, with relief from a Bump node into Normal.
"""

import bpy

# Real-world sizes in metres
BRICK_X = 0.215
BRICK_Y = 0.065
JOINT = 0.010
PITCH_X = BRICK_X + JOINT   # 0.225
PITCH_Y = BRICK_Y + JOINT   # 0.075

# Fraction of each cell occupied by the brick (rest is mortar)
FRAC_X = BRICK_X / PITCH_X
FRAC_Y = BRICK_Y / PITCH_Y

MORTAR_COLOR = (0.62, 0.61, 0.58, 1.0)   # light grey
BRICK_DARK = (0.40, 0.10, 0.06, 1.0)     # colour variation range, brick to brick
BRICK_LIGHT = (0.60, 0.22, 0.14, 1.0)


def make_material(name="RedBrick_RunningBond"):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    nt = mat.node_tree
    nodes = nt.nodes
    links = nt.links
    nodes.clear()

    def node(kind, x=0.0, y=0.0):
        n = nodes.new(kind)
        n.location = (x, y)
        return n

    def set_in(sock, value):
        if isinstance(value, bpy.types.NodeSocket):
            links.new(value, sock)
        else:
            sock.default_value = value

    def math_(op, a, b=None, x=0.0, y=0.0):
        n = node("ShaderNodeMath", x, y)
        n.operation = op
        set_in(n.inputs[0], a)
        if b is not None:
            set_in(n.inputs[1], b)
        return n.outputs[0]

    def mix_rgb(fac, col1, col2, blend="MIX", x=0.0, y=0.0):
        n = node("ShaderNodeMixRGB", x, y)
        n.blend_type = blend
        set_in(n.inputs["Fac"], fac)
        set_in(n.inputs["Color1"], col1)
        set_in(n.inputs["Color2"], col2)
        return n.outputs["Color"]

    # --- Texture coordinates (metres), shifted to 0..1 on the cube ----------
    tc = node("ShaderNodeTexCoord", -1400, 0)
    sep = node("ShaderNodeSeparateXYZ", -1200, 0)
    links.new(tc.outputs["Object"], sep.inputs[0])
    u = math_("ADD", sep.outputs["X"], 0.5, -1000, 200)
    v = math_("ADD", sep.outputs["Y"], 0.5, -1000, -200)

    # --- Course (row) and cell coordinates ---------------------------------
    vs = math_("DIVIDE", v, PITCH_Y, -800, -200)        # v in course units
    row = math_("FLOOR", vs, x=-600, y=-200)            # course index
    fy = math_("FRACTION", vs, x=-600, y=-300)          # position within course

    # running bond: odd courses shifted by half a cell
    row_half = math_("MULTIPLY", row, 0.5, -450, -200)
    row_offset = math_("FRACTION", row_half, x=-300, y=-200)

    us = math_("DIVIDE", u, PITCH_X, -800, 200)
    xs = math_("ADD", us, row_offset, -450, 200)        # cell coordinate in x
    col = math_("FLOOR", xs, x=-300, y=200)
    fx = math_("FRACTION", xs, x=-300, y=300)           # position within cell

    # --- Mortar mask: 1 in joints, 0 on brick faces ----------------------
    mort_h = math_("GREATER_THAN", fy, FRAC_Y, -100, -300)
    mort_v = math_("GREATER_THAN", fx, FRAC_X, -100, 300)
    mortar = math_("MAXIMUM", mort_h, mort_v, 100, 0)

    # --- Per-brick random value from cell indices --------------------------
    seed = math_(
        "ADD",
        math_("MULTIPLY", row, 127.1, 100, -400),
        math_("MULTIPLY", col, 311.7, 100, -500),
        300, -450,
    )
    hash_val = math_(
        "FRACTION",
        math_("MULTIPLY", math_("SINE", seed, x=450, y=-450), 43758.5453, 600, -450),
        x=750, y=-450,
    )

    # --- Surface noise for grain and subtle variation ----------------------
    noise = node("ShaderNodeTexNoise", -400, -700)
    noise.inputs["Scale"].default_value = 30.0
    noise.inputs["Detail"].default_value = 4.0
    noise.inputs["Roughness"].default_value = 0.6
    links.new(tc.outputs["Object"], noise.inputs["Vector"])
    grain = noise.outputs["Fac"]

    # --- Brick base colour: brick-to-brick variation, then grain ----------
    brick_a = mix_rgb(hash_val, BRICK_DARK, BRICK_LIGHT, x=900, y=-100)
    brick_col = mix_rgb(0.5, brick_a, grain, blend="MULTIPLY", x=1100, y=-100)

    # Final base colour: brick colour in the face, grey in the joints
    base_col = mix_rgb(mortar, brick_col, MORTAR_COLOR, x=1300, y=0)

    # --- Roughness: slightly rougher mortar, grain modulation -------------
    rough = math_(
        "ADD",
        math_("MULTIPLY", grain, 0.08, 900, -800),
        math_("ADD", math_("MULTIPLY", mortar, 0.12, 900, -900), 0.78, 1000, -900),
        1100, -800,
    )

    # --- Relief: mortar recessed, small grain bumps on the brick faces -----
    height = math_(
        "ADD",
        math_("SUBTRACT", 1.0, mortar, 900, -1000),
        math_("MULTIPLY", grain, 0.05, 900, -1100),
        1100, -1000,
    )
    bump = node("ShaderNodeBump", 1300, -1000)
    bump.inputs["Strength"].default_value = 0.3
    bump.inputs["Distance"].default_value = 0.002
    links.new(height, bump.inputs["Height"])

    # --- Shader ---------------------------------------------------------
    bsdf = node("ShaderNodeBsdfPrincipled", 1500, 0)
    bsdf.inputs["Metallic"].default_value = 0.0
    links.new(base_col, bsdf.inputs["Base Color"])
    links.new(rough, bsdf.inputs["Roughness"])
    links.new(bump.outputs["Normal"], bsdf.inputs["Normal"])

    out = node("ShaderNodeOutputMaterial", 1800, 0)
    links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])

    return mat
