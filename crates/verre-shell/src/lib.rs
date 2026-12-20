mod sys;

use verre_core::config::Config;
use verre_core::ipc;

#[derive(Debug, thiserror::Error)]
pub enum ShellError {
    #[error("win32 call failed: {0}")]
    Win32(#[from] windows::core::Error),
}

pub fn run(config: &Config) -> Result<(), ShellError> {
    let Some(_instance) = sys::SingleInstance::acquire(ipc::SINGLE_INSTANCE_MUTEX)? else {
        log::info!("shell already running, exiting");
        return Ok(());
    };
    log::info!("shell started, skin enabled: {}", config.general.enabled);
    log::info!("shell stopped");
    Ok(())
}

pub fn restore() -> Result<(), ShellError> {
    log::info!("restore requested, taskbar was not modified");
    Ok(())
}
