# Performance

Measured on the release build. Budget: 0 % idle CPU, under 30 MB working set, binary under 5 MB.

| Milestone | Binary size | Idle CPU | Working set | Notes |
|---|---|---|---|---|
| M0 | 571 KB | n/a | n/a | Shell exits right after startup, no resident process yet |
| M1 | 4,501 KB | 0 % (16 ms CPU over startup, 4 IPC messages and 5 s idle) | 10.0 MB shell, 65 MB settings | All crates at `opt-level = 3` gave 5,610 KB; dependencies at `opt-level = "s"` with own crates at 3 brought it under budget. Settings runs as its own process only while open, measured in CI with Mesa software OpenGL |
| M2 | 4,742 KB | 0 % (0 ms CPU over 10 s idle with the menu bar shown) | 26.7 MB shell | Direct2D, DirectWrite, Core Audio and WinRT networking are now loaded in the shell. Binary and working set are close to budget; M4 should look at trimming both |
| M3 | 4,752 KB | 0 % (0 ms CPU over 10 s idle with the taskbar hidden) | 26.7 MB shell | Taskbar watcher is a WinEvent hook, no polling |
