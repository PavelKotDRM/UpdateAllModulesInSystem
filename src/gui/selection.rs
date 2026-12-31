//! Выбор пакетов и независимые от него фильтры представления.

use super::{
    GuiApp, ModuleFilter, UpdateScope,
    state::{GuiState, save_gui_state},
};
use crate::app::UpdatePhase;
use crate::model::{ModuleSnapshot, ModuleStatus, PackageUpdate};

pub(super) fn matches_package(update: &PackageUpdate, query: &str) -> bool {
    update.display_name().to_lowercase().contains(query)
        || update.current_version.to_lowercase().contains(query)
        || update.available_version.to_lowercase().contains(query)
}

impl GuiApp {
    pub(super) fn update_plan(&self, scope: UpdateScope) -> Vec<ModuleSnapshot> {
        self.modules
            .iter()
            .filter(|module| {
                module.can_update() && (scope == UpdateScope::All || module.selected_packages() > 0)
            })
            .cloned()
            .map(|mut module| {
                if scope == UpdateScope::All {
                    Self::set_module_selected(&mut module, true);
                } else if module.supports_package_selection {
                    module.updates.retain(|update| update.selected);
                    // В подтверждении предупреждаем только о выбранных экземплярах.
                    module.notices.retain(|notice| match notice {
                        crate::model::ModuleNotice::NativeApplication { product, .. } => {
                            module.updates.iter().any(|u| u.name == *product)
                        }
                        _ => true,
                    });
                    module.status = ModuleStatus::UpdatesAvailable(module.updates.len());
                }
                module
            })
            .collect()
    }

    pub(super) fn selection_totals(&self) -> (usize, usize) {
        self.modules
            .iter()
            .filter(|module| module.can_update())
            .fold((0, 0), |(selected, total), module| {
                (
                    selected + module.selected_packages(),
                    total + module.updates.len(),
                )
            })
    }

    pub(super) fn set_module_selected(module: &mut ModuleSnapshot, selected: bool) {
        module.selected = selected;
        for update in &mut module.updates {
            update.selected = selected;
        }
    }

    pub(super) fn has_issue(&self, module: &ModuleSnapshot) -> bool {
        matches!(module.status, ModuleStatus::Error(_))
            || self
                .module_progress
                .get(&module.name)
                .is_some_and(|p| p.phase == UpdatePhase::Failed)
    }

    /// Используется для счётчиков обзора и для перехода к тем же модулям.
    pub(super) fn status_filter(&self, module: &ModuleSnapshot) -> Option<ModuleFilter> {
        if self.has_issue(module) {
            return Some(ModuleFilter::Issues);
        }
        match module.status {
            ModuleStatus::UpdatesAvailable(_) => Some(ModuleFilter::Updates),
            ModuleStatus::UpToDate => Some(ModuleFilter::Current),
            ModuleStatus::ManagedExternally(_) | ModuleStatus::ManualCheck => {
                Some(ModuleFilter::Managed)
            }
            ModuleStatus::Error(_) => Some(ModuleFilter::Issues),
            ModuleStatus::NotFound => None,
        }
    }

    pub(super) fn matches_filter(&self, module: &ModuleSnapshot, query: &str) -> bool {
        let visible = match self.view.filter {
            ModuleFilter::All => true,
            ModuleFilter::Visible => {
                if !query.is_empty() || self.filter.only.contains(&module.name) {
                    true
                } else if !module.installed {
                    self.show_not_found
                } else {
                    self.show_up_to_date
                        || !matches!(module.status, ModuleStatus::UpToDate)
                        || self.has_issue(module)
                }
            }
            ModuleFilter::Installed => module.installed,
            ModuleFilter::Applications => {
                module.installed && crate::updaters::native_title(&module.name).is_some()
            }
            ModuleFilter::Selected => module.selected_packages() > 0,
            filter => self.status_filter(module) == Some(filter),
        };
        visible
            && (query.is_empty()
                || module.name.to_lowercase().contains(query)
                || module.display_name().to_lowercase().contains(query)
                || module.category_label().to_lowercase().contains(query)
                || module.notices.iter().any(|n| {
                    matches!(
                        n, crate::model::ModuleNotice::NativeApplication { winget_id, .. }
                        if winget_id.to_ascii_lowercase().contains(query)
                    )
                })
                || module
                    .notices
                    .iter()
                    .any(|notice| notice.label().to_lowercase().contains(query))
                || module
                    .updates
                    .iter()
                    .any(|update| matches_package(update, query)))
    }

    pub(super) fn show_modules(&mut self, filter: ModuleFilter) {
        self.view.tab = super::GuiTab::Modules;
        self.view.filter = filter;
        self.view.query.clear();
    }

    pub(super) fn apply_persisted_selection(&mut self) {
        for module in &mut self.modules {
            let selected = self
                .persisted_selection
                .as_ref()
                .is_none_or(|names| names.contains(&module.name));
            Self::set_module_selected(module, selected);
            // В старых файлах могли остаться пустые списки у актуальных модулей.
            if selected
                && module.supports_package_selection
                && !module.updates.is_empty()
                && let Some(keys) = self.persisted_update_selection.get(&module.name)
                && !keys.is_empty()
            {
                for update in &mut module.updates {
                    update.selected = keys.contains(&update.selection_key());
                }
                module.selected = module.updates.iter().any(|update| update.selected);
            }
        }
    }

