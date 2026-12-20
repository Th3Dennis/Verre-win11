# Changelog

## Unreleased

### M3: Taskbar hiding and crash safety

- The Windows taskbar (primary and secondary) is set to auto hide and hidden while the skin is enabled, and restored exactly when it is disabled or the shell quits.
- The original taskbar state is saved to `%APPDATA%\Verre\taskbar.toml` before anything changes; the file only exists while the taskbar is hidden.
- Explorer restarts (`TaskbarCreated`) hide the taskbar again.
- A panic hook, an unhandled exception filter and `WM_ENDSESSION` restore the taskbar before the process goes away.
- `verre.exe --restore` restores the saved state even after a hard kill.
- On start, a leftover state file is treated as an unclean exit: the taskbar is restored first, then hidden again if the skin is on.

### M2: Menu bar

- Menu bar window at the top of the primary display, registered as an AppBar so maximised windows stay below it, released again on quit.
- Acrylic backdrop through `DWMWA_SYSTEMBACKDROP_TYPE` with a light tint, follows light and dark theme, optional fully transparent background.
- Per monitor DPI aware rendering with Direct2D and DirectWrite (`verre-render::d2d`).
- Logo menu with About this PC, Verre Settings, Sleep, Restart, Shut Down, Lock Screen and Log Out. Restart, shut down and log out ask first.
- Foreground app name from the exe's `FileDescription`, updated through a `SetWinEventHook` foreground hook.
- Clock that wakes once per minute on the minute boundary, locale aware formatting, 12/24 h, weekday and date options. Click opens the notification centre.
- Wi-Fi, battery and volume status items driven by network, power and Core Audio change notifications. Click opens Windows quick settings until the Control Centre lands in M5.
- Menu bar section in settings.

### M1: Settings app, tray and autostart

- Shell now runs an event driven Win32 message loop on a hidden `VerreShellMsg` window and stays resident.
- Tray icon with Settings, Skin enabled, Restore Windows taskbar and Quit. Left click opens settings. The icon comes back after an Explorer restart.
- IPC: `Verre.ConfigChanged`, `Verre.Enable`, `Verre.Disable` and `Verre.Quit` registered window messages. `WM_CLOSE` quits cleanly too.
- egui settings app (`--settings`, single instance) with sidebar sections. General is fully working: skin switch, start with Windows, restore taskbar, open config and log folders, start the shell. Other sections are placeholders.
- Autostart per user via `HKCU\...\Run\Verre`, honouring Task Manager's `StartupApproved\Run` state.
- Own app and tray icon drawn in code.
- Log level changes apply live on config reload.

### M0: Skeleton

- Cargo workspace with `verre-core`, `verre-render`, `verre-shell`, `verre-settings` and the `verre` binary.
- Argument parsing for `--settings` and `--restore`.
- Single instance mutex for the shell.
- Rotated file logger in `%LOCALAPPDATA%\Verre\logs`, errors only by default.
- Versioned `config.toml` with defaults for every key, created on first start, broken files backed up.
- CI on `windows-latest` (fmt, clippy, tests, release build, smoke test) and tag based release workflow.
- MIT licence.
