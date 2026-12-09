"""Procedural red brick wall, running bond, for Blender 3.0 (bpy).

Real-world dimensions (metres):
  brick  0.215 x 0.065
  joint  0.010 (light grey, recessed)
  pitch  0.225 horizontal, 0.075 per course (running bond: every other
         course is offset by half a brick, i.e. 0.1125 m).

Object texture coordinates are in metres, so the 1 m cube maps directly
onto the wall pattern. Each face is projected onto the wall plane by
blending between the object-space axes using the object-space normal:
  - faces normal to Y (and Z-normal faces) use X as the horizontal axis
  - faces normal to X use Y as the horizontal axis
  - the vertical axis is Z, except on Z-normal (top/bottom) faces where it is Y.

Only shader nodes are used; no image files.
"""

import bpy

BRICK_W = 0.215
BRICK_H = 0.065
JOINT = 0.010
PITCH_X = BRICK_W + JOINT          # 0.225 m
PITCH_Y = BRICK_H + JOINT          # 0.075 m
FRAC_X = BRICK_W / PITCH_X         # brick occupies this fraction of a horizontal cell
FRAC_Y = BRICK_H / PITCH_Y         # brick occupies this fraction of a course

MORTAR_RGB = (0.42, 0.42, 0.40, 1.0)     # light grey mortar (linear)
BRICK_DARK_RGB = (0.26, 0.045, 0.025, 1.0)
BRICK_LIGHT_RGB = (0.40, 0.09, 0.05, 1.0)
BRICK_TINT_RGB = (0.33, 0.13, 0.06, 1.0)


def _out(v):
    """Return the output socket for a node, or a (node, key) tuple."""
    if isinstance(v, tuple):
        return v[0].outputs[v[1]]
    return v.outputs[0]


def _link_or_value(links, v, socket):
    if isinstance(v, (int, float)):
        socket.default_value = float(v)
    else:
        links.new(_out(v), socket)


def make_material():
    mat = bpy.data.materials.new("Brick_RunningBond_Red")
    mat.use_nodes = True
    nt = mat.node_tree
    nodes = nt.nodes
    links = nt.links
    for n in list(nodes):
        nodes.remove(n)

    def M(op, a=None, b=None):
        n = nodes.new("ShaderNodeMath")
        n.operation = op
        if a is not None:
            _link_or_value(links, a, n.inputs[0])
        if b is not None:
            _link_or_value(links, b, n.inputs[1])
        return n

    def SEP(v):
        n = nodes.new("ShaderNodeSeparateXYZ")
        links.new(_out(v), n.inputs[0])
        return n

    # ---- Coordinates: object space (metres) projected onto the wall ----
    tc = nodes.new("ShaderNodeTexCoord")
    so = SEP((tc, "Object"))
    sn = SEP((tc, "Normal"))

    ax = M("ABSOLUTE", (sn, "X"))
    ay = M("ABSOLUTE", (sn, "Y"))
    az = M("ABSOLUTE", (sn, "Z"))

    # horizontal = x on Y-facing and Z-facing faces, y on X-facing faces
    wyz = M("ADD", ay, az)
    h = M("ADD",
          M("MULTIPLY", (so, "X"), wyz),
          M("MULTIPLY", (so, "Y"), ax))

    # vertical = z, except on Z-facing faces where it is y
    omz = M("SUBTRACT", 1.0, az)
    v = M("ADD",
          M("MULTIPLY", (so, "Z"), omz),
          M("MULTIPLY", (so, "Y"), az))

    # ---- Running bond layout ----
    vq = M("DIVIDE", v, PITCH_Y)                 # course coordinate (float)
    course = M("FLOOR", vq)                      # course index
    row_offset = M("MULTIPLY",
                   M("FRACTION", M("MULTIPLY", course, 0.5)),
                   PITCH_X)                      # 0 or half a brick pitch
    hp = M("DIVIDE", M("ADD", h, row_offset), PITCH_X)   # brick column coordinate
    brick_col = M("FLOOR", hp)
    fx = M("FRACTION", hp)
    fy = M("FRACTION", vq)

    in_x = M("LESS_THAN", fx, FRAC_X)
    in_y = M("LESS_THAN", fy, FRAC_Y)
    brick_mask = M("MULTIPLY", in_x, in_y)       # 1 on brick, 0 on mortar

    # ---- Per-brick random value (hash of brick cell index) ----
    def hash_node(k1, k2):
        s = M("ADD",
              M("MULTIPLY", brick_col, k1),
              M("MULTIPLY", course, k2))
        return M("FRACTION", M("MULTIPLY", M("SINE", s), 43758.5453))

    rnd1 = hash_node(12.9898, 78.233)
    rnd2 = hash_node(39.346, 11.135)

    # ---- Base colour ----
    mix_a = nodes.new("ShaderNodeMixRGB")        # brightness variation per brick
    links.new(_out(rnd1), mix_a.inputs[0])
    mix_a.inputs[1].default_value = BRICK_DARK_RGB
    mix_a.inputs[2].default_value = BRICK_LIGHT_RGB

    mix_b = nodes.new("ShaderNodeMixRGB")        # slight hue variation per brick
    links.new(_out(M("MULTIPLY", rnd2, 0.3)), mix_b.inputs[0])
    links.new(_out(mix_a), mix_b.inputs[1])
    mix_b.inputs[2].default_value = BRICK_TINT_RGB

    mix_c = nodes.new("ShaderNodeMixRGB")        # mortar vs brick
    links.new(_out(brick_mask), mix_c.inputs[0])
    mix_c.inputs[1].default_value = MORTAR_RGB
    links.new(_out(mix_b), mix_c.inputs[2])

    # ---- Roughness: brick ~0.85, mortar ~0.95 ----
    rough = M("SUBTRACT", 0.95, M("MULTIPLY", brick_mask, 0.1))

    # ---- Relief: brick raised, mortar recessed ----
    bump = nodes.new("ShaderNodeBump")
    bump.inputs["Strength"].default_value = 0.3
    bump.inputs["Distance"].default_value = 0.01
    links.new(_out(brick_mask), bump.inputs["Height"])

    # ---- Principled BSDF and output ----
    bsdf = nodes.new("ShaderNodeBsdfPrincipled")
    out = nodes.new("ShaderNodeOutputMaterial")

    links.new(_out(mix_c), bsdf.inputs["Base Color"])
    links.new(_out(rough), bsdf.inputs["Roughness"])
    bsdf.inputs["Metallic"].default_value = 0.0
    links.new(bump.outputs["Normal"], bsdf.inputs["Normal"])
    links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])

    return mat
