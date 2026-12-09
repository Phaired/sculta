import bpy


def make_material():
    mat = bpy.data.materials.new("RedBrickWall")
    mat.use_nodes = True
    nt = mat.node_tree
    nt.nodes.clear()
    N = nt.nodes
    L = nt.links

    def node(idname, x, y, **props):
        n = N.new(idname)
        n.location = (x, y)
        for k, v in props.items():
            setattr(n, k, v)
        return n

    def math(op, a, b=None, x=0, y=0, clamp=False):
        n = node("ShaderNodeMath", x, y, operation=op)
        n.use_clamp = clamp
        for i, v in enumerate((a, b)):
            if v is None:
                continue
            if isinstance(v, (int, float)):
                n.inputs[i].default_value = v
            else:
                L.new(v, n.inputs[i])
        return n.outputs[0]

    # ---- coordinates ----
    tc = node("ShaderNodeTexCoord", -1800, 0)
    obj = tc.outputs["Object"]
    sep = node("ShaderNodeSeparateXYZ", -1600, 0)
    L.new(obj, sep.inputs[0])
    X, Y, Z = sep.outputs

    # ---- per-face projection selection from object-space normal ----
    geo = node("ShaderNodeNewGeometry", -1800, -300)
    vt = node("ShaderNodeVectorTransform", -1600, -300,
              vector_type='NORMAL', convert_from='WORLD', convert_to='OBJECT')
    L.new(geo.outputs["Normal"], vt.inputs[0])
    nsep = node("ShaderNodeSeparateXYZ", -1400, -300)
    L.new(vt.outputs[0], nsep.inputs[0])
    ax = math('ABSOLUTE', nsep.outputs[0], x=-1200, y=-200)
    ay = math('ABSOLUTE', nsep.outputs[1], x=-1200, y=-300)
    az = math('ABSOLUTE', nsep.outputs[2], x=-1200, y=-400)
    gxy = math('GREATER_THAN', ax, ay, x=-1000, y=-200)
    gxz = math('GREATER_THAN', ax, az, x=-1000, y=-300)
    mx = math('MULTIPLY', gxy, gxz, x=-800, y=-250)
    gyz = math('GREATER_THAN', ay, az, x=-1000, y=-400)
    notx = math('SUBTRACT', 1.0, mx, x=-800, y=-350)
    my = math('MULTIPLY', notx, gyz, x=-600, y=-350)

    # ---- brick textures: one per projection ----
    def brick(a, b, yy):
        comb = node("ShaderNodeCombineXYZ", -1000, yy)
        L.new(a, comb.inputs[0])
        L.new(b, comb.inputs[1])
        br = node("ShaderNodeTexBrick", -800, yy,
                  offset=0.5, offset_frequency=2, squash=1.0, squash_frequency=2)
        L.new(comb.outputs[0], br.inputs["Vector"])
        br.inputs["Color1"].default_value = (0.36, 0.075, 0.045, 1.0)
        br.inputs["Color2"].default_value = (0.62, 0.17, 0.10, 1.0)
        br.inputs["Mortar"].default_value = (0.50, 0.50, 0.48, 1.0)
        br.inputs["Scale"].default_value = 1.0
        br.inputs["Mortar Size"].default_value = 0.005   # each side -> 1 cm joint
        br.inputs["Mortar Smooth"].default_value = 0.08
        br.inputs["Bias"].default_value = 0.0
        br.inputs["Brick Width"].default_value = 0.225   # 21.5 + 1 cm joint
        br.inputs["Row Height"].default_value = 0.075    # 6.5 + 1 cm joint
        return br

    bz = brick(X, Y, 600)   # normal along Z
    by = brick(X, Z, 300)   # normal along Y
    bx = brick(Y, Z, 0)     # normal along X

    def mix_color(c_z, c_y, c_x, xx, yy):
        m1 = node("ShaderNodeMixRGB", xx, yy, blend_type='MIX')
        L.new(my, m1.inputs[0])
        L.new(c_z, m1.inputs[1])
        L.new(c_y, m1.inputs[2])
        m2 = node("ShaderNodeMixRGB", xx + 200, yy, blend_type='MIX')
        L.new(mx, m2.inputs[0])
        L.new(m1.outputs[0], m2.inputs[1])
        L.new(c_x, m2.inputs[2])
        return m2.outputs[0]

    def mix_float(f_z, f_y, f_x, xx, yy):
        d1 = math('SUBTRACT', f_y, f_z, x=xx, y=yy)
        t1 = math('MULTIPLY', d1, my, x=xx + 150, y=yy)
        a1 = math('ADD', f_z, t1, x=xx + 300, y=yy)
        d2 = math('SUBTRACT', f_x, a1, x=xx + 450, y=yy)
        t2 = math('MULTIPLY', d2, mx, x=xx + 600, y=yy)
        return math('ADD', a1, t2, x=xx + 750, y=yy)

    base_col = mix_color(bz.outputs["Color"], by.outputs["Color"],
                         bx.outputs["Color"], -500, 300)
    mortar = mix_float(bz.outputs["Fac"], by.outputs["Fac"],
                       bx.outputs["Fac"], -500, -50)

    # ---- fine grain noise in object space ----
    nz = node("ShaderNodeTexNoise", -500, 700, noise_dimensions='3D')
    L.new(obj, nz.inputs["Vector"])
    nz.inputs["Scale"].default_value = 90.0
    nz.inputs["Detail"].default_value = 6.0
    nz.inputs["Roughness"].default_value = 0.6
    nz2 = node("ShaderNodeTexNoise", -500, 900, noise_dimensions='3D')
    L.new(obj, nz2.inputs["Vector"])
    nz2.inputs["Scale"].default_value = 12.0
    nz2.inputs["Detail"].default_value = 3.0

    grain = math('MULTIPLY_ADD', nz.outputs["Fac"], 0.5, x=-250, y=700)
    grain.node.inputs[2].default_value = 0.75 if hasattr(grain, "node") else 0.75
    return _finish(mat, nt, L, node, math, base_col, mortar, nz, nz2, obj)


