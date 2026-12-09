import bpy


def make_material():
    mat = bpy.data.materials.new("RustedSteelPlate")
    mat.use_nodes = True
    nt = mat.node_tree
    nt.nodes.clear()
    N = nt.nodes
    L = nt.links

    def node(t, x, y, **kw):
        n = N.new(t)
        n.location = (x, y)
        for k, v in kw.items():
            setattr(n, k, v)
        return n

    def noise(x, y, scale, detail, rough=0.5, distortion=0.0):
        n = node("ShaderNodeTexNoise", x, y)
        n.noise_dimensions = '3D'
        n.inputs["Scale"].default_value = scale
        n.inputs["Detail"].default_value = detail
        n.inputs["Roughness"].default_value = rough
        n.inputs["Distortion"].default_value = distortion
        L.new(coord.outputs["Object"], n.inputs["Vector"])
        return n

    def ramp(x, y, stops, src):
        r = node("ShaderNodeValToRGB", x, y)
        el = r.color_ramp.elements
        el[0].position = stops[0][0]
        el[0].color = (stops[0][1],) * 3 + (1,)
        el[1].position = stops[1][0]
        el[1].color = (stops[1][1],) * 3 + (1,)
        L.new(src, r.inputs["Fac"])
        return r

    def mixf(x, y, fac, a, b):
        m = node("ShaderNodeMix", x, y, data_type='FLOAT')
        L.new(fac, m.inputs[0])
        for idx, v in ((2, a), (3, b)):
            if isinstance(v, (int, float)):
                m.inputs[idx].default_value = v
            else:
                L.new(v, m.inputs[idx])
        return m.outputs[0]

    coord = node("ShaderNodeTexCoord", -1600, 0)

    # --- rust mask: large patches (~25 cm) with distorted, ragged edges ---
    big = noise(-1400, 400, 5.0, 6.0, 0.55, 0.6)
    fine = noise(-1400, 150, 40.0, 5.0, 0.6)
    mixed = mixf(-1150, 300, 0.25, big.outputs["Fac"], fine.outputs["Fac"])
    mask_r = ramp(-950, 300, [(0.46, 0.0), (0.56, 1.0)], mixed)
    mask = mask_r.outputs["Color"]
    mask_f = node("ShaderNodeSeparateColor", -750, 300)
    L.new(mask, mask_f.inputs[0])
    m = mask_f.outputs[0]

    # --- colour ---
    rust_n = noise(-1400, -100, 14.0, 6.0, 0.6)
    rust_c = node("ShaderNodeValToRGB", -1100, -100)
    ce = rust_c.color_ramp.elements
    ce[0].position = 0.3
    ce[0].color = (0.17, 0.055, 0.02, 1)
    ce[1].position = 0.7
    ce[1].color = (0.55, 0.20, 0.05, 1)
    mid = ce.new(0.5)
    mid.color = (0.33, 0.11, 0.035, 1)
    L.new(rust_n.outputs["Fac"], rust_c.inputs["Fac"])

    steel_n = noise(-1400, -400, 30.0, 4.0, 0.5)
    steel_c = node("ShaderNodeValToRGB", -1100, -400)
    se = steel_c.color_ramp.elements
    se[0].position = 0.35
    se[0].color = (0.16, 0.165, 0.175, 1)
    se[1].position = 0.65
    se[1].color = (0.27, 0.275, 0.29, 1)
    L.new(steel_n.outputs["Fac"], steel_c.inputs["Fac"])

    col = node("ShaderNodeMix", -600, -100, data_type='RGBA')
    L.new(m, col.inputs[0])
    L.new(steel_c.outputs["Color"], col.inputs[6])
    L.new(rust_c.outputs["Color"], col.inputs[7])

    # --- roughness ---
    rr = ramp(-1100, -700, [(0.3, 0.75), (0.7, 1.0)], rust_n.outputs["Fac"])
    sr = ramp(-1100, -950, [(0.3, 0.22), (0.7, 0.42)], steel_n.outputs["Fac"])
    sep_r = node("ShaderNodeSeparateColor", -850, -700)
    sep_s = node("ShaderNodeSeparateColor", -850, -950)
    L.new(rr.outputs["Color"], sep_r.inputs[0])
    L.new(sr.outputs["Color"], sep_s.inputs[0])
    rough = mixf(-600, -800, m, sep_s.outputs[0], sep_r.outputs[0])

    # --- metallic: bare steel fully metal, rust mostly dielectric ---
    metal = mixf(-600, -1000, m, 1.0, 0.08)

    # --- height: rust raised, with fine pitting/grain ---
    grain = noise(-1400, -1200, 90.0, 4.0, 0.6)
    h_rust = mixf(-950, -1150, grain.outputs["Fac"], 0.55, 1.0)
    h_steel = mixf(-950, -1300, grain.outputs["Fac"], 0.0, 0.12)
    height = mixf(-600, -1250, m, h_steel, h_rust)

    bump = node("ShaderNodeBump", -350, -1000)
    bump.inputs["Strength"].default_value = 0.6
    bump.inputs["Distance"].default_value = 0.004
    L.new(height, bump.inputs["Height"])

    bsdf = node("ShaderNodeBsdfPrincipled", -50, 0)
    L.new(col.outputs[2], bsdf.inputs["Base Color"])
    L.new(rough, bsdf.inputs["Roughness"])
    L.new(metal, bsdf.inputs["Metallic"])
    L.new(bump.outputs["Normal"], bsdf.inputs["Normal"])

    out = node("ShaderNodeOutputMaterial", 250, 0)
    L.new(bsdf.outputs["BSDF"], out.inputs["Surface"])
    return mat
