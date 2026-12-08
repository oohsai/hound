//! Custom-drawn widgets. egui's bundled font has no emoji or symbols, so icons are vector shapes.

use crate::theme::Palette;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Frame, Margin, Painter, Pos2, Rect, Response,
    RichText, Sense, Shape, Stroke, StrokeKind, Ui, text::LayoutJob, text::TextWrapping, vec2,
};
use hound::search::FileHit;
use hound::storage::{Category, category_of};
use std::path::Path;
use std::time::SystemTime;

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Search,
    Download,
    Duplicates,
    Clean,
    Storage,
    Settings,
    Clock,
}

pub fn draw_icon(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let c = rect.center();
    let r = rect.width().min(rect.height()) / 2.0 * 0.85;
    let s = Stroke::new(1.6, color);
    let p = |x: f32, y: f32| Pos2::new(c.x + x * r, c.y + y * r);
    match icon {
        Icon::Search => {
            painter.circle_stroke(p(-0.15, -0.15), r * 0.58, s);
            painter.line_segment([p(0.27, 0.27), p(0.9, 0.9)], s);
        }
        Icon::Download => {
            painter.line_segment([p(0.0, -0.8), p(0.0, 0.35)], s);
            painter.line_segment([p(-0.45, -0.1), p(0.0, 0.4)], s);
            painter.line_segment([p(0.45, -0.1), p(0.0, 0.4)], s);
            painter.line_segment([p(-0.8, 0.85), p(0.8, 0.85)], s);
        }
        Icon::Duplicates => {
            let a = Rect::from_center_size(p(-0.2, -0.2), vec2(r * 1.15, r * 1.15));
            let b = Rect::from_center_size(p(0.22, 0.22), vec2(r * 1.15, r * 1.15));
            painter.rect_stroke(a, CornerRadius::same(2), s, StrokeKind::Middle);
            painter.rect_stroke(b, CornerRadius::same(2), s, StrokeKind::Middle);
        }
        Icon::Clean => {
            let pts = [
                (0.0, -1.0),
                (0.24, -0.24),
                (1.0, 0.0),
                (0.24, 0.24),
                (0.0, 1.0),
                (-0.24, 0.24),
                (-1.0, 0.0),
                (-0.24, -0.24),
            ];
            painter.add(Shape::closed_line(
                pts.iter().map(|(x, y)| p(*x * 0.95, *y * 0.95)).collect(),
                s,
            ));
        }
        Icon::Storage => {
            for (y, w) in [(-0.6, 1.5), (0.0, 0.95), (0.6, 1.25)] {
                painter.line_segment([p(-0.8, y), p(-0.8 + w, y)], Stroke::new(2.6, color));
            }
        }
        Icon::Settings => {
            painter.line_segment([p(-0.9, -0.45), p(0.9, -0.45)], s);
            painter.line_segment([p(-0.9, 0.45), p(0.9, 0.45)], s);
            painter.circle_filled(p(0.3, -0.45), r * 0.24, color);
            painter.circle_filled(p(-0.3, 0.45), r * 0.24, color);
        }
        Icon::Clock => {
            painter.circle_stroke(c, r * 0.85, s);
            painter.line_segment([c, p(0.0, -0.5)], s);
            painter.line_segment([c, p(0.38, 0.12)], s);
        }
    }
}

// ---- file type badges ---------------------------------------------------------------------

pub fn category_color(c: Category) -> Color32 {
    match c {
        Category::Images => Color32::from_rgb(255, 100, 130),
        Category::Video => Color32::from_rgb(191, 90, 242),
        Category::Audio => Color32::from_rgb(255, 159, 10),
        Category::Documents => Color32::from_rgb(10, 132, 255),
        Category::Archives => Color32::from_rgb(172, 142, 104),
        Category::Installers => Color32::from_rgb(48, 209, 88),
        Category::Code => Color32::from_rgb(100, 210, 255),
        Category::Other => Color32::from_rgb(142, 142, 147),
    }
}

