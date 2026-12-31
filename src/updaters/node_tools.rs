//! Обновляторы для Node.js-экосистемы (`npm`, `pnpm`) и проверка версии Node.js.

use crate::model::PackageUpdate;
use crate::system;
use crate::updater::{CommandOutput, UpdaterError, capture_command, find_command};
use crate::updaters::common::{ensure_success, stream_checked};
use crate::updaters::http_client::{http_client, installer_client};
use crate::updaters::installer;
use semver::Version;
use serde_json::Value;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

const SELF_UPDATE_SCOPE: &str = "самообновление";
const PNPM_EXECUTABLE_PACKAGE: &str = "@pnpm/exe";
const NODE_RELEASE_INDEX_URL: &str = "https://nodejs.org/dist/index.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NodeInstallMethod {
    Nvm,
    Fnm,
    Winget(&'static str),
    Homebrew,
    OfficialMsi,
    Unknown,
}

pub(super) fn npm_installed() -> bool {
    system::command_available("npm")
}

pub(super) fn npm_check_updates() -> Result<Vec<PackageUpdate>, UpdaterError> {
    let mut updates = check_cli_version("npm", "npm", "npm")?;
    let output = capture_command(
        "npm",
        &[
            "outdated".to_owned(),
            "--global".to_owned(),
            "--json".to_owned(),
        ],
    )?;
    updates.extend(
        parse_outdated_packages("npm", &output)?
            .into_iter()
            .filter(|update| update.name != "npm"),
    );
    Ok(updates)
}

pub(super) fn npm_apply_updates(
    force_yes: bool,
    selected_updates: &[PackageUpdate],
    log_sender: &Sender<String>,
) -> Result<(), UpdaterError> {
    let updates = selected_or_detected(selected_updates, npm_check_updates)?;
    if updates.is_empty() {
        let _ = log_sender.send(
            crate::tr!(
                crate::localization::current_language(),
                updater,
                npm_updates_not_found
            )
            .to_owned(),
        );
        return Ok(());
    }

    let mut args = vec!["install".to_owned(), "--global".to_owned()];
    if force_yes {
        args.push("--yes".to_owned());
    }
    args.extend(
        updates
            .into_iter()
            .map(|update| format!("{}@latest", update.name)),
    );
    stream_checked("npm", &args, log_sender)
}

pub(super) fn pnpm_installed() -> bool {
    system::command_available("pnpm")
}

pub(super) fn pnpm_check_updates() -> Result<Vec<PackageUpdate>, UpdaterError> {
    let mut updates = check_cli_version("pnpm", "pnpm", "pnpm")?;
    let output = capture_command(
        "pnpm",
        &[
            "outdated".to_owned(),
            "--global".to_owned(),
            "--format".to_owned(),
            "json".to_owned(),
        ],
    )?;
    updates.extend(
        parse_outdated_packages("pnpm", &output)?
            .into_iter()
            .filter(|update| !is_pnpm_self_package(&update.name)),
    );
    Ok(updates)
}

fn is_pnpm_self_package(package_name: &str) -> bool {
    matches!(package_name, "pnpm" | PNPM_EXECUTABLE_PACKAGE)
}

pub(super) fn pnpm_apply_updates(
    _force_yes: bool,
    selected_updates: &[PackageUpdate],
    log_sender: &Sender<String>,
) -> Result<(), UpdaterError> {
    let updates = selected_or_detected(selected_updates, pnpm_check_updates)?;
    if updates.is_empty() {
        let _ = log_sender.send(
            crate::tr!(
                crate::localization::current_language(),
                updater,
                pnpm_updates_not_found
            )
            .to_owned(),
        );
        return Ok(());
    }

    let (self_updates, global_updates): (Vec<_>, Vec<_>) = updates
        .into_iter()
        .partition(|update| update.scope.as_deref() == Some(SELF_UPDATE_SCOPE));
    for update in self_updates {
        stream_checked("pnpm", &pnpm_self_update_args(&update), log_sender)?;
    }

    if global_updates.is_empty() {
        return Ok(());
    }

    let mut args = vec![
        "update".to_owned(),
        "--global".to_owned(),
        "--latest".to_owned(),
    ];
    args.extend(global_updates.into_iter().map(|update| update.name));
    stream_checked("pnpm", &args, log_sender)
}

fn pnpm_self_update_args(update: &PackageUpdate) -> Vec<String> {
    vec!["self-update".to_owned(), update.available_version.clone()]
}

