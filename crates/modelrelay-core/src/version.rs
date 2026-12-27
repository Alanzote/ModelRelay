//! Single-source product and build version constants.
//!
//! - `VERSION`: clean SemVer (`MAJOR.MINOR.PATCH`) from `[workspace.package].version`, used for
//!   Windows PE resources and deterministic `SKILL.md` / `READY` headers.
//! - `BUILD_VERSION`: SemVer 2.0.0 string with optional `+g<shortsha>[.dirty]` build metadata on
//!   untagged commits, surfaced in CLI `--version`, Tray UI, status endpoints, logs, and diagnostics.

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const BUILD_VERSION: &str = env!("MODELRELAY_BUILD_VERSION");
