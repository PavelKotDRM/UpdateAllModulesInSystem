//! Изоляция интеграционных тестов от установленных системных менеджеров.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

pub(super) fn tool(directory: &Path, name: &str, windows: &str, unix: &str) -> PathBuf {
    fs::create_dir_all(directory).unwrap();
    let mut path = directory.join(name);
    if cfg!(windows) {
        path.set_extension("cmd");
        fs::write(&path, format!("@echo off\r\n{windows}\r\n")).unwrap();
    } else {
        fs::write(&path, format!("#!/bin/sh\n{unix}\n")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    path
}

pub(super) fn cli(paths: &[&Path]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_update_all_modules"));
    command
        .env("PATH", env::join_paths(paths).unwrap())
        .env("PATHEXT", ".EXE;.CMD")
        .current_dir(paths[0]);
    command
}

pub(super) fn run(command: &mut Command, success: bool) -> String {
    let output = command.output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        output.status.success(),
        success,
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    stdout.into_owned()
}
