use crate::config;
use crate::db;
use crate::error::{AppError, AppResult};
use crate::guide_pdf;
use crate::smtp::{self, MailAttachment, MailOptions};
use crate::users::Actor;
use crate::util;
use rusqlite::params;
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::time::Duration;

const GRAPH: &str = "https://graph.facebook.com/v21.0";
const DEFAULT_ORDER_SMS: &str = "Hola {{contacto}}, recibimos tu pedido {{numero}} en {{marca}}: {{producto}}. Te avisaremos cuando tu guía de envío esté lista. — {{marca}}";
const DEFAULT_GUIDE_SMS: &str = "Hola {{contacto}}, tu pedido ya tiene guía {{guia}} con {{transportista}}. Rastréala aquí: {{tracking_url}} — {{marca}}";

fn setting(key: &str) -> String { db::setting(key) }
fn setting_or(key: &str, fallback: &str) -> String {
    let v = setting(key);
    if v.trim().is_empty() { fallback.to_string() } else { v }
}
fn bool_setting(key: &str, fallback: bool) -> bool {
    let v = setting(key).trim().to_lowercase();
    if v.is_empty() { return fallback; }
    v != "false" && v != "0" && v != "no"
}
fn bool_field(payload: &Value, key: &str, fallback: bool) -> bool {
    match payload.get(key) {
        None | Some(Value::Null) => fallback,
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => { let l = s.trim().to_lowercase(); l == "true" || l == "1" || l == "on" || l == "si" || l == "sí" }
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0) != 0.0,
        _ => fallback,
    }
}
fn norm_key(value: &str) -> String {
    value.to_lowercase().chars().map(|c| match c {
        'á'|'à'|'ä'|'â' => 'a', 'é'|'è'|'ë'|'ê' => 'e', 'í'|'ì'|'ï'|'î' => 'i',
        'ó'|'ò'|'ö'|'ô' => 'o', 'ú'|'ù'|'ü'|'û' => 'u', 'ñ' => 'n', _ => c,
    }).filter(|c| !('\u{0300}'..='\u{036f}').contains(c)).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}
fn urlencode(value: &str) -> String {
    use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
    utf8_percent_encode(value, NON_ALPHANUMERIC).to_string()
}
fn audit(actor: Option<&Actor>, accion: &str, entidad: &str, id: &str, detalle: &str) {
    let actor_id = actor.map(|a| a.id.clone()).unwrap_or_default();
    let label = actor.map(|a| if a.nombre.is_empty() { a.usuario.clone() } else { a.nombre.clone() }).unwrap_or_else(|| "Sistema".to_string());
    let _ = db::execute("INSERT INTO audit_log (actor_id, actor, accion, entidad, entidad_id, detalle, ts) VALUES (?, ?, ?, ?, ?, ?, ?)", params![actor_id, label, accion, entidad, id, detalle, util::now_iso()]);
}
fn alnum(value: &str) -> String { value.chars().filter(|c| c.is_ascii_alphanumeric()).collect() }

pub fn normalize_phone(raw: &str, default_country: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() { return None; }
    let has_plus = trimmed.starts_with('+');
    let digits: String = trimmed.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() < 7 { return None; }
    let country: String = default_country.chars().filter(|c| c.is_ascii_digit()).collect();
    let country = if country.is_empty() { "1".to_string() } else { country };
    let full = if has_plus {
        digits
    } else if digits.len() == 10 && country == "1" {
        format!("1{digits}")
    } else if digits.len() == 11 && digits.starts_with('1') {
        digits
    } else if digits.len() <= 10 && country != "1" {
        format!("{country}{digits}")
    } else {
        digits
    };
    if full.len() < 8 || full.len() > 15 { return None; }
    Some(format!("+{full}"))
}

fn tracking_url(carrier: &str, guia: &str) -> String {
    let clean = alnum(guia);
    let c = carrier.to_lowercase();
    if c.contains("ups") { format!("https://www.ups.com/track?tracknum={clean}") }
    else if c.contains("fedex") { format!("https://www.fedex.com/fedextrack/?trknbr={clean}") }
    else { format!("https://tools.usps.com/go/TrackConfirmAction?tLabels={clean}") }
}

/* ------------------------------------------------------------------ */
/* Plantillas de correo transaccional                                  */
/* ------------------------------------------------------------------ */

pub fn seed_email_templates() {
    let now = util::now_iso();
    let seeds: [(&str, &str, &str, &str, &str); 6] = [
        ("bienvenida", "Bienvenida al cliente", "Bienvenido a {{marca}}", "Hola {{contacto}},\n\nTe damos la bienvenida a {{marca}}. Tu cuenta {{cliente}} quedó registrada y tu asesor es {{asesor}}.\n\nQuedamos atentos a tus pedidos personalizados.\n\n{{marca}}", "Hi {{contacto}},\n\nWelcome to {{marca}}. Your account {{cliente}} is registered. We are ready for your custom orders.\n\n{{marca}}"),
        ("prospecto_asignado", "Asignación de prospecto", "Te asignaron el prospecto {{cliente}}", "Hola {{asesor}},\n\nSe te asignó el prospecto {{cliente}}.\nSiguiente acción: {{accion}}\n\n{{marca}}", "Hi {{asesor}},\n\nThe prospect {{cliente}} was assigned to you.\n\n{{marca}}"),
        ("guia_generada", "Guía generada", "Tu guía {{serie}} está lista", "Hola {{contacto}},\n\nGeneramos la guía {{serie}} (tracking {{guia}}) para {{destino}}.\nTransportista: {{transportista}}.\n\nPuedes seguirla aquí: {{tracking_url}}\n\n{{marca}}", "Hi {{contacto}},\n\nWe created waybill {{serie}} (tracking {{guia}}) to {{destino}}.\nCarrier: {{transportista}}.\n\nTrack it here: {{tracking_url}}\n\n{{marca}}"),
        ("estado_envio", "Cambio de estado del envío", "Tu envío {{serie}} cambió a {{estado}}", "Hola {{contacto}},\n\nEl envío {{serie}} pasó al estado: {{estado}}.\n{{detalle}}\n\nSigue tu envío: {{tracking_url}}\n\n{{marca}}", "Hi {{contacto}},\n\nShipment {{serie}} is now: {{estado}}.\n{{detalle}}\n\nTrack it: {{tracking_url}}\n\n{{marca}}"),
        ("entrega_confirmada", "Confirmación de entrega", "Entregamos tu envío {{serie}}", "Hola {{contacto}},\n\nConfirmamos la entrega del envío {{serie}} en {{destino}}.\nGracias por confiar en {{marca}}.", "Hi {{contacto}},\n\nShipment {{serie}} was delivered to {{destino}}.\nThanks for trusting {{marca}}."),
        ("novedad_registrada", "Registro de novedad", "Novedad en tu envío {{serie}}", "Hola {{contacto}},\n\nRegistramos una novedad en el envío {{serie}}: {{detalle}}.\nNuestro equipo te contactará para resolverla.\n\n{{marca}}", "Hi {{contacto}},\n\nWe registered an exception on shipment {{serie}}: {{detalle}}.\n\n{{marca}}"),
    ];
    for (key, nombre, asunto_es, cuerpo_es, cuerpo_en) in seeds {
        let _ = db::execute("INSERT INTO email_templates (key, nombre, asunto_es, asunto_en, cuerpo_es, cuerpo_en, activo, updated_at) VALUES (?, ?, ?, ?, ?, ?, 1, ?) ON CONFLICT(key) DO NOTHING", params![key, nombre, asunto_es, "", cuerpo_es, cuerpo_en, now]);
    }
}

pub fn render_template(body: &str, vars: &Value) -> String {
    let re = match regex::Regex::new(r"\{\{\s*([\w.]+)\s*\}\}") { Ok(r) => r, Err(_) => return body.to_string() };
    re.replace_all(body, |caps: &regex::Captures| {
        let key = caps.get(1).map(|m| m.as_str()).unwrap_or("");
        vars.get(key).map(util::js_string).unwrap_or_default()
    }).to_string()
}

