use crate::error::{AppError, AppResult};
use crate::util;
use parking_lot::{Mutex, MutexGuard};
use rusqlite::{params, Connection, Params, Row};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static DB: OnceLock<Mutex<Connection>> = OnceLock::new();
static RESOURCE_DIR: OnceLock<PathBuf> = OnceLock::new();

pub fn resource_dir() -> &'static Path {
    RESOURCE_DIR.get_or_init(|| {
        if let Ok(dir) = std::env::var("RESOURCE_DIR") {
            let p = PathBuf::from(dir);
            if p.exists() { return p; }
        }
        let mut candidates = Vec::new();
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                candidates.push(dir.join("resources"));
                candidates.push(dir.join("../resources"));
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            candidates.push(cwd.join("resources"));
            candidates.push(cwd.join("rust-server/resources"));
            candidates.push(cwd.join("../rust-server/resources"));
        }
        candidates.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources"));
        for p in &candidates {
            if p.join("schema.sql").exists() { return p.clone(); }
        }
        PathBuf::from("resources")
    })
}

pub fn db_path() -> String {
    if let Ok(p) = std::env::var("DB_PATH") { if !p.trim().is_empty() { return p; } }
    let dir = if cfg!(windows) { std::env::temp_dir() } else { PathBuf::from("/var/lib/luxe-grip") };
    dir.join("crm.db").to_string_lossy().to_string()
}

pub fn files_dir() -> PathBuf {
    if let Ok(p) = std::env::var("FILES_DIR") { if !p.trim().is_empty() { return PathBuf::from(p); } }
    let db = PathBuf::from(db_path());
    db.parent().unwrap_or_else(|| Path::new(".")).join("files")
}

pub fn init() -> AppResult<()> {
    let path = db_path();
    if let Some(parent) = Path::new(&path).parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::create_dir_all(files_dir())?;
    let conn = Connection::open(&path)?;
    conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;")?;
    let has_schema: i64 = conn.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'settings'", [], |r| r.get(0)).unwrap_or(0);
    if has_schema == 0 {
        let schema = std::fs::read_to_string(resource_dir().join("schema.sql"))?;
        conn.execute_batch(&schema)?;
    }
    DB.set(Mutex::new(conn)).map_err(|_| AppError::status(500, "La base de datos ya fue inicializada"))?;
    ensure_messaging_tables()?;
    seed_if_empty()?;
    migrate_shipments()?;
    sync_counters()?;
    sync_demo_links()?;
    Ok(())
}

pub fn conn() -> MutexGuard<'static, Connection> {
    DB.get().expect("db::init() debe llamarse antes de usar la base").lock()
}

pub fn row_to_json(row: &Row<'_>) -> rusqlite::Result<Value> {
    let mut map = Map::new();
    for i in 0..row.as_ref().column_count() {
        let name = row.as_ref().column_name(i).unwrap_or("").to_string();
        let value = match row.get_ref(i)? {
            rusqlite::types::ValueRef::Null => Value::Null,
            rusqlite::types::ValueRef::Integer(v) => json!(v),
            rusqlite::types::ValueRef::Real(v) => json!(v),
            rusqlite::types::ValueRef::Text(bytes) => Value::String(String::from_utf8_lossy(bytes).to_string()),
            rusqlite::types::ValueRef::Blob(bytes) => {
                use base64::Engine;
                json!(base64::engine::general_purpose::STANDARD.encode(bytes))
            }
        };
        map.insert(name, value);
    }
    Ok(Value::Object(map))
}

pub fn query_all<P: Params>(sql: &str, params: P) -> AppResult<Vec<Value>> {
    let db = conn();
    let mut stmt = db.prepare(sql)?;
    let rows = stmt.query_map(params, |r| row_to_json(r))?;
    let mut out = Vec::new();
    for r in rows { out.push(r?); }
    Ok(out)
}

