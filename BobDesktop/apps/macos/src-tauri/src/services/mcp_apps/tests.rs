use super::*;
use crate::services::mcp_gateway::{model_visible, ui_capabilities};

const MIME: &str = "text/html;profile=mcp-app";

fn instance() -> AppInstance {
    AppInstance {
        id: "test".into(),
        server: "test".into(),
        tool: json!({"name":"list_tabs"}),
        resource_uri: "ui://test/tabs".into(),
        arguments: json!({}),
        result: json!({"content":[]}),
        chrome_intent: false,
        model_context: Value::Null,
    }
}
fn tool() -> Value {
    json!({"name":"list_tabs","annotations":{"readOnlyHint":true},"_meta":{"ui":{"resourceUri":"ui://test/tabs"}}})
}

#[test]
fn metadata_supports_standard_legacy_and_visibility() {
    assert_eq!(ui_resource_uri(&tool()), Some("ui://test/tabs"));
    assert_eq!(
        ui_resource_uri(&json!({"_meta":{"ui/resourceUri":"ui://legacy/app"}})),
        Some("ui://legacy/app")
    );
    assert_eq!(
        ui_resource_uri(&json!({"_meta":{"ui":{"resourceUri":"https://bad.test"}}})),
        None
    );
    let hidden = json!({"_meta":{"ui":{"visibility":["app"]}}});
    assert!(!model_visible(&hidden));
    assert!(app_visible(&hidden));
    assert!(!app_visible(
        &json!({"_meta":{"ui":{"visibility":["model"]}}})
    ));
    assert_eq!(
        ui_capabilities()["extensions"]["io.modelcontextprotocol/ui"]["mimeTypes"][0],
        MIME
    );
}

#[test]
fn refresh_cannot_change_tool_arguments_or_visibility() {
    let i = instance();
    let t = tool();
    let params = json!({"name":"list_tabs","arguments":{}});
    assert!(authorize_refresh(&i, &t, &params).is_ok());
    for bad in [
        json!({"name":"delete_tabs","arguments":{}}),
        json!({"name":"list_tabs","arguments":{"execute":true}}),
    ] {
        assert!(authorize_refresh(&i, &t, &bad).is_err());
    }
    for change in [
        json!({"annotations":{}}),
        json!({"_meta":{"ui":{"resourceUri":"ui://different"}}}),
        json!({"_meta":{"ui":{"resourceUri":"ui://test/tabs","visibility":["model"]}}}),
    ] {
        let mut changed = t.clone();
        for (key, value) in change.as_object().unwrap() {
            changed[key] = value.clone();
        }
        assert!(authorize_refresh(&i, &changed, &params).is_err());
    }
    let mut deceptive = tool();
    deceptive["name"] = json!("get_and_delete_tabs");
    let mut i = instance();
    i.tool = deceptive.clone();
    assert!(authorize_refresh(
        &i,
        &deceptive,
        &json!({"name":"get_and_delete_tabs","arguments":{}})
    )
    .is_err());
}

#[test]
fn chrome_refresh_cannot_inherit_stale_host_consent() {
    let mut instance = instance();
    instance.server = crate::services::chrome_mcp::CHROME_MCP_NAME.into();
    assert_eq!(environment(&instance)["BOB_WORK_ALLOW_VISIBLE_CHROME"], "0");
    assert!(authorize_refresh(
        &instance,
        &tool(),
        &json!({"name":"list_tabs","arguments":{}})
    )
    .is_err());
    instance.chrome_intent = true;
    assert_eq!(environment(&instance)["BOB_WORK_ALLOW_VISIBLE_CHROME"], "1");
    assert!(authorize_refresh(
        &instance,
        &tool(),
        &json!({"name":"list_tabs","arguments":{}})
    )
    .is_ok());
}

#[test]
fn csp_is_restrictive_and_cannot_be_injected() {
    let empty = content_security_policy(&json!({}));
    for required in [
        "default-src 'none'",
        "connect-src 'none'",
        "object-src 'none'",
        "base-uri 'none'",
        "form-action 'none'",
        "worker-src 'none'",
    ] {
        assert!(empty.contains(required));
    }
    let ui = json!({"csp":{"connectDomains":["https://api.example.com","https://api.example.com; script-src *","http://localhost:9000","https://127.0.0.1","https://[::1]","https://user:password@example.com","https://good.test/path","https://local.local","https://example.com/?bad=1"],"frameDomains":["https://evil.test"]}});
    assert_eq!(
        origins(&ui, "connectDomains"),
        vec!["https://api.example.com"]
    );
    assert_eq!(approved_csp(&ui)["frameDomains"], json!([]));
    assert!(!content_security_policy(&ui).contains("evil.test"));
}

