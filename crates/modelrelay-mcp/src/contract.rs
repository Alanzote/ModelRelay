use crate::{
    preview,
    scope::{Delta, Grant, Snapshot, Workspace},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

fn estimate() -> u32 {
    30
}
fn once() -> u32 {
    1
}

/// Optional user-authorized cloud-assist route override on a single Developer or Research task.
/// Local-first by default: Coordinators remain local and overrides preserve full MCP verification.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RouteOverride {
    pub provider: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub options: BTreeMap<String, serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl RouteOverride {
    pub fn canonical_route(&self) -> String {
        format!("{}/{}", self.provider, self.model)
    }
}

pub fn validate_override(ov: &RouteOverride) -> std::result::Result<(), &'static str> {
    let valid_provider = (1..=64).contains(&ov.provider.len())
        && ov
            .provider
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
    if !valid_provider {
        return Err("override.provider must be 1..=64 safe ASCII characters");
    }
    let valid_model = (1..=128).contains(&ov.model.len())
        && ov
            .model
            .bytes()
            .all(|b| b.is_ascii_graphic() && !matches!(b, b'\\' | b'"'));
    if !valid_model {
        return Err("override.model must be 1..=128 non-whitespace ASCII characters");
    }
    if ov.options.len() > 16 {
        return Err("override.options cannot exceed 16 keys");
    }
    for key in ov.options.keys() {
        if !(1..=64).contains(&key.len())
            || !key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        {
            return Err("override.options contains an invalid key");
        }
    }
    if serde_json::to_vec(&ov.options).is_ok_and(|b| b.len() > 4096) {
        return Err("override.options exceeds 4096-byte bound");
    }
    if let Some(ref reason) = ov.reason {
        let trimmed = reason.trim();
        if trimmed.is_empty()
            || trimmed.len() > 240
            || !trimmed.bytes().all(|b| (0x20..=0x7e).contains(&b))
        {
            return Err("override.reason must be 1..=240 printable ASCII characters");
        }
    }
    Ok(())
}

/// Immutable Architect-authorized audit record approving omitted file `operations` (`Grant`)
/// and/or `generated`/`research` workspaces without mutating the frozen `Plan`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ScopeAmendment {
    pub plan_hash: String,
    pub batch: String,
    pub task_id: String,
    pub revision: u32,
    pub timestamp: u64,
    pub reason: String,
    pub findings: Vec<Finding>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub grants: Vec<Grant>,
    pub workspaces: Vec<Workspace>,
    pub paths: Vec<String>,
    pub operations: Vec<String>,
    pub file_hashes: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    pub revalidation_outcome: String,
}

