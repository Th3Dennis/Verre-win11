#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;

use anyhow::{bail, Context, Result};
use verre_core::config::Config;
use verre_core::{logging, paths};

#[derive(Debug, PartialEq)]
enum Mode {
    Shell,
    Settings,
    Restore,
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Mode> {
    let mut mode = Mode::Shell;
    for arg in args {
        let next = match arg.as_str() {
            "--settings" => Mode::Settings,
            "--restore" => Mode::Restore,
            other => bail!("unknown argument: {other}"),
        };
        if mode != Mode::Shell {
            bail!("only one of --settings and --restore can be given");
        }
        mode = next;
    }
    Ok(mode)
}

fn run() -> Result<()> {
    let mode = parse_args(std::env::args().skip(1))?;
    let config_path = paths::config_file()?;
    let config = Config::load_or_create(&config_path)?;
    logging::init(&paths::log_dir()?, config.general.log_level)
        .context("failed to initialise logging")?;
    log::info!("starting in {mode:?} mode");

    match mode {
        Mode::Shell => verre_shell::run(&config_path, config)?,
        Mode::Settings => verre_settings::run(config_path, config)?,
        Mode::Restore => verre_shell::restore()?,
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
        assert_eq!(parse(&["--settings"]).unwrap(), Mode::Settings);
        assert_eq!(parse(&["--restore"]).unwrap(), Mode::Restore);
    }

    #[test]
    fn rejects_bad_args() {
        assert!(parse(&["--nope"]).is_err());
        assert!(parse(&["--settings", "--restore"]).is_err());
    }
}
