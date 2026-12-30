//! Shared Terminal OLED UI components: icon buttons, labeled action buttons,
//! bordered status pills, underline tabs, collapsible side-rail items, cards, KPI tiles,
//! and viewport-responsive centered modal primitives.
use crate::{
    icons::{self, Icon},
    theme::Palette,
};
use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Frame, Layout, Margin, Rect, Response, RichText,
    Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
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
            Stroke::new(1.0_f32, border),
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
            Stroke::new(1.0_f32, border),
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
            Stroke::new(1.0_f32, stroke),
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
                    Stroke::new(1.0_f32, pal.accent_border),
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
        .stroke(Stroke::new(1.0_f32, pal.border))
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
        .stroke(Stroke::new(1.0_f32, pal.border_soft))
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
                Stroke::new(1.0_f32, pal.accent_border),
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
            Stroke::new(1.0_f32, border),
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
                .layout_no_wrap(label.to_owned(), FontId::proportional(12.0), txt_col);
        ui.painter()
            .with_clip_rect(rect.shrink2(vec2(6.0, 0.0)))
            .galley(
                pos2(rect.left() + 34.0, rect.center().y - galley.size().y * 0.5),
                galley,
                txt_col,
            );
    }
}

/// Compute exact pixel column widths that fill `total_width` cleanly with `gap` between columns.
pub fn table_column_widths(total_width: f32, gap: f32, weights: &[f32]) -> Vec<f32> {
    if weights.is_empty() {
        return Vec::new();
    }
    let total_gaps = gap * (weights.len().saturating_sub(1) as f32);
    let usable = (total_width - total_gaps).max(weights.len() as f32 * 24.0);
    let sum: f32 = weights.iter().copied().sum::<f32>().max(0.001);
    let mut out: Vec<f32> = weights
        .iter()
        .map(|w| (usable * (*w / sum)).floor().max(24.0))
        .collect();
    let used: f32 = out.iter().sum();
    if let Some(last) = out.last_mut() {
        *last = (*last + (usable - used)).max(24.0);
    }
    out
}

/// Bordered full-width table box with zero horizontal overflow.
pub fn table_frame(ui: &mut Ui, pal: &Palette, body: impl FnOnce(&mut Ui, f32)) {
    Frame::new()
        .fill(pal.bg_canvas)
        .stroke(Stroke::new(1.0_f32, pal.border))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            let full_w = ui.available_width().max(120.0);
            ui.set_width(full_w);
            ui.spacing_mut().item_spacing.y = 0.0;
            body(ui, full_w);
        });
}

/// Fixed-height horizontal header row (`28px`) so left labels and right-aligned
/// multi-button groups stay on the exact same vertical centerline.
pub fn header_row(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    let full_w = ui.available_width();
    ui.allocate_ui_with_layout(
        vec2(full_w, 28.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.set_min_height(28.0);
            body(ui);
        },
    );
}

/// Full-width header or striped data row inside `table_frame` with symmetric inner margins.
pub fn table_row_frame(
    ui: &mut Ui,
    full_w: f32,
    is_header: bool,
    striped: bool,
    pal: &Palette,
    body: impl FnOnce(&mut Ui, f32),
) {
    let fill = if is_header {
        pal.bg_chrome
    } else if striped {
        pal.bg_card
    } else {
        Color32::TRANSPARENT
    };
    let h_pad: i8 = 12;
    let v_pad: i8 = if is_header { 7 } else { 8 };
    Frame::new()
        .fill(fill)
        .inner_margin(Margin::symmetric(h_pad, v_pad))
        .show(ui, |ui| {
            let inner_w = (full_w - f32::from(h_pad) * 2.0).max(80.0);
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            ui.allocate_ui_with_layout(
                vec2(inner_w, if is_header { 20.0 } else { 28.0 }),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    body(ui, inner_w);
                },
            );
        });
    if is_header {
        let (sep_rect, _) = ui.allocate_exact_size(vec2(full_w, 1.0), Sense::hover());
        ui.painter()
            .rect_filled(sep_rect, CornerRadius::ZERO, pal.border);
    }
}

