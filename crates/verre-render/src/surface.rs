use std::ffi::c_void;

use windows::core::Result;
use windows::Win32::Foundation::{COLORREF, HWND, POINT, SIZE};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, SelectObject,
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, DIB_RGB_COLORS,
    HBITMAP, HDC, HGDIOBJ,
};
use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};

// Top down premultiplied BGRA bitmap in a memory DC, the source for UpdateLayeredWindow
pub struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    bits: *mut c_void,
    width: u32,
    height: u32,
}

impl Surface {
    pub fn new(width: u32, height: u32) -> Result<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: the DC and bitmap are owned by the returned Surface and released in its Drop.
        unsafe {
            let dc = CreateCompatibleDC(None);
            let mut bits = std::ptr::null_mut();
            let bitmap = match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)
            {
                Ok(bitmap) => bitmap,
                Err(e) => {
                    let _ = DeleteDC(dc);
                    return Err(e);
                }
            };
            let old = SelectObject(dc, bitmap.into());
            Ok(Self {
                dc,
                bitmap,
                old,
                bits,
                width,
                height,
            })
        }
    }

    pub fn from_pixels(width: u32, height: u32, pixels: &[u8]) -> Result<Self> {
        let mut surface = Self::new(width, height)?;
        let bytes = surface.pixels_mut();
        let len = bytes.len().min(pixels.len());
        bytes[..len].copy_from_slice(&pixels[..len]);
        Ok(surface)
    }

    pub fn dc(&self) -> HDC {
        self.dc
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn pixels(&self) -> &[u8] {
        // SAFETY: GDI is flushed first, the DIB holds width * height 32 bit pixels while self lives.
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts(self.bits.cast(), (self.width * self.height * 4) as usize)
        }
    }

    fn pixels_mut(&mut self) -> &mut [u8] {
        // SAFETY: the DIB holds width * height 32 bit pixels while self lives.
        unsafe {
            std::slice::from_raw_parts_mut(
                self.bits.cast(),
                (self.width * self.height * 4) as usize,
            )
        }
    }

    pub fn present(&self, hwnd: HWND, x: i32, y: i32, opacity: f32) -> Result<()> {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: (opacity.clamp(0.0, 1.0) * 255.0).round() as u8,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let size = SIZE {
            cx: self.width as i32,
            cy: self.height as i32,
        };
        // SAFETY: hwnd is a layered window of the caller, the DC holds a premultiplied 32 bit DIB.
        unsafe {
            UpdateLayeredWindow(
                hwnd,
                None,
                Some(&POINT { x, y }),
                Some(&size),
                Some(self.dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: restores the original bitmap before deleting the objects created in new.
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}
