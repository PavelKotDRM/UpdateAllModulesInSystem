//! Базовые абстракции обновляторов и утилиты запуска внешних команд.

mod parsing;

pub use parsing::heuristic_parse_updates;

use crate::model::{ModuleNotice, PackageUpdate};
use std::cell::RefCell;
use std::collections::HashSet;
use std::error::Error as StdError;
use std::fmt::{Display, Formatter};
use std::io::{self, Read};
use std::process::{Command, Stdio};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc::Sender,
};
use std::thread;

#[cfg(target_os = "windows")]
use encoding_rs::{IBM866, WINDOWS_1251};

thread_local! {
    static UPDATE_CANCELLATION: RefCell<Option<UpdateCancellation>> = const { RefCell::new(None) };
    static COMMAND_EXECUTOR: RefCell<Option<Arc<dyn CommandExecutor>>> = const { RefCell::new(None) };
}

#[derive(Default)]
struct CancellationState {
    cancelled: AtomicBool,
    active_processes: Mutex<HashSet<u32>>,
    termination_errors: Mutex<Vec<String>>,
}

/// Потокобезопасный сигнал отмены очереди и активных дочерних процессов.
#[derive(Clone, Default)]
pub struct UpdateCancellation {
    state: Arc<CancellationState>,
}

impl UpdateCancellation {
    /// Сразу останавливает запуск новых команд, пока другой поток завершает активные.
    pub(crate) fn request_cancel(&self) {
        self.state.cancelled.store(true, Ordering::Release);
    }

    /// Запрашивает остановку очереди и завершает зарегистрированные деревья процессов.
    ///
    /// Возвращает сообщения о процессах, которые не удалось завершить.
    pub fn cancel(&self) -> Vec<String> {
        self.request_cancel();
        let process_ids = self
            .state
            .active_processes
            .lock()
            .expect("active processes mutex poisoned")
            .iter()
            .copied()
            .collect::<Vec<_>>();
        let mut errors = Vec::new();
        for process_id in process_ids {
            if let Err(error) = terminate_process_tree(process_id) {
                errors.push(crate::tr!(
                    crate::localization::current_language(),
                    updater,
                    process_tree_termination_failed,
                    process_id = process_id,
                    error = error
                ));
            }
        }
        errors
    }

    /// Возвращает `true`, если пользователь запросил отмену.
    pub fn is_cancelled(&self) -> bool {
        self.state.cancelled.load(Ordering::Acquire)
    }

    fn register_process(&self, process_id: u32) -> ProcessRegistration {
        let terminate_immediately = {
            let mut active_processes = self
                .state
                .active_processes
                .lock()
                .expect("active processes mutex poisoned");
            if self.is_cancelled() {
                true
            } else {
                active_processes.insert(process_id);
                false
            }
        };
        if terminate_immediately && let Err(error) = terminate_process_tree(process_id) {
            self.state
                .termination_errors
                .lock()
                .expect("termination errors mutex poisoned")
                .push(crate::tr!(
                    crate::localization::current_language(),
                    updater,
                    process_tree_termination_failed,
                    process_id = process_id,
                    error = error
                ));
        }
        ProcessRegistration {
            cancellation: self.clone(),
            process_id,
        }
    }

    pub(crate) fn take_termination_errors(&self) -> Vec<String> {
        std::mem::take(
            &mut *self
                .state
                .termination_errors
                .lock()
                .expect("termination errors mutex poisoned"),
        )
    }
}

struct ProcessRegistration {
    cancellation: UpdateCancellation,
    process_id: u32,
}

impl Drop for ProcessRegistration {
    fn drop(&mut self) {
        self.cancellation
            .state
            .active_processes
            .lock()
            .expect("active processes mutex poisoned")
            .remove(&self.process_id);
    }
}

