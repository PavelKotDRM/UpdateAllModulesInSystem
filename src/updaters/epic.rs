//! Обновление установленного пользовательского Epic Games Launcher для Windows.
//! Проверка получает заголовки официального дистрибутива, без загрузки EXE.

use super::common::{ensure_success, verify_executable};
use super::http_client::installer_client;
use super::installer;
use crate::localization::current_language;
use crate::model::{ModuleKind, ModuleNotice, PackageUpdate};
use crate::updater::{Updater, UpdaterError, check_cancellation, stream_installer};
use semver::Version;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::Duration;

pub(crate) const NAME: &str = "epic-games-launcher";
const PRODUCT: &str = "Epic Games Launcher";
const SETUP: &str = "EpicGamesLauncherSetup.exe";
const ENDPOINT: &str = "https://launcher-public-service-prod06.ol.epicgames.com/launcher/api/installer/download/EpicGamesLauncherSetup-x86_64.exe";
const CDN: &str = "https://content-download-egs.distro.on.epicgames.com/Builds/EGLv2/";

// В пользовательском каталоге могут находиться произвольные файлы. Проверяем
// регистрацию, подлинность издателя и ресурс версии без запуска этих файлов.
const FILE_INFO: &str = r#"
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$path = $env:UAM_FILE
$sig = Get-AuthenticodeSignature -LiteralPath $path
$info = [Diagnostics.FileVersionInfo]::GetVersionInfo($path)
$registered = $false
if ($info.ProductName -eq 'Epic Games Launcher') {
    $key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{D0769F44-D459-450F-B084-CAE38062C75B}'
    $entry = Get-ItemProperty -LiteralPath $key -ErrorAction SilentlyContinue
    $registered = $entry -and $entry.DisplayName -eq 'Epic Games Launcher' -and
        $entry.InstallLocation -and $entry.InstallLocation.TrimEnd('\') -eq [IO.Path]::GetDirectoryName($path)
}
[pscustomobject]@{
    trusted = $sig.Status -eq 'Valid' -and $sig.SignatureType -eq 'Authenticode' -and
        $sig.SignerCertificate.GetNameInfo('SimpleName',$false) -eq 'Epic Games Inc.'
    registered = [bool]$registered
    product = [string]$info.ProductName
    version = [string]$info.ProductVersion
    running = [Diagnostics.Process]::GetProcessesByName('EpicGamesLauncher').Length -gt 0
} | ConvertTo-Json -Compress
"#;

#[derive(serde::Deserialize)]
struct FileInfo {
    trusted: bool,
    registered: bool,
    product: String,
    version: String,
    running: bool,
}

struct Release {
    version: Version,
    url: String,
}

struct Launcher {
    version: Version,
    running: bool,
}

fn invalid_release() -> UpdaterError {
    UpdaterError::Message(crate::tr!(current_language(), updater, epic_invalid_release).to_owned())
}

fn invalid_signature() -> UpdaterError {
    UpdaterError::Message(crate::tr!(current_language(), updater, epic_untrusted).to_owned())
}

fn rescan() -> UpdaterError {
    UpdaterError::Message(crate::tr!(current_language(), updater, epic_launcher_recheck).to_owned())
}

fn launcher_path() -> Option<PathBuf> {
    if !cfg!(all(windows, target_arch = "x86_64")) {
        return None;
    }
    let path = dirs::data_local_dir()?.join("Epic Games/Launcher/EpicGamesLauncher.exe");
    path.is_file().then_some(path)
}

struct EpicLauncher;

pub(super) fn descriptor() -> super::UpdaterDescriptor {
    super::UpdaterDescriptor {
        updater: Box::new(EpicLauncher),
        kind: ModuleKind::Tool,
        requires_elevation: false,
    }
}

impl FileInfo {
    fn verify(&self, product: &str) -> Result<Version, UpdaterError> {
        if !self.trusted || self.product != product {
            return Err(invalid_signature());
        }
        let version = Version::parse(&self.version).map_err(|_| invalid_signature())?;
        if !version.pre.is_empty() {
            return Err(invalid_signature());
        }
        Ok(version)
    }

    fn verify_setup(&self, expected: &Version) -> Result<(), UpdaterError> {
        let version = self.verify("eglv2-setup")?;
        // Ресурс ProductVersion установщика обычно не содержит хеш сборки.
        if !version.cmp_precedence(expected).is_eq()
            || (!version.build.is_empty() && version.build != expected.build)
        {
            return Err(invalid_signature());
        }
        Ok(())
    }

    fn launcher(&self) -> Result<Launcher, UpdaterError> {
        if !self.registered {
            return Err(rescan());
        }
        Ok(Launcher {
            version: self.verify(PRODUCT)?,
            running: self.running,
        })
    }
}

impl Release {
    fn from_location(location: &str) -> Result<Self, UpdaterError> {
        // Не следуем за произвольными редиректами. Допустим только Windows EXE
        // нового лаунчера, включая обозначение сборки вида 0.139.0%2Bg4a988bb.
        let (url, query) = location.split_once('?').unwrap_or((location, ""));
        if !matches!(
            query,
            "" | "launcherfilename=EpicGamesLauncherSetup.exe"
                | "launcherfilename=EpicGamesLauncherSetup-x86_64.exe"
        ) {
            return Err(invalid_release());
        }
        let raw = url
            .strip_prefix(CDN)
            .and_then(|path| path.strip_suffix("/Windows/EpicGamesLauncherSetup.exe"))
            .ok_or_else(invalid_release)?;
        let version = Version::parse(&raw.replace("%2B", "+").replace("%2b", "+"))
            .map_err(|_| invalid_release())?;
        if !version.pre.is_empty()
            || !version
                .build
                .as_str()
                .bytes()
                .all(|b| b.is_ascii_alphanumeric())
        {
            return Err(invalid_release());
        }
        Ok(Self {
            version,
            url: location.to_owned(),
        })
    }

    fn fetch() -> Result<Self, UpdaterError> {
        check_cancellation()?;
        let response = installer_client()?
            .head(ENDPOINT)
            .timeout(Duration::from_secs(20))
            .send()?
            .error_for_status()?;
        if !response.status().is_redirection() {
            return Err(invalid_release());
        }
        let location = response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|h| h.to_str().ok())
            .ok_or_else(invalid_release)?;
        Self::from_location(location)
    }
}