/// Immutable audit record for a pre-`READY` child failure replaced by the Coordinator.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct FailedAttempt {
    pub attempt: u32,
    pub native_id: String,
    pub child_id: String,
    pub permit_digest: String,
    pub events: Vec<String>,
    pub reason: String,
    pub timestamp: u64,
    pub revoked_at: u64,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub schema: u32,
    pub batch: String,
    pub baseline: String,
    pub protected: Vec<String>,
    pub tasks: Vec<Task>,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Task {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub read_only: bool,
    pub id: String,
    pub objective: String,
    pub operations: Vec<Grant>,
    pub needs: Vec<String>,
    pub checks: Vec<String>,
    pub deliverables: Vec<String>,
    pub dependencies: Vec<(String, String)>,
    #[serde(default)]
    pub workspaces: Vec<Workspace>,
    #[serde(default = "estimate", rename = "estimateMinutes")]
    pub estimate: u32,
    #[serde(default = "once")]
    pub attempts: u32,
    #[serde(default)]
    pub facts: Vec<String>,
    #[serde(default)]
    pub milestones: Vec<String>,
    #[serde(default)]
    pub preview_paths: Vec<String>,
    #[serde(default, rename = "override", skip_serializing_if = "Option::is_none")]
    pub route_override: Option<RouteOverride>,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Submission {
    pub assignment: String,
    pub outcome: String,
    pub checks: BTreeMap<String, i32>,
    pub delivered: BTreeMap<String, String>,
    #[serde(default)]
    pub predicates: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub unchanged: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Receipt {
    pub assignment: String,
    pub native_id: String,
    pub child_id: String,
    pub settled: bool,
    pub pending: u32,
    #[serde(default, skip_serializing)]
    pub permit: String,
    pub route: String,
    pub hash: String,
    pub events: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Approval {
    pub batch: String,
    pub native_settled: bool,
    pub pending: u32,
    pub scope_reviewed: bool,
    pub checks_passed: bool,
    pub reason: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub op: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<u64>,
    pub severity: String,
}

impl Finding {
    pub fn error(code: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            severity: "error".into(),
            path: None,
            op: None,
            name: None,
            reason: None,
            seconds: None,
        }
    }

    pub fn critical(code: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            severity: "critical".into(),
            path: None,
            op: None,
            name: None,
            reason: None,
            seconds: None,
        }
    }

    pub fn critical_path(
        code: impl Into<String>,
        path: impl Into<String>,
        op: Option<String>,
    ) -> Self {
        Self {
            code: code.into(),
            severity: "critical".into(),
            path: Some(path.into()),
            op,
            name: None,
            reason: None,
            seconds: None,
        }
    }

    pub fn error_path(code: impl Into<String>, path: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            severity: "error".into(),
            path: Some(path.into()),
            op: None,
            name: None,
            reason: None,
            seconds: None,
        }
    }

    pub fn error_path_op(
        code: impl Into<String>,
        path: impl Into<String>,
        op: impl Into<String>,
        reason: impl Into<String>,
    ) -> Self {
        Self {
            code: code.into(),
            severity: "error".into(),
            path: Some(path.into()),
            op: Some(op.into()),
            name: None,
            reason: Some(reason.into()),
            seconds: None,
        }
    }

    pub fn error_name(code: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            severity: "error".into(),
            path: None,
            op: None,
            name: Some(name.into()),
            reason: None,
            seconds: None,
        }
    }

    pub fn error_reason(code: impl Into<String>, reason: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            severity: "error".into(),
            path: None,
            op: None,
            name: None,
            reason: Some(reason.into()),
            seconds: None,
        }
    }

    pub fn info_unchanged(path: impl Into<String>, reason: impl Into<String>) -> Self {
        Self {
            code: "unchanged_claimed".into(),
            severity: "info".into(),
            path: Some(path.into()),
            op: None,
            name: None,
            reason: Some(reason.into()),
            seconds: None,
        }
    }

    pub fn info_overrun(seconds: u64) -> Self {
        Self {
            code: "estimate_exceeded".into(),
            severity: "info".into(),
            path: None,
            op: None,
            name: None,
            reason: None,
            seconds: Some(seconds),
        }
    }

    pub fn is_info(&self) -> bool {
        self.severity == "info"
    }

    pub fn is_critical(&self) -> bool {
        self.severity == "critical"
    }
}

#[derive(Serialize, Deserialize)]
pub struct Record {
    pub skill_hash: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_pair: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reader_seal: Option<String>,
    pub activated: u64,
    pub permit_digest: String,
    pub submitted_at: Option<u64>,
    pub settled_at: Option<u64>,
    pub progress: Vec<(String, u64)>,
    pub submitted: Option<Submission>,
    pub seal: Option<String>,
    pub before: preview::Images,
    pub after: preview::Images,
    pub receipt: Option<Receipt>,
    pub changes: Vec<Delta>,
    pub findings: Vec<Finding>,
    pub approved: BTreeMap<String, Approval>,
    pub scratch: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_submission: Option<Submission>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_submitted_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed_attempts: Vec<FailedAttempt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isolation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree_base: Option<Snapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree_main_base: Option<Snapshot>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub worktree_sync_required: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub worktree_synced: bool,
}

impl Record {
    pub fn is_worktree(&self) -> bool {
        self.isolation.as_deref() == Some("worktree")
    }
}

#[derive(Serialize, Deserialize)]
pub struct State {
    pub plan: Plan,
    pub binding: String,
    pub started: u64,
    pub cursor: usize,
    pub records: Vec<Record>,
    pub base: Snapshot,
    pub blocked: bool,
    pub closed: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub partial_acceptance: bool,
    pub acceptance: Option<Approval>,
    pub head: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_base: Option<Snapshot>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub amendments: Vec<ScopeAmendment>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub prefer_direct: bool,
}

impl State {
    /// True when this multi-task batch uses Coordinator-managed workflow (not single-task or `prefer_direct`).
    pub fn is_coordinated(&self) -> bool {
        self.plan.tasks.len() > 1 && !self.prefer_direct
    }
    pub fn assignment(&self, i: usize) -> String {
        format!("{}.{}", self.plan.batch, self.plan.tasks[i].id)
    }

