'use strict';

/**
 * Lógica de negocio del CRM. Cada función recibe el payload del cliente
 * y devuelve objetos planos serializables a JSON.
 */

const fs = require('node:fs');
const path = require('node:path');
const crypto = require('node:crypto');
const { db, DB_PATH } = require('./db');

const VERSION = '1.0.0';
const WAREHOUSE = 'Hub Central';

/* ------------------------------------------------------------------ */
/* Archivos de diseño: metadatos en SQLite, binario en disco           */
/* ------------------------------------------------------------------ */

const FILES_DIR = process.env.FILES_DIR || path.join(path.dirname(DB_PATH), 'files');
const MAX_FILE_BYTES = 12 * 1024 * 1024;

const FILE_MIME = {
  png: 'image/png',
  jpg: 'image/jpeg',
  jpeg: 'image/jpeg',
  webp: 'image/webp',
  gif: 'image/gif',
  svg: 'image/svg+xml',
  pdf: 'application/pdf',
  ai: 'application/postscript',
  eps: 'application/postscript',
  ps: 'application/postscript'
};
const FILE_EXT_BY_MIME = {
  'image/png': 'png',
  'image/jpeg': 'jpg',
  'image/webp': 'webp',
  'image/gif': 'gif',
  'image/svg+xml': 'svg',
  'application/pdf': 'pdf',
  'application/postscript': 'ai',
  'application/illustrator': 'ai',
  'application/eps': 'eps',
  'application/x-eps': 'eps'
};

fs.mkdirSync(FILES_DIR, { recursive: true });

const CUSTOM_ORDER_STATES = ['Recibido', 'Diseño', 'Aprobado', 'En producción', 'Listo', 'Enviado', 'Cancelado'];
const CUSTOM_ORDER_PROGRESS = {
  'Recibido': 10, 'Diseño': 30, 'Aprobado': 45, 'En producción': 70, 'Listo': 90, 'Enviado': 100, 'Cancelado': 0
};
const CUSTOM_ORDER_PRIORITIES = ['Normal', 'Alta', 'Urgente'];
const CUSTOM_ORDER_MATERIALS = [
  'Acero inoxidable', 'Cobre', 'Latón', 'Alpaca', 'Plata .925',
  'Cuero vacuno', 'Cuero vegano', 'Nogal', 'Encino', 'Resina epóxica',
  'Acrílico', 'Cerámica', 'Vidrio', 'Textil'
];
const SHIPPING_OPTIONS = [
  { id: 'ground', nombre: 'USPS Ground', precio: 180, detalle: '3-5 días' },
  { id: 'priority', nombre: 'USPS Priority', precio: 420, detalle: '1-2 días' },
  { id: 'express', nombre: 'Express', precio: 890, detalle: '24 h' }
];

const MAX_IMAGE_BYTES = 3 * 1024 * 1024;

/* ------------------------------------------------------------------ */
/* Utilidades                                                          */
/* ------------------------------------------------------------------ */

function num(value) {
  const n = Number(value);
  return Number.isFinite(n) ? n : 0;
}

function round2(value) {
  return Math.round((Number(value) || 0) * 100) / 100;
}

function nowIso() {
  return new Date().toISOString();
}

function todayIso() {
  return nowIso().slice(0, 10);
}

function text(value, max) {
  const s = String(value === undefined || value === null ? '' : value).trim();
  return max && s.length > max ? s.slice(0, max) : s;
}

function dateOnly(value) {
  const s = String(value || '').trim();
  if (!s) return '';
  const d = new Date(s.length === 10 ? s + 'T12:00:00' : s);
  return Number.isNaN(d.getTime()) ? '' : d.toISOString().slice(0, 10);
}

function daysBetween(fromIso, toIso) {
  const a = new Date(fromIso);
  const b = new Date(toIso);
  if (Number.isNaN(a.getTime()) || Number.isNaN(b.getTime())) return null;
  return Math.round((b.getTime() - a.getTime()) / 86400000);
}

/** Siguiente id numérico de una tabla: PED-1, PED-2, ... */
function nextId(table, prefix, startAt) {
  const rows = db.prepare(`SELECT id FROM ${table}`).all();
  let max = startAt ? startAt - 1 : 0;
  for (const row of rows) {
    const match = String(row.id || '').match(/(\d+)$/);
    if (match) max = Math.max(max, parseInt(match[1], 10));
  }
  return `${prefix}-${max + 1}`;
}

/* ------------------------------------------------------------------ */
/* Archivos de diseño                                                  */
/* ------------------------------------------------------------------ */

