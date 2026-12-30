use crate::{
    Result,
    contract::{Plan, State, Task, identifier, validate_override},
    engine::{AgentError, AgentResult, ValidationIssue, digest_in},
    git_in, git_input_bytes_in, git_input_in, regular_in, require, safe,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    pub path: String,
    pub op: String,
    pub predicate: Option<String>,
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Workspace {
    pub path: String,
    pub kind: String,
    pub ops: Vec<String>,
}

#[derive(Deserialize, Serialize, PartialEq, Clone, Debug)]
pub struct Entry {
    pub(crate) hash: String,
    pub(crate) ignored: bool,
    pub(crate) mode: u32,
}

impl Entry {
    pub fn is_link(&self) -> bool {
        self.hash.starts_with("link:")
    }

    pub fn is_ignored_dir(&self) -> bool {
        self.ignored && self.hash.starts_with("ignored-dir")
    }
}

pub type Snapshot = BTreeMap<String, Entry>;

pub fn under(path: &str, dir: &str) -> bool {
    path.eq_ignore_ascii_case(dir)
        || path
            .to_ascii_lowercase()
            .starts_with(&(dir.to_ascii_lowercase() + "/"))
}

pub fn valid_op(s: &str) -> bool {
    matches!(s, "modify" | "create" | "delete")
}

pub fn tracked_only(files: &Snapshot) -> Snapshot {
    files
        .iter()
        .filter(|(_, e)| !e.ignored)
        .map(|(p, e)| (p.clone(), e.clone()))
        .collect()
}

/// Returns true iff two writer tasks have strictly disjoint file scopes so they may safely run
/// concurrently in isolated linked worktrees:
/// - zero grant-path overlap or parent/child path-prefix collision between `a.operations` and `b.operations`;
/// - zero grant-vs-workspace collision between one task's `operations` and the other's `workspaces`.
///
/// Two worktree writers MAY share the same gitignored `kind: "generated"` workspace path
/// (e.g. `build/` or `target/`) because each runs in its own linked worktree and `generated`
/// files are never integrated onto the main checkout.
pub fn tasks_disjoint(a: &Task, b: &Task) -> bool {
    for ga in &a.operations {
        for gb in &b.operations {
            if under(&ga.path, &gb.path) || under(&gb.path, &ga.path) {
                return false;
            }
        }
        for wb in &b.workspaces {
            if under(&ga.path, &wb.path) || under(&wb.path, &ga.path) {
                return false;
            }
        }
    }
    for gb in &b.operations {
        for wa in &a.workspaces {
            if under(&gb.path, &wa.path) || under(&wa.path, &gb.path) {
                return false;
            }
        }
    }
    true
}

/// Normalize CRLF (`\r\n`) to LF (`\n`) for pure text-only EOL equivalence checks.
fn normalize_crlf(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\r' && bytes.get(i + 1) == Some(&b'\n') {
            out.push(b'\n');
            i += 2;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    out
}

fn is_eol_only_text_match(a: &[u8], b: &[u8]) -> bool {
    !a.contains(&0) && !b.contains(&0) && normalize_crlf(a) == normalize_crlf(b)
}

/// Parse `git cat-file --batch` stdout stream for `count` requested `HEAD:<path>` specs.
/// Returns `Some(blob_bytes)` for each existing blob and `None` for missing/non-blob entries.
fn parse_cat_file_batch(raw: &[u8], count: usize) -> Result<Vec<Option<Vec<u8>>>> {
    let mut out = Vec::with_capacity(count);
    let mut pos = 0;
    for _ in 0..count {
        let nl = raw[pos..]
            .iter()
            .position(|&b| b == b'\n')
            .ok_or("inventory")?;
        let header = std::str::from_utf8(&raw[pos..pos + nl]).map_err(|_| "encoding")?;
        let header = header.trim_end_matches('\r');
        pos += nl + 1;
        let parts: Vec<&str> = header.split_whitespace().collect();
        if parts.len() == 3 && parts[1] == "blob" {
            let size: usize = parts[2].parse().map_err(|_| "inventory")?;
            let end = pos.checked_add(size).ok_or("inventory")?;
            require(end < raw.len() && raw[end] == b'\n', "inventory")?;
            out.push(Some(raw[pos..end].to_vec()));
            pos = end + 1;
        } else if parts.len() == 3 {
            let size: usize = parts[2].parse().map_err(|_| "inventory")?;
            let end = pos.checked_add(size).ok_or("inventory")?;
            require(end < raw.len() && raw[end] == b'\n', "inventory")?;
            out.push(None);
            pos = end + 1;
        } else {
            out.push(None);
        }
    }
    Ok(out)
}

/// Reconcile cross-checkout CRLF/LF checkout differences between `head_base` (captured from
/// `main`'s on-disk working tree at `HEAD`) and a linked worktree `wt_root` at the same `HEAD`.
///
/// For any tracked non-symlink file whose raw hash differs ONLY because `git worktree add`
/// materialized LF vs CRLF on disk, verifies BOTH that `git diff --name-only -z --no-ext-diff HEAD --`
/// does not report the path dirty AND that `wt_root/<p>` matches committed `HEAD:<p>` byte-for-byte
/// after CRLF->LF normalization (rejecting binary files and any real content edit).
/// Uses a single batched `git cat-file --batch` invocation so reconciliation stays O(1) subprocesses.
pub fn reconcile_worktree_base(
    wt_root: &Path,
    head_base: &Snapshot,
    wt_files: &Snapshot,
) -> Result<Snapshot> {
    let mut base = head_base.clone();
    let candidates: Vec<String> = head_base
        .iter()
        .filter_map(|(p, b)| {
            if b.ignored || b.is_link() {
                return None;
            }
            let w = wt_files.get(p)?;
            if !w.ignored && !w.is_link() && b.mode == w.mode && b.hash != w.hash {
                Some(p.clone())
            } else {
                None
            }
        })
        .collect();
    if candidates.is_empty() {
        return Ok(base);
    }
    let dirty_raw = git_in(
        wt_root,
        &["diff", "--name-only", "-z", "--no-ext-diff", "HEAD", "--"],
    )?;
    let dirty: BTreeSet<&str> = dirty_raw.split_terminator('\0').collect();
    let clean_candidates: Vec<String> = candidates
        .into_iter()
        .filter(|p| !dirty.contains(p.as_str()) && regular_in(wt_root, p).is_ok())
        .collect();
    if clean_candidates.is_empty() {
        return Ok(base);
    }
    let mut stdin_buf = Vec::new();
    for p in &clean_candidates {
        stdin_buf.extend_from_slice(b"HEAD:");
        stdin_buf.extend_from_slice(p.as_bytes());
        stdin_buf.push(b'\n');
    }
    let batch_out = git_input_bytes_in(wt_root, &["cat-file", "--batch"], &stdin_buf, false)?;
    let blobs = parse_cat_file_batch(&batch_out, clean_candidates.len())?;
    for (p, blob_opt) in clean_candidates.into_iter().zip(blobs) {
        let Some(head_bytes) = blob_opt else {
            continue;
        };
        let Ok(wt_bytes) = fs::read(wt_root.join(&p)) else {
            continue;
        };
        if is_eol_only_text_match(&wt_bytes, &head_bytes)
            && let Some(w) = wt_files.get(&p)
        {
            base.insert(p, w.clone());
        }
    }
    Ok(base)
}

/// Atomically copy tracked deltas (`src_base -> src_target`, optionally filtered to `allowed_paths`)
/// from `src_root` into `dst_root`.
/// Pre-validates every destination path (no symlinks/reparse points, strict hash parity against
/// `dst_expected_base` -> fails closed with `"integration_conflict"` before ANY write) and rolls
/// back on I/O error.
pub fn apply_tracked_deltas(
    src_root: &Path,
    dst_root: &Path,
    src_base: &Snapshot,
    src_target: &Snapshot,
    dst_expected_base: &Snapshot,
    allowed_paths: Option<&BTreeSet<String>>,
) -> AgentResult<Vec<String>> {
    use std::io::Write;

    let mut ops: Vec<(String, &'static str)> = Vec::new();
    for p in src_base
        .keys()
        .chain(src_target.keys())
        .collect::<BTreeSet<_>>()
    {
        if let Some(filter) = allowed_paths
            && !filter.contains(p)
        {
            continue;
        }
        let b = src_base.get(p);
        let t = src_target.get(p);
        if b == t {
            continue;
        }
        if b.is_some_and(|e| e.ignored || e.is_link())
            || t.is_some_and(|e| e.ignored || e.is_link())
        {
            return Err("integration_conflict".into());
        }
        require(safe(p), "integration_conflict")?;
        let op_kind = match (b, t) {
            (None, Some(_)) => "create",
            (Some(_), None) => "delete",
            (Some(_), Some(_)) => "modify",
            (None, None) => continue,
        };
        ops.push((p.clone(), op_kind));
    }
    if ops.is_empty() {
        return Ok(Vec::new());
    }

    // Strict pre-validation pass BEFORE mutating a single file.
    for (p, _) in &ops {
        regular_in(dst_root, p)?;
    }
    let op_paths: Vec<String> = ops.iter().map(|(p, _)| p.clone()).collect();
    let dst_snap = snapshot_paths_in(dst_root, &op_paths)?;
    let mut backups: Vec<(String, Option<Vec<u8>>)> = Vec::new();
    let mut payloads: Vec<(String, Option<Vec<u8>>)> = Vec::new();

    for (p, op_kind) in &ops {
        if dst_snap.get(p) != dst_expected_base.get(p) {
            return Err("integration_conflict".into());
        }
        let dst_full = dst_root.join(p);
        let prior_bytes = if dst_full.exists() {
            Some(fs::read(&dst_full).map_err(|_| "storage")?)
        } else {
            None
        };
        backups.push((p.clone(), prior_bytes));

        if *op_kind == "delete" {
            payloads.push((p.clone(), None));
        } else {
            regular_in(src_root, p)?;
            let src_bytes = fs::read(src_root.join(p)).map_err(|_| "storage")?;
            payloads.push((p.clone(), Some(src_bytes)));
        }
    }

    // Atomic apply via temp + sync + rename, with full rollback on any I/O failure.
    let mut applied: Vec<usize> = Vec::new();
    let apply_res = (|| -> Result<()> {
        for (idx, (p, bytes_opt)) in payloads.iter().enumerate() {
            let dst_full = dst_root.join(p);
            if let Some(bytes) = bytes_opt {
                if let Some(parent) = dst_full.parent() {
                    fs::create_dir_all(parent).map_err(|_| "storage")?;
                }
                regular_in(dst_root, p)?;
                let stage_name = format!(".mr-wt-stage-{}-{}", std::process::id(), idx);
                let temp = dst_full.parent().ok_or("storage")?.join(stage_name);
                let mut f = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&temp)
                    .map_err(|_| "storage")?;
                let wr = f.write_all(bytes).and_then(|()| f.sync_all());
                drop(f);
                if wr.is_err() {
                    let _ = fs::remove_file(&temp);
                    return Err("storage");
                }
                if fs::rename(&temp, &dst_full).is_err() {
                    let _ = fs::remove_file(&temp);
                    return Err("storage");
                }
            } else if dst_full.exists() {
                fs::remove_file(&dst_full).map_err(|_| "storage")?;
            }
            applied.push(idx);
        }
        Ok(())
    })();

    if let Err(err) = apply_res {
        for idx in applied.into_iter().rev() {
            let (ref p, ref prior) = backups[idx];
            let dst_full = dst_root.join(p);
            match prior {
                Some(bytes) => {
                    let _ = fs::write(&dst_full, bytes);
                }
                None => {
                    let _ = fs::remove_file(&dst_full);
                }
            }
        }
        return Err(err.into());
    }

    Ok(ops.into_iter().map(|(p, _)| p).collect())
}

/// Build the effective `Task` view for assignment `i`, combining the immutable frozen plan task
/// with any Architect-authorized `ScopeAmendment` file grants and workspaces for `task_id`.
pub fn effective_task(s: &State, i: usize) -> Task {
    effective_task_with(s, i, &[], &[])
}

pub fn effective_task_with(
    s: &State,
    i: usize,
    extra_grants: &[Grant],
    extra_workspaces: &[Workspace],
) -> Task {
    let mut t = s.plan.tasks[i].clone();
    for amendment in s.amendments.iter().filter(|a| a.task_id == t.id) {
        merge_grants(&mut t.operations, &amendment.grants);
        merge_workspaces(&mut t.workspaces, &amendment.workspaces);
    }
    merge_grants(&mut t.operations, extra_grants);
    merge_workspaces(&mut t.workspaces, extra_workspaces);
    t
}

pub fn effective_tasks(s: &State, up_to: usize) -> Vec<Task> {
    (0..up_to.min(s.plan.tasks.len()))
        .map(|k| effective_task(s, k))
        .collect()
}

fn merge_grants(dest: &mut Vec<Grant>, incoming: &[Grant]) {
    for g in incoming {
        if !dest.iter().any(|e| e.path.eq_ignore_ascii_case(&g.path)) {
            dest.push(g.clone());
        }
    }
}

fn merge_workspaces(dest: &mut Vec<Workspace>, incoming: &[Workspace]) {
    for w in incoming {
        if let Some(existing) = dest
            .iter_mut()
            .find(|e| e.path.eq_ignore_ascii_case(&w.path) && e.kind == w.kind)
        {
            for op in &w.ops {
                if !existing.ops.iter().any(|o| o == op) {
                    existing.ops.push(op.clone());
                }
            }
        } else {
            dest.push(w.clone());
        }
    }
}

fn plan_ancestors(plan: &Plan) -> BTreeMap<String, BTreeSet<String>> {
    let mut ancestors: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for t in &plan.tasks {
        let mut reach = BTreeSet::new();
        for (dep_id, _) in &t.dependencies {
            reach.insert(dep_id.clone());
            if let Some(prev) = ancestors.get(dep_id) {
                reach.extend(prev.iter().cloned());
            }
        }
        ancestors.insert(t.id.clone(), reach);
    }
    ancestors
}

/// Validate Architect-amended file grants (`operations`) and workspace additions against:
/// - path safety, regular-file checks, protected paths, and `.modelrelay/` metadata rules;
/// - duplicate/conflicting grants within the amendment or against the task's effective scope;
/// - baseline existence consistency against `base_snap` (`create` vs `modify`/`delete`);
/// - strict disjointness with any other currently active writer sibling;
/// - non-overlap with unactivated non-dependent future tasks and lifecycle consistency with
///   dependent future tasks.
#[allow(clippy::too_many_arguments)]
pub fn validate_amended_scope(
    target_root: &Path,
    s: &State,
    i: usize,
    prev_eff: &Task,
    base_snap: &Snapshot,
    grants: &[Grant],
    extra_workspaces: &[Workspace],
    issues: &mut Vec<ValidationIssue>,
) {
    let tid = prev_eff.id.as_str();
    let mut seen_in_req = BTreeSet::new();
    for g in grants {
        let valid_grant = safe(&g.path)
            && seen_in_req.insert(g.path.to_ascii_lowercase())
            && valid_op(&g.op)
            && g.predicate.as_ref().is_none_or(|p| !p.trim().is_empty());
        if !valid_grant {
            issues.push(
                ValidationIssue::error(
                    "grant",
                    format!(
                        "task {tid}: invalid or duplicate amended grant for '{}'",
                        g.path
                    ),
                )
                .with_field("operations")
                .with_task(tid)
                .with_path(&g.path),
            );
            continue;
        }
        if s.plan.protected.iter().any(|p| under(&g.path, p))
            || crate::project_settings::is_modelrelay_metadata_path(&g.path)
        {
            issues.push(
                ValidationIssue::critical(
                    "protected",
                    format!(
                        "task {tid}: amended grant '{}' targets a protected or ModelRelay metadata path",
                        g.path
                    ),
                )
                .with_field("operations")
                .with_task(tid)
                .with_path(&g.path),
            );
            continue;
        }
        if let Err(code) = regular_in(target_root, &g.path) {
            issues.push(
                ValidationIssue::error(
                    code,
                    format!(
                        "task {tid}: unsafe or symlinked amended grant path '{}'",
                        g.path
                    ),
                )
                .with_field("operations")
                .with_task(tid)
                .with_path(&g.path),
            );
            continue;
        }
        if prev_eff
            .operations
            .iter()
            .any(|existing| existing.path.eq_ignore_ascii_case(&g.path))
        {
            issues.push(
                ValidationIssue::error(
                    "grant",
                    format!(
                        "task {tid}: path '{}' is already granted in the task's effective operations",
                        g.path
                    ),
                )
                .with_field("operations")
                .with_task(tid)
                .with_path(&g.path),
            );
            continue;
        }
        if prev_eff
            .workspaces
            .iter()
            .chain(extra_workspaces.iter())
            .any(|w| under(&g.path, &w.path) || under(&w.path, &g.path))
        {
            issues.push(
                ValidationIssue::error(
                    "grant",
                    format!(
                        "task {tid}: amended grant '{}' overlaps a declared workspace",
                        g.path
                    ),
                )
                .with_field("operations")
                .with_task(tid)
                .with_path(&g.path),
            );
            continue;
        }
        let exists_in_base = base_snap.contains_key(&g.path);
        if (g.op == "create") == exists_in_base {
            let detail = if g.op == "create" {
                format!(
                    "task {tid}: amended operation 'create' conflicts with existing path '{}' in task baseline (use 'modify')",
                    g.path
                )
            } else {
                format!(
                    "task {tid}: amended operation '{}' requires '{}' to exist in task baseline (use 'create')",
                    g.op, g.path
                )
            };
            issues.push(
                ValidationIssue::error("operation", detail)
                    .with_field("operations")
                    .with_task(tid)
                    .with_path(&g.path),
            );
        }
    }

    let eff_candidate = effective_task_with(s, i, grants, extra_workspaces);
    for j in s.active() {
        if j == i || s.plan.tasks[j].read_only {
            continue;
        }
        let sibling = effective_task(s, j);
        if !tasks_disjoint(&eff_candidate, &sibling) {
            issues.push(
                ValidationIssue::error(
                    "undeclared_overlap",
                    format!(
                        "task {tid}: amended scope overlaps active parallel sibling '{}'",
                        sibling.id
                    ),
                )
                .with_field("operations")
                .with_task(tid),
            );
        }
    }

    let ancestors = plan_ancestors(&s.plan);
    for (k, future_raw) in s.plan.tasks.iter().enumerate() {
        if k == i || s.records.get(k).is_some() || future_raw.read_only {
            continue;
        }
        let future_eff = effective_task(s, k);
        let depends_on_i = ancestors
            .get(&future_raw.id)
            .is_some_and(|a| a.contains(tid));
        if !depends_on_i {
            for g in grants {
                let overlaps_op = future_eff
                    .operations
                    .iter()
                    .any(|fg| under(&g.path, &fg.path) || under(&fg.path, &g.path));
                let overlaps_ws = future_eff
                    .workspaces
                    .iter()
                    .any(|fw| under(&g.path, &fw.path) || under(&fw.path, &g.path));
                if overlaps_op || overlaps_ws {
                    issues.push(
                        ValidationIssue::error(
                            "undeclared_overlap",
                            format!(
                                "task {tid}: amended grant '{}' overlaps unactivated independent task '{}' without a dependency edge",
                                g.path, future_raw.id
                            ),
                        )
                        .with_field("operations")
                        .with_task(tid)
                        .with_path(&g.path),
                    );
                }
            }
            for w in extra_workspaces {
                let overlaps_op = future_eff
                    .operations
                    .iter()
                    .any(|fg| under(&fg.path, &w.path) || under(&w.path, &fg.path));
                if overlaps_op {
                    issues.push(
                        ValidationIssue::error(
                            "undeclared_overlap",
                            format!(
                                "task {tid}: amended workspace '{}' overlaps unactivated independent task '{}'",
                                w.path, future_raw.id
                            ),
                        )
                        .with_field("workspaces")
                        .with_task(tid)
                        .with_path(&w.path),
                    );
                }
            }
        } else {
            for g in grants {
                for fg in &future_eff.operations {
                    if !fg.path.eq_ignore_ascii_case(&g.path) {
                        continue;
                    }
                    if g.op == "create" && fg.op == "create" {
                        issues.push(
                            ValidationIssue::error(
                                "operation",
                                format!(
                                    "task {tid}: amended 'create' for '{}' conflicts with dependent task '{}' also declaring 'create'",
                                    g.path, future_raw.id
                                ),
                            )
                            .with_field("operations")
                            .with_task(tid)
                            .with_path(&g.path),
                        );
                    } else if g.op == "delete" && matches!(fg.op.as_str(), "modify" | "delete") {
                        issues.push(
                            ValidationIssue::error(
                                "operation",
                                format!(
                                    "task {tid}: amended 'delete' for '{}' breaks dependent task '{}' declaring '{}'",
                                    g.path, future_raw.id, fg.op
                                ),
                            )
                            .with_field("operations")
                            .with_task(tid)
                            .with_path(&g.path),
                        );
                    }
                }
            }
        }
    }
}

/// Validate a workspace declaration against `protected` paths and local filesystem safety.
pub fn validate_workspace_decl(
    project: &Path,
    protected: &[String],
    w: &Workspace,
) -> std::result::Result<(), &'static str> {
    if !safe(&w.path)
        || crate::project_settings::is_modelrelay_metadata_path(&w.path)
        || !matches!(w.kind.as_str(), "generated" | "research")
        || w.ops.is_empty()
        || !w.ops.iter().all(|o| valid_op(o))
        || protected
            .iter()
            .any(|p| under(p, &w.path) || under(&w.path, p))
    {
        return Err("workspace");
    }
    regular_in(project, &format!("{}/.probe", w.path))
}

