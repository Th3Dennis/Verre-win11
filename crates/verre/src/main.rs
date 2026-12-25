#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use verre_core::autostart::Autostart;
use verre_core::config::Config;
use verre_core::ipc::Message;
use verre_core::{logging, paths};

#[derive(Debug, PartialEq)]
enum Mode {
    Shell,
    Settings(Option<String>),
    Restore,
    Quit,
    Uninstall,
    Widgets,
    Icon(PathBuf, u32),
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Mode> {
    let mut mode = Mode::Shell;
    let mut args = args.into_iter().peekable();
    while let Some(arg) = args.next() {
        let next = match arg.as_str() {
            "--settings" => Mode::Settings(args.next_if(|a| !a.starts_with("--"))),
            "--restore" => Mode::Restore,
            "--quit" => Mode::Quit,
            "--uninstall" => Mode::Uninstall,
            "--widgets" => Mode::Widgets,
            "--icon" => {
                let path = args.next().context("--icon needs a path")?;
                let size = args.next().and_then(|s| s.parse().ok());
                Mode::Icon(path.into(), size.context("--icon needs a size")?)
            }
            other => bail!("unknown argument: {other}"),
        };
        if mode != Mode::Shell {
            bail!("only one mode argument can be given");
        }
        mode = next;
    }
    Ok(mode)
}

fn run() -> Result<()> {
    let mode = parse_args(std::env::args().skip(1))?;
    // Helper for the dock: asks Windows for one icon and writes the pixels to stdout
    if let Mode::Icon(path, size) = &mode {
        let icon = verre_shell::shell_icon(path, *size).context("no icon found")?;
        std::io::stdout().write_all(&icon)?;
        return Ok(());
    }
    let config_path = paths::config_file()?;
    let config = Config::load_or_create(&config_path)?;
    // Helper for the shell: draws the desktop widgets and writes the pixels to stdout
    if mode == Mode::Widgets {
        if let Some(frame) = verre_shell::widgets_frame(&config)? {
            std::io::stdout().write_all(&frame)?;
        }
        return Ok(());
    }
    logging::init(&paths::log_dir()?, config.general.log_level)
        .context("failed to initialise logging")?;
    log::info!("starting in {mode:?} mode");

    match mode {
        Mode::Shell => verre_shell::run(&config_path, config)?,
        Mode::Settings(section) => verre_settings::run(config_path, config, section.as_deref())?,
        Mode::Restore => verre_shell::restore()?,
        Mode::Quit => quit_shell(),
        Mode::Uninstall => uninstall()?,
        Mode::Widgets | Mode::Icon(..) => {}
    }
    Ok(())
}

fn quit_shell() {
    if verre_shell::send(Message::Quit) {
        let start = Instant::now();
        while verre_shell::is_running() && start.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(100));
        }
    }
}

// Run by the uninstaller before it deletes the files
fn uninstall() -> Result<()> {
    quit_shell();
    verre_shell::restore()?;
    Autostart::default()
        .disable()
        .context("failed to remove the autostart entry")?;
    log::info!("prepared for uninstall");
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            log::error!("{e:#}");
            eprintln!("verre: {e:#}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Mode> {
        parse_args(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn parses_modes() {
        assert_eq!(parse(&[]).unwrap(), Mode::Shell);
        assert_eq!(parse(&["--settings"]).unwrap(), Mode::Settings(None));
        assert_eq!(
            parse(&["--settings", "dock"]).unwrap(),
            Mode::Settings(Some("dock".into()))
        );
        assert_eq!(parse(&["--restore"]).unwrap(), Mode::Restore);
        assert_eq!(parse(&["--widgets"]).unwrap(), Mode::Widgets);
        assert_eq!(
            parse(&["--icon", r"C: b.exe", "96"]).unwrap(),
            Mode::Icon(r"C: b.exe".into(), 96)
        );
        assert_eq!(parse(&["--uninstall"]).unwrap(), Mode::Uninstall);
        assert_eq!(parse(&["--quit"]).unwrap(), Mode::Quit);
    }

    #[test]
    fn rejects_bad_args() {
        assert!(parse(&["--nope"]).is_err());
        assert!(parse(&["--icon", "a.exe"]).is_err());
        assert!(parse(&["--icon", "a.exe", "big"]).is_err());
        assert!(parse(&["--settings", "--restore"]).is_err());
        assert!(parse(&["--settings", "dock", "menubar"]).is_err());
        assert!(parse(&["--widgets", "--restore"]).is_err());
    }
}
