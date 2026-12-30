//! Dominio de pedidos personalizados, inventario, envíos, bodega e informes.
//! Portado desde `server/api.js`, `server/ops.js` y `server/usps.js`.
//! Solo depende de los módulos Rust ya migrados (db, util, error, config, users).

use crate::config;
use crate::db;
use crate::error::{AppError, AppResult};
use crate::util;
use crate::users::Actor;
use chrono::{SecondsFormat, Utc};
use rand::Rng;
use regex::Regex;
use rusqlite::params;
use rusqlite::types::Value as SqlValue;
use serde_json::{json, Map, Value};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

/* ------------------------------------------------------------------ */
/* Constantes de pedidos y archivos                                    */
/* ------------------------------------------------------------------ */

const CUSTOM_ORDER_STATES: &[&str] = &["Recibido", "Diseño", "Aprobado", "En producción", "Listo", "Enviado", "Cancelado"];
const CUSTOM_ORDER_PRIORITIES: &[&str] = &["Normal", "Alta", "Urgente"];
const CUSTOM_ORDER_MATERIALS: &[&str] = &[
    "Acero inoxidable", "Cobre", "Latón", "Alpaca", "Plata .925",
    "Cuero vacuno", "Cuero vegano", "Nogal", "Encino", "Resina epóxica",
    "Acrílico", "Cerámica", "Vidrio", "Textil",
];
const MAX_IMAGE_BYTES: usize = 3 * 1024 * 1024;
const MAX_FILE_BYTES: usize = 12 * 1024 * 1024;

const FILE_MIME: &[(&str, &str)] = &[
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("webp", "image/webp"),
    ("gif", "image/gif"),
    ("svg", "image/svg+xml"),
    ("pdf", "application/pdf"),
    ("ai", "application/postscript"),
    ("eps", "application/postscript"),
    ("ps", "application/postscript"),
];

const FILE_EXT_BY_MIME: &[(&str, &str)] = &[
    ("image/png", "png"),
    ("image/jpeg", "jpg"),
    ("image/webp", "webp"),
    ("image/gif", "gif"),
    ("image/svg+xml", "svg"),
    ("application/pdf", "pdf"),
    ("application/postscript", "ai"),
    ("application/illustrator", "ai"),
    ("application/eps", "eps"),
    ("application/x-eps", "eps"),
];

pub fn shipping_options() -> Value {
    json!([
        { "id": "ground", "nombre": "USPS Ground", "precio": 180, "detalle": "3-5 días" },
        { "id": "priority", "nombre": "USPS Priority", "precio": 420, "detalle": "1-2 días" },
        { "id": "express", "nombre": "Express", "precio": 890, "detalle": "24 h" }
    ])
}

fn progress_of(state: &str) -> f64 {
    match state {
        "Recibido" => 10.0,
        "Diseño" => 30.0,
        "Aprobado" => 45.0,
        "En producción" => 70.0,
        "Listo" => 90.0,
        "Enviado" => 100.0,
        "Cancelado" => 0.0,
        _ => -1.0,
    }
}

/* ------------------------------------------------------------------ */
/* Utilidades comunes                                                  */
/* ------------------------------------------------------------------ */

fn env_flag() -> i64 {
    config::env_flag()
}

fn is_demo_of(row: &Value) -> bool {
    util::truthy(row.get("is_demo"))
}

fn row_matches_env(row: &Value) -> bool {
    is_demo_of(row) == (env_flag() == 1)
}

fn fv(row: &Value, key: &str) -> Value {
    row.get(key).cloned().unwrap_or(Value::Null)
}

fn txt_or(row: &Value, key: &str, fallback: &str) -> String {
    let v = util::s(row, key);
    if v.is_empty() { fallback.to_string() } else { v }
}

fn pick_str(payload: &Value, keys: &[&str]) -> String {
    for key in keys {
        if let Some(v) = payload.get(*key) {
            if util::truthy(Some(v)) {
                return util::js_string(v);
            }
        }
    }
    String::new()
}

fn present(payload: &Value, key: &str) -> bool {
    payload.get(key).is_some()
}

/// Serde serializa 2.0 como `2.0`; JS JSON lo serializa como `2`. Normalizamos.
fn jnum(v: f64) -> Value {
    if !v.is_finite() {
        return json!(0);
    }
    if v.fract() == 0.0 && v.abs() < 9_007_199_254_740_992.0 {
        json!(v as i64)
    } else {
        json!(v)
    }
}

fn fmt_num(v: f64) -> String {
    if !v.is_finite() {
        return "0".to_string();
    }
    if v.fract() == 0.0 && v.abs() < 9_007_199_254_740_992.0 {
        format!("{}", v as i64)
    } else {
        format!("{}", v)
    }
}

fn text_of(value: &Value, max: usize) -> String {
    util::text(util::js_string(value), max)
}

fn text_payload(payload: &Value, key: &str, max: usize) -> String {
    util::text(util::s(payload, key), max)
}

fn parse_js_float(raw: &str) -> f64 {
    let clean = raw.trim().replace(',', ".");
    if let Ok(v) = clean.parse::<f64>() {
        if v.is_finite() {
            return v;
        }
    }
    let bytes = clean.as_bytes();
    let mut end = 0usize;
    let mut seen_dot = false;
    let mut seen_digit = false;
    if end < bytes.len() && (bytes[end] == b'+' || bytes[end] == b'-') {
        end += 1;
    }
    while end < bytes.len() {
        let b = bytes[end];
        if b.is_ascii_digit() {
            seen_digit = true;
            end += 1;
        } else if b == b'.' && !seen_dot {
            seen_dot = true;
            end += 1;
        } else {
            break;
        }
    }
    if seen_digit {
        if let Ok(v) = clean[..end].parse::<f64>() {
            if v.is_finite() {
                return v;
            }
        }
    }
    0.0
}

fn env_row(table: &str, id: &str, label: &str) -> AppResult<Value> {
    let row = db::query_one(&format!("SELECT * FROM {table} WHERE id = ?"), params![id])?;
    let Some(row) = row else {
        return Err(AppError::bad(format!("{label} no encontrado")));
    };
    if !row_matches_env(&row) {
        let entorno = if is_demo_of(&row) { "simulación" } else { "real" };
        return Err(AppError::bad(format!("{label} pertenece al otro entorno ({entorno})")));
    }
    Ok(row)
}

fn find_order(id: &str) -> AppResult<Option<Value>> {
    let row = db::query_one("SELECT * FROM custom_orders WHERE id = ?", params![id])?;
    Ok(match row {
        Some(r) if row_matches_env(&r) => Some(r),
        _ => None,
    })
}

fn find_shipment_row(id: &str) -> AppResult<Value> {
    let row = db::query_one("SELECT * FROM shipments WHERE id = ?", params![id])?;
    let Some(row) = row else {
        return Err(AppError::bad("Envío no encontrado"));
    };
    if !row_matches_env(&row) {
        return Err(AppError::bad("Envío no encontrado"));
    }
    Ok(row)
}

fn is_email(value: &str) -> bool {
    let v = value.trim();
    Regex::new(r#"^[^\s@<>()\[\]\\,;:"]+@[^\s@<>()\[\]\\,;:"]+\.[A-Za-z]{2,}$"#)
        .map(|re| re.is_match(v))
        .unwrap_or(false)
}

fn encode_uri_component(value: &str) -> String {
    let mut out = String::new();
    for b in value.bytes() {
        let c = b as char;
        if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '!' | '~' | '*' | '\'' | '(' | ')') {
            out.push(c);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

fn alnum_only(value: &str) -> String {
    value.chars().filter(|c| c.is_ascii_alphanumeric()).collect()
}

fn base36(mut n: u64) -> String {
    if n == 0 {
        return "0".to_string();
    }
    let digits = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let mut out = Vec::new();
    while n > 0 {
        out.push(digits[(n % 36) as usize] as char);
        n /= 36;
    }
    out.into_iter().rev().collect()
}

fn iso_from_ms(ms: i64) -> String {
    chrono::DateTime::<Utc>::from_timestamp_millis(ms)
        .map(|d| d.to_rfc3339_opts(SecondsFormat::Millis, true))
        .unwrap_or_default()
}

fn iso_in_days(days: i64) -> String {
    (Utc::now() + chrono::Duration::days(days)).to_rfc3339_opts(SecondsFormat::Millis, true)
}

/* ------------------------------------------------------------------ */
/* Archivos de diseño                                                  */
/* ------------------------------------------------------------------ */

fn clean_file_name(value: &str) -> String {
    let normalized = value.replace('\\', "/");
    let base = normalized.rsplit('/').next().unwrap_or("");
    let clean: String = base
        .chars()
        .filter(|c| {
            !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') && (*c as u32) >= 0x20
        })
        .collect();
    let trimmed = clean.trim();
    let sliced: String = trimmed.chars().take(140).collect();
    if sliced.is_empty() { "archivo".to_string() } else { sliced }
}

fn extension_of(name: &str) -> String {
    let lower = name.to_lowercase();
    if let Some(pos) = lower.rfind('.') {
        let ext = &lower[pos + 1..];
        if !ext.is_empty() && ext.len() <= 8 && ext.chars().all(|c| c.is_ascii_alphanumeric()) {
            return ext.to_string();
        }
    }
    String::new()
}

fn file_mime_for(ext: &str) -> Option<&'static str> {
    FILE_MIME.iter().find(|(e, _)| *e == ext).map(|(_, m)| *m)
}

fn ext_by_mime(mime: &str) -> Option<&'static str> {
    FILE_EXT_BY_MIME.iter().find(|(m, _)| *m == mime).map(|(_, e)| *e)
}

fn file_view(row: &Value) -> Value {
    let ext = util::s(row, "ext");
    let mime = {
        let m = util::s(row, "mime");
        if !m.is_empty() {
            m
        } else if let Some(m) = file_mime_for(&ext) {
            m.to_string()
        } else {
            "application/octet-stream".to_string()
        }
    };
    let kind = if mime.starts_with("image/") {
        "imagen"
    } else if mime == "application/pdf" {
        "pdf"
    } else {
        "vector"
    };
    let url = format!("/api/files/{}", encode_uri_component(&util::s(row, "id")));
    json!({
        "id": fv(row, "id"),
        "orderId": fv(row, "order_id"),
        "nombre": fv(row, "nombre"),
        "mime": mime,
        "ext": fv(row, "ext"),
        "bytes": jnum(util::n(row, "bytes")),
        "kind": kind,
        "previewable": kind != "vector",
        "url": url,
        "inlineUrl": format!("{url}?inline=1"),
        "downloadUrl": format!("{url}?download=1"),
        "created_at": fv(row, "created_at")
    })
}

fn files_for_order(order_id: &str) -> AppResult<Vec<Value>> {
    let rows = db::query_all(
        "SELECT * FROM order_files WHERE order_id = ? ORDER BY created_at",
        params![order_id],
    )?;
    Ok(rows.iter().map(file_view).collect())
}

fn attachment_kind(mime: &str) -> &'static str {
    let m = mime.to_lowercase();
    if m.starts_with("image/") {
        "imagen"
    } else if m.starts_with("audio/") {
        "audio"
    } else {
        "documento"
    }
}

fn attachment_view(row: &Value) -> Value {
    let url = format!("/api/files/{}", encode_uri_component(&util::s(row, "id")));
    let kind = {
        let k = util::s(row, "kind");
        if !k.is_empty() { k } else { attachment_kind(&util::s(row, "mime")).to_string() }
    };
    json!({
        "id": fv(row, "id"),
        "scope": fv(row, "scope"),
        "refId": txt_or(row, "ref_id", ""),
        "nombre": fv(row, "nombre"),
        "mime": fv(row, "mime"),
        "ext": fv(row, "ext"),
        "bytes": jnum(util::n(row, "bytes")),
        "kind": kind,
        "url": url,
        "inlineUrl": format!("{url}?inline=1"),
        "downloadUrl": format!("{url}?download=1"),
        "created_at": fv(row, "created_at")
    })
}

fn attachment_row(id: &str) -> AppResult<Option<Value>> {
    db::query_one("SELECT * FROM attachments WHERE id = ?", params![id])
}

struct FileMeta {
    row: Value,
    file_path: PathBuf,
}

fn file_meta(id: &str) -> AppResult<Option<FileMeta>> {
    if let Some(row) = db::query_one("SELECT * FROM order_files WHERE id = ?", params![id])? {
        let file_path = db::files_dir().join(format!("{}.{}", util::s(&row, "id"), util::s(&row, "ext")));
        return Ok(Some(FileMeta { row, file_path }));
    }
    if let Some(att) = attachment_row(id)? {
        let file_path = db::files_dir().join(format!("{}.{}", util::s(&att, "id"), util::s(&att, "ext")));
        return Ok(Some(FileMeta { row: att, file_path }));
    }
    Ok(None)
}

fn unlink_quiet(file_path: &PathBuf) {
    if let Err(err) = std::fs::remove_file(file_path) {
        if err.kind() != std::io::ErrorKind::NotFound {
            eprintln!("No se pudo borrar {}: {}", file_path.display(), err);
        }
    }
}

fn remove_files_for_order(order_id: &str) -> AppResult<()> {
    let rows = db::query_all("SELECT * FROM order_files WHERE order_id = ?", params![order_id])?;
    for row in rows {
        let path = db::files_dir().join(format!("{}.{}", util::s(&row, "id"), util::s(&row, "ext")));
        unlink_quiet(&path);
    }
    db::execute("DELETE FROM order_files WHERE order_id = ?", params![order_id])?;
    Ok(())
}

fn parse_file_data(value: &str) -> AppResult<Vec<u8>> {
    let comma = value.find(',').ok_or_else(|| AppError::bad("El archivo no llegó completo"))?;
    let header = &value[..comma];
    let payload = &value[comma + 1..];
    let is_base64 = header.to_lowercase().contains(";base64");
    let buffer: Vec<u8> = if is_base64 {
        util::b64decode(payload).map_err(|_| AppError::bad("El archivo no llegó completo"))?
    } else {
        percent_encoding::percent_decode_str(payload)
            .decode_utf8()
            .map_err(|_| AppError::bad("El archivo no llegó completo"))?
            .to_string()
            .into_bytes()
    };
    if buffer.is_empty() {
        return Err(AppError::bad("El archivo está vacío"));
    }
    if buffer.len() > MAX_FILE_BYTES {
        return Err(AppError::bad("El archivo supera el límite de 12 MB"));
    }
    Ok(buffer)
}

fn write_new_file(path: &PathBuf, bytes: &[u8]) -> AppResult<()> {
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o640);
    }
    use std::io::Write;
    let mut file = opts.open(path)?;
    file.write_all(bytes)?;
    Ok(())
}