pub(super) fn node_installed() -> bool {
    system::command_available("node")
}

pub(super) fn node_check_updates() -> Result<Vec<PackageUpdate>, UpdaterError> {
    let path = super::common::resolved_tool("node")?;
    // В поставке Codex есть собственный Node.js. Обновлять его системным
    // MSI нельзя, даже если на компьютере есть отдельная установка Node.
    if path
        .to_ascii_lowercase()
        .contains(r"\windowsapps\openai.codex")
    {
        return Err(UpdaterError::ManagedExternally(Some("Codex")));
    }
    let current = current_node_version()?;

    crate::updater::check_cancellation()?;
    let response = http_client()?
        .get(NODE_RELEASE_INDEX_URL)
        .send()?
        .error_for_status()?;
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("unknown")
        .to_owned();
    let body = response.bytes()?;
    let releases = parse_node_release_index(&body, &content_type)?;
    let latest = latest_node_version(&releases).ok_or_else(|| {
        UpdaterError::Message(
            crate::tr!(
                crate::localization::current_language(),
                updater,
                node_official_version_missing
            )
            .to_owned(),
        )
    })?;

    if !newer_version(&current, &latest) {
        Ok(Vec::new())
    } else {
        let mut update = PackageUpdate::new("node", current, latest);
        update.checked_executable = Some(path);
        Ok(vec![update])
    }
}

fn parse_node_release_index(body: &[u8], content_type: &str) -> Result<Value, UpdaterError> {
    serde_json::from_slice(body).map_err(|error| {
        UpdaterError::Message(crate::tr!(
            crate::localization::current_language(),
            updater,
            node_release_index_invalid_json,
            url = NODE_RELEASE_INDEX_URL,
            content_type = content_type,
            error = error
        ))
    })
}

fn current_node_version() -> Result<String, UpdaterError> {
    #[cfg(unix)]
    {
        let node_path = find_command("node").unwrap_or_default();
        if node_path.to_ascii_lowercase().contains("nvm")
            && let Some(script) = nvm_script_path(&node_path)
            && let Some(nvm_dir) = script.parent()
            && nvm_dir.join("alias/default").is_file()
        {
            let (bash, args) = nvm_shell_command(&script, &["version", "default"])?;
            let output = capture_command(&bash, &args)?;
            ensure_success("nvm", &output)?;
            let default_text = output.merged_text();
            let default_version = default_text.trim();
            if !default_version.eq_ignore_ascii_case("n/a")
                && !default_version.eq_ignore_ascii_case("system")
            {
                let version = version_from_output(&output.stdout)
                    .filter(|version| Version::parse(version).is_ok());
                return version.ok_or_else(|| {
                    UpdaterError::Message(
                        crate::tr!(
                            crate::localization::current_language(),
                            updater,
                            node_nvm_version_invalid
                        )
                        .to_owned(),
                    )
                });
            }
        }
    }

    let current_output = capture_command("node", &["--version".to_owned()])?;
    ensure_success("node", &current_output)?;
    version_from_output(&current_output.stdout).ok_or_else(|| {
        UpdaterError::Message(
            crate::tr!(
                crate::localization::current_language(),
                updater,
                node_current_version_unknown
            )
            .to_owned(),
        )
    })
}

fn latest_node_version(releases: &Value) -> Option<String> {
    releases
        .as_array()?
        .iter()
        .filter_map(|release| release.get("version")?.as_str())
        .filter_map(|version| Version::parse(version.trim_start_matches('v')).ok())
        .filter(|version| version.pre.is_empty() && version.build.is_empty())
        .max()
        .map(|version| version.to_string())
}

fn newer_version(current: &str, available: &str) -> bool {
    match (Version::parse(current), Version::parse(available)) {
        (Ok(current), Ok(available)) => available.cmp_precedence(&current).is_gt(),
        _ => false,
    }
}

