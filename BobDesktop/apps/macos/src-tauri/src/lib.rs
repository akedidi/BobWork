// ============================================================
// Bob Work - Main Tauri Application Entry Point
// ============================================================

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app_identity;
mod commands;
mod db;
mod error;
#[cfg(target_os = "macos")]
mod macos_applescript_bridge;
mod macos_clipboard;
#[cfg(target_os = "macos")]
mod macos_notifications;
#[cfg(target_os = "macos")]
mod macos_permissions;
mod models;
pub mod packs;
mod security;
mod services;

#[cfg(test)]
mod tauri_permissions_tests;
#[cfg(test)]
mod tests;

use tauri::Manager;
use tracing::info;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    crate::security::terminal_sandbox::raise_process_nofile_limit();

    // Initialize tracing
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_default_env()
                .add_directive("bob_work=debug".parse().unwrap())
                .add_directive("tauri=info".parse().unwrap()),
        )
        .init();

    info!("Starting Bob Work...");

    let env_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.env");
    let _ = dotenvy::from_path(env_path);

    let builder = tauri::Builder::default();
    #[cfg(feature = "e2e")]
    let builder = builder
        .plugin(tauri_plugin_wdio::init())
        .plugin(tauri_plugin_wdio_webdriver::init());

    builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_os::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .on_window_event(|window, event| {
            if window.label() == "main"
                && matches!(event, tauri::WindowEvent::CloseRequested { .. })
            {
                // Bob Work owns background services, a tray icon and an auxiliary
                // pointer window. Closing only the main window would therefore
                // leave the process running with no visible application window.
                // Keep user-enabled watchers active in the menu bar. Cmd-Q still quits.
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .on_tray_icon_event(|app, event| {
            use tauri::tray::{MouseButton, MouseButtonState, TrayIconEvent};
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            }
        })
        .setup(|app| {
            let app_handle = app.handle().clone();
            crate::app_identity::init_app_display_name(app_handle.package_info().name.clone());

            #[cfg(target_os = "macos")]
            {
                let pointer = tauri::WebviewWindowBuilder::new(
                    app,
                    "bob-pointer",
                    tauri::WebviewUrl::App("bob-pointer.html".into()),
                )
                .title("Bob pointer")
                .inner_size(96.0, 96.0)
                .decorations(false)
                .transparent(true)
                .shadow(false)
                .always_on_top(true)
                .visible_on_all_workspaces(true)
                .skip_taskbar(true)
                // Showing the visual Bob pointer must never make Bob Work key
                // while Computer Use is operating another application.
                .focusable(false)
                .visible(false)
                .build()?;
                pointer.set_ignore_cursor_events(true)?;
            }

            // Initialize database
            #[cfg(feature = "e2e")]
            let data_dir = std::env::var_os("BOB_WORK_E2E_DATA_DIR")
                .map(std::path::PathBuf::from)
                .expect("BOB_WORK_E2E_DATA_DIR must be set for E2E builds");
            #[cfg(not(feature = "e2e"))]
            let data_dir = app_handle
                .path()
                .app_data_dir()
                .expect("Failed to get app data dir");
            std::fs::create_dir_all(&data_dir).expect("Failed to create data dir");

            let db_path = data_dir.join("database.sqlite");
            info!("Database path: {:?}", db_path);

            let db = db::Database::new(&db_path).expect("Failed to initialize database");
            db.run_migrations().expect("Failed to run migrations");
            // Bot was withdrawn from the product. Retire persisted opt-ins as
            // well as its UI, before starting any background services. Its
            // supervisor and event listeners are no longer registered.
            services::moves::MovesService::disable_background(&db)?;
            if let Err(error) = services::long_work::recover(&db) {
                tracing::warn!("Unable to recover mobile work receipts: {error:?}");
            }
            // Recover before any scheduler/watcher can start a new task. A late
            // background recovery would incorrectly fail those fresh runs.
            match services::task::TaskService::new().recover_orphaned_runs(&db) {
                Ok(count) if count > 0 => tracing::warn!("Recovered {count} orphaned Bob task(s)"),
                Err(error) => tracing::warn!("Unable to recover orphaned Bob tasks: {error:?}"),
                _ => {}
            }

            // Runtime registry seeding (zip hashes, Python probes, materialize) is
            // deferred to bob-startup-refresh so the window can appear immediately.
            let runtime_manager = services::runtime_manager::RuntimeManager::new(&data_dir);

            app_handle.manage(db);
            app_handle.manage(runtime_manager.clone());
            app_handle.manage(services::notify::NotificationInbox::new());
            app_handle.manage(services::ssh::SshTerminalManager::default());

            if let Ok(settings) = services::settings::SettingsService::new().get(&app_handle.state::<db::Database>()) {
                if let Some(tray) = app_handle.tray_by_id("main") {
                    let _ = tray.set_visible(settings.menu_bar_enabled);
                }
            }

            // Initialize Bob service
            let bob_service = services::bob::BobService::new(&data_dir);
            if let Err(error) = services::ica::migrate_legacy_ica_configuration(
                &app_handle.state::<db::Database>(),
            ) {
                tracing::warn!("Unable to migrate the ICA inference endpoint: {error:?}");
            }
            app_handle.manage(bob_service);

            #[cfg(target_os = "macos")]
            {
                // Run AppleScript inside Bob Work so TCC attaches to the app,
                // not python3/osascript used by MCP helpers.
                macos_applescript_bridge::start(app_handle.clone());
                macos_notifications::set_open_handler({
                    let app = app_handle.clone();
                    move |payload| {
                        use tauri::{Emitter, Manager};
                        let _ = app.emit("notification-open", &payload);
                        if let Some(window) = app.get_webview_window("main") {
                            let _ = window.unminimize();
                            let _ = window.show();
                            let _ = window.set_focus();
                        }
                    }
                });
            }

            // Initialize project service
            let project_service = services::project::ProjectService::new();
            app_handle.manage(project_service);

            // Initialize conversation service
            let conversation_service = services::conversation::ConversationService::new();
            app_handle.manage(conversation_service);

            // Initialize plugin service. Built-in deploy and skill copies can
            // take seconds; the window must not wait on them.
            let plugin_service = services::plugin::PluginService::new();
            app_handle.manage(plugin_service);

            // Initialize task service (orphan recovery ran before service startup).
            let task_service = services::task::TaskService::new();
            app_handle.manage(task_service);

            // Initialize artifact service
            let artifact_service = services::artifact::ArtifactService::new();
            app_handle.manage(artifact_service);
            app_handle.manage(services::artifact_runtime::ArtifactRuntime::new());
            app_handle.manage(services::mcp_apps::McpAppsService::default());

            // Mobile remote control stays local until explicitly enabled in Settings.
            app_handle.manage(services::remote_control::RemoteControlService::new(&data_dir));
            app_handle.manage(services::telegram::TelegramService::default());

            let background_app = app_handle.clone();
            let background_data_dir = data_dir.clone();
            if let Err(error) = std::thread::Builder::new()
                .name("bob-startup-refresh".into())
                .spawn(move || refresh_startup_integrations(background_app, background_data_dir))
            {
                tracing::warn!("Unable to start background integration refresh: {error}");
            }

            app_handle.manage(services::watcher_bridge::WatcherBridge::default());
            if let Err(error) = services::watcher_bridge::start(app_handle.clone()) {
                tracing::error!("Unable to start watcher skill bridge: {error}");
            }
            services::watchers::start_runtime(app_handle.clone());

            // ── Background Scheduler Daemon ────────────────────────────
            {
                let ah_sched = app_handle.clone();
                tauri::async_runtime::spawn(async move {
                    let mut interval = tokio::time::interval(tokio::time::Duration::from_secs(60));
                    loop {
                        interval.tick().await;
                        let db = ah_sched.state::<db::Database>();
                        let bob_service = ah_sched.state::<services::bob::BobService>();
                        let scheduler_service = services::scheduler::SchedulerService::new();

                        if let Err(e) = scheduler_service.tick_schedules(&db, &bob_service, &ah_sched) {
                            tracing::error!("Scheduler error: {:?}", e);
                        }
                    }
                });
            }

            // ── Bobcoins meter: other apps share the IBM Bob engine ────
            {
                let ah_usage = app_handle.clone();
                tauri::async_runtime::spawn(async move {
                    let mut interval = tokio::time::interval(tokio::time::Duration::from_secs(
                        services::bob_usage::USAGE_REFRESH_INTERVAL_SECS,
                    ));
                    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                    interval.tick().await;
                    loop {
                        interval.tick().await;
                        let ah = ah_usage.clone();
                        let _ = tokio::task::spawn_blocking(move || {
                            services::workspace::WorkspaceService::publish_usage_status(&ah, false);
                        })
                        .await;
                    }
                });
            }

            // ── Listen for bob-session-done: persist reply + audit ─────
            {
                use tauri::Listener;
                use services::conversation::ConversationService;
                use services::audit::AuditService;
                use models::conversation::AddMessageInput;
                use services::bob::BobSessionDoneEvent;

                let ah2 = app_handle.clone();
                app_handle.listen("bob-session-done", move |event| {
                    let payload_str = event.payload();
                    if let Ok(mut done) = serde_json::from_str::<BobSessionDoneEvent>(payload_str) {
                        ah2.state::<services::watcher_bridge::WatcherBridge>().revoke(&done.session_id);
                        {
                            let ah_usage = ah2.clone();
                            std::thread::spawn(move || {
                                services::workspace::WorkspaceService::publish_usage_status(
                                    &ah_usage, true,
                                );
                            });
                        }
                        let db = ah2.state::<db::Database>();
                        let conv_service = ConversationService::new();
                        let task_service = services::task::TaskService::new();
                        let task_cancelled = done.cancelled
                            || done.task_id.as_deref().and_then(|task_id| {
                                task_service.get_by_id(&db, task_id).ok().flatten()
                            }).is_some_and(|task| task.state == "cancelled");

                        // Defence in depth: every runtime must pass the same
                        // deterministic evaluator before the task, schedule,
                        // notification and UI persistence can say completed.
                        if !task_cancelled && !done.awaiting_permission {
                            if let Some(task_id) = done.task_id.as_deref() {
                                let objective = task_service
                                    .get_by_id(&db, task_id)
                                    .ok()
                                    .flatten()
                                    .map(|task| task.objective)
                                    .unwrap_or_default();
                                let mode = done.mode.clone().or_else(|| conv_service
                                    .get_by_id(&db, &done.conversation_id)
                                    .ok()
                                    .flatten()
                                    .and_then(|conversation| conversation.bob_mode))
                                    .unwrap_or_else(|| "agent".into());
                                let plan_activities = conv_service
                                    .get_by_id(&db, &done.conversation_id)
                                    .ok()
                                    .flatten()
                                    .map(|conversation| conversation.plan_activities)
                                    .unwrap_or_else(|| serde_json::json!([]));
                                let plan_steps = services::goal_evaluator::plan_steps_from_activities(
                                    &plan_activities,
                                    &mode,
                                );
                                let evaluation = services::goal_evaluator::GoalEvaluator::evaluate(
                                    &services::goal_evaluator::GoalEvalInput {
                                        mode,
                                        objective,
                                        cancelled: done.cancelled,
                                        awaiting_permission: done.awaiting_permission,
                                        runtime_success: done.success,
                                        error: done.error.clone(),
                                        plan_steps: plan_steps.clone(),
                                        file_changes_count: done.file_changes.len(),
                                        output_excerpt: done.full_output.chars().take(800).collect(),
                                    },
                                );
                                tracing::info!(
                                    "GoalEvaluator task={} verdict={} pending={}",
                                    task_id,
                                    evaluation.verdict.as_str(),
                                    evaluation.pending_steps.len()
                                );
                                if let Err(error) = services::agent_state::AgentStateStore::new()
                                    .apply_goal_evaluation(&db, task_id, &evaluation, &plan_steps)
                                {
                                    tracing::warn!("GoalEvaluator dual-write failed: {error}");
                                }
                                (done.success, done.error) =
                                    evaluation.constrain_outcome(done.success, done.error);
                            }
                        }
                        done = done.normalized();
                        let content = if done.success || done.awaiting_permission {
                            done.full_output.clone()
                        } else {
                            done.error.clone().unwrap_or_else(|| done.full_output.clone())
                        };

                        // Capture deliverables Bob wrote (including diagrams in its workspace) → task IO + gallery.
                        let deliverable_paths = services::bob::filter_accessible_deliverable_paths(
                            done.deliverable_paths.clone(),
                        );
                        let file_changes =
                            services::bob::filter_published_file_changes(done.file_changes.clone());
                        let mut source_items = Vec::new();
                        let mut associated_artifact_ids = Vec::new();
                        for path in &deliverable_paths {
                            if let Some(task_id) = done.task_id.as_deref() {
                                let file = std::path::Path::new(path);
                                let metadata = file.metadata().ok();
                                let _ = task_service.add_io(
                                    &db,
                                    task_id,
                                    done.run_id.as_deref(),
                                    "output",
                                    if file.is_dir() { "directory" } else { "file" },
                                    file.file_name()
                                        .and_then(|value| value.to_str())
                                        .unwrap_or(path),
                                    Some(path),
                                    None,
                                    metadata
                                        .as_ref()
                                        .filter(|value| value.is_file())
                                        .map(|value| value.len() as i64),
                                    None,
                                    &serde_json::json!({ "capturedBy": "bob-shell-reply" }),
                                );
                            }
                            if let Ok(Some(artifact)) = services::artifact::ArtifactService::new()
                                .register_external(&db, path, Some(done.conversation_id.as_str()))
                            {
                                associated_artifact_ids.push(artifact.id.clone());
                                source_items.push(serde_json::json!({
                                    "id": artifact.id,
                                    "title": artifact.title,
                                    "path": artifact.file_path,
                                }));
                            } else {
                                let name = std::path::Path::new(path)
                                    .file_name()
                                    .and_then(|value| value.to_str())
                                    .unwrap_or(path);
                                source_items.push(serde_json::json!({
                                    "id": path,
                                    "title": name,
                                    "path": path,
                                }));
                            }
                        }
                        if !associated_artifact_ids.is_empty() {
                            use tauri::Emitter;
                            let _ = ah2.emit("artifacts-updated", &associated_artifact_ids);
                        }

                        if (!content.trim().is_empty() && !task_cancelled)
                            || !file_changes.is_empty()
                        {
                            let sources = if source_items.is_empty() {
                                None
                            } else {
                                Some(serde_json::Value::Array(source_items))
                            };
                            if let Ok(message) = conv_service.add_message(
                                &db,
                                AddMessageInput {
                                    conversation_id: done.conversation_id.clone(),
                                    author: "assistant".to_string(),
                                    content: content.clone(),
                                    attachments: None,
                                    sources,
                                },
                            ) {
                                if let Some(task_id) = done.task_id.as_deref() {
                                    if let Ok(Some(detail)) = task_service.get_detail(&db, task_id) {
                                        // Task events are explicit Bob Shell actions (tool calls,
                                        // sources, steps and statuses), not private chain of thought.
                                        // Store the complete structured trace; presentation-level
                                        // filtering and start/result coalescing happen in the client.
                                        let mut activities = detail.events.iter().map(|event| {
                                            serde_json::json!({
                                                "name": event.tool_name.as_deref()
                                                    .or(event.title.as_deref())
                                                    .unwrap_or(event.event_type.as_str()),
                                                "timestamp": event.created_at,
                                                "eventType": event.event_type,
                                                "title": event.title,
                                                "content": event.content,
                                                "toolName": event.tool_name,
                                                "payload": event.payload,
                                                "createdAt": event.created_at,
                                            })
                                        }).collect::<Vec<_>>();
                                        // Some Bob Shell versions exit successfully without a
                                        // final plan update or `run_finished` protocol event.
                                        // Persist the authoritative session outcome so reloading
                                        // the conversation cannot turn completed steps into paused
                                        // ones merely because their last snapshot said `running`.
                                        if done.success
                                            && !task_cancelled
                                            && !detail.events.iter().any(|event| {
                                                event.event_type == "user_input_required"
                                            })
                                            && !detail.events.iter().any(|event| {
                                                event.event_type == "run_finished"
                                                    || event.event_type == "session_completed"
                                            })
                                        {
                                            let _ = conv_service.save_plan_activity(
                                                &db,
                                                &done.conversation_id,
                                                "session_completed",
                                                Some("Tâche terminée"),
                                                None,
                                                None,
                                                &serde_json::json!({ "status": "success" }),
                                            );
                                            activities.push(serde_json::json!({
                                                "name": "Tâche terminée",
                                                "eventType": "session_completed",
                                                "title": "Tâche terminée",
                                                "payload": { "status": "success" },
                                                "createdAt": chrono::Utc::now().to_rfc3339(),
                                            }));
                                        }
                                        let value = serde_json::Value::Array(activities);
                                        let _ = conv_service.set_message_tools_used(
                                            &db,
                                            &message.id,
                                            &value,
                                        );
                                    }
                                }
                                if !file_changes.is_empty() {
                                    if let Ok(value) = serde_json::to_value(&file_changes) {
                                        let _ = conv_service.set_message_file_changes(
                                            &db,
                                            &message.id,
                                            &value,
                                        );
                                    }
                                }
                            }
                        }
                        if done.awaiting_permission && !task_cancelled {
                            if let Some(task_id) = done.task_id.as_deref() {
                                let _ = services::agent_state::AgentStateStore::new().finish_run(&db, task_id, "awaiting_approval", None, Some(content.as_str()));
                                use tauri::Emitter;
                                let _ = ah2.emit("task-updated", task_id);
                            }
                            // Approval owns continuation. Keep the run open; do not notify success/failure.
                            return;
                        }
                        if task_cancelled {
                            if let Some(task_id) = done.task_id.as_deref() {
                                let _ = task_service.finish_cancelled_run(
                                    &db,
                                    task_id,
                                    done.run_id.as_deref(),
                                    &content,
                                    done.shell_task_id.as_deref(),
                                );
                                if let Err(error) = services::agent_state::AgentStateStore::new()
                                    .finish_run(
                                        &db,
                                        task_id,
                                        "cancelled",
                                        None,
                                        Some(content.as_str()),
                                    )
                                {
                                    tracing::warn!("AgentState dual-write cancel failed: {error}");
                                }
                                use tauri::Emitter;
                                let _ = ah2.emit("task-updated", task_id);
                            }
                            return;
                        }
                        if let Some(task_id) = done.task_id.as_deref() {
                            let _ = task_service.finish_run(
                                &db,
                                task_id,
                                done.run_id.as_deref(),
                                done.success,
                                &content,
                                done.error.as_deref(),
                                done.shell_task_id.as_deref(),
                            );
                            if !content.trim().is_empty() {
                                let _ = task_service.add_io(
                                    &db,
                                    task_id,
                                    done.run_id.as_deref(),
                                    "output",
                                    "response",
                                    "Réponse finale",
                                    None,
                                    Some("text/markdown"),
                                    Some(content.len() as i64),
                                    None,
                                    &serde_json::json!({ "success": done.success, "outcome": done.outcome }),
                                );
                            }
                            let now = chrono::Utc::now().to_rfc3339();
                            let schedule_state = if done.success { "completed" } else { "failed" };
                            let _ = db.conn.lock().unwrap().execute(
                                "UPDATE schedule_runs SET state=?1,ended_at=?2,summary=?3,error=?4 WHERE task_id=?5 AND state IN ('queued','running')",
                                rusqlite::params![schedule_state, now, content, done.error.as_deref(), task_id],
                            );
                            use tauri::Emitter;
                            let _ = ah2.emit("task-updated", task_id);
                        }
                        // Sidebar + macOS banner: actual assistant reply and/or error text.
                        services::notify::notify_task_finished_for_provider(
                            &ah2,
                            done.success,
                            &done.full_output,
                            done.error.as_deref(),
                            done.task_id.as_deref(),
                            Some(done.conversation_id.as_str()),
                            done.agent_provider.as_deref(),
                        );
                        if done.success {
                            match services::plugin::PluginService::new().sync_agentic_bundles(&db) {
                                Ok(plugins) => {
                                    use tauri::Emitter;
                                    for plugin in &plugins {
                                        if services::plugin_mcp::PluginMcpService::has_servers(&plugin.manifest) {
                                            let bob_service = ah2.state::<services::bob::BobService>();
                                            let bob_path = bob_service
                                                .get_binary_path()
                                                .or_else(|| bob_service.detect().path);
                                            let bundle_dir = services::plugin_mcp::PluginMcpService::bundle_dir(&plugin.manifest);
                                            if let (Some(bob_path), Ok(bundle_dir)) = (bob_path, bundle_dir) {
                                                if let Err(error) = services::plugin_mcp::PluginMcpService::new().sync(
                                                    &bob_path,
                                                    &plugin.id,
                                                    &plugin.manifest,
                                                    &bundle_dir,
                                                    plugin.install_state == "installed",
                                                ) {
                                                    tracing::warn!("Unable to install plugin MCP tools: {:?}", error);
                                                }
                                            }
                                        }
                                        let _ = ah2.emit("plugin-updated", &plugin.id);
                                    }
                                    let user_text = services::conversation::ConversationService::new()
                                        .get_messages(&db, &done.conversation_id)
                                        .unwrap_or_default()
                                        .into_iter()
                                        .filter(|message| message.author == "user")
                                        .map(|message| message.content)
                                        .collect::<Vec<_>>()
                                        .join("\n");
                                    let blob = format!("{user_text}\n{}", done.full_output);
                                    let specs = services::db_prompt::parse_prompt_db_specs(&blob);
                                    if !specs.is_empty() {
                                        let mut targets: Vec<(String, String)> = plugins
                                            .iter()
                                            .map(|plugin| (plugin.id.clone(), plugin.name.clone()))
                                            .collect();
                                        if targets.is_empty() {
                                            if let Ok(all) = services::plugin::PluginService::new().get_all(&db) {
                                                let lower = blob.to_lowercase();
                                                targets = all
                                                    .into_iter()
                                                    .filter(|plugin| plugin.id.starts_with("agentic-"))
                                                    .filter(|plugin| {
                                                        lower.contains(&plugin.id.to_lowercase())
                                                            || lower.contains(&plugin.name.to_lowercase())
                                                            || plugin
                                                                .manifest
                                                                .get("slug")
                                                                .and_then(|value| value.as_str())
                                                                .is_some_and(|slug| lower.contains(&slug.to_lowercase()))
                                                    })
                                                    .map(|plugin| (plugin.id, plugin.name))
                                                    .collect();
                                            }
                                        }
                                        for (plugin_id, name) in targets {
                                            if let Err(error) = services::db_prompt::provision_for_plugin(
                                                &db,
                                                &plugin_id,
                                                &name,
                                                &specs,
                                            ) {
                                                tracing::warn!(
                                                    "Unable to attach prompt DB connection to plugin {plugin_id}: {error:?}"
                                                );
                                            } else {
                                                let _ = ah2.emit("plugin-updated", &plugin_id);
                                            }
                                        }
                                    }
                                }
                                Err(error) => tracing::warn!("Unable to import agent-created plugins: {:?}", error),
                            }
                        }
                        // Audit log
                        let _ = AuditService::new().bob_event(
                            &db,
                            if done.success { "bob.session_completed" } else { "bob.session_failed" },
                            &done.session_id,
                            &done.conversation_id,
                        );
                        info!("Persisted Bob response for conversation {}", done.conversation_id);
                    }
                });
            }

            // Install the completion listener before accepting a first mobile prompt.
            if services::settings::SettingsService::new()
                .get(&app_handle.state::<db::Database>())
                .is_ok_and(|settings| settings.remote_control_enabled || settings.mcp_gateway_enabled)
            {
                let remote_app = app_handle.clone();
                tauri::async_runtime::spawn(async move {
                    let service = remote_app.state::<services::remote_control::RemoteControlService>();
                    if let Err(error) = service.start(remote_app.clone()).await {
                        tracing::warn!("Unable to start remote control: {error}");
                    }
                });
            }

            if let Err(error) = app_handle
                .state::<services::telegram::TelegramService>()
                .start(app_handle.clone())
            {
                tracing::warn!("Unable to start Telegram Remote: {error}");
            }
            commands::updater::start_updater_smoke_if_requested(app_handle.clone());
            info!("Bob Work initialized successfully");
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::mcp_apps::open_mcp_app,
            commands::mcp_apps::call_mcp_app,
            commands::mcp_apps::prepare_mcp_app_call,
            commands::mcp_apps::cancel_mcp_app_call,
            commands::mcp_apps::close_mcp_app,
            commands::bob::detect_bob,
            commands::bob::get_bob_auth_snapshot,
            commands::bob_auth::get_bob_connection_status,
            commands::bob_auth::connect_bob_native,
            commands::bob_auth::cancel_bob_native_login,
            commands::bob_auth::disconnect_bob_native,
            commands::bob::get_bob_capabilities,
            commands::bob::get_bob_profile,
            commands::bob::get_bob_modes,
            commands::bob::list_bob_slash_commands,
            commands::mode::list_mode_marketplace,
            commands::mode::install_bob_mode,
            commands::mode::uninstall_bob_mode,
            commands::mode::import_bob_mode_yaml,
            commands::bob::install_bob_shell,
            commands::bob::get_bob_installation_status,
            commands::bob::rollback_bob_shell,
            commands::bob::uninstall_bob_shell,
            commands::bob::set_session_secret,
            commands::bob::has_session_secret,
            commands::bob::clear_session_secret,
            commands::bob::send_message,
            commands::code_workbench::get_code_review_options,
            commands::code_workbench::run_code_review,
            commands::code_workbench::get_restore_targets,
            commands::code_workbench::preview_conversation_restore,
            commands::code_workbench::apply_conversation_restore,
            commands::bob::stop_task,
            commands::bob::set_bob_session_mode,
            commands::bob::answer_bob_acp_input,
            commands::ica::get_ica_status,
            commands::ica::get_ica_usage,
            commands::ica::list_ica_models,
            commands::ica::test_ica_prediction,
            commands::codegraph::get_codegraph_suggestion,
            // Project commands
            commands::project::get_projects,
            commands::project::get_project,
            commands::project::create_project,
            commands::project::update_project,
            commands::project::delete_project,
            commands::project::archive_project,
            // Conversation commands
            commands::conversation::get_conversations,
            commands::conversation::get_archived_conversations,
            commands::conversation::get_conversation,
            commands::conversation::create_conversation,
            commands::conversation::update_conversation,
            commands::conversation::delete_conversation,
            commands::conversation::get_messages,
            commands::conversation::add_message,
            commands::conversation::truncate_messages_from,
            commands::conversation::rewind_conversation_from_message,
            commands::conversation::import_conversations,
            commands::conversation::import_conversations_from_backup,
            commands::conversation::export_conversations,
            // Task commands
            commands::task::get_tasks,
            commands::task::get_task,
            commands::task::get_task_detail,
            commands::task::create_task,
            commands::task::update_task_state,
            commands::task::update_task_pinned,
            commands::task::cancel_task,
            // Plugin commands
            commands::plugin::get_plugins,
            commands::plugin::get_plugin,
            commands::plugin::get_plugin_package_path,
            commands::plugin::create_plugin,
            commands::plugin::update_plugin,
            commands::plugin::delete_plugin,
            commands::plugin::install_plugin,
            commands::plugin::uninstall_plugin,
            commands::plugin::toggle_plugin,
            commands::plugin::get_plugin_mcp_status,
            commands::plugin::get_plugin_skills,
            commands::plugin::test_plugin_mcp,
            commands::plugin::get_plugin_extension_status,
            commands::plugin::get_plugin_resource_status,
            commands::plugin::list_plugin_file_resources,
            commands::plugin::upload_plugin_file_resource,
            commands::plugin::delete_plugin_file_resource,
            commands::plugin::list_plugin_linked_databases,
            commands::plugin::link_plugin_database,
            commands::plugin::unlink_plugin_database,
            commands::plugin::validate_plugin,
            commands::plugin::export_plugin_zip,
            commands::plugin::import_plugin_zip,
            commands::pack::get_capability_packs,
            commands::pack::plan_capability_pack,
            commands::pack::plan_capability_pack_upgrade,
            commands::pack::install_capability_pack,
            commands::pack::upgrade_capability_pack,
            commands::pack::activate_capability_pack_mcp,
            commands::pack::deactivate_capability_pack_mcp,
            commands::pack::toggle_capability_pack,
            commands::pack::doctor_capability_pack,
            commands::pack::remove_capability_pack,
            commands::pack::inspect_capability_pack,
            commands::pack::get_capability_workflow_graph,
            commands::pack::run_capability_workflow,
            commands::pack::get_capability_workflow_run,
            commands::pack::resume_capability_workflow,
            commands::pack::cancel_capability_workflow,
            commands::preview::prepare_file_preview,
            commands::preview::read_html_preview,
            commands::preview::prepare_fitted_html_preview,
            commands::preview::open_external_html_preview,
            commands::preview::get_live_preview_revision,
            commands::preview::export_live_canvas_zip,
            commands::preview::allow_composer_attachments,
            commands::preview::read_clipboard_attachment_paths,
            commands::preview::write_clipboard_attachment_image,
            commands::preview::open_preview_resource,
            commands::preview::reveal_in_file_manager,
            // Approval commands
            commands::approval::get_pending_approvals,
            commands::approval::resolve_approval,
            #[cfg(feature = "e2e")]
            commands::approval::e2e_seed_approval,
            #[cfg(feature = "e2e")]
            commands::approval::e2e_fail_next_approval_resolve,
            // Artifact commands
            commands::artifact::get_artifacts,
            commands::artifact::get_artifact,
            commands::artifact::delete_artifact,
            commands::artifact::register_external_artifact,
            commands::artifact::open_artifact,
            // Settings commands
            commands::settings::get_settings,
            commands::settings::update_settings,
            commands::memory::get_memories,
            commands::memory::create_memory,
            commands::memory::forget_memory,
            commands::ssh::get_ssh_servers,
            commands::ssh::save_ssh_server,
            commands::ssh::delete_ssh_server,
            commands::ssh::test_ssh_server,
            commands::ssh::ssh_exec,
            commands::ssh::ssh_read,
            commands::ssh::ssh_write,
            commands::ssh::browse_ssh_directory,
            commands::ssh::sync_ssh_workspace,
            commands::ssh::start_ssh_terminal,
            commands::ssh::write_ssh_terminal,
            commands::ssh::stop_ssh_terminal,
            commands::remote_control::get_remote_control_status,
            commands::remote_control::restart_remote_control,
            commands::remote_control::get_telegram_remote_status,
            commands::remote_control::save_telegram_remote_token,
            commands::remote_control::set_telegram_remote_enabled,
            commands::remote_control::create_telegram_remote_pairing,
            commands::remote_control::disconnect_telegram_remote,
            commands::remote_control::set_telegram_remote_logo,
            commands::runtime::get_runtimes,
            commands::runtime::get_runtime_storage,
            commands::runtime::get_runtime_installation_plan,
            commands::runtime::install_external_runtime,
            commands::runtime::remove_external_runtime,
            commands::runtime::cancel_runtime_process,
            commands::runtime::cancel_runtime_operation,
            commands::rendering::route_diagram_spec,
            commands::rendering::route_visualization_spec,
            commands::rendering::get_renderer_capabilities,
            commands::qiskit::validate_quantum_circuit,
            commands::qiskit::analyze_quantum_circuit,
            commands::qiskit::transpile_quantum_circuit,
            commands::qiskit::simulate_quantum_circuit,
            commands::qiskit::simulate_quantum_circuit_with_visualization,
            commands::data_analytics::execute_data_analysis,
            // Search, skills, MCP, permissions and usage
            commands::workspace::search_workspace,
            commands::workspace::get_skills,
            commands::workspace::save_skill,
            commands::workspace::set_skill_enabled,
            commands::workspace::delete_skill,
            commands::workspace::install_builtin_integration,
            commands::workspace::install_builtin_skill,
            commands::integration::get_integration_statuses,
            commands::integration::get_oauth_client_config,
            commands::integration::set_oauth_client_config,
            commands::integration::start_integration_oauth,
            commands::integration::connect_integration_token,
            commands::integration::connect_integration_ssh,
            commands::integration::disconnect_integration,
            #[cfg(feature = "e2e")]
            commands::integration::e2e_connect_integration,
            #[cfg(feature = "e2e")]
            commands::integration::e2e_seed_oauth_token,
            commands::workspace::get_mcp_servers,
            commands::workspace::test_mcp_server,
            commands::workspace::save_mcp_server,
            commands::workspace::save_api_connection,
            commands::workspace::set_mcp_server_enabled,
            commands::workspace::delete_mcp_server,
            commands::db_connection::get_db_connections,
            commands::db_connection::save_db_connection,
            commands::db_connection::set_db_connection_enabled,
            commands::db_connection::delete_db_connection,
            commands::db_connection::test_db_connection,
            commands::workspace::get_permission_grants,
            commands::workspace::create_permission_grant,
            commands::workspace::revoke_permission_grant,
            commands::workspace::get_usage_status,
            commands::workspace::get_bobalytics,
            commands::workspace::export_bobalytics,
            // System commands
            commands::system::get_app_info,
            commands::system::open_data_dir,
            commands::system::create_database_backup,
            commands::system::list_database_backups,
            commands::system::restore_database_backup,
            commands::system::export_database_backup,
            commands::system::purge_app_cache,
            commands::system::open_macos_privacy_pane,
            commands::system::get_voice_dictation_availability,
            commands::system::microphone_authorization_state,
            commands::system::speech_recognition_authorization_state,
            commands::system::request_microphone_permission,
            commands::system::request_voice_dictation_permission,
            commands::native_audio_recording::start_native_audio_recording,
            commands::native_audio_recording::stop_native_audio_recording,
            commands::native_audio_recording::native_audio_recording_level,
            commands::system::notification_authorization_state,
            commands::system::request_notification_authorization,
            commands::system::list_app_notifications,
            commands::system::take_pending_notification_open,
            commands::system::request_accessibility_permission,
            commands::system::request_chrome_automation_permission,
            commands::system::get_chrome_control_status,
            commands::system::get_computer_use_status,
            commands::system::get_orca_cli_status,
            commands::system::export_diagnostics,
            commands::updater::check_for_updates,
            commands::updater::install_available_update,
            #[cfg(feature = "e2e")]
            commands::system::e2e_ack_macos_automation,
            // Schedule commands
            commands::watchers::get_watchers,
            commands::moves::get_moves,
            commands::moves::ensure_moves_chat,
            commands::moves::save_moves_settings,
            commands::moves::save_move_goal,
            commands::moves::delete_move_goal,
            commands::moves::review_move,
            commands::moves::scan_moves,
            commands::moves::start_move,
            commands::watchers::get_watcher_status,
            commands::watchers::create_watcher,
            commands::watchers::duplicate_watcher,
            commands::watchers::update_watcher,
            commands::watchers::set_watcher_state,
            commands::watchers::delete_watcher,
            commands::watchers::get_watcher_runs,
            commands::watchers::test_watcher,
            commands::schedule::get_schedules,
            commands::schedule::create_schedule,
            commands::schedule::update_schedule,
            commands::schedule::update_schedule_state,
            commands::schedule::delete_schedule,
            commands::schedule::get_schedule_logs,
            commands::schedule::get_schedule_runs,
            commands::schedule::run_schedule_now,
            // Artifact generation commands
            commands::artifact_gen::generate_artifact,
            commands::document::convert_document,
            commands::artifact_gen::get_artifacts_list,
            commands::designer::create_designer_preview,
        ])
        .build(tauri::generate_context!())
        .expect("Error while building Bob Work")
        .run(|app, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                services::mcp_gateway::McpGatewayService::shutdown();
            }
            #[cfg(target_os = "macos")]
            if matches!(event, tauri::RunEvent::Reopen { .. }) {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            }
        });
}

