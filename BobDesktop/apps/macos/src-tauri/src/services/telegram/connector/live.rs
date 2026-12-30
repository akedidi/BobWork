//! Native live message, updated in place. Only public assistant text and session
//! lifecycle are forwarded. Tool/reflection activity (`use_mcp_tool`, steps,
//! progress, subagents, todos) never enters this buffer — MCP App cards and
//! final replies are delivered separately by the connector.
use super::*;
use std::sync::{Arc, Mutex};
use tauri::{EventId, Listener};

#[derive(Clone, Default)]
struct Output {
    task: String,
    conversation: String,
    session: String,
    text: String,
    pending_text: String,
    machine_started: bool,
    revision: u64,
    finished: Option<bool>,
    stamp: String,
}
#[derive(Default)]
struct State {
    outputs: Vec<Output>,
}

/// Any `bob-activity` payload is agent reflection / tool narration (e.g.
/// `use_mcp_tool`, steps, progress). Desktop keeps that UI; Telegram must not
/// adapt it into outbound live messages. MCP App cards still arrive via
/// `connector::deliver` from completed `toolsUsed` on assistant messages.
fn is_reflection_activity(event: &str, _value: &Value) -> bool {
    event == "bob-activity"
}

// Keep a possible opening tag between chunks; an envelope can span any token
// boundary and must remain hidden even after the visible tail is truncated.
fn append_public(output: &mut Output, chunk: &str) {
    if output.machine_started {
        return;
    }
    let mut incoming = std::mem::take(&mut output.pending_text);
    incoming.push_str(chunk);
    let lower = incoming.to_ascii_lowercase();
    let tags = ["<bob-result>", "<b-result>"];
    if let Some(index) = tags.iter().filter_map(|tag| lower.find(tag)).min() {
        output
            .text
            .push_str(incoming[..index].trim_end_matches('\\'));
        output.machine_started = true;
    } else {
        let carry = (1..="<bob-result>".len())
            .rev()
            .find(|n| {
                lower.is_char_boundary(lower.len().saturating_sub(*n))
                    && lower.len() >= *n
                    && tags
                        .iter()
                        .any(|tag| tag.starts_with(&lower[lower.len() - n..]))
            })
            .unwrap_or(0);
        let split = incoming.len() - carry;
        output.text.push_str(&incoming[..split]);
        output.pending_text = incoming[split..].into();
    }
    if output.text.chars().count() > 2000 {
        output.text = output
            .text
            .chars()
            .rev()
            .take(2000)
            .collect::<String>()
            .chars()
            .rev()
            .collect();
    }
}
fn accept(state: &mut State, event: &str, value: &Value) {
    let Some(conversation) = value["conversationId"].as_str() else {
        return;
    };
    let Some(task) = value["taskId"].as_str() else {
        return;
    };
    if event == "bob-token" && !matches!(value["eventType"].as_str(), Some("text" | "token")) {
        return;
    }
    // Never adapt tool/reflection activity into Telegram outbound live messages.
    if is_reflection_activity(event, value) {
        return;
    }
    if !matches!(event, "bob-token" | "bob-session-done") {
        return;
    }
    let index = state
        .outputs
        .iter()
        .position(|o| o.task == task)
        .unwrap_or_else(|| {
            if state.outputs.len() >= 32 {
                state.outputs.remove(0);
            }
            state.outputs.push(Output {
                task: task.into(),
                conversation: conversation.into(),
                ..Output::default()
            });
            state.outputs.len() - 1
        });
    let o = &mut state.outputs[index];
    let session = value["sessionId"].as_str().unwrap_or("");
    if o.session != session {
        o.session = session.into();
        o.text.clear();
        o.pending_text.clear();
        o.machine_started = false;
        o.finished = None;
    }
    if event == "bob-token" {
        append_public(o, value["chunk"].as_str().unwrap_or(""));
    } else if event == "bob-session-done" {
        o.finished = Some(value["success"] == true);
    }
    o.revision += 1;
    o.stamp = chrono::Utc::now().to_rfc3339();
}

