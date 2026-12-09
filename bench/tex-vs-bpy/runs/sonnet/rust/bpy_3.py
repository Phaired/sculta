import bpy


def make_material():
    mat = bpy.data.materials.new("RustedSteelPlate")
    try:
        mat.use_nodes = True
    except Exception:
        pass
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

    def noise(x, y, scale, detail=5.0, rough=0.55, distortion=0.0, w=None):
        n = node("ShaderNodeTexNoise", x, y, noise_dimensions='3D')
        n.inputs["Scale"].default_value = scale
        n.inputs["Detail"].default_value = detail
        n.inputs["Roughness"].default_value = rough
        n.inputs["Distortion"].default_value = distortion
        if w is not None and "W" in n.inputs:
            n.inputs["W"].default_value = w
        L.new(mapping.outputs["Vector"], n.inputs["Vector"])
        return n

    def ramp(x, y, stops, src):
        r = node("ShaderNodeValToRGB", x, y)
        cr = r.color_ramp
        # ensure enough elements
        while len(cr.elements) < len(stops):
            cr.elements.new(0.5)
        for el, (pos, col) in zip(cr.elements, stops):
            el.position = pos
            el.color = col
        L.new(src, r.inputs["Fac"])
        return r

    def math(op, x, y, a, b=None, clamp=False):
        m = node("ShaderNodeMath", x, y, operation=op, use_clamp=clamp)
        for i, v in enumerate((a, b)):
            if v is None:
                continue
            if isinstance(v, (int, float)):
                m.inputs[i].default_value = v
            else:
                L.new(v, m.inputs[i])
        return m

    texco = node("ShaderNodeTexCoord", -1800, 0)
    mapping = node("ShaderNodeMapping", -1600, 0)
    mapping.inputs["Scale"].default_value = (1.0, 1.0, 1.0)
    L.new(texco.outputs["Object"], mapping.inputs["Vector"])

    # ---- Rust mask -------------------------------------------------------
    big = noise(-1400, 500, 3.0, detail=6.0, rough=0.6, distortion=0.6)
    mid = noise(-1400, 250, 14.0, detail=5.0, rough=0.6, distortion=0.2)
    fine = noise(-1400, 0, 60.0, detail=4.0, rough=0.6)

    # combine: big dominant, mid and fine break up the edges
    m1 = math('MULTIPLY', -1150, 450, big.outputs["Fac"], 0.75)
    m2 = math('MULTIPLY', -1150, 300, mid.outputs["Fac"], 0.25)
    s1 = math('ADD', -950, 400, m1.outputs[0], m2.outputs[0])
    m3 = math('MULTIPLY', -950, 250, fine.outputs["Fac"], 0.12)
    s2 = math('ADD', -750, 350, s1.outputs[0], m3.outputs[0])
    s3 = math('SUBTRACT', -550, 350, s2.outputs[0], 0.06)

    mask_r = ramp(-350, 350, [(0.40, (0, 0, 0, 1)), (0.52, (1, 1, 1, 1))],
                  s3.outputs[0])
    mask_r.color_ramp.interpolation = 'EASE'
    mask = mask_r.outputs["Color"]
    # Math wrapper to get a float
    mask_f = math('ADD', -150, 350, mask, 0.0, clamp=True)
    mask_f.inputs[0].default_value = 0.0
    L.new(mask, mask_f.inputs[0])
    maskv = mask_f.outputs[0]

    # ---- Colours ---------------------------------------------------------
    rust_var = noise(-1400, -300, 9.0, detail=6.0, rough=0.65, distortion=0.3)
    rust_col = ramp(-1100, -300, [
        (0.0, (0.12, 0.035, 0.012, 1.0)),
        (0.35, (0.34, 0.11, 0.03, 1.0)),
        (0.7, (0.5, 0.2, 0.05, 1.0)),
        (1.0, (0.58, 0.27, 0.07, 1.0)),
    ], rust_var.outputs["Fac"])

    steel_var = noise(-1400, -600, 25.0, detail=4.0, rough=0.5)
    steel_col = ramp(-1100, -600, [
        (0.0, (0.16, 0.165, 0.17, 1.0)),
        (1.0, (0.27, 0.275, 0.285, 1.0)),
    ], steel_var.outputs["Fac"])

    mix_col = node("ShaderNodeMix", -300, -300, data_type='RGBA')
    L.new(maskv, mix_col.inputs["Factor"])
    L.new(steel_col.outputs["Color"], mix_col.inputs[6])
    L.new(rust_col.outputs["Color"], mix_col.inputs[7])

    # ---- Roughness -------------------------------------------------------
    steel_rough = ramp(-1100, -900, [
        (0.0, (0.28, 0.28, 0.28, 1.0)),
        (1.0, (0.45, 0.45, 0.45, 1.0)),
    ], steel_var.outputs["Fac"])
    rust_rough = ramp(-1100, -1200, [
        (0.0, (0.78, 0.78, 0.78, 1.0)),
        (1.0, (0.95, 0.95, 0.95, 1.0)),
    ], fine.outputs["Fac"])
    mix_r = node("ShaderNodeMix", -300, -900, data_type='RGBA')
    L.new(maskv, mix_r.inputs["Factor"])
    L.new(steel_rough.outputs["Color"], mix_r.inputs[6])
    L.new(rust_rough.outputs["Color"], mix_r.inputs[7])

    # ---- Metallic --------------------------------------------------------
    metal = math('SUBTRACT', -300, -1200, 1.0, maskv)
    metal_f = math('MULTIPLY', -100, -1200, metal.outputs[0], 1.0, clamp=True)
    # rust keeps a tiny residual metalness; steel fully metallic
    metal_f2 = math('MULTIPLY_ADD', 100, -1200, metal_f.outputs[0], 0.92)
    metal_f2.inputs[2].default_value = 0.05

    # ---- Bump ------------------------------------------------------------
    # rust raised; rust is rough/pitted, steel has faint fine grain
    grain = noise(-1400, -1500, 120.0, detail=3.0, rough=0.5)
    pits = noise(-1400, -1750, 35.0, detail=6.0, rough=0.7, distortion=0.3)
    h_mask = math('MULTIPLY', -300, -1500, maskv, 0.6)
    h_pits = math('MULTIPLY', -300, -1650, pits.outputs["Fac"], 0.35)
    h_pits_m = math('MULTIPLY', -100, -1650, h_pits.outputs[0], maskv)
    h_grain = math('MULTIPLY', -300, -1800, grain.outputs["Fac"], 0.08)
    h1 = math('ADD', 100, -1500, h_mask.outputs[0], h_pits_m.outputs[0])
    h2 = math('ADD', 300, -1500, h1.outputs[0], h_grain.outputs[0])

    bump = node("ShaderNodeBump", 500, -1400)
    bump.inputs["Strength"].default_value = 0.8
    bump.inputs["Distance"].default_value = 0.01
    L.new(h2.outputs[0], bump.inputs["Height"])

    # ---- Shader ----------------------------------------------------------
    bsdf = node("ShaderNodeBsdfPrincipled", 700, 0)
    L.new(mix_col.outputs[2], bsdf.inputs["Base Color"])
    L.new(mix_r.outputs[2], bsdf.inputs["Roughness"])
    L.new(metal_f2.outputs[0], bsdf.inputs["Metallic"])
    L.new(bump.outputs["Normal"], bsdf.inputs["Normal"])

    out = node("ShaderNodeOutputMaterial", 1000, 0)
    L.new(bsdf.outputs["BSDF"], out.inputs["Surface"])

    return mat
