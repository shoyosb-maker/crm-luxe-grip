use crate::config;
use crate::db;
use crate::error::{AppError, AppResult};
use crate::smtp::{self, MailAttachment, MailOptions};
use crate::users::Actor;
use crate::util;
use rusqlite::params;
use serde_json::{json, Map, Value};

const EMAIL_MAX_ATTACH: usize = 20 * 1024 * 1024;
const MAX_FILE_BYTES: usize = 12 * 1024 * 1024;
const EMAIL_BULK_MAX: usize = 300;
const GMAIL_HINT: &str = "Gmail no acepta la contraseña normal por SMTP: activa la verificación en 2 pasos y crea una contraseña de aplicación de 16 caracteres en myaccount.google.com/apppasswords.";
const EMAIL_VIEW_FIELDS: &str = "id, para, cc, contacto, cuenta, account_id, asunto, cuerpo, estado, origen, secuencia, paso, adjuntos, error, message_id, creado, enviado_at";
const TEXT_EXT: &[&str] = &["txt", "md", "csv", "tsv", "json", "log", "xml", "html"];

fn mime_for_ext(ext: &str) -> Option<&'static str> {
    match ext {
        "txt" => Some("text/plain"), "md" => Some("text/markdown"), "csv" => Some("text/csv"), "tsv" => Some("text/tab-separated-values"),
        "json" => Some("application/json"), "xml" => Some("application/xml"), "html" => Some("text/html"), "log" => Some("text/plain"),
        "pdf" => Some("application/pdf"), "doc" => Some("application/msword"),
        "docx" => Some("application/vnd.openxmlformats-officedocument.wordprocessingml.document"),
        "xls" => Some("application/vnd.ms-excel"), "xlsx" => Some("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),
        "ppt" => Some("application/vnd.ms-powerpoint"), "pptx" => Some("application/vnd.openxmlformats-officedocument.presentationml.presentation"),
        "zip" => Some("application/zip"), "png" => Some("image/png"), "jpg" | "jpeg" => Some("image/jpeg"), "webp" => Some("image/webp"),
        "gif" => Some("image/gif"), "svg" => Some("image/svg+xml"), "mp3" => Some("audio/mpeg"), "mp4" | "m4a" => Some("audio/mp4"),
        "ogg" | "oga" => Some("audio/ogg"), "opus" => Some("audio/opus"), "wav" => Some("audio/wav"), "webm" => Some("audio/webm"),
        "aac" => Some("audio/aac"), "amr" => Some("audio/amr"), _ => None,
    }
}
fn ext_for_mime(mime: &str) -> Option<&'static str> {
    let m = mime.split(';').next().unwrap_or("").trim().to_lowercase();
    match m.as_str() {
        "text/plain" => Some("txt"), "text/markdown" => Some("md"), "text/csv" => Some("csv"), "text/tab-separated-values" => Some("tsv"),
        "application/json" => Some("json"), "application/xml" | "text/xml" => Some("xml"), "text/html" => Some("html"),
        "application/pdf" => Some("pdf"), "application/msword" => Some("doc"),
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => Some("docx"),
        "application/vnd.ms-excel" => Some("xls"), "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => Some("xlsx"),
        "application/vnd.ms-powerpoint" => Some("ppt"), "application/vnd.openxmlformats-officedocument.presentationml.presentation" => Some("pptx"),
        "application/zip" | "application/x-zip-compressed" => Some("zip"), "image/png" => Some("png"), "image/jpeg" => Some("jpg"),
        "image/webp" => Some("webp"), "image/gif" => Some("gif"), "audio/mpeg" => Some("mp3"), "audio/mp4" => Some("m4a"),
        "audio/ogg" => Some("ogg"), "audio/opus" => Some("opus"), "audio/wav" => Some("wav"), "audio/webm" => Some("webm"),
        "audio/aac" => Some("aac"), "audio/amr" => Some("amr"), _ => None,
    }
}
fn clean_file_name(value: &str) -> String {
    let base = value.replace('\\', "/");
    let base = base.rsplit('/').next().unwrap_or("archivo");
    let clean: String = base.chars().filter(|c| !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') && !c.is_control()).collect();
    let clean = clean.trim().chars().take(140).collect::<String>();
    if clean.is_empty() { "archivo".to_string() } else { clean }
}
fn ext_of(name: &str) -> String {
    let lower = name.to_lowercase();
    match lower.rsplit_once('.') {
        Some((_, e)) if !e.is_empty() && e.len() <= 8 && e.chars().all(|c| c.is_ascii_alphanumeric()) => e.to_string(),
        _ => String::new(),
    }
}
fn attachment_kind(mime: &str) -> &'static str {
    if mime.starts_with("image/") { "imagen" } else if mime.starts_with("audio/") { "audio" } else { "documento" }
}
fn attachment_view(row: &Value) -> Value {
    let id = util::s(row, "id");
    let url = format!("/api/files/{}", id);
    let mime = util::s(row, "mime");
    let kind = { let k = util::s(row, "kind"); if k.is_empty() { attachment_kind(&mime).to_string() } else { k } };
    json!({"id": id, "scope": util::s(row,"scope"), "refId": util::s(row,"ref_id"), "nombre": util::s(row,"nombre"), "mime": mime, "ext": util::s(row,"ext"), "bytes": util::n(row,"bytes") as i64, "kind": kind, "url": url, "inlineUrl": format!("{url}?inline=1"), "downloadUrl": format!("{url}?download=1"), "created_at": util::s(row,"created_at")})
}
fn attachment_row(id: &str) -> Option<Value> { db::query_one("SELECT * FROM attachments WHERE id = ?", params![id]).ok().flatten() }

