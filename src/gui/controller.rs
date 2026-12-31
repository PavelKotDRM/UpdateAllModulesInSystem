//! Выполнение фоновых задач и обработка их результатов.

use super::state::{GuiState, load_gui_state, save_elevation_modules};
use super::{GuiApp, GuiEvent, Task, UpdateScope, View, style};
use crate::app::{
    ModuleUpdateProgress, SelectionFilter, UpdateCancellation, UpdatePhase,
    discover_modules_with_progress, run_updates_with_progress_cancellable,
};
use crate::localization::{Language, with_language};
use crate::model::{ModuleSnapshot, ModuleStatus};
use crate::repaint::RepaintSender;
use crate::{repaint, system};
use eframe::egui;
use std::collections::BTreeMap;
use std::fs;
use std::sync::mpsc;
use std::thread;

impl GuiApp {
    /// Восстанавливает настройки и начинает сканирование.
    pub fn new(
        filter: SelectionFilter,
        auto_yes: bool,
        language_override: Option<Language>,
        context: &egui::Context,
        previous_modules: Option<Vec<ModuleSnapshot>>,
    ) -> Self {
        let config_path = super::state::gui_state_path();
        let settings = load_gui_state(config_path.as_deref());
        let mut app = Self::from_state(
            context,
            filter,
            settings,
            previous_modules.unwrap_or_default(),
        );
        app.config_path = config_path;
        app.language = language_override.unwrap_or(app.language);
        app.auto_yes |= auto_yes;
        app.start_scan();
        app
    }

    pub(super) fn from_state(
        context: &egui::Context,
        filter: SelectionFilter,
        settings: GuiState,
        modules: Vec<ModuleSnapshot>,
    ) -> Self {
        let (events_tx, events_rx) = repaint::channel(context);
        let language = settings.language.unwrap_or_default();
        style::install_fonts(context);
        style::configure(context, settings.appearance);
        Self {
            filter,
            config_path: None,
            language,
            events_tx,
            events_rx,
            modules,
            appearance: settings.appearance,
            auto_yes: settings.auto_yes.unwrap_or_default(),
            persisted_auto_yes: settings.auto_yes.unwrap_or_default(),
            persisted_language: language,
            show_not_found: settings.show_not_found.unwrap_or_default(),
            show_up_to_date: settings.show_up_to_date.unwrap_or_default(),
            persisted_selection: settings
                .selected_modules
                .map(|names| names.into_iter().collect()),
            persisted_update_selection: settings
                .selected_updates
                .into_iter()
                .map(|(name, packages)| (name, packages.into_iter().collect()))
                .collect(),
            logs: BTreeMap::new(),
            task: None,
            status_line: crate::tr!(language, gui, status_waiting).to_owned(),
            view: View::default(),
            module_progress: BTreeMap::new(),
            elevation_pending: false,
            close_after_elevation: false,
        }
    }

    pub(super) fn busy(&self) -> bool {
        self.task.is_some() || self.elevation_pending
    }

    fn spawn_task(&self, work: impl FnOnce(RepaintSender<GuiEvent>) + Send + 'static) {
        let language = self.language;
        let sender = self.events_tx.clone();
        thread::spawn(move || {
            // Даже при панике рабочего потока кнопки должны снова стать доступны.
            let task =
                std::panic::AssertUnwindSafe(|| with_language(language, || work(sender.clone())));
            if std::panic::catch_unwind(task).is_err() {
                let _ = sender.send(GuiEvent::TaskFailed);
            }
        });
    }

    pub(super) fn start_scan(&mut self) {
        if self.busy() {
            return;
        }
        let cancellation = UpdateCancellation::default();
        self.task = Some((
            Task::Scan {
                results: Vec::new(),
                total: 0,
            },
            cancellation.clone(),
        ));
        self.status_line = crate::tr!(self.language, gui, status_scanning).to_owned();
        self.append_log(crate::tr!(self.language, gui, log_scan_started).to_owned());
        let filter = self.filter.clone();
        self.spawn_task(move |sender| {
            let modules = discover_modules_with_progress(&filter, cancellation, |module, total| {
                let _ = sender.send(GuiEvent::ScanProgress {
                    name: module.name.clone(),
                    status: module.status.clone(),
                    total,
                });
            });
            let _ = sender.send(GuiEvent::ScanFinished(modules));
        });
    }

