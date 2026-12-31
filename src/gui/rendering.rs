//! Карточка модуля и выбор конкретных пакетов.

use super::style::{Icon, badge, card, palette, selection, semibold};
use super::{GuiApp, GuiTab, ModuleSelectionState, module_selection_state};
use crate::app::UpdatePhase;
use crate::localization::catalog;
use crate::model::{ModuleKind, ModuleNotice, ModuleSnapshot, ModuleStatus};
use egui::{Align, Button, Label, Layout, RichText, Ui, Vec2, vec2};

impl GuiApp {
    pub(super) fn render_modules(&mut self, ui: &mut Ui, indexes: &[usize]) {
        let mut changed = Vec::new();
        for &index in indexes {
            let id = self.modules[index].name.clone();
            ui.push_id(id, |ui| {
                if self.module_card(ui, index) {
                    changed.push(index);
                }
            });
        }
        if !changed.is_empty() {
            self.remember_selection(&changed);
            self.persist_state();
        }
    }

    fn module_card(&mut self, ui: &mut Ui, index: usize) -> bool {
        let t = &catalog(self.language).gui;
        let p = palette(ui);
        let editable = !self.busy();
        let module = &mut self.modules[index];
        let progress = self.module_progress.get(&module.name);
        let (icon, color) = match module.kind {
            ModuleKind::System => (Icon::Package, p.accent),
            ModuleKind::Tool if module.name == crate::updaters::EPIC_NAME => {
                (Icon::Gamepad, p.purple)
            }
            ModuleKind::Tool if crate::updaters::native_title(&module.name).is_some() => {
                (Icon::Application, p.accent)
            }
            ModuleKind::Tool => (Icon::Code, p.purple),
            ModuleKind::Python => (Icon::Code, p.green),
        };
        let expanded = self.view.expanded.contains(&module.name);
        let mut changed = false;
        card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let wide = ui.available_width() >= 625.0;
            ui.horizontal(|ui| {
                if module.can_update() {
                    let state =
                        module_selection_state(module.selected_packages(), module.updates.len());
                    let mut all = state == ModuleSelectionState::All;
                    let response = selection(
                        ui,
                        &mut all,
                        None,
                        state == ModuleSelectionState::Partial,
                        editable,
                    )
                    .on_hover_text(&module.name);
                    if response.changed() {
                        Self::set_module_selected(module, all);
                        changed = true;
                    }
                } else {
                    ui.allocate_space(Vec2::splat(ui.spacing().interact_size.y));
                }

                if wide {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(36.0), egui::Sense::hover());
                    ui.painter()
                        .rect_filled(rect, 9, p.surface.lerp_to_gamma(color, 0.1));
                    icon.paint(ui, rect.shrink(8.0), color);
                }

                let width = (ui.available_width() - if wide { 344. } else { 190. }).max(92.);
                ui.allocate_ui_with_layout(vec2(width, 40.), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing.y = 2.;
                    ui.add(
                        Label::new(
                            RichText::new(module.display_name())
                                .size(16.)
                                .family(semibold())
                                .color(p.ink),
                        )
                        .truncate(),
                    )
                    .on_hover_text(&module.name);
                    ui.label(
                        RichText::new(module.category_label())
                            .small()
                            .color(p.muted),
                    );
                });

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !module.updates.is_empty() {
                        let count = module.updates.len();
                        let label = if wide || !module.can_update() {
                            crate::tr!(self.language, gui, update_details, count = count)
                        } else {
                            format!("{} / {count}", module.selected_packages())
                        };
                        let arrow = if expanded { "−" } else { "+" };
                        if ui
                            .add(Button::new(
                                RichText::new(format!("{label}   {arrow}")).color(p.accent),
                            ))
                            .clicked()
                        {
                            if expanded {
                                self.view.expanded.remove(&module.name);
                            } else {
                                self.view.expanded.insert(module.name.clone());
                            }
                        }
                    }

                    if let Some(progress) = progress {
                        let color = match progress.phase {
                            UpdatePhase::Running => p.accent,
                            UpdatePhase::Queued | UpdatePhase::Cancelled => p.amber,
                            UpdatePhase::Completed => p.green,
                            UpdatePhase::Failed => p.red,
                        };
                        badge(ui, progress.phase.label(), color);
                    } else {
                        match &module.status {
                            ModuleStatus::NotFound => badge(
                                ui,
                                crate::tr!(self.language, model, status_not_found),
                                p.muted,
                            ),
                            ModuleStatus::Error(_) => badge(ui, UpdatePhase::Failed.label(), p.red),
                            ModuleStatus::UpToDate => badge(ui, &module.status_label(), p.green),
                            ModuleStatus::ManualCheck => badge(ui, &module.status_label(), p.amber),
                            ModuleStatus::ManagedExternally(_) => {
                                badge(ui, t.stat_managed, p.purple)
                            }
                            ModuleStatus::UpdatesAvailable(_) if !module.can_update() => {
                                badge(ui, t.manual, p.amber)
                            }
                            ModuleStatus::UpdatesAvailable(_) if wide => {
                                let label = crate::tr!(
                                    self.language,
                                    gui,
                                    selected_packages_count,
                                    selected = module.selected_packages(),
                                    total = module.updates.len()
                                );
                                ui.label(RichText::new(label).small().color(p.muted));
                            }
                            _ => {}
                        }
                    }
                });
            });

            let issue = matches!(module.status, ModuleStatus::Error(_))
                || progress.is_some_and(|p| p.phase == UpdatePhase::Failed);
            match &module.status {
                ModuleStatus::Error(message) => {
                    ui.colored_label(p.red, detail(message));
                    if module.name == crate::updaters::EPIC_NAME {
                        ui.hyperlink_to(t.epic_guide, t.epic_guide_url);
                    }
                }
                ModuleStatus::ManagedExternally(_) => {
                    ui.colored_label(p.muted, module.status_label());
                }
                ModuleStatus::NotFound if module.name == "pip" => {
                    ui.colored_label(p.muted, module.status_label());
                }
                ModuleStatus::UpdatesAvailable(_) if !module.can_update() => {
                    ui.colored_label(p.amber, module.status_label());
                }
                _ => {}
            }
            for notice in &module.notices {
                let highlight = match notice {
                    ModuleNotice::EpicLauncherNative {
                        available: None, ..
                    }
                    | ModuleNotice::NativeApplication {
                        available: None, ..
                    } => p.green,
                    ModuleNotice::EpicLauncherNative { running: false, .. }
                    | ModuleNotice::WingetDelegated { .. } => p.accent,
                    ModuleNotice::NativeApplication { .. }
                        if notice.installation_hint().is_none() =>
                    {
                        p.accent
                    }
                    _ => p.amber,
                };
                egui::Frame::new()
                    .fill(p.surface.lerp_to_gamma(highlight, 0.08))
                    .corner_radius(8)
                    .inner_margin(
                        if matches!(notice, ModuleNotice::NativeApplication { .. }) {
                            9
                        } else {
                            12
                        },
                    )
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        if let ModuleNotice::NativeApplication {
                            product,
                            winget_id,
                            current,
                            available,
                            ..
                        } = notice
                        {
                            ui.spacing_mut().item_spacing.y = 4.0;
                            ui.spacing_mut().interact_size.y = 19.0;
                            ui.horizontal_wrapped(|ui| {
                                if product != module.display_name() {
                                    ui.label(RichText::new(product).family(semibold()));
                                }
                                ui.label(RichText::new(current).monospace().color(p.ink));
                                if let Some(target) = available {
                                    ui.colored_label(p.muted, "→");
                                    ui.label(
                                        RichText::new(target).monospace().strong().color(p.green),
                                    );
                                }
                                ui.colored_label(p.muted, "·");
                                let source = if matches!(
                                    module.name.as_str(),
                                    "docker-desktop" | "visual-studio" | "wsl"
                                ) {
                                    t.app_command
                                } else {
                                    t.publisher_channel
                                };
                                ui.label(RichText::new(source).color(p.muted))
                                    .on_hover_text(winget_id);
                            });
                            if let Some(hint) = notice.installation_hint() {
                                ui.label(RichText::new(hint).color(p.ink));
                            }
                        } else {
                            ui.label(RichText::new(notice.label()).color(p.ink));
                        }
                        if matches!(notice, ModuleNotice::EpicLauncherLegacy { .. }) {
                            ui.hyperlink_to(t.epic_guide, t.epic_guide_url);
                        }
                    });
            }
            if let Some(progress) = progress
                && let Some(message) = &progress.detail
            {
                ui.label(RichText::new(detail(message)).small().color(if issue {
                    p.red
                } else {
                    p.muted
                }));
            }
            if issue && self.logs.contains_key(&module.name) && ui.link(t.open_logs).clicked() {
                self.view.log_query = module.name.clone();
                self.view.tab = GuiTab::Logs;
            }

            if !module.updates.is_empty() && !module.supports_package_selection {
                ui.colored_label(
                    p.amber,
                    crate::tr!(
                        self.language,
                        gui,
                        full_system_update_notice,
                        count = module.updates.len()
                    ),
                );
            }
            if expanded && !module.updates.is_empty() {
                ui.separator();
                changed |= package_list(ui, module, editable);
            }
        });
        changed
    }
}