fn record_email_event(plantilla: &str, ref_id: &str, ref_key: &str, para: &str, estado: &str, mensaje: &str) {
    let _ = db::execute("INSERT INTO email_events (plantilla, ref_id, ref_key, para, estado, mensaje, ts) VALUES (?, ?, ?, ?, ?, ?, ?) ON CONFLICT(ref_key) DO UPDATE SET estado = excluded.estado, mensaje = excluded.mensaje, para = excluded.para, ts = excluded.ts", params![plantilla, ref_id, ref_key, para, estado, mensaje, util::now_iso()]);
}

pub async fn send_transactional_email(key: &str, ref_id: &str, ref_key: &str, para: &str, vars: &Value, attachments: Vec<MailAttachment>) -> Value {
    seed_email_templates();
    let tpl = match db::query_one("SELECT * FROM email_templates WHERE key = ?", params![key]) { Ok(Some(r)) => r, _ => return json!({"ok": false, "estado": "sin plantilla", "error": "Plantilla de correo no encontrada"}) };
    if !util::truthy(tpl.get("activo")) { return json!({"ok": false, "estado": "inactiva", "error": "La plantilla está inactiva"}); }
    let para = para.trim().to_lowercase();
    if para.is_empty() || !smtp::is_email(&para) {
        record_email_event(key, ref_id, ref_key, &para, "sin destinatario", "Correo destino inválido");
        return json!({"ok": false, "estado": "sin destinatario", "error": "El cliente no tiene un correo válido"});
    }
    if let Ok(Some(prev)) = db::query_one("SELECT estado FROM email_events WHERE ref_key = ?", params![ref_key]) {
        let est = util::s(&prev, "estado");
        if est == "enviado" || est == "simulado" { return json!({"ok": true, "estado": "duplicado", "duplicado": true, "para": para}); }
    }
    let mut all_vars = vars.as_object().cloned().unwrap_or_default();
    all_vars.entry("marca".to_string()).or_insert_with(|| json!(setting_or("brand_name", "Luxe Grip")));
    let vars_obj = Value::Object(all_vars);
    let asunto_raw = { let t = util::s(&tpl, "asunto_es"); if t.trim().is_empty() { util::s(&tpl, "nombre") } else { t } };
    let cuerpo_raw = util::s(&tpl, "cuerpo_es");
    let asunto = render_template(&asunto_raw, &vars_obj);
    let cuerpo = render_template(&cuerpo_raw, &vars_obj);
    let from = setting("email_from");
    let pass = setting("email_pass");
    if from.trim().is_empty() || pass.trim().is_empty() {
        record_email_event(key, ref_id, ref_key, &para, "simulado", "SMTP no configurado");
        return json!({"ok": true, "estado": "simulado", "simulado": true, "para": para, "asunto": asunto, "aviso": "SMTP no configurado: correo registrado como simulado"});
    }
    let host = setting_or("email_host", "smtp.gmail.com");
    let port = setting("email_port").parse::<u16>().unwrap_or(465);
    let user = { let u = setting("email_user"); if u.is_empty() { from.clone() } else { u } };
    let from_name = { let n = setting("email_from_name"); if n.is_empty() { setting_or("sender_name", &setting_or("brand_name", "Luxe Grip")) } else { n } };
    let reply_to = { let r = setting("email_reply_to"); if r.is_empty() { from.clone() } else { r } };
    let opts = MailOptions { host, port, secure: port == 465, user, pass, from: from.clone(), from_name, to: para.clone(), cc: String::new(), reply_to, subject: asunto.clone(), text: cuerpo.clone(), html: Some(smtp::text_to_html(&cuerpo)), attachments, timeout_ms: 25000 };
    match smtp::send_mail(&opts).await {
        Ok(res) => {
            record_email_event(key, ref_id, ref_key, &para, "enviado", "");
            json!({"ok": true, "estado": "enviado", "para": para, "asunto": asunto, "message_id": res.message_id})
        }
        Err(err) => {
            record_email_event(key, ref_id, ref_key, &para, "error", &err.message);
            json!({"ok": false, "estado": "error", "error": err.message, "para": para})
        }
    }
}

/* ------------------------------------------------------------------ */
/* Twilio SMS                                                          */
/* ------------------------------------------------------------------ */

pub fn twilio_public_config() -> Value {
    let sid = setting("twilio_account_sid");
    let token = setting("twilio_auth_token");
    let from = setting("twilio_phone_from");
    let service = setting("twilio_messaging_service_sid");
    let default_country = setting_or("twilio_default_country", "1");
    let enabled = bool_setting("twilio_enabled", true);
    let ready = !sid.is_empty() && !token.is_empty() && (!from.is_empty() || !service.is_empty());
    let recent = db::query_all("SELECT id, flujo, ref_type, ref_id, telefono, cuerpo, estado, twilio_sid, twilio_estado, error, creado, enviado_at FROM sms_messages ORDER BY creado DESC LIMIT 15", []).unwrap_or_default();
    let sent = db::scalar_i64("SELECT COUNT(*) FROM sms_messages WHERE estado = 'enviado'", []);
    let errors = db::scalar_i64("SELECT COUNT(*) FROM sms_messages WHERE estado = 'error'", []);
    let token_masked = util::mask_key(&token);
    json!({
        "ok": true,
        "provider": "twilio",
        "accountSid": sid,
        "authTokenSet": !token.is_empty(),
        "authTokenMasked": token_masked,
        "phoneFrom": from,
        "messagingServiceSid": service,
        "defaultCountry": default_country,
        "enabled": enabled,
        "ready": ready,
        "canSend": ready && enabled,
        "updated": setting("twilio_updated"),
        "recent": recent,
        "stats": {"enviados": sent, "errores": errors},
        "webhookUrl": "https://crmluxegrip.online/api/webhooks/twilio"
    })
}

pub fn save_twilio_config(payload: &Value, actor: Option<&Actor>) -> AppResult<Value> {
    let p = payload.as_object().cloned().unwrap_or_default();
    if let Some(v) = p.get("accountSid") {
        let sid = util::text(util::js_string(v), 60);
        if !sid.is_empty() && !(sid.starts_with("AC") && sid.len() == 34 && sid.chars().skip(2).all(|c| c.is_ascii_hexdigit())) {
            return Err(AppError::bad("El Account SID de Twilio debe empezar por AC y tener 34 caracteres (ej. ACxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx)."));
        }
        db::put_setting("twilio_account_sid", &sid)?;
    }
    if let Some(v) = p.get("phoneFrom") {
        let raw = util::text(util::js_string(v), 40);
        if raw.is_empty() {
            db::put_setting("twilio_phone_from", "")?;
        } else {
            let country = p.get("defaultCountry").map(util::js_string).unwrap_or_else(|| setting_or("twilio_default_country", "1"));
            let normalized = normalize_phone(&raw, &country).ok_or_else(|| AppError::bad("El número emisor de Twilio no es válido. Usa formato E.164, por ejemplo +15125550100."))?;
            db::put_setting("twilio_phone_from", &normalized)?;
        }
    }
    if let Some(v) = p.get("messagingServiceSid") {
        let sid = util::text(util::js_string(v), 60);
        if !sid.is_empty() && !(sid.starts_with("MG") && sid.len() == 34 && sid.chars().skip(2).all(|c| c.is_ascii_hexdigit())) {
            return Err(AppError::bad("El Messaging Service SID debe empezar por MG y tener 34 caracteres."));
        }
        db::put_setting("twilio_messaging_service_sid", &sid)?;
    }
    if let Some(v) = p.get("defaultCountry") {
        let cc: String = util::js_string(v).chars().filter(|c| c.is_ascii_digit()).collect();
        let cc = if cc.is_empty() { "1".to_string() } else { cc };
        db::put_setting("twilio_default_country", &cc)?;
    }
    if let Some(v) = p.get("enabled") {
        let enabled = match v { Value::Bool(b) => *b, other => { let l = util::js_string(other).to_lowercase(); l == "true" || l == "1" || l == "on" } };
        db::put_setting("twilio_enabled", if enabled { "true" } else { "false" })?;
    }
    let clear = matches!(p.get("clearToken"), Some(Value::Bool(true))) || util::js_string(p.get("clearToken").unwrap_or(&Value::Null)).to_lowercase() == "true";
    let token_new: String = p.get("authToken").map(|v| util::js_string(v).chars().filter(|c| !c.is_whitespace()).collect()).unwrap_or_default();
    if clear {
        db::execute("DELETE FROM settings WHERE key = 'twilio_auth_token'", [])?;
        db::put_setting("twilio_updated", &util::now_iso())?;
    } else if !token_new.is_empty() {
        db::put_setting("twilio_auth_token", &util::text(token_new, 300))?;
        db::put_setting("twilio_updated", &util::now_iso())?;
    }
    audit(actor, "configurar", "twilio", "", "Credenciales de Twilio actualizadas");
    Ok(json!({"ok": true, "config": twilio_public_config()}))
}