/// Collect ALL validation blockers across the entire plan in a single non-mutating pass.
pub fn collect_plan_issues(project: &Path, plan: &Plan, files: &Snapshot) -> Vec<ValidationIssue> {
    collect_plan_issues_with_defaults(project, plan, files, &BTreeSet::new())
}

/// Collect ALL validation blockers across the plan, allowing `inherited_protected` paths from
/// project settings even if a local clone does not currently contain those files on disk.
pub fn collect_plan_issues_with_defaults(
    project: &Path,
    plan: &Plan,
    files: &Snapshot,
    inherited_protected: &BTreeSet<String>,
) -> Vec<ValidationIssue> {
    let mut issues = Vec::new();
    for p in &plan.protected {
        let ok_presence = inherited_protected.contains(p) || files.keys().any(|k| under(k, p));
        if !(safe(p) && ok_presence) {
            issues.push(
                ValidationIssue::error(
                    "protected_input",
                    format!("protected path '{p}' is invalid or missing from baseline"),
                )
                .with_path(p),
            );
        }
    }
    let mut seen = BTreeSet::new();
    let mut ids = BTreeSet::new();
    let mut ancestors: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut available: BTreeSet<_> = files.keys().cloned().collect();
    let mut owners = BTreeMap::new();
    for t in &plan.tasks {
        let tid = t.id.as_str();
        if !(identifier(tid)
            && ids.insert(tid.to_ascii_lowercase())
            && !t.objective.trim().is_empty()
            && t.estimate > 0
            && t.attempts == 1)
        {
            issues.push(
                ValidationIssue::error(
                    "task",
                    format!("task '{tid}': invalid id, duplicate id, empty objective, estimate <= 0, or attempts != 1"),
                )
                .with_task(tid),
            );
        }
        if let Some(ref ov) = t.route_override
            && let Err(msg) = validate_override(ov)
        {
            issues.push(
                ValidationIssue::error("override", format!("task {tid}: {msg}"))
                    .with_task(tid)
                    .with_field("override"),
            );
        }
        if t.read_only {
            if !(t.operations.is_empty() && t.needs.is_empty() && t.workspaces.is_empty()) {
                issues.push(
                    ValidationIssue::error(
                        "read_only",
                        format!(
                            "task {tid}: readOnly tasks must have empty operations, needs and workspaces"
                        ),
                    )
                    .with_task(tid)
                    .with_hint("remove operations/needs/workspaces or set readOnly: false"),
                );
            }
        } else if t.operations.is_empty() {
            issues.push(
                ValidationIssue::error(
                    "requirements",
                    format!("task {tid}: non-readOnly task requires at least one operation"),
                )
                .with_task(tid)
                .with_field("operations"),
            );
        }
        if !(t.needs.iter().all(|v| !v.trim().is_empty())
            && t.needs.iter().collect::<BTreeSet<_>>().len() == t.needs.len())
        {
            issues.push(
                ValidationIssue::error(
                    "requirements",
                    format!("task {tid}: needs must contain unique non-empty paths"),
                )
                .with_task(tid)
                .with_field("needs"),
            );
        }
        for (field, names) in [("checks", &t.checks), ("deliverables", &t.deliverables)] {
            if !(!names.is_empty()
                && names.iter().all(|v| !v.trim().is_empty())
                && names.iter().collect::<BTreeSet<_>>().len() == names.len())
            {
                issues.push(
                    ValidationIssue::error(
                        "requirements",
                        format!(
                            "task {tid}: {field} must be non-empty with unique non-empty names"
                        ),
                    )
                    .with_task(tid)
                    .with_field(field),
                );
            }
        }
        // The submitted order is a topological order, never infer missing edges.
        let mut edges = BTreeSet::new();
        let mut reach = BTreeSet::new();
        for (id, kind) in &t.dependencies {
            if !(edges.insert(id)
                && seen.contains(id)
                && matches!(
                    kind.as_str(),
                    "completed" | "verified" | "accepted" | "committed" | "decision"
                ))
            {
                issues.push(
                    ValidationIssue::error(
                        "dependency",
                        format!("task {tid}: invalid, duplicate or out-of-order dependency ({id}, {kind})"),
                    )
                    .with_task(tid)
                    .with_field("dependencies")
                    .with_hint("dependencies must be unique [earlierTaskId, kind] pairs in topological order"),
                );
            } else {
                reach.insert(id.clone());
                if let Some(prev) = ancestors.get(id) {
                    reach.extend(prev.iter().cloned());
                }
            }
        }
        ancestors.insert(t.id.clone(), reach);
        seen.insert(t.id.clone());
        let mut paths = BTreeSet::new();
        if !t.milestones.iter().all(|m| identifier(m)) {
            issues.push(
                ValidationIssue::error(
                    "milestone",
                    format!("task {tid}: invalid milestone identifier"),
                )
                .with_task(tid)
                .with_field("milestones"),
            );
        }
        for g in &t.operations {
            let valid_grant = safe(&g.path)
                && paths.insert(g.path.to_ascii_lowercase())
                && valid_op(&g.op)
                && g.predicate.as_ref().is_none_or(|p| !p.trim().is_empty());
            if !valid_grant {
                issues.push(
                    ValidationIssue::error(
                        "grant",
                        format!("task {tid}: invalid or duplicate grant for '{}'", g.path),
                    )
                    .with_task(tid)
                    .with_path(&g.path),
                );
                continue;
            }
            if let Err(code) = regular_in(project, &g.path) {
                issues.push(
                    ValidationIssue::error(
                        code,
                        format!("task {tid}: unsafe or symlinked grant path '{}'", g.path),
                    )
                    .with_task(tid)
                    .with_path(&g.path),
                );
            }
            if let Some(prior) = owners.insert(g.path.to_ascii_lowercase(), &t.id)
                && !ancestors.get(&t.id).is_some_and(|a| a.contains(prior))
            {
                issues.push(
                    ValidationIssue::error(
                        "undeclared_overlap",
                        format!(
                            "task {tid} overlaps {prior} on {} without depending on {prior} (directly or transitively)",
                            g.path
                        ),
                    )
                    .with_task(tid)
                    .with_path(&g.path)
                    .with_hint("add [priorTaskId, \"completed\"] (or \"verified\") to dependencies"),
                );
            }
            if (g.op == "create") == available.contains(&g.path) {
                let detail = if g.op == "create" {
                    format!(
                        "task {tid}: operation 'create' conflicts with existing path {} (already exists at baseline or created by an earlier task; use 'modify')",
                        g.path
                    )
                } else {
                    format!(
                        "task {tid}: operation '{}' requires {} to exist (absent at baseline and not created by an earlier task; use 'create')",
                        g.op, g.path
                    )
                };
                issues.push(
                    ValidationIssue::error("operation", detail)
                        .with_task(tid)
                        .with_path(&g.path),
                );
            }
            if g.op == "delete" {
                available.remove(&g.path);
            } else if g.op == "create" {
                available.insert(g.path.clone());
            }
            if plan.protected.iter().any(|p| under(&g.path, p))
                || crate::project_settings::is_modelrelay_metadata_path(&g.path)
            {
                issues.push(
                    ValidationIssue::error(
                        "protected",
                        format!("task {tid}: operation on protected path {}", g.path),
                    )
                    .with_task(tid)
                    .with_path(&g.path),
                );
            }
        }
        if !(t.preview_paths.len() <= 8
            && t.preview_paths
                .iter()
                .all(|p| safe(p) && t.operations.iter().any(|g| g.path == *p)))
        {
            issues.push(
                ValidationIssue::error(
                    "preview_paths",
                    format!("task {tid}: previewPaths must have <= 8 granted paths"),
                )
                .with_task(tid)
                .with_field("previewPaths"),
            );
        }
        for w in &t.workspaces {
            if let Err(code) = validate_workspace_decl(project, &plan.protected, w) {
                let issue = if code == "workspace" {
                    ValidationIssue::error(
                        "workspace",
                        format!("task {tid}: invalid workspace declaration for {}", w.path),
                    )
                    .with_hint("workspace path must be relative and non-protected, kind must be 'generated' or 'research', and ops must be a non-empty subset of create|modify|delete")
                } else {
                    ValidationIssue::error(
                        code,
                        format!(
                            "task {tid}: unsafe or symlinked workspace path '{}'",
                            w.path
                        ),
                    )
                };
                issues.push(issue.with_task(tid).with_path(&w.path));
            }
        }
        if !t
            .needs
            .iter()
            .all(|p| t.operations.iter().any(|g| g.path == *p))
        {
            issues.push(
                ValidationIssue::error(
                    "missing_grant",
                    format!("task {tid}: every path in needs must appear in operations"),
                )
                .with_task(tid)
                .with_field("needs"),
            );
        }
    }
    issues
}