def _finish(mat, nt, L, node, math, base_col, mortar, nz, nz2, obj):
    # grain multiplier: 0.75 .. 1.25 (fine) and blotch 0.85 .. 1.15 (large)
    g1 = math('MULTIPLY_ADD', nz.outputs["Fac"], 0.6, x=-250, y=700)
    g1_node = g1.node
    g1_node.inputs[2].default_value = 0.7
    g2 = math('MULTIPLY_ADD', nz2.outputs["Fac"], 0.4, x=-250, y=900)
    g2.node.inputs[2].default_value = 0.8
    gm = math('MULTIPLY', g1, g2, x=0, y=800)

    tint = node("ShaderNodeMixRGB", 150, 400, blend_type='MULTIPLY')
    tint.inputs[0].default_value = 1.0
    L.new(base_col, tint.inputs[1])
    L.new(gm, tint.inputs[2])

    # Roughness: bricks rougher-mid, mortar rougher still
    rough_ramp = math('MULTIPLY_ADD', mortar, 0.15, x=150, y=100)
    rough_ramp.node.inputs[2].default_value = 0.78
    rough = math('MULTIPLY', rough_ramp, g2, x=350, y=100, clamp=True)

    # Height: bricks proud (1), mortar recessed (0), plus surface grain
    inv = math('SUBTRACT', 1.0, mortar, x=150, y=-200)
    hgrain = math('MULTIPLY_ADD', nz.outputs["Fac"], 0.08, x=150, y=-350)
    hgrain.node.inputs[2].default_value = 0.0
    height = math('ADD', inv, hgrain, x=350, y=-250)

    bump = node("ShaderNodeBump", 550, -250)
    bump.inputs["Strength"].default_value = 1.0
    bump.inputs["Distance"].default_value = 0.01
    L.new(height, bump.inputs["Height"])

    bsdf = node("ShaderNodeBsdfPrincipled", 800, 200)
    L.new(tint.outputs[0], bsdf.inputs["Base Color"])
    L.new(rough, bsdf.inputs["Roughness"])
    bsdf.inputs["Metallic"].default_value = 0.0
    bsdf.inputs["Specular"].default_value = 0.3
    L.new(bump.outputs["Normal"], bsdf.inputs["Normal"])

    out = node("ShaderNodeOutputMaterial", 1100, 200)
    L.new(bsdf.outputs["BSDF"], out.inputs["Surface"])
    return mat
