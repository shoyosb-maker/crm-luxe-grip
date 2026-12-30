use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;
use std::fmt;

#[derive(Debug, Clone)]
pub struct AppError {
    pub status: u16,
    pub message: String,
}

impl AppError {
    pub fn new(message: impl Into<String>) -> Self {
        let message = message.into();
        let status = classify(&message);
        Self { status, message }
    }
    pub fn bad(message: impl Into<String>) -> Self {
        Self { status: 400, message: message.into() }
    }
    pub fn forbidden(message: impl Into<String>) -> Self {
        Self { status: 403, message: message.into() }
    }
    pub fn unauthorized(message: impl Into<String>) -> Self {
        Self { status: 401, message: message.into() }
    }
    pub fn not_found(message: impl Into<String>) -> Self {
        Self { status: 404, message: message.into() }
    }
    pub fn status(status: u16, message: impl Into<String>) -> Self {
        Self { status, message: message.into() }
    }
}

fn classify(message: &str) -> u16 {
    let m = message.to_lowercase();
    let hints = [
        "no encontrad", "no val", "inválid", "invalid", "no es un correo", "escribe", "falta ",
        "completa", "agrega", "no disponible", "supera", "permitid", "vacío", "vacio",
        "ya se envi", "ya existe", "permiso", "contraseña", "contrasena", "usuario",
        "super usuario", "correcta", "debe ", "no puedes", "solo ", "pertenece al otro",
        "demasiado", "formato", "obligatorio", "requerid",
    ];
    if hints.iter().any(|h| m.contains(h)) { 400 } else { 500 }
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}
impl std::error::Error for AppError {}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let status = StatusCode::from_u16(self.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        (status, Json(json!({ "error": self.message }))).into_response()
    }
}

impl From<rusqlite::Error> for AppError {
    fn from(err: rusqlite::Error) -> Self {
        let message = err.to_string();
        let status = if message.contains("UNIQUE constraint") || message.contains("NOT NULL") { 400 } else { 500 };
        Self { status, message }
    }
}
impl From<serde_json::Error> for AppError {
    fn from(err: serde_json::Error) -> Self {
        Self { status: 400, message: err.to_string() }
    }
}
impl From<std::io::Error> for AppError {
    fn from(err: std::io::Error) -> Self {
        Self { status: 500, message: err.to_string() }
    }
}
impl From<reqwest::Error> for AppError {
    fn from(err: reqwest::Error) -> Self {
        Self { status: 502, message: err.to_string() }
    }
}

pub type AppResult<T> = Result<T, AppError>;
