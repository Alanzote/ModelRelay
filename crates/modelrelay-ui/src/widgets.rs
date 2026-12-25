//! Shared Terminal OLED UI components: icon buttons, labeled action buttons,
//! bordered status pills, underline tabs, collapsible side-rail items, cards, and KPI tiles.
use crate::{
    icons::{self, Icon},
    theme::Palette,
};
use egui::{
    Align2, Color32, CornerRadius, FontId, Frame, Margin, Rect, Response, RichText, Sense, Stroke,
    StrokeKind, Ui, Vec2, pos2, vec2,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonTone {
    Default,
    Primary,
    Danger,
    Subtle,
}

/// Square icon-only utility button with hover tooltip.
pub fn icon_button(
    ui: &mut Ui,
    icon: Icon,
    tooltip: &str,
    enabled: bool,
    size: f32,
    pal: &Palette,
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), sense);
    if ui.is_rect_visible(rect) {
        let hovered = enabled && resp.hovered();
        let active = enabled && resp.is_pointer_button_down_on();
        let bg = if active {
            pal.bg_button_active
        } else if hovered {
            pal.bg_button_hover
        } else {
            pal.bg_button
        };
        let border = if active {
            pal.accent
        } else if hovered {
            pal.accent_border
        } else {
            pal.border
        };
        let fg = if !enabled {
            pal.tint(pal.text_muted, 110)
        } else if hovered || active {
            pal.text_primary
        } else {
            pal.text_secondary
        };
        ui.painter().rect(
            rect,
            CornerRadius::same(4),
            bg,
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );
        let icon_rect =
            Rect::from_center_size(rect.center(), Vec2::splat((size * 0.52).clamp(12.0, 16.0)));
        icons::paint(ui.painter(), icon_rect, icon, fg);
    }
    let resp = if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    };
    resp.on_hover_text(tooltip)
}

/// Crisp icon + label button used for primary/secondary actions in the main window and popover.
pub fn action_button(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    tone: ButtonTone,
    enabled: bool,
    pal: &Palette,
) -> Response {
    action_button_sized(ui, icon, label, tone, enabled, None, 28.0, pal)
}

