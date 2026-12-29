//! Terminal OLED dark and matched crisp light `egui::Visuals` theme, typography, and semantic palette.
use crate::prefs::ThemePreference;
use egui::{Color32, CornerRadius, FontId, Margin, Stroke, TextStyle, Visuals, epaint::Shadow};
use modelrelay_tray_platform::TrayIconState;

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark: bool,
    pub bg_canvas: Color32,
    pub bg_chrome: Color32,
    pub bg_rail: Color32,
    pub bg_card: Color32,
    pub bg_inset: Color32,
    pub bg_button: Color32,
    pub bg_button_hover: Color32,
    pub bg_button_active: Color32,
    pub bg_stripe: Color32,
    pub border: Color32,
    pub border_soft: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub accent_border: Color32,
    pub running: Color32,
    pub busy: Color32,
    pub pending: Color32,
    pub error: Color32,
    pub stopped: Color32,
}

impl Palette {
    pub fn tint(&self, color: Color32, alpha: u8) -> Color32 {
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
    }
}

pub fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            dark: true,
            bg_canvas: Color32::from_rgb(0, 0, 0),
            bg_chrome: Color32::from_rgb(6, 6, 9),
            bg_rail: Color32::from_rgb(4, 4, 6),
            bg_card: Color32::from_rgb(11, 11, 15),
            bg_inset: Color32::from_rgb(4, 4, 7),
            bg_button: Color32::from_rgb(14, 14, 20),
            bg_button_hover: Color32::from_rgb(23, 23, 33),
            bg_button_active: Color32::from_rgb(30, 30, 44),
            bg_stripe: Color32::from_rgb(16, 16, 23),
            border: Color32::from_rgb(36, 36, 46),
            border_soft: Color32::from_rgb(26, 26, 36),
            text_primary: Color32::from_rgb(246, 246, 250),
            text_secondary: Color32::from_rgb(198, 198, 214),
            text_muted: Color32::from_rgb(138, 138, 158),
            accent: Color32::from_rgb(34, 211, 238),
            accent_soft: Color32::from_rgba_unmultiplied(34, 211, 238, 30),
            accent_border: Color32::from_rgba_unmultiplied(34, 211, 238, 118),
            running: Color32::from_rgb(34, 197, 94),
            busy: Color32::from_rgb(34, 211, 238),
            pending: Color32::from_rgb(245, 178, 56),
            error: Color32::from_rgb(244, 63, 94),
            stopped: Color32::from_rgb(130, 130, 150),
        }
    } else {
        Palette {
            dark: false,
            bg_canvas: Color32::from_rgb(246, 247, 250),
            bg_chrome: Color32::from_rgb(255, 255, 255),
            bg_rail: Color32::from_rgb(239, 242, 247),
            bg_card: Color32::from_rgb(255, 255, 255),
            bg_inset: Color32::from_rgb(244, 246, 250),
            bg_button: Color32::from_rgb(243, 245, 249),
            bg_button_hover: Color32::from_rgb(230, 235, 244),
            bg_button_active: Color32::from_rgb(218, 226, 238),
            bg_stripe: Color32::from_rgb(245, 247, 251),
            border: Color32::from_rgb(210, 218, 230),
            border_soft: Color32::from_rgb(227, 232, 240),
            text_primary: Color32::from_rgb(18, 22, 30),
            text_secondary: Color32::from_rgb(56, 65, 80),
            text_muted: Color32::from_rgb(100, 112, 130),
            accent: Color32::from_rgb(2, 132, 199),
            accent_soft: Color32::from_rgba_unmultiplied(2, 132, 199, 26),
            accent_border: Color32::from_rgba_unmultiplied(2, 132, 199, 108),
            running: Color32::from_rgb(21, 128, 61),
            busy: Color32::from_rgb(2, 132, 199),
            pending: Color32::from_rgb(180, 83, 9),
            error: Color32::from_rgb(190, 18, 60),
            stopped: Color32::from_rgb(100, 116, 139),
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

/// Optionally register native Windows UI/monospace fonts with clean fallback to `egui`'s bundled fonts.
pub fn install_fonts(ctx: &egui::Context) {
    #[cfg(windows)]
    {
        use egui::{FontData, FontDefinitions, FontFamily};
        use std::{env, fs, path::PathBuf, sync::Arc};

        let windir = env::var_os("SystemRoot")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        let fonts_dir = windir.join("Fonts");
        let mut defs = FontDefinitions::default();
        let mut loaded_any = false;

        if let Ok(bytes) = fs::read(fonts_dir.join("segoeui.ttf"))
            && bytes.len() <= 8 * 1024 * 1024
        {
            defs.font_data
                .insert("win_segoe_ui".into(), Arc::new(FontData::from_owned(bytes)));
            defs.families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "win_segoe_ui".into());
            loaded_any = true;
        }
        if let Ok(bytes) = fs::read(fonts_dir.join("consola.ttf"))
            && bytes.len() <= 8 * 1024 * 1024
        {
            defs.font_data
                .insert("win_consolas".into(), Arc::new(FontData::from_owned(bytes)));
            defs.families
                .entry(FontFamily::Monospace)
                .or_default()
                .insert(0, "win_consolas".into());
            loaded_any = true;
        }

        if loaded_any {
            ctx.set_fonts(defs);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = ctx;
    }
}

pub fn apply_theme(ctx: &egui::Context, pref: ThemePreference, os_dark: bool) -> bool {
    let dark = resolve_dark_mode(pref, os_dark);
    let p = palette(dark);
    let mut visuals = if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.panel_fill = p.bg_canvas;
    visuals.window_fill = p.bg_card;
    visuals.extreme_bg_color = p.bg_inset;
    visuals.faint_bg_color = p.bg_stripe;
    visuals.code_bg_color = p.bg_inset;
    visuals.override_text_color = Some(p.text_primary);
    visuals.hyperlink_color = p.accent;
    visuals.warn_fg_color = p.pending;
    visuals.error_fg_color = p.error;
    visuals.interact_cursor = Some(egui::CursorIcon::PointingHand);

    visuals.selection.bg_fill = p.accent_soft;
    visuals.selection.stroke = Stroke::new(1.0_f32, p.accent_border);

    let r = CornerRadius::same(4);
    visuals.window_corner_radius = CornerRadius::same(6);
    visuals.menu_corner_radius = r;
    visuals.window_stroke = Stroke::new(1.0_f32, p.border);
    visuals.window_shadow = Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: if dark {
            Color32::from_black_alpha(170)
        } else {
            Color32::from_black_alpha(36)
        },
    };
    visuals.popup_shadow = visuals.window_shadow;

    // Non-interactive surfaces (labels, separators, frames)
    visuals.widgets.noninteractive.bg_fill = p.bg_card;
    visuals.widgets.noninteractive.weak_bg_fill = p.bg_inset;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_secondary);
    visuals.widgets.noninteractive.corner_radius = r;

    // Inactive buttons / inputs / comboboxes
    visuals.widgets.inactive.bg_fill = p.bg_button;
    visuals.widgets.inactive.weak_bg_fill = p.bg_button;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.inactive.corner_radius = r;

    // Hovered controls
    visuals.widgets.hovered.bg_fill = p.bg_button_hover;
    visuals.widgets.hovered.weak_bg_fill = p.bg_button_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.accent_border);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.hovered.corner_radius = r;
    visuals.widgets.hovered.expansion = 0.0;

    // Active / pressed controls
    visuals.widgets.active.bg_fill = p.bg_button_active;
    visuals.widgets.active.weak_bg_fill = p.bg_button_active;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.active.corner_radius = r;
    visuals.widgets.active.expansion = 0.0;

    // Open dropdown / combo menus
    visuals.widgets.open.bg_fill = p.bg_button_hover;
    visuals.widgets.open.weak_bg_fill = p.bg_button_hover;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, p.accent_border);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.open.corner_radius = r;

    ctx.set_visuals(visuals);

    ctx.style_mut(|style| {
        style
            .text_styles
            .insert(TextStyle::Heading, FontId::proportional(18.0));
        style
            .text_styles
            .insert(TextStyle::Body, FontId::proportional(13.5));
        style
            .text_styles
            .insert(TextStyle::Button, FontId::proportional(12.5));
        style
            .text_styles
            .insert(TextStyle::Small, FontId::proportional(11.5));
        style
            .text_styles
            .insert(TextStyle::Monospace, FontId::monospace(12.5));
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.spacing.window_margin = Margin::same(12);
        style.spacing.interact_size.y = 26.0;
        style.spacing.scroll = egui::style::ScrollStyle::solid();
        style.spacing.scroll.bar_width = 7.0;
        style.spacing.scroll.bar_inner_margin = 8.0;
        style.spacing.scroll.bar_outer_margin = 4.0;
    });

    dark
}
