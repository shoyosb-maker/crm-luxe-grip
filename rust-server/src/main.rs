#![recursion_limit = "512"]

use axum::body::Body;
use axum::extract::Request;
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::Response;
use axum::Router;
use percent_encoding::percent_decode_str;
use rusqlite::params;
use serde_json::{json, Value};
use std::collections::HashMap;
use tokio::net::TcpListener;

mod api_accounts;
mod api_ai;
mod api_analytics;
mod api_chats;
mod api_core;
mod api_email;
mod api_inventory;
mod api_messaging;
mod api_meta;
mod api_misc;
mod api_quotes;
mod auth;
mod config;
mod db;
mod error;
mod guide_pdf;
mod smtp;
mod users;
mod util;

use error::{AppError, AppResult};

const MAX_BODY: usize = 20 * 1024 * 1024 + 4096;

fn json_response(status: u16, payload: &Value, extra: Vec<(&'static str, String)>) -> Response {
    let body = serde_json::to_vec(payload).unwrap_or_else(|_| b"{\"error\":\"Error interno\"}".to_vec());
    let mut builder = Response::builder()
        .status(StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR))
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .header("x-content-type-options", "nosniff");
    for (k, v) in extra {
        if let Ok(val) = HeaderValue::from_str(&v) { builder = builder.header(k, val); }
    }
    builder.body(Body::from(body)).unwrap_or_else(|_| Response::new(Body::empty()))
}

fn text_response(status: u16, content_type: &str, body: impl Into<Body>, cache: &str) -> Response {
    Response::builder()
        .status(StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR))
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CACHE_CONTROL, cache)
        .header("x-content-type-options", "nosniff")
        .body(body.into())
        .unwrap_or_else(|_| Response::new(Body::empty()))
}

fn err_response(err: AppError) -> Response { json_response(err.status, &json!({"error": err.message}), vec![]) }
fn error_response(status: u16, message: &str) -> Response { json_response(status, &json!({"error": message}), vec![]) }

fn header_str(headers: &HeaderMap, name: &str) -> String {
    headers.get(name).and_then(|v| v.to_str().ok()).unwrap_or("").to_string()
}

fn client_ip(headers: &HeaderMap) -> String {
    let forwarded = header_str(headers, "x-forwarded-for");
    let first = forwarded.split(',').next().unwrap_or("").trim();
    if !first.is_empty() { return first.to_string(); }
    let real = header_str(headers, "x-real-ip");
    if !real.is_empty() { return real; }
    "desconocido".to_string()
}

fn is_https(headers: &HeaderMap) -> bool {
    header_str(headers, "x-forwarded-proto").split(',').next().unwrap_or("").trim() == "https"
}

fn parse_cookies(headers: &HeaderMap) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for pair in header_str(headers, "cookie").split(';') {
        if let Some((k, v)) = pair.split_once('=') {
            let decoded = percent_decode_str(v.trim()).decode_utf8_lossy().to_string();
            out.insert(k.trim().to_string(), decoded);
        }
    }
    out
}

fn session_from(headers: &HeaderMap) -> Option<users::Actor> {
    let token = parse_cookies(headers).get(auth::COOKIE_NAME).cloned()?;
    let data = auth::verify_token(&token)?;
    users::session_actor(&data)
}

fn session_cookie(headers: &HeaderMap, token: &str, max_age: i64) -> String {
    format!("{}={}; Path=/; HttpOnly; SameSite=Strict; Max-Age={}{}", auth::COOKIE_NAME, token, max_age, if is_https(headers) { "; Secure" } else { "" })
}

async fn read_body(body: Body) -> Result<Vec<u8>, AppError> {
    axum::body::to_bytes(body, MAX_BODY).await
        .map(|b| b.to_vec())
        .map_err(|_| AppError::status(413, "El cuerpo de la petición es demasiado grande"))
}

fn parse_json(raw: &[u8]) -> AppResult<Value> {
    let txt = String::from_utf8_lossy(raw);
    let txt = txt.trim_start_matches('\u{feff}').trim();
    if txt.is_empty() { return Ok(Value::Null); }
    serde_json::from_str::<Value>(txt).map_err(|_| AppError::bad("JSON inválido"))
}

