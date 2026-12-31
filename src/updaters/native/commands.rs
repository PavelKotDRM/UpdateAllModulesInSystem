//! Запускаем только одобренную команду и только для проверенного экземпляра.
//! Проверка версии не вызывает ни одну из команд установки.

use super::{App, Installation, Result, Scope, Version, inspect};
use crate::localization::current_language;
use crate::updater::{
    CommandOutput, UpdaterError, capture_configured, stream_installer_configured,
};
use crate::updaters::{common::ensure_success, installer};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::Sender;

fn docker_plugin(path: &Path) -> Result<PathBuf> {
    Ok(path
        .parent()
        .ok_or_else(|| App::Docker.untrusted())?
        .join(r"resources\cli-plugins\docker-desktop.exe"))
}

fn configure_docker(command: &mut Command) {
    // Проверяем локальный движок, даже если пользователь работает с удалённым.
    for variable in [
        "DOCKER_HOST",
        "DOCKER_CONTEXT",
        "DOCKER_TLS",
        "DOCKER_TLS_VERIFY",
        "DOCKER_CERT_PATH",
        "DOCKER_API_VERSION",
    ] {
        command.env_remove(variable);
    }
}

fn docker_capture(program: &Path, args: &[&str]) -> Result<CommandOutput> {
    let path = program.to_str().ok_or_else(|| App::Docker.untrusted())?;
    let args = args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
    capture_configured(path, &args, configure_docker)
}

fn parse_docker(output: &CommandOutput, current: Version) -> Result<Version> {
    let text = output.merged_text();
    if !output.success && text.contains("Docker Desktop is not running") {
        return Err(UpdaterError::ManagedExternally(Some("Docker Desktop")));
    }
    ensure_success("docker desktop update --check-only", output)?;
    let line = text
        .trim()
        .lines()
        .next()
        .and_then(|line| line.strip_prefix("Docker Desktop "))
        .ok_or_else(|| App::Docker.invalid())?;
    if let Some(raw) = line.strip_suffix(" is already the latest version")
        && Version::parse(raw) == Some(current)
    {
        return Ok(current);
    }
    if let Some(raw) = line.strip_suffix(" is available:")
        && let Some(version) = Version::parse(raw)
        && version > current
    {
        return Ok(version);
    }
    Err(App::Docker.invalid())
}

pub(super) fn docker_version(installed: &Installation) -> Result<Version> {
    let plugin = docker_plugin(&installed.path)?;
    let output = docker_capture(&plugin, &["desktop", "update", "--check-only"])?;
    parse_docker(&output, installed.version)
}

fn docker_engine(table: &str) -> Option<&'static str> {
    let mut engines = table.lines().filter_map(|line| {
        let mut fields = line.split_whitespace();
        let name = fields.next()?;
        (fields.next()? == "*").then_some(name)
    });
    let pipe = match engines.next()? {
        "linux" => "npipe:////./pipe/dockerDesktopLinuxEngine",
        "windows" => "npipe:////./pipe/dockerDesktopWindowsEngine",
        _ => return None,
    };
    engines.next().is_none().then_some(pipe)
}

fn docker_idle(path: &Path) -> Result<()> {
    let busy = || {
        UpdaterError::Message(
            crate::tr!(current_language(), updater, native_docker_active).to_owned(),
        )
    };
    let engines = docker_capture(&docker_plugin(path)?, &["desktop", "engine", "ls"])?;
    if !engines.success {
        return Err(busy());
    }
    let engine = docker_engine(&engines.stdout).ok_or_else(busy)?;
    let cli = path
        .parent()
        .ok_or_else(busy)?
        .join(r"resources\bin\docker.exe");
    let containers = docker_capture(&cli, &["--host", engine, "ps", "--quiet"])?;
    if !containers.success || !containers.stdout.trim().is_empty() {
        return Err(busy());
    }
    Ok(())
}

fn arguments(installed: &Installation, silent: bool) -> Result<Vec<String>> {
    let args = match installed.app {
        App::Wsl => vec!["--update", "--web-download"],
        App::Docker => vec!["desktop", "update", "--quiet"],
        App::Studio => {
            let Scope::Studio { root, .. } = &installed.scope else {
                return Err(App::Studio.stale());
            };
            let root = root
                .to_str()
                .filter(|_| root.is_absolute())
                .ok_or_else(|| App::Studio.stale())?;
            vec![
                "update",
                "--installPath",
                root,
                if silent { "--quiet" } else { "--passive" },
                "--norestart",
            ]
        }
        App::Vlc | App::Wireshark => vec!["/S"],
        App::Bruno | App::Bitwarden => vec!["--updated", "/S", "/allusers"],
        App::Git | App::Code | App::Telegram => {
            let mut args = vec![
                if silent { "/VERYSILENT" } else { "/SILENT" },
                "/SP-",
                "/SUPPRESSMSGBOXES",
                "/NOCLOSEAPPLICATIONS",
                "/NOFORCECLOSEAPPLICATIONS",
                "/NORESTARTAPPLICATIONS",
                "/NORESTART",
                "/RESTARTEXITCODE=3010",
            ];
            if installed.app == App::Code {
                args.push("/MERGETASKS=!runcode");
            }
            args
        }
    };
    Ok(args.into_iter().map(str::to_owned).collect())
}

