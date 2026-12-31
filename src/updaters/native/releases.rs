//! Читаем только метаданные стабильных каналов. Установщики нужны лишь
//! после подтверждения пользователем. Автоматические перенаправления отключены.

use super::{App, Installation, Result, Scope, Version, commands, inspect};
use crate::updater::check_cancellation;
use crate::updaters::{http_client::installer_client, installer};
use reqwest::{StatusCode, header::LOCATION};
use serde_json::Value;
use std::io::Read;
use std::time::Duration;

mod electron;
mod packages;
pub(super) use packages::prepare;

const TELEGRAM: &str = "https://td.telegram.org/win-x64/td-setup-win-x64-";
const WSL_TAGS: &str = "https://github.com/microsoft/WSL/releases/tag/";
const VS_CDN: &str = "https://download.visualstudio.microsoft.com/download/pr/";
const CODE_CDN: &str = "https://vscode.download.prss.microsoft.com/dbazure/download/stable/";

pub(super) struct Release {
    pub(super) version: Version,
    // VS Code публикует URL и хеш в одном ответе. Остальные программы
    // получают их по версии при установке либо используют локальный обновлятор.
    code_package: Option<Package>,
}

struct Package {
    url: String,
    sha256: String,
}

pub(super) struct Prepared {
    pub(super) setup: installer::Download,
    pub(super) payload: Option<installer::Download>,
}

impl Release {
    pub(super) fn new(version: Version) -> Self {
        Self {
            version,
            code_package: None,
        }
    }
}

fn metadata(app: App, url: &str) -> Result<String> {
    const LIMIT: u64 = 1024 * 1024;
    check_cancellation()?;
    let response = installer_client()?
        .get(url)
        .timeout(Duration::from_secs(20))
        .send()
        .and_then(reqwest::blocking::Response::error_for_status)
        .map_err(reqwest::Error::without_url)?;
    if response.status() != StatusCode::OK
        || response.content_length().is_some_and(|size| size > LIMIT)
    {
        return Err(app.invalid());
    }
    let mut body = String::new();
    let size = response
        .take(LIMIT + 1)
        .read_to_string(&mut body)
        .map_err(|_| app.invalid())?;
    if size as u64 > LIMIT {
        return Err(app.invalid());
    }
    Ok(body)
}

fn redirect(app: App, url: &str, prefix: &str) -> Result<String> {
    check_cancellation()?;
    let response = installer_client()?
        .head(url)
        .timeout(Duration::from_secs(20))
        .send()?
        .error_for_status()?;
    if !matches!(
        response.status(),
        StatusCode::MOVED_PERMANENTLY
            | StatusCode::FOUND
            | StatusCode::TEMPORARY_REDIRECT
            | StatusCode::PERMANENT_REDIRECT
    ) {
        return Err(app.invalid());
    }
    response
        .headers()
        .get(LOCATION)
        .and_then(|v| v.to_str().ok())
        .filter(|url| url.starts_with(prefix))
        .map(str::to_owned)
        .ok_or_else(|| app.invalid())
}

// В путь к файлу попадает только каноническая версия из трёх чисел.
fn stable(raw: &str) -> Option<Version> {
    let v = Version::parse(raw)?;
    (v.0[3] == 0 && v.to_string() == raw).then_some(v)
}

fn git_version(tag: &str) -> Option<Version> {
    let (release, number) = tag.trim().strip_prefix('v')?.split_once(".windows.")?;
    let mut version = stable(release)?;
    let build: u32 = number.parse().ok()?;
    if build == 0 || build.to_string() != number {
        return None;
    }
    version.0[3] = build;
    Some(version)
}

fn telegram_version(url: &str) -> Option<Version> {
    stable(url.strip_prefix(TELEGRAM)?.strip_suffix(".exe")?)
}

fn vlc_version(feed: &str) -> Option<Version> {
    let mut lines = feed.lines();
    let version = stable(lines.next()?)?;
    // Старый формат статуса VLC всё ещё содержит http. Используем его
    // только для сверки платформы. Файл загружаем отдельно через HTTPS.
    let url = lines.next()?;
    let location = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    (location == format!("get.videolan.org/vlc/{version}/win64/vlc-{version}-win64.exe"))
        .then_some(version)
}

