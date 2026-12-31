//! Получение и проверка официальных дистрибутивов для обновления на месте.

use super::{
    App, Installation, Package, Prepared, Release, Result, TELEGRAM, Version, electron, installer,
    metadata, redirect,
};
use crate::localization::current_language;
use crate::updater::check_cancellation;
use serde::Deserialize;
use std::sync::mpsc::Sender;

const GIT_REPO: &str = "git-for-windows/git";
const GIT_ASSETS: &str =
    "https://release-assets.githubusercontent.com/github-production-release-asset/23216272/";
const TELEGRAM_REPO: &str = "telegramdesktop/tdesktop";

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    prerelease: bool,
    draft: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    digest: Option<String>,
}

impl GitHubRelease {
    fn package(&self, repo: &str, tag: &str, filename: &str) -> Option<Package> {
        if self.tag_name != tag || self.draft || self.prerelease {
            return None;
        }
        let expected = format!("https://github.com/{repo}/releases/download/{tag}/{filename}");
        let mut assets = self.assets.iter().filter(|asset| asset.name == filename);
        let asset = assets.next()?;
        let hash = asset.digest.as_deref()?.strip_prefix("sha256:")?;
        if assets.next().is_some()
            || asset.browser_download_url != expected
            || !installer::valid_sha256(hash)
        {
            return None;
        }
        Some(Package {
            url: expected,
            sha256: hash.to_owned(),
        })
    }
}

fn github_release(app: App, repo: &str, tag: &str) -> Result<GitHubRelease> {
    let url = format!("https://api.github.com/repos/{repo}/releases/tags/{tag}");
    Ok(serde_json::from_str(&metadata(app, &url)?)?)
}

fn github_package(app: App, repo: &str, tag: &str, filename: &str) -> Result<Package> {
    github_release(app, repo, tag)?
        .package(repo, tag, filename)
        .ok_or_else(|| app.untrusted())
}

fn git_asset(Version([a, b, c, build]): Version) -> (String, String) {
    let tag = format!("v{a}.{b}.{c}.windows.{build}");
    let suffix = if build == 1 {
        String::new()
    } else {
        format!(".{build}")
    };
    (tag, format!("Git-{a}.{b}.{c}{suffix}-64-bit.exe"))
}

struct Distribution {
    setup: Package,
    payload: Option<Package>,
}

fn distribution(app: App, release: &Release) -> Result<Option<Distribution>> {
    let version = release.version;
    let setup = match app {
        App::Code => {
            let code = release.code_package.as_ref().ok_or_else(|| app.invalid())?;
            Package {
                url: code.url.clone(),
                sha256: code.sha256.clone(),
            }
        }
        App::Bruno => {
            let filename = electron::filename(app, version);
            let mut package =
                github_package(app, electron::BRUNO_REPO, &format!("v{version}"), &filename)?;
            package.url = redirect(app, &package.url, electron::BRUNO_ASSETS)?;
            package
        }
        App::Bitwarden => return bitwarden_files(version).map(Some),
        App::Git => {
            let (tag, filename) = git_asset(version);
            let mut package = github_package(app, GIT_REPO, &tag, &filename)?;
            package.url = redirect(app, &package.url, GIT_ASSETS)?;
            package
        }
        App::Telegram => {
            let filename = format!("td-setup-win-x64-{version}.exe");
            // Сверяем файл с td.telegram.org с хешем, опубликованным в том же
            // выпуске официального репозитория Telegram Desktop.
            let mut package =
                github_package(app, TELEGRAM_REPO, &format!("v{version}"), &filename)?;
            package.url = format!("{TELEGRAM}{version}.exe");
            package
        }
        App::Vlc => {
            let file = format!("vlc-{version}-win64.exe");
            let path = format!("vlc/{version}/win64/{file}");
            let manifest = metadata(
                app,
                &format!("https://download.videolan.org/pub/videolan/{path}.sha256"),
            )?;
            let hash = installer::checksum(&manifest, &file).ok_or_else(|| app.untrusted())?;
            // Фиксированное зеркало вместо цепочки перенаправлений на произвольные хосты.
            Package {
                url: format!("https://ftp.fau.de/videolan/{path}"),
                sha256: hash.to_owned(),
            }
        }
        App::Wireshark => {
            let file = format!("Wireshark-{version}-x64.exe");
            let manifest = metadata(
                app,
                &format!("https://www.wireshark.org/download/SIGNATURES-{version}.txt"),
            )?;
            let prefix = format!("SHA256({file})=");
            let mut hashes = manifest
                .lines()
                .filter_map(|line| line.strip_prefix(&prefix));
            let hash = hashes
                .next()
                .filter(|s| installer::valid_sha256(s))
                .ok_or_else(|| app.untrusted())?;
            if hashes.next().is_some() {
                return Err(app.untrusted());
            }
            Package {
                url: format!("https://www.wireshark.org/download/win64/all-versions/{file}"),
                sha256: hash.to_owned(),
            }
        }
        App::Wsl | App::Studio | App::Docker => return Ok(None),
    };
    Ok(Some(Distribution {
        setup,
        payload: None,
    }))
}