pub fn upload_order_file(payload: &Value) -> AppResult<Value> {
    let order_id = pick_str(payload, &["orderId", "ordenId"]);
    let order = find_order(&order_id)?.ok_or_else(|| AppError::bad("Pedido no encontrado"))?;

    let nombre = clean_file_name(&pick_str(payload, &["nombre", "name"]));
    let mut ext = extension_of(&nombre);
    if file_mime_for(&ext).is_none() {
        let mime = util::s(payload, "mime").to_lowercase();
        match ext_by_mime(&mime) {
            Some(guessed) => ext = guessed.to_string(),
            None => {
                return Err(AppError::bad(
                    "Formato no permitido. Usa PNG, JPG, WEBP, SVG, PDF, AI o EPS",
                ))
            }
        }
    }

    let data = pick_str(payload, &["data", "dataUrl", "archivo"]);
    let buffer = parse_file_data(&data)?;
    let id = format!("FILE-{}", util::random_hex(9));
    let file_name = format!("{}.{}", id, ext);
    let dir = db::files_dir();
    std::fs::create_dir_all(&dir)?;
    write_new_file(&dir.join(&file_name), &buffer)?;

    let mime = file_mime_for(&ext).unwrap_or("application/octet-stream");
    let now = util::now_iso();
    db::execute(
        "INSERT INTO order_files (id, order_id, nombre, mime, ext, bytes, created_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
        params![id, util::s(&order, "id"), nombre, mime, ext, buffer.len() as i64, now],
    )?;
    let row = db::query_one("SELECT * FROM order_files WHERE id = ?", params![id])?
        .ok_or_else(|| AppError::status(500, "Archivo no encontrado tras guardarlo"))?;
    Ok(json!({ "ok": true, "file": file_view(&row) }))
}

pub fn delete_order_file(payload: &Value) -> AppResult<Value> {
    let id = pick_str(payload, &["id", "fileId"]);
    let meta = file_meta(&id)?.ok_or_else(|| AppError::bad("Archivo no encontrado"))?;
    let order_id = util::s(&meta.row, "order_id");
    if find_order(&order_id)?.is_none() {
        return Err(AppError::bad("El archivo pertenece al otro entorno"));
    }
    unlink_quiet(&meta.file_path);
    db::execute("DELETE FROM order_files WHERE id = ?", params![util::s(&meta.row, "id")])?;
    Ok(json!({ "ok": true }))
}

/* ------------------------------------------------------------------ */
/* Pedidos personalizados: abonos, vistas, CRUD                        */
/* ------------------------------------------------------------------ */

fn payment_view(row: &Value) -> Value {
    json!({
        "id": fv(row, "id"),
        "orderId": txt_or(row, "order_id", ""),
        "fechaPago": txt_or(row, "fecha_pago", ""),
        "monto": jnum(util::round2(util::n(row, "monto"))),
        "metodo": txt_or(row, "metodo", ""),
        "referencia": txt_or(row, "referencia", ""),
        "registradoPor": txt_or(row, "registrado_por", ""),
        "nota": txt_or(row, "nota", "")
    })
}

fn payments_totals() -> AppResult<HashMap<String, f64>> {
    let rows = db::query_all(
        "SELECT order_id, COALESCE(SUM(monto), 0) AS total FROM order_payments WHERE is_demo = ? GROUP BY order_id",
        params![env_flag()],
    )?;
    let mut map = HashMap::new();
    for row in rows {
        map.insert(util::s(&row, "order_id"), util::round2(util::n(&row, "total")));
    }
    Ok(map)
}

fn payments_for(order_id: &str) -> AppResult<Vec<Value>> {
    let rows = db::query_all(
        "SELECT * FROM order_payments WHERE order_id = ? AND is_demo = ? ORDER BY fecha_pago, id",
        params![order_id, env_flag()],
    )?;
    Ok(rows.iter().map(payment_view).collect())
}

fn order_view(row: &Value, pay_totals: Option<&HashMap<String, f64>>) -> AppResult<Value> {
    let id = util::s(row, "id");
    let cantidad = util::n(row, "cantidad").max(1.0);
    let precio = util::n(row, "precio").max(0.0);
    let anticipo = util::n(row, "anticipo").max(0.0);
    let precio_total = util::n(row, "precio_total");
    let total = util::round2(if precio_total > 0.0 { precio_total } else { precio * cantidad });
    let fecha = util::s(row, "fecha_compromiso");
    let dias: Option<i64> = if fecha.is_empty() { None } else { util::days_between(&util::now_iso(), &fecha) };
    let estado_raw = util::s(row, "estado");
    let estado = if estado_raw.is_empty() { "Recibido".to_string() } else { estado_raw.clone() };
    let cerrado = estado_raw == "Enviado" || estado_raw == "Cancelado";
    let files = files_for_order(&id)?;
    let archivos = files.len();
    let abonado = match pay_totals {
        Some(map) => map.get(&id).copied().unwrap_or(0.0),
        None => util::round2(db::scalar_f64(
            "SELECT COALESCE(SUM(monto), 0) AS total FROM order_payments WHERE order_id = ? AND is_demo = ?",
            params![id, env_flag()],
        )),
    };
    let cobrado = util::round2(if abonado > 0.0 { abonado } else { anticipo });
    let saldo = util::round2(total - cobrado);
    let costo_productos = util::round2(util::n(row, "costo_productos"));
    let costo_envio = util::round2(util::n(row, "costo_envio"));
    let otros_costos = util::round2(util::n(row, "otros_costos"));
    let costo_total = util::round2(costo_productos + costo_envio + otros_costos);
    let situacion_cobro = if saldo <= 0.0 {
        "Pagado"
    } else if estado == "Enviado" {
        "Revisar cobro"
    } else if estado == "Listo" {
        "Listo para cobrar"
    } else {
        "Saldo normal / proceso"
    };
    let progreso = if cerrado {
        if estado_raw == "Enviado" { 100.0 } else { 0.0 }
    } else {
        let p = progress_of(&estado_raw);
        if p < 0.0 { 10.0 } else { p }
    };
    let atrasado = !cerrado && dias.map(|d| d < 0).unwrap_or(false);
    let estado_produccion = util::s(row, "estado_produccion");
    let origen = txt_or(row, "origen", "Manual");
    let mut out = Map::new();
    let chunks = [
        json!({
            "id": fv(row, "id"),
            "numero": txt_or(row, "numero", &format!("#{id}")),
            "codigoExcel": txt_or(row, "codigo_excel", ""),
            "accountId": txt_or(row, "account_id", ""),
            "cuenta": txt_or(row, "cuenta", ""),
            "contacto": txt_or(row, "contacto", ""),
            "telefono": txt_or(row, "telefono", ""),
            "producto": txt_or(row, "producto", ""),
            "material": txt_or(row, "material", ""),
            "detalle": txt_or(row, "detalle", ""),
            "cantidad": jnum(cantidad),
            "precio": jnum(precio),
            "anticipo": jnum(anticipo),
            "cobrado": jnum(cobrado),
            "total": jnum(total),
            "saldo": jnum(saldo),
            "situacionCobro": situacion_cobro
        }),
        json!({
            "costoProductos": jnum(costo_productos),
            "costoEnvio": jnum(costo_envio),
            "otrosCostos": jnum(otros_costos),
            "costoTotal": jnum(costo_total),
            "utilidad": jnum(util::round2(total - costo_total)),
            "estado": estado,
            "prioridad": txt_or(row, "prioridad", "Normal"),
            "fecha_compromiso": fecha,
            "fechaVenta": txt_or(row, "fecha_venta", ""),
            "dias_para_entrega": dias,
            "atrasado": atrasado,
            "progreso": jnum(progreso),
            "imagen": txt_or(row, "imagen", ""),
            "boceto": txt_or(row, "boceto", "")
        }),
        json!({
            "notas": txt_or(row, "notas", ""),
            "origen": origen,
            "proveedor": txt_or(row, "proveedor", ""),
            "fechaEnviadaFabricar": txt_or(row, "fecha_enviada_fabricar", ""),
            "fechaEstimada": txt_or(row, "fecha_estimada", ""),
            "fechaListo": txt_or(row, "fecha_listo", ""),
            "fechaEnvio": txt_or(row, "fecha_envio", ""),
            "fechaEntrega": txt_or(row, "fecha_entrega", ""),
            "estadoProduccion": estado_produccion,
            "trackingUps": txt_or(row, "tracking_ups", ""),
            "observacionesProduccion": txt_or(row, "observaciones_produccion", ""),
            "files": files,
            "archivos": archivos,
            "created_at": txt_or(row, "created_at", ""),
            "updated_at": txt_or(row, "updated_at", "")
        })
    ];
    for chunk in chunks {
        if let Value::Object(map) = chunk {
            out.extend(map);
        }
    }
    Ok(Value::Object(out))
}

fn order_is_closed(v: &Value) -> bool {
    let e = util::s(v, "estado");
    e == "Enviado" || e == "Cancelado"
}

fn order_fecha_key(v: &Value) -> i64 {
    let fecha = util::s(v, "fecha_compromiso");
    if fecha.is_empty() {
        return i64::MAX;
    }
    util::parse_dt(&fecha).map(|d| d.timestamp_millis()).unwrap_or(i64::MAX)
}

fn order_sort(a: &Value, b: &Value) -> Ordering {
    let ca = order_is_closed(a);
    let cb = order_is_closed(b);
    if ca != cb {
        return if ca { Ordering::Greater } else { Ordering::Less };
    }
    let ta = order_fecha_key(a);
    let tb = order_fecha_key(b);
    if ta != tb {
        return ta.cmp(&tb);
    }
    let created = |v: &Value| -> i64 {
        let c = util::s(v, "created_at");
        if c.is_empty() { 0 } else { util::parse_dt(&c).map(|d| d.timestamp_millis()).unwrap_or(0) }
    };
    created(b).cmp(&created(a))
}

fn all_orders() -> AppResult<Vec<Value>> {
    let pay_totals = payments_totals()?;
    let rows = db::query_all("SELECT * FROM custom_orders WHERE is_demo = ?", params![env_flag()])?;
    let mut orders = Vec::with_capacity(rows.len());
    for row in &rows {
        orders.push(order_view(row, Some(&pay_totals))?);
    }
    orders.sort_by(order_sort);
    Ok(orders)
}

fn materials_from(orders: &[Value]) -> Vec<Value> {
    let mut map: HashMap<String, (i64, f64)> = HashMap::new();
    for o in orders {
        let raw = util::text(util::s(o, "material"), 0);
        let nombre = if raw.is_empty() { "Sin material definido".to_string() } else { raw };
        let entry = map.entry(nombre).or_insert((0, 0.0));
        entry.0 += 1;
        entry.1 += util::n(o, "cantidad").max(1.0);
    }
    let mut list: Vec<(String, i64, f64)> = map.into_iter().map(|(n, (p, z))| (n, p, z)).collect();
    list.sort_by(|a, b| {
        b.2.partial_cmp(&a.2)
            .unwrap_or(Ordering::Equal)
            .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
    });
    list.into_iter()
        .map(|(nombre, pedidos, piezas)| json!({ "nombre": nombre, "pedidos": pedidos, "piezas": jnum(piezas) }))
        .collect()
}

/* ------------------------------------------------------------------ */
/* Envíos: vista y datos base                                          */
/* ------------------------------------------------------------------ */

fn tracking_url(carrier: &str, guia: &str) -> String {
    let clean = alnum_only(guia);
    if carrier.to_lowercase().starts_with("ups") {
        format!("https://www.ups.com/track?tracknum={clean}")
    } else {
        format!("https://tools.usps.com/go/TrackConfirmAction?tLabels={clean}")
    }
}

fn warehouse_name(id: &str) -> String {
    if id.is_empty() {
        return "Hub Central".to_string();
    }
    match db::query_one("SELECT nombre FROM warehouses WHERE id = ?", params![id]) {
        Ok(Some(row)) => util::s(&row, "nombre"),
        _ => "Hub Central".to_string(),
    }
}

/* ------------------------------------------------------------------ */
/* Operación logística: estados, bodega y ubicaciones                  */
/* ------------------------------------------------------------------ */

const SHIPMENT_STATES: &[&str] = &[
    "Registrado", "Alistado", "Despachado", "En tránsito", "En reparto",
    "Entregado", "Con novedad", "Devuelto", "Cancelado",
];

fn shipment_states_json() -> Value {
    json!(SHIPMENT_STATES)
}

fn allowed_transitions(estado: &str) -> Vec<String> {
    let list: &[&str] = match estado {
        "Registrado" => &["Alistado", "Despachado", "Cancelado"],
        "Alistado" => &["Despachado", "Cancelado"],
        "Despachado" => &["En tránsito", "Con novedad", "Cancelado"],
        "En tránsito" => &["En reparto", "Con novedad", "Devuelto"],
        "En reparto" => &["Entregado", "Con novedad"],
        "Entregado" => &["Devuelto"],
        "Con novedad" => &["En tránsito", "En reparto", "Devuelto", "Entregado"],
        "Devuelto" => &[],
        "Cancelado" => &[],
        _ => &[],
    };
    list.iter().map(|s| s.to_string()).collect()
}

fn shipment_transitions_json() -> Value {
    let mut map = Map::new();
    for st in SHIPMENT_STATES {
        map.insert(st.to_string(), json!(allowed_transitions(st)));
    }
    Value::Object(map)
}

fn is_shipment_state(value: &str) -> bool {
    SHIPMENT_STATES.contains(&value)
}

fn can_transition(from: &str, to: &str) -> bool {
    allowed_transitions(from).iter().any(|x| x == to)
}

fn warehouse_row(id: &str) -> AppResult<Value> {
    db::query_one("SELECT * FROM warehouses WHERE id = ?", params![id])?
        .ok_or_else(|| AppError::bad("Bodega no encontrada"))
}

fn warehouse_view(row: &Value) -> Value {
    json!({
        "id": fv(row, "id"),
        "nombre": fv(row, "nombre"),
        "prefijo": txt_or(row, "prefijo", "LG"),
        "direccion": txt_or(row, "direccion", ""),
        "ciudad": txt_or(row, "ciudad", ""),
        "estado": txt_or(row, "estado", ""),
        "zip": txt_or(row, "zip", ""),
        "telefono": txt_or(row, "telefono", ""),
        "email": txt_or(row, "email", ""),
        "contacto": txt_or(row, "contacto", ""),
        "horario": txt_or(row, "horario", ""),
        "capacidad": jnum(util::n(row, "capacidad")),
        "activa": util::truthy(row.get("activa")),
        "created_at": fv(row, "created_at"),
        "updated_at": fv(row, "updated_at")
    })
}

fn warehouse_list() -> AppResult<Vec<Value>> {
    let rows = db::query_all("SELECT * FROM warehouses ORDER BY activa DESC, nombre", [])?;
    let ubicaciones = db::query_all(
        "SELECT * FROM warehouse_locations ORDER BY zona, rack, nivel",
        [],
    )?;
    let mut out = Vec::with_capacity(rows.len());
    for row in &rows {
        let id = util::s(row, "id");
        let locs: Vec<Value> = ubicaciones
            .iter()
            .filter(|u| util::s(u, "warehouse_id") == id)
            .map(|u| {
                json!({
                    "id": fv(u, "id"),
                    "zona": fv(u, "zona"),
                    "rack": fv(u, "rack"),
                    "nivel": fv(u, "nivel"),
                    "etiqueta": fv(u, "etiqueta"),
                    "capacidad": jnum(util::n(u, "capacidad"))
                })
            })
            .collect();
        let mut view = warehouse_view(row);
        if let Value::Object(ref mut obj) = view {
            obj.insert("ubicaciones".to_string(), json!(locs));
        }
        out.push(view);
    }
    Ok(out)
}

