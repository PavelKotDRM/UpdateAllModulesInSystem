//! Обзор, список модулей, журналы и настройки.

use super::style::{Icon, badge, card, palette};
use super::{Appearance, GuiApp, ModuleFilter, Task, style};
use crate::localization::{Language, catalog};
use crate::model::ModuleStatus;
use crate::system;
use egui::{
    Align, Align2, Button, Color32, FontId, Layout, RichText, ScrollArea, Stroke, Ui, Vec2, vec2,
};

impl GuiApp {
    fn scan_results(&self, ui: &mut Ui, results: &[(String, ModuleStatus)]) {
        let t = &catalog(self.language).gui;
        let p = palette(ui);
        let mut visible = results
            .iter()
            .filter(|(name, status)| {
                self.show_not_found
                    || self.filter.only.contains(name)
                    || !matches!(status, ModuleStatus::NotFound)
            })
            .peekable();
        card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(t.scan_hint)
                    .family(style::semibold())
                    .size(18.),
            );
            if visible.peek().is_none() {
                ui.weak(t.status_scanning);
            }
            for (name, status) in visible {
                let color = match status {
                    ModuleStatus::NotFound => p.muted,
                    ModuleStatus::UpToDate => p.green,
                    ModuleStatus::ManualCheck => p.amber,
                    ModuleStatus::ManagedExternally(_) => p.purple,
                    ModuleStatus::Error(_) => p.red,
                    ModuleStatus::UpdatesAvailable(_) => p.accent,
                };
                let label = if matches!(status, ModuleStatus::Error(_)) {
                    crate::app::UpdatePhase::Failed.label().to_owned()
                } else {
                    status.label()
                };
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(name).family(style::semibold()));
                    badge(ui, &label, color);
                });
            }
        });
    }

    pub(super) fn show_overview_tab(&mut self, ui: &mut Ui) {
        let t = &catalog(self.language).gui;
        let p = palette(ui);
        // Учитываем высоту до ScrollArea, внутри область не ограничена по вертикали.
        let short = ui.available_height() < 390.;
        ScrollArea::vertical()
            .id_salt(("overview", self.task.is_some()))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if let Some((Task::Scan { results, .. }, _)) = &self.task {
                    self.scan_results(ui, results);
                    return;
                }
                if self.modules.is_empty() {
                    ui.add_space(28.0);
                    ui.vertical_centered(|ui| {
                        ui.label(t.empty_modules);
                    });
                    return;
                }

                let mut counts = [0_usize; 4];
                let mut attention = Vec::new();
                for (index, module) in self.modules.iter().enumerate() {
                    if !module.installed {
                        continue;
                    }
                    let Some(filter) = self.status_filter(module) else {
                        continue;
                    };
                    let Some(bucket) = OVERVIEW_FILTERS.iter().position(|f| *f == filter) else {
                        continue;
                    };
                    counts[bucket] += 1;
                    if filter != ModuleFilter::Current {
                        attention.push(index);
                    }
                }
                let installed = counts.iter().sum::<usize>();
                let colors = [p.accent, p.green, p.red, p.purple];
                let labels = [
                    t.stat_updates,
                    t.stat_current,
                    t.stat_issues,
                    t.stat_managed,
                ];
                if short {
                    card(ui)
                        .inner_margin(egui::Margin::symmetric(12, 6))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.spacing_mut().interact_size.y = 20.;
                            ui.allocate_ui_with_layout(
                                vec2(ui.available_width(), 44.),
                                Layout::right_to_left(Align::Center),
                                |ui| {
                                    if !attention.is_empty() && ui.link(t.all_modules).clicked() {
                                        self.show_modules(ModuleFilter::Visible);
                                    }
                                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                                        if let Some(filter) =
                                            overview_numbers(ui, counts, colors, labels, true)
                                        {
                                            self.show_modules(filter);
                                        }
                                    });
                                },
                            );
                        });
                } else {
                    card(ui).inner_margin(20).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let gap = if ui.available_width() < 660.0 {
                            6.
                        } else {
                            25.
                        };
                        ui.horizontal(|ui| {
                            if status_ring(ui, counts, colors, t.stat_installed) {
                                self.show_modules(ModuleFilter::Installed);
                            }
                            ui.add_space(gap);
                            if let Some(filter) =
                                overview_numbers(ui, counts, colors, labels, false)
                            {
                                self.show_modules(filter);
                            }
                        });
                    });
                    ui.add_space(10.0);
                }
                if attention.is_empty() {
                    ui.add_space(34.0);
                    ui.vertical_centered(|ui| {
                        if installed > 0 {
                            let (rect, _) =
                                ui.allocate_exact_size(Vec2::splat(52.), egui::Sense::hover());
                            ui.painter().circle_filled(
                                rect.center(),
                                26.,
                                p.surface.lerp_to_gamma(p.green, 0.13),
                            );
                            Icon::Check.paint(ui, rect.shrink(11.), p.green);
                        }
                        ui.label(
                            RichText::new(if installed == 0 {
                                t.no_installed
                            } else {
                                t.no_updates
                            })
                            .size(19.)
                            .strong(),
                        );
                        if ui.button(t.all_modules).clicked() {
                            self.show_modules(if installed == 0 {
                                ModuleFilter::All
                            } else {
                                ModuleFilter::Installed
                            });
                        }
                    });
                    return;
                }
                if !short {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(t.action_required)
                                .size(18.)
                                .strong()
                                .color(p.ink),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.link(t.all_modules).clicked() {
                                self.show_modules(ModuleFilter::Visible);
                            }
                        });
                    });
                }
                attention.sort_by_key(|&index| {
                    let module = &self.modules[index];
                    (!self.has_issue(module), !module.status.has_updates())
                });
                self.render_modules(ui, &attention);
            });
    }

    pub(super) fn show_modules_tab(&mut self, ui: &mut Ui) {
        if self.modules.is_empty()
            && let Some((Task::Scan { results, .. }, _)) = &self.task
        {
            ScrollArea::vertical()
                .id_salt("scan_modules")
                .show(ui, |ui| self.scan_results(ui, results));
            return;
        }
        let t = &catalog(self.language).gui;
        if search_box(ui, &mut self.view.query, t.search_modules, t.clear_search) {
            let query = self.view.query.trim().to_lowercase();
            if !query.is_empty() {
                for module in &self.modules {
                    if module
                        .updates
                        .iter()
                        .any(|u| super::selection::matches_package(u, &query))
                    {
                        self.view.expanded.insert(module.name.clone());
                    }
                }
            }
        }

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            let filters = [
                (ModuleFilter::Visible, t.filter_default),
                (ModuleFilter::All, t.filter_all),
                (ModuleFilter::Updates, t.filter_updates),
                (ModuleFilter::Issues, t.filter_issues),
                (ModuleFilter::Selected, t.filter_selected),
            ];
            let mut statuses = vec![
                (ModuleFilter::Installed, t.filter_installed),
                (ModuleFilter::Current, t.stat_current),
                (ModuleFilter::Managed, t.stat_managed),
            ];
            if self
                .modules
                .iter()
                .any(|m| m.installed && crate::updaters::native_title(&m.name).is_some())
                || self.view.filter == ModuleFilter::Applications
            {
                statuses.push((ModuleFilter::Applications, t.filter_applications));
            }
            if ui.available_width() < 740.0 {
                let selected = filters
                    .iter()
                    .chain(&statuses)
                    .find(|(f, _)| *f == self.view.filter);
                egui::ComboBox::from_id_salt("module_filter")
                    .width(170.0)
                    .selected_text(selected.map_or(t.filter_default, |(_, label)| *label))
                    .show_ui(ui, |ui| {
                        for (filter, label) in filters.into_iter().chain(statuses) {
                            ui.selectable_value(&mut self.view.filter, filter, label);
                        }
                    });
            } else {
                for (filter, label) in filters {
                    ui.selectable_value(&mut self.view.filter, filter, label);
                }
                let active = statuses.iter().find(|(f, _)| *f == self.view.filter);
                egui::ComboBox::from_id_salt("status_filter")
                    .width(150.)
                    .selected_text(active.map_or(t.status_menu, |(_, label)| *label))
                    .show_ui(ui, |ui| {
                        for (filter, label) in statuses {
                            ui.selectable_value(&mut self.view.filter, filter, label);
                        }
                    });
            }
            self.selection_menu(ui);
        });
        let visible = self.visible_indexes();
        ui.add_space(3.0);
        ScrollArea::vertical()
            .id_salt("modules")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if visible.is_empty() {
                    ui.label(t.empty_visible_modules);
                } else {
                    self.render_modules(ui, &visible);
                }
            });
    }

    fn visible_indexes(&self) -> Vec<usize> {
        let query = self.view.query.trim().to_lowercase();
        self.modules
            .iter()
            .enumerate()
            .filter(|(_, module)| self.matches_filter(module, &query))
            .map(|(index, _)| index)
            .collect()
    }

    fn selection_menu(&mut self, ui: &mut Ui) {
        let t = &catalog(self.language).gui;
        ui.add_enabled_ui(!self.busy(), |ui| {
            ui.menu_button(t.selection_menu, |ui| {
                let targets: Vec<_> = self
                    .visible_indexes()
                    .into_iter()
                    .filter(|&i| self.modules[i].can_update())
                    .collect();
                for (text, value) in [
                    (t.select_visible, Some(true)),
                    (t.deselect_visible, Some(false)),
                    (t.invert_selection, None),
                ] {
                    if ui
                        .add_enabled(!targets.is_empty(), Button::new(text))
                        .clicked()
                    {
                        for &i in &targets {
                            let module = &mut self.modules[i];
                            Self::set_module_selected(module, value.unwrap_or(!module.selected));
                        }
                        self.remember_selection(&targets);
                        self.persist_state();
                        ui.close();
                    }
                }
                if !targets.is_empty() {
                    ui.separator();
                    ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                        for index in targets {
                            let module = &mut self.modules[index];
                            let mut selected = module.selected;
                            if style::checkbox(ui, &mut selected, &module.name).changed() {
                                Self::set_module_selected(module, selected);
                                self.remember_selection(&[index]);
                                self.persist_state();
                            }
                        }
                    });
                }
            });
        });
    }

    pub(super) fn auto_yes_checkbox(&mut self, ui: &mut Ui) -> bool {
        let label = catalog(self.language).gui.auto_yes_setting;
        let changed = style::checkbox(ui, &mut self.auto_yes, label).changed();
        if changed {
            self.persisted_auto_yes = self.auto_yes;
        }
        changed
    }

    pub(super) fn show_settings_tab(&mut self, ui: &mut Ui) {
        let t = &catalog(self.language).gui;
        ScrollArea::vertical()
            .id_salt("preferences")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let previous_language = self.language;
                let previous_appearance = self.appearance;
                let mut changed = false;
                card(ui).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(t.display_options).size(18.).strong());
                    ui.horizontal_wrapped(|ui| {
                        ui.label(t.language_label);
                        for language in Language::ALL {
                            ui.selectable_value(
                                &mut self.language,
                                language,
                                language.native_name(),
                            );
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label(t.theme);
                        for (appearance, label) in [
                            (Appearance::System, t.theme_system),
                            (Appearance::Light, t.theme_light),
                            (Appearance::Dark, t.theme_dark),
                        ] {
                            ui.selectable_value(&mut self.appearance, appearance, label);
                        }
                    });
                    changed |=
                        style::checkbox(ui, &mut self.show_not_found, t.show_not_found).changed();
                    changed |=
                        style::checkbox(ui, &mut self.show_up_to_date, t.show_up_to_date).changed();
                });
                card(ui).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(t.update_options).size(18.).strong());
                    changed |= self.auto_yes_checkbox(ui);
                    if system::should_warn_about_elevation()
                        && self
                            .modules
                            .iter()
                            .any(|m| m.requires_elevation && m.installed)
                    {
                        ui.colored_label(palette(ui).amber, t.elevation_warning);
                        self.elevation_button(ui, false);
                    }
                });
                if previous_language != self.language {
                    self.persisted_language = self.language;
                    self.status_line = crate::tr!(
                        self.language,
                        gui,
                        language_changed,
                        language = self.language.native_name()
                    );
                    changed = true;
                }
                if previous_appearance != self.appearance {
                    style::configure(ui.ctx(), self.appearance);
                    changed = true;
                }
                if changed {
                    self.persist_state();
                }
                ui.weak(t.settings_saved);
                ui.add_space(5.0);
                card(ui).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.strong(format!(
                        "UpdateAllModules  ·  {}",
                        crate::tr!(
                            self.language,
                            gui,
                            version,
                            value = crate::build_info::VERSION
                        )
                    ));
                    egui::CollapsingHeader::new(t.build_details)
                        .id_salt("build_info")
                        .show(ui, |ui| {
                            for (section, entries) in crate::build_info::details(self.language) {
                                ui.strong(section);
                                for (label, value) in entries {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(label);
                                        ui.monospace(value);
                                    });
                                }
                                ui.add_space(5.);
                            }
                        });
                });
            });
    }
}

