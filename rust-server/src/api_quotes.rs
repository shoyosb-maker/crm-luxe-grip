use crate::config;
use crate::db;
use crate::error::{AppError, AppResult};
use crate::users::Actor;
use crate::util;
use rusqlite::params;
use serde_json::{json, Value};

const SHIPPING_OPTIONS: &[(&str,&str,f64,&str)] = &[("ground","USPS Ground",180.0,"3-5 días"),("priority","USPS Priority",420.0,"1-2 días"),("express","Express",890.0,"24 h")];

fn flag() -> i64 { config::env_flag() }
fn env_quote(id: &str) -> AppResult<Value> {
    let row = db::query_one("SELECT * FROM quotes WHERE id = ?", params![id])?.ok_or_else(|| AppError::bad("Cotización no encontrada"))?;
    if util::truthy(row.get("is_demo")) != !config::real_mode() { return Err(AppError::bad(format!("Cotización pertenece al otro entorno ({})", if util::truthy(row.get("is_demo")) { "simulación" } else { "real" }))); }
    Ok(row)
}
fn quote_items(quote_id: &str) -> Vec<Value> {
    db::query_all("SELECT * FROM quote_items WHERE quote_id = ? ORDER BY orden, id", params![quote_id]).unwrap_or_default().iter().map(|it| { let cantidad=util::n(it,"cantidad"); let precio=util::n(it,"precio"); json!({"id":util::s(it,"id"),"concepto":util::s(it,"concepto"),"detalle":util::s(it,"detalle"),"cantidad":cantidad,"unidad":util::s(it,"unidad"),"precio":precio,"subtotal":util::round2(cantidad*precio),"orderId":util::s(it,"order_id")}) }).collect()
}
fn account_email(row: &Value) -> String {
    let res = if util::s(row,"account_id").is_empty() { db::query_one("SELECT email FROM accounts WHERE lower(nombre) = lower(?) AND is_demo = ?", params![util::s(row,"cuenta"), if util::truthy(row.get("is_demo")) {1} else {0}]) } else { db::query_one("SELECT email FROM accounts WHERE id = ?", params![util::s(row,"account_id")]) };
    res.ok().flatten().map(|a| util::s(&a,"email").trim().to_string()).unwrap_or_default()
}
pub fn quote_view(row: &Value) -> Value {
    let items = quote_items(&util::s(row,"id"));
    let subtotal = util::round2(items.iter().map(|it| util::n(it,"subtotal")).sum::<f64>());
    let descuento = util::n(row,"descuento").clamp(0.0,100.0);
    let descuento_importe = util::round2(subtotal * descuento / 100.0);
    let envio = util::n(row,"envio").max(0.0);
    let total = util::round2(subtotal - descuento_importe + envio);
    let margen = if subtotal > 0.0 { util::round2(((subtotal - descuento_importe) / subtotal) * 100.0) } else { 0.0 };
    let email = account_email(row);
    json!({"id":util::s(row,"id"),"numero":util::s(row,"numero"),"cuenta":util::s(row,"cuenta"),"accountId":util::s(row,"account_id"),"estado":util::s(row,"estado"),"descuento":descuento,"subtotal":subtotal,"descuentoImporte":descuento_importe,"envio":envio,"total":total,"moneda":util::s(row,"moneda"),"validez":util::s(row,"validez"),"firmante":util::s(row,"firmante"),"email_cliente":util::s(row,"email_cliente"),"enviada_at":util::s(row,"enviada_at"),"margen":margen,"items":items,"account":{"nombre":util::s(row,"cuenta"),"email":email,"ciudad":"","estado":"","zip":""},"created_at":util::s(row,"created_at"),"updated_at":util::s(row,"updated_at")})
}
fn find_quote(id: &str) -> Option<Value> { let row=db::query_one("SELECT * FROM quotes WHERE id = ?", params![id]).ok().flatten()?; if util::truthy(row.get("is_demo")) != !config::real_mode(){None}else{Some(row)} }
fn shipping_options() -> Value { Value::Array(SHIPPING_OPTIONS.iter().map(|(id,n,p,d)| json!({"id":id,"nombre":n,"precio":p,"detalle":d})).collect()) }
pub fn quotes_data() -> AppResult<Value> {
    let rows = db::query_all("SELECT * FROM quotes WHERE is_demo = ? ORDER BY created_at DESC", params![flag()])?;
    let views: Vec<Value> = rows.iter().map(quote_view).collect();
    let list: Vec<Value> = views.iter().map(|v| json!({"id":util::s(v,"id"),"numero":util::s(v,"numero"),"cuenta":util::s(v,"cuenta"),"accountId":util::s(v,"accountId"),"estado":util::s(v,"estado"),"total":util::n(v,"total"),"validez":util::s(v,"validez")})).collect();
    Ok(json!({"quotes":list,"selected":views.first().cloned().unwrap_or(Value::Null),"shippingOptions":shipping_options()}))
}
pub fn quote_detail(payload: &Value) -> AppResult<Value> { let id = { let s=util::s(payload,"id"); if s.is_empty() { util::js_string(payload) } else { s } }; let row=find_quote(&id).ok_or_else(||AppError::bad("Cotización no encontrada"))?; Ok(quote_view(&row)) }
pub fn create_quote(payload: &Value) -> AppResult<Value> {
    let account = { let id=util::s(payload,"accountId"); if id.is_empty(){None}else{Some(db::query_one("SELECT * FROM accounts WHERE id = ?", params![id])?.ok_or_else(||AppError::bad("Cuenta no encontrada"))?)} };
    if let Some(a)=&account { if util::truthy(a.get("is_demo")) != !config::real_mode() { return Err(AppError::bad("Cuenta pertenece al otro entorno")); } }
    let cuenta = util::text({ let c=util::s(payload,"cuenta"); if c.is_empty(){account.as_ref().map(|a| util::s(a,"nombre")).unwrap_or_default()}else{c} },200);
    if cuenta.is_empty() { return Err(AppError::bad("Selecciona o escribe el cliente de la cotización")); }
    let id = util::next_id("quotes","QTE",Some(1001));
    let numero = format!("#QT-{}", id.trim_start_matches("QTE-"));
    let now=util::now_iso(); let validez=(chrono::Utc::now()+chrono::Duration::days(30)).to_rfc3339_opts(chrono::SecondsFormat::Millis,true);
    let firmante = { let f=util::s(payload,"firmante"); if f.is_empty(){account.as_ref().map(|a| util::s(a,"contacto")).unwrap_or_default()}else{util::text(f,200)} };
    let email = { let e=util::s(payload,"email"); if e.is_empty(){let x=util::s(payload,"email_cliente"); if x.is_empty(){account.as_ref().map(|a| util::s(a,"email")).unwrap_or_default()}else{x}}else{e} };
    db::execute("INSERT INTO quotes (id, numero, cuenta, account_id, estado, descuento, envio, moneda, validez, firmante, email_cliente, is_demo, created_at, updated_at) VALUES (?, ?, ?, ?, 'borrador', 0, 0, 'USD', ?, ?, ?, ?, ?, ?)", params![id,numero,cuenta,account.as_ref().map(|a| util::s(a,"id")).unwrap_or_default(),validez,firmante,util::text(email,200),flag(),now,now])?;
    let row=db::query_one("SELECT * FROM quotes WHERE id = ?", params![id])?.unwrap();
    Ok(json!({"ok":true,"quote":quote_view(&row)}))
}
pub fn add_quote_item(payload: &Value) -> AppResult<Value> {
    let quote=env_quote(&util::s(payload,"quoteId"))?;
    let order_id=util::s(payload,"orderId");
    let order=db::query_one("SELECT * FROM custom_orders WHERE id = ?", params![order_id])?.ok_or_else(||AppError::bad("Pedido no encontrado"))?;
    if util::truthy(order.get("is_demo")) != !config::real_mode(){return Err(AppError::bad("Pedido pertenece al otro entorno"));}
    let cantidad=util::n(&order,"cantidad").max(1.0); let precio=util::n(&order,"precio").max(0.0);
    let count=db::scalar_i64("SELECT COUNT(*) FROM quote_items WHERE quote_id = ?", params![util::s(&quote,"id")]);
    let id=util::next_id("quote_items","QIT",Some(5001));
    let numero={let n=util::s(&order,"numero");if n.is_empty(){format!("#{}",util::s(&order,"id"))}else{n}};
    let material={let m=util::s(&order,"material");if m.is_empty(){"Sin material".to_string()}else{m}};
    db::execute("INSERT INTO quote_items (id, quote_id, order_id, concepto, detalle, cantidad, unidad, precio, orden) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)", params![id,util::s(&quote,"id"),util::s(&order,"id"),util::s(&order,"producto"),format!("{numero} · {material}"),cantidad,if cantidad==1.0{"pieza"}else{"piezas"},precio,count+1])?;
    db::execute("UPDATE quotes SET updated_at = ? WHERE id = ?", params![util::now_iso(),util::s(&quote,"id")])?;
    let row=db::query_one("SELECT * FROM quotes WHERE id = ?", params![util::s(&quote,"id")])?.unwrap();
    Ok(json!({"ok":true,"quote":quote_view(&row)}))
}
pub fn save_quote(payload: &Value) -> AppResult<Value> {
    let quote=env_quote(&util::s(payload,"id"))?;
    let id=util::s(&quote,"id"); let now=util::now_iso();
    let descuento=if payload.get("descuento").is_some(){Some(util::n(payload,"descuento").clamp(0.0,100.0))}else{None};
    let envio=if payload.get("envio").is_some(){Some(util::n(payload,"envio").max(0.0))}else{None};
    let cuenta={let c=util::text(util::s(payload,"cuenta"),200);if payload.get("cuenta").is_some()&&!c.is_empty(){Some(c)}else{None}};
    let firmante=if payload.get("firmante").is_some(){Some(util::text(util::s(payload,"firmante"),200))}else{None};
    let email=if payload.get("email").is_some()||payload.get("email_cliente").is_some(){Some(util::text({let e=util::s(payload,"email");if e.is_empty(){util::s(payload,"email_cliente")}else{e}},200))}else{None};
    let validez=if payload.get("validez").is_some(){Some(util::s(payload,"validez"))}else{None};
    let moneda=if payload.get("moneda").is_some(){let m=util::text(util::s(payload,"moneda"),8);Some(if m.is_empty(){"USD".to_string()}else{m})}else{None};
    if descuento.is_none()&&envio.is_none()&&cuenta.is_none()&&firmante.is_none()&&email.is_none()&&validez.is_none()&&moneda.is_none(){return Err(AppError::bad("No hay cambios que guardar"));}
    let mut sets:Vec<&str>=vec![]; let mut vals:Vec<rusqlite::types::Value>=vec![];
    if let Some(v)=descuento{sets.push("descuento = ?");vals.push(rusqlite::types::Value::Real(v));}
    if let Some(v)=envio{sets.push("envio = ?");vals.push(rusqlite::types::Value::Real(v));}
    if let Some(v)=cuenta{sets.push("cuenta = ?");vals.push(rusqlite::types::Value::Text(v));}
    if let Some(v)=firmante{sets.push("firmante = ?");vals.push(rusqlite::types::Value::Text(v));}
    if let Some(v)=email{sets.push("email_cliente = ?");vals.push(rusqlite::types::Value::Text(v));}
    if let Some(v)=validez{sets.push("validez = ?");vals.push(rusqlite::types::Value::Text(v));}
    if let Some(v)=moneda{sets.push("moneda = ?");vals.push(rusqlite::types::Value::Text(v));}
    sets.push("updated_at = ?");vals.push(rusqlite::types::Value::Text(now));vals.push(rusqlite::types::Value::Text(id.clone()));
    let db=db::conn(); let mut stmt=db.prepare(&format!("UPDATE quotes SET {} WHERE id = ?",sets.join(", ")))?; stmt.execute(rusqlite::params_from_iter(vals))?; drop(stmt); drop(db);
    let row=db::query_one("SELECT * FROM quotes WHERE id = ?", params![id])?.unwrap();
    Ok(json!({"ok":true,"quote":quote_view(&row)}))
}
fn money_full(v: f64) -> String { let r=util::round2(v);let s=format!("{:.2}",r.abs());let (i,d)=s.split_once('.').unwrap_or(("0","00"));let mut c=String::new();for (idx,ch) in i.chars().enumerate(){if idx>0&&(i.len()-idx)%3==0{c.push(',');}c.push(ch);}format!("{}{}.{}",if r<0.0{"-"}else{""},c,d) }
fn fecha_corta(iso: &str) -> String { util::parse_dt(iso).map(|d| d.format("%d/%m/%Y").to_string()).unwrap_or_else(|| iso.to_string()) }
fn escape_html(v: &str) -> String { v.replace('&',"&amp;").replace('<',"&lt;").replace('>',"&gt;").replace('"',"&quot;").replace('\'',"&#39;") }
pub async fn send_quote(payload: &Value, actor: Option<&Actor>) -> AppResult<Value> {
    let quote=env_quote(&util::s(payload,"id"))?; let view=quote_view(&quote);
    let items=view["items"].as_array().cloned().unwrap_or_default();
    let destino={let e=util::s(payload,"email"); if !e.is_empty(){e}else{let p=util::s(payload,"para"); if !p.is_empty(){p}else{let x=util::s(&view,"email_cliente"); if !x.is_empty(){x}else{util::s(&view["account"],"email")}}}};
    let destino=crate::smtp::emails_of(&destino).into_iter().next().unwrap_or_default();
    if destino.is_empty(){return Err(AppError::bad("Escribe el correo del cliente para enviar la cotización"));}
    if items.is_empty(){return Err(AppError::bad("La cotización no tiene partidas: agrega al menos un pedido antes de enviarla"));}
    let marca={let b=util::s(&config::public_settings(),"brand_name");if b.is_empty(){"Luxe Grip".to_string()}else{b}};
    let asunto={let a=util::text(util::s(payload,"asunto"),200);if a.is_empty(){format!("Propuesta {} · {}",util::s(&view,"numero"),marca)}else{a}};
    let nota={let m=util::s(payload,"mensaje");if m.is_empty(){util::text(util::s(payload,"cuerpo"),2000)}else{util::text(m,2000)}};
    let mut filas=String::new(); for it in &items { let detalle=util::s(it,"detalle"); filas.push_str(&format!("<tr><td style=\"padding:7px 0;border-bottom:1px solid #eee\">{}{}</td><td style=\"padding:7px 0;border-bottom:1px solid #eee;text-align:right\">{} {}</td><td style=\"padding:7px 0;border-bottom:1px solid #eee;text-align:right\">{}</td><td style=\"padding:7px 0;border-bottom:1px solid #eee;text-align:right\">{}</td></tr>",escape_html(&util::s(it,"concepto")),if detalle.is_empty(){String::new()}else{format!("<div style=\"font-size:11px;color:#777\">{}</div>",escape_html(&detalle))},util::n(it,"cantidad"),escape_html(&util::s(it,"unidad")),money_full(util::n(it,"precio")),money_full(util::n(it,"subtotal")))); }
    let lineas:Vec<String>=items.iter().map(|it| format!("- {} · {} {} × {} = {}",util::s(it,"concepto"),util::n(it,"cantidad"),util::s(it,"unidad"),money_full(util::n(it,"precio")),money_full(util::n(it,"subtotal")))).collect();
    let saludo=if util::s(&view,"firmante").is_empty(){util::s(&view,"cuenta")}else{util::s(&view,"firmante")};
    let nota_msg=if nota.is_empty(){format!("Te compartimos la propuesta {} con el detalle de tu pedido.",util::s(&view,"numero"))}else{nota.clone()};
    let texto=format!("Hola {saludo},\n\n{}\n\n{}\n\nSubtotal: {}\nDescuento ({}%): -{}\nEnvío: {}\nTotal: {}\n\nOferta válida hasta el {}.\n\nQuedamos atentos a tu confirmación.\n{marca}",nota_msg,lineas.join("\n"),money_full(util::n(&view,"subtotal")),util::n(&view,"descuento") as i64,money_full(util::n(&view,"descuentoImporte")),money_full(util::n(&view,"envio")),money_full(util::n(&view,"total")),fecha_corta(&util::s(&view,"validez")));
    let html=format!("<div style=\"font-family:Arial,Helvetica,sans-serif;font-size:13px;color:#1a1a1a;max-width:640px\"><div style=\"border-bottom:2px solid #C6A15B;padding-bottom:10px;margin-bottom:18px\"><div style=\"font-size:19px;font-weight:700\">{marca}</div><div style=\"font-size:11px;color:#777\">Propuesta {}</div></div><p>Hola {},</p><p>{}</p><table style=\"width:100%;border-collapse:collapse;font-size:12px\"><tbody>{filas}</tbody></table><table style=\"width:100%;border-collapse:collapse;margin-top:16px;font-size:12px\"><tr><td>Subtotal</td><td style=\"text-align:right\">{}</td></tr><tr><td>Descuento ({}%)</td><td style=\"text-align:right\">-{}</td></tr><tr><td>Envío</td><td style=\"text-align:right\">{}</td></tr><tr><td style=\"font-weight:700\">Total</td><td style=\"text-align:right;font-weight:700\">{}</td></tr></table><p>Oferta válida hasta el {}.</p><p>Quedamos atentos a tu confirmación.<br>{marca}</p></div>",escape_html(&util::s(&view,"numero")),escape_html(&saludo),escape_html(&nota_msg),money_full(util::n(&view,"subtotal")),util::n(&view,"descuento") as i64,money_full(util::n(&view,"descuentoImporte")),money_full(util::n(&view,"envio")),money_full(util::n(&view,"total")),fecha_corta(&util::s(&view,"validez")));
    let args=json!({"para":destino,"asunto":asunto,"cuerpo":texto,"html":html,"cuenta":util::s(&view,"cuenta"),"contacto":util::s(&view,"firmante"),"accountId":util::s(&view,"accountId"),"origen":"cotizacion"});
    let res=crate::api_email::dispatch("emailSend",&args,actor).await.ok_or_else(||AppError::status(500,"Módulo de correo no disponible"))??;
    let ahora=util::now_iso(); let qid=util::s(&quote,"id");
    db::execute("UPDATE quotes SET estado = 'enviada', email_cliente = ?, enviada_at = ?, updated_at = ? WHERE id = ?",params![destino,ahora,ahora,qid])?;
    let _=db::execute("INSERT INTO audit_log (actor_id, actor, accion, entidad, entidad_id, detalle, ts) VALUES (?, ?, 'enviar', 'cotizacion', ?, ?, ?)",params![actor.map(|a|a.id.clone()).unwrap_or_default(),actor.map(|a|a.nombre.clone()).unwrap_or_else(||"Sistema".into()),qid,format!("{} · {destino}",util::s(&view,"numero")),ahora]);
    let row=db::query_one("SELECT * FROM quotes WHERE id = ?",params![qid])?.unwrap();
    Ok(json!({"ok":true,"enviada":true,"para":destino,"correo_id":res.get("id"),"aviso":res.get("aviso"),"quote":quote_view(&row)}))
}
pub fn quote_draft(payload: &Value) -> AppResult<Value> { let quote=env_quote(&util::s(payload,"id"))?; let qid=util::s(&quote,"id"); db::execute("UPDATE quotes SET estado = 'borrador', updated_at = ? WHERE id = ?",params![util::now_iso(),qid])?; let row=db::query_one("SELECT * FROM quotes WHERE id = ?",params![qid])?.unwrap(); Ok(json!({"ok":true,"quote":quote_view(&row)})) }
pub fn delete_quote(payload: &Value) -> AppResult<Value> { let id={let a=util::s(payload,"id");if a.is_empty(){util::s(payload,"quoteId")}else{a}}; let quote=env_quote(&id)?; let qid=util::s(&quote,"id"); db::execute("DELETE FROM quote_items WHERE quote_id = ?",params![qid])?; db::execute("DELETE FROM quotes WHERE id = ?",params![qid])?; Ok(json!({"ok":true,"eliminada":qid,"numero":util::s(&quote,"numero"),"cuenta":util::s(&quote,"cuenta")})) }

pub async fn dispatch(method: &str, payload: &Value, actor: Option<&Actor>) -> Option<AppResult<Value>> {
    match method {
        "quotesData" => Some(quotes_data()),
        "quoteDetail" => Some(quote_detail(payload)),
        "createQuote" => Some(create_quote(payload)),
        "addQuoteItem" => Some(add_quote_item(payload)),
        "saveQuote" => Some(save_quote(payload)),
        "sendQuote" => Some(send_quote(payload, actor).await),
        "quoteDraft" => Some(quote_draft(payload)),
        "deleteQuote" => Some(delete_quote(payload)),
        _ => None,
    }
}