fn default_warehouse() -> AppResult<Value> {
    match db::query_one(
        "SELECT * FROM warehouses WHERE activa = 1 ORDER BY created_at LIMIT 1",
        [],
    )? {
        Some(row) => Ok(warehouse_view(&row)),
        None => Ok(json!({ "id": "WH-CENTRAL", "nombre": "Hub Central", "prefijo": "LG" })),
    }
}

fn warehouse_save(payload: &Value) -> AppResult<Value> {
    let id = {
        let raw = text_payload(payload, "id", 60);
        if raw.is_empty() { "WH-CENTRAL".to_string() } else { raw }
    };
    let nombre = text_payload(payload, "nombre", 120);
    if nombre.is_empty() {
        return Err(AppError::bad("Escribe el nombre de la bodega"));
    }
    let prefijo_raw: String = text_payload(payload, "prefijo", 10)
        .to_uppercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    let prefijo = if prefijo_raw.is_empty() { "LG".to_string() } else { prefijo_raw };
    let direccion = text_payload(payload, "direccion", 300);
    let ciudad = text_payload(payload, "ciudad", 120);
    let estado = text_payload(payload, "estado", 4).to_uppercase();
    let zip = text_payload(payload, "zip", 12);
    let telefono = text_payload(payload, "telefono", 40);
    let email = text_payload(payload, "email", 160);
    let contacto = text_payload(payload, "contacto", 160);
    let horario = text_payload(payload, "horario", 160);
    let capacidad = util::n(payload, "capacidad").round().max(0.0) as i64;
    let activa = if payload.get("activa") == Some(&Value::Bool(false)) { 0i64 } else { 1i64 };
    let now = util::now_iso();
    let existe = db::query_one("SELECT id FROM warehouses WHERE id = ?", params![id])?.is_some();
    if existe {
        db::execute(
            "UPDATE warehouses SET nombre = ?, prefijo = ?, direccion = ?, ciudad = ?, estado = ?, zip = ?, telefono = ?, email = ?, contacto = ?, horario = ?, capacidad = ?, activa = ?, updated_at = ? WHERE id = ?",
            params![nombre, prefijo, direccion, ciudad, estado, zip, telefono, email, contacto, horario, capacidad, activa, now, id],
        )?;
    } else {
        db::execute(
            "INSERT INTO warehouses (id, nombre, prefijo, direccion, ciudad, estado, zip, telefono, email, contacto, horario, capacidad, activa, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![id, nombre, prefijo, direccion, ciudad, estado, zip, telefono, email, contacto, horario, capacidad, activa, now, now],
        )?;
    }
    Ok(warehouse_view(&warehouse_row(&id)?))
}

fn location_save(payload: &Value) -> AppResult<Value> {
    let warehouse_id = text_payload(payload, "warehouseId", 60);
    let warehouse_id = if warehouse_id.is_empty() {
        text_payload(payload, "warehouse_id", 60)
    } else {
        warehouse_id
    };
    warehouse_row(&warehouse_id)?;
    let zona = text_payload(payload, "zona", 40);
    if zona.is_empty() {
        return Err(AppError::bad("Escribe la zona de la ubicación"));
    }
    let supplied_id = text_payload(payload, "id", 60);
    let id = if supplied_id.is_empty() {
        format!("LOC-{}", base36(util::now_ms() as u64))
    } else {
        supplied_id
    };
    let etiqueta_raw = text_payload(payload, "etiqueta", 80);
    let etiqueta = if etiqueta_raw.is_empty() {
        let rack = text_payload(payload, "rack", 40);
        let nivel = text_payload(payload, "nivel", 40);
        [zona.clone(), rack, nivel]
            .into_iter()
            .filter(|x| !x.is_empty())
            .collect::<Vec<String>>()
            .join("-")
    } else {
        etiqueta_raw
    };
    let rack = text_payload(payload, "rack", 40);
    let nivel = text_payload(payload, "nivel", 40);
    let capacidad = util::n(payload, "capacidad").round().max(0.0) as i64;
    let existe = db::query_one("SELECT id FROM warehouse_locations WHERE id = ?", params![id])?.is_some();
    if existe {
        db::execute(
            "UPDATE warehouse_locations SET zona = ?, rack = ?, nivel = ?, etiqueta = ?, capacidad = ? WHERE id = ?",
            params![zona, rack, nivel, etiqueta, capacidad, id],
        )?;
    } else {
        db::execute(
            "INSERT INTO warehouse_locations (id, warehouse_id, zona, rack, nivel, etiqueta, capacidad, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            params![id, warehouse_id, zona, rack, nivel, etiqueta, capacidad, util::now_iso()],
        )?;
    }
    Ok(json!({ "ok": true, "id": id }))
}

fn location_delete(payload: &Value) -> AppResult<Value> {
    let id = text_payload(payload, "id", 60);
    db::execute("DELETE FROM warehouse_locations WHERE id = ?", params![id])?;
    Ok(json!({ "ok": true }))
}

fn next_serie(prefijo: &str) -> AppResult<Value> {
    let filtered: String = prefijo
        .to_uppercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    let p = if filtered.is_empty() { "LG".to_string() } else { filtered };
    let mut guard = db::conn();
    let tx = guard.transaction()?;
    tx.execute(
        "INSERT INTO shipment_counters (prefijo, ultimo) VALUES (?, 0) ON CONFLICT(prefijo) DO NOTHING",
        params![&p],
    )?;
    tx.execute(
        "UPDATE shipment_counters SET ultimo = ultimo + 1 WHERE prefijo = ?",
        params![&p],
    )?;
    let ultimo: i64 = tx.query_row(
        "SELECT ultimo FROM shipment_counters WHERE prefijo = ?",
        params![&p],
        |r| r.get(0),
    )?;
    tx.commit()?;
    Ok(json!({
        "serie": format!("{}-{:06}", p, ultimo),
        "prefijo": p,
        "consecutivo": ultimo
    }))
}

fn log_history(shipment_id: &str, estado: &str, anterior: &str, nota: &str, actor: &str, ts: &str) -> AppResult<()> {
    db::execute(
        "INSERT INTO shipment_history (shipment_id, estado, anterior, nota, actor, ts) VALUES (?, ?, ?, ?, ?, ?)",
        params![shipment_id, estado, anterior, nota, actor, ts],
    )?;
    Ok(())
}

fn history_for(shipment_id: &str) -> AppResult<Vec<Value>> {
    db::query_all(
        "SELECT estado, anterior, nota, actor, ts FROM shipment_history WHERE shipment_id = ? ORDER BY ts, id",
        params![shipment_id],
    )
}

fn actor_label(actor: Option<&Actor>) -> String {
    match actor {
        None => "sistema".to_string(),
        Some(a) => {
            if !a.nombre.is_empty() {
                a.nombre.clone()
            } else if !a.usuario.is_empty() {
                a.usuario.clone()
            } else if !a.id.is_empty() {
                a.id.clone()
            } else {
                "sistema".to_string()
            }
        }
    }
}

fn log_audit(actor: Option<&Actor>, accion: &str, entidad: &str, entidad_id: &str, detalle: &str) {
    let actor_id = actor.map(|a| a.id.clone()).unwrap_or_default();
    let label = actor_label(actor);
    let result = db::execute(
        "INSERT INTO audit_log (actor_id, actor, accion, entidad, entidad_id, detalle, ts) VALUES (?, ?, ?, ?, ?, ?, ?)",
        params![actor_id, label, accion, entidad, entidad_id, detalle, util::now_iso()],
    );
    if let Err(err) = result {
        eprintln!("auditoría: no se pudo registrar {}", err);
    }
}

/* ------------------------------------------------------------------ */
/* Envíos: vista, inventario y pedidos                                 */
/* ------------------------------------------------------------------ */

fn shipment_view(row: &Value) -> Value {
    let estado = util::s(row, "estado");
    let bodega_id = txt_or(row, "bodega_id", "");
    let bultos_raw = util::n(row, "bultos");
    let bultos = if bultos_raw == 0.0 { 1.0 } else { bultos_raw };
    let serie_raw = util::s(row, "serie");
    let serie = if serie_raw.is_empty() { util::s(row, "numero") } else { serie_raw };
    let mut out = Map::new();
    let chunks = [
        json!({
            "id": fv(row, "id"),
            "numero": fv(row, "numero"),
            "serie": serie,
            "accountId": fv(row, "account_id"),
            "cuenta": fv(row, "cuenta"),
            "contacto": fv(row, "contacto"),
            "direccion": fv(row, "direccion"),
            "ciudad": txt_or(row, "ciudad", ""),
            "orderIds": txt_or(row, "order_ids", ""),
            "transportista": fv(row, "transportista"),
            "servicio": fv(row, "servicio"),
            "guia": fv(row, "guia"),
            "estado": fv(row, "estado"),
            "transiciones": allowed_transitions(&estado),
            "bodegaId": bodega_id,
            "bodega": warehouse_name(&bodega_id)
        }),
        json!({
            "bultos": jnum(bultos),
            "valorDeclarado": jnum(util::n(row, "valor_declarado")),
            "costo": jnum(util::n(row, "costo")),
            "notas": txt_or(row, "notas", ""),
            "anulada": util::truthy(row.get("anulada")),
            "reimpresiones": jnum(util::n(row, "reimpresiones")),
            "trackingEstado": txt_or(row, "tracking_estado", ""),
            "trackingActualizado": txt_or(row, "tracking_actualizado", ""),
            "trackingError": txt_or(row, "tracking_error", ""),
            "items": fv(row, "items"),
            "peso": fv(row, "peso"),
            "destino": fv(row, "destino"),
            "estado_geo": fv(row, "estado_geo"),
            "eta": fv(row, "eta"),
            "valor": jnum(util::n(row, "valor")),
            "created_at": fv(row, "created_at")
        })
    ];
    for chunk in chunks {
        if let Value::Object(map) = chunk {
            out.extend(map);
        }
    }
    Value::Object(out)
}

pub fn inventory_data() -> AppResult<Value> {
    let orders = all_orders()?;
    let abiertos: Vec<Value> = orders
        .iter()
        .filter(|o| {
            let e = util::s(o, "estado");
            e != "Enviado" && e != "Cancelado"
        })
        .cloned()
        .collect();
    let materials = materials_from(&abiertos);
    let shipment_rows = db::query_all(
        &format!("SELECT * FROM shipments WHERE is_demo = {} ORDER BY created_at DESC", env_flag()),
        [],
    )?;
    let shipments: Vec<Value> = shipment_rows.iter().map(shipment_view).collect();
    let en_transito = shipments
        .iter()
        .filter(|s| util::s(s, "estado") == "En tránsito")
        .count();

    let con_boceto = orders
        .iter()
        .filter(|o| !util::s(o, "imagen").is_empty() || util::n(o, "archivos") > 0.0)
        .count();
    let en_produccion = orders
        .iter()
        .filter(|o| matches!(util::s(o, "estado").as_str(), "Diseño" | "Aprobado" | "En producción"))
        .count();
    let listos = orders.iter().filter(|o| util::s(o, "estado") == "Listo").count();
    let entregas7 = abiertos
        .iter()
        .filter(|o| {
            o.get("dias_para_entrega")
                .and_then(|v| v.as_i64())
                .map(|d| (0..=7).contains(&d))
                .unwrap_or(false)
        })
        .count();
    let atrasados = abiertos
        .iter()
        .filter(|o| o.get("atrasado").and_then(|v| v.as_bool()).unwrap_or(false))
        .count();
    let valor: f64 = abiertos.iter().map(|o| util::n(o, "total")).sum();

    Ok(json!({
        "shipments": shipments,
        "customOrders": orders,
        "customSummary": {
            "total": orders.len(),
            "activos": abiertos.len(),
            "conBoceto": con_boceto,
            "materiales": materials.len(),
            "enProduccion": en_produccion,
            "listos": listos,
            "entregas7": entregas7,
            "atrasados": atrasados,
            "valor": jnum(util::round2(valor))
        },
        "customStates": json!(CUSTOM_ORDER_STATES),
        "customPriorities": json!(CUSTOM_ORDER_PRIORITIES),
        "customMaterials": materials,
        "suggestedMaterials": json!(CUSTOM_ORDER_MATERIALS),
        "warehouse": default_warehouse()?,
        "warehouses": warehouse_list()?,
        "shipmentStates": shipment_states_json(),
        "summary": { "transitShipments": en_transito, "onTime": 100 }
    }))
}

pub fn custom_order_detail(payload: &Value) -> AppResult<Value> {
    let id = util::s(payload, "id");
    let row = find_order(&id)?.ok_or_else(|| AppError::bad("Pedido no encontrado"))?;
    let mut order = order_view(&row, None)?;
    let abonos = payments_for(&util::s(&row, "id"))?;
    if let Value::Object(ref mut obj) = order {
        obj.insert("abonos".to_string(), json!(abonos));
    }
    Ok(json!({ "order": order }))
}

pub fn custom_order_options(payload: &Value) -> AppResult<Value> {
    let q = text_payload(payload, "q", 0).to_lowercase();
    let mut items: Vec<Value> = all_orders()?
        .into_iter()
        .filter(|o| util::s(o, "estado") != "Cancelado")
        .collect();
    if !q.is_empty() {
        items.retain(|o| {
            let haystack = format!(
                "{} {} {} {} {}",
                util::s(o, "numero"),
                util::s(o, "producto"),
                util::s(o, "material"),
                util::s(o, "cuenta"),
                util::s(o, "contacto")
            )
            .to_lowercase();
            haystack.contains(&q)
        });
    }
    let total = items.len();
    Ok(json!({ "items": items, "total": total }))
}

fn valid_image(value: &str) -> AppResult<String> {
    if value.is_empty() {
        return Ok(String::new());
    }
    if value.len() > MAX_IMAGE_BYTES {
        return Err(AppError::bad("La imagen supera el tamaño permitido (3 MB)"));
    }
    let valid_prefix = ["data:image/png;base64,", "data:image/jpeg;base64,", "data:image/jpg;base64,", "data:image/webp;base64,"]
        .iter()
        .any(|p| value.starts_with(p));
    if !valid_prefix {
        return Err(AppError::bad("Formato de imagen no válido"));
    }
    Ok(value.to_string())
}

