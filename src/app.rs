//! Оркестрация обнаружения модулей, отображения статусов и запуска обновлений.

mod discovery;

pub use crate::updater::UpdateCancellation;
pub use discovery::{SelectionFilter, discover_modules, discover_modules_with_progress};

use crate::model::{ModuleKind, ModuleSnapshot};
use crate::system;
use crate::updater::{Updater, UpdaterError, with_update_cancellation};
use crate::updaters::registry;
use comfy_table::{ContentArrangement, Table, presets::UTF8_FULL};
use std::collections::BTreeMap;
use std::sync::{
    Arc, Mutex,
    mpsc::{self, Sender},
};
use std::thread;

const MAX_PARALLEL_WORKERS: usize = 8;

/// Фаза выполнения обновления отдельного модуля.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdatePhase {
    /// Модуль поставлен в очередь на выполнение.
    Queued,
    /// Обновление модуля выполняется в данный момент.
    Running,
    /// Обновление завершено успешно.
    Completed,
    /// Обновление завершено с ошибкой.
    Failed,
    /// Обновление отменено до запуска модуля.
    Cancelled,
}

impl UpdatePhase {
    /// Возвращает локализованную подпись для CLI и GUI.
    pub fn label(&self) -> &'static str {
        let language = crate::localization::current_language();
        match self {
            Self::Queued => crate::tr!(language, app, phase_queued),
            Self::Running => crate::tr!(language, app, phase_running),
            Self::Completed => crate::tr!(language, app, phase_completed),
            Self::Failed => crate::tr!(language, app, phase_failed),
            Self::Cancelled => crate::tr!(language, app, phase_cancelled),
        }
    }
}

/// Событие прогресса по конкретному модулю.
#[derive(Debug, Clone)]
pub struct ModuleUpdateProgress {
    /// Имя модуля.
    pub module_name: String,
    /// Текущая фаза выполнения.
    pub phase: UpdatePhase,
    /// Последняя строка потокового вывода обновлятора.
    pub detail: Option<String>,
}

/// Рендерит снимки модулей в UTF-8 таблицу для CLI.
pub fn render_cli_table(modules: &[ModuleSnapshot], verbose: bool) -> String {
    let language = crate::localization::current_language();
    let mut table = Table::new();
    table.load_style(UTF8_FULL);
    table.set_content_arrangement(ContentArrangement::Dynamic);
    table.set_header(vec![
        crate::tr!(language, app, table_tool),
        crate::tr!(language, app, table_installed),
        crate::tr!(language, app, table_status),
        crate::tr!(language, app, table_updates),
    ]);

    for module in modules {
        table.add_row(vec![
            module.name.clone(),
            if module.installed {
                crate::tr!(language, app, yes).to_owned()
            } else {
                crate::tr!(language, app, no).to_owned()
            },
            module.status_label(),
            if module.updates.is_empty() {
                "-".to_owned()
            } else if module.name == "windows-update" {
                module
                    .updates
                    .iter()
                    .map(|u| u.display_name())
                    .collect::<Vec<_>>()
                    .join("\n")
            } else if verbose {
                let mut lines = module.detail_lines();
                if let Some(executable) = module.checked_executable() {
                    lines.insert(0, executable.to_owned());
                }
                if !module.supports_package_selection {
                    lines.insert(
                        0,
                        crate::tr!(language, app, full_update, packages = module.updates.len()),
                    );
                }
                lines.join("\n")
            } else if !module.supports_package_selection {
                crate::tr!(language, app, full_update, packages = module.updates.len())
            } else {
                module
                    .updates
                    .iter()
                    .map(|update| format!("{}→{}", update.display_name(), update.available_version))
                    .collect::<Vec<_>>()
                    .join(", ")
            },
        ]);
    }

    let mut rendered = table.to_string();
    for module in modules {
        for notice in &module.notices {
            rendered.push('\n');
            rendered.push_str(&format_module_log(&module.name, notice.label()));
        }
    }
    rendered
}

/// Формирует предупреждение, если обнаруженному менеджеру нужны повышенные
/// права, а текущий процесс ими не обладает.
pub fn summarize_elevation_warning(modules: &[ModuleSnapshot]) -> Option<String> {
    if system::is_admin() {
        return None;
    }

    let needs_privileges = modules
        .iter()
        .any(|module| module.requires_elevation && module.selected_packages() > 0);
    if !needs_privileges {
        return None;
    }

    Some(
        crate::tr!(
            crate::localization::current_language(),
            app,
            elevation_warning
        )
        .to_owned(),
    )
}

