use super::*;
use modelrelay_verify::{git_input, regular, safe};
use std::collections::BTreeSet;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    pub path: String,
    pub op: String,
    pub predicate: Option<String>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Workspace {
    path: String,
    kind: String,
    ops: Vec<String>,
}
#[derive(Deserialize, Serialize, PartialEq)]
pub struct Entry {
    hash: String,
    ignored: bool,
    mode: u32,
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
pub fn validate(plan: &Plan, files: &Snapshot) -> Result<()> {
    for p in &plan.protected {
        require(
            safe(p) && files.keys().any(|k| under(k, p)),
            "protected_input",
        )?;
    }
    let mut seen = BTreeSet::new();
    for t in &plan.tasks {
        require(
            identifier(&t.id)
                && !seen.contains(&t.id)
                && !t.objective.trim().is_empty()
                && t.estimate > 0
                && t.attempts == 1,
            "task",
        )?;
        for names in [&t.needs, &t.checks, &t.deliverables] {
            require(
                !names.is_empty()
                    && names.iter().all(|v| !v.trim().is_empty())
                    && names.iter().collect::<BTreeSet<_>>().len() == names.len(),
                "requirements",
            )?;
        }
        // The submitted order is a topological order, never infer missing edges.
        for (id, kind) in &t.dependencies {
            require(
                seen.contains(id)
                    && matches!(
                        kind.as_str(),
                        "completed" | "verified" | "accepted" | "committed" | "decision"
                    ),
                "dependency",
            )?;
        }
        seen.insert(t.id.clone());
        let mut paths = BTreeSet::new();
        for g in &t.operations {
            require(
                safe(&g.path)
                    && paths.insert(g.path.to_ascii_lowercase())
                    && op(&g.op)
                    && g.predicate.as_ref().is_none_or(|p| !p.trim().is_empty()),
                "grant",
            )?;
            regular(&g.path)?;
            require(
                !plan.protected.iter().any(|p| under(&g.path, p)),
                "protected",
            )?;
        }
        for w in &t.workspaces {
            require(
                safe(&w.path)
                    && matches!(w.kind.as_str(), "generated" | "research")
                    && !w.ops.is_empty()
                    && w.ops.iter().all(|o| op(o))
                    && !plan
                        .protected
                        .iter()
                        .any(|p| under(p, &w.path) || under(&w.path, p)),
                "workspace",
            )?;
            regular(&format!("{}/.probe", w.path))?;
        }
        require(
            t.needs
                .iter()
                .all(|p| t.operations.iter().any(|g| g.path == *p)),
            "missing_grant",
        )?;
    }
    Ok(())
}

fn walk(dir: &Path, paths: &mut BTreeMap<String, u32>) -> Result<()> {
    for item in fs::read_dir(dir).map_err(|_| "inventory")? {
        let p = item.map_err(|_| "inventory")?.path();
        if p == Path::new("./.git") {
            continue;
        }
        let m = p.symlink_metadata().map_err(|_| "inventory")?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            require(m.file_attributes() & 0x400 == 0, "reparse")?;
        }
        require(!m.is_symlink(), "link")?;
        if m.is_dir() {
            walk(&p, paths)?;
            continue;
        }
        let name = p
            .strip_prefix(".")
            .map_err(|_| "path")?
            .to_str()
            .ok_or("encoding")?
            .replace(std::path::MAIN_SEPARATOR, "/");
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
pub fn snapshot() -> Result<Snapshot> {
    let mut paths = BTreeMap::new();
    walk(Path::new("."), &mut paths)?;
    let names = paths.keys().cloned().collect::<Vec<_>>();
    if names.is_empty() {
        return Ok(Snapshot::new());
    }
    let ignored = git_input(
        &["check-ignore", "-z", "--stdin"],
        (names.join("\0") + "\0").as_bytes(),
        true,
    )?;
    let ignored: BTreeSet<_> = ignored.split_terminator('\0').collect();
    let hashes = git_input(
        &["hash-object", "--no-filters", "--stdin-paths"],
        (names.join("\n") + "\n").as_bytes(),
        false,
    )?;
    require(hashes.lines().count() == paths.len(), "inventory")?;
    Ok(paths
        .into_iter()
        .zip(hashes.lines())
        .map(|((path, mode), h)| {
            let entry = Entry {
                hash: h.into(),
                ignored: ignored.contains(path.as_str()),
                mode,
            };
            (path, entry)
        })
        .collect())
}

#[derive(Serialize, Deserialize)]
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
        let class = if plan.protected.iter().any(|k| under(p, k)) {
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
