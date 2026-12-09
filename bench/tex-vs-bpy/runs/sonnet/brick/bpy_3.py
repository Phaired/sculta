import bpy


def make_material():
    mat = bpy.data.materials.new("RedBrickWall")
    mat.use_nodes = True
    nt = mat.node_tree
    nodes, links = nt.nodes, nt.links
    nodes.clear()

    def new(idname, x, y, **props):
        n = nodes.new(idname)
        n.location = (x, y)
        for k, v in props.items():
            setattr(n, k, v)
        return n

    out = new("ShaderNodeOutputMaterial", 1800, 0)
    bsdf = new("ShaderNodeBsdfPrincipled", 1500, 0)
    links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])
    bsdf.inputs["Metallic"].default_value = 0.0

    tc = new("ShaderNodeTexCoord", -1600, 0)

    # Face selection weights from object-space normal (cube faces are axis aligned)
    nsep = new("ShaderNodeSeparateXYZ", -1400, 300)
    links.new(tc.outputs["Normal"], nsep.inputs["Vector"])
    weights = []
    for i, axis in enumerate(("X", "Y", "Z")):
        ab = new("ShaderNodeMath", -1200, 400 - 120 * i, operation="ABSOLUTE")
        links.new(nsep.outputs[axis], ab.inputs[0])
        gt = new("ShaderNodeMath", -1000, 400 - 120 * i, operation="GREATER_THAN")
        links.new(ab.outputs[0], gt.inputs[0])
        gt.inputs[1].default_value = 0.5
        weights.append(gt)

    psep = new("ShaderNodeSeparateXYZ", -1400, -100)
    links.new(tc.outputs["Object"], psep.inputs["Vector"])

    def planar(u, v, x, y):
        c = new("ShaderNodeCombineXYZ", x, y)
        links.new(psep.outputs[u], c.inputs["X"])
        links.new(psep.outputs[v], c.inputs["Y"])
        return c

    # (u, v) with v being the vertical axis for the side faces
    planes = [("Y", "Z"), ("X", "Z"), ("X", "Y")]
    vecs = [planar(u, v, -1000, -200 - 150 * i) for i, (u, v) in enumerate(planes)]

    def brick(vec, x, y, c1, c2, mortar):
        b = new("ShaderNodeTexBrick", x, y, offset=0.5, offset_frequency=2,
                squash=1.0, squash_frequency=2)
        links.new(vec.outputs["Vector"], b.inputs["Vector"])
        b.inputs["Color1"].default_value = c1
        b.inputs["Color2"].default_value = c2
        b.inputs["Mortar"].default_value = mortar
        b.inputs["Scale"].default_value = 1.0
        b.inputs["Mortar Size"].default_value = 0.01
        b.inputs["Mortar Smooth"].default_value = 0.08
        b.inputs["Bias"].default_value = 0.0
        b.inputs["Brick Width"].default_value = 0.215
        b.inputs["Row Height"].default_value = 0.065
        return b

    def blend3(items, x, y):
        """items: three color outputs; weights exclusive."""
        m1 = new("ShaderNodeMix", x, y, data_type="RGBA")
        links.new(weights[1].outputs[0], m1.inputs[0])
        links.new(items[0], m1.inputs[6])
        links.new(items[1], m1.inputs[7])
        m2 = new("ShaderNodeMix", x + 200, y, data_type="RGBA")
        links.new(weights[2].outputs[0], m2.inputs[0])
        links.new(m1.outputs[2], m2.inputs[6])
        links.new(items[2], m2.inputs[7])
        return m2.outputs[2]

    grey = (0.55, 0.55, 0.53, 1.0)
    c1 = (0.30, 0.055, 0.035, 1.0)
    c2 = (0.62, 0.17, 0.09, 1.0)

    col_outs, mask_outs = [], []
    for i, v in enumerate(vecs):
        cb = brick(v, -700, -100 - 300 * i, c1, c2, grey)
        col_outs.append(cb.outputs["Color"])
        mb = brick(v, -700, -1000 - 300 * i, (1, 1, 1, 1), (1, 1, 1, 1), (0, 0, 0, 1))
        mask_outs.append(mb.outputs["Color"])

    brick_col = blend3(col_outs, -300, -100)
    mask_rgb = blend3(mask_outs, -300, -1000)
    msep = new("ShaderNodeSeparateColor", -50, -1000)
    links.new(mask_rgb, msep.inputs["Color"])
    mask = msep.outputs["Red"]  # 1 on brick, 0 in mortar

    # Fine grain noise
    noise = new("ShaderNodeTexNoise", -300, 400, noise_dimensions="3D")
    links.new(tc.outputs["Object"], noise.inputs["Vector"])
    noise.inputs["Scale"].default_value = 60.0
    noise.inputs["Detail"].default_value = 6.0
    noise.inputs["Roughness"].default_value = 0.6

    # Colour modulation by grain
    nm = new("ShaderNodeMath", -50, 400, operation="MULTIPLY_ADD")
    links.new(noise.outputs["Fac"], nm.inputs[0])
    nm.inputs[1].default_value = 0.4
    nm.inputs[2].default_value = 0.8
    tint = new("ShaderNodeMix", 200, 100, data_type="RGBA", blend_type="MULTIPLY")
    tint.inputs[0].default_value = 1.0
    links.new(brick_col, tint.inputs[6])
    links.new(nm.outputs[0], tint.inputs[7])
    links.new(tint.outputs[2], bsdf.inputs["Base Color"])

    # Roughness: bricks slightly smoother than mortar, with grain
    rmap = new("ShaderNodeMapRange", 200, 400)
    links.new(noise.outputs["Fac"], rmap.inputs["Value"])
    rmap.inputs["To Min"].default_value = 0.75
    rmap.inputs["To Max"].default_value = 0.95
    rmix = new("ShaderNodeMath", 450, 300, operation="ADD")
    links.new(rmap.outputs["Result"], rmix.inputs[0])
    inv = new("ShaderNodeMath", 200, 250, operation="MULTIPLY")
    links.new(mask, inv.inputs[0])
    inv.inputs[1].default_value = -0.05
    links.new(inv.outputs[0], rmix.inputs[1])
    rclamp = new("ShaderNodeMath", 650, 300, operation="MINIMUM")
    links.new(rmix.outputs[0], rclamp.inputs[0])
    rclamp.inputs[1].default_value = 1.0
    links.new(rclamp.outputs[0], bsdf.inputs["Roughness"])

    # Height: mortar recessed, small grain on bricks
    hn = new("ShaderNodeMath", 200, -300, operation="MULTIPLY")
    links.new(noise.outputs["Fac"], hn.inputs[0])
    hn.inputs[1].default_value = 0.15
    height = new("ShaderNodeMath", 450, -300, operation="ADD")
    links.new(mask, height.inputs[0])
    links.new(hn.outputs[0], height.inputs[1])

    bump = new("ShaderNodeBump", 1000, -300)
    bump.inputs["Strength"].default_value = 1.0
    bump.inputs["Distance"].default_value = 0.01
    links.new(height.outputs[0], bump.inputs["Height"])
    links.new(bump.outputs["Normal"], bsdf.inputs["Normal"])

    return mat
