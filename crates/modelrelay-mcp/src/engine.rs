//! Core typed agent workflow engine backing `modelrelay mcp`.
use crate::{
    Result,
    capacity::{self, CapacitySnapshot},
    contract::*,
    git_in,
    mcp::RoleScope,
    normalize_rel_path, pin_in, preview,
    project_settings::{
        self, ProjectSettings, ProjectSettingsApplied, ProjectSettingsPlan, SettingsScope,
    },
    require,
    scope::{
        self, Delta, Entry, Grant, Snapshot, Workspace, delta, reader_seal_in_for_plan,
        snapshot_in_for_plan, undeclared_ignored_dirs,
    },
    store::{self, SCHEMA},
};
use modelrelay_skills::RoleRoutes;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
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

/// Content-free structured blocker emitted during validate-all-before-mutate checks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ValidationIssue {
    pub code: &'static str,
    pub severity: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<&'static str>,
    pub recoverable: bool,
}

impl ValidationIssue {
    pub fn error(code: &'static str, detail: impl Into<String>) -> Self {
        Self {
            code,
            severity: "error",
            field: None,
            task: None,
            path: None,
            detail: Some(detail.into()),
            hint: None,
            recoverable: true,
        }
    }

    pub fn critical(code: &'static str, detail: impl Into<String>) -> Self {
        Self {
            code,
            severity: "critical",
            field: None,
            task: None,
            path: None,
            detail: Some(detail.into()),
            hint: None,
            recoverable: false,
        }
    }

    pub fn with_field(mut self, field: impl Into<String>) -> Self {
        self.field = Some(field.into());
        self
    }

    pub fn with_task(mut self, task: impl Into<String>) -> Self {
        self.task = Some(task.into());
        self
    }

    pub fn with_path(mut self, path: impl Into<String>) -> Self {
        self.path = Some(path.into());
        self
    }

    pub fn with_hint(mut self, hint: &'static str) -> Self {
        self.hint = Some(hint);
        self
    }

    pub fn non_recoverable(mut self) -> Self {
        self.recoverable = false;
        self
    }

    pub fn from_finding(f: &Finding) -> Self {
        let code: &'static str = match f.code.as_str() {
            "git_drift" => "git_drift",
            "read_only_drift" => "read_only_drift",
            "post_submission_drift" => "post_submission_drift",
            "protected" => "protected",
            "unexpected" => "unexpected",
            "predicate" => "predicate",
            "missing_change" => "missing_change",
            "check" => "check",
            "deliverable" => "deliverable",
            "outcome" => "outcome",
            "skill_hash" => "skill_hash",
            "receipt" => "receipt",
            "native_identity" => "native_identity",
            "unsettled" => "unsettled",
            "missing_submission" => "missing_submission",
            "clock" => "clock",
            "unchanged_reason" => "unchanged_reason",
            "unchanged_outside_scope" => "unchanged_outside_scope",
            "changed_but_claimed_unchanged" => "changed_but_claimed_unchanged",
            _ => "finding",
        };
        let critical = f.is_critical();
        let detail = f.reason.clone().or_else(|| {
            match (f.code.as_str(), f.name.as_deref(), f.path.as_deref()) {
                ("check", Some(name), _) => Some(format!(
                    "missing or non-zero check '{name}' (keys in checks must match the exact verbatim Checks entry)"
                )),
                ("deliverable", Some(name), _) => Some(format!(
                    "missing or empty deliverable '{name}' (keys in deliverables must match the exact verbatim Deliverables entry)"
                )),
                ("predicate", _, Some(path)) => {
                    Some(format!("missing conditional predicate evidence for '{path}'"))
                }
                ("missing_change", _, Some(path)) => Some(format!(
                    "granted path '{path}' was not modified and not declared in unchanged"
                )),
                _ => Some(f.code.clone()),
            }
        });
        Self {
            code,
            severity: if critical { "critical" } else { "error" },
            field: f.name.clone(),
            task: None,
            path: f.path.clone(),
            detail,
            hint: None,
            recoverable: !critical,
        }
    }
}

#[derive(Debug)]
pub struct AgentError {
    pub code: &'static str,
    pub detail: Option<String>,
    pub hint: Option<&'static str>,
    pub next: Option<&'static str>,
    pub errors: Vec<ValidationIssue>,
}

pub type AgentResult<T> = std::result::Result<T, AgentError>;

#[derive(Serialize)]
pub struct ErrorPayload<'a> {
    pub ok: bool,
    pub schema: u32,
    pub code: &'static str,
    pub next: &'static str,
    pub unevaluated: [&'static str; 1],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<&'static str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: &'a Vec<ValidationIssue>,
}

impl AgentError {
    pub fn detail(code: &'static str, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: Some(detail.into()),
            hint: None,
            next: None,
            errors: Vec::new(),
        }
    }
    pub fn with_hint(code: &'static str, detail: impl Into<String>, hint: &'static str) -> Self {
        Self {
            code,
            detail: Some(detail.into()),
            hint: Some(hint),
            next: None,
            errors: Vec::new(),
        }
    }
    pub fn hint(code: &'static str, hint: &'static str) -> Self {
        Self {
            code,
            detail: None,
            hint: Some(hint),
            next: None,
            errors: Vec::new(),
        }
    }
    pub fn with_next(mut self, next: &'static str) -> Self {
        self.next = Some(next);
        self
    }
    pub fn from_issues(issues: Vec<ValidationIssue>) -> Self {
        let Some(first) = issues.first() else {
            return Self::from("validation");
        };
        Self {
            code: first.code,
            detail: first.detail.clone(),
            hint: first.hint,
            next: None,
            errors: issues,
        }
    }
    pub fn to_payload(&self) -> ErrorPayload<'_> {
        ErrorPayload {
            ok: false,
            schema: SCHEMA,
            code: self.code,
            next: self.next.unwrap_or("review"),
            unevaluated: ["remaining_checks"],
            detail: self.detail.as_deref(),
            hint: self.hint,
            errors: &self.errors,
        }
    }
}

