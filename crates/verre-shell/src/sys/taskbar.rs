use std::sync::OnceLock;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::System::Diagnostics::Debug::{
    SetUnhandledExceptionFilter, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS,
};
use windows::Win32::UI::Shell::{SHAppBarMessage, ABM_GETSTATE, ABM_SETSTATE, APPBARDATA};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, ShowWindow, SW_HIDE, SW_SHOWNA};

pub use windows::Win32::UI::Shell::ABS_AUTOHIDE;

fn appbar_data(state: u32) -> APPBARDATA {
    APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        lParam: LPARAM(state as isize),
        ..Default::default()
    }
}

pub fn taskbar_state() -> u32 {
    let mut data = appbar_data(0);
    // SAFETY: data is a valid APPBARDATA.
    unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data) as u32 }
}

pub fn set_taskbar_state(state: u32) {
    let mut data = appbar_data(state);
    // SAFETY: data is a valid APPBARDATA, ABM_SETSTATE only reads lParam.
    unsafe { SHAppBarMessage(ABM_SETSTATE, &mut data) };
}

fn taskbar_windows() -> Vec<HWND> {
    let mut windows = Vec::new();
    for class in [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")] {
        let mut after = None;
        // SAFETY: class names are static wide strings, handles are only used for ShowWindow.
        while let Ok(hwnd) = unsafe { FindWindowExW(None, after, class, PCWSTR::null()) } {
            windows.push(hwnd);
            after = Some(hwnd);
        }
    }
    windows
}

// Returns how many taskbar windows were found
pub fn show_taskbars(visible: bool) -> usize {
    let windows = taskbar_windows();
    let cmd = if visible { SW_SHOWNA } else { SW_HIDE };
    for hwnd in &windows {
        // SAFETY: hwnd was just found, ShowWindow fails harmlessly if it is gone.
        let _ = unsafe { ShowWindow(*hwnd, cmd) };
    }
    windows.len()
}

static CRASH_HANDLER: OnceLock<fn()> = OnceLock::new();

unsafe extern "system" fn exception_filter(_info: *const EXCEPTION_POINTERS) -> i32 {
    run_crash_handler();
    EXCEPTION_CONTINUE_SEARCH
}

pub fn run_crash_handler() {
    if let Some(handler) = CRASH_HANDLER.get() {
        handler();
    }
}

pub fn install_crash_handler(handler: fn()) {
    if CRASH_HANDLER.set(handler).is_ok() {
        // SAFETY: the filter only calls the registered handler and lets the crash continue.
        unsafe { SetUnhandledExceptionFilter(Some(exception_filter)) };
    }
}
