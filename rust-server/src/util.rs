use crate::db;
use crate::error::AppError;
use chrono::{DateTime, NaiveDate, SecondsFormat, Utc};
use serde_json::{json, Value};

pub fn js_string(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        other => other.to_string(),
    }
}

pub fn s(payload: &Value, key: &str) -> String {
    payload.get(key).map(js_string).unwrap_or_default()
}

pub fn raw<'a>(payload: &'a Value, key: &str) -> &'a Value {
    payload.get(key).unwrap_or(&Value::Null)
}

pub fn n(payload: &Value, key: &str) -> f64 {
    num(payload.get(key))
}

pub fn num(v: Option<&Value>) -> f64 {
    match v {
        None | Some(Value::Null) => 0.0,
        Some(Value::Number(x)) => x.as_f64().unwrap_or(0.0),
        Some(Value::String(t)) => t.trim().parse::<f64>().unwrap_or(0.0),
        Some(Value::Bool(b)) => if *b { 1.0 } else { 0.0 },
        _ => 0.0,
    }
}

pub fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(x)) => x.as_f64().unwrap_or(0.0) != 0.0,
        Some(Value::String(t)) => !t.is_empty(),
        _ => true,
    }
}

pub fn bool_field(payload: &Value, key: &str) -> bool {
    truthy(payload.get(key))
}

pub fn has(payload: &Value, key: &str) -> bool {
    payload.get(key).map(|v| !v.is_null()).unwrap_or(false)
}

pub fn arr(payload: &Value, key: &str) -> Vec<Value> {
    payload.get(key).and_then(|v| v.as_array()).cloned().unwrap_or_default()
}

pub fn text(value: impl Into<String>, max: usize) -> String {
    let value: String = value.into().trim().to_string();
    if max > 0 && value.chars().count() > max {
        value.chars().take(max).collect()
    } else {
        value
    }
}

pub fn text_val(value: Option<&Value>, max: usize) -> String {
    text(value.map(js_string).unwrap_or_default(), max)
}

pub fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

pub fn now_iso() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

pub fn today_iso() -> String {
    Utc::now().format("%Y-%m-%d").to_string()
}

pub fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

pub fn date_only(value: &str) -> String {
    let v = value.trim();
    if v.is_empty() { return String::new(); }
    if let Ok(d) = DateTime::parse_from_rfc3339(v) { return d.format("%Y-%m-%d").to_string(); }
    if v.len() == 10 {
        if let Ok(d) = NaiveDate::parse_from_str(v, "%Y-%m-%d") { return d.format("%Y-%m-%d").to_string(); }
    }
    for fmt in ["%Y-%m-%d %H:%M:%S", "%m/%d/%Y", "%Y/%m/%d"] {
        if let Ok(d) = chrono::NaiveDateTime::parse_from_str(v, fmt) { return d.format("%Y-%m-%d").to_string(); }
        if let Ok(d) = NaiveDate::parse_from_str(v, fmt) { return d.format("%Y-%m-%d").to_string(); }
    }
    String::new()
}

pub fn days_between(from_iso: &str, to_iso: &str) -> Option<i64> {
    let a = parse_dt(from_iso)?;
    let b = parse_dt(to_iso)?;
    Some(((b.timestamp_millis() - a.timestamp_millis()) as f64 / 86_400_000.0).round() as i64)
}

pub fn parse_dt(v: &str) -> Option<DateTime<Utc>> {
    let v = v.trim();
    if v.is_empty() { return None; }
    if let Ok(d) = DateTime::parse_from_rfc3339(v) { return Some(d.with_timezone(&Utc)); }
    if v.len() == 10 {
        if let Ok(d) = NaiveDate::parse_from_str(v, "%Y-%m-%d") {
            return Some(d.and_hms_opt(12, 0, 0).unwrap().and_utc());
        }
    }
    for fmt in ["%Y-%m-%d %H:%M:%S", "%Y-%m-%dT%H:%M:%S"] {
        if let Ok(d) = chrono::NaiveDateTime::parse_from_str(v, fmt) { return Some(d.and_utc()); }
    }
    None
}

pub fn next_id(table: &str, prefix: &str, start_at: Option<i64>) -> String {
    let rows = db::query_all(&format!("SELECT id FROM {table}"), rusqlite::params![]).unwrap_or_default();
    let mut max = start_at.map(|x| x - 1).unwrap_or(0);
    for row in rows {
        let id = s(&row, "id");
        let digits: String = id.chars().rev().take_while(|c| c.is_ascii_digit()).collect::<String>().chars().rev().collect();
        if let Ok(x) = digits.parse::<i64>() { if x > max { max = x; } }
    }
    format!("{prefix}-{}", max + 1)
}

pub fn random_hex(bytes: usize) -> String {
    use rand::RngCore;
    let mut buf = vec![0u8; bytes];
    rand::thread_rng().fill_bytes(&mut buf);
    hex::encode(buf)
}

pub fn b64url(data: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(data)
}

pub fn b64decode(data: &str) -> Result<Vec<u8>, AppError> {
    use base64::Engine;
    let clean: String = data.chars().filter(|c| !c.is_whitespace()).collect();
    base64::engine::general_purpose::STANDARD.decode(clean).map_err(|e| AppError::bad(format!("Base64 inválido: {e}")))
}

pub fn mask_key(value: &str) -> String {
    let v = value.trim();
    if v.is_empty() { return String::new(); }
    let chars: Vec<char> = v.chars().collect();
    if chars.len() <= 12 {
        let tail: String = chars[chars.len().saturating_sub(2)..].iter().collect();
        return format!("••••{tail}");
    }
    let start: String = chars[..3].iter().collect();
    let end: String = chars[chars.len() - 4..].iter().collect();
    format!("{start}…{end}")
}

pub fn as_object(v: Value) -> Value { v }
pub fn empty_obj() -> Value { json!({}) }
