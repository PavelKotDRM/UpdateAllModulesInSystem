//! Загрузка дистрибутивов в отдельный временный каталог до проверки и установки.

use super::{common::ensure_success, http_client::installer_client};
use crate::localization::current_language;
use crate::updater::{UpdaterError, capture_configured, check_cancellation};
use serde::de::DeserializeOwned;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

const MAX_BYTES: u64 = 512 * 1024 * 1024;

/// Хеш из файла SHA256SUMS должен однозначно соответствовать имени дистрибутива.
pub(super) fn checksum<'a>(manifest: &'a str, filename: &str) -> Option<&'a str> {
    let mut matching = manifest.lines().filter_map(|line| {
        let mut fields = line.split_ascii_whitespace();
        let digest = fields.next()?;
        (fields.next()? == filename && fields.next().is_none()).then_some(digest)
    });
    let hash = matching.next()?;
    (matching.next().is_none() && valid_sha256(hash)).then_some(hash)
}

pub(super) fn valid_sha256(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Удерживает файл открытым без разрешения на запись и удаление в Windows.
/// Порядок полей важен: закрываем файл до удаления временного каталога.
pub(super) struct Download {
    _lock: File,
    pub(super) path: PathBuf,
    _directory: tempfile::TempDir,
}

fn io_error(error: io::Error) -> UpdaterError {
    UpdaterError::Message(crate::tr!(
        current_language(),
        updater,
        installer_io,
        error = error
    ))
}

fn invalid_file() -> UpdaterError {
    UpdaterError::Message(crate::tr!(current_language(), updater, installer_invalid).to_owned())
}

pub(super) fn download(
    url: &str,
    name: &str,
    log: &Sender<String>,
) -> Result<Download, UpdaterError> {
    check_cancellation()?;
    let response = installer_client()?
        .get(url)
        .send()
        .and_then(reqwest::blocking::Response::error_for_status)
        // Временные ссылки на GitHub Assets содержат параметры доступа.
        .map_err(reqwest::Error::without_url)?;
    if response.status() != reqwest::StatusCode::OK {
        return Err(invalid_file());
    }
    let size = response.content_length();
    stage(name, response, size, log)
}

fn stage(
    name: &str,
    reader: impl Read,
    size: Option<u64>,
    log: &Sender<String>,
) -> Result<Download, UpdaterError> {
    if !matches!(
        name,
        "EpicGamesLauncherSetup.exe" | "node.msi" | "setup.exe" | "package.nsis.7z"
    ) || size.is_some_and(|n| n == 0 || n > MAX_BYTES)
    {
        return Err(invalid_file());
    }
    let directory = tempfile::Builder::new()
        .prefix("update-all-")
        .tempdir()
        .map_err(io_error)?;
    let path = directory.path().join(name);
    let mut file = File::create_new(&path).map_err(io_error)?;
    copy_download(reader, &mut file, size, log)?;
    file.flush().map_err(io_error)?;
    drop(file);
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ);
    }
    let lock = options.open(&path).map_err(io_error)?;
    Ok(Download {
        _lock: lock,
        path,
        _directory: directory,
    })
}

fn copy_download(
    mut reader: impl Read,
    file: &mut impl Write,
    size: Option<u64>,
    log: &Sender<String>,
) -> Result<(), UpdaterError> {
    let mut buffer = vec![0; 128 * 1024];
    let started = Instant::now();
    let mut total = 0u64;
    let mut last_percent = 0;
    loop {
        check_cancellation()?;
        let read = reader.read(&mut buffer).map_err(io_error)?;
        if started.elapsed() > Duration::from_secs(600) {
            return Err(io_error(io::ErrorKind::TimedOut.into()));
        }
        if read == 0 {
            break;
        }
        total += read as u64;
        if total > size.unwrap_or(MAX_BYTES) {
            return Err(invalid_file());
        }
        file.write_all(&buffer[..read]).map_err(io_error)?;
        if let Some(size) = size {
            let percent = 100 * total / size;
            if percent == 100 || percent >= last_percent + 10 {
                last_percent = percent;
                let _ = log.send(crate::tr!(
                    current_language(),
                    updater,
                    installer_progress,
                    percent = percent
                ));
            }
        }
    }
    check_cancellation()?;
    if total == 0 || size.is_some_and(|expected| total != expected) {
        return Err(invalid_file());
    }
    Ok(())
}

