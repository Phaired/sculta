import bpy


def make_material():
    mat = bpy.data.materials.new("OakPlanks")
    mat.use_nodes = True
    nt = mat.node_tree
    nodes, links = nt.nodes, nt.links
    nodes.clear()

    def new(idname, x, y, **props):
        n = nodes.new(idname)
        n.location = (x, y)
        for k, v in props.items():
            setattr(n, k, v)
        return n

    def link(a, ao, b, bi):
        links.new(a.outputs[ao], b.inputs[bi])

    def math(op, a=None, b=None, x=0, y=0, clamp=False):
        n = new("ShaderNodeMath", x, y, operation=op)
        n.use_clamp = clamp
        for i, v in enumerate((a, b)):
            if v is None:
                continue
            if isinstance(v, (int, float)):
                n.inputs[i].default_value = v
            else:
                link(v[0], v[1], n, i)
        return n

    def ramp(src, stops, x=0, y=0):
        r = new("ShaderNodeValToRGB", x, y)
        el = r.color_ramp.elements
        while len(el) < len(stops):
            el.new(0.5)
        for e, (p, c) in zip(el, stops):
            e.position = p
            e.color = c
        link(src[0], src[1], r, "Fac")
        return r

    def mixrgb(fac, c1, c2, x=0, y=0, blend="MIX"):
        m = new("ShaderNodeMixRGB", x, y, blend_type=blend)
        if isinstance(fac, (int, float)):
            m.inputs[0].default_value = fac
        else:
            link(fac[0], fac[1], m, 0)
        for i, c in ((1, c1), (2, c2)):
            if isinstance(c, tuple) and len(c) == 4 and not hasattr(c[0], "name"):
                m.inputs[i].default_value = c
            else:
                link(c[0], c[1], m, i)
        return m

    # ---- coordinates ----
    tc = new("ShaderNodeTexCoord", -2400, 0)
    sep = new("ShaderNodeSeparateXYZ", -2200, 0)
    link(tc, "Object", sep, "Vector")
    X, Y, Z = (sep, "X"), (sep, "Y"), (sep, "Z")

    # ---- plank layout: planks stripe across Y, run along X ----
    plank_w = 0.12
    yn = math("DIVIDE", Y, plank_w, -2000, 300)
    pid = math("FLOOR", (yn, 0), None, -1850, 300)
    v = math("FRACT", (yn, 0), None, -1850, 150)
    dv = math("SUBTRACT", (v, 0), 0.5, -1700, 150)
    ad = math("ABSOLUTE", (dv, 0), None, -1550, 150)
    # 0 inside plank, 1 inside gap (gap ~3 mm wide total)
    gap = ramp((ad, 0), [(0.483, (0, 0, 0, 1)), (0.490, (1, 1, 1, 1))], -1400, 150)

    # per-plank random value
    pvec = new("ShaderNodeCombineXYZ", -1700, 450)
    link(pid, 0, pvec, "X")
    pvec.inputs[1].default_value = 7.31
    pvec.inputs[2].default_value = 2.17
    rnd = new("ShaderNodeTexWhiteNoise", -1550, 450, noise_dimensions="3D")
    link(pvec, "Vector", rnd, "Vector")
    r = (rnd, "Value")
    off = math("MULTIPLY", r, 40.0, -1350, 450)
    tint = math("MULTIPLY", r, 0.25, -1350, 550)
    tint2 = math("ADD", (tint, 0), 0.88, -1200, 550)

    # ---- grain ----
    yz = math("ADD", Y, Z, -2000, -100)
    xs = math("MULTIPLY", X, 0.35, -2000, -250)
    xo = math("ADD", (xs, 0), (off, 0), -1850, -250)
    gvec = new("ShaderNodeCombineXYZ", -1700, -150)
    link(xo, 0, gvec, "X")
    link(yz, 0, gvec, "Y")
    gvec.inputs[2].default_value = 0.0
    wave = new("ShaderNodeTexWave", -1500, -150, wave_type="BANDS",
               bands_direction="X", wave_profile="SIN")
    # bands_direction X -> variation measured along vector X; swap so rings run along length
    wave.bands_direction = "Y"
    wave.inputs["Scale"].default_value = 45.0
    wave.inputs["Distortion"].default_value = 7.0
    wave.inputs["Detail"].default_value = 3.0
    wave.inputs["Detail Scale"].default_value = 1.5
    wave.inputs["Detail Roughness"].default_value = 0.6
    link(gvec, "Vector", wave, "Vector")

    # fine streaks, stretched along X
    sx = math("MULTIPLY", (xo, 0), 4.0, -1850, -450)
    syz = math("MULTIPLY", (yz, 0), 220.0, -1850, -600)
    svec = new("ShaderNodeCombineXYZ", -1700, -500)
    link(sx, 0, svec, "X")
    link(syz, 0, svec, "Y")
    svec.inputs[2].default_value = 0.0
    streak = new("ShaderNodeTexNoise", -1500, -500, noise_dimensions="3D")
    streak.inputs["Scale"].default_value = 1.0
    streak.inputs["Detail"].default_value = 4.0
    streak.inputs["Roughness"].default_value = 0.6
    link(svec, "Vector", streak, "Vector")

    wave_r = ramp((wave, "Color"), [(0.25, (0, 0, 0, 1)), (0.75, (1, 1, 1, 1))], -1250, -150)
    grain = mixrgb(0.35, (wave_r, "Color"), (streak, "Fac"), -1000, -250)

    # ---- knots: sparse voronoi blobs, slightly stretched along grain ----
    kx = math("MULTIPLY", X, 0.6, -2000, -800)
    kvec = new("ShaderNodeCombineXYZ", -1850, -800)
    link(kx, 0, kvec, "X")
    link(Y, 0, kvec, "Y")
    link(Z, 0, kvec, "Z")
    vor = new("ShaderNodeTexVoronoi", -1650, -800, voronoi_dimensions="3D", feature="F1")
    vor.inputs["Scale"].default_value = 1.6
    vor.inputs["Randomness"].default_value = 1.0
    link(kvec, "Vector", vor, "Vector")
    # keep only a fraction of cells having a knot
    cellrnd = new("ShaderNodeTexWhiteNoise", -1650, -1000, noise_dimensions="3D")
    link(vor, "Position", cellrnd, "Vector")
    keep = ramp((cellrnd, "Value"), [(0.55, (0, 0, 0, 1)), (0.6, (1, 1, 1, 1))], -1450, -1000)
    kmask = ramp((vor, "Distance"), [(0.0, (1, 1, 1, 1)), (0.07, (0.8, 0.8, 0.8, 1)),
                                      (0.11, (0.25, 0.25, 0.25, 1)), (0.17, (0, 0, 0, 1))],
                 -1450, -800)
    knot = new("ShaderNodeMixRGB", -1200, -850, blend_type="MULTIPLY")
    knot.inputs[0].default_value = 1.0
    link(kmask, "Color", knot, 1)
    link(keep, "Color", knot, 2)
    kn = (knot, 0)

    # ---- colour ----
    light = (0.62, 0.40, 0.19, 1.0)
    dark = (0.40, 0.22, 0.09, 1.0)
    knotc = (0.16, 0.08, 0.03, 1.0)
    gapc = (0.012, 0.007, 0.004, 1.0)

    base = mixrgb((grain, 0), light, dark, -750, 0)
    tinted = mixrgb(1.0, (base, 0), (tint2, 0), -550, 0, blend="MULTIPLY")
    withknot = mixrgb(kn, (tinted, 0), knotc, -350, 0)
    final = mixrgb((gap, "Color"), (withknot, 0), gapc, -150, 0)

    # ---- roughness ----
    rg = mixrgb((grain, 0), (0.38, 0.38, 0.38, 1), (0.50, 0.50, 0.50, 1), -750, -300)
    rg2 = mixrgb((gap, "Color"), (rg, 0), (0.85, 0.85, 0.85, 1), -350, -300)

    # ---- height ----
    gh = math("MULTIPLY", (grain, 0), 0.25, -750, -650)
    hk = math("MULTIPLY", kn, 0.3, -750, -750)
    h1 = math("SUBTRACT", (gh, 0), (hk, 0), -550, -650)
    h2 = math("ADD", (h1, 0), 0.7, -400, -650)
    ginv = math("SUBTRACT", 1.0, (gap, "Color"), -550, -850)
    height = math("MULTIPLY", (h2, 0), (ginv, 0), -250, -700)

    bump = new("ShaderNodeBump", 100, -600)
    bump.inputs["Strength"].default_value = 0.6
    bump.inputs["Distance"].default_value = 0.01
    link(height, 0, bump, "Height")

    # ---- shader ----
    bsdf = new("ShaderNodeBsdfPrincipled", 350, 0)
    link(final, "Color", bsdf, "Base Color")
    link(rg2, "Color", bsdf, "Roughness")
    bsdf.inputs["Metallic"].default_value = 0.0
    bsdf.inputs["Specular"].default_value = 0.5
    link(bump, "Normal", bsdf, "Normal")

    out = new("ShaderNodeOutputMaterial", 650, 0)
    link(bsdf, "BSDF", out, "Surface")
    return mat