/// Запускает обновление модулей без явного канала прогресса.
///
/// Возвращает результаты только для фактически запущенных заданий; пропущенные
/// модули отражаются в логе.
///
/// # Panics
/// Паникует при аварийном завершении worker-потока.
pub fn run_updates(
    modules: &[ModuleSnapshot],
    force_yes: bool,
    log_sender: &Sender<String>,
) -> Vec<(String, Result<(), UpdaterError>)> {
    run_updates_with_progress(modules, force_yes, log_sender, None)
}

/// Запускает обновление модулей с передачей лога и событий прогресса.
///
/// Результаты фактически запущенных заданий возвращаются в порядке входного
/// списка. Пропущенные модули в результат не включаются, а ошибки отдельных
/// заданий представлены значениями [`UpdaterError`].
///
/// # Panics
/// Может паниковать при аварийном завершении worker-потоков.
///
pub fn run_updates_with_progress(
    modules: &[ModuleSnapshot],
    force_yes: bool,
    log_sender: &Sender<String>,
    progress_sender: Option<Sender<ModuleUpdateProgress>>,
) -> Vec<(String, Result<(), UpdaterError>)> {
    run_updates_with_progress_cancellable(
        modules,
        force_yes,
        log_sender,
        progress_sender,
        UpdateCancellation::default(),
    )
}

/// Запускает обновление с возможностью кооперативно остановить очередь заданий.
///
/// После [`UpdateCancellation::cancel`] задания, ещё не взятые рабочими потоками,
/// получают фазу [`UpdatePhase::Cancelled`]. Зарегистрированные дочерние процессы
/// завершаются принудительно. Для начавшейся замены файлов Epic и MSI Node.js
/// очередь ждёт выхода установщика. Результаты сохраняют порядок модулей.
///
/// # Panics
///
/// Может паниковать при poisoned mutex или аварийном завершении рабочего потока.
pub fn run_updates_with_progress_cancellable(
    modules: &[ModuleSnapshot],
    force_yes: bool,
    log_sender: &Sender<String>,
    progress_sender: Option<Sender<ModuleUpdateProgress>>,
    cancellation: UpdateCancellation,
) -> Vec<(String, Result<(), UpdaterError>)> {
    let language = crate::localization::current_language();
    let mut results = Vec::new();
    let mut handlers = registry()
        .into_iter()
        .map(|descriptor| (descriptor.updater.name().to_owned(), descriptor.updater))
        .collect::<BTreeMap<_, _>>();
    let mut serial_jobs = Vec::new();
    let mut parallel_jobs = Vec::new();

    for (index, module) in modules.iter().enumerate() {
        let selected_updates = selected_updates_for_module(module);

        if let Some(reason) = skip_update_reason(module, &selected_updates) {
            let _ = log_sender.send(format_module_log(
                &module.name,
                crate::tr!(language, app, skip_prefix, reason = reason),
            ));
            continue;
        }

        let Some(updater) = handlers.remove(&module.name) else {
            let outcome = Err(UpdaterError::Message(crate::tr!(
                language,
                app,
                updater_not_found,
                module = module.name
            )));
            send_progress(&progress_sender, &module.name, UpdatePhase::Failed);
            let _ = log_sender.send(format_module_log(
                &module.name,
                crate::tr!(
                    language,
                    app,
                    stage_error,
                    error = outcome.as_ref().err().unwrap()
                ),
            ));
            results.push((module.name.clone(), outcome));
            continue;
        };

        let job = UpdateJob {
            index,
            module_name: module.name.clone(),
            updater,
            selected_updates,
        };

        send_progress(&progress_sender, &module.name, UpdatePhase::Queued);

        // Системные менеджеры часто конфликтуют из-за блокировок пакетной базы,
        // поэтому их оставляем в одной последовательной очереди.
        if should_run_update_in_parallel(module) {
            parallel_jobs.push(job);
        } else {
            serial_jobs.push(job);
        }
    }

    let parallel_handle = (!parallel_jobs.is_empty()).then(|| {
        let log_sender = log_sender.clone();
        let progress_sender = progress_sender.clone();
        let cancellation = cancellation.clone();
        thread::spawn(move || {
            crate::localization::with_language(language, || {
                run_parallel_update_jobs(
                    parallel_jobs,
                    force_yes,
                    log_sender,
                    progress_sender,
                    cancellation,
                )
            })
        })
    });

    let serial_sender = log_sender.clone();
    let serial_progress_sender = progress_sender.clone();
    let serial_cancellation = cancellation.clone();
    let serial_handle = (!serial_jobs.is_empty()).then(|| {
        thread::spawn(move || {
            crate::localization::with_language(language, || {
                let mut completed = Vec::new();
                let mut jobs = serial_jobs.into_iter();
                while let Some(job) = jobs.next() {
                    if serial_cancellation.is_cancelled() {
                        cancel_queued_job(job, &serial_sender, &serial_progress_sender);
                        for queued_job in jobs {
                            cancel_queued_job(queued_job, &serial_sender, &serial_progress_sender);
                        }
                        break;
                    }
                    completed.push(run_update_job(
                        job,
                        force_yes,
                        &serial_sender,
                        serial_progress_sender.clone(),
                        &serial_cancellation,
                    ));
                }
                completed
            })
        })
    });

    let mut completed = parallel_handle
        .map(|handle| handle.join().expect("parallel update worker panicked"))
        .unwrap_or_default();

    if let Some(handle) = serial_handle {
        completed.extend(handle.join().expect("serial update worker panicked"));
    }

    completed.sort_by_key(|(index, _, _)| *index);
    results.extend(
        completed
            .into_iter()
            .map(|(_, module_name, outcome)| (module_name, outcome)),
    );

    for error in cancellation.take_termination_errors() {
        let _ = log_sender.send(format!("[system] {error}"));
    }

    results
}