pub fn create_attachment(payload: &Value) -> AppResult<Value> {
    let nombre = clean_file_name(&{ let n = util::s(payload, "nombre"); if n.is_empty() { util::s(payload, "name") } else { n } });
    let mut ext = ext_of(&nombre);
    if mime_for_ext(&ext).is_none() {
        let guessed = ext_for_mime(&util::s(payload, "mime")).unwrap_or("");
        if guessed.is_empty() { return Err(AppError::bad("Formato no permitido. Usa imágenes, audio, PDF, texto o archivos de Office/ZIP.")); }
        ext = guessed.to_string();
    }
    let Some(mime) = mime_for_ext(&ext) else { return Err(AppError::bad("Formato no permitido. Usa imágenes, audio, PDF, texto o archivos de Office/ZIP.")); };
    let raw = { let d = util::s(payload, "data"); if d.is_empty() { let x = util::s(payload, "dataUrl"); if x.is_empty() { util::s(payload, "archivo") } else { x } } else { d } };
    let encoded = raw.split_once(',').map(|(_, b)| b).unwrap_or(&raw);
    let buffer = util::b64decode(encoded)?;
    if buffer.len() > MAX_FILE_BYTES { return Err(AppError::bad("El archivo supera el límite de 12 MB")); }
    let id = format!("ATT-{}", util::random_hex(8));
    std::fs::write(db::files_dir().join(format!("{id}.{ext}")), &buffer)?;
    let kind = attachment_kind(mime);
    let extracted = if kind == "documento" && TEXT_EXT.contains(&ext.as_str()) { String::from_utf8_lossy(&buffer).chars().take(400000).collect::<String>() } else { String::new() };
    let scope_raw = util::s(payload, "scope");
    let scope = if scope_raw == "chat" || scope_raw == "email" { scope_raw } else { "ai".to_string() };
    let ref_id = { let a = util::s(payload, "refId"); if a.is_empty() { util::s(payload, "ref_id") } else { a } };
    let row = json!({"id":id,"scope":scope,"ref_id":util::text(ref_id,80),"nombre":nombre.clone(),"mime":mime,"ext":ext,"bytes":buffer.len(),"kind":kind,"created_at":util::now_iso()});
    db::execute("INSERT INTO attachments (id, scope, ref_id, nombre, mime, ext, bytes, kind, extracted, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)", params![id, scope, util::s(&row,"ref_id"), nombre, mime, ext, buffer.len() as i64, kind, extracted, util::s(&row,"created_at")])?;
    Ok(json!({"ok": true, "attachment": attachment_view(&row)}))
}
pub fn delete_attachment(payload: &Value) -> AppResult<Value> {
    let id = { let a = util::s(payload, "id"); if a.is_empty() { util::s(payload, "attachmentId") } else { a } };
    let row = attachment_row(&id).ok_or_else(|| AppError::bad("Adjunto no encontrado"))?;
    let _ = std::fs::remove_file(db::files_dir().join(format!("{}.{}", util::s(&row, "id"), util::s(&row, "ext"))));
    db::execute("DELETE FROM attachments WHERE id = ?", params![util::s(&row, "id")])?;
    Ok(json!({"ok": true, "eliminado": util::s(&row, "id")}))
}
pub fn attachments_for(ref_id: &str) -> AppResult<Value> {
    let rows = db::query_all("SELECT * FROM attachments WHERE ref_id = ? ORDER BY created_at", params![ref_id])?;
    Ok(Value::Array(rows.iter().map(attachment_view).collect()))
}

pub fn email_settings_view() -> Value {
    let s = config::public_settings();
    let host = util::s(&s, "email_host");
    let nombre = util::s(&s, "email_from_name");
    let from_name = if !nombre.is_empty() && !smtp::is_email(&nombre) { nombre } else { util::s(&s, "brand_name") };
    let from = util::s(&s, "email_from");
    let user = { let u = util::s(&s, "email_user"); if u.is_empty() { from.clone() } else { u } };
    json!({"from": from, "fromName": from_name, "user": user, "host": if host.is_empty() { "smtp.gmail.com".to_string() } else { host.clone() }, "port": s.get("email_port").cloned().unwrap_or(json!(465)), "replyTo": util::s(&s,"email_reply_to"), "hasPass": util::truthy(s.get("email_pass_set")), "passMasked": util::s(&s,"email_pass_masked"), "ready": util::truthy(s.get("email_ready")), "updated": util::s(&s,"email_updated"), "dryRun": s.get("dry_run").and_then(|v| v.as_bool()).unwrap_or(true), "gmail": host.to_lowercase().ends_with("gmail.com"), "hint": GMAIL_HINT})
}
pub fn email_save_config(payload: &Value) -> AppResult<Value> {
    let brand = util::s(&config::public_settings(), "brand_name");
    if payload.get("from").is_some() {
        let from = util::text(util::s(payload, "from"), 200).to_lowercase();
        if !from.is_empty() && !smtp::is_email(&from) { return Err(AppError::bad("El correo del remitente no es válido.")); }
        db::put_setting("email_from", &from)?;
    }
    if payload.get("fromName").is_some() {
        let nombre = util::text(util::s(payload, "fromName"), 120);
        db::put_setting("email_from_name", if smtp::is_email(&nombre) { &brand } else { &nombre })?;
    }
    if payload.get("user").is_some() {
        let user = util::text(util::s(payload, "user"), 200).to_lowercase();
        if !user.is_empty() && !smtp::is_email(&user) { return Err(AppError::bad("El usuario SMTP debe ser un correo válido.")); }
        db::put_setting("email_user", &user)?;
    }
    if payload.get("host").is_some() { let h = util::text(util::s(payload, "host"), 120); db::put_setting("email_host", if h.is_empty() { "smtp.gmail.com" } else { &h })?; }
    if payload.get("port").is_some() { let port = util::n(payload, "port"); let p = if port == 0.0 { 465 } else { port as i64 }; if p < 1 || p > 65535 { return Err(AppError::bad("El puerto SMTP no es válido.")); } db::put_setting("email_port", &p.to_string())?; }
    if payload.get("replyTo").is_some() { let r = util::text(util::s(payload, "replyTo"), 200).to_lowercase(); if !r.is_empty() && !smtp::is_email(&r) { return Err(AppError::bad("El correo de respuesta no es válido.")); } db::put_setting("email_reply_to", &r)?; }
    let clear = matches!(payload.get("clearPass"), Some(Value::Bool(true))) || util::s(payload, "clearPass") == "true";
    if clear { db::execute("DELETE FROM settings WHERE key = ?", params!["email_pass"])?; db::put_setting("email_updated", &util::now_iso())?; }
    else if !util::s(payload, "pass").trim().is_empty() { let pass: String = util::s(payload, "pass").chars().filter(|c| !c.is_whitespace()).collect(); db::put_setting("email_pass", &pass)?; db::put_setting("email_updated", &util::now_iso())?; }
    let guardado = config::raw_settings();
    if !config::raw_str(&guardado, "email_from").is_empty() && config::raw_str(&guardado, "email_user").is_empty() { db::put_setting("email_user", &config::raw_str(&guardado, "email_from"))?; }
    Ok(json!({"ok": true, "config": email_settings_view()}))
}
fn next_email_id() -> String { format!("EMA-{}{:02}", util::random_hex(4).to_uppercase(), (util::now_ms() % 100 + 100) % 100) }
fn next_unique_email_id() -> String { loop { let id = next_email_id(); if email_row(&id).is_none() { return id; } } }
fn email_json(value: &Value) -> Vec<Value> {
    let text = util::js_string(value);
    serde_json::from_str::<Value>(&text).ok().and_then(|v| v.as_array().cloned()).unwrap_or_default()
}
pub fn email_view(row: &Value) -> Value {
    let adj = email_json(row.get("adjuntos").unwrap_or(&Value::Null));
    let origen = { let o = util::s(row, "origen"); if o.is_empty() { "manual".to_string() } else { o } };
    let secuencia = { let s = util::s(row, "secuencia"); if s.is_empty() { if origen == "ia" { "Agente IA".to_string() } else if origen == "prueba" { "Prueba".to_string() } else { "Manual".to_string() } } else { s } };
    let para = util::s(row, "para");
    let contacto = { let c = util::s(row, "contacto"); if c.is_empty() { para.clone() } else { c } };
    let estado_txt = { let e = util::s(row,"estado"); if e.is_empty() { "borrador".to_string() } else { e } };
    let tono_txt = if origen == "ia" { "IA" } else { "Humano" };
    let adj_count = adj.len();
    json!({"id": util::s(row,"id"), "contacto": contacto, "email": para.clone(), "para": para, "cc": util::s(row,"cc"), "cuenta": util::s(row,"cuenta"), "accountId": util::s(row,"account_id"), "asunto": util::s(row,"asunto"), "cuerpo": util::s(row,"cuerpo"), "estado": estado_txt, "origen": origen, "secuencia": secuencia, "paso": util::s(row,"paso"), "tono": tono_txt, "adjuntos": adj, "adjuntos_count": adj_count, "error": util::s(row,"error"), "message_id": util::s(row,"message_id"), "creado": util::s(row,"creado"), "enviado": util::s(row,"enviado_at")})
}
fn email_row(id: &str) -> Option<Value> { db::query_one(&format!("SELECT {EMAIL_VIEW_FIELDS} FROM emails WHERE id = ?"), params![id]).ok().flatten() }
fn email_insert(record: &Value) -> AppResult<Value> {
    db::execute("INSERT INTO emails (id, para, cc, contacto, cuenta, account_id, asunto, cuerpo, estado, origen, secuencia, paso, adjuntos, error, message_id, creado, enviado_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)", params![
        util::s(record,"id"), util::s(record,"para"), util::s(record,"cc"), util::s(record,"contacto"), util::s(record,"cuenta"), util::s(record,"account_id"), util::s(record,"asunto"), util::s(record,"cuerpo"), { let e = util::s(record,"estado"); if e.is_empty() { "borrador".to_string() } else { e } }, { let o = util::s(record,"origen"); if o.is_empty() { "manual".to_string() } else { o } }, util::s(record,"secuencia"), util::s(record,"paso"), { let a = util::s(record,"adjuntos"); if a.is_empty() { "[]".to_string() } else { a } }, util::s(record,"error"), util::s(record,"message_id"), { let c = util::s(record,"creado"); if c.is_empty() { util::now_iso() } else { c } }, util::s(record,"enviado_at")
    ])?;
    Ok(email_row(&util::s(record,"id")).unwrap_or(Value::Null))
}
fn email_update(id: &str, fields: &[(&str, String)]) -> AppResult<()> {
    if fields.is_empty() { return Ok(()); }
    let sets: Vec<String> = fields.iter().map(|(k, _)| format!("{k} = ?")).collect();
    let mut sql = format!("UPDATE emails SET {} WHERE id = ?", sets.join(", "));
    let mut vals: Vec<rusqlite::types::Value> = fields.iter().map(|(_, v)| rusqlite::types::Value::Text(v.clone())).collect();
    vals.push(rusqlite::types::Value::Text(id.to_string()));
    let db = db::conn();
    let mut stmt = db.prepare(&mut sql)?;
    stmt.execute(rusqlite::params_from_iter(vals))?;
    Ok(())
}
fn email_delete(id: &str) -> AppResult<()> { db::execute("DELETE FROM emails WHERE id = ?", params![id])?; Ok(()) }

