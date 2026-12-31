mod en;
mod ru;

use std::cell::Cell;

/// Language used for application messages.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    clap::ValueEnum,
    serde::Serialize,
    serde::Deserialize,
)]
pub(crate) enum Language {
    #[default]
    #[serde(rename = "en")]
    #[value(name = "en")]
    English,
    #[serde(rename = "ru")]
    #[value(name = "ru")]
    Russian,
}

impl Language {
    pub(crate) const ALL: [Self; 2] = [Self::English, Self::Russian];

    pub(crate) const fn native_name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::Russian => "Русский",
        }
    }
}

#[derive(Clone, Copy)]
#[cfg_attr(test, derive(serde::Serialize))]
pub(crate) struct Catalog {
    pub(crate) gui: GuiText,
    pub(crate) model: ModelText,
    pub(crate) app: AppText,
    pub(crate) updater: UpdaterText,
    pub(crate) system: SystemText,
    pub(crate) cli: CliText,
    pub(crate) build_info: BuildInfoText,
}

#[derive(Clone, Copy)]
#[cfg_attr(test, derive(serde::Serialize))]
pub(crate) struct BuildInfoText {
    pub(crate) application: &'static str,
    pub(crate) version: &'static str,
    pub(crate) profile: &'static str,
    pub(crate) git: &'static str,
    pub(crate) branch: &'static str,
    pub(crate) commit_time: &'static str,
    pub(crate) dirty: &'static str,
    pub(crate) compiler: &'static str,
    pub(crate) rust_version: &'static str,
    pub(crate) optimization: &'static str,
    pub(crate) debug_info: &'static str,
    pub(crate) target_platform: &'static str,
    pub(crate) target: &'static str,
    pub(crate) host: &'static str,
}

