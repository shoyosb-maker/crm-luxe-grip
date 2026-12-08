import bpy, math, mathutils, os, bmesh

SRC = os.environ.get("SOLDADOR_GLB", r"c:\Users\User1\Desktop\glb crm luxe grip\soldador.glb")
OUT = os.environ.get("SOLDADOR_WORK", os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", ".work")))

bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.import_scene.gltf(filepath=SRC)
body = [o for o in bpy.context.scene.objects if o.type == 'MESH'][0]
body.name = "Soldador"

arm_data = bpy.data.armatures.new("RigSoldador")
arm = bpy.data.objects.new("RigSoldador", arm_data)
bpy.context.scene.collection.objects.link(arm)
bpy.context.view_layer.objects.active = arm
bpy.ops.object.mode_set(mode='EDIT')

BONES = [
    ("root",       (0, 0, 0.0),      (0, 0, 0.08),     None,      False),
    ("hips",       (0, 0, 0.40),     (0, 0, 0.50),     "root",    False),
    ("spine",      (0, 0, 0.50),     (0, 0, 0.62),     "hips",    True),
    ("chest",      (0, 0, 0.62),     (0, 0, 0.78),     "spine",   True),
    ("neck",       (0, 0, 0.78),     (0, 0, 0.845),    "chest",   True),
    ("head",       (0, 0, 0.845),    (0, 0, 1.0),      "neck",    True),
    ("shoulder.R", (0.045, 0, 0.755), (0.16, 0, 0.75),  "chest",   False),
    ("upper_arm.R",(0.16, 0, 0.75),   (0.255, -0.01, 0.625), "shoulder.R", True),
    ("forearm.R",  (0.255, -0.01, 0.625), (0.315, -0.045, 0.535), "upper_arm.R", True),
    ("hand.R",     (0.315, -0.045, 0.535), (0.345, -0.075, 0.485), "forearm.R", True),
    ("shoulder.L", (-0.045, 0, 0.755), (-0.16, 0, 0.75), "chest",  False),
    ("upper_arm.L",(-0.16, 0, 0.75),  (-0.255, -0.01, 0.625), "shoulder.L", True),
    ("forearm.L",  (-0.255, -0.01, 0.625), (-0.315, -0.045, 0.535), "upper_arm.L", True),
    ("hand.L",     (-0.315, -0.045, 0.535), (-0.345, -0.075, 0.485), "forearm.L", True),
    ("thigh.R",    (0.085, 0.01, 0.40),  (0.095, 0.005, 0.21), "hips", False),
    ("shin.R",     (0.095, 0.005, 0.21), (0.10, 0.02, 0.055), "thigh.R", True),
    ("foot.R",     (0.10, 0.02, 0.055),  (0.11, -0.09, 0.02), "shin.R", True),
    ("thigh.L",    (-0.085, 0.01, 0.40), (-0.095, 0.005, 0.21), "hips", False),
    ("shin.L",     (-0.095, 0.005, 0.21), (-0.10, 0.02, 0.055), "thigh.L", True),
    ("foot.L",     (-0.10, 0.02, 0.055),  (-0.11, -0.09, 0.02), "shin.L", True),
]

made = {}
for name, head, tail, parent, connect in BONES:
    b = arm_data.edit_bones.new(name)
    b.head = head
    b.tail = tail
    b.use_deform = name != "root"
    made[name] = b
for name, head, tail, parent, connect in BONES:
    if parent:
        made[name].parent = made[parent]
        made[name].use_connect = connect
bpy.ops.object.mode_set(mode='OBJECT')

bpy.ops.object.select_all(action='DESELECT')
body.select_set(True)
arm.select_set(True)
bpy.context.view_layer.objects.active = arm
bpy.ops.object.parent_set(type='ARMATURE_AUTO')

# ------------------------------------------------ corrección de islas sueltas
me = body.data
segs = {}
for b in arm.data.bones:
    if b.use_deform:
        segs[b.name] = (b.head_local.copy(), b.tail_local.copy())
ARM = ("shoulder.", "upper_arm.", "forearm.", "hand.")


def seg_dist(p, a, b):
    ab = b - a
    denom = ab.length_squared or 1e-9
    t = max(0.0, min(1.0, (p - a).dot(ab) / denom))
    return (p - (a + ab * t)).length


def nearest(p, names):
    best, bd = None, 1e9
    for n in names:
        a, b = segs[n]
        d = seg_dist(p, a, b)
        if d < bd:
            best, bd = n, d
    return best


groups_by_index = {g.index: g.name for g in body.vertex_groups}


def rigid(vertices, bone_name):
    if bone_name not in body.vertex_groups:
        body.vertex_groups.new(name=bone_name)
    vg = body.vertex_groups[bone_name]
    others = [g for g in body.vertex_groups if g.name != bone_name]
    for g in others:
        g.remove(vertices)
    vg.add(vertices, 1.0, 'REPLACE')


bm = bmesh.new(); bm.from_mesh(me); bm.verts.ensure_lookup_table()
seen = set(); islands = []
for v in bm.verts:
    if v.index in seen:
        continue
    stack = [v]; seen.add(v.index); comp = []
    while stack:
        cur = stack.pop(); comp.append(cur.index)
        for e in cur.link_edges:
            ov = e.other_vert(cur)
            if ov.index not in seen:
                seen.add(ov.index); stack.append(ov)
    islands.append(comp)
bm.free()

body_bones = [n for n in segs if not n.startswith(ARM)]
todos = [n for n in segs]

fixed_islas = 0
for comp in islands:
    pts = [me.vertices[i].co for i in comp]
    cx = sum(p.x for p in pts) / len(pts)
    cy = sum(p.y for p in pts) / len(pts)
    cz = sum(p.z for p in pts) / len(pts)
    tally = {}
    for i in comp:
        for g in me.vertices[i].groups:
            if g.weight > 0.05:
                nm = groups_by_index[g.group]
                tally[nm] = tally.get(nm, 0.0) + g.weight
    if not tally:
        continue
    dom = max(tally.items(), key=lambda kv: kv[1])[0]
    centro = mathutils.Vector((cx, cy, cz))
    if dom.startswith(ARM) and abs(cx) < 0.16:
        rigid(comp, nearest(centro, body_bones))
        fixed_islas += 1

# vértices sin ningún peso -> hueso más cercano
huerfanos = [v.index for v in me.vertices if not v.groups]
if huerfanos:
    for i in huerfanos:
        rigid([i], nearest(me.vertices[i].co, todos))

print("islas reasignadas:", fixed_islas, "| vertices huerfanos corregidos:", len(huerfanos))

# resumen final
counts = {}
for v in me.vertices:
    for g in v.groups:
        if g.weight > 0.01:
            nm = groups_by_index[g.group]
            counts[nm] = counts.get(nm, 0) + 1
print("sin peso:", sum(1 for v in me.vertices if not v.groups))
for n in sorted(counts):
    print("  %-14s %5d" % (n, counts[n]))

bpy.ops.wm.save_as_mainfile(filepath=os.path.join(OUT, "soldador_rig.blend"))
print("GUARDADO")