pub(super) struct Live {
    app: tauri::AppHandle,
    listeners: Vec<EventId>,
    state: Arc<Mutex<State>>,
    sent: HashMap<(i64, String), (i64, u64, Instant, String)>,
}
impl Live {
    pub fn new(app: &tauri::AppHandle) -> Self {
        let state = Arc::new(Mutex::new(State::default()));
        // bob-activity is intentionally not listened: tool/reflection narration
        // must not become Telegram outbound text. MCP Apps use connector::deliver.
        let listeners = ["bob-token", "bob-session-done"]
            .into_iter()
            .map(|name| {
                let state = state.clone();
                app.listen(name, move |event| {
                    if let Ok(value) = serde_json::from_str(event.payload()) {
                        accept(&mut state.lock().unwrap(), name, &value);
                    }
                })
            })
            .collect();
        Self {
            app: app.clone(),
            listeners,
            state,
            sent: HashMap::new(),
        }
    }
    pub async fn flush(
        &mut self,
        api: &TelegramApi,
        pair: &Pair,
        s: &mut Session,
    ) -> AppResult<()> {
        let outputs = self.state.lock().unwrap().outputs.clone();
        self.sent.retain(|(generation, task), _| {
            *generation == pair.generation && outputs.iter().any(|o| &o.task == task)
        });
        for o in outputs {
            // Dot / Bot chats never stream to Telegram (desktop-only proactive surface).
            if super::dot::is_bot_conversation(&self.app.state::<Database>(), &o.conversation) {
                continue;
            }
            let subscribed:bool=self.app.state::<Database>().connection().query_row(
                "SELECT EXISTS(SELECT 1 FROM telegram_conversations WHERE conversation_id=?1 AND generation=?2 AND julianday(subscribed_at)<=julianday(?3))",
                rusqlite::params![o.conversation,pair.generation,o.stamp],|r|r.get(0))?;
            if !subscribed && !controls::global_allowed(&s.preferences, &o.stamp) {
                continue;
            }
            let key = (pair.generation, o.task.clone());
            // The persisted final answer is delivered by connector::deliver.
            // Remove the temporary stream instead of duplicating that answer.
            if o.finished == Some(true) {
                if let Some((id, _, _, _)) = self.sent.remove(&key) {
                    let _ = api
                        .call(
                            "deleteMessage",
                            json!({"chat_id":pair.chat,"message_id":id}),
                        )
                        .await;
                }
                continue;
            }

            if let Some((_, revision, time, _)) = self.sent.get(&key) {
                if *revision == o.revision || time.elapsed() < Duration::from_secs(3) {
                    continue;
                }
            }
            let title = match o.finished {
                Some(true) => "Terminé",
                Some(false) => "Interrompu ou à approuver",
                None => "En cours",
            };
            let mut text = format!("**{title}**");
            if !o.text.is_empty() {
                text.push_str(&format!(
                    "\n\n{}",
                    crate::services::bob::strip_machine_payloads_for_display(&o.text)
                ));
            } else if o.finished.is_none() {
                // No public text yet and no tool narration — wait for tokens.
                continue;
            }
            let text = render::rich_chunks(&text)
                .into_iter()
                .next()
                .unwrap_or_default();
            if let Some((id, _, _, old)) = self.sent.get(&key) {
                if old == &text {
                    self.sent
                        .insert(key, (*id, o.revision, Instant::now(), text));
                    continue;
                }
                api.call("editMessageText",json!({"chat_id":pair.chat,"message_id":id,"text":text,"parse_mode":"HTML","link_preview_options":{"is_disabled":true}})).await?;
                self.sent
                    .insert(key, (*id, o.revision, Instant::now(), text));
            } else {
                let button = s.button(pair, "Voir", Action::Task(o.task.clone()));
                let result=api.call("sendMessage",json!({"chat_id":pair.chat,"text":text,"parse_mode":"HTML","link_preview_options":{"is_disabled":true},"reply_markup":keyboard(vec![vec![button]])})).await?;
                if let Some(id) = result["message_id"].as_i64() {
                    self.sent
                        .insert(key, (id, o.revision, Instant::now(), text));
                }
            }
        }
        Ok(())
    }
}
impl Drop for Live {
    fn drop(&mut self) {
        for id in self.listeners.drain(..) {
            self.app.unlisten(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_reasoning_is_never_forwarded_as_streaming_text() {
        let mut s = State::default();
        accept(
            &mut s,
            "bob-token",
            &json!({"conversationId":"c","taskId":"t","eventType":"thinking","chunk":"private"}),
        );
        assert!(s.outputs.is_empty());
        accept(
            &mut s,
            "bob-activity",
            &json!({"conversationId":"c","taskId":"t","eventType":"analysis","content":"private"}),
        );
        assert!(s.outputs.is_empty());
        accept(
            &mut s,
            "bob-token",
            &json!({"conversationId":"c","taskId":"t","eventType":"text","chunk":"Visible"}),
        );
        assert_eq!(s.outputs[0].text, "Visible");
        accept(
            &mut s,
            "bob-token",
            &json!({"conversationId":"c","taskId":"t","eventType":"token","chunk":" Agno"}),
        );
        assert_eq!(s.outputs[0].text, "Visible Agno");
    }
    #[test]
    fn tool_reflection_events_are_not_adapted_into_telegram_live_output() {
        let mut s = State::default();
        for (event_type, tool_name) in [
            ("tool_started", "use_mcp_tool"),
            ("tool_finished", "use_mcp_tool"),
            ("tool_progress", "use_mcp_tool"),
            ("tool_started", "list_mcp_tools"),
            ("tool_started", "mcp__bob-work-map-tools__map_route"),
            ("tool_started", "read_file"),
            ("step", "Tour Agno"),
            ("todo_updated", "update_todo_list"),
            ("subagent_started", "explorer"),
        ] {
            accept(
                &mut s,
                "bob-activity",
                &json!({
                    "conversationId":"c",
                    "taskId":"t",
                    "eventType":event_type,
                    "toolName":tool_name,
                    "title":format!("Tool started: {tool_name}"),
                }),
            );
        }
        assert!(
            s.outputs.is_empty(),
            "reflection/tool activity must not create Telegram live output"
        );
        assert!(is_reflection_activity(
            "bob-activity",
            &json!({"eventType":"tool_started","toolName":"use_mcp_tool"})
        ));
        accept(
            &mut s,
            "bob-token",
            &json!({"conversationId":"c","taskId":"t","eventType":"text","chunk":"Réponse publique"}),
        );
        assert_eq!(s.outputs.len(), 1);
        assert_eq!(s.outputs[0].text, "Réponse publique");
        assert!(!s.outputs[0].text.contains("use_mcp_tool"));
    }
    #[test]
    fn streaming_is_bounded_and_resumes_do_not_concatenate_two_sessions() {
        let mut s = State::default();
        accept(
            &mut s,
            "bob-token",
            &json!({"conversationId":"c","taskId":"t","sessionId":"one","eventType":"text","chunk":"é".repeat(5000)}),
        );
        assert_eq!(s.outputs[0].text.chars().count(), 2000);
        accept(
            &mut s,
            "bob-token",
            &json!({"conversationId":"c","taskId":"t","sessionId":"two","eventType":"text","chunk":"suite"}),
        );
        assert_eq!(s.outputs[0].text, "suite");
    }
    #[test]
    fn machine_envelopes_are_hidden_at_every_stream_boundary_and_after_long_payloads() {
        let input="Visible é <bob-result>{\"deliverables\":[],\"verification\":{\"status\":\"passed\"}}</bob-result>";
        for split in input.char_indices().map(|(i, _)| i) {
            let mut out = Output::default();
            append_public(&mut out, &input[..split]);
            assert!(!out.text.contains("bob-result"));
            append_public(&mut out, &input[split..]);
            assert_eq!(out.text.trim(), "Visible é");
            append_public(&mut out, &"secret".repeat(1000));
            assert_eq!(out.text.trim(), "Visible é");
        }
        let mut out = Output::default();
        for c in input.chars() {
            append_public(&mut out, &c.to_string());
            assert!(!out.text.contains("deliverables"));
        }
        assert_eq!(out.text.trim(), "Visible é");
    }
}
