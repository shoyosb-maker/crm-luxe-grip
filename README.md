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
- **Los pedidos, cotizaciones, envíos y ajustes se guardan en el servidor** (SQLite), compartidos entre navegadores y usuarios.
- Las pantallas de pipeline, cuentas, bandeja, conversaciones y analítica siguen mostrando datos de demostración.
- El backend de Apps Script sigue en `src/` como referencia histórica, pero ya no se usa.

### Arquitectura actual

- **nginx**: sirve `index.html` y el manual en `/manual/` sobre HTTPS con HTTP/2, y publica la API en `/api/`.
- **Node.js 22 + SQLite** (`server/`): API JSON en `127.0.0.1:8787`, servicio `luxe-grip-api`. La base vive en `/var/lib/luxe-grip/crm.db`.
- **Navegador**: `index.html` llama a `/api/rpc/<método>`. Si el servidor no responde, cae al modo local con `localStorage` para no bloquear la interfaz.
- **GitHub**: fuente de verdad del código. El servidor se sincroniza solo cada 2 minutos.

### API

Todas las llamadas son `POST /api/rpc/<método>` con JSON en el cuerpo y responden `{ "result": ... }` o `{ "error": "..." }`.

| Método | Qué hace |
| --- | --- |
| `bootstrap` | Marca, ajustes, cuota y conteos iniciales. |
| `accountsList` | Cuentas disponibles para pedidos y envíos. |
| `inventoryData` | Pedidos, resumen, materiales y torre de envíos. |
| `createCustomOrder`, `updateCustomOrder`, `deleteCustomOrder` | Alta, edición y borrado de pedidos. |
| `customOrderDetail`, `customOrderOptions` | Ficha del pedido y buscador para cotizar. |
| `quotesData`, `quoteDetail`, `createQuote` | Cotizaciones. |
| `addQuoteItem`, `saveQuote`, `sendQuote` | Partidas, descuento, envío y firma. |
| `createShipment`, `shipmentData` | Orden de envío con guía; el pedido pasa a Enviado. |
| `settingsData`, `saveSettings` | Ajustes del CRM. |
| `clearData` | Borra pedidos, cotizaciones y envíos (conserva cuentas y ajustes). |

`GET /api/health` devuelve estado y conteos, útil para monitoreo.

### Base de datos y respaldos

SQLite en modo WAL, con estas tablas: `accounts`, `custom_orders`, `shipments`,
`shipment_events`, `quotes`, `quote_items`, `settings`.

Respaldo diario a las 03:30 UTC en `/var/backups/luxe-grip/` (comprimido, se
conservan 14 días) mediante `luxe-grip-backup.timer`. Para respaldar ahora:

```bash
ssh root@5.222.54.191 luxe-grip-backup
```

Restaurar un respaldo:

```bash
systemctl stop luxe-grip-api
gunzip -c /var/backups/luxe-grip/crm-AAAAMMDD-HHMM.db.gz > /var/lib/luxe-grip/crm.db
chown luxegrip:luxegrip /var/lib/luxe-grip/crm.db
systemctl start luxe-grip-api
```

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
4. Si cambió `server/`, sincroniza `/opt/luxe-grip/api` y reinicia `luxe-grip-api`

No hay secretos en el servidor: el repositorio es público y solo se lee.

Comandos útiles (SSH como `root@5.222.54.191`):

| Comando | Qué hace |
| --- | --- |
| `luxe-grip-deploy` | Fuerza la sincronización inmediata. |
| `systemctl status luxe-grip-deploy.timer` | Estado del despliegue automático. |
| `journalctl -u luxe-grip-deploy.service -n 20` | Historial de despliegues. |
| `systemctl restart luxe-grip-api` | Reinicia la API (Node). |
| `journalctl -u luxe-grip-api -n 50` | Logs de la API. |
| `luxe-grip-backup` | Respaldo inmediato de la base de datos. |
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

## Arquitectura de la fase Apps Script (histórica)

`src/` conserva el proyecto original de Google Apps Script. Ya no se despliega ni
se usa desde el CRM; queda como referencia de la lógica de negocio que se portó a
`server/`.

