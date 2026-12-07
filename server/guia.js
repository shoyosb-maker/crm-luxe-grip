'use strict';

/**
 * Guía de envío en PDF (102 x 152 mm / 4 x 6 in), generada en el servidor
 * sin dependencias: texto Helvetica y barcode Code128-B vectorial.
 *
 * buildGuidePdf({ numero, guia, codigo, transportista, servicio, estado,
 *                 peso, items, valor, eta, creado, destino, origen, trackingUrl })
 *   -> Buffer con el PDF listo para guardar o enviar.
 */

// Anchos de cada símbolo Code128 (6 elementos alternando barra/espacio).
const CODE128 = [
  '212222', '222122', '222221', '121223', '121322', '131222', '122213', '122312',
  '132212', '221213', '221312', '231212', '112232', '122132', '122231', '113222',
  '123122', '123221', '223211', '221132', '221231', '213212', '223112', '312131',
  '311222', '321122', '321221', '312212', '322112', '322211', '212123', '212321',
  '232121', '111323', '131123', '131321', '112313', '132113', '132311', '211313',
  '231113', '231311', '112133', '112331', '132131', '113123', '113321', '133121',
  '313121', '211331', '231131', '213113', '213311', '213131', '311123', '311321',
  '331121', '312113', '312311', '332111', '314111', '221411', '431111', '111224',
  '111422', '121124', '121421', '141122', '141221', '112214', '112412', '122114',
  '122411', '142112', '142211', '241211', '221114', '413111', '241112', '134111',
  '111242', '121142', '121241', '114212', '124112', '124211', '411212', '421112',
  '421211', '212141', '214121', '412121', '111143', '111341', '131141', '114113',
  '114311', '411113', '411311', '113141', '114131', '311141', '411131', '211412',
  '211214', '211232', '2331112'
];

/** Codewords Code128-B con checksum y símbolo de parada. */
function code128Codes(value) {
  const clean = String(value || '').replace(/[^\x20-\x7E]/g, '');
  if (!clean) return [];
  const codes = [104];
  let sum = 104;
  for (let i = 0; i < clean.length; i++) {
    const code = clean.charCodeAt(i) - 32;
    codes.push(code);
    sum += code * (i + 1);
  }
  codes.push(sum % 103);
  codes.push(106);
  return codes;
}

/** WinAnsi: se descartan los caracteres que la fuente estándar no imprime. */
function latin(value) {
  return String(value === undefined || value === null ? '' : value)
    .replace(/[\u2018\u2019]/g, "'")
    .replace(/[\u201C\u201D]/g, '"')
    .replace(/[\u2013\u2014]/g, '-')
    .replace(/\u00A0/g, ' ')
    .replace(/[^\x09\x0A\x0D\x20-\x7E\u00A1-\u00FF]/g, '');
}

function pdfEscape(value) {
  return latin(value).replace(/\\/g, '\\\\').replace(/\(/g, '\\(').replace(/\)/g, '\\)');
}

const INK = [0.106, 0.102, 0.09];
const GOLD = [0.69, 0.553, 0.247];
const MUTED = [0.42, 0.4, 0.37];
const CREAM = [0.984, 0.968, 0.925];

/** Ancho aproximado del texto (fuentes estándar, sin métricas reales). */
function textWidth(value, size, bold) {
  return latin(value).length * size * (bold ? 0.56 : 0.5);
}

/** Corta el texto en líneas que quepan en `width` puntos. */
function wrap(value, width, size, bold, maxLines) {
  const words = latin(value).split(/\s+/).filter(Boolean);
  const lines = [];
  let line = '';
  for (const word of words) {
    const next = line ? line + ' ' + word : word;
    if (textWidth(next, size, bold) > width && line) {
      lines.push(line);
      line = word;
      if (maxLines && lines.length >= maxLines) break;
    } else {
      line = next;
    }
  }
  if (line && (!maxLines || lines.length < maxLines)) lines.push(line);
  if (maxLines && lines.length > maxLines) lines.length = maxLines;
  return lines.length ? lines : [''];
}

/** Recorta el texto con ".." para que quepa en `width` puntos. */
function fitText(value, width, size) {
  let txt = latin(value);
  if (textWidth(txt, size, false) <= width) return txt;
  while (txt.length > 4 && textWidth(txt + '..', size, false) > width) txt = txt.slice(0, -1);
  return txt + '..';
}

function fecha(value) {
  if (!value) return '—';
  const d = new Date(value);
  if (Number.isNaN(d.getTime())) return '—';
  const dd = String(d.getDate()).padStart(2, '0');
  const mm = String(d.getMonth() + 1).padStart(2, '0');
  return dd + '/' + mm + '/' + d.getFullYear();
}

function money(value) {
  const n = Number(value) || 0;
  return n ? '$' + n.toLocaleString('en-US', { maximumFractionDigits: 2 }) : '—';
}

