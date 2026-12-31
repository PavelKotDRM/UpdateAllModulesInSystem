//! Навигация, состояние фоновой задачи и подтверждение плана установки.

use super::style::{self, Icon, SIDEBAR, palette};
use super::{GuiApp, GuiTab, Task, UpdateScope};
use crate::app::UpdatePhase;
use crate::localization::catalog;
use crate::system;
use egui::{
    Align, Align2, AtomExt, Button, Color32, Frame, Layout, Margin, Panel, ProgressBar, RichText,
    ScrollArea, Ui, Vec2, vec2,
};

impl GuiApp {
    pub(super) fn show_navigation(&mut self, ui: &mut Ui) {
        let compact = ui.available_width() < 875.0;
        let nav = if compact {
            Panel::top("tabs").exact_size(50.)
        } else {
            Panel::left("sidebar").exact_size(210.0)
        };
        nav.resizable(false)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(SIDEBAR)
                    .inner_margin(if compact { 8 } else { 14 }),
            )
            .show(ui, |ui| {
                let t = &catalog(self.language).gui;
                let subtle = Color32::from_rgb(182, 199, 226);
                let items = [
                    (GuiTab::Overview, t.tab_overview, Icon::Overview),
                    (GuiTab::Modules, t.tab_modules, Icon::Package),
                    (GuiTab::Logs, t.tab_logs, Icon::Logs),
                    (GuiTab::Settings, t.tab_settings, Icon::Settings),
                ];
                let layout = if compact {
                    Layout::left_to_right(Align::Center)
                } else {
                    Layout::top_down(Align::Min)
                };
                ui.with_layout(layout, |ui| {
                    let icons = !compact || ui.available_width() >= 610.0;
                    if compact {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.spacing_mut().button_padding.x = 8.0;
                    } else {
                        ui.add_space(9.0);
                        ui.horizontal(|ui| {
                            let (rect, _) =
                                ui.allocate_exact_size(Vec2::splat(34.0), egui::Sense::hover());
                            ui.painter().rect_filled(rect, 10, style::PRIMARY);
                            Icon::Upgrade.paint(ui, rect.shrink(5.5), Color32::WHITE);
                            ui.label(
                                RichText::new("UpdateAllModules")
                                    .size(16.0)
                                    .family(style::semibold())
                                    .color(Color32::WHITE),
                            );
                        });
                        ui.add_space(28.0);
                    }
                    ui.visuals_mut().widgets.hovered.weak_bg_fill = Color32::from_rgb(39, 55, 87);
                    ui.visuals_mut().widgets.hovered.bg_stroke = egui::Stroke::NONE;
                    for (tab, text, icon) in items {
                        let selected = self.view.tab == tab;
                        let color = if selected { Color32::WHITE } else { subtle };
                        let text = RichText::new(text).size(15.0).color(color);
                        let text = if selected {
                            text.family(style::semibold())
                        } else {
                            text
                        };
                        let mut button = if icons {
                            Button::new((
                                icon.atom(color),
                                text.atom_grow(!compact).atom_align(Align2::LEFT_CENTER),
                            ))
                        } else {
                            Button::new(text)
                        };
                        button = if selected {
                            button
                                .fill(Color32::from_rgb(49, 72, 122))
                                .stroke(egui::Stroke::NONE)
                        } else {
                            button.frame_when_inactive(false)
                        };
                        let width = if compact { 0.0 } else { ui.available_width() };
                        let response =
                            ui.add(button.min_size(vec2(width, if compact { 34.0 } else { 42.0 })));
                        if response.clicked() {
                            self.view.tab = tab;
                        }
                    }

                    if !compact {
                        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                            ui.add_space(3.0);
                            ui.label(
                                RichText::new(format!("v{}", crate::build_info::VERSION))
                                    .small()
                                    .color(subtle),
                            );
                            if !system::is_admin() && self.has_system_modules() {
                                self.elevation_button(ui, true);
                            }
                            ui.horizontal(|ui| {
                                let (rect, _) =
                                    ui.allocate_exact_size(Vec2::splat(18.), egui::Sense::hover());
                                Icon::Shield.paint(ui, rect, subtle);
                                ui.label(
                                    RichText::new(if system::is_admin() {
                                        t.admin
                                    } else {
                                        t.standard
                                    })
                                    .small()
                                    .color(subtle),
                                );
                            });
                        });
                    }
                });
            });
    }

    fn has_system_modules(&self) -> bool {
        self.modules
            .iter()
            .any(|module| module.requires_elevation && module.installed)
    }

    pub(super) fn elevation_button(&mut self, ui: &mut Ui, sidebar: bool) {
        let t = &catalog(self.language).gui;
        let mut button = Button::new(t.elevate);
        if sidebar {
            button = Button::new(RichText::new(t.elevate).size(13.0).color(Color32::WHITE))
                .fill(Color32::from_rgb(39, 55, 87))
                .stroke(egui::Stroke::NONE);
        }
        let response = ui
            .add_enabled(!self.busy(), button)
            .on_disabled_hover_text(t.wait_operation)
            .on_hover_text(t.restart_as_admin);
        if response.clicked() {
            self.start_elevated();
        }
    }

    pub(super) fn show_header(&mut self, ui: &mut Ui) {
        let t = &catalog(self.language).gui;
        let p = palette(ui);
        ui.horizontal(|ui| {
            let title = match self.view.tab {
                GuiTab::Overview if ui.available_width() > 560.0 => t.overview_title,
                GuiTab::Overview => t.tab_overview,
                GuiTab::Modules => t.tab_modules,
                GuiTab::Logs => t.tab_logs,
                GuiTab::Settings => t.tab_settings,
            };
            ui.heading(RichText::new(title).color(p.ink));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some((_, token)) = &self.task {
                    if ui
                        .add_enabled(
                            !token.is_cancelled(),
                            Button::new(RichText::new(t.cancel).color(p.red)),
                        )
                        .clicked()
                    {
                        self.cancel_task();
                    }
                    ui.spinner();
                } else if ui
                    .add_enabled(
                        !self.busy(),
                        Button::new((RichText::new(t.check_updates), Icon::Refresh.atom(p.accent)))
                            .min_size(vec2(0., 36.)),
                    )
                    .clicked()
                {
                    self.view.summary = None;
                    self.module_progress.clear();
                    self.start_scan();
                }
            });
        });

        let status = match &self.task {
            Some((Task::Update, token))
                if !token.is_cancelled() && !self.module_progress.is_empty() =>
            {
                let (done, total) = self.update_progress();
                crate::tr!(
                    self.language,
                    gui,
                    progress_summary,
                    completed = done,
                    total = total
                )
            }
            _ => self.status_line.clone(),
        };
        ui.add(egui::Label::new(RichText::new(&status).size(14.0).color(p.muted)).truncate())
            .on_hover_text(status);
        if let Some((task, _)) = &self.task {
            let (done, total) = match task {
                Task::Scan { results, total } => (results.len(), *total),
                Task::Update => self.update_progress(),
            };
            ui.add(
                ProgressBar::new(done as f32 / total.max(1) as f32)
                    .fill(style::PRIMARY)
                    .desired_height(5.0),
            );
        }

        if let Some(summary) = &self.view.summary {
            let mut dismiss = false;
            ui.horizontal_wrapped(|ui| {
                ui.label(summary);
                if ui.link(t.tab_logs).clicked() {
                    self.view.log_query.clear();
                    self.view.tab = GuiTab::Logs;
                }
                dismiss = ui.small_button("×").clicked();
            });
            if dismiss {
                self.view.summary = None;
            }
        }
        ui.add_space(12.0);
    }

    fn update_progress(&self) -> (usize, usize) {
        let done = self
            .module_progress
            .values()
            .filter(|progress| {
                matches!(
                    progress.phase,
                    UpdatePhase::Completed | UpdatePhase::Failed | UpdatePhase::Cancelled
                )
            })
            .count();
        (done, self.module_progress.len())
    }

    pub(super) fn show_actions(&mut self, ui: &mut Ui) {
        let (selected, total) = self.selection_totals();
        if total == 0
            || !matches!(self.view.tab, GuiTab::Modules | GuiTab::Overview)
            || matches!(self.task, Some((Task::Update, _)))
        {
            return;
        }
        let t = &catalog(self.language).gui;
        let p = palette(ui);
        let narrow = ui.available_width() < 610.0;
        Panel::bottom("actions")
            .exact_size(68.)
            .resizable(false)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(p.surface)
                    .inner_margin(Margin::symmetric(20, 14)),
            )
            .show(ui, |ui| {
                let count = crate::tr!(
                    self.language,
                    gui,
                    selected_packages_count,
                    selected = selected,
                    total = total
                );
                ui.horizontal(|ui| {
                    if narrow {
                        ui.label(RichText::new(format!("{selected} / {total}")).color(p.ink))
                            .on_hover_text(count);
                    } else {
                        ui.label(RichText::new(count).color(p.ink));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_enabled(
                                !self.busy() && selected > 0,
                                style::primary(t.update_selected),
                            )
                            .clicked()
                        {
                            self.view.pending = Some(UpdateScope::Selected);
                        }
                        if ui
                            .add_enabled(
                                !self.busy(),
                                Button::new(t.update_all).min_size(vec2(0., 38.)),
                            )
                            .clicked()
                        {
                            self.view.pending = Some(UpdateScope::All);
                        }
                    });
                });
            });
    }

    pub(super) fn show_confirmation(&mut self, ctx: &egui::Context) {
        let Some(scope) = self.view.pending else {
            return;
        };
        let plan = self.update_plan(scope);
        let t = &catalog(self.language).gui;
        let count = plan.iter().map(|m| m.updates.len()).sum::<usize>();
        let response = egui::Modal::new(egui::Id::unique("confirm_updates"))
            .frame(Frame::window(&ctx.global_style()).inner_margin(20))
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 88.).min(540.0));
                ui.label(
                    RichText::new(format!("{}  ·  {count}", t.review_title))
                        .size(21.)
                        .family(style::semibold()),
                );
                ui.label(if scope == UpdateScope::All {
                    t.review_all
                } else {
                    t.review_selected
                });
                ui.separator();
                ScrollArea::vertical()
                    .id_salt("plan")
                    .max_height((ctx.content_rect().height() - 338.0).clamp(64.0, 360.0))
                    .show(ui, |ui| {
                        for module in &plan {
                            ui.label(
                                RichText::new(module.display_name())
                                    .family(style::semibold())
                                    .color(palette(ui).accent),
                            );
                            if let Some(path) = module.checked_executable() {
                                ui.label(RichText::new(path).monospace().color(palette(ui).muted));
                            }
                            if module.name == crate::updaters::EPIC_NAME {
                                ui.colored_label(
                                    palette(ui).amber,
                                    crate::tr!(self.language, updater, epic_close_before),
                                );
                            }
                            for notice in &module.notices {
                                if let Some(hint) = notice.installation_hint() {
                                    ui.colored_label(palette(ui).amber, hint);
                                }
                            }
                            if !module.supports_package_selection {
                                ui.colored_label(
                                    palette(ui).amber,
                                    crate::tr!(
                                        self.language,
                                        gui,
                                        full_system_update_notice,
                                        count = module.updates.len()
                                    ),
                                );
                            }
                            if let [update] = module.updates.as_slice()
                                && crate::updaters::native_title(&module.name).is_some()
                                && update.name == module.display_name()
                            {
                                ui.label(
                                    RichText::new(format!(
                                        "{} → {}",
                                        update.current_version, update.available_version
                                    ))
                                    .monospace(),
                                );
                            } else {
                                for line in module.detail_lines() {
                                    ui.label(line);
                                }
                            }
                            ui.add_space(4.0);
                        }
                    });
                ui.separator();
                if system::should_warn_about_elevation()
                    && plan.iter().any(|m| m.requires_elevation)
                {
                    ui.colored_label(palette(ui).amber, t.elevation_warning);
                }
                if self.auto_yes_checkbox(ui) {
                    self.persist_state();
                }
                ui.add_space(5.0);
                ui.horizontal(|ui| {
                    if ui.button(t.cancel).clicked() {
                        self.view.pending = None;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_enabled(!self.busy() && count > 0, style::primary(t.install))
                            .clicked()
                        {
                            self.view.pending = None;
                            self.start_update(scope);
                        }
                    });
                });
            });
        if response.should_close() {
            self.view.pending = None;
        }
    }
}
