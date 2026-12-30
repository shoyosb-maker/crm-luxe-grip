//! Webhooks públicos de Meta, ingesta de mensajes (WhatsApp / Messenger /
//! Instagram), captación de Lead Ads y plantillas de WhatsApp.
//!
//! Migración desde `server/api.js` (webhooks ~3736-4470 y Meta ~9328-9366)
//! y `server/meta.js`.

use crate::config;
use crate::db;
use crate::error::{AppError, AppResult};
use crate::users::Actor;
use crate::util;
use hmac::{Hmac, Mac};
use parking_lot::Mutex;
use rusqlite::params;
use serde_json::{json, Map, Value};
use sha2::Sha256;
use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::Duration;

const MAX_WEBHOOK_BYTES: usize = 256 * 1024;
const WEBHOOK_PATH: &str = "/api/webhooks/meta";
const GRAPH: &str = "https://graph.facebook.com/v21.0";

type HmacSha256 = Hmac<Sha256>;

/* ------------------------------------------------------------------ */
/* Helpers generales                                                   */
/* ------------------------------------------------------------------ */

fn cut(value: &str, max: usize) -> String {
    if max == 0 {
        return value.to_string();
    }
    value.chars().take(max).collect()
}

fn or_empty(v: Option<&Value>) -> String {
    match v {
        Some(val) if util::truthy(Some(val)) => util::js_string(val),
        _ => String::new(),
    }
}

fn truthy_opt(v: Option<&Value>) -> bool {
    util::truthy(v)
}

fn set_key(obj: &mut Value, key: &str, val: Value) {
    if let Some(map) = obj.as_object_mut() {
        map.insert(key.to_string(), val);
    }
}

fn get_string(obj: &Value, key: &str) -> String {
    obj.get(key).map(util::js_string).unwrap_or_default()
}

fn get_num(obj: &Value, key: &str) -> f64 {
    util::num(obj.get(key))
}