/// Bounded left-aligned cell of exact width `col_w` (wraps text cleanly inside `col_w`).
pub fn table_cell(ui: &mut Ui, col_w: f32, body: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(vec2(col_w, 0.0), Layout::top_down(Align::LEFT), |ui| {
        ui.set_min_width(col_w);
        ui.set_max_width(col_w);
        body(ui);
    });
}

/// Bounded vertically centered cell of exact width `col_w` and `28px` height for aligned form controls.
pub fn table_cell_center(ui: &mut Ui, col_w: f32, body: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(
        vec2(col_w, 28.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.set_min_width(col_w);
            ui.set_max_width(col_w);
            ui.set_min_height(28.0);
            body(ui);
        },
    );
}

/// Bounded right-aligned cell of exact width `col_w` (ideal for action buttons and delete icons).
pub fn table_cell_right(ui: &mut Ui, col_w: f32, body: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(
        vec2(col_w, 28.0),
        Layout::right_to_left(Align::Center),
        |ui| {
            ui.set_min_width(col_w);
            ui.set_max_width(col_w);
            ui.set_min_height(28.0);
            body(ui);
        },
    );
}

/// Render a clean label-above-control profile/form field with subtle muted caption.
pub fn field_label(ui: &mut Ui, text: &str, pal: &Palette) {
    ui.label(
        egui::RichText::new(text)
            .color(pal.text_muted)
            .strong()
            .size(11.5),
    );
    ui.add_space(3.0);
}

/// Styled selectable chip button (e.g., for profile tabs or theme switcher).
pub fn chip_tab(ui: &mut Ui, label: &str, selected: bool, pal: &Palette) -> Response {
    let font = FontId::proportional(12.5);
    let fg = if selected {
        pal.accent
    } else {
        pal.text_secondary
    };
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, fg);
    let size = vec2((galley.size().x + 22.0).max(64.0), 28.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let hovered = resp.hovered();
        let (bg, border, text_col) = if selected {
            (pal.accent_soft, pal.accent_border, pal.accent)
        } else if hovered {
            (pal.bg_button_hover, pal.border, pal.text_primary)
        } else {
            (pal.bg_button, pal.border_soft, pal.text_secondary)
        };
        ui.painter().rect(
            rect,
            CornerRadius::same(4),
            bg,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );
        let text_galley =
            ui.painter()
                .layout_no_wrap(label.to_owned(), FontId::proportional(12.5), text_col);
        ui.painter().galley(
            pos2(
                rect.center().x - text_galley.size().x * 0.5,
                rect.center().y - text_galley.size().y * 0.5,
            ),
            text_galley,
            text_col,
        );
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

// ── Viewport-Responsive Modal Primitives ──────────────────────────────────────

/// Responsive width presets for centered modals.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModalSize {
    /// Narrow confirmation or alert dialogs (`400..=560 px`).
    Compact,
    /// Standard detail, preview, or diff dialogs (`460..=720 px`).
    Medium,
    /// Structured editors with tables, forms, and tabs (`480..=920 px`).
    Wide,
}

impl ModalSize {
    /// Preferred `(min_width, max_width)` bounds before viewport clamping.
    pub const fn width_bounds(self) -> (f32, f32) {
        match self {
            Self::Compact => (400.0, 560.0),
            Self::Medium => (460.0, 720.0),
            Self::Wide => (480.0, 920.0),
        }
    }

    const fn inner_margin(self) -> i8 {
        match self {
            Self::Wide => 20,
            Self::Compact | Self::Medium => 18,
        }
    }
}

/// Visual accent tone for centered modal borders and titles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModalTone {
    /// Neutral border with primary title text.
    Default,
    /// Accent border and title (previews, informational dialogs).
    Accent,
    /// Pending/amber border and title (cautionary confirmations).
    Warning,
    /// Error/red border and title (destructive confirmations).
    Danger,
}

impl ModalTone {
    pub fn border_color(self, pal: &Palette) -> Color32 {
        match self {
            Self::Default => pal.border,
            Self::Accent => pal.accent,
            Self::Warning => pal.pending,
            Self::Danger => pal.error,
        }
    }

