# UpdateAllModules

[Русская версия](docs/ru/README.md)

A cross-platform Rust utility for checking and installing updates for system package managers, Python packages, development tools, and extensions for VS Code-compatible editors. The application version is determined by the `package.version` value in `Cargo.toml`.

Open `update_all_modules.exe` without arguments for the desktop app. To check Python packages and uv from PowerShell without installing anything, run

```powershell
.\update_all_modules.exe --check --only pip --only uv --verbose
```

**CLI commands that select modules without `--check` can install updates.** The `--yes` flag controls package manager prompts.

![Update overview with sample data](docs/images/overview-en.png)

[Package selection in dark mode](docs/images/modules-en.png) · Screenshots use example data.

## Features

- Checks and updates system package managers.
- Integrates with Windows Update through the built-in COM API.
- Checks Python packages with `pip` and an optional `uv pip` fallback. Checks the active `uv` executable separately.
- Checks and updates `npm` and `pnpm` themselves, as well as globally installed packages managed by them.
- Checks Node.js against the official release index and updates it according to the installation method (`nvm`, `fnm`, `winget`, Homebrew, or the official MSI).
- Updates the new Epic Games Launcher on Windows x64 with Epic’s signed installer and blocks a switch to Legacy.
- Checks published versions and updates extensions for VS Code, VS Code Insiders, VSCodium, Cursor, Windsurf, and Positron.
- Checks and updates extensions across all local VS Code and VS Code Insiders profiles.
- Updates VS Code through Microsoft on Windows x64. System package managers remain available for other editors.
- Supports Rust toolchain updates and Rustup self-updates as separate selections.
- Supports `msys2` through `pacman` on Windows.
- Applies package-level selections where the updater supports targeted upgrades; `pacman`, MSYS2, `apk`, `xbps`, and `emerge` clearly use full-system updates without misleading package checkboxes.
- Provides tabular CLI output.
- Scans modules in parallel.
- Updates independent modules in parallel with a limited number of worker threads.
- Streams update logs in the CLI when `--verbose` is enabled, including the module and stage.
- Runs scans and updates in the background in the GUI.
- Groups logs by module in a dedicated GUI tab.
- Displays each module's update stage directly in the GUI (`queued`, `running`, `completed`, `error`).
- Uses English by default and includes Russian translations; the language catalog is designed to accommodate additional translations.

## Supported Tools

### Windows

- `epic-games-launcher` for the new per-user launcher on Windows x64
- `--only apps` groups this module with `git-for-windows`, `vscode`, `visual-studio`, `telegram-desktop`, `vlc`, `wireshark`, `bruno`, `bitwarden`, `wsl` and `docker-desktop`
- `windows-update` (Windows Update)
- `winget`
- `choco`
- `msys2` through a `pacman` executable available in `PATH`

### Linux

- `apt`
- `apt-get`
- `dnf`
- `yum`
- `zypper`
- `pacman`
- `apk`
- `xbps`
- `emerge`
- `flatpak`
- `snap`
- `pkcon` (PackageKit)

### macOS

- `brew`

### Cross-platform Tools

- `rustup`
- `node` (official release index; updates through the original manager or the official MSI)
- `npm` (self-update and global packages)
- `pnpm` (`self-update` and global packages)
- `vscode-extensions` (`code`)
- `vscode-insiders-extensions` (`code-insiders`)
- `vscodium-extensions` (`codium`)
- `cursor-extensions` (`cursor`)
- `windsurf-extensions` (`windsurf`)
- `positron-extensions` (`positron`)
- `pip` through `python -m pip`
- `uv` through its standalone installer or original package manager

Installed extensions are listed through the corresponding editor's CLI. For VS Code and VS Code Insiders, the application detects local profiles, scans each profile separately with `--profile`, and installs the selected update back into the source profile. The same extension in different profiles is displayed and selected independently.

Published versions are queried from Visual Studio Marketplace for VS Code and VS Code Insiders, and from Open VSX for the other compatible editors. Marketplace requests are batched; when a pre-release version is listed first, the application makes a targeted version-history request. It selects a stable version for the current platform without falling back to an outdated universal build.

