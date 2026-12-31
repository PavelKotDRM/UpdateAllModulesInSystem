//! Проверки интерфейса без запуска менеджеров пакетов или чтения конфигурации.

use super::{Appearance, GuiApp, GuiTab, SelectionFilter, UpdateScope, state::GuiState};
use crate::localization::Language;
use crate::model::{ModuleKind, ModuleSnapshot, ModuleStatus, PackageUpdate};
use egui::{Context, RawInput, Rect, pos2, vec2};

pub(super) fn sample(ctx: &Context, language: Language, appearance: Appearance) -> GuiApp {
    let settings = GuiState {
        language: Some(language),
        appearance,
        ..Default::default()
    };
    let mut app = GuiApp::from_state(ctx, SelectionFilter::default(), settings, Vec::new());
    let mut modules = Vec::new();
    for (name, kind, packages) in [
        (
            "winget",
            ModuleKind::System,
            vec![
                ("Git", "2.50.0", "2.51.0"),
                ("PowerShell", "7.5.0", "7.5.2"),
                ("uv", "0.13.0", "0.14.0"),
            ],
        ),
        (
            "rustup",
            ModuleKind::Tool,
            vec![("stable-x86_64-pc-windows-msvc", "1.99.0", "1.100.0")],
        ),
        (
            "vscode-extensions",
            ModuleKind::Tool,
            vec![
                ("ms-python.python", "2026.1", "2026.2"),
                ("rust-lang.rust-analyzer", "0.3.2", "0.3.3"),
            ],
        ),
        (
            "pip",
            ModuleKind::Python,
            vec![
                ("requests", "2.32.0", "2.32.3"),
                ("packaging", "25.0", "26.0"),
            ],
        ),
        ("uv", ModuleKind::Python, vec![]),
        ("npm", ModuleKind::Tool, vec![]),
        ("node", ModuleKind::Tool, vec![]),
        ("pnpm", ModuleKind::Tool, vec![]),
        ("choco", ModuleKind::System, vec![]),
        ("windows-update", ModuleKind::System, vec![]),
    ] {
        let mut module = ModuleSnapshot::new(name, kind, kind == ModuleKind::System);
        module.installed = true;
        module.updates = packages
            .into_iter()
            .map(|(name, current, next)| PackageUpdate::new(name, current, next))
            .collect();
        module.status = match name {
            "uv" => ModuleStatus::ManagedExternally(Some("winget".to_owned())),
            "choco" => ModuleStatus::Error("Connection timed out".to_owned()),
            _ if module.updates.is_empty() => ModuleStatus::UpToDate,
            _ => ModuleStatus::UpdatesAvailable(module.updates.len()),
        };
        modules.push(module);
    }
    app.events_tx
        .send(super::GuiEvent::ScanFinished(modules))
        .unwrap();
    app.process_events();
    app.modules[0].updates[0].selected = false;
    app
}

#[test]
fn manual_launcher_hint_is_visible_searchable_and_excluded_from_all_updates() {
    let ctx = Context::default();
    let mut app = sample(&ctx, Language::English, Appearance::Light);
    app.modules.truncate(1);
    let winget = &mut app.modules[0];
    winget
        .notices
        .push(crate::model::ModuleNotice::EpicLauncherLegacy {
            current: "0.139.0".into(),
            legacy: "1.3.210.0".into(),
        });
    assert_eq!(app.selection_totals(), (2, 3));
    assert_eq!(app.update_plan(UpdateScope::All)[0].updates.len(), 3);
    assert!(app.matches_filter(&app.modules[0], "epic"));
    app.modules[0].updates.clear();
    app.modules[0].status = ModuleStatus::ManualCheck;
    assert!(app.matches_filter(&app.modules[0], "legacy"));
    assert!(app.update_plan(UpdateScope::All).is_empty());
    assert_eq!(app.selection_totals(), (0, 0));
    for (language, hint) in [
        (Language::English, "Check now"),
        (Language::Russian, "Проверить сейчас"),
    ] {
        app.language = language;
        for size in [vec2(1110., 750.), vec2(500., 460.)] {
            frame_at_size(&ctx, &mut app, vec![], size);
            let labels = frame_at_size(&ctx, &mut app, vec![], size);
            let guide = crate::localization::catalog(language).gui.epic_guide;
            for expected in [hint, guide] {
                assert!(
                    labels.iter().any(|(label, rect)| {
                        label.contains(expected) && rect.bottom() <= size.y - 14.
                    }),
                    "{expected} in {size:?}: {labels:?}"
                );
            }
        }
    }
}

