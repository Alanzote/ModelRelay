//! Cross-platform OS-agnostic traits for the ModelRelay tray and desktop companion.
//!
//! Platform crates (such as `modelrelay-tray-windows`) implement these traits so
//! `modelrelay-ui` remains 100% pure cross-platform Rust with zero direct OS calls.
use modelrelay_core::Result;
use std::{path::PathBuf, sync::mpsc::Receiver};

/// Five verified tray icon states matching resource IDs 1..=5 in `application.rc` + `tray.rc`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub enum TrayIconState {
    Running = 1,
    Busy = 2,
    Pending = 3,
    Error = 4,
    Stopped = 5,
}

/// Physical pixel rectangle for a tray icon or click point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnchorRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Physical pixel work area of the monitor containing the tray anchor, plus DPI scale factor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MonitorWorkArea {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub scale_factor: f32,
}

impl Default for MonitorWorkArea {
    fn default() -> Self {
        Self {
            left: 0.0,
            top: 0.0,
            right: 1920.0,
            bottom: 1040.0,
            scale_factor: 1.0,
        }
    }
}

/// Anchor geometry delivered alongside tray click events.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrayAnchor {
    pub rect: AnchorRect,
    pub work_area: MonitorWorkArea,
}

/// Events emitted asynchronously from the platform tray message loop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TrayEvent {
    LeftClick(TrayAnchor),
    RightClick(TrayAnchor),
    DoubleClick,
    TaskbarRestored,
    FocusMainWindow,
    QuitRequested,
}

/// Compute top-left logical coordinates for a borderless tray popover adjacent to `anchor`,
/// clamped strictly within the monitor's logical work area across bottom, top, left, and right
/// taskbar edges and arbitrary DPI scale factors.
pub fn compute_popover_pos(anchor: TrayAnchor, popover_logical_size: [f32; 2]) -> [f32; 2] {
    let scale = if anchor.work_area.scale_factor.is_finite() && anchor.work_area.scale_factor > 0.25
    {
        anchor.work_area.scale_factor
    } else {
        1.0
    };
    let wa_left = anchor.work_area.left / scale;
    let wa_top = anchor.work_area.top / scale;
    let wa_right = anchor.work_area.right / scale;
    let wa_bottom = anchor.work_area.bottom / scale;
    let ax = anchor.rect.x / scale;
    let ay = anchor.rect.y / scale;
    let aw = (anchor.rect.width / scale).max(1.0);
    let ah = (anchor.rect.height / scale).max(1.0);

    let [pw, ph] = popover_logical_size;
    let margin = 8.0_f32;

    // Decide edge by comparing anchor center against work area bounds.
    let acx = ax + aw * 0.5;
    let acy = ay + ah * 0.5;

    let (raw_x, raw_y) = if acy >= wa_bottom - 4.0 {
        // Bottom taskbar (most common): center horizontally on icon, sit above work area bottom.
        (acx - pw * 0.5, wa_bottom - ph - margin)
    } else if acy <= wa_top + 4.0 {
        // Top taskbar: center horizontally on icon, sit below work area top.
        (acx - pw * 0.5, wa_top + margin)
    } else if acx <= wa_left + 4.0 {
        // Left taskbar: sit to the right of work area left, vertically near icon.
        (wa_left + margin, acy - ph * 0.5)
    } else if acx >= wa_right - 4.0 {
        // Right taskbar: sit to the left of work area right, vertically near icon.
        (wa_right - pw - margin, acy - ph * 0.5)
    } else {
        // Hidden tray flyout or floating cursor inside work area: prefer above-left of click.
        let y = if ay - ph - margin >= wa_top + margin {
            ay - ph - margin
        } else {
            ay + ah + margin
        };
        (acx - pw * 0.5, y)
    };

    let max_x = (wa_right - pw - margin).max(wa_left + margin);
    let max_y = (wa_bottom - ph - margin).max(wa_top + margin);
    [
        raw_x.clamp(wa_left + margin, max_x),
        raw_y.clamp(wa_top + margin, max_y),
    ]
}

/// Platform tray icon host.
pub trait PlatformTray {
    fn set_state(&self, icon: TrayIconState, tooltip: &str) -> Result<()>;
    fn events(&self) -> &Receiver<TrayEvent>;
    fn shutdown(self);
}

