//! Пакеты Python через pip и uv, а также обновление rustup.

use super::common::{
    check_with_parser, ensure_success, selected_package_names, stream_checked, verify_executable,
};
use super::parsers::parse_rustup_updates;
use super::uv::uv_installed;
use crate::localization::current_language;
use crate::model::PackageUpdate;
use crate::system;
use crate::updater::{
    UpdaterError, capture_command, capture_configured, command_paths, is_update_cancelled,
};
use serde::Deserialize;
use std::collections::HashSet;
use std::path::Path;
use std::sync::mpsc::Sender;

#[derive(Debug, Deserialize)]
struct PythonEnvironment {
    executable: String,
}

const PYTHON_ENVIRONMENT_SCRIPT: &str = r#"import json, sys; sys.exit(1) if sys.version_info.major != 3 else print(json.dumps({"executable": sys.executable}))"#;

fn probe_python(program: &str, launcher: bool) -> Option<PythonEnvironment> {
    let mut args = Vec::new();
    if launcher {
        args.push("-3".to_owned());
    }
    args.extend(["-I", "-B", "-c", PYTHON_ENVIRONMENT_SCRIPT].map(str::to_owned));
    // WindowsApps может содержать как рабочий Python, так и заглушку Store
    // (9009). Не запускаем ярлык без аргументов и не разрешаем установку.
    let output = capture_configured(program, &args, |command| {
        command
            .env("PYTHON_MANAGER_AUTOMATIC_INSTALL", "false")
            .env_remove("PYLAUNCHER_ALLOW_INSTALL")
            .env_remove("PYLAUNCHER_ALWAYS_INSTALL")
            .stdin(std::process::Stdio::null());
    })
    .ok()?;
    if !output.success {
        return None;
    }
    let environment: PythonEnvironment = serde_json::from_str(output.stdout.trim()).ok()?;
    Path::new(&environment.executable)
        .is_absolute()
        .then_some(environment)
}

fn python_environment() -> Result<PythonEnvironment, UpdaterError> {
    let mut seen = HashSet::new();
    for program in ["python", "python3", "py"] {
        for path in command_paths(program) {
            if is_update_cancelled() {
                return Err(UpdaterError::NotInstalled);
            }
            if seen.insert(path.clone())
                && let Some(environment) = probe_python(&path, program == "py")
            {
                return Ok(environment);
            }
        }
    }

    // uv может знать об установленном Python, для которого ещё нет команды в PATH.
    if !is_update_cancelled()
        && uv_installed()
        && let Ok(output) = capture_command(
            "uv",
            &[
                "python",
                "find",
                "--system",
                "--no-project",
                "--offline",
                "--no-python-downloads",
                "--no-cache",
            ]
            .map(str::to_owned),
        )
        && output.success
        && let path = output.stdout.trim()
        && Path::new(path).is_absolute()
        && let Some(environment) = probe_python(path, false)
    {
        return Ok(environment);
    }
    Err(UpdaterError::NotInstalled)
}

pub(super) fn installed_pip() -> bool {
    // Окончательная проверка выполняется один раз в python_environment.
    ["python", "python3", "py", "uv"]
        .into_iter()
        .any(system::command_available)
}

fn pip_args(args: &[String]) -> Vec<String> {
    let mut command_args = vec!["-m".to_owned(), "pip".to_owned()];
    command_args.extend_from_slice(args);
    command_args
}

fn uv_pip_args_for_environment(args: &[String], environment: &PythonEnvironment) -> Vec<String> {
    let mut command_args = vec!["pip".to_owned()];
    command_args.extend(
        args.iter()
            .filter(|arg| arg.as_str() != "--no-input")
            .cloned(),
    );
    command_args.extend(["--python".to_owned(), environment.executable.clone()]);
    command_args.push("--no-python-downloads".to_owned());
    if args.first().is_some_and(|arg| arg == "install") {
        command_args.push("--no-break-system-packages".to_owned());
    }
    command_args
}

