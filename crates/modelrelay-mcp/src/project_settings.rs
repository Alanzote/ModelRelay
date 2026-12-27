//! Extensible two-layer per-project settings for ModelRelay:
//! - Repository layer (portable, committed): `<main_repo>/.modelrelay/project.json`
//! - Local override layer (machine-local, outside repo): `<install_dir>/project-state/<project_key>/local.json`
//!
//! Both layers share a generic, versioned schema (`schema: 1`) that preserves unknown future
//! sections and fields while validating `scope` (`protected` paths and per-role `workspaces`).
//! All writes fail closed when an active batch is open (`BatchGuard`) or on hash drift.
use crate::{
    normalize_rel_path, safe,
    scope::{Workspace, under, valid_op},
    store::{BatchGuard, inspect_active_batch, resolve_git_roots},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub const PROJECT_SETTINGS_SCHEMA: u32 = 1;
pub const REPO_SETTINGS_DIR: &str = ".modelrelay";
pub const REPO_SETTINGS_REL_PATH: &str = ".modelrelay/project.json";
const MAX_SETTINGS_BYTES: u64 = 256 * 1024;

fn default_schema() -> u32 {
    PROJECT_SETTINGS_SCHEMA
}

/// Which layer a project settings read/write targets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingsScope {
    /// Portable repository file `<main_repo>/.modelrelay/project.json` (travels with Git).
    #[default]
    Repo,
    /// Machine-local override outside the repository `<install_dir>/project-state/<key>/local.json`.
    Local,
}

impl SettingsScope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Repo => "repo",
            Self::Local => "local",
        }
    }
}

/// One default workspace rule scoped to specific roles (or all roles when `roles` is empty or `["*"]`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceRule {
    pub path: String,
    pub kind: String,
    pub ops: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roles: Vec<String>,
}

impl WorkspaceRule {
    /// Whether this rule applies to `role` (`"developer"` or `"research"`).
    pub fn applies_to_role(&self, role: &str) -> bool {
        self.roles.is_empty()
            || self
                .roles
                .iter()
                .any(|r| r == "*" || r.eq_ignore_ascii_case(role))
    }

    pub fn to_workspace(&self) -> Workspace {
        Workspace {
            path: self.path.clone(),
            kind: self.kind.clone(),
            ops: self.ops.clone(),
        }
    }
}

/// Scope section of `ProjectSettings`: default protected paths and per-role workspace allowances.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeSettings {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub protected: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub workspaces: Vec<WorkspaceRule>,
    #[serde(flatten, default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, Value>,
}

/// Generic, versioned, extensible per-project settings document.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSettings {
    #[serde(default = "default_schema")]
    pub schema: u32,
    #[serde(default)]
    pub scope: ScopeSettings,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub workflow: BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub checks: BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extensions: BTreeMap<String, Value>,
    #[serde(flatten, default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, Value>,
}

impl Default for ProjectSettings {
    fn default() -> Self {
        Self {
            schema: PROJECT_SETTINGS_SCHEMA,
            scope: ScopeSettings::default(),
            workflow: BTreeMap::new(),
            checks: BTreeMap::new(),
            extensions: BTreeMap::new(),
            extra: BTreeMap::new(),
        }
    }
}

impl ProjectSettings {
    pub fn is_empty(&self) -> bool {
        self.scope.protected.is_empty()
            && self.scope.workspaces.is_empty()
            && self.scope.extra.is_empty()
            && self.workflow.is_empty()
            && self.checks.is_empty()
            && self.extensions.is_empty()
            && self.extra.is_empty()
    }
}

/// Loaded two-layer state for a repository.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadedProjectSettings {
    pub project: PathBuf,
    pub repo_file: PathBuf,
    pub repo_present: bool,
    pub repo_sha256: Option<String>,
    pub repo: ProjectSettings,
    pub local_file: Option<PathBuf>,
    pub local_present: bool,
    pub local_sha256: Option<String>,
    pub local: ProjectSettings,
    pub effective: ProjectSettings,
    pub detected_ignored_dirs: Vec<String>,
    pub batch_guard: BatchGuard,
}

