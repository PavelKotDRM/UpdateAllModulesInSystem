//! Общая типографика, цвета и масштабируемые значки интерфейса.

use super::Appearance;
use egui::{
    Atom, Button, Color32, Context, FontFamily, FontId, Frame, Margin, Rect, RichText, Stroke,
    StrokeKind, TextStyle, ThemePreference, Ui, Vec2, vec2,
};

pub(super) const SIDEBAR: Color32 = Color32::from_rgb(23, 33, 56);
pub(super) const PRIMARY: Color32 = Color32::from_rgb(54, 91, 214);

#[derive(Clone, Copy)]
pub(super) struct Palette {
    pub background: Color32,
    pub surface: Color32,
    pub border: Color32,
    pub ink: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub green: Color32,
    pub red: Color32,
    pub amber: Color32,
    pub purple: Color32,
}

fn colors(dark: bool) -> Palette {
    let rgb = Color32::from_rgb;
    if dark {
        Palette {
            background: rgb(16, 23, 37),
            surface: rgb(27, 37, 55),
            border: rgb(48, 62, 85),
            ink: rgb(235, 240, 251),
            muted: rgb(164, 179, 205),
            accent: rgb(148, 181, 255),
            green: rgb(79, 212, 171),
            red: rgb(255, 139, 151),
            amber: rgb(250, 195, 91),
            purple: rgb(194, 169, 255),
        }
    } else {
        Palette {
            background: rgb(244, 246, 251),
            surface: Color32::WHITE,
            border: rgb(221, 227, 239),
            ink: rgb(26, 38, 63),
            muted: rgb(87, 104, 132),
            accent: rgb(46, 84, 204),
            green: rgb(5, 125, 95),
            red: rgb(187, 49, 70),
            amber: rgb(147, 90, 8),
            purple: rgb(112, 75, 186),
        }
    }
}

pub(super) fn palette(ui: &Ui) -> Palette {
    colors(ui.visuals().dark_mode)
}

pub(super) fn semibold() -> FontFamily {
    FontFamily::Name("Semibold".into())
}

/// Системные шрифты читаются локально. При их отсутствии остаются шрифты egui.
pub(super) fn install_fonts(ctx: &Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut regular = fonts.families[&FontFamily::Proportional].clone();
    let mut strong = regular.clone();
    let paths = [
        (
            "C:/Windows/Fonts/segoeui.ttf",
            "C:/Windows/Fonts/seguisb.ttf",
        ),
        (
            "/System/Library/Fonts/Supplemental/Arial.ttf",
            "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
        ),
        (
            "/usr/share/fonts/truetype/liberation2/LiberationSans-Regular.ttf",
            "/usr/share/fonts/truetype/liberation2/LiberationSans-Bold.ttf",
        ),
        (
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        ),
    ];
    for (normal, bold) in paths {
        if !std::path::Path::new(normal).is_absolute() {
            continue;
        }
        if let (Ok(body), Ok(title)) = (std::fs::read(normal), std::fs::read(bold)) {
            fonts
                .font_data
                .insert("UI".into(), egui::FontData::from_owned(body).into());
            fonts.font_data.insert(
                "UI Semibold".into(),
                egui::FontData::from_owned(title).into(),
            );
            regular.insert(0, "UI".into());
            strong.insert(0, "UI Semibold".into());
            break;
        }
    }
    fonts.families.insert(FontFamily::Proportional, regular);
    fonts.families.insert(semibold(), strong);
    ctx.set_fonts(fonts);
}

