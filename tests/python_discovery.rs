//! Изолированные проверки поиска Python и uv. PATH содержит только тестовые программы.

mod support;

use std::{fs, path::Path};
use support::{cli, run, tool};

fn store_alias(directory: &Path, name: &str) {
    tool(
        directory,
        name,
        "echo Python was not found 1>&2\nexit /b 9009",
        "echo 'Python was not found' >&2\nexit 49",
    );
}

fn interpreter(directory: &Path, name: &str) {
    let python = directory.join(if cfg!(windows) {
        "runtime.cmd"
    } else {
        "runtime"
    });
    let json = serde_json::json!({"executable": python}).to_string();
    let records = r#"[{"name":"example","version":"1.0","latest_version":"2.0"}]"#;
    tool(
        directory,
        "runtime",
        &format!("if not \"%~1 %~2 %~3\"==\"-m pip list\" exit /b 42\necho {records}"),
        &format!("test \"$1 $2 $3\" = '-m pip list' || exit 42\necho '{records}'"),
    );
    let first = if name == "py" { "-3" } else { "-I" };
    tool(
        directory,
        name,
        &format!(
            "if not \"%~1\"==\"{first}\" exit /b 43\nif not \"%PYTHON_MANAGER_AUTOMATIC_INSTALL%\"==\"false\" exit /b 44\necho {json}"
        ),
        &format!(
            "test \"$1\" = '{first}' && test \"$PYTHON_MANAGER_AUTOMATIC_INSTALL\" = false || exit 43\necho '{json}'"
        ),
    );
}

#[test]
fn store_alias_is_not_a_python_installation() {
    let folder = tempfile::tempdir().unwrap();
    store_alias(folder.path(), "python");
    store_alias(folder.path(), "python3");
    let output = run(
        cli(&[folder.path()]).args(["--language", "ru", "--check", "--only", "pip"]),
        true,
    );
    assert!(output.contains("Python 3"), "{output}");
    assert!(!output.contains("9009") && !output.contains("Ошибка"));
}

#[test]
fn python_behind_an_alias_python3_and_py_launcher_all_work() {
    for name in ["python", "python3", "py"] {
        let folder = tempfile::tempdir().unwrap();
        let runtime = folder.path().join("Python with spaces");
        store_alias(folder.path(), "python");
        interpreter(&runtime, name);
        let output = run(
            cli(&[folder.path(), &runtime]).args(["--check", "--only", "pip"]),
            true,
        );
        assert!(
            output.contains("example") && output.contains("2.0"),
            "{name}: {output}"
        );
    }
}

