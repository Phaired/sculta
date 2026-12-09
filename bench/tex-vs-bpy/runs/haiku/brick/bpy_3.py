"""Procedural red brick wall, running bond, for Blender 5.3.

Real-world sizes (metres): brick 0.215 x 0.065, mortar joint 0.010.
Pattern pitch: horizontal 0.225 (brick + joint), vertical 0.075 (course + joint).
Running bond: every course is offset by half a brick pitch (0.1125).
Coordinates come from the Object texture coordinate (metres, cube is 1 m).
The wall is projected along the object Y axis (X = horizontal, Z = vertical).

Shader nodes only, no image files.
"""

import bpy

BRICK_W = 0.215
BRICK_H = 0.065
JOINT = 0.010
PITCH_X = BRICK_W + JOINT   # 0.225
PITCH_Z = BRICK_H + JOINT   # 0.075
HALF_OFFSET = 0.5 * PITCH_X  # 0.1125

BRICK_DARK = (0.40, 0.10, 0.07, 1.0)
BRICK_LIGHT = (0.62, 0.22, 0.14, 1.0)
MORTAR_COLOUR = (0.60, 0.59, 0.56, 1.0)


def make_material():
    mat = bpy.data.materials.new("RedBrick_RunningBond")
    mat.use_nodes = True
    nt = mat.node_tree
    nodes = nt.nodes
    links = nt.links
    nodes.clear()

    def set_or_link(sock, val):
        if isinstance(val, bpy.types.NodeSocket):
            links.new(val, sock)
        else:
            sock.default_value = val

    def math(op, a, b=0.0, c=0.0):
        n = nodes.new("ShaderNodeMath")
        n.operation = op
        set_or_link(n.inputs[0], a)
        set_or_link(n.inputs[1], b)
        set_or_link(n.inputs[2], c)
        return n.outputs[0]

    def mix_rgba(fac, a, b, blend="MIX"):
        n = nodes.new("ShaderNodeMix")
        n.data_type = "RGBA"
        n.blend_type = blend
        n.clamp_factor = True
        set_or_link(n.inputs[0], fac)   # uniform factor
        set_or_link(n.inputs[6], a)     # A colour
        set_or_link(n.inputs[7], b)     # B colour
        return n.outputs[2]             # Result colour

    # Texture coordinates in metres (object space).
    tc = nodes.new("ShaderNodeTexCoord")
    obj = tc.outputs["Object"]
    sep = nodes.new("ShaderNodeSeparateXYZ")
    links.new(obj, sep.inputs["Vector"])
    x = sep.outputs["X"]
    z = sep.outputs["Z"]

    # Course (row) index and running-bond offset.
    row = math("FLOOR", math("DIVIDE", z, PITCH_Z))
    parity = math("FLOORED_MODULO", row, 2.0)
    xo = math("MULTIPLY_ADD", parity, HALF_OFFSET, x)

    # Position inside the brick cell.
    lx = math("FLOORED_MODULO", xo, PITCH_X)
    lz = math("FLOORED_MODULO", z, PITCH_Z)

    # Mortar mask: 1 in the joints (right of a brick or above a course), 0 on brick.
    mort_x = math("GREATER_THAN", lx, BRICK_W)
    mort_z = math("GREATER_THAN", lz, BRICK_H)
    mort = math("MAXIMUM", mort_x, mort_z)

    # Per-brick random value from the brick index (column, row).
    col_idx = math("FLOOR", math("DIVIDE", xo, PITCH_X))
    t = math("ADD",
             math("MULTIPLY", col_idx, 12.9898),
             math("MULTIPLY", row, 78.233))
    hash_val = math("FRACT", math("MULTIPLY", math("SINE", t), 43758.5453))

    # Surface grain noise, shared by colour and height.
    noise = nodes.new("ShaderNodeTexNoise")
    links.new(obj, noise.inputs["Vector"])
    noise.inputs["Scale"].default_value = 30.0
    noise.inputs["Detail"].default_value = 5.0
    noise.inputs["Roughness"].default_value = 0.55
    grain = noise.outputs["Fac"]

    # Brick colour: per-brick tone, then a grain shade.
    brick_tone = mix_rgba(hash_val, BRICK_DARK, BRICK_LIGHT)
    shade = mix_rgba(grain, (0.78, 0.78, 0.78, 1.0), (1.0, 1.0, 1.0, 1.0))
    brick_col = mix_rgba(1.0, brick_tone, shade, blend="MULTIPLY")

    # Mortar overrides brick colour in the joints.
    base_col = mix_rgba(mort, brick_col, MORTAR_COLOUR)

    # Roughness: brick 0.80, mortar 0.95.
    roughness = math("MULTIPLY_ADD", mort, 0.15, 0.80)

    # Relief: bricks raised ~1 cm above recessed mortar, plus fine grain.
    recess = math("SUBTRACT", 1.0, mort)
    height = math("ADD",
                  math("MULTIPLY", recess, JOINT),
                  math("MULTIPLY", grain, 0.0008))

    bump = nodes.new("ShaderNodeBump")
    bump.inputs["Strength"].default_value = 0.6
    bump.inputs["Distance"].default_value = JOINT
    set_or_link(bump.inputs["Height"], height)

    bsdf = nodes.new("ShaderNodeBsdfPrincipled")
    links.new(base_col, bsdf.inputs["Base Color"])
    links.new(roughness, bsdf.inputs["Roughness"])
    bsdf.inputs["Metallic"].default_value = 0.0
    links.new(bump.outputs["Normal"], bsdf.inputs["Normal"])

    out = nodes.new("ShaderNodeOutputMaterial")
    links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])

    return mat