#[cfg(windows)]
pub(super) fn system_directory() -> Result<PathBuf, UpdaterError> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

    let mut buffer = [0u16; 260];
    // SAFETY: передаём вместимость изменяемого буфера в элементах UTF-16.
    let len = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if len == 0 || len >= buffer.len() {
        return Err(io_error(io::Error::last_os_error()));
    }
    Ok(PathBuf::from(std::ffi::OsString::from_wide(&buffer[..len])))
}

#[cfg(not(windows))]
pub(super) fn system_directory() -> Result<PathBuf, UpdaterError> {
    Err(UpdaterError::NotInstalled)
}

/// Исполняем только встроенный в программу сценарий системной PowerShell.
/// Путь не подставляется в текст сценария или аргументы командной строки.
pub(super) fn windows_file_info<T: DeserializeOwned>(
    path: &Path,
    script: &'static str,
) -> Result<T, UpdaterError> {
    let shell = system_directory()?.join(r"WindowsPowerShell\v1.0");
    let program = shell.join("powershell.exe");
    let program = program.to_str().ok_or_else(invalid_file)?;
    let args = [
        "-NoLogo",
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        script,
    ]
    .map(str::to_owned);
    let output = capture_configured(program, &args, |cmd| {
        cmd.env("UAM_FILE", path)
            .env("PSModulePath", shell.join("Modules"))
            .current_dir(&shell);
    })?;
    ensure_success("PowerShell", &output)?;
    Ok(serde_json::from_str(
        output.stdout.trim().trim_start_matches('\u{feff}'),
    )?)
}

/// Инертный файл для тестирования параметров с подменённым исполнителем.
#[cfg(all(test, windows))]
pub(super) fn inert_download(name: &str) -> Download {
    stage(name, &b"test"[..], Some(4), &std::sync::mpsc::channel().0).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::updater::{UpdateCancellation, with_update_cancellation};
    use std::sync::mpsc::channel;

    #[test]
    fn temporary_files_are_unique_locked_and_removed_on_drop() {
        let (tx, rx) = channel();
        let data = &b"test"[..];
        let first = stage("node.msi", data, Some(4), &tx).unwrap();
        let second = stage("node.msi", data, None, &tx).unwrap();
        assert_ne!(first.path, second.path);
        assert!(rx.try_recv().unwrap().contains("100%"));
        let path = first.path.clone();
        #[cfg(windows)]
        assert!(OpenOptions::new().write(true).open(&path).is_err());
        drop(first);
        assert!(!path.exists());
        assert!(!path.parent().unwrap().exists());
        assert!(second.path.is_file());
    }

    #[test]
    fn rejected_downloads_are_never_returned_to_the_installer() {
        let tx = channel().0;
        for size in [0, 3, 5, MAX_BYTES + 1] {
            assert!(stage("node.msi", &b"test"[..], Some(size), &tx).is_err());
        }
        assert!(stage("node.msi", io::empty(), None, &tx).is_err());
        assert!(stage("../node.msi", &b"test"[..], None, &tx).is_err());
    }

    #[test]
    fn download_cancellation_stops_before_reading_the_next_chunk() {
        struct CancelOnRead(UpdateCancellation);
        impl Read for CancelOnRead {
            fn read(&mut self, data: &mut [u8]) -> io::Result<usize> {
                assert!(!self.0.is_cancelled());
                self.0.request_cancel();
                data[0] = 1;
                Ok(1)
            }
        }
        let token = UpdateCancellation::default();
        let reader = CancelOnRead(token.clone());
        let result = with_update_cancellation(token, || {
            stage("EpicGamesLauncherSetup.exe", reader, None, &channel().0)
        });
        assert!(result.is_err());
    }
}
