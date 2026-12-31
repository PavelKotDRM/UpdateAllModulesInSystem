//! Типы доменной модели для описания модулей, статусов и доступных обновлений.

/// Категория модуля, определяющая источник обновлений.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ModuleKind {
    /// Системный менеджер пакетов.
    System,
    /// Инструмент или среда разработки.
    Tool,
    /// Менеджер Python-пакетов.
    Python,
}

/// Описание одного доступного обновления пакета.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PackageUpdate {
    /// Логическое имя пакета в формате, зависящем от менеджера.
    pub name: String,
    /// Текущая установленная версия.
    pub current_version: String,
    /// Версия, доступная для установки.
    pub available_version: String,
    /// Необязательная область установки, например профиль редактора.
    pub scope: Option<String>,
    /// Признак, выбран ли пакет пользователем для обновления.
    pub selected: bool,
    /// Путь к исполняемому файлу при проверке. После повышения прав нужен новый поиск.
    #[serde(skip)]
    pub checked_executable: Option<String>,
}

impl PackageUpdate {
    /// Создаёт выбранное по умолчанию обновление без области установки.
    pub fn new(
        name: impl Into<String>,
        current_version: impl Into<String>,
        available_version: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            current_version: current_version.into(),
            available_version: available_version.into(),
            scope: None,
            selected: true,
            checked_executable: None,
        }
    }

    fn checked_path(&self) -> Option<&str> {
        let path = self.checked_executable.as_deref()?;
        #[cfg(target_os = "windows")]
        let path = path
            .strip_prefix(r"\\?\")
            .filter(|p| !p.starts_with(r"UNC\"))
            .unwrap_or(path);
        Some(path)
    }

    /// Добавляет область установки к записи обновления.
    pub fn with_scope(mut self, scope: impl Into<String>) -> Self {
        self.scope = Some(scope.into());
        self
    }

    /// Возвращает имя обновления с областью установки для интерфейса.
    pub fn display_name(&self) -> String {
        let language = crate::localization::current_language();
        self.scope
            .as_ref()
            .map(|scope| {
                let scope = if scope == "самообновление" {
                    crate::tr!(language, model, scope_node_self_update)
                } else {
                    scope
                };
                format!("[{scope}] {}", self.name)
            })
            .unwrap_or_else(|| self.name.clone())
    }

    /// Возвращает стабильный ключ выбора с учетом области установки.
    pub fn selection_key(&self) -> String {
        self.scope
            .as_ref()
            .map(|scope| format!("scope::{scope}::{}", self.name))
            .unwrap_or_else(|| self.name.clone())
    }
}

impl ModuleKind {
    /// Returns the translated user-facing label for this module category.
    pub fn label(self) -> &'static str {
        let language = crate::localization::current_language();
        match self {
            Self::System => crate::tr!(language, model, kind_system),
            Self::Tool => crate::tr!(language, model, kind_tool),
            Self::Python => crate::tr!(language, model, kind_python),
        }
    }
}

/// Состояние модуля после проверки обновлений.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum ModuleStatus {
    /// Менеджер или инструмент не обнаружен в системе.
    NotFound,
    /// Обновления отсутствуют.
    UpToDate,
    /// Обновления доступны только через исходный менеджер пакетов.
    ManagedExternally(Option<String>),
    /// Автоматических обновлений нет, один или несколько пакетов требуют ручной проверки.
    ManualCheck,
    /// Доступно указанное число обновлений.
    UpdatesAvailable(usize),
    /// Ошибка при проверке или выполнении операции.
    Error(String),
}

impl ModuleStatus {
    /// Возвращает локализованную метку для CLI и GUI.
    pub fn label(&self) -> String {
        let language = crate::localization::current_language();
        match self {
            Self::NotFound => crate::tr!(language, model, status_not_found).to_owned(),
            Self::UpToDate => crate::tr!(language, model, status_up_to_date).to_owned(),
            Self::ManagedExternally(manager) => managed_label(manager.as_deref()),
            Self::ManualCheck => crate::tr!(language, model, status_manual_check).to_owned(),
            Self::UpdatesAvailable(count) => {
                crate::tr!(language, model, status_updates_available, count = count)
            }
            Self::Error(message) => crate::tr!(language, model, status_error, message = message),
        }
    }

