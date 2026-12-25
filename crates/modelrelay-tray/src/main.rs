//! Standalone ModelRelay `winit` + `egui_glow` tray & desktop companion binary.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::process::ExitCode;

fn main() -> ExitCode {
    modelrelay_tray::run_main()
}