// Канал WinSparkle содержит несколько поддерживаемых веток. Не переводим
// пользователя 4.6 на 5.0 только потому, что новая ветка идёт первой в RSS.
fn wireshark_version(xml: &str, current: Version) -> Option<Version> {
    use quick_xml::events::Event;

    let mut reader = quick_xml::Reader::from_str(xml);
    let mut found = None;
    loop {
        match reader.read_event().ok()? {
            Event::Start(tag) | Event::Empty(tag) if tag.name().as_ref() == "enclosure" => {
                let attr = |name| {
                    tag.try_get_attribute(name)
                        .ok()?
                        .map(|v| v.value.into_owned())
                };
                let version = stable(&attr("sparkle:shortVersionString")?)?;
                if version.0[..2] != current.0[..2] {
                    continue;
                }
                let url = attr("url")?;
                let (host, path) = url.strip_prefix("https://")?.split_once('/')?;
                if !host.ends_with(".dl.wireshark.org")
                    || !host
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-'))
                    || path != format!("win64/all-versions/Wireshark-{version}-x64.exe")
                    || stable(&attr("sparkle:version")?) != Some(version)
                    || found.replace(version).is_some()
                {
                    return None;
                }
            }
            Event::DocType(_) => return None,
            Event::Eof => return found,
            _ => {}
        }
    }
}

fn studio_version(major: u32, channel: &Value) -> Option<Version> {
    let info = &channel["info"];
    let version = stable(info["productDisplayVersion"].as_str()?)?;
    let id = info["id"].as_str()?;
    (version.0[0] == major
        && info["productName"] == "Visual Studio"
        && info["productMilestone"] == "RTW"
        && id.starts_with(&format!("VisualStudio.{major}.Release/{version}+")))
    .then_some(version)
}

fn code_release(user: bool, data: &Value) -> Option<Release> {
    let version = stable(data["productVersion"].as_str()?)?;
    let commit = data["version"].as_str()?;
    let hash = data["sha256hash"].as_str()?;
    if data["name"] != version.to_string()
        || commit.len() != 40
        || !commit.bytes().all(|c| c.is_ascii_hexdigit())
        || !installer::valid_sha256(hash)
    {
        return None;
    }
    let suffix = if user { "User" } else { "" };
    let url = format!("{CODE_CDN}{commit}/VSCode{suffix}Setup-x64-{version}.exe");
    if data["url"] != url {
        return None;
    }
    Some(Release {
        version,
        code_package: Some(Package {
            url,
            sha256: hash.to_owned(),
        }),
    })
}

