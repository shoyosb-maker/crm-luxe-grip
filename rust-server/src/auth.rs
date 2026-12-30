use crate::util;
use base64::Engine;
use hmac::{Hmac, Mac};
use parking_lot::Mutex;
use serde_json::{json, Value};
use sha2::Sha256;
use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

type HmacSha256 = Hmac<Sha256>;

pub const COOKIE_NAME: &str = "lg_session";

fn secret() -> &'static Vec<u8> {
    static SECRET: LazyLock<Vec<u8>> = LazyLock::new(|| {
        if let Ok(secret) = std::env::var("AUTH_SECRET") {
            if !secret.is_empty() { return secret.into_bytes(); }
        }
        use rand::RngCore;
        let mut b = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut b);
        hex::encode(b).into_bytes()
    });
    &SECRET
}

fn ttl_hours() -> i64 {
    std::env::var("AUTH_TTL_HOURS").ok().and_then(|v| v.parse::<i64>().ok()).unwrap_or(12).max(1)
}

fn sign(payload: &str) -> String {
    let mut mac = HmacSha256::new_from_slice(secret()).expect("hmac");
    mac.update(payload.as_bytes());
    util::b64url(&mac.finalize().into_bytes())
}

pub fn issue_token(user_id: &str) -> String {
    let payload_json = json!({ "u": user_id, "exp": util::now_ms() + ttl_hours() * 3600 * 1000 }).to_string();
    let payload = util::b64url(payload_json.as_bytes());
    let signature = sign(&payload);
    format!("{payload}.{signature}")
}

pub fn verify_token(token: &str) -> Option<Value> {
    let mut parts = token.split('.');
    let payload = parts.next()?;
    let sig = parts.next()?;
    if parts.next().is_some() || payload.is_empty() || sig.is_empty() { return None; }
    let expected = sign(payload);
    if !constant_time_eq(sig.as_bytes(), expected.as_bytes()) { return None; }
    let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(payload).ok()?;
    let data: Value = serde_json::from_slice(&raw).ok()?;
    let u = data.get("u").and_then(|v| v.as_str()).unwrap_or("");
    let exp = data.get("exp").and_then(|v| v.as_i64()).unwrap_or(0);
    if u.is_empty() || exp == 0 || exp < util::now_ms() { return None; }
    Some(data)
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() { return false; }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) { diff |= x ^ y; }
    diff == 0
}

#[derive(Clone)]
struct Attempt { count: u32, reset: Instant }

static ATTEMPTS: LazyLock<Mutex<HashMap<String, Attempt>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn rate_limited(ip: &str) -> bool {
    let key = if ip.is_empty() { "desconocido".to_string() } else { ip.to_string() };
    let now = Instant::now();
    let mut map = ATTEMPTS.lock();
    if let Some(slot) = map.get_mut(&key) {
        if slot.reset < now {
            *slot = Attempt { count: 1, reset: now + Duration::from_secs(300) };
            return false;
        }
        slot.count += 1;
        slot.count > 8
    } else {
        map.insert(key, Attempt { count: 1, reset: now + Duration::from_secs(300) });
        false
    }
}

pub fn reset_attempts(ip: &str) {
    let key = if ip.is_empty() { "desconocido".to_string() } else { ip.to_string() };
    ATTEMPTS.lock().remove(&key);
}

pub fn ttl_seconds() -> i64 { ttl_hours() * 3600 }
