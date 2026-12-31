//! Тесты выбора конкретного экземпляра и привязки обновления к выпуску.

use super::*;

pub(super) fn example(app: App) -> Installation {
    let path = std::env::temp_dir().join("example app").join("example.exe");
    Installation {
        app,
        title: app.title().to_owned(),
        winget_id: "Example.App",
        version: Version([1, 2, 3, 0]),
        scope: Scope::System,
        path,
        busy: false,
    }
}

#[test]
fn installer_runs_once_between_rechecks_and_never_uses_an_obsolete_plan() {
    use std::cell::Cell;

    let installed = example(App::Code);
    let release = releases::Release::new(Version([1, 3, 0, 0]));
    let selected = installed.plan(&release, &mut vec![]).unwrap();
    let mut updated = installed.clone();
    updated.version = release.version;
    for (before, after, expected_calls, success) in [
        (installed.clone(), updated.clone(), 1, true),
        (installed.clone(), installed.clone(), 1, false),
        (updated.clone(), updated.clone(), 0, true),
        (
            Installation {
                busy: true,
                ..installed.clone()
            },
            updated.clone(),
            0,
            false,
        ),
        (
            Installation {
                scope: Scope::User,
                ..installed.clone()
            },
            updated.clone(),
            0,
            false,
        ),
        (
            Installation {
                version: Version([1, 2, 4, 0]),
                ..installed.clone()
            },
            updated.clone(),
            0,
            false,
        ),
        (
            installed.clone(),
            Installation {
                path: "different.exe".into(),
                ..updated.clone()
            },
            1,
            false,
        ),
    ] {
        let counter = Cell::new(0);
        let mut probes = [before, after].into_iter();
        let result = install_and_verify(
            &installed,
            &selected,
            release.version,
            || Ok(probes.next().expect("unexpected probe")),
            |_| {
                counter.set(counter.get() + 1);
                Ok(())
            },
        );
        assert_eq!(counter.get(), expected_calls);
        assert_eq!(result.is_ok(), success);
    }
    let error = install_and_verify(
        &installed,
        &selected,
        release.version,
        || Ok(installed.clone()),
        |_| Err(UpdaterError::Message("setup failed".into())),
    )
    .unwrap_err();
    assert_eq!(error.to_string(), "setup failed");
}

#[test]
fn application_versions_handle_short_display_and_executable_revisions() {
    assert!(same_version("7.6.0.0", "7.6"));
    assert!(same_version("V3.0.5.0", "3.0.5"));
    assert!(!same_version("3.0.5.1", "3.0.5"));
    for input in [
        "",
        "0.0.0",
        "1.2.3-beta",
        "1..2",
        "1.2.3.4.5",
        "Unknown",
        "1.+2.3",
        "2.4294967296",
    ] {
        assert!(!same_version(input, input), "{input}");
    }
    assert_eq!(
        App::Docker.installed_version("4.103.0.249122"),
        Version::parse("4.103.0")
    );
    assert_eq!(
        App::Vlc.installed_version("3,0,24,0"),
        Version::parse("3.0.24")
    );
    assert_eq!(
        App::Git.installed_version("2.56.1.windows.2"),
        Version::parse("2.56.1.2")
    );
}

#[test]
fn up_to_date_or_newer_never_downgrades_or_becomes_an_installation_job() {
    for app in ALL {
        let installed = example(app);
        for version in [installed.version, Version([1, 1, 1, 0])] {
            let mut notices = vec![];
            assert!(
                installed
                    .plan(&releases::Release::new(version), &mut notices)
                    .is_none()
            );
            assert!(matches!(
                notices.as_slice(),
                [ModuleNotice::NativeApplication {
                    available: None,
                    ..
                }]
            ));
        }
    }
}

#[test]
fn selected_version_and_path_must_survive_recheck_and_post_install_verification() {
    for app in ALL {
        let mut installed = example(app);
        let release = releases::Release::new(Version([1, 3, 0, 0]));
        let plan = installed.plan(&release, &mut vec![]).unwrap();
        assert!(installed.check_selection(&plan).unwrap());
        assert!(installed.verify_after(release.version).is_err());
        let serialized = serde_json::to_string(&plan).unwrap();
        let stale: PackageUpdate = serde_json::from_str(&serialized).unwrap();
        assert!(installed.check_selection(&stale).is_err());
        let mut other = plan.clone();
        other.checked_executable = Some("other.exe".into());
        assert!(installed.check_selection(&other).is_err());
        other = plan.clone();
        other.name.push_str(" Preview");
        assert!(installed.check_selection(&other).is_err());
        installed.busy = true;
        assert!(installed.check_selection(&plan).is_err());
        installed.busy = false;
        installed.version = Version([1, 2, 4, 0]);
        assert!(installed.check_selection(&plan).is_err());
        installed.version = release.version;
        assert!(!installed.check_selection(&plan).unwrap());
        installed.verify_after(release.version).unwrap();
        installed.version = Version([1, 4, 0, 0]);
        assert!(installed.check_selection(&plan).is_err());
    }
}

#[test]
fn cancellation_and_empty_plans_never_invoke_an_installer() {
    use crate::updater::{UpdateCancellation, with_update_cancellation};
    let tx = std::sync::mpsc::channel().0;
    for app in ALL {
        assert!(app.apply_updates(true, &[], &tx).is_err());
        let token = UpdateCancellation::default();
        token.request_cancel();
        let plan = example(app)
            .plan(&releases::Release::new(Version([2, 0, 0, 0])), &mut vec![])
            .unwrap();
        assert!(with_update_cancellation(token, || app.apply_updates(true, &[plan], &tx)).is_err());
    }
}

#[cfg(not(all(windows, target_arch = "x86_64")))]
#[test]
fn unsupported_platforms_never_try_to_run_windows_commands() {
    for app in ALL {
        assert!(!app.is_installed());
        assert!(matches!(
            app.check_updates(),
            Err(UpdaterError::NotInstalled)
        ));
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[test]
#[ignore = "Downloads and verifies signed Windows installers. Never executes them."]
fn live_signed_download_native_apps() {
    let (tx, _rx) = std::sync::mpsc::channel();
    for (app, scope) in [
        (App::Bruno, Scope::System),
        (App::Bitwarden, Scope::System),
        (App::Git, Scope::System),
        (App::Code, Scope::System),
        (App::Code, Scope::User),
        (App::Telegram, Scope::User),
        (App::Vlc, Scope::System),
        (App::Wireshark, Scope::System),
    ] {
        let mut installed = example(app);
        installed.scope = scope;
        if app == App::Wireshark {
            installed.version = Version([5, 0, 0, 0]);
        }
        eprintln!("Checking {} ({:?})", app.title(), installed.scope);
        let release = releases::fetch(&installed).unwrap();
        let setup = releases::prepare(&installed, &release, &tx)
            .unwrap()
            .unwrap();
        assert!(setup.setup.path.exists());
        let path = setup.setup.path.clone();
        let payload = setup.payload.as_ref().map(|p| p.path.clone());
        assert_eq!(payload.is_some(), app == App::Bitwarden);
        drop(setup);
        assert!(!path.exists());
        assert!(payload.is_none_or(|p| !p.exists()));
        eprintln!("Verified {} {}", app.title(), release.version);
    }
}
