# Publicación de la app en Meta — Luxe Grip CRM

**Documento operativo** · Última actualización: 10 de diciembre de 2026
Responsable técnico: equipo de Luxe Grip CRM · Responsable de negocio: Luxe Grip and Cattle Brand

---

## 1. Qué es "la app" (y qué no es)

Cuando Meta habla de *la app*, no habla del CRM. Son dos cosas distintas y conviene no confundirlas:

| Concepto | Qué es | Dónde vive |
|---|---|---|
| **La app de Meta** | El contenedor de credenciales que Meta revisa y publica. Es lo que se somete a revisión. | developers.facebook.com |
| **El CRM** | El software de Luxe Grip que recibe los mensajes y los muestra al equipo. | https://crmluxegrip.online |

### 1.1 Datos de identificación de la app que va a producción

| Dato | Valor |
|---|---|
| Nombre visible | `Sebastian's App` |
| App ID | `1735491304951595` |
| Portafolio de negocio (Business ID) | `249421070186290` |
| Casos de uso activos | WhatsApp Cloud API · Messenger from Meta |
| Estado actual | **Sin publicar** (modo desarrollo) |
| URL del panel | https://developers.facebook.com/apps/1735491304951595/ |

### 1.2 Activos conectados a esa app

| Activo | Identificador | Uso |
|---|---|---|
| Página de Facebook | `Camellemos` — ID `1117879081412477` | Recibe y responde mensajes de clientes (canal principal) |
| Número de WhatsApp | `+1 555-149-2312` — Phone ID `1555358840991668` | Canal de WhatsApp Cloud API (ya operativo) |
| Webhook | `https://crmluxegrip.online/api/webhooks/meta` | Recibe todos los eventos de Meta |
| Páginas autorizadas | 6 páginas del portafolio | Solo `Camellemos` es la principal del CRM |

> **El Verify Token y el App Secret NO se escriben en este documento.** Viven en dos lugares y solo ahí:
> CRM → *Ajustes → Mensajería Meta*, y Meta → *Configuración de la app → Básica*.

### 1.3 Qué app NO se debe usar

| App | ID | Estado | Por qué no |
|---|---|---|---|
| `Sebastian's App - Test1` | `1189770800269374` | Descartada | Se usó al inicio para pruebas. Tiene su **propio** App Secret (no sirve para la app principal) y su lista de suscripciones no es consultable. Todo debe quedar en la app principal. |

---

## 2. Por qué hay que publicar

En modo desarrollo Meta **solo entrega eventos de personas que tienen un rol en la app** (administrador, desarrollador o evaluador). Por eso hoy solo el propio equipo puede escribir a la página y ver el mensaje en el CRM.

| Estado de la app | Quién puede escribir a la página y llegar al CRM |
|---|---|
| Sin publicar (hoy) | Solo personas con rol en la app |
| Publicada + acceso avanzado de `pages_messaging` | Cualquier persona |

El webhook, el token de página y la suscripción **ya funcionan** (verificado el 10-dic: mensaje entrante y respuesta saliente reales). Lo único que falta es el permiso.

---

## 3. Requisitos para publicar

### 3.1 Configuración básica de la app

| # | Campo | Valor a usar | Estado |
|---|---|---|---|
| 1 | URL de la política de privacidad | `https://crmluxegrip.online/api/privacidad` | ⬜ Pendiente de pegar |
| 2 | Eliminación de datos de usuario | `https://crmluxegrip.online/api/eliminacion-de-datos` | ⬜ Pendiente de pegar |
| 3 | Dominios de la app | `crmluxegrip.online` | ⬜ Pendiente |
| 4 | Ícono de la app | `assets/app-icon-1024.png` (1024×1024, PNG) | ✅ Creado / ⬜ Subir |
| 5 | Categoría | `Mensajes` (ya seleccionada) | ✅ |
| 6 | Correo de contacto | `shoyosb@gmail.com` | ✅ |
| 7 | Plataforma (Nombre / Correo / Dirección postal / País) | **Dirección real del negocio** | ⬜ Pendiente |

> Las páginas 1 y 2 están publicadas y verificadas (HTTP 200) desde el 10-dic.

### 3.2 Verificación de dominio

Meta exige demostrar que el dominio es tuyo. Dos caminos:

1. **Meta-etiqueta (recomendado).** Meta entrega una línea así:
   `<meta name="facebook-domain-verification" content="xxxxxxxxxxxxxxxxxxxxxx" />`
   Se pega dentro del `<head>` de `index.html`, se despliega (automático en ~2 min) y se pulsa *Verificar*.
2. **Registro DNS TXT** en el proveedor del dominio, con el valor que Meta indique.

### 3.3 Verificación de negocio

| Documento aceptado (basta uno) | Notas |
|---|---|
| EIN / número fiscal de la empresa | El nombre debe coincidir con el legal |
| Registro mercantil / certificado de constitución | |
| Recibo de servicios a nombre de la empresa | Debe mostrar nombre y dirección |
| Extracto bancario empresarial | |

