use std::path::PathBuf;

use verre_core::paths;
use verre_core::taskbar_state::TaskbarState;

use crate::sys;

fn state_path() -> Option<PathBuf> {
    paths::taskbar_state_file()
        .inspect_err(|e| log::error!("no taskbar state path: {e}"))
        .ok()
}

// Shows the taskbar and puts back the state saved before it was hidden
pub fn restore() -> bool {
    let path = state_path();
    let saved = path.as_deref().and_then(TaskbarState::load);
    let found = sys::show_taskbars(true);
    if let (Some(saved), Some(path)) = (saved, path) {
        sys::set_taskbar_state(saved.original);
        if let Err(e) = TaskbarState::clear(&path) {
            log::error!("failed to remove taskbar state: {e}");
        }
    }
    log::info!("taskbar restored ({found} windows)");
    saved.is_some()
}

pub fn recover_unclean_exit() {
    let leftover = state_path().is_some_and(|path| path.exists());
    if leftover {
        log::warn!("previous run did not restore the taskbar, restoring it now");
        restore();
    }
}

#[derive(Default)]
pub struct Taskbar {
    hidden: Option<u32>,
    watcher: Option<sys::TaskbarWatcher>,
}

impl Taskbar {
    pub fn hide(&mut self) {
        if self.hidden.is_some() {
            return;
        }
        let Some(path) = state_path() else { return };
        let original = sys::taskbar_state();
        // Without a saved state a crash could leave the user stuck, so never hide without one
        if let Err(e) = (TaskbarState { original }).save(&path) {
            log::error!("not hiding the taskbar, state could not be saved: {e}");
            return;
        }
        self.hidden = Some(original);
        self.reapply();
        log::info!("taskbar hidden");
    }

    pub fn reapply(&mut self) {
        if let Some(original) = self.hidden {
            sys::set_taskbar_state(original | sys::ABS_AUTOHIDE);
            if self.watcher.is_none() {
                self.watcher = sys::TaskbarWatcher::install();
            }
            sys::show_taskbars(false);
        }
    }

    // A restarted Explorer comes back without auto hide, so check the state too
    pub fn hide_again(&self) {
        let Some(original) = self.hidden else { return };
        if sys::taskbar_state() & sys::ABS_AUTOHIDE == 0 {
            log::info!("taskbar shown again by Explorer, hiding it");
            sys::set_taskbar_state(original | sys::ABS_AUTOHIDE);
        }
        sys::show_taskbars(false);
    }

    pub fn show(&mut self) {
        self.watcher = None;
        if self.hidden.take().is_some() {
            restore();
        }
    }
}

impl Drop for Taskbar {
    fn drop(&mut self) {
        self.show();
    }
}
