//! Native IBM authentication owns SSO, expiry, refresh and shared encrypted storage.
//! BobWork keeps only credential-source metadata; SSO tokens never cross IPC.
use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    sync::oneshot,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeStatus {
    pub state: String,
    pub shared_storage: String,
    pub login_supported: bool,
    pub logout_transport: String,
    pub protected_access: Option<bool>,
}
impl NativeStatus {
    fn new(state: &str, home: &Path) -> Self {
        Self {
            state: state.into(),
            shared_storage: storage_kind(home).into(),
            login_supported: false,
            logout_transport: "native_terminal".into(),
            protected_access: None,
        }
    }
    pub fn authenticated(&self) -> bool {
        self.state == "authenticated"
    }
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionStatus {
    pub native: NativeStatus,
    pub automation_ready: bool,
    pub automation_source: String,
    pub automation_issue: Option<String>,
}
struct Cached {
    home: PathBuf,
    binary: PathBuf,
    at: Instant,
    status: NativeStatus,
}
static CACHE: Mutex<Option<Cached>> = Mutex::new(None);
static CANCEL: Mutex<Option<oneshot::Sender<()>>> = Mutex::new(None);
static OPERATION: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
fn operation() -> &'static tokio::sync::Mutex<()> {
    OPERATION.get_or_init(|| tokio::sync::Mutex::new(()))
}

pub fn storage_kind(home: &Path) -> &'static str {
    let settings = home.join(".bob/settings");
    if ["kr_secrets.enc", "secrets.enc"]
        .iter()
        .any(|p| settings.join(p).is_file())
    {
        "ibm_encrypted_shared"
    } else if settings.join("auth-secrets.json").is_file() {
        "legacy_ibm"
    } else {
        "none"
    }
}
pub fn invalidate() {
    *CACHE.lock().unwrap() = None;
}
pub fn cached_authenticated() -> bool {
    let home = dirs::home_dir();
    CACHE.lock().unwrap().as_ref().is_some_and(|c| {
        Some(&c.home) == home.as_ref()
            && c.at.elapsed() < Duration::from_secs(60)
            && c.status.authenticated()
    })
}
pub fn protected_sso_verified() -> bool {
    CACHE.lock().unwrap().as_ref().is_some_and(|c| {
        Some(c.home.clone()) == dirs::home_dir()
            && c.at.elapsed() < Duration::from_secs(60)
            && c.status.authenticated()
            && c.status.protected_access == Some(true)
    })
}
pub fn protected_sso_message() -> String {
    "[BOB_PROTECTED_SSO_UNAVAILABLE] La session IBM native est connectée, mais son stockage partagé n’est pas accessible avec les protections macOS actuelles. Enregistrez une clé d’inférence dans le coffre BobWork pour poursuivre avec ces protections.".into()
}
pub fn automation_source() -> &'static str {
    if crate::services::keychain::KeychainService::new()
        .get(crate::services::bob::SECRET_IBM_API)
        .ok()
        .flatten()
        .is_some_and(|s| !s.trim().is_empty())
    {
        "vault"
    } else if ["BOB_API_KEY", "BOBSHELL_API_KEY"]
        .iter()
        .any(|n| std::env::var(n).is_ok_and(|s| !s.trim().is_empty()))
    {
        "environment"
    } else {
        "none"
    }
}
pub fn automation_missing() -> String {
    "[BOB_AUTOMATION_API_KEY_MISSING] Cette tâche automatique exige une clé d’inférence IBM dans le coffre BobWork ou dans BOB_API_KEY/BOBSHELL_API_KEY. La connexion SSO interactive ne remplace pas cette clé. Réglages → IBM Bob Shell → Clé pour les tâches automatiques.".into()
}
pub fn auth_error(message: &str, interactive: bool) -> Option<String> {
    let text = message.to_lowercase();
    if text.contains("team id is required") || text.contains("team_id_required") {
        return Some("[BOB_TEAM_REQUIRED] Cette clé IBM générale exige une équipe. Utilisez une clé d’inférence associée à l’équipe voulue ; une reconnexion SSO seule ne complète pas la configuration de cette clé.".into());
    }
    if [
        "authentication required",
        "unauthorized",
        "invalid api key",
        "invalid_api_key",
        "not authenticated",
        "token expired",
        "expired token",
        "authentication failed",
    ]
    .iter()
    .any(|s| text.contains(s))
    {
        invalidate();
        Some(if interactive {
            "[BOB_RECONNECT_REQUIRED] La connexion IBM a expiré ou a été refusée. Ouvrez Réglages → IBM Bob Shell → Reconnecter IBM. Si une clé d’inférence est configurée, vérifiez-la : elle reste prioritaire sur la session SSO.".into()
        } else {
            "[BOB_AUTOMATION_AUTH_REJECTED] IBM a refusé la clé d’inférence de cette tâche automatique. Remplacez-la dans le coffre BobWork ou corrigez la variable BOB_API_KEY/BOBSHELL_API_KEY ; une reconnexion SSO seule ne corrige pas cette clé.".into()
        })
    } else {
        None
    }
}

