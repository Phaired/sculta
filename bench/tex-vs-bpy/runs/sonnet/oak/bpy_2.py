import bpy

PLANK_W = 0.12


def make_material():
    mat = bpy.data.materials.new("OakPlanks")
    mat.use_nodes = True
    nt = mat.node_tree
    nt.nodes.clear()
    N = nt.nodes
    L = nt.links

    def put(v, sock):
        if isinstance(v, bpy.types.NodeSocket):
            L.new(v, sock)
        elif v is not None:
            sock.default_value = v

    def math(op, a, b=None, c=None, clamp=False):
        n = N.new("ShaderNodeMath")
        n.operation = op
        n.use_clamp = clamp
        put(a, n.inputs[0])
        put(b, n.inputs[1])
        put(c, n.inputs[2])
        return n.outputs[0]

    def mixf(fac, a, b):
        n = N.new("ShaderNodeMix")
        n.data_type = "FLOAT"
        put(fac, n.inputs[0])
        put(a, n.inputs[2])
        put(b, n.inputs[3])
        return n.outputs[0]

    def mixc(fac, a, b, blend="MIX"):
        n = N.new("ShaderNodeMix")
        n.data_type = "RGBA"
        n.blend_type = blend
        put(fac, n.inputs[0])
        put(a, n.inputs[6])
        put(b, n.inputs[7])
        return n.outputs[2]

    def xyz(x, y, z):
        n = N.new("ShaderNodeCombineXYZ")
        put(x, n.inputs[0])
        put(y, n.inputs[1])
        put(z, n.inputs[2])
        return n.outputs[0]

    def maprange(v, a, b, c, d):
        n = N.new("ShaderNodeMapRange")
        n.clamp = True
        put(v, n.inputs["Value"])
        n.inputs["From Min"].default_value = a
        n.inputs["From Max"].default_value = b
        n.inputs["To Min"].default_value = c
        n.inputs["To Max"].default_value = d
        return n.outputs[0]

    def white(w):
        n = N.new("ShaderNodeTexWhiteNoise")
        n.noise_dimensions = "1D"
        put(w, n.inputs["W"])
        return n.outputs["Value"]

    # ---- coordinates ----
    tc = N.new("ShaderNodeTexCoord")
    sp = N.new("ShaderNodeSeparateXYZ")
    L.new(tc.outputs["Object"], sp.inputs[0])
    sn = N.new("ShaderNodeSeparateXYZ")
    L.new(tc.outputs["Normal"], sn.inputs[0])
    ox, oy, oz = sp.outputs[0], sp.outputs[1], sp.outputs[2]

    # Planks run along Z; width across X (or across Y on faces facing +-X)
    nxa = math("ABSOLUTE", sn.outputs[0])
    use_y = math("GREATER_THAN", nxa, 0.5)
    across = mixf(use_y, ox, oy)
    along = oz

    scaled = math("DIVIDE", across, PLANK_W)
    pid = math("FLOOR", scaled)
    local = math("FRACT", scaled)
    inv_local = math("SUBTRACT", 1.0, local)
    edge = math("MINIMUM", local, inv_local)
    dist_m = math("MULTIPLY", edge, PLANK_W)
    gap = maprange(dist_m, 0.0006, 0.0017, 1.0, 0.0)

    r1 = white(pid)
    r2 = white(math("ADD", pid, 17.3))
    r3 = white(math("ADD", pid, 41.7))

    # ---- grain bands ----
    shift = math("MULTIPLY", r2, 3.0)
    gx = math("ADD", across, shift)
    gy = math("MULTIPLY", r3, 9.0)
    gz = math("MULTIPLY", along, 0.08)
    gvec = xyz(gx, gy, gz)
    wave = N.new("ShaderNodeTexWave")
    wave.wave_type = "BANDS"
    wave.bands_direction = "X"
    wave.wave_profile = "SIN"
    L.new(gvec, wave.inputs["Vector"])
    wave.inputs["Scale"].default_value = 26.0
    wave.inputs["Distortion"].default_value = 5.0
    wave.inputs["Detail"].default_value = 2.0
    wave.inputs["Detail Scale"].default_value = 1.0
    wave.inputs["Detail Roughness"].default_value = 0.6
    grain = maprange(wave.outputs["Fac"], 0.25, 0.85, 0.0, 1.0)

    # ---- fine streaks ----
    fvec = xyz(gx, math("MULTIPLY", r1, 11.0), math("MULTIPLY", along, 0.1))
    fn = N.new("ShaderNodeTexNoise")
    fn.noise_dimensions = "3D"
    L.new(fvec, fn.inputs["Vector"])
    fn.inputs["Scale"].default_value = 180.0
    fn.inputs["Detail"].default_value = 3.0
    fn.inputs["Roughness"].default_value = 0.55
    fine = fn.outputs["Fac"]

    # ---- knots ----
    kvec = xyz(math("MULTIPLY", across, 3.0),
               math("MULTIPLY", along, 1.5),
               math("MULTIPLY", pid, 0.37))
    vor = N.new("ShaderNodeTexVoronoi")
    vor.voronoi_dimensions = "3D"
    vor.feature = "F1"
    L.new(kvec, vor.inputs["Vector"])
    vor.inputs["Scale"].default_value = 1.0
    vor.inputs["Randomness"].default_value = 1.0
    sep = N.new("ShaderNodeSeparateColor")
    L.new(vor.outputs["Color"], sep.inputs[0])
    gate = math("GREATER_THAN", sep.outputs["Red"], 0.75)
    kshape = maprange(vor.outputs["Distance"], 0.02, 0.075, 1.0, 0.0)
    knot = math("MULTIPLY", gate, kshape)
    knot_core = math("MULTIPLY", knot, knot)

    # ---- colour ----
    light = (0.43, 0.25, 0.105, 1.0)
    dark = (0.22, 0.105, 0.04, 1.0)
    knot_col = (0.07, 0.03, 0.012, 1.0)
    gap_col = (0.008, 0.005, 0.003, 1.0)

    g_amt = math("MULTIPLY", grain, 0.65)
    col = mixc(g_amt, light, dark)
    col = mixc(math("MULTIPLY", fine, 0.18), col, dark)
    tint = math("MULTIPLY_ADD", r1, 0.3, 0.85)
    tn = N.new("ShaderNodeCombineColor")
    L.new(tint, tn.inputs[0])
    L.new(tint, tn.inputs[1])
    L.new(tint, tn.inputs[2])
    col = mixc(1.0, col, tn.outputs[0], "MULTIPLY")
    col = mixc(math("MULTIPLY", knot, 0.9), col, knot_col)
    col = mixc(knot_core, col, knot_col)
    col = mixc(gap, col, gap_col)

    # ---- roughness ----
    rough = math("ADD", 0.36, math("MULTIPLY", grain, 0.1))
    rough = math("ADD", rough, math("MULTIPLY", fine, 0.06))
    rough = mixf(knot, rough, 0.5)
    rough = mixf(gap, rough, 0.9)

    # ---- height ----
    h = math("SUBTRACT", 1.0, math("MULTIPLY", grain, 0.3))
    h = math("SUBTRACT", h, math("MULTIPLY", fine, 0.15))
    h = math("SUBTRACT", h, math("MULTIPLY", knot, 0.2))
    h = math("SUBTRACT", h, gap)

    bump = N.new("ShaderNodeBump")
    bump.inputs["Strength"].default_value = 0.6
    bump.inputs["Distance"].default_value = 0.003
    L.new(h, bump.inputs["Height"])

    bsdf = N.new("ShaderNodeBsdfPrincipled")
    L.new(col, bsdf.inputs["Base Color"])
    L.new(rough, bsdf.inputs["Roughness"])
    bsdf.inputs["Metallic"].default_value = 0.0
    L.new(bump.outputs["Normal"], bsdf.inputs["Normal"])

    out = N.new("ShaderNodeOutputMaterial")
    L.new(bsdf.outputs["BSDF"], out.inputs["Surface"])
    return mat