pub(super) fn configure(ctx: &Context, appearance: Appearance) {
    ctx.set_theme(match appearance {
        Appearance::System => ThemePreference::System,
        Appearance::Light => ThemePreference::Light,
        Appearance::Dark => ThemePreference::Dark,
    });
    ctx.all_styles_mut(|style| {
        let v = &mut style.visuals;
        let p = colors(v.dark_mode);
        v.panel_fill = p.background;
        v.window_fill = p.surface;
        v.window_stroke = Stroke::new(1.0, p.border);
        v.window_corner_radius = 14.into();
        v.menu_corner_radius = 8.into();
        v.faint_bg_color = p.background;
        v.extreme_bg_color = p.background;
        v.text_edit_bg_color = Some(p.surface);
        v.weak_text_color = Some(p.muted);
        v.hyperlink_color = p.accent;
        v.error_fg_color = p.red;
        v.warn_fg_color = p.amber;
        v.selection.bg_fill = p.surface.lerp_to_gamma(p.accent, 0.16);
        v.selection.stroke = Stroke::new(1.5, p.accent);
        v.interact_cursor = Some(egui::CursorIcon::PointingHand);
        let widgets = &mut v.widgets;
        for (widget, tint) in [
            (&mut widgets.noninteractive, 0.0),
            (&mut widgets.inactive, 0.0),
            (&mut widgets.hovered, 0.09),
            (&mut widgets.active, 0.17),
            (&mut widgets.open, 0.11),
        ] {
            widget.corner_radius = 7.into();
            widget.expansion = 0.0;
            widget.weak_bg_fill = p.surface.lerp_to_gamma(p.accent, tint);
            widget.bg_fill = widget.weak_bg_fill;
            widget.fg_stroke = Stroke::new(1.5, p.ink);
            widget.bg_stroke = Stroke::new(1.0, if tint > 0.0 { p.accent } else { p.border });
        }
        style.spacing.item_spacing = vec2(10.0, 8.0);
        style.spacing.button_padding = vec2(12.0, 7.0);
        style.spacing.interact_size.y = 30.0;
        style.spacing.icon_width = 18.0;
        style.spacing.icon_width_inner = 12.0;
        style.spacing.icon_spacing = 8.0;
        style.spacing.menu_margin = Margin::same(8);
        for (key, size) in [
            (TextStyle::Heading, 26.0),
            (TextStyle::Button, 15.0),
            (TextStyle::Body, 15.0),
            (TextStyle::Small, 13.0),
        ] {
            let face = if key == TextStyle::Heading {
                semibold()
            } else {
                FontFamily::Proportional
            };
            style.text_styles.insert(key, FontId::new(size, face));
        }
        style
            .text_styles
            .insert(TextStyle::Monospace, FontId::monospace(13.0));
    });
}

pub(super) fn card(ui: &Ui) -> Frame {
    let p = palette(ui);
    Frame::new()
        .fill(p.surface)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(12)
        .inner_margin(Margin::symmetric(16, 12))
}

pub(super) fn checkbox(ui: &mut Ui, checked: &mut bool, label: &str) -> egui::Response {
    selection(ui, checked, Some(label), false, true)
}

/// Сохраняет штатную обработку клавиатуры и доступность egui.
pub(super) fn selection(
    ui: &mut Ui,
    checked: &mut bool,
    label: Option<&str>,
    partial: bool,
    enabled: bool,
) -> egui::Response {
    let p = palette(ui);
    ui.scope(|ui| {
        let widgets = &mut ui.visuals_mut().widgets;
        if *checked || partial {
            for widget in [
                &mut widgets.inactive,
                &mut widgets.hovered,
                &mut widgets.active,
            ] {
                widget.bg_fill = PRIMARY;
                widget.bg_stroke = Stroke::NONE;
                widget.fg_stroke = Stroke::new(1.9, Color32::WHITE);
            }
            widgets.hovered.bg_fill = PRIMARY.lerp_to_gamma(Color32::WHITE, 0.13);
        } else {
            widgets.inactive.bg_stroke = Stroke::new(1.3, p.border.lerp_to_gamma(p.muted, 0.52));
        }
        let checkbox = match label {
            Some(text) => egui::Checkbox::new(checked, RichText::new(text).color(p.ink)),
            None => egui::Checkbox::without_text(checked),
        };
        ui.add_enabled(enabled, checkbox.indeterminate(partial))
    })
    .inner
}

pub(super) fn badge(ui: &mut Ui, label: &str, color: Color32) {
    Frame::new()
        .fill(palette(ui).surface.lerp_to_gamma(color, 0.11))
        .corner_radius(7)
        .inner_margin(Margin::symmetric(9, 4))
        .show(ui, |ui| {
            ui.label(RichText::new(label).size(13.0).color(color));
        });
}

pub(super) fn primary(label: &str) -> Button<'static> {
    Button::new((
        Icon::Upgrade.atom(Color32::WHITE),
        RichText::new(label)
            .color(Color32::WHITE)
            .family(semibold()),
    ))
    .min_size(vec2(0.0, 38.0))
    .fill(PRIMARY)
    .stroke(Stroke::NONE)
}

#[derive(Clone, Copy)]
pub(super) enum Icon {
    Overview,
    Package,
    Logs,
    Settings,
    Check,
    Upgrade,
    Gamepad,
    Application,
    Code,
    Refresh,
    Shield,
}

