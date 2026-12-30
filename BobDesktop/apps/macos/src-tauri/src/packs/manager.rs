use super::adapters::{self, walk};
use super::model::*;
use chrono::Utc;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

const MAX_FILES: usize = 20_000;
const MAX_BYTES: u64 = 512 * 1024 * 1024;

/// Accept the notation shown by Bob Work as well as ordinary GitHub links
/// pasted from a browser. Keeping one canonical source makes upgrades and
/// adapter selection deterministic.
pub fn normalize_pack_source(requested: &str) -> String {
    let trimmed = requested
        .trim()
        .trim_matches(|c: char| matches!(c, '<' | '>' | '(' | ')' | '[' | ']' | '"' | '\''));
    let lower = trimmed.to_ascii_lowercase();
    let github_prefix = [
        "https://github.com/",
        "http://github.com/",
        "https://www.github.com/",
        "http://www.github.com/",
    ]
    .into_iter()
    .find(|prefix| lower.starts_with(prefix));
    let Some(prefix) = github_prefix else {
        return trimmed.to_string();
    };
    let mut repo = &trimmed[prefix.len()..];
    repo = repo.split(['?', '#']).next().unwrap_or(repo);
    repo = repo.trim_end_matches('/');
    repo = repo.strip_suffix(".git").unwrap_or(repo);
    format!("github:{repo}")
}

pub struct ResolvedSource {
    pub root: PathBuf,
    pub source: PackSource,
    _temporary: Option<tempfile::TempDir>,
}

pub struct PackManager {
    home: PathBuf,
    skills_root: PathBuf,
}

#[derive(Debug)]
struct OperationLock(PathBuf);
impl Drop for OperationLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

impl PackManager {
    #[cfg(test)]
    pub(crate) fn for_test_home(home: PathBuf) -> Self {
        let skills_root = home.join("skills");
        Self { home, skills_root }
    }

    pub fn from_environment(project: Option<&Path>, scope: &str) -> Result<Self, String> {
        let (home, skills_root) = if scope == "project" {
            let project = project
                .unwrap_or_else(|| Path::new("."))
                .canonicalize()
                .map_err(|e| e.to_string())?;
            (project.join(".bob-work"), project.join(".bob/skills"))
        } else if let Some(path) = std::env::var_os("BOB_WORK_HOME") {
            let home = PathBuf::from(path);
            let skills = home.join("skills");
            (home, skills)
        } else {
            let home = dirs::home_dir()
                .ok_or("Cannot determine home directory")?
                .join(".bob");
            let skills = home.join("skills");
            (home, skills)
        };
        Ok(Self { home, skills_root })
    }
    pub fn home(&self) -> &Path {
        &self.home
    }

    /// Resolve the immutable installed bundle root for services that need to
    /// validate bundle-relative resources (for example managed MCP servers).
    pub fn installed_bundle_dir(&self, pack: &InstalledPack) -> Result<PathBuf, String> {
        self.home
            .join("packs")
            .join(&pack.pack_id)
            .join(&pack.pack_version)
            .join("bundle")
            .canonicalize()
            .map_err(|error| error.to_string())
    }