fn base36(mut n: u64) -> String {
    if n == 0 {
        return "0".to_string();
    }
    const DIGITS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let mut out = Vec::new();
    while n > 0 {
        out.push(DIGITS[(n % 36) as usize]);
        n /= 36;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

fn now_base36() -> String {
    base36(util::now_ms().max(0) as u64)
}

fn random_two_digits() -> u32 {
    use rand::Rng;
    rand::thread_rng().gen_range(10..100)
}

fn iso_from_millis(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        .unwrap_or_else(util::now_iso)
}

fn strip_accents(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' => 'a',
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

fn norm_key(value: &str) -> String {
    let lower = strip_accents(&value.to_lowercase());
    let mut out = String::new();
    let mut prev_space = false;
    for c in lower.chars() {
        if c.is_whitespace() {
            if !out.is_empty() && !prev_space {
                out.push(' ');
            }
            prev_space = true;
        } else {
            out.push(c);
            prev_space = false;
        }
    }
    out.trim().to_string()
}

fn ts_to_millis(v: Option<&Value>, multiplier: i64) -> Option<i64> {
    let raw = v?;
    let n = util::num(Some(raw));
    if !n.is_finite() {
        return None;
    }
    Some((n * multiplier as f64) as i64)
}

/* ------------------------------------------------------------------ */
/* Estado de app_state (chatsData / chatThreads)                        */
/* ------------------------------------------------------------------ */

fn read_state_section(key: &str) -> Value {
    db::query_one("SELECT value FROM app_state WHERE key = ?", params![key])
        .ok()
        .flatten()
        .and_then(|row| serde_json::from_str::<Value>(&get_string(&row, "value")).ok())
        .unwrap_or(Value::Null)
}

fn section_of(key: &str) -> Value {
    let value = read_state_section(key);
    if value.is_object() {
        value
    } else {
        json!({})
    }
}

fn write_state_section(key: &str, value: &Value) -> AppResult<()> {
    db::execute(
        "INSERT INTO app_state (key, value, updated_at) VALUES (?, ?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        params![key, value.to_string(), util::now_iso()],
    )?;
    Ok(())
}

struct ChatsState {
    data: Value,
    threads: Vec<Value>,
    chat_threads: Map<String, Value>,
}

fn chats_state() -> ChatsState {
    let data = section_of("chatsData");
    let threads = data
        .get("threads")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let ct = section_of("chatThreads");
    let chat_threads = ct.as_object().cloned().unwrap_or_default();
    ChatsState {
        data,
        threads,
        chat_threads,
    }
}

fn chats_persist(data: &Value, threads: &[Value], chat_threads: &Map<String, Value>) -> AppResult<()> {
    let mut next = data.clone();
    if next.is_object() {
        set_key(&mut next, "threads", Value::Array(threads.to_vec()));
    } else {
        next = json!({ "threads": threads });
    }
    write_state_section("chatsData", &next)?;
    if !chat_threads.is_empty() {
        write_state_section("chatThreads", &Value::Object(chat_threads.clone()))?;
    }
    Ok(())
}

fn wa_recompute_counts(threads: &[Value]) -> Value {
    let no_leidos: i64 = threads
        .iter()
        .map(|t| get_num(t, "no_leidos") as i64)
        .sum();
    let count_state = |estado: &str| threads.iter().filter(|t| get_string(t, "estado") == estado).count();
    json!({
        "todos": threads.len(),
        "noLeidos": no_leidos,
        "abiertos": count_state("abierto"),
        "pendientes": count_state("pendiente"),
        "cerrados": count_state("cerrado"),
        "archivados": count_state("archivado"),
        "total": threads.len(),
        "sin_leer": no_leidos
    })
}

fn conversation_row_index(threads: &[Value], id: &str) -> Option<usize> {
    let key = id.trim().to_uppercase();
    threads
        .iter()
        .position(|t| get_string(t, "id").to_uppercase() == key)
}

fn slot_for_thread(thread: &Value) -> Value {
    json!({
        "thread": thread.clone(),
        "messages": [],
        "horasDesdeEntrante": 0,
        "ventanaAbierta": true,
        "cuentas": []
    })
}

fn bump_thread(thread: &mut Value, texto: &str, cuando: &str, truncate_last: bool) {
    if let Some(map) = thread.as_object_mut() {
        let ultimo = if truncate_last { cut(texto, 120) } else { texto.to_string() };
        map.insert("ultimo".to_string(), json!(ultimo));
        map.insert("ultima_fecha".to_string(), json!(cuando));
        map.insert("estado".to_string(), json!("abierto"));
        let prev = map.get("no_leidos").map(|v| util::num(Some(v))).unwrap_or(0.0) as i64;
        map.insert("no_leidos".to_string(), json!(prev + 1));
    }
}

fn ensure_slot(chats: &mut ChatsState, thread_id: &str, thread_snapshot: &Value, full: bool) {
    if !chats.chat_threads.contains_key(thread_id) {
        let slot = if full {
            slot_for_thread(thread_snapshot)
        } else {
            json!({ "thread": thread_snapshot.clone(), "messages": [] })
        };
        chats.chat_threads.insert(thread_id.to_string(), slot);
    }
}

/* ------------------------------------------------------------------ */
/* WhatsApp: utilidades de mensajes                                    */
/* ------------------------------------------------------------------ */

fn wa_digits(value: &str) -> String {
    value.chars().filter(|c| c.is_ascii_digit()).collect()
}

fn wa_next_thread_id(threads: &[Value]) -> String {
    let mut max: i64 = 4000;
    for t in threads {
        let digits = wa_digits(&get_string(t, "id"));
        if let Ok(n) = digits.parse::<f64>() {
            if n.is_finite() && n > max as f64 {
                max = n as i64;
            }
        }
    }
    format!("CNV-{}", max + 1)
}

fn wa_message_text(msg: &Value) -> String {
    let m = msg;
    if let Some(body) = m.get("text").and_then(|t| t.get("body")) {
        if truthy_opt(Some(body)) {
            return util::js_string(body);
        }
    }
    if let Some(text) = m.get("button").and_then(|b| b.get("text")) {
        if truthy_opt(Some(text)) {
            return util::js_string(text);
        }
    }
    if let Some(i) = m.get("interactive") {
        if truthy_opt(Some(i)) {
            if let Some(t) = i.get("button_reply").and_then(|b| b.get("title")) {
                if truthy_opt(Some(t)) {
                    return util::js_string(t);
                }
            }
            if let Some(t) = i.get("list_reply").and_then(|b| b.get("title")) {
                if truthy_opt(Some(t)) {
                    return util::js_string(t);
                }
            }
        }
    }
    if let Some(doc) = m.get("document") {
        if truthy_opt(Some(doc)) {
            let name = doc
                .get("filename")
                .filter(|v| truthy_opt(Some(v)))
                .map(util::js_string)
                .unwrap_or_else(|| "archivo".to_string());
            let mut out = format!("[documento: {name}]");
            if let Some(cap) = doc.get("caption").filter(|v| truthy_opt(Some(v))) {
                out.push_str(&format!(" · {}", util::js_string(cap)));
            }
            return out;
        }
    }
    if let Some(img) = m.get("image") {
        if truthy_opt(Some(img)) {
            let mut out = "[imagen]".to_string();
            if let Some(cap) = img.get("caption").filter(|v| truthy_opt(Some(v))) {
                out.push_str(&format!(" · {}", util::js_string(cap)));
            }
            return out;
        }
    }
    if m.get("audio").map(|v| truthy_opt(Some(v))).unwrap_or(false)
        || m.get("voice").map(|v| truthy_opt(Some(v))).unwrap_or(false)
    {
        return "[audio de voz]".to_string();
    }
    if let Some(vid) = m.get("video") {
        if truthy_opt(Some(vid)) {
            let mut out = "[video]".to_string();
            if let Some(cap) = vid.get("caption").filter(|v| truthy_opt(Some(v))) {
                out.push_str(&format!(" · {}", util::js_string(cap)));
            }
            return out;
        }
    }
    if m.get("sticker").map(|v| truthy_opt(Some(v))).unwrap_or(false) {
        return "[sticker]".to_string();
    }
    if m.get("location").map(|v| truthy_opt(Some(v))).unwrap_or(false) {
        return "[ubicación]".to_string();
    }
    let tipo = m
        .get("type")
        .filter(|v| truthy_opt(Some(v)))
        .map(util::js_string)
        .unwrap_or_else(|| "mensaje".to_string());
    format!("[{tipo}]")
}

fn wa_direct_message_text(ev: &Value) -> String {
    let m = ev.get("message").unwrap_or(&Value::Null);
    if let Some(text) = m.get("text") {
        if truthy_opt(Some(text)) {
            return cut(&util::js_string(text), 4000);
        }
    }
    if let Some(payload) = m.get("quick_reply").and_then(|q| q.get("payload")) {
        if truthy_opt(Some(payload)) {
            return cut(&util::js_string(payload), 400);
        }
    }
    if let Some(att) = m.get("attachments").and_then(|v| v.as_array()) {
        if !att.is_empty() {
            let tipo = att[0]
                .get("type")
                .filter(|v| truthy_opt(Some(v)))
                .map(util::js_string)
                .unwrap_or_else(|| "archivo".to_string());
            return format!("[adjunto: {tipo}]");
        }
    }
    if let Some(pb) = ev.get("postback") {
        if truthy_opt(Some(pb)) {
            let title = pb.get("title").filter(|v| truthy_opt(Some(v)));
            let payload = pb.get("payload").filter(|v| truthy_opt(Some(v)));
            let chosen = title.or(payload).map(util::js_string).unwrap_or_else(|| "postback".to_string());
            return cut(&chosen, 400);
        }
    }
    String::new()
}

fn ingest_direct_messages(data: &Value, canal: &str) -> AppResult<Vec<Value>> {
    let esperado = if canal == "messenger" { "page" } else { "instagram" };
    if get_string(data, "object") != esperado {
        return Ok(Vec::new());
    }

    let mut chats = chats_state();
    let mut nuevos: Vec<Value> = Vec::new();
    let mut cambio = false;

    let entradas = data
        .get("entry")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    for entrada in entradas {
        let eventos = entrada
            .get("messaging")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        for ev in eventos {
            if !ev.is_object() {
                continue;
            }
            let message = match ev.get("message") {
                Some(m) if m.is_object() => m,
                _ => continue,
            };
            if truthy_opt(message.get("is_echo")) {
                continue;
            }
            if truthy_opt(ev.get("read")) || truthy_opt(ev.get("delivery")) || truthy_opt(ev.get("reaction")) {
                continue;
            }
            let externo_id = or_empty(ev.get("sender").and_then(|s| s.get("id")));
            if externo_id.is_empty() {
                continue;
            }
            let texto = wa_direct_message_text(&ev);
            if texto.is_empty() {
                continue;
            }

            let ti = match chats
                .threads
                .iter()
                .position(|t| norm_key(&get_string(t, "canal")) == canal && get_string(t, "externo_id") == externo_id)
            {
                Some(i) => i,
                None => {
                    let participante = format!(
                        "{} · {}",
                        if canal == "messenger" { "Messenger" } else { "Instagram" },
                        externo_id.chars().rev().take(6).collect::<String>().chars().rev().collect::<String>()
                    );
                    let thread = json!({
                        "id": wa_next_thread_id(&chats.threads),
                        "canal": canal,
                        "participante": participante,
                        "handle": externo_id,
                        "telefono": "",
                        "externo_id": externo_id,
                        "accountId": "",
                        "cuenta": "",
                        "contacto": participante,
                        "estado": "abierto",
                        "asignado": "",
                        "no_leidos": 0,
                        "ultimo": "",
                        "ultima_fecha": ""
                    });
                    let id = get_string(&thread, "id");
                    chats.threads.push(thread.clone());
                    chats.chat_threads.insert(id, slot_for_thread(&thread));
                    // refrescarPerfilDirecto() era una tarea async contra Graph API; omitida.
                    cambio = true;
                    chats.threads.len() - 1
                }
            };

            let thread_id = get_string(&chats.threads[ti], "id");
            let thread_snapshot = chats.threads[ti].clone();
            ensure_slot(&mut chats, &thread_id, &thread_snapshot, false);

            let mid = or_empty(message.get("mid"));
            let cuando = ts_to_millis(ev.get("timestamp"), 1)
                .map(iso_from_millis)
                .unwrap_or_else(util::now_iso);
            if let Some(slot) = chats.chat_threads.get_mut(&thread_id) {
                if !matches!(slot.get("messages"), Some(Value::Array(_))) {
                    set_key(slot, "messages", json!([]));
                }
                let duplicate = if mid.is_empty() {
                    false
                } else {
                    slot.get("messages")
                        .and_then(|v| v.as_array())
                        .map(|arr| {
                            arr.iter().any(|m| {
                                m.is_object() && get_string(m, "externo_msg_id") == mid
                            })
                        })
                        .unwrap_or(false)
                };
                if duplicate {
                    continue;
                }
                let len = slot
                    .get("messages")
                    .and_then(|v| v.as_array())
                    .map(|a| a.len())
                    .unwrap_or(0);
                let autor = get_string(&chats.threads[ti], "participante");
                let msg_id = format!("MSG-{}-{}", now_base36(), len + 1);
                let registro = json!({
                    "id": msg_id,
                    "conversationId": thread_id,
                    "canal": canal,
                    "direccion": "entrante",
                    "autor": autor,
                    "texto": texto,
                    "adjunto": "",
                    "externo_msg_id": mid,
                    "estado": "recibido",
                    "fecha": cuando,
                    "meta": ""
                });
                if let Some(arr) = slot.get_mut("messages").and_then(|v| v.as_array_mut()) {
                    arr.push(registro);
                }
                if !slot.get("thread").map(|v| v.is_object()).unwrap_or(false) {
                    set_key(slot, "thread", json!({}));
                }
                if let Some(st) = slot.get_mut("thread") {
                    bump_thread(st, &texto, &cuando, false);
                }
                set_key(slot, "horasDesdeEntrante", json!(0));
                set_key(slot, "ventanaAbierta", json!(true));
            }
            bump_thread(&mut chats.threads[ti], &texto, &cuando, false);
            let autor_main = get_string(&chats.threads[ti], "participante");
            nuevos.push(json!({
                "threadId": thread_id,
                "externoId": externo_id,
                "autor": autor_main,
                "texto": texto,
                "fecha": cuando
            }));
            cambio = true;
        }
    }

    if cambio {
        chats_persist(&chats.data, &chats.threads, &chats.chat_threads)?;
    }
    Ok(nuevos)
}

fn ingest_whatsapp_messages(data: &Value) -> AppResult<Vec<Value>> {
    if get_string(data, "object") != "whatsapp_business_account" {
        return Ok(Vec::new());
    }
    let mut chats = chats_state();
    let mut nuevos: Vec<Value> = Vec::new();
    let mut pendientes_audio: Vec<Value> = Vec::new();
    let mut cambio = false;

    let entradas = data
        .get("entry")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    for entrada in entradas {
        let cambios = entrada
            .get("changes")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        for ch in cambios {
            let valor = match ch.get("value") {
                Some(v) if v.is_object() => v.clone(),
                _ => continue,
            };
            let mensajes = match valor.get("messages").and_then(|v| v.as_array()) {
                Some(a) if !a.is_empty() => a.clone(),
                _ => continue,
            };
            let contactos = valor
                .get("contacts")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            for msg in mensajes {
                let from = or_empty(msg.get("from"));
                let tel_opt = if !from.is_empty() {
                    from
                } else {
                    contactos
                        .first()
                        .map(|c| or_empty(c.get("wa_id")))
                        .unwrap_or_default()
                };
                let tel = wa_digits(&tel_opt);
                if tel.is_empty() {
                    continue;
                }
                let perfil_contacto = contactos
                    .iter()
                    .find(|c| wa_digits(&get_string(c, "wa_id")) == tel)
                    .or_else(|| contactos.first());
                let perfil = perfil_contacto
                    .and_then(|c| c.get("profile"))
                    .cloned()
                    .unwrap_or(json!({}));
                let nombre = {
                    let n = get_string(&perfil, "name").trim().to_string();
                    if n.is_empty() {
                        format!("+{tel}")
                    } else {
                        n
                    }
                };

                let ti = match chats
                    .threads
                    .iter()
                    .position(|t| wa_digits(&get_string(t, "telefono")) == tel)
                {
                    Some(i) => i,
                    None => {
                        let cuenta = db::query_one(
                            "SELECT * FROM accounts WHERE REPLACE(REPLACE(REPLACE(telefono, ' ', ''), '-', ''), '+', '') = ?",
                            params![tel],
                        )
                        .ok()
                        .flatten();
                        let (account_id, cuenta_nombre) = match cuenta {
                            Some(row) => (get_string(&row, "id"), get_string(&row, "nombre")),
                            None => (String::new(), String::new()),
                        };
                        let thread = json!({
                            "id": wa_next_thread_id(&chats.threads),
                            "canal": "whatsapp",
                            "participante": nombre,
                            "handle": format!("+{tel}"),
                            "telefono": tel,
                            "accountId": account_id,
                            "cuenta": cuenta_nombre,
                            "contacto": nombre,
                            "estado": "abierto",
                            "asignado": "",
                            "no_leidos": 0,
                            "ultimo": "",
                            "ultima_fecha": ""
                        });
                        let id = get_string(&thread, "id");
                        chats.threads.push(thread.clone());
                        chats.chat_threads.insert(id, slot_for_thread(&thread));
                        cambio = true;
                        chats.threads.len() - 1
                    }
                };

                let thread_id = get_string(&chats.threads[ti], "id");
                let thread_snapshot = chats.threads[ti].clone();
                ensure_slot(&mut chats, &thread_id, &thread_snapshot, false);

                if let Some(slot) = chats.chat_threads.get_mut(&thread_id) {
                    if !matches!(slot.get("messages"), Some(Value::Array(_))) {
                        set_key(slot, "messages", json!([]));
                    }
                    let msg_id_val = msg.get("id");
                    let duplicate = match msg_id_val {
                        Some(mid_val) => {
                            let want = util::js_string(mid_val);
                            slot.get("messages")
                                .and_then(|v| v.as_array())
                                .map(|arr| {
                                    arr.iter().any(|m| {
                                        m.is_object()
                                            && get_string(m, "externo_msg_id") == want
                                    })
                                })
                                .unwrap_or(false)
                        }
                        None => false,
                    };
                    if duplicate {
                        continue;
                    }
                    let len = slot
                        .get("messages")
                        .and_then(|v| v.as_array())
                        .map(|a| a.len())
                        .unwrap_or(0);
                    let texto = wa_message_text(&msg);
                    let cuando = ts_to_millis(msg.get("timestamp"), 1000)
                        .map(iso_from_millis)
                        .unwrap_or_else(util::now_iso);
                    let msg_id = format!("MSG-{}-{}", now_base36(), len + 1);
                    let audio_meta = msg
                        .get("audio")
                        .filter(|v| truthy_opt(Some(v)))
                        .or_else(|| msg.get("voice").filter(|v| truthy_opt(Some(v))));
                    let mut meta_msg = String::new();
                    if let Some(audio) = audio_meta {
                        if truthy_opt(audio.get("id")) {
                            meta_msg = "Audio de voz · transcribiendo…".to_string();
                            pendientes_audio.push(json!({
                                "threadId": thread_id,
                                "msgId": msg_id.clone(),
                                "mediaId": get_string(audio, "id"),
                                "mime": get_string(audio, "mime_type")
                            }));
                        }
                    }
                    let registro = json!({
                        "id": msg_id.clone(),
                        "conversationId": thread_id,
                        "canal": "whatsapp",
                        "direccion": "entrante",
                        "autor": nombre,
                        "texto": texto,
                        "adjunto": "",
                        "externo_msg_id": get_string(&msg, "id"),
                        "estado": "recibido",
                        "fecha": cuando,
                        "meta": meta_msg
                    });
                    if let Some(arr) = slot.get_mut("messages").and_then(|v| v.as_array_mut()) {
                        arr.push(registro);
                    }
                    if !slot.get("thread").map(|v| v.is_object()).unwrap_or(false) {
                        set_key(slot, "thread", json!({}));
                    }
                    if let Some(st) = slot.get_mut("thread") {
                        bump_thread(st, &texto, &cuando, false);
                    }
                    bump_thread(&mut chats.threads[ti], &texto, &cuando, false);
                    nuevos.push(json!({
                        "threadId": thread_id,
                        "telefono": tel,
                        "autor": nombre,
                        "texto": texto,
                        "fecha": cuando
                    }));
                    cambio = true;
                }
            }
        }
    }

    if cambio {
        set_key(&mut chats.data, "counts", wa_recompute_counts(&chats.threads));
        if let Some(canales) = chats.data.get("canales").and_then(|v| v.as_array()).cloned() {
            let mut updated = Vec::new();
            for c in canales {
                let key = get_string(&c, "key");
                let mut item = c.clone();
                let hilos = chats.threads.iter().filter(|t| get_string(t, "canal") == key).count();
                set_key(&mut item, "hilos", json!(hilos));
                updated.push(item);
            }
            set_key(&mut chats.data, "canales", Value::Array(updated));
        }
        chats_persist(&chats.data, &chats.threads, &chats.chat_threads)?;
    }
    schedule_audio_transcriptions(&pendientes_audio);
    Ok(nuevos)
}

/* ------------------------------------------------------------------ */
/* Webhooks: firma, historial y modo                                   */
/* ------------------------------------------------------------------ */

fn webhook_mode() -> &'static str {
    let s = config::public_settings();
    if s.get("dry_run").and_then(|v| v.as_bool()).unwrap_or(true) {
        "simulacion"
    } else {
        "real"
    }
}

fn put_setting(key: &str, value: &str) {
    if let Err(err) = db::put_setting(key, value) {
        eprintln!("No se pudo guardar el ajuste {key}: {}", err.message);
    }
}

fn hmac_of(body: &str, secret: &str) -> String {
    match HmacSha256::new_from_slice(secret.as_bytes()) {
        Ok(mut mac) => {
            mac.update(body.as_bytes());
            format!("sha256={}", hex::encode(mac.finalize().into_bytes()))
        }
        Err(_) => String::new(),
    }
}

fn timing_safe_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// `None` = no hay App Secret configurado; `Some(true/false)` = resultado.
fn signature_valid(raw_body: &str, header: &str) -> Option<bool> {
    let secret = config::raw_str(&config::raw_settings(), "meta_app_secret");
    if secret.is_empty() {
        return None;
    }
    let given = header.trim();
    if given.is_empty() {
        return Some(false);
    }
    let expected = hmac_of(raw_body, &secret);
    if given.len() != expected.len() {
        return Some(false);
    }
    Some(timing_safe_eq(given.as_bytes(), expected.as_bytes()))
}

struct WebhookEvent<'a> {
    object_type: &'a str,
    kind: &'a str,
    summary: &'a str,
    payload: &'a str,
    signature_ok: bool,
    ip: &'a str,
}

fn record_webhook_event(evt: WebhookEvent<'_>) {
    let simulado = if webhook_mode() == "simulacion" { 1 } else { 0 };
    if let Err(err) = db::execute(
        "INSERT INTO webhook_events (source, object_type, kind, summary, payload, signature_ok, simulado, remote_ip, received_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        params![
            "meta",
            evt.object_type,
            evt.kind,
            cut(evt.summary, 300),
            cut(evt.payload, 8000),
            if evt.signature_ok { 1 } else { 0 },
            simulado,
            evt.ip,
            util::now_iso()
        ],
    ) {
        eprintln!("No se pudo guardar el evento del webhook: {}", err.message);
    }
    if let Err(err) = db::execute(
        "DELETE FROM webhook_events WHERE id NOT IN (SELECT id FROM webhook_events ORDER BY id DESC LIMIT 500)",
        [],
    ) {
        eprintln!("No se pudo limpiar el historial de webhooks: {}", err.message);
    }
}

