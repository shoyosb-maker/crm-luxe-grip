# Luxe Grip CRM

CRM comercial y de pedidos sobre pedido. Incluye pipeline, cuentas 360°, cotizaciones, pedidos personalizados (boceto + material), conversaciones, automatizaciones, analítica y envíos.

## CRM en producción (servidor Hetzner)

La interfaz principal es [`index.html`](index.html) y se publica en:

**https://crmluxegrip.online** — servidor Hetzner (Ubuntu 26.04, Helsinki `hel1`).

- `www.crmluxegrip.online` sirve el mismo contenido.
- `http://` y el acceso por IP redirigen a `https://crmluxegrip.online`.
- Certificado Let's Encrypt válido para ambos nombres, con renovación automática.

La copia en GitHub Pages sigue disponible en https://shoyosb-maker.github.io/crm-luxe-grip/

En esta fase:

- No usa Apps Script. El acceso es por **usuario y contraseña**: un **super usuario** administra el CRM y crea las cuentas de los **colaboradores** con los permisos que decida.
- **Los pedidos, cotizaciones, envíos, ajustes y diseños se guardan en el servidor** (SQLite + disco), compartidos entre navegadores y usuarios.
- Los **archivos de diseño** (PNG, JPG, WEBP, SVG, PDF, AI, EPS) se guardan en disco y se pueden ver o descargar desde la ficha del pedido y desde la pestaña Bocetos.
- **Pipeline, conversaciones, catálogo y cuotas de equipo** ya guardan sus cambios en el servidor y se comparten entre navegadores. Las acciones que ya eran simuladas (bandeja, automatizaciones, integraciones y métricas de analítica) siguen siendo demostración hasta implementar su lógica. Los valores iniciales son de demostración.
- El backend de Apps Script sigue en `src/` como referencia histórica, pero ya no se usa.

### Acceso y usuarios

