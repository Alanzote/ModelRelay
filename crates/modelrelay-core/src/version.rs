//! Single-source product and build version constants and update policy types.
//!
//! - `VERSION`: clean SemVer (`MAJOR.MINOR.PATCH`) from `[workspace.package].version`, used for
//!   Windows PE resources and deterministic `SKILL.md` / `READY` headers.
//! - `BUILD_VERSION`: SemVer 2.0.0 string with `+dev` in debug builds (or `+g<shortsha>[.dirty]`
//!   on untagged release builds / `MODELRELAY_BUILD_METADATA=git`), surfaced in CLI `--version`,
//!   Tray UI, status endpoints, logs, and diagnostics.
use serde::{Deserialize, Serialize};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const BUILD_VERSION: &str = env!("MODELRELAY_BUILD_VERSION");

pub const MIN_UPDATE_CHECK_INTERVAL_HOURS: u32 = 6;
pub const MAX_UPDATE_CHECK_INTERVAL_HOURS: u32 = 168;
pub const DEFAULT_UPDATE_CHECK_INTERVAL_HOURS: u32 = 24;

/// Whether this binary carries untagged/dirty SemVer build metadata (`+g<sha>[.dirty]`).
pub fn is_dev_build() -> bool {
    BUILD_VERSION != VERSION
}

/// Release channel selected for consent-gated GitHub Release update checks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateChannel {
    #[default]
    Stable,
    Prerelease,
}

impl UpdateChannel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Prerelease => "prerelease",
        }
    }
}

fn default_update_check_interval_hours() -> u32 {
    DEFAULT_UPDATE_CHECK_INTERVAL_HOURS
}

/// Opt-in update check policy persisted under `config/pins.json`.
///
/// Defaults strictly to manual checks (`auto_check: false`, `channel: "stable"`,
/// `check_interval_hours: 24`) so fresh installs make zero unsolicited outbound requests.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdatePolicy {
    #[serde(default)]
    pub channel: UpdateChannel,
    #[serde(default)]
    pub auto_check: bool,
    #[serde(default = "default_update_check_interval_hours")]
    pub check_interval_hours: u32,
}

impl Default for UpdatePolicy {
    fn default() -> Self {
        Self {
            channel: UpdateChannel::Stable,
            auto_check: false,
            check_interval_hours: DEFAULT_UPDATE_CHECK_INTERVAL_HOURS,
        }
    }
}

impl UpdatePolicy {
    pub fn is_valid(&self) -> bool {
        (MIN_UPDATE_CHECK_INTERVAL_HOURS..=MAX_UPDATE_CHECK_INTERVAL_HOURS)
            .contains(&self.check_interval_hours)
    }

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}
