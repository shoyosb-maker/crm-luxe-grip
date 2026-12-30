use crate::config;
use crate::db;
use crate::error::{AppError, AppResult};
use crate::users::{self, Actor};
use crate::util;
use rusqlite::params;
use serde_json::{json, Map, Value};

const CUSTOMER_STAGES: &[(&str, &str, &str)] = &[
    ("por_contactar", "Por contactar", "#5DE6FF"),
    ("contactado", "Contactado", "#7FB3FF"),
    ("en_conversacion", "En conversación", "#FFC174"),
    ("cotizacion", "Cotización enviada", "#C4B5FD"),
    ("ganado", "Recompra ganada", "#56E5A9"),
    ("sin_interes", "Sin interés", "#FFB4AB"),
];

fn norm_key(value: &str) -> String {
    value.to_lowercase().chars().map(|c| match c { 'á'|'à'|'ä'|'â' => 'a', 'é'|'è'|'ë'|'ê' => 'e', 'í'|'ì'|'ï'|'î' => 'i', 'ó'|'ò'|'ö'|'ô' => 'o', 'ú'|'ù'|'ü'|'û' => 'u', 'ñ' => 'n', _ => c }).filter(|c| !matches!(c, '\u{0300}'..='\u{036f}')).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}
fn text_of(v: Option<&Value>, max: usize) -> String { util::text(v.map(util::js_string).unwrap_or_default(), max) }
fn usd_text(v: f64) -> String {
    let rounded = util::round2(v);
    let s = format!("{:.2}", rounded.abs());
    let (int_part, dec) = s.split_once('.').unwrap_or(("0", "00"));
    let mut with_commas = String::new();
    for (i, c) in int_part.chars().enumerate() { if i > 0 && (int_part.len() - i) % 3 == 0 { with_commas.push(','); } with_commas.push(c); }
    format!("{}{}.{}", if rounded < 0.0 { "-" } else { "" }, with_commas, dec)
}
fn flag() -> i64 { config::env_flag() }
fn audit(actor: Option<&Actor>, accion: &str, entidad: &str, entidad_id: &str, detalle: &str) {
    let (id, name) = match actor { Some(a) => (a.id.clone(), a.nombre.clone()), None => (String::new(), "Sistema".to_string()) };
    let _ = db::execute("INSERT INTO audit_log (actor_id, actor, accion, entidad, entidad_id, detalle, ts) VALUES (?, ?, ?, ?, ?, ?, ?)", params![id, name, accion, entidad, entidad_id, detalle, util::now_iso()]);
}
fn initials_of(name: &str) -> String {
    let parts: Vec<&str> = name.split_whitespace().collect();
    if parts.is_empty() { return "—".to_string(); }
    if parts.len() == 1 { return parts[0].chars().take(2).collect::<String>().to_uppercase(); }
    format!("{}{}", parts[0].chars().next().unwrap_or(' '), parts[parts.len()-1].chars().next().unwrap_or(' ')).to_uppercase()
}

fn orders_all_for_env() -> AppResult<Vec<Value>> {
    let rows = db::query_all("SELECT * FROM custom_orders WHERE is_demo = ? ORDER BY created_at", params![flag()])?;
    let pays = db::query_all("SELECT order_id, COALESCE(SUM(monto),0) AS total FROM order_payments WHERE is_demo = ? GROUP BY order_id", params![flag()])?;
    let mut totals: Map<String, Value> = Map::new();
    for p in pays { totals.insert(util::s(&p,"order_id"), json!(util::round2(util::n(&p,"total")))); }
    let mut out = Vec::new();
    for row in rows {
        let cantidad = util::n(&row,"cantidad").max(1.0);
        let precio = util::n(&row,"precio").max(0.0);
        let anticipo = util::n(&row,"anticipo").max(0.0);
        let total = util::round2(if util::n(&row,"precio_total") > 0.0 { util::n(&row,"precio_total") } else { precio * cantidad });
        let abonado = totals.get(&util::s(&row,"id")).and_then(|v| v.as_f64()).unwrap_or(0.0);
        let cobrado = util::round2(if abonado > 0.0 { abonado } else { anticipo });
        let saldo = util::round2(total - cobrado);
        let costo_total = util::round2(util::n(&row,"costo_productos") + util::n(&row,"costo_envio") + util::n(&row,"otros_costos"));
        let estado = { let e = util::s(&row,"estado"); if e.is_empty() { "Recibido".to_string() } else { e } };
        let situacion = if saldo <= 0.0 { "Pagado".to_string() } else if estado == "Enviado" { "Revisar cobro".to_string() } else if estado == "Listo" { "Listo para cobrar".to_string() } else { "Saldo normal / proceso".to_string() };
        let numero_txt = { let n = util::s(&row,"numero"); if n.is_empty() { format!("#{}", util::s(&row,"id")) } else { n } };
        let origen_txt = { let o = util::s(&row,"origen"); if o.is_empty() { "Manual".to_string() } else { o } };
        out.push(json!({
            "id": util::s(&row,"id"), "numero": numero_txt, "accountId": util::s(&row,"account_id"), "cuenta": util::s(&row,"cuenta"), "contacto": util::s(&row,"contacto"), "producto": util::s(&row,"producto"), "material": util::s(&row,"material"), "detalle": util::s(&row,"detalle"), "cantidad": cantidad, "precio": precio, "total": total, "cobrado": cobrado, "saldo": saldo, "situacionCobro": situacion, "costoTotal": costo_total, "utilidad": util::round2(total - costo_total), "estado": estado, "estadoProduccion": util::s(&row,"estado_produccion"), "fechaVenta": util::s(&row,"fecha_venta"), "created_at": util::s(&row,"created_at"), "origen": origen_txt, "proveedor": util::s(&row,"proveedor"), "fechaEnviadaFabricar": util::s(&row,"fecha_enviada_fabricar")
        }));
    }
    Ok(out)
}

fn payments_by_order() -> Map<String, Value> {
    let rows = db::query_all("SELECT * FROM order_payments WHERE is_demo = ? ORDER BY fecha_pago, id", params![flag()]).unwrap_or_default();
    let mut map = Map::new();
    for r in rows {
        let order_id = util::s(&r,"order_id");
        let view = json!({"id": util::s(&r,"id"), "orderId": order_id, "fechaPago": util::s(&r,"fecha_pago"), "monto": util::round2(util::n(&r,"monto")), "metodo": util::s(&r,"metodo"), "referencia": util::s(&r,"referencia"), "registradoPor": util::s(&r,"registrado_por"), "nota": util::s(&r,"nota")});
        map.entry(order_id).or_insert_with(|| Value::Array(vec![])).as_array_mut().unwrap().push(view);
    }
    map
}

