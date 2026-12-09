import bpy


def make_material():
    mat = bpy.data.materials.new("DarkAgedLeather")
    mat.use_nodes = True
    nt = mat.node_tree
    nt.nodes.clear()

    def node(kind, x, y):
        n = nt.nodes.new(kind)
        n.location = (x, y)
        return n

    def link(a, out, b, inp):
        nt.links.new(a.outputs[out], b.inputs[inp])

    def ramp(x, y, stops):
        r = node("ShaderNodeValToRGB", x, y)
        r.color_ramp.interpolation = 'LINEAR'
        el = r.color_ramp.elements
        while len(el) > 2:
            el.remove(el[-1])
        el[0].position, el[0].color = stops[0][0], stops[0][1]
        el[1].position, el[1].color = stops[1][0], stops[1][1]
        for p, c in stops[2:]:
            e = el.new(p)
            e.color = c
        return r

    out = node("ShaderNodeOutputMaterial", 1400, 0)
    bsdf = node("ShaderNodeBsdfPrincipled", 1100, 0)
    link(bsdf, "BSDF", out, "Surface")

    tc = node("ShaderNodeTexCoord", -1200, 0)

    # Slight domain warp so the pebbles are irregular
    warp = node("ShaderNodeTexNoise", -1000, 300)
    warp.inputs["Scale"].default_value = 60.0
    warp.inputs["Detail"].default_value = 2.0
    link(tc, "Object", warp, "Vector")
    wmix = node("ShaderNodeVectorMath", -800, 300)
    wmix.operation = 'ADD'
    link(tc, "Object", wmix, 0)
    wscale = node("ShaderNodeVectorMath", -900, 450)
    wscale.operation = 'SCALE'
    wscale.inputs["Scale"].default_value = 0.004
    link(warp, "Color", wscale, 0)
    link(wscale, "Vector", wmix, 1)

    # Fine pebble grain (cells ~4 mm)
    vor = node("ShaderNodeTexVoronoi", -600, 200)
    vor.feature = 'F1'
    vor.distance = 'EUCLIDEAN'
    vor.inputs["Scale"].default_value = 230.0
    vor.inputs["Randomness"].default_value = 1.0
    link(wmix, "Vector", vor, "Vector")

    # Second finer voronoi for secondary grain
    vor2 = node("ShaderNodeTexVoronoi", -600, -100)
    vor2.feature = 'F1'
    vor2.inputs["Scale"].default_value = 520.0
    link(wmix, "Vector", vor2, "Vector")

    # Pebble height: dome (1 at centre, 0 at cell borders)
    dome = ramp(-350, 200, [(0.0, (1, 1, 1, 1)), (0.55, (0.15, 0.15, 0.15, 1)),
                            (0.8, (0.0, 0.0, 0.0, 1))])
    link(vor, "Distance", dome, "Fac")
    dome2 = ramp(-350, -100, [(0.0, (1, 1, 1, 1)), (0.8, (0.0, 0.0, 0.0, 1))])
    link(vor2, "Distance", dome2, "Fac")

    hmix = node("ShaderNodeMixRGB", -100, 100)
    hmix.blend_type = 'MIX'
    hmix.inputs[0].default_value = 0.2
    link(dome, "Color", hmix, 1)
    link(dome2, "Color", hmix, 2)

    # Wear mask: large-scale noise
    wear_n = node("ShaderNodeTexNoise", -1000, -400)
    wear_n.inputs["Scale"].default_value = 3.5
    wear_n.inputs["Detail"].default_value = 5.0
    wear_n.inputs["Roughness"].default_value = 0.6
    link(tc, "Object", wear_n, "Vector")
    wear_f = node("ShaderNodeTexNoise", -1000, -650)
    wear_f.inputs["Scale"].default_value = 25.0
    wear_f.inputs["Detail"].default_value = 4.0
    link(tc, "Object", wear_f, "Vector")
    wsum = node("ShaderNodeMixRGB", -750, -450)
    wsum.inputs[0].default_value = 0.3
    link(wear_n, "Fac", wsum, 1)
    link(wear_f, "Fac", wsum, 2)
    wear = ramp(-500, -450, [(0.50, (0, 0, 0, 1)), (0.68, (1, 1, 1, 1))])
    link(wsum, "Color", wear, "Fac")

    # Per-cell tonal variation
    cellvar = ramp(-350, -350, [(0.0, (0.85, 0.85, 0.85, 1)), (1.0, (1.15, 1.15, 1.15, 1))])
    link(vor, "Color", cellvar, "Fac")  # Color is RGB; Fac uses its luminance
    # (replaced below by a safe scalar path)
    nt.links.remove(cellvar.inputs["Fac"].links[0])
    sep = node("ShaderNodeSeparateRGB", -550, -250)
    link(vor, "Color", sep, "Image")
    link(sep, "R", cellvar, "Fac")

    # Colour
    base = node("ShaderNodeMixRGB", 300, 200)
    base.blend_type = 'MIX'
    base.inputs[1].default_value = (0.055, 0.028, 0.015, 1)
    base.inputs[2].default_value = (0.16, 0.095, 0.052, 1)
    link(wear, "Color", base, 0)  # luminance of the mask as factor

    shade = node("ShaderNodeMixRGB", 550, 200)
    shade.blend_type = 'MULTIPLY'
    shade.inputs[0].default_value = 1.0
    link(base, "Color", shade, 1)
    link(cellvar, "Color", shade, 2)

    # Darker crevices between pebbles
    crev = ramp(300, 0, [(0.0, (0.55, 0.55, 0.55, 1)), (0.4, (1, 1, 1, 1))])
    link(hmix, "Color", crev, "Fac")
    shade2 = node("ShaderNodeMixRGB", 800, 200)
    shade2.blend_type = 'MULTIPLY'
    shade2.inputs[0].default_value = 1.0
    link(shade, "Color", shade2, 1)
    link(crev, "Color", shade2, 2)
    link(shade2, "Color", bsdf, "Base Color")

    # Roughness: semi-matte, a bit rougher/flatter where worn
    rough = ramp(550, -200, [(0.0, (0.48, 0.48, 0.48, 1)), (1.0, (0.68, 0.68, 0.68, 1))])
    link(wear, "Color", rough, "Fac")
    rsep = node("ShaderNodeSeparateRGB", 800, -200)
    link(rough, "Color", rsep, "Image")
    link(rsep, "R", bsdf, "Roughness")

    bsdf.inputs["Metallic"].default_value = 0.0
    bsdf.inputs["Specular"].default_value = 0.4

    # Relief
    hsep = node("ShaderNodeSeparateRGB", 100, -50)
    link(hmix, "Color", hsep, "Image")
    bump = node("ShaderNodeBump", 850, -450)
    bump.inputs["Strength"].default_value = 0.6
    bump.inputs["Distance"].default_value = 0.002
    link(hsep, "R", bump, "Height")
    link(bump, "Normal", bsdf, "Normal")

    return mat
