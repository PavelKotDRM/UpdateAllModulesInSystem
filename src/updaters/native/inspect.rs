//! Обнаружение поддерживаемых установок. Не ищем подписанные системные
//! инструменты в PATH и не запускаем редакторы или дистрибутивы Linux.

use super::{App, Installation, Result, Scope, Version};
use crate::updater::capture_command;
use crate::updaters::{common::ensure_success, installer};
use serde::Deserialize;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

fn machine(relative: &str) -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var_os("ProgramFiles")?).join(relative);
    path.is_absolute().then_some(path)
}

pub(super) fn studio_installer() -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var_os("ProgramFiles(x86)")?)
        .join(r"Microsoft Visual Studio\Installer");
    path.is_absolute().then_some(path)
}

fn candidates(app: App) -> Vec<(PathBuf, Scope)> {
    if !cfg!(all(windows, target_arch = "x86_64")) {
        return Vec::new();
    }
    let system = match app {
        App::Git => machine(r"Git\cmd\git.exe"),
        App::Code => machine(r"Microsoft VS Code\Code.exe"),
        App::Vlc => machine(r"VideoLAN\VLC\vlc.exe"),
        App::Wireshark => machine(r"Wireshark\Wireshark.exe"),
        App::Bruno => machine(r"Bruno\Bruno.exe"),
        App::Bitwarden => machine(r"Bitwarden\Bitwarden.exe"),
        App::Wsl => machine(r"WSL\wsl.exe"),
        App::Docker => machine(r"Docker\Docker\Docker Desktop.exe"),
        App::Studio => studio_installer().map(|dir| dir.join("vswhere.exe")),
        App::Telegram => None,
    };
    let user = match app {
        App::Code => {
            dirs::data_local_dir().map(|dir| dir.join(r"Programs\Microsoft VS Code\Code.exe"))
        }
        App::Telegram => dirs::data_dir().map(|dir| dir.join(r"Telegram Desktop\Telegram.exe")),
        _ => None,
    };
    system
        .into_iter()
        .map(|path| (path, Scope::System))
        .chain(user.into_iter().map(|path| (path, Scope::User)))
        .filter(|(path, _)| path.is_absolute() && path.is_file())
        .collect()
}

pub(super) fn code_system_installed() -> bool {
    candidates(App::Code)
        .iter()
        .any(|(_, scope)| *scope == Scope::System)
}

pub(super) fn present(app: App) -> bool {
    !candidates(app).is_empty()
}

// Некоторые установщики x86 и x64 используют общий ключ удаления.
fn is_x64(path: &Path) -> std::io::Result<bool> {
    let mut file = std::fs::File::open(path)?;
    let mut header = [0; 64];
    file.read_exact(&mut header)?;
    if &header[..2] != b"MZ" {
        return Ok(false);
    }
    let offset = u32::from_le_bytes(header[60..64].try_into().unwrap());
    file.seek(SeekFrom::Start(u64::from(offset)))?;
    let mut signature = [0; 6];
    file.read_exact(&mut signature)?;
    Ok(&signature == b"PE\0\0\x64\x86")
}

#[derive(Deserialize)]
struct FileInfo {
    registered: bool,
    trusted: bool,
    product: String,
    version: String,
    busy: bool,
}

impl App {
    fn identity(self) -> (&'static str, &'static str) {
        match self {
            Self::Git => ("Git", "Git.Git"),
            Self::Code => ("Visual Studio Code", "Microsoft.VisualStudioCode"),
            Self::Telegram => ("Telegram Desktop", "Telegram.TelegramDesktop"),
            Self::Vlc => ("VLC media player", "VideoLAN.VLC"),
            Self::Wireshark => ("Wireshark", "WiresharkFoundation.Wireshark"),
            Self::Bruno => ("Bruno", "Bruno.Bruno"),
            Self::Bitwarden => ("Bitwarden", "Bitwarden.Bitwarden"),
            Self::Wsl => ("Windows Subsystem for Linux", "Microsoft.WSL"),
            Self::Docker => ("Docker Desktop Launcher", "Docker.DockerDesktop"),
            Self::Studio => ("Visual Studio Setup", ""),
        }
    }

