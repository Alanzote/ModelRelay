//! Passive project-local contract operations. Only native agents dispatch work.
use modelrelay_verify::{Result, git, pin, require};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    env, fs,
    path::Path,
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
fn digest<T: Serialize>(t: &T) -> Result<String> {
    pin(&serde_json::to_vec(t).map_err(|_| "json")?)
}
fn input<T: DeserializeOwned>(name: &str) -> Result<T> {
    if name == "-" {
        use std::io::Read;
        let mut bytes = Vec::new();
        std::io::stdin()
            .take(1048577)
            .read_to_end(&mut bytes)
            .map_err(|_| "input")?;
        require(bytes.len() <= 1048576, "input")?;
        return serde_json::from_slice(&bytes).map_err(|_| "schema");
    }
    let p = Path::new(name);
    store::outside(p)?;
    require(
        p.is_file() && p.metadata().map_err(|_| "input")?.len() <= 1048576,
        "input",
    )?;
    serde_json::from_slice(&fs::read(p).map_err(|_| "input")?).map_err(|_| "schema")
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
fn approval_check(a: Approval, s: &State) -> Result<Approval> {
    require(
        a.batch == s.plan.batch
            && a.pending == 0
            && a.native_settled
            && !a.reason.trim().is_empty(),
        "approval",
    )?;
    Ok(a)
}
fn approval(name: &str, s: &State) -> Result<Approval> {
    approval_check(input(name)?, s)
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
fn parse_approval_flags(s: &State, rest: &[String]) -> Result<Approval> {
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
            _ => return Err("usage"),
        }
    }
    approval_check(
        Approval {
            batch: batch.unwrap_or_else(|| s.plan.batch.clone()),
            native_settled: native_settled.unwrap_or(false),
            pending: pending.unwrap_or(0),
            scope_reviewed: scope_reviewed.unwrap_or(false),
            checks_passed: checks_passed.unwrap_or(false),
            reason: reason.ok_or("schema")?,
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
    let mut v = json!({"state":phase,"batch":s.plan.batch,"binding":s.binding,"completed":s.records.len()-s.active().count(),"total":s.plan.tasks.len(),"pendingApproval":s.pending(),"current":s.plan.tasks.get(s.cursor).map(|_|s.assignment(s.cursor)),"next":next});
    if phase == "verified" {
        v["action"] = json!("run independent checks, then AG accept BATCH before committing");
    }
    v["activeAssignments"] = json!(s.active().map(|i|json!({"assignment":s.assignment(i),"state":s.assignment_phase(i),"readOnly":s.plan.tasks[i].read_only})).collect::<Vec<_>>());
    if let Some(r) = s.records.get(s.cursor) {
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
fn parse_settle_flags(id: &str, rest: &[String]) -> Result<(Receipt, bool)> {
    let mut permit = None;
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
                    _ => return Err("usage"),
                }
            }
        }
    }
    Ok((
        Receipt {
            assignment: id.to_owned(),
            native_id: native_id.ok_or("schema")?,
            child_id: child_id.ok_or("schema")?,
            settled,
            pending: pending.unwrap_or(0),
            permit: permit.ok_or("dispatcher_required")?,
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
        lines.push("Check AG status before edits. No checkout mutation until every readOnly sibling has settled.".to_owned());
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
fn activate_current(
    s: &mut State,
    db: &store::Store,
    files: Option<&BTreeMap<String, Entry>>,
    current: &str,
    staged: bool,
    now: u64,
    slots: Option<usize>,
) -> Result<Value> {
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
    s.records.push(Record {
        v31: slots.is_some() || s.plan.tasks.iter().any(|t| t.read_only),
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
    db.save(s)?;
    let mut v = summary(s);
    v["assignment"] = json!(s.assignment(i));
    v["activated"] = json!(now);
    v["skillHash"] = json!(s.skill(i));
    v["canPair"] = json!(slots == Some(2) && s.eligible(2));
    v["scratch"] = json!(s.records[i].scratch);
    v["next"] = json!("delegate");
    v["permit"] = json!(permit);
    let reference = s.assignment(i);
    let brief = inline_brief(s, i);
    v["dispatch"] =
        json!({"role":"developer","assignment":reference,"skillHash":s.skill(i),"brief":brief});
    Ok(v)
}

fn run(args: &[String]) -> Result<Value> {
    if args.is_empty() || matches!(args[0].as_str(), "help" | "--help") {
        return serde_json::from_str(include_str!("help.json")).map_err(|_| "help");
    }
    if args[0] == "capacity" {
        return capacity::query(&args[1..]);
    }
    let (args, slots) = match args {
        [cmd, _, flag, n] if cmd == "activate-next" && flag == "--max-slots" => {
            require(matches!(n.as_str(), "1" | "2"), "slots")?;
            (&args[..2], n.parse().ok())
        }
        _ => (args, None),
    };
    require(args.len() >= 2, "usage")?;
    let (cmd, id) = (args[0].as_str(), args[1].as_str());
    let flag_mode = matches!(cmd, "submit" | "settle" | "approve" | "accept" | "abandon")
        && args.get(2).is_some_and(|v| v.starts_with("--"));
    let chain_file_next = !flag_mode && args.len() == 4 && cmd == "settle" && args[3] == "--next";
    require(
        flag_mode || (2..=3).contains(&args.len()) || chain_file_next,
        "usage",
    )?;
    let extra = args.get(2).map(String::as_str);
    let file = || extra.ok_or("usage");
    match cmd {
        "plan" | "activate-next" | "status" | "review" | "resume" | "task" | "block" => {
            require(extra.is_none(), "usage")?
        }
        "diff" => require(
            matches!(extra, None | Some("--unexpected" | "--research")),
            "usage",
        )?,
        "approve" | "accept" | "abandon" | "submit" | "settle" | "progress" => {
            require(extra.is_some(), "usage")?
        }
        _ => return Err("usage"),
    }
    let db = store::open()?;
    let old = db.load()?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "clock")?
        .as_secs();
    if cmd == "plan" {
        let plan: Plan = input(id)?;
        require(
            plan.schema == SCHEMA && identifier(&plan.batch) && !plan.tasks.is_empty(),
            "schema",
        )?;
        let binding = digest(&plan)?;
        if let Some(s) = old {
            if s.binding == binding {
                return Ok(summary(&s));
            }
            require(s.plan.batch != plan.batch, "batch_reuse")?;
            db.archive(&s)?;
        }
        require(
            !db.dir
                .join(format!("batch-{}.json", plan.batch))
                .try_exists()
                .map_err(|_| "storage")?,
            "batch_reuse",
        )?;
        require(clean()? && head()? == plan.baseline, "baseline")?;
        let base = snapshot()?;
        validate(&plan, &base)?;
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
            acceptance: None,
        };
        db.save(&s)?;
        return Ok(summary(&s));
    }
    let mut s = old.ok_or("no_plan")?;
    let i = s.cursor;
    let assignment = s
        .plan
        .tasks
        .iter()
        .position(|t| format!("{}.{}", s.plan.batch, t.id) == id);
    require(assignment.is_some() || id == s.plan.batch, "reference")?;
    if cmd == "status" {
        return Ok(summary(&s));
    }
    if cmd == "review" {
        let mut v = summary(&s);
        v["acceptance"] = json!(s.acceptance);
        if !s.closed {
            let current = snapshot()?;
            let task = &s.plan.tasks[i.min(s.plan.tasks.len() - 1)];
            let drift = delta(&s.plan, task, &s.base, &current);
            if i == s.records.len() && !drift.is_empty() {
                v["ok"] = json!(false);
                v["next"] = json!("inspect_drift");
                v["drift"] = json!(drift);
            }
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
        require(assignment.is_none() && s.blocked, "state")?;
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
        return activate_current(&mut s, &db, Some(&files), &current, staged, now, slots);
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
    match cmd {
        "progress" if s.assignment_phase(i) == "active" => {
            require(identifier(file()?), "milestone")?;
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
                input(file()?)?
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
                let (r, next) = parse_settle_flags(id, &args[2..])?;
                chain_next = next;
                r
            } else {
                input(file()?)?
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
        _ => return Err("state_or_command"),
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
    if ok && chain_next && s.phase() == "eligible" {
        let serial = s.records[i].v31.then_some(1);
        let mut v = activate_current(&mut s, &db, None, &current, staged, now, serial)?;
        v["settled"] = json!(id);
        v["ok"] = json!(true);
        v["findings"] = json!(f);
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
    let mut v = run(&args).unwrap_or_else(
        |code| json!({"ok":false,"code":code,"next":"review","unevaluated":["remaining_checks"]}),
    );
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
