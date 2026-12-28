//! Crisp geometric vector icons painted directly with `egui::Painter`.
//! Zero external crates or image assets; scales cleanly at every Windows DPI.
use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, pos2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Overview,
    Projects,
    Settings,
    Benchmarks,
    Diagnostics,
    Play,
    Stop,
    Restart,
    Refresh,
    Power,
    ChevronLeft,
    ChevronRight,
    ExternalLink,
    Close,
    Plus,
    Check,
    Eye,
    Update,
    Rollback,
    Trash,
    Folder,
    Copy,
    Wand,
    Sliders,
    Server,
    Plug,
    Shield,
    Terminal,
    Search,
    Export,
}

/// Paint a crisp 16×16-normalized stroked vector icon inside `rect`.
pub fn paint(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let side = rect.width().min(rect.height());
    let origin = pos2(rect.center().x - side * 0.5, rect.center().y - side * 0.5);
    let p =
        |x: f32, y: f32| -> Pos2 { pos2(origin.x + x * side / 16.0, origin.y + y * side / 16.0) };
    let sw = (side / 10.0).clamp(1.25, 2.0);
    let stroke = Stroke::new(sw, color);
    let r1 = CornerRadius::same((side / 14.0).round().max(1.0) as u8);

    let polyline = |pts: &[Pos2]| {
        for pair in pts.windows(2) {
            painter.line_segment([pair[0], pair[1]], stroke);
        }
    };

    match icon {
        Icon::Overview => {
            for (x, y) in [(2.2, 2.2), (9.0, 2.2), (2.2, 9.0), (9.0, 9.0)] {
                painter.rect_stroke(
                    Rect::from_min_max(p(x, y), p(x + 4.8, y + 4.8)),
                    r1,
                    stroke,
                    StrokeKind::Inside,
                );
            }
        }
        Icon::Projects => {
            polyline(&[
                p(2.0, 4.0),
                p(6.4, 4.0),
                p(8.0, 5.6),
                p(14.0, 5.6),
                p(14.0, 12.8),
                p(2.0, 12.8),
                p(2.0, 4.0),
            ]);
        }
        Icon::Settings => {
            painter.circle_stroke(p(8.0, 8.0), side * 0.16, stroke);
            for (a, b) in [
                (p(8.0, 2.0), p(8.0, 4.2)),
                (p(8.0, 11.8), p(8.0, 14.0)),
                (p(2.0, 8.0), p(4.2, 8.0)),
                (p(11.8, 8.0), p(14.0, 8.0)),
                (p(3.8, 3.8), p(5.3, 5.3)),
                (p(10.7, 10.7), p(12.2, 12.2)),
                (p(12.2, 3.8), p(10.7, 5.3)),
                (p(5.3, 10.7), p(3.8, 12.2)),
            ] {
                painter.line_segment([a, b], stroke);
            }
        }
        Icon::Benchmarks => {
            // Crisp 3-bar benchmark chart + baseline axis
            painter.line_segment([p(2.0, 13.5), p(14.0, 13.5)], stroke);
            for (x, top) in [(3.2, 8.2), (6.9, 3.2), (10.6, 5.8)] {
                painter.rect_stroke(
                    Rect::from_min_max(p(x, top), p(x + 2.3, 13.5)),
                    r1,
                    stroke,
                    StrokeKind::Inside,
                );
            }
        }
        Icon::Diagnostics => {
            polyline(&[
                p(1.8, 9.8),
                p(5.0, 6.2),
                p(7.8, 9.2),
                p(11.0, 4.2),
                p(14.2, 7.6),
            ]);
        }
        Icon::Play => {
            let pts = vec![p(4.6, 3.0), p(12.8, 8.0), p(4.6, 13.0)];
            painter.add(Shape::convex_polygon(pts, Color32::TRANSPARENT, stroke));
        }
        Icon::Stop => {
            painter.rect_stroke(
                Rect::from_min_max(p(3.8, 3.8), p(12.2, 12.2)),
                r1,
                stroke,
                StrokeKind::Inside,
            );
        }
        Icon::Restart => {
            // Open circular arrow
            let center = p(8.0, 8.0);
            let radius = side * 0.30;
            let mut pts = Vec::with_capacity(14);
            for i in 0..=12 {
                let angle = 0.35 + (i as f32 / 12.0) * 5.05;
                pts.push(pos2(
                    center.x + radius * angle.cos(),
                    center.y + radius * angle.sin(),
                ));
            }
            polyline(&pts);
            polyline(&[p(12.6, 2.8), p(12.8, 6.0), p(9.8, 5.8)]);
        }
        Icon::Refresh => {
            let center = p(8.0, 8.0);
            let radius = side * 0.30;
            let mut top = Vec::with_capacity(8);
            let mut bot = Vec::with_capacity(8);
            for i in 0..=6 {
                let a1 = std::f32::consts::PI + 0.3 + (i as f32 / 6.0) * 2.25;
                top.push(pos2(
                    center.x + radius * a1.cos(),
                    center.y + radius * a1.sin(),
                ));
                let a2 = 0.3 + (i as f32 / 6.0) * 2.25;
                bot.push(pos2(
                    center.x + radius * a2.cos(),
                    center.y + radius * a2.sin(),
                ));
            }
            polyline(&top);
            polyline(&bot);
            polyline(&[p(12.4, 3.2), p(12.6, 5.8), p(10.0, 5.6)]);
            polyline(&[p(3.6, 12.8), p(3.4, 10.2), p(6.0, 10.4)]);
        }
        Icon::Power => {
            painter.line_segment([p(8.0, 2.2), p(8.0, 7.6)], stroke);
            let center = p(8.0, 8.6);
            let radius = side * 0.29;
            let mut pts = Vec::with_capacity(14);
            for i in 0..=12 {
                let a = -0.95 + (i as f32 / 12.0) * (std::f32::consts::TAU - 1.25);
                pts.push(pos2(
                    center.x + radius * a.cos(),
                    center.y + radius * a.sin(),
                ));
            }
            polyline(&pts);
        }
        Icon::ChevronLeft => {
            polyline(&[p(10.2, 3.4), p(5.6, 8.0), p(10.2, 12.6)]);
        }
        Icon::ChevronRight => {
            polyline(&[p(5.8, 3.4), p(10.4, 8.0), p(5.8, 12.6)]);
        }
        Icon::ExternalLink => {
            polyline(&[p(6.8, 3.0), p(13.0, 3.0), p(13.0, 9.2)]);
            painter.line_segment([p(13.0, 3.0), p(6.2, 9.8)], stroke);
            polyline(&[
                p(10.6, 10.6),
                p(10.6, 13.0),
                p(3.0, 13.0),
                p(3.0, 5.4),
                p(5.4, 5.4),
            ]);
        }
        Icon::Close => {
            painter.line_segment([p(4.0, 4.0), p(12.0, 12.0)], stroke);
            painter.line_segment([p(12.0, 4.0), p(4.0, 12.0)], stroke);
        }
        Icon::Plus => {
            painter.line_segment([p(8.0, 3.0), p(8.0, 13.0)], stroke);
            painter.line_segment([p(3.0, 8.0), p(13.0, 8.0)], stroke);
        }
        Icon::Check => {
            polyline(&[p(2.8, 8.4), p(6.4, 11.8), p(13.2, 4.4)]);
        }
        Icon::Eye => {
            polyline(&[
                p(1.8, 8.0),
                p(4.8, 4.6),
                p(8.0, 4.0),
                p(11.2, 4.6),
                p(14.2, 8.0),
            ]);
            polyline(&[
                p(1.8, 8.0),
                p(4.8, 11.4),
                p(8.0, 12.0),
                p(11.2, 11.4),
                p(14.2, 8.0),
            ]);
            painter.circle_stroke(p(8.0, 8.0), side * 0.13, stroke);
        }
        Icon::Update => {
            painter.line_segment([p(8.0, 12.8), p(8.0, 3.6)], stroke);
            polyline(&[p(4.4, 7.2), p(8.0, 3.6), p(11.6, 7.2)]);
        }
        Icon::Rollback => {
            polyline(&[p(6.4, 4.0), p(3.4, 6.8), p(6.4, 9.6)]);
            polyline(&[
                p(3.8, 6.8),
                p(10.2, 6.8),
                p(12.4, 8.2),
                p(12.4, 10.6),
                p(10.2, 12.2),
                p(6.2, 12.2),
            ]);
        }
        Icon::Trash => {
            painter.line_segment([p(2.8, 4.4), p(13.2, 4.4)], stroke);
            polyline(&[p(5.8, 4.4), p(5.8, 2.8), p(10.2, 2.8), p(10.2, 4.4)]);
            polyline(&[p(4.6, 4.4), p(5.2, 13.0), p(10.8, 13.0), p(11.4, 4.4)]);
        }
        Icon::Folder => {
            polyline(&[
                p(2.0, 4.2),
                p(6.4, 4.2),
                p(7.8, 5.6),
                p(14.0, 5.6),
                p(14.0, 12.6),
                p(2.0, 12.6),
                p(2.0, 4.2),
            ]);
        }
        Icon::Copy => {
            painter.rect_stroke(
                Rect::from_min_max(p(5.4, 5.4), p(13.0, 13.0)),
                r1,
                stroke,
                StrokeKind::Inside,
            );
            polyline(&[
                p(4.6, 10.6),
                p(3.0, 10.6),
                p(3.0, 3.0),
                p(10.6, 3.0),
                p(10.6, 4.6),
            ]);
        }
        Icon::Wand => {
            painter.line_segment([p(3.0, 13.0), p(10.4, 5.6)], stroke);
            painter.line_segment([p(10.6, 2.6), p(13.4, 5.4)], stroke);
            painter.line_segment([p(7.6, 2.2), p(7.6, 4.0)], stroke);
            painter.line_segment([p(13.8, 8.4), p(12.0, 8.4)], stroke);
        }
        Icon::Sliders => {
            painter.line_segment([p(2.2, 4.6), p(13.8, 4.6)], stroke);
            painter.circle_filled(p(5.8, 4.6), side * 0.11, color);
            painter.line_segment([p(2.2, 11.4), p(13.8, 11.4)], stroke);
            painter.circle_filled(p(10.2, 11.4), side * 0.11, color);
        }
        Icon::Server => {
            painter.rect_stroke(
                Rect::from_min_max(p(2.4, 2.8), p(13.6, 7.0)),
                r1,
                stroke,
                StrokeKind::Inside,
            );
            painter.rect_stroke(
                Rect::from_min_max(p(2.4, 9.0), p(13.6, 13.2)),
                r1,
                stroke,
                StrokeKind::Inside,
            );
            painter.circle_filled(p(5.0, 4.9), side * 0.055, color);
            painter.circle_filled(p(5.0, 11.1), side * 0.055, color);
        }
        Icon::Plug => {
            painter.line_segment([p(5.8, 2.6), p(5.8, 6.2)], stroke);
            painter.line_segment([p(10.2, 2.6), p(10.2, 6.2)], stroke);
            polyline(&[
                p(4.0, 6.2),
                p(12.0, 6.2),
                p(11.6, 9.6),
                p(9.6, 11.2),
                p(6.4, 11.2),
                p(4.4, 9.6),
                p(4.0, 6.2),
            ]);
            painter.line_segment([p(8.0, 11.2), p(8.0, 14.0)], stroke);
        }
        Icon::Shield => {
            polyline(&[
                p(8.0, 2.2),
                p(13.0, 4.2),
                p(13.0, 8.2),
                p(10.8, 11.8),
                p(8.0, 13.6),
                p(5.2, 11.8),
                p(3.0, 8.2),
                p(3.0, 4.2),
                p(8.0, 2.2),
            ]);
        }
        Icon::Terminal => {
            polyline(&[p(3.0, 4.8), p(6.8, 8.0), p(3.0, 11.2)]);
            painter.line_segment([p(8.2, 11.2), p(13.2, 11.2)], stroke);
        }
        Icon::Search => {
            painter.circle_stroke(p(7.0, 7.0), side * 0.25, stroke);
            painter.line_segment([p(9.8, 9.8), p(13.6, 13.6)], stroke);
        }
        Icon::Export => {
            painter.line_segment([p(8.0, 9.8), p(8.0, 2.8)], stroke);
            polyline(&[p(5.0, 5.8), p(8.0, 2.8), p(11.0, 5.8)]);
            polyline(&[p(3.0, 9.6), p(3.0, 13.0), p(13.0, 13.0), p(13.0, 9.6)]);
        }
    }
}
