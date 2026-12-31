use crate::auth;
use crate::db;
use crate::error::{AppError, AppResult};
use crate::util;
use base64::Engine;
use rand::RngCore;
use rusqlite::params;
use serde_json::{json, Map, Value};

pub const SECTIONS: &[(&str, &str, &str)] = &[
    ("dashboard", "Centro de mando", "space_dashboard"),
    ("pipeline", "Pipeline", "view_kanban"),
    ("timeline", "Cronograma", "calendar_month"),
    ("account", "Cuentas 360°", "domain"),
    ("quotes", "Cotizaciones", "receipt_long"),
    ("inventory", "Pedidos", "inventory_2"),
    ("inbox", "Bandeja IA", "mark_email_unread"),
    ("chats", "Conversaciones", "forum"),
    ("automations", "Automatizaciones", "bolt"),
    ("analytics", "Equipo y metas", "leaderboard"),
    ("warehouse", "Bodega", "warehouse"),
    ("reports", "Informes", "summarize"),
    ("imports", "Importar", "upload_file"),
    ("ia", "IA", "auto_awesome"),
    ("integrations", "Integraciones", "hub"),
    ("settings", "Ajustes", "settings"),
];
pub const ACTIONS: &[(&str, &str, &str)] = &[
    ("edit", "Crear y editar registros", "edit"),
    ("ai", "Usar el asistente de IA", "auto_awesome"),
    ("email", "Enviar correos", "mail"),
    ("delete", "Eliminar registros", "delete"),
    ("data", "Exportar, limpiar datos y cambiar modo", "database"),
];
pub fn all_keys() -> Vec<&'static str> {
    SECTIONS.iter().map(|x| x.0).chain(ACTIONS.iter().map(|x| x.0)).collect()
}

const THEME_COLOR_KEYS: &[&str] = &["acento", "acento2", "acento3", "esfera", "riel", "fondo", "tarjeta", "texto", "chatSurface", "chatOutgoing", "chatIncoming"];
const THEME_FONTS: &[(&str, &str)] = &[
    ("instrument", "'Instrument Sans', system-ui, sans-serif"),
    ("inter", "'Inter', system-ui, sans-serif"),
    ("dmsans", "'DM Sans', system-ui, sans-serif"),
    ("sora", "'Sora', system-ui, sans-serif"),
    ("manrope", "'Manrope', system-ui, sans-serif"),
    ("plex", "'IBM Plex Sans', system-ui, sans-serif"),
    ("grotesk", "'Space Grotesk', system-ui, sans-serif"),
    ("system", "system-ui, -apple-system, Segoe UI, sans-serif"),
];
pub fn theme_default() -> Value {
    json!({"acento":"#FFC174","acento2":"#5DE6FF","acento3":"#56E5A9","esfera":"#9DE4FF","riel":"#11151D","fondo":"#10131A","tarjeta":"#1B1E25","chatSurface":"#42494F","chatOutgoing":"#1677FF","chatIncoming":"#E1E5EA","tipografia":"instrument","radio":22,"fondoModo":"video","fondoColor":"#10131A"})
}

pub fn role_permissions(key: &str) -> Vec<&'static str> {
    match key {
        "super" | "admin" => all_keys(),
        "ventas" => vec!["dashboard", "pipeline", "timeline", "account", "quotes", "chats", "inbox", "analytics", "reports", "ia", "edit", "ai", "email"],
        "operaciones" => vec!["dashboard", "timeline", "inventory", "quotes", "analytics", "warehouse", "reports", "imports", "ia", "edit", "delete"],
        "lectura" => vec!["dashboard", "pipeline", "timeline", "account", "quotes", "inventory", "analytics", "reports"],
        _ => vec![],
    }
}
pub fn role_label(key: &str) -> &'static str {
    match key {
        "super" => "Super usuario",
        "admin" => "Administrador",
        "ventas" => "Ventas",
        "operaciones" => "Operaciones",
        "lectura" => "Solo lectura",
        _ => "Personalizado",
    }
}
fn role_description(key: &str) -> &'static str {
    match key {
        "super" => "Acceso total, incluida la gestión de usuarios.",
        "admin" => "Todo el CRM salvo la gestión de usuarios.",
        "ventas" => "Pipeline, cuentas, cotizaciones, conversaciones y correo.",
        "operaciones" => "Pedidos, envíos, bodega, importación, informes y cronograma.",
        "lectura" => "Consulta de las pantallas principales, sin cambios ni envíos.",
        _ => "",
    }
}
pub fn theme_fonts_keys() -> Vec<&'static str> { THEME_FONTS.iter().map(|(k, _)| *k).collect() }
pub fn roles_catalog() -> Value {
    let keys = ["super", "admin", "ventas", "operaciones", "lectura"];
    Value::Array(keys.iter().map(|k| json!({
        "key": k, "label": role_label(k), "description": role_description(k),
        "permisos": permissions_object(&role_permissions(k))
    })).collect())
}

