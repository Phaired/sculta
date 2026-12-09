import bpy


def make_material():
    mat = bpy.data.materials.new("RedBrickWall")
    mat.use_nodes = True
    nt = mat.node_tree
    nodes, links = nt.nodes, nt.links
    nodes.clear()

    def node(t, x, y, **kw):
        n = nodes.new(t)
        n.location = (x, y)
        for k, v in kw.items():
            setattr(n, k, v)
        return n

    def math(op, x, y, a=None, b=None, clamp=False):
        n = node("ShaderNodeMath", x, y, operation=op)
        n.use_clamp = clamp
        for i, v in enumerate((a, b)):
            if v is None:
                continue
            if isinstance(v, (int, float)):
                n.inputs[i].default_value = v
            else:
                links.new(v, n.inputs[i])
        return n

    out = node("ShaderNodeOutputMaterial", 1400, 0)
    bsdf = node("ShaderNodeBsdfPrincipled", 1100, 0)
    links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])

    # ---- coordinates: wall plane (u horizontal, v vertical), metres ----
    tc = node("ShaderNodeTexCoord", -1400, 0)
    sep = node("ShaderNodeSeparateXYZ", -1200, 100)
    links.new(tc.outputs["Object"], sep.inputs[0])
    nsep = node("ShaderNodeSeparateXYZ", -1200, -150)
    links.new(tc.outputs["Normal"], nsep.inputs[0])

    u = math('ADD', -1000, 200, sep.outputs["X"], sep.outputs["Y"])
    nz = math('ABSOLUTE', -1000, -150, nsep.outputs["Z"])
    topmask = math('GREATER_THAN', -850, -150, nz.outputs[0], 0.5)
    vy = math('MULTIPLY', -700, -100, topmask.outputs[0], sep.outputs["Y"])
    v = math('ADD', -550, 50, sep.outputs["Z"], vy.outputs[0])

    comb = node("ShaderNodeCombineXYZ", -400, 100)
    links.new(u.outputs[0], comb.inputs["X"])
    links.new(v.outputs[0], comb.inputs["Y"])

    # ---- bricks: pitch = brick + 1 cm joint ----
    brick = node("ShaderNodeTexBrick", -200, 150,
                 offset=0.5, offset_frequency=2, squash=1.0, squash_frequency=2)
    brick.inputs["Scale"].default_value = 1.0
    brick.inputs["Mortar Size"].default_value = 0.01
    brick.inputs["Mortar Smooth"].default_value = 0.002
    brick.inputs["Bias"].default_value = 0.0
    brick.inputs["Brick Width"].default_value = 0.225
    brick.inputs["Row Height"].default_value = 0.075
    brick.inputs["Color1"].default_value = (0.36, 0.09, 0.055, 1)
    brick.inputs["Color2"].default_value = (0.58, 0.20, 0.11, 1)
    brick.inputs["Mortar"].default_value = (0.62, 0.62, 0.60, 1)
    links.new(comb.outputs[0], brick.inputs["Vector"])

    # fine grain
    noise = node("ShaderNodeTexNoise", -200, -250)
    noise.inputs["Scale"].default_value = 120.0
    noise.inputs["Detail"].default_value = 6.0
    noise.inputs["Roughness"].default_value = 0.6
    links.new(tc.outputs["Object"], noise.inputs["Vector"])
    grain = math('MULTIPLY_ADD', 0, -250, noise.outputs["Fac"], 0.6)
    grain.inputs[2].default_value = 0.7

    mix = node("ShaderNodeMixRGB", 250, 100, blend_type='MULTIPLY')
    mix.inputs["Fac"].default_value = 1.0
    links.new(brick.outputs["Color"], mix.inputs["Color1"])
    links.new(grain.outputs[0], mix.inputs["Color2"])
    links.new(mix.outputs["Color"], bsdf.inputs["Base Color"])

    # ---- roughness: bricks slightly smoother than mortar ----
    rough = node("ShaderNodeMapRange", 500, -150)
    rough.inputs["From Min"].default_value = 0.0
    rough.inputs["From Max"].default_value = 1.0
    rough.inputs["To Min"].default_value = 0.8
    rough.inputs["To Max"].default_value = 0.95
    links.new(brick.outputs["Fac"], rough.inputs["Value"])
    rn = math('MULTIPLY_ADD', 700, -150, noise.outputs["Fac"], 0.2)
    links.new(rough.outputs["Result"], rn.inputs[2])
    rc = math('MINIMUM', 850, -150, rn.outputs[0], 1.0)
    links.new(rc.outputs[0], bsdf.inputs["Roughness"])
    bsdf.inputs["Metallic"].default_value = 0.0
    bsdf.inputs["Specular"].default_value = 0.2

    # ---- relief: joints recessed ----
    inv = math('SUBTRACT', 250, -400, 1.0, brick.outputs["Fac"])
    nh = math('MULTIPLY', 250, -550, noise.outputs["Fac"], 0.15)
    h = math('ADD', 450, -450, inv.outputs[0], nh.outputs[0])
    bump = node("ShaderNodeBump", 800, -450)
    bump.inputs["Strength"].default_value = 1.0
    bump.inputs["Distance"].default_value = 0.01
    links.new(h.outputs[0], bump.inputs["Height"])
    links.new(bump.outputs["Normal"], bsdf.inputs["Normal"])

    return mat