pub(super) fn node_apply_updates(
    force_yes: bool,
    selected_updates: &[PackageUpdate],
    log_sender: &Sender<String>,
) -> Result<(), UpdaterError> {
    let updates = selected_or_detected(selected_updates, node_check_updates)?;
    let Some(update) = updates.first() else {
        let _ = log_sender.send(
            crate::tr!(
                crate::localization::current_language(),
                updater,
                node_updates_not_found
            )
            .to_owned(),
        );
        return Ok(());
    };

    // WinGet или Homebrew могли уже установить Node в этой же очереди.
    super::common::verify_executable("node", &super::common::resolved_tool("node")?, &updates)?;
    if !newer_version(&current_node_version()?, &update.available_version) {
        let _ = log_sender.send(
            crate::tr!(
                crate::localization::current_language(),
                updater,
                node_updates_not_found
            )
            .to_owned(),
        );
        return Ok(());
    }
    let method = detect_node_install_method();
    let _ = log_sender.send(crate::tr!(
        crate::localization::current_language(),
        updater,
        node_install_method,
        method = node_install_method_label(method)
    ));
    match method {
        NodeInstallMethod::Nvm => apply_nvm_update(&update.available_version, log_sender),
        NodeInstallMethod::Fnm => stream_checked(
            "fnm",
            &[
                "install".to_owned(),
                update.available_version.clone(),
                "--use".to_owned(),
            ],
            log_sender,
        ),
        NodeInstallMethod::Winget(package_id) => {
            let mut args = vec![
                "upgrade".to_owned(),
                "--id".to_owned(),
                package_id.to_owned(),
                "--exact".to_owned(),
                "--accept-source-agreements".to_owned(),
                "--accept-package-agreements".to_owned(),
            ];
            if force_yes {
                args.push("--silent".to_owned());
            }
            stream_checked("winget", &args, log_sender)
        }
        NodeInstallMethod::Homebrew => stream_checked(
            "brew",
            &["upgrade".to_owned(), "node".to_owned()],
            log_sender,
        ),
        NodeInstallMethod::OfficialMsi => {
            install_official_node_msi(&update.available_version, log_sender)
        }
        NodeInstallMethod::Unknown => Err(UpdaterError::Message(
            crate::tr!(
                crate::localization::current_language(),
                updater,
                node_install_method_unknown
            )
            .to_owned(),
        )),
    }
}

fn detect_node_install_method() -> NodeInstallMethod {
    let node_path = find_command("node").unwrap_or_default();
    let lower_path = node_path.to_ascii_lowercase();
    if find_command("nvm").is_some()
        || (lower_path.contains("nvm") && nvm_script_path(&node_path).is_some())
    {
        return NodeInstallMethod::Nvm;
    }
    if find_command("fnm").is_some() || lower_path.contains("fnm") {
        return NodeInstallMethod::Fnm;
    }
    if find_command("brew").is_some() && command_succeeds("brew", &["list", "node"]) {
        return NodeInstallMethod::Homebrew;
    }
    if cfg!(target_os = "windows")
        && (windows_node_msi_registered() || is_official_windows_node_path(&node_path))
    {
        return NodeInstallMethod::OfficialMsi;
    }
    if let Some(package_id) = winget_node_package() {
        return NodeInstallMethod::Winget(package_id);
    }
    NodeInstallMethod::Unknown
}

fn nvm_script_path(node_path: &str) -> Option<PathBuf> {
    let nvm_dir = std::env::var_os("NVM_DIR").map(PathBuf::from);
    find_nvm_script(Path::new(node_path), nvm_dir.as_deref())
}

fn find_nvm_script(node_path: &Path, nvm_dir: Option<&Path>) -> Option<PathBuf> {
    nvm_dir
        .map(|directory| directory.join("nvm.sh"))
        .filter(|path| path.is_file())
        .or_else(|| {
            node_path
                .ancestors()
                .map(|directory| directory.join("nvm.sh"))
                .find(|path| path.is_file())
        })
}

#[cfg(any(unix, test))]
fn nvm_shell_args(nvm_dir: &Path, nvm_script: &Path, args: &[&str]) -> Vec<String> {
    let mut shell_args = vec![
        "-c".to_owned(),
        "export NVM_DIR=\"$1\"; . \"$2\"; shift 2; nvm \"$@\"".to_owned(),
        "nvm".to_owned(),
        nvm_dir.to_string_lossy().into_owned(),
        nvm_script.to_string_lossy().into_owned(),
    ];
    shell_args.extend(args.iter().map(|argument| (*argument).to_owned()));
    shell_args
}

