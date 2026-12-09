"""
Procedural red brick wall, running bond, for Blender 3.0 (bpy).

Real-world dimensions (metres):
  brick  0.215 x 0.065 (length x height), depth not used
  mortar joint 0.010 in both directions
  course pitch (vertical) = 0.075, brick pitch (horizontal) = 0.225
  running bond: odd courses shifted by half a brick (0.1125)

Object texture coordinates are in metres, so the pattern is driven by the
Texture Coordinate node's Object output directly. X is the horizontal axis,
Z is the vertical (course) axis.

Entry point: make_material() -> bpy.types.Material
"""

import bpy


BRICK_L = 0.225      # horizontal pitch of one brick including mortar (m)
BRICK_H = 0.075      # vertical pitch of one course including mortar (m)
BRICK_LEN = 0.215    # brick length, excluding the joint (m)
BRICK_HGT = 0.065    # brick height, excluding the joint (m)
EDGE_BEVEL = 0.004   # width of the rounded brick edge used for relief (m)


def make_material(name="RedBrickRunningBond"):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    nt = mat.node_tree
    nodes = nt.nodes
    links = nt.links
    nodes.clear()

    # ------------------------------------------------------------------
    # helpers
    # ------------------------------------------------------------------
    def M(op, a, b=None, c=None):
        """Math node; a/b/c may be sockets or plain floats. Returns output socket."""
        n = nodes.new("ShaderNodeMath")
        n.operation = op
        for i, v in enumerate((a, b, c)):
            if v is None:
                continue
            if isinstance(v, bpy.types.NodeSocket):
                links.new(v, n.inputs[i])
            else:
                n.inputs[i].default_value = float(v)
        return n.outputs[0]

    def MixRGB(blend, fac, col1, col2):
        """MixRGB node. fac is a float or socket; col1/col2 are RGBA tuples or sockets."""
        n = nodes.new("ShaderNodeMixRGB")
        n.blend_type = blend
        n.inputs[0].default_value = 1.0
        if isinstance(fac, bpy.types.NodeSocket):
            links.new(fac, n.inputs[0])
        else:
            n.inputs[0].default_value = float(fac)
        for idx, col in ((1, col1), (2, col2)):
            if isinstance(col, bpy.types.NodeSocket):
                links.new(col, n.inputs[idx])
            else:
                n.inputs[idx].default_value = tuple(col)
        return n.outputs["Color"]

    # ------------------------------------------------------------------
    # coordinates (metres, object space)
    # ------------------------------------------------------------------
    tc = nodes.new("ShaderNodeTexCoord")
    sep = nodes.new("ShaderNodeSeparateXYZ")
    links.new(tc.outputs["Object"], sep.inputs["Vector"])
    X = sep.outputs["X"]
    Z = sep.outputs["Z"]

    # ------------------------------------------------------------------
    # brick grid
    # ------------------------------------------------------------------
    s = M("MULTIPLY", X, 1.0 / BRICK_L)          # horizontal position in brick pitches
    t = M("MULTIPLY", Z, 1.0 / BRICK_H)          # vertical position in course pitches
    row = M("FLOOR", t)                          # course index

    # running bond: odd courses offset by half a pitch
    half = M("FRACTION", M("MULTIPLY", row, 0.5))  # 0.0 for even rows, 0.5 for odd rows
    s2 = M("ADD", s, half)
    brick_idx = M("FLOOR", s2)                   # brick index within the course

    # position inside the current cell, normalised to [0, 1)
    cx = M("FRACTION", s2)
    cy = M("FRACTION", t)

    # normalised brick extents (fraction of the pitch that is brick, not joint)
    rb = BRICK_LEN / BRICK_L
    rv = BRICK_HGT / BRICK_H

    # distance to the nearest brick edge, in metres; negative inside the joint
    dx = M("MULTIPLY", M("MINIMUM", cx, M("SUBTRACT", rb, cx)), BRICK_L)
    dy = M("MULTIPLY", M("MINIMUM", cy, M("SUBTRACT", rv, cy)), BRICK_H)
    d = M("MINIMUM", dx, dy)

    # brick mask: 1 on the brick face, ramping to 0 across a small bevel, 0 in the joint
    hm = M("MULTIPLY", d, 1.0 / EDGE_BEVEL)
    brick_mask = M("MINIMUM", M("MAXIMUM", hm, 0.0), 1.0)

    # ------------------------------------------------------------------
    # per-brick colour variation (hash of brick index and course index)
    # ------------------------------------------------------------------
    h_arg = M("ADD",
              M("MULTIPLY", brick_idx, 12.9898),
              M("MULTIPLY", row, 78.233))
    rnd = M("FRACTION", M("MULTIPLY", M("SINE", h_arg), 43758.5453))

    # ------------------------------------------------------------------
    # surface grain
    # ------------------------------------------------------------------
    noise = nodes.new("ShaderNodeTexNoise")
    links.new(tc.outputs["Object"], noise.inputs["Vector"])
    noise.inputs["Scale"].default_value = 60.0
    noise.inputs["Detail"].default_value = 6.0
    noise.inputs["Roughness"].default_value = 0.55
    noise_fac = noise.outputs["Fac"]

    # grayscale multiplier in roughly [0.65, 1.0]
    grain = MixRGB("MULTIPLY", 0.35, (1.0, 1.0, 1.0, 1.0), noise_fac)

    # ------------------------------------------------------------------
    # brick colour: varies from dark red to lighter red per brick
    # ------------------------------------------------------------------
    brick_dark = (0.42, 0.13, 0.08, 1.0)
    brick_light = (0.66, 0.26, 0.17, 1.0)
    brick_base = MixRGB("MIX", rnd, brick_dark, brick_light)
    brick_col = MixRGB("MULTIPLY", 1.0, brick_base, grain)

    # light grey mortar with the same grain
    mortar_base = (0.62, 0.61, 0.58, 1.0)
    mortar_col = MixRGB("MULTIPLY", 1.0, mortar_base, grain)

    # final base colour: mortar in the joints, brick on the faces
    base_color = MixRGB("MIX", brick_mask, mortar_col, brick_col)

    # ------------------------------------------------------------------
    # roughness: bricks ~0.80, mortar ~0.95
    # ------------------------------------------------------------------
    roughness = M("MULTIPLY_ADD", brick_mask, -0.15, 0.95)

    # ------------------------------------------------------------------
    # relief: bevelled brick faces plus fine grain, into a Bump node
    # ------------------------------------------------------------------
    height = M("ADD", brick_mask, M("MULTIPLY", noise_fac, 0.03))
    bump = nodes.new("ShaderNodeBump")
    bump.inputs["Strength"].default_value = 0.25
    bump.inputs["Distance"].default_value = 0.02
    links.new(height, bump.inputs["Height"])

    # ------------------------------------------------------------------
    # shading
    # ------------------------------------------------------------------
    bsdf = nodes.new("ShaderNodeBsdfPrincipled")
    bsdf.inputs["Metallic"].default_value = 0.0
    links.new(base_color, bsdf.inputs["Base Color"])
    links.new(roughness, bsdf.inputs["Roughness"])
    links.new(bump.outputs["Normal"], bsdf.inputs["Normal"])

    out = nodes.new("ShaderNodeOutputMaterial")
    links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])

    return mat