async fn rpc_dispatch(method: &str, payload: &Value, actor: &users::Actor) -> Option<AppResult<Value>> {
    if let Some(r) = api_core::dispatch(method, payload, Some(actor)).await { return Some(r); }
    if let Some(r) = api_messaging::dispatch(method, payload, Some(actor)).await { return Some(r); }
    if let Some(r) = api_accounts::dispatch(method, payload, Some(actor)).await { return Some(r); }
    if let Some(r) = api_inventory::dispatch(method, payload, Some(actor)).await { return Some(r); }
    if let Some(r) = api_quotes::dispatch(method, payload, Some(actor)).await { return Some(r); }
    if let Some(r) = api_analytics::dispatch(method, payload, Some(actor)).await { return Some(r); }
    if let Some(r) = api_email::dispatch(method, payload, Some(actor)).await { return Some(r); }
    if let Some(r) = api_meta::dispatch(method, payload, Some(actor)).await { return Some(r); }
    if let Some(r) = api_chats::dispatch(method, payload, Some(actor)).await { return Some(r); }
    if let Some(r) = api_ai::dispatch(method, payload, Some(actor)).await { return Some(r); }
    if let Some(r) = api_misc::dispatch(method, payload, Some(actor)).await { return Some(r); }
    None
}

const INTERNAL_METHODS: &[&str] = &["health", "fileMeta", "webhookVerify", "webhookReceive"];