struct UpdateJob {
    index: usize,
    module_name: String,
    updater: Box<dyn Updater>,
    selected_updates: Vec<crate::model::PackageUpdate>,
}

fn selected_updates_for_module(module: &ModuleSnapshot) -> Vec<crate::model::PackageUpdate> {
    if module.supports_package_selection {
        module
            .updates
            .iter()
            .filter(|update| update.selected)
            .cloned()
            .collect()
    } else {
        module.updates.clone()
    }
}

fn should_run_update_in_parallel(module: &ModuleSnapshot) -> bool {
    // pip может вызывать uv, npm и pnpm используют node. Системные менеджеры
    // способны заменять эти программы, пока ими пользуется другой обновлятор.
    module.kind == ModuleKind::Tool
        && crate::updaters::native_title(&module.name).is_none()
        && !(cfg!(windows) && module.name == "vscode-extensions")
        && !matches!(module.name.as_str(), "msys2" | "node" | "npm" | "pnpm")
}

fn run_update_job(
    job: UpdateJob,
    force_yes: bool,
    log_sender: &Sender<String>,
    progress_sender: Option<Sender<ModuleUpdateProgress>>,
    cancellation: &UpdateCancellation,
) -> (usize, String, Result<(), UpdaterError>) {
    let UpdateJob {
        index,
        module_name,
        updater,
        selected_updates,
    } = job;

    send_progress(&progress_sender, &module_name, UpdatePhase::Running);
    let _ = log_sender.send(format_module_log(
        &module_name,
        crate::tr!(crate::localization::current_language(), app, stage_start),
    ));

    let (module_log_tx, module_log_rx) = mpsc::channel::<String>();
    let forward_sender = log_sender.clone();
    let forward_module_name = module_name.clone();
    let forward_progress_sender = progress_sender.clone();
    // Каждый обновлятор пишет в свой канал, а здесь мы добавляем префикс модуля
    // и объединяем поток логов в общий канал UI/CLI.
    let forward_handle = thread::spawn(move || {
        while let Ok(message) = module_log_rx.recv() {
            let _ = forward_sender.send(format_module_log(&forward_module_name, &message));
            if let Some(sender) = &forward_progress_sender {
                let _ = sender.send(ModuleUpdateProgress {
                    module_name: forward_module_name.clone(),
                    phase: UpdatePhase::Running,
                    detail: Some(message),
                });
            }
        }
    });

    let outcome = with_update_cancellation(cancellation.clone(), || {
        crate::updater::check_cancellation()?;
        updater
            .apply_updates(force_yes, &selected_updates, &module_log_tx)
            .and_then(|()| crate::updater::check_cancellation())
            .and_then(|()| verify_selected_updates_applied(&*updater, &selected_updates))
    });
    drop(module_log_tx);
    let _ = forward_handle.join();

    if cancellation.is_cancelled() {
        send_progress(&progress_sender, &module_name, UpdatePhase::Cancelled);
        let _ = log_sender.send(format_module_log(
            &module_name,
            crate::tr!(
                crate::localization::current_language(),
                app,
                stage_cancelled
            ),
        ));
    } else {
        match &outcome {
            Ok(()) => {
                send_progress(&progress_sender, &module_name, UpdatePhase::Completed);
                let _ = log_sender.send(format_module_log(
                    &module_name,
                    crate::tr!(
                        crate::localization::current_language(),
                        app,
                        stage_completed
                    ),
                ));
            }
            Err(error) => {
                send_progress_with_detail(
                    &progress_sender,
                    &module_name,
                    UpdatePhase::Failed,
                    error.to_string(),
                );
                let _ = log_sender.send(format_module_log(
                    &module_name,
                    crate::tr!(
                        crate::localization::current_language(),
                        app,
                        stage_error,
                        error = error
                    ),
                ));
            }
        }
    }

    (index, module_name, outcome)
}

