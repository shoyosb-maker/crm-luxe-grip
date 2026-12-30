use crate::db;
use crate::util;
use rusqlite::params;
use serde_json::{json, Map, Value};

pub const VERSION: &str = "1.0.0";
pub const WAREHOUSE: &str = "Hub Central";
pub const DEFAULT_VOICE: &str = "longanhuan_v3.1";
pub const DEFAULT_ASR: &str = "qwen-audio-3.1-asr-flash";
pub const DEFAULT_TTS: &str = "qwen-audio-3.1-tts-flash";

pub struct Provider {
    pub key: &'static str,
    pub label: &'static str,
    pub kind: &'static str,
    pub url: &'static str,
    pub key_setting: &'static str,
    pub fast: &'static str,
    pub smart: &'static str,
    pub vision: bool,
    pub pdf: bool,
    pub note: &'static str,
}
pub const PROVIDERS: &[Provider] = &[
    Provider { key: "deepseek", label: "DeepSeek", kind: "openai", url: "https://api.deepseek.com/chat/completions", key_setting: "ai_key_deepseek", fast: "deepseek-chat", smart: "deepseek-chat", vision: false, pdf: false, note: "deepseek-reasoner no admite herramientas; el agente usa deepseek-chat." },
    Provider { key: "openai", label: "OpenAI", kind: "openai", url: "https://api.openai.com/v1/chat/completions", key_setting: "ai_key_openai", fast: "gpt-4o-mini", smart: "gpt-4o", vision: true, pdf: false, note: "gpt-4o-mini para respuestas rápidas y gpt-4o para análisis." },
    Provider { key: "anthropic", label: "Anthropic", kind: "anthropic", url: "https://api.anthropic.com/v1/messages", key_setting: "ai_key_anthropic", fast: "claude-3-5-haiku-latest", smart: "claude-3-5-sonnet-latest", vision: true, pdf: true, note: "Haiku para lo rápido y Sonnet para análisis; además lee PDF." },
    Provider { key: "kimi", label: "Kimi (Moonshot)", kind: "openai", url: "https://api.moonshot.ai/v1/chat/completions", key_setting: "ai_key_kimi", fast: "kimi-k3.1-pro-highspeed", smart: "kimi-k3.1-pro", vision: true, pdf: false, note: "K3.1 Pro: 1M de contexto y visión nativa; highspeed para respuestas rápidas." },
    Provider { key: "qwen", label: "Qwen (Alibaba)", kind: "openai", url: "https://dashscope-intl.aliyuncs.com/compatible-mode/v1/chat/completions", key_setting: "ai_key_qwen", fast: "qwen3.8-flash", smart: "qwen4-max", vision: true, pdf: false, note: "Clave sk-… = pago por uso (dashscope-intl); sk-sp-… = suscripción (token-plan). Probar ajusta el servidor solo." },
];
pub const TASKS: &[(&str, &str, &str)] = &[
    ("default", "Conversación general", "El chat y el agente del CRM"),
    ("fast", "Respuestas rápidas", "Consultas cortas y acciones simples"),
    ("smart", "Análisis y razonamiento", "Informes, comparaciones, planeación"),
    ("vision", "Imágenes y bocetos", "Cuando el mensaje trae una imagen"),
    ("audio", "Audios y transcripción", "Qwen escucha primero; Whisper solo si Qwen falla"),
];
pub fn provider(key: &str) -> Option<&'static Provider> { PROVIDERS.iter().find(|p| p.key == key) }
pub fn provider_info(key: &str) -> &'static Provider { provider(key).unwrap_or(&PROVIDERS[0]) }
pub fn provider_list() -> Vec<Value> {
    PROVIDERS.iter().map(|p| json!({"key":p.key,"label":p.label,"kind":p.kind,"fast":p.fast,"smart":p.smart,"caps":{"vision":p.vision,"pdf":p.pdf},"note":p.note})).collect()
}

pub fn raw_settings() -> Map<String, Value> {
    let mut out = Map::new();
    if let Ok(rows) = db::query_all("SELECT key, value FROM settings", []) {
        for row in rows { out.insert(util::s(&row, "key"), Value::String(util::s(&row, "value"))); }
    }
    out
}
pub fn raw_str(map: &Map<String, Value>, key: &str) -> String {
    map.get(key).map(util::js_string).unwrap_or_default()
}
pub fn bool_of(value: &str) -> bool { value.to_lowercase() == "true" }
pub fn real_mode() -> bool { !bool_of(&raw_str(&raw_settings(), "dry_run")) }
pub fn env_flag() -> i64 { if real_mode() { 0 } else { 1 } }