fn build_study(account: &Value, orders: &[Value], payments: &Map<String, Value>) -> Value {
    let pedidos = orders.len() as i64;
    let fecha_de = |o: &Value| -> String { let f = util::s(o,"fechaVenta"); if !f.is_empty() { f } else { util::s(o,"created_at").chars().take(10).collect() } };
    let sum = |key: &str| util::round2(orders.iter().map(|o| util::n(o,key)).sum::<f64>());
    let ventas = sum("total"); let cobrado = sum("cobrado"); let saldo = sum("saldo"); let costos = sum("costoTotal"); let utilidad = sum("utilidad");
    let piezas: i64 = orders.iter().map(|o| util::n(o,"cantidad") as i64).sum();
    let ticket = if pedidos > 0 { util::round2(ventas / pedidos as f64) } else { 0.0 };
    let pct_cobrado = if ventas > 0.0 { util::round2((cobrado / ventas) * 100.0) } else { 0.0 };
    let margen_pct = if ventas > 0.0 { util::round2((utilidad / ventas) * 100.0) } else { 0.0 };
    let mut fechas: Vec<String> = orders.iter().map(fecha_de).filter(|f| !f.is_empty()).collect(); fechas.sort();
    let primera = fechas.first().cloned().unwrap_or_default(); let ultima = fechas.last().cloned().unwrap_or_default();
    let today = util::today_iso();
    let dias_ultima: Option<i64> = if ultima.is_empty() { None } else { util::days_between(&ultima, &today).map(|d| d.max(0)) };
    let dias_cliente: Option<i64> = if primera.is_empty() { None } else { util::days_between(&primera, &today).map(|d| d.max(0)) };
    let mut uniq = fechas.clone(); uniq.dedup();
    let frecuencia: Option<i64> = if uniq.len() > 1 { util::days_between(&uniq[0], &uniq[uniq.len()-1]).map(|d| ((d as f64 / (uniq.len() as f64 - 1.0)).round() as i64).max(1)) } else { None };
    let mut prod_map: Map<String, Value> = Map::new(); let mut met_map: Map<String, Value> = Map::new(); let mut actividades: Vec<Value> = Vec::new();
    for o in orders {
        let pkey = { let p = util::s(o,"producto").trim().to_string(); if p.is_empty() { "Sin producto".to_string() } else { p } };
        let entry = prod_map.entry(pkey.clone()).or_insert_with(|| json!({"nombre": pkey, "pedidos": 0, "piezas": 0, "ventas": 0.0}));
        entry["pedidos"] = json!(util::n(entry,"pedidos") as i64 + 1); entry["piezas"] = json!(util::n(entry,"piezas") as i64 + util::n(o,"cantidad") as i64); entry["ventas"] = json!(util::round2(util::n(entry,"ventas") + util::n(o,"total")));
        let mut pagos = payments.get(&util::s(o,"id")).and_then(|v| v.as_array()).cloned().unwrap_or_default();
        if pagos.is_empty() && util::n(o,"cobrado") > 0.0 { pagos.push(json!({"id":"","fechaPago":fecha_de(o),"monto":util::n(o,"cobrado"),"metodo":"Anticipo","referencia":"","registradoPor":""})); }
        for pay in &pagos {
            let mkey = { let m = util::s(pay,"metodo").trim().to_string(); if m.is_empty() { "Sin método".to_string() } else { m } };
            let met = met_map.entry(mkey.clone()).or_insert_with(|| json!({"nombre": mkey, "pagos": 0, "total": 0.0}));
            met["pagos"] = json!(util::n(met,"pagos") as i64 + 1); met["total"] = json!(util::round2(util::n(met,"total") + util::n(pay,"monto")));
        }
        let fecha_pedido = fecha_de(o);
        let detalle_pedido = [util::text(util::s(o,"detalle"),500), format!("{}{}", util::n(o,"cantidad") as i64, if util::n(o,"cantidad") as i64 == 1 { " pieza" } else { " piezas" }), usd_text(util::n(o,"total"))].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ");
        actividades.push(json!({"tipo":"pedido","titulo":format!("Pedido {} · {}", util::s(o,"numero"), util::s(o,"producto")),"detalle":detalle_pedido,"fecha": if fecha_pedido.is_empty() { util::s(o,"created_at") } else { format!("{fecha_pedido}T12:00:00.000Z") },"soloFecha":true,"actor":util::s(o,"origen"),"canal":"Pedido","estado": if util::s(o,"estado") == "Enviado" { "recibido" } else { "pendiente" }}));
        for pay in &pagos {
            let pago_id = util::s(pay,"id"); let metodo = util::s(pay,"metodo"); let refe = util::s(pay,"referencia"); let reg = util::s(pay,"registradoPor");
            let mut det = usd_text(util::n(pay,"monto")); if !refe.is_empty() { det.push_str(&format!(" · {refe}")); } if !reg.is_empty() { det.push_str(&format!(" · Registró {reg}")); }
            actividades.push(json!({"tipo":"pago","titulo":format!("Abono {}{}", if pago_id.is_empty() { String::new() } else { format!("{pago_id} · ") }, metodo),"detalle":det,"fecha": if util::s(pay,"fechaPago").is_empty() { util::s(o,"created_at") } else { format!("{}T12:00:00.000Z", util::s(pay,"fechaPago")) },"soloFecha":true,"actor": if reg.is_empty() { "Sistema".to_string() } else { reg },"canal": if metodo.is_empty() { "Abono".to_string() } else { metodo },"estado":"recibido"}));
        }
        if !util::s(o,"fechaEnviadaFabricar").is_empty() || !util::s(o,"proveedor").is_empty() {
            let fecha_fab = { let f = util::s(o,"fechaEnviadaFabricar"); if f.is_empty() { fecha_pedido.clone() } else { f } };
            let prov = util::s(o,"proveedor"); let estado_prod = { let e = util::s(o,"estadoProduccion"); if e.is_empty() { util::s(o,"estado") } else { e } };
            actividades.push(json!({"tipo":"produccion","titulo":format!("Enviado a fabricar{}", if prov.is_empty() { String::new() } else { format!(" · {prov}") }),"detalle":format!("Pedido {} · {}", util::s(o,"numero"), estado_prod),"fecha": if fecha_fab.is_empty() { util::s(o,"created_at") } else { format!("{fecha_fab}T12:00:00.000Z") },"soloFecha":true,"actor": if prov.is_empty() { "Taller".to_string() } else { prov },"canal":"Producción","estado":"pendiente"}));
        }
    }
    actividades.sort_by(|a,b| util::s(b,"fecha").cmp(&util::s(a,"fecha")));
    let mut productos: Vec<Value> = prod_map.into_values().collect(); productos.sort_by(|a,b| util::n(b,"ventas").partial_cmp(&util::n(a,"ventas")).unwrap_or(std::cmp::Ordering::Equal).then(util::n(b,"pedidos").partial_cmp(&util::n(a,"pedidos")).unwrap_or(std::cmp::Ordering::Equal)));
    let mut metodos: Vec<Value> = met_map.into_values().collect(); metodos.sort_by(|a,b| util::n(b,"pagos").partial_cmp(&util::n(a,"pagos")).unwrap_or(std::cmp::Ordering::Equal).then(util::n(b,"total").partial_cmp(&util::n(a,"total")).unwrap_or(std::cmp::Ordering::Equal)));
    let prod_fav = productos.first().map(|p| util::s(p,"nombre")).unwrap_or_default();
    let met_fav = metodos.first().map(|m| util::s(m,"nombre")).unwrap_or_default();
    let estado_cobro = if pedidos == 0 { "Sin compras" } else if saldo <= 0.005 { "Pagado" } else if cobrado > 0.0 { "Con saldo" } else { "Sin abono" };
    let en_pausa = pedidos > 0 && dias_ultima.map(|d| d > 45).unwrap_or(false);
    let segmento = if pedidos == 0 { "Sin compras" } else if en_pausa { "En pausa" } else if ventas >= 1000.0 || pedidos >= 3 { "VIP" } else if pedidos >= 2 { "Recurrente" } else if dias_ultima.map(|d| d <= 14).unwrap_or(false) { "Nuevo" } else { "Activo" };
    let score = if pedidos == 0 { 0 } else {
        let dias = dias_ultima.unwrap_or(999);
        let recencia = if dias <= 7 { 30 } else if dias <= 14 { 25 } else if dias <= 30 { 18 } else if dias <= 45 { 10 } else { 0 };
        let frecuencia = if pedidos >= 3 { 25 } else if pedidos == 2 { 18 } else { 8 };
        let valor = if ventas >= 1000.0 { 25 } else if ventas >= 700.0 { 20 } else if ventas >= 390.0 { 12 } else { 8 };
        let cobro = if pct_cobrado >= 99.5 { 20 } else if pct_cobrado >= 75.0 { 16 } else if pct_cobrado >= 49.0 { 12 } else if pct_cobrado > 0.0 { 6 } else { 0 };
        (recencia + frecuencia + valor + cobro).clamp(0, 100)
    };
    let riesgo = if pedidos == 0 { "sin historial" } else if score >= 70 { "bajo" } else if score >= 50 { "medio" } else { "alto" };
    let mut alertas: Vec<String> = Vec::new();
    if pedidos == 0 { alertas.push("Aún no tiene compras registradas.".into()); }
    if saldo < -0.005 { alertas.push(format!("Cobrado {} supera el total de {}: hay un sobrepago de {} por revisar.", usd_text(cobrado), usd_text(ventas), usd_text(-saldo))); }
    if pedidos > 0 && saldo > 0.005 { alertas.push(format!("Saldo por cobrar: {} ({}% del total comprado).", usd_text(saldo), util::round2(100.0 - pct_cobrado))); }
    if en_pausa { alertas.push(format!("Sin compras desde hace {} días (última compra: {}).", dias_ultima.unwrap_or(0), ultima)); }
    let label = match segmento { "VIP" => "VIP", "Recurrente" => "recurrente", "Nuevo" => "nuevo", "Activo" => "activo", "En pausa" => "en pausa", _ => "sin compras" };
    let resumen = if pedidos == 0 { "Cliente en la cartera sin compras registradas todavía.".to_string() } else {
        let mut partes = vec![format!("Cliente {} con {} pedido{} por {}.", label, pedidos, if pedidos == 1 { "" } else { "s" }, usd_text(ventas)), format!("Ticket promedio {}; cobrado {} ({}% del total) y saldo {}.", usd_text(ticket), usd_text(cobrado), pct_cobrado, usd_text(saldo))];
        if !met_fav.is_empty() { partes.push(format!("Método de pago preferido: {met_fav}.")); }
        if !prod_fav.is_empty() { partes.push(format!("Producto favorito: {prod_fav}.")); }
        if let Some(f) = frecuencia { partes.push(format!("Frecuencia de compra: cada {f} días.")); }
        if let Some(d) = dias_ultima { partes.push(format!("Última compra hace {d} día{}.", if d == 1 { "" } else { "s" })); }
        partes.join(" ")
    };
    let recomendacion = if pedidos == 0 { "Registrar el primer pedido o una cotización y programar seguimiento." } else if saldo < -0.005 { "Revisar el sobrepago y corregir el monto del pedido antes de cerrar la cobranza." } else if en_pausa { "Reactivar al cliente: contactar para una nueva compra y conocer la razón de la pausa." } else if segmento == "VIP" { "Cuenta prioritaria: atención preferente, seguimiento cercano y oferta de productos complementarios." } else if segmento == "Recurrente" { "Ofrecer recompra o productos complementarios para aumentar el ticket promedio." } else if segmento == "Nuevo" { "Primera compra reciente: confirmar entrega, pedir opinión y solicitar referidos." } else { "Dar seguimiento a la entrega y programar la recompra." };
    json!({"accountId": util::s(account,"id"), "pedidos": pedidos, "piezas": piezas, "ventas": ventas, "cobrado": cobrado, "saldo": saldo, "costos": costos, "utilidad": utilidad, "margenPct": margen_pct, "ticketPromedio": ticket, "pctCobrado": pct_cobrado, "primeraCompra": primera, "ultimaCompra": ultima, "diasDesdeUltima": dias_ultima, "diasComoCliente": dias_cliente, "frecuenciaDias": frecuencia, "estadoCobro": estado_cobro, "segmento": segmento, "enPausa": en_pausa, "score": score, "riesgo": riesgo, "productoFavorito": prod_fav, "metodoFavorito": met_fav, "productos": productos, "metodos": metodos, "alertas": alertas, "resumen": resumen, "recomendacion": recomendacion, "actividades": actividades, "ranking": 0, "participacion": 0.0})
}