fn email_stats() -> Value {
    let rows = db::query_all("SELECT estado, origen, creado, enviado_at FROM emails WHERE substr(CASE WHEN enviado_at <> '' THEN enviado_at ELSE creado END,1,10) >= ? OR estado IN ('borrador','aprobado','error')", params![util::today_iso()]).unwrap_or_default();
    let (mut pending, mut queued, mut sent_today, mut errors, mut total, mut enviados, mut simulados) = (0, 0, 0, 0, 0, 0, 0);
    let today = util::today_iso();
    for r in rows {
        total += 1;
        match util::s(&r, "estado").as_str() {
            "borrador" => pending += 1,
            "aprobado" => { pending += 1; queued += 1; }
            "error" => errors += 1,
            "enviado" | "simulado" => {
                let fecha = { let e = util::s(&r, "enviado_at"); if e.is_empty() { util::s(&r, "creado") } else { e } };
                if fecha.chars().take(10).collect::<String>() == today { sent_today += 1; }
                if util::s(&r, "estado") == "enviado" { enviados += 1; } else { simulados += 1; }
            }
            _ => {}
        }
    }
    json!({"pending": pending, "queued": queued, "sentToday": sent_today, "errors": errors, "total": total, "enviados": enviados, "simulados": simulados})
}
fn shipment_for_email(hint: &str) -> Option<Value> {
    let norm = |x: &str| x.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_uppercase();
    let wanted = norm(hint);
    if wanted.is_empty() { return None; }
    let rows = db::query_all(&format!("SELECT * FROM shipments WHERE is_demo = {} ORDER BY created_at DESC", config::env_flag()), []).ok()?;
    rows.into_iter().find(|r| norm(&util::s(r,"id")) == wanted || norm(&util::s(r,"numero")) == wanted || norm(&util::s(r,"guia")) == wanted)
}
struct EmailPart { nombre: String, mime: String, data: Vec<u8>, ref_json: Value }
fn attachment_email_part(id: &str) -> AppResult<Option<EmailPart>> {
    let Some(row) = attachment_row(id) else { return Ok(None); };
    let path = db::files_dir().join(format!("{}.{}", util::s(&row,"id"), util::s(&row,"ext")));
    let Ok(data) = std::fs::read(&path) else { return Ok(None); };
    if data.len() > EMAIL_MAX_ATTACH { return Err(AppError::bad(format!("El adjunto {} es demasiado grande para correo.", util::s(&row,"nombre")))); }
    let nombre = { let n = util::s(&row,"nombre"); if n.is_empty() { format!("adjunto.{}", util::s(&row,"ext")) } else { n } };
    let mime = { let m = util::s(&row,"mime"); if m.is_empty() { "application/octet-stream".to_string() } else { m } };
    Ok(Some(EmailPart { nombre: nombre.clone(), mime, data, ref_json: json!({"tipo":"archivo","attachment_id": util::s(&row,"id"), "nombre": nombre}) }))
}
fn email_attachments(args: &Value) -> AppResult<Vec<EmailPart>> {
    let mut parts = Vec::new();
    let hint = { let mut h = util::s(args,"envio_id"); if h.is_empty() { h = util::s(args,"shipmentId"); } if h.is_empty() { h = util::s(args,"guia"); } if h.is_empty() { h = util::s(args,"envio"); } h };
    let quiere_guia = matches!(args.get("adjuntar_guia"), Some(Value::Bool(true))) || util::s(args,"adjuntar_guia") == "true" || !hint.is_empty();
    if quiere_guia {
        let Some(ship) = shipment_for_email(&hint) else {
            if !hint.is_empty() { return Err(AppError::bad(format!("No encontré el envío {hint} para adjuntar su guía."))); }
            return Err(AppError::bad("Para adjuntar la guía indica el envío (id, número de orden o número de guía)."));
        };
        parts.push(guide_email_part(&ship));
    }
    let mut ids: Vec<String> = Vec::new();
    if let Some(list) = args.get("attachmentIds").and_then(|v| v.as_array()) { for x in list { let s = util::js_string(x); if !s.is_empty() { ids.push(s); } } }
    if let Some(list) = args.get("adjuntos").and_then(|v| v.as_array()) {
        for x in list {
            if let Value::String(s) = x { if !s.is_empty() { ids.push(s.clone()); } }
            else if let Some(o) = x.as_object() { if util::s(x,"tipo") == "archivo" { let id = { let a = util::s(x,"attachment_id"); if a.is_empty() { util::s(x,"id") } else { a } }; if !id.is_empty() { ids.push(id); } } }
        }
    }
    for id in ids { if let Some(p) = attachment_email_part(&id)? { parts.push(p); } }
    let total: usize = parts.iter().map(|p| p.data.len()).sum();
    if total > EMAIL_MAX_ATTACH { return Err(AppError::bad("Los adjuntos superan los 20 MB permitidos por correo.")); }
    Ok(parts)
}
fn guide_email_part(ship: &Value) -> EmailPart {
    let guide = crate::api_messaging::guide_for_shipment(ship);
    let pdf = crate::guide_pdf::build_guide_pdf(&guide);
    let code = { let s = util::s(&guide, "serie"); let c: String = s.chars().filter(|c| c.is_ascii_alphanumeric()).collect(); if c.is_empty() { util::s(ship, "id") } else { c } };
    let nombre = format!("guia-{code}.pdf");
    EmailPart { nombre: nombre.clone(), mime: "application/pdf".to_string(), data: pdf, ref_json: json!({"tipo":"guia","shipment_id": util::s(ship, "id"), "nombre": nombre}) }
}
fn email_stored_attachments(refs: &[Value]) -> AppResult<Vec<EmailPart>> {
    let mut parts = Vec::new();
    for r in refs {
        let tipo = util::s(r, "tipo");
        if tipo == "archivo" { let id = util::s(r, "attachment_id"); if let Some(p) = attachment_email_part(&id)? { parts.push(p); } }
        else if tipo == "guia" { let sid = util::s(r, "shipment_id"); if let Some(ship) = shipment_for_email(&sid) { parts.push(guide_email_part(&ship)); } }
    }
    Ok(parts)
}
fn es_correo_no_entregable(addr: &str) -> bool {
    let domain = addr.split('@').last().unwrap_or("").to_lowercase();
    if domain.is_empty() { return true; }
    if ["test","invalid","example","localhost","local","localdomain","example.com","example.net","example.org"].contains(&domain.as_str()) { return true; }
    [".test",".invalid",".example",".local",".localhost"].iter().any(|s| domain.ends_with(s))
}