#[derive(Clone, Copy)]
#[cfg_attr(test, derive(serde::Serialize))]
pub(crate) struct GuiText {
    pub(crate) scan_cancelled: &'static str,
    pub(crate) task_failed: &'static str,
    pub(crate) theme: &'static str,
    pub(crate) theme_system: &'static str,
    pub(crate) theme_light: &'static str,
    pub(crate) theme_dark: &'static str,
    pub(crate) display_options: &'static str,
    pub(crate) update_options: &'static str,
    pub(crate) filter_default: &'static str,
    pub(crate) filter_all: &'static str,
    pub(crate) filter_installed: &'static str,
    pub(crate) filter_applications: &'static str,
    pub(crate) publisher_channel: &'static str,
    pub(crate) app_command: &'static str,
    pub(crate) filter_updates: &'static str,
    pub(crate) filter_issues: &'static str,
    pub(crate) filter_selected: &'static str,
    pub(crate) status_menu: &'static str,
    pub(crate) stat_installed: &'static str,
    pub(crate) stat_current: &'static str,
    pub(crate) stat_updates: &'static str,
    pub(crate) stat_issues: &'static str,
    pub(crate) stat_managed: &'static str,
    pub(crate) action_required: &'static str,
    pub(crate) no_updates: &'static str,
    pub(crate) no_installed: &'static str,
    pub(crate) no_matches: &'static str,
    pub(crate) search_modules: &'static str,
    pub(crate) search_logs: &'static str,
    pub(crate) clear_search: &'static str,
    pub(crate) open_logs: &'static str,
    pub(crate) all_modules: &'static str,
    pub(crate) review_title: &'static str,
    pub(crate) review_selected: &'static str,
    pub(crate) review_all: &'static str,
    pub(crate) install: &'static str,
    pub(crate) manual: &'static str,
    pub(crate) epic_guide: &'static str,
    pub(crate) epic_guide_url: &'static str,
    pub(crate) admin: &'static str,
    pub(crate) standard: &'static str,
    pub(crate) progress_summary: &'static str,
    pub(crate) show_more: &'static str,
    pub(crate) recent_entries: &'static str,
    pub(crate) scan_hint: &'static str,
    pub(crate) check_updates: &'static str,
    pub(crate) update_selected: &'static str,
    pub(crate) update_all: &'static str,
    pub(crate) cancel: &'static str,
    pub(crate) elevate: &'static str,
    pub(crate) wait_operation: &'static str,
    pub(crate) restart_as_admin: &'static str,
    pub(crate) tab_overview: &'static str,
    pub(crate) tab_modules: &'static str,
    pub(crate) tab_logs: &'static str,
    pub(crate) tab_settings: &'static str,
    pub(crate) overview_title: &'static str,
    pub(crate) empty_modules: &'static str,
    pub(crate) empty_visible_modules: &'static str,
    pub(crate) export_logs: &'static str,
    pub(crate) module_count: &'static str,
    pub(crate) record_count: &'static str,
    pub(crate) logs_empty: &'static str,
    pub(crate) auto_yes_setting: &'static str,
    pub(crate) show_not_found: &'static str,
    pub(crate) show_up_to_date: &'static str,
    pub(crate) settings_saved: &'static str,
    pub(crate) language_label: &'static str,
    pub(crate) language_changed: &'static str,
    pub(crate) version: &'static str,
    pub(crate) build_details: &'static str,
    pub(crate) elevation_warning: &'static str,
    pub(crate) selection_menu: &'static str,
    pub(crate) select_visible: &'static str,
    pub(crate) deselect_visible: &'static str,
    pub(crate) invert_selection: &'static str,
    pub(crate) status_waiting: &'static str,
    pub(crate) status_scanning: &'static str,
    pub(crate) log_scan_started: &'static str,
    pub(crate) status_updating: &'static str,
    pub(crate) summary_update_cancelled: &'static str,
    pub(crate) summary_no_selected_updates: &'static str,
    pub(crate) summary_update_success: &'static str,
    pub(crate) summary_update_errors: &'static str,
    pub(crate) status_cancel_requested: &'static str,
    pub(crate) log_cancel_requested: &'static str,
    pub(crate) log_cancel_error: &'static str,
    pub(crate) status_no_elevated_modules: &'static str,
    pub(crate) error_save_scan_results: &'static str,
    pub(crate) status_request_elevation: &'static str,
    pub(crate) status_scan_progress: &'static str,
    pub(crate) status_scan_complete: &'static str,
    pub(crate) status_elevated_success: &'static str,
    pub(crate) error_elevate: &'static str,
    pub(crate) error_prefix: &'static str,
    pub(crate) selected_packages_count: &'static str,
    pub(crate) update_details: &'static str,
    pub(crate) full_system_update_notice: &'static str,
    pub(crate) logs_copied: &'static str,
    pub(crate) error_export_logs: &'static str,
    pub(crate) error_save_state: &'static str,
    pub(crate) error_config_directory: &'static str,
}

#[derive(Clone, Copy)]
#[cfg_attr(test, derive(serde::Serialize))]
pub(crate) struct ModelText {
    pub(crate) kind_system: &'static str,
    pub(crate) kind_tool: &'static str,
    pub(crate) kind_application: &'static str,
    pub(crate) kind_python: &'static str,
    pub(crate) status_not_found: &'static str,
    pub(crate) status_up_to_date: &'static str,
    pub(crate) managed_by: &'static str,
    pub(crate) managed_externally: &'static str,
    pub(crate) status_manual_check: &'static str,
    pub(crate) status_updates_available: &'static str,
    pub(crate) status_error: &'static str,
    pub(crate) status_windows_updates: &'static str,
    pub(crate) status_empty_updates: &'static str,
    pub(crate) scope_node_self_update: &'static str,
}

