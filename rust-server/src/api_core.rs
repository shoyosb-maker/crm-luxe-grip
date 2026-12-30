use crate::config;
use crate::db;
use crate::error::{AppError, AppResult};
use crate::users::{self, Actor, Rule};
use crate::util;
use rusqlite::params;
use serde_json::{json, Map, Value};

pub fn health() -> Value {
    let build = build_marker();
    json!({
        "ok": true, "version": config::VERSION, "build": build, "time": util::now_iso(),
        "counts": {
            "accounts": db::scalar_i64("SELECT COUNT(*) FROM accounts", []),
            "orders": db::scalar_i64("SELECT COUNT(*) FROM custom_orders", []),
            "quotes": db::scalar_i64("SELECT COUNT(*) FROM quotes", []),
            "shipments": db::scalar_i64("SELECT COUNT(*) FROM shipments", [])
        }
    })
}

fn build_marker() -> String {
    let mut marca = 0u128;
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(p) = std::env::var("INDEX_PATH") { candidates.push(p.into()); }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("../../repo/index.html"));
            candidates.push(dir.join("../index.html"));
            candidates.push(dir.join("index.html"));
        }
    }
    candidates.push("/var/www/luxe-grip/index.html".into());
    candidates.push(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../index.html"));
    for p in candidates {
        if let Ok(m) = std::fs::metadata(&p) {
            if let Ok(t) = m.modified() {
                if let Ok(d) = t.duration_since(std::time::UNIX_EPOCH) {
                    marca = marca.max(d.as_millis());
                }
            }
        }
    }
    if marca == 0 { config::VERSION.to_string() } else { marca.to_string() }
}

fn num_i(v: &Value) -> i64 {
    match v { Value::Number(n) => n.as_i64().unwrap_or(0), _ => util::js_string(v).parse::<i64>().unwrap_or(0) }
}

pub fn bootstrap(_payload: &Value, actor: Option<&Actor>) -> AppResult<Value> {
    let settings = actor.map(config::bootstrap_settings).unwrap_or_else(config::public_settings);
    let seed = config::brand_seed();
    let flag = config::env_flag();
    let accounts = db::scalar_i64("SELECT COUNT(*) FROM accounts WHERE is_demo = ?", params![flag]);
    let orders = db::scalar_i64("SELECT COUNT(*) FROM custom_orders WHERE is_demo = ?", params![flag]);
    let quotes = db::scalar_i64("SELECT COUNT(*) FROM quotes WHERE is_demo = ?", params![flag]);
    let shipments = db::scalar_i64("SELECT COUNT(*) FROM shipments WHERE is_demo = ?", params![flag]);
    let public_user = match actor {
        Some(a) => a.public.clone(),
        None => json!({"usuario":"Invitado","nombre":"Invitado","rol":"lectura","permisos":{}}),
    };
    let g = |k: &str| public_user.get(k).cloned().unwrap_or(Value::Null);
    let rol = util::s(&public_user, "rol");
    let rol_label = { let l = util::s(&public_user, "rolLabel"); if l.is_empty() { "Colaborador".to_string() } else { l } };
    let user_nombre = { let n = util::s(&public_user, "nombre"); if n.is_empty() { util::s(&public_user, "usuario") } else { n } };
    let avatar_txt = { let a = util::s(&public_user, "avatar"); if a.is_empty() { "LG".to_string() } else { a } };
    let rol_key = if rol.is_empty() { "lectura".to_string() } else { rol };
    let user_out = json!({
        "id": util::s(&public_user, "id"),
        "usuario": util::s(&public_user, "usuario"),
        "email": util::s(&settings, "owner_email"),
        "nombre": user_nombre,
        "rol": rol_label,
        "rolKey": rol_key,
        "super": public_user.get("super").and_then(|v| v.as_bool()).unwrap_or(false),
        "permisos": g("permisos"),
        "debe_cambiar": public_user.get("debe_cambiar").and_then(|v| v.as_bool()).unwrap_or(false),
        "tema": g("tema"),
        "avatar": avatar_txt
    });
    let brand = seed.get("brand").cloned().unwrap_or(json!({}));
    Ok(json!({
        "ok": true,
        "user": user_out,
        "brand": {
            "name": settings.get("brand_name").cloned().unwrap_or(json!("Luxe Grip")),
            "monogram": settings.get("brand_monogram").cloned().unwrap_or(json!("LG")),
            "tagline": settings.get("brand_tagline").cloned().unwrap_or(json!("CRM")),
            "version": config::VERSION
        },
        "stages": seed.get("stages").cloned().unwrap_or(json!([])),
        "flows": seed.get("flows").cloned().unwrap_or(json!([])),
        "channels": seed.get("channels").cloned().unwrap_or(json!([])),
        "settings": settings,
        "quota": config::quota_status(),
        "triggers": {"queue":0,"sync":0},
        "counts": {"drafts":0,"queue":0,"openDeals":0,"accounts":accounts,"chats":0},
        "server": {"orders":orders,"quotes":quotes,"shipments":shipments,"version":config::VERSION}
    }))
}