struct Peer {
    child: Child,
    input: Option<ChildStdin>,
    output: tokio::io::Lines<BufReader<ChildStdout>>,
}
impl Peer {
    fn spawn(binary: &Path, home: &Path, workspace: &Path) -> AppResult<Self> {
        let mut cmd = Command::new(binary);
        super::bob::BobService::prepare_runtime_path();
        cmd.env_clear();
        for name in [
            "PATH",
            "USER",
            "LOGNAME",
            "LANG",
            "LC_ALL",
            "TMPDIR",
            "HTTPS_PROXY",
            "HTTP_PROXY",
            "ALL_PROXY",
            "NO_PROXY",
            "https_proxy",
            "http_proxy",
            "all_proxy",
            "no_proxy",
            "SSL_CERT_FILE",
            "SSL_CERT_DIR",
            "NODE_EXTRA_CA_CERTS",
            "BOB_GATEWAY_URL",
            "BOB_WEB_LOGIN_URL",
            "BOB_FORCE_FILE_STORAGE",
            "BROWSER",
        ] {
            if let Some(value) = std::env::var_os(name) {
                cmd.env(name, value);
            }
        }
        cmd.args([
            "acp",
            "--accept-license",
            "--trust",
            "--disable-mcp",
            "--disable-subagents",
        ])
        .current_dir(workspace)
        .env("HOME", home)
        .env_remove("BOB_API_KEY")
        .env_remove("BOBSHELL_API_KEY")
        .env_remove("NODE_OPTIONS")
        .env_remove("NODE_ENV")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
        let mut child = cmd.spawn()?;
        Ok(Self {
            input: child.stdin.take(),
            output: BufReader::new(child.stdout.take().unwrap()).lines(),
            child,
        })
    }
    async fn request(&mut self, id: &str, method: &str, params: Value) -> AppResult<Value> {
        let input = self.input.as_mut().ok_or_else(|| {
            AppError::BobAuthFailed("Le canal de connexion IBM est fermé.".into())
        })?;
        let line =
            json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}).to_string() + "\n";
        input.write_all(line.as_bytes()).await?;
        input.flush().await?;
        loop {
            let line = self.output.next_line().await?.ok_or_else(|| {
                AppError::BobAuthFailed("Le client IBM a fermé la connexion native.".into())
            })?;
            if line.len() > 1024 * 1024 {
                return Err(AppError::BobAuthFailed(
                    "Réponse native IBM trop volumineuse.".into(),
                ));
            }
            let Ok(value) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if value["id"] == id {
                return Ok(value);
            }
            // Never grant tools, files, terminals or prompts to the auth helper.
            if value.get("method").is_some() && value.get("id").is_some() {
                let reply=json!({"jsonrpc":"2.0","id":value["id"],"error":{"code":-32601,"message":"Authentication client only"}}).to_string()+"\n";
                input.write_all(reply.as_bytes()).await?;
            }
        }
    }
    async fn initialize(&mut self) -> AppResult<bool> {
        let result=self.request("auth:init","initialize",json!({"protocolVersion":1,"clientInfo":{"name":"bob-work-auth","version":env!("CARGO_PKG_VERSION")},"clientCapabilities":{"fs":{"readTextFile":false,"writeTextFile":false},"terminal":false}})).await?;
        Ok(result["result"]["protocolVersion"] == 1
            && result["result"]["authMethods"]
                .as_array()
                .is_some_and(|m| m.iter().any(|a| a["id"] == "sso")))
    }
    async fn close(&mut self) {
        if let Some(mut input) = self.input.take() {
            let _ = input.shutdown().await;
            drop(input);
        }
        if tokio::time::timeout(Duration::from_secs(3), self.child.wait())
            .await
            .is_err()
        {
            let _ = self.child.kill().await;
        }
        let _ = self.child.wait().await;
    }
}

