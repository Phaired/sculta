import bpy


def make_material():
    mat = bpy.data.materials.new("RustedSteelPlate")
    mat.use_nodes = True
    nt = mat.node_tree
    nodes, links = nt.nodes, nt.links
    nodes.clear()

    def node(idname, x, y, **props):
        n = nodes.new(idname)
        n.location = (x, y)
        for k, v in props.items():
            setattr(n, k, v)
        return n

    def link(a, out, b, inp):
        links.new(a.outputs[out], b.inputs[inp])

    def noise(x, y, scale, detail=5.0, rough=0.55, distortion=0.0, w=0.0):
        n = node("ShaderNodeTexNoise", x, y)
        n.noise_dimensions = '3D'
        n.inputs["Scale"].default_value = scale
        n.inputs["Detail"].default_value = detail
        n.inputs["Roughness"].default_value = rough
        n.inputs["Distortion"].default_value = distortion
        link(mapping, "Vector", n, "Vector")
        return n

    def ramp(x, y, stops, src):
        r = node("ShaderNodeValToRGB", x, y)
        r.color_ramp.interpolation = 'LINEAR'
        els = r.color_ramp.elements
        els[0].position = stops[0][0]
        els[0].color = stops[0][1]
        els[1].position = stops[-1][0]
        els[1].color = stops[-1][1]
        for pos, col in stops[1:-1]:
            e = els.new(pos)
            e.color = col
        link(src, "Fac", r, "Fac")
        return r

    def math(op, x, y, a=None, b=None, clamp=False):
        m = node("ShaderNodeMath", x, y, operation=op, use_clamp=clamp)
        for i, v in enumerate((a, b)):
            if v is None:
                continue
            if isinstance(v, (int, float)):
                m.inputs[i].default_value = v
            else:
                link(v[0], v[1], m, i)
        return m

    out = node("ShaderNodeOutputMaterial", 1800, 0)
    bsdf = node("ShaderNodeBsdfPrincipled", 1500, 0)
    link(bsdf, "BSDF", out, "Surface")

    tc = node("ShaderNodeTexCoord", -1400, 0)
    mapping = node("ShaderNodeMapping", -1200, 0)
    link(tc, "Object", mapping, "Vector")

    # ---- Rust patch mask: large blotches (~0.3 m) plus finer erosion ----
    big = noise(-900, 500, 3.5, detail=6.0, rough=0.6, distortion=0.6)
    mid = noise(-900, 250, 14.0, detail=5.0, rough=0.6)
    fine = noise(-900, 0, 60.0, detail=4.0, rough=0.65)

    mix1 = node("ShaderNodeMixRGB", -650, 400, blend_type='MIX')
    mix1.inputs["Fac"].default_value = 0.3
    link(big, "Fac", mix1, "Color1")
    link(mid, "Fac", mix1, "Color2")
    mix2 = node("ShaderNodeMixRGB", -450, 400, blend_type='MIX')
    mix2.inputs["Fac"].default_value = 0.12
    link(mix1, "Color", mix2, "Color1")
    link(fine, "Fac", mix2, "Color2")

    # Sharp-ish threshold for patch coverage (~50 %)
    mask_ramp = node("ShaderNodeValToRGB", -250, 400)
    mask_ramp.color_ramp.elements[0].position = 0.47
    mask_ramp.color_ramp.elements[0].color = (0, 0, 0, 1)
    mask_ramp.color_ramp.elements[1].position = 0.56
    mask_ramp.color_ramp.elements[1].color = (1, 1, 1, 1)
    link(mix2, "Color", mask_ramp, "Fac")

    # Rust mask with grainy broken edge
    grain = noise(-450, 100, 90.0, detail=3.0, rough=0.7)
    edge = math('MULTIPLY', -50, 300, (mask_ramp, "Color"), 1.0)
    edge_g = math('SUBTRACT', -50, 150, (grain, "Fac"), 0.5)
    edge_g2 = math('MULTIPLY', 100, 150, (edge_g, "Value"), 0.25)
    mask_sum = math('ADD', 250, 300, (edge, "Value"), (edge_g2, "Value"), clamp=True)
    # keep interior solid: restrict grain influence to edges using mask*(1-mask)
    mask = mask_sum

    # ---- Colours ----
    rust_var = noise(-650, -200, 9.0, detail=5.0, rough=0.6)
    rust_col = ramp(-400, -200, [
        (0.25, (0.16, 0.055, 0.02, 1)),
        (0.50, (0.42, 0.16, 0.05, 1)),
        (0.80, (0.62, 0.27, 0.07, 1)),
    ], rust_var)

    steel_var = noise(-650, -450, 25.0, detail=4.0, rough=0.5)
    steel_col = ramp(-400, -450, [
        (0.3, (0.14, 0.145, 0.15, 1)),
        (0.7, (0.22, 0.225, 0.235, 1)),
    ], steel_var)

    col_mix = node("ShaderNodeMixRGB", 450, -200, blend_type='MIX')
    link(mask, "Value", col_mix, "Fac")
    link(steel_col, "Color", col_mix, "Color1")
    link(rust_col, "Color", col_mix, "Color2")
    link(col_mix, "Color", bsdf, "Base Color")

    # ---- Roughness: steel smooth, rust rough ----
    rr = noise(-650, -700, 30.0, detail=4.0, rough=0.6)
    rough_steel = math('MULTIPLY_ADD', 0, -700, (rr, "Fac"), 0.2)
    rough_steel.inputs[2].default_value = 0.22  # 0.22..0.42
    rough_rust = math('MULTIPLY_ADD', 0, -850, (rr, "Fac"), 0.2)
    rough_rust.inputs[2].default_value = 0.75  # 0.75..0.95
    rough_mix = node("ShaderNodeMixRGB", 450, -700, blend_type='MIX')
    link(mask, "Value", rough_mix, "Fac")
    link(rough_steel, "Value", rough_mix, "Color1")
    link(rough_rust, "Value", rough_mix, "Color2")
    link(rough_mix, "Color", bsdf, "Roughness")

    # ---- Metallic: steel fully metal, rust mostly not ----
    metal = math('MULTIPLY_ADD', 450, -950, (mask, "Value"), -0.9)
    metal.inputs[2].default_value = 1.0  # 1 - 0.9*mask
    link(metal, "Value", bsdf, "Metallic")

    # ---- Relief: rust raised, plus pitted/grainy rust, light steel scratches ----
    pit = noise(-450, -1000, 45.0, detail=6.0, rough=0.7)
    pit_s = math('MULTIPLY', 0, -1050, (pit, "Fac"), 0.35)
    height_rust = math('ADD', 250, -1050, (mask, "Value"), (pit_s, "Value"))
    steel_s = math('MULTIPLY', 0, -1200, (fine, "Fac"), 0.05)
    height = math('ADD', 450, -1100, (height_rust, "Value"), (steel_s, "Value"))

    bump = node("ShaderNodeBump", 1100, -500)
    bump.inputs["Strength"].default_value = 0.8
    bump.inputs["Distance"].default_value = 0.004
    link(height, "Value", bump, "Height")
    link(bump, "Normal", bsdf, "Normal")

    return mat