pub fn ai_routes(s: &Map<String, Value>) -> Value {
    let saved: Map<String, Value> = serde_json::from_str(&raw_str(s, "ai_routes")).unwrap_or_default();
    let raw_provider = raw_str(s, "ai_provider");
    let base = if provider(&raw_provider).is_some() { raw_provider } else { "deepseek".to_string() };
    let mut out = Map::new();
    for (id, _, _) in TASKS {
        let chosen = saved.get(*id).map(util::js_string).unwrap_or_default();
        out.insert((*id).to_string(), Value::String(if provider(&chosen).is_some() { chosen } else { base.clone() }));
    }
    Value::Object(out)
}
pub fn ai_keys_set(s: &Map<String, Value>) -> Value {
    let mut out = Map::new();
    for p in PROVIDERS { out.insert(p.key.to_string(), Value::Bool(!raw_str(s, p.key_setting).is_empty())); }
    Value::Object(out)
}
pub fn ai_keys_masked(s: &Map<String, Value>) -> Value {
    let mut out = Map::new();
    for p in PROVIDERS { out.insert(p.key.to_string(), Value::String(util::mask_key(&raw_str(s, p.key_setting)))); }
    Value::Object(out)
}
pub fn ai_keys_updated(s: &Map<String, Value>) -> Value {
    let mut out = Map::new();
    for p in PROVIDERS { out.insert(p.key.to_string(), Value::String(raw_str(s, &format!("ai_key_updated_{}", p.key)))); }
    Value::Object(out)
}
pub fn ai_base_url(s: &Map<String, Value>) -> String { raw_str(s, "qwen_base_url").trim().trim_end_matches('/').to_string() }

pub fn emails_sent_today() -> i64 {
    let today = util::today_iso();
    db::scalar_i64("SELECT COUNT(*) FROM emails WHERE estado IN ('enviado','simulado') AND substr(CASE WHEN enviado_at <> '' THEN enviado_at ELSE creado END,1,10) = ?", params![today])
}

