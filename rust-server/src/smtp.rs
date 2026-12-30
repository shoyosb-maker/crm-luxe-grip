#![allow(dead_code)]

//! Cliente SMTP para el CRM (puerto 465 con TLS directo o 587 con STARTTLS).
//!
//! Réplica del comportamiento de `server/email.js`: validación de remitente,
//! destinatarios y credenciales, mensaje con texto + HTML + adjuntos,
//! `Message-ID` con dominio propio (salvo buzones públicos) y mensajes de error
//! en español con pistas para los códigos SMTP más comunes.

use std::error::Error as _;
use std::sync::OnceLock;
use std::time::Duration;

use lettre::message::header::{ContentType, HeaderName, HeaderValue};
use lettre::message::{header, Attachment, Mailbox, Message, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::extension::ClientId;
use lettre::transport::smtp::Error as SmtpError;
use lettre::{Address, AsyncSmtpTransport, AsyncTransport, Tokio1Executor};
use regex::Regex;

use crate::error::{AppError, AppResult};
use crate::util;

const DEFAULT_TIMEOUT_MS: u64 = 25_000;
const DEFAULT_HOST: &str = "smtp.gmail.com";
const MAILER_NAME: &str = "Luxe Grip CRM";

#[derive(Debug, Clone, Default)]
pub struct MailAttachment {
    pub nombre: String,
    pub mime: String,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, Default)]
pub struct MailOptions {
    pub host: String,
    pub port: u16,
    pub secure: bool,
    pub user: String,
    pub pass: String,
    pub from: String,
    pub from_name: String,
    pub to: String,
    pub cc: String,
    pub reply_to: String,
    pub subject: String,
    pub text: String,
    pub html: Option<String>,
    pub attachments: Vec<MailAttachment>,
    pub timeout_ms: u64,
}

#[derive(Debug, Clone, Default)]
pub struct MailResult {
    pub message_id: String,
    pub destinatarios: Vec<String>,
}

/* ------------------------------------------------------------------ */
/* Utilidades de texto                                                 */
/* ------------------------------------------------------------------ */

pub fn emails_of(list: &str) -> Vec<String> {
    list.split([',', ';'])
        .map(|x| x.trim())
        .filter(|x| !x.is_empty())
        .map(String::from)
        .collect()
}

fn is_forbidden_email_char(c: char) -> bool {
    c.is_whitespace() || matches!(c, '<' | '>' | '(' | ')' | '[' | ']' | '\\' | ',' | ';' | ':' | '"' | '@')
}

pub fn is_email(value: &str) -> bool {
    let v = value.trim();
    let mut parts = v.split('@');
    let local = parts.next().unwrap_or("");
    let domain = parts.next().unwrap_or("");
    if parts.next().is_some() || local.is_empty() || domain.is_empty() {
        return false;
    }
    if !local.chars().all(|c| !is_forbidden_email_char(c)) {
        return false;
    }
    if !domain.chars().all(|c| !is_forbidden_email_char(c)) {
        return false;
    }
    match domain.rfind('.') {
        Some(idx) if idx > 0 => {
            let tld = &domain[idx + 1..];
            tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic())
        }
        _ => false,
    }
}

pub fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub fn text_to_html(text: &str) -> String {
    static BLANK_LINE: OnceLock<Regex> = OnceLock::new();
    let re = BLANK_LINE.get_or_init(|| Regex::new(r"\r?\n\s*\r?\n").expect("regex de párrafos válido"));
    let out: String = re
        .split(text)
        .map(|block| {
            let body = escape_html(block).replace("\r\n", "<br>").replace('\n', "<br>");
            format!("<p style=\"margin:0 0 12px\">{body}</p>")
        })
        .collect::<Vec<_>>()
        .join("");
    if out.is_empty() {
        "<p></p>".to_string()
    } else {
        out
    }
}

/// Evita inyección de cabeceras (saltos de línea en asunto o nombres).
fn header_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut in_break = false;
    for ch in value.chars() {
        if ch == '\r' || ch == '\n' {
            if !in_break {
                out.push(' ');
                in_break = true;
            }
        } else {
            out.push(ch);
            in_break = false;
        }
    }
    out.trim().to_string()
}

fn is_public_mailbox(domain: &str) -> bool {
    let lower = domain.to_ascii_lowercase();
    let first = lower.split('.').next().unwrap_or("");
    matches!(
        first,
        "gmail"
            | "googlemail"
            | "outlook"
            | "hotmail"
            | "live"
            | "msn"
            | "yahoo"
            | "ymail"
            | "icloud"
            | "me"
            | "aol"
            | "proton"
            | "protonmail"
            | "gmx"
            | "zoho"
    ) && lower.contains('.')
}

fn parse_address(addr: &str) -> Option<Address> {
    addr.parse::<Address>().ok()
}

/* ------------------------------------------------------------------ */
/* Construcción del mensaje                                            */
/* ------------------------------------------------------------------ */

struct BuiltMessage {
    message: Message,
    message_id: String,
}

