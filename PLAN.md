# Verre: macOS style shell skin for Windows 11

Project plan and working instructions. Keep this file in the repo root and treat it as the source of truth. Work milestone by milestone, in order.

## 1. Goal

A lightweight native Rust application that gives Windows 11 a modern macOS look:

- Top menu bar
- Dock replacing the Windows taskbar
- Control Centre panel
- Small settings app to fine tune everything, switch the skin on and off, and enable autostart

## 2. Hard requirements

- Language: Rust (stable toolchain, edition 2021).
- Target: Windows 11 22H2 or newer, x86_64. ARM64 build as a later bonus.
- Resource budget for the shell process:
  - 0 % CPU when idle (no polling loops, event driven only)
  - under 30 MB working set
  - single binary under 5 MB
- Autostart with Windows, per user, no admin rights.
- The normal Windows taskbar must always come back when the skin is off, quits or crashes.
- No Apple assets: no Apple logo, no SF Pro or SF Symbols, no copied Apple icons or wallpapers. Use Segoe UI Variable plus own or permissively licensed icons (for example Lucide, ISC licence).

## 3. Non goals for v1

- Real global app menus (File, Edit, ...) for the active app. Stretch goal only.
- Hosting third party tray icons inside the menu bar. Stretch goal only.
- Multi monitor support beyond the primary display. Planned for a later milestone.
- Replacing the Start menu, Explorer windows or window title bar buttons.

## 4. Tech stack

| Area | Choice |
|---|---|
| Windows APIs | `windows` crate (windows-rs), Win32 and WinRT |
| Shell rendering | Direct2D + DirectWrite on DirectComposition, layered tool windows |
| Blur and corners | `DwmSetWindowAttribute` with `DWMWA_SYSTEMBACKDROP_TYPE` (Acrylic) and `DWMWA_WINDOW_CORNER_PREFERENCE` |
| Settings app | `eframe` / `egui`, runs as a separate process only while open |
| Config | `serde` + `toml` |
| Logging | `log` + small file logger, rotated, off by default except errors |
| Errors | `anyhow` in binaries, `thiserror` in libraries |

Keep dependencies minimal. Every new crate needs a reason in the PR description.

## 5. Architecture

One executable, `verre.exe`, with modes selected by command line flag:

- `verre.exe` starts the shell (menu bar, dock, Control Centre). Single instance via named mutex.
- `verre.exe --settings` opens the settings window. If the shell is not running it still works and can start it.
- `verre.exe --restore` restores the Windows taskbar and exits. Emergency fallback.

The settings app runs in its own process so the egui and GPU memory are freed when the window closes. The idle shell never loads egui.

### Cargo workspace

```
verre/
  Cargo.toml              workspace
  crates/
    verre-core/           config, paths, IPC messages, autostart, shared types
    verre-render/         Direct2D/DirectComposition helpers, text, icons, animation
    verre-shell/          menu bar, dock, Control Centre, taskbar control, window tracking
    verre-settings/       egui settings app
    verre/                binary, argument parsing, mode dispatch
  assets/                 own icons (SVG source + generated PNG/ICO)
  docs/
  .github/workflows/
  PLAN.md
  README.md
  CHANGELOG.md
```

### Shell internals

- One UI thread with a standard Win32 message loop. Everything reacts to messages and callbacks.
- Hidden message only window (fixed class name `VerreShellMsg`) receives IPC and system notifications.
- Modules in `verre-shell`:
  - `window_tracker`: `SetWinEventHook` for create, destroy, show, hide, foreground, name change, minimize. Keeps a list of "real" app windows: visible, no owner, not a tool window, not cloaked (`DWMWA_CLOAKED`).
  - `taskbar`: hides and restores `Shell_TrayWnd` and `Shell_SecondaryTrayWnd`.
  - `menubar`, `dock`, `control_center`: one window each.
  - `system`: audio, network, battery, radios, media, theme. Each exposes change callbacks.
  - `hotkeys`: `RegisterHotKey` for configurable shortcuts.
- Timers only where unavoidable: the clock fires once at the next minute boundary, then every minute. Animations run a frame timer only while an animation is active.

### IPC