- **Apps Script**: servía la aplicación web (`doGet`), exponía la API interna (`App.api`) y procesaba el webhook de Meta (`doPost`).
- **Google Sheets**: guardaba todos los datos en una hoja creada automáticamente la primera vez.
- **Google Drive**: guardaba los bocetos de los pedidos y los respaldos/exportaciones.

## Requisitos para desarrollar

- Node.js 22 o superior (el backend usa `node:sqlite`).
- Opcional: `clasp` si vas a tocar `src/`.

## Desarrollo local

El CRM necesita la API para mostrar datos reales. Sin ella arranca en modo local.

```powershell
node --experimental-sqlite server/server.js
```

Por defecto escucha en `127.0.0.1:8787` y crea la base en `server/data/crm.db`.
Variables: `PORT`, `HOST`, `DB_PATH`.

Pruebas rápidas de la API:

```powershell
curl http://127.0.0.1:8787/api/health
```

## Despliegue

Cualquier push a `main` se publica solo en el servidor en menos de 2 minutos:
`index.html` al webroot y `server/` a la API con reinicio del servicio.

## Estructura del proyecto

```text
.
├── index.html            # CRM (UI + lógica) que se publica en el servidor
├── server/               # API Node + SQLite
│   ├── server.js         # HTTP, ruteo /api/rpc, /api/health
│   ├── api.js            # lógica de negocio (pedidos, cotizaciones, envíos)
│   ├── db.js             # esquema, migraciones y datos iniciales
│   ├── seed/             # cuentas, ajustes y marca iniciales
│   └── ops/              # respaldo de la base de datos
├── src/                  # Apps Script original (histórico, no se despliega)
├── docs/                 # instalación, manual, notas y vista previa
├── assets/               # imágenes y logo
├── blender/              # fuentes de modelos 3D
├── tools/                # scripts de generación
├── extras/webhook/       # endpoint opcional (Apps Script aparte)
└── .github/workflows/    # despliegue automático a Apps Script (histórico)
```

`index.html` es la versión desplegable del CRM: incluye estilos, lógica y datos demo, y no necesita build. `docs/preview.html` es la copia local de trabajo.

Los archivos de `src/` se mantienen planos a propósito: Apps Script usa nombres planos (`Index`, `Code`, `JsInventory`, etc.).

Documentación:

- [Estado del proyecto](docs/ESTADO-PROYECTO.txt) — qué está hecho y qué falta
- [Instalación](docs/INSTALAR.txt)
- [Manual de usuario](docs/manual-usuario/MANUAL-USUARIO.html)
- [Webhook opcional](extras/webhook/)

## GitHub y secretos

- `index.html` no usa secretos: habla con `/api` en el mismo dominio.
- La base de datos vive en el servidor (`/var/lib/luxe-grip/crm.db`) y nunca se sube al repositorio.
- `.clasp.json` está en `.gitignore`: contiene el Script ID de tu proyecto y no debe compartirse.
- `.clasprc.json` (credenciales de clasp) vive en tu carpeta de usuario y nunca debe subirse.
- Los tokens de Meta, USPS y demás se configuran desde **Ajustes** del CRM y se guardan en la base de datos del servidor, no en el código.
- La base de datos y los respaldos no forman parte del repositorio.

## Despliegue (histórico: Apps Script)

El workflow [`.github/workflows/deploy-appsscript.yml`](.github/workflows/deploy-appsscript.yml) pertenece a la etapa anterior: subía `src/` a Google Apps Script. Ya no es necesario para el CRM actual, que se despliega desde el servidor.

Si alguna vez quieres retomarlo, necesita los secretos `CLASPRC_JSON`, `CLASP_SCRIPT_ID` y `CLASP_DEPLOYMENT_ID` en **Settings → Secrets and variables → Actions**; si faltan, el workflow termina con una advertencia y no falla.

## Actualizar una instalación

```powershell
clasp push --force
```

Después, en Apps Script: **Implementar → Gestionar implementaciones → Editar → Nueva versión** para que la URL pública use los cambios.