pub fn public_settings() -> Value {
    let s = raw_settings();
    let g = |k: &str| raw_str(&s, k);
    let num_or = |k: &str, d: f64| -> f64 { let n = g(k).parse::<f64>().unwrap_or(0.0); if n != 0.0 { n } else { d } };
    let provider_key = if g("ai_provider").is_empty() { "deepseek".to_string() } else { g("ai_provider") };
    let email_pass = g("email_pass");
    let email_from = g("email_from");
    let twilio_sid = g("twilio_account_sid");
    let twilio_token = g("twilio_auth_token");
    let twilio_from = g("twilio_phone_from");
    let twilio_service = g("twilio_messaging_service_sid");
    let twilio_default_country = { let c = g("twilio_default_country"); if c.is_empty() { "1".to_string() } else { c } };
    let twilio_enabled = { let v = g("twilio_enabled"); if v.is_empty() { "true".to_string() } else { v } };
    let twilio_ready = !twilio_sid.is_empty() && !twilio_token.is_empty() && (!twilio_from.is_empty() || !twilio_service.is_empty());
    let flag_default = |key: &str| -> bool { let v = g(key); if v.is_empty() { true } else { v != "false" && v != "0" } };
    let auto_guide_enabled = flag_default("automation_guide_enabled");
    let auto_guide_email = flag_default("automation_guide_email");
    let auto_guide_channel = flag_default("automation_guide_channel");
    let auto_guide_sms = flag_default("automation_guide_sms");
    let auto_order_enabled = flag_default("automation_order_enabled");
    let auto_order_sms = flag_default("automation_order_sms");
    json!({
        "brand_name": if g("brand_name").is_empty() { "Luxe Grip".to_string() } else { g("brand_name") },
        "brand_monogram": if g("brand_monogram").is_empty() { "LG".to_string() } else { g("brand_monogram") },
        "brand_tagline": if g("brand_tagline").is_empty() { "CRM".to_string() } else { g("brand_tagline") },
        "allowed_emails": g("allowed_emails"),
        "owner_email": if g("owner_email").is_empty() { "owner@luxegrip.test".to_string() } else { g("owner_email") },
        "dry_run": bool_of(&g("dry_run")),
        "daily_cap": num_or("daily_cap", 80.0) as i64,
        "batch_size": num_or("batch_size", 20.0) as i64,
        "inbox_label": g("inbox_label"),
        "sender_name": g("sender_name"),
        "meta_q4": num_or("meta_q4", 0.0) as i64,
        "default_zip": g("default_zip"),
        "usps_api_key": g("usps_api_key"),
        "meta_app_id": g("meta_app_id"),
        "meta_verify_token": g("meta_verify_token"),
        "meta_app_secret": g("meta_app_secret"),
        "meta_page_id": g("meta_page_id"),
        "meta_page_token": g("meta_page_token"),
        "ig_account_id": g("ig_account_id"),
        "ig_token": g("ig_token"),
        "wa_phone_id": g("wa_phone_id").chars().filter(|c| c.is_ascii_digit()).collect::<String>(),
        "wa_token": g("wa_token"),
        "wa_waba_id": g("wa_waba_id"),
        "wa_es_config_id": g("wa_es_config_id"),
        "wa_coex_status": g("wa_coex_status"),
        "wa_command_phones": g("wa_command_phones"),
        "email_from": email_from,
        "email_from_name": if g("email_from_name").is_empty() { g("sender_name") } else { g("email_from_name") },
        "email_user": if g("email_user").is_empty() { email_from.clone() } else { g("email_user") },
        "email_host": if g("email_host").is_empty() { "smtp.gmail.com".to_string() } else { g("email_host") },
        "email_port": num_or("email_port", 465.0) as i64,
        "email_reply_to": g("email_reply_to"),
        "email_ready": !email_from.is_empty() && !email_pass.trim().is_empty(),
        "email_pass_masked": util::mask_key(&email_pass),
        "email_pass_set": !email_pass.trim().is_empty(),
        "email_updated": g("email_updated"),
        "ship_from_name": if g("ship_from_name").is_empty() { "Luxe Grip".to_string() } else { g("ship_from_name") },
        "ship_from_line1": g("ship_from_line1"),
        "ship_from_city": g("ship_from_city"),
        "ship_from_phone": g("ship_from_phone"),
        "ship_from_email": g("ship_from_email"),
        "ai_provider": provider_key,
        "ai_api_key": g(&format!("ai_key_{}", s.get("ai_provider").map(util::js_string).unwrap_or_else(|| "deepseek".to_string()))),
        "ai_keys": ai_keys_set(&s),
        "ai_keys_masked": ai_keys_masked(&s),
        "ai_keys_updated": ai_keys_updated(&s),
        "ai_routes": ai_routes(&s),
        "qwen_audio_host": g("qwen_audio_host"),
        "qwen_voice": if g("qwen_voice").is_empty() { DEFAULT_VOICE.to_string() } else { g("qwen_voice") },
        "qwen_asr_model": if g("qwen_asr_model").is_empty() { DEFAULT_ASR.to_string() } else { g("qwen_asr_model") },
        "qwen_tts_model": if g("qwen_tts_model").is_empty() { DEFAULT_TTS.to_string() } else { g("qwen_tts_model") },
        "ai_model_fast": g("ai_model_fast"),
        "ai_model_smart": g("ai_model_smart"),
        "twilio_account_sid": twilio_sid,
        "twilio_auth_token_set": !twilio_token.is_empty(),
        "twilio_auth_token_masked": util::mask_key(&twilio_token),
        "twilio_phone_from": twilio_from,
        "twilio_messaging_service_sid": twilio_service,
        "twilio_default_country": twilio_default_country,
        "twilio_enabled": twilio_enabled != "false" && twilio_enabled != "0",
        "twilio_ready": twilio_ready,
        "automation_guide_enabled": auto_guide_enabled,
        "automation_guide_email": auto_guide_email,
        "automation_guide_channel": auto_guide_channel,
        "automation_guide_sms": auto_guide_sms,
        "automation_order_enabled": auto_order_enabled,
        "automation_order_sms": auto_order_sms
    })
}

pub fn quota_status() -> Value {
    let settings = public_settings();
    let cap = util::n(&settings, "daily_cap") as i64;
    let used = emails_sent_today();
    json!({"limit":100,"cap":cap,"used":used,"remaining":(cap-used).max(0),"date":util::today_iso(),"perMessage":50,"dryRun":settings.get("dry_run").and_then(|v| v.as_bool()).unwrap_or(true)})
}

pub fn bootstrap_settings(actor: &crate::users::Actor) -> Value {
    let all = public_settings();
    if actor.is_super || actor.perm("settings") || actor.perm("integrations") { return all; }
    let mut out = Map::new();
    for key in ["brand_name","brand_monogram","brand_tagline","owner_email","dry_run","daily_cap","batch_size","inbox_label","sender_name","meta_q4","default_zip","email_from","email_from_name","email_user","email_ready","ship_from_name","ship_from_line1","ship_from_city","ship_from_phone","ship_from_email","ai_provider","ai_keys","ai_routes","qwen_voice"] {
        if let Some(v) = all.get(key) { out.insert(key.to_string(), v.clone()); }
    }
    Value::Object(out)
}

pub fn brand_seed() -> Value {
    db::read_seed("brand.json", json!({"brand":{"name":"Luxe Grip","monogram":"LG","tagline":"CRM","version":VERSION},"stages":[],"flows":[],"channels":[]}))
}
