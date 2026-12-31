//! Сбор, группировка и экспорт журналов GUI.
//!
//! Сообщения вида `[модуль] текст` группируются по имени модуля. Сообщения
//! без такого префикса относятся к группе `system`. Экспорт сохраняет все
//! группы в JSON-формате в буфер обмена.

use super::{GuiApp, style::card, views::search_box};
use crate::localization::catalog;
use egui::{Button, CollapsingHeader, ScrollArea, Ui};

impl GuiApp {
    pub(super) fn show_logs_tab(&mut self, ui: &mut Ui) {
        let t = &catalog(self.language).gui;
        search_box(ui, &mut self.view.log_query, t.search_logs, t.clear_search);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!self.logs.is_empty(), Button::new(t.export_logs))
                .clicked()
            {
                self.export_logs(ui.ctx());
            }
            ui.weak(crate::tr!(
                self.language,
                gui,
                module_count,
                count = self.logs.len()
            ));
            ui.weak(crate::tr!(
                self.language,
                gui,
                record_count,
                count = self.log_count()
            ));
        });

        let query = self.view.log_query.trim().to_lowercase();
        ScrollArea::vertical()
            .id_salt("logs")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let mut found = false;
                for (name, lines) in &self.logs {
                    let entire = query.is_empty() || name.to_lowercase().contains(&query);
                    // При обычном просмотре берём только видимый хвост журнала.
                    let filtered = (!entire).then(|| {
                        lines
                            .iter()
                            .filter(|line| line.to_lowercase().contains(&query))
                            .collect::<Vec<_>>()
                    });
                    let count = filtered.as_ref().map_or(lines.len(), Vec::len);
                    if count == 0 {
                        continue;
                    }
                    found = true;
                    card(ui).inner_margin(10).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        CollapsingHeader::new(format!("{name}  ·  {count}"))
                            .id_salt(("log", name, query.is_empty()))
                            .default_open(true)
                            .show(ui, |ui| {
                                const LIMIT: usize = 200;
                                let mut start = count.saturating_sub(LIMIT);
                                if start > 0 {
                                    let id = ui.make_persistent_id("all_entries");
                                    let mut all = ui.data_mut(|data| {
                                        data.get_temp::<bool>(id).unwrap_or_default()
                                    });
                                    if super::style::checkbox(ui, &mut all, t.show_more).changed() {
                                        ui.data_mut(|data| data.insert_temp(id, all));
                                    }
                                    if all {
                                        start = 0;
                                    } else {
                                        ui.weak(crate::tr!(
                                            self.language,
                                            gui,
                                            recent_entries,
                                            count = LIMIT
                                        ));
                                    }
                                }
                                for index in start..count {
                                    let line = filtered
                                        .as_ref()
                                        .map_or_else(|| &lines[index], |matches| matches[index]);
                                    ui.monospace(line.as_str());
                                }
                            });
                    });
                }
                if !found {
                    ui.label(if self.logs.is_empty() {
                        t.logs_empty
                    } else {
                        t.no_matches
                    });
                }
            });
    }

    pub(super) fn append_log(&mut self, message: String) {
        let (module, text) = split_module_log(&message);
        self.logs.entry(module).or_default().push(text);
    }

    pub(super) fn log_count(&self) -> usize {
        self.logs.values().map(Vec::len).sum()
    }

    pub(super) fn export_logs(&mut self, ctx: &egui::Context) {
        match serde_json::to_string_pretty(&self.logs) {
            Ok(logs_json) => {
                ctx.copy_text(logs_json);
                let message = crate::tr!(self.language, gui, logs_copied).to_owned();
                self.status_line = message.clone();
                self.append_log(format!("[system] {message}"));
            }
            Err(error) => {
                let message = crate::tr!(self.language, gui, error_export_logs, error = error);
                self.status_line = message.clone();
                self.append_log(crate::tr!(
                    self.language,
                    gui,
                    error_prefix,
                    error = message
                ));
            }
        }
    }
}

pub(super) fn split_module_log(message: &str) -> (String, String) {
    if let Some(rest) = message.strip_prefix('[')
        && let Some((module, text)) = rest.split_once("] ")
        && !module.is_empty()
    {
        return (module.to_owned(), text.to_owned());
    }

    ("system".to_owned(), message.to_owned())
}
