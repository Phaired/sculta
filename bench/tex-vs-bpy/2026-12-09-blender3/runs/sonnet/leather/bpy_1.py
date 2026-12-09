import bpy


def make_material():
    mat = bpy.data.materials.new("DarkAgedLeather")
    mat.use_nodes = True
    nt = mat.node_tree
    nodes, links = nt.nodes, nt.links
    nodes.clear()

    def node(kind, x, y, **props):
        n = nodes.new(kind)
        n.location = (x, y)
        for k, v in props.items():
            setattr(n, k, v)
        return n

    def ramp(x, y, stops):
        r = node("ShaderNodeValToRGB", x, y)
        r.color_ramp.elements[0].position = stops[0][0]
        r.color_ramp.elements[0].color = stops[0][1]
        r.color_ramp.elements[1].position = stops[-1][0]
        r.color_ramp.elements[1].color = stops[-1][1]
        for pos, col in stops[1:-1]:
            e = r.color_ramp.elements.new(pos)
            e.color = col
        return r

    def mathn(op, x, y, a=None, b=None, clamp=False):
        m = node("ShaderNodeMath", x, y, operation=op)
        m.use_clamp = clamp
        if a is not None:
            m.inputs[0].default_value = a
        if b is not None:
            m.inputs[1].default_value = b
        return m

    out = node("ShaderNodeOutputMaterial", 1600, 0)
    bsdf = node("ShaderNodeBsdfPrincipled", 1300, 0)
    links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])

    tc = node("ShaderNodeTexCoord", -1200, 0)
    mp = node("ShaderNodeMapping", -1000, 0)
    links.new(tc.outputs["Object"], mp.inputs["Vector"])

    # --- pebbled grain: cell-edge distance gives rounded pebbles ---
    # warp coordinates slightly so the pebbles are irregular
    warp = node("ShaderNodeTexNoise", -800, -300)
    warp.inputs["Scale"].default_value = 90.0
    warp.inputs["Detail"].default_value = 2.0
    links.new(mp.outputs["Vector"], warp.inputs["Vector"])
    wmix = node("ShaderNodeMixRGB", -600, -200, blend_type="ADD")
    wmix.inputs["Fac"].default_value = 0.004
    links.new(mp.outputs["Vector"], wmix.inputs["Color1"])
    links.new(warp.outputs["Color"], wmix.inputs["Color2"])

    vor = node("ShaderNodeTexVoronoi", -400, 200)
    vor.voronoi_dimensions = "3D"
    vor.feature = "DISTANCE_TO_EDGE"
    vor.inputs["Scale"].default_value = 220.0
    vor.inputs["Randomness"].default_value = 1.0
    links.new(wmix.outputs["Color"], vor.inputs["Vector"])

    # pebble height: 0 in creases, 1 on pebble tops
    peb = ramp(-150, 200, [(0.0, (0, 0, 0, 1)), (0.06, (0.55, 0.55, 0.55, 1)),
                           (0.22, (1, 1, 1, 1))])
    peb.color_ramp.interpolation = "EASE"
    links.new(vor.outputs["Distance"], peb.inputs["Fac"])

    # fine micro-grain noise on top
    fine = node("ShaderNodeTexNoise", -400, -50)
    fine.inputs["Scale"].default_value = 700.0
    fine.inputs["Detail"].default_value = 3.0
    fine.inputs["Roughness"].default_value = 0.6
    links.new(mp.outputs["Vector"], fine.inputs["Vector"])

    hmix = node("ShaderNodeMixRGB", 80, 150, blend_type="MIX")
    hmix.inputs["Fac"].default_value = 0.2
    links.new(peb.outputs["Color"], hmix.inputs["Color1"])
    links.new(fine.outputs["Fac"], hmix.inputs["Color2"])

    # --- worn patches mask ---
    wear_n = node("ShaderNodeTexNoise", -800, -650)
    wear_n.inputs["Scale"].default_value = 5.0
    wear_n.inputs["Detail"].default_value = 6.0
    wear_n.inputs["Roughness"].default_value = 0.6
    links.new(mp.outputs["Vector"], wear_n.inputs["Vector"])
    wear_d = node("ShaderNodeTexNoise", -800, -900)
    wear_d.inputs["Scale"].default_value = 30.0
    wear_d.inputs["Detail"].default_value = 4.0
    links.new(mp.outputs["Vector"], wear_d.inputs["Vector"])
    wsum = node("ShaderNodeMixRGB", -550, -750, blend_type="MIX")
    wsum.inputs["Fac"].default_value = 0.3
    links.new(wear_n.outputs["Fac"], wsum.inputs["Color1"])
    links.new(wear_d.outputs["Fac"], wsum.inputs["Color2"])
    wear = ramp(-300, -750, [(0.50, (0, 0, 0, 1)), (0.66, (1, 1, 1, 1))])
    links.new(wsum.outputs["Color"], wear.inputs["Fac"])

    # wear shows mostly on pebble tops (high spots rub first)
    wear_tops = node("ShaderNodeMixRGB", -50, -650, blend_type="MULTIPLY")
    wear_tops.inputs["Fac"].default_value = 1.0
    links.new(wear.outputs["Color"], wear_tops.inputs["Color1"])
    pk = ramp(-300, -500, [(0.3, (0.4, 0.4, 0.4, 1)), (1.0, (1, 1, 1, 1))])
    links.new(peb.outputs["Color"], pk.inputs["Fac"])
    links.new(pk.outputs["Color"], wear_tops.inputs["Color2"])

    # --- base colour ---
    dark = (0.055, 0.028, 0.016, 1.0)
    worn = (0.13, 0.072, 0.042, 1.0)
    var = node("ShaderNodeTexNoise", -800, 500)
    var.inputs["Scale"].default_value = 2.5
    var.inputs["Detail"].default_value = 4.0
    links.new(mp.outputs["Vector"], var.inputs["Vector"])
    base = ramp(-300, 500, [(0.35, dark), (0.65, (0.07, 0.036, 0.021, 1.0))])
    links.new(var.outputs["Fac"], base.inputs["Fac"])

    cmix = node("ShaderNodeMixRGB", 300, 300, blend_type="MIX")
    cmix.inputs["Color2"].default_value = worn
    links.new(wear_tops.outputs["Color"], cmix.inputs["Fac"])
    links.new(base.outputs["Color"], cmix.inputs["Color1"])

    # darken creases between pebbles
    crease = ramp(-50, 400, [(0.0, (0.45, 0.45, 0.45, 1)), (0.5, (1, 1, 1, 1))])
    links.new(peb.outputs["Color"], crease.inputs["Fac"])
    cfin = node("ShaderNodeMixRGB", 550, 300, blend_type="MULTIPLY")
    cfin.inputs["Fac"].default_value = 1.0
    links.new(cmix.outputs["Color"], cfin.inputs["Color1"])
    links.new(crease.outputs["Color"], cfin.inputs["Color2"])
    links.new(cfin.outputs["Color"], bsdf.inputs["Base Color"])

    # --- roughness: semi-matte, worn a bit smoother/lighter, creases rougher ---
    rr = ramp(300, -300, [(0.0, (0.62, 0.62, 0.62, 1)), (1.0, (0.50, 0.50, 0.50, 1))])
    links.new(wear_tops.outputs["Color"], rr.inputs["Fac"])
    rc = ramp(550, -300, [(0.0, (0.2, 0.2, 0.2, 1)), (0.5, (0.0, 0.0, 0.0, 1))])
    links.new(peb.outputs["Color"], rc.inputs["Fac"])
    radd = node("ShaderNodeMixRGB", 800, -300, blend_type="ADD")
    radd.inputs["Fac"].default_value = 1.0
    links.new(rr.outputs["Color"], radd.inputs["Color1"])
    links.new(rc.outputs["Color"], radd.inputs["Color2"])
    links.new(radd.outputs["Color"], bsdf.inputs["Roughness"])

    bsdf.inputs["Metallic"].default_value = 0.0
    bsdf.inputs["Specular"].default_value = 0.35

    # --- relief ---
    bump = node("ShaderNodeBump", 900, -600)
    bump.inputs["Strength"].default_value = 0.7
    bump.inputs["Distance"].default_value = 0.0015
    links.new(hmix.outputs["Color"], bump.inputs["Height"])
    links.new(bump.outputs["Normal"], bsdf.inputs["Normal"])

    return mat
