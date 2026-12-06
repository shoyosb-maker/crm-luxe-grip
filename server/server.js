'use strict';

/**
 * API HTTP del CRM.
 * Escucha solo en 127.0.0.1; nginx publica /api/ en HTTPS.
 */

const http = require('node:http');
const api = require('./api');

const PORT = Number(process.env.PORT || 8787);
const HOST = process.env.HOST || '127.0.0.1';
const MAX_BODY = 8 * 1024 * 1024;

function json(res, status, payload) {
  const body = JSON.stringify(payload);
  res.writeHead(status, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
    'Cache-Control': 'no-store'
  });
  res.end(body);
}

function readBody(req) {
  return new Promise((resolve, reject) => {
    let size = 0;
    const chunks = [];
    req.on('data', (chunk) => {
      size += chunk.length;
      if (size > MAX_BODY) {
        reject(new Error('El cuerpo de la petición es demasiado grande'));
        req.destroy();
        return;
      }
      chunks.push(chunk);
    });
    req.on('end', () => resolve(Buffer.concat(chunks).toString('utf8')));
    req.on('error', reject);
  });
}

const server = http.createServer(async (req, res) => {
  const started = Date.now();
  const url = new URL(req.url, 'http://localhost');
  const pathname = url.pathname;

  try {
    if (pathname === '/api/health' && req.method === 'GET') {
      return json(res, 200, api.health());
    }

    if (!pathname.startsWith('/api/')) {
      return json(res, 404, { error: 'Ruta no encontrada' });
    }

    if (!pathname.startsWith('/api/rpc/')) {
      return json(res, 404, { error: 'Ruta no encontrada' });
    }

    if (req.method !== 'POST') {
      return json(res, 405, { error: 'Usa POST' });
    }

    const method = decodeURIComponent(pathname.slice('/api/rpc/'.length));
    const fn = api[method];
    if (typeof fn !== 'function' || method === 'health') {
      return json(res, 404, { error: `Método no disponible: ${method}` });
    }

    const raw = await readBody(req);
    let payload = null;
    if (raw) {
      try {
        payload = JSON.parse(raw.replace(/^\uFEFF/, ''));
      } catch (err) {
        return json(res, 400, { error: 'JSON inválido' });
      }
    }

    const result = fn(payload);
    console.log(`${method} ok ${Date.now() - started}ms`);
    return json(res, 200, { result });
  } catch (err) {
    const message = (err && err.message) || 'Error interno';
    const status = /no encontrad|no válid|escribe|completa|agrega|no disponible|supera/i.test(message) ? 400 : 500;
    console.error(`${req.method} ${req.url} -> ${status}: ${message}`);
    return json(res, status, { error: message });
  }
});

server.listen(PORT, HOST, () => {
  console.log(`API Luxe Grip escuchando en http://${HOST}:${PORT}`);
});

function shutdown(signal) {
  console.log(`Cerrando por ${signal}`);
  server.close(() => process.exit(0));
  setTimeout(() => process.exit(0), 5000);
}

process.on('SIGTERM', () => shutdown('SIGTERM'));
process.on('SIGINT', () => shutdown('SIGINT'));