pub(super) fn fetch(installation: &Installation) -> Result<Release> {
    let app = installation.app;
    let version = match app {
        App::Bitwarden | App::Bruno => return electron::fetch(installation),
        App::Git => git_version(&metadata(app, "https://gitforwindows.org/latest-tag.txt")?),
        App::Code => {
            let user = installation.scope == Scope::User;
            let platform = if user { "win32-x64-user" } else { "win32-x64" };
            let url = format!(
                "https://update.code.visualstudio.com/api/update/{platform}/stable/{:040}",
                0
            );
            let data = serde_json::from_str(&metadata(app, &url)?)?;
            return code_release(user, &data).ok_or_else(|| app.invalid());
        }
        App::Studio => {
            let Scope::Studio { major, .. } = installation.scope else {
                return Err(app.invalid());
            };
            let channel = inspect::studio_channel(major).ok_or_else(|| app.invalid())?;
            let url = redirect(app, channel, VS_CDN)?;
            studio_version(major, &serde_json::from_str(&metadata(app, &url)?)?)
        }
        App::Telegram => telegram_version(&redirect(
            app,
            "https://telegram.org/dl/desktop/win64",
            TELEGRAM,
        )?),
        App::Vlc => vlc_version(&metadata(
            app,
            "https://update.videolan.org/vlc/status-win-x64",
        )?),
        App::Wireshark => wireshark_version(
            &metadata(
                app,
                "https://www.wireshark.org/update/0/Wireshark/0.0.0/Windows/x86-64/en-US/stable.xml",
            )?,
            installation.version,
        ),
        App::Wsl => redirect(
            app,
            "https://github.com/microsoft/WSL/releases/latest",
            WSL_TAGS,
        )?
        .strip_prefix(WSL_TAGS)
        .and_then(stable),
        App::Docker => Some(commands::docker_version(installation)?),
    };
    version.map(Release::new).ok_or_else(|| app.invalid())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn wireshark_only_uses_the_installed_stable_branch_for_windows_x64() {
        let item = |v| {
            format!(
                r#"<item><enclosure sparkle:version="{v}" sparkle:shortVersionString="{v}"
            url="https://2.na.dl.wireshark.org/win64/all-versions/Wireshark-{v}-x64.exe"></enclosure></item>"#
            )
        };
        let xml = format!(
            "<rss><channel>{}{}</channel></rss>",
            item("5.0.1"),
            item("4.6.11")
        );
        let read = |s: &str| wireshark_version(s, Version([4, 6, 9, 0]));
        assert_eq!(read(&xml), Version::parse("4.6.11"));
        assert!(read(&item("5.0.1")).is_none());
        assert!(read(&xml.replace("x64", "arm64")).is_none());
        assert!(read(&xml.replace("https://", "http://")).is_none());
        assert!(read(&xml.replace("dl.wireshark.org", "example.org")).is_none());
        assert!(read(&xml.replace("5.0.1", "4.6.10")).is_none());
        assert!(read(&xml.replace("4.6.11", "4.6.11-rc")).is_none());
    }

    #[test]
    fn only_canonical_stable_versions_from_the_expected_channel_are_accepted() {
        for version in [
            "1.2",
            "1.02.3",
            "v1.2.3",
            "1.2.3.4",
            "1.2.3-rc",
            "1.2.3/../test",
            "1.2.3?new",
        ] {
            assert!(stable(version).is_none());
        }
        let url = format!("{TELEGRAM}7.6.0.exe");
        assert_eq!(telegram_version(&url), Version::parse("7.6"));
        assert!(telegram_version(&url.replace("x64", "arm64")).is_none());
        assert!(telegram_version(&url.replace("org/", "org.example/")).is_none());
        assert!(telegram_version(&format!("{url}?test")).is_none());
        let feed = "3.0.24\r\nhttp://get.videolan.org/vlc/3.0.24/win64/vlc-3.0.24-win64.exe\r\nExample notes";
        assert_eq!(vlc_version(feed), Version::parse("3.0.24"));
        assert!(vlc_version(&feed.replace("http://", "https://")).is_some());
        assert!(vlc_version(&feed.replace("win64", "win32")).is_none());
        assert!(vlc_version(&feed.replacen("3.0.24", "4.0.0", 1)).is_none());
        assert!(vlc_version(&feed.replace("videolan.org/", "videolan.org.example.org/")).is_none());
    }

    #[test]
    fn git_tags_include_the_windows_build_number() {
        assert_eq!(
            git_version("v2.56.1.windows.2\n"),
            Version::parse("2.56.1.2")
        );
        for tag in [
            "2.56.1.windows.2",
            "v2.56.1.windows.0",
            "v2.56.1.windows.+2",
            "v2.56.1.rc1.windows.1",
            "v2.56.1.windows.2/asset",
        ] {
            assert_eq!(git_version(tag), None);
        }
    }

    #[test]
    fn code_preserves_user_scope_commit_architecture_and_version() {
        let commit = "b".repeat(40);
        let payload = json!({
            "name":"1.151.1","productVersion":"1.151.1","version":commit,
            "url":format!("{CODE_CDN}{commit}/VSCodeUserSetup-x64-1.151.1.exe"),
            "sha256hash":"a".repeat(64)
        });
        assert!(code_release(true, &payload).is_some());
        assert!(code_release(false, &payload).is_none());
        for (field, bad) in [
            ("productVersion", "1.151.2"),
            ("sha256hash", "abcd"),
            ("version", "abc"),
            ("url", "https://example.org/setup.exe"),
            ("name", "1.151.1-insider"),
        ] {
            let mut changed = payload.clone();
            changed[field] = json!(bad);
            assert!(code_release(true, &changed).is_none(), "{field}");
        }
    }

    #[test]
    fn studio_does_not_switch_channel_major_or_milestone() {
        for major in [17, 18] {
            let version = format!("{major}.13.2");
            let mut data = json!({"info":{
                "id":format!("VisualStudio.{major}.Release/{version}+12514.329"),
                "productName":"Visual Studio", "productMilestone":"RTW", "productDisplayVersion":version
            }});
            assert_eq!(studio_version(major, &data), Version::parse(&version));
            assert!(studio_version(major + 1, &data).is_none());
            data["info"]["productMilestone"] = json!("Preview");
            assert!(studio_version(major, &data).is_none());
            data["info"]["productMilestone"] = json!("RTW");
            data["info"]["id"] = json!("VisualStudio.17.Preview/17.13.2+12514.329");
            assert!(studio_version(major, &data).is_none());
        }
    }
}
