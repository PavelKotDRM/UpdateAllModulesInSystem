//! Обновление активной копии uv с учётом способа установки.

use super::common::{ensure_success, verify_executable};
use super::windows_tools::{winget_apply_updates, winget_installed};
use crate::localization::current_language;
use crate::model::PackageUpdate;
use crate::updater::{
    CommandOutput, UpdaterError, capture_command, find_command, stream_configured,
};
use semver::Version;
use std::sync::mpsc::Sender;

const WINGET_ID: &str = "astral-sh.uv";

pub(super) fn uv_installed() -> bool {
    find_command("uv").is_some()
}

fn uv_path() -> Result<String, UpdaterError> {
    // В WinGet\\Links и Homebrew bin обычно лежит символическая ссылка.
    super::common::resolved_tool("uv")
}

fn package_manager(path: &str) -> Option<&'static str> {
    let path = path.replace('\\', "/").to_ascii_lowercase();
    if path.contains("/winget/packages/astral-sh.uv_") || path.ends_with("/winget/links/uv.exe") {
        Some("winget")
    } else if path.contains("/cellar/uv/") {
        Some("brew")
    } else if path.contains("/scoop/apps/uv/") || path.ends_with("/scoop/shims/uv.exe") {
        Some("scoop")
    } else if path.contains("/pipx/venvs/uv/") {
        Some("pipx")
    } else if path.contains("/chocolatey/lib/uv/") || path.ends_with("/chocolatey/bin/uv.exe") {
        Some("choco")
    } else {
        None
    }
}

pub(super) fn check_uv_updates() -> Result<Vec<PackageUpdate>, UpdaterError> {
    check_installation(&uv_path()?, true)
}

pub(super) fn check_uv_without_winget() -> Result<Vec<PackageUpdate>, UpdaterError> {
    check_installation(&uv_path()?, false)
}

fn check_installation(path: &str, query_winget: bool) -> Result<Vec<PackageUpdate>, UpdaterError> {
    let mut updates = match package_manager(path) {
        Some("winget") if query_winget && winget_installed() => check_winget_uv()?,
        Some(manager) => return Err(UpdaterError::ManagedExternally(Some(manager))),
        None => {
            let output = capture_command(
                path,
                &["self", "update", "--dry-run", "--color", "never"].map(str::to_owned),
            )?;
            let message = output.merged_text();
            if !output.success && self_update_unsupported(&message) {
                // Путь оболочки в PATH иногда скрывает реальную программу. Текст
                // диагностики используем только для подсказки, не для запуска.
                return Err(UpdaterError::ManagedExternally(reported_manager(&message)));
            }
            ensure_success("uv", &output)?;
            let version = capture_command(path, &["--version".to_owned()])?;
            ensure_success("uv", &version)?;
            let current = version
                .stdout
                .split_whitespace()
                .find_map(|token| Version::parse(token.trim_start_matches('v')).ok())
                .ok_or_else(|| {
                    UpdaterError::Message(
                        crate::tr!(current_language(), updater, uv_current_version_unknown)
                            .to_owned(),
                    )
                })?;
            standalone_updates(&current, &message)?
        }
    };
    for update in &mut updates {
        update.checked_executable = Some(path.to_owned());
    }
    Ok(updates)
}

fn self_update_unsupported(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    [
        "self-update is only available for uv binaries installed via",
        "self-update is not supported",
        "self-update is disabled",
        "unrecognized subcommand 'self'",
        "unrecognized subcommand 'update'",
    ]
    .iter()
    .any(|message| text.contains(message))
}

fn reported_manager(message: &str) -> Option<&'static str> {
    let (_, current) = message.split_once("The current executable is at `")?;
    let (active, _) = current.split_once('`')?;
    package_manager(active)
}

fn unreadable_check() -> UpdaterError {
    UpdaterError::Message(crate::tr!(current_language(), updater, uv_check_unknown).to_owned())
}