    pub fn title_color(self, pal: &Palette) -> Color32 {
        match self {
            Self::Default => pal.text_primary,
            Self::Accent => pal.accent,
            Self::Warning => pal.pending,
            Self::Danger => pal.error,
        }
    }
}

/// Viewport-derived modal geometry passed to modal bodies so scroll areas and
/// inline inputs automatically scale with window size without clipping.
#[derive(Clone, Copy, Debug)]
pub struct ModalLayout {
    /// Resolved inner modal width in logical pixels.
    pub width: f32,
    /// Full viewport width in logical pixels.
    pub viewport_width: f32,
    /// Full viewport height in logical pixels.
    pub viewport_height: f32,
}

impl ModalLayout {
    /// Horizontal outer margin kept clear around a modal when room permits.
    const HORIZONTAL_MARGIN: f32 = 80.0;
    /// Hard minimum outer margin so modals never touch viewport edges even on tiny windows.
    const MIN_HORIZONTAL_MARGIN: f32 = 32.0;
    /// Hard vertical margin kept outside the scroll body so header/footer stay reachable.
    const MIN_VERTICAL_CHROME: f32 = 160.0;

    /// Compute responsive modal geometry for a given viewport size and preset.
    pub fn for_viewport(viewport: Vec2, size: ModalSize) -> Self {
        let (min_w, max_w) = size.width_bounds();
        let hard_max_w = (viewport.x - Self::MIN_HORIZONTAL_MARGIN).max(260.0);
        let preferred = (viewport.x - Self::HORIZONTAL_MARGIN).clamp(min_w, max_w);
        let width = preferred.min(hard_max_w);
        Self {
            width,
            viewport_width: viewport.x,
            viewport_height: viewport.y,
        }
    }

    /// Compute a safe bounded height for a vertical scroll area inside the modal,
    /// reserving `reserved_chrome` pixels for pinned header, tabs, footer, and outer margin.
    pub fn scroll_height(self, reserved_chrome: f32, min_h: f32, max_h: f32) -> f32 {
        let hard_cap = (self.viewport_height - Self::MIN_VERTICAL_CHROME).max(80.0);
        let upper = max_h.min(hard_cap).max(80.0);
        let lower = min_h.min(upper);
        (self.viewport_height - reserved_chrome).clamp(lower, upper)
    }

    /// Compute a responsive single-line text input width inside a horizontal modal row.
    pub fn input_width(self, ui: &Ui, reserved_siblings: f32, min_w: f32, max_w: f32) -> f32 {
        let avail = (ui.available_width() - reserved_siblings).max(60.0);
        let upper = max_w.max(60.0);
        let lower = min_w.min(upper).min(avail);
        avail.clamp(lower, upper)
    }
}

/// Render a centered, viewport-responsive modal dialog with a dimmed backdrop,
/// standardized frame, and Escape/outside-click dismissal.
///
/// The closure receives `(ui, layout, &mut close_requested)`. Returns `true`
/// when the modal should be closed (either via `*close_requested = true` or
/// native Escape / backdrop click).
pub fn modal_dialog(
    ctx: &egui::Context,
    id_salt: impl std::hash::Hash,
    size: ModalSize,
    tone: ModalTone,
    pal: &Palette,
    body: impl FnOnce(&mut Ui, ModalLayout, &mut bool),
) -> bool {
    let layout = ModalLayout::for_viewport(ctx.content_rect().size(), size);
    let modal_frame = Frame::new()
        .fill(pal.bg_card)
        .stroke(Stroke::new(1.5_f32, tone.border_color(pal)))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::same(size.inner_margin()));
    let backdrop = if pal.dark {
        Color32::from_black_alpha(185)
    } else {
        Color32::from_black_alpha(110)
    };
    let mut close_requested = false;
    let resp = egui::Modal::new(egui::Id::new(id_salt))
        .frame(modal_frame)
        .backdrop_color(backdrop)
        .show(ctx, |ui| {
            ui.set_min_width(layout.width);
            ui.set_max_width(layout.width);
            body(ui, layout, &mut close_requested);
        });
    close_requested || resp.should_close()
}

