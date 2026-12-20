# Changelog

## Unreleased

### M0: Skeleton

- Cargo workspace with `verre-core`, `verre-render`, `verre-shell`, `verre-settings` and the `verre` binary.
- Argument parsing for `--settings` and `--restore`.
- Single instance mutex for the shell.
- Rotated file logger in `%LOCALAPPDATA%\Verre\logs`, errors only by default.
- Versioned `config.toml` with defaults for every key, created on first start, broken files backed up.
- CI on `windows-latest` (fmt, clippy, tests, release build, smoke test) and tag based release workflow.
- MIT licence.
