use crate::config;
use crate::db;
use crate::error::{AppError, AppResult};
use crate::users::{self, Actor};
use crate::util;
use rusqlite::params;
use serde_json::{json, Map, Value};

fn flag() -> i64 { config::env_flag() }
fn norm(v: &str) -> String { v.to_lowercase().chars().map(|c| match c { 'á'|'à'|'ä'|'â'=>'a','é'|'è'|'ë'|'ê'=>'e','í'|'ì'|'ï'|'î'=>'i','ó'|'ò'|'ö'|'ô'=>'o','ú'|'ù'|'ü'|'û'=>'u','ñ'=>'n',_=>c }).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ") }
fn money_short(v: f64) -> String { let a=v.abs(); if a>=1_000_000.0 { format!("${:.1}M",v/1_000_000.0) } else if a>=1000.0 { format!("${:.1}k",v/1000.0) } else { format!("${:.0}",v) } }
fn workspace_name(actor: Option<&Actor>) -> String { actor.map(|a| if a.nombre.is_empty(){a.usuario.clone()}else{a.nombre.clone()}).unwrap_or_else(|| "Sistema".into()) }
fn audit(actor: Option<&Actor>, accion:&str, entidad:&str, id:&str, detalle:&str) { let _=db::execute("INSERT INTO audit_log (actor_id, actor, accion, entidad, entidad_id, detalle, ts) VALUES (?,?,?,?,?,?,?)",params![actor.map(|a|a.id.clone()).unwrap_or_default(),workspace_name(actor),accion,entidad,id,detalle,util::now_iso()]); }

fn sales_rows() -> (Vec<Value>, Vec<Value>, Vec<Value>) {
    let orders = db::query_all("SELECT * FROM custom_orders WHERE is_demo = ?", params![flag()]).unwrap_or_default();
    let accounts = db::query_all("SELECT * FROM accounts WHERE is_demo = ?", params![flag()]).unwrap_or_default();
    let shipments = db::query_all("SELECT * FROM shipments WHERE is_demo = ? ORDER BY created_at", params![flag()]).unwrap_or_default();
    (orders, accounts, shipments)
}
fn order_total(o:&Value)->f64{ if util::n(o,"precio_total")>0.0{util::n(o,"precio_total")}else{util::n(o,"precio").max(0.0)*util::n(o,"cantidad").max(1.0)} }
fn order_open(o:&Value)->bool{ let e=util::s(o,"estado"); e!="Enviado" && e!="Cancelado" }

fn kpis_and_more() -> Value {
    let (orders, accounts, shipments) = sales_rows();
    let settings = config::public_settings();
    let meta = util::n(&settings,"meta_q4").max(0.0);
    let total: f64 = orders.iter().filter(|o| !matches!(util::s(o,"estado").as_str(),"Cancelado")).map(order_total).sum();
    let open: Vec<&Value> = orders.iter().filter(|o| order_open(o)).collect();
    let open_value: f64 = open.iter().map(|o| order_total(o)).sum();
    let closed_total = util::round2(total);
    let sales_count = orders.iter().filter(|o| !matches!(util::s(o,"estado").as_str(),"Cancelado")).count();
    let mut clients = std::collections::HashSet::new();
    for o in &orders { let a=util::s(o,"account_id"); if !a.is_empty(){clients.insert(a);} else if !util::s(o,"cuenta").is_empty(){clients.insert(norm(&util::s(o,"cuenta")));} }
    let projection = if closed_total > 0.0 { util::round2(closed_total * 1.15) } else { 0.0 };
    let t = util::today_iso();
    let active = orders.iter().filter(|o| { let f=util::s(o,"updated_at"); f.chars().take(10).collect::<String>() >= t[..7].to_string()+"-01" }).count() as f64;
    let velocity = util::round2(open_value / active.max(1.0));
    let risk_accounts = accounts.iter().filter(|a| { let s=util::n(a,"salud"); s>0.0 && s<50.0 }).count();
    let mut by_state: Map<String,Value> = Map::new();
    let mut by_city: Map<String,Value> = Map::new();
    let mut materials: Map<String,Value> = Map::new();
    let acc_by_id: Map<String,Value> = accounts.iter().map(|a|(util::s(a,"id"),a.clone())).collect();
    for o in &orders {
        if matches!(util::s(o,"estado").as_str(),"Cancelado"){continue;}
        let stake=util::s(o,"estado"); let entry=by_state.entry(stake.clone()).or_insert_with(||json!({"estado":stake.clone(),"pedidos":0,"valor":0.0,"clientes":0})); entry["pedidos"]=json!(util::n(entry,"pedidos") as i64+1); entry["valor"]=json!(util::round2(util::n(entry,"valor")+order_total(o)));
        let acc=acc_by_id.get(&util::s(o,"account_id"));
        let city=acc.map(|a|util::s(a,"ciudad")).unwrap_or_default(); let st=acc.map(|a|util::s(a,"estado")).unwrap_or_default();
        if !city.is_empty(){let key=format!("{city}|{st}");let e=by_city.entry(key).or_insert_with(||json!({"ciudad":city,"estado":st,"pedidos":0,"valor":0.0}));e["pedidos"]=json!(util::n(e,"pedidos") as i64+1);e["valor"]=json!(util::round2(util::n(e,"valor")+order_total(o)));}
        let mat=util::s(o,"material"); if !mat.is_empty(){let e=materials.entry(mat.clone()).or_insert_with(||json!({"material":mat,"pedidos":0,"unidades":0}));e["pedidos"]=json!(util::n(e,"pedidos") as i64+1);e["unidades"]=json!(util::n(e,"unidades") as i64+util::n(o,"cantidad") as i64);}
    }
    let zones:Vec<Value>=by_state.into_values().collect();
    let mut top_cities:Vec<Value>=by_city.into_values().collect(); top_cities.sort_by(|a,b|util::n(b,"valor").partial_cmp(&util::n(a,"valor")).unwrap_or(std::cmp::Ordering::Equal));
    let mut materials:Vec<Value>=materials.into_values().collect(); materials.sort_by(|a,b|util::n(b,"pedidos").partial_cmp(&util::n(a,"pedidos")).unwrap_or(std::cmp::Ordering::Equal));
    let users_list = users::list_users();
    let sellers:Vec<Value>=users_list.iter().filter(|u|util::truthy(u.get("activo"))).map(|u|{let name=util::s(u,"nombre");let owned:Vec<&Value>=orders.iter().filter(|o|util::s(o,"cuenta").to_lowercase()==name.to_lowercase()||util::s(o,"cuenta").to_lowercase()==util::s(u,"usuario").to_lowercase()).collect();let val:Vec<f64>=owned.iter().map(|o|order_total(o)).collect();let logrado=util::round2(val.iter().sum());json!({"id":util::s(u,"id"),"nombre":name,"rol":util::s(u,"rol"),"esVendedor":util::s(u,"rol")=="ventas","meta":0,"logrado":logrado,"pct":0,"pedidos":owned.len(),"clientes":0,"ciudades":[],"ticketPromedio":if owned.is_empty(){0.0}else{util::round2(logrado/owned.len() as f64)}})}).collect();
    let sin_ubicacion:Vec<Value>=accounts.iter().filter(|a|util::s(a,"ciudad").is_empty()).map(|a|json!({"id":util::s(a,"id"),"nombre":util::s(a,"nombre"),"telefono":util::s(a,"telefono")})).collect();
    let atrasadas=0;
    let response_rate=if orders.is_empty(){0.0}else{util::round2((orders.iter().filter(|o|!order_open(o)).count() as f64/orders.len() as f64)*100.0)};
    let kpis=json!({"meta":meta,"closed":closed_total,"achievedPct":if meta>0.0{util::round2(closed_total/meta*100.0)}else{0.0},"projectionAmount":projection,"projectionPct":if meta>0.0{util::round2(projection/meta*100.0)}else{0.0},"velocity":velocity,"responseRate":response_rate,"riskAccounts":risk_accounts,"openOrders":open.len(),"openValue":util::round2(open_value),"clientes":accounts.len(),"clientesConCompras":clients.len(),"pedidos":sales_count,"ticketPromedio":if sales_count>0{util::round2(closed_total/sales_count as f64)}else{0.0},"ubicaciones":top_cities.len(),"atrasadas":atrasadas});
    let coaching=vec![json!({"titulo":if closed_total>0.0{"Cartera en movimiento".to_string()}else{"Sin ventas todavía".to_string()},"detalle":if closed_total>0.0{format!("Hay {} vendidos en {} pedidos de {} clientes.",money_short(closed_total),sales_count,clients.len())}else{"Cuando registres clientes y pedidos aquí aparecerán las metas y el avance.".to_string()},"tono":if closed_total>0.0{"positivo"}else{"alerta"}})];
    let channels:Vec<Value>=["WhatsApp Business","Instagram DM & Reels","Facebook Lead Ads","Cotizador Web Directo"].iter().map(|c|json!({"canal":c,"deals":0,"pct":0})).collect();
    json!({"ok":true,"source":"pedidos","kpis":kpis,"sellers":sellers,"coaching":coaching,"zones":zones,"topCities":top_cities,"sinUbicacion":sin_ubicacion,"channels":channels,"lowStock":[],"materials":materials,"shipments":shipments})
}
pub fn analytics_data() -> AppResult<Value> { let m=kpis_and_more(); Ok(json!({"analytics":m,"citySales":m.get("topCities").cloned().unwrap_or(json!([]))})) }
pub fn city_sales() -> AppResult<Value> { Ok(kpis_and_more().get("topCities").cloned().unwrap_or(json!([]))) }

fn pipeline_deals() -> Vec<Value> {
    let raw = db::query_one("SELECT value FROM app_state WHERE key = 'pipelineData'", []).ok().flatten().map(|r| util::s(&r,"value")).unwrap_or_default();
    let data: Value = serde_json::from_str(&raw).unwrap_or(json!({}));
    let mut out=Vec::new();
    if let Some(stages)=data.get("stages").and_then(|v|v.as_array()) { for st in stages { let name={let n=util::s(st,"nombre");if n.is_empty(){let n2=util::s(st,"name");if n2.is_empty(){util::s(st,"id")}else{n2}}else{n}}; let won=norm(&format!("{} {}",name,util::s(st,"id"))).contains("ganad")||norm(&name).contains("cerrad");let lost=norm(&name).contains("perdid");for d in st.get("deals").and_then(|v|v.as_array()).cloned().unwrap_or_default(){let mut obj=match d{Value::Object(m)=>m,_=>Map::new()};obj.insert("etapa".into(),json!(util::s(st,"id")));obj.insert("etapaNombre".into(),json!(name));obj.insert("conv".into(),json!(util::n(st,"conv")));obj.insert("won".into(),json!(won));obj.insert("lost".into(),json!(lost));out.push(Value::Object(obj));}}}
    out
}
fn finance_summary() -> Value { let (orders,_,shipments)=sales_rows(); let total:f64=orders.iter().map(order_total).sum(); let costs:f64=orders.iter().map(|o|util::n(o,"costo_productos")+util::n(o,"costo_envio")+util::n(o,"otros_costos")).sum(); let cobrado=db::scalar_f64("SELECT COALESCE(SUM(monto),0) FROM order_payments WHERE is_demo = ?",params![flag()]); json!({"ventas":util::round2(total),"costos":util::round2(costs),"utilidad":util::round2(total-costs),"cobrado":util::round2(cobrado),"saldo":util::round2(total-cobrado),"pedidos":orders.len(),"envios":shipments.len()}) }

pub fn real_dashboard_data() -> AppResult<Value> {
    let m=kpis_and_more(); let kpis=&m["kpis"];
    let deals=pipeline_deals(); let open:Vec<&Value>=deals.iter().filter(|d|!util::truthy(d.get("won"))&&!util::truthy(d.get("lost"))).collect();
    let closed:Vec<&Value>=deals.iter().filter(|d|util::truthy(d.get("won"))||util::truthy(d.get("lost"))).collect();
    let won:Vec<&&Value>=closed.iter().filter(|d|util::truthy(d.get("won"))).collect();
    let weighted=util::round2(open.iter().map(|d|{let p=if d.get("probabilidad").is_some(){util::n(d,"probabilidad")}else{util::n(d,"conv")};util::n(d,"valor")*p.clamp(0.0,100.0)/100.0}).sum());
    let conversion=if closed.is_empty(){0.0}else{util::round2((won.len() as f64/closed.len() as f64)*100.0)};
    let (_,accounts,shipments)=sales_rows();
    let closed_q4=util::round2(shipments.iter().map(|s|util::n(s,"valor")).sum::<f64>());
    let meta=util::n(kpis,"meta");
    let mut priority:Vec<Value>=open.clone().into_iter().map(|d|json!({"id":util::s(d,"id"),"cuenta":util::s(d,"cuenta"),"accountId":util::s(d,"accountId"),"etapa":util::s(d,"etapa"),"etapaNombre":util::s(d,"etapaNombre"),"valor":util::n(d,"valor"),"score":util::n(d,"score").clamp(0.0,100.0),"owner":util::s(d,"owner")})).collect();
    priority.sort_by(|a,b|util::n(b,"score").partial_cmp(&util::n(a,"score")).unwrap_or(std::cmp::Ordering::Equal).then(util::n(b,"valor").partial_cmp(&util::n(a,"valor")).unwrap_or(std::cmp::Ordering::Equal))); priority.truncate(6);
    let mut high=0.0;let mut mid=0.0;let mut low=0.0;for d in &open{let p=if d.get("probabilidad").is_some(){util::n(d,"probabilidad")}else{util::n(d,"conv")};let v=util::n(d,"valor");if p>=70.0{high+=v}else if p>=40.0{mid+=v}else{low+=v}} let ht=high+mid+low;let hs=if ht>0.0{util::round2(((high*0.92+mid*0.55+low*0.18)/ht)*100.0)}else{0.0};
    let months=["ene","feb","mar","abr","may","jun","jul","ago","sep","oct","nov","dic"]; let now=chrono::Utc::now();
    let forecast=json!({"labels":["-3","-2","-1","Ahora","+1","+2","+3","+4"],"actual":[0,0,0,closed_q4,0,0,0,0],"forecast":[Value::Null,Value::Null,Value::Null,Value::Null,0,0,0,0]});
    let _=(months,now);
    let mut acc_keys=std::collections::HashSet::new(); for a in &accounts{let sal=util::n(a,"salud");if sal>0.0&&sal<50.0{acc_keys.insert(util::s(a,"id"));}}
    Ok(json!({"ok":true,"source":"inventario+pipeline","finance":finance_summary(),"kpis":{"closedQ4":closed_q4,"closedMetaPct":if meta>0.0{util::round2(closed_q4/meta*100.0)}else{0.0},"pipelineWeighted":weighted,"pipelineCount":open.len(),"conversion":conversion,"cycleDays":util::n(kpis,"velocity").max(1.0),"riskAccounts":acc_keys.len(),"riskValue":util::round2(accounts.iter().filter(|a|acc_keys.contains(&util::s(a,"id"))).map(|a|util::n(a,"arr")).sum::<f64>())},"forecast":forecast,"health":{"score":hs,"high":util::round2(high),"mid":util::round2(mid),"low":util::round2(low),"total":util::round2(ht)},"priority":priority,"risk":Value::Null}))
}

pub fn real_global_search(payload:&Value, actor:Option<&Actor>) -> AppResult<Value> {
    let raw={let q=util::s(payload,"q");if q.is_empty(){let q2=util::s(payload,"query");if q2.is_empty(){util::js_string(payload)}else{q2}}else{q}}; let needle=norm(&raw);
    if needle.is_empty(){return Ok(json!({"accounts":[],"deals":[],"contacts":[],"quotes":[]}));}
    let actor=actor.ok_or_else(||AppError::unauthorized("Sesión no válida"))?; let matches=|v:&str|norm(v).contains(&needle);
    let mut accounts_out=Vec::new(); let mut contacts=Vec::new(); let mut deals=Vec::new(); let mut quotes=Vec::new();
    if actor.can(Some(users::Rule::All(&["account"]))) { for a in db::query_all("SELECT * FROM accounts WHERE is_demo = ?",params![flag()])? { if matches(&format!("{} {} {} {} {} {} {} {}",util::s(&a,"nombre"),util::s(&a,"industria"),util::s(&a,"ciudad"),util::s(&a,"estado"),util::s(&a,"contacto"),util::s(&a,"email"),util::s(&a,"tax_id"),util::s(&a,"telefono"))) { let meta=[util::s(&a,"industria"),util::s(&a,"ciudad"),util::s(&a,"estado"),util::s(&a,"tax_id"),util::s(&a,"telefono")].into_iter().filter(|x|!x.is_empty()).collect::<Vec<_>>().join(" · "); accounts_out.push(json!({"id":util::s(&a,"id"),"nombre":util::s(&a,"nombre"),"meta":meta})); } let c=util::s(&a,"contacto"); if !c.is_empty()&&matches(&format!("{c} {}",util::s(&a,"nombre"))){let email=util::s(&a,"email");contacts.push(json!({"id":util::s(&a,"id"),"nombre":c,"meta":format!("Contacto · {}{}",util::s(&a,"nombre"),if email.is_empty(){String::new()}else{format!(" · {email}")})}));} } }
    if actor.can(Some(users::Rule::All(&["pipeline"]))) { for d in pipeline_deals() { if util::s(&d,"accountId").is_empty(){continue;} if matches(&format!("{} {}",util::s(&d,"cuenta"),util::s(&d,"owner"))){deals.push(json!({"id":util::s(&d,"accountId"),"nombre":if util::s(&d,"cuenta").is_empty(){"Oportunidad".to_string()}else{util::s(&d,"cuenta")},"meta":format!("{} · {}",util::s(&d,"etapaNombre"),money_short(util::n(&d,"valor")))}));} } }
    if actor.can(Some(users::Rule::All(&["quotes"]))) { for row in db::query_all("SELECT * FROM quotes WHERE is_demo = ? ORDER BY created_at DESC",params![flag()])? { let v=crate::api_quotes::quote_view(&row); if matches(&format!("{} {}",util::s(&v,"numero"),util::s(&v,"cuenta"))){quotes.push(json!({"id":util::s(&v,"id"),"nombre":util::s(&v,"numero"),"meta":format!("{} · {}",util::s(&v,"cuenta"),money_short(util::n(&v,"total")))}));} } }
    accounts_out.truncate(8);contacts.truncate(8);deals.truncate(8);quotes.truncate(8);
    Ok(json!({"accounts":accounts_out,"deals":deals,"contacts":contacts,"quotes":quotes}))
}

pub fn real_audience_data() -> AppResult<Value> {
    let accounts=db::query_all("SELECT * FROM accounts WHERE is_demo = ?",params![flag()])?; let shipments=db::query_all("SELECT * FROM shipments WHERE is_demo = ?",params![flag()])?;
    let mut rows=Vec::new(); for a in &accounts { let aid=util::s(a,"id"); let name=norm(&util::s(a,"nombre")); let list:Vec<&Value>=shipments.iter().filter(|s|{let k=util::s(s,"account_id");if k.is_empty(){norm(&util::s(s,"cuenta"))==name}else{k==aid}}).collect(); let pedidos=list.len(); let valor=util::round2(list.iter().map(|s|util::n(s,"valor")).sum()); let primera=list.iter().map(|s|util::s(s,"created_at")).min().unwrap_or_default(); let ultima=list.iter().map(|s|util::s(s,"created_at")).max().unwrap_or_default(); rows.push(json!({"id":format!("CON-{aid}"),"nombre":if util::s(a,"contacto").is_empty(){util::s(a,"nombre")}else{util::s(a,"contacto")},"email":"","telefono":util::s(a,"telefono"),"cargo":"","rol":"Principal","postura":"Neutral","accountId":aid,"cuenta":util::s(a,"nombre"),"industria":util::s(a,"industria"),"dominio":"","owner":util::s(a,"owner"),"ciudad":util::s(a,"ciudad"),"estado":util::s(a,"estado"),"zip":util::s(a,"zip"),"ciudadEnvio":list.first().map(|s|util::s(s,"ciudad")).unwrap_or_default(),"estadoEnvio":list.first().map(|s|util::s(s,"estado_geo")).unwrap_or_default(),"zipEnvio":list.first().map(|s|util::s(s,"zip")).unwrap_or_default(),"pedidos":pedidos,"valor":valor,"primera":primera,"ultima":ultima,"productos":""})); }
    let total=util::round2(rows.iter().map(|r|util::n(r,"valor")).sum()); let con_compras=rows.iter().filter(|r|util::n(r,"pedidos")>0.0).count(); let con_tel=rows.iter().filter(|r|!util::s(r,"telefono").is_empty()).count();
    Ok(json!({"rows":rows,"generatedAt":util::now_iso(),"estados":[],"productos":[],"totals":{"contactos":rows.len(),"conEmail":0,"conTelefono":con_tel,"conCompras":con_compras,"valor":total}}))
}

pub fn timeline_data() -> AppResult<Value> {
    let shipments=db::query_all("SELECT * FROM shipments WHERE is_demo = ?",params![flag()])?; let orders=db::query_all("SELECT * FROM custom_orders WHERE is_demo = ?",params![flag()])?; let today=util::today_iso();
    let envios:Vec<Value>=shipments.iter().map(|s|{let f={let e=util::s(s,"eta");if e.is_empty(){util::s(s,"created_at").chars().take(10).collect::<String>()}else{e.chars().take(10).collect()}};let dias=util::days_between(&today,&f);json!({"id":util::s(s,"id"),"numero":util::s(s,"numero"),"cuenta":util::s(s,"cuenta"),"guia":util::s(s,"guia"),"transportista":util::s(s,"transportista"),"estado":util::s(s,"estado"),"ciudad":util::s(s,"ciudad"),"fecha":f,"dias":dias,"tipo":"envio"})}).collect();
    let pedidos:Vec<Value>=orders.iter().map(|o|{let f={let x=util::s(o,"fecha_compromiso");if x.is_empty(){util::s(o,"created_at").chars().take(10).collect::<String>()}else{x.chars().take(10).collect()}};let dias=util::days_between(&today,&f);json!({"id":util::s(o,"id"),"numero":util::s(o,"numero"),"cuenta":util::s(o,"cuenta"),"producto":util::s(o,"producto"),"estado":util::s(o,"estado"),"prioridad":util::s(o,"prioridad"),"fecha":f,"dias":dias,"tipo":"pedido"})}).collect();
    let abiertos=|e:&str| { let l=e.to_lowercase(); !l.contains("entregado") && !l.contains("cancelado") };
    let mut proximas:Vec<Value>=envios.iter().filter(|e|{let d=e.get("dias").and_then(|v|v.as_i64()).unwrap_or(-999);d>=0&&d<=21&&abiertos(&util::s(e,"estado"))}).cloned().collect(); proximas.sort_by_key(|e|e.get("dias").and_then(|v|v.as_i64()).unwrap_or(999)); proximas.truncate(10);
    let count=|f:&dyn Fn(&Value)->bool|envios.iter().filter(|e|f(e)).count();
    Ok(json!({"hoy":util::now_iso(),"proximas":proximas,"envios":envios,"pedidos":pedidos,"resumen":{"proximas7":count(&|e|{let d=e.get("dias").and_then(|v|v.as_i64()).unwrap_or(-999);d>=0&&d<=7&&abiertos(&util::s(e,"estado"))}),"atrasadas":count(&|e|{let d=e.get("dias").and_then(|v|v.as_i64()).unwrap_or(999);d<0&&abiertos(&util::s(e,"estado"))}),"enTransito":count(&|e|{let x=util::s(e,"estado").to_lowercase();x.contains("transito")||x.contains("tránsito")||x.contains("preparando")||x.contains("listo")}),"pedidosActivos":orders.iter().filter(|o|order_open(o)).count(),"entregadas":count(&|e|util::s(e,"estado").to_lowercase().contains("entregado"))}}))
}

pub fn real_team_data() -> AppResult<Value> {
    let m=kpis_and_more(); let settings=config::public_settings(); let team_state=db::query_one("SELECT value FROM app_state WHERE key = 'teamData'",[]).ok().flatten().and_then(|r|serde_json::from_str::<Value>(&util::s(&r,"value")).ok()).unwrap_or(json!({})); let metas:std::collections::HashMap<String,f64>=team_state.get("members").and_then(|v|v.as_array()).map(|arr|arr.iter().map(|x|(util::s(x,"id"),util::n(x,"meta"))).collect()).unwrap_or_default();
    let areas_def=[("direccion","Dirección"),("ventas","Ventas"),("operaciones","Operaciones"),("soporte","Soporte")]; let mut areas:Vec<Value>=areas_def.iter().map(|(k,l)|json!({"key":k,"label":l,"total":0})).collect();
    let sellers=m["sellers"].as_array().cloned().unwrap_or_default(); let mut members=Vec::new();
    for s in &sellers { let area=if util::s(s,"esVendedor")=="true"{"ventas"}else{"ventas"}; if let Some(b)=areas.iter_mut().find(|a|a["key"]==area){b["total"]=json!(util::n(b,"total") as i64+1);} let mut item=s.clone(); let meta=metas.get(&util::s(s,"id")).copied().unwrap_or(0.0); item["meta"]=json!(meta); item["pct"]=json!(if meta>0.0{util::round2(util::n(s,"logrado")/meta*100.0)}else{0.0}); item["area"]=json!(area); item["areaLabel"]=json!("Ventas"); item["avatar"]=json!(util::s(s,"nombre").chars().take(2).collect::<String>().to_uppercase()); item["ciudades"]=json!([]); item["ubicaciones"]=json!([]); item["vendedor"]=json!(true); members.push(item); }
    let vendedores=members.iter().filter(|x|util::truthy(x.get("vendedor"))).count();
    let _=settings;
    Ok(json!({"ok":true,"areas":areas,"members":members,"total":members.len(),"vendedores":vendedores,"source":"usuarios"}))
}
pub fn save_user_quotas(payload:&Value) -> AppResult<Value> {
    let quotas=payload.get("quotas").and_then(|v|v.as_array()).cloned().unwrap_or_default();
    let mut team:Value=db::query_one("SELECT value FROM app_state WHERE key = 'teamData'",[]).ok().flatten().and_then(|r|serde_json::from_str(&util::s(&r,"value")).ok()).unwrap_or(json!({"members":[]}));
    let mut members=team.get("members").and_then(|v|v.as_array()).cloned().unwrap_or_default();
    for q in &quotas { let id={let i=util::s(q,"id");if i.is_empty(){util::s(q,"userId")}else{i}}; let meta=util::n(q,"meta"); if let Some(pos)=members.iter().position(|m|util::s(m,"id")==id){members[pos]["meta"]=json!(meta);}else{members.push(json!({"id":id,"meta":meta}));} }
    team["members"]=Value::Array(members.clone()); let json_text=team.to_string(); db::execute("INSERT INTO app_state (key, value, updated_at) VALUES ('teamData', ?, ?) ON CONFLICT(key) DO UPDATE SET value=excluded.value, updated_at=excluded.updated_at",params![json_text,util::now_iso()])?;
    let meta=util::round2(members.iter().map(|m|util::n(m,"meta")).sum()); Ok(json!({"ok":true,"meta":meta,"members":members.len()}))
}
pub fn real_member_profile(payload:&Value, actor:Option<&Actor>) -> AppResult<Value> {
    let id={let i=util::s(payload,"id");if i.is_empty(){let u=util::s(payload,"userId");if u.is_empty(){actor.map(|a|a.id.clone()).unwrap_or_default()}else{u}}else{i}};
    let team=real_team_data()?; let member=team["members"].as_array().and_then(|arr|arr.iter().find(|m|util::s(m,"id")==id)).cloned().unwrap_or_else(||json!({"id":id,"nombre":workspace_name(actor),"meta":0,"pct":0,"logrado":0}));
    let value=util::n(&member,"logrado"); let pct=util::n(&member,"pct");
    Ok(json!({"ok":true,"member":member,"kpis":[{"k":"Ventas registradas","v":value,"money":true,"hint":"pedidos"},{"k":"Meta del trimestre","v":util::n(&member,"meta"),"money":true,"hint":format!("{pct}% cumplido")}],"sections":[],"timeline":[]}))
}

pub async fn dispatch(method:&str,payload:&Value,actor:Option<&Actor>)->Option<AppResult<Value>> {
    match method {
        "analyticsData"=>Some(analytics_data()), "citySales"=>Some(city_sales()), "realDashboardData"=>Some(real_dashboard_data()), "realGlobalSearch"=>Some(real_global_search(payload,actor)), "realAudienceData"=>Some(real_audience_data()), "timelineData"=>Some(timeline_data()), "saveUserQuotas"=>Some(save_user_quotas(payload)), "realTeamData"=>Some(real_team_data()), "realMemberProfile"=>Some(real_member_profile(payload,actor)), _=>None,
    }
}