pub(super) fn search_box(ui: &mut Ui, query: &mut String, hint: &'static str, clear: &str) -> bool {
    ui.horizontal(|ui| {
        let width = ui.available_width() - 44.;
        let response = ui.add(
            egui::TextEdit::singleline(query)
                .hint_text(hint)
                .desired_width(width)
                .margin(egui::Margin::symmetric(12, 9)),
        );
        if ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
            response.request_focus();
        }
        let reset = ui
            .add_enabled(!query.is_empty(), Button::new("×").min_size(vec2(34., 34.)))
            .on_hover_text(clear)
            .clicked();
        if reset {
            query.clear();
            response.request_focus();
        }
        response.changed() || reset
    })
    .inner
}

const OVERVIEW_FILTERS: [ModuleFilter; 4] = [
    ModuleFilter::Updates,
    ModuleFilter::Current,
    ModuleFilter::Issues,
    ModuleFilter::Managed,
];

fn stat_clicked(ui: &Ui, response: egui::Response, label: &str, count: usize) -> bool {
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Button,
            ui.is_enabled(),
            format!("{label} · {count}"),
        )
    });
    if response.hovered() || response.has_focus() {
        ui.painter().rect_stroke(
            response.rect.expand(1.),
            5,
            Stroke::new(1.0, palette(ui).accent),
            egui::StrokeKind::Outside,
        );
    }
    response.clicked()
}