pub fn validate_in(project: &Path, plan: &Plan, files: &Snapshot) -> AgentResult<()> {
    let issues = collect_plan_issues(project, plan, files);
    if issues.is_empty() {
        Ok(())
    } else {
        Err(AgentError::from_issues(issues))
    }
}

pub fn undeclared_ignored_dirs(plan: &Plan, files: &Snapshot) -> Vec<String> {
    let mut dirs = BTreeSet::new();
    for (path, entry) in files {
        if !entry.ignored {
            continue;
        }
        if let Some((top, _)) = path.split_once('/') {
            dirs.insert(top.to_owned());
        } else if entry.is_ignored_dir() {
            dirs.insert(path.clone());
        }
    }
    dirs.into_iter()
        .filter(|dir| {
            !plan
                .protected
                .iter()
                .any(|p| under(dir, p) || under(p, dir))
                && !plan.tasks.iter().any(|t| {
                    t.workspaces
                        .iter()
                        .any(|w| under(dir, &w.path) || under(&w.path, dir))
                })
        })
        .collect()
}

/// Entry-count threshold above which an undeclared pure-gitignored directory (not overlapping
/// tracked files, protected paths, grants, or research workspaces) is folded into a compact
/// single-entry metadata digest rather than hashed file-by-file.
const IGNORED_DIR_FOLD_THRESHOLD: usize = 256;