struct SmsRequest<'a> {
    to: &'a str,
    body: &'a str,
    template: &'a str,
    flow: &'a str,
    ref_type: &'a str,
    ref_id: &'a str,
    ref_key: &'a str,
    force: bool,
}

async fn send_sms_internal(req: SmsRequest<'_>) -> Value {
    let country = setting_or("twilio_default_country", "1");
    let Some(to) = normalize_phone(req.to, &country) else {
        return json!({"ok": false, "estado": "sin telefono", "error": "El cliente no tiene un teléfono válido para SMS"});
    };
    let ref_key = if req.ref_key.trim().is_empty() { format!("sms:{}", util::random_hex(8)) } else { req.ref_key.trim().to_string() };
    if let Ok(Some(prev)) = db::query_one("SELECT * FROM sms_messages WHERE ref_key = ?", params![ref_key]) {
        let est = util::s(&prev, "estado");
        return json!({"ok": est == "enviado", "estado": est, "duplicado": true, "id": util::s(&prev, "id"), "telefono": util::s(&prev, "telefono"), "twilio_sid": util::s(&prev, "twilio_sid"), "error": util::s(&prev, "error")});
    }
    let id = format!("SMS-{}", util::random_hex(6).to_uppercase());
    let now = util::now_iso();
    let body = util::text(req.body, 1600);
    let row_sid = setting("twilio_account_sid");
    let token = setting("twilio_auth_token");
    let from = setting("twilio_phone_from");
    let service = setting("twilio_messaging_service_sid");
    let enabled = bool_setting("twilio_enabled", true);
    let configured = !row_sid.is_empty() && !token.is_empty() && (!from.is_empty() || !service.is_empty());
    let sender = if !service.is_empty() { service.clone() } else { from.clone() };
    if !configured || (!enabled && !req.force) {
        let estado = if !configured { "sin configurar" } else { "desactivado" };
        let error = if !configured { "Twilio no está configurado (Account SID, Auth Token y número emisor)." } else { "El envío de SMS está desactivado en Ajustes → Twilio." };
        let _ = db::execute("INSERT OR IGNORE INTO sms_messages (id, ref_key, flujo, ref_type, ref_id, telefono, remitente, cuerpo, estado, proveedor, error, creado) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 'twilio', ?, ?)", params![id, ref_key, req.flow, req.ref_type, req.ref_id, to, sender, body, estado, error, now]);
        return json!({"ok": false, "id": id, "estado": estado, "error": error, "telefono": to});
    }
    let _ = db::execute("INSERT OR IGNORE INTO sms_messages (id, ref_key, flujo, ref_type, ref_id, telefono, remitente, cuerpo, estado, proveedor, creado) VALUES (?, ?, ?, ?, ?, ?, ?, ?, 'pendiente', 'twilio', ?)", params![id, ref_key, req.flow, req.ref_type, req.ref_id, to, sender, body, now]);
    let base = std::env::var("TWILIO_API_BASE").unwrap_or_else(|_| "https://api.twilio.com".to_string());
    let endpoint = format!("{}/2010-04-01/Accounts/{}/Messages.json", base.trim_end_matches('/'), row_sid);
    let mut form: Vec<(String, String)> = vec![("To".into(), to.clone()), ("Body".into(), body.clone())];
    if !service.is_empty() { form.push(("MessagingServiceSid".into(), service)); } else { form.push(("From".into(), from)); }
    let client = match reqwest::Client::builder().timeout(Duration::from_secs(25)).build() { Ok(c) => c, Err(err) => return json!({"ok": false, "id": id, "estado": "error", "error": format!("No se pudo iniciar cliente HTTP: {err}")}) };
    let response = client.post(&endpoint).basic_auth(&row_sid, Some(&token)).form(&form).send().await;
    match response {
        Err(err) => {
            let msg = format!("No se pudo conectar con Twilio: {err}");
            let _ = db::execute("UPDATE sms_messages SET estado = 'error', error = ? WHERE id = ?", params![msg, id]);
            json!({"ok": false, "id": id, "estado": "error", "error": msg, "telefono": to})
        }
        Ok(resp) => {
            let status = resp.status();
            let raw = resp.text().await.unwrap_or_default();
            let data: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
            if status.is_success() {
                let sid = util::s(&data, "sid");
                let tstatus = util::s(&data, "status");
                let _ = db::execute("UPDATE sms_messages SET estado = 'enviado', twilio_sid = ?, twilio_estado = ?, enviado_at = ?, error = '' WHERE id = ?", params![sid, tstatus, util::now_iso(), id]);
                json!({"ok": true, "id": id, "estado": "enviado", "telefono": to, "twilio_sid": sid, "twilio_estado": tstatus})
            } else {
                let msg = { let m = util::s(&data, "message"); if m.is_empty() { let e = data.get("error").and_then(|x| x.get("message")).map(util::js_string).unwrap_or_default(); if e.is_empty() { util::text(raw.chars().take(200).collect::<String>(), 200) } else { e } } else { m } };
                let code = util::s(&data, "code");
                let detail = if code.is_empty() { format!("Twilio rechazó el SMS ({}): {}", status.as_u16(), msg) } else { format!("Twilio rechazó el SMS ({} · código {}): {}", status.as_u16(), code, msg) };
                let _ = db::execute("UPDATE sms_messages SET estado = 'error', error = ? WHERE id = ?", params![detail, id]);
                json!({"ok": false, "id": id, "estado": "error", "error": detail, "telefono": to, "twilio_code": code})
            }
        }
    }
}

pub async fn twilio_test(payload: &Value, actor: Option<&Actor>) -> AppResult<Value> {
    let to = { let a = util::s(payload, "to"); if a.is_empty() { util::s(payload, "telefono") } else { a } };
    if to.trim().is_empty() { return Err(AppError::bad("Escribe un número de destino para la prueba.")); }
    let body = { let m = util::s(payload, "mensaje"); if m.is_empty() { format!("Prueba de SMS desde {} · el envío de Twilio está conectado.", setting_or("brand_name", "Luxe Grip")) } else { m } };
    let res = send_sms_internal(SmsRequest { to: &to, body: &body, template: "prueba", flow: "prueba", ref_type: "prueba", ref_id: "", ref_key: "", force: true }).await;
    audit(actor, "probar", "twilio", "", &format!("SMS de prueba a {} · {}", to, util::s(&res, "estado")));
    Ok(json!({"ok": res.get("ok").and_then(|v| v.as_bool()).unwrap_or(false), "result": res, "config": twilio_public_config()}))
}

/* ------------------------------------------------------------------ */
/* Canales Meta (WhatsApp / Messenger / Instagram)                     */
/* ------------------------------------------------------------------ */

