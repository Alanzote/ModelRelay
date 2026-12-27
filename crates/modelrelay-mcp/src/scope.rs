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
) -> Result<Vec<String>> {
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
            return Err("integration_conflict");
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
    let dst_snap = snapshot_in(dst_root)?;
    let mut backups: Vec<(String, Option<Vec<u8>>)> = Vec::new();
    let mut payloads: Vec<(String, Option<Vec<u8>>)> = Vec::new();

    for (p, op_kind) in &ops {
        regular_in(dst_root, p)?;
        if dst_snap.get(p) != dst_expected_base.get(p) {
            return Err("integration_conflict");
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
        return Err(err);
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

// In addition to byte hashes, seal write times and parent directories for
// readers. This catches ordinary write-and-restore and create-delete cycles.
type Stamps = BTreeMap<String, (std::time::SystemTime, bool)>;

pub fn reader_seal_in(project: &Path) -> Result<String> {
    let mut stamps = Stamps::new();
    walk(
        project,
        project,
        &mut BTreeMap::new(),
        &mut Snapshot::new(),
        Some(&mut stamps),
    )?;
    digest_in(project, &stamps)
}

fn walk(
    root: &Path,
    dir: &Path,
    paths: &mut BTreeMap<String, u32>,
    links: &mut Snapshot,
    mut stamps: Option<&mut Stamps>,
) -> Result<()> {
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
        #[cfg(windows)]
        let linked = {
            use std::os::windows::fs::MetadataExt;
            m.file_attributes() & 0x400 != 0
        };
        #[cfg(not(windows))]
        let linked = m.is_symlink();
        if linked {
            let target = fs::read_link(&p).map_err(|_| "link")?;
            links.insert(
                name,
                Entry {
                    hash: format!("link:{}", target.to_str().ok_or("encoding")?),
                    ignored: false,
                    mode: 0,
                },
            );
            continue;
        }
        if m.is_dir() {
            walk(root, &p, paths, links, stamps.as_deref_mut())?;
            continue;
        }
        require(
            m.is_file() && !name.contains(['\r', '\n', '\\']) && !name.starts_with('"'),
            "unsupported_path",
        )?;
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

pub fn snapshot_in(project: &Path) -> Result<Snapshot> {
    let mut paths = BTreeMap::new();
    let mut links = Snapshot::new();
    walk(project, project, &mut paths, &mut links, None)?;
    let names = paths.keys().cloned().collect::<Vec<_>>();
    if names.is_empty() {
        return Ok(links);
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
    links.extend(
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
    Ok(links)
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
}
