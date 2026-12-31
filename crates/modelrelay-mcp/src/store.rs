use crate::{Result, contract::State, engine::digest_in, git_in, pin_in, require};
use serde::Serialize;
use std::{
    env, fs,
    fs::{File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

pub const SCHEMA: u32 = 1;

/// Read-only inspection result for a project's external batch store.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum BatchGuard {
    None,
    Closed { batch: String, state: String },
    Active { batch: String, state: String },
    CorruptOrUnverified { reason: String },
}

impl BatchGuard {
    pub fn blocks_writes(&self) -> bool {
        matches!(self, Self::Active { .. } | Self::CorruptOrUnverified { .. })
    }
}

pub struct Store {
    pub dir: PathBuf,
    pub project: PathBuf,
    _lock: File,
}

fn io<T>(r: std::io::Result<T>) -> Result<T> {
    r.map_err(|_| "storage")
}

pub fn outside_of(project: &Path, p: &Path) -> Result<()> {
    require(
        !io(p.canonicalize())?.starts_with(io(project.canonicalize())?),
        "inside_project",
    )
}

fn reject_reparse_or_symlink(path: &Path) -> Result<()> {
    let meta = io(fs::symlink_metadata(path))?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        require(meta.file_attributes() & 0x400 == 0, "reparse")?;
    }
    require(
        !meta.file_type().is_symlink() && meta.is_dir(),
        "project_root",
    )
}

fn registered_worktrees(project: &Path) -> Result<Vec<PathBuf>> {
    let porcelain = git_in(project, &["worktree", "list", "--porcelain"])?;
    let mut out = Vec::new();
    for line in porcelain.lines() {
        if let Some(raw) = line.strip_prefix("worktree ")
            && let Ok(canon) = Path::new(raw.trim()).canonicalize()
        {
            out.push(canon);
        }
    }
    require(!out.is_empty(), "project_root")?;
    Ok(out)
}

/// Resolve `path` to `(main_repo, Option<linked_worktree>)`, verifying it is a registered
/// Git worktree root with no symlinks or reparse points.
pub fn resolve_git_roots(path: &Path) -> Result<(PathBuf, Option<PathBuf>)> {
    reject_reparse_or_symlink(path)?;
    require(
        git_in(path, &["rev-parse", "--show-prefix"])?
            .trim()
            .is_empty()
            && git_in(path, &["rev-parse", "--is-inside-work-tree"])?.trim() == "true",
        "project_root",
    )?;
    let canon = io(path.canonicalize())?;
    let worktrees = registered_worktrees(&canon)?;
    require(worktrees.iter().any(|w| w == &canon), "worktree_invalid")?;
    let main_repo = worktrees[0].clone();
    if canon == main_repo {
        Ok((main_repo, None))
    } else {
        Ok((main_repo, Some(canon)))
    }
}

/// Verify `candidate` is a valid, registered linked Git worktree belonging to `main_repo`
/// and strictly distinct from `main_repo`.
pub fn verify_linked_worktree(main_repo: &Path, candidate: &Path) -> Result<PathBuf> {
    let main_canon = io(main_repo.canonicalize())?;
    let (resolved_main, linked) = resolve_git_roots(candidate)?;
    require(resolved_main == main_canon, "worktree_invalid")?;
    linked.ok_or("worktree_required")
}

fn resolve_main_repo(project: &Path) -> Result<PathBuf> {
    if let Ok(worktrees) = registered_worktrees(project) {
        return Ok(worktrees[0].clone());
    }
    let top = git_in(project, &["rev-parse", "--show-toplevel"])?;
    io(Path::new(top.trim()).canonicalize())
}