/// Выполняет операцию, связывая запускаемые ею процессы с сигналом отмены.
pub fn with_update_cancellation<T>(
    cancellation: UpdateCancellation,
    operation: impl FnOnce() -> T,
) -> T {
    UPDATE_CANCELLATION.with(|active| {
        let previous = active.replace(Some(cancellation));
        let result = operation();
        active.replace(previous);
        result
    })
}

fn register_active_process(process_id: u32) -> Option<ProcessRegistration> {
    UPDATE_CANCELLATION.with(|active| {
        active
            .borrow()
            .as_ref()
            .map(|cancellation| cancellation.register_process(process_id))
    })
}

pub(crate) fn is_update_cancelled() -> bool {
    UPDATE_CANCELLATION.with(|active| {
        active
            .borrow()
            .as_ref()
            .is_some_and(UpdateCancellation::is_cancelled)
    })
}

/// Прерывает многошаговый адаптер перед запуском очередной команды или запроса.
pub(crate) fn check_cancellation() -> Result<(), UpdaterError> {
    if is_update_cancelled() {
        Err(UpdaterError::Message(
            crate::tr!(
                crate::localization::current_language(),
                app,
                phase_cancelled
            )
            .to_owned(),
        ))
    } else {
        Ok(())
    }
}

#[cfg(target_os = "windows")]
fn terminate_process_tree(process_id: u32) -> io::Result<()> {
    let mut command = Command::new("taskkill");
    command
        .args(["/T", "/F", "/PID"])
        .arg(process_id.to_string())
        .stdin(Stdio::null());
    hide_child_console(&mut command);
    let output = command.output()?;
    if output.status.success() {
        return Ok(());
    }

    let details = format!(
        "{}{}",
        decode_bytes(&output.stdout),
        decode_bytes(&output.stderr)
    );
    Err(io::Error::other(crate::tr!(
        crate::localization::current_language(),
        updater,
        taskkill_failed,
        code = output
            .status
            .code()
            .map_or_else(|| "None".to_owned(), |code| code.to_string()),
        details = details.trim()
    )))
}

#[cfg(unix)]
fn terminate_process_tree(process_id: u32) -> io::Result<()> {
    unsafe extern "C" {
        fn kill(process_id: i32, signal: i32) -> i32;
    }

    const SIGTERM: i32 = 15;
    let process_group = i32::try_from(process_id)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    if unsafe { kill(-process_group, SIGTERM) } == 0 {
        return Ok(());
    }

    let error = io::Error::last_os_error();
    if error.kind() == io::ErrorKind::NotFound {
        Ok(())
    } else {
        Err(error)
    }
}

#[cfg(not(any(target_os = "windows", unix)))]
fn terminate_process_tree(_process_id: u32) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        crate::tr!(
            crate::localization::current_language(),
            updater,
            process_termination_unsupported
        ),
    ))
}

fn configure_process_group(command: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(target_os = "windows")]
    if crate::system::console_detached() {
        hide_child_console(command);
        // Без консоли интерактивный запрос не увидеть: пусть он сразу получит EOF.
        command.stdin(Stdio::null());
    }
    #[cfg(not(any(unix, target_os = "windows")))]
    let _ = command;
}

#[cfg(target_os = "windows")]
fn hide_child_console(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

    command.creation_flags(CREATE_NO_WINDOW);
}

/// Трейт, описывающий жизненный цикл обновлятора конкретного менеджера пакетов.
pub trait Updater: Send + Sync {
    /// Возвращает стабильное имя обновлятора.
    fn name(&self) -> &'static str;
    /// Указывает, можно ли безопасно обновлять выбранные пакеты отдельно.
    fn supports_package_selection(&self) -> bool {
        true
    }
    /// Проверяет, доступен ли соответствующий менеджер пакетов в системе.
    fn is_installed(&self) -> bool;
    /// Собирает список доступных обновлений.
    ///
    /// # Errors
    /// Возвращает [`UpdaterError`], если вызов менеджера завершился неуспешно
    /// или вывод не удалось разобрать.
    fn check_updates(&self) -> Result<Vec<PackageUpdate>, UpdaterError>;

