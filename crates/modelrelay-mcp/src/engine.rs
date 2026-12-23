//! Core typed agent workflow engine backing `modelrelay mcp`.
use crate::{
    Result,
    capacity::{self, CapacitySnapshot},
    contract::*,
    git_in, pin_in, preview, require,
    scope::{
        self, Delta, Entry, Snapshot, delta, reader_seal_in, snapshot_in, undeclared_ignored_dirs,
        validate_in,
    },
    store::{self, SCHEMA},
};
use modelrelay_skills::RoleRoutes;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Component, Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub struct Context {
    pub project: PathBuf,
    pub relay_url: String,
    pub exe_dir: Option<PathBuf>,
}

impl Context {
    pub fn new(project: PathBuf, relay_url: Option<String>) -> Self {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf));
        Self {
            project,
            relay_url: relay_url.unwrap_or_else(|| capacity::DEFAULT_RELAY_URL.to_owned()),
            exe_dir,
        }
    }
}

pub struct AgentError {
    pub code: &'static str,
    pub detail: Option<String>,
    pub hint: Option<&'static str>,
}

pub type AgentResult<T> = std::result::Result<T, AgentError>;

#[derive(Serialize)]
pub struct ErrorPayload<'a> {
    pub ok: bool,
    pub schema: &'static str,
    pub code: &'static str,
    pub next: &'static str,
    pub unevaluated: [&'static str; 1],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<&'static str>,
}

impl AgentError {
    pub fn detail(code: &'static str, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: Some(detail.into()),
            hint: None,
        }
    }
    pub fn with_hint(code: &'static str, detail: impl Into<String>, hint: &'static str) -> Self {
        Self {
            code,
            detail: Some(detail.into()),
            hint: Some(hint),
        }
    }
    pub fn hint(code: &'static str, hint: &'static str) -> Self {
        Self {
            code,
            detail: None,
            hint: Some(hint),
        }
    }
    pub fn to_payload(&self) -> ErrorPayload<'_> {
        ErrorPayload {
            ok: false,
            schema: SCHEMA,
            code: self.code,
            next: "review",
            unevaluated: ["remaining_checks"],
            detail: self.detail.as_deref(),
            hint: self.hint,
        }
    }
}