struct SnapshotPolicy {
    /// Lowercased pure-gitignored directory paths safe to fold when exceeding
    /// `IGNORED_DIR_FOLD_THRESHOLD` entries.
    foldable_ignored_dirs: BTreeSet<String>,
    /// Lowercased subset of `foldable_ignored_dirs` covered by a writer task's full-churn
    /// (`create` + `modify` + `delete`) `kind: "generated"` workspace. Pruned in O(1).
    pruned_generated_dirs: BTreeSet<String>,
}

fn workspace_allows_all_ops(w: &Workspace) -> bool {
    w.ops.iter().any(|o| o == "create")
        && w.ops.iter().any(|o| o == "modify")
        && w.ops.iter().any(|o| o == "delete")
}

impl SnapshotPolicy {
    fn build(project: &Path, plan: Option<&Plan>) -> AgentResult<Self> {
        let tracked_raw = crate::git_bytes_in(project, &["ls-files", "-z"])?;
        let mut tracked_prefixes = BTreeSet::new();
        for entry in tracked_raw.split(|&b| b == 0).filter(|s| !s.is_empty()) {
            if let Ok(path) = std::str::from_utf8(entry) {
                let lower = path.to_ascii_lowercase();
                let mut cur = lower.as_str();
                while let Some((parent, _)) = cur.rsplit_once('/') {
                    if !tracked_prefixes.insert(parent.to_owned()) {
                        break;
                    }
                    cur = parent;
                }
            }
        }

        let ignored_raw = crate::git_bytes_in(
            project,
            &[
                "ls-files",
                "--others",
                "--ignored",
                "--exclude-standard",
                "--directory",
                "-z",
            ],
        )?;
        let mut foldable_ignored_dirs = BTreeSet::new();
        let mut pruned_generated_dirs = BTreeSet::new();
        for entry in ignored_raw.split(|&b| b == 0).filter(|s| !s.is_empty()) {
            let Ok(raw_path) = std::str::from_utf8(entry) else {
                continue;
            };
            let Some(dir) = raw_path.strip_suffix('/') else {
                continue;
            };
            if dir.is_empty() || dir.eq_ignore_ascii_case(".git") {
                continue;
            }
            let lower = dir.to_ascii_lowercase();
            if tracked_prefixes.contains(&lower)
                || under(dir, ".modelrelay")
                || under(".modelrelay", dir)
            {
                continue;
            }
            if let Some(p) = plan {
                let touches_protected = p.protected.iter().any(|k| under(dir, k) || under(k, dir));
                let touches_grant = p.tasks.iter().any(|t| {
                    t.operations
                        .iter()
                        .any(|g| under(dir, &g.path) || under(&g.path, dir))
                });
                let touches_non_generated_ws = p.tasks.iter().any(|t| {
                    t.workspaces.iter().any(|w| {
                        w.kind != "generated" && (under(dir, &w.path) || under(&w.path, dir))
                    })
                });
                if touches_protected || touches_grant || touches_non_generated_ws {
                    continue;
                }
                let covered_by_full_generated = p.tasks.iter().any(|t| {
                    !t.read_only
                        && t.workspaces.iter().any(|w| {
                            w.kind == "generated"
                                && under(dir, &w.path)
                                && workspace_allows_all_ops(w)
                        })
                });
                let touches_partial_generated = p.tasks.iter().any(|t| {
                    t.workspaces.iter().any(|w| {
                        w.kind == "generated"
                            && (under(dir, &w.path) || under(&w.path, dir))
                            && !workspace_allows_all_ops(w)
                    })
                });
                if covered_by_full_generated && !touches_partial_generated {
                    pruned_generated_dirs.insert(lower.clone());
                }
            }
            foldable_ignored_dirs.insert(lower);
        }

        Ok(Self {
            foldable_ignored_dirs,
            pruned_generated_dirs,
        })
    }

