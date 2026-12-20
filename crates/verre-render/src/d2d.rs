use windows::core::{Result, HSTRING};
use windows::Win32::Foundation::{COLORREF, D2DERR_RECREATE_TARGET, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_OPEN,
    D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1DCRenderTarget, ID2D1Factory, ID2D1HwndRenderTarget,
    ID2D1LinearGradientBrush, ID2D1RenderTarget, ID2D1SolidColorBrush, ID2D1StrokeStyle,
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES, D2D1_CAP_STYLE_ROUND,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_GAMMA_2_2, D2D1_HWND_RENDER_TARGET_PROPERTIES,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_LINE_JOIN_ROUND, D2D1_PRESENT_OPTIONS_NONE,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_ROUNDED_RECT,
    D2D1_STROKE_STYLE_PROPERTIES, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT,
    DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_TEXT_METRICS, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, AC_SRC_ALPHA,
    AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC,
    HGDIOBJ,
};
use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};
use windows_numerics::Vector2;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const TRANSPARENT: Self = Self::rgba(0.0, 0.0, 0.0, 0.0);

    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    pub fn with_alpha(self, a: f32) -> Self {
        Self {
            a: self.a * a,
            ..self
        }
    }

    fn d2d(self) -> D2D1_COLOR_F {
        D2D1_COLOR_F {
            r: self.r,
            g: self.g,
            b: self.b,
            a: self.a,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Rect {
    pub fn new(left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }

    pub fn width(&self) -> f32 {
        self.right - self.left
    }

    pub fn height(&self) -> f32 {
        self.bottom - self.top
    }

    pub fn center(&self) -> (f32, f32) {
        (
            (self.left + self.right) / 2.0,
            (self.top + self.bottom) / 2.0,
        )
    }

    fn d2d(self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.left,
            top: self.top,
            right: self.right,
            bottom: self.bottom,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Leading,
    Center,
    Trailing,
}

impl Align {
    fn dwrite(self) -> DWRITE_TEXT_ALIGNMENT {
        match self {
            Self::Leading => DWRITE_TEXT_ALIGNMENT_LEADING,
            Self::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
            Self::Trailing => DWRITE_TEXT_ALIGNMENT_TRAILING,
        }
    }
}

pub struct TextFormat(IDWriteTextFormat);

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

pub struct Factory {
    d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
    round: ID2D1StrokeStyle,
}

thread_local! {
    static SHARED: std::cell::RefCell<std::rc::Weak<Factory>> = Default::default();
}

impl Factory {
    // One factory per thread while anyone holds it, so the menu bar and dock share their caches
    pub fn shared() -> Result<std::rc::Rc<Self>> {
        SHARED.with_borrow_mut(|shared| {
            if let Some(factory) = shared.upgrade() {
                return Ok(factory);
            }
            let factory = std::rc::Rc::new(Self::new()?);
            *shared = std::rc::Rc::downgrade(&factory);
            Ok(factory)
        })
    }

    pub fn new() -> Result<Self> {
        let stroke = D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            dashCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            miterLimit: 10.0,
            ..Default::default()
        };
        // SAFETY: plain factory creation with valid property structs.
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dwrite = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let round = d2d.CreateStrokeStyle(&stroke, None)?;
            Ok(Self { d2d, dwrite, round })
        }
    }

    pub fn has_font(&self, family: &str) -> bool {
        let mut collection = None;
        let mut index = 0;
        let mut exists = Default::default();
        // SAFETY: out pointers are valid locals, the family name outlives the call.
        unsafe {
            self.dwrite
                .GetSystemFontCollection(&mut collection, false)
                .is_ok()
                && collection.is_some_and(|c| {
                    c.FindFamilyName(&HSTRING::from(family), &mut index, &mut exists)
                        .is_ok()
                        && exists.as_bool()
                })
        }
    }

    pub fn text_format(
        &self,
        family: &str,
        size: f32,
        weight: i32,
        align: Align,
    ) -> Result<TextFormat> {
        // SAFETY: strings outlive the call, the returned format is owned.
        unsafe {
            let format = self.dwrite.CreateTextFormat(
                &HSTRING::from(family),
                None,
                DWRITE_FONT_WEIGHT(weight),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                &HSTRING::new(),
            )?;
            format.SetTextAlignment(align.dwrite())?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            Ok(TextFormat(format))
        }
    }

    pub fn text_width(&self, format: &TextFormat, text: &str) -> f32 {
        let mut metrics = DWRITE_TEXT_METRICS::default();
        // SAFETY: the layout is created and measured within this block.
        unsafe {
            self.dwrite
                .CreateTextLayout(&wide(text), &format.0, 4096.0, 256.0)
                .and_then(|layout| layout.GetMetrics(&mut metrics))
                .map_or(0.0, |()| metrics.widthIncludingTrailingWhitespace)
        }
    }

    pub fn target(&self, hwnd: HWND, width: u32, height: u32, dpi: f32) -> Result<Target> {
        let props = target_properties(dpi);
        let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd,
            pixelSize: D2D_SIZE_U { width, height },
            presentOptions: D2D1_PRESENT_OPTIONS_NONE,
        };
        // SAFETY: hwnd belongs to the caller and outlives the target.
        unsafe {
            let hwnd_rt = self.d2d.CreateHwndRenderTarget(&props, &hwnd_props)?;
            Target::new(<&ID2D1RenderTarget>::from(&hwnd_rt).clone(), Some(hwnd_rt))
        }
    }

    // Render target backed by a DIB section, presented with UpdateLayeredWindow for per pixel alpha
    pub fn layered(&self, width: u32, height: u32, dpi: f32) -> Result<LayeredTarget> {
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
        // SAFETY: the DC and bitmap are owned by the returned LayeredTarget and released in its Drop.
        unsafe {
            let dc_rt = self.d2d.CreateDCRenderTarget(&target_properties(dpi))?;
            let target = Target::new(<&ID2D1RenderTarget>::from(&dc_rt).clone(), None)?;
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
            Ok(LayeredTarget {
                target,
                dc_rt,
                dc,
                bitmap,
                old,
                width,
                height,
            })
        }
    }
}

