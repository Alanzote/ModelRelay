//! Capability-routed project-local skill manager with fail-closed batch-store
//! active-batch guard and zero-DB managed-project enumeration from `skill-state/` receipts.
use crate::{
    OpsResult,
    fs_safe::{
        Document, MAX_DOC_BYTES, check_directory_chain, digest, is_hex64, open_project_identity,
        read_regular_text, stage_file, strip_verbatim,
    },
};
use modelrelay_core::plugin_host::{
    PluginClient, default_plugins_dir, sole_plugin_with_capability,
};
use modelrelay_mcp::store::{BatchGuard, inspect_active_batch};
use modelrelay_plugin_sdk::{
    EmptyParams,
    provider::SkillsLayoutReply as LayoutReply,
    skill_binding::{BindingParams, SkillBindingPayload},
};
use modelrelay_skills::{BENCHMARK_SKILL_NAME, ROLES, SkillBinding, VERSION, safe_skills_dir};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    path::{Component, Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Plan,
    Status,
    Install,
    Update,
    Uninstall,
    Rollback,
}

#[derive(Clone, Debug)]
pub struct Options {
    pub project: PathBuf,
    pub binding: Option<String>,
    pub provider: Option<String>,
    pub plugins_dir: Option<PathBuf>,
    pub installation_dir: Option<PathBuf>,
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Bundle {
    pub manifest: String,
    pub files: Vec<Document>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binding: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills_dir: Option<String>,
}

impl Bundle {
    fn verify(&self) -> OpsResult<()> {
        if !matches!(self.files.len(), 1 | 3 | 4) || !is_hex64(&self.manifest) {
            return Err("invalid receipt manifest digest".to_owned());
        }
        if let Some(ref rel) = self.skills_dir
            && !safe_skills_dir(rel)
        {
            return Err("invalid receipt skills_dir".to_owned());
        }
        for doc in &self.files {
            if !is_hex64(&doc.sha256) || digest(doc.text.as_bytes())? != doc.sha256 {
                return Err("invalid backup hash".to_owned());
            }
        }
        Ok(())
    }

    pub fn version_label(&self) -> &str {
        modelrelay_skills::parse_version(&self.files[0].text).unwrap_or("unknown")
    }