    pub fn resolve(&self, requested: &str) -> Result<ResolvedSource, String> {
        let requested = normalize_pack_source(requested);
        if let Some(repo) = requested.strip_prefix("github:") {
            let (repo, requested_ref) = repo
                .split_once('@')
                .map_or((repo, None), |(repo, reference)| (repo, Some(reference)));
            if repo.split('/').count() != 2
                || repo.contains("..")
                || !repo
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_. /".contains(c))
                || requested_ref.is_some_and(|reference| {
                    reference.is_empty()
                        || reference.contains("..")
                        || !reference
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || "-._/".contains(c))
                })
            {
                return Err(
                    "GitHub source must be a GitHub URL or github:owner/repository[@tag-or-sha]"
                        .into(),
                );
            }
            let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
            let url = format!("https://github.com/{}.git", repo.replace(' ', ""));
            let output = Command::new("git")
                .args(["clone", "--depth", "1", "--no-tags", "--", &url])
                .arg(tmp.path().join("source"))
                .output()
                .map_err(|e| format!("git is required: {e}"))?;
            if !output.status.success() {
                return Err(format!(
                    "Unable to resolve {requested}: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                ));
            }
            let root = tmp.path().join("source");
            if let Some(reference) = requested_ref {
                let fetched = Command::new("git")
                    .args(["-C"])
                    .arg(&root)
                    .args(["fetch", "--depth", "1", "origin", reference])
                    .output()
                    .map_err(|e| e.to_string())?;
                if !fetched.status.success() {
                    return Err(format!(
                        "Unable to resolve ref `{reference}`: {}",
                        String::from_utf8_lossy(&fetched.stderr).trim()
                    ));
                }
                let checked = Command::new("git")
                    .args(["-C"])
                    .arg(&root)
                    .args(["checkout", "--detach", "FETCH_HEAD"])
                    .output()
                    .map_err(|e| e.to_string())?;
                if !checked.status.success() {
                    return Err(format!("Unable to checkout ref `{reference}`"));
                }
            }
            let commit = git_output(&root, &["rev-parse", "HEAD"]);
            Ok(ResolvedSource {
                root,
                source: PackSource {
                    requested: requested.clone(),
                    resolved_ref: requested_ref
                        .map(|reference| format!("{url}@{reference}"))
                        .unwrap_or(url),
                    commit,
                },
                _temporary: Some(tmp),
            })
        } else {
            let root = PathBuf::from(&requested)
                .canonicalize()
                .map_err(|e| format!("Invalid local pack source: {e}"))?;
            if !root.is_dir() {
                return Err("Pack source must be a directory".into());
            }
            let commit = git_output(&root, &["rev-parse", "HEAD"]);
            Ok(ResolvedSource {
                root: root.clone(),
                source: PackSource {
                    requested: requested.clone(),
                    resolved_ref: root.display().to_string(),
                    commit,
                },
                _temporary: None,
            })
        }
    }

    pub fn inspect(&self, resolved: &ResolvedSource) -> Result<CapabilityPack, String> {
        let adapter = adapters::select_adapter(&resolved.root, &resolved.source.requested);
        let mut pack = adapter.inspect(&resolved.root, resolved.source.clone())?;
        adapters::validate_execution_contracts(&pack)?;
        pack.warnings.extend(security_scan(&resolved.root)?);
        pack.warnings.sort();
        pack.warnings.dedup();
        Ok(pack)
    }

    pub fn plan(
        &self,
        resolved: &ResolvedSource,
        selection: &InstallSelection,
        dry_run: bool,
    ) -> Result<OperationPlan, String> {
        let mut pack = self.inspect(resolved)?;
        if let Some(blocked) = pack
            .warnings
            .iter()
            .find(|finding| finding.starts_with("blocked:"))
        {
            return Err(format!("Pack security validation failed: {blocked}"));
        }
        let discovered = pack.components.len();
        pack.components
            .retain(|component| selection.includes(component));
        if pack.components.is_empty() {
            return Err("The installation selection contains no components".into());
        }
        let (file_count, total_bytes, executables) = inventory(&resolved.root)?;
        let sensitive = pack
            .permissions
            .iter()
            .filter(|p| is_sensitive(p))
            .cloned()
            .collect();
        let selected_component_count = pack.components.len();
        Ok(OperationPlan {
            operation: "install".into(),
            destination: self.version_dir(&pack).display().to_string(),
            pack,
            file_count,
            total_bytes,
            executable_files: executables,
            sensitive_permissions: sensitive,
            selected_component_count,
            excluded_component_count: discovered.saturating_sub(selected_component_count),
            selection: selection.clone(),
            dry_run,
        })
    }

    pub fn install(
        &self,
        resolved: &ResolvedSource,
        selection: &InstallSelection,
        dry_run: bool,
    ) -> Result<OperationPlan, String> {
        let plan = self.plan(resolved, selection, dry_run)?;
        if dry_run {
            return Ok(plan);
        }
        let _lock = self.acquire_lock()?;
        fs::create_dir_all(self.home.join("packs")).map_err(|e| e.to_string())?;
        let destination = PathBuf::from(&plan.destination);
        if destination.exists() {
            let installed = read_installed(&destination)?;
            if installed.commit == plan.pack.source.commit {
                return Ok(plan);
            }
            return Err(format!(
                "Pack version already exists at {}",
                destination.display()
            ));
        }
        let parent = destination.parent().ok_or("Invalid pack destination")?;
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let staging = parent.join(format!(".install-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&staging).map_err(|e| e.to_string())?;
        let mut created_projections = Vec::new();
        let result: Result<(), String> = (|| {
            let bundle = staging.join("bundle");
            copy_tree(&resolved.root, &bundle)?;
            let files = hash_tree(&bundle, &plan.pack.id)?;
            created_projections = self.create_skill_projections(&plan.pack, &bundle)?;
            let manifest = InstalledPack {
                schema_version: 1,
                pack_id: plan.pack.id.clone(),
                pack_version: plan.pack.version.clone(),
                source: plan.pack.source.requested.clone(),
                resolved_ref: plan.pack.source.resolved_ref.clone(),
                commit: plan.pack.source.commit.clone(),
                installed_at: Utc::now().to_rfc3339(),
                profile: selection.profile.clone(),
                adapter: plan.pack.adapter.clone(),
                enabled: true,
                components: plan.pack.components.clone(),
                dependencies: plan.pack.dependencies.clone(),
                permissions: plan.pack.permissions.clone(),
                warnings: plan.pack.warnings.clone(),
                files,
                projections: created_projections.clone(),
            };
            write_json(&staging.join("manifest.json"), &manifest)?;
            fs::rename(&staging, &destination).map_err(|e| e.to_string())?;
            if let Err(error) = self.write_current(&manifest) {
                let _ = fs::remove_dir_all(&destination);
                return Err(error);
            }
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_dir_all(&staging);
            for projection in &created_projections {
                let path = PathBuf::from(&projection.path);
                let owner =
                    fs::read_to_string(path.join(".bob-work-pack-owner")).unwrap_or_default();
                if owner.starts_with(&format!("{}:{}:", plan.pack.id, plan.pack.version)) {
                    let _ = fs::remove_dir_all(path);
                }
            }
        }
        result?;
        Ok(plan)
    }

    /// Replace an installed pack without exposing a half-upgraded registry.
    /// Locally modified bundles/projections are never overwritten: callers
    /// must resolve those changes explicitly before retrying the upgrade.
    pub fn upgrade(
        &self,
        id: &str,
        resolved: &ResolvedSource,
        selection: &InstallSelection,
        dry_run: bool,
    ) -> Result<OperationPlan, String> {
        let plan = self.plan(resolved, selection, dry_run)?;
        let old = self.get(id)?;
        if plan.pack.id != old.pack_id {
            return Err(format!(
                "Resolved source changed pack identity from `{}` to `{}`",
                old.pack_id, plan.pack.id
            ));
        }
        if dry_run
            || (old.pack_version == plan.pack.version && old.commit == plan.pack.source.commit)
        {
            return Ok(plan);
        }
        let health = self.doctor(id)?;
        if health.get("healthy").and_then(Value::as_bool) != Some(true) {
            return Err(
                "Upgrade blocked because installed files or projections were modified; run doctor and preserve local changes first"
                    .into(),
            );
        }

        let _lock = self.acquire_lock()?;
        let upgrade_root = self
            .home
            .join("packs")
            .join(format!(".upgrade-{}", uuid::Uuid::new_v4()));
        let staged_version = upgrade_root.join("version");
        let staged_bundle = staged_version.join("bundle");
        let projection_backup = upgrade_root.join("projections");
        fs::create_dir_all(&staged_bundle).map_err(|e| e.to_string())?;
        copy_tree(&resolved.root, &staged_bundle)?;
        let files = hash_tree(&staged_bundle, &plan.pack.id)?;

        let mut moved_projections = Vec::new();
        let mut new_projections = Vec::new();
        let destination = PathBuf::from(&plan.destination);
        let old_version = self
            .home
            .join("packs")
            .join(&old.pack_id)
            .join(&old.pack_version);
        let old_version_backup = upgrade_root.join("old-version");
        let result: Result<(), String> = (|| {
            fs::create_dir_all(&projection_backup).map_err(|e| e.to_string())?;
            for (index, projection) in old.projections.iter().enumerate() {
                let path = PathBuf::from(&projection.path);
                if !path.exists() {
                    continue;
                }
                let backup = projection_backup.join(index.to_string());
                fs::rename(&path, &backup).map_err(|e| e.to_string())?;
                moved_projections.push((path, backup));
            }
            new_projections = self.create_skill_projections(&plan.pack, &staged_bundle)?;
            let manifest = InstalledPack {
                schema_version: 1,
                pack_id: plan.pack.id.clone(),
                pack_version: plan.pack.version.clone(),
                source: plan.pack.source.requested.clone(),
                resolved_ref: plan.pack.source.resolved_ref.clone(),
                commit: plan.pack.source.commit.clone(),
                installed_at: Utc::now().to_rfc3339(),
                profile: selection.profile.clone(),
                adapter: plan.pack.adapter.clone(),
                enabled: old.enabled,
                components: plan.pack.components.clone(),
                dependencies: plan.pack.dependencies.clone(),
                permissions: plan.pack.permissions.clone(),
                warnings: plan.pack.warnings.clone(),
                files,
                projections: new_projections.clone(),
            };
            if !manifest.enabled {
                self.set_projections_enabled(&manifest, false)?;
            }
            write_json(&staged_version.join("manifest.json"), &manifest)?;
            if destination.exists() {
                fs::rename(&destination, &old_version_backup).map_err(|e| e.to_string())?;
            }
            fs::create_dir_all(destination.parent().ok_or("Invalid pack destination")?)
                .map_err(|e| e.to_string())?;
            fs::rename(&staged_version, &destination).map_err(|e| e.to_string())?;
            self.write_current(&manifest)?;
            Ok(())
        })();

        if let Err(error) = result {
            for projection in &new_projections {
                let path = PathBuf::from(&projection.path);
                if path.exists() {
                    let _ = fs::remove_dir_all(path);
                }
            }
            for (path, backup) in moved_projections.iter().rev() {
                if backup.exists() && !path.exists() {
                    let _ = fs::rename(backup, path);
                }
            }
            if old_version_backup.exists() && !old_version.exists() {
                let _ = fs::rename(&old_version_backup, &old_version);
            }
            let _ = self.write_current(&old);
            let _ = fs::remove_dir_all(&upgrade_root);
            return Err(format!("Upgrade rolled back: {error}"));
        }

        if old_version != destination && old_version.exists() {
            fs::remove_dir_all(&old_version).map_err(|e| e.to_string())?;
        }
        let _ = fs::remove_dir_all(&upgrade_root);
        remove_if_empty(&self.home.join("packs").join(&old.pack_id));
        Ok(plan)
    }

    pub fn list(&self) -> Result<Vec<InstalledPack>, String> {
        let dir = self.home.join("packs/registry");
        if !dir.exists() {
            return Ok(vec![]);
        }
        let mut out = vec![];
        for e in fs::read_dir(dir).map_err(|e| e.to_string())? {
            let p = e.map_err(|e| e.to_string())?.path();
            if p.extension().and_then(|v| v.to_str()) == Some("json") {
                out.push(
                    serde_json::from_str(&fs::read_to_string(p).map_err(|e| e.to_string())?)
                        .map_err(|e| e.to_string())?,
                )
            }
        }
        out.sort_by(|a: &InstalledPack, b| a.pack_id.cmp(&b.pack_id));
        Ok(out)
    }
    pub fn get(&self, id: &str) -> Result<InstalledPack, String> {
        let p = self.registry_path(id);
        serde_json::from_str(
            &fs::read_to_string(p).map_err(|_| format!("Pack not installed: {id}"))?,
        )
        .map_err(|e| e.to_string())
    }
    pub fn component_instructions(
        &self,
        component_id: &str,
        expected_kind: ComponentKind,
    ) -> Result<(InstalledPack, PackComponent, String), String> {
        let pack_id = component_id
            .split_once('/')
            .map(|value| value.0)
            .ok_or("Component id must be <pack>/<component>")?;
        let pack = self.get(pack_id)?;
        if !pack.enabled {
            return Err(format!("Pack is disabled: {pack_id}"));
        }
        let component = pack
            .components
            .iter()
            .find(|component| component.id == component_id && component.kind == expected_kind)
            .cloned()
            .ok_or_else(|| format!("Component not found: {component_id}"))?;
        if component.source_path.is_empty() {
            return Err("Component has no readable instruction source".into());
        }
        let content = self.component_source(&pack, &component)?;
        Ok((pack, component, content))
    }

    /// Read an installed component while enforcing bundle containment. Unlike
    /// `component_instructions`, this also works for a disabled pack so the UI
    /// can keep its database projection consistent during enable/disable.
    pub fn component_source(
        &self,
        pack: &InstalledPack,
        component: &PackComponent,
    ) -> Result<String, String> {
        if component.source_path.is_empty() {
            return Err("Component has no readable instruction source".into());
        }
        let bundle = self.installed_bundle_dir(pack)?;
        let path = bundle
            .join(&component.source_path)
            .canonicalize()
            .map_err(|e| e.to_string())?;
        if !path.starts_with(&bundle) || !path.is_file() {
            return Err("Component source escapes the installed bundle".into());
        }
        let content = fs::read_to_string(path).map_err(|e| e.to_string())?;
        if content.len() > 256 * 1024 {
            return Err("Component source exceeds 256 KiB".into());
        }
        Ok(content)
    }
    pub fn set_enabled(
        &self,
        id: &str,
        enabled: bool,
        dry_run: bool,
    ) -> Result<InstalledPack, String> {
        let mut p = self.get(id)?;
        p.enabled = enabled;
        if !dry_run {
            let _lock = self.acquire_lock()?;
            self.set_projections_enabled(&p, enabled)?;
            self.write_current(&p)?
        }
        Ok(p)
    }
    pub fn doctor(&self, id: &str) -> Result<serde_json::Value, String> {
        if !self.registry_path(id).is_file() {
            return Ok(
                serde_json::json!({"packId":id,"installed":false,"healthy":true,"missing":[],"modified":[]}),
            );
        }
        let p = self.get(id)?;
        let root = self
            .home
            .join("packs")
            .join(&p.pack_id)
            .join(&p.pack_version)
            .join("bundle");
        let mut missing = vec![];
        let mut modified = vec![];
        for f in &p.files {
            let path = root.join(&f.path);
            if !path.is_file() {
                missing.push(f.path.clone())
            } else if hash_file(&path)? != f.sha256 {
                modified.push(f.path.clone())
            }
        }
        let mut broken_projections = Vec::new();
        for projection in &p.projections {
            let root = PathBuf::from(&projection.path);
            let broken = projection.files.iter().any(|file| {
                let path = if !p.enabled && file.path == "SKILL.md" {
                    root.join("SKILL.md.disabled")
                } else {
                    root.join(&file.path)
                };
                !path.is_file()
                    || hash_file(&path)
                        .map(|hash| hash != file.sha256)
                        .unwrap_or(true)
            });
            if broken {
                broken_projections.push(projection.component_id.clone());
            }
        }
        Ok(
            serde_json::json!({"packId":id,"installed":true,"healthy":missing.is_empty()&&modified.is_empty()&&broken_projections.is_empty(),"missing":missing,"modified":modified,"brokenProjections":broken_projections,"enabled":p.enabled,"commit":p.commit}),
        )
    }
    pub fn remove(&self, id: &str, dry_run: bool) -> Result<serde_json::Value, String> {
        if !self.registry_path(id).is_file() {
            return Ok(
                serde_json::json!({"operation":"remove","removed":false,"packId":id,"message":"Pack is not installed"}),
            );
        }
        let p = self.get(id)?;
        let version = self
            .home
            .join("packs")
            .join(&p.pack_id)
            .join(&p.pack_version);
        let health = self.doctor(id)?;
        if dry_run {
            return Ok(
                serde_json::json!({"operation":"remove","dryRun":true,"pack":p,"integrity":health}),
            );
        }
        let _lock = self.acquire_lock()?;
        if health.get("healthy").and_then(|v| v.as_bool()) == Some(false) {
            let backups = self.home.join("packs/backups");
            fs::create_dir_all(&backups).map_err(|e| e.to_string())?;
            let target = backups.join(format!(
                "{}-{}-{}",
                p.pack_id,
                p.pack_version,
                Utc::now().format("%Y%m%dT%H%M%SZ")
            ));
            fs::rename(&version, &target).map_err(|e| e.to_string())?;
        } else {
            fs::remove_dir_all(&version).map_err(|e| e.to_string())?
        }
        self.remove_projections(&p)?;
        fs::remove_file(self.registry_path(id)).map_err(|e| e.to_string())?;
        remove_if_empty(&self.home.join("packs").join(&p.pack_id));
        remove_if_empty(&self.skills_root);
        Ok(serde_json::json!({"operation":"remove","removed":id,"integrity":health}))
    }
    fn version_dir(&self, p: &CapabilityPack) -> PathBuf {
        self.home.join("packs").join(&p.id).join(&p.version)
    }
    fn acquire_lock(&self) -> Result<OperationLock, String> {
        let packs = self.home.join("packs");
        fs::create_dir_all(&packs).map_err(|e| e.to_string())?;
        let path = packs.join(".operation.lock");
        if path.exists() {
            let owner = fs::read_to_string(&path).unwrap_or_default();
            let pid = owner
                .split_whitespace()
                .find_map(|field| field.strip_prefix("pid="))
                .and_then(|value| value.parse::<u32>().ok());
            let alive = pid.is_some_and(|pid| {
                Command::new("kill")
                    .args(["-0", &pid.to_string()])
                    .status()
                    .map(|status| status.success())
                    .unwrap_or(false)
            });
            if !alive {
                fs::remove_file(&path)
                    .map_err(|e| format!("Cannot recover stale pack lock: {e}"))?;
            }
        }
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                use std::io::Write;
                writeln!(
                    file,
                    "pid={} acquired={}",
                    std::process::id(),
                    Utc::now().to_rfc3339()
                )
                .map_err(|e| e.to_string())?;
                Ok(OperationLock(path))
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                Err("Another pack operation is already running; retry after it completes".into())
            }
            Err(error) => Err(error.to_string()),
        }
    }
    fn registry_path(&self, id: &str) -> PathBuf {
        self.home
            .join("packs/registry")
            .join(format!("{}.json", safe_id(id)))
    }
    fn write_current(&self, p: &InstalledPack) -> Result<(), String> {
        let path = self.registry_path(&p.pack_id);
        fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
        let tmp = path.with_extension("json.tmp");
        write_json(&tmp, p)?;
        fs::rename(tmp, path).map_err(|e| e.to_string())
    }

    fn create_skill_projections(
        &self,
        pack: &CapabilityPack,
        bundle: &Path,
    ) -> Result<Vec<ManagedProjection>, String> {
        fs::create_dir_all(&self.skills_root).map_err(|e| e.to_string())?;
        let mut projections = Vec::new();
        for component in pack
            .components
            .iter()
            .filter(|c| c.kind == ComponentKind::Skill)
        {
            let source_file = bundle.join(&component.source_path);
            if source_file.file_name().and_then(|v| v.to_str()) != Some("SKILL.md")
                || !source_file.is_file()
            {
                continue;
            }
            let slug = safe_id(component.id.trim_start_matches(&format!("{}/", pack.id)));
            let target = self
                .skills_root
                .join(format!("{}--{}", safe_id(&pack.id), slug));
            let owner = format!("{}:{}:{}", pack.id, pack.version, component.id);
            if target.exists() {
                let existing =
                    fs::read_to_string(target.join(".bob-work-pack-owner")).unwrap_or_default();
                if existing.trim() != owner {
                    return Err(format!(
                        "Skill projection collision at {}",
                        target.display()
                    ));
                }
                projections.push(ManagedProjection {
                    component_id: component.id.clone(),
                    path: target.display().to_string(),
                    files: hash_tree(&target, &pack.id)?,
                });
                continue;
            }
            let staging = self
                .skills_root
                .join(format!(".pack-projection-{}", uuid::Uuid::new_v4()));
            copy_tree(source_file.parent().ok_or("Invalid skill path")?, &staging)?;
            fs::write(staging.join(".bob-work-pack-owner"), &owner).map_err(|e| e.to_string())?;
            let files = hash_tree(&staging, &pack.id)?;
            fs::rename(&staging, &target).map_err(|e| e.to_string())?;
            projections.push(ManagedProjection {
                component_id: component.id.clone(),
                path: target.display().to_string(),
                files,
            });
        }
        Ok(projections)
    }

    fn set_projections_enabled(&self, pack: &InstalledPack, enabled: bool) -> Result<(), String> {
        for projection in &pack.projections {
            let root = PathBuf::from(&projection.path);
            let active = root.join("SKILL.md");
            let disabled = root.join("SKILL.md.disabled");
            if enabled && !active.exists() && disabled.exists() {
                fs::rename(disabled, active).map_err(|e| e.to_string())?;
            } else if !enabled && active.exists() {
                fs::rename(active, disabled).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    fn remove_projections(&self, pack: &InstalledPack) -> Result<(), String> {
        for projection in &pack.projections {
            let root = PathBuf::from(&projection.path);
            if !root.exists() {
                continue;
            }
            let owner = fs::read_to_string(root.join(".bob-work-pack-owner")).unwrap_or_default();
            if !owner.starts_with(&format!("{}:{}:", pack.pack_id, pack.pack_version)) {
                continue;
            }
            let modified = projection.files.iter().any(|file| {
                let path = if !pack.enabled && file.path == "SKILL.md" {
                    root.join("SKILL.md.disabled")
                } else {
                    root.join(&file.path)
                };
                !path.is_file()
                    || hash_file(&path)
                        .map(|hash| hash != file.sha256)
                        .unwrap_or(true)
            });
            if modified {
                let backup_root = self.home.join("packs/backups/projections");
                fs::create_dir_all(&backup_root).map_err(|e| e.to_string())?;
                let target = backup_root.join(format!(
                    "{}-{}",
                    safe_id(&projection.component_id),
                    Utc::now().format("%Y%m%dT%H%M%SZ")
                ));
                fs::rename(&root, target).map_err(|e| e.to_string())?;
            } else {
                fs::remove_dir_all(root).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }
}

fn remove_if_empty(path: &Path) {
    if path
        .read_dir()
        .map(|mut entries| entries.next().is_none())
        .unwrap_or(false)
    {
        let _ = fs::remove_dir(path);
    }
}

fn inventory(root: &Path) -> Result<(usize, u64, Vec<String>), String> {
    let mut count = 0;
    let mut bytes = 0;
    let mut exec = vec![];
    walk(root, root, &mut |p, rel| {
        count += 1;
        if let Ok(m) = p.metadata() {
            bytes += m.len();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if m.permissions().mode() & 0o111 != 0 {
                    exec.push(rel)
                }
            }
        }
    })?;
    if count > MAX_FILES {
        return Err(format!("Pack exceeds {MAX_FILES} files"));
    }
    if bytes > MAX_BYTES {
        return Err(format!("Pack exceeds {} bytes", MAX_BYTES));
    }
    Ok((count, bytes, exec))
}
fn copy_tree(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    for entry in fs::read_dir(src).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name();
        if matches!(
            name.to_str(),
            Some(".git" | "node_modules" | "target" | ".venv")
        ) {
            continue;
        }
        let source = entry.path();
        if fs::symlink_metadata(&source)
            .map_err(|e| e.to_string())?
            .file_type()
            .is_symlink()
        {
            let target = source.canonicalize().map_err(|e| e.to_string())?;
            let canonical_source = src.canonicalize().map_err(|e| e.to_string())?;
            if !target.starts_with(&canonical_source) {
                return Err(format!("Symlink escapes the pack: {}", source.display()));
            }
            continue;
        }
        let target = dst.join(name);
        if source.is_dir() {
            copy_tree(&source, &target)?;
        } else {
            fs::copy(&source, &target).map_err(|e| format!("Copy {}: {e}", source.display()))?;
        }
    }
    Ok(())
}
fn hash_tree(root: &Path, owner: &str) -> Result<Vec<OwnedFile>, String> {
    let mut out = vec![];
    walk(root, root, &mut |p, rel| {
        if let Ok(hash) = hash_file(p) {
            out.push(OwnedFile {
                path: rel,
                sha256: hash,
                owner: owner.into(),
                projection: None,
            })
        }
    })?;
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}
fn hash_file(path: &Path) -> Result<String, String> {
    let mut f = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut h = Sha256::new();
    let mut b = [0; 65536];
    loop {
        let n = f.read(&mut b).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        h.update(&b[..n])
    }
    Ok(format!("{:x}", h.finalize()))
}
fn write_json(path: &Path, v: &impl serde::Serialize) -> Result<(), String> {
    fs::write(
        path,
        serde_json::to_vec_pretty(v).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
}
fn read_installed(dir: &Path) -> Result<InstalledPack, String> {
    serde_json::from_str(&fs::read_to_string(dir.join("manifest.json")).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())
}
fn git_output(root: &Path, args: &[&str]) -> Option<String> {
    Command::new("git")
        .args(["-C"])
        .arg(root)
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
}
fn is_sensitive(p: &str) -> bool {
    let p = p.to_ascii_lowercase();
    [
        "external-write",
        "computer-use",
        "browser",
        "webhook",
        "secret",
        "execute",
    ]
    .iter()
    .any(|v| p.contains(v))
}
fn security_scan(root: &Path) -> Result<Vec<String>, String> {
    let mut findings = Vec::new();
    walk(root, root, &mut |path, relative| {
        let lower = relative.to_ascii_lowercase();
        let filename = path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("");
        if filename == ".env" || matches!(filename, "id_rsa" | "id_ed25519") {
            findings.push(format!("blocked: possible secret file `{relative}`"));
            return;
        }
        let Ok(metadata) = path.metadata() else {
            return;
        };
        if metadata.len() > 1024 * 1024 {
            return;
        }
        let inspectable = matches!(
            path.extension()
                .and_then(|value| value.to_str())
                .map(|value| value.to_ascii_lowercase())
                .as_deref(),
            Some(
                "md" | "txt"
                    | "json"
                    | "yaml"
                    | "yml"
                    | "toml"
                    | "sh"
                    | "bash"
                    | "py"
                    | "js"
                    | "ts"
            )
        );
        if !inspectable {
            return;
        }
        let Ok(content) = fs::read_to_string(path) else {
            return;
        };
        if content.contains("-----BEGIN PRIVATE KEY-----")
            || content.contains("-----BEGIN OPENSSH PRIVATE KEY-----")
        {
            let fixture_like = lower.split('/').any(|segment| {
                matches!(
                    segment,
                    "test" | "tests" | "fixture" | "fixtures" | "examples"
                )
            });
            findings.push(format!(
                "{}: private key material in `{relative}`",
                if fixture_like { "review" } else { "blocked" }
            ));
        }
        let normalized = content.to_ascii_lowercase();
        for (needle, label) in [
            ("curl ", "network download command"),
            ("wget ", "network download command"),
            ("rm -rf /", "destructive root command"),
            ("sudo ", "privilege escalation command"),
            ("chmod 777", "overly broad permission command"),
        ] {
            if normalized.contains(needle)
                && !findings
                    .iter()
                    .any(|finding| finding.contains(label) && finding.contains(&lower))
            {
                findings.push(format!("review: {label} in `{relative}`"));
            }
        }
    })?;
    findings.sort();
    findings.dedup();
    Ok(findings)
}
fn safe_id(id: &str) -> String {
    id.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_browser_github_urls_to_pack_sources() {
        assert_eq!(
            normalize_pack_source("https://github.com/affaan-m/ecc"),
            "github:affaan-m/ecc"
        );
        assert_eq!(
            normalize_pack_source("https://github.com/affaan-m/ECC.git/?tab=readme"),
            "github:affaan-m/ECC"
        );
        assert_eq!(
            normalize_pack_source("github:affaan-m/ecc@main"),
            "github:affaan-m/ecc@main"
        );
    }
    #[test]
    fn install_doctor_remove() {
        let source = tempfile::tempdir().unwrap();
        fs::create_dir(source.path().join("demo")).unwrap();
        fs::write(
            source.path().join("demo/SKILL.md"),
            "---\nname: demo\n---\n",
        )
        .unwrap();
        let home = tempfile::tempdir().unwrap();
        let m = PackManager {
            home: home.path().into(),
            skills_root: home.path().join("skills"),
        };
        let r = m.resolve(source.path().to_str().unwrap()).unwrap();
        m.install(
            &r,
            &InstallSelection {
                profile: "core".into(),
                ..Default::default()
            },
            false,
        )
        .unwrap();
        let id = m.list().unwrap()[0].pack_id.clone();
        let installed = m.get(&id).unwrap();
        assert_eq!(installed.projections.len(), 1);
        assert!(Path::new(&installed.projections[0].path)
            .join("SKILL.md")
            .is_file());
        assert_eq!(m.doctor(&id).unwrap()["healthy"], true);
        m.remove(&id, false).unwrap();
        assert!(!Path::new(&installed.projections[0].path).exists());
        assert!(m.list().unwrap().is_empty())
    }

    #[test]
    fn upgrade_replaces_bundle_and_projection_transactionally() {
        let source = tempfile::tempdir().unwrap();
        fs::create_dir_all(source.path().join("skills/demo")).unwrap();
        fs::write(
            source.path().join("agent-plugin.json"),
            r#"{"$schema":"https://agent-plugins.org/schemas/1.0.0/plugin.schema.json","name":"demo-pack","version":"1.0.0","skills":[{"name":"demo","path":"skills/demo/SKILL.md"}],"mcpServers":{}}"#,
        )
        .unwrap();
        fs::write(
            source.path().join("skills/demo/SKILL.md"),
            "---\nname: demo\n---\nold\n",
        )
        .unwrap();
        let home = tempfile::tempdir().unwrap();
        let manager = PackManager::for_test_home(home.path().to_path_buf());
        let selection = InstallSelection {
            profile: "core".into(),
            ..Default::default()
        };
        let first = manager.resolve(source.path().to_str().unwrap()).unwrap();
        manager.install(&first, &selection, false).unwrap();

        fs::write(
            source.path().join("agent-plugin.json"),
            r#"{"$schema":"https://agent-plugins.org/schemas/1.0.0/plugin.schema.json","name":"demo-pack","version":"1.1.0","skills":[{"name":"demo","path":"skills/demo/SKILL.md"}],"mcpServers":{}}"#,
        )
        .unwrap();
        fs::write(
            source.path().join("skills/demo/SKILL.md"),
            "---\nname: demo\n---\nnew\n",
        )
        .unwrap();
        let second = manager.resolve(source.path().to_str().unwrap()).unwrap();
        manager
            .upgrade("demo-pack", &second, &selection, false)
            .unwrap();

        let installed = manager.get("demo-pack").unwrap();
        assert_eq!(installed.pack_version, "1.1.0");
        assert_eq!(manager.doctor("demo-pack").unwrap()["healthy"], true);
        assert!(
            fs::read_to_string(Path::new(&installed.projections[0].path).join("SKILL.md"))
                .unwrap()
                .contains("new")
        );
        assert!(!home.path().join("packs/demo-pack/1.0.0").exists());
    }

    #[test]
    fn upgrade_refuses_to_overwrite_local_modifications() {
        let source = tempfile::tempdir().unwrap();
        fs::create_dir_all(source.path().join("demo")).unwrap();
        fs::write(
            source.path().join("demo/SKILL.md"),
            "---\nname: demo\n---\n",
        )
        .unwrap();
        let home = tempfile::tempdir().unwrap();
        let manager = PackManager::for_test_home(home.path().to_path_buf());
        let selection = InstallSelection {
            profile: "core".into(),
            ..Default::default()
        };
        let resolved = manager.resolve(source.path().to_str().unwrap()).unwrap();
        manager.install(&resolved, &selection, false).unwrap();
        let installed = manager.list().unwrap().remove(0);
        fs::write(
            home.path()
                .join("packs")
                .join(&installed.pack_id)
                .join(&installed.pack_version)
                .join("bundle/demo/SKILL.md"),
            "locally changed",
        )
        .unwrap();
        fs::write(source.path().join("version.txt"), "upstream change").unwrap();
        // Force a different source revision in the planned pack by changing the
        // versioned manifest while keeping the installed identity.
        fs::write(
            source.path().join("plugin.json"),
            format!(
                "{{\"name\":\"{}\",\"version\":\"1.1.0\"}}",
                installed.pack_id
            ),
        )
        .unwrap();
        let updated = manager.resolve(source.path().to_str().unwrap()).unwrap();
        let error = manager
            .upgrade(&installed.pack_id, &updated, &selection, false)
            .unwrap_err();
        assert!(error.contains("modified"));
        assert_eq!(
            manager.get(&installed.pack_id).unwrap().pack_version,
            installed.pack_version
        );
    }

    #[test]
    fn inspection_reports_secrets_and_plan_blocks_them() {
        let source = tempfile::tempdir().unwrap();
        fs::create_dir(source.path().join("demo")).unwrap();
        fs::write(
            source.path().join("demo/SKILL.md"),
            "---\nname: demo\n---\n",
        )
        .unwrap();
        fs::write(source.path().join(".env"), "TOKEN=redacted-test-value").unwrap();
        let home = tempfile::tempdir().unwrap();
        let m = PackManager {
            home: home.path().into(),
            skills_root: home.path().join("skills"),
        };
        let resolved = m.resolve(source.path().to_str().unwrap()).unwrap();
        assert!(m
            .inspect(&resolved)
            .unwrap()
            .warnings
            .iter()
            .any(|warning| warning.starts_with("blocked:")));
        let selection = InstallSelection {
            profile: "core".into(),
            ..Default::default()
        };
        assert!(m
            .plan(&resolved, &selection, true)
            .unwrap_err()
            .contains("security"));
    }

    #[test]
    fn private_key_test_fixture_is_reported_without_blocking_install() {
        let source = tempfile::tempdir().unwrap();
        fs::create_dir_all(source.path().join("skills/demo")).unwrap();
        fs::create_dir_all(source.path().join("tests")).unwrap();
        fs::write(
            source.path().join("skills/demo/SKILL.md"),
            "---\nname: demo\n---\n",
        )
        .unwrap();
        fs::write(
            source.path().join("tests/key.test.js"),
            "const fixture = `-----BEGIN PRIVATE KEY-----`; ",
        )
        .unwrap();
        let home = tempfile::tempdir().unwrap();
        let manager = PackManager {
            home: home.path().into(),
            skills_root: home.path().join("skills"),
        };
        let resolved = manager.resolve(source.path().to_str().unwrap()).unwrap();
        let pack = manager.inspect(&resolved).unwrap();
        assert!(pack
            .warnings
            .iter()
            .any(|finding| finding.starts_with("review: private key")));
        assert!(manager
            .plan(
                &resolved,
                &InstallSelection {
                    profile: "core".into(),
                    ..Default::default()
                },
                true
            )
            .is_ok());
    }

    #[test]
    fn serializes_operations_and_recovers_stale_lock() {
        let home = tempfile::tempdir().unwrap();
        let manager = PackManager {
            home: home.path().into(),
            skills_root: home.path().join("skills"),
        };
        let first = manager.acquire_lock().unwrap();
        assert!(manager
            .acquire_lock()
            .unwrap_err()
            .contains("already running"));
        drop(first);
        drop(manager.acquire_lock().unwrap());
        fs::create_dir_all(home.path().join("packs")).unwrap();
        fs::write(
            home.path().join("packs/.operation.lock"),
            "pid=99999999 acquired=old",
        )
        .unwrap();
        drop(manager.acquire_lock().unwrap());
    }
}
