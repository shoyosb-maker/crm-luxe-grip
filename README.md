# Luxe Grip CRM

CRM comercial y de inventario sobre pedido, construido como **aplicación web de Google Apps Script** con **Google Sheets** como base de datos.

El CRM incluye pipeline, cuentas 360°, cotizaciones, inventario de pedidos personalizados (boceto + material), conversaciones, automatizaciones, analítica y envíos.

## Arquitectura

- **Apps Script**: sirve la aplicación web (`doGet`), expone la API interna (`App.api`) y procesa el webhook de Meta (`doPost`).
- **Google Sheets**: guarda todos los datos en una hoja creada automáticamente la primera vez. El ID se guarda en las propiedades del script, no en el código.
- **Google Drive**: guarda los bocetos de los pedidos y los respaldos/exportaciones.
- **GitHub**: guarda únicamente el código fuente. Los datos y credenciales no se suben al repositorio.

## Requisitos

- Cuenta de Google.
- Node.js 16 o superior.
- `clasp` instalado:

```powershell
npm install -g @google/clasp
```

## Instalación

1. Clona el repositorio:

```powershell
git clone https://github.com/shoyosb-maker/crm-luxe-grip.git
cd crm-luxe-grip
```

2. Crea la configuración local de clasp a partir del ejemplo:

```powershell
Copy-Item .clasp.example.json .clasp.json
```

3. Edita `.clasp.json` y reemplaza `TU_SCRIPT_ID` por el ID del proyecto de Apps Script (Apps Script → Configuración del proyecto → ID de la secuencia de comandos). El ejemplo ya trae `rootDir: "src"`, así que `clasp push` sube solo la carpeta `src/`.

4. Inicia sesión y sube el proyecto:

```powershell
clasp login
clasp push --force
clasp open-script
```

5. En el editor de Apps Script ejecuta **`firstRun`** y autoriza los permisos (Sheets, Drive y Gmail).

6. Publica la aplicación web:

- **Implementar → Nueva implementación**
- Tipo: **Aplicación web**
- Ejecutar como: **Yo**
- Quién tiene acceso: **Cualquier persona**

La URL `/exec` es la dirección del CRM.

## Datos y respaldos

La primera ejecución crea la hoja **Luxe Grip CRM · Datos**. Desde el editor de Apps Script puedes ejecutar estas funciones:

| Función | Qué hace |
| --- | --- |
| `abrirHojaDatos()` | Muestra la URL de la hoja de datos. |
| `estadoDatos()` | Lista las pestañas y cuántas filas tiene cada una. |
| `respaldarDatos()` | Crea una copia de la hoja en Drive. |
| `exportarDatosJSON()` | Exporta todas las pestañas a un JSON en Drive. |
| `repararHojas()` | Sincroniza las hojas con el esquema actual (agrega columnas nuevas). |
| `verWebhook()` | Muestra la URL y el verify token del webhook del CRM. |
| `definirTokenWebhook(token)` | Define el verify token del webhook. |
| `resetDemo()` | Recarga los datos de demostración. |
| `clearData()` | Vacía las hojas de datos (no borra la hoja). |

El inventario de pedidos arranca **vacío**. Los envíos de demostración sí se precargan.

## Estructura del proyecto

```text
.
├── src/                  # lo que se despliega a Apps Script
│   ├── appsscript.json
│   ├── Code.gs
│   ├── Config.gs
│   ├── Store.gs
│   ├── Auth.gs
│   ├── Seed.gs
│   ├── Mail.gs
│   ├── Logo.gs
│   ├── CustomOrders.gs
│   ├── Admin.gs
│   ├── Api.gs
│   ├── Chat.gs
│   └── *.html            # Index, Styles, Js*, datos y modelos
├── docs/                 # instalación, manual, notas y vista previa
├── assets/               # imágenes y logo
├── blender/              # fuentes de modelos 3D
├── tools/                # scripts de generación
├── extras/webhook/       # endpoint opcional (Apps Script aparte)
└── .github/workflows/    # despliegue automático
```

Los archivos de `src/` se mantienen planos a propósito: Apps Script usa nombres planos (`Index`, `Code`, `JsInventory`, etc.) y `clasp` los sube así. No los muevas a subcarpetas dentro de `src/` sin ajustar los `include()` y el manifiesto.

Documentación:

- [Instalación](docs/INSTALAR.txt)
- [Manual de usuario](docs/manual-usuario/MANUAL-USUARIO.html)
- [Webhook opcional](extras/webhook/)

## GitHub y secretos

- `.clasp.json` está en `.gitignore`: contiene el Script ID de tu proyecto y no debe compartirse.
- `.clasprc.json` (credenciales de clasp) vive en tu carpeta de usuario y nunca debe subirse.
- Los tokens de Meta, USPS y demás se configuran desde **Ajustes** del CRM y se guardan en la hoja/propiedades del script, no en el código.
- La hoja de datos y los archivos de Drive no forman parte del repositorio.

## Despliegue automático desde GitHub

El workflow [`.github/workflows/deploy-appsscript.yml`](.github/workflows/deploy-appsscript.yml) sube el proyecto a Apps Script y actualiza la implementación web en cada push a `main`.

Configura estos secretos en **Settings → Secrets and variables → Actions**:

| Secret | Valor |
| --- | --- |
| `CLASPRC_JSON` | Contenido completo de `~/.clasprc.json` |
| `CLASP_SCRIPT_ID` | `1V4OxE1fAYjOjcxC3bm-7H0Su0RBQw-wnqQDTcdqmlZLRaT7glIgm1hza` |
| `CLASP_DEPLOYMENT_ID` | `AKfycbzCY-fMtjN7brRJOpEwniBcYjxcUwprqQUzEoIGHBQMkNWlbt8hyBw1CLeJ7zFH7YzA` |

Para obtener `CLASPRC_JSON` sin mostrarlo en pantalla:

```powershell
Get-Content "$env:USERPROFILE\.clasprc.json" -Raw | Set-Clipboard
```

Pégalo en el secret. No lo compartas ni lo subas al repositorio.

Para ejecutar el despliegue manualmente: **Actions → Deploy to Google Apps Script → Run workflow**.

El workflow:

1. Instala `clasp`.
2. Escribe las credenciales y `.clasp.json` desde los secretos.
3. Ejecuta `clasp push --force`.
4. Crea una versión nueva.
5. Actualiza la implementación indicada en `CLASP_DEPLOYMENT_ID`, por lo que la URL `/exec` no cambia.

Si faltan `CLASPRC_JSON` o `CLASP_SCRIPT_ID`, el workflow termina con una advertencia y omite el despliegue; no marca el repositorio como fallido. Cuando agregues los secretos, el siguiente push (o una ejecución manual) ya despliega.

> **Seguridad:** `CLASPRC_JSON` da acceso a tu cuenta de Google. Mantén el repositorio privado y rota el token si se filtra. GitHub cifra los secretos, pero cualquier persona con permiso de escritura en el repositorio puede usarlos.

> **Nota:** clasp usa el cliente OAuth público de Google, que será desactivado en 2027. Para producción a largo plazo, configura tu propio cliente OAuth.

## Actualizar una instalación

```powershell
clasp push --force
```

Después, en Apps Script: **Implementar → Gestionar implementaciones → Editar → Nueva versión** para que la URL pública use los cambios.