fn summarize_meta_event(data: &Value) -> (String, String, String) {
    let object_type = or_empty(data.get("object"));
    let mut parts: Vec<String> = Vec::new();
    let mut messages: i64 = 0;
    let entries = data
        .get("entry")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    for entry in entries {
        let messaging = entry
            .get("messaging")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        for m in messaging {
            messages += 1;
            let message = m.get("message").filter(|v| v.is_object());
            let text = message
                .and_then(|msg| msg.get("text"))
                .filter(|v| truthy_opt(Some(v)))
                .map(util::js_string)
                .or_else(|| {
                    message
                        .and_then(|msg| msg.get("attachments"))
                        .and_then(|v| v.as_array())
                        .filter(|a| !a.is_empty())
                        .map(|_| "[adjunto]".to_string())
                })
                .unwrap_or_default();
            if !text.is_empty() {
                parts.push(cut(&text, 70));
            } else if let Some(pb) = m.get("postback").filter(|v| truthy_opt(Some(v))) {
                let title = pb.get("title").filter(|v| truthy_opt(Some(v)));
                let payload = pb.get("payload").filter(|v| truthy_opt(Some(v)));
                let chosen = title.or(payload).map(util::js_string).unwrap_or_default();
                parts.push(cut(&format!("postback: {chosen}"), 50));
            } else if truthy_opt(m.get("read")) {
                parts.push("leído".to_string());
            } else if truthy_opt(m.get("delivery")) {
                parts.push("entregado".to_string());
            }
        }
        let changes = entry
            .get("changes")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        for ch in changes {
            let field = ch
                .get("field")
                .filter(|v| truthy_opt(Some(v)))
                .map(util::js_string)
                .unwrap_or_else(|| "cambio".to_string());
            parts.push(format!("campo: {field}"));
        }
    }
    let summary = if messages > 0 {
        let suffix = if parts.is_empty() {
            String::new()
        } else {
            format!(": {}", parts.iter().take(2).cloned().collect::<Vec<_>>().join(" · "))
        };
        let plural = if messages == 1 { " mensaje" } else { " mensajes" };
        format!("{messages}{plural}{suffix}")
    } else if !parts.is_empty() {
        parts.iter().take(2).cloned().collect::<Vec<_>>().join(" · ")
    } else {
        let suffix = if object_type.is_empty() { "de Meta".to_string() } else { object_type.clone() };
        format!("Evento {suffix}")
    };
    let kind = if object_type.is_empty() {
        "evento".to_string()
    } else {
        object_type.clone()
    };
    (object_type, kind, summary)
}

/* ------------------------------------------------------------------ */
/* Órdenes por WhatsApp y mensajes salientes                           */
/* ------------------------------------------------------------------ */

fn wa_command_phones() -> Vec<String> {
    let raw = config::raw_str(&config::raw_settings(), "wa_command_phones");
    raw.split(|c| c == ',' || c == ';' || c == '\n')
        .map(wa_digits)
        .filter(|digits| digits.len() >= 8)
        .collect()
}

static WA_COMMAND_BUDGET: LazyLock<Mutex<HashMap<String, Vec<i64>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn wa_command_allowed(tel: &str) -> bool {
    let ahora = util::now_ms();
    let mut map = WA_COMMAND_BUDGET.lock();
    let usos = map.entry(tel.to_string()).or_default();
    usos.retain(|t| ahora - *t < 3_600_000);
    if usos.len() >= 30 {
        return false;
    }
    usos.push(ahora);
    true
}

fn wa_append_outgoing(
    thread_id: &str,
    texto: &str,
    estado: &str,
    meta: &str,
    externo: &str,
) -> AppResult<()> {
    let mut chats = chats_state();
    if !chats.chat_threads.contains_key(thread_id) {
        return Ok(());
    }
    let fecha = util::now_iso();
    let msg = json!({
        "id": format!("MSG-{}", now_base36()),
        "conversationId": thread_id,
        "canal": "whatsapp",
        "direccion": "saliente",
        "autor": "Agente IA",
        "texto": texto,
        "adjunto": "",
        "externo_msg_id": externo,
        "estado": estado,
        "fecha": fecha,
        "meta": meta
    });
    if let Some(slot) = chats.chat_threads.get_mut(thread_id) {
        if !matches!(slot.get("messages"), Some(Value::Array(_))) {
            set_key(slot, "messages", json!([]));
        }
        if let Some(arr) = slot.get_mut("messages").and_then(|v| v.as_array_mut()) {
            arr.push(msg);
        }
        if !slot.get("thread").map(|v| v.is_object()).unwrap_or(false) {
            set_key(slot, "thread", json!({}));
        }
        if let Some(st) = slot.get_mut("thread") {
            set_key(st, "ultimo", json!(cut(texto, 120)));
            set_key(st, "ultima_fecha", json!(fecha));
            set_key(st, "no_leidos", json!(0));
        }
    }
    if let Some(idx) = conversation_row_index(&chats.threads, thread_id) {
        let thread = &mut chats.threads[idx];
        set_key(thread, "ultimo", json!(cut(texto, 120)));
        set_key(thread, "ultima_fecha", json!(fecha));
        set_key(thread, "no_leidos", json!(0));
    }
    set_key(&mut chats.data, "counts", wa_recompute_counts(&chats.threads));
    chats_persist(&chats.data, &chats.threads, &chats.chat_threads)?;
    Ok(())
}

async fn enviar_whatsapp_text(telefono: &str, mensaje: &str) -> Value {
    let s = config::public_settings();
    let phone_id: String = util::s(&s, "wa_phone_id")
        .chars()
        .filter(|c| c.is_ascii_digit())
        .collect();
    let token = util::s(&s, "wa_token");
    if phone_id.is_empty() || token.is_empty() {
        return json!({
            "ok": false,
            "error": "WhatsApp no está configurado. Carga el Phone Number ID y el Access Token en Ajustes → Mensajería Meta."
        });
    }
    let to = wa_digits(telefono);
    if to.len() < 8 {
        return json!({ "ok": false, "error": "Teléfono inválido: usa el número con código de país." });
    }
    if mensaje.trim().is_empty() {
        return json!({ "ok": false, "error": "Falta el mensaje o el audio." });
    }
    let body = json!({
        "messaging_product": "whatsapp",
        "to": to,
        "type": "text",
        "text": { "body": cut(mensaje, 4000) }
    });
    let client = match reqwest::Client::builder().timeout(Duration::from_secs(30)).build() {
        Ok(c) => c,
        Err(err) => return json!({ "ok": false, "error": format!("No se pudo conectar con WhatsApp: {err}") }),
    };
    let res = client
        .post(format!("{GRAPH}/{phone_id}/messages"))
        .header("Authorization", format!("Bearer {token}"))
        .json(&body)
        .send()
        .await;
    let resp = match res {
        Ok(r) => r,
        Err(err) => return json!({ "ok": false, "error": format!("No se pudo conectar con WhatsApp: {err}") }),
    };
    let status = resp.status();
    let raw = resp.text().await.unwrap_or_default();
    let data: Value = if raw.trim().is_empty() {
        Value::Null
    } else {
        serde_json::from_str(&raw).unwrap_or(Value::Null)
    };
    if !status.is_success() {
        let code_val = data.get("error").and_then(|e| e.get("code"));
        let code_str = code_val.map(util::js_string).unwrap_or_default();
        let detalle = data
            .get("error")
            .and_then(|e| e.get("message"))
            .filter(|v| truthy_opt(Some(v)))
            .map(util::js_string)
            .unwrap_or_else(|| cut(&raw, 200));
        let extra = if code_str == "131047" {
            " Fuera de la ventana de 24 h: Meta solo deja responder con una plantilla aprobada."
        } else {
            ""
        };
        let mut out = json!({
            "ok": false,
            "status": status.as_u16(),
            "error": format!("WhatsApp rechazó el envío: {detalle}{extra}")
        });
        if let Some(code) = code_val {
            let code_out = match code {
                Value::Number(n) => Value::Number(n.clone()),
                _ => Value::String(code_str),
            };
            set_key(&mut out, "code", code_out);
        }
        return out;
    }
    let mensaje_id = data
        .pointer("/messages/0/id")
        .map(util::js_string)
        .unwrap_or_default();
    json!({ "ok": true, "tipo": "texto", "telefono": to, "mensaje_id": mensaje_id })
}

