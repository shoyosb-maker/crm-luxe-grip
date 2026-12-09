'use strict';

/**
 * Capa de datos: SQLite nativo de Node (node:sqlite).
 * El archivo vive fuera del repositorio, en /var/lib/luxe-grip/crm.db.
 */

const { DatabaseSync } = require('node:sqlite');
const fs = require('node:fs');
const path = require('node:path');

const DB_PATH = process.env.DB_PATH || path.join(__dirname, 'data', 'crm.db');
const SEED_DIR = path.join(__dirname, 'seed');

fs.mkdirSync(path.dirname(DB_PATH), { recursive: true });

const db = new DatabaseSync(DB_PATH);

db.exec('PRAGMA journal_mode = WAL');
db.exec('PRAGMA foreign_keys = ON');
db.exec('PRAGMA busy_timeout = 5000');

db.exec(`
CREATE TABLE IF NOT EXISTS settings (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

-- Usuarios del CRM: el super usuario y los colaboradores que crea.
-- La contraseña va cifrada con scrypt; los permisos como objeto JSON.
CREATE TABLE IF NOT EXISTS users (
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
);

CREATE TABLE IF NOT EXISTS accounts (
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
);

CREATE TABLE IF NOT EXISTS custom_orders (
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
);
CREATE INDEX IF NOT EXISTS idx_orders_estado ON custom_orders(estado);

CREATE TABLE IF NOT EXISTS shipments (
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
);

CREATE TABLE IF NOT EXISTS shipment_events (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  shipment_id TEXT NOT NULL REFERENCES shipments(id) ON DELETE CASCADE,
  titulo      TEXT DEFAULT '',
  detalle     TEXT DEFAULT '',
  fecha       TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_events_shipment ON shipment_events(shipment_id);

CREATE TABLE IF NOT EXISTS quotes (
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
  is_demo    INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS quote_items (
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
CREATE INDEX IF NOT EXISTS idx_items_quote ON quote_items(quote_id);

-- Archivos originales de diseño (vectoriales, PDF, imágenes). El binario vive
-- en disco; aquí solo se guardan los metadatos.
CREATE TABLE IF NOT EXISTS order_files (
  id         TEXT PRIMARY KEY,
  order_id   TEXT NOT NULL REFERENCES custom_orders(id) ON DELETE CASCADE,
  nombre     TEXT NOT NULL,
  mime       TEXT NOT NULL,
  ext        TEXT NOT NULL,
  bytes      INTEGER NOT NULL,
  created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_files_order ON order_files(order_id);

-- Estado compartido de las pantallas que antes vivían solo en localStorage.
CREATE TABLE IF NOT EXISTS app_state (
  key        TEXT PRIMARY KEY,
  value      TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

-- Archivos adjuntos del chat de IA y de las conversaciones (audio, imagen,
-- documento). El binario vive en disco; aquí solo se guardan los metadatos.
CREATE TABLE IF NOT EXISTS attachments (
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
CREATE INDEX IF NOT EXISTS idx_attach_ref ON attachments(ref_id);

-- Eventos recibidos por los webhooks públicos (Meta). Se guardan para poder
-- revisarlos desde Ajustes y para saber si la firma HMAC era válida.
CREATE TABLE IF NOT EXISTS webhook_events (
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
CREATE INDEX IF NOT EXISTS idx_webhook_received ON webhook_events(received_at);

-- Correos salientes: borradores de la IA, envíos manuales y su historial.
-- Los adjuntos se guardan como metadatos JSON; el binario vive en files/.
CREATE TABLE IF NOT EXISTS emails (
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
CREATE INDEX IF NOT EXISTS idx_emails_creado ON emails(creado);
CREATE INDEX IF NOT EXISTS idx_emails_estado ON emails(estado);
`);

function readSeed(name, fallback) {
  try {
    return JSON.parse(fs.readFileSync(path.join(SEED_DIR, name), 'utf8'));
  } catch (err) {
    return fallback;
  }
}