#[cfg(unix)]
fn apply_nvm_update(version: &str, log_sender: &Sender<String>) -> Result<(), UpdaterError> {
    let node_path = find_command("node").ok_or_else(|| {
        UpdaterError::Message(
            crate::tr!(
                crate::localization::current_language(),
                updater,
                node_nvm_command_missing
            )
            .to_owned(),
        )
    })?;
    let script = nvm_script_path(&node_path).ok_or_else(|| {
        UpdaterError::Message(
            crate::tr!(
                crate::localization::current_language(),
                updater,
                node_nvm_script_missing
            )
            .to_owned(),
        )
    })?;

    for command_args in [vec!["install", version], vec!["alias", "default", version]] {
        let (bash, args) = nvm_shell_command(&script, &command_args)?;
        let output = crate::updater::stream_command(&bash, &args, log_sender)?;
        ensure_success("nvm", &output)?;
    }
    Ok(())
}

#[cfg(unix)]
fn nvm_shell_command(script: &Path, args: &[&str]) -> Result<(String, Vec<String>), UpdaterError> {
    let nvm_dir = script.parent().ok_or_else(|| {
        UpdaterError::Message(
            crate::tr!(
                crate::localization::current_language(),
                updater,
                node_nvm_script_invalid
            )
            .to_owned(),
        )
    })?;
    let bash = find_command("bash").ok_or_else(|| {
        UpdaterError::Message(
            crate::tr!(
                crate::localization::current_language(),
                updater,
                node_bash_required
            )
            .to_owned(),
        )
    })?;
    Ok((bash, nvm_shell_args(nvm_dir, script, args)))
}

#[cfg(not(unix))]
fn apply_nvm_update(version: &str, log_sender: &Sender<String>) -> Result<(), UpdaterError> {
    stream_checked(
        "nvm",
        &["install".to_owned(), version.to_owned()],
        log_sender,
    )?;
    stream_checked("nvm", &["use".to_owned(), version.to_owned()], log_sender)
}

fn winget_node_package() -> Option<&'static str> {
    find_command("winget")?;
    ["OpenJS.NodeJS", "OpenJS.NodeJS.LTS"]
        .into_iter()
        .find(|package_id| {
            command_succeeds(
                "winget",
                &[
                    "list",
                    "--id",
                    package_id,
                    "--exact",
                    "--accept-source-agreements",
                ],
            )
        })
}

fn command_succeeds(program: &str, args: &[&str]) -> bool {
    capture_command(
        program,
        &args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>(),
    )
    .is_ok_and(|output| output.success)
}

fn windows_node_msi_registered() -> bool {
    if !cfg!(target_os = "windows") || find_command("reg").is_none() {
        return false;
    }
    [
        r"HKLM\Software\Microsoft\Windows\CurrentVersion\Uninstall",
        r"HKLM\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall",
    ]
    .into_iter()
    .any(|key| {
        capture_command(
            "reg",
            &[
                "query".to_owned(),
                key.to_owned(),
                "/s".to_owned(),
                "/f".to_owned(),
                "Node.js".to_owned(),
            ],
        )
        .is_ok_and(|output| output.success && output.merged_text().contains("Node.js"))
    })
}

pub(super) fn is_official_windows_node_path(path: &str) -> bool {
    let normalized = path.replace('/', "\\").to_ascii_lowercase();
    let absolute = normalized.strip_prefix(r"\\?\").unwrap_or(&normalized);
    matches!(
        absolute.get(1..),
        Some(r":\program files\nodejs\node.exe" | r":\program files (x86)\nodejs\node.exe")
    )
}

fn node_install_method_label(method: NodeInstallMethod) -> &'static str {
    let language = crate::localization::current_language();
    match method {
        NodeInstallMethod::Nvm => "nvm",
        NodeInstallMethod::Fnm => "fnm",
        NodeInstallMethod::Winget(_) => "winget",
        NodeInstallMethod::Homebrew => "Homebrew",
        NodeInstallMethod::OfficialMsi => crate::tr!(language, updater, node_official_msi),
        NodeInstallMethod::Unknown => crate::tr!(language, updater, unknown),
    }
}

