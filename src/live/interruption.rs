use super::{Error, File, Path, PathBuf, Result, Write, write_receipt};
use crate::recovery::{Stage, history_hash};
use std::{
    io::{BufRead, BufReader, Read, Seek},
    os::windows::fs::OpenOptionsExt,
    sync::OnceLock,
    time::{SystemTime, UNIX_EPOCH},
};

pub(super) struct Pending {
    journal: PathBuf,
    file: File,
    digest: String,
}
impl Pending {
    pub(super) fn open(journal: PathBuf, path: PathBuf, header: &str) -> Result<Self> {
        // Deny writes and replacement until the receipt has been synced.
        let mut file = File::options()
            .read(true)
            .share_mode(1)
            .open(path)
            .map_err(|_| Error::File)?;
        validate(&mut file, header)?;
        file.rewind().map_err(|_| Error::File)?;
        let digest = history_hash(&file)?;
        Ok(Self {
            journal,
            file,
            digest,
        })
    }
    pub(super) fn resolve(mut self) -> Result<()> {
        self.file.rewind().map_err(|_| Error::File)?;
        if history_hash(&self.file)? != self.digest {
            return Err(Error::Integrity);
        }
        write_receipt(&self.journal.join("recovered.sha256"), &self.digest)?;
        event("recovery_verified");
        Ok(())
    }
}

fn validate(input: impl Read, header: &str) -> Result<()> {
    let mut reader = BufReader::new(input);
    let mut line = String::new();
    let mut stage = Stage::Empty;
    for index in 0.. {
        line.clear();
        let n = reader
            .by_ref()
            .take(4096)
            .read_line(&mut line)
            .map_err(|_| Error::File)?;
        if n == 0 && index > 0 {
            return Ok(());
        }
        let value = line.strip_suffix('\n').ok_or(Error::Unverified)?;
        if index == 0 {
            if value != header {
                return Err(Error::Integrity);
            }
        } else {
            let next = serde_json::from_str(value).map_err(|_| Error::Unverified)?;
            if !stage.accepts(next) {
                return Err(Error::Unverified);
            }
            stage = next;
        }
    }
    unreachable!()
}

static LOG: OnceLock<File> = OnceLock::new();
fn now() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}
pub(super) fn init(base: &Path) -> Result<()> {
    let path = base.join(format!("operator-{}-{}.log", now(), std::process::id()));
    LOG.set(File::create_new(path).map_err(|_| Error::File)?)
        .map_err(|_| Error::File)?;
    std::panic::set_hook(Box::new(|info| {
        if let Some(loc) = info.location() {
            record(&format!("panic {}:{}", loc.file(), loc.line()));
        } else {
            event("panic")
        }
    }));
    event("startup");
    Ok(())
}
fn record(code: &str) {
    if let Some(mut f) = LOG.get() {
        let _ = f
            .write_all(format!("{} {code}\n", now()).as_bytes())
            .and_then(|_| f.sync_data());
    }
}
pub(crate) fn event(code: &'static str) {
    record(code)
}
pub(crate) fn blocked(reason: crate::control::BlockReason, detail: Option<&str>) {
    if LOG.get().is_some() {
        match detail.and_then(crate::ipc::sanitize_detail) {
            Some(d) => record(&format!("blocked_{reason:?} {d}")),
            None => record(&format!("blocked_{reason:?}")),
        }
    }
}
pub(crate) fn preflight_failed(detail: Option<&str>) {
    if LOG.get().is_some()
        && let Some(d) = detail.and_then(crate::ipc::sanitize_detail)
    {
        record(&format!("preflight_failed {d}"));
    }
}
pub(super) fn finish(result: &Result<()>) {
    match result {
        Ok(()) => event("exit_ok"),
        Err(e) => record(&format!("exit_{e:?}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validate_interruption() {
        assert!(
            validate(
                b"header\n\"loading\"\n\"resident\"\n\"serving\"\n".as_slice(),
                "header"
            )
            .is_ok()
        );
        for bad in [
            "",
            "other\n",
            "header\n\"serving\"\n",
            "header\n\"loading\"",
            "header\ninvalid\n",
        ] {
            assert!(validate(bad.as_bytes(), "header").is_err());
        }
    }
}
