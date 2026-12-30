//! Native Telegram locations plus complete, downloadable map/route data.
//! Maps are recognized only in persisted tool results, never model prose.
use super::*;
fn valid_point(value: &Value) -> bool {
    value["lat"]
        .as_f64()
        .is_some_and(|v| v.is_finite() && (-90.0..=90.0).contains(&v))
        && value["lon"]
            .as_f64()
            .is_some_and(|v| v.is_finite() && (-180.0..=180.0).contains(&v))
}
fn clean(value: &Value) -> Option<Value> {
    if value["kind"] != "bob-map" || value["schemaVersion"] != 1 {
        return None;
    }
    let markers=items(value,"markers").into_iter().filter(valid_point).map(|v|{
        json!({"id":v["id"],"label":v["label"],"description":v["description"],"kind":v["kind"],"category":v["category"],"lat":v["lat"],"lon":v["lon"]})
    }).collect::<Vec<_>>();
    if markers.is_empty() {
        return None;
    }
    let route = &value["route"];
    let coordinates = items(route, "coordinates")
        .into_iter()
        .filter(valid_point)
        .map(|p| json!({"lat":p["lat"],"lon":p["lon"]}))
        .collect::<Vec<_>>();
    let steps=items(route,"steps").into_iter().map(|s|json!({"instruction":s["instruction"],"distanceMeters":s["distanceMeters"],"durationSeconds":s["durationSeconds"]})).collect::<Vec<_>>();
    Some(
        json!({"schemaVersion":1,"kind":"bob-map","title":value["title"],"markers":markers,"attribution":value["attribution"],
        "route":if coordinates.is_empty(){Value::Null}else{json!({"coordinates":coordinates,"distanceMeters":route["distanceMeters"],"durationSeconds":route["durationSeconds"],"mode":route["mode"],"steps":steps})}}),
    )
}
fn find(value: &Value, depth: usize) -> Option<Value> {
    if depth > 16 {
        return None;
    }
    if let Some(text) = value.as_str() {
        if text.len() > 1_000_000 || !text.contains("bob-map") {
            return None;
        }
        return serde_json::from_str::<Value>(text)
            .ok()
            .and_then(|v| find(&v, depth + 1));
    }
    if let Some(map) = clean(value) {
        return Some(map);
    }
    for key in [
        "payload",
        "structuredContent",
        "result",
        "output",
        "data",
        "value",
        "text",
    ] {
        if let Some(v) = value.get(key) {
            if let Some(map) = find(v, depth + 1) {
                return Some(map);
            }
        }
    }
    for item in items(value, "content") {
        if let Some(map) = find(&item, depth + 1) {
            return Some(map);
        }
    }
    None
}
pub(super) fn specs(tools: &Value) -> Vec<Value> {
    let mut out = vec![];
    for tool in tools.as_array().into_iter().flatten() {
        if let Some(map) = find(tool, 0) {
            if !out.contains(&map) {
                out.push(map);
            }
        }
    }
    out
}
pub(super) async fn show(
    app: &tauri::AppHandle,
    api: &TelegramApi,
    p: &Pair,
    s: &mut Session,
    message: &str,
    index: usize,
    offset: usize,
) -> AppResult<()> {
    let raw: String = app.state::<Database>().connection().query_row(
        "SELECT tools_used FROM messages WHERE id=?1",
        [message],
        |r| r.get(0),
    )?;
    let tools: Value = serde_json::from_str(&raw)?;
    let values = specs(&tools);
    let map = values.get(index).ok_or_else(auth::invalid)?;
    let markers = items(map, "markers");
    let mut rows = vec![];
    let mut text = format!("**{}**\n", map["title"].as_str().unwrap_or("Carte"));
    if offset == usize::MAX {
        for (i, step) in items(&map["route"], "steps").iter().enumerate() {
            text.push_str(&format!(
                "\n{}. {} · {} m",
                i + 1,
                step["instruction"].as_str().unwrap_or(""),
                step["distanceMeters"]
            ));
        }
    } else {
        for (i, marker) in markers.iter().enumerate().skip(offset).take(10) {
            text.push_str(&format!(
                "\n{}. {}\n{}, {}\nhttps://www.openstreetmap.org/?mlat={}&mlon={}#map=16/{}/{}\n",
                i + 1,
                marker["label"].as_str().unwrap_or("Lieu"),
                marker["lat"],
                marker["lon"],
                marker["lat"],
                marker["lon"],
                marker["lat"],
                marker["lon"]
            ));
        }
        if !map["route"].is_null() {
            text.push_str(&format!(
                "\nItinéraire · {} m · {} s · {}",
                map["route"]["distanceMeters"],
                map["route"]["durationSeconds"],
                map["route"]["mode"].as_str().unwrap_or("")
            ));
        }
        if !items(&map["route"], "steps").is_empty() {
            rows.push(vec![s.button(
                p,
                "Étapes de l’itinéraire",
                Action::MapPage(message.into(), index, usize::MAX),
            )]);
        }
        if offset > 0 {
            rows.push(vec![s.button(
                p,
                "← Lieux précédents",
                Action::MapPage(message.into(), index, offset.saturating_sub(10)),
            )]);
        }
        if offset + 10 < markers.len() {
            rows.push(vec![s.button(
                p,
                "Lieux suivants →",
                Action::MapPage(message.into(), index, offset + 10),
            )]);
        }
    }
    text.push_str(&format!(
        "\n{}",
        map["attribution"]
            .as_str()
            .unwrap_or("© OpenStreetMap contributors")
    ));
    if index > 0 {
        rows.push(vec![s.button(
            p,
            "← Carte précédente",
            Action::MapPage(message.into(), index - 1, 0),
        )]);
    }
    if index + 1 < values.len() {
        rows.push(vec![s.button(
            p,
            "Carte suivante →",
            Action::MapPage(message.into(), index + 1, 0),
        )]);
    }
    if offset == 0 {
        let map_owned = map.clone();
        let png = tauri::async_runtime::spawn_blocking(move || {
            crate::services::map_snapshot::render_png(&map_owned)
        })
        .await
        .ok()
        .and_then(Result::ok);
        let sent_photo = if let Some(bytes) = png.filter(|b| !b.is_empty() && b.len() < 9 * 1024 * 1024)
        {
            api.document(p.chat, bytes, "carte.png", "image/png", true)
                .await?;
            true
        } else {
            false
        };
        // Avoid a second map-looking message when the OSM snapshot already arrived.
        if !sent_photo {
            let first = &markers[0];
            let _ = api
                .call(
                    "sendLocation",
                    json!({"chat_id":p.chat,"latitude":first["lat"],"longitude":first["lon"]}),
                )
                .await;
        }
    }
    api.say(p.chat, &text, keyboard(rows)).await?;
    if offset == 0 {
        api.document(
            p.chat,
            serde_json::to_vec_pretty(map)?,
            "carte-et-itineraire.json",
            "application/json",
            false,
        )
        .await?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn map_results_keep_every_point_route_and_instruction_without_auth_fields() {
        let map = json!({"kind":"bob-map","schemaVersion":1,"title":"Trajet","markers":[{"id":"a","label":"A","lat":48.0,"lon":2.0},{"id":"bad","lat":999,"lon":0}],"token":"secret","route":{"coordinates":[{"lat":48,"lon":2},{"lat":49,"lon":3}],"distanceMeters":100,"durationSeconds":50,"mode":"walking","steps":[{"instruction":"Tourner","distanceMeters":20}],"token":"secret"}});
        let tools = json!([{"result":{"content":[{"text":map.to_string()}]}},{"result":{"structuredContent":map}}]);
        let maps = specs(&tools);
        assert_eq!(maps.len(), 1);
        assert_eq!(items(&maps[0], "markers").len(), 1);
        assert_eq!(items(&maps[0]["route"], "coordinates").len(), 2);
        assert_eq!(maps[0]["route"]["steps"][0]["instruction"], "Tourner");
        assert!(!maps[0].to_string().contains("secret"));
    }
}