/// Pinned modal header row with title, optional status pills/badges, and close button.
pub fn modal_header(
    ui: &mut Ui,
    title: &str,
    tone: ModalTone,
    pal: &Palette,
    close: &mut bool,
    badges: impl FnOnce(&mut Ui),
) {
    header_row(ui, |ui| {
        ui.label(
            RichText::new(title)
                .color(tone.title_color(pal))
                .strong()
                .size(15.5),
        );
        badges(ui);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if icon_button(ui, Icon::Close, "Close", true, 26.0, pal).clicked() {
                *close = true;
            }
        });
    });
}

/// Viewport-bounded scrollable body inside a modal. Keeps full horizontal width
/// while shrinking vertically to fit short content and scrolling when tall.
pub fn modal_scroll_body(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    max_height: f32,
    body: impl FnOnce(&mut Ui),
) {
    egui::ScrollArea::vertical()
        .id_salt(id_salt)
        .max_height(max_height)
        .auto_shrink([false, true])
        .show(ui, body);
}

/// Pinned modal footer with a divider, optional left status content, and
/// right-aligned action buttons.
pub fn modal_footer(ui: &mut Ui, left: impl FnOnce(&mut Ui), right_rtl: impl FnOnce(&mut Ui)) {
    ui.add_space(10.0);
    ui.separator();
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        left(ui);
        ui.with_layout(Layout::right_to_left(Align::Center), right_rtl);
    });
}

// ── Reusable Unified Line Diff Viewer ─────────────────────────────────────────

/// Summary line counts for a unified text diff.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiffCounts {
    pub added: usize,
    pub removed: usize,
}

