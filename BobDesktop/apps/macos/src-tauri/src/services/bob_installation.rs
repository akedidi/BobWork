//! Bob Work-owned, side-by-side installations of the official @ibm/bob package.
//!
//! Only this module's installation directory is written. In particular, .bob,
//! the application database and externally installed CLIs are never migrated,
//! removed or restored. Activation is a single atomic state-file replacement.

use crate::error::{AppError, AppResult};
use crate::services::bob::{output_with_timeout, BobService};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const PACKAGE: &str = "@ibm/bob";
const REGISTRY: &str = "https://registry.npmjs.org/";
static RELEASE_CACHE: Mutex<Option<(Release, Instant)>> = Mutex::new(None);
static OPERATION: OnceLock<Mutex<()>> = OnceLock::new();

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledShell {
    pub version: String,
    pub path: PathBuf,
    pub managed: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct InstallationState {
    active: Option<InstalledShell>,
    previous: Option<InstalledShell>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BobInstallationStatus {
    pub package_name: String,
    pub installed_version: Option<String>,
    pub available_version: Option<String>,
    pub update_available: bool,
    pub previous_version: Option<String>,
    pub rollback_available: bool,
    pub managed: bool,
    pub can_manage: bool,
    pub checked_at: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct Release {
    name: String,
    version: String,
    #[serde(skip)]
    checked_at: String,
}

fn failure(message: impl Into<String>) -> AppError {
    AppError::BobExecutionFailed(message.into())
}

pub fn operation_guard() -> AppResult<std::sync::MutexGuard<'static, ()>> {
    OPERATION
        .get_or_init(|| Mutex::new(()))
        .try_lock()
        .map_err(|_| failure("Une installation de Bob Shell est en cours. Réessayez après sa fin."))
}

#[derive(Clone)]
pub struct BobInstallationManager {
    root: PathBuf,
    home: PathBuf,
}

impl BobInstallationManager {
    pub fn new() -> AppResult<Self> {
        let home = dirs::home_dir().ok_or_else(|| failure("Dossier utilisateur introuvable."))?;
        Ok(Self::for_home(&home))
    }

    fn for_home(home: &Path) -> Self {
        Self {
            root: home.join(".local/share/bob-work/bob-shell"),
            home: home.into(),
        }
    }

    fn read_state(&self) -> AppResult<InstallationState> {
        match fs::read(self.root.join("installation.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| {
                failure("L’état des installations Bob Shell est illisible. Aucun fichier n’a été modifié.")
            }),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(InstallationState::default()),
            Err(error) => Err(error.into()),
        }
    }

    fn write_state(&self, state: &InstallationState) -> AppResult<()> {
        fs::create_dir_all(&self.root)?;
        let mut pending = tempfile::NamedTempFile::new_in(&self.root)?;
        pending.write_all(&serde_json::to_vec_pretty(state)?)?;
        pending.as_file().sync_all()?;
        pending
            .persist(self.root.join("installation.json"))
            .map_err(|error| failure(error.to_string()))?;
        Ok(())
    }

    /// File locks also protect against another Bob Work process (e.g. a helper).
    fn lock(&self) -> AppResult<File> {
        fs::create_dir_all(&self.root)?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.root.join("operation.lock"))?;
        lock.try_lock()
            .map_err(|_| failure("Une autre application met Bob Shell à jour."))?;
        Ok(lock)
    }

    pub fn active_binary(&self) -> AppResult<Option<PathBuf>> {
        let state = self.read_state()?;
        Ok(state
            .active
            .filter(|shell| shell.path.is_file())
            .map(|shell| shell.path))
    }

    /// Native optional dependencies sit beside @ibm/bob (or in pnpm's store).
    /// Permit reads of this one immutable installation, not a global module
    /// directory or the user's other Bob Work data.
    pub fn runtime_root(&self, executable: &Path) -> Option<PathBuf> {
        let versions = self.root.join("versions").canonicalize().ok()?;
        let executable = executable.canonicalize().ok()?;
        let relative = executable.strip_prefix(&versions).ok()?;
        let version_directory = relative.components().next()?;
        let root = versions.join(version_directory.as_os_str());
        (root.join("node_modules/@ibm/bob/package.json").is_file()).then_some(root)
    }

    pub fn status(
        &self,
        installed: Option<InstalledShell>,
        check_updates: bool,
    ) -> AppResult<BobInstallationStatus> {
        let state = self.read_state()?;
        let mut error = None;
        if check_updates {
            if let Err(reason) = Self::latest_release() {
                error = Some(reason.to_string());
            }
        }
        let release = RELEASE_CACHE
            .lock()
            .ok()
            .and_then(|cache| cache.as_ref().map(|(release, _)| release.clone()));
        let managed = installed.as_ref().is_some_and(|shell| {
            state
                .active
                .as_ref()
                .is_some_and(|active| active.managed && active.path == shell.path)
        });
        let previous = state.previous.filter(|shell| shell.path.is_file());
        let can_manage = std::env::var_os("BOB_WORK_BOB_PATH").is_none();
        if !can_manage {
            error = Some("Le chemin BOB_WORK_BOB_PATH est imposé. Retirez ce réglage pour utiliser les versions gérées par Bob Work.".into());
        }
        Ok(BobInstallationStatus {
            package_name: PACKAGE.into(),
            update_available: match (&installed, &release) {
                (Some(installed), Some(release)) => is_newer(&release.version, &installed.version),
                _ => false,
            },
            installed_version: installed.map(|shell| shell.version),
            available_version: release.as_ref().map(|release| release.version.clone()),
            rollback_available: managed && can_manage && previous.is_some(),
            previous_version: previous.map(|shell| shell.version),
            managed,
            can_manage,
            checked_at: release.map(|release| release.checked_at),
            error,
        })
    }

    fn latest_release() -> AppResult<Release> {
        let release = fetch_release("latest")?;
        *RELEASE_CACHE
            .lock()
            .map_err(|_| failure("Vérification de version indisponible."))? =
            Some((release.clone(), Instant::now()));
        Ok(release)
    }

    pub fn install(
        &self,
        requested: Option<&str>,
        previous: Option<InstalledShell>,
    ) -> AppResult<()> {
        Self::ensure_managed_path()?;
        let release = match requested {
            Some(version) => {
                validate_version(version)?;
                fetch_release(version)?
            }
            None => Self::latest_release()?,
        };
        BobService::prepare_runtime_path();
        let installer = PackageInstaller::detect()?;
        let node = which::which("node")
            .map_err(|_| failure("Installez Node.js 24 ou ultérieur pour installer Bob Shell."))?;
        let mut node_check = Command::new(&node);
        node_check.arg("--version");
        let output = output_with_timeout(&mut node_check, Duration::from_secs(10))
            .filter(|output| output.status.success())
            .ok_or_else(|| failure("Node.js ne répond pas."))?;
        let node_version = String::from_utf8_lossy(&output.stdout)
            .trim()
            .trim_start_matches('v')
            .to_string();
        if Version::parse(&node_version).map_or(true, |version| version.major < 24) {
            return Err(failure("Bob Shell nécessite Node.js 24 ou ultérieur."));
        }
        self.install_using(&release.version, previous, |destination| {
            let mut command = installer.command(destination, &release.version);
            command
                .env("HOME", &self.home)
                .env("USERPROFILE", &self.home);
            let output =
                output_with_timeout(&mut command, Duration::from_secs(600)).ok_or_else(|| {
                    failure(
                        "L’installation de Bob Shell a expiré. La version précédente reste active.",
                    )
                })?;
            if !output.status.success() {
                let detail = BobService::redact_secrets(&String::from_utf8_lossy(&output.stderr));
                return Err(failure(format!(
                    "Installation de @ibm/bob impossible. La version précédente reste active. {}",
                    detail.chars().take(2000).collect::<String>()
                )));
            }
            Ok(())
        })
    }

    fn install_using(
        &self,
        version: &str,
        previous: Option<InstalledShell>,
        prepare: impl FnOnce(&Path) -> AppResult<()>,
    ) -> AppResult<()> {
        let _lock = self.lock()?;
        let state = self.read_state()?;
        // A repeated click must not overwrite the previous-version reference.
        if let Some(active) = state
            .active
            .as_ref()
            .filter(|shell| shell.managed && shell.version == version && shell.path.is_file())
        {
            validate_binary(&active.path, version)?;
            return Ok(());
        }
        fs::create_dir_all(self.root.join("versions"))?;
        let staging = tempfile::Builder::new()
            .prefix(".install-")
            .tempdir_in(&self.root)?;
        fs::write(
            staging.path().join("package.json"),
            b"{\"name\":\"bob-work-shell-runtime\",\"private\":true,\"allowScripts\":{\"@officecli/officecli\":true}}",
        )?;
        prepare(staging.path())?;
        let binary = validate_package(&staging.path().join("node_modules/@ibm/bob"), version)?;
        validate_binary(&binary, version)?;
        validate_headless_support(&binary)?;
        self.activate_staging(
            staging,
            version,
            state
                .active
                .filter(|shell| shell.path.is_file())
                .or(previous),
        )
    }

    fn activate_staging(
        &self,
        staging: tempfile::TempDir,
        version: &str,
        previous: Option<InstalledShell>,
    ) -> AppResult<()> {
        let destination =
            self.root
                .join("versions")
                .join(format!("{}-{}", version, uuid::Uuid::new_v4()));
        fs::rename(staging.path(), &destination)?;
        let state = InstallationState {
            active: Some(InstalledShell {
                version: version.into(),
                path: destination.join("node_modules/@ibm/bob/dist/bob.js"),
                managed: true,
            }),
            previous,
        };
        let check = validate_binary(&state.active.as_ref().unwrap().path, version)
            .and_then(|_| self.write_state(&state));
        if let Err(error) = check {
            let _ = fs::remove_dir_all(destination);
            return Err(error);
        }
        Ok(())
    }

    pub fn rollback(&self) -> AppResult<()> {
        Self::ensure_managed_path()?;
        BobService::prepare_runtime_path();
        let _lock = self.lock()?;
        let mut state = self.read_state()?;
        let previous = state
            .previous
            .as_ref()
            .ok_or_else(|| failure("Aucune version précédente disponible."))?;
        validate_binary(&previous.path, &previous.version)?;
        std::mem::swap(&mut state.active, &mut state.previous);
        self.write_state(&state)
    }

    /// Forget the active managed installation without touching user data or an
    /// external CLI. Retained package directories can still serve a rollback.
    pub fn uninstall(&self) -> AppResult<()> {
        Self::ensure_managed_path()?;
        let _lock = self.lock()?;
        let mut state = self.read_state()?;
        if state.active.as_ref().is_none_or(|shell| !shell.managed) {
            return Err(failure("Cette installation est gérée à l’extérieur de Bob Work. Utilisez son gestionnaire de paquets pour la supprimer."));
        }
        state.active = state
            .previous
            .take()
            .filter(|shell| !shell.managed && shell.path.is_file());
        self.write_state(&state)
    }

    fn ensure_managed_path() -> AppResult<()> {
        if std::env::var_os("BOB_WORK_BOB_PATH").is_some() {
            return Err(failure("BOB_WORK_BOB_PATH impose un autre exécutable. Retirez ce réglage avant de gérer Bob Shell depuis Bob Work."));
        }
        Ok(())
    }
}