fn accounts_study_data() -> AppResult<Value> {
    let accounts = db::query_all("SELECT * FROM accounts WHERE is_demo = ? ORDER BY nombre COLLATE NOCASE", params![flag()])?;
    let orders = orders_all_for_env()?;
    let pays = payments_by_order();
    let mut entries: Vec<(Value, Vec<Value>, Value)> = Vec::new();
    for account in accounts {
        let id = util::s(&account,"id"); let name_key = norm_key(&util::s(&account,"nombre"));
        let list: Vec<Value> = orders.iter().filter(|o| { let aid = util::s(o,"accountId"); if !aid.is_empty() { aid == id } else { norm_key(&util::s(o,"cuenta")) == name_key } }).cloned().collect();
        let study = build_study(&account, &list, &pays);
        entries.push((account, list, study));
    }
    let totals = {
        let mut t = json!({"clientes": entries.len(), "conCompras":0, "sinCompras":0, "pedidos":0, "piezas":0, "ventas":0.0, "cobrado":0.0, "saldo":0.0, "costos":0.0, "utilidad":0.0, "ticketPromedio":0.0, "pctCobrado":0.0, "margenPct":0.0, "clientesConSaldo":0});
        for (_,_,st) in &entries {
            let p = util::n(st,"pedidos") as i64;
            if p > 0 { t["conCompras"] = json!(util::n(&t,"conCompras") as i64 + 1); } else { t["sinCompras"] = json!(util::n(&t,"sinCompras") as i64 + 1); }
            t["pedidos"] = json!(util::n(&t,"pedidos") as i64 + p); t["piezas"] = json!(util::n(&t,"piezas") as i64 + util::n(st,"piezas") as i64);
            for k in ["ventas","cobrado","saldo","costos","utilidad"] { t[k] = json!(util::round2(util::n(&t,k) + util::n(st,k))); }
            if util::n(st,"saldo") > 0.005 { t["clientesConSaldo"] = json!(util::n(&t,"clientesConSaldo") as i64 + 1); }
        }
        let pedidos = util::n(&t,"pedidos"); let ventas = util::n(&t,"ventas");
        t["ticketPromedio"] = json!(if pedidos > 0.0 { util::round2(ventas / pedidos) } else { 0.0 });
        t["pctCobrado"] = json!(if ventas > 0.0 { util::round2((util::n(&t,"cobrado") / ventas) * 100.0) } else { 0.0 });
        t["margenPct"] = json!(if ventas > 0.0 { util::round2((util::n(&t,"utilidad") / ventas) * 100.0) } else { 0.0 });
        t
    };
    let mut ranked = entries.clone();
    ranked.sort_by(|a,b| util::n(&b.2,"ventas").partial_cmp(&util::n(&a.2,"ventas")).unwrap_or(std::cmp::Ordering::Equal).then(util::n(&b.2,"pedidos").partial_cmp(&util::n(&a.2,"pedidos")).unwrap_or(std::cmp::Ordering::Equal)).then(util::s(&a.0,"nombre").to_lowercase().cmp(&util::s(&b.0,"nombre").to_lowercase())));
    for (i,(_,_,st)) in ranked.iter_mut().enumerate() {
        st["ranking"] = json!(if util::n(st,"ventas") > 0.0 { (i + 1) as i64 } else { 0 });
        st["participacion"] = json!(if util::n(&totals,"ventas") > 0.0 { util::round2((util::n(st,"ventas") / util::n(&totals,"ventas")) * 100.0) } else { 0.0 });
    }
    let total_ventas = util::n(&totals,"ventas"); let n = entries.len() as f64;
    let segments: Vec<Value> = ["VIP","Recurrente","Nuevo","Activo","En pausa","Sin compras"].iter().map(|seg| {
        let list: Vec<&Value> = ranked.iter().filter(|(_,_,st)| util::s(st,"segmento") == *seg).map(|x| &x.2).collect();
        let ventas = util::round2(list.iter().map(|st| util::n(st,"ventas")).sum::<f64>());
        json!({"nombre": seg, "clientes": list.len(), "ventas": ventas, "pctClientes": if n > 0.0 { util::round2((list.len() as f64 / n) * 100.0) } else { 0.0 }, "pctVentas": if total_ventas > 0.0 { util::round2((ventas / total_ventas) * 100.0) } else { 0.0 }})
    }).collect();
    Ok(json!({"entries": entries, "ranked": ranked, "totals": totals, "segments": segments, "fechaCorte": util::today_iso()}))
}