- Se hace en **Meta Business Suite → Configuración del negocio → Verificación**.
- Tiempo típico: **2 a 5 días hábiles**.
- Es sobre la empresa, no sobre el software.

### 3.4 Revisión de la app (permiso `pages_messaging`)

- Se pide el **acceso avanzado** del permiso `pages_messaging`, en un solo envío (no separar permisos).
- Límites de Meta: máximo **3 envíos en curso** y **15 envíos por cada 30 días** por cuenta de desarrollador.
- Tiempo típico: **3 a 7 días hábiles**. Cada rechazo reinicia la espera.
- Ver sección 4 para el video y sección 5 para los textos.

### 3.5 Publicar

Cuando el permiso quede aprobado: panel de la app → **Publicar** → pasar de *En desarrollo* a *En vivo*. Es inmediato.

---

## 4. El video de la revisión

Es la causa número uno de rechazo, así que va detallado.

### 4.1 Requisitos técnicos

| Requisito | Detalle |
|---|---|
| Duración | 60 a 90 segundos. Si se alarga, se pierde al revisor |
| Formato | MP4 o MOV, 720p o más, audio opcional pero recomendable |
| Pantalla | Completa y legible: sin ventanas personales, correos, WhatsApp privados ni pestañas ajenas |
| Cortes | **Sin cortes ni acelerado**: una sola toma continua |
| Idioma | Puede ser en español; si puedes, añade subtítulos en inglés |
| Qué debe verse | La barra de direcciones del CRM (`crmluxegrip.online`) para que el revisor ubique la app |

### 4.2 Qué debe mostrar (contenido obligatorio)

1. La **página de Facebook** real (`Camellemos`) y a una persona escribiéndole.
2. El mensaje **apareciendo en el CRM**, en la pantalla *Conversaciones*.
3. Una **respuesta escrita y enviada desde el CRM**, con el aviso de envío correcto.
4. La respuesta **llegando de vuelta** a Messenger.
5. *(Opcional pero suma)* La pantalla *Ajustes → Mensajería Meta* con la conexión en verde.

### 4.3 Qué NO debe aparecer

- Datos de otros clientes, conversaciones ajenas o información personal de terceros.
- Contraseñas, tokens, el App Secret o el Verify Token visibles en pantalla.
- Mensajes masivos, promociones o envíos a personas que no escribieron primero.
- Otras apps de Meta, otras páginas u otras cuentas del portafolio.

### 4.4 Preparación antes de grabar

- [ ] Cerrar pestañas, notificaciones y mensajes privados (modo "no molestar").
- [ ] Tener a mano **dos cuentas**: la cuenta administradora (para el CRM) y **otra cuenta** para escribir a la página.
- [ ] Dejar la página `Camellemos` abierta en el navegador.
- [ ] Dejar el CRM abierto en `#/chats` con la sesión iniciada.
- [ ] Resolución 1080p o superior; zoom del navegador al 100 %.
- [ ] Ensayar una vez completa antes de grabar en serio.

### 4.5 Guion paso a paso

| Tiempo | Acción en pantalla | Qué debe verse | Qué decir (opcional) |
|---|---|---|---|
| 0:00–0:05 | Abrir el perfil de la página **Camellemos** en Facebook | Nombre de la página y botón **Enviar mensaje** | "Esta es la página de la empresa." |
| 0:05–0:15 | Desde **otra cuenta**, pulsar *Enviar mensaje* y escribir: *"Hola, quiero saber el precio de un cinturón personalizado"* | El mensaje enviado en Messenger | "Un cliente escribe a la página." |
| 0:15–0:25 | Cambiar al CRM → **Conversaciones** | El hilo nuevo con el mensaje y el contador de no leídos | "El mensaje llega al CRM de la empresa en segundos." |
| 0:25–0:35 | Abrir el hilo | Nombre del contacto, canal **Messenger**, el texto recibido | "Aquí lo ve el equipo." |
| 0:35–0:50 | Escribir la respuesta y pulsar **Enviar** | Aviso verde *"Mensaje enviado por Messenger"* | "Respondemos desde el CRM." |
| 0:50–1:05 | Volver a Messenger (cuenta del cliente) | La respuesta llegando | "La respuesta llega al cliente." |
| 1:05–1:20 | Ir a *Ajustes → Mensajería Meta* → **Probar conexión real** | Los checks en verde | "La conexión está verificada." |
| 1:20–1:30 | Volver a Conversaciones y mostrar el hilo completo | Conversación con ida y vuelta | "Ese es todo el flujo: recibir y responder." |

### 4.6 Errores que provocan rechazo

| Error | Cómo evitarlo |
|---|---|
| El revisor no puede reproducir el flujo | Graba con una cuenta **sin rol** en la app, o explica en el texto que la app aún no está publicada |
| El video no muestra el mensaje entrando | Empieza siempre por el lado del cliente |
| No se ve la URL del CRM | No recortes la barra de direcciones |
| Se ven datos de terceros | Usa un cliente de prueba con nombre ficticio |
| Solo se muestra el panel de Meta y no el producto | El 80 % del video debe ser el flujo real de mensajes |

