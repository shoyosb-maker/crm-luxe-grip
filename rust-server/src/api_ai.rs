use crate::config;
use crate::db;
use crate::error::{AppError, AppResult};
use crate::users::Actor;
use crate::util;
use rusqlite::params;
use serde_json::{json, Map, Value};

fn key_for(raw: &Map<String,Value>, provider: &str) -> String { config::raw_str(raw, config::provider_info(provider).key_setting) }
fn model_for(provider: &str, tier: &str, raw: &Map<String,Value>) -> String {
    let p = config::provider_info(provider);
    if let Ok(models) = serde_json::from_str::<Value>(&config::raw_str(raw, "ai_models")) { if let Some(m) = models.get(provider).and_then(|x| x.get(tier)).and_then(|x| x.as_str()) { if !m.is_empty() { return m.to_string(); } } }
    if tier == "fast" { p.fast.to_string() } else { p.smart.to_string() }
}
fn qwen_base(raw: &Map<String,Value>, key: &str) -> String {
    let manual = config::raw_str(raw, "qwen_base_url").trim().trim_end_matches('/').to_string();
    if !manual.is_empty() { return manual; }
    if key.trim().starts_with("sk-sp-") { "https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1".to_string() } else { "https://dashscope-intl.aliyuncs.com/compatible-mode/v1".to_string() }
}
fn endpoint(provider: &str, raw: &Map<String,Value>, key: &str) -> String {
    let p = config::provider_info(provider);
    if provider == "qwen" { format!("{}/chat/completions", qwen_base(raw, key)) } else { p.url.to_string() }
}
fn voice_settings(raw: &Map<String,Value>) -> Value {
    let chat_key = config::raw_str(raw,"ai_key_qwen"); let own = config::raw_str(raw,"qwen_voice_key"); let voice_key = if own.trim().is_empty(){chat_key.clone()}else{own.clone()};
    let plan = voice_key.starts_with("sk-sp-");
    let default_host = "dashscope-intl.aliyuncs.com";
    let saved = config::raw_str(raw,"qwen_audio_host");
    let host = if !saved.is_empty() && !(plan && saved == default_host) { saved } else if plan { "token-plan.cn-beijing.maas.aliyuncs.com".to_string() } else { default_host.to_string() };
    let voice = { let v=config::raw_str(raw,"qwen_voice"); if v.is_empty(){config::DEFAULT_VOICE.to_string()}else{v} };
    let asr_model = { let m=config::raw_str(raw,"qwen_asr_model"); if m.is_empty(){if plan{"qwen-audio-3.0-asr-flash".to_string()}else{config::DEFAULT_ASR.to_string()}}else{m} };
    let tts_model = { let m=config::raw_str(raw,"qwen_tts_model"); if m.is_empty(){if plan{"qwen-audio-3.0-tts-plus".to_string()}else{config::DEFAULT_TTS.to_string()}}else{m} };
    let voice_key_set = !own.trim().is_empty();
    let voice_key_masked = util::mask_key(&own);
    let voice_key_updated = config::raw_str(raw,"qwen_voice_key_updated");
    json!({"host":host,"voice":voice,"asrModel":asr_model,"ttsModel":tts_model,"planToken":plan,"voiceKeySet":voice_key_set,"voiceKeyMasked":voice_key_masked,"voiceKeyUpdated":voice_key_updated})
}
pub fn ai_config() -> Value {
    let raw = config::raw_settings(); let routes = config::ai_routes(&raw);
    let provider = { let p = util::s(&routes,"default"); if config::provider(&p).is_some(){p}else{"deepseek".to_string()} };
    let info=config::provider_info(&provider); let has_key=!key_for(&raw,&provider).is_empty();
    let keys_set=config::ai_keys_set(&raw); let keys_masked=config::ai_keys_masked(&raw); let keys_updated=config::ai_keys_updated(&raw);
    let voz=voice_settings(&raw);
    let mut tareas=Map::new(); for (id,_,_) in config::TASKS { let prov=util::s(&routes,id); let (effective,model)=if *id=="audio" { let e=if !key_for(&raw,"qwen").is_empty(){"qwen"}else{&prov}; (e.to_string(), if e=="qwen"{util::s(&voz,"asrModel")}else if e=="openai"{"whisper-1".to_string()}else{"sin transcripción".to_string()}) } else { (prov.clone(),model_for(&prov,if *id=="fast"{"fast"}else{"smart"},&raw)) }; tareas.insert((*id).to_string(),json!({"provider":effective,"model":model})); }
    let mut provider_models=Map::new(); for p in config::PROVIDERS { provider_models.insert(p.key.to_string(),json!({"fast":model_for(p.key,"fast",&raw),"smart":model_for(p.key,"smart",&raw)})); }
    let providers:Vec<Value>=config::provider_list().into_iter().map(|mut p|{let key=util::s(&p,"key");p["hasKey"]=keys_set.get(&key).cloned().unwrap_or(json!(false));p["masked"]=keys_masked.get(&key).cloned().unwrap_or(json!(""));p["updated"]=keys_updated.get(&key).cloned().unwrap_or(json!(""));p}).collect();
    let tasks:Vec<Value>=config::TASKS.iter().map(|(id,label,hint)|json!({"id":id,"label":label,"hint":hint})).collect();
    let qkey=config::raw_str(&raw,"ai_key_qwen");
    let models=json!({"fast":model_for(&provider,"fast",&raw),"smart":model_for(&provider,"smart",&raw)});
    json!({"provider":provider,"label":info.label,"hasKey":has_key,"keysSet":keys_set,"keysMasked":keys_masked,"keysUpdated":keys_updated,"routes":routes,"tareas":tareas,"tasks":tasks,"providerModels":provider_models,"voz":voz,"baseUrl":qwen_base(&raw,&qkey),"baseUrlSaved":config::raw_str(&raw,"qwen_base_url"),"models":models,"modelsCustom":serde_json::from_str::<Value>(&config::raw_str(&raw,"ai_models")).unwrap_or(json!({})),"note":info.note,"providers":providers,"tools":[]})
}
pub fn ai_save_config(payload:&Value) -> AppResult<Value> {
    let raw=config::raw_settings(); let actual=config::ai_routes(&raw);
    let p_provider=util::s(payload,"provider"); let provider=if config::provider(&p_provider).is_some(){p_provider.clone()}else{util::s(&actual,"default")}; let slot=config::provider_info(&provider).key_setting;
    let mut accion="sin cambios".to_string(); let mut guardadas=Vec::new();
    let clear=matches!(payload.get("clearKey"),Some(Value::Bool(true)))||util::s(payload,"clearKey")=="true";
    if clear { db::execute("DELETE FROM settings WHERE key = ?",params![slot])?; db::execute("DELETE FROM settings WHERE key = ?",params![format!("ai_key_updated_{provider}")])?; accion="clave eliminada".into(); }
    else if let Some(keys)=payload.get("keys").and_then(|v|v.as_object()) { for p in config::PROVIDERS { let nueva=util::text(util::js_string(keys.get(p.key).unwrap_or(&Value::Null)),300); if nueva.is_empty(){continue;} db::put_setting(p.key_setting,&nueva)?; db::put_setting(&format!("ai_key_updated_{}",p.key),&util::now_iso())?; guardadas.push(p.label.to_string()); } if !guardadas.is_empty(){accion=if guardadas.len()==1{"clave guardada".to_string()}else{format!("{} claves guardadas",guardadas.len())};} }
    else if !util::s(payload,"apiKey").trim().is_empty() { db::put_setting(slot,&util::text(util::s(payload,"apiKey"),300))?; db::put_setting(&format!("ai_key_updated_{provider}"),&util::now_iso())?; accion="clave guardada".into(); }
    let mut routes=routes_from_value(&actual);
    if let Some(pr)=payload.get("routes").and_then(|v|v.as_object()) { for (id,_,_) in config::TASKS { let chosen=util::js_string(pr.get(*id).unwrap_or(&Value::Null)); if config::provider(&chosen).is_some(){routes.insert((*id).to_string(),chosen);} } }
    if config::provider(&p_provider).is_some() && payload.get("routes").is_none() && !clear { routes.insert("default".into(),provider.clone()); }
    let default_provider=routes.get("default").cloned().unwrap_or_else(||provider.clone()); db::put_setting("ai_routes",&serde_json::to_string(&routes).unwrap_or_default())?; db::put_setting("ai_provider",&default_provider)?;
    let mut models:Map<String,Value>=serde_json::from_str(&config::raw_str(&raw,"ai_models")).unwrap_or_default(); if let Some(m)=payload.get("models").and_then(|v|v.as_object()) { for p in config::PROVIDERS { if let Some(v)=m.get(p.key) { models.insert(p.key.to_string(),json!({"fast":util::text(util::s(v,"fast"),80),"smart":util::text(util::s(v,"smart"),80)})); } } }
    db::put_setting("ai_models",&Value::Object(models).to_string())?;
    if let Some(b)=payload.get("baseUrl") { let t=util::text(util::js_string(b),200); if t.is_empty(){db::execute("DELETE FROM settings WHERE key = 'qwen_base_url'",[])?;}else{db::put_setting("qwen_base_url",&t)?;} }
    if let Some(v)=payload.get("voice").and_then(|v|v.as_object()) { let own=util::js_string(v.get("key").unwrap_or(&Value::Null)); if matches!(v.get("clearKey"),Some(Value::Bool(true)))||util::js_string(v.get("clearKey").unwrap_or(&Value::Null))=="true" { db::execute("DELETE FROM settings WHERE key = 'qwen_voice_key'",[])?; db::execute("DELETE FROM settings WHERE key = 'qwen_voice_key_updated'",[])?; } else if !own.trim().is_empty(){db::put_setting("qwen_voice_key",&util::text(own,300))?;db::put_setting("qwen_voice_key_updated",&util::now_iso())?;} for (k,col) in [("host","qwen_audio_host"),("voice","qwen_voice"),("asrModel","qwen_asr_model"),("ttsModel","qwen_tts_model")] { if v.get(k).is_some(){db::put_setting(col,&util::text(util::js_string(v.get(k).unwrap()),120))?;} } }
    let mut out=ai_config(); out["ok"]=json!(true); out["accion"]=json!(accion); out["provider"]=json!(provider); out["savedKeys"]=json!(guardadas); Ok(out)
}
fn routes_from_value(v:&Value)->std::collections::HashMap<String,String>{let mut m=std::collections::HashMap::new();for (id,_,_) in config::TASKS{m.insert((*id).to_string(),util::s(v,id));}m}
fn resolve_task(raw:&Map<String,Value>, task:&str)->(String,String,String,String) {
    let routes=config::ai_routes(raw); let mut chosen=util::s(&routes, if task.is_empty(){"default"}else{task}); if key_for(raw,&chosen).is_empty(){let d=util::s(&routes,"default");if !key_for(raw,&d).is_empty(){chosen=d;}else if let Some(p)=config::PROVIDERS.iter().find(|p|!key_for(raw,p.key).is_empty()){chosen=p.key.to_string();}}
    let p=config::provider_info(&chosen); (chosen.to_string(),key_for(raw,&chosen),model_for(&chosen,"fast",raw),p.label.to_string())
}
async fn call_model(provider:&str,key:&str,model:&str,raw:&Map<String,Value>,system:&str,history:&[(String,String)]) -> AppResult<(String,u64)> {
    let client=reqwest::Client::builder().timeout(std::time::Duration::from_secs(60)).build()?;
    if provider=="anthropic" {
        let msgs:Vec<Value>=history.iter().map(|(r,c)|json!({"role":if r=="assistant"{"assistant"}else{"user"},"content":c})).collect();
        let body=json!({"model":model,"max_tokens":1200,"system":system,"messages":msgs});
        let res=client.post(endpoint(provider,raw,key)).header("x-api-key",key).header("anthropic-version","2023-06-01").header("content-type","application/json").json(&body).send().await?;
        let status=res.status(); let data:Value=res.json().await.unwrap_or(json!({})); if !status.is_success(){return Err(AppError::status(502,format!("El proveedor de IA respondió {}: {}",status.as_u16(),data.get("error").and_then(|e|e.get("message")).and_then(|m|m.as_str()).unwrap_or("error"))));}
        let text=data.get("content").and_then(|c|c.as_array()).map(|arr|arr.iter().filter_map(|x|x.get("text").and_then(|t|t.as_str())).collect::<Vec<_>>().join("")).unwrap_or_default();
        let tokens=data.get("usage").and_then(|u|u.get("input_tokens")).and_then(|v|v.as_u64()).unwrap_or(0)+data.get("usage").and_then(|u|u.get("output_tokens")).and_then(|v|v.as_u64()).unwrap_or(0);
        return Ok((text,tokens));
    }
    let mut msgs=vec![json!({"role":"system","content":system})]; for (r,c) in history { msgs.push(json!({"role":if r=="assistant"{"assistant"}else{"user"},"content":c})); }
    let body=json!({"model":model,"messages":msgs,"stream":false});
    let res=client.post(endpoint(provider,raw,key)).header("authorization",format!("Bearer {key}")).header("content-type","application/json").json(&body).send().await?;
    let status=res.status(); let data:Value=res.json().await.unwrap_or(json!({})); if !status.is_success(){return Err(AppError::status(502,format!("El proveedor de IA respondió {}: {}",status.as_u16(),data.get("error").and_then(|e|e.get("message")).and_then(|m|m.as_str()).unwrap_or("error"))));}
    let content=data.pointer("/choices/0/message/content").cloned().unwrap_or(json!("")); let text=match content { Value::String(s)=>s, Value::Array(items)=>items.iter().filter_map(|x|x.get("text").and_then(|t|t.as_str())).collect::<Vec<_>>().join(""), _=>String::new() };
    let tokens=data.get("usage").and_then(|u|u.get("total_tokens")).and_then(|v|v.as_u64()).unwrap_or(0); Ok((text,tokens))
}
fn audit(proposito:&str,provider:&str,model:&str,ok:bool,tokens:u64,ms:i64,actor:Option<&Actor>,detalle:&str){let _=db::execute("INSERT INTO ai_audit (proposito, proveedor, modelo, ok, tokens, ms, actor, detalle, ts) VALUES (?,?,?,?,?,?,?,?,?)",params![proposito,provider,model,ok as i64,tokens as i64,ms,actor.map(|a|a.nombre.clone()).unwrap_or_default(),detalle,util::now_iso()]);}