fn verify_selected_updates_applied(
    updater: &dyn Updater,
    selected_updates: &[crate::model::PackageUpdate],
) -> Result<(), UpdaterError> {
    // Некоторые winget-установщики (в частности Unity) устанавливают новую
    // версию успешно, но некоторое время оставляют старую запись в ARP.
    // У собственных обновляторов проверка версии входит в саму установку.
    // Повторный сетевой запрос здесь проверял бы уже другой релиз.
    if updater.name() == "winget" || crate::updaters::native_title(updater.name()).is_some() {
        return Ok(());
    }

    let remaining_updates = updater.check_updates()?;
    let remaining_names = selected_updates
        .iter()
        .filter(|selected| {
            remaining_updates
                .iter()
                .any(|remaining| remaining.selection_key() == selected.selection_key())
        })
        .map(crate::model::PackageUpdate::display_name)
        .collect::<Vec<_>>();

    if remaining_names.is_empty() {
        return Ok(());
    }

    Err(UpdaterError::Message(crate::tr!(
        crate::localization::current_language(),
        app,
        update_not_verified,
        updates = remaining_names.join(", ")
    )))
}

fn format_module_log(module_name: &str, message: impl AsRef<str>) -> String {
    format!("[{module_name}] {}", message.as_ref())
}

fn run_parallel_update_jobs(
    jobs: Vec<UpdateJob>,
    force_yes: bool,
    log_sender: Sender<String>,
    progress_sender: Option<Sender<ModuleUpdateProgress>>,
    cancellation: UpdateCancellation,
) -> Vec<(usize, String, Result<(), UpdaterError>)> {
    if jobs.is_empty() {
        return Vec::new();
    }

    let worker_count = worker_count_for(jobs.len());
    let jobs = Arc::new(Mutex::new(jobs));
    let (result_tx, result_rx) = mpsc::channel();
    let mut handles = Vec::with_capacity(worker_count);
    let language = crate::localization::current_language();

    for _ in 0..worker_count {
        let jobs = Arc::clone(&jobs);
        let result_sender = result_tx.clone();
        let worker_log_sender = log_sender.clone();
        let worker_progress_sender = progress_sender.clone();
        let worker_cancellation = cancellation.clone();
        handles.push(thread::spawn(move || {
            crate::localization::with_language(language, || {
                loop {
                    let next_job = {
                        let mut jobs = jobs.lock().expect("update jobs mutex poisoned");
                        if worker_cancellation.is_cancelled() {
                            for queued_job in jobs.drain(..) {
                                cancel_queued_job(
                                    queued_job,
                                    &worker_log_sender,
                                    &worker_progress_sender,
                                );
                            }
                            return;
                        }
                        jobs.pop()
                    };

                    let Some(job) = next_job else {
                        break;
                    };

                    let result = run_update_job(
                        job,
                        force_yes,
                        &worker_log_sender,
                        worker_progress_sender.clone(),
                        &worker_cancellation,
                    );
                    let _ = result_sender.send(result);
                }
            })
        }));
    }
    drop(result_tx);

    let mut results = result_rx.iter().collect::<Vec<_>>();
    for handle in handles {
        handle.join().expect("update worker panicked");
    }
    results.sort_by_key(|(index, _, _)| *index);
    results
}

