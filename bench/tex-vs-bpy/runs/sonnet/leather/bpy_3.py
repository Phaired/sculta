import bpy


def make_material():
    mat = bpy.data.materials.new("DarkBrownLeather")
    mat.use_nodes = True
    nt = mat.node_tree
    nt.nodes.clear()
    N = nt.nodes
    L = nt.links

    def node(t, x, y):
        n = N.new(t)
        n.location = (x, y)
        return n

    def ramp(n, stops):
        cr = n.color_ramp
        while len(cr.elements) > len(stops):
            cr.elements.remove(cr.elements[-1])
        while len(cr.elements) < len(stops):
            cr.elements.new(0.5)
        for e, (p, c) in zip(cr.elements, stops):
            e.position = p
            e.color = c

    out = node("ShaderNodeOutputMaterial", 1400, 0)
    bsdf = node("ShaderNodeBsdfPrincipled", 1100, 0)
    L.new(bsdf.outputs["BSDF"], out.inputs["Surface"])

    tc = node("ShaderNodeTexCoord", -1400, 0)

    # Slight domain warp so pebbles are irregular
    warp = node("ShaderNodeTexNoise", -1200, 200)
    warp.inputs["Scale"].default_value = 90.0
    warp.inputs["Detail"].default_value = 2.0
    L.new(tc.outputs["Object"], warp.inputs["Vector"])
    wmix = node("ShaderNodeVectorMath", -1000, 200)
    wmix.operation = "MULTIPLY_ADD"
    wmix.inputs[1].default_value = (0.0012, 0.0012, 0.0012)
    L.new(warp.outputs["Color"], wmix.inputs[0])
    L.new(tc.outputs["Object"], wmix.inputs[2])

    # Fine pebbled grain (cells ~3 mm)
    vor = node("ShaderNodeTexVoronoi", -800, 200)
    vor.voronoi_dimensions = "3D"
    vor.feature = "DISTANCE_TO_EDGE"
    vor.inputs["Scale"].default_value = 330.0
    vor.inputs["Randomness"].default_value = 1.0
    L.new(wmix.outputs["Vector"], vor.inputs["Vector"])

    pebble = node("ShaderNodeValToRGB", -580, 200)
    ramp(pebble, [(0.0, (0, 0, 0, 1)), (0.18, (1, 1, 1, 1))])
    pebble.color_ramp.interpolation = "EASE"

    # Micro noise for fine surface detail
    micro = node("ShaderNodeTexNoise", -800, -100)
    micro.inputs["Scale"].default_value = 900.0
    micro.inputs["Detail"].default_value = 3.0
    micro.inputs["Roughness"].default_value = 0.6
    L.new(tc.outputs["Object"], micro.inputs["Vector"])

    hmix = node("ShaderNodeMath", -360, 150)
    hmix.operation = "MULTIPLY_ADD"
    hmix.inputs[1].default_value = 0.15
    L.new(micro.outputs["Fac"], hmix.inputs[0])
    hmix.inputs[1].default_value = 0.15
    # height = pebble*0.85 + micro*0.15
    hscale = node("ShaderNodeMath", -360, 300)
    hscale.operation = "MULTIPLY"
    hscale.inputs[1].default_value = 0.85
    L.new(pebble.outputs["Color"], hscale.inputs[0])
    hadd = node("ShaderNodeMath", -160, 200)
    hadd.operation = "ADD"
    mm = node("ShaderNodeMath", -360, -20)
    mm.operation = "MULTIPLY"
    mm.inputs[1].default_value = 0.15
    L.new(micro.outputs["Fac"], mm.inputs[0])
    L.new(hscale.outputs["Value"], hadd.inputs[0])
    L.new(mm.outputs["Value"], hadd.inputs[1])
    # remove unused node
    N.remove(hmix)

    bump = node("ShaderNodeBump", 800, -300)
    bump.inputs["Strength"].default_value = 0.6
    bump.inputs["Distance"].default_value = 0.002
    L.new(hadd.outputs["Value"], bump.inputs["Height"])
    L.new(bump.outputs["Normal"], bsdf.inputs["Normal"])

    # Worn patches mask: large noise, thresholded, broken up with mid noise
    big = node("ShaderNodeTexNoise", -800, -450)
    big.inputs["Scale"].default_value = 3.5
    big.inputs["Detail"].default_value = 5.0
    big.inputs["Roughness"].default_value = 0.6
    L.new(tc.outputs["Object"], big.inputs["Vector"])

    mid = node("ShaderNodeTexNoise", -800, -700)
    mid.inputs["Scale"].default_value = 25.0
    mid.inputs["Detail"].default_value = 4.0
    L.new(tc.outputs["Object"], mid.inputs["Vector"])

    comb = node("ShaderNodeMath", -560, -520)
    comb.operation = "MULTIPLY_ADD"
    comb.inputs[1].default_value = 0.35
    L.new(mid.outputs["Fac"], comb.inputs[0])
    comb.inputs[2].default_value = 0.0
    sub = node("ShaderNodeMath", -560, -380)
    sub.operation = "ADD"
    L.new(big.outputs["Fac"], sub.inputs[0])
    L.new(comb.outputs["Value"], sub.inputs[1])

    wear = node("ShaderNodeValToRGB", -340, -450)
    ramp(wear, [(0.62, (0, 0, 0, 1)), (0.82, (1, 1, 1, 1))])
    wear.color_ramp.interpolation = "LINEAR"
    L.new(sub.outputs["Value"], wear.inputs["Fac"])

    # Worn patches show more on raised pebble tops
    wmul = node("ShaderNodeMath", -120, -450)
    wmul.operation = "MULTIPLY"
    L.new(wear.outputs["Color"], wmul.inputs[0])
    wmul.inputs[1].default_value = 1.0
    wtop = node("ShaderNodeMath", -120, -300)
    wtop.operation = "MULTIPLY_ADD"
    wtop.inputs[1].default_value = 0.5
    wtop.inputs[2].default_value = 0.5
    L.new(pebble.outputs["Color"], wtop.inputs[0])
    L.new(wtop.outputs["Value"], wmul.inputs[1])

    # Colour
    col = node("ShaderNodeMix", 300, 150)
    col.data_type = "RGBA"
    col.inputs[6].default_value = (0.055, 0.027, 0.014, 1.0)
    col.inputs[7].default_value = (0.17, 0.095, 0.052, 1.0)
    L.new(wmul.outputs["Value"], col.inputs[0])

    # Darker in pebble grooves
    cav = node("ShaderNodeMix", 550, 150)
    cav.data_type = "RGBA"
    cav.inputs[7].default_value = (0.02, 0.01, 0.006, 1.0)
    L.new(pebble.outputs["Color"], cav.inputs[0])
    inv = node("ShaderNodeMath", 300, 350)
    inv.operation = "SUBTRACT"
    inv.inputs[0].default_value = 1.0
    inv.inputs[1].default_value = 0.0
    L.new(pebble.outputs["Color"], inv.inputs[1])
    scale = node("ShaderNodeMath", 420, 350)
    scale.operation = "MULTIPLY"
    scale.inputs[1].default_value = 0.6
    L.new(inv.outputs["Value"], scale.inputs[0])
    L.new(scale.outputs["Value"], cav.inputs[0])
    L.new(col.outputs[2], cav.inputs[6])
    L.new(cav.outputs[2], bsdf.inputs["Base Color"])

    # Roughness: semi-matte, rougher where worn
    rmix = node("ShaderNodeMath", 550, -150)
    rmix.operation = "MULTIPLY_ADD"
    rmix.inputs[1].default_value = 0.15
    rmix.inputs[2].default_value = 0.5
    L.new(wmul.outputs["Value"], rmix.inputs[0])
    rn = node("ShaderNodeMath", 800, -150)
    rn.operation = "MULTIPLY_ADD"
    rn.inputs[1].default_value = 0.1
    L.new(micro.outputs["Fac"], rn.inputs[0])
    L.new(rmix.outputs["Value"], rn.inputs[2])
    L.new(rn.outputs["Value"], bsdf.inputs["Roughness"])

    bsdf.inputs["Metallic"].default_value = 0.0
    if "Specular IOR Level" in bsdf.inputs:
        bsdf.inputs["Specular IOR Level"].default_value = 0.4

    return mat
