import bpy

PLANK_W = 0.12


def make_material():
    mat = bpy.data.materials.new("OakPlanks")
    mat.use_nodes = True
    nt = mat.node_tree
    nt.nodes.clear()
    N = nt.nodes
    L = nt.links

    def node(t, x, y, **props):
        n = N.new(t)
        n.location = (x, y)
        for k, v in props.items():
            setattr(n, k, v)
        return n

    def math(op, a=None, b=None, x=0, y=0, clamp=False):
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

    def combine(xv, yv, zv, x=0, y=0):
        n = node("ShaderNodeCombineXYZ", x, y)
        for i, v in enumerate((xv, yv, zv)):
            if isinstance(v, (int, float)):
                n.inputs[i].default_value = v
            else:
                L.new(v, n.inputs[i])
        return n.outputs[0]

    def ramp(fac, stops, x=0, y=0):
        n = node("ShaderNodeValToRGB", x, y)
        cr = n.color_ramp
        while len(cr.elements) > len(stops):
            cr.elements.remove(cr.elements[-1])
        while len(cr.elements) < len(stops):
            cr.elements.new(0.5)
        for e, (p, c) in zip(cr.elements, stops):
            e.position = p
            e.color = c
        L.new(fac, n.inputs[0])
        return n.outputs[0]

    def maprange(v, a, b, c=0.0, d=1.0, x=0, y=0):
        n = node("ShaderNodeMapRange", x, y)
        n.clamp = True
        L.new(v, n.inputs[0])
        n.inputs[1].default_value = a
        n.inputs[2].default_value = b
        n.inputs[3].default_value = c
        n.inputs[4].default_value = d
        return n.outputs[0]

    # ---- coordinates
    tc = node("ShaderNodeTexCoord", -2000, 0)
    sep = node("ShaderNodeSeparateXYZ", -1800, 0)
    L.new(tc.outputs["Object"], sep.inputs[0])
    X, Y, Z = sep.outputs[0], sep.outputs[1], sep.outputs[2]

    # ---- plank layout (planks run along X, width across Y)
    pf = math("DIVIDE", Y, PLANK_W, -1600, 300)
    idx = math("FLOOR", pf, None, -1400, 300)
    frac = math("SUBTRACT", pf, idx, -1200, 300)
    inv = math("SUBTRACT", 1.0, frac, -1000, 300)
    edge = math("MINIMUM", frac, inv, -800, 300)
    # ~1.2 mm full gap, softened edge
    wood = maprange(edge, 0.010, 0.022, 0.0, 1.0, -600, 300)

    # per-plank random values
    pv = combine(idx, 3.7, 1.3, -1400, 500)
    wn = node("ShaderNodeTexWhiteNoise", -1200, 500, noise_dimensions='3D')
    L.new(pv, wn.inputs[0])
    rnd = wn.outputs[0]
    pv2 = combine(idx, 11.1, 5.9, -1400, 700)
    wn2 = node("ShaderNodeTexWhiteNoise", -1200, 700, noise_dimensions='3D')
    L.new(pv2, wn2.inputs[0])
    rnd2 = wn2.outputs[0]

    off = math("MULTIPLY", rnd, 40.0, -1000, 500)
    off2 = math("MULTIPLY", rnd2, 40.0, -1000, 700)

    # ---- grain: stretched along X
    gx = math("ADD", math("MULTIPLY", X, 1.2, -1600, -100), off, -1400, -100)
    gy = math("MULTIPLY", Y, 55.0, -1400, -250)
    gz = math("ADD", math("MULTIPLY", Z, 55.0, -1600, -400), off2, -1400, -400)
    gvec = combine(gx, gy, gz, -1200, -250)
    grain_n = node("ShaderNodeTexNoise", -1000, -250, noise_dimensions='3D')
    grain_n.inputs["Scale"].default_value = 1.0
    grain_n.inputs["Detail"].default_value = 6.0
    grain_n.inputs["Roughness"].default_value = 0.6
    grain_n.inputs["Distortion"].default_value = 0.4
    L.new(gvec, grain_n.inputs["Vector"])

    # fine long streaks
    sx = math("ADD", math("MULTIPLY", X, 0.5, -1600, -600), off, -1400, -600)
    sy = math("MULTIPLY", Y, 160.0, -1400, -750)
    sz = math("MULTIPLY", Z, 160.0, -1400, -900)
    svec = combine(sx, sy, sz, -1200, -750)
    streak = node("ShaderNodeTexNoise", -1000, -750, noise_dimensions='3D')
    streak.inputs["Scale"].default_value = 1.0
    streak.inputs["Detail"].default_value = 3.0
    streak.inputs["Roughness"].default_value = 0.5
    L.new(svec, streak.inputs["Vector"])

    # growth-ring bands: wave across Y/Z distorted by noise
    wvec = combine(math("MULTIPLY", X, 0.8, -1600, -1100),
                   math("ADD", math("MULTIPLY", Y, 1.0, -1600, -1200), off2, -1400, -1200),
                   math("MULTIPLY", Z, 1.0, -1400, -1300), -1200, -1150)
    wave = node("ShaderNodeTexWave", -1000, -1150, wave_type='BANDS',
                bands_direction='Y', wave_profile='SAW')
    wave.inputs["Scale"].default_value = 22.0
    wave.inputs["Distortion"].default_value = 5.0
    wave.inputs["Detail"].default_value = 2.0
    wave.inputs["Detail Scale"].default_value = 1.5
    L.new(wvec, wave.inputs["Vector"])

    g_sum = math("ADD",
                 math("MULTIPLY", grain_n.outputs["Fac"], 0.45, -800, -250),
                 math("ADD",
                      math("MULTIPLY", streak.outputs["Fac"], 0.25, -800, -750),
                      math("MULTIPLY", wave.outputs["Fac"], 0.30, -800, -1150),
                      -600, -900),
                 -400, -500)
    grain = maprange(g_sum, 0.25, 0.75, 0.0, 1.0, -200, -500)

    # ---- knots
    kx = math("ADD", math("MULTIPLY", X, 3.0, -1600, 900), off, -1400, 900)
    ky = math("ADD", math("MULTIPLY", Y, 3.0, -1600, 1000), off2, -1400, 1000)
    kz = math("MULTIPLY", Z, 3.0, -1400, 1100)
    kvec = combine(kx, ky, kz, -1200, 1000)
    vor = node("ShaderNodeTexVoronoi", -1000, 1000, voronoi_dimensions='3D',
               feature='F1')
    vor.inputs["Scale"].default_value = 1.0
    vor.inputs["Randomness"].default_value = 1.0
    L.new(kvec, vor.inputs["Vector"])
    kmask_n = node("ShaderNodeTexNoise", -1000, 1250, noise_dimensions='3D')
    kmask_n.inputs["Scale"].default_value = 0.8
    kmask_n.inputs["Detail"].default_value = 1.0
    kv2 = combine(math("MULTIPLY", X, 0.9, -1400, 1250), math("ADD", Y, off, -1400, 1350), Z, -1200, 1300)
    L.new(kv2, kmask_n.inputs["Vector"])
    kkeep = maprange(kmask_n.outputs["Fac"], 0.55, 0.62, 0.0, 1.0, -800, 1250)
    kdist = vor.outputs["Distance"]
    kcore = maprange(kdist, 0.16, 0.06, 0.0, 1.0, -800, 1000)
    kring = maprange(kdist, 0.40, 0.12, 0.0, 1.0, -800, 1100)
    knot = math("MULTIPLY", kcore, kkeep, -600, 1000)
    knot_halo = math("MULTIPLY", kring, kkeep, -600, 1150)

    # ---- colour
    plank_tone = math("MULTIPLY", math("SUBTRACT", rnd, 0.5, -800, 500), 0.25, -600, 500)
    tone = math("ADD", grain, plank_tone, -400, 400)
    tone = math("ADD", tone, math("MULTIPLY", knot_halo, 0.35, -300, 1150), -200, 400)
    wood_col = ramp(tone, [(0.0, (0.60, 0.40, 0.20, 1.0)),
                           (0.55, (0.52, 0.33, 0.15, 1.0)),
                           (1.0, (0.36, 0.21, 0.09, 1.0))], 0, 400)

    mix_k = node("ShaderNodeMix", 200, 400, data_type='RGBA')
    L.new(knot, mix_k.inputs[0])
    L.new(wood_col, mix_k.inputs[6])
    mix_k.inputs[7].default_value = (0.17, 0.09, 0.04, 1.0)

    mix_g = node("ShaderNodeMix", 400, 400, data_type='RGBA')
    L.new(wood, mix_g.inputs[0])
    mix_g.inputs[6].default_value = (0.02, 0.012, 0.008, 1.0)
    L.new(mix_k.outputs[2], mix_g.inputs[7])

    # ---- roughness (satin ~0.4)
    r_w = math("ADD", 0.36, math("MULTIPLY", grain, 0.10, 0, 100), 0, 150)
    r_w = math("ADD", r_w, math("MULTIPLY", knot, 0.08, 0, 50), 100, 150)
    rough = math("ADD", math("MULTIPLY", r_w, wood, 200, 150),
                 math("MULTIPLY", math("SUBTRACT", 1.0, wood, 100, 0), 0.8, 200, 0),
                 400, 100)

    # ---- bump
    h = math("ADD", math("MULTIPLY", grain, 0.12, 0, -200),
             math("MULTIPLY", knot, -0.1, 0, -300), 200, -250)
    h = math("ADD", h, 0.5, 300, -250)
    h = math("MULTIPLY", h, wood, 500, -250)
    bump = node("ShaderNodeBump", 700, -250)
    bump.inputs["Strength"].default_value = 0.6
    bump.inputs["Distance"].default_value = 0.004
    L.new(h, bump.inputs["Height"])

    # ---- shader
    bsdf = node("ShaderNodeBsdfPrincipled", 900, 200)
    L.new(mix_g.outputs[2], bsdf.inputs["Base Color"])
    L.new(rough, bsdf.inputs["Roughness"])
    bsdf.inputs["Metallic"].default_value = 0.0
    L.new(bump.outputs["Normal"], bsdf.inputs["Normal"])
    out = node("ShaderNodeOutputMaterial", 1200, 200)
    L.new(bsdf.outputs["BSDF"], out.inputs["Surface"])

    return mat