#[allow(clippy::too_many_arguments)]
pub fn action_button_sized(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    tone: ButtonTone,
    enabled: bool,
    min_width: Option<f32>,
    height: f32,
    pal: &Palette,
) -> Response {
    let font = FontId::proportional(if height <= 26.0 { 12.0 } else { 12.5 });
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, pal.text_primary);
    let icon_sz = if height <= 26.0 { 13.0 } else { 14.0 };
    let pad_x = 10.0;
    let gap = 6.0;
    let natural_w = pad_x * 2.0 + icon_sz + gap + galley.size().x;
    let width = min_width.map_or(natural_w, |m| m.max(natural_w));
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(width, height), sense);
    if ui.is_rect_visible(rect) {
        let hovered = enabled && resp.hovered();
        let active = enabled && resp.is_pointer_button_down_on();
        let (bg, border, fg) = match tone {
            ButtonTone::Primary => {
                let bg = if !enabled {
                    pal.bg_button
                } else if active {
                    pal.tint(pal.accent, 52)
                } else if hovered {
                    pal.tint(pal.accent, 40)
                } else {
                    pal.accent_soft
                };
                let bd = if !enabled {
                    pal.border
                } else {
                    pal.accent_border
                };
                let fg = if !enabled {
                    pal.tint(pal.text_muted, 115)
                } else {
                    pal.accent
                };
                (bg, bd, fg)
            }
            ButtonTone::Danger => {
                let bg = if !enabled {
                    pal.bg_button
                } else if active {
                    pal.tint(pal.error, 48)
                } else if hovered {
                    pal.tint(pal.error, 34)
                } else {
                    pal.tint(pal.error, 20)
                };
                let bd = if !enabled {
                    pal.border
                } else {
                    pal.tint(pal.error, 110)
                };
                let fg = if !enabled {
                    pal.tint(pal.text_muted, 115)
                } else {
                    pal.error
                };
                (bg, bd, fg)
            }
            ButtonTone::Subtle => {
                let bg = if active {
                    pal.bg_button_active
                } else if hovered {
                    pal.bg_button_hover
                } else {
                    Color32::TRANSPARENT
                };
                let bd = if hovered || active {
                    pal.border
                } else {
                    Color32::TRANSPARENT
                };
                let fg = if !enabled {
                    pal.tint(pal.text_muted, 115)
                } else if hovered || active {
                    pal.text_primary
                } else {
                    pal.text_muted
                };
                (bg, bd, fg)
            }
            ButtonTone::Default => {
                let bg = if !enabled {
                    pal.bg_inset
                } else if active {
                    pal.bg_button_active
                } else if hovered {
                    pal.bg_button_hover
                } else {
                    pal.bg_button
                };
                let bd = if !enabled {
                    pal.border_soft
                } else if hovered || active {
                    pal.accent_border
                } else {
                    pal.border
                };
                let fg = if !enabled {
                    pal.tint(pal.text_muted, 115)
                } else {
                    pal.text_primary
                };
                (bg, bd, fg)
            }
        };

        ui.painter().rect(
            rect,
            CornerRadius::same(4),
            bg,
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );

        let content_w = icon_sz + gap + galley.size().x;
        let start_x = rect.center().x - content_w * 0.5;
        let icon_rect = Rect::from_center_size(
            pos2(start_x + icon_sz * 0.5, rect.center().y),
            Vec2::splat(icon_sz),
        );
        icons::paint(ui.painter(), icon_rect, icon, fg);
        let text_galley = ui.painter().layout_no_wrap(
            label.to_owned(),
            FontId::proportional(if height <= 26.0 { 12.0 } else { 12.5 }),
            fg,
        );
        ui.painter().galley(
            pos2(
                start_x + icon_sz + gap,
                rect.center().y - text_galley.size().y * 0.5,
            ),
            text_galley,
            fg,
        );
    }
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Bordered translucent semantic badge pill with optional status dot.
pub fn status_pill(ui: &mut Ui, label: &str, color: Color32, with_dot: bool, pal: &Palette) {
    let font = FontId::proportional(11.5);
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, color);
    let dot_space = if with_dot { 11.0 } else { 0.0 };
    let size = vec2(galley.size().x + dot_space + 16.0, 22.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    if ui.is_rect_visible(rect) {
        let fill = pal.tint(color, if pal.dark { 28 } else { 22 });
        let stroke = pal.tint(color, if pal.dark { 96 } else { 110 });
        ui.painter().rect(
            rect,
            CornerRadius::same(3),
            fill,
            Stroke::new(1.0, stroke),
            StrokeKind::Inside,
        );
        let mut x = rect.left() + 8.0;
        if with_dot {
            ui.painter()
                .circle_filled(pos2(x + 3.0, rect.center().y), 3.0, color);
            x += 11.0;
        }
        ui.painter().galley(
            pos2(x, rect.center().y - galley.size().y * 0.5),
            galley,
            color,
        );
    }
}