async fn handle(req: Request) -> Response {
    let (parts, body) = req.into_parts();
    let method = parts.method.clone();
    let path = parts.uri.path().to_string();
    let query: HashMap<String, String> = parts.uri.query().unwrap_or("").split('&').filter(|p| !p.is_empty()).map(|pair| {
        match pair.split_once('=') {
            Some((k, v)) => (percent_decode_str(k).decode_utf8_lossy().to_string(), percent_decode_str(v).decode_utf8_lossy().to_string()),
            None => (percent_decode_str(pair).decode_utf8_lossy().to_string(), String::new()),
        }
    }).collect();
    let headers = parts.headers;

    // Medios públicos de la interfaz.
    if let Some(name) = path.strip_prefix("/api/media/") {
        if method == Method::GET {
            if name.is_empty() || name.contains('/') || name.contains("..") { return error_response(404, "Archivo no encontrado"); }
            let file = db::resource_dir().join("media").join(name);
            if let Ok(bytes) = std::fs::read(&file) {
                let mime = mime_by_ext(name);
                return Response::builder().status(200)
                    .header(header::CONTENT_TYPE, mime)
                    .header(header::CACHE_CONTROL, "public, max-age=86400")
                    .header("x-content-type-options", "nosniff")
                    .body(Body::from(bytes)).unwrap_or_else(|_| Response::new(Body::empty()));
            }
            return error_response(404, "Archivo no encontrado");
        }
    }

    if std::env::var("SERVE_STATIC").unwrap_or_default() == "1" && method == Method::GET {
        let serve = if path == "/" || path == "/index.html" {
            std::env::var("INDEX_PATH").ok().map(std::path::PathBuf::from).or_else(|| {
                let candidates = [
                    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../index.html"),
                    std::path::PathBuf::from("index.html"),
                    std::path::PathBuf::from("../index.html"),
                ];
                candidates.into_iter().find(|p| p.exists())
            }).map(|p| (p, "text/html; charset=utf-8", "no-store"))
        } else if let Some(rest) = path.strip_prefix("/assets/") {
            if rest.contains("..") { None } else {
                let mut cands = vec![std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources/assets").join(rest), std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../assets").join(rest)];
                cands.into_iter().find(|p| p.exists()).map(|p| (p, mime_by_ext(rest), "public, max-age=3600"))
            }
        } else { None };
        if let Some((file, mime, cache)) = serve {
            if let Ok(bytes) = std::fs::read(&file) {
                return Response::builder().status(200).header(header::CONTENT_TYPE, mime).header(header::CACHE_CONTROL, cache).body(Body::from(bytes)).unwrap_or_else(|_| Response::new(Body::empty()));
            }
            return error_response(404, "Archivo no encontrado");
        }
    }

    // Documentos públicos / con sesión.
    if path == "/api/roadmap" && method == Method::GET {
        let Some(s) = session_from(&headers) else { return error_response(403, "Solo el administrador puede ver el roadmap"); };
        if !(s.is_super || s.rol == "admin") { return error_response(403, "Solo el administrador puede ver el roadmap"); }
        let file = db::resource_dir().join("roadmap.html");
        return match std::fs::read(file) { Ok(b) => text_response(200, "text/html; charset=utf-8", b, "no-store"), Err(_) => error_response(404, "Roadmap no encontrado") };
    }
    if path == "/api/roadmap/pdf" && method == Method::GET {
        let Some(s) = session_from(&headers) else { return error_response(403, "Solo el administrador puede ver el roadmap"); };
        if !(s.is_super || s.rol == "admin") { return error_response(403, "Solo el administrador puede ver el roadmap"); }
        let file = db::resource_dir().join("roadmap.pdf");
        return match std::fs::read(file) {
            Ok(b) => {
                let disp = if query.get("download").map(|v| v == "1").unwrap_or(false) { "attachment" } else { "inline" };
                Response::builder().status(200).header(header::CONTENT_TYPE, "application/pdf").header(header::CONTENT_DISPOSITION, format!("{}; filename=\"Roadmap-Luxe-Grip.pdf\"", disp)).header(header::CACHE_CONTROL, "no-store").body(Body::from(b)).unwrap_or_else(|_| Response::new(Body::empty()))
            }
            Err(_) => error_response(404, "PDF del roadmap no encontrado"),
        };
    }
    if path == "/api/health" && method == Method::GET {
        return json_response(200, &api_core::health(), vec![]);
    }
    if path == "/api/guia-publicacion" && method == Method::GET {
        return match std::fs::read(db::resource_dir().join("guia-publicacion.html")) { Ok(b) => text_response(200, "text/html; charset=utf-8", b, "no-cache"), Err(_) => error_response(404, "Guía no encontrada") };
    }
    if path == "/api/privacidad" && method == Method::GET {
        return match std::fs::read(db::resource_dir().join("legal_privacidad.html")) { Ok(b) => text_response(200, "text/html; charset=utf-8", b, "public, max-age=3600"), Err(_) => error_response(404, "No encontrado") };
    }
    if path == "/api/eliminacion-de-datos" && method == Method::GET {
        return match std::fs::read(db::resource_dir().join("legal_eliminacion.html")) { Ok(b) => text_response(200, "text/html; charset=utf-8", b, "public, max-age=3600"), Err(_) => error_response(404, "No encontrado") };
    }
    if path == "/api/session" && method == Method::GET {
        return match session_from(&headers) {
            Some(s) => json_response(200, &json!({"authenticated": true, "user": s.public}), vec![]),
            None => json_response(200, &json!({"authenticated": false}), vec![]),
        };
    }
    if path == "/api/login" && method == Method::POST {
        let ip = client_ip(&headers);
        if auth::rate_limited(&ip) { return error_response(429, "Demasiados intentos. Espera 5 minutos."); }
        let raw = match read_body(body).await { Ok(r) => r, Err(e) => return err_response(e) };
        if raw.len() > 8192 { return error_response(413, "Solicitud demasiado grande"); }
        let payload = match parse_json(&raw) { Ok(v) => v, Err(_) => return error_response(400, "JSON inválido") };
        let usuario = { let u = util::s(&payload, "usuario"); if u.trim().is_empty() { util::s(&payload, "user").trim().to_string() } else { u.trim().to_string() } };
        let password = util::s(&payload, "password");
        let Some(row) = users::authenticate(&usuario, &password) else {
            eprintln!("Login fallido desde {} ({})", ip, usuario);
            return error_response(401, "Usuario o contraseña incorrectos");
        };
        auth::reset_attempts(&ip);
        users::touch_last_access(&util::s(&row, "id"));
        let token = auth::issue_token(&util::s(&row, "id"));
        let cookie = session_cookie(&headers, &token, auth::ttl_seconds());
        return json_response(200, &json!({"ok": true, "user": users::to_public(&row)}), vec![("set-cookie", cookie)]);
    }
    if path == "/api/logout" && method == Method::POST {
        return json_response(200, &json!({"ok": true}), vec![("set-cookie", session_cookie(&headers, "", 0))]);
    }
    if path == "/api/webhooks/meta" {
        if method == Method::GET {
            let (status, text) = api_meta::webhook_verify(&query);
            return text_response(status, "text/plain; charset=utf-8", text, "no-store");
        }
        if method == Method::POST {
            let raw = match read_body(body).await { Ok(r) => r, Err(e) => return err_response(e) };
            let sig = header_str(&headers, "x-hub-signature-256");
            let (status, out) = api_meta::webhook_receive(&String::from_utf8_lossy(&raw), &sig, &client_ip(&headers));
            return json_response(status, &out, vec![]);
        }
        return error_response(405, "Método no permitido");
    }

    if !path.starts_with("/api/") { return error_response(404, "Ruta no encontrada"); }

    // RPC públicos de recuperación de contraseña.
    if let Some(name) = path.strip_prefix("/api/rpc/") {
        let decoded_name = percent_decode_str(name).decode_utf8_lossy().to_string();
        if decoded_name == "requestPasswordReset" || decoded_name == "resetPassword" {
            if method != Method::POST { return error_response(405, "Usa POST"); }
            let ip = client_ip(&headers);
            if decoded_name == "requestPasswordReset" && reset_limited(&ip) { return error_response(429, "Demasiadas solicitudes. Espera unos minutos."); }
            let raw = match read_body(body).await { Ok(r) => r, Err(e) => return err_response(e) };
            let payload = match parse_json(&raw) { Ok(v) => v, Err(_) => return error_response(400, "JSON inválido") };
            return match api_misc::dispatch(&decoded_name, &payload, None).await {
                Some(Ok(v)) => json_response(200, &json!({"result": v}), vec![]),
                Some(Err(e)) => err_response(e),
                None => error_response(404, &format!("Método no disponible: {}", decoded_name)),
            };
        }
    }

    let Some(session) = session_from(&headers) else { return error_response(401, "Sesión expirada. Vuelve a iniciar sesión."); };

    if let Some(id) = path.strip_prefix("/api/avatars/") {
        if method == Method::GET && !id.is_empty() {
            if let Some(target) = users::find_by_id(id) {
                if util::truthy(target.get("activo")) || session.is_super {
                    if let Some(img) = users::get_avatar(id) {
                        return Response::builder().status(200).header(header::CONTENT_TYPE, "image/jpeg").header(header::CACHE_CONTROL, "private, max-age=300").header("x-content-type-options", "nosniff").body(Body::from(img)).unwrap_or_else(|_| Response::new(Body::empty()));
                    }
                }
            }
            return error_response(404, "Foto de perfil no encontrada");
        }
    }

    if let Some(id) = path.strip_prefix("/api/files/") {
        if method == Method::GET {
            return serve_file(id, &query);
        }
    }

    let Some(rpc_raw) = path.strip_prefix("/api/rpc/") else { return error_response(404, "Ruta no encontrada"); };
    if method != Method::POST { return error_response(405, "Usa POST"); }
    let rpc_name = percent_decode_str(rpc_raw).decode_utf8_lossy().to_string();
    if INTERNAL_METHODS.contains(&rpc_name.as_str()) { return error_response(404, &format!("Método no disponible: {}", rpc_name)); }

    if users::SUPER_METHODS.contains(&rpc_name.as_str()) && !session.is_super {
        return error_response(403, "Solo el super usuario puede administrar usuarios");
    }
    let rule = users::method_rule(&rpc_name).unwrap_or(None);
    if !session.can(rule) { return error_response(403, "No tienes permiso para esta acción"); }

    let raw = match read_body(body).await { Ok(r) => r, Err(e) => return err_response(e) };
    let payload = match parse_json(&raw) { Ok(v) => v, Err(_) => return error_response(400, "JSON inválido") };

    let started = std::time::Instant::now();
    match rpc_dispatch(&rpc_name, &payload, &session).await {
        Some(Ok(result)) => {
            println!("{} ok {}ms", rpc_name, started.elapsed().as_millis());
            json_response(200, &json!({"result": result}), vec![])
        }
        Some(Err(err)) => {
            eprintln!("POST {} -> {}: {}", rpc_name, err.status, err.message);
            err_response(err)
        }
        None => error_response(404, &format!("Método no disponible: {}", rpc_name)),
    }
}

