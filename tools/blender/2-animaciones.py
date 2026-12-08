import bpy, math, mathutils, os

OUT = os.environ.get("SOLDADOR_WORK", os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", ".work")))
bpy.ops.wm.open_mainfile(filepath=os.path.join(OUT, "soldador_rig2.blend"))
arm = bpy.data.objects["RigSoldador"]
body = bpy.data.objects["Soldador"]
bpy.context.view_layer.objects.active = arm
for pb in arm.pose.bones:
    pb.rotation_mode = 'QUATERNION'

X, Y, Z = (1, 0, 0), (0, 1, 0), (0, 0, 1)


def reset():
    for pb in arm.pose.bones:
        pb.rotation_quaternion = mathutils.Quaternion((1, 0, 0, 0))
        pb.location = mathutils.Vector((0, 0, 0))
        pb.scale = mathutils.Vector((1, 1, 1))
    bpy.context.view_layer.update()


def girar(nombre, rots):
    pb = arm.pose.bones[nombre]
    R = mathutils.Matrix.Identity(3)
    for eje, grados in rots:
        R = mathutils.Matrix.Rotation(math.radians(grados), 3, mathutils.Vector(eje).normalized()) @ R
    M3 = pb.bone.matrix_local.to_3x3()
    pb.rotation_quaternion = (M3.inverted() @ R @ M3).to_quaternion()
    bpy.context.view_layer.update()


def apuntar(nombre, direccion, giro=0.0):
    pb = arm.pose.bones[nombre]
    bpy.context.view_layer.update()
    m = pb.matrix.copy()
    actual = (m.to_3x3() @ mathutils.Vector((0, 1, 0))).normalized()
    objetivo = mathutils.Vector(direccion).normalized()
    q = actual.rotation_difference(objetivo)
    if giro:
        q = mathutils.Quaternion(objetivo, math.radians(giro)) @ q
    cabeza = m.translation.copy()
    pb.matrix = (mathutils.Matrix.Translation(cabeza) @ q.to_matrix().to_4x4() @
                 mathutils.Matrix.Translation(-cabeza) @ m)
    bpy.context.view_layer.update()


REPOSO = {
    "girar": {},
    "brazos": {
        "upper_arm.R": (0.30, -0.05, -0.95),
        "forearm.R": (0.24, -0.30, -0.92),
        "hand.R": (0.22, -0.36, -0.90),
        "upper_arm.L": (-0.30, -0.05, -0.95),
        "forearm.L": (-0.24, -0.30, -0.92),
        "hand.L": (-0.22, -0.36, -0.90),
    },
}

PENSANDO = {
    "girar": {
        "hips": [(Z, -2)],
        "spine": [(Z, -3), (X, 1.5)],
        "chest": [(Z, -6), (X, 3)],
        "head": [(Z, -8), (X, 9), (Y, 11)],
        "shoulder.L": [(Z, -3)],
    },
    "brazos": {
        "upper_arm.L": (-0.60, -0.72, 0.05),
        "forearm.L": (0.72, 0.22, 0.66),
        "hand.L": (0.80, 0.18, 0.56),
        "upper_arm.R": (0.30, -0.10, -0.95),
        "forearm.R": (0.22, -0.45, -0.86),
        "hand.R": (0.20, -0.50, -0.84),
    },
    "giros": {"forearm.L": -30, "hand.L": -45},
}

ANTICIPA = {
    "girar": {"chest": [(Z, -2)], "head": [(Z, -3), (X, 2)]},
    "brazos": {
        "upper_arm.L": (-0.29, -0.02, -0.96),
        "forearm.L": (-0.21, -0.36, -0.91),
        "hand.L": (-0.20, -0.40, -0.89),
        "upper_arm.R": (0.30, -0.05, -0.95),
        "forearm.R": (0.24, -0.30, -0.92),
        "hand.R": (0.22, -0.36, -0.90),
    },
}

SOBREPASA = {
    "girar": {
        "hips": [(Z, -3)],
        "spine": [(Z, -4), (X, 1)],
        "chest": [(Z, -9), (X, 1)],
        "head": [(Z, -11), (X, 3), (Y, 4)],
        "shoulder.L": [(Z, -5)],
    },
    "brazos": {
        "upper_arm.L": (-0.70, -0.66, 0.16),
        "forearm.L": (0.66, 0.16, 0.73),
        "hand.L": (0.76, 0.12, 0.64),
        "upper_arm.R": (0.31, -0.02, -0.95),
        "forearm.R": (0.26, -0.26, -0.93),
        "hand.R": (0.24, -0.32, -0.92),
    },
    "giros": {"forearm.L": -24, "hand.L": -40},
}


def aplicar(pose):
    reset()
    for nombre, rots in pose["girar"].items():
        girar(nombre, rots)
    giros = pose.get("giros", {})
    for nombre in ("shoulder.R", "shoulder.L", "upper_arm.R", "forearm.R", "hand.R",
                   "upper_arm.L", "forearm.L", "hand.L"):
        if nombre in pose["brazos"]:
            apuntar(nombre, pose["brazos"][nombre], giros.get(nombre, 0.0))
    bpy.context.view_layer.update()


def key_pose(frame, pose):
    aplicar(pose)
    for pb in arm.pose.bones:
        pb.keyframe_insert("rotation_quaternion", frame=frame)


def nueva_accion(nombre):
    if nombre in bpy.data.actions:
        bpy.data.actions.remove(bpy.data.actions[nombre])
    act = bpy.data.actions.new(nombre)
    act.use_fake_user = True
    if not arm.animation_data:
        arm.animation_data_create()
    arm.animation_data.action = act
    return act


def mezcla(base, cambios):
    out = {"girar": dict(base["girar"]), "brazos": dict(base["brazos"]), "giros": dict(base.get("giros", {}))}
    for k, v in cambios.get("girar", {}).items():
        out["girar"][k] = v
    for k, v in cambios.get("brazos", {}).items():
        out["brazos"][k] = v
    for k, v in cambios.get("giros", {}).items():
        out["giros"][k] = v
    return out


FPS = 24

act = nueva_accion("Idle")
key_pose(1, REPOSO)
key_pose(24, mezcla(REPOSO, {
    "girar": {"chest": [(X, -1.4)], "head": [(X, 1.2), (Z, 2)]},
    "brazos": {"upper_arm.R": (0.33, -0.06, -0.94), "upper_arm.L": (-0.33, -0.06, -0.94)},
}))
key_pose(48, mezcla(REPOSO, {
    "girar": {"chest": [(X, 0.6)], "head": [(X, -0.8), (Z, -1)]},
    "brazos": {"upper_arm.R": (0.28, -0.05, -0.96), "upper_arm.L": (-0.28, -0.05, -0.96)},
}))
key_pose(72, mezcla(REPOSO, {
    "girar": {"chest": [(X, -1.0)], "head": [(X, 0.6), (Z, 1)]},
    "brazos": {"upper_arm.R": (0.32, -0.05, -0.95), "upper_arm.L": (-0.32, -0.05, -0.95)},
}))
key_pose(96, REPOSO)
act.frame_start, act.frame_end = 1, 96

act = nueva_accion("Saludo")
key_pose(1, REPOSO)
key_pose(5, ANTICIPA)
key_pose(13, SOBREPASA)
key_pose(21, PENSANDO)
key_pose(28, PENSANDO)
act.frame_start, act.frame_end = 1, 28

act = nueva_accion("Pensando")
key_pose(1, PENSANDO)
key_pose(22, mezcla(PENSANDO, {
    "girar": {"chest": [(Z, -6), (X, 4)], "head": [(Z, -9), (X, 9), (Y, 9)]},
    "brazos": {"forearm.L": (0.69, 0.28, 0.66), "hand.L": (0.78, 0.24, 0.58)},
}))
key_pose(46, mezcla(PENSANDO, {
    "girar": {"chest": [(Z, -5), (X, 2)], "head": [(Z, -7), (X, 5), (Y, 6)]},
    "brazos": {"forearm.L": (0.75, 0.17, 0.64), "hand.L": (0.83, 0.13, 0.54)},
}))
key_pose(70, mezcla(PENSANDO, {
    "girar": {"chest": [(Z, -6), (X, 3.4)], "head": [(Z, -8), (X, 8), (Y, 8)]},
    "brazos": {"forearm.L": (0.70, 0.25, 0.67)},
}))
key_pose(96, PENSANDO)
act.frame_start, act.frame_end = 1, 96

arm.animation_data.action = bpy.data.actions["Idle"]
bpy.context.scene.render.fps = FPS
for a in bpy.data.actions:
    print("ACCION", a.name, tuple(a.frame_range))
bpy.ops.wm.save_as_mainfile(filepath=os.path.join(OUT, "soldador_anim3.blend"))
print("GUARDADO_ANIM")