pub fn permissions_object(keys: &[&str]) -> Value {
    let mut map = Map::new();
    for key in all_keys() {
        if keys.contains(&key) { map.insert(key.to_string(), Value::Bool(true)); }
    }
    Value::Object(map)
}
pub fn parse_permissions(raw: &Value) -> Value {
    let parsed: Value = match raw {
        Value::String(t) => serde_json::from_str(t).unwrap_or(json!({})),
        other => other.clone(),
    };
    let mut keys = Vec::new();
    for key in all_keys() {
        let ok = match &parsed {
            Value::Object(map) => map.get(key).map(|v| v.as_bool().unwrap_or(false)).unwrap_or(false),
            Value::Array(list) => list.iter().any(|v| v.as_str() == Some(key)),
            _ => false,
        };
        if ok { keys.push(key); }
    }
    permissions_object(&keys)
}

pub fn hash_password(password: &str) -> String {
    let mut salt = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut salt);
    let params = scrypt::Params::new(14, 8, 1, 64).expect("scrypt params");
    let mut out = [0u8; 64];
    scrypt::scrypt(password.as_bytes(), &salt, &params, &mut out).expect("scrypt");
    format!("s1${}${}", util::b64url(&salt), util::b64url(&out))
}
pub fn verify_password(stored: &str, password: &str) -> bool {
    let parts: Vec<&str> = stored.split('$').collect();
    if parts.len() != 3 || parts[0] != "s1" { return false; }
    let decode = |t: &str| -> Option<Vec<u8>> {
        base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(t).ok()
    };
    let Some(salt) = decode(parts[1]) else { return false; };
    let Some(expected) = decode(parts[2]) else { return false; };
    let Ok(params) = scrypt::Params::new(14, 8, 1, expected.len()) else { return false; };
    let mut actual = vec![0u8; expected.len()];
    if scrypt::scrypt(password.as_bytes(), &salt, &params, &mut actual).is_err() { return false; }
    let mut diff = 0u8;
    for (a, b) in expected.iter().zip(actual.iter()) { diff |= a ^ b; }
    diff == 0
}

fn normalize_username(v: &str) -> String { v.trim().to_lowercase() }
fn assert_username(v: &str) -> AppResult<String> {
    let u = normalize_username(v);
    if u.chars().count() < 3 { return Err(AppError::bad("El usuario debe tener al menos 3 caracteres")); }
    if u.chars().count() > 64 { return Err(AppError::bad("El usuario no puede superar 64 caracteres")); }
    let mut chars = u.chars();
    let first_ok = chars.next().map(|c| c.is_ascii_lowercase() || c.is_ascii_digit()).unwrap_or(false);
    let rest_ok = u.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '@' | '-'));
    if !first_ok || !rest_ok { return Err(AppError::bad("El usuario solo admite letras, números, punto, guion y guion bajo (no válido)")); }
    Ok(u)
}
fn assert_password(v: &str) -> AppResult<String> {
    if v.chars().count() < 6 { return Err(AppError::bad("La contraseña debe tener al menos 6 caracteres")); }
    if v.chars().count() > 200 { return Err(AppError::bad("La contraseña es demasiado larga")); }
    Ok(v.to_string())
}
fn assert_name(v: &str) -> AppResult<String> {
    let n = v.trim();
    if n.chars().count() < 2 { return Err(AppError::bad("Escribe el nombre de la persona")); }
    if n.chars().count() > 80 { return Err(AppError::bad("El nombre no puede superar 80 caracteres")); }
    Ok(n.to_string())
}