fn validate_version(version: &str) -> AppResult<Version> {
    Version::parse(version)
        .ok()
        .filter(|version| version.pre.is_empty() && version.build.is_empty())
        .ok_or_else(|| failure("Version stable Bob Shell invalide."))
}

fn is_newer(available: &str, installed: &str) -> bool {
    match (validate_version(available), Version::parse(installed)) {
        (Ok(available), Ok(installed)) => available > installed,
        _ => false,
    }
}

fn fetch_release(selector: &str) -> AppResult<Release> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(25))
        .build()
        .map_err(|error| failure(error.to_string()))?;
    let mut release: Release = client.get(format!("{REGISTRY}@ibm%2fbob/{selector}"))
        .send().and_then(reqwest::blocking::Response::error_for_status)
        .and_then(reqwest::blocking::Response::json)
        .map_err(|_| failure("Impossible de vérifier la version officielle de @ibm/bob. Vérifiez votre connexion et réessayez."))?;
    validate_version(&release.version)?;
    if release.name != PACKAGE || (selector != "latest" && selector != release.version) {
        return Err(failure(
            "Le registre n’a pas renvoyé le paquet Bob Shell attendu.",
        ));
    }
    release.checked_at = chrono::Utc::now().to_rfc3339();
    Ok(release)
}