    pub fn binding_label(&self) -> &str {
        if self.files.len() == 1 {
            return "operator";
        }
        self.binding
            .as_deref()
            .or_else(|| modelrelay_skills::parse_binding(&self.files[0].text))
            .unwrap_or("legacy")
    }
}

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Receipt {
    project: PathBuf,
    project_id: [u32; 3],
    transaction: u64,
    current: Option<Bundle>,
    previous: Option<Bundle>,
    reversible: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TargetRow {
    pub role: &'static str,
    pub status: &'static str,
    pub change: &'static str,
    pub recorded_sha256: Option<String>,
    pub current_sha256: Option<String>,
    pub proposed_sha256: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SkillsPreview {
    pub project: PathBuf,
    pub skills_dir_path: PathBuf,
    pub skills_dir_rel: String,
    pub available_version: &'static str,
    pub available_binding: Option<String>,
    pub available_manifest: Option<String>,
    pub installed_version: Option<String>,
    pub installed_binding: Option<String>,
    pub installed_manifest: Option<String>,
    pub transaction: u64,
    pub reversible: bool,
    pub targets: Vec<TargetRow>,
    pub batch_guard: BatchGuard,
    pub is_noop: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct SkillsCommitResult {
    pub transaction: u64,
    pub state_dir: PathBuf,
    pub installed_version: Option<String>,
    pub installed_binding: Option<String>,
    pub installed_manifest: Option<String>,
    pub has_installed_skills: bool,
}

pub const AVAILABLE_VERSION: &str = modelrelay_skills::VERSION;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillDriftState {
    UpToDate,
    Drift,
    MissingFiles,
    Uninstalled,
    PendingLock,
    ProjectMissing,
    CorruptReceipt,
}

#[derive(Clone, Debug, Serialize)]
pub struct ManagedProjectSummary {
    pub project: PathBuf,
    pub state_dir: PathBuf,
    pub installed_version: Option<String>,
    pub binding: Option<String>,
    pub provider: Option<String>,
    pub skills_dir: Option<String>,
    pub manifest_sha256: Option<String>,
    pub transaction: u64,
    pub reversible: bool,
    pub drift_state: SkillDriftState,
    pub batch_guard: BatchGuard,
}

struct Paths {
    project: PathBuf,
    project_id: [u32; 3],
    _project_handle: File,
    skills: PathBuf,
    state: PathBuf,
}

pub struct PreparedSkills {
    pub preview: SkillsPreview,
    action: Action,
    opts: Options,
    paths: Paths,
    old: Receipt,
    global: bool,
    source: Option<Bundle>,
    desired: Option<Bundle>,
}

impl PreparedSkills {
    pub fn is_noop(&self) -> bool {
        self.preview.is_noop
    }
}

fn load_provider_layout(plugins_dir: &Path, provider_id: &str) -> OpsResult<String> {
    let mut client = PluginClient::start_integration(plugins_dir, provider_id, &["skills_layout"])
        .map_err(|e| format!("provider plugin '{provider_id}' blocked ({e:?})"))?;
    let layout: LayoutReply =
        client
            .call_typed("skills_layout", EmptyParams {})
            .map_err(|(e, d)| {
                format!(
                    "provider plugin '{provider_id}' skills_layout failed ({e:?}): {}",
                    d.unwrap_or_default()
                )
            })?;
    if !safe_skills_dir(&layout.skills_dir) {
        return Err("provider plugin returned unsafe skills_dir".to_owned());
    }
    Ok(layout.skills_dir)
}

fn load_binding_bundle(
    plugins_dir: &Path,
    binding_id: &str,
    provider_id: &str,
    skills_dir: &str,
) -> OpsResult<Bundle> {
    let mut client = PluginClient::start_integration(plugins_dir, binding_id, &["skill_binding"])
        .map_err(|e| format!("skill binding plugin '{binding_id}' blocked ({e:?})"))?;
    let payload: SkillBindingPayload = client
        .call_typed(
            "binding",
            BindingParams {
                skills_dir: Some(skills_dir.to_owned()),
            },
        )
        .map_err(|(e, d)| {
            format!(
                "skill binding plugin '{binding_id}' failed ({e:?}): {}",
                d.unwrap_or_default()
            )
        })?;
    let binding = SkillBinding {
        id: payload.id,
        worker_md: payload.worker_md,
        dispatcher_md: payload.dispatcher_md,
    };
    if binding.id != binding_id {
        return Err("skill binding plugin returned mismatched binding id".to_owned());
    }
    let rendered =
        modelrelay_skills::render_with_binding_in(&binding, skills_dir).map_err(str::to_owned)?;
    let files = rendered.files.map(|f| Document {
        sha256: f.sha256,
        text: f.text,
    });
    Ok(Bundle {
        manifest: rendered.manifest_sha256,
        files: files.into(),
        binding: Some(rendered.binding),
        provider: Some(provider_id.to_owned()),
        skills_dir: Some(skills_dir.to_owned()),
    })
}

fn resolve_installation_home(opts: &Options) -> OpsResult<PathBuf> {
    let home = match &opts.installation_dir {
        Some(dir) => dir.clone(),
        None => std::env::current_exe()
            .map_err(|e| e.to_string())?
            .parent()
            .ok_or_else(|| "missing installation".to_owned())?
            .to_owned(),
    };
    check_directory_chain(&home)?;
    home.canonicalize().map_err(|e| e.to_string())
}

impl Paths {
    fn open_project(arg: &Options, global: bool) -> OpsResult<(PathBuf, [u32; 3], File, PathBuf)> {
        let project = arg.project.as_path();
        let input = if project.is_absolute() {
            project.to_owned()
        } else {
            if project.has_root()
                || project
                    .components()
                    .any(|c| matches!(c, Component::Prefix(_)))
            {
                return Err("ambiguous project path".to_owned());
            }
            std::env::current_dir()
                .map_err(|e| e.to_string())?
                .join(project)
        };
        if !check_directory_chain(&input)? {
            return Err("missing project".to_owned());
        }
        let project = input.canonicalize().map_err(|e| e.to_string())?;
        if project.parent().is_none() || !check_directory_chain(&project)? {
            return Err("unsafe project".to_owned());
        }
        let (project_id, handle) = open_project_identity(&project)?;
        let home = resolve_installation_home(arg)?;
        let state = home.join(if global {
            "operator-skill-state"
        } else {
            "skill-state"
        });
        if (!global && home.starts_with(&project)) || project.starts_with(&state) {
            return Err(
                "keep the portable installation and skill state outside the project".to_owned(),
            );
        }
        let key = digest(
            project
                .to_str()
                .ok_or_else(|| "invalid project encoding".to_owned())?
                .as_bytes(),
        )?;
        Ok((project, project_id, handle, state.join(key)))
    }

    fn receipt_at(project: &Path, project_id: [u32; 3], state: &Path) -> OpsResult<Receipt> {
        let path = state.join("receipt.json");
        if check_directory_chain(state)?
            && let Some(doc) = read_regular_text(&path, MAX_DOC_BYTES)?
        {
            let receipt: Receipt =
                serde_json::from_str(&doc.text).map_err(|e| format!("corrupt receipt: {e}"))?;
            if receipt.project != project
                || receipt.project_id != project_id
                || receipt.transaction == 0
            {
                return Err("stale ownership receipt".to_owned());
            }
            for bundle in receipt.current.iter().chain(&receipt.previous) {
                bundle.verify()?;
            }
            return Ok(receipt);
        }
        Ok(Receipt {
            project: project.to_owned(),
            project_id,
            transaction: 0,
            current: None,
            previous: None,
            reversible: false,
        })
    }

    fn with_skills_dir(
        project: PathBuf,
        project_id: [u32; 3],
        handle: File,
        state: PathBuf,
        skills_dir: &str,
    ) -> Self {
        Self {
            skills: project.join(skills_dir),
            project,
            project_id,
            _project_handle: handle,
            state,
        }
    }

    fn receipt(&self) -> OpsResult<Receipt> {
        Self::receipt_at(&self.project, self.project_id, &self.state)
    }
}

fn installed(dir: &Path) -> OpsResult<Option<Document>> {
    if !check_directory_chain(dir)? {
        return Ok(None);
    }
    let mut entries = fs::read_dir(dir).map_err(|e| e.to_string())?;
    let first = entries.next().transpose().map_err(|e| e.to_string())?;
    if first.is_none_or(|f| f.file_name() != "SKILL.md") || entries.next().is_some() {
        return Err(format!("conflict in {}", dir.display()));
    }
    let path = dir.join("SKILL.md");
    if fs::symlink_metadata(&path)
        .map_err(|e| e.to_string())?
        .permissions()
        .readonly()
    {
        return Err(format!("read-only skill {}", path.display()));
    }
    Ok(Some(
        read_regular_text(&path, MAX_DOC_BYTES)?.ok_or_else(|| "missing skill".to_owned())?,
    ))
}

fn file(bundle: &Option<Bundle>, index: usize) -> Option<&Document> {
    bundle.as_ref().and_then(|b| b.files.get(index))
}

fn targets(count: usize) -> &'static [&'static str] {
    const ALL: [&str; 4] = [ROLES[0], ROLES[1], ROLES[2], BENCHMARK_SKILL_NAME];
    if count == 1 { &ALL[3..] } else { &ALL[..count] }
}

fn inspect_targets(
    paths: &Paths,
    receipt: &Receipt,
    source: Option<&Bundle>,
    desired: &Option<Bundle>,
) -> OpsResult<(Vec<TargetRow>, bool)> {
    let mut conflict = false;
    let count = receipt
        .current
        .iter()
        .chain(desired)
        .chain(source)
        .map(|b| b.files.len())
        .max()
        .unwrap_or(ROLES.len());
    let mut rows = Vec::with_capacity(count);
    for (i, role) in targets(count).iter().enumerate() {
        let dir = paths.skills.join(role);
        let current = installed(&dir)?;
        let base = file(&receipt.current, i);
        let next = file(desired, i);
        let status = if current.as_ref() != base {
            conflict = true;
            "conflict"
        } else if base.is_none() {
            "missing"
        } else if source.is_some_and(|src| {
            receipt
                .current
                .as_ref()
                .is_some_and(|b| b.manifest != src.manifest)
        }) {
            "stale"
        } else {
            "managed"
        };
        let change = match (base, next) {
            _ if status == "conflict" => "blocked",
            _ if base == next => "no-op",
            (None, _) => "create",
            (_, None) => "remove",
            _ => "replace",
        };
        rows.push(TargetRow {
            role,
            status,
            change,
            recorded_sha256: base.map(|d| d.sha256.clone()),
            current_sha256: current.as_ref().map(|d| d.sha256.clone()),
            proposed_sha256: next.map(|d| d.sha256.clone()),
        });
    }
    Ok((rows, conflict))
}

fn check_batch_guard_for_write(guard: &BatchGuard) -> OpsResult<()> {
    match guard {
        BatchGuard::None | BatchGuard::Closed { .. } => Ok(()),
        BatchGuard::Active { batch, state } => Err(format!(
            "active batch '{batch}' ({state}) blocks skill writes; close the batch with mr_close before modifying project skills"
        )),
        BatchGuard::CorruptOrUnverified { reason } => Err(format!(
            "unverified or corrupt batch store ({reason}) blocks skill writes; resolve or close the batch before modifying project skills"
        )),
    }
}

// A successful step has a matching inverse. Keep staging on the target volume.
fn change(dir: &Path, before: Option<&Document>, after: Option<&Document>) -> OpsResult<()> {
    if installed(dir)?.as_ref() != before {
        return Err("target changed during transaction".to_owned());
    }
    let target = dir.join("SKILL.md");
    if let Some(doc) = after {
        if before.is_none() {
            fs::create_dir(dir).map_err(|e| e.to_string())?;
        }
        let temp = dir.join(".modelrelay-stage");
        let result = (|| -> OpsResult<()> {
            stage_file(&temp, doc.text.as_bytes())?;
            let replace = (|| -> OpsResult<()> {
                if read_regular_text(&temp, MAX_DOC_BYTES)?.as_ref() != Some(doc)
                    || read_regular_text(&target, MAX_DOC_BYTES)?.as_ref() != before
                {
                    return Err("staged content or destination changed".to_owned());
                }
                fs::rename(&temp, &target).map_err(|e| e.to_string())?;
                Ok(())
            })();
            if replace.is_err() {
                let _ = fs::remove_file(temp);
            }
            replace
        })();
        if result.is_err() && before.is_none() {
            let _ = fs::remove_dir(dir);
        }
        result
    } else {
        let old = before.ok_or_else(|| "no owned file".to_owned())?;
        fs::remove_file(&target).map_err(|e| e.to_string())?;
        if let Err(e) = fs::remove_dir(dir) {
            let _ = stage_file(&target, old.text.as_bytes());
            return Err(e.to_string());
        }
        Ok(())
    }
}

fn apply(paths: &Paths, old: &Receipt, new: &Receipt, source: Option<&Bundle>) -> OpsResult<()> {
    let pending = paths.state.join("pending.json");
    let bytes = serde_json::to_vec(new).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_DOC_BYTES {
        return Err("receipt too large".to_owned());
    }
    fs::create_dir_all(&paths.state).map_err(|e| e.to_string())?;
    check_directory_chain(&paths.state)?;
    // Exclusive creation serializes writers. On interruption the journal remains.
    stage_file(&pending, &bytes)?;
    let mut done = Vec::new();
    let result = (|| -> OpsResult<()> {
        if paths.receipt()? != *old {
            return Err("receipt changed after preview".to_owned());
        }
        let (_, conflict) = inspect_targets(paths, old, source, &new.current)?;
        if conflict {
            return Err("ownership conflict or drift; no adoption".to_owned());
        }
        if new.current.is_some() {
            fs::create_dir_all(&paths.skills).map_err(|e| e.to_string())?;
            check_directory_chain(&paths.skills)?;
        }
        for (i, role) in targets(
            old.current
                .iter()
                .chain(&new.current)
                .map(|b| b.files.len())
                .max()
                .unwrap_or(0),
        )
        .iter()
        .enumerate()
        {
            let before = file(&old.current, i);
            let after = file(&new.current, i);
            if before != after {
                change(&paths.skills.join(role), before, after)?;
                done.push((i, role));
            }
        }
        let (_, conflict_after) = inspect_targets(paths, new, source, &new.current)?;
        if conflict_after {
            return Err("post-write ownership verification failed".to_owned());
        }
        if paths.receipt()? != *old
            || read_regular_text(&pending, MAX_DOC_BYTES)?
                .is_none_or(|d| d.text.as_bytes() != bytes)
        {
            return Err("transaction state changed".to_owned());
        }
        fs::rename(&pending, paths.state.join("receipt.json")).map_err(|e| e.to_string())?;
        Ok(())
    })();
    if let Err(error) = result {
        for (i, role) in done.into_iter().rev() {
            let _ = change(
                &paths.skills.join(role),
                file(&new.current, i),
                file(&old.current, i),
            );
        }
        let _ = fs::remove_file(pending);
        return Err(error);
    }
    Ok(())
}

/// Prepare a read-only preview or transactional skills change.
/// Always succeeds read-only for `Plan`/`Status` (reporting `batch_guard`), and fails closed
/// before confirmation on write actions whenever an active or corrupt batch exists.
pub fn prepare(action: Action, opts: &Options) -> OpsResult<PreparedSkills> {
    prepare_selected(action, opts, false, None)
}

pub fn prepare_with_benchmark(action: Action, opts: &Options) -> OpsResult<PreparedSkills> {
    prepare_selected(action, opts, true, None)
}

pub fn prepare_global(
    action: Action,
    installation_dir: Option<PathBuf>,
) -> OpsResult<PreparedSkills> {
    let (root, rel) = if let Some(dir) = std::env::var_os("MODELRELAY_GLOBAL_SKILLS_DIR") {
        let path = PathBuf::from(dir);
        if !path.is_absolute() {
            return Err("expected absolute global skills directory".into());
        }
        (
            path.parent().ok_or("missing parent")?.to_owned(),
            path.file_name()
                .and_then(|s| s.to_str())
                .ok_or("invalid directory")?
                .to_owned(),
        )
    } else {
        (
            std::env::home_dir().ok_or("missing home directory")?,
            ".agents/skills".into(),
        )
    };
    prepare_global_at(action, installation_dir, root, rel)
}

fn prepare_global_at(
    action: Action,
    installation_dir: Option<PathBuf>,
    project: PathBuf,
    rel: String,
) -> OpsResult<PreparedSkills> {
    if !safe_skills_dir(&rel) {
        return Err("invalid global skills directory".into());
    }
    let opts = Options {
        project,
        installation_dir,
        binding: None,
        provider: None,
        plugins_dir: None,
    };
    prepare_selected(action, &opts, true, Some(rel))
}

fn prepare_selected(
    action: Action,
    opts: &Options,
    include: bool,
    global_dir: Option<String>,
) -> OpsResult<PreparedSkills> {
    let global = global_dir.is_some();
    let (project, project_id, handle, mut state) = Paths::open_project(opts, global)?;
    if let Some(rel) = &global_dir {
        state = state.join(digest(rel.as_bytes())?);
    }

    if check_directory_chain(&state)?
        && read_regular_text(&state.join("pending.json"), MAX_DOC_BYTES)?.is_some()
    {
        return Err(format!(
            "active or interrupted transaction. Preserve {} for recovery",
            state.display()
        ));
    }
    let old = Paths::receipt_at(&project, project_id, &state)?;
    for b in old.current.iter().chain(&old.previous) {
        if global != (b.files.len() == 1) || global && b.skills_dir != global_dir {
            return Err("skill scope mismatch".into());
        }
    }
    let batch_guard = inspect_active_batch(&project);

    let default_dir_opt = opts.plugins_dir.clone().or_else(|| {
        opts.installation_dir
            .as_ref()
            .map(|dir| dir.join("plugins"))
    });
    let plugins_dir = if global {
        None
    } else {
        default_plugins_dir(default_dir_opt.as_deref()).ok()
    };

    let provider_id = match opts.provider.clone() {
        Some(p) => Some(p),
        None => old
            .current
            .as_ref()
            .and_then(|b| b.provider.clone())
            .or_else(|| old.previous.as_ref().and_then(|b| b.provider.clone()))
            .or_else(|| {
                plugins_dir
                    .as_deref()
                    .and_then(|dir| sole_plugin_with_capability(dir, "skills_layout").ok())
            }),
    };

    let skills_dir = if let Some(rel) = global_dir {
        rel
    } else if let Some(ref rel) = old
        .current
        .as_ref()
        .and_then(|b| b.skills_dir.clone())
        .or_else(|| old.previous.as_ref().and_then(|b| b.skills_dir.clone()))
    {
        if let Some(ref pid) = opts.provider {
            let pdir = plugins_dir
                .as_deref()
                .ok_or_else(|| "missing plugins directory for provider layout lookup".to_owned())?;
            let queried = load_provider_layout(pdir, pid)?;
            if queried != *rel && old.current.is_some() {
                return Err("provider skills_dir conflicts with existing receipt".to_owned());
            }
            queried
        } else {
            rel.clone()
        }
    } else {
        let pdir = plugins_dir.as_deref().ok_or_else(|| {
            "missing plugins directory; pass --plugins-dir or place pinned plugins under plugins/"
                .to_owned()
        })?;
        let pid = provider_id.as_deref().ok_or_else(|| {
            "ambiguous or missing provider plugin; pass --provider <ID>".to_owned()
        })?;
        load_provider_layout(pdir, pid)?
    };

    let binding_id = match opts.binding.clone() {
        Some(b) => Some(b),
        None => old
            .current
            .as_ref()
            .and_then(|b| b.binding.clone())
            .or_else(|| {
                plugins_dir
                    .as_deref()
                    .and_then(|dir| sole_plugin_with_capability(dir, "skill_binding").ok())
            }),
    };

    let needs_source = matches!(action, Action::Plan | Action::Install | Action::Update)
        || (action == Action::Status && binding_id.is_some() && plugins_dir.is_some());

    let mut source = if global {
        Some(Bundle {
            manifest: String::new(),
            files: vec![],
            binding: None,
            provider: None,
            skills_dir: Some(skills_dir.clone()),
        })
    } else if needs_source {
        let pdir = plugins_dir.as_deref().ok_or_else(|| {
            "missing plugins directory; pass --plugins-dir or place pinned plugins under plugins/"
                .to_owned()
        })?;
        let bid = binding_id
            .as_deref()
            .ok_or_else(|| "missing skill binding; pass --binding <NAME>".to_owned())?;
        let pid = provider_id
            .as_deref()
            .ok_or_else(|| "missing provider plugin; pass --provider <ID>".to_owned())?;
        Some(load_binding_bundle(pdir, bid, pid, &skills_dir)?)
    } else {
        None
    };

    if (include || old.current.as_ref().is_some_and(|b| b.files.len() == 4))
        && let Some(bundle) = &mut source
    {
        let skill = modelrelay_skills::render_benchmark();
        bundle.manifest = digest(format!("{}{}", bundle.manifest, skill.sha256).as_bytes())?;
        bundle.files.push(Document {
            text: skill.text,
            sha256: skill.sha256,
        });
    }
    let paths = Paths::with_skills_dir(project, project_id, handle, state, &skills_dir);

    let desired = match action {
        Action::Uninstall => None,
        Action::Rollback if old.reversible => old.previous.clone(),
        Action::Rollback => return Err("no transaction to roll back".to_owned()),
        Action::Status => old.current.clone(),
        _ => source.clone(),
    };

    let (targets, conflict) = inspect_targets(&paths, &old, source.as_ref(), &desired)?;
    if conflict {
        return Err("ownership conflict or drift; no adoption".to_owned());
    }

    match action {
        Action::Update if old.current.is_none() => {
            return Err("missing installation; use install".to_owned());
        }
        Action::Install if old.current.is_some() && old.current != desired => {
            return Err("stale installation; use update".to_owned());
        }
        Action::Install | Action::Update | Action::Uninstall | Action::Rollback => {
            check_batch_guard_for_write(&batch_guard)?;
        }
        Action::Plan | Action::Status => (),
    }

    let is_noop = desired == old.current;
    let preview = SkillsPreview {
        project: strip_verbatim(&paths.project),
        skills_dir_path: paths.skills.clone(),
        skills_dir_rel: skills_dir,
        available_version: VERSION,
        available_binding: source.as_ref().and_then(|b| b.binding.clone()),
        available_manifest: source.as_ref().map(|b| b.manifest.clone()),
        installed_version: old.current.as_ref().map(|b| b.version_label().to_owned()),
        installed_binding: old.current.as_ref().map(|b| b.binding_label().to_owned()),
        installed_manifest: old.current.as_ref().map(|b| b.manifest.clone()),
        transaction: old.transaction,
        reversible: old.reversible,
        targets,
        batch_guard,
        is_noop,
    };

    Ok(PreparedSkills {
        preview,
        action,
        global,
        opts: opts.clone(),
        paths,
        old,
        source,
        desired,
    })
}

/// Commit a prepared skill transaction after explicit confirmation.
/// Re-checks project identity, receipt parity, target files, and active-batch guard before writing.
pub fn commit(prepared: PreparedSkills) -> OpsResult<SkillsCommitResult> {
    if matches!(prepared.action, Action::Plan | Action::Status) {
        return Err("cannot commit a read-only plan or status operation".to_owned());
    }
    let live_guard = inspect_active_batch(&prepared.paths.project);
    check_batch_guard_for_write(&live_guard)?;

    if {
        let (root, id, _, _) = Paths::open_project(&prepared.opts, prepared.global)?;
        root != prepared.paths.project || id != prepared.paths.project_id
    } || prepared.paths.receipt()? != prepared.old
    {
        return Err("project or receipt changed after confirmation".to_owned());
    }
    let (_, conflict) = inspect_targets(
        &prepared.paths,
        &prepared.old,
        prepared.source.as_ref(),
        &prepared.desired,
    )?;
    if conflict {
        return Err("ownership conflict or drift; no adoption".to_owned());
    }

    let new = Receipt {
        project: prepared.paths.project.clone(),
        project_id: prepared.paths.project_id,
        transaction: prepared
            .old
            .transaction
            .checked_add(1)
            .ok_or_else(|| "transaction overflow".to_owned())?,
        current: prepared.desired,
        previous: prepared.old.current.clone(),
        reversible: prepared.action != Action::Rollback,
    };
    apply(
        &prepared.paths,
        &prepared.old,
        &new,
        prepared.source.as_ref(),
    )?;

    Ok(SkillsCommitResult {
        transaction: new.transaction,
        state_dir: prepared.paths.state,
        installed_version: new.current.as_ref().map(|b| b.version_label().to_owned()),
        installed_binding: new.current.as_ref().map(|b| b.binding_label().to_owned()),
        installed_manifest: new.current.as_ref().map(|b| b.manifest.clone()),
        has_installed_skills: new.current.is_some(),
    })
}

/// Enumerate all managed projects directly from `<install_dir>/skill-state/` receipts (zero private DB).
pub fn list_managed_projects(install_dir: &Path) -> OpsResult<Vec<ManagedProjectSummary>> {
    let state_root = install_dir.join("skill-state");
    if !check_directory_chain(&state_root)? {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in fs::read_dir(&state_root).map_err(|e| format!("cannot read skill-state: {e}"))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let state_dir = entry.path();
        if !state_dir.is_dir() {
            continue;
        }
        let pending_exists = read_regular_text(&state_dir.join("pending.json"), MAX_DOC_BYTES)
            .is_ok_and(|d| d.is_some());
        let receipt_doc = match read_regular_text(&state_dir.join("receipt.json"), MAX_DOC_BYTES) {
            Ok(Some(doc)) => doc,
            Ok(None) => continue,
            Err(_) => {
                out.push(ManagedProjectSummary {
                    project: state_dir.clone(),
                    state_dir,
                    installed_version: None,
                    binding: None,
                    provider: None,
                    skills_dir: None,
                    manifest_sha256: None,
                    transaction: 0,
                    reversible: false,
                    drift_state: SkillDriftState::CorruptReceipt,
                    batch_guard: BatchGuard::None,
                });
                continue;
            }
        };
        let receipt: Receipt = match serde_json::from_str(&receipt_doc.text) {
            Ok(r) => r,
            Err(_) => {
                out.push(ManagedProjectSummary {
                    project: state_dir.clone(),
                    state_dir,
                    installed_version: None,
                    binding: None,
                    provider: None,
                    skills_dir: None,
                    manifest_sha256: None,
                    transaction: 0,
                    reversible: false,
                    drift_state: SkillDriftState::CorruptReceipt,
                    batch_guard: BatchGuard::None,
                });
                continue;
            }
        };

        let project_display = strip_verbatim(&receipt.project);
        let batch_guard = inspect_active_batch(&receipt.project);
        let drift_state = if pending_exists {
            SkillDriftState::PendingLock
        } else if !receipt.project.is_dir() {
            SkillDriftState::ProjectMissing
        } else if let Some(ref bundle) = receipt.current {
            if bundle.verify().is_err() {
                SkillDriftState::CorruptReceipt
            } else if let Some(ref rel) = bundle.skills_dir {
                let skills_root = receipt.project.join(rel);
                let mut any_missing = false;
                let mut any_drift = false;
                for (i, role) in targets(bundle.files.len()).iter().enumerate() {
                    match installed(&skills_root.join(role)) {
                        Ok(Some(doc)) if doc == bundle.files[i] => (),
                        Ok(None) => any_missing = true,
                        _ => any_drift = true,
                    }
                }
                if any_drift {
                    SkillDriftState::Drift
                } else if any_missing {
                    SkillDriftState::MissingFiles
                } else {
                    SkillDriftState::UpToDate
                }
            } else {
                SkillDriftState::UpToDate
            }
        } else {
            SkillDriftState::Uninstalled
        };

        out.push(ManagedProjectSummary {
            project: project_display,
            state_dir,
            installed_version: receipt
                .current
                .as_ref()
                .map(|b| b.version_label().to_owned()),
            binding: receipt
                .current
                .as_ref()
                .map(|b| b.binding_label().to_owned()),
            provider: receipt.current.as_ref().and_then(|b| b.provider.clone()),
            skills_dir: receipt.current.as_ref().and_then(|b| b.skills_dir.clone()),
            manifest_sha256: receipt.current.as_ref().map(|b| b.manifest.clone()),
            transaction: receipt.transaction,
            reversible: receipt.reversible,
            drift_state,
            batch_guard,
        });
    }
    out.sort_by(|a, b| a.project.cmp(&b.project));
    Ok(out)
}

fn remove_state_entry_checked(parent: &Path, name: &str, depth: u8) -> OpsResult<()> {
    let path = parent.join(name);
    let meta =
        fs::symlink_metadata(&path).map_err(|e| format!("cannot inspect state entry: {e}"))?;
    if meta.file_type().is_symlink() {
        return Err("refusing to remove symbolic link inside skill-state".to_owned());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & REPARSE_POINT != 0 {
            return Err("refusing to remove reparse point inside skill-state".to_owned());
        }
    }
    if meta.is_file() {
        fs::remove_file(&path).map_err(|e| format!("cannot remove state file: {e}"))?;
    } else if meta.is_dir() {
        if depth == 0 {
            return Err("unexpected nested directory inside skill-state".to_owned());
        }
        for entry in fs::read_dir(&path).map_err(|e| format!("cannot read state dir: {e}"))? {
            let entry = entry.map_err(|e| e.to_string())?;
            let child_name = entry
                .file_name()
                .to_str()
                .ok_or_else(|| "invalid filename in skill-state".to_owned())?
                .to_owned();
            remove_state_entry_checked(&path, &child_name, depth - 1)?;
        }
        fs::remove_dir(&path).map_err(|e| format!("cannot remove state dir: {e}"))?;
    }
    Ok(())
}

/// Remove a project's tracking entry from `<install_dir>/skill-state/` without modifying
/// any files inside the project repository itself. Refuses if a transaction lock (`pending.json`)
/// is present or if `state_dir` is not a direct child of `<install_dir>/skill-state/`.
pub fn forget_project(install_dir: &Path, state_dir: &Path) -> OpsResult<()> {
    let state_root = install_dir.join("skill-state");
    if !check_directory_chain(&state_root)? {
        return Err("skill-state directory does not exist".to_owned());
    }
    let canonical_root = state_root
        .canonicalize()
        .map_err(|e| format!("cannot resolve skill-state: {e}"))?;
    if !check_directory_chain(state_dir)? {
        return Err("project entry no longer exists".to_owned());
    }
    let canonical_target = state_dir
        .canonicalize()
        .map_err(|e| format!("cannot resolve project entry: {e}"))?;
    if canonical_target.parent() != Some(canonical_root.as_path()) {
        return Err("refusing to remove path outside skill-state".to_owned());
    }
    let entry_name = canonical_target
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| "invalid skill-state entry name".to_owned())?;
    if read_regular_text(&canonical_target.join("pending.json"), MAX_DOC_BYTES)?.is_some() {
        return Err(
            "active or interrupted transaction lock present; resolve recovery before removing"
                .to_owned(),
        );
    }
    remove_state_entry_checked(&canonical_root, entry_name, 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "modelrelay-ops-skills-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn global_benchmark_uses_verified_backups() {
        let root = temp_dir("operator");
        let install = root.join("install");
        fs::create_dir(&install).unwrap();
        let plan = |action| {
            prepare_global_at(action, Some(install.clone()), root.clone(), "skills".into()).unwrap()
        };
        let path = root
            .join("skills")
            .join(BENCHMARK_SKILL_NAME)
            .join("SKILL.md");
        assert_eq!(plan(Action::Plan).preview.targets.len(), 1);
        assert!(!path.exists());
        commit(plan(Action::Install)).unwrap();
        let original = fs::read(&path).unwrap();
        assert_eq!(plan(Action::Status).preview.targets[0].status, "managed");
        assert!(plan(Action::Update).is_noop());
        commit(plan(Action::Uninstall)).unwrap();
        assert!(!path.exists());
        commit(plan(Action::Rollback)).unwrap();
        assert_eq!(fs::read(&path).unwrap(), original);
        assert!(!install.join("skill-state").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn forget_project_removes_state_only_and_enforces_guards() {
        let root = temp_dir("forget");
        let install = root.join("install");
        let project = root.join("repo");
        let state_a = install.join("skill-state/entry-a");
        let state_locked = install.join("skill-state/entry-locked");
        let outside = root.join("outside");
        fs::create_dir_all(&project).unwrap();
        fs::create_dir_all(&state_a).unwrap();
        fs::create_dir_all(&state_locked).unwrap();
        fs::create_dir_all(&outside).unwrap();

        fs::write(project.join("keep.txt"), b"user-file").unwrap();
        fs::write(state_a.join("receipt.json"), b"{}").unwrap();
        fs::write(state_locked.join("receipt.json"), b"{}").unwrap();
        fs::write(state_locked.join("pending.json"), b"{}").unwrap();

        // Refuses path outside skill-state.
        assert!(forget_project(&install, &outside).is_err());
        assert!(outside.is_dir());

        // Refuses locked transaction.
        assert!(forget_project(&install, &state_locked).is_err());
        assert!(state_locked.is_dir());

        // Removes valid skill-state entry without touching project directory.
        forget_project(&install, &state_a).unwrap();
        assert!(!state_a.exists());
        assert!(project.join("keep.txt").is_file());

        let _ = fs::remove_dir_all(&root);
    }
}