/// Human-readable structured diff for a proposed project settings update.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsDiff {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub added_protected: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub removed_protected: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub added_workspaces: Vec<WorkspaceRule>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub removed_workspaces: Vec<WorkspaceRule>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changed_workspaces: Vec<WorkspaceRule>,
    pub other_sections_changed: bool,
}

/// Non-mutating proposal preview returned before any apply step.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSettingsPlan {
    pub scope: SettingsScope,
    pub target_path: PathBuf,
    pub target_display: String,
    pub current_exists: bool,
    pub current_sha256: Option<String>,
    pub proposed_sha256: String,
    pub proposal_hash: String,
    pub changed: bool,
    pub diff: SettingsDiff,
    pub proposed: ProjectSettings,
    pub effective: ProjectSettings,
    pub proposed_json: String,
    pub batch_guard: BatchGuard,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// Result of an atomic, batch-guarded settings write.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSettingsApplied {
    pub scope: SettingsScope,
    pub target_path: PathBuf,
    pub target_display: String,
    pub sha256: String,
    pub backup_path: Option<PathBuf>,
    pub changed: bool,
    pub effective: ProjectSettings,
}

/// Returns true if `path` refers to `.modelrelay` or anything inside `.modelrelay/`.
pub fn is_modelrelay_metadata_path(path: &str) -> bool {
    let norm = normalize_rel_path(path);
    norm.eq_ignore_ascii_case(REPO_SETTINGS_DIR)
        || norm
            .split('/')
            .next()
            .is_some_and(|first| first.eq_ignore_ascii_case(REPO_SETTINGS_DIR))
}

fn check_no_reparse_or_symlink(path: &Path) -> Result<(), String> {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("cannot inspect '{}': {e}", path.display())),
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(format!(
                "refusing symlink or reparse point at '{}'",
                path.display()
            ));
        }
    }
    if meta.file_type().is_symlink() {
        return Err(format!("refusing symbolic link at '{}'", path.display()));
    }
    Ok(())
}

fn check_chain_under(root: &Path, target: &Path) -> Result<(), String> {
    let rel = target.strip_prefix(root).unwrap_or(target);
    let mut cur = root.to_path_buf();
    check_no_reparse_or_symlink(&cur)?;
    for comp in rel.components() {
        cur.push(comp);
        check_no_reparse_or_symlink(&cur)?;
    }
    Ok(())
}

fn read_settings_file(
    root: &Path,
    path: &Path,
) -> Result<Option<(ProjectSettings, String)>, String> {
    check_chain_under(root, path)?;
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot stat '{}': {e}", path.display())),
    };
    if !meta.is_file() {
        return Err(format!("'{}' is not a regular file", path.display()));
    }
    if meta.len() > MAX_SETTINGS_BYTES {
        return Err(format!(
            "'{}' exceeds {} byte limit",
            path.display(),
            MAX_SETTINGS_BYTES
        ));
    }
    let bytes = fs::read(path).map_err(|e| format!("cannot read '{}': {e}", path.display()))?;
    let sha = modelrelay_skills::sha256_hex(&bytes);
    let json_bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
    let raw: ProjectSettings = serde_json::from_slice(json_bytes)
        .map_err(|e| format!("invalid project settings JSON in '{}': {e}", path.display()))?;
    let normalized = normalize_and_validate(raw)?;
    Ok(Some((normalized, sha)))
}

fn canonical_main_repo(project: &Path) -> Result<PathBuf, String> {
    if let Ok((main_repo, _)) = resolve_git_roots(project) {
        return Ok(main_repo);
    }
    project.canonicalize().map_err(|e| {
        format!(
            "cannot resolve project directory '{}': {e}",
            project.display()
        )
    })
}