#[test]
fn renders_every_tab_and_confirmation_in_both_languages() {
    for (language, appearance, width, height) in [
        (Language::Russian, Appearance::Light, 1110., 750.),
        (Language::Russian, Appearance::Dark, 500., 460.),
        (Language::English, Appearance::Light, 875., 610.),
        (Language::English, Appearance::Dark, 810., 580.),
    ] {
        let ctx = Context::default();
        let mut app = sample(&ctx, language, appearance);
        app.view.expanded.insert("winget".to_owned());
        for tab in [
            GuiTab::Overview,
            GuiTab::Modules,
            GuiTab::Logs,
            GuiTab::Settings,
        ] {
            app.view.tab = tab;
            for step in 0..3 {
                if step == 2 && tab == GuiTab::Modules {
                    app.view.pending = Some(UpdateScope::All);
                }
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(width, height))),
                    ..Default::default()
                };
                let mut output = ctx.run_ui(input, |ui| app.show_ui(ui));
                output.textures_delta.clear();
                assert!(!output.shapes.is_empty());
                assert_eq!(app.selection_totals(), (7, 8));
                assert!(!app.busy());
            }
            app.view.pending = None;
        }
    }
}

fn frame(ctx: &Context, app: &mut GuiApp, events: Vec<egui::Event>) -> Vec<(String, Rect)> {
    frame_at_size(ctx, app, events, vec2(1110., 750.))
}

fn frame_at_size(
    ctx: &Context,
    app: &mut GuiApp,
    events: Vec<egui::Event>,
    size: egui::Vec2,
) -> Vec<(String, Rect)> {
    fn labels(shape: &egui::Shape, output: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Text(text) => {
                output.push((text.galley.text().to_owned(), text.visual_bounding_rect()))
            }
            egui::Shape::Vec(shapes) => {
                for part in shapes {
                    labels(part, output);
                }
            }
            _ => {}
        }
    }

    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0., 0.), size)),
        events,
        ..Default::default()
    };
    let mut output = ctx.run_ui(input, |ui| app.show_ui(ui));
    output.textures_delta.clear();
    let mut text = vec![];
    for shape in output.shapes {
        labels(&shape.shape, &mut text);
    }
    text
}

