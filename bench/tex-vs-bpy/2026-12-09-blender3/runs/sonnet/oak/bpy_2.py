import bpy


def make_material():
    mat = bpy.data.materials.new("OakPlanks")
    mat.use_nodes = True
    nt = mat.node_tree
    nodes, links = nt.nodes, nt.links
    nodes.clear()

    def node(t, **props):
        n = nodes.new(t)
        for k, v in props.items():
            setattr(n, k, v)
        return n

    def feed(n, idx, v):
        if v is None:
            return
        if hasattr(v, "links") or hasattr(v, "node"):
            links.new(v, n.inputs[idx])
        else:
            n.inputs[idx].default_value = v

    def math(op, a, b=None, clamp=False):
        n = node("ShaderNodeMath", operation=op)
        n.use_clamp = clamp
        feed(n, 0, a)
        if b is not None:
            feed(n, 1, b)
        return n.outputs[0]

    def maprange(v, a, b, c=0.0, d=1.0):
        n = node("ShaderNodeMapRange")
        n.clamp = True
        feed(n, 0, v)
        n.inputs[1].default_value = a
        n.inputs[2].default_value = b
        n.inputs[3].default_value = c
        n.inputs[4].default_value = d
        return n.outputs[0]

    def combine(x, y, z):
        n = node("ShaderNodeCombineXYZ")
        feed(n, 0, x)
        feed(n, 1, y)
        feed(n, 2, z)
        return n.outputs[0]

    def ramp(fac, stops):
        n = node("ShaderNodeValToRGB")
        e = n.color_ramp.elements
        e[0].position = stops[0][0]
        e[0].color = stops[0][1]
        e[1].position = stops[-1][0]
        e[1].color = stops[-1][1]
        for p, c in stops[1:-1]:
            el = e.new(p)
            el.color = c
        links.new(fac, n.inputs[0])
        return n.outputs[0]

    def mix(fac, a, b):
        n = node("ShaderNodeMixRGB")
        feed(n, 0, fac)
        feed(n, 1, a)
        feed(n, 2, b)
        return n.outputs[0]

    # ---- coordinates -------------------------------------------------
    tc = node("ShaderNodeTexCoord")
    sep = node("ShaderNodeSeparateXYZ")
    links.new(tc.outputs["Object"], sep.inputs[0])
    X, Y, Z = sep.outputs[0], sep.outputs[1], sep.outputs[2]

    # Planks run along X. On faces whose normal is along Y, use Z as the
    # across-plank coordinate so those faces also show planks.
    geo = node("ShaderNodeNewGeometry")
    gsep = node("ShaderNodeSeparateXYZ")
    links.new(geo.outputs["Normal"], gsep.inputs[0])
    ny = math("ABSOLUTE", gsep.outputs[1])
    ysel = math("GREATER_THAN", ny, 0.5)
    across = math("ADD", Y, math("MULTIPLY", math("SUBTRACT", Z, Y), ysel))
    along = X

    # ---- plank layout (12 cm) ---------------------------------------
    u = math("DIVIDE", across, 0.12)
    idx = math("FLOOR", u)
    fr = math("FRACT", u)
    edge = math("MINIMUM", fr, math("SUBTRACT", 1.0, fr))
    # edge distance in plank units; 0.015*0.12 = ~1.8 mm gap half-width
    gap = maprange(edge, 0.010, 0.022, 1.0, 0.0)

    # per-plank random value
    wn = node("ShaderNodeTexWhiteNoise", noise_dimensions='1D')
    links.new(idx, wn.inputs["W"])
    rnd = wn.outputs["Value"]
    wn2 = node("ShaderNodeTexWhiteNoise", noise_dimensions='1D')
    links.new(math("ADD", idx, 17.31), wn2.inputs["W"])
    rnd2 = wn2.outputs["Value"]

    shift = math("MULTIPLY", rnd, 13.0)

    # ---- grain -------------------------------------------------------
    gv = combine(
        math("ADD", math("MULTIPLY", along, 2.0), shift),
        math("MULTIPLY", across, 70.0),
        math("MULTIPLY", idx, 3.7),
    )
    n1 = node("ShaderNodeTexNoise", noise_dimensions='3D')
    n1.inputs["Scale"].default_value = 1.0
    n1.inputs["Detail"].default_value = 3.0
    n1.inputs["Roughness"].default_value = 0.6
    n1.inputs["Distortion"].default_value = 0.4
    links.new(gv, n1.inputs["Vector"])
    fine = n1.outputs["Fac"]

    # broader growth rings (slow, wavy lines along the plank)
    rv = combine(
        math("ADD", math("MULTIPLY", along, 0.6), shift),
        math("MULTIPLY", across, 14.0),
        math("MULTIPLY", idx, 5.1),
    )
    n2 = node("ShaderNodeTexNoise", noise_dimensions='3D')
    n2.inputs["Scale"].default_value = 1.0
    n2.inputs["Detail"].default_value = 2.0
    n2.inputs["Roughness"].default_value = 0.5
    n2.inputs["Distortion"].default_value = 1.5
    links.new(rv, n2.inputs["Vector"])
    ring = n2.outputs["Fac"]
    # turn into thin lines: triangle wave of the value
    ring_lines = math("ABSOLUTE", math("SUBTRACT", math("MULTIPLY", ring, 14.0), 0.0))
    ring_wave = math("ABSOLUTE", math("SUBTRACT", math("FRACT", ring_lines), 0.5))
    lines = maprange(ring_wave, 0.30, 0.5, 1.0, 0.0)  # 1 on thin dark lines
    lines = math("MULTIPLY", lines, 0.7)

    grain = math("ADD", math("MULTIPLY", fine, 0.6), math("MULTIPLY", lines, 0.5))
    grain = maprange(grain, 0.2, 1.0, 0.0, 1.0)

    # ---- knots -------------------------------------------------------
    kv = combine(
        math("MULTIPLY", along, 0.6),
        across,
        math("MULTIPLY", idx, 0.0),
    )
    vor = node("ShaderNodeTexVoronoi", voronoi_dimensions='3D', feature='F1')
    vor.inputs["Scale"].default_value = 1.7
    vor.inputs["Randomness"].default_value = 1.0
    links.new(kv, vor.inputs["Vector"])
    vd = vor.outputs["Distance"]
    # wobble the edge of the knot with noise
    n3 = node("ShaderNodeTexNoise", noise_dimensions='3D')
    n3.inputs["Scale"].default_value = 60.0
    n3.inputs["Detail"].default_value = 2.0
    links.new(tc.outputs["Object"], n3.inputs["Vector"])
    vd = math("ADD", vd, math("MULTIPLY", math("SUBTRACT", n3.outputs["Fac"], 0.5), 0.05))
    knot = maprange(vd, 0.05, 0.14, 1.0, 0.0)
    knot_core = maprange(vd, 0.0, 0.07, 1.0, 0.0)

    # ---- colour ------------------------------------------------------
    base = ramp(grain, [
        (0.0, (0.60, 0.40, 0.20, 1.0)),
        (0.5, (0.50, 0.32, 0.15, 1.0)),
        (1.0, (0.36, 0.21, 0.09, 1.0)),
    ])
    # per-plank tonal variation
    tint = maprange(rnd, 0.0, 1.0, 0.85, 1.12)
    tinted = node("ShaderNodeMixRGB", blend_type='MULTIPLY')
    tinted.inputs[0].default_value = 1.0
    links.new(base, tinted.inputs[1])
    tcol = combine(tint, maprange(rnd2, 0.0, 1.0, 0.92, 1.05), maprange(rnd2, 0.0, 1.0, 0.9, 1.0))
    links.new(tcol, tinted.inputs[2])
    col = tinted.outputs[0]

    col = mix(math("MULTIPLY", knot, 0.85), col, (0.20, 0.11, 0.05, 1.0))
    col = mix(math("MULTIPLY", knot_core, 0.8), col, (0.09, 0.05, 0.022, 1.0))
    col = mix(gap, col, (0.015, 0.009, 0.005, 1.0))

    # ---- roughness ---------------------------------------------------
    rough = math("ADD", 0.38, math("MULTIPLY", fine, 0.14))
    rough = math("ADD", rough, math("MULTIPLY", knot, 0.1))
    rough = math("ADD", rough, math("MULTIPLY", gap, 0.5))
    rough = math("MINIMUM", rough, 1.0)

    # ---- height / bump ----------------------------------------------
    h = math("ADD", math("MULTIPLY", fine, 0.25), math("MULTIPLY", lines, -0.15))
    h = math("SUBTRACT", h, math("MULTIPLY", knot, 0.1))
    h = math("ADD", h, 0.5)
    h = math("SUBTRACT", h, math("MULTIPLY", gap, 1.0))
    bump = node("ShaderNodeBump")
    bump.inputs["Strength"].default_value = 0.8
    bump.inputs["Distance"].default_value = 0.004
    links.new(h, bump.inputs["Height"])

    # ---- shader ------------------------------------------------------
    bsdf = node("ShaderNodeBsdfPrincipled")
    links.new(col, bsdf.inputs["Base Color"])
    links.new(rough, bsdf.inputs["Roughness"])
    bsdf.inputs["Metallic"].default_value = 0.0
    bsdf.inputs["Specular"].default_value = 0.5
    links.new(bump.outputs["Normal"], bsdf.inputs["Normal"])

    out = node("ShaderNodeOutputMaterial")
    links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])
    return mat