    fn is_pruned_generated(&self, rel_dir: &str) -> bool {
        self.pruned_generated_dirs
            .contains(&rel_dir.to_ascii_lowercase())
    }

    fn is_foldable_ignored(&self, rel_dir: &str) -> bool {
        self.foldable_ignored_dirs
            .contains(&rel_dir.to_ascii_lowercase())
    }
}

fn is_reparse_or_symlink_meta(m: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        m.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        m.is_symlink()
    }
}

fn exceeds_entry_limit(dir: &Path, limit: usize) -> AgentResult<bool> {
    let mut count = 0usize;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        for item in fs::read_dir(&cur).map_err(|_| "inventory")? {
            let p = item.map_err(|_| "inventory")?.path();
            let m = p.symlink_metadata().map_err(|_| "inventory")?;
            count += 1;
            if count > limit {
                return Ok(true);
            }
            if !is_reparse_or_symlink_meta(&m) && m.is_dir() {
                stack.push(p);
            }
        }
    }
    Ok(false)
}

fn mtime_nanos(m: &fs::Metadata) -> u128 {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos())
}

fn ignored_dir_meta_digest(dir: &Path, dir_meta: &fs::Metadata) -> AgentResult<String> {
    let mut lines = Vec::new();
    lines.push(format!(
        "dir:{}:{}",
        mtime_nanos(dir_meta),
        u8::from(dir_meta.permissions().readonly())
    ));
    let mut children = Vec::new();
    for item in fs::read_dir(dir).map_err(|_| "inventory")? {
        let entry = item.map_err(|_| "inventory")?;
        let m = entry.path().symlink_metadata().map_err(|_| "inventory")?;
        let kind = if is_reparse_or_symlink_meta(&m) {
            "l"
        } else if m.is_dir() {
            "d"
        } else {
            "f"
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        children.push(format!(
            "{name}\0{kind}\0{}\0{}\0{}",
            m.len(),
            mtime_nanos(&m),
            u8::from(m.permissions().readonly())
        ));
    }
    children.sort();
    lines.extend(children);
    Ok(modelrelay_skills::sha256_hex(lines.join("\n").as_bytes()))
}

// In addition to byte hashes, seal write times and parent directories for
// readers. This catches ordinary write-and-restore and create-delete cycles.
type Stamps = BTreeMap<String, (std::time::SystemTime, bool)>;

pub fn reader_seal_in(project: &Path) -> AgentResult<String> {
    reader_seal_in_for_plan(project, None)
}

pub fn reader_seal_in_for_plan(project: &Path, plan: Option<&Plan>) -> AgentResult<String> {
    let policy = SnapshotPolicy::build(project, plan)?;
    let mut stamps = Stamps::new();
    let mut links = Snapshot::new();
    walk(
        project,
        project,
        &policy,
        &mut BTreeMap::new(),
        &mut links,
        Some(&mut stamps),
    )?;
    Ok(digest_in(project, &(&stamps, &links))?)
}

#[cfg(windows)]
fn read_windows_reparse_hash(path: &Path) -> std::io::Result<String> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::{
        Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE,
            FILE_SHARE_READ, FILE_SHARE_WRITE,
        },
        System::{IO::DeviceIoControl, Ioctl::FSCTL_GET_REPARSE_POINT},
    };

    // Windows MAXIMUM_REPARSE_DATA_BUFFER_SIZE is 16 KiB.
    const MAX_REPARSE_DATA_BUFFER_SIZE: usize = 16 * 1024;

    let file = fs::OpenOptions::new()
        .access_mode(0)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;

    let mut raw = vec![0u8; MAX_REPARSE_DATA_BUFFER_SIZE];
    let mut bytes_returned: u32 = 0;
    // SAFETY: `file` is a valid open handle, `raw` is a valid writable buffer of `raw.len()`
    // bytes, and `bytes_returned` is a valid out-pointer for the duration of the call.
    let ok = unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            FSCTL_GET_REPARSE_POINT,
            std::ptr::null(),
            0,
            raw.as_mut_ptr().cast(),
            raw.len() as u32,
            &mut bytes_returned,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let len = bytes_returned as usize;
    if len < 8 || len > raw.len() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("unexpected reparse data buffer size {len}"),
        ));
    }
    let payload = &raw[..len];
    let tag = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
    Ok(format!(
        "link:reparse:{tag:08x}:{}",
        modelrelay_skills::sha256_hex(payload)
    ))
}

fn read_link_hash(path: &Path, rel_name: &str) -> AgentResult<String> {
    match fs::read_link(path) {
        Ok(target) => {
            let target_str = target.to_str().ok_or_else(|| {
                AgentError::detail(
                    "encoding",
                    format!("symlink target at '{rel_name}' is not valid UTF-8"),
                )
            })?;
            Ok(format!("link:{target_str}"))
        }
        Err(read_link_err) => {
            #[cfg(windows)]
            {
                match read_windows_reparse_hash(path) {
                    Ok(hash) => Ok(hash),
                    Err(reparse_err) => Err(AgentError::detail(
                        "link",
                        format!(
                            "failed to inspect reparse point '{rel_name}': read_link failed ({read_link_err}); FSCTL_GET_REPARSE_POINT failed ({reparse_err})"
                        ),
                    )),
                }
            }
            #[cfg(not(windows))]
            {
                Err(AgentError::detail(
                    "link",
                    format!("failed to read symlink '{rel_name}': {read_link_err}"),
                ))
            }
        }
    }
}

