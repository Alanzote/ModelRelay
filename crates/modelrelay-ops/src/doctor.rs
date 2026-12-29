//! Structured offline & runtime health diagnostics (`DoctorReport`) shared by UI and tooling.
use crate::{
    autostart::{self, AutostartStatusKind, OsApprovalState},
    config_mgr::load_operator_config,
    plugins::{PluginPinStatus, scan_plugins},
};
use modelrelay_core::{CancelMode, DesktopVerifyMode, executable_hash, verify_authenticode};
use std::{
    fs,
    net::{Ipv4Addr, SocketAddrV4, TcpListener},
    path::Path,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoctorSeverity {
    Pass,
    Warn,
    Fail,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoctorCheck {
    pub name: String,
    pub status: DoctorSeverity,
    pub summary: String,
    pub detail: Option<String>,
    pub remediation: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoctorReport {
    pub overall_ok: bool,
    pub port: u16,
    pub relay_running: bool,
    pub headline: String,
    pub checks: Vec<DoctorCheck>,
}

impl DoctorReport {
    pub fn to_plain_text(&self) -> String {
        let mut lines = Vec::new();
        lines.push(format!(
            "ModelRelay Doctor Report (port {}, relay {})",
            self.port,
            if self.relay_running {
                "running"
            } else {
                "stopped"
            }
        ));
        lines.push(format!(
            "Overall: {} — {}",
            if self.overall_ok {
                "PASS"
            } else {
                "ISSUES FOUND"
            },
            self.headline
        ));
        lines.push(String::new());
        for c in &self.checks {
            let tag = match c.status {
                DoctorSeverity::Pass => "PASS",
                DoctorSeverity::Warn => "WARN",
                DoctorSeverity::Fail => "FAIL",
            };
            lines.push(format!("[{tag}] {}: {}", c.name, c.summary));
            if let Some(ref d) = c.detail {
                lines.push(format!("       {d}"));
            }
            if let Some(ref r) = c.remediation {
                lines.push(format!("       Action: {r}"));
            }
        }
        lines.join("\n")
    }
}

pub fn run_doctor_report(
    install_dir: &Path,
    port: u16,
    relay_running: bool,
    core_verify: Result<(), String>,
) -> DoctorReport {
    let mut checks = Vec::new();
    let plugins_dir = install_dir.join("plugins");

    // 1. Relay Configuration & Pins
    let loaded = load_operator_config(install_dir);
    let mut backend_plugin_id = None;
    let mut backend_endpoint_port = None;
    let mut cancel_mode = CancelMode::Drain;
    let mut desktop_policy = None;

    match &loaded {
        Ok(Some(cfg)) => {
            let sha_ok = cfg.relay_doc.sha256 == cfg.pins.relay_sha256;
            cancel_mode = cfg.pins.cancel_mode;
            desktop_policy = cfg.pins.desktop.clone();
            if let Some(b) = cfg.relay.backends.first() {
                backend_plugin_id = Some((b.plugin.clone(), b.sha256.clone(), b.endpoint));
                backend_endpoint_port = Some(b.endpoint.port());
            }
            let cancel_str = match cfg.pins.cancel_mode {
                CancelMode::Drain => "drain",
                CancelMode::Abort => "abort",
            };
            let remote_str = if cfg.pins.allow_remote_backend {
                "remote LAN/VPN enabled"
            } else {
                "loopback only"
            };
            if sha_ok {
                checks.push(DoctorCheck {
                    name: "Relay Configuration".into(),
                    status: DoctorSeverity::Pass,
                    summary: format!(
                        "{} model(s), {} profile(s), {} route(s) · cancel: {cancel_str} · {remote_str}",
                        cfg.relay.models.len(),
                        cfg.relay.profiles.len(),
                        cfg.relay.routes.len()
                    ),
                    detail: Some(format!("relay.json SHA-256: {}…", &cfg.relay_doc.sha256[..16])),
                    remediation: None,
                });
            } else {
                checks.push(DoctorCheck {
                    name: "Relay Configuration".into(),
                    status: DoctorSeverity::Fail,
                    summary: "config/relay.json digest does not match config/pins.json".into(),
                    detail: Some(format!(
                        "on disk: {}… vs pinned: {}…",
                        &cfg.relay_doc.sha256[..16.min(cfg.relay_doc.sha256.len())],
                        &cfg.pins.relay_sha256[..16.min(cfg.pins.relay_sha256.len())]
                    )),
                    remediation: Some(
                        "Review config/relay.json or re-save via Settings → Relay & Profiles."
                            .into(),
                    ),
                });
            }
        }
        Ok(None) => {
            checks.push(DoctorCheck {
                name: "Relay Configuration".into(),
                status: DoctorSeverity::Fail,
                summary: "config/relay.json or config/pins.json is not configured".into(),
                detail: None,
                remediation: Some(
                    "Run the Initial Setup wizard to create your configuration.".into(),
                ),
            });
        }
        Err(e) => {
            checks.push(DoctorCheck {
                name: "Relay Configuration".into(),
                status: DoctorSeverity::Fail,
                summary: "Failed to read or parse configuration".into(),
                detail: Some(e.clone()),
                remediation: Some(
                    "Inspect config/relay.json and config/pins.json for syntax errors.".into(),
                ),
            });
        }
    }

    // 2. Backend Plugin & Integrity
    match scan_plugins(&plugins_dir) {
        Ok(plugins) => {
            let approved = plugins
                .iter()
                .filter(|p| p.status == PluginPinStatus::PinnedAndVerified)
                .count();
            if let Some((ref pid, ref cfg_sha, ep)) = backend_plugin_id {
                if let Some(p) = plugins.iter().find(|p| p.id == *pid) {
                    let pin_ok = p.status == PluginPinStatus::PinnedAndVerified
                        && p.executable_sha256.as_deref() == Some(cfg_sha.as_str());
                    let cancel_ok = cancel_mode == CancelMode::Drain
                        || p.capabilities.iter().any(|c| c == "http_cancel");
                    if pin_ok && cancel_ok {
                        checks.push(DoctorCheck {
                            name: "Backend Plugin & Pins".into(),
                            status: DoctorSeverity::Pass,
                            summary: format!(
                                "{} v{} verified ({approved}/{} plugins approved)",
                                p.display_title(),
                                p.version.as_deref().unwrap_or("?"),
                                plugins.len()
                            ),
                            detail: Some(format!(
                                "Endpoint: {ep} · capabilities: {}",
                                p.capabilities.join(", ")
                            )),
                            remediation: None,
                        });
                    } else if !pin_ok {
                        checks.push(DoctorCheck {
                            name: "Backend Plugin & Pins".into(),
                            status: DoctorSeverity::Fail,
                            summary: format!("Backend plugin '{}' failed SHA-256 pin verification", p.display_title()),
                            detail: p.detail.clone(),
                            remediation: Some(
                                "Open Settings → Plugins & Pins to review and re-approve the backend plugin."
                                    .into(),
                            ),
                        });
                    } else {
                        checks.push(DoctorCheck {
                            name: "Backend Plugin & Pins".into(),
                            status: DoctorSeverity::Fail,
                            summary: "Abort disconnect mode requires backend capability 'http_cancel'".into(),
                            detail: Some(format!("Plugin '{}' does not advertise http_cancel.", p.id)),
                            remediation: Some(
                                "Switch Client Disconnect Handling back to Drain in Settings → Backend & Desktop."
                                    .into(),
                            ),
                        });
                    }
                } else {
                    checks.push(DoctorCheck {
                        name: "Backend Plugin & Pins".into(),
                        status: DoctorSeverity::Fail,
                        summary: format!("Configured backend plugin '{pid}' was not found in plugins/"),
                        detail: None,
                        remediation: Some("Install the plugin in plugins/ and approve it in Settings → Plugins & Pins.".into()),
                    });
                }
            } else {
                checks.push(DoctorCheck {
                    name: "Backend Plugin & Pins".into(),
                    status: if approved > 0 {
                        DoctorSeverity::Warn
                    } else {
                        DoctorSeverity::Fail
                    },
                    summary: format!(
                        "{approved}/{} plugins approved; no active backend configured",
                        plugins.len()
                    ),
                    detail: None,
                    remediation: Some(
                        "Select an approved backend plugin in Initial Setup or Settings.".into(),
                    ),
                });
            }
        }
        Err(e) => {
            checks.push(DoctorCheck {
                name: "Backend Plugin & Pins".into(),
                status: DoctorSeverity::Fail,
                summary: "Could not scan plugins/ directory".into(),
                detail: Some(e),
                remediation: Some("Verify plugins/ and plugins/pins.json permissions.".into()),
            });
        }
    }

    // 3. Desktop Auto-Start Policy
    if let Some(ref desk) = desktop_policy {
        let mode_label = match desk.verify {
            DesktopVerifyMode::Sha256 => "SHA-256 pin",
            DesktopVerifyMode::Authenticode => "Windows Authenticode signature",
        };
        let verify_one = |path: &Path, expected_sha: &str| -> Result<(), String> {
            match desk.verify {
                DesktopVerifyMode::Sha256 => {
                    let actual = executable_hash(path)
                        .map_err(|e| format!("could not hash {} ({e:?})", path.display()))?;
                    if actual == expected_sha {
                        Ok(())
                    } else {
                        Err(format!(
                            "{} changed on disk (expected {}…, found {}…)",
                            path.display(),
                            &expected_sha[..12.min(expected_sha.len())],
                            &actual[..12.min(actual.len())]
                        ))
                    }
                }
                DesktopVerifyMode::Authenticode => verify_authenticode(path).map_err(|e| {
                    format!(
                        "{} failed Windows Authenticode signature verification ({e:?})",
                        path.display()
                    )
                }),
            }
        };

        let mut errs = Vec::new();
        if let Err(e) = verify_one(&desk.image, &desk.sha256) {
            errs.push(e);
        }
        if let Some(ref close) = desk.close
            && let Err(e) = verify_one(&close.probe_image, &close.probe_sha256)
        {
            errs.push(e);
        }
        if errs.is_empty() {
            let probe_info = desk
                .close
                .as_ref()
                .map(|c| format!(" · probe: {}", c.probe_image.display()))
                .unwrap_or_default();
            checks.push(DoctorCheck {
                name: "Desktop Auto-Start Policy".into(),
                status: DoctorSeverity::Pass,
                summary: format!("Verified via {mode_label}"),
                detail: Some(format!("{}{probe_info}", desk.image.display())),
                remediation: None,
            });
        } else {
            let hint = match desk.verify {
                DesktopVerifyMode::Sha256 if modelrelay_core::supports_authenticode() => {
                    "If the backend app updated, open Settings → Backend & Desktop and click Auto-Detect (or switch verification to Windows Authenticode)."
                }
                DesktopVerifyMode::Sha256 => {
                    "If the backend app updated, open Settings → Backend & Desktop and click Auto-Detect to refresh the pinned SHA-256 hash."
                }
                DesktopVerifyMode::Authenticode if modelrelay_core::supports_authenticode() => {
                    "Ensure the executable exists at its canonical path and carries a valid trusted Windows Authenticode signature."
                }
                DesktopVerifyMode::Authenticode => {
                    "Windows Authenticode verification is only supported on Windows; switch verification to Strict SHA-256 Pin."
                }
            };
            checks.push(DoctorCheck {
                name: "Desktop Auto-Start Policy".into(),
                status: DoctorSeverity::Fail,
                summary: format!("Desktop binary verification failed ({mode_label})"),
                detail: Some(errs.join(" | ")),
                remediation: Some(hint.into()),
            });
        }
    } else {
        checks.push(DoctorCheck {
            name: "Desktop Auto-Start Policy".into(),
            status: DoctorSeverity::Pass,
            summary: "External backend mode (no managed desktop launch)".into(),
            detail: Some(
                "ModelRelay attaches to an already-running backend and leaves it open on stop."
                    .into(),
            ),
            remediation: None,
        });
    }

    // 4. Login Companion (D03)
    let auto_opts = autostart::Options {
        installation_dir: Some(install_dir.to_path_buf()),
        ..Default::default()
    };
    match autostart::prepare(autostart::Action::Status, &auto_opts) {
        Ok(st) => {
            let (severity, summary, remediation) = match st.preview.status {
                AutostartStatusKind::Installed => match st.preview.approval {
                    OsApprovalState::DisabledByOs => (
                        DoctorSeverity::Warn,
                        "Installed, but disabled in Windows Startup Apps".into(),
                        Some(
                            "Re-enable ModelRelay in Windows Settings → Apps → Startup if desired."
                                .into(),
                        ),
                    ),
                    _ => (
                        DoctorSeverity::Pass,
                        st.preview
                            .current_spec
                            .as_ref()
                            .map(|s| {
                                if s.start_relay {
                                    format!(
                                        "Enabled (tray + auto-start relay, delay {}s)",
                                        s.delay_secs
                                    )
                                } else {
                                    "Enabled (tray only)".into()
                                }
                            })
                            .unwrap_or_else(|| "Enabled".into()),
                        None,
                    ),
                },
                AutostartStatusKind::NotInstalled => (
                    DoctorSeverity::Pass,
                    "Not installed (manual launch)".into(),
                    None,
                ),
                AutostartStatusKind::ConflictExternal => (
                    DoctorSeverity::Warn,
                    "External startup entry conflict detected".into(),
                    Some("Inspect Settings → Backend & Desktop → Login Companion.".into()),
                ),
                AutostartStatusKind::RemovedExternally => (
                    DoctorSeverity::Warn,
                    "Startup entry was removed outside ModelRelay".into(),
                    Some(
                        "Clean up receipt via Settings → Backend & Desktop → Login Companion."
                            .into(),
                    ),
                ),
                AutostartStatusKind::UnsupportedPlatform => (
                    DoctorSeverity::Pass,
                    "Not supported on this OS".into(),
                    None,
                ),
            };
            checks.push(DoctorCheck {
                name: "Login Companion".into(),
                status: severity,
                summary,
                detail: st.preview.advisory,
                remediation,
            });
        }
        Err(e) => {
            checks.push(DoctorCheck {
                name: "Login Companion".into(),
                status: DoctorSeverity::Warn,
                summary: "Could not inspect login startup state".into(),
                detail: Some(e),
                remediation: None,
            });
        }
    }

    // 5. Run History & Core Verification
    let runs_dir = install_dir.join("runs");
    let unsealed_runs = count_unsealed_runs(&runs_dir);
    match &core_verify {
        Ok(()) => {
            let summary = if relay_running {
                "Offline preset, plugin pins, and desktop pins verified (relay active)".into()
            } else if unsealed_runs == 0 {
                "Run history clean; core preflight passed".into()
            } else {
                format!("{unsealed_runs} unsealed run folder(s) under runs/")
            };
            checks.push(DoctorCheck {
                name: "Run History & Core Preflight".into(),
                status: DoctorSeverity::Pass,
                summary,
                detail: if relay_running {
                    Some(
                        "Stop the relay to also verify full run-history sealing and port bind."
                            .into(),
                    )
                } else {
                    None
                },
                remediation: None,
            });
        }
        Err(err_msg) => {
            checks.push(DoctorCheck {
                name: "Run History & Core Preflight".into(),
                status: DoctorSeverity::Fail,
                summary: err_msg.clone(),
                detail: (unsealed_runs > 0).then(|| {
                    format!("Detected {unsealed_runs} unsealed run folder(s) under runs/.")
                }),
                remediation: Some(
                    "Ensure no interrupted run or foreign process blocks startup, then inspect Diagnostics → Operator Logs."
                        .into(),
                ),
            });
        }
    }

    // 6. Loopback Listener Port
    if relay_running {
        checks.push(DoctorCheck {
            name: "Loopback Listener".into(),
            status: DoctorSeverity::Pass,
            summary: format!("Relay is actively serving on 127.0.0.1:{port}"),
            detail: None,
            remediation: None,
        });
    } else if backend_endpoint_port == Some(port) {
        checks.push(DoctorCheck {
            name: "Loopback Listener".into(),
            status: DoctorSeverity::Fail,
            summary: format!("Listener port {port} collides with configured backend port"),
            detail: None,
            remediation: Some(
                "Choose a different listener port in Settings → Backend & Desktop.".into(),
            ),
        });
    } else {
        match TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port)) {
            Ok(_) => checks.push(DoctorCheck {
                name: "Loopback Listener".into(),
                status: DoctorSeverity::Pass,
                summary: format!("127.0.0.1:{port} is free and ready to bind"),
                detail: None,
                remediation: None,
            }),
            Err(e) => checks.push(DoctorCheck {
                name: "Loopback Listener".into(),
                status: DoctorSeverity::Fail,
                summary: format!("127.0.0.1:{port} is currently in use"),
                detail: Some(e.to_string()),
                remediation: Some(format!(
                    "Stop the process using port {port} or pick another port."
                )),
            }),
        }
    }

    // 7. Release & Update State (strictly offline, read-only)
    match crate::update::status(install_dir) {
        Ok(up) => {
            if let Some(ref lock) = up.pending_lock {
                checks.push(DoctorCheck {
                    name: "Updates".into(),
                    status: DoctorSeverity::Warn,
                    summary: format!(
                        "Pending update lock present (tx-{}, target {})",
                        lock.transaction, lock.target_version
                    ),
                    detail: lock.error.clone(),
                    remediation: Some(
                        "Inspect update-state/pending.json and update-state/backups/ before applying another update."
                            .into(),
                    ),
                });
            } else {
                let mode = if up.policy.auto_check {
                    format!(
                        "{}, auto-check every {}h",
                        up.policy.channel.as_str(),
                        up.policy.check_interval_hours
                    )
                } else {
                    format!("{}, manual check", up.policy.channel.as_str())
                };
                let receipt_str = if up.managed_receipt {
                    format!("receipt tx-{}", up.transaction)
                } else {
                    "unadopted install".to_owned()
                };
                let rb_str = up
                    .rollback_target_version
                    .as_deref()
                    .map(|v| format!(" · rollback to {v} available"))
                    .unwrap_or_default();
                checks.push(DoctorCheck {
                    name: "Updates".into(),
                    status: DoctorSeverity::Pass,
                    summary: format!(
                        "v{} ({mode}) · {receipt_str}{rb_str}",
                        up.current_build_version
                    ),
                    detail: None,
                    remediation: None,
                });
            }
        }
        Err(e) => {
            checks.push(DoctorCheck {
                name: "Updates".into(),
                status: DoctorSeverity::Warn,
                summary: "Could not inspect update-state/".into(),
                detail: Some(e),
                remediation: None,
            });
        }
    }

    let fail_count = checks
        .iter()
        .filter(|c| c.status == DoctorSeverity::Fail)
        .count();
    let warn_count = checks
        .iter()
        .filter(|c| c.status == DoctorSeverity::Warn)
        .count();
    let overall_ok = fail_count == 0 && core_verify.is_ok();
    let headline = if overall_ok && warn_count == 0 {
        format!("All {} health checks passed for port {port}.", checks.len())
    } else if overall_ok {
        format!(
            "Passed with {warn_count} warning{} for port {port}.",
            if warn_count == 1 { "" } else { "s" }
        )
    } else {
        format!(
            "{fail_count} check{} failed for port {port}.",
            if fail_count == 1 { "" } else { "s" }
        )
    };

    DoctorReport {
        overall_ok,
        port,
        relay_running,
        headline,
        checks,
    }
}

fn count_unsealed_runs(runs_dir: &Path) -> usize {
    let Ok(entries) = fs::read_dir(runs_dir) else {
        return 0;
    };
    let mut count = 0;
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_dir() {
            continue;
        }
        let q = p.join(".modelrelay").join("qualification-v1");
        if !q.is_dir() {
            continue;
        }
        let sealed = [
            "completed.sha256",
            "preflight-failed.sha256",
            "recovered.sha256",
        ]
        .iter()
        .any(|name| q.join(name).is_file());
        if !sealed {
            count += 1;
        }
    }
    count
}
