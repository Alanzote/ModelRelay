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

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub schema: String,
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
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub v31: bool,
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
}

impl State {
    pub fn assignment(&self, i: usize) -> String {
        format!("{}.{}", self.plan.batch, self.plan.tasks[i].id)
    }

    pub fn active(&self) -> impl Iterator<Item = usize> + '_ {
        (self.cursor..self.records.len()).filter(|&i| self.records[i].settled_at.is_none())
    }

    pub fn skill(&self, i: usize) -> &str {
        &self.records[i].skill_hash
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

    // Plans are topologically ordered and every assignment uses the fixed Developer route.
    pub fn eligible(&self, slots: usize) -> bool {
        let Some(next) = self.plan.tasks.get(self.records.len()) else {
            return false;
        };
        !self.closed
            && !self.blocked
            && self.active().count() < slots
            && self.active().all(|i| {
                self.records[i].allow_pair && (next.read_only || self.plan.tasks[i].read_only)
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

pub fn inspect(
    s: &State,
    i: usize,
    files: &Snapshot,
    changes: &[Delta],
    sub: &Submission,
) -> Vec<Finding> {
    let mut f = vec![];
    let t = &s.plan.tasks[i];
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

pub fn receipt_findings(s: &State, i: usize, r: &Receipt, now: u64) -> Vec<Finding> {
    let mut f = vec![];
    let a = s.records[i].activated;
    if r.hash != s.skill(i) {
        f.push(finding("skill_hash"))
    }
    if r.route != "modelrelay/developer" || r.events != ["HASH", "READY", "WORK", "DONE"] {
        f.push(finding("receipt"))
    }
    if r.child_id.trim() == r.native_id.trim()
        || r.child_id.starts_with("ses_")
        || r.native_id.starts_with("ses_")
        || r.child_id.trim().is_empty()
        || r.native_id.trim().is_empty()
        || s.records
            .iter()
            .filter_map(|v| v.receipt.as_ref())
            .any(|v| {
                [&v.native_id, &v.child_id]
                    .iter()
                    .any(|id| **id == r.native_id || **id == r.child_id)
            })
    {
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
        };
        let mut s = State {
            plan: Plan {
                schema: SCHEMA.into(),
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
        };
        s.records.push(Record {
            v31: false,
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
    fn v32_finding_and_record_roundtrip_preserves_checksum_bytes() {
        let raw_finding = r#"{"code":"estimate_exceeded","seconds":1799,"severity":"info"}"#;
        let parsed: Finding = serde_json::from_str(raw_finding).unwrap();
        assert_eq!(serde_json::to_string(&parsed).unwrap(), raw_finding);

        let raw_record = r#"{"v31":true,"skill_hash":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","activated":1,"permit_digest":"d","submitted_at":null,"settled_at":null,"progress":[],"submitted":null,"seal":null,"before":{},"after":{},"receipt":null,"changes":[],"findings":[{"code":"estimate_exceeded","seconds":1799,"severity":"info"}],"approved":{},"scratch":""}"#;
        let rec: Record = serde_json::from_str(raw_record).unwrap();
        assert!(rec.v31);
        assert_eq!(serde_json::to_string(&rec).unwrap(), raw_record);
    }
}