fn store_dir_for_root(root: &Path) -> Result<PathBuf> {
    let home = env::var_os("MODELRELAY_AGENT_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| env::temp_dir().join("ModelRelay").join("batches"));
    require(
        home.is_absolute()
            && !home
                .components()
                .any(|c| c == std::path::Component::ParentDir),
        "state_path",
    )?;
    let ancestor = home.ancestors().find(|p| p.exists()).ok_or("state_path")?;
    outside_of(root, ancestor)?;
    let dir = home.join(pin_in(root, root.to_str().ok_or("encoding")?.as_bytes())?);
    if dir.exists() {
        outside_of(root, &dir)?;
    }
    Ok(dir)
}

pub fn store_dir_in(project: &Path) -> Result<(PathBuf, PathBuf)> {
    let (main_repo, _) = resolve_git_roots(project)?;
    let dir = store_dir_for_root(&main_repo)?;
    Ok((main_repo, dir))
}

/// Inspect the target project's external batch store without mutating it.
/// Resolves linked Git worktrees to the common main repository root, returns `BatchGuard::None`
/// for non-Git directories, and fails closed (`CorruptOrUnverified`) on interrupted `pending.json`
/// or corrupted/unverified `current.json`.
pub fn inspect_active_batch(project: &Path) -> BatchGuard {
    if !project.is_dir() {
        return BatchGuard::None;
    }
    let inside = matches!(
        git_in(project, &["rev-parse", "--is-inside-work-tree"]),
        Ok(out) if out.trim() == "true"
    );
    if !inside {
        return BatchGuard::None;
    }
    let main_repo = match resolve_main_repo(project) {
        Ok(root) => root,
        Err(code) => {
            return BatchGuard::CorruptOrUnverified {
                reason: format!("unable to resolve Git repository root ({code})"),
            };
        }
    };
    let dir = match store_dir_for_root(&main_repo) {
        Ok(dir) => dir,
        Err(code) => {
            return BatchGuard::CorruptOrUnverified {
                reason: format!("unable to resolve batch store ({code})"),
            };
        }
    };
    match dir.try_exists() {
        Ok(false) => return BatchGuard::None,
        Err(_) => {
            return BatchGuard::CorruptOrUnverified {
                reason: "unable to inspect batch store directory".into(),
            };
        }
        Ok(true) => (),
    }
    match dir.join("pending.json").try_exists() {
        Ok(true) => {
            return BatchGuard::CorruptOrUnverified {
                reason: "interrupted pending.json in batch store".into(),
            };
        }
        Err(_) => {
            return BatchGuard::CorruptOrUnverified {
                reason: "unable to inspect pending.json in batch store".into(),
            };
        }
        Ok(false) => (),
    }
    match load_from(&main_repo, &dir) {
        Ok(None) => BatchGuard::None,
        Ok(Some(state)) => {
            let batch = state.plan.batch.clone();
            let phase = state.phase().to_owned();
            if state.closed {
                BatchGuard::Closed {
                    batch,
                    state: phase,
                }
            } else {
                BatchGuard::Active {
                    batch,
                    state: phase,
                }
            }
        }
        Err(code) => BatchGuard::CorruptOrUnverified {
            reason: format!("batch store verification failed ({code})"),
        },
    }
}

fn load_from(project: &Path, dir: &Path) -> Result<Option<State>> {
    let p = dir.join("current.json");
    if !io(p.try_exists())? {
        return Ok(None);
    }
    decode_state(project, &io(fs::read(p))?).map(Some)
}

/// Verify both current and archived batch tuples against their project.
pub fn decode_state(project: &Path, bytes: &[u8]) -> Result<State> {
    let (checksum, s): (String, State) =
        serde_json::from_slice(bytes).map_err(|_| "corrupt_state")?;
    require(
        checksum == digest_in(project, &s)?
            && s.plan.schema == SCHEMA
            && s.binding == digest_in(project, &s.plan)?,
        "binding",
    )?;
    Ok(s)
}

pub fn peek_in(project: &Path) -> Result<(PathBuf, Option<State>)> {
    let (main_repo, dir) = store_dir_in(project)?;
    let state = if dir.exists() {
        load_from(&main_repo, &dir)?
    } else {
        None
    };
    Ok((dir, state))
}

pub fn open_in(project: &Path) -> Result<Store> {
    let (main_repo, dir) = store_dir_in(project)?;
    io(fs::create_dir_all(&dir))?;
    outside_of(&main_repo, &dir)?;
    let lock = io(OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join("owner.lock")))?;
    // Workers may submit simultaneously. Serialize the complete read/check/save
    // transaction, with a bounded wait if another process stops responding.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        match lock.try_lock() {
            Ok(()) => break,
            Err(std::fs::TryLockError::WouldBlock) if std::time::Instant::now() < until => {
                std::thread::sleep(std::time::Duration::from_millis(20))
            }
            Err(_) => return Err("busy"),
        }
    }
    Ok(Store {
        dir,
        project: main_repo,
        _lock: lock,
    })
}

impl Store {
    pub fn load(&self) -> Result<Option<State>> {
        load_from(&self.project, &self.dir)
    }

    pub fn save(&self, s: &State) -> Result<()> {
        let tmp = self.dir.join("pending.json");
        if io(tmp.try_exists())? {
            io(fs::remove_file(&tmp))?;
        }
        let mut file = io(File::create_new(&tmp))?;
        io(file.write_all(
            &serde_json::to_vec(&(digest_in(&self.project, s)?, s)).map_err(|_| "json")?,
        ))?;
        io(file.sync_all())?;
        drop(file);
        io(fs::rename(tmp, self.dir.join("current.json")))
    }

    pub fn archive(&self, s: &State) -> Result<()> {
        require(s.closed, "pending_work")?;
        let old = self.dir.join(format!("batch-{}.json", s.plan.batch));
        if !io(old.try_exists())? {
            io(fs::copy(self.dir.join("current.json"), old))?;
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) static TEST_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        contract::{Plan, Task},
        scope::Grant,
    };
    use std::{collections::BTreeMap, process::Command};