pub(super) fn apply(
    installed: &Installation,
    setup: Option<&super::releases::Prepared>,
    silent: bool,
    log: &Sender<String>,
) -> Result<()> {
    let app = installed.app;
    let program = match (app, setup) {
        (App::Wsl, None) => installed.path.clone(),
        (App::Docker, None) => {
            docker_idle(&installed.path)?;
            docker_plugin(&installed.path)?
        }
        (App::Studio, None) => inspect::studio_installer()
            .ok_or_else(|| app.stale())?
            .join("setup.exe"),
        (
            App::Vlc
            | App::Git
            | App::Code
            | App::Telegram
            | App::Wireshark
            | App::Bruno
            | App::Bitwarden,
            Some(file),
        ) => file.setup.path.clone(),
        _ => return Err(app.untrusted()),
    };
    let mut args = arguments(installed, silent)?;
    if app == App::Bitwarden {
        let payload = setup
            .and_then(|s| s.payload.as_ref())
            .ok_or_else(|| app.untrusted())?;
        let path = payload.path.to_str().ok_or_else(|| app.untrusted())?;
        args.push(format!("--package-file={path}"));
    }
    // VS Installer нельзя запускать из его собственного каталога.
    let directory = installer::system_directory()?;
    let output = stream_installer_configured(
        program.to_str().ok_or_else(|| app.untrusted())?,
        &args,
        log,
        |command| {
            command.current_dir(directory);
            match app {
                App::Wsl => {
                    command.env("WSL_UTF8", "1");
                }
                App::Docker => configure_docker(command),
                _ => {}
            }
        },
    )?;
    if output.exit_code == Some(3010) {
        return Err(UpdaterError::Message(crate::tr!(
            current_language(),
            updater,
            native_reboot,
            app = installed.title
        )));
    }
    ensure_success(&installed.title, &output)
}

#[cfg(test)]
mod tests {
    use super::super::tests::example;
    use super::*;
    use crate::updater::{CommandExecutor, with_command_executor};
    use std::sync::Arc;

    fn output(text: &str, success: bool) -> CommandOutput {
        CommandOutput {
            success,
            stdout: text.into(),
            stderr: String::new(),
            exit_code: Some(i32::from(!success)),
        }
    }

    #[test]
    fn docker_requires_a_known_response_instead_of_guessing_from_release_notes() {
        let version = Version([4, 103, 0, 0]);
        let check = |line| parse_docker(&output(line, true), version);
        assert_eq!(
            check("Docker Desktop 4.103.0 is already the latest version\n").unwrap(),
            version
        );
        assert_eq!(
            check("Docker Desktop 4.104.1 is available:\r\nFixes 4.100.0").unwrap(),
            Version([4, 104, 1, 0])
        );
        for line in [
            "",
            "Unexpected error 4.104.0",
            "Docker Desktop 4.102.0 is available:",
            "Docker Desktop 4.104.0-beta is available:",
            "Docker Desktop 4.102.0 is already the latest version",
        ] {
            assert!(check(line).is_err());
        }
        let stopped = parse_docker(&output("Docker Desktop is not running", false), version);
        assert!(matches!(
            stopped,
            Err(UpdaterError::ManagedExternally(Some("Docker Desktop")))
        ));
        assert!(
            parse_docker(
                &output("Docker Desktop 4.104.0 is available:", false),
                version
            )
            .is_err()
        );
    }

    struct DockerMock {
        running: bool,
        success: bool,
    }
    impl CommandExecutor for DockerMock {
        fn capture(&self, program: &str, args: &[String]) -> Result<CommandOutput> {
            if program.ends_with("docker-desktop.exe") {
                if args == ["desktop", "engine", "ls"] {
                    return Ok(output(
                        "Name Description\nlinux *   Linux engine\nwindows  Windows engine",
                        true,
                    ));
                }
                assert_eq!(args, ["desktop", "update", "--check-only"]);
                return Ok(output("Docker Desktop 1.3.0 is available:", true));
            }
            assert!(program.ends_with("docker.exe"));
            assert_eq!(
                args,
                [
                    "--host",
                    "npipe:////./pipe/dockerDesktopLinuxEngine",
                    "ps",
                    "--quiet"
                ]
            );
            Ok(output(
                if self.running { "f00abc\n" } else { "" },
                self.success,
            ))
        }

        fn stream(&self, _: &str, _: &[String], _: &Sender<String>) -> Result<CommandOutput> {
            panic!("must never apply Docker updates in a check")
        }
    }