fn install_official_node_msi(
    version: &str,
    log_sender: &Sender<String>,
) -> Result<(), UpdaterError> {
    let architecture = node_msi_architecture().ok_or_else(|| {
        UpdaterError::Message(crate::tr!(
            crate::localization::current_language(),
            updater,
            node_msi_unsupported_arch,
            architecture = std::env::consts::ARCH
        ))
    })?;
    let url = node_msi_url(version, architecture);
    let expected = fetch_node_checksum(version, architecture)?;
    let _ = log_sender.send(crate::tr!(
        crate::localization::current_language(),
        updater,
        node_downloading_installer,
        url = url
    ));
    let msi = installer::download(&url, "node.msi", log_sender)?;
    let _ = log_sender.send(
        crate::tr!(
            crate::localization::current_language(),
            updater,
            node_verify
        )
        .to_owned(),
    );
    verify_node_msi(&msi.path, &expected)?;
    let msiexec = installer::system_directory()?.join("msiexec.exe");

    let args = vec![
        "/i".to_owned(),
        msi.path
            .to_str()
            .ok_or_else(node_integrity_error)?
            .to_owned(),
        "/passive".to_owned(),
        "/norestart".to_owned(),
    ];
    crate::updater::stream_installer(
        msiexec.to_str().ok_or_else(node_integrity_error)?,
        &args,
        log_sender,
        msi.path.parent().ok_or_else(node_integrity_error)?,
    )
    .and_then(|output| {
        if output.success || output.exit_code == Some(3010) {
            Ok(())
        } else {
            ensure_success("msiexec", &output)
        }
    })
}

fn node_msi_architecture() -> Option<&'static str> {
    match std::env::consts::ARCH {
        "x86_64" => Some("x64"),
        "aarch64" => Some("arm64"),
        "x86" => Some("x86"),
        _ => None,
    }
}

fn node_msi_url(version: &str, architecture: &str) -> String {
    format!("https://nodejs.org/dist/v{version}/node-v{version}-{architecture}.msi")
}

fn node_integrity_error() -> UpdaterError {
    UpdaterError::Message(
        crate::tr!(
            crate::localization::current_language(),
            updater,
            node_integrity
        )
        .to_owned(),
    )
}

fn node_checksum<'a>(manifest: &'a str, filename: &str) -> Result<&'a str, UpdaterError> {
    super::installer::checksum(manifest, filename).ok_or_else(node_integrity_error)
}

fn fetch_node_checksum(version: &str, architecture: &str) -> Result<String, UpdaterError> {
    const LIMIT: u64 = 256 * 1024;
    let version = Version::parse(version).map_err(|_| node_integrity_error())?;
    if !version.pre.is_empty() || !version.build.is_empty() {
        return Err(node_integrity_error());
    }
    let response = installer_client()?
        .get(format!("https://nodejs.org/dist/v{version}/SHASUMS256.txt"))
        .send()?
        .error_for_status()?;
    if response.status() != reqwest::StatusCode::OK {
        return Err(node_integrity_error());
    }
    let mut manifest = String::new();
    if response
        .take(LIMIT + 1)
        .read_to_string(&mut manifest)
        .map_err(|_| node_integrity_error())? as u64
        > LIMIT
    {
        return Err(node_integrity_error());
    }
    let filename = format!("node-v{version}-{architecture}.msi");
    node_checksum(&manifest, &filename).map(str::to_owned)
}

#[derive(serde::Deserialize)]
struct MsiInfo {
    trusted: bool,
    sha256: String,
}

fn verify_node_msi(path: &Path, expected: &str) -> Result<(), UpdaterError> {
    let info: MsiInfo = installer::windows_file_info(
        path,
        r#"
$ErrorActionPreference = 'Stop'
$sig = Get-AuthenticodeSignature -LiteralPath $env:UAM_FILE
[pscustomobject]@{
    trusted = $sig.Status -eq 'Valid' -and $sig.SignatureType -eq 'Authenticode' -and
        $sig.SignerCertificate.GetNameInfo('SimpleName',$false) -eq 'OpenJS Foundation'
    sha256 = (Get-FileHash -LiteralPath $env:UAM_FILE -Algorithm SHA256).Hash
} | ConvertTo-Json -Compress
"#,
    )?;
    if !info.trusted || !info.sha256.eq_ignore_ascii_case(expected) {
        return Err(node_integrity_error());
    }
    Ok(())
}

fn selected_or_detected(
    selected_updates: &[PackageUpdate],
    check: fn() -> Result<Vec<PackageUpdate>, UpdaterError>,
) -> Result<Vec<PackageUpdate>, UpdaterError> {
    if selected_updates.is_empty() {
        check()
    } else {
        Ok(selected_updates.to_vec())
    }
}