pub fn query_one<P: Params>(sql: &str, params: P) -> AppResult<Option<Value>> {
    let db = conn();
    let mut stmt = db.prepare(sql)?;
    let mut rows = stmt.query_map(params, |r| row_to_json(r))?;
    match rows.next() {
        Some(r) => Ok(Some(r?)),
        None => Ok(None),
    }
}

pub fn execute<P: Params>(sql: &str, params: P) -> AppResult<usize> {
    let db = conn();
    Ok(db.execute(sql, params)?)
}

pub fn execute_batch(sql: &str) -> AppResult<()> {
    let db = conn();
    db.execute_batch(sql)?;
    Ok(())
}

pub fn scalar_i64<P: Params>(sql: &str, params: P) -> i64 {
    let db = conn();
    db.query_row(sql, params, |r| r.get::<_, i64>(0)).unwrap_or(0)
}

pub fn scalar_f64<P: Params>(sql: &str, params: P) -> f64 {
    let db = conn();
    db.query_row(sql, params, |r| r.get::<_, f64>(0)).unwrap_or(0.0)
}

pub fn setting(key: &str) -> String {
    query_one("SELECT value FROM settings WHERE key = ?", params![key]).ok().flatten()
        .map(|r| util::s(&r, "value")).unwrap_or_default()
}

pub fn put_setting(key: &str, value: &str) -> AppResult<()> {
    execute("INSERT INTO settings (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value", params![key, value])?;
    Ok(())
}

pub fn read_seed(name: &str, fallback: Value) -> Value {
    std::fs::read_to_string(resource_dir().join("seed").join(name))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .unwrap_or(fallback)
}