fn reset_limited(ip: &str) -> bool {
    use std::sync::LazyLock;
    use parking_lot::Mutex;
    use std::time::{Duration, Instant};
    static RESET: LazyLock<Mutex<HashMap<String, Vec<Instant>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
    let now = Instant::now();
    let mut map = RESET.lock();
    let list = map.entry(ip.to_string()).or_default();
    list.retain(|t| now.duration_since(*t) < Duration::from_secs(600));
    list.push(now);
    list.len() > 5
}

fn mime_by_ext(name: &str) -> &'static str {
    let ext = std::path::Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    match ext.as_str() {
        "html" => "text/html; charset=utf-8", "css" => "text/css; charset=utf-8", "js" => "application/javascript; charset=utf-8",
        "json" => "application/json; charset=utf-8", "png" => "image/png", "jpg" | "jpeg" => "image/jpeg", "webp" => "image/webp",
        "svg" => "image/svg+xml", "mp4" => "video/mp4", "webm" => "video/webm", "glb" => "model/gltf-binary", "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

fn ascii_name(name: &str) -> String {
    let raw = if name.is_empty() { "archivo".to_string() } else { name.to_string() };
    raw.chars().map(|c| if (' '..='~').contains(&c) && c != '"' && c != '\\' { c } else { '_' }).collect()
}

struct FileMeta { mime: String, nombre: String, ext: String, kind: String, path: std::path::PathBuf }

fn lookup_file_meta(id: &str) -> Option<FileMeta> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') { return None; }
    if let Ok(Some(row)) = db::query_one("SELECT * FROM order_files WHERE id = ?", params![id]) {
        let ext = util::s(&row, "ext");
        let mime = { let m = util::s(&row, "mime"); if m.is_empty() {
            match ext.to_lowercase().as_str() { "png"=>"image/png","jpg"|"jpeg"=>"image/jpeg","webp"=>"image/webp","gif"=>"image/gif","svg"=>"image/svg+xml","pdf"=>"application/pdf","ai"|"eps"|"ps"=>"application/postscript",_=>"application/octet-stream" }.to_string()
        } else { m } };
        let kind = if mime.starts_with("image/") { "imagen" } else if mime == "application/pdf" { "pdf" } else { "vector" }.to_string();
        return Some(FileMeta { mime, nombre: util::s(&row, "nombre"), ext: ext.clone(), kind, path: db::files_dir().join(format!("{}.{}", id, ext)) });
    }
    if let Ok(Some(row)) = db::query_one("SELECT * FROM attachments WHERE id = ?", params![id]) {
        let ext = util::s(&row, "ext");
        let mime = util::s(&row, "mime");
        let kind = { let k = util::s(&row, "kind"); if k.is_empty() { if mime.starts_with("image/") { "imagen".to_string() } else if mime.starts_with("audio/") { "audio".to_string() } else { "documento".to_string() } } else { k } };
        return Some(FileMeta { mime, nombre: util::s(&row, "nombre"), ext: ext.clone(), kind, path: db::files_dir().join(format!("{}.{}", id, ext)) });
    }
    None
}

