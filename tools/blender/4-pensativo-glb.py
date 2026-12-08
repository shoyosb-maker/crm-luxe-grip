"""Optimiza el GLB "soldador pensativo" (pose estática) para la web.

Uso:
  set SOLDADOR_PENSATIVO=C:\\...\\soldador pensativo.glb
  blender --background --python tools/blender/4-pensativo-glb.py

Deja server/media/soldador-pensativo.glb (~1-2 MB) y dos renders de control
en .work/pensativo-frente.jpg y .work/pensativo-espalda.jpg para comprobar
hacia dónde mira el modelo.
"""
import bpy, os, math

SRC = os.environ.get(
    "SOLDADOR_PENSATIVO",
    r"C:\Users\User1\Desktop\glb crm luxe grip\soldador pensativo.glb",
)
WORK = os.environ.get(
    "SOLDADOR_WORK",
    os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", ".work")),
)
MEDIA = os.environ.get(
    "SOLDADOR_MEDIA",
    os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "server", "media")),
)
OBJETIVO_TRIS = 20000
os.makedirs(WORK, exist_ok=True)

bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.import_scene.gltf(filepath=SRC)

malla = next(o for o in bpy.context.scene.objects if o.type == 'MESH')
tris = len(malla.data.polygons)
print("ORIGEN tris", tris, "verts", len(malla.data.vertices))

bpy.context.view_layer.objects.active = malla
bpy.ops.object.select_all(action='DESELECT')
malla.select_set(True)

if tris > OBJETIVO_TRIS:
    dec = malla.modifiers.new("Decimate", 'DECIMATE')
    dec.decimate_type = 'COLLAPSE'
    dec.ratio = OBJETIVO_TRIS / float(tris)
    dec.use_collapse_triangulate = True
    bpy.ops.object.modifier_apply(modifier="Decimate")

print("FINAL  tris", len(malla.data.polygons), "verts", len(malla.data.vertices))

for img in bpy.data.images:
    name = img.name.lower()
    # En pantalla mide ~190 px de alto: 1024 de color y 512 de normal bastan.
    if "normal" in name:
        target = 512
    elif "basecolor" in name:
        target = 1024
    else:
        target = 512
    if img.size[0] > target:
        img.scale(target, target)

salida = os.path.join(MEDIA, "soldador-pensativo.glb")
bpy.ops.export_scene.gltf(
    filepath=salida,
    export_format='GLB',
    export_apply=True,
    export_animations=False,
    export_yup=True,
    export_image_format='AUTO',
    export_cameras=False,
    export_lights=False,
)
print("EXPORTADO", salida, os.path.getsize(salida))

# --- renders de control (frente / espalda) para saber hacia dónde mira ---
escena = bpy.context.scene
escena.render.engine = 'BLENDER_WORKBENCH'
escena.display.shading.light = 'STUDIO'
escena.display.shading.color_type = 'TEXTURE'
escena.render.resolution_x = 420
escena.render.resolution_y = 540
escena.render.image_settings.file_format = 'JPEG'
escena.render.film_transparent = False

cam_data = bpy.data.cameras.new("CamControl")
cam_data.lens = 50
cam = bpy.data.objects.new("CamControl", cam_data)
escena.collection.objects.link(cam)
escena.camera = cam

vistas = [
    ("frente", (0.0, -2.3, 0.55), (math.radians(90), 0.0, 0.0)),
    ("espalda", (0.0, 2.3, 0.55), (math.radians(90), 0.0, math.radians(180))),
    ("lado", (2.3, 0.0, 0.55), (math.radians(90), 0.0, math.radians(90))),
]
for nombre, ubicacion, rotacion in vistas:
    cam.location = ubicacion
    cam.rotation_euler = rotacion
    escena.render.filepath = os.path.join(WORK, "pensativo-" + nombre + ".jpg")
    bpy.ops.render.render(write_still=True)
    print("RENDER", escena.render.filepath)