async fn enviar_correo_db(a: &Value) -> AppResult<Value> {
    let s = config::public_settings();
    let destinos = smtp::emails_of(&{ let p = util::s(a,"para"); if p.is_empty() { let t = util::s(a,"to"); if t.is_empty() { let e = util::s(a,"email"); if e.is_empty() { util::s(a,"destinatario") } else { e } } else { t } } else { p } });
    if destinos.is_empty() { return Err(AppError::bad("Falta el correo del destinatario.")); }
    if let Some(malo) = destinos.iter().find(|d| !smtp::is_email(d)) { return Err(AppError::bad(format!("El destinatario no es un correo válido: {malo}"))); }
    let cc_list = smtp::emails_of(&util::s(a,"cc"));
    if let Some(malo) = cc_list.iter().find(|d| !smtp::is_email(d)) { return Err(AppError::bad(format!("El destinatario en copia no es válido: {malo}"))); }
    let cc = cc_list.join(", ");
    let asunto = util::text({ let x = util::s(a,"asunto"); if x.is_empty() { util::s(a,"subject") } else { x } }, 200);
    if asunto.is_empty() { return Err(AppError::bad("Falta el asunto del correo.")); }
    let cuerpo = { let c = util::s(a,"cuerpo"); if c.is_empty() { let t = util::s(a,"text"); if t.is_empty() { util::s(a,"mensaje") } else { t } } else { c } }.trim().to_string();
    let html = util::s(a,"html").trim().to_string();
    if cuerpo.is_empty() && html.is_empty() { return Err(AppError::bad("Falta el mensaje del correo.")); }
    let existing_id = util::s(a,"id");
    let existente = if existing_id.is_empty() { None } else { email_row(&existing_id) };
    let refs_current = existente.as_ref().map(|r| email_json(r.get("adjuntos").unwrap_or(&Value::Null))).unwrap_or_default();
    let parts = if !existing_id.is_empty() { email_stored_attachments(&refs_current)? } else { email_attachments(a)? };
    let refs: Vec<Value> = if !existing_id.is_empty() { refs_current } else { parts.iter().map(|p| p.ref_json.clone()).collect() };
    let id = if existing_id.is_empty() { next_email_id() } else { existing_id.clone() };
    let pick = |key: &str, fb: Option<&str>| -> String { let v = util::s(a,key); if !v.is_empty() { v } else { fb.unwrap_or("").to_string() } };
    let ex_s = |k: &str| existente.as_ref().map(|r| util::s(r,k)).unwrap_or_default();
    let rec_contacto = util::text({ let c = util::s(a,"contacto"); if c.is_empty() { ex_s("contacto") } else { c } },120);
    let rec_cuenta = util::text({ let c = util::s(a,"cuenta"); if c.is_empty() { ex_s("cuenta") } else { c } },120);
    let rec_account_id = { let x = util::s(a,"accountId"); if x.is_empty() { let y = util::s(a,"account_id"); if y.is_empty() { ex_s("account_id") } else { y } } else { x } };
    let rec_creado = { let c = ex_s("creado"); if c.is_empty() { util::now_iso() } else { c } };
    let rec_cuerpo = if cuerpo.is_empty() { html.clone() } else { cuerpo.clone() };
    let rec_origen = pick("origen", Some(&ex_s("origen"))).if_empty("manual");
    let rec_secuencia = util::text(pick("secuencia", Some(&ex_s("secuencia"))),60);
    let rec_paso = util::text(pick("paso", Some(&ex_s("paso"))),40);
    let record = json!({
        "id": id, "para": destinos.join(", "), "cc": cc, "contacto": rec_contacto,
        "cuenta": rec_cuenta,
        "account_id": rec_account_id,
        "asunto": asunto.clone(), "cuerpo": rec_cuerpo,
        "origen": rec_origen, "secuencia": rec_secuencia, "paso": rec_paso,
        "adjuntos": Value::Array(refs.clone()).to_string(), "estado": "borrador", "error": "", "message_id": "", "creado": rec_creado, "enviado_at": ""
    });
    if existente.is_some() {
        email_update(&id, &[("para", util::s(&record,"para")), ("cc", util::s(&record,"cc")), ("contacto", util::s(&record,"contacto")), ("cuenta", util::s(&record,"cuenta")), ("account_id", util::s(&record,"account_id")), ("asunto", asunto.clone()), ("cuerpo", util::s(&record,"cuerpo")), ("origen", util::s(&record,"origen")), ("secuencia", util::s(&record,"secuencia")), ("paso", util::s(&record,"paso")), ("adjuntos", util::s(&record,"adjuntos")), ("estado","borrador".into()), ("error","".into()), ("message_id","".into()), ("enviado_at","".into())])?;
    } else { email_insert(&record)?; }
    if let Some(reservado) = destinos.iter().find(|d| es_correo_no_entregable(d)) {
        let msg = format!("Ese contacto es de demostración y su correo ({reservado}) no existe: escribe una dirección real para enviar.");
        email_update(&id, &[("estado","error".into()), ("error", msg.clone())])?;
        return Err(AppError::bad(msg));
    }
    if config::emails_sent_today() >= util::n(&s, "daily_cap") as i64 {
        let msg = format!("Límite diario de correos alcanzado ({}). Súbelo en Ajustes → Envío y cuotas.", util::n(&s,"daily_cap") as i64);
        email_update(&id, &[("estado","error".into()), ("error", msg.clone())])?;
        return Err(AppError::bad(msg));
    }
    let raw = config::raw_settings();
    let pass = config::raw_str(&raw, "email_pass");
    let from = util::s(&s,"email_from");
    if from.is_empty() || pass.trim().is_empty() {
        let msg = "El correo saliente no está configurado. Carga el correo y la contraseña de aplicación en Ajustes → Correo.";
        email_update(&id, &[("estado","error".into()), ("error", msg.into())])?;
        return Err(AppError::bad(msg));
    }
    let opts = MailOptions {
        host: { let h = util::s(&s,"email_host"); if h.is_empty() { "smtp.gmail.com".to_string() } else { h } }, port: util::n(&s,"email_port") as u16,
        secure: util::n(&s,"email_port") as u16 == 465, user: { let u = util::s(&s,"email_user"); if u.is_empty() { from.clone() } else { u } }, pass,
        from: from.clone(), from_name: { let n = util::s(&s,"email_from_name"); if n.is_empty() { util::s(&s,"sender_name") } else { n } },
        to: util::s(&record,"para"), cc: util::s(&record,"cc"), reply_to: { let r = util::s(&s,"email_reply_to"); if r.is_empty() { from.clone() } else { r } },
        subject: asunto, text: util::s(&record,"cuerpo"), html: if html.is_empty() { None } else { Some(html) },
        attachments: parts.iter().map(|p| MailAttachment { nombre: p.nombre.clone(), mime: p.mime.clone(), data: p.data.clone() }).collect(), timeout_ms: 25000,
    };
    match smtp::send_mail(&opts).await {
        Ok(res) => {
            let now = util::now_iso();
            email_update(&id, &[("estado","enviado".into()), ("enviado_at", now), ("message_id", res.message_id.clone()), ("error","".into()), ("adjuntos", Value::Array(refs).to_string())])?;
            let aviso = format!("Correo enviado desde {}{}", from, if parts.is_empty() { ".".to_string() } else { format!(" con {} adjunto(s).", parts.len()) });
            Ok(json!({"ok": true, "id": id, "enviado": true, "simulado": false, "message_id": res.message_id, "destinatarios": res.destinatarios, "adjuntos": parts.len(), "correo": email_view(&email_row(&id).unwrap_or(Value::Null)), "aviso": aviso}))
        }
        Err(e) => { email_update(&id, &[("estado","error".into()), ("error", e.message.clone())])?; Err(e) }
    }
}
trait IfEmpty { fn if_empty(self, fb: &str) -> String; }
impl IfEmpty for String { fn if_empty(self, fb: &str) -> String { if self.is_empty() { fb.to_string() } else { self } } }