#[test]
fn interpreter_switch_after_check_stops_installation() {
    let folder = tempfile::tempdir().unwrap();
    let dir = folder.path();
    interpreter(dir, "python");
    let other = tool(
        dir,
        "another",
        "echo attempted > installed\nexit /b 1",
        "echo attempted > installed\nexit 1",
    );
    let runtime = dir.join(if cfg!(windows) {
        "runtime.cmd"
    } else {
        "runtime"
    });
    let first = serde_json::json!({"executable": runtime}).to_string();
    let second = serde_json::json!({"executable": other}).to_string();
    tool(
        dir,
        "python",
        &format!("if exist probed (echo {second}) else (echo {first})\necho checked > probed"),
        &format!(
            "if [ -f probed ]; then echo '{second}'; else echo '{first}'; fi\necho checked > probed"
        ),
    );
    let output = cli(&[dir])
        .args(["--only", "pip", "--verbose", "--yes"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stdout}\n{stderr}");
    assert!(stdout.contains("example: 1.0 -> 2.0"), "{stdout}");
    assert!(stdout.contains("runtime"), "{stdout}");
    assert!(stderr.contains("Python installation changed"), "{stderr}");
    assert!(!dir.join("installed").exists());
}

#[test]
fn standalone_uv_checks_and_updates_the_first_copy_only() {
    let folder = tempfile::tempdir().unwrap();
    let active = folder.path().join("standalone copy");
    let other = folder
        .path()
        .join("Microsoft/WinGet/Packages/astral-sh.uv_abc");
    tool(
        &active,
        "uv",
        r#"
if "%~1"=="--version" (
    if exist installed (echo uv 0.14.0) else (echo uv 0.13.0)
    exit /b 0
)
if not "%~1 %~2"=="self update" exit /b 41
if "%~3"=="--dry-run" (
    if exist installed (echo Already on version v0.14.0) else (echo Would update uv from v0.13.0 to v0.14.0)
    exit /b 0
)
if not "%UV_NO_MODIFY_PATH%"=="1" exit /b 46
echo done >> installed
"#,
        r#"
if [ "$1" = "--version" ]; then
    if [ -f installed ]; then echo 'uv 0.14.0'; else echo 'uv 0.13.0'; fi
    exit 0
fi
test "$1 $2" = "self update" || exit 41
if [ "$3" = "--dry-run" ]; then
    if [ -f installed ]; then echo 'Already on version v0.14.0'; else echo 'Would update uv from v0.13.0 to v0.14.0'; fi
else
    test "$UV_NO_MODIFY_PATH" = "1" || exit 46
    echo done >> installed
fi
"#,
    );
    tool(
        &other,
        "uv",
        "echo unexpected > wrong-copy\nexit /b 2",
        "echo unexpected > wrong-copy\nexit 2",
    );
    let output = run(
        cli(&[&active, &other]).args(["--check", "--only", "uv"]),
        true,
    );
    assert!(output.contains("0.14.0"), "{output}");
    assert!(!active.join("installed").exists());
    run(
        cli(&[&active, &other])
            .env_remove("UV_NO_MODIFY_PATH")
            .args(["--only", "uv", "--yes"]),
        true,
    );
    assert_eq!(
        fs::read_to_string(active.join("installed"))
            .unwrap()
            .lines()
            .count(),
        1
    );
    assert!(!active.join("wrong-copy").exists());
}

#[test]
fn missing_pip_and_unreachable_index_have_different_statuses() {
    let folder = tempfile::tempdir().unwrap();
    interpreter(folder.path(), "python");
    tool(
        folder.path(),
        "runtime",
        "echo python: No module named pip 1>&2\nexit /b 1",
        "echo 'python: No module named pip' >&2\nexit 1",
    );
    let output = run(
        cli(&[folder.path()]).args(["--check", "--only", "pip"]),
        true,
    );
    assert!(output.contains("Python 3 with pip or uv"), "{output}");
    tool(
        folder.path(),
        "runtime",
        "echo Could not fetch URL 1>&2\necho []",
        "echo 'Could not fetch URL' >&2\necho '[]'",
    );
    let output = run(
        cli(&[folder.path()]).args(["--check", "--only", "pip"]),
        false,
    );
    assert!(output.contains("package index"), "{output}");
    assert!(!output.contains("Up to date"));
}

#[test]
fn uv_finds_local_python_and_updates_only_the_checked_environment() {
    let folder = tempfile::tempdir().unwrap();
    let directory = folder.path();
    store_alias(directory, "python");
    let runtime_dir = directory.join("Python with spaces");
    let runtime = runtime_dir.join(if cfg!(windows) {
        "runtime.cmd"
    } else {
        "runtime"
    });
    let python = serde_json::json!({"executable": runtime}).to_string();
    tool(
        &runtime_dir,
        "runtime",
        &format!("if not \"%~1\"==\"-I\" exit /b 1\necho {python}"),
        &format!("test \"$1\" = '-I' || exit 1\necho '{python}'"),
    );
    let updates = r#"[{"name":"example","version":"1.0","latest_version":"2.0"}]"#;
    tool(
        directory,
        "uv",
        &format!(
            r#"
echo %* >> calls
if "%~1 %~2"=="python find" (
    echo {}
    exit /b 0
)
if "%~1 %~2"=="pip install" (
    echo done > installed
    exit /b 0
)
if not "%~1 %~2"=="pip list" exit /b 45
if exist installed (echo []) else (echo {updates})
"#,
            runtime.display()
        ),
        &format!(
            r#"
echo "$@" >> calls
case "$1 $2" in
    "python find") echo '{}' ;;
    "pip list") if [ -f installed ]; then echo '[]'; else echo '{updates}'; fi ;;
    "pip install") echo done > installed ;;
    *) exit 45 ;;