pub fn row_by_id(id: &str) -> Option<Value> { db::query_one("SELECT * FROM users WHERE id = ?", params![id]).ok().flatten() }
fn row_by_username(usuario: &str) -> Option<Value> {
    db::query_one("SELECT * FROM users WHERE usuario = ? COLLATE NOCASE", params![normalize_username(usuario)]).ok().flatten()
}
fn initials_of(name: &str) -> String {
    let parts: Vec<&str> = name.split_whitespace().collect();
    if parts.is_empty() { return "LG".to_string(); }
    if parts.len() == 1 { return parts[0].chars().take(2).collect::<String>().to_uppercase(); }
    let a = parts[0].chars().next().unwrap_or('L');
    let b = parts[parts.len() - 1].chars().next().unwrap_or('G');
    format!("{a}{b}").to_uppercase()
}

fn hex_color(v: &Value) -> String {
    let s = util::js_string(v).trim().to_string();
    if s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit()) { s.to_uppercase() } else { String::new() }
}
pub fn normalize_theme(input: &Value, base: &Value) -> Value {
    let mut out: Map<String, Value> = base.as_object().cloned().unwrap_or_default();
    if let Some(obj) = input.as_object() {
        for key in THEME_COLOR_KEYS {
            if let Some(v) = obj.get(*key) {
                let color = hex_color(v);
                if !color.is_empty() { out.insert((*key).to_string(), Value::String(color)); }
            }
        }
        if let Some(font) = obj.get("tipografia") {
            let font = util::js_string(font);
            if THEME_FONTS.iter().any(|(k, _)| *k == font) { out.insert("tipografia".to_string(), Value::String(font)); }
        }
        if let Some(r) = obj.get("radio") {
            if let Some(n) = r.as_f64().or_else(|| util::js_string(r).parse::<f64>().ok()) {
                if n.is_finite() { out.insert("radio".to_string(), json!(n.round().clamp(0.0, 28.0) as i64)); }
            }
        }
        if let Some(m) = obj.get("fondoModo") {
            let m = util::js_string(m).trim().to_lowercase();
            if ["video", "imagen", "color"].contains(&m.as_str()) { out.insert("fondoModo".to_string(), Value::String(m)); }
        }
        if let Some(c) = obj.get("fondoColor") {
            let color = hex_color(c);
            if !color.is_empty() { out.insert("fondoColor".to_string(), Value::String(color)); }
        }
    }
    Value::Object(out)
}
pub fn parse_theme(value: &Value) -> Value {
    let text = util::js_string(value);
    if text.is_empty() { return json!({}); }
    match serde_json::from_str::<Value>(&text) {
        Ok(v) if v.is_object() => normalize_theme(&v, &json!({})),
        _ => json!({}),
    }
}

pub fn to_public(row: &Value) -> Value {
    let rol = { let r = util::s(row, "rol"); if r.is_empty() { "lectura".to_string() } else { r } };
    let super_user = rol == "super";
    let permisos = if super_user { permissions_object(&all_keys()) } else { parse_permissions(row.get("permisos").unwrap_or(&Value::Null)) };
    let avatar_raw = util::s(row, "avatar");
    let avatar = if avatar_raw.is_empty() { initials_of(&format!("{} {}", util::s(row, "nombre"), util::s(row, "usuario"))) } else {
        let id = util::s(row, "id");
        let updated = util::s(row, "actualizado");
        format!("/api/avatars/{}?v={}", urlencoding(&id), urlencoding(&updated))
    };
    json!({
        "id": util::s(row,"id"), "usuario": util::s(row,"usuario"), "nombre": util::s(row,"nombre"),
        "email": util::s(row,"email"), "rol": rol, "rolLabel": role_label(&rol), "super": super_user,
        "activo": util::truthy(row.get("activo")), "permisos": permisos,
        "debe_cambiar": util::truthy(row.get("debe_cambiar")), "tema": parse_theme(row.get("tema").unwrap_or(&Value::Null)),
        "creado": util::s(row,"creado"), "actualizado": util::s(row,"actualizado"), "ultimo_acceso": util::s(row,"ultimo_acceso"),
        "avatar": avatar
    })
}
fn urlencoding(v: &str) -> String {
    use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
    utf8_percent_encode(v, NON_ALPHANUMERIC).to_string()
}