fn click(ctx: &Context, app: &mut GuiApp, label: &str) {
    frame(ctx, app, vec![]);
    let labels = frame(ctx, app, vec![]);
    let pos = labels
        .iter()
        .find(|(text, _)| text == label)
        .or_else(|| labels.iter().find(|(text, _)| text.starts_with(label)))
        .unwrap_or_else(|| panic!("missing {label}: {labels:?}"))
        .1
        .center();
    for pressed in [true, false] {
        frame(
            ctx,
            app,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
}

#[test]
fn dashboard_counts_open_the_same_groups_without_changing_the_update_plan() {
    use super::ModuleFilter;
    for language in [Language::Russian, Language::English] {
        let t = &crate::localization::catalog(language).gui;
        for (label, filter, count) in [
            (t.stat_updates, ModuleFilter::Updates, 4),
            (t.stat_current, ModuleFilter::Current, 4),
            (t.stat_managed, ModuleFilter::Managed, 1),
            (t.stat_issues, ModuleFilter::Issues, 1),
            (t.stat_installed, ModuleFilter::Installed, 10),
        ] {
            let ctx = Context::default();
            let mut app = sample(&ctx, language, Appearance::Light);
            app.view.query = "old".into();
            click(&ctx, &mut app, label);
            assert!(app.view.tab == GuiTab::Modules, "{label}");
            assert!(app.view.filter == filter, "{label}");
            assert!(app.view.query.is_empty());
            assert_eq!(
                app.modules
                    .iter()
                    .filter(|m| app.matches_filter(m, ""))
                    .count(),
                count
            );
            assert_eq!(app.selection_totals(), (7, 8));
        }
    }
}

#[test]
fn epic_is_searchable_by_title_and_version_and_only_counts_once() {
    let ctx = Context::default();
    let mut app = sample(&ctx, Language::Russian, Appearance::Light);
    let mut m = ModuleSnapshot::new(crate::updaters::EPIC_NAME, ModuleKind::Tool, false);
    m.installed = true;
    m.status = ModuleStatus::UpdatesAvailable(1);
    m.updates.push(PackageUpdate::new(
        "Epic Games Launcher",
        "0.137.0",
        "0.139.0",
    ));
    m.notices
        .push(crate::model::ModuleNotice::EpicLauncherNative {
            current: "0.137.0".into(),
            available: Some("0.139.0".into()),
            running: true,
        });
    app.modules = vec![m];
    assert_eq!(app.selection_totals(), (1, 1));
    assert_eq!(app.update_plan(UpdateScope::All).len(), 1);
    for query in ["epic games", "epic-games-launcher", "0.139.0", "0.137.0"] {
        assert!(app.matches_filter(&app.modules[0], query));
    }
    for (language, hint) in [
        (Language::Russian, "области уведомлений"),
        (Language::English, "system tray"),
    ] {
        app.language = language;
        for size in [vec2(1110., 750.), vec2(500., 460.)] {
            frame_at_size(&ctx, &mut app, vec![], size);
            let labels = frame_at_size(&ctx, &mut app, vec![], size);
            for expected in [hint, "Epic Games Launcher", "0.139.0"] {
                assert!(
                    labels
                        .iter()
                        .any(|(label, rect)| label.contains(expected)
                            && rect.bottom() <= size.y - 14.),
                    "{expected} in {size:?}: {labels:?}"
                );
            }
        }
    }
}

#[test]
fn review_shows_hidden_packages_and_cancelling_preserves_selection() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = sample(&ctx, Language::English, Appearance::Light);
    app.config_path = Some(dir.path().join("settings.json"));
    click(&ctx, &mut app, "Modules");
    assert_eq!(app.view.tab, GuiTab::Modules);
    click(&ctx, &mut app, "Details (3)");
    click(&ctx, &mut app, "PowerShell");
    assert_eq!(app.selection_totals(), (6, 8));
    let state = super::state::load_gui_state(app.config_path.as_deref());
    assert_eq!(state.selected_updates["winget"], ["uv"]);

    click(&ctx, &mut app, "Search modules");
    let labels = frame(&ctx, &mut app, vec![egui::Event::Text("requests".into())]);
    assert!(labels.iter().any(|(s, _)| s == "requests"));
    assert!(!labels.iter().any(|(s, _)| s == "winget"));
    click(&ctx, &mut app, "Update selected");
    assert!(app.view.pending == Some(UpdateScope::Selected));
    frame(&ctx, &mut app, vec![]);
    let labels = frame(&ctx, &mut app, vec![]);
    assert!(labels.iter().any(|(s, _)| s == "winget"));
    assert!(!labels.iter().any(|(s, _)| s.starts_with("PowerShell")));
    click(&ctx, &mut app, "Cancel");
    assert!(app.view.pending.is_none());
    assert!(!app.busy());
    assert_eq!(app.selection_totals(), (6, 8));
}

#[test]
fn empty_overview_leads_to_explanation_for_missing_python() {
    let ctx = Context::default();
    let mut app = sample(&ctx, Language::English, Appearance::Light);
    app.modules = vec![ModuleSnapshot::new("pip", ModuleKind::Python, false)];
    assert!(!app.matches_filter(&app.modules[0], ""));
    app.filter.only.insert("pip".into());
    assert!(app.matches_filter(&app.modules[0], ""));
    app.filter.only.clear();
    click(&ctx, &mut app, "Show modules");
    let labels = frame(&ctx, &mut app, vec![]);
    assert!(app.view.filter == super::ModuleFilter::All);
    assert!(
        labels
            .iter()
            .any(|(s, _)| s.contains("Python 3 with pip or uv"))
    );
    assert!(!labels.iter().any(|(s, _)| s == "Update all"));
}

#[test]
fn temporary_launch_flags_do_not_change_settings_on_unrelated_clicks() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = sample(&ctx, Language::Russian, Appearance::Light);
    app.config_path = Some(dir.path().join("settings.json"));
    app.language = Language::English;
    app.auto_yes = true;
    click(&ctx, &mut app, "Settings");
    click(&ctx, &mut app, "Dark");
    let saved = super::state::load_gui_state(app.config_path.as_deref());
    assert_eq!(saved.language, Some(Language::Russian));
    assert_eq!(saved.auto_yes, Some(false));
    assert_eq!(saved.appearance, Appearance::Dark);
    assert!(app.auto_yes);
    click(&ctx, &mut app, "Confirm package manager");
    assert!(!app.auto_yes);
    click(&ctx, &mut app, "Confirm package manager");
    let saved = super::state::load_gui_state(app.config_path.as_deref());
    assert_eq!(saved.auto_yes, Some(true));
}

#[test]
fn settings_switch_language_and_theme_without_overwriting_selections() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = sample(&ctx, Language::Russian, Appearance::Light);
    app.config_path = Some(dir.path().join("settings.json"));
    click(&ctx, &mut app, "Настройки");
    click(&ctx, &mut app, "Тёмная");
    click(&ctx, &mut app, "English");
    let state = super::state::load_gui_state(app.config_path.as_deref());
    assert_eq!(state.language, Some(Language::English));
    assert_eq!(state.appearance, Appearance::Dark);
    assert_eq!(state.selected_modules, None);
    assert_eq!(app.selection_totals(), (7, 8));
}

