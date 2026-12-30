use crate::util;
use serde_json::Value;

fn ascii_fold(value: &str) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        let mapped = match ch {
            'á' | 'à' | 'ä' | 'â' | 'Á' | 'À' | 'Ä' | 'Â' => 'a',
            'é' | 'è' | 'ë' | 'ê' | 'É' | 'È' | 'Ë' | 'Ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' | 'Í' | 'Ì' | 'Ï' | 'Î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'Ó' | 'Ò' | 'Ö' | 'Ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' | 'Ú' | 'Ù' | 'Ü' | 'Û' => 'u',
            'ñ' | 'Ñ' => 'n',
            'ç' | 'Ç' => 'c',
            '·' | '•' => '-',
            '—' | '–' => '-',
            '“' | '”' => '"',
            '‘' | '’' => '\'',
            _ => ch,
        };
        if mapped.is_ascii() && !mapped.is_control() { out.push(mapped); } else if mapped != ch { out.push(mapped); }
    }
    out
}

fn pdf_escape(value: &str) -> String {
    ascii_fold(value)
        .replace('\\', "\\\\")
        .replace('(', "\\(")
        .replace(')', "\\)")
}

fn put_text(ops: &mut Vec<String>, x: f64, y: f64, size: f64, font: &str, value: &str) {
    ops.push(format!(
        "BT /{font} {size} Tf 0.122 0.106 0.078 rg 1 0 0 1 {x:.2} {y:.2} Tm ({}) Tj ET",
        pdf_escape(value)
    ));
}

fn put_wrapped(ops: &mut Vec<String>, x: f64, y: f64, size: f64, max_chars: usize, value: &str) -> f64 {
    let clean = ascii_fold(value);
    let words: Vec<&str> = clean.split_whitespace().collect();
    let mut line = String::new();
    let mut lines: Vec<String> = Vec::new();
    for word in words {
        let candidate = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
        if candidate.chars().count() > max_chars && !line.is_empty() {
            lines.push(line);
            line = word.to_string();
        } else {
            line = candidate;
        }
    }
    if !line.is_empty() { lines.push(line); }
    let mut cursor = y;
    for l in lines.into_iter().take(4) {
        put_text(ops, x, cursor, size, "F1", &l);
        cursor -= size * 1.25;
    }
    cursor
}

fn value_text(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => if *b { "Si".to_string() } else { "No".to_string() },
        Some(other) => other.to_string(),
    }
}