fn build_message(opts: &MailOptions, from: &str, to_emails: &[String], cc_emails: &[String]) -> AppResult<BuiltMessage> {
    let from_addr = parse_address(from).ok_or_else(|| AppError::bad(format!("El correo del remitente no es válido: {from}")))?;
    let raw_from_name = header_value(&opts.from_name);
    // Un nombre igual al correo ("shoyosb@gmail.com") se ve como spam: en ese
    // caso se envía solo la dirección y el servidor pone el nombre del contacto.
    let from_name = if !raw_from_name.is_empty() && !is_email(&raw_from_name) { raw_from_name } else { String::new() };
    let from_mbox = Mailbox::new(if from_name.is_empty() { None } else { Some(from_name) }, from_addr);

    let mut to_mboxes = Vec::with_capacity(to_emails.len());
    for addr in to_emails {
        let parsed = parse_address(addr).ok_or_else(|| AppError::bad(format!("El destinatario no es un correo válido: {addr}")))?;
        to_mboxes.push(Mailbox::new(None, parsed));
    }
    let mut cc_mboxes = Vec::with_capacity(cc_emails.len());
    for addr in cc_emails {
        let parsed = parse_address(addr).ok_or_else(|| AppError::bad(format!("El destinatario no es un correo válido: {addr}")))?;
        cc_mboxes.push(Mailbox::new(None, parsed));
    }

    let subject = {
        let s = header_value(&opts.subject);
        if s.is_empty() { "(sin asunto)".to_string() } else { s }
    };

    let domain: String = from
        .split('@')
        .nth(1)
        .unwrap_or("")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-')
        .collect();
    // Un Message-ID con dominio de un buzón público (gmail.com) desde un origen
    // que no es de ese proveedor es una señal clásica de spam: en ese caso se
    // omite y el propio servidor SMTP genera el suyo.
    let message_id = if !domain.is_empty() && !is_public_mailbox(&domain) {
        format!("<{}@{}>", util::random_hex(12), domain)
    } else {
        String::new()
    };

    let mut builder = Message::builder().from(from_mbox).subject(subject);
    for mbox in to_mboxes {
        builder = builder.to(mbox);
    }
    for mbox in cc_mboxes {
        builder = builder.cc(mbox);
    }
    if !opts.reply_to.trim().is_empty() {
        let reply = header_value(&opts.reply_to);
        if !reply.is_empty() {
            builder = builder.raw_header(HeaderValue::new(HeaderName::new_from_ascii_str("Reply-To"), reply));
        }
    }
    if !message_id.is_empty() {
        builder = builder.message_id(Some(message_id.clone()));
    }
    builder = builder.raw_header(HeaderValue::new(HeaderName::new_from_ascii_str("X-Mailer"), MAILER_NAME.to_string()));

    let text = opts.text.clone();
    let html = match &opts.html {
        Some(h) => h.clone(),
        None => text_to_html(&text),
    };
    let alternative = MultiPart::alternative()
        .singlepart(SinglePart::builder().header(header::ContentType::TEXT_PLAIN).body(text))
        .singlepart(SinglePart::builder().header(header::ContentType::TEXT_HTML).body(html));

    let atts: Vec<&MailAttachment> = opts.attachments.iter().filter(|a| !a.data.is_empty()).collect();
    let body = if atts.is_empty() {
        alternative
    } else {
        let mut mixed = MultiPart::mixed().multipart(alternative);
        for (i, a) in atts.iter().enumerate() {
            let raw_name = header_value(&a.nombre);
            let name = if raw_name.is_empty() { format!("adjunto-{}", i + 1) } else { raw_name.replace('"', "") };
            let raw_mime = header_value(&a.mime);
            let mime = if raw_mime.is_empty() { "application/octet-stream".to_string() } else { raw_mime };
            let ctype = ContentType::parse(&mime).unwrap_or_else(|_| {
                ContentType::parse("application/octet-stream").expect("tipo MIME por defecto válido")
            });
            mixed = mixed.singlepart(Attachment::new(name).body(a.data.clone(), ctype));
        }
        mixed
    };

    let message = builder
        .multipart(body)
        .map_err(|e| AppError::bad(format!("No se pudo construir el correo: {e}")))?;

    Ok(BuiltMessage { message, message_id })
}

/* ------------------------------------------------------------------ */
/* Envío                                                               */
/* ------------------------------------------------------------------ */