    pub(super) fn start_update(&mut self, scope: UpdateScope) {
        if self.busy() {
            return;
        }
        let modules = self.update_plan(scope);
        if modules.is_empty() {
            self.status_line =
                crate::tr!(self.language, gui, summary_no_selected_updates).to_owned();
            return;
        }
        self.status_line = crate::tr!(self.language, gui, status_updating).to_owned();
        self.view.summary = None;
        self.module_progress.clear();
        let force_yes = self.auto_yes;
        let language = self.language;
        let cancellation = UpdateCancellation::default();
        self.task = Some((Task::Update, cancellation.clone()));
        self.spawn_task(move |sender| {
            let (log_tx, log_rx) = mpsc::channel::<String>();
            let (progress_tx, progress_rx) = mpsc::channel::<ModuleUpdateProgress>();
            let log_sender = sender.clone();
            let logs = thread::spawn(move || {
                for message in log_rx {
                    let _ = log_sender.send(GuiEvent::Log(message));
                }
            });
            let progress_sender = sender.clone();
            let events = thread::spawn(move || {
                for progress in progress_rx {
                    let _ = progress_sender.send(GuiEvent::ModuleProgress(progress));
                }
            });

            let results = run_updates_with_progress_cancellable(
                &modules,
                force_yes,
                &log_tx,
                Some(progress_tx),
                cancellation.clone(),
            );
            // Запоздалое событие Running не должно затирать итог следующей проверки.
            drop(log_tx);
            let _ = logs.join();
            let _ = events.join();
            let summary = if cancellation.is_cancelled() {
                crate::tr!(language, gui, summary_update_cancelled)
            } else if results.is_empty() {
                crate::tr!(language, gui, summary_no_selected_updates)
            } else if results.iter().all(|(_, result)| result.is_ok()) {
                crate::tr!(language, gui, summary_update_success)
            } else {
                crate::tr!(language, gui, summary_update_errors)
            };
            let _ = sender.send(GuiEvent::UpdateFinished(summary.to_owned()));
        });
    }

    pub(super) fn cancel_task(&mut self) {
        let Some((_, cancellation)) = &self.task else {
            return;
        };
        if cancellation.is_cancelled() {
            return;
        }
        cancellation.request_cancel();
        let cancellation = cancellation.clone();
        let sender = self.events_tx.clone();
        let language = self.language;
        self.status_line = crate::tr!(language, gui, status_cancel_requested).to_owned();
        self.append_log(crate::tr!(language, gui, log_cancel_requested).to_owned());
        // taskkill может ждать завершения дочерних процессов.
        thread::spawn(move || {
            with_language(language, || {
                for error in cancellation.cancel() {
                    let _ = sender.send(GuiEvent::Log(crate::tr!(
                        language,
                        gui,
                        log_cancel_error,
                        error = error
                    )));
                }
            })
        });
    }

    pub(super) fn start_elevated(&mut self) {
        if self.busy() {
            return;
        }

        let elevated_module_names = Self::elevated_module_names(&self.modules);
        if elevated_module_names.is_empty() {
            self.status_line =
                crate::tr!(self.language, gui, status_no_elevated_modules).to_owned();
            return;
        }

        let elevation_state_file = match save_elevation_modules(&self.modules) {
            Ok(path) => path,
            Err(error) => {
                let message =
                    crate::tr!(self.language, gui, error_save_scan_results, error = error);
                self.status_line = message.clone();
                self.append_log(crate::tr!(
                    self.language,
                    gui,
                    error_prefix,
                    error = message
                ));
                return;
            }
        };

        self.elevation_pending = true;
        self.status_line = crate::tr!(self.language, gui, status_request_elevation).to_owned();
        let sender = self.events_tx.clone();
        let language = self.language;
        thread::spawn(move || {
            crate::localization::with_language(language, || {
                let result =
                    system::restart_elevated(&elevated_module_names, &elevation_state_file)
                        .map_err(|error| error.to_string());
                if result.is_err() {
                    let _ = fs::remove_file(elevation_state_file);
                }
                let _ = sender.send(GuiEvent::ElevationFinished(result));
            });
        });
    }

    fn elevated_module_names(modules: &[ModuleSnapshot]) -> Vec<String> {
        modules
            .iter()
            .filter(|module| module.requires_elevation)
            .map(|module| module.name.clone())
            .collect()
    }

