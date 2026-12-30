CREATE TABLE settings (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

CREATE TABLE users (
  id            TEXT PRIMARY KEY,
  usuario       TEXT NOT NULL UNIQUE COLLATE NOCASE,
  nombre        TEXT NOT NULL DEFAULT '',
  rol           TEXT NOT NULL DEFAULT 'lectura',
  password_hash TEXT NOT NULL,
  activo        INTEGER NOT NULL DEFAULT 1,
  permisos      TEXT NOT NULL DEFAULT '{}',
  debe_cambiar  INTEGER NOT NULL DEFAULT 0,
  tema          TEXT NOT NULL DEFAULT '',
  avatar        TEXT NOT NULL DEFAULT '',
  creado        TEXT NOT NULL,
  actualizado   TEXT NOT NULL,
  ultimo_acceso TEXT NOT NULL DEFAULT ''
, email TEXT NOT NULL DEFAULT '');

CREATE TABLE accounts (
  id         TEXT PRIMARY KEY,
  nombre     TEXT NOT NULL,
  industria  TEXT DEFAULT '',
  tamano     TEXT DEFAULT '',
  direccion  TEXT DEFAULT '',
  ciudad     TEXT DEFAULT '',
  estado     TEXT DEFAULT '',
  zip        TEXT DEFAULT '',
  contacto   TEXT DEFAULT '',
  telefono   TEXT DEFAULT '',
  salud      INTEGER DEFAULT 0,
  arr        REAL DEFAULT 0,
  riesgo     TEXT DEFAULT '',
  owner      TEXT DEFAULT '',
  owner_id   TEXT DEFAULT '',
  created_at TEXT NOT NULL
, is_demo INTEGER NOT NULL DEFAULT 0, tax_id TEXT NOT NULL DEFAULT '', email TEXT NOT NULL DEFAULT '', tipo TEXT NOT NULL DEFAULT 'empresa', tags TEXT NOT NULL DEFAULT '', notas TEXT NOT NULL DEFAULT '', ubicacion_estimada INTEGER NOT NULL DEFAULT 0);

CREATE TABLE custom_orders (
  id               TEXT PRIMARY KEY,
  numero           TEXT NOT NULL,
  account_id       TEXT DEFAULT '',
  cuenta           TEXT NOT NULL,
  contacto         TEXT DEFAULT '',
  telefono         TEXT DEFAULT '',
  producto         TEXT NOT NULL,
  material         TEXT NOT NULL,
  detalle          TEXT DEFAULT '',
  cantidad         INTEGER NOT NULL DEFAULT 1,
  precio           REAL NOT NULL DEFAULT 0,
  anticipo         REAL NOT NULL DEFAULT 0,
  estado           TEXT NOT NULL DEFAULT 'Recibido',
  prioridad        TEXT NOT NULL DEFAULT 'Normal',
  fecha_compromiso TEXT DEFAULT '',
  imagen           TEXT DEFAULT '',
  boceto           TEXT DEFAULT '',
  notas            TEXT DEFAULT '',
  origen           TEXT DEFAULT 'Manual',
  is_demo          INTEGER NOT NULL DEFAULT 0,
  created_at       TEXT NOT NULL,
  updated_at       TEXT NOT NULL
, precio_total REAL NOT NULL DEFAULT 0, codigo_excel TEXT NOT NULL DEFAULT '', fecha_venta TEXT NOT NULL DEFAULT '', costo_productos REAL NOT NULL DEFAULT 0, costo_envio REAL NOT NULL DEFAULT 0, otros_costos REAL NOT NULL DEFAULT 0, proveedor TEXT NOT NULL DEFAULT '', fecha_enviada_fabricar TEXT NOT NULL DEFAULT '', fecha_estimada TEXT NOT NULL DEFAULT '', fecha_listo TEXT NOT NULL DEFAULT '', fecha_envio TEXT NOT NULL DEFAULT '', fecha_entrega TEXT NOT NULL DEFAULT '', estado_produccion TEXT NOT NULL DEFAULT '', tracking_ups TEXT NOT NULL DEFAULT '', observaciones_produccion TEXT NOT NULL DEFAULT '');

CREATE TABLE shipments (
  id            TEXT PRIMARY KEY,
  numero        TEXT NOT NULL,
  account_id    TEXT DEFAULT '',
  cuenta        TEXT DEFAULT '',
  contacto      TEXT DEFAULT '',
  direccion     TEXT DEFAULT '',
  ciudad        TEXT DEFAULT '',
  estado_geo    TEXT DEFAULT '',
  zip           TEXT DEFAULT '',
  transportista TEXT DEFAULT '',
  servicio      TEXT DEFAULT '',
  guia          TEXT DEFAULT '',
  estado        TEXT DEFAULT 'En tránsito',
  items         TEXT DEFAULT '',
  peso          TEXT DEFAULT '',
  destino       TEXT DEFAULT '',
  eta           TEXT DEFAULT '',
  valor         REAL DEFAULT 0,
  is_demo       INTEGER NOT NULL DEFAULT 0,
  created_at    TEXT NOT NULL
, order_ids TEXT NOT NULL DEFAULT '', serie TEXT NOT NULL DEFAULT '', bodega_id TEXT NOT NULL DEFAULT '', bultos INTEGER NOT NULL DEFAULT 1, valor_declarado REAL NOT NULL DEFAULT 0, costo REAL NOT NULL DEFAULT 0, notas TEXT NOT NULL DEFAULT '', anulada INTEGER NOT NULL DEFAULT 0, reimpresiones INTEGER NOT NULL DEFAULT 0, tracking_estado TEXT NOT NULL DEFAULT '', tracking_actualizado TEXT NOT NULL DEFAULT '', tracking_error TEXT NOT NULL DEFAULT '');

CREATE TABLE shipment_events (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  shipment_id TEXT NOT NULL REFERENCES shipments(id) ON DELETE CASCADE,
  titulo      TEXT DEFAULT '',
  detalle     TEXT DEFAULT '',
  fecha       TEXT NOT NULL
);

CREATE TABLE quotes (
  id         TEXT PRIMARY KEY,
  numero     TEXT NOT NULL,
  cuenta     TEXT NOT NULL,
  account_id TEXT DEFAULT '',
  estado     TEXT NOT NULL DEFAULT 'borrador',
  descuento  REAL NOT NULL DEFAULT 0,
  envio      REAL NOT NULL DEFAULT 0,
  moneda     TEXT NOT NULL DEFAULT 'USD',
  validez    TEXT DEFAULT '',
  firmante   TEXT DEFAULT '',
  email_cliente TEXT NOT NULL DEFAULT '',
  enviada_at    TEXT NOT NULL DEFAULT '',
  is_demo    INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE quote_items (
  id       TEXT PRIMARY KEY,
  quote_id TEXT NOT NULL REFERENCES quotes(id) ON DELETE CASCADE,
  order_id TEXT DEFAULT '',
  concepto TEXT DEFAULT '',
  detalle  TEXT DEFAULT '',
  cantidad REAL NOT NULL DEFAULT 1,
  unidad   TEXT DEFAULT 'pieza',
  precio   REAL NOT NULL DEFAULT 0,
  orden    INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE order_files (
  id         TEXT PRIMARY KEY,
  order_id   TEXT NOT NULL REFERENCES custom_orders(id) ON DELETE CASCADE,
  nombre     TEXT NOT NULL,
  mime       TEXT NOT NULL,
  ext        TEXT NOT NULL,
  bytes      INTEGER NOT NULL,
  created_at TEXT NOT NULL
);

CREATE TABLE app_state (
  key        TEXT PRIMARY KEY,
  value      TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE attachments (
  id         TEXT PRIMARY KEY,
  scope      TEXT NOT NULL DEFAULT 'ai',
  ref_id     TEXT DEFAULT '',
  nombre     TEXT NOT NULL,
  mime       TEXT NOT NULL,
  ext        TEXT NOT NULL,
  bytes      INTEGER NOT NULL,
  kind       TEXT NOT NULL DEFAULT 'documento',
  extracted  TEXT DEFAULT '',
  created_at TEXT NOT NULL
);

CREATE TABLE webhook_events (
  id           INTEGER PRIMARY KEY AUTOINCREMENT,
  source       TEXT NOT NULL DEFAULT 'meta',
  object_type  TEXT NOT NULL DEFAULT '',
  kind         TEXT NOT NULL DEFAULT '',
  summary      TEXT NOT NULL DEFAULT '',
  payload      TEXT NOT NULL DEFAULT '',
  signature_ok INTEGER NOT NULL DEFAULT 0,
  simulado     INTEGER NOT NULL DEFAULT 0,
  remote_ip    TEXT NOT NULL DEFAULT '',
  received_at  TEXT NOT NULL
);

CREATE TABLE emails (
  id         TEXT PRIMARY KEY,
  para       TEXT NOT NULL DEFAULT '',
  cc         TEXT NOT NULL DEFAULT '',
  contacto   TEXT NOT NULL DEFAULT '',
  cuenta     TEXT NOT NULL DEFAULT '',
  account_id TEXT NOT NULL DEFAULT '',
  asunto     TEXT NOT NULL DEFAULT '',
  cuerpo     TEXT NOT NULL DEFAULT '',
  estado     TEXT NOT NULL DEFAULT 'borrador',
  origen     TEXT NOT NULL DEFAULT 'manual',
  secuencia  TEXT NOT NULL DEFAULT '',
  paso       TEXT NOT NULL DEFAULT '',
  adjuntos   TEXT NOT NULL DEFAULT '',
  error      TEXT NOT NULL DEFAULT '',
  message_id TEXT NOT NULL DEFAULT '',
  creado     TEXT NOT NULL,
  enviado_at TEXT NOT NULL DEFAULT ''
);

CREATE TABLE warehouses (
  id          TEXT PRIMARY KEY,
  nombre      TEXT NOT NULL,
  prefijo     TEXT NOT NULL DEFAULT 'LG',
  direccion   TEXT NOT NULL DEFAULT '',
  ciudad      TEXT NOT NULL DEFAULT '',
  estado      TEXT NOT NULL DEFAULT '',
  zip         TEXT NOT NULL DEFAULT '',
  telefono    TEXT NOT NULL DEFAULT '',
  email       TEXT NOT NULL DEFAULT '',
  contacto    TEXT NOT NULL DEFAULT '',
  horario     TEXT NOT NULL DEFAULT '',
  capacidad   INTEGER NOT NULL DEFAULT 0,
  activa      INTEGER NOT NULL DEFAULT 1,
  created_at  TEXT NOT NULL,
  updated_at  TEXT NOT NULL
);

CREATE TABLE warehouse_locations (
  id           TEXT PRIMARY KEY,
  warehouse_id TEXT NOT NULL REFERENCES warehouses(id) ON DELETE CASCADE,
  zona         TEXT NOT NULL DEFAULT '',
  rack         TEXT NOT NULL DEFAULT '',
  nivel        TEXT NOT NULL DEFAULT '',
  etiqueta     TEXT NOT NULL DEFAULT '',
  capacidad    INTEGER NOT NULL DEFAULT 0,
  created_at   TEXT NOT NULL
);

CREATE TABLE shipment_counters (
  prefijo TEXT PRIMARY KEY,
  ultimo  INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE shipment_history (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  shipment_id TEXT NOT NULL REFERENCES shipments(id) ON DELETE CASCADE,
  estado      TEXT NOT NULL DEFAULT '',
  anterior    TEXT NOT NULL DEFAULT '',
  nota        TEXT NOT NULL DEFAULT '',
  actor       TEXT NOT NULL DEFAULT '',
  ts          TEXT NOT NULL
);

CREATE TABLE tracking_events (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  shipment_id TEXT NOT NULL REFERENCES shipments(id) ON DELETE CASCADE,
  hash        TEXT NOT NULL,
  estado      TEXT NOT NULL DEFAULT '',
  descripcion TEXT NOT NULL DEFAULT '',
  ubicacion   TEXT NOT NULL DEFAULT '',
  ocurrido    TEXT NOT NULL DEFAULT '',
  fuente      TEXT NOT NULL DEFAULT 'usps',
  created_at  TEXT NOT NULL,
  UNIQUE(shipment_id, hash)
);

CREATE TABLE tracking_queries (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  shipment_id TEXT NOT NULL DEFAULT '',
  guia        TEXT NOT NULL DEFAULT '',
  ok          INTEGER NOT NULL DEFAULT 0,
  modo        TEXT NOT NULL DEFAULT '',
  mensaje     TEXT NOT NULL DEFAULT '',
  ts          TEXT NOT NULL
);

CREATE TABLE audit_log (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  actor_id   TEXT NOT NULL DEFAULT '',
  actor      TEXT NOT NULL DEFAULT '',
  accion     TEXT NOT NULL,
  entidad    TEXT NOT NULL,
  entidad_id TEXT NOT NULL DEFAULT '',
  detalle    TEXT NOT NULL DEFAULT '',
  ts         TEXT NOT NULL
);

CREATE TABLE email_templates (
  key        TEXT PRIMARY KEY,
  nombre     TEXT NOT NULL,
  asunto_es  TEXT NOT NULL DEFAULT '',
  asunto_en  TEXT NOT NULL DEFAULT '',
  cuerpo_es  TEXT NOT NULL DEFAULT '',
  cuerpo_en  TEXT NOT NULL DEFAULT '',
  activo     INTEGER NOT NULL DEFAULT 1,
  updated_at TEXT NOT NULL
);

CREATE TABLE email_events (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  plantilla  TEXT NOT NULL,
  ref_id     TEXT NOT NULL DEFAULT '',
  ref_key    TEXT NOT NULL,
  para       TEXT NOT NULL DEFAULT '',
  estado     TEXT NOT NULL DEFAULT '',
  mensaje    TEXT NOT NULL DEFAULT '',
  ts         TEXT NOT NULL
);

CREATE TABLE import_jobs (
  id         TEXT PRIMARY KEY,
  tipo       TEXT NOT NULL,
  total      INTEGER NOT NULL DEFAULT 0,
  creados    INTEGER NOT NULL DEFAULT 0,
  rechazados INTEGER NOT NULL DEFAULT 0,
  detalle    TEXT NOT NULL DEFAULT '',
  actor      TEXT NOT NULL DEFAULT '',
  created_at TEXT NOT NULL
);

CREATE TABLE account_addresses (
  id            TEXT PRIMARY KEY,
  account_id    TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  tipo          TEXT NOT NULL DEFAULT 'envio',
  etiqueta      TEXT NOT NULL DEFAULT '',
  linea1        TEXT NOT NULL DEFAULT '',
  linea2        TEXT NOT NULL DEFAULT '',
  ciudad        TEXT NOT NULL DEFAULT '',
  estado        TEXT NOT NULL DEFAULT '',
  zip           TEXT NOT NULL DEFAULT '',
  pais          TEXT NOT NULL DEFAULT 'Estados Unidos',
  predeterminada INTEGER NOT NULL DEFAULT 0,
  created_at    TEXT NOT NULL
);

CREATE TABLE password_resets (
  token_hash TEXT PRIMARY KEY,
  user_id    TEXT NOT NULL,
  expira     TEXT NOT NULL,
  usado      INTEGER NOT NULL DEFAULT 0,
  creado     TEXT NOT NULL
);

CREATE TABLE meta_leads (
  id            TEXT PRIMARY KEY,
  leadgen_id    TEXT NOT NULL,
  form_id       TEXT NOT NULL DEFAULT '',
  form_name     TEXT NOT NULL DEFAULT '',
  campaign_id   TEXT NOT NULL DEFAULT '',
  campaign_name TEXT NOT NULL DEFAULT '',
  ad_id         TEXT NOT NULL DEFAULT '',
  ad_name       TEXT NOT NULL DEFAULT '',
  nombre        TEXT NOT NULL DEFAULT '',
  email         TEXT NOT NULL DEFAULT '',
  telefono      TEXT NOT NULL DEFAULT '',
  ciudad        TEXT NOT NULL DEFAULT '',
  estado_geo    TEXT NOT NULL DEFAULT '',
  zip           TEXT NOT NULL DEFAULT '',
  owner         TEXT NOT NULL DEFAULT '',
  deal_id       TEXT NOT NULL DEFAULT '',
  estado        TEXT NOT NULL DEFAULT 'nuevo',
  raw           TEXT NOT NULL DEFAULT '',
  origen        TEXT NOT NULL DEFAULT 'lead_ads',
  is_demo       INTEGER NOT NULL DEFAULT 0,
  created_at    TEXT NOT NULL
);

CREATE TABLE wa_templates (
  key        TEXT PRIMARY KEY,
  nombre     TEXT NOT NULL,
  idioma     TEXT NOT NULL DEFAULT 'es',
  categoria  TEXT NOT NULL DEFAULT 'UTILITY',
  cuerpo     TEXT NOT NULL DEFAULT '',
  estado     TEXT NOT NULL DEFAULT 'borrador',
  updated_at TEXT NOT NULL
);

CREATE TABLE wa_outbox (
  id        INTEGER PRIMARY KEY AUTOINCREMENT,
  idem_key  TEXT NOT NULL,
  telefono  TEXT NOT NULL DEFAULT '',
  plantilla TEXT NOT NULL DEFAULT '',
  vars      TEXT NOT NULL DEFAULT '',
  estado    TEXT NOT NULL DEFAULT '',
  intentos  INTEGER NOT NULL DEFAULT 0,
  mensaje   TEXT NOT NULL DEFAULT '',
  ts        TEXT NOT NULL
);

CREATE TABLE order_payments (
  id             TEXT PRIMARY KEY,
  order_id       TEXT NOT NULL DEFAULT '',
  fecha_pago     TEXT NOT NULL DEFAULT '',
  monto          REAL NOT NULL DEFAULT 0,
  metodo         TEXT NOT NULL DEFAULT '',
  referencia     TEXT NOT NULL DEFAULT '',
  registrado_por TEXT NOT NULL DEFAULT '',
  nota           TEXT NOT NULL DEFAULT '',
  is_demo        INTEGER NOT NULL DEFAULT 0,
  created_at     TEXT NOT NULL
);

CREATE TABLE expenses (
  id            TEXT PRIMARY KEY,
  fecha         TEXT NOT NULL DEFAULT '',
  categoria     TEXT NOT NULL DEFAULT '',
  concepto      TEXT NOT NULL DEFAULT '',
  valor         REAL NOT NULL DEFAULT 0,
  metodo        TEXT NOT NULL DEFAULT '',
  proveedor     TEXT NOT NULL DEFAULT '',
  order_id      TEXT NOT NULL DEFAULT '',
  observaciones TEXT NOT NULL DEFAULT '',
  is_demo       INTEGER NOT NULL DEFAULT 0,
  created_at    TEXT NOT NULL
);

CREATE TABLE account_ai_analysis (
  account_id      TEXT PRIMARY KEY,
  contenido       TEXT NOT NULL DEFAULT '',
  modelo          TEXT NOT NULL DEFAULT '',
  generado_con_ia INTEGER NOT NULL DEFAULT 0,
  actualizado_at  TEXT NOT NULL,
  is_demo         INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE ai_audit (
  id       INTEGER PRIMARY KEY AUTOINCREMENT,
  proposito TEXT NOT NULL,
  proveedor TEXT NOT NULL DEFAULT '',
  modelo    TEXT NOT NULL DEFAULT '',
  ok        INTEGER NOT NULL DEFAULT 0,
  tokens    INTEGER NOT NULL DEFAULT 0,
  ms        INTEGER NOT NULL DEFAULT 0,
  actor     TEXT NOT NULL DEFAULT '',
  detalle   TEXT NOT NULL DEFAULT '',
  ts        TEXT NOT NULL
);

CREATE INDEX idx_orders_estado ON custom_orders(estado);
CREATE INDEX idx_events_shipment ON shipment_events(shipment_id);
CREATE INDEX idx_items_quote ON quote_items(quote_id);
CREATE INDEX idx_files_order ON order_files(order_id);
CREATE INDEX idx_attach_ref ON attachments(ref_id);
CREATE INDEX idx_webhook_received ON webhook_events(received_at);
CREATE INDEX idx_emails_creado ON emails(creado);
CREATE INDEX idx_emails_estado ON emails(estado);
CREATE INDEX idx_loc_warehouse ON warehouse_locations(warehouse_id);
CREATE INDEX idx_history_shipment ON shipment_history(shipment_id);
CREATE INDEX idx_tracking_shipment ON tracking_events(shipment_id);
CREATE INDEX idx_tracking_queries_ts ON tracking_queries(ts);
CREATE INDEX idx_audit_ts ON audit_log(ts);
CREATE INDEX idx_audit_entity ON audit_log(entidad);
CREATE UNIQUE INDEX idx_email_event_key ON email_events(ref_key);
CREATE INDEX idx_email_event_ts ON email_events(ts);
CREATE INDEX idx_addr_account ON account_addresses(account_id);
CREATE UNIQUE INDEX idx_meta_lead ON meta_leads(leadgen_id);
CREATE INDEX idx_meta_lead_campaign ON meta_leads(campaign_name);
CREATE UNIQUE INDEX idx_wa_outbox_key ON wa_outbox(idem_key);
CREATE INDEX idx_payments_order ON order_payments(order_id);
CREATE INDEX idx_payments_demo ON order_payments(is_demo);
CREATE INDEX idx_expenses_demo_fecha ON expenses(is_demo, fecha);
CREATE INDEX idx_ai_audit_ts ON ai_audit(ts);

CREATE TABLE IF NOT EXISTS sms_messages (id TEXT PRIMARY KEY, ref_key TEXT NOT NULL UNIQUE, flujo TEXT NOT NULL DEFAULT '', ref_type TEXT NOT NULL DEFAULT '', ref_id TEXT NOT NULL DEFAULT '', telefono TEXT NOT NULL DEFAULT '', remitente TEXT NOT NULL DEFAULT '', cuerpo TEXT NOT NULL DEFAULT '', estado TEXT NOT NULL DEFAULT 'pendiente', proveedor TEXT NOT NULL DEFAULT 'twilio', twilio_sid TEXT NOT NULL DEFAULT '', twilio_estado TEXT NOT NULL DEFAULT '', error TEXT NOT NULL DEFAULT '', creado TEXT NOT NULL, enviado_at TEXT NOT NULL DEFAULT '');
CREATE INDEX IF NOT EXISTS idx_sms_creado ON sms_messages(creado);
CREATE TABLE IF NOT EXISTS automation_events (id INTEGER PRIMARY KEY AUTOINCREMENT, flujo TEXT NOT NULL DEFAULT '', ref_type TEXT NOT NULL DEFAULT '', ref_id TEXT NOT NULL DEFAULT '', canal TEXT NOT NULL DEFAULT '', destinatario TEXT NOT NULL DEFAULT '', estado TEXT NOT NULL DEFAULT '', detalle TEXT NOT NULL DEFAULT '', ts TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS automation_runs (id INTEGER PRIMARY KEY AUTOINCREMENT, flujo TEXT NOT NULL, ref_type TEXT NOT NULL DEFAULT '', ref_id TEXT NOT NULL DEFAULT '', estado TEXT NOT NULL DEFAULT '', resumen TEXT NOT NULL DEFAULT '', detalle TEXT NOT NULL DEFAULT '', ts TEXT NOT NULL);
