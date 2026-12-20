use super::*;
fn estimate() -> u32 {
    30
}
fn once() -> u32 {
    1
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub schema: String,
    pub batch: String,
    pub baseline: String,
    pub protected: Vec<String>,
    pub tasks: Vec<Task>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Task {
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
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Submission {
    pub assignment: String,
    pub outcome: String,
    pub checks: BTreeMap<String, i32>,
    pub delivered: BTreeMap<String, String>,
    pub predicates: BTreeMap<String, String>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Receipt {
    pub assignment: String,
    pub native_id: String,
    pub child_id: String,
    pub settled: bool,
    pub pending: u32,
    pub dispatched: u64,
    pub finished: u64,
    pub route: String,
    pub hash: String,
    pub events: Vec<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Approval {
    pub batch: String,
    pub native_settled: bool,
    pub pending: u32,
    pub scope_reviewed: bool,
    pub checks_passed: bool,
    pub reason: String,
}
#[derive(Serialize, Deserialize)]
pub struct Record {
    pub activated: u64,
    pub progress: Vec<(String, u64)>,
    pub submitted: Option<Submission>,
    pub receipt: Option<Receipt>,
    pub changes: Vec<Delta>,
    pub findings: Vec<Value>,
    pub approved: Option<Approval>,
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
    pub acceptance: Option<Approval>,
    pub head: String,
}
impl State {
    pub fn assignment(&self, i: usize) -> String {
        format!("{}.{}", self.plan.batch, self.plan.tasks[i].id)
    }
    pub fn phase(&self) -> &'static str {
        if self.closed {
            return if self.blocked {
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
                    && self.records[i].approved.is_none()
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
pub fn finding(code: &str) -> Value {
    json!({"code":code,"severity":"error"})
}
pub fn inspect(s: &State, changes: &[Delta], sub: &Submission) -> Vec<Value> {
    let mut f = vec![];
    let t = &s.plan.tasks[s.cursor];
    if sub.outcome.trim().is_empty() {
        f.push(finding("outcome"))
    }
    for c in changes {
        if matches!(c.class.as_str(), "unexpected" | "protected") {
            f.push(json!({"code":c.class,"path":c.path,"op":c.op,"severity":"critical"}))
        }
        if let Some(p) = t
            .operations
            .iter()
            .find(|g| g.path == c.path)
            .and_then(|g| g.predicate.as_ref())
            && sub.predicates.get(p).is_none_or(|s| s.trim().is_empty())
        {
            f.push(json!({"code":"predicate","path":c.path,"severity":"error"}))
        }
    }
    for p in &t.needs {
        if !changes
            .iter()
            .any(|c| c.path == *p && c.class == "deliverable")
        {
            f.push(json!({"code":"missing_change","path":p,"severity":"error"}))
        }
    }
    for name in &t.checks {
        if sub.checks.get(name) != Some(&0) {
            f.push(json!({"code":"check","name":name,"severity":"error"}))
        }
    }
    for name in &t.deliverables {
        if sub.delivered.get(name).is_none_or(|v| v.trim().is_empty()) {
            f.push(json!({"code":"deliverable","name":name,"severity":"error"}))
        }
    }
    f
}
pub fn receipt_findings(s: &State, r: &Receipt, now: u64) -> Vec<Value> {
    let mut f = vec![];
    let a = s.records[s.cursor].activated;
    if r.hash != HASH {
        f.push(finding("skill_hash"))
    }
    if r.route != "modelrelay/developer" || r.events != ["HASH", "READY", "WORK", "DONE"] {
        f.push(finding("receipt"))
    }
    if r.child_id.trim().is_empty()
        || r.native_id.trim().is_empty()
        || s.records
            .iter()
            .filter_map(|v| v.receipt.as_ref())
            .any(|v| v.native_id == r.native_id || v.child_id == r.child_id)
    {
        f.push(finding("native_identity"))
    }
    if r.dispatched < a || r.finished < r.dispatched || r.finished > now {
        f.push(finding("clock"))
    } else {
        let excess = (r.finished - r.dispatched)
            .saturating_sub(u64::from(s.plan.tasks[s.cursor].estimate) * 60);
        if excess > 0 {
            f.push(json!({"code":"estimate_exceeded","seconds":excess,"severity":"info"}))
        }
    }
    f
}