async fn graph_send(url: &str, body: &Value) -> Value {
    let client = match reqwest::Client::builder().timeout(Duration::from_secs(25)).build() { Ok(c) => c, Err(err) => return json!({"ok": false, "estado": "error", "error": format!("No se pudo iniciar cliente HTTP: {err}")}) };
    match client.post(url).json(body).send().await {
        Err(err) => json!({"ok": false, "estado": "error", "error": format!("No se pudo conectar con Meta: {err}")}),
        Ok(resp) => {
            let status = resp.status();
            let raw = resp.text().await.unwrap_or_default();
            let data: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
            if status.is_success() {
                let id = { let a = data.pointer("/messages/0/id").map(util::js_string).unwrap_or_default(); if a.is_empty() { util::s(&data, "message_id") } else { a } };
                json!({"ok": true, "estado": "enviado", "message_id": id})
            } else {
                let detail = data.get("error").and_then(|e| e.get("message")).map(util::js_string).unwrap_or_else(|| util::text(raw.chars().take(200).collect::<String>(), 200));
                let code = data.get("error").and_then(|e| e.get("code")).map(util::js_string).unwrap_or_default();
                let extra = if code == "131047" { " Fuera de la ventana de 24 h: Meta exige una plantilla aprobada." } else { "" };
                json!({"ok": false, "estado": "error", "error": format!("Meta rechazó el mensaje ({}): {}{}", status.as_u16(), detail, extra), "code": code})
            }
        }
    }
}

pub async fn send_whatsapp_text(telefono: &str, mensaje: &str) -> Value {
    let s = config::public_settings();
    let phone_id: String = util::s(&s, "wa_phone_id").chars().filter(|c| c.is_ascii_digit()).collect();
    let token = util::s(&s, "wa_token");
    if phone_id.is_empty() || token.is_empty() {
        return json!({"ok": false, "canal": "whatsapp", "estado": "sin configurar", "error": "WhatsApp Cloud API no está configurado (Phone Number ID y Access Token)."});
    }
    let to: String = telefono.chars().filter(|c| c.is_ascii_digit()).collect();
    if to.len() < 8 { return json!({"ok": false, "canal": "whatsapp", "estado": "sin telefono", "error": "Teléfono inválido para WhatsApp"}); }
    let body = json!({"messaging_product": "whatsapp", "to": to, "type": "text", "text": {"body": util::text(mensaje, 4000)}});
    let url = format!("{GRAPH}/{phone_id}/messages");
    let client = match reqwest::Client::builder().timeout(Duration::from_secs(25)).build() { Ok(c) => c, Err(err) => return json!({"ok": false, "canal": "whatsapp", "estado": "error", "error": err.to_string()}) };
    match client.post(&url).bearer_auth(&token).json(&body).send().await {
        Err(err) => json!({"ok": false, "canal": "whatsapp", "estado": "error", "error": format!("No se pudo conectar con WhatsApp: {err}")}),
        Ok(resp) => {
            let status = resp.status();
            let raw = resp.text().await.unwrap_or_default();
            let data: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
            if status.is_success() {
                let id = data.pointer("/messages/0/id").map(util::js_string).unwrap_or_default();
                json!({"ok": true, "canal": "whatsapp", "estado": "enviado", "destinatario": to, "message_id": id})
            } else {
                let detail = data.get("error").and_then(|e| e.get("message")).map(util::js_string).unwrap_or_else(|| util::text(raw.chars().take(200).collect::<String>(), 200));
                let code = data.get("error").and_then(|e| e.get("code")).map(util::js_string).unwrap_or_default();
                let extra = if code == "131047" { " Fuera de la ventana de 24 h: Meta exige una plantilla aprobada." } else { "" };
                json!({"ok": false, "canal": "whatsapp", "estado": "error", "error": format!("WhatsApp rechazó el envío ({}): {}{}", status.as_u16(), detail, extra), "code": code})
            }
        }
    }
}

pub async fn send_messenger_text(psid: &str, mensaje: &str) -> Value {
    let token = setting("meta_page_token");
    if token.is_empty() || psid.trim().is_empty() {
        return json!({"ok": false, "canal": "messenger", "estado": "sin configurar", "error": "Messenger no está configurado (Page Access Token) o el cliente no tiene ID de conversación."});
    }
    let url = format!("{GRAPH}/me/messages?access_token={}", urlencode(&token));
    let body = json!({"recipient": {"id": psid}, "messaging_type": "UPDATE", "message": {"text": util::text(mensaje, 2000)}});
    let mut res = graph_send(&url, &body).await;
    if let Some(obj) = res.as_object_mut() { obj.insert("canal".into(), json!("messenger")); obj.insert("destinatario".into(), json!(psid)); }
    res
}

pub async fn send_instagram_text(igsid: &str, mensaje: &str) -> Value {
    let token = setting("ig_token");
    let account = setting("ig_account_id");
    if token.is_empty() || account.is_empty() || igsid.trim().is_empty() {
        return json!({"ok": false, "canal": "instagram", "estado": "sin configurar", "error": "Instagram no está configurado (cuenta profesional y token) o el cliente no tiene ID de conversación."});
    }
    let url = format!("{GRAPH}/{}/messages?access_token={}", account, urlencode(&token));
    let body = json!({"recipient": {"id": igsid}, "message": {"text": util::text(mensaje, 2000)}});
    let mut res = graph_send(&url, &body).await;
    if let Some(obj) = res.as_object_mut() { obj.insert("canal".into(), json!("instagram")); obj.insert("destinatario".into(), json!(igsid)); }
    res
}

/* ------------------------------------------------------------------ */
/* Contactos y automatizaciones                                        */
/* ------------------------------------------------------------------ */

fn read_chats_threads() -> Vec<Value> {
    let raw = db::query_one("SELECT value FROM app_state WHERE key = 'chatsData'", []).ok().flatten().map(|r| util::s(&r, "value")).unwrap_or_default();
    let data: Value = serde_json::from_str(&raw).unwrap_or(json!({}));
    data.get("threads").and_then(|v| v.as_array()).cloned().unwrap_or_default()
}

pub fn resolve_contact(account_id: &str, account_name: &str, fallback_contact: &str, fallback_phone: &str) -> Value {
    let mut account = Value::Null;
    if !account_id.trim().is_empty() {
        account = db::query_one("SELECT * FROM accounts WHERE id = ?", params![account_id]).ok().flatten().unwrap_or(Value::Null);
    }
    if account.is_null() && !account_name.trim().is_empty() {
        account = db::query_one("SELECT * FROM accounts WHERE lower(nombre) = lower(?) AND is_demo = ? LIMIT 1", params![account_name, config::env_flag()]).ok().flatten().unwrap_or(Value::Null);
    }
    let mut nombre = if account.is_null() { account_name.to_string() } else { util::s(&account, "nombre") };
    if nombre.is_empty() { nombre = account_name.to_string(); }
    let mut contacto = if account.is_null() { String::new() } else { util::s(&account, "contacto") };
    if contacto.is_empty() { contacto = fallback_contact.to_string(); }
    let mut email = if account.is_null() { String::new() } else { util::s(&account, "email") };
    let mut telefono = if account.is_null() { String::new() } else { util::s(&account, "telefono") };
    if telefono.trim().is_empty() { telefono = fallback_phone.to_string(); }
    let mut canal = String::new();
    let mut externo = String::new();
    let mut thread_id = String::new();
    let phone_digits: String = telefono.chars().filter(|c| c.is_ascii_digit()).collect();
    let mut threads = read_chats_threads();
    threads.sort_by(|a, b| util::s(b, "ultima_fecha").cmp(&util::s(a, "ultima_fecha")));
    for th in &threads {
        let th_account = util::s(th, "accountId");
        let th_cuenta = norm_key(&util::s(th, "cuenta"));
        let th_phone: String = util::s(th, "telefono").chars().filter(|c| c.is_ascii_digit()).collect();
        let th_canal = util::s(th, "canal").to_lowercase();
        let match_account = !account_id.is_empty() && th_account == account_id;
        let match_name = !nombre.is_empty() && th_cuenta == norm_key(&nombre);
        let match_phone = phone_digits.len() >= 7 && (th_phone.ends_with(&phone_digits) || phone_digits.ends_with(&th_phone));
        if !(match_account || match_name || match_phone) { continue; }
        if !["whatsapp", "messenger", "instagram"].contains(&th_canal.as_str()) { continue; }
        if !th_canal.is_empty() {
            canal = th_canal;
            let ext = { let e = util::s(th, "externo_id"); if e.is_empty() { util::s(th, "telefono") } else { e } };
            externo = ext;
            thread_id = util::s(th, "id");
            if telefono.is_empty() {
                let p = util::s(th, "telefono");
                if !p.is_empty() { telefono = p; }
            }
            if email.is_empty() { email = util::s(th, "email"); }
            break;
        }
    }
    let account_out = if account.is_null() { String::new() } else { util::s(&account, "id") };
    json!({"accountId": account_out, "cuenta": nombre, "contacto": contacto, "email": email, "telefono": telefono, "canal": canal, "externoId": externo, "threadId": thread_id})
}