impl From<&'static str> for AgentError {
    fn from(code: &'static str) -> Self {
        Self {
            code,
            detail: None,
            hint: None,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveAssignmentSummary {
    pub assignment: String,
    pub state: &'static str,
    pub read_only: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchSummary {
    pub state: &'static str,
    pub batch: String,
    pub binding: String,
    pub completed: usize,
    pub total: usize,
    pub pending_approval: Vec<String>,
    pub current: Option<String>,
    pub next: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    pub active_assignments: Vec<ActiveAssignmentSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub elapsed_since_activation_sec: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub estimate_sec: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_milestone: Option<Option<(String, u64)>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub advisory: Option<&'static str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmptyStatusResponse {
    pub ok: bool,
    pub schema: &'static str,
    pub state: &'static str,
    pub active_batch: Option<String>,
    pub store_clear: bool,
    pub next: &'static str,
    pub capacity: CapacitySnapshot,
    pub role_routes: RoleRoutes,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveStatusResponse {
    pub ok: bool,
    pub schema: &'static str,
    #[serde(flatten)]
    pub summary: BatchSummary,
    pub capacity: CapacitySnapshot,
    pub role_routes: RoleRoutes,
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum StatusResponse {
    Empty(Box<EmptyStatusResponse>),
    Active(Box<ActiveStatusResponse>),
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanValidationResponse {
    pub ok: bool,
    pub schema: &'static str,
    pub validated: bool,
    pub batch: String,
    pub binding: String,
    pub tasks: usize,
    pub store_clear: bool,
    pub active_batch: Option<String>,
    pub warnings: Vec<String>,
    pub next: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanFrozenResponse {
    pub ok: bool,
    pub schema: &'static str,
    #[serde(flatten)]
    pub summary: BatchSummary,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum PlanResponse {
    Validated(Box<PlanValidationResponse>),
    Frozen(Box<PlanFrozenResponse>),
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DispatchBrief {
    pub role: &'static str,
    pub brief: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivatedAssignment {
    pub assignment: String,
    pub read_only: bool,
    pub activated: u64,
    pub skill_hash: String,
    pub scratch: String,
    pub dispatch: DispatchBrief,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permit_file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permit: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WaveActivationResponse {
    pub ok: bool,
    pub schema: &'static str,
    #[serde(flatten)]
    pub summary: BatchSummary,
    pub wave_size: usize,
    pub max_slots: usize,
    pub max_concurrent_writers: u32,
    pub capacity_verified: bool,
    pub assignments: Vec<ActivatedAssignment>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskInfoResponse {
    pub ok: bool,
    pub schema: &'static str,
    pub assignment: String,
    pub state: &'static str,
    pub activated: u64,
    pub scratch: String,
    pub skill_hash: String,
    pub route: &'static str,
    pub task: Task,
    pub progress: Vec<(String, u64)>,
    pub protected: Vec<String>,
    pub binding: String,
    pub baseline: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressResponse {
    pub ok: bool,
    pub schema: &'static str,
    #[serde(flatten)]
    pub summary: BatchSummary,
    pub findings: Vec<Finding>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubmitAcceptedResponse {
    pub ok: bool,
    pub schema: &'static str,
    pub assignment: String,
    pub state: &'static str,
    pub next: &'static str,
    pub findings: Vec<Finding>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubmitRejectedResponse {
    pub ok: bool,
    pub schema: &'static str,
    #[serde(flatten)]
    pub summary: BatchSummary,
    pub findings: Vec<Finding>,
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum SubmitResponse {
    Accepted(SubmitAcceptedResponse),
    Rejected(Box<SubmitRejectedResponse>),
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettleResponse {
    pub ok: bool,
    pub schema: &'static str,
    #[serde(flatten)]
    pub summary: BatchSummary,
    pub findings: Vec<Finding>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settled: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wave_size: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assignments: Option<Vec<ActivatedAssignment>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permit_file_deleted: Option<bool>,
}

#[derive(Serialize)]
pub struct UnchangedClaim {
    pub assignment: String,
    pub path: Option<String>,
    pub reason: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettledSummary {
    pub settled_count: usize,
    pub settled_assignments: Vec<String>,
    pub unsettled_assignments: Vec<String>,
    pub unchanged_claimed: Vec<UnchangedClaim>,
    pub drift_free_after_settled: Option<bool>,
    pub can_accept_settled: bool,
}

/// Redacted view of `Record` for `mr_review`.
/// Omits `permit_digest`, `before`, and `after` at compile time.
#[derive(Serialize)]
pub struct ReviewRecord {
    pub skill_hash: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub allow_pair: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reader_seal: Option<String>,
    pub activated: u64,
    pub submitted_at: Option<u64>,
    pub settled_at: Option<u64>,
    pub progress: Vec<(String, u64)>,
    pub submitted: Option<Submission>,
    pub seal: Option<String>,
    pub receipt: Option<Receipt>,
    pub changes: Vec<Delta>,
    pub findings: Vec<Finding>,
    pub approved: BTreeMap<String, Approval>,
    pub scratch: String,
}

impl From<&Record> for ReviewRecord {
    fn from(r: &Record) -> Self {
        Self {
            skill_hash: r.skill_hash.clone(),
            allow_pair: r.allow_pair,
            reader_seal: r.reader_seal.clone(),
            activated: r.activated,
            submitted_at: r.submitted_at,
            settled_at: r.settled_at,
            progress: r.progress.clone(),
            submitted: r.submitted.clone(),
            seal: r.seal.clone(),
            receipt: r.receipt.clone(),
            changes: r.changes.clone(),
            findings: r.findings.clone(),
            approved: r.approved.clone(),
            scratch: r.scratch.clone(),
        }
    }
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum ReviewRecords {
    Single(Box<ReviewRecord>),
    Many(Vec<ReviewRecord>),
}

#[derive(Serialize)]
pub struct DiffResponse {
    pub changes: Vec<Delta>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patches: Option<Vec<Option<String>>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewResponse {
    pub ok: bool,
    pub schema: &'static str,
    #[serde(flatten)]
    pub summary: BatchSummary,
    pub acceptance: Option<Approval>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drift: Option<Vec<Delta>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settled_summary: Option<SettledSummary>,
    pub records: ReviewRecords,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diff: Option<DiffResponse>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CloseResponse {
    pub ok: bool,
    pub schema: &'static str,
    #[serde(flatten)]
    pub summary: BatchSummary,
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum ToolOutput {
    Status(StatusResponse),
    Plan(PlanResponse),
    Wave(Box<WaveActivationResponse>),
    TaskInfo(Box<TaskInfoResponse>),
    Progress(Box<ProgressResponse>),
    Submit(SubmitResponse),
    Settle(Box<SettleResponse>),
    Review(Box<ReviewResponse>),
    Close(Box<CloseResponse>),
}

impl ToolOutput {
    pub fn is_ok(&self) -> bool {
        match self {
            Self::Status(_)
            | Self::Plan(_)
            | Self::Wave(_)
            | Self::TaskInfo(_)
            | Self::Close(_) => true,
            Self::Progress(r) => r.ok,
            Self::Submit(SubmitResponse::Accepted(r)) => r.ok,
            Self::Submit(SubmitResponse::Rejected(r)) => r.ok,
            Self::Settle(r) => r.ok,
            Self::Review(r) => r.ok,
        }
    }
}

pub fn require_err(ok: bool, err: impl FnOnce() -> AgentError) -> AgentResult<()> {
    if ok { Ok(()) } else { Err(err()) }
}

pub fn digest_in<T: Serialize>(project: &Path, t: &T) -> Result<String> {
    pin_in(project, &serde_json::to_vec(t).map_err(|_| "json")?)
}

fn safe_schema_ident(name: &str) -> Option<&str> {
    (!name.is_empty()
        && name.len() <= 40
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')))
    .then_some(name)
}

pub fn diagnose_json_schema(raw: &[u8], err: &serde_json::Error, expected: &str) -> AgentError {
    if expected == "plan"
        && let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(raw)
    {
        const PLAN_REQUIRED: &[&str] = &["schema", "batch", "baseline", "protected", "tasks"];
        for &req in PLAN_REQUIRED {
            if !map.contains_key(req) {
                return AgentError::with_hint(
                    "schema",
                    format!("plan: missing required field '{req}'"),
                    "plan requires schema, batch, baseline, protected, and tasks",
                );
            }
        }
        for key in map.keys() {
            if !PLAN_REQUIRED.contains(&key.as_str()) {
                let shown = safe_schema_ident(key).unwrap_or("<invalid>");
                return AgentError::with_hint(
                    "schema",
                    format!("plan: unknown field '{shown}'"),
                    "allowed plan fields: schema, batch, baseline, protected, tasks",
                );
            }
        }
        if let Some(Value::Array(tasks)) = map.get("tasks") {
            const TASK_REQUIRED: &[&str] = &[
                "id",
                "objective",
                "operations",
                "needs",
                "checks",
                "deliverables",
                "dependencies",
            ];
            const TASK_ALLOWED: &[&str] = &[
                "readOnly",
                "id",
                "objective",
                "operations",
                "needs",
                "checks",
                "deliverables",
                "dependencies",
                "workspaces",
                "estimateMinutes",
                "attempts",
                "facts",
                "milestones",
                "previewPaths",
            ];
            for (i, task) in tasks.iter().enumerate() {
                if let Some(tobj) = task.as_object() {
                    for &req in TASK_REQUIRED {
                        if !tobj.contains_key(req) {
                            return AgentError::with_hint(
                                "schema",
                                format!("tasks[{i}]: missing required field '{req}'"),
                                "each task requires id, objective, operations, needs, checks, deliverables, dependencies",
                            );
                        }
                    }
                    for key in tobj.keys() {
                        if !TASK_ALLOWED.contains(&key.as_str()) {
                            let shown = safe_schema_ident(key).unwrap_or("<invalid>");
                            return AgentError::with_hint(
                                "schema",
                                format!("tasks[{i}]: unknown field '{shown}'"),
                                "check mr_plan task schema fields (camelCase)",
                            );
                        }
                    }
                    if let Some(Value::Array(deps)) = tobj.get("dependencies") {
                        for (j, dep) in deps.iter().enumerate() {
                            let pair = matches!(
                                dep,
                                Value::Array(items)
                                    if items.len() == 2 && items.iter().all(Value::is_string)
                            );
                            if !pair {
                                return AgentError::with_hint(
                                    "schema",
                                    format!(
                                        "tasks[{i}].dependencies[{j}]: expected [taskId, kind] pair"
                                    ),
                                    "dependencies must be [taskId, kind] pairs (completed|verified|decision|accepted|committed)",
                                );
                            }
                        }
                    }
                }
            }
        }
    }
    let kind = match err.classify() {
        serde_json::error::Category::Io => "io",
        serde_json::error::Category::Syntax => "syntax",
        serde_json::error::Category::Data => "type_or_field",
        serde_json::error::Category::Eof => "unexpected_eof",
    };
    AgentError::with_hint(
        "schema",
        format!(
            "invalid {expected} JSON ({kind}) at line {} column {}",
            err.line(),
            err.column()
        ),
        "verify typed MCP tool input fields against the tool schema",
    )
}

#[derive(Deserialize)]
struct SkillReceipt {
    current: Option<SkillReceiptCurrent>,
}

#[derive(Deserialize)]
struct SkillReceiptCurrent {
    skills_dir: String,
    files: Vec<SkillReceiptFile>,
}

#[derive(Deserialize)]
struct SkillReceiptFile {
    sha256: String,
}

/// Detect the installed Developer skill SHA-256 strictly via the external skill receipt written by
/// `modelrelay skills install` (zero hardcoded provider paths such as `.opencode/skills/`).
pub fn detect_installed_developer_hash(project: &Path, exe_dir: Option<&Path>) -> Option<String> {
    let home = exe_dir?.canonicalize().ok()?;
    let canon_project = project.canonicalize().ok()?;
    let key = modelrelay_skills::sha256_hex(canon_project.to_str()?.as_bytes());
    let receipt_path = home.join("skill-state").join(key).join("receipt.json");
    let meta = fs::symlink_metadata(&receipt_path).ok()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return None;
        }
    }
    if !meta.is_file() || meta.is_symlink() || meta.len() > 2_000_000 {
        return None;
    }
    let receipt: SkillReceipt = serde_json::from_slice(&fs::read(&receipt_path).ok()?).ok()?;
    let current = receipt.current?;
    if !crate::safe(&current.skills_dir) {
        return None;
    }
    let dev_sha = current.files.get(2)?.sha256.as_str();
    if !is_hex64(dev_sha) {
        return None;
    }
    let skill_path = canon_project
        .join(&current.skills_dir)
        .join(modelrelay_skills::ROLES[2])
        .join("SKILL.md");
    let skill_meta = fs::symlink_metadata(&skill_path).ok()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if skill_meta.file_attributes() & 0x400 != 0 {
            return None;
        }
    }
    if !skill_meta.is_file() || skill_meta.is_symlink() || skill_meta.len() > 2_000_000 {
        return None;
    }
    let bytes = fs::read(&skill_path).ok()?;
    (modelrelay_skills::sha256_hex(&bytes) == dev_sha).then(|| dev_sha.to_owned())
}

// Only the activation caller sees this one-use capability. The worker receives dispatch alone.
pub fn issue_permit() -> Result<String> {
    let mut bytes = [0u8; 16];
    #[cfg(windows)]
    {
        use windows_sys::Win32::Security::Cryptography::{
            BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
        };
        // SAFETY: the system RNG needs no algorithm handle and writes exactly the buffer length.
        let status = unsafe {
            BCryptGenRandom(
                std::ptr::null_mut(),
                bytes.as_mut_ptr(),
                bytes.len() as u32,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        };
        require(status == 0, "entropy")?;
    }
    #[cfg(not(windows))]
    {
        use std::io::Read;
        fs::File::open("/dev/urandom")
            .and_then(|mut f| f.read_exact(&mut bytes))
            .map_err(|_| "entropy")?;
    }
    Ok(format!("{:032x}", u128::from_be_bytes(bytes)))
}

fn clean_in(project: &Path) -> Result<bool> {
    Ok(git_in(project, &["status", "--porcelain", "-uall"])?.is_empty())
}

fn head_in(project: &Path) -> Result<String> {
    Ok(git_in(project, &["rev-parse", "HEAD"])?.trim().into())
}

fn is_ancestor_in(project: &Path, ancestor: &str, descendant: &str) -> Result<bool> {
    use std::process::Command;
    let status = Command::new("git")
        .current_dir(project)
        .args(["merge-base", "--is-ancestor", ancestor, descendant])
        .status()
        .map_err(|_| "git")?;
    Ok(status.success())
}

fn now_secs() -> Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "clock")?
        .as_secs())
}

pub fn info(s: &State, i: usize) -> TaskInfoResponse {
    let r = &s.records[i];
    TaskInfoResponse {
        ok: true,
        schema: SCHEMA,
        assignment: s.assignment(i),
        state: s.assignment_phase(i),
        activated: r.activated,
        scratch: r.scratch.clone(),
        skill_hash: s.skill(i).to_owned(),
        route: "modelrelay/developer",
        task: s.plan.tasks[i].clone(),
        progress: r.progress.clone(),
        protected: s.plan.protected.clone(),
        binding: s.binding.clone(),
        baseline: s.head.clone(),
    }
}

pub fn approval_check(a: Approval, s: &State) -> AgentResult<Approval> {
    require_err(a.batch == s.plan.batch, || {
        AgentError::with_hint(
            "approval",
            format!(
                "approval batch '{}' does not match '{}'",
                a.batch, s.plan.batch
            ),
            "omit batch or pass the active batch ID",
        )
    })?;
    require_err(a.pending == 0, || {
        AgentError::with_hint(
            "approval",
            "approval requires pending == 0",
            "wait for all native work to settle before approving",
        )
    })?;
    require_err(a.native_settled, || {
        AgentError::with_hint(
            "approval",
            "missing native_settled attestation",
            "pass native_settled: true and a non-empty reason (plus scope_reviewed and checks_passed for approve/accept/accept_settled)",
        )
    })?;
    require_err(!a.reason.trim().is_empty(), || {
        AgentError::with_hint(
            "approval",
            "approval reason must not be empty",
            "pass a non-empty reason",
        )
    })?;
    Ok(a)
}

pub fn summary(s: &State) -> BatchSummary {
    let phase = s.phase();
    let next = match phase {
        "active" => "resume",
        "submitted" => "await_native_settlement",
        "eligible" => "activate-next",
        "verified" => "independent_review",
        "review_required" => "architect_approval",
        "blocked" => "escalate",
        _ => "none",
    };
    let action = (phase == "verified").then(|| {
        format!(
            "run independent checks, then call mr_close (action: accept) for batch {} before committing",
            s.plan.batch
        )
    });
    let active_assignments = if s.closed {
        Vec::new()
    } else {
        s.active()
            .map(|i| ActiveAssignmentSummary {
                assignment: s.assignment(i),
                state: s.assignment_phase(i),
                read_only: s.plan.tasks[i].read_only,
            })
            .collect()
    };
    let (elapsed_since_activation_sec, estimate_sec, last_milestone, advisory) = if !s.closed
        && let Some(r) = s.records.get(s.cursor)
    {
        let elapsed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
            .saturating_sub(r.activated);
        let estimate = u64::from(s.plan.tasks[s.cursor].estimate) * 60;
        let adv = (phase == "active" && elapsed >= estimate * 3)
            .then_some("stop_new_work_and_review_progress");
        (
            Some(elapsed),
            Some(estimate),
            Some(r.progress.last().cloned()),
            adv,
        )
    } else {
        (None, None, None, None)
    };
    BatchSummary {
        state: phase,
        batch: s.plan.batch.clone(),
        binding: s.binding.clone(),
        completed: s.records.len() - s.active().count(),
        total: s.plan.tasks.len(),
        pending_approval: if s.closed {
            Vec::new()
        } else {
            s.pending().into_iter().map(str::to_owned).collect()
        },
        current: if s.closed {
            None
        } else {
            s.plan.tasks.get(s.cursor).map(|_| s.assignment(s.cursor))
        },
        next,
        action,
        active_assignments,
        elapsed_since_activation_sec,
        estimate_sec,
        last_milestone,
        advisory,
    }
}

pub fn permit_path_outside(project: &Path, path: &Path, store_dir: &Path) -> AgentResult<()> {
    require_err(
        path.is_absolute()
            && !path.components().any(|c| matches!(c, Component::ParentDir))
            && path.file_name().is_some()
            && path.parent().is_some(),
        || {
            AgentError::with_hint(
                "permit_path",
                "permit file path must be an absolute file path with no '..' segments",
                "pass an absolute path outside the Git repo and outside the store directory",
            )
        },
    )?;
    let repo_root = project.canonicalize().map_err(|_| "storage")?;
    let store_canon = store_dir.canonicalize().map_err(|_| "storage")?;
    let ancestor = path.ancestors().find(|a| a.exists()).ok_or_else(|| {
        AgentError::with_hint(
            "permit_path",
            "permit file path has no existing ancestor directory",
            "pass an absolute path under an existing directory outside the repo and store",
        )
    })?;
    let anc_canon = ancestor.canonicalize().map_err(|_| "storage")?;
    require_err(
        !anc_canon.starts_with(&repo_root) && !anc_canon.starts_with(&store_canon),
        || {
            AgentError::with_hint(
                "permit_path",
                "permit file path must lie outside the Git repo and outside the store",
                "use a private temp directory outside the repo and outside MODELRELAY_AGENT_HOME",
            )
        },
    )?;
    Ok(())
}

pub fn prepare_permit_write(project: &Path, raw: &str, store_dir: &Path) -> AgentResult<PathBuf> {
    require_err(!raw.trim().is_empty(), || {
        AgentError::hint("permit_path", "pass a non-empty absolute permit file path")
    })?;
    let path = PathBuf::from(raw);
    permit_path_outside(project, &path, store_dir)?;
    require_err(fs::symlink_metadata(&path).is_err(), || {
        AgentError::with_hint(
            "permit_path",
            "permit file already exists",
            "use a fresh filename per activation so permits are never overwritten",
        )
    })?;
    let parent = path.parent().ok_or("permit_path")?;
    fs::create_dir_all(parent).map_err(|_| "storage")?;
    let repo_root = project.canonicalize().map_err(|_| "storage")?;
    let store_canon = store_dir.canonicalize().map_err(|_| "storage")?;
    let parent_canon = parent.canonicalize().map_err(|_| "storage")?;
    require_err(
        !parent_canon.starts_with(&repo_root) && !parent_canon.starts_with(&store_canon),
        || {
            AgentError::with_hint(
                "permit_path",
                "permit file parent resolves inside the Git repo or store",
                "use a private directory outside the repo and outside MODELRELAY_AGENT_HOME",
            )
        },
    )?;
    Ok(path)
}

pub fn read_permit_file(
    project: &Path,
    raw: &str,
    store_dir: &Path,
) -> AgentResult<(PathBuf, String)> {
    require_err(!raw.trim().is_empty(), || {
        AgentError::hint("permit_path", "pass a non-empty absolute permit file path")
    })?;
    let path = PathBuf::from(raw);
    permit_path_outside(project, &path, store_dir)?;
    let meta = fs::symlink_metadata(&path).map_err(|_| {
        AgentError::with_hint(
            "permit_path",
            "permit file does not exist or cannot be read",
            "pass the exact private path written at activation",
        )
    })?;
    require_err(
        !meta.file_type().is_symlink() && meta.is_file() && meta.len() <= 256,
        || {
            AgentError::detail(
                "permit_path",
                "permit file must be a small regular file (not a symlink or directory)",
            )
        },
    )?;
    let canon = path.canonicalize().map_err(|_| "storage")?;
    let repo_root = project.canonicalize().map_err(|_| "storage")?;
    let store_canon = store_dir.canonicalize().map_err(|_| "storage")?;
    require_err(
        !canon.starts_with(&repo_root) && !canon.starts_with(&store_canon),
        || {
            AgentError::detail(
                "permit_path",
                "permit file resolves inside the Git repo or store",
            )
        },
    )?;
    let content = fs::read_to_string(&path).map_err(|_| "storage")?;
    let permit = content.trim().to_owned();
    require_err(!permit.is_empty(), || {
        AgentError::detail("dispatcher_required", "permit file is empty")
    })?;
    Ok((path, permit))
}

fn inline_brief(s: &State, i: usize) -> String {
    let t = &s.plan.tasks[i];
    let hash = s.skill(i);
    let reference = s.assignment(i);
    let ops = t
        .operations
        .iter()
        .map(|g| match &g.predicate {
            Some(p) => format!("{} {}[predicate:{}]", g.op, g.path, p),
            None => format!("{} {}", g.op, g.path),
        })
        .collect::<Vec<_>>()
        .join(", ");
    let needs = if t.needs.is_empty() {
        "none (verify/fix only)".to_owned()
    } else {
        t.needs.join(", ")
    };
    let mut lines = vec![
        format!(
            "1) Load modelrelay-developer skill and verify full SHA256 {hash}. 2) Emit exact standalone READY line: READY v3.3 {reference} developer modelrelay/developer {}. 3) Start work immediately using the frozen task below (use mr_submit action \"resume\" only after context loss). On success call mr_submit (action \"submit\") once and stop; on blocker stop immediately and return FAILED {reference} without writing or submitting. Never settle.",
            &hash[..8]
        ),
        format!("Objective: {}", t.objective),
        format!(
            "Ops: {ops} | Needs: {needs} | Checks: {} | Deliverables: {}",
            t.checks.join(", "),
            t.deliverables.join(", ")
        ),
    ];
    if t.read_only {
        lines.push(
            "readOnly: true. No edits, including generated, ignored and untracked files."
                .to_owned(),
        );
    } else {
        lines.push(format!(
            "Call mr_status for batch {} before edits. No checkout mutation until every readOnly sibling has settled.",
            s.plan.batch
        ));
    }
    if !s.plan.protected.is_empty() {
        lines.push(format!("Protected: {}", s.plan.protected.join(", ")));
    }
    if !t.workspaces.is_empty() {
        let ws = t
            .workspaces
            .iter()
            .map(|w| format!("{}({}:{})", w.path, w.kind, w.ops.join(",")))
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(format!("Workspaces: {ws}"));
    }
    if !t.facts.is_empty() {
        lines.push(format!("Facts: {}", t.facts.join("; ")));
    }
    lines.push(format!("Scratch: {}", s.records[i].scratch));
    lines.join("\n")
}

fn ignored_dir_warnings(plan: &Plan, base: &Snapshot) -> Vec<String> {
    let dirs = undeclared_ignored_dirs(plan, base);
    if dirs.is_empty() {
        vec![]
    } else {
        vec![format!("undeclared_ignored_dirs: {}", dirs.join(", "))]
    }
}

fn resolve_target(db: &store::Store, s: &State, id: &str) -> AgentResult<Option<usize>> {
    let assignment = s
        .plan
        .tasks
        .iter()
        .position(|t| format!("{}.{}", s.plan.batch, t.id) == id);
    require_err(assignment.is_some() || id == s.plan.batch, || {
        if id == "BATCH" {
            AgentError::with_hint(
                "reference",
                format!(
                    "literal placeholder 'BATCH' does not match active batch '{}'",
                    s.plan.batch
                ),
                "substitute the actual batch ID instead of literal BATCH",
            )
        } else if identifier(id)
            && db
                .dir
                .join(format!("batch-{id}.json"))
                .try_exists()
                .unwrap_or(false)
        {
            AgentError::with_hint(
                "reference",
                format!(
                    "batch '{id}' is already archived; active batch is '{}'",
                    s.plan.batch
                ),
                "call mr_status without batch or pass the active batch ID",
            )
        } else {
            AgentError::detail(
                "reference",
                format!(
                    "'{id}' does not match active batch '{}' or any assignment",
                    s.plan.batch
                ),
            )
        }
    })?;
    Ok(assignment)
}

pub fn status(ctx: &Context, batch: Option<&str>) -> AgentResult<StatusResponse> {
    let cap = capacity::query_url(&ctx.relay_url);
    let role_routes = modelrelay_skills::role_routes();
    if let Some(id) = batch {
        let db = store::open_in(&ctx.project)?;
        let s = db.load()?.ok_or("no_plan")?;
        resolve_target(&db, &s, id)?;
        Ok(StatusResponse::Active(Box::new(ActiveStatusResponse {
            ok: true,
            schema: SCHEMA,
            summary: summary(&s),
            capacity: cap,
            role_routes,
        })))
    } else {
        let (_, old) = store::peek_in(&ctx.project)?;
        match old {
            Some(s) => Ok(StatusResponse::Active(Box::new(ActiveStatusResponse {
                ok: true,
                schema: SCHEMA,
                summary: summary(&s),
                capacity: cap,
                role_routes,
            }))),
            None => Ok(StatusResponse::Empty(Box::new(EmptyStatusResponse {
                ok: true,
                schema: SCHEMA,
                state: "none",
                active_batch: None,
                store_clear: true,
                next: "plan",
                capacity: cap,
                role_routes,
            }))),
        }
    }
}

pub fn plan(ctx: &Context, plan: Plan, validate_only: bool) -> AgentResult<PlanResponse> {
    require_err(
        plan.schema == SCHEMA && identifier(&plan.batch) && !plan.tasks.is_empty(),
        || {
            AgentError::with_hint(
                "schema",
                "plan requires schema == \"v3-alpha\", valid batch identifier, and non-empty tasks",
                "provide a valid typed plan object to mr_plan",
            )
        },
    )?;
    let binding = digest_in(&ctx.project, &plan)?;
    if validate_only {
        let (dir, old) = store::peek_in(&ctx.project)?;
        if let Some(ref s) = old
            && s.binding != binding
            && s.plan.batch == plan.batch
        {
            return Err(AgentError::with_hint(
                "batch_reuse",
                format!("batch '{}' already exists in active store", plan.batch),
                "use a fresh batch ID (e.g., bump batch number)",
            ));
        }
        require_err(
            !dir.join(format!("batch-{}.json", plan.batch))
                .try_exists()
                .map_err(|_| "storage")?,
            || {
                AgentError::with_hint(
                    "batch_reuse",
                    format!("batch '{}' already exists in archive", plan.batch),
                    "use a fresh batch ID (e.g., bump batch number)",
                )
            },
        )?;
        require_err(clean_in(&ctx.project)?, || {
            AgentError::with_hint(
                "baseline",
                "working tree has uncommitted changes",
                "commit or restore working tree before planning a new batch",
            )
        })?;
        require_err(head_in(&ctx.project)? == plan.baseline, || {
            AgentError::with_hint(
                "baseline",
                "HEAD does not match plan.baseline",
                "set plan.baseline to the full 40-char git rev-parse HEAD SHA",
            )
        })?;
        let base = snapshot_in(&ctx.project)?;
        validate_in(&ctx.project, &plan, &base)?;
        let warnings = ignored_dir_warnings(&plan, &base);
        let store_clear = old.as_ref().is_none_or(|s| s.closed);
        let active_batch = old
            .as_ref()
            .filter(|s| !s.closed)
            .map(|s| s.plan.batch.clone());
        return Ok(PlanResponse::Validated(Box::new(PlanValidationResponse {
            ok: true,
            schema: SCHEMA,
            validated: true,
            batch: plan.batch,
            binding,
            tasks: plan.tasks.len(),
            store_clear,
            active_batch,
            warnings,
            next: "plan",
        })));
    }

    let db = store::open_in(&ctx.project)?;
    let old = db.load()?;
    let now = now_secs()?;
    if let Some(s) = old {
        if s.binding == binding {
            return Ok(PlanResponse::Frozen(Box::new(PlanFrozenResponse {
                ok: true,
                schema: SCHEMA,
                summary: summary(&s),
                warnings: Vec::new(),
            })));
        }
        require_err(s.plan.batch != plan.batch, || {
            AgentError::with_hint(
                "batch_reuse",
                format!("batch '{}' already exists in active store", plan.batch),
                "use a fresh batch ID (e.g., bump batch number)",
            )
        })?;
        require_err(s.closed, || {
            AgentError::with_hint(
                "pending_work",
                format!(
                    "active batch '{}' is still open ({})",
                    s.plan.batch,
                    s.phase()
                ),
                "close the active batch via mr_close before planning, or pass validate_only: true",
            )
        })?;
        db.archive(&s)?;
    }
    require_err(
        !db.dir
            .join(format!("batch-{}.json", plan.batch))
            .try_exists()
            .map_err(|_| "storage")?,
        || {
            AgentError::with_hint(
                "batch_reuse",
                format!("batch '{}' already exists in archive", plan.batch),
                "use a fresh batch ID (e.g., bump batch number)",
            )
        },
    )?;
    require_err(clean_in(&ctx.project)?, || {
        AgentError::with_hint(
            "baseline",
            "working tree has uncommitted changes",
            "commit or restore working tree before planning a new batch",
        )
    })?;
    require_err(head_in(&ctx.project)? == plan.baseline, || {
        AgentError::with_hint(
            "baseline",
            "HEAD does not match plan.baseline",
            "set plan.baseline to the full 40-char git rev-parse HEAD SHA",
        )
    })?;
    let base = snapshot_in(&ctx.project)?;
    validate_in(&ctx.project, &plan, &base)?;
    let warnings = ignored_dir_warnings(&plan, &base);
    let s = State {
        head: plan.baseline.clone(),
        plan,
        binding,
        started: now,
        cursor: 0,
        records: vec![],
        base,
        blocked: false,
        closed: false,
        partial_acceptance: false,
        acceptance: None,
    };
    db.save(&s)?;
    Ok(PlanResponse::Frozen(Box::new(PlanFrozenResponse {
        ok: true,
        schema: SCHEMA,
        summary: summary(&s),
        warnings,
    })))
}

pub struct ActivateOpts<'a> {
    pub slots: Option<usize>,
    pub permit_dir: Option<&'a Path>,
    pub skill_hash: Option<&'a str>,
}

struct ReserveArgs<'a> {
    files: Option<&'a BTreeMap<String, Entry>>,
    current: &'a str,
    staged: bool,
    now: u64,
    slots: usize,
    permit_file: Option<&'a str>,
    skill_hash: &'a str,
}

fn resolve_skill_hash(ctx: &Context, explicit: Option<&str>) -> AgentResult<String> {
    if let Some(h) = explicit {
        require_err(is_hex64(h), || {
            AgentError::detail("schema", "skill_hash must be 64 lowercase hex characters")
        })?;
        return Ok(h.to_owned());
    }
    detect_installed_developer_hash(&ctx.project, ctx.exe_dir.as_deref()).ok_or_else(|| {
        AgentError::with_hint(
            "skill_not_installed",
            "no verified Developer skill receipt found for this project",
            "run 'modelrelay skills install PROJECT --binding <NAME>' or pass explicit 'skill_hash'",
        )
    })
}

fn reserve_one(
    ctx: &Context,
    s: &mut State,
    db: &store::Store,
    args: ReserveArgs<'_>,
) -> AgentResult<(ActivatedAssignment, Option<PathBuf>)> {
    let ReserveArgs {
        files,
        current,
        staged,
        now,
        slots,
        permit_file,
        skill_hash,
    } = args;
    let i = s.records.len();
    require(s.eligible(slots), "pending_work")?;
    let generated_scope_end = (i + 1).min(s.plan.tasks.len());
    let drift_ok = files.is_none_or(|f| {
        *f == s.base
            || scope::only_generated_drift(
                &s.plan,
                &s.plan.tasks[..generated_scope_end],
                &s.base,
                f,
            )
    });
    require(!staged && current == s.head && drift_ok, "drift")?;
    if let Some(f) = files
        && *f != s.base
    {
        s.base = f.clone();
    }
    let t = &s.plan.tasks[i];
    for g in &t.operations {
        require(
            (g.op == "create") != s.base.contains_key(&g.path),
            "operation",
        )?;
    }
    let prepared_permit = permit_file
        .map(|raw| prepare_permit_write(&ctx.project, raw, &db.dir))
        .transpose()?;
    let scratch = db.dir.join(format!("scratch-{}", s.assignment(i)));
    if let Err(e) = fs::create_dir(&scratch) {
        require(
            e.kind() == std::io::ErrorKind::AlreadyExists
                && scratch.canonicalize().ok()
                    == db
                        .dir
                        .canonicalize()
                        .ok()
                        .map(|p| p.join(scratch.file_name().unwrap()))
                && fs::read_dir(&scratch).is_ok_and(|mut d| d.next().is_none()),
            "scratch_conflict",
        )?;
    }
    let permit = issue_permit()?;
    s.records.push(Record {
        v31: false,
        skill_hash: skill_hash.to_owned(),
        allow_pair: slots == 2,
        reader_seal: t
            .read_only
            .then(|| reader_seal_in(&ctx.project))
            .transpose()?,
        permit_digest: pin_in(&ctx.project, permit.as_bytes())?,
        submitted_at: None,
        settled_at: None,
        activated: now,
        scratch: scratch.to_str().ok_or("encoding")?.into(),
        progress: vec![],
        submitted: None,
        seal: None,
        before: preview::capture_in(&ctx.project, t),
        after: preview::Images::new(),
        receipt: None,
        changes: vec![],
        findings: vec![],
        approved: BTreeMap::new(),
    });
    if let Some(ref p) = prepared_permit {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(p)
            .map_err(|_| "storage")?;
        f.write_all(permit.as_bytes()).map_err(|_| "storage")?;
        f.sync_all().map_err(|_| "storage")?;
    }
    let reference = s.assignment(i);
    let brief = inline_brief(s, i);
    let item = ActivatedAssignment {
        assignment: reference,
        read_only: s.plan.tasks[i].read_only,
        activated: now,
        skill_hash: s.skill(i).to_owned(),
        scratch: s.records[i].scratch.clone(),
        dispatch: DispatchBrief {
            role: "developer",
            brief,
        },
        permit_file: permit_file.map(str::to_owned),
        permit: permit_file.is_none().then_some(permit),
    };
    Ok((item, prepared_permit))
}

pub fn activate_wave(
    ctx: &Context,
    batch: &str,
    opts: ActivateOpts<'_>,
) -> AgentResult<WaveActivationResponse> {
    if let Some(n) = opts.slots {
        require_err(matches!(n, 1 | 2), || {
            AgentError::hint("slots", "max_slots must be 1 or 2")
        })?;
    }
    let (recommended, cap) = capacity::recommended_slots(&ctx.relay_url);
    let max_to_reserve = opts.slots.unwrap_or(recommended).clamp(1, 2);
    let skill_hash = resolve_skill_hash(ctx, opts.skill_hash)?;

    let db = store::open_in(&ctx.project)?;
    let mut s = db.load()?.ok_or("no_plan")?;
    let assignment = resolve_target(&db, &s, batch)?;
    require(!s.closed, "closed")?;
    require(!s.blocked, "blocked")?;
    require(assignment.is_none(), "pending_work")?;

    let current = head_in(&ctx.project)?;
    let staged = !git_in(
        &ctx.project,
        &["diff", "--cached", "--name-only", "HEAD", "--"],
    )?
    .is_empty();
    let files = snapshot_in(&ctx.project)?;
    let now = now_secs()?;

    let mut reserved = Vec::new();
    let mut created_permits = Vec::new();
    for idx in 0..max_to_reserve {
        if idx > 0 && !s.eligible(max_to_reserve) {
            break;
        }
        let next_ref = s
            .plan
            .tasks
            .get(s.records.len())
            .map(|t| format!("{}.{}", s.plan.batch, t.id));
        let pf_owned = match (opts.permit_dir, next_ref) {
            (Some(dir), Some(r)) => Some(
                dir.join(format!("{r}.permit"))
                    .to_string_lossy()
                    .into_owned(),
            ),
            _ => None,
        };
        let check_files = if idx == 0 { Some(&files) } else { None };
        match reserve_one(
            ctx,
            &mut s,
            &db,
            ReserveArgs {
                files: check_files,
                current: &current,
                staged,
                now,
                slots: max_to_reserve,
                permit_file: pf_owned.as_deref(),
                skill_hash: &skill_hash,
            },
        ) {
            Ok((item, pf)) => {
                if let Some(p) = pf {
                    created_permits.push(p);
                }
                reserved.push(item);
            }
            Err(err) => {
                for p in created_permits {
                    let _ = fs::remove_file(p);
                }
                return Err(err);
            }
        }
    }
    if let Err(e) = db.save(&s) {
        for p in created_permits {
            let _ = fs::remove_file(p);
        }
        return Err(e.into());
    }
    let mut sum = summary(&s);
    sum.next = "delegate";
    Ok(WaveActivationResponse {
        ok: true,
        schema: SCHEMA,
        summary: sum,
        wave_size: reserved.len(),
        max_slots: max_to_reserve,
        max_concurrent_writers: 1,
        capacity_verified: cap.verified,
        assignments: reserved,
    })
}

pub fn task_or_resume(ctx: &Context, target: &str) -> AgentResult<TaskInfoResponse> {
    let db = store::open_in(&ctx.project)?;
    let s = db.load()?.ok_or("no_plan")?;
    let assignment = resolve_target(&db, &s, target)?;
    let i = assignment
        .filter(|j| s.active().any(|k| k == *j))
        .ok_or("inactive")?;
    Ok(info(&s, i))
}

pub fn progress(ctx: &Context, target: &str, milestone: &str) -> AgentResult<ProgressResponse> {
    let db = store::open_in(&ctx.project)?;
    let mut s = db.load()?.ok_or("no_plan")?;
    let assignment = resolve_target(&db, &s, target)?;
    require(!s.closed, "closed")?;
    require(!s.blocked, "blocked")?;
    let i = assignment
        .filter(|j| s.active().any(|k| k == *j))
        .ok_or("inactive")?;
    require(s.assignment_phase(i) == "active", "state_or_command")?;
    require_err(identifier(milestone), || {
        AgentError::hint(
            "milestone",
            "milestone must be a single token matching [A-Za-z0-9_-]{1,64}",
        )
    })?;
    require(
        !s.records[i]
            .progress
            .iter()
            .any(|(name, _)| name == milestone),
        "repeated_milestone",
    )?;
    let current = head_in(&ctx.project)?;
    let staged = !git_in(
        &ctx.project,
        &["diff", "--cached", "--name-only", "HEAD", "--"],
    )?
    .is_empty();
    let files = snapshot_in(&ctx.project)?;
    let now = now_secs()?;
    let changes = delta(&s.plan, &s.plan.tasks[i], &s.base, &files);
    let mut f = check_common_drift(&ctx.project, &s, &files, &current, staged)?;
    for c in &changes {
        if matches!(c.class.as_str(), "unexpected" | "protected") {
            f.push(Finding::critical_path(
                c.class.clone(),
                c.path.clone(),
                None,
            ))
        }
    }
    if f.is_empty() {
        s.records[i].progress.push((milestone.into(), now));
    }
    let ok = f.iter().all(Finding::is_info);
    s.blocked = f.iter().any(Finding::is_critical);
    s.records[i].changes = changes;
    s.records[i].findings = f.clone();
    db.save(&s)?;
    Ok(ProgressResponse {
        ok,
        schema: SCHEMA,
        summary: summary(&s),
        findings: f,
    })
}

fn check_common_drift(
    project: &Path,
    s: &State,
    files: &Snapshot,
    current: &str,
    staged: bool,
) -> Result<Vec<Finding>> {
    let mut f = Vec::new();
    if staged || current != s.head {
        f.push(Finding::critical("git_drift"))
    }
    let drift = if s.active().any(|j| s.plan.tasks[j].read_only) {
        let seal = reader_seal_in(project)?;
        files != &s.base
            || s.active().any(|j| {
                s.plan.tasks[j].read_only && s.records[j].reader_seal.as_ref() != Some(&seal)
            })
    } else {
        false
    };
    if drift {
        f.push(Finding::critical("read_only_drift"));
    }
    Ok(f)
}

pub fn submit(ctx: &Context, target: &str, sub: Submission) -> AgentResult<SubmitResponse> {
    let db = store::open_in(&ctx.project)?;
    let mut s = db.load()?.ok_or("no_plan")?;
    let assignment = resolve_target(&db, &s, target)?;
    require(!s.closed, "closed")?;
    require(!s.blocked, "blocked")?;
    let i = assignment
        .filter(|j| s.active().any(|k| k == *j))
        .ok_or("inactive")?;
    require(s.assignment_phase(i) == "active", "state_or_command")?;
    require(sub.assignment == target, "reference")?;
    let current = head_in(&ctx.project)?;
    let staged = !git_in(
        &ctx.project,
        &["diff", "--cached", "--name-only", "HEAD", "--"],
    )?
    .is_empty();
    let files = snapshot_in(&ctx.project)?;
    let now = now_secs()?;
    let changes = delta(&s.plan, &s.plan.tasks[i], &s.base, &files);
    let mut f = check_common_drift(&ctx.project, &s, &files, &current, staged)?;
    f.extend(inspect(&s, i, &changes, &sub));
    let ok = f.iter().all(Finding::is_info);
    if ok {
        s.records[i].submitted_at = Some(now);
        s.records[i].submitted = Some(sub);
        let sealed = scope::seal_snapshot(&s.plan, &s.plan.tasks[i], &files);
        s.records[i].seal = Some(digest_in(&ctx.project, &sealed)?);
    }
    s.blocked = f.iter().any(Finding::is_critical);
    s.records[i].changes = changes;
    s.records[i].findings = f.clone();
    db.save(&s)?;
    if ok {
        return Ok(SubmitResponse::Accepted(SubmitAcceptedResponse {
            ok: true,
            schema: SCHEMA,
            assignment: target.to_owned(),
            state: "submitted",
            next: "stop_and_return_done",
            findings: f,
        }));
    }
    let mut sum = summary(&s);
    if !s.blocked {
        sum.next = "correct_submission";
    }
    Ok(SubmitResponse::Rejected(Box::new(SubmitRejectedResponse {
        ok: false,
        schema: SCHEMA,
        summary: sum,
        findings: f,
    })))
}

pub fn settle(
    ctx: &Context,
    target: &str,
    mut receipt: Receipt,
    permit_file: Option<&str>,
    chain_next: bool,
) -> AgentResult<SettleResponse> {
    let db = store::open_in(&ctx.project)?;
    let mut s = db.load()?.ok_or("no_plan")?;
    let assignment = resolve_target(&db, &s, target)?;
    require(!s.closed, "closed")?;
    require(!s.blocked, "blocked")?;
    let i = assignment
        .filter(|j| s.active().any(|k| k == *j))
        .ok_or("inactive")?;
    require(s.assignment_phase(i) == "submitted", "state_or_command")?;

    let permit_path = if let Some(pf) = permit_file {
        let (p, val) = read_permit_file(&ctx.project, pf, &db.dir)?;
        receipt.permit = val;
        Some(p)
    } else {
        None
    };

    require(
        receipt.permit.len() == 32
            && pin_in(&ctx.project, receipt.permit.as_bytes())? == s.records[i].permit_digest,
        "dispatcher_required",
    )?;
    receipt.permit.clear();
    require(receipt.assignment == target, "reference")?;

    let current = head_in(&ctx.project)?;
    let staged = !git_in(
        &ctx.project,
        &["diff", "--cached", "--name-only", "HEAD", "--"],
    )?
    .is_empty();
    let files = snapshot_in(&ctx.project)?;
    let now = now_secs()?;
    let changes = delta(&s.plan, &s.plan.tasks[i], &s.base, &files);
    let mut f = check_common_drift(&ctx.project, &s, &files, &current, staged)?;
    let sealed = scope::seal_snapshot(&s.plan, &s.plan.tasks[i], &files);
    let seal_matches = s.records[i].seal == Some(digest_in(&ctx.project, &sealed)?)
        || s.records[i].seal == Some(digest_in(&ctx.project, &files)?);
    if !seal_matches {
        f.push(Finding::critical("post_submission_drift"));
    }
    f.extend(receipt_findings(&s, i, &receipt, now));
    f.extend(inspect(
        &s,
        i,
        &changes,
        s.records[i].submitted.as_ref().ok_or("submission")?,
    ));
    if !receipt.settled || receipt.pending != 0 {
        f.push(Finding::error_reason(
            "unsettled",
            "settled must be true and pending (in-flight child tasks/approvals, not remaining batch tasks) must be 0",
        ))
    } else {
        s.records[i].settled_at = Some(now);
        s.records[i].receipt = Some(receipt);
    }
    let ok = f.iter().all(Finding::is_info);
    s.blocked = f.iter().any(Finding::is_critical) || !ok && s.records[i].receipt.is_some();
    s.records[i].changes = changes;
    s.records[i].findings = f.clone();
    if ok {
        s.records[i].after = preview::capture_in(&ctx.project, &s.plan.tasks[i]);
        while s
            .records
            .get(s.cursor)
            .is_some_and(|r| r.settled_at.is_some())
        {
            s.cursor += 1;
        }
        s.base = files;
    }
    db.save(&s)?;
    let permit_deleted = if ok {
        permit_path.as_ref().map(|p| fs::remove_file(p).is_ok())
    } else {
        None
    };
    if ok && chain_next && s.phase() == "eligible" {
        let next_skill = s.records[i].skill_hash.clone();
        let next_permit_file = permit_path
            .as_ref()
            .and_then(|p| p.parent())
            .and_then(|dir| {
                s.plan.tasks.get(s.records.len()).map(|t| {
                    dir.join(format!("{}.{}.permit", s.plan.batch, t.id))
                        .to_string_lossy()
                        .into_owned()
                })
            });
        let (item, created_pf) = reserve_one(
            ctx,
            &mut s,
            &db,
            ReserveArgs {
                files: None,
                current: &current,
                staged,
                now,
                slots: 1,
                permit_file: next_permit_file.as_deref(),
                skill_hash: &next_skill,
            },
        )?;
        if let Err(e) = db.save(&s) {
            if let Some(p) = created_pf {
                let _ = fs::remove_file(p);
            }
            return Err(e.into());
        }
        let mut sum = summary(&s);
        sum.next = "delegate";
        return Ok(SettleResponse {
            ok: true,
            schema: SCHEMA,
            summary: sum,
            findings: f,
            settled: Some(target.to_owned()),
            wave_size: Some(1),
            assignments: Some(vec![item]),
            permit_file_deleted: permit_deleted,
        });
    }
    Ok(SettleResponse {
        ok,
        schema: SCHEMA,
        summary: summary(&s),
        findings: f,
        settled: None,
        wave_size: None,
        assignments: None,
        permit_file_deleted: permit_deleted,
    })
}

fn diff_for_state(
    project: &Path,
    s: &State,
    j: usize,
    filter: Option<&str>,
    include_patches: bool,
) -> AgentResult<DiffResponse> {
    let record = s.records.get(j).ok_or("inactive")?;
    let live: Vec<Delta>;
    let changes = if record.settled_at.is_none() && !s.closed {
        live = delta(&s.plan, &s.plan.tasks[j], &s.base, &snapshot_in(project)?);
        &live
    } else {
        &record.changes
    };
    let selected: Vec<Delta> = changes
        .iter()
        .filter(|d| match filter {
            Some("unexpected") => matches!(d.class.as_str(), "protected" | "unexpected"),
            Some("research") => d.class == "research",
            _ => true,
        })
        .cloned()
        .collect();
    let patches = if include_patches {
        let live_after;
        let after = if record.settled_at.is_none() && !s.closed {
            live_after = preview::capture_in(project, &s.plan.tasks[j]);
            &live_after
        } else {
            &record.after
        };
        Some(
            selected
                .iter()
                .map(|c| preview::patch(c, &record.before, after))
                .collect(),
        )
    } else {
        None
    };
    Ok(DiffResponse {
        changes: selected,
        patches,
    })
}

pub fn review(
    ctx: &Context,
    target: Option<&str>,
    diff_assignment: Option<&str>,
    diff_filter: Option<&str>,
    include_patches: bool,
) -> AgentResult<ReviewResponse> {
    let db = store::open_in(&ctx.project)?;
    let s = db.load()?.ok_or("no_plan")?;
    let assignment = if let Some(id) = target {
        resolve_target(&db, &s, id)?
    } else {
        None
    };
    let i = s.cursor;
    let mut sum = summary(&s);
    let mut ok = true;
    let mut drift_out = None;
    let mut drift_free = None;
    if !s.closed {
        let current = snapshot_in(&ctx.project)?;
        let staged = !git_in(
            &ctx.project,
            &["diff", "--cached", "--name-only", "HEAD", "--"],
        )?
        .is_empty();
        let task = &s.plan.tasks[i.min(s.plan.tasks.len() - 1)];
        let settled_scope = &s.plan.tasks[..i.min(s.plan.tasks.len())];
        let review_scope = if settled_scope.is_empty() {
            std::slice::from_ref(task)
        } else {
            settled_scope
        };
        let generated_only = current == s.base
            || scope::only_generated_drift(&s.plan, review_scope, &s.base, &current);
        drift_free = Some(!staged && generated_only);
        let drift: Vec<_> = if generated_only {
            Vec::new()
        } else {
            scope::delta(&s.plan, task, &s.base, &current)
                .into_iter()
                .filter(|d| d.class != "generated")
                .collect()
        };
        if i == s.records.len() && !drift.is_empty() {
            ok = false;
            sum.next = "inspect_drift";
            drift_out = Some(drift);
        }
    }
    let settled_summary = if assignment.is_none() {
        let settled_assignments: Vec<_> = (0..s.cursor).map(|k| s.assignment(k)).collect();
        let unsettled_assignments: Vec<_> = (s.cursor..s.plan.tasks.len())
            .map(|k| s.assignment(k))
            .collect();
        let mut unchanged_claimed = Vec::new();
        for (k, r) in s.records.iter().enumerate() {
            for f in &r.findings {
                if f.code == "unchanged_claimed" {
                    unchanged_claimed.push(UnchangedClaim {
                        assignment: s.assignment(k),
                        path: f.path.clone(),
                        reason: f.reason.clone(),
                    });
                }
            }
        }
        let prefix_clean = (0..s.cursor).all(|k| {
            s.records
                .get(k)
                .is_some_and(|r| r.settled_at.is_some() && r.findings.iter().all(Finding::is_info))
        });
        let trailing_unsubmitted = (s.cursor..s.records.len())
            .all(|k| s.records[k].submitted.is_none() && s.records[k].settled_at.is_none());
        let can_accept_settled = !s.closed
            && s.blocked
            && s.cursor > 0
            && s.cursor < s.plan.tasks.len()
            && prefix_clean
            && trailing_unsubmitted
            && drift_free == Some(true);
        Some(SettledSummary {
            settled_count: s.cursor,
            settled_assignments,
            unsettled_assignments,
            unchanged_claimed,
            drift_free_after_settled: drift_free,
            can_accept_settled,
        })
    } else {
        None
    };
    let records = if let Some(j) = assignment {
        ReviewRecords::Single(Box::new(ReviewRecord::from(
            s.records.get(j).ok_or("inactive")?,
        )))
    } else {
        ReviewRecords::Many(s.records.iter().map(ReviewRecord::from).collect())
    };
    let diff = if let Some(diff_ref) = diff_assignment {
        let j = resolve_target(&db, &s, diff_ref)?.ok_or("assignment")?;
        Some(diff_for_state(
            &ctx.project,
            &s,
            j,
            diff_filter,
            include_patches,
        )?)
    } else {
        None
    };
    Ok(ReviewResponse {
        ok,
        schema: SCHEMA,
        summary: sum,
        acceptance: s.acceptance.clone(),
        drift: drift_out,
        settled_summary,
        records,
        diff,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CloseAction {
    Approve,
    Accept,
    AcceptSettled,
    Block,
    Abandon,
}

pub fn close(
    ctx: &Context,
    action: CloseAction,
    target: &str,
    approval: Option<Approval>,
) -> AgentResult<CloseResponse> {
    let db = store::open_in(&ctx.project)?;
    let mut s = db.load()?.ok_or("no_plan")?;
    let assignment = resolve_target(&db, &s, target)?;
    require(!s.closed, "closed")?;

    match action {
        CloseAction::Abandon => {
            require_err(assignment.is_none(), || {
                AgentError::hint("state", "abandon targets the batch ID, not an assignment")
            })?;
            require_err(s.blocked, || {
                AgentError::with_hint(
                    "state",
                    format!(
                        "batch '{}' is in state '{}', not 'blocked'",
                        s.plan.batch,
                        s.phase()
                    ),
                    "call mr_close (action: block) first, then abandon with native_settled and reason",
                )
            })?;
            let a = approval_check(approval.ok_or("schema")?, &s)?;
            s.acceptance = Some(a);
            s.closed = true;
            db.save(&s)?;
        }
        CloseAction::AcceptSettled => {
            require_err(assignment.is_none(), || {
                AgentError::hint(
                    "state",
                    "accept_settled targets the batch ID, not an assignment",
                )
            })?;
            require_err(s.blocked, || {
                AgentError::with_hint(
                    "state",
                    format!(
                        "batch '{}' is not blocked (state '{}')",
                        s.plan.batch,
                        s.phase()
                    ),
                    "use 'accept' for verified batches; 'accept_settled' is only for blocked batches with settled prefix tasks",
                )
            })?;
            require_err(s.cursor > 0 && s.cursor < s.plan.tasks.len(), || {
                AgentError::with_hint(
                    "state",
                    format!(
                        "batch '{}' has cursor {} of {} tasks",
                        s.plan.batch,
                        s.cursor,
                        s.plan.tasks.len()
                    ),
                    "accept_settled requires at least one settled prefix task and at least one remaining unsettled task; otherwise use 'abandon'",
                )
            })?;
            require_err(
                (0..s.cursor).all(|k| {
                    s.records.get(k).is_some_and(|r| {
                        r.settled_at.is_some() && r.findings.iter().all(Finding::is_info)
                    })
                }),
                || {
                    AgentError::detail(
                        "acceptance",
                        "settled prefix has missing settlement or non-info findings",
                    )
                },
            )?;
            require_err(
                (s.cursor..s.records.len())
                    .all(|k| s.records[k].submitted.is_none() && s.records[k].settled_at.is_none()),
                || {
                    AgentError::detail(
                        "state",
                        "trailing unsettled task already has a submission or settlement record",
                    )
                },
            )?;
            let a = approval_check(approval.ok_or("schema")?, &s)?;
            require_err(a.checks_passed && a.scope_reviewed, || {
                AgentError::with_hint(
                    "review",
                    "accept_settled requires both scope_reviewed and checks_passed",
                    "complete independent review and pass native_settled, scope_reviewed, checks_passed, and reason",
                )
            })?;
            let current = head_in(&ctx.project)?;
            let staged = !git_in(
                &ctx.project,
                &["diff", "--cached", "--name-only", "HEAD", "--"],
            )?
            .is_empty();
            let files = snapshot_in(&ctx.project)?;
            let generated_only = files == s.base
                || scope::only_generated_drift(&s.plan, &s.plan.tasks[..s.cursor], &s.base, &files);
            require_err(generated_only && !staged, || {
                AgentError::with_hint(
                    "drift",
                    "checkout drifted after the last settled task or has staged changes",
                    "inspect diff via mr_review and revert or use 'abandon'",
                )
            })?;
            s.base = files;
            let head_ok = current == s.head
                || (clean_in(&ctx.project)? && is_ancestor_in(&ctx.project, &s.head, &current)?);
            require_err(head_ok, || {
                AgentError::detail(
                    "acceptance",
                    "HEAD diverged from batch baseline without clean ancestor commit",
                )
            })?;
            s.head = current;
            s.acceptance = Some(a);
            s.partial_acceptance = true;
            s.closed = true;
            db.save(&s)?;
        }
        CloseAction::Block => {
            require(!s.blocked, "blocked")?;
            require(
                assignment.is_none_or(|j| s.active().any(|k| k == j)),
                "inactive",
            )?;
            s.blocked = true;
            db.save(&s)?;
        }
        CloseAction::Approve | CloseAction::Accept => {
            require(!s.blocked, "blocked")?;
            let current = head_in(&ctx.project)?;
            let staged = !git_in(
                &ctx.project,
                &["diff", "--cached", "--name-only", "HEAD", "--"],
            )?
            .is_empty();
            let files = snapshot_in(&ctx.project)?;
            let a = approval_check(approval.ok_or("schema")?, &s)?;
            let generated_only = files == s.base
                || scope::only_generated_drift(&s.plan, &s.plan.tasks[..s.cursor], &s.base, &files);
            require(
                a.checks_passed && a.scope_reviewed && generated_only && !staged,
                "review",
            )?;
            s.base = files;
            let i = s.cursor;
            if action == CloseAction::Approve {
                let j = assignment.ok_or("assignment")?;
                require(
                    s.phase() == "review_required"
                        && s.pending().contains(&s.plan.tasks[j].id.as_str()),
                    "dependency",
                )?;
                let committed = s.plan.tasks[i]
                    .dependencies
                    .iter()
                    .any(|(id, k)| *id == s.plan.tasks[j].id && k == "committed");
                if committed {
                    require(
                        current != s.head
                            && clean_in(&ctx.project)?
                            && git_in(&ctx.project, &["rev-parse", "HEAD^"])?.trim() == s.head,
                        "commit",
                    )?;
                    s.head = current;
                } else {
                    require(current == s.head, "baseline")?;
                }
                s.records[j].approved.insert(s.plan.tasks[i].id.clone(), a);
            } else {
                let head_ok = current == s.head
                    || (clean_in(&ctx.project)?
                        && is_ancestor_in(&ctx.project, &s.head, &current)?);
                require(
                    assignment.is_none() && s.phase() == "verified" && head_ok,
                    "acceptance",
                )?;
                s.head = current;
                s.acceptance = Some(a);
                s.closed = true;
            }
            db.save(&s)?;
        }
    }
    Ok(CloseResponse {
        ok: true,
        schema: SCHEMA,
        summary: summary(&s),
    })
}