    pub(super) fn installed_version(self, text: &str) -> Option<Version> {
        let cleaned = match self {
            Self::Git => text.replace(".windows.", "."),
            Self::Vlc => text.replace(',', "."),
            _ => text.to_owned(),
        };
        let mut v = Version::parse(&cleaned)?;
        // Docker Desktop добавляет номер внутренней сборки к версии продукта.
        if self == Self::Docker {
            v.0[3] = 0;
        }
        Some(v)
    }
}

pub(super) fn find(app: App) -> Result<Vec<Installation>> {
    let mut found = Vec::new();
    for (path, scope) in candidates(app) {
        let info: FileInfo = installer::windows_file_info(&path, include_str!("application.ps1"))?;
        if !info.registered {
            continue;
        }
        let (product, winget_id) = app.identity();
        if !info.trusted || info.product.trim() != product {
            return Err(app.untrusted());
        }
        if app == App::Studio {
            return studio_instances(&path, info.busy);
        }
        if !is_x64(&path).unwrap_or(false) {
            continue;
        }
        let version = app
            .installed_version(&info.version)
            .ok_or_else(|| app.untrusted())?;
        let title = if app == App::Code && scope == Scope::User {
            "Visual Studio Code (User)"
        } else {
            app.title()
        };
        found.push(Installation {
            app,
            title: title.into(),
            winget_id,
            version,
            path,
            scope,
            busy: info.busy,
        });
    }
    Ok(found)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StudioInfo {
    product_id: String,
    installation_path: PathBuf,
    #[serde(default)]
    is_complete: bool,
    #[serde(default)]
    is_launchable: bool,
    #[serde(default)]
    is_prerelease: bool,
    #[serde(default)]
    is_reboot_required: bool,
    channel_id: Option<String>,
    installed_channel_id: Option<String>,
    channel_uri: Option<String>,
    installed_channel_uri: Option<String>,
    catalog: Option<StudioCatalog>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StudioCatalog {
    product_display_version: Option<String>,
}

pub(super) fn studio_channel(major: u32) -> Option<&'static str> {
    match major {
        17 => Some("https://aka.ms/vs/17/release/channel"),
        18 => Some("https://aka.ms/vs/18/stable/channel"),
        _ => None,
    }
}

fn studio_identity(major: u32, edition: &str) -> Option<&'static str> {
    Some(match (major, edition) {
        (17, "Community") => "Microsoft.VisualStudio.2022.Community",
        (17, "Professional") => "Microsoft.VisualStudio.2022.Professional",
        (17, "Enterprise") => "Microsoft.VisualStudio.2022.Enterprise",
        (17, "BuildTools") => "Microsoft.VisualStudio.2022.BuildTools",
        (18, "Community") => "Microsoft.VisualStudio.Community",
        (18, "Professional") => "Microsoft.VisualStudio.Professional",
        (18, "Enterprise") => "Microsoft.VisualStudio.Enterprise",
        (18, "BuildTools") => "Microsoft.VisualStudio.BuildTools",
        _ => return None,
    })
}

impl StudioInfo {
    fn installation(self, busy: bool) -> Option<Installation> {
        if !self.is_complete || !self.is_launchable || self.is_prerelease || self.is_reboot_required
        {
            return None;
        }
        let version = Version::parse(&self.catalog?.product_display_version?)?;
        let major = version.0[0];
        let channel = format!("VisualStudio.{major}.Release");
        let url = studio_channel(major)?;
        if self.channel_id.as_deref()? != channel
            || self.installed_channel_id.as_deref()? != channel
            || self.channel_uri.as_deref()? != url
            || self.installed_channel_uri.as_deref()? != url
        {
            return None;
        }
        let edition = self
            .product_id
            .strip_prefix("Microsoft.VisualStudio.Product.")?;
        let winget_id = studio_identity(major, edition)?;
        let root = self.installation_path;
        let path = root.join(if edition == "BuildTools" {
            r"MSBuild\Current\Bin\MSBuild.exe"
        } else {
            r"Common7\IDE\devenv.exe"
        });
        let name = if edition == "BuildTools" {
            "Build Tools"
        } else {
            edition
        };
        let year = if major == 17 { 2022 } else { 2026 };
        Some(Installation {
            app: App::Studio,
            title: format!("Visual Studio {name} {year}"),
            winget_id,
            version,
            path,
            scope: Scope::Studio { major, root },
            busy,
        })
    }
}

