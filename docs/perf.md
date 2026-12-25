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
| 0.2.1 | 4,350 KB | 0 % (0 ms CPU over 60 s idle) | 40.4 MB shell (14.4 MB private), fresh 36.7 MB (9.0 MB private) | Two displays at 150 %, not comparable with the single display CI runs above. After opening the background apps, Wi-Fi and sound panels twice: 53.6 to 58.4 MB (19.1 MB private) |
| Unreleased | 4,351 KB | not measured | 47.1 to 47.3 MB (17.0 to 17.8 MB private) after the same panel steps, fresh 36.7 MB (9.2 MB private) | Status panels open only the backend they show. Around 50 openings per panel kept private memory below 25 MB, moving up and down, with 0.2.1 |