#[derive(Clone, Debug)]
pub struct Actor {
    pub id: String,
    pub usuario: String,
    pub nombre: String,
    pub rol: String,
    pub is_super: bool,
    pub permisos: Value,
    pub public: Value,
}
impl Actor {
    pub fn from_public(v: &Value) -> Self {
        Self {
            id: util::s(v, "id"), usuario: util::s(v, "usuario"), nombre: util::s(v, "nombre"),
            rol: util::s(v, "rol"), is_super: v.get("super").and_then(|x| x.as_bool()).unwrap_or(false),
            permisos: v.get("permisos").cloned().unwrap_or(json!({})), public: v.clone(),
        }
    }
    pub fn perm(&self, key: &str) -> bool {
        self.permisos.get(key).and_then(|v| v.as_bool()).unwrap_or(false)
    }
    pub fn can(&self, rule: Option<Rule>) -> bool {
        if self.is_super { return true; }
        match rule {
            None => true,
            Some(Rule::All(keys)) => keys.iter().all(|k| self.perm(k)),
            Some(Rule::Any(keys)) => keys.iter().any(|k| self.perm(k)),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Rule { All(&'static [&'static str]), Any(&'static [&'static str]) }

pub fn session_actor(token_user: &Value) -> Option<Actor> {
    let id = token_user.get("u").and_then(|v| v.as_str()).unwrap_or("");
    let row = row_by_id(id)?;
    if !util::truthy(row.get("activo")) { return None; }
    Some(Actor::from_public(&to_public(&row)))
}

pub fn list_users() -> Vec<Value> {
    db::query_all("SELECT * FROM users ORDER BY rol = 'super' DESC, nombre COLLATE NOCASE", []).unwrap_or_default().iter().map(to_public).collect()
}
pub fn roles_public() -> Value { roles_catalog() }
pub fn find_by_id(id: &str) -> Option<Value> { row_by_id(id) }
pub fn find_by_username(u: &str) -> Option<Value> { row_by_username(u) }

pub fn authenticate(usuario: &str, password: &str) -> Option<Value> {
    let Some(row) = row_by_username(usuario) else {
        // Mantiene un costo similar para usuarios inexistentes.
        let _ = verify_password("s1$AAAAAAAAAAAAAAAAAAAAAA$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA", password);
        return None;
    };
    if !verify_password(&util::s(&row, "password_hash"), password) { return None; }
    if !util::truthy(row.get("activo")) { return None; }
    Some(row)
}
pub fn touch_last_access(id: &str) { let _ = db::execute("UPDATE users SET ultimo_acceso = ? WHERE id = ?", params![util::now_iso(), id]); }

pub fn using_default_password() -> bool {
    if std::env::var("ADMIN_PASSWORD").map(|v| !v.is_empty()).unwrap_or(false) { return false; }
    let user = std::env::var("ADMIN_USER").unwrap_or_else(|_| "admin".to_string());
    row_by_username(&user).map(|r| util::truthy(r.get("debe_cambiar"))).unwrap_or(false)
}

fn count_active_supers(excluding: &str) -> i64 {
    if excluding.is_empty() { db::scalar_i64("SELECT COUNT(*) FROM users WHERE rol = 'super' AND activo = 1", []) }
    else { db::scalar_i64("SELECT COUNT(*) FROM users WHERE rol = 'super' AND activo = 1 AND id <> ?", params![excluding]) }
}
fn assert_can_lose_super(row: &Value, next_rol: &str, next_activo: bool) -> AppResult<()> {
    let stays = next_rol == "super" && next_activo;
    if util::s(row, "rol") == "super" && !stays && count_active_supers(&util::s(row, "id")) == 0 {
        return Err(AppError::bad("Debe quedar al menos un super usuario activo"));
    }
    Ok(())
}

pub fn create_user(payload: &Value) -> AppResult<Value> {
    let u_raw = if util::s(payload, "usuario").is_empty() { util::s(payload, "username") } else { util::s(payload, "usuario") };
    let usuario = assert_username(&u_raw)?;
    let nombre_raw = if util::s(payload, "nombre").is_empty() { util::s(payload, "name") } else { util::s(payload, "nombre") };
    let nombre = assert_name(&nombre_raw)?;
    let password = assert_password(&util::s(payload, "password"))?;
    let rol_raw = util::s(payload, "rol");
    let rol = if ["super", "admin", "ventas", "operaciones", "lectura"].contains(&rol_raw.as_str()) { rol_raw } else { "lectura".to_string() };
    let permisos = if payload.get("permisos").is_none() { permissions_object(&role_permissions(&rol)) } else { parse_permissions(payload.get("permisos").unwrap_or(&Value::Null)) };
    if row_by_username(&usuario).is_some() { return Err(AppError::bad("Ya existe ese usuario")); }
    let now = util::now_iso();
    let id = format!("USR-{}{:02}", format!("{:X}", util::now_ms()).chars().rev().take(8).collect::<String>().chars().rev().collect::<String>(), (util::now_ms() % 89) + 10);
    let activo = if matches!(payload.get("activo"), Some(Value::Bool(false))) || util::s(payload, "activo") == "false" { 0 } else { 1 };
    let debe = util::truthy(payload.get("debe_cambiar")) as i64;
    db::execute("INSERT INTO users (id, usuario, nombre, email, rol, password_hash, activo, permisos, debe_cambiar, creado, actualizado, ultimo_acceso) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, '')", params![id, usuario, nombre, util::text(util::s(payload, "email"), 160), rol, hash_password(&password), activo, permisos.to_string(), debe, now, now])?;
    Ok(json!({"ok": true, "user": to_public(&row_by_id(&id).unwrap_or(Value::Null))}))
}

pub fn update_user(payload: &Value, actor: &Actor) -> AppResult<Value> {
    let row = row_by_id(&util::s(payload, "id")).ok_or_else(|| AppError::bad("Usuario no encontrado"))?;
    let usuario = if payload.get("usuario").is_none() { util::s(&row, "usuario") } else { assert_username(&util::s(payload, "usuario"))? };
    let nombre = if payload.get("nombre").is_none() { util::s(&row, "nombre") } else { assert_name(&util::s(payload, "nombre"))? };
    let rol_in = util::s(payload, "rol");
    let rol = if payload.get("rol").is_none() || !["super", "admin", "ventas", "operaciones", "lectura"].contains(&rol_in.as_str()) { util::s(&row, "rol") } else { rol_in };
    let activo = match payload.get("activo") {
        None => util::truthy(row.get("activo")),
        Some(Value::Bool(b)) => *b,
        Some(Value::String(_)) => util::s(payload, "activo") != "false",
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0) != 0.0,
        _ => true,
    };
    if util::s(&row, "rol") == "super" && rol != "super" && util::s(payload, "id") == actor.id {
        return Err(AppError::bad("No puedes quitarte el rol de super usuario"));
    }
    assert_can_lose_super(&row, &rol, activo)?;
    if usuario != util::s(&row, "usuario") {
        if let Some(other) = row_by_username(&usuario) { if util::s(&other, "id") != util::s(&row, "id") { return Err(AppError::bad("Ya existe ese usuario")); } }
    }
    let permisos = if payload.get("permisos").is_some() { parse_permissions(payload.get("permisos").unwrap()) }
        else if rol != util::s(&row, "rol") { permissions_object(&role_permissions(&rol)) }
        else { parse_permissions(row.get("permisos").unwrap_or(&Value::Null)) };
    let email = if payload.get("email").is_none() { util::s(&row, "email") } else { util::text(util::s(payload, "email"), 160) };
    db::execute("UPDATE users SET usuario = ?, nombre = ?, email = ?, rol = ?, activo = ?, permisos = ?, actualizado = ? WHERE id = ?", params![usuario, nombre, email, rol, activo as i64, permisos.to_string(), util::now_iso(), util::s(&row, "id")])?;
    Ok(json!({"ok": true, "user": to_public(&row_by_id(&util::s(&row, "id")).unwrap_or(Value::Null))}))
}

