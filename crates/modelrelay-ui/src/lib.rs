//! Pure cross-platform `egui` companion UI, state machine, cosmetic preferences,
//! and bounded background worker for ModelRelay.
//!
//! Contains zero direct OS/Win32 calls and zero vendor/platform hardcoding.
pub mod icons;
pub mod popover;
pub mod prefs;
pub mod state;
pub mod theme;
pub mod views;
pub mod widgets;
pub mod window;
pub mod worker;

pub use modelrelay_ops::autostart::MAX_DELAY_SECS as MAX_LOGIN_DELAY_SECS;
pub use modelrelay_ops::update::{
    run_deferred_cleanup as run_update_deferred_cleanup,
    should_run_periodic_check as should_run_periodic_update_check,
};
pub use prefs::{ThemePreference, UiPrefs};
pub use state::{
    AppState, DiagnosticsSectionTab, LifecycleOp, LoginStartConfig, ProjectsBadge, RelaySnapshot,
    Tab, TraySummary, UiAction, WorkerCommand, WorkerEvent,
};
pub use worker::WorkerHandle;
