use serde::Deserialize;
use std::{
    collections::BTreeSet,
    env, fs,
    io::Write,
    path::Path,
    process::{Command, ExitCode},
};

type Result<T> = std::result::Result<T, &'static str>;
fn require(ok: bool, code: &'static str) -> Result<()> {
    if ok { Ok(()) } else { Err(code) }
}

#[derive(Deserialize, Clone, Eq, PartialEq, Ord, PartialOrd)]
#[serde(deny_unknown_fields)]
struct Change {
    op: String,
    path: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    op: String,
    path: String,
    predicate: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Plan {
    reference: String,
    baseline: String,
    role: String,
    route: String,
    skill_hash: String,
    operations: Vec<Grant>,
    protected: Vec<String>,
    inputs: Vec<String>,
    needs: Vec<Change>,
    dependencies: Vec<(String, String)>,
    deliverables: Vec<String>,
    checks: Vec<String>,
    milestone: String,
    batch_start: u64,
    batch_deadline: u64,
    first_dispatch: u64,
    deadline_utc: u64,
    work_minutes: u32,
    investigate_minutes: u32,
    checkpoint_minutes: u32,
    attempts: u32,
    justification: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Evidence {
    plan: String,
    events: Vec<String>,
    native_id: String,
    child_id: String,
    settled: bool,
    pending: u32,
    conflict: bool,
    attempt: u32,
    progress: Vec<(u64, String)>,
    finished: u64,
    predicates: Vec<(String, String)>,
    delivered: Vec<(String, String)>,
    checks: Vec<(String, i32, String)>,
    changes: Vec<Change>,
    minor_deviations: Vec<String>,
}
fn distinct<'a>(items: impl IntoIterator<Item = &'a String>) -> bool {
    let mut seen = BTreeSet::new();
    items
        .into_iter()
        .all(|s| !s.trim().is_empty() && seen.insert(s))
}
fn safe(p: &str) -> bool {
    p.is_ascii()
        && p.split('/').all(|s| {
            !matches!(s, "" | "." | "..")
                && !s.eq_ignore_ascii_case(".git")
                && !s.ends_with(['.', ' '])
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._- +()".contains(&c))
        })
}
fn git(args: &[&str]) -> Result<String> {
    let out = Command::new("git")
        .args(["--no-optional-locks", "-c", "core.fsmonitor=false"])
        .args(args)
        .output()
        .map_err(|_| "git")?;
    require(out.status.success(), "git")?;
    String::from_utf8(out.stdout).map_err(|_| "encoding")
}
// Drain stdout concurrently with the path list to avoid filling either pipe.
fn git_input(args: &[&str], input: &[u8], no_match: bool) -> Result<String> {
    use std::process::Stdio;
    let mut child = Command::new("git")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "git")?;
    let mut stdin = child.stdin.take().ok_or("pipe")?;
    let out = std::thread::scope(|scope| {
        let writer = scope.spawn(move || stdin.write_all(input));
        let out = child.wait_with_output().map_err(|_| "git")?;
        writer.join().map_err(|_| "pipe")?.map_err(|_| "pipe")?;
        Ok(out)
    })?;
    require(
        out.status.success() || (no_match && out.status.code() == Some(1) && out.stdout.is_empty()),
        "git",
    )?;
    String::from_utf8(out.stdout).map_err(|_| "encoding")
}

fn pin(bytes: &[u8]) -> Result<String> {
    Ok(git_input(&["hash-object", "--stdin"], bytes, false)?
        .trim()
        .into())
}

mod baseline;