    /// Проверяет, содержит ли состояние доступные обновления.
    pub fn has_updates(&self) -> bool {
        matches!(self, Self::UpdatesAvailable(_))
    }
}

pub(crate) fn managed_label(manager: Option<&str>) -> String {
    let language = crate::localization::current_language();
    match manager {
        Some(manager) => crate::tr!(language, model, managed_by, manager = manager),
        None => crate::tr!(language, model, managed_externally).to_owned(),
    }
}

/// Пояснение к результату проверки. Не участвует в подсчёте пакетов.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ModuleNotice {
    /// Выпуск, проверенный по официальному каналу разработчика.
    NativeApplication {
        /// Название с учётом редакции, если вариантов несколько.
        product: String,
        /// Точный идентификатор этой редакции в WinGet.
        winget_id: String,
        /// Версия проверенной установленной программы.
        current: String,
        /// Подтверждённое обновление того же канала.
        available: Option<String>,
        /// Обнаружены процессы, которые нельзя прерывать.
        busy: bool,
    },
    /// Повторяющиеся строки исключены из списка WinGet.
    WingetDelegated {
        /// Названия проверенных приложений.
        applications: Vec<String>,
    },
    /// Проверка подписанного пользовательского лаунчера через сервер Epic Games.
    EpicLauncherNative {
        /// Версия подписанного исполняемого файла.
        current: String,
        /// Более новая версия той же ветки, если найдена.
        available: Option<String>,
        /// Был ли запущен лаунчер во время проверки.
        running: bool,
    },
    /// WinGet сопоставил новый Epic Games Launcher со старой веткой Legacy.
    EpicLauncherLegacy {
        /// Установленная версия лаунчера.
        current: String,
        /// Версия Legacy из каталога WinGet.
        legacy: String,
    },
}

/// Одно и то же действие для карточки, подтверждения, CLI и повторной проверки.
pub(crate) fn busy_application(winget_id: &str, product: &str) -> String {
    let language = crate::localization::current_language();
    match winget_id {
        "Microsoft.WSL" => crate::tr!(language, updater, native_wsl_active).to_owned(),
        "Git.Git" => crate::tr!(language, updater, native_git_active).to_owned(),
        "Telegram.TelegramDesktop" => {
            crate::tr!(language, updater, native_telegram_active).to_owned()
        }
        "WiresharkFoundation.Wireshark" => {
            crate::tr!(language, updater, native_wireshark_active).to_owned()
        }
        _ => crate::tr!(language, updater, native_close, app = product),
    }
}

impl ModuleNotice {
    /// Подсказка перед установкой выбранного приложения.
    pub(crate) fn installation_hint(&self) -> Option<String> {
        let Self::NativeApplication {
            product,
            winget_id,
            available: Some(_),
            busy,
            ..
        } = self
        else {
            return None;
        };
        let language = crate::localization::current_language();
        match winget_id.as_str() {
            "Docker.DockerDesktop" => {
                Some(crate::tr!(language, updater, native_docker_restart).to_owned())
            }
            _ if *busy => Some(busy_application(winget_id, product)),
            _ => None,
        }
    }

    /// Переводит пояснение при выводе, в том числе после смены языка GUI.
    pub fn label(&self) -> String {
        let language = crate::localization::current_language();
        match self {
            Self::NativeApplication {
                product,
                current,
                available,
                ..
            } => {
                let Some(available) = available else {
                    return crate::tr!(
                        language,
                        updater,
                        native_current,
                        app = product,
                        version = current
                    );
                };
                let mut text = crate::tr!(
                    language,
                    updater,
                    native_available,
                    app = product,
                    current = current,
                    available = available
                );
                if let Some(hint) = self.installation_hint() {
                    text.push_str(". ");
                    text.push_str(&hint);
                }
                text
            }
            Self::WingetDelegated { applications } => {
                crate::tr!(
                    language,
                    updater,
                    winget_delegated,
                    apps = applications.join(", ")
                )
            }
            Self::EpicLauncherNative {
                current,
                available,
                running,
            } => {
                if let Some(available) = available {
                    let mut label = crate::tr!(
                        language,
                        updater,
                        epic_native_update,
                        current = current,
                        available = available
                    );
                    if *running {
                        label.push(' ');
                        label.push_str(crate::tr!(language, updater, epic_running));
                    }
                    label
                } else {
                    crate::tr!(language, updater, epic_native_current, current = current)
                }
            }
            Self::EpicLauncherLegacy { current, legacy } => crate::tr!(
                crate::localization::current_language(),
                updater,
                epic_launcher_legacy,
                current = current,
                legacy = legacy
            ),
        }
    }
}