impl Icon {
    pub fn atom(self, color: Color32) -> Atom<'static> {
        Atom::paint(Vec2::splat(18.0), move |ui, args| {
            self.paint(ui, args.rect, color);
        })
    }

    /// Координаты значков заданы в сетке 20 × 20.
    pub fn paint(self, ui: &Ui, rect: Rect, color: Color32) {
        let painter = ui.painter();
        let k = rect.width() / 20.0;
        let at = |x: f32, y: f32| rect.min + vec2(x, y) * k;
        let stroke = Stroke::new(1.75 * k, color);
        let line = |points: &[(f32, f32)]| {
            painter.line(points.iter().map(|&(x, y)| at(x, y)).collect(), stroke);
        };
        match self {
            Self::Overview => {
                for (x, y) in [(2.0, 2.0), (12.0, 2.0), (2.0, 12.0), (12.0, 12.0)] {
                    painter.rect_stroke(
                        Rect::from_min_size(at(x, y), Vec2::splat(6.0 * k)),
                        1.5,
                        stroke,
                        StrokeKind::Middle,
                    );
                }
            }
            Self::Package => {
                line(&[
                    (2., 6.),
                    (10., 1.5),
                    (18., 6.),
                    (18., 14.),
                    (10., 18.5),
                    (2., 14.),
                    (2., 6.),
                    (10., 10.5),
                    (18., 6.),
                ]);
                line(&[(10., 10.5), (10., 18.)]);
                line(&[(6., 4.), (14., 8.)]);
            }
            Self::Logs => {
                painter.rect_stroke(
                    rect.shrink2(vec2(1.5, 3.0) * k),
                    2,
                    stroke,
                    StrokeKind::Middle,
                );
                line(&[(5., 7.), (8., 10.), (5., 13.)]);
                line(&[(10., 13.), (15., 13.)]);
            }
            Self::Settings => {
                for (y, x) in [(4., 7.), (10., 13.), (16., 8.)] {
                    line(&[(2., y), (x - 2., y)]);
                    line(&[(x + 2., y), (18., y)]);
                    painter.circle_stroke(at(x, y), 2.0 * k, stroke);
                }
            }
            Self::Upgrade => {
                line(&[(4., 9.), (10., 3.), (16., 9.)]);
                line(&[(10., 3.), (10., 14.)]);
                line(&[(3., 17.), (17., 17.)]);
            }
            Self::Check => line(&[(3., 10.), (8., 15.), (17., 5.)]),
            Self::Application => {
                painter.rect_stroke(
                    rect.shrink2(vec2(1.5, 2.5) * k),
                    2,
                    stroke,
                    StrokeKind::Middle,
                );
                line(&[(1.5, 7.), (18.5, 7.)]);
                painter.circle_filled(at(4.5, 4.8), 0.8 * k, color);
                painter.circle_filled(at(7.5, 4.8), 0.8 * k, color);
                line(&[(7., 12.), (9., 14.), (13., 10.)]);
            }
            Self::Gamepad => {
                line(&[
                    (6., 4.),
                    (14., 4.),
                    (16., 5.),
                    (17., 7.),
                    (18.5, 14.),
                    (18., 16.),
                    (16.5, 16.5),
                    (15., 16.),
                    (12.5, 13.),
                    (7.5, 13.),
                    (5., 16.),
                    (3.5, 16.5),
                    (2., 16.),
                    (1.5, 14.),
                    (3., 7.),
                    (4., 5.),
                    (6., 4.),
                ]);
                line(&[(4.7, 8.6), (8.5, 8.6)]);
                line(&[(6.6, 6.7), (6.6, 10.5)]);
                painter.circle_filled(at(12.4, 9.6), 1.0 * k, color);
                painter.circle_filled(at(14.5, 7.5), 1.0 * k, color);
            }
            Self::Code => {
                line(&[(6., 5.), (1., 10.), (6., 15.)]);
                line(&[(14., 5.), (19., 10.), (14., 15.)]);
                line(&[(12., 2.), (8., 18.)]);
            }
            Self::Refresh => {
                for sign in [1.0, -1.0] {
                    let points = (0..=20)
                        .map(|i| {
                            let angle = 0.2 + i as f32 * 0.13;
                            rect.center() + Vec2::angled(angle) * (7.5 * sign * k)
                        })
                        .collect();
                    painter.line(points, stroke);
                }
                line(&[(2.5, 8.), (2.5, 13.), (7., 13.)]);
                line(&[(17.5, 12.), (17.5, 7.), (13., 7.)]);
            }
            Self::Shield => {
                line(&[
                    (10., 1.5),
                    (17., 4.),
                    (17., 10.),
                    (15., 14.),
                    (10., 18.5),
                    (5., 14.),
                    (3., 10.),
                    (3., 4.),
                    (10., 1.5),
                ]);
                line(&[(6.5, 9.), (9.5, 12.), (14., 7.)]);
            }
        }
    }
}