fn overview_numbers(
    ui: &mut Ui,
    counts: [usize; 4],
    colors: [Color32; 4],
    labels: [&str; 4],
    short: bool,
) -> Option<ModuleFilter> {
    let p = palette(ui);
    let four_columns_min = if short { 700.0 } else { 510.0 };
    let columns = if ui.available_width() < four_columns_min {
        2
    } else {
        4
    };
    let mut selected = None;
    ui.columns(columns, |cols| {
        for i in 0..4 {
            let col = &mut cols[i % columns];
            col.spacing_mut().item_spacing.y = 2.0;
            if !short && columns == 4 {
                col.add_space(24.);
            }
            let number = RichText::new(counts[i].to_string())
                .size(if short {
                    16.
                } else if columns == 4 {
                    30.
                } else {
                    21.
                })
                .family(style::semibold())
                .color(p.ink);
            let label = || RichText::new(labels[i]).size(13.5).color(p.muted);
            let mut rect = col
                .horizontal(|ui| {
                    let (dot, _) = ui.allocate_exact_size(Vec2::splat(9.0), egui::Sense::hover());
                    ui.painter().circle_filled(dot.center(), 4.5, colors[i]);
                    ui.add(egui::Label::new(number).selectable(false));
                    if short {
                        ui.add(egui::Label::new(label()).selectable(false));
                    }
                })
                .response
                .rect;
            if !short {
                rect = rect.union(col.add(egui::Label::new(label()).selectable(false)).rect);
                if columns == 2 && i < 2 {
                    col.add_space(5.);
                }
            }
            let id = col.scope_id().with(("overview_stat", i));
            let response = col.interact(rect, id, egui::Sense::click());
            if stat_clicked(col, response, labels[i], counts[i]) {
                selected = Some(OVERVIEW_FILTERS[i]);
            }
        }
    });
    selected
}