pub fn delete_user(payload: &Value, actor: &Actor) -> AppResult<Value> {
    let row = row_by_id(&util::s(payload, "id")).ok_or_else(|| AppError::bad("Usuario no encontrado"))?;
    if util::s(&row, "id") == actor.id { return Err(AppError::bad("No puedes eliminar tu propio usuario")); }
    if util::s(&row, "rol") == "super" && count_active_supers(&util::s(&row, "id")) == 0 { return Err(AppError::bad("Debe quedar al menos un super usuario activo")); }
    db::execute("DELETE FROM users WHERE id = ?", params![util::s(&row, "id")])?;
    Ok(json!({"ok": true, "eliminado": util::s(&row, "usuario")}))
}

pub fn reset_user_password(payload: &Value) -> AppResult<Value> {
    let row = row_by_id(&util::s(payload, "id")).ok_or_else(|| AppError::bad("Usuario no encontrado"))?;
    let password = assert_password(&util::s(payload, "password"))?;
    db::execute("UPDATE users SET password_hash = ?, debe_cambiar = 1, actualizado = ? WHERE id = ?", params![hash_password(&password), util::now_iso(), util::s(&row, "id")])?;
    Ok(json!({"ok": true, "user": to_public(&row_by_id(&util::s(&row, "id")).unwrap_or(Value::Null))}))
}