    /// Дополняет снимок информацией, полученной во время той же проверки.
    ///
    /// # Errors
    /// Возвращает ошибку проверки обновлений.
    fn check_with_notices(
        &self,
        _notices: &mut Vec<ModuleNotice>,
    ) -> Result<Vec<PackageUpdate>, UpdaterError> {
        self.check_updates()
    }

    /// Применяет обновления для выбранных пакетов.
    ///
    /// Пустой `selected_updates` означает использование стратегии обновлятора
    /// по умолчанию; `force_yes` разрешает автоматическое подтверждение.
    ///
    /// # Errors
    /// Возвращает [`UpdaterError`], если команда обновления завершилась ошибкой.
    fn apply_updates(
        &self,
        force_yes: bool,
        selected_updates: &[PackageUpdate],
        log_sender: &Sender<String>,
    ) -> Result<(), UpdaterError>;
}

/// Типизированные ошибки взаимодействия с внешними менеджерами пакетов.
#[derive(Debug)]
pub enum UpdaterError {
    /// Найденный в PATH ярлык не ведёт к установленной среде.
    NotInstalled,
    /// Программой управляет другой менеджер, если он известен.
    ManagedExternally(Option<&'static str>),
    /// Процесс не удалось создать.
    SpawnError { program: String, source: io::Error },
    /// Не удалось прочитать вывод или дождаться завершения процесса.
    StreamError { program: String, source: io::Error },
    /// Команда завершилась ненулевым кодом там, где требуется успех.
    CommandFailed {
        program: String,
        code: Option<i32>,
        stderr: String,
    },
    /// Менеджер вернул некорректный JSON.
    JsonError(serde_json::Error),
    /// HTTP-запрос завершился ошибкой.
    HttpError(reqwest::Error),
    /// Ошибка, не имеющая более специализированного варианта.
    Message(String),
}

impl Display for UpdaterError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        let language = crate::localization::current_language();
        let message = match self {
            Self::NotInstalled => crate::tr!(language, model, status_not_found).to_owned(),
            Self::ManagedExternally(manager) => crate::model::managed_label(*manager),
            Self::SpawnError { program, source } => crate::tr!(
                language,
                updater,
                command_spawn_error,
                program = program,
                error = source
            ),
            Self::StreamError { program, source } => crate::tr!(
                language,
                updater,
                command_stream_error,
                program = program,
                error = source
            ),
            Self::CommandFailed {
                program,
                code,
                stderr,
            } => crate::tr!(
                language,
                updater,
                command_failed,
                program = program,
                code = code.map_or_else(|| "None".to_owned(), |code| code.to_string()),
                stderr = stderr
            ),
            Self::JsonError(error) => {
                crate::tr!(language, updater, json_error, error = error)
            }
            Self::HttpError(error) => {
                crate::tr!(language, updater, http_error, error = error)
            }
            Self::Message(message) => message.clone(),
        };
        formatter.write_str(&message)
    }
}

impl StdError for UpdaterError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            Self::SpawnError { source, .. } | Self::StreamError { source, .. } => Some(source),
            Self::JsonError(error) => Some(error),
            Self::HttpError(error) => Some(error),
            Self::CommandFailed { .. }
            | Self::Message(_)
            | Self::NotInstalled
            | Self::ManagedExternally(_) => None,
        }
    }
}

impl From<serde_json::Error> for UpdaterError {
    fn from(error: serde_json::Error) -> Self {
        Self::JsonError(error)
    }
}

impl From<reqwest::Error> for UpdaterError {
    fn from(error: reqwest::Error) -> Self {
        Self::HttpError(error)
    }
}

/// Результат выполнения внешней команды.
#[derive(Debug, Clone)]
pub struct CommandOutput {
    /// Захваченный `stdout`.
    pub stdout: String,
    /// Захваченный `stderr`.
    pub stderr: String,
    /// Код выхода процесса.
    pub exit_code: Option<i32>,
    /// Признак успешного завершения процесса.
    pub success: bool,
}

