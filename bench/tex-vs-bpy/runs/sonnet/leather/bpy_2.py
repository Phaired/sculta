import bpy


def make_material():
    mat = bpy.data.materials.new("AgedBrownLeather")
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

    def ramp(x, y, stops, interp='LINEAR'):
        r = node('ShaderNodeValToRGB', x, y)
        r.color_ramp.interpolation = interp
        cr = r.color_ramp
        while len(cr.elements) > len(stops):
            cr.elements.remove(cr.elements[-1])
        while len(cr.elements) < len(stops):
            cr.elements.new(0.5)
        for e, (p, c) in zip(cr.elements, stops):
            e.position = p
            e.color = c
        return r

    def math(op, x, y, a=None, b=None, clamp=False):
        m = node('ShaderNodeMath', x, y, operation=op, use_clamp=clamp)
        if a is not None:
            m.inputs[0].default_value = a
        if b is not None:
            m.inputs[1].default_value = b
        return m

    out = node('ShaderNodeOutputMaterial', 1800, 0)
    bsdf = node('ShaderNodeBsdfPrincipled', 1500, 0)
    L.new(bsdf.outputs['BSDF'], out.inputs['Surface'])

    tc = node('ShaderNodeTexCoord', -1400, 0)
    obj = tc.outputs['Object']

    # Warp coordinates slightly so cells are irregular
    warp = node('ShaderNodeTexNoise', -1200, 300, noise_dimensions='3D')
    warp.inputs['Scale'].default_value = 120.0
    warp.inputs['Detail'].default_value = 1.0
    L.new(obj, warp.inputs['Vector'])
    wmix = node('ShaderNodeVectorMath', -1000, 300, operation='MULTIPLY_ADD')
    wmix.inputs[1].default_value = (0.0012, 0.0012, 0.0012)
    L.new(warp.outputs['Color'], wmix.inputs[0])
    L.new(obj, wmix.inputs[2])

    # Pebble grain: ~3 mm cells
    vor = node('ShaderNodeTexVoronoi', -800, 300, voronoi_dimensions='3D',
               feature='F1', distance='EUCLIDEAN')
    vor.inputs['Scale'].default_value = 380.0
    vor.inputs['Randomness'].default_value = 0.9
    L.new(wmix.outputs['Vector'], vor.inputs['Vector'])

    # Second, smaller cell layer
    vor2 = node('ShaderNodeTexVoronoi', -800, 0, voronoi_dimensions='3D',
                feature='F1')
    vor2.inputs['Scale'].default_value = 900.0
    vor2.inputs['Randomness'].default_value = 1.0
    L.new(obj, vor2.inputs['Vector'])

    # cell height: dome (1 at centre, 0 at edges)
    dome = ramp(-550, 300, [(0.0, (1, 1, 1, 1)), (0.45, (0.35, 0.35, 0.35, 1)),
                            (0.8, (0.0, 0.0, 0.0, 1))])
    L.new(vor.outputs['Distance'], dome.inputs['Fac'])
    dome2 = ramp(-550, 0, [(0.0, (1, 1, 1, 1)), (0.9, (0.0, 0.0, 0.0, 1))])
    L.new(vor2.outputs['Distance'], dome2.inputs['Fac'])

    # fine creasing noise
    fine = node('ShaderNodeTexNoise', -800, -300, noise_dimensions='3D')
    fine.inputs['Scale'].default_value = 250.0
    fine.inputs['Detail'].default_value = 6.0
    fine.inputs['Roughness'].default_value = 0.6
    L.new(obj, fine.inputs['Vector'])

    h1 = math('MULTIPLY', -300, 300, b=0.65)
    L.new(dome.outputs['Color'], h1.inputs[0])
    h2 = math('MULTIPLY', -300, 0, b=0.2)
    L.new(dome2.outputs['Color'], h2.inputs[0])
    h3 = math('MULTIPLY', -300, -300, b=0.15)
    L.new(fine.outputs['Fac'], h3.inputs[0])
    hs = math('ADD', -100, 200)
    L.new(h1.outputs[0], hs.inputs[0])
    L.new(h2.outputs[0], hs.inputs[1])
    height = math('ADD', 100, 100)
    L.new(hs.outputs[0], height.inputs[0])
    L.new(h3.outputs[0], height.inputs[1])

    # Wear mask: large, soft, broken up
    wear_lo = node('ShaderNodeTexNoise', -800, -650, noise_dimensions='3D')
    wear_lo.inputs['Scale'].default_value = 3.5
    wear_lo.inputs['Detail'].default_value = 5.0
    wear_lo.inputs['Roughness'].default_value = 0.55
    wear_lo.inputs['Distortion'].default_value = 0.4
    L.new(obj, wear_lo.inputs['Vector'])
    wear_hi = node('ShaderNodeTexNoise', -800, -950, noise_dimensions='3D')
    wear_hi.inputs['Scale'].default_value = 40.0
    wear_hi.inputs['Detail'].default_value = 4.0
    L.new(obj, wear_hi.inputs['Vector'])
    wsum = math('MULTIPLY_ADD', -550, -700, a=0.0, b=0.0)
    # lo*0.8 + hi*0.2 via two nodes
    wlo = math('MULTIPLY', -550, -650, b=0.8)
    L.new(wear_lo.outputs['Fac'], wlo.inputs[0])
    whi = math('MULTIPLY', -550, -850, b=0.2)
    L.new(wear_hi.outputs['Fac'], whi.inputs[0])
    N.remove(wsum)
    wadd = math('ADD', -350, -750)
    L.new(wlo.outputs[0], wadd.inputs[0])
    L.new(whi.outputs[0], wadd.inputs[1])
    wmask = ramp(-150, -750, [(0.52, (0, 0, 0, 1)), (0.66, (1, 1, 1, 1))])
    L.new(wadd.outputs[0], wmask.inputs['Fac'])

    # Per-cell colour variation
    cellvar = node('ShaderNodeTexNoise', -800, -1200, noise_dimensions='3D')
    cellvar.inputs['Scale'].default_value = 18.0
    cellvar.inputs['Detail'].default_value = 3.0
    L.new(obj, cellvar.inputs['Vector'])

    base_ramp = ramp(-300, -1100, [(0.0, (0.050, 0.025, 0.014, 1)),
                                   (1.0, (0.085, 0.042, 0.022, 1))])
    L.new(cellvar.outputs['Fac'], base_ramp.inputs['Fac'])

    # darken crevices between pebbles
    crev = math('MULTIPLY_ADD', 100, -500, b=0.35, a=0.0)
    L.new(dome.outputs['Color'], crev.inputs[0])
    crev.inputs[2].default_value = 0.65
    cmul = node('ShaderNodeMix', 350, -600, data_type='RGBA', blend_type='MULTIPLY')
    cmul.inputs['Factor'].default_value = 1.0
    L.new(base_ramp.outputs['Color'], cmul.inputs['A'])
    L.new(crev.outputs[0], cmul.inputs['B'])
    # B expects colour; use a combine to feed gray
    comb = node('ShaderNodeCombineColor', 200, -520)
    for i in range(3):
        L.new(crev.outputs[0], comb.inputs[i])
    L.links.remove(cmul.inputs['B'].links[0]) if cmul.inputs['B'].links else None
    L.new(comb.outputs['Color'], cmul.inputs['B'])

    # worn colour: lighter, warmer brown
    worn_col = node('ShaderNodeMix', 650, -600, data_type='RGBA', blend_type='MIX')
    worn_fac = math('MULTIPLY', 450, -800, b=0.85)
    L.new(wmask.outputs['Color'], worn_fac.inputs[0])
    L.new(worn_fac.outputs[0], worn_col.inputs['Factor'])
    L.new(cmul.outputs['Result'], worn_col.inputs['A'])
    worn_col.inputs['B'].default_value = (0.20, 0.115, 0.062, 1)
    L.new(worn_col.outputs['Result'], bsdf.inputs['Base Color'])

    # Roughness: semi-matte, rougher/lighter patches slightly
    rough = ramp(850, -300, [(0.0, (0.50, 0.50, 0.50, 1)),
                             (1.0, (0.68, 0.68, 0.68, 1))])
    L.new(wmask.outputs['Color'], rough.inputs['Fac'])
    rn = math('MULTIPLY_ADD', 1100, -300, b=0.0)
    rj = node('ShaderNodeMath', 1100, -300, operation='ADD')
    N.remove(rn)
    jit = math('MULTIPLY', 900, -500, b=0.08)
    L.new(fine.outputs['Fac'], jit.inputs[0])
    L.new(rough.outputs['Color'], rj.inputs[0])
    L.new(jit.outputs[0], rj.inputs[1])
    rc = math('MINIMUM', 1250, -300, b=1.0)
    L.new(rj.outputs[0], rc.inputs[0])
    L.new(rc.outputs[0], bsdf.inputs['Roughness'])

    bsdf.inputs['Metallic'].default_value = 0.0
    if 'Specular IOR Level' in bsdf.inputs:
        bsdf.inputs['Specular IOR Level'].default_value = 0.4

    # Bump
    bump = node('ShaderNodeBump', 1200, -50)
    bump.inputs['Strength'].default_value = 0.6
    bump.inputs['Distance'].default_value = 0.003
    L.new(height.outputs[0], bump.inputs['Height'])
    L.new(bump.outputs['Normal'], bsdf.inputs['Normal'])

    return mat
