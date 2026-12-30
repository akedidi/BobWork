//! Native adaptation of host-issued MCP Apps. Telegram never executes their HTML.
//! Maps become one primary inline photo (OSM tile snapshot); a native location pin
//! is only used as fallback when the snapshot fails. Other apps get a readable
//! summary, optional images, and refresh/download.
//! Automatic delivery previews at most the latest map app so agent retries
//! (wrong geocode then correction) do not flood the chat with every intermediate map.
use super::*;
use crate::services::mcp_apps::{self, McpAppsService};

fn references(tools: &Value) -> Vec<Value> {
    let mut refs = vec![];
    for activity in tools.as_array().into_iter().flatten() {
        if activity["eventType"] != "tool_finished" {
            continue;
        }
        let r = &activity["payload"]["mcpApp"];
        if r["id"].as_str().is_some()
            && r["title"].as_str().is_some()
            && r["server"].as_str().is_some()
            && !refs.contains(r)
        {
            refs.push(r.clone());
        }
    }
    refs
}
pub(super) fn buttons(s: &mut Session, p: &Pair, tools: &Value) -> Vec<Vec<Value>> {
    references(tools)
        .into_iter()
        .take(8)
        .map(|r| {
            vec![s.button(
                p,
                &format!(
                    "App · {}",
                    presentation::compact(r["title"].as_str().unwrap_or("Résultat"), 45)
                ),
                Action::McpApp(r["id"].as_str().unwrap().into(), "show".into()),
            )]
        })
        .collect()
}
pub(super) fn has_apps(tools: &Value) -> bool {
    !references(tools).is_empty()
}
fn description(snapshot: &Value) -> String {
    let mut text = format!("**{}**", snapshot["title"].as_str().unwrap_or("App"));
    let maps = maps::specs(&json!([{"result":snapshot["result"]}]));
    if let Some(map) = maps.first() {
        text.push_str(&format!(
            "\n\n**{}**",
            map["title"].as_str().unwrap_or("Carte")
        ));
        let markers = items(map, "markers");
        for (i, p) in markers.iter().take(10).enumerate() {
            text.push_str(&format!(
                "\n\n{}. {}\nhttps://www.openstreetmap.org/?mlat={}&mlon={}#map=16/{}/{}",
                i + 1,
                p["label"].as_str().unwrap_or("Lieu"),
                p["lat"],
                p["lon"],
                p["lat"],
                p["lon"]
            ));
        }
        if markers.len() > 10 {
            text.push_str(&format!(
                "\n\n{} autres lieux dans les données téléchargeables.",
                markers.len() - 10
            ));
        }
        if !map["route"].is_null() {
            text.push_str(&format!(
                "\n\nItinéraire · {:.1} km · {:.0} min",
                map["route"]["distanceMeters"].as_f64().unwrap_or(0.0) / 1000.0,
                map["route"]["durationSeconds"].as_f64().unwrap_or(0.0) / 60.0
            ));
            for step in items(&map["route"], "steps").iter().take(12) {
                text.push_str(&format!(
                    "\n• {}",
                    step["instruction"].as_str().unwrap_or("Continuer")
                ));
            }
        }
        text.push_str("\n\n© OpenStreetMap contributors");
    } else if let Some(tabs) = chrome_tabs(snapshot) {
        text.push_str(&format!("\n\n{} onglet(s) Chrome", tabs.len()));
        for (i, tab) in tabs.iter().take(12).enumerate() {
            let title = tab["title"]
                .as_str()
                .or(tab["name"].as_str())
                .unwrap_or("Onglet");
            let url = tab["url"].as_str().unwrap_or("");
            text.push_str(&format!(
                "\n\n{}. {}",
                i + 1,
                presentation::compact(title, 80)
            ));
            if !url.is_empty() {
                text.push_str(&format!("\n{}", presentation::compact(url, 120)));
            }
        }
        if tabs.len() > 12 {
            text.push_str(&format!(
                "\n\n{} autres onglets dans les données téléchargeables.",
                tabs.len() - 12
            ));
        }
    } else {
        let mut readable = false;
        for block in items(&snapshot["result"], "content") {
            if block["type"] == "text" {
                if let Some(value) = block["text"].as_str() {
                    if serde_json::from_str::<Value>(value)
                        .is_ok_and(|v| v.is_object() || v.is_array())
                    {
                        continue;
                    }
                    text.push_str(&format!("\n\n{}", presentation::compact(value, 2400)));
                    readable = true;
                }
            }
        }
        if !readable {
            if let Some(data) = snapshot["result"]["structuredContent"].as_object() {
                for (key, value) in data.iter().take(12) {
                    let summary = if let Some(s) = value.as_str() {
                        presentation::compact(s, 200)
                    } else if let Some(a) = value.as_array() {
                        format!("{} éléments", a.len())
                    } else if value.is_object() {
                        "Détails disponibles au téléchargement".into()
                    } else {
                        value.to_string()
                    };
                    text.push_str(&format!("\n• {key} : {summary}"));
                }
            }
        }
    }
    text.push_str(
        "\n\nTelegram affiche un aperçu natif (photo / résumé / boutons). L’app HTML interactive reste dans Bob Work. « Actualiser » relance la même lecture ; pour une nouvelle recherche, demandez-la ici.",
    );
    text
}
fn chrome_tabs(snapshot: &Value) -> Option<Vec<Value>> {
    let structured = &snapshot["result"]["structuredContent"];
    for key in ["tabs", "windows", "items"] {
        if let Some(arr) = structured.get(key).and_then(Value::as_array) {
            if !arr.is_empty()
                && arr.iter().any(|t| t.get("url").is_some() || t.get("title").is_some())
            {
                return Some(arr.clone());
            }
        }
    }
    if let Some(arr) = structured.as_array() {
        if arr
            .iter()
            .any(|t| t.get("url").is_some() || t.get("title").is_some())
        {
            return Some(arr.clone());
        }
    }
    None
}
fn snapshot_is_map(snapshot: &Value) -> bool {
    !maps::specs(&json!([{"result": snapshot["result"]}])).is_empty()
}