/// Stub documentado: `aiAgent` pertenece al módulo de IA aún no portado.
async fn ai_agent_stub(_texto: &str, _entorno: &str) -> Result<String, String> {
    Err("el agente de IA no está disponible en el servidor Rust (módulo de IA no portado)".to_string())
}

async fn run_whatsapp_command(item: &Value) {
    let telefono = get_string(item, "telefono");
    let autorizados = wa_command_phones();
    if !autorizados.contains(&telefono) {
        return;
    }
    let thread_id = get_string(item, "threadId");
    if !wa_command_allowed(&telefono) {
        let _ = wa_append_outgoing(
            &thread_id,
            "Demasiadas órdenes seguidas. Espera unos minutos.",
            "error",
            "Límite de 30 órdenes por hora",
            "",
        );
        return;
    }
    let texto = get_string(item, "texto");
    let entorno = if config::real_mode() { "real" } else { "simulacion" };
    let respuesta = match ai_agent_stub(&texto, entorno).await {
        Ok(reply) => cut(&reply, 3900),
        Err(msg) => format!("No pude procesar la orden: {msg}"),
    };
    if !config::real_mode() {
        let _ = wa_append_outgoing(
            &thread_id,
            &respuesta,
            "simulado",
            "Modo simulación: la respuesta no salió de Meta.",
            "",
        );
        return;
    }
    let mut estado = "error";
    let mut meta = String::new();
    let mut externo = String::new();
    let envio = enviar_whatsapp_text(&telefono, &respuesta).await;
    if envio.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
        estado = "enviado";
        externo = util::s(&envio, "mensaje_id");
    } else {
        meta = envio
            .get("error")
            .map(util::js_string)
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "No se pudo enviar la respuesta".to_string());
    }
    let _ = wa_append_outgoing(&thread_id, &respuesta, estado, &meta, &externo);
}

fn schedule_whatsapp_commands(items: &[Value]) {
    if items.is_empty() {
        return;
    }
    let autorizados = wa_command_phones();
    if autorizados.is_empty() {
        return;
    }
    let pendientes: Vec<Value> = items
        .iter()
        .filter(|item| autorizados.contains(&get_string(item, "telefono")))
        .cloned()
        .collect();
    if pendientes.is_empty() {
        return;
    }
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(async move {
            for item in pendientes {
                run_whatsapp_command(&item).await;
            }
        });
    }
}

/// Stub documentado: la descarga y transcripción de audios dependen de los
/// módulos de IA/voz aún no portados a Rust. Los mensajes quedan guardados
/// con `meta = "Audio de voz · transcribiendo…"` igual que en Node.
fn schedule_audio_transcriptions(items: &[Value]) {
    let _ = items;
}

/// GET de verificación que Meta usa al guardar la Callback URL.
pub fn webhook_verify(query: &HashMap<String, String>) -> (u16, String) {
    let token = config::raw_str(&config::raw_settings(), "meta_verify_token");
    let get_q = |a: &str, b: &str| query.get(a).or_else(|| query.get(b)).cloned().unwrap_or_default();
    let mode = get_q("hub.mode", "hub_mode");
    let given = get_q("hub.verify_token", "hub_verify_token");
    let challenge = get_q("hub.challenge", "hub_challenge");

    if token.is_empty() {
        record_webhook_event(WebhookEvent {
            object_type: "",
            kind: "verify",
            summary: "Verificación rechazada: falta el Verify Token en Ajustes",
            payload: "",
            signature_ok: false,
            ip: "",
        });
        return (400, "Falta el verify token en Ajustes".to_string());
    }
    if mode != "subscribe" || given != token {
        record_webhook_event(WebhookEvent {
            object_type: "",
            kind: "verify",
            summary: "Verificación rechazada: el token no coincide",
            payload: "",
            signature_ok: false,
            ip: "",
        });
        return (403, "Verificación rechazada".to_string());
    }

    put_setting("meta_verified_at", &util::now_iso());
    let payload = json!({ "mode": mode, "challenge": cut(&challenge, 120) }).to_string();
    record_webhook_event(WebhookEvent {
        object_type: "",
        kind: "verify",
        summary: "Meta verificó la Callback URL",
        payload: &payload,
        signature_ok: true,
        ip: "",
    });
    (200, challenge)
}

/// POST con los eventos reales. Devuelve 200 rápido para que Meta no reintente.
pub fn webhook_receive(raw_body: &str, signature_header: &str, ip: &str) -> (u16, Value) {
    let body = raw_body;
    if body.len() > MAX_WEBHOOK_BYTES {
        return (413, json!({ "error": "Payload demasiado grande" }));
    }
    let sig = signature_valid(body, signature_header);
    if sig == Some(false) {
        record_webhook_event(WebhookEvent {
            object_type: "",
            kind: "firma",
            summary: "Evento rechazado: firma HMAC inválida",
            payload: body,
            signature_ok: false,
            ip,
        });
        return (403, json!({ "error": "Firma inválida" }));
    }

    let data: Value = if body.is_empty() {
        json!({})
    } else {
        match serde_json::from_str::<Value>(body) {
            Ok(v) => v,
            Err(_) => {
                record_webhook_event(WebhookEvent {
                    object_type: "",
                    kind: "json",
                    summary: "Evento rechazado: JSON inválido",
                    payload: body,
                    signature_ok: sig == Some(true),
                    ip,
                });
                return (400, json!({ "error": "JSON inválido" }));
            }
        }
    };

    let (object_type, kind, summary) = summarize_meta_event(&data);
    record_webhook_event(WebhookEvent {
        object_type: &object_type,
        kind: &kind,
        summary: &summary,
        payload: body,
        signature_ok: sig == Some(true),
        ip,
    });

    let mut ingeridos: Vec<Value> = Vec::new();
    if object_type == "whatsapp_business_account" {
        match ingest_whatsapp_messages(&data) {
            Ok(list) => {
                if !list.is_empty() {
                    schedule_whatsapp_commands(&list);
                }
                ingeridos = list;
            }
            Err(err) => eprintln!("No se pudieron guardar los mensajes entrantes: {}", err.message),
        }
    } else if object_type == "page" {
        match ingest_direct_messages(&data, "messenger") {
            Ok(list) => ingeridos = list,
            Err(err) => eprintln!("No se pudieron guardar los mensajes entrantes: {}", err.message),
        }
    } else if object_type == "instagram" {
        match ingest_direct_messages(&data, "instagram") {
            Ok(list) => ingeridos = list,
            Err(err) => eprintln!("No se pudieron guardar los mensajes entrantes: {}", err.message),
        }
    }

    let leads: usize = data
        .get("entry")
        .and_then(|v| v.as_array())
        .map(|entries| {
            entries
                .iter()
                .map(|e| {
                    e.get("changes")
                        .and_then(|v| v.as_array())
                        .map(|changes| {
                            changes
                                .iter()
                                .filter(|c| get_string(c, "field") == "leadgen")
                                .count()
                        })
                        .unwrap_or(0)
                })
                .sum()
        })
        .unwrap_or(0);
    if leads > 0 {
        process_lead_ads_webhook(&data);
    }

    (
        200,
        json!({
            "received": true,
            "mode": webhook_mode(),
            "signed": sig == Some(true),
            "object": object_type,
            "mensajes": ingeridos.len(),
            "leads": leads
        }),
    )
}

/// Resumen para la pantalla de Ajustes.
pub fn webhook_info() -> Value {
    let s = config::public_settings();
    let dry = s.get("dry_run").and_then(|v| v.as_bool()).unwrap_or(true);
    let rows = db::query_all("SELECT * FROM webhook_events ORDER BY id DESC LIMIT 10", []).unwrap_or_default();
    let total = db::scalar_i64("SELECT COUNT(*) FROM webhook_events", []);
    let last_verify = db::query_one(
        "SELECT received_at FROM webhook_events WHERE kind = 'verify' AND signature_ok = 1 ORDER BY id DESC LIMIT 1",
        [],
    )
    .ok()
    .flatten()
    .map(|r| get_string(&r, "received_at"))
    .unwrap_or_default();
    let events: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "id": r.get("id").cloned().unwrap_or(Value::Null),
                "kind": get_string(r, "kind"),
                "object": get_string(r, "object_type"),
                "summary": get_string(r, "summary"),
                "signatureOk": truthy_opt(r.get("signature_ok")),
                "simulado": truthy_opt(r.get("simulado")),
                "at": get_string(r, "received_at"),
                "ip": get_string(r, "remote_ip"),
                "payload": cut(&get_string(r, "payload"), 1500)
            })
        })
        .collect();
    json!({
        "mode": if dry { "simulacion" } else { "real" },
        "url": WEBHOOK_PATH,
        "verifyToken": util::s(&s, "meta_verify_token"),
        "appId": util::s(&s, "meta_app_id"),
        "firmaActiva": !util::s(&s, "meta_app_secret").is_empty(),
        "verificadoAt": last_verify,
        "total": total,
        "events": events
    })
}