fn map_smtp_error(err: SmtpError, host: &str, port: u16, secure: bool) -> AppError {
    if let Some(code) = err.status() {
        let number: u16 = code.into();
        let detail = err
            .source()
            .map(|s| s.to_string())
            .unwrap_or_else(|| err.to_string())
            .replace('\n', " ");
        let detail = detail.trim();
        let detail = if detail.is_empty() { "respuesta inesperada" } else { detail };
        let pista = match number {
            535 | 534 => " Revisa la contraseña de aplicación de Gmail (no sirve la contraseña normal).",
            550 | 553 => " El servidor rechazó el remitente o el destinatario.",
            _ => "",
        };
        return AppError::status(502, format!("SMTP {number}: {detail}{pista}"));
    }

    let msg = err.to_string();
    if err.is_timeout() {
        return AppError::status(502, "El servidor SMTP no respondió a tiempo".to_string());
    }
    if msg.contains("STARTTLS is not supported") {
        return AppError::status(502, "El servidor SMTP no ofrece STARTTLS; usa el puerto 465 con cifrado directo.".to_string());
    }
    if err.is_tls() {
        let text = if secure {
            format!("No se pudo conectar con {host}:{port} — {msg}")
        } else {
            format!("No se pudo cifrar la conexión (STARTTLS): {msg}")
        };
        return AppError::status(502, text);
    }
    if msg.starts_with("Connection error") || msg.starts_with("network error") {
        return AppError::status(502, format!("No se pudo conectar con {host}:{port} — {msg}"));
    }
    if err.is_response() {
        return AppError::status(502, format!("SMTP: {msg}"));
    }
    AppError::status(502, format!("Error al enviar el correo: {msg}"))
}

pub async fn send_mail(opts: &MailOptions) -> AppResult<MailResult> {
    let host = {
        let h = header_value(&opts.host);
        if h.is_empty() { DEFAULT_HOST.to_string() } else { h }
    };
    let port = if opts.port == 0 {
        if host.contains("smtp.gmail.com") { 465 } else { 587 }
    } else {
        opts.port
    };
    // Con el puerto por defecto (0) y Gmail se usa TLS directo, como en el JS.
    let secure = opts.secure || (opts.port == 0 && port == 465);
    let user = {
        let u = header_value(&opts.user);
        if u.is_empty() { header_value(&opts.from) } else { u }
    };
    let pass = opts.pass.clone();
    let from = {
        let f = header_value(&opts.from);
        if f.is_empty() { user.clone() } else { f }
    };

    let to_emails = emails_of(&opts.to);
    let cc_emails = emails_of(&opts.cc);
    let mut recipients = to_emails.clone();
    recipients.extend(cc_emails.iter().cloned());

    if !is_email(&from) {
        let shown = if from.is_empty() { "(vacío)".to_string() } else { from.clone() };
        return Err(AppError::bad(format!("El correo del remitente no es válido: {shown}")));
    }
    if recipients.is_empty() {
        return Err(AppError::bad("Falta el destinatario del correo."));
    }
    if let Some(malo) = recipients.iter().find(|r| !is_email(r)) {
        return Err(AppError::bad(format!("El destinatario no es un correo válido: {malo}")));
    }
    if user.is_empty() || pass.is_empty() {
        return Err(AppError::bad(
            "Falta configurar el correo saliente (usuario y contraseña de aplicación) en Ajustes → Correo.",
        ));
    }

    let built = build_message(opts, &from, &to_emails, &cc_emails)?;

    let timeout = Duration::from_millis(if opts.timeout_ms == 0 { DEFAULT_TIMEOUT_MS } else { opts.timeout_ms });
    let transport = if secure {
        AsyncSmtpTransport::<Tokio1Executor>::relay(&host)
    } else {
        AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&host)
    }
    .map_err(|e| AppError::status(502, format!("No se pudo conectar con {host}:{port} — {e}")))?
    .port(port)
    .hello_name(ClientId::Domain("luxegrip.local".to_string()))
    .credentials(Credentials::new(user, pass))
    .timeout(Some(timeout))
    .build();

    transport
        .send(built.message)
        .await
        .map_err(|e| map_smtp_error(e, &host, port, secure))?;

    Ok(MailResult { message_id: built.message_id, destinatarios: recipients })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valida_correos() {
        assert!(is_email("shoyosb@gmail.com"));
        assert!(is_email("  a.b+tag@sub.dominio.com  "));
        assert!(!is_email("sin-arroba.com"));
        assert!(!is_email("a@b"));
        assert!(!is_email("a@b.c"));
        assert!(!is_email("a@.com"));
        assert!(!is_email("a b@c.com"));
        assert!(!is_email("a@b.com,c@d.com"));
        assert!(!is_email(""));
    }

    #[test]
    fn separa_destinatarios() {
        assert_eq!(emails_of(" a@b.com ; c@d.com,, "), vec!["a@b.com", "c@d.com"]);
        assert!(emails_of("  ").is_empty());
    }

    #[test]
    fn escapa_html() {
        assert_eq!(escape_html("a & <b> \"c\""), "a &amp; &lt;b&gt; &quot;c&quot;");
        assert_eq!(
            text_to_html("uno\ndos\n\ntres\n\n\ncuatro"),
            "<p style=\"margin:0 0 12px\">uno<br>dos</p><p style=\"margin:0 0 12px\">tres</p><p style=\"margin:0 0 12px\">cuatro</p>"
        );
    }

    #[test]
    fn limpia_cabeceras() {
        assert_eq!(header_value("Hola\r\nBcc: otro@x.com "), "Hola Bcc: otro@x.com");
        assert!(is_public_mailbox("gmail.com"));
        assert!(!is_public_mailbox("luxegrip.co"));
    }
}