fn ensure_messaging_tables() -> AppResult<()> {
    execute_batch(
        "CREATE TABLE IF NOT EXISTS sms_messages (
            id            TEXT PRIMARY KEY,
            ref_key       TEXT NOT NULL UNIQUE,
            flujo         TEXT NOT NULL DEFAULT '',
            ref_type      TEXT NOT NULL DEFAULT '',
            ref_id        TEXT NOT NULL DEFAULT '',
            telefono      TEXT NOT NULL DEFAULT '',
            remitente     TEXT NOT NULL DEFAULT '',
            cuerpo        TEXT NOT NULL DEFAULT '',
            estado        TEXT NOT NULL DEFAULT 'pendiente',
            proveedor     TEXT NOT NULL DEFAULT 'twilio',
            twilio_sid    TEXT NOT NULL DEFAULT '',
            twilio_estado TEXT NOT NULL DEFAULT '',
            error         TEXT NOT NULL DEFAULT '',
            creado        TEXT NOT NULL,
            enviado_at    TEXT NOT NULL DEFAULT ''
        );
        CREATE INDEX IF NOT EXISTS idx_sms_creado ON sms_messages(creado);
        CREATE INDEX IF NOT EXISTS idx_sms_ref ON sms_messages(ref_id);
        CREATE TABLE IF NOT EXISTS automation_events (
            id           INTEGER PRIMARY KEY AUTOINCREMENT,
            flujo        TEXT NOT NULL DEFAULT '',
            ref_type     TEXT NOT NULL DEFAULT '',
            ref_id       TEXT NOT NULL DEFAULT '',
            canal        TEXT NOT NULL DEFAULT '',
            destinatario TEXT NOT NULL DEFAULT '',
            estado       TEXT NOT NULL DEFAULT '',
            detalle      TEXT NOT NULL DEFAULT '',
            ts           TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_automation_ts ON automation_events(ts);
        CREATE INDEX IF NOT EXISTS idx_automation_ref ON automation_events(ref_id);
        CREATE TABLE IF NOT EXISTS automation_runs (
            id         INTEGER PRIMARY KEY AUTOINCREMENT,
            flujo      TEXT NOT NULL,
            ref_type   TEXT NOT NULL DEFAULT '',
            ref_id     TEXT NOT NULL DEFAULT '',
            estado     TEXT NOT NULL DEFAULT '',
            resumen    TEXT NOT NULL DEFAULT '',
            detalle    TEXT NOT NULL DEFAULT '',
            ts         TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_automation_runs_ts ON automation_runs(ts);",
    )?;
    Ok(())
}

fn seed_if_empty() -> AppResult<()> {
    let accounts_count = scalar_i64("SELECT COUNT(*) FROM accounts", []);
    if accounts_count == 0 {
        let list = read_seed("accounts.json", json!([]));
        let now = util::now_iso();
        let db = conn();
        let mut stmt = db.prepare("INSERT INTO accounts (id, nombre, industria, tamano, direccion, ciudad, estado, zip, contacto, telefono, salud, arr, riesgo, owner, created_at, is_demo) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 1)")?;
        if let Some(items) = list.as_array() {
            for a in items {
                stmt.execute(params![
                    util::s(a, "id"), util::s(a, "nombre"), util::s(a, "industria"), util::s(a, "tamano"),
                    util::s(a, "direccion"), util::s(a, "ciudad"), util::s(a, "estado"), util::s(a, "zip"),
                    util::s(a, "contacto"), util::s(a, "telefono"), util::n(a, "salud") as i64,
                    util::n(a, "arr"), util::s(a, "riesgo"), util::s(a, "owner"), now
                ])?;
            }
        }
    }
    let settings_count = scalar_i64("SELECT COUNT(*) FROM settings", []);
    if settings_count == 0 {
        let defaults = read_seed("settings.json", json!({}));
        if let Some(map) = defaults.as_object() {
            for (key, value) in map {
                let stored = match value {
                    Value::String(t) => t.clone(),
                    other => other.to_string(),
                };
                put_setting(key, &stored)?;
            }
        }
    }
    if scalar_i64("SELECT COUNT(*) FROM warehouses", []) == 0 {
        let now = util::now_iso();
        execute("INSERT INTO warehouses (id, nombre, prefijo, direccion, ciudad, estado, zip, telefono, email, contacto, horario, capacidad, activa, created_at, updated_at) VALUES ('WH-CENTRAL', 'Hub Central', 'LG', '', '', '', '', '', '', '', '', 0, 1, ?, ?)", params![now, now])?;
    }
    Ok(())
}

fn migrate_shipments() -> AppResult<()> {
    for (old, new) in [("Retraso 24h", "Con novedad"), ("En tránsito ", "En tránsito"), ("Entregado ", "Entregado")] {
        if old != new { execute("UPDATE shipments SET estado = ? WHERE estado = ?", params![new, old])?; }
    }
    execute("UPDATE shipments SET bodega_id = 'WH-CENTRAL' WHERE bodega_id = ''", [])?;
    Ok(())
}

fn sync_counters() -> AppResult<()> {
    let rows = query_all("SELECT serie FROM shipments WHERE serie <> ''", [])?;
    for row in rows {
        let serie = util::s(&row, "serie");
        if let Some((pref, num)) = serie.rsplit_once('-') {
            if !pref.is_empty() && !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()) {
                let last: i64 = num.parse().unwrap_or(0);
                execute("INSERT INTO shipment_counters (prefijo, ultimo) VALUES (?, ?) ON CONFLICT(prefijo) DO UPDATE SET ultimo = MAX(ultimo, excluded.ultimo)", params![pref, last])?;
            }
        }
    }
    Ok(())
}

fn sync_demo_links() -> AppResult<()> {
    for table in ["custom_orders", "shipments", "quotes"] {
        execute_batch(&format!("UPDATE {table} SET is_demo = (SELECT a.is_demo FROM accounts a WHERE a.id = {table}.account_id) WHERE account_id <> '' AND account_id IN (SELECT id FROM accounts); UPDATE {table} SET is_demo = (SELECT a.is_demo FROM accounts a WHERE a.nombre = {table}.cuenta LIMIT 1) WHERE account_id = '' AND cuenta IN (SELECT nombre FROM accounts);"))?;
    }
    Ok(())
}