/// Auto-delivery media targets: keep non-map apps, but only the latest map.
/// Agent retries of map_route must not each become a Telegram photo.
fn select_auto_media(snapshots: &[Value]) -> Vec<Value> {
    let mut last_map: Option<Value> = None;
    let mut others = Vec::new();
    for snapshot in snapshots {
        if snapshot_is_map(snapshot) {
            last_map = Some(snapshot.clone());
        } else {
            others.push(snapshot.clone());
        }
    }
    let mut out = others;
    if let Some(map) = last_map {
        out.push(map);
    }
    out.into_iter().take(4).collect()
}

async fn send_map_photo(api: &TelegramApi, p: &Pair, map: &Value) -> AppResult<()> {
    let handle = map.clone();
    let png = tauri::async_runtime::spawn_blocking(move || {
        crate::services::map_snapshot::render_png(&handle)
    })
    .await
    .map_err(|_| AppError::Io("Rendu carte interrompu".into()))?;
    let sent_photo = match png {
        Ok(bytes) if !bytes.is_empty() && bytes.len() < 9 * 1024 * 1024 => {
            api.document(p.chat, bytes, "carte.png", "image/png", true)
                .await?;
            true
        }
        Ok(_) | Err(_) => false,
    };
    // One primary map visual: PNG snapshot when available. Native location
    // looks like a second map in Telegram, so keep it only as fallback.
    if !sent_photo {
        if let Some(point) = items(map, "markers").first() {
            let _ = api
                .call(
                    "sendLocation",
                    json!({"chat_id":p.chat,"latitude":point["lat"],"longitude":point["lon"]}),
                )
                .await;
        }
    }
    Ok(())
}
async fn media(api: &TelegramApi, p: &Pair, snapshot: &Value) -> AppResult<()> {
    for block in items(&snapshot["result"], "content").into_iter().take(8) {
        if block["type"] == "image" {
            let mime = block["mimeType"].as_str().unwrap_or("");
            if matches!(mime, "image/png" | "image/jpeg" | "image/webp") {
                if let Some(raw) = block["data"]
                    .as_str()
                    .filter(|s| s.len() < 12 * 1024 * 1024)
                {
                    if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(raw) {
                        api.document(p.chat, bytes, "app-image.png", mime, true)
                            .await?;
                    }
                }
            }
        }
    }
    let map_specs = maps::specs(&json!([{"result":snapshot["result"]}]));
    if let Some(map) = map_specs.first() {
        send_map_photo(api, p, map).await?;
    }
    Ok(())
}
pub(super) async fn preview(
    app: &tauri::AppHandle,
    api: &TelegramApi,
    p: &Pair,
    tools: &Value,
) -> AppResult<()> {
    let mut snapshots = Vec::new();
    for r in references(tools).iter().take(4) {
        let handle = app.clone();
        let id = r["id"].as_str().unwrap().to_string();
        let snapshot = tauri::async_runtime::spawn_blocking(move || {
            mcp_apps::native_snapshot(&handle.state::<Database>(), &id)
        })
        .await;
        if let Ok(Ok(snapshot)) = snapshot {
            snapshots.push(snapshot);
        }
    }
    for snapshot in select_auto_media(&snapshots) {
        media(api, p, &snapshot).await?;
    }
    Ok(())
}
pub(super) async fn show(
    app: &tauri::AppHandle,
    api: &TelegramApi,
    p: &Pair,
    s: &mut Session,
    id: &str,
    operation: &str,
) -> AppResult<()> {
    let id_owned = id.to_owned();
    let handle = app.clone();
    let refresh = operation == "refresh";
    let snapshot = tauri::async_runtime::spawn_blocking(move || {
        let db = handle.state::<Database>();
        if refresh {
            handle
                .state::<McpAppsService>()
                .native_refresh(&db, &id_owned)
        } else {
            mcp_apps::native_snapshot(&db, &id_owned)
        }
    })
    .await
    .map_err(|_| AppError::Io("Lecture de l’app interrompue".into()))??;
    if operation == "data" {
        api.document(
            p.chat,
            serde_json::to_vec_pretty(&snapshot["result"])?,
            "app-resultat.json",
            "application/json",
            false,
        )
        .await?;
        return Ok(());
    }
    let mut rows = Vec::new();
    if snapshot["refreshable"] == true {
        rows.push(vec![s.button(
            p,
            "Actualiser l’aperçu",
            Action::McpApp(id.into(), "refresh".into()),
        )]);
    }
    rows.push(vec![s.button(
        p,
        "Télécharger les données",
        Action::McpApp(id.into(), "data".into()),
    )]);
    rows.push(vec![s.button(
        p,
        "⌂ Accueil",
        Action::Menu("accueil".into()),
    )]);
    // Photo first when we have a map — richer than text-only dump.
    media(api, p, &snapshot).await?;
    api.say(p.chat, &description(&snapshot), keyboard(rows))
        .await?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn references_require_completed_host_activity() {
        let r = json!({"id":"host-id","title":"Carte","server":"Maps"});
        let tools = json!([{"eventType":"tool_started","payload":{"mcpApp":r}},
        {"eventType":"tool_finished","payload":{"result":{"mcpApp":r}}},
        {"eventType":"tool_finished","payload":{"mcpApp":r}},
        {"eventType":"tool_finished","payload":{"mcpApp":r}}]);
        assert_eq!(references(&tools), vec![r]);
    }
    #[test]
    fn native_description_keeps_text_and_explains_interactions() {
        let s = json!({"title":"Chart","server":"test","result":{"content":[{"type":"text","text":"Revenue +20%"}],"structuredContent":{"revenue":120}}});
        let text = description(&s);
        assert!(text.contains("Revenue +20%"));
        assert!(text.contains("Bob Work"));
        assert!(text.contains("aperçu natif"));
    }
}

