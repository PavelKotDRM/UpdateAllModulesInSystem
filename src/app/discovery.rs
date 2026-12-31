//! Параллельное обнаружение зарегистрированных обновляторов.
//!
//! Модуль применяет [`SelectionFilter`] до запуска проверок и возвращает
//! [`ModuleSnapshot`] в порядке реестра независимо от порядка завершения потоков.

use super::worker_count_for;
use crate::model::{ModuleKind, ModuleNotice, ModuleSnapshot, ModuleStatus};
use crate::updater::{UpdateCancellation, Updater, UpdaterError, with_update_cancellation};
use crate::updaters::{UpdaterDescriptor, scan_registry};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

/// Фильтр выбора модулей для сканирования и обновления.
#[derive(Debug, Clone, Default)]
pub struct SelectionFilter {
    /// Исключить системные менеджеры.
    pub skip_system: bool,
    /// Исключить инструменты Python-пакетов (`pip` и `uv`).
    pub skip_python: bool,
    /// Исключить инструменты разработки и собственные обновляторы приложений.
    pub skip_tools: bool,
    /// Включить только инструменты разработки и собственные обновляторы приложений.
    pub only_tools: bool,
    /// Явный список имен модулей для включения.
    pub only: BTreeSet<String>,
}

impl SelectionFilter {
    /// Проверяет, должен ли дескриптор участвовать в сканировании.
    pub fn includes_descriptor(&self, descriptor: &UpdaterDescriptor) -> bool {
        if self.only_tools && descriptor.kind != ModuleKind::Tool {
            return false;
        }

        if self.skip_system && descriptor.kind == ModuleKind::System {
            return false;
        }

        if self.skip_python && descriptor.kind == ModuleKind::Python {
            return false;
        }

        if self.skip_tools && descriptor.kind == ModuleKind::Tool {
            return false;
        }

        if !self.only.is_empty() && !self.only.contains(descriptor.updater.name()) {
            return false;
        }

        true
    }
}

/// Выполняет параллельное сканирование модулей с учетом фильтра.
///
/// Возвращает снимки в стабильном порядке реестра, хотя проверки выполняются
/// параллельно.
///
/// # Panics
/// Может паниковать при `poisoned mutex` или аварийном завершении worker-потока.
///
pub fn discover_modules(filter: &SelectionFilter) -> Vec<ModuleSnapshot> {
    discover_modules_with_progress(filter, UpdateCancellation::default(), |_, _| {})
}

/// Передаёт готовые снимки по одному, итог возвращает в порядке реестра.
pub fn discover_modules_with_progress(
    filter: &SelectionFilter,
    cancellation: UpdateCancellation,
    mut report_progress: impl FnMut(&ModuleSnapshot, usize),
) -> Vec<ModuleSnapshot> {
    // В общем сканировании WinGet сам вернёт astral-sh.uv.
    let query_winget_for_uv =
        !filter.skip_system && filter.only.contains("uv") && !filter.only.contains("winget");
    let scan_jobs = scan_registry(query_winget_for_uv)
        .into_iter()
        .enumerate()
        .filter(|(_, descriptor)| filter.includes_descriptor(descriptor))
        .collect::<Vec<_>>();

    if scan_jobs.is_empty() {
        return Vec::new();
    }

    let expected_results = scan_jobs.len();
    let worker_count = worker_count_for(expected_results);
    let scan_jobs = Arc::new(Mutex::new(scan_jobs));
    let (result_tx, result_rx) = mpsc::channel::<(usize, ModuleSnapshot)>();
    let mut handles = Vec::with_capacity(worker_count);
    let language = crate::localization::current_language();

    for _ in 0..worker_count {
        let jobs = Arc::clone(&scan_jobs);
        let result_sender = result_tx.clone();
        let cancellation = cancellation.clone();
        handles.push(thread::spawn(move || {
            while !cancellation.is_cancelled() {
                let next_job = {
                    let mut jobs = jobs.lock().expect("scan jobs mutex poisoned");
                    jobs.pop()
                };

                let Some((index, descriptor)) = next_job else {
                    break;
                };

                let snapshot = crate::localization::with_language(language, || {
                    with_update_cancellation(cancellation.clone(), || {
                        scan_updater(
                            &*descriptor.updater,
                            descriptor.kind,
                            descriptor.requires_elevation,
                        )
                    })
                });
                let _ = result_sender.send((index, snapshot));
            }
        }));
    }
    drop(result_tx);

    // Сканирование идет параллельно, но наружу возвращаем стабильный порядок реестра.
    let mut modules = Vec::with_capacity(expected_results);
    for result in result_rx {
        report_progress(&result.1, expected_results);
        modules.push(result);
    }
    for handle in handles {
        handle.join().expect("scan worker panicked");
    }
    modules.sort_by_key(|(index, _)| *index);
    let mut snapshots = modules
        .into_iter()
        .map(|(_, snapshot)| snapshot)
        .collect::<Vec<_>>();
    reconcile_native(&mut snapshots);
    snapshots
}