pub fn local_settings_dir(install_dir: &Path, main_repo: &Path) -> Result<PathBuf, String> {
    let canon_repo = main_repo
        .canonicalize()
        .unwrap_or_else(|_| main_repo.to_path_buf());
    let key = modelrelay_skills::sha256_hex(
        canon_repo
            .to_str()
            .ok_or_else(|| "project path is not valid UTF-8".to_owned())?
            .as_bytes(),
    );
    let state_root = install_dir.join("project-state");
    if state_root.starts_with(&canon_repo) || canon_repo.starts_with(&state_root) {
        return Err("keep ModelRelay project-state outside the project repository".to_owned());
    }
    Ok(state_root.join(key))
}

/// Validate and canonicalize a `ProjectSettings` document (stripping trailing slashes, sorting
/// ops/roles, deduplicating entries, rejecting unsafe paths or protected/workspace overlap).
pub fn normalize_and_validate(mut settings: ProjectSettings) -> Result<ProjectSettings, String> {
    if settings.schema == 0 || settings.schema > PROJECT_SETTINGS_SCHEMA {
        return Err(format!(
            "unsupported project settings schema {} (supported: 1..={})",
            settings.schema, PROJECT_SETTINGS_SCHEMA
        ));
    }

    // Normalize & deduplicate protected paths.
    let mut protected_set = BTreeSet::new();
    for raw in &settings.scope.protected {
        let p = normalize_rel_path(raw.trim());
        if p.is_empty() || !safe(&p) {
            return Err(format!(
                "invalid protected path '{raw}': must be a safe repo-relative POSIX path"
            ));
        }
        protected_set.insert(p);
    }
    settings.scope.protected = protected_set.into_iter().collect();

    // Normalize & validate workspaces, merging identical (path, kind) entries cleanly.
    #[derive(Default)]
    struct MergedWs {
        ops: BTreeSet<String>,
        roles: BTreeSet<String>,
        wildcard: bool,
    }
    let mut ws_map: BTreeMap<(String, String), MergedWs> = BTreeMap::new();
    for w in &settings.scope.workspaces {
        let p = normalize_rel_path(w.path.trim());
        if p.is_empty() || !safe(&p) {
            return Err(format!(
                "invalid workspace path '{}': must be a safe repo-relative POSIX path",
                w.path
            ));
        }
        if is_modelrelay_metadata_path(&p) {
            return Err(format!(
                "workspace path '{p}' cannot target reserved '{REPO_SETTINGS_DIR}' directory"
            ));
        }
        if !matches!(w.kind.as_str(), "generated" | "research") {
            return Err(format!(
                "workspace '{p}' has invalid kind '{}': expected 'generated' or 'research'",
                w.kind
            ));
        }
        if w.ops.is_empty() {
            return Err(format!(
                "workspace '{p}' must declare at least one operation ('create', 'modify', 'delete')"
            ));
        }
        let mut ops = BTreeSet::new();
        for op in &w.ops {
            if !valid_op(op) {
                return Err(format!(
                    "workspace '{p}' has invalid operation '{op}': expected 'create', 'modify', or 'delete'"
                ));
            }
            ops.insert(op.clone());
        }
        let mut roles = BTreeSet::new();
        let mut wildcard = w.roles.is_empty();
        for role in &w.roles {
            let norm_role = role.trim().to_ascii_lowercase();
            match norm_role.as_str() {
                "*" => wildcard = true,
                "developer" | "research" => {
                    roles.insert(norm_role);
                }
                _ => {
                    return Err(format!(
                        "workspace '{p}' has invalid role '{role}': expected 'developer', 'research', or '*'"
                    ));
                }
            }
        }
        let entry = ws_map.entry((p, w.kind.clone())).or_default();
        entry.ops.extend(ops);
        entry.roles.extend(roles);
        if wildcard {
            entry.wildcard = true;
        }
    }

    let mut normalized_ws = Vec::with_capacity(ws_map.len());
    for ((path, kind), merged) in ws_map {
        if settings
            .scope
            .protected
            .iter()
            .any(|prot| under(prot, &path) || under(&path, prot))
        {
            return Err(format!(
                "workspace '{path}' overlaps a protected path; protected paths cannot be writable workspaces"
            ));
        }
        normalized_ws.push(WorkspaceRule {
            path,
            kind,
            ops: merged.ops.into_iter().collect(),
            roles: if merged.wildcard {
                Vec::new()
            } else {
                merged.roles.into_iter().collect()
            },
        });
    }
    settings.scope.workspaces = normalized_ws;
    Ok(settings)
}