    fn finish_scan(&mut self, modules: Vec<ModuleSnapshot>) {
        if self
            .task
            .take()
            .is_some_and(|(_, token)| token.is_cancelled())
        {
            self.status_line = crate::tr!(self.language, gui, scan_cancelled).to_owned();
            self.append_log(self.status_line.clone());
            return;
        }
        for module in &modules {
            if let ModuleStatus::Error(message) = &module.status {
                self.append_log(format!("[{}] {message}", module.name));
            }
            for notice in &module.notices {
                self.append_log(format!("[{}] {}", module.name, notice.label()));
            }
        }
        self.modules = modules;
        self.module_progress
            .retain(|_, progress| progress.phase == UpdatePhase::Failed);
        self.apply_persisted_selection();
        self.status_line = crate::tr!(
            self.language,
            gui,
            status_scan_complete,
            modules = self
                .modules
                .iter()
                .filter(|module| module.installed)
                .count(),
            updates = self
                .modules
                .iter()
                .map(|module| module.updates.len())
                .sum::<usize>()
        );
        self.append_log(format!("[system] {}", self.status_line));
    }

    pub(super) fn process_events(&mut self) {
        while let Ok(event) = self.events_rx.try_recv() {
            match event {
                GuiEvent::Log(message) => self.append_log(message),
                GuiEvent::ModuleProgress(progress) => {
                    self.module_progress
                        .insert(progress.module_name.clone(), progress);
                }
                GuiEvent::ScanProgress {
                    name,
                    status,
                    total,
                } => {
                    if let Some((
                        Task::Scan {
                            results,
                            total: expected,
                        },
                        token,
                    )) = &mut self.task
                        && !token.is_cancelled()
                    {
                        *expected = total;
                        results.push((name, status));
                        self.status_line = crate::tr!(
                            self.language,
                            gui,
                            status_scan_progress,
                            completed = results.len(),
                            total = total
                        );
                    }
                }
                GuiEvent::ScanFinished(modules) => self.finish_scan(modules),
                GuiEvent::UpdateFinished(message) => {
                    self.task = None;
                    self.append_log(format!("[summary] {message}"));
                    self.view.summary = Some(message);
                    self.start_scan();
                }
                GuiEvent::TaskFailed => {
                    self.task = None;
                    self.module_progress.clear();
                    self.status_line = crate::tr!(self.language, gui, task_failed).to_owned();
                    self.append_log(self.status_line.clone());
                }
                GuiEvent::ElevationFinished(Ok(())) => {
                    self.elevation_pending = false;
                    self.close_after_elevation = true;
                    self.status_line =
                        crate::tr!(self.language, gui, status_elevated_success).to_owned();
                }
                GuiEvent::ElevationFinished(Err(error)) => {
                    self.elevation_pending = false;
                    let message = crate::tr!(self.language, gui, error_elevate, error = error);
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ModuleKind, ModuleStatus};

    #[test]
    fn selects_installed_and_missing_modules_that_require_elevation() {
        let mut missing_elevated = ModuleSnapshot::new("windows-update", ModuleKind::System, true);
        let mut installed_elevated = ModuleSnapshot::new("winget", ModuleKind::System, true);
        installed_elevated.installed = true;
        let missing_standard = ModuleSnapshot::new("npm", ModuleKind::Tool, false);
        missing_elevated.installed = false;

        assert_eq!(
            GuiApp::elevated_module_names(&[
                missing_elevated,
                installed_elevated,
                missing_standard,
            ]),
            vec!["windows-update", "winget"]
        );
    }

    #[test]
    fn cancelled_scan_preserves_previous_results() {
        let old = ModuleSnapshot::new("npm", ModuleKind::Tool, false);
        let mut app = GuiApp::from_state(
            &egui::Context::default(),
            SelectionFilter::default(),
            GuiState::default(),
            vec![old],
        );
        let token = UpdateCancellation::default();
        token.request_cancel();
        app.task = Some((
            Task::Scan {
                results: vec![("uv".to_owned(), ModuleStatus::UpToDate)],
                total: 2,
            },
            token,
        ));
        app.finish_scan(Vec::new());
        assert_eq!(app.modules[0].name, "npm");
        assert!(!app.busy());
    }

    #[test]
    fn rescan_replaces_old_results_and_logs_module_errors() {
        let old = ModuleSnapshot::new("npm", ModuleKind::Tool, false);
        let mut app = GuiApp::from_state(
            &egui::Context::default(),
            SelectionFilter::default(),
            GuiState::default(),
            vec![old],
        );
        let mut failed = ModuleSnapshot::new("winget", ModuleKind::System, true);
        failed.installed = true;
        failed.status = ModuleStatus::Error("unavailable".into());
        app.finish_scan(vec![failed]);
        assert_eq!(app.modules.len(), 1);
        assert_eq!(app.modules[0].name, "winget");
        assert_eq!(app.logs["winget"], ["unavailable"]);
    }
}