pub fn build_guide_pdf(guide: &Value) -> Vec<u8> {
    let g = guide;
    let w = 289.13;
    let h = 430.87;
    let mut ops: Vec<String> = Vec::new();
    // Fondo crema suave.
    ops.push("0.988 0.973 0.933 rg 0 0 289.13 430.87 re f".to_string());
    // Doble marco dorado.
    ops.push("0.776 0.631 0.357 RG 1.4 w 7.37 7.37 274.39 416.13 re S".to_string());
    ops.push("0.776 0.631 0.357 RG 0.45 w 10.2 10.2 268.73 410.47 re S".to_string());

    let serie = {
        let s = util::s(g, "serie");
        if s.is_empty() { util::s(g, "numero") } else { s }
    };
    let guia = { let s = util::s(g, "guia"); if s.is_empty() { util::s(g, "codigo") } else { s } };
    let carrier = util::s(g, "transportista");
    let servicio = util::s(g, "servicio");
    let estado = util::s(g, "estado");
    let destino_raw = g.get("destino").cloned().unwrap_or(Value::Null);
    let origen_raw = g.get("origen").cloned().unwrap_or(Value::Null);
    let dest_nombre = if destino_raw.is_object() {
        let cuenta = util::s(&destino_raw, "cuenta");
        let contacto = util::s(&destino_raw, "contacto");
        if !cuenta.is_empty() { cuenta } else { contacto }
    } else { value_text(Some(&destino_raw)) };
    let dest_linea = if destino_raw.is_object() {
        let parts = [util::s(&destino_raw, "linea1"), util::s(&destino_raw, "ciudad"), util::s(&destino_raw, "pais")]
            .into_iter().filter(|x| !x.trim().is_empty()).collect::<Vec<_>>();
        parts.join(" · ")
    } else { String::new() };
    let origen_nombre = if origen_raw.is_object() {
        { let n = util::s(&origen_raw, "nombre"); if n.is_empty() { "Luxe Grip".to_string() } else { n } }
    } else { "Luxe Grip".to_string() };
    let tracking = { let u = util::s(g, "trackingUrl"); if u.is_empty() { util::s(g, "tracking_url") } else { u } };
    let items = util::s(g, "items");
    let peso = value_text(g.get("peso"));
    let eta = { let e = util::s(g, "eta"); e.chars().take(10).collect::<String>() };
    let created = { let c = util::s(g, "creado"); c.chars().take(10).collect::<String>() };

    put_text(&mut ops, 18.4, h - 42.0, 17.0, "F2", "LUXE GRIP");
    put_text(&mut ops, 18.4, h - 56.0, 8.5, "F1", "GUIA DE ENVIO / SHIPPING LABEL");
    put_text(&mut ops, w - 18.4 - 90.0, h - 44.0, 11.0, "F2", &format!("{} {}", carrier, servicio).trim().to_string());
    ops.push("0.776 0.631 0.357 RG 0.8 w 18.4 356.0 m 270.7 356.0 l S".to_string());

    put_text(&mut ops, 18.4, 338.0, 8.0, "F1", "SERIE / WAYBILL");
    put_text(&mut ops, 18.4, 323.0, 14.0, "F2", &serie);
    put_text(&mut ops, 18.4, 305.0, 8.0, "F1", "NUMERO DE GUIA / TRACKING NUMBER");
    put_text(&mut ops, 18.4, 288.0, 16.0, "F2", &guia);
    ops.push("0.93 0.90 0.82 rg 18.4 258.0 252.3 20.0 re f".to_string());
    put_text(&mut ops, 23.0, 264.0, 9.0, "F2", &format!("Estado: {}", if estado.is_empty() { "Registrado" } else { &estado }));

    put_text(&mut ops, 18.4, 241.0, 8.0, "F1", "DESTINO / SHIP TO");
    put_text(&mut ops, 18.4, 228.0, 10.5, "F2", &dest_nombre);
    let mut y = put_wrapped(&mut ops, 18.4, 214.0, 9.0, 42, &dest_linea);
    y -= 4.0;

    put_text(&mut ops, 18.4, y - 4.0, 8.0, "F1", "ORIGEN / FROM");
    let origen_linea = if origen_raw.is_object() {
        [util::s(&origen_raw, "linea1"), util::s(&origen_raw, "ciudad"), util::s(&origen_raw, "pais")]
            .into_iter().filter(|x| !x.trim().is_empty()).collect::<Vec<_>>().join(" · ")
    } else { String::new() };
    put_text(&mut ops, 18.4, y - 17.0, 10.5, "F2", &origen_nombre);
    y = put_wrapped(&mut ops, 18.4, y - 30.0, 9.0, 42, &origen_linea);
    y -= 12.0;

    ops.push("0.776 0.631 0.357 RG 0.8 w 18.4 160.0 m 270.7 160.0 l S".to_string());
    put_text(&mut ops, 18.4, 146.0, 8.0, "F1", "CONTENIDO / ITEMS");
    put_wrapped(&mut ops, 18.4, 133.0, 9.0, 42, &items);
    put_text(&mut ops, 18.4, 92.0, 8.0, "F1", "PESO / WEIGHT");
    put_text(&mut ops, 18.4, 79.0, 9.5, "F2", &peso);
    put_text(&mut ops, 132.0, 92.0, 8.0, "F1", "FECHA / DATE");
    put_text(&mut ops, 132.0, 79.0, 9.5, "F2", &if eta.is_empty() { created } else { eta });

    put_text(&mut ops, 18.4, 48.0, 8.0, "F1", "RASTREO / TRACK");
    let mut url = tracking.clone();
    if url.is_empty() { url = format!("https://tools.usps.com/go/TrackConfirmAction?tLabels={}", guia); }
    put_wrapped(&mut ops, 18.4, 36.0, 7.0, 52, &url);
    put_text(&mut ops, 18.4, 16.0, 6.5, "F1", "Luxe Grip · Guia generada por el CRM");

    let content = ops.join("\n");
    let content_bytes = content.as_bytes();
    let mut out: Vec<u8> = Vec::new();
    let mut offsets: Vec<usize> = Vec::new();
    out.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
    let mut push_obj = |id: usize, body: &[u8]| {
        let _ = id;
        offsets.push(out.len());
        out.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    };
    push_obj(1, b"<< /Type /Catalog /Pages 2 0 R >>");
    push_obj(2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>");
    push_obj(3, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 289.13 430.87] /Resources << /Font << /F1 4 0 R /F2 5 0 R >> >> /Contents 6 0 R >>");
    push_obj(4, b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>");
    push_obj(5, b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>");
    let stream_header = format!("<< /Length {} >>\nstream\n", content_bytes.len());
    offsets.push(out.len());
    out.extend_from_slice(b"6 0 obj\n");
    out.extend_from_slice(stream_header.as_bytes());
    out.extend_from_slice(content_bytes);
    out.extend_from_slice(b"\nendstream\nendobj\n");
    let xref_start = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n", offsets.len() + 1).as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n");
    for off in &offsets { out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes()); }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n", offsets.len() + 1, xref_start).as_bytes());
    out
}
