# Changelog

## 0.2.12

- Calmer click animation in the dock: the icon makes one soft move up and back to its place, without crouching, rebounds or repeated jumps.

## 0.2.11

- Dock icons jump with a spring: they crouch, leap up, flatten a little when they land and rebound before they rest. While an app is still starting the icon keeps jumping, up to six times.

## 0.2.10

- A hidden dock comes up together with the Start menu and goes away with it. It sits at the bottom edge then, so the Start menu does not cover it. It can be switched off in the settings.
- Dock animations run in step with the display instead of a coarse 15 ms timer, and the icon hop starts and lands softly.
- Starting an app from the dock no longer holds up the animation.
- A window minimized with a click in the dock always comes back with the next click.

## 0.2.9

- The menu bar shows the battery level of a Razer DeathAdder V4 Pro, red from 20 % down and green while charging. Verre asks the mouse itself every five minutes together with the clock, no other app is needed. It can be switched off in the settings.
- A dock icon hops lightly when a click opens a window or brings it to the front. While an app is still starting it hops up to three times. "Reduce motion" and the Windows animation setting switch it off.
- `verre.exe` has its own icon and name, so the settings window shows the Verre logo in the dock and "Verre" in the menu bar.
- Moving the mouse over the dock redraws it at most once per frame instead of on every report. Without magnification it only redraws when the mouse reaches another icon.
- Apps pinned through their updater, like Discord, no longer show up a second time while they run.
- A sleeping Store app shows its own name in the dock instead of "Application Frame Host".

## 0.2.8

- Sharper icons in the dock. Windows enlarged a small version of many icons, now the largest one is loaded and shrunk to the exact size. Icons are drawn on whole pixels.
- Icons in the background apps panel are drawn in the size apps make them for, as in the Windows taskbar, and large ones are shrunk the same way.

## 0.2.7

- The icons in the background apps panel can be sorted by dragging them. The order survives restarts of Verre and of the apps, new apps go to the end.

## 0.2.6

- The name of an app in the background apps panel stays as long as the mouse is over its cell. Updates from other apps, some every second, used to clear it and made it flicker. Apps without a tooltip show their name, long ones are shortened.
- An app whose icon still got lost when Verre started is asked for it once more.

## 0.2.5

- The panel with the background apps has no gaps any more. An app that registers without an icon, like Corsair iCUE after Verre started, shows the icon of its exe.
- Apps that were running before Verre, like Discord, Logitech G HUB and Windows Security, are no longer missing from the panel.
- That panel is nearly opaque, so widget text behind it no longer shows through.

## 0.2.4

- A hiding menu bar slides in only after the mouse rests at the top edge for a moment, never while a mouse button is held, and never in the top right corner above the caption buttons of maximised windows. It hides again faster.
- When it slides in over a window it gets a glass background, so text stays readable over bright windows. Over the bare desktop it stays see-through.

## 0.2.3

- Switching "Hide automatically" on gives the top edge back to windows on every display, switching it off reserves it again. With the tray icons in the menu bar the change never reached Explorer, so the old gap stayed until a restart.
- Less memory: apps without an icon in their exe, mostly Store apps, get it from a short lived helper. One such app in the dock used to load about 10 MB of shell DLLs into Verre for good.
- The File Explorer pin resolves to explorer.exe directly.

## 0.2.2

- Each widget is its own window and can be dragged anywhere on its own. Positions are saved per widget, an old saved position moves the calendar and the weather keeps its place next to it.
- Widgets can be locked with a right click or in settings. Locked widgets let the mouse through to the desktop.
- Taskbar pins in the dock read their shortcuts and icons directly instead of through the shell, which kept about 8 MB of shell DLLs in Verre.
- The Wi-Fi, sound and battery panels only load the system services they show instead of all of the Control Centre's.

## 0.2.1

- Fixed clicks on Verre's tray icon doing nothing while the skin is off. Explorer sends the click instead of posting it, and the message loop only noticed it with the next posted message.
- A left click on the tray icon opens the same menu as a right click, with Settings and Quit.

## 0.2.0

- Background apps: an arrow in the menu bar opens a glass panel with the notification area icons of other apps. Left and right click work as in the Windows taskbar. Verre listens as the topmost `Shell_TrayWnd` and passes every icon and AppBar message on to Explorer, so nothing is lost when Verre quits.
- Wi-Fi, sound and battery in the menu bar open a small panel with just their tiles instead of the whole Control Centre.
- The dock shows the apps pinned to the Windows taskbar, in the same order. Editing the dock by hand switches to its own list.
- The menu bar can hide and slide in when the mouse touches the top edge.
- Widgets: fixed their size on high DPI displays (the helper process was not DPI aware and drew at 96 DPI). They can be dragged anywhere and resized with Ctrl and the mouse wheel or in settings.
- Verre's own tray icon also reacts to clicks when the host sends plain mouse messages.
- Every new feature has a switch in settings.

## 0.1.0

### M8: Packaging