    pub fn active(&self) -> impl Iterator<Item = usize> + '_ {
        (self.cursor..self.records.len()).filter(|&i| self.records[i].settled_at.is_none())
    }

    pub fn skill(&self, i: usize) -> &str {
        &self.records[i].skill_hash
    }

    pub fn expected_route(&self, i: usize) -> String {
        self.plan.tasks[i]
            .route_override
            .as_ref()
            .map(RouteOverride::canonical_route)
            .unwrap_or_else(|| "modelrelay/developer".to_owned())
    }

    pub fn identity_used(&self, native_id: &str, child_id: &str) -> bool {
        self.records.iter().any(|rec| {
            let in_receipt = rec.receipt.as_ref().is_some_and(|v| {
                [&v.native_id, &v.child_id]
                    .iter()
                    .any(|id| **id == native_id || **id == child_id)
            });
            let in_failed = rec.failed_attempts.iter().any(|fa| {
                [&fa.native_id, &fa.child_id]
                    .iter()
                    .any(|id| **id == native_id || **id == child_id)
            });
            in_receipt || in_failed
        })
    }

    pub fn assignment_phase(&self, i: usize) -> &'static str {
        let r = &self.records[i];
        if r.settled_at.is_some() {
            "verified"
        } else if r.submitted.is_some() {
            "submitted"
        } else {
            "active"
        }
    }

    // Plans are topologically ordered. Cloud-override tasks consume 0 local GPU slots.
    pub fn eligible(&self, slots: usize) -> bool {
        self.eligible_for(slots, false)
    }

    /// Check whether the next unactivated task can join the current wave.
    /// Under `allow_worktree`, up to 2 disjoint writers may execute concurrently when every
    /// active writer uses worktree isolation (`maxConcurrentWriters = 2`); under `shared`,
    /// `maxConcurrentWriters = 1` is enforced strictly.
    pub fn eligible_for(&self, local_slots: usize, allow_worktree: bool) -> bool {
        let Some(next) = self.plan.tasks.get(self.records.len()) else {
            return false;
        };
        let active_count = self.active().count();
        let active_local = self
            .active()
            .filter(|&i| self.plan.tasks[i].route_override.is_none())
            .count();
        let next_local = usize::from(next.route_override.is_none());
        !self.closed
            && !self.blocked
            && active_count < 2
            && (next_local == 0 || active_local + next_local <= local_slots)
            && self.active().all(|i| {
                if !self.records[i].allow_pair {
                    return false;
                }
                let active_task = &self.plan.tasks[i];
                if next.read_only || active_task.read_only {
                    return true;
                }
                allow_worktree
                    && self.records[i].is_worktree()
                    && crate::scope::tasks_disjoint(active_task, next)
            })
            && next.dependencies.iter().all(|(id, kind)| {
                let Some(i) = self.plan.tasks.iter().position(|t| t.id == *id) else {
                    return false;
                };
                self.records.get(i).is_some_and(|r| {
                    r.settled_at.is_some()
                        && (matches!(kind.as_str(), "completed" | "verified")
                            || r.approved.contains_key(&next.id))
                })
            })
    }

    pub fn phase(&self) -> &'static str {
        if self.closed {
            return if self.partial_acceptance {
                "partially_accepted"
            } else if self.blocked {
                "abandoned"
            } else {
                "accepted"
            };
        }
        if self.blocked {
            return "blocked";
        }
        if self.cursor == self.plan.tasks.len() {
            return "verified";
        }
        match self.records.get(self.cursor) {
            Some(r) if r.submitted.is_some() => "submitted",
            Some(_) => "active",
            None if self.pending().is_empty() => "eligible",
            _ => "review_required",
        }
    }

    pub fn pending(&self) -> Vec<&str> {
        let mut result = vec![];
        if let Some(t) = self.plan.tasks.get(self.cursor) {
            for (id, kind) in &t.dependencies {
                let i = self.plan.tasks.iter().position(|t| t.id == *id).unwrap();
                if matches!(kind.as_str(), "accepted" | "decision" | "committed")
                    && !self.records[i].approved.contains_key(&t.id)
                {
                    result.push(id.as_str());
                }
            }
        }
        result
    }
}

pub fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}