fn standalone_updates(current: &Version, text: &str) -> Result<Vec<PackageUpdate>, UpdaterError> {
    let versions = extract_uv_versions(text);
    let next = versions.iter().filter_map(|s| Version::parse(s).ok()).max();
    let available = match next {
        Some(version) if version > *current => version.to_string(),
        _ if text.contains("to the latest version") => "latest".to_owned(),
        Some(_) => return Ok(Vec::new()),
        None => return Err(unreadable_check()),
    };
    Ok(vec![PackageUpdate::new(
        "uv",
        current.to_string(),
        available,
    )])
}

fn extract_uv_versions(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|token| {
            token.trim_matches(|ch: char| !ch.is_ascii_alphanumeric() && ch != '-' && ch != '+')
        })
        .filter(|token| {
            token.starts_with('v')
                && token.len() > 1
                && token[1..].chars().any(|ch| ch.is_ascii_digit())
        })
        .map(|token| token.trim_start_matches('v').to_owned())
        .fold(Vec::new(), |mut versions, version| {
            if !version.is_empty() && !versions.iter().any(|existing| existing == &version) {
                versions.push(version);
            }
            versions
        })
}

fn check_winget_uv() -> Result<Vec<PackageUpdate>, UpdaterError> {
    // winget upgrade --id уже запускает установку. Для проверки используем list.
    // Без --upgrade-available видна и актуальная версия. Так можно отличить
    // её от копии, которую WinGet больше не считает установленной.
    let output = capture_command(
        "winget",
        &[
            "list",
            "--id",
            WINGET_ID,
            "--exact",
            "--source",
            "winget",
            "--accept-source-agreements",
            "--disable-interactivity",
        ]
        .map(str::to_owned),
    )?;
    parse_winget_uv(&output)
}

fn parse_winget_uv(output: &CommandOutput) -> Result<Vec<PackageUpdate>, UpdaterError> {
    if output.exit_code == Some(0x8a150014_u32 as i32) {
        return Err(UpdaterError::ManagedExternally(Some("winget")));
    }
    ensure_success("winget", output)?;
    // Заголовки локализованы, но точный идентификатор и номера версий стабильны.
    for line in output.stdout.lines() {
        let mut fields = line.split_whitespace();
        if fields.any(|field| field.eq_ignore_ascii_case(WINGET_ID)) {
            let version = |field: &str| {
                Version::parse(field.trim_start_matches('v')).map_err(|_| unreadable_check())
            };
            let current = version(fields.next().ok_or_else(unreadable_check)?)?;
            let Some(field) = fields.next().filter(|v| !v.eq_ignore_ascii_case("winget")) else {
                return Ok(Vec::new());
            };
            let available = version(field)?;
            if available <= current {
                return Ok(Vec::new());
            }
            return Ok(vec![
                PackageUpdate::new("uv", current.to_string(), available.to_string())
                    .with_scope("winget"),
            ]);
        }
    }
    Err(unreadable_check())
}

