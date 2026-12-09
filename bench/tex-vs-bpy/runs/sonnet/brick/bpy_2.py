import bpy

BRICK_W = 0.215
BRICK_H = 0.065
MORTAR = 0.01
CELL_W = BRICK_W + MORTAR   # 0.225
CELL_H = BRICK_H + MORTAR   # 0.075


def make_material():
    mat = bpy.data.materials.new("RedBrickRunningBond")
    mat.use_nodes = True
    nt = mat.node_tree
    nt.nodes.clear()
    N = nt.nodes
    L = nt.links

    def node(idname, **props):
        n = N.new(idname)
        for k, v in props.items():
            setattr(n, k, v)
        return n

    def put(sock, val):
        if val is None:
            return
        if hasattr(val, "links") or hasattr(val, "node"):
            L.new(val, sock)
        else:
            sock.default_value = val

    def math(op, a, b=None, clamp=False):
        n = node("ShaderNodeMath", operation=op, use_clamp=clamp)
        put(n.inputs[0], a)
        put(n.inputs[1], b)
        return n.outputs[0]

    def mixf(fac, a, b):
        n = node("ShaderNodeMix", data_type='FLOAT')
        put(n.inputs[0], fac)
        put(n.inputs[2], a)
        put(n.inputs[3], b)
        return n.outputs[0]

    def mixc(fac, a, b):
        n = node("ShaderNodeMix", data_type='RGBA')
        put(n.inputs[0], fac)
        put(n.inputs[6], a)
        put(n.inputs[7], b)
        return n.outputs[2]

    def maprange(v, a, b, c, d, clamp=True):
        n = node("ShaderNodeMapRange", data_type='FLOAT', clamp=clamp)
        put(n.inputs[0], v)
        put(n.inputs[1], a)
        put(n.inputs[2], b)
        put(n.inputs[3], c)
        put(n.inputs[4], d)
        return n.outputs[0]

    # ---- coordinates --------------------------------------------------
    tc = node("ShaderNodeTexCoord")
    sep = node("ShaderNodeSeparateXYZ")
    L.new(tc.outputs["Object"], sep.inputs[0])
    sepn = node("ShaderNodeSeparateXYZ")
    L.new(tc.outputs["Normal"], sepn.inputs[0])
    x, y, z = sep.outputs[0], sep.outputs[1], sep.outputs[2]
    ax = math('ABSOLUTE', sepn.outputs[0])
    ay = math('ABSOLUTE', sepn.outputs[1])
    az = math('ABSOLUTE', sepn.outputs[2])
    is_x = math('GREATER_THAN', ax, ay)
    is_z = math('GREATER_THAN', az, math('MAXIMUM', ax, ay))
    # planar projection per cube face: sides use (horizontal, z), top/bottom (x, y)
    u0 = mixf(is_x, x, y)
    u = mixf(is_z, u0, x)
    v = mixf(is_z, z, y)
    # keep positive for modulo
    u = math('ADD', u, 10.0)
    v = math('ADD', v, 10.0)

    # ---- running bond layout -----------------------------------------
    row = math('FLOOR', math('DIVIDE', v, CELL_H))
    odd = math('MODULO', row, 2.0)
    su = math('ADD', u, math('MULTIPLY', odd, CELL_W * 0.5))
    col = math('FLOOR', math('DIVIDE', su, CELL_W))
    fu = math('MODULO', su, CELL_W)
    fv = math('MODULO', v, CELL_H)

    # signed distance (inside brick positive) to nearest brick edge
    du = math('MINIMUM', math('SUBTRACT', fu, MORTAR), math('SUBTRACT', CELL_W, fu))
    dv = math('MINIMUM', math('SUBTRACT', fv, MORTAR), math('SUBTRACT', CELL_H, fv))
    d = math('MINIMUM', du, dv)
    mask = maprange(d, 0.0, 0.0008, 0.0, 1.0)          # colour mask
    height = maprange(d, 0.0, 0.002, 0.0, 1.0)         # relief

    # ---- per brick randomness ----------------------------------------
    def brick_rand(offset):
        cv = node("ShaderNodeCombineXYZ")
        put(cv.inputs[0], math('ADD', col, offset))
        put(cv.inputs[1], math('ADD', row, offset * 0.37))
        cv.inputs[2].default_value = offset * 0.11
        wn = node("ShaderNodeTexWhiteNoise", noise_dimensions='3D')
        L.new(cv.outputs[0], wn.inputs[0])
        return wn.outputs["Value"]

    r1 = brick_rand(0.0)
    r2 = brick_rand(17.3)
    r3 = brick_rand(41.9)

    ramp = node("ShaderNodeValToRGB")
    ramp.color_ramp.interpolation = 'LINEAR'
    cr = ramp.color_ramp
    cr.elements[0].position = 0.0
    cr.elements[0].color = (0.30, 0.075, 0.05, 1.0)
    cr.elements[1].position = 1.0
    cr.elements[1].color = (0.52, 0.17, 0.09, 1.0)
    e = cr.elements.new(0.45)
    e.color = (0.42, 0.11, 0.07, 1.0)
    L.new(r1, ramp.inputs[0])
    brick_base = ramp.outputs[0]

    # brightness variation per brick
    bright = maprange(r2, 0.0, 1.0, 0.8, 1.15)
    brick_col = node("ShaderNodeMix", data_type='RGBA', blend_type='MULTIPLY')
    put(brick_col.inputs[0], 1.0)
    put(brick_col.inputs[6], brick_base)
    gcol = node("ShaderNodeCombineXYZ")
    put(gcol.inputs[0], bright)
    put(gcol.inputs[1], bright)
    put(gcol.inputs[2], bright)
    L.new(gcol.outputs[0], brick_col.inputs[7])
    brick_c = brick_col.outputs[2]

    # slight hue shift toward brownish/orange for some bricks
    tint = node("ShaderNodeMix", data_type='RGBA')
    put(tint.inputs[0], maprange(r3, 0.0, 1.0, 0.0, 0.25))
    put(tint.inputs[6], brick_c)
    tint.inputs[7].default_value = (0.45, 0.22, 0.12, 1.0)
    brick_c = tint.outputs[2]

    # fine grain over whole surface (object space, metres)
    grain = node("ShaderNodeTexNoise", noise_dimensions='3D')
    grain.inputs["Scale"].default_value = 180.0
    grain.inputs["Detail"].default_value = 6.0
    grain.inputs["Roughness"].default_value = 0.65
    L.new(tc.outputs["Object"], grain.inputs["Vector"])
    gval = grain.outputs["Fac"]

    mid = node("ShaderNodeTexNoise", noise_dimensions='3D')
    mid.inputs["Scale"].default_value = 25.0
    mid.inputs["Detail"].default_value = 4.0
    L.new(tc.outputs["Object"], mid.inputs["Vector"])
    mval = mid.outputs["Fac"]

    grain_mul = maprange(gval, 0.0, 1.0, 0.75, 1.2)
    gm = node("ShaderNodeCombineXYZ")
    put(gm.inputs[0], grain_mul)
    put(gm.inputs[1], grain_mul)
    put(gm.inputs[2], grain_mul)
    brick_g = node("ShaderNodeMix", data_type='RGBA', blend_type='MULTIPLY')
    put(brick_g.inputs[0], 1.0)
    put(brick_g.inputs[6], brick_c)
    L.new(gm.outputs[0], brick_g.inputs[7])
    brick_final = brick_g.outputs[2]

    # mortar: light grey, sandy variation
    mort_ramp = node("ShaderNodeValToRGB")
    mort_ramp.color_ramp.elements[0].position = 0.25
    mort_ramp.color_ramp.elements[0].color = (0.50, 0.50, 0.49, 1.0)
    mort_ramp.color_ramp.elements[1].position = 0.75
    mort_ramp.color_ramp.elements[1].color = (0.70, 0.70, 0.68, 1.0)
    L.new(gval, mort_ramp.inputs[0])
    mort_c = mixc(maprange(mval, 0.3, 0.7, 0.0, 0.25), mort_ramp.outputs[0],
                  (0.58, 0.58, 0.56, 1.0))

    base_color = mixc(mask, mort_c, brick_final)

    # roughness
    rough_brick = maprange(gval, 0.0, 1.0, 0.65, 0.9)
    rough_mort = maprange(gval, 0.0, 1.0, 0.85, 1.0)
    rough = mixf(mask, rough_mort, rough_brick)

    # relief: bricks proud of recessed mortar, plus fine grain
    grain_h = maprange(gval, 0.0, 1.0, -0.04, 0.04, clamp=False)
    total_h = math('ADD', height, grain_h)

    bump = node("ShaderNodeBump")
    bump.inputs["Strength"].default_value = 1.0
    bump.inputs["Distance"].default_value = 0.004
    L.new(total_h, bump.inputs["Height"])

    bsdf = node("ShaderNodeBsdfPrincipled")
    L.new(base_color, bsdf.inputs["Base Color"])
    L.new(rough, bsdf.inputs["Roughness"])
    bsdf.inputs["Metallic"].default_value = 0.0
    L.new(bump.outputs["Normal"], bsdf.inputs["Normal"])

    out = node("ShaderNodeOutputMaterial")
    L.new(bsdf.outputs["BSDF"], out.inputs["Surface"])
    return mat