pub fn create_custom_order(payload: &Value) -> AppResult<Value> {
    let producto = text_payload(payload, "producto", 200);
    if producto.is_empty() {
        return Err(AppError::bad("Escribe qué producto se va a crear"));
    }
    let material = text_payload(payload, "material", 120);
    if material.is_empty() {
        return Err(AppError::bad("Escribe en qué material se va a hacer"));
    }

    let account = if util::truthy(payload.get("accountId")) {
        let acc_id = util::s(payload, "accountId");
        Some(env_row("accounts", &acc_id, "Cuenta")?)
    } else {
        None
    };
    let cuenta_raw = if util::truthy(payload.get("cuenta")) {
        util::js_string(payload.get("cuenta").unwrap_or(&Value::Null))
    } else {
        account.as_ref().map(|a| util::s(a, "nombre")).unwrap_or_default()
    };
    let cuenta = util::text(cuenta_raw, 200);
    if cuenta.is_empty() {
        return Err(AppError::bad("Escribe el nombre del cliente"));
    }

    let estado_raw = util::s(payload, "estado");
    let estado = if CUSTOM_ORDER_STATES.contains(&estado_raw.as_str()) { estado_raw } else { "Recibido".to_string() };
    let prioridad_raw = util::s(payload, "prioridad");
    let prioridad = if CUSTOM_ORDER_PRIORITIES.contains(&prioridad_raw.as_str()) { prioridad_raw } else { "Normal".to_string() };

    let id = util::next_id("custom_orders", "PED", None);
    let now = util::now_iso();
    let imagen = valid_image(&pick_str(payload, &["imagenData", "imagen"]))?;
    let demo = env_flag();

    let contacto_raw = if util::truthy(payload.get("contacto")) {
        util::js_string(payload.get("contacto").unwrap_or(&Value::Null))
    } else {
        account.as_ref().map(|a| util::s(a, "contacto")).unwrap_or_default()
    };
    let telefono_raw = if util::truthy(payload.get("telefono")) {
        util::js_string(payload.get("telefono").unwrap_or(&Value::Null))
    } else {
        account.as_ref().map(|a| util::s(a, "telefono")).unwrap_or_default()
    };
    let cantidad = util::n(payload, "cantidad").max(1.0);
    let precio = util::n(payload, "precio").max(0.0);
    let anticipo = util::n(payload, "anticipo").max(0.0);
    let fecha_compromiso = util::date_only(&util::s(payload, "fecha_compromiso"));
    let detalle = text_payload(payload, "detalle", 2000);
    let boceto = text_payload(payload, "boceto", 2000);
    let notas = text_payload(payload, "notas", 2000);
    let origen_raw = text_payload(payload, "origen", 60);
    let origen = if origen_raw.is_empty() { "Manual".to_string() } else { origen_raw };

    db::execute(
        "INSERT INTO custom_orders (id, numero, account_id, cuenta, contacto, telefono, producto, material, detalle, cantidad, precio, anticipo, estado, prioridad, fecha_compromiso, imagen, boceto, notas, origen, is_demo, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        params![
            id,
            format!("#{id}"),
            account.as_ref().map(|a| util::s(a, "id")).unwrap_or_default(),
            cuenta,
            util::text(contacto_raw, 200),
            util::text(telefono_raw, 40),
            producto,
            material,
            detalle,
            cantidad,
            precio,
            anticipo,
            estado,
            prioridad,
            fecha_compromiso,
            imagen,
            boceto,
            notas,
            origen,
            demo,
            now,
            now
        ],
    )?;

    let created = find_order(&id)?.ok_or_else(|| AppError::status(500, "Pedido no encontrado tras crearlo"))?;
    Ok(json!({ "ok": true, "order": order_view(&created, None)?, "warning": "" }))
}

fn put_sql(sets: &mut Vec<String>, values: &mut Vec<SqlValue>, column: &str, value: SqlValue) {
    sets.push(format!("{column} = ?"));
    values.push(value);
}

pub fn update_custom_order(payload: &Value) -> AppResult<Value> {
    let id = util::s(payload, "id");
    let row = env_row("custom_orders", &id, "Pedido")?;

    let mut sets: Vec<String> = Vec::new();
    let mut values: Vec<SqlValue> = Vec::new();

    if present(payload, "estado") {
        let estado = util::s(payload, "estado");
        if !CUSTOM_ORDER_STATES.contains(&estado.as_str()) {
            return Err(AppError::bad("Estado de pedido no válido"));
        }
        put_sql(&mut sets, &mut values, "estado", SqlValue::Text(estado));
    }
    if present(payload, "prioridad") {
        let prioridad = util::s(payload, "prioridad");
        if !CUSTOM_ORDER_PRIORITIES.contains(&prioridad.as_str()) {
            return Err(AppError::bad("Prioridad no válida"));
        }
        put_sql(&mut sets, &mut values, "prioridad", SqlValue::Text(prioridad));
    }
    if present(payload, "fecha_compromiso") {
        let raw = payload.get("fecha_compromiso").map(util::js_string).unwrap_or_default();
        put_sql(&mut sets, &mut values, "fecha_compromiso", SqlValue::Text(util::date_only(&raw)));
    }
    if present(payload, "cuenta") {
        put_sql(&mut sets, &mut values, "cuenta", SqlValue::Text(text_payload(payload, "cuenta", 200)));
    }
    if present(payload, "contacto") {
        put_sql(&mut sets, &mut values, "contacto", SqlValue::Text(text_payload(payload, "contacto", 200)));
    }
    if present(payload, "telefono") {
        put_sql(&mut sets, &mut values, "telefono", SqlValue::Text(text_payload(payload, "telefono", 40)));
    }
    if present(payload, "producto") {
        let producto = text_payload(payload, "producto", 200);
        if producto.is_empty() {
            return Err(AppError::bad("El producto no puede quedar vacío"));
        }
        put_sql(&mut sets, &mut values, "producto", SqlValue::Text(producto));
    }
    if present(payload, "material") {
        let material = text_payload(payload, "material", 120);
        if material.is_empty() {
            return Err(AppError::bad("Escribe en qué material se va a hacer"));
        }
        put_sql(&mut sets, &mut values, "material", SqlValue::Text(material));
    }
    if present(payload, "detalle") {
        put_sql(&mut sets, &mut values, "detalle", SqlValue::Text(text_payload(payload, "detalle", 2000)));
    }
    if present(payload, "boceto") {
        put_sql(&mut sets, &mut values, "boceto", SqlValue::Text(text_payload(payload, "boceto", 2000)));
    }
    if present(payload, "notas") {
        put_sql(&mut sets, &mut values, "notas", SqlValue::Text(text_payload(payload, "notas", 2000)));
    }

    let prev_cantidad = util::n(&row, "cantidad").max(1.0);
    let prev_precio = util::n(&row, "precio");
    let next_cantidad = if present(payload, "cantidad") {
        util::n(payload, "cantidad").max(1.0)
    } else {
        prev_cantidad
    };
    let next_precio = if present(payload, "precio") {
        util::n(payload, "precio").max(0.0)
    } else {
        prev_precio
    };
    if present(payload, "cantidad") {
        put_sql(&mut sets, &mut values, "cantidad", SqlValue::Real(next_cantidad));
    }
    if present(payload, "precio") {
        put_sql(&mut sets, &mut values, "precio", SqlValue::Real(next_precio));
    }
    if next_cantidad != prev_cantidad || next_precio != prev_precio {
        put_sql(
            &mut sets,
            &mut values,
            "precio_total",
            SqlValue::Real(util::round2(next_precio * next_cantidad)),
        );
    }
    if present(payload, "anticipo") {
        put_sql(&mut sets, &mut values, "anticipo", SqlValue::Real(util::n(payload, "anticipo").max(0.0)));
    }
    if util::truthy(payload.get("imagenData")) {
        let raw = util::js_string(payload.get("imagenData").unwrap_or(&Value::Null));
        let img = valid_image(&raw)?;
        put_sql(&mut sets, &mut values, "imagen", SqlValue::Text(img));
    } else if util::truthy(payload.get("quitarImagen")) {
        put_sql(&mut sets, &mut values, "imagen", SqlValue::Text(String::new()));
    }

    if sets.is_empty() {
        return Err(AppError::bad("No hay cambios que guardar"));
    }

    put_sql(&mut sets, &mut values, "updated_at", SqlValue::Text(util::now_iso()));
    values.push(SqlValue::Text(id.clone()));
    let sql = format!("UPDATE custom_orders SET {} WHERE id = ?", sets.join(", "));
    db::execute(&sql, rusqlite::params_from_iter(values.iter()))?;

    let updated = find_order(&id)?.ok_or_else(|| AppError::status(500, "Pedido no encontrado tras actualizar"))?;
    Ok(json!({ "ok": true, "order": order_view(&updated, None)?, "warning": "" }))
}

pub fn update_orders_state(payload: &Value) -> AppResult<Value> {
    let estado = util::s(payload, "estado");
    if !CUSTOM_ORDER_STATES.contains(&estado.as_str()) {
        return Err(AppError::bad("Estado de pedido no válido"));
    }
    let ids: Vec<String> = util::arr(payload, "ids")
        .iter()
        .map(|v| util::js_string(v))
        .filter(|v| !v.is_empty())
        .collect();
    if ids.is_empty() {
        return Err(AppError::bad("Selecciona al menos un pedido"));
    }
    for id in &ids {
        env_row("custom_orders", id, "Pedido")?;
    }
    let ts = util::now_iso();
    {
        let mut guard = db::conn();
        let tx = guard.transaction()?;
        for id in &ids {
            tx.execute(
                "UPDATE custom_orders SET estado = ?, updated_at = ? WHERE id = ?",
                params![&estado, &ts, id],
            )?;
        }
        tx.commit()?;
    }
    Ok(json!({ "ok": true, "estado": estado, "updated": ids.len(), "ids": ids }))
}

pub fn delete_custom_order(payload: &Value) -> AppResult<Value> {
    let id = util::s(payload, "id");
    env_row("custom_orders", &id, "Pedido")?;
    remove_files_for_order(&id)?;
    db::execute("DELETE FROM custom_orders WHERE id = ?", params![id])?;
    Ok(json!({ "ok": true }))
}

/* ------------------------------------------------------------------ */
/* Notificaciones transaccionales (stub seguro)                        */
/* ------------------------------------------------------------------ */

fn record_email_event(plantilla: &str, ref_id: &str, ref_key: &str, para: &str, estado: &str, mensaje: &str) -> AppResult<()> {
    db::execute(
        "INSERT INTO email_events (plantilla, ref_id, ref_key, para, estado, mensaje, ts) VALUES (?, ?, ?, ?, ?, ?, ?)",
        params![plantilla, ref_id, ref_key, para, estado, mensaje, util::now_iso()],
    )?;
    Ok(())
}

/// Equivalente seguro a `transaccional.dispatch`: nunca falla, deduplica por
/// `ref_key` y deja constancia del evento en `email_events`.
fn dispatch_transactional(plantilla: &str, ref_id: &str, ref_key: &str, para: &str, resumen_vars: &str) {
    let para = para.trim();
    if para.is_empty() || !is_email(para) {
        let _ = record_email_event(plantilla, ref_id, ref_key, para, "sin destinatario", "Correo destino inválido");
        return;
    }
    let existe = db::query_one("SELECT id FROM email_events WHERE ref_key = ? LIMIT 1", params![ref_key])
        .ok()
        .flatten()
        .is_some();
    if existe {
        return;
    }
    let from = db::setting("email_from");
    let pass = db::setting("email_pass");
    if from.trim().is_empty() || pass.trim().is_empty() {
        let _ = record_email_event(plantilla, ref_id, ref_key, para, "simulado", "SMTP no configurado");
        return;
    }
    let mensaje = format!("Envío transaccional simulado (SMTP pendiente de portar): {}", resumen_vars);
    let _ = record_email_event(plantilla, ref_id, ref_key, para, "simulado", &mensaje);
}

/* ------------------------------------------------------------------ */
/* Envíos: creación, detalle y cambios de estado                       */
/* ------------------------------------------------------------------ */