fn walk(
    root: &Path,
    dir: &Path,
    policy: &SnapshotPolicy,
    paths: &mut BTreeMap<String, u32>,
    links: &mut Snapshot,
    mut stamps: Option<&mut Stamps>,
) -> AgentResult<()> {
    if dir == root
        && let Some(ref mut times) = stamps
    {
        let m = dir.metadata().map_err(|_| "inventory")?;
        times.insert(
            ".".into(),
            (
                m.modified().map_err(|_| "inventory")?,
                m.permissions().readonly(),
            ),
        );
    }
    for item in fs::read_dir(dir).map_err(|_| "inventory")? {
        let p = item.map_err(|_| "inventory")?.path();
        if dir == root && p.file_name().is_some_and(|n| n == ".git") {
            continue;
        }
        let m = p.symlink_metadata().map_err(|_| "inventory")?;
        let name = p
            .strip_prefix(root)
            .map_err(|_| "path")?
            .to_str()
            .ok_or("encoding")?
            .replace(std::path::MAIN_SEPARATOR, "/");
        if let Some(ref mut times) = stamps {
            times.insert(
                name.clone(),
                (
                    m.modified().map_err(|_| "inventory")?,
                    m.permissions().readonly(),
                ),
            );
        }
        if is_reparse_or_symlink_meta(&m) {
            let hash = read_link_hash(&p, &name)?;
            links.insert(
                name,
                Entry {
                    hash,
                    ignored: false,
                    mode: 0,
                },
            );
            continue;
        }
        if m.is_dir() {
            if policy.is_pruned_generated(&name) {
                links.insert(
                    name,
                    Entry {
                        hash: "ignored-dir".into(),
                        ignored: true,
                        mode: 0,
                    },
                );
                continue;
            }
            if policy.is_foldable_ignored(&name)
                && exceeds_entry_limit(&p, IGNORED_DIR_FOLD_THRESHOLD)?
            {
                let digest = ignored_dir_meta_digest(&p, &m)?;
                links.insert(
                    name,
                    Entry {
                        hash: format!("ignored-dir-meta:{digest}"),
                        ignored: true,
                        mode: 0,
                    },
                );
                continue;
            }
            walk(root, &p, policy, paths, links, stamps.as_deref_mut())?;
            continue;
        }
        if !(m.is_file() && !name.contains(['\r', '\n', '\\']) && !name.starts_with('"')) {
            return Err(AgentError::detail(
                "unsupported_path",
                format!("unsupported filesystem entry '{name}'"),
            ));
        }
        #[cfg(unix)]
        let mode = {
            use std::os::unix::fs::PermissionsExt;
            m.permissions().mode() & 0o111
        };
        #[cfg(not(unix))]
        let mode = 0;
        paths.insert(name, mode);
    }
    Ok(())
}

fn hash_paths_in(
    project: &Path,
    paths: BTreeMap<String, u32>,
    mut out: Snapshot,
) -> AgentResult<Snapshot> {
    let names = paths.keys().cloned().collect::<Vec<_>>();
    if names.is_empty() {
        return Ok(out);
    }
    let ignored = git_input_in(
        project,
        &["check-ignore", "-z", "--stdin"],
        (names.join("\0") + "\0").as_bytes(),
        true,
    )?;
    let ignored: BTreeSet<_> = ignored.split_terminator('\0').collect();
    let hashes = git_input_in(
        project,
        &["hash-object", "--no-filters", "--stdin-paths"],
        (names.join("\n") + "\n").as_bytes(),
        false,
    )?;
    require(hashes.lines().count() == paths.len(), "inventory")?;
    out.extend(
        paths
            .into_iter()
            .zip(hashes.lines())
            .map(|((path, mode), h)| {
                let entry = Entry {
                    hash: h.into(),
                    ignored: ignored.contains(path.as_str()),
                    mode,
                };
                (path, entry)
            }),
    );
    Ok(out)
}

