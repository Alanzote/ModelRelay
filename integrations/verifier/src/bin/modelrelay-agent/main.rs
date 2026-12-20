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
mod contract;
mod preview;
mod scope;
mod store;
use contract::*;
use scope::*;
const SCHEMA: &str = "v3-alpha";
const HASH: &str = "9b4f37413f3bfb5f18882f4babbba08863f2ee1a1c814d04dc6cceca913fe29b";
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
fn info(s: &State, i: usize) -> Value {
    let r = &s.records[i];
    json!({"assignment":s.assignment(i),"state":if i<s.cursor{"verified"}else{s.phase()},"activated":r.activated,"scratch":r.scratch,"skillHash":HASH,"route":"modelrelay/developer","task":s.plan.tasks[i],"progress":r.progress,"protected":s.plan.protected,"binding":s.binding,"baseline":s.head})
}
fn approval(name: &str, s: &State) -> Result<Approval> {
    let a: Approval = input(name)?;
    require(
        a.batch == s.plan.batch
            && a.pending == 0
            && a.native_settled
            && !a.reason.trim().is_empty(),
        "approval",
    )?;
    Ok(a)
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
    let mut v = json!({"state":phase,"batch":s.plan.batch,"binding":s.binding,"completed":s.cursor,"total":s.plan.tasks.len(),"pendingApproval":s.pending(),"current":s.plan.tasks.get(s.cursor).map(|_|s.assignment(s.cursor)),"next":next});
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
fn activate_current(
    s: &mut State,
    db: &store::Store,
    files: Option<&BTreeMap<String, Entry>>,
    current: &str,
    staged: bool,
    now: u64,
) -> Result<Value> {
    let i = s.cursor;
    require(s.phase() == "eligible", "pending_work")?;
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
    v["skillHash"] = json!(HASH);
    v["scratch"] = json!(s.records[i].scratch);
    v["next"] = json!("delegate");
    v["permit"] = json!(permit);
    let reference = s.assignment(i);
    let brief = format!(
        "1) Load modelrelay-developer via native skill. 2) Hash ONLY .opencode/skills/modelrelay-developer/SKILL.md via PowerShell and match SHA256 {HASH}. 3) ONLY AFTER matching hash, emit exact standalone commentary: READY v3-alpha {reference} developer modelrelay/developer {}. 4) Call AG task {reference}. On success submit and stop; on blocker stop immediately and return FAILED without writing or submitting. Never settle.",
        &HASH[..8]
    );
    v["dispatch"] =
        json!({"role":"developer","assignment":reference,"skillHash":HASH,"brief":brief});
    Ok(v)
}

fn run(args: &[String]) -> Result<Value> {
    if args.is_empty() || matches!(args[0].as_str(), "help" | "--help") {
        return serde_json::from_str(include_str!("help.json")).map_err(|_| "help");
    }
    let chain_next = args.len() == 4 && args[0] == "settle" && args[3] == "--next";
    require((2..=3).contains(&args.len()) || chain_next, "usage")?;
    let (cmd, id) = (args[0].as_str(), args[1].as_str());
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
        require(assignment == Some(i) && i < s.records.len(), "inactive")?;
        return Ok(info(&s, i));
    }
    if cmd == "diff" {
        let j = assignment.ok_or("assignment")?;
        let record = s.records.get(j).ok_or("inactive")?;
        let live;
        let changes = if j == i && !s.closed {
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
        let after = if j == i && !s.closed {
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
        s.acceptance = Some(approval(file()?, &s)?);
        s.closed = true;
        db.save(&s)?;
        return Ok(summary(&s));
    }
    require(!s.blocked, "blocked")?;
    if cmd == "block" {
        require(assignment == Some(i) || assignment.is_none(), "inactive")?;
        s.blocked = true;
        db.save(&s)?;
        return Ok(summary(&s));
    }
    let current = head()?;
    let staged = !git(&["diff", "--cached", "--name-only", "HEAD", "--"])?.is_empty();
    let files = snapshot()?;
    if cmd == "approve" || cmd == "accept" {
        let a = approval(file()?, &s)?;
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
            require(
                assignment.is_none() && s.phase() == "verified" && current == s.head,
                "acceptance",
            )?;
            s.acceptance = Some(a);
            s.closed = true;
        }
        db.save(&s)?;
        return Ok(summary(&s));
    }
    if cmd == "activate-next" {
        require(assignment.is_none(), "pending_work")?;
        return activate_current(&mut s, &db, Some(&files), &current, staged, now);
    }
    require(assignment == Some(i) && i < s.records.len(), "inactive")?;
    let changes = delta(&s.plan, &s.plan.tasks[i], &s.base, &files);
    let mut f = Vec::new();
    if staged || current != s.head {
        f.push(json!({"code":"git_drift","severity":"critical"}))
    }
    match cmd {
        "progress" if s.phase() == "active" => {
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
        "submit" if s.phase() == "active" => {
            let sub: Submission = input(file()?)?;
            require(sub.assignment == id, "reference")?;
            f.extend(inspect(&s, &changes, &sub));
            if f.is_empty() {
                s.records[i].submitted_at = Some(now);
                s.records[i].submitted = Some(sub);
                s.records[i].seal = Some(digest(&files)?);
            }
        }
        "settle" if s.phase() == "submitted" => {
            let mut receipt: Receipt = input(file()?)?;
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
            f.extend(receipt_findings(&s, &receipt, now));
            f.extend(inspect(
                &s,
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
        s.cursor += 1;
        s.base = files;
    }
    db.save(&s)?;
    if ok && chain_next && s.phase() == "eligible" {
        let mut v = activate_current(&mut s, &db, None, &current, staged, now)?;
        v["settled"] = json!(id);
        v["ok"] = json!(true);
        v["findings"] = json!(f);
        return Ok(v);
    }
    if ok && cmd == "submit" {
        return Ok(json!({"assignment":id,"state":"submitted","next":"stop_and_return_done"}));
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