impl From<&'static str> for AgentError {
    fn from(code: &'static str) -> Self {
        Self {
            code,
            detail: None,
            hint: None,
            next: None,
            errors: Vec::new(),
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
    pub next_hint: Option<String>,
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
pub struct ProjectSettingsStatusSummary {
    pub repo_file: &'static str,
    pub repo_present: bool,
    pub local_present: bool,
    pub effective: ProjectSettings,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub detected_ignored_dirs: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppliedProjectSettingsSummary {
    pub repo_present: bool,
    pub local_present: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub protected_added: Vec<String>,
    pub workspaces_added: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSettingsProposeResponse {
    pub ok: bool,
    pub schema: u32,
    pub action: &'static str,
    pub next: &'static str,
    pub next_hint: &'static str,
    #[serde(flatten)]
    pub plan: ProjectSettingsPlan,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSettingsApplyResponse {
    pub ok: bool,
    pub schema: u32,
    pub action: &'static str,
    pub next: &'static str,
    pub next_hint: &'static str,
    #[serde(flatten)]
    pub applied: ProjectSettingsApplied,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResearchRouting {
    pub mode: &'static str,
    pub role: &'static str,
    pub skill: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skill_hash: Option<String>,
    pub route: String,
    #[serde(rename = "override", skip_serializing_if = "Option::is_none")]
    pub route_override: Option<RouteOverride>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub leaf_skill: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub leaf_skill_hash: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub leaf_route: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub leaf_override: Option<RouteOverride>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ready_line: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brief: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowPlan {
    pub mode: &'static str,
    pub role: &'static str,
    pub skill: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skill_hash: Option<String>,
    pub route: String,
    pub isolation: &'static str,
    #[serde(rename = "override", skip_serializing_if = "Option::is_none")]
    pub route_override: Option<RouteOverride>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ready_line: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brief: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmptyStatusResponse {
    pub ok: bool,
    pub schema: u32,
    pub state: &'static str,
    pub active_batch: Option<String>,
    pub store_clear: bool,
    pub next: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_hint: Option<String>,
    pub capacity: CapacitySnapshot,
    pub role_routes: RoleRoutes,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub research_routing: Option<ResearchRouting>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_settings: Option<ProjectSettingsStatusSummary>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveStatusResponse {
    pub ok: bool,
    pub schema: u32,
    #[serde(flatten)]
    pub summary: BatchSummary,
    pub capacity: CapacitySnapshot,
    pub role_routes: RoleRoutes,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub research_routing: Option<ResearchRouting>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_settings: Option<ProjectSettingsStatusSummary>,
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
    pub schema: u32,
    pub validated: bool,
    pub batch: String,
    pub binding: String,
    pub tasks: usize,
    pub store_clear: bool,
    pub active_batch: Option<String>,
    pub warnings: Vec<String>,
    pub workflow: WorkflowPlan,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub applied_project_settings: Option<AppliedProjectSettingsSummary>,
    pub next: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanFrozenResponse {
    pub ok: bool,
    pub schema: u32,
    #[serde(flatten)]
    pub summary: BatchSummary,
    pub workflow: WorkflowPlan,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub applied_project_settings: Option<AppliedProjectSettingsSummary>,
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
    pub skill: &'static str,
    pub skill_hash: String,
    pub route: String,
    pub isolation: &'static str,
    #[serde(rename = "override", skip_serializing_if = "Option::is_none")]
    pub route_override: Option<RouteOverride>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub sync_worktree_required: bool,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brief_file: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WaveActivationResponse {
    pub ok: bool,
    pub schema: u32,
    #[serde(flatten)]
    pub summary: BatchSummary,
    pub wave_size: usize,
    pub max_slots: usize,
    pub max_concurrent_writers: u32,
    pub capacity_verified: bool,
    pub assignments: Vec<ActivatedAssignment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permit_file_deleted: Option<bool>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskInfoResponse {
    pub ok: bool,
    pub schema: u32,
    pub assignment: String,
    pub state: &'static str,
    pub activated: u64,
    pub scratch: String,
    pub skill_hash: String,
    pub route: String,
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
    pub schema: u32,
    #[serde(flatten)]
    pub summary: BatchSummary,
    pub findings: Vec<Finding>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubmitAcceptedResponse {
    pub ok: bool,
    pub schema: u32,
    pub assignment: String,
    pub state: &'static str,
    pub next: &'static str,
    pub findings: Vec<Finding>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubmitRejectedResponse {
    pub ok: bool,
    pub schema: u32,
    #[serde(flatten)]
    pub summary: BatchSummary,
    pub findings: Vec<Finding>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<ValidationIssue>,
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum SubmitResponse {
    Accepted(SubmitAcceptedResponse),
    Rejected(Box<SubmitRejectedResponse>),
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncWorktreeResponse {
    pub ok: bool,
    pub schema: u32,
    pub assignment: String,
    pub worktree: String,
    pub synced_paths: Vec<String>,
    pub next: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettleResponse {
    pub ok: bool,
    pub schema: u32,
    #[serde(flatten)]
    pub summary: BatchSummary,
    pub findings: Vec<Finding>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<ValidationIssue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settled: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wave_size: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assignments: Option<Vec<ActivatedAssignment>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permit_file_deleted: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree_cleaned: Option<bool>,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accept_settled_blocker: Option<&'static str>,
}

/// Compile-time redacted view of `FailedAttempt` omitting `permit_digest`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewFailedAttempt {
    pub attempt: u32,
    pub native_id: String,
    pub child_id: String,
    pub events: Vec<String>,
    pub reason: String,
    pub timestamp: u64,
    pub revoked_at: u64,
}

impl From<&FailedAttempt> for ReviewFailedAttempt {
    fn from(f: &FailedAttempt) -> Self {
        Self {
            attempt: f.attempt,
            native_id: f.native_id.clone(),
            child_id: f.child_id.clone(),
            events: f.events.clone(),
            reason: f.reason.clone(),
            timestamp: f.timestamp,
            revoked_at: f.revoked_at,
        }
    }
}

/// Redacted view of `Record` for `mr_review`.
/// Omits `permit_digest`, `before`, `after`, and `failed_attempts[].permit_digest` at compile time.
#[derive(Serialize)]
pub struct ReviewRecord {
    pub skill_hash: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub route: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub isolation: Option<String>,
    #[serde(rename = "worktreePath", skip_serializing_if = "Option::is_none")]
    pub worktree_path: Option<String>,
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
    #[serde(rename = "failedAttempts", skip_serializing_if = "Vec::is_empty")]
    pub failed_attempts: Vec<ReviewFailedAttempt>,
}

impl ReviewRecord {
    fn from_state(s: &State, i: usize, r: &Record) -> Self {
        let route = s
            .plan
            .tasks
            .get(i)
            .and_then(|t| t.route_override.as_ref())
            .map(RouteOverride::canonical_route);
        Self {
            skill_hash: r.skill_hash.clone(),
            route,
            isolation: r.isolation.clone(),
            worktree_path: r.worktree_path.clone(),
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
            failed_attempts: r
                .failed_attempts
                .iter()
                .map(ReviewFailedAttempt::from)
                .collect(),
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
    pub schema: u32,
    #[serde(flatten)]
    pub summary: BatchSummary,
    pub acceptance: Option<Approval>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drift: Option<Vec<Delta>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settled_summary: Option<SettledSummary>,
    pub records: ReviewRecords,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub amendments: Vec<ScopeAmendment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diff: Option<DiffResponse>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CloseResponse {
    pub ok: bool,
    pub schema: u32,
    #[serde(flatten)]
    pub summary: BatchSummary,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amendment: Option<ScopeAmendment>,
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum ToolOutput {
    Status(StatusResponse),
    Plan(PlanResponse),
    ProjectSettingsPropose(Box<ProjectSettingsProposeResponse>),
    ProjectSettingsApply(Box<ProjectSettingsApplyResponse>),
    Wave(Box<WaveActivationResponse>),
    TaskInfo(Box<TaskInfoResponse>),
    Progress(Box<ProgressResponse>),
    SyncWorktree(Box<SyncWorktreeResponse>),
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
            | Self::ProjectSettingsPropose(_)
            | Self::ProjectSettingsApply(_)
            | Self::Wave(_)
            | Self::TaskInfo(_)
            | Self::SyncWorktree(_)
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
        let mut issues = Vec::new();
        const PLAN_REQUIRED: &[&str] = &["schema", "batch", "baseline", "protected", "tasks"];
        for &req in PLAN_REQUIRED {
            if !map.contains_key(req) {
                issues.push(
                    ValidationIssue::error(
                        "schema",
                        format!("plan: missing required field '{req}'"),
                    )
                    .with_field(req)
                    .with_hint("plan requires schema, batch, baseline, protected, and tasks"),
                );
            }
        }
        for key in map.keys() {
            if !PLAN_REQUIRED.contains(&key.as_str()) {
                let shown = safe_schema_ident(key).unwrap_or("<invalid>");
                issues.push(
                    ValidationIssue::error("schema", format!("plan: unknown field '{shown}'"))
                        .with_field(shown)
                        .with_hint(
                            "allowed plan fields: schema, batch, baseline, protected, tasks",
                        ),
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
                "override",
            ];
            for (i, task) in tasks.iter().enumerate() {
                if let Some(tobj) = task.as_object() {
                    for &req in TASK_REQUIRED {
                        if !tobj.contains_key(req) {
                            issues.push(
                                ValidationIssue::error(
                                    "schema",
                                    format!("tasks[{i}]: missing required field '{req}'"),
                                )
                                .with_field(format!("tasks[{i}].{req}"))
                                .with_hint("each task requires id, objective, operations, needs, checks, deliverables, dependencies"),
                            );
                        }
                    }
                    for key in tobj.keys() {
                        if !TASK_ALLOWED.contains(&key.as_str()) {
                            let shown = safe_schema_ident(key).unwrap_or("<invalid>");
                            issues.push(
                                ValidationIssue::error(
                                    "schema",
                                    format!("tasks[{i}]: unknown field '{shown}'"),
                                )
                                .with_field(format!("tasks[{i}].{shown}"))
                                .with_hint("check mr_plan task schema fields (camelCase)"),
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
                                issues.push(
                                    ValidationIssue::error(
                                        "schema",
                                        format!(
                                            "tasks[{i}].dependencies[{j}]: expected [taskId, kind] pair"
                                        ),
                                    )
                                    .with_field(format!("tasks[{i}].dependencies[{j}]"))
                                    .with_hint("dependencies must be [taskId, kind] pairs (completed|verified|decision|accepted|committed)"),
                                );
                            }
                        }
                    }
                }
            }
        }
        if !issues.is_empty() {
            return AgentError::from_issues(issues);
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledSkills {
    pub architect: String,
    pub coordinator: String,
    pub developer: String,
    pub skills_dir: String,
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

fn verify_role_skill_file(
    canon_project: &Path,
    skills_dir: &str,
    role_name: &str,
    expected_sha: &str,
) -> Option<String> {
    if !is_hex64(expected_sha) {
        return None;
    }
    let skill_path = canon_project
        .join(skills_dir)
        .join(role_name)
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
    (modelrelay_skills::sha256_hex(&bytes) == expected_sha).then(|| expected_sha.to_owned())
}

/// Verify all three installed role skills (architect, coordinator, developer) strictly via the
/// external skill receipt written by `modelrelay skills install`.
pub fn detect_installed_skills(project: &Path, exe_dir: Option<&Path>) -> Option<InstalledSkills> {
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
    if !crate::safe(&current.skills_dir) || current.files.len() != 3 {
        return None;
    }
    let architect = verify_role_skill_file(
        &canon_project,
        &current.skills_dir,
        modelrelay_skills::ROLES[0],
        &current.files[0].sha256,
    )?;
    let coordinator = verify_role_skill_file(
        &canon_project,
        &current.skills_dir,
        modelrelay_skills::ROLES[1],
        &current.files[1].sha256,
    )?;
    let developer = verify_role_skill_file(
        &canon_project,
        &current.skills_dir,
        modelrelay_skills::ROLES[2],
        &current.files[2].sha256,
    )?;
    Some(InstalledSkills {
        architect,
        coordinator,
        developer,
        skills_dir: current.skills_dir,
    })
}

pub fn detect_installed_developer_hash(project: &Path, exe_dir: Option<&Path>) -> Option<String> {
    detect_installed_skills(project, exe_dir).map(|s| s.developer)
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
    use std::process::{Command, Stdio};
    let mut cmd = Command::new("git");
    cmd.current_dir(project)
        .args(["merge-base", "--is-ancestor", ancestor, descendant])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let status = cmd.status().map_err(|_| "git")?;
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
        route: s.expected_route(i),
        task: scope::effective_task(s, i),
        progress: r.progress.clone(),
        protected: s.plan.protected.clone(),
        binding: s.binding.clone(),
        baseline: s.head.clone(),
    }
}

pub fn collect_approval_issues(a: &Approval, s: &State, issues: &mut Vec<ValidationIssue>) {
    if a.batch != s.plan.batch {
        issues.push(
            ValidationIssue::error(
                "approval",
                format!(
                    "approval batch '{}' does not match '{}'",
                    a.batch, s.plan.batch
                ),
            )
            .with_field("batch")
            .with_hint("omit batch or pass the active batch ID"),
        );
    }
    if a.pending != 0 {
        issues.push(
            ValidationIssue::error("approval", "approval requires pending == 0")
                .with_field("pending")
                .with_hint("wait for all native work to settle before approving"),
        );
    }
    if !a.native_settled {
        issues.push(
            ValidationIssue::error("approval", "missing native_settled attestation")
                .with_field("native_settled")
                .with_hint("pass native_settled: true and a non-empty reason (plus scope_reviewed and checks_passed for approve/accept/accept_settled)"),
        );
    }
    if a.reason.trim().is_empty() {
        issues.push(
            ValidationIssue::error("approval", "approval reason must not be empty")
                .with_field("reason")
                .with_hint("pass a non-empty reason"),
        );
    }
}

pub fn summary(s: &State) -> BatchSummary {
    let phase = s.phase();
    let (next, next_hint) = match phase {
        "active" => {
            let resumed_amendment = s.active().any(|i| {
                s.records[i].submitted.is_none()
                    && s.amendments
                        .iter()
                        .rev()
                        .find(|a| a.task_id == s.plan.tasks[i].id)
                        .is_some_and(|a| a.revalidation_outcome == "resumed")
            });
            if resumed_amendment {
                (
                    "resume_developer",
                    Some(
                        "Scope was amended in resume mode and assignment remains active. Resume the SAME Coordinator/Developer thread with the updated scope (do NOT re-activate or replace); Developer may call mr_submit(action: 'resume'), finish edits/checks, and call mr_submit(action: 'submit')."
                            .to_owned(),
                    ),
                )
            } else {
                (
                    "resume",
                    Some(
                        "Wait for active delegated child threads to finish before settling."
                            .to_owned(),
                    ),
                )
            }
        }
        "submitted" => (
            "settle",
            Some(
                "Assignment is already in 'submitted' state and ready for mr_settle with its permit_file. Do NOT ask the Developer to retry mr_submit."
                    .to_owned(),
            ),
        ),
        "eligible" if s.is_coordinated() && s.records.is_empty() => (
            "delegate_coordinator",
            Some(
                "Coordinated multi-task batch: do NOT call mr_activate_wave from Architect. Dispatch ONE Implementation Coordinator using workflow.brief verbatim; the Coordinator calls mr_activate_wave with coordinator: true."
                    .to_owned(),
            ),
        ),
        "eligible" => (
            "activate-next",
            Some("Call mr_activate_wave to reserve the next eligible wave.".to_owned()),
        ),
        "verified" => (
            "independent_review",
            Some(
                "Run independent review/checks, then call mr_close(action: 'accept') BEFORE staging or committing."
                    .to_owned(),
            ),
        ),
        "review_required" => (
            "architect_approval",
            Some(
                "Verify completed prerequisite task(s) and call mr_close(action: 'approve') to unlock the next wave."
                    .to_owned(),
            ),
        ),
        "blocked" => (
            "escalate",
            Some(
                "Inspect mr_review for findings; use Recovery Path 1 (amend_scope), Path 2 (accept_settled), or Path 3 (abandon)."
                    .to_owned(),
            ),
        ),
        _ => ("none", None),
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
        next_hint,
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

fn needs_worktree_sync(s: &State) -> bool {
    s.head_base
        .as_ref()
        .is_some_and(|hb| scope::tracked_only(&s.base) != *hb)
}

fn resolve_worktree_root(
    main_repo: &Path,
    ctx_project: &Path,
    explicit_worktree: Option<&str>,
) -> AgentResult<PathBuf> {
    if let Some(raw) = explicit_worktree {
        if raw.trim().is_empty() {
            return Err(AgentError::with_hint(
                "worktree_required",
                "worktree path must not be empty",
                "pass the linked worktree path in 'worktree'",
            ));
        }
        return store::verify_linked_worktree(main_repo, Path::new(raw)).map_err(|code| {
            AgentError::with_hint(
                code,
                "worktree must be a registered linked Git worktree distinct from the main repo",
                "pass the linked worktree path created by the host (never the main checkout)",
            )
        });
    }
    store::verify_linked_worktree(main_repo, ctx_project).map_err(|_| {
        AgentError::with_hint(
            "worktree_required",
            "worktree-isolated assignment requires a linked Git worktree path",
            "pass your linked worktree path in 'worktree' or call mr_submit with 'project' set to your worktree",
        )
    })
}

fn inline_brief(s: &State, i: usize, main_repo: &Path) -> String {
    let t = scope::effective_task(s, i);
    let hash = s.skill(i);
    let reference = s.assignment(i);
    let route = s.expected_route(i);
    let is_wt = s.records[i].is_worktree();
    let sync_req = is_wt && s.records[i].worktree_sync_required;
    let main_display = main_repo.to_string_lossy();
    let main_display = main_display.strip_prefix(r"\\?\").unwrap_or(&main_display);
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
            "1) Load modelrelay-developer skill and verify full SHA256 {hash}. 2) Emit exact standalone READY line: READY {} {reference} developer {route} {}. 3) Start work immediately using the frozen task below (use mr_submit action \"resume\" only after context loss). On success call mr_submit (action \"submit\") once and stop; on blocker stop immediately and return FAILED {reference} without writing or submitting. Never settle.",
            modelrelay_skills::VERSION,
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
    } else if is_wt {
        if sync_req {
            lines.push(
                "isolation: worktree. Call mr_submit (action \"sync_worktree\", passing your worktree path) once immediately after READY before reading or editing files."
                    .to_owned(),
            );
        }
        lines.push(format!(
            "isolation: worktree. Main repo: {main_display}. Edit and run checks strictly inside your linked worktree and pass your worktree path on mr_submit. Never edit the main checkout."
        ));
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

fn build_research_routing(
    ctx: &Context,
    role_routes: &RoleRoutes,
    tasks: u32,
    override_opt: Option<RouteOverride>,
) -> ResearchRouting {
    let skills = detect_installed_skills(&ctx.project, ctx.exe_dir.as_deref());
    let leaf_route = override_opt
        .as_ref()
        .map(RouteOverride::canonical_route)
        .unwrap_or_else(|| role_routes.research.architect.clone());
    if tasks == 1 {
        let arch_hash = skills.as_ref().map(|s| s.architect.clone());
        let short = arch_hash.as_deref().map(|h| &h[..8]).unwrap_or("<HASH8>");
        let ver = modelrelay_skills::VERSION;
        let ready_line = Some(format!("READY {ver} R/1 architect {leaf_route} {short}"));
        ResearchRouting {
            mode: "direct",
            role: "architect",
            skill: "modelrelay-architect",
            skill_hash: arch_hash,
            route: leaf_route,
            route_override: override_opt,
            leaf_skill: None,
            leaf_skill_hash: None,
            leaf_route: None,
            leaf_override: None,
            ready_line,
            brief: None,
        }
    } else {
        let coord_hash = skills.as_ref().map(|s| s.coordinator.clone());
        let arch_hash = skills.as_ref().map(|s| s.architect.clone());
        let coord_short = coord_hash.as_deref().map(|h| &h[..8]).unwrap_or("<HASH8>");
        let coord_route = role_routes.research.coordinator.clone();
        let ver = modelrelay_skills::VERSION;
        let ready = format!("READY {ver} R/C/1 coordinator {coord_route} {coord_short}");
        let brief = format!(
            "1) Load modelrelay-coordinator skill and verify full SHA256 {}. 2) Emit exact standalone READY line: {ready}. 3) Serialize {tasks} read-only research leaves sequentially using modelrelay-architect (SHA256 {}) on route {leaf_route}; require external scratch for large outputs and return concise findings to root.",
            coord_hash.as_deref().unwrap_or("<COORDINATOR_SHA256>"),
            arch_hash.as_deref().unwrap_or("<ARCHITECT_SHA256>"),
        );
        ResearchRouting {
            mode: "coordinated",
            role: "coordinator",
            skill: "modelrelay-coordinator",
            skill_hash: coord_hash,
            route: coord_route,
            route_override: None,
            leaf_skill: Some("modelrelay-architect"),
            leaf_skill_hash: arch_hash,
            leaf_route: Some(leaf_route),
            leaf_override: override_opt,
            ready_line: Some(ready),
            brief: Some(brief),
        }
    }
}

fn build_workflow_plan(ctx: &Context, plan: &Plan, prefer_direct: bool) -> WorkflowPlan {
    let skills = detect_installed_skills(&ctx.project, ctx.exe_dir.as_deref());
    let role_routes = modelrelay_skills::role_routes();
    let direct = plan.tasks.len() == 1 || prefer_direct;
    if direct {
        let first_override = plan.tasks.first().and_then(|t| t.route_override.clone());
        let route = first_override
            .as_ref()
            .map(RouteOverride::canonical_route)
            .unwrap_or(role_routes.developer);
        WorkflowPlan {
            mode: "direct",
            role: "developer",
            skill: "modelrelay-developer",
            skill_hash: skills.map(|s| s.developer),
            route,
            isolation: "shared",
            route_override: first_override,
            ready_line: None,
            brief: None,
        }
    } else {
        let coord_hash = skills.map(|s| s.coordinator);
        let short = coord_hash.as_deref().map(|h| &h[..8]).unwrap_or("<HASH8>");
        let coord_route = role_routes.coordinator;
        let ver = modelrelay_skills::VERSION;
        let ready = format!(
            "READY {ver} {}/C/1 coordinator {coord_route} {short}",
            plan.batch
        );
        let project_display = ctx.project.to_string_lossy();
        let brief = format!(
            "Authorized ModelRelay {ver} Implementation Coordinator assignment for repository {project_display}, batch {} ({} tasks). ModelRelay MCP tools (mr_status, mr_activate_wave, mr_settle, mr_close) are provided by the local `modelrelay` MCP server (via Code Mode `tools.modelrelay.*` / `search` or direct MCP calls). Steps: 1) Load modelrelay-coordinator skill in this repository and verify full SHA256 {}. 2) Emit exact standalone READY line: {ready}. 3) Call mr_activate_wave({{ project: \"{project_display}\", batch: \"{}\", coordinator: true, permit_dir: \"<private-dir-outside-repo>\", brief_file: true }}) alongside platform capability discovery, then dispatch each assignment verbatim and settle via mr_settle. Keep permits strictly private via permit_dir/permit_file. Return DONE {} when verified or escalate on blocker.",
            plan.batch,
            plan.tasks.len(),
            coord_hash.as_deref().unwrap_or("<COORDINATOR_SHA256>"),
            plan.batch,
            plan.batch,
        );
        WorkflowPlan {
            mode: "coordinated",
            role: "coordinator",
            skill: "modelrelay-coordinator",
            skill_hash: coord_hash,
            route: coord_route,
            isolation: "shared",
            route_override: None,
            ready_line: Some(ready),
            brief: Some(brief),
        }
    }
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

fn load_project_settings_summary(ctx: &Context) -> Option<ProjectSettingsStatusSummary> {
    let loaded = project_settings::load_effective(&ctx.project, ctx.exe_dir.as_deref()).ok()?;
    Some(ProjectSettingsStatusSummary {
        repo_file: project_settings::REPO_SETTINGS_REL_PATH,
        repo_present: loaded.repo_present,
        local_present: loaded.local_present,
        effective: loaded.effective,
        detected_ignored_dirs: loaded.detected_ignored_dirs,
    })
}

pub fn status(
    ctx: &Context,
    batch: Option<&str>,
    research_tasks: Option<u32>,
    research_override: Option<RouteOverride>,
) -> AgentResult<StatusResponse> {
    let mut issues = Vec::new();
    if let Some(n) = research_tasks
        && !(1..=32).contains(&n)
    {
        issues.push(
            ValidationIssue::error("schema", "research_tasks must be between 1 and 32")
                .with_field("research_tasks"),
        );
    }
    if let Some(ref ov) = research_override {
        if research_tasks.is_none() {
            issues.push(
                ValidationIssue::error(
                    "schema",
                    "research_override requires research_tasks to be set",
                )
                .with_field("research_override"),
            );
        }
        if let Err(msg) = validate_override(ov) {
            issues.push(ValidationIssue::error("override", msg).with_field("research_override"));
        }
    }
    if !issues.is_empty() {
        return Err(AgentError::from_issues(issues));
    }

    let cap = capacity::query_url(&ctx.relay_url);
    let role_routes = modelrelay_skills::role_routes();
    let research_routing =
        research_tasks.map(|n| build_research_routing(ctx, &role_routes, n, research_override));
    let project_settings = load_project_settings_summary(ctx);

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
            research_routing,
            project_settings,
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
                research_routing,
                project_settings,
            }))),
            None => Ok(StatusResponse::Empty(Box::new(EmptyStatusResponse {
                ok: true,
                schema: SCHEMA,
                state: "none",
                active_batch: None,
                store_clear: true,
                next: "plan",
                next_hint: Some(
                    "Store is clear; inspect projectSettings (if any) and call mr_plan to freeze the next batch."
                        .to_owned(),
                ),
                capacity: cap,
                role_routes,
                research_routing,
                project_settings,
            }))),
        }
    }
}

fn normalize_and_merge_project_settings(
    ctx: &Context,
    main_repo: &Path,
    plan: &mut Plan,
    issues: &mut Vec<ValidationIssue>,
) -> (BTreeSet<String>, Option<AppliedProjectSettingsSummary>) {
    // Normalize trailing slashes on explicit plan.protected and task workspaces before validation.
    for p in &mut plan.protected {
        *p = normalize_rel_path(p.trim());
    }
    for t in &mut plan.tasks {
        for w in &mut t.workspaces {
            w.path = normalize_rel_path(w.path.trim());
        }
    }

    let loaded = match project_settings::load_effective(main_repo, ctx.exe_dir.as_deref()) {
        Ok(l) => l,
        Err(msg) => {
            issues.push(ValidationIssue::error("project_settings", msg).with_hint(
                "fix invalid .modelrelay/project.json or local project settings before planning",
            ));
            return (BTreeSet::new(), None);
        }
    };

    let mut inherited_protected = BTreeSet::new();
    let mut protected_added = Vec::new();
    for p in &loaded.effective.scope.protected {
        inherited_protected.insert(p.clone());
        if !plan.protected.iter().any(|existing| existing == p) {
            plan.protected.push(p.clone());
            protected_added.push(p.clone());
        }
    }

    let mut workspaces_added = 0usize;
    for t in &mut plan.tasks {
        if t.read_only {
            // Read-only tasks must keep workspaces empty (side-effect-free contract).
            continue;
        }
        let default_ws = project_settings::workspaces_for_role(&loaded.effective, "developer");
        for dw in default_ws {
            if plan
                .protected
                .iter()
                .any(|p| scope::under(p, &dw.path) || scope::under(&dw.path, p))
            {
                continue;
            }
            if let Some(existing) = t
                .workspaces
                .iter_mut()
                .find(|w| w.path == dw.path && w.kind == dw.kind)
            {
                for op in dw.ops {
                    if !existing.ops.iter().any(|o| o == &op) {
                        existing.ops.push(op);
                    }
                }
            } else {
                t.workspaces.push(dw);
                workspaces_added += 1;
            }
        }
    }

    let applied = if loaded.repo_present || loaded.local_present {
        Some(AppliedProjectSettingsSummary {
            repo_present: loaded.repo_present,
            local_present: loaded.local_present,
            protected_added,
            workspaces_added,
        })
    } else {
        None
    };
    (inherited_protected, applied)
}

pub fn propose_project_settings(
    ctx: &Context,
    scope: SettingsScope,
    settings: ProjectSettings,
) -> AgentResult<ProjectSettingsProposeResponse> {
    let plan = project_settings::plan_update(&ctx.project, ctx.exe_dir.as_deref(), scope, settings)
        .map_err(|msg| {
            AgentError::from_issues(vec![
                ValidationIssue::error("project_settings", msg).with_field("settings"),
            ])
        })?;
    Ok(ProjectSettingsProposeResponse {
        ok: true,
        schema: SCHEMA,
        action: "propose_project_settings",
        next: "request_user_approval",
        next_hint: "Present this exact diff to the user and obtain explicit approval before calling mr_plan with action: 'apply_project_settings', proposal_hash, user_approved: true, and reason.",
        plan,
    })
}

pub fn apply_project_settings(
    ctx: &Context,
    scope: SettingsScope,
    settings: ProjectSettings,
    proposal_hash: &str,
    user_approved: bool,
    reason: &str,
) -> AgentResult<ProjectSettingsApplyResponse> {
    let mut issues = Vec::new();
    if !user_approved {
        issues.push(
            ValidationIssue::error(
                "approval",
                "apply_project_settings requires explicit user_approved: true after presenting the proposal diff",
            )
            .with_field("user_approved"),
        );
    }
    if proposal_hash.trim().is_empty() || !is_hex64(proposal_hash.trim()) {
        issues.push(
            ValidationIssue::error(
                "proposal_hash",
                "apply_project_settings requires the exact 64-char proposalHash from propose_project_settings",
            )
            .with_field("proposal_hash"),
        );
    }
    if reason.trim().is_empty() {
        issues.push(
            ValidationIssue::error(
                "approval",
                "apply_project_settings requires a non-empty reason",
            )
            .with_field("reason"),
        );
    }
    if !issues.is_empty() {
        return Err(AgentError::from_issues(issues));
    }
    let applied = project_settings::apply_update(
        &ctx.project,
        ctx.exe_dir.as_deref(),
        scope,
        settings,
        proposal_hash.trim(),
    )
    .map_err(|msg| {
        AgentError::from_issues(vec![ValidationIssue::error("project_settings", msg)])
    })?;
    let next_hint = if scope == SettingsScope::Repo {
        "Saved .modelrelay/project.json. Commit it cleanly (with user approval) before freezing the next batch."
    } else {
        "Saved machine-local project settings override outside the repository."
    };
    Ok(ProjectSettingsApplyResponse {
        ok: true,
        schema: SCHEMA,
        action: "apply_project_settings",
        next: "none",
        next_hint,
        applied,
    })
}

pub fn plan(
    ctx: &Context,
    mut plan: Plan,
    validate_only: bool,
    prefer_direct: bool,
) -> AgentResult<PlanResponse> {
    let mut issues = Vec::new();
    if !(plan.schema == SCHEMA && identifier(&plan.batch) && !plan.tasks.is_empty()) {
        issues.push(
            ValidationIssue::error(
                "schema",
                "plan requires schema == 1, valid batch identifier, and non-empty tasks",
            )
            .with_hint("provide a valid typed plan object to mr_plan"),
        );
    }
    let main_for_plan = store::resolve_git_roots(&ctx.project)
        .map(|(m, _)| m)
        .unwrap_or_else(|_| ctx.project.clone());
    let (inherited_protected, applied_project_settings) =
        normalize_and_merge_project_settings(ctx, &main_for_plan, &mut plan, &mut issues);
    let binding = digest_in(&main_for_plan, &plan)?;
    if validate_only {
        let (dir, old) = store::peek_in(&main_for_plan)?;
        if let Some(ref s) = old
            && s.binding != binding
            && s.plan.batch == plan.batch
        {
            issues.push(
                ValidationIssue::error(
                    "batch_reuse",
                    format!("batch '{}' already exists in active store", plan.batch),
                )
                .with_field("batch")
                .with_hint("use a fresh batch ID (e.g., bump batch number)"),
            );
        }
        if dir
            .join(format!("batch-{}.json", plan.batch))
            .try_exists()
            .map_err(|_| "storage")?
        {
            issues.push(
                ValidationIssue::error(
                    "batch_reuse",
                    format!("batch '{}' already exists in archive", plan.batch),
                )
                .with_field("batch")
                .with_hint("use a fresh batch ID (e.g., bump batch number)"),
            );
        }
        if !clean_in(&main_for_plan)? {
            issues.push(
                ValidationIssue::error("baseline", "working tree has uncommitted changes")
                    .with_field("baseline")
                    .with_hint("commit or restore working tree before planning a new batch"),
            );
        }
        if head_in(&main_for_plan)? != plan.baseline {
            issues.push(
                ValidationIssue::error("baseline", "HEAD does not match plan.baseline")
                    .with_field("baseline")
                    .with_hint("set plan.baseline to the full 40-char git rev-parse HEAD SHA"),
            );
        }
        let base = snapshot_in_for_plan(&main_for_plan, Some(&plan))?;
        issues.extend(scope::collect_plan_issues_with_defaults(
            &main_for_plan,
            &plan,
            &base,
            &inherited_protected,
        ));
        if !issues.is_empty() {
            return Err(AgentError::from_issues(issues));
        }
        let warnings = ignored_dir_warnings(&plan, &base);
        let workflow = build_workflow_plan(ctx, &plan, prefer_direct);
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
            workflow,
            applied_project_settings,
            next: "plan",
        })));
    }

    let db = store::open_in(&ctx.project)?;
    let old = db.load()?;
    let now = now_secs()?;
    if let Some(ref s) = old
        && issues.is_empty()
        && s.binding == binding
    {
        let workflow = build_workflow_plan(ctx, &s.plan, prefer_direct);
        return Ok(PlanResponse::Frozen(Box::new(PlanFrozenResponse {
            ok: true,
            schema: SCHEMA,
            summary: summary(s),
            workflow,
            applied_project_settings,
            warnings: Vec::new(),
        })));
    }
    if let Some(ref s) = old {
        if s.plan.batch == plan.batch {
            issues.push(
                ValidationIssue::error(
                    "batch_reuse",
                    format!("batch '{}' already exists in active store", plan.batch),
                )
                .with_field("batch")
                .with_hint("use a fresh batch ID (e.g., bump batch number)"),
            );
        }
        if !s.closed {
            issues.push(
                ValidationIssue::error(
                    "pending_work",
                    format!(
                        "active batch '{}' is still open ({})",
                        s.plan.batch,
                        s.phase()
                    ),
                )
                .with_hint("close the active batch via mr_close before planning, or pass validate_only: true"),
            );
        }
    }
    if db
        .dir
        .join(format!("batch-{}.json", plan.batch))
        .try_exists()
        .map_err(|_| "storage")?
    {
        issues.push(
            ValidationIssue::error(
                "batch_reuse",
                format!("batch '{}' already exists in archive", plan.batch),
            )
            .with_field("batch")
            .with_hint("use a fresh batch ID (e.g., bump batch number)"),
        );
    }
    if !clean_in(&db.project)? {
        issues.push(
            ValidationIssue::error("baseline", "working tree has uncommitted changes")
                .with_field("baseline")
                .with_hint("commit or restore working tree before planning a new batch"),
        );
    }
    if head_in(&db.project)? != plan.baseline {
        issues.push(
            ValidationIssue::error("baseline", "HEAD does not match plan.baseline")
                .with_field("baseline")
                .with_hint("set plan.baseline to the full 40-char git rev-parse HEAD SHA"),
        );
    }
    let base = snapshot_in_for_plan(&db.project, Some(&plan))?;
    issues.extend(scope::collect_plan_issues_with_defaults(
        &db.project,
        &plan,
        &base,
        &inherited_protected,
    ));
    if !issues.is_empty() {
        return Err(AgentError::from_issues(issues));
    }
    if let Some(s) = old {
        db.archive(&s)?;
    }
    let warnings = ignored_dir_warnings(&plan, &base);
    let workflow = build_workflow_plan(ctx, &plan, prefer_direct);
    let head_base = Some(scope::tracked_only(&base));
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
        head_base,
        amendments: vec![],
        prefer_direct,
    };
    db.save(&s)?;
    Ok(PlanResponse::Frozen(Box::new(PlanFrozenResponse {
        ok: true,
        schema: SCHEMA,
        summary: summary(&s),
        workflow,
        applied_project_settings,
        warnings,
    })))
}

pub struct ActivateOpts<'a> {
    pub slots: Option<usize>,
    pub permit_dir: Option<&'a Path>,
    pub brief_file: bool,
    pub skill_hash: Option<&'a str>,
    pub route: Option<&'a str>,
    pub isolation: Option<&'a str>,
    pub coordinator: bool,
    pub caller_role: Option<RoleScope>,
}

pub struct ReplacePreReadyRequest<'a> {
    pub assignment: &'a str,
    pub permit: Option<&'a str>,
    pub permit_file: Option<&'a str>,
    pub permit_dir: Option<&'a Path>,
    pub native_id: &'a str,
    pub child_id: &'a str,
    pub events: &'a [String],
    pub settled: bool,
    pub pending: u32,
    pub reason: &'a str,
    pub skill_hash: Option<&'a str>,
    pub route: Option<&'a str>,
}

struct ReserveArgs<'a> {
    files: Option<&'a BTreeMap<String, Entry>>,
    current: &'a str,
    staged: bool,
    now: u64,
    slots: usize,
    permit_file: Option<&'a str>,
    brief_file: Option<&'a str>,
    skill_hash: &'a str,
    use_worktree: bool,
}

fn validate_worker_skill_hash(
    ctx: &Context,
    explicit: Option<&str>,
    issues: &mut Vec<ValidationIssue>,
) -> Option<String> {
    let installed = detect_installed_skills(&ctx.project, ctx.exe_dir.as_deref());
    match (explicit, installed) {
        (Some(h), Some(skills)) => {
            if !is_hex64(h) {
                issues.push(
                    ValidationIssue::error(
                        "schema",
                        "skill_hash must be 64 lowercase hex characters",
                    )
                    .with_field("skill_hash"),
                );
                return None;
            }
            if h != skills.developer {
                let detail = if h == skills.coordinator {
                    "supplied skill_hash matches modelrelay-coordinator instead of modelrelay-developer"
                } else if h == skills.architect {
                    "supplied skill_hash matches modelrelay-architect instead of modelrelay-developer"
                } else {
                    "supplied skill_hash does not match the verified installed modelrelay-developer receipt"
                };
                issues.push(
                    ValidationIssue::error("skill_hash_mismatch", detail)
                        .with_field("skill_hash")
                        .with_hint("omit skill_hash to auto-pin from the verified Developer receipt, or pass the modelrelay-developer SHA-256"),
                );
                return None;
            }
            Some(skills.developer)
        }
        (Some(h), None) => {
            if !is_hex64(h) {
                issues.push(
                    ValidationIssue::error(
                        "schema",
                        "skill_hash must be 64 lowercase hex characters",
                    )
                    .with_field("skill_hash"),
                );
                return None;
            }
            Some(h.to_owned())
        }
        (None, Some(skills)) => Some(skills.developer),
        (None, None) => {
            issues.push(
                ValidationIssue::error(
                    "skill_not_installed",
                    "no verified Developer skill receipt found for this project",
                )
                .with_field("skill_hash")
                .with_hint("run 'modelrelay skills install PROJECT --binding <NAME>' or pass explicit 'skill_hash'"),
            );
            None
        }
    }
}

fn build_dispatch_brief(s: &State, i: usize, main_repo: &Path) -> DispatchBrief {
    let is_wt = s.records[i].is_worktree();
    DispatchBrief {
        role: "developer",
        skill: "modelrelay-developer",
        skill_hash: s.skill(i).to_owned(),
        route: s.expected_route(i),
        isolation: if is_wt { "worktree" } else { "shared" },
        route_override: s.plan.tasks[i].route_override.clone(),
        sync_worktree_required: is_wt && s.records[i].worktree_sync_required,
        brief: inline_brief(s, i, main_repo),
    }
}

fn reserve_one(
    s: &mut State,
    db: &store::Store,
    args: ReserveArgs<'_>,
) -> AgentResult<(ActivatedAssignment, Vec<PathBuf>)> {
    let ReserveArgs {
        files,
        current,
        staged,
        now,
        slots,
        permit_file,
        brief_file,
        skill_hash,
        use_worktree,
    } = args;
    let i = s.records.len();
    require(s.eligible_for(slots, use_worktree), "pending_work")?;
    let generated_scope_end = (i + 1).min(s.plan.tasks.len());
    let eff_scope = scope::effective_tasks(s, generated_scope_end);
    let drift_ok = files.is_none_or(|f| {
        *f == s.base || scope::only_generated_drift(&s.plan, &eff_scope, &s.base, f)
    });
    require(!staged && current == s.head && drift_ok, "drift")?;
    if let Some(f) = files
        && *f != s.base
    {
        s.base = f.clone();
    }
    let t = &s.plan.tasks[i];
    let mut op_issues = Vec::new();
    for g in &t.operations {
        let exists = s.base.contains_key(&g.path);
        if (g.op == "create") == exists {
            let detail = if exists {
                format!(
                    "task {}: operation 'create' conflicts with existing file '{}' (use 'modify' for files already present or created by an earlier task)",
                    t.id, g.path
                )
            } else {
                format!(
                    "task {}: operation '{}' requires '{}' to exist in the current tree (file is absent; use 'create' or verify earlier task output)",
                    t.id, g.op, g.path
                )
            };
            op_issues.push(
                ValidationIssue::error("operation", detail)
                    .with_task(&t.id)
                    .with_path(&g.path)
                    .with_hint(if exists {
                        "declare op 'modify' for files created by a dependency task"
                    } else {
                        "declare op 'create' for files absent at activation"
                    }),
            );
        }
    }
    if !op_issues.is_empty() {
        return Err(AgentError::from_issues(op_issues));
    }
    let prepared_permit = permit_file
        .map(|raw| prepare_permit_write(&db.project, raw, &db.dir))
        .transpose()?;
    let prepared_brief = brief_file
        .map(|raw| prepare_permit_write(&db.project, raw, &db.dir))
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
    let assign_worktree = use_worktree && !t.read_only;
    s.records.push(Record {
        skill_hash: skill_hash.to_owned(),
        allow_pair: slots == 2 || t.route_override.is_some(),
        reader_seal: t
            .read_only
            .then(|| reader_seal_in_for_plan(&db.project, Some(&s.plan)))
            .transpose()?,
        permit_digest: pin_in(&db.project, permit.as_bytes())?,
        submitted_at: None,
        settled_at: None,
        activated: now,
        scratch: scratch.to_str().ok_or("encoding")?.into(),
        progress: vec![],
        submitted: None,
        seal: None,
        before: preview::capture_in(&db.project, t),
        after: preview::Images::new(),
        receipt: None,
        changes: vec![],
        findings: vec![],
        approved: BTreeMap::new(),
        last_submission: None,
        last_submitted_at: None,
        failed_attempts: vec![],
        isolation: assign_worktree.then(|| "worktree".to_owned()),
        worktree_path: None,
        worktree_base: None,
        worktree_main_base: None,
        worktree_sync_required: assign_worktree && needs_worktree_sync(s),
        worktree_synced: false,
    });
    let mut written_files = Vec::new();
    if let Some(ref p) = prepared_permit {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(p)
            .map_err(|_| "storage")?;
        f.write_all(permit.as_bytes()).map_err(|_| "storage")?;
        f.sync_all().map_err(|_| "storage")?;
        written_files.push(p.clone());
    }
    let reference = s.assignment(i);
    let dispatch = build_dispatch_brief(s, i, &db.project);
    if let Some(ref b) = prepared_brief {
        let mut f = match fs::OpenOptions::new().write(true).create_new(true).open(b) {
            Ok(f) => f,
            Err(_) => {
                for p in &written_files {
                    let _ = fs::remove_file(p);
                }
                return Err("storage".into());
            }
        };
        if f.write_all(dispatch.brief.as_bytes()).is_err() || f.sync_all().is_err() {
            for p in &written_files {
                let _ = fs::remove_file(p);
            }
            let _ = fs::remove_file(b);
            return Err("storage".into());
        }
        written_files.push(b.clone());
    }
    let item = ActivatedAssignment {
        assignment: reference,
        read_only: s.plan.tasks[i].read_only,
        activated: now,
        skill_hash: s.skill(i).to_owned(),
        scratch: s.records[i].scratch.clone(),
        dispatch,
        permit_file: permit_file.map(str::to_owned),
        permit: permit_file.is_none().then_some(permit),
        brief_file: brief_file.map(str::to_owned),
    };
    Ok((item, written_files))
}

fn should_use_worktree_for_wave(s: &State, max_slots: usize, isolation: Option<&str>) -> bool {
    match isolation {
        Some("shared") => false,
        Some("worktree") => true,
        _ => {
            let i = s.records.len();
            let j = i + 1;
            if s.active().count() > 0 || j >= s.plan.tasks.len() {
                return false;
            }
            let ti = &s.plan.tasks[i];
            let tj = &s.plan.tasks[j];
            if ti.read_only || tj.read_only || !scope::tasks_disjoint(ti, tj) {
                return false;
            }
            let local_needed =
                usize::from(ti.route_override.is_none()) + usize::from(tj.route_override.is_none());
            if local_needed > max_slots {
                return false;
            }
            tj.dependencies.iter().all(|(id, kind)| {
                if id == &ti.id {
                    return false;
                }
                let Some(dep_idx) = s.plan.tasks.iter().position(|t| t.id == *id) else {
                    return false;
                };
                s.records.get(dep_idx).is_some_and(|r| {
                    r.settled_at.is_some()
                        && (matches!(kind.as_str(), "completed" | "verified")
                            || r.approved.contains_key(&tj.id))
                })
            })
        }
    }
}

pub fn activate_wave(
    ctx: &Context,
    batch: &str,
    opts: ActivateOpts<'_>,
) -> AgentResult<WaveActivationResponse> {
    let mut issues = Vec::new();
    if let Some(n) = opts.slots
        && !matches!(n, 1 | 2)
    {
        issues.push(
            ValidationIssue::error("slots", "max_slots must be 1 or 2")
                .with_field("max_slots")
                .with_hint("max_slots must be 1 or 2"),
        );
    }
    if let Some(iso) = opts.isolation
        && !matches!(iso, "auto" | "shared" | "worktree")
    {
        issues.push(
            ValidationIssue::error("schema", "isolation must be one of: auto, shared, worktree")
                .with_field("isolation"),
        );
    }
    let (recommended, cap) = capacity::recommended_slots(&ctx.relay_url);
    let max_to_reserve = opts.slots.unwrap_or(recommended).clamp(1, 2);

    let db = store::open_in(&ctx.project)?;
    let main_ctx = Context {
        project: db.project.clone(),
        relay_url: ctx.relay_url.clone(),
        exe_dir: ctx.exe_dir.clone(),
    };
    let resolved_hash = validate_worker_skill_hash(&main_ctx, opts.skill_hash, &mut issues);

    let mut s = match db.load()? {
        Some(state) => state,
        None => {
            if !issues.is_empty() {
                return Err(AgentError::from_issues(issues));
            }
            return Err("no_plan".into());
        }
    };
    if s.is_coordinated() {
        let installed_skills =
            detect_installed_skills(&main_ctx.project, main_ctx.exe_dir.as_deref()).is_some();
        let blocked_architect = opts.caller_role == Some(RoleScope::Architect);
        let blocked_unscoped = opts.caller_role.is_none() && installed_skills && !opts.coordinator;
        if blocked_architect || blocked_unscoped {
            issues.push(
                ValidationIssue::error(
                    "coordinator_required",
                    format!(
                        "batch '{}' is in coordinated mode ({} tasks); Architect must NOT call mr_activate_wave directly",
                        s.plan.batch,
                        s.plan.tasks.len()
                    ),
                )
                .with_field("coordinator")
                .with_hint(
                    "Dispatch ONE Implementation Coordinator using mr_plan.workflow.brief verbatim. Only the Coordinator calls mr_activate_wave (passing coordinator: true).",
                ),
            );
        }
    }
    match resolve_target(&db, &s, batch) {
        Ok(Some(_)) => issues.push(
            ValidationIssue::error(
                "pending_work",
                "mr_activate_wave requires the batch ID, not an individual assignment",
            )
            .with_field("batch"),
        ),
        Ok(None) => (),
        Err(err) => issues.push(
            ValidationIssue::error(
                err.code,
                err.detail
                    .unwrap_or_else(|| "invalid batch reference".into()),
            )
            .with_field("batch"),
        ),
    }
    if s.closed {
        issues.push(ValidationIssue::error("closed", "batch is already closed").non_recoverable());
    }
    if s.blocked {
        issues.push(ValidationIssue::critical(
            "blocked",
            "batch is blocked; inspect mr_review",
        ));
    }
    if let Some(explicit_route) = opts.route
        && s.records.len() < s.plan.tasks.len()
    {
        let expected = s.expected_route(s.records.len());
        if explicit_route != expected {
            issues.push(
                ValidationIssue::error(
                    "route_mismatch",
                    format!(
                        "supplied route '{}' does not match approved route '{expected}' for {}",
                        explicit_route,
                        s.assignment(s.records.len())
                    ),
                )
                .with_field("route")
                .with_hint("omit route or pass the approved assignment route"),
            );
        }
    }
    if opts.brief_file && opts.permit_dir.is_none() {
        issues.push(
            ValidationIssue::error(
                "schema",
                "brief_file: true requires permit_dir (outside repo/store)",
            )
            .with_field("permit_dir")
            .with_hint("pass permit_dir alongside brief_file: true"),
        );
    }
    if let Some(dir) = opts.permit_dir
        && let Some(next_t) = s.plan.tasks.get(s.records.len())
    {
        let probe = dir.join(format!("{}.{}.permit", s.plan.batch, next_t.id));
        if let Err(err) = permit_path_outside(&db.project, &probe, &db.dir) {
            issues.push(
                ValidationIssue::error(
                    err.code,
                    err.detail.unwrap_or_else(|| "invalid permit_dir".into()),
                )
                .with_field("permit_dir"),
            );
        }
    }
    if !issues.is_empty() {
        return Err(AgentError::from_issues(issues));
    }
    let skill_hash = resolved_hash.expect("validated skill_hash");

    let current = head_in(&db.project)?;
    let staged = !git_in(
        &db.project,
        &["diff", "--cached", "--name-only", "HEAD", "--"],
    )?
    .is_empty();
    let files = snapshot_in_for_plan(&db.project, Some(&s.plan))?;
    let now = now_secs()?;

    let use_worktree = should_use_worktree_for_wave(&s, max_to_reserve, opts.isolation);
    let max_wave_items = if max_to_reserve == 2
        || s.plan
            .tasks
            .get(s.records.len())
            .is_some_and(|t| t.route_override.is_some())
        || s.plan
            .tasks
            .get(s.records.len() + 1)
            .is_some_and(|t| t.route_override.is_some())
    {
        2
    } else {
        1
    };

    let mut reserved = Vec::new();
    let mut created_permits = Vec::new();
    for idx in 0..max_wave_items {
        if idx > 0 && !s.eligible_for(max_to_reserve, use_worktree) {
            break;
        }
        let next_ref = s
            .plan
            .tasks
            .get(s.records.len())
            .map(|t| format!("{}.{}", s.plan.batch, t.id));
        let pf_owned = match (opts.permit_dir, next_ref.as_deref()) {
            (Some(dir), Some(r)) => Some(
                dir.join(format!("{r}.permit"))
                    .to_string_lossy()
                    .into_owned(),
            ),
            _ => None,
        };
        let bf_owned = match (opts.brief_file, opts.permit_dir, next_ref.as_deref()) {
            (true, Some(dir), Some(r)) => Some(
                dir.join(format!("{r}.brief.txt"))
                    .to_string_lossy()
                    .into_owned(),
            ),
            _ => None,
        };
        let check_files = if idx == 0 { Some(&files) } else { None };
        match reserve_one(
            &mut s,
            &db,
            ReserveArgs {
                files: check_files,
                current: &current,
                staged,
                now,
                slots: max_to_reserve,
                permit_file: pf_owned.as_deref(),
                brief_file: bf_owned.as_deref(),
                skill_hash: &skill_hash,
                use_worktree,
            },
        ) {
            Ok((item, written)) => {
                created_permits.extend(written);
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
    let max_writers = if opts.isolation == Some("shared") {
        1
    } else if use_worktree {
        cap.max_concurrent_writers
            .max(reserved.iter().filter(|a| !a.read_only).count() as u32)
    } else {
        cap.max_concurrent_writers
    };
    Ok(WaveActivationResponse {
        ok: true,
        schema: SCHEMA,
        summary: sum,
        wave_size: reserved.len(),
        max_slots: max_to_reserve,
        max_concurrent_writers: max_writers,
        capacity_verified: cap.verified,
        assignments: reserved,
        permit_file_deleted: None,
    })
}

/// Coordinator-owned pre-execution dispatch recovery: replaces an active assignment's failed
/// child attempt strictly BEFORE `READY`, revoking the old permit and issuing a fresh permit with
/// the verified Developer skill hash and approved route while preserving sibling work and the
/// frozen plan.
pub fn replace_pre_ready(
    ctx: &Context,
    req: ReplacePreReadyRequest<'_>,
) -> AgentResult<WaveActivationResponse> {
    let mut issues = Vec::new();
    let (recommended, cap) = capacity::recommended_slots(&ctx.relay_url);
    let db = store::open_in(&ctx.project)?;
    let mut s = db.load()?.ok_or("no_plan")?;

    let idx_opt = match resolve_target(&db, &s, req.assignment) {
        Ok(Some(i)) => Some(i),
        Ok(None) => {
            issues.push(
                ValidationIssue::error(
                    "assignment",
                    "replace_pre_ready requires an active assignment ID (BATCH.TASK)",
                )
                .with_field("assignment"),
            );
            None
        }
        Err(err) => {
            issues.push(
                ValidationIssue::error(
                    err.code,
                    err.detail
                        .unwrap_or_else(|| "invalid assignment reference".into()),
                )
                .with_field("assignment"),
            );
            None
        }
    };
    if s.closed {
        issues.push(ValidationIssue::error("closed", "batch is closed").non_recoverable());
    }
    if s.blocked {
        issues.push(ValidationIssue::critical(
            "blocked",
            "batch is blocked; replace_pre_ready cannot recover a blocked batch",
        ));
    }
    if req.reason.trim().is_empty() {
        issues.push(
            ValidationIssue::error("schema", "reason must not be empty").with_field("reason"),
        );
    }
    if !req.settled || req.pending != 0 {
        issues.push(
            ValidationIssue::error(
                "unsettled",
                "replace_pre_ready requires settled == true and pending == 0 (terminal pre-READY failure)",
            )
            .with_field("settled")
            .with_hint("wait for the failed child to settle completely before replacing it"),
        );
    }
    if req
        .events
        .iter()
        .any(|e| matches!(e.as_str(), "READY" | "WORK" | "DONE"))
    {
        issues.push(
            ValidationIssue::critical(
                "already_ready",
                "replace_pre_ready refused: child attempt reached READY or later execution",
            )
            .with_field("events")
            .with_hint(
                "post-READY failures cannot be replaced in-place; block and escalate to Architect",
            ),
        );
    }
    if !valid_native_identity(&s, req.native_id, req.child_id) {
        issues.push(
            ValidationIssue::error(
                "native_identity",
                "native_id and child_id must be distinct, non-empty, non-ses_, and unused",
            )
            .with_field("native_id"),
        );
    }

    let mut old_permit_path: Option<PathBuf> = None;
    let supplied_permit: Option<String> = match (req.permit, req.permit_file) {
        (Some(_), Some(_)) => {
            issues.push(
                ValidationIssue::error("usage", "pass either permit or permit_file, not both")
                    .with_field("permit"),
            );
            None
        }
        (None, None) => {
            issues.push(
                ValidationIssue::error(
                    "dispatcher_required",
                    "replace_pre_ready requires the original permit or permit_file",
                )
                .with_field("permit"),
            );
            None
        }
        (Some(p), None) => Some(p.to_owned()),
        (None, Some(pf)) => match read_permit_file(&db.project, pf, &db.dir) {
            Ok((path, val)) => {
                old_permit_path = Some(path);
                Some(val)
            }
            Err(err) => {
                issues.push(
                    ValidationIssue::error(
                        err.code,
                        err.detail.unwrap_or_else(|| "invalid permit_file".into()),
                    )
                    .with_field("permit_file"),
                );
                None
            }
        },
    };

    let mut verified_skill_hash: Option<String> = None;
    if let Some(i) = idx_opt {
        if !s.active().any(|k| k == i) {
            issues.push(
                ValidationIssue::error("inactive", "assignment is not active")
                    .with_field("assignment"),
            );
        } else {
            let rec = &s.records[i];
            if rec.settled_at.is_some()
                || rec.submitted.is_some()
                || rec.last_submission.is_some()
                || !rec.progress.is_empty()
            {
                issues.push(
                    ValidationIssue::critical(
                        "execution_started",
                        "assignment already has progress, submission, or settlement; cannot replace pre-READY",
                    )
                    .with_field("assignment"),
                );
            }
            if let Some(ref p) = supplied_permit {
                let ok_permit = p.len() == 32
                    && pin_in(&db.project, p.as_bytes()).is_ok_and(|d| d == rec.permit_digest);
                if !ok_permit {
                    issues.push(
                        ValidationIssue::error(
                            "dispatcher_required",
                            "permit does not match active assignment",
                        )
                        .with_field("permit"),
                    );
                }
            }
            if let Some(explicit_route) = req.route {
                let expected = s.expected_route(i);
                if explicit_route != expected {
                    issues.push(
                        ValidationIssue::error(
                            "route_mismatch",
                            format!(
                                "supplied route '{}' does not match approved route '{expected}'",
                                explicit_route
                            ),
                        )
                        .with_field("route"),
                    );
                }
            }
            // Resolve verified Developer skill hash (preferring verified receipt if installed).
            let installed = detect_installed_skills(&db.project, ctx.exe_dir.as_deref());
            match (req.skill_hash, installed) {
                (Some(h), Some(skills)) => {
                    if !is_hex64(h) {
                        issues.push(
                            ValidationIssue::error("schema", "skill_hash must be 64 lowercase hex")
                                .with_field("skill_hash"),
                        );
                    } else if h != skills.developer {
                        issues.push(
                            ValidationIssue::error(
                                "skill_hash_mismatch",
                                "supplied skill_hash does not match verified modelrelay-developer receipt",
                            )
                            .with_field("skill_hash"),
                        );
                    } else {
                        verified_skill_hash = Some(skills.developer);
                    }
                }
                (None, Some(skills)) => {
                    verified_skill_hash = Some(skills.developer);
                }
                (Some(h), None) => {
                    if !is_hex64(h) {
                        issues.push(
                            ValidationIssue::error("schema", "skill_hash must be 64 lowercase hex")
                                .with_field("skill_hash"),
                        );
                    } else {
                        verified_skill_hash = Some(h.to_owned());
                    }
                }
                (None, None) => {
                    verified_skill_hash = Some(rec.skill_hash.clone());
                }
            }
        }
    }

    // Verify checkout & protected files are completely unchanged (preserving sibling work).
    let current = head_in(&db.project)?;
    let staged = !git_in(
        &db.project,
        &["diff", "--cached", "--name-only", "HEAD", "--"],
    )?
    .is_empty();
    let files = snapshot_in_for_plan(&db.project, Some(&s.plan))?;
    if staged || current != s.head {
        issues.push(ValidationIssue::critical(
            "git_drift",
            "HEAD or Git index changed; cannot replace pre-READY",
        ));
    }
    let settled_scope = scope::effective_tasks(&s, s.cursor);
    let generated_only = files == s.base
        || (!settled_scope.is_empty()
            && scope::only_generated_drift(&s.plan, &settled_scope, &s.base, &files));
    if !generated_only {
        issues.push(ValidationIssue::critical(
            "drift",
            "checkout files changed since activation; cannot replace pre-READY",
        ));
    }
    if s.active().any(|j| s.plan.tasks[j].read_only) {
        let seal = reader_seal_in_for_plan(&db.project, Some(&s.plan))?;
        if s.active()
            .any(|j| s.plan.tasks[j].read_only && s.records[j].reader_seal.as_ref() != Some(&seal))
        {
            issues.push(ValidationIssue::critical(
                "read_only_drift",
                "read-only sibling seal changed; cannot replace pre-READY",
            ));
        }
    }

    // Determine target directory for replacement permit_file (if permit_dir or old permit_file used).
    let next_permit_dir = req.permit_dir.map(Path::to_path_buf).or_else(|| {
        old_permit_path
            .as_ref()
            .and_then(|p| p.parent().map(Path::to_path_buf))
    });
    let next_attempt_num = idx_opt
        .map(|i| (s.records[i].failed_attempts.len() as u32) + 2)
        .unwrap_or(2);
    let new_permit_path = if let Some(ref dir) = next_permit_dir {
        let candidate = dir.join(format!(
            "{}.attempt{next_attempt_num}.permit",
            req.assignment
        ));
        match prepare_permit_write(&db.project, &candidate.to_string_lossy(), &db.dir) {
            Ok(p) => Some(p),
            Err(err) => {
                issues.push(
                    ValidationIssue::error(
                        err.code,
                        err.detail.unwrap_or_else(|| "invalid permit_dir".into()),
                    )
                    .with_field("permit_dir"),
                );
                None
            }
        }
    } else {
        None
    };

    if !issues.is_empty() {
        return Err(AgentError::from_issues(issues));
    }

    let i = idx_opt.expect("validated assignment");
    let now = now_secs()?;
    let fresh_permit = issue_permit()?;
    let fresh_digest = pin_in(&db.project, fresh_permit.as_bytes())?;
    let old_digest = s.records[i].permit_digest.clone();
    let failed_attempt_idx = (s.records[i].failed_attempts.len() as u32) + 1;

    if let Some(ref p) = new_permit_path {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(p)
            .map_err(|_| "storage")?;
        f.write_all(fresh_permit.as_bytes())
            .map_err(|_| "storage")?;
        f.sync_all().map_err(|_| "storage")?;
    }

    s.records[i].failed_attempts.push(FailedAttempt {
        attempt: failed_attempt_idx,
        native_id: req.native_id.to_owned(),
        child_id: req.child_id.to_owned(),
        permit_digest: old_digest,
        events: req.events.to_vec(),
        reason: req.reason.trim().to_owned(),
        timestamp: now,
        revoked_at: now,
    });
    s.records[i].permit_digest = fresh_digest;
    s.records[i].activated = now;
    if let Some(hash) = verified_skill_hash {
        s.records[i].skill_hash = hash;
    }
    if s.plan.tasks[i].read_only {
        s.records[i].reader_seal = Some(reader_seal_in_for_plan(&db.project, Some(&s.plan))?);
    }

    if let Err(e) = db.save(&s) {
        if let Some(p) = new_permit_path {
            let _ = fs::remove_file(p);
        }
        return Err(e.into());
    }
    let old_deleted = old_permit_path.as_ref().map(|p| fs::remove_file(p).is_ok());

    let dispatch = build_dispatch_brief(&s, i, &db.project);
    let pf_string = new_permit_path.map(|p| p.to_string_lossy().into_owned());
    let item = ActivatedAssignment {
        assignment: s.assignment(i),
        read_only: s.plan.tasks[i].read_only,
        activated: now,
        skill_hash: s.skill(i).to_owned(),
        scratch: s.records[i].scratch.clone(),
        dispatch,
        permit_file: pf_string.clone(),
        permit: pf_string.is_none().then_some(fresh_permit),
        brief_file: None,
    };
    let mut sum = summary(&s);
    sum.next = "delegate";
    Ok(WaveActivationResponse {
        ok: true,
        schema: SCHEMA,
        summary: sum,
        wave_size: 1,
        max_slots: recommended.clamp(1, 2),
        max_concurrent_writers: 1,
        capacity_verified: cap.verified,
        assignments: vec![item],
        permit_file_deleted: old_deleted,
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

pub fn sync_worktree(
    ctx: &Context,
    target: &str,
    explicit_worktree: Option<&str>,
) -> AgentResult<SyncWorktreeResponse> {
    let db = store::open_in(&ctx.project)?;
    let mut s = db.load()?.ok_or("no_plan")?;
    let assignment = resolve_target(&db, &s, target)?;
    require(!s.closed, "closed")?;
    require(!s.blocked, "blocked")?;
    let i = assignment
        .filter(|j| s.active().any(|k| k == *j))
        .ok_or("inactive")?;
    require(s.assignment_phase(i) == "active", "state_or_command")?;
    require_err(s.records[i].is_worktree(), || {
        AgentError::with_hint(
            "state_or_command",
            "sync_worktree is only valid for worktree-isolated assignments",
            "shared assignments operate directly on the main checkout",
        )
    })?;
    require_err(!s.records[i].worktree_synced, || {
        AgentError::detail("state_or_command", "worktree has already been synced")
    })?;

    let wt = resolve_worktree_root(&db.project, &ctx.project, explicit_worktree)?;
    let wt_head = head_in(&wt)?;
    let wt_staged = !git_in(&wt, &["diff", "--cached", "--name-only", "HEAD", "--"])?.is_empty();
    require_err(!wt_staged && wt_head == s.head, || {
        AgentError::detail(
            "git_drift",
            "linked worktree HEAD or index does not match batch baseline",
        )
    })?;

    let main_head = head_in(&db.project)?;
    let main_staged = !git_in(
        &db.project,
        &["diff", "--cached", "--name-only", "HEAD", "--"],
    )?
    .is_empty();
    let main_files = snapshot_in_for_plan(&db.project, Some(&s.plan))?;
    let settled_scope = scope::effective_tasks(&s, s.cursor);
    let main_ok = !main_staged
        && main_head == s.head
        && (main_files == s.base
            || (!settled_scope.is_empty()
                && scope::only_generated_drift(&s.plan, &settled_scope, &s.base, &main_files)));
    require_err(main_ok, || {
        AgentError::detail(
            "drift",
            "main checkout drifted from verified batch base before sync_worktree",
        )
    })?;

    let head_base = s
        .head_base
        .clone()
        .unwrap_or_else(|| scope::tracked_only(&s.base));
    let wt_files = snapshot_in_for_plan(&wt, Some(&s.plan))?;
    let wt_clean_base = scope::reconcile_worktree_base(&wt, &head_base, &wt_files)?;
    require_err(scope::tracked_only(&wt_files) == wt_clean_base, || {
        AgentError::detail(
            "drift",
            "linked worktree already has local edits before sync_worktree",
        )
    })?;

    let target_tracked = scope::tracked_only(&s.base);
    let synced_paths = scope::apply_tracked_deltas(
        &db.project,
        &wt,
        &head_base,
        &target_tracked,
        &wt_clean_base,
        None,
    )?;
    let wt_after = snapshot_in_for_plan(&wt, Some(&s.plan))?;
    let eff = scope::effective_task(&s, i);
    let wt_str = wt.to_string_lossy().into_owned();
    s.records[i].worktree_path = Some(wt_str.clone());
    s.records[i].worktree_base = Some(wt_after);
    s.records[i].worktree_main_base = Some(target_tracked);
    s.records[i].worktree_synced = true;
    s.records[i].before = preview::capture_in(&wt, &eff);
    db.save(&s)?;

    Ok(SyncWorktreeResponse {
        ok: true,
        schema: SCHEMA,
        assignment: target.to_owned(),
        worktree: wt_str,
        synced_paths,
        next: "implement",
    })
}

pub fn progress(
    ctx: &Context,
    target: &str,
    milestone: &str,
    explicit_worktree: Option<&str>,
) -> AgentResult<ProgressResponse> {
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
    let now = now_secs()?;
    let eff = scope::effective_task(&s, i);

    let (changes, f) = if s.records[i].is_worktree() {
        let wt = resolve_worktree_root(&db.project, &ctx.project, explicit_worktree)?;
        let wt_str = wt.to_string_lossy().into_owned();
        if let Some(ref recorded) = s.records[i].worktree_path {
            require_err(
                Path::new(recorded).canonicalize().ok().as_deref() == Some(wt.as_path()),
                || {
                    AgentError::detail(
                        "worktree_invalid",
                        "worktree path does not match the worktree bound to this assignment",
                    )
                },
            )?;
        }
        if s.records[i].worktree_sync_required && !s.records[i].worktree_synced {
            return Err(AgentError::with_hint(
                "worktree_sync_required",
                "main checkout has uncommitted settled edits from an earlier wave",
                "call mr_submit with action 'sync_worktree' and your worktree path before editing",
            ));
        }
        let wt_head = head_in(&wt)?;
        let wt_staged =
            !git_in(&wt, &["diff", "--cached", "--name-only", "HEAD", "--"])?.is_empty();
        let wt_files = snapshot_in_for_plan(&wt, Some(&s.plan))?;
        let wt_base = match s.records[i].worktree_base.clone() {
            Some(b) => b,
            None => {
                let raw_head_base = s
                    .head_base
                    .clone()
                    .unwrap_or_else(|| scope::tracked_only(&s.base));
                scope::reconcile_worktree_base(&wt, &raw_head_base, &wt_files)?
            }
        };
        let changes = delta(&s.plan, &eff, &wt_base, &wt_files);
        let mut findings = Vec::new();
        if wt_staged || wt_head != s.head {
            findings.push(Finding::critical("git_drift"));
        }
        for c in &changes {
            if let Some(sf) = crate::contract::scope_finding(&eff, &wt_files, c) {
                findings.push(sf);
            }
        }
        if s.records[i].worktree_path.is_none() {
            s.records[i].worktree_path = Some(wt_str);
            s.records[i].worktree_base = Some(wt_base);
        }
        (changes, findings)
    } else {
        let current = head_in(&db.project)?;
        let staged = !git_in(
            &db.project,
            &["diff", "--cached", "--name-only", "HEAD", "--"],
        )?
        .is_empty();
        let files = snapshot_in_for_plan(&db.project, Some(&s.plan))?;
        let changes = delta(&s.plan, &eff, &s.base, &files);
        let mut findings = check_common_drift(&db.project, &s, &files, &current, staged)?;
        for c in &changes {
            if let Some(sf) = crate::contract::scope_finding(&eff, &files, c) {
                findings.push(sf);
            }
        }
        (changes, findings)
    };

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
) -> AgentResult<Vec<Finding>> {
    let mut f = Vec::new();
    if staged || current != s.head {
        f.push(Finding::critical("git_drift"))
    }
    let drift = if s.active().any(|j| s.plan.tasks[j].read_only) {
        let seal = reader_seal_in_for_plan(project, Some(&s.plan))?;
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

pub fn submit(
    ctx: &Context,
    target: &str,
    sub: Submission,
    explicit_worktree: Option<&str>,
) -> AgentResult<SubmitResponse> {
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
    let now = now_secs()?;
    let eff = scope::effective_task(&s, i);

    let (changes, f, ok) = if s.records[i].is_worktree() {
        let wt = resolve_worktree_root(&db.project, &ctx.project, explicit_worktree)?;
        let wt_str = wt.to_string_lossy().into_owned();
        if let Some(ref recorded) = s.records[i].worktree_path {
            require_err(
                Path::new(recorded).canonicalize().ok().as_deref() == Some(wt.as_path()),
                || {
                    AgentError::detail(
                        "worktree_invalid",
                        "worktree path does not match the worktree bound to this assignment",
                    )
                },
            )?;
        }
        if s.records[i].worktree_sync_required && !s.records[i].worktree_synced {
            return Err(AgentError::with_hint(
                "worktree_sync_required",
                "main checkout has uncommitted settled edits from an earlier wave",
                "call mr_submit with action 'sync_worktree' and your worktree path before editing or submitting",
            ));
        }
        let wt_head = head_in(&wt)?;
        let wt_staged =
            !git_in(&wt, &["diff", "--cached", "--name-only", "HEAD", "--"])?.is_empty();
        let wt_files = snapshot_in_for_plan(&wt, Some(&s.plan))?;
        let wt_base = match s.records[i].worktree_base.clone() {
            Some(b) => b,
            None => {
                let raw_head_base = s
                    .head_base
                    .clone()
                    .unwrap_or_else(|| scope::tracked_only(&s.base));
                scope::reconcile_worktree_base(&wt, &raw_head_base, &wt_files)?
            }
        };
        let changes = delta(&s.plan, &eff, &wt_base, &wt_files);
        let mut findings = Vec::new();
        if wt_staged || wt_head != s.head {
            findings.push(Finding::critical("git_drift"));
        }
        findings.extend(inspect_task(&eff, &wt_files, &changes, &sub));
        let ok = findings.iter().all(Finding::is_info);
        if s.records[i].worktree_path.is_none() {
            s.records[i].worktree_path = Some(wt_str);
            s.records[i].worktree_base = Some(wt_base);
        }
        if ok {
            s.records[i].submitted_at = Some(now);
            s.records[i].submitted = Some(sub);
            s.records[i].last_submission = None;
            s.records[i].last_submitted_at = None;
            let sealed = scope::seal_snapshot(&s.plan, &eff, &wt_files);
            s.records[i].seal = Some(digest_in(&wt, &sealed)?);
        } else {
            s.records[i].last_submission = Some(sub);
            s.records[i].last_submitted_at = Some(now);
        }
        (changes, findings, ok)
    } else {
        let current = head_in(&db.project)?;
        let staged = !git_in(
            &db.project,
            &["diff", "--cached", "--name-only", "HEAD", "--"],
        )?
        .is_empty();
        let files = snapshot_in_for_plan(&db.project, Some(&s.plan))?;
        let changes = delta(&s.plan, &eff, &s.base, &files);
        let mut findings = check_common_drift(&db.project, &s, &files, &current, staged)?;
        findings.extend(inspect_task(&eff, &files, &changes, &sub));
        let ok = findings.iter().all(Finding::is_info);
        if ok {
            s.records[i].submitted_at = Some(now);
            s.records[i].submitted = Some(sub);
            s.records[i].last_submission = None;
            s.records[i].last_submitted_at = None;
            let sealed = scope::seal_snapshot(&s.plan, &eff, &files);
            s.records[i].seal = Some(digest_in(&db.project, &sealed)?);
        } else {
            s.records[i].last_submission = Some(sub);
            s.records[i].last_submitted_at = Some(now);
        }
        (changes, findings, ok)
    };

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
    let errors: Vec<ValidationIssue> = f
        .iter()
        .filter(|item| !item.is_info())
        .map(ValidationIssue::from_finding)
        .collect();
    let mut sum = summary(&s);
    if !s.blocked {
        sum.next = "correct_submission";
    }
    Ok(SubmitResponse::Rejected(Box::new(SubmitRejectedResponse {
        ok: false,
        schema: SCHEMA,
        summary: sum,
        findings: f,
        errors,
    })))
}

pub fn settle(
    ctx: &Context,
    target: &str,
    mut receipt: Receipt,
    permit_file: Option<&str>,
    chain_next: bool,
    cleanup_worktree: bool,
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

    let is_wt = s.records[i].is_worktree();
    if is_wt && s.active().any(|j| j != i && s.plan.tasks[j].read_only) {
        return Err(AgentError::with_hint(
            "reader_active",
            "cannot integrate a worktree writer onto the main checkout while a readOnly sibling is still active",
            "settle all active readOnly siblings before calling mr_settle on this worktree writer",
        ));
    }

    let permit_path = if let Some(pf) = permit_file {
        let (p, val) = read_permit_file(&db.project, pf, &db.dir)?;
        receipt.permit = val;
        Some(p)
    } else {
        None
    };

    // Never leak permit hashes or store secrets on dispatcher_required failure.
    let permit_ok = receipt.permit.len() == 32
        && pin_in(&db.project, receipt.permit.as_bytes())? == s.records[i].permit_digest;
    receipt.permit.clear();
    if !permit_ok {
        let mut issues = vec![
            ValidationIssue::error(
                "dispatcher_required",
                "invalid or missing dispatcher permit",
            )
            .with_field("permit"),
        ];
        if receipt.assignment != target {
            issues.push(
                ValidationIssue::error("reference", "receipt assignment does not match target")
                    .with_field("assignment"),
            );
        }
        if !receipt.settled || receipt.pending != 0 {
            issues.push(
                ValidationIssue::error("unsettled", "settled must be true and pending must be 0")
                    .with_field("settled"),
            );
        }
        return Err(AgentError::from_issues(issues));
    }
    require(receipt.assignment == target, "reference")?;

    let current = head_in(&db.project)?;
    let staged = !git_in(
        &db.project,
        &["diff", "--cached", "--name-only", "HEAD", "--"],
    )?
    .is_empty();
    let now = now_secs()?;
    let eff = scope::effective_task(&s, i);

    let (ok, f, worktree_cleaned) = if is_wt {
        let wt_raw = s.records[i]
            .worktree_path
            .clone()
            .ok_or("worktree_required")?;
        let wt = store::verify_linked_worktree(&db.project, Path::new(&wt_raw))?;
        let wt_head = head_in(&wt)?;
        let wt_staged =
            !git_in(&wt, &["diff", "--cached", "--name-only", "HEAD", "--"])?.is_empty();
        let wt_files = snapshot_in_for_plan(&wt, Some(&s.plan))?;
        let main_files = snapshot_in_for_plan(&db.project, Some(&s.plan))?;
        let raw_head_base = s
            .head_base
            .clone()
            .unwrap_or_else(|| scope::tracked_only(&s.base));
        let wt_base = match s.records[i].worktree_base.clone() {
            Some(b) => b,
            None => scope::reconcile_worktree_base(&wt, &raw_head_base, &wt_files)?,
        };
        let main_expected_base = s.records[i]
            .worktree_main_base
            .as_ref()
            .unwrap_or(&raw_head_base);

        let wt_changes = delta(&s.plan, &eff, &wt_base, &wt_files);
        let mut f = Vec::new();
        if staged || current != s.head || wt_staged || wt_head != s.head {
            f.push(Finding::critical("git_drift"));
        }
        let settled_scope = scope::effective_tasks(&s, s.cursor);
        let main_clean = main_files == s.base
            || (!settled_scope.is_empty()
                && scope::only_generated_drift(&s.plan, &settled_scope, &s.base, &main_files));
        if !main_clean {
            f.push(Finding::critical("drift"));
        }
        let sealed = scope::seal_snapshot(&s.plan, &eff, &wt_files);
        let seal_matches = s.records[i].seal == Some(digest_in(&wt, &sealed)?)
            || s.records[i].seal == Some(digest_in(&wt, &wt_files)?);
        if !seal_matches {
            f.push(Finding::critical("post_submission_drift"));
        }
        f.extend(receipt_findings(&s, i, &receipt, now));
        f.extend(inspect_task(
            &eff,
            &wt_files,
            &wt_changes,
            s.records[i].submitted.as_ref().ok_or("submission")?,
        ));
        if !receipt.settled || receipt.pending != 0 {
            f.push(Finding::error_reason(
                "unsettled",
                "settled must be true and pending (in-flight child tasks/approvals, not remaining batch tasks) must be 0",
            ));
        }

        let mut ok = f.iter().all(Finding::is_info);
        let mut has_critical = f.iter().any(Finding::is_critical);
        let mut wt_cleaned = None;

        if ok {
            let deliverable_paths: BTreeSet<String> = wt_changes
                .iter()
                .filter(|c| c.class == "deliverable")
                .map(|c| c.path.clone())
                .collect();
            match scope::apply_tracked_deltas(
                &wt,
                &db.project,
                &wt_base,
                &wt_files,
                main_expected_base,
                Some(&deliverable_paths),
            ) {
                Ok(_) => {
                    let main_after = snapshot_in_for_plan(&db.project, Some(&s.plan))?;
                    s.records[i].settled_at = Some(now);
                    s.records[i].receipt = Some(receipt);
                    s.records[i].changes = wt_changes.clone();
                    s.records[i].findings = f.clone();
                    s.records[i].after = preview::capture_in(&db.project, &eff);
                    while s
                        .records
                        .get(s.cursor)
                        .is_some_and(|r| r.settled_at.is_some())
                    {
                        s.cursor += 1;
                    }
                    s.base = main_after;
                    db.save(&s)?;
                    if cleanup_worktree {
                        let wt_arg = wt_raw.strip_prefix(r"\\?\").unwrap_or(&wt_raw);
                        let removed =
                            git_in(&db.project, &["worktree", "remove", "--force", wt_arg]).is_ok();
                        wt_cleaned = Some(removed);
                    } else {
                        wt_cleaned = Some(false);
                    }
                }
                Err(err) => {
                    f.push(Finding::critical(err.code));
                    ok = false;
                    has_critical = true;
                }
            }
        }
        if !ok && has_critical {
            s.blocked = true;
            s.records[i].changes = wt_changes;
            s.records[i].findings = f.clone();
            db.save(&s)?;
        }
        (ok, f, wt_cleaned)
    } else {
        let files = snapshot_in_for_plan(&db.project, Some(&s.plan))?;
        let changes = delta(&s.plan, &eff, &s.base, &files);
        let mut f = check_common_drift(&db.project, &s, &files, &current, staged)?;
        let sealed = scope::seal_snapshot(&s.plan, &eff, &files);
        let seal_matches = s.records[i].seal == Some(digest_in(&db.project, &sealed)?)
            || s.records[i].seal == Some(digest_in(&db.project, &files)?);
        if !seal_matches {
            f.push(Finding::critical("post_submission_drift"));
        }
        f.extend(receipt_findings(&s, i, &receipt, now));
        f.extend(inspect_task(
            &eff,
            &files,
            &changes,
            s.records[i].submitted.as_ref().ok_or("submission")?,
        ));
        if !receipt.settled || receipt.pending != 0 {
            f.push(Finding::error_reason(
                "unsettled",
                "settled must be true and pending (in-flight child tasks/approvals, not remaining batch tasks) must be 0",
            ))
        }

        let ok = f.iter().all(Finding::is_info);
        let has_critical = f.iter().any(Finding::is_critical);

        // Recoverable receipt errors do NOT mutate receipt/settled_at and do NOT permanently block the batch.
        if ok {
            s.records[i].settled_at = Some(now);
            s.records[i].receipt = Some(receipt);
            s.records[i].changes = changes;
            s.records[i].findings = f.clone();
            s.records[i].after = preview::capture_in(&db.project, &eff);
            while s
                .records
                .get(s.cursor)
                .is_some_and(|r| r.settled_at.is_some())
            {
                s.cursor += 1;
            }
            s.base = files;
            db.save(&s)?;
        } else if has_critical {
            s.blocked = true;
            s.records[i].changes = changes;
            s.records[i].findings = f.clone();
            db.save(&s)?;
        }
        (ok, f, None)
    };

    let permit_deleted = if ok {
        permit_path.as_ref().map(|p| {
            let deleted = fs::remove_file(p).is_ok();
            // Clean up any sibling <assignment>.brief.txt created with brief_file: true.
            if let Some(dir) = p.parent() {
                let sibling_brief = dir.join(format!("{target}.brief.txt"));
                if let Ok(meta) = fs::symlink_metadata(&sibling_brief)
                    && meta.is_file()
                {
                    let _ = fs::remove_file(&sibling_brief);
                }
            }
            deleted
        })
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
        let (item, created_files) = reserve_one(
            &mut s,
            &db,
            ReserveArgs {
                files: None,
                current: &current,
                staged,
                now,
                slots: 1,
                permit_file: next_permit_file.as_deref(),
                brief_file: None,
                skill_hash: &next_skill,
                use_worktree: false,
            },
        )?;
        if let Err(e) = db.save(&s) {
            for p in created_files {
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
            errors: Vec::new(),
            settled: Some(target.to_owned()),
            wave_size: Some(1),
            assignments: Some(vec![item]),
            permit_file_deleted: permit_deleted,
            worktree_cleaned,
        });
    }
    let errors: Vec<ValidationIssue> = if ok {
        Vec::new()
    } else {
        f.iter()
            .filter(|item| !item.is_info())
            .map(ValidationIssue::from_finding)
            .collect()
    };
    Ok(SettleResponse {
        ok,
        schema: SCHEMA,
        summary: summary(&s),
        findings: f,
        errors,
        settled: None,
        wave_size: None,
        assignments: None,
        permit_file_deleted: permit_deleted,
        worktree_cleaned,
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
    let eff = scope::effective_task(s, j);
    let live: Vec<Delta>;
    let live_root = if record.is_worktree()
        && let Some(ref wt_path) = record.worktree_path
        && Path::new(wt_path).is_dir()
    {
        PathBuf::from(wt_path)
    } else {
        project.to_path_buf()
    };
    let changes = if record.settled_at.is_none() && !s.closed {
        let base_snap = if record.is_worktree() {
            record.worktree_base.as_ref().unwrap_or(&s.base)
        } else {
            &s.base
        };
        live = delta(
            &s.plan,
            &eff,
            base_snap,
            &snapshot_in_for_plan(&live_root, Some(&s.plan))?,
        );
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
            live_after = preview::capture_in(&live_root, &eff);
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
        let current = snapshot_in_for_plan(&db.project, Some(&s.plan))?;
        let staged = !git_in(
            &db.project,
            &["diff", "--cached", "--name-only", "HEAD", "--"],
        )?
        .is_empty();
        let idx = i.min(s.plan.tasks.len() - 1);
        let task = scope::effective_task(&s, idx);
        let settled_scope = scope::effective_tasks(&s, i);
        let review_scope = if settled_scope.is_empty() {
            vec![task.clone()]
        } else {
            settled_scope
        };
        let generated_only = current == s.base
            || scope::only_generated_drift(&s.plan, &review_scope, &s.base, &current);
        drift_free = Some(!staged && generated_only);
        let drift: Vec<_> = if generated_only {
            Vec::new()
        } else {
            scope::delta(&s.plan, &task, &s.base, &current)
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
        let accept_settled_blocker = if can_accept_settled {
            None
        } else if s.closed {
            Some("batch is already closed")
        } else if s.cursor == 0 {
            Some("no settled prefix tasks to accept")
        } else if s.cursor >= s.plan.tasks.len() {
            Some("all tasks are already settled; use mr_close(action: 'accept')")
        } else if !s.blocked {
            Some("batch is not blocked yet; call mr_close(action: 'block') before accept_settled")
        } else if !prefix_clean {
            Some("settled prefix has unresolved non-info findings")
        } else if !trailing_unsubmitted {
            Some("trailing unsettled task already has a submission")
        } else {
            Some("checkout has post-settlement drift; accept_settled requires a drift-free tree")
        };
        Some(SettledSummary {
            settled_count: s.cursor,
            settled_assignments,
            unsettled_assignments,
            unchanged_claimed,
            drift_free_after_settled: drift_free,
            can_accept_settled,
            accept_settled_blocker,
        })
    } else {
        None
    };
    let records = if let Some(j) = assignment {
        ReviewRecords::Single(Box::new(ReviewRecord::from_state(
            &s,
            j,
            s.records.get(j).ok_or("inactive")?,
        )))
    } else {
        ReviewRecords::Many(
            s.records
                .iter()
                .enumerate()
                .map(|(j, r)| ReviewRecord::from_state(&s, j, r))
                .collect(),
        )
    };
    let diff = if let Some(diff_ref) = diff_assignment {
        let j = resolve_target(&db, &s, diff_ref)?.ok_or("assignment")?;
        Some(diff_for_state(
            &db.project,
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
        amendments: s.amendments.clone(),
        diff,
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AmendScopeMode {
    Revalidate,
    Resume,
}

impl AmendScopeMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Revalidate => "revalidate",
            Self::Resume => "resume",
        }
    }
}

pub struct AmendScopeRequest {
    pub assignment: String,
    pub plan_hash: String,
    pub revision: u32,
    pub scope_reviewed: bool,
    pub reason: String,
    pub mode: AmendScopeMode,
    pub operations: Vec<Grant>,
    pub workspaces: Vec<Workspace>,
    pub file_hashes: BTreeMap<String, String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CloseAction {
    Approve,
    Accept,
    AcceptSettled,
    Block,
    Abandon,
    AmendScope,
}

fn sha256_regular_file(project: &Path, rel: &str) -> std::result::Result<String, &'static str> {
    crate::regular_in(project, rel)?;
    let full = project.join(rel);
    let bytes = fs::read(&full).map_err(|_| "storage")?;
    Ok(modelrelay_skills::sha256_hex(&bytes))
}

pub fn close(
    ctx: &Context,
    action: CloseAction,
    target: &str,
    approval: Option<Approval>,
    amend: Option<AmendScopeRequest>,
) -> AgentResult<CloseResponse> {
    let db = store::open_in(&ctx.project)?;
    let mut s = db.load()?.ok_or("no_plan")?;
    let assignment = resolve_target(&db, &s, target)?;
    require(!s.closed, "closed")?;

    let mut issues = Vec::new();
    let mut recorded_amendment: Option<ScopeAmendment> = None;

    match action {
        CloseAction::AmendScope => {
            let mut req = amend.ok_or_else(|| {
                AgentError::detail("schema", "amend_scope requires structured amendment fields")
            })?;
            for w in &mut req.workspaces {
                w.path = normalize_rel_path(w.path.trim());
            }
            for g in &mut req.operations {
                g.path = normalize_rel_path(g.path.trim());
            }
            let i_opt = match assignment {
                Some(i) if s.active().any(|k| k == i) && s.records[i].settled_at.is_none() => {
                    Some(i)
                }
                _ => {
                    issues.push(
                        ValidationIssue::error(
                            "inactive",
                            "amend_scope requires an active, unsettled assignment ID",
                        )
                        .with_field("assignment"),
                    );
                    None
                }
            };
            if req.plan_hash != s.binding {
                issues.push(
                    ValidationIssue::error(
                        "stale_approval",
                        "plan_hash does not match the frozen batch plan binding",
                    )
                    .with_field("plan_hash")
                    .with_hint("read the current binding from mr_review before amending scope"),
                );
            }
            if !req.scope_reviewed {
                issues.push(
                    ValidationIssue::error("review", "amend_scope requires scope_reviewed: true")
                        .with_field("scope_reviewed"),
                );
            }
            if req.reason.trim().is_empty() {
                issues.push(
                    ValidationIssue::error("approval", "amend_scope reason must not be empty")
                        .with_field("reason"),
                );
            }
            if req.workspaces.is_empty() && req.operations.is_empty() {
                issues.push(
                    ValidationIssue::error(
                        "amend_scope",
                        "amend_scope requires at least one file operation or generated/research workspace",
                    )
                    .with_field("operations"),
                );
            }
            for w in &req.workspaces {
                if let Err(code) = scope::validate_workspace_decl(&db.project, &s.plan.protected, w)
                {
                    issues.push(
                        ValidationIssue::error(
                            code,
                            format!(
                                "invalid workspace declaration '{}' (must be non-protected generated or research with valid ops)",
                                w.path
                            ),
                        )
                        .with_field("workspaces")
                        .with_path(&w.path),
                    );
                }
            }
            if req.mode == AmendScopeMode::Revalidate && req.file_hashes.is_empty() {
                issues.push(
                    ValidationIssue::error(
                        "file_hashes",
                        "amend_scope (mode: revalidate) requires exact file_hashes for all reviewed amended artifacts",
                    )
                    .with_field("file_hashes"),
                );
            }

            let target_root = i_opt
                .and_then(|i| {
                    s.records[i]
                        .is_worktree()
                        .then(|| s.records[i].worktree_path.as_deref())
                        .flatten()
                })
                .map(PathBuf::from)
                .unwrap_or_else(|| db.project.clone());
            let base_snap = i_opt
                .and_then(|i| {
                    s.records[i]
                        .is_worktree()
                        .then(|| s.records[i].worktree_base.as_ref())
                        .flatten()
                })
                .unwrap_or(&s.base);
            let current = head_in(&target_root)?;
            let staged = !git_in(
                &target_root,
                &["diff", "--cached", "--name-only", "HEAD", "--"],
            )?
            .is_empty();
            if staged || current != s.head {
                issues.push(ValidationIssue::critical(
                    "git_drift",
                    "HEAD or Git index changed; refusing amend_scope",
                ));
            }
            let files = snapshot_in_for_plan(&target_root, Some(&s.plan))?;
            if s.active().any(|j| s.plan.tasks[j].read_only) {
                let seal = reader_seal_in_for_plan(&db.project, Some(&s.plan))?;
                if s.active().any(|j| {
                    s.plan.tasks[j].read_only && s.records[j].reader_seal.as_ref() != Some(&seal)
                }) {
                    issues.push(ValidationIssue::critical(
                        "read_only_drift",
                        "read-only sibling seal changed; refusing amend_scope",
                    ));
                }
            }

            if let Some(i) = i_opt {
                let task_id = s.plan.tasks[i].id.clone();
                if s.plan.tasks[i].read_only {
                    issues.push(
                        ValidationIssue::error(
                            "read_only",
                            "cannot amend scope on a readOnly task",
                        )
                        .with_task(&task_id),
                    );
                }
                let expected_rev =
                    (s.amendments.iter().filter(|a| a.task_id == task_id).count() as u32) + 1;
                if req.revision != expected_rev {
                    issues.push(
                        ValidationIssue::error(
                            "stale_approval",
                            format!(
                                "amend_scope revision {} does not match expected revision {expected_rev}",
                                req.revision
                            ),
                        )
                        .with_field("revision")
                        .with_hint("pass the next sequential revision for this task"),
                    );
                }

                let prev_eff = scope::effective_task(&s, i);
                if req.mode == AmendScopeMode::Revalidate {
                    for g in &req.operations {
                        if g.predicate.is_some() {
                            issues.push(
                                ValidationIssue::error(
                                    "grant",
                                    format!(
                                        "task {task_id}: omit 'predicate' on amended grant '{}' in mode='revalidate' (Developer submission predates this amendment)",
                                        g.path
                                    ),
                                )
                                .with_field("operations")
                                .with_task(&task_id)
                                .with_path(&g.path)
                                .with_hint(
                                    "remove 'predicate' for mode='revalidate' (document rationale in 'reason') or use mode='resume'",
                                ),
                            );
                        }
                    }
                }
                scope::validate_amended_scope(
                    &target_root,
                    &s,
                    i,
                    &prev_eff,
                    base_snap,
                    &req.operations,
                    &req.workspaces,
                    &mut issues,
                );

                // Verify every path in file_hashes lies inside an amended workspace or matches an
                // amended file grant, is non-protected, and matches exact on-disk SHA-256 (or "deleted").
                for (path, expected_hash) in &req.file_hashes {
                    let in_amended_ws = req.workspaces.iter().any(|w| scope::under(path, &w.path));
                    let in_amended_grant = req
                        .operations
                        .iter()
                        .any(|g| g.path.eq_ignore_ascii_case(path));
                    let is_protected = s.plan.protected.iter().any(|p| scope::under(path, p));
                    if !crate::safe(path) || is_protected || !(in_amended_ws || in_amended_grant) {
                        issues.push(
                            ValidationIssue::critical(
                                if is_protected {
                                    "protected"
                                } else {
                                    "file_hashes"
                                },
                                format!(
                                    "reviewed artifact '{path}' is outside amended operations/workspaces or protected"
                                ),
                            )
                            .with_field("file_hashes")
                            .with_path(path),
                        );
                        continue;
                    }
                    if expected_hash == "deleted" {
                        if files.contains_key(path) {
                            issues.push(
                                ValidationIssue::error(
                                    "file_hashes",
                                    format!(
                                        "artifact '{path}' is marked deleted but exists on disk"
                                    ),
                                )
                                .with_field("file_hashes")
                                .with_path(path),
                            );
                        }
                    } else if !is_hex64(expected_hash) {
                        issues.push(
                            ValidationIssue::error(
                                "file_hashes",
                                format!(
                                    "artifact '{path}' hash must be 64 lowercase hex SHA-256 or 'deleted'"
                                ),
                            )
                            .with_field("file_hashes")
                            .with_path(path),
                        );
                    } else {
                        match sha256_regular_file(&target_root, path) {
                            Ok(actual) if actual == *expected_hash => (),
                            Ok(_) => issues.push(
                                ValidationIssue::critical(
                                    "file_hashes",
                                    format!(
                                        "artifact '{path}' on-disk SHA-256 does not match Architect approval"
                                    ),
                                )
                                .with_field("file_hashes")
                                .with_path(path),
                            ),
                            Err(code) => issues.push(
                                ValidationIssue::critical(
                                    code,
                                    format!("artifact '{path}' missing or unsafe on disk"),
                                )
                                .with_field("file_hashes")
                                .with_path(path),
                            ),
                        }
                    }
                }

                let eff_candidate =
                    scope::effective_task_with(&s, i, &req.operations, &req.workspaces);
                let prev_changes = delta(&s.plan, &prev_eff, base_snap, &files);
                let changes = delta(&s.plan, &eff_candidate, base_snap, &files);

                // If assignment was already sealed prior to this amendment, verify zero drift outside
                // the newly amended operations/workspaces (preventing post-submission tampering of deliverables).
                if let Some(ref existing_seal) = s.records[i].seal {
                    let mut pre_amend_view = files.clone();
                    for path in files
                        .keys()
                        .chain(base_snap.keys())
                        .cloned()
                        .collect::<BTreeSet<_>>()
                    {
                        let in_amended =
                            req.workspaces.iter().any(|w| scope::under(&path, &w.path))
                                || req
                                    .operations
                                    .iter()
                                    .any(|g| g.path.eq_ignore_ascii_case(&path));
                        if in_amended {
                            match base_snap.get(&path) {
                                Some(entry) => {
                                    pre_amend_view.insert(path, entry.clone());
                                }
                                None => {
                                    pre_amend_view.remove(&path);
                                }
                            }
                        }
                    }
                    let sealed_pre = scope::seal_snapshot(&s.plan, &prev_eff, &pre_amend_view);
                    let seal_ok = digest_in(&target_root, &sealed_pre).ok().as_ref()
                        == Some(existing_seal)
                        || digest_in(&target_root, &pre_amend_view).ok().as_ref()
                            == Some(existing_seal);
                    if !seal_ok {
                        issues.push(ValidationIssue::critical(
                            "post_submission_drift",
                            "files outside amended scope drifted after submission",
                        ));
                    }
                }

                // Every delta newly reclassified from unexpected -> deliverable/generated/research
                // MUST be explicitly attested in req.file_hashes (in both revalidate and resume modes).
                let mut observed_ops = BTreeSet::new();
                for c in &changes {
                    let was_unexpected = prev_changes
                        .iter()
                        .any(|p| p.path == c.path && p.class == "unexpected");
                    if was_unexpected
                        && matches!(c.class.as_str(), "deliverable" | "generated" | "research")
                    {
                        observed_ops.insert(c.op.clone());
                        if !req.file_hashes.contains_key(&c.path) {
                            issues.push(
                                ValidationIssue::error(
                                    "file_hashes",
                                    format!(
                                        "amended artifact '{}' ({}) was not included in file_hashes",
                                        c.path, c.op
                                    ),
                                )
                                .with_field("file_hashes")
                                .with_path(&c.path),
                            );
                        }
                    }
                }

                let paths: Vec<String> = req
                    .file_hashes
                    .keys()
                    .cloned()
                    .chain(req.operations.iter().map(|g| g.path.clone()))
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect();
                let operations: Vec<String> = if observed_ops.is_empty() {
                    req.operations
                        .iter()
                        .map(|g| g.op.clone())
                        .chain(req.workspaces.iter().flat_map(|w| w.ops.iter().cloned()))
                        .collect::<BTreeSet<_>>()
                        .into_iter()
                        .collect()
                } else {
                    observed_ops.into_iter().collect()
                };

                match req.mode {
                    AmendScopeMode::Revalidate => {
                        let submission = s.records[i]
                            .submitted
                            .clone()
                            .or_else(|| s.records[i].last_submission.clone());
                        if submission.is_none() {
                            issues.push(
                                ValidationIssue::error(
                                    "missing_submission",
                                    "assignment has no Developer submission to revalidate",
                                )
                                .with_task(&task_id)
                                .with_hint(
                                    "pass mode: 'resume' to amend scope and continue on the active Developer thread",
                                ),
                            );
                        }
                        if let Some(sub) = submission {
                            let reval_findings =
                                inspect_task(&eff_candidate, &files, &changes, &sub);
                            let reval_ok = reval_findings.iter().all(Finding::is_info);
                            if !reval_ok {
                                for rf in reval_findings.iter().filter(|item| !item.is_info()) {
                                    let mut issue = ValidationIssue::from_finding(rf);
                                    if !rf.is_critical() && issue.hint.is_none() {
                                        issue = issue.with_hint(
                                            "last_submission has unresolved non-scope findings; switch to mode='resume' (with the same reviewed file_hashes) so Coordinator resumes the same Developer thread to fix and resubmit",
                                        );
                                    }
                                    issues.push(issue);
                                }
                            }
                            if issues.is_empty() {
                                let now = now_secs()?;
                                let prev_findings = s.records[i].findings.clone();
                                let amendment = ScopeAmendment {
                                    plan_hash: s.binding.clone(),
                                    batch: s.plan.batch.clone(),
                                    task_id,
                                    revision: req.revision,
                                    timestamp: now,
                                    reason: req.reason.trim().to_owned(),
                                    findings: prev_findings,
                                    grants: req.operations,
                                    workspaces: req.workspaces,
                                    paths,
                                    operations,
                                    file_hashes: req.file_hashes,
                                    mode: Some(req.mode.as_str().to_owned()),
                                    revalidation_outcome: "passed".into(),
                                };
                                // Preserve frozen s.plan untouched; append immutable audit record.
                                s.amendments.push(amendment.clone());
                                let eff_after = scope::effective_task(&s, i);
                                let sub_time = s.records[i]
                                    .submitted_at
                                    .or(s.records[i].last_submitted_at)
                                    .unwrap_or(now);
                                s.records[i].submitted_at = Some(sub_time);
                                s.records[i].submitted = Some(sub);
                                s.records[i].last_submission = None;
                                s.records[i].last_submitted_at = None;
                                let sealed = scope::seal_snapshot(&s.plan, &eff_after, &files);
                                s.records[i].seal = Some(digest_in(&target_root, &sealed)?);
                                s.records[i].changes = changes;
                                s.records[i].findings = reval_findings;
                                s.blocked = false;
                                db.save(&s)?;
                                recorded_amendment = Some(amendment);
                            }
                        }
                    }
                    AmendScopeMode::Resume => {
                        if s.records[i].submitted.is_some() {
                            issues.push(
                                ValidationIssue::error(
                                    "state",
                                    "assignment is already validly submitted; settle directly or use mode: 'revalidate'",
                                )
                                .with_field("mode")
                                .with_task(&task_id),
                            );
                        }
                        for c in &changes {
                            if c.class == "unexpected" || c.class == "protected" {
                                let code = if c.class == "protected" {
                                    "protected"
                                } else {
                                    "unexpected"
                                };
                                issues.push(
                                    ValidationIssue::critical(
                                        code,
                                        format!(
                                            "unreviewed {} change '{}' blocks resume scope amendment",
                                            c.op, c.path
                                        ),
                                    )
                                    .with_path(&c.path),
                                );
                            }
                        }
                        if issues.is_empty() {
                            let now = now_secs()?;
                            let prev_findings = s.records[i].findings.clone();
                            let amendment = ScopeAmendment {
                                plan_hash: s.binding.clone(),
                                batch: s.plan.batch.clone(),
                                task_id,
                                revision: req.revision,
                                timestamp: now,
                                reason: req.reason.trim().to_owned(),
                                findings: prev_findings,
                                grants: req.operations,
                                workspaces: req.workspaces,
                                paths,
                                operations,
                                file_hashes: req.file_hashes,
                                mode: Some(req.mode.as_str().to_owned()),
                                revalidation_outcome: "resumed".into(),
                            };
                            // Preserve frozen s.plan untouched; append immutable audit record and
                            // keep the assignment active so Coordinator can resume the same Developer.
                            s.amendments.push(amendment.clone());
                            s.records[i].last_submission = None;
                            s.records[i].last_submitted_at = None;
                            s.records[i].seal = None;
                            s.records[i].changes = changes;
                            s.records[i].findings.clear();
                            s.blocked = false;
                            db.save(&s)?;
                            recorded_amendment = Some(amendment);
                        }
                    }
                }
            }
            if !issues.is_empty() {
                return Err(AgentError::from_issues(issues));
            }
        }
        CloseAction::Abandon => {
            if assignment.is_some() {
                issues.push(
                    ValidationIssue::error(
                        "state",
                        "abandon targets the batch ID, not an assignment",
                    )
                    .with_hint("abandon targets the batch ID, not an assignment"),
                );
            }
            let a = approval.ok_or("schema")?;
            collect_approval_issues(&a, &s, &mut issues);
            if !issues.is_empty() {
                return Err(AgentError::from_issues(issues));
            }
            s.blocked = true;
            s.acceptance = Some(a);
            s.closed = true;
            db.save(&s)?;
        }
        CloseAction::AcceptSettled => {
            if assignment.is_some() {
                issues.push(
                    ValidationIssue::error(
                        "state",
                        "accept_settled targets the batch ID, not an assignment",
                    )
                    .with_hint("accept_settled targets the batch ID, not an assignment"),
                );
            }
            if !s.blocked {
                issues.push(
                    ValidationIssue::error(
                        "state",
                        format!(
                            "batch '{}' is not blocked (state '{}')",
                            s.plan.batch,
                            s.phase()
                        ),
                    )
                    .with_hint("use 'accept' for verified batches; 'accept_settled' is only for blocked batches with settled prefix tasks"),
                );
            }
            if !(s.cursor > 0 && s.cursor < s.plan.tasks.len()) {
                issues.push(
                    ValidationIssue::error(
                        "state",
                        format!(
                            "batch '{}' has cursor {} of {} tasks",
                            s.plan.batch,
                            s.cursor,
                            s.plan.tasks.len()
                        ),
                    )
                    .with_hint("accept_settled requires at least one settled prefix task and at least one remaining unsettled task; otherwise use 'abandon'"),
                );
            }
            if !(0..s.cursor).all(|k| {
                s.records.get(k).is_some_and(|r| {
                    r.settled_at.is_some() && r.findings.iter().all(Finding::is_info)
                })
            }) {
                issues.push(ValidationIssue::error(
                    "acceptance",
                    "settled prefix has missing settlement or non-info findings",
                ));
            }
            if !(s.cursor..s.records.len())
                .all(|k| s.records[k].submitted.is_none() && s.records[k].settled_at.is_none())
            {
                issues.push(ValidationIssue::error(
                    "state",
                    "trailing unsettled task already has a submission or settlement record",
                ));
            }
            let a = approval.ok_or("schema")?;
            collect_approval_issues(&a, &s, &mut issues);
            if !(a.checks_passed && a.scope_reviewed) {
                issues.push(
                    ValidationIssue::error(
                        "review",
                        "accept_settled requires both scope_reviewed and checks_passed",
                    )
                    .with_hint("complete independent review and pass native_settled, scope_reviewed, checks_passed, and reason"),
                );
            }
            let current = head_in(&db.project)?;
            let staged = !git_in(
                &db.project,
                &["diff", "--cached", "--name-only", "HEAD", "--"],
            )?
            .is_empty();
            let files = snapshot_in_for_plan(&db.project, Some(&s.plan))?;
            let settled_scope = scope::effective_tasks(&s, s.cursor);
            let generated_only = files == s.base
                || scope::only_generated_drift(&s.plan, &settled_scope, &s.base, &files);
            if !generated_only || staged {
                issues.push(
                    ValidationIssue::critical(
                        "drift",
                        "checkout drifted after the last settled task or has staged changes",
                    )
                    .with_hint("inspect diff via mr_review and revert or use 'abandon'"),
                );
            }
            let head_ok = current == s.head
                || (clean_in(&db.project)? && is_ancestor_in(&db.project, &s.head, &current)?);
            if !head_ok {
                issues.push(ValidationIssue::error(
                    "acceptance",
                    "HEAD diverged from batch baseline without clean ancestor commit",
                ));
            }
            if !issues.is_empty() {
                return Err(AgentError::from_issues(issues));
            }
            s.base = files;
            s.head = current;
            s.acceptance = Some(a);
            s.partial_acceptance = true;
            s.closed = true;
            db.save(&s)?;
        }
        CloseAction::Block => {
            if s.blocked {
                issues.push(ValidationIssue::error(
                    "blocked",
                    "batch is already blocked",
                ));
            }
            if !assignment.is_none_or(|j| s.active().any(|k| k == j)) {
                issues.push(ValidationIssue::error(
                    "inactive",
                    "target assignment is not active",
                ));
            }
            if !issues.is_empty() {
                return Err(AgentError::from_issues(issues));
            }
            s.blocked = true;
            db.save(&s)?;
        }
        CloseAction::Approve | CloseAction::Accept => {
            if s.blocked {
                issues.push(ValidationIssue::critical("blocked", "batch is blocked"));
            }
            let current = head_in(&db.project)?;
            let staged = !git_in(
                &db.project,
                &["diff", "--cached", "--name-only", "HEAD", "--"],
            )?
            .is_empty();
            let files = snapshot_in_for_plan(&db.project, Some(&s.plan))?;
            let a = approval.ok_or("schema")?;
            collect_approval_issues(&a, &s, &mut issues);
            let settled_scope = scope::effective_tasks(&s, s.cursor);
            let generated_only = files == s.base
                || scope::only_generated_drift(&s.plan, &settled_scope, &s.base, &files);
            if !a.scope_reviewed {
                issues.push(
                    ValidationIssue::error("review", "scope_reviewed must be true")
                        .with_field("scope_reviewed"),
                );
            }
            if !a.checks_passed {
                issues.push(
                    ValidationIssue::error("review", "checks_passed must be true")
                        .with_field("checks_passed"),
                );
            }
            if !generated_only || staged {
                issues.push(ValidationIssue::critical(
                    "review",
                    "checkout drifted or has staged changes; resolve before closing",
                ));
            }
            let i = s.cursor;
            if action == CloseAction::Approve {
                match assignment {
                    None => issues.push(
                        ValidationIssue::error("assignment", "approve requires assignment")
                            .with_field("assignment"),
                    ),
                    Some(j) => {
                        if !(s.phase() == "review_required"
                            && s.pending().contains(&s.plan.tasks[j].id.as_str()))
                        {
                            issues.push(ValidationIssue::error(
                                "dependency",
                                "assignment is not awaiting Architect dependency approval",
                            ));
                        } else {
                            let committed = s.plan.tasks[i]
                                .dependencies
                                .iter()
                                .any(|(id, k)| *id == s.plan.tasks[j].id && k == "committed");
                            if committed {
                                if !(current != s.head
                                    && clean_in(&db.project)?
                                    && git_in(&db.project, &["rev-parse", "HEAD^"])?.trim()
                                        == s.head)
                                {
                                    issues.push(ValidationIssue::error(
                                        "commit",
                                        "committed dependency requires a clean commit directly atop baseline",
                                    ));
                                }
                            } else if current != s.head {
                                issues.push(ValidationIssue::error(
                                    "baseline",
                                    "HEAD moved unexpectedly before non-committed approval",
                                ));
                            }
                        }
                    }
                }
                if !issues.is_empty() {
                    return Err(AgentError::from_issues(issues));
                }
                let j = assignment.expect("validated assignment");
                let committed = s.plan.tasks[i]
                    .dependencies
                    .iter()
                    .any(|(id, k)| *id == s.plan.tasks[j].id && k == "committed");
                s.base = files;
                if committed {
                    s.head_base = Some(scope::tracked_only(&s.base));
                    s.head = current;
                }
                s.records[j].approved.insert(s.plan.tasks[i].id.clone(), a);
            } else {
                let head_ok = current == s.head
                    || (clean_in(&db.project)? && is_ancestor_in(&db.project, &s.head, &current)?);
                if !(assignment.is_none() && s.phase() == "verified" && head_ok) {
                    issues.push(ValidationIssue::error(
                        "acceptance",
                        "accept requires batch ID, verified state, and valid HEAD ancestry",
                    ));
                }
                if !issues.is_empty() {
                    return Err(AgentError::from_issues(issues));
                }
                s.base = files;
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
        amendment: recorded_amendment,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::process::Command;

    #[test]
    fn parallel_worktree_wave1_settle_t1_does_not_block_t2_and_wave2_syncs_both() {
        let _env_guard = crate::store::TEST_ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let base_dir = std::env::temp_dir().join(format!(
            "mr-e2e-wt-wave-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let repo = base_dir.join("main");
        let wt1 = base_dir.join("wt1");
        let wt2 = base_dir.join("wt2");
        let wt3 = base_dir.join("wt3");
        fs::create_dir_all(&repo).unwrap();

        let git = |dir: &Path, args: &[&str]| {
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
            String::from_utf8(out.stdout).unwrap()
        };

        git(&repo, &["init", "-q"]);
        fs::write(repo.join("base.txt"), "base\r\n").unwrap();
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
        let head = git(&repo, &["rev-parse", "HEAD"]).trim().to_owned();

        for wt in [&wt1, &wt2, &wt3] {
            git(
                &repo,
                &["worktree", "add", "--detach", wt.to_str().unwrap(), &head],
            );
        }

        // Tiny loopback relay status mock reporting developer max_parallel=2.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let body = r#"{"blocked":false,"draining":false,"capacity":{"max_resident_profiles":1,"routes":{"developer":{"profile":"developer","context":131072,"max_parallel":2,"unified_kv_cache":true,"switch_grace_ms":1500,"output_cap":16384}}}}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            for mut s in listener.incoming().take(8).flatten() {
                let mut req = Vec::new();
                let mut buf = [0u8; 256];
                while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                    match s.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => req.extend_from_slice(&buf[..n]),
                    }
                }
                let _ = s.write_all(resp.as_bytes());
                let _ = s.flush();
                let _ = s.shutdown(std::net::Shutdown::Write);
            }
        });

        let relay_url = format!("http://{addr}");
        let ctx = Context::new(repo.clone(), Some(relay_url));
        let skill_hash = "a".repeat(64);
        let mk_task = |id: &str, path: &str, deps: Vec<(String, String)>| Task {
            read_only: false,
            id: id.into(),
            objective: format!("create {path}"),
            operations: vec![scope::Grant {
                path: path.into(),
                op: "create".into(),
                predicate: None,
            }],
            needs: vec![],
            checks: vec!["chk".into()],
            deliverables: vec![path.into()],
            dependencies: deps,
            workspaces: vec![],
            estimate: 1,
            attempts: 1,
            facts: vec![],
            milestones: vec![],
            preview_paths: vec![],
            route_override: None,
        };
        let p = Plan {
            schema: SCHEMA,
            batch: "W1".into(),
            baseline: head.clone(),
            protected: vec!["base.txt".into()],
            tasks: vec![
                mk_task("T1", "a.txt", vec![]),
                mk_task("T2", "b.txt", vec![]),
                mk_task(
                    "T3",
                    "c.txt",
                    vec![
                        ("T1".into(), "completed".into()),
                        ("T2".into(), "completed".into()),
                    ],
                ),
            ],
        };
        plan(&ctx, p, false, false).unwrap();

        // 1. Activate Wave 1 -> reserves BOTH T1 and T2 concurrently under worktree isolation,
        //    with sync_worktree_required == false on both.
        let wave1 = activate_wave(
            &ctx,
            "W1",
            ActivateOpts {
                slots: None,
                permit_dir: None,
                brief_file: false,
                skill_hash: Some(&skill_hash),
                isolation: None,
                route: None,
                coordinator: false,
                caller_role: None,
            },
        )
        .unwrap();
        assert!(wave1.capacity_verified, "mock relay status not verified");
        assert_eq!(
            wave1.wave_size, 2,
            "max_slots={} isolation={}",
            wave1.max_slots, wave1.assignments[0].dispatch.isolation
        );
        assert_eq!(wave1.assignments[0].dispatch.isolation, "worktree");
        assert_eq!(wave1.assignments[1].dispatch.isolation, "worktree");
        assert!(!wave1.assignments[0].dispatch.sync_worktree_required);
        assert!(!wave1.assignments[1].dispatch.sync_worktree_required);
        let permit1 = wave1.assignments[0].permit.clone().unwrap();
        let permit2 = wave1.assignments[1].permit.clone().unwrap();

        // 2. Both T1 and T2 write their disjoint deliverables in their own worktrees.
        fs::write(wt1.join("a.txt"), "from t1\n").unwrap();
        fs::write(wt2.join("b.txt"), "from t2\n").unwrap();

        // 3. T1 submits AND settles onto main BEFORE T2 submits.
        let sub1 = submit(
            &ctx,
            "W1.T1",
            Submission {
                assignment: "W1.T1".into(),
                outcome: "done".into(),
                checks: BTreeMap::from([("chk".into(), 0)]),
                delivered: BTreeMap::from([("a.txt".into(), "created".into())]),
                predicates: BTreeMap::new(),
                unchanged: BTreeMap::new(),
            },
            Some(wt1.to_str().unwrap()),
        )
        .unwrap();
        assert!(matches!(sub1, SubmitResponse::Accepted(_)));

        let set1 = settle(
            &ctx,
            "W1.T1",
            Receipt {
                assignment: "W1.T1".into(),
                native_id: "n1".into(),
                child_id: "c1".into(),
                settled: true,
                pending: 0,
                permit: permit1,
                route: "modelrelay/developer".into(),
                hash: skill_hash.clone(),
                events: vec!["HASH".into(), "READY".into(), "WORK".into(), "DONE".into()],
            },
            None,
            false,
            false,
        )
        .unwrap();
        assert!(set1.ok, "T1 settle failed: {:?}", set1.findings);
        assert_eq!(fs::read_to_string(repo.join("a.txt")).unwrap(), "from t1\n");

        // 4. T2 (same Wave 1!) MUST submit and settle cleanly without false worktree_sync_required!
        let sub2 = submit(
            &ctx,
            "W1.T2",
            Submission {
                assignment: "W1.T2".into(),
                outcome: "done".into(),
                checks: BTreeMap::from([("chk".into(), 0)]),
                delivered: BTreeMap::from([("b.txt".into(), "created".into())]),
                predicates: BTreeMap::new(),
                unchanged: BTreeMap::new(),
            },
            Some(wt2.to_str().unwrap()),
        )
        .unwrap();
        assert!(matches!(sub2, SubmitResponse::Accepted(_)));

        let set2 = settle(
            &ctx,
            "W1.T2",
            Receipt {
                assignment: "W1.T2".into(),
                native_id: "n2".into(),
                child_id: "c2".into(),
                settled: true,
                pending: 0,
                permit: permit2,
                route: "modelrelay/developer".into(),
                hash: skill_hash.clone(),
                events: vec!["HASH".into(), "READY".into(), "WORK".into(), "DONE".into()],
            },
            None,
            false,
            false,
        )
        .unwrap();
        assert!(set2.ok, "T2 settle failed: {:?}", set2.findings);
        assert_eq!(fs::read_to_string(repo.join("b.txt")).unwrap(), "from t2\n");

        // 5. Wave 2 (T3 under explicit worktree isolation): MUST require sync_worktree,
        //    and sync_worktree copies both a.txt & b.txt into wt3!
        let wave2 = activate_wave(
            &ctx,
            "W1",
            ActivateOpts {
                slots: None,
                permit_dir: None,
                brief_file: false,
                skill_hash: Some(&skill_hash),
                isolation: Some("worktree"),
                route: None,
                coordinator: false,
                caller_role: None,
            },
        )
        .unwrap();
        assert_eq!(wave2.wave_size, 1);
        assert!(wave2.assignments[0].dispatch.sync_worktree_required);
        let permit3 = wave2.assignments[0].permit.clone().unwrap();

        let synced = sync_worktree(&ctx, "W1.T3", Some(wt3.to_str().unwrap())).unwrap();
        assert!(synced.ok);
        assert_eq!(fs::read_to_string(wt3.join("a.txt")).unwrap(), "from t1\n");
        assert_eq!(fs::read_to_string(wt3.join("b.txt")).unwrap(), "from t2\n");

        fs::write(wt3.join("c.txt"), "combined\n").unwrap();
        let sub3 = submit(
            &ctx,
            "W1.T3",
            Submission {
                assignment: "W1.T3".into(),
                outcome: "done".into(),
                checks: BTreeMap::from([("chk".into(), 0)]),
                delivered: BTreeMap::from([("c.txt".into(), "created".into())]),
                predicates: BTreeMap::new(),
                unchanged: BTreeMap::new(),
            },
            Some(wt3.to_str().unwrap()),
        )
        .unwrap();
        assert!(matches!(sub3, SubmitResponse::Accepted(_)));

        let set3 = settle(
            &ctx,
            "W1.T3",
            Receipt {
                assignment: "W1.T3".into(),
                native_id: "n3".into(),
                child_id: "c3".into(),
                settled: true,
                pending: 0,
                permit: permit3,
                route: "modelrelay/developer".into(),
                hash: skill_hash,
                events: vec!["HASH".into(), "READY".into(), "WORK".into(), "DONE".into()],
            },
            None,
            false,
            false,
        )
        .unwrap();
        assert!(set3.ok, "T3 settle failed: {:?}", set3.findings);
        assert_eq!(
            fs::read_to_string(repo.join("c.txt")).unwrap(),
            "combined\n"
        );

        drop(server);
        for wt in [&wt1, &wt2, &wt3] {
            let _ = Command::new("git")
                .current_dir(&repo)
                .args(["worktree", "remove", "--force", wt.to_str().unwrap()])
                .status();
        }
        let _ = fs::remove_dir_all(&base_dir);
    }

    #[test]
    fn chained_create_then_modify_without_needs_transitive_deps_and_review_blocker_hint() {
        let _env_guard = crate::store::TEST_ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let base_dir = std::env::temp_dir().join(format!(
            "mr-mcp-chain-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let repo = base_dir.join("repo");
        fs::create_dir_all(&repo).unwrap();
        let git = |args: &[&str]| {
            let st = Command::new("git")
                .current_dir(&repo)
                .args(args)
                .status()
                .unwrap();
            assert!(st.success(), "git {args:?} failed");
        };
        git(&["init", "-q"]);
        git(&["config", "user.email", "test@example.com"]);
        git(&["config", "user.name", "Test"]);
        fs::write(repo.join("base.txt"), "v0\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "init"]);
        let head = String::from_utf8(
            Command::new("git")
                .current_dir(&repo)
                .args(["rev-parse", "HEAD"])
                .output()
                .unwrap()
                .stdout,
        )
        .unwrap()
        .trim()
        .to_owned();

        let mk_ops = |id: &str, ops: Vec<(&str, &str)>, deps: Vec<(&str, &str)>| Task {
            read_only: false,
            id: id.into(),
            objective: format!("task {id}"),
            estimate: 600,
            attempts: 1,
            dependencies: deps
                .into_iter()
                .map(|(d, k)| (d.into(), k.into()))
                .collect(),
            operations: ops
                .into_iter()
                .map(|(op, path)| crate::scope::Grant {
                    op: op.into(),
                    path: path.into(),
                    predicate: None,
                })
                .collect(),
            workspaces: vec![],
            needs: vec![],
            checks: vec!["chk".into()],
            deliverables: vec!["done".into()],
            facts: vec![],
            milestones: vec![],
            preview_paths: vec![],
            route_override: None,
        };

        let ctx = Context::new(repo.clone(), None);

        // 1. T2 declaring `create` on a file already created by T1 (even with `needs: []`) is rejected with actionable detail.
        let bad_plan = Plan {
            schema: SCHEMA,
            batch: "C1".into(),
            baseline: head.clone(),
            protected: vec![],
            tasks: vec![
                mk_ops("T1", vec![("create", "new.txt")], vec![]),
                mk_ops("T2", vec![("create", "new.txt")], vec![("T1", "completed")]),
            ],
        };
        let bad_err = plan(&ctx, bad_plan, true, false).err().unwrap();
        assert_eq!(bad_err.code, "operation");
        assert!(
            bad_err
                .detail
                .as_deref()
                .unwrap_or("")
                .contains("use 'modify'"),
            "expected actionable detail, got: {:?}",
            bad_err.detail
        );

        // 2. T1 creates new.txt (needs: []) + modifies base.txt; T2 depends on T1 & modifies new.txt;
        //    T3 depends ONLY on T2 (transitively on T1!) & modifies base.txt + new.txt.
        let good_plan = Plan {
            schema: SCHEMA,
            batch: "C1".into(),
            baseline: head,
            protected: vec![],
            tasks: vec![
                mk_ops(
                    "T1",
                    vec![("create", "new.txt"), ("modify", "base.txt")],
                    vec![],
                ),
                mk_ops("T2", vec![("modify", "new.txt")], vec![("T1", "completed")]),
                mk_ops(
                    "T3",
                    vec![("modify", "base.txt"), ("modify", "new.txt")],
                    vec![("T2", "completed")],
                ),
            ],
        };
        plan(&ctx, good_plan.clone(), true, false).unwrap();
        plan(&ctx, good_plan, false, false).unwrap();

        let skill_hash = "0".repeat(64);
        let permit_dir = base_dir.join("permits");
        fs::create_dir_all(&permit_dir).unwrap();
        let w1 = activate_wave(
            &ctx,
            "C1",
            ActivateOpts {
                slots: Some(1),
                permit_dir: Some(&permit_dir),
                brief_file: true,
                skill_hash: Some(&skill_hash),
                isolation: Some("shared"),
                route: None,
                coordinator: false,
                caller_role: None,
            },
        )
        .unwrap();
        let pf1 = w1.assignments[0].permit_file.clone().unwrap();
        let bf1 = w1.assignments[0].brief_file.clone().unwrap();
        assert_eq!(
            fs::read_to_string(&bf1).unwrap(),
            w1.assignments[0].dispatch.brief
        );
        let p1 = fs::read_to_string(&pf1).unwrap();

        // T1 actually creates new.txt and modifies base.txt.
        fs::write(repo.join("new.txt"), "v1\n").unwrap();
        fs::write(repo.join("base.txt"), "v1\n").unwrap();
        let sub1 = submit(
            &ctx,
            "C1.T1",
            Submission {
                assignment: "C1.T1".into(),
                outcome: "t1 done".into(),
                checks: BTreeMap::from([("chk".into(), 0)]),
                delivered: BTreeMap::from([("done".into(), "ok".into())]),
                predicates: BTreeMap::new(),
                unchanged: BTreeMap::new(),
            },
            None,
        )
        .unwrap();
        assert!(matches!(sub1, SubmitResponse::Accepted(_)));
        let set1 = settle(
            &ctx,
            "C1.T1",
            Receipt {
                assignment: "C1.T1".into(),
                native_id: "n1".into(),
                child_id: "c1".into(),
                settled: true,
                pending: 0,
                permit: p1,
                route: "modelrelay/developer".into(),
                hash: skill_hash.clone(),
                events: vec!["HASH".into(), "READY".into(), "WORK".into(), "DONE".into()],
            },
            Some(pf1.as_str()),
            false,
            false,
        )
        .unwrap();
        assert!(set1.ok);
        assert!(
            !Path::new(&pf1).exists(),
            "permit file should be deleted on settle"
        );
        assert!(
            !Path::new(&bf1).exists(),
            "brief file should be deleted on settle"
        );

        // 3. Before calling block, mr_review explains why canAcceptSettled is false.
        let rev = review(&ctx, Some("C1"), None, None, false).unwrap();
        let ss = rev.settled_summary.expect("settled summary");
        assert!(!ss.can_accept_settled);
        assert!(
            ss.accept_settled_blocker
                .unwrap_or("")
                .contains("mr_close(action: 'block')"),
            "unexpected blocker: {:?}",
            ss.accept_settled_blocker
        );

        // 4. T2 activates cleanly against the file T1 created (no `"operation"` mismatch!).
        let w2 = activate_wave(
            &ctx,
            "C1",
            ActivateOpts {
                slots: Some(1),
                permit_dir: None,
                brief_file: false,
                skill_hash: Some(&skill_hash),
                isolation: Some("shared"),
                route: None,
                coordinator: false,
                caller_role: None,
            },
        )
        .unwrap();
        assert_eq!(w2.assignments[0].assignment, "C1.T2");

        let _ = fs::remove_dir_all(&base_dir);
    }

    #[test]
    fn project_settings_approval_flow_auto_merge_coordinator_guard_and_direct_abandon() {
        let _env_guard = crate::store::TEST_ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base_dir = std::env::temp_dir().join(format!(
            "mr-projsettings-coord-{}-{stamp}",
            std::process::id()
        ));
        let repo = base_dir.join("repo");
        let agent_home = base_dir.join("agent-home");
        fs::create_dir_all(&repo).unwrap();
        fs::create_dir_all(&agent_home).unwrap();
        let prev_home = std::env::var_os("MODELRELAY_AGENT_HOME");
        // Safety: serialized by `TEST_ENV_LOCK`.
        unsafe { std::env::set_var("MODELRELAY_AGENT_HOME", &agent_home) };

        let git = |dir: &Path, args: &[&str]| {
            let out = std::process::Command::new("git")
                .current_dir(dir)
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "git {args:?} failed");
        };

        git(&repo, &["init", "-q"]);
        fs::write(repo.join(".gitignore"), "build/\noriginal/\n").unwrap();
        fs::write(repo.join("a.txt"), "a0\n").unwrap();
        fs::write(repo.join("b.txt"), "b0\n").unwrap();
        fs::create_dir_all(repo.join("build")).unwrap();
        fs::create_dir_all(repo.join("original")).unwrap();
        fs::write(repo.join("original/rom.dat"), b"rom").unwrap();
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

        let ctx = Context {
            project: repo.clone(),
            relay_url: "http://127.0.0.1:1".into(),
            exe_dir: Some(base_dir.join("install")),
        };
        fs::create_dir_all(ctx.exe_dir.as_ref().unwrap()).unwrap();

        // 1. Propose + apply repo project settings with trailing slashes and role-scoped workspace.
        let mut cfg = ProjectSettings::default();
        cfg.scope.protected.push("original/".into());
        cfg.scope
            .workspaces
            .push(crate::project_settings::WorkspaceRule {
                path: "build/".into(),
                kind: "generated".into(),
                ops: vec!["create".into(), "modify".into()],
                roles: vec!["developer".into()],
            });
        let prop = propose_project_settings(&ctx, SettingsScope::Repo, cfg.clone()).unwrap();
        assert_eq!(prop.next, "request_user_approval");
        assert!(prop.plan.changed);

        // Refuses apply without explicit user_approved: true.
        assert!(
            apply_project_settings(
                &ctx,
                SettingsScope::Repo,
                cfg.clone(),
                &prop.plan.proposal_hash,
                false,
                "user approved"
            )
            .is_err()
        );

        let applied = apply_project_settings(
            &ctx,
            SettingsScope::Repo,
            cfg.clone(),
            &prop.plan.proposal_hash,
            true,
            "add default protected original and build workspace",
        )
        .unwrap();
        assert!(applied.applied.changed);
        git(&repo, &["add", ".modelrelay/project.json"]);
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
                "add modelrelay project settings",
            ],
        );
        let head = git_in(&repo, &["rev-parse", "HEAD"])
            .unwrap()
            .trim()
            .to_owned();

        // 2. mr_status exposes projectSettings automatically.
        let st = status(&ctx, None, None, None).unwrap();
        match st {
            StatusResponse::Empty(e) => {
                let ps = e.project_settings.expect("projectSettings present");
                assert!(ps.repo_present);
                assert_eq!(ps.effective.scope.protected, vec!["original"]);
                assert_eq!(ps.effective.scope.workspaces.len(), 1);
            }
            _ => panic!("expected empty status"),
        }

        // 3. Multi-task plan inherits protected + build workspace automatically and returns
        //    next == "delegate_coordinator" (NOT "activate-next").
        let make_t = |id: &str, path: &str, deps: Vec<(String, String)>| Task {
            read_only: false,
            id: id.into(),
            objective: format!("update {path}"),
            operations: vec![crate::scope::Grant {
                path: path.into(),
                op: "modify".into(),
                predicate: None,
            }],
            needs: vec![],
            checks: vec!["unit".into()],
            deliverables: vec!["done".into()],
            dependencies: deps,
            workspaces: vec![], // intentionally empty — inherited from .modelrelay/project.json!
            estimate: 10,
            attempts: 1,
            facts: vec![],
            milestones: vec![],
            preview_paths: vec![],
            route_override: None,
        };
        let p = Plan {
            schema: SCHEMA,
            batch: "PS1".into(),
            baseline: head.clone(),
            protected: vec![], // intentionally empty — inherited from .modelrelay/project.json!
            tasks: vec![
                make_t("T1", "a.txt", vec![]),
                make_t("T2", "b.txt", vec![("T1".into(), "completed".into())]),
            ],
        };
        let frozen = match plan(&ctx, p, false, false).unwrap() {
            PlanResponse::Frozen(f) => f,
            _ => panic!("expected frozen response"),
        };
        assert_eq!(frozen.workflow.mode, "coordinated");
        assert_eq!(frozen.summary.next, "delegate_coordinator");
        let applied_ps = frozen
            .applied_project_settings
            .expect("applied project settings summary");
        assert_eq!(applied_ps.protected_added, vec!["original"]);
        assert_eq!(applied_ps.workspaces_added, 2);

        // 4. Structural Coordinator guard: Architect role is refused on coordinated batch.
        let skill_hash = "b".repeat(64);
        let arch_err = match activate_wave(
            &ctx,
            "PS1",
            ActivateOpts {
                slots: Some(1),
                permit_dir: None,
                brief_file: false,
                skill_hash: Some(&skill_hash),
                isolation: Some("shared"),
                route: None,
                coordinator: false,
                caller_role: Some(RoleScope::Architect),
            },
        ) {
            Err(e) => e,
            Ok(_) => panic!("expected coordinator_required error"),
        };
        assert_eq!(arch_err.code, "coordinator_required");

        // Coordinator role succeeds, and build/ churn is accepted thanks to inherited workspace!
        let wave = activate_wave(
            &ctx,
            "PS1",
            ActivateOpts {
                slots: Some(1),
                permit_dir: None,
                brief_file: false,
                skill_hash: Some(&skill_hash),
                isolation: Some("shared"),
                route: None,
                coordinator: true,
                caller_role: Some(RoleScope::Coordinator),
            },
        )
        .unwrap();
        assert_eq!(wave.assignments[0].assignment, "PS1.T1");
        fs::write(repo.join("a.txt"), "a1\n").unwrap();
        fs::write(repo.join("build/out.obj"), "compiled\n").unwrap();
        let sub = submit(
            &ctx,
            "PS1.T1",
            Submission {
                assignment: "PS1.T1".into(),
                outcome: "updated a.txt".into(),
                checks: BTreeMap::from([("unit".into(), 0)]),
                delivered: BTreeMap::from([("done".into(), "ok".into())]),
                predicates: BTreeMap::new(),
                unchanged: BTreeMap::new(),
            },
            None,
        )
        .unwrap();
        assert!(matches!(sub, SubmitResponse::Accepted(_)));

        // Direct abandon from "submitted" state (without calling block first) succeeds and marks abandoned!
        let closed = close(
            &ctx,
            CloseAction::Abandon,
            "PS1",
            Some(Approval {
                batch: "PS1".into(),
                native_settled: true,
                pending: 0,
                scope_reviewed: false,
                checks_passed: false,
                reason: "user stop".into(),
            }),
            None,
        )
        .unwrap();
        assert_eq!(closed.summary.state, "abandoned");

        match prev_home {
            Some(v) => unsafe { std::env::set_var("MODELRELAY_AGENT_HOME", v) },
            None => unsafe { std::env::remove_var("MODELRELAY_AGENT_HOME") },
        }
        let _ = fs::remove_dir_all(&base_dir);
    }
}