fn regular(path: &str) -> Result<()> {
    for p in Path::new(path)
        .ancestors()
        .filter(|p| !p.as_os_str().is_empty())
    {
        match fs::symlink_metadata(p) {
            Ok(m) => {
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    require(m.file_attributes() & 0x400 == 0, "reparse")?;
                }
                require(
                    !m.is_symlink()
                        && (if p == Path::new(path) {
                            m.is_file()
                        } else {
                            m.is_dir()
                        }),
                    "link-or-type",
                )?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(_) => return Err("metadata"),
        }
    }
    Ok(())
}
fn changes(cached: bool) -> Result<BTreeSet<Change>> {
    let mut args = vec![
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "--no-renames",
        "--ignore-submodules=none",
        "--name-status",
        "-z",
    ];
    if cached {
        args.push("--cached");
    }
    args.extend(["HEAD", "--"]);
    let raw = git(&args)?;
    let mut fields = raw.split_terminator('\0');
    let mut result = BTreeSet::new();
    while let Some(status) = fields.next() {
        let op = match status {
            "A" => "create",
            "D" => "delete",
            "M" => "modify",
            _ => return Err("unsupported-change"),
        };
        result.insert(Change {
            op: op.into(),
            path: fields.next().ok_or("git-format")?.into(),
        });
    }
    Ok(result)
}
impl Plan {
    fn validate(&self, now: u64) -> Result<()> {
        let ids: Vec<_> = self.reference.split('/').collect();
        require(
            ids.len() == 3
                && ids.iter().all(|id| {
                    id.bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
                        && !id.is_empty()
                })
                && self.role == "developer"
                && self.route == "modelrelay/developer"
                && self.skill_hash
                    == "7538ed4cae7f7eb5ec0008b5e63cd1fad638a09340a22f2787022d30bf2756d2",
            "identity",
        )?;
        require(
            self.batch_start > 0
                && self.batch_start <= self.first_dispatch
                && self.first_dispatch <= now
                && now < self.deadline_utc
                && self.deadline_utc <= self.batch_deadline
                && self.deadline_utc - self.first_dispatch <= u64::from(self.work_minutes) * 60
                && self.investigate_minutes > 0
                && self.checkpoint_minutes > 0
                && self.investigate_minutes.max(self.checkpoint_minutes) <= self.work_minutes
                && self.attempts == 1
                && (self.work_minutes <= 30
                    && self.investigate_minutes <= 8
                    && self.checkpoint_minutes <= 10
                    || !self.justification.trim().is_empty()),
            "budget",
        )?;
        require(
            !self.checks.is_empty()
                && !self.deliverables.is_empty()
                && !self.needs.is_empty()
                && !self.milestone.trim().is_empty()
                && distinct(&self.checks)
                && distinct(&self.deliverables)
                && distinct(self.dependencies.iter().map(|d| &d.0))
                && self
                    .dependencies
                    .iter()
                    .all(|(id, receipt)| id != &self.reference && !receipt.trim().is_empty()),
            "requirements",
        )?;
        require(
            git(&["rev-parse", "--show-prefix"])?.trim().is_empty()
                && git(&["rev-parse", "HEAD"])?.trim() == self.baseline,
            "baseline",
        )?;
        for line in git(&["ls-files", "-v", "-z"])?.split_terminator('\0') {
            require(line.starts_with("H "), "index-flags")?;
        }
        let tree = git(&["ls-tree", "-r", "-z", "HEAD"])?;
        let mut files = BTreeSet::new();
        for item in tree.split_terminator('\0') {
            let (mode, name) = item.split_once('\t').ok_or("git-format")?;
            require(
                mode.starts_with("100") && files.insert(name),
                "unsupported-tree",
            )?;
        }
        for path in self.inputs.iter().chain(&self.protected) {
            require(safe(path) && files.contains(path.as_str()), "missing-input")?;
            regular(path)?;
        }
        let mut seen = BTreeSet::new();
        for g in &self.operations {
            let p = &g.path;
            require(
                safe(p)
                    && !p
                        .split('/')
                        .any(|part| part.eq_ignore_ascii_case(".gitmodules"))
                    && seen.insert(p.to_ascii_lowercase())
                    && !self.protected.iter().any(|x| x.eq_ignore_ascii_case(p)),
                "protected-or-invalid",
            )?;
            regular(p)?;
            require(
                match g.op.as_str() {
                    "create" => !files.iter().any(|x| {
                        x.eq_ignore_ascii_case(p)
                            || x.starts_with(&format!("{p}/"))
                            || p.starts_with(&format!("{x}/"))
                    }),
                    "modify" | "delete" => files.contains(p.as_str()),
                    _ => false,
                } && g.predicate.as_ref().is_none_or(|s| !s.trim().is_empty()),
                "operation",
            )?;
        }
        for name in &seen {
            require(
                !name
                    .match_indices('/')
                    .any(|(i, _)| seen.contains(&name[..i])),
                "path-collision",
            )?;
        }
        for n in &self.needs {
            self.grant(n)?;
        }
        Ok(())
    }
    fn grant(&self, c: &Change) -> Result<&Grant> {
        self.operations
            .iter()
            .find(|g| g.path == c.path && g.op == c.op)
            .ok_or("unauthorized-operation")
    }
    fn verify(&self, e: &Evidence, id: &str, actual: &BTreeSet<Change>, now: u64) -> Result<()> {
        require(!e.conflict, "critical-conflict")?;
        require(
            e.plan == id
                && e.attempt == 1
                && !e.native_id.trim().is_empty()
                && !e.child_id.trim().is_empty(),
            "binding",
        )?;
        require(e.settled && e.pending == 0, "unsettled")?;
        require(
            e.events
                == [
                    format!("HASH {}", self.skill_hash),
                    format!(
                        "READY v2.6 {} {} {} {}",
                        self.reference,
                        self.role,
                        self.route,
                        &self.skill_hash[..8]
                    ),
                    "WORK".into(),
                    format!("DONE {}", self.reference),
                ],
            "receipt",
        )?;
        require(
            e.finished <= now
                && e.finished <= self.deadline_utc
                && e.progress
                    .first()
                    .is_some_and(|(_, s)| s == &self.milestone),
            "milestone",
        )?;
        let mut last = self.first_dispatch;
        let mut interval = self.investigate_minutes;
        for (time, fact) in &e.progress {
            require(
                !fact.trim().is_empty() && *time >= last && time - last <= u64::from(interval) * 60,
                "progress",
            )?;
            interval = self.checkpoint_minutes;
            last = *time;
        }
        require(
            e.finished >= last
                && e.finished - last <= u64::from(interval) * 60
                && distinct(e.progress.iter().map(|x| &x.1)),
            "progress",
        )?;
        require(
            distinct(e.predicates.iter().map(|x| &x.0))
                && e.predicates.iter().all(|x| !x.1.trim().is_empty()),
            "predicate",
        )?;
        for c in actual {
            if let Some(key) = &self.grant(c)?.predicate {
                require(e.predicates.iter().any(|x| &x.0 == key), "predicate")?;
            }
        }
        require(
            e.changes.len() == actual.len()
                && e.changes.iter().cloned().collect::<BTreeSet<_>>() == *actual
                && self.needs.iter().all(|c| actual.contains(c)),
            "changes",
        )?;
        require(
            e.delivered.len() == self.deliverables.len()
                && self.deliverables.iter().all(|d| {
                    e.delivered
                        .iter()
                        .any(|(k, v)| k == d && !v.trim().is_empty())
                }),
            "deliverable",
        )?;
        require(
            e.checks.len() == self.checks.len()
                && self.checks.iter().all(|d| {
                    e.checks
                        .iter()
                        .any(|(k, exit, v)| k == d && *exit == 0 && !v.trim().is_empty())
                }),
            "checks",
        )
    }
}