pub fn is_hex64(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn finding(code: &str) -> Finding {
    Finding::error(code)
}

/// Classify an out-of-scope or protected delta.
/// `protected` touches, `readOnly` drift, symlinks, and any `modify`/`delete` of
/// pre-existing files remain hard `critical` findings (blocking the batch).
/// A regular non-protected, non-symlink stray `create` on a writer task (such as
/// `__pycache__/*.pyc`) is a recoverable `error` at submission/progress time:
/// submission is still rejected until the stray file is deleted, without permanently
/// bricking the batch.
pub fn scope_finding(t: &Task, files: &Snapshot, c: &Delta) -> Option<Finding> {
    if !matches!(c.class.as_str(), "unexpected" | "protected") {
        return None;
    }
    let is_link = files.get(&c.path).is_some_and(crate::scope::Entry::is_link);
    if c.class == "unexpected" && c.op == "create" && !t.read_only && !is_link {
        Some(Finding::error_path_op(
            c.class.clone(),
            c.path.clone(),
            c.op.clone(),
            "remove stray created file and resubmit",
        ))
    } else {
        Some(Finding::critical_path(
            c.class.clone(),
            c.path.clone(),
            Some(c.op.clone()),
        ))
    }
}

pub fn inspect_task(
    t: &Task,
    files: &Snapshot,
    changes: &[Delta],
    sub: &Submission,
) -> Vec<Finding> {
    let mut f = vec![];
    if sub.outcome.trim().is_empty() {
        f.push(finding("outcome"))
    }
    for c in changes {
        if let Some(sf) = scope_finding(t, files, c) {
            f.push(sf);
        }
        if let Some(p) = t
            .operations
            .iter()
            .find(|g| g.path == c.path)
            .and_then(|g| g.predicate.as_ref())
            && sub.predicates.get(p).is_none_or(|s| s.trim().is_empty())
        {
            f.push(Finding::error_path("predicate", c.path.clone()))
        }
    }
    for (path, reason) in &sub.unchanged {
        if reason.trim().is_empty() {
            f.push(Finding::error_path("unchanged_reason", path.clone()));
        } else if !t.operations.iter().any(|g| g.path == *path) {
            f.push(Finding::error_path("unchanged_outside_scope", path.clone()));
        } else if changes.iter().any(|c| c.path == *path) {
            f.push(Finding::error_path(
                "changed_but_claimed_unchanged",
                path.clone(),
            ));
        } else {
            f.push(Finding::info_unchanged(path.clone(), reason.trim()));
        }
    }
    for p in &t.needs {
        if !changes
            .iter()
            .any(|c| c.path == *p && c.class == "deliverable")
            && sub.unchanged.get(p).is_none_or(|r| r.trim().is_empty())
        {
            f.push(Finding::error_path("missing_change", p.clone()))
        }
    }
    for name in &t.checks {
        if sub.checks.get(name) != Some(&0) {
            f.push(Finding::error_name("check", name.clone()))
        }
    }
    for name in &t.deliverables {
        if sub.delivered.get(name).is_none_or(|v| v.trim().is_empty()) {
            f.push(Finding::error_name("deliverable", name.clone()))
        }
    }
    f
}

pub fn inspect(
    s: &State,
    i: usize,
    files: &Snapshot,
    changes: &[Delta],
    sub: &Submission,
) -> Vec<Finding> {
    let eff = crate::scope::effective_task(s, i);
    inspect_task(&eff, files, changes, sub)
}

pub fn valid_native_identity(s: &State, native_id: &str, child_id: &str) -> bool {
    let n = native_id.trim();
    let c = child_id.trim();
    !n.is_empty()
        && !c.is_empty()
        && n != c
        && !n.starts_with("ses_")
        && !c.starts_with("ses_")
        && !s.identity_used(native_id, child_id)
}

pub fn receipt_findings(s: &State, i: usize, r: &Receipt, now: u64) -> Vec<Finding> {
    let mut f = vec![];
    let a = s.records[i].activated;
    if r.hash != s.skill(i) {
        f.push(finding("skill_hash"))
    }
    let expected_route = s.expected_route(i);
    if r.route != expected_route {
        f.push(Finding::error_reason(
            "receipt",
            format!(
                "route '{}' does not match expected '{expected_route}'",
                r.route
            ),
        ));
    }
    if r.events != ["HASH", "READY", "WORK", "DONE"] {
        f.push(Finding::error_reason(
            "receipt",
            "events must be ['HASH','READY','WORK','DONE']",
        ));
    }
    if !valid_native_identity(s, &r.native_id, &r.child_id) {
        f.push(finding("native_identity"))
    }
    let Some(end) = s.records[i].submitted_at else {
        f.push(finding("missing_submission"));
        return f;
    };
    if end < a || end > now {
        f.push(finding("clock"))
    } else {
        let excess = (end - a).saturating_sub(u64::from(s.plan.tasks[i].estimate) * 60);
        if excess > 0 {
            f.push(Finding::info_overrun(excess))
        }
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::SCHEMA;

    #[test]
    fn overrun_advisory_receipt_still_mandatory() {
        let hash = "a".repeat(64);
        let t = Task {
            read_only: false,
            id: "T".into(),
            objective: "test".into(),
            operations: vec![],
            needs: vec![],
            checks: vec![],
            deliverables: vec![],
            dependencies: vec![],
            workspaces: vec![],
            estimate: 30,
            attempts: 1,
            facts: vec![],
            milestones: vec![],
            preview_paths: vec![],
            route_override: None,
        };
        let mut s = State {
            plan: Plan {
                schema: SCHEMA,
                batch: "B".into(),
                tasks: vec![t],
                baseline: String::new(),
                protected: vec![],
            },
            binding: String::new(),
            started: 1,
            cursor: 0,
            records: vec![],
            base: BTreeMap::new(),
            blocked: false,
            closed: false,
            partial_acceptance: false,
            acceptance: None,
            head: String::new(),
            head_base: None,
            amendments: vec![],
            prefer_direct: false,
        };
        s.records.push(Record {
            skill_hash: hash.clone(),
            allow_pair: false,
            reader_seal: None,
            activated: 2,
            permit_digest: "test".into(),
            submitted_at: Some(3400),
            settled_at: None,
            progress: vec![],
            submitted: None,
            seal: None,
            before: BTreeMap::new(),
            after: BTreeMap::new(),
            receipt: None,
            changes: vec![],
            findings: vec![],
            approved: BTreeMap::new(),
            scratch: String::new(),
            last_submission: None,
            last_submitted_at: None,
            failed_attempts: vec![],
            isolation: None,
            worktree_path: None,
            worktree_base: None,
            worktree_main_base: None,
            worktree_sync_required: false,
            worktree_synced: false,
        });
        let mut r = Receipt {
            assignment: "B.T".into(),
            native_id: "N".into(),
            child_id: "C".into(),
            settled: true,
            pending: 0,
            permit: String::new(),
            route: "modelrelay/developer".into(),
            hash,
            events: ["HASH", "READY", "WORK", "DONE"]
                .into_iter()
                .map(str::to_owned)
                .collect(),
        };
        let f = receipt_findings(&s, 0, &r, 9000);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].severity, "info");
        r.hash = "wrong".into();
        assert_eq!(receipt_findings(&s, 0, &r, 9000).len(), 2);
    }

    #[test]
    fn finding_and_record_roundtrip_preserves_checksum_bytes() {
        let raw_finding = r#"{"code":"estimate_exceeded","seconds":1799,"severity":"info"}"#;
        let parsed: Finding = serde_json::from_str(raw_finding).unwrap();
        assert_eq!(serde_json::to_string(&parsed).unwrap(), raw_finding);

        let raw_record = r#"{"skill_hash":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","activated":1,"permit_digest":"d","submitted_at":null,"settled_at":null,"progress":[],"submitted":null,"seal":null,"before":{},"after":{},"receipt":null,"changes":[],"findings":[{"code":"estimate_exceeded","seconds":1799,"severity":"info"}],"approved":{},"scratch":""}"#;
        let rec: Record = serde_json::from_str(raw_record).unwrap();
        assert_eq!(serde_json::to_string(&rec).unwrap(), raw_record);
    }

    #[test]
    fn scope_amendment_deserializes_legacy_json_and_roundtrips_grants() {
        let legacy = r#"{"planHash":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","batch":"B1","taskId":"T1","revision":1,"timestamp":10,"reason":"omitted workspace","findings":[],"workspaces":[{"path":"ignored-dir","kind":"generated","ops":["modify"]}],"paths":["ignored-dir/cache.bin"],"operations":["modify"],"fileHashes":{"ignored-dir/cache.bin":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"},"revalidationOutcome":"passed"}"#;
        let parsed: ScopeAmendment = serde_json::from_str(legacy).unwrap();
        assert!(parsed.grants.is_empty());
        assert_eq!(parsed.mode, None);
        assert_eq!(serde_json::to_string(&parsed).unwrap(), legacy);

        let with_grants = ScopeAmendment {
            grants: vec![Grant {
                path: "CMakeLists.txt".into(),
                op: "modify".into(),
                predicate: Some("register spin test".into()),
            }],
            mode: Some("resume".into()),
            revalidation_outcome: "resumed".into(),
            ..parsed
        };
        let encoded = serde_json::to_string(&with_grants).unwrap();
        let decoded: ScopeAmendment = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, with_grants);
    }
}