/// A tinted rounded square carrying the file extension, e.g. `PDF`.
pub fn badge(painter: &Painter, rect: Rect, path: &Path, on_accent: bool) {
    let cat = category_of(path);
    let color = category_color(cat);
    let (fill, fg) = if on_accent {
        (
            Color32::from_rgba_unmultiplied(255, 255, 255, 46),
            Color32::WHITE,
        )
    } else {
        (
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 40),
            color,
        )
    };
    painter.rect_filled(rect, CornerRadius::same((rect.height() * 0.24) as u8), fill);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_uppercase());
    let label = match ext {
        Some(e) if !e.is_empty() => e.chars().take(4).collect::<String>(),
        _ => "FILE".to_string(),
    };
    let size = if label.len() > 3 {
        rect.height() * 0.25
    } else {
        rect.height() * 0.3
    };
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::monospace(size),
        fg,
    );
}

fn truncated(
    painter: &Painter,
    text: &str,
    font: FontId,
    color: Color32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = TextWrapping::truncate_at_width(width.max(20.0));
    painter.layout_job(job)
}

pub fn parent_display(p: &Path) -> String {
    let parent = p.parent().unwrap_or(p);
    match dirs::home_dir().and_then(|h| parent.strip_prefix(h).ok().map(|r| r.to_path_buf())) {
        Some(rel) if rel.as_os_str().is_empty() => "~".into(),
        Some(rel) => format!("~/{}", rel.display()),
        None => parent.display().to_string(),
    }
}

/// `~/Documents/report.pdf` instead of the full home path.
pub fn short_path(p: &Path) -> String {
    format!("{}/{}", parent_display(p), file_name(p))
}

pub fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.display().to_string())
}

/// One result row: badge, name, folder, then size and age on the right.
pub fn file_row(ui: &mut Ui, hit: &FileHit, selected: bool, now: SystemTime) -> Response {
    let p = Palette::of(ui);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let row = rect.shrink2(vec2(0.0, 1.0));
        if selected {
            painter.rect_filled(row, CornerRadius::same(9), p.accent);
        } else if resp.hovered() {
            painter.rect_filled(row, CornerRadius::same(9), p.hover);
        }
        let (title, sub) = if selected {
            (Color32::WHITE, Color32::from_white_alpha(190))
        } else {
            (p.text, p.secondary)
        };
        badge(
            painter,
            Rect::from_min_size(rect.min + vec2(10.0, 8.0), vec2(36.0, 36.0)),
            &hit.path,
            selected,
        );

        let right_w = 92.0;
        let text_w = rect.width() - 56.0 - right_w - 16.0;
        let name = truncated(
            painter,
            &file_name(&hit.path),
            FontId::proportional(14.5),
            title,
            text_w,
        );
        painter.galley(Pos2::new(rect.min.x + 56.0, rect.min.y + 9.0), name, title);
        let folder = truncated(
            painter,
            &parent_display(&hit.path),
            FontId::proportional(12.0),
            sub,
            text_w,
        );
        painter.galley(Pos2::new(rect.min.x + 56.0, rect.min.y + 29.0), folder, sub);

        painter.text(
            Pos2::new(rect.max.x - 12.0, rect.min.y + 17.0),
            Align2::RIGHT_CENTER,
            hound::fmt::size(hit.size),
            FontId::monospace(12.5),
            title,
        );
        painter.text(
            Pos2::new(rect.max.x - 12.0, rect.min.y + 35.0),
            Align2::RIGHT_CENTER,
            hound::fmt::ago(hit.modified, now),
            FontId::proportional(12.0),
            sub,
        );
    }
    resp
}

// ---- controls -----------------------------------------------------------------------------

pub fn nav_item(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    selected: bool,
    hint: Option<&str>,
) -> Response {
    let p = Palette::of(ui);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    let painter = ui.painter();
    if selected {
        painter.rect_filled(
            rect,
            CornerRadius::same(8),
            Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 46),
        );
    } else if resp.hovered() {
        painter.rect_filled(rect, CornerRadius::same(8), p.hover);
    }
    let (ic, tc) = if selected {
        (p.accent, p.text)
    } else {
        (p.secondary, p.text)
    };
    draw_icon(
        painter,
        Rect::from_center_size(
            Pos2::new(rect.min.x + 20.0, rect.center().y),
            vec2(17.0, 17.0),
        ),
        icon,
        ic,
    );
    painter.text(
        Pos2::new(rect.min.x + 38.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(14.0),
        tc,
    );
    if let Some(h) = hint {
        painter.text(
            Pos2::new(rect.max.x - 10.0, rect.center().y),
            Align2::RIGHT_CENTER,
            h,
            FontId::monospace(11.0),
            p.tertiary,
        );
    }
    resp
}

