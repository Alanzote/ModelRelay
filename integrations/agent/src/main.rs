//! Passive project-local contract operations. Only native agents dispatch work.
use modelrelay_agent::{Result, git, pin, require};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    env, fs,
    io::Write,
    path::{Component, Path, PathBuf},
    sync::OnceLock,
    time::{SystemTime, UNIX_EPOCH},
};
mod capacity;
mod contract;
mod preview;
mod scope;
mod store;
use contract::*;
use scope::*;
const SCHEMA: &str = "v3-alpha";
const HASH_V31: &str = "3240a8e1d6d718a8fb095456709aaab456acce2710d49051cbba6df0e0f79d99";
const HASH: &str = "10e046f8d886a2bafd452d5598afeb1def8671c1c099478c2745fc8bdd09514b";

fn current_developer_hash() -> &'static str {
    static HASH_CURRENT: OnceLock<String> = OnceLock::new();
    HASH_CURRENT.get_or_init(modelrelay_skills::developer_sha256)
}

pub struct AgentError {
    pub code: &'static str,
    pub detail: Option<String>,
    pub hint: Option<&'static str>,
}
pub type AgentResult<T> = std::result::Result<T, AgentError>;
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
pub fn require_err(ok: bool, err: impl FnOnce() -> AgentError) -> AgentResult<()> {
    if ok { Ok(()) } else { Err(err()) }
}