// Сопоставляем лишь штатные пути после разрешения ссылок. Соседние копии
// из nvm, fnm, Scoop, магазинов и комплекта других приложений независимы.
fn reconcile_tool(
    tool: &mut ModuleSnapshot,
    winget: &mut ModuleSnapshot,
    delegated: &mut BTreeSet<String>,
) {
    let Some(update) = tool.updates.iter().find(|update| {
        let Some(path) = update.checked_executable.as_deref() else {
            return false;
        };
        match (tool.name.as_str(), update.name.as_str()) {
            ("rustup", "rustup:rustup") => path
                .to_ascii_lowercase()
                .ends_with(r"\.cargo\bin\rustup.exe"),
            ("node", "node") => crate::updaters::windows_node_path(path),
            _ => false,
        }
    }) else {
        return;
    };
    let current_matches = |row: &crate::model::PackageUpdate| {
        crate::updaters::same_native_version(&row.current_version, &update.current_version)
    };
    let matches_id = |row: &crate::model::PackageUpdate, id: &str| {
        crate::updaters::winget_id(row).is_some_and(|s| s.eq_ignore_ascii_case(id))
    };
    // Индекс Node содержит и Current. Если WinGet явно опознал LTS с другой
    // целью, сохраняем его маршрут и не ставим поверх него Current.
    if tool.name == "node"
        && winget.updates.iter().any(|row| {
            matches_id(row, "OpenJS.NodeJS.LTS")
                && current_matches(row)
                && !crate::updaters::same_native_version(
                    &row.available_version,
                    &update.available_version,
                )
        })
    {
        tool.updates.clear();
        tool.status = ModuleStatus::ManagedExternally(Some("winget".into()));
        return;
    }
    winget.updates.retain(|row| {
        let id_matches = if tool.name == "node" {
            matches_id(row, "OpenJS.NodeJS") || matches_id(row, "OpenJS.NodeJS.LTS")
        } else {
            matches_id(row, "Rustlang.Rustup")
        };
        if !id_matches || !current_matches(row) {
            return true;
        }
        delegated.insert(
            if tool.name == "node" {
                "Node.js"
            } else {
                "rustup"
            }
            .to_owned(),
        );
        false
    });
}

// Сначала ждём результатов всех выбранных проверок. Если собственный модуль
// пропущен, не поддерживает установленную редакцию или завершился с ошибкой,
// WinGet остаётся доступен. Совпадения по одной лишь строке названия недостаточно.
fn reconcile_native(modules: &mut [ModuleSnapshot]) {
    let Some(index) = modules.iter().position(|m| m.name == "winget") else {
        return;
    };
    let (left, rest) = modules.split_at_mut(index);
    let Some((winget, right)) = rest.split_first_mut() else {
        return;
    };
    if !matches!(
        winget.status,
        ModuleStatus::ManualCheck | ModuleStatus::UpdatesAvailable(_)
    ) {
        return;
    }

    let mut delegated = BTreeSet::new();
    for module in left.iter_mut().chain(right).filter(|m| {
        m.installed
            && matches!(
                m.status,
                ModuleStatus::UpToDate | ModuleStatus::UpdatesAvailable(_)
            )
    }) {
        if module.name == crate::updaters::EPIC_NAME {
            winget
                .notices
                .retain(|n| !matches!(n, ModuleNotice::EpicLauncherLegacy { .. }));
            winget
                .updates
                .retain(|u| !crate::updaters::winget_is_non_legacy_launcher(u));
            continue;
        }
        if matches!(module.name.as_str(), "node" | "rustup") {
            reconcile_tool(module, winget, &mut delegated);
            continue;
        }
        if crate::updaters::native_title(&module.name).is_none() {
            continue;
        }
        for notice in &module.notices {
            let ModuleNotice::NativeApplication {
                product,
                winget_id,
                current,
                ..
            } = notice
            else {
                continue;
            };
            winget.updates.retain(|row| {
                let Some(id) = crate::updaters::winget_id(row) else {
                    return true;
                };
                if !id.eq_ignore_ascii_case(winget_id)
                    || !crate::updaters::same_native_version(current, &row.current_version)
                {
                    return true;
                }
                delegated.insert(product.clone());
                false
            });
        }
    }
    if !delegated.is_empty() {
        winget.notices.push(ModuleNotice::WingetDelegated {
            applications: delegated.into_iter().collect(),
        });
    }
    winget.status = scan_status(winget.updates.len(), &winget.notices);
}