- Inno Setup installer (`installer/verre.iss`): per user install without admin rights, Start menu entries for Verre, its settings and taskbar restore, optional start at sign in, upgrade over a running copy.
- Uninstaller runs `verre --uninstall` first: quits the shell, restores the taskbar and removes the autostart entry, then deletes the files. Config and logs are kept.
- New `--quit` and `--uninstall` modes.
- CI builds the installer, installs, upgrades over a running shell and uninstalls, checking taskbar, autostart entry and files each time. Installer and portable zip are uploaded as the `verre-packages` artifact; tagged releases attach both.
- Code signing is not set up; without a certificate SmartScreen will warn on first run.

### M7: Multi monitor

- Menu bar on every display, on by default. One bar window per display reserves its own top edge; the items and clock are shared. Can be limited to the main display in settings.
- Dock on the main display, or following the app in front: it moves to the display of the focused window when focus changes. This reacts to the existing foreground hook, so idle cost stays at zero; following the mouse would need a global mouse hook.
- Control Centre opens on the display under the mouse.
- Displays added, removed or rescaled are picked up from `WM_DISPLAYCHANGE` and `WM_DPICHANGED`; bars are created or dropped to match.

### M6: Appearance and polish

- Appearance section in settings: light, dark or follow Windows, accent colour (eight presets or the Windows accent), glass tint, corner radius, text size and reduce motion. Changes apply live.
- Accent colour drives the active Control Centre tiles and the settings app. Text on light accents switches to black for contrast.
- Control Centre fades in and drops into place over 180 ms.
- Animations also stop when the Windows "Animation effects" switch is off, not only with reduce motion.
- Glass stays a tinted, layered surface. Windows offers no backdrop blur for per pixel alpha windows, so real blur would mean giving up the see-through menu bar.

### M9: Desktop widgets

- Calendar and Weather glass tiles on the desktop, top left below the menu bar. They sit under every window, let clicks through to the desktop and stay visible on show desktop.
- Calendar follows the locale for month and day names and the first day of the week, highlights today and redraws at midnight.
- Weather shows city, temperature, condition with a drawn icon, and daily high and low from Open-Meteo. Fetched over WinHTTP every 30 minutes, retried after 5 minutes or when the network comes back.
- A short lived `verre --widgets` helper fetches the forecast and draws the tiles, the shell only shows the pixels. This keeps about 3 MB of text rendering and the HTTP stack out of the resident process.
- Widgets section in settings: show or hide each widget, look up a city, Celsius or Fahrenheit.

### M5: Control Centre

- Glass panel below the menu bar on the right with tiles packed on a four column grid: Wi-Fi and Bluetooth (`Windows.Devices.Radios`, network name), Now Playing (media session with previous, play or pause, next), Focus (opens the notification settings), Dark Mode (registry plus `ImmersiveColorSet` broadcast), Battery, Display brightness (WMI or DDC/CI, hidden when neither works), Sound slider with mute and an optional output device line.
- Opens from the Wi-Fi, volume, battery and Control Centre items in the menu bar, the `Win+Alt+C` hotkey and the `Verre.ToggleControlCenter` message. Closes on Esc or focus loss.
- Radios, media sessions, brightness and audio objects exist only while the panel is open. Tiles follow external changes through callbacks.
- Control Centre settings: show or hide each tile, change the shortcut. A shortcut owned by another app is refused in settings and reported in the tray tip.

### See-through menu bar and hiding dock

- Menu bar is now a per pixel alpha layered window, so the wallpaper shows through exactly instead of a DWM frame. The non transparent mode draws a tinted bar until the blur work in M6.
- Dock hides by default and slides up when the mouse touches the bottom edge. It no longer reserves screen space in that mode.
- Config version 2: existing configs switch to the transparent menu bar and the auto hiding dock once; later choices are kept.

### macOS 27 style

- Dock drawn as a glass panel: translucent base, vertical sheen, bright rim fading downwards, rounder corners, floating 8 px above the screen edge, pill shaped app labels.
- Menu bar is fully transparent by default with a soft text shadow, bold app name, and weekday plus date next to the time.
- Settings app restyled after macOS System Settings: coloured sidebar entries with an accent pill for the selection, grouped rounded cards with label left and control right, toggle switches, light and dark themes.

### M4: Dock

- Dock at the bottom of the primary display: Start button, pinned apps (`.exe` or `.lnk`, optional arguments, `%VAR%` expansion), then running apps that are not pinned after a separator.
- Running indicator dots. Windows are grouped by process path; UWP apps are resolved through their hosted `CoreWindow`, shortcuts through their target.
- Window list kept current by WinEvent hooks (show, hide, destroy, name change, cloak), no polling.
- Icons from `IShellItemImageFactory`, cached in memory by path at the largest magnified size.
- Left click launches, activates, or minimises the app in front (configurable to cycle its windows instead). Right click menu with the window list, Open, Keep in Dock or Remove from Dock, and Quit (`WM_CLOSE` to every window).
- Drag pinned icons to reorder them, or out of the dock to remove them. Changes are written to the config.
- Magnification with a cosine falloff, app name label on hover, auto hide with reveal at the bottom edge. Animations run on a timer only while something moves and are skipped with reduce motion.
- Reserves its height as a bottom AppBar unless auto hidden. Menu bar and dock register again after an Explorer restart.
- Dock section in settings, including pinning by path or by dropping files on the window.
- Default pins: File Explorer and Microsoft Edge.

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