pub(super) fn apply_uv_updates(
    force_yes: bool,
    selected_updates: &[PackageUpdate],
    log_sender: &Sender<String>,
) -> Result<(), UpdaterError> {
    let path = uv_path()?;
    verify_executable("uv", &path, selected_updates)?;
    let checked;
    let updates = if selected_updates.is_empty() {
        checked = check_installation(&path, true)?;
        &checked[..]
    } else {
        selected_updates
    };
    let Some(update) = updates.first() else {
        let _ = log_sender
            .send(crate::tr!(current_language(), updater, uv_updates_not_found).to_owned());
        return Ok(());
    };

    match (package_manager(&path), update.scope.as_deref()) {
        (Some("winget"), Some("winget")) => {
            let mut target = update.clone();
            target.name = format!("winget:uv | {WINGET_ID}");
            winget_apply_updates(force_yes, &[target], log_sender)
        }
        (None, None) => {
            // Повторный запуск установщика не должен менять поиск команд в оболочке.
            let output = stream_configured(
                &path,
                &["self".to_owned(), "update".to_owned()],
                log_sender,
                |command| {
                    command.env("UV_NO_MODIFY_PATH", "1");
                },
            )?;
            ensure_success("uv", &output)
        }
        (manager, _) => Err(UpdaterError::ManagedExternally(manager)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_uv_versions_reads_update_dry_run_output() {
        let text = "info: Checking for updates...\nsuccess: You're already on version v0.11.28 of uv (the latest version).";

        let versions = extract_uv_versions(text);
        assert_eq!(versions, vec!["0.11.28".to_owned()]);
    }

    #[test]
    fn extract_uv_versions_keeps_distinct_versions_in_order() {
        let text = "info: update available v0.11.27 -> v0.11.28";

        let versions = extract_uv_versions(text);
        assert_eq!(versions, vec!["0.11.27".to_owned(), "0.11.28".to_owned()]);
    }

    #[test]
    fn package_manager_matches_the_active_copy_only() {
        let path = r"C:\Users\admin\AppData\Local\Microsoft\WinGet\Packages\astral-sh.uv_Microsoft.Winget.Source_8wekyb3d8bbwe\uv.exe";
        assert_eq!(package_manager(path), Some("winget"));
        assert!(matches!(
            check_installation(path, false),
            Err(UpdaterError::ManagedExternally(Some("winget")))
        ));
        assert_eq!(package_manager(r"C:\Users\admin\.local\bin\uv.exe"), None);
        assert_eq!(
            package_manager(r"C:\Program Files\WinGet\Links\uv.exe"),
            Some("winget")
        );
        assert_eq!(
            package_manager("/opt/homebrew/Cellar/uv/0.14.0/bin/uv"),
            Some("brew")
        );
        assert_eq!(package_manager("/home/test/.local/bin/uv"), None);
    }

    #[test]
    fn multiple_installations_are_distinct_from_network_errors() {
        assert!(self_update_unsupported(
            "error: Self-update is only available for uv binaries installed via the standalone installation scripts.\nAre multiple copies of uv installed?"
        ));
        assert!(!self_update_unsupported(
            "error: Failed to resolve the latest uv version: connection refused"
        ));
        let message = r"The current executable is at `C:\Users\admin\AppData\Local\Microsoft\WinGet\Packages\astral-sh.uv_Microsoft.Winget.Source_8wekyb3d8bbwe\uv.exe` but the standalone installer was used to install uv to `C:\Users\admin\.local\bin`. Are multiple copies of uv installed?";
        assert_eq!(reported_manager(message), Some("winget"));
        assert_eq!(
            reported_manager(
                r"The current executable is at `C:\other\uv.exe` but the standalone installer was used to install uv to `C:\WinGet\Links\uv.exe`"
            ),
            None
        );
    }

    #[test]
    fn dry_run_never_offers_a_downgrade_and_handles_older_uv() {
        let current = Version::parse("0.14.0").unwrap();
        assert!(
            standalone_updates(&current, "v0.14.0 -> v0.13.1")
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            standalone_updates(&current, "Would update uv from v0.14.0 to v0.14.1").unwrap()[0]
                .available_version,
            "0.14.1"
        );
        assert_eq!(
            standalone_updates(
                &current,
                "Would update uv from v0.14.0 to the latest version"
            )
            .unwrap()[0]
                .available_version,
            "latest"
        );
        assert!(standalone_updates(&current, "unrecognized output").is_err());
    }

    #[test]
    fn only_exact_winget_id_and_newer_versions_are_accepted() {
        let mut output = CommandOutput {
            success: true,
            exit_code: Some(0),
            stderr: String::new(),
            stdout: "Имя  ИД            Версия Доступна Источник\nuv   astral-sh.uv  0.13.0 0.14.0   winget".to_owned(),
        };
        let updates = parse_winget_uv(&output).unwrap();
        assert_eq!(updates[0].scope.as_deref(), Some("winget"));
        assert_eq!(updates[0].available_version, "0.14.0");
        for row in ["uv astral-sh.uv 0.14.0", "uv astral-sh.uv 0.14.0 winget"] {
            output.stdout = row.to_owned();
            assert!(parse_winget_uv(&output).unwrap().is_empty());
        }
        output.stdout = "uv astral-sh.uvx 0.14.0 0.15.0".to_owned();
        assert!(parse_winget_uv(&output).is_err());
        output.success = false;
        output.exit_code = Some(0x8a150014_u32 as i32);
        assert!(matches!(
            parse_winget_uv(&output),
            Err(UpdaterError::ManagedExternally(Some("winget")))
        ));
        output.exit_code = Some(2);
        assert!(parse_winget_uv(&output).is_err());
    }
}