/// Исполнитель внешних команд, подменяемый в тестах адаптеров.
pub(crate) trait CommandExecutor: Send + Sync {
    /// Выполняет команду с полным захватом вывода.
    fn capture(&self, program: &str, args: &[String]) -> Result<CommandOutput, UpdaterError>;

    /// Выполняет команду с потоковой передачей вывода.
    fn stream(
        &self,
        program: &str,
        args: &[String],
        log_sender: &Sender<String>,
    ) -> Result<CommandOutput, UpdaterError>;
}

#[cfg(test)]
pub(crate) fn with_command_executor<T>(
    executor: Arc<dyn CommandExecutor>,
    operation: impl FnOnce() -> T,
) -> T {
    COMMAND_EXECUTOR.with(|active| {
        let previous = active.replace(Some(executor));
        let result = operation();
        active.replace(previous);
        result
    })
}

fn command_executor() -> Option<Arc<dyn CommandExecutor>> {
    COMMAND_EXECUTOR.with(|active| active.borrow().clone())
}

impl CommandOutput {
    /// Объединяет непустые `stdout` и `stderr`, сохраняя их порядок.
    pub fn merged_text(&self) -> String {
        if self.stderr.trim().is_empty() {
            return self.stdout.clone();
        }

        if self.stdout.trim().is_empty() {
            return self.stderr.clone();
        }

        format!("{}\n{}", self.stdout, self.stderr)
    }
}

impl Display for CommandOutput {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.merged_text())
    }
}

/// Проверяет наличие исполняемого файла в `PATH`.
pub fn command_exists(program: &str) -> bool {
    find_command(program).is_some()
}

/// Ищет полный путь к исполняемому файлу в `PATH`.
///
/// На Windows учитывает расширения из `PATHEXT`.
pub fn find_command(program: &str) -> Option<String> {
    let path = std::path::Path::new(program);
    if path.is_absolute() {
        return is_executable_file(path).then(|| program.to_owned());
    }
    command_paths(program).next()
}

fn is_executable_file(path: &std::path::Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .is_ok_and(|info| info.is_file() && info.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    path.is_file()
}

/// Возвращает кандидатов в порядке PATH, в том числе за нерабочим ярлыком.
pub(crate) fn command_paths(program: &str) -> impl Iterator<Item = String> + '_ {
    let command_path = std::env::var_os("PATH").unwrap_or_default();
    let path_entries: Vec<_> = std::env::split_paths(&command_path)
        .filter(|entry| !entry.as_os_str().is_empty())
        .collect();

    #[cfg(target_os = "windows")]
    let extensions: Vec<String> = std::env::var_os("PATHEXT")
        .map(|value| {
            value
                .to_string_lossy()
                .split(';')
                .map(|ext| ext.trim().to_ascii_lowercase())
                .filter(|ext| !ext.is_empty())
                .collect::<Vec<_>>()
        })
        .filter(|extensions| !extensions.is_empty())
        .unwrap_or_else(|| vec![".exe".to_owned(), ".cmd".to_owned(), ".bat".to_owned()]);

    #[cfg(not(target_os = "windows"))]
    let extensions: Vec<String> = vec![String::new()];

    let names = extensions
        .into_iter()
        .map(|ext| format!("{program}{ext}"))
        .collect::<Vec<_>>();
    path_entries
        .into_iter()
        .flat_map(move |directory| {
            names
                .iter()
                .map(|name| directory.join(name))
                .collect::<Vec<_>>()
        })
        .filter(|candidate| is_executable_file(candidate))
        .map(|candidate| candidate.to_string_lossy().into_owned())
}