fn plan(path: &Path, launcher: &Launcher, release: &Release) -> Vec<PackageUpdate> {
    if !release.version.cmp_precedence(&launcher.version).is_gt() {
        return Vec::new();
    }
    let mut update = PackageUpdate::new(
        PRODUCT,
        launcher.version.to_string(),
        release.version.to_string(),
    );
    update.checked_executable = Some(path.to_string_lossy().into_owned());
    vec![update]
}

impl Updater for EpicLauncher {
    fn name(&self) -> &'static str {
        NAME
    }

    fn is_installed(&self) -> bool {
        launcher_path().is_some()
    }

    fn check_updates(&self) -> Result<Vec<PackageUpdate>, UpdaterError> {
        self.check_with_notices(&mut Vec::new())
    }

    fn check_with_notices(
        &self,
        notices: &mut Vec<ModuleNotice>,
    ) -> Result<Vec<PackageUpdate>, UpdaterError> {
        let path = launcher_path().ok_or(UpdaterError::NotInstalled)?;
        let launcher = inspect(&path)?.launcher()?;
        let release = Release::fetch()?;
        let updates = plan(&path, &launcher, &release);
        notices.push(ModuleNotice::EpicLauncherNative {
            current: launcher.version.to_string(),
            available: updates.first().map(|u| u.available_version.clone()),
            running: launcher.running,
        });
        Ok(updates)
    }

    fn apply_updates(
        &self,
        force_yes: bool,
        selected: &[PackageUpdate],
        log: &Sender<String>,
    ) -> Result<(), UpdaterError> {
        apply_updates(force_yes, selected, log)
    }
}

fn inspect(path: &Path) -> Result<FileInfo, UpdaterError> {
    installer::windows_file_info(path, FILE_INFO)
}

fn ensure_closed(launcher: &Launcher) -> Result<(), UpdaterError> {
    if launcher.running {
        return Err(UpdaterError::Message(
            crate::tr!(current_language(), updater, epic_running).to_owned(),
        ));
    }
    Ok(())
}

// Повторно подтверждаем выбор до загрузки файла. Не подменяем выбранную
// версию новой публикацией и не переустанавливаем уже обновившийся лаунчер.
fn needs_update(launcher: &Launcher, update: &PackageUpdate) -> Result<bool, UpdaterError> {
    if update.name != PRODUCT || update.checked_executable.is_none() {
        return Err(rescan());
    }
    let expected = Version::parse(&update.available_version).map_err(|_| rescan())?;
    if launcher.version == expected {
        return Ok(false);
    }
    if update.current_version != launcher.version.to_string()
        || !expected.cmp_precedence(&launcher.version).is_gt()
        || !expected.pre.is_empty()
    {
        return Err(rescan());
    }
    ensure_closed(launcher)?;
    Ok(true)
}