fn cancel_queued_job(
    job: UpdateJob,
    log_sender: &Sender<String>,
    progress_sender: &Option<Sender<ModuleUpdateProgress>>,
) {
    send_progress(progress_sender, &job.module_name, UpdatePhase::Cancelled);
    let _ = log_sender.send(format_module_log(
        &job.module_name,
        crate::tr!(
            crate::localization::current_language(),
            app,
            stage_cancelled_before_start
        ),
    ));
}

fn send_progress(
    progress_sender: &Option<Sender<ModuleUpdateProgress>>,
    module_name: &str,
    phase: UpdatePhase,
) {
    if let Some(sender) = progress_sender {
        let _ = sender.send(ModuleUpdateProgress {
            module_name: module_name.to_owned(),
            phase,
            detail: None,
        });
    }
}

fn send_progress_with_detail(
    progress_sender: &Option<Sender<ModuleUpdateProgress>>,
    module_name: &str,
    phase: UpdatePhase,
    detail: String,
) {
    if let Some(sender) = progress_sender {
        let _ = sender.send(ModuleUpdateProgress {
            module_name: module_name.to_owned(),
            phase,
            detail: Some(detail),
        });
    }
}

fn worker_count_for(job_count: usize) -> usize {
    if job_count == 0 {
        return 0;
    }

    let available = thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(4);

    job_count.min(available).clamp(1, MAX_PARALLEL_WORKERS)
}

