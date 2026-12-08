# Soldador 3D (asistente IA)

El soldador que abre el chat es un modelo de Tripo (`soldador.glb`) al que se le hizo
**topología corregida, esqueleto y animaciones** en Blender 5.3 con estos scripts.
El resultado que usa la web es `server/media/soldador.glb` (~1.4 MB, 20 huesos y 3 clips).

## 1. Rig (`1-rig.py`)

- Importa el GLB original, limpia la malla y crea el armature:
  `hips`, `spine`, `chest`, `neck`, `head`, brazos (`shoulder` / `upper_arm` / `forearm` /
  `hand`) y piernas (`thigh` / `shin` / `foot`), todos en la pose A del modelo.
- Pesa con *Automatic Weights* y luego corrige las islas sueltas del modelo de Tripo
  (cordones del delantal, hebillas): cualquier isla pequeña pegada al centro del cuerpo
  que hubiera quedado asignada a un brazo se reasigna rígida al hueso más cercano del
  torso, y los vértices sin peso se cuelgan de su hueso más próximo.

## 2. Animaciones (`2-animaciones.py`)

Crea tres acciones con curvas de rotación por hueso (24 fps):

| Acción    | Uso | Duración |
|-----------|-----|----------|
| `Idle`    | respiración y balanceo suave, en bucle | 4 s |
| `Saludo`  | abre los brazos hacia los lados y mira arriba (una vez) | 1,17 s |
| `Abierto` | brazos abiertos con movimiento sutil, en bucle | 3 s |

## 3. Exportar (`3-exportar-glb.py`)

- Limpia vértices sueltos, decima a ~20 800 triángulos y baja las texturas
  (base color 1024, normal 512, rugosidad/metal 512).
- Exporta a `server/media/soldador.glb` con las tres animaciones por separado.

```bash
"C:\Program Files\Blender Foundation\Blender 5.3\blender.exe" --background --python tools/blender/1-rig.py
"C:\Program Files\Blender Foundation\Blender 5.3\blender.exe" --background --python tools/blender/2-animaciones.py
"C:\Program Files\Blender Foundation\Blender 5.3\blender.exe" --background --python tools/blender/3-exportar-glb.py
```

Los `.blend` intermedios se guardan en `.work/` (ignorado por git). El archivo editable ya
rigueado está en el escritorio: `glb crm luxe grip/soldador-animado.blend`.

## En la web

`index.html` carga `three.js` (vendorizado en `server/media/three.module.min.js` y
`three.core.min.js`) sólo después del login, con `GLTFLoader.js` y
`BufferGeometryUtils.js`. El visor está en el bloque `<script type="module">` del final:
muestra el `Idle` en bucle, con el clic reproduce `Saludo` y al terminar deja `Abierto`
mientras el chat sigue abierto; al cerrar el chat vuelve a `Idle`. Si el navegador no
tiene WebGL, ahorra datos o falla la descarga, el lanzador cae al botón circular de antes.
