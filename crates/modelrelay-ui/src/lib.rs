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

pub use prefs::{ThemePreference, UiPrefs};
pub use state::{
    AppState, DiagnosticsSectionTab, LifecycleOp, ProjectsBadge, RelaySnapshot, Tab, TraySummary,
    UiAction, WorkerCommand, WorkerEvent,
};
pub use worker::WorkerHandle;