pub fn accounts_list() -> AppResult<Value> {
    let rows = db::query_all("SELECT * FROM accounts WHERE is_demo = ? ORDER BY nombre COLLATE NOCASE", params![flag()])?;
    Ok(Value::Array(rows.iter().map(|a| json!({"id": util::s(a,"id"), "nombre": util::s(a,"nombre"), "industria": util::s(a,"industria"), "tamano": util::s(a,"tamano"), "direccion": util::s(a,"direccion"), "ciudad": util::s(a,"ciudad"), "estado": util::s(a,"estado"), "zip": util::s(a,"zip"), "ubicacionEstimada": util::truthy(a.get("ubicacion_estimada")), "contacto": util::s(a,"contacto"), "telefono": util::s(a,"telefono"), "salud": util::n(a,"salud") as i64, "arr": util::n(a,"arr"), "riesgo": util::s(a,"riesgo"), "owner": util::s(a,"owner"), "ownerId": util::s(a,"owner_id"), "email": util::s(a,"email"), "taxId": util::s(a,"tax_id"), "tipo": util::s(a,"tipo"), "tags": util::s(a,"tags"), "notas": util::s(a,"notas")})).collect()))
}
pub fn accounts_study() -> AppResult<Value> {
    let data = accounts_study_data()?;
    let accounts: Vec<Value> = data["ranked"].as_array().cloned().unwrap_or_default().iter().map(|e| { let a=&e[0]; let s=&e[2]; json!({"id":util::s(a,"id"),"nombre":util::s(a,"nombre"),"contacto":util::s(a,"contacto"),"telefono":util::s(a,"telefono"),"ciudad":util::s(a,"ciudad"),"estado":util::s(a,"estado"),"ubicacionEstimada":util::truthy(a.get("ubicacion_estimada")),"owner":util::s(a,"owner"),"tipo":util::s(a,"tipo"),"pedidos":s["pedidos"],"piezas":s["piezas"],"ventas":s["ventas"],"cobrado":s["cobrado"],"saldo":s["saldo"],"costos":s["costos"],"utilidad":s["utilidad"],"margenPct":s["margenPct"],"ticketPromedio":s["ticketPromedio"],"pctCobrado":s["pctCobrado"],"primeraCompra":s["primeraCompra"],"ultimaCompra":s["ultimaCompra"],"diasDesdeUltima":s["diasDesdeUltima"],"frecuenciaDias":s["frecuenciaDias"],"segmento":s["segmento"],"enPausa":s["enPausa"],"riesgo":s["riesgo"],"score":s["score"],"estadoCobro":s["estadoCobro"],"metodoFavorito":s["metodoFavorito"],"productoFavorito":s["productoFavorito"],"ranking":s["ranking"],"participacion":s["participacion"]}) }).collect();
    Ok(json!({"ok":true,"fechaCorte":data["fechaCorte"],"totals":data["totals"],"segments":data["segments"],"accounts":accounts}))
}

fn addresses_for(account_id: &str) -> Vec<Value> {
    db::query_all("SELECT * FROM account_addresses WHERE account_id = ? ORDER BY predeterminada DESC, created_at", params![account_id]).unwrap_or_default().iter().map(|r| json!({"id":util::s(r,"id"),"tipo":util::s(r,"tipo"),"etiqueta":util::s(r,"etiqueta"),"linea1":util::s(r,"linea1"),"linea2":util::s(r,"linea2"),"ciudad":util::s(r,"ciudad"),"estado":util::s(r,"estado"),"zip":util::s(r,"zip"),"pais":util::s(r,"pais"),"predeterminada":util::truthy(r.get("predeterminada"))})).collect()
}
fn latest_ai_analysis(account_id: &str) -> Value {
    let Ok(Some(row)) = db::query_one("SELECT * FROM account_ai_analysis WHERE account_id = ? AND is_demo = ?", params![account_id, flag()]) else { return Value::Null; };
    let parsed: Value = serde_json::from_str(&util::s(&row,"contenido")).unwrap_or_else(|_| json!({"resumen": util::s(&row,"contenido")}));
    let mut obj = match &parsed { Value::Object(m) => m.clone(), _ => Map::new() };
    for (k, v) in [("resumen",""),("perfil",""),("comportamiento_compra",""),("comportamiento_pago","")] { obj.entry(k.to_string()).or_insert_with(|| json!(v)); }
    for k in ["oportunidades","alertas","productos_sugeridos","acciones"] { obj.entry(k.to_string()).or_insert_with(|| json!([])); }
    let modelo_txt = { let m=util::s(&row,"modelo"); if m.is_empty() { util::s(&parsed,"modelo") } else { m } };
    obj.insert("modelo".into(), json!(modelo_txt));
    obj.insert("generadoConIA".into(), json!(util::truthy(row.get("generado_con_ia"))));
    obj.insert("actualizadoAt".into(), json!(util::s(&row,"actualizado_at")));
    obj.entry("motivo".to_string()).or_insert_with(|| json!(util::s(&parsed,"motivo")));
    Value::Object(obj)
}
fn env_row(table: &str, id: &str, label: &str) -> AppResult<Value> {
    let row = db::query_one(&format!("SELECT * FROM {table} WHERE id = ?"), params![id])?.ok_or_else(|| AppError::bad(format!("{label} no encontrado")))?;
    if util::truthy(row.get("is_demo")) != !config::real_mode() { return Err(AppError::bad(format!("{label} pertenece al otro entorno ({})", if util::truthy(row.get("is_demo")) { "simulación" } else { "real" }))); }
    Ok(row)
}
pub fn account_detail(payload: &Value) -> AppResult<Value> {
    let id = { let x = util::s(payload,"id"); if x.is_empty() { let y = util::s(payload,"accountId"); if y.is_empty() { util::s(payload,"account_id") } else { y } } else { x } };
    let row = env_row("accounts", &id, "Cuenta")?;
    let aid = util::s(&row,"id"); let nombre = util::s(&row,"nombre");
    let quotes_rows = db::query_all("SELECT * FROM quotes WHERE (account_id = ? OR cuenta = ?) ORDER BY created_at DESC", params![aid, nombre])?;
    let mut quotes = Vec::new();
    for q in quotes_rows {
        if config::real_mode() && util::truthy(q.get("is_demo")) { continue; }
        let items = db::query_all("SELECT * FROM quote_items WHERE quote_id = ? ORDER BY orden", params![util::s(&q,"id")])?;
        let subtotal: f64 = items.iter().map(|it| util::n(it,"cantidad") * util::n(it,"precio")).sum();
        let desc = util::n(&q,"descuento").clamp(0.0,100.0);
        let total = util::round2(subtotal - util::round2(subtotal * desc / 100.0) + util::n(&q,"envio").max(0.0));
        quotes.push(json!({"id":util::s(&q,"id"),"numero":util::s(&q,"numero"),"estado":util::s(&q,"estado"),"total":total}));
    }
    let all_orders = orders_all_for_env()?;
    let mut orders: Vec<Value> = all_orders.iter().filter(|o| { let oa = util::s(o,"accountId"); if !oa.is_empty() { oa == aid } else { util::s(o,"cuenta").to_lowercase() == nombre.to_lowercase() } }).cloned().collect();
    let fecha_key = |o: &Value| -> String { let f = util::s(o,"fechaVenta"); if f.is_empty() { util::s(o,"created_at").chars().take(10).collect() } else { f } };
    orders.sort_by(|a,b| fecha_key(b).cmp(&fecha_key(a)).then(util::s(b,"id").cmp(&util::s(a,"id"))));
    let finance = json!({"pedidos":orders.len(),"ventas":util::round2(orders.iter().map(|o| util::n(o,"total")).sum::<f64>()),"cobrado":util::round2(orders.iter().map(|o| util::n(o,"cobrado")).sum::<f64>()),"saldo":util::round2(orders.iter().map(|o| util::n(o,"saldo")).sum::<f64>()),"costos":util::round2(orders.iter().map(|o| util::n(o,"costoTotal")).sum::<f64>()),"utilidad":util::round2(orders.iter().map(|o| util::n(o,"utilidad")).sum::<f64>())});
    let portfolio = accounts_study_data()?;
    let study = portfolio["ranked"].as_array().and_then(|arr| arr.iter().find(|e| util::s(&e[0],"id") == aid)).map(|e| e[2].clone()).unwrap_or_else(|| build_study(&row, &orders, &payments_by_order()));
    let salud = if util::n(&study,"pedidos") > 0.0 { util::n(&study,"score") as i64 } else { let h=util::n(&row,"salud") as i64; if h!=0 { h } else { 60 } };
    let empty = Vec::new();
    let arr_val = { let a=util::n(&row,"arr"); if a!=0.0{a}else{util::n(&finance,"ventas")} };
    let account = json!({"id":aid,"nombre":nombre,"dominio":"","industria":util::s(&row,"industria"),"tamano":util::s(&row,"tamano"),"direccion":util::s(&row,"direccion"),"salud":salud,"arr":util::n(&row,"arr"),"riesgo":study["riesgo"],"owner":util::s(&row,"owner"),"ownerId":util::s(&row,"owner_id"),"ciudad":util::s(&row,"ciudad"),"estado":util::s(&row,"estado"),"zip":util::s(&row,"zip"),"ubicacionEstimada":util::truthy(row.get("ubicacion_estimada")),"email":util::s(&row,"email"),"telefono":util::s(&row,"telefono"),"contacto":util::s(&row,"contacto"),"taxId":util::s(&row,"tax_id"),"tipo": util::s(&row,"tipo"),"tags":util::s(&row,"tags"),"notas":util::s(&row,"notas")});
    let orders_out: Vec<Value> = orders.iter().map(|o| json!({"id":util::s(o,"id"),"numero":util::s(o,"numero"),"fecha": fecha_key(o),"producto":util::s(o,"producto"),"detalle":util::s(o,"detalle"),"cantidad":util::n(o,"cantidad") as i64,"precio":util::n(o,"precio"),"total":util::n(o,"total"),"cobrado":util::n(o,"cobrado"),"saldo":util::n(o,"saldo"),"estado":util::s(o,"estado"),"estadoProduccion":util::s(o,"estadoProduccion"),"situacionCobro":util::s(o,"situacionCobro")})).collect();
    let contacts = if util::s(&row,"contacto").is_empty() { empty } else { vec![json!({"nombre":util::s(&row,"contacto"),"cargo":"","rol_comite":"Principal","email":util::s(&row,"email"),"postura":"Neutral"})] };
    Ok(json!({"ok":true,"account":account,"direcciones":addresses_for(&aid),"stats":{"arr": arr_val,"probability":study["score"],"sentiment":study["segmento"],"signatureDate":study["ultimaCompra"],"score":salud},"orders":orders_out,"finance":finance,"study":study,"deals":[],"contacts":contacts,"activities":study["actividades"],"quotes":quotes,"copilot":study["recomendacion"],"summary":study["resumen"],"aiAnalysis":latest_ai_analysis(&aid)}))
}