fn snapshot_paths_in(project: &Path, rel_paths: &[String]) -> AgentResult<Snapshot> {
    let mut paths = BTreeMap::new();
    for rel in rel_paths {
        let full = project.join(rel);
        match fs::symlink_metadata(&full) {
            Ok(m) => {
                require(
                    !is_reparse_or_symlink_meta(&m) && m.is_file(),
                    "link-or-type",
                )?;
                #[cfg(unix)]
                let mode = {
                    use std::os::unix::fs::PermissionsExt;
                    m.permissions().mode() & 0o111
                };
                #[cfg(not(unix))]
                let mode = 0;
                paths.insert(rel.clone(), mode);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(_) => return Err("inventory".into()),
        }
    }
    hash_paths_in(project, paths, Snapshot::new())
}

pub fn snapshot_in(project: &Path) -> AgentResult<Snapshot> {
    snapshot_in_for_plan(project, None)
}

pub fn snapshot_in_for_plan(project: &Path, plan: Option<&Plan>) -> AgentResult<Snapshot> {
    let policy = SnapshotPolicy::build(project, plan)?;
    let mut paths = BTreeMap::new();
    let mut links = Snapshot::new();
    walk(project, project, &policy, &mut paths, &mut links, None)?;
    hash_paths_in(project, paths, links)
}

pub fn is_generated_workspace_entry(plan: &Plan, t: &Task, path: &str, entry: &Entry) -> bool {
    !t.read_only
        && entry.ignored
        && !entry.hash.starts_with("link:")
        && !plan.protected.iter().any(|k| under(path, k))
        && t.workspaces
            .iter()
            .any(|w| w.kind == "generated" && under(path, &w.path))
}

/// Snapshot view for post-submission sealing of a single task: excludes only
/// gitignored, non-symlink, non-protected entries inside the task's explicitly
/// declared `kind: "generated"` workspaces (never exempting `readOnly` tasks).
pub fn seal_snapshot(plan: &Plan, t: &Task, files: &Snapshot) -> Snapshot {
    if t.read_only {
        return files.clone();
    }
    files
        .iter()
        .filter(|(p, e)| !is_generated_workspace_entry(plan, t, p, e))
        .map(|(p, e)| (p.clone(), e.clone()))
        .collect()
}

/// Returns true iff every difference between `base` and `now` is a gitignored,
/// non-symlink, non-protected file inside an explicitly declared `kind: "generated"`
/// workspace of at least one task in `tasks` whose `ops` allows the observed op.
pub fn only_generated_drift(plan: &Plan, tasks: &[Task], base: &Snapshot, now: &Snapshot) -> bool {
    for p in base.keys().chain(now.keys()).collect::<BTreeSet<_>>() {
        if base.get(p) == now.get(p) {
            continue;
        }
        let op = if !base.contains_key(p) {
            "create"
        } else if !now.contains_key(p) {
            "delete"
        } else {
            "modify"
        };
        let ignored = base.get(p).into_iter().chain(now.get(p)).all(|e| e.ignored);
        let linked = base
            .get(p)
            .into_iter()
            .chain(now.get(p))
            .any(|e| e.hash.starts_with("link:"));
        if !ignored || linked || plan.protected.iter().any(|k| under(p, k)) {
            return false;
        }
        let allowed = tasks.iter().any(|t| {
            !t.read_only
                && t.workspaces.iter().any(|w| {
                    w.kind == "generated" && under(p, &w.path) && w.ops.iter().any(|o| o == op)
                })
        });
        if !allowed {
            return false;
        }
    }
    true
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Delta {
    pub path: String,
    pub op: String,
    pub class: String,
}

pub fn delta(plan: &Plan, t: &Task, base: &Snapshot, now: &Snapshot) -> Vec<Delta> {
    let mut changes = vec![];
    for p in base.keys().chain(now.keys()).collect::<BTreeSet<_>>() {
        if base.get(p) == now.get(p) {
            continue;
        }
        let op = if !base.contains_key(p) {
            "create"
        } else if !now.contains_key(p) {
            "delete"
        } else {
            "modify"
        };
        let ignored = base.get(p).into_iter().chain(now.get(p)).all(|e| e.ignored);
        let class = if base
            .get(p)
            .into_iter()
            .chain(now.get(p))
            .any(|e| e.hash.starts_with("link:"))
        {
            "unexpected"
        } else if plan.protected.iter().any(|k| under(p, k))
            || crate::project_settings::is_modelrelay_metadata_path(p)
        {
            "protected"
        } else if let Some(g) = t.operations.iter().find(|g| g.path == *p) {
            if g.op == op {
                "deliverable"
            } else {
                "unexpected"
            }
        } else if let Some(w) = t
            .workspaces
            .iter()
            .find(|w| ignored && under(p, &w.path) && w.ops.iter().any(|o| o == op))
        {
            &w.kind
        } else {
            "unexpected"
        };
        changes.push(Delta {
            path: p.clone(),
            op: op.into(),
            class: class.into(),
        });
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn reconcile_worktree_base_handles_crlf_main_vs_lf_worktree_without_weakening_protection() {
        let base_dir = std::env::temp_dir().join(format!(
            "mr-wt-crlf-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let repo = base_dir.join("main");
        let wt = base_dir.join("wt1");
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
        git(&repo, &["config", "core.autocrlf", "true"]);
        fs::write(repo.join(".gitignore"), "__pycache__/\r\n*.pyc\r\n").unwrap();
        fs::write(repo.join("protected.py"), "VALUE = 1\r\n").unwrap();
        fs::write(repo.join("target.py"), "x = 1\r\n").unwrap();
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

        // Main working tree still has CRLF bytes on disk.
        let main_base = tracked_only(&snapshot_in(&repo).unwrap());

        // Create linked worktree with core.autocrlf=false so Git materializes LF bytes on disk.
        git(&repo, &["config", "core.autocrlf", "false"]);
        git(
            &repo,
            &["worktree", "add", "--detach", wt.to_str().unwrap(), &head],
        );
        let wt_clean = snapshot_in(&wt).unwrap();
        assert_ne!(
            main_base.get(".gitignore"),
            wt_clean.get(".gitignore"),
            "test precondition: main (CRLF) and wt (LF) raw hashes must differ"
        );

        let plan = Plan {
            schema: crate::store::SCHEMA,
            batch: "T1".into(),
            baseline: head.clone(),
            protected: vec!["protected.py".into()],
            tasks: vec![Task {
                read_only: false,
                id: "T1-1".into(),
                objective: "edit target".into(),
                operations: vec![
                    Grant {
                        path: "target.py".into(),
                        op: "modify".into(),
                        predicate: None,
                    },
                    Grant {
                        path: "new.py".into(),
                        op: "create".into(),
                        predicate: None,
                    },
                ],
                needs: vec![],
                checks: vec![],
                deliverables: vec![],
                dependencies: vec![],
                workspaces: vec![],
                estimate: 1,
                attempts: 1,
                facts: vec![],
                milestones: vec![],
                preview_paths: vec![],
                route_override: None,
            }],
        };

        // 1. Clean LF worktree reconciles against CRLF main with ZERO false-positive deltas.
        let reconciled = reconcile_worktree_base(&wt, &main_base, &wt_clean).unwrap();
        assert_eq!(tracked_only(&wt_clean), reconciled);
        assert!(delta(&plan, &plan.tasks[0], &reconciled, &wt_clean).is_empty());

        // 2. Real edit to granted target.py + new.py is detected and integrates into CRLF main
        //    with ZERO false integration_conflict.
        fs::write(wt.join("target.py"), "x = 2\n").unwrap();
        fs::write(wt.join("new.py"), "y = 3\n").unwrap();
        let wt_after = snapshot_in(&wt).unwrap();
        let wt_base_at_submit = reconcile_worktree_base(&wt, &main_base, &wt_after).unwrap();
        let changes = delta(&plan, &plan.tasks[0], &wt_base_at_submit, &wt_after);
        assert_eq!(changes.len(), 2);
        assert!(changes.iter().all(|c| c.class == "deliverable"));

        let allowed: BTreeSet<String> = changes.iter().map(|c| c.path.clone()).collect();
        let applied = apply_tracked_deltas(
            &wt,
            &repo,
            &wt_base_at_submit,
            &wt_after,
            &main_base,
            Some(&allowed),
        )
        .unwrap();
        assert_eq!(applied.len(), 2);
        assert_eq!(
            fs::read_to_string(repo.join("target.py")).unwrap(),
            "x = 2\n"
        );
        assert_eq!(fs::read_to_string(repo.join("new.py")).unwrap(), "y = 3\n");

        // 3. Real edit to protected.py in worktree is STILL caught fail-closed as `protected`.
        fs::write(wt.join("protected.py"), "VALUE = 999\n").unwrap();
        let wt_bad = snapshot_in(&wt).unwrap();
        let wt_base_bad = reconcile_worktree_base(&wt, &main_base, &wt_bad).unwrap();
        let bad_changes = delta(&plan, &plan.tasks[0], &wt_base_bad, &wt_bad);
        assert!(
            bad_changes
                .iter()
                .any(|c| c.path == "protected.py" && c.class == "protected" && c.op == "modify"),
            "real protected edit must never be suppressed"
        );

        let _ = Command::new("git")
            .current_dir(&repo)
            .args(["worktree", "remove", "--force", wt.to_str().unwrap()])
            .status();
        let _ = fs::remove_dir_all(&base_dir);
    }

    #[test]
    fn read_link_hash_returns_diagnostic_error_on_failure() {
        let dir = std::env::temp_dir().join(format!(
            "mr-link-err-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let regular = dir.join("not-a-link.txt");
        fs::write(&regular, "plain file").unwrap();

        let err = read_link_hash(&regular, ".tools/not-a-link.txt").unwrap_err();
        assert_eq!(err.code, "link");
        let detail = err.detail.as_deref().expect("link error must carry detail");
        assert!(
            detail.contains(".tools/not-a-link.txt"),
            "expected relative path in detail, got: {detail}"
        );
        let payload = err.to_payload();
        assert_eq!(payload.code, "link");
        assert!(payload.detail.is_some());

        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn windows_lx_symlink_reparse_point_snapshots_and_detects_mutation() {
        use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
        use windows_sys::Win32::{
            Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT,
            System::{IO::DeviceIoControl, Ioctl::FSCTL_SET_REPARSE_POINT},
        };

        const IO_REPARSE_TAG_LX_SYMLINK: u32 = 0xA000_001D;

        let set_lx_symlink = |path: &Path, target: &str| {
            let file = fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(path)
                .unwrap();
            let data_len = (4 + target.len()) as u16;
            let mut buf = Vec::with_capacity(8 + data_len as usize);
            buf.extend_from_slice(&IO_REPARSE_TAG_LX_SYMLINK.to_le_bytes());
            buf.extend_from_slice(&data_len.to_le_bytes());
            buf.extend_from_slice(&0u16.to_le_bytes());
            buf.extend_from_slice(&2u32.to_le_bytes());
            buf.extend_from_slice(target.as_bytes());
            let mut returned: u32 = 0;
            // SAFETY: `file` is a valid open handle, `buf` holds a valid REPARSE_DATA_BUFFER
            // for IO_REPARSE_TAG_LX_SYMLINK, and `returned` is a valid out-pointer.
            let ok = unsafe {
                DeviceIoControl(
                    file.as_raw_handle(),
                    FSCTL_SET_REPARSE_POINT,
                    buf.as_ptr().cast(),
                    buf.len() as u32,
                    std::ptr::null_mut(),
                    0,
                    &mut returned,
                    std::ptr::null_mut(),
                )
            };
            assert_ne!(
                ok,
                0,
                "FSCTL_SET_REPARSE_POINT failed: {}",
                std::io::Error::last_os_error()
            );
        };

        let repo = std::env::temp_dir().join(format!(
            "mr-lx-reparse-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(repo.join(".tools/venv/bin")).unwrap();

        let git = |args: &[&str]| {
            let out = Command::new("git")
                .current_dir(&repo)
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

        git(&["init", "-q"]);
        fs::write(repo.join(".gitignore"), ".tools/\n").unwrap();
        fs::write(repo.join("main.rs"), "fn main() {}\n").unwrap();
        git(&["add", "."]);
        git(&[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "-q",
            "-m",
            "init",
        ]);
        let head = git(&["rev-parse", "HEAD"]).trim().to_owned();

        let lx_path = repo.join(".tools/venv/bin/python");
        set_lx_symlink(&lx_path, "python3");

        // Confirm precondition: std::fs::read_link fails on WSL LX symlinks on Windows.
        assert!(
            fs::read_link(&lx_path).is_err(),
            "test precondition: std::fs::read_link should reject IO_REPARSE_TAG_LX_SYMLINK"
        );

        let snap1 = snapshot_in(&repo).expect("snapshot_in must handle WSL LX symlinks");
        let entry1 = snap1
            .get(".tools/venv/bin/python")
            .expect("LX symlink entry must be recorded in snapshot");
        assert!(entry1.is_link());
        assert!(
            entry1.hash.starts_with("link:reparse:a000001d:"),
            "unexpected reparse hash format: {}",
            entry1.hash
        );
        reader_seal_in(&repo).expect("reader_seal_in must handle WSL LX symlinks");

        // Mutating the reparse target must change the hash and remain fail-closed (unexpected),
        // even when the parent directory is declared as a generated workspace.
        set_lx_symlink(&lx_path, "/usr/bin/python3.14");
        let snap2 = snapshot_in(&repo).unwrap();
        let entry2 = snap2.get(".tools/venv/bin/python").unwrap();
        assert_ne!(entry1.hash, entry2.hash);

        let plan = Plan {
            schema: crate::store::SCHEMA,
            batch: "T1".into(),
            baseline: head,
            protected: vec![],
            tasks: vec![Task {
                read_only: false,
                id: "T1-1".into(),
                objective: "edit main".into(),
                operations: vec![Grant {
                    path: "main.rs".into(),
                    op: "modify".into(),
                    predicate: None,
                }],
                needs: vec![],
                checks: vec![],
                deliverables: vec![],
                dependencies: vec![],
                workspaces: vec![Workspace {
                    path: ".tools".into(),
                    kind: "generated".into(),
                    ops: vec!["create".into(), "modify".into(), "delete".into()],
                }],
                estimate: 1,
                attempts: 1,
                facts: vec![],
                milestones: vec![],
                preview_paths: vec![],
                route_override: None,
            }],
        };

        let changes = delta(&plan, &plan.tasks[0], &snap1, &snap2);
        assert!(
            changes.iter().any(|c| {
                c.path == ".tools/venv/bin/python" && c.op == "modify" && c.class == "unexpected"
            }),
            "mutated reparse point must be flagged as unexpected, got: {:?}",
            changes
                .iter()
                .map(|c| (&c.path, &c.op, &c.class))
                .collect::<Vec<_>>()
        );
        assert!(!only_generated_drift(&plan, &plan.tasks, &snap1, &snap2));

        let _ = fs::remove_dir_all(&repo);
    }

    #[test]
    fn plan_aware_snapshot_prunes_generated_folds_large_undeclared_and_preserves_protected_research_tracked()
     {
        let repo = std::env::temp_dir().join(format!(
            "mr-prune-fold-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(repo.join("build/sub")).unwrap();
        fs::create_dir_all(repo.join("protected-assets")).unwrap();
        fs::create_dir_all(repo.join("research-notes")).unwrap();
        fs::create_dir_all(repo.join("mixed-tracked/obj")).unwrap();
        fs::create_dir_all(repo.join("small-ignored")).unwrap();
        fs::create_dir_all(repo.join("large-ignored")).unwrap();

        let git = |args: &[&str]| {
            let out = Command::new("git")
                .current_dir(&repo)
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

        git(&["init", "-q"]);
        fs::write(
            repo.join(".gitignore"),
            "build/\nprotected-assets/\nresearch-notes/\nmixed-tracked/\nsmall-ignored/\nlarge-ignored/\n",
        )
        .unwrap();
        fs::write(repo.join("src.txt"), "hello\n").unwrap();
        fs::write(
            repo.join("mixed-tracked/keep.txt"),
            "tracked-inside-ignored\n",
        )
        .unwrap();
        git(&["add", ".gitignore", "src.txt"]);
        git(&["add", "-f", "mixed-tracked/keep.txt"]);
        git(&[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "-q",
            "-m",
            "init",
        ]);
        let head = git(&["rev-parse", "HEAD"]).trim().to_owned();

        fs::write(repo.join("build/a.obj"), "obj1").unwrap();
        fs::write(repo.join("build/sub/b.obj"), "obj2").unwrap();
        fs::write(repo.join("protected-assets/asset.bin"), "orig-v1").unwrap();
        fs::write(repo.join("research-notes/notes.txt"), "notes-v1").unwrap();
        fs::write(repo.join("mixed-tracked/obj/temp.o"), "temp").unwrap();
        fs::write(repo.join("small-ignored/cache.bin"), "small").unwrap();
        for idx in 0..=IGNORED_DIR_FOLD_THRESHOLD {
            fs::write(repo.join(format!("large-ignored/f{idx:04}.dat")), "x").unwrap();
        }

        let plan = Plan {
            schema: crate::store::SCHEMA,
            batch: "P1".into(),
            baseline: head,
            protected: vec!["protected-assets".into()],
            tasks: vec![Task {
                read_only: false,
                id: "P1-1".into(),
                objective: "edit src".into(),
                operations: vec![Grant {
                    path: "src.txt".into(),
                    op: "modify".into(),
                    predicate: None,
                }],
                needs: vec![],
                checks: vec![],
                deliverables: vec![],
                dependencies: vec![],
                workspaces: vec![
                    Workspace {
                        path: "build".into(),
                        kind: "generated".into(),
                        ops: vec!["create".into(), "modify".into(), "delete".into()],
                    },
                    Workspace {
                        path: "mixed-tracked".into(),
                        kind: "generated".into(),
                        ops: vec!["create".into(), "modify".into(), "delete".into()],
                    },
                    Workspace {
                        path: "research-notes".into(),
                        kind: "research".into(),
                        ops: vec!["create".into(), "modify".into()],
                    },
                ],
                estimate: 1,
                attempts: 1,
                facts: vec![],
                milestones: vec![],
                preview_paths: vec![],
                route_override: None,
            }],
        };

        let base = snapshot_in_for_plan(&repo, Some(&plan)).unwrap();
        let seal1 = reader_seal_in_for_plan(&repo, Some(&plan)).unwrap();

        // 1. Declared full-churn generated dir `build/` is pruned to a single sentinel entry.
        let build_entry = base.get("build").expect("pruned generated dir sentinel");
        assert!(build_entry.is_ignored_dir());
        assert_eq!(build_entry.hash, "ignored-dir");
        assert!(!base.contains_key("build/a.obj"));
        assert!(!base.contains_key("build/sub/b.obj"));

        // 2. Large undeclared ignored dir `large-ignored/` (> 256 entries) is folded to a single
        //    meta entry, while small undeclared `small-ignored/` keeps per-file granularity.
        let large_entry = base
            .get("large-ignored")
            .expect("folded undeclared dir entry");
        assert!(large_entry.is_ignored_dir());
        assert!(large_entry.hash.starts_with("ignored-dir-meta:"));
        assert!(!base.contains_key("large-ignored/f0000.dat"));
        assert!(base.contains_key("small-ignored/cache.bin"));

        // 3. Protected (`protected-assets/`), research (`research-notes/`), and force-tracked
        //    (`mixed-tracked/keep.txt`) are NEVER pruned, while the untracked ignored subdir
        //    `mixed-tracked/obj` IS pruned.
        assert!(base.contains_key("protected-assets/asset.bin"));
        assert!(base.contains_key("research-notes/notes.txt"));
        assert!(base.contains_key("mixed-tracked/keep.txt"));
        assert!(
            base.get("mixed-tracked/obj")
                .is_some_and(Entry::is_ignored_dir)
        );
        assert!(!base.contains_key("mixed-tracked/obj/temp.o"));

        // 4. `undeclared_ignored_dirs` still reports both `large-ignored` (folded) and
        //    `small-ignored` (per-file).
        assert_eq!(
            undeclared_ignored_dirs(&plan, &base),
            vec!["large-ignored".to_owned(), "small-ignored".to_owned()]
        );

        // 5. Churn inside declared generated `build/` causes zero drift.
        fs::write(repo.join("build/new.obj"), "churn").unwrap();
        let after_build_churn = snapshot_in_for_plan(&repo, Some(&plan)).unwrap();
        assert_eq!(base, after_build_churn);
        assert!(only_generated_drift(
            &plan,
            &plan.tasks,
            &base,
            &after_build_churn
        ));

        // 6. Tampering with protected `protected-assets/`, force-tracked `mixed-tracked/keep.txt`,
        //    deleting research `research-notes/notes.txt`, or adding to folded `large-ignored/`
        //    all fail closed!
        fs::write(repo.join("protected-assets/asset.bin"), "tampered").unwrap();
        fs::write(repo.join("mixed-tracked/keep.txt"), "tampered").unwrap();
        fs::remove_file(repo.join("research-notes/notes.txt")).unwrap();
        fs::write(repo.join("large-ignored/extra.dat"), "rogue").unwrap();

        let after_tamper = snapshot_in_for_plan(&repo, Some(&plan)).unwrap();
        let seal2 = reader_seal_in_for_plan(&repo, Some(&plan)).unwrap();
        assert_ne!(seal1, seal2);
        assert!(!only_generated_drift(
            &plan,
            &plan.tasks,
            &base,
            &after_tamper
        ));

        let changes = delta(&plan, &plan.tasks[0], &base, &after_tamper);
        assert!(
            changes
                .iter()
                .any(|c| c.path == "protected-assets/asset.bin" && c.class == "protected")
        );
        assert!(
            changes
                .iter()
                .any(|c| c.path == "mixed-tracked/keep.txt" && c.class == "unexpected")
        );
        assert!(changes.iter().any(|c| c.path == "research-notes/notes.txt"
            && c.op == "delete"
            && c.class == "unexpected"));
        assert!(
            changes
                .iter()
                .any(|c| c.path == "large-ignored" && c.op == "modify" && c.class == "unexpected")
        );

        let _ = fs::remove_dir_all(&repo);
    }
}
