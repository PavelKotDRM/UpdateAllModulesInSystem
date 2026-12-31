//! Формирует минимальные Git-метаданные для `build_info`.

use anyhow::Result;
use std::{env, path::PathBuf, process::Command};
use vergen_gitcl::{Emitter, Gitcl};

fn main() -> Result<()> {
    // У архива исходников нет истории. В рабочей копии .git может быть
    // файлом (worktree) или находиться выше каталога пакета.
    let package_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?);
    if env::var_os("GIT_DIR").is_some()
        || package_dir.ancestors().any(|dir| dir.join(".git").exists())
    {
        let git = Gitcl::builder()
            .branch(true)
            .commit_timestamp(true)
            .sha(true)
            .dirty(true)
            .build();
        Emitter::default().add_instructions(&git)?.emit()?;
    }

    for name in ["HOST", "TARGET", "PROFILE", "OPT_LEVEL", "DEBUG"] {
        println!("cargo:rustc-env=BUILD_{name}={}", env::var(name)?);
    }

    let rustc = env::var("RUSTC").unwrap_or_else(|_| "rustc".to_owned());
    let rustc_version = Command::new(rustc)
        .arg("--version")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|version| version.trim().to_owned())
        .unwrap_or_else(|| "неизвестно".to_owned());
    println!("cargo:rustc-env=BUILD_RUSTC_VERSION={rustc_version}");

    embed_windows_resources()?;

    Ok(())
}

/// Встраивает в Windows-EXE значок, VERSIONINFO и манифест приложения.
///
/// Неподписанные EXE без сведений об издателе и манифеста чаще получают
/// эвристические срабатывания антивирусов.
fn embed_windows_resources() -> Result<()> {
    const MANIFEST: &str = "windows/app.manifest";
    const ICON: &str = "windows/app.ico";
    println!("cargo:rerun-if-changed={MANIFEST}");
    println!("cargo:rerun-if-changed={ICON}");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return Ok(());
    }

    let mut resource = winresource::WindowsResource::new();
    resource.set_icon(ICON);
    resource.set_manifest_file(MANIFEST);
    resource.compile()?;
    Ok(())
}
