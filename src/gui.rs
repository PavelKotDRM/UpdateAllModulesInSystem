//! Графический интерфейс приложения на базе `egui`/`eframe`.

mod controller;
mod layout;
mod logs;
mod rendering;
mod selection;
mod state;
mod style;
#[cfg(test)]
mod ui_tests;
mod views;

use crate::app::{ModuleUpdateProgress, SelectionFilter, UpdateCancellation};
use crate::localization::Language;
use crate::model::{ModuleSnapshot, ModuleStatus};
use crate::repaint::{self, RepaintSender};
use crate::system;
use eframe::{App, Frame, egui};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;

#[derive(Debug)]
/// События, которыми фоновые задачи уведомляют GUI.
pub enum GuiEvent {
    /// Строка лога от процесса сканирования/обновления.
    Log(String),
    /// Обновление фазы конкретного модуля.
    ModuleProgress(ModuleUpdateProgress),
    /// Завершение сканирования с итоговым списком модулей.
    ScanFinished(Vec<ModuleSnapshot>),
    /// Прогресс сканирования модулей.
    ScanProgress {
        name: String,
        status: ModuleStatus,
        total: usize,
    },
    /// Завершение процесса обновления с итоговым сообщением.
    UpdateFinished(String),
    /// Результат попытки перезапуска с повышенными правами.
    ElevationFinished(Result<(), String>),
    /// Внутренний сбой фоновой задачи.
    TaskFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum GuiTab {
    #[default]
    Overview,
    Modules,
    Logs,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModuleSelectionState {
    None,
    Partial,
    All,
}

fn module_selection_state(selected_count: usize, total_count: usize) -> ModuleSelectionState {
    match (selected_count, total_count) {
        (0, _) => ModuleSelectionState::None,
        (selected, total) if selected == total => ModuleSelectionState::All,
        _ => ModuleSelectionState::Partial,
    }
}

#[derive(Debug, Default, PartialEq, Eq, Clone, Copy, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Default, PartialEq, Eq, Clone, Copy)]
enum ModuleFilter {
    #[default]
    Visible,
    All,
    Installed,
    Applications,
    Updates,
    Current,
    Managed,
    Issues,
    Selected,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum UpdateScope {
    Selected,
    All,
}

enum Task {
    Scan {
        results: Vec<(String, ModuleStatus)>,
        total: usize,
    },
    Update,
}

/// Состояние фильтров, которое сбрасывается при новом запуске.
#[derive(Default)]
struct View {
    tab: GuiTab,
    filter: ModuleFilter,
    query: String,
    log_query: String,
    expanded: BTreeSet<String>,
    pending: Option<UpdateScope>,
    summary: Option<String>,
}

/// Корневое состояние и контроллер GUI-приложения.
pub struct GuiApp {
    filter: SelectionFilter,
    config_path: Option<PathBuf>,
    language: Language,
    appearance: Appearance,
    events_tx: RepaintSender<GuiEvent>,
    events_rx: Receiver<GuiEvent>,
    modules: Vec<ModuleSnapshot>,
    logs: BTreeMap<String, Vec<String>>,
    task: Option<(Task, UpdateCancellation)>,
    auto_yes: bool,
    status_line: String,
    // Параметры запуска --language и --yes действуют только до закрытия окна.
    persisted_language: Language,
    persisted_auto_yes: bool,
    persisted_selection: Option<BTreeSet<String>>,
    persisted_update_selection: BTreeMap<String, BTreeSet<String>>,
    view: View,
    show_not_found: bool,
    show_up_to_date: bool,
    module_progress: BTreeMap<String, ModuleUpdateProgress>,
    elevation_pending: bool,
    close_after_elevation: bool,
}

impl App for GuiApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut Frame) {
        self.show_ui(ui);
    }
}

impl GuiApp {
    fn show_ui(&mut self, ui: &mut egui::Ui) {
        crate::localization::with_language(self.language, || {
            self.process_events();
            if self.close_after_elevation {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }

            self.show_navigation(ui);
            self.show_actions(ui);
            let margin = if ui.available_width() >= 700.0 {
                26
            } else {
                14
            };
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .inner_margin(margin)
                        .fill(style::palette(ui).background),
                )
                .show(ui, |ui| {
                    self.show_header(ui);
                    match self.view.tab {
                        GuiTab::Overview => self.show_overview_tab(ui),
                        GuiTab::Modules => self.show_modules_tab(ui),
                        GuiTab::Logs => self.show_logs_tab(ui),
                        GuiTab::Settings => self.show_settings_tab(ui),
                    }
                });
            self.show_confirmation(ui.ctx());
        });
    }
}

/// Запускает нативное GUI-приложение.
///
/// # Errors
/// Возвращает ошибку, если запуск `eframe` не удался.
pub fn launch_gui(
    filter: SelectionFilter,
    auto_yes: bool,
    language: Option<Language>,
    elevation_ready_file: Option<PathBuf>,
    elevation_state_file: Option<PathBuf>,
) -> anyhow::Result<()> {
    #[cfg(target_os = "windows")]
    system::detach_windows_console_if_needed();
    if let Some(path) = &elevation_state_file {
        system::validate_elevation_state_file(path)?;
    }
    if let Some(path) = &elevation_ready_file {
        system::validate_elevation_ready_file(path)?;
    }
    let native_options = repaint::stable_native_options();
    eframe::run_native(
        "UpdateAllModules",
        native_options,
        Box::new(move |creation_context| {
            let previous_modules = elevation_state_file
                .as_deref()
                .and_then(state::take_elevation_modules);
            let app = GuiApp::new(
                filter,
                auto_yes,
                language,
                &creation_context.egui_ctx,
                previous_modules,
            );
            if let Some(path) = &elevation_ready_file {
                fs::write(path, "ready")?;
            }
            Ok(Box::new(app))
        }),
    )
    .map_err(|error| anyhow::anyhow!(error.to_string()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn module_selection_state_distinguishes_none_partial_and_all() {
        assert_eq!(module_selection_state(0, 3), ModuleSelectionState::None);
        assert_eq!(module_selection_state(1, 3), ModuleSelectionState::Partial);
        assert_eq!(module_selection_state(3, 3), ModuleSelectionState::All);
    }

    #[test]
    fn split_module_log_extracts_module_and_uses_system_fallback() {
        assert_eq!(
            logs::split_module_log("[npm] [stdout] updated 2 packages"),
            ("npm".to_owned(), "[stdout] updated 2 packages".to_owned())
        );
        assert_eq!(
            logs::split_module_log("Обновление завершено"),
            ("system".to_owned(), "Обновление завершено".to_owned())
        );
    }
}
