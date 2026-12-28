# Performance

Measured on the release build. Budget: 0 % idle CPU, under 30 MB working set, binary under 5 MB.

| Milestone | Binary size | Idle CPU | Working set | Notes |
|---|---|---|---|---|
| M0 | 571 KB | n/a | n/a | Shell exits right after startup, no resident process yet |
| M1 | 4,501 KB | 0 % (16 ms CPU over startup, 4 IPC messages and 5 s idle) | 10.0 MB shell, 65 MB settings | All crates at `opt-level = 3` gave 5,610 KB; dependencies at `opt-level = "s"` with own crates at 3 brought it under budget. Settings runs as its own process only while open, measured in CI with Mesa software OpenGL |
| M2 | 4,742 KB | 0 % (0 ms CPU over 10 s idle with the menu bar shown) | 26.7 MB shell | Direct2D, DirectWrite, Core Audio and WinRT networking are now loaded in the shell. Binary and working set are close to budget; M4 should look at trimming both |
| M3 | 4,752 KB | 0 % (0 ms CPU over 10 s idle with the taskbar hidden) | 26.7 MB shell | Taskbar watcher is a WinEvent hook, no polling |
| M4 | 4,935 KB | 0 % (0 ms CPU over 10 s idle with menu bar and dock shown) | 28.6 MB shell (10.5 MB private) | Menu bar and dock now render with Direct2D in software, so no Direct3D device or GPU driver is loaded; that alone saved about 2 MB. Exe icons are read from resources with `PrivateExtractIconsW` instead of `IShellItemImageFactory`, which kept `windows.storage` style shell namespace DLLs from paging in (about 8 MB). One Direct2D factory is shared by menu bar and dock |
| M5 | 4,171 KB | 0 % (0 ms CPU over 10 s idle, Control Centre closed) | 29.1 MB shell (10.8 MB private) before the panel is opened, 39.0 MB (13.4 MB private) after it was opened and closed | Panel objects are dropped on close, but the WinRT media, radio and WMI DLLs stay mapped by the loader once used. Private memory returns close to the baseline. A later milestone could host the panel backends in a short lived helper if the shared pages matter |
| M9 | 4,250 KB | 0 % (0 ms CPU over 10 s idle with widgets shown) | 29.6 MB shell (10.7 MB private), 27.0 MB fresh with and without widgets | Widgets are drawn by a short lived `verre --widgets` helper and only shown by the shell. Drawing calendar text in the shell cost about 2.7 MB private |
| M7 | 4,308 KB | 0 % (16 ms CPU over 10 s idle) | 29.8 MB shell (11.4 MB private) | One bar window and surface per display; CI has a single display. M6 measured 29.4 MB on the same path |
| 0.2.1 | 4,350 KB | 0 % (0 to 47 ms CPU over 60 s idle) | 40.4 to 42.7 MB shell (14.4 to 15.6 MB private) | Over the working set budget. Measured on a PC with two displays (primary 4K at 150 %), not on the single display CI runner, see below. Around 50 openings of each panel kept private memory below 25 MB, moving up and down |
| 0.2.2 | 4,351 KB | not measured | 47.1 to 47.3 MB (17.0 to 17.8 MB private) after opening the background apps, Wi-Fi and sound panels twice | Status panels open only the backend they show. The same steps gave 53.6 to 58.4 MB (19.0 to 19.1 MB private) with 0.2.1 |
| 0.2.3 | 4,370 KB | not measured | 30.3 to 31.2 MB shell (6.6 to 7.4 MB private) | Same PC with two displays and a Store app without its own icon in the dock, calendar widget off. 42.3 to 44.1 MB (15.4 to 16.3 MB private) before, with the calendar on. Icons Windows has to look up come from the `verre --icon` helper, about 0.1 to 0.2 s once per app |
| 0.2.9 | 4.58 MB | 0 % (16 to 94 ms CPU over 60 s idle, 0.2.8: 31 to 47 ms) | 31.3 to 35.9 MB shell (8.0 to 8.1 MB private), 0.2.8: 31.1 to 35.5 MB (7.7 to 7.9 MB private) | Same PC, 60 s after start. Five seconds of mouse movement over the dock took 0.87 billion CPU cycles instead of 41.4 (8.4 with magnification on). One icon hop costs about 0.24 billion, a mouse battery read 0.01 billion every five minutes. Handles and GDI objects stay flat over 600 hops |

## Where the 0.2 working set goes

Same PC and config, skin on, 10 s settling and 60 s idle, no panel opened, two runs each.

| Build | Working set | Private | Handles |
|---|---|---|---|
| 0.1.0 | 36.7 / 32.3 MB | 13.4 / 11.6 MB | 323 / 317 |
| 0.2.1 | 40.8 / 42.7 MB | 15.6 / 15.3 MB | 436 / 451 |
| 0.2.1, `status_menus`, `show_tray` and `taskbar_pins` off | 32.8 / 32.8 MB | 12.3 / 12.7 MB | 317 / 317 |
| 0.2.1, only `show_tray` on | 34.9 / 34.6 MB | 12.6 / 12.4 MB | 339 / 337 |
| 0.2.1, only `taskbar_pins` on | 42.1 / 40.8 MB | 15.9 / 15.0 MB | 444 / 432 |

The PC was in use during the first `taskbar_pins` run. The two displays account for about 3 to 5 MB over CI. Taskbar pins in the dock add about 8 MB and 100 handles, the tray panel about 2 MB.