fn status_ring(ui: &mut Ui, values: [usize; 4], colors: [Color32; 4], label: &str) -> bool {
    use std::f32::consts::{FRAC_PI_2, TAU};
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(112.), egui::Sense::click());
    let p = palette(ui);
    let center = rect.center();
    let painter = ui.painter();
    let count = values.iter().sum::<usize>();
    let mut angle = -FRAC_PI_2;
    if count == 0 {
        painter.circle_stroke(center, 50.0, Stroke::new(9., p.border));
    }
    for (value, color) in values.into_iter().zip(colors) {
        if value == 0 {
            continue;
        }
        let arc = TAU * value as f32 / count as f32;
        let gap = if count == value {
            0.
        } else {
            0.065_f32.min(arc / 4.)
        };
        let steps = (arc * 20.).ceil() as usize;
        let points = (0..=steps)
            .map(|i| {
                let a = angle + gap + (arc - 2. * gap) * i as f32 / steps as f32;
                center + Vec2::angled(a) * 50.
            })
            .collect();
        painter.line(points, Stroke::new(9.0, color));
        angle += arc;
    }
    painter.text(
        center - vec2(0., 8.),
        Align2::CENTER_CENTER,
        count.to_string(),
        FontId::new(27., style::semibold()),
        p.ink,
    );
    painter.text(
        center + vec2(0., 16.),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(12.),
        p.muted,
    );
    stat_clicked(ui, response, label, count)
}