pub fn settings_data() -> Value {
    json!({
        "settings": config::public_settings(), "quota": config::quota_status(),
        "triggers": {"queue":0,"sync":0}, "catalogCount":0, "faviconUrl":"", "spreadsheetUrl":"", "spreadsheetId":"", "version": config::VERSION
    })
}

const SETTING_KEYS: &[&str] = &[
    "brand_name","brand_monogram","brand_tagline","allowed_emails","owner_email","dry_run","daily_cap","batch_size",
    "inbox_label","sender_name","meta_q4","default_zip","usps_api_key","meta_app_id","meta_verify_token","meta_app_secret",
    "meta_page_id","meta_page_token","ig_account_id","ig_token","wa_phone_id","wa_token","wa_command_phones","wa_waba_id",
    "wa_es_config_id","wa_coex_status","email_from","email_from_name","email_user","email_host","email_port","email_reply_to",
    "ship_from_name","ship_from_line1","ship_from_city","ship_from_phone","ship_from_email","ai_provider","ai_api_key",
    "ai_key_deepseek","ai_key_openai","ai_key_anthropic","ai_key_kimi","ai_key_qwen","qwen_base_url","qwen_voice_key",
    "qwen_audio_host","qwen_voice","qwen_asr_model","qwen_tts_model","ai_model_fast","ai_model_smart",
    "twilio_account_sid","twilio_phone_from","twilio_messaging_service_sid","twilio_default_country","twilio_enabled",
    "automation_guide_enabled","automation_guide_email","automation_guide_channel","automation_guide_sms",
    "automation_order_enabled","automation_order_sms",
];

pub fn save_settings(payload: &Value) -> AppResult<Value> {
    let p = payload.as_object().cloned().unwrap_or_default();
    let mut saved = 0;
    if p.contains_key("ai_api_key") && p.contains_key("ai_provider") {
        let prov_raw = p.get("ai_provider").map(util::js_string).unwrap_or_default();
        let prov = if ["deepseek","openai","anthropic"].contains(&prov_raw.as_str()) { prov_raw } else { "deepseek".to_string() };
        let slot = config::provider_info(&prov).key_setting;
        db::put_setting(slot, &util::text(util::js_string(p.get("ai_api_key").unwrap_or(&Value::Null)), 300))?;
        saved += 1;
    }
    let twilio_token = p.get("twilio_auth_token").map(|v| util::js_string(v).chars().filter(|c| !c.is_whitespace()).collect::<String>()).unwrap_or_default();
    if !twilio_token.is_empty() {
        db::put_setting("twilio_auth_token", &util::text(twilio_token, 300))?;
        db::put_setting("twilio_updated", &util::now_iso())?;
        saved += 1;
    } else if util::truthy(p.get("twilio_auth_token_clear")) {
        db::execute("DELETE FROM settings WHERE key = ?", params!["twilio_auth_token"])?;
        db::put_setting("twilio_updated", &util::now_iso())?;
        saved += 1;
    }
    let email_pass = p.get("email_pass").map(|v| util::js_string(v).chars().filter(|c| !c.is_whitespace()).collect::<String>()).unwrap_or_default();
    if !email_pass.is_empty() {
        db::put_setting("email_pass", &util::text(email_pass, 300))?;
        db::put_setting("email_updated", &util::now_iso())?;
        saved += 1;
    } else if util::truthy(p.get("email_pass_clear")) {
        db::execute("DELETE FROM settings WHERE key = ?", params!["email_pass"])?;
        db::put_setting("email_updated", &util::now_iso())?;
        saved += 1;
    }
    for (key, value) in &p {
        if key == "ai_api_key" || !SETTING_KEYS.contains(&key.as_str()) { continue; }
        if key == "dry_run" { continue; }
        if key.starts_with("ai_key_") || key == "qwen_voice_key" {
            let nueva = util::text(util::js_string(value), 300);
            if nueva.is_empty() { continue; }
            db::put_setting(key, &nueva)?;
            if key == "qwen_voice_key" { db::put_setting("qwen_voice_key_updated", &util::now_iso())?; }
            else { db::put_setting(&format!("ai_key_updated_{}", &key["ai_key_".len()..]), &util::now_iso())?; }
            saved += 1;
            continue;
        }
        let stored = if key == "daily_cap" || key == "batch_size" || key == "meta_q4" {
            let nv = util::num(Some(value));
            if nv.fract() == 0.0 { format!("{}", nv as i64) } else { nv.to_string() }
        } else if key == "wa_phone_id" {
            util::text(util::js_string(value), 500).chars().filter(|c| c.is_ascii_digit()).collect()
        } else {
            util::text(util::js_string(value), 500)
        };
        db::put_setting(key, &stored)?;
        saved += 1;
    }
    Ok(json!({"ok": true, "saved": saved, "settings": config::public_settings()}))
}

