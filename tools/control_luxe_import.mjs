#!/usr/bin/env node
/**
 * Carga en el CRM el JSON generado por tools/control_luxe_export.py.
 *
 * Uso:
 *   DB_PATH=/ruta/crm.db node --experimental-sqlite tools/control_luxe_import.mjs payload.json
 *
 * Inserta/actualiza cuentas (CTE-LG-*), pedidos (PED-*), abonos (ABO-*) y
 * gastos (GAS-*) con is_demo = 0. Es idempotente: volver a ejecutarlo refresca
 * esos registros con los valores del Excel sin duplicarlos.
 */
import fs from 'node:fs';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
const { db, DB_PATH } = require('../server/db.js');
const areacodes = require('../server/areacodes.js');

const payloadPath = process.argv[2];
if (!payloadPath) {
  console.error('Uso: node --experimental-sqlite tools/control_luxe_import.mjs <payload.json>');
  process.exit(1);
}
const payload = JSON.parse(fs.readFileSync(payloadPath, 'utf8'));
const accounts = Array.isArray(payload.accounts) ? payload.accounts : [];
const orders = Array.isArray(payload.orders) ? payload.orders : [];
const payments = Array.isArray(payload.payments) ? payload.payments : [];
const expenses = Array.isArray(payload.expenses) ? payload.expenses : [];

const now = new Date().toISOString();
const clean = (v) => (v === undefined || v === null ? '' : String(v));
const round2 = (v) => Math.round((Number(v) || 0) * 100) / 100;

function upsert(table, data, key) {
  const cols = Object.keys(data);
  const updates = cols.filter((c) => c !== key).map((c) => `${c} = excluded.${c}`).join(', ');
  const sql = `INSERT INTO ${table} (${cols.join(', ')}) VALUES (${cols.map(() => '?').join(', ')}) ` +
    `ON CONFLICT(${key}) DO UPDATE SET ${updates}`;
  db.prepare(sql).run(...cols.map((c) => data[c]));
}

const ownerRow = db.prepare(`SELECT id, nombre, usuario FROM users WHERE activo = 1
  ORDER BY CASE WHEN rol = 'super' THEN 0 WHEN rol = 'admin' THEN 1 ELSE 2 END, creado LIMIT 1`).get();
const defaultOwner = ownerRow ? { id: ownerRow.id, nombre: ownerRow.nombre || ownerRow.usuario } : { id: '', nombre: '' };

const findAccount = db.prepare('SELECT * FROM accounts WHERE id = ?');
const findAccountByName = db.prepare("SELECT id FROM accounts WHERE is_demo = 0 AND lower(trim(nombre)) = lower(trim(?)) ORDER BY created_at LIMIT 1");

const result = { accountsCreated: 0, accountsUpdated: 0, accountsMatched: 0, orders: 0, payments: 0, expenses: 0 };
const accountIdMap = {};

