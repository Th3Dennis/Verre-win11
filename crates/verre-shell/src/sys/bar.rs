use windows::core::{Result, BOOL};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, HDC, HMONITOR,
    MONITORINFO, MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::{
    SHAppBarMessage, ABE_TOP, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, APPBARDATA,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, SetWindowPos, HWND_BOTTOM, HWND_TOPMOST, MONITORINFOF_PRIMARY, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
};

use super::window::{create_bar_window, OwnedWindow, APPBAR_CALLBACK};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Monitor {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub dpi: u32,
}

impl Monitor {
    fn from_handle(monitor: HMONITOR) -> (Self, bool) {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let (mut dpi, mut dpi_y) = (96, 96);
        // SAFETY: info and the dpi locals are valid out pointers.
        unsafe {
            let _ = GetMonitorInfoW(monitor, &mut info);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
        }
        let rc = info.rcMonitor;
        let monitor = Self {
            left: rc.left,
            top: rc.top,
            right: rc.right,
            bottom: rc.bottom,
            dpi,
        };
        (monitor, info.dwFlags & MONITORINFOF_PRIMARY != 0)
    }
}

pub fn primary_monitor() -> Monitor {
    // SAFETY: the origin always lies on the primary monitor.
    Monitor::from_handle(unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) }).0
}

// Primary first, then the others from left to right
pub fn monitors() -> Vec<Monitor> {
    extern "system" fn collect(monitor: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        // SAFETY: data is the Vec passed to EnumDisplayMonitors below.
        let list = unsafe { &mut *(data.0 as *mut Vec<(Monitor, bool)>) };
        list.push(Monitor::from_handle(monitor));
        true.into()
    }
    let mut list: Vec<(Monitor, bool)> = Vec::new();
    // SAFETY: the callback only runs during this call while list is alive.
    let _ = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM(&mut list as *mut _ as isize),
        )
    };
    list.sort_by_key(|(m, primary)| (!primary, m.left, m.top));
    let mut monitors: Vec<Monitor> = list.into_iter().map(|(m, _)| m).collect();
    if monitors.is_empty() {
        monitors.push(primary_monitor());
    }
    monitors
}

pub fn cursor_monitor() -> Monitor {
    let mut point = POINT::default();
    // SAFETY: point is a valid out pointer; a failed query leaves the origin on the primary display.
    let monitor = unsafe {
        let _ = GetCursorPos(&mut point);
        MonitorFromPoint(point, MONITOR_DEFAULTTOPRIMARY)
    };
    Monitor::from_handle(monitor).0
}

pub fn window_monitor(hwnd: HWND) -> Option<Monitor> {
    // SAFETY: MonitorFromWindow accepts any window handle and returns null when none fits.
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL) };
    (!monitor.is_invalid()).then(|| Monitor::from_handle(monitor).0)
}

// Top edge AppBar window, reserves its height so maximised windows stay below it
pub struct BarWindow {
    window: OwnedWindow,
    registered: bool,
}

impl BarWindow {
    pub fn create(class: &str) -> Result<Self> {
        let window = create_bar_window(class)?;
        let mut data = Self::data(window.hwnd());
        // SAFETY: data is a valid APPBARDATA for our window.
        let registered = unsafe { SHAppBarMessage(ABM_NEW, &mut data) } != 0;
        Ok(Self { window, registered })
    }

    fn data(hwnd: HWND) -> APPBARDATA {
        APPBARDATA {
            cbSize: size_of::<APPBARDATA>() as u32,
            hWnd: hwnd,
            uCallbackMessage: APPBAR_CALLBACK,
            uEdge: ABE_TOP,
            ..Default::default()
        }
    }

    pub fn window(&self) -> &OwnedWindow {
        &self.window
    }

    // A zero height AppBar can still keep its old band, so a hiding bar leaves the AppBar list entirely
    fn set_registered(&mut self, on: bool) {
        if on == self.registered {
            return;
        }
        let mut data = Self::data(self.window.hwnd());
        let message = if on { ABM_NEW } else { ABM_REMOVE };
        // SAFETY: data is a valid APPBARDATA for our own window.
        let done = unsafe { SHAppBarMessage(message, &mut data) } != 0;
        self.registered = if on { done } else { false };
    }

    // Returns the final rect in physical pixels, reserve 0 leaves the work area to the windows
    pub fn place(&mut self, monitor: &Monitor, height: i32) -> RECT {
        self.set_registered(height > 0);
        let hwnd = self.window.hwnd();
        let mut data = Self::data(hwnd);
        data.rc = RECT {
            left: monitor.left,
            top: monitor.top,
            right: monitor.right,
            bottom: monitor.top + height,
        };
        if self.registered {
            // SAFETY: data is a valid APPBARDATA for our registered window.
            unsafe {
                SHAppBarMessage(ABM_QUERYPOS, &mut data);
                data.rc.bottom = data.rc.top + height;
                SHAppBarMessage(ABM_SETPOS, &mut data);
            }
        }
        let rc = data.rc;
        // SAFETY: positions our own window.
        let _ = unsafe {
            SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                rc.left,
                rc.top,
                rc.right - rc.left,
                rc.bottom - rc.top,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        };
        rc
    }

    pub fn set_topmost(&self, topmost: bool) {
        let after = if topmost { HWND_TOPMOST } else { HWND_BOTTOM };
        // SAFETY: changes only the z order of our own window.
        let _ = unsafe {
            SetWindowPos(
                self.window.hwnd(),
                Some(after),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
            )
        };
    }
}

impl Drop for BarWindow {
    fn drop(&mut self) {
        if self.registered {
            let mut data = Self::data(self.window.hwnd());
            // SAFETY: unregisters our own AppBar before the window is destroyed.
            unsafe { SHAppBarMessage(ABM_REMOVE, &mut data) };
        }
    }
}
