//! Bob's ACP v1 transport. One process per turn, with durable session/resume.
//! No client-side filesystem or terminal capabilities are advertised: Bob's
//! own tools, workspace policy and OS isolation remain responsible for access.
use serde_json::{json, Value};
use std::collections::HashMap;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot};

pub enum Control {
    Permission {
        id: String,
        approved: bool,
    },
    Input {
        id: String,
        text: String,
    },
    Mode {
        mode: String,
        reply: oneshot::Sender<Result<(), String>>,
    },
    Cancel,
}

pub struct Config {
    pub workspace: String,
    pub mode: String,
    pub resume: Option<String>,
    pub prompt: String,
    pub display: Option<String>,
}

pub fn supported(help: &str) -> bool {
    help.lines()
        .any(|line| line.split_whitespace().next() == Some("acp"))
}

pub fn activity(kind: &str, title: &str, content: Option<String>, payload: Value) -> Value {
    json!({"type":"acp_activity","eventType":kind,"title":title,"content":content,"payload":payload})
}

async fn write_json(writer: &mut (impl AsyncWrite + Unpin), value: &Value) -> Result<(), String> {
    let mut bytes = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    writer.write_all(&bytes).await.map_err(|e| e.to_string())?;
    writer.flush().await.map_err(|e| e.to_string())
}

fn request(id: &str, method: &str, params: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})
}

fn restrictive(mode: &str) -> bool {
    matches!(mode, "ask" | "quick_chat" | "plan" | "planning")
}

fn mode_blocks(mode: &str, kind: &str) -> bool {
    crate::services::permission_governance::mode_blocks_group(mode, kind)
}

struct PendingPermission {
    wire_id: Value,
    allow: Option<String>,
    reject: Option<String>,
    kind: String,
}
struct PendingInput {
    wire_id: Value,
    choices: Vec<String>,
    multiple: bool,
}

/// Starts a bounded local pipe carrying the existing BobWork event protocol.
/// Dropping that pipe stops the adapter; no detached transport survives a turn.
#[cfg(test)]
pub fn start<R, W>(
    reader: R,
    writer: W,
    config: Config,
) -> (tokio::io::DuplexStream, mpsc::Sender<Control>)
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
{
    launch(reader, writer, config, None, false)
}

/// Native task snapshots stay on a private in-process channel. They must not
/// enter redacted activity streams or be displayed as assistant output.
pub fn start_with_checkpoint<R, W>(
    reader: R,
    writer: W,
    config: Config,
    checkpoint: Option<crate::services::checkpoints::NativeHandle>,
) -> (tokio::io::DuplexStream, mpsc::Sender<Control>)
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
{
    launch(reader, writer, config, checkpoint, true)
}
fn launch<R, W>(
    reader: R,
    writer: W,
    config: Config,
    checkpoint: Option<crate::services::checkpoints::NativeHandle>,
    observe: bool,
) -> (tokio::io::DuplexStream, mpsc::Sender<Control>)
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
{
    launch_timed(
        reader,
        writer,
        config,
        checkpoint,
        observe,
        Timeouts::default(),
    )
}
#[derive(Clone, Copy)]
struct Timeouts {
    startup: std::time::Duration,
    export: std::time::Duration,
    close: std::time::Duration,
    cancel: std::time::Duration,
}
impl Default for Timeouts {
    fn default() -> Self {
        Self {
            startup: std::time::Duration::from_secs(45),
            export: std::time::Duration::from_secs(5),
            close: std::time::Duration::from_secs(30),
            cancel: std::time::Duration::from_secs(5),
        }
    }
}
fn launch_timed<R, W>(
    reader: R,
    writer: W,
    config: Config,
    checkpoint: Option<crate::services::checkpoints::NativeHandle>,
    observe: bool,
    timeouts: Timeouts,
) -> (tokio::io::DuplexStream, mpsc::Sender<Control>)
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let (stream, mut sink) = tokio::io::duplex(64 * 1024);
    let (control, receiver) = mpsc::channel(32);
    tokio::spawn(async move {
        if let Err(error) = drive(
            reader, writer, &mut sink, config, receiver, checkpoint, observe, timeouts,
        )
        .await
        {
            let _ = write_json(
                &mut sink,
                &json!({"type":"result","status":"error","error":format!("ACP : {error}")}),
            )
            .await;
        }
    });
    (stream, control)
}