---

## 5. Textos para el formulario de revisión

### 5.1 Justificación del permiso `pages_messaging`

```
Luxe Grip CRM is the internal customer-service tool of Luxe Grip and Cattle Brand,
a small leather goods and cattle brand business. We use pages_messaging only to
answer people who message our own Facebook Page (Camellemos). When a customer
writes to our Page, Meta sends the event to our webhook at
https://crmluxegrip.online/api/webhooks/meta and our support staff replies from our
own dashboard.

We never start conversations, never send promotional or bulk messages, and we only
reply inside the 24-hour customer service window. Messages are stored in our own
database for up to 24 months; customers can request deletion at
https://crmluxegrip.online/api/eliminacion-de-datos. The permission is used only by
our own staff, the app is not offered to third parties, and we do not sell data.
```

### 5.2 Instrucciones para probar (campo "How can we test it")

```
1. Open https://crmluxegrip.online and log in with the test credentials provided in
   the submission form (read-only access to the Conversations screen).
2. From a different Facebook account, send a message to our Page "Camellemos"
   (https://www.facebook.com/1117879081412477).
3. The message appears in the CRM under "Conversaciones" within seconds.
4. Reply from the CRM; the reply is delivered to the Messenger thread.
5. Ajustes > Mensajeria Meta > "Probar conexion real" shows the page, the token and
   the webhook status.
```

### 5.3 Política de privacidad y borrado de datos

| Recurso | URL |
|---|---|
| Política de privacidad | `https://crmluxegrip.online/api/privacidad` |
| Eliminación de datos | `https://crmluxegrip.online/api/eliminacion-de-datos` |

---

## 6. Reglas de uso para no tener problemas con Meta

Estas son las que provocan bloqueos o pérdida del permiso después de aprobado:

1. **Nunca iniciar la conversación.** Solo se responde a quien escribió primero.
2. **Respetar la ventana de 24 h.** Fuera de ese plazo Meta solo admite plantillas aprobadas.
3. **Sin envíos masivos ni promociones** por Messenger a personas que no dieron su consentimiento.
4. **Respetar la solicitud de baja**: si alguien pide no recibir más mensajes, se cierra el hilo y no se vuelve a escribir.
5. **Automatizaciones solo reactivas**: que respondan a mensajes entrantes, nunca que inicien.
6. **No cambiar** el nombre de la app ni el ícono después de publicada sin motivo justificado.
7. **Mantener la política de privacidad** publicada y coherente con lo que se hace con los datos.
8. **No compartir tokens ni el App Secret** por correo, chat o capturas.

---

## 7. Después de la aprobación (checklist)

- [ ] Pasar la app a **En vivo**.
- [ ] Volver a correr **Probar conexión real** en el CRM (debe seguir en verde).
- [ ] Pedir a alguien **sin rol** en la app que escriba a la página y confirmar que llega.
- [ ] Revisar la suscripción de la página: `messages`, `messaging_postbacks`, `message_deliveries`, `message_reads`, `message_reactions`, `message_echoes`.
- [ ] Revisar que el límite diario del CRM siga por debajo de las cuotas de Meta.
- [ ] Rotar el App Secret que se compartió durante la configuración.
- [ ] Cambiar la contraseña temporal del administrador del CRM.

---

## 8. Anexo · Cómo verificar el estado sin entrar al panel

Todos los datos de la app se pueden consultar con el App Token (`APP_ID|APP_SECRET`):

```bash
# Webhook suscrito a nivel de app
curl "https://graph.facebook.com/v21.0/1735491304951595/subscriptions?access_token=APP_ID|APP_SECRET"

# Datos de la app (privacy_policy_url, app_domains, category)
curl "https://graph.facebook.com/v21.0/1735491304951595?fields=id,name,privacy_policy_url,terms_of_service_url,category,app_domains&access_token=APP_ID|APP_SECRET"

# El token de página: validez, app a la que pertenece, permisos y expiración
curl "https://graph.facebook.com/v21.0/debug_token?input_token=PAGE_TOKEN&access_token=APP_ID|APP_SECRET"
```

Y desde el propio CRM (Ajustes → Mensajería Meta → **Probar conexión real**) se valida: token de página, página, webhook de la página y el webhook de la app.

---

### Resumen del estado

| Bloque | Estado |
|---|---|
| Webhook verificado por Meta | ✅ |
| Página Camellemos suscrita (8 campos) | ✅ |
| Page Token válido y sin expiración | ✅ |
| Mensajes entrantes y respuestas salientes | ✅ probado |
| WhatsApp operativo | ✅ |
| Páginas legales públicas | ✅ |
| Ícono 1024×1024 | ✅ creado |
| Configuración básica (URLs, dominio, ícono) | ⬜ pegar y guardar |
| Verificación de dominio | ⬜ |
| Verificación de negocio | ⬜ documentos |
| Revisión del permiso + video | ⬜ |
| Publicar (En vivo) | ⬜ |