pub fn create_shipment(payload: &Value, actor: Option<&Actor>) -> AppResult<Value> {
    let raw_items: Vec<Value> = match payload.get("items") {
        Some(Value::String(t)) => serde_json::from_str::<Value>(t)
            .ok()
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default(),
        Some(Value::Array(a)) => a.clone(),
        _ => Vec::new(),
    };
    if raw_items.is_empty() {
        return Err(AppError::bad("Agrega al menos un pedido a la orden"));
    }

    let mut picked: Vec<(Value, f64)> = Vec::with_capacity(raw_items.len());
    for line in &raw_items {
        let sku = util::s(line, "sku");
        if !sku.starts_with("CUSTOM:") {
            return Err(AppError::bad("Solo se pueden enviar pedidos personalizados"));
        }
        let order_id = &sku[7..];
        let order = find_order(order_id)?.ok_or_else(|| AppError::bad(format!("Pedido no encontrado: {}", sku)))?;
        let cantidad = util::n(line, "cantidad").max(1.0);
        picked.push((order, cantidad));
    }

    let peso_raw = util::js_string(payload.get("peso").unwrap_or(&Value::Null));
    let peso = parse_js_float(&peso_raw);
    if !(peso > 0.0) {
        return Err(AppError::bad("Escribe el peso del paquete en kg"));
    }

    let direccion = text_payload(payload, "direccion", 300);
    let ciudad = text_payload(payload, "ciudad", 120);
    let estado_geo = text_payload(payload, "estadoGeo", 4).to_uppercase();
    let zip = text_payload(payload, "zip", 12);
    if direccion.is_empty() {
        return Err(AppError::bad("Escribe la dirección de entrega"));
    }
    if ciudad.is_empty() || estado_geo.is_empty() || zip.is_empty() {
        return Err(AppError::bad("Completa ciudad, estado y ZIP"));
    }

    let account = if util::truthy(payload.get("accountId")) {
        Some(env_row("accounts", &util::s(payload, "accountId"), "Cuenta")?)
    } else {
        None
    };
    let carrier_raw = text_payload(payload, "transportista", 40);
    let carrier = if carrier_raw.is_empty() { "USPS".to_string() } else { carrier_raw };
    let servicio_raw = text_payload(payload, "servicio", 60);
    let servicio = if servicio_raw.is_empty() { "Priority Mail".to_string() } else { servicio_raw };
    let medidas = text_payload(payload, "medidas", 120);

    let bodega = if util::truthy(payload.get("bodegaId")) {
        warehouse_row(&util::s(payload, "bodegaId"))?
    } else {
        default_warehouse()?
    };
    let bodega_id = util::s(&bodega, "id");
    let bodega_nombre = util::s(&bodega, "nombre");
    let bodega_prefijo = util::s(&bodega, "prefijo");

    let bultos = util::n(payload, "bultos").round().max(1.0) as i64;
    let costo = util::n(payload, "costo").max(0.0);
    let valor_declarado = util::n(payload, "valorDeclarado").max(0.0);
    let notas = text_payload(payload, "notas", 500);

    let id = util::next_id("shipments", "SHP", Some(9000));
    let serie_info = next_serie(&bodega_prefijo)?;
    let serie = util::s(&serie_info, "serie");

    let guia_sugerida = if carrier.to_lowercase().starts_with("ups") {
        let n = rand::thread_rng().gen_range(10_000_000u64..100_000_000u64);
        format!("1Z 999 AA1 01 {}", n)
    } else {
        let n = rand::thread_rng().gen_range(100_000_000_000u64..1_000_000_000_000u64);
        format!("9400 {}", n)
    };
    let guia_raw = text_payload(payload, "guia", 40);
    let guia = if guia_raw.is_empty() { guia_sugerida } else { guia_raw };
    let duplicado = db::query_one(
        "SELECT id FROM shipments WHERE guia = ? AND is_demo = ?",
        params![guia, env_flag()],
    )?;
    if duplicado.is_some() && util::truthy(payload.get("guia")) {
        return Err(AppError::bad("Ya existe un envío con esa guía"));
    }

    let eta = iso_in_days(2);

    let mut items_parts: Vec<String> = Vec::with_capacity(picked.len());
    let mut valor = 0.0f64;
    let mut unidades = 0.0f64;
    let mut order_ids: Vec<String> = Vec::with_capacity(picked.len());
    for (order, cantidad) in &picked {
        let ov = order_view(order, None)?;
        let producto = util::s(&ov, "producto");
        let precio = util::n(&ov, "precio");
        items_parts.push(format!("{} {}", fmt_num(*cantidad), producto));
        valor += precio * *cantidad;
        unidades += *cantidad;
        order_ids.push(util::s(order, "id"));
    }
    let items_text = items_parts.join(" + ");
    let valor = util::round2(valor);
    let peso_texto = format!(
        "{} kg{}",
        fmt_num(util::round2(peso)),
        if medidas.is_empty() { String::new() } else { format!(" · {}", medidas) }
    );
    let destino = format!("{}, {} {}", ciudad, estado_geo, zip);
    let now = util::now_iso();
    let demo = env_flag();
    let estado_inicial = "Registrado";

    let cuenta = if util::truthy(payload.get("cliente")) {
        util::js_string(payload.get("cliente").unwrap_or(&Value::Null))
    } else {
        account.as_ref().map(|a| util::s(a, "nombre")).unwrap_or_default()
    };
    let contacto = if util::truthy(payload.get("contacto")) {
        util::js_string(payload.get("contacto").unwrap_or(&Value::Null))
    } else {
        account.as_ref().map(|a| util::s(a, "contacto")).unwrap_or_default()
    };

    db::execute(
        "INSERT INTO shipments (id, numero, account_id, cuenta, contacto, direccion, ciudad, estado_geo, zip, transportista, servicio, guia, estado, items, peso, destino, eta, valor, is_demo, created_at, serie, bodega_id, bultos, valor_declarado, costo, notas, order_ids) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        params![
            id,
            serie,
            account.as_ref().map(|a| util::s(a, "id")).unwrap_or_default(),
            util::text(cuenta, 200),
            util::text(contacto, 200),
            direccion,
            ciudad,
            estado_geo,
            zip,
            carrier,
            servicio,
            guia,
            estado_inicial,
            items_text,
            peso_texto,
            destino,
            eta,
            valor,
            demo,
            now,
            serie,
            bodega_id,
            bultos,
            valor_declarado,
            costo,
            notas,
            order_ids.join(",")
        ],
    )?;

    db::execute(
        "INSERT INTO shipment_events (shipment_id, titulo, detalle, fecha) VALUES (?, ?, ?, ?)",
        params![
            id,
            format!("Etiqueta creada · {}", bodega_nombre),
            format!("Guía {} · tracking {}", serie, guia),
            now
        ],
    )?;
    log_history(
        &id,
        estado_inicial,
        "",
        &format!("Guía generada en {}", bodega_nombre),
        &actor_label(actor),
        &now,
    )?;

    for (order, _) in &picked {
        db::execute(
            "UPDATE custom_orders SET estado = 'Enviado', updated_at = ? WHERE id = ?",
            params![now, util::s(order, "id")],
        )?;
    }

    log_audit(
        actor,
        "crear",
        "envio",
        &id,
        &format!("{} · {} · {}", serie, carrier, destino),
    );

    let para = account
        .as_ref()
        .map(|a| {
            let email = util::s(a, "email");
            if email.is_empty() { util::s(a, "contacto") } else { email }
        })
        .unwrap_or_default();
    if !para.is_empty() && is_email(&para) {
        let vars = format!(
            "guia {} · {} · destino {}",
            guia, carrier, destino
        );
        dispatch_transactional("guia_generada", &id, &format!("guia:{}", id), &para, &vars);
    }

    let created = find_shipment_row(&id)?;
    Ok(json!({
        "ok": true,
        "shipment": shipment_view(&created),
        "serie": serie,
        "unidades": jnum(unidades)
    }))
}

fn id_from_payload(payload: &Value) -> String {
    if payload.is_object() {
        let id = util::s(payload, "id");
        if !id.is_empty() { return id; }
        return String::new();
    }
    if let Some(t) = payload.as_str() {
        return t.to_string();
    }
    if payload.is_null() { String::new() } else { util::js_string(payload) }
}

pub fn shipment_data(payload: &Value) -> AppResult<Value> {
    let id = id_from_payload(payload);
    let row = db::query_one("SELECT * FROM shipments WHERE id = ?", params![id])?;
    let Some(row) = row else {
        return Err(AppError::bad("Envío no encontrado"));
    };
    if !row_matches_env(&row) {
        return Err(AppError::bad("Envío no encontrado"));
    }
    let s = shipment_view(&row);
    let settings = config::public_settings();
    let url = tracking_url(&util::s(&s, "transportista"), &util::s(&s, "guia"));

    let events = db::query_all(
        "SELECT titulo, detalle, fecha FROM shipment_events WHERE shipment_id = ? ORDER BY fecha",
        params![id],
    )?;
    let tracking = db::query_all(
        "SELECT estado, descripcion, ubicacion, ocurrido, fuente FROM tracking_events WHERE shipment_id = ? ORDER BY ocurrido DESC, id DESC",
        params![id],
    )?;
    let historial = history_for(&id)?;
    let bodega_id = util::s(&row, "bodega_id");
    let bodega = if bodega_id.is_empty() {
        None
    } else {
        db::query_one("SELECT * FROM warehouses WHERE id = ?", params![bodega_id])?
    };

    let pick = |a: String, b: String| -> String { if a.is_empty() { b } else { a } };
    let bod = |key: &str| -> String {
        bodega.as_ref().map(|b| util::s(b, key)).unwrap_or_default()
    };

    let guide = json!({
        "numero": util::s(&s, "serie"),
        "serie": util::s(&s, "serie"),
        "guia": util::s(&s, "guia"),
        "codigo": alnum_only(&util::s(&s, "guia")),
        "transportista": util::s(&s, "transportista"),
        "servicio": util::s(&s, "servicio"),
        "estado": util::s(&s, "estado"),
        "peso": s.get("peso").cloned().unwrap_or(Value::Null),
        "items": s.get("items").cloned().unwrap_or(Value::Null),
        "valor": s.get("valor").cloned().unwrap_or(Value::Null),
        "valorDeclarado": s.get("valorDeclarado").cloned().unwrap_or(Value::Null),
        "bultos": s.get("bultos").cloned().unwrap_or(Value::Null),
        "notas": util::s(&s, "notas"),
        "eta": s.get("eta").cloned().unwrap_or(Value::Null),
        "creado": s.get("created_at").cloned().unwrap_or(Value::Null),
        "destino": {
            "cuenta": util::s(&s, "cuenta"),
            "contacto": util::s(&s, "contacto"),
            "telefono": "",
            "linea1": util::s(&s, "direccion"),
            "ciudad": util::s(&s, "destino"),
            "pais": "Estados Unidos"
        },
        "origen": {
            "nombre": pick(bod("nombre"), util::s(&settings, "ship_from_name")),
            "linea1": pick(bod("direccion"), util::s(&settings, "ship_from_line1")),
            "ciudad": pick(bod("ciudad"), util::s(&settings, "ship_from_city")),
            "telefono": pick(bod("telefono"), util::s(&settings, "ship_from_phone")),
            "email": pick(bod("email"), util::s(&settings, "ship_from_email"))
        },
        "trackingUrl": url
    });

    let events_out: Vec<Value> = events
        .iter()
        .map(|e| json!({ "titulo": fv(e, "titulo"), "detalle": fv(e, "detalle"), "fecha": fv(e, "fecha") }))
        .collect();
    let tracking_out: Vec<Value> = tracking
        .iter()
        .map(|t| {
            json!({
                "estado": fv(t, "estado"),
                "descripcion": fv(t, "descripcion"),
                "ubicacion": fv(t, "ubicacion"),
                "ocurrido": fv(t, "ocurrido"),
                "fuente": fv(t, "fuente")
            })
        })
        .collect();
    let historial_out: Vec<Value> = historial
        .iter()
        .map(|h| {
            json!({
                "estado": fv(h, "estado"),
                "anterior": fv(h, "anterior"),
                "nota": fv(h, "nota"),
                "actor": fv(h, "actor"),
                "ts": fv(h, "ts")
            })
        })
        .collect();

    Ok(json!({
        "shipment": s,
        "trackingUrl": url,
        "transiciones": allowed_transitions(&util::s(&s, "estado")),
        "historial": historial_out,
        "tracking": tracking_out,
        "guide": guide,
        "events": events_out
    }))
}

fn notify_shipment_state(row: &Value, estado: &str, detalle: &str) {
    let mut para = String::new();
    let account_id = util::s(row, "account_id");
    if !account_id.is_empty() {
        if let Ok(Some(acc)) = db::query_one(
            "SELECT nombre, contacto, email FROM accounts WHERE id = ?",
            params![account_id],
        ) {
            let email = util::s(&acc, "email");
            para = if email.is_empty() { util::s(&acc, "contacto") } else { email };
        }
    }
    if para.is_empty() || !is_email(&para) {
        return;
    }
    let plantilla = if estado == "Entregado" {
        "entrega_confirmada"
    } else if estado == "Con novedad" {
        "novedad_registrada"
    } else {
        "estado_envio"
    };
    let serie = txt_or(row, "serie", &util::s(row, "id"));
    let stamp = format!("{}:{}", serie, estado);
    let vars = format!("estado {} · {}", estado, detalle);
    dispatch_transactional(
        plantilla,
        &util::s(row, "id"),
        &format!("estado:{}", stamp),
        &para,
        &vars,
    );
}

pub fn update_shipment_state(payload: &Value, actor: Option<&Actor>) -> AppResult<Value> {
    let row = find_shipment_row(&util::s(payload, "id"))?;
    let nuevo = text_payload(payload, "estado", 40);
    if !is_shipment_state(&nuevo) {
        return Err(AppError::bad("Estado de envío no válido"));
    }
    if util::truthy(row.get("anulada")) {
        return Err(AppError::bad("El envío está anulado: no admite cambios de estado"));
    }
    let anterior = util::s(&row, "estado");
    if nuevo == anterior {
        return Ok(json!({ "ok": true, "shipment": shipment_view(&row) }));
    }
    if !can_transition(&anterior, &nuevo) {
        return Err(AppError::bad(format!("Transición no permitida: {} → {}", anterior, nuevo)));
    }
    let nota = text_payload(payload, "nota", 300);
    let now = util::now_iso();
    let id = util::s(&row, "id");
    db::execute("UPDATE shipments SET estado = ?, eta = eta WHERE id = ?", params![nuevo, id])?;
    db::execute(
        "INSERT INTO shipment_events (shipment_id, titulo, detalle, fecha) VALUES (?, ?, ?, ?)",
        params![
            id,
            format!("Estado: {}", nuevo),
            if nota.is_empty() { "Cambio manual de estado".to_string() } else { nota.clone() },
            now
        ],
    )?;
    log_history(&id, &nuevo, &anterior, &nota, &actor_label(actor), &now)?;
    let detalle = format!(
        "{} → {}{}",
        anterior,
        nuevo,
        if nota.is_empty() { String::new() } else { format!(" · {}", nota) }
    );
    log_audit(actor, "estado", "envio", &id, &detalle);
    notify_shipment_state(&row, &nuevo, &nota);
    let updated = find_shipment_row(&id)?;
    Ok(json!({
        "ok": true,
        "shipment": shipment_view(&updated),
        "transiciones": allowed_transitions(&nuevo)
    }))
}

pub fn annul_shipment(payload: &Value, actor: Option<&Actor>) -> AppResult<Value> {
    let row = find_shipment_row(&util::s(payload, "id"))?;
    if util::truthy(row.get("anulada")) {
        return Ok(json!({ "ok": true, "yaAnulada": true }));
    }
    let motivos_raw = if util::truthy(payload.get("motivo")) {
        util::js_string(payload.get("motivo").unwrap_or(&Value::Null))
    } else {
        util::js_string(payload.get("nota").unwrap_or(&Value::Null))
    };
    let nota = util::text(motivos_raw, 300);
    if nota.is_empty() {
        return Err(AppError::bad("Escribe el motivo de la anulación"));
    }
    let now = util::now_iso();
    let id = util::s(&row, "id");
    let anterior = util::s(&row, "estado");
    db::execute("UPDATE shipments SET anulada = 1, estado = 'Cancelado' WHERE id = ?", params![id])?;
    db::execute(
        "INSERT INTO shipment_events (shipment_id, titulo, detalle, fecha) VALUES (?, ?, ?, ?)",
        params![id, "Guía anulada", nota, now],
    )?;
    log_history(
        &id,
        "Cancelado",
        &anterior,
        &format!("Anulación: {}", nota),
        &actor_label(actor),
        &now,
    )?;
    log_audit(actor, "anular", "envio", &id, &nota);
    let updated = find_shipment_row(&id)?;
    Ok(json!({ "ok": true, "shipment": shipment_view(&updated) }))
}

pub fn reprint_shipment(payload: &Value, actor: Option<&Actor>) -> AppResult<Value> {
    let row = find_shipment_row(&util::s(payload, "id"))?;
    if util::truthy(row.get("anulada")) {
        return Err(AppError::bad("No se puede reimprimir una guía anulada"));
    }
    let now = util::now_iso();
    let id = util::s(&row, "id");
    let actuales = util::n(&row, "reimpresiones");
    db::execute(
        "UPDATE shipments SET reimpresiones = reimpresiones + 1 WHERE id = ?",
        params![id],
    )?;
    db::execute(
        "INSERT INTO shipment_events (shipment_id, titulo, detalle, fecha) VALUES (?, ?, ?, ?)",
        params![
            id,
            "Guía reimpresa",
            format!("Reimpresión #{}", fmt_num(actuales + 1.0)),
            now
        ],
    )?;
    log_audit(actor, "reimprimir", "envio", &id, "Reimpresión de guía");
    // El generador de PDF (`guiaPdf`) aún no se ha portado a Rust; se mantiene
    // la actualización de contadores y el flujo sin binario.
    Ok(json!({ "ok": true, "reimpresiones": jnum(actuales + 1.0) }))
}