/// Small clickable row for saved searches.
pub fn side_link(ui: &mut Ui, icon: Icon, label: &str) -> Response {
    let p = Palette::of(ui);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
    let painter = ui.painter();
    if resp.hovered() {
        painter.rect_filled(rect, CornerRadius::same(7), p.hover);
    }
    draw_icon(
        painter,
        Rect::from_center_size(
            Pos2::new(rect.min.x + 20.0, rect.center().y),
            vec2(13.0, 13.0),
        ),
        icon,
        p.tertiary,
    );
    let g = truncated(
        painter,
        label,
        FontId::proportional(13.0),
        p.secondary,
        rect.width() - 46.0,
    );
    painter.galley(
        Pos2::new(rect.min.x + 38.0, rect.center().y - g.size().y / 2.0),
        g,
        p.secondary,
    );
    resp
}

pub fn chip(ui: &mut Ui, label: &str, active: bool) -> Response {
    let p = Palette::of(ui);
    let color = if active { p.accent } else { p.secondary };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), FontId::proportional(13.0), color);
    let (rect, resp) = ui.allocate_exact_size(galley.size() + vec2(22.0, 10.0), Sense::click());
    let fill = if active {
        Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 40)
    } else if resp.hovered() {
        p.control_hover
    } else {
        p.control
    };
    let painter = ui.painter();
    let radius = CornerRadius::same((rect.height() / 2.0) as u8);
    painter.rect_filled(rect, radius, fill);
    if active {
        painter.rect_stroke(rect, radius, Stroke::new(1.0, p.accent), StrokeKind::Inside);
    }
    painter.galley(rect.center() - galley.size() / 2.0, galley, color);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A non-interactive tag in monospace, tinted with the accent.
pub fn pill(ui: &mut Ui, text: &str) {
    let p = Palette::of(ui);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), FontId::monospace(12.0), p.accent);
    let (rect, _) = ui.allocate_exact_size(galley.size() + vec2(16.0, 6.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(
        rect,
        CornerRadius::same(6),
        Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 30),
    );
    painter.galley(rect.center() - galley.size() / 2.0, galley, p.accent);
}

/// A keyboard-key hint such as `Enter`.
pub fn kbd(ui: &mut Ui, text: &str) {
    let p = Palette::of(ui);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), FontId::monospace(11.0), p.secondary);
    let (rect, _) = ui.allocate_exact_size(galley.size() + vec2(10.0, 4.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(4), p.control);
    painter.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0, p.separator),
        StrokeKind::Inside,
    );
    painter.galley(rect.center() - galley.size() / 2.0, galley, p.secondary);
}

pub fn section_label(ui: &mut Ui, text: &str) {
    let p = Palette::of(ui);
    ui.label(
        RichText::new(text.to_uppercase())
            .size(11.0)
            .monospace()
            .color(p.tertiary),
    );
}

#[derive(Clone, Copy, PartialEq)]
pub enum Btn {
    Primary,
    Secondary,
    Danger,
}

pub fn button(ui: &mut Ui, label: &str, kind: Btn, full_width: bool, enabled: bool) -> Response {
    let p = Palette::of(ui);
    let (fill, fg) = match kind {
        Btn::Primary => (p.accent, Color32::WHITE),
        Btn::Secondary => (p.control, p.text),
        Btn::Danger => (
            Color32::from_rgba_unmultiplied(p.danger.r(), p.danger.g(), p.danger.b(), 36),
            p.danger,
        ),
    };
    let w = if full_width {
        ui.available_width()
    } else {
        0.0
    };
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(label).color(fg).size(13.5))
            .fill(fill)
            .corner_radius(8)
            .min_size(vec2(w, 30.0)),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let p = Palette::of(ui);
    Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0, p.separator))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// The big rounded search box. Returns the text edit's response; `changed()` covers the clear button too.
