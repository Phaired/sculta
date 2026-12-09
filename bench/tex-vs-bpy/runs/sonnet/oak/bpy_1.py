import bpy


def make_material():
    mat = bpy.data.materials.new("OakPlanks")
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

    def link(a, ao, b, bi):
        L.new(a.outputs[ao], b.inputs[bi])

    def math(op, a=None, b=None, x=0, y=0, clamp=False):
        n = node("ShaderNodeMath", x, y, operation=op, use_clamp=clamp)
        for i, v in enumerate((a, b)):
            if v is None:
                continue
            if isinstance(v, (int, float)):
                n.inputs[i].default_value = v
            else:
                L.new(v, n.inputs[i])
        return n.outputs[0]

    def maprange(val, fmin, fmax, tmin=0.0, tmax=1.0, x=0, y=0):
        n = node("ShaderNodeMapRange", x, y)
        n.clamp = True
        L.new(val, n.inputs[0])
        n.inputs[1].default_value = fmin
        n.inputs[2].default_value = fmax
        n.inputs[3].default_value = tmin
        n.inputs[4].default_value = tmax
        return n.outputs[0]

    out = node("ShaderNodeOutputMaterial", 2400, 0)
    bsdf = node("ShaderNodeBsdfPrincipled", 2000, 0)
    link(bsdf, 0, out, 0)

    tc = node("ShaderNodeTexCoord", -2000, 0)
    sep = node("ShaderNodeSeparateXYZ", -1800, 0)
    L.new(tc.outputs["Object"], sep.inputs[0])
    X, Y, Z = sep.outputs[0], sep.outputs[1], sep.outputs[2]

    # Plank layout: planks run along X, 0.12 m wide across Y
    yw = math('DIVIDE', Y, 0.12, x=-1600, y=300)
    pid = math('FLOOR', yw, x=-1400, y=300)
    fr = math('SUBTRACT', yw, pid, x=-1400, y=200)  # 0..1 across plank
    edge = math('MINIMUM', fr, math('SUBTRACT', 1.0, fr, x=-1300, y=150), x=-1200, y=200)
    # gap width ~2.4 mm total (1.2 mm each side) of 120 mm
    gapmask = maprange(edge, 0.008, 0.014, 0.0, 1.0, x=-1000, y=200)

    # Per-plank random values
    def rnd(offset, y):
        wn = node("ShaderNodeTexWhiteNoise", -1200, y, noise_dimensions='1D')
        wn.inputs["W"].default_value = 0.0
        s = math('ADD', pid, offset, x=-1400, y=y)
        L.new(s, wn.inputs["W"])
        return wn.outputs["Value"]

    r1 = rnd(0.5, 50)
    r2 = rnd(17.3, -50)
    r3 = rnd(41.7, -150)

    # Per-plank shifted coordinates
    xs = math('ADD', X, math('MULTIPLY', r1, 5.0, x=-1100, y=0), x=-900, y=0)
    zs = math('ADD', Z, math('MULTIPLY', r2, 5.0, x=-1100, y=-80), x=-900, y=-80)

    # Grain: strongly stretched along X
    def grain_vec(xscale, yscale, zscale, x, y):
        c = node("ShaderNodeCombineXYZ", x, y)
        L.new(math('MULTIPLY', xs, xscale, x=x - 200, y=y + 40), c.inputs[0])
        L.new(math('MULTIPLY', Y, yscale, x=x - 200, y=y), c.inputs[1])
        L.new(math('MULTIPLY', zs, zscale, x=x - 200, y=y - 40), c.inputs[2])
        return c.outputs[0]

    # Ring-like distorted wave bands (growth rings), stretched along X
    v_wave = grain_vec(1.0, 1.0, 1.0, -600, 450)
    wave = node("ShaderNodeTexWave", -400, 450, wave_type='BANDS', bands_direction='Y',
                wave_profile='SAW')
    wave.inputs["Scale"].default_value = 30.0
    wave.inputs["Distortion"].default_value = 6.0
    wave.inputs["Detail"].default_value = 3.0
    wave.inputs["Detail Scale"].default_value = 1.0
    wave.inputs["Detail Roughness"].default_value = 0.6
    L.new(v_wave, wave.inputs["Vector"])
    # Blend in the z-direction by shifting with another coordinate: use a rotated mapping
    # via combine of (x*0.3, y+z, 0)
    cw = node("ShaderNodeCombineXYZ", -800, 450)
    L.new(math('MULTIPLY', xs, 0.15, x=-1000, y=480), cw.inputs[0])
    L.new(math('ADD', Y, math('MULTIPLY', zs, 0.5, x=-1000, y=420), x=-900, y=440), cw.inputs[1])
    L.new(cw.outputs[0], wave.inputs["Vector"])
    ring = wave.outputs["Fac"]

    # Fine fibres
    v_fine = grain_vec(0.8, 220.0, 220.0, -600, 150)
    nfine = node("ShaderNodeTexNoise", -400, 150, noise_dimensions='3D')
    nfine.inputs["Scale"].default_value = 1.0
    nfine.inputs["Detail"].default_value = 6.0
    nfine.inputs["Roughness"].default_value = 0.6
    L.new(v_fine, nfine.inputs["Vector"])
    fine = nfine.outputs["Fac"]

    # Low frequency colour variation
    v_low = grain_vec(1.5, 6.0, 6.0, -600, -150)
    nlow = node("ShaderNodeTexNoise", -400, -150, noise_dimensions='3D')
    nlow.inputs["Scale"].default_value = 1.0
    nlow.inputs["Detail"].default_value = 3.0
    L.new(v_low, nlow.inputs["Vector"])
    low = nlow.outputs["Fac"]

    # Knots: sparse voronoi cells, elongated along X
    cv = node("ShaderNodeCombineXYZ", -800, -450)
    L.new(math('MULTIPLY', X, 1.2, x=-1000, y=-420), cv.inputs[0])
    L.new(math('MULTIPLY', Y, 3.0, x=-1000, y=-480), cv.inputs[1])
    L.new(math('MULTIPLY', Z, 3.0, x=-1000, y=-540), cv.inputs[2])
    vor = node("ShaderNodeTexVoronoi", -500, -450, voronoi_dimensions='3D', feature='F1')
    vor.inputs["Scale"].default_value = 1.0
    vor.inputs["Randomness"].default_value = 1.0
    L.new(cv.outputs[0], vor.inputs["Vector"])
    vdist = vor.outputs["Distance"]
    # keep only some cells: use cell colour red channel
    sepc = node("ShaderNodeSeparateColor", -300, -550)
    L.new(vor.outputs["Color"], sepc.inputs[0])
    keep = maprange(sepc.outputs[0], 0.62, 0.66, 0.0, 1.0, x=-100, y=-550)
    # Slight distortion of knot shape with noise
    knot_core = maprange(vdist, 0.05, 0.15, 1.0, 0.0, x=-100, y=-450)
    knot = math('MULTIPLY', knot_core, keep, x=100, y=-450)
    # Rings around knots
    kr = math('SINE', math('MULTIPLY', vdist, 90.0, x=-100, y=-650), x=100, y=-650)
    kr = math('ADD', math('MULTIPLY', kr, 0.5, x=250, y=-650), 0.5, x=400, y=-650)
    knot_halo = maprange(vdist, 0.05, 0.30, 1.0, 0.0, x=-100, y=-750)
    knot_halo = math('MULTIPLY', knot_halo, keep, x=100, y=-750)

    # Grain intensity combined
    g = math('ADD', math('MULTIPLY', ring, 0.55, x=0, y=450),
             math('MULTIPLY', fine, 0.45, x=0, y=350), x=200, y=400)
    g = math('ADD', g, math('MULTIPLY', knot_halo, kr, x=500, y=-700), x=400, y=400)

    # Colour ramp: light warm brown -> darker brown lines
    ramp = node("ShaderNodeValToRGB", 650, 400)
    ramp.color_ramp.elements[0].position = 0.25
    ramp.color_ramp.elements[0].color = (0.50, 0.30, 0.13, 1.0)
    ramp.color_ramp.elements[1].position = 0.85
    ramp.color_ramp.elements[1].color = (0.78, 0.55, 0.30, 1.0)
    L.new(g, ramp.inputs[0])

    def mix(fac, a, b, x, y):
        m = node("ShaderNodeMix", x, y, data_type='RGBA')
        m.blend_type = 'MIX'
        if isinstance(fac, (int, float)):
            m.inputs[0].default_value = fac
        else:
            L.new(fac, m.inputs[0])
        L.new(a, m.inputs[6])
        if isinstance(b, tuple):
            m.inputs[7].default_value = b
        else:
            L.new(b, m.inputs[7])
        return m.outputs[2]

    # Per-plank tint variation (lighter/darker) and low-frequency variation
    tint = math('MULTIPLY', math('SUBTRACT', r3, 0.5, x=700, y=250), 0.5, x=850, y=250)
    low_c = math('ADD', math('MULTIPLY', math('SUBTRACT', low, 0.5, x=700, y=200), 0.3, x=850, y=200),
                 tint, x=1000, y=230)
    bright = node("ShaderNodeMix", 1150, 300, data_type='RGBA')
    bright.blend_type = 'MULTIPLY'
    bright.inputs[0].default_value = 1.0
    L.new(ramp.outputs[0], bright.inputs[6])
    bc = node("ShaderNodeCombineColor", 1000, 120)
    one = math('ADD', 1.0, low_c, x=1000, y=170)
    L.new(one, bc.inputs[0])
    L.new(one, bc.inputs[1])
    L.new(one, bc.inputs[2])
    L.new(bc.outputs[0], bright.inputs[7])
    col = bright.outputs[2]

    # Knots darker
    col = mix(math('MULTIPLY', knot, 0.9, x=1100, y=-300), col, (0.14, 0.07, 0.03, 1.0), 1400, 300)
    # Gaps near-black
    col = mix(math('SUBTRACT', 1.0, gapmask, x=1200, y=-100), col, (0.015, 0.009, 0.005, 1.0), 1600, 300)
    link_out = col

    L.new(link_out, bsdf.inputs["Base Color"])

    # Roughness: satin ~0.4, slightly varied by grain, rougher in gaps
    rough = math('ADD', 0.38, math('MULTIPLY', fine, 0.12, x=1200, y=-400), x=1400, y=-400)
    rough = math('ADD', rough, math('MULTIPLY', math('SUBTRACT', 1.0, gapmask, x=1400, y=-450), 0.4,
                                    x=1500, y=-450), x=1600, y=-400)
    L.new(rough, bsdf.inputs["Roughness"])
    bsdf.inputs["Metallic"].default_value = 0.0

    # Height: gaps recessed, grain pores subtle, knots slightly raised ring
    h = math('MULTIPLY', gapmask, math('ADD', 0.85, math('MULTIPLY', fine, 0.15, x=1300, y=-600),
                                       x=1400, y=-600), x=1600, y=-600)
    h = math('ADD', h, math('MULTIPLY', ring, 0.04, x=1500, y=-700), x=1700, y=-600)
    bump = node("ShaderNodeBump", 1800, -500)
    bump.inputs["Strength"].default_value = 1.0
    bump.inputs["Distance"].default_value = 0.003
    L.new(h, bump.inputs["Height"])
    L.new(bump.outputs["Normal"], bsdf.inputs["Normal"])

    return mat