/// Full-bleed side navigation rail item with a flush 3px left cyan indicator bar when active.
pub fn nav_rail_item(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    badge: Option<&str>,
    selected: bool,
    collapsed: bool,
    pal: &Palette,
) -> Response {
    let width = ui.available_width();
    let height = 34.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    if ui.is_rect_visible(rect) {
        let hovered = resp.hovered();
        let bg = if selected {
            pal.accent_soft
        } else if hovered {
            pal.bg_button
        } else {
            Color32::TRANSPARENT
        };
        if bg != Color32::TRANSPARENT {
            ui.painter().rect_filled(rect, CornerRadius::ZERO, bg);
        }
        if selected {
            let bar = Rect::from_min_max(rect.left_top(), pos2(rect.left() + 3.0, rect.bottom()));
            ui.painter()
                .rect_filled(bar, CornerRadius::ZERO, pal.accent);
        }
        let icon_color = if selected {
            pal.accent
        } else if hovered {
            pal.text_primary
        } else {
            pal.text_muted
        };
        let text_color = if selected || hovered {
            pal.text_primary
        } else {
            pal.text_secondary
        };

        if collapsed {
            let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(16.0));
            icons::paint(ui.painter(), icon_rect, icon, icon_color);
            if badge.is_some() {
                ui.painter().circle_filled(
                    pos2(rect.right() - 12.0, rect.top() + 9.0),
                    3.0,
                    pal.accent,
                );
            }
        } else {
            let icon_rect = Rect::from_center_size(
                pos2(rect.left() + 21.0, rect.center().y),
                Vec2::splat(15.0),
            );
            icons::paint(ui.painter(), icon_rect, icon, icon_color);
            let galley = ui.painter().layout_no_wrap(
                label.to_owned(),
                FontId::proportional(13.0),
                text_color,
            );
            ui.painter().galley(
                pos2(rect.left() + 36.0, rect.center().y - galley.size().y * 0.5),
                galley,
                text_color,
            );
            if let Some(b) = badge {
                let b_galley = ui.painter().layout_no_wrap(
                    b.to_owned(),
                    FontId::proportional(10.5),
                    pal.accent,
                );
                let bw = b_galley.size().x + 10.0;
                let bh = 18.0;
                let brect = Rect::from_center_size(
                    pos2(rect.right() - 10.0 - bw * 0.5, rect.center().y),
                    vec2(bw, bh),
                );
                ui.painter().rect(
                    brect,
                    CornerRadius::same(3),
                    pal.accent_soft,
                    Stroke::new(1.0, pal.accent_border),
                    StrokeKind::Inside,
                );
                ui.painter().galley(
                    pos2(
                        brect.center().x - b_galley.size().x * 0.5,
                        brect.center().y - b_galley.size().y * 0.5,
                    ),
                    b_galley,
                    pal.accent,
                );
            }
        }
    }
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if collapsed {
        let tip = match badge {
            Some(b) => format!("{label} ({b})"),
            None => label.to_owned(),
        };
        resp.on_hover_text(tip)
    } else {
        resp
    }
}

/// Horizontal underline sub-tab with vector icon and 2px cyan bottom indicator.
pub fn underline_tab(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    selected: bool,
    pal: &Palette,
) -> Response {
    let font = FontId::proportional(12.5);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), pal.text_primary);
    let icon_sz = 13.5;
    let width = 10.0 + icon_sz + 6.0 + galley.size().x + 10.0;
    let height = 30.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    if ui.is_rect_visible(rect) {
        let hovered = resp.hovered();
        let icon_color = if selected {
            pal.accent
        } else if hovered {
            pal.text_primary
        } else {
            pal.text_muted
        };
        let text_color = if selected || hovered {
            pal.text_primary
        } else {
            pal.text_muted
        };
        let icon_rect = Rect::from_center_size(
            pos2(rect.left() + 10.0 + icon_sz * 0.5, rect.center().y - 1.0),
            Vec2::splat(icon_sz),
        );
        icons::paint(ui.painter(), icon_rect, icon, icon_color);
        let text_galley = ui
            .painter()
            .layout_no_wrap(label.to_owned(), font, text_color);
        ui.painter().galley(
            pos2(
                rect.left() + 10.0 + icon_sz + 6.0,
                rect.center().y - 1.0 - text_galley.size().y * 0.5,
            ),
            text_galley,
            text_color,
        );
        if selected {
            let bar =
                Rect::from_min_max(pos2(rect.left(), rect.bottom() - 2.0), rect.right_bottom());
            ui.painter()
                .rect_filled(bar, CornerRadius::ZERO, pal.accent);
        } else if hovered {
            let bar =
                Rect::from_min_max(pos2(rect.left(), rect.bottom() - 1.0), rect.right_bottom());
            ui.painter()
                .rect_filled(bar, CornerRadius::ZERO, pal.border);
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Terminal OLED surface card with crisp 1px border and generous desktop padding.
pub fn card(ui: &mut Ui, pal: &Palette, add_contents: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(pal.bg_card)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui);
        });
}

/// Compact recessed KPI metric tile with uppercase label and monospace value.
pub fn kpi_tile(ui: &mut Ui, label: &str, value: &str, value_color: Color32, pal: &Palette) {
    Frame::new()
        .fill(pal.bg_inset)
        .stroke(Stroke::new(1.0, pal.border_soft))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(label.to_ascii_uppercase())
                    .color(pal.text_muted)
                    .size(10.5),
            );
            ui.add_space(2.0);
            ui.label(
                RichText::new(value)
                    .monospace()
                    .strong()
                    .color(value_color)
                    .size(15.0),
            );
        });
}