const SETUP_CHECK: &str = r#"
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$path = $env:UAM_FILE
$sig = Get-AuthenticodeSignature -LiteralPath $path
$info = [Diagnostics.FileVersionInfo]::GetVersionInfo($path)
[pscustomobject]@{
    trusted = ($sig.Status -eq 'Valid' -and $sig.SignatureType -eq 'Authenticode')
    publisher = if ($sig.SignerCertificate) { $sig.SignerCertificate.GetNameInfo('SimpleName', $false) } else { '' }
    product = [string]$info.ProductName
    description = [string]$info.FileDescription
    version = [string]$info.ProductVersion
    sha256 = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash
} | ConvertTo-Json -Compress
"#;

#[derive(Deserialize)]
struct SetupInfo {
    trusted: bool,
    publisher: String,
    product: String,
    description: String,
    version: String,
    sha256: String,
}

impl SetupInfo {
    fn matches(&self, app: App, version: Version, hash: &str) -> bool {
        if !self.trusted
            || !installer::valid_sha256(hash)
            || !self.sha256.eq_ignore_ascii_case(hash)
        {
            return false;
        }
        let (publisher, product) = match app {
            App::Git => ("Johannes Schindelin", "Git"),
            App::Code => ("Microsoft Corporation", "Visual Studio Code"),
            App::Telegram => ("Telegram FZ-LLC", "Telegram Desktop"),
            App::Bruno | App::Bitwarden => {
                let publisher = if app == App::Bruno {
                    "Bruno Software Inc"
                } else {
                    "Bitwarden Inc."
                };
                return self.publisher == publisher
                    && self.product == app.title()
                    && Version::parse(&self.version) == Some(version);
            }
            App::Wireshark => {
                return self.publisher == "Wireshark Foundation"
                    && self.product == "Wireshark"
                    && self.description == "Wireshark installer for Windows on x64"
                    && Version::parse(&self.version) == Some(version);
            }
            // Установщик NSIS не содержит блока VERSIONINFO. Привязка к
            // конкретному выпуску обеспечена хешем с download.videolan.org.
            App::Vlc => return self.publisher == "VideoLAN",
            _ => return false,
        };
        self.publisher == publisher
            && self.product.trim() == product
            && self.description.trim() == format!("{product} Setup")
            && Version::parse(&self.version) == Some(version)
    }
}

// Bitwarden поставляет подписанный веб-установщик и отдельный архив.
// Проверяем оба по одной записи релиза, исключая варианты OSS и ARM64.
fn bitwarden_files(version: Version) -> Result<Distribution> {
    const REPO: &str = "bitwarden/clients";
    let app = App::Bitwarden;
    let tag = format!("desktop-v{version}");
    let release = github_release(app, REPO, &tag)?;
    let source = |file: &str| -> Result<Package> {
        let mut asset = release
            .package(REPO, &tag, &format!("bit-{file}"))
            .ok_or_else(|| app.untrusted())?;
        asset.url = format!("{}/{file}", electron::BITWARDEN);
        Ok(asset)
    };
    Ok(Distribution {
        setup: source(&electron::filename(app, version))?,
        payload: Some(source(&electron::payload(version))?),
    })
}

fn verified_archive(
    app: App,
    package: &Package,
    log: &Sender<String>,
) -> Result<installer::Download> {
    let archive = installer::download(&package.url, "package.nsis.7z", log)?;
    let digest: String = installer::windows_file_info(
        &archive.path,
        r#"
        $ErrorActionPreference = 'Stop'
        [Console]::OutputEncoding = [Text.Encoding]::UTF8
        (Get-FileHash -LiteralPath $env:UAM_FILE -Algorithm SHA256).Hash | ConvertTo-Json -Compress
    "#,
    )?;
    if !digest.eq_ignore_ascii_case(&package.sha256) {
        return Err(app.untrusted());
    }
    Ok(archive)
}