#[derive(Clone, Copy)]
#[cfg_attr(test, derive(serde::Serialize))]
pub(crate) struct AppText {
    pub(crate) phase_queued: &'static str,
    pub(crate) phase_running: &'static str,
    pub(crate) phase_completed: &'static str,
    pub(crate) phase_failed: &'static str,
    pub(crate) phase_cancelled: &'static str,
    pub(crate) table_tool: &'static str,
    pub(crate) table_installed: &'static str,
    pub(crate) table_status: &'static str,
    pub(crate) table_updates: &'static str,
    pub(crate) yes: &'static str,
    pub(crate) no: &'static str,
    pub(crate) full_update: &'static str,
    pub(crate) elevation_warning: &'static str,
    pub(crate) skip_prefix: &'static str,
    pub(crate) updater_not_found: &'static str,
    pub(crate) stage_error: &'static str,
    pub(crate) stage_start: &'static str,
    pub(crate) stage_cancelled: &'static str,
    pub(crate) stage_completed: &'static str,
    pub(crate) stage_cancelled_before_start: &'static str,
    pub(crate) update_not_verified: &'static str,
    pub(crate) skip_not_selected: &'static str,
    pub(crate) skip_not_installed: &'static str,
    pub(crate) skip_no_updates: &'static str,
    pub(crate) skip_all_unselected: &'static str,
}

#[derive(Clone, Copy)]
#[allow(dead_code)]
#[cfg_attr(test, derive(serde::Serialize))]
pub(crate) struct UpdaterText {
    pub(crate) invalid_package_name: &'static str,
    pub(crate) command_spawn_error: &'static str,
    pub(crate) command_stream_error: &'static str,
    pub(crate) command_failed: &'static str,
    pub(crate) json_error: &'static str,
    pub(crate) http_error: &'static str,
    pub(crate) create_http_client_error: &'static str,
    pub(crate) command_stdout_unavailable: &'static str,
    pub(crate) command_stderr_unavailable: &'static str,
    pub(crate) command_stdout_thread_failed: &'static str,
    pub(crate) command_stderr_thread_failed: &'static str,
    pub(crate) process_tree_termination_failed: &'static str,
    pub(crate) taskkill_failed: &'static str,
    pub(crate) process_termination_unsupported: &'static str,
    pub(crate) powershell_missing: &'static str,
    pub(crate) windows_update_summary: &'static str,
    pub(crate) winget_package_update_failed: &'static str,
    pub(crate) winget_packages_update_failed: &'static str,
    pub(crate) winget_download_timeout: &'static str,
    pub(crate) winget_install_method_changed: &'static str,
    pub(crate) epic_launcher_legacy: &'static str,
    pub(crate) epic_launcher_recheck: &'static str,
    pub(crate) epic_launcher_failed: &'static str,
    pub(crate) epic_native_current: &'static str,
    pub(crate) epic_native_update: &'static str,
    pub(crate) epic_invalid_release: &'static str,
    pub(crate) epic_untrusted: &'static str,
    pub(crate) epic_running: &'static str,
    pub(crate) epic_close_before: &'static str,
    pub(crate) native_current: &'static str,
    pub(crate) native_available: &'static str,
    pub(crate) native_close: &'static str,
    pub(crate) native_git_active: &'static str,
    pub(crate) native_telegram_active: &'static str,
    pub(crate) native_wireshark_active: &'static str,
    pub(crate) native_wsl_active: &'static str,
    pub(crate) native_docker_stopped: &'static str,
    pub(crate) native_docker_active: &'static str,
    pub(crate) native_docker_restart: &'static str,
    pub(crate) native_bad_release: &'static str,
    pub(crate) native_untrusted: &'static str,
    pub(crate) native_stale: &'static str,
    pub(crate) native_not_applied: &'static str,
    pub(crate) native_download: &'static str,
    pub(crate) native_verify: &'static str,
    pub(crate) native_install: &'static str,
    pub(crate) native_reboot: &'static str,
    pub(crate) native_admin: &'static str,
    pub(crate) winget_delegated: &'static str,
    pub(crate) epic_download: &'static str,
    pub(crate) epic_verify: &'static str,
    pub(crate) epic_not_applied: &'static str,
    pub(crate) installer_io: &'static str,
    pub(crate) installer_invalid: &'static str,
    pub(crate) installer_progress: &'static str,
    pub(crate) installer_in_progress: &'static str,
    pub(crate) node_integrity: &'static str,
    pub(crate) node_verify: &'static str,
    pub(crate) command_exit_code_with_output: &'static str,
    pub(crate) command_exit_code: &'static str,
    pub(crate) pacman_no_details: &'static str,
    pub(crate) msys2_bash_missing: &'static str,
    pub(crate) msys2_finishing_update: &'static str,
    pub(crate) apt_get_refreshing: &'static str,
    pub(crate) selected_update_mode: &'static str,
    pub(crate) updating_selected_packages: &'static str,
    pub(crate) python_missing: &'static str,
    pub(crate) pip_index_unavailable: &'static str,
    pub(crate) executable_changed: &'static str,
    pub(crate) uv_check_unknown: &'static str,
    pub(crate) pip_list_failed_fallback: &'static str,
    pub(crate) pip_update_failed_fallback: &'static str,
    pub(crate) pip_updates_not_found: &'static str,
    pub(crate) uv_updates_not_found: &'static str,
    pub(crate) uv_current_version_unknown: &'static str,
    pub(crate) npm_updates_not_found: &'static str,
    pub(crate) pnpm_updates_not_found: &'static str,
    pub(crate) node_updates_not_found: &'static str,
    pub(crate) node_release_index_invalid_json: &'static str,
    pub(crate) node_official_version_missing: &'static str,
    pub(crate) node_nvm_version_invalid: &'static str,
    pub(crate) node_current_version_unknown: &'static str,
    pub(crate) node_install_method: &'static str,
    pub(crate) node_install_method_unknown: &'static str,
    pub(crate) node_nvm_command_missing: &'static str,
    pub(crate) node_nvm_script_missing: &'static str,
    pub(crate) node_nvm_script_invalid: &'static str,
    pub(crate) node_bash_required: &'static str,
    pub(crate) node_official_msi: &'static str,
    pub(crate) unknown: &'static str,
    pub(crate) node_msi_unsupported_arch: &'static str,
    pub(crate) node_downloading_installer: &'static str,
    pub(crate) package_manager_version_unknown: &'static str,
    pub(crate) npm_registry_latest_missing: &'static str,
    pub(crate) editor_extension_update_failed: &'static str,
    pub(crate) editor_extension_install_retrying: &'static str,
    pub(crate) editor_extensions_update_failed: &'static str,
    pub(crate) editor_command_missing: &'static str,
}