/// Popover full-width navigation row with icon, label, optional badge, and chevron.
pub fn popover_nav_row(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    badge: Option<&str>,
    pal: &Palette,
) -> Response {
    let width = ui.available_width();
    let height = 26.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    if ui.is_rect_visible(rect) {
        if resp.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(4), pal.bg_button_hover);
        }
        let icon_color = if resp.hovered() {
            pal.accent
        } else {
            pal.text_muted
        };
        let text_color = if resp.hovered() {
            pal.text_primary
        } else {
            pal.text_secondary
        };
        let icon_rect =
            Rect::from_center_size(pos2(rect.left() + 14.0, rect.center().y), Vec2::splat(13.5));
        icons::paint(ui.painter(), icon_rect, icon, icon_color);
        let galley =
            ui.painter()
                .layout_no_wrap(label.to_owned(), FontId::proportional(12.5), text_color);
        ui.painter().galley(
            pos2(rect.left() + 28.0, rect.center().y - galley.size().y * 0.5),
            galley,
            text_color,
        );
        let chev_rect = Rect::from_center_size(
            pos2(rect.right() - 10.0, rect.center().y),
            Vec2::splat(11.0),
        );
        icons::paint(ui.painter(), chev_rect, Icon::ChevronRight, pal.text_muted);

        if let Some(b) = badge {
            let b_galley =
                ui.painter()
                    .layout_no_wrap(b.to_owned(), FontId::proportional(10.0), pal.accent);
            let bw = b_galley.size().x + 10.0;
            let brect = Rect::from_center_size(
                pos2(rect.right() - 22.0 - bw * 0.5, rect.center().y),
                vec2(bw, 16.0),
            );
            ui.painter().rect(
                brect,
                CornerRadius::same(3),
                pal.accent_soft,
                Stroke::new(1.0, pal.accent_border),
                StrokeKind::Inside,
            );
            ui.painter().galley(
                pos2(
                    brect.center().x - b_galley.size().x * 0.5,
                    brect.center().y - b_galley.size().y * 0.5,
                ),
                b_galley,
                pal.accent,
            );
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Numbered step pill for the 4-step Initial Setup horizontal stepper bar.
pub fn stepper_item(ui: &mut Ui, num: u8, label: &str, current_step: u8, pal: &Palette) {
    let active = num == current_step;
    let done = num < current_step;
    let width = ui.available_width();
    let height = 34.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    if ui.is_rect_visible(rect) {
        let (bg, border) = if active {
            (pal.accent_soft, pal.accent_border)
        } else if done {
            (pal.bg_card, pal.border)
        } else {
            (pal.bg_inset, pal.border_soft)
        };
        ui.painter().rect(
            rect,
            CornerRadius::same(4),
            bg,
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );

        let badge_rect =
            Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), Vec2::splat(20.0));
        let (badge_bg, badge_fg) = if active {
            (
                pal.accent,
                if pal.dark {
                    Color32::BLACK
                } else {
                    Color32::WHITE
                },
            )
        } else if done {
            (pal.tint(pal.running, 36), pal.running)
        } else {
            (pal.bg_button, pal.text_muted)
        };
        ui.painter()
            .rect_filled(badge_rect, CornerRadius::same(3), badge_bg);
        if done {
            let ic = Rect::from_center_size(badge_rect.center(), Vec2::splat(11.5));
            icons::paint(ui.painter(), ic, Icon::Check, badge_fg);
        } else {
            ui.painter().text(
                badge_rect.center(),
                Align2::CENTER_CENTER,
                num.to_string(),
                FontId::proportional(11.5),
                badge_fg,
            );
        }

        let txt_col = if active {
            pal.text_primary
        } else if done {
            pal.text_secondary
        } else {
            pal.text_muted
        };
        let galley =
            ui.painter()
                .layout_no_wrap(label.to_owned(), FontId::proportional(12.5), txt_col);
        ui.painter().galley(
            pos2(rect.left() + 34.0, rect.center().y - galley.size().y * 0.5),
            galley,
            txt_col,
        );
    }
}