fn skip_update_reason(
    module: &ModuleSnapshot,
    selected_updates: &[crate::model::PackageUpdate],
) -> Option<&'static str> {
    let language = crate::localization::current_language();
    if !module.selected {
        return Some(crate::tr!(language, app, skip_not_selected));
    }

    if !module.installed {
        return Some(crate::tr!(language, app, skip_not_installed));
    }

    if matches!(module.status, crate::model::ModuleStatus::ManualCheck) {
        return Some(crate::tr!(language, model, status_manual_check));
    }
    if !module.status.has_updates() {
        return Some(crate::tr!(language, app, skip_no_updates));
    }

    if !module.updates.is_empty() && selected_updates.is_empty() {
        return Some(crate::tr!(language, app, skip_all_unselected));
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ModuleStatus, PackageUpdate};
    use crate::updaters::UpdaterDescriptor;

    struct FakeUpdater {
        name: &'static str,
        installed: bool,
        updates: Vec<PackageUpdate>,
        fail_message: Option<String>,
    }

    impl Updater for FakeUpdater {
        fn name(&self) -> &'static str {
            self.name
        }

        fn is_installed(&self) -> bool {
            self.installed
        }

        fn check_updates(&self) -> Result<Vec<PackageUpdate>, UpdaterError> {
            if let Some(message) = &self.fail_message {
                return Err(UpdaterError::Message(message.clone()));
            }
            Ok(self.updates.clone())
        }

        fn apply_updates(
            &self,
            _force_yes: bool,
            _selected_updates: &[PackageUpdate],
            _log_sender: &Sender<String>,
        ) -> Result<(), UpdaterError> {
            Ok(())
        }
    }

    fn make_descriptor(name: &'static str, kind: ModuleKind) -> UpdaterDescriptor {
        UpdaterDescriptor {
            updater: Box::new(FakeUpdater {
                name,
                installed: true,
                updates: Vec::new(),
                fail_message: None,
            }),
            kind,
            requires_elevation: false,
        }
    }

    #[test]
    fn includes_descriptor_respects_skip_and_only_flags() {
        let system = make_descriptor("winget", ModuleKind::System);
        let tool = make_descriptor("rustup", ModuleKind::Tool);
        let pip = make_descriptor("pip", ModuleKind::Python);
        let uv = make_descriptor("uv", ModuleKind::Python);

        let mut filter = SelectionFilter::default();
        assert!(filter.includes_descriptor(&system));
        assert!(filter.includes_descriptor(&tool));
        assert!(filter.includes_descriptor(&pip));
        assert!(filter.includes_descriptor(&uv));

        filter.skip_system = true;
        assert!(!filter.includes_descriptor(&system));
        assert!(filter.includes_descriptor(&tool));

        filter.skip_tools = true;
        assert!(!filter.includes_descriptor(&tool));

        filter.skip_python = true;
        assert!(!filter.includes_descriptor(&pip));
        assert!(!filter.includes_descriptor(&uv));

        filter = SelectionFilter::default();
        filter.only_tools = true;
        assert!(filter.includes_descriptor(&tool));
        assert!(!filter.includes_descriptor(&system));

        filter.only_tools = false;
        filter.only.insert("pip".to_owned());
        assert!(!filter.includes_descriptor(&tool));
        assert!(filter.includes_descriptor(&pip));
    }

    #[test]
    fn shared_runtimes_and_their_package_managers_use_the_serial_queue() {
        for (name, kind) in [
            ("winget", ModuleKind::System),
            ("pip", ModuleKind::Python),
            ("uv", ModuleKind::Python),
            ("node", ModuleKind::Tool),
            ("npm", ModuleKind::Tool),
            ("pnpm", ModuleKind::Tool),
            ("msys2", ModuleKind::Tool),
        ] {
            assert!(!should_run_update_in_parallel(&ModuleSnapshot::new(
                name, kind, false
            )));
        }
        assert!(should_run_update_in_parallel(&ModuleSnapshot::new(
            "rustup",
            ModuleKind::Tool,
            false
        )));
    }

    #[test]
    fn scan_updater_sets_not_found_when_not_installed() {
        let updater = FakeUpdater {
            name: "fake",
            installed: false,
            updates: Vec::new(),
            fail_message: None,
        };

        let snapshot = discovery::scan_updater(&updater, ModuleKind::Tool, false);
        assert!(!snapshot.installed);
        assert!(matches!(snapshot.status, ModuleStatus::NotFound));
    }

    #[test]
    fn scan_updater_sets_up_to_date_and_updates_available() {
        let up_to_date = FakeUpdater {
            name: "fake-up-to-date",
            installed: true,
            updates: Vec::new(),
            fail_message: None,
        };

        let snapshot = discovery::scan_updater(&up_to_date, ModuleKind::Tool, false);
        assert!(snapshot.installed);
        assert!(matches!(snapshot.status, ModuleStatus::UpToDate));

        let with_updates = FakeUpdater {
            name: "fake-with-updates",
            installed: true,
            updates: vec![PackageUpdate::new("pkg", "1.0", "1.1")],
            fail_message: None,
        };

        let snapshot = discovery::scan_updater(&with_updates, ModuleKind::Tool, false);
        assert!(matches!(snapshot.status, ModuleStatus::UpdatesAvailable(1)));
        assert_eq!(snapshot.updates.len(), 1);
    }

    #[test]
    fn epic_legacy_offer_is_separate_from_winget_installations_and_counts() {
        let mut winget = FakeUpdater {
            name: "winget",
            installed: true,
            updates: vec![PackageUpdate::new(
                "winget:Epic Games Launcher | EpicGames.EpicGamesLauncher",
                "0.139.0",
                "1.3.210.0",
            )],
            fail_message: None,
        };
        let manual = discovery::scan_updater(&winget, ModuleKind::System, true);
        assert!(matches!(manual.status, ModuleStatus::ManualCheck));
        assert!(!manual.can_update());
        assert!(manual.updates.is_empty());
        assert!(summarize_elevation_warning(std::slice::from_ref(&manual)).is_none());
        assert!(render_cli_table(&[manual], false).contains("Settings → About"));

        winget.updates.push(PackageUpdate::new(
            "winget:Epic Online Services | EpicGames.EpicOnlineServices",
            "5.7.0",
            "5.8.0",
        ));
        let mixed = discovery::scan_updater(&winget, ModuleKind::System, true);
        assert!(matches!(mixed.status, ModuleStatus::UpdatesAvailable(1)));
        assert_eq!(mixed.notices.len(), 1);
        assert_eq!(mixed.selected_packages(), 1);
        assert_eq!(mixed.updates.len(), 1);
        assert!(
            mixed.updates[0]
                .name
                .ends_with("EpicGames.EpicOnlineServices")
        );
        crate::localization::with_language(crate::localization::Language::Russian, || {
            let text = render_cli_table(&[mixed], true);
            assert!(text.contains("Проверить сейчас"));
            assert_eq!(text.matches("1.3.210.0").count(), 1);
        });
    }

    #[test]
    fn scan_updater_sets_error_status_on_failure() {
        let updater = FakeUpdater {
            name: "fake-error",
            installed: true,
            updates: Vec::new(),
            fail_message: Some("boom".to_owned()),
        };

        let snapshot = discovery::scan_updater(&updater, ModuleKind::Tool, false);
        assert!(matches!(snapshot.status, ModuleStatus::Error(_)));
        assert!(snapshot.status_label().contains("boom"));
    }

    #[test]
    fn run_updates_skips_ineligible_modules_and_reports_missing_handler() {
        let mut skipped_not_selected = ModuleSnapshot::new("m1", ModuleKind::Tool, false);
        skipped_not_selected.selected = false;
        skipped_not_selected.installed = true;
        skipped_not_selected.status = ModuleStatus::UpdatesAvailable(1);

        let mut skipped_not_installed = ModuleSnapshot::new("m2", ModuleKind::Tool, false);
        skipped_not_installed.selected = true;
        skipped_not_installed.installed = false;
        skipped_not_installed.status = ModuleStatus::UpdatesAvailable(1);

        let mut skipped_no_updates = ModuleSnapshot::new("m3", ModuleKind::Tool, false);
        skipped_no_updates.selected = true;
        skipped_no_updates.installed = true;
        skipped_no_updates.status = ModuleStatus::UpToDate;

        let mut missing_handler = ModuleSnapshot::new("missing-updater", ModuleKind::Tool, false);
        missing_handler.selected = true;
        missing_handler.installed = true;
        missing_handler.status = ModuleStatus::UpdatesAvailable(1);

        let modules = vec![
            skipped_not_selected,
            skipped_not_installed,
            skipped_no_updates,
            missing_handler,
        ];

        let (tx, rx) = std::sync::mpsc::channel::<String>();
        let results = run_updates(&modules, true, &tx);
        drop(tx);

        assert_eq!(results.len(), 1);
        assert_eq!(results[0].0, "missing-updater");
        assert!(results[0].1.is_err());

        let logs: Vec<String> = rx.iter().collect();
        assert!(
            logs.iter()
                .any(|line| line.contains("[m1]") && line.contains("module not selected"))
        );
        assert!(
            logs.iter()
                .any(|line| line.contains("[m2]") && line.contains("tool is not installed"))
        );
        assert!(
            logs.iter()
                .any(|line| line.contains("[m3]") && line.contains("no updates required"))
        );
        assert!(
            logs.iter().any(
                |line| line.contains("[missing-updater]") && line.contains("updater not found")
            )
        );
    }

    #[test]
    fn run_update_job_reports_running_and_completed_progress() {
        let updater: Box<dyn Updater> = Box::new(FakeUpdater {
            name: "fake",
            installed: true,
            updates: Vec::new(),
            fail_message: None,
        });
        let job = UpdateJob {
            index: 0,
            module_name: "fake".to_owned(),
            updater,
            selected_updates: vec![PackageUpdate::new("pkg", "1.0", "1.1")],
        };

        let (log_tx, _log_rx) = std::sync::mpsc::channel::<String>();
        let (progress_tx, progress_rx) = std::sync::mpsc::channel::<ModuleUpdateProgress>();

        let (_, module_name, result) = run_update_job(
            job,
            true,
            &log_tx,
            Some(progress_tx),
            &UpdateCancellation::default(),
        );

        assert_eq!(module_name, "fake");
        assert!(result.is_ok());

        let phases = progress_rx
            .iter()
            .map(|progress| progress.phase)
            .collect::<Vec<_>>();
        assert_eq!(phases, vec![UpdatePhase::Running, UpdatePhase::Completed]);
    }

    #[test]
    fn parallel_update_workers_use_the_selected_language() {
        let updater: Box<dyn Updater> = Box::new(FakeUpdater {
            name: "fake",
            installed: true,
            updates: Vec::new(),
            fail_message: Some("boom".to_owned()),
        });
        let job = UpdateJob {
            index: 0,
            module_name: "fake".to_owned(),
            updater,
            selected_updates: vec![PackageUpdate::new("pkg", "1.0", "1.1")],
        };
        let (log_tx, log_rx) = std::sync::mpsc::channel::<String>();

        let results =
            crate::localization::with_language(crate::localization::Language::Russian, || {
                run_parallel_update_jobs(
                    vec![job],
                    true,
                    log_tx,
                    None,
                    UpdateCancellation::default(),
                )
            });
        let logs = log_rx.into_iter().collect::<Vec<_>>();

        assert!(results[0].2.is_err());
        assert!(
            logs.iter()
                .any(|line| line.contains("Этап: запуск обновления"))
        );
        assert!(logs.iter().any(|line| line.contains("Этап: ошибка: boom")));
    }

    #[test]
    fn run_update_job_fails_when_selected_update_remains_available() {
        let updater: Box<dyn Updater> = Box::new(FakeUpdater {
            name: "fake",
            installed: true,
            updates: vec![PackageUpdate::new("pkg", "1.0", "1.1")],
            fail_message: None,
        });
        let job = UpdateJob {
            index: 0,
            module_name: "fake".to_owned(),
            updater,
            selected_updates: vec![PackageUpdate::new("pkg", "1.0", "1.1")],
        };

        let (log_tx, _log_rx) = std::sync::mpsc::channel::<String>();
        let (progress_tx, progress_rx) = std::sync::mpsc::channel::<ModuleUpdateProgress>();

        let (_, _, result) = run_update_job(
            job,
            true,
            &log_tx,
            Some(progress_tx),
            &UpdateCancellation::default(),
        );

        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("not confirmed by a follow-up check")
        );
        let phases = progress_rx
            .iter()
            .map(|progress| progress.phase)
            .collect::<Vec<_>>();
        assert_eq!(phases, vec![UpdatePhase::Running, UpdatePhase::Failed]);
    }

    #[test]
    fn run_update_job_accepts_successful_winget_install_with_stale_recheck() {
        let updater: Box<dyn Updater> = Box::new(FakeUpdater {
            name: "winget",
            installed: true,
            updates: vec![PackageUpdate::new(
                "winget:Unity",
                "6000.6.0f1",
                "6000.6.2f1",
            )],
            fail_message: None,
        });
        let job = UpdateJob {
            index: 0,
            module_name: "winget".to_owned(),
            updater,
            selected_updates: vec![PackageUpdate::new(
                "winget:Unity",
                "6000.6.0f1",
                "6000.6.2f1",
            )],
        };

        let (log_tx, _log_rx) = std::sync::mpsc::channel::<String>();
        let (progress_tx, progress_rx) = std::sync::mpsc::channel::<ModuleUpdateProgress>();

        let (_, _, result) = run_update_job(
            job,
            true,
            &log_tx,
            Some(progress_tx),
            &UpdateCancellation::default(),
        );

        assert!(result.is_ok());
        let phases = progress_rx
            .iter()
            .map(|progress| progress.phase)
            .collect::<Vec<_>>();
        assert_eq!(phases, vec![UpdatePhase::Running, UpdatePhase::Completed]);
    }

    #[test]
    fn cancelled_queued_job_reports_cancelled_progress() {
        let updater: Box<dyn Updater> = Box::new(FakeUpdater {
            name: "fake",
            installed: true,
            updates: Vec::new(),
            fail_message: None,
        });
        let job = UpdateJob {
            index: 0,
            module_name: "fake".to_owned(),
            updater,
            selected_updates: Vec::new(),
        };
        let (log_tx, log_rx) = std::sync::mpsc::channel();
        let (progress_tx, progress_rx) = std::sync::mpsc::channel();

        cancel_queued_job(job, &log_tx, &Some(progress_tx));
        drop(log_tx);

        assert_eq!(progress_rx.recv().unwrap().phase, UpdatePhase::Cancelled);
        assert!(log_rx.recv().unwrap().contains("cancelled before start"));
    }

    #[test]
    fn worker_count_is_limited() {
        assert_eq!(worker_count_for(0), 0);
        assert!(worker_count_for(1) >= 1);
        assert!(worker_count_for(128) <= MAX_PARALLEL_WORKERS);
    }

    #[test]
    fn package_selection_is_ignored_only_for_full_system_updaters() {
        let mut module = ModuleSnapshot::new("apt", ModuleKind::System, true);
        module.updates = vec![
            PackageUpdate::new("apt:first", "1.0", "2.0"),
            PackageUpdate::new("apt:second", "1.0", "2.0"),
        ];
        module.updates[1].selected = false;

        assert_eq!(selected_updates_for_module(&module).len(), 1);

        module.supports_package_selection = false;
        assert_eq!(selected_updates_for_module(&module).len(), 2);
    }
}