fn check_cli_version(
    program: &'static str,
    registry_program: &'static str,
    registry_package: &'static str,
) -> Result<Vec<PackageUpdate>, UpdaterError> {
    let current_output = capture_command(program, &["--version".to_owned()])?;
    ensure_success(program, &current_output)?;
    let current = version_from_output(&current_output.stdout).ok_or_else(|| {
        UpdaterError::Message(crate::tr!(
            crate::localization::current_language(),
            updater,
            package_manager_version_unknown,
            program = program
        ))
    })?;

    let latest_output = capture_command(
        registry_program,
        &[
            "view".to_owned(),
            registry_package.to_owned(),
            "version".to_owned(),
            "--json".to_owned(),
        ],
    )?;
    ensure_success(registry_program, &latest_output)?;
    let latest = version_from_output(&latest_output.stdout).ok_or_else(|| {
        UpdaterError::Message(crate::tr!(
            crate::localization::current_language(),
            updater,
            npm_registry_latest_missing,
            program = program
        ))
    })?;

    Ok(newer_version(&current, &latest)
        .then(|| PackageUpdate::new(program, current, latest).with_scope(SELF_UPDATE_SCOPE))
        .into_iter()
        .collect())
}

fn parse_outdated_packages(
    manager: &'static str,
    output: &CommandOutput,
) -> Result<Vec<PackageUpdate>, UpdaterError> {
    let text = output.stdout.trim();
    if text.is_empty() {
        ensure_success(manager, output)?;
        return Ok(Vec::new());
    }

    let value: Value = serde_json::from_str(text)?;
    if manager == "npm" && is_missing_npm_global_directory(&value) {
        return Ok(Vec::new());
    }

    let mut updates = Vec::new();
    collect_outdated_packages(&value, None, &mut updates);
    if updates.is_empty() && !output.success {
        ensure_success(manager, output)?;
    }
    // npm outdated может вернуть код 1 и когда локальная версия новее latest.
    updates.retain(|entry| newer_version(&entry.current_version, &entry.available_version));
    Ok(updates)
}

fn is_missing_npm_global_directory(value: &Value) -> bool {
    let Some(error) = value.get("error") else {
        return false;
    };
    error.get("code").and_then(Value::as_str) == Some("ENOENT")
        && error
            .get("summary")
            .and_then(Value::as_str)
            .is_some_and(|summary| {
                summary.contains("no such file or directory") && summary.contains("lstat")
            })
}

fn collect_outdated_packages(value: &Value, key: Option<&str>, updates: &mut Vec<PackageUpdate>) {
    match value {
        Value::Object(object) => {
            let current = object.get("current").and_then(Value::as_str);
            let latest = object.get("latest").and_then(Value::as_str);
            let name = object.get("name").and_then(Value::as_str).or(key);

            if let (Some(name), Some(current), Some(latest)) = (name, current, latest) {
                if current != latest {
                    updates.push(PackageUpdate::new(name, current, latest));
                }
                return;
            }

            for (child_key, child) in object {
                collect_outdated_packages(child, Some(child_key), updates);
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_outdated_packages(item, None, updates);
            }
        }
        _ => {}
    }
}

