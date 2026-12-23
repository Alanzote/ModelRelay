use crate::{Result, contract::State, engine::digest_in, git_in, pin_in, require};
use std::{
    env, fs,
    fs::{File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

pub const SCHEMA: &str = "v3-alpha";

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

fn store_dir_in(project: &Path) -> Result<PathBuf> {
    require(project.is_dir(), "project_root")?;
    require(
        git_in(project, &["rev-parse", "--show-prefix"])?
            .trim()
            .is_empty()
            && git_in(project, &["rev-parse", "--is-inside-work-tree"])?.trim() == "true",
        "project_root",
    )?;
    let root = io(project.canonicalize())?;
    let home = env::var_os("MODELRELAY_AGENT_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| env::temp_dir().join("ModelRelay").join("agent-v3"));
    require(
        home.is_absolute()
            && !home
                .components()
                .any(|c| c == std::path::Component::ParentDir),
        "state_path",
    )?;
    let ancestor = home.ancestors().find(|p| p.exists()).ok_or("state_path")?;
    outside_of(&root, ancestor)?;
    let dir = home.join(pin_in(&root, root.to_str().ok_or("encoding")?.as_bytes())?);
    if dir.exists() {
        outside_of(&root, &dir)?;
    }
    Ok(dir)
}

fn load_from(project: &Path, dir: &Path) -> Result<Option<State>> {
    let p = dir.join("current.json");
    if !io(p.try_exists())? {
        return Ok(None);
    }
    let (checksum, s): (String, State) =
        serde_json::from_slice(&io(fs::read(p))?).map_err(|_| "corrupt_state")?;
    require(
        checksum == digest_in(project, &s)?
            && s.plan.schema == SCHEMA
            && s.binding == digest_in(project, &s.plan)?,
        "binding",
    )?;
    Ok(Some(s))
}

pub fn peek_in(project: &Path) -> Result<(PathBuf, Option<State>)> {
    let dir = store_dir_in(project)?;
    let state = if dir.exists() {
        load_from(project, &dir)?
    } else {
        None
    };
    Ok((dir, state))
}

pub fn open_in(project: &Path) -> Result<Store> {
    let root = io(project.canonicalize())?;
    let dir = store_dir_in(&root)?;
    io(fs::create_dir_all(&dir))?;
    outside_of(&root, &dir)?;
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
        project: root,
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