fn list_packages(
    environment: &PythonEnvironment,
    use_uv: bool,
) -> Result<Vec<PackageUpdate>, UpdaterError> {
    #[derive(Deserialize)]
    struct Package {
        name: String,
        version: String,
        latest_version: String,
    }

    let args = ["list", "--outdated", "--format=json"].map(str::to_owned);
    let (program, args) = if use_uv {
        ("uv", uv_pip_args_for_environment(&args, environment))
    } else {
        (environment.executable.as_str(), pip_args(&args))
    };
    let output = capture_command(program, &args)?;
    if !use_uv
        && !output.success
        && output.stderr.lines().any(|line| {
            line.trim_end().ends_with("No module named pip")
                || line.trim_end().ends_with("No module named 'pip'")
        })
    {
        // У uv-managed Python и новых виртуальных окружений pip может отсутствовать.
        // pip_updates попробует uv, сохраняя тот же интерпретатор.
        return Err(UpdaterError::NotInstalled);
    }
    ensure_success(if use_uv { "uv pip" } else { "python -m pip" }, &output)?;
    let packages: Vec<Package> = serde_json::from_str(&output.stdout)?;
    if packages.is_empty() && output.stderr.contains("Could not fetch URL") {
        // pip может вернуть пустой JSON с кодом 0 при недоступном индексе.
        return Err(UpdaterError::Message(
            crate::tr!(current_language(), updater, pip_index_unavailable).to_owned(),
        ));
    }
    Ok(packages
        .into_iter()
        .map(|package| {
            let mut update =
                PackageUpdate::new(package.name, package.version, package.latest_version);
            update.checked_executable = Some(environment.executable.clone());
            update
        })
        .collect())
}

fn pip_updates(
    environment: &PythonEnvironment,
    log_sender: Option<&Sender<String>>,
) -> Result<Vec<PackageUpdate>, UpdaterError> {
    match list_packages(environment, false) {
        Err(error) if !is_update_cancelled() && uv_installed() => {
            if let Some(log) = log_sender {
                let _ = log.send(crate::tr!(
                    current_language(),
                    updater,
                    pip_list_failed_fallback,
                    error = error
                ));
            }
            list_packages(environment, true)
        }
        result => result,
    }
}

pub(super) fn check_pip_updates() -> Result<Vec<PackageUpdate>, UpdaterError> {
    pip_updates(&python_environment()?, None)
}

pub(super) fn apply_pip_updates(
    force_yes: bool,
    selected_updates: &[PackageUpdate],
    log_sender: &Sender<String>,
) -> Result<(), UpdaterError> {
    let environment = python_environment()?;
    verify_executable("Python", &environment.executable, selected_updates)?;
    let updates = if selected_updates.is_empty() {
        pip_updates(&environment, Some(log_sender))?
    } else {
        selected_updates.to_vec()
    };

    if updates.is_empty() {
        let _ = log_sender
            .send(crate::tr!(current_language(), updater, pip_updates_not_found).to_owned());
        return Ok(());
    }

    let mut args = vec!["install".to_owned(), "--upgrade".to_owned()];
    if force_yes {
        args.push("--no-input".to_owned());
    }
    for update in updates {
        if !valid_package_name(&update.name) {
            return Err(UpdaterError::Message(crate::tr!(
                current_language(),
                updater,
                invalid_package_name,
                manager = "pip",
                package = update.name
            )));
        }
        args.push(update.name);
    }

    let _ = log_sender.send(format!("Python: {}", environment.executable));
    match stream_checked(&environment.executable, &pip_args(&args), log_sender) {
        Err(error) if !is_update_cancelled() && uv_installed() => {
            let _ = log_sender.send(crate::tr!(
                current_language(),
                updater,
                pip_update_failed_fallback,
                error = error
            ));
            stream_checked(
                "uv",
                &uv_pip_args_for_environment(&args, &environment),
                log_sender,
            )
        }
        result => result,
    }
}

fn valid_package_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name.ends_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
}

pub(super) fn apply_rustup_updates(
    _force_yes: bool,
    selected_updates: &[PackageUpdate],
    log_sender: &Sender<String>,
) -> Result<(), UpdaterError> {
    let path = super::common::resolved_tool("rustup")?;
    verify_executable("rustup", &path, selected_updates)?;
    for args in rustup_update_commands(selected_updates)? {
        stream_checked("rustup", &args, log_sender)?;
    }
    Ok(())
}

fn rustup_update_commands(
    selected_updates: &[PackageUpdate],
) -> Result<Vec<Vec<String>>, UpdaterError> {
    let names = selected_package_names("rustup", selected_updates)?;
    let update_self = names.iter().any(|name| name == "rustup");
    let toolchains: Vec<_> = names.into_iter().filter(|name| name != "rustup").collect();
    let mut commands = Vec::new();
    if !toolchains.is_empty() {
        let mut args = vec!["update".to_owned(), "--no-self-update".to_owned()];
        args.extend(toolchains);
        commands.push(args);
    }
    if update_self {
        commands.push(vec!["self".to_owned(), "update".to_owned()]);
    }
    Ok(commands)
}

pub(super) fn check_rustup_updates() -> Result<Vec<PackageUpdate>, UpdaterError> {
    if !system::command_available("rustup") {
        return Ok(Vec::new());
    }
    let path = super::common::resolved_tool("rustup")?;
    let mut updates = check_with_parser(
        "rustup",
        &["check".to_owned()],
        "rustup",
        parse_rustup_updates,
    )?;
    for update in &mut updates {
        update.checked_executable = Some(path.clone());
    }
    Ok(updates)
}