impl DiffCounts {
    pub fn is_empty(self) -> bool {
        self.added == 0 && self.removed == 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DiffRow<'a> {
    Context(&'a str),
    Added(&'a str),
    Removed(&'a str),
    Collapsed(usize),
}

/// Compute a compact unified line diff with `context_radius` lines of surrounding
/// context around each changed hunk.
fn compute_line_diff<'a>(
    old_text: Option<&'a str>,
    new_text: Option<&'a str>,
    context_radius: usize,
) -> (Vec<DiffRow<'a>>, DiffCounts) {
    let mut raw: Vec<DiffRow<'a>> = Vec::new();
    let mut counts = DiffCounts::default();

    match (old_text, new_text) {
        (None, None) => return (raw, counts),
        (None, Some(new_s)) => {
            for line in new_s.lines() {
                raw.push(DiffRow::Added(line));
                counts.added += 1;
            }
            return (raw, counts);
        }
        (Some(old_s), None) => {
            for line in old_s.lines() {
                raw.push(DiffRow::Removed(line));
                counts.removed += 1;
            }
            return (raw, counts);
        }
        (Some(old_s), Some(new_s)) => {
            if old_s == new_s {
                return (raw, counts);
            }
            let a: Vec<&str> = old_s.lines().collect();
            let b: Vec<&str> = new_s.lines().collect();

            // Strip common prefix & suffix to keep LCS table minimal.
            let mut prefix = 0;
            while prefix < a.len() && prefix < b.len() && a[prefix] == b[prefix] {
                prefix += 1;
            }
            let mut suffix = 0;
            while suffix + prefix < a.len()
                && suffix + prefix < b.len()
                && a[a.len() - 1 - suffix] == b[b.len() - 1 - suffix]
            {
                suffix += 1;
            }

            for line in &a[..prefix] {
                raw.push(DiffRow::Context(line));
            }

            let mid_a = &a[prefix..a.len() - suffix];
            let mid_b = &b[prefix..b.len() - suffix];
            if mid_a.len().saturating_mul(mid_b.len()) <= 250_000 {
                let m = mid_a.len();
                let n = mid_b.len();
                let stride = n + 1;
                let mut dp = vec![0u32; (m + 1) * stride];
                for i in (0..m).rev() {
                    for j in (0..n).rev() {
                        dp[i * stride + j] = if mid_a[i] == mid_b[j] {
                            dp[(i + 1) * stride + (j + 1)] + 1
                        } else {
                            dp[(i + 1) * stride + j].max(dp[i * stride + (j + 1)])
                        };
                    }
                }
                let (mut i, mut j) = (0, 0);
                while i < m && j < n {
                    if mid_a[i] == mid_b[j] {
                        raw.push(DiffRow::Context(mid_a[i]));
                        i += 1;
                        j += 1;
                    } else if dp[(i + 1) * stride + j] >= dp[i * stride + (j + 1)] {
                        raw.push(DiffRow::Removed(mid_a[i]));
                        counts.removed += 1;
                        i += 1;
                    } else {
                        raw.push(DiffRow::Added(mid_b[j]));
                        counts.added += 1;
                        j += 1;
                    }
                }
                while i < m {
                    raw.push(DiffRow::Removed(mid_a[i]));
                    counts.removed += 1;
                    i += 1;
                }
                while j < n {
                    raw.push(DiffRow::Added(mid_b[j]));
                    counts.added += 1;
                    j += 1;
                }
            } else {
                for line in mid_a {
                    raw.push(DiffRow::Removed(line));
                    counts.removed += 1;
                }
                for line in mid_b {
                    raw.push(DiffRow::Added(line));
                    counts.added += 1;
                }
            }

            for line in &a[a.len() - suffix..] {
                raw.push(DiffRow::Context(line));
            }
        }
    }

    if counts.is_empty() {
        return (Vec::new(), counts);
    }

    // Mark lines within `context_radius` of any change.
    let len = raw.len();
    let mut keep = vec![false; len];
    for (idx, row) in raw.iter().enumerate() {
        if matches!(row, DiffRow::Added(_) | DiffRow::Removed(_)) {
            let lo = idx.saturating_sub(context_radius);
            let hi = (idx + context_radius + 1).min(len);
            for flag in &mut keep[lo..hi] {
                *flag = true;
            }
        }
    }

    // Collapse consecutive skipped context lines (avoid collapsing a single line).
    let mut out = Vec::with_capacity(len);
    let mut idx = 0;
    while idx < len {
        if keep[idx] {
            out.push(raw[idx]);
            idx += 1;
        } else {
            let start = idx;
            while idx < len && !keep[idx] {
                idx += 1;
            }
            let skipped = idx - start;
            if skipped == 1 {
                out.push(raw[start]);
            } else {
                out.push(DiffRow::Collapsed(skipped));
            }
        }
    }

    (out, counts)
}

/// Compute line-level addition/removal counts without rendering.
pub fn diff_counts(old_text: Option<&str>, new_text: Option<&str>) -> DiffCounts {
    compute_line_diff(old_text, new_text, 3).1
}

/// Render a color-coded unified line diff inside a bordered monospace frame.
/// Returns the computed `(added, removed)` line counts.
pub fn text_diff_view(
    ui: &mut Ui,
    old_text: Option<&str>,
    new_text: Option<&str>,
    pal: &Palette,
) -> DiffCounts {
    let (rows, counts) = compute_line_diff(old_text, new_text, 3);
    Frame::new()
        .fill(pal.bg_inset)
        .stroke(Stroke::new(1.0_f32, pal.border_soft))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 1.0;
            if rows.is_empty() {
                ui.label(
                    RichText::new("No text differences.")
                        .color(pal.text_muted)
                        .size(12.0),
                );
                return;
            }
            for row in rows {
                match row {
                    DiffRow::Added(line) => {
                        Frame::new()
                            .fill(pal.tint(pal.running, 22))
                            .inner_margin(Margin::symmetric(4, 1))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(
                                    RichText::new(format!("+ {line}"))
                                        .monospace()
                                        .color(pal.running)
                                        .size(11.5),
                                );
                            });
                    }
                    DiffRow::Removed(line) => {
                        Frame::new()
                            .fill(pal.tint(pal.error, 22))
                            .inner_margin(Margin::symmetric(4, 1))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(
                                    RichText::new(format!("- {line}"))
                                        .monospace()
                                        .color(pal.error)
                                        .size(11.5),
                                );
                            });
                    }
                    DiffRow::Context(line) => {
                        Frame::new()
                            .inner_margin(Margin::symmetric(4, 1))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(
                                    RichText::new(format!("  {line}"))
                                        .monospace()
                                        .color(pal.text_muted)
                                        .size(11.5),
                                );
                            });
                    }
                    DiffRow::Collapsed(skipped) => {
                        Frame::new()
                            .fill(pal.bg_chrome)
                            .inner_margin(Margin::symmetric(6, 2))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(
                                    RichText::new(format!("··· {skipped} unchanged lines ···"))
                                        .monospace()
                                        .color(pal.text_muted)
                                        .size(10.5),
                                );
                            });
                    }
                }
            }
        });
    counts
}