pub(super) fn application_sample() -> Vec<ModuleSnapshot> {
    use crate::model::ModuleNotice;
    let mut winget = ModuleSnapshot::new("winget", ModuleKind::System, true);
    winget.installed = true;
    winget.status = ModuleStatus::UpToDate;
    winget.notices.push(ModuleNotice::WingetDelegated {
        applications: vec!["Git for Windows".into(), "Visual Studio Code".into()],
    });
    let mut modules = vec![winget];
    for (name, id, current, available, busy) in [
        (
            "vscode",
            "Microsoft.VisualStudioCode",
            "1.150.0",
            Some("1.151.1"),
            false,
        ),
        (
            "git-for-windows",
            "Git.Git",
            "2.56.1.1",
            Some("2.56.1.2"),
            true,
        ),
        ("vlc", "VideoLAN.VLC", "3.0.24", None, false),
        (
            "docker-desktop",
            "Docker.DockerDesktop",
            "4.102.0",
            Some("4.103.0"),
            false,
        ),
    ] {
        let mut m = ModuleSnapshot::new(name, ModuleKind::Tool, true);
        m.installed = true;
        let product = m.display_name().to_owned();
        if let Some(version) = available {
            m.updates
                .push(PackageUpdate::new(&product, current, version));
            m.status = ModuleStatus::UpdatesAvailable(1);
        } else {
            m.status = ModuleStatus::UpToDate;
        }
        m.notices.push(ModuleNotice::NativeApplication {
            product,
            winget_id: id.into(),
            current: current.into(),
            available: available.map(str::to_owned),
            busy,
        });
        modules.push(m);
    }
    modules
}

#[test]
fn applications_filter_searches_id_version_and_title_and_keeps_winget_out() {
    let ctx = Context::default();
    let mut app = sample(&ctx, Language::Russian, Appearance::Light);
    app.modules = application_sample();
    app.show_modules(super::ModuleFilter::Applications);
    assert_eq!(
        app.modules
            .iter()
            .filter(|m| app.matches_filter(m, ""))
            .count(),
        4
    );
    assert!(!app.matches_filter(&app.modules[0], ""));
    assert_eq!(app.selection_totals(), (3, 3));
    for term in ["git.git", "git for windows", "2.56.1.2"] {
        assert!(app.matches_filter(&app.modules[2], term), "{term}");
    }
    for (language, hint, title) in [
        (Language::Russian, "Закройте Git Bash", "Приложения"),
        (Language::English, "Close Git Bash", "Applications"),
    ] {
        app.language = language;
        for size in [vec2(1110., 750.), vec2(500., 460.)] {
            frame_at_size(&ctx, &mut app, vec![], size);
            let labels = frame_at_size(&ctx, &mut app, vec![], size);
            for expected in [title, "Visual Studio Code", "1.151.1"] {
                assert!(
                    labels.iter().any(|(s, _)| s.contains(expected)),
                    "{expected}"
                );
            }
            if size.x > 900. {
                assert!(labels.iter().any(|(s, _)| s.contains(hint)), "{hint}");
            }
        }
        crate::localization::with_language(language, || {
            assert!(
                app.modules[4].notices[0]
                    .installation_hint()
                    .unwrap()
                    .contains("Docker Desktop")
            );
        });
    }
}

#[test]
fn only_selected_instances_appear_in_review_with_their_own_paths() {
    let ctx = Context::default();
    let mut app = sample(&ctx, Language::English, Appearance::Dark);
    let mut m = application_sample().remove(1);
    let second_title = "Visual Studio Code (User)";
    let path_a = r"C:\Program Files\Microsoft VS Code\Code.exe";
    let path_b = r"C:\Local\Programs\Microsoft VS Code\Code.exe";
    m.updates[0].selected = false;
    m.updates[0].checked_executable = Some(path_a.into());
    let mut next = PackageUpdate::new(second_title, "1.150.0", "1.151.1");
    next.checked_executable = Some(path_b.into());
    m.updates.push(next);
    m.notices
        .push(crate::model::ModuleNotice::NativeApplication {
            product: second_title.into(),
            winget_id: "Microsoft.VisualStudioCode".into(),
            current: "1.150.0".into(),
            available: Some("1.151.1".into()),
            busy: true,
        });
    m.status = ModuleStatus::UpdatesAvailable(2);
    app.modules = vec![m];
    let plan = app.update_plan(UpdateScope::Selected);
    assert_eq!(plan[0].checked_executable(), Some(path_b));
    assert_eq!(plan[0].notices.len(), 1);
    assert!(
        plan[0].notices[0]
            .installation_hint()
            .unwrap()
            .contains(second_title)
    );
    let all = app.update_plan(UpdateScope::All);
    assert_eq!(all[0].checked_executable(), None);
    let details = all[0].detail_lines();
    assert!(details[0].contains(path_a));
    assert!(details[1].contains(path_b));
    assert_eq!(app.selection_totals(), (1, 2));
}