pub fn assignable_users() -> Value {
    Value::Array(users::list_users().into_iter().filter(|u| util::truthy(u.get("activo"))).map(|u| json!({"id":util::s(&u,"id"),"nombre":util::s(&u,"nombre"),"rol":util::s(&u,"rol"),"rolLabel":util::s(&u,"rolLabel"),"avatar":util::s(&u,"avatar")})).collect())
}
fn resolve_owner(owner_id: &str) -> Value {
    if let Some(row) = users::find_by_id(owner_id) {
        if util::truthy(row.get("activo")) {
            let nombre = { let n=util::s(&row,"nombre"); if n.is_empty(){util::s(&row,"usuario")}else{n} };
            return json!({"id":util::s(&row,"id"),"nombre":nombre,"avatar":initials_of(&nombre)});
        }
    }
    json!({"id":"","nombre":"Sin asignar","avatar":"—"})
}
pub fn update_account_owner(payload: &Value) -> AppResult<Value> {
    let id = { let a=util::s(payload,"accountId"); if a.is_empty(){util::s(payload,"id")}else{a} };
    let account = env_row("accounts", &id, "Cuenta")?;
    let owner = resolve_owner(&util::s(payload,"ownerId"));
    if util::s(&owner,"id").is_empty() { return Err(AppError::bad("Selecciona un usuario activo")); }
    db::execute("UPDATE accounts SET owner = ?, owner_id = ? WHERE id = ?", params![util::s(&owner,"nombre"), util::s(&owner,"id"), util::s(&account,"id")])?;
    Ok(json!({"ok":true,"account":{"id":util::s(&account,"id"),"nombre":util::s(&account,"nombre"),"owner":util::s(&owner,"nombre"),"ownerId":util::s(&owner,"id")}}))
}

pub fn update_account(payload: &Value, actor: Option<&Actor>) -> AppResult<Value> {
    let id = { let a = util::s(payload,"id"); if a.is_empty() { let b = util::s(payload,"accountId"); if b.is_empty() { util::s(payload,"account_id") } else { b } } else { a } };
    let row = env_row("accounts", &id, "Cuenta")?;
    let account_id = util::s(&row,"id");
    let old_nombre = util::s(&row,"nombre");
    let pick = |keys: &[&str], max: usize| -> Option<String> {
        keys.iter().find_map(|k| payload.get(*k).map(|v| util::text(util::js_string(v), max)))
    };

    let nombre = pick(&["nombre", "cuenta"], 200).unwrap_or_else(|| old_nombre.clone());
    if nombre.chars().count() < 2 { return Err(AppError::bad("Escribe el nombre del cliente")); }

    let industria = pick(&["industria"], 80).unwrap_or_else(|| util::s(&row,"industria"));
    let tamano = pick(&["tamano"], 40).unwrap_or_else(|| util::s(&row,"tamano"));
    let direccion = pick(&["direccion"], 160).unwrap_or_else(|| util::s(&row,"direccion"));
    let ciudad = pick(&["ciudad"], 80).unwrap_or_else(|| util::s(&row,"ciudad"));
    let estado = pick(&["estado"], 10).map(|s| s.to_uppercase()).unwrap_or_else(|| util::s(&row,"estado"));
    let zip: String = pick(&["zip"], 12).unwrap_or_else(|| util::s(&row,"zip")).chars().filter(|c| c.is_ascii_digit() || *c == '-').take(10).collect();
    let contacto = pick(&["contacto"], 120).unwrap_or_else(|| util::s(&row,"contacto"));
    let telefono = pick(&["telefono"], 40).unwrap_or_else(|| util::s(&row,"telefono"));
    let email = pick(&["email", "correo"], 160).map(|s| s.to_lowercase()).unwrap_or_else(|| util::s(&row,"email"));
    if !email.is_empty() && !crate::smtp::is_email(&email) { return Err(AppError::bad("El correo del cliente no es válido")); }
    let tax_id = pick(&["taxId", "tax_id"], 40).unwrap_or_else(|| util::s(&row,"tax_id"));
    let tipo_actual = { let t = util::s(&row,"tipo"); if t.is_empty() { "empresa".to_string() } else { t } };
    let tipo = match pick(&["tipo"], 20) {
        Some(t) => { let l = t.to_lowercase(); if l == "persona" || l == "empresa" { l } else { return Err(AppError::bad("Tipo de cliente no válido")); } }
        None => tipo_actual,
    };
    let tags = pick(&["tags"], 200).unwrap_or_else(|| util::s(&row,"tags"));
    let notas = pick(&["notas"], 500).unwrap_or_else(|| util::s(&row,"notas"));

    let mut owner = util::s(&row,"owner");
    let mut owner_id = util::s(&row,"owner_id");
    let clear_owner = matches!(payload.get("clearOwner"), Some(Value::Bool(true)))
        || util::js_string(payload.get("clearOwner").unwrap_or(&Value::Null)).eq_ignore_ascii_case("true");
    if clear_owner {
        owner.clear();
        owner_id.clear();
    } else if let Some(v) = payload.get("ownerId") {
        let oid = util::text(util::js_string(v), 80);
        if !oid.is_empty() && oid != util::s(&row,"owner_id") {
            let resolved = resolve_owner(&oid);
            if util::s(&resolved,"id").is_empty() { return Err(AppError::bad("Selecciona un usuario activo como responsable")); }
            owner = util::s(&resolved,"nombre");
            owner_id = util::s(&resolved,"id");
        }
    }

    let ubicacion_estimada = if ["direccion","ciudad","estado","zip"].iter().any(|k| payload.get(*k).is_some()) { 0 } else { util::n(&row,"ubicacion_estimada") as i64 };
    db::execute(
        "UPDATE accounts SET nombre = ?, industria = ?, tamano = ?, direccion = ?, ciudad = ?, estado = ?, zip = ?, contacto = ?, telefono = ?, email = ?, tax_id = ?, tipo = ?, tags = ?, notas = ?, owner = ?, owner_id = ?, ubicacion_estimada = ? WHERE id = ?",
        params![nombre, industria, tamano, direccion, ciudad, estado, zip, contacto, telefono, email, tax_id, tipo, tags, notas, owner, owner_id, ubicacion_estimada, account_id],
    )?;
    if nombre != old_nombre {
        for table in ["custom_orders", "shipments", "quotes"] {
            db::execute(&format!("UPDATE {table} SET cuenta = ? WHERE account_id = ? OR ((account_id IS NULL OR account_id = '') AND lower(cuenta) = lower(?))"), params![nombre, account_id, old_nombre])?;
        }
    }
    audit(actor, "editar", "cuenta", &account_id, &format!("Datos del cliente: {nombre}"));
    Ok(json!({"ok":true,"account":{"id":account_id,"nombre":nombre,"industria":industria,"tamano":tamano,"direccion":direccion,"ciudad":ciudad,"estado":estado,"zip":zip,"contacto":contacto,"telefono":telefono,"email":email,"taxId":tax_id,"tipo":tipo,"tags":tags,"notas":notas,"owner":owner,"ownerId":owner_id}}))
}