pub fn search_field(ui: &mut Ui, text: &mut String, hint: &str, id: egui::Id) -> Response {
    let p = Palette::of(ui);
    let focused = ui.memory(|m| m.has_focus(id));
    let stroke = if focused {
        Stroke::new(1.5, p.accent)
    } else {
        Stroke::new(1.0, p.separator)
    };
    let mut cleared = false;
    let mut resp = Frame::new()
        .fill(p.field)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(14, 9))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(20.0, 24.0), Sense::hover());
                draw_icon(
                    ui.painter(),
                    r,
                    Icon::Search,
                    if focused { p.accent } else { p.secondary },
                );
                let clear_w = if text.is_empty() { 0.0 } else { 30.0 };
                let edit = egui::TextEdit::singleline(text)
                    .id(id)
                    .frame(Frame::NONE)
                    .hint_text(RichText::new(hint).color(p.tertiary))
                    .font(FontId::proportional(18.0))
                    .desired_width((ui.available_width() - clear_w).max(60.0));
                let r = ui.add(edit);
                if !text.is_empty()
                    && ui
                        .add(
                            egui::Button::new(RichText::new("×").size(18.0).color(p.secondary))
                                .frame(false),
                        )
                        .clicked()
                {
                    cleared = true;
                }
                r
            })
            .inner
        })
        .inner;
    if cleared {
        text.clear();
        resp.mark_changed();
        resp.request_focus();
    }
    resp
}

pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, current: &mut T, options: &[(T, &str)]) {
    let p = Palette::of(ui);
    Frame::new()
        .fill(p.control)
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::same(2))
        .show(ui, |ui| {
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (value, label) in options {
                    let selected = *current == *value;
                    let galley = ui.painter().layout_no_wrap(
                        label.to_string(),
                        FontId::proportional(13.0),
                        p.text,
                    );
                    let (rect, resp) =
                        ui.allocate_exact_size(vec2(galley.size().x + 24.0, 26.0), Sense::click());
                    if selected {
                        ui.painter()
                            .rect_filled(rect, CornerRadius::same(7), p.card);
                    } else if resp.hovered() {
                        ui.painter()
                            .rect_filled(rect, CornerRadius::same(7), p.hover);
                    }
                    ui.painter().galley(
                        rect.center() - galley.size() / 2.0,
                        galley,
                        if selected { p.text } else { p.secondary },
                    );
                    if resp.clicked() {
                        *current = *value;
                    }
                }
            });
        });
}

/// A horizontal bar made of coloured segments whose widths are the given fractions.
pub fn stacked_bar(ui: &mut Ui, segments: &[(f32, Color32)]) {
    let p = Palette::of(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 14.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(7), p.control);
    let total: f32 = segments.iter().map(|s| s.0).sum::<f32>().max(f32::EPSILON);
    let mut x = rect.min.x;
    let n = segments.len();
    for (i, (v, color)) in segments.iter().enumerate() {
        let w = rect.width() * v / total;
        if w < 0.5 {
            continue;
        }
        let r = Rect::from_min_size(
            Pos2::new(x, rect.min.y),
            vec2((w - 1.5).max(0.5), rect.height()),
        );
        let left = if i == 0 { 7 } else { 0 };
        let right = if i == n - 1 { 7 } else { 0 };
        painter.rect_filled(
            r,
            CornerRadius {
                nw: left,
                sw: left,
                ne: right,
                se: right,
            },
            *color,
        );
        x += w;
    }
}

pub fn dot(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(10.0, 14.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.0, color);
}

pub fn swatch(ui: &mut Ui, color: Color32, selected: bool, ring: Color32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
    let painter = ui.painter();
    painter.circle_filled(rect.center(), 10.0, color);
    if selected {
        painter.circle_stroke(rect.center(), 13.0, Stroke::new(2.0, ring));
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn empty_state(ui: &mut Ui, icon: Icon, title: &str, body: &str) {
    let p = Palette::of(ui);
    ui.add_space(48.0);
    ui.vertical_centered(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(46.0, 46.0), Sense::hover());
        draw_icon(ui.painter(), rect, icon, p.tertiary);
        ui.add_space(8.0);
        ui.label(RichText::new(title).size(17.0).strong());
        ui.label(RichText::new(body).color(p.secondary));
    });
}