fn digest<T: Serialize>(t: &T) -> Result<String> {
    pin(&serde_json::to_vec(t).map_err(|_| "json")?)
}
fn diagnose_json_schema(raw: &[u8], err: &serde_json::Error, expected: &str) -> AgentError {
    if expected == "plan"
        && let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(raw)
        && let Some(Value::Array(tasks)) = map.get("tasks")
    {
        for (i, task) in tasks.iter().enumerate() {
            if let Some(Value::Array(deps)) = task.get("dependencies") {
                for (j, dep) in deps.iter().enumerate() {
                    let pair = matches!(
                        dep,
                        Value::Array(items)
                            if items.len() == 2 && items.iter().all(Value::is_string)
                    );
                    if !pair {
                        return AgentError::with_hint(
                            "schema",
                            format!("tasks[{i}].dependencies[{j}]: expected [taskId, kind] pair"),
                            "run 'modelrelay-agent help' for exact JSON templates; dependencies must be [taskId, kind] pairs",
                        );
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
        "run 'modelrelay-agent help' for exact JSON templates",
    )
}
fn input_with_kind<T: DeserializeOwned>(name: &str, expected: &str) -> AgentResult<T> {
    let bytes = if name == "-" {
        use std::io::Read;
        let mut bytes = Vec::new();
        std::io::stdin()
            .take(1048577)
            .read_to_end(&mut bytes)
            .map_err(|_| "input")?;
        require(bytes.len() <= 1048576, "input")?;
        bytes
    } else {
        let p = Path::new(name);
        store::outside(p)?;
        require(
            p.is_file() && p.metadata().map_err(|_| "input")?.len() <= 1048576,
            "input",
        )?;
        fs::read(p).map_err(|_| "input")?
    };
    serde_json::from_slice(&bytes).map_err(|e| diagnose_json_schema(&bytes, &e, expected))
}
#[cfg(windows)]
fn sha256_bytes(data: &[u8]) -> Option<String> {
    use windows_sys::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
    let len = u32::try_from(data.len()).ok()?;
    let mut out = [0u8; 32];
    // SAFETY: Windows CNG SHA-256 pseudo-handle takes no secret; both buffers remain valid.
    let status = unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            std::ptr::null_mut(),
            0,
            data.as_ptr(),
            len,
            out.as_mut_ptr(),
            out.len() as u32,
        )
    };
    (status == 0).then(|| out.iter().map(|b| format!("{b:02x}")).collect())
}
#[cfg(not(windows))]
fn sha256_bytes(_data: &[u8]) -> Option<String> {
    None
}
fn detect_v32_skill() -> Option<String> {
    let p = Path::new(".opencode/skills/modelrelay-developer/SKILL.md");
    let m = fs::symlink_metadata(p).ok()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return None;
        }
    }
    if !m.is_file() || m.is_symlink() || m.len() > 2_000_000 {
        return None;
    }
    let bytes = fs::read(p).ok()?;
    let expected = current_developer_hash();
    (sha256_bytes(&bytes).as_deref() == Some(expected)).then(|| expected.to_owned())
}
// Only the activation caller sees this one-use capability. The worker receives dispatch alone.
fn issue_permit() -> Result<String> {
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
fn clean() -> Result<bool> {
    Ok(git(&["status", "--porcelain", "-uall"])?.is_empty())
}
fn head() -> Result<String> {
    Ok(git(&["rev-parse", "HEAD"])?.trim().into())
}
fn is_ancestor(ancestor: &str, descendant: &str) -> Result<bool> {
    use std::process::Command;
    let status = Command::new("git")
        .args(["merge-base", "--is-ancestor", ancestor, descendant])
        .status()
        .map_err(|_| "git")?;
    Ok(status.success())
}
fn info(s: &State, i: usize) -> Value {
    let r = &s.records[i];
    json!({"assignment":s.assignment(i),"state":s.assignment_phase(i),"activated":r.activated,"scratch":r.scratch,"skillHash":s.skill(i),"route":"modelrelay/developer","task":s.plan.tasks[i],"progress":r.progress,"protected":s.plan.protected,"binding":s.binding,"baseline":s.head})
}
fn approval_check(a: Approval, s: &State) -> AgentResult<Approval> {
    require_err(a.batch == s.plan.batch, || {
        AgentError::with_hint(
            "approval",
            format!(
                "approval batch '{}' does not match '{}'",
                a.batch, s.plan.batch
            ),
            "omit --batch or pass the active batch ID",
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
            "missing --native-settled attestation",
            "pass --native-settled --reason \"...\" (and --scope-reviewed --checks-passed for approve/accept/accept-settled)",
        )
    })?;
    require_err(!a.reason.trim().is_empty(), || {
        AgentError::with_hint(
            "approval",
            "approval reason must not be empty",
            "pass a non-empty --reason \"...\"",
        )
    })?;
    Ok(a)
}
fn approval(name: &str, s: &State) -> AgentResult<Approval> {
    approval_check(input_with_kind(name, "approval")?, s)
}
fn parse_bool_flag(rest: &[String], idx: &mut usize) -> bool {
    match rest.get(*idx).map(String::as_str) {
        Some("true") => {
            *idx += 1;
            true
        }
        Some("false") => {
            *idx += 1;
            false
        }
        _ => true,
    }
}
fn parse_approval_flags(s: &State, rest: &[String]) -> AgentResult<Approval> {
    let mut batch = None;
    let mut native_settled = None;
    let mut scope_reviewed = None;
    let mut checks_passed = None;
    let mut pending = None;
    let mut reason = None;
    let mut idx = 0;
    while idx < rest.len() {
        let flag = rest[idx].as_str();
        idx += 1;
        match flag {
            "--native-settled" => {
                let v = parse_bool_flag(rest, &mut idx);
                require(native_settled.replace(v).is_none(), "usage")?;
            }
            "--scope-reviewed" => {
                let v = parse_bool_flag(rest, &mut idx);
                require(scope_reviewed.replace(v).is_none(), "usage")?;
            }
            "--checks-passed" => {
                let v = parse_bool_flag(rest, &mut idx);
                require(checks_passed.replace(v).is_none(), "usage")?;
            }
            "--batch" | "--pending" | "--reason" => {
                let val = rest.get(idx).ok_or("usage")?.as_str();
                idx += 1;
                match flag {
                    "--batch" => require(batch.replace(val.to_owned()).is_none(), "usage")?,
                    "--pending" => {
                        let n: u32 = val.parse().map_err(|_| "schema")?;
                        require(pending.replace(n).is_none(), "usage")?;
                    }
                    "--reason" => require(reason.replace(val.to_owned()).is_none(), "usage")?,
                    _ => unreachable!(),
                }
            }
            _ => {
                return Err(AgentError::hint(
                    "usage",
                    "supported flags: --native-settled --scope-reviewed --checks-passed --pending N --reason TEXT",
                ));
            }
        }
    }
    approval_check(
        Approval {
            batch: batch.unwrap_or_else(|| s.plan.batch.clone()),
            native_settled: native_settled.unwrap_or(false),
            pending: pending.unwrap_or(0),
            scope_reviewed: scope_reviewed.unwrap_or(false),
            checks_passed: checks_passed.unwrap_or(false),
            reason: reason.ok_or_else(|| {
                AgentError::with_hint(
                    "schema",
                    "missing required --reason flag",
                    "pass --native-settled --reason \"...\"",
                )
            })?,
        },
        s,
    )
}
fn summary(s: &State) -> Value {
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
    let mut v = json!({
        "state": phase,
        "batch": s.plan.batch,
        "binding": s.binding,
        "completed": s.records.len() - s.active().count(),
        "total": s.plan.tasks.len(),
        "pendingApproval": if s.closed { Vec::<&str>::new() } else { s.pending() },
        "current": if s.closed {
            None
        } else {
            s.plan.tasks.get(s.cursor).map(|_| s.assignment(s.cursor))
        },
        "next": next,
    });
    if phase == "verified" {
        v["action"] = json!(format!(
            "run independent checks, then AG accept {} before committing",
            s.plan.batch
        ));
    }
    v["activeAssignments"] = if s.closed {
        json!([])
    } else {
        json!(
            s.active()
                .map(|i| json!({
                    "assignment": s.assignment(i),
                    "state": s.assignment_phase(i),
                    "readOnly": s.plan.tasks[i].read_only
                }))
                .collect::<Vec<_>>()
        )
    };
    if !s.closed
        && let Some(r) = s.records.get(s.cursor)
    {
        let elapsed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
            .saturating_sub(r.activated);
        let estimate = u64::from(s.plan.tasks[s.cursor].estimate) * 60;
        v["elapsedSinceActivationSec"] = json!(elapsed);
        v["estimateSec"] = json!(estimate);
        v["lastMilestone"] = json!(r.progress.last());
        if phase == "active" && elapsed >= estimate * 3 {
            v["advisory"] = json!("stop_new_work_and_review_progress");
        }
    }
    v
}
fn parse_kv(raw: &str) -> Result<(&str, &str)> {
    let (k, v) = raw.split_once('=').ok_or("usage")?;
    require(!k.is_empty() && !v.is_empty(), "usage")?;
    Ok((k, v))
}
fn parse_submit_flags(id: &str, rest: &[String]) -> Result<Submission> {
    let mut outcome = None;
    let mut checks = BTreeMap::new();
    let mut delivered = BTreeMap::new();
    let mut predicates = BTreeMap::new();
    let mut unchanged = BTreeMap::new();
    let mut idx = 0;
    while idx < rest.len() {
        let flag = rest[idx].as_str();
        let val = rest.get(idx + 1).ok_or("usage")?.as_str();
        idx += 2;
        match flag {
            "--outcome" => {
                require(outcome.replace(val.to_owned()).is_none(), "usage")?;
            }
            "--check" => {
                let (k, v) = parse_kv(val)?;
                let code: i32 = v.parse().map_err(|_| "schema")?;
                require(checks.insert(k.to_owned(), code).is_none(), "usage")?;
            }
            "--deliver" => {
                let (k, v) = parse_kv(val)?;
                require(
                    delivered.insert(k.to_owned(), v.to_owned()).is_none(),
                    "usage",
                )?;
            }
            "--predicate" => {
                let (k, v) = parse_kv(val)?;
                require(
                    predicates.insert(k.to_owned(), v.to_owned()).is_none(),
                    "usage",
                )?;
            }
            "--unchanged" => {
                let (k, v) = parse_kv(val)?;
                require(
                    unchanged.insert(k.to_owned(), v.to_owned()).is_none(),
                    "usage",
                )?;
            }
            _ => return Err("usage"),
        }
    }
    Ok(Submission {
        assignment: id.to_owned(),
        outcome: outcome.ok_or("schema")?,
        checks,
        delivered,
        predicates,
        unchanged,
    })
}
fn permit_path_outside(path: &Path, store_dir: &Path) -> AgentResult<()> {
    require_err(
        path.is_absolute()
            && !path.components().any(|c| matches!(c, Component::ParentDir))
            && path.file_name().is_some()
            && path.parent().is_some(),
        || {
            AgentError::with_hint(
                "permit_path",
                "permit file path must be an absolute file path with no '..' segments",
                "pass an absolute path outside the Git repo and outside the AG store directory",
            )
        },
    )?;
    let repo_root = Path::new(".").canonicalize().map_err(|_| "storage")?;
    let store_canon = store_dir.canonicalize().map_err(|_| "storage")?;
    let ancestor = path.ancestors().find(|a| a.exists()).ok_or_else(|| {
        AgentError::with_hint(
            "permit_path",
            "permit file path has no existing ancestor directory",
            "pass an absolute path under an existing directory outside the repo and AG store",
        )
    })?;
    let anc_canon = ancestor.canonicalize().map_err(|_| "storage")?;
    require_err(
        !anc_canon.starts_with(&repo_root) && !anc_canon.starts_with(&store_canon),
        || {
            AgentError::with_hint(
                "permit_path",
                "permit file path must lie outside the Git repo and outside the AG store",
                "use a private temp directory outside the repo and outside MODELRELAY_AGENT_HOME",
            )
        },
    )?;
    Ok(())
}
fn prepare_permit_write(raw: &str, store_dir: &Path) -> AgentResult<PathBuf> {
    require_err(!raw.trim().is_empty(), || {
        AgentError::hint(
            "permit_path",
            "pass a non-empty absolute path to --permit-file",
        )
    })?;
    let path = PathBuf::from(raw);
    permit_path_outside(&path, store_dir)?;
    require_err(fs::symlink_metadata(&path).is_err(), || {
        AgentError::with_hint(
            "permit_path",
            "permit file already exists",
            "use a fresh filename per activation so permits are never overwritten",
        )
    })?;
    let parent = path.parent().ok_or("permit_path")?;
    fs::create_dir_all(parent).map_err(|_| "storage")?;
    let repo_root = Path::new(".").canonicalize().map_err(|_| "storage")?;
    let store_canon = store_dir.canonicalize().map_err(|_| "storage")?;
    let parent_canon = parent.canonicalize().map_err(|_| "storage")?;
    require_err(
        !parent_canon.starts_with(&repo_root) && !parent_canon.starts_with(&store_canon),
        || {
            AgentError::with_hint(
                "permit_path",
                "permit file parent resolves inside the Git repo or AG store",
                "use a private directory outside the repo and outside MODELRELAY_AGENT_HOME",
            )
        },
    )?;
    Ok(path)
}
fn read_permit_file(raw: &str, store_dir: &Path) -> AgentResult<(PathBuf, String)> {
    require_err(!raw.trim().is_empty(), || {
        AgentError::hint(
            "permit_path",
            "pass a non-empty absolute path to --permit-file",
        )
    })?;
    let path = PathBuf::from(raw);
    permit_path_outside(&path, store_dir)?;
    let meta = fs::symlink_metadata(&path).map_err(|_| {
        AgentError::with_hint(
            "permit_path",
            "permit file does not exist or cannot be read",
            "pass the exact private path written by activate-next --permit-file",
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
    let repo_root = Path::new(".").canonicalize().map_err(|_| "storage")?;
    let store_canon = store_dir.canonicalize().map_err(|_| "storage")?;
    require_err(
        !canon.starts_with(&repo_root) && !canon.starts_with(&store_canon),
        || {
            AgentError::detail(
                "permit_path",
                "permit file resolves inside the Git repo or AG store",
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
fn parse_settle_flags(
    id: &str,
    rest: &[String],
    store_dir: &Path,
) -> AgentResult<(Receipt, bool, Option<PathBuf>)> {
    let mut permit = None;
    let mut permit_file = None;
    let mut native_id = None;
    let mut child_id = None;
    let mut hash = None;
    let mut route = None;
    let mut events = None;
    let mut pending = None;
    let mut settled = true;
    let mut chain_next = false;
    let mut idx = 0;
    while idx < rest.len() {
        match rest[idx].as_str() {
            "--next" => {
                require(!chain_next, "usage")?;
                chain_next = true;
                idx += 1;
            }
            "--unsettled" => {
                require(settled, "usage")?;
                settled = false;
                idx += 1;
            }
            flag => {
                let val = rest.get(idx + 1).ok_or("usage")?.as_str();
                idx += 2;
                match flag {
                    "--permit" => require(permit.replace(val.to_owned()).is_none(), "usage")?,
                    "--permit-file" => {
                        require(permit_file.replace(val.to_owned()).is_none(), "usage")?
                    }
                    "--native" => require(native_id.replace(val.to_owned()).is_none(), "usage")?,
                    "--child" => require(child_id.replace(val.to_owned()).is_none(), "usage")?,
                    "--hash" => require(hash.replace(val.to_owned()).is_none(), "usage")?,
                    "--route" => require(route.replace(val.to_owned()).is_none(), "usage")?,
                    "--pending" => {
                        let n: u32 = val.parse().map_err(|_| "schema")?;
                        require(pending.replace(n).is_none(), "usage")?;
                    }
                    "--events" => {
                        let list: Vec<String> = val
                            .split(',')
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned)
                            .collect();
                        require(!list.is_empty() && events.replace(list).is_none(), "usage")?;
                    }
                    _ => {
                        return Err(AgentError::hint(
                            "usage",
                            "supported settle flags: --permit P | --permit-file PATH, --native N, --child C, --hash H [--route R] [--pending N] [--events E] [--unsettled] [--next]",
                        ));
                    }
                }
            }
        }
    }
    require_err(!(permit.is_some() && permit_file.is_some()), || {
        AgentError::hint("usage", "pass either --permit or --permit-file, not both")
    })?;
    let (resolved_permit, permit_path) = if let Some(pf) = permit_file {
        let (p, val) = read_permit_file(&pf, store_dir)?;
        (val, Some(p))
    } else {
        (permit.ok_or("dispatcher_required")?, None)
    };
    Ok((
        Receipt {
            assignment: id.to_owned(),
            native_id: native_id.ok_or("schema")?,
            child_id: child_id.ok_or("schema")?,
            settled,
            pending: pending.unwrap_or(0),
            permit: resolved_permit,
            route: route.unwrap_or_else(|| "modelrelay/developer".to_owned()),
            hash: hash.ok_or("schema")?,
            events: events.unwrap_or_else(|| {
                ["HASH", "READY", "WORK", "DONE"]
                    .into_iter()
                    .map(str::to_owned)
                    .collect()
            }),
        },
        chain_next,
        permit_path,
    ))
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
            "1) Load modelrelay-developer via native skill. 2) Hash ONLY .opencode/skills/modelrelay-developer/SKILL.md via PowerShell and match SHA256 {hash}. 3) ONLY AFTER matching hash, emit exact standalone commentary: READY v3-alpha {reference} developer modelrelay/developer {}. 4) Start work immediately using the frozen task below (no AG task call needed; use AG resume {reference} only after context loss). On success call AG submit {reference} --outcome \"...\" --check name=0 --deliver key=path [--unchanged path=reason] and stop; on blocker stop immediately and return FAILED {reference} without writing or submitting. Never settle.",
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
    } else if s.records[i].v31 {
        lines.push(format!(
            "Check AG status {} before edits. No checkout mutation until every readOnly sibling has settled.",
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
struct ActivationOpts<'a> {
    slots: Option<usize>,
    permit_file: Option<&'a str>,
}
fn activate_current(
    s: &mut State,
    db: &store::Store,
    files: Option<&BTreeMap<String, Entry>>,
    current: &str,
    staged: bool,
    now: u64,
    opts: ActivationOpts<'_>,
) -> AgentResult<Value> {
    let slots = opts.slots;
    let permit_file = opts.permit_file;
    let i = s.records.len();
    require(s.eligible(slots.unwrap_or(1)), "pending_work")?;
    require(
        !staged && current == s.head && files.is_none_or(|f| *f == s.base),
        "drift",
    )?;
    let t = &s.plan.tasks[i];
    for g in &t.operations {
        require(
            (g.op == "create") != s.base.contains_key(&g.path),
            "operation",
        )?;
    }
    let prepared_permit = permit_file
        .map(|raw| prepare_permit_write(raw, &db.dir))
        .transpose()?;
    let scratch = db.dir.join(format!("scratch-{}", s.assignment(i)));
    // A crash after mkdir but before the atomic reservation can leave an empty directory.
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
    let v31 = slots.is_some() || s.plan.tasks.iter().any(|t| t.read_only);
    s.records.push(Record {
        v31,
        skill_hash: v31.then(detect_v32_skill).flatten(),
        allow_pair: slots == Some(2),
        reader_seal: t.read_only.then(reader_seal).transpose()?,
        permit_digest: pin(permit.as_bytes())?,
        submitted_at: None,
        settled_at: None,
        activated: now,
        scratch: scratch.to_str().ok_or("encoding")?.into(),
        progress: vec![],
        submitted: None,
        seal: None,
        before: preview::capture(t),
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
    if let Err(e) = db.save(s) {
        if let Some(ref p) = prepared_permit {
            let _ = fs::remove_file(p);
        }
        return Err(e.into());
    }
    let mut v = summary(s);
    v["assignment"] = json!(s.assignment(i));
    v["activated"] = json!(now);
    v["skillHash"] = json!(s.skill(i));
    v["canPair"] = json!(slots == Some(2) && s.eligible(2));
    v["scratch"] = json!(s.records[i].scratch);
    v["next"] = json!("delegate");
    if let Some(raw) = permit_file {
        v["permitFile"] = json!(raw);
    } else {
        v["permit"] = json!(permit);
    }
    let reference = s.assignment(i);
    let brief = inline_brief(s, i);
    v["dispatch"] =
        json!({"role":"developer","assignment":reference,"skillHash":s.skill(i),"brief":brief});
    Ok(v)
}

fn ignored_dir_warnings(plan: &Plan, base: &Snapshot) -> Vec<String> {
    let dirs = undeclared_ignored_dirs(plan, base);
    if dirs.is_empty() {
        vec![]
    } else {
        vec![format!("undeclared_ignored_dirs: {}", dirs.join(", "))]
    }
}
fn validate_plan_only(path: &str) -> AgentResult<Value> {
    let plan: Plan = input_with_kind(path, "plan")?;
    require_err(
        plan.schema == SCHEMA && identifier(&plan.batch) && !plan.tasks.is_empty(),
        || {
            AgentError::with_hint(
                "schema",
                "plan requires schema == \"v3-alpha\", valid batch identifier, and non-empty tasks",
                "run 'modelrelay-agent help' for exact JSON templates",
            )
        },
    )?;
    let binding = digest(&plan)?;
    let (dir, old) = store::peek()?;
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
    require_err(clean()?, || {
        AgentError::with_hint(
            "baseline",
            "working tree has uncommitted changes",
            "commit or restore working tree before planning a new batch",
        )
    })?;
    require_err(head()? == plan.baseline, || {
        AgentError::with_hint(
            "baseline",
            "HEAD does not match plan.baseline",
            "set plan.baseline to the full 40-char git rev-parse HEAD SHA",
        )
    })?;
    let base = snapshot()?;
    validate(&plan, &base)?;
    let warnings = ignored_dir_warnings(&plan, &base);
    let store_clear = old.as_ref().is_none_or(|s| s.closed);
    let active_batch = old
        .as_ref()
        .filter(|s| !s.closed)
        .map(|s| s.plan.batch.as_str());
    Ok(json!({
        "validated": true,
        "batch": plan.batch,
        "binding": binding,
        "tasks": plan.tasks.len(),
        "storeClear": store_clear,
        "activeBatch": active_batch,
        "warnings": warnings,
        "next": "plan"
    }))
}

fn run(args: &[String]) -> AgentResult<Value> {
    if args.is_empty() || matches!(args[0].as_str(), "help" | "--help") {
        return Ok(serde_json::from_str(include_str!("help.json")).map_err(|_| "help")?);
    }
    if args[0] == "capacity" {
        return Ok(capacity::query(&args[1..])?);
    }
    if args.len() == 3 && args[0] == "plan" && args[1] == "--validate" {
        return validate_plan_only(&args[2]);
    }
    if args.len() == 1 && args[0] == "status" {
        let (_, old) = store::peek()?;
        return Ok(match old {
            Some(s) => summary(&s),
            None => json!({
                "state": "none",
                "activeBatch": Value::Null,
                "storeClear": true,
                "next": "plan"
            }),
        });
    }
    let (args, slots, activate_permit_file) = if args.first().map(String::as_str)
        == Some("activate-next")
        && args.len() > 2
    {
        let mut slots = None;
        let mut permit_file = None;
        let mut idx = 2;
        while idx < args.len() {
            let flag = args[idx].as_str();
            let val = args.get(idx + 1).ok_or_else(|| {
                AgentError::hint(
                    "usage",
                    "usage: modelrelay-agent activate-next <BATCH> [--max-slots 1|2] [--permit-file PATH]",
                )
            })?;
            idx += 2;
            match flag {
                "--max-slots" => {
                    require_err(matches!(val.as_str(), "1" | "2"), || {
                        AgentError::hint("slots", "--max-slots must be 1 or 2")
                    })?;
                    require_err(slots.replace(val.parse().ok().unwrap()).is_none(), || {
                        AgentError::hint("usage", "duplicate --max-slots flag")
                    })?;
                }
                "--permit-file" => {
                    require_err(permit_file.replace(val.as_str()).is_none(), || {
                        AgentError::hint("usage", "duplicate --permit-file flag")
                    })?;
                }
                _ => {
                    return Err(AgentError::hint(
                        "usage",
                        "usage: modelrelay-agent activate-next <BATCH> [--max-slots 1|2] [--permit-file PATH]",
                    ));
                }
            }
        }
        (&args[..2], slots, permit_file)
    } else {
        (args, None, None)
    };
    require_err(args.len() >= 2, || {
        AgentError::with_hint(
            "usage",
            format!("command '{}' requires a target argument", args[0]),
            "run 'modelrelay-agent help' for exact command syntax (or 'modelrelay-agent status' with no arguments)",
        )
    })?;
    let (cmd, id) = (args[0].as_str(), args[1].as_str());
    let flag_mode = matches!(
        cmd,
        "submit" | "settle" | "approve" | "accept" | "accept-settled" | "abandon"
    ) && args.get(2).is_some_and(|v| v.starts_with("--"));
    let chain_file_next = !flag_mode && args.len() == 4 && cmd == "settle" && args[3] == "--next";
    if cmd == "block" && args.len() > 2 {
        return Err(AgentError::hint(
            "usage",
            "usage: modelrelay-agent block <BATCH|ASSIGNMENT> (takes no --reason flag)",
        ));
    }
    require_err(
        flag_mode || (2..=3).contains(&args.len()) || chain_file_next,
        || {
            AgentError::with_hint(
                "usage",
                format!("unexpected argument count for '{cmd}'"),
                "run 'modelrelay-agent help' for exact command syntax",
            )
        },
    )?;
    let extra = args.get(2).map(String::as_str);
    let file = || extra.ok_or("usage");
    match cmd {
        "plan" | "activate-next" | "status" | "review" | "resume" | "task" | "block" => {
            require_err(extra.is_none(), || {
                AgentError::with_hint(
                    "usage",
                    format!("'{cmd}' does not accept extra positional arguments"),
                    "run 'modelrelay-agent help' for exact command syntax",
                )
            })?
        }
        "diff" => require_err(
            matches!(extra, None | Some("--unexpected" | "--research")),
            || {
                AgentError::hint(
                    "usage",
                    "usage: modelrelay-agent diff <ASSIGNMENT> [--unexpected|--research] [--raw]",
                )
            },
        )?,
        "approve" | "accept" | "accept-settled" | "abandon" | "submit" | "settle" | "progress" => {
            require_err(extra.is_some(), || {
                AgentError::with_hint(
                    "usage",
                    format!("'{cmd}' requires flags or a JSON file argument"),
                    "run 'modelrelay-agent help' for exact command syntax",
                )
            })?
        }
        _ => {
            return Err(AgentError::with_hint(
                "usage",
                format!("unknown command '{cmd}'"),
                "run 'modelrelay-agent help' to list supported commands",
            ));
        }
    }
    let db = store::open()?;
    let old = db.load()?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "clock")?
        .as_secs();
    if cmd == "plan" {
        let plan: Plan = input_with_kind(id, "plan")?;
        require_err(
            plan.schema == SCHEMA && identifier(&plan.batch) && !plan.tasks.is_empty(),
            || {
                AgentError::with_hint(
                    "schema",
                    "plan requires schema == \"v3-alpha\", valid batch identifier, and non-empty tasks",
                    "run 'modelrelay-agent help' for exact JSON templates",
                )
            },
        )?;
        let binding = digest(&plan)?;
        if let Some(s) = old {
            if s.binding == binding {
                return Ok(summary(&s));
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
                    "close the active batch (accept, accept-settled, or block+abandon) before planning, or run 'plan --validate FILE'",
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
        require_err(clean()?, || {
            AgentError::with_hint(
                "baseline",
                "working tree has uncommitted changes",
                "commit or restore working tree before planning a new batch",
            )
        })?;
        require_err(head()? == plan.baseline, || {
            AgentError::with_hint(
                "baseline",
                "HEAD does not match plan.baseline",
                "set plan.baseline to the full 40-char git rev-parse HEAD SHA",
            )
        })?;
        let base = snapshot()?;
        validate(&plan, &base)?;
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
        let mut out = summary(&s);
        if !warnings.is_empty() {
            out["warnings"] = json!(warnings);
        }
        return Ok(out);
    }
    let mut s = old.ok_or("no_plan")?;
    let i = s.cursor;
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
                "run 'modelrelay-agent status' (no arguments) or pass the active batch ID",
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
    if cmd == "status" {
        return Ok(summary(&s));
    }
    if cmd == "review" {
        let mut v = summary(&s);
        v["acceptance"] = json!(s.acceptance);
        let mut drift_free = None;
        if !s.closed {
            let current = snapshot()?;
            let staged = !git(&["diff", "--cached", "--name-only", "HEAD", "--"])?.is_empty();
            drift_free = Some(current == s.base && !staged);
            let task = &s.plan.tasks[i.min(s.plan.tasks.len() - 1)];
            let drift = delta(&s.plan, task, &s.base, &current);
            if i == s.records.len() && !drift.is_empty() {
                v["ok"] = json!(false);
                v["next"] = json!("inspect_drift");
                v["drift"] = json!(drift);
            }
        }
        if assignment.is_none() {
            let settled_assignments: Vec<_> = (0..s.cursor).map(|k| s.assignment(k)).collect();
            let unsettled_assignments: Vec<_> = (s.cursor..s.plan.tasks.len())
                .map(|k| s.assignment(k))
                .collect();
            let mut unchanged_claimed = Vec::new();
            for (k, r) in s.records.iter().enumerate() {
                for f in &r.findings {
                    if f["code"] == "unchanged_claimed" {
                        unchanged_claimed.push(json!({
                            "assignment": s.assignment(k),
                            "path": f["path"],
                            "reason": f["reason"]
                        }));
                    }
                }
            }
            let prefix_clean = (0..s.cursor).all(|k| {
                s.records.get(k).is_some_and(|r| {
                    r.settled_at.is_some() && r.findings.iter().all(|f| f["severity"] == "info")
                })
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
            v["settledSummary"] = json!({
                "settledCount": s.cursor,
                "settledAssignments": settled_assignments,
                "unsettledAssignments": unsettled_assignments,
                "unchangedClaimed": unchanged_claimed,
                "driftFreeAfterSettled": drift_free,
                "canAcceptSettled": can_accept_settled
            });
        }
        v["records"] = if let Some(j) = assignment {
            json!(s.records.get(j).ok_or("inactive")?)
        } else {
            json!(s.records)
        };
        fn redact(record: &mut Value) {
            if let Some(r) = record.as_object_mut() {
                r.remove("permit_digest");
                r.remove("before");
                r.remove("after");
            }
        }
        if let Some(list) = v["records"].as_array_mut() {
            for r in list {
                redact(r);
            }
        } else {
            redact(&mut v["records"]);
        }
        return Ok(v);
    }
    if cmd == "task" || cmd == "resume" {
        let i = assignment
            .filter(|j| s.active().any(|k| k == *j))
            .ok_or("inactive")?;
        return Ok(info(&s, i));
    }
    if cmd == "diff" {
        let j = assignment.ok_or("assignment")?;
        let record = s.records.get(j).ok_or("inactive")?;
        let live;
        let changes = if record.settled_at.is_none() && !s.closed {
            live = delta(&s.plan, &s.plan.tasks[j], &s.base, &snapshot()?);
            &live
        } else {
            &record.changes
        };
        let selected: Vec<_> = changes
            .iter()
            .filter(|d| match extra {
                Some("--unexpected") => matches!(d.class.as_str(), "protected" | "unexpected"),
                Some("--research") => d.class == "research",
                _ => true,
            })
            .collect();
        let live_after;
        let after = if record.settled_at.is_none() && !s.closed {
            live_after = preview::capture(&s.plan.tasks[j]);
            &live_after
        } else {
            &record.after
        };
        let patches: Vec<_> = selected
            .iter()
            .map(|c| preview::patch(c, &record.before, after))
            .collect();
        return Ok(json!({"changes":selected,"patches":patches}));
    }
    require(!s.closed, "closed")?;
    if cmd == "abandon" {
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
                "run 'modelrelay-agent block <BATCH>' (no extra flags) first, then 'abandon <BATCH> --native-settled --reason ...'",
            )
        })?;
        let a = if flag_mode {
            parse_approval_flags(&s, &args[2..])?
        } else {
            approval(file()?, &s)?
        };
        s.acceptance = Some(a);
        s.closed = true;
        db.save(&s)?;
        return Ok(summary(&s));
    }
    if cmd == "accept-settled" {
        require_err(assignment.is_none(), || {
            AgentError::hint(
                "state",
                "accept-settled targets the batch ID, not an assignment",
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
                "use 'accept' for verified batches; 'accept-settled' is only for blocked batches with settled prefix tasks",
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
                "accept-settled requires at least one settled prefix task and at least one remaining unsettled task; otherwise use 'abandon'",
            )
        })?;
        require_err(
            (0..s.cursor).all(|k| {
                s.records.get(k).is_some_and(|r| {
                    r.settled_at.is_some() && r.findings.iter().all(|f| f["severity"] == "info")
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
        let a = if flag_mode {
            parse_approval_flags(&s, &args[2..])?
        } else {
            approval(file()?, &s)?
        };
        require_err(a.checks_passed && a.scope_reviewed, || {
            AgentError::with_hint(
                "review",
                "accept-settled requires both --scope-reviewed and --checks-passed",
                "complete independent review and pass --native-settled --scope-reviewed --checks-passed --reason \"...\"",
            )
        })?;
        let current = head()?;
        let staged = !git(&["diff", "--cached", "--name-only", "HEAD", "--"])?.is_empty();
        let files = snapshot()?;
        require_err(files == s.base && !staged, || {
            AgentError::with_hint(
                "drift",
                "checkout drifted after the last settled task or has staged changes",
                "inspect with 'diff' and revert or use 'abandon'",
            )
        })?;
        let head_ok = current == s.head || (clean()? && is_ancestor(&s.head, &current)?);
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
        return Ok(summary(&s));
    }
    require(!s.blocked, "blocked")?;
    if cmd == "block" {
        require(
            assignment.is_none_or(|j| s.active().any(|k| k == j)),
            "inactive",
        )?;
        s.blocked = true;
        db.save(&s)?;
        return Ok(summary(&s));
    }
    let current = head()?;
    let staged = !git(&["diff", "--cached", "--name-only", "HEAD", "--"])?.is_empty();
    let files = snapshot()?;
    if cmd == "approve" || cmd == "accept" {
        let a = if flag_mode {
            parse_approval_flags(&s, &args[2..])?
        } else {
            approval(file()?, &s)?
        };
        require(
            a.checks_passed && a.scope_reviewed && files == s.base && !staged,
            "review",
        )?;
        if cmd == "approve" {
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
                    current != s.head && clean()? && git(&["rev-parse", "HEAD^"])?.trim() == s.head,
                    "commit",
                )?;
                s.head = current;
            } else {
                require(current == s.head, "baseline")?;
            }
            s.records[j].approved.insert(s.plan.tasks[i].id.clone(), a);
        } else {
            let head_ok = current == s.head || (clean()? && is_ancestor(&s.head, &current)?);
            require(
                assignment.is_none() && s.phase() == "verified" && head_ok,
                "acceptance",
            )?;
            s.head = current;
            s.acceptance = Some(a);
            s.closed = true;
        }
        db.save(&s)?;
        return Ok(summary(&s));
    }
    if cmd == "activate-next" {
        require(assignment.is_none(), "pending_work")?;
        return activate_current(
            &mut s,
            &db,
            Some(&files),
            &current,
            staged,
            now,
            ActivationOpts {
                slots,
                permit_file: activate_permit_file,
            },
        );
    }
    let i = assignment
        .filter(|j| s.active().any(|k| k == *j))
        .ok_or("inactive")?;
    let changes = delta(&s.plan, &s.plan.tasks[i], &s.base, &files);
    let mut f = Vec::new();
    if staged || current != s.head {
        f.push(json!({"code":"git_drift","severity":"critical"}))
    }
    // All workers share a checkout. Never attribute a change to the writer by guesswork.
    let drift = if s.active().any(|j| s.plan.tasks[j].read_only) {
        let seal = reader_seal()?;
        files != s.base
            || s.active().any(|j| {
                s.plan.tasks[j].read_only && s.records[j].reader_seal.as_ref() != Some(&seal)
            })
    } else {
        false
    };
    if drift {
        f.push(json!({"code":"read_only_drift","severity":"critical"}));
    }
    let mut chain_next = chain_file_next;
    let mut settle_permit_path: Option<PathBuf> = None;
    match cmd {
        "progress" if s.assignment_phase(i) == "active" => {
            require_err(identifier(file()?), || {
                AgentError::hint(
                    "milestone",
                    "milestone must be a single token matching [A-Za-z0-9_-]{1,64}",
                )
            })?;
            let milestone = file()?;
            require(
                !s.records[i]
                    .progress
                    .iter()
                    .any(|(name, _)| name == milestone),
                "repeated_milestone",
            )?;
            for c in &changes {
                if matches!(c.class.as_str(), "unexpected" | "protected") {
                    f.push(json!({"code":c.class,"path":c.path,"severity":"critical"}))
                }
            }
            if f.is_empty() {
                s.records[i].progress.push((file()?.into(), now));
            }
        }
        "submit" if s.assignment_phase(i) == "active" => {
            let sub: Submission = if flag_mode {
                parse_submit_flags(id, &args[2..])?
            } else {
                input_with_kind(file()?, "submit")?
            };
            require(sub.assignment == id, "reference")?;
            f.extend(inspect(&s, i, &changes, &sub));
            if f.iter().all(|v| v["severity"] == "info") {
                s.records[i].submitted_at = Some(now);
                s.records[i].submitted = Some(sub);
                s.records[i].seal = Some(digest(&files)?);
            }
        }
        "settle" if s.assignment_phase(i) == "submitted" => {
            let mut receipt: Receipt = if flag_mode {
                let (r, next, pf) = parse_settle_flags(id, &args[2..], &db.dir)?;
                chain_next = next;
                settle_permit_path = pf;
                r
            } else {
                input_with_kind(file()?, "settle")?
            };
            require(
                receipt.permit.len() == 32
                    && pin(receipt.permit.as_bytes())? == s.records[i].permit_digest,
                "dispatcher_required",
            )?;
            receipt.permit.clear();
            require(receipt.assignment == id, "reference")?;
            if s.records[i].seal != Some(digest(&files)?) {
                f.push(json!({"code":"post_submission_drift","severity":"critical"}));
            }
            f.extend(receipt_findings(&s, i, &receipt, now));
            f.extend(inspect(
                &s,
                i,
                &changes,
                s.records[i].submitted.as_ref().ok_or("submission")?,
            ));
            if !receipt.settled || receipt.pending != 0 {
                f.push(finding("unsettled"))
            } else {
                s.records[i].settled_at = Some(now);
                s.records[i].receipt = Some(receipt);
            }
        }
        _ => return Err("state_or_command".into()),
    }
    let ok = f.iter().all(|v| v["severity"] == "info");
    s.blocked =
        f.iter().any(|v| v["severity"] == "critical") || !ok && s.records[i].receipt.is_some();
    s.records[i].changes = changes;
    s.records[i].findings = f.clone();
    if ok && cmd == "settle" {
        s.records[i].after = preview::capture(&s.plan.tasks[i]);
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
    let permit_deleted = if ok && cmd == "settle" {
        settle_permit_path
            .as_ref()
            .map(|p| fs::remove_file(p).is_ok())
    } else {
        None
    };
    if ok && chain_next && s.phase() == "eligible" {
        let serial = s.records[i].v31.then_some(1);
        let mut v = activate_current(
            &mut s,
            &db,
            None,
            &current,
            staged,
            now,
            ActivationOpts {
                slots: serial,
                permit_file: None,
            },
        )?;
        v["settled"] = json!(id);
        v["ok"] = json!(true);
        v["findings"] = json!(f);
        if let Some(deleted) = permit_deleted {
            v["permitFileDeleted"] = json!(deleted);
        }
        return Ok(v);
    }
    if ok && cmd == "submit" {
        return Ok(
            json!({"assignment":id,"state":"submitted","next":"stop_and_return_done","findings":f}),
        );
    }
    let mut v = summary(&s);
    v["ok"] = json!(ok);
    v["findings"] = json!(f);
    if let Some(deleted) = permit_deleted {
        v["permitFileDeleted"] = json!(deleted);
    }
    if !ok && !s.blocked && cmd == "submit" {
        v["next"] = json!("correct_submission");
    }
    Ok(v)
}
fn main() -> std::process::ExitCode {
    let mut args: Vec<_> = env::args().skip(1).collect();
    let raw =
        args.first().is_some_and(|v| v == "diff") && args.last().is_some_and(|v| v == "--raw");
    if raw {
        args.pop();
    }
    let human = args.last().is_some_and(|s| s == "--human");
    if human {
        args.pop();
    }
    let mut v = run(&args).unwrap_or_else(|err| {
        let mut out =
            json!({"ok":false,"code":err.code,"next":"review","unevaluated":["remaining_checks"]});
        if let Some(detail) = err.detail {
            out["detail"] = json!(detail);
        }
        if let Some(hint) = err.hint {
            out["hint"] = json!(hint);
        }
        out
    });
    v["schema"] = json!(SCHEMA);
    if v.get("ok").is_none() {
        v["ok"] = json!(true)
    }
    if raw && v["ok"] == true {
        if let Some(patches) = v["patches"].as_array()
            && patches.iter().all(Value::is_string)
        {
            for patch in patches {
                print!("{}", patch.as_str().unwrap());
            }
            return std::process::ExitCode::SUCCESS;
        }
        v = json!({"schema":SCHEMA,"ok":false,"code":"preimage_unavailable"});
    }
    if human {
        println!("{v:#}")
    } else {
        println!("{v}")
    }
    if v["ok"] == true {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::FAILURE
    }
}