/// Выполняет команду и полностью захватывает вывод потоков.
///
/// Ненулевой код завершения не преобразуется в ошибку: вызывающий код должен
/// проверить [`CommandOutput::success`]. Это необходимо для команд проверки,
/// которые сообщают о доступных обновлениях специальным кодом выхода.
///
/// # Errors
/// Возвращает [`UpdaterError`], если процесс не удалось запустить или дождаться
/// его завершения.
pub fn capture_command(program: &str, args: &[String]) -> Result<CommandOutput, UpdaterError> {
    capture_configured(program, args, |_| {})
}

/// Настраивает окружение только дочернего процесса, не меняя окружение других потоков.
pub(crate) fn capture_configured(
    program: &str,
    args: &[String],
    configure: impl FnOnce(&mut Command),
) -> Result<CommandOutput, UpdaterError> {
    check_cancellation()?;
    if let Some(executor) = command_executor() {
        return executor.capture(program, args);
    }
    let executable = find_command(program).unwrap_or_else(|| program.to_owned());
    let mut command = Command::new(executable);
    configure(&mut command);
    command
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure_process_group(&mut command);
    let child = command.spawn().map_err(|source| UpdaterError::SpawnError {
        program: program.to_owned(),
        source,
    })?;
    let _registration = register_active_process(child.id());
    let output = child
        .wait_with_output()
        .map_err(|source| UpdaterError::StreamError {
            program: program.to_owned(),
            source,
        })?;

    Ok(CommandOutput {
        stdout: decode_bytes(&output.stdout),
        stderr: decode_bytes(&output.stderr),
        exit_code: output.status.code(),
        success: output.status.success(),
    })
}

/// Выполняет команду и потоково пересылает строки вывода в канал логов.
///
/// Как и [`capture_command`], возвращает [`CommandOutput`] при любом коде
/// завершения. `stdout` и `stderr` читаются параллельно, чтобы дочерний процесс
/// не заблокировался при заполнении одного из каналов.
///
/// # Errors
/// Возвращает [`UpdaterError`], если запуск, ожидание процесса или чтение
/// потоков завершились неуспешно.
pub fn stream_command(
    program: &str,
    args: &[String],
    log_sender: &Sender<String>,
) -> Result<CommandOutput, UpdaterError> {
    stream_configured(program, args, log_sender, |_| {})
}

/// Вариант потокового запуска с настройками только для дочерней команды.
pub(crate) fn stream_configured(
    program: &str,
    args: &[String],
    log_sender: &Sender<String>,
    configure: impl FnOnce(&mut Command),
) -> Result<CommandOutput, UpdaterError> {
    run_stream(
        program,
        args,
        log_sender,
        configure,
        CancelAction::Terminate,
    )
}

/// Прерывать замену файлов в установленном приложении небезопасно. Проверяем
/// отмену до запуска, затем ждём завершения инсталлятора и останавливаем очередь.
pub(crate) fn stream_installer(
    program: &str,
    args: &[String],
    log_sender: &Sender<String>,
    working_directory: &std::path::Path,
) -> Result<CommandOutput, UpdaterError> {
    stream_installer_configured(program, args, log_sender, |cmd| {
        cmd.current_dir(working_directory);
    })
}

/// Сохраняет тот же режим отмены при настройке переменных дочернего процесса.
pub(crate) fn stream_installer_configured(
    program: &str,
    args: &[String],
    log_sender: &Sender<String>,
    configure: impl FnOnce(&mut Command),
) -> Result<CommandOutput, UpdaterError> {
    run_stream(
        program,
        args,
        log_sender,
        configure,
        CancelAction::WaitForInstaller,
    )
}

enum CancelAction {
    Terminate,
    WaitForInstaller,
}

