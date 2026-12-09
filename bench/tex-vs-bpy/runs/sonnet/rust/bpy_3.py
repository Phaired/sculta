import bpy


def make_material():
    mat = bpy.data.materials.new("RustedSteel")
    mat.use_nodes = True
    nt = mat.node_tree
    nt.nodes.clear()
    N = nt.nodes
    L = nt.links

    def node(t, x, y):
        n = N.new(t)
        n.location = (x, y)
        return n

    def noise(vec, scale, detail, rough, x, y, distortion=0.0):
        n = node("ShaderNodeTexNoise", x, y)
        n.inputs["Scale"].default_value = scale
        n.inputs["Detail"].default_value = detail
        n.inputs["Roughness"].default_value = rough
        n.inputs["Distortion"].default_value = distortion
        L.new(vec, n.inputs["Vector"])
        return n

    def ramp(fac_socket, stops, x, y):
        r = node("ShaderNodeValToRGB", x, y)
        r.color_ramp.interpolation = 'LINEAR'
        els = r.color_ramp.elements
        els[0].position = stops[0][0]
        els[0].color = stops[0][1]
        els[1].position = stops[-1][0]
        els[1].color = stops[-1][1]
        for pos, col in stops[1:-1]:
            e = els.new(pos)
            e.color = col
        L.new(fac_socket, r.inputs["Fac"])
        return r

    def math(op, a, b, x, y, clamp=False):
        m = node("ShaderNodeMath", x, y)
        m.operation = op
        m.use_clamp = clamp
        if isinstance(a, (int, float)):
            m.inputs[0].default_value = a
        else:
            L.new(a, m.inputs[0])
        if isinstance(b, (int, float)):
            m.inputs[1].default_value = b
        else:
            L.new(b, m.inputs[1])
        return m

    # Coordinates (object space, metres)
    tc = node("ShaderNodeTexCoord", -1800, 0)
    mp = node("ShaderNodeMapping", -1600, 0)
    mp.inputs["Scale"].default_value = (1.0, 1.0, 1.0)
    L.new(tc.outputs["Object"], mp.inputs["Vector"])
    vec = mp.outputs["Vector"]

    # Domain-warped large patches (~ 0.3 m features)
    warp = noise(vec, 2.5, 3.0, 0.5, -1400, 400, 0.0)
    wmix = node("ShaderNodeMixRGB", -1200, 400)
    wmix.blend_type = 'ADD'
    wmix.inputs["Fac"].default_value = 0.35
    L.new(vec, wmix.inputs["Color1"])
    L.new(warp.outputs["Color"], wmix.inputs["Color2"])

    big = noise(wmix.outputs["Color"], 3.5, 6.0, 0.55, -1000, 400)
    mid = noise(vec, 14.0, 5.0, 0.6, -1000, 150)
    fine = noise(vec, 60.0, 4.0, 0.65, -1000, -100)

    # Combine: big patches + mid breakup + fine edge ragged
    s1 = math('MULTIPLY', big.outputs["Fac"], 0.7, -780, 400)
    s2 = math('MULTIPLY', mid.outputs["Fac"], 0.2, -780, 200)
    s3 = math('MULTIPLY', fine.outputs["Fac"], 0.1, -780, 0)
    a1 = math('ADD', s1.outputs[0], s2.outputs[0], -600, 300)
    a2 = math('ADD', a1.outputs[0], s3.outputs[0], -420, 250)

    # Rust mask: sharpish threshold, ragged edges
    mask_r = ramp(a2.outputs[0], [
        (0.46, (0, 0, 0, 1)),
        (0.54, (1, 1, 1, 1)),
    ], -240, 250)
    mask = mask_r.outputs["Color"]

    # Rust colour variation
    rv = noise(vec, 9.0, 5.0, 0.6, -1000, -400)
    rust_col = ramp(rv.outputs["Fac"], [
        (0.30, (0.20, 0.07, 0.03, 1)),
        (0.55, (0.45, 0.17, 0.05, 1)),
        (0.80, (0.62, 0.27, 0.07, 1)),
    ], -600, -400)

    # Steel colour variation (dark grey, slight streaking)
    sv = noise(vec, 25.0, 3.0, 0.5, -1000, -650)
    steel_col = ramp(sv.outputs["Fac"], [
        (0.35, (0.14, 0.145, 0.15, 1)),
        (0.65, (0.24, 0.245, 0.25, 1)),
    ], -600, -650)

    cmix = node("ShaderNodeMixRGB", -100, -300)
    L.new(mask, cmix.inputs["Fac"])
    L.new(steel_col.outputs["Color"], cmix.inputs["Color1"])
    L.new(rust_col.outputs["Color"], cmix.inputs["Color2"])

    # Roughness: steel smooth, rust rough
    rr = ramp(rv.outputs["Fac"], [
        (0.0, (0.80, 0.80, 0.80, 1)),
        (1.0, (0.95, 0.95, 0.95, 1)),
    ], -600, -900)
    sr = ramp(sv.outputs["Fac"], [
        (0.0, (0.28, 0.28, 0.28, 1)),
        (1.0, (0.45, 0.45, 0.45, 1)),
    ], -600, -1100)
    rmix = node("ShaderNodeMixRGB", -100, -600)
    L.new(mask, rmix.inputs["Fac"])
    L.new(sr.outputs["Color"], rmix.inputs["Color1"])
    L.new(rr.outputs["Color"], rmix.inputs["Color2"])

    # Metallic: steel 1, rust ~0.05
    mmix = math('SUBTRACT', 1.0, math('MULTIPLY', mask, 0.95, -300, -850).outputs[0], -100, -850, True)

    # Height: rust raised above steel, plus rust grain and pitting
    grain = noise(vec, 120.0, 3.0, 0.7, -1000, -900)
    rough_h = math('MULTIPLY', rv.outputs["Fac"], 0.5, -600, -1300)
    grain_h = math('MULTIPLY', grain.outputs["Fac"], 0.5, -600, -1450)
    rust_h = math('ADD', rough_h.outputs[0], grain_h.outputs[0], -400, -1350)
    rust_h2 = math('MULTIPLY', rust_h.outputs[0], mask, -250, -1350)
    base_h = math('MULTIPLY', mask, 0.6, -250, -1500)
    steel_grain = math('MULTIPLY', grain.outputs["Fac"], 0.08, -250, -1650)
    h1 = math('ADD', rust_h2.outputs[0], base_h.outputs[0], -80, -1400)
    h2 = math('ADD', h1.outputs[0], steel_grain.outputs[0], 80, -1450)

    bump = node("ShaderNodeBump", 250, -1200)
    bump.inputs["Strength"].default_value = 0.6
    bump.inputs["Distance"].default_value = 0.01
    L.new(h2.outputs[0], bump.inputs["Height"])

    bsdf = node("ShaderNodeBsdfPrincipled", 500, 0)
    L.new(cmix.outputs["Color"], bsdf.inputs["Base Color"])
    L.new(rmix.outputs["Color"], bsdf.inputs["Roughness"])
    L.new(mmix.outputs[0], bsdf.inputs["Metallic"])
    L.new(bump.outputs["Normal"], bsdf.inputs["Normal"])

    out = node("ShaderNodeOutputMaterial", 800, 0)
    L.new(bsdf.outputs["BSDF"], out.inputs["Surface"])
    return mat