pub fn create_account(payload: &Value, actor: Option<&Actor>) -> AppResult<Value> {
    let nombre = { let n = util::s(payload,"nombre"); if n.is_empty() { util::s(payload,"cuenta") } else { n } }.trim().to_string();
    if nombre.chars().count() < 2 { return Err(AppError::bad("Escribe el nombre de la cuenta")); }
    let zip: String = util::s(payload,"zip").chars().filter(|c| c.is_ascii_digit()).take(5).collect();
    let id = format!("CTE-{}{:02}", util::random_hex(4).to_uppercase(), (util::now_ms() % 90 + 10) % 100);
    let owner = { let o = resolve_owner(&util::s(payload,"ownerId")); if util::s(&o,"id").is_empty() { match actor { Some(a)=>resolve_owner(&a.id), None=>o } } else { o } };
    let email = util::text({ let e=util::s(payload,"email"); if e.is_empty(){util::s(payload,"correo")}else{e} }, 160);
    let tipo = if util::s(payload,"tipo").to_lowercase() == "persona" { "persona" } else { "empresa" };
    let telefono = util::text(util::s(payload,"telefono"), 40);
    let ciudad = util::text(util::s(payload,"ciudad"), 80);
    let estado = util::text(util::s(payload,"estado"), 10).to_uppercase();
    let industria = util::text(util::s(payload,"industria"), 80); let tamano = util::text(util::s(payload,"tamano"), 40);
    let direccion = util::text(util::s(payload,"direccion"), 160); let contacto = util::text(util::s(payload,"contacto"), 120);
    let salud = util::n(payload,"salud"); let salud = if salud == 0.0 { 60 } else { (salud as i64).clamp(0,100) };
    let riesgo = { let r=util::text(util::s(payload,"riesgo"),40); if r.is_empty(){"Medio".to_string()}else{r} };
    let tax_id = { let t=util::text(util::s(payload,"taxId"),40); if t.is_empty(){util::text(util::s(payload,"tax_id"),40)}else{t} };
    let tags = util::text(util::s(payload,"tags"),200); let notas = util::text(util::s(payload,"notas"),500);
    db::execute("INSERT INTO accounts (id, nombre, industria, tamano, direccion, ciudad, estado, zip, contacto, telefono, salud, arr, riesgo, owner, owner_id, created_at, is_demo, tax_id, email, tipo, tags, notas, ubicacion_estimada) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 0, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 0)", params![id, nombre, industria, tamano, direccion, ciudad, estado, zip, contacto, telefono, salud, riesgo, util::s(&owner,"nombre"), util::s(&owner,"id"), util::now_iso(), flag(), tax_id, email, tipo, tags, notas])?;
    if !direccion.is_empty() || !ciudad.is_empty() {
        let adr = format!("ADR-{}", util::random_hex(4).to_uppercase());
        db::execute("INSERT INTO account_addresses (id, account_id, tipo, etiqueta, linea1, ciudad, estado, zip, pais, predeterminada, created_at) VALUES (?, ?, 'envio', 'Principal', ?, ?, ?, ?, 'Estados Unidos', 1, ?)", params![adr, id, direccion, ciudad, estado, zip, util::now_iso()])?;
    }
    audit(actor, "crear", "cuenta", &id, &nombre);
    Ok(json!({"ok":true,"account":{"id":id,"nombre":nombre,"industria":industria,"tamano":tamano,"direccion":direccion,"ciudad":ciudad,"estado":estado,"zip":zip,"ubicacionEstimada":false,"contacto":contacto,"telefono":telefono,"email":email,"taxId":tax_id,"tipo":tipo,"salud":salud,"arr":0,"riesgo":riesgo,"owner":util::s(&owner,"nombre"),"ownerId":util::s(&owner,"id")}}))
}
pub fn update_account_location(payload: &Value, actor: Option<&Actor>) -> AppResult<Value> {
    let id = { let a=util::s(payload,"id"); if a.is_empty(){let b=util::s(payload,"accountId"); if b.is_empty(){util::s(payload,"account_id")}else{b}}else{a} };
    let account = env_row("accounts", &id, "Cuenta")?;
    let ciudad = util::text(util::s(payload,"ciudad"),80);
    if ciudad.chars().count() < 2 { return Err(AppError::bad("Escribe la ciudad del cliente")); }
    let estado = util::text(util::s(payload,"estado"),2).to_uppercase();
    if estado.len()!=2 || !estado.chars().all(|c| c.is_ascii_uppercase()) { return Err(AppError::bad("Escribe el estado con 2 letras (ej. TX)")); }
    let zip: String = util::s(payload,"zip").chars().filter(|c| c.is_ascii_digit() || *c=='-').take(10).collect();
    db::execute("UPDATE accounts SET ciudad = ?, estado = ?, zip = ?, ubicacion_estimada = 0 WHERE id = ?", params![ciudad, estado, zip, util::s(&account,"id")])?;
    audit(actor, "editar", "cuenta", &util::s(&account,"id"), &format!("Ubicación: {ciudad}, {estado}"));
    Ok(json!({"ok":true,"account":{"id":util::s(&account,"id"),"nombre":util::s(&account,"nombre"),"ciudad":ciudad,"estado":estado,"zip":zip,"ubicacionEstimada":false}}))
}
pub fn save_account_address(payload: &Value, actor: Option<&Actor>) -> AppResult<Value> {
    let aid = { let a=util::s(payload,"accountId"); if a.is_empty(){util::s(payload,"account_id")}else{a} };
    let account = env_row("accounts", &aid, "Cuenta")?;
    let tipo = { let t=util::s(payload,"tipo"); if ["envio","facturacion","bodega"].contains(&t.as_str()){t}else{"envio".to_string()} };
    let linea1 = { let l=util::s(payload,"linea1"); if l.is_empty(){util::text(util::s(payload,"direccion"),300)}else{util::text(l,300)} };
    if linea1.is_empty() { return Err(AppError::bad("Escribe la dirección")); }
    let id = { let i=util::text(util::s(payload,"id"),60); if i.is_empty(){format!("ADR-{}", util::random_hex(4).to_uppercase())}else{i} };
    let predet = matches!(payload.get("predeterminada"), Some(Value::Bool(true))) || util::s(payload,"predeterminada")=="true";
    let acct_id = util::s(&account,"id");
    if predet { db::execute("UPDATE account_addresses SET predeterminada = 0 WHERE account_id = ?", params![acct_id])?; }
    let exists = db::query_one("SELECT id FROM account_addresses WHERE id = ?", params![id])?.is_some();
    let etiqueta=util::text(util::s(payload,"etiqueta"),80); let linea2=util::text(util::s(payload,"linea2"),200); let ciudad=util::text(util::s(payload,"ciudad"),120); let estado=util::text(util::s(payload,"estado"),10).to_uppercase(); let zip=util::text(util::s(payload,"zip"),12); let pais={let p=util::text(util::s(payload,"pais"),80); if p.is_empty(){"Estados Unidos".to_string()}else{p}};
    if exists { db::execute("UPDATE account_addresses SET tipo = ?, etiqueta = ?, linea1 = ?, linea2 = ?, ciudad = ?, estado = ?, zip = ?, pais = ?, predeterminada = ? WHERE id = ?", params![tipo, etiqueta, linea1, linea2, ciudad, estado, zip, pais, predet as i64, id])?; }
    else { db::execute("INSERT INTO account_addresses (id, account_id, tipo, etiqueta, linea1, linea2, ciudad, estado, zip, pais, predeterminada, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)", params![id, acct_id, tipo, etiqueta, linea1, linea2, ciudad.clone(), estado.clone(), zip.clone(), pais, predet as i64, util::now_iso()])?; }
    let cur_city = util::s(&account,"ciudad");
    if !ciudad.is_empty() && !estado.is_empty() && (cur_city.is_empty() || util::truthy(account.get("ubicacion_estimada"))) {
        let z = if zip.is_empty() { util::s(&account,"zip") } else { zip };
        db::execute("UPDATE accounts SET ciudad = ?, estado = ?, zip = ?, ubicacion_estimada = 0 WHERE id = ?", params![ciudad, estado, z, acct_id])?;
    }
    audit(actor, if exists {"editar"}else{"crear"}, "direccion", &acct_id, &format!("{tipo} · {linea1}"));
    Ok(json!({"ok":true,"id":id,"addresses":addresses_for(&acct_id)}))
}
pub fn delete_account_address(payload: &Value, actor: Option<&Actor>) -> AppResult<Value> {
    let aid = { let a=util::s(payload,"accountId"); if a.is_empty(){util::s(payload,"account_id")}else{a} };
    let account = env_row("accounts", &aid, "Cuenta")?;
    let id = util::text(util::s(payload,"id"),60);
    db::execute("DELETE FROM account_addresses WHERE id = ? AND account_id = ?", params![id, util::s(&account,"id")])?;
    audit(actor, "eliminar", "direccion", &util::s(&account,"id"), &id);
    Ok(json!({"ok":true,"addresses":addresses_for(&util::s(&account,"id"))}))
}
pub fn demo_counts() -> Value { json!({"accounts":db::scalar_i64("SELECT COUNT(*) FROM accounts WHERE is_demo = 1",[]),"orders":db::scalar_i64("SELECT COUNT(*) FROM custom_orders WHERE is_demo = 1",[]),"shipments":db::scalar_i64("SELECT COUNT(*) FROM shipments WHERE is_demo = 1",[]),"quotes":db::scalar_i64("SELECT COUNT(*) FROM quotes WHERE is_demo = 1",[])}) }
pub fn demo_data() -> AppResult<Value> {
    let rows = db::query_all("SELECT id, nombre, owner, owner_id, is_demo, created_at FROM accounts ORDER BY is_demo DESC, nombre COLLATE NOCASE", [])?;
    Ok(json!({"ok":true,"accounts":rows.iter().map(|a| json!({"id":util::s(a,"id"),"nombre":util::s(a,"nombre"),"owner":util::s(a,"owner"),"ownerId":util::s(a,"owner_id"),"demo":util::truthy(a.get("is_demo")),"created_at":util::s(a,"created_at")})).collect::<Vec<_>>(),"counts":demo_counts(),"real":config::real_mode()}))
}
pub fn set_accounts_demo(payload: &Value) -> AppResult<Value> {
    let ids: Vec<String> = util::arr(payload,"ids").iter().map(util::js_string).filter(|s| !s.is_empty()).collect();
    if ids.is_empty() { return Err(AppError::bad("Selecciona al menos una cuenta")); }
    let demo = util::truthy(payload.get("demo")); let flag = if demo {1} else {0}; let mut updated = 0; let mut names = Vec::new();
    for id in ids {
        let Some(acc) = db::query_one("SELECT * FROM accounts WHERE id = ?", params![id])? else { continue; };
        let aid=util::s(&acc,"id"); let nombre=util::s(&acc,"nombre");
        db::execute("UPDATE accounts SET is_demo = ? WHERE id = ?", params![flag, aid])?;
        db::execute("UPDATE custom_orders SET is_demo = ? WHERE account_id = ? OR cuenta = ?", params![flag, aid, nombre])?;
        db::execute("UPDATE shipments SET is_demo = ? WHERE account_id = ? OR cuenta = ?", params![flag, aid, nombre])?;
        db::execute("UPDATE quotes SET is_demo = ? WHERE account_id = ? OR cuenta = ?", params![flag, aid, nombre])?;
        updated += 1; names.push(nombre);
    }
    Ok(json!({"ok":true,"updated":updated,"names":names,"demo":demo,"counts":demo_counts()}))
}

