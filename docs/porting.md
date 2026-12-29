# Porting ModelRelay to New Operating Systems

ModelRelay currently ships with a complete Windows implementation (`x86_64-pc-windows-msvc`), while keeping its core proxy, scheduler, supervisor, pure-Rust SHA-256 hashing, recovery journals, logging, diagnostics, MCP workflow server, transactional ops engine, benchmark engine, plugin SDK, `egui` UI views, and offline test runner cross-platform.

This guide maps the exact OS abstraction seams required to bring full live operator, hardware monitoring, login startup, and desktop tray support to Linux or macOS.

## What is already cross-platform

- **Tooling & offline tests:** [`tools/test.py`](../tools/test.py), [`tools/version.py`](../tools/version.py), [`tests/_platform.py`](../tests/_platform.py), and all 14 `tests/offline/*.py` suites run on Python 3.9+ without PowerShell. Windows-only PE resource checks (`tests/offline/windows_resources.ps1`) and Win32 desktop suites (`--desktop`/`--tray`/`--lifetime`) are gated automatically on `sys.platform == "win32"`.
- **Build scripts (`build.rs`):** Every `build.rs` that compiles Windows `.rc` resources early-returns whenever `CARGO_CFG_TARGET_OS != "windows" || CARGO_CFG_TARGET_ENV != "msvc"`.
- **Core offline & shared crates:**
  - `modelrelay-plugin-sdk` (including `manifest::resolve_executable_filename`, which accepts extensionless executable stems on all OSes plus `<stem>.exe` on Windows for backward compatibility)
  - `modelrelay-core::crypto` (pure-Rust streaming FIPS 180-4 SHA-256, zero OS FFI)
  - `modelrelay-core::platform` (`CLI_BINARY`, `TRAY_BINARY`, `is_binary_name`, `supports_authenticode`, `diagnostics_base_dir`, `EndpointGuard`, `exclusive_socket`, file locking, background command helper)
  - `modelrelay-core::{config, diagnostics, ipc, logging, plugin_host, proxy, recovery, scheduler, version}`
  - `modelrelay-mcp`, `modelrelay-skills`, `modelrelay-ops`, `modelrelay-bench`, `modelrelay-ui`, `modelrelay-tray-platform`, `modelrelay-monitor`
  - First-party plugins (`lmstudio-backend`, `opencode-provider`, `t3-code`) and `tests/fixtures/mock-backend`

## OS adapter seams to implement for Linux / macOS