/// Result of attempting to claim single-instance ownership.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SingleInstanceOutcome {
    Acquired,
    FocusedExisting,
}

/// Single-instance mutex and wake-existing contract.
pub trait SingleInstance {
    type Guard;
    fn acquire_or_focus_existing() -> Result<(SingleInstanceOutcome, Option<Self::Guard>)>;
}

/// Result of ensuring the tray companion runs outside a transient launcher job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndependentHostOutcome {
    AlreadyIndependent,
    RelaunchedIndependent,
}

/// Verifies (or cleanly detaches) the tray companion outside a transient launcher job.
pub trait HostLifetime {
    fn verify_independent_host() -> Result<()>;

    fn ensure_independent_host(relaunch_args: &str) -> Result<IndependentHostOutcome> {
        let _ = relaunch_args;
        Self::verify_independent_host().map(|()| IndependentHostOutcome::AlreadyIndependent)
    }
}

/// Queries the current OS dark/light UI theme preference.
pub trait OsTheme {
    fn is_dark_mode() -> bool;
}

/// Cross-platform folder/file chooser abstraction (backed by `rfd` or test mocks).
pub trait FilePicker: Send + Sync {
    fn pick_folder(&self, title: &str) -> Option<PathBuf>;
    fn pick_file(&self, title: &str, filter_name: &str, extensions: &[&str]) -> Option<PathBuf>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popover_positioning_handles_all_taskbar_edges_and_dpi() {
        let size = [312.0, 420.0];
        // 150% DPI bottom taskbar (physical 2880x1620, work area bottom 1560).
        let bottom = TrayAnchor {
            rect: AnchorRect {
                x: 2760.0,
                y: 1566.0,
                width: 36.0,
                height: 48.0,
            },
            work_area: MonitorWorkArea {
                left: 0.0,
                top: 0.0,
                right: 2880.0,
                bottom: 1560.0,
                scale_factor: 1.5,
            },
        };
        let [bx, by] = compute_popover_pos(bottom, size);
        // Logical work area is 1920x1040 -> clamped right edge = 1920 - 312 - 8 = 1600.
        assert!((bx - 1600.0).abs() < 0.01, "bx={bx}");
        assert!((by - (1040.0 - 420.0 - 8.0)).abs() < 0.01, "by={by}");

        // Top taskbar at 100% DPI.
        let top = TrayAnchor {
            rect: AnchorRect {
                x: 1700.0,
                y: 4.0,
                width: 24.0,
                height: 32.0,
            },
            work_area: MonitorWorkArea {
                left: 0.0,
                top: 40.0,
                right: 1920.0,
                bottom: 1080.0,
                scale_factor: 1.0,
            },
        };
        let [tx, ty] = compute_popover_pos(top, size);
        assert!(tx >= 8.0 && tx + size[0] <= 1912.0);
        assert!((ty - 48.0).abs() < 0.01, "ty={ty}");

        // Left taskbar at 100% DPI.
        let left = TrayAnchor {
            rect: AnchorRect {
                x: 8.0,
                y: 900.0,
                width: 32.0,
                height: 24.0,
            },
            work_area: MonitorWorkArea {
                left: 60.0,
                top: 0.0,
                right: 1920.0,
                bottom: 1080.0,
                scale_factor: 1.0,
            },
        };
        let [lx, ly] = compute_popover_pos(left, size);
        assert!((lx - 68.0).abs() < 0.01, "lx={lx}");
        assert!(ly >= 8.0 && ly + size[1] <= 1072.0);

        // Right taskbar at 100% DPI.
        let right = TrayAnchor {
            rect: AnchorRect {
                x: 1870.0,
                y: 900.0,
                width: 32.0,
                height: 24.0,
            },
            work_area: MonitorWorkArea {
                left: 0.0,
                top: 0.0,
                right: 1860.0,
                bottom: 1080.0,
                scale_factor: 1.0,
            },
        };
        let [rx, ry] = compute_popover_pos(right, size);
        assert!((rx - (1860.0 - 312.0 - 8.0)).abs() < 0.01, "rx={rx}");
        assert!(ry >= 8.0 && ry + size[1] <= 1072.0);
    }
}