enum PackageInstaller {
    Npm(PathBuf),
    Pnpm(PathBuf),
}

impl PackageInstaller {
    fn detect() -> AppResult<Self> {
        which::which("npm").map(Self::Npm).or_else(|_| which::which("pnpm").map(Self::Pnpm))
            .map_err(|_| failure("Installez npm ou pnpm avec Node.js pour installer le paquet officiel @ibm/bob."))
    }

    fn command(&self, destination: &Path, version: &str) -> Command {
        let mut command = match self {
            Self::Npm(path) => {
                let mut command = Command::new(path);
                command
                    .args(["install", "--prefix"])
                    .arg(destination)
                    .args([
                        "--no-audit",
                        "--no-fund",
                        "--no-package-lock",
                        "--save-exact",
                    ]);
                command
            }
            Self::Pnpm(path) => {
                let mut command = Command::new(path);
                command.arg("--dir").arg(destination).args([
                    "--ignore-workspace",
                    "add",
                    "--save-exact",
                    "--allow-build=@officecli/officecli",
                ]);
                command
            }
        };
        // Exact versions and an explicit public registry; npm/pnpm verify the
        // registry's package integrity, including optional native dependencies.
        command
            .arg(format!("--registry={REGISTRY}"))
            .arg(format!("{PACKAGE}@{version}"))
            .current_dir(destination);
        command
    }
}