/// Merge repository settings and local overrides into the effective settings, failing closed
/// if the combined result introduces a protected/workspace overlap.
pub fn merge_settings(
    repo: &ProjectSettings,
    local: &ProjectSettings,
) -> Result<ProjectSettings, String> {
    let mut merged = repo.clone();
    merged.schema = PROJECT_SETTINGS_SCHEMA;
    merged
        .scope
        .protected
        .extend(local.scope.protected.iter().cloned());
    merged
        .scope
        .workspaces
        .extend(local.scope.workspaces.iter().cloned());
    for (k, v) in &local.scope.extra {
        merged.scope.extra.insert(k.clone(), v.clone());
    }
    for (k, v) in &local.workflow {
        merged.workflow.insert(k.clone(), v.clone());
    }
    for (k, v) in &local.checks {
        merged.checks.insert(k.clone(), v.clone());
    }
    for (k, v) in &local.extensions {
        merged.extensions.insert(k.clone(), v.clone());
    }
    for (k, v) in &local.extra {
        merged.extra.insert(k.clone(), v.clone());
    }
    normalize_and_validate(merged)
}

/// Detect top-level gitignored directories in `main_repo` (read-only helper for UI and `mr_status`).
pub fn detect_ignored_dirs(main_repo: &Path) -> Vec<String> {
    let mut candidates = Vec::new();
    let Ok(rd) = fs::read_dir(main_repo) else {
        return candidates;
    };
    for entry in rd.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if name_str.eq_ignore_ascii_case(".git")
            || name_str.eq_ignore_ascii_case(REPO_SETTINGS_DIR)
            || !safe(name_str)
        {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            candidates.push(name_str.to_owned());
        }
    }
    candidates.sort();
    if candidates.is_empty() {
        return Vec::new();
    }
    let input = candidates
        .iter()
        .map(|d| format!("{d}/\n"))
        .collect::<String>();
    let Ok(out) = crate::git_input_in(
        main_repo,
        &["check-ignore", "--stdin"],
        input.as_bytes(),
        true,
    ) else {
        return Vec::new();
    };
    let mut ignored = BTreeSet::new();
    for line in out.lines() {
        let norm = normalize_rel_path(line.trim());
        if !norm.is_empty() && safe(&norm) {
            ignored.insert(norm);
        }
    }
    ignored.into_iter().collect()
}

/// Load repository + local override layers and merge them into `LoadedProjectSettings`.
pub fn load_effective(
    project: &Path,
    install_dir: Option<&Path>,
) -> Result<LoadedProjectSettings, String> {
    let main_repo = canonical_main_repo(project)?;
    let repo_file = main_repo.join(REPO_SETTINGS_DIR).join("project.json");
    let (repo_present, repo, repo_sha256) = match read_settings_file(&main_repo, &repo_file)? {
        Some((s, sha)) => (true, s, Some(sha)),
        None => (false, ProjectSettings::default(), None),
    };

    let (local_file, local_present, local, local_sha256) = match install_dir {
        Some(dir) => {
            let ldir = local_settings_dir(dir, &main_repo)?;
            let lfile = ldir.join("local.json");
            match read_settings_file(dir, &lfile)? {
                Some((s, sha)) => (Some(lfile), true, s, Some(sha)),
                None => (Some(lfile), false, ProjectSettings::default(), None),
            }
        }
        None => (None, false, ProjectSettings::default(), None),
    };

    let effective = merge_settings(&repo, &local)?;
    let detected_ignored_dirs = detect_ignored_dirs(&main_repo);
    let batch_guard = inspect_active_batch(&main_repo);

    Ok(LoadedProjectSettings {
        project: main_repo,
        repo_file,
        repo_present,
        repo_sha256,
        repo,
        local_file,
        local_present,
        local_sha256,
        local,
        effective,
        detected_ignored_dirs,
        batch_guard,
    })
}