    #[test]
    fn docker_checks_the_local_engine_and_never_stops_containers() {
        let app = example(App::Docker);
        for (running, success) in [(true, true), (false, true), (false, false)] {
            with_command_executor(Arc::new(DockerMock { running, success }), || {
                assert_eq!(docker_version(&app).unwrap(), Version([1, 3, 0, 0]));
                assert_eq!(docker_idle(&app.path).is_ok(), !running && success);
            });
        }
        assert_eq!(
            docker_engine("windows * Windows engine"),
            Some("npipe:////./pipe/dockerDesktopWindowsEngine")
        );
        for invalid in [
            "",
            "linux Test",
            "remote * active",
            "linux * active\nwindows * active",
        ] {
            assert!(docker_engine(invalid).is_none());
        }
    }

    #[test]
    fn native_commands_do_not_change_channels_force_closure_or_upgrade_other_instances() {
        for silent in [true, false] {
            let wsl = arguments(&example(App::Wsl), silent).unwrap();
            assert_eq!(wsl, ["--update", "--web-download"]);
            let docker = arguments(&example(App::Docker), silent).unwrap();
            assert_eq!(docker, ["desktop", "update", "--quiet"]);
            let mut studio = example(App::Studio);
            assert!(arguments(&studio, silent).is_err());
            let root = std::env::temp_dir().join("Example Studio");
            studio.scope = Scope::Studio {
                major: 18,
                root: root.clone(),
            };
            let args = arguments(&studio, silent).unwrap();
            assert_eq!(
                args,
                [
                    "update",
                    "--installPath",
                    root.to_str().unwrap(),
                    if silent { "--quiet" } else { "--passive" },
                    "--norestart"
                ]
            );
            assert_eq!(arguments(&example(App::Vlc), silent).unwrap(), ["/S"]);
            assert_eq!(arguments(&example(App::Wireshark), silent).unwrap(), ["/S"]);
            for app in [App::Git, App::Code, App::Telegram] {
                let args = arguments(&example(app), silent).unwrap();
                for flag in [
                    "/NORESTART",
                    "/NOCLOSEAPPLICATIONS",
                    "/NOFORCECLOSEAPPLICATIONS",
                    if silent { "/VERYSILENT" } else { "/SILENT" },
                ] {
                    assert!(args.iter().any(|arg| arg == flag));
                }
                assert!(
                    !args
                        .iter()
                        .any(|arg| arg == "/FORCECLOSEAPPLICATIONS" || arg == "/CLOSEAPPLICATIONS")
                );
                assert_eq!(
                    args.iter().any(|a| a == "/MERGETASKS=!runcode"),
                    app == App::Code
                );
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn only_the_prepared_file_and_its_verified_payload_reach_the_installer() {
        use crate::updaters::native::releases::Prepared;
        use std::sync::Mutex;

        #[derive(Default)]
        struct RecordingExecutor {
            calls: Mutex<Vec<(String, Vec<String>)>>,
        }

        impl CommandExecutor for RecordingExecutor {
            fn capture(&self, _: &str, _: &[String]) -> Result<CommandOutput> {
                panic!("unexpected inspection")
            }

            fn stream(
                &self,
                program: &str,
                args: &[String],
                _: &Sender<String>,
            ) -> Result<CommandOutput> {
                self.calls
                    .lock()
                    .unwrap()
                    .push((program.into(), args.to_vec()));
                Ok(output("", true))
            }
        }

        let log = std::sync::mpsc::channel().0;
        let executor = Arc::new(RecordingExecutor::default());
        with_command_executor(executor.clone(), || {
            for app in [
                App::Git,
                App::Code,
                App::Telegram,
                App::Vlc,
                App::Wireshark,
                App::Bruno,
                App::Bitwarden,
            ] {
                let installed = example(app);
                assert!(apply(&installed, None, true, &log).is_err());
                let mut prepared = Prepared {
                    setup: installer::inert_download("setup.exe"),
                    payload: None,
                };
                if app == App::Bitwarden {
                    assert!(apply(&installed, Some(&prepared), true, &log).is_err());
                    prepared.payload = Some(installer::inert_download("package.nsis.7z"));
                }
                apply(&installed, Some(&prepared), true, &log).unwrap();
                let (program, args) = executor.calls.lock().unwrap().pop().unwrap();
                assert_eq!(program, prepared.setup.path.to_str().unwrap());
                assert!(executor.calls.lock().unwrap().is_empty());
                if matches!(app, App::Bitwarden | App::Bruno) {
                    assert_eq!(&args[..3], ["--updated", "/S", "/allusers"]);
                    assert!(!args.iter().any(|a| a == "--force-run"));
                    if let Some(archive) = prepared.payload.as_ref() {
                        assert_eq!(
                            args[3],
                            format!("--package-file={}", archive.path.display())
                        );
                        assert_eq!(args.len(), 4);
                    } else {
                        assert_eq!(args.len(), 3);
                    }
                }
                assert!(apply(&example(App::Wsl), Some(&prepared), true, &log).is_err());
            }
            let wsl = example(App::Wsl);
            apply(&wsl, None, true, &log).unwrap();
            let (program, args) = executor.calls.lock().unwrap().pop().unwrap();
            assert_eq!(program, wsl.path.to_str().unwrap());
            assert_eq!(args, ["--update", "--web-download"]);
            assert!(executor.calls.lock().unwrap().is_empty());
        });
    }
}