function cleanFileName(value) {
  const base = path.basename(String(value || '').replace(/\\/g, '/'));
  const clean = base.replace(/[<>:"/\\|?*\u0000-\u001f]/g, '').trim();
  return clean.slice(0, 140) || 'archivo';
}

function extensionOf(name) {
  const match = String(name || '').toLowerCase().match(/\.([a-z0-9]{1,8})$/);
  return match ? match[1] : '';
}

function fileView(row) {
  const mime = row.mime || FILE_MIME[row.ext] || 'application/octet-stream';
  const kind = mime.indexOf('image/') === 0 ? 'imagen' : mime === 'application/pdf' ? 'pdf' : 'vector';
  const url = '/api/files/' + encodeURIComponent(row.id);
  return {
    id: row.id,
    orderId: row.order_id,
    nombre: row.nombre,
    mime,
    ext: row.ext,
    bytes: Number(row.bytes) || 0,
    kind,
    previewable: kind !== 'vector',
    url,
    inlineUrl: url + '?inline=1',
    downloadUrl: url + '?download=1',
    created_at: row.created_at
  };
}

function filesForOrder(orderId) {
  return db.prepare('SELECT * FROM order_files WHERE order_id = ? ORDER BY created_at').all(String(orderId || ''))
    .map(fileView);
}

function fileMeta(id) {
  const row = db.prepare('SELECT * FROM order_files WHERE id = ?').get(String(id || ''));
  if (!row) return null;
  return {
    row,
    view: fileView(row),
    filePath: path.join(FILES_DIR, row.id + '.' + row.ext)
  };
}

function unlinkQuiet(filePath) {
  try {
    fs.unlinkSync(filePath);
  } catch (err) {
    if (!err || err.code !== 'ENOENT') console.error('No se pudo borrar ' + filePath + ': ' + err.message);
  }
}

function removeFilesForOrder(orderId) {
  for (const row of db.prepare('SELECT * FROM order_files WHERE order_id = ?').all(String(orderId || ''))) {
    unlinkQuiet(path.join(FILES_DIR, row.id + '.' + row.ext));
  }
  db.prepare('DELETE FROM order_files WHERE order_id = ?').run(String(orderId || ''));
}

function parseFileData(value) {
  const s = String(value || '');
  const comma = s.indexOf(',');
  if (comma < 0) throw new Error('El archivo no llegó completo');
  const header = s.slice(0, comma);
  const payload = s.slice(comma + 1);
  const isBase64 = /;base64/i.test(header);
  let buffer;
  try {
    buffer = isBase64 ? Buffer.from(payload, 'base64') : Buffer.from(decodeURIComponent(payload), 'utf8');
  } catch (err) {
    throw new Error('El archivo no llegó completo');
  }
  if (!buffer.length) throw new Error('El archivo está vacío');
  if (buffer.length > MAX_FILE_BYTES) throw new Error('El archivo supera el límite de 12 MB');
  return { buffer, mime: (header.match(/^data:([^;,]+)/i) || [])[1] || '' };
}

function uploadOrderFile(payload) {
  const p = payload || {};
  const order = findOrder(p.orderId || p.ordenId);
  if (!order) throw new Error('Pedido no encontrado');

  const nombre = cleanFileName(p.nombre || p.name);
  let ext = extensionOf(nombre);
  if (!FILE_MIME[ext]) {
    const guessed = FILE_EXT_BY_MIME[String(p.mime || '').toLowerCase()];
    if (guessed) {
      ext = guessed;
    } else {
      throw new Error('Formato no permitido. Usa PNG, JPG, WEBP, SVG, PDF, AI o EPS');
    }
  }

  const { buffer } = parseFileData(p.data || p.dataUrl || p.archivo);
  const id = 'FILE-' + crypto.randomBytes(9).toString('hex');
  const fileName = id + '.' + ext;
  fs.writeFileSync(path.join(FILES_DIR, fileName), buffer, { mode: 0o640, flag: 'wx' });

  const now = nowIso();
  db.prepare(`INSERT INTO order_files (id, order_id, nombre, mime, ext, bytes, created_at)
              VALUES (?, ?, ?, ?, ?, ?, ?)`)
    .run(id, order.id, nombre, FILE_MIME[ext], ext, buffer.length, now);

  return { ok: true, file: fileView(db.prepare('SELECT * FROM order_files WHERE id = ?').get(id)) };
}

function deleteOrderFile(payload) {
  const meta = fileMeta(payload && (payload.id || payload.fileId));
  if (!meta) throw new Error('Archivo no encontrado');
  unlinkQuiet(meta.filePath);
  db.prepare('DELETE FROM order_files WHERE id = ?').run(meta.row.id);
  return { ok: true };
}

/* ------------------------------------------------------------------ */
/* Estado compartido (pantallas que antes usaban solo localStorage)     */
/* ------------------------------------------------------------------ */

const STATE_KEYS = new Set([
  'pipelineData', 'dashboardData', 'chatsData', 'inboxData', 'automationsData',
  'analyticsData', 'teamData', 'memberProfiles', 'audienceData', 'citySales',
  'globalSearch', 'integrationsData', 'catalog', 'chatThreads'
]);
const MAX_STATE_BYTES = 2 * 1024 * 1024;

function statesData() {
  const sections = {};
  for (const row of db.prepare('SELECT key, value FROM app_state').all()) {
    try {
      sections[row.key] = JSON.parse(row.value);
    } catch (err) {
      console.error('Estado inválido en ' + row.key + ': ' + err.message);
    }
  }
  return { sections };
}

function saveState(payload) {
  const p = payload || {};
  const key = String(p.key || '');
  if (!STATE_KEYS.has(key)) throw new Error('Sección no válida');
  let json;
  try {
    json = JSON.stringify(p.value);
  } catch (err) {
    throw new Error('No se pudo serializar la sección');
  }
  if (!json || json === 'null') throw new Error('La sección está vacía');
  if (json.length > MAX_STATE_BYTES) throw new Error('La sección supera el tamaño permitido');

  db.prepare(`INSERT INTO app_state (key, value, updated_at) VALUES (?, ?, ?)
              ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at`)
    .run(key, json, nowIso());
  return { ok: true, key, bytes: json.length };
}

/* ------------------------------------------------------------------ */
/* Ajustes                                                             */
/* ------------------------------------------------------------------ */

function rawSettings() {
  const out = {};
  for (const row of db.prepare('SELECT key, value FROM settings').all()) out[row.key] = row.value;
  return out;
}

function boolOf(value) {
  return String(value).toLowerCase() === 'true';
}

function publicSettings() {
  const s = rawSettings();
  return {
    brand_name: s.brand_name || 'Luxe Grip',
    brand_monogram: s.brand_monogram || 'LG',
    brand_tagline: s.brand_tagline || 'CRM',
    allowed_emails: s.allowed_emails || '',
    owner_email: s.owner_email || 'owner@luxegrip.test',
    dry_run: boolOf(s.dry_run),
    daily_cap: num(s.daily_cap) || 80,
    batch_size: num(s.batch_size) || 20,
    inbox_label: s.inbox_label || '',
    sender_name: s.sender_name || '',
    meta_q4: num(s.meta_q4),
    default_zip: s.default_zip || '',
    usps_api_key: s.usps_api_key || '',
    meta_app_id: s.meta_app_id || '',
    meta_verify_token: s.meta_verify_token || '',
    meta_app_secret: s.meta_app_secret || '',
    meta_page_id: s.meta_page_id || '',
    meta_page_token: s.meta_page_token || '',
    ig_account_id: s.ig_account_id || '',
    ig_token: s.ig_token || '',
    wa_phone_id: s.wa_phone_id || '',
    wa_token: s.wa_token || '',
    ship_from_name: s.ship_from_name || 'Luxe Grip',
    ship_from_line1: s.ship_from_line1 || '',
    ship_from_city: s.ship_from_city || '',
    ship_from_phone: s.ship_from_phone || '',
    ship_from_email: s.ship_from_email || ''
  };
}

function quotaStatus() {
  const s = publicSettings();
  const cap = s.daily_cap;
  return { limit: 100, cap, used: 0, remaining: cap, date: todayIso(), perMessage: 50, dryRun: s.dry_run };
}

function brandSeed() {
  try {
    return JSON.parse(fs.readFileSync(path.join(__dirname, 'seed', 'brand.json'), 'utf8'));
  } catch (err) {
    return { brand: { name: 'Luxe Grip', monogram: 'LG', tagline: 'CRM', version: VERSION }, stages: [], flows: [], channels: [] };
  }
}

/* ------------------------------------------------------------------ */
/* Arranque                                                            */
/* ------------------------------------------------------------------ */

function bootstrap(payload, session) {
  const settings = publicSettings();
  const seed = brandSeed();
  const accounts = settings.dry_run
    ? Number(db.prepare('SELECT COUNT(*) AS n FROM accounts').get().n)
    : Number(db.prepare('SELECT COUNT(*) AS n FROM accounts WHERE is_demo = 0').get().n);
  const orders = Number(db.prepare('SELECT COUNT(*) AS n FROM custom_orders').get().n);
  const quotes = Number(db.prepare('SELECT COUNT(*) AS n FROM quotes').get().n);
  const shipments = Number(db.prepare('SELECT COUNT(*) AS n FROM shipments').get().n);
  const nombre = session && session.u === 'admin' ? 'Administrador' : (session ? session.u : 'Owner');
  return {
    ok: true,
    user: {
      email: settings.owner_email,
      nombre,
      rol: 'Super usuario',
      avatar: 'AD'
    },
    brand: {
      name: settings.brand_name,
      monogram: settings.brand_monogram,
      tagline: settings.brand_tagline,
      version: VERSION
    },
    stages: seed.stages || [],
    flows: seed.flows || [],
    channels: seed.channels || [],
    settings,
    quota: quotaStatus(),
    triggers: { queue: 0, sync: 0 },
    counts: { drafts: 0, queue: 0, openDeals: 0, accounts, chats: 0 },
    server: { orders, quotes, shipments, version: VERSION }
  };
}

/* ------------------------------------------------------------------ */
/* Cuentas                                                             */
/* ------------------------------------------------------------------ */

/* Ficha 360° de una cuenta real (sin datos de ejemplo). */
function accountDetail(payload) {
  const p = payload || {};
  const id = String(p.id || p.accountId || '');
  const row = db.prepare('SELECT * FROM accounts WHERE id = ?').get(id);
  if (!row) throw new Error('Cuenta no encontrada');

  const quotes = db.prepare('SELECT * FROM quotes WHERE account_id = ? OR cuenta = ? ORDER BY created_at DESC')
    .all(row.id, row.nombre)
    .map((q) => {
      const view = quoteView(q);
      return { id: view.id, numero: view.numero, estado: view.estado, total: view.total };
    });

  return {
    ok: true,
    account: {
      id: row.id,
      nombre: row.nombre,
      dominio: '',
      industria: row.industria || '',
      tamano: row.tamano || '',
      salud: Number(row.salud) || 0,
      arr: Number(row.arr) || 0,
      riesgo: row.riesgo || 'Medio',
      owner: row.owner || '',
      ciudad: row.ciudad || '',
      estado: row.estado || '',
      zip: row.zip || ''
    },
    stats: {
      arr: Number(row.arr) || 0,
      probability: 0,
      sentiment: 'Sin datos',
      signatureDate: '',
      score: Number(row.salud) || 0
    },
    deals: [],
    contacts: row.contacto
      ? [{ nombre: row.contacto, cargo: '', rol_comite: 'Principal', email: '', postura: 'Neutral' }]
      : [],
    activities: [],
    quotes,
    copilot: '',
    summary: row.contacto ? 'Contacto principal: ' + row.contacto + (row.telefono ? ' · ' + row.telefono : '') : ''
  };
}

function accountsList() {
  // En modo real solo se ven las cuentas propias; en simulación, también las de ejemplo.
  const real = publicSettings().dry_run === false;
  const rows = real
    ? db.prepare('SELECT * FROM accounts WHERE is_demo = 0 ORDER BY nombre COLLATE NOCASE').all()
    : db.prepare('SELECT * FROM accounts ORDER BY nombre COLLATE NOCASE').all();
  return rows
    .map((a) => ({
      id: a.id,
      nombre: a.nombre,
      industria: a.industria,
      tamano: a.tamano,
      direccion: a.direccion,
      ciudad: a.ciudad,
      estado: a.estado,
      zip: a.zip,
      contacto: a.contacto,
      telefono: a.telefono,
      salud: Number(a.salud) || 0,
      arr: Number(a.arr) || 0,
      riesgo: a.riesgo,
      owner: a.owner
    }));
}

/* Alta manual de una cuenta real (visible también en modo real). */
function createAccount(payload) {
  const p = payload || {};
  const nombre = String(p.nombre || p.cuenta || '').trim();
  if (nombre.length < 2) throw new Error('Escribe el nombre de la cuenta');

  const zip = String(p.zip || '').replace(/[^0-9]/g, '').slice(0, 5);
  const id = `CTE-${Date.now().toString(36).toUpperCase()}${Math.floor(Math.random() * 90 + 10)}`;
  db.prepare(`INSERT INTO accounts
      (id, nombre, industria, tamano, direccion, ciudad, estado, zip, contacto, telefono,
       salud, arr, riesgo, owner, created_at, is_demo)
      VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 0, ?, ?, ?, 0)`)
    .run(
      id, nombre,
      text(p.industria, 80), text(p.tamano, 40), text(p.direccion, 160),
      text(p.ciudad, 80), text(p.estado, 10).toUpperCase(), zip,
      text(p.contacto, 120), text(p.telefono, 40),
      Math.min(100, Math.max(0, num(p.salud) || 60)),
      text(p.riesgo, 40) || 'Medio', text(p.owner, 80) || 'Administrador', nowIso()
    );

  return {
    ok: true,
    account: {
      id,
      nombre,
      industria: text(p.industria, 80),
      tamano: text(p.tamano, 40),
      direccion: text(p.direccion, 160),
      ciudad: text(p.ciudad, 80),
      estado: text(p.estado, 10).toUpperCase(),
      zip,
      contacto: text(p.contacto, 120),
      telefono: text(p.telefono, 40),
      salud: Math.min(100, Math.max(0, num(p.salud) || 60)),
      arr: 0,
      riesgo: text(p.riesgo, 40) || 'Medio',
      owner: text(p.owner, 80) || 'Administrador'
    }
  };
}

/* ------------------------------------------------------------------ */
/* Pedidos personalizados                                              */
/* ------------------------------------------------------------------ */

function orderView(row) {
  const cantidad = Math.max(1, num(row.cantidad) || 1);
  const precio = Math.max(0, num(row.precio));
  const anticipo = Math.max(0, num(row.anticipo));
  const total = round2(precio * cantidad);
  const fecha = row.fecha_compromiso || '';
  const dias = fecha ? daysBetween(nowIso(), fecha) : null;
  const cerrado = row.estado === 'Enviado' || row.estado === 'Cancelado';
  const files = filesForOrder(row.id);
  return {
    id: row.id,
    numero: row.numero || `#${row.id}`,
    accountId: row.account_id || '',
    cuenta: row.cuenta || '',
    contacto: row.contacto || '',
    telefono: row.telefono || '',
    producto: row.producto || '',
    material: row.material || '',
    detalle: row.detalle || '',
    cantidad,
    precio,
    anticipo,
    total,
    saldo: round2(total - anticipo),
    estado: row.estado || 'Recibido',
    prioridad: row.prioridad || 'Normal',
    fecha_compromiso: fecha,
    dias_para_entrega: dias,
    atrasado: !cerrado && dias !== null && dias < 0,
    progreso: cerrado
      ? (row.estado === 'Enviado' ? 100 : 0)
      : (CUSTOM_ORDER_PROGRESS[row.estado] === undefined ? 10 : CUSTOM_ORDER_PROGRESS[row.estado]),
    imagen: row.imagen || '',
    boceto: row.boceto || '',
    notas: row.notas || '',
    origen: row.origen || 'Manual',
    files,
    archivos: files.length,
    created_at: row.created_at || '',
    updated_at: row.updated_at || ''
  };
}

function orderSort(a, b) {
  const ca = a.estado === 'Enviado' || a.estado === 'Cancelado';
  const cb = b.estado === 'Enviado' || b.estado === 'Cancelado';
  if (ca !== cb) return ca ? 1 : -1;
  const ta = a.fecha_compromiso ? new Date(a.fecha_compromiso).getTime() : Infinity;
  const tb = b.fecha_compromiso ? new Date(b.fecha_compromiso).getTime() : Infinity;
  if (ta !== tb) return ta - tb;
  return new Date(b.created_at || 0) - new Date(a.created_at || 0);
}

function allOrders() {
  return db.prepare('SELECT * FROM custom_orders').all().map(orderView).sort(orderSort);
}

function materialsFrom(orders) {
  const map = {};
  for (const o of orders) {
    const nombre = text(o.material) || 'Sin material definido';
    const row = map[nombre] || (map[nombre] = { nombre, pedidos: 0, piezas: 0 });
    row.pedidos += 1;
    row.piezas += Math.max(1, num(o.cantidad) || 1);
  }
  return Object.values(map).sort((a, b) => (b.piezas - a.piezas) || a.nombre.localeCompare(b.nombre));
}

function shipmentView(row) {
  return {
    id: row.id,
    numero: row.numero,
    accountId: row.account_id,
    cuenta: row.cuenta,
    contacto: row.contacto,
    direccion: row.direccion,
    transportista: row.transportista,
    servicio: row.servicio,
    guia: row.guia,
    estado: row.estado,
    items: row.items,
    peso: row.peso,
    destino: row.destino,
    estado_geo: row.estado_geo,
    eta: row.eta,
    valor: num(row.valor),
    created_at: row.created_at
  };
}

function inventoryData() {
  const orders = allOrders();
  const abiertos = orders.filter((o) => o.estado !== 'Enviado' && o.estado !== 'Cancelado');
  const materials = materialsFrom(abiertos);
  const shipments = db.prepare('SELECT * FROM shipments ORDER BY created_at DESC').all().map(shipmentView);
  const enTransito = shipments.filter((s) => s.estado === 'En tránsito').length;
  return {
    shipments,
    customOrders: orders,
    customSummary: {
      total: orders.length,
      activos: abiertos.length,
      conBoceto: orders.filter((o) => !!o.imagen || o.archivos > 0).length,
      materiales: materials.length,
      enProduccion: orders.filter((o) => o.estado === 'Diseño' || o.estado === 'Aprobado' || o.estado === 'En producción').length,
      listos: orders.filter((o) => o.estado === 'Listo').length,
      entregas7: abiertos.filter((o) => o.dias_para_entrega !== null && o.dias_para_entrega >= 0 && o.dias_para_entrega <= 7).length,
      atrasados: abiertos.filter((o) => o.atrasado).length,
      valor: round2(abiertos.reduce((sum, o) => sum + o.total, 0))
    },
    customStates: CUSTOM_ORDER_STATES,
    customPriorities: CUSTOM_ORDER_PRIORITIES,
    customMaterials: materials,
    suggestedMaterials: CUSTOM_ORDER_MATERIALS,
    warehouse: WAREHOUSE,
    summary: { transitShipments: enTransito, onTime: 100 }
  };
}

function findOrder(id) {
  return db.prepare('SELECT * FROM custom_orders WHERE id = ?').get(String(id || ''));
}

function customOrderDetail(payload) {
  const row = findOrder(payload && payload.id);
  if (!row) throw new Error('Pedido no encontrado');
  return { order: orderView(row) };
}

function customOrderOptions(payload) {
  const q = text(payload && payload.q).toLowerCase();
  let items = allOrders().filter((o) => o.estado !== 'Cancelado');
  if (q) {
    items = items.filter((o) =>
      [o.numero, o.producto, o.material, o.cuenta, o.contacto].join(' ').toLowerCase().includes(q));
  }
  return { items, total: items.length };
}

function validImage(value) {
  const s = String(value || '');
  if (!s) return '';
  if (s.length > MAX_IMAGE_BYTES) throw new Error('La imagen supera el tamaño permitido (3 MB)');
  if (!/^data:image\/(png|jpeg|jpg|webp);base64,/.test(s)) {
    throw new Error('Formato de imagen no válido');
  }
  return s;
}

function createCustomOrder(payload) {
  const p = payload || {};
  const producto = text(p.producto, 200);
  if (!producto) throw new Error('Escribe qué producto se va a crear');
  const material = text(p.material, 120);
  if (!material) throw new Error('Escribe en qué material se va a hacer');

  const account = p.accountId
    ? db.prepare('SELECT * FROM accounts WHERE id = ?').get(String(p.accountId))
    : null;
  const cuenta = text(p.cuenta || (account ? account.nombre : ''), 200);
  if (!cuenta) throw new Error('Escribe el nombre del cliente');

  const estado = CUSTOM_ORDER_STATES.includes(String(p.estado)) ? String(p.estado) : 'Recibido';
  const prioridad = CUSTOM_ORDER_PRIORITIES.includes(String(p.prioridad)) ? String(p.prioridad) : 'Normal';

  const id = nextId('custom_orders', 'PED');
  const now = nowIso();
  const imagen = validImage(p.imagenData || p.imagen);

  db.prepare(`
    INSERT INTO custom_orders (id, numero, account_id, cuenta, contacto, telefono, producto, material,
      detalle, cantidad, precio, anticipo, estado, prioridad, fecha_compromiso, imagen, boceto, notas,
      origen, created_at, updated_at)
    VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`
  ).run(
    id, `#${id}`, account ? account.id : '', cuenta,
    text(p.contacto || (account ? account.contacto : ''), 200),
    text(p.telefono || (account ? account.telefono : ''), 40),
    producto, material, text(p.detalle, 2000),
    Math.max(1, num(p.cantidad) || 1), Math.max(0, num(p.precio)), Math.max(0, num(p.anticipo)),
    estado, prioridad, dateOnly(p.fecha_compromiso), imagen,
    text(p.boceto, 2000), text(p.notas, 2000), text(p.origen, 60) || 'Manual',
    now, now
  );

  return { ok: true, order: orderView(findOrder(id)), warning: '' };
}

function updateCustomOrder(payload) {
  const p = payload || {};
  const row = findOrder(p.id);
  if (!row) throw new Error('Pedido no encontrado');

  const sets = [];
  const values = [];
  const put = (column, value) => { sets.push(`${column} = ?`); values.push(value); };

  if (p.estado !== undefined) {
    const estado = String(p.estado);
    if (!CUSTOM_ORDER_STATES.includes(estado)) throw new Error('Estado de pedido no válido');
    put('estado', estado);
  }
  if (p.prioridad !== undefined) {
    const prioridad = String(p.prioridad);
    if (!CUSTOM_ORDER_PRIORITIES.includes(prioridad)) throw new Error('Prioridad no válida');
    put('prioridad', prioridad);
  }
  if (p.fecha_compromiso !== undefined) put('fecha_compromiso', dateOnly(p.fecha_compromiso));
  if (p.cuenta !== undefined) put('cuenta', text(p.cuenta, 200));
  if (p.contacto !== undefined) put('contacto', text(p.contacto, 200));
  if (p.telefono !== undefined) put('telefono', text(p.telefono, 40));
  if (p.producto !== undefined) {
    const producto = text(p.producto, 200);
    if (!producto) throw new Error('El producto no puede quedar vacío');
    put('producto', producto);
  }
  if (p.material !== undefined) {
    const material = text(p.material, 120);
    if (!material) throw new Error('Escribe en qué material se va a hacer');
    put('material', material);
  }
  if (p.detalle !== undefined) put('detalle', text(p.detalle, 2000));
  if (p.boceto !== undefined) put('boceto', text(p.boceto, 2000));
  if (p.notas !== undefined) put('notas', text(p.notas, 2000));
  if (p.cantidad !== undefined) put('cantidad', Math.max(1, num(p.cantidad) || 1));
  if (p.precio !== undefined) put('precio', Math.max(0, num(p.precio)));
  if (p.anticipo !== undefined) put('anticipo', Math.max(0, num(p.anticipo)));
  if (p.imagenData) put('imagen', validImage(p.imagenData));
  else if (p.quitarImagen) put('imagen', '');

  if (!sets.length) throw new Error('No hay cambios que guardar');

  put('updated_at', nowIso());
  values.push(p.id);
  db.prepare(`UPDATE custom_orders SET ${sets.join(', ')} WHERE id = ?`).run(...values);
  return { ok: true, order: orderView(findOrder(p.id)), warning: '' };
}

function deleteCustomOrder(payload) {
  const id = String((payload && payload.id) || '');
  const row = findOrder(id);
  if (!row) throw new Error('Pedido no encontrado');
  removeFilesForOrder(id);
  db.prepare('DELETE FROM custom_orders WHERE id = ?').run(id);
  return { ok: true };
}

/* ------------------------------------------------------------------ */
/* Cotizaciones                                                        */
/* ------------------------------------------------------------------ */

function quoteItems(quoteId) {
  return db.prepare('SELECT * FROM quote_items WHERE quote_id = ? ORDER BY orden, id').all(quoteId)
    .map((it) => ({
      id: it.id,
      concepto: it.concepto,
      detalle: it.detalle,
      cantidad: num(it.cantidad),
      unidad: it.unidad,
      precio: num(it.precio),
      subtotal: round2(num(it.precio) * num(it.cantidad)),
      orderId: it.order_id || ''
    }));
}

function quoteView(row) {
  const items = quoteItems(row.id);
  const subtotal = round2(items.reduce((sum, it) => sum + it.subtotal, 0));
  const descuento = Math.max(0, Math.min(100, num(row.descuento)));
  const descuentoImporte = round2(subtotal * descuento / 100);
  const envio = Math.max(0, num(row.envio));
  const total = round2(subtotal - descuentoImporte + envio);
  const margen = subtotal > 0 ? round2(((subtotal - descuentoImporte) / subtotal) * 100) : 0;
  return {
    id: row.id,
    numero: row.numero,
    cuenta: row.cuenta,
    accountId: row.account_id,
    estado: row.estado,
    descuento,
    subtotal,
    descuentoImporte,
    envio,
    total,
    moneda: row.moneda,
    validez: row.validez,
    firmante: row.firmante,
    margen,
    items,
    account: {
      nombre: row.cuenta,
      ciudad: '',
      estado: '',
      zip: ''
    },
    created_at: row.created_at,
    updated_at: row.updated_at
  };
}

function quotesData() {
  const rows = db.prepare('SELECT * FROM quotes ORDER BY created_at DESC').all();
  return {
    quotes: rows.map((q) => {
      const view = quoteView(q);
      return {
        id: view.id,
        numero: view.numero,
        cuenta: view.cuenta,
        accountId: view.accountId,
        estado: view.estado,
        total: view.total,
        validez: view.validez
      };
    }),
    selected: rows.length ? quoteView(rows[0]) : null,
    shippingOptions: SHIPPING_OPTIONS
  };
}

function quoteDetail(payload) {
  const id = String((payload && payload.id) || payload || '');
  const row = db.prepare('SELECT * FROM quotes WHERE id = ?').get(id);
  if (!row) throw new Error('Cotización no encontrada');
  return quoteView(row);
}

function createQuote(payload) {
  const p = payload || {};
  const account = p.accountId
    ? db.prepare('SELECT * FROM accounts WHERE id = ?').get(String(p.accountId))
    : null;
  const cuenta = text(p.cuenta || (account ? account.nombre : ''), 200);
  if (!cuenta) throw new Error('Selecciona o escribe el cliente de la cotización');

  const id = nextId('quotes', 'QTE', 1001);
  const numero = `#QT-${id.slice(4)}`;
  const now = nowIso();
  const validez = new Date(Date.now() + 30 * 86400000).toISOString();

  db.prepare(`
    INSERT INTO quotes (id, numero, cuenta, account_id, estado, descuento, envio, moneda, validez, firmante, created_at, updated_at)
    VALUES (?, ?, ?, ?, 'borrador', 0, 0, 'USD', ?, ?, ?, ?)`
  ).run(id, numero, cuenta, account ? account.id : '', validez,
    text(p.firmante || (account ? account.contacto : '')), now, now);

  return { ok: true, quote: quoteView(db.prepare('SELECT * FROM quotes WHERE id = ?').get(id)) };
}

function addQuoteItem(payload) {
  const p = payload || {};
  const quote = db.prepare('SELECT * FROM quotes WHERE id = ?').get(String(p.quoteId || ''));
  if (!quote) throw new Error('Cotización no encontrada');
  const order = findOrder(p.orderId);
  if (!order) throw new Error('Pedido no encontrado');

  const view = orderView(order);
  const count = Number(db.prepare('SELECT COUNT(*) AS n FROM quote_items WHERE quote_id = ?').get(quote.id).n);
  const id = nextId('quote_items', 'QIT', 5001);

  db.prepare(`
    INSERT INTO quote_items (id, quote_id, order_id, concepto, detalle, cantidad, unidad, precio, orden)
    VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)`
  ).run(id, quote.id, view.id, view.producto,
    `${view.numero} · ${view.material || 'Sin material'}`,
    view.cantidad, view.cantidad === 1 ? 'pieza' : 'piezas', view.precio, count + 1);

  db.prepare('UPDATE quotes SET updated_at = ? WHERE id = ?').run(nowIso(), quote.id);
  return { ok: true, quote: quoteView(db.prepare('SELECT * FROM quotes WHERE id = ?').get(quote.id)) };
}

function saveQuote(payload) {
  const p = payload || {};
  const quote = db.prepare('SELECT * FROM quotes WHERE id = ?').get(String(p.id || ''));
  if (!quote) throw new Error('Cotización no encontrada');

  const sets = [];
  const values = [];
  const put = (column, value) => { sets.push(`${column} = ?`); values.push(value); };

  if (p.descuento !== undefined) put('descuento', Math.max(0, Math.min(100, num(p.descuento))));
  if (p.envio !== undefined) put('envio', Math.max(0, num(p.envio)));
  if (p.cuenta !== undefined && text(p.cuenta)) put('cuenta', text(p.cuenta, 200));
  if (p.firmante !== undefined) put('firmante', text(p.firmante, 200));
  if (p.validez !== undefined) put('validez', String(p.validez));
  if (p.moneda !== undefined) put('moneda', text(p.moneda, 8) || 'USD');

  if (!sets.length) throw new Error('No hay cambios que guardar');
  put('updated_at', nowIso());
  values.push(quote.id);
  db.prepare(`UPDATE quotes SET ${sets.join(', ')} WHERE id = ?`).run(...values);
  return { ok: true, quote: quoteView(db.prepare('SELECT * FROM quotes WHERE id = ?').get(quote.id)) };
}

function sendQuote(payload) {
  const p = payload || {};
  const quote = db.prepare('SELECT * FROM quotes WHERE id = ?').get(String(p.id || ''));
  if (!quote) throw new Error('Cotización no encontrada');
  db.prepare("UPDATE quotes SET estado = 'enviada_firma', updated_at = ? WHERE id = ?").run(nowIso(), quote.id);
  return { ok: true, quote: quoteView(db.prepare('SELECT * FROM quotes WHERE id = ?').get(quote.id)) };
}

/* ------------------------------------------------------------------ */
/* Envíos                                                              */
/* ------------------------------------------------------------------ */

function trackingUrl(carrier, guia) {
  const clean = String(guia || '').replace(/[^A-Za-z0-9]/g, '');
  if (/^UPS/i.test(carrier)) return `https://www.ups.com/track?tracknum=${clean}`;
  return `https://tools.usps.com/go/TrackConfirmAction?tLabels=${clean}`;
}

function createShipment(payload) {
  const p = payload || {};
  let raw = [];
  try {
    raw = typeof p.items === 'string' ? JSON.parse(p.items) : (p.items || []);
  } catch (err) {
    raw = [];
  }
  if (!Array.isArray(raw) || !raw.length) throw new Error('Agrega al menos un pedido a la orden');

  const picked = raw.map((line) => {
    const sku = String(line.sku || '');
    if (!sku.startsWith('CUSTOM:')) throw new Error('Solo se pueden enviar pedidos personalizados');
    const order = findOrder(sku.slice(7));
    if (!order) throw new Error(`Pedido no encontrado: ${sku}`);
    const cantidad = Math.max(1, num(line.cantidad) || 1);
    return { order, cantidad };
  });

  const peso = parseFloat(String(p.peso || '').replace(',', '.'));
  if (!(peso > 0)) throw new Error('Escribe el peso del paquete en kg');

  const direccion = text(p.direccion, 300);
  const ciudad = text(p.ciudad, 120);
  const estadoGeo = text(p.estadoGeo, 4).toUpperCase();
  const zip = text(p.zip, 12);
  if (!direccion) throw new Error('Escribe la dirección de entrega');
  if (!ciudad || !estadoGeo || !zip) throw new Error('Completa ciudad, estado y ZIP');

  const account = p.accountId
    ? db.prepare('SELECT * FROM accounts WHERE id = ?').get(String(p.accountId))
    : null;
  const carrier = text(p.transportista, 40) || 'USPS';
  const servicio = text(p.servicio, 60) || 'Priority Mail';
  const medidas = text(p.medidas, 120);

  const id = nextId('shipments', 'SHP', 9000);
  const guia = /^UPS/i.test(carrier)
    ? `1Z 999 AA1 01 ${Math.floor(10000000 + Math.random() * 89999999)}`
    : `9400 ${Math.floor(100000000000 + Math.random() * 899999999999)}`;
  const eta = new Date(Date.now() + 2 * 86400000).toISOString();
  const items = picked.map((x) => `${x.cantidad} ${orderView(x.order).producto}`).join(' + ');
  const valor = round2(picked.reduce((sum, x) => sum + orderView(x.order).precio * x.cantidad, 0));
  const pesoTexto = `${round2(peso)} kg${medidas ? ' · ' + medidas : ''}`;
  const destino = `${ciudad}, ${estadoGeo} ${zip}`;
  const now = nowIso();

  db.prepare(`
    INSERT INTO shipments (id, numero, account_id, cuenta, contacto, direccion, ciudad, estado_geo, zip,
      transportista, servicio, guia, estado, items, peso, destino, eta, valor, created_at)
    VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'En tránsito', ?, ?, ?, ?, ?, ?)`
  ).run(
    id, `#${id}`, account ? account.id : '', text(p.cliente || (account ? account.nombre : ''), 200),
    text(p.contacto || (account ? account.contacto : ''), 200), direccion, ciudad, estadoGeo, zip,
    carrier, servicio, guia, items, pesoTexto, destino, eta, valor, now
  );

  db.prepare('INSERT INTO shipment_events (shipment_id, titulo, detalle, fecha) VALUES (?, ?, ?, ?)')
    .run(id, 'Etiqueta creada · ' + WAREHOUSE, 'Guía ' + guia, now);

  for (const item of picked) {
    db.prepare("UPDATE custom_orders SET estado = 'Enviado', updated_at = ? WHERE id = ?").run(now, item.order.id);
  }

  return { ok: true, shipment: shipmentView(db.prepare('SELECT * FROM shipments WHERE id = ?').get(id)), unidades: picked.reduce((s, x) => s + x.cantidad, 0) };
}

function shipmentData(payload) {
  const id = String((payload && payload.id) || payload || '');
  const row = db.prepare('SELECT * FROM shipments WHERE id = ?').get(id);
  if (!row) throw new Error('Envío no encontrado');
  const s = shipmentView(row);
  const settings = publicSettings();
  const url = trackingUrl(s.transportista, s.guia);
  const events = db.prepare('SELECT titulo, detalle, fecha FROM shipment_events WHERE shipment_id = ? ORDER BY fecha').all(id);
  return {
    shipment: s,
    trackingUrl: url,
    guide: {
      numero: s.numero,
      guia: s.guia,
      codigo: String(s.guia).replace(/[^A-Za-z0-9]/g, ''),
      transportista: s.transportista,
      servicio: s.servicio,
      estado: s.estado,
      peso: s.peso,
      items: s.items,
      valor: s.valor,
      eta: s.eta,
      creado: s.created_at,
      destino: {
        cuenta: s.cuenta,
        contacto: s.contacto,
        telefono: '',
        linea1: s.direccion,
        ciudad: s.destino,
        pais: 'Estados Unidos'
      },
      origen: {
        nombre: settings.ship_from_name,
        linea1: settings.ship_from_line1,
        ciudad: settings.ship_from_city,
        telefono: settings.ship_from_phone,
        email: settings.ship_from_email
      },
      trackingUrl: url
    },
    events: events.map((e) => ({ titulo: e.titulo, detalle: e.detalle, fecha: e.fecha }))
  };
}

/* ------------------------------------------------------------------ */
/* Ajustes y administración                                            */
/* ------------------------------------------------------------------ */

function settingsData() {
  return {
    settings: publicSettings(),
    quota: quotaStatus(),
    triggers: { queue: 0, sync: 0 },
    catalogCount: 0,
    faviconUrl: '',
    spreadsheetUrl: '',
    spreadsheetId: '',
    version: VERSION
  };
}

const SETTING_KEYS = new Set([
  'brand_name', 'brand_monogram', 'brand_tagline', 'allowed_emails', 'owner_email', 'dry_run',
  'daily_cap', 'batch_size', 'inbox_label', 'sender_name', 'meta_q4', 'default_zip', 'usps_api_key',
  'meta_app_id', 'meta_verify_token', 'meta_app_secret', 'meta_page_id', 'meta_page_token',
  'ig_account_id', 'ig_token', 'wa_phone_id', 'wa_token', 'ship_from_name', 'ship_from_line1',
  'ship_from_city', 'ship_from_phone', 'ship_from_email'
]);

function saveSettings(payload) {
  const p = payload || {};
  const upsert = db.prepare('INSERT INTO settings (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value');
  let saved = 0;
  for (const [key, value] of Object.entries(p)) {
    if (!SETTING_KEYS.has(key)) continue;
    let stored;
    if (key === 'dry_run') stored = value === true || String(value).toLowerCase() === 'true' ? 'true' : 'false';
    else if (key === 'daily_cap' || key === 'batch_size' || key === 'meta_q4') stored = String(num(value));
    else stored = text(value, 500);
    upsert.run(key, stored);
    saved += 1;
  }
  return { ok: true, saved, settings: publicSettings() };
}

/* ------------------------------------------------------------------ */
/* Webhooks públicos de Meta (modo simulación / tiempo real)           */
/* ------------------------------------------------------------------ */

const MAX_WEBHOOK_BYTES = 256 * 1024;
const WEBHOOK_PATH = '/api/webhooks/meta';

function webhookMode() {
  return publicSettings().dry_run ? 'simulacion' : 'real';
}

function putSetting(key, value) {
  db.prepare('INSERT INTO settings (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value')
    .run(key, String(value));
}

function hmacOf(body, secret) {
  return 'sha256=' + crypto.createHmac('sha256', String(secret)).update(String(body), 'utf8').digest('hex');
}

/** null = no hay App Secret configurado; true/false = resultado de la firma. */
function signatureValid(rawBody, header) {
  const secret = String(rawSettings().meta_app_secret || '');
  if (!secret) return null;
  const given = String(header || '').trim();
  if (!given) return false;
  const expected = hmacOf(rawBody, secret);
  if (given.length !== expected.length) return false;
  try {
    return crypto.timingSafeEqual(Buffer.from(given), Buffer.from(expected));
  } catch (err) {
    return false;
  }
}

function recordWebhookEvent(evt) {
  try {
    db.prepare(`INSERT INTO webhook_events
      (source, object_type, kind, summary, payload, signature_ok, simulado, remote_ip, received_at)
      VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)`)
      .run('meta', evt.objectType || '', evt.kind || '', String(evt.summary || '').slice(0, 300),
        String(evt.payload || '').slice(0, 8000), evt.signatureOk ? 1 : 0,
        webhookMode() === 'simulacion' ? 1 : 0, evt.ip || '', nowIso());
  } catch (err) {
    console.error('No se pudo guardar el evento del webhook: ' + err.message);
  }
  // La tabla no debe crecer sin límite: se conservan los 500 más recientes.
  try {
    db.exec('DELETE FROM webhook_events WHERE id NOT IN (SELECT id FROM webhook_events ORDER BY id DESC LIMIT 500)');
  } catch (err) {
    console.error('No se pudo limpiar el historial de webhooks: ' + err.message);
  }
}

function summarizeMetaEvent(data) {
  const objectType = String((data && data.object) || '');
  const parts = [];
  let messages = 0;
  const entries = Array.isArray(data && data.entry) ? data.entry : [];
  for (const entry of entries) {
    const messaging = Array.isArray(entry.messaging) ? entry.messaging : [];
    for (const m of messaging) {
      messages += 1;
      const message = m.message || {};
      const text = message.text || (message.attachments && message.attachments.length ? '[adjunto]' : '');
      if (text) parts.push(String(text).slice(0, 70));
      else if (m.postback) parts.push('postback: ' + String(m.postback.title || m.postback.payload || '').slice(0, 50));
      else if (m.read) parts.push('leído');
      else if (m.delivery) parts.push('entregado');
    }
    const changes = Array.isArray(entry.changes) ? entry.changes : [];
    for (const ch of changes) parts.push('campo: ' + String(ch.field || 'cambio'));
  }
  let summary;
  if (messages) summary = messages + (messages === 1 ? ' mensaje' : ' mensajes') + (parts.length ? ': ' + parts.slice(0, 2).join(' · ') : '');
  else if (parts.length) summary = parts.slice(0, 2).join(' · ');
  else summary = 'Evento ' + (objectType || 'de Meta');
  return { objectType, kind: objectType || 'evento', summary };
}

/** GET de verificación que Meta usa al guardar la Callback URL. */
function webhookVerify(params) {
  const token = String(rawSettings().meta_verify_token || '');
  const mode = String(params.get('hub.mode') || '');
  const given = String(params.get('hub.verify_token') || '');
  const challenge = String(params.get('hub.challenge') || '');

  if (!token) {
    recordWebhookEvent({ kind: 'verify', summary: 'Verificación rechazada: falta el Verify Token en Ajustes', signatureOk: false });
    return { ok: false, status: 400, text: 'Falta el verify token en Ajustes' };
  }
  if (mode !== 'subscribe' || given !== token) {
    recordWebhookEvent({ kind: 'verify', summary: 'Verificación rechazada: el token no coincide', signatureOk: false });
    return { ok: false, status: 403, text: 'Verificación rechazada' };
  }

  putSetting('meta_verified_at', nowIso());
  recordWebhookEvent({
    kind: 'verify',
    summary: 'Meta verificó la Callback URL',
    payload: JSON.stringify({ mode: mode, challenge: challenge.slice(0, 120) }),
    signatureOk: true
  });
  return { ok: true, status: 200, text: challenge };
}

/** POST con los eventos reales. Devuelve 200 rápido para que Meta no reintente. */
function webhookReceive(rawBody, headers, ip) {
  const body = String(rawBody || '');
  if (body.length > MAX_WEBHOOK_BYTES) {
    return { ok: false, status: 413, body: { error: 'Payload demasiado grande' } };
  }
  const header = (headers && (headers['x-hub-signature-256'] || headers['X-Hub-Signature-256'])) || '';
  const sig = signatureValid(body, header);
  if (sig === false) {
    recordWebhookEvent({ kind: 'firma', summary: 'Evento rechazado: firma HMAC inválida', payload: body, signatureOk: false, ip: ip });
    return { ok: false, status: 403, body: { error: 'Firma inválida' } };
  }

  let data = {};
  try {
    data = body ? JSON.parse(body) : {};
  } catch (err) {
    recordWebhookEvent({ kind: 'json', summary: 'Evento rechazado: JSON inválido', payload: body, signatureOk: sig === true, ip: ip });
    return { ok: false, status: 400, body: { error: 'JSON inválido' } };
  }

  const info = summarizeMetaEvent(data);
  recordWebhookEvent({
    objectType: info.objectType,
    kind: info.kind,
    summary: info.summary,
    payload: body,
    signatureOk: sig === true,
    ip: ip
  });
  return {
    ok: true,
    status: 200,
    body: { received: true, mode: webhookMode(), signed: sig === true, object: info.objectType }
  };
}

/** Resumen para la pantalla de Ajustes. */
function webhookInfo() {
  const s = publicSettings();
  const rows = db.prepare('SELECT * FROM webhook_events ORDER BY id DESC LIMIT 10').all();
  const total = Number(db.prepare('SELECT COUNT(*) AS n FROM webhook_events').get().n);
  const lastVerify = db.prepare("SELECT received_at FROM webhook_events WHERE kind = 'verify' AND signature_ok = 1 ORDER BY id DESC LIMIT 1").get();
  return {
    mode: s.dry_run ? 'simulacion' : 'real',
    url: WEBHOOK_PATH,
    verifyToken: s.meta_verify_token || '',
    appId: s.meta_app_id || '',
    firmaActiva: Boolean(s.meta_app_secret),
    verificadoAt: (lastVerify && lastVerify.received_at) || '',
    total,
    events: rows.map((r) => ({
      id: r.id,
      kind: r.kind,
      object: r.object_type,
      summary: r.summary,
      signatureOk: Boolean(r.signature_ok),
      simulado: Boolean(r.simulado),
      at: r.received_at,
      ip: r.remote_ip
    }))
  };
}

/** Prueba local: valida token, secreto y firma sin depender de Meta. */
function webhookSelfTest() {
  const s = publicSettings();
  const checks = [];
  checks.push({
    name: 'Verify token',
    ok: Boolean(s.meta_verify_token),
    detail: s.meta_verify_token ? 'Configurado' : 'Pégalo en el bloque Webhooks'
  });
  checks.push({
    name: 'App secret (firma HMAC)',
    ok: Boolean(s.meta_app_secret),
    detail: s.meta_app_secret ? 'Configurado' : 'Sin el App Secret no se puede validar la firma'
  });

  let firmaOk = false;
  if (s.meta_app_secret) {
    const body = JSON.stringify({ object: 'page', entry: [{ messaging: [{ sender: { id: 'test' }, message: { text: 'ping' } }] }] });
    firmaOk = signatureValid(body, hmacOf(body, s.meta_app_secret)) === true;
  }
  checks.push({
    name: 'Firma de prueba',
    ok: firmaOk,
    detail: firmaOk ? 'El servidor valida la firma correctamente' : 'Configura el App Secret para validarla'
  });
  checks.push({
    name: 'Modo de operación',
    ok: true,
    detail: s.dry_run ? 'Simulación: los eventos se guardan marcados como simulados' : 'Real: los eventos se procesan en vivo'
  });

  return {
    mode: s.dry_run ? 'simulacion' : 'real',
    ok: checks.every((c) => c.ok),
    checks,
    url: WEBHOOK_PATH,
    verifyToken: s.meta_verify_token || ''
  };
}

function clearWebhookEvents() {
  db.exec('DELETE FROM webhook_events');
  return { ok: true };
}

/* ------------------------------------------------------------------ */
/* Modo de operación: simulación (datos de ejemplo) / real (limpio)    */
/* ------------------------------------------------------------------ */

// Secciones de app_state que nacen de los datos de ejemplo. Al pasar a modo
// real se vacían para que no queden oportunidades, chats ni equipo de demo.
const DEMO_STATE_KEYS = [
  'pipelineData', 'dashboardData', 'chatsData', 'inboxData', 'automationsData',
  'analyticsData', 'teamData', 'memberProfiles', 'audienceData', 'citySales',
  'globalSearch', 'integrationsData', 'catalog', 'chatThreads'
];

function setOperationMode(payload) {
  const p = payload || {};
  const mode = String(p.mode || '').trim();
  if (mode !== 'real' && mode !== 'simulacion') throw new Error('Modo no válido');
  const real = mode === 'real';

  putSetting('dry_run', real ? 'false' : 'true');

  let purged = 0;
  if (real) {
    const del = db.prepare('DELETE FROM app_state WHERE key = ?');
    for (const key of DEMO_STATE_KEYS) purged += del.run(key).changes;
  }

  return { ok: true, mode, purged, settings: publicSettings() };
}


function clearData() {
  for (const row of db.prepare('SELECT * FROM order_files').all()) {
    unlinkQuiet(path.join(FILES_DIR, row.id + '.' + row.ext));
  }
  db.exec('DELETE FROM order_files');
  db.exec('DELETE FROM quote_items');
  db.exec('DELETE FROM quotes');
  db.exec('DELETE FROM shipment_events');
  db.exec('DELETE FROM shipments');
  db.exec('DELETE FROM custom_orders');
  return { ok: true };
}

function health() {
  return {
    ok: true,
    version: VERSION,
    time: nowIso(),
    counts: {
      accounts: Number(db.prepare('SELECT COUNT(*) AS n FROM accounts').get().n),
      orders: Number(db.prepare('SELECT COUNT(*) AS n FROM custom_orders').get().n),
      quotes: Number(db.prepare('SELECT COUNT(*) AS n FROM quotes').get().n),
      shipments: Number(db.prepare('SELECT COUNT(*) AS n FROM shipments').get().n)
    }
  };
}

module.exports = {
  health,
  bootstrap,
  accountsList,
  inventoryData,
  customOrderDetail,
  customOrderOptions,
  createCustomOrder,
  updateCustomOrder,
  deleteCustomOrder,
  quotesData,
  quoteDetail,
  createQuote,
  addQuoteItem,
  saveQuote,
  sendQuote,
  createShipment,
  shipmentData,
  settingsData,
  saveSettings,
  clearData,
  uploadOrderFile,
  deleteOrderFile,
  fileMeta,
  statesData,
  saveState,
  createAccount,
  accountDetail,
  setOperationMode,
  webhookVerify,
  webhookReceive,
  webhookInfo,
  webhookSelfTest,
  clearWebhookEvents
};
