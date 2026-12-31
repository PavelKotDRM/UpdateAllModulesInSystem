//! Реестр всех поддерживаемых обновляторов и их метаданных.

use crate::model::ModuleKind;

mod common;
mod core;
mod editor_tools;
mod epic;
mod http_client;
mod installer;
mod native;
mod node_tools;
mod parsers;
mod python_tools;
mod unix_managers;
mod uv;
mod windows_tools;

pub use core::UpdaterDescriptor;
use core::UpdaterSpec;
use editor_tools::*;
pub(crate) use epic::NAME as EPIC_NAME;
use node_tools::*;
use python_tools::*;
use unix_managers::*;
use uv::*;
use windows_tools::*;
pub(crate) use windows_tools::{winget_id, winget_is_non_legacy_launcher, winget_notice};

const REGISTRY_SPECS: &[UpdaterSpec] = &[
    UpdaterSpec {
        name: "windows-update",
        kind: ModuleKind::System,
        requires_elevation: true,
        supports_package_selection: true,
        installed: windows_update_installed,
        check: windows_update_check_updates,
        apply: windows_update_apply_updates,
    },
    UpdaterSpec {
        name: "winget",
        kind: ModuleKind::System,
        requires_elevation: true,
        supports_package_selection: true,
        installed: winget_installed,
        check: winget_check_updates,
        apply: winget_apply_updates,
    },
    UpdaterSpec {
        name: "choco",
        kind: ModuleKind::System,
        requires_elevation: true,
        supports_package_selection: true,
        installed: chocolatey_installed,
        check: chocolatey_check_updates,
        apply: chocolatey_apply_updates,
    },
    UpdaterSpec {
        name: "apt",
        kind: ModuleKind::System,
        requires_elevation: true,
        supports_package_selection: true,
        installed: apt_installed,
        check: apt_check_updates,
        apply: apt_apply_updates,
    },
    UpdaterSpec {
        name: "apt-get",
        kind: ModuleKind::System,
        requires_elevation: true,
        supports_package_selection: true,
        installed: apt_get_installed,
        check: apt_get_check_updates,
        apply: apt_get_apply_updates,
    },
    UpdaterSpec {
        name: "dnf",
        kind: ModuleKind::System,
        requires_elevation: true,
        supports_package_selection: true,
        installed: dnf_installed,
        check: dnf_check_updates,
        apply: dnf_apply_updates,
    },
    UpdaterSpec {
        name: "yum",
        kind: ModuleKind::System,
        requires_elevation: true,
        supports_package_selection: true,
        installed: yum_installed,
        check: yum_check_updates,
        apply: yum_apply_updates,
    },
    UpdaterSpec {
        name: "zypper",
        kind: ModuleKind::System,
        requires_elevation: true,
        supports_package_selection: true,
        installed: zypper_installed,
        check: zypper_check_updates,
        apply: zypper_apply_updates,
    },
    UpdaterSpec {
        name: "pacman",
        kind: ModuleKind::System,
        requires_elevation: true,
        supports_package_selection: false,
        installed: pacman_installed,
        check: pacman_check_updates,
        apply: pacman_apply_updates,
    },
    UpdaterSpec {
        name: "apk",
        kind: ModuleKind::System,
        requires_elevation: true,
        supports_package_selection: false,
        installed: apk_installed,
        check: apk_check_updates,
        apply: apk_apply_updates,
    },
    UpdaterSpec {
        name: "xbps",
        kind: ModuleKind::System,
        requires_elevation: true,
        supports_package_selection: false,
        installed: xbps_installed,
        check: xbps_check_updates,
        apply: xbps_apply_updates,
    },
    UpdaterSpec {
        name: "emerge",
        kind: ModuleKind::System,
        requires_elevation: true,
        supports_package_selection: false,
        installed: emerge_installed,
        check: emerge_check_updates,
        apply: emerge_apply_updates,
    },
    UpdaterSpec {
        name: "flatpak",
        kind: ModuleKind::System,
        requires_elevation: true,
        supports_package_selection: true,
        installed: flatpak_installed,
        check: flatpak_check_updates,
        apply: flatpak_apply_updates,
    },
    UpdaterSpec {
        name: "snap",
        kind: ModuleKind::System,
        requires_elevation: true,
        supports_package_selection: true,
        installed: snap_installed,
        check: snap_check_updates,
        apply: snap_apply_updates,
    },
    UpdaterSpec {
        name: "pkcon",
        kind: ModuleKind::System,
        requires_elevation: true,
        supports_package_selection: true,
        installed: pkcon_installed,
        check: pkcon_check_updates,
        apply: pkcon_apply_updates,
    },
    UpdaterSpec {
        name: "brew",
        kind: ModuleKind::System,
        requires_elevation: true,
        supports_package_selection: true,
        installed: brew_installed,
        check: brew_check_updates,
        apply: brew_apply_updates,
    },
    UpdaterSpec {
        name: "rustup",
        kind: ModuleKind::Tool,
        requires_elevation: false,
        supports_package_selection: true,
        installed: installed_rustup,
        check: check_rustup_updates,
        apply: apply_rustup_updates,
    },
    UpdaterSpec {
        name: "vscode-extensions",
        kind: ModuleKind::Tool,
        requires_elevation: false,
        supports_package_selection: true,
        installed: code_installed,
        check: code_check_updates,
        apply: code_apply_updates,
    },
    UpdaterSpec {
        name: "vscode-insiders-extensions",
        kind: ModuleKind::Tool,
        requires_elevation: false,
        supports_package_selection: true,
        installed: code_insiders_installed,
        check: code_insiders_check_updates,
        apply: code_insiders_apply_updates,
    },
    UpdaterSpec {
        name: "vscodium-extensions",
        kind: ModuleKind::Tool,
        requires_elevation: false,
        supports_package_selection: true,
        installed: codium_installed,
        check: codium_check_updates,
        apply: codium_apply_updates,
    },
    UpdaterSpec {
        name: "cursor-extensions",
        kind: ModuleKind::Tool,
        requires_elevation: false,
        supports_package_selection: true,
        installed: cursor_installed,
        check: cursor_check_updates,
        apply: cursor_apply_updates,
    },
    UpdaterSpec {
        name: "windsurf-extensions",
        kind: ModuleKind::Tool,
        requires_elevation: false,
        supports_package_selection: true,
        installed: windsurf_installed,
        check: windsurf_check_updates,
        apply: windsurf_apply_updates,
    },
    UpdaterSpec {
        name: "positron-extensions",
        kind: ModuleKind::Tool,
        requires_elevation: false,
        supports_package_selection: true,
        installed: positron_installed,
        check: positron_check_updates,
        apply: positron_apply_updates,
    },
    UpdaterSpec {
        name: "node",
        kind: ModuleKind::Tool,
        requires_elevation: cfg!(target_os = "windows"),
        supports_package_selection: true,
        installed: node_installed,
        check: node_check_updates,
        apply: node_apply_updates,
    },
    UpdaterSpec {
        name: "npm",
        kind: ModuleKind::Tool,
        requires_elevation: false,
        supports_package_selection: true,
        installed: npm_installed,
        check: npm_check_updates,
        apply: npm_apply_updates,
    },
    UpdaterSpec {
        name: "pnpm",
        kind: ModuleKind::Tool,
        requires_elevation: false,
        supports_package_selection: true,
        installed: pnpm_installed,
        check: pnpm_check_updates,
        apply: pnpm_apply_updates,
    },
    UpdaterSpec {
        name: "msys2",
        kind: ModuleKind::Tool,
        requires_elevation: true,
        supports_package_selection: false,
        installed: msys2_installed,
        check: msys2_check_updates,
        apply: msys2_apply_updates,
    },
    UpdaterSpec {
        name: "pip",
        kind: ModuleKind::Python,
        requires_elevation: false,
        supports_package_selection: true,
        installed: installed_pip,
        check: check_pip_updates,
        apply: apply_pip_updates,
    },
    UpdaterSpec {
        name: "uv",
        kind: ModuleKind::Python,
        requires_elevation: false,
        supports_package_selection: true,
        installed: uv_installed,
        check: check_uv_updates,
        apply: apply_uv_updates,
    },
];