fn apply_updates(
    force_yes: bool,
    selected: &[PackageUpdate],
    log: &Sender<String>,
) -> Result<(), UpdaterError> {
    let [update] = selected else {
        return Err(rescan());
    };
    let path = launcher_path().ok_or(UpdaterError::NotInstalled)?;
    verify_executable(PRODUCT, &path.to_string_lossy(), selected)?;
    let launcher = inspect(&path)?.launcher()?;
    if !needs_update(&launcher, update)? {
        return Ok(());
    }
    let release = Release::fetch()?;
    if update.available_version != release.version.to_string() {
        return Err(rescan());
    }
    let _ = log.send(crate::tr!(
        current_language(),
        updater,
        epic_download,
        version = release.version
    ));
    let setup = installer::download(&release.url, SETUP, log)?;
    let _ = log.send(crate::tr!(current_language(), updater, epic_verify).to_owned());
    install_checked(
        &path,
        &setup.path,
        update,
        force_yes,
        inspect,
        |program, args| {
            let directory = setup.path.parent().ok_or_else(invalid_signature)?;
            let output = stream_installer(program, args, log, directory)?;
            ensure_success(SETUP, &output)
        },
    )
}

// Не запускаем загруженную программу, пока не проверены и она, и исходная
// установка. Лаунчер мог обновиться самостоятельно за время загрузки.
fn install_checked(
    path: &Path,
    setup: &Path,
    update: &PackageUpdate,
    silent: bool,
    mut inspect_file: impl FnMut(&Path) -> Result<FileInfo, UpdaterError>,
    execute: impl FnOnce(&str, &[String]) -> Result<(), UpdaterError>,
) -> Result<(), UpdaterError> {
    let expected = Version::parse(&update.available_version).map_err(|_| rescan())?;
    inspect_file(setup)?.verify_setup(&expected)?;
    let current = inspect_file(path)?.launcher()?;
    if !needs_update(&current, update)? {
        return Ok(());
    }
    let mut args = vec!["--update".to_owned(), "--skip-autolaunch".to_owned()];
    if silent {
        args.push("--silent".to_owned());
    }
    check_cancellation()?;
    execute(setup.to_str().ok_or_else(invalid_signature)?, &args)?;
    check_cancellation()?;
    let after = inspect_file(path)?.launcher()?;
    if after.version != expected {
        return Err(UpdaterError::Message(crate::tr!(
            current_language(),
            updater,
            epic_not_applied,
            expected = expected,
            actual = after.version
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CURRENT: &str = "0.137.0+g123";
    const LATEST: &str = "0.139.0+g4a988bb";
    const EXE: &str = "EpicGamesLauncher.exe";

    fn package(product: &str, version: &str) -> FileInfo {
        FileInfo {
            registered: product == PRODUCT,
            product: product.to_owned(),
            version: version.to_owned(),
            trusted: true,
            running: false,
        }
    }

    fn release(version: &str) -> Release {
        Release::from_location(&format!("{CDN}{version}/Windows/{SETUP}")).unwrap()
    }

    fn selected() -> PackageUpdate {
        let launcher = package(PRODUCT, CURRENT).launcher().unwrap();
        plan(Path::new(EXE), &launcher, &release(LATEST))
            .pop()
            .unwrap()
    }

    #[test]
    fn only_epic_windows_eglv2_setups_are_accepted() {
        let url = format!(
            "{CDN}0.139.0%2Bg4a988bb/Windows/{SETUP}?launcherfilename=EpicGamesLauncherSetup-x86_64.exe"
        );
        let target = Release::from_location(&url).unwrap();
        assert_eq!(target.url, url);
        assert_eq!(target.version.to_string(), LATEST);
        for bad in [
            url.replace("https:", "http:"),
            url.replace("epicgames.com/", "epicgames.com.example.org/"),
            url.replace("EGLv2", "Legacy"),
            url.replace("EGLv2/", "EGLv2/../"),
            url.replace("Windows", "Mac"),
            url.replace(SETUP, "EpicInstaller.msi"),
            url.replace("0.139.0", "1.3.210.0"),
            url.replace("0.139.0", "0.140.0-rc.1"),
            url.replace("%2B", "%2F"),
            format!("{url}&download=unknown"),
            format!("{url}#fake"),
        ] {
            assert!(Release::from_location(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn release_comparison_ignores_build_only_changes_and_never_downgrades() {
        let path = Path::new(EXE);
        let launcher = package(PRODUCT, LATEST).launcher().unwrap();
        for other in [CURRENT, LATEST, "0.139.0", "0.139.0+newhash"] {
            assert!(plan(path, &launcher, &release(other)).is_empty());
        }
        let update = selected();
        assert_eq!(update.checked_executable.as_deref(), Some(EXE));
        assert_eq!(update.current_version, CURRENT);
        assert_eq!(update.available_version, LATEST);
        assert!(verify_executable(PRODUCT, "other.exe", &[update]).is_err());
    }

    #[test]
    fn unregistered_or_invalid_launchers_are_rejected() {
        let mut info = package(PRODUCT, CURRENT);
        info.registered = false;
        assert!(info.launcher().is_err());
        info.registered = true;
        info.trusted = false;
        assert!(info.launcher().is_err());
        for version in ["", "1.3.210.0", "0.139.0-preview"] {
            assert!(package(PRODUCT, version).launcher().is_err());
        }
    }

    fn simulate(
        setup: FileInfo,
        before: FileInfo,
        after: FileInfo,
        silent: bool,
        run: impl FnOnce(&str, &[String]) -> Result<(), UpdaterError>,
    ) -> Result<(), UpdaterError> {
        let mut files = [(SETUP, setup), (EXE, before), (EXE, after)].into_iter();
        install_checked(
            Path::new(EXE),
            Path::new(SETUP),
            &selected(),
            silent,
            |actual| {
                let (expected, info) = files.next().unwrap();
                assert_eq!(actual, Path::new(expected));
                Ok(info)
            },
            run,
        )
    }

    fn valid_setup() -> FileInfo {
        package("eglv2-setup", "0.139.0")
    }

    #[test]
    fn in_place_update_uses_only_the_official_flags_and_rechecks_installation() {
        for silent in [true, false] {
            let mut ran = false;
            simulate(
                valid_setup(),
                package(PRODUCT, CURRENT),
                package(PRODUCT, LATEST),
                silent,
                |program, args| {
                    ran = true;
                    assert_eq!(program, SETUP);
                    let mut expected = vec!["--update", "--skip-autolaunch"];
                    if silent {
                        expected.push("--silent");
                    }
                    assert_eq!(args, expected);
                    Ok(())
                },
            )
            .unwrap();
            assert!(ran);
        }
    }

    #[test]
    fn invalid_or_mismatched_download_never_runs() {
        let mut invalid = valid_setup();
        invalid.trusted = false;
        for setup in [
            invalid,
            package(PRODUCT, LATEST),
            package("eglv2-setup", "0.140.0"),
            package("eglv2-setup", "0.139.0+different"),
            package("eglv2-setup", "1.3.210.0"),
        ] {
            assert!(
                simulate(
                    setup,
                    package(PRODUCT, CURRENT),
                    package(PRODUCT, LATEST),
                    true,
                    |_, _| panic!("unverified setup"),
                )
                .is_err()
            );
        }
    }

    #[test]
    fn repeated_scan_protects_active_and_changed_installations() {
        let mut running = package(PRODUCT, CURRENT);
        running.running = true;
        for info in [
            running,
            package(PRODUCT, "0.138.0"),
            package(PRODUCT, "0.140.0"),
        ] {
            assert!(
                simulate(
                    valid_setup(),
                    info,
                    package(PRODUCT, LATEST),
                    true,
                    |_, _| panic!("the launcher changed"),
                )
                .is_err()
            );
        }
        simulate(
            valid_setup(),
            package(PRODUCT, LATEST),
            package(PRODUCT, LATEST),
            true,
            |_, _| panic!("already installed"),
        )
        .unwrap();
    }

    #[test]
    fn successful_exit_without_expected_signed_launcher_is_not_success() {
        let mut invalid = package(PRODUCT, LATEST);
        invalid.trusted = false;
        for after in [
            invalid,
            package(PRODUCT, CURRENT),
            package(PRODUCT, "0.139.0+other"),
        ] {
            assert!(
                simulate(
                    valid_setup(),
                    package(PRODUCT, CURRENT),
                    after,
                    true,
                    |_, _| Ok(()),
                )
                .is_err()
            );
        }
    }

    #[test]
    fn cancellation_after_verification_prevents_launch() {
        let token = crate::updater::UpdateCancellation::default();
        token.request_cancel();
        let result = crate::updater::with_update_cancellation(token, || {
            simulate(
                valid_setup(),
                package(PRODUCT, CURRENT),
                package(PRODUCT, LATEST),
                true,
                |_, _| panic!("cancelled"),
            )
        });
        assert!(result.is_err());
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "Downloads the official Windows installer and verifies it without running it"]
    fn live_signed_download_epic() {
        let release = Release::fetch().unwrap();
        let setup =
            installer::download(&release.url, SETUP, &std::sync::mpsc::channel().0).unwrap();
        inspect(&setup.path)
            .unwrap()
            .verify_setup(&release.version)
            .unwrap();
        eprintln!(
            "Verified {} ({} bytes)",
            release.version,
            setup.path.metadata().unwrap().len()
        );
    }
}