Checking extensions requires HTTPS access to the corresponding registry. Extensions missing from the selected registry are skipped. To update an editor itself, the system package manager through which it was installed must be enabled.

## Python and uv

### Python packages

The `pip` module looks for a working Python 3 interpreter. It checks each `python` candidate on `PATH`, then `python3` and `py -3`. It tests the interpreter with an isolated script. A [Windows Store shortcut](https://learn.microsoft.com/en-us/windows/dev-environment/python#why-does-running-pythonexe-open-the-microsoft-store) that returns 9009 is skipped. A working Store installation is eligible. If needed, `uv python find` looks for an existing local installation offline. This step does not download Python.

The first working interpreter determines the environment. Activate a virtual environment before starting the application to target it. The app runs `python -m pip` and can use `uv pip --python <path>` against the same interpreter if pip fails. The uv fallback keeps [PEP 668 protections](https://peps.python.org/pep-0668/) enabled. A missing runtime or missing pip without a usable fallback is shown as unavailable. If the interpreter path changes after the scan, run a new check before installing.

### The uv executable

The `uv` module checks the active executable. [Astral documents separate upgrade methods](https://docs.astral.sh/uv/getting-started/installation/#upgrading-uv) for standalone and managed installations.

| Active installation | What the application does |
| --- | --- |
| Standalone | Checks with `uv self update --dry-run`. Installation runs `uv self update` on the checked executable with `UV_NO_MODIFY_PATH=1` to preserve the shell's search path. |
| WinGet | A regular scan shows the package once under `winget`. A targeted `--only uv` scan uses [`winget list`](https://learn.microsoft.com/en-us/windows/package-manager/winget/list) for `astral-sh.uv`. Installation targets that exact ID. `--skip-system` disables this route. |
| Homebrew, Scoop, pipx or Chocolatey | Recognized paths show which manager owns the executable. Use that manager to upgrade it. |
| Unknown installation with self-update disabled | Shows a hint to use the original manager. Other failures, including network errors, remain visible. |

If there are multiple copies, `Get-Command uv -All` in PowerShell shows the search order. The updater does not switch to a different copy to make self-update work.

## Windows application updates from publishers

The `apps` group includes 11 Windows x64 modules, including Epic Games Launcher. Open **Modules → Status → Applications** in the GUI to see installed apps. Search by name, version or WinGet ID. Filters affect visibility. Review the full plan before confirming an installation.

Check applications and WinGet together without installing anything.

```powershell
.\update_all_modules.exe --check --only apps --only winget --verbose --language en
```

The first command below checks two applications. The second installs their available updates. Exit both applications before running it.

```powershell
.\update_all_modules.exe --check --only vscode --only telegram-desktop
.\update_all_modules.exe --only vscode --only telegram-desktop --yes --verbose
```

| Module | Update method |
| --- | --- |
| `docker-desktop` | [Docker Desktop CLI](https://docs.docker.com/reference/cli/docker/desktop/update/) uses `--check-only` for scans and `--quiet` to install. Desktop must already be running. Installation stops if the local engine has running containers or their status is unknown. Desktop may restart. |
| `wsl` | [WSL](https://learn.microsoft.com/en-us/windows/wsl/basic-commands#update-wsl) uses `wsl --update --web-download` for stable Microsoft releases. Exit running distributions and their clients first. The module never requests `--shutdown` or changes packages inside a distribution. |
| `visual-studio` | [Visual Studio Installer](https://learn.microsoft.com/en-us/visualstudio/install/command-line-parameter-examples) targets one instance with `update --installPath`. Supports Community, Professional, Enterprise and Build Tools on the 2022 Release and 2026 Stable channels. Preview, LTSC and private channels are skipped. |
| `git-for-windows` | The [official Git installer](https://gitforwindows.org/silent-or-unattended-installation) follows the published Windows build number. Finish Git commands and close Git Bash and Git GUI first. |
| `vscode` | [Stable VS Code](https://code.visualstudio.com/docs/setup/windows) uses the matching Microsoft user or system installer. Extensions remain in `vscode-extensions`. |
| `telegram-desktop` | The [Telegram Desktop installer](https://desktop.telegram.org/) updates the stable per-user version. Exit Telegram from the system tray first. |
| `vlc` | [VideoLAN](https://www.videolan.org/vlc/download-windows.html) supplies the Windows x64 release for EXE installations. Close VLC first. MSI installations and systems with a second x86 copy are skipped. |
| `wireshark` | The [Wireshark feed](https://www.wireshark.org/download.html) preserves the installed x64 EXE branch, such as 4.6 or 5.0. Save captures and close related utilities first. [Silent setup](https://github.com/wireshark/wireshark/blob/master/packaging/nsis/wireshark.nsi) skips the Npcap and USBPcap drivers. |
| `bruno` | [Bruno’s stable channel](https://docs.usebruno.com/get-started/bruno-basics/download) for the all-users EXE installation. Enterprise MSI and nightly editions are skipped. |
| `bitwarden` | The [Bitwarden Desktop feed](https://artifacts.bitwarden.com/desktop/latest.yml) for the standard all-users EXE installation. The signed bootstrapper and x64 archive are verified separately. The check never reads the vault or the user profile. |
| `epic-games-launcher` | The new per-user launcher stays on its current branch. See the next section. |

**Duplicate detection.** Once all selected checks finish, the app removes WinGet offers for a verified installation with the same exact ID and installed version. Equivalent versions like `7.6` and `7.6.0` match. This also suppresses stale offers when the publisher considers the installation up to date. The WinGet card lists applications handled by their own modules. Other editions and versions remain available. Self-updates for rustup and Node.js also require matching standard installation paths. A conflicting Node.js LTS offer stays with WinGet. The Node.js runtime bundled with Codex is managed by Codex.

**WinGet fallback.** With `--only winget`, `--skip-tools`, an unsupported installation or an unsuccessful native check, the WinGet offer remains available. Epic’s Legacy switch is always blocked. Clearing the checkbox removes an app from the selected plan. A failed installation never triggers an automatic second attempt through WinGet.

**Installation requirements.** Discovery uses standard paths and checks the publisher, architecture and installation type. Visual Studio paths come from `vswhere`. The app downloads executables only during an installation. The new installer modules verify SHA-256 and Authenticode. Bruno and Bitwarden wait for full release availability. If an app opens or its path or version changes during a download, the module stops before replacing files. Each module checks the installed version after setup. Machine-wide updates may require administrator privileges.

![Applications filter and preparation instructions using sample data](docs/images/applications-en.png)

## Epic Games Launcher and WinGet

The `epic-games-launcher` module updates the [new Epic Games Launcher](https://launcher.epicgames.com/) on Windows x64. It checks the per-user installation in `%LOCALAPPDATA%\Epic Games\Launcher`, its HKCU uninstall entry and the Epic Games signature. The version check only needs response headers from Epic’s official server. The module list shows the installed version.

Run this PowerShell command to check without installing.

```powershell
.\update_all_modules.exe --check --only epic-games-launcher --language en
```

To install an available update automatically, exit the launcher from the system tray and run the command below. In the GUI, select **Epic Games Launcher** and choose **Update selected**.

```powershell
.\update_all_modules.exe --only epic-games-launcher --yes --verbose --language en
```

- Updating runs when you invoke the command or confirm an installation plan in the GUI. The app creates no background service or scheduled task.
- The app downloads a newer Windows release from the EGLv2 channel and checks the Epic Games digital signature, product and version. A build identifier change alone never triggers reinstallation.
- Epic’s own `EpicGamesLauncherSetup.exe` runs with `--update --skip-autolaunch`. Automatic confirmation adds `--silent`. The app then verifies the installed launcher’s signature and version. It leaves running launchers alone and skips stale installations if the version changes during the download.
- [WinGet can offer Legacy for a newer launcher](https://github.com/microsoft/winget-pkgs/issues/470786). A combined check blocks this switch and removes duplicate entries. When using `--only winget` or `--skip-tools`, or if the Epic check fails, the app shows [manual instructions](https://www.epicgames.com/help/c-32735058/a12304262?lang=en-US) for **Settings → About → Check now**. WinGet can still update Epic Online Services and existing Legacy installations.

![Updating the launcher through Epic Games with sample data](docs/images/epic-en.png)

## Operating Modes

The application uses a single binary and selects its operating mode based on command-line arguments:

- With no arguments, the GUI starts.
- When arguments are provided, the CLI starts.
- The `--gui` flag explicitly opens the graphical interface.

## CLI

### Examples

```powershell
cargo run -- --help
cargo run -- --check
cargo run -- --check --skip-system
cargo run -- --check --only pip --only uv --verbose
cargo run -- --check --only vscode-extensions
cargo run -- --check --only node --only npm --only pnpm
cargo run -- --language ru --check
cargo run -- --yes --verbose
cargo run -- --gui
```

Available flags:

- `-h, --help` - show built-in help, examples, and module names.
- `-V, --version` - show the application version.
- `-c, --check` - only check for available updates.
- `-y, --yes` - confirm package manager prompts where supported.
- `--gui` - explicitly open the GUI.
- `--language <en|ru>` - choose the CLI language or override the saved GUI language for this launch.
- `-v, --verbose` - include installed and available versions and stream installation logs.
- `--skip-system` - skip system package managers.
- `--skip-pip` - skip Python package tools (`pip` and `uv`).
- `--skip-tools` - skip development tools and the `apps` group.
- `--only-tools` - include only development tools and the `apps` group.
- `--only <NAME>` selects a module or the `apps` group. Repeat the flag to combine them.

CLI behavior:

- In update mode, status output remains compact by default.
- With `--verbose`, external command logs are streamed in the format `[module] message`.
- Module errors are always displayed, even without `--verbose`.
- The `-y, --yes` flag enables non-interactive mode where supported by the package manager.
- Unknown `--only` values are rejected before scanning starts, and the valid module names are displayed.

## Execution order

Checks run in parallel. During installation, system managers, MSYS2, Python, uv, Node.js, npm, pnpm, Windows applications and the Windows VS Code extension updater share a sequential queue. This prevents a manager from replacing an executable while a dependent command is running. Independent tools use a limited pool of workers. The final CLI table follows the registry order.

## GUI

1. **Overview** shows scan progress, installed modules, available updates and errors. Modules managed by another package manager have a separate status. Click a count to see the matching modules or the ring to see every installed module.
2. **Modules** supports search by module, package or version (`Ctrl+F` or `Cmd+F`). A search under **Default** temporarily includes hidden matches. Explicit filters still limit the results. The selection menu affects visible modules. Filtering leaves the installation plan intact. Full-system transactions carry an explicit warning. Windows Update items are listed for manual installation.
3. **Update selected** previews every selected package, including hidden results. **Update all** previews all automatic updates without changing the saved selection. Both actions require confirmation in the app, even with `--yes`. For Python, uv, rustup, Node.js and Windows application updates the preview includes the checked executable path.
4. **Cancel** stops queued work and requests termination of active child processes. Downloads stop after the current read. Once a native application update or the official Node.js MSI has started, the app waits for it to finish. Already installed updates stay installed. The app scans again after an update.
5. **Logs** groups messages by module. Search within the log, expand beyond the latest 200 matches per module, or copy the complete JSON to the clipboard.
6. **Settings** saves language, light/dark/system appearance, visibility, package selection and automatic confirmation in `update-all-modules/gui_state.json` under the system configuration directory. Launch flags `--language` and `--yes` apply to the current session.

On Windows, the privilege elevation button restarts the application through the system UAC prompt. On Linux, it requires `pkexec` and an active PolicyKit agent. If no elevation mechanism is available or the request is rejected, the current window remains open and the reason is shown in the status and logs. Privilege-elevation support files are accepted only as one-time regular files in the expected format located directly in the system temporary directory.

## Build and Run

### Build

```powershell
cargo build --release --locked
```

### Start the GUI by Default

```powershell
cargo run
```

### Start the CLI

```powershell
cargo run -- --check
```

### Updating project dependencies

The application uses the versions recorded in `Cargo.lock`. Run these commands in the repository root. `cargo update` resolves compatible versions. For a breaking release, adjust the requirement in `Cargo.toml` and test all target platforms.

```powershell
cargo update
cargo test --locked --all-targets
cargo build --release --locked
```

Optional Windows x64 tests download application and Node.js installers to temporary directories, verify signatures and checksums, and remove the downloads without executing them. The full set uses approximately 1 GB of network traffic.

```powershell
cargo test --locked --bin update_all_modules live_signed_download -- --ignored --nocapture
```

### Linux screen reader support

The AT-SPI bridge uses zbus 6, which incorporates [zvariant](https://rustsec.org/advisories/RUSTSEC-2026-0370.html), [zbus_names](https://rustsec.org/advisories/RUSTSEC-2026-0371.html) and [zvariant_derive](https://rustsec.org/advisories/RUSTSEC-2026-0372.html). Until [AccessKit ships the migration](https://github.com/AccessKit/accesskit/issues/881), Cargo pins the [two Linux adapter crates](https://github.com/intergrado/accesskit/tree/562c67db4d5458aaa33d6169e706507e7814350e) and [upstream AT-SPI](https://github.com/odilia-app/atspi/tree/b2204b720ce69fb1ee826fe803f95d9e1304531e) to Git revisions. The initial fetch requires GitHub access. The shared AccessKit types and other platform adapters still come from crates.io.

Once compatible releases are available, remove both patch sections in `Cargo.toml`, refresh `Cargo.lock` and rerun the audit and Linux checks. CI uses Xvfb, a private D-Bus session and a software renderer to open Settings via AT-SPI. With the Linux test packages listed in `.github/workflows/ci.yml`, run `/usr/bin/python3 tests/linux_atspi.py target/release/update_all_modules` after a release build.

### Developer Documentation

Generate local documentation without dependency documentation:

```powershell
cargo doc --no-deps --open
```

The project enables the `missing_docs` and `rustdoc::all` checks; broken intra-doc links are denied in `Cargo.toml`.

### Rust Code Quality

Install the formatting and static analysis components:

```powershell
rustup component add rustfmt clippy
cargo install cargo-audit --locked
```

Run the checks used before publishing changes:

```powershell
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
cargo doc --no-deps --locked
cargo audit --deny unmaintained
```

To apply formatting instead of only checking it:

```powershell
cargo fmt --all
```

## CI/CD

The repository includes GitHub Actions workflows:

- The CI workflow runs on demand via `workflow_dispatch` and includes tests and builds for Windows, Linux and macOS.
- Release: pushing a tag matching `v*` automatically builds artifacts for Windows, Linux, and macOS and publishes them to GitHub Releases.

Publish a release for the current version from `Cargo.toml`:

```powershell
$version = (cargo metadata --no-deps --format-version 1 | ConvertFrom-Json).packages[0].version
git tag "v$version"
git push origin "v$version"
```

The compiled binary archives for the supported platforms will then appear in GitHub Releases.

## Technical Details

- Language: Rust, edition 2024.
- CLI: `clap`.
- GUI: `egui`, `eframe`.
- CLI table: `comfy-table`.
- Errors: `anyhow` for application-level errors and a locally implemented typed `UpdaterError` for updater failures; `thiserror` is not a direct dependency.
- `serde` and `serde_json` parse JSON. `quick-xml` reads XML.
- HTTP and TLS: `reqwest` with `rustls`.
- Configuration paths: `dirs`.
- Version parsing: `semver`.
- Windows encodings: `encoding_rs`.
- Windows APIs: `windows-sys`; administrator privilege check: `is_elevated`.
- Build metadata and Windows resources: `vergen-gitcl`, `winresource`.

## Implementation Details

- The `windows-update` module is available only on Windows when `powershell` or `pwsh` is installed. It is treated as a system module and requires elevated privileges.
- The `windows-update` check uses no external PowerShell modules: the COM API `Microsoft.Update.Session` queries uninstalled, visible updates of type `Software` (`IsInstalled=0 and IsHidden=0 and Type='Software'`). Their titles are passed to the application as JSON and displayed as available updates.
- Windows updates are listed for manual installation and excluded from the GUI installation plan. A CLI installation attempt prints instructions for Windows Update.
- The MSYS2 check downloads current pacman sync databases into a temporary database with a copy of the installed-package database. The live databases are unchanged, avoiding a partial-upgrade state while detecting new core and package updates. Network and database errors are reported rather than treated as no updates. Explicit updates run the full `pacman -Syu` transaction, then repeat it in a fresh process to finish non-core updates after a core upgrade.
- `winget` and `choco` use specialized output parsing when checking for updates; entries without an actual version increase are discarded. For `winget`, the application also checks whether the available version is already installed under a different package identifier. A successful command is considered sufficient confirmation because some installers, including Unity, retain the old version entry during an immediate follow-up check.
- Homebrew uses the machine-readable `brew outdated --json=v2` output with typed parsing of formulae and casks.
- For `npm` and `pnpm`, the versions of the CLI tools and globally installed packages are compared separately. `npm` is updated by globally installing the latest version, while `pnpm` uses `pnpm self-update <version>`.
- A missing global `npm` directory is treated as an empty global installation rather than a check failure. The npm 12 response containing a version in a single-element JSON array is also supported.
- The latest Node.js version is queried from the official `https://nodejs.org/dist/index.json`.
- Requests to Node.js, Visual Studio Marketplace, and Open VSX share an HTTP client with a 10-second connection timeout and a 120-second overall request timeout.
- The Node.js installation method is detected from available managers, the `node` path, and the Windows MSI registry entry. Supported methods are `nvm`, `fnm`, `winget`, Homebrew, and the official MSI. On Unix, `nvm` is loaded from `nvm.sh` in a Bash subprocess and the updated version becomes the default alias. For MSI installations, the required installer is downloaded from `nodejs.org` and launched through `msiexec /passive /norestart`.
- Before starting the official MSI, the app compares its SHA-256 checksum with `SHASUMS256.txt` for the same release on `nodejs.org` and verifies the OpenJS Foundation signature. Each installer uses its own temporary directory. The GUI and `--verbose` logs show download progress.
- Package-level selection is passed to targeted package-manager commands. Updaters that perform a full system transaction (`pacman`, MSYS2, `apk`, `xbps`, and `emerge`) show a whole-system notice instead of per-package checkboxes.
- Extension versions for VS Code and VS Code Insiders are queried in batches from Visual Studio Marketplace, taking the platform and stable channel into account; Open VSX is used for the other supported editors.
- Each selected editor extension is updated independently. If an individual extension is unavailable in the registry, the remaining extensions are still updated, and the final error lists the affected extensions.
- VS Code profiles are detected from local user data. Extensions are checked and installed separately for each existing profile.
- On Windows, non-UTF-8 output from external utilities can be decoded using `WINDOWS-1251`, `CP866`, with lossy UTF-8 as a fallback.
- The module order in the final table and update results remains the same as in the updater registry, even when the tasks themselves run in parallel.

## Implementation Status

The project builds and runs. The basic CLI and GUI scenarios work, and updates are implemented through adapters for each tool.

Current limitations:

- Update checks for `pacman`, `apk`, `xbps`, and `emerge` rely on heuristic text parsing because a stable machine-readable format is not available across all supported versions. `dnf`, `yum`, `zypper`, and `snap` use dedicated text parsers.
- For `msys2`, checks require its own `bash.exe`, discovered through `MSYS2_ROOT`, common installation directories (`C:\msys64`, `C:\tools\msys64`), or beside `pacman` in `PATH`. Updates retain a direct `pacman` fallback from `PATH`.
- Checking published extension versions depends on the availability of Visual Studio Marketplace or Open VSX; extensions from private and alternative registries are not matched automatically.
- If the Node.js installation method cannot be detected, the automatic update is canceled with a recommendation to use the original package manager or the official installer. Updating a system-wide MSI installation on Windows may require administrator privileges.

## License

MIT. See the `LICENSE` file.
