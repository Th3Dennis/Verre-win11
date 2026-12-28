<h1 align="center">Verre</h1>

<p align="center">
  A light, native shell skin that gives Windows 11 a macOS style menu bar, dock, Control Centre and desktop widgets.
</p>

<p align="center">
  <a href="https://github.com/Th3Dennis/Verre-win11/releases/latest"><b>Download</b></a> ·
  <a href="#features">Features</a> ·
  <a href="#settings">Settings</a> ·
  <a href="#build-from-source">Build</a> ·
  <a href="CHANGELOG.md">Changelog</a>
</p>

![Windows 11 desktop with the Verre menu bar, widgets, settings and dock](docs/images/desktop.jpg)

Verre (French for glass) puts a see-through menu bar at the top of the screen and a dock at the bottom, and hides the Windows taskbar while it runs. It is a single Rust executable of under 5 MB that uses next to no CPU when idle and 30 to 35 MB of memory. Turn it off or quit it and your normal taskbar is back.

> Verre is young software. If the taskbar ever stays hidden, run **Restore Windows taskbar** from the Start menu.

## Features

### Dock

![Dock with magnified icons and running indicators](docs/images/dock.png)

- Shows the apps pinned to your Windows taskbar plus everything that is running
- Icons grow under the mouse and bounce with a springy jump when a click opens an app, dots mark running apps
- Drag to reorder, drag out to remove, right click for the window list and Quit
- Hides itself and slides up when the mouse touches the bottom edge or the Start menu opens, or stays visible if you prefer

### Menu bar

- Name of the app in front, Wi-Fi, sound, battery, date and time
- Background apps behind an arrow: every tray icon with its name on hover, left and right click as usual, drag to reorder them
- Wi-Fi, sound and battery each open a small panel of their own
- Battery of a Razer DeathAdder V4 Pro mouse, read directly from the mouse
- System menu with sleep, restart, shut down, lock and log out
- On every display, see-through over the desktop
- Can hide itself: windows then use the full height, the bar slides in when the mouse rests at the top edge, with a glass background and clear of the window buttons

![Background apps panel under the menu bar](docs/images/background-apps.png)

### Control Centre

| Light | Dark |
|---|---|
| ![Control Centre in light mode](docs/images/control-centre-light.png) | ![Control Centre in dark mode](docs/images/control-centre-dark.png) |

- Wi-Fi, Bluetooth, dark mode, Focus, sound, brightness, battery and media controls
- Opens from the menu bar or with `Win+Alt+C`
- Tiles your PC does not support are hidden or shown as unavailable

### Widgets

- Calendar and weather on the desktop, below all windows
- Drag each one where you want it, resize them with `Ctrl` and the mouse wheel
- Lock them with a right click, then the mouse goes through to the desktop
- Forecasts come from [Open-Meteo](https://open-meteo.com) without an account; only the coordinates of your city are sent

## Settings

![Verre settings, Widgets page](docs/images/settings.png)

Each part can be switched off on its own. Theme, accent colour, glass tint, corner radius, text size and motion apply live.

## Install

You need Windows 11 22H2 or newer on x86_64.

1. Download `verre-setup-<version>-x86_64.exe` from the [latest release](https://github.com/Th3Dennis/Verre-win11/releases/latest).
2. Run it. It installs for your user only and needs no admin rights.
3. The installer is not code signed yet, so SmartScreen may warn you. Choose **More info**, then **Run anyway**.

Prefer no installer? The release also has a portable zip.

To remove Verre, uninstall it from Windows Settings > Apps. That restores the taskbar and removes the autostart entry. Your config and logs are kept.

## Command line

| Command | Effect |
|---|---|
| `verre.exe` | Start Verre |
| `verre.exe --settings [page]` | Open the settings, optionally on a page such as `dock` or `widgets` |
| `verre.exe --restore` | Restore the Windows taskbar and exit |
| `verre.exe --quit` | Quit the running instance |
| `verre.exe --uninstall` | Quit, restore the taskbar and remove autostart (used by the uninstaller) |

## Files

| Path | Content |
|---|---|
| `%APPDATA%\Verre\config.toml` | Config, created on first start. A broken file is kept as `config.toml.bak` and replaced with defaults |
| `%LOCALAPPDATA%\Verre\logs` | Logs, errors only unless `general.log_level` is raised |

## Known limits

- The glass is tinted but not blurred. Windows offers no backdrop blur for this kind of transparent window.
- Focus opens the Windows notification settings, because there is no public API to switch it.
- There is no ARM64 build yet.

## Build from source

Install the stable Rust toolchain (MSVC) and run:

```
cargo build --release
```

The result is `target\release\verre.exe`. For the installer, install Inno Setup 6 and run `iscc /DAppVersion=<version> installer\verre.iss`; it lands in `target\installer`.

| Crate | Purpose |
|---|---|
| `verre-core` | Config, paths, IPC messages, autostart, logging |
| `verre-render` | Icons, Direct2D and DirectWrite helpers |
| `verre-shell` | Menu bar, dock, Control Centre, widgets, taskbar control |
| `verre-settings` | egui settings app |
| `verre` | Binary and mode dispatch |

See [PLAN.md](PLAN.md) for the design and [docs/perf.md](docs/perf.md) for measurements.

## Licence

MIT, see [LICENSE](LICENSE).

Verre is an independent project and is not affiliated with Apple or Microsoft. It contains no Apple assets. macOS is a trademark of Apple Inc., Windows is a trademark of Microsoft.