pub(super) fn installed_rustup() -> bool {
    system::command_available("rustup")
}

#[cfg(test)]
mod tests {
    use super::{
        PythonEnvironment, rustup_update_commands, uv_pip_args_for_environment, valid_package_name,
    };
    use crate::model::PackageUpdate;
    use crate::updaters::parsers::parse_rustup_updates;

    #[test]
    fn uv_fallback_targets_the_same_python_and_preserves_pep668_protection() {
        let environment = PythonEnvironment {
            executable: r"C:\Python With Spaces\python.exe".to_owned(),
        };
        let args = ["install", "--upgrade", "--no-input", "pip", "requests"].map(str::to_owned);

        assert_eq!(
            uv_pip_args_for_environment(&args, &environment),
            vec![
                "pip",
                "install",
                "--upgrade",
                "pip",
                "requests",
                "--python",
                r"C:\Python With Spaces\python.exe",
                "--no-python-downloads",
                "--no-break-system-packages",
            ]
        );
    }

    #[test]
    fn uv_listing_targets_the_same_python_without_breaking_system_packages() {
        let environment = PythonEnvironment {
            executable: "/opt/uv/bin/python".to_owned(),
        };
        let args = ["list", "--outdated", "--format=json"].map(str::to_owned);

        assert_eq!(
            uv_pip_args_for_environment(&args, &environment),
            vec![
                "pip",
                "list",
                "--outdated",
                "--format=json",
                "--python",
                "/opt/uv/bin/python",
                "--no-python-downloads",
            ]
        );
    }

    #[test]
    fn uv_fallback_preserves_protection_for_all_python_environments() {
        for executable in [
            "/usr/bin/python3",
            "/opt/uv/bin/python",
            r"C:\uv\python\python.exe",
            r"C:\project\.venv\Scripts\python.exe",
        ] {
            let environment = PythonEnvironment {
                executable: executable.to_owned(),
            };
            let args = ["install", "--upgrade", "requests"].map(str::to_owned);

            assert_eq!(
                uv_pip_args_for_environment(&args, &environment),
                vec![
                    "pip",
                    "install",
                    "--upgrade",
                    "requests",
                    "--python",
                    executable,
                    "--no-python-downloads",
                    "--no-break-system-packages",
                ]
            );
        }
    }

    #[test]
    fn rustup_self_update_is_not_a_toolchain_update() {
        let updates = parse_rustup_updates("rustup - update available : 1.29.1 -> 1.29.2");

        assert_eq!(updates.len(), 1);
        assert_eq!(
            rustup_update_commands(&updates).unwrap(),
            vec![vec!["self", "update"]]
        );
    }

    #[test]
    fn rustup_updates_toolchains_before_itself() {
        let updates = parse_rustup_updates(
            "nightly-x86_64-pc-windows-msvc - update available: 1.101.0-nightly (old) -> 1.101.0-nightly (new)\n\
             rustup - update available : 1.29.1 -> 1.29.2",
        );

        assert_eq!(
            rustup_update_commands(&updates).unwrap(),
            vec![
                vec![
                    "update",
                    "--no-self-update",
                    "nightly-x86_64-pc-windows-msvc"
                ],
                vec!["self", "update"],
            ]
        );
    }

    #[test]
    fn rustup_updates_only_selected_toolchains_without_duplicates() {
        let updates = vec![
            PackageUpdate::new("rustup:stable", "1.98.0", "1.99.0"),
            PackageUpdate::new("rustup:stable", "1.98.0", "1.99.0"),
            PackageUpdate::new("rustup:nightly", "old", "new"),
        ];

        assert_eq!(
            rustup_update_commands(&updates).unwrap(),
            vec![vec!["update", "--no-self-update", "stable", "nightly"]]
        );
    }

    #[test]
    fn rustup_empty_selection_does_not_update_all_toolchains() {
        assert!(rustup_update_commands(&[]).unwrap().is_empty());
    }

    #[test]
    fn rustup_rejects_invalid_selection_before_running_commands() {
        let updates = vec![
            PackageUpdate::new("rustup:rustup", "1.29.1", "1.29.2"),
            PackageUpdate::new("pip:example", "1", "2"),
        ];

        assert!(rustup_update_commands(&updates).is_err());
    }

    #[test]
    fn only_distribution_names_are_passed_to_pip_install() {
        for name in ["pip", "backports.tarfile", "my_package-2"] {
            assert!(valid_package_name(name));
        }
        for name in ["", "-r", "--user", "https://example.com", ".", "a b", "a\n"] {
            assert!(!valid_package_name(name));
        }
    }
}
