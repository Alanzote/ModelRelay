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
const HASH: &str = "b6020a34a1ff86c4d61f9bee01b3c022684a3e2cc9dde6d707b417beb35443b3";
fn digest<T: Serialize>(t: &T) -> Result<String> {
    pin(&serde_json::to_vec(t).map_err(|_| "json")?)
}
fn input<T: DeserializeOwned>(name: &str) -> Result<T> {
    let p = Path::new(name);
    store::outside(p)?;
    require(
        p.is_file() && p.metadata().map_err(|_| "input")?.len() <= 1048576,
        "input",
    )?;
    serde_json::from_slice(&fs::read(p).map_err(|_| "input")?).map_err(|_| "schema")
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
fn run(args: &[String]) -> Result<Value> {
    if args.is_empty() || matches!(args[0].as_str(), "help" | "--help") {
        return Ok(
            json!({"commands":["plan FILE","activate-next BATCH","task|resume ASSIGNMENT","progress ASSIGNMENT MILESTONE","submit|settle ASSIGNMENT FILE","status BATCH","review BATCH|ASSIGNMENT","diff ASSIGNMENT [--unexpected|--research]","block ASSIGNMENT","approve ASSIGNMENT FILE","accept|abandon BATCH FILE"],"plan":{"schema":SCHEMA,"batch":"B","baseline":"HEAD_SHA","protected":[],"tasks":[{"id":"T","objective":"edit","operations":[{"path":"src","op":"modify"}],"needs":["src"],"dependencies":[],"checks":["test"],"deliverables":["feature"]}]},"submit":{"assignment":"B.T","checks":{"test":0},"delivered":{"feature":"src"},"predicates":{},"outcome":"summary"},"settle":{"assignment":"B.T","nativeId":"observed","childId":"observed","hash":"observed SHA256","route":"modelrelay/developer","events":["HASH","READY","WORK","DONE"],"dispatched":"UTC seconds","finished":"UTC seconds","pending":0,"settled":true},"approval":{"batch":"B","nativeSettled":true,"pending":0,"scopeReviewed":true,"checksPassed":true,"reason":"independent evidence"}}),
        );
    }
    require((2..=3).contains(&args.len()), "usage")?;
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
        v["records"] = if let Some(j) = assignment {
            json!(s.records.get(j).ok_or("inactive")?)
        } else {
            json!(s.records)
        };
        fn redact(record: &mut Value) {
            if let Some(r) = record.as_object_mut() {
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
        require(
            assignment.is_none() && s.phase() == "eligible",
            "pending_work",
        )?;
        require(!staged && current == s.head && files == s.base, "drift")?;
        let t = &s.plan.tasks[i];
        for g in &t.operations {
            require(
                (g.op == "create") != files.contains_key(&g.path),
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
        s.records.push(Record {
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
        db.save(&s)?;
        let mut v = summary(&s);
        v["assignment"] = json!(s.assignment(i));
        v["activated"] = json!(now);
        v["skillHash"] = json!(HASH);
        v["scratch"] = json!(s.records[i].scratch);
        v["next"] = json!("delegate");
        v["dispatch"] = json!({"role":"developer","assignment":s.assignment(i),"skillHash":HASH});
        return Ok(v);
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
                s.records[i].submitted = Some(sub);
                s.records[i].seal = Some(digest(&files)?);
            }
        }
        "settle" if s.phase() == "submitted" => {
            let receipt: Receipt = input(file()?)?;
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