fn serve_file(id: &str, query: &HashMap<String, String>) -> Response {
    let Some(meta) = lookup_file_meta(id) else { return error_response(404, "Archivo no encontrado"); };
    let Ok(bytes) = std::fs::read(&meta.path) else { return error_response(404, "Archivo no encontrado"); };
    let download = query.get("download").map(|v| v == "1").unwrap_or(false) || (!query.get("inline").map(|v| v == "1").unwrap_or(false) && meta.kind == "vector");
    let disp = format!("{}; filename=\"{}\"; filename*=UTF-8''{}", if download { "attachment" } else { "inline" }, ascii_name(&meta.nombre), percent_encoding::utf8_percent_encode(&meta.nombre, percent_encoding::NON_ALPHANUMERIC));
    let mut builder = Response::builder().status(200)
        .header(header::CONTENT_TYPE, meta.mime)
        .header(header::CONTENT_DISPOSITION, disp)
        .header(header::CACHE_CONTROL, "private, max-age=60")
        .header("x-content-type-options", "nosniff");
    if meta.ext.eq_ignore_ascii_case("svg") { builder = builder.header("content-security-policy", "default-src 'none'; style-src 'unsafe-inline'; sandbox"); }
    builder.body(Body::from(bytes)).unwrap_or_else(|_| Response::new(Body::empty()))
}

#[tokio::main]
async fn main() {
    if let Err(e) = db::init() {
        eprintln!("No se pudo inicializar la base de datos: {e}");
        std::process::exit(1);
    }
    users::ensure_seed_user();
    if std::env::var("AUTH_SECRET").map(|v| v.is_empty()).unwrap_or(true) {
        eprintln!("Aviso: AUTH_SECRET no está definido; las sesiones se invalidan al reiniciar.");
    }
    let host = std::env::var("HOST").unwrap_or_else(|_| "127.0.0.1".to_string());
    let port: u16 = std::env::var("PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(8787);
    let app = Router::new().fallback(handle);
    let listener = TcpListener::bind(format!("{host}:{port}")).await.expect("No se pudo abrir el puerto");
    println!("Luxe Grip API (Rust) escuchando en http://{host}:{port}");
    if let Err(e) = axum::serve(listener, app).await { eprintln!("Servidor detenido: {e}"); }
}