#[test]
fn resource_mime_uri_encoding_and_size_are_enforced() {
    let response = json!({"contents":[{"uri":"ui://a","mimeType":MIME,"text":"<p>App</p>","_meta":{"ui":{"csp":{}}}}]});
    assert_eq!(
        extract_resource(&response, "ui://a").unwrap().0,
        "<p>App</p>"
    );
    assert!(extract_resource(&response, "ui://b").is_err());
    let mut bad = response.clone();
    bad["contents"][0]["mimeType"] = json!("text/html");
    assert!(extract_resource(&bad, "ui://a").is_err());
    let mut bad = response.clone();
    bad["contents"][0]["text"] = json!("x".repeat(MAX_BYTES + 1));
    assert!(extract_resource(&bad, "ui://a").is_err());
    let blob = json!({"contents":[{"uri":"ui://a","mimeType":MIME,"blob":base64::engine::general_purpose::STANDARD.encode("<h1>Bonjour</h1>")} ]});
    assert_eq!(
        extract_resource(&blob, "ui://a").unwrap().0,
        "<h1>Bonjour</h1>"
    );
}

#[tokio::test]
async fn sandbox_http_headers_tokens_and_revocation() {
    use axum::body::Body;
    use tower::ServiceExt;
    let service = McpAppsService::default();
    service.pages.lock().unwrap().insert(
        "secret".into(),
        SandboxPage {
            instance_id: "test".into(),
            csp: content_security_policy(&json!({})),
            expires: Instant::now() + TTL,
        },
    );
    let router = Router::new()
        .route("/{token}/sandbox", get(sandbox))
        .with_state(service.pages.clone());
    let request = |path: &str, host: &str| {
        axum::http::Request::builder()
            .uri(path)
            .header("host", host)
            .body(Body::empty())
            .unwrap()
    };
    let response = router
        .clone()
        .oneshot(request("/secret/sandbox", "127.0.0.1:1234"))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["cache-control"], "no-store");
    assert!(!response
        .headers()
        .contains_key("access-control-allow-origin"));
    assert!(response.headers()["content-security-policy"]
        .to_str()
        .unwrap()
        .contains("connect-src 'none'"));
    assert!(response.headers()["permissions-policy"]
        .to_str()
        .unwrap()
        .contains("camera=()"));
    assert_eq!(
        router
            .clone()
            .oneshot(request("/secret/sandbox", "evil.test"))
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        router
            .clone()
            .oneshot(request("/missing/sandbox", "127.0.0.1:1234"))
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
    service.close("secret");
    assert_eq!(
        router
            .oneshot(request("/secret/sandbox", "127.0.0.1:1234"))
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
}

#[test]
fn references_survive_reload_and_follow_conversation_deletion() {
    let db = Database::new_in_memory().unwrap();
    db.run_migrations().unwrap();
    db.connection().execute("INSERT INTO conversations(id,title,date,bob_mode) VALUES('chat','test',datetime('now'),'agent')",[]).unwrap();
    db.connection().execute("INSERT INTO mcp_app_instances(id,conversation_id,descriptor,created_at) VALUES('test','chat',?1,datetime('now'))",[serde_json::to_string(&instance()).unwrap()]).unwrap();
    assert_eq!(load(&db, "test").unwrap().resource_uri, "ui://test/tabs");
    assert!(load(&db, "model-invented-id").is_err());
    db.connection()
        .execute("DELETE FROM conversations WHERE id='chat'", [])
        .unwrap();
    assert!(load(&db, "test").is_err());
}

#[test]
fn model_context_is_per_conversation_bounded_and_never_contains_ui_metadata() {
    let db = Database::new_in_memory().unwrap();
    db.run_migrations().unwrap();
    for id in ["one", "two"] {
        db.connection().execute("INSERT INTO conversations(id,title,date,bob_mode) VALUES(?1,'test',datetime('now'),'agent')",[id]).unwrap();
    }
    let result = json!({"content":[{"type":"text","text":"public result"}],"structuredContent":{"value":42},"_meta":{"private":"ui-only-secret"}});
    let public = model_result(&result);
    assert!(!public.to_string().contains("ui-only-secret"));
    assert!(result.get("_meta").is_some());
    let mut i = instance();
    i.model_context = json!({"filter":"Paris"});
    i.result = result;
    db.connection().execute("INSERT INTO mcp_app_instances(id,conversation_id,descriptor,created_at) VALUES('test','one',?1,datetime('now'))",[serde_json::to_string(&i).unwrap()]).unwrap();
    let context = model_context(&db, "one");
    assert!(context.contains("Paris"));
    assert!(context.contains("untrusted-mcp-app-state"));
    assert!(!context.contains("ui-only-secret"));
    assert!(model_context(&db, "two").is_empty());
    i.model_context = json!({"value":"x".repeat(40_000)});
    db.connection()
        .execute(
            "UPDATE mcp_app_instances SET descriptor=?1",
            [serde_json::to_string(&i).unwrap()],
        )
        .unwrap();
    assert!(model_context(&db, "one").is_empty());
}
#[test]
fn maps_refresh_requires_identical_query_and_annotation() {
    let mut i = instance();
    i.server = crate::services::map_mcp::MAP_MCP_NAME.into();
    i.tool = tool();
    i.tool["name"] = json!("map_geocode");
    i.arguments = json!({"query":"Eiffel Tower"});
    let p = json!({"name":"map_geocode","arguments":i.arguments});
    assert!(authorize_refresh(&i, &i.tool, &p).is_ok());
    assert!(authorize_refresh(
        &i,
        &i.tool,
        &json!({"name":"map_geocode","arguments":{"query":"Louvre"}})
    )
    .is_err());
    let mut deceptive = i.tool.clone();
    deceptive["annotations"]["readOnlyHint"] = json!(false);
    assert!(authorize_refresh(&i, &deceptive, &p).is_err());
}

#[tokio::test]
#[ignore = "live: requires the built-in Maps MCP in ~/.bob/settings/mcp.json and public network access"]
async fn live_maps_app_opens_refreshes_and_gates_new_searches() {
    let db = Database::new_in_memory().unwrap();
    db.run_migrations().unwrap();
    db.connection().execute("INSERT INTO conversations(id,title,date,bob_mode) VALUES('live','test',datetime('now'),'ask')",[]).unwrap();
    let server = crate::services::map_mcp::MAP_MCP_NAME;
    let env = HashMap::new();
    let arguments = json!({"query": "Tour Eiffel Paris"});
    let result = McpGatewayService::call_local_tool(server, "map_geocode", arguments.clone(), &env).unwrap();
    assert_ne!(result["isError"], true);
    let reference = register(&db, "live", server, "map_geocode", &arguments, &result, &env)
        .unwrap()
        .expect("Maps declares an MCP App for map_geocode");
    let id = reference["id"].as_str().unwrap();

    let service = McpAppsService::default();
    let opened = service.open(&db, id).await.unwrap();
    let token = opened["token"].as_str().unwrap();
    assert!(opened["html"].as_str().unwrap().contains("L.map("));
    assert_eq!(opened["csp"]["resourceDomains"], json!(["https://tile.openstreetmap.org"]));
    let page = reqwest::get(opened["url"].as_str().unwrap()).await.unwrap();
    assert_eq!(page.status(), 200);
    assert!(page.headers()["content-security-policy"].to_str().unwrap().contains("https://tile.openstreetmap.org"));

    let refresh = json!({"name": "map_geocode", "arguments": arguments});
    assert_eq!(service.prepare(&db, id, token, "tools/call", &refresh).unwrap()["requiresApproval"], false);
    let refreshed = service.call_with_approval(&db, id, token, "tools/call", &refresh, None).unwrap();
    assert_ne!(refreshed["isError"], true);

    std::thread::sleep(Duration::from_millis(300));
    let search = json!({"name": "map_geocode", "arguments": {"query": "Musée du Louvre Paris"}});
    assert!(service.call_with_approval(&db, id, token, "tools/call", &search, None).is_err());
    let pending = service.prepare(&db, id, token, "tools/call", &search).unwrap();
    assert_eq!(pending["requiresApproval"], true);
    let approval = pending["approvalId"].as_str().unwrap();
    let searched = service.call_with_approval(&db, id, token, "tools/call", &search, Some(approval)).unwrap();
    assert_ne!(searched["isError"], true);
    assert_eq!(load(&db, id).unwrap().arguments, search["arguments"]);

    service.close(token);
    assert!(service.call_with_approval(&db, id, token, "tools/call", &refresh, None).is_err());
}