fn scan_status(count: usize, notices: &[ModuleNotice]) -> ModuleStatus {
    match count {
        0 if notices
            .iter()
            .any(|n| matches!(n, ModuleNotice::EpicLauncherLegacy { .. })) =>
        {
            ModuleStatus::ManualCheck
        }
        0 => ModuleStatus::UpToDate,
        count => ModuleStatus::UpdatesAvailable(count),
    }
}

/// Сканирует один обновлятор и преобразует ошибку проверки в
/// [`ModuleStatus::Error`].
pub fn scan_updater(
    updater: &dyn Updater,
    kind: ModuleKind,
    requires_elevation: bool,
) -> ModuleSnapshot {
    let mut snapshot = ModuleSnapshot::new(updater.name(), kind, requires_elevation);
    snapshot.supports_package_selection = updater.supports_package_selection();

    if !updater.is_installed() {
        snapshot.status = ModuleStatus::NotFound;
        snapshot.installed = false;
        return snapshot;
    }

    snapshot.installed = true;
    match updater.check_with_notices(&mut snapshot.notices) {
        Ok(mut updates) => {
            if updater.name() == "winget" {
                updates.retain(|update| {
                    if let Some(notice) = crate::updaters::winget_notice(update) {
                        snapshot.notices.push(notice);
                        return false;
                    }
                    true
                });
            }
            snapshot.status = scan_status(updates.len(), &snapshot.notices);
            snapshot.updates = updates;
        }
        Err(UpdaterError::NotInstalled) => {
            snapshot.status = ModuleStatus::NotFound;
            snapshot.installed = false;
        }
        Err(UpdaterError::ManagedExternally(manager)) => {
            snapshot.status = ModuleStatus::ManagedExternally(manager.map(str::to_owned));
        }
        Err(error) => {
            snapshot.status = ModuleStatus::Error(error.to_string());
        }
    }

    snapshot
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::PackageUpdate;
    use crate::updaters::EPIC_NAME;

    const EPIC: &str = "winget:Epic Games Launcher | EpicGames.EpicGamesLauncher";

    fn winget() -> ModuleSnapshot {
        let mut m = ModuleSnapshot::new("winget", ModuleKind::System, true);
        m.installed = true;
        m.status = ModuleStatus::ManualCheck;
        m.notices.push(ModuleNotice::EpicLauncherLegacy {
            current: "0.137.0".into(),
            legacy: "1.3.210.0".into(),
        });
        m
    }

    fn native(available: bool) -> ModuleSnapshot {
        let mut m = ModuleSnapshot::new(EPIC_NAME, ModuleKind::Tool, false);
        m.installed = true;
        if available {
            m.updates.push(PackageUpdate::new(
                "Epic Games Launcher",
                "0.137.0",
                "0.139.0",
            ));
        }
        m.notices.push(ModuleNotice::EpicLauncherNative {
            current: "0.137.0".into(),
            available: available.then(|| "0.139.0".to_owned()),
            running: false,
        });
        m.status = scan_status(m.updates.len(), &m.notices);
        m
    }

    #[test]
    fn native_epic_check_replaces_manual_hint_without_adding_a_fake_update() {
        for available in [true, false] {
            let mut modules = [winget(), native(available)];
            reconcile_native(&mut modules);
            assert!(modules[0].notices.is_empty());
            assert!(matches!(modules[0].status, ModuleStatus::UpToDate));
            assert_eq!(modules[1].can_update(), available);
            assert_eq!(modules[1].selected_packages(), usize::from(available));
            if !available {
                assert!(matches!(modules[1].status, ModuleStatus::UpToDate));
            }
            let table = crate::app::render_cli_table(&modules, false);
            assert!(table.contains("0.137.0"));
            assert!(!table.contains("1.3.210.0"));
        }
    }

    #[test]
    fn duplicate_preview_is_removed_but_legacy_and_services_are_preserved() {
        let mut manager = winget();
        manager.updates = vec![
            PackageUpdate::new(EPIC, "0.137.0", "0.139.0"),
            PackageUpdate::new(EPIC, "1.3.209.0", "1.3.210.0"),
            PackageUpdate::new(
                "winget:Epic Online Services | EpicGames.EpicOnlineServices",
                "0.1.0",
                "0.2.0",
            ),
        ];
        manager.status = ModuleStatus::UpdatesAvailable(3);
        let mut modules = [native(true), manager];
        reconcile_native(&mut modules);
        assert!(matches!(
            modules[1].status,
            ModuleStatus::UpdatesAvailable(2)
        ));
        assert_eq!(modules[1].selected_packages(), 2);
        assert_eq!(modules[1].updates[0].current_version, "1.3.209.0");
        assert!(modules[1].updates[1].name.contains("EpicOnlineServices"));
        assert_eq!(modules[0].selected_packages(), 1);
    }

    #[test]
    fn failed_skipped_or_missing_epic_still_shows_legacy_warning() {
        let mut modules = vec![winget()];
        reconcile_native(&mut modules);
        assert_eq!(modules[0].notices.len(), 1);
        let mut missing = ModuleSnapshot::new(EPIC_NAME, ModuleKind::Tool, false);
        modules.push(missing.clone());
        reconcile_native(&mut modules);
        assert_eq!(modules[0].notices.len(), 1);
        missing.installed = true;
        missing.status = ModuleStatus::Error("unavailable".into());
        modules[1] = missing;
        reconcile_native(&mut modules);
        assert!(matches!(modules[0].status, ModuleStatus::ManualCheck));
        assert_eq!(modules[0].notices.len(), 1);
        assert!(!modules.iter().any(ModuleSnapshot::can_update));
    }

    #[test]
    fn epic_adapter_is_independent_of_system_managers() {
        let adapter = crate::updaters::registry()
            .into_iter()
            .find(|d| d.updater.name() == EPIC_NAME)
            .unwrap();
        assert!(!adapter.requires_elevation);
        let mut filter = SelectionFilter {
            skip_system: true,
            ..Default::default()
        };
        assert!(filter.includes_descriptor(&adapter));
        filter.skip_tools = true;
        assert!(!filter.includes_descriptor(&adapter));
        filter.skip_tools = false;
        filter.only.insert("winget".into());
        assert!(!filter.includes_descriptor(&adapter));
    }

    const APPLICATIONS: [(&str, &str); 10] = [
        ("vscode", "Microsoft.VisualStudioCode"),
        ("git-for-windows", "Git.Git"),
        ("visual-studio", "Microsoft.VisualStudio.2022.Community"),
        ("wsl", "Microsoft.WSL"),
        ("telegram-desktop", "Telegram.TelegramDesktop"),
        ("vlc", "VideoLAN.VLC"),
        ("wireshark", "WiresharkFoundation.Wireshark"),
        ("bruno", "Bruno.Bruno"),
        ("bitwarden", "Bitwarden.Bitwarden"),
        ("docker-desktop", "Docker.DockerDesktop"),
    ];

    fn application(name: &str, id: &str, available: bool) -> ModuleSnapshot {
        let mut m = ModuleSnapshot::new(name, ModuleKind::Tool, false);
        let title = crate::updaters::native_title(name).unwrap();
        m.installed = true;
        if available {
            m.updates.push(PackageUpdate::new(title, "7.6.0", "7.7.0"));
        }
        m.notices.push(ModuleNotice::NativeApplication {
            product: title.into(),
            winget_id: id.into(),
            current: "7.6.0".into(),
            available: available.then(|| "7.7.0".to_owned()),
            busy: false,
        });
        m.status = scan_status(m.updates.len(), &m.notices);
        m
    }

    fn manager_for(id: &str) -> ModuleSnapshot {
        let mut m = ModuleSnapshot::new("winget", ModuleKind::System, true);
        m.installed = true;
        m.status = ModuleStatus::UpdatesAvailable(1);
        m.updates.push(PackageUpdate::new(
            format!("winget:App | {id}"),
            "7.6",
            "7.7.0",
        ));
        m
    }

    #[test]
    fn native_channels_own_one_copy_per_matching_package_even_with_a_stale_winget_offer() {
        let mut modules = vec![manager_for(APPLICATIONS[0].1)];
        for (i, (name, id)) in APPLICATIONS.into_iter().enumerate() {
            if i != 0 {
                modules[0]
                    .updates
                    .extend(manager_for(&id.to_uppercase()).updates);
            }
            modules.push(application(name, id, true));
        }
        modules[0].status = ModuleStatus::UpdatesAvailable(APPLICATIONS.len());
        reconcile_native(&mut modules);
        assert!(modules[0].updates.is_empty());
        assert!(matches!(modules[0].status, ModuleStatus::UpToDate));
        assert_eq!(
            modules
                .iter()
                .map(ModuleSnapshot::selected_packages)
                .sum::<usize>(),
            APPLICATIONS.len()
        );
        let [ModuleNotice::WingetDelegated { applications }] = &modules[0].notices[..] else {
            panic!()
        };
        assert_eq!(applications.len(), APPLICATIONS.len());
        let table = crate::app::render_cli_table(&modules, true);
        assert!(!table.contains("winget:App"));
        assert!(table.contains("VLC media player"));
        reconcile_native(&mut modules);
        assert_eq!(modules[0].notices.len(), 1);
        for (name, id) in APPLICATIONS {
            let mut modules = [application(name, id, false), manager_for(id)];
            reconcile_native(&mut modules);
            assert!(!modules.iter().any(ModuleSnapshot::can_update));
            assert!(matches!(modules[1].status, ModuleStatus::UpToDate));
        }
    }

    #[test]
    fn no_claim_for_a_different_copy_edition_unknown_version_or_truncated_id() {
        let mut manager = manager_for("Microsoft.VisualStudioCode");
        for (id, version) in [
            ("Microsoft.VisualStudioCode.Insiders", "7.6"),
            ("Microsoft.VisualStudioCode", "7.5"),
            ("Microsoft.VisualStudioCode", "Unknown"),
            ("Microsoft.VisualStudio…", "7.6"),
            ("Microsoft.VisualStudio.2022.Enterprise", "7.6"),
        ] {
            manager.updates.push(PackageUpdate::new(
                format!("winget:Visual Studio Code | {id}"),
                version,
                "7.8",
            ));
        }
        manager.updates.push(PackageUpdate::new(
            "winget:Visual Studio Code",
            "7.6",
            "7.8",
        ));
        let mut modules = [
            manager,
            application("vscode", "Microsoft.VisualStudioCode", true),
            application(
                "visual-studio",
                "Microsoft.VisualStudio.2022.Community",
                false,
            ),
        ];
        reconcile_native(&mut modules);
        assert!(matches!(
            modules[0].status,
            ModuleStatus::UpdatesAvailable(6)
        ));
        assert_eq!(modules[0].selected_packages(), 6);
        assert!(modules[0].updates[0].name.ends_with("Insiders"));
    }

    #[test]
    fn failed_disabled_and_stopped_modules_preserve_winget_and_legacy_warning() {
        for (name, id) in APPLICATIONS {
            let mut modules = vec![manager_for(id)];
            reconcile_native(&mut modules);
            assert_eq!(modules[0].selected_packages(), 1);
            let mut app = application(name, id, false);
            for status in [
                ModuleStatus::Error("unavailable".into()),
                ModuleStatus::NotFound,
                ModuleStatus::ManagedExternally(Some("Docker Desktop".into())),
            ] {
                app.status = status;
                let mut both = [modules[0].clone(), app.clone()];
                reconcile_native(&mut both);
                assert_eq!(both[0].selected_packages(), 1);
                assert!(both[0].notices.is_empty());
            }
            modules[0].notices = winget().notices;
            modules.push(application(name, id, true));
            reconcile_native(&mut modules);
            assert!(matches!(modules[0].status, ModuleStatus::ManualCheck));
            assert!(!modules[0].can_update());
            assert_eq!(modules[0].notices.len(), 2);
        }
    }

    #[test]
    fn all_application_adapters_use_the_same_filters_and_run_serially() {
        let registry = crate::updaters::registry();
        for (name, _) in APPLICATIONS {
            let entry = registry.iter().find(|d| d.updater.name() == name).unwrap();
            let module = ModuleSnapshot::new(name, entry.kind, entry.requires_elevation);
            assert!(!super::super::should_run_update_in_parallel(&module));
            let mut filter = SelectionFilter {
                only_tools: true,
                skip_system: true,
                ..Default::default()
            };
            assert!(filter.includes_descriptor(entry));
            filter.only_tools = false;
            filter.skip_system = false;
            filter.only.insert("winget".into());
            assert!(!filter.includes_descriptor(entry));
            filter.only.insert(name.into());
            assert!(filter.includes_descriptor(entry));
            filter.skip_tools = true;
            assert!(!filter.includes_descriptor(entry));
        }
    }

    fn tool(name: &str, package: &str, path: &str) -> ModuleSnapshot {
        let mut m = ModuleSnapshot::new(name, ModuleKind::Tool, false);
        m.installed = true;
        m.status = ModuleStatus::UpdatesAvailable(1);
        let mut update = PackageUpdate::new(package, "7.6.0", "7.7.0");
        update.checked_executable = Some(path.to_owned());
        m.updates.push(update);
        m
    }

    #[test]
    fn rustup_toolchains_and_version_manager_copies_remain_independent() {
        for (name, package, id, path, owns) in [
            (
                "rustup",
                "rustup:rustup",
                "Rustlang.Rustup",
                r"C:\Users\Example\.cargo\bin\rustup.exe",
                true,
            ),
            (
                "rustup",
                "rustup:stable",
                "Rustlang.Rustup",
                r"C:\Users\Example\.cargo\bin\rustup.exe",
                false,
            ),
            (
                "rustup",
                "rustup:rustup",
                "Rustlang.Rustup",
                r"C:\tools\rustup.exe",
                false,
            ),
            (
                "node",
                "node",
                "OpenJS.NodeJS",
                r"\\?\C:\Program Files\nodejs\node.exe",
                true,
            ),
            (
                "node",
                "node",
                "OpenJS.NodeJS.LTS",
                r"C:\Program Files\nodejs\node.exe",
                true,
            ),
            (
                "node",
                "node",
                "OpenJS.NodeJS",
                r"C:\Program Files\Vendor\nodejs\node.exe",
                false,
            ),
            (
                "node",
                "node",
                "OpenJS.NodeJS",
                r"C:\Tools\nvm\7.6.0\node.exe",
                false,
            ),
            (
                "node",
                "node",
                "OpenJS.NodeJS.Nightly",
                r"C:\Program Files\nodejs\node.exe",
                false,
            ),
        ] {
            let mut list = [manager_for(id), tool(name, package, path)];
            reconcile_native(&mut list);
            assert_eq!(list[0].updates.is_empty(), owns, "{id} {package} {path}");
            assert_eq!(list[1].selected_packages(), 1);
        }
    }

    #[test]
    fn a_matching_winget_lts_installation_is_not_replaced_with_node_current() {
        let mut modules = [
            tool("node", "node", r"C:\Program Files\nodejs\node.exe"),
            manager_for("OpenJS.NodeJS.LTS"),
        ];
        modules[0].updates[0].available_version = "8.0.0".into();
        reconcile_native(&mut modules);
        assert!(matches!(
            modules[0].status,
            ModuleStatus::ManagedExternally(_)
        ));
        assert_eq!(modules[0].selected_packages(), 0);
        assert_eq!(modules[1].selected_packages(), 1);
        assert_eq!(modules[1].updates[0].available_version, "7.7.0");
    }
}