    fn temp_dir(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "modelrelay-mcp-store-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn init_git(repo: &Path) -> String {
        fs::create_dir_all(repo).unwrap();
        assert!(
            Command::new("git")
                .current_dir(repo)
                .args(["init", "-q"])
                .status()
                .unwrap()
                .success()
        );
        fs::write(repo.join("src.txt"), "hello\n").unwrap();
        assert!(
            Command::new("git")
                .current_dir(repo)
                .args(["add", "."])
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .current_dir(repo)
                .args([
                    "-c",
                    "user.name=Test",
                    "-c",
                    "user.email=test@example.invalid",
                    "commit",
                    "-qm",
                    "init",
                ])
                .status()
                .unwrap()
                .success()
        );
        git_in(repo, &["rev-parse", "HEAD"])
            .unwrap()
            .trim()
            .to_owned()
    }

    fn sample_state(repo: &Path, head: &str, closed: bool) -> State {
        let plan = Plan {
            schema: SCHEMA,
            batch: "B1".into(),
            baseline: head.into(),
            protected: vec![],
            tasks: vec![Task {
                read_only: false,
                id: "T1".into(),
                objective: "Edit src.txt".into(),
                operations: vec![Grant {
                    path: "src.txt".into(),
                    op: "modify".into(),
                    predicate: None,
                }],
                needs: vec!["src.txt".into()],
                checks: vec!["unit".into()],
                deliverables: vec!["code".into()],
                dependencies: vec![],
                workspaces: vec![],
                estimate: 10,
                attempts: 1,
                facts: vec![],
                milestones: vec![],
                preview_paths: vec![],
                route_override: None,
            }],
        };
        let binding = digest_in(repo, &plan).unwrap();
        State {
            plan,
            binding,
            started: 1,
            cursor: 0,
            records: vec![],
            base: BTreeMap::new(),
            blocked: false,
            closed,
            partial_acceptance: false,
            acceptance: None,
            head: head.into(),
            head_base: None,
            amendments: vec![],
            prefer_direct: false,
        }
    }

    #[test]
    fn inspect_active_batch_handles_non_git_active_closed_corrupt_pending_and_worktree() {
        let _guard = TEST_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let root = temp_dir("guard");
        let agent_home = root.join("agent-home");
        fs::create_dir_all(&agent_home).unwrap();
        let prev = env::var_os("MODELRELAY_AGENT_HOME");
        // SAFETY: serialized by ENV_LOCK across tests in this module.
        unsafe { env::set_var("MODELRELAY_AGENT_HOME", &agent_home) };

        // 1. Non-Git directory returns None.
        let plain = root.join("plain");
        fs::create_dir_all(&plain).unwrap();
        assert_eq!(inspect_active_batch(&plain), BatchGuard::None);

        // 2. Clean Git repo with no store returns None.
        let repo = root.join("repo");
        let head = init_git(&repo);
        assert_eq!(inspect_active_batch(&repo), BatchGuard::None);

        // 3. Active batch blocks writes, including from a linked Git worktree.
        let store = open_in(&repo).unwrap();
        store.save(&sample_state(&repo, &head, false)).unwrap();
        let active = inspect_active_batch(&repo);
        assert_eq!(
            active,
            BatchGuard::Active {
                batch: "B1".into(),
                state: "eligible".into()
            }
        );
        assert!(active.blocks_writes());

        let wt = root.join("wt1");
        assert!(
            Command::new("git")
                .current_dir(&repo)
                .args(["worktree", "add", "--detach", wt.to_str().unwrap(), &head])
                .status()
                .unwrap()
                .success()
        );
        assert_eq!(inspect_active_batch(&wt), active);

        // 4. Closed batch allows writes.
        store.save(&sample_state(&repo, &head, true)).unwrap();
        let closed = inspect_active_batch(&repo);
        assert_eq!(
            closed,
            BatchGuard::Closed {
                batch: "B1".into(),
                state: "accepted".into()
            }
        );
        assert!(!closed.blocks_writes());

        // 5. Interrupted pending.json blocks writes fail-closed even when current.json is closed.
        fs::write(store.dir.join("pending.json"), b"{").unwrap();
        let pending = inspect_active_batch(&repo);
        assert!(matches!(pending, BatchGuard::CorruptOrUnverified { .. }));
        assert!(pending.blocks_writes());
        fs::remove_file(store.dir.join("pending.json")).unwrap();

        // 6. Corrupted current.json blocks writes fail-closed.
        fs::write(store.dir.join("current.json"), b"not json").unwrap();
        let corrupt = inspect_active_batch(&repo);
        assert!(matches!(corrupt, BatchGuard::CorruptOrUnverified { .. }));
        assert!(corrupt.blocks_writes());

        // Cleanup worktree before removing root.
        let _ = Command::new("git")
            .current_dir(&repo)
            .args(["worktree", "remove", "--force", wt.to_str().unwrap()])
            .status();
        match prev {
            Some(v) => unsafe { env::set_var("MODELRELAY_AGENT_HOME", v) },
            None => unsafe { env::remove_var("MODELRELAY_AGENT_HOME") },
        }
        let _ = fs::remove_dir_all(&root);
    }
}