pub(in super::super) fn prepare(
    installation: &Installation,
    release: &Release,
    log: &Sender<String>,
) -> Result<Option<Prepared>> {
    let app = installation.app;
    let Some(distribution) = distribution(app, release)? else {
        return Ok(None);
    };
    let _ = log.send(crate::tr!(
        current_language(),
        updater,
        native_download,
        app = app.title(),
        version = release.version
    ));
    let package = distribution.setup;
    let setup = installer::download(&package.url, "setup.exe", log)?;
    check_cancellation()?;
    let _ = log.send(crate::tr!(
        current_language(),
        updater,
        native_verify,
        app = app.title()
    ));
    let info: SetupInfo = installer::windows_file_info(&setup.path, SETUP_CHECK)?;
    if !info.matches(app, release.version, &package.sha256) {
        return Err(app.untrusted());
    }
    let payload = distribution
        .payload
        .as_ref()
        .map(|p| verified_archive(app, p, log))
        .transpose()?;
    Ok(Some(Prepared { setup, payload }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn git_official_filenames_skip_only_the_first_revision_number() {
        for (build, file) in [(1, "Git-2.56.1-64-bit.exe"), (2, "Git-2.56.1.2-64-bit.exe")] {
            let (tag, filename) = git_asset(Version([2, 56, 1, build]));
            assert_eq!(tag, format!("v2.56.1.windows.{build}"));
            assert_eq!(filename, file);
        }
    }

    #[test]
    fn github_digest_requires_a_unique_asset_from_the_same_stable_release() {
        let version = Version([2, 56, 1, 2]);
        let (tag, file) = git_asset(version);
        let release = json!({
            "tag_name": tag, "prerelease":false, "draft":false,
            "assets":[{"name":file,"digest":format!("sha256:{}","a".repeat(64)),
                "browser_download_url":format!("https://github.com/{GIT_REPO}/releases/download/{tag}/{file}")}]
        });
        let accepted = |data| {
            serde_json::from_value::<GitHubRelease>(data)
                .unwrap()
                .package(GIT_REPO, &tag, &file)
                .is_some()
        };
        assert!(accepted(release.clone()));
        for field in ["draft", "prerelease"] {
            let mut changed = release.clone();
            changed[field] = json!(true);
            assert!(!accepted(changed));
        }
        let mut duplicate = release.clone();
        duplicate["assets"]
            .as_array_mut()
            .unwrap()
            .push(release["assets"][0].clone());
        assert!(!accepted(duplicate));
        for (field, invalid) in [
            (
                "browser_download_url",
                json!("https://example.org/setup.exe"),
            ),
            ("name", json!("Git-2.56.1-32-bit.exe")),
            ("digest", json!(null)),
            ("digest", json!("sha256:0123")),
        ] {
            let mut changed = release.clone();
            changed["assets"][0][field] = invalid;
            assert!(!accepted(changed));
        }
    }

    #[test]
    fn even_a_valid_signature_must_match_the_expected_product_version_and_checksum() {
        let digest = "a".repeat(64);
        let version = Version([7, 6, 0, 0]);
        let mut setup = SetupInfo {
            trusted: true,
            publisher: "Telegram FZ-LLC".into(),
            product: "Telegram Desktop ".into(),
            description: "Telegram Desktop Setup".into(),
            version: "7.6 ".into(),
            sha256: digest.to_uppercase(),
        };
        assert!(setup.matches(App::Telegram, version, &digest));
        assert!(!setup.matches(App::Code, version, &digest));
        assert!(!setup.matches(App::Telegram, version, &"b".repeat(64)));
        assert!(!setup.matches(App::Telegram, Version([7, 6, 1, 0]), &digest));
        setup.product = "Unrelated".into();
        assert!(!setup.matches(App::Telegram, version, &digest));
        setup.publisher = "VideoLAN".into();
        assert!(setup.matches(App::Vlc, version, &digest));
        assert!(!setup.matches(App::Vlc, version, ""));
        setup.trusted = false;
        assert!(!setup.matches(App::Vlc, version, &digest));
    }

    #[test]
    fn native_commands_do_not_download_setup_executables() {
        for app in [App::Docker, App::Wsl, App::Studio] {
            assert!(
                distribution(app, &Release::new(Version([1, 2, 3, 0])))
                    .unwrap()
                    .is_none()
            );
        }
    }
}