fn compute_diff(before: &ProjectSettings, after: &ProjectSettings) -> SettingsDiff {
    let before_prot: BTreeSet<&str> = before.scope.protected.iter().map(String::as_str).collect();
    let after_prot: BTreeSet<&str> = after.scope.protected.iter().map(String::as_str).collect();

    let added_protected: Vec<String> = after_prot
        .difference(&before_prot)
        .map(|s| (*s).to_owned())
        .collect();
    let removed_protected: Vec<String> = before_prot
        .difference(&after_prot)
        .map(|s| (*s).to_owned())
        .collect();

    let before_ws: BTreeMap<(&str, &str), &WorkspaceRule> = before
        .scope
        .workspaces
        .iter()
        .map(|w| ((w.path.as_str(), w.kind.as_str()), w))
        .collect();
    let after_ws: BTreeMap<(&str, &str), &WorkspaceRule> = after
        .scope
        .workspaces
        .iter()
        .map(|w| ((w.path.as_str(), w.kind.as_str()), w))
        .collect();

    let mut added_workspaces = Vec::new();
    let mut changed_workspaces = Vec::new();
    for (k, w) in &after_ws {
        match before_ws.get(k) {
            None => added_workspaces.push((*w).clone()),
            Some(prev) if *prev != *w => changed_workspaces.push((*w).clone()),
            Some(_) => {}
        }
    }
    let removed_workspaces: Vec<WorkspaceRule> = before_ws
        .iter()
        .filter(|(k, _)| !after_ws.contains_key(*k))
        .map(|(_, w)| (*w).clone())
        .collect();

    let other_sections_changed = before.schema != after.schema
        || before.scope.extra != after.scope.extra
        || before.workflow != after.workflow
        || before.checks != after.checks
        || before.extensions != after.extensions
        || before.extra != after.extra;

    SettingsDiff {
        added_protected,
        removed_protected,
        added_workspaces,
        removed_workspaces,
        changed_workspaces,
        other_sections_changed,
    }
}

pub fn serialize_canonical(settings: &ProjectSettings) -> Result<String, String> {
    let mut text = serde_json::to_string_pretty(settings)
        .map_err(|e| format!("cannot serialize project settings: {e}"))?;
    text.push('\n');
    Ok(text)
}

/// Produce a non-mutating update proposal with diff, merged effective preview, and tamper-evident
/// `proposal_hash` that binds the exact scope, current file hash, and proposed canonical content.
pub fn plan_update(
    project: &Path,
    install_dir: Option<&Path>,
    scope: SettingsScope,
    proposed: ProjectSettings,
) -> Result<ProjectSettingsPlan, String> {
    let loaded = load_effective(project, install_dir)?;
    let normalized = normalize_and_validate(proposed)?;

    let (target_path, target_display, current_exists, current_sha256, current_layer, effective) =
        match scope {
            SettingsScope::Repo => {
                let eff = merge_settings(&normalized, &loaded.local)?;
                (
                    loaded.repo_file.clone(),
                    REPO_SETTINGS_REL_PATH.to_owned(),
                    loaded.repo_present,
                    loaded.repo_sha256.clone(),
                    &loaded.repo,
                    eff,
                )
            }
            SettingsScope::Local => {
                let lfile = loaded.local_file.clone().ok_or_else(|| {
                    "cannot resolve local project-state directory without an installation directory"
                        .to_owned()
                })?;
                let eff = merge_settings(&loaded.repo, &normalized)?;
                (
                    lfile.clone(),
                    lfile.display().to_string(),
                    loaded.local_present,
                    loaded.local_sha256.clone(),
                    &loaded.local,
                    eff,
                )
            }
        };

    let proposed_json = serialize_canonical(&normalized)?;
    let proposed_sha256 = modelrelay_skills::sha256_hex(proposed_json.as_bytes());
    let changed = !current_exists || current_sha256.as_deref() != Some(proposed_sha256.as_str());
    let diff = compute_diff(current_layer, &normalized);

    let proposal_envelope = serde_json::json!({
        "schema": PROJECT_SETTINGS_SCHEMA,
        "scope": scope.as_str(),
        "currentSha256": current_sha256,
        "proposedSha256": proposed_sha256,
    });
    let proposal_hash = modelrelay_skills::sha256_hex(proposal_envelope.to_string().as_bytes());

    let mut warnings = Vec::new();
    if scope == SettingsScope::Repo {
        warnings.push(
            "Repository settings are stored in .modelrelay/project.json; commit this file cleanly before freezing the next batch."
                .to_owned(),
        );
    }
    if loaded.batch_guard.blocks_writes() {
        warnings.push(
            "An active or unverified batch is currently open; applying settings is blocked until the batch is closed."
                .to_owned(),
        );
    }

    Ok(ProjectSettingsPlan {
        scope,
        target_path,
        target_display,
        current_exists,
        current_sha256,
        proposed_sha256,
        proposal_hash,
        changed,
        diff,
        proposed: normalized,
        effective,
        proposed_json,
        batch_guard: loaded.batch_guard,
        warnings,
    })
}