esac
"#,
            runtime.display()
        ),
    );
    let output = run(cli(&[directory]).args(["--only", "pip", "--yes"]), true);
    assert!(output.contains("example"), "{output}");
    let calls = fs::read_to_string(directory.join("calls"))
        .unwrap()
        .replace('"', "");
    assert!(
        calls.contains(
            "python find --system --no-project --offline --no-python-downloads --no-cache"
        ),
        "{calls}"
    );
    assert!(
        calls.contains(&format!(
            "pip list --outdated --format=json --python {}",
            runtime.display()
        )),
        "{calls}"
    );
    assert!(calls.contains(&format!("pip install --upgrade example --python {} --no-python-downloads --no-break-system-packages", runtime.display())), "{calls}");
    assert_eq!(calls.matches("pip install").count(), 1);
    assert!(!calls.contains("--no-input"));
    assert!(!calls.contains("self update"));
}

#[test]
fn unsupported_self_update_is_not_reported_as_current_or_failed() {
    let folder = tempfile::tempdir().unwrap();
    let message = "error: Self-update is only available for uv binaries installed via the standalone installation scripts.";
    tool(
        folder.path(),
        "uv",
        &format!("echo {message} 1>&2\nexit /b 2"),
        &format!("echo '{message}' >&2\nexit 2"),
    );
    let output = run(
        cli(&[folder.path()]).args(["--check", "--only", "uv"]),
        true,
    );
    assert!(output.contains("original package manager"), "{output}");
    assert!(!output.contains("Up to date"));
}

#[test]
fn network_failures_remain_errors() {
    let folder = tempfile::tempdir().unwrap();
    tool(
        folder.path(),
        "uv",
        "echo network failure 1>&2\nexit /b 2",
        "echo 'network failure' >&2\nexit 2",
    );
    let output = run(
        cli(&[folder.path()]).args(["--check", "--only", "uv"]),
        false,
    );
    assert!(output.contains("network failure"), "{output}");
}

#[cfg(windows)]
#[test]
fn winget_owns_uv_and_only_receives_one_targeted_upgrade() {
    let folder = tempfile::tempdir().unwrap();
    let dir = folder
        .path()
        .join(r"Microsoft\WinGet\Packages\astral-sh.uv_Microsoft.Winget.Source_8wekyb3d8bbwe");
    tool(&dir, "uv", "echo unexpected > uv-called\nexit /b 2", "");
    tool(
        &dir,
        "winget",
        r#"
echo %* >> calls
if "%~1"=="upgrade" if "%~2"=="--id" (
    echo done > installed
    exit /b 0
)
if exist installed (
    echo uv               astral-sh.uv          0.14.0
    exit /b 0
)
echo Name             Id                    Version     Available
echo ---------------------------------------------------------------
echo uv               astral-sh.uv          0.13.0      0.14.0
"#,
        "",
    );

    let output = run(
        cli(&[&dir]).args(["--only", "uv", "--skip-system", "--check"]),
        true,
    );
    assert!(output.contains("Update via winget"), "{output}");
    assert!(!dir.join("calls").exists());
    let output = run(
        cli(&[&dir]).args(["--only", "uv", "--only", "winget", "--check"]),
        true,
    );
    assert_eq!(output.matches("0.14.0").count(), 1, "{output}");
    assert!(!dir.join("installed").exists());
    let output = run(cli(&[&dir]).args(["--only", "uv", "--check"]), true);
    assert!(output.contains("0.14.0"), "{output}");
    assert!(!dir.join("installed").exists());
    run(cli(&[&dir]).args(["--only", "uv", "--yes"]), true);
    assert!(!dir.join("uv-called").exists());
    let calls = fs::read_to_string(dir.join("calls"))
        .unwrap()
        .replace('"', "");
    assert!(
        calls.contains("list --id astral-sh.uv --exact --source winget"),
        "{calls}"
    );
    assert_eq!(
        calls.matches("upgrade --id astral-sh.uv --exact").count(),
        1,
        "{calls}"
    );
    assert!(!calls.contains("--all"));
}
