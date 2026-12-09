import bpy


def make_material():
    mat = bpy.data.materials.new("RedBrickRunningBond")
    mat.use_nodes = True
    nt = mat.node_tree
    nt.nodes.clear()
    N = nt.nodes
    L = nt.links

    def node(idtype, x, y, **attrs):
        n = N.new(idtype)
        n.location = (x, y)
        for k, v in attrs.items():
            setattr(n, k, v)
        return n

    def math(op, a=None, b=None, x=0, y=0, c=None):
        n = node("ShaderNodeMath", x, y, operation=op)
        for i, v in enumerate((a, b, c)):
            if v is None:
                continue
            if isinstance(v, (int, float)):
                n.inputs[i].default_value = v
            else:
                L.new(v, n.inputs[i])
        return n.outputs[0]

    # --- coordinates: pick planar projection per cube face (metres) ---
    tc = node("ShaderNodeTexCoord", -1800, 0)
    sp = node("ShaderNodeSeparateXYZ", -1600, 100)
    L.new(tc.outputs["Object"], sp.inputs[0])
    gn = node("ShaderNodeNewGeometry", -1800, -250)
    sn = node("ShaderNodeSeparateXYZ", -1600, -250)
    L.new(gn.outputs["Normal"], sn.inputs[0])
    anx = math("ABSOLUTE", sn.outputs["X"], x=-1400, y=-150)
    anz = math("ABSOLUTE", sn.outputs["Z"], x=-1400, y=-300)
    x_face = math("GREATER_THAN", anx, 0.5, x=-1250, y=-150)
    not_z = math("LESS_THAN", anz, 0.5, x=-1250, y=-300)
    X, Y, Z = sp.outputs["X"], sp.outputs["Y"], sp.outputs["Z"]
    # u = x on y/z faces, y on x faces
    u = math("MULTIPLY_ADD", math("SUBTRACT", Y, X, x=-1250, y=60), x_face,
             x=-1050, y=100, c=X)
    # v = y on z faces, z on x/y faces
    v = math("MULTIPLY_ADD", math("SUBTRACT", Z, Y, x=-1250, y=-30), not_z,
             x=-1050, y=-50, c=Y)
    uv = node("ShaderNodeCombineXYZ", -850, 0)
    L.new(u, uv.inputs["X"])
    L.new(v, uv.inputs["Y"])

    # --- bricks (cell = brick + joint: 0.225 x 0.075 m, joint 0.01 m) ---
    br = node("ShaderNodeTexBrick", -600, 200,
              offset=0.5, offset_frequency=2, squash=1.0, squash_frequency=2)
    br.inputs["Color1"].default_value = (0.42, 0.11, 0.07, 1.0)
    br.inputs["Color2"].default_value = (0.66, 0.24, 0.14, 1.0)
    br.inputs["Mortar"].default_value = (0.66, 0.65, 0.62, 1.0)
    br.inputs["Scale"].default_value = 1.0
    br.inputs["Mortar Size"].default_value = 0.01
    br.inputs["Mortar Smooth"].default_value = 0.02
    br.inputs["Bias"].default_value = 0.0
    br.inputs["Brick Width"].default_value = 0.225
    br.inputs["Row Height"].default_value = 0.075
    L.new(uv.outputs[0], br.inputs["Vector"])

    # fine grain noise
    ng = node("ShaderNodeTexNoise", -600, -150, noise_dimensions="3D")
    ng.inputs["Scale"].default_value = 250.0
    ng.inputs["Detail"].default_value = 6.0
    ng.inputs["Roughness"].default_value = 0.6
    L.new(tc.outputs["Object"], ng.inputs["Vector"])

    # soft large-scale blotches
    nb = node("ShaderNodeTexNoise", -600, -400, noise_dimensions="3D")
    nb.inputs["Scale"].default_value = 12.0
    nb.inputs["Detail"].default_value = 3.0
    L.new(tc.outputs["Object"], nb.inputs["Vector"])

    # colour modulation: 0.75 .. 1.15 grain, 0.9 .. 1.1 blotch
    grain = math("MULTIPLY_ADD", ng.outputs["Fac"], 0.4, x=-380, y=-150, c=0.75)
    blot = math("MULTIPLY_ADD", nb.outputs["Fac"], 0.3, x=-380, y=-400, c=0.85)
    mod = math("MULTIPLY", grain, blot, x=-200, y=-250)
    modc = node("ShaderNodeCombineXYZ", -50, -250)
    for s in ("X", "Y", "Z"):
        L.new(mod, modc.inputs[s])

    mix = node("ShaderNodeMix", 150, 150, data_type="RGBA", blend_type="MULTIPLY")
    mix.inputs[0].default_value = 1.0
    L.new(br.outputs["Color"], mix.inputs[6])
    L.new(modc.outputs[0], mix.inputs[7])
    mix_col = mix.outputs[2]

    # --- roughness: bricks ~0.8, mortar ~0.95 ---
    rmap = node("ShaderNodeMapRange", 150, -100)
    rmap.inputs["From Min"].default_value = 0.0
    rmap.inputs["From Max"].default_value = 1.0
    rmap.inputs["To Min"].default_value = 0.95
    rmap.inputs["To Max"].default_value = 0.8
    L.new(br.outputs["Fac"], rmap.inputs["Value"])
    rough = math("ADD", rmap.outputs["Result"],
                 math("MULTIPLY_ADD", ng.outputs["Fac"], 0.1, x=-200, y=-500, c=-0.05),
                 x=350, y=-100)
    rough = math("MAXIMUM", math("MINIMUM", rough, 1.0, x=500, y=-100), 0.0, x=650, y=-100)

    # --- height: recessed mortar plus surface grain ---
    h = math("ADD", br.outputs["Fac"],
             math("MULTIPLY", ng.outputs["Fac"], 0.08, x=-200, y=-600),
             x=150, y=-350)
    bump = node("ShaderNodeBump", 400, -350)
    bump.inputs["Strength"].default_value = 1.0
    bump.inputs["Distance"].default_value = 0.006
    L.new(h, bump.inputs["Height"])

    # --- shader ---
    bsdf = node("ShaderNodeBsdfPrincipled", 800, 0)
    L.new(mix_col, bsdf.inputs["Base Color"])
    L.new(rough, bsdf.inputs["Roughness"])
    bsdf.inputs["Metallic"].default_value = 0.0
    L.new(bump.outputs["Normal"], bsdf.inputs["Normal"])

    out = node("ShaderNodeOutputMaterial", 1100, 0)
    L.new(bsdf.outputs["BSDF"], out.inputs["Surface"])
    return mat
