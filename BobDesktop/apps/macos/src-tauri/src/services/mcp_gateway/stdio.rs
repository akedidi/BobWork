//! Bounded, persistent stdio sessions. A resource read must reach the same
//! server process that produced its tool result (dynamic MCP App resources).
use super::*;
use std::io::{BufRead, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{mpsc, LazyLock, Mutex};
use std::time::{Duration, Instant};

const IDLE: Duration = Duration::from_secs(600);
const MAX_SESSIONS: usize = 8;
static SESSIONS: LazyLock<Mutex<HashMap<String, Session>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
struct Session {
    child: Child,
    input: ChildStdin,
    output: mpsc::Receiver<Value>,
    sequence: i64,
    last_used: Instant,
}
impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Session {
    fn start(config: &Value) -> AppResult<Self> {
        let command = config["command"]
            .as_str()
            .ok_or_else(|| AppError::ValidationFailed("Commande MCP absente".into()))?;
        let args = config["args"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>();
        let mut process = Command::new(command);
        process
            .args(args)
            .current_dir(config["cwd"].as_str().unwrap_or("."))
            .env_clear()
            .env(
                "PATH",
                "/usr/local/bin:/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin:/sbin",
            )
            .env("HOME", dirs::home_dir().unwrap_or_default());
        if let Some(env) = config["env"].as_object() {
            for (key, value) in env {
                if let Some(value) = value.as_str() {
                    process.env(key, value);
                }
            }
        }
        let mut child = process
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| AppError::Io(format!("Impossible de démarrer le MCP {command}: {e}")))?;
        let input = child
            .stdin
            .take()
            .ok_or_else(|| AppError::Io("stdin MCP indisponible".into()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| AppError::Io("stdout MCP indisponible".into()))?;
        let (tx, output) = mpsc::sync_channel(32);
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stdout)
                .lines()
                .map_while(Result::ok)
            {
                if line.len() > 8 * 1024 * 1024 {
                    break;
                }
                if let Ok(value) = serde_json::from_str::<Value>(&line) {
                    if value.get("id").is_some()
                        && value.get("method").is_none()
                        && tx.send(value).is_err()
                    {
                        break;
                    }
                }
            }
        });
        let mut session = Self {
            child,
            input,
            output,
            sequence: 0,
            last_used: Instant::now(),
        };
        let initialized=session.request("initialize",json!({"protocolVersion":"2025-06-18","capabilities":ui_capabilities(),"clientInfo":{"name":"bob-work-gateway","version":"1.1.0"}}))?;
        if !initialized.is_object() {
            return Err(AppError::Io("Initialisation MCP refusée".into()));
        }
        writeln!(
            session.input,
            "{}",
            json!({"jsonrpc":"2.0","method":"notifications/initialized"})
        )?;
        session.input.flush()?;
        Ok(session)
    }
    fn request(&mut self, method: &str, params: Value) -> AppResult<Value> {
        self.sequence += 1;
        let id = self.sequence;
        writeln!(
            self.input,
            "{}",
            json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})
        )?;
        self.input.flush()?;
        let deadline =
            Instant::now() + Duration::from_secs(if method == "tools/call" { 120 } else { 30 });
        loop {
            let time = deadline.saturating_duration_since(Instant::now());
            let response = self
                .output
                .recv_timeout(time)
                .map_err(|_| AppError::Io("Délai dépassé ou serveur MCP interrompu".into()))?;
            if response["id"].as_i64() != Some(id) {
                continue;
            }
            if let Some(error) = response.get("error") {
                return Err(AppError::Io(
                    error["message"].as_str().unwrap_or("Erreur MCP").into(),
                ));
            }
            self.last_used = Instant::now();
            return response
                .get("result")
                .cloned()
                .ok_or_else(|| AppError::Io("Réponse MCP invalide".into()));
        }
    }
}
pub(super) fn exchange(config: &Value, method: &str, params: Value) -> AppResult<Value> {
    // The fingerprint includes configuration and credential values, which are
    // never logged. Changing either opens a fresh authenticated process.
    let key = format!("{:x}", Sha256::digest(serde_json::to_vec(config)?));
    let mut sessions = SESSIONS.lock().unwrap_or_else(|e| e.into_inner());
    sessions
        .retain(|_, s| s.last_used.elapsed() < IDLE && s.child.try_wait().ok().flatten().is_none());
    if !sessions.contains_key(&key) {
        if sessions.len() >= MAX_SESSIONS {
            if let Some(oldest) = sessions
                .iter()
                .min_by_key(|(_, s)| s.last_used)
                .map(|(key, _)| key.clone())
            {
                sessions.remove(&oldest);
            }
        }
        sessions.insert(key.clone(), Session::start(config)?);
    }
    let result = sessions.get_mut(&key).unwrap().request(method, params);
    if result.is_err() {
        sessions.remove(&key);
    } // Ambiguous calls are never retried.
    result
}
pub(super) fn shutdown() {
    if let Ok(mut sessions) = SESSIONS.lock() {
        sessions.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dynamic_resources_share_state_and_failed_calls_are_never_replayed() {
        let root = std::env::temp_dir().join(format!("bob-mcp-state-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let log = root.join("calls");
        let code = r#"
import sys,json,os
count=0
for raw in sys.stdin:
 r=json.loads(raw); m=r['method']
 if 'id' not in r: continue
 if m=='tools/call':
  count+=1
  with open(sys.argv[1],'a') as f: f.write('call\n')
  if r['params'].get('fail'): sys.exit(1)
 result={'count':count,'pid':os.getpid()}
 print(json.dumps({'jsonrpc':'2.0','id':r['id'],'result':result}),flush=True)
"#;
        let config = json!({"command":"/usr/bin/python3","args":["-u","-c",code,log],"cwd":root});
        let first = exchange(&config, "tools/call", json!({})).unwrap();
        let resource = exchange(&config, "resources/read", json!({"uri":"ui://dynamic"})).unwrap();
        assert_eq!(first, resource);
        assert_eq!(resource["count"], 1);
        assert!(exchange(&config, "tools/call", json!({"fail":true})).is_err());
        assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 2);
        let fresh = exchange(&config, "resources/read", json!({"uri":"ui://dynamic"})).unwrap();
        assert_ne!(fresh["pid"], first["pid"]);
        assert_eq!(fresh["count"], 0);
        let key = format!("{:x}", Sha256::digest(serde_json::to_vec(&config).unwrap()));
        SESSIONS.lock().unwrap().remove(&key);
        std::fs::remove_dir_all(root).unwrap();
    }
}
