use windows::core::Result;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NIM_SETVERSION, NOTIFYICONDATAW, NOTIFYICON_VERSION_4,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconFromResourceEx, DestroyIcon, LR_DEFAULTCOLOR,
};

use super::window::{TRAY_CALLBACK, TRAY_ICON_ID};

pub struct Tray {
    data: NOTIFYICONDATAW,
}

// In memory icon resource: BITMAPINFOHEADER, bottom up BGRA pixels, empty AND mask
fn icon_resource(rgba: &[u8], size: u32) -> Vec<u8> {
    let mask_len = size.div_ceil(32) as usize * 4 * size as usize;
    let mut bytes = Vec::with_capacity(40 + rgba.len() + mask_len);
    for field in [40u32, size, size * 2] {
        bytes.extend(field.to_le_bytes());
    }
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(32u16.to_le_bytes());
    bytes.extend([0u8; 24]);
    for row in rgba.chunks_exact(size as usize * 4).rev() {
        for [r, g, b, a] in row.as_chunks::<4>().0 {
            bytes.extend([*b, *g, *r, *a]);
        }
    }
    bytes.resize(bytes.len() + mask_len, 0);
    bytes
}

fn write_tip(dest: &mut [u16; 128], tip: &str) {
    dest.fill(0);
    for (slot, unit) in dest[..127].iter_mut().zip(tip.encode_utf16()) {
        *slot = unit;
    }
}

impl Tray {
    pub fn new(hwnd: HWND, rgba: &[u8], size: u32, tip: &str) -> Result<Self> {
        let resource = icon_resource(rgba, size);
        // SAFETY: resource is a complete icon image for the given size.
        let icon = unsafe {
            CreateIconFromResourceEx(
                &resource,
                true,
                0x0003_0000,
                size as i32,
                size as i32,
                LR_DEFAULTCOLOR,
            )?
        };
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_ICON_ID as u32,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: TRAY_CALLBACK,
            hIcon: icon,
            ..Default::default()
        };
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        write_tip(&mut data.szTip, tip);
        Ok(Self { data })
    }

    pub fn show(&self) -> bool {
        // SAFETY: data is a fully initialised NOTIFYICONDATAW owned by self.
        unsafe {
            let shown = Shell_NotifyIconW(NIM_ADD, &self.data).as_bool()
                || Shell_NotifyIconW(NIM_MODIFY, &self.data).as_bool();
            shown && Shell_NotifyIconW(NIM_SETVERSION, &self.data).as_bool()
        }
    }

    pub fn set_tip(&mut self, tip: &str) {
        write_tip(&mut self.data.szTip, tip);
        // SAFETY: data is a fully initialised NOTIFYICONDATAW owned by self.
        let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &self.data) };
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        // SAFETY: removes our own icon, then frees the icon handle created in new.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.data);
            let _ = DestroyIcon(self.data.hIcon);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_resource_layout() {
        let size = 16;
        let mut rgba = vec![0u8; 16 * 16 * 4];
        rgba[..4].copy_from_slice(&[1, 2, 3, 4]);
        let bytes = icon_resource(&rgba, size);
        assert_eq!(bytes.len(), 40 + 16 * 16 * 4 + 4 * 16);
        assert_eq!(&bytes[8..12], &32u32.to_le_bytes());
        let last_row = 40 + 15 * 16 * 4;
        assert_eq!(&bytes[last_row..last_row + 4], &[3, 2, 1, 4]);
    }
}