pub fn change_password(payload: &Value, actor: &Actor) -> AppResult<Value> {
    let row = row_by_id(&actor.id).ok_or_else(|| AppError::bad("Usuario no encontrado"))?;
    let current = if util::s(payload, "currentPassword").is_empty() { util::s(payload, "actual") } else { util::s(payload, "currentPassword") };
    if !verify_password(&util::s(&row, "password_hash"), &current) { return Err(AppError::bad("La contraseña actual no es correcta")); }
    let pwd = if util::s(payload, "password").is_empty() { util::s(payload, "nueva") } else { util::s(payload, "password") };
    let password = assert_password(&pwd)?;
    db::execute("UPDATE users SET password_hash = ?, debe_cambiar = 0, actualizado = ? WHERE id = ?", params![hash_password(&password), util::now_iso(), util::s(&row, "id")])?;
    Ok(json!({"ok": true, "user": to_public(&row_by_id(&util::s(&row, "id")).unwrap_or(Value::Null))}))
}

pub fn save_theme(user_id: &str, payload: &Value) -> AppResult<Value> {
    let row = row_by_id(user_id).ok_or_else(|| AppError::bad("Usuario no encontrado"))?;
    let actual = parse_theme(row.get("tema").unwrap_or(&Value::Null));
    let base = if actual.as_object().map(|o| o.is_empty()).unwrap_or(true) { theme_default() } else { actual };
    let next = normalize_theme(payload, &base);
    db::execute("UPDATE users SET tema = ?, actualizado = ? WHERE id = ?", params![next.to_string(), util::now_iso(), user_id])?;
    Ok(json!({"ok": true, "tema": next}))
}

pub fn save_avatar(user_id: &str, value: &Value) -> AppResult<Value> {
    let _row = row_by_id(user_id).ok_or_else(|| AppError::bad("Usuario no encontrado"))?;
    let avatar = validate_avatar(value)?;
    db::execute("UPDATE users SET avatar = ?, actualizado = ? WHERE id = ?", params![avatar, util::now_iso(), user_id])?;
    Ok(to_public(&row_by_id(user_id).unwrap_or(Value::Null)))
}

fn validate_avatar(value: &Value) -> AppResult<String> {
    let text = match value {
        Value::Null => return Ok(String::new()),
        Value::String(t) => t.clone(),
        _ => return Err(AppError::bad("La foto de perfil no tiene un formato válido")),
    };
    if text.is_empty() { return Ok(text); }
    let prefix = "data:image/jpeg;base64,";
    if !text.starts_with(prefix) { return Err(AppError::bad("La foto de perfil debe ser una imagen JPG válida")); }
    let data = &text[prefix.len()..];
    let clean = data.chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '/' || c == '=');
    if !clean { return Err(AppError::bad("La foto de perfil debe ser una imagen JPG válida")); }
    let bytes = util::b64decode(data)?;
    if bytes.len() < 4 || bytes.len() > 350 * 1024 || bytes[0] != 0xff || bytes[1] != 0xd8 || bytes[bytes.len()-2] != 0xff || bytes[bytes.len()-1] != 0xd9 {
        return Err(AppError::bad("La foto JPG está dañada o supera el límite de 350 KB"));
    }
    Ok(text)
}
pub fn get_avatar(user_id: &str) -> Option<Vec<u8>> {
    let row = row_by_id(user_id)?;
    let raw = util::s(&row, "avatar");
    let idx = raw.find(',')?;
    util::b64decode(&raw[idx + 1..]).ok()
}