fn validate_package(package_root: &Path, expected: &str) -> AppResult<PathBuf> {
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(package_root.join("package.json"))?)?;
    if manifest["name"] != PACKAGE
        || manifest["version"] != expected
        || manifest["bin"]["bob"] != "dist/bob.js"
    {
        return Err(failure(
            "Le paquet installé ne correspond pas à la version officielle demandée.",
        ));
    }
    let binary = package_root.join("dist/bob.js");
    if !binary.is_file() {
        return Err(failure("Le paquet Bob Shell est incomplet."));
    }
    Ok(binary)
}

fn validate_binary(binary: &Path, expected: &str) -> AppResult<()> {
    if !binary.is_file() {
        return Err(failure("L’exécutable Bob Shell est introuvable."));
    }
    // Probes never load or migrate the user's .bob configuration.
    let probe_home = tempfile::tempdir()?;
    let mut command = Command::new(binary);
    command
        .arg("--version")
        .current_dir(probe_home.path())
        .env("HOME", probe_home.path())
        .env("USERPROFILE", probe_home.path())
        .env("XDG_CONFIG_HOME", probe_home.path().join("config"))
        .env_remove("BOB_API_KEY")
        .env_remove("BOBSHELL_API_KEY");
    let output = output_with_timeout(&mut command, Duration::from_secs(20))
        .filter(|output| output.status.success())
        .ok_or_else(|| {
            failure("Bob Shell n’a pas réussi sa vérification. La version active est conservée.")
        })?;
    let text = String::from_utf8_lossy(&output.stdout);
    let matches = text
        .split_whitespace()
        .any(|word| word.trim_start_matches('v') == expected);
    if !matches {
        return Err(failure(
            "La version exécutée de Bob Shell ne correspond pas à la version demandée.",
        ));
    }
    Ok(())
}