/// Снимок состояния одного обновляемого модуля.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ModuleSnapshot {
    /// Уникальное имя модуля.
    pub name: String,
    /// Категория модуля.
    pub kind: ModuleKind,
    /// Установлен ли модуль в системе.
    pub installed: bool,
    /// Выбран ли модуль пользователем для запуска обновления.
    pub selected: bool,
    /// Требуются ли повышенные привилегии для обновления.
    pub requires_elevation: bool,
    /// Поддерживает ли модуль безопасный выбор отдельных обновлений.
    #[serde(default = "package_selection_supported_by_default")]
    pub supports_package_selection: bool,
    /// Текущее состояние проверки.
    pub status: ModuleStatus,
    /// Список доступных обновлений внутри модуля.
    pub updates: Vec<PackageUpdate>,
    /// Эти записи никогда не становятся заданиями, даже при выборе всех пакетов.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notices: Vec<ModuleNotice>,
}

impl ModuleSnapshot {
    /// Создаёт выбранный снимок со статусом [`ModuleStatus::NotFound`].
    pub fn new(name: impl Into<String>, kind: ModuleKind, requires_elevation: bool) -> Self {
        Self {
            name: name.into(),
            kind,
            installed: false,
            selected: true,
            requires_elevation,
            supports_package_selection: true,
            status: ModuleStatus::NotFound,
            updates: Vec::new(),
            notices: Vec::new(),
        }
    }

    /// Можно ли включить модуль в план автоматической установки.
    pub fn can_update(&self) -> bool {
        self.installed
            && self.status.has_updates()
            && !self.updates.is_empty()
            && self.name != "windows-update"
    }

    /// Возвращает название модуля для интерфейса и поиска.
    pub fn display_name(&self) -> &str {
        crate::updaters::native_title(&self.name).unwrap_or(&self.name)
    }

    /// У приложений отдельная подпись в GUI при общих с инструментами фильтрах CLI.
    pub fn category_label(&self) -> &'static str {
        if crate::updaters::native_title(&self.name).is_some() {
            crate::tr!(
                crate::localization::current_language(),
                model,
                kind_application
            )
        } else {
            self.kind.label()
        }
    }

    /// Общий путь показываем один раз. У разных экземпляров пути указаны построчно.
    pub fn checked_executable(&self) -> Option<&str> {
        let path = self.updates.first()?.checked_path()?;
        self.updates
            .iter()
            .all(|u| u.checked_path() == Some(path))
            .then_some(path)
    }

    /// Количество пакетов в плане с учётом полных системных транзакций.
    pub fn selected_packages(&self) -> usize {
        if !self.can_update() || !self.selected {
            0
        } else if self.supports_package_selection {
            self.updates.iter().filter(|update| update.selected).count()
        } else {
            self.updates.len()
        }
    }

    /// Возвращает пользовательскую метку статуса с особыми инструкциями для
    /// Центра обновления Windows.
    pub fn status_label(&self) -> String {
        let language = crate::localization::current_language();
        if self.name == "docker-desktop"
            && matches!(self.status, ModuleStatus::ManagedExternally(_))
        {
            return crate::tr!(language, updater, native_docker_stopped).to_owned();
        }
        if self.name == "pip" && matches!(self.status, ModuleStatus::NotFound) {
            return crate::tr!(language, updater, python_missing).to_owned();
        }
        if self.name == "windows-update"
            && let ModuleStatus::UpdatesAvailable(count) = self.status
        {
            return crate::tr!(language, model, status_windows_updates, count = count);
        }

        self.status.label()
    }

    /// Формирует строки `name: current -> available` либо одну строку-заглушку.
    pub fn detail_lines(&self) -> Vec<String> {
        if self.updates.is_empty() {
            return vec![
                crate::tr!(
                    crate::localization::current_language(),
                    model,
                    status_empty_updates
                )
                .to_owned(),
            ];
        }

        let separate_paths = self.checked_executable().is_none();
        self.updates
            .iter()
            .map(|update| {
                let mut line = format!(
                    "{}: {} -> {}",
                    update.display_name(),
                    update.current_version,
                    update.available_version
                );
                if separate_paths && let Some(path) = update.checked_path() {
                    line.push('\n');
                    line.push_str(path);
                }
                line
            })
            .collect()
    }
}