pub fn ensure_seed_user() {
    if db::scalar_i64("SELECT COUNT(*) FROM users", []) == 0 {
        let usuario = normalize_username(&std::env::var("ADMIN_USER").unwrap_or_else(|_| "admin".to_string()));
        let admin_pwd = std::env::var("ADMIN_PASSWORD").unwrap_or_default();
        let password = if admin_pwd.is_empty() { "123".to_string() } else { admin_pwd.clone() };
        let now = util::now_iso();
        let id = format!("USR-{}01", format!("{:X}", util::now_ms()).to_uppercase());
        let debe = if admin_pwd.is_empty() { 1 } else { 0 };
        let _ = db::execute("INSERT INTO users (id, usuario, nombre, rol, password_hash, activo, permisos, debe_cambiar, creado, actualizado, ultimo_acceso) VALUES (?, ?, 'Administrador', 'super', ?, 1, ?, ?, ?, ?, '')", params![id, usuario, hash_password(&password), permissions_object(&all_keys()).to_string(), debe, now, now]);
        println!("Usuario super creado: {}", usuario);
    }
    if std::env::var("ADMIN_RESET").unwrap_or_default() == "1" {
        if let Ok(password) = std::env::var("ADMIN_PASSWORD") {
            if !password.is_empty() {
                let usuario = normalize_username(&std::env::var("ADMIN_USER").unwrap_or_else(|_| "admin".to_string()));
                let now = util::now_iso();
                if let Some(row) = row_by_username(&usuario) {
                    let _ = db::execute("UPDATE users SET password_hash = ?, debe_cambiar = 0, activo = 1, actualizado = ? WHERE id = ?", params![hash_password(&password), now, util::s(&row, "id")]);
                    println!("Contraseña del super usuario restablecida por ADMIN_RESET");
                } else {
                    let id = format!("USR-{}02", format!("{:X}", util::now_ms()).to_uppercase());
                    let _ = db::execute("INSERT INTO users (id, usuario, nombre, rol, password_hash, activo, permisos, debe_cambiar, creado, actualizado, ultimo_acceso) VALUES (?, ?, 'Administrador', 'super', ?, 1, ?, 0, ?, ?, '')", params![id, usuario, hash_password(&password), permissions_object(&all_keys()).to_string(), now, now]);
                }
            }
        }
    }
}

pub const SUPER_METHODS: &[&str] = &["usersData", "createUser", "updateUser", "deleteUser", "resetUserPassword"];

use Rule::{All, Any};

