import bpy, math, mathutils, os

OUT = os.environ.get("SOLDADOR_WORK", os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", ".work")))
bpy.ops.wm.open_mainfile(filepath=os.path.join(OUT, "soldador_rig.blend"))
arm = bpy.data.objects["RigSoldador"]
body = bpy.data.objects["Soldador"]
bpy.context.view_layer.objects.active = arm

for pb in arm.pose.bones:
    pb.rotation_mode = 'QUATERNION'


def local_quat(pb, rots):
    """Convierte rotaciones en espacio del armature (lista (eje, grados)) a la base local del hueso."""
    R = mathutils.Matrix.Identity(3)
    for axis, deg in rots:
        R = mathutils.Matrix.Rotation(math.radians(deg), 3, mathutils.Vector(axis).normalized()) @ R
    M3 = pb.bone.matrix_local.to_3x3()
    return (M3.inverted() @ R @ M3).to_quaternion()


def reset_pose():
    for pb in arm.pose.bones:
        pb.rotation_quaternion = mathutils.Quaternion((1, 0, 0, 0))
        pb.location = mathutils.Vector((0, 0, 0))
        pb.scale = mathutils.Vector((1, 1, 1))


Y = (0, 1, 0)
X = (1, 0, 0)


def pose_rest():
    return {}


def pose_open(scale=1.0):
    """Brazos abiertos hacia los lados y un poco al frente, pecho y cabeza hacia arriba."""
    return {
        "upper_arm.R": [(Y, -58 * scale), (X, -12 * scale)],
        "upper_arm.L": [(Y, 58 * scale), (X, -12 * scale)],
        "forearm.R": [(Y, -14 * scale)],
        "forearm.L": [(Y, 14 * scale)],
        "hand.R": [(Y, -6 * scale)],
        "hand.L": [(Y, 6 * scale)],
        "chest": [(X, -5 * scale)],
        "head": [(X, -8 * scale)],
        "hips": [(X, -2 * scale)],
    }


def key_pose(frame, pose):
    for name, rots in pose.items():
        pb = arm.pose.bones[name]
        pb.rotation_quaternion = local_quat(pb, rots)
        pb.keyframe_insert("rotation_quaternion", frame=frame)
    # los huesos que no aparecen en la pose se dejan en reposo
    for pb in arm.pose.bones:
        if pb.name not in pose:
            pb.rotation_quaternion = mathutils.Quaternion((1, 0, 0, 0))
            pb.keyframe_insert("rotation_quaternion", frame=frame)


def new_action(name):
    if name in bpy.data.actions:
        bpy.data.actions.remove(bpy.data.actions[name])
    act = bpy.data.actions.new(name)
    act.use_fake_user = True
    if not arm.animation_data:
        arm.animation_data_create()
    arm.animation_data.action = act
    reset_pose()
    return act


# ---------------------------------------------------------------- IDLE (bucle 4 s)
act = new_action("Idle")
FPS = 24
LEN = 96
key_pose(1, {})
key_pose(24, {
    "chest": [(X, -1.4)], "hips": [(X, 0.6)], "head": [(X, 1.2)],
    "upper_arm.R": [(Y, -1.8)], "upper_arm.L": [(Y, 1.8)],
    "forearm.R": [(Y, -1.2)], "forearm.L": [(Y, 1.2)],
})
key_pose(48, {
    "chest": [(X, 0.5)], "hips": [(X, -0.4)], "head": [(X, -0.8)],
    "upper_arm.R": [(Y, 0.8)], "upper_arm.L": [(Y, -0.8)],
})
key_pose(72, {
    "chest": [(X, -1.0)], "hips": [(X, 0.5)], "head": [(X, 0.6)],
    "upper_arm.R": [(Y, -1.2)], "upper_arm.L": [(Y, 1.2)],
})
key_pose(LEN, {})
act.frame_start, act.frame_end = 1, LEN

# ---------------------------------------------------------------- SALUDO (una vez)
act = new_action("Saludo")
key_pose(1, {})
key_pose(8, {
    "upper_arm.R": [(Y, -68), (X, -16)], "upper_arm.L": [(Y, 68), (X, -16)],
    "forearm.R": [(Y, -18)], "forearm.L": [(Y, 18)],
    "hand.R": [(Y, -10)], "hand.L": [(Y, 10)],
    "chest": [(X, -8)], "head": [(X, -12)], "hips": [(X, -3)],
})
key_pose(18, {
    "upper_arm.R": [(Y, -55), (X, -12)], "upper_arm.L": [(Y, 55), (X, -12)],
    "forearm.R": [(Y, -12)], "forearm.L": [(Y, 12)],
    "hand.R": [(Y, -5)], "hand.L": [(Y, 5)],
    "chest": [(X, -5)], "head": [(X, -8)], "hips": [(X, -2)],
})
key_pose(28, {
    "upper_arm.R": [(Y, -57), (X, -12)], "upper_arm.L": [(Y, 57), (X, -12)],
    "forearm.R": [(Y, -13)], "forearm.L": [(Y, 13)],
    "hand.R": [(Y, -6)], "hand.L": [(Y, 6)],
    "chest": [(X, -5)], "head": [(X, -9)], "hips": [(X, -2)],
})
act.frame_start, act.frame_end = 1, 28

# ---------------------------------------------------------------- ABIERTO (bucle con brazos abiertos)
act = new_action("Abierto")
base = pose_open()
key_pose(1, base)
key_pose(24, {
    **pose_open(0.94),
    "chest": [(X, -5.6)], "head": [(X, -9.5)],
    "upper_arm.R": [(Y, -55), (X, -13)], "upper_arm.L": [(Y, 55), (X, -13)],
    "forearm.R": [(Y, -16)], "forearm.L": [(Y, 16)],
})
key_pose(48, {
    **pose_open(1.03),
    "chest": [(X, -4.2)], "head": [(X, -7)],
    "upper_arm.R": [(Y, -60), (X, -11)], "upper_arm.L": [(Y, 60), (X, -11)],
    "forearm.R": [(Y, -11)], "forearm.L": [(Y, 11)],
})
key_pose(72, base)
act.frame_start, act.frame_end = 1, 72

# deja Idle como acción activa
arm.animation_data.action = bpy.data.actions["Idle"]
bpy.context.scene.frame_start = 1
bpy.context.scene.frame_end = 96
bpy.context.scene.render.fps = FPS

for a in bpy.data.actions:
    print("ACCION", a.name, tuple(a.frame_range))

bpy.ops.wm.save_as_mainfile(filepath=os.path.join(OUT, "soldador_anim.blend"))
print("GUARDADO_ANIM")