fn package_list(ui: &mut Ui, module: &mut ModuleSnapshot, editable: bool) -> bool {
    let p = palette(ui);
    let prefix = format!("{}:", module.name);
    let selectable = module.can_update() && module.supports_package_selection;
    let mut changed = false;
    for update in &mut module.updates {
        let name = update.display_name();
        let name = name.strip_prefix(&prefix).unwrap_or(&name);
        ui.horizontal_wrapped(|ui| {
            if selectable {
                changed |=
                    selection(ui, &mut update.selected, Some(name), false, editable).changed();
            } else {
                ui.label(name);
            }
            if module.name != "windows-update" {
                ui.label(
                    RichText::new(&update.current_version)
                        .monospace()
                        .color(p.muted),
                );
                let (rect, _) = ui.allocate_exact_size(vec2(14., 12.), egui::Sense::hover());
                ui.painter().arrow(
                    rect.left_center(),
                    vec2(14., 0.),
                    egui::Stroke::new(1.3, p.muted),
                );
                ui.label(
                    RichText::new(&update.available_version)
                        .monospace()
                        .color(p.green),
                );
            }
        });
    }
    if changed {
        module.selected = module.updates.iter().any(|update| update.selected);
    }
    changed
}

fn detail(message: &str) -> String {
    let message = message
        .strip_prefix("[stdout] ")
        .or_else(|| message.strip_prefix("[stderr] "))
        .unwrap_or(message);
    let mut chars = message.chars();
    let mut short: String = chars.by_ref().take(240).collect();
    if chars.next().is_some() {
        short.push('…');
    }
    short
}
