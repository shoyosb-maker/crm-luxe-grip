#!/usr/bin/env node
/**
 * Estima ciudad y estado de las cuentas reales que no tienen ubicación,
 * usando el código de área de su teléfono de EE. UU. (ver server/areacodes.js).
 * No sobrescribe ubicaciones capturadas manualmente ni teléfonos que no sean
 * números estadounidenses de 10 dígitos. Idempotente.
 *
 * Uso:
 *   DB_PATH=/ruta/crm.db node --experimental-sqlite tools/enrich_locations.mjs [--dry-run]
 */
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
const { db, DB_PATH } = require('../server/db.js');
const areacodes = require('../server/areacodes.js');

const dryRun = process.argv.includes('--dry-run');
const rows = db.prepare("SELECT id, nombre, telefono, ciudad, estado FROM accounts WHERE is_demo = 0 AND (ciudad IS NULL OR trim(ciudad) = '') AND (estado IS NULL OR trim(estado) = '') ORDER BY id").all();
const update = db.prepare('UPDATE accounts SET ciudad = ?, estado = ?, ubicacion_estimada = 1 WHERE id = ?');

let updated = 0;
const skipped = [];
if (!dryRun) db.exec('BEGIN IMMEDIATE');
try {
  for (const row of rows) {
    const ubic = areacodes.lookup(row.telefono);
    if (!ubic) {
      skipped.push(row.id + ' · ' + row.nombre + ' · teléfono no reconocido como EE. UU. de 10 dígitos');
      continue;
    }
    if (!dryRun) update.run(ubic.ciudad, ubic.estado, row.id);
    updated += 1;
  }
  if (!dryRun) db.exec('COMMIT');
} catch (err) {
  if (!dryRun) db.exec('ROLLBACK');
  throw err;
}

console.log(`${dryRun ? '[simulación] ' : ''}Ubicaciones estimadas: ${updated} de ${rows.length} cuentas sin ubicación (${DB_PATH})`);
if (skipped.length) {
  console.log(`Sin estimar (${skipped.length}):`);
  skipped.forEach((s) => console.log('  - ' + s));
}