/// Prueba local: valida token, secreto y firma sin depender de Meta.
pub fn webhook_self_test() -> Value {
    let s = config::public_settings();
    let dry = s.get("dry_run").and_then(|v| v.as_bool()).unwrap_or(true);
    let verify_token = util::s(&s, "meta_verify_token");
    let app_secret = util::s(&s, "meta_app_secret");
    let mut checks: Vec<Value> = Vec::new();
    checks.push(json!({
        "name": "Verify token",
        "ok": !verify_token.is_empty(),
        "detail": if !verify_token.is_empty() { "Configurado" } else { "Pégalo en el bloque Webhooks" }
    }));
    checks.push(json!({
        "name": "App secret (firma HMAC)",
        "ok": !app_secret.is_empty(),
        "detail": if !app_secret.is_empty() { "Configurado" } else { "Sin el App Secret no se puede validar la firma" }
    }));
    let mut firma_ok = false;
    if !app_secret.is_empty() {
        let body = json!({
            "object": "page",
            "entry": [{ "messaging": [{ "sender": { "id": "test" }, "message": { "text": "ping" } }] }]
        })
        .to_string();
        firma_ok = signature_valid(&body, &hmac_of(&body, &app_secret)) == Some(true);
    }
    checks.push(json!({
        "name": "Firma de prueba",
        "ok": firma_ok,
        "detail": if firma_ok { "El servidor valida la firma correctamente" } else { "Configura el App Secret para validarla" }
    }));
    checks.push(json!({
        "name": "Modo de operación",
        "ok": true,
        "detail": if dry { "Simulación: los eventos se guardan marcados como simulados" } else { "Real: los eventos se procesan en vivo" }
    }));
    let ok = checks
        .iter()
        .all(|c| c.get("ok").and_then(|v| v.as_bool()).unwrap_or(false));
    json!({
        "mode": if dry { "simulacion" } else { "real" },
        "ok": ok,
        "checks": checks,
        "url": WEBHOOK_PATH,
        "verifyToken": verify_token
    })
}

pub fn clear_webhook_events() -> AppResult<Value> {
    db::execute("DELETE FROM webhook_events", [])?;
    Ok(json!({ "ok": true }))
}

/* ------------------------------------------------------------------ */
/* Meta configuración y auditoría                                      */
/* ------------------------------------------------------------------ */

fn read_setting(key: &str, fallback: &str) -> String {
    match db::query_one("SELECT value FROM settings WHERE key = ?", params![key]) {
        Ok(Some(row)) => get_string(&row, "value"),
        _ => fallback.to_string(),
    }
}

fn meta_public_config() -> Value {
    json!({
        "ownerId": read_setting("meta_lead_owner", ""),
        "autoDeal": read_setting("meta_lead_autodeal", "true").to_lowercase() != "false",
        "ownerMode": if read_setting("meta_lead_owner_mode", "fixed") == "round" { "round" } else { "fixed" },
        "pageId": read_setting("meta_page_id", ""),
        "pageTokenSet": !read_setting("meta_page_token", "").is_empty(),
        "realMode": read_setting("dry_run", "true").to_lowercase() == "false"
    })
}

fn save_meta_config(payload: &Value) -> Value {
    if let Some(v) = payload.get("ownerId") {
        put_setting("meta_lead_owner", &util::text(util::js_string(v), 60));
    }
    if let Some(v) = payload.get("autoDeal") {
        let stored = if util::js_string(v) == "false" { "false" } else { "true" };
        put_setting("meta_lead_autodeal", stored);
    }
    if let Some(v) = payload.get("ownerMode") {
        let stored = if util::js_string(v) == "round" { "round" } else { "fixed" };
        put_setting("meta_lead_owner_mode", stored);
    }
    meta_public_config()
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
    if let Err(err) = db::execute(
        "INSERT INTO audit_log (actor_id, actor, accion, entidad, entidad_id, detalle, ts) VALUES (?, ?, ?, ?, ?, ?, ?)",
        params![actor_id, label, accion, entidad, entidad_id, detalle, util::now_iso()],
    ) {
        eprintln!("auditoría: no se pudo registrar {}", err.message);
    }
}

/* ------------------------------------------------------------------ */
/* Lead Ads                                                            */
/* ------------------------------------------------------------------ */

fn set_if_empty(out: &mut Value, field: &str, val: &str) {
    if get_string(out, field).is_empty() {
        set_key(out, field, json!(val));
    }
}

fn parse_field_data(field_data: &Value) -> Value {
    let mut out = json!({
        "nombre": "", "email": "", "telefono": "", "ciudad": "", "estado": "", "zip": ""
    });
    let list = field_data.as_array().cloned().unwrap_or_default();
    for item in list {
        let key = get_string(&item, "name").to_lowercase();
        let value_opt = match item.get("values") {
            Some(Value::Array(a)) => a.first(),
            _ => item.get("value"),
        };
        let Some(value) = value_opt else { continue; };
        if value.is_null() {
            continue;
        }
        let v = util::js_string(value).trim().to_string();
        if key.contains("full_name") || key == "name" || key.contains("nombre") {
            set_if_empty(&mut out, "nombre", &v);
        } else if key.contains("email") || key.contains("correo") {
            set_if_empty(&mut out, "email", &v);
        } else if key.contains("phone")
            || key.contains("whatsapp")
            || key.contains("teléfono")
            || key.contains("telefono")
        {
            set_if_empty(&mut out, "telefono", &v);
        } else if key == "city" || key.contains("ciudad") {
            set_if_empty(&mut out, "ciudad", &v);
        } else if key == "state" || key.contains("estado") {
            set_if_empty(&mut out, "estado", &v);
        } else if key.contains("zip") || key.contains("postal") {
            set_if_empty(&mut out, "zip", &v);
        }
    }
    out
}

fn url_encode(value: &str) -> String {
    use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
    utf8_percent_encode(value, NON_ALPHANUMERIC).to_string()
}