pub async fn ai_agent(payload:&Value, actor:Option<&Actor>) -> AppResult<Value> {
    let raw=config::raw_settings(); let history_in=util::arr(payload,"history"); let entorno=util::s(payload,"entorno");
    let last=history_in.iter().rev().find(|m|util::s(m,"role")=="user").map(|m|util::s(m,"content")).unwrap_or_default();
    let task=if last.chars().count()<80{"fast"}else{"smart"}; let (provider,key,model,label)=resolve_task(&raw,task);
    if key.trim().is_empty(){return Err(AppError::bad(format!("Configura la clave de IA de {} en Ajustes → IA para usar el asistente.", config::provider_info(&provider).label)));}
    let history:Vec<(String,String)>=history_in.iter().map(|m|(util::s(m,"role"),util::s(m,"content"))).collect();
    let system="Eres el asistente del CRM Luxe Grip. Responde en español, claro y breve, con información útil del CRM. No inventes datos que no estén en el contexto.";
    let started=std::time::Instant::now(); let (reply,tokens)=call_model(&provider,&key,&model,&raw,system,&history).await?;
    audit("agente",&provider,&model,true,tokens,started.elapsed().as_millis() as i64,actor,"chat");
    Ok(json!({"reply":reply,"provider":provider,"providerLabel":label,"model":model,"tier":task,"tarea":task,"entorno":entorno,"steps":[],"adjuntos":[]}))
}
pub async fn ai_test(payload:&Value, actor:Option<&Actor>) -> AppResult<Value> {
    let raw=config::raw_settings(); let requested=util::s(payload,"provider"); let provider=if config::provider(&requested).is_some(){requested}else{resolve_task(&raw,"default").0}; let key={let p=util::s(payload,"apiKey");if p.trim().is_empty(){key_for(&raw,&provider)}else{p}}; let model=model_for(&provider,"fast",&raw);
    if key.trim().is_empty(){return Err(AppError::bad("Falta la clave de API del proveedor."));}
    let started=std::time::Instant::now(); match call_model(&provider,&key,&model,&raw,"Responde exactamente: OK",&[("user".into(),"ping".into())]).await { Ok((text,tokens))=>{audit("prueba",&provider,&model,true,tokens,started.elapsed().as_millis() as i64,actor,"prueba");Ok(json!({"ok":true,"provider":provider,"model":model,"reply":text,"tokens":tokens,"ms":started.elapsed().as_millis() as i64}))} Err(e)=>{audit("prueba",&provider,&model,false,0,started.elapsed().as_millis() as i64,actor,&e.message);Err(e)} }
}
pub fn ai_priority_panel(payload:&Value) -> AppResult<Value> {
    let limite=util::n(payload,"limite").clamp(1.0,50.0) as usize;     let raw=db::query_one("SELECT value FROM app_state WHERE key = 'pipelineData'",[]).ok().flatten().map(|r|util::s(&r,"value")).unwrap_or_default(); let data:Value=serde_json::from_str(&raw).unwrap_or(json!({}));
    let mut all=Vec::new(); if let Some(stages)=data.get("stages").and_then(|v|v.as_array()){for st in stages{for d in st.get("deals").and_then(|v|v.as_array()).cloned().unwrap_or_default(){let prob=if d.get("probabilidad").is_some(){util::n(&d,"probabilidad")}else{util::n(st,"conv")};let score=util::round2((util::n(&d,"valor")/1000.0).min(40.0)+prob*0.6);let etapa_n={let n=util::s(st,"nombre");if n.is_empty(){util::s(st,"id")}else{n}};all.push(json!({"id":util::s(&d,"id"),"cuenta":util::s(&d,"cuenta"),"contacto":util::s(&d,"contacto"),"etapa":etapa_n,"valor":util::n(&d,"valor"),"probabilidad":prob,"score":score.clamp(0.0,100.0),"owner":util::s(&d,"owner")}));}}}
    all.sort_by(|a,b|util::n(b,"score").partial_cmp(&util::n(a,"score")).unwrap_or(std::cmp::Ordering::Equal)); let total=all.len(); let promedio=if total>0{util::round2(all.iter().map(|d|util::n(d,"score")).sum::<f64>()/total as f64)}else{0.0}; let alta=all.iter().filter(|d|util::n(d,"score")>=70.0).count(); all.truncate(limite);
    let weights:Value=db::query_one("SELECT value FROM app_state WHERE key = 'aiScoring'",[]).ok().flatten().and_then(|r|serde_json::from_str(&util::s(&r,"value")).ok()).unwrap_or(json!({"valor":40,"etapa":25,"actividad":20,"riesgo":15}));
    Ok(json!({"ok":true,"weights":weights,"total":total,"top":all,"promedio":promedio,"altaPrioridad":alta}))
}
pub fn ai_save_scoring(payload:&Value) -> AppResult<Value> { let weights=payload.get("weights").cloned().unwrap_or_else(||payload.clone()); let val=json!({"weights":weights.clone()}).to_string(); db::execute("INSERT INTO app_state (key,value,updated_at) VALUES ('aiScoring',?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value, updated_at=excluded.updated_at",params![val,util::now_iso()])?; Ok(json!({"ok":true,"weights":weights})) }
pub async fn ai_account_analysis(payload:&Value, actor:Option<&Actor>) -> AppResult<Value> {
    let id={let a=util::s(payload,"id");if a.is_empty(){util::s(payload,"accountId")}else{a}}; let regen=matches!(payload.get("regenerar"),Some(Value::Bool(true)))||util::s(payload,"regenerar")=="true";
    if let Some(row)=db::query_one("SELECT * FROM account_ai_analysis WHERE account_id = ? AND is_demo = ?",params![id,config::env_flag()])? { if !regen { let parsed:Value=serde_json::from_str(&util::s(&row,"contenido")).unwrap_or(json!({"resumen":util::s(&row,"contenido")})); return Ok(json!({"ok":true,"analysis":parsed,"cached":true})); } }
    let detail=crate::api_accounts::account_detail(&json!({"id":id}))?; let study=&detail["study"]; let account=&detail["account"];
    let resumen=util::s(study,"resumen"); let rec=util::s(study,"recomendacion"); let analysis=json!({"resumen":resumen,"perfil":format!("{} · {}",util::s(account,"industria"),util::s(study,"segmento")),"comportamiento_compra":format!("{} pedidos, ticket promedio ${:.2}.",util::n(study,"pedidos") as i64,util::n(study,"ticketPromedio")),"comportamiento_pago":format!("Cobrado {}% del total. Estado: {}.",util::n(study,"pctCobrado"),util::s(study,"estadoCobro")),"oportunidades":if util::n(study,"pedidos")==0.0{vec!["Registrar primer pedido".to_string()]}else{vec!["Ofrecer recompra".to_string()]},"alertas":study["alertas"],"productos_sugeridos":study["productos"].as_array().map(|a|a.iter().take(3).map(|p|util::s(p,"nombre")).collect::<Vec<_>>()).unwrap_or_default(),"acciones":if rec.is_empty(){vec![]}else{vec![rec]},"modelo":"local","generadoConIA":false,"actualizadoAt":util::now_iso(),"motivo":""});
    let stored=analysis.to_string(); db::execute("INSERT INTO account_ai_analysis (account_id, contenido, modelo, generado_con_ia, actualizado_at, is_demo) VALUES (?, ?, 'local', 0, ?, ?) ON CONFLICT(account_id) DO UPDATE SET contenido=excluded.contenido, modelo=excluded.modelo, generado_con_ia=excluded.generado_con_ia, actualizado_at=excluded.actualizado_at, is_demo=excluded.is_demo",params![id,stored,util::now_iso(),config::env_flag()])?;
    let _=actor; Ok(json!({"ok":true,"analysis":analysis,"cached":false}))
}
pub async fn ai_client_summary(payload:&Value, _actor:Option<&Actor>) -> AppResult<Value> {
    let id={let a=util::s(payload,"accountId");if a.is_empty(){util::s(payload,"id")}else{a}}; let detail=crate::api_accounts::account_detail(&json!({"id":id}))?; let study=&detail["study"];
    Ok(json!({"ok":true,"accountId":id,"summary":util::s(study,"resumen"),"recomendacion":util::s(study,"recomendacion"),"alertas":study["alertas"],"generadoConIA":false}))
}
pub async fn ai_daily_brief(_payload:&Value, _actor:Option<&Actor>) -> AppResult<Value> {
    let portfolio=crate::api_accounts::customers_pipeline_data()?; let totals=&portfolio["totals"]; let brief=format!("Cartera con {} clientes: {} con compras, {} por contactar y {} en seguimiento. Ventas registradas por ${:.2}.",util::n(totals,"clientes") as i64,util::n(totals,"conCompras") as i64,util::n(totals,"porContactar") as i64,util::n(totals,"enSeguimiento") as i64,util::n(totals,"ventas"));
    Ok(json!({"ok":true,"brief":brief,"resumen":brief,"generadoConIA":false,"fecha":util::today_iso()}))
}
pub async fn ai_extract_document(payload:&Value, _actor:Option<&Actor>) -> AppResult<Value> {
    let id={let a=util::s(payload,"attachmentId");if a.is_empty(){util::s(payload,"id")}else{a}}; let row=db::query_one("SELECT * FROM attachments WHERE id = ?",params![id])?.ok_or_else(||AppError::bad("Adjunto no encontrado"))?;
    let text={let e=util::s(&row,"extracted");if !e.is_empty(){e}else{let p=db::files_dir().join(format!("{}.{}",util::s(&row,"id"),util::s(&row,"ext")));std::fs::read_to_string(p).unwrap_or_default()}};
    Ok(json!({"ok":true,"attachmentId":id,"text":text.chars().take(14000).collect::<String>(),"generadoConIA":false}))
}
pub fn ai_usage_data() -> Value {
    let prefix=&util::today_iso()[..7]; let mut stmt_rows=db::query_all("SELECT * FROM ai_audit WHERE substr(ts,1,7) = ? ORDER BY id DESC LIMIT 50",params![prefix]).unwrap_or_default(); let tokens:i64=db::scalar_i64("SELECT COALESCE(SUM(tokens),0) FROM ai_audit WHERE substr(ts,1,7) = ?",params![prefix]); let llamadas=db::scalar_i64("SELECT COUNT(*) FROM ai_audit WHERE substr(ts,1,7) = ?",params![prefix]); let limite=config::raw_str(&config::raw_settings(),"ai_monthly_token_limit").parse::<i64>().unwrap_or(0).max(0);
    let raw=config::raw_settings(); let provider={let r=config::ai_routes(&raw);util::s(&r,"default")}; let ready=!key_for(&raw,&provider).is_empty(); stmt_rows.truncate(50);
    json!({"usage":{"mes":prefix,"tokens":tokens,"llamadas":llamadas,"limite":limite,"restante":if limite>0{Some((limite-tokens).max(0))}else{None},"excedido":limite>0&&tokens>=limite},"ready":ready,"audit":stmt_rows})
}
pub fn ai_save_limit(payload:&Value) -> AppResult<Value> { let limite=util::n(payload,"limite").max(0.0).round() as i64; db::put_setting("ai_monthly_token_limit",&limite.to_string())?; Ok(json!({"ok":true,"usage":ai_usage_data()["usage"].clone()})) }
pub fn transcribe_buffer(_payload:&Value) -> AppResult<Value> { Err(AppError::bad("La transcripción de audio aún no está disponible en el servidor Rust.")) }

pub async fn dispatch(method:&str,payload:&Value,actor:Option<&Actor>)->Option<AppResult<Value>> {
    match method {
        "aiConfig"=>Some(Ok(ai_config())), "aiSaveConfig"=>Some(ai_save_config(payload)), "aiAgent"=>Some(ai_agent(payload,actor).await), "aiTest"=>Some(ai_test(payload,actor).await),
        "aiPriorityPanel"=>Some(ai_priority_panel(payload)), "aiSaveScoring"=>Some(ai_save_scoring(payload)), "aiClientSummary"=>Some(ai_client_summary(payload,actor).await), "aiAccountAnalysis"=>Some(ai_account_analysis(payload,actor).await), "aiDailyBrief"=>Some(ai_daily_brief(payload,actor).await), "aiExtractDocument"=>Some(ai_extract_document(payload,actor).await), "aiUsageData"=>Some(Ok(ai_usage_data())), "aiSaveLimit"=>Some(ai_save_limit(payload)), "transcribeBuffer"=>Some(transcribe_buffer(payload)), _=>None,
    }
}