fn validate_headless_support(binary: &Path) -> AppResult<()> {
    let probe_home = tempfile::tempdir()?;
    let mut command = Command::new(binary);
    command
        .args(["run", "--help"])
        .current_dir(probe_home.path())
        .env("HOME", probe_home.path())
        .env("USERPROFILE", probe_home.path())
        .env("XDG_CONFIG_HOME", probe_home.path().join("config"))
        .env_remove("BOB_API_KEY")
        .env_remove("BOBSHELL_API_KEY");
    let output = output_with_timeout(&mut command, Duration::from_secs(20))
        .filter(|output| output.status.success())
        .ok_or_else(|| failure("Cette version de Bob Shell ne répond pas aux vérifications de compatibilité. La version active est conservée."))?;
    let help = String::from_utf8_lossy(&output.stdout);
    if !["stream-json", "--resume", "--workspace"]
        .iter()
        .all(|flag| help.contains(flag))
    {
        return Err(failure("Cette version de Bob Shell ne fournit pas les fonctions de conversation et de reprise requises par Bob Work. La version active est conservée."));
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn fake_package(root: &Path, version: &str) -> AppResult<()> {
        let package = root.join("node_modules/@ibm/bob");
        fs::create_dir_all(package.join("dist"))?;
        fs::write(
            package.join("package.json"),
            serde_json::to_vec(&serde_json::json!({
                "name": PACKAGE, "version": version, "bin": { "bob": "dist/bob.js" }
            }))?,
        )?;
        let binary = package.join("dist/bob.js");
        fs::write(&binary, format!("#!/bin/sh\nif [ \"$1\" = run ]; then echo 'stream-json --resume --workspace'; else printf '%s\\n' '{version}'; fi\n"))?;
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o755))?;
        Ok(())
    }

    fn preserved_data(home: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        [
            (".bob/settings/settings.json", "{\"locale\":\"fr\"}"),
            (
                ".bob/settings/mcp.json",
                "{\"mcpServers\":{\"existing\":{}}}",
            ),
            (".bob/skills/personal/SKILL.md", "Existing personal skill"),
            (
                ".bob/tasks/old-task/history.json",
                "{\"taskId\":\"keep-this-resume-id\"}",
            ),
            (
                "Library/Application Support/Bob Work/bob-work.db",
                "Existing conversations",
            ),
        ]
        .into_iter()
        .map(|(name, value)| {
            let path = home.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, value).unwrap();
            (path, value.as_bytes().to_vec())
        })
        .collect()
    }

    fn assert_preserved(data: &[(PathBuf, Vec<u8>)]) {
        for (path, expected) in data {
            assert_eq!(&fs::read(path).unwrap(), expected, "{}", path.display());
        }
    }

    #[test]
    fn stable_versions_are_compared_numerically_and_selectors_are_rejected() {
        assert!(is_newer("2.10.0", "2.2.0"));
        assert!(!is_newer("2.2.0", "2.10.0"));
        for invalid in ["latest", "^2.2", "2.2.0;id", "2.2.0-beta.1", "2.2.0+build"] {
            assert!(validate_version(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn update_rollback_and_repeated_install_keep_data_and_resume_identifiers() {
        let home = tempfile::tempdir().unwrap();
        let data = preserved_data(home.path());
        let manager = BobInstallationManager::for_home(home.path());
        manager
            .install_using("2.0.9", None, |dir| fake_package(dir, "2.0.9"))
            .unwrap();
        let old = manager.active_binary().unwrap().unwrap();
        manager
            .install_using("2.2.0", None, |dir| fake_package(dir, "2.2.0"))
            .unwrap();
        let new = manager.active_binary().unwrap().unwrap();
        assert_ne!(old, new);
        assert!(old.is_file());
        let before = fs::read(manager.root.join("installation.json")).unwrap();
        manager
            .install_using("2.2.0", None, |_| panic!("same version should be reused"))
            .unwrap();
        assert_eq!(
            before,
            fs::read(manager.root.join("installation.json")).unwrap()
        );
        let mut installed = manager.read_state().unwrap().active.unwrap();
        // The caller only knows the detection result, not package ownership.
        installed.managed = false;
        let status = manager.status(Some(installed), false).unwrap();
        assert!(status.managed && status.rollback_available);
        assert_eq!(status.previous_version.as_deref(), Some("2.0.9"));
        manager.rollback().unwrap();
        assert_eq!(manager.active_binary().unwrap().unwrap(), old);
        manager.rollback().unwrap();
        assert_eq!(manager.active_binary().unwrap().unwrap(), new);
        assert_preserved(&data);
    }

    #[test]
    fn failed_or_incomplete_install_never_changes_active_version() {
        let home = tempfile::tempdir().unwrap();
        let data = preserved_data(home.path());
        let manager = BobInstallationManager::for_home(home.path());
        manager
            .install_using("2.0.9", None, |dir| fake_package(dir, "2.0.9"))
            .unwrap();
        let before = fs::read(manager.root.join("installation.json")).unwrap();
        assert!(manager
            .install_using("2.2.0", None, |_| Err(failure("network failure")))
            .is_err());
        assert!(manager.install_using("2.2.0", None, |_| Ok(())).is_err());
        assert!(manager
            .install_using("2.2.0", None, |dir| fake_package(dir, "2.1.0"))
            .is_err());
        assert_eq!(
            before,
            fs::read(manager.root.join("installation.json")).unwrap()
        );
        assert!(!fs::read_dir(&manager.root)
            .unwrap()
            .filter_map(Result::ok)
            .any(|entry| entry.file_name().to_string_lossy().starts_with(".install-")));
        assert_preserved(&data);
    }

    #[test]
    fn a_binary_that_reports_the_wrong_version_is_not_activated() {
        let home = tempfile::tempdir().unwrap();
        let manager = BobInstallationManager::for_home(home.path());
        let result = manager.install_using("2.2.0", None, |dir| {
            fake_package(dir, "2.2.0")?;
            fs::write(
                dir.join("node_modules/@ibm/bob/dist/bob.js"),
                "#!/bin/sh\necho 2.1.0\n",
            )?;
            Ok(())
        });
        assert!(result.is_err());
        assert!(manager.active_binary().unwrap().is_none());
    }

    #[test]
    fn a_version_without_resume_support_is_not_activated() {
        let home = tempfile::tempdir().unwrap();
        let manager = BobInstallationManager::for_home(home.path());
        let result = manager.install_using("2.2.0", None, |dir| {
            fake_package(dir, "2.2.0")?;
            fs::write(
                dir.join("node_modules/@ibm/bob/dist/bob.js"),
                "#!/bin/sh\necho 2.2.0\n",
            )?;
            Ok(())
        });
        assert!(result.is_err());
        assert!(manager.active_binary().unwrap().is_none());
    }

    #[test]
    fn an_external_installation_is_retained_and_can_be_reactivated() {
        let home = tempfile::tempdir().unwrap();
        let manager = BobInstallationManager::for_home(home.path());
        fake_package(&home.path().join("external"), "2.0.7").unwrap();
        let old = home
            .path()
            .join("external/node_modules/@ibm/bob/dist/bob.js");
        let previous = InstalledShell {
            version: "2.0.7".into(),
            path: old.clone(),
            managed: false,
        };
        let bytes = fs::read(&old).unwrap();
        manager
            .install_using("2.2.0", Some(previous), |dir| fake_package(dir, "2.2.0"))
            .unwrap();
        assert_eq!(fs::read(&old).unwrap(), bytes);
        manager.rollback().unwrap();
        assert_eq!(manager.active_binary().unwrap().unwrap(), old);
    }

    #[test]
    fn missing_rollback_binary_leaves_current_state_untouched() {
        let home = tempfile::tempdir().unwrap();
        let manager = BobInstallationManager::for_home(home.path());
        manager
            .install_using("2.0.9", None, |dir| fake_package(dir, "2.0.9"))
            .unwrap();
        let old = manager.active_binary().unwrap().unwrap();
        manager
            .install_using("2.2.0", None, |dir| fake_package(dir, "2.2.0"))
            .unwrap();
        fs::remove_file(old).unwrap();
        let before = fs::read(manager.root.join("installation.json")).unwrap();
        assert!(manager.rollback().is_err());
        assert_eq!(
            before,
            fs::read(manager.root.join("installation.json")).unwrap()
        );
    }

    #[test]
    fn file_lock_excludes_other_installers_and_is_released_on_drop() {
        let home = tempfile::tempdir().unwrap();
        let manager = BobInstallationManager::for_home(home.path());
        let lock = manager.lock().unwrap();
        assert!(manager.lock().is_err());
        drop(lock);
        assert!(manager.lock().is_ok());
    }

    #[test]
    fn corrupt_state_is_reported_without_overwriting_it() {
        let home = tempfile::tempdir().unwrap();
        let manager = BobInstallationManager::for_home(home.path());
        fs::create_dir_all(&manager.root).unwrap();
        fs::write(manager.root.join("installation.json"), "corrupt").unwrap();
        assert!(manager
            .install_using("2.2.0", None, |dir| fake_package(dir, "2.2.0"))
            .is_err());
        assert_eq!(
            fs::read_to_string(manager.root.join("installation.json")).unwrap(),
            "corrupt"
        );
    }

    #[test]
    fn package_managers_pin_the_official_package_and_registry_without_global_writes() {
        for installer in [
            PackageInstaller::Npm("npm".into()),
            PackageInstaller::Pnpm("pnpm".into()),
        ] {
            let command = installer.command(Path::new("/private/test install"), "2.2.0");
            let args = command
                .get_args()
                .map(|value| value.to_string_lossy())
                .collect::<Vec<_>>();
            assert!(args.iter().any(|arg| arg == "@ibm/bob@2.2.0"));
            assert!(args
                .iter()
                .any(|arg| arg == "--registry=https://registry.npmjs.org/"));
            assert!(!args.iter().any(|arg| arg == "-g" || arg == "--global"));
            assert_eq!(
                command.get_current_dir(),
                Some(Path::new("/private/test install"))
            );
        }
    }

    #[test]
    fn removing_managed_version_preserves_external_installation_and_data() {
        let home = tempfile::tempdir().unwrap();
        let data = preserved_data(home.path());
        let manager = BobInstallationManager::for_home(home.path());
        fake_package(&home.path().join("external"), "2.0.7").unwrap();
        let old = home
            .path()
            .join("external/node_modules/@ibm/bob/dist/bob.js");
        manager
            .install_using(
                "2.2.0",
                Some(InstalledShell {
                    version: "2.0.7".into(),
                    path: old.clone(),
                    managed: false,
                }),
                |dir| fake_package(dir, "2.2.0"),
            )
            .unwrap();
        manager.uninstall().unwrap();
        assert_eq!(manager.active_binary().unwrap().unwrap(), old);
        assert!(manager.uninstall().is_err());
        assert_preserved(&data);
    }

    #[test]
    fn an_existing_bob_work_conversation_remains_resumable_after_update_and_rollback() {
        use crate::db::Database;
        use crate::models::task::CreateTaskInput;
        use crate::services::task::TaskService;
        let home = tempfile::tempdir().unwrap();
        let database_path = home.path().join("database.sqlite");
        let db = Database::new(&database_path).unwrap();
        db.run_migrations().unwrap();
        db.connection().execute_batch("INSERT INTO conversations (id,title,date) VALUES ('existing-chat','Existing Bob conversation','2026-12-01'); INSERT INTO messages (id,conversation_id,author,content,created_at) VALUES ('existing-message','existing-chat','user','Continue this conversation','2026-12-01');").unwrap();
        let tasks = TaskService::new();
        let task = tasks
            .create(
                &db,
                CreateTaskInput {
                    objective: "Existing task".into(),
                    project_id: None,
                    conversation_id: Some("existing-chat".into()),
                    mode: Some("agent".into()),
                    permission_policy: None,
                    budget: None,
                    max_time: None,
                    schedule_id: None,
                },
            )
            .unwrap();
        let run = tasks
            .start_run(&db, &task.id, "previous-shell-session")
            .unwrap();
        tasks
            .finish_cancelled_run(
                &db,
                &task.id,
                Some(&run.id),
                "Ready to resume",
                Some("native-task-to-resume"),
            )
            .unwrap();
        drop(db);

        let manager = BobInstallationManager::for_home(home.path());
        manager
            .install_using("2.0.9", None, |dir| fake_package(dir, "2.0.9"))
            .unwrap();
        manager
            .install_using("2.2.0", None, |dir| fake_package(dir, "2.2.0"))
            .unwrap();
        let assert_resume = || {
            let db = Database::new(&database_path).unwrap();
            assert_eq!(
                tasks
                    .latest_resumable_shell_task_id(&db, "existing-chat")
                    .unwrap()
                    .as_deref(),
                Some("native-task-to-resume")
            );
            let content: String = db
                .connection()
                .query_row(
                    "SELECT content FROM messages WHERE id='existing-message'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(content, "Continue this conversation");
        };
        assert_resume();
        manager.rollback().unwrap();
        assert_resume();
    }

    #[test]
    fn runtime_read_access_is_limited_to_one_managed_installation() {
        let home = tempfile::tempdir().unwrap();
        let manager = BobInstallationManager::for_home(home.path());
        manager
            .install_using("2.2.0", None, |dir| fake_package(dir, "2.2.0"))
            .unwrap();
        let binary = manager.active_binary().unwrap().unwrap();
        let runtime = manager.runtime_root(&binary).unwrap();
        assert!(binary.canonicalize().unwrap().starts_with(&runtime));
        assert!(runtime.join("node_modules/@ibm/bob/package.json").is_file());
        assert_ne!(runtime, manager.root);
        assert!(manager
            .runtime_root(Path::new("/usr/local/bin/bob"))
            .is_none());
    }

    #[test]
    #[ignore = "Downloads the official package with pnpm in an isolated home."]
    fn live_pnpm_install_preserves_data() {
        let home = tempfile::tempdir().unwrap();
        let data = preserved_data(home.path());
        let manager = BobInstallationManager::for_home(home.path());
        let installer = PackageInstaller::Pnpm(which::which("pnpm").unwrap());
        manager
            .install_using("2.2.0", None, |destination| {
                let mut command = installer.command(destination, "2.2.0");
                command
                    .env("HOME", home.path())
                    .env("USERPROFILE", home.path());
                let output = output_with_timeout(&mut command, Duration::from_secs(600)).unwrap();
                assert!(
                    output.status.success(),
                    "{}\n{}",
                    String::from_utf8_lossy(&output.stderr),
                    String::from_utf8_lossy(&output.stdout)
                );
                Ok(())
            })
            .unwrap();
        assert!(manager.active_binary().unwrap().unwrap().is_file());
        assert_preserved(&data);
    }

    #[test]
    #[ignore = "Downloads official packages; requires Node.js 24+ and npm or pnpm. Uses an isolated home."]
    fn live_official_update_and_rollback_preserve_existing_data() {
        let home = tempfile::tempdir().unwrap();
        let data = preserved_data(home.path());
        let manager = BobInstallationManager::for_home(home.path());
        manager.install(Some("2.0.9"), None).unwrap();
        let old = manager.active_binary().unwrap().unwrap();
        manager.install(Some("2.2.0"), None).unwrap();
        let new = manager.active_binary().unwrap().unwrap();
        let mut help = Command::new(&new);
        help.args(["run", "--help"])
            .env("HOME", home.path())
            .current_dir(home.path());
        let output = output_with_timeout(&mut help, Duration::from_secs(20)).unwrap();
        assert!(output.status.success());
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(text.contains("--resume"));
        assert!(text.contains("stream-json"));
        let commands =
            crate::services::bob_slash_commands::list_slash_commands(new.to_str(), Some("2.2.0"));
        for name in ["review", "rollback", "undo", "sandbox", "login", "logout"] {
            assert!(
                commands.iter().any(|command| command.name == name),
                "{name}"
            );
        }
        manager.rollback().unwrap();
        assert_eq!(manager.active_binary().unwrap().unwrap(), old);
        assert_preserved(&data);
    }
}
