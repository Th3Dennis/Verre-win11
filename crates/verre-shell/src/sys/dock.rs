use windows::core::Result;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::Shell::{
    SHAppBarMessage, ABE_BOTTOM, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, APPBARDATA,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SetWindowPos, HWND_BOTTOM, HWND_TOPMOST, SET_WINDOW_POS_FLAGS, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_SHOWWINDOW,
};

use super::bar::Monitor;
use super::window::{create_dock_window, OwnedWindow, APPBAR_CALLBACK};

// Layered dock window that is also a bottom edge AppBar for the space it reserves
pub struct DockWindow {
    window: OwnedWindow,
    registered: bool,
}

impl DockWindow {
    pub fn create(class: &str) -> Result<Self> {
        let window = create_dock_window(class)?;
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
            uEdge: ABE_BOTTOM,
            ..Default::default()
        }
    }

    pub fn window(&self) -> &OwnedWindow {
        &self.window
    }

    // Reserves height pixels at the bottom of the monitor, returns the bottom edge left to the dock
    pub fn reserve(&self, monitor: &Monitor, height: i32) -> i32 {
        let mut data = Self::data(self.window.hwnd());
        data.rc = RECT {
            left: monitor.left,
            top: monitor.bottom - height,
            right: monitor.right,
            bottom: monitor.bottom,
        };
        if !self.registered {
            return monitor.bottom;
        }
        // SAFETY: data is a valid APPBARDATA for our registered window.
        unsafe {
            SHAppBarMessage(ABM_QUERYPOS, &mut data);
            data.rc.top = data.rc.bottom - height;
            SHAppBarMessage(ABM_SETPOS, &mut data);
        }
        data.rc.bottom
    }

    pub fn show(&self) {
        self.set_z(HWND_TOPMOST, SWP_SHOWWINDOW);
    }

    pub fn set_topmost(&self, topmost: bool) {
        self.set_z(
            if topmost { HWND_TOPMOST } else { HWND_BOTTOM },
            Default::default(),
        );
    }

    fn set_z(&self, after: HWND, flags: SET_WINDOW_POS_FLAGS) {
        // SAFETY: changes only the z order and visibility of our own window.
        let _ = unsafe {
            SetWindowPos(
                self.window.hwnd(),
                Some(after),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | flags,
            )
        };
    }
}

impl Drop for DockWindow {
    fn drop(&mut self) {
        if self.registered {
            let mut data = Self::data(self.window.hwnd());
            // SAFETY: unregisters our own AppBar before the window is destroyed.
            unsafe { SHAppBarMessage(ABM_REMOVE, &mut data) };
        }
    }
}