const STATE_KEYS: &[&str] = &[
    "pipelineData","dashboardData","chatsData","inboxData","automationsData","analyticsData","teamData","memberProfiles",
    "audienceData","citySales","globalSearch","integrationsData","catalog","chatThreads",
];
fn state_rule(key: &str) -> Option<Rule> {
    match key {
        "pipelineData" => Some(Rule::All(&["pipeline"])),
        "dashboardData" => Some(Rule::All(&["dashboard"])),
        "chatsData" | "chatThreads" | "audienceData" => Some(Rule::All(&["chats"])),
        "inboxData" => Some(Rule::All(&["inbox"])),
        "automationsData" => Some(Rule::All(&["automations"])),
        "analyticsData" | "teamData" | "memberProfiles" | "citySales" => Some(Rule::All(&["analytics"])),
        "integrationsData" => Some(Rule::All(&["integrations"])),
        "catalog" => Some(Rule::All(&["inventory"])),
        _ => None,
    }
}
pub fn can_state_key(actor: &Actor, key: &str) -> bool { actor.can(state_rule(key)) }
pub fn can_edit_state_key(actor: &Actor, key: &str) -> bool { actor.can(state_rule(key)) && actor.can(Some(Rule::All(&["edit"]))) }

pub fn states_data(actor: &Actor) -> AppResult<Value> {
    let rows = db::query_all("SELECT key, value FROM app_state", [])?;
    let mut sections = Map::new();
    for row in rows {
        let key = util::s(&row, "key");
        if !can_state_key(actor, &key) { continue; }
        if let Ok(v) = serde_json::from_str::<Value>(&util::s(&row, "value")) { sections.insert(key, v); }
    }
    Ok(json!({"sections": sections}))
}

pub fn save_state(payload: &Value, actor: &Actor) -> AppResult<Value> {
    let key = util::s(payload, "key");
    if !STATE_KEYS.contains(&key.as_str()) { return Err(AppError::bad("Sección no válida")); }
    if !can_edit_state_key(actor, &key) { return Err(AppError::forbidden("No tienes permiso para guardar esta sección")); }
    let value = payload.get("value").cloned().unwrap_or(Value::Null);
    if value.is_null() { return Err(AppError::bad("La sección está vacía")); }
    let json_text = value.to_string();
    if json_text.len() > 2 * 1024 * 1024 { return Err(AppError::bad("La sección supera el tamaño permitido")); }
    db::execute("INSERT INTO app_state (key, value, updated_at) VALUES (?, ?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at", params![key, json_text.clone(), util::now_iso()])?;
    Ok(json!({"ok": true, "key": key, "bytes": json_text.len()}))
}

const DEMO_STATE_KEYS: &[&str] = STATE_KEYS;
pub fn set_operation_mode(payload: &Value) -> AppResult<Value> {
    let mode = util::s(payload, "mode").trim().to_string();
    if mode != "real" && mode != "simulacion" { return Err(AppError::bad("Modo no válido")); }
    let real = mode == "real";
    db::put_setting("dry_run", if real { "false" } else { "true" })?;
    let mut purged = 0usize;
    if real {
        for key in DEMO_STATE_KEYS { purged += db::execute("DELETE FROM app_state WHERE key = ?", params![key])?; }
    }
    Ok(json!({"ok": true, "mode": mode, "purged": purged, "settings": config::public_settings()}))
}

pub fn correo_contacto_publico() -> String {
    let s = config::raw_settings();
    let mut correo = config::raw_str(&s, "email_from");
    if correo.trim().is_empty() { correo = config::raw_str(&s, "owner_email"); }
    let correo = correo.trim().to_string();
    let valid = correo.split_once('@').map(|(a,b)| !a.is_empty() && b.contains('.') && !b.contains(char::is_whitespace)).unwrap_or(false);
    if valid { correo } else { "shoyosb@gmail.com".to_string() }
}