fn log_automation_event(flow: &str, ref_type: &str, ref_id: &str, canal: &str, destinatario: &str, estado: &str, detalle: &str) {
    let _ = db::execute("INSERT INTO automation_events (flujo, ref_type, ref_id, canal, destinatario, estado, detalle, ts) VALUES (?, ?, ?, ?, ?, ?, ?, ?)", params![flow, ref_type, ref_id, canal, destinatario, estado, detalle, util::now_iso()]);
}
fn log_automation_run(flow: &str, ref_type: &str, ref_id: &str, estado: &str, resumen: &str, detalle: &str) {
    let _ = db::execute("INSERT INTO automation_runs (flujo, ref_type, ref_id, estado, resumen, detalle, ts) VALUES (?, ?, ?, ?, ?, ?, ?)", params![flow, ref_type, ref_id, estado, resumen, detalle, util::now_iso()]);
}

pub fn guide_for_shipment(row: &Value) -> Value {
    let settings = config::public_settings();
    let serie = { let s = util::s(row, "serie"); if s.is_empty() { util::s(row, "numero") } else { s } };
    let guia = util::s(row, "guia");
    let carrier = util::s(row, "transportista");
    let ciudad = util::s(row, "ciudad");
    let estado_geo = util::s(row, "estado_geo");
    let zip = util::s(row, "zip");
    let destino_linea = [ciudad.clone(), estado_geo.clone(), zip.clone()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" ");
    let origen_linea = [util::s(&settings, "ship_from_line1"), util::s(&settings, "ship_from_city")].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ");
    let origen_nombre = { let n = util::s(&settings, "ship_from_name"); if n.is_empty() { "Luxe Grip".to_string() } else { n } };
    json!({
        "numero": serie, "serie": serie, "guia": guia.clone(), "codigo": alnum(&guia),
        "transportista": carrier, "servicio": util::s(row, "servicio"), "estado": util::s(row, "estado"),
        "peso": util::s(row, "peso"), "items": util::s(row, "items"), "valor": util::n(row, "valor"),
        "valorDeclarado": util::n(row, "valor_declarado"), "bultos": util::n(row, "bultos"),
        "notas": util::s(row, "notas"), "eta": util::s(row, "eta"), "creado": util::s(row, "created_at"),
        "trackingUrl": tracking_url(&util::s(row, "transportista"), &guia),
        "destino": {"cuenta": util::s(row, "cuenta"), "contacto": util::s(row, "contacto"), "linea1": util::s(row, "direccion"), "ciudad": destino_linea, "pais": "Estados Unidos"},
        "origen": {"nombre": origen_nombre, "linea1": origen_linea, "ciudad": "", "pais": "Estados Unidos"}
    })
}

pub async fn notify_order_created(order_id: &str) -> Value {
    let flow = "pedido_generado";
    if !bool_setting("automation_order_enabled", true) || !bool_setting("automation_order_sms", true) {
        return json!({"flujo": flow, "ok": true, "omitido": true, "motivo": "Automatización de pedido desactivada"});
    }
    let Ok(Some(order)) = db::query_one("SELECT * FROM custom_orders WHERE id = ?", params![order_id]) else {
        return json!({"flujo": flow, "ok": false, "error": "Pedido no encontrado"});
    };
    let account_id = util::s(&order, "account_id");
    let account_name = util::s(&order, "cuenta");
    let contact = resolve_contact(&account_id, &account_name, &util::s(&order, "contacto"), &util::s(&order, "telefono"));
    let telefono = { let t = util::s(&contact, "telefono"); if t.is_empty() { util::s(&order, "telefono") } else { t } };
    if telefono.trim().is_empty() {
        log_automation_event(flow, "pedido", order_id, "sms", "", "sin telefono", "El cliente no tiene teléfono registrado");
        return json!({"flujo": flow, "ok": false, "omitido": true, "motivo": "El cliente no tiene teléfono registrado", "sms": {"estado": "sin telefono"}});
    }
    let template = { let t = setting("automation_order_sms_template"); if t.trim().is_empty() { DEFAULT_ORDER_SMS.to_string() } else { t } };
    let vars_contacto = { let c = util::s(&contact, "contacto"); if c.is_empty() { util::s(&contact, "cuenta") } else { c } };
    let vars_numero = { let n = util::s(&order, "numero"); if n.is_empty() { format!("#{order_id}") } else { n } };
    let vars_total = format!("${:.2}", if util::n(&order, "precio_total") > 0.0 { util::n(&order, "precio_total") } else { util::n(&order, "precio") * util::n(&order, "cantidad").max(1.0) });
    let vars = json!({
        "contacto": vars_contacto,
        "cliente": util::s(&contact, "cuenta"), "numero": vars_numero,
        "producto": util::s(&order, "producto"), "material": util::s(&order, "material"),
        "cantidad": util::n(&order, "cantidad") as i64,
        "total": vars_total,
        "marca": setting_or("brand_name", "Luxe Grip")
    });
    let body = render_template(&template, &vars);
    let res = send_sms_internal(SmsRequest { to: &telefono, body: &body, template: "pedido_creado", flow, ref_type: "pedido", ref_id: order_id, ref_key: &format!("pedido_sms:{order_id}"), force: false }).await;
    let estado = util::s(&res, "estado");
    log_automation_event(flow, "pedido", order_id, "sms", &telefono, &estado, &res.get("error").map(util::js_string).unwrap_or_default());
    let estado_run = if res.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) || estado == "duplicado" { "ok" } else { "incompleto" };
    log_automation_run(flow, "pedido", order_id, estado_run, "SMS de confirmación de pedido", &res.to_string());
    json!({"flujo": flow, "ok": res.get("ok").and_then(|v| v.as_bool()).unwrap_or(false), "sms": res})
}

