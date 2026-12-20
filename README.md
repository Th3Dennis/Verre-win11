# Verre

A lightweight native Rust shell skin that gives Windows 11 a macOS style menu bar, dock and Control Centre.

Status: early development. See [PLAN.md](PLAN.md) for the roadmap and [CHANGELOG.md](CHANGELOG.md) for progress.

## Requirements

- Windows 11 22H2 or newer, x86_64
- Rust stable toolchain (MSVC)

## Build

```
cargo build --release
```

The binary is written to `target\release\verre.exe`.

## Usage

| Command | Effect |
|---|---|
| `verre.exe` | Start the shell (single instance, tray icon) |
| `verre.exe --settings` | Open the settings app |
| `verre.exe --restore` | Restore the Windows taskbar and exit |

Config lives in `%APPDATA%\Verre\config.toml` and is created with defaults on first start. A broken file is renamed to `config.toml.bak` and replaced with defaults. While the skin is enabled the Windows taskbar is hidden; if it ever stays hidden, run `verre.exe --restore`. Start with Windows is a per user `HKCU` Run entry managed from the settings app. Logs are written to `%LOCALAPPDATA%\Verre\logs`; only errors are logged unless `general.log_level` is raised.

## Workspace

| Crate | Purpose |
|---|---|
| `verre-core` | Config, paths, IPC messages, autostart, logging |
| `verre-render` | Icons, Direct2D and DirectWrite helpers |
| `verre-shell` | Menu bar, dock, Control Centre, taskbar control |
| `verre-settings` | egui settings app |
| `verre` | Binary and mode dispatch |

## Licence

MIT, see [LICENSE](LICENSE).