#[cfg(test)]
mod map_adaptation_tests {
    use super::*;
    #[test]
    fn maps_are_readable_without_raw_protocol_json() {
        let map = json!({"kind":"bob-map","schemaVersion":1,"title":"Louvre","markers":[{"label":"Musée du Louvre","lat":48.86,"lon":2.34}]});
        let snapshot = json!({"title":"Cartes et itinéraires","result":{"structuredContent":map,"content":[{"type":"text","text":map.to_string()}]}});
        let text = description(&snapshot);
        assert!(text.contains("Musée du Louvre"));
        assert!(text.contains("openstreetmap.org"));
        assert!(!text.contains("schemaVersion"));
        assert!(!text.contains("structuredContent"));
        assert!(text.contains("aperçu natif"));
    }

    #[test]
    fn chrome_tabs_are_listed_without_opaque_json() {
        let snapshot = json!({"title":"Onglets Chrome","result":{"structuredContent":{"tabs":[{"title":"IBM","url":"https://www.ibm.com"},{"title":"Docs","url":"https://example.com/docs"}]}}});
        let text = description(&snapshot);
        assert!(text.contains("2 onglet"));
        assert!(text.contains("IBM"));
        assert!(text.contains("ibm.com"));
        assert!(!text.contains("structuredContent"));
    }

    #[test]
    fn auto_preview_keeps_only_latest_map_after_route_retry() {
        let wrong = json!({
            "title":"Cartes et itinéraires",
            "id":"4c1ddece",
            "result":{"structuredContent":{
                "kind":"bob-map","schemaVersion":1,"title":"Tour Eiffel → Louvres",
                "markers":[{"label":"Tour Eiffel","lat":48.86,"lon":2.29},{"label":"Louvres","lat":49.04,"lon":2.57}]
            }}
        });
        let correct = json!({
            "title":"Cartes et itinéraires",
            "id":"0312412d",
            "result":{"structuredContent":{
                "kind":"bob-map","schemaVersion":1,"title":"Tour Eiffel → Musée du Louvre",
                "markers":[{"label":"Tour Eiffel","lat":48.86,"lon":2.29},{"label":"Louvre","lat":48.86,"lon":2.34}]
            }}
        });
        let chart = json!({
            "title":"Chart",
            "id":"chart-1",
            "result":{"content":[{"type":"text","text":"Revenue +20%"}]}
        });
        let selected = select_auto_media(&[wrong, correct.clone(), chart.clone()]);
        assert_eq!(selected.len(), 2);
        assert_eq!(selected[0]["id"], "chart-1");
        assert_eq!(selected[1]["id"], "0312412d");
        assert!(snapshot_is_map(&selected[1]));
        assert!(!snapshot_is_map(&selected[0]));
    }
}