// A serial batch shares one baseline and byte pin. Ordered references make
// forward dependencies and cycles invalid without scheduling any work.
fn records<T: serde::de::DeserializeOwned>(bytes: &[u8], code: &'static str) -> Result<Vec<T>> {
    if bytes.iter().find(|c| !c.is_ascii_whitespace()) == Some(&b'[') {
        serde_json::from_slice(bytes).map_err(|_| code)
    } else {
        serde_json::from_slice(bytes)
            .map(|item| vec![item])
            .map_err(|_| code)
    }
}
fn validate_batch(plans: &[Plan], now: u64) -> Result<()> {
    let first = plans.first().ok_or("empty")?;
    let mut refs = BTreeSet::new();
    let mut paths = BTreeSet::new();
    let mut prior = first.first_dispatch;
    for p in plans {
        p.validate(now.max(p.first_dispatch))?;
        require(
            p.batch_start == first.batch_start
                && p.batch_deadline == first.batch_deadline
                && p.first_dispatch >= prior
                && p.reference.split('/').next() == first.reference.split('/').next()
                && refs.insert(&p.reference),
            "batch",
        )?;
        prior = p.first_dispatch;
        for (dep, proof) in &p.dependencies {
            if plans.iter().any(|q| &q.reference == dep) {
                require(refs.contains(dep) && proof == "prior", "dependency")?;
            } else {
                require(proof != "prior", "dependency")?;
            }
        }
        for g in &p.operations {
            require(
                paths.insert(g.path.to_ascii_lowercase())
                    && !plans
                        .iter()
                        .any(|q| q.protected.iter().any(|x| x.eq_ignore_ascii_case(&g.path))),
                "overlap",
            )?;
        }
    }
    require(
        first.batch_start <= now && first.first_dispatch <= now,
        "clock",
    )?;
    Ok(())
}
fn run() -> Result<(String, usize)> {
    let args: Vec<_> = env::args().skip(1).collect();
    require(
        matches!(args.as_slice(),[mode,_,_] if mode=="plan")
            || matches!(args.as_slice(),[mode,_,_,_,_] if mode=="result"),
        "usage",
    )?;
    let bytes = fs::read(&args[1]).map_err(|_| "input")?;
    let plans: Vec<Plan> = records(&bytes, "assignment-json")?;
    let now = args[2].parse().map_err(|_| "clock")?;

    validate_batch(
        &plans,
        if args.len() == 3 {
            now
        } else {
            plans.first().ok_or("empty")?.first_dispatch
        },
    )?;
    if args.len() == 3 {
        for grant in plans.iter().flat_map(|p| &p.operations) {
            if grant.op == "create" {
                // Check with the filesystem's own case and alias rules.
                require(
                    !Path::new(&grant.path)
                        .try_exists()
                        .map_err(|_| "metadata")?,
                    "create-target-exists",
                )?;
            }
        }
    }
    let mut actual = changes(false)?;
    let staged = changes(true)?;
    require(staged.is_subset(&actual), "index-divergence")?;
    if !staged.is_empty() {
        let unstaged = git(&[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--name-only",
            "-z",
            "--",
        ])?;
        require(
            !unstaged
                .split_terminator('\0')
                .any(|path| staged.iter().any(|c| c.path == path)),
            "index-divergence",
        )?;
    }
    let snapshot = baseline::observe(&plans, &mut actual)?;
    let id =
        pin(&serde_json::to_vec(&("ignored-v1", pin(&bytes)?, snapshot)).map_err(|_| "encoding")?)?;
    if args.len() == 3 {
        require(actual.is_empty(), "dirty-baseline")?;
        return Ok((id, 0));
    }
    require(args[3] == id, "plan-or-ignored-baseline-changed")?;
    let evidence: Vec<Evidence> =
        records(&fs::read(&args[4]).map_err(|_| "input")?, "evidence-json")?;
    require(
        evidence.len() == plans.len()
            && distinct(evidence.iter().map(|e| &e.native_id))
            && distinct(evidence.iter().map(|e| &e.child_id)),
        "attempts",
    )?;
    let mut remaining = actual;
    let mut deviations = 0;
    let mut last = 0;
    for (p, e) in plans.iter().zip(&evidence) {
        require(last <= p.first_dispatch, "overlapping-work")?;
        let scoped = remaining.extract_if(.., |c| p.grant(c).is_ok()).collect();
        p.verify(e, &id, &scoped, now)?;
        last = e.finished;
        deviations += e.minor_deviations.len();
    }
    require(remaining.is_empty(), "unauthorized-operation")?;
    Ok((id, deviations))
}
const HELP: &str = "ModelRelay v2.6 standalone implementation verifier (shell executable)
Root Architect only. Run from the idle Git root with clean tracked files. Keep JSON outside it.
Before dispatch: modelrelay-verify plan ASSIGNMENT.json UTC_SECONDS
After settlement: modelrelay-verify result ASSIGNMENT.json UTC_SECONDS PLAN_ID EVIDENCE.json
Use current Unix seconds each time. Preserve the original assignment bytes and
the plan ID returned by preflight. Existing ignored files are frozen. Use out-of-tree builds.
Require exit 0 and JSON ok=true for each check. Stop on missing or failed
verification. Manual review cannot replace either check. Independently verify
authority, semantics, tests and native settlement. See docs/v26.md in ModelRelay.";

fn main() -> ExitCode {
    if env::args_os().skip(1).eq([std::ffi::OsStr::new("--help")]) {
        println!("{HELP}");
        return ExitCode::SUCCESS;
    }
    let (data, code) = match run() {
        Ok((plan, count)) => (
            serde_json::json!({"ok":true,"plan":plan,"minorDeviations":count}),
            0,
        ),
        Err("usage") => (
            serde_json::json!({"ok":false,"finding":"usage","help":HELP}),
            2,
        ),
        Err(reason) => (
            serde_json::json!({"ok":false,"finding":reason}),
            if matches!(
                reason,
                "input"
                    | "git"
                    | "encoding"
                    | "clock"
                    | "assignment-json"
                    | "evidence-json"
                    | "pipe"
            ) {
                2
            } else {
                1
            },
        ),
    };
    println!("{data}");
    ExitCode::from(code)
}
