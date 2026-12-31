//! Backend supervision, diagnostic observations and offline simulation.
mod config;
pub mod control;
mod crypto;
mod diagnostics;
pub use modelrelay_monitor as hardware;
mod ipc;
pub mod live;
pub mod logging;
pub mod platform;
pub mod plugin_host;
pub mod proxy;
mod recovery;
mod scheduler;
pub mod version;
use config::{Config, Plugin, registry_all, registry_from_dir};
pub use config::{
    DesktopVerifyMode, MAX_EXECUTABLE_BYTES, Role, Route, RoutePreset, executable_hash, sha256,
    verify_authenticode,
};
pub use control::CancelMode;
use ipc::Session;
pub use modelrelay_plugin_sdk::backend::Residency;
use modelrelay_plugin_sdk::{
    EmptyParams,
    backend::{
        AppliedReply as Applied, EndpointParams, InspectReply as Inspection, ObservationReply,
        ValidateParams as Validation, ValidateReply as Validated,
    },
};
pub use platform::{CLI_BINARY, TRAY_BINARY, diagnostics_base_dir, supports_authenticode};
use serde::Serialize;
use std::{path::Path, time::Duration};
pub use version::{
    DEFAULT_UPDATE_CHECK_INTERVAL_HOURS, MAX_UPDATE_CHECK_INTERVAL_HOURS,
    MIN_UPDATE_CHECK_INTERVAL_HOURS, UpdateChannel, UpdatePolicy,
};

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

/// Inventory is inert. Only a configured/pinned plugin with matching binary pin enables execution.
pub fn discover(root: &Path) -> Result<Vec<String>> {
    Ok(registry_all(root, false)?.into_keys().collect())
}
/// A sequential diagnostic sample carries no authority to serve or mutate.
#[derive(Serialize)]
pub struct Observation {
    pub state: Residency,
    pub load_fields: usize,
    pub prediction_fields: usize,
    pub matching_profiles: Vec<String>,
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
    allow_remote_backend: bool,
    cancel_mode: CancelMode,
}
impl Supervisor {
    pub fn open(root: &Path, timeout: Duration) -> Result<Self> {
        let base = root.canonicalize().map_err(|_| Error::File)?;
        let plugins_dir = config::child(&base, "plugins")?;
        Self::open_with_plugins(&base, &plugins_dir, timeout)
    }

    pub fn open_with_plugins(
        config_root: &Path,
        plugins_dir: &Path,
        timeout: Duration,
    ) -> Result<Self> {
        Self::open_with_options(config_root, plugins_dir, timeout, false)
    }

    pub fn open_with_options(
        config_root: &Path,
        plugins_dir: &Path,
        timeout: Duration,
        allow_remote_backend: bool,
    ) -> Result<Self> {
        Self::open_with_policy(
            config_root,
            plugins_dir,
            timeout,
            allow_remote_backend,
            CancelMode::Drain,
        )
    }

    pub fn open_with_policy(
        config_root: &Path,
        plugins_dir: &Path,
        timeout: Duration,
        allow_remote_backend: bool,
        cancel_mode: CancelMode,
    ) -> Result<Self> {
        let mut plugins = registry_from_dir(plugins_dir, true)?;
        let config = Config::load_with_options(config_root, &plugins, allow_remote_backend)?;
        if timeout.is_zero() || timeout > Duration::from_secs(30) || config.backends.len() != 1 {
            return Err(Error::Config);
        }
        let plugin = plugins
            .remove(&config.backends[0].plugin)
            .ok_or(Error::Disabled)?;
        Ok(Self {
            root: config_root.canonicalize().map_err(|_| Error::File)?,
            config,
            plugin,
            session: None,
            verified: false,
            timeout,
            allow_remote_backend,
            cancel_mode,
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
        let report: Inspection = session.call("inspect", EmptyParams {})?;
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
        let report: ObservationReply = session.call("inspect", EndpointParams { endpoint })?;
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
        let result: Applied = session.call("probe", EmptyParams {})?;
        if !result.applied {
            return Err(Error::Unverified);
        }
        self.session = Some(session);
        Ok(())
    }
}