fn run_stream(
    program: &str,
    args: &[String],
    log_sender: &Sender<String>,
    configure: impl FnOnce(&mut Command),
    on_cancel: CancelAction,
) -> Result<CommandOutput, UpdaterError> {
    check_cancellation()?;
    if let Some(executor) = command_executor() {
        return executor.stream(program, args, log_sender);
    }

    let executable = find_command(program).unwrap_or_else(|| program.to_owned());
    let mut command = Command::new(executable);
    configure(&mut command);
    command
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure_process_group(&mut command);
    check_cancellation()?;
    let mut child = command.spawn().map_err(|source| UpdaterError::SpawnError {
        program: program.to_owned(),
        source,
    })?;
    let _registration = match on_cancel {
        CancelAction::Terminate => register_active_process(child.id()),
        CancelAction::WaitForInstaller => {
            let _ = log_sender.send(
                crate::tr!(
                    crate::localization::current_language(),
                    updater,
                    installer_in_progress
                )
                .to_owned(),
            );
            None
        }
    };

    let stdout = child.stdout.take().ok_or_else(|| {
        UpdaterError::Message(crate::tr!(
            crate::localization::current_language(),
            updater,
            command_stdout_unavailable,
            program = program
        ))
    })?;
    let stderr = child.stderr.take().ok_or_else(|| {
        UpdaterError::Message(crate::tr!(
            crate::localization::current_language(),
            updater,
            command_stderr_unavailable,
            program = program
        ))
    })?;

    let stdout_sender = log_sender.clone();
    let stderr_sender = log_sender.clone();
    let stdout_handle = thread::spawn(move || pump_stream(stdout, stdout_sender, "stdout"));
    let stderr_handle = thread::spawn(move || pump_stream(stderr, stderr_sender, "stderr"));

    let status = child.wait().map_err(|source| UpdaterError::StreamError {
        program: program.to_owned(),
        source,
    })?;

    let stdout_text = stdout_handle.join().map_err(|_| {
        UpdaterError::Message(crate::tr!(
            crate::localization::current_language(),
            updater,
            command_stdout_thread_failed,
            program = program
        ))
    })??;
    let stderr_text = stderr_handle.join().map_err(|_| {
        UpdaterError::Message(crate::tr!(
            crate::localization::current_language(),
            updater,
            command_stderr_thread_failed,
            program = program
        ))
    })??;

    Ok(CommandOutput {
        stdout: stdout_text,
        stderr: stderr_text,
        exit_code: status.code(),
        success: status.success(),
    })
}

fn pump_stream<R: Read + Send + 'static>(
    mut reader: R,
    sender: Sender<String>,
    label: &'static str,
) -> Result<String, UpdaterError> {
    let mut chunk = [0_u8; 4096];
    let mut pending = Vec::new();
    let mut collected = String::new();

    loop {
        let read = reader
            .read(&mut chunk)
            .map_err(|source| UpdaterError::StreamError {
                program: label.to_owned(),
                source,
            })?;

        if read == 0 {
            break;
        }

        for &byte in &chunk[..read] {
            if byte == b'\n' || byte == b'\r' {
                emit_stream_message(&mut pending, &sender, label, &mut collected);
            } else {
                pending.push(byte);
            }
        }
    }

    emit_stream_message(&mut pending, &sender, label, &mut collected);
    Ok(collected)
}

fn emit_stream_message(
    pending: &mut Vec<u8>,
    sender: &Sender<String>,
    label: &str,
    collected: &mut String,
) {
    if pending.is_empty() {
        return;
    }

    let text = decode_bytes(pending);
    pending.clear();
    let trimmed = text.trim_end();
    if !trimmed.is_empty() {
        collected.push_str(trimmed);
        collected.push('\n');
        let _ = sender.send(format!("[{label}] {trimmed}"));
    }
}