pub fn save_shipment_costs(payload: &Value, actor: Option<&Actor>) -> AppResult<Value> {
    let row = find_shipment_row(&util::s(payload, "id"))?;
    let costo = util::n(payload, "costo").max(0.0);
    let valor_declarado = util::n(payload, "valorDeclarado").max(0.0);
    let notas = text_payload(payload, "notas", 500);
    let id = util::s(&row, "id");
    db::execute(
        "UPDATE shipments SET costo = ?, valor_declarado = ?, notas = ? WHERE id = ?",
        params![costo, valor_declarado, notas, id],
    )?;
    log_audit(
        actor,
        "editar",
        "envio",
        &id,
        &format!("costo {} · declarado {}", fmt_num(costo), fmt_num(valor_declarado)),
    );
    let updated = find_shipment_row(&id)?;
    Ok(json!({ "ok": true, "shipment": shipment_view(&updated) }))
}

/* ------------------------------------------------------------------ */
/* USPS: configuración, tracking y monitor                             */
/* ------------------------------------------------------------------ */

const USPS_PROD_BASE: &str = "https://api.usps.com";
const USPS_TEST_BASE: &str = "https://apis-tem.usps.com";
const USPS_TIMEOUT_MS: u64 = 12000;

struct UspsConfig {
    env: String,
    mode: String,
    base_url: String,
    client_id: String,
    client_secret: String,
    api_key: String,
    interval_min: f64,
    enabled: bool,
}

fn setting_bool(key: &str) -> bool {
    db::setting(key).to_lowercase() == "true"
}

fn usps_config() -> UspsConfig {
    let env = if db::setting("usps_env").to_lowercase() == "production" {
        "production".to_string()
    } else {
        "test".to_string()
    };
    let mode = if db::setting("usps_mode").to_lowercase() == "real" {
        "real".to_string()
    } else {
        "simulado".to_string()
    };
    let base_setting = db::setting("usps_base_url").trim().to_string();
    let base_url = if base_setting.is_empty() {
        if env == "production" { USPS_PROD_BASE.to_string() } else { USPS_TEST_BASE.to_string() }
    } else {
        base_setting
    };
    let interval_raw = db::setting("usps_interval_min");
    let parsed = interval_raw.trim().parse::<f64>().unwrap_or(0.0);
    let interval_min = if parsed == 0.0 || !parsed.is_finite() { 30.0 } else { parsed.max(5.0) };
    UspsConfig {
        env,
        mode,
        base_url,
        client_id: db::setting("usps_client_id").trim().to_string(),
        client_secret: db::setting("usps_client_secret").trim().to_string(),
        api_key: db::setting("usps_api_key").trim().to_string(),
        interval_min,
        enabled: setting_bool("usps_enabled"),
    }
}

fn usps_is_configured(cfg: &UspsConfig) -> bool {
    (!cfg.client_id.is_empty() && !cfg.client_secret.is_empty()) || !cfg.api_key.is_empty()
}

fn usps_mask(value: &str) -> String {
    if value.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = value.chars().collect();
    let start = chars.len().saturating_sub(4);
    let tail: String = chars[start..].iter().collect();
    format!("••••{}", tail)
}

fn usps_public_config() -> Value {
    let cfg = usps_config();
    let configured = usps_is_configured(&cfg);
    json!({
        "env": cfg.env,
        "mode": cfg.mode,
        "baseUrl": cfg.base_url,
        "intervalMin": jnum(cfg.interval_min),
        "enabled": cfg.enabled,
        "clientId": cfg.client_id,
        "clientSecretSet": !cfg.client_secret.is_empty(),
        "clientSecretMasked": usps_mask(&cfg.client_secret),
        "apiKeySet": !cfg.api_key.is_empty(),
        "apiKeyMasked": usps_mask(&cfg.api_key),
        "configured": configured,
        "ready": cfg.mode == "real" && configured
    })
}

fn usps_save_config(payload: &Value) -> AppResult<Value> {
    if present(payload, "env") {
        let v = util::s(payload, "env").to_lowercase();
        db::put_setting("usps_env", if v == "production" { "production" } else { "test" })?;
    }
    if present(payload, "mode") {
        let v = util::s(payload, "mode").to_lowercase();
        db::put_setting("usps_mode", if v == "real" { "real" } else { "simulado" })?;
    }
    if present(payload, "baseUrl") {
        let v = util::s(payload, "baseUrl").trim().to_string();
        if !v.is_empty() {
            db::put_setting("usps_base_url", &v)?;
        }
    }
    if present(payload, "clientId") {
        let v = util::s(payload, "clientId").trim().to_string();
        db::put_setting("usps_client_id", &v)?;
    }
    if present(payload, "clientSecret") {
        let v = util::s(payload, "clientSecret").trim().to_string();
        if !v.is_empty() {
            db::put_setting("usps_client_secret", &v)?;
        }
    }
    if payload.get("clearSecret").and_then(|v| v.as_bool()) == Some(true) {
        db::put_setting("usps_client_secret", "")?;
    }
    if present(payload, "apiKey") {
        let v = util::s(payload, "apiKey").trim().to_string();
        if !v.is_empty() {
            db::put_setting("usps_api_key", &v)?;
        }
    }
    if present(payload, "intervalMin") {
        let n = util::n(payload, "intervalMin");
        let value = if n == 0.0 || !n.is_finite() { 30.0 } else { n.max(5.0) };
        db::put_setting("usps_interval_min", &fmt_num(value))?;
    }
    if present(payload, "enabled") {
        let enabled = payload.get("enabled") == Some(&Value::Bool(true))
            || util::js_string(payload.get("enabled").unwrap_or(&Value::Null)) == "true";
        db::put_setting("usps_enabled", if enabled { "true" } else { "false" })?;
    }
    Ok(usps_public_config())
}

fn strip_accents_lower(input: &str) -> String {
    input
        .chars()
        .flat_map(|c| c.to_lowercase())
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            other => other,
        })
        .collect()
}

fn status_rules() -> &'static Vec<(&'static str, Regex)> {
    static RULES: OnceLock<Vec<(&'static str, Regex)>> = OnceLock::new();
    RULES.get_or_init(|| {
        vec![
            ("Devuelto", Regex::new(r"return(ed)? to sender|devol|refused|rechaz").unwrap()),
            ("Entregado", Regex::new(r"delivered|entregad|delivery complete|signed for").unwrap()),
            ("Con novedad", Regex::new(r"exception|alert|delay|no such number|held|attempted|notice left|insufficient|novedad|retras").unwrap()),
            ("En reparto", Regex::new(r"out for delivery|en reparto|on its way to|arriving at destination").unwrap()),
            ("Despachado", Regex::new(r"dispatch|departed|salida|shipped").unwrap()),
            ("Alistado", Regex::new(r"prepared|ready|alistad|accepted at").unwrap()),
            ("Registrado", Regex::new(r"label created|pre-shipment|electronic information|registrad").unwrap()),
            ("En tránsito", Regex::new(r"in transit|arrived|processed|in route|en transito|transit|origin post").unwrap()),
        ]
    })
}

fn normalize_status_text(input: &str) -> String {
    let raw = strip_accents_lower(input);
    if raw.is_empty() {
        return String::new();
    }
    for (estado, re) in status_rules() {
        if re.is_match(&raw) {
            return (*estado).to_string();
        }
    }
    String::new()
}

fn normalize_status_object(evt: &Value) -> String {
    let raw = pick_str(evt, &["description", "status", "statusSummary", "eventDescription", "code"]);
    normalize_status_text(&raw)
}

fn sha1_bytes(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let ml = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&ml.to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[i * 4], chunk[i * 4 + 1], chunk[i * 4 + 2], chunk[i * 4 + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = if i < 20 {
                ((b & c) | ((!b) & d), 0x5A827999u32)
            } else if i < 40 {
                (b ^ c ^ d, 0x6ED9EBA1u32)
            } else if i < 60 {
                ((b & c) | (b & d) | (c & d), 0x8F1BBCDCu32)
            } else {
                (b ^ c ^ d, 0xCA62C1D6u32)
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for i in 0..5 {
        out[i * 4..i * 4 + 4].copy_from_slice(&h[i].to_be_bytes());
    }
    out
}

fn usps_event_hash(evt: &Value) -> String {
    let base = format!(
        "{}|{}|{}",
        util::s(evt, "ocurrido"),
        util::s(evt, "descripcion"),
        util::s(evt, "ubicacion")
    )
    .to_lowercase();
    hex::encode(sha1_bytes(base.as_bytes()))
}

struct UspsTrackResult {
    modo: String,
    estado: String,
    eventos: Vec<Value>,
}

fn track_simulated(guia: &str) -> (String, Vec<Value>) {
    let seed = sha1_bytes(if guia.is_empty() { b"X".as_slice() } else { guia.as_bytes() });
    let dias = (seed[0] % 4) as i64;
    let hoy = Utc::now().date_naive().and_hms_opt(9, 0, 0).unwrap().and_utc().timestamp_millis();
    let hitos: [(&str, &str, i64); 4] = [
        ("Registrado", "USPS en posesión del artículo", 3),
        ("Despachado", "Salida del centro de distribución", 2),
        ("En tránsito", "En tránsito al destino", 1),
        ("En reparto", "Fuera para entrega", 0),
    ];
    let mut eventos: Vec<Value> = Vec::new();
    for (estado, descripcion, d) in hitos {
        if d >= dias {
            eventos.push(json!({
                "descripcion": format!("{} (simulado)", descripcion),
                "ubicacion": "Miami, FL",
                "ocurrido": iso_from_ms(hoy - d * 86_400_000),
                "codigo": estado,
                "estado": estado
            }));
        }
    }
    let estado = eventos
        .last()
        .map(|v| util::s(v, "estado"))
        .unwrap_or_else(|| "Registrado".to_string());
    (estado, eventos)
}

fn pick_events(data: &Value) -> Vec<Value> {
    let mut all: Vec<Value> = Vec::new();
    for key in ["trackingEvents", "TrackingEvents", "events"] {
        if let Some(list) = data.get(key).and_then(|v| v.as_array()) {
            all.extend(list.iter().cloned());
        }
    }
    let mut out = Vec::new();
    for e in &all {
        let descripcion = pick_str(e, &["eventDescription", "description", "Event", "statusSummary"]).trim().to_string();
        let city = pick_str(e, &["eventCity", "city"]);
        let state = pick_str(e, &["eventState", "state"]);
        let z = pick_str(e, &["eventZIP", "zip"]);
        let ubicacion = [city, state, z]
            .into_iter()
            .filter(|p| !p.is_empty())
            .collect::<Vec<String>>()
            .join(", ");
        let ocurrido = pick_str(e, &["eventTimestamp", "eventDate", "date"]).trim().to_string();
        let codigo = pick_str(e, &["eventCode", "code"]).trim().to_string();
        if descripcion.is_empty() && ocurrido.is_empty() {
            continue;
        }
        out.push(json!({
            "descripcion": descripcion,
            "ubicacion": ubicacion,
            "ocurrido": ocurrido,
            "codigo": codigo
        }));
    }
    out
}

async fn usps_get_token(client: &reqwest::Client, cfg: &UspsConfig) -> Result<String, AppError> {
    if !cfg.api_key.is_empty() && cfg.client_id.is_empty() {
        return Ok(cfg.api_key.clone());
    }
    let url = format!("{}/oauth2/v3/token", cfg.base_url.trim_end_matches('/'));
    let body = format!(
        "grant_type=client_credentials&client_id={}&client_secret={}",
        encode_uri_component(&cfg.client_id),
        encode_uri_component(&cfg.client_secret)
    );
    let resp = client
        .post(&url)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .header("Accept", "application/json")
        .body(body)
        .send()
        .await
        .map_err(|e| AppError::status(500, format!("USPS: {}", e)))?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    let data: Value = serde_json::from_str(&text).unwrap_or_else(|_| json!({}));
    let token = util::s(&data, "access_token");
    if !status.is_success() || token.is_empty() {
        let detail = {
            let desc = util::s(&data, "error_description");
            if !desc.is_empty() {
                desc
            } else {
                let err = util::s(&data, "error");
                if !err.is_empty() { err } else { status.as_u16().to_string() }
            }
        };
        return Err(AppError::status(
            500,
            format!("USPS no autorizó la consulta (revisa client_id/client_secret): {}", detail),
        ));
    }
    Ok(token)
}

async fn usps_track_real(cfg: &UspsConfig, guia: &str) -> Result<(String, Vec<Value>), AppError> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_millis(USPS_TIMEOUT_MS))
        .build()
        .map_err(|e| AppError::status(500, e.to_string()))?;
    let token = usps_get_token(&client, cfg).await?;
    let url = format!(
        "{}/tracking/v3/tracking/{}?expand=DETAIL",
        cfg.base_url.trim_end_matches('/'),
        encode_uri_component(guia)
    );
    let resp = client
        .get(&url)
        .header("Authorization", format!("Bearer {}", token))
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| AppError::status(500, format!("USPS: {}", e)))?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    let data: Value = serde_json::from_str(&text).unwrap_or_else(|_| json!({}));
    if !status.is_success() {
        let msg = data
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .or_else(|| data.get("message").and_then(|v| v.as_str()).map(|s| s.to_string()))
            .unwrap_or_else(|| "sin detalle".to_string());
        return Err(AppError::status(
            500,
            format!("USPS respondió {}: {}", status.as_u16(), msg),
        ));
    }
    let eventos = pick_events(&data);
    let mut partes: Vec<String> = Vec::new();
    for key in ["statusSummary", "statusCategory", "status"] {
        if let Some(v) = data.get(key) {
            if util::truthy(Some(v)) {
                let t = util::js_string(v);
                if !t.is_empty() {
                    partes.push(t);
                }
            }
        }
    }
    let estado_texto = partes.join(" ");
    let mut estado = normalize_status_text(&estado_texto);
    if estado.is_empty() {
        if let Some(first) = eventos.first() {
            estado = normalize_status_object(first);
        }
    }
    Ok((estado, eventos))
}

async fn usps_track(guia: &str) -> Result<UspsTrackResult, AppError> {
    if guia.is_empty() {
        return Err(AppError::bad("El envío no tiene número de guía para consultar"));
    }
    let cfg = usps_config();
    if cfg.mode != "real" || !usps_is_configured(&cfg) {
        let (estado, eventos) = track_simulated(guia);
        return Ok(UspsTrackResult { modo: "simulado".to_string(), estado, eventos });
    }
    let (estado, eventos) = usps_track_real(&cfg, guia).await?;
    Ok(UspsTrackResult { modo: "real".to_string(), estado, eventos })
}