pub async fn email_send(payload: &Value, _actor: Option<&Actor>) -> AppResult<Value> { enviar_correo_db(payload).await }
pub fn email_draft(payload: &Value) -> AppResult<Value> {
    let a = payload;
    let destinos = smtp::emails_of(&{ let p = util::s(a,"para"); if p.is_empty() { let t = util::s(a,"to"); if t.is_empty() { util::s(a,"email") } else { t } } else { p } });
    if destinos.is_empty() { return Err(AppError::bad("Falta el correo del destinatario.")); }
    if let Some(malo) = destinos.iter().find(|d| !smtp::is_email(d)) { return Err(AppError::bad(format!("El destinatario no es un correo válido: {malo}"))); }
    let asunto = util::text({ let x = util::s(a,"asunto"); if x.is_empty() { util::s(a,"subject") } else { x } }, 200);
    if asunto.is_empty() { return Err(AppError::bad("Falta el asunto del correo.")); }
    let cuerpo = { let c = util::s(a,"cuerpo"); if c.is_empty() { let t = util::s(a,"text"); if t.is_empty() { util::s(a,"mensaje") } else { t } } else { c } }.trim().to_string();
    if cuerpo.is_empty() { return Err(AppError::bad("Falta el mensaje del correo.")); }
    let existing_id = util::s(a,"id");
    let existente = if existing_id.is_empty() { None } else { email_row(&existing_id) };
    let wants_att = util::truthy(a.get("adjuntar_guia")) || !util::s(a,"envio_id").is_empty() || !util::s(a,"guia").is_empty() || a.get("attachmentIds").is_some();
    let refs = if wants_att { email_attachments(a)?.iter().map(|p| p.ref_json.clone()).collect::<Vec<_>>() } else { Vec::new() };
    let refs = if refs.is_empty() { existente.as_ref().map(|r| email_json(r.get("adjuntos").unwrap_or(&Value::Null))).unwrap_or_default() } else { refs };
    let id = if existing_id.is_empty() { next_email_id() } else { existing_id.clone() };
    let ex_s = |k: &str| existente.as_ref().map(|r| util::s(r,k)).unwrap_or_default();
    let d_contacto = { let c = util::s(a,"contacto"); if c.is_empty() { let c2 = ex_s("contacto"); if c2.is_empty() { destinos[0].clone() } else { c2 } } else { c } };
    let d_cuenta = { let c = util::s(a,"cuenta"); if c.is_empty() { ex_s("cuenta") } else { c } };
    let d_account = { let x = util::s(a,"accountId"); if x.is_empty() { let y = util::s(a,"account_id"); if y.is_empty() { ex_s("account_id") } else { y } } else { x } };
    let d_origen = { let o = util::s(a,"origen"); if o.is_empty() { ex_s("origen") } else { o } }.if_empty("manual");
    let d_secuencia = { let x = util::s(a,"secuencia"); if x.is_empty() { ex_s("secuencia") } else { x } };
    let d_creado = { let c = ex_s("creado"); if c.is_empty() { util::now_iso() } else { c } };
    let record = json!({
        "id": id, "para": destinos.join(", "), "cc": smtp::emails_of(&util::s(a,"cc")).join(", "),
        "contacto": d_contacto,
        "cuenta": d_cuenta,
        "account_id": d_account,
        "asunto": asunto, "cuerpo": cuerpo, "origen": d_origen,
        "secuencia": d_secuencia, "paso": "",
        "adjuntos": Value::Array(refs).to_string(), "estado": "borrador", "error": "", "message_id": "", "creado": d_creado, "enviado_at": ""
    });
    if existente.is_some() { email_update(&id, &[("para", util::s(&record,"para")), ("cc", util::s(&record,"cc")), ("contacto", util::s(&record,"contacto")), ("cuenta", util::s(&record,"cuenta")), ("account_id", util::s(&record,"account_id")), ("asunto", util::s(&record,"asunto")), ("cuerpo", util::s(&record,"cuerpo")), ("origen", util::s(&record,"origen")), ("adjuntos", util::s(&record,"adjuntos")), ("estado","borrador".into()), ("error","".into()), ("message_id","".into()), ("enviado_at","".into())])?; }
    else { email_insert(&record)?; }
    Ok(json!({"ok": true, "id": id, "correo": email_view(&email_row(&id).unwrap_or(Value::Null)), "aviso": "Guardado como borrador en la Bandeja IA."}))
}

