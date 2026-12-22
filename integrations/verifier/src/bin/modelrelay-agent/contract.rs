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
#[derive(Serialize, Deserialize)]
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
#[derive(Serialize, Deserialize)]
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
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub v31: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill_hash: Option<String>,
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
    pub findings: Vec<Value>,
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
        if let Some(h) = self.records[i].skill_hash.as_deref() {
            h
        } else if self.records[i].v31 {
            HASH_V31
        } else {
            HASH
        }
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
pub fn finding(code: &str) -> Value {
    json!({"code":code,"severity":"error"})
}
pub fn inspect(s: &State, i: usize, changes: &[Delta], sub: &Submission) -> Vec<Value> {
    let mut f = vec![];
    let t = &s.plan.tasks[i];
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
    for (path, reason) in &sub.unchanged {
        if reason.trim().is_empty() {
            f.push(json!({"code":"unchanged_reason","path":path,"severity":"error"}));
        } else if !t.operations.iter().any(|g| g.path == *path) {
            f.push(json!({"code":"unchanged_outside_scope","path":path,"severity":"error"}));
        } else if changes.iter().any(|c| c.path == *path) {
            f.push(json!({"code":"changed_but_claimed_unchanged","path":path,"severity":"error"}));
        } else {
            f.push(json!({"code":"unchanged_claimed","path":path,"reason":reason.trim(),"severity":"info"}));
        }
    }
    for p in &t.needs {
        if !changes
            .iter()
            .any(|c| c.path == *p && c.class == "deliverable")
            && sub.unchanged.get(p).is_none_or(|r| r.trim().is_empty())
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
pub fn receipt_findings(s: &State, i: usize, r: &Receipt, now: u64) -> Vec<Value> {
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
            f.push(json!({"code":"estimate_exceeded","seconds":excess,"severity":"info"}))
        }
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn overrun_advisory_receipt_still_mandatory() {
        let t:Task=serde_json::from_value(json!({"id":"T","operations":[],"needs":[],"checks":[],"deliverables":[],"dependencies":[],"objective":"test"})).unwrap();
        let mut s:State=serde_json::from_value(json!({"plan":{"schema":SCHEMA,"batch":"B","tasks":[t],"baseline":"","protected":[]},"binding":"","started":1,"cursor":0,"records":[],"base":{},"blocked":false,"closed":false,"head":""})).unwrap();
        s.records.push(serde_json::from_value(json!({"activated":2,"submitted_at":3400,"permit_digest":"test","progress":[],"changes":[],"findings":[],"scratch":"","approved":{},"before":{},"after":{}})).unwrap());
        let mut r:Receipt=serde_json::from_value(json!({"assignment":"B.T","nativeId":"N","childId":"C","route":"modelrelay/developer","events":["HASH","READY","WORK","DONE"],"settled":true,"pending":0,"hash":HASH})).unwrap();
        let f = receipt_findings(&s, 0, &r, 9000);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0]["severity"], "info");
        r.hash = "wrong".into();
        assert_eq!(receipt_findings(&s, 0, &r, 9000).len(), 2);
    }
}