fn refresh_startup_integrations(app_handle: tauri::AppHandle, data_dir: std::path::PathBuf) {
    let started = std::time::Instant::now();
    let db = app_handle.state::<db::Database>();

    match app_handle
        .state::<services::runtime_manager::RuntimeManager>()
        .seed_registry(&db)
    {
        Ok(()) => info!(
            elapsed_ms = started.elapsed().as_millis(),
            "Runtime registry seeded"
        ),
        Err(error) => tracing::warn!("Unable to seed Runtime Architecture V2 registry: {error:?}"),
    }

    let plugin_service = services::plugin::PluginService::new();
    if let Err(error) = plugin_service.ensure_builtin_plugins(&db) {
        tracing::warn!("Unable to refresh built-in document plugins: {:?}", error);
    }
    for skill_id in [
        "meeting-minutes",
        "skill-creator",
        "plugin-creator",
        "agent-review",
        "computer-use",
        "orca-cli",
        "orchestration",
        "capability-router",
        "image-annotate",
        "watchers",
    ] {
        if let Err(error) =
            services::workspace::WorkspaceService::new().install_builtin_skill(skill_id)
        {
            tracing::warn!("Unable to install built-in skill {skill_id}: {:?}", error);
        }
    }
    if let Err(error) =
        services::workspace::WorkspaceService::new().ensure_first_party_agent_skills()
    {
        tracing::warn!("Unable to mark first-party Orca agent skills as built-in: {error:?}");
    }
    let backup_dir = data_dir.join("backups");
    let should_backup = match db::Database::list_backups(&backup_dir) {
        Ok(backups) => {
            let latest = backups
                .into_iter()
                .find(|backup| backup.name.starts_with("bob-work-automatic-"));
            match latest {
                Some(backup) => {
                    match std::fs::metadata(&backup.path).and_then(|meta| meta.modified()) {
                        Ok(modified) => std::time::SystemTime::now()
                            .duration_since(modified)
                            .map(|age| age > std::time::Duration::from_secs(24 * 60 * 60))
                            .unwrap_or(true),
                        Err(_) => true,
                    }
                }
                None => true,
            }
        }
        Err(_) => true,
    };
    if should_backup {
        if let Err(error) = db.create_backup(&backup_dir, true) {
            tracing::warn!("Unable to create automatic database backup: {error}");
        }
    } else {
        tracing::debug!("Skipping automatic database backup (fresh backup already present)");
    }
    // Keep a single automatic backup (replace, do not stack). Manual backups are untouched.
    if let Err(error) = db::Database::prune_backups(&backup_dir, 1) {
        tracing::warn!("Unable to prune automatic database backups: {error}");
    }

    let bob_service = app_handle.state::<services::bob::BobService>();
    if bob_service.get_binary_path().is_none() {
        let _ = bob_service.detect();
    }

    // Agno/custom models also use built-in MCPs (and their MCP Apps) without
    // an installed Bob Shell, so refresh the bundles they point to.
    if services::chrome_mcp::ChromeMcpService::new().is_configured() {
        if let Err(error) = services::chrome_mcp::ChromeMcpService::ensure_bundle() {
            tracing::warn!("Unable to refresh Chrome MCP App: {error:?}");
        }
    }
    if services::workspace::WorkspaceService::new()
        .list_mcp_servers()
        .iter()
        .any(|server| server.name == services::map_mcp::MAP_MCP_NAME)
    {
        if let Err(error) = services::map_mcp::MapMcpService::ensure_bundle() {
            tracing::warn!("Unable to refresh Maps MCP App: {error:?}");
        }
    }

    if let Some(bob_path) = bob_service.get_binary_path() {
        if let Err(error) = services::codegraph_mcp::CodeGraphMcpService.sync(&bob_path) {
            tracing::warn!("Unable to sync built-in CodeGraph MCP tools: {error:?}");
        }
        if let Err(error) = services::map_mcp::MapMcpService.sync(&bob_path) {
            tracing::warn!("Unable to sync built-in map MCP tools: {error:?}");
        }
        let ssh_service = services::ssh::SshService::new(&data_dir);
        if !ssh_service.list().is_empty() {
            if let Err(error) = ssh_service.sync_mcp(&bob_path) {
                tracing::warn!("Unable to sync built-in SSH MCP tools: {error:?}");
            }
        }
        if let Err(error) = plugin_service.sync_installed_office_mcps(
            &db,
            &bob_path,
            &app_handle.state::<services::runtime_manager::RuntimeManager>(),
        ) {
            tracing::warn!("Unable to sync built-in Office MCP tools: {error:?}");
        }
        if let Ok(settings) = services::settings::SettingsService::new().get(&db) {
            if let Err(error) = services::map_mcp::MapMcpService.sync_location(
                settings.location_enabled,
                settings.current_latitude,
                settings.current_longitude,
                settings.current_location_updated_at.as_deref(),
            ) {
                tracing::warn!("Unable to sync current location for map tools: {error:?}");
            }
            if settings.chrome_control_enabled {
                if let Err(error) =
                    services::chrome_mcp::ChromeMcpService::new().sync(&bob_path, true)
                {
                    tracing::warn!("Unable to sync built-in Chrome MCP tools: {error:?}");
                }
            }
            if settings.computer_use_enabled
                || services::computer_use_mcp::ComputerUseMcpService::new().is_configured()
            {
                if let Err(error) =
                    services::computer_use_mcp::ComputerUseMcpService::ensure_bundle()
                {
                    tracing::warn!("Unable to refresh Computer Use MCP script: {error:?}");
                }
            }
            if settings.computer_use_enabled {
                if let Err(error) =
                    services::computer_use_mcp::ComputerUseMcpService::new().sync(&bob_path, true)
                {
                    tracing::warn!("Unable to sync built-in Computer Use MCP tools: {error:?}");
                }
            }
        }
        if let Err(error) = services::integration_mcp::IntegrationMcpService::new()
            .sync_all_connected(&bob_path, &app_handle.state::<services::bob::BobService>())
        {
            tracing::warn!("Unable to sync integration MCP connectors: {error:?}");
        }

        let workspace = services::workspace::WorkspaceService::new();
        let existing: std::collections::HashSet<String> = workspace
            .list_skills(None)
            .into_iter()
            .map(|skill| skill.slug)
            .collect();
        for (integration_id, slug) in [
            ("github", "bob-work-github"),
            ("slack", "bob-work-slack"),
            ("monday", "bob-work-monday"),
            ("outlook-mail", "bob-work-outlook-mail"),
            ("outlook-calendar", "bob-work-outlook-calendar"),
            ("teams", "bob-work-teams"),
            ("onedrive", "bob-work-onedrive"),
        ] {
            if existing.contains(slug) {
                if let Err(error) = workspace.install_builtin_integration(integration_id) {
                    tracing::debug!("Unable to refresh builtin skill {slug}: {error:?}");
                }
            }
        }
    }

    if let Err(error) = plugin_service.sync_agentic_bundles(&db) {
        tracing::warn!("Unable to import Bob-created plugin bundles: {error:?}");
    }
    let runtime_manager = app_handle.state::<services::runtime_manager::RuntimeManager>();
    match plugin_service.get_all(&db) {
        Ok(plugins) => {
            for plugin in &plugins {
                if let Err(error) =
                    runtime_manager.register_plugin_requirements(&db, &plugin.id, &plugin.manifest)
                {
                    tracing::warn!(
                        "Unable to register runtime requirements for {}: {error:?}",
                        plugin.id
                    );
                }
            }
            // Notify the UI that background plugin ensure finished so Composer
            // can refresh without blocking startup on get_plugins.
            use tauri::Emitter;
            let _ = app_handle.emit("plugins-refreshed", plugins.len());
        }
        Err(error) => tracing::warn!("Unable to enumerate plugins for runtime registry: {error:?}"),
    }
    info!(
        elapsed_ms = started.elapsed().as_millis(),
        "Background startup refresh completed"
    );
}