    /// Обновляет только изменённые модули. Повторный запуск с --only и ошибки
    /// сканирования не должны сбрасывать выбор остальных модулей.
    pub(super) fn remember_selection(&mut self, changed: &[usize]) {
        let names = self.persisted_selection.get_or_insert_with(|| {
            crate::updaters::updater_names()
                .map(str::to_owned)
                .collect()
        });
        for &index in changed {
            let module = &self.modules[index];
            if module.selected {
                names.insert(module.name.clone());
            } else {
                names.remove(&module.name);
            }

            let partial = module.supports_package_selection
                && module.selected
                && module.updates.iter().any(|update| !update.selected);
            if partial {
                let keys = module
                    .updates
                    .iter()
                    .filter(|update| update.selected)
                    .map(|update| update.selection_key())
                    .collect();
                self.persisted_update_selection
                    .insert(module.name.clone(), keys);
            } else {
                self.persisted_update_selection.remove(&module.name);
            }
        }
    }

    pub(super) fn preferences(&self) -> GuiState {
        GuiState {
            language: Some(self.persisted_language),
            appearance: self.appearance,
            auto_yes: Some(self.persisted_auto_yes),
            show_not_found: Some(self.show_not_found),
            show_up_to_date: Some(self.show_up_to_date),
            selected_modules: self
                .persisted_selection
                .as_ref()
                .map(|names| names.iter().cloned().collect()),
            selected_updates: self
                .persisted_update_selection
                .iter()
                .map(|(name, keys)| (name.clone(), keys.iter().cloned().collect()))
                .collect(),
        }
    }

    pub(super) fn persist_state(&mut self) {
        if let Err(error) = save_gui_state(self.config_path.as_deref(), &self.preferences()) {
            self.status_line = crate::tr!(self.language, gui, error_save_state, error = error);
            self.append_log(self.status_line.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::SelectionFilter,
        model::{ModuleKind, PackageUpdate},
    };
    use std::collections::BTreeSet;

    fn sample() -> GuiApp {
        let mut module = ModuleSnapshot::new("pip", ModuleKind::Python, false);
        module.installed = true;
        module.status = ModuleStatus::UpdatesAvailable(2);
        module.updates = vec![
            PackageUpdate::new("requests", "1", "2"),
            PackageUpdate::new("urllib3", "2", "3"),
        ];
        let mut current = ModuleSnapshot::new("uv", ModuleKind::Python, false);
        current.status = ModuleStatus::UpToDate;
        current.installed = true;
        GuiApp::from_state(
            &egui::Context::default(),
            SelectionFilter::default(),
            GuiState::default(),
            vec![module, current],
        )
    }

    #[test]
    fn search_and_visibility_do_not_change_the_plan() {
        let mut app = sample();
        assert!(!app.matches_filter(&app.modules[1], ""));
        assert!(app.matches_filter(&app.modules[1], "uv"));
        assert!(app.matches_filter(&app.modules[0], "3"));
        app.filter.only.insert("uv".to_owned());
        assert!(app.matches_filter(&app.modules[1], ""));
        app.filter.only.clear();
        app.show_up_to_date = true;
        assert!(app.matches_filter(&app.modules[1], ""));
        assert!(app.matches_filter(&app.modules[0], "requests"));
        assert!(!app.matches_filter(&app.modules[0], "unknown"));
        app.show_modules(ModuleFilter::Issues);
        assert!(!app.matches_filter(&app.modules[0], ""));
        assert!(!app.matches_filter(&app.modules[1], "uv"));
        assert_eq!(app.selection_totals(), (2, 2));
    }

    #[test]
    fn update_all_does_not_change_partial_selection_or_include_manual_updates() {
        let mut app = sample();
        let mut manual = app.modules[0].clone();
        manual.name = "windows-update".to_owned();
        app.modules.push(manual);
        app.modules[0].updates[0].selected = false;
        app.remember_selection(&[0]);
        let all = app.update_plan(UpdateScope::All);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].selected_packages(), 2);
        assert_eq!(app.selection_totals(), (1, 2));
        let selected = app.update_plan(UpdateScope::Selected);
        assert_eq!(selected[0].updates.len(), 1);
        assert_eq!(selected[0].updates[0].name, "urllib3");
        GuiApp::set_module_selected(&mut app.modules[0], true);
        app.apply_persisted_selection();
        assert_eq!(app.selection_totals(), (1, 2));
    }

    #[test]
    fn filtered_scan_keeps_other_modules_and_distinguishes_explicit_empty_selection() {
        let mut app = sample();
        app.persisted_selection = Some(BTreeSet::new());
        app.apply_persisted_selection();
        assert!(app.modules.iter().all(|module| !module.selected));
        assert!(app.modules[0].updates.iter().all(|update| !update.selected));
        app.persisted_selection
            .as_mut()
            .unwrap()
            .insert("winget".into());
        app.persisted_update_selection
            .insert("winget".into(), BTreeSet::from(["example".into()]));
        GuiApp::set_module_selected(&mut app.modules[0], true);
        app.remember_selection(&[0]);
        let state = app.preferences();
        assert!(state.selected_modules.unwrap().contains(&"winget".into()));
        assert_eq!(state.selected_updates["winget"], ["example"]);
    }
}
