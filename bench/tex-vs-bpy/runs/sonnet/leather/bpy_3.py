import bpy


def _ramp(nodes, loc, stops):
    n = nodes.new("ShaderNodeValToRGB")
    n.location = loc
    cr = n.color_ramp
    # ensure enough elements
    while len(cr.elements) < len(stops):
        cr.elements.new(0.5)
    for el, (pos, col) in zip(cr.elements, stops):
        el.position = pos
        el.color = col
    return n


def make_material():
    mat = bpy.data.materials.new("DarkBrownLeather")
    mat.use_nodes = True
    nt = mat.node_tree
    nodes, links = nt.nodes, nt.links
    nodes.clear()

    out = nodes.new("ShaderNodeOutputMaterial")
    out.location = (1400, 0)
    bsdf = nodes.new("ShaderNodeBsdfPrincipled")
    bsdf.location = (1100, 0)
    links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])

    tc = nodes.new("ShaderNodeTexCoord")
    tc.location = (-1400, 0)

    # --- Pebbled grain: cell creases (distance to edge) plus cell shape ---
    warp = nodes.new("ShaderNodeTexNoise")
    warp.location = (-1150, 250)
    warp.inputs["Scale"].default_value = 60.0
    warp.inputs["Detail"].default_value = 2.0
    warp.inputs["Roughness"].default_value = 0.5
    links.new(tc.outputs["Object"], warp.inputs["Vector"])

    vmix = nodes.new("ShaderNodeMixRGB")
    vmix.location = (-950, 200)
    vmix.blend_type = "ADD"
    vmix.inputs["Fac"].default_value = 0.0
    links.new(tc.outputs["Object"], vmix.inputs["Color1"])
    links.new(warp.outputs["Color"], vmix.inputs["Color2"])
    # small distortion of the coordinates
    vmix.inputs["Fac"].default_value = 0.012

    vedge = nodes.new("ShaderNodeTexVoronoi")
    vedge.location = (-700, 300)
    vedge.voronoi_dimensions = "3D"
    vedge.feature = "DISTANCE_TO_EDGE"
    vedge.inputs["Scale"].default_value = 260.0
    links.new(vmix.outputs["Color"], vedge.inputs["Vector"])

    vf1 = nodes.new("ShaderNodeTexVoronoi")
    vf1.location = (-700, 0)
    vf1.voronoi_dimensions = "3D"
    vf1.feature = "F1"
    vf1.inputs["Scale"].default_value = 260.0
    links.new(vmix.outputs["Color"], vf1.inputs["Vector"])

    edge_ramp = _ramp(nodes, (-450, 300), [(0.0, (0, 0, 0, 1)), (0.12, (1, 1, 1, 1))])
    links.new(vedge.outputs["Distance"], edge_ramp.inputs["Fac"])

    f1_ramp = _ramp(nodes, (-450, 0), [(0.0, (1, 1, 1, 1)), (0.9, (0.6, 0.6, 0.6, 1))])
    links.new(vf1.outputs["Distance"], f1_ramp.inputs["Fac"])

    pebble = nodes.new("ShaderNodeMixRGB")
    pebble.location = (-200, 200)
    pebble.blend_type = "MULTIPLY"
    pebble.inputs["Fac"].default_value = 1.0
    links.new(edge_ramp.outputs["Color"], pebble.inputs["Color1"])
    links.new(f1_ramp.outputs["Color"], pebble.inputs["Color2"])

    # fine micro-grain
    fine = nodes.new("ShaderNodeTexNoise")
    fine.location = (-700, -300)
    fine.inputs["Scale"].default_value = 900.0
    fine.inputs["Detail"].default_value = 3.0
    fine.inputs["Roughness"].default_value = 0.6
    links.new(tc.outputs["Object"], fine.inputs["Vector"])

    height = nodes.new("ShaderNodeMixRGB")
    height.location = (50, 150)
    height.blend_type = "MIX"
    height.inputs["Fac"].default_value = 0.2
    links.new(pebble.outputs["Color"], height.inputs["Color1"])
    links.new(fine.outputs["Fac"], height.inputs["Color2"])

    bump = nodes.new("ShaderNodeBump")
    bump.location = (800, -250)
    bump.inputs["Strength"].default_value = 0.6
    bump.inputs["Distance"].default_value = 0.002
    links.new(height.outputs["Color"], bump.inputs["Height"])
    links.new(bump.outputs["Normal"], bsdf.inputs["Normal"])

    # --- Worn patches: large-scale noise ---
    wn = nodes.new("ShaderNodeTexNoise")
    wn.location = (-700, -650)
    wn.inputs["Scale"].default_value = 3.5
    wn.inputs["Detail"].default_value = 5.0
    wn.inputs["Roughness"].default_value = 0.6
    wn.inputs["Distortion"].default_value = 0.5
    links.new(tc.outputs["Object"], wn.inputs["Vector"])

    wn2 = nodes.new("ShaderNodeTexNoise")
    wn2.location = (-700, -900)
    wn2.inputs["Scale"].default_value = 18.0
    wn2.inputs["Detail"].default_value = 4.0
    wn2.inputs["Roughness"].default_value = 0.6
    links.new(tc.outputs["Object"], wn2.inputs["Vector"])

    wmix = nodes.new("ShaderNodeMixRGB")
    wmix.location = (-450, -700)
    wmix.blend_type = "MIX"
    wmix.inputs["Fac"].default_value = 0.3
    links.new(wn.outputs["Fac"], wmix.inputs["Color1"])
    links.new(wn2.outputs["Fac"], wmix.inputs["Color2"])

    wear = _ramp(nodes, (-200, -700), [(0.5, (0, 0, 0, 1)), (0.62, (1, 1, 1, 1))])
    links.new(wmix.outputs["Color"], wear.inputs["Fac"])

    # --- Colour ---
    # per-cell variation
    cell_var = _ramp(nodes, (-200, -400), [(0.0, (0.55, 0.55, 0.55, 1)), (1.0, (1, 1, 1, 1))])
    links.new(vf1.outputs["Distance"], cell_var.inputs["Fac"])

    base = nodes.new("ShaderNodeMixRGB")
    base.location = (100, -450)
    base.blend_type = "MULTIPLY"
    base.inputs["Fac"].default_value = 0.0
    base.inputs["Color1"].default_value = (0.055, 0.028, 0.014, 1.0)
    base.inputs["Color2"].default_value = (1, 1, 1, 1)
    base.inputs["Fac"].default_value = 0.35
    links.new(pebble.outputs["Color"], base.inputs["Color2"])

    worn_col = nodes.new("ShaderNodeMixRGB")
    worn_col.location = (400, -450)
    worn_col.blend_type = "MIX"
    worn_col.inputs["Color2"].default_value = (0.19, 0.095, 0.045, 1.0)
    links.new(wear.outputs["Color"], worn_col.inputs["Fac"])
    links.new(base.outputs["Color"], worn_col.inputs["Color1"])

    links.new(worn_col.outputs["Color"], bsdf.inputs["Base Color"])

    # --- Roughness: semi-matte, worn areas a bit smoother/shinier-lighter ---
    rough = nodes.new("ShaderNodeMapRange")
    rough.location = (400, -750)
    rough.inputs["From Min"].default_value = 0.0
    rough.inputs["From Max"].default_value = 1.0
    rough.inputs["To Min"].default_value = 0.5
    rough.inputs["To Max"].default_value = 0.68
    links.new(wear.outputs["Color"], rough.inputs["Value"])

    rmod = nodes.new("ShaderNodeMath")
    rmod.location = (650, -750)
    rmod.operation = "ADD"
    links.new(rough.outputs["Result"], rmod.inputs[0])
    rmod.inputs[1].default_value = 0.0
    links.new(fine.outputs["Fac"], rmod.inputs[1])
    # scale fine noise contribution down
    rscale = nodes.new("ShaderNodeMath")
    rscale.location = (500, -950)
    rscale.operation = "MULTIPLY"
    rscale.inputs[1].default_value = 0.08
    links.new(fine.outputs["Fac"], rscale.inputs[0])
    links.new(rscale.outputs["Value"], rmod.inputs[1])

    links.new(rmod.outputs["Value"], bsdf.inputs["Roughness"])

    bsdf.inputs["Metallic"].default_value = 0.0
    bsdf.inputs["Specular"].default_value = 0.35

    return mat
