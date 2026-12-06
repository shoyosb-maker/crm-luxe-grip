# Luxe Grip CRM

CRM comercial y de inventario sobre pedido. Incluye pipeline, cuentas 360°, cotizaciones, inventario de pedidos personalizados (boceto + material), conversaciones, automatizaciones, analítica y envíos.

## CRM en producción (servidor Hetzner)

La interfaz principal es [`index.html`](index.html) y se publica en:

**https://crmluxegrip.online** — servidor Hetzner (Ubuntu 26.04, Helsinki `hel1`).

- `www.crmluxegrip.online` sirve el mismo contenido.
- `http://` y el acceso por IP redirigen a `https://crmluxegrip.online`.
- Certificado Let's Encrypt válido para ambos nombres, con renovación automática.

La copia en GitHub Pages sigue disponible en https://shoyosb-maker.github.io/crm-luxe-grip/

En esta fase:

- No usa Apps Script ni login.
- Los pedidos, cotizaciones, ajustes y envíos se guardan en `localStorage` del navegador.
- Es un modo local: los datos no se comparten entre usuarios, ni entre navegadores, ni se sincronizan con Google Sheets.
- El backend de Apps Script sigue en `src/` para la siguiente fase, pero `index.html` no lo llama.

### Arquitectura actual

- **Servidor Hetzner + nginx**: sirve `index.html` y el manual en `/manual/` sobre HTTPS con HTTP/2.
- **Navegador**: guarda el estado del CRM en `localStorage` (clave `lgcrm.payload.v1`).
- **GitHub**: fuente de verdad del código. El servidor se sincroniza solo cada 2 minutos.
- **Apps Script + Google Sheets**: quedan en pausa para la fase de sincronización multiusuario.

### DNS

El dominio está en Hostinger con los nameservers por defecto de Hostinger
(`nebula.dns-parking.com`, `aurora.dns-parking.com`).

| Tipo | Nombre | Valor |
| --- | --- | --- |
| A | `@` | `5.222.54.191` |
| CNAME | `www` | `crmluxegrip.online` |

### Despliegue en el servidor

El servidor clona el repositorio en `/opt/luxe-grip/repo` y un timer de systemd
(`luxe-grip-deploy.timer`) hace cada 2 minutos:

1. `git fetch` + `git reset --hard origin/main`
2. Copia `index.html` a `/var/www/luxe-grip/index.html`
3. Copia `docs/manual-usuario/` a `/var/www/luxe-grip/manual/`

No hay secretos en el servidor: el repositorio es público y solo se lee.

Comandos útiles (SSH como `root@5.222.54.191`):

| Comando | Qué hace |
| --- | --- |
| `luxe-grip-deploy` | Fuerza la sincronización inmediata. |
| `systemctl status luxe-grip-deploy.timer` | Estado del despliegue automático. |
| `journalctl -u luxe-grip-deploy.service -n 20` | Historial de despliegues. |
| `nginx -t && systemctl reload nginx` | Valida y recarga la configuración web. |
| `certbot certificates` | Muestra el certificado y su fecha de expiración. |

### HTTPS

El certificado se emitió con:

```bash
luxe-grip-enable-https crmluxegrip.online www.crmluxegrip.online
```

Ese comando valida el DNS, ajusta el `server_name`, emite el certificado,
redirige HTTP a HTTPS y activa la renovación automática (`certbot.timer`).

Renovación: `certbot.timer` corre dos veces al día; el certificado dura 90 días.
Para probar sin gastar cuota: `certbot renew --dry-run --no-random-sleep-on-renew`.

## Arquitectura de la fase Apps Script (en pausa)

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

## Abrir el CRM estático

No requiere instalar nada: abre [`index.html`](index.html) o visita la URL de GitHub Pages. Los cambios se guardan en el navegador.

## Instalación de la fase Apps Script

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

La URL `/exec` es la API de la fase Apps Script; el CRM visible para el usuario es `index.html` en GitHub Pages.

## Datos y respaldos (fase Apps Script)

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

En el modo local de `index.html`, los datos se manejan desde **Ajustes → Datos**: **Recargar demo** restaura la copia inicial y **Vaciar** borra pedidos, cotizaciones y envíos guardados en el navegador.

## Estructura del proyecto

```text
.
├── index.html            # CRM estático que se publica en GitHub Pages
├── src/                  # backend Apps Script (fase siguiente)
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

`index.html` es la versión desplegable del CRM estático: incluye estilos, lógica y datos demo, y no necesita build. `docs/preview.html` es la copia local de trabajo; el archivo de la raíz es el que sirve GitHub Pages.

Documentación:

- [Instalación](docs/INSTALAR.txt)
- [Manual de usuario](docs/manual-usuario/MANUAL-USUARIO.html)
- [Webhook opcional](extras/webhook/)

## GitHub y secretos

- `index.html` no usa secretos: el modo local guarda los datos en el navegador.
- `.clasp.json` está en `.gitignore`: contiene el Script ID de tu proyecto y no debe compartirse.
- `.clasprc.json` (credenciales de clasp) vive en tu carpeta de usuario y nunca debe subirse.
- Los tokens de Meta, USPS y demás se configuran desde **Ajustes** del CRM y se guardan en la hoja/propiedades del script, no en el código.
- La hoja de datos y los archivos de Drive no forman parte del repositorio.

## Despliegue automático desde GitHub

El workflow [`.github/workflows/deploy-appsscript.yml`](.github/workflows/deploy-appsscript.yml) corresponde a la fase Apps Script: sube el backend a Apps Script y actualiza la implementación web en cada push a `main` que toque `src/`. Los cambios de `index.html` no lo disparan; GitHub Pages publica el CRM estático por separado.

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