// The surfaces are small and redraw rarely, so software rendering keeps Direct3D and GPU drivers out of the process
fn target_properties(dpi: f32) -> D2D1_RENDER_TARGET_PROPERTIES {
    D2D1_RENDER_TARGET_PROPERTIES {
        r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: dpi,
        dpiY: dpi,
        ..Default::default()
    }
}

pub struct Bitmap(ID2D1Bitmap);

pub struct Target {
    rt: ID2D1RenderTarget,
    hwnd: Option<ID2D1HwndRenderTarget>,
    brush: ID2D1SolidColorBrush,
}

#[derive(Debug)]
pub enum DrawError {
    Recreate,
    Other(windows::core::Error),
}

impl Target {
    fn new(rt: ID2D1RenderTarget, hwnd: Option<ID2D1HwndRenderTarget>) -> Result<Self> {
        // SAFETY: rt is a freshly created render target owned by the result.
        unsafe {
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = rt.CreateSolidColorBrush(&Color::TRANSPARENT.d2d(), None)?;
            Ok(Self { rt, hwnd, brush })
        }
    }

    pub fn resize(&self, width: u32, height: u32, dpi: f32) -> Result<()> {
        let Some(hwnd) = &self.hwnd else {
            return Ok(());
        };
        // SAFETY: the target is alive and owned by self.
        unsafe {
            hwnd.SetDpi(dpi, dpi);
            hwnd.Resize(&D2D_SIZE_U { width, height })
        }
    }

    // Expects premultiplied BGRA rows without padding
    pub fn bitmap(&self, bgra: &[u8], width: u32, height: u32) -> Result<Bitmap> {
        assert_eq!(bgra.len(), (width * height * 4) as usize);
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        // SAFETY: bgra holds width * height pixels with the given pitch and outlives the call.
        unsafe {
            self.rt
                .CreateBitmap(
                    D2D_SIZE_U { width, height },
                    Some(bgra.as_ptr().cast()),
                    width * 4,
                    &props,
                )
                .map(Bitmap)
        }
    }

    pub fn draw(
        &self,
        factory: &Factory,
        background: Color,
        paint: impl FnOnce(&Canvas),
    ) -> std::result::Result<(), DrawError> {
        // SAFETY: BeginDraw and EndDraw are always paired on the same target.
        unsafe {
            self.rt.BeginDraw();
            self.rt.Clear(Some(&background.d2d()));
            paint(&Canvas {
                target: self,
                factory,
            });
            match self.rt.EndDraw(None, None) {
                Ok(()) => Ok(()),
                Err(e) if e.code() == D2DERR_RECREATE_TARGET => Err(DrawError::Recreate),
                Err(e) => Err(DrawError::Other(e)),
            }
        }
    }
}

pub struct Canvas<'a> {
    target: &'a Target,
    factory: &'a Factory,
}