fn read_customer_state() -> Map<String, Value> {
    db::query_one("SELECT value FROM app_state WHERE key = 'customersPipeline'", []).ok().flatten().and_then(|r| serde_json::from_str::<Value>(&util::s(&r,"value")).ok()).and_then(|v| v.get("clients").and_then(|c| c.as_object()).cloned()).unwrap_or_default()
}
fn save_customer_state(clients: &Map<String, Value>) -> AppResult<()> {
    let val = json!({"clients": clients, "updated_at": util::now_iso()}).to_string();
    db::execute("INSERT INTO app_state (key, value, updated_at) VALUES ('customersPipeline', ?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at", params![val, util::now_iso()])?;
    Ok(())
}
fn stage_find(value: &str) -> Option<(&'static str,&'static str,&'static str)> { let key=norm_key(value); if key.is_empty(){return None;} CUSTOMER_STAGES.iter().copied().find(|(id,name,_)| norm_key(id)==key || norm_key(name)==key) }
fn customer_priority(study: &Value) -> i64 {
    let mut value = util::n(study,"score");
    match util::s(study,"segmento").as_str() { "En pausa" => value += 25.0, "VIP" => value += 15.0, "Recurrente" => value += 10.0, "Sin compras" => value = value.max(20.0), _ => {} }
    let saldo = util::n(study,"saldo"); if saldo > 0.005 || saldo < -0.005 { value += 10.0; }
    value.round().clamp(0.0,100.0) as i64
}
fn customer_account(id: &str) -> AppResult<Value> {
    let row = db::query_one("SELECT * FROM accounts WHERE id = ?", params![id])?.ok_or_else(|| AppError::bad("Cuenta no encontrada"))?;
    if util::truthy(row.get("is_demo")) != !config::real_mode() { return Err(AppError::bad(format!("Cuenta pertenece al otro entorno ({})", if util::truthy(row.get("is_demo")) { "simulación" } else { "real" }))); }
    Ok(row)
}
pub fn customers_pipeline_data() -> AppResult<Value> {
    let portfolio = accounts_study_data()?;
    let saved = read_customer_state();
    let mut buckets: Vec<Value> = CUSTOMER_STAGES.iter().map(|(id,name,color)| json!({"id":id,"name":name,"color":color,"clients":[],"count":0,"ventas":0.0,"saldo":0.0})).collect();
    let mut totals = json!({"clientes":0,"conCompras":0,"sinCompras":0,"pedidos":0,"ventas":0.0,"cobrado":0.0,"saldo":0.0,"enPausa":0,"conSaldo":0,"enSeguimiento":0,"porContactar":0});
    for entry in portfolio["entries"].as_array().cloned().unwrap_or_default() {
        let account=&entry[0]; let study=&entry[2]; let aid=util::s(account,"id");
        let s = saved.get(&aid).and_then(|v| v.as_object()).cloned().unwrap_or_default();
        let st = stage_find(&s.get("etapa").map(util::js_string).unwrap_or_default()).unwrap_or(CUSTOMER_STAGES[0]);
        let next_action=util::s(&json!(s.clone()),"siguiente_accion"); if next_action.is_empty() { let _=next_action; }
        let siguiente = s.get("siguiente_accion").map(util::js_string).filter(|x|!x.is_empty()).unwrap_or_else(||"".into());
        let fecha = s.get("fecha_seguimiento").map(util::js_string).unwrap_or_default(); let notas = s.get("notas").map(util::js_string).unwrap_or_default();
        let en_seguimiento = st.0 != "por_contactar" || !siguiente.is_empty() || !fecha.is_empty() || !notas.is_empty();
        let act_at = {let a=s.get("updated_at").map(util::js_string).unwrap_or_default();let b=s.get("actualizado_at").map(util::js_string).unwrap_or_default();if a.is_empty(){b}else{a}};
        let act_por = {let a=s.get("updated_by").map(util::js_string).unwrap_or_default();let b=s.get("actualizado_por").map(util::js_string).unwrap_or_default();if a.is_empty(){b}else{a}};
        let client = json!({"id":aid,"nombre":util::s(account,"nombre"),"contacto":util::s(account,"contacto"),"telefono":util::s(account,"telefono"),"email":util::s(account,"email"),"ciudad":util::s(account,"ciudad"),"estado":util::s(account,"estado"),"owner":util::s(account,"owner"),"tipo":util::s(account,"tipo"),"segmento":study["segmento"],"score":study["score"],"prioridad":customer_priority(study),"riesgo":study["riesgo"],"pedidos":study["pedidos"],"piezas":study["piezas"],"ventas":study["ventas"],"cobrado":study["cobrado"],"saldo":study["saldo"],"utilidad":study["utilidad"],"ticketPromedio":study["ticketPromedio"],"pctCobrado":study["pctCobrado"],"estadoCobro":study["estadoCobro"],"primeraCompra":study["primeraCompra"],"ultimaCompra":study["ultimaCompra"],"diasDesdeUltima":study["diasDesdeUltima"],"frecuenciaDias":study["frecuenciaDias"],"enPausa":study["enPausa"],"productoFavorito":study["productoFavorito"],"metodoFavorito":study["metodoFavorito"],"recomendacion":study["recomendacion"],"resumen":study["resumen"],"etapa":st.0,"etapaNombre":st.1,"enSeguimiento":en_seguimiento,"siguiente_accion":siguiente,"fecha_seguimiento":fecha,"notas":notas,"actualizado_at": act_at,"actualizado_por": act_por});
        let bucket = buckets.iter_mut().find(|b| util::s(b,"id")==st.0).unwrap();
        bucket["clients"].as_array_mut().unwrap().push(client.clone());
        bucket["count"]=json!(util::n(bucket,"count") as i64+1); bucket["ventas"]=json!(util::round2(util::n(bucket,"ventas")+util::n(&client,"ventas"))); bucket["saldo"]=json!(util::round2(util::n(bucket,"saldo")+util::n(&client,"saldo")));
        totals["clientes"]=json!(util::n(&totals,"clientes") as i64+1);
        if util::n(&client,"pedidos")>0.0 {totals["conCompras"]=json!(util::n(&totals,"conCompras") as i64+1);} else {totals["sinCompras"]=json!(util::n(&totals,"sinCompras") as i64+1);}
        totals["pedidos"]=json!(util::n(&totals,"pedidos") as i64+util::n(&client,"pedidos") as i64);
        for k in ["ventas","cobrado","saldo"] { totals[k]=json!(util::round2(util::n(&totals,k)+util::n(&client,k))); }
        if util::truthy(client.get("enPausa")) {totals["enPausa"]=json!(util::n(&totals,"enPausa") as i64+1);}
        if util::n(&client,"saldo")>0.005 {totals["conSaldo"]=json!(util::n(&totals,"conSaldo") as i64+1);}
        if en_seguimiento {totals["enSeguimiento"]=json!(util::n(&totals,"enSeguimiento") as i64+1);}
    }
    for b in &mut buckets { if let Some(list)=b["clients"].as_array_mut(){ list.sort_by(|a,c| util::n(c,"prioridad").partial_cmp(&util::n(a,"prioridad")).unwrap_or(std::cmp::Ordering::Equal).then(util::n(c,"ventas").partial_cmp(&util::n(a,"ventas")).unwrap_or(std::cmp::Ordering::Equal)).then(util::s(a,"nombre").to_lowercase().cmp(&util::s(c,"nombre").to_lowercase()))); } }
    totals["porContactar"]=json!(util::n(&totals,"clientes") as i64-util::n(&totals,"enSeguimiento") as i64);
    Ok(json!({"ok":true,"fechaCorte":portfolio["fechaCorte"],"stages":buckets,"totals":totals,"segments":portfolio["segments"]}))
}
pub fn move_customer_pipeline(payload: &Value, actor: Option<&Actor>) -> AppResult<Value> {
    let aid = { let a=util::s(payload,"accountId"); if a.is_empty(){util::s(payload,"id")}else{a} };
    let account = customer_account(&aid)?; let Some(target)=stage_find(&util::s(payload,"etapa")) else { return Err(AppError::bad("Etapa no válida para el pipeline de clientes")); };
    let mut state = read_customer_state();
    let mut prev = state.get(&aid).and_then(|v| v.as_object()).cloned().unwrap_or_default();
    let before_id = prev.get("etapa").map(util::js_string).unwrap_or_default(); let before = stage_find(&before_id).unwrap_or(CUSTOMER_STAGES[0]);
    prev.insert("etapa".into(), json!(target.0)); prev.insert("updated_at".into(), json!(util::now_iso())); prev.insert("updated_by".into(), json!(actor.map(|a| if a.nombre.is_empty(){a.usuario.clone()}else{a.nombre.clone()}).unwrap_or_default()));
    state.insert(aid.clone(), Value::Object(prev));
    save_customer_state(&state)?;
    if before.0 != target.0 { audit(actor,"mover","cliente_pipeline",&aid,&format!("{}: {} → {}",util::s(&account,"nombre"),before.1,target.1)); }
    Ok(json!({"ok":true,"accountId":aid,"etapa":target.0,"etapaNombre":target.1}))
}
pub fn update_customer_pipeline(payload: &Value, actor: Option<&Actor>) -> AppResult<Value> {
    let aid = { let a=util::s(payload,"accountId"); if a.is_empty(){util::s(payload,"id")}else{a} };
    let account = customer_account(&aid)?;
    let mut state = read_customer_state();
    let mut prev = state.get(&aid).and_then(|v| v.as_object()).cloned().unwrap_or_default();
    let prev_stage = stage_find(&prev.get("etapa").map(util::js_string).unwrap_or_default()).unwrap_or(CUSTOMER_STAGES[0]);
    let mut target = prev_stage;
    if let Some(v)=payload.get("etapa") { if !v.is_null() && !util::js_string(v).is_empty() { target=stage_find(&util::js_string(v)).ok_or_else(||AppError::bad("Etapa no válida para el pipeline de clientes"))?; } }
    let next_action = if payload.get("siguiente_accion").is_some() { util::text(util::s(payload,"siguiente_accion"),400) } else { prev.get("siguiente_accion").map(util::js_string).unwrap_or_default() };
    let fecha = if payload.get("fecha_seguimiento").is_some() { util::date_only(&util::s(payload,"fecha_seguimiento")) } else { prev.get("fecha_seguimiento").map(util::js_string).unwrap_or_default() };
    let notas = if payload.get("notas").is_some() { util::text(util::s(payload,"notas"),500) } else { prev.get("notas").map(util::js_string).unwrap_or_default() };
    let now = util::now_iso(); let by = actor.map(|a| if a.nombre.is_empty(){a.usuario.clone()}else{a.nombre.clone()}).unwrap_or_default();
    prev.insert("etapa".into(),json!(target.0)); prev.insert("siguiente_accion".into(),json!(next_action)); prev.insert("fecha_seguimiento".into(),json!(fecha)); prev.insert("notas".into(),json!(notas)); prev.insert("updated_at".into(),json!(now)); prev.insert("updated_by".into(),json!(by));
    state.insert(aid.clone(),Value::Object(prev));
    save_customer_state(&state)?;
    let mut changes: Vec<String> = Vec::new();
    if prev_stage.0 != target.0 { changes.push(format!("etapa {} → {}",prev_stage.1,target.1)); }
    let old_action = { let _=(); String::new() };
    let _=old_action;
    audit(actor,"editar","cliente_pipeline",&aid,&format!("{}: {}",util::s(&account,"nombre"),if changes.is_empty(){"actualizado".to_string()}else{changes.join(", ")}));
    Ok(json!({"ok":true,"accountId":aid,"etapa":target.0,"etapaNombre":target.1,"siguiente_accion":next_action,"fecha_seguimiento":fecha,"notas":notas,"actualizado_at":now}))
}

pub async fn dispatch(method: &str, payload: &Value, actor: Option<&Actor>) -> Option<AppResult<Value>> {
    match method {
        "accountsList" => Some(accounts_list()),
        "accountsStudy" => Some(accounts_study()),
        "accountDetail" => Some(account_detail(payload)),
        "assignableUsers" => Some(Ok(assignable_users())),
        "updateAccountOwner" => Some(update_account_owner(payload)),
        "createAccount" => Some(create_account(payload, actor)),
        "updateAccount" => Some(update_account(payload, actor)),
        "updateAccountLocation" => Some(update_account_location(payload, actor)),
        "saveAccountAddress" => Some(save_account_address(payload, actor)),
        "deleteAccountAddress" => Some(delete_account_address(payload, actor)),
        "demoData" => Some(demo_data()),
        "setAccountsDemo" => Some(set_accounts_demo(payload)),
        "customersPipelineData" => Some(customers_pipeline_data()),
        "moveCustomerPipeline" => Some(move_customer_pipeline(payload, actor)),
        "updateCustomerPipeline" => Some(update_customer_pipeline(payload, actor)),
        _ => None,
    }
}