- Settings writes `config.toml`, then posts a registered window message (`RegisterWindowMessageW("Verre.ConfigChanged")`) to the shell message window.
- Shell reloads config and applies changes live without restart.
- Additional messages: `Verre.Enable`, `Verre.Disable`, `Verre.Quit`.

### Config

- Location: `%APPDATA%\Verre\config.toml`. Logs in `%LOCALAPPDATA%\Verre\logs`.
- Versioned (`version = 1`) with defaults for every key, so a missing or broken file never prevents startup. Broken file is renamed to `config.toml.bak` and defaults are used.
- Main sections: `[general]`, `[menubar]`, `[dock]`, `[control_center]`, `[appearance]`, `[hotkeys]`.

## 6. Features in detail

### 6.1 Menu bar (top)

- Registered as an AppBar via `SHAppBarMessage` (`ABM_NEW`, `ABM_QUERYPOS`, `ABM_SETPOS`) so maximised windows stay below it. Unregister with `ABM_REMOVE` on exit.
- Height configurable (default 28 px at 100 % scale). Per monitor DPI aware v2.
- Left side:
  - Own logo button opening a system menu: About this PC, Settings (Verre), Sleep, Restart, Shut down, Lock, Log out. Restart and shut down ask for confirmation.
  - Name of the foreground app, taken from the exe version info (`FileDescription`), fallback to exe name.
- Right side:
  - Status items: Wi-Fi, battery (only if present), volume, Control Centre button, date and time. Each item can be toggled in settings.
  - Clock format configurable (24 h default, show weekday, show date).
- Background: Acrylic blur with tint, follows light and dark theme. Option for fully transparent.
- Click on clock opens the Windows notification centre (simulate `Win+N`).

### 6.2 Dock (bottom)

- Centered, rounded, Acrylic background. Position bottom (v1), left and right later.
- Items:
  - Pinned apps from config (path to `.exe` or `.lnk`, optional args).
  - Running apps not pinned, after a separator.
  - Fixed button that opens the Start menu.
- Running indicator dot under each running app. Multiple windows of the same app grouped by process path.
- Icons via `IShellItemImageFactory`, cached in memory by path and size.
- Interactions:
  - Left click: launch if not running, activate if in background, minimise if already foreground (configurable).
  - Right click: context menu with window list, Open, Keep in dock / Remove from dock, Quit (sends `WM_CLOSE` to all windows of that app).
  - Drag to reorder pinned items, drag out to remove. Persist to config.
- Magnification on hover (configurable on/off and strength), smooth animation, no redraws when idle.
- Auto hide option with reveal on bottom edge hover.
- Reserves screen space when not auto hidden (AppBar on the bottom edge), so maximised windows do not go under the dock.

### 6.3 Hiding the Windows taskbar

- On enable: store current taskbar state, set it to auto hide with `ABM_SETSTATE`, then hide the taskbar windows.
- Listen for the `TaskbarCreated` registered message (Explorer restart) and hide again.
- On disable, quit, panic or crash: restore exactly the stored state.
- Crash safety:
  - Panic hook restores the taskbar before abort.
  - `SetUnhandledExceptionFilter` restores the taskbar on native crashes.
  - Stored original state in config, so `--restore` works even after a hard kill.
  - On next start, if a previous unclean exit is detected, restore first, then re-enable.

### 6.4 Control Centre

Panel dropping down from the menu bar button, rounded tiles, Acrylic background. Closes on focus loss or `Esc`. Hotkey configurable (default `Win+Alt+C`, check for conflicts).

| Tile | API |
|---|---|
| Wi-Fi on/off + network name | `Windows.Devices.Radios`, `Windows.Networking.Connectivity` |
| Bluetooth on/off | `Windows.Devices.Radios` |
| Focus / Do Not Disturb | No public API. v1 opens the Windows notification settings. Investigate later. |
| Dark mode toggle | Registry `AppsUseLightTheme` and `SystemUsesLightTheme`, then broadcast `WM_SETTINGCHANGE` with `ImmersiveColorSet` |
| Volume slider + mute | Core Audio `IAudioEndpointVolume` with change callback |
| Output device picker | `IMMDeviceEnumerator` (switching default device uses undocumented `IPolicyConfig`, keep behind a flag) |
| Brightness slider | Laptop panel via WMI `WmiMonitorBrightnessMethods`; external monitors via DDC/CI (`dxva2`). Hide tile if neither works. |
| Now playing | `GlobalSystemMediaTransportControlsSessionManager`: title, artist, play/pause, next, previous |
| Battery | `GetSystemPowerStatus` + power notifications |

