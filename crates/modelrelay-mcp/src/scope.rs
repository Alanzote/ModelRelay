use crate::{
    Result,
    contract::{Plan, Task, identifier},
    engine::{AgentError, AgentResult, digest_in, require_err},
    git_input_in, regular_in, require, safe,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

#[derive(Deserialize, Serialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    pub path: String,
    pub op: String,
    pub predicate: Option<String>,
}

#[derive(Deserialize, Serialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Workspace {
    pub path: String,
    pub kind: String,
    pub ops: Vec<String>,
}

#[derive(Deserialize, Serialize, PartialEq, Clone)]
pub struct Entry {
    hash: String,
    ignored: bool,
    mode: u32,
}

impl Entry {
    pub fn is_link(&self) -> bool {
        self.hash.starts_with("link:")
    }
}

pub type Snapshot = BTreeMap<String, Entry>;

fn under(path: &str, dir: &str) -> bool {
    path.eq_ignore_ascii_case(dir)
        || path
            .to_ascii_lowercase()
            .starts_with(&(dir.to_ascii_lowercase() + "/"))
}

fn op(s: &str) -> bool {
    matches!(s, "modify" | "create" | "delete")
}

pub fn validate_in(project: &Path, plan: &Plan, files: &Snapshot) -> AgentResult<()> {
    for p in &plan.protected {
        require_err(safe(p) && files.keys().any(|k| under(k, p)), || {
            AgentError::detail(
                "protected_input",
                format!("protected path '{p}' is invalid or missing from baseline"),
            )
        })?;
    }
    let mut seen = BTreeSet::new();
    let mut ids = BTreeSet::new();
    let mut available: BTreeSet<_> = files.keys().cloned().collect();
    let mut owners = BTreeMap::new();
    for t in &plan.tasks {
        require(
            identifier(&t.id)
                && ids.insert(t.id.to_ascii_lowercase())
                && !t.objective.trim().is_empty()
                && t.estimate > 0
                && t.attempts == 1,
            "task",
        )?;
        if t.read_only {
            require_err(
                t.operations.is_empty() && t.needs.is_empty() && t.workspaces.is_empty(),
                || {
                    AgentError::with_hint(
                        "read_only",
                        format!(
                            "task {}: readOnly tasks must have empty operations, needs and workspaces",
                            t.id
                        ),
                        "remove operations/needs/workspaces or set readOnly: false",
                    )
                },
            )?;
        } else {
            require_err(!t.operations.is_empty(), || {
                AgentError::detail(
                    "requirements",
                    format!(
                        "task {}: non-readOnly task requires at least one operation",
                        t.id
                    ),
                )
            })?;
        }
        require(
            t.needs.iter().all(|v| !v.trim().is_empty())
                && t.needs.iter().collect::<BTreeSet<_>>().len() == t.needs.len(),
            "requirements",
        )?;
        for names in [&t.checks, &t.deliverables] {
            require(
                !names.is_empty()
                    && names.iter().all(|v| !v.trim().is_empty())
                    && names.iter().collect::<BTreeSet<_>>().len() == names.len(),
                "requirements",
            )?;
        }
        // The submitted order is a topological order, never infer missing edges.
        let mut edges = BTreeSet::new();
        for (id, kind) in &t.dependencies {
            require_err(
                edges.insert(id)
                    && seen.contains(id)
                    && matches!(
                        kind.as_str(),
                        "completed" | "verified" | "accepted" | "committed" | "decision"
                    ),
                || {
                    AgentError::with_hint(
                        "dependency",
                        format!(
                            "task {}: invalid, duplicate or out-of-order dependency ({id}, {kind})",
                            t.id
                        ),
                        "dependencies must be unique [earlierTaskId, kind] pairs in topological order",
                    )
                },
            )?;
        }
        seen.insert(t.id.clone());
        let mut paths = BTreeSet::new();
        require(t.milestones.iter().all(|m| identifier(m)), "milestone")?;
        for g in &t.operations {
            require(
                safe(&g.path)
                    && paths.insert(g.path.to_ascii_lowercase())
                    && op(&g.op)
                    && g.predicate.as_ref().is_none_or(|p| !p.trim().is_empty()),
                "grant",
            )?;
            regular_in(project, &g.path)?;
            if let Some(prior) = owners.insert(g.path.to_ascii_lowercase(), &t.id) {
                require_err(t.dependencies.iter().any(|(name, _)| name == prior), || {
                    AgentError::with_hint(
                        "undeclared_overlap",
                        format!(
                            "task {} overlaps {} on {} without declaring a dependency on {}",
                            t.id, prior, g.path, prior
                        ),
                        "add [priorTaskId, \"completed\"] (or \"verified\") to dependencies",
                    )
                })?;
            }
            require_err((g.op == "create") != available.contains(&g.path), || {
                AgentError::detail(
                    "operation",
                    format!(
                        "task {}: operation '{}' conflicts with baseline existence of {}",
                        t.id, g.op, g.path
                    ),
                )
            })?;
            if t.needs.contains(&g.path) {
                if g.op == "delete" {
                    available.remove(&g.path);
                } else {
                    available.insert(g.path.clone());
                }
            }
            require_err(!plan.protected.iter().any(|p| under(&g.path, p)), || {
                AgentError::detail(
                    "protected",
                    format!("task {}: operation on protected path {}", t.id, g.path),
                )
            })?;
        }
        require(
            t.preview_paths.len() <= 8
                && t.preview_paths
                    .iter()
                    .all(|p| safe(p) && t.operations.iter().any(|g| g.path == *p)),
            "preview_paths",
        )?;
        for w in &t.workspaces {
            require_err(
                safe(&w.path)
                    && matches!(w.kind.as_str(), "generated" | "research")
                    && !w.ops.is_empty()
                    && w.ops.iter().all(|o| op(o))
                    && !plan
                        .protected
                        .iter()
                        .any(|p| under(p, &w.path) || under(&w.path, p)),
                || {
                    AgentError::with_hint(
                        "workspace",
                        format!(
                            "task {}: invalid workspace declaration for {}",
                            t.id, w.path
                        ),
                        "workspace path must be relative and non-protected, kind must be 'generated' or 'research', and ops must be a non-empty subset of create|modify|delete",
                    )
                },
            )?;
            regular_in(project, &format!("{}/.probe", w.path))?;
        }
        require_err(
            t.needs
                .iter()
                .all(|p| t.operations.iter().any(|g| g.path == *p)),
            || {
                AgentError::detail(
                    "missing_grant",
                    format!(
                        "task {}: every path in needs must appear in operations",
                        t.id
                    ),
                )
            },
        )?;
    }
    Ok(())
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
        } else if plan.protected.iter().any(|k| under(p, k)) {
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