pub fn clear_data() -> AppResult<Value> {
    let rows = db::query_all("SELECT * FROM order_files", [])?;
    for row in rows {
        let p = db::files_dir().join(format!("{}.{}", util::s(&row, "id"), util::s(&row, "ext")));
        let _ = std::fs::remove_file(p);
    }
    db::execute_batch("DELETE FROM order_files; DELETE FROM quote_items; DELETE FROM quotes; DELETE FROM shipment_events; DELETE FROM shipments; DELETE FROM order_payments; DELETE FROM custom_orders;")?;
    Ok(json!({"ok": true}))
}

// -------------------------- Usuarios -------------------------------------
pub fn users_data(actor: &Actor) -> Value {
    let list = users::list_users();
    let activos = list.iter().filter(|u| u.get("activo").and_then(|v| v.as_bool()).unwrap_or(false)).count();
    let sections: Vec<Value> = users::SECTIONS.iter().map(|(k,l,i)| json!({"key":k,"label":l,"icon":i})).collect();
    let actions: Vec<Value> = users::ACTIONS.iter().map(|(k,l,i)| json!({"key":k,"label":l,"icon":i})).collect();
    json!({"ok": true, "me": actor.id, "users": list, "roles": users::roles_catalog(), "sections": sections, "actions": actions, "total": list.len(), "activos": activos})
}
pub fn user_theme(actor: &Actor) -> Value {
    json!({"ok": true, "tema": actor.public.get("tema").cloned().unwrap_or(json!({})), "fuentes": users::theme_fonts_keys(), "porDefecto": users::theme_default()})
}
pub fn save_user_theme(payload: &Value, actor: &Actor) -> AppResult<Value> {
    let input = payload.get("tema").unwrap_or(payload);
    let res = users::save_theme(&actor.id, input)?;
    Ok(json!({"ok": true, "tema": res.get("tema").cloned().unwrap_or(json!({}))}))
}
pub fn save_user_avatar(payload: &Value, actor: &Actor) -> AppResult<Value> {
    let target = { let t = util::s(payload, "userId"); if t.is_empty() { actor.id.clone() } else { t } };
    if target != actor.id && !actor.is_super { return Err(AppError::forbidden("Solo puedes cambiar tu propia foto de perfil")); }
    let user = users::save_avatar(&target, payload.get("avatar").unwrap_or(&Value::Null))?;
    Ok(json!({"ok": true, "user": user}))
}

pub async fn dispatch(method: &str, payload: &Value, actor: Option<&Actor>) -> Option<AppResult<Value>> {
    match method {
        "health" => Some(Ok(health())),
        "bootstrap" => Some(bootstrap(payload, actor)),
        "settingsData" => Some(Ok(settings_data())),
        "saveSettings" => Some(save_settings(payload)),
        "statesData" => Some(actor.ok_or_else(|| AppError::unauthorized("Sesión no válida")).and_then(states_data)),
        "saveState" => Some(actor.ok_or_else(|| AppError::unauthorized("Sesión no válida")).and_then(|a| save_state(payload, a))),
        "setOperationMode" => Some(set_operation_mode(payload)),
        "clearData" => Some(clear_data()),
        "correoContactoPublico" => Some(Ok(json!(correo_contacto_publico()))),
        "usersData" => Some(actor.ok_or_else(|| AppError::unauthorized("Sesión no válida")).map(users_data)),
        "createUser" => Some(users::create_user(payload)),
        "updateUser" => Some(actor.ok_or_else(|| AppError::unauthorized("Sesión no válida")).and_then(|a| users::update_user(payload, a))),
        "deleteUser" => Some(actor.ok_or_else(|| AppError::unauthorized("Sesión no válida")).and_then(|a| users::delete_user(payload, a))),
        "resetUserPassword" => Some(users::reset_user_password(payload)),
        "changePassword" => Some(actor.ok_or_else(|| AppError::unauthorized("Sesión no válida")).and_then(|a| users::change_password(payload, a))),
        "userTheme" => Some(actor.ok_or_else(|| AppError::unauthorized("Sesión no válida")).map(user_theme)),
        "saveUserTheme" => Some(actor.ok_or_else(|| AppError::unauthorized("Sesión no válida")).and_then(|a| save_user_theme(payload, a))),
        "saveUserAvatar" => Some(actor.ok_or_else(|| AppError::unauthorized("Sesión no válida")).and_then(|a| save_user_avatar(payload, a))),
        _ => None,
    }
}
