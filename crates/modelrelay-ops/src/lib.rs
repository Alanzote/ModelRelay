//! Shared transactional operations engine consumed identically by `modelrelay-cli` and
//! `modelrelay-ui` (zero UI/CLI framework dependencies).
pub mod autostart;
pub mod config_mgr;
pub mod diagnostics_report;
pub mod doctor;
pub mod fs_safe;
pub mod logs;
pub mod plugins;
pub mod project_settings;
pub mod provider;
pub mod skills;
pub mod update;

pub use modelrelay_mcp::store::BatchGuard;

pub type OpsResult<T> = std::result::Result<T, String>;
