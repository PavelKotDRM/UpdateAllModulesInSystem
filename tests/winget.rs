//! Проверки WinGet через единственный тестовый winget.cmd в PATH.
#![cfg(windows)]

mod support;

use std::fs;
use support::{cli, run, tool};

const LAUNCHER: &str = "EpicGames.EpicGamesLauncher";
const SERVICES: &str = "EpicGames.EpicOnlineServices";

fn fake_winget(current: &str, fresh: &str, with_services: bool) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let row = |name: &str, id: &str, version: &str, next: &str| {
        format!("echo {name:<26}{id:<32}{version:<14}{next:<14}winget")
    };
    let services = if with_services {
        row("Epic Online Services", SERVICES, "5.7.0", "5.8.0")
    } else {
        String::new()
    };
    let script = format!(
        r#"
echo %* >> calls
if "%~1"=="upgrade" if "%~2"=="--id" if exist installer-failure (
    echo The install technology is different
    exit /b 1603
)
if "%~1"=="upgrade" if "%~2"=="--id" exit /b 0
echo {name:<26}{id:<32}{version:<14}{next:<14}Source
echo --------------------------------------------------------------------------------------------
if "%~1"=="list" goto recheck
{original}
{services}
exit /b 0
:recheck
{refreshed}
exit /b 0
"#,
        name = "Name",
        id = "Id",
        version = "Version",
        next = "Available",
        original = row("Epic Games Launcher", LAUNCHER, current, "1.3.210.0"),
        refreshed = row("Epic Games Launcher", LAUNCHER, fresh, "1.3.210.0"),
    );
    tool(dir.path(), "winget", &script, "");
    dir
}

fn calls(folder: &tempfile::TempDir) -> String {
    let calls = fs::read_to_string(folder.path().join("calls"))
        .unwrap()
        .replace('"', "");
    assert!(!calls.contains("--all"), "{calls}");
    assert!(!calls.contains("uninstall"), "{calls}");
    calls
}

#[test]
fn preview_alone_is_a_manual_check_even_with_yes() {
    let folder = fake_winget("0.139.0", "0.139.0", false);
    let output = run(
        cli(&[folder.path()]).args(["--only", "winget", "--yes", "--language", "ru"]),
        true,
    );
    assert!(output.contains("Проверить вручную"), "{output}");
    assert!(output.contains("Epic Games Launcher 0.139.0"), "{output}");
    assert!(output.contains("Legacy 1.3.210.0"), "{output}");
    let calls = calls(&folder);
    assert_eq!(calls.lines().count(), 1, "{calls}");
    assert!(calls.starts_with("upgrade --accept-source-agreements"));
}

#[test]
fn preview_skips_only_the_launcher_and_installs_online_services() {
    let folder = fake_winget("0.139.0", "0.139.0", true);
    let output = run(
        cli(&[folder.path()]).args(["--only", "winget", "--yes", "--verbose", "--language", "en"]),
        true,
    );
    assert!(output.contains("Legacy 1.3.210.0"), "{output}");
    assert!(output.contains("Settings"), "{output}");
    assert!(!output.contains("winget:Epic Games Launcher"), "{output}");
    let calls = calls(&folder);
    assert_eq!(calls.matches("upgrade --id").count(), 1, "{calls}");
    assert!(calls.contains(&format!("upgrade --id {SERVICES} --exact")));
    assert!(!calls.contains(LAUNCHER), "{calls}");
}

#[test]
fn legacy_upgrade_targets_only_the_rechecked_version() {
    let folder = fake_winget("1.3.201.0", "1.3.201.0", false);
    run(
        cli(&[folder.path()]).args(["--only", "winget", "--yes"]),
        true,
    );
    let calls = calls(&folder);
    assert!(calls.contains(&format!("list --id {LAUNCHER} --exact --source winget")));
    assert!(calls.contains(&format!(
        "upgrade --id {LAUNCHER} --exact --source winget --version 1.3.210.0"
    )));
    assert_eq!(calls.matches("upgrade --id").count(), 1, "{calls}");
}

#[test]
fn changing_editions_after_scan_stops_only_the_launcher() {
    let folder = fake_winget("1.3.201.0", "0.139.0", true);
    let output = run(
        cli(&[folder.path()]).args(["--only", "winget", "--yes", "--verbose", "--language", "en"]),
        false,
    );
    assert!(output.contains("Scan again"), "{output}");
    let calls = calls(&folder);
    assert!(calls.contains(&format!("list --id {LAUNCHER}")));
    assert!(!calls.contains(&format!("upgrade --id {LAUNCHER}")));
    assert!(calls.contains(&format!("upgrade --id {SERVICES} --exact")));
}

#[test]
fn installer_failure_keeps_the_code_and_advice_in_non_verbose_cli() {
    let folder = fake_winget("1.3.201.0", "1.3.201.0", false);
    fs::write(folder.path().join("installer-failure"), "").unwrap();
    let result = cli(&[folder.path()])
        .args(["--only", "winget", "--yes", "--language", "en"])
        .output()
        .unwrap();
    assert!(!result.status.success());
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(error.contains("0x00000643"), "{error}");
    assert!(error.contains("launcher settings"), "{error}");
    assert!(!error.contains("uninstall"), "{error}");
    assert_eq!(calls(&folder).matches("upgrade --id").count(), 1);
}