/// Возвращает имена всех зарегистрированных обновляторов в стабильном порядке.
pub fn updater_names() -> impl Iterator<Item = &'static str> {
    REGISTRY_SPECS
        .iter()
        .map(|spec| spec.name)
        .chain(application_names())
}

/// Группа CLI `--only apps`. Имена и порядок берём из реестра.
pub(crate) fn application_names() -> impl Iterator<Item = &'static str> {
    std::iter::once(EPIC_NAME).chain(native::ALL.into_iter().map(native::App::key))
}

pub(crate) fn native_title(name: &str) -> Option<&'static str> {
    if name == EPIC_NAME {
        return Some("Epic Games Launcher");
    }
    native::ALL
        .into_iter()
        .find(|app| app.key() == name)
        .map(native::App::title)
}

pub(crate) fn same_native_version(left: &str, right: &str) -> bool {
    native::same_version(left, right)
}

pub(crate) fn windows_node_path(path: &str) -> bool {
    node_tools::is_official_windows_node_path(path)
}

/// Создаёт дескрипторы обновляторов в порядке [`updater_names`].
pub fn registry() -> Vec<UpdaterDescriptor> {
    scan_registry(true)
}

/// При общей проверке управляемая WinGet копия uv учитывается только в его списке.
pub(crate) fn scan_registry(query_winget_for_uv: bool) -> Vec<UpdaterDescriptor> {
    REGISTRY_SPECS
        .iter()
        .copied()
        .map(|mut spec| {
            if spec.name == "uv" && !query_winget_for_uv {
                spec.check = check_uv_without_winget;
            }
            spec.into_descriptor()
        })
        .chain(std::iter::once(epic::descriptor()))
        .chain(native::ALL.into_iter().map(native::App::descriptor))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::registry;

    #[test]
    fn registry_contains_supported_editor_extension_updaters() {
        let names = registry()
            .into_iter()
            .map(|descriptor| descriptor.updater.name())
            .collect::<Vec<_>>();

        for expected in [
            "vscode-extensions",
            "vscode-insiders-extensions",
            "vscodium-extensions",
            "cursor-extensions",
            "windsurf-extensions",
            "positron-extensions",
        ] {
            assert!(names.contains(&expected), "missing updater: {expected}");
        }
    }

    #[test]
    fn full_system_updaters_do_not_advertise_package_selection() {
        let descriptors = registry()
            .into_iter()
            .map(|descriptor| {
                (
                    descriptor.updater.name(),
                    descriptor.updater.supports_package_selection(),
                )
            })
            .collect::<std::collections::BTreeMap<_, _>>();

        for name in ["pacman", "msys2", "apk", "xbps", "emerge"] {
            assert_eq!(descriptors.get(name), Some(&false), "{name}");
        }
        assert_eq!(descriptors.get("apt"), Some(&true));
        assert_eq!(descriptors.get("winget"), Some(&true));
    }
}
