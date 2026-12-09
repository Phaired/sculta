import bpy


def make_material():
    mat = bpy.data.materials.new("RustedSteel")
    mat.use_nodes = True
    nt = mat.node_tree
    nodes, links = nt.nodes, nt.links
    nodes.clear()

    def node(t, x, y):
        n = nodes.new(t)
        n.location = (x, y)
        return n

    def math(op, a=None, b=None, x=0, y=0, clamp=False):
        n = node("ShaderNodeMath", x, y)
        n.operation = op
        n.use_clamp = clamp
        if a is not None:
            if isinstance(a, (int, float)):
                n.inputs[0].default_value = a
            else:
                links.new(a, n.inputs[0])
        if b is not None:
            if isinstance(b, (int, float)):
                n.inputs[1].default_value = b
            else:
                links.new(b, n.inputs[1])
        return n.outputs[0]

    def noise(scale, detail, rough, distort, x, y, vec):
        n = node("ShaderNodeTexNoise", x, y)
        n.inputs["Scale"].default_value = scale
        n.inputs["Detail"].default_value = detail
        n.inputs["Roughness"].default_value = rough
        n.inputs["Distortion"].default_value = distort
        links.new(vec, n.inputs["Vector"])
        return n.outputs["Fac"]

    def ramp(fac, stops, x, y):
        r = node("ShaderNodeValToRGB", x, y)
        cr = r.color_ramp
        while len(cr.elements) > len(stops):
            cr.elements.remove(cr.elements[-1])
        while len(cr.elements) < len(stops):
            cr.elements.new(0.5)
        for e, (p, c) in zip(cr.elements, stops):
            e.position = p
            e.color = c
        links.new(fac, r.inputs["Fac"])
        return r.outputs["Color"]

    texco = node("ShaderNodeTexCoord", -1800, 0)
    mapping = node("ShaderNodeMapping", -1600, 0)
    mapping.inputs["Scale"].default_value = (1.0, 1.0, 1.0)
    links.new(texco.outputs["Object"], mapping.inputs["Vector"])
    vec = mapping.outputs["Vector"]

    # Rust patch mask: large blotches (~0.3 m) with ragged edges
    big = noise(3.5, 6.0, 0.6, 0.8, -1350, 400, vec)
    mid = noise(14.0, 5.0, 0.6, 0.3, -1350, 200, vec)
    fine = noise(70.0, 4.0, 0.7, 0.0, -1350, 0, vec)
    mid_c = math('MULTIPLY', math('SUBTRACT', mid, 0.5, x=-1150, y=200), 0.45, x=-1000, y=200)
    fine_c = math('MULTIPLY', math('SUBTRACT', fine, 0.5, x=-1150, y=0), 0.25, x=-1000, y=0)
    combined = math('ADD', math('ADD', big, mid_c, x=-850, y=300), fine_c, x=-700, y=300)
    mask_col = ramp(combined, [(0.47, (0, 0, 0, 1)), (0.55, (1, 1, 1, 1))], -500, 300)
    mask = math('ADD', mask_col, 0.0, x=-250, y=300, clamp=True)
    # separate float conversion: use RGB to BW
    bw = node("ShaderNodeRGBToBW", -400, 300)
    links.new(mask_col, bw.inputs["Color"])
    mask = bw.outputs["Val"]

    # Rust colour variation (orange-brown)
    rv = noise(18.0, 5.0, 0.55, 0.4, -1350, -250, vec)
    rust_col = ramp(rv, [
        (0.30, (0.20, 0.065, 0.025, 1)),
        (0.50, (0.42, 0.16, 0.05, 1)),
        (0.70, (0.60, 0.26, 0.07, 1)),
    ], -900, -250)

    # Steel colour variation (dark grey)
    sv = noise(30.0, 4.0, 0.5, 0.0, -1350, -500, vec)
    steel_col = ramp(sv, [
        (0.35, (0.16, 0.165, 0.175, 1)),
        (0.65, (0.24, 0.245, 0.255, 1)),
    ], -900, -500)

    mixc = node("ShaderNodeMixRGB", -200, 0)
    links.new(mask, mixc.inputs["Fac"])
    links.new(steel_col, mixc.inputs["Color1"])
    links.new(rust_col, mixc.inputs["Color2"])

    # Roughness: steel smooth, rust rough with fine variation
    rr = math('MULTIPLY', fine, 0.15, x=-600, y=-700)
    rust_r = math('ADD', 0.8, rr, x=-400, y=-700)
    steel_r = math('ADD', 0.3, math('MULTIPLY', sv, 0.15, x=-600, y=-800), x=-400, y=-800)
    mixr = node("ShaderNodeMix" if False else "ShaderNodeMixRGB", -200, -700)
    links.new(mask, mixr.inputs["Fac"])
    # feed floats into colour sockets (grey values)
    links.new(steel_r, mixr.inputs["Color1"])
    links.new(rust_r, mixr.inputs["Color2"])
    rough = node("ShaderNodeRGBToBW", 0, -700)
    links.new(mixr.outputs["Color"], rough.inputs["Color"])

    # Metallic: steel high, rust low
    metal = math('SUBTRACT', 0.95, math('MULTIPLY', mask, 0.9, x=-300, y=-900), x=-100, y=-900, clamp=True)

    # Height: rust raised, plus fine grain
    height = math('ADD',
                  math('MULTIPLY', mask, 0.6, x=-300, y=-1100),
                  math('MULTIPLY', fine, 0.4, x=-300, y=-1250), x=-100, y=-1150)
    bump = node("ShaderNodeBump", 100, -1100)
    bump.inputs["Strength"].default_value = 0.6
    bump.inputs["Distance"].default_value = 0.01
    links.new(height, bump.inputs["Height"])

    bsdf = node("ShaderNodeBsdfPrincipled", 300, 0)
    links.new(mixc.outputs["Color"], bsdf.inputs["Base Color"])
    links.new(rough.outputs["Val"], bsdf.inputs["Roughness"])
    links.new(metal, bsdf.inputs["Metallic"])
    links.new(bump.outputs["Normal"], bsdf.inputs["Normal"])

    out = node("ShaderNodeOutputMaterial", 600, 0)
    links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])
    return mat
