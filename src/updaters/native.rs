//! Штатные обновления Windows. В план попадают только проверенные установки.
//! При применении повторно находим программу, канал и выбранную версию.

mod commands;
mod inspect;
mod releases;
#[cfg(test)]
mod tests;

use super::UpdaterDescriptor;
use crate::localization::current_language;
use crate::model::{ModuleKind, ModuleNotice, PackageUpdate};
use crate::updater::{Updater, UpdaterError, check_cancellation};
use std::fmt;
use std::path::PathBuf;
use std::sync::mpsc::Sender;

type Result<T> = std::result::Result<T, UpdaterError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum App {
    Git,
    Code,
    Studio,
    Telegram,
    Vlc,
    Wireshark,
    Bruno,
    Bitwarden,
    Wsl,
    Docker,
}

pub(super) const ALL: [App; 10] = [
    App::Git,
    App::Code,
    App::Studio,
    App::Telegram,
    App::Vlc,
    App::Wireshark,
    App::Bruno,
    App::Bitwarden,
    App::Wsl,
    App::Docker,
];

impl App {
    pub(super) const fn key(self) -> &'static str {
        match self {
            Self::Git => "git-for-windows",
            Self::Code => "vscode",
            Self::Studio => "visual-studio",
            Self::Telegram => "telegram-desktop",
            Self::Vlc => "vlc",
            Self::Wireshark => "wireshark",
            Self::Bruno => "bruno",
            Self::Bitwarden => "bitwarden",
            Self::Wsl => "wsl",
            Self::Docker => "docker-desktop",
        }
    }

    pub(super) const fn title(self) -> &'static str {
        match self {
            Self::Git => "Git for Windows",
            Self::Code => "Visual Studio Code",
            Self::Studio => "Visual Studio",
            Self::Telegram => "Telegram Desktop",
            Self::Vlc => "VLC media player",
            Self::Wireshark => "Wireshark",
            Self::Bruno => "Bruno",
            Self::Bitwarden => "Bitwarden",
            Self::Wsl => "Windows Subsystem for Linux",
            Self::Docker => "Docker Desktop",
        }
    }

    pub(super) fn descriptor(self) -> UpdaterDescriptor {
        let requires_elevation = match self {
            Self::Code => inspect::code_system_installed(),
            Self::Telegram | Self::Docker => false,
            _ => true,
        };
        UpdaterDescriptor {
            updater: Box::new(self),
            kind: ModuleKind::Tool,
            requires_elevation,
        }
    }

    fn invalid(self) -> UpdaterError {
        UpdaterError::Message(crate::tr!(
            current_language(),
            updater,
            native_bad_release,
            app = self.title()
        ))
    }

    fn untrusted(self) -> UpdaterError {
        UpdaterError::Message(crate::tr!(
            current_language(),
            updater,
            native_untrusted,
            app = self.title()
        ))
    }

    fn stale(self) -> UpdaterError {
        UpdaterError::Message(crate::tr!(
            current_language(),
            updater,
            native_stale,
            app = self.title()
        ))
    }
}

// Версия в записи WinGet иногда короче версии EXE (7.6 и 7.6.0.0).
// Предварительные релизы и произвольный текст не считаем стабильной версией.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Version([u32; 4]);

impl Version {
    fn parse(value: &str) -> Option<Self> {
        let mut parts = [0; 4];
        let mut count = 0;
        for component in value.trim().split('.') {
            if component.is_empty() || !component.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            *parts.get_mut(count)? = component.parse().ok()?;
            count += 1;
        }
        (count >= 2 && parts != [0; 4]).then_some(Self(parts))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c, d] = self.0;
        write!(out, "{a}.{b}.{c}")?;
        if d != 0 {
            write!(out, ".{d}")?;
        }
        Ok(())
    }
}

