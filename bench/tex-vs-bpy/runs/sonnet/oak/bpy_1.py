import bpy


def make_material():
    mat = bpy.data.materials.new("OakPlanks")
    mat.use_nodes = True
    nt = mat.node_tree
    nodes, links = nt.nodes, nt.links
    nodes.clear()

    def link(src, dst):
        if isinstance(src, bpy.types.NodeSocket):
            links.new(src, dst)
        else:
            dst.default_value = src

    def math(op, a, b=0.0, clamp=False):
        n = nodes.new("ShaderNodeMath")
        n.operation = op
        n.use_clamp = clamp
        link(a, n.inputs[0])
        link(b, n.inputs[1])
        return n.outputs[0]

    def combine(x, y, z):
        n = nodes.new("ShaderNodeCombineXYZ")
        link(x, n.inputs[0])
        link(y, n.inputs[1])
        link(z, n.inputs[2])
        return n.outputs[0]

    def map_range(v, a, b, c, d):
        n = nodes.new("ShaderNodeMapRange")
        n.clamp = True
        link(v, n.inputs[0])
        n.inputs[1].default_value = a
        n.inputs[2].default_value = b
        n.inputs[3].default_value = c
        n.inputs[4].default_value = d
        return n.outputs[0]

    def mix(fac, c1, c2):
        n = nodes.new("ShaderNodeMixRGB")
        link(fac, n.inputs[0])
        link(c1, n.inputs[1])
        link(c2, n.inputs[2])
        return n.outputs[0]

    # --- coordinates (object space, metres) ---
    tc = nodes.new("ShaderNodeTexCoord")
    sep = nodes.new("ShaderNodeSeparateXYZ")
    links.new(tc.outputs["Object"], sep.inputs[0])
    X, Y, Z = sep.outputs[0], sep.outputs[1], sep.outputs[2]

    # --- plank layout: 12 cm wide, running along Y ---
    u = math("DIVIDE", X, 0.12)
    pid = math("FLOOR", u)
    frac = math("SUBTRACT", u, pid)
    edge = math("MINIMUM", frac, math("SUBTRACT", 1.0, frac))
    gap = math("LESS_THAN", edge, 0.007)  # ~1.7 mm gap

    # per-plank random value
    wn = nodes.new("ShaderNodeTexWhiteNoise")
    wn.noise_dimensions = "3D"
    links.new(combine(math("MULTIPLY", pid, 1.7), 3.1, 7.3), wn.inputs["Vector"])
    rnd = wn.outputs["Value"]
    rnd2 = math("MULTIPLY", math("ADD", rnd, 0.37), 1.0)

    # --- grain: stretched wave rings + fine streaks ---
    wvec = combine(
        math("ADD", X, math("MULTIPLY", rnd, 3.0)),
        math("MULTIPLY", Y, 0.12),
        math("ADD", math("MULTIPLY", Z, 0.12), math("MULTIPLY", rnd, 20.0)),
    )
    wave = nodes.new("ShaderNodeTexWave")
    wave.wave_type = "BANDS"
    wave.bands_direction = "X"
    wave.wave_profile = "SIN"
    wave.inputs["Scale"].default_value = 28.0
    wave.inputs["Distortion"].default_value = 4.0
    wave.inputs["Detail"].default_value = 2.0
    wave.inputs["Detail Scale"].default_value = 1.5
    wave.inputs["Detail Roughness"].default_value = 0.6
    links.new(wvec, wave.inputs["Vector"])

    fvec = combine(
        X,
        math("MULTIPLY", Y, 0.04),
        math("ADD", math("MULTIPLY", Z, 0.04), math("MULTIPLY", rnd, 13.0)),
    )
    fine = nodes.new("ShaderNodeTexNoise")
    fine.inputs["Scale"].default_value = 160.0
    fine.inputs["Detail"].default_value = 3.0
    fine.inputs["Roughness"].default_value = 0.55
    fine.inputs["Distortion"].default_value = 0.4
    links.new(fvec, fine.inputs["Vector"])

    # --- knots: sparse, elongated along the grain ---
    kvec = combine(X, math("MULTIPLY", Y, 0.5), Z)
    vor = nodes.new("ShaderNodeTexVoronoi")
    vor.voronoi_dimensions = "3D"
    vor.feature = "F1"
    vor.inputs["Scale"].default_value = 3.0
    links.new(kvec, vor.inputs["Vector"])
    vsep = nodes.new("ShaderNodeSeparateRGB")
    links.new(vor.outputs["Color"], vsep.inputs[0])
    keep = math("GREATER_THAN", vsep.outputs[0], 0.82)
    dist = vor.outputs["Distance"]
    knot_core = math("MULTIPLY", map_range(dist, 0.03, 0.11, 1.0, 0.0), keep)
    ring_zone = math("MULTIPLY", map_range(dist, 0.03, 0.3, 1.0, 0.0), keep)
    rings = math("MULTIPLY",
                 math("ADD", 0.5, math("MULTIPLY", math("SINE", math("MULTIPLY", dist, 140.0)), 0.5)),
                 ring_zone)

    grain = math("ADD",
                 math("ADD", math("MULTIPLY", wave.outputs["Fac"], 0.6),
                      math("MULTIPLY", fine.outputs["Fac"], 0.4)),
                 math("MULTIPLY", rings, 0.35), clamp=True)

    # --- colour ---
    ramp = nodes.new("ShaderNodeValToRGB")
    ramp.color_ramp.elements[0].position = 0.25
    ramp.color_ramp.elements[0].color = (0.46, 0.235, 0.085, 1.0)
    ramp.color_ramp.elements[1].position = 0.75
    ramp.color_ramp.elements[1].color = (0.30, 0.135, 0.045, 1.0)
    links.new(grain, ramp.inputs[0])

    # per-plank brightness variation
    tint = mix(math("MULTIPLY", rnd, 0.35), (1.0, 1.0, 1.0, 1.0), (0.75, 0.7, 0.65, 1.0))
    base = nodes.new("ShaderNodeMixRGB")
    base.blend_type = "MULTIPLY"
    base.inputs[0].default_value = 1.0
    links.new(ramp.outputs[0], base.inputs[1])
    link(tint, base.inputs[2])

    col = mix(knot_core, base.outputs[0], (0.07, 0.03, 0.01, 1.0))
    col = mix(gap, col, (0.008, 0.005, 0.003, 1.0))

    # --- roughness (satin) ---
    rough = math("ADD", 0.38, math("MULTIPLY", grain, 0.12))
    rough = math("ADD", rough, math("MULTIPLY", knot_core, 0.1))
    rough = math("ADD", rough, math("MULTIPLY", gap, 0.5), clamp=True)

    # --- relief ---
    height = math("ADD", math("MULTIPLY", grain, 0.25), math("MULTIPLY", knot_core, -0.2))
    height = math("SUBTRACT", height, math("MULTIPLY", gap, 1.0))
    bump = nodes.new("ShaderNodeBump")
    bump.inputs["Strength"].default_value = 0.6
    bump.inputs["Distance"].default_value = 0.005
    links.new(height, bump.inputs["Height"])

    # --- shader ---
    bsdf = nodes.new("ShaderNodeBsdfPrincipled")
    link(col, bsdf.inputs["Base Color"])
    link(rough, bsdf.inputs["Roughness"])
    bsdf.inputs["Metallic"].default_value = 0.0
    bsdf.inputs["Specular"].default_value = 0.5
    links.new(bump.outputs["Normal"], bsdf.inputs["Normal"])

    out = nodes.new("ShaderNodeOutputMaterial")
    links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])
    return mat
