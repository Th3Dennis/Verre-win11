#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::io::Write;
use std::process::ExitCode;

use anyhow::{bail, Context, Result};
use verre_core::config::Config;
use verre_core::{logging, paths};

#[derive(Debug, PartialEq)]
enum Mode {
    Shell,
    Settings(Option<String>),
    Restore,
    Fetch(String),
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Mode> {
    let mut mode = Mode::Shell;
    let mut args = args.into_iter().peekable();
    while let Some(arg) = args.next() {
        let next = match arg.as_str() {
            "--settings" => Mode::Settings(args.next_if(|a| !a.starts_with("--"))),
            "--restore" => Mode::Restore,
            "--fetch" => Mode::Fetch(args.next().context("--fetch needs a URL")?),
            other => bail!("unknown argument: {other}"),
        };
        if mode != Mode::Shell {
            bail!("only one of --settings, --restore and --fetch can be given");
        }
        mode = next;
    }
    Ok(mode)
}

fn run() -> Result<()> {
    let mode = parse_args(std::env::args().skip(1))?;
    // Helper for the shell's weather widget, prints the response body and exits
    if let Mode::Fetch(url) = &mode {
        let body = verre_shell::fetch(url).context("request failed")?;
        std::io::stdout().write_all(body.as_bytes())?;
        return Ok(());
    }
    let config_path = paths::config_file()?;
    let config = Config::load_or_create(&config_path)?;
    logging::init(&paths::log_dir()?, config.general.log_level)
        .context("failed to initialise logging")?;
    log::info!("starting in {mode:?} mode");

    match mode {
        Mode::Shell => verre_shell::run(&config_path, config)?,
        Mode::Settings(section) => verre_settings::run(config_path, config, section.as_deref())?,
        Mode::Restore => verre_shell::restore()?,
        Mode::Fetch(_) => {}
    }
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
        assert_eq!(
            parse(&["--fetch", "https://example.com"]).unwrap(),
            Mode::Fetch("https://example.com".into())
        );
    }

    #[test]
    fn rejects_bad_args() {
        assert!(parse(&["--nope"]).is_err());
        assert!(parse(&["--settings", "--restore"]).is_err());
        assert!(parse(&["--settings", "dock", "menubar"]).is_err());
        assert!(parse(&["--fetch"]).is_err());
    }
}