pub async fn notify_guide_generated(shipment_id: &str) -> Value {
    let flow = "guia_generada";
    if !bool_setting("automation_guide_enabled", true) {
        return json!({"flujo": flow, "ok": true, "omitido": true, "motivo": "Automatización de guía desactivada"});
    }
    let Ok(Some(row)) = db::query_one("SELECT * FROM shipments WHERE id = ?", params![shipment_id]) else {
        return json!({"flujo": flow, "ok": false, "error": "Envío no encontrado"});
    };
    let contact = resolve_contact(&util::s(&row, "account_id"), &util::s(&row, "cuenta"), &util::s(&row, "contacto"), "");
    let guide = guide_for_shipment(&row);
    let serie = util::s(&guide, "serie");
    let guia = util::s(&guide, "guia");
    let carrier = util::s(&guide, "transportista");
    let url_track = util::s(&guide, "trackingUrl");
    let destino = { let c = guide.get("destino").map(|d| util::s(d, "ciudad")).unwrap_or_default(); if c.is_empty() { util::s(&row, "destino") } else { c } };
    let contacto_nombre = { let c = util::s(&contact, "contacto"); if c.is_empty() { util::s(&contact, "cuenta") } else { c } };
    let marca = setting_or("brand_name", "Luxe Grip");
    let vars_fecha = util::s(&guide, "creado").chars().take(10).collect::<String>();
    let vars = json!({
        "marca": marca.clone(), "contacto": contacto_nombre.clone(), "cliente": util::s(&contact, "cuenta"),
        "serie": serie.clone(), "guia": guia.clone(), "estado": util::s(&guide, "estado"), "destino": destino.clone(),
        "transportista": carrier.clone(), "servicio": util::s(&guide, "servicio"), "tracking": url_track.clone(),
        "tracking_url": url_track.clone(), "items": util::s(&guide, "items"), "peso": util::s(&guide, "peso"),
        "valor": util::s(&guide, "valor"), "fecha": vars_fecha
    });
    let guide_message = format!("Hola {}, tu pedido {} ya tiene guía {} con {}. Rastréala aquí: {} — {}", contacto_nombre, serie, guia, carrier, url_track, marca);
    let do_email = bool_setting("automation_guide_email", true);
    let do_channel = bool_setting("automation_guide_channel", true);
    let do_sms = bool_setting("automation_guide_sms", true);
    let email = util::s(&contact, "email");
    let telefono = util::s(&contact, "telefono");
    let canal = util::s(&contact, "canal");
    let externo = util::s(&contact, "externoId");

    let email_fut = async {
        if !do_email { return json!({"ok": false, "estado": "desactivado", "canal": "email"}); }
        let pdf = guide_pdf::build_guide_pdf(&guide);
        let file_name = format!("guia-{}.pdf", { let c = alnum(&serie); if c.is_empty() { alnum(&guia) } else { c } });
        let att = MailAttachment { nombre: file_name, mime: "application/pdf".to_string(), data: pdf };
        send_transactional_email("guia_generada", shipment_id, &format!("guia:{shipment_id}"), &email, &vars, vec![att]).await
    };
    let channel_fut = async {
        if !do_channel { return json!({"ok": false, "estado": "desactivado", "canal": "canal"}); }
        if canal.is_empty() && telefono.is_empty() { return json!({"ok": false, "estado": "sin canal", "error": "El cliente no tiene conversación ni teléfono registrado"}); }
        if canal == "messenger" { return send_messenger_text(&externo, &guide_message).await; }
        if canal == "instagram" { return send_instagram_text(&externo, &guide_message).await; }
        if canal == "whatsapp" || !telefono.is_empty() {
            let wa_phone = { let t = util::s(&contact, "telefono"); if t.is_empty() { externo.clone() } else { t } };
            return send_whatsapp_text(&wa_phone, &guide_message).await;
        }
        json!({"ok": false, "estado": "sin canal", "canal": canal, "error": "El canal del cliente no está soportado para envío automático"})
    };
    let sms_fut = async {
        if !do_sms { return json!({"ok": false, "estado": "desactivado", "canal": "sms"}); }
        let template = { let t = setting("automation_guide_sms_template"); if t.trim().is_empty() { DEFAULT_GUIDE_SMS.to_string() } else { t } };
        let body = render_template(&template, &vars);
        send_sms_internal(SmsRequest { to: &telefono, body: &body, template: "guia_generada", flow, ref_type: "envio", ref_id: shipment_id, ref_key: &format!("guia_sms:{shipment_id}"), force: false }).await
    };
    let (email_res, channel_res, sms_res) = tokio::join!(email_fut, channel_fut, sms_fut);

    let email_state = util::s(&email_res, "estado");
    let channel_state = util::s(&channel_res, "estado");
    let sms_state = util::s(&sms_res, "estado");
    let channel_label = if canal.is_empty() { "whatsapp".to_string() } else { canal.clone() };
    log_automation_event(flow, "envio", shipment_id, "email", &email, &email_state, &email_res.get("error").map(util::js_string).unwrap_or_default());
    let channel_dest = { let x = util::s(&contact, "telefono"); if x.is_empty() { externo.clone() } else { x } };
    log_automation_event(flow, "envio", shipment_id, &channel_label, &channel_dest, &channel_state, &channel_res.get("error").map(util::js_string).unwrap_or_default());
    log_automation_event(flow, "envio", shipment_id, "sms", &telefono, &sms_state, &sms_res.get("error").map(util::js_string).unwrap_or_default());
    let count_ok = [&email_res, &channel_res, &sms_res].iter().filter(|r| r.get("ok").and_then(|v| v.as_bool()).unwrap_or(false)).count();
    let resumen = format!("Guía {} · correo {} · {} {} · SMS {}", guia, email_state, channel_label, channel_state, sms_state);
    let run_estado = if count_ok == 3 { "ok" } else if count_ok > 0 { "parcial" } else { "sin enviar" };
    let detail = json!({"email": email_res, "canal": channel_res, "sms": sms_res}).to_string();
    log_automation_run(flow, "envio", shipment_id, run_estado, &resumen, &detail);
    json!({"flujo": flow, "ok": count_ok > 0, "envio": shipment_id, "resumen": resumen, "canales": {"email": email_res, "canal": channel_res, "sms": sms_res}, "enviados": count_ok})
}

/* ------------------------------------------------------------------ */
/* Automatizaciones (API y UI)                                         */
/* ------------------------------------------------------------------ */

fn custom_automations() -> Vec<Value> {
    let raw = setting("automations_custom");
    if raw.trim().is_empty() { return Vec::new(); }
    let val: Value = serde_json::from_str(&raw).unwrap_or(json!([]));
    val.as_array().cloned().unwrap_or_default()
}
fn save_custom_automations(list: &[Value]) -> AppResult<()> {
    db::put_setting("automations_custom", &Value::Array(list.to_vec()).to_string())?;
    Ok(())
}
fn flow_counts(flow: &str) -> (i64, String, String) {
    let runs = db::scalar_i64("SELECT COUNT(*) FROM automation_runs WHERE flujo = ?", params![flow]);
    let last = db::query_one("SELECT estado, ts FROM automation_runs WHERE flujo = ? ORDER BY id DESC LIMIT 1", params![flow]).ok().flatten();
    let last_estado = last.as_ref().map(|r| util::s(r, "estado")).unwrap_or_default();
    let last_ts = last.as_ref().map(|r| util::s(r, "ts")).unwrap_or_default();
    (runs, last_estado, last_ts)
}
fn builtin_guide() -> Value {
    let enabled = bool_setting("automation_guide_enabled", true);
    let email = bool_setting("automation_guide_email", true);
    let channel = bool_setting("automation_guide_channel", true);
    let sms = bool_setting("automation_guide_sms", true);
    let (runs, last_estado, last_ts) = flow_counts("guia_generada");
    let refs = db::scalar_i64("SELECT COUNT(DISTINCT ref_id) FROM automation_runs WHERE flujo = 'guia_generada'", []);
    let sms_template = { let t = setting("automation_guide_sms_template"); if t.trim().is_empty() { DEFAULT_GUIDE_SMS.to_string() } else { t } };
    let metrica = if runs > 0 { format!("{} envío(s) notificados · último estado: {}", runs, if last_estado.is_empty() { "ok" } else { &last_estado }) } else { "Sin ejecuciones todavía".to_string() };
    json!({
        "id": "AUT-GUIA", "builtin": "guia", "nombre": "La guía · aviso automático al cliente", "flujo": "Envíos",
        "disparador": "Guía generada / orden de envío desde USPS", "condicion": "Al generar la guía del envío",
        "accion": "Correo con la guía + WhatsApp o canal del cliente + SMS con la guía",
        "activa": enabled, "cuentas": refs, "ejecuciones": runs, "metrica": metrica,
        "canales": {"email": email, "whatsapp": channel, "sms": sms},
        "plantilla_sms": sms_template, "ultima_ejecucion": last_ts,
        "descripcion": "Se dispara en el momento en que se genera la guía. El correo incluye la guía en PDF; el canal usa la última conversación del cliente (WhatsApp, Messenger o Instagram) y el SMS lleva el número de guía con Twilio."
    })
}
fn builtin_order() -> Value {
    let enabled = bool_setting("automation_order_enabled", true);
    let sms = bool_setting("automation_order_sms", true);
    let (runs, last_estado, last_ts) = flow_counts("pedido_generado");
    let refs = db::scalar_i64("SELECT COUNT(DISTINCT ref_id) FROM automation_runs WHERE flujo = 'pedido_generado'", []);
    let sms_template = { let t = setting("automation_order_sms_template"); if t.trim().is_empty() { DEFAULT_ORDER_SMS.to_string() } else { t } };
    let metrica = if runs > 0 { format!("{} pedido(s) confirmados · último estado: {}", runs, if last_estado.is_empty() { "ok" } else { &last_estado }) } else { "Sin ejecuciones todavía".to_string() };
    json!({
        "id": "AUT-PEDIDO", "builtin": "pedido", "nombre": "Pedido confirmado por SMS", "flujo": "Pedidos",
        "disparador": "Pedido generado", "condicion": "Al registrar un pedido nuevo",
        "accion": "SMS de confirmación al cliente con Twilio",
        "activa": enabled, "cuentas": refs, "ejecuciones": runs, "metrica": metrica,
        "canales": {"sms": sms}, "plantilla_sms": sms_template, "ultima_ejecucion": last_ts,
        "descripcion": "Envía un SMS al cliente cuando se registra su pedido para confirmar la recepción y avisar que la guía se enviará al generarse."
    })
}