fn auth_workspace(home: &Path) -> AppResult<PathBuf> {
    // A stable, empty application workspace avoids adding a new trusted
    // temporary folder to IBM's settings on every status refresh.
    let workspace = home.join("Library/Caches/com.bobwork.desktop/native-auth");
    std::fs::create_dir_all(&workspace)?;
    if workspace.symlink_metadata()?.file_type().is_symlink() {
        return Err(AppError::Security(
            "Dossier de connexion symbolique refusé.".into(),
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&workspace, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(workspace)
}
pub async fn probe_at(binary: &Path, home: &Path) -> AppResult<NativeStatus> {
    let workspace = auth_workspace(home)?;
    let mut peer = Peer::spawn(binary, home, &workspace)?;
    check_peer(&mut peer, home, &workspace).await
}
async fn check_peer(peer: &mut Peer, home: &Path, workspace: &Path) -> AppResult<NativeStatus> {
    let probe = tokio::time::timeout(Duration::from_secs(25), async {
        let mut status = NativeStatus::new("unavailable", home);
        status.login_supported = peer.initialize().await?;
        if !status.login_supported {
            status.state = "unsupported".into();
            return Ok(status);
        }
        let value = peer
            .request(
                "auth:check",
                "session/new",
                json!({"cwd":workspace,"mcpServers":[],"_meta":{"bob/mode":"ask"}}),
            )
            .await?;
        if let Some(id) = value["result"]["sessionId"].as_str() {
            // No prompt/model call: delete the temporary native probe session.
            let deleted = peer
                .request("auth:cleanup", "session/delete", json!({"sessionId":id}))
                .await?;
            if deleted.get("error").is_some() {
                return Err(AppError::BobAuthFailed(
                    "Le client IBM n’a pas fermé sa session de vérification.".into(),
                ));
            }
            status.state = "authenticated".into();
        } else if value["error"]["code"] == -32000
            && value["error"]["message"]
                .as_str()
                .is_some_and(|s| s.to_lowercase().contains("authentication required"))
        {
            status.state = if storage_kind(home) == "none" {
                "required"
            } else {
                "reconnect_required"
            }
            .into();
        }
        status.shared_storage = storage_kind(home).into();
        Ok::<_, AppError>(status)
    })
    .await;
    peer.close().await;
    probe.unwrap_or_else(|_| Ok(NativeStatus::new("unavailable", home)))
}
async fn probe_protected(binary: &Path, source_home: &Path) -> AppResult<bool> {
    let workspace = tempfile::tempdir()?;
    let mut sandbox = crate::security::terminal_sandbox::TerminalSandbox::with_extra_reads(
        workspace.path(),
        binary,
        &[],
    )?;
    sandbox.share_ibm_native_auth(source_home, false)?;
    let mut command = sandbox.command(&binary.to_string_lossy());
    command
        .args([
            "acp",
            "--accept-license",
            "--trust",
            "--disable-mcp",
            "--disable-subagents",
        ])
        .env_remove("BOB_API_KEY")
        .env_remove("BOBSHELL_API_KEY")
        .env("BOB_SANDBOX", "false")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = command.spawn()?;
    let mut peer = Peer {
        input: child.stdin.take(),
        output: BufReader::new(child.stdout.take().unwrap()).lines(),
        child,
    };
    Ok(check_peer(&mut peer, sandbox.home(), workspace.path())
        .await?
        .authenticated())
}
pub async fn connection_status(binary: &Path, force: bool) -> AppResult<ConnectionStatus> {
    let home =
        dirs::home_dir().ok_or_else(|| AppError::Io("Dossier personnel introuvable.".into()))?;
    let cached = CACHE
        .lock()
        .unwrap()
        .as_ref()
        .filter(|c| {
            !force
                && c.home == home
                && c.binary == binary
                && c.at.elapsed() < Duration::from_secs(30)
        })
        .map(|c| c.status.clone());
    let native = if let Some(status) = cached {
        status
    } else {
        let _guard = operation().lock().await;
        let mut status = probe_at(binary, &home)
            .await
            .unwrap_or_else(|_| NativeStatus::new("unavailable", &home));
        if status.authenticated() {
            status.protected_access = Some(probe_protected(binary, &home).await.unwrap_or(false));
        }
        *CACHE.lock().unwrap() = Some(Cached {
            home: home.clone(),
            binary: binary.into(),
            at: Instant::now(),
            status: status.clone(),
        });
        status
    };
    let source = automation_source();
    Ok(ConnectionStatus {
        native,
        automation_ready: source != "none",
        automation_source: source.into(),
        automation_issue: (source == "none").then(|| "BOB_AUTOMATION_API_KEY_MISSING".into()),
    })
}

pub fn cancel() {
    if let Some(cancel) = CANCEL.lock().unwrap().take() {
        let _ = cancel.send(());
    }
}
async fn login_at(binary: &Path, home: &Path) -> AppResult<NativeStatus> {
    let _guard = operation().try_lock().map_err(|_| {
        AppError::ValidationFailed("Une opération de connexion IBM est déjà en cours.".into())
    })?;
    invalidate();
    struct Cleanup;
    impl Drop for Cleanup {
        fn drop(&mut self) {
            CANCEL.lock().unwrap().take();
            invalidate();
        }
    }
    let _cleanup = Cleanup;
    let (cancel, mut rx) = oneshot::channel();
    *CANCEL.lock().unwrap() = Some(cancel);
    let workspace = auth_workspace(home)?;
    let mut peer = Peer::spawn(binary, home, &workspace)?;
    let result = tokio::select! {
        _=&mut rx=>Err(AppError::BobAuthFailed("Connexion IBM annulée.".into())),
        result=tokio::time::timeout(Duration::from_secs(180),async {
            if !peer.initialize().await?{return Err(AppError::BobAuthFailed("Cette version de Bob n’expose pas la connexion SSO native.".into()));}
            let value=peer.request("auth:login","authenticate",json!({"methodId":"sso"})).await?;
            if value.get("error").is_some(){return Err(AppError::BobAuthFailed("La connexion IBM n’a pas abouti. Réessayez dans le navigateur.".into()));}
            Ok(())
        })=>result.unwrap_or_else(|_|Err(AppError::BobAuthFailed("La connexion IBM a expiré après trois minutes. Relancez la connexion.".into()))),
    };
    peer.close().await;
    result?;
    drop(_guard);
    drop(_cleanup);
    let status = probe_at(binary, home).await?;
    if !status.authenticated() {
        return Err(AppError::BobAuthFailed(
            "IBM n’a pas confirmé la session. Reconnectez-vous puis actualisez l’état.".into(),
        ));
    }
    *CACHE.lock().unwrap() = Some(Cached {
        home: home.into(),
        binary: binary.into(),
        at: Instant::now(),
        status: status.clone(),
    });
    Ok(status)
}
pub async fn login(binary: &Path) -> AppResult<ConnectionStatus> {
    let home =
        dirs::home_dir().ok_or_else(|| AppError::Io("Dossier personnel introuvable.".into()))?;
    login_at(binary, &home).await?;
    connection_status(binary, true).await
}

/// IBM 2.2 advertises authenticate/sso, but rejects ACP logout (-32601).
/// Use its native /logout command visibly, never emulate storage deletion.
pub fn logout_shell_command(binary: &Path) -> String {
    let quote = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
    format!("env -u BOB_API_KEY -u BOBSHELL_API_KEY {} chat --accept-license --trust --disable-mcp --disable-subagents --mode=ask --disable-tool-groups=read,edit,execute,browser,mcp,skill,todo,subagent,mode /logout",quote(&binary.to_string_lossy()))
}
pub async fn open_logout(binary: &Path) -> AppResult<bool> {
    let _guard = operation().try_lock().map_err(|_| {
        AppError::ValidationFailed("Une opération de connexion IBM est déjà en cours.".into())
    })?;
    let home =
        dirs::home_dir().ok_or_else(|| AppError::Io("Dossier personnel introuvable.".into()))?;
    let current = probe_at(binary, &home).await?;
    if matches!(current.state.as_str(), "required" | "reconnect_required") {
        invalidate();
        return Ok(false);
    }
    if !current.authenticated() {
        return Err(AppError::BobAuthFailed("L’état IBM n’a pas pu être vérifié. Actualisez la connexion avant de vous déconnecter.".into()));
    }
    let script="on run argv\n tell application \"Terminal\"\n activate\n do script (item 1 of argv)\n end tell\nend run";
    let workspace = dirs::data_local_dir()
        .ok_or_else(|| AppError::Io("Dossier de données introuvable.".into()))?
        .join("com.bobwork.desktop/native-signout");
    std::fs::create_dir_all(&workspace)?;
    if workspace.symlink_metadata()?.file_type().is_symlink() {
        return Err(AppError::Security(
            "Dossier de déconnexion symbolique refusé.".into(),
        ));
    }
    let quote = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
    let command = format!(
        "cd {} && {}",
        quote(&workspace.to_string_lossy()),
        logout_shell_command(binary)
    );
    let status = Command::new("/usr/bin/osascript")
        .args(["-e", script, "--", &command])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await?;
    if !status.success() {
        return Err(AppError::BobAuthFailed(
            "Impossible d’ouvrir la déconnexion native IBM dans Terminal.".into(),
        ));
    }
    invalidate();
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    static TEST_AUTH: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    fn fake_runtime(root: &Path) -> PathBuf {
        let binary = root.join("fake-bob");
        let marker = serde_json::to_string(&root.join("connected").to_string_lossy()).unwrap();
        let log = serde_json::to_string(&root.join("methods").to_string_lossy()).unwrap();
        let hang = serde_json::to_string(&root.join("hang").to_string_lossy()).unwrap();
        let script = format!(
            r#"#!/usr/bin/python3
import sys,json,pathlib,time
marker=pathlib.Path({marker});log=pathlib.Path({log});hang=pathlib.Path({hang})
for line in sys.stdin:
 r=json.loads(line);m=r['method'];result={{}}
 with log.open('a') as f:f.write(m+'\n')
 if m=='initialize':result={{'protocolVersion':1,'authMethods':[{{'id':'sso'}}]}}
 if m=='authenticate':
  if hang.exists():time.sleep(60)
  marker.write_text('connected')
 if m=='session/new':
  if marker.exists():result={{'sessionId':'probe-session'}}
  else:
   print(json.dumps({{'jsonrpc':'2.0','id':r['id'],'error':{{'code':-32000,'message':'Authentication required; secret-must-not-escape'}}}}),flush=True);continue
 print(json.dumps({{'jsonrpc':'2.0','id':r['id'],'result':result}}),flush=True)
"#
        );
        std::fs::write(&binary, script).unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        binary
    }
    #[tokio::test]
    async fn expired_connection_can_reconnect_and_another_client_sees_it_without_any_model_prompt()
    {
        let _test = TEST_AUTH.lock().await;
        let root = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let binary = fake_runtime(root.path());
        let before = probe_at(&binary, home.path()).await.unwrap();
        assert!(!before.authenticated());
        assert!(!serde_json::to_string(&before)
            .unwrap()
            .contains("secret-must-not-escape"));
        let after = login_at(&binary, home.path()).await.unwrap();
        assert!(after.authenticated());
        assert!(probe_at(&binary, home.path())
            .await
            .unwrap()
            .authenticated());
        let methods = std::fs::read_to_string(root.path().join("methods")).unwrap();
        assert!(methods.contains("authenticate"));
        assert!(methods.contains("session/delete"));
        assert!(!methods.contains("session/prompt"));
        assert!(!methods.contains("session/request_permission"));
    }
    #[tokio::test]
    async fn native_login_cancels_and_terminates_the_waiting_helper() {
        let _test = TEST_AUTH.lock().await;
        let root = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let binary = fake_runtime(root.path());
        std::fs::write(root.path().join("hang"), "").unwrap();
        let cancel_task = async {
            for _ in 0..100 {
                if root.path().join("methods").exists()
                    && std::fs::read_to_string(root.path().join("methods"))
                        .unwrap_or_default()
                        .contains("authenticate")
                {
                    cancel();
                    return;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            panic!("native helper did not start");
        };
        let (result, _) = tokio::join!(login_at(&binary, home.path()), cancel_task);
        assert!(result.unwrap_err().to_string().contains("annulée"));
        assert!(!root.path().join("connected").exists());
    }
    #[test]
    fn automatic_errors_are_distinct_from_interactive_reconnection_and_never_echo_the_raw_error() {
        assert!(automation_missing().contains("BOB_AUTOMATION_API_KEY_MISSING"));
        let raw = "Authentication required token expired secret-must-not-escape";
        let interactive = auth_error(raw, true).unwrap();
        let automatic = auth_error(raw, false).unwrap();
        assert!(interactive.contains("BOB_RECONNECT_REQUIRED"));
        assert!(automatic.contains("BOB_AUTOMATION_AUTH_REJECTED"));
        assert!(!interactive.contains("secret-must-not-escape"));
        assert!(!automatic.contains("secret-must-not-escape"));
        assert!(auth_error("Model budget exhausted", false).is_none());
        assert!(
            auth_error("Team ID is required for general API keys", false)
                .unwrap()
                .contains("BOB_TEAM_REQUIRED")
        );
    }
    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn shared_native_refresh_keeps_one_store_and_preserves_personal_settings() {
        let source = tempfile::tempdir().unwrap();
        let workspace = tempfile::tempdir().unwrap();
        let settings = source.path().join(".bob/settings");
        std::fs::create_dir_all(&settings).unwrap();
        std::fs::write(settings.join("secrets.enc"), "opaque-fixture").unwrap();
        std::fs::write(settings.join("settings.json"), "personal settings").unwrap();
        std::fs::write(settings.join("auth-secrets.json"), "legacy private fixture").unwrap();
        let mut readonly = crate::security::terminal_sandbox::TerminalSandbox::with_extra_reads(
            workspace.path(),
            Path::new("/bin/sh"),
            &[],
        )
        .unwrap();
        readonly
            .share_ibm_native_auth(source.path(), false)
            .unwrap();
        let attempt = readonly
            .command("/bin/sh")
            .args([
                "-c",
                "printf modified > \"$HOME/.bob/settings/secrets.enc\"",
            ])
            .output()
            .await
            .unwrap();
        assert!(!attempt.status.success());
        assert_eq!(
            std::fs::read_to_string(settings.join("secrets.enc")).unwrap(),
            "opaque-fixture"
        );
        let mut writable = crate::security::terminal_sandbox::TerminalSandbox::with_extra_reads(
            workspace.path(),
            Path::new("/bin/sh"),
            &[],
        )
        .unwrap();
        writable.share_ibm_native_auth(source.path(), true).unwrap();
        for file in [
            "secrets.enc.refresh.tmp",
            "kr_secrets.enc.lock",
            "secrets.sync",
        ] {
            let attempt = writable
                .command("/bin/sh")
                .args(["-c", "printf refreshed > \"$1\"", "sh"])
                .arg(writable.home().join(".bob/settings").join(file))
                .output()
                .await
                .unwrap();
            assert!(
                attempt.status.success(),
                "Native refresh file denied: {file}: {}",
                String::from_utf8_lossy(&attempt.stderr)
            );
        }
        let moved = writable
            .command("/bin/mv")
            .arg(
                writable
                    .home()
                    .join(".bob/settings/secrets.enc.refresh.tmp"),
            )
            .arg(writable.home().join(".bob/settings/secrets.enc"))
            .output()
            .await
            .unwrap();
        assert!(moved.status.success());
        assert_eq!(
            std::fs::read_to_string(settings.join("secrets.enc")).unwrap(),
            "refreshed"
        );
        let config = writable
            .command("/bin/sh")
            .args([
                "-c",
                "printf changed > \"$HOME/.bob/settings/settings.json\"",
            ])
            .output()
            .await
            .unwrap();
        assert!(!config.status.success());
        let legacy = writable
            .command("/bin/cat")
            .arg(writable.home().join(".bob/settings/auth-secrets.json"))
            .output()
            .await
            .unwrap();
        assert!(!legacy.status.success());
        assert!(legacy.stdout.is_empty());
        assert_eq!(
            std::fs::read_to_string(settings.join("settings.json")).unwrap(),
            "personal settings"
        );
        assert!(writable
            .home()
            .join(".bob/settings")
            .symlink_metadata()
            .unwrap()
            .file_type()
            .is_symlink());
    }
    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn inaccessible_native_storage_does_not_remove_the_macos_protection_boundary() {
        let root = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let binary = fake_runtime(root.path());
        std::fs::write(root.path().join("connected"), "connected").unwrap();
        assert!(probe_at(&binary, home.path())
            .await
            .unwrap()
            .authenticated());
        // The fake peer's private marker is deliberately outside the remounts.
        assert!(!probe_protected(&binary, home.path()).await.unwrap_or(false));
        assert!(root.path().join("connected").exists());
        assert!(protected_sso_message().contains("BOB_PROTECTED_SSO_UNAVAILABLE"));
    }
    #[test]
    fn logout_command_quotes_the_installation_and_removes_api_key_overrides() {
        let command = logout_shell_command(Path::new("/a folder/Bob's/bin/bob"));
        assert!(command.contains("'\\''"));
        assert!(command.contains("env -u BOB_API_KEY -u BOBSHELL_API_KEY"));
        assert!(command.ends_with(" /logout"));
        assert!(!command.contains("rm "));
        assert!(!command.contains("/login "));
    }
    #[tokio::test]
    #[ignore = "Official Bob 2.2 migration of an expired synthetic session. Only temporary HOME; BOB_WORK_ACP_OFFICIAL_BUNDLE and BOB_WORK_NATIVE_PROBE_NODE required."]
    async fn official_expired_shared_store_is_migrated_and_never_marked_ready() {
        let root = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let node = std::env::var("BOB_WORK_NATIVE_PROBE_NODE").unwrap();
        let bundle = std::env::var("BOB_WORK_ACP_OFFICIAL_BUNDLE").unwrap();
        let quote = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
        let binary = root.path().join("bob");
        std::fs::write(
            &binary,
            format!(
                "#!/bin/sh\nexport BOB_FORCE_FILE_STORAGE=true\nexec {} {} \"$@\"\n",
                quote(&node),
                quote(&bundle)
            ),
        )
        .unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let settings = home.path().join(".bob/settings");
        std::fs::create_dir_all(&settings).unwrap();
        let legacy = json!({"bob.auth.tokens-https://api.us-east.bob.ibm.com":json!({"token":"expired-fixture","accessToken":"expired-fixture","refreshToken":"","userId":"fixture","expiresAt":1}).to_string()});
        std::fs::write(settings.join("auth-secrets.json"), legacy.to_string()).unwrap();
        let status = probe_at(&binary, home.path()).await.unwrap();
        assert!(!status.authenticated());
        assert!(status.login_supported);
        assert_eq!(status.shared_storage, "ibm_encrypted_shared");
        assert!(settings.join("secrets.enc").exists());
        assert!(settings.join("auth-secrets.json.migrated").exists());
        let mut peer = Peer::spawn(&binary, home.path(), root.path()).unwrap();
        peer.initialize().await.unwrap();
        let logout = peer.request("logout", "logout", json!({})).await.unwrap();
        peer.close().await;
        assert_eq!(logout["error"]["code"], -32601);
        if let Ok(path) = std::env::var("BOB_WORK_P4_NATIVE_RESULT") {
            std::fs::write(path,json!({"officialVersion":"2.2.0","expiredSessionRefused":true,"migrationNativeEncrypted":true,"ssoAdvertised":true,"acpLogoutSupported":false,"hostCredentialsModified":false}).to_string()).unwrap();
        }
    }
}