fn atomic_write_file(root: &Path, target: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = target.parent() {
        check_chain_under(root, parent)?;
        fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create '{}': {e}", parent.display()))?;
        check_chain_under(root, parent)?;
    }
    check_no_reparse_or_symlink(target)?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = target.with_extension(format!("json.tmp-{}-{stamp}", std::process::id()));
    let mut f = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&tmp)
        .map_err(|e| format!("cannot stage '{}': {e}", tmp.display()))?;
    if let Err(e) = f.write_all(bytes).and_then(|()| f.sync_all()) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("cannot write '{}': {e}", tmp.display()));
    }
    drop(f);
    if target.exists() {
        // On Windows, fs::rename may fail when target exists; remove-after-backup or rename swap.
        let swap = target.with_extension(format!("json.prev-{}-{stamp}", std::process::id()));
        if let Err(e) = fs::rename(target, &swap) {
            let _ = fs::remove_file(&tmp);
            return Err(format!("cannot rotate '{}': {e}", target.display()));
        }
        if let Err(e) = fs::rename(&tmp, target) {
            let _ = fs::rename(&swap, target);
            let _ = fs::remove_file(&tmp);
            return Err(format!("cannot commit '{}': {e}", target.display()));
        }
        let _ = fs::remove_file(&swap);
    } else if let Err(e) = fs::rename(&tmp, target) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("cannot commit '{}': {e}", target.display()));
    }
    Ok(())
}