fn version_from_output(text: &str) -> Option<String> {
    let trimmed = text.trim();
    let value = match serde_json::from_str::<Value>(trimmed) {
        Ok(Value::String(version)) => version,
        Ok(Value::Array(versions)) if versions.len() == 1 => versions.first()?.as_str()?.to_owned(),
        Ok(Value::Array(_)) | Ok(Value::Object(_)) | Ok(Value::Null) => return None,
        Ok(Value::Bool(_)) | Ok(Value::Number(_)) | Err(_) => trimmed.to_owned(),
    };
    let version = value.trim().trim_start_matches('v');
    Version::parse(version)
        .ok()
        .map(|version| version.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command_output(stdout: &str, success: bool) -> CommandOutput {
        CommandOutput {
            stdout: stdout.to_owned(),
            stderr: String::new(),
            exit_code: Some(if success { 0 } else { 1 }),
            success,
        }
    }

    #[test]
    fn parse_outdated_packages_reads_npm_object_on_exit_code_one() {
        let output = command_output(
            r#"{"typescript":{"current":"5.7.2","wanted":"5.8.3","latest":"5.8.3"}}"#,
            false,
        );

        let updates = parse_outdated_packages("npm", &output).expect("npm json should parse");
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].name, "typescript");
        assert_eq!(updates[0].current_version, "5.7.2");
        assert_eq!(updates[0].available_version, "5.8.3");
    }

    #[test]
    fn parse_outdated_packages_reads_array_format() {
        let output = command_output(
            r#"[{"name":"pnpm","current":"9.15.0","latest":"10.0.0"}]"#,
            true,
        );

        let updates = parse_outdated_packages("pnpm", &output).expect("pnpm json should parse");
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].name, "pnpm");
    }

    #[test]
    fn pnpm_global_updates_exclude_the_self_managed_executable() {
        let output = command_output(
            r#"[{"name":"@pnpm/exe","current":"11.21.0","latest":"11.22.0"},{"name":"typescript","current":"5.8.0","latest":"5.9.0"}]"#,
            true,
        );

        let updates = parse_outdated_packages("pnpm", &output)
            .expect("pnpm json should parse")
            .into_iter()
            .filter(|update| !is_pnpm_self_package(&update.name))
            .collect::<Vec<_>>();

        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].name, "typescript");
    }

    #[test]
    fn missing_npm_global_directory_means_no_global_packages() {
        let output = command_output(
            r#"{"error":{"code":"ENOENT","summary":"ENOENT: no such file or directory, lstat 'C:\\Users\\admin\\AppData\\Roaming\\npm'","detail":"This is related to npm not being able to find a file."}}"#,
            false,
        );

        let updates = parse_outdated_packages("npm", &output)
            .expect("missing npm global directory should be treated as empty");
        assert!(updates.is_empty());
    }

    #[test]
    fn unrelated_npm_enoent_remains_an_error() {
        let output = command_output(
            r#"{"error":{"code":"ENOENT","summary":"missing package metadata"}}"#,
            false,
        );

        assert!(parse_outdated_packages("npm", &output).is_err());
    }

    #[test]
    fn version_from_output_accepts_node_and_json_versions() {
        assert_eq!(
            version_from_output("v22.14.0\n").as_deref(),
            Some("22.14.0")
        );
        assert_eq!(
            version_from_output("\"23.9.0\"\n").as_deref(),
            Some("23.9.0")
        );
        assert_eq!(
            version_from_output("[\n  \"12.0.1\"\n]\n").as_deref(),
            Some("12.0.1")
        );
        assert_eq!(version_from_output("[]"), None);
        assert_eq!(version_from_output(r#"["12.0.1","12.0.0"]"#), None);
    }

    #[test]
    fn pnpm_self_update_is_distinguished_from_global_packages() {
        let self_update =
            PackageUpdate::new("pnpm", "10.0.0", "11.0.0").with_scope(SELF_UPDATE_SCOPE);
        let global_update = PackageUpdate::new("typescript", "5.0.0", "5.1.0");
        let (self_updates, global_updates): (Vec<_>, Vec<_>) = vec![self_update, global_update]
            .into_iter()
            .partition(|update| update.scope.as_deref() == Some(SELF_UPDATE_SCOPE));

        assert_eq!(self_updates.len(), 1);
        assert_eq!(self_updates[0].name, "pnpm");
        assert_eq!(
            pnpm_self_update_args(&self_updates[0]),
            vec!["self-update", "11.0.0"]
        );
        assert_eq!(global_updates.len(), 1);
        assert_eq!(global_updates[0].name, "typescript");
    }

    #[test]
    fn node_and_global_packages_never_offer_downgrades() {
        let index = serde_json::json!([
            {"version": "v26.1.0"}, {"version": "v25.10.2"},
            {"version": "v26.2.0"}, {"version": "v27.0.0-rc.1"}, {"version": "unavailable"},
        ]);
        assert_eq!(latest_node_version(&index).as_deref(), Some("26.2.0"));
        assert!(!newer_version("12.0.0", "11.9.9"));
        assert!(!newer_version("12.0.0", "12.0.0+build"));
        assert!(newer_version("12.0.0-rc.1", "12.0.0"));
        let output = command_output(
            r#"{"example":{"current":"12.0.0","latest":"11.9.9"}}"#,
            false,
        );
        assert!(parse_outdated_packages("npm", &output).unwrap().is_empty());
        assert_eq!(version_from_output("unavailable"), None);
    }

    #[test]
    fn reads_latest_version_from_official_node_index() {
        let releases = parse_node_release_index(
            br#"[{"version":"v26.5.0","lts":false},{"version":"v26.4.0","lts":false}]"#,
            "application/json",
        )
        .expect("official release index should parse");

        assert_eq!(latest_node_version(&releases).as_deref(), Some("26.5.0"));
    }

    #[test]
    fn malformed_node_release_index_reports_content_type_and_proxy_hint() {
        let russian_error =
            crate::localization::with_language(crate::localization::Language::Russian, || {
                parse_node_release_index(b"<!doctype html>", "text/html")
                    .unwrap_err()
                    .to_string()
            });

        assert!(russian_error.contains("Content-Type: text/html"));
        assert!(russian_error.contains(NODE_RELEASE_INDEX_URL));
        assert!(russian_error.contains("Проверьте подключение или прокси"));
        assert!(!russian_error.contains("<!doctype html>"));

        let english_error =
            crate::localization::with_language(crate::localization::Language::English, || {
                parse_node_release_index(b"not json", "text/plain")
                    .unwrap_err()
                    .to_string()
            });
        assert!(english_error.contains("Check your connection or proxy"));
    }

    #[test]
    fn node_checksum_accepts_only_one_matching_msi() {
        let name = "node-v26.5.0-x64.msi";
        let hash = "ab".repeat(32);
        let valid = format!("{hash}  {name}\r\n");
        let unrelated = format!("{}  node-v26.5.0-arm64.msi\n", "c".repeat(64));
        assert_eq!(
            node_checksum(&format!("{unrelated}{valid}"), name).unwrap(),
            hash
        );
        for invalid in [
            format!("{valid}{valid}"),
            unrelated,
            format!("{hash} {name}.asc"),
            format!("{hash} {name} extra"),
            format!("{} {name}", "0".repeat(63)),
            format!("{} {name}", "g".repeat(64)),
        ] {
            assert!(node_checksum(&invalid, name).is_err());
        }
        for bad in ["../latest", "26.0.0-rc.1", "26.0.0+build"] {
            assert!(fetch_node_checksum(bad, "x64").is_err());
        }
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "Downloads the official Windows MSI and verifies it without running it"]
    fn live_signed_download_node() {
        let index = installer_client()
            .unwrap()
            .get(NODE_RELEASE_INDEX_URL)
            .send()
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<Value>()
            .unwrap();
        let version = latest_node_version(&index).unwrap();
        let architecture = node_msi_architecture().unwrap();
        let expected = fetch_node_checksum(&version, architecture).unwrap();
        let url = node_msi_url(&version, architecture);
        let msi = installer::download(&url, "node.msi", &std::sync::mpsc::channel().0).unwrap();
        verify_node_msi(&msi.path, &expected).unwrap();
        assert!(verify_node_msi(&msi.path, &"0".repeat(64)).is_err());
        eprintln!(
            "Verified {version} ({} bytes)",
            msi.path.metadata().unwrap().len()
        );
    }

    #[test]
    fn recognizes_official_windows_msi_path_and_url() {
        assert!(is_official_windows_node_path(
            r"C:\Program Files\nodejs\node.exe"
        ));
        assert!(!is_official_windows_node_path(
            r"C:\Users\admin\scoop\apps\nodejs\node.exe"
        ));
        assert_eq!(
            node_msi_url("26.5.0", "x64"),
            "https://nodejs.org/dist/v26.5.0/node-v26.5.0-x64.msi"
        );
    }

    #[test]
    fn finds_nvm_script_from_the_active_node_installation() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let nvm_dir = std::env::temp_dir()
            .join(format!("update-all-modules-nvm-{unique}"))
            .join(".nvm");
        let bin_dir = nvm_dir
            .join("versions")
            .join("node")
            .join("v24.0.0")
            .join("bin");
        std::fs::create_dir_all(&bin_dir).unwrap();
        let script = nvm_dir.join("nvm.sh");
        std::fs::write(&script, "# nvm test script").unwrap();

        assert_eq!(
            find_nvm_script(&bin_dir.join("node"), None),
            Some(script.clone())
        );

        std::fs::remove_dir_all(nvm_dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn nvm_shell_arguments_keep_versions_out_of_the_command_string() {
        let nvm_dir = std::path::Path::new("home/.nvm");
        let script = nvm_dir.join("nvm.sh");
        let args = nvm_shell_args(nvm_dir, &script, &["install", "24.0.0; echo unsafe"]);

        assert_eq!(
            &args[2..],
            &[
                "nvm".to_owned(),
                "home/.nvm".to_owned(),
                script.to_string_lossy().into_owned(),
                "install".to_owned(),
                "24.0.0; echo unsafe".to_owned()
            ]
        );
    }
}