db.exec('BEGIN IMMEDIATE');
try {
  for (const a of accounts) {
    let existing = findAccount.get(a.id);
    let targetId = a.id;
    let matchedByName = false;
    if (!existing) {
      const byName = findAccountByName.get(a.nombre);
      if (byName) {
        existing = findAccount.get(byName.id);
        targetId = byName.id;
        matchedByName = true;
      }
    }
    const owner = existing && existing.owner_id
      ? { id: existing.owner_id, nombre: existing.owner || defaultOwner.nombre }
      : (existing && existing.owner ? { id: '', nombre: existing.owner } : defaultOwner);
    let ciudad = clean(a.ciudad);
    let estado = clean(a.estado);
    let zip = clean(a.zip);
    let ubicacionEstimada = 0;
    if (existing && !ciudad && !estado) {
      // El Excel no trae ubicación: conservar la que ya tenga la cuenta (manual o estimada).
      ciudad = existing.ciudad || '';
      estado = existing.estado || '';
      ubicacionEstimada = existing.ubicacion_estimada ? 1 : 0;
      if (!zip) zip = existing.zip || '';
    }
    if (!ciudad && !estado) {
      const ubic = areacodes.lookup(a.telefono);
      if (ubic) { ciudad = ubic.ciudad; estado = ubic.estado; ubicacionEstimada = 1; }
    }
    const row = {
      id: targetId,
      nombre: clean(a.nombre),
      industria: clean(a.industria),
      tamano: clean(a.tamano),
      direccion: clean(a.direccion),
      ciudad,
      estado,
      zip,
      ubicacion_estimada: ubicacionEstimada,
      contacto: clean(a.contacto || a.nombre),
      telefono: clean(a.telefono),
      salud: Number(a.salud) || 70,
      arr: Number(a.arr) || 0,
      riesgo: clean(a.riesgo) || 'Medio',
      owner: owner.nombre,
      owner_id: owner.id,
      created_at: existing ? existing.created_at : now,
      is_demo: 0,
      tax_id: clean(a.tax_id),
      email: clean(a.email),
      tipo: clean(a.tipo) || 'persona',
      tags: clean(a.tags),
      notas: clean(a.notas)
    };
    upsert('accounts', row, 'id');
    accountIdMap[a.id] = targetId;
    if (!existing) result.accountsCreated += 1;
    else if (matchedByName) { result.accountsMatched += 1; result.accountsUpdated += 1; }
    else result.accountsUpdated += 1;
  }

  for (const o of orders) {
    const created = clean(o.created_at) || now;
    const row = {
      id: clean(o.id),
      numero: clean(o.numero) || '#' + clean(o.id),
      account_id: accountIdMap[o.account_id] || clean(o.account_id),
      cuenta: clean(o.cuenta),
      contacto: clean(o.contacto),
      telefono: clean(o.telefono),
      producto: clean(o.producto),
      material: clean(o.material) || 'Por definir',
      detalle: clean(o.detalle),
      cantidad: Math.max(1, Math.round(Number(o.cantidad) || 1)),
      precio: Number(o.precio) || 0,
      precio_total: round2(o.precio_total),
      anticipo: round2(o.anticipo),
      estado: clean(o.estado) || 'Recibido',
      prioridad: clean(o.prioridad) || 'Normal',
      fecha_compromiso: clean(o.fecha_compromiso),
      notas: clean(o.notas),
      origen: clean(o.origen) || 'Control General 2026',
      is_demo: 0,
      created_at: created,
      updated_at: clean(o.updated_at) || created,
      codigo_excel: clean(o.codigo_excel),
      fecha_venta: clean(o.fecha_venta),
      costo_productos: round2(o.costo_productos),
      costo_envio: round2(o.costo_envio),
      otros_costos: round2(o.otros_costos),
      proveedor: clean(o.proveedor),
      fecha_enviada_fabricar: clean(o.fecha_enviada_fabricar),
      fecha_estimada: clean(o.fecha_estimada),
      fecha_listo: clean(o.fecha_listo),
      fecha_envio: clean(o.fecha_envio),
      fecha_entrega: clean(o.fecha_entrega),
      estado_produccion: clean(o.estado_produccion),
      tracking_ups: clean(o.tracking_ups),
      observaciones_produccion: clean(o.observaciones_produccion)
    };
    upsert('custom_orders', row, 'id');
    result.orders += 1;
  }

  for (const p of payments) {
    const row = {
      id: clean(p.id),
      order_id: clean(p.order_id),
      fecha_pago: clean(p.fecha_pago),
      monto: round2(p.monto),
      metodo: clean(p.metodo),
      referencia: clean(p.referencia),
      registrado_por: clean(p.registrado_por),
      nota: clean(p.nota),
      is_demo: 0,
      created_at: clean(p.created_at) || now
    };
    upsert('order_payments', row, 'id');
    result.payments += 1;
  }

  for (const g of expenses) {
    const row = {
      id: clean(g.id),
      fecha: clean(g.fecha),
      categoria: clean(g.categoria),
      concepto: clean(g.concepto),
      valor: round2(g.valor),
      metodo: clean(g.metodo),
      proveedor: clean(g.proveedor),
      order_id: clean(g.order_id),
      observaciones: clean(g.observaciones),
      is_demo: 0,
      created_at: clean(g.created_at) || now
    };
    upsert('expenses', row, 'id');
    result.expenses += 1;
  }

  const jobId = 'IMP-CONTROL-LUXE-2026';
  const total = result.orders + result.payments + result.expenses + result.accountsCreated;
  db.prepare(`INSERT INTO import_jobs (id, tipo, total, creados, rechazados, detalle, actor, created_at)
    VALUES (?, 'control_luxe', ?, ?, 0, ?, 'importador', ?)
    ON CONFLICT(id) DO UPDATE SET total = excluded.total, creados = excluded.creados, detalle = excluded.detalle, created_at = excluded.created_at`)
    .run(jobId, total, result.orders + result.payments + result.expenses, JSON.stringify(result), now);

  db.exec('COMMIT');
} catch (err) {
  db.exec('ROLLBACK');
  console.error('Error al importar; no se guardó ningún cambio:', err.message);
  process.exit(1);
}