#[derive(Clone, Copy)]
#[allow(dead_code)]
#[cfg_attr(test, derive(serde::Serialize))]
pub(crate) struct SystemText {
    pub(crate) temp_file_missing_parent: &'static str,
    pub(crate) temp_directory_unknown: &'static str,
    pub(crate) temp_directory_check_failed: &'static str,
    pub(crate) temp_file_outside_directory: &'static str,
    pub(crate) temp_file_name_invalid: &'static str,
    pub(crate) temp_file_name_unexpected: &'static str,
    pub(crate) temp_file_identity_invalid: &'static str,
    pub(crate) temp_file_pid_invalid: &'static str,
    pub(crate) temp_file_nonce_invalid: &'static str,
    pub(crate) temp_file_missing: &'static str,
    pub(crate) temp_file_not_regular: &'static str,
    pub(crate) temp_file_already_used: &'static str,
    pub(crate) already_elevated: &'static str,
    pub(crate) no_modules_to_rescan: &'static str,
    pub(crate) executable_path_unknown: &'static str,
    pub(crate) windows_elevation_denied: &'static str,
    pub(crate) pkexec_missing: &'static str,
    pub(crate) system_time_unknown: &'static str,
    pub(crate) ready_marker_create_failed: &'static str,
    pub(crate) pkexec_start_failed: &'static str,
    pub(crate) elevated_launch_check_failed: &'static str,
    pub(crate) elevated_window_failed: &'static str,
    pub(crate) elevation_unsupported: &'static str,
}

#[derive(Clone, Copy)]
#[cfg_attr(test, derive(serde::Serialize))]
pub(crate) struct CliText {
    pub(crate) unknown_modules: &'static str,
    pub(crate) update_worker_panicked: &'static str,
}

