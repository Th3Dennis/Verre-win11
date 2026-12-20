use windows::core::Result;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::{
    SHAppBarMessage, ABE_TOP, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, APPBARDATA,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SetWindowPos, HWND_BOTTOM, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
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

pub fn primary_monitor() -> Monitor {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let (mut dpi, mut dpi_y) = (96, 96);
    // SAFETY: info and the dpi locals are valid out pointers.
    unsafe {
        let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        let _ = GetMonitorInfoW(monitor, &mut info);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
    }
    Monitor {
        left: info.rcMonitor.left,
        top: info.rcMonitor.top,
        right: info.rcMonitor.right,
        bottom: info.rcMonitor.bottom,
        dpi,
    }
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

    // Returns the final rect in physical pixels
    pub fn place(&self, monitor: &Monitor, height: i32) -> RECT {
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