const dbSummary = db.prepare(`SELECT
    COUNT(*) AS pedidos,
    ROUND(SUM(CASE WHEN precio_total > 0 THEN precio_total ELSE precio * cantidad END), 2) AS ventas,
    ROUND(SUM(costo_productos + costo_envio + otros_costos), 2) AS costos,
    ROUND(SUM(anticipo), 2) AS anticipo
  FROM custom_orders WHERE is_demo = 0`).get();
const paySummary = db.prepare('SELECT COUNT(*) AS n, ROUND(SUM(monto), 2) AS total FROM order_payments WHERE is_demo = 0').get();
const expSummary = db.prepare('SELECT COUNT(*) AS n, ROUND(SUM(valor), 2) AS total FROM expenses WHERE is_demo = 0').get();

console.log('Importación Control General Luxe 2026');
console.log('  Base de datos:', DB_PATH);
console.log('  Cuentas: ' + accounts.length + ' (nuevas ' + result.accountsCreated + ', actualizadas ' + result.accountsUpdated + ')');
console.log('  Pedidos:', result.orders, '| Abonos:', result.payments, '| Gastos:', result.expenses);
console.log('  BD pedidos reales:', dbSummary.pedidos, '| ventas:', dbSummary.ventas, '| costos directos:', dbSummary.costos, '| anticipos:', dbSummary.anticipo);
console.log('  BD abonos reales:', paySummary.n, '| total cobrado:', paySummary.total);
console.log('  BD gastos reales:', expSummary.n, '| total gastos:', expSummary.total);

const expected = payload.totales || {};
const checks = [
  ['Ventas registradas', expected.ventasRegistradas, dbSummary.ventas],
  ['Cobros recibidos', expected.cobrosRecibidos, paySummary.total],
  ['Costos directos', expected.costosDirectos, dbSummary.costos],
  ['Gastos operativos', expected.gastosOperativos, expSummary.total],
  ['Utilidad estimada', expected.utilidadEstimada, round2(dbSummary.ventas - dbSummary.costos - expSummary.total)]
].filter((c) => typeof c[1] === 'number');
let bad = 0;
for (const [label, want, got] of checks) {
  if (Math.abs(want - got) > 0.011) {
    bad += 1;
    console.error('  DISCREPANCIA ' + label + ': esperado ' + want + ', en BD ' + got);
  }
}
if (Math.abs(dbSummary.anticipo - paySummary.total) > 0.011) {
  bad += 1;
  console.error('  DISCREPANCIA: anticipos de pedidos (' + dbSummary.anticipo + ') != abonos (' + paySummary.total + ')');
}
if (bad) {
  console.error('La verificación posterior a la carga encontró ' + bad + ' discrepancia(s).');
  process.exit(2);
}
console.log('  Verificación contra RESUMEN: OK');
if (typeof db.close === 'function') db.close();