/// Atomically apply a previously planned project settings update.
/// Fails closed if an active batch is open, if `expected_proposal_hash` mismatches (drift since
/// preview), or if target path traversal/symlink safety checks fail.
pub fn apply_update(
    project: &Path,
    install_dir: Option<&Path>,
    scope: SettingsScope,
    proposed: ProjectSettings,
    expected_proposal_hash: &str,
) -> Result<ProjectSettingsApplied, String> {
    let plan = plan_update(project, install_dir, scope, proposed)?;
    match &plan.batch_guard {
        BatchGuard::Active { batch, state } => {
            return Err(format!(
                "refusing project settings write while batch '{batch}' is active ({state}); close it via mr_close first"
            ));
        }
        BatchGuard::CorruptOrUnverified { reason } => {
            return Err(format!(
                "refusing project settings write: unverified batch state ({reason})"
            ));
        }
        BatchGuard::None | BatchGuard::Closed { .. } => {}
    }
    if plan.proposal_hash != expected_proposal_hash {
        return Err(format!(
            "stale proposal_hash (expected {}, current {}); re-run propose/plan to inspect latest settings",
            expected_proposal_hash, plan.proposal_hash
        ));
    }

    let main_repo = canonical_main_repo(project)?;
    let mut backup_path = None;
    if plan.changed {
        // Save external backup outside the repository when install_dir is available and a prior file exists.
        if plan.current_exists
            && let Some(idir) = install_dir
            && let Ok(ldir) = local_settings_dir(idir, &main_repo)
        {
            let bdir = ldir.join("backups");
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let bfile = bdir.join(format!("{}-{stamp}.json", scope.as_str()));
            if let Ok(prev_bytes) = fs::read(&plan.target_path)
                && atomic_write_file(idir, &bfile, &prev_bytes).is_ok()
            {
                backup_path = Some(bfile);
            }
        }
        let root = match scope {
            SettingsScope::Repo => main_repo.as_path(),
            SettingsScope::Local => install_dir.ok_or_else(|| {
                "installation directory required for local project settings".to_owned()
            })?,
        };
        atomic_write_file(root, &plan.target_path, plan.proposed_json.as_bytes())?;
    }

    Ok(ProjectSettingsApplied {
        scope,
        target_path: plan.target_path,
        target_display: plan.target_display,
        sha256: plan.proposed_sha256,
        backup_path,
        changed: plan.changed,
        effective: plan.effective,
    })
}

