use super::{Error, File, Path, PathBuf, Result, write_receipt};
use crate::{
    logging::{self, LogLevel},
    platform,
    recovery::{Stage, history_hash},
};
use std::io::{BufRead, BufReader, Read, Seek};

#[cfg_attr(not(windows), allow(dead_code))]
pub(super) struct Pending {
    journal: PathBuf,
    file: File,
    digest: String,
}
#[cfg_attr(not(windows), allow(dead_code))]
impl Pending {
    pub(super) fn open(journal: PathBuf, path: PathBuf, header: &str) -> Result<Self> {
        // Deny writes and replacement until the receipt has been synced.
        let mut file = platform::open_read_pinned(&path).map_err(|_| Error::File)?;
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

#[cfg_attr(not(windows), allow(dead_code))]
pub(super) fn init(base: &Path) -> Result<()> {
    logging::init(base)?;
    let mut fields = std::collections::BTreeMap::new();
    fields.insert(
        "version".to_owned(),
        logging::LogValue::Str(crate::version::BUILD_VERSION.to_owned()),
    );
    logging::emit_full(
        LogLevel::Info,
        "operator",
        "startup",
        None,
        None,
        None,
        None,
        fields,
    );
    Ok(())
}

pub(crate) fn event(code: &'static str) {
    let (level, component) = match code {
        "control_failure" => (LogLevel::Error, "control"),
        "interrupt"
        | "client_disconnected"
        | "upstream_abort_sent"
        | "recovery_requires_service_reset" => (LogLevel::Warn, "operator"),
        "cancellation_settled" => (LogLevel::Info, "scheduler"),
        _ => (LogLevel::Info, "operator"),
    };
    logging::emit(level, component, code, None);
}

pub(crate) fn blocked(reason: crate::control::BlockReason, detail: Option<&str>) {
    logging::emit_reason(
        LogLevel::Error,
        "scheduler",
        "blocked",
        &format!("{reason:?}"),
        detail,
    );
}

pub(crate) fn preflight_failed(detail: Option<&str>) {
    logging::emit(LogLevel::Error, "operator", "preflight_failed", detail);
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(super) fn finish(result: &Result<()>) {
    match result {
        Ok(()) => event("exit_ok"),
        Err(e) => logging::emit_reason(
            LogLevel::Error,
            "operator",
            "exit_error",
            &format!("{e:?}"),
            None,
        ),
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
