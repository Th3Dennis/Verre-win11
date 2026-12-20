use windows::core::{Result, HSTRING};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, PostMessageW, SetForegroundWindow,
    SetMenuDefaultItem, TrackPopupMenu, HMENU, MF_CHECKED, MF_SEPARATOR, MF_STRING,
    TPM_BOTTOMALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_NULL,
};

pub enum MenuItem<'a> {
    Action {
        id: u32,
        label: &'a str,
        checked: bool,
    },
    Separator,
}

struct Menu(HMENU);

impl Drop for Menu {
    fn drop(&mut self) {
        // SAFETY: the menu is owned by this guard and not attached to a window.
        let _ = unsafe { DestroyMenu(self.0) };
    }
}

pub fn popup_menu(
    hwnd: HWND,
    x: i32,
    y: i32,
    items: &[MenuItem],
    default_id: Option<u32>,
    above: bool,
) -> Result<Option<u32>> {
    // SAFETY: the menu handle is owned by the guard, labels outlive each AppendMenuW call.
    unsafe {
        let menu = Menu(CreatePopupMenu()?);
        for item in items {
            match item {
                MenuItem::Action { id, label, checked } => {
                    let flags = if *checked {
                        MF_STRING | MF_CHECKED
                    } else {
                        MF_STRING
                    };
                    AppendMenuW(menu.0, flags, *id as usize, &HSTRING::from(*label))?;
                }
                MenuItem::Separator => AppendMenuW(menu.0, MF_SEPARATOR, 0, None)?,
            }
        }
        if let Some(id) = default_id {
            SetMenuDefaultItem(menu.0, id, 0)?;
        }
        // The owner must be foreground or the menu does not close when clicking elsewhere
        let _ = SetForegroundWindow(hwnd);
        let mut flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
        if above {
            flags |= TPM_BOTTOMALIGN;
        }
        let id = TrackPopupMenu(menu.0, flags, x, y, None, hwnd, None);
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        Ok((id.0 > 0).then_some(id.0 as u32))
    }
}
