import bpy


def make_material():
    mat = bpy.data.materials.new("RustedSteel")
    mat.use_nodes = True
    nt = mat.node_tree
    nt.nodes.clear()
    N = nt.nodes
    L = nt.links

    def node(idname, x, y):
        n = N.new(idname)
        n.location = (x, y)
        return n

    def noise(scale, detail, rough, distortion, x, y, w=0.0):
        n = node("ShaderNodeTexNoise", x, y)
        n.noise_dimensions = '4D'
        n.inputs["Scale"].default_value = scale
        n.inputs["Detail"].default_value = detail
        n.inputs["Roughness"].default_value = rough
        n.inputs["Distortion"].default_value = distortion
        n.inputs["W"].default_value = w
        L.new(mapping.outputs["Vector"], n.inputs["Vector"])
        return n

    def math(op, a, b, x, y, clamp=False):
        m = node("ShaderNodeMath", x, y)
        m.operation = op
        m.use_clamp = clamp
        for i, v in enumerate((a, b)):
            if isinstance(v, (int, float)):
                m.inputs[i].default_value = v
            else:
                L.new(v, m.inputs[i])
        return m

    def ramp(src, stops, x, y):
        r = node("ShaderNodeValToRGB", x, y)
        e = r.color_ramp.elements
        e[0].position = stops[0][0]
        e[0].color = stops[0][1]
        e[1].position = stops[-1][0]
        e[1].color = stops[-1][1]
        for p, c in stops[1:-1]:
            el = e.new(p)
            el.color = c
        L.new(src, r.inputs["Fac"])
        return r

    out = node("ShaderNodeOutputMaterial", 1800, 0)
    bsdf = node("ShaderNodeBsdfPrincipled", 1500, 0)
    L.new(bsdf.outputs["BSDF"], out.inputs["Surface"])

    tc = node("ShaderNodeTexCoord", -1400, 0)
    mapping = node("ShaderNodeMapping", -1200, 0)
    L.new(tc.outputs["Object"], mapping.inputs["Vector"])

    # Rust patch mask: large warped blobs + mid detail, hard-ish edge
    big = noise(3.0, 5.0, 0.55, 0.6, -900, 400, 1.3)
    mid = noise(11.0, 6.0, 0.6, 0.2, -900, 150, 4.1)
    bigw = math('MULTIPLY', big.outputs["Fac"], 0.72, -650, 400)
    midw = math('MULTIPLY', mid.outputs["Fac"], 0.28, -650, 250)
    comb = math('ADD', bigw.outputs["Value"], midw.outputs["Value"], -450, 330)
    mask_r = ramp(comb.outputs["Value"],
                  [(0.47, (0, 0, 0, 1)), (0.55, (1, 1, 1, 1))], -250, 330)
    mask = mask_r.outputs["Color"]

    # Rust colour variation
    cvar = noise(22.0, 4.0, 0.6, 0.3, -900, -100, 7.7)
    rust_col = ramp(cvar.outputs["Fac"],
                    [(0.3, (0.20, 0.060, 0.020, 1)),
                     (0.55, (0.45, 0.16, 0.045, 1)),
                     (0.8, (0.62, 0.27, 0.07, 1))], -650, -100)

    # Bare steel: dark grey with faint streaking variation
    svar = noise(40.0, 3.0, 0.5, 0.0, -900, -350, 2.2)
    steel_col = ramp(svar.outputs["Fac"],
                     [(0.35, (0.16, 0.165, 0.175, 1)),
                      (0.7, (0.24, 0.25, 0.26, 1))], -650, -350)

    mixc = node("ShaderNodeMix", -100, -100)
    mixc.data_type = 'RGBA'
    L.new(mask, mixc.inputs["Factor"])
    L.new(steel_col.outputs["Color"], mixc.inputs["A"])
    L.new(rust_col.outputs["Color"], mixc.inputs["B"])
    L.new(mixc.outputs["Result"], bsdf.inputs["Base Color"])

    # Metallic: steel metallic, rust mostly not
    met = ramp(mask, [(0.0, (0.95, 0.95, 0.95, 1)), (1.0, (0.05, 0.05, 0.05, 1))],
               -100, -400)
    L.new(met.outputs["Color"], bsdf.inputs["Metallic"])

    # Roughness: smooth steel, rough rust with fine variation
    rn = noise(60.0, 5.0, 0.65, 0.0, -900, -600, 9.3)
    rr = ramp(rn.outputs["Fac"], [(0.3, (0.0, 0.0, 0.0, 1)), (0.7, (1, 1, 1, 1))],
              -650, -600)
    steel_r = math('MULTIPLY_ADD', rr.outputs["Color"], 0.2, 0.25, -400, -600)
    rust_r = math('MULTIPLY_ADD', rr.outputs["Color"], 0.15, 0.8, -400, -750)
    rmix = node("ShaderNodeMix", -100, -650)
    rmix.data_type = 'FLOAT'
    L.new(mask, rmix.inputs["Factor"])
    L.new(steel_r.outputs["Value"], rmix.inputs["A"])
    L.new(rust_r.outputs["Value"], rmix.inputs["B"])
    L.new(rmix.outputs["Result"], bsdf.inputs["Roughness"])

    # Relief: rust raised, plus pitted fine grain mostly in rust
    fine = noise(90.0, 6.0, 0.7, 0.0, -900, -900, 5.5)
    fine_w = math('MULTIPLY', fine.outputs["Fac"], 0.35, -650, -900)
    mask_w = math('MULTIPLY', mask, 0.65, -450, -900)
    h_add = math('ADD', fine_w.outputs["Value"], mask_w.outputs["Value"], -250, -900)
    # fine grain weaker on bare steel
    grain = math('MULTIPLY', fine.outputs["Fac"], 0.08, -450, -1050)
    hmix = node("ShaderNodeMix", -50, -950)
    hmix.data_type = 'FLOAT'
    L.new(mask, hmix.inputs["Factor"])
    h_steel = math('ADD', grain.outputs["Value"], 0.0, -250, -1050)
    L.new(h_steel.outputs["Value"], hmix.inputs["A"])
    L.new(h_add.outputs["Value"], hmix.inputs["B"])

    bump = node("ShaderNodeBump", 1200, -500)
    bump.inputs["Strength"].default_value = 0.8
    bump.inputs["Distance"].default_value = 0.01
    L.new(hmix.outputs["Result"], bump.inputs["Height"])
    L.new(bump.outputs["Normal"], bsdf.inputs["Normal"])

    return mat
