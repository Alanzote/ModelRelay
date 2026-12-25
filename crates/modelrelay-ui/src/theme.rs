//! Neutral slate light/dark `egui::Visuals` theme and semantic status palette.
use crate::prefs::ThemePreference;
use egui::{Color32, CornerRadius, Stroke, Visuals};
use modelrelay_tray_platform::TrayIconState;

pub struct Palette {
    pub bg_card: Color32,
    pub border: Color32,
    pub text_muted: Color32,
    pub running: Color32,
    pub busy: Color32,
    pub pending: Color32,
    pub error: Color32,
    pub stopped: Color32,
}

pub fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            bg_card: Color32::from_rgb(28, 33, 41),
            border: Color32::from_rgb(50, 58, 70),
            text_muted: Color32::from_rgb(154, 165, 180),
            running: Color32::from_rgb(56, 198, 134),
            busy: Color32::from_rgb(56, 189, 248),
            pending: Color32::from_rgb(245, 178, 56),
            error: Color32::from_rgb(244, 96, 108),
            stopped: Color32::from_rgb(142, 152, 166),
        }
    } else {
        Palette {
            bg_card: Color32::from_rgb(244, 246, 250),
            border: Color32::from_rgb(212, 219, 229),
            text_muted: Color32::from_rgb(92, 104, 120),
            running: Color32::from_rgb(20, 140, 86),
            busy: Color32::from_rgb(14, 124, 184),
            pending: Color32::from_rgb(194, 120, 10),
            error: Color32::from_rgb(204, 44, 58),
            stopped: Color32::from_rgb(106, 116, 130),
        }
    }
}

pub fn state_color(state: TrayIconState, dark: bool) -> Color32 {
    let p = palette(dark);
    match state {
        TrayIconState::Running => p.running,
        TrayIconState::Busy => p.busy,
        TrayIconState::Pending => p.pending,
        TrayIconState::Error => p.error,
        TrayIconState::Stopped => p.stopped,
    }
}

pub fn resolve_dark_mode(pref: ThemePreference, os_dark: bool) -> bool {
    match pref {
        ThemePreference::System => os_dark,
        ThemePreference::Dark => true,
        ThemePreference::Light => false,
    }
}

pub fn apply_theme(ctx: &egui::Context, pref: ThemePreference, os_dark: bool) -> bool {
    let dark = resolve_dark_mode(pref, os_dark);
    let mut visuals = if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    let p = palette(dark);
    if dark {
        visuals.panel_fill = Color32::from_rgb(19, 23, 29);
        visuals.window_fill = Color32::from_rgb(22, 27, 34);
        visuals.extreme_bg_color = Color32::from_rgb(14, 17, 22);
    } else {
        visuals.panel_fill = Color32::from_rgb(250, 251, 253);
        visuals.window_fill = Color32::from_rgb(255, 255, 255);
        visuals.extreme_bg_color = Color32::from_rgb(236, 240, 246);
    }
    visuals.window_corner_radius = CornerRadius::same(8);
    visuals.window_stroke = Stroke::new(1.0, p.border);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    ctx.set_visuals(visuals);
    dark
}