pub async fn refresh_tracking(payload: &Value, actor: Option<&Actor>) -> AppResult<Value> {
    let row = find_shipment_row(&util::s(payload, "id"))?;
    let guia = util::s(&row, "guia");
    if guia.is_empty() {
        return Err(AppError::bad("El envío no tiene número de guía"));
    }
    let now = util::now_iso();
    let id = util::s(&row, "id");
    let result = match usps_track(&guia).await {
        Ok(r) => r,
        Err(err) => {
            let _ = db::execute(
                "UPDATE shipments SET tracking_error = ?, tracking_actualizado = ? WHERE id = ?",
                params![err.message, now, id],
            );
            let _ = db::execute(
                "INSERT INTO tracking_queries (shipment_id, guia, ok, modo, mensaje, ts) VALUES (?, ?, 0, ?, ?, ?)",
                params![id, guia, "real", err.message, now],
            );
            return Err(AppError::status(500, format!("No se pudo consultar USPS: {}", err.message)));
        }
    };

    let fuente = if result.modo == "real" { "usps" } else { "simulado" };
    let mut nuevos = 0i64;
    for evt in &result.eventos {
        let estado = {
            let e = util::s(evt, "estado");
            if !e.is_empty() { e } else { normalize_status_object(evt) }
        };
        let hash = usps_event_hash(evt);
        let descripcion = util::s(evt, "descripcion");
        let ubicacion = util::s(evt, "ubicacion");
        let ocurrido = {
            let o = util::s(evt, "ocurrido");
            if o.is_empty() { now.clone() } else { o }
        };
        let changes = db::execute(
            "INSERT INTO tracking_events (shipment_id, hash, estado, descripcion, ubicacion, ocurrido, fuente, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT(shipment_id, hash) DO NOTHING",
            params![id, hash, estado, descripcion, ubicacion, ocurrido, fuente, now],
        )?;
        if changes > 0 {
            nuevos += 1;
        }
    }

    let estado_final_raw = result.estado.clone();
    let estado_final = if is_shipment_state(&estado_final_raw) { estado_final_raw } else { String::new() };
    let anterior = util::s(&row, "estado");
    let anulada = util::truthy(row.get("anulada"));
    let cambia = !estado_final.is_empty()
        && estado_final != anterior
        && !anulada
        && can_transition(&anterior, &estado_final);
    if cambia {
        db::execute("UPDATE shipments SET estado = ? WHERE id = ?", params![estado_final, id])?;
        log_history(&id, &estado_final, &anterior, "Actualización automática USPS", "USPS", &now)?;
        db::execute(
            "INSERT INTO shipment_events (shipment_id, titulo, detalle, fecha) VALUES (?, ?, ?, ?)",
            params![id, format!("USPS: {}", estado_final), format!("Tracking {}", guia), now],
        )?;
        notify_shipment_state(&row, &estado_final, "Actualizado desde USPS");
    }
    let tracking_estado = if estado_final.is_empty() { anterior.clone() } else { estado_final.clone() };
    db::execute(
        "UPDATE shipments SET tracking_estado = ?, tracking_actualizado = ?, tracking_error = '' WHERE id = ?",
        params![tracking_estado, now, id],
    )?;
    db::execute(
        "INSERT INTO tracking_queries (shipment_id, guia, ok, modo, mensaje, ts) VALUES (?, ?, 1, ?, ?, ?)",
        params![id, guia, result.modo, format!("{} evento(s) nuevo(s)", nuevos), now],
    )?;
    let updated = find_shipment_row(&id)?;
    Ok(json!({
        "ok": true,
        "modo": result.modo,
        "estado": tracking_estado,
        "nuevos": nuevos,
        "eventos": result.eventos,
        "shipment": shipment_view(&updated)
    }))
}

pub async fn usps_monitor(payload: &Value, actor: Option<&Actor>) -> AppResult<Value> {
    let raw_limite = util::n(payload, "limite");
    let base = if raw_limite == 0.0 { 20.0 } else { raw_limite };
    let limite = base.round().max(1.0).min(50.0) as i64;
    let rows = db::query_all(
        "SELECT * FROM shipments WHERE is_demo = ? AND anulada = 0 AND estado NOT IN ('Entregado','Devuelto','Cancelado') AND guia <> '' ORDER BY COALESCE(tracking_actualizado, '') ASC LIMIT ?",
        params![env_flag(), limite],
    )?;
    let modo = usps_config().mode;
    let mut consultados = 0i64;
    let mut ok = 0i64;
    let mut error = 0i64;
    let mut cambios = 0i64;
    let mut detalle: Vec<Value> = Vec::new();
    for row in &rows {
        consultados += 1;
        let id = util::s(row, "id");
        let serie = txt_or(row, "serie", &id);
        let estado_anterior = util::s(row, "estado");
        let p = json!({ "id": id });
        match refresh_tracking(&p, actor).await {
            Ok(res) => {
                ok += 1;
                let estado = util::s(&res, "estado");
                if estado != estado_anterior {
                    cambios += 1;
                }
                detalle.push(json!({ "id": id, "serie": serie, "ok": true, "estado": estado }));
            }
            Err(err) => {
                error += 1;
                detalle.push(json!({ "id": id, "serie": serie, "ok": false, "error": err.message }));
            }
        }
    }
    Ok(json!({
        "consultados": consultados,
        "ok": ok,
        "error": error,
        "cambios": cambios,
        "modo": modo,
        "detalle": detalle
    }))
}

pub fn tracking_dashboard() -> AppResult<Value> {
    let rows = db::query_all(
        "SELECT * FROM shipments WHERE is_demo = ? ORDER BY created_at DESC",
        params![env_flag()],
    )?;
    let mut en_transito = 0i64;
    let mut entregados = 0i64;
    let mut con_novedad = 0i64;
    let mut pendientes = 0i64;
    let total = rows.len() as i64;
    for r in &rows {
        let estado = util::s(r, "estado");
        let anulada = util::truthy(r.get("anulada"));
        if estado == "Entregado" {
            entregados += 1;
        } else if estado == "Con novedad" {
            con_novedad += 1;
        } else if anulada || estado == "Cancelado" {
            // no cuenta como tránsito
        } else {
            en_transito += 1;
        }
        if matches!(estado.as_str(), "Registrado" | "Alistado" | "Despachado") {
            pendientes += 1;
        }
    }
    let recientes: Vec<Value> = rows
        .iter()
        .take(12)
        .map(|r| {
            let numero = util::s(r, "numero");
            let serie = util::s(r, "serie");
            json!({
                "id": fv(r, "id"),
                "serie": if serie.is_empty() { numero } else { serie },
                "guia": fv(r, "guia"),
                "cliente": fv(r, "cuenta"),
                "estado": fv(r, "estado"),
                "trackingEstado": txt_or(r, "tracking_estado", ""),
                "trackingActualizado": txt_or(r, "tracking_actualizado", ""),
                "trackingError": txt_or(r, "tracking_error", "")
            })
        })
        .collect();
    let consultas_rows = db::query_all("SELECT * FROM tracking_queries ORDER BY ts DESC LIMIT 20", [])?;
    let consultas: Vec<Value> = consultas_rows
        .iter()
        .map(|q| {
            json!({
                "shipmentId": fv(q, "shipment_id"),
                "guia": fv(q, "guia"),
                "ok": util::truthy(q.get("ok")),
                "modo": fv(q, "modo"),
                "mensaje": fv(q, "mensaje"),
                "ts": fv(q, "ts")
            })
        })
        .collect();
    Ok(json!({
        "counts": {
            "enTransito": en_transito,
            "entregados": entregados,
            "conNovedad": con_novedad,
            "pendientes": pendientes,
            "total": total
        },
        "config": usps_public_config(),
        "recientes": recientes,
        "consultas": consultas
    }))
}

pub fn usps_config_data() -> AppResult<Value> {
    Ok(json!({
        "config": usps_public_config(),
        "dashboard": tracking_dashboard()?
    }))
}

pub fn usps_save_config_action(payload: &Value, actor: Option<&Actor>) -> AppResult<Value> {
    let config = usps_save_config(payload)?;
    log_audit(
        actor,
        "configurar",
        "usps",
        "usps",
        &format!("modo {} · entorno {}", util::s(&config, "mode"), util::s(&config, "env")),
    );
    Ok(json!({ "ok": true, "config": config }))
}

/* ------------------------------------------------------------------ */
/* Auditoría                                                           */
/* ------------------------------------------------------------------ */

fn audit_list(payload: &Value) -> AppResult<Value> {
    let mut where_parts: Vec<String> = Vec::new();
    let mut args: Vec<SqlValue> = Vec::new();
    if let Some(v) = payload.get("entidad") {
        if util::truthy(Some(v)) {
            where_parts.push("entidad = ?".to_string());
            args.push(SqlValue::Text(util::js_string(v)));
        }
    }
    if let Some(v) = payload.get("entidadId") {
        if util::truthy(Some(v)) {
            where_parts.push("entidad_id = ?".to_string());
            args.push(SqlValue::Text(util::js_string(v)));
        }
    }
    if let Some(v) = payload.get("actor") {
        if util::truthy(Some(v)) {
            where_parts.push("actor LIKE ?".to_string());
            args.push(SqlValue::Text(format!("%{}%", util::js_string(v))));
        }
    }
    if let Some(v) = payload.get("q") {
        if util::truthy(Some(v)) {
            let q = format!("%{}%", util::js_string(v));
            where_parts.push("(accion LIKE ? OR detalle LIKE ? OR entidad_id LIKE ?)".to_string());
            args.push(SqlValue::Text(q.clone()));
            args.push(SqlValue::Text(q.clone()));
            args.push(SqlValue::Text(q));
        }
    }
    let desde = util::date_only(&util::js_string(payload.get("desde").unwrap_or(&Value::Null)));
    let hasta = util::date_only(&util::js_string(payload.get("hasta").unwrap_or(&Value::Null)));
    if !desde.is_empty() {
        where_parts.push("substr(ts,1,10) >= ?".to_string());
        args.push(SqlValue::Text(desde));
    }
    if !hasta.is_empty() {
        where_parts.push("substr(ts,1,10) <= ?".to_string());
        args.push(SqlValue::Text(hasta));
    }
    let raw_limit = util::n(payload, "limit");
    let base = if raw_limit == 0.0 { 200.0 } else { raw_limit };
    let limit = base.round().max(1.0).min(500.0) as i64;
    let mut sql = String::from("SELECT * FROM audit_log");
    if !where_parts.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(&where_parts.join(" AND "));
    }
    sql.push_str(&format!(" ORDER BY ts DESC LIMIT {}", limit));
    let rows = db::query_all(&sql, rusqlite::params_from_iter(args.iter()))?;
    let items: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "id": fv(r, "id"),
                "actor": fv(r, "actor"),
                "actorId": fv(r, "actor_id"),
                "accion": fv(r, "accion"),
                "entidad": fv(r, "entidad"),
                "entidadId": fv(r, "entidad_id"),
                "detalle": fv(r, "detalle"),
                "ts": fv(r, "ts")
            })
        })
        .collect();
    let total = items.len();
    Ok(json!({ "items": items, "total": total }))
}

/* ------------------------------------------------------------------ */
/* Finanzas e informes logísticos                                      */
/* ------------------------------------------------------------------ */

fn group_rows(rows: &[Value], key_fn: impl Fn(&Value) -> String, value_fn: impl Fn(&Value) -> f64) -> Vec<Value> {
    let mut map: HashMap<String, (f64, i64)> = HashMap::new();
    for r in rows {
        let raw = key_fn(r);
        let trimmed = raw.trim().to_string();
        let key = if trimmed.is_empty() { "Sin categoría".to_string() } else { trimmed };
        let entry = map.entry(key).or_insert((0.0, 0));
        entry.0 = util::round2(entry.0 + value_fn(r));
        entry.1 += 1;
    }
    let mut list: Vec<(String, f64, i64)> = map.into_iter().map(|(k, (t, c))| (k, t, c)).collect();
    list.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(Ordering::Equal));
    list.into_iter()
        .map(|(nombre, total, cantidad)| json!({ "nombre": nombre, "total": jnum(total), "cantidad": cantidad }))
        .collect()
}

fn finance_summary() -> AppResult<Value> {
    let demo = env_flag();
    let orders = all_orders()?;
    let payments = db::query_all(
        "SELECT * FROM order_payments WHERE is_demo = ? ORDER BY fecha_pago DESC, id DESC",
        params![demo],
    )?;
    let expenses = db::query_all(
        "SELECT * FROM expenses WHERE is_demo = ? ORDER BY fecha DESC, id DESC",
        params![demo],
    )?;
    let mut orders_by_id: HashMap<String, Value> = HashMap::new();
    for o in &orders {
        orders_by_id.insert(util::s(o, "id"), o.clone());
    }

    let ventas = util::round2(orders.iter().map(|o| util::n(o, "total")).sum::<f64>());
    let cobros = util::round2(orders.iter().map(|o| util::n(o, "cobrado")).sum::<f64>());
    let saldo = util::round2(orders.iter().map(|o| util::n(o, "saldo")).sum::<f64>());
    let costos = util::round2(orders.iter().map(|o| util::n(o, "costoTotal")).sum::<f64>());
    let gastos = util::round2(expenses.iter().map(|e| util::n(e, "valor")).sum::<f64>());
    let utilidad = util::round2(ventas - costos - gastos);

    let en_fabricacion = |o: &Value| -> bool {
        let ep = util::s(o, "estadoProduccion");
        if !ep.is_empty() {
            let low = strip_accents_lower(&ep);
            low.contains("fabricacion") || low.contains("produccion")
        } else {
            util::s(o, "estado") == "En producción"
        }
    };
    let listo = |o: &Value| -> bool {
        let ep = util::s(o, "estadoProduccion");
        if !ep.is_empty() {
            ep.to_lowercase() == "listo"
        } else {
            util::s(o, "estado") == "Listo"
        }
    };
    let pedidos_en_fabricacion = orders.iter().filter(|o| en_fabricacion(o)).count();
    let pedidos_listos = orders
        .iter()
        .filter(|o| listo(o) && util::n(o, "saldo") > 0.0)
        .count();
    let pagos_registrados = payments.iter().filter(|p| util::n(p, "monto") > 0.0).count();
    let gastos_registrados = expenses.len();

    let abonos_por_metodo = group_rows(
        &payments,
        |p| {
            let m = util::s(p, "metodo");
            if m.is_empty() { "Sin método".to_string() } else { m }
        },
        |p| util::n(p, "monto"),
    );
    let gastos_por_categoria = group_rows(&expenses, |e| util::s(e, "categoria"), |e| util::n(e, "valor"));

    let abonos: Vec<Value> = payments
        .iter()
        .map(|p| {
            let mut v = payment_view(p);
            let cuenta = orders_by_id
                .get(&util::s(p, "order_id"))
                .map(|o| util::s(o, "cuenta"))
                .unwrap_or_default();
            if let Value::Object(ref mut obj) = v {
                obj.insert("cuenta".to_string(), json!(cuenta));
            }
            v
        })
        .collect();
    let gastos_list: Vec<Value> = expenses
        .iter()
        .map(|e| {
            json!({
                "id": fv(e, "id"),
                "fecha": txt_or(e, "fecha", ""),
                "categoria": txt_or(e, "categoria", ""),
                "concepto": txt_or(e, "concepto", ""),
                "valor": jnum(util::round2(util::n(e, "valor"))),
                "metodo": txt_or(e, "metodo", ""),
                "proveedor": txt_or(e, "proveedor", ""),
                "orderId": txt_or(e, "order_id", ""),
                "observaciones": txt_or(e, "observaciones", "")
            })
        })
        .collect();

    Ok(json!({
        "moneda": "USD",
        "ventasRegistradas": jnum(ventas),
        "cobrosRecibidos": jnum(cobros),
        "saldoPorCobrar": jnum(saldo),
        "costosDirectos": jnum(costos),
        "gastosOperativos": jnum(gastos),
        "utilidadBruta": jnum(util::round2(ventas - costos)),
        "utilidadEstimada": jnum(utilidad),
        "pedidosRegistrados": orders.len(),
        "pedidosEnFabricacion": pedidos_en_fabricacion,
        "pedidosListosParaCobrar": pedidos_listos,
        "pagosRegistrados": pagos_registrados,
        "gastosRegistrados": gastos_registrados,
        "abonosPorMetodo": abonos_por_metodo,
        "gastosPorCategoria": gastos_por_categoria,
        "abonos": abonos,
        "gastos": gastos_list
    }))
}