async fn fetch_lead(leadgen_id: &str) -> Result<Value, String> {
    let token = read_setting("meta_page_token", "");
    if token.is_empty() {
        return Ok(Value::Null);
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;
    let url = format!(
        "{GRAPH}/{}?fields=field_data,form_id,form_name,ad_id,ad_name,campaign_id,campaign_name&access_token={}",
        url_encode(leadgen_id),
        url_encode(&token)
    );
    let res = client.get(url).send().await.map_err(|e| e.to_string())?;
    let status = res.status();
    let data: Value = res.json().await.unwrap_or_else(|_| json!({}));
    if !status.is_success() {
        let msg = data
            .get("error")
            .and_then(|e| e.get("message"))
            .filter(|v| truthy_opt(Some(v)))
            .map(util::js_string)
            .unwrap_or_else(|| "sin detalle".to_string());
        return Err(format!("Graph respondió {}: {}", status.as_u16(), msg));
    }
    Ok(data)
}

fn owner_for_lead() -> Value {
    let cfg = meta_public_config();
    let owner_id = util::s(&cfg, "ownerId");
    if !owner_id.is_empty() {
        if let Some(row) = crate::users::find_by_id(&owner_id) {
            if truthy_opt(row.get("activo")) {
                let nombre = {
                    let n = get_string(&row, "nombre");
                    if !n.is_empty() { n } else { get_string(&row, "usuario") }
                };
                return json!({ "id": get_string(&row, "id"), "nombre": nombre });
            }
        }
    }
    let activos: Vec<Value> = crate::users::list_users()
        .into_iter()
        .filter(|u| truthy_opt(u.get("activo")) && get_string(u, "rol") != "lectura")
        .collect();
    if activos.is_empty() {
        return json!({ "id": "", "nombre": "Sin asignar" });
    }
    let pick = if util::s(&cfg, "ownerMode") == "round" {
        let total = db::scalar_i64("SELECT COUNT(*) FROM meta_leads", []);
        let idx = if total >= 0 { (total as usize) % activos.len() } else { 0 };
        activos.get(idx).cloned().unwrap_or_else(|| activos[0].clone())
    } else {
        activos[0].clone()
    };
    let nombre = {
        let n = get_string(&pick, "nombre");
        if !n.is_empty() { n } else { get_string(&pick, "usuario") }
    };
    json!({ "id": get_string(&pick, "id"), "nombre": nombre })
}

fn meta_pipeline_data() -> Option<Value> {
    let row = db::query_one("SELECT value FROM app_state WHERE key = 'pipelineData'", [])
        .ok()
        .flatten()?;
    serde_json::from_str::<Value>(&get_string(&row, "value")).ok()
}

fn meta_persist_pipeline(data: &Value) -> AppResult<()> {
    let stages = data
        .get("stages")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut deals: Vec<Value> = Vec::new();
    for st in &stages {
        if let Some(list) = st.get("deals").and_then(|v| v.as_array()) {
            for d in list {
                deals.push(d.clone());
            }
        }
    }
    let total = util::round2(deals.iter().map(|d| get_num(d, "valor")).sum::<f64>());
    let weighted: f64 = stages
        .iter()
        .map(|st| {
            st.get("deals")
                .and_then(|v| v.as_array())
                .map(|list| {
                    list.iter()
                        .map(|d| get_num(d, "valor") * get_num(d, "probabilidad") / 100.0)
                        .sum::<f64>()
                })
                .unwrap_or(0.0)
        })
        .sum();
    let data_out = json!({
        "stages": stages,
        "total": total,
        "count": deals.len(),
        "totalWeighted": weighted
    });
    write_state_section("pipelineData", &data_out)?;
    Ok(())
}

fn next_deal_id(stages: &[Value]) -> String {
    let mut max: i64 = 2000;
    for st in stages {
        if let Some(deals) = st.get("deals").and_then(|v| v.as_array()) {
            for d in deals {
                let id = get_string(d, "id");
                let digits: String = id
                    .chars()
                    .rev()
                    .take_while(|c| c.is_ascii_digit())
                    .collect::<String>()
                    .chars()
                    .rev()
                    .collect();
                if !digits.is_empty() {
                    if let Ok(n) = digits.parse::<i64>() {
                        if n > max {
                            max = n;
                        }
                    }
                }
            }
        }
    }
    format!("OPP-{}", max + 1)
}

fn create_deal_for_lead(lead: &Value, owner: &Value) -> AppResult<String> {
    let mut data = match meta_pipeline_data() {
        Some(d) => d,
        None => return Ok(String::new()),
    };
    let stages = data
        .get("stages")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    if stages.is_empty() {
        return Ok(String::new());
    }
    let first = &stages[0];
    let first_id = get_string(first, "id");
    let first_conv = get_num(first, "conv");
    let lead_nombre = {
        let n = get_string(lead, "nombre");
        if n.is_empty() { "Lead Meta".to_string() } else { n }
    };
    let campaign = get_string(lead, "campaign_name");
    let origen = if campaign.is_empty() {
        "Meta Lead Ads".to_string()
    } else {
        format!("Meta Lead Ads · {campaign}")
    };
    let deal = json!({
        "id": next_deal_id(&stages),
        "cuenta": lead_nombre,
        "contacto": get_string(lead, "nombre"),
        "valor": 0,
        "etapa": first_id,
        "probabilidad": first_conv,
        "owner": get_string(owner, "nombre"),
        "siguiente_accion": "Contactar lead de Meta",
        "cierre_estimado": "",
        "origen": origen,
        "meta_lead_id": get_string(lead, "leadgen_id"),
        "form_name": get_string(lead, "form_name"),
        "campaign_name": campaign
    });
    let deal_id = get_string(&deal, "id");
    let mut updated_stages = stages.clone();
    if let Some(first_obj) = updated_stages.get_mut(0).and_then(|v| v.as_object_mut()) {
        let mut deals = first_obj
            .get("deals")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        deals.push(deal);
        first_obj.insert("deals".to_string(), Value::Array(deals));
    }
    set_key(&mut data, "stages", Value::Array(updated_stages));
    meta_persist_pipeline(&data)?;
    Ok(deal_id)
}

struct LeadItem {
    id: String,
    leadgen_id: String,
    base: Value,
    campos: Value,
}

fn ingest_lead_ads(data: &Value) -> AppResult<Vec<LeadItem>> {
    let mut nuevos: Vec<LeadItem> = Vec::new();
    let entries = data
        .get("entry")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    for entry in entries {
        let changes = entry
            .get("changes")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        for ch in changes {
            if get_string(&ch, "field") != "leadgen" {
                continue;
            }
            let v = ch
                .get("value")
                .filter(|x| truthy_opt(Some(x)))
                .cloned()
                .unwrap_or(json!({}));
            let leadgen_id = or_empty(v.get("leadgen_id"));
            if leadgen_id.is_empty() {
                continue;
            }
            let exists = db::query_one(
                "SELECT id FROM meta_leads WHERE leadgen_id = ?",
                params![leadgen_id],
            )
            .ok()
            .flatten()
            .is_some();
            if exists {
                continue;
            }
            let base = json!({
                "form_id": or_empty(v.get("form_id")),
                "form_name": or_empty(v.get("form_name")),
                "campaign_id": or_empty(v.get("campaign_id")),
                "campaign_name": or_empty(v.get("campaign_name")),
                "ad_id": or_empty(v.get("ad_id")),
                "ad_name": or_empty(v.get("ad_name"))
            });
            let campos = parse_field_data(v.get("field_data").unwrap_or(&Value::Null));
            let id = format!("LEAD-{}{}", now_base36(), random_two_digits());
            db::execute(
                "INSERT INTO meta_leads (id, leadgen_id, form_id, form_name, campaign_id, campaign_name, ad_id, ad_name, nombre, email, telefono, ciudad, estado_geo, zip, owner, deal_id, estado, raw, origen, is_demo, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, '', '', 'nuevo', ?, 'lead_ads', ?, ?)",
                params![
                    id,
                    leadgen_id,
                    get_string(&base, "form_id"),
                    get_string(&base, "form_name"),
                    get_string(&base, "campaign_id"),
                    get_string(&base, "campaign_name"),
                    get_string(&base, "ad_id"),
                    get_string(&base, "ad_name"),
                    get_string(&campos, "nombre"),
                    get_string(&campos, "email"),
                    get_string(&campos, "telefono"),
                    get_string(&campos, "ciudad"),
                    get_string(&campos, "estado"),
                    get_string(&campos, "zip"),
                    v.to_string(),
                    0,
                    util::now_iso()
                ],
            )?;
            nuevos.push(LeadItem { id, leadgen_id, base, campos });
        }
    }
    Ok(nuevos)
}

fn finalize_lead(
    item: &LeadItem,
    base: &Value,
    campos: &Value,
    owner: &Value,
    auto_deal: bool,
    error: String,
) -> AppResult<Value> {
    db::execute(
        "UPDATE meta_leads SET form_id = ?, form_name = ?, campaign_id = ?, campaign_name = ?, ad_id = ?, ad_name = ?, nombre = ?, email = ?, telefono = ?, ciudad = ?, estado_geo = ?, zip = ?, owner = ? WHERE id = ?",
        params![
            get_string(base, "form_id"),
            get_string(base, "form_name"),
            get_string(base, "campaign_id"),
            get_string(base, "campaign_name"),
            get_string(base, "ad_id"),
            get_string(base, "ad_name"),
            get_string(campos, "nombre"),
            get_string(campos, "email"),
            get_string(campos, "telefono"),
            get_string(campos, "ciudad"),
            get_string(campos, "estado"),
            get_string(campos, "zip"),
            get_string(owner, "nombre"),
            item.id.as_str()
        ],
    )?;
    let mut deal_id = String::new();
    if auto_deal {
        let mut lead = json!({ "leadgen_id": item.leadgen_id.as_str() });
        if let (Some(target), Some(src)) = (lead.as_object_mut(), base.as_object()) {
            for (k, v) in src {
                target.insert(k.clone(), v.clone());
            }
        }
        if let (Some(target), Some(src)) = (lead.as_object_mut(), campos.as_object()) {
            for (k, v) in src {
                target.insert(k.clone(), v.clone());
            }
        }
        deal_id = create_deal_for_lead(&lead, owner)?;
        if !deal_id.is_empty() {
            db::execute(
                "UPDATE meta_leads SET deal_id = ? WHERE id = ?",
                params![deal_id, item.id.as_str()],
            )?;
        }
    }
    Ok(json!({
        "id": item.id.as_str(),
        "leadgenId": item.leadgen_id.as_str(),
        "dealId": deal_id,
        "owner": get_string(owner, "nombre"),
        "error": error
    }))
}

async fn enrich_and_assign(nuevos: Vec<LeadItem>) -> AppResult<Vec<Value>> {
    let auto_deal = meta_public_config()
        .get("autoDeal")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let mut out = Vec::new();
    for item in nuevos {
        let mut campos = item.campos.clone();
        let mut base = item.base.clone();
        let mut error = String::new();
        if !read_setting("meta_page_token", "").is_empty() {
            match fetch_lead(&item.leadgen_id).await {
                Ok(full) if truthy_opt(Some(&full)) && full.is_object() => {
                    let parsed = parse_field_data(full.get("field_data").unwrap_or(&Value::Null));
                    let mut merged = parsed;
                    if let (Some(target), Some(src)) = (merged.as_object_mut(), item.campos.as_object()) {
                        for (k, v) in src {
                            target.insert(k.clone(), v.clone());
                        }
                    }
                    campos = merged;
                    if let Some(bobj) = base.as_object_mut() {
                        for field in [
                            "form_id",
                            "form_name",
                            "ad_id",
                            "ad_name",
                            "campaign_id",
                            "campaign_name",
                        ] {
                            if let Some(v) = full.get(field).filter(|v| truthy_opt(Some(v))) {
                                bobj.insert(field.to_string(), Value::String(util::js_string(v)));
                            }
                        }
                    }
                }
                Ok(_) => {}
                Err(err) => error = err,
            }
        }
        let owner = owner_for_lead();
        out.push(finalize_lead(&item, &base, &campos, &owner, auto_deal, error)?);
    }
    Ok(out)
}

fn enrich_and_assign_sync(nuevos: Vec<LeadItem>) -> AppResult<Vec<Value>> {
    let auto_deal = meta_public_config()
        .get("autoDeal")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let mut out = Vec::new();
    for item in nuevos {
        let owner = owner_for_lead();
        out.push(finalize_lead(
            &item,
            &item.base,
            &item.campos,
            &owner,
            auto_deal,
            String::new(),
        )?);
    }
    Ok(out)
}

fn process_lead_ads_webhook(data: &Value) {
    let nuevos = match ingest_lead_ads(data) {
        Ok(list) => list,
        Err(err) => {
            eprintln!("Lead Ads: {}", err.message);
            return;
        }
    };
    if nuevos.is_empty() {
        return;
    }
    if read_setting("meta_page_token", "").is_empty() {
        // Sin token no hay await pendiente en JS: completa dueño/oportunidad de inmediato.
        if let Err(err) = enrich_and_assign_sync(nuevos) {
            eprintln!("Lead Ads: {}", err.message);
        }
    } else if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(async move {
            if let Err(err) = enrich_and_assign(nuevos).await {
                eprintln!("Lead Ads: {}", err.message);
            }
        });
    } else {
        eprintln!("Lead Ads: sin runtime async para completar leads con Graph API");
    }
}

/* ------------------------------------------------------------------ */
/* WhatsApp: plantillas, idempotencia y reintentos                     */
/* ------------------------------------------------------------------ */

const TEMPLATE_SEEDS: &[(&str, &str, &str)] = &[
    (
        "wa_bienvenida",
        "Bienvenida",
        "Hola {{cliente}}, bienvenido a {{marca}}. Tu asesor es {{asesor}}.",
    ),
    (
        "wa_guia_generada",
        "Guía generada",
        "Hola {{cliente}}, tu guía {{serie}} está lista. Tracking: {{guia}}.",
    ),
    (
        "wa_estado_envio",
        "Cambio de estado",
        "Hola {{cliente}}, tu envío {{serie}} cambió a {{estado}}.",
    ),
    (
        "wa_entrega",
        "Entrega confirmada",
        "Hola {{cliente}}, confirmamos la entrega de {{serie}} en {{destino}}. ¡Gracias!",
    ),
];

fn seed_templates() {
    for (key, nombre, cuerpo) in TEMPLATE_SEEDS {
        if let Err(err) = db::execute(
            "INSERT INTO wa_templates (key, nombre, idioma, categoria, cuerpo, estado, updated_at) VALUES (?, ?, 'es', 'UTILITY', ?, 'borrador', ?) ON CONFLICT(key) DO NOTHING",
            params![key, nombre, cuerpo, util::now_iso()],
        ) {
            eprintln!("No se pudieron sembrar las plantillas de WhatsApp: {}", err.message);
        }
    }
}

fn templates_list() -> AppResult<Vec<Value>> {
    seed_templates();
    db::query_all("SELECT * FROM wa_templates ORDER BY nombre", [])
}

fn save_template(payload: &Value) -> AppResult<()> {
    seed_templates();
    let key = or_empty(payload.get("key")).trim().to_string();
    let row = db::query_one("SELECT * FROM wa_templates WHERE key = ?", params![key])
        .ok()
        .flatten();
    let Some(row) = row else {
        return Err(AppError::bad("Plantilla de WhatsApp no encontrada"));
    };
    let pick = |field: &str| -> String {
        match payload.get(field) {
            Some(v) if truthy_opt(Some(v)) => util::js_string(v),
            _ => get_string(&row, field),
        }
    };
    db::execute(
        "UPDATE wa_templates SET nombre = ?, idioma = ?, categoria = ?, cuerpo = ?, estado = ?, updated_at = ? WHERE key = ?",
        params![
            pick("nombre"),
            pick("idioma"),
            pick("categoria"),
            pick("cuerpo"),
            pick("estado"),
            util::now_iso(),
            key.as_str()
        ],
    )?;
    Ok(())
}

fn wa_ready() -> bool {
    !read_setting("wa_phone_id", "").is_empty() && !read_setting("wa_token", "").is_empty()
}

pub fn render_vars(body: &str, vars: &Value) -> String {
    let re = match regex::Regex::new(r"\{\{\s*([\w.]+)\s*\}\}") {
        Ok(r) => r,
        Err(_) => return body.to_string(),
    };
    re.replace_all(body, |caps: &regex::Captures| {
        let key = caps.get(1).map(|m| m.as_str()).unwrap_or("");
        match vars.get(key) {
            Some(v) => util::js_string(v),
            None => String::new(),
        }
    })
    .to_string()
}

