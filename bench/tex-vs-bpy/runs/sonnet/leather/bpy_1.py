import bpy


def make_material():
    mat = bpy.data.materials.new("DarkBrownLeather")
    mat.use_nodes = True
    nt = mat.node_tree
    nt.nodes.clear()
    N = nt.nodes
    L = nt.links

    def node(t, x, y, **props):
        n = N.new(t)
        n.location = (x, y)
        for k, v in props.items():
            setattr(n, k, v)
        return n

    def ramp(x, y, stops):
        r = node("ShaderNodeValToRGB", x, y)
        cr = r.color_ramp
        while len(cr.elements) > len(stops):
            cr.elements.remove(cr.elements[-1])
        while len(cr.elements) < len(stops):
            cr.elements.new(0.5)
        for e, (p, c) in zip(cr.elements, stops):
            e.position = p
            e.color = c
        return r

    texco = node("ShaderNodeTexCoord", -1600, 0)

    # --- fine pebbled grain (~2.5 mm cells) ---
    warp = node("ShaderNodeTexNoise", -1400, 250, noise_dimensions='3D')
    warp.inputs["Scale"].default_value = 90.0
    warp.inputs["Detail"].default_value = 2.0
    warp.inputs["Roughness"].default_value = 0.5
    L.new(texco.outputs["Object"], warp.inputs["Vector"])

    vadd = node("ShaderNodeVectorMath", -1200, 200, operation='ADD')
    vscale = node("ShaderNodeVectorMath", -1200, 350, operation='SCALE')
    vscale.inputs["Scale"].default_value = 0.0015
    L.new(warp.outputs["Color"], vscale.inputs[0])
    L.new(texco.outputs["Object"], vadd.inputs[0])
    L.new(vscale.outputs["Vector"], vadd.inputs[1])

    vor = node("ShaderNodeTexVoronoi", -1000, 200, voronoi_dimensions='3D',
               feature='F1', distance='EUCLIDEAN')
    vor.inputs["Scale"].default_value = 380.0
    vor.inputs["Randomness"].default_value = 1.0
    L.new(vadd.outputs["Vector"], vor.inputs["Vector"])

    # pebble dome: 0 at cell boundary-ish, 1 at centre
    dome = ramp(-800, 200, [(0.0, (1, 1, 1, 1)), (0.55, (0.0, 0.0, 0.0, 1))])
    L.new(vor.outputs["Distance"], dome.inputs["Fac"])

    # second, finer wrinkle noise
    fine = node("ShaderNodeTexNoise", -1000, -100, noise_dimensions='3D')
    fine.inputs["Scale"].default_value = 700.0
    fine.inputs["Detail"].default_value = 3.0
    fine.inputs["Roughness"].default_value = 0.6
    L.new(texco.outputs["Object"], fine.inputs["Vector"])

    # --- worn patches mask ---
    wn = node("ShaderNodeTexNoise", -1400, -450, noise_dimensions='3D')
    wn.inputs["Scale"].default_value = 4.0
    wn.inputs["Detail"].default_value = 5.0
    wn.inputs["Roughness"].default_value = 0.6
    L.new(texco.outputs["Object"], wn.inputs["Vector"])
    wn2 = node("ShaderNodeTexNoise", -1400, -700, noise_dimensions='3D')
    wn2.inputs["Scale"].default_value = 25.0
    wn2.inputs["Detail"].default_value = 4.0
    L.new(texco.outputs["Object"], wn2.inputs["Vector"])
    wmix = node("ShaderNodeMath", -1150, -500, operation='ADD')
    wmix.use_clamp = True
    L.new(wn.outputs["Fac"], wmix.inputs[0])
    wmx2 = node("ShaderNodeMath", -1300, -700, operation='MULTIPLY')
    wmx2.inputs[1].default_value = 0.25
    L.new(wn2.outputs["Fac"], wmx2.inputs[0])
    L.new(wmx2.outputs["Value"], wmix.inputs[1])
    wear = ramp(-950, -500, [(0.58, (0, 0, 0, 1)), (0.72, (1, 1, 1, 1))])
    L.new(wmix.outputs["Value"], wear.inputs["Fac"])

    # --- height ---
    h1 = node("ShaderNodeMath", -550, 100, operation='MULTIPLY')
    h1.inputs[1].default_value = 0.8
    L.new(dome.outputs["Color"], h1.inputs[0])
    h2 = node("ShaderNodeMath", -380, 100, operation='MULTIPLY_ADD')
    h2.inputs[1].default_value = 0.2
    L.new(fine.outputs["Fac"], h2.inputs[0])
    L.new(h1.outputs["Value"], h2.inputs[2])
    # worn areas are smoother
    hw = node("ShaderNodeMath", -200, 0, operation='MULTIPLY')
    wsm = node("ShaderNodeMath", -380, -150, operation='MULTIPLY_ADD')
    wsm.inputs[1].default_value = -0.45
    wsm.inputs[2].default_value = 1.0
    L.new(wear.outputs["Color"], wsm.inputs[0])
    L.new(h2.outputs["Value"], hw.inputs[0])
    L.new(wsm.outputs["Value"], hw.inputs[1])

    bump = node("ShaderNodeBump", 0, -100)
    bump.inputs["Strength"].default_value = 0.6
    bump.inputs["Distance"].default_value = 0.0008
    L.new(hw.outputs["Value"], bump.inputs["Height"])

    # --- colour ---
    base = ramp(-550, 400, [(0.0, (0.030, 0.014, 0.008, 1)),
                            (1.0, (0.075, 0.037, 0.020, 1))])
    # grain-dependent darkening in crevices
    L.new(dome.outputs["Color"], base.inputs["Fac"])
    cmix = node("ShaderNodeMix", -300, 350, data_type='RGBA')
    worn_col = node("ShaderNodeRGB", -550, 600)
    worn_col.outputs[0].default_value = (0.17, 0.095, 0.052, 1)
    wmask = node("ShaderNodeMath", -550, -350, operation='MULTIPLY')
    wmask.inputs[1].default_value = 0.75
    L.new(wear.outputs["Color"], wmask.inputs[0])
    L.new(wmask.outputs["Value"], cmix.inputs[0])
    L.new(base.outputs["Color"], cmix.inputs[6])
    L.new(worn_col.outputs[0], cmix.inputs[7])

    # roughness: semi-matte, worn is rougher; crevices rougher
    rmix = node("ShaderNodeMath", -300, -350, operation='MULTIPLY_ADD')
    rmix.inputs[1].default_value = 0.15
    rmix.inputs[2].default_value = 0.52
    L.new(wear.outputs["Color"], rmix.inputs[0])
    rgr = node("ShaderNodeMath", -100, -350, operation='SUBTRACT')
    rgr.inputs[1].default_value = 0.0
    L.new(rmix.outputs["Value"], rgr.inputs[0])
    rfin = node("ShaderNodeMath", 100, -350, operation='ADD')
    rinv = node("ShaderNodeMath", -100, -480, operation='MULTIPLY')
    rinv.inputs[1].default_value = -0.08
    L.new(dome.outputs["Color"], rinv.inputs[0])
    L.new(rgr.outputs["Value"], rfin.inputs[0])
    L.new(rinv.outputs["Value"], rfin.inputs[1])

    bsdf = node("ShaderNodeBsdfPrincipled", 300, 100)
    bsdf.inputs["Metallic"].default_value = 0.0
    bsdf.inputs["IOR"].default_value = 1.45
    L.new(cmix.outputs[2], bsdf.inputs["Base Color"])
    L.new(rfin.outputs["Value"], bsdf.inputs["Roughness"])
    L.new(bump.outputs["Normal"], bsdf.inputs["Normal"])

    out = node("ShaderNodeOutputMaterial", 600, 100)
    L.new(bsdf.outputs["BSDF"], out.inputs["Surface"])
    return mat
