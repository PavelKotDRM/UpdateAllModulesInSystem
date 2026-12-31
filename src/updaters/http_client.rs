//! Общий HTTP-клиент для сетевых проверок обновлений.

use crate::updater::UpdaterError;
use reqwest::blocking::Client;
use std::sync::OnceLock;
use std::time::Duration;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);

static HTTP_CLIENT: OnceLock<Result<Client, String>> = OnceLock::new();
static INSTALLER_CLIENT: OnceLock<Result<Client, String>> = OnceLock::new();

/// Возвращает общий клиент с ограничениями времени подключения и запроса.
pub(super) fn http_client() -> Result<&'static Client, UpdaterError> {
    get_client(&HTTP_CLIENT, false)
}

/// Ссылки на дистрибутивы проверяет сам адаптер до загрузки файла.
pub(super) fn installer_client() -> Result<&'static Client, UpdaterError> {
    get_client(&INSTALLER_CLIENT, true)
}

fn get_client(
    cell: &'static OnceLock<Result<Client, String>>,
    installer: bool,
) -> Result<&'static Client, UpdaterError> {
    match cell.get_or_init(|| {
        let mut builder = Client::builder()
            .http1_only()
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT);
        if installer {
            builder = builder
                // У blocking::Client тайм-аут ограничивает также каждое чтение.
                .timeout(Duration::from_secs(30))
                .user_agent(concat!("UpdateAllModules/", env!("CARGO_PKG_VERSION")))
                .https_only(true)
                .redirect(reqwest::redirect::Policy::none());
        }
        builder.build().map_err(|error| error.to_string())
    }) {
        Ok(client) => Ok(client),
        Err(error) => Err(UpdaterError::Message(crate::tr!(
            crate::localization::current_language(),
            updater,
            create_http_client_error,
            error = error
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::http_client;

    #[test]
    fn reuses_configured_http_client() {
        let first = http_client().expect("HTTP client should be created");
        let second = http_client().expect("HTTP client should be reused");

        assert!(std::ptr::eq(first, second));
    }
}