fn sha1_hex(data: &[u8]) -> String {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks(64) {
        if chunk.len() < 64 {
            continue;
        }
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[i * 4], chunk[i * 4 + 1], chunk[i * 4 + 2], chunk[i * 4 + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
        for i in 0..80 {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDCu32),
                _ => (b ^ c ^ d, 0xCA62C1D6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(w[i]);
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
    let mut out = String::with_capacity(40);
    for word in h {
        out.push_str(&format!("{word:08x}"));
    }
    out
}

fn hash_of(value: &str) -> String {
    sha1_hex(value.as_bytes())
}

async fn post_template(
    telefono: &str,
    nombre_plantilla: &str,
    idioma: &str,
    params_list: &[String],
) -> Result<Value, String> {
    let phone_id = read_setting("wa_phone_id", "");
    let token = read_setting("wa_token", "");
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;
    let components = if params_list.is_empty() {
        json!([])
    } else {
        let params_json: Vec<Value> = params_list
            .iter()
            .map(|v| json!({ "type": "text", "text": v }))
            .collect();
        json!([{ "type": "body", "parameters": params_json }])
    };
    let body = json!({
        "messaging_product": "whatsapp",
        "to": telefono,
        "type": "template",
        "template": {
            "name": nombre_plantilla,
            "language": { "code": if idioma.is_empty() { "es" } else { idioma } },
            "components": components
        }
    });
    let res = client
        .post(format!("{GRAPH}/{}/messages", url_encode(&phone_id)))
        .header("Content-Type", "application/json")
        .header("Authorization", format!("Bearer {token}"))
        .json(&body)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = res.status();
    let data: Value = res.json().await.unwrap_or_else(|_| json!({}));
    if !status.is_success() {
        let msg = data
            .get("error")
            .and_then(|e| e.get("message"))
            .filter(|v| truthy_opt(Some(v)))
            .map(util::js_string)
            .unwrap_or_else(|| "sin detalle".to_string());
        return Err(format!("WhatsApp respondió {}: {}", status.as_u16(), msg));
    }
    Ok(data)
}

async fn send_template(payload: &Value) -> AppResult<Value> {
    seed_templates();
    let telefono = wa_digits(&or_empty(payload.get("telefono")));
    if telefono.is_empty() {
        return Err(AppError::bad("Falta el teléfono destino"));
    }
    let key = {
        let a = or_empty(payload.get("key"));
        if !a.is_empty() { a } else { or_empty(payload.get("plantilla")) }
    };
    let plantilla_raw = or_empty(payload.get("plantilla"));
    let tpl = db::query_one(
        "SELECT * FROM wa_templates WHERE key = ? OR nombre = ?",
        params![key.as_str(), plantilla_raw],
    )
    .ok()
    .flatten();
    let nombre = {
        let a = or_empty(payload.get("templateName"));
        if !a.is_empty() {
            a
        } else {
            tpl.as_ref().map(|t| get_string(t, "key")).unwrap_or_default()
        }
    }
    .trim()
    .to_string();
    if nombre.is_empty() {
        return Err(AppError::bad("Plantilla de WhatsApp no encontrada"));
    }
    let vars = payload
        .get("vars")
        .filter(|v| truthy_opt(Some(v)))
        .cloned()
        .unwrap_or_else(|| json!({}));
    let vars_json = vars.to_string();
    let idem = {
        let given = or_empty(payload.get("idemKey"));
        if !given.is_empty() {
            given
        } else {
            format!(
                "wa:{}:{}:{}",
                nombre,
                telefono,
                cut(&hash_of(&vars_json), 10)
            )
        }
    };
    if let Some(prev) = db::query_one(
        "SELECT * FROM wa_outbox WHERE idem_key = ?",
        params![idem.as_str()],
    )
    .ok()
    .flatten()
    {
        let estado = get_string(&prev, "estado");
        if estado != "error" {
            return Ok(json!({ "ok": true, "duplicado": true, "estado": estado }));
        }
    }
    db::execute(
        "INSERT INTO wa_outbox (idem_key, telefono, plantilla, vars, estado, intentos, mensaje, ts) VALUES (?, ?, ?, ?, ?, 0, '', ?) ON CONFLICT(idem_key) DO NOTHING",
        params![idem.as_str(), telefono, nombre, vars_json, "pendiente", util::now_iso()],
    )?;
    let params_list: Vec<String> = match &vars {
        Value::Object(map) => map.values().map(util::js_string).collect(),
        Value::Array(list) => list.iter().map(util::js_string).collect(),
        _ => Vec::new(),
    };
    let idioma = tpl
        .as_ref()
        .map(|t| get_string(t, "idioma"))
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "es".to_string());
    let mut estado = "simulado".to_string();
    let mut mensaje = "WhatsApp no configurado".to_string();
    if wa_ready() {
        match post_template(&telefono, &nombre, &idioma, &params_list).await {
            Ok(_) => {
                estado = "enviado".to_string();
                mensaje = String::new();
            }
            Err(err) => {
                estado = "error".to_string();
                mensaje = err;
            }
        }
    }
    db::execute(
        "UPDATE wa_outbox SET estado = ?, intentos = intentos + 1, mensaje = ? WHERE idem_key = ?",
        params![estado, mensaje, idem.as_str()],
    )?;
    if estado == "error" {
        return Err(AppError::new(mensaje));
    }
    Ok(json!({
        "ok": true,
        "estado": estado,
        "duplicado": false,
        "idemKey": idem
    }))
}

fn outbox_list(limit: i64) -> AppResult<Vec<Value>> {
    let normalized = if limit <= 0 { 50 } else { limit.min(200) };
    db::query_all(
        "SELECT * FROM wa_outbox ORDER BY ts DESC LIMIT ?",
        params![normalized],
    )
}

/* ------------------------------------------------------------------ */
/* meta.js: datos y RPC                                                */
/* ------------------------------------------------------------------ */

fn group_counts(keys: impl Iterator<Item = String>) -> Vec<Value> {
    let mut counts: Vec<(String, i64)> = Vec::new();
    for key in keys {
        if let Some(entry) = counts.iter_mut().find(|(k, _)| *k == key) {
            entry.1 += 1;
        } else {
            counts.push((key, 1));
        }
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1));
    counts
        .into_iter()
        .map(|(nombre, total)| json!({ "nombre": nombre, "total": total }))
        .collect()
}

fn leads_data() -> AppResult<Value> {
    let rows = db::query_all("SELECT * FROM meta_leads ORDER BY created_at DESC", [])?;
    let con_deal = rows
        .iter()
        .filter(|r| !get_string(r, "deal_id").is_empty())
        .count();
    let by_campaign = group_counts(rows.iter().map(|r| {
        let v = get_string(r, "campaign_name");
        if v.is_empty() { "Sin campaña".to_string() } else { v }
    }));
    let by_form = group_counts(rows.iter().map(|r| {
        let a = get_string(r, "form_name");
        if !a.is_empty() {
            return a;
        }
        let b = get_string(r, "form_id");
        if !b.is_empty() { b } else { "Sin formulario".to_string() }
    }));
    let by_owner = group_counts(rows.iter().map(|r| {
        let v = get_string(r, "owner");
        if v.is_empty() { "Sin asignar".to_string() } else { v }
    }));
    let by_estado = group_counts(rows.iter().map(|r| get_string(r, "estado")));
    let leads: Vec<Value> = rows
        .iter()
        .take(200)
        .map(|r| {
            json!({
                "id": get_string(r, "id"),
                "leadgenId": get_string(r, "leadgen_id"),
                "nombre": get_string(r, "nombre"),
                "email": get_string(r, "email"),
                "telefono": get_string(r, "telefono"),
                "ciudad": get_string(r, "ciudad"),
                "estadoGeo": get_string(r, "estado_geo"),
                "zip": get_string(r, "zip"),
                "form": get_string(r, "form_name"),
                "campaign": get_string(r, "campaign_name"),
                "ad": get_string(r, "ad_name"),
                "owner": get_string(r, "owner"),
                "dealId": get_string(r, "deal_id"),
                "estado": get_string(r, "estado"),
                "created_at": get_string(r, "created_at")
            })
        })
        .collect();
    Ok(json!({
        "config": meta_public_config(),
        "total": rows.len(),
        "conDeal": con_deal,
        "report": {
            "byCampaign": by_campaign,
            "byForm": by_form,
            "byOwner": by_owner,
            "byEstado": by_estado
        },
        "leads": leads
    }))
}

pub fn meta_data() -> AppResult<Value> {
    seed_templates();
    Ok(json!({
        "leads": leads_data()?,
        "templates": templates_list()?,
        "outbox": outbox_list(50)?,
        "waReady": wa_ready()
    }))
}

/* ------------------------------------------------------------------ */
/* Conversión de leads (convertProspect / createAccount mínimos)       */
/* ------------------------------------------------------------------ */

fn pipeline_state() -> Vec<Value> {
    let saved = section_of("pipelineData");
    if let Some(stages) = saved.get("stages").and_then(|v| v.as_array()) {
        if !stages.is_empty() {
            return stages.clone();
        }
    }
    let seed = db::read_seed("brand.json", json!({ "stages": [] }));
    seed.get("stages")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|s| {
            json!({
                "id": get_string(&s, "id"),
                "name": get_string(&s, "name"),
                "conv": get_num(&s, "conv"),
                "color": get_string(&s, "color"),
                "deals": []
            })
        })
        .collect()
}

fn pipeline_find_stage(stages: &[Value], value: &str) -> Option<usize> {
    let key = norm_key(value);
    if key.is_empty() {
        return None;
    }
    if let Some(i) = stages
        .iter()
        .position(|s| norm_key(&get_string(s, "id")) == key)
    {
        return Some(i);
    }
    stages
        .iter()
        .position(|s| norm_key(&get_string(s, "name")) == key)
}

fn pipeline_locate(stages: &[Value], id: &str) -> Option<(usize, usize)> {
    let key = id.trim().to_uppercase();
    for (si, stage) in stages.iter().enumerate() {
        if let Some(deals) = stage.get("deals").and_then(|v| v.as_array()) {
            for (di, deal) in deals.iter().enumerate() {
                if get_string(deal, "id").to_uppercase() == key {
                    return Some((si, di));
                }
            }
        }
    }
    None
}

fn pipeline_persist(stages: &[Value]) -> AppResult<()> {
    let mut deals: Vec<Value> = Vec::new();
    for st in stages {
        if let Some(list) = st.get("deals").and_then(|v| v.as_array()) {
            for d in list {
                deals.push(d.clone());
            }
        }
    }
    let total = util::round2(deals.iter().map(|d| get_num(d, "valor")).sum::<f64>());
    let weighted = util::round2(
        deals
            .iter()
            .map(|d| get_num(d, "valor") * get_num(d, "probabilidad") / 100.0)
            .sum::<f64>(),
    );
    let data = json!({
        "stages": stages,
        "total": total,
        "totalWeighted": weighted,
        "count": deals.len()
    });
    write_state_section("pipelineData", &data)?;
    Ok(())
}