fn package_selection_supported_by_default() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::localization::{Language, with_language};

    #[test]
    fn status_labels_and_has_updates_are_consistent() {
        assert_eq!(ModuleStatus::NotFound.label(), "Not installed");
        assert_eq!(ModuleStatus::UpToDate.label(), "Up to date");
        assert_eq!(
            ModuleStatus::UpdatesAvailable(3).label(),
            "Updates available: 3"
        );
        assert!(ModuleStatus::UpdatesAvailable(1).has_updates());
        assert!(!ModuleStatus::UpToDate.has_updates());
    }

    #[test]
    fn detail_lines_returns_placeholder_when_no_updates() {
        let module = ModuleSnapshot::new("pip", ModuleKind::Python, false);
        let details = module.detail_lines();
        assert_eq!(details, vec!["No individual updates to display".to_owned()]);
    }

    #[test]
    fn detail_lines_formats_updates() {
        let mut module = ModuleSnapshot::new("pip", ModuleKind::Python, false);
        module.updates = vec![
            PackageUpdate::new("requests", "2.31.0", "2.32.0"),
            PackageUpdate::new("urllib3", "2.0.0", "2.1.0"),
        ];

        let details = module.detail_lines();
        assert_eq!(details.len(), 2);
        assert_eq!(details[0], "requests: 2.31.0 -> 2.32.0");
        assert_eq!(details[1], "urllib3: 2.0.0 -> 2.1.0");
    }

    #[test]
    fn detail_lines_include_update_scope() {
        let mut module = ModuleSnapshot::new("vscode-extensions", ModuleKind::Tool, false);
        module.updates =
            vec![PackageUpdate::new("ms-python.python", "1.0.0", "2.0.0").with_scope("Python")];

        assert_eq!(
            module.detail_lines(),
            vec!["[Python] ms-python.python: 1.0.0 -> 2.0.0".to_owned()]
        );
        assert_eq!(
            module.updates[0].selection_key(),
            "scope::Python::ms-python.python"
        );
    }

    #[test]
    fn node_self_update_scope_is_displayed_in_the_selected_language() {
        let update = PackageUpdate::new("npm", "1.0", "2.0").with_scope("самообновление");

        assert_eq!(update.display_name(), "[self-update] npm");
        with_language(Language::Russian, || {
            assert_eq!(update.display_name(), "[самообновление] npm");
        });
    }

    #[test]
    fn status_labels_follow_the_selected_language() {
        with_language(Language::Russian, || {
            assert_eq!(ModuleStatus::NotFound.label(), "Не установлен");
            assert_eq!(ModuleStatus::UpToDate.label(), "Актуален");
            assert_eq!(
                ModuleStatus::UpdatesAvailable(3).label(),
                "Доступно обновлений: 3"
            );

            let mut module = ModuleSnapshot::new("windows-update", ModuleKind::System, true);
            module.status = ModuleStatus::UpdatesAvailable(2);
            assert_eq!(
                module.status_label(),
                "Доступно обновлений: 2. Установите их через Центр обновления Windows"
            );
        });
    }

    #[test]
    fn windows_update_status_recommends_update_center() {
        let mut module = ModuleSnapshot::new("windows-update", ModuleKind::System, true);
        module.status = ModuleStatus::UpdatesAvailable(2);

        assert_eq!(
            module.status_label(),
            "Available updates: 2. Install them through Windows Update"
        );
    }
}