fn csv_cell(value: &Value) -> String {
    let s = match value {
        Value::Null => String::new(),
        Value::String(t) => t.clone(),
        other => util::js_string(other),
    };
    if s.contains('"') || s.contains(',') || s.contains('\n') || s.contains(';') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s
    }
}

fn to_csv(headers: &[&str], rows: &[Vec<Value>]) -> String {
    let mut lines: Vec<String> = Vec::new();
    lines.push(headers.iter().map(|h| csv_cell(&Value::String((*h).to_string()))).collect::<Vec<String>>().join(","));
    for row in rows {
        lines.push(row.iter().map(csv_cell).collect::<Vec<String>>().join(","));
    }
    lines.join("\r\n")
}

fn logistics_report(payload: &Value, real_mode: bool) -> AppResult<Value> {
    let mut where_parts: Vec<String> = vec!["is_demo = ?".to_string()];
    let mut args: Vec<SqlValue> = vec![SqlValue::Integer(if real_mode { 0 } else { 1 })];
    if let Some(v) = payload.get("bodegaId") {
        if util::truthy(Some(v)) {
            where_parts.push("bodega_id = ?".to_string());
            args.push(SqlValue::Text(util::js_string(v)));
        }
    }
    if let Some(v) = payload.get("estado") {
        if util::truthy(Some(v)) {
            where_parts.push("estado = ?".to_string());
            args.push(SqlValue::Text(util::js_string(v)));
        }
    }
    if let Some(v) = payload.get("transportista") {
        if util::truthy(Some(v)) {
            where_parts.push("transportista LIKE ?".to_string());
            args.push(SqlValue::Text(format!("%{}%", util::js_string(v))));
        }
    }
    if let Some(v) = payload.get("cliente") {
        if util::truthy(Some(v)) {
            let c = util::js_string(v);
            where_parts.push("(cuenta LIKE ? OR account_id = ?)".to_string());
            args.push(SqlValue::Text(format!("%{}%", c)));
            args.push(SqlValue::Text(c));
        }
    }
    let desde = util::date_only(&util::js_string(payload.get("desde").unwrap_or(&Value::Null)));
    let hasta = util::date_only(&util::js_string(payload.get("hasta").unwrap_or(&Value::Null)));
    if !desde.is_empty() {
        where_parts.push("substr(created_at,1,10) >= ?".to_string());
        args.push(SqlValue::Text(desde));
    }
    if !hasta.is_empty() {
        where_parts.push("substr(created_at,1,10) <= ?".to_string());
        args.push(SqlValue::Text(hasta));
    }
    let sql = format!(
        "SELECT * FROM shipments WHERE {} ORDER BY created_at DESC",
        where_parts.join(" AND ")
    );
    let rows = db::query_all(&sql, rusqlite::params_from_iter(args.iter()))?;

    let mut por_estado: HashMap<String, i64> = HashMap::new();
    let mut por_bodega: HashMap<String, i64> = HashMap::new();
    let mut por_transportista: HashMap<String, i64> = HashMap::new();
    let mut por_cliente: HashMap<String, i64> = HashMap::new();
    let mut ingresos = 0.0f64;
    let mut costos = 0.0f64;
    let mut declarado = 0.0f64;
    let mut entregadas = 0i64;
    let mut con_novedad = 0i64;
    let mut pendientes = 0i64;
    let mut anuladas = 0i64;

    let pendientes_set = ["Registrado", "Alistado", "Despachado", "En tránsito", "En reparto"];
    for r in &rows {
        let estado = util::s(r, "estado");
        let anulada = util::truthy(r.get("anulada")) || estado == "Cancelado";
        *por_estado.entry(estado.clone()).or_insert(0) += 1;
        let bod = txt_or(r, "bodega_id", "WH-CENTRAL");
        *por_bodega.entry(bod).or_insert(0) += 1;
        let tr = txt_or(r, "transportista", "Sin transportista");
        *por_transportista.entry(tr).or_insert(0) += 1;
        let cl = {
            let cuenta = util::s(r, "cuenta");
            if !cuenta.is_empty() {
                cuenta
            } else {
                let acc = util::s(r, "account_id");
                if !acc.is_empty() { acc } else { "Sin cliente".to_string() }
            }
        };
        *por_cliente.entry(cl).or_insert(0) += 1;
        if anulada {
            anuladas += 1;
            continue;
        }
        ingresos += util::n(r, "valor");
        costos += util::n(r, "costo");
        declarado += util::n(r, "valor_declarado");
        if estado == "Entregado" {
            entregadas += 1;
        } else if estado == "Con novedad" {
            con_novedad += 1;
        } else if pendientes_set.contains(&estado.as_str()) {
            pendientes += 1;
        }
    }

    let mut bodega_nombre: HashMap<String, String> = HashMap::new();
    for w in db::query_all("SELECT id, nombre FROM warehouses", [])? {
        bodega_nombre.insert(util::s(&w, "id"), util::s(&w, "nombre"));
    }

    let moneda_raw = util::js_string(payload.get("moneda").unwrap_or(&Value::Null));
    let moneda = if moneda_raw.is_empty() { "USD".to_string() } else { moneda_raw };
    let balance = json!({
        "ingresos": jnum(util::round2(ingresos)),
        "costos": jnum(util::round2(costos)),
        "margen": jnum(util::round2(ingresos - costos)),
        "valorDeclarado": jnum(util::round2(declarado)),
        "moneda": moneda
    });

    let mut estado_map = Map::new();
    for (k, v) in &por_estado {
        estado_map.insert(k.clone(), json!(v));
    }
    let mut sorted_bodega: Vec<(String, i64)> = por_bodega.into_iter().collect();
    sorted_bodega.sort_by(|a, b| b.1.cmp(&a.1));
    let por_bodega_json: Vec<Value> = sorted_bodega
        .into_iter()
        .map(|(k, total)| {
            let nombre = bodega_nombre.get(&k).cloned().filter(|n| !n.is_empty()).unwrap_or_else(|| k.clone());
            json!({ "id": k, "nombre": nombre, "total": total })
        })
        .collect();
    let mut sorted_tr: Vec<(String, i64)> = por_transportista.into_iter().collect();
    sorted_tr.sort_by(|a, b| b.1.cmp(&a.1));
    let por_transportista_json: Vec<Value> = sorted_tr
        .into_iter()
        .map(|(nombre, total)| json!({ "nombre": nombre, "total": total }))
        .collect();
    let mut sorted_cl: Vec<(String, i64)> = por_cliente.into_iter().collect();
    sorted_cl.sort_by(|a, b| b.1.cmp(&a.1));
    sorted_cl.truncate(20);
    let por_cliente_json: Vec<Value> = sorted_cl
        .into_iter()
        .map(|(nombre, total)| json!({ "nombre": nombre, "total": total }))
        .collect();

    let resumen = json!({
        "total": rows.len(),
        "emitidas": rows.len() as i64 - anuladas,
        "pendientes": pendientes,
        "entregadas": entregadas,
        "conNovedad": con_novedad,
        "anuladas": anuladas,
        "porEstado": Value::Object(estado_map),
        "porBodega": por_bodega_json,
        "porTransportista": por_transportista_json,
        "porCliente": por_cliente_json,
        "balance": balance
    });

    let mut items: Vec<Value> = Vec::with_capacity(rows.len());
    let mut csv_rows: Vec<Vec<Value>> = Vec::with_capacity(rows.len());
    for r in &rows {
        let numero = util::s(r, "numero");
        let serie_raw = util::s(r, "serie");
        let serie = if serie_raw.is_empty() { numero } else { serie_raw };
        let bodega_id = util::s(r, "bodega_id");
        let bodega = bodega_nombre
            .get(&bodega_id)
            .cloned()
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "Hub Central".to_string());
        let bultos_raw = util::n(r, "bultos");
        let bultos = if bultos_raw == 0.0 { 1.0 } else { bultos_raw };
        let valor = util::n(r, "valor");
        let costo = util::n(r, "costo");
        let margen = util::round2(valor - costo);
        let anulada = util::truthy(r.get("anulada"));
        let created_raw = util::s(r, "created_at");
        let fecha: String = created_raw.chars().take(10).collect();
        let item = json!({
            "id": fv(r, "id"),
            "serie": serie,
            "guia": fv(r, "guia"),
            "cliente": fv(r, "cuenta"),
            "destino": fv(r, "destino"),
            "bodega": bodega,
            "transportista": fv(r, "transportista"),
            "estado": fv(r, "estado"),
            "bultos": jnum(bultos),
            "valor": jnum(valor),
            "costo": jnum(costo),
            "margen": jnum(margen),
            "anulada": anulada,
            "created_at": fv(r, "created_at")
        });
        csv_rows.push(vec![
            fv(&item, "serie"),
            fv(&item, "guia"),
            fv(&item, "cliente"),
            fv(&item, "destino"),
            fv(&item, "bodega"),
            fv(&item, "transportista"),
            fv(&item, "estado"),
            fv(&item, "bultos"),
            fv(&item, "valor"),
            fv(&item, "costo"),
            fv(&item, "margen"),
            Value::String(if anulada { "Sí".to_string() } else { "No".to_string() }),
            Value::String(fecha),
        ]);
        items.push(item);
    }
    let headers = [
        "Serie", "Guía", "Cliente", "Destino", "Bodega", "Transportista", "Estado",
        "Bultos", "Valor", "Costo", "Margen", "Anulada", "Fecha",
    ];
    let csv = to_csv(&headers, &csv_rows);

    Ok(json!({
        "resumen": resumen,
        "items": items,
        "csv": csv,
        "generatedAt": util::now_iso()
    }))
}

fn warehouse_custody(warehouse_id: &str, real_mode: bool) -> AppResult<Value> {
    let mut filter = "is_demo = ?".to_string();
    let mut args: Vec<SqlValue> = vec![SqlValue::Integer(if real_mode { 0 } else { 1 })];
    if !warehouse_id.is_empty() {
        filter.push_str(" AND bodega_id = ?");
        args.push(SqlValue::Text(warehouse_id.to_string()));
    }
    let sql = format!("SELECT estado, COUNT(*) AS n FROM shipments WHERE {} GROUP BY estado", filter);
    let rows = db::query_all(&sql, rusqlite::params_from_iter(args.iter()))?;
    let mut por_estado = Map::new();
    let mut en_custodia = 0i64;
    for r in &rows {
        let estado = util::s(r, "estado");
        let n = util::n(r, "n") as i64;
        if matches!(estado.as_str(), "Registrado" | "Alistado" | "Despachado") {
            en_custodia += n;
        }
        por_estado.insert(estado, json!(n));
    }
    Ok(json!({ "porEstado": Value::Object(por_estado), "enCustodia": en_custodia }))
}

/* ------------------------------------------------------------------ */
/* Bodega, informes y auditoría: endpoints                             */
/* ------------------------------------------------------------------ */

pub fn warehouses_data() -> AppResult<Value> {
    Ok(json!({
        "warehouses": warehouse_list()?,
        "states": shipment_states_json(),
        "transitions": shipment_transitions_json(),
        "custody": warehouse_custody("", config::real_mode())?
    }))
}

pub fn save_warehouse(payload: &Value, actor: Option<&Actor>) -> AppResult<Value> {
    let row = warehouse_save(payload)?;
    log_audit(
        actor,
        "editar",
        "bodega",
        &util::s(&row, "id"),
        &format!("{} · prefijo {}", util::s(&row, "nombre"), util::s(&row, "prefijo")),
    );
    Ok(json!({ "ok": true, "warehouse": row, "warehouses": warehouse_list()? }))
}

pub fn save_location(payload: &Value, actor: Option<&Actor>) -> AppResult<Value> {
    let res = location_save(payload)?;
    log_audit(
        actor,
        "editar",
        "ubicacion",
        &util::s(&res, "id"),
        &text_payload(payload, "zona", 40),
    );
    Ok(json!({
        "ok": true,
        "id": util::s(&res, "id"),
        "warehouses": warehouse_list()?
    }))
}

pub fn delete_location(payload: &Value, actor: Option<&Actor>) -> AppResult<Value> {
    location_delete(payload)?;
    log_audit(
        actor,
        "eliminar",
        "ubicacion",
        &util::s(payload, "id"),
        "",
    );
    Ok(json!({ "ok": true, "warehouses": warehouse_list()? }))
}

pub fn reports_data(payload: &Value) -> AppResult<Value> {
    let mut report = logistics_report(payload, config::real_mode())?;
    let finance = finance_summary()?;
    if let Value::Object(ref mut obj) = report {
        obj.insert("finance".to_string(), finance);
    }
    Ok(report)
}

pub fn audit_data(payload: &Value) -> AppResult<Value> {
    audit_list(payload)
}

/* ------------------------------------------------------------------ */
/* Dispatcher                                                          */
/* ------------------------------------------------------------------ */

pub async fn dispatch(method: &str, payload: &Value, actor: Option<&Actor>) -> Option<AppResult<Value>> {
    Some(match method {
        "inventoryData" => inventory_data(),
        "customOrderDetail" => custom_order_detail(payload),
        "customOrderOptions" => custom_order_options(payload),
        "createCustomOrder" => create_custom_order(payload),
        "updateCustomOrder" => update_custom_order(payload),
        "updateOrdersState" => update_orders_state(payload),
        "deleteCustomOrder" => delete_custom_order(payload),
        "uploadOrderFile" => upload_order_file(payload),
        "deleteOrderFile" => delete_order_file(payload),
        "createShipment" => create_shipment(payload, actor),
        "shipmentData" => shipment_data(payload),
        "updateShipmentState" => update_shipment_state(payload, actor),
        "annulShipment" => annul_shipment(payload, actor),
        "reprintShipment" => reprint_shipment(payload, actor),
        "saveShipmentCosts" => save_shipment_costs(payload, actor),
        "refreshTracking" => refresh_tracking(payload, actor).await,
        "uspsMonitor" => usps_monitor(payload, actor).await,
        "trackingDashboard" => tracking_dashboard(),
        "uspsConfigData" => usps_config_data(),
        "uspsSaveConfig" => usps_save_config_action(payload, actor),
        "warehousesData" => warehouses_data(),
        "saveWarehouse" => save_warehouse(payload, actor),
        "saveLocation" => save_location(payload, actor),
        "deleteLocation" => delete_location(payload, actor),
        "reportsData" => reports_data(payload),
        "auditData" => audit_data(payload),
        _ => return None,
    })
}
