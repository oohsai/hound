//! Visual design: an Apple-like palette for light and dark, with a user-selectable accent.

use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle, Theme,
    ThemePreference, Visuals,
};
use hound::settings::{Accent, Settings, ThemeChoice};

#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub bg: Color32,
    pub sidebar: Color32,
    pub card: Color32,
    pub field: Color32,
    pub control: Color32,
    pub control_hover: Color32,
    pub control_active: Color32,
    /// Subtle wash used when hovering list rows.
    pub hover: Color32,
    pub text: Color32,
    pub secondary: Color32,
    pub tertiary: Color32,
    pub separator: Color32,
    pub accent: Color32,
    pub danger: Color32,
}

fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

pub fn accent_color(a: Accent, dark: bool) -> Color32 {
    match (a, dark) {
        (Accent::Blue, true) => rgb(10, 132, 255),
        (Accent::Blue, false) => rgb(0, 122, 255),
        (Accent::Purple, true) => rgb(191, 90, 242),
        (Accent::Purple, false) => rgb(175, 82, 222),
        (Accent::Pink, true) => rgb(255, 55, 95),
        (Accent::Pink, false) => rgb(255, 45, 85),
        (Accent::Orange, true) => rgb(255, 159, 10),
        (Accent::Orange, false) => rgb(255, 149, 0),
        (Accent::Green, true) => rgb(48, 209, 88),
        (Accent::Green, false) => rgb(52, 199, 89),
        (Accent::Graphite, true) => rgb(152, 152, 157),
        (Accent::Graphite, false) => rgb(142, 142, 147),
    }
}

impl Palette {
    pub fn new(dark: bool, accent: Color32) -> Self {
        if dark {
            Palette {
                dark,
                bg: rgb(30, 30, 32),
                sidebar: rgb(38, 38, 41),
                card: rgb(44, 44, 47),
                field: rgb(50, 50, 54),
                control: rgb(62, 62, 67),
                control_hover: rgb(74, 74, 80),
                control_active: rgb(88, 88, 95),
                hover: rgba(255, 255, 255, 14),
                text: rgb(245, 245, 247),
                secondary: rgb(152, 152, 157),
                tertiary: rgb(99, 99, 102),
                separator: rgba(255, 255, 255, 22),
                accent,
                danger: rgb(255, 69, 58),
            }
        } else {
            Palette {
                dark,
                bg: rgb(250, 250, 251),
                sidebar: rgb(240, 240, 243),
                card: rgb(255, 255, 255),
                field: rgb(236, 236, 240),
                control: rgb(231, 231, 236),
                control_hover: rgb(221, 221, 227),
                control_active: rgb(208, 208, 215),
                hover: rgba(0, 0, 0, 10),
                text: rgb(29, 29, 31),
                secondary: rgb(110, 110, 115),
                tertiary: rgb(161, 161, 166),
                separator: rgba(0, 0, 0, 24),
                accent,
                danger: rgb(255, 59, 48),
            }
        }
    }

    /// The palette for whatever theme `ui` is currently drawing in. The accent travels in
    /// `visuals.selection.bg_fill`, so there is no extra state to thread through.
    pub fn of(ui: &egui::Ui) -> Self {
        let v = ui.visuals();
        Palette::new(v.dark_mode, v.selection.bg_fill)
    }
}

fn visuals(dark: bool, accent: Color32) -> Visuals {
    let p = Palette::new(dark, accent);
    let mut v = if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    v.panel_fill = p.bg;
    v.window_fill = p.card;
    v.extreme_bg_color = p.field;
    v.faint_bg_color = p.hover;
    v.window_stroke = Stroke::new(1.0, p.separator);
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(10);
    v.selection.bg_fill = accent;
    v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
    v.hyperlink_color = accent;
    v.weak_text_color = Some(p.secondary);

    let radius = CornerRadius::same(8);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.card;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.separator); // also draws separators
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    w.noninteractive.corner_radius = radius;
    for (state, fill) in [
        (&mut w.inactive, p.control),
        (&mut w.hovered, p.control_hover),
        (&mut w.active, p.control_active),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::NONE;
        state.fg_stroke = Stroke::new(1.0, p.text);
        state.corner_radius = radius;
        state.expansion = 0.0;
    }
    w.open = w.hovered;
    v
}

/// Install fonts sizes, spacing and colours for both light and dark, and select the theme.
pub fn apply(ctx: &egui::Context, settings: &Settings) {
    for (theme, dark) in [(Theme::Dark, true), (Theme::Light, false)] {
        let accent = accent_color(settings.accent, dark);
        ctx.style_mut_of(theme, |s| {
            s.visuals = visuals(dark, accent);
            s.spacing.item_spacing = egui::vec2(8.0, 6.0);
            s.spacing.button_padding = egui::vec2(12.0, 6.0);
            s.spacing.interact_size.y = 28.0;
            s.spacing.menu_margin = Margin::same(6);
            s.text_styles
                .insert(TextStyle::Body, FontId::new(14.0, FontFamily::Proportional));
            s.text_styles.insert(
                TextStyle::Button,
                FontId::new(13.5, FontFamily::Proportional),
            );
            s.text_styles.insert(
                TextStyle::Heading,
                FontId::new(22.0, FontFamily::Proportional),
            );
            s.text_styles.insert(
                TextStyle::Small,
                FontId::new(11.5, FontFamily::Proportional),
            );
            s.text_styles.insert(
                TextStyle::Monospace,
                FontId::new(12.5, FontFamily::Monospace),
            );
        });
    }
    ctx.set_theme(match settings.theme {
        ThemeChoice::System => ThemePreference::System,
        ThemeChoice::Light => ThemePreference::Light,
        ThemeChoice::Dark => ThemePreference::Dark,
    });
}