/// Compact semantic pill displaying a user-friendly plugin kind (`Model Backend`, `Agent Provider`, etc.)
/// with a plain-English hover tooltip including the raw kind identifier.
pub fn plugin_kind_pill(ui: &mut Ui, kind: &str, pal: &Palette) {
    let info = modelrelay_plugin_sdk::manifest::describe_plugin_kind(kind);
    let color = match kind {
        "backend" => pal.accent,
        "provider" => pal.running,
        "platform" => pal.pending,
        _ => pal.text_secondary,
    };
    let font = FontId::proportional(11.0);
    let galley = ui
        .painter()
        .layout_no_wrap(info.label.as_ref().to_owned(), font, color);
    let size = vec2(galley.size().x + 14.0, 20.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    if ui.is_rect_visible(rect) {
        let fill = pal.tint(color, if pal.dark { 24 } else { 18 });
        let stroke = pal.tint(color, if pal.dark { 88 } else { 100 });
        ui.painter().rect(
            rect,
            CornerRadius::same(3),
            fill,
            Stroke::new(1.0_f32, stroke),
            StrokeKind::Inside,
        );
        ui.painter().galley(
            pos2(rect.left() + 7.0, rect.center().y - galley.size().y * 0.5),
            galley,
            color,
        );
    }
    resp.on_hover_ui(|ui| {
        let mut job = egui::text::LayoutJob::default();
        job.append(
            info.label.as_ref(),
            0.0,
            egui::TextFormat::simple(FontId::proportional(12.0), pal.text_primary),
        );
        job.append(
            &format!(" · {}", info.id),
            0.0,
            egui::TextFormat::simple(FontId::proportional(12.0), pal.text_muted),
        );
        ui.label(job);
        ui.label(
            RichText::new(info.summary)
                .color(pal.text_secondary)
                .size(11.5),
        );
    });
}

/// Compact tier-styled chip displaying a user-friendly plugin capability label.
/// Hovering always reveals the plain-English description and raw capability identifier.
pub fn capability_chip(ui: &mut Ui, cap: &str, pal: &Palette) {
    use modelrelay_plugin_sdk::manifest::CapabilityTier;

    let info = modelrelay_plugin_sdk::manifest::describe_capability(cap);
    let (fill, stroke, text_col) = match info.tier {
        CapabilityTier::Primary => (
            pal.tint(pal.accent, if pal.dark { 24 } else { 18 }),
            pal.tint(pal.accent, if pal.dark { 92 } else { 104 }),
            pal.accent,
        ),
        CapabilityTier::Feature => (pal.bg_button, pal.border, pal.text_primary),
        CapabilityTier::Mode => (
            pal.tint(pal.pending, if pal.dark { 24 } else { 18 }),
            pal.tint(pal.pending, if pal.dark { 92 } else { 108 }),
            pal.pending,
        ),
        CapabilityTier::Core => (pal.bg_inset, pal.border_soft, pal.text_muted),
    };
    let font = FontId::proportional(11.0);
    let galley = ui
        .painter()
        .layout_no_wrap(info.label.as_ref().to_owned(), font, text_col);
    let size = vec2(galley.size().x + 14.0, 20.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().rect(
            rect,
            CornerRadius::same(3),
            fill,
            Stroke::new(1.0_f32, stroke),
            StrokeKind::Inside,
        );
        ui.painter().galley(
            pos2(rect.left() + 7.0, rect.center().y - galley.size().y * 0.5),
            galley,
            text_col,
        );
    }
    resp.on_hover_ui(|ui| {
        let mut job = egui::text::LayoutJob::default();
        job.append(
            info.label.as_ref(),
            0.0,
            egui::TextFormat::simple(FontId::proportional(12.0), pal.text_primary),
        );
        job.append(
            &format!(" · {cap}"),
            0.0,
            egui::TextFormat::simple(FontId::proportional(12.0), pal.text_muted),
        );
        ui.label(job);
        ui.label(
            RichText::new(info.summary)
                .color(pal.text_secondary)
                .size(11.5),
        );
    });
}

/// Wrapped strip of all capabilities stably sorted by salience (`Primary -> Feature -> Mode -> Core`).
pub fn capability_chip_strip(ui: &mut Ui, capabilities: &[String], pal: &Palette) {
    let sorted = modelrelay_plugin_sdk::manifest::sort_capabilities_for_display(capabilities);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
        for cap in sorted {
            capability_chip(ui, cap, pal);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modal_layout_fits_min_window_and_scales_across_viewports() {
        let min_vp = vec2(840.0, 600.0);
        let compact = ModalLayout::for_viewport(min_vp, ModalSize::Compact);
        let medium = ModalLayout::for_viewport(min_vp, ModalSize::Medium);
        let wide = ModalLayout::for_viewport(min_vp, ModalSize::Wide);

        assert_eq!(compact.width, 560.0);
        assert_eq!(medium.width, 720.0);
        assert_eq!(wide.width, 760.0);
        assert!(wide.width < min_vp.x);
        assert_eq!(wide.scroll_height(235.0, 200.0, 720.0), 365.0);
        assert_eq!(medium.scroll_height(245.0, 180.0, 580.0), 355.0);

        // Default desktop window (960x680) lets Wide modals expand beyond 760px.
        let default_vp = vec2(960.0, 680.0);
        let default_wide = ModalLayout::for_viewport(default_vp, ModalSize::Wide);
        assert_eq!(default_wide.width, 880.0);

        // Large 4K viewport stays cleanly capped at preset maximums.
        let large_vp = vec2(2560.0, 1440.0);
        let large_wide = ModalLayout::for_viewport(large_vp, ModalSize::Wide);
        assert_eq!(large_wide.width, 920.0);
        assert_eq!(large_wide.scroll_height(235.0, 200.0, 720.0), 720.0);

        // Very tight viewport never overflows width or panics on clamp bounds.
        let tiny_vp = vec2(420.0, 300.0);
        let tiny_wide = ModalLayout::for_viewport(tiny_vp, ModalSize::Wide);
        assert!(tiny_wide.width <= tiny_vp.x - 32.0);
        let tiny_scroll = tiny_wide.scroll_height(235.0, 200.0, 720.0);
        assert!(tiny_scroll >= 80.0 && tiny_scroll <= tiny_vp.y - 160.0);
    }

    #[test]
    fn line_diff_tracks_changes_and_collapses_unchanged_runs() {
        // Identical files produce an empty diff.
        let (rows, counts) = compute_line_diff(Some("a\nb\nc\n"), Some("a\nb\nc\n"), 2);
        assert!(rows.is_empty());
        assert!(counts.is_empty());

        // Single changed line in the middle collapses far-away unchanged lines.
        let old = (1..=15)
            .map(|i| format!("line-{i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let new = (1..=15)
            .map(|i| {
                if i == 8 {
                    "line-8-updated".into()
                } else {
                    format!("line-{i}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        let (rows, counts) = compute_line_diff(Some(&old), Some(&new), 2);
        assert_eq!(
            counts,
            DiffCounts {
                added: 1,
                removed: 1
            }
        );
        assert!(matches!(rows.first(), Some(DiffRow::Collapsed(5))));
        assert!(matches!(rows.last(), Some(DiffRow::Collapsed(5))));
        assert!(rows.contains(&DiffRow::Removed("line-8")));
        assert!(rows.contains(&DiffRow::Added("line-8-updated")));

        // New file and full deletion report exact counts.
        let (_, added_only) = compute_line_diff(None, Some("one\ntwo\n"), 2);
        assert_eq!(
            added_only,
            DiffCounts {
                added: 2,
                removed: 0
            }
        );
        let (_, removed_only) = compute_line_diff(Some("one\ntwo\nthree\n"), None, 2);
        assert_eq!(
            removed_only,
            DiffCounts {
                added: 0,
                removed: 3
            }
        );
    }
}
