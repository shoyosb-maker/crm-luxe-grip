# Soldador 3D (asistente IA)

El soldador que abre el chat es un modelo de Tripo (`soldador.glb`) al que se le hizo
**topología corregida, esqueleto y animaciones** en Blender 5.3 con estos scripts.
El resultado que usa la web es `server/media/soldador.glb` (~1.4 MB, 20 huesos y 3 clips).

## 1. Rig (`1-rig.py`)

- Importa el GLB original, limpia la malla y crea el armature:
  `hips`, `spine`, `chest`, `neck`, `head`, clavículas y brazos
  (`shoulder` / `upper_arm` / `forearm` / `hand`) y piernas (`thigh` / `shin` / `foot`),
  con las articulaciones colocadas sobre el eje real del brazo medido en la malla.
- **Roll alineado** en cada hueso (`align_roll`) para que el codo flexione en un solo eje:
  brazos con el eje Z hacia atrás, piernas y columna hacia adelante.
- Pesa con *Automatic Weights*, corrige las islas sueltas del modelo de Tripo (cordones
  del delantal, hebillas) y **suaviza los pesos de hombro, brazo, antebrazo y mano**
  (3 pasadas al 60% con los vértices vecinos), que es lo que quita el pinzamiento del
  codo y del hombro al subir el brazo.

## 2. Animaciones (`2-animaciones.py`)

Las poses se escriben **apuntando huesos a direcciones del mundo** (`apuntar()`), no con
ángulos Euler a ojo: se indica hacia dónde va el brazo, el antebrazo y la mano, y el script
calcula la rotación local respetando la cadena ya posada. Los ángulos están tomados de los
rangos funcionales del hombro y del codo (abducción 40-50°, flexión 15-25°, flexión de codo
20-45°, supinación moderada del antebrazo, giro de tronco 10° y de cabeza 13°).

| Acción    | Uso | Duración |
|-----------|-----|----------|
| `Idle`    | brazos junto al cuerpo con respiración y balanceo suave, en bucle | 4 s |
| `Saludo`  | anticipo, barrido del brazo y **postura de presentar el chat** (brazo abierto hacia el panel, palma arriba, tronco y cabeza girados) | 1,2 s |
| `Abierto` | mantiene esa postura con micro-movimiento mientras el chat está abierto | 3 s |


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

La URL del modelo lleva `?v=` para invalidar la caché del navegador cuando se reexporta el
GLB (subir el número al cambiar el modelo).