function buildGuidePdf(guide) {
  const g = guide || {};
  const destino = g.destino || {};
  const origen = g.origen || {};
  const codigo = String(g.codigo || g.guia || '').replace(/[^A-Za-z0-9]/g, '');
  const W = 288;
  const H = 432;
  const M = 18;
  const inner = W - M * 2;
  const ops = [];

  const fill = (rgb) => rgb.map((v) => v.toFixed(3)).join(' ') + ' rg';
  const stroke = (rgb) => rgb.map((v) => v.toFixed(3)).join(' ') + ' RG';
  const text = (x, y, size, font, color, value) => {
    ops.push('BT ' + fill(color) + ' /' + font + ' ' + size + ' Tf 1 0 0 1 ' + x.toFixed(2) + ' ' + y.toFixed(2) + ' Tm (' + pdfEscape(value) + ') Tj ET');
  };
  const line = (x1, y1, x2, y2, width, rgb) => {
    ops.push(stroke(rgb) + ' ' + width + ' w ' + x1.toFixed(2) + ' ' + y1.toFixed(2) + ' m ' + x2.toFixed(2) + ' ' + y2.toFixed(2) + ' l S');
  };

  // Fondo crema + marco.
  ops.push(fill(CREAM) + ' 0 0 ' + W + ' ' + H + ' re f');
  ops.push(stroke(GOLD) + ' 1.2 w ' + (M - 6) + ' ' + (M - 6) + ' ' + (inner + 12) + ' ' + (H - (M - 6) * 2) + ' re S');

  let y = H - M - 6;

  // Cabecera
  text(M, y - 8, 9, 'F2', INK, 'LUXE GRIP AND');
  text(M, y - 18, 7.5, 'F2', GOLD, 'CATTLE BRAND');
  text(W - M - textWidth('GUÍA DE ENVÍO', 12, true), y - 8, 12, 'F2', INK, 'GUÍA DE ENVÍO');
  text(W - M - textWidth('SHIPPING MANIFEST', 6, false), y - 16, 6, 'F1', MUTED, 'SHIPPING MANIFEST');
  y -= 26;
  line(M, y, W - M, y, 0.8, GOLD);

  // Origen / destino
  const colW = (inner - 12) / 2;
  const col2 = M + colW + 12;
  y -= 12;
  text(M, y, 6.5, 'F2', MUTED, 'ORIGEN');
  text(col2, y, 6.5, 'F2', MUTED, 'DESTINO');
  y -= 12;
  const origenLineas = [origen.nombre || '', origen.linea1 || '', origen.ciudad || '', origen.telefono || ''].filter(Boolean);
  const destinoLineas = [destino.cuenta || '', destino.contacto || '', destino.linea1 || '', destino.ciudad || '', destino.telefono || ''].filter(Boolean);
  const origenTxt = origenLineas.flatMap((v, i) => wrap(v, colW, i === 0 ? 8.5 : 7.5, i === 0, 2));
  const destinoTxt = destinoLineas.flatMap((v, i) => wrap(v, colW, i === 0 ? 8.5 : 7.5, i === 0, 0));
  const filas = Math.max(origenTxt.length, destinoTxt.length);
  for (let i = 0; i < filas; i++) {
    if (origenTxt[i]) text(M, y - i * 10, i === 0 ? 8.5 : 7.5, i === 0 ? 'F2' : 'F1', INK, origenTxt[i]);
    if (destinoTxt[i]) text(col2, y - i * 10, i === 0 ? 8.5 : 7.5, i === 0 ? 'F2' : 'F1', INK, destinoTxt[i]);
  }
  y -= filas * 10 + 6;
  line(M, y, W - M, y, 0.5, GOLD);

  // Número de guía + barcode
  y -= 13;
  text(M, y, 6.5, 'F2', MUTED, 'Nº DE GUÍA · TRACKING NO.');
  const carrier = [g.transportista, g.servicio].filter(Boolean).join(' · ');
  text(W - M - textWidth(carrier, 6.5, true), y, 6.5, 'F2', GOLD, carrier);
  y -= 18;
  const guiaTxt = String(g.guia || '—');
  text(M, y, 13, 'F3', INK, guiaTxt);
  y -= 10;

  const codes = code128Codes(codigo);
  if (codes.length) {
    let modules = 0;
    for (const code of codes) {
      const pattern = CODE128[code] || '';
      for (let i = 0; i < pattern.length; i++) modules += Number(pattern.charAt(i));
    }
    const quiet = 10;
    const total = modules + quiet * 2;
    const moduleW = Math.min(1.7, inner / total);
    const barH = 52;
    const top = y - 6;
    const base = top - barH;
    let x = M + (inner - total * moduleW) / 2 + quiet * moduleW;
    for (const code of codes) {
      const pattern = CODE128[code] || '';
      for (let i = 0; i < pattern.length; i++) {
        const w = Number(pattern.charAt(i)) * moduleW;
        if (i % 2 === 0) ops.push(fill(INK) + ' ' + x.toFixed(2) + ' ' + base.toFixed(2) + ' ' + w.toFixed(2) + ' ' + barH + ' re f');
        x += w;
      }
    }
    y = base - 10;
    text(M + (inner - textWidth(codigo, 7.5, true)) / 2, y, 7.5, 'F3', MUTED, codigo);
  y -= 8;
  }

  line(M, y, W - M, y, 0.5, GOLD);

  // Datos del envío
  const meta = [
    ['Envío', g.numero || '—'],
    ['Fecha', fecha(g.creado)],
    ['Entrega estimada', fecha(g.eta)],
    ['Transportista', [g.transportista, g.servicio].filter(Boolean).join(' · ') || '—'],
    ['Peso / medidas', g.peso || '—'],
    ['Valor declarado', money(g.valor)],
    ['Estado', g.estado || '—'],
    ['Contenido', g.items || '—']
  ];
  y -= 12;
  const halfW = inner / 2;
  for (let i = 0; i < meta.length; i += 2) {
    const fila = meta.slice(i, i + 2);
    let alto = 10;
    fila.forEach(([etiqueta, valor], col) => {
      const x = M + col * halfW;
      const valorTxt = wrap(valor, halfW - 8, 7.5, false, 2);
      text(x, y, 6, 'F2', MUTED, etiqueta.toUpperCase());
      valorTxt.forEach((t, n) => text(x, y - 9 - n * 8.5, 7.5, 'F1', INK, t));
      alto = Math.max(alto, 9 + valorTxt.length * 8.5);
    });
    y -= alto + 4;
  }

  // Firma de recibido: ocupa el espacio libre de la etiqueta.
  const pie = M + 26;
  const libre = y - 12 - pie;
  if (libre > 26) {
    const alto = libre - 2;
    ops.push(stroke(GOLD) + ' 0.5 w ' + M + ' ' + pie + ' ' + inner + ' ' + alto + ' re S');
    text(M + 8, pie + alto - 12, 6, 'F2', MUTED, 'RECIBIDO POR · RECEIVED BY');
    const mitad = (inner - 24) / 2;
    line(M + 8, pie + 13, M + 8 + mitad, pie + 13, 0.5, MUTED);
    line(M + 16 + mitad, pie + 13, W - M - 8, pie + 13, 0.5, MUTED);
    text(M + 8, pie + 5, 5.5, 'F1', MUTED, 'Nombre / Name');
    text(M + 16 + mitad, pie + 5, 5.5, 'F1', MUTED, 'Fecha / Date');
  }

  // Pie
  line(M, M + 20, W - M, M + 20, 0.5, GOLD);
  const marca = 'Luxe Grip CRM';
  const marcaW = textWidth(marca, 6, false);
  const url = String(g.trackingUrl || '').replace(/^https?:\/\//, '');
  if (url) {
    text(M, M + 11, 5.5, 'F1', MUTED, fitText('Rastrea en: ' + url, inner - marcaW - 10, 5.5));
  }
  text(W - M - marcaW, M + 11, 6, 'F1', GOLD, marca);

  const content = Buffer.from(ops.join('\n'), 'latin1');
  const objs = [
    '<< /Type /Catalog /Pages 2 0 R >>',
    '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
    '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 ' + W + ' ' + H + '] /Resources << /Font << /F1 5 0 R /F2 6 0 R /F3 7 0 R >> >> /Contents 4 0 R >>',
    null,
    '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
    '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>',
    '<< /Type /Font /Subtype /Type1 /BaseFont /Courier-Bold /Encoding /WinAnsiEncoding >>'
  ];

  const chunks = [];
  let offset = 0;
  const push = (buf) => { chunks.push(buf); offset += buf.length; };
  push(Buffer.from('%PDF-1.4\n%\xE2\xE3\xCF\xD3\n', 'latin1'));

  const offsets = [];
  objs.forEach((obj, idx) => {
    offsets.push(offset);
    push(Buffer.from((idx + 1) + ' 0 obj\n', 'latin1'));
    if (idx === 3) {
      push(Buffer.from('<< /Length ' + content.length + ' >>\nstream\n', 'latin1'));
      push(content);
      push(Buffer.from('\nendstream', 'latin1'));
    } else {
      push(Buffer.from(obj, 'latin1'));
    }
    push(Buffer.from('\nendobj\n', 'latin1'));
  });

  const xrefStart = offset;
  let xref = 'xref\n0 ' + (objs.length + 1) + '\n0000000000 65535 f \n';
  for (const off of offsets) xref += String(off).padStart(10, '0') + ' 00000 n \n';
  push(Buffer.from(xref, 'latin1'));
  push(Buffer.from('trailer\n<< /Size ' + (objs.length + 1) + ' /Root 1 0 R >>\nstartxref\n' + xrefStart + '\n%%EOF\n', 'latin1'));

  return Buffer.concat(chunks);
}

module.exports = { buildGuidePdf, code128Codes };