fn convert_prospect(payload: &Value, actor: Option<&Actor>) -> AppResult<Value> {
    let mut stages = pipeline_state();
    let wanted_id = or_empty(payload.get("id"));
    let Some((si, di)) = pipeline_locate(&stages, &wanted_id) else {
        return Err(AppError::bad("Oportunidad no encontrada"));
    };
    let deal_snapshot = stages[si]
        .get("deals")
        .and_then(|v| v.as_array())
        .and_then(|a| a.get(di))
        .cloned()
        .unwrap_or_else(|| json!({}));
    let existing_account = or_empty(deal_snapshot.get("accountId"));
    if !existing_account.is_empty() {
        if let Some(existing) = db::query_one(
            "SELECT id FROM accounts WHERE id = ?",
            params![existing_account.as_str()],
        )
        .ok()
        .flatten()
        {
            return Ok(json!({
                "ok": true,
                "accountId": get_string(&existing, "id"),
                "yaCliente": true
            }));
        }
    }

    let nombre = util::text(get_string(&deal_snapshot, "cuenta"), 200);
    if nombre.is_empty() {
        return Err(AppError::bad("La oportunidad no tiene nombre de cliente"));
    }
    let env_demo = config::env_flag();
    let account = db::query_one(
        "SELECT * FROM accounts WHERE lower(nombre) = lower(?) AND is_demo = ?",
        params![nombre.as_str(), env_demo],
    )
    .ok()
    .flatten();
    let account_id: String;
    if let Some(acc) = account {
        account_id = get_string(&acc, "id");
        let deal_contacto = util::text(get_string(&deal_snapshot, "contacto"), 160);
        if !deal_contacto.is_empty() && get_string(&acc, "contacto").is_empty() {
            db::execute(
                "UPDATE accounts SET contacto = ? WHERE id = ?",
                params![deal_contacto, account_id.as_str()],
            )?;
        }
    } else {
        account_id = format!("CTE-{}{}", now_base36(), random_two_digits());
        let owner = util::text(get_string(&deal_snapshot, "owner"), 160);
        let notas = format!(
            "Convertido desde oportunidad {}",
            get_string(&deal_snapshot, "id")
        );
        db::execute(
            "INSERT INTO accounts (id, nombre, industria, tamano, direccion, ciudad, estado, zip, contacto, telefono, salud, arr, riesgo, owner, owner_id, created_at, is_demo, tax_id, email, tipo, tags, notas) VALUES (?, ?, '', '', '', '', '', '', ?, '', 60, 0, 'Medio', ?, '', ?, ?, '', '', 'empresa', '', ?)",
            params![
                account_id.as_str(),
                nombre,
                util::text(get_string(&deal_snapshot, "contacto"), 160),
                owner,
                util::now_iso(),
                env_demo,
                notas
            ],
        )?;
    }

    let deal_id = get_string(&deal_snapshot, "id");
    let mut etapa_final = get_string(&deal_snapshot, "etapa");
    let mut deal = deal_snapshot;
    set_key(&mut deal, "accountId", json!(account_id));
    set_key(&mut deal, "estado", json!("ganado"));
    set_key(&mut deal, "convertido_at", json!(util::now_iso()));

    match pipeline_find_stage(&stages, "ganado") {
        Some(gi) => {
            let current_stage_id = get_string(&stages[si], "id");
            let ganado_id = get_string(&stages[gi], "id");
            if ganado_id != current_stage_id {
                if let Some(deals) = stages[si].get_mut("deals").and_then(|v| v.as_array_mut()) {
                    if di < deals.len() {
                        deals.remove(di);
                    }
                }
                set_key(&mut deal, "etapa", json!(ganado_id));
                etapa_final = ganado_id;
                if let Some(stage_obj) = stages[gi].as_object_mut() {
                    let mut deals = stage_obj
                        .get("deals")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                    deals.push(deal);
                    stage_obj.insert("deals".to_string(), Value::Array(deals));
                }
            } else if let Some(deals) = stages[si].get_mut("deals").and_then(|v| v.as_array_mut()) {
                if di < deals.len() {
                    deals[di] = deal;
                }
            }
        }
        None => {
            if let Some(deals) = stages[si].get_mut("deals").and_then(|v| v.as_array_mut()) {
                if di < deals.len() {
                    deals[di] = deal;
                }
            }
        }
    }
    pipeline_persist(&stages)?;
    let detalle = format!("{nombre} → cliente {account_id}");
    log_audit(actor, "convertir", "oportunidad", &deal_id, &detalle);
    Ok(json!({
        "ok": true,
        "accountId": account_id,
        "dealId": deal_id,
        "etapa": etapa_final
    }))
}

fn resolve_owner(owner_id: &str, actor: Option<&Actor>) -> Value {
    let mut row: Option<Value> = if !owner_id.is_empty() {
        crate::users::find_by_id(owner_id)
    } else {
        None
    };
    if !row.as_ref().map(|r| truthy_opt(r.get("activo"))).unwrap_or(false) {
        if let Some(a) = actor {
            row = crate::users::find_by_id(&a.id);
        }
    }
    match row {
        Some(r) if truthy_opt(r.get("activo")) => {
            let nombre = {
                let n = get_string(&r, "nombre");
                if !n.is_empty() { n } else { get_string(&r, "usuario") }
            };
            json!({ "id": get_string(&r, "id"), "nombre": nombre })
        }
        _ => json!({ "id": "", "nombre": "Sin asignar" }),
    }
}

fn create_account_for_lead(row: &Value, actor: Option<&Actor>) -> AppResult<String> {
    let nombre_js = match row.get("nombre") {
        Some(v) if truthy_opt(Some(v)) => util::js_string(v),
        _ => "Lead Meta".to_string(),
    };
    let nombre = nombre_js.trim().to_string();
    if nombre.chars().count() < 2 {
        return Err(AppError::bad("Escribe el nombre de la cuenta"));
    }
    let zip: String = wa_digits(&or_empty(row.get("zip"))).chars().take(5).collect();
    let id = format!("CTE-{}{}", now_base36(), random_two_digits());
    let owner = resolve_owner("", actor);
    let demo = config::env_flag();
    let email_raw = {
        let a = or_empty(row.get("email"));
        if !a.is_empty() { a } else { or_empty(row.get("correo")) }
    };
    let email = util::text(email_raw, 160);
    let telefono = util::text(or_empty(row.get("telefono")), 40);
    let ciudad = util::text(or_empty(row.get("ciudad")), 80);
    let estado = util::text(or_empty(row.get("estado_geo")), 10).to_uppercase();
    let direccion = String::new();
    let contacto = util::text(get_string(row, "nombre"), 120);
    let industria = String::new();
    let tamano = String::new();
    let tipo = "persona";
    db::execute(
        "INSERT INTO accounts (id, nombre, industria, tamano, direccion, ciudad, estado, zip, contacto, telefono, salud, arr, riesgo, owner, owner_id, created_at, is_demo, tax_id, email, tipo, tags, notas, ubicacion_estimada) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 0, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        params![
            id.as_str(),
            nombre,
            industria,
            tamano,
            direccion,
            ciudad,
            estado,
            zip,
            contacto,
            telefono,
            60,
            "Medio",
            get_string(&owner, "nombre"),
            get_string(&owner, "id"),
            util::now_iso(),
            demo,
            "",
            email,
            tipo,
            "",
            "",
            0
        ],
    )?;
    // areacodes.lookup y el correo transaccional de bienvenida no están portados.
    if !ciudad.is_empty() {
        let addr_id = format!("ADR-{}", now_base36());
        db::execute(
            "INSERT INTO account_addresses (id, account_id, tipo, etiqueta, linea1, ciudad, estado, zip, pais, predeterminada, created_at) VALUES (?, ?, 'envio', 'Principal', ?, ?, ?, ?, 'Estados Unidos', 1, ?)",
            params![addr_id, id.as_str(), direccion, ciudad, estado, zip, util::now_iso()],
        )?;
    }
    log_audit(actor, "crear", "cuenta", id.as_str(), &nombre);
    Ok(id)
}

/* ------------------------------------------------------------------ */
/* RPC Meta (api.js ~9328)                                             */
/* ------------------------------------------------------------------ */

fn meta_save_config(payload: &Value, actor: Option<&Actor>) -> AppResult<Value> {
    let config = save_meta_config(payload);
    let detail = format!(
        "owner {} · autoDeal {}",
        util::s(&config, "ownerId"),
        config.get("autoDeal").and_then(|v| v.as_bool()).unwrap_or(false)
    );
    log_audit(actor, "configurar", "meta_leadads", "", &detail);
    Ok(json!({ "ok": true, "config": config }))
}

pub async fn meta_send_template(payload: &Value, actor: Option<&Actor>) -> AppResult<Value> {
    let res = send_template(payload).await?;
    let key = {
        let a = or_empty(payload.get("key"));
        if !a.is_empty() { a } else { or_empty(payload.get("plantilla")) }
    };
    let estado = util::s(&res, "estado");
    log_audit(actor, "enviar", "wa_template", &key, &estado);
    Ok(res)
}

fn meta_save_template(payload: &Value, actor: Option<&Actor>) -> AppResult<Value> {
    save_template(payload)?;
    let key = or_empty(payload.get("key"));
    log_audit(actor, "editar", "wa_template", &key, "");
    Ok(json!({ "ok": true, "templates": templates_list()? }))
}

fn meta_lead_convert(payload: &Value, actor: Option<&Actor>) -> AppResult<Value> {
    let id = or_empty(payload.get("id"));
    let row = db::query_one(
        "SELECT * FROM meta_leads WHERE id = ?",
        params![id.as_str()],
    )
    .ok()
    .flatten();
    let Some(row) = row else {
        return Err(AppError::bad("Lead no encontrado"));
    };
    let deal_id = get_string(&row, "deal_id");
    if !deal_id.is_empty() {
        let res = convert_prospect(&json!({ "id": deal_id }), actor)?;
        if !util::s(&res, "accountId").is_empty() {
            db::execute(
                "UPDATE meta_leads SET estado = 'cliente' WHERE id = ?",
                params![get_string(&row, "id")],
            )?;
        }
        return Ok(res);
    }
    let account_id = create_account_for_lead(&row, actor)?;
    db::execute(
        "UPDATE meta_leads SET estado = 'cliente' WHERE id = ?",
        params![get_string(&row, "id")],
    )?;
    let detalle = {
        let email = get_string(&row, "email");
        if !email.is_empty() { email } else { get_string(&row, "nombre") }
    };
    log_audit(actor, "convertir", "meta_lead", &get_string(&row, "id"), &detalle);
    Ok(json!({ "ok": true, "accountId": account_id }))
}

/* ------------------------------------------------------------------ */
/* Dispatcher RPC                                                      */
/* ------------------------------------------------------------------ */

pub async fn dispatch(
    method: &str,
    payload: &Value,
    actor: Option<&Actor>,
) -> Option<AppResult<Value>> {
    match method {
        "webhookInfo" => Some(Ok(webhook_info())),
        "webhookSelfTest" => Some(Ok(webhook_self_test())),
        "clearWebhookEvents" => Some(clear_webhook_events()),
        "metaData" => Some(meta_data()),
        "metaSaveConfig" => Some(meta_save_config(payload, actor)),
        "metaSendTemplate" => Some(meta_send_template(payload, actor).await),
        "metaSaveTemplate" => Some(meta_save_template(payload, actor)),
        "metaLeadConvert" => Some(meta_lead_convert(payload, actor)),
        _ => None,
    }
}