async fn drive<R, W, S>(
    reader: R,
    mut writer: W,
    sink: &mut S,
    config: Config,
    mut controls: mpsc::Receiver<Control>,
    checkpoint: Option<crate::services::checkpoints::NativeHandle>,
    observe: bool,
    timeouts: Timeouts,
) -> Result<(), String>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
    S: AsyncWrite + Unpin,
{
    write_json(&mut writer,&request("bw:init","initialize",json!({
        "protocolVersion":1,"clientInfo":{"name":"bob-work","version":env!("CARGO_PKG_VERSION")},
        "clientCapabilities":{"fs":{"readTextFile":false,"writeTextFile":false},"terminal":false,"elicitation":{"form":{}}}
    }))).await?;
    let mut lines = BufReader::new(reader).lines();
    let mut stage = "initialize";
    let mut can_checkpoint = false;
    let mut can_close = false;
    let mut imported = false;
    let mut telemetry = crate::services::bob_session::TurnTelemetry::default();
    let mut terminal = Value::Null;
    let mut final_export: Option<Value> = None;
    let mut session = config.resume.clone();
    let mut mode = config.mode.clone();
    let mut permissions = HashMap::<String, PendingPermission>::new();
    let mut inputs = HashMap::<String, PendingInput>::new();
    let mut mode_replies = HashMap::<String, (String, oneshot::Sender<Result<(), String>>)>::new();
    let mut tools = HashMap::<String, String>::new();
    let mut commands = vec![];
    let mut serial = 0_u64;
    let mut controls_open = true;
    let mut cancelling = false;
    let mut startup_deadline = tokio::time::Instant::now() + timeouts.startup;
    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(startup_deadline), if stage != "prompt" || cancelling => {
                if stage=="checkpoint" {
                    stage="mode";
                    write_json(&mut writer,&request("bw:mode","session/set_mode",json!({"sessionId":session,"modeId":config.mode}))).await?;
                    startup_deadline=tokio::time::Instant::now()+timeouts.startup;
                    continue;
                }
                if stage=="report" && can_close {
                    stage="close";startup_deadline=tokio::time::Instant::now()+timeouts.close;
                    begin_close(&mut writer,sink,&session).await?;continue;
                }
                if stage=="prompt" && cancelling {
                    terminal=json!({"type":"result","status":"error","error":"Session interrompue.","stopReason":"cancelled","rootTaskId":session});
                    if can_close {stage="close";startup_deadline=tokio::time::Instant::now()+timeouts.close;begin_close(&mut writer,sink,&session).await?;continue;}
                    return finish_turn(&mut writer,sink,&session,&terminal,&mut telemetry,None,"unconfirmed").await;
                }
                if stage=="report" || stage=="close" {
                    return finish_turn(&mut writer,sink,&session,&terminal,&mut telemetry,final_export.as_ref(),if stage=="close"{"timed_out"}else{"unconfirmed"}).await;
                }
                if can_close && session.is_some(){
                    terminal=json!({"type":"result","status":"error","error":format!("ACP : délai dépassé pendant {stage}"),"rootTaskId":session});
                    stage="close";startup_deadline=tokio::time::Instant::now()+timeouts.close;begin_close(&mut writer,sink,&session).await?;continue;
                }
                return Err(format!("délai dépassé pendant {stage}"));
            }
            control = controls.recv(), if controls_open => {
                match control {
                    None => { controls_open = false; }
                    Some(Control::Cancel) => {
                        if cancelling || stage=="close" {continue;}
                        cancelling = true;
                        startup_deadline=tokio::time::Instant::now()+timeouts.cancel;
                        if let Some(id) = &session {
                            write_json(&mut writer,&json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":id}})).await?;
                        }
                        if stage!="prompt" {
                            terminal=json!({"type":"result","status":"error","error":"Session interrompue.","stopReason":"cancelled","rootTaskId":session});
                            if can_close && session.is_some(){stage="close";startup_deadline=tokio::time::Instant::now()+timeouts.close;begin_close(&mut writer,sink,&session).await?;continue;}
                            return finish_turn(&mut writer,sink,&session,&terminal,&mut telemetry,None,"cancelled").await;
                        }
                        // Resolve pending requests conservatively before closing.
                        for (_,pending) in permissions.drain() {
                            write_json(&mut writer,&json!({"jsonrpc":"2.0","id":pending.wire_id,"result":{"outcome":{"outcome":"cancelled"}}})).await?;
                        }
                        for (_,pending) in inputs.drain() {
                            write_json(&mut writer,&json!({"jsonrpc":"2.0","id":pending.wire_id,"result":{"action":"cancel"}})).await?;
                        }
                    }
                    Some(Control::Permission{id,approved}) => {
                        if let Some(pending) = permissions.remove(&id) {
                            let option = if approved && !cancelling && !mode_blocks(&mode,&pending.kind) { pending.allow } else { pending.reject };
                            let outcome = option.map(|id|json!({"outcome":"selected","optionId":id})).unwrap_or_else(||json!({"outcome":"cancelled"}));
                            write_json(&mut writer,&json!({"jsonrpc":"2.0","id":pending.wire_id,"result":{"outcome":outcome}})).await?;
                        }
                    }
                    Some(Control::Input{id,text}) => {
                        if let Some(pending) = inputs.remove(&id) {
                            let content = if pending.choices.contains(&text) {
                                if pending.multiple { json!({"answer":[text]}) } else { json!({"answer":text}) }
                            } else { json!({"other":text}) };
                            write_json(&mut writer,&json!({"jsonrpc":"2.0","id":pending.wire_id,"result":{"action":"accept","content":content}})).await?;
                        }
                    }
                    Some(Control::Mode{mode:next,reply}) => {
                        if cancelling || stage != "prompt" || session.is_none() {
                            let _ = reply.send(Err("La session ACP n’est pas prête.".into()));
                        } else if restrictive(&mode) && next != mode {
                            let _ = reply.send(Err("Arrêtez ce tour puis choisissez le nouveau mode pour la reprise.".into()));
                        } else {
                            serial+=1; let id=format!("bw:mode:{serial}");
                            write_json(&mut writer,&request(&id,"session/set_mode",json!({"sessionId":session,"modeId":next}))).await?;
                            mode_replies.insert(id,(next,reply));
                        }
                    }
                }
            }
            line = lines.next_line() => {
                let raw = match line {
                    Ok(Some(raw))=>raw,
                    _ if !terminal.is_null()=>return finish_turn(&mut writer,sink,&session,&terminal,&mut telemetry,final_export.as_ref(),"transport_closed").await,
                    Ok(None)=>return Err("connexion fermée sans réponse de fin de tour".into()),
                    Err(error)=>return Err(error.to_string()),
                };
                if raw.len() > 8*1024*1024 {
                    // Checkpoints are optional: a large prior history must not
                    // prevent a conversation that otherwise works from continuing.
                    #[derive(serde::Deserialize)]
                    struct Envelope { id: Option<String> }
                    if stage=="checkpoint" && serde_json::from_str::<Envelope>(&raw)
                        .is_ok_and(|e|e.id.as_deref()==Some("bw:checkpoint")) {
                        stage="mode";
                        startup_deadline=tokio::time::Instant::now()+timeouts.startup;
                        write_json(&mut writer,&request("bw:mode","session/set_mode",json!({"sessionId":session,"modeId":config.mode}))).await?;
                        continue;
                    }
                    if stage=="report" {
                        if can_close {stage="close";startup_deadline=tokio::time::Instant::now()+timeouts.close;begin_close(&mut writer,sink,&session).await?;continue;}
                        return finish_turn(&mut writer,sink,&session,&terminal,&mut telemetry,None,"unconfirmed").await;
                    }
                    return Err("message ACP trop volumineux".into());
                }
                let value: Value = serde_json::from_str(&raw).map_err(|_|"message ACP JSON invalide")?;
                if value.get("jsonrpc").and_then(Value::as_str)!=Some("2.0") {return Err("enveloppe ACP invalide".into());}
                if let Some(method) = value.get("method").and_then(Value::as_str) {
                    let params = value.get("params").cloned().unwrap_or_else(||json!({}));
                    let wire_id = value.get("id").cloned();
                    if params.get("sessionId").and_then(Value::as_str) != session.as_deref() {
                        if let Some(id)=wire_id { write_json(&mut writer,&json!({"jsonrpc":"2.0","id":id,"error":{"code":-32602,"message":"Unknown session"}})).await?; }
                        continue;
                    }
                    match method {
                        "session/update" => {
                            let update = &params["update"];
                            let kind=update["sessionUpdate"].as_str().unwrap_or("");
                            if matches!(kind,"current_mode_update"|"available_commands_update"|"config_option_update"|"session_info_update") {
                                if kind=="current_mode_update" {
                                    if let Some(next)=update["currentModeId"].as_str() {
                                        if stage=="prompt" {
                                            if restrictive(&mode) && next!=mode { return Err("changement de mode hors des restrictions de ce tour".into()); }
                                            mode=next.into();
                                        } else if next!=config.mode { continue; }
                                    }
                                }
                                if kind=="available_commands_update" { commands=update["availableCommands"].as_array().cloned().unwrap_or_default(); }
                                write_json(sink,&activity(kind,"ACP session",None,update.clone())).await?;
                            } else if kind=="usage_update" && observe {
                                let event=telemetry.usage(update,stage!="prompt"&&stage!="report"&&stage!="close");
                                write_json(sink,&event).await?;
                            } else if stage=="prompt" {
                                if let Some(capture)=&checkpoint {crate::services::checkpoints::record_native_edits(capture,update);}
                                if kind=="compaction_update" {
                                    if update["compactionId"].as_str().is_none_or(str::is_empty)||!matches!(update["status"].as_str(),Some("in_progress"|"completed"|"failed"|"cancelled")){continue;}
                                    let key=format!("{}:{}",update["compactionId"].as_str().unwrap_or(""),update["status"].as_str().unwrap_or(""));
                                    if !telemetry.compaction_once(&key){continue;}
                                }
                                for mut event in normalize_update(update,&mut tools) { if kind=="compaction_update"{event["payload"]["nativeSessionId"]=json!(session);} write_json(sink,&event).await?; }
                            }
                        }
                        "session/request_permission" if wire_id.is_some() => {
                            let tool=&params["toolCall"];
                            let group=tool["kind"].as_str().unwrap_or("other");
                            let denied= stage!="prompt" || mode_blocks(&mode,group);
                            let options=params["options"].as_array().cloned().unwrap_or_default();
                            let option=|kind:&str| options.iter().find(|o|o["kind"].as_str()==Some(kind)).and_then(|o|o["optionId"].as_str()).map(str::to_string);
                            let pending=PendingPermission{wire_id:wire_id.unwrap(),allow:option("allow_once"),reject:option("reject_once").or_else(||option("reject_always")),kind:group.into()};
                            if cancelling || denied || pending.allow.is_none() {
                                let outcome=pending.reject.map(|id|json!({"outcome":"selected","optionId":id})).unwrap_or_else(||json!({"outcome":"cancelled"}));
                                write_json(&mut writer,&json!({"jsonrpc":"2.0","id":pending.wire_id,"result":{"outcome":outcome}})).await?;
                                write_json(sink,&activity("protection_error","Command blocked",Some("Action interdite par le mode courant ou session interrompue.".into()),tool.clone())).await?;
                            } else {
                                let id=format!("appr_acp_{}",uuid::Uuid::new_v4());
                                permissions.insert(id.clone(),pending);
                                write_json(sink,&json!({"type":"acp_permission","approvalId":id,"params":params})).await?;
                            }
                        }
                        "elicitation/create" if wire_id.is_some() => {
                            // Only Bob's documented follow-up form maps to our existing question card.
                            if params.pointer("/_meta/bob~1form").and_then(Value::as_str)!=Some("followup") || cancelling {
                                write_json(&mut writer,&json!({"jsonrpc":"2.0","id":wire_id,"result":{"action":"cancel"}})).await?;
                                write_json(sink,&activity("transport_notice","ACP session",Some("Formulaire ACP non pris en charge ; demande annulée.".into()),json!({}))).await?;
                                continue;
                            }
                            let answer=&params["requestedSchema"]["properties"]["answer"];
                            let multiple=answer["type"].as_str()==Some("array");
                            let choices=answer.get("oneOf").or_else(||answer.pointer("/items/anyOf")).and_then(Value::as_array).into_iter().flatten().filter_map(|o|o["const"].as_str().map(str::to_string)).collect::<Vec<_>>();
                            let id=format!("acp_input_{}",uuid::Uuid::new_v4());
                            inputs.insert(id.clone(),PendingInput{wire_id:wire_id.unwrap(),choices:choices.clone(),multiple});
                            write_json(sink,&activity("user_input_required","User choice required",params["message"].as_str().map(str::to_string),json!({"id":id,"acp":true,"question":params["message"],"options":choices}))).await?;
                        }
                        _ => if let Some(id)=wire_id { write_json(&mut writer,&json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Client capability not supported"}})).await?; }
                    }
                    continue;
                }
                let id=value["id"].as_str().unwrap_or("");
                if let Some((next,reply))=mode_replies.remove(id) {
                    let result=if let Some(error)=value.get("error") {Err(error.to_string())} else {mode=next;Ok(())};
                    let _=reply.send(result);continue;
                }
                if (id=="bw:checkpoint"&&stage!="checkpoint") || (id=="bw:report"&&stage!="report") || (id=="bw:prompt"&&matches!(stage,"report"|"close")){continue;}
                if id=="bw:report"&&stage=="report" {
                    final_export=value.get("result").cloned();
                    if can_close {stage="close";startup_deadline=tokio::time::Instant::now()+timeouts.close;
                        begin_close(&mut writer,sink,&session).await?;continue;}
                    return finish_turn(&mut writer,sink,&session,&terminal,&mut telemetry,final_export.as_ref(),"unsupported").await;
                }
                if id=="bw:close"&&stage=="close" {
                    return finish_turn(&mut writer,sink,&session,&terminal,&mut telemetry,final_export.as_ref(),if value.get("error").is_none(){"acknowledged"}else{"failed"}).await;
                }
                if id=="bw:checkpoint" && stage=="checkpoint" {
                    if let Some(snapshot)=value.get("result"){telemetry.baseline(snapshot);}
                    if let (Some(sender),Some(snapshot))=(&checkpoint,value.get("result")) {
                        sender.lock().unwrap().snapshot=Some(snapshot.clone());
                    }
                    stage="mode";
                    startup_deadline=tokio::time::Instant::now()+timeouts.startup;
                    write_json(&mut writer,&request("bw:mode","session/set_mode",json!({"sessionId":session,"modeId":config.mode}))).await?;
                    continue;
                }
                if let Some(error)=value.get("error") {
                    if can_close && session.is_some(){
                        terminal=json!({"type":"result","status":"error","error":format!("ACP {stage} : {error}"),"rootTaskId":session});
                        stage="close";startup_deadline=tokio::time::Instant::now()+timeouts.close;begin_close(&mut writer,sink,&session).await?;continue;
                    }
                    return Err(format!("{stage} : {error}"));
                }
                let result=value.get("result").ok_or("réponse ACP sans résultat")?;
                match id {
                    "bw:init" if stage=="initialize" => {
                        if result["protocolVersion"].as_u64()!=Some(1) {return Err("version ACP incompatible".into());}
                        can_close=observe&&result.pointer("/agentCapabilities/sessionCapabilities/close").is_some();
                        can_checkpoint=(checkpoint.is_some()||observe) && result.pointer("/agentCapabilities/_meta/bob~1extensions/version").and_then(Value::as_u64).is_some_and(|version|version>=3);
                        write_json(sink,&activity("transport_ready","ACP session",Some("Transport ACP interactif connecté.".into()),result.clone())).await?;
                        let restore=checkpoint.as_ref().and_then(|c|c.lock().unwrap().restore.clone());
                        if let Some(snapshot)=restore {
                            if !can_checkpoint{return Err("Cette version de Bob ne permet pas de reprendre le point choisi.".into());}
                            stage="import";
                            startup_deadline=tokio::time::Instant::now()+timeouts.startup;
                            write_json(&mut writer,&request("bw:import","_bob/task/import",json!({"cwd":config.workspace,"snapshot":snapshot}))).await?;
                            continue;
                        }
                        let method=if config.resume.is_some() {
                            if result.pointer("/agentCapabilities/sessionCapabilities/resume").is_some() {"session/resume"}
                            else if result.pointer("/agentCapabilities/loadSession").and_then(Value::as_bool)==Some(true) {"session/load"}
                            else {return Err("ce serveur ACP ne permet pas la reprise".into());}
                        } else {"session/new"};
                        let mut params=json!({"cwd":config.workspace,"mcpServers":[],"_meta":{"bob/mode":mode}});
                        if let Some(id)=&config.resume {params["sessionId"]=json!(id);}
                        stage="open";
                        write_json(&mut writer,&request("bw:open",method,params)).await?;
                    }
                    "bw:import" if stage=="import" => {
                        let id=result["sessionIds"].as_array().and_then(|ids|ids.first()).and_then(Value::as_str).ok_or("Le contexte natif restauré est invalide.")?;
                        imported=true;session=Some(id.into());stage="open";
                        write_json(&mut writer,&request("bw:open","session/resume",json!({"sessionId":id,"cwd":config.workspace,"mcpServers":[]}))).await?;
                    }
                    "bw:open" if stage=="open" => {
                        session=result["sessionId"].as_str().map(str::to_string).or(session);
                        let id=session.as_deref().filter(|s|!s.is_empty()).ok_or("sessionId absent")?;
                        write_json(sink,&json!({"type":"acp_session","rootTaskId":id,"resumed":config.resume.is_some()||imported})).await?;
                        if can_checkpoint {
                            stage="checkpoint";
                            write_json(&mut writer,&request("bw:checkpoint","_bob/task/export",json!({"sessionId":id}))).await?;
                        } else {
                            stage="mode";
                            write_json(&mut writer,&request("bw:mode","session/set_mode",json!({"sessionId":id,"modeId":config.mode}))).await?;
                        }
                    }
                    "bw:mode" if stage=="mode" => {
                        stage="prompt";
                        let prompt=match prompt_for_catalog(&config.prompt,config.display.as_deref(),&commands){
                            Ok(prompt)=>prompt,
                            Err(error) if can_close=>{terminal=json!({"type":"result","status":"error","error":error,"rootTaskId":session});stage="close";startup_deadline=tokio::time::Instant::now()+timeouts.close;begin_close(&mut writer,sink,&session).await?;continue;}
                            Err(error)=>return Err(error),
                        };
                        write_json(&mut writer,&request("bw:prompt","session/prompt",json!({"sessionId":session,"prompt":[{"type":"text","text":prompt}],"_meta":{"bob/display":config.display}}))).await?;
                    }
                    "bw:prompt" if stage=="prompt" => {
                        let reason=result["stopReason"].as_str().ok_or("stopReason absent")?;
                        let success=reason=="end_turn";
                        terminal=json!({"type":"result","status":if success {"success"} else {"error"},"error":if success {Value::Null} else {json!(format!("Fin du tour ACP : {reason}"))},"stopReason":reason,"rootTaskId":session});
                        if observe&&can_checkpoint {
                            stage="report";
                            write_json(&mut writer,&request("bw:report","_bob/task/export",json!({"sessionId":session}))).await?;
                        }else if can_close {
                            stage="close";
                            write_json(sink,&activity("session_closing","Closing Bob session",None,json!({"owner":"bob"}))).await?;
                            write_json(&mut writer,&request("bw:close","session/close",json!({"sessionId":session}))).await?;
                        }else {return finish_turn(&mut writer,sink,&session,&terminal,&mut telemetry,None,"unsupported").await;}

                    }
                    _ => return Err("identifiant de réponse ACP inattendu".into()),
                }
                startup_deadline=tokio::time::Instant::now()+if stage=="report"||stage=="checkpoint"{timeouts.export}else if stage=="close"{timeouts.close}else{timeouts.startup};
            }
        }
    }
}

async fn begin_close<W: AsyncWrite + Unpin, S: AsyncWrite + Unpin>(
    writer: &mut W,
    sink: &mut S,
    session: &Option<String>,
) -> Result<(), String> {
    write_json(
        sink,
        &activity(
            "session_closing",
            "Closing Bob session",
            None,
            json!({"owner":"bob"}),
        ),
    )
    .await?;
    // A broken closing transport must not overwrite an already completed turn.
    let _ = write_json(
        writer,
        &request("bw:close", "session/close", json!({"sessionId":session})),
    )
    .await;
    Ok(())
}

async fn finish_turn<W: AsyncWrite + Unpin, S: AsyncWrite + Unpin>(
    writer: &mut W,
    sink: &mut S,
    session: &Option<String>,
    terminal: &Value,
    telemetry: &mut crate::services::bob_session::TurnTelemetry,
    export: Option<&Value>,
    close_state: &str,
) -> Result<(), String> {
    let (metrics, compactions) = telemetry.finish(export, session.as_deref().unwrap_or(""));
    for compaction in compactions {
        write_json(
            sink,
            &activity(
                "compaction_completed",
                "Native compaction completed",
                None,
                compaction,
            ),
        )
        .await?;
    }
    if metrics["reportedCost"].is_number() {
        write_json(sink,&json!({"type":"cost","costs":{"cost":metrics["reportedCost"]},"_bobWork":{"source":"acp","scope":"turn"},"nativeTotals":{"currency":metrics["currency"]}})).await?;
    }
    write_json(
        sink,
        &activity("session_metrics", "Bob session measurements", None, metrics),
    )
    .await?;
    write_json(
        sink,
        &activity(
            "session_closed",
            "Bob session closed",
            None,
            json!({"nativeSessionId":session,"owner":"bob","status":close_state}),
        ),
    )
    .await?;
    write_json(sink, terminal).await?;
    let _ = writer.shutdown().await;
    Ok(())
}

fn normalize_update(update: &Value, tools: &mut HashMap<String, String>) -> Vec<Value> {
    let mut events = vec![];
    match update["sessionUpdate"].as_str().unwrap_or("") {
        "agent_message_chunk"|"agent_thought_chunk" => {
            if let Some(text)=update.pointer("/content/text").and_then(Value::as_str) {
                let thought=update["sessionUpdate"]=="agent_thought_chunk";
                events.push(json!({"event":"content-block-delta","delta":if thought {json!({"type":"reasoning-delta","reasoning":text})} else {json!({"type":"text-delta","text":text})}}));
            }
        }
        "tool_call" => {
            let id=update["toolCallId"].as_str().unwrap_or("").to_string();
            let name=update["name"].as_str().unwrap_or_else(||update["title"].as_str().unwrap_or("ACP tool")).to_string();
            tools.insert(id.clone(),name.clone());
            // Follow-up cards come from elicitation/create, not the tool announcement.
            if name!="ask_followup_question" {
                events.push(json!({"type":"tool_use","tool_id":id,"tool_name":name,"parameters":update["rawInput"],"acp":update}));
            }
        }
        "tool_call_update" => {
            let id=update["toolCallId"].as_str().unwrap_or("");
            let name=tools.get(id).cloned().unwrap_or_default();
            if matches!(update["status"].as_str(),Some("completed"|"failed")) {
                let failed=update["status"]=="failed";
                let output=update.pointer("/rawOutput/result").or_else(||update.get("rawOutput")).unwrap_or(&update["content"]);
                events.push(json!({"type":"tool_result","tool_id":id,"tool_name":name,"status":if failed {"error"} else {"success"},"error":output,"output":output,"acp":update}));
            }
        }
        "plan" => {
            let todos=update["entries"].as_array().into_iter().flatten().map(|entry|format!("[{}] {}",entry["status"].as_str().unwrap_or("pending"),entry["content"].as_str().unwrap_or(""))).collect::<Vec<_>>().join("\n");
            events.push(activity("plan_updated","Plan updated",Some(todos),json!({"tool_name":"update_todo_list","todos":update["entries"]})));
        }
        "compaction_update" => {
            let status=update["status"].as_str().unwrap_or("unknown");
            let kind=match status{"in_progress"=>"compaction_started","completed"=>"compaction_completed",_=>"compaction_failed"};
            events.push(activity(kind,"Native compaction",None,json!({"compactionId":update["compactionId"],"status":status,"source":"acp_notification","owner":"bob"})));
        }
        "usage_update" => events.push(json!({"type":"cost","costs":{"cost":update.pointer("/cost/amount"),"contextTokens":update["used"],"contextWindow":update["size"]}})),
        "notice" => events.push(activity("transport_notice","ACP session",update["message"].as_str().map(str::to_string),update.clone())),
        _ => {}
    }
    for item in update["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["type"] == "diff")
    {
        events.push(activity(
            "file_diff",
            "File changes",
            Some(format!(
                "{}\n---\n{}\n+++\n{}",
                item["path"].as_str().unwrap_or(""),
                item["oldText"].as_str().unwrap_or(""),
                item["newText"].as_str().unwrap_or("")
            )),
            item.clone(),
        ));
    }
    events
}

fn prompt_for_catalog(
    contextual_prompt: &str,
    display: Option<&str>,
    commands: &[Value],
) -> Result<String, String> {
    let Some(raw) = display.map(str::trim).filter(|s| s.starts_with('/')) else {
        return Ok(contextual_prompt.into());
    };
    let (command, argument) = raw.split_once(char::is_whitespace).unwrap_or((raw, ""));
    let command = command.trim_start_matches('/');
    let command = if command == "condense" {
        "compact"
    } else {
        command
    };
    if !commands.iter().any(|c| c["name"].as_str() == Some(command)) {
        if command.contains('/') || command.contains('.') {
            return Ok(contextual_prompt.into());
        }
        return Err(format!("La commande /{command} n’est pas annoncée par cette session ACP. Utilisez une demande en langage naturel ou une commande proposée dans le composeur."));
    }
    Ok(format!(
        "/{command}{}{}",
        if argument.is_empty() { "" } else { " " },
        argument
    ))
}

pub fn register_permission<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    session_id: &str,
    conversation_id: &str,
    task_id: Option<&str>,
    control: &mpsc::Sender<Control>,
    event: &Value,
) -> crate::error::AppResult<()> {
    use crate::error::AppError;
    use tauri::{Emitter, Manager};
    let id = event["approvalId"]
        .as_str()
        .ok_or_else(|| AppError::ValidationFailed("Identifiant ACP absent.".into()))?;
    let task_id = task_id.ok_or_else(|| AppError::ValidationFailed("Tâche ACP absente.".into()))?;
    let tool = &event["params"]["toolCall"];
    let description = tool["title"]
        .as_str()
        .unwrap_or("Autoriser cette action de Bob ?");
    let files = tool["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["path"].as_str())
        .collect::<Vec<_>>();
    let approval = crate::models::approval::Approval {
        id: id.into(),
        task_id: task_id.into(),
        action_type: format!("acp.{}", tool["kind"].as_str().unwrap_or("other")),
        human_description: description.into(),
        command_or_change: Some(serde_json::to_string_pretty(
            &json!({"input":tool["rawInput"],"changes":tool["content"]}),
        )?),
        data_accessed: json!([]),
        files_affected: json!(files),
        network_destination: None,
        risk_level: "medium".into(),
        decision: "pending".into(),
        permission_duration: None,
        decided_by: None,
        decided_at: None,
        undo_possible: false,
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    let db = app.state::<crate::db::Database>();
    let service = app.state::<crate::services::bob::BobService>();
    let mut pending = service.acp_approvals.lock().unwrap();
    pending.insert(id.into(), session_id.into());
    let result=db.connection().execute(
        "INSERT INTO approvals (id,task_id,action_type,human_description,command_or_change,data_accessed,files_affected,risk_level,decision,undo_possible,created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,'pending',0,?9)",
        rusqlite::params![approval.id,approval.task_id,approval.action_type,approval.human_description,approval.command_or_change,"[]",approval.files_affected.to_string(),approval.risk_level,approval.created_at],
    );
    if let Err(error) = result {
        pending.remove(id);
        let _ = control.try_send(Control::Permission {
            id: id.into(),
            approved: false,
        });
        return Err(error.into());
    }
    drop(pending);
    let _ = app.emit("approval-required", &approval);
    crate::services::notify::notify_approval_required(
        app,
        description,
        Some(task_id),
        Some(conversation_id),
    );
    Ok(())
}

/// Direct ACP decisions must never enter the headless cancel/relaunch path.
pub fn resolve_permission(
    app: &tauri::AppHandle,
    db: &crate::db::Database,
    service: &crate::services::bob::BobService,
    id: &str,
    input: &crate::models::approval::ResolveApprovalInput,
) -> crate::error::AppResult<()> {
    use crate::error::AppError;
    use tauri::Emitter;
    if !matches!(input.decision.as_str(), "approved" | "denied")
        || input
            .permission_duration
            .as_deref()
            .is_some_and(|d| d != "once")
        || input.modified_command.is_some()
    {
        return Err(AppError::ValidationFailed(
            "ACP attend une décision pour cette action uniquement.".into(),
        ));
    }
    let mut pending = service.acp_approvals.lock().unwrap();
    let sid = pending
        .get(id)
        .ok_or_else(|| AppError::NotFound("Cette demande ACP a expiré.".into()))?;
    let sessions = service.sessions.lock().unwrap();
    let control = sessions
        .get(sid)
        .filter(|session| session.cancel_tx.is_some())
        .and_then(|s| s.acp_tx.as_ref())
        .ok_or_else(|| AppError::NotFound("La session ACP est fermée.".into()))?;
    let changed=db.connection().execute("UPDATE approvals SET decision=?1,permission_duration='once',decided_at=?2 WHERE id=?3 AND decision='pending'",rusqlite::params![input.decision,chrono::Utc::now().to_rfc3339(),id])?;
    if changed != 1 {
        return Err(AppError::ValidationFailed(
            "La demande a déjà été traitée.".into(),
        ));
    }
    if let Err(error) = control.try_send(Control::Permission {
        id: id.into(),
        approved: input.decision == "approved",
    }) {
        let _ = db.connection().execute(
            "UPDATE approvals SET decision='pending',decided_at=NULL WHERE id=?1",
            [id],
        );
        return Err(AppError::BobExecutionFailed(error.to_string()));
    }
    pending.remove(id);
    let _ = crate::services::audit::AuditService::new().approval_event(
        db,
        id,
        &input.decision,
        "medium",
    );
    let _ = app.emit(
        "approval-resolved",
        json!({"id":id,"decision":input.decision}),
    );
    Ok(())
}

pub fn finish_permissions<R: tauri::Runtime>(app: &tauri::AppHandle<R>, sid: &str) {
    use tauri::{Emitter, Manager};
    let service = app.state::<crate::services::bob::BobService>();
    let mut pending = service.acp_approvals.lock().unwrap();
    let ids = pending
        .iter()
        .filter(|(_, session)| session.as_str() == sid)
        .map(|(id, _)| id.clone())
        .collect::<Vec<_>>();
    let db = app.state::<crate::db::Database>();
    for id in ids {
        pending.remove(&id);
        let _=db.connection().execute("UPDATE approvals SET decision='denied',decided_by='acp_transport_closed',decided_at=?1 WHERE id=?2 AND decision='pending'",rusqlite::params![chrono::Utc::now().to_rfc3339(),id]);
        let _ = app.emit(
            "approval-resolved",
            json!({"id":id,"decision":"denied","reason":"transport_closed"}),
        );
    }
}

pub fn expire_orphaned_permissions(
    db: &crate::db::Database,
    service: &crate::services::bob::BobService,
) -> crate::error::AppResult<()> {
    let pending = service.acp_approvals.lock().unwrap();
    let connection = db.connection();
    let ids = connection
        .prepare("SELECT id FROM approvals WHERE decision='pending' AND action_type LIKE 'acp.%'")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    for id in ids.into_iter().filter(|id| !pending.contains_key(id)) {
        connection.execute("UPDATE approvals SET decision='denied',decided_by='acp_transport_closed',decided_at=?1 WHERE id=?2 AND decision='pending'",rusqlite::params![chrono::Utc::now().to_rfc3339(),id])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{DuplexStream, ReadHalf, WriteHalf};

    #[tokio::test]
    #[ignore = "Official Bob 2.2 ACP in the macOS envelope; set BOB_WORK_ACP_OFFICIAL_BUNDLE and BOB_WORK_NATIVE_PROBE_NODE. No credentials or inference."]
    async fn live_official_acp_negotiates_inside_macos_and_reports_the_authentication_boundary() {
        use std::process::Stdio;
        let node = std::env::var("BOB_WORK_NATIVE_PROBE_NODE").unwrap();
        let bundle = std::env::var("BOB_WORK_ACP_OFFICIAL_BUNDLE").unwrap();
        let workspace = tempfile::tempdir().unwrap();
        let copied = workspace.path().join("official-bob.mjs");
        std::fs::copy(bundle, &copied).unwrap();
        let sandbox = crate::security::terminal_sandbox::TerminalSandbox::new(
            workspace.path(),
            std::path::Path::new(&node),
        )
        .unwrap();
        let mut child = sandbox
            .command(&node)
            .arg(copied)
            .args([
                "acp",
                "--accept-license",
                "--trust",
                "--disable-mcp",
                "--disable-subagents",
            ])
            .env("BOB_SANDBOX", "false")
            .env_remove("BOB_API_KEY")
            .env_remove("BOBSHELL_API_KEY")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let (stream, _control) = start(
            child.stdout.take().unwrap(),
            child.stdin.take().unwrap(),
            Config {
                workspace: workspace.path().to_string_lossy().into_owned(),
                mode: "ask".into(),
                resume: None,
                prompt: "Protocol probe; do not call a model.".into(),
                display: None,
            },
        );
        let result = tokio::time::timeout(std::time::Duration::from_secs(45), async {
            let mut reader = BufReader::new(stream).lines();
            let mut negotiated = false;
            while let Some(line) = reader.next_line().await.unwrap() {
                let value: Value = serde_json::from_str(&line).unwrap();
                if value["eventType"] == "transport_ready" {
                    assert_eq!(value["payload"]["agentInfo"]["version"], "2.2.0");
                    negotiated = true;
                }
                if value["type"] == "result" {
                    assert!(negotiated);
                    return value;
                }
            }
            panic!("no final ACP result")
        })
        .await
        .unwrap();
        assert_eq!(result["status"], "error");
        assert!(
            result["error"]
                .as_str()
                .unwrap()
                .contains("Authentication required"),
            "{result}"
        );
        if tokio::time::timeout(std::time::Duration::from_secs(3), child.wait())
            .await
            .is_err()
        {
            let _ = child.kill().await;
        }
    }

    #[tokio::test]
    async fn cancelling_acp_keeps_its_session_registered_until_history_and_leases_are_released() {
        let storage = tempfile::tempdir().unwrap();
        let service = crate::services::bob::BobService::new(storage.path());
        let (cancel, receiver) = oneshot::channel();
        service.sessions.lock().unwrap().insert(
            "session".into(),
            crate::services::bob::BobSession {
                id: "session".into(),
                conversation_id: "chat".into(),
                mode: "agent".into(),
                cancel_tx: Some(cancel),
                stdin_tx: None,
                acp_tx: None,
                uses_acp: true,
                task_id: None,
                run_id: None,
            },
        );
        service.cancel_session("session").unwrap();
        assert!(receiver.await.is_ok());
        assert!(service.is_session_active("session"));
        service.sessions.lock().unwrap().remove("session");
        assert!(!service.is_session_active("session"));
    }

    fn observed(resume: bool) -> (BufReader<DuplexStream>, mpsc::Sender<Control>, Peer) {
        let (client, server) = tokio::io::duplex(1024 * 1024);
        let (reader, writer) = tokio::io::split(client);
        let (stream, control) = launch_timed(
            reader,
            writer,
            Config {
                workspace: "/test".into(),
                mode: "agent".into(),
                resume: resume.then(|| "native-session".into()),
                prompt: "hello".into(),
                display: None,
            },
            None,
            true,
            Timeouts {
                startup: std::time::Duration::from_millis(500),
                export: std::time::Duration::from_millis(40),
                close: std::time::Duration::from_millis(40),
                cancel: std::time::Duration::from_millis(40),
            },
        );
        let (reader, writer) = tokio::io::split(server);
        (
            BufReader::new(stream),
            control,
            Peer {
                reader: BufReader::new(reader),
                writer,
            },
        )
    }
    async fn observed_open(peer: &mut Peer) {
        let init = peer.next().await;
        peer.send(json!({"jsonrpc":"2.0","id":init["id"],"result":{"protocolVersion":1,"agentCapabilities":{"sessionCapabilities":{"resume":{},"close":{}},"_meta":{"bob/extensions":{"version":3}}}}})).await;
        let open = peer.next().await;
        peer.send(json!({"jsonrpc":"2.0","id":open["id"],"result":{"sessionId":"native-session"}}))
            .await;
        assert_eq!(peer.next().await["method"], "_bob/task/export");
    }
    async fn output(mut events: BufReader<DuplexStream>) -> Vec<Value> {
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            let mut out = vec![];
            let mut line = String::new();
            while events.read_line(&mut line).await.unwrap() > 0 {
                out.push(serde_json::from_str(&line).unwrap());
                line.clear();
            }
            out
        })
        .await
        .unwrap()
    }
    #[tokio::test]
    async fn p5_optional_export_timeout_still_closes_native_session_once() {
        let (events, _control, mut peer) = observed(true);
        observed_open(&mut peer).await;
        // No checkpoint response: mode must continue after the optional timeout.
        assert_eq!(peer.next().await["method"], "session/set_mode");
        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
        peer.send(json!({"jsonrpc":"2.0","id":"bw:checkpoint","result":{"version":1,"tasks":[]}}))
            .await;
        peer.send(json!({"jsonrpc":"2.0","id":"bw:mode","result":{}}))
            .await;
        assert_eq!(peer.next().await["method"], "session/prompt");
        peer.send(json!({"jsonrpc":"2.0","id":"bw:prompt","result":{"stopReason":"end_turn"}}))
            .await;
        assert_eq!(peer.next().await["method"], "_bob/task/export");
        // Final report timeout still requests close; native close timeout is bounded.
        assert_eq!(peer.next().await["method"], "session/close");
        let out = output(events).await;
        assert_eq!(out.iter().filter(|v| v["type"] == "result").count(), 1);
        assert_eq!(
            out.iter()
                .filter(|v| v["eventType"] == "session_closing")
                .count(),
            1
        );
        assert_eq!(out.last().unwrap()["status"], "success");
        assert_eq!(
            out.iter()
                .find(|v| v["eventType"] == "session_closed")
                .unwrap()["payload"]["status"],
            "timed_out"
        );
    }
    #[tokio::test]
    async fn p5_cancel_before_prompt_never_sends_model_request() {
        let (events, control, mut peer) = observed(true);
        observed_open(&mut peer).await;
        control.send(Control::Cancel).await.unwrap();
        let cancel = peer.next().await;
        assert_eq!(cancel["method"], "session/cancel");
        assert_eq!(peer.next().await["method"], "session/close");
        peer.send(json!({"jsonrpc":"2.0","id":"bw:close","result":{}}))
            .await;
        let out = output(events).await;
        assert_eq!(out.last().unwrap()["stopReason"], "cancelled");
    }
    #[tokio::test]
    async fn p5_duplicate_prompt_and_report_responses_do_not_close_twice() {
        let (events, _control, mut peer) = observed(true);
        observed_open(&mut peer).await;
        peer.send(json!({"jsonrpc":"2.0","id":"bw:checkpoint","result":{"version":1,"tasks":[{"task":{"costs":{"cost":10,"input":100}},"messages":[]}]}})).await;
        assert_eq!(peer.next().await["method"], "session/set_mode");
        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
        peer.send(json!({"jsonrpc":"2.0","id":"bw:mode","result":{}}))
            .await;
        assert_eq!(peer.next().await["method"], "session/prompt");
        for _ in 0..2 {
            peer.send(json!({"jsonrpc":"2.0","id":"bw:prompt","result":{"stopReason":"end_turn"}}))
                .await;
        }
        assert_eq!(peer.next().await["method"], "_bob/task/export");
        for _ in 0..2 {
            peer.send(json!({"jsonrpc":"2.0","id":"bw:report","result":{"version":1,"tasks":[{"task":{"costs":{"cost":10.3,"input":150}},"messages":[]}]}})).await;
        }
        assert_eq!(peer.next().await["method"], "session/close");
        peer.send(json!({"jsonrpc":"2.0","id":"bw:close","result":{}}))
            .await;
        let out = output(events).await;
        assert_eq!(
            out.iter()
                .filter(|v| v["eventType"] == "session_closing")
                .count(),
            1
        );
        assert_eq!(
            out.iter()
                .filter(|v| v["eventType"] == "session_metrics")
                .count(),
            1
        );
        let report = &out
            .iter()
            .find(|v| v["eventType"] == "session_metrics")
            .unwrap()["payload"];
        assert!((report["reportedCost"].as_f64().unwrap() - 0.3).abs() < 1e-8);
    }
    #[tokio::test]
    async fn p5_eof_after_prompt_preserves_success_and_marks_close_unconfirmed() {
        let (events, _control, mut peer) = observed(false);
        observed_open(&mut peer).await;
        peer.send(json!({"jsonrpc":"2.0","id":"bw:checkpoint","result":{}}))
            .await;
        peer.next().await;
        peer.send(json!({"jsonrpc":"2.0","id":"bw:mode","result":{}}))
            .await;
        peer.next().await;
        peer.send(json!({"jsonrpc":"2.0","id":"bw:prompt","result":{"stopReason":"end_turn"}}))
            .await;
        peer.next().await;
        drop(peer);
        let out = output(events).await;
        assert_eq!(out.last().unwrap()["status"], "success");
        assert_eq!(
            out.iter()
                .find(|v| v["eventType"] == "session_closed")
                .unwrap()["payload"]["status"],
            "transport_closed"
        );
    }

    struct Peer {
        reader: BufReader<ReadHalf<DuplexStream>>,
        writer: WriteHalf<DuplexStream>,
    }
    impl Peer {
        async fn next(&mut self) -> Value {
            let mut line = String::new();
            tokio::time::timeout(
                std::time::Duration::from_secs(3),
                self.reader.read_line(&mut line),
            )
            .await
            .unwrap()
            .unwrap();
            serde_json::from_str(&line).unwrap()
        }
        async fn send(&mut self, value: Value) {
            write_json(&mut self.writer, &value).await.unwrap();
        }
        async fn update(&mut self, update: Value) {
            self.send(json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"native-session","update":update}})).await;
        }
        async fn permission(&mut self, id: Value, kind: &str) {
            self.send(json!({"jsonrpc":"2.0","id":id,"method":"session/request_permission","params":{
                "sessionId":"native-session","toolCall":{"toolCallId":"tool-1","title":"Action requiring approval","kind":kind,"rawInput":{"command":"printf OK"}},
                "options":[{"kind":"allow_once","optionId":"yes-once","name":"Yes"},{"kind":"allow_always","optionId":"yes-always","name":"Always"},{"kind":"reject_once","optionId":"no-once","name":"No"}]
            }})).await;
        }
        async fn bootstrap(&mut self, resume: bool, load_only: bool) -> Value {
            let init = self.next().await;
            assert_eq!(init["method"], "initialize");
            assert_eq!(init["params"]["clientCapabilities"]["terminal"], false);
            self.send(json!({"jsonrpc":"2.0","id":init["id"],"result":{
                "protocolVersion":1,"agentCapabilities":{"loadSession":true,"sessionCapabilities":if load_only {json!({})} else {json!({"resume":{}})},"_meta":{"bob/extensions":{"version":3}}}
            }})).await;
            let open = self.next().await;
            assert_eq!(
                open["method"],
                if resume {
                    if load_only {
                        "session/load"
                    } else {
                        "session/resume"
                    }
                } else {
                    "session/new"
                }
            );
            if resume {
                assert_eq!(open["params"]["sessionId"], "native-session");
                self.update(json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"OLD REPLAY MUST NOT APPEAR"}})).await;
            }
            self.send(
                json!({"jsonrpc":"2.0","id":open["id"],"result":{"sessionId":"native-session"}}),
            )
            .await;
            let mode = self.next().await;
            assert_eq!(mode["method"], "session/set_mode");
            self.update(json!({"sessionUpdate":"available_commands_update","availableCommands":[{"name":"compact","description":"Compact"}]})).await;
            self.send(json!({"jsonrpc":"2.0","id":mode["id"],"result":{}}))
                .await;
            self.next().await
        }
    }

    fn harness(
        resume: bool,
        display: &str,
    ) -> (Peer, BufReader<DuplexStream>, mpsc::Sender<Control>) {
        let (client, server) = tokio::io::duplex(64 * 1024);
        let (reader, writer) = tokio::io::split(client);
        let (stream, control) = start(
            reader,
            writer,
            Config {
                workspace: "/test/project".into(),
                mode: "agent".into(),
                resume: resume.then(|| "native-session".into()),
                prompt: "platform context + current request".into(),
                display: Some(display.into()),
            },
        );
        let (reader, writer) = tokio::io::split(server);
        (
            Peer {
                reader: BufReader::new(reader),
                writer,
            },
            BufReader::new(stream),
            control,
        )
    }

    async fn event(reader: &mut BufReader<DuplexStream>, kind: &str) -> Value {
        for _ in 0..30 {
            let mut line = String::new();
            tokio::time::timeout(
                std::time::Duration::from_secs(3),
                reader.read_line(&mut line),
            )
            .await
            .unwrap()
            .unwrap();
            let value: Value = serde_json::from_str(&line).unwrap();
            assert!(!line.contains("OLD REPLAY MUST NOT APPEAR"));
            if value["type"] == kind || value["eventType"] == kind || value["event"] == kind {
                return value;
            }
        }
        panic!("missing event {kind}")
    }

    #[tokio::test]
    async fn checkpoint_exports_privately_before_prompt_and_imports_as_a_new_native_branch() {
        for (restore, oversized) in [(false, false), (true, false), (false, true)] {
            let capture: crate::services::checkpoints::NativeHandle = Default::default();
            let mut snapshot = json!({"version":1,"tasks":[{"id":"private-old","messages":[]} ]});
            if oversized {
                snapshot["padding"] = json!("x".repeat(8 * 1024 * 1024));
            }
            if restore {
                capture.lock().unwrap().restore = Some(snapshot.clone());
            }
            let (client, server) = tokio::io::duplex(64 * 1024);
            let (reader, writer) = tokio::io::split(client);
            let (stream, _control) = start_with_checkpoint(
                reader,
                writer,
                Config {
                    workspace: "/test/project".into(),
                    mode: "agent".into(),
                    resume: None,
                    prompt: "new request".into(),
                    display: None,
                },
                Some(capture.clone()),
            );
            let (reader, writer) = tokio::io::split(server);
            let mut peer = Peer {
                reader: BufReader::new(reader),
                writer,
            };
            let mut events = BufReader::new(stream);
            let init = peer.next().await;
            peer.send(json!({"jsonrpc":"2.0","id":init["id"],"result":{"protocolVersion":1,"agentCapabilities":{"sessionCapabilities":{"resume":{}},"_meta":{"bob/extensions":{"version":3}}}}})).await;
            let mut open = peer.next().await;
            if restore {
                assert_eq!(open["method"], "_bob/task/import");
                assert_eq!(open["params"]["snapshot"], snapshot);
                peer.send(json!({"jsonrpc":"2.0","id":open["id"],"result":{"sessionIds":["native-session"]}})).await;
                open = peer.next().await;
                assert_eq!(open["method"], "session/resume");
            } else {
                assert_eq!(open["method"], "session/new");
            }
            peer.send(
                json!({"jsonrpc":"2.0","id":open["id"],"result":{"sessionId":"native-session"}}),
            )
            .await;
            let export = peer.next().await;
            assert_eq!(export["method"], "_bob/task/export");
            peer.send(json!({"jsonrpc":"2.0","id":export["id"],"result":snapshot}))
                .await;
            let mode = peer.next().await;
            assert_eq!(mode["method"], "session/set_mode");
            peer.send(json!({"jsonrpc":"2.0","id":mode["id"],"result":{}}))
                .await;
            assert_eq!(peer.next().await["method"], "session/prompt");
            assert_eq!(
                capture.lock().unwrap().snapshot,
                if oversized { None } else { Some(snapshot) }
            );
            peer.send(json!({"jsonrpc":"2.0","id":"bw:prompt","result":{"stopReason":"end_turn"}}))
                .await;
            let report = peer.next().await;
            assert_eq!(report["method"], "_bob/task/export");
            peer.send(json!({"jsonrpc":"2.0","id":report["id"],"result":{"version":1,"tasks":[]}}))
                .await;
            let mut output = String::new();
            while events.read_line(&mut output).await.unwrap() > 0 {}
            assert!(
                !output.contains("private-old"),
                "Private history must never be published in activity output"
            );
            assert!(output.contains("success"));
        }
    }
    #[tokio::test]
    async fn conversation_grants_denies_interrupts_and_resumes_without_replaying_history() {
        let (mut peer, mut events, control) = harness(false, "Start");
        let prompt = peer.bootstrap(false, false).await;
        assert_eq!(prompt["method"], "session/prompt");
        assert!(prompt["params"]["prompt"][0]["text"]
            .as_str()
            .unwrap()
            .contains("platform context"));
        peer.update(json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Début "}})).await;
        assert_eq!(
            event(&mut events, "content-block-delta").await["delta"]["text"],
            "Début "
        );
        peer.permission(json!(17), "execute").await;
        let permission = event(&mut events, "acp_permission").await;
        control
            .send(Control::Permission {
                id: permission["approvalId"].as_str().unwrap().into(),
                approved: true,
            })
            .await
            .unwrap();
        let accepted = peer.next().await;
        assert_eq!(accepted["id"], 17);
        assert_eq!(accepted["result"]["outcome"]["optionId"], "yes-once");
        peer.permission(json!("deny-string"), "edit").await;
        let permission = event(&mut events, "acp_permission").await;
        control
            .send(Control::Permission {
                id: permission["approvalId"].as_str().unwrap().into(),
                approved: false,
            })
            .await
            .unwrap();
        let denied = peer.next().await;
        assert_eq!(denied["id"], "deny-string");
        assert_eq!(denied["result"]["outcome"]["optionId"], "no-once");

        peer.send(json!({"jsonrpc":"2.0","id":42,"method":"elicitation/create","params":{"sessionId":"native-session","mode":"form","message":"Continue?","_meta":{"bob/form":"followup"},"requestedSchema":{"properties":{"answer":{"type":"string","oneOf":[{"const":"Yes"}]}}}}})).await;
        let question = event(&mut events, "user_input_required").await;
        control
            .send(Control::Input {
                id: question["payload"]["id"].as_str().unwrap().into(),
                text: "My own answer".into(),
            })
            .await
            .unwrap();
        assert_eq!(
            peer.next().await["result"]["content"]["other"],
            "My own answer"
        );
        peer.update(json!({"sessionUpdate":"tool_call_update","toolCallId":"tool-1","status":"completed","content":[{"type":"diff","path":"/test/project/note.txt","oldText":"before","newText":"after"}]})).await;
        assert_eq!(
            event(&mut events, "file_diff").await["payload"]["newText"],
            "after"
        );

        control.send(Control::Cancel).await.unwrap();
        assert_eq!(peer.next().await["method"], "session/cancel");
        peer.send(json!({"jsonrpc":"2.0","id":"bw:prompt","result":{"stopReason":"cancelled"}}))
            .await;
        let result = event(&mut events, "result").await;
        assert_eq!(result["stopReason"], "cancelled");
        assert_ne!(result["status"], "success");
        let (mut peer, mut events, _control) = harness(true, "Continue");
        assert_eq!(
            peer.bootstrap(true, false).await["method"],
            "session/prompt"
        );
        peer.update(json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Reprise réussie."}})).await;
        assert_eq!(
            event(&mut events, "content-block-delta").await["delta"]["text"],
            "Reprise réussie."
        );
        peer.send(json!({"jsonrpc":"2.0","id":"bw:prompt","result":{"stopReason":"end_turn"}}))
            .await;
        assert_eq!(event(&mut events, "result").await["status"], "success");
    }

    #[tokio::test]
    async fn mode_changes_recheck_pending_permissions_and_cannot_escalate_ask() {
        let (mut peer, mut events, control) = harness(false, "Start");
        peer.bootstrap(false, false).await;
        peer.permission(json!(1), "execute").await;
        let pending = event(&mut events, "acp_permission").await;
        let (reply, answer) = oneshot::channel();
        control
            .send(Control::Mode {
                mode: "ask".into(),
                reply,
            })
            .await
            .unwrap();
        let request = peer.next().await;
        assert_eq!(request["method"], "session/set_mode");
        peer.update(json!({"sessionUpdate":"current_mode_update","currentModeId":"ask"}))
            .await;
        peer.send(json!({"jsonrpc":"2.0","id":request["id"],"result":{}}))
            .await;
        assert!(answer.await.unwrap().is_ok());
        control
            .send(Control::Permission {
                id: pending["approvalId"].as_str().unwrap().into(),
                approved: true,
            })
            .await
            .unwrap();
        assert_eq!(
            peer.next().await["result"]["outcome"]["optionId"],
            "no-once"
        );
        peer.permission(json!(2), "edit").await;
        assert_eq!(
            peer.next().await["result"]["outcome"]["optionId"],
            "no-once"
        );
        let (reply, answer) = oneshot::channel();
        control
            .send(Control::Mode {
                mode: "agent".into(),
                reply,
            })
            .await
            .unwrap();
        assert!(answer.await.unwrap().is_err());
    }

    #[tokio::test]
    async fn loading_an_older_server_suppresses_replayed_text() {
        let (mut peer, mut events, _control) = harness(true, "Continue");
        peer.bootstrap(true, true).await;
        peer.send(json!({"jsonrpc":"2.0","id":"bw:prompt","result":{"stopReason":"end_turn"}}))
            .await;
        assert_eq!(event(&mut events, "result").await["status"], "success");
    }

    #[tokio::test]
    async fn eof_and_rpc_errors_never_become_success() {
        let (mut peer, mut events, _control) = harness(false, "Start");
        peer.bootstrap(false, false).await;
        drop(peer);
        assert_eq!(event(&mut events, "result").await["status"], "error");
        let (mut peer, mut events, _control) = harness(false, "Start");
        peer.next().await;
        peer.send(json!({"jsonrpc":"2.0","id":"bw:init","error":{"code":-32000,"message":"Authentication required"}})).await;
        assert!(event(&mut events, "result").await["error"]
            .as_str()
            .unwrap()
            .contains("Authentication required"));
    }

    #[tokio::test]
    async fn unadvertised_client_access_and_foreign_sessions_are_rejected() {
        let (mut peer, _events, _control) = harness(false, "Start");
        peer.bootstrap(false, false).await;
        for (method, session) in [
            ("fs/write_text_file", "native-session"),
            ("terminal/create", "native-session"),
            ("session/request_permission", "other-session"),
        ] {
            peer.send(json!({"jsonrpc":"2.0","id":99,"method":method,"params":{"sessionId":session,"path":"/private/canary","content":"forbidden"}})).await;
            let reply = peer.next().await;
            assert!(reply.get("error").is_some());
            assert_eq!(reply["id"], 99);
        }
    }

    #[test]
    fn permission_cards_from_a_closed_app_expire_without_affecting_active_or_legacy_cards() {
        let db = crate::db::Database::new_in_memory().unwrap();
        db.run_migrations().unwrap();
        db.connection().execute("INSERT INTO tasks(id,objective,state,created_at,updated_at) VALUES ('task','ACP','running','2026-12-29','2026-12-29')",[]).unwrap();
        for (id, kind) in [
            ("active", "acp.edit"),
            ("orphan", "acp.execute"),
            ("legacy", "edit"),
        ] {
            db.connection().execute("INSERT INTO approvals(id,task_id,action_type,human_description,risk_level,decision,created_at) VALUES (?1,'task',?2,'Action','medium','pending','2026-12-29')",rusqlite::params![id,kind]).unwrap();
        }
        let storage = tempfile::tempdir().unwrap();
        let service = crate::services::bob::BobService::new(storage.path());
        service
            .acp_approvals
            .lock()
            .unwrap()
            .insert("active".into(), "session".into());
        expire_orphaned_permissions(&db, &service).unwrap();
        for (id, decision) in [
            ("active", "pending"),
            ("orphan", "denied"),
            ("legacy", "pending"),
        ] {
            assert_eq!(
                db.connection()
                    .query_row("SELECT decision FROM approvals WHERE id=?1", [id], |row| {
                        row.get::<_, String>(0)
                    })
                    .unwrap(),
                decision
            );
        }
    }

    #[test]
    fn completed_mcp_tools_keep_the_structured_payload_for_existing_app_previews() {
        let mut tools = HashMap::new();
        normalize_update(
            &json!({"sessionUpdate":"tool_call","toolCallId":"mcp-1","name":"mcp__maps__search","rawInput":{"query":"Paris"}}),
            &mut tools,
        );
        let result = json!({"content":[{"type":"text","text":"Paris"}],"_meta":{"ui":{"resourceUri":"ui://maps/result"}}});
        let events = normalize_update(
            &json!({"sessionUpdate":"tool_call_update","toolCallId":"mcp-1","status":"completed","rawOutput":{"result":result}}),
            &mut tools,
        );
        assert_eq!(events[0]["tool_name"], "mcp__maps__search");
        assert_eq!(events[0]["output"], result);
    }

    #[test]
    fn only_advertised_commands_bypass_the_contextual_prompt() {
        let catalog = vec![
            json!({"name":"compact"}),
            json!({"name":"review"}),
            json!({"name":"review.v1"}),
        ];
        assert_eq!(
            prompt_for_catalog("context", Some("/review.v1"), &catalog).unwrap(),
            "/review.v1"
        );
        assert_eq!(
            prompt_for_catalog("context", Some("/condense focus"), &catalog).unwrap(),
            "/compact focus"
        );
        assert_eq!(
            prompt_for_catalog("context", Some("/review changes"), &catalog).unwrap(),
            "/review changes"
        );
        assert!(prompt_for_catalog("context", Some("/rollback"), &catalog).is_err());
        assert!(prompt_for_catalog("context", Some("/review"), &[]).is_err());
        assert_eq!(
            prompt_for_catalog("context", Some("Review the changes"), &[]).unwrap(),
            "context"
        );
        assert_eq!(
            prompt_for_catalog("context", Some("/Users/anis/file.txt"), &[]).unwrap(),
            "context"
        );
        assert!(!supported("--acp unsupported"));
        assert!(supported("Commands:\n  acp [options]  ACP server"));
        assert!(!crate::services::bob::BobRunOptions::default().interactive);
    }
}
