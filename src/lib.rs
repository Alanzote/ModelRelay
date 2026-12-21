//! Backend supervision, diagnostic observations and offline simulation.
mod config;
pub mod control;
mod diagnostics;
pub use modelrelay_monitor as hardware;
mod ipc;
pub mod live;
pub mod proxy;
mod recovery;
mod scheduler;
use config::{Config, Plugin, registry};
pub use config::{Role, Route, executable_hash, sha256};
use ipc::Session;
use serde::{Deserialize, Serialize};
use serde_json::{json, value::RawValue};
use std::{net::SocketAddr, path::Path, time::Duration};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    DesktopClose,
    Cancelled,
    Busy,
    File,
    Config,
    Path,
    Manifest,
    Duplicate,
    Disabled,
    Integrity,
    Endpoint,
    Launch,
    Handshake,
    Protocol,
    Rejected,
    Timeout,
    Disconnected,
    Blocked,
    Unverified,
    Unsupported,
}
pub type Result<T> = std::result::Result<T, Error>;

/// Inventory is inert. Only a configured backend and matching binary pin enable execution.
pub fn discover(root: &Path) -> Result<Vec<String>> {
    Ok(registry(root)?.into_keys().collect())
}
#[derive(Serialize)]
struct Validation<'a> {
    model: &'a str,
    context: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_parallel: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    unified_kv_cache: Option<bool>,
    settings: &'a RawValue,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Validated {
    valid: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inspection {
    state: String,
    endpoint: SocketAddr,
}
#[derive(Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Residency {
    Empty,
    Resident,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ObservationReply {
    endpoint: SocketAddr,
    state: Residency,
    load_fields: usize,
    prediction_fields: usize,
    matches: Vec<usize>,
}

/// A sequential diagnostic sample carries no authority to serve or mutate.
#[derive(Serialize)]
pub struct Observation {
    pub state: Residency,
    pub load_fields: usize,
    pub prediction_fields: usize,
    pub matching_profiles: Vec<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Applied {
    applied: bool,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Blocked,
    AwaitingInspection,
    VerifiedEmpty,
}

#[derive(Serialize)]
pub struct Status<'a> {
    pub backend: &'a str,
    pub plugin: &'a str,
    pub state: State,
    pub routes: &'a [Route],
    pub roles: &'a [Role],
}

pub struct Supervisor {
    root: std::path::PathBuf,
    config: Config,
    plugin: Plugin,
    session: Option<Session>,
    verified: bool,
    timeout: Duration,
}
impl Supervisor {
    pub fn open(root: &Path, timeout: Duration) -> Result<Self> {
        let mut plugins = registry(root)?;
        let config = Config::load(root, &plugins)?;
        if timeout.is_zero() || timeout > Duration::from_secs(30) || config.backends.len() != 1 {
            return Err(Error::Config);
        }
        let plugin = plugins
            .remove(&config.backends[0].plugin)
            .ok_or(Error::Disabled)?;
        Ok(Self {
            root: root.canonicalize().map_err(|_| Error::File)?,
            config,
            plugin,
            session: None,
            verified: false,
            timeout,
        })
    }
    pub fn status(&self) -> Status<'_> {
        let backend = &self.config.backends[0];
        Status {
            backend: &backend.id,
            plugin: &backend.plugin,
            state: match (&self.session, self.verified) {
                (None, _) => State::Blocked,
                (Some(_), false) => State::AwaitingInspection,
                (Some(_), true) => State::VerifiedEmpty,
            },
            routes: &self.config.routes,
            roles: &self.config.roles,
        }
    }
    /// Explicit single start attempt. Revalidate every profile before inspection.
    pub fn connect(&mut self) -> Result<()> {
        self.connect_until(None)
    }
    fn connect_until(&mut self, expires: Option<std::time::Instant>) -> Result<()> {
        self.session = None;
        self.verified = false;
        let mut session = Session::start(
            &self.plugin,
            &self.config.backends[0].sha256,
            self.timeout,
            expires,
        )?;
        for profile in &self.config.profiles {
            let model = self
                .config
                .models
                .iter()
                .find(|m| m.id == profile.model)
                .ok_or(Error::Config)?;
            let result: Validated = session.call(
                "validate",
                Validation {
                    model: &model.key,
                    context: profile.context,
                    max_parallel: (profile.max_parallel != 1).then_some(profile.max_parallel),
                    unified_kv_cache: profile.unified_kv_cache.then_some(true),
                    settings: &profile.settings,
                },
            )?;
            if !result.valid {
                return Err(Error::Rejected);
            }
        }
        self.session = Some(session);
        Ok(())
    }
    pub fn inspect(&mut self) -> Result<()> {
        self.verified = false;
        if self
            .plugin
            .manifest
            .capabilities
            .iter()
            .any(|c| c == "observation")
        {
            return Err(Error::Unsupported);
        }
        let mut session = self.session.take().ok_or(Error::Blocked)?;
        let report: Inspection = session.call("inspect", json!({}))?;
        if report.endpoint != self.config.backends[0].endpoint {
            return Err(Error::Endpoint);
        }
        if report.state != "empty" {
            return Err(Error::Unverified);
        }
        self.session = Some(session);
        self.verified = true;
        Ok(())
    }
    /// Consume the supervisor so this exchange can never promote a session
    /// into the synthetic probe or the scheduler.
    pub fn observe(mut self) -> Result<Observation> {
        if !self
            .plugin
            .manifest
            .capabilities
            .iter()
            .any(|c| c == "observation")
        {
            return Err(Error::Unsupported);
        }
        self.connect()?;
        let endpoint = self.config.backends[0].endpoint;
        let mut session = self.session.take().ok_or(Error::Blocked)?;
        let report: ObservationReply = session.call("inspect", json!({"endpoint":endpoint}))?;
        if report.endpoint != endpoint {
            return Err(Error::Endpoint);
        }
        match report.state {
            Residency::Empty
                if report.load_fields != 0
                    || report.prediction_fields != 0
                    || !report.matches.is_empty() =>
            {
                return Err(Error::Protocol);
            }
            Residency::Resident if report.load_fields == 0 || report.prediction_fields == 0 => {
                return Err(Error::Unverified);
            }
            _ => (),
        }
        if report.matches.windows(2).any(|pair| pair[0] >= pair[1]) {
            return Err(Error::Protocol);
        }
        let matching_profiles = report
            .matches
            .into_iter()
            .map(|i| {
                self.config
                    .profiles
                    .get(i)
                    .map(|p| p.id.clone())
                    .ok_or(Error::Protocol)
            })
            .collect::<Result<_>>()?;
        Ok(Observation {
            state: report.state,
            load_fields: report.load_fields,
            prediction_fields: report.prediction_fields,
            matching_profiles,
        })
    }
    /// Synthetic protocol exercise only. Consumes the inspection on every attempt.
    /// There is no implicit recovery and no retry of an unanswered operation.
    pub fn probe(&mut self) -> Result<()> {
        if !self.verified {
            return Err(Error::Blocked);
        }
        if !self
            .plugin
            .manifest
            .capabilities
            .iter()
            .any(|c| c == "probe")
        {
            return Err(Error::Unsupported);
        }
        self.verified = false;
        let mut session = self.session.take().ok_or(Error::Blocked)?;
        let result: Applied = session.call("probe", json!({}))?;
        if !result.applied {
            return Err(Error::Unverified);
        }
        self.session = Some(session);
        Ok(())
    }
}