pub fn automations_data() -> AppResult<Value> {
    seed_email_templates();
    let guide = builtin_guide();
    let order = builtin_order();
    let mut automations = vec![guide.clone(), order.clone()];
    automations.extend(custom_automations());
    let active = automations.iter().filter(|a| util::truthy(a.get("activa"))).count();
    let total_runs = db::scalar_i64("SELECT COUNT(*) FROM automation_runs", []);
    let events = db::query_all("SELECT * FROM automation_events ORDER BY id DESC LIMIT 40", []).unwrap_or_default();
    let twilio = twilio_public_config();
    let options = json!({
        "triggers": ["Guía generada / orden de envío desde USPS", "Pedido generado", "Propuesta abierta 3+ veces sin respuesta", "Nuevo lead corporativo entrante", "Caída de Score IA > 15 puntos", "Contrato firmado", "SLA de respuesta vencido"],
        "tones": ["Plantilla automática del CRM", "Ejecutivo directo con resumen ROI", "Técnico consultivo con caso de éxito", "Ágil de alto volumen"],
        "actions": ["Correo con la guía + WhatsApp/canal + SMS", "SMS de confirmación al cliente", "Enviar a Bandeja IA para aprobación", "Auto-enviar dentro de horario laboral", "Crear tarea para el ejecutivo"]
    });
    Ok(json!({
        "ok": true,
        "automations": automations,
        "kpis": {"active": active, "total": automations.len(), "timeSaved": ((total_runs as f64) * 0.08 * 10.0).round() / 10.0, "responseRate": 0, "influenced": 0, "influencedDeals": 0, "runs": total_runs},
        "options": options,
        "events": events,
        "twilio": {"ready": util::truthy(twilio.get("ready")), "canSend": util::truthy(twilio.get("canSend")), "authTokenSet": util::truthy(twilio.get("authTokenSet"))}
    }))
}

pub fn save_automation(payload: &Value, actor: Option<&Actor>) -> AppResult<Value> {
    let id = util::s(payload, "id");
    if id == "AUT-GUIA" || util::s(payload, "builtin") == "guia" {
        if payload.get("activa").is_some() { db::put_setting("automation_guide_enabled", if bool_field(payload, "activa", true) { "true" } else { "false" })?; }
        if let Some(canales) = payload.get("canales").and_then(|v| v.as_object()) {
            if canales.contains_key("email") { db::put_setting("automation_guide_email", if bool_field(&Value::Object(canales.clone()), "email", true) { "true" } else { "false" })?; }
            if canales.contains_key("whatsapp") || canales.contains_key("channel") {
                let key = if canales.contains_key("whatsapp") { "whatsapp" } else { "channel" };
                db::put_setting("automation_guide_channel", if bool_field(&Value::Object(canales.clone()), key, true) { "true" } else { "false" })?;
            }
            if canales.contains_key("sms") { db::put_setting("automation_guide_sms", if bool_field(&Value::Object(canales.clone()), "sms", true) { "true" } else { "false" })?; }
        }
        if let Some(v) = payload.get("plantilla_sms") { let t = util::text(util::js_string(v), 1000); if !t.is_empty() { db::put_setting("automation_guide_sms_template", &t)?; } }
        audit(actor, "editar", "automatizacion", &id, "Automatización La guía actualizada");
        return Ok(json!({"ok": true, "automation": builtin_guide()}));
    }
    if id == "AUT-PEDIDO" || util::s(payload, "builtin") == "pedido" {
        if payload.get("activa").is_some() { db::put_setting("automation_order_enabled", if bool_field(payload, "activa", true) { "true" } else { "false" })?; }
        if let Some(canales) = payload.get("canales").and_then(|v| v.as_object()) {
            if canales.contains_key("sms") { db::put_setting("automation_order_sms", if bool_field(&Value::Object(canales.clone()), "sms", true) { "true" } else { "false" })?; }
        }
        if payload.get("sms").is_some() { db::put_setting("automation_order_sms", if bool_field(payload, "sms", true) { "true" } else { "false" })?; }
        if let Some(v) = payload.get("plantilla_sms") { let t = util::text(util::js_string(v), 1000); if !t.is_empty() { db::put_setting("automation_order_sms_template", &t)?; } }
        audit(actor, "editar", "automatizacion", &id, "Automatización Pedido actualizada");
        return Ok(json!({"ok": true, "automation": builtin_order()}));
    }
    // Secuencias personalizadas (se guardan como configuración de la pantalla).
    let mut list = custom_automations();
    let existing_idx = if id.is_empty() { None } else { list.iter().position(|a| util::s(a, "id") == id) };
    let nombre = { let n = util::text(util::s(payload, "nombre"), 120); if n.is_empty() && existing_idx.is_none() { return Err(AppError::bad("Escribe el nombre de la secuencia")); } else { n } };
    let now = util::now_iso();
    if let Some(idx) = existing_idx {
        let mut item = list[idx].as_object().cloned().unwrap_or_default();
        if !nombre.is_empty() { item.insert("nombre".into(), json!(nombre)); }
        if payload.get("flujo").is_some() { item.insert("flujo".into(), json!(util::text(util::s(payload, "flujo"), 80))); }
        if payload.get("disparador").is_some() { item.insert("disparador".into(), json!(util::text(util::s(payload, "disparador"), 160))); }
        if payload.get("condicion").is_some() { item.insert("condicion".into(), json!(util::text(util::s(payload, "condicion"), 160))); }
        if payload.get("accion").is_some() { item.insert("accion".into(), json!(util::text(util::s(payload, "accion"), 200))); }
        if payload.get("activa").is_some() { item.insert("activa".into(), json!(bool_field(payload, "activa", true))); }
        item.insert("actualizado_at".into(), json!(now));
        list[idx] = Value::Object(item);
    } else {
        let nid = format!("AUT-{}", util::random_hex(3).to_uppercase());
        list.push(json!({"id": nid, "nombre": nombre, "flujo": util::text(util::s(payload, "flujo"), 80), "disparador": util::text(util::s(payload, "disparador"), 160), "condicion": util::text(util::s(payload, "condicion"), 160), "accion": util::text(util::s(payload, "accion"), 200), "activa": bool_field(payload, "activa", true), "cuentas": 0, "ejecuciones": 0, "metrica": "Sin ejecuciones", "creado_at": now}));
    }
    save_custom_automations(&list)?;
    audit(actor, "guardar", "automatizacion", &id, &nombre);
    Ok(json!({"ok": true, "automations": automations_data()?["automations"].clone()}))
}

pub fn toggle_automation(payload: &Value, actor: Option<&Actor>) -> AppResult<Value> {
    let id = util::s(payload, "id");
    if id == "AUT-GUIA" {
        let next = !bool_setting("automation_guide_enabled", true);
        db::put_setting("automation_guide_enabled", if next { "true" } else { "false" })?;
        audit(actor, "alternar", "automatizacion", &id, if next { "Activada" } else { "Pausada" });
        return Ok(json!({"ok": true, "activa": next, "automation": builtin_guide()}));
    }
    if id == "AUT-PEDIDO" {
        let next = !bool_setting("automation_order_enabled", true);
        db::put_setting("automation_order_enabled", if next { "true" } else { "false" })?;
        audit(actor, "alternar", "automatizacion", &id, if next { "Activada" } else { "Pausada" });
        return Ok(json!({"ok": true, "activa": next, "automation": builtin_order()}));
    }
    let mut list = custom_automations();
    let Some(idx) = list.iter().position(|a| util::s(a, "id") == id) else { return Err(AppError::bad("Automatización no encontrada")); };
    let next = !util::truthy(list[idx].get("activa"));
    if let Some(obj) = list[idx].as_object_mut() { obj.insert("activa".into(), json!(next)); }
    save_custom_automations(&list)?;
    Ok(json!({"ok": true, "activa": next}))
}

