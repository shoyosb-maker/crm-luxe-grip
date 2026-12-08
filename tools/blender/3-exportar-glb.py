import bpy, os

OUT = os.environ.get("SOLDADOR_WORK", os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", ".work")))
MEDIA = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "server", "media"))
bpy.ops.wm.open_mainfile(filepath=os.path.join(OUT, "soldador_anim.blend"))

body = bpy.data.objects["Soldador"]

# Limpieza: vértices y aristas sueltos (Tripo deja restos que el exportador marca inválidos)
bpy.context.view_layer.objects.active = body
bpy.ops.object.select_all(action='DESELECT')
body.select_set(True)
bpy.ops.object.mode_set(mode='EDIT')
bpy.ops.mesh.select_all(action='SELECT')
bpy.ops.mesh.delete_loose(use_verts=True, use_edges=True, use_faces=False)
bpy.ops.object.mode_set(mode='OBJECT')
print("tras limpieza verts", len(body.data.vertices), "polys", len(body.data.polygons))

if "Decimate" not in [m.name for m in body.modifiers]:
    dec = body.modifiers.new("Decimate", 'DECIMATE')
    dec.decimate_type = 'COLLAPSE'
    dec.ratio = 0.6
    dec.use_collapse_triangulate = True
bpy.ops.object.modifier_move_to_index(modifier="Decimate", index=0)
bpy.ops.object.modifier_apply(modifier="Decimate")
print("tras decimate verts", len(body.data.vertices), "polys", len(body.data.polygons))

for img in bpy.data.images:
    w = img.size[0]
    name = img.name.lower()
    if "basecolor" in name:
        target = 1024
    elif "normal" in name:
        target = 512
    else:
        target = 512
    if w > target:
        img.scale(target, target)
        print("escalada", name, w, "->", target)

filepath = os.path.join(MEDIA, "soldador.glb")
bpy.ops.export_scene.gltf(
    filepath=filepath,
    export_format='GLB',
    export_apply=False,
    export_animations=True,
    export_animation_mode='ACTIONS',
    export_yup=True,
    export_image_format='AUTO',
    export_skins=True,
    export_optimize_animation_size=True,
    export_cameras=False,
    export_lights=False,
)
print("EXPORTADO", filepath, os.path.getsize(filepath))
bpy.ops.wm.save_as_mainfile(filepath=os.path.join(OUT, "soldador_final.blend"))