fn studio_instances(vswhere: &Path, busy: bool) -> Result<Vec<Installation>> {
    let output = capture_command(
        vswhere.to_str().ok_or_else(|| App::Studio.untrusted())?,
        &[
            "-products",
            "*",
            "-all",
            "-prerelease",
            "-format",
            "json",
            "-utf8",
            "-nologo",
        ]
        .map(str::to_owned),
    )?;
    ensure_success("vswhere", &output)?;
    let instances: Vec<StudioInfo> =
        serde_json::from_str(output.stdout.trim().trim_start_matches('\u{feff}'))?;
    let results = instances
        .into_iter()
        .filter_map(|instance| instance.installation(busy))
        .filter(|i| i.path.is_absolute() && i.path.is_file())
        .collect::<Vec<_>>();
    // Несколько экземпляров одной редакции не имеют разных идентификаторов WinGet.
    if results
        .iter()
        .enumerate()
        .any(|(i, a)| results[..i].iter().any(|b| b.winget_id == a.winget_id))
    {
        return Err(App::Studio.stale());
    }
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn supported_studio_editions_keep_their_own_branch_and_installation_path() {
        for (major, year) in [(17, 2022), (18, 2026)] {
            let channel = format!("VisualStudio.{major}.Release");
            let path = std::env::temp_dir().join("Studio Test");
            for edition in ["Community", "Enterprise", "Professional", "BuildTools"] {
                let info = json!({
                    "productId":format!("Microsoft.VisualStudio.Product.{edition}"), "installationPath":path,
                    "isComplete":true, "isLaunchable":true,
                    "channelId":channel, "installedChannelId":channel, "channelUri":studio_channel(major),
                    "installedChannelUri":studio_channel(major),
                    "catalog":{"productDisplayVersion":format!("{major}.13.2")}
                });
                let install = |data| {
                    serde_json::from_value::<StudioInfo>(data)
                        .unwrap()
                        .installation(true)
                };
                let found = install(info.clone()).unwrap();
                assert!(found.title.contains(&year.to_string()));
                assert!(found.busy);
                assert!(found.path.starts_with(&path));
                assert_eq!(
                    found.path.to_string_lossy().contains("MSBuild.exe"),
                    edition == "BuildTools"
                );
                assert_eq!(found.winget_id.contains("2022"), major == 17);
                assert!(found.winget_id.ends_with(edition));
                for (field, invalid) in [
                    ("isComplete", json!(false)),
                    ("isLaunchable", json!(false)),
                    ("isPrerelease", json!(true)),
                    ("isRebootRequired", json!(true)),
                    (
                        "installedChannelId",
                        json!("VisualStudio.17.Release.LTSC.17.10"),
                    ),
                    ("channelUri", json!("https://example.org/updates")),
                    (
                        "installedChannelUri",
                        json!("https://aka.ms/vs/18/preview/channel"),
                    ),
                    ("productId", json!("Other.Product.Community")),
                ] {
                    let mut changed = info.clone();
                    changed[field] = invalid;
                    assert!(install(changed).is_none(), "{field}");
                }
            }
        }
        assert_eq!(studio_channel(16), None);
    }

    #[test]
    fn x64_installer_requires_matching_machine_type() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("fake.exe");
        let mut bytes = vec![0u8; 70];
        bytes[..2].copy_from_slice(b"MZ");
        bytes[60] = 64;
        for (architecture, expected) in [
            ([0x64, 0x86], true),
            ([0x4c, 1], false),
            ([0x64, 0xaa], false),
        ] {
            bytes[64..68].copy_from_slice(b"PE\0\0");
            bytes[68..70].copy_from_slice(&architecture);
            std::fs::write(&file, &bytes).unwrap();
            assert_eq!(is_x64(&file).unwrap(), expected);
        }
        std::fs::write(&file, b"MZ").unwrap();
        assert!(is_x64(&file).is_err());
    }
}
