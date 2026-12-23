#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("modelrelay-tray is currently supported on Windows only.");
    std::process::ExitCode::FAILURE
}

#[cfg(windows)]
use std::{
    env,
    os::windows::process::CommandExt,
    process::{Command, ExitCode, Stdio},
};
#[cfg(windows)]
use windows_sys::{
    Win32::{
        System::Threading::CREATE_NO_WINDOW,
        UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW},
    },
    core::w,
};

#[cfg(windows)]
fn launch() -> Result<(), &'static str> {
    let cli = env::current_exe()
        .map_err(|_| "Could not locate the ModelRelay installation.")?
        .with_file_name("modelrelay.exe");
    if !cli.is_file() {
        return Err("Place modelrelay.exe beside modelrelay-tray.exe and try again.");
    }
    let status = Command::new(cli)
        .arg("tray")
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|_| "Could not start modelrelay.exe. Check the installation and permissions.")?;
    if !status.success() {
        return Err(
            "Tray startup failed. Open ModelRelay directly from File Explorer. Check for an existing ModelRelay icon in the notification area.",
        );
    }
    Ok(())
}

#[cfg(windows)]
fn main() -> ExitCode {
    if let Err(message) = launch() {
        let text: Vec<u16> = message.encode_utf16().chain([0]).collect();
        // SAFETY: Both strings are NUL-terminated and valid throughout the dialog.
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                w!("ModelRelay"),
                MB_OK | MB_ICONERROR,
            );
        }
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
