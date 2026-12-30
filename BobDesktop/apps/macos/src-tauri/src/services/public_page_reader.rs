//! Ephemeral rendered reading of public pages. No app capabilities, session
//! cookies, downloads, popup windows, clicks or form submissions.
use serde_json::{json, Value};
use std::{net::IpAddr, sync::{Arc, Mutex}, time::Duration};
use tauri::{webview::NewWindowResponse, AppHandle, Runtime, WebviewUrl, WebviewWindowBuilder};

fn public_address(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => !(v.is_private() || v.is_loopback() || v.is_link_local() || v.is_unspecified() || v.is_multicast() || v.is_broadcast() || v.is_documentation() || v.octets()[0] == 0),
        IpAddr::V6(v) => v.to_ipv4_mapped().map(|v|public_address(v.into())).unwrap_or_else(|| !(v.is_loopback() || v.is_unspecified() || v.is_unique_local() || v.is_unicast_link_local() || v.is_multicast())),
    }
}

fn allowed_url(url: &url::Url) -> bool {
    url.scheme()=="https" && url.username().is_empty() && url.password().is_none()
        && url.port_or_known_default()==Some(443)
        && url.host_str().is_some_and(|h|h!="localhost" && !h.ends_with(".localhost") && !h.ends_with(".local"))
}

struct CloseOnDrop<R: Runtime>(tauri::WebviewWindow<R>);
impl<R: Runtime> Drop for CloseOnDrop<R> {
    fn drop(&mut self) { let _=self.0.close(); }
}

pub async fn read<R: Runtime>(app: &AppHandle<R>, address: &str) -> Result<Value,String> {
    let url=url::Url::parse(address).map_err(|_|"Invalid public URL")?;
    if !allowed_url(&url) {return Err("Only public HTTPS pages are supported".into())}
    let host=url.host_str().ok_or("Missing public host")?.to_owned();
    let addresses=tokio::time::timeout(Duration::from_secs(5),tokio::net::lookup_host((host.as_str(),443))).await
        .map_err(|_|"Public host resolution timed out")?.map_err(|_|"Public host is unavailable")?.collect::<Vec<_>>();
    if addresses.is_empty() || addresses.iter().any(|a|!public_address(a.ip())) {return Err("Non-public addresses are not supported".into())}
    let (send,receive)=tokio::sync::oneshot::channel::<Value>();
    let send=Arc::new(Mutex::new(Some(send)));
    let label=format!("public-reader-{}",uuid::Uuid::new_v4());
    // Navigation carries only page data back to Rust. This window label has no
    // Tauri capabilities. The remote origin never receives the local API key.
    let script=r#"(() => {
      if (window.__bobPublicReading) return; window.__bobPublicReading = true;
      let previous = '', stable = 0, attempts = 0;
      const timer = setInterval(() => {
        attempts++;
        const root = document.querySelector('main, article, [role="main"]') || document.body;
        const text = (root?.innerText || '').trim();
        stable = text === previous ? stable + 1 : 0; previous = text;
        if (!((text.length > 350 && stable >= 3 && attempts >= 8) || attempts >= 24)) return;
        clearInterval(timer);
        const postings = [];
        const visit = x => {
          if (!x || typeof x !== 'object') return;
          if (x['@type'] === 'JobPosting' || (Array.isArray(x['@type']) && x['@type'].includes('JobPosting'))) postings.push(x);
          if (Array.isArray(x)) x.forEach(visit); else if (x['@graph']) visit(x['@graph']);
        };
        document.querySelectorAll('script[type="application/ld+json"]').forEach(s => {try {visit(JSON.parse(s.textContent));} catch {}});
        const snapshot = {url: location.href, title: document.title.slice(0,300), content: text.slice(0,16000), jobPostings: postings.slice(0,2)};
        if (JSON.stringify(snapshot).length > 55000) snapshot.jobPostings = [];
        location.href = 'bob-public-reader://snapshot/?data=' + encodeURIComponent(JSON.stringify(snapshot));
      }, 500);
    })();"#;
    let window=WebviewWindowBuilder::new(app,&label,WebviewUrl::External(url))
        .title("Lecture publique")
        .visible(false).focused(false).focusable(false).skip_taskbar(true).incognito(true)
        .initialization_script(script)
        .on_new_window(|_,_|NewWindowResponse::Deny)
        .on_download(|_,_|false)
        .on_navigation(move |next| {
            if next.scheme()=="bob-public-reader" {
                if let Some((_,data))=next.query_pairs().find(|(k,_)|k=="data") {
                    if let Ok(value)=serde_json::from_str::<Value>(&data) {
                        if let Ok(mut slot)=send.lock() {if let Some(sender)=slot.take() {let _=sender.send(value);}}
                    }
                }
                return false;
            }
            allowed_url(next) && next.host_str()==Some(host.as_str())
        }).build().map_err(|e|format!("Public reader unavailable: {e}"))?;
    let window=CloseOnDrop(window);
    let result=tokio::time::timeout(Duration::from_secs(35),receive).await;
    drop(window);
    let page=result.map_err(|_|"Public page reading timed out")?.map_err(|_|"Public page reading stopped")?;
    let text=page["content"].as_str().unwrap_or("");
    let lower=text.to_lowercase();
    if text.len()<350 || ["verify you are human","just a moment","enable javascript","access denied","captcha","vérifiez que vous êtes humain"].iter().any(|s|lower.contains(s)) {
        return Err("Public page is unreadable or requires an access check".into());
    }
    let mut content=format!("{}\n{}",page["title"].as_str().unwrap_or(""),text);
    if let Some(postings)=page["jobPostings"].as_array().filter(|p|!p.is_empty()) {
        content=format!("JobPosting (published page data): {}\n{}",serde_json::to_string(postings).unwrap_or_default(),content);
    }
    Ok(json!({"ok":true,"url":page["url"],"content":content.chars().take(20000).collect::<String>(),"reader":"ephemeral_webview","truncated":text.len()>=16000}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rendered_reading_rejects_private_addresses_and_credentials() {
        for ip in ["127.0.0.1","10.0.0.1","169.254.169.254","192.168.1.1","::1","::ffff:127.0.0.1","fd00::1","fe80::1"] {assert!(!public_address(ip.parse().unwrap()),"{ip}")}
        assert!(public_address("1.1.1.1".parse().unwrap()));
        for u in ["http://example.com/","https://user:key@example.com/","https://example.com:8000/","https://localhost/"] {assert!(!allowed_url(&url::Url::parse(u).unwrap()))}
    }
}