Every tile can be hidden in settings.

### 6.5 Appearance

- Theme: follow system, light, dark.
- Accent colour: follow Windows accent or custom.
- Blur strength / tint opacity, corner radius, font size scale.
- Smooth fade and slide animations, can be reduced, and respects the Windows "Animation effects" setting.

### 6.6 Settings app

Window with sidebar sections:

- **General**
  - Skin enabled (master switch, applies instantly)
  - Start with Windows (checkbox)
  - Restore Windows taskbar now (button)
  - Open config folder, open log folder
- **Menu bar**: on/off, height, items shown, clock format, transparency
- **Dock**: on/off, icon size, magnification on/off and strength, auto hide, click behaviour, pinned app list with add/remove/reorder
- **Control Centre**: on/off, tiles shown, hotkey
- **Appearance**: theme, accent, blur, corner radius, animations
- **About**: version, links, licence

Changes apply live via IPC. A system tray icon (owned by the shell) offers: Settings, Enable/Disable skin, Restore taskbar, Quit.

### 6.7 Autostart

- Write `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Verre` = `"<path>\verre.exe"`.
- Respect `HKCU\...\Explorer\StartupApproved\Run` so a disable from Task Manager shows correctly in settings.
- Checkbox state is read from the registry, not only from config.

## 7. Performance rules

- No `loop { sleep }` and no polling timers. Use callbacks, window messages and WinEvent hooks.
- Redraw only invalidated windows. Cache text layouts and icon bitmaps.
- Release builds: `lto = true`, `codegen-units = 1`, `strip = true`, `opt-level = 3`. Measure size against `opt-level = "s"` once and keep the better trade off.
- Add `docs/perf.md` with measured idle CPU, working set and binary size per milestone.

## 8. Code conventions

- `cargo fmt` and `cargo clippy -- -D warnings` must pass.
- All `unsafe` limited to small wrapper functions in `verre-render` and `verre-shell::sys`. Each with a one line `// SAFETY:` comment.
- Comments in English, minimal, only on genuinely complex code, one line each.
- No leftover debug prints, no `TODO: implement`, no docstrings on self explanatory functions, no over abstraction.
- Repo docs in English.
- Do not use em or en dashes in docs or commit messages.

## 9. CI and releases

- GitHub Actions on `windows-latest`:
  - `ci.yml` on push and PR: fmt check, clippy, tests, release build.
  - `release.yml` on push to main: when the workspace version has no release yet, build and publish `v<version>` with the installer, a zip and `verre.exe`. Bump the version to release.
- Installer: Inno Setup (chosen in M8; per user, no admin, easy custom uninstall step). Portable zip always available.
- Conventional commits (`feat:`, `fix:`, `chore:`). One PR per milestone or sub milestone. Update `CHANGELOG.md` per PR.

## 10. Milestones

Each milestone ends with a working build, updated docs and the acceptance checks done.

### M0: Skeleton
- Workspace, crates, CI, README, CHANGELOG, licence (MIT or Apache 2.0, decide here).
- Argument parsing for `--settings` and `--restore`, single instance mutex, logging, config load/save with defaults.
- **Done when:** CI green, `verre.exe` starts and exits cleanly, config file created.

### M1: Settings app + tray + autostart
- egui settings window with all sections as placeholders, General section fully working.
- Shell tray icon with menu.
- Autostart checkbox working incl. StartupApproved.
- IPC config changed message.
- **Done when:** autostart survives reboot, toggling in settings reaches the shell.

### M2: Menu bar
- AppBar registration, Acrylic background, DPI handling.
- Logo menu with power actions, foreground app name, clock.
- Wi-Fi, battery and volume status items.
- **Done when:** maximised windows stay below the bar, app name updates instantly on focus change, idle CPU 0 %.