impl Canvas<'_> {
    fn brush(&self, color: Color) -> &ID2D1SolidColorBrush {
        // SAFETY: the brush belongs to the target being drawn.
        unsafe { self.target.brush.SetColor(&color.d2d()) };
        &self.target.brush
    }

    pub fn fill_rounded_rect(&self, rect: Rect, radius: f32, color: Color) {
        let rounded = D2D1_ROUNDED_RECT {
            rect: rect.d2d(),
            radiusX: radius,
            radiusY: radius,
        };
        // SAFETY: called between BeginDraw and EndDraw.
        unsafe {
            self.target
                .rt
                .FillRoundedRectangle(&rounded, self.brush(color))
        }
    }

    // Top to bottom gradient across rect, stops are (position 0..1, color)
    fn gradient(&self, rect: Rect, stops: &[(f32, Color)]) -> Option<ID2D1LinearGradientBrush> {
        let stops: Vec<D2D1_GRADIENT_STOP> = stops
            .iter()
            .map(|(position, color)| D2D1_GRADIENT_STOP {
                position: *position,
                color: color.d2d(),
            })
            .collect();
        let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: Vector2::new(rect.left, rect.top),
            endPoint: Vector2::new(rect.left, rect.bottom),
        };
        // SAFETY: called between BeginDraw and EndDraw, the stops outlive the calls.
        unsafe {
            let collection = self
                .target
                .rt
                .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                .ok()?;
            self.target
                .rt
                .CreateLinearGradientBrush(&props, None, &collection)
                .ok()
        }
    }

    pub fn fill_rounded_rect_gradient(&self, rect: Rect, radius: f32, stops: &[(f32, Color)]) {
        let Some(brush) = self.gradient(rect, stops) else {
            return;
        };
        let rounded = D2D1_ROUNDED_RECT {
            rect: rect.d2d(),
            radiusX: radius,
            radiusY: radius,
        };
        // SAFETY: called between BeginDraw and EndDraw.
        unsafe { self.target.rt.FillRoundedRectangle(&rounded, &brush) }
    }

    pub fn stroke_rounded_rect_gradient(
        &self,
        rect: Rect,
        radius: f32,
        width: f32,
        stops: &[(f32, Color)],
    ) {
        let Some(brush) = self.gradient(rect, stops) else {
            return;
        };
        let rounded = D2D1_ROUNDED_RECT {
            rect: rect.d2d(),
            radiusX: radius,
            radiusY: radius,
        };
        // SAFETY: called between BeginDraw and EndDraw.
        unsafe {
            self.target
                .rt
                .DrawRoundedRectangle(&rounded, &brush, width, None)
        }
    }

    pub fn stroke_rounded_rect(&self, rect: Rect, radius: f32, width: f32, color: Color) {
        let rounded = D2D1_ROUNDED_RECT {
            rect: rect.d2d(),
            radiusX: radius,
            radiusY: radius,
        };
        // SAFETY: called between BeginDraw and EndDraw.
        unsafe {
            self.target
                .rt
                .DrawRoundedRectangle(&rounded, self.brush(color), width, None)
        }
    }

    pub fn fill_circle(&self, x: f32, y: f32, radius: f32, color: Color) {
        let ellipse = D2D1_ELLIPSE {
            point: Vector2::new(x, y),
            radiusX: radius,
            radiusY: radius,
        };
        // SAFETY: called between BeginDraw and EndDraw.
        unsafe { self.target.rt.FillEllipse(&ellipse, self.brush(color)) }
    }

    pub fn polyline(&self, points: &[(f32, f32)], width: f32, color: Color) {
        let Some((&(x, y), rest)) = points.split_first() else {
            return;
        };
        let rest: Vec<Vector2> = rest.iter().map(|&(x, y)| Vector2::new(x, y)).collect();
        // SAFETY: the geometry sink is closed before the geometry is drawn.
        unsafe {
            let Ok(geometry) = self.factory.d2d.CreatePathGeometry() else {
                return;
            };
            let Ok(sink) = geometry.Open() else {
                return;
            };
            sink.BeginFigure(Vector2::new(x, y), D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddLines(&rest);
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            if sink.Close().is_ok() {
                self.target.rt.DrawGeometry(
                    &geometry,
                    self.brush(color),
                    width,
                    &self.factory.round,
                );
            }
        }
    }

    pub fn bitmap(&self, bitmap: &Bitmap, rect: Rect, opacity: f32) {
        // SAFETY: called between BeginDraw and EndDraw with a bitmap of this target.
        unsafe {
            self.target.rt.DrawBitmap(
                &bitmap.0,
                Some(&rect.d2d()),
                opacity,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            )
        }
    }

    pub fn text(&self, format: &TextFormat, text: &str, rect: Rect, color: Color) {
        // SAFETY: called between BeginDraw and EndDraw, the text outlives the call.
        unsafe {
            self.target.rt.DrawText(
                &wide(text),
                &format.0,
                &rect.d2d(),
                self.brush(color),
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            )
        }
    }
}

pub struct LayeredTarget {
    target: Target,
    dc_rt: ID2D1DCRenderTarget,
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    width: u32,
    height: u32,
}

impl LayeredTarget {
    pub fn target(&self) -> &Target {
        &self.target
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn draw(
        &self,
        factory: &Factory,
        paint: impl FnOnce(&Canvas),
    ) -> std::result::Result<(), DrawError> {
        let rect = RECT {
            left: 0,
            top: 0,
            right: self.width as i32,
            bottom: self.height as i32,
        };
        // SAFETY: the memory DC with its selected DIB lives as long as self.
        unsafe { self.dc_rt.BindDC(self.dc, &rect) }.map_err(DrawError::Other)?;
        self.target.draw(factory, Color::TRANSPARENT, paint)
    }

    pub fn present(&self, hwnd: HWND, x: i32, y: i32) -> Result<()> {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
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

impl Drop for LayeredTarget {
    fn drop(&mut self) {
        // SAFETY: restores the original bitmap before deleting the objects created in Factory::layered.
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}