pub(super) fn same_version(left: &str, right: &str) -> bool {
    let parse = |s: &str| Version::parse(s.strip_prefix(['v', 'V']).unwrap_or(s));
    matches!((parse(left), parse(right)), (Some(a), Some(b)) if a == b)
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum Scope {
    User,
    System,
    Studio { major: u32, root: PathBuf },
}

#[derive(Clone, Debug)]
struct Installation {
    app: App,
    title: String,
    winget_id: &'static str,
    version: Version,
    // Для Visual Studio путь принадлежит конкретному экземпляру, а не общему setup.exe.
    path: PathBuf,
    scope: Scope,
    busy: bool,
}

impl Installation {
    fn plan(
        &self,
        release: &releases::Release,
        notices: &mut Vec<ModuleNotice>,
    ) -> Option<PackageUpdate> {
        let current = self.version.to_string();
        let available = (release.version > self.version).then(|| release.version.to_string());
        notices.push(ModuleNotice::NativeApplication {
            product: self.title.clone(),
            winget_id: self.winget_id.to_owned(),
            current: current.clone(),
            available: available.clone(),
            busy: self.busy,
        });
        let mut update = PackageUpdate::new(&self.title, current, available?);
        update.checked_executable = Some(self.path.to_string_lossy().into_owned());
        Some(update)
    }

    fn check_selection(&self, selected: &PackageUpdate) -> Result<bool> {
        if selected.checked_executable.as_deref() != self.path.to_str()
            || self.path.to_str().is_none()
            || selected.name != self.title
        {
            return Err(self.app.stale());
        }
        let target = Version::parse(&selected.available_version).ok_or_else(|| self.app.stale())?;
        if self.version == target {
            return Ok(false);
        }
        if self.version > target || self.version.to_string() != selected.current_version {
            return Err(self.app.stale());
        }
        if self.busy {
            let message = crate::model::busy_application(self.winget_id, &self.title);
            return Err(UpdaterError::Message(message));
        }
        Ok(true)
    }

    fn verify_after(&self, target: Version) -> Result<()> {
        if self.version != target {
            return Err(UpdaterError::Message(crate::tr!(
                current_language(),
                updater,
                native_not_applied,
                app = self.title,
                expected = target,
                actual = self.version
            )));
        }
        Ok(())
    }
}

impl App {
    fn selected(self, package: &PackageUpdate) -> Result<Installation> {
        check_cancellation()?;
        let expected = package
            .checked_executable
            .as_deref()
            .ok_or_else(|| self.stale())?;
        inspect::find(self)?
            .into_iter()
            .find(|i| i.path.to_str() == Some(expected) && i.title == package.name)
            .ok_or_else(|| self.stale())
    }

    fn apply_one(self, selected: &PackageUpdate, silent: bool, log: &Sender<String>) -> Result<()> {
        let installed = self.selected(selected)?;
        if !installed.check_selection(selected)? {
            return Ok(());
        }
        if matches!(self, Self::Studio | Self::Bruno | Self::Bitwarden)
            && !crate::system::is_admin()
        {
            return Err(UpdaterError::Message(crate::tr!(
                current_language(),
                updater,
                native_admin,
                app = installed.title
            )));
        }
        let release = releases::fetch(&installed)?;
        if release.version.to_string() != selected.available_version {
            return Err(self.stale());
        }
        let setup = releases::prepare(&installed, &release, log)?;
        install_and_verify(
            &installed,
            selected,
            release.version,
            || self.selected(selected),
            |current| {
                let _ = log.send(crate::tr!(
                    current_language(),
                    updater,
                    native_install,
                    app = current.title,
                    version = release.version
                ));
                commands::apply(current, setup.as_ref(), silent, log)
            },
        )
    }
}

// Между выбором версии, загрузкой и запуском могут измениться экземпляр
// и список процессов. Код выхода установщика не доказывает обновление.
fn install_and_verify(
    original: &Installation,
    selected: &PackageUpdate,
    target: Version,
    mut inspect: impl FnMut() -> Result<Installation>,
    install: impl FnOnce(&Installation) -> Result<()>,
) -> Result<()> {
    check_cancellation()?;
    let mut same_instance = || {
        let found = inspect()?;
        if found.app != original.app
            || found.scope != original.scope
            || found.path != original.path
            || found.title != original.title
            || found.winget_id != original.winget_id
        {
            return Err(original.app.stale());
        }
        Ok(found)
    };
    let current = same_instance()?;
    if !current.check_selection(selected)? {
        return Ok(());
    }
    check_cancellation()?;
    install(&current)?;
    let started = std::time::Instant::now();
    loop {
        check_cancellation()?;
        let verified = same_instance()?;
        // Docker может вернуть управление до перезапуска Desktop. Даём ему
        // время опубликовать новую версию. Саму команду больше не повторяем.
        if original.app != App::Docker
            || verified.version != original.version
            || started.elapsed() >= std::time::Duration::from_secs(30)
        {
            return verified.verify_after(target);
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}

impl Updater for App {
    fn name(&self) -> &'static str {
        self.key()
    }

    fn is_installed(&self) -> bool {
        inspect::present(*self)
    }

    fn check_updates(&self) -> Result<Vec<PackageUpdate>> {
        self.check_with_notices(&mut Vec::new())
    }

    fn check_with_notices(&self, notices: &mut Vec<ModuleNotice>) -> Result<Vec<PackageUpdate>> {
        let installations = inspect::find(*self)?;
        if installations.is_empty() {
            return Err(UpdaterError::NotInstalled);
        }
        let mut verified = Vec::new();
        let mut updates = Vec::new();
        for installed in installations {
            check_cancellation()?;
            let release = releases::fetch(&installed)?;
            if let Some(update) = installed.plan(&release, &mut verified) {
                updates.push(update);
            }
        }
        notices.extend(verified);
        Ok(updates)
    }

    fn apply_updates(
        &self,
        force_yes: bool,
        selected: &[PackageUpdate],
        log: &Sender<String>,
    ) -> Result<()> {
        if selected.is_empty() {
            return Err(self.stale());
        }
        for update in selected {
            self.apply_one(update, force_yes, log)?;
        }
        Ok(())
    }
}