### M3: Taskbar hiding + crash safety
- Hide and restore logic, Explorer restart handling, panic and crash restore, `--restore`.
- **Done when:** killing the process in Task Manager and restarting Explorer never leaves the user without a taskbar after `--restore` or next start.

### M4: Dock
- Pinned and running apps, icons, indicators, click behaviour, context menu.
- Magnification, auto hide, drag to reorder.
- Dock section in settings.
- **Done when:** dock fully replaces daily taskbar use for launching and switching apps.

### M5: Control Centre
- Panel, all tiles from 6.4, hotkey, tile visibility settings.
- **Done when:** every tile reflects external changes (for example volume changed by keyboard keys) within a moment.

### M6: Appearance and polish
- Theme, accent, blur, radius, animation settings. Reduced motion.
- Visual review in light and dark, 100 %, 125 %, 150 % and 200 % scaling.
- Done: light and dark plus accent reviewed in CI at 100 %. Other scale factors need a sign out to apply, so they are not covered by CI; all drawing is in DIPs scaled by the monitor DPI. Real blur is left out: DWM backdrops do not apply to per pixel alpha layered windows.

### M7: Multi monitor
- Menu bar on every display (option), dock on primary or follows mouse (option).
- Handle display add/remove and DPI change.
- Done: the dock follows the display of the app in front instead of the mouse, so it stays event driven without a global mouse hook. CI runners have a single display, so CI covers the options and the single display path only.

### M8: Packaging
- Installer, uninstaller restores taskbar and removes autostart entry. Code signing optional.
- Done with Inno Setup. Code signing left out until there is a certificate.

### M9: Desktop widgets (pulled forward, built after M5)
- Glass tiles on the desktop below the menu bar, under every window and click through, in the macOS 27 dark widget style.
- Calendar: month grid in the user's locale and first day of week, today highlighted, redraws at midnight.
- Weather: city, temperature, condition, daily high and low from Open-Meteo (no API key). Fetching and drawing run in a short lived `verre --widgets` helper that hands back the pixels, so the shell never loads the HTTP stack or text rendering for them. Refresh every 30 minutes, retry after 5 minutes or on network change.
- Settings section: on/off per widget, city lookup through Open-Meteo geocoding, Fahrenheit.
- **Done when:** both widgets show in CI, survive show desktop, and the shell stays within budget.

### Stretch goals
- Global app menu via UI Automation for apps that expose a menu bar.
- Tray icon hosting.
- Spotlight style launcher (`Alt+Space`) using Windows Search.
- Mission Control style window overview.
- ARM64 build.

## 11. Manual test checklist (run per release)

- Fresh install, first start, default config.
- Enable, disable, enable again. Taskbar always correct.
- Kill process in Task Manager, then start again.
- Restart Explorer while running.
- Sleep and resume, lock and unlock.
- Change display scaling and resolution while running.
- Switch Windows light/dark from Windows settings and from Control Centre.
- Autostart on, reboot, check. Autostart off, reboot, check.
- Idle 10 minutes: CPU 0 %, memory stable.

## 12. Risks and open questions

- Windows updates can change taskbar internals. Keep taskbar code isolated and well logged.
- Acrylic backdrop on custom windows varies between Windows builds. Provide a solid colour fallback.
- Focus / Do Not Disturb has no public API.
- Default audio device switching relies on an undocumented interface.
- Antivirus may flag window hooks. Code signing helps, consider in M8.

## 13. How Claude should work on this repo

1. Read this plan and the current `CHANGELOG.md` before starting.
2. Work only on the next unfinished milestone unless told otherwise.
3. Before coding, state briefly which files will change.
4. Keep PRs small and focused, CI must pass.
5. After finishing, tick the milestone in the status table below and update `docs/perf.md`.
6. Briefly explain what changed in each function without pasting code into the chat.

## 14. Status

| Milestone | Status |
|---|---|
| M0 Skeleton | done |
| M1 Settings + tray + autostart | done |
| M2 Menu bar | done |
| M3 Taskbar hiding + crash safety | done |
| M4 Dock | done |
| M5 Control Centre | done |
| M6 Appearance and polish | done |
| M7 Multi monitor | done |
| M8 Packaging | done |
| M9 Desktop widgets | done |