- Super usuario inicial: `admin` · contraseña inicial: `123`.
- **Usuarios** (solo visible para el super usuario) crea las cuentas de los colaboradores con **usuario y contraseña** (sin correo). Cada cuenta recibe un **rol** y un conjunto de permisos por sección y por acción sensible.
- Roles de partida: **Administrador** (todo salvo Usuarios), **Ventas** (pipeline, cuentas, cotizaciones, conversaciones, correo e IA), **Operaciones** (pedidos, envíos, cotizaciones y cronograma) y **Solo lectura** (consulta, sin crear ni editar).
- Las secciones sin permiso **desaparecen del menú**; si alguien entra por URL a una sección no permitida ve un aviso de acceso restringido. El servidor también rechaza (`403`) los métodos que no le corresponden, incluida la escritura sin el permiso **Crear y editar**. El asistente de IA solo recibe y ejecuta las herramientas de las secciones y acciones habilitadas para esa persona.
- El super usuario conserva acceso total, **no se puede eliminar** y siempre debe quedar al menos uno activo. Desactivar una cuenta cierra su sesión al instante.
- Cada usuario puede **cambiar su propia contraseña** desde el botón `Llave` de la barra lateral. Cuando un administrador la restablece, el CRM pide cambiarla al entrar.
- Las contraseñas se guardan cifradas con **scrypt** y sal aleatoria por usuario.
- La sesión usa una cookie `HttpOnly`, `SameSite=Strict` y `Secure` cuando hay HTTPS.
- **Cambia la contraseña del super usuario en producción**: hazlo desde la propia app (Cambiar mi contraseña) o con `ADMIN_RESET` (ver [Seguridad](#seguridad)).

### Apariencia por usuario

Cada persona puede personalizar su propia plataforma sin afectar a las demás:

- Botón **Paleta** en la barra lateral → panel **Apariencia**.
- **Paletas listas**: Luxe (ámbar), Océano, Bosque, Rubí, Violeta y Grafito.
- **Colores libres**: acento del menú, color de la esfera del riel, color del riel,
  acentos 2 y 3 (tarjetas KPI y etiquetas), fondo y tarjetas.
- **Fondo de pantalla**: se puede elegir **Video en movimiento** (escena animada),
  **Imagen estática** (la misma escena fija, sin reproducir video) o **Color sólido**
  con el tono que se elija. El cambio se ve al instante y se guarda en la cuenta
  (`fondoModo` y `fondoColor`). Con `prefers-reduced-motion` el modo video se muestra
  como imagen fija.
- **Tipografía**: Instrument Sans (por defecto), Inter, DM Sans, Sora, Manrope,
  IBM Plex Sans, Space Grotesk o la del sistema.
- **Radio de las tarjetas**: de 0 a 28 px.
- En **Conversaciones**, el botón de paleta permite personalizar el tono glass
  translúcido del contenedor (dejando ver el fondo) y los mensajes enviados y
  recibidos; los colores se guardan en la cuenta.
- La vista previa se actualiza al instante; **Guardar** lo fija en la cuenta.
- Se guarda en `users.tema` (JSON validado en el servidor: solo colores `#RRGGBB`,
  fuentes de la lista, radio entre 0 y 28, y fondo `video`/`imagen`/`color`) y viaja en `bootstrap.user.tema`, así que
  la persona ve su estilo en cualquier dispositivo al iniciar sesión. El ajuste se
  aplica como variables CSS (`--primary`, `--secondary`, `--tertiary`, `--bg`,
  `--card-bg-1/2`, `--card-radius`, `--font-body/--font-display`, los colores de
  burbujas de conversación y los acentos de las tarjetas). Cualquier usuario,
  incluido *Solo lectura*, puede cambiar la suya:
  los métodos `userTheme` y `saveUserTheme` solo tocan su propia cuenta.

### Arquitectura actual

- **nginx**: sirve `index.html` y el manual en `/manual/` sobre HTTPS con HTTP/2, y publica la API en `/api/`.
- **Rust + SQLite** (`rust-server/`): API JSON en `127.0.0.1:8787`, binario `luxe-grip-api`. La base vive en `/var/lib/luxe-grip/crm.db` e incluye la tabla `users` con roles y permisos. El frontend `index.html` se mantiene igual y lo sirve nginx.
- **Navegador**: `index.html` llama a `/api/rpc/<método>`. Para entrar necesita el servidor (valida la sesión); si la API deja de responder ya dentro de la app, cae al modo local con `localStorage` para no bloquear la interfaz.
- **GitHub**: fuente de verdad del código. El servidor se sincroniza solo cada 2 minutos.

### API

Todas las llamadas son `POST /api/rpc/<método>` con JSON en el cuerpo y responden `{ "result": ... }` o `{ "error": "..." }`.

| Método | Qué hace |
| --- | --- |
| `bootstrap` | Marca, ajustes, cuota y conteos iniciales. |
| `accountsList` | Cuentas disponibles para pedidos y envíos. |
| `inventoryData` | Pedidos, resumen, materiales y torre de envíos. |
| `createCustomOrder`, `updateCustomOrder`, `deleteCustomOrder` | Alta, edición y borrado de pedidos. |
| `updateOrdersState` | Cambia el estado de varios pedidos a la vez (valida estado e ids antes de escribir, en una sola transacción). |
| `customOrderDetail`, `customOrderOptions` | Ficha del pedido y buscador para cotizar. |
| `quotesData`, `quoteDetail`, `createQuote` | Cotizaciones. |
| `addQuoteItem`, `saveQuote`, `sendQuote` | Partidas, descuento, envío y envío de la propuesta por correo al cliente (guarda el correo, marca *enviada* y deja rastro en Auditoría). |
| `quoteDraft` | Devuelve una cotización enviada a borrador para corregirla o reenviarla. |
| `deleteQuote` | Borra una cotización y sus conceptos (no toca los pedidos). |
| `createShipment`, `shipmentData` | Orden de envío con guía; el pedido pasa a Enviado. |
| `settingsData`, `saveSettings` | Ajustes del CRM. |
| `clearData` | Borra pedidos, cotizaciones, envíos y sus archivos (conserva cuentas y ajustes). |
| `uploadOrderFile`, `deleteOrderFile` | Alta y borrado de archivos de diseño de un pedido. |
| `statesData`, `saveState` | Estado compartido de pipeline, chats, catálogo, equipo, etc. |
| `createAttachment`, `deleteAttachment`, `attachmentsFor` | Adjuntos del chat de IA, de las conversaciones y del correo (`scope: email`, hasta 12 MB: imágenes, PDF, Word, Excel, PowerPoint, ZIP o texto); el binario vive en `/var/lib/luxe-grip/files` y se sirve por `/api/files/<id>`. |
| `analyticsData`, `citySales` | Equipo y metas y mapa de ventas calculados con los clientes, pedidos no cancelados, envíos heredados y la ciudad/estado de cada cuenta. |
| `updateAccount` | Edita la ficha completa del cliente (nombre, contacto, teléfono, correo, responsable, ubicación, tipo, industria, tamaño, Tax ID, etiquetas y notas). Los campos opcionales vacíos se eliminan y el cambio de nombre se propaga a pedidos, envíos y cotizaciones. |
| `updateAccountLocation` | Corrige ciudad, estado y ZIP del cliente y marca la ubicación como confirmada. |
| `aiAccountAnalysis` | Genera (o devuelve el guardado) el análisis IA estructurado de una cuenta; si la IA no está disponible usa un análisis local determinista. |
| `timelineData` | Cronograma: envíos por fecha de entrega (ETA) y pedidos por fecha comprometida, con guía, estado y días restantes. |
| `saveUserQuotas` | Guarda las metas por vendedor (equipo). |
| `emailConfig`, `emailSaveConfig` | Correo saliente: remitente, nombre, contraseña de aplicación, servidor y puerto (la contraseña se guarda enmascarada). |
| `emailTest` | Envía un correo de prueba para validar las credenciales de Gmail. |
| `emailSend`, `emailDraft` | Envía un correo individual (con guía PDF o adjuntos opcionales) o lo guarda como borrador. |
| `emailBulkDraft`, `emailBulkQueue` | Envío múltiple desde la Bandeja IA: crea un borrador por destinatario o una fila `aprobado` por destinatario (hasta 300), con adjuntos compartidos y personalización `{{contacto}}` / `{{cliente}}`. |
| `emailData` | Configuración, historial de correos y estadísticas del día. |
| `inboxData`, `saveDraft`, `sendDraft`, `discardDraft`, `approveAllDrafts`, `processEmailQueue` | Bandeja IA sobre la tabla `emails`: editar, enviar de verdad, descartar y procesar el lote aprobado (acepta `ids` para procesar en lotes y respeta la cuota diaria). |
| `webhookInfo`, `webhookSelfTest`, `clearWebhookEvents` | Estado del webhook de Meta, prueba local de token y firma HMAC, y limpieza del historial. |
| `metaTestConnection` | Prueba **real**: consulta `graph.facebook.com` con los tokens guardados y devuelve por canal si el token vale, si el número/página/cuenta responde y si el webhook está suscrito con el campo `messages`. No cambia nada. |
| `usersData` | Lista de usuarios, roles, catálogo de permisos y usuario actual. Solo super usuario. |
| `createUser`, `updateUser`, `deleteUser`, `resetUserPassword` | Alta, edición, baja y contraseña temporal de colaboradores. Solo super usuario. |
| `changePassword` | Cualquier usuario cambia su propia contraseña (pide la actual). |
| `assignableUsers` | Usuarios activos para asignar cuentas y ventas. |
| `updateAccountOwner` | Cambia el comercial asignado a una cuenta. |
| `customersPipelineData` | Pipeline de clientes existentes: cartera con pedidos, abonos, segmento, salud, prioridad y gestión guardada. |
| `moveCustomerPipeline`, `updateCustomerPipeline` | Mueve un cliente entre etapas del pipeline de clientes y guarda siguiente acción, fecha de seguimiento y notas. |
| `realDashboardData` | Centro de mando calculado con pedidos, cotizaciones y pipeline reales. |
| `realTeamData`, `realMemberProfile` | Equipo y perfiles calculados desde Usuarios y ventas reales. |
| `realAudienceData` | Audiencias para exportar construidas con cuentas y envíos reales. |
| `realGlobalSearch` | Buscador de cuentas, contactos, oportunidades y cotizaciones reales. |
| `demoData`, `setAccountsDemo` | Lista y marca/desmarca cuentas y sus registros como datos de prueba. |
| `userTheme`, `saveUserTheme` | Lee y guarda la apariencia (colores, tipografía, radio y modo/color de fondo de pantalla) del propio usuario. |

Cada método exige el permiso de su sección o acción (por ejemplo `inventoryData` requiere
Pedidos; `deleteCustomOrder`, Pedidos + Eliminar; `aiAgent`, Usar la IA). Fuera de
las secciones permitidas el servidor responde `403`, y las cuentas desactivadas pierden la
sesión al momento.

`GET /api/health` devuelve estado, conteos y `build` (la marca de la versión publicada),
útil para monitoreo (público). La app compara ese `build` cada 90 s y, si cambió, muestra
un aviso **"Hay una versión nueva del CRM · Recargar"** para no quedarse con una pestaña vieja.

`GET /api/roadmap` entrega el roadmap de ejecución y cobro (`rust-server/resources/roadmap.html`) y exige
sesión con rol **administrador** o **super usuario**; a cualquier otro rol le responde `403`.
En la app se abre con el botón **Roadmap del CRM** de Integraciones, que solo se dibuja para
esos dos roles. `rust-server/resources/roadmap.html` es una copia de `Roadmap-CRM-Luxe-Grip.html` del
repositorio de la propuesta; cuando cambie allá, sincronízala con:

```powershell
powershell -ExecutionPolicy Bypass -File tools\sync-roadmap.ps1
```

El script copia el archivo y reescribe los enlaces a la propuesta original por anclas
internas, porque ese HTML no se publica dentro del CRM.

El mismo roadmap se entrega en PDF con `GET /api/roadmap/pdf` (mismos permisos; `?download=1`
lo envía como adjunto). El PDF es `rust-server/resources/roadmap.pdf` y corresponde a la versión impresa del
documento: usa el bloque `@media print` de `roadmap.html`, que oculta la navegación y el
módulo de pago en línea, así que entrega el balance de ejecución y cobro sin el botón de pago.
En la página, el botón **Ver el roadmap en PDF** abre un visor dentro del CRM con su propio
botón **Descargar PDF**. Cada vez que cambie el roadmap hay que regenerar el PDF:

```powershell
powershell -ExecutionPolicy Bypass -File tools\build-roadmap-pdf.ps1
```

El script imprime `roadmap.html` con Microsoft Edge o Google Chrome en modo headless y guarda
`rust-server/resources/roadmap.pdf`; luego publica ambos archivos con el resto del proyecto.

Webhook de Meta (público, sin sesión):

| Ruta | Qué hace |
| --- | --- |
| `GET /api/webhooks/meta` | Verificación de Meta: compara `hub.verify_token` con el Verify Token de Ajustes y devuelve `hub.challenge`. |
| `POST /api/webhooks/meta` | Recibe los eventos; valida `X-Hub-Signature-256` con el App Secret y los guarda en `webhook_events`. |

En **modo simulación** (Ajustes → Modo de operación) los eventos se guardan marcados como
prueba; en **modo real** se procesan en vivo. Los últimos eventos se ven en Integraciones.

### Mensajería de las tres redes

El mismo webhook alimenta **Conversaciones** con los tres canales de Meta:

| Canal | Evento que llega | Credenciales (Ajustes → Mensajería Meta) | Se ingesta | Se responde |
| --- | --- | --- | --- | --- |
| WhatsApp | `whatsapp_business_account` | `wa_phone_id` + `wa_token` | Sí | Sí (`enviarWhatsApp`) |
| Messenger | `page` con `entry[].messaging[]` | `meta_page_id` + `meta_page_token` | Sí | Sí (`enviarMessenger`) |
| Instagram | `instagram` con `entry[].messaging[]` | `ig_account_id` + `ig_token` | Sí | Sí (`enviarInstagram`) |

- WhatsApp se reconoce por el **teléfono** y se vincula solo con la cuenta del CRM.
- Messenger e Instagram se identifican por el **PSID / IGSID**, que se guarda en
  `externo_id` del hilo; el nombre del contacto se completa después con la Graph API.
- Los ecos (`message.is_echo`), los acuses de leído/entregado y los duplicados (`mid`
  repetido) se descartan.
- El envío desde la UI pasa por `deliverChatMessage` (permiso `chats` + `edit`), que elige
  el transporte según el canal del hilo. En modo simulación solo registra el mensaje.
- Los mensajes entrantes los escribe el servidor en las secciones `chatsData` y
  `chatThreads`; Conversaciones las recarga al abrir la pantalla y cada 20 s, así que los
  mensajes nuevos aparecen sin refrescar el navegador.

En **Ajustes → Mensajería Meta** hay un botón **Guía de conexión paso a paso** que abre la
guía `conexionMeta`: qué va en cada campo, cómo se guarda, cómo se conecta el webhook,
cómo suscribir cada canal a la app, cómo probar y qué significan los errores típicos de
Meta (códigos 190, 10 y 2018278). Cada campo muestra además una ayuda corta debajo y la
tarjeta tiene una etiqueta por canal que pasa de *sin token* a **✓** cuando están sus dos
datos.

Las demás integraciones siguen el mismo patrón: cada tarjeta de Ajustes tiene su botón de
guía y una ayuda corta bajo cada campo.

| Guía | Tarjeta | Qué cubre |
| --- | --- | --- |
| `conexionMeta` | Mensajería Meta | Tokens de Messenger, Instagram y WhatsApp, suscripción por canal |
| `conexionUsps` | Integraciones / USPS en Integraciones | API Key, OAuth, environment, modo, monitor y errores |
| `conexionCorreo` | Correo saliente (Gmail) | Contraseña de aplicación, SMTP, cómo probar y errores 535/534/550 |
| `conexionIa` | Inteligencia artificial | Claves por proveedor, modelos, reparto por tarea y voz |
| `conexionWebhook` | Webhooks de Meta | Callback URL, verify token, firma, suscripción y pruebas |

Para abrir una guía de tema desde cualquier parte: `App.openGuideTopic('conexionUsps')`.
En el HTML se hace con `data-act="open-guide-topic" data-topic="<clave>"`.

**Cobertura de guías:** las 17 pantallas del menú tienen guía propia en `GUIDES`
(dashboard, pipeline, timeline, account, quotes, inventory, warehouse, reports, imports,
ia, inbox, chats, automations, analytics, integrations, users, settings). El botón **Guía**
de la barra superior abre la de la pantalla actual y marca con un punto las que el usuario
aún no ha leído.

**Nota de alcance:** en la pantalla Integraciones, Stripe, Shopify y Sheets son tarjetas
informativas: el CRM no tiene código para cobrar ni sincronizar catálogo. Solo Meta
(Messenger, Instagram, WhatsApp, Lead Ads), USPS, Gmail y los proveedores de IA están
implementados de verdad.


### Modos: simulación y real

- **Simulación** (por defecto): la app muestra solo el entorno de ejemplo (oportunidades,
  equipo, conversaciones, bandeja, audiencias, catálogo y cuentas marcadas como prueba).
  Sirve para practicar. Lo que se crea en simulación se guarda marcado como **dato de
  prueba** (`is_demo = 1`).
- **Real**: se ocultan los ejemplos y todos los registros marcados como prueba. Al activarlo
  se vacían las secciones de `app_state` con datos de ejemplo. Solo aparecen los registros
  reales: cuentas, pedidos, cotizaciones, envíos y oportunidades creados en modo real.
- **Aislamiento total**: cada entorno ve y modifica solo sus propios registros. Un pedido,
  cotización, envío o cuenta del otro entorno no se puede abrir, editar ni borrar desde el
  entorno activo (la API responde «pertenece al otro entorno») y todo lo que se crea lleva
  la bandera del entorno activo.
- **Datos de prueba**: en **Ajustes → Datos de prueba** se marcan o desmarcan cuentas
  (y sus pedidos, envíos y cotizaciones) para moverlas de entorno sin borrar nada. Al
  arrancar, el servidor sincroniza la bandera de esos registros con la de su cuenta en los
  dos sentidos.
- Volver a simulación muestra de nuevo el entorno de ejemplo; los registros reales siguen
  ahí, intactos.
- **Los correos salen en los dos modos.** El modo afecta a los datos de trabajo y a los
  mensajes de Meta (WhatsApp/Instagram/Messenger), no al correo: `enviarCorreo` siempre
  intenta el envío real por el Gmail configurado, también con datos de simulación, y deja
  el registro en `enviado` o `error` (nunca en `simulado`). Para evitar rebotes se rechazan
  con un mensaje claro las direcciones de dominios reservados (`*.test`, `*.invalid`,
  `*.example`, `example.com`), que son las que usan algunos datos de ejemplo.

### Fondo animado y tarjetas de vidrio

- El CRM usa un **video de fondo en bucle** (`rust-server/resources/media/fondo-loop.mp4`) que se ve a
  través de las tarjetas translúcidas (`backdrop-filter`).
- El bucle es *ping-pong*: primero el video original y luego el mismo video en reversa, sin
  repetir el primer ni el último fotograma. Así el salto del final al principio es invisible.
- Se genera con ffmpeg a partir del video original (1280×720, sin audio, ~2.4 MB) y se le
  extrae un póster para evitar el parpadeo inicial:

  ```bash
  ffmpeg -i "video-original.mp4" -filter_complex \
    "[0:v]scale=1280:-2,split[a][b];[b]reverse,trim=start_frame=1,setpts=PTS-STARTPTS[r];[a][r]concat=n=2:v=1:a=0[out]" \
    -map "[out]" -an -c:v libx264 -crf 26 -preset slow -pix_fmt yuv420p -movflags +faststart rust-server/resources/media/fondo-loop.mp4
  ffmpeg -i rust-server/resources/media/fondo-loop.mp4 -frames:v 1 -vf scale=1280:-2 -q:v 4 rust-server/resources/media/fondo-poster.jpg
  ```

- El servidor publica los medios en `GET /api/media/<archivo>` (solo imágenes y videos de
  `rust-server/resources/media`, con caché de 1 día) porque nginx entrega `index.html` en rutas
  desconocidas y no copia la carpeta `assets` en el despliegue.
- El video se pausa cuando la pestaña no está visible y con
  `prefers-reduced-motion: reduce` se muestra su imagen fija. Cada usuario puede elegir
  en **Apariencia → Fondo de pantalla** entre video, imagen estática o color sólido.
  Los colores del velo salen del tema del usuario (`--bg-rgb`, `--card-rgb`), así que
  el fondo combina con la apariencia elegida.
- En pantallas de hasta 900 px se usa un **bucle vertical propio**
  (`rust-server/resources/media/fondo-loop-movil.mp4`, 720×1280, ~1.2 MB) con su póster
  (`fondo-poster-movil.jpg`). El front elige la fuente con `matchMedia('(max-width: 900px)')`
  y la cambia al girar el teléfono o redimensionar, de modo que cada dispositivo descarga
  solo el video que va a mostrar:

  ```bash
  ffmpeg -i "fondo%20crm%20luxe%20grip%20mobil.mp4" -filter_complex \
    "[0:v]scale=720:1280,fps=24,split[a][b];[b]reverse,trim=start_frame=1,setpts=PTS-STARTPTS[r];[a][r]concat=n=2:v=1[v]" \
    -map "[v]" -an -c:v libx264 -crf 30 -preset slow -pix_fmt yuv420p -movflags +faststart rust-server/resources/media/fondo-loop-movil.mp4
  ffmpeg -ss 1 -i rust-server/resources/media/fondo-loop-movil.mp4 -frames:v 1 -q:v 4 rust-server/resources/media/fondo-poster-movil.jpg
  ```

### Pantalla de acceso

- La pantalla de login es el **diseño de la marca** (`Login – Luxe Grip and Cattle Brand`):
  la escena gótica con el pergamino, el escudo y las velas. La ilustración vive en
  `rust-server/resources/media/login-escena.jpg` (829×1248, ~180 KB) y se muestra como una **tarjeta
  vertical alineada a la derecha** de la pantalla (`place-items: center` + `justify-items:
  end`), con el ancho limitado por la altura disponible:
  `width: min(100%, (100dvh - 2 * --lg-pad) * .6643)`.
- La tarjeta tiene **esquinas redondeadas** (`border-radius: clamp(22px, 2.8vw, 44px)`) y
  **no lleva borde ni sombra exterior**: los cuatro lados se disuelven en el video con una
  máscara (`mask-image` de tres capas con `mask-composite: intersect`: degradados laterales
  al 6.5 %, verticales al 3.2 % y un radial al 76 %) y una sombra interior
  (`.lg-stage::after`) que apaga el marco de la ilustración antes de desaparecer. Así el
  acceso se ve como una sola escena y no como dos bloques pegados.
- Detrás de la tarjeta corre el **video propio del acceso**. En escritorio se usa
  `pantalla de login crm luxe grip.mp4`; en móvil, el clip vertical `login mobile crm.mp4`.
  Ambos se ven con más nitidez (`body.en-login .app-bg-video`, brillo 1.3) y un velo suave.
  En escritorio el fondo se oscurece hacia la derecha; en móvil, la escena se centra y los
  bordes se suavizan con un degradado radial/vertical. La ilustración va en su propia capa
  (`.lg-stage::before`) con `--lg-velo: .78`: el video se adivina a través del papel y el
  formulario queda en otra capa, así el texto se mantiene nítido.
- Los dos bucles del acceso son **directos, sin reversa**: se oscurecen al final y vuelven
  desde negro para disimular el salto. El video de escritorio va en
  `rust-server/resources/media/fondo-login.mp4` (1280×720); el de móvil en
  `rust-server/resources/media/fondo-login-movil.mp4` (720×1280, ~650 KB), sin recorte y optimizado para
  pantallas de hasta 900 px. Cada uno tiene su póster (`fondo-login.jpg` y
  `fondo-login-movil.jpg`); el móvil también usa su póster si se reduce el movimiento:

  ```bash
  ffmpeg -i "pantalla de login crm luxe grip.mp4" -filter_complex \
    "[0:v]scale=1280:720,fps=24,fade=t=in:st=0:d=0.8,fade=t=out:st=9.2:d=0.8[v]" \
    -map "[v]" -an -c:v libx264 -crf 26 -preset slow -pix_fmt yuv420p -movflags +faststart rust-server/resources/media/fondo-login.mp4
  ffmpeg -i "login mobile crm.mp4" -filter_complex \
    "[0:v]scale=720:1280,fps=24,fade=t=in:st=0:d=0.7,fade=t=out:st=5.25:d=0.7[v]" \
    -map "[v]" -an -c:v libx264 -crf 28 -preset slow -pix_fmt yuv420p -movflags +faststart rust-server/resources/media/fondo-login-movil.mp4
  ffmpeg -ss 1.6 -i rust-server/resources/media/fondo-login.mp4 -frames:v 1 -q:v 4 rust-server/resources/media/fondo-login.jpg
  ffmpeg -ss 1.4 -i rust-server/resources/media/fondo-login-movil.mp4 -vf scale=720:1280:flags=lanczos -frames:v 1 -q:v 3 rust-server/resources/media/fondo-login-movil.jpg
  ```

- En móvil, la tarjeta se centra dentro del área segura del teléfono y el cálculo de su
  tamaño respeta las áreas de cámara y controles del sistema.
- El formulario va **sobre el pergamino**, en porcentajes de la tarjeta (`left 26%`, `width
  48%`, `top 31%`, `height 42%`) con unidades `cqw` (`container-type: inline-size`), así que
  todo el acceso escala como una sola pieza en cualquier pantalla.
- Tipografía **IM Fell English / IM Fell English SC** (Google Fonts), tinta sobre el papel,
  campos con línea inferior y botón **Ver/Ocultar** de la contraseña. El acceso se envía con
  **Entrar como texto** (.lg-enter): versalitas espaciadas (.26em) sobre una línea fina
  que se alarga al pasar el ratón, sin caja ni relleno; mientras carga dice *Entrando…*.
- Un `<canvas>` dibuja el **fuego**: parpadeo de las tres velas, brasas y polvo dorado,
  respetando una zona protegida (`205..815 × 222..782` de la ilustración) para que nada caiga
  sobre el pergamino. Con `prefers-reduced-motion: reduce` se pinta un fotograma fijo.
- Con `prefers-reduced-motion: reduce` el video se oculta y `.lg-login::before` deja el
  póster (`fondo-login.jpg`) como imagen fija del acceso.
- Al entrar, `App.fondo.usar('app')` cambia al video de la app (`fondo-loop.mp4`) y devuelve
  la opacidad y el velo normales. Las URLs del acceso llevan `?v=3` para no servir copias
  viejas desde la caché de 1 día.



### Centro de mando en modo real

- **Ingresos cerrados del trimestre** = envíos reales del trimestre en curso.
- **Pipeline ponderado** = oportunidades abiertas de Pipeline por su probabilidad.
- **Conversión y ciclo** = oportunidades ganadas/perdidas cuando existan; si no hay cierres,
  se usa la velocidad media de los envíos.
- **Cuentas en riesgo** = cuentas reales con salud menor a 50.
- **Pronóstico** = envíos reales de los últimos meses + oportunidades abiertas por fecha
  estimada de cierre.
- Todo se calcula en el servidor y respeta los datos ocultos en modo real.

### Equipo y metas

La pantalla **Equipo y metas** (y su mapa por estado/ciudad) se calcula en el servidor con
los pedidos y los usuarios del CRM.

- **Equipo** = usuarios activos de **Usuarios** (más comerciales externos que ya tengan
  ventas o cuota). Cada usuario aparece aunque todavía no tenga ventas.
- **Vendedores** = solo los usuarios con rol **Ventas**; el super usuario, operaciones y
  lectura aparecen en su propia área (Dirección/Bodega) y no suman en el conteo de
  vendedores.
- **Comercial de cada venta** = usuario asignado a la cuenta (`accounts.owner_id`). Se
  asigna desde **Cuentas 360 → selector Comercial** o al crear la cuenta. Si una cuenta
  antigua solo tiene un nombre de responsable, se intenta emparejar con un usuario.
- **Ventas** = envíos con guía (`shipments`): valor, ciudad y estado del destino.
- **Proyección** = ventas cerradas + pedidos abiertos (`custom_orders` sin enviar).
- **Metas** = cuota por usuario guardada en `teamData`; se editan con **Cuotas**
  (`saveUserQuotas`).
- **Velocidad** = días de tránsito promedio; **respuesta** y **canales** salen de las
  conversaciones reales.
- **Ver todo el equipo** y el perfil de cada persona salen de los usuarios y sus ventas
  reales (no de datos de demostración).
- Sin envíos registrados la pantalla queda en cero y avisa que hay que crear pedidos en
  **Pedidos**: así los números siempre coinciden con los pedidos.

### Correo saliente (Gmail)

El CRM envía correos reales con **tu Gmail** (o cualquier servidor SMTP) y también deja que
la IA los mande. No usa librerías externas: el cliente SMTP está en `server/email.js`.

**Configurarlo (una vez):**

1. En la cuenta de Google activa la **verificación en 2 pasos**.
2. Crea una **contraseña de aplicación** de 16 caracteres en
   `myaccount.google.com/apppasswords` (la contraseña normal de Gmail no funciona por SMTP).
3. En **Ajustes → Correo saliente (Gmail)** carga: correo del remitente, nombre visible,
   la contraseña de aplicación, servidor (`smtp.gmail.com`), puerto (`465`) y, si quieres,
   un correo de respuesta.
4. Pulsa **Enviar prueba**: llega un correo de confirmación a la misma cuenta.

Notas técnicas:

- La configuración **queda guardada en el servidor** (tabla `settings`): al volver a entrar
  los campos siguen cargados y la contraseña solo se muestra enmascarada. Sirven tanto
  **Guardar correo** (en la tarjeta) como **Guardar cambios** (arriba): dejar la contraseña
  vacía nunca borra la guardada; para quitarla está **Quitar contraseña**.
- Puerto **465** = TLS directo; cualquier otro puerto (587) usa **STARTTLS** automáticamente.
- La contraseña se guarda en `settings` y solo se devuelve enmascarada (`abc…mnop`).
- La guía de envío se adjunta como **PDF** (misma etiqueta 4×6 del CRM).
- Límite: `daily_cap` correos por día (Ajustes → Envío y cuotas). El chip de la barra
  superior muestra los enviados de hoy.
- En **modo simulación** los correos también salen: el modo limita los datos de trabajo y
  los mensajes de Meta, no el correo. La interfaz lo avisa («los correos sí salen por
  Gmail») y pide confirmación antes de enviar. Las direcciones de dominios reservados
  (`*.test`, `*.invalid`, `*.example`, `example.com`) se rechazan con un aviso para no
  generar rebotes.
- Cada correo se guarda en la tabla `emails` con estado (`borrador`, `aprobado`, `enviado`,
  `error`; `simulado` solo aplica a mensajes de Meta), el mensaje de error de Gmail y los
  adjuntos usados.
- **Entrega y filtros de spam**: el remitente se muestra con el nombre de la marca (un
  «nombre visible» que sea un correo se ignora) y, cuando el remitente es un buzón público
  (Gmail, Outlook, Yahoo…), el `Message-ID` lo genera el propio servidor SMTP para no
  firmar el mensaje como si viniera de ese proveedor. Si un correo no aparece en la bandeja
  de entrada, revisa **Spam**, **Promociones** y **Todos** en el destinatario. Para envíos
  masivos o de empresa conviene usar un remitente del dominio propio (`ventas@tudominio`)
  con SPF/DKIM/DMARC configurados en el DNS.

**Dónde se envía:**

- **Bandeja IA → Redactar**: correo nuevo, con opción de guardar como borrador o enviar.
  - **Destinatarios**: escribe uno o varios correos separados por coma, o selecciona clientes de la cartera (los que no tienen correo aparecen deshabilitados con el aviso para cargarlo en Cuentas 360°). Con varios destinatarios se crea **un correo individual por cliente** (no se exponen las direcciones entre ellos) y el envío se procesa en lotes mostrando el progreso; si se agota la cuota diaria, los restantes quedan en cola.
  - **Personalización**: `{{contacto}}` (nombre del contacto) y `{{cliente}}` (nombre de la cuenta) se reemplazan por destinatario; también funciona en envíos de un solo destinatario. Si no hay nombre, se usa «cliente».
  - **Adjuntos**: imágenes, PDF, Word, Excel, PowerPoint, ZIP o texto, hasta **12 MB por archivo** y **20 MB en total** por correo. Se comparten entre todos los destinatarios del envío múltiple. La guía PDF de un envío solo está disponible cuando hay un único destinatario.
  - **Guardar borrador** en envío múltiple crea un borrador personalizado por destinatario.
- **Cuentas 360 → Enviar correo**: prellena el correo del contacto del comité y permite
  adjuntar la guía de un envío de esa cuenta.
- **Agente IA**: herramienta `enviar_correo` (con `adjuntar_guia` + `envio_id` si el cliente
  pidió su guía por correo) y `crear_borrador_correo` para dejarlo en la Bandeja.

### Pedidos: formas de ver la lista

En **Pedidos → Pedidos personalizados** hay un selector de vista (se recuerda en el
navegador con `localStorage`):

- **Completa**: fichas grandes, una debajo de otra (como antes).
- **Tarjetas**: rejilla de tarjetas, 3–4 por fila.
- **Compacta**: tarjetas pequeñas para ver muchos pedidos de un vistazo.
- **Lista**: tabla con pedido, producto, cliente, material, cantidad, total, estado,
  entrega, prioridad y avance (en el teléfono se convierte en filas de dos líneas para no
  tener scroll horizontal).

El mismo selector aplica a la pestaña **Torre de envíos** (envío, cuenta, guía, paquetería,
destino, ETA, estado y valor). Los filtros por estado, el buscador y las acciones
(abrir ficha, avanzar, despachar) funcionan igual en las cuatro vistas.

### Entregas y cronograma

- **Centro de mando** abre con la tarjeta **Próximas entregas**: una ficha por envío de los
  próximos 21 días con fecha, cuenta, guía, transportista, estado y "en X días" (o
  *Atrasada*). Un clic en la ficha abre la guía PDF del envío. Arriba se resumen las
  entregas de los próximos 7 días, las atrasadas y las que van en tránsito.
- **Cronograma** (menú lateral, entre Pipeline y Cuentas 360) muestra un calendario mensual
  con tres vistas: **Entregas** (fecha ETA del envío), **Pedidos** (fecha comprometida) y
  **Creación** (cuándo se registró el envío o el pedido). Al tocar un día se listan sus
  registros con su estado y el botón **Guía** (PDF) o **Pedido**.
- Todo sale de `timelineData`, es decir, de los pedidos y envíos reales: no hay fechas duplicadas ni
  datos de ejemplo en modo real.

### Agente de IA

- Proveedores: **DeepSeek**, **OpenAI**, **Anthropic**, **Kimi (Moonshot)** y **Qwen (Alibaba)**.
  Cada proveedor guarda su propia API key en la tabla `settings` (nunca en el repositorio):
  se pueden tener **varias claves a la vez**, una tarjeta por proveedor en Ajustes con su
  clave enmascarada, la fecha en que se guardó, **Probar** y **Quitar** individuales.
  Dejar el campo vacío conserva la clave que ya está (nunca se borra por accidente).
- **Reparto por tarea** (Ajustes → Inteligencia artificial): se elige qué proveedor atiende
  *Conversación general*, *Respuestas rápidas*, *Análisis y razonamiento*, *Imágenes y
  bocetos* y *Audios y transcripción*. Se guarda en `ai_routes` y cada fila muestra el
  modelo que se usará. Así se puede, por ejemplo, conversar con DeepSeek, analizar con
  Kimi y escuchar imágenes con Qwen sin cambiar de clave.
  Si el proveedor elegido para una tarea no tiene clave, el agente cae al de conversación
  general y, si tampoco hay, al primer proveedor con clave (`ai.resolveProvider`).
- Las **imágenes** del chat se mandan al proveedor de visión (`vision`); los **PDF** solo los
  lee Anthropic.
- **Entorno de datos del chat**: el asistente funciona en los dos entornos, pero nunca los
  mezcla. El botón del encabezado del chat (**Datos: preguntar / reales / simulación**)
  elige con qué datos trabaja:
  - **preguntar** (por defecto): el agente no recibe herramientas y primero pregunta si
    usar los datos reales o los de simulación; el chat muestra dos botones para responder.
  - **reales** o **simulación**: todas las herramientas (leer y escribir) se ejecutan solo
    sobre ese entorno; lo que cree el agente queda en ese entorno.
  El entorno viaja por conversación (`AsyncLocalStorage`), así que no afecta al resto de
  usuarios ni al modo de operación del CRM. Las órdenes por WhatsApp usan el modo actual.
- **Qwen tiene un servidor por tipo de plan** y la clave solo funciona en el suyo:
  `sk-…` (pago por uso) → `dashscope-intl.aliyuncs.com`; `sk-sp-…` (Token/Coding Plan)
  → `token-plan.ap-southeast-1.maas.aliyuncs.com` o `coding-intl.dashscope.aliyuncs.com`.
  La base URL se deduce de la clave (`ai.qwenBase`), se puede forzar en el campo
  *Servidor de Qwen* (`qwen_base_url`) y **Probar** recorre los candidatos y guarda el
  que responde. La voz usa el mismo servidor y los modelos de audio del plan
  (`qwen-audio-3.0-asr-flash` / `qwen-audio-3.0-tts-plus` en suscripción,
  `qwen-audio-3.1-…` en pago por uso).
- **Voz (Qwen)**: **Qwen escucha siempre primero** cualquier audio, sin importar el canal
  (chat de IA, adjuntos, notas de voz de WhatsApp): `audioProviders()` pone Qwen al frente
  de la cadena y Whisper de OpenAI queda solo como respaldo si Qwen falla o no tiene clave.
  La tarea *Audios y transcripción* de Ajustes muestra quién escucha de verdad y solo ofrece
  esos dos proveedores. Las **notas de voz de WhatsApp** se descargan de Meta, se transcriben
  en segundo plano y el texto aparece en la conversación con la nota "Transcrito con Qwen
  ASR" (el audio queda adjunto para escucharlo).
- El agente puede **mandar un audio**: herramienta `enviar_audio` con Qwen TTS
  (`qwen-audio-3.1-tts-flash`, voz `longanhuan_v3.1` por defecto). El audio se guarda como
  adjunto y el chat lo muestra con su reproductor. Host y voz se configuran en
  Ajustes → Inteligencia artificial (`qwen_audio_host`, `qwen_voice`).
- **Clave de voz aparte** (`qwen_voice_key`, opcional): permite pagar la voz con una clave
  de *pago por uso* mientras el chat sigue con el plan de suscripción. Si existe, el CRM
  deduce de ella el servidor y los modelos de audio (`qwen-audio-3.1-…`); si está vacía se
  usa la clave de Qwen del chat. La tarjeta muestra qué servidor y modelos están en uso y
  un botón para quitar esa clave.
- La tarjeta **Inteligencia artificial** tiene su propio botón **Guardar IA**: guarda todas
  las claves que se hayan escrito, el reparto y los modelos sin tocar el resto de ajustes.
  RPC: `aiSaveConfig` con `keys: { proveedor: "sk-…" }` (acepta varias a la vez) y
  `clearKey` + `provider` para quitar una sola. "Guardar cambios" (ajustes generales)
  también guarda claves de IA, pero un campo vacío nunca borra la que ya está.
- Modelos por proveedor: `deepseek-chat`; `gpt-4o-mini`/`gpt-4o`; `claude-3-5-haiku`/
  `claude-3-5-sonnet`; `kimi-k3.1-pro-highspeed`/`kimi-k3.1-pro`; `qwen3.8-flash`/`qwen4-max`.
  Se pueden sobrescribir por proveedor (`ai_models`).
- El modelo rápido o avanzado se elige **automáticamente** (`ai.pickTier`): tareas cortas →
  rápido; análisis, planes o varias preguntas → avanzado.
- Botón flotante **IA** en todas las pantallas: chat con historial local que llama a
  `aiAgent`. El agente administra **todos los módulos** con 47 herramientas reales:

| Módulo | Herramientas |
| --- | --- |
| Pipeline | `listar_pipeline`, `crear_oportunidad`, `mover_oportunidad`, `actualizar_oportunidad`, `eliminar_oportunidad` |
| Cuentas 360° | `listar_cuentas`, `ver_cuenta`, `crear_cuenta`, `actualizar_cuenta` |
| Cotizaciones | `listar_cotizaciones`, `crear_cotizacion`, `agregar_concepto_cotizacion`, `actualizar_cotizacion`, `enviar_cotizacion`, `estado_cotizacion`, `eliminar_cotizacion` |
| Pedidos | `listar_pedidos`, `crear_pedido`, `actualizar_estado_pedido` |
| Envíos | `listar_envios`, `crear_envio`, `actualizar_envio`, `enviar_guia` |
| Catálogo | `listar_productos`, `crear_producto`, `actualizar_producto` |
| Bandeja IA | `listar_bandeja`, `crear_borrador_correo`, `enviar_correo`, `actualizar_borrador`, `enviar_borrador`, `descartar_borrador` |
| Conversaciones | `listar_conversaciones`, `leer_conversacion`, `responder_conversacion`, `actualizar_conversacion` |
| Automatizaciones | `listar_automatizaciones`, `crear_automatizacion`, `activar_automatizacion`, `eliminar_automatizacion` |
| Equipo y metas | `listar_equipo`, `ajustar_meta` |
| Análisis y mensajería | `resumen_negocio`, `analisis_ventas`, `enviar_whatsapp`, `enviar_whatsapp_audio`, `enviar_audio` |

- Las herramientas de módulos que viven en `app_state` (pipeline, bandeja, conversaciones,
  automatizaciones, equipo, catálogo) escriben sobre la copia del servidor. En simulación la
  app guarda una vez los datos de ejemplo para que los cambios del agente no borren el resto.
- Cuando el agente modifica algo, la interfaz llama a `statesData` y vuelve a pintar la
  pantalla (`App.reloadServerState`), sin recargar el navegador.
- En modo simulación los envíos (WhatsApp, correos, respuestas) quedan marcados como
  simulados; en modo real salen por la Cloud API de Meta.
- RPC: `aiConfig`, `aiTest`, `aiAgent`. Las llamadas salen del servidor (la clave no llega
  al navegador) con timeout de 45 s y hasta 5 pasos de herramientas.

#### Enviar la guía de un envío al cliente

`enviar_guia` genera el **PDF de la etiqueta** en el servidor (`server/guia.js`, sin dependencias)
y lo adjunta al mensaje de la conversación. El PDF **replica la etiqueta de la app**
(Equipo y metas → estado → ciudad → venta → *Ver guía*): fondo crema con degradado, doble marco
dorado, **logo de Luxe Grip a la izquierda y logo del transportista a la derecha** (USPS; si es
otro, una etiqueta con su nombre), origen/destino, número de guía, **Code128-B vectorial**,
**QR** del rastreo, datos del envío, firmas y pie.

Los logos viven en `rust-server/resources/assets/` (`logo-luxe-grip.png`, `logo-usps.png`) y se incrustan en el
PDF con `server/png.js`, un lector de PNG propio que separa RGB y transparencia (sin librerías).

| Paso | Qué hace |
| --- | --- |
| 1 | Identifica la conversación por `conversacion_id` (o `telefono`) |
| 2 | Busca el envío: guía/número indicado o el más reciente de la cuenta de esa conversación |
| 3 | Arma el PDF 102 x 152 mm con los datos reales del envío |
| 4 | Lo guarda como adjunto (`scope: chat`) y publica el mensaje con `adjunto` |
| 5 | En simulación el mensaje queda **simulado**; en real se **sube el PDF a Meta** (`/media`) y se envía como **documento** de WhatsApp con el número de guía como pie |

Si Meta rechaza el archivo (tipo no admitido, token inválido, número sin opt-in…), el envío cae al
**texto con el enlace de rastreo** y el motivo queda anotado en el mensaje. Fuera de la ventana de
24 h Meta solo admite plantillas aprobadas (error `131047`), y el mensaje lo explica.

Ejemplo de orden al agente: *"El cliente Héctor pide su guía, envíale la guía por WhatsApp"*.
La RPC también está expuesta como `sendGuideToChat`.

#### Órdenes a la IA desde WhatsApp

Los mensajes entrantes del webhook se guardan en **Conversaciones** (creando el hilo por teléfono,
sin duplicar: se descarta el mismo `wamid`). Si el remitente está en la lista
**Ajustes → Mensajería Meta → "Números autorizados para órdenes de la IA"** (`wa_command_phones`),
el texto se pasa al agente y su respuesta se devuelve por WhatsApp y queda en el hilo:

| Detalle | Comportamiento |
| --- | --- |
| Autorización | Solo los números de esa lista (separados por coma). Cualquier otro número entra como conversación normal y no ejecuta nada |
| Meta responde rápido | El webhook devuelve `200` al instante; el agente se ejecuta después (`setTimeout`) |
| Límite | 30 órdenes por hora y número |
| Registro | La respuesta se guarda como mensaje saliente; en simulación queda `simulado` (no sale), y si el envío falla queda `error` con el motivo en `meta` |
| Pruebas | Con el número de prueba de Meta y el CRM en **modo real**: agrega tu número como destinatario y escríbele |

#### Adjuntos en el chat de IA

El botón de clip (o arrastrar un archivo sobre el chat) adjunta audio, imagen, PDF o texto.
Los archivos se guardan en el servidor (`attachments` + `/var/lib/luxe-grip/files`).

| Tipo | Qué hace el agente |
| --- | --- |
| Texto (txt, csv, json, md, log, xml) | Lee el contenido y lo usa como contexto. |
| PDF | Se envía al modelo con Anthropic; con otros proveedores avisa de que no puede leerlo. |
| Imagen | Se envía como imagen a OpenAI o Anthropic (visión); con DeepSeek avisa y ofrece alternativas. |
| Audio | Se transcribe con Whisper (necesita una clave de **OpenAI** en Ajustes); sin esa clave el audio se guarda y el agente lo explica. |

El audio se maneja con un **único botón de micrófono** en el chat de IA y en Conversaciones. Al pulsarlo
se abre un menú con dos opciones y, mientras hay una activa, el mismo botón sirve para **detenerla**:

| Opción | Qué hace |
| --- | --- |
| **Dictar** (`keyboard_voice`) | Convierte la voz en texto dentro del cuadro del mensaje con el motor del propio navegador (Web Speech API). No necesita clave ni saldo, el audio no se guarda y solo se envía el texto. Funciona en Chrome y Edge. |
| **Grabar audio** (`graphic_eq`) | Graba una nota de voz y la adjunta al mensaje (se guarda en el servidor y se envía con el mensaje). |

El menú se cierra al elegir una opción, al pulsar fuera y con `Escape`. Sin soporte de dictado el CRM
avisa y queda la grabación como alternativa.

> El modelo de chat solo entiende texto: los audios (grabados en el chat o recibidos por
> WhatsApp) los **escucha Qwen ASR** antes de responder, y Whisper queda como respaldo.

Autenticación (públicas):

| Ruta | Qué hace |
| --- | --- |
| `GET /api/session` | Indica si hay sesión activa. |
| `POST /api/login` | `{ "usuario": "...", "password": "..." }`; crea la cookie de sesión. |
| `POST /api/logout` | Cierra la sesión. |

El resto de `/api/rpc/*` y `GET /api/files/<id>` exigen sesión y responden `401` sin ella.

Archivos: `GET /api/files/<id>` sirve el archivo; `?inline=1` para verlo en el navegador y `?download=1` para descargarlo.

### Base de datos y respaldos

SQLite en modo WAL, con estas tablas: `accounts`, `custom_orders`, `shipments`,
`shipment_events`, `quotes`, `quote_items`, `settings`, `order_files`, `app_state`,
`order_payments` (abonos por pedido), `expenses` (gastos operativos) y
`account_ai_analysis` (último análisis IA guardado por cliente).

Los archivos de diseño se guardan en `/var/lib/luxe-grip/files/` (metadatos en
`order_files`). El binario nunca va dentro de la base: así la base no crece de más
y el respaldo incluye ambos. Límite: 12 MB por archivo.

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

### Control general de clientes, pedidos, abonos y gastos

El libro `CONTROL_GENERAL_LUXE_2026` se carga en el CRM con dos utilidades:

```powershell
python tools\control_luxe_export.py "ruta\al\CONTROL_GENERAL_LUXE_2026.xlsm" "$env:TEMP\control_luxe_payload.json"
$env:DB_PATH = "ruta\al\crm.db"
node --experimental-sqlite tools\control_luxe_import.mjs "$env:TEMP\control_luxe_payload.json"
```

- `control_luxe_export.py` lee `PEDIDOS`, `ABONOS`, `GASTOS` y `PRODUCCION ENVIOS`, normaliza clientes, teléfonos, fechas y montos, y valida los totales contra la hoja `RESUMEN` antes de generar el JSON.
- `control_luxe_import.mjs` escribe de forma idempotente cuentas `CTE-LG-*`, pedidos `PED-*`, abonos `ABO-*` y gastos `GAS-*` con `is_demo = 0`, y verifica los totales contra la base. Volver a ejecutarlo refresca esos registros desde el Excel.
- El JSON intermedio contiene datos personales de clientes: no debe subirse al repositorio. La base local tampoco se publica (ver `server/data/` en `.gitignore`).

En el CRM, los clientes aparecen en **Cuentas 360°** con sus ventas, cobros, saldo y pedidos; la ficha de cada pedido muestra costos, utilidad estimada, producción y abonos; **Centro de mando** e **Informes** incluyen el balance financiero (ventas, cobros, saldo, costos, gastos y utilidad).

### Estudio de Cuentas 360°

**Cuentas 360°** abre el **Estudio de la cartera**, calculado en el servidor con las cuentas, pedidos y abonos de la base (no con valores de ejemplo):

- Totales de la cartera: clientes con y sin compras, ventas históricas, cobrado, saldo, ticket promedio, utilidad bruta, clientes recurrentes y clientes en pausa.
- Segmentos: **VIP** (3+ pedidos o $1,000+ en ventas), **Recurrente** (2+ pedidos), **Nuevo** (primera compra hace 14 días o menos), **Activo**, **En pausa** (+45 días sin comprar) y **Sin compras**.
- Tabla de clientes con búsqueda, filtro por segmento y orden por ventas, pedidos, última compra, saldo, salud o nombre. Cada fila abre la **Cuenta 360°** del cliente.

La ficha del cliente incluye el **Estudio de la cuenta**: ticket promedio, piezas, última compra, antigüedad, frecuencia, porcentaje cobrado, margen bruto, método de pago y producto favoritos, mezcla de productos y métodos de pago, alertas y una recomendación calculada con su historial. La **salud (0-100)** combina recencia, frecuencia, valor y porcentaje cobrado; el riesgo resulta de esa salud (bajo, medio, alto o sin historial). La actividad muestra los pedidos, abonos y envíos a fabricar del cliente.

Todo se recalcula en cada consulta (`accountsStudy` y `accountDetail`), así que los clientes y pedidos que se registren desde el CRM aparecen y actualizan su estudio automáticamente.

### Pipeline de clientes existentes

**Pipeline** tiene dos pestañas: **Oportunidades** (el tablero de prospectos que entran por Meta/WhatsApp/Instagram o se crean a mano) y **Clientes existentes** (la cartera para seguimiento, recompra y reactivación).

- Los clientes entran solos desde la cartera del entorno activo (reales en modo real; de prueba en simulación), con sus pedidos, abonos, saldo, segmento, salud y recomendación calculados por el estudio de Cuentas 360°.
- Etapas de gestión: **Por contactar** (inicial), **Contactado**, **En conversación**, **Cotización enviada**, **Recompra ganada** y **Sin interés**.
- Vista de gestión: arriba hay un embudo compacto con las seis etapas (conteo de clientes, ventas y saldo) y abajo la lista de la etapa seleccionada, que por defecto es **Por contactar** (la cola de trabajo).
- Cada fila de la lista (compacta) muestra cliente, segmento, salud, ventas, saldo, última compra, siguiente acción/fecha de seguimiento y responsable. Al hacer clic en un cliente se abre una ventana emergente amplia con su ficha completa: indicadores, recomendación, datos, productos, métodos de pago, pedidos, actividad, cotizaciones y el formulario para cambiar la etapa, guardar la siguiente acción, la fecha de seguimiento y las notas.
- Filtros por segmento dentro de la etapa seleccionada, búsqueda por nombre/contacto/teléfono y orden por prioridad de gestión, ventas, saldo, última compra o nombre. La fecha de seguimiento vencida se marca en rojo.
- La gestión vive en `app_state` (`customersPipeline`, aislada por cuenta y entorno); el cálculo de la cartera se recalcula en cada consulta con `customersPipelineData`. Editar requiere permiso de Pipeline + Crear y editar.
- La tarjeta y la ficha abren **Cuentas 360°** para revisar el detalle completo del cliente.

### Equipo y metas, ubicaciones de clientes y análisis IA

**Equipo y metas** y el **mapa de ventas** ahora se calculan con la cartera real:

- Las ventas salen de los pedidos no cancelados (`custom_orders`) más los envíos heredados que no estén vinculados a un pedido. Al crear un envío desde un pedido se guarda la relación en `shipments.order_ids` para no contabilizar dos veces la misma venta.
- Los paneles muestran clientes en cartera, clientes con compras, pedidos, ticket promedio, ventas por asesor, ciudades con venta, estados con clientes y la ubicación de cada venta. Los usuarios de Dirección o Administración que tengan cartera o ventas también aparecen en el equipo, aunque no tengan rol comercial; si no hay meta asignada se indica «Sin meta».
- Cada cliente tiene ciudad y estado (`accounts.ciudad`, `accounts.estado`). Se pueden corregir desde la ficha **Cuenta 360° → Ubicación del cliente**. Si el cliente se crea sin ubicación y su teléfono es un número de EE. UU. de 10 dígitos, se estima la ciudad principal de su código de área y se marca como **estimada** (los teléfonos que no son de EE. UU. no se inventan).
- `server/areacodes.js` contiene el mapa de códigos de área (datos derivados de npm `areacodes` 0.2.1, licencia MIT; ver `server/areacodes.LICENSE.txt`). Para completar cuentas ya existentes sin ubicación se puede ejecutar, como usuario del CRM en el servidor: `runuser -u luxegrip -- env DB_PATH=/var/lib/luxe-grip/crm.db /usr/bin/node --experimental-sqlite tools/enrich_locations.mjs` (admite `--dry-run`; no sobrescribe ubicaciones manuales). El importador también estima la ubicación de cuentas nuevas y conserva la que ya exista.

**Análisis IA por cliente**: la ficha de cada cuenta incluye una tarjeta **Análisis IA del cliente** con resumen ejecutivo, perfil, comportamiento de compra y de pago, oportunidades, alertas, productos sugeridos y plan de acción con prioridad y plazo. Se genera con el proveedor configurado en **IA** (por ejemplo DeepSeek) mediante el método `aiAccountAnalysis`, usa solo los datos del cliente y su estudio 360°, y guarda el último resultado en `account_ai_analysis` para mostrarlo al volver a abrir la ficha. El botón **Regenerar análisis** solicita uno nuevo. Si no hay proveedor, cuota o respuesta válida, se muestra y guarda un análisis local determinista (marcado como «Análisis local») para que la función siga siendo útil sin conexión.

### Respaldo externo (fuera del servidor)

El respaldo local vive en el mismo disco. Para tener una copia externa se usa
`rclone` con cualquier destino (Backblaze B2, S3, Google Drive, otro servidor…).

1. Instala y configura rclone en el servidor:

```bash
apt install -y rclone
rclone config          # crea un remoto, por ejemplo "b2"
```

2. Guarda el destino y los scripts:

```bash
mkdir -p /etc/luxe-grip
printf 'RCLONE_REMOTE=b2:luxe-grip-backups\nRCLONE_FLAGS=--bwlimit 8M\n' > /etc/luxe-grip/offsite.env
install -m 755 /opt/luxe-grip/repo/rust-server/ops/luxe-grip-backup-offsite.sh /usr/local/bin/luxe-grip-backup-offsite
install -m 644 /opt/luxe-grip/repo/rust-server/ops/luxe-grip-backup-offsite.service /etc/systemd/system/
install -m 644 /opt/luxe-grip/repo/rust-server/ops/luxe-grip-backup-offsite.timer /etc/systemd/system/
systemctl daemon-reload
systemctl enable --now luxe-grip-backup-offsite.timer
```

3. Compruébalo:

```bash
luxe-grip-backup-offsite
rclone lsf b2:luxe-grip-backups
```

El script copia los `crm-*.db.gz`, mantiene 30 días en el destino y **no falla**
si `rclone` o la configuración no existen: solo avisa y termina. Se ejecuta a las
04:15 UTC (después del respaldo local de las 03:30).

### Seguridad

- Credenciales iniciales: `admin` / `123`. `ADMIN_USER` y `ADMIN_PASSWORD` **solo se usan
  para crear el super usuario la primera vez** (cuando la tabla `users` está vacía). Después,
  la contraseña se cambia desde la propia app (Cambiar mi contraseña) o con la recuperación
  `ADMIN_RESET`.
- Recuperación si se pierde la contraseña del super usuario: define
  `ADMIN_PASSWORD` junto con `ADMIN_RESET=1` y reinicia el servicio. Al arrancar se
  restablece esa contraseña y se reactiva la cuenta; después quita `ADMIN_RESET` para no
  volver a aplicarla en cada reinicio.
- Al arrancar con la contraseña por defecto, la app muestra un aviso para cambiarla.
- Las contraseñas de todos los usuarios se guardan con **scrypt** (sal aleatoria por
  usuario). Los permisos viven en la misma tabla `users`.
- Un *drop-in* de systemd queda así:

```bash
mkdir -p /etc/systemd/system/luxe-grip-api.service.d
cat > /etc/systemd/system/luxe-grip-api.service.d/override.conf <<'EOF'
[Service]
Environment=ADMIN_USER=admin
Environment=ADMIN_PASSWORD=UNA-CONTRASEÑA-LARGA
Environment=AUTH_SECRET=cadena-aleatoria-de-64-caracteres
Environment=FILES_DIR=/var/lib/luxe-grip/files
EOF
systemctl daemon-reload
systemctl restart luxe-grip-api
```

- Si no defines `AUTH_SECRET`, las sesiones se invalidan en cada reinicio o
  despliegue (habrá que volver a entrar). Definirlo evita ese efecto.
- El login limita a 8 intentos fallidos por IP cada 5 minutos.
- `index.html` es público (no contiene datos reales), pero todos los datos y
  archivos exigen sesión.
- nginx debe permitir subir archivos de hasta 12 MB. Añade en el bloque `server`:

```nginx
client_max_body_size 24m;
```

(En producción ya está aplicado en el bloque `location /api/`.)

- En el bloque `location /api/`, reenvía el esquema y la IP real para que la
  cookie salga con `Secure` y el límite de intentos sea por visitante:

```nginx
proxy_set_header X-Forwarded-Proto $scheme;
proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
```

- Después de cambiar nginx: `nginx -t && systemctl reload nginx`.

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
4. Si cambió `rust-server/`, compila el binario Rust con Cargo, actualiza `/opt/luxe-grip/api` y reinicia `luxe-grip-api`

No hay secretos en el servidor: el repositorio es público y solo se lee.

Comandos útiles (SSH como `root@5.222.54.191`):

| Comando | Qué hace |
| --- | --- |
| `luxe-grip-deploy` | Fuerza la sincronización inmediata. |
| `systemctl status luxe-grip-deploy.timer` | Estado del despliegue automático. |
| `journalctl -u luxe-grip-deploy.service -n 20` | Historial de despliegues. |
| `systemctl restart luxe-grip-api` | Reinicia la API (Rust). |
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
`rust-server/`.

- **Apps Script**: servía la aplicación web (`doGet`), exponía la API interna (`App.api`) y procesaba el webhook de Meta (`doPost`).
- **Google Sheets**: guardaba todos los datos en una hoja creada automáticamente la primera vez.
- **Google Drive**: guardaba los bocetos de los pedidos y los respaldos/exportaciones.

## Requisitos para desarrollar

- Rust estable (el backend vive en `rust-server/` y se compila con Cargo).
- Opcional: `clasp` si vas a tocar `src/`.

## Desarrollo local

El CRM necesita la API para mostrar datos reales. Sin ella arranca en modo local.

```powershell
node --experimental-sqlite server/server.js
```

Por defecto escucha en `127.0.0.1:8787` y crea la base en `server/data/crm.db`.
Entra en http://127.0.0.1:8787 con `admin` / `123` (o las credenciales que definas) y crea los colaboradores en **Usuarios**.

Variables:

| Variable | Por defecto | Uso |
| --- | --- | --- |
| `PORT`, `HOST` | `8787`, `127.0.0.1` | Puerto y bind de la API. |
| `DB_PATH` | `server/data/crm.db` | Ruta de SQLite. |
| `FILES_DIR` | carpeta `files/` junto a la base | Archivos de diseño. |
| `ADMIN_USER`, `ADMIN_PASSWORD` | `admin`, `123` | Credenciales del super usuario al crear la base. Luego se cambian en la app. |
| `ADMIN_RESET=1` | desactivado | Recuperación: reescribe la contraseña del super usuario al arrancar. |
| `AUTH_SECRET` | aleatorio por arranque | Firma de la cookie de sesión. |
| `AUTH_TTL_HOURS` | `12` | Duración de la sesión. |
| `SERVE_STATIC=1` | desactivado | Sirve `index.html` desde el mismo Node (solo desarrollo). |

Pruebas rápidas de la API:

```powershell
curl http://127.0.0.1:8787/api/health
```

## Despliegue

Cualquier push a `main` se publica solo en el servidor en menos de 2 minutos:
`index.html` al webroot y `rust-server/` a la API con reinicio del servicio.

## Estructura del proyecto

```text
.
├── index.html            # CRM (UI + lógica) que se publica en el servidor
├── server/               # Legacy Node (referencia histórica)
├─ rust-server/          # API Rust + SQLite
?   ??? main.rs           # HTTP, sesi?n, /api/rpc, /api/files, /api/health
?   ??? auth.rs           # sesiones firmadas, cookie y l?mite de intentos
?   ??? users.rs          # usuarios, contrase?as (scrypt), roles y permisos
│   ├── api.js            # lógica de negocio (pedidos, cotizaciones, envíos, archivos)
?   ??? db.rs             # esquema, migraciones y datos iniciales
?   ??? resources/        # esquema, seed, medios, gu?a y p?ginas legales
?   ??? ops/              # respaldo local y respaldo externo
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

### Asistente 3D (soldador)

El lanzador del asistente es un modelo GLB animado que se renderiza con `three.js`
(vendorizado en `rust-server/resources/media`, sin CDN) y se carga sólo después de iniciar sesión:

- `rust-server/resources/media/soldador.glb` — 20 800 triángulos, 20 huesos y los clips `Idle`, `Saludo`
  y `Pensando` (~1.4 MB). El clic reproduce `Saludo`; mientras el chat está abierto el
  soldador se queda con los brazos cruzados y el puño bajo el mentón, y al cerrar vuelve
  a `Idle`. La pose `Pensando` se resuelve con **IK de dos huesos** sobre objetivos medidos
  en el modelo de referencia (ver `tools/blender/README.md`).
- `tools/blender/` — los scripts de Blender 5.3 (rig y pesos, animaciones, exportación y
  las herramientas de medida/control de la pose) que generan ese GLB a partir del modelo
  de Tripo. Ver [tools/blender/README.md](tools/blender/README.md).
- Si no hay WebGL, el usuario está en ahorro de datos o algo falla, se muestra el botón
  redondo `IA` de siempre.

Documentación:

- [Estado del proyecto](docs/ESTADO-PROYECTO.txt) — qué está hecho y qué falta
- [Instalación](docs/INSTALAR.txt)
- [Manual de usuario](docs/manual-usuario/MANUAL-USUARIO.html)
- [Webhook opcional](extras/webhook/)

## GitHub y secretos

- `index.html` no usa secretos: habla con `/api` en el mismo dominio y pide login.
- La base de datos y los archivos viven en el servidor (`/var/lib/luxe-grip/`) y nunca se suben al repositorio.
- El super usuario se crea con variables de entorno (`ADMIN_USER`, `ADMIN_PASSWORD`, `AUTH_SECRET`), nunca en el código. Las cuentas de colaboradores y sus contraseñas viven en la base de datos.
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

## Twilio SMS y automatización de pedidos y guías

El backend Rust (`rust-server/src/api_messaging.rs`) envía SMS transaccionales con la API REST de Twilio sin depender de la aprobación de Meta.

### Configurar Twilio

1. Entra a **Ajustes → Integraciones** (o al **Centro de Integraciones**) y abre la tarjeta **Twilio · SMS transaccionales**.
2. Carga el **Account SID** (`AC…`), el **Auth Token**, y un **número emisor** en formato E.164 (`+15125550100`) o un **Messaging Service SID** (`MG…`).
3. Pulsa **Guardar Twilio**. El Auth Token queda guardado en el servidor y nunca se vuelve a mostrar; dejarlo vacío conserva el actual.
4. Opcional: escribe un número y pulsa **Enviar SMS de prueba** para validar las credenciales.

### Automatizaciones incluidas

En **Automatizaciones** aparecen dos flujos integrados y editables con el botón **Configurar**:

| Flujo | Disparador | Canales |
| --- | --- | --- |
| `AUT-GUIA` · La guía | Al generar una guía u orden de envío desde USPS | Correo con la guía en PDF adjunta + WhatsApp/Messenger/Instagram según el último canal del cliente + SMS con número de guía y enlace de rastreo |
| `AUT-PEDIDO` · Pedido confirmado | Al registrar un pedido nuevo | SMS de confirmación al cliente |

- Los envíos usan el teléfono/correo de la cuenta y la última conversación del cliente en la bandeja (WhatsApp, Messenger o Instagram). Si Meta aún no está aprobado o faltan tokens, ese canal queda registrado como pendiente/sin configurar sin bloquear el correo ni el SMS.
- El correo usa la plantilla `guia_generada` y el PDF que genera `rust-server/src/guide_pdf.rs`.
- Cada SMS se registra en `sms_messages` con clave única por pedido/guía para evitar duplicados; las plantillas SMS se editan desde la configuración de cada automatización (variables `{{contacto}}`, `{{cliente}}`, `{{numero}}`, `{{guia}}`, `{{serie}}`, `{{transportista}}`, `{{tracking}}`, `{{marca}}`; en pedidos también `{{producto}}` y `{{total}}`).
- La actividad reciente de canales se ve en **Automatizaciones** y en la tarjeta de Twilio.
- Para pruebas locales, la variable `TWILIO_API_BASE` permite apuntar a un mock HTTP; en producción usa `https://api.twilio.com`.
