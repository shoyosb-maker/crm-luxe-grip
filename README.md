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

3. Edita `.clasp.json` y reemplaza `TU_SCRIPT_ID` por el ID del proyecto de Apps Script (Apps Script → Configuración del proyecto → ID de la secuencia de comandos).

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

- `Code.gs`: entrada del web app (`doGet`, `doPost`, `firstRun`).
- `Config.gs`: configuración, estados, materiales y esquema de hojas.
- `Store.gs`: capa de datos (Sheets).
- `CustomOrders.gs`: pedidos personalizados, materiales y cotización.
- `Api.gs`: API que consume el frontend.
- `Chat.gs`: webhook de Meta y mensajería.
- `Seed.gs`: datos de demostración.
- `Admin.gs`: funciones de administración de la hoja y los datos.
- `Index.html` y `Js*.html`: interfaz.
- `manual-usuario/`: manual de usuario.
- `instalacion-webhook/`: endpoint mínimo opcional (proyecto de Apps Script aparte).

## GitHub y secretos

- `.clasp.json` está en `.gitignore`: contiene el Script ID de tu proyecto y no debe compartirse.
- `.clasprc.json` (credenciales de clasp) vive en tu carpeta de usuario y nunca debe subirse.
- Los tokens de Meta, USPS y demás se configuran desde **Ajustes** del CRM y se guardan en la hoja/propiedades del script, no en el código.
- La hoja de datos y los archivos de Drive no forman parte del repositorio.

## Actualizar una instalación

```powershell
clasp push --force
```

Después, en Apps Script: **Implementar → Gestionar implementaciones → Editar → Nueva versión** para que la URL pública use los cambios.