/** Columna is_demo: separa las cuentas de ejemplo de las reales. */
function ensureDemoColumn() {
  const cols = db.prepare('PRAGMA table_info(accounts)').all();
  if (cols.some((c) => c.name === 'is_demo')) return;
  db.exec('ALTER TABLE accounts ADD COLUMN is_demo INTEGER NOT NULL DEFAULT 0');
  // Las cuentas que ya existían vienen del seed: son de demostración.
  db.exec('UPDATE accounts SET is_demo = 1');
}

ensureDemoColumn();

/** Columnas nuevas para separar datos de prueba y asignar cuentas a usuarios. */
function ensureColumn(table, column, ddl) {
  const cols = db.prepare(`PRAGMA table_info(${table})`).all();
  if (cols.some((c) => c.name === column)) return;
  db.exec(`ALTER TABLE ${table} ADD COLUMN ${ddl}`);
}

ensureColumn('accounts', 'owner_id', "owner_id TEXT NOT NULL DEFAULT ''");
ensureColumn('users', 'tema', "tema TEXT NOT NULL DEFAULT ''");
ensureColumn('users', 'avatar', "avatar TEXT NOT NULL DEFAULT ''");
ensureColumn('custom_orders', 'is_demo', 'is_demo INTEGER NOT NULL DEFAULT 0');
ensureColumn('shipments', 'is_demo', 'is_demo INTEGER NOT NULL DEFAULT 0');
ensureColumn('quotes', 'is_demo', 'is_demo INTEGER NOT NULL DEFAULT 0');

/** Carga inicial: cuentas y ajustes solo si las tablas están vacías. */
function seedIfEmpty() {
  const accounts = db.prepare('SELECT COUNT(*) AS n FROM accounts').get().n;
  if (Number(accounts) === 0) {
    const list = readSeed('accounts.json', []);
    const insert = db.prepare(`
      INSERT INTO accounts (id, nombre, industria, tamano, direccion, ciudad, estado, zip,
                            contacto, telefono, salud, arr, riesgo, owner, created_at, is_demo)
      VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 1)`);
    const now = new Date().toISOString();
    for (const a of list) {
      insert.run(a.id, a.nombre, a.industria || '', a.tamano || '', a.direccion || '',
        a.ciudad || '', a.estado || '', a.zip || '', a.contacto || '', a.telefono || '',
        Number(a.salud) || 0, Number(a.arr) || 0, a.riesgo || '', a.owner || '', now);
    }
  }

  const settings = db.prepare('SELECT COUNT(*) AS n FROM settings').get().n;
  if (Number(settings) === 0) {
    const defaults = readSeed('settings.json', {});
    const insert = db.prepare('INSERT INTO settings (key, value) VALUES (?, ?)');
    for (const [key, value] of Object.entries(defaults)) {
      insert.run(key, typeof value === 'string' ? value : JSON.stringify(value));
    }
  }
}

seedIfEmpty();

/**
 * Coherencia entre entornos: pedidos, envíos y cotizaciones heredan la bandera
 * `is_demo` de su cuenta, en ambos sentidos. Así el entorno real y el de
 * simulación quedan aislados: marcar o desmarcar una cuenta arrastra sus
 * registros al mismo entorno.
 */
function syncDemoLinks() {
  const tables = ['custom_orders', 'shipments', 'quotes'];
  for (const table of tables) {
    db.exec(`
      UPDATE ${table} SET is_demo = (SELECT a.is_demo FROM accounts a WHERE a.id = ${table}.account_id)
       WHERE account_id <> '' AND account_id IN (SELECT id FROM accounts);
      UPDATE ${table} SET is_demo = (SELECT a.is_demo FROM accounts a WHERE a.nombre = ${table}.cuenta LIMIT 1)
       WHERE account_id = '' AND cuenta IN (SELECT nombre FROM accounts);
    `);
  }
}

syncDemoLinks();

module.exports = { db, DB_PATH };
