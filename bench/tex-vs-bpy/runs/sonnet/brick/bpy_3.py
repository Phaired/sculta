import bpy

BRICK_L = 0.215
BRICK_H = 0.065
JOINT = 0.01
PITCH_U = BRICK_L + JOINT   # 0.225
PITCH_V = BRICK_H + JOINT   # 0.075


def make_material():
    mat = bpy.data.materials.new("RedBrickRunningBond")
    mat.use_nodes = True
    nt = mat.node_tree
    nodes, links = nt.nodes, nt.links
    nodes.clear()

    def node(kind, x=0, y=0):
        n = nodes.new(kind)
        n.location = (x, y)
        return n

    def connect(a, b):
        """Link socket/value a into input socket b."""
        if a is None:
            return
        if hasattr(a, "links") or hasattr(a, "node"):
            links.new(a, b)
        else:
            b.default_value = a

    def math(op, a, b=None, clamp=False, c=None):
        n = node("ShaderNodeMath")
        n.operation = op
        n.use_clamp = clamp
        connect(a, n.inputs[0])
        if b is not None:
            connect(b, n.inputs[1])
        if c is not None:
            connect(c, n.inputs[2])
        return n.outputs[0]

    # ---- coordinates -------------------------------------------------
    tc = node("ShaderNodeTexCoord")
    sep = node("ShaderNodeSeparateXYZ")
    links.new(tc.outputs["Object"], sep.inputs[0])
    X, Y, Z = sep.outputs[0], sep.outputs[1], sep.outputs[2]

    sepn = node("ShaderNodeSeparateXYZ")
    links.new(tc.outputs["Normal"], sepn.inputs[0])
    nz = math('ABSOLUTE', sepn.outputs[2])
    top = math('GREATER_THAN', nz, 0.5)  # 1 on top/bottom faces

    # side faces: u = x + y (one of them constant), v = z
    # top/bottom faces: u = x, v = y
    u = math('SUBTRACT', math('ADD', X, Y), math('MULTIPLY', top, Y))
    v = math('ADD', Z, math('MULTIPLY', top, math('SUBTRACT', Y, Z)))

    # ---- running bond layout ----------------------------------------
    rv = math('DIVIDE', v, PITCH_V)
    row = math('FLOOR', rv)
    fv = math('MULTIPLY', math('FRACT', rv), PITCH_V)

    odd = math('MULTIPLY', math('FRACT', math('MULTIPLY', row, 0.5)), 2.0)  # 0/1
    u_shift = math('ADD', u, math('MULTIPLY', odd, PITCH_U * 0.5))
    ru = math('DIVIDE', u_shift, PITCH_U)
    col = math('FLOOR', ru)
    fu = math('MULTIPLY', math('FRACT', ru), PITCH_U)

    half = JOINT * 0.5
    # distance (m) inside the brick rectangle; negative in the joint
    du = math('MINIMUM', math('SUBTRACT', fu, half),
              math('SUBTRACT', PITCH_U - half, fu))
    dv = math('MINIMUM', math('SUBTRACT', fv, half),
              math('SUBTRACT', PITCH_V - half, fv))
    dist = math('MINIMUM', du, dv)

    # anti-aliased mask for colour (about 1 mm transition)
    mask = math('ADD', math('MULTIPLY', dist, 600.0), 0.5, clamp=True)
    # softer ramp for relief with slightly rounded brick arrises
    edge = math('ADD', math('MULTIPLY', dist, 300.0), 0.0, clamp=True)
    edge = math('MULTIPLY', edge, math('SUBTRACT', 2.0, edge))  # ease out

    # ---- per-brick random --------------------------------------------
    cid = node("ShaderNodeCombineXYZ")
    links.new(math('ADD', col, 0.5), cid.inputs[0])
    links.new(math('ADD', row, 0.5), cid.inputs[1])
    cid.inputs[2].default_value = 0.5

    def white(offset, name):
        w = node("ShaderNodeTexWhiteNoise")
        w.noise_dimensions = '3D'
        if offset:
            a = node("ShaderNodeVectorMath")
            a.operation = 'ADD'
            links.new(cid.outputs[0], a.inputs[0])
            a.inputs[1].default_value = (offset, offset * 0.7, offset * 1.3)
            links.new(a.outputs[0], w.inputs[0])
        else:
            links.new(cid.outputs[0], w.inputs[0])
        return w.outputs["Value"]

    r1 = white(0.0, "r1")
    r2 = white(37.3, "r2")
    r3 = white(71.9, "r3")

    # brick colour: ramp from dark brown-red to orange-red
    ramp = node("ShaderNodeValToRGB")
    ramp.color_ramp.elements[0].position = 0.0
    ramp.color_ramp.elements[0].color = (0.30, 0.07, 0.04, 1.0)
    ramp.color_ramp.elements[1].position = 1.0
    ramp.color_ramp.elements[1].color = (0.58, 0.19, 0.10, 1.0)
    e = ramp.color_ramp.elements.new(0.5)
    e.color = (0.43, 0.11, 0.06, 1.0)
    links.new(r1, ramp.inputs[0])

    # per-brick value (darkness) variation
    val = math('ADD', 0.75, math('MULTIPLY', r2, 0.5))
    vmix = node("ShaderNodeMixRGB")
    vmix.blend_type = 'MULTIPLY'
    vmix.inputs[0].default_value = 1.0
    links.new(ramp.outputs[0], vmix.inputs[1])
    gray = node("ShaderNodeCombineXYZ")
    links.new(val, gray.inputs[0])
    links.new(val, gray.inputs[1])
    links.new(val, gray.inputs[2])
    # use a Combine Color-free approach: vector -> color via MixRGB
    links.new(gray.outputs[0], vmix.inputs[2])

    # fine surface grain on bricks
    grain = node("ShaderNodeTexNoise")
    grain.noise_dimensions = '3D'
    grain.inputs["Scale"].default_value = 90.0
    grain.inputs["Detail"].default_value = 6.0
    grain.inputs["Roughness"].default_value = 0.6
    links.new(tc.outputs["Object"], grain.inputs["Vector"])

    gmix = node("ShaderNodeMixRGB")
    gmix.blend_type = 'MULTIPLY'
    links.new(math('MULTIPLY', grain.outputs["Fac"], 0.0, c=None), gmix.inputs[0])
    gmix.inputs[0].default_value = 0.0
    links.new(grain.outputs["Fac"], gmix.inputs[0])
    gmix.inputs[0].default_value = 0.6
    links.new(vmix.outputs[0], gmix.inputs[1])
    gmix.inputs[2].default_value = (0.85, 0.8, 0.8, 1.0)
    # drive the multiply colour by grain: brightness 0.7..1.05
    gcol = node("ShaderNodeValToRGB")
    gcol.color_ramp.elements[0].color = (0.72, 0.68, 0.66, 1.0)
    gcol.color_ramp.elements[1].color = (1.05, 1.0, 0.98, 1.0)
    links.new(grain.outputs["Fac"], gcol.inputs[0])
    links.new(gcol.outputs[0], gmix.inputs[2])
    # remove stray link on fac, use constant strength
    for l in list(gmix.inputs[0].links):
        links.remove(l)
    gmix.inputs[0].default_value = 1.0
    brick_col = gmix.outputs[0]

    # mortar: light grey with sandy speckle
    mn = node("ShaderNodeTexNoise")
    mn.noise_dimensions = '3D'
    mn.inputs["Scale"].default_value = 120.0
    mn.inputs["Detail"].default_value = 5.0
    links.new(tc.outputs["Object"], mn.inputs["Vector"])
    mramp = node("ShaderNodeValToRGB")
    mramp.color_ramp.elements[0].color = (0.50, 0.50, 0.48, 1.0)
    mramp.color_ramp.elements[1].color = (0.72, 0.72, 0.70, 1.0)
    links.new(mn.outputs["Fac"], mramp.inputs[0])

    colmix = node("ShaderNodeMixRGB")
    colmix.inputs[0].default_value = 1.0
    links.new(mask, colmix.inputs[0])
    links.new(mramp.outputs[0], colmix.inputs[1])
    links.new(brick_col, colmix.inputs[2])

    # ---- roughness ----------------------------------------------------
    rb = math('ADD', 0.72, math('MULTIPLY', r3, 0.18))
    rb = math('ADD', rb, math('MULTIPLY', grain.outputs["Fac"], -0.1))
    rough = node("ShaderNodeMixRGB")
    # mix scalars via math: mortar*(1-m) + brick*m
    rough_val = math('ADD',
                     math('MULTIPLY', 0.95, math('SUBTRACT', 1.0, mask)),
                     math('MULTIPLY', rb, mask))
    nodes.remove(rough)

    # ---- relief -------------------------------------------------------
    h_brick = math('ADD', 0.7, math('MULTIPLY', grain.outputs["Fac"], 0.3))
    h_mortar = math('MULTIPLY', mn.outputs["Fac"], 0.15)
    height = math('ADD', math('MULTIPLY', h_mortar, math('SUBTRACT', 1.0, edge)),
                  math('MULTIPLY', h_brick, edge))

    bump = node("ShaderNodeBump")
    bump.inputs["Strength"].default_value = 1.0
    bump.inputs["Distance"].default_value = 0.01
    links.new(height, bump.inputs["Height"])

    # ---- output -------------------------------------------------------
    bsdf = node("ShaderNodeBsdfPrincipled")
    links.new(colmix.outputs[0], bsdf.inputs["Base Color"])
    links.new(rough_val, bsdf.inputs["Roughness"])
    bsdf.inputs["Metallic"].default_value = 0.0
    bsdf.inputs["Specular"].default_value = 0.3
    links.new(bump.outputs["Normal"], bsdf.inputs["Normal"])

    out = node("ShaderNodeOutputMaterial")
    links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])
    return mat