/// Декодирует вывод как UTF-8, а на Windows дополнительно пробует CP1251 и
/// CP866 перед заменой некорректных последовательностей.
pub fn decode_bytes(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }

    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_owned();
    }

    #[cfg(target_os = "windows")]
    {
        let (text, _, had_errors) = WINDOWS_1251.decode(bytes);
        if !had_errors {
            return text.into_owned();
        }

        let (text, _, had_errors) = IBM866.decode(bytes);
        if !had_errors {
            return text.into_owned();
        }
    }

    String::from_utf8_lossy(bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    type CommandCalls = Arc<Mutex<Vec<(String, Vec<String>)>>>;

    struct FakeCommandExecutor {
        output: CommandOutput,
        calls: CommandCalls,
    }

    impl CommandExecutor for FakeCommandExecutor {
        fn capture(&self, program: &str, args: &[String]) -> Result<CommandOutput, UpdaterError> {
            self.calls
                .lock()
                .unwrap()
                .push((program.to_owned(), args.to_vec()));
            Ok(self.output.clone())
        }

        fn stream(
            &self,
            program: &str,
            args: &[String],
            log_sender: &Sender<String>,
        ) -> Result<CommandOutput, UpdaterError> {
            let _ = log_sender.send("fake output".to_owned());
            self.capture(program, args)
        }
    }

    #[test]
    fn command_output_merges_streams_correctly() {
        let output = CommandOutput {
            stdout: "line1".to_owned(),
            stderr: "line2".to_owned(),
            exit_code: Some(0),
            success: true,
        };
        assert_eq!(output.merged_text(), "line1\nline2");

        let only_stdout = CommandOutput {
            stdout: "ok".to_owned(),
            stderr: String::new(),
            exit_code: Some(0),
            success: true,
        };
        assert_eq!(only_stdout.merged_text(), "ok");

        let only_stderr = CommandOutput {
            stdout: String::new(),
            stderr: "err".to_owned(),
            exit_code: Some(1),
            success: false,
        };
        assert_eq!(only_stderr.merged_text(), "err");
    }

    #[test]
    fn command_helpers_use_substituted_executor() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let executor = FakeCommandExecutor {
            output: CommandOutput {
                stdout: "captured".to_owned(),
                stderr: String::new(),
                exit_code: Some(0),
                success: true,
            },
            calls: Arc::clone(&calls),
        };
        let (log_sender, log_receiver) = std::sync::mpsc::channel();

        with_command_executor(Arc::new(executor), || {
            let captured = capture_command("tool", &["check".to_owned()]).unwrap();
            let streamed = stream_command("tool", &["update".to_owned()], &log_sender).unwrap();
            assert_eq!(captured.stdout, "captured");
            assert!(streamed.success);
        });

        assert_eq!(log_receiver.recv().unwrap(), "fake output");
        assert_eq!(
            *calls.lock().unwrap(),
            vec![
                ("tool".to_owned(), vec!["check".to_owned()]),
                ("tool".to_owned(), vec!["update".to_owned()]),
            ]
        );
    }

    #[test]
    fn cancellation_blocks_new_processes_before_spawn() {
        let token = UpdateCancellation::default();
        token.request_cancel();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let executor = FakeCommandExecutor {
            calls: Arc::clone(&calls),
            output: CommandOutput {
                success: true,
                exit_code: Some(0),
                stdout: String::new(),
                stderr: String::new(),
            },
        };
        with_update_cancellation(token, || {
            with_command_executor(Arc::new(executor), || {
                assert!(capture_command("python", &[]).is_err());
                assert!(stream_command("uv", &[], &std::sync::mpsc::channel().0).is_err());
            })
        });
        assert!(calls.lock().unwrap().is_empty());
    }

    #[test]
    fn decode_bytes_reads_utf8_text() {
        let bytes = "Привет".as_bytes();
        assert_eq!(decode_bytes(bytes), "Привет");
    }

    #[test]
    fn pump_stream_emits_carriage_return_progress() {
        let output = b"package 10%\rpackage 55%\rpackage 100%\ninstalled\n".to_vec();
        let (sender, receiver) = std::sync::mpsc::channel();

        let collected = pump_stream(std::io::Cursor::new(output), sender, "stdout").unwrap();
        let messages = receiver.iter().collect::<Vec<_>>();

        assert_eq!(
            messages,
            vec![
                "[stdout] package 10%",
                "[stdout] package 55%",
                "[stdout] package 100%",
                "[stdout] installed",
            ]
        );
        assert_eq!(
            collected,
            "package 10%\npackage 55%\npackage 100%\ninstalled\n"
        );
    }

    #[test]
    fn heuristic_parse_updates_skips_noise_and_parses_packages() {
        let text = "\
warning: mirror\n\
package old new\n\
foo 1.0 1.2\n\
bar 2.0 3.0\n\
";

        let updates = heuristic_parse_updates("apt", text);
        assert_eq!(updates.len(), 2);
        assert_eq!(updates[0].name, "apt:foo");
        assert_eq!(updates[0].current_version, "1.0");
        assert_eq!(updates[0].available_version, "1.2");
        assert_eq!(updates[1].name, "apt:bar");
    }

    #[test]
    fn heuristic_parse_updates_reads_pacman_arrow_versions() {
        let updates = heuristic_parse_updates("pacman", "linux 6.8.1-1 -> 6.8.2-1\n");

        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].current_version, "6.8.1-1");
        assert_eq!(updates[0].available_version, "6.8.2-1");
    }

    #[cfg(any(unix, target_os = "windows"))]
    #[test]
    fn cancellation_allows_started_installer_to_finish_then_blocks_next_command() {
        let token = UpdateCancellation::default();
        let worker = token.clone();
        let (log, receiver) = std::sync::mpsc::channel();
        let handle = thread::spawn(move || {
            let directory = tempfile::tempdir().unwrap();
            #[cfg(windows)]
            let (program, args) = (
                "powershell",
                vec![
                    "-NoProfile".to_owned(),
                    "-NonInteractive".to_owned(),
                    "-Command".to_owned(),
                    "Start-Sleep -Milliseconds 150; Write-Output complete".to_owned(),
                ],
            );
            #[cfg(unix)]
            let (program, args) = (
                "sh",
                vec!["-c".to_owned(), "sleep 0.15; printf complete".to_owned()],
            );
            with_update_cancellation(worker, || {
                stream_installer(program, &args, &log, directory.path())
            })
        });
        receiver.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(token.state.active_processes.lock().unwrap().is_empty());
        assert!(token.cancel().is_empty());
        let output = handle.join().unwrap().unwrap();
        assert!(output.success);
        assert_eq!(output.stdout.trim(), "complete");
        with_update_cancellation(token, || assert!(check_cancellation().is_err()));
    }

    #[cfg(any(unix, target_os = "windows"))]
    #[test]
    fn cancellation_terminates_active_process() {
        let cancellation = UpdateCancellation::default();
        let worker_cancellation = cancellation.clone();
        let handle = thread::spawn(move || {
            with_update_cancellation(worker_cancellation, || {
                #[cfg(target_os = "windows")]
                let (program, args) = (
                    if find_command("powershell").is_some() {
                        "powershell"
                    } else {
                        "pwsh"
                    },
                    vec![
                        "-NoProfile".to_owned(),
                        "-Command".to_owned(),
                        "Start-Process -FilePath $env:ComSpec -ArgumentList '/c ping 127.0.0.1 -n 30 > nul' -WindowStyle Hidden; Start-Sleep -Seconds 30".to_owned(),
                    ],
                );
                #[cfg(unix)]
                let (program, args) = ("sh", vec!["-c".to_owned(), "sleep 30 & wait".to_owned()]);

                capture_command(program, &args)
            })
        });

        let deadline = Instant::now() + Duration::from_secs(5);
        while cancellation
            .state
            .active_processes
            .lock()
            .expect("active processes mutex poisoned")
            .is_empty()
        {
            assert!(Instant::now() < deadline, "process was not registered");
            thread::yield_now();
        }

        assert!(cancellation.cancel().is_empty());
        let output = handle
            .join()
            .expect("command thread should not panic")
            .expect("terminated command should still return its output");
        assert!(!output.success);
        assert!(cancellation.is_cancelled());
    }
}
