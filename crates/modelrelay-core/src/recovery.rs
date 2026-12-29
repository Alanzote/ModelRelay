//! Session history. A successful write is a precondition for dispatch.
//! No journal record can establish ownership in a new process.
use crate::{
    Error, Result,
    config::{Backend, child},
    crypto, platform,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{ErrorKind, Read, Seek, Write},
    path::Path,
};

const MAX_BYTES: u64 = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Stage {
    Empty,
    Loading,
    Resident,
    Unloading,
    Serving,
}

impl Stage {
    pub(crate) fn accepts(self, next: Self) -> bool {
        use Stage::*;
        matches!(
            (self, next),
            (Empty, Loading)
                | (Loading, Resident)
                | (Resident, Serving)
                | (Serving, Resident)
                | (Resident, Unloading)
                | (Unloading, Empty)
        )
    }
}

pub(crate) struct Journal {
    file: File,
    stage: Stage,
    bytes: u64,
    persistent: bool,
}

fn directory(parent: &Path, name: &str) -> Result<bool> {
    let created = match fs::create_dir(parent.join(name)) {
        Ok(()) => true,
        Err(e) if e.kind() == ErrorKind::AlreadyExists => false,
        Err(_) => return Err(Error::File),
    };
    let actual = child(parent, name)?;
    if actual != parent.join(name) || !actual.is_dir() {
        return Err(Error::Path);
    }
    Ok(created)
}

impl Journal {
    pub fn open(
        root: &Path,
        backend: &Backend,
        approval: Option<&str>,
        persistent: bool,
    ) -> Result<Self> {
        if !directory(root, ".modelrelay")? && approval.is_some() {
            return Err(Error::Blocked);
        }
        let name = if approval.is_some() {
            "qualification-v1"
        } else {
            "simulation-v1"
        };
        let state = root.join(".modelrelay");
        let fresh = directory(&state, name)?;
        if approval.is_some() && !fresh {
            return Err(Error::Blocked);
        }
        let dir = state.join(name);
        let path = dir.join("history");
        if !fresh && child(&dir, "history")? != path {
            return Err(Error::Path);
        }
        // Deny concurrent readers, replacement and writes for the entire host lifetime.
        let mut file =
            platform::open_exclusive_lock(&path, fresh, true).map_err(|_| Error::File)?;
        let header = format!(
            "{name} {} {} {} {}{}\n",
            backend.id,
            backend.plugin,
            backend.endpoint,
            backend.sha256,
            approval.map(|a| format!(" {a}")).unwrap_or_default()
        );
        if fresh {
            file.write_all(header.as_bytes())
                .and_then(|_| file.sync_all())
                .map_err(|_| Error::File)?;
        }
        file.rewind().map_err(|_| Error::File)?;
        let mut text = String::new();
        (&mut file)
            .take(MAX_BYTES + 1)
            .read_to_string(&mut text)
            .map_err(|_| Error::File)?;
        let bytes = text.len() as u64;
        if bytes > MAX_BYTES || !text.ends_with('\n') {
            return Err(Error::Unverified);
        }
        let mut stage = Stage::Empty;
        for line in text
            .strip_prefix(&header)
            .ok_or(Error::Unverified)?
            .split_terminator('\n')
        {
            let next = serde_json::from_str(line).map_err(|_| Error::Unverified)?;
            if !stage.accepts(next) {
                return Err(Error::Unverified);
            }
            stage = next;
        }
        Ok(Self {
            file,
            stage,
            bytes,
            persistent,
        })
    }
    pub fn completion_hash(&mut self) -> Result<String> {
        if !matches!(self.stage, Stage::Empty | Stage::Resident) {
            return Err(Error::Blocked);
        }
        self.file.rewind().map_err(|_| Error::File)?;
        if self.file.metadata().map_err(|_| Error::File)?.len() != self.bytes {
            return Err(Error::Unverified);
        }
        history_hash(&mut self.file)
    }
    pub fn stage(&self) -> Stage {
        self.stage
    }
    pub fn record(&mut self, next: Stage) -> Result<()> {
        if !self.stage.accepts(next) {
            return Err(Error::Blocked);
        }
        let mut line = serde_json::to_vec(&next).map_err(|_| Error::File)?;
        line.push(b'\n');
        if !self.persistent && self.bytes + line.len() as u64 > MAX_BYTES {
            return Err(Error::File);
        }
        self.file
            .write_all(&line)
            .and_then(|_| self.file.sync_all())
            .map_err(|_| Error::File)?;
        self.bytes += line.len() as u64;
        self.stage = next;
        Ok(())
    }
}

// Persistent histories may outgrow the bounded configuration/image reader.
pub(crate) fn history_hash(input: impl Read) -> Result<String> {
    crypto::sha256_reader(input, None)
}
