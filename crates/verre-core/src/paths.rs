use std::env;
use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
#[error("environment variable {0} is not set")]
pub struct MissingEnv(&'static str);

fn env_dir(var: &'static str) -> Result<PathBuf, MissingEnv> {
    env::var_os(var).map(PathBuf::from).ok_or(MissingEnv(var))
}

pub fn config_dir() -> Result<PathBuf, MissingEnv> {
    Ok(env_dir("APPDATA")?.join("Verre"))
}

pub fn config_file() -> Result<PathBuf, MissingEnv> {
    Ok(config_dir()?.join("config.toml"))
}

pub fn log_dir() -> Result<PathBuf, MissingEnv> {
    Ok(env_dir("LOCALAPPDATA")?.join("Verre").join("logs"))
}

pub fn taskbar_state_file() -> Result<PathBuf, MissingEnv> {
    Ok(config_dir()?.join("taskbar.toml"))
}
