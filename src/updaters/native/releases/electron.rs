//! Windows-каналы electron-updater. Доверяем только известным полям
//! стабильного latest.yml. Адреса файлов строим сами из числовой версии.

use super::{App, Installation, Release, Result, Version, metadata, redirect, stable};

pub(super) const BRUNO_REPO: &str = "usebruno/bruno";
pub(super) const BRUNO_ASSETS: &str =
    "https://release-assets.githubusercontent.com/github-production-release-asset/542284380/";
pub(super) const BITWARDEN: &str = "https://artifacts.bitwarden.com/desktop";

fn field<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let mut values = text.lines().filter_map(|line| line.strip_prefix(prefix));
    let value = values.next()?;
    values.next().is_none().then_some(value.trim())
}

pub(super) fn filename(app: App, version: Version) -> String {
    if app == App::Bruno {
        format!("bruno_{version}_x64_win.exe")
    } else {
        format!("Bitwarden-Installer-{version}.exe")
    }
}

pub(super) fn payload(version: Version) -> String {
    format!("bitwarden-{version}-x64.nsis.7z")
}

fn parse(installation: &Installation, manifest: &str) -> Option<Release> {
    let version = stable(field(manifest, "version:")?)?;
    let file = filename(installation.app, version);
    if field(manifest, "path:")? != file || field(manifest, "  - url:")? != file {
        return None;
    }
    if installation.app == App::Bitwarden {
        // Проверяем, что это стандартный установщик с отдельным пакетом x64.
        let mut lines = manifest.lines().skip_while(|line| *line != "  x64:");
        lines.next()?;
        let section = lines
            .take_while(|line| line.starts_with("    "))
            .collect::<Vec<_>>()
            .join("\n");
        let archive = payload(version);
        if field(&section, "    path:")? != archive || field(&section, "    file:")? != archive {
            return None;
        }
    }
    // Не опережаем поэтапную раздачу. Ждём открытия для всех пользователей.
    if manifest
        .lines()
        .any(|line| line.starts_with("stagingPercentage:"))
    {
        match field(manifest, "stagingPercentage:")?.parse::<u32>().ok()? {
            0..=99 => return Some(Release::new(installation.version)),
            100 => {}
            _ => return None,
        }
    }
    Some(Release::new(version))
}

pub(super) fn fetch(installation: &Installation) -> Result<Release> {
    let app = installation.app;
    let (url, tag) = if app == App::Bruno {
        let prefix = format!("https://github.com/{BRUNO_REPO}/releases");
        let tags = format!("{prefix}/tag/v");
        let latest = redirect(app, &format!("{prefix}/latest"), &tags)?;
        let version = latest
            .strip_prefix(&tags)
            .and_then(stable)
            .ok_or_else(|| app.invalid())?;
        let manifest = redirect(
            app,
            &format!("{prefix}/download/v{version}/latest.yml"),
            BRUNO_ASSETS,
        )?;
        (manifest, Some(version))
    } else {
        (format!("{BITWARDEN}/latest.yml"), None)
    };
    let data = metadata(app, &url)?;
    if tag.is_some() && tag != field(&data, "version:").and_then(stable) {
        return Err(app.invalid());
    }
    parse(installation, &data).ok_or_else(|| app.invalid())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::updaters::native::tests::example;

    #[test]
    fn only_full_rollouts_of_the_requested_installer_can_be_selected() {
        for app in [App::Bitwarden, App::Bruno] {
            let installed = example(app);
            let version = Version([4, 4, 0, 0]);
            let setup = filename(app, version);
            let archive = payload(version);
            let yaml = format!(
                "version: {version}\nfiles:\n  - url: {setup}\npath: {setup}\npackages:\n  x64:\n    path: {archive}\n    file: {archive}\nstagingPercentage: 100"
            );
            assert_eq!(parse(&installed, &yaml).unwrap().version, version);
            assert_eq!(
                parse(&installed, &yaml.replace("100", "15"))
                    .unwrap()
                    .version,
                installed.version
            );
            assert!(parse(&installed, &yaml.replace("100", "150")).is_none());
            assert!(parse(&installed, &yaml.replace("4.4.0", "4.4.0-beta")).is_none());
            assert!(parse(&installed, &yaml.replace(".exe", "-Portable.exe")).is_none());
            assert!(parse(&installed, &format!("{yaml}\nversion: 4.5.0")).is_none());
            if app == App::Bitwarden {
                assert!(parse(&installed, &yaml.replace("x64", "arm64")).is_none());
                assert!(parse(&installed, &yaml.replace("nsis.7z", "nsis.zip")).is_none());
            }
        }
    }
}