thread_local! {
    static CURRENT_LANGUAGE: Cell<Language> = const { Cell::new(Language::English) };
}

struct LanguageGuard(Language);

impl Drop for LanguageGuard {
    fn drop(&mut self) {
        CURRENT_LANGUAGE.with(|current| current.set(self.0));
    }
}

pub(crate) fn current_language() -> Language {
    CURRENT_LANGUAGE.with(Cell::get)
}

pub(crate) fn with_language<T>(language: Language, operation: impl FnOnce() -> T) -> T {
    let previous = CURRENT_LANGUAGE.with(|current| current.replace(language));
    let _guard = LanguageGuard(previous);
    operation()
}

pub(crate) fn catalog(language: Language) -> &'static Catalog {
    match language {
        Language::English => &en::CATALOG,
        Language::Russian => &ru::CATALOG,
    }
}

pub(crate) fn format_template(template: &str, arguments: &[(&str, String)]) -> String {
    arguments
        .iter()
        .fold(template.to_owned(), |message, (name, value)| {
            message.replace(&format!("{{{name}}}"), value)
        })
}

/// Translates a catalog message and formats any named placeholders.
#[macro_export]
macro_rules! tr {
    ($language:expr, $section:ident, $key:ident) => {
        $crate::localization::catalog($language).$section.$key
    };
    ($language:expr, $section:ident, $key:ident, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::localization::format_template(
            $crate::localization::catalog($language).$section.$key,
            &[$((stringify!($name), ($value).to_string())),+],
        )
    };
}

#[cfg(test)]
mod tests {
    use super::{Language, catalog, current_language, format_template, with_language};
    use std::collections::BTreeSet;

    #[test]
    fn english_is_the_default_language() {
        assert_eq!(Language::default(), Language::English);
        assert_eq!(Language::ALL, [Language::English, Language::Russian]);
        assert_eq!(serde_json::to_string(&Language::English).unwrap(), "\"en\"");
        assert_eq!(serde_json::to_string(&Language::Russian).unwrap(), "\"ru\"");
    }

    #[test]
    fn named_template_arguments_are_replaced_without_changing_other_text() {
        assert_eq!(
            format_template(
                "{name}: {count} updates; keep {{literal}}",
                &[("name", "npm".to_owned()), ("count", "2".to_owned())],
            ),
            "npm: 2 updates; keep {{literal}}"
        );
    }

    #[test]
    fn language_context_is_restored_after_nested_operations() {
        assert_eq!(current_language(), Language::English);
        with_language(Language::Russian, || {
            assert_eq!(current_language(), Language::Russian);
            with_language(Language::English, || {
                assert_eq!(current_language(), Language::English);
            });
            assert_eq!(current_language(), Language::Russian);
        });
        assert_eq!(current_language(), Language::English);
    }

    #[test]
    fn catalog_templates_use_the_same_named_arguments() {
        let english = serde_json::to_value(catalog(Language::English)).unwrap();
        let russian = serde_json::to_value(catalog(Language::Russian)).unwrap();
        for (section, messages) in english.as_object().unwrap() {
            for (key, message) in messages.as_object().unwrap() {
                let en = message.as_str().unwrap();
                let ru = russian[section][key].as_str().unwrap();
                assert!(
                    !en.trim().is_empty() && !ru.trim().is_empty(),
                    "{section}.{key}"
                );
                assert_eq!(placeholders(en), placeholders(ru), "{section}.{key}");
            }
        }
    }

    fn placeholders(template: &str) -> BTreeSet<&str> {
        let mut placeholders = BTreeSet::new();
        let mut remaining = template;

        while let Some((_, after_open)) = remaining.split_once('{') {
            let Some((placeholder, after_close)) = after_open.split_once('}') else {
                break;
            };
            if !placeholder.is_empty() && !placeholder.starts_with('{') {
                placeholders.insert(placeholder);
            }
            remaining = after_close;
        }

        placeholders
    }
}