pub fn method_rule(method: &str) -> Option<Option<Rule>> {
    let all = |k: &'static [&'static str]| Some(Some(All(k)));
    let any = |k: &'static [&'static str]| Some(Some(Any(k)));
    let open = Some(None);
    match method {
        "inventoryData" | "customOrderDetail" | "customOrderOptions" => all(&["inventory"]),
        "createCustomOrder" | "updateCustomOrder" | "updateOrdersState" | "uploadOrderFile" | "createShipment" | "updateShipmentState" | "reprintShipment" | "saveShipmentCosts" => all(&["inventory", "edit"]),
        "deleteCustomOrder" | "deleteOrderFile" | "annulShipment" => all(&["inventory", "delete"]),
        "shipmentData" => all(&["inventory"]),
        "warehousesData" => any(&["warehouse", "inventory", "settings"]),
        "saveWarehouse" | "saveLocation" => all(&["warehouse", "edit"]),
        "deleteLocation" => all(&["warehouse", "delete"]),
        "reportsData" => any(&["reports", "analytics"]),
        "auditData" => any(&["settings", "reports"]),
        "csvTemplate" | "csvPreview" => all(&["imports"]),
        "csvCommit" => all(&["imports", "edit"]),
        "emailTemplatesData" | "emailEventsData" => any(&["settings", "integrations"]),
        "saveEmailTemplate" => any(&["settings", "integrations", "edit"]),
        "uspsConfigData" => any(&["integrations", "settings"]),
        "uspsSaveConfig" => any(&["integrations", "settings", "edit"]),
        "refreshTracking" | "uspsMonitor" => all(&["inventory", "edit"]),
        "trackingDashboard" => any(&["inventory", "integrations"]),
        "saveAccountAddress" => all(&["account", "edit"]),
        "deleteAccountAddress" => all(&["account", "delete"]),
        "requestPasswordReset" | "resetPassword" => open,
        "convertProspect" | "loseProspect" | "moveCustomerPipeline" | "updateCustomerPipeline" => all(&["pipeline", "edit"]),
        "customersPipelineData" => all(&["pipeline"]),
        "metaData" => any(&["integrations", "chats", "pipeline"]),
        "metaSaveConfig" => any(&["integrations", "settings", "edit"]),
        "metaSendTemplate" => any(&["chats", "edit"]),
        "metaSaveTemplate" => any(&["integrations", "edit"]),
        "metaLeadConvert" => all(&["pipeline", "edit"]),
        "aiPriorityPanel" => any(&["ia", "analytics", "pipeline"]),
        "aiSaveScoring" => any(&["ia", "edit"]),
        "aiClientSummary" | "aiAccountAnalysis" => any(&["ia", "account", "analytics"]),
        "aiDailyBrief" => any(&["ia", "analytics", "dashboard"]),
        "aiExtractDocument" => all(&["ia"]),
        "aiUsageData" => any(&["ia", "settings", "analytics"]),
        "aiSaveLimit" => any(&["ia", "settings", "edit"]),
        "quotesData" | "quoteDetail" => all(&["quotes"]),
        "createQuote" | "addQuoteItem" | "saveQuote" | "sendQuote" | "quoteDraft" => all(&["quotes", "edit"]),
        "deleteQuote" => all(&["quotes", "delete"]),
        "sendGuideToChat" => all(&["chats", "edit"]),
        "analyticsData" | "citySales" => all(&["analytics"]),
        "saveUserQuotas" => all(&["analytics", "edit"]),
        "timelineData" => all(&["timeline"]),
        "settingsData" => any(&["settings", "integrations"]),
        "saveSettings" => all(&["settings", "edit"]),
        "clearData" | "setOperationMode" => all(&["data"]),
        "createAccount" | "updateAccount" | "updateAccountOwner" | "updateAccountLocation" => all(&["account", "edit"]),
        "accountDetail" | "accountsStudy" => all(&["account"]),
        "assignableUsers" => any(&["account", "analytics"]),
        "realDashboardData" => all(&["dashboard"]),
        "realTeamData" | "realMemberProfile" => all(&["analytics"]),
        "realAudienceData" => any(&["account", "inventory", "chats"]),
        "realGlobalSearch" | "bootstrap" | "statesData" | "saveState" | "health" | "correoContactoPublico" => open,
        "demoData" => all(&["settings"]),
        "setAccountsDemo" => all(&["settings", "edit"]),
        "aiConfig" => any(&["ai", "settings"]),
        "aiSaveConfig" => any(&["ai", "settings", "edit"]),
        "aiAgent" | "aiTest" | "transcribeBuffer" => all(&["ai"]),
        "emailData" | "emailConfig" => any(&["email", "settings"]),
        "emailSaveConfig" => any(&["email", "edit"]),
        "emailTest" => any(&["email", "settings"]),
        "emailSend" | "emailDraft" | "emailBulkDraft" => all(&["email"]),
        "emailBulkQueue" | "sendDraft" | "approveAllDrafts" | "processEmailQueue" => all(&["inbox", "email"]),
        "inboxData" => all(&["inbox"]),
        "twilioConfig" | "integrationsData" => any(&["integrations", "settings"]),
        "twilioSaveConfig" | "twilioTest" | "toggleIntegration" => any(&["integrations", "settings", "edit"]),
        "automationsData" => any(&["automations", "settings", "integrations"]),
        "saveAutomation" | "toggleAutomation" => any(&["automations", "settings", "integrations", "edit"]),
        "saveDraft" | "discardDraft" => all(&["inbox", "edit"]),
        "webhookInfo" | "webhookSelfTest" | "clearWebhookEvents" | "metaTestConnection" | "waEmbeddedSignup" => any(&["integrations", "settings"]),
        "chatsWebhookInfo" => all(&["chats"]),
        "notificacionesData" => any(&["chats", "inventory", "dashboard"]),
        "chatArchive" | "deliverChatMessage" => all(&["chats", "edit"]),
        "chatDelete" | "chatDeleteMessage" => all(&["chats", "delete"]),
        "usersData" | "createUser" | "updateUser" | "deleteUser" | "resetUserPassword" => all(&[]),
        "changePassword" | "saveUserAvatar" | "userTheme" | "saveUserTheme" | "createAttachment" | "deleteAttachment" | "attachmentsFor" => open,
        _ => open,
    }
}

pub fn valid_user_fields() -> Value {
    json!({"sections": SECTIONS.iter().map(|(k,l,i)| json!({"key":k,"label":l,"icon":i})).collect::<Vec<_>>(),
           "actions": ACTIONS.iter().map(|(k,l,i)| json!({"key":k,"label":l,"icon":i})).collect::<Vec<_>>()})
}