/* ------------------------------------------------------------------ */
/* Integraciones                                                       */
/* ------------------------------------------------------------------ */

pub fn integrations_data() -> AppResult<Value> {
    seed_email_templates();
    let now = chrono::Utc::now();
    let since = (now - chrono::Duration::days(7)).to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let meta_configured = !setting("meta_app_id").is_empty() && !setting("meta_verify_token").is_empty();
    let meta_events = db::scalar_i64("SELECT COUNT(*) FROM webhook_events WHERE received_at >= ?", params![since]);
    let meta_last = db::query_one("SELECT MAX(received_at) AS t FROM webhook_events", []).ok().flatten().map(|r| util::s(&r, "t")).unwrap_or_default();
    let usps_configured = !setting("usps_client_id").is_empty() && !setting("usps_client_secret").is_empty();
    let usps_enabled = bool_setting("usps_enabled", true);
    let usps_events = db::scalar_i64("SELECT COUNT(*) FROM tracking_queries WHERE ts >= ?", params![since]);
    let usps_last = db::query_one("SELECT MAX(ts) AS t FROM tracking_queries", []).ok().flatten().map(|r| util::s(&r, "t")).unwrap_or_default();
    let email_ready = !setting("email_from").is_empty() && !setting("email_pass").is_empty();
    let email_events = db::scalar_i64("SELECT COUNT(*) FROM email_events WHERE ts >= ?", params![since]);
    let email_last = db::query_one("SELECT MAX(ts) AS t FROM email_events", []).ok().flatten().map(|r| util::s(&r, "t")).unwrap_or_default();
    let tw = twilio_public_config();
    let tw_ready = util::truthy(tw.get("ready"));
    let tw_enabled = util::truthy(tw.get("enabled"));
    let sms_events = db::scalar_i64("SELECT COUNT(*) FROM sms_messages WHERE creado >= ?", params![since]);
    let sms_last = db::query_one("SELECT MAX(creado) AS t FROM sms_messages", []).ok().flatten().map(|r| util::s(&r, "t")).unwrap_or_default();
    let wa_ready = !setting("wa_phone_id").is_empty() && !setting("wa_token").is_empty();
    let messenger_ready = !setting("meta_page_id").is_empty() && !setting("meta_page_token").is_empty();
    let ig_ready = !setting("ig_account_id").is_empty() && !setting("ig_token").is_empty();
    let health = |configured: bool, active: bool| -> String { if configured && active { "100% OK".to_string() } else if configured { "Inactiva".to_string() } else { "Requiere credenciales".to_string() } };
    let mut integrations = Vec::new();
    integrations.push(json!({"id":"INT-5001","nombre":"Meta Business Platform","tipo":"meta","activo":true,"salud":health(meta_configured, true),"ultima_sync":meta_last,"eventos":meta_events,"detalle":"WhatsApp, Instagram y Lead Ads","configurado":meta_configured}));
    integrations.push(json!({"id":"INT-5002","nombre":"USPS Logistics & Tracking","tipo":"usps","activo":usps_enabled,"salud":health(usps_configured, usps_enabled),"ultima_sync":usps_last,"eventos":usps_events,"detalle":"REST API v3 + webhooks","configurado":usps_configured}));
    integrations.push(json!({"id":"INT-5003","nombre":"Gmail / SMTP","tipo":"gmail","activo":true,"salud":health(email_ready, true),"ultima_sync":email_last,"eventos":email_events,"detalle":"Correo saliente y guías adjuntas","configurado":email_ready}));
    integrations.push(json!({"id":"INT-TWILIO","nombre":"Twilio SMS","tipo":"twilio","activo":tw_enabled,"salud":health(tw_ready, tw_enabled),"ultima_sync":sms_last,"eventos":sms_events,"detalle":"SMS de pedidos y guías de envío","configurado":tw_ready}));
    integrations.push(json!({"id":"INT-5007","nombre":"Facebook Messenger","tipo":"messenger","activo":true,"salud":health(messenger_ready, true),"ultima_sync":"","eventos":0,"detalle":"Página conectada por webhook","configurado":messenger_ready}));
    integrations.push(json!({"id":"INT-5008","nombre":"Instagram DM","tipo":"instagram","activo":true,"salud":health(ig_ready, true),"ultima_sync":"","eventos":0,"detalle":"Cuenta profesional de Instagram","configurado":ig_ready}));
    integrations.push(json!({"id":"INT-5009","nombre":"WhatsApp Business","tipo":"whatsapp","activo":true,"salud":health(wa_ready, true),"ultima_sync":"","eventos":0,"detalle":"Cloud API · número del negocio","configurado":wa_ready}));
    let guide_runs = db::scalar_i64("SELECT COUNT(*) FROM automation_runs WHERE flujo = 'guia_generada'", []);
    let order_runs = db::scalar_i64("SELECT COUNT(*) FROM automation_runs WHERE flujo = 'pedido_generado'", []);
    let flows = vec![
        json!({"id":"IEV-GUIA","integracion":"Correo + WhatsApp + Twilio","evento":"Guía generada","accion":"Enviar guía en PDF por correo, aviso por el canal del cliente y SMS con el número de guía","ejecuciones":guide_runs,"salud":if guide_runs > 0 {"100% OK"} else {"Sin ejecuciones"}}),
        json!({"id":"IEV-PEDIDO","integracion":"Twilio SMS","evento":"Pedido generado","accion":"SMS de confirmación al cliente","ejecuciones":order_runs,"salud":if order_runs > 0 {"100% OK"} else {"Sin ejecuciones"}}),
        json!({"id":"IEV-7001","integracion":"USPS · Meta","evento":"USPS: Out for Delivery","accion":"Enviar plantilla WhatsApp Meta con guía en vivo","ejecuciones":0,"salud":"Sin ejecuciones"})
    ];
    let events = db::query_all("SELECT * FROM automation_events ORDER BY id DESC LIMIT 30", []).unwrap_or_default();
    Ok(json!({"ok": true, "integrations": integrations, "events": events, "flows": flows, "twilio": tw, "generatedAt": util::now_iso()}))
}

pub fn toggle_integration(payload: &Value, actor: Option<&Actor>) -> AppResult<Value> {
    let id = util::s(payload, "id");
    if id == "INT-TWILIO" {
        let next = !bool_setting("twilio_enabled", true);
        db::put_setting("twilio_enabled", if next { "true" } else { "false" })?;
        audit(actor, "alternar", "integracion", &id, if next { "Activada" } else { "Desactivada" });
        return Ok(json!({"ok": true, "activo": next, "integracion": "twilio"}));
    }
    let key = format!("integration_active_{}", id.replace(|c: char| !c.is_ascii_alphanumeric(), "_"));
    let current = bool_setting(&key, true);
    let next = !current;
    db::put_setting(&key, if next { "true" } else { "false" })?;
    audit(actor, "alternar", "integracion", &id, if next { "Activada" } else { "Desactivada" });
    Ok(json!({"ok": true, "activo": next}))
}

pub async fn dispatch(method: &str, payload: &Value, actor: Option<&Actor>) -> Option<AppResult<Value>> {
    match method {
        "twilioConfig" => Some(Ok(twilio_public_config())),
        "twilioSaveConfig" => Some(save_twilio_config(payload, actor)),
        "twilioTest" => Some(twilio_test(payload, actor).await),
        "automationsData" => Some(automations_data()),
        "saveAutomation" => Some(save_automation(payload, actor)),
        "toggleAutomation" => Some(toggle_automation(payload, actor)),
        "integrationsData" => Some(integrations_data()),
        "toggleIntegration" => Some(toggle_integration(payload, actor)),
        _ => None,
    }
}