| Subsystem | Seam / Trait | Windows implementation | Recommended Linux / macOS implementation |
| --- | --- | --- | --- |
| **Control plane IPC** | [`crates/modelrelay-core/src/control.rs`](../crates/modelrelay-core/src/control.rs) (`Control`, `runs`, `request`, `diagnostics`) | Windows Named Pipes (`\\.\pipe\ModelRelay-v1-*`) + SID/image/generation verification | Unix Domain Sockets under `$XDG_RUNTIME_DIR/modelrelay/` (Linux) or `$TMPDIR/modelrelay-$UID/` (macOS) with `0o700` dir permissions + `SO_PEERCRED` (Linux) / `LOCAL_PEERCRED` + `LOCAL_PEERPID` (macOS) + executable path verification |
| **Detached operator launcher** | [`crates/modelrelay-core/src/live.rs`](../crates/modelrelay-core/src/live.rs) (`Launch`, `launch`, `background`, `launch_tray`, `verify_independent_host`) | `CreateProcessW` with `CREATE_BREAKAWAY_FROM_JOB`, Named Pipe launch handshake | `setsid` / detached double-fork (or `posix_spawn`) + Unix socketpair / private UDS readiness handshake; keep same fail-closed digest verification |
| **Local backend desktop supervision** | [`crates/modelrelay-core/src/live/desktop.rs`](../crates/modelrelay-core/src/live/desktop.rs) (`Desktop::{pin, ensure}`, `DesktopRun::{eligible, close, verify_listener, verify_empty}`) | `WinVerifyTrust` Authenticode / SHA-256 pin, Toolhelp32 + IP Helper TCP table, `WM_CLOSE` | SHA-256 pin (plus optional macOS `codesign`/SecCode verification), `/proc/<pid>/fd` + `/proc/net/tcp` (Linux) or `libproc` (macOS), graceful `SIGTERM` for owned child only |
| **Login companion (autostart)** | [`crates/modelrelay-ops/src/autostart/mod.rs`](../crates/modelrelay-ops/src/autostart/mod.rs) (`AutostartBackend` trait) | [`autostart/windows.rs`](../crates/modelrelay-ops/src/autostart/windows.rs) (`HKCU\...\Run` + read-only `StartupApproved\Run`) | macOS: `~/Library/LaunchAgents/dev.modelrelay.tray.plist`; Linux: `$XDG_CONFIG_HOME/autostart/modelrelay-tray.desktop` (reusing existing transactional receipt/backup/conflict engine untouched) |
| **Hardware telemetry monitor** | [`crates/modelrelay-monitor/src/lib.rs`](../crates/modelrelay-monitor/src/lib.rs) (`Monitor` trait, `HostInfo`, `Sample`) | [`crates/modelrelay-monitor-windows/`](../crates/modelrelay-monitor-windows/) (`nvml.dll`, `GetSystemTimes`, `GlobalMemoryStatusEx`) | New `modelrelay-monitor-linux` (`libnvidia-ml.so.1` via `dlopen`, `/proc/stat`, `/proc/meminfo`) / `modelrelay-monitor-macos` (Mach host stats / IOKit) wired under `[target.'cfg(...)'.dependencies]` |
| **System tray host** | [`crates/modelrelay-tray-platform/src/lib.rs`](../crates/modelrelay-tray-platform/src/lib.rs) (`PlatformTray`, `SingleInstance`, `HostLifetime`, `OsTheme`) | [`crates/modelrelay-tray-windows/`](../crates/modelrelay-tray-windows/) (`Shell_NotifyIconW`, `Local\ModelRelay.Tray` mutex) | New `modelrelay-tray-linux` (StatusNotifierItem / AppIndicator over D-Bus + flock single-instance) / `modelrelay-tray-macos` (`NSStatusBar` + `NSMenu` / popover), wired into `platform_backend` in [`crates/modelrelay-tray/src/lib.rs`](../crates/modelrelay-tray/src/lib.rs) |
| **Benchmark preflight & CUDA module probe** | [`crates/modelrelay-bench/src/preflight.rs`](../crates/modelrelay-bench/src/preflight.rs) & [`plugins/lmstudio-backend/src/native/raw_engine.rs`](../plugins/lmstudio-backend/src/native/raw_engine.rs) | Win32 Toolhelp32 process/module snapshots | Linux: `/proc/<pid>/comm` + `/proc/<pid>/maps` (`libggml-cuda.so` / `libcudart.so`); macOS: `libproc` + Metal runtime check |

## Safety invariants to preserve on every platform

1. **Fail closed on ownership & residency:** Never kill unrelated processes, evict unrelated models, or mutate private app databases.
2. **Same-user peer authentication:** Control IPC must verify peer UID/PID and executable path—socket/pipe names are discovery hints, never credentials.
3. **Zero GUI crates on `modelrelay` CLI:** Keep `cargo tree -p modelrelay-cli` free of `egui`, `winit`, `glow`, `rfd`, `modelrelay-tray`, and `modelrelay-ui` (enforced automatically by `tools/test.py`).
4. **Symlink & hardlink refusal:** Reject symlinks/reparse points and untrusted directory chains before reading or atomically replacing configs, receipts, or plugin executables.
5. **Exact SHA-256 plugin pinning:** Always resolve manifest `executable` through `modelrelay_plugin_sdk::manifest::resolve_executable_filename` and verify both `plugin.json` and binary SHA-256 before execution.