/// Filter effective workspace rules for a task role (`"developer"` or `"research"`).
pub fn workspaces_for_role(settings: &ProjectSettings, role: &str) -> Vec<Workspace> {
    settings
        .scope
        .workspaces
        .iter()
        .filter(|w| w.applies_to_role(role))
        .map(WorkspaceRule::to_workspace)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str]) {
        let out = Command::new("git")
            .current_dir(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn temp_repo(label: &str) -> (PathBuf, PathBuf, PathBuf) {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = std::env::temp_dir().join(format!(
            "modelrelay-projsettings-{label}-{}-{stamp}",
            std::process::id()
        ));
        let repo = base.join("repo");
        let install = base.join("install");
        fs::create_dir_all(&repo).unwrap();
        fs::create_dir_all(&install).unwrap();
        git(&repo, &["init", "-q"]);
        fs::write(repo.join(".gitignore"), "build/\n_rea/\noriginal/\n").unwrap();
        fs::write(repo.join("README.md"), "hello\n").unwrap();
        fs::create_dir_all(repo.join("build")).unwrap();
        fs::create_dir_all(repo.join("_rea")).unwrap();
        fs::create_dir_all(repo.join("original")).unwrap();
        fs::write(repo.join("original/asset.bin"), b"raw").unwrap();
        git(&repo, &["add", "."]);
        git(
            &repo,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "-q",
                "-m",
                "init",
            ],
        );
        (base, repo, install)
    }

    #[test]
    fn normalizes_trailing_slashes_merges_layers_and_preserves_extensions() {
        let (base, repo, install) = temp_repo("merge");

        let mut repo_cfg = ProjectSettings::default();
        repo_cfg.scope.protected.push("original/".into());
        repo_cfg.scope.workspaces.push(WorkspaceRule {
            path: "build/".into(),
            kind: "generated".into(),
            ops: vec!["modify".into(), "create".into()],
            roles: vec!["developer".into()],
        });
        repo_cfg
            .extensions
            .insert("futureFlag".into(), serde_json::json!(true));

        let plan_repo = plan_update(&repo, Some(&install), SettingsScope::Repo, repo_cfg.clone())
            .expect("plan repo");
        assert!(plan_repo.changed);
        assert_eq!(plan_repo.proposed.scope.protected, vec!["original"]);
        assert_eq!(plan_repo.proposed.scope.workspaces[0].path, "build");
        let applied_repo = apply_update(
            &repo,
            Some(&install),
            SettingsScope::Repo,
            repo_cfg,
            &plan_repo.proposal_hash,
        )
        .expect("apply repo");
        assert!(
            applied_repo
                .target_path
                .ends_with(Path::new(".modelrelay/project.json"))
        );

        // Add machine-local research workspace override without touching repo file.
        let mut local_cfg = ProjectSettings::default();
        local_cfg.scope.workspaces.push(WorkspaceRule {
            path: "_rea/".into(),
            kind: "research".into(),
            ops: vec!["create".into(), "modify".into()],
            roles: vec!["research".into()],
        });
        let plan_local = plan_update(
            &repo,
            Some(&install),
            SettingsScope::Local,
            local_cfg.clone(),
        )
        .expect("plan local");
        apply_update(
            &repo,
            Some(&install),
            SettingsScope::Local,
            local_cfg,
            &plan_local.proposal_hash,
        )
        .expect("apply local");

        let loaded = load_effective(&repo, Some(&install)).expect("load effective");
        assert!(loaded.repo_present);
        assert!(loaded.local_present);
        assert_eq!(loaded.effective.scope.protected, vec!["original"]);
        assert_eq!(loaded.effective.scope.workspaces.len(), 2);
        assert_eq!(
            loaded.effective.extensions.get("futureFlag"),
            Some(&serde_json::json!(true))
        );
        assert_eq!(workspaces_for_role(&loaded.effective, "developer").len(), 1);
        assert_eq!(workspaces_for_role(&loaded.effective, "research").len(), 1);
        assert!(loaded.detected_ignored_dirs.contains(&"build".to_owned()));
        assert!(loaded.detected_ignored_dirs.contains(&"_rea".to_owned()));
        assert!(
            loaded
                .detected_ignored_dirs
                .contains(&"original".to_owned())
        );

        // Local override attempting to open a workspace inside repo-protected `original` fails closed!
        let mut conflicting_local = ProjectSettings::default();
        conflicting_local.scope.workspaces.push(WorkspaceRule {
            path: "original/sub".into(),
            kind: "generated".into(),
            ops: vec!["create".into()],
            roles: vec!["developer".into()],
        });
        assert!(
            plan_update(
                &repo,
                Some(&install),
                SettingsScope::Local,
                conflicting_local
            )
            .is_err()
        );

        // Stale proposal_hash fails closed.
        assert!(
            apply_update(
                &repo,
                Some(&install),
                SettingsScope::Repo,
                ProjectSettings::default(),
                "0000000000000000000000000000000000000000000000000000000000000000"
            )
            .is_err()
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn rejects_modelrelay_workspace_and_invalid_roles() {
        let mut bad_ws = ProjectSettings::default();
        bad_ws.scope.workspaces.push(WorkspaceRule {
            path: ".modelrelay".into(),
            kind: "generated".into(),
            ops: vec!["modify".into()],
            roles: vec!["developer".into()],
        });
        assert!(normalize_and_validate(bad_ws).is_err());

        let mut bad_role = ProjectSettings::default();
        bad_role.scope.workspaces.push(WorkspaceRule {
            path: "build".into(),
            kind: "generated".into(),
            ops: vec!["create".into()],
            roles: vec!["admin".into()],
        });
        assert!(normalize_and_validate(bad_role).is_err());
    }

    #[test]
    fn loads_utf8_bom_prefixed_project_settings_json() {
        let base = std::env::temp_dir().join(format!(
            "mr-ps-bom-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let repo = base.join("repo");
        fs::create_dir_all(repo.join(".modelrelay")).unwrap();
        let mut raw = vec![0xEF, 0xBB, 0xBF];
        raw.extend_from_slice(
            br#"{"schema":1,"scope":{"protected":["assets"],"workspaces":[{"path":"build","kind":"generated","ops":["create"],"roles":["developer"]}]}}"#,
        );
        fs::write(repo.join(".modelrelay/project.json"), raw).unwrap();
        let resolved = load_effective(&repo, None).unwrap();
        assert_eq!(resolved.effective.scope.protected, vec!["assets"]);
        assert_eq!(resolved.effective.scope.workspaces.len(), 1);
        assert_eq!(resolved.effective.scope.workspaces[0].path, "build");
        let _ = fs::remove_dir_all(&base);
    }
}