pub fn email_bulk_create(payload: &Value, estado: &str) -> AppResult<Value> {
    let mut recipients: Vec<(String, String, String, String)> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for item in util::arr(payload, "destinatarios") {
        let (raw_email, contacto, cuenta, account_id) = match &item {
            Value::String(s) => (s.clone(), String::new(), String::new(), String::new()),
            Value::Object(_) => {
                let mut e = util::s(&item,"email"); if e.is_empty() { e = util::s(&item,"para"); } if e.is_empty() { e = util::s(&item,"correo"); } if e.is_empty() { e = util::s(&item,"destinatario"); }
                let mut c = util::s(&item,"contacto"); if c.is_empty() { c = util::s(&item,"nombre"); }
                let cu = util::s(&item,"cuenta");
                let mut id = util::s(&item,"accountId"); if id.is_empty() { id = util::s(&item,"account_id"); }
                (e, util::text(c,120), util::text(cu,120), id)
            }
            _ => continue,
        };
        let email = raw_email.trim().to_lowercase();
        if email.is_empty() || seen.contains(&email) { continue; }
        if !smtp::is_email(&email) { return Err(AppError::bad(format!("El destinatario no es un correo válido: {email}"))); }
        seen.insert(email.clone());
        recipients.push((email.clone(), if contacto.is_empty() { email } else { contacto }, cuenta, account_id));
    }
    if recipients.is_empty() { return Err(AppError::bad("Selecciona al menos un destinatario o escribe un correo.")); }
    if recipients.len() > EMAIL_BULK_MAX { return Err(AppError::bad(format!("Máximo {EMAIL_BULK_MAX} destinatarios por envío."))); }
    let asunto = util::text(util::s(payload,"asunto"), 200);
    if asunto.is_empty() { return Err(AppError::bad("Falta el asunto del correo.")); }
    let cuerpo = util::s(payload,"cuerpo").trim().to_string();
    if cuerpo.is_empty() { return Err(AppError::bad("Falta el mensaje del correo.")); }
    let cc_list = smtp::emails_of(&util::s(payload,"cc"));
    if let Some(malo) = cc_list.iter().find(|d| !smtp::is_email(d)) { return Err(AppError::bad(format!("El destinatario en copia no es válido: {malo}"))); }
    let cc = cc_list.join(", ");
    let adj = email_attachments(payload)?;
    let refs: Vec<Value> = adj.iter().map(|p| p.ref_json.clone()).collect();
    let refs_json = Value::Array(refs).to_string();
    let secuencia = { let s = util::text(util::s(payload,"secuencia"), 60); if s.is_empty() { "Envío múltiple".to_string() } else { s } };
    let mut ids = Vec::new();
    for (email, contacto, cuenta, account_id) in &recipients {
        let id = next_unique_email_id();
        let rec = json!({"id": id, "para": email, "cc": cc, "contacto": contacto, "cuenta": cuenta, "account_id": account_id, "asunto": personalize(&asunto, email, contacto, cuenta), "cuerpo": personalize(&cuerpo, email, contacto, cuenta), "estado": estado, "origen": "campana", "secuencia": secuencia, "paso": "", "adjuntos": refs_json, "error": "", "message_id": "", "creado": util::now_iso(), "enviado_at": ""});
        email_insert(&rec)?;
        ids.push(Value::String(id));
    }
    let cantidad = ids.len();
    Ok(json!({"ok": true, "ids": ids, "cantidad": cantidad, "estado": estado}))
}
fn personalize(value: &str, email: &str, contacto: &str, cuenta: &str) -> String {
    let contacto_norm = if contacto.to_lowercase() == email.to_lowercase() { "" } else { contacto };
    let nombre = if !contacto_norm.is_empty() { contacto_norm } else if !cuenta.is_empty() { cuenta } else { "cliente" };
    let cliente = if !cuenta.is_empty() { cuenta } else if !contacto_norm.is_empty() { contacto_norm } else { "cliente" };
    let re_cli = regex::Regex::new(r"(?i)\{\{\s*(cliente|cuenta|empresa)\s*\}\}").unwrap();
    let re_con = regex::Regex::new(r"(?i)\{\{\s*(contacto|nombre)\s*\}\}").unwrap();
    let re_em = regex::Regex::new(r"(?i)\{\{\s*email\s*\}\}").unwrap();
    let out = re_con.replace_all(value, nombre).to_string();
    let out = re_cli.replace_all(&out, cliente).to_string();
    re_em.replace_all(&out, email).to_string()
}
pub fn email_bulk_draft(payload: &Value) -> AppResult<Value> {
    let mut res = email_bulk_create(payload, "borrador")?;
    let n = util::n(&res, "cantidad") as i64;
    res["aviso"] = json!(format!("{n} borrador{} guardado{} en la Bandeja IA.", if n == 1 { "" } else { "es" }, if n == 1 { "" } else { "s" }));
    Ok(res)
}
pub fn email_bulk_queue(payload: &Value) -> AppResult<Value> {
    let mut res = email_bulk_create(payload, "aprobado")?;
    let n = util::n(&res, "cantidad") as i64;
    res["aviso"] = json!(format!("{n} correo{} en cola para envío.", if n == 1 { "" } else { "s" }));
    Ok(res)
}

pub async fn email_test(payload: &Value) -> AppResult<Value> {
    let s = config::public_settings();
    let target = { let t = util::s(payload,"to"); if t.is_empty() { let p = util::s(payload,"para"); if p.is_empty() { util::s(&s,"email_from") } else { p } } else { t } };
    let to = smtp::emails_of(&target).into_iter().next().unwrap_or_default();
    if !smtp::is_email(&to) { return Err(AppError::bad("Indica un correo de destino válido para la prueba.")); }
    if util::s(&s,"email_from").is_empty() { return Err(AppError::bad("Primero guarda el correo del remitente.")); }
    let raw = config::raw_settings();
    let pass = config::raw_str(&raw, "email_pass");
    if pass.trim().is_empty() { return Err(AppError::bad("Primero guarda la contraseña de aplicación de Gmail.")); }
    let from = util::s(&s,"email_from");
    let id = next_email_id();
    let asunto = format!("Prueba de correo · {}", { let b = util::s(&s,"brand_name"); if b.is_empty() { "Luxe Grip CRM".to_string() } else { b } });
    let cuerpo = format!("Hola,\n\nEste correo confirma que {} ya puede enviar correos desde {}.\n\nServidor: {}:{}\nEnviado: {}\n\n— Luxe Grip CRM", { let b = util::s(&s,"brand_name"); if b.is_empty() { "el CRM".to_string() } else { b } }, from, util::s(&s,"email_host"), util::n(&s,"email_port") as i64, util::now_iso());
    email_insert(&json!({"id":id,"para":to,"cc":"","contacto":"Prueba","cuenta":"","account_id":"","asunto":asunto,"cuerpo":cuerpo,"estado":"borrador","origen":"prueba","secuencia":"Prueba","paso":"","adjuntos":"[]","error":"","message_id":"","creado":util::now_iso(),"enviado_at":""}))?;
    let opts = MailOptions { host: util::s(&s,"email_host"), port: util::n(&s,"email_port") as u16, secure: util::n(&s,"email_port") as u16 == 465, user: { let u = util::s(&s,"email_user"); if u.is_empty() { from.clone() } else { u } }, pass, from: from.clone(), from_name: util::s(&s,"email_from_name"), to: to.clone(), cc: String::new(), reply_to: { let r = util::s(&s,"email_reply_to"); if r.is_empty() { from } else { r } }, subject: asunto, text: cuerpo, html: None, attachments: vec![], timeout_ms: 25000 };
    match smtp::send_mail(&opts).await {
        Ok(res) => { email_update(&id, &[("estado","enviado".into()),("enviado_at",util::now_iso()),("message_id",res.message_id.clone()),("error","".into())])?; Ok(json!({"ok":true,"to":to,"message_id":res.message_id,"aviso":format!("Correo de prueba enviado a {to}.")})) }
        Err(e) => { email_update(&id, &[("estado","error".into()),("error",e.message.clone())])?; Err(e) }
    }
}

pub fn email_data() -> Value {
    let rows = db::query_all(&format!("SELECT {EMAIL_VIEW_FIELDS} FROM emails ORDER BY creado DESC LIMIT 200"), []).unwrap_or_default();
    json!({"config": email_settings_view(), "emails": rows.iter().map(email_view).collect::<Vec<_>>(), "stats": email_stats(), "quota": config::quota_status()})
}
pub fn inbox_data() -> Value {
    let rows = db::query_all(&format!("SELECT {EMAIL_VIEW_FIELDS} FROM emails ORDER BY creado DESC LIMIT 200"), []).unwrap_or_default();
    json!({"emails": rows.iter().map(email_view).collect::<Vec<_>>(), "stats": email_stats(), "quota": config::quota_status()})
}
pub fn save_draft(payload: &Value) -> AppResult<Value> {
    let id = util::s(payload,"id");
    if id.is_empty() { return Err(AppError::bad("Falta el correo que se va a guardar")); }
    let row = email_row(&id).ok_or_else(|| AppError::bad("Correo no encontrado en la Bandeja IA"))?;
    let estado = util::s(&row,"estado");
    if !["borrador","aprobado","error"].contains(&estado.as_str()) { return Err(AppError::bad("Ese correo ya se procesó y no se puede editar")); }
    let para_raw = { let p = util::s(payload,"para"); if p.is_empty() { let e = util::s(payload,"email"); if e.is_empty() { util::s(&row,"para") } else { e } } else { p } };
    let para = smtp::emails_of(&para_raw).join(", ");
    if let Some(malo) = smtp::emails_of(&para).iter().find(|d| !smtp::is_email(d)) { return Err(AppError::bad(format!("El destinatario no es un correo válido: {malo}"))); }
    let asunto = { let a = util::text(util::s(payload,"asunto"),200); if a.is_empty() { util::s(&row,"asunto") } else { a } };
    let cuerpo = if payload.get("cuerpo").is_some() { util::s(payload,"cuerpo") } else { util::s(&row,"cuerpo") };
    let contacto = { let c = util::text(util::s(payload,"contacto"),120); if c.is_empty() { util::s(&row,"contacto") } else { c } };
    email_update(&id, &[("para",para),("asunto",asunto),("cuerpo",cuerpo),("contacto",contacto),("estado","borrador".into()),("error","".into())])?;
    Ok(json!({"ok": true, "correo": email_view(&email_row(&id).unwrap_or(Value::Null))}))
}
pub async fn send_draft(payload: &Value) -> AppResult<Value> {
    let id = if let Some(Value::String(s)) = payload.get("id") { s.clone() } else if let Value::String(s) = payload { s.clone() } else { util::s(payload,"id") };
    let row = email_row(&id).ok_or_else(|| AppError::bad("Correo no encontrado en la Bandeja IA"))?;
    let estado = util::s(&row,"estado");
    if !["borrador","aprobado","error"].contains(&estado.as_str()) { return Err(AppError::bad("Ese correo ya se envió o se descartó")); }
    let para_payload = util::s(payload,"para");
    let para = { let p = smtp::emails_of(&para_payload).join(", "); if p.is_empty() { util::s(&row,"para") } else { p } };
    let asunto = { let a = util::text(util::s(payload,"asunto"),200); if a.is_empty() { util::s(&row,"asunto") } else { a } };
    let cuerpo = if payload.get("cuerpo").is_some() { util::s(payload,"cuerpo") } else { util::s(&row,"cuerpo") };
    let args = json!({"id": util::s(&row,"id"), "para": para, "cc": util::s(&row,"cc"), "asunto": asunto, "cuerpo": cuerpo, "contacto": util::s(&row,"contacto"), "cuenta": util::s(&row,"cuenta"), "accountId": util::s(&row,"account_id"), "origen": util::s(&row,"origen"), "secuencia": util::s(&row,"secuencia"), "paso": util::s(&row,"paso")});
    let res = enviar_correo_db(&args).await?;
    Ok(json!({"ok": true, "id": res.get("id"), "correo": res.get("correo"), "simulated": res.get("simulado").and_then(|v| v.as_bool()).unwrap_or(false), "aviso": res.get("aviso")}))
}
pub fn discard_draft(payload: &Value) -> AppResult<Value> {
    let id = if let Some(Value::String(s)) = payload.get("id") { s.clone() } else if let Value::String(s) = payload { s.clone() } else { util::s(payload,"id") };
    let row = email_row(&id).ok_or_else(|| AppError::bad("Correo no encontrado en la Bandeja IA"))?;
    email_delete(&id)?;
    Ok(json!({"ok": true, "descartado": util::s(&row,"id")}))
}
pub fn approve_all_drafts() -> AppResult<Value> {
    let rows = db::query_all("SELECT id FROM emails WHERE estado = 'borrador' ORDER BY creado LIMIT 20", [])?;
    for r in &rows { email_update(&util::s(r,"id"), &[("estado","aprobado".into())])?; }
    let pending = db::scalar_i64("SELECT COUNT(*) FROM emails WHERE estado = 'borrador'", []);
    let queued = db::scalar_i64("SELECT COUNT(*) FROM emails WHERE estado = 'aprobado'", []);
    Ok(json!({"approved": rows.len(), "pending": pending, "queued": queued}))
}
pub async fn process_email_queue(payload: &Value) -> AppResult<Value> {
    let ids: Vec<String> = util::arr(payload, "ids").iter().map(util::js_string).filter(|s| !s.is_empty()).take(EMAIL_BULK_MAX).collect();
    let s = config::public_settings();
    let lote = util::n(&s,"batch_size").max(1.0).min(20.0) as i64;
    let rows = if ids.is_empty() {
        db::query_all("SELECT id FROM emails WHERE estado = 'aprobado' ORDER BY creado LIMIT ?", params![lote])?
    } else {
        let marks = ids.iter().map(|_| "?").collect::<Vec<_>>().join(",");
        let mut vals: Vec<rusqlite::types::Value> = ids.iter().map(|x| rusqlite::types::Value::Text(x.clone())).collect();
        vals.push(rusqlite::types::Value::Integer(lote));
        let db = db::conn();
        let mut stmt = db.prepare(&format!("SELECT id FROM emails WHERE estado = 'aprobado' AND id IN ({marks}) ORDER BY creado LIMIT ?"))?;
        let mapped = stmt.query_map(rusqlite::params_from_iter(vals), |r| db::row_to_json(r))?;
        let mut out = Vec::new(); for r in mapped { out.push(r?); } out
    };
    let mut processed = 0; let mut sent = 0; let mut simulated = 0; let mut errors = 0; let mut detalle = Vec::new();
    for row in rows {
        if config::emails_sent_today() >= util::n(&s,"daily_cap") as i64 { break; }
        processed += 1;
        let id = util::s(&row,"id");
        match send_draft(&json!({"id": id})).await {
            Ok(res) => { if res.get("simulated").and_then(|v| v.as_bool()).unwrap_or(false) { simulated += 1; } else { sent += 1; } detalle.push(json!({"id": id, "estado": res.get("correo").map(|c| util::s(c,"estado")).unwrap_or_default(), "error": ""})); }
            Err(e) => { errors += 1; detalle.push(json!({"id": id, "estado": "error", "error": e.message})); }
        }
    }
    let pendientes = if ids.is_empty() { db::scalar_i64("SELECT COUNT(*) FROM emails WHERE estado = 'aprobado'", []) } else {
        let marks = ids.iter().map(|_| "?").collect::<Vec<_>>().join(",");
        let vals: Vec<rusqlite::types::Value> = ids.iter().map(|x| rusqlite::types::Value::Text(x.clone())).collect();
        let db = db::conn(); db.query_row(&format!("SELECT COUNT(*) FROM emails WHERE estado = 'aprobado' AND id IN ({marks})"), rusqlite::params_from_iter(vals), |r| r.get::<_, i64>(0)).unwrap_or(0)
    };
    let cupo = (util::n(&s,"daily_cap") as i64 - config::emails_sent_today()).max(0);
    Ok(json!({"processed": processed, "sent": sent, "simulated": simulated, "errors": errors, "detalle": detalle, "pendientes": pendientes, "cupoRestante": cupo}))
}

pub async fn dispatch(method: &str, payload: &Value, actor: Option<&Actor>) -> Option<AppResult<Value>> {
    match method {
        "createAttachment" => Some(create_attachment(payload)),
        "deleteAttachment" => Some(delete_attachment(payload)),
        "attachmentsFor" => Some(attachments_for(&{ let a = util::s(payload,"refId"); if a.is_empty() { util::s(payload,"ref_id") } else { a } })),
        "emailConfig" => Some(Ok(email_settings_view())),
        "emailSaveConfig" => Some(email_save_config(payload)),
        "emailData" => Some(Ok(email_data())),
        "emailSend" => Some(email_send(payload, actor).await),
        "emailDraft" => Some(email_draft(payload)),
        "emailBulkDraft" => Some(email_bulk_draft(payload)),
        "emailBulkQueue" => Some(email_bulk_queue(payload)),
        "emailTest" => Some(email_test(payload).await),
        "inboxData" => Some(Ok(inbox_data())),
        "saveDraft" => Some(save_draft(payload)),
        "sendDraft" => Some(send_draft(payload).await),
        "discardDraft" => Some(discard_draft(payload)),
        "approveAllDrafts" => Some(approve_all_drafts()),
        "processEmailQueue" => Some(process_email_queue(payload).await),
        _ => None,
    }
}
